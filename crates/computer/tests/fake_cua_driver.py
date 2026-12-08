"""A stand-in for cua-driver that replays ../fixtures and records what it was asked.

Run as `python fake_cua_driver.py --fake-dir DIR <cua-driver arguments>`. A test steers it
with DIR/scenario.json and reads DIR/calls.jsonl and DIR/spawns.jsonl.
"""

import json
import os
import sys
import threading
import time

FIXTURES = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "fixtures")
state_dir, args = sys.argv[2], sys.argv[3:]
UP = os.path.join(state_dir, "up")


def path(name):
    return os.path.join(state_dir, name)


def fixture(name):
    with open(os.path.join(FIXTURES, name + ".json"), encoding="utf-8") as f:
        return json.load(f)


def append(name, value):
    with open(path(name), "a", encoding="utf-8") as f:
        f.write(json.dumps(value) + "\n")


def scenario():
    try:
        with open(path("scenario.json"), encoding="utf-8") as f:
            return json.load(f)
    except OSError:
        return {}


append("spawns.jsonl", {
    "args": args,
    "telemetry": os.environ.get("CUA_DRIVER_RS_TELEMETRY_ENABLED"),
    "updates": os.environ.get("CUA_DRIVER_RS_UPDATE_CHECK"),
})
command = args[0]

if command == "serve":
    open(UP, "w").close()
    ended = threading.Event()
    threading.Thread(target=lambda: (sys.stdin.read(), ended.set()), daemon=True).start()
    while os.path.exists(UP) and not ended.is_set():
        time.sleep(0.02)
    sys.exit(0)
if command == "status":
    sys.exit(0 if os.path.exists(UP) else 1)
if command == "stop":
    if os.path.exists(UP):
        os.remove(UP)
    sys.exit(0)

front = None
used = {}


def windows(arguments):
    reply = fixture("list_windows")
    recorded = reply["structuredContent"]["windows"][0]
    # The recording has TextEdit alone; the tests also need another app and Xade in front.
    recorded["z_index"] = 2
    listed = [
        {**recorded, "pid": 4242, "window_id": 99, "app_name": "xade", "title": "Workspace", "z_index": 3},
        recorded,
        {**recorded, "pid": 502, "window_id": 12, "app_name": "Notes", "title": "Shopping", "z_index": 1},
    ]
    listed += scenario().get("extra_windows", [])
    for window in listed:
        if window["window_id"] == front:
            window["z_index"] = 100
    if "pid" in arguments:
        listed = [w for w in listed if w["pid"] == arguments["pid"]]
    else:
        listed = [w for w in listed if w["layer"] == 0]
    reply["structuredContent"]["windows"] = listed
    return reply


def call(name, arguments):
    global front
    queue = scenario().get("replies", {}).get(name, [])
    index = used.get(name, 0)
    used[name] = index + 1
    if index < len(queue):
        return fixture(queue[index])
    if name == "list_windows":
        return windows(arguments)
    if name == "get_window_state":
        if not arguments.get("include_accessibility_tree", True):
            return fixture("screenshot_only")
        if arguments.get("include_screenshot", True):
            return fixture("window_state_screenshot")
        return fixture("window_state")
    if name == "bring_to_front" and not scenario().get("stuck_front"):
        front = arguments["window_id"]
    return fixture("action_ok")


for line in sys.stdin:
    message = json.loads(line)
    if "id" not in message:
        continue
    if message["method"] == "initialize":
        result = fixture("initialize")
    else:
        params = message["params"]
        append("calls.jsonl", {"name": params["name"], "arguments": params["arguments"]})
        if params["name"] in scenario().get("hang", []):
            continue
        result = call(params["name"], params["arguments"])
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": message["id"], "result": result}) + "\n")
    sys.stdout.flush()
