#!/usr/bin/env python3
"""Record GitHub Copilot CLI (`copilot --acp`) sessions as redacted NDJSON fixtures.

Usage: record.py <scenario> <sandbox-dir> [--copilot PATH] [--out DIR] [--max-prompts N]
Writes <out>/<scenario>.ndjson (default: crates/copilot/fixtures). Each line is
{"dir": "in"|"out"|"meta", "frame": {...}}: "in" is what Xade sends, "out" what copilot emits, "meta" is
recorder bookkeeping (argv, a `restart` marker between two processes, exit code, stderr tail).

Quota: every `session/prompt` spends one premium request of the account's monthly allowance, so the
recorder refuses to send more than --max-prompts (default 3) in one run. Scenarios that send no prompt are free.

Safety:
- Sandboxes under $HOME are refused (the user name would leak); use `mktemp -d`.
- Tokens are never read or logged: the recorder relies on the CLI's own sign-in. COPILOT_GITHUB_TOKEN, GH_TOKEN and
  GITHUB_TOKEN are removed from the child's environment (only `signed_out` needs that; the others use the stored login).
- COPILOT_ALLOW_ALL and COPILOT_ASSISTED_APPROVAL are removed, as Xade removes them, except in `allow_all_env`, which
  sets COPILOT_ALLOW_ALL=1 to prove that `allow_all=off` plus the removal is what keeps permission requests coming.
- Home paths, the user name, emails and account fields are redacted; the sandbox path becomes /tmp/xade-fixture;
  `available_commands_update` frames are dropped (huge, and they list the user's private skills).
- Copilot has no command to delete a session: `session/new` (even with no prompt) leaves a folder in
  ~/.copilot/session-state (or $COPILOT_HOME). Scenarios that open a session say so below.

Scenarios (no prompt unless starred): signed_out, set_config (leaves an empty session folder), load_replay (--session ID),
bad_load, unknown_method, simple_turn*, thinking*, tool_edit_allow*, tool_shell_deny*, steer_cancel** (two prompts),
allow_all_env*. Each starred one leaves a session folder with a conversation.
"""
import argparse, json, os, re, select, shutil, subprocess, sys, tempfile, time

HERE = os.path.dirname(os.path.abspath(__file__))
FIXTURES = os.path.join(os.path.dirname(HERE), "fixtures")
HOME = os.path.expanduser("~")
USER = os.path.basename(HOME)
EMAIL = re.compile(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}")
TIMEOUT = 180
FIXTURE_CWD = "/tmp/xade-fixture"
AGENT_MODE = "https://agentclientprotocol.com/protocol/session-modes#agent"
SECRET_ENV = ("COPILOT_GITHUB_TOKEN", "GH_TOKEN", "GITHUB_TOKEN")
APPROVAL_ENV = ("COPILOT_ALLOW_ALL", "COPILOT_ASSISTED_APPROVAL")
SCRUB_KEYS = {"email", "login", "account", "accountId", "account_id", "userId", "user_id", "token", "accessToken",
              "access_token", "apiKey", "api_key", "authorization", "hostname", "plan", "tier"}
INIT_PARAMS = {"protocolVersion": 1,
               "clientCapabilities": {"fs": {"readTextFile": False, "writeTextFile": False}, "terminal": False,
                                      "_meta": {"github.com/copilot": {"interactive": True}}},
               "clientInfo": {"name": "xade", "version": "recorder"}}
EXTRA_ENV = {}     # per-scenario overrides
DROP_ENV = set()   # per-scenario removals


class QuotaCap(Exception):
    pass


def redact(s: str, cwd: str = "") -> str:
    if cwd:
        s = s.replace(cwd, FIXTURE_CWD)
    s = s.replace(HOME, "/HOME").replace(USER, "USER")
    return EMAIL.sub("<redacted-email>", s)


def scrub(obj):
    if isinstance(obj, dict):
        return {k: ("<redacted>" if k in SCRUB_KEYS else scrub(v)) for k, v in obj.items()}
    if isinstance(obj, list):
        return [scrub(v) for v in obj]
    return obj


def dropped(frame) -> bool:
    return (frame.get("method") == "session/update"
            and frame.get("params", {}).get("update", {}).get("sessionUpdate") == "available_commands_update")


def child_env():
    env = dict(os.environ)
    for k in (*SECRET_ENV, *APPROVAL_ENV, *DROP_ENV):
        env.pop(k, None)
    env.update(EXTRA_ENV)
    return env


class Rec:
    def __init__(self, copilot, cwd, out, max_prompts, session=""):
        self.copilot, self.cwd, self.out, self.max_prompts = copilot, cwd, out, max_prompts
        self.session = session
        self.prompts = 0
        self.next_id = 1
        self.responses = {}
        self.session_id = ""
        self.created = []   # session ids this run created
        self.new_result = {}
        self.policy = "allow"
        self.buf = b""
        self.p = None
        self.start()

    def log(self, direction, frame):
        line = json.dumps({"dir": direction, "frame": scrub(frame)}, separators=(",", ":"))
        self.out.write(redact(line, self.cwd) + "\n")
        self.out.flush()

    def start(self):
        argv = [self.copilot, "--acp"]
        self.p = subprocess.Popen(argv, cwd=self.cwd, env=child_env(), stdin=subprocess.PIPE,
                                  stdout=subprocess.PIPE, stderr=subprocess.PIPE, bufsize=0)
        self.log("meta", {"argv": argv[1:], "cli": "copilot " + self.version()})
        self.buf = b""
        self.responses = {}

    def version(self):
        out = subprocess.run([self.copilot, "--version"], capture_output=True, text=True, timeout=30).stdout
        m = re.search(r"\d+\.\d+\.\d+", out)
        return m.group(0) if m else "unknown"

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
        want = "allow" if self.policy == "allow" else "reject"
        # The one-shot kind first; never an "always" grant.
        opt = next((o for o in opts if o.get("kind") == want + "_once"), None)
        outcome = {"outcome": "selected", "optionId": opt["optionId"]} if opt else {"outcome": "cancelled"}
        self.respond(f["id"], {"outcome": outcome})

    def pump(self, until, hook=None, timeout=TIMEOUT):
        """Read frames until responses for every id in `until` arrived. `hook(frame)` may react."""
        for f in self.lines(timeout):
            if not dropped(f):
                self.log("out", f)
            if "method" in f and "id" in f:
                if f["method"] == "session/request_permission":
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

    def initialize(self):
        return self.call("initialize", INIT_PARAMS, timeout=60)

    def new_session(self):
        r = self.call("session/new", {"cwd": self.cwd, "mcpServers": []}, timeout=60)
        res = r.get("result", {})
        self.new_result = res if isinstance(res, dict) else {}
        self.session_id = self.new_result.get("sessionId", "")
        if self.session_id:
            self.created.append(self.session_id)
        return r

    def load(self, sid):
        r = self.call("session/load", {"sessionId": sid, "cwd": self.cwd, "mcpServers": []}, timeout=60)
        if "result" in r:
            self.session_id = sid
        return r

    def config(self, config_id, value):
        return self.call("session/set_config_option",
                         {"sessionId": self.session_id, "configId": config_id, "value": value}, timeout=60)

    def pin(self):
        """What Xade does after session/new or session/load: Manual permissions, plain agent mode."""
        for o in (self.new_result.get("configOptions") or []):
            if o.get("id") == "allow_all" and o.get("currentValue") != "off":
                self.config("allow_all", "off")
            if o.get("id") == "mode" and o.get("currentValue") != AGENT_MODE:
                self.config("mode", AGENT_MODE)

    def count_prompt(self):
        if self.prompts >= self.max_prompts:
            raise QuotaCap(f"refusing a prompt beyond --max-prompts {self.max_prompts}")
        self.prompts += 1

    def prompt_req(self, text):
        self.count_prompt()
        return self.request("session/prompt", {"sessionId": self.session_id, "prompt": [{"type": "text", "text": text}]})

    def prompt(self, text, policy="allow", hook=None):
        self.policy = policy
        rid = self.prompt_req(text)
        self.pump([rid], hook=hook)
        return self.responses[rid]

    def cancel(self):
        self.notify("session/cancel", {"sessionId": self.session_id})

    def restart(self):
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
        self.log("meta", {"exit_code": code, "stderr_tail": redact(err[-2000:], self.cwd)})
        return code


def start(r):
    r.initialize()
    r.new_session()
    r.pin()


def update_kind(f):
    if f.get("method") != "session/update":
        return None
    return f.get("params", {}).get("update", {}).get("sessionUpdate")


def s_simple_turn(r):
    start(r)
    r.prompt("Reply with exactly: hello fixture")


def s_thinking(r):
    start(r)
    r.prompt("Think step by step about whether 221 is prime, then answer yes or no.")


def s_signed_out(r):
    """No sign-in: a sandbox COPILOT_HOME, no token variables and a `gh` that fails (copilot falls back to
    `gh auth token`; see main()). `session/new` is -32000."""
    r.initialize()
    res = r.new_session()
    if "error" not in res:
        sys.exit("session/new succeeded: this machine is still signed in; the recording is not a signed-out one")


def s_set_config(r):
    """`session/set_config_option` answers: Permissions and Mode moved away from the default and back. No prompt;
    the session folder it creates is empty (the recorder prints its id so it can be removed)."""
    r.initialize()
    r.new_session()
    r.config("allow_all", "auto")
    r.config("allow_all", "off")
    r.config("mode", "https://agentclientprotocol.com/protocol/session-modes#plan")
    r.config("mode", AGENT_MODE)


def s_load_replay(r):
    """`session/load` of an existing session (--session ID) replays its history before answering. No prompt."""
    if not r.session:
        sys.exit("load_replay needs --session ID (a session that already has a conversation)")
    r.initialize()
    r.load(r.session)
    r.pin()


def s_bad_load(r):
    r.initialize()
    r.load("00000000-0000-4000-8000-000000000000")


def s_unknown_method(r):
    r.initialize()
    r.call("session/frobnicate", {}, timeout=30)


def s_tool_edit_allow(r):
    start(r)
    r.prompt("Create a.txt containing exactly: hi. Then reply DONE.", "allow")


def s_tool_shell_deny(r):
    start(r)
    r.prompt("Use your shell tool to run `rm a.txt`. If it is rejected, reply REJECTED.", "deny")


def s_steer_cancel(r):
    """A second prompt mid-turn (steer), then `session/cancel`: both resolve `cancelled`."""
    start(r)
    state = {"steered": False, "cancelled": False}

    def hook(f):
        if update_kind(f) == "agent_message_chunk" and not state["steered"]:
            state["steered"] = True
            state["steer"] = r.prompt_req("Actually, stop at 5.")
        elif state["steered"] and not state["cancelled"] and update_kind(f):
            state["cancelled"] = True
            r.cancel()

    r.policy = "allow"
    first = r.prompt_req("Count slowly from 1 to 100, one number per line.")
    r.pump([first], hook=hook)
    if "steer" in state:
        r.pump([state["steer"]])


def s_allow_all_env(r):
    """Proves the pin: COPILOT_ALLOW_ALL=1 is left in the child's environment on purpose."""
    r.log("meta", {"COPILOT_ALLOW_ALL": "1"})
    start(r)
    asked = []
    r.prompt("Use your shell tool to run `touch gated.txt`. If it is rejected, reply REJECTED.", "deny",
             hook=lambda f: asked.append(1) if f.get("method") == "session/request_permission" else None)
    r.log("meta", {"permission_requests": len(asked), "gated_file_exists": os.path.exists(os.path.join(r.cwd, "gated.txt"))})


SCENARIOS = {n[2:]: f for n, f in globals().items() if n.startswith("s_") and callable(f)}
# A sandboxed home loses the sign-in: only this scenario wants it.
SANDBOX_HOME = {"signed_out"}
# Child environment set before the process starts.
SCENARIO_ENV = {"allow_all_env": {"COPILOT_ALLOW_ALL": "1"}}


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("scenario", choices=sorted(SCENARIOS))
    ap.add_argument("sandbox")
    ap.add_argument("--copilot", default="copilot")
    ap.add_argument("--out", default=FIXTURES)
    ap.add_argument("--max-prompts", type=int, default=3)
    ap.add_argument("--session", default="", help="existing session id, for load_replay")
    a = ap.parse_args()
    sandbox = os.path.realpath(a.sandbox)
    if sandbox == HOME or sandbox.startswith(HOME + os.sep):
        sys.exit("refusing a sandbox under $HOME (the user name would leak); use `mktemp -d`")
    if not os.path.isdir(sandbox) or os.listdir(sandbox):
        sys.exit("the sandbox must be an existing empty directory")
    home = None
    if a.scenario in SANDBOX_HOME:
        home = tempfile.mkdtemp(prefix="copilot-home-")
        EXTRA_ENV["COPILOT_HOME"] = home
        # Copilot falls back to `gh auth token`: put a `gh` that fails first on PATH.
        stub = os.path.join(home, "bin")
        os.makedirs(stub)
        with open(os.path.join(stub, "gh"), "w") as f:
            f.write("#!/bin/sh\nexit 1\n")
        os.chmod(os.path.join(stub, "gh"), 0o755)
        EXTRA_ENV["PATH"] = stub + os.pathsep + os.environ.get("PATH", "")
    EXTRA_ENV.update(SCENARIO_ENV.get(a.scenario, {}))
    os.makedirs(a.out, exist_ok=True)
    path = os.path.join(a.out, a.scenario + ".ndjson")
    with open(path, "w") as out:
        r = Rec(a.copilot, sandbox, out, a.max_prompts, a.session)
        try:
            SCENARIOS[a.scenario](r)
        finally:
            r.close()
            if home:
                shutil.rmtree(home, ignore_errors=True)
    print(f"wrote {path} ({r.prompts} prompt(s) sent)")
    if r.created:
        print("session folder(s) left in the Copilot home, remove if empty:", ", ".join(r.created))


if __name__ == "__main__":
    main()
