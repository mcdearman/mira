#!/usr/bin/env python3
"""A stand-in for the agent playing an actor in a rehearsal (`mira-live --rehearsal`), for
trying the rehearsal where Claude Code isn't installed or signed in (a test machine, CI).

Mira Live runs it as it would run `claude` for an actor (MIRA_AGENT=...): it reads the
game's MCP address and token from `--mcp-config` and the actor's name from the instructions
(`--append-system-prompt`), really calls the game's tools, and prints what it does in Claude
Code's stream-json. It is no actor: it reads the note by a few rules a little past the
engine's own first guess (a hesitant actor also looks at the other one before moving, and
says their line at the mark), and writes one beat with `mira_actor_beat`, as a real agent
would. It waits a second first, as a model would take a moment.
"""

import json
import re
import sys
import time
import urllib.request


def say(line):
    print(json.dumps(line), flush=True)


def main():
    args = sys.argv[1:]
    asked = args[args.index("-p") + 1] if "-p" in args else ""
    told = args[args.index("--append-system-prompt") + 1] if "--append-system-prompt" in args else ""
    servers = json.loads(args[args.index("--mcp-config") + 1])["mcpServers"]["mira"]
    url, auth = servers["url"], servers["headers"]["Authorization"]
    name = (re.search(r"playing (\w+)", told) or re.search(r"(\w+)", "actor")).group(1)
    say({"type": "system", "subtype": "init", "session_id": f"stand-in-{name.lower()}"})
    calls = [0]

    def tool(tool_name, arguments):
        calls[0] += 1
        use = f"tool-{calls[0]}"
        say({"type": "stream_event", "event": {"type": "content_block_start", "content_block": {"type": "tool_use", "id": use, "name": f"mcp__mira__{tool_name}"}}})
        say({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "input_json_delta", "partial_json": json.dumps(arguments)}}})
        body = json.dumps({"jsonrpc": "2.0", "id": calls[0], "method": "tools/call", "params": {"name": tool_name, "arguments": arguments}}).encode()
        request = urllib.request.Request(url, data=body, headers={"Content-Type": "application/json", "Accept": "application/json, text/event-stream", "Authorization": auth})
        with urllib.request.urlopen(request, timeout=60) as answer:
            result = json.loads(answer.read()).get("result", {})
        words = "".join(part.get("text", "") for part in result.get("content", []))
        say({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": use, "content": words, "is_error": bool(result.get("isError"))}]}})
        return words

    def text(words):
        say({"type": "stream_event", "event": {"type": "content_block_start", "content_block": {"type": "text"}}})
        say({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": words}}})

    time.sleep(1.0)
    seen = json.loads(tool("mira_actors", {}) or "{}")
    me = next((actor for actor in seen.get("actors", []) if actor.get("name") == name), {})
    others = [actor["name"] for actor in seen.get("actors", []) if actor.get("name") != name]
    beat = dict(me.get("beat") or {})
    note = asked.lower()
    change = {}
    if any(word in note for word in ("hesitant", "unsure", "reluctant")):
        change.update({"pace": 0.55, "pause": 1.6, "stops": 1, "tension": 0.75, "gaze": "floor"})
        if others:
            change["glance"] = others[0]
    if "window" in note:
        change["go_to"] = "window"
    if "door" in note:
        change["go_to"] = "door"
    if "table" in note:
        change["go_to"] = "table"
    if name == "Marcus" and change.get("go_to") == "window":
        change.update({"line": "I can't.", "line_when": "arrive", "face": others[0] if others else ""})
    if not change:
        change = {key: beat[key] for key in ("go_to",) if key in beat}
    tool("mira_actor_beat", {"actor": name, "beat": change})
    words = ", ".join(f"{key} {value}" for key, value in change.items())
    text(f"Taking it: {words}.")
    say({"type": "result", "subtype": "success", "result": ""})


if __name__ == "__main__":
    main()
