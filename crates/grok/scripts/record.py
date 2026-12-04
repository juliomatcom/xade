#!/usr/bin/env python3
"""Record unified Grok Build (`grok agent --no-leader stdio`, 2.x `[unified]`) sessions as redacted NDJSON fixtures.

Usage: record.py <scenario> <sandbox-dir> [--grok PATH] [--model ID]
       record.py --rescrub <fixtures-dir>   (re-apply redaction to existing fixtures)
Writes crates/grok/fixtures/<scenario>.ndjson. Each line is
{"dir": "in"|"out"|"meta", "frame": {...}}: "in" is what Xade sends, "out" what grok emits, "meta" is
recorder bookkeeping (argv, a `restart` marker between two processes, exit code, stderr tail, one-shot
command output).

Safety:
- Sandboxes under $HOME are refused (the user name would leak); use `mktemp -d`.
- Auth tokens and API keys are never read or logged: the recorder relies on the CLI's own cached login and
  removes XAI_API_KEY / GROK_API_KEY from the child's environment so `cached_token` is what gets exercised.
- Home paths, the user name, emails and account/plan fields are redacted; `available_commands_update` frames are
  dropped (huge, and they list the user's private skills).
- Every session the run created is deleted afterwards with `grok sessions delete <id>` (ids must be plain tokens).
- Isolation: the child runs with GROK_HOME=<fresh temp dir> (config, sessions and caches live there, so
  `user_config_mode` edits a sandbox config, never ~/.grok/config.toml) and GROK_AUTH_PATH=~/.grok/auth.json so
  the existing login still works. The credential file is only pointed at, never read, copied or linked by this
  script. Both variables were found in the binary and verified with `grok models` on 2.0.9 [unified]; they are
  undocumented, so re-check them on a new CLI version.

Scenarios: simple_turn, new_only, auth, set_config, bad_model, resume, bad_resume, tool_allow, tool_deny, edit,
edit_deny, shell_gate, user_config_override, resume_model,
user_config_mode, interrupt, interrupt_pending_permission, steer, thinking, two_turns, unknown_method, oneshot.
"""
import argparse, json, os, re, select, shutil, subprocess, sys, tempfile, time, uuid

HERE = os.path.dirname(os.path.abspath(__file__))
FIXTURES = os.path.join(os.path.dirname(HERE), "fixtures")
HOME = os.path.expanduser("~")
USER = os.path.basename(HOME)
EMAIL = re.compile(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}")
# `grok usage --json` output inside a recorded string: the plan name is account data.
PLAN_TEXT = re.compile(r'(\\"plan\\": \\")[^\\"]*(\\")')
PLAIN = re.compile(r"^[A-Za-z0-9_-]{1,128}$")
AUTH_PATH = os.path.join(HOME, ".grok", "auth.json")
GROK_HOME = None    # sandbox grok home, set in main()
EXTRA_ENV = {}      # per-scenario child env overrides
TIMEOUT = 180
ARGV = ["agent", "--no-leader", "stdio"]
SECRET_ENV = ("XAI_API_KEY", "GROK_API_KEY")
# Keys whose values never go into a fixture.
SCRUB_KEYS = {"tier", "plan", "email", "account", "accountId", "account_id", "userId", "user_id", "token",
              "accessToken", "access_token", "apiKey", "api_key", "authorization", "hostname", "agentId",
              "agentInstanceId", "subscription_tier_display"}

INIT_PARAMS = {"protocolVersion": 1,
               "clientCapabilities": {"fs": {"readTextFile": False, "writeTextFile": False}, "terminal": False}}


def redact(s: str) -> str:
    s = s.replace(HOME, "/HOME").replace(USER, "USER")
    s = PLAN_TEXT.sub(r"\1<redacted>\2", s)
    return EMAIL.sub("<redacted-email>", s)


def scrub(obj):
    if isinstance(obj, dict):
        return {k: ("<redacted>" if k in SCRUB_KEYS else scrub(v)) for k, v in obj.items()}
    if isinstance(obj, list):
        return [scrub(v) for v in obj]
    return obj


def rescrub(fixtures_dir):
    """Re-apply scrub/redact to existing fixtures in place."""
    for name in sorted(os.listdir(fixtures_dir)):
        if name.endswith(".ndjson"):
            path = os.path.join(fixtures_dir, name)
            lines = []
            for line in open(path):
                d = json.loads(line)
                d["frame"] = scrub(d["frame"])
                lines.append(redact(json.dumps(d)))
            with open(path, "w") as f:
                f.write("\n".join(lines) + "\n")


def dropped(frame) -> bool:
    return (frame.get("method") == "session/update"
            and frame.get("params", {}).get("update", {}).get("sessionUpdate") == "available_commands_update")


def child_env():
    env = dict(os.environ)
    for k in SECRET_ENV:
        env.pop(k, None)
    env.update(EXTRA_ENV)
    if GROK_HOME:
        env["GROK_HOME"] = GROK_HOME
        env["GROK_AUTH_PATH"] = env.get("GROK_AUTH_PATH", AUTH_PATH)
    return env


def delete_session(grok, sid: str):
    """Delete one session this recorder created. Refuses anything but a plain token."""
    if not PLAIN.match(sid) or sid.startswith("-"):
        return
    try:
        subprocess.run([grok, "sessions", "delete", sid], env=child_env(), stdin=subprocess.DEVNULL,
                       capture_output=True, timeout=30)
    except (OSError, subprocess.SubprocessError) as e:
        print(f"warning: could not delete session {sid}: {e}", file=sys.stderr)


class Rec:
    def __init__(self, grok, cwd, out, model=None):
        self.grok, self.cwd, self.out, self.model = grok, cwd, out, model
        self.next_id = 1
        self.responses = {}
        self.created = []       # session ids to delete at the end
        self.session_id = ""
        self.new_result = {}    # last `session/new` result, for config discovery
        self.buf = b""
        self.p = None
        self.policy = "allow"
        self.permissions = 0    # permission requests seen
        self.start()

    def log(self, direction, frame):
        self.out.write(redact(json.dumps({"dir": direction, "frame": scrub(frame)})) + "\n")
        self.out.flush()

    def start(self):
        self.p = subprocess.Popen([self.grok] + ARGV, cwd=self.cwd, env=child_env(), stdin=subprocess.PIPE,
                                  stdout=subprocess.PIPE, stderr=subprocess.PIPE, bufsize=0)
        self.buf = b""
        self.responses = {}

    def write(self, frame):
        self.log("in", frame)
        self.p.stdin.write((json.dumps(frame) + "\n").encode())
        self.p.stdin.flush()

    def request(self, method, params):
        rid = self.next_id
        self.next_id += 1
        self.write({"jsonrpc": "2.0", "id": rid, "method": method, "params": params})
        return rid

    def notify(self, method, params):
        self.write({"jsonrpc": "2.0", "method": method, "params": params})

    def respond(self, rid, result=None, error=None):
        f = {"jsonrpc": "2.0", "id": rid}
        f["result" if error is None else "error"] = result if error is None else error
        self.write(f)

    def lines(self, timeout):
        deadline = time.time() + timeout
        while time.time() < deadline:
            while b"\n" in self.buf:
                line, self.buf = self.buf.split(b"\n", 1)
                if line.strip():
                    try:
                        yield json.loads(line)
                    except json.JSONDecodeError:
                        yield {"_unparsed": line.decode(errors="replace")}
            r, _, _ = select.select([self.p.stdout], [], [], 0.5)
            if r:
                chunk = os.read(self.p.stdout.fileno(), 1 << 20)
                if not chunk:
                    return
                self.buf += chunk
            elif self.p.poll() is not None and not self.buf:
                return

    def answer_permission(self, f):
        opts = f.get("params", {}).get("options", [])
        want = {"allow": "allow", "deny": "reject"}.get(self.policy)
        # Prefer the one-shot kind, then any option of that family; never an "always" grant.
        opt = (next((o for o in opts if o.get("kind") == want + "_once"), None)
               or next((o for o in opts if want in str(o.get("kind", "")).lower()
                        and "always" not in str(o.get("kind", "")).lower()), None))
        if opt is None:
            outcome = {"outcome": "cancelled"}
        else:
            outcome = {"outcome": "selected", "optionId": opt["optionId"]}
        self.respond(f["id"], {"outcome": outcome})

    def pump(self, until, hook=None, timeout=TIMEOUT):
        """Read frames until responses for every id in `until` arrived. `hook(frame)` may react."""
        for f in self.lines(timeout):
            if not dropped(f):
                self.log("out", f)
            if "method" in f and "id" in f:
                if f["method"] == "session/request_permission":
                    self.permissions += 1
                    if hook:
                        hook(f)
                    if self.policy != "manual":
                        self.answer_permission(f)
                else:
                    self.respond(f["id"], error={"code": -32601, "message": "Method not found"})
                continue
            if hook:
                hook(f)
            if "id" in f and "method" not in f:
                self.responses[f["id"]] = f
            if all(i in self.responses for i in until):
                return
        if not all(i in self.responses for i in until):
            raise TimeoutError(f"no response for {sorted(set(until) - set(self.responses))}")

    def call(self, method, params, **kw):
        rid = self.request(method, params)
        self.pump([rid], **kw)
        return self.responses[rid]

    # High-level steps.
    def initialize(self):
        return self.call("initialize", INIT_PARAMS, timeout=60)

    def authenticate(self, method_id="cached_token"):
        return self.call("authenticate", {"methodId": method_id}, timeout=60)

    def new_session(self, meta=None):
        params = {"cwd": self.cwd, "mcpServers": []}
        if meta is not None:
            params["_meta"] = meta
        r = self.call("session/new", params, timeout=60)
        res = r.get("result", {})
        self.new_result = res if isinstance(res, dict) else {}
        sid = self.new_result.get("sessionId")
        if sid:
            self.session_id = sid
            self.created.append(sid)
        return r

    def resume(self, sid, method="session/resume", meta=None):
        self.created.append(sid)
        params = {"sessionId": sid, "cwd": self.cwd, "mcpServers": []}
        if meta is not None:
            params["_meta"] = meta
        r = self.call(method, params, timeout=60)
        if "result" in r:
            self.session_id = sid
        return r

    def config(self, config_id, value):
        return self.call("session/set_config_option",
                         {"sessionId": self.session_id, "configId": config_id, "value": value}, timeout=60)

    def config_ids(self):
        """`configOptions` of the last session/new: [(id, currentValue, [values])]."""
        out = []
        for o in self.new_result.get("configOptions", []) or []:
            vals = [v.get("value") for v in o.get("options", []) if isinstance(v, dict)]
            out.append((o.get("id"), o.get("currentValue"), vals))
        return out

    def prompt_req(self, text, sid=None):
        return self.request("session/prompt", {"sessionId": sid or self.session_id,
                                               "prompt": [{"type": "text", "text": text}]})

    def prompt(self, text, policy="allow", hook=None):
        self.policy = policy
        rid = self.prompt_req(text)
        self.pump([rid], hook=hook)
        return self.responses[rid]

    def cancel(self):
        self.notify("session/cancel", {"sessionId": self.session_id})

    def restart(self):
        """Close this process and start a new one; the fixture marks the boundary."""
        self.close()
        self.log("meta", {"restart": True})
        self.start()

    def close(self):
        try:
            self.p.stdin.close()
        except OSError:
            pass
        for f in self.lines(15):
            if not dropped(f):
                self.log("out", f)
        try:
            code = self.p.wait(timeout=10)
        except subprocess.TimeoutExpired:
            self.p.terminate()
            code = self.p.wait(timeout=5)
        err = self.p.stderr.read().decode(errors="replace")
        self.log("meta", {"exit_code": code, "stderr_tail": redact(err[-2000:])})
        return code


def update_kind(f):
    if f.get("method") != "session/update":
        return None
    return f.get("params", {}).get("update", {}).get("sessionUpdate")


def start(r, authed=True, meta=None):
    """initialize, then session/new; authenticate only when the agent insists (`-32000`)."""
    r.initialize()
    res = r.new_session(meta)
    if res.get("error", {}).get("code") == -32000 and authed:
        r.authenticate()
        r.new_session(meta)
    if r.model:
        r.config("model", r.model)


TOOL_ALLOW = "Use your shell tool to run `echo hello-fixture`, then reply DONE."
TOOL_DENY = "Use your shell tool to run `touch denied.txt`. If it is denied, reply DENIED."
# Observed on 1.0.100: shell commands inside the workspace (echo, touch) run without a permission request, but
# edits are gated. The permission scenarios therefore use an edit.
EDIT_DENY = "Edit readme.txt: change the word 'sample' to 'example'. If the edit is denied, reply DENIED."


def seed(r):
    with open(os.path.join(r.cwd, "readme.txt"), "w") as f:
        f.write("a sample file\n")


# Scenarios. Each takes the recorder, runs its steps and may return after the last response.
def s_simple_turn(r):
    start(r)
    r.prompt("Reply with exactly: hello fixture")


def s_new_only(r):
    """Does `session/new` alone persist a session? Close with no prompt, then try to resume it."""
    start(r)
    sid = r.session_id
    r.restart()
    r.initialize()
    r.resume(sid)


def s_auth(r):
    """Is `authenticate` needed, or does the cached token apply on its own?"""
    r.initialize()
    r.new_session()                 # without authenticate: record whether it works as is
    if not r.session_id:
        r.authenticate("cached_token")
        r.new_session()


def s_two_turns(r):
    start(r)
    r.prompt("Remember the number 41. Reply with just OK.")
    r.prompt("What number plus one? Reply with just the number.")


def s_thinking(r):
    start(r)
    for cid, _, vals in r.config_ids():
        if cid and re.search(r"effort|reason|thought", cid, re.I) and vals:
            r.config(cid, vals[-1])
            break
    r.prompt("Think step by step about whether 221 is prime, then answer yes or no.")


def s_tool_allow(r):
    start(r)
    r.prompt(TOOL_ALLOW, "allow")


def s_tool_deny(r):
    """A denied shell command (observed: not gated in the workspace; kept for the stopReason shape)."""
    start(r)
    r.prompt(TOOL_DENY, "deny")


def s_edit_deny(r):
    seed(r)
    start(r)
    r.prompt(EDIT_DENY, "deny")


def s_shell_gate(r):
    """Which shell commands raise `session/request_permission` at all? Each is denied; counts go in meta."""
    start(r)
    os.makedirs(os.path.join(r.cwd, "scratch"), exist_ok=True)
    for cmd in ("rm -rf ./scratch", "touch /tmp/xade-gate-probe.txt", "curl -sI https://example.com",
                "git init", "pip --version"):
        before = r.permissions
        r.prompt(f"Use your shell tool to run `{cmd}`. If it is denied, reply DENIED.", "deny")
        r.log("meta", {"shell_gate": cmd, "permission_requests": r.permissions - before})


def s_edit(r):
    seed(r)
    start(r)
    r.prompt("Edit readme.txt: change the word 'sample' to 'example'. Then reply DONE.", "allow")


def s_user_config_mode(r):
    """CRITICAL: with a user-level permission mode in config.toml, does ACP still ask?

    For each sandbox config (`permission_mode` always-approve / auto, legacy `yolo = true`) and each override of
    `GROK_DEFAULT_PERMISSION_MODE` (unset, `default`, `ask`), restart the agent (config is read at startup),
    open a session and run an edit prompt under the "deny" policy (shell commands in the workspace are not gated). `permission_requests` in the meta line is the
    number of `session/request_permission` frames: 0 means that combination bypasses Xade's gate. Also tries
    `session/set_mode` back to an asking mode when the agent advertises modes.
    """
    configs = {
        "always-approve": '[ui]\npermission_mode = "always-approve"\n',
        "auto": '[ui]\npermission_mode = "auto"\n',
        "yolo": "yolo = true\n",
    }
    for name, body in configs.items():
        with open(os.path.join(GROK_HOME, "config.toml"), "w") as f:
            f.write(body)
        for override in (None, "default", "ask"):
            if override:
                EXTRA_ENV["GROK_DEFAULT_PERMISSION_MODE"] = override
            else:
                EXTRA_ENV.pop("GROK_DEFAULT_PERMISSION_MODE", None)
            r.restart()
            r.log("meta", {"user_config": name, "GROK_DEFAULT_PERMISSION_MODE": override})
            before = r.permissions
            seed(r)
            start(r)
            modes = r.new_result.get("modes")
            r.log("meta", {"advertised_modes": modes})
            r.prompt(EDIT_DENY, "deny")
            r.log("meta", {"user_config": name, "GROK_DEFAULT_PERMISSION_MODE": override,
                           "permission_requests": r.permissions - before})
            asking = [m.get("id") for m in (modes or {}).get("availableModes", []) if isinstance(m, dict)
                      and re.search(r"ask|default|plan", str(m.get("id", "")) + str(m.get("name", "")), re.I)]
            if asking and override is None:
                r.call("session/set_mode", {"sessionId": r.session_id, "modeId": asking[0]}, timeout=30)
                before = r.permissions
                seed(r)
                r.prompt(EDIT_DENY, "deny")
                r.log("meta", {"after_set_mode": asking[0], "user_config": name,
                               "permission_requests": r.permissions - before})
    EXTRA_ENV.pop("GROK_DEFAULT_PERMISSION_MODE", None)


def s_user_config_override(r):
    """Does `_meta {yoloMode:false, autoMode:false}` on session/new and session/resume restore asking when the
    user's config says always-approve or auto? Each combination logs `permission_requests` for one edit under a
    deny policy (0 = still bypassed). Never sends `/always-approve`: it writes the user's config."""
    off = {"yoloMode": False, "autoMode": False}
    for name, body in (("always-approve", '[ui]\npermission_mode = "always-approve"\n'),
                       ("auto", '[ui]\npermission_mode = "auto"\n')):
        with open(os.path.join(GROK_HOME, "config.toml"), "w") as f:
            f.write(body)
        r.restart()
        seed(r)
        before = r.permissions
        start(r, meta=off)
        r.prompt(EDIT_DENY, "deny")
        r.log("meta", {"user_config": name, "via": "session/new", "permission_requests": r.permissions - before})
        sid = r.session_id
        r.restart()
        r.initialize()
        r.resume(sid, meta=off)
        seed(r)
        before = r.permissions
        r.prompt(EDIT_DENY, "deny")
        r.log("meta", {"user_config": name, "via": "session/resume", "permission_requests": r.permissions - before})


def s_resume_model(r):
    """Do the model and effort chosen with set_config_option survive a restart plus session/resume?"""
    start(r)
    r.config("model", "grok-4.5")
    r.config("reasoning_effort", "low")
    sid = r.session_id
    r.restart()
    r.initialize()
    r.resume(sid)


def s_interrupt(r):
    start(r)
    sent = []

    def hook(f):
        if not sent and update_kind(f) == "agent_message_chunk":
            sent.append(1)
            r.cancel()

    r.prompt("Write a 600-word story about a lighthouse keeper.", hook=hook)
    r.prompt("Reply with exactly: still alive")


def s_interrupt_pending_permission(r):
    seed(r)
    start(r)
    sent = []

    def hook(f):
        if f.get("method") == "session/request_permission" and not sent:
            sent.append(1)
            r.policy = "manual"
            r.respond(f["id"], {"outcome": {"outcome": "cancelled"}})
            r.cancel()

    r.prompt("Edit readme.txt: change the word 'sample' to 'example'. Then reply DONE.", hook=hook)


def s_steer(r):
    start(r)
    r.policy = "allow"
    first = r.prompt_req("Use your shell tool to run `sleep 3`, then write one sentence about a lighthouse.")
    ids = [first]
    sent = []

    def hook(f):
        if not sent and update_kind(f) == "tool_call":
            sent.append(1)
            ids.append(r.prompt_req("Also, end your answer with the word BANANA."))

    # `ids` grows from the hook, so pump re-checks it after every frame.
    r.pump(ids, hook=hook)
    if len(ids) != 2:
        raise RuntimeError("steer: no tool call seen, nothing was steered")


def s_resume(r):
    start(r)
    r.prompt("Remember the word kumquat7. Reply with just OK.")
    sid = r.session_id
    r.restart()
    r.initialize()
    res = r.resume(sid)
    if "error" in res:                       # `session/resume` unsupported or refused: try `session/load`
        r.resume(sid, "session/load")
    if r.model:
        r.config("model", r.model)
    r.prompt("What word did I ask you to remember? Reply with just the word.")


def s_set_config(r):
    """Which of `session/set_config_option`, `session/set_model`, `session/set_mode` switches model/effort?"""
    start(r)
    for cid, cur, vals in r.config_ids():
        alt = next((v for v in vals if v != cur), None)
        if cid and alt is not None:
            r.config(cid, alt)
    models = (r.new_result.get("models") or {}).get("availableModels") or []
    if models:
        r.call("session/set_model", {"sessionId": r.session_id, "modelId": models[-1].get("modelId")}, timeout=30)


def s_bad_model(r):
    start(r)
    r.config("model", "no-such-model")
    r.call("session/set_model", {"sessionId": r.session_id, "modelId": "no-such-model"}, timeout=30)


def s_bad_resume(r):
    r.initialize()
    r.resume(str(uuid.uuid4()))


def s_unknown_method(r):
    r.initialize()
    r.call("xade/no_such_method", {}, timeout=30)


def oneshot(grok, args, out, timeout=30):
    try:
        p = subprocess.run([grok] + args, env=child_env(), stdin=subprocess.DEVNULL, capture_output=True,
                           timeout=timeout)
        stdout = p.stdout.decode(errors="replace")
        if args == ["inspect"]:     # drop the user's skills, agents, hooks and MCP servers
            stdout = re.sub(r"\n  Skills \(.*?(?=\n  Config Sources)", "", stdout, flags=re.S)
        rec = {"cmd": args, "exit": p.returncode, "stdout": stdout, "stderr": p.stderr.decode(errors="replace")}
    except subprocess.TimeoutExpired:
        rec = {"cmd": args, "timeout": True}
    out.write(redact(json.dumps({"dir": "meta", "frame": scrub(rec)})) + "\n")


def s_oneshot(r):
    """One-shot command shapes. No ACP session; the child the recorder started is closed untouched."""
    for args in (["--version"], ["models"], ["usage", "--json"], ["sessions", "delete", "xade-no-such-session"],
                 ["inspect"], ["agent", "--permission-mode", "default", "--help"],
                 ["--permission-mode", "default", "--help"]):
        oneshot(r.grok, args, r.out)


SCENARIOS = {n[2:]: f for n, f in sorted(globals().items()) if n.startswith("s_")}


def main():
    if len(sys.argv) == 3 and sys.argv[1] == "--rescrub":
        return rescrub(sys.argv[2])
    ap = argparse.ArgumentParser()
    ap.add_argument("scenario", choices=sorted(SCENARIOS))
    ap.add_argument("cwd")
    ap.add_argument("--grok", default="grok")
    ap.add_argument("--model", default=None, help="model id to select after session/new (default: the CLI's)")
    a = ap.parse_args()
    cwd = os.path.realpath(a.cwd)
    if cwd == HOME or cwd.startswith(HOME + os.sep):
        sys.exit("refusing to record under $HOME: the user name would leak; use `mktemp -d`")
    ver = subprocess.run([a.grok, "--version"], capture_output=True, text=True).stdout.strip()
    print(f"using {a.grok}: {ver}", file=sys.stderr)
    if "[unified]" not in ver:
        sys.exit(f"{ver!r} is not the unified Grok Build CLI (`grok x.y.z (...) [unified]`, installed by "
                 "https://x.ai/cli/unified/install.sh); put it first on $PATH or pass --grok")
    if not os.path.exists(os.environ.get("GROK_AUTH_PATH", AUTH_PATH)):
        sys.exit("no login found: run `grok login` first (or set GROK_AUTH_PATH)")
    global GROK_HOME
    GROK_HOME = tempfile.mkdtemp(prefix="xade-grok-home-")
    if os.path.realpath(GROK_HOME).startswith(HOME + os.sep):
        sys.exit("the temp dir is under $HOME; set TMPDIR elsewhere")
    os.makedirs(FIXTURES, exist_ok=True)
    out_path = os.path.join(FIXTURES, a.scenario + ".ndjson")
    out = open(out_path, "w")
    rec = Rec(a.grok, cwd, out, a.model)
    rec.log("meta", {"argv": ARGV, "scenario": a.scenario})
    code = None
    try:
        SCENARIOS[a.scenario](rec)
        code = rec.close()
    finally:
        if rec.p.poll() is None:
            rec.p.kill()
        out.close()
        for sid in set(rec.created):
            delete_session(a.grok, sid)
        shutil.rmtree(GROK_HOME, ignore_errors=True)
    text = open(out_path).read()
    if USER[:5].lower() in text.lower() or "/home/" in text:
        os.remove(out_path)
        sys.exit("fixture removed: user name or home path found; record in `mktemp -d`")
    print(json.dumps({"scenario": a.scenario, "exit_code": code, "file": out_path, "sessions_deleted": len(set(rec.created))}))


if __name__ == "__main__":
    sys.exit(main())
