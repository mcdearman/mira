"""An agent's side of trying Mira Live: through the relay, it looks at the game on the phone,
moves something in it, and says how long that took.

    python3 android/mira_live/agent.py http://127.0.0.1:7890/mcp <agent token> <out folder>

Prints what it did, with timings, and keeps the game's own screenshots, before and after, in
the out folder. Only the standard library, so it runs anywhere CI does.
"""

import base64
import json
import sys
import time
import urllib.error
import urllib.request

url, token, out = sys.argv[1], sys.argv[2], sys.argv[3]
next_id = 0


def call(method, params=None):
    """One JSON-RPC request through the relay; returns its result and how long it took."""
    global next_id
    next_id += 1
    body = json.dumps({"jsonrpc": "2.0", "id": next_id, "method": method, "params": params or {}}).encode()
    request = urllib.request.Request(url, body, {"Content-Type": "application/json", "Authorization": "Bearer " + token, "User-Agent": "mira-live-try"})
    began = time.monotonic()
    with urllib.request.urlopen(request, timeout=120) as answer:
        said = json.loads(answer.read())
    took = time.monotonic() - began
    if "error" in said:
        raise RuntimeError(f"{method}: {said['error']}")
    return said["result"], took


def tool(name, arguments=None):
    result, took = call("tools/call", {"name": "mira_" + name, "arguments": arguments or {}})
    if result.get("isError"):
        raise RuntimeError(f"mira_{name}: {result['content']}")
    return result["content"], took


def text(content):
    return json.loads(next(part["text"] for part in content if part["type"] == "text"))


def shoot(name):
    """The game's own screenshot, kept as name.png; a game that draws nothing has none."""
    try:
        content, took = tool("screenshot", {"width": 640})
    except RuntimeError as err:
        print(f"{name}: no screenshot: {err}")
        return
    picture(name, content)
    print(f"{name}: screenshot in {took * 1000:.0f} ms")


def picture(name, content):
    for part in content:
        if part["type"] == "image":
            with open(f"{out}/{name}.png", "wb") as f:
                f.write(base64.b64decode(part["data"]))
            return
    print(f"{name}: no picture came back")


ok = True
for attempt in range(40):
    try:
        _, took = call("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "mira-live-try", "version": "0"}})
        break
    except (urllib.error.URLError, RuntimeError, ConnectionError) as err:
        print(f"not yet: {err}")
        time.sleep(3)
else:
    print("RESULT: the game never answered through the relay")
    sys.exit(0)
print(f"initialize through the relay: {took * 1000:.0f} ms")

times = []
for _ in range(10):
    _, took = tool("status")
    times.append(took)
print("status round trips (ms): " + ", ".join(f"{t * 1000:.0f}" for t in times))
status = text(tool("status")[0])
print(f"the game is on frame {status['frame']}, with {status['entities']} entities")
print(f"paused: {status.get('paused')}, seconds: {status.get('seconds')}")

shoot("agent-before")

named = text(tool("entities", {"with": "mira.Name", "limit": 500})[0])["entities"]
entity = None
for row in named:
    name = text(tool("get", {"entity": row["entity"], "component": "mira.Name"})[0])
    if "Low wall" in json.dumps(name):
        entity = row["entity"]
        break
if entity is None:
    print(f"RESULT: no entity named Low wall among {len(named)} named")
    sys.exit(0)
before = text(tool("get", {"entity": entity, "component": "mira.Transform"})[0])
print("Low wall before: " + json.dumps(before)[:300])
moved = json.loads(json.dumps(before))
began = time.monotonic()
# Three metres up, written in the shape the game gave it in.
translation = moved["translation"]
if isinstance(translation, dict):
    translation["y"] = translation["y"] + 3.0
else:
    translation[1] = translation[1] + 3.0
_, took = tool("set", {"entity": entity, "component": "mira.Transform", "value": moved})
print(f"moved the Low wall up 3 m: {took * 1000:.0f} ms")
after = text(tool("get", {"entity": entity, "component": "mira.Transform"})[0])
print("Low wall after: " + json.dumps(after)[:300])
shoot("agent-after")
print(f"from asking to a picture of it moved: {(time.monotonic() - began) * 1000:.0f} ms")
print("RESULT: moved through the relay")
