#!/usr/bin/env python3
"""A stand-in for Claude Code, for trying Mira Live's line to the agent where Claude Code
isn't installed or signed in (a test machine, CI). Mira Live runs it as it would run
`claude` (MIRA_AGENT=scripts/live-stand-in-agent.py): it reads the game's MCP address and
token from `--mcp-config`, really calls the game's tools, and prints what it does in Claude
Code's stream-json, so the window shows each tool used and the panes it opens.

It knows one thing to do: asked about the player, it opens panes on the player (where it
is, how far forward it has gone, a map following it); asked anything else, it says what it
can do in a note.
"""

import json
import sys
import time
import urllib.request


def say(line):
    print(json.dumps(line), flush=True)


def main():
    args = sys.argv[1:]
    asked = args[args.index("-p") + 1] if "-p" in args else ""
    servers = json.loads(args[args.index("--mcp-config") + 1])["mcpServers"]["mira"]
    url, auth = servers["url"], servers["headers"]["Authorization"]
    say({"type": "system", "subtype": "init", "session_id": "stand-in"})
    calls = [0]

    def tool(name, arguments):
        calls[0] += 1
        use = f"tool-{calls[0]}"
        say({"type": "stream_event", "event": {"type": "content_block_start", "content_block": {"type": "tool_use", "id": use, "name": f"mcp__mira__{name}"}}})
        say({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "input_json_delta", "partial_json": json.dumps(arguments)}}})
        body = json.dumps({"jsonrpc": "2.0", "id": calls[0], "method": "tools/call", "params": {"name": name, "arguments": arguments}}).encode()
        request = urllib.request.Request(url, data=body, headers={"Content-Type": "application/json", "Accept": "application/json, text/event-stream", "Authorization": auth})
        with urllib.request.urlopen(request, timeout=60) as answer:
            result = json.loads(answer.read()).get("result", {})
        words = "".join(part.get("text", "") for part in result.get("content", []))
        say({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": use, "content": words, "is_error": bool(result.get("isError"))}]}})
        time.sleep(0.4)
        return words

    def text(words):
        say({"type": "stream_event", "event": {"type": "content_block_start", "content_block": {"type": "text"}}})
        for word in words.split(" "):
            say({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": word + " "}}})
            time.sleep(0.02)

    tool("mira_status", {})
    if any(word in asked.lower() for word in ("player", "where", "speed", "me")):
        tool("mira_pane_open", {
            "id": "player", "kind": "watch", "title": "You",
            "rows": [
                {"label": "position", "named": "Player", "component": "mira.Transform", "path": "translation"},
                {"label": "facing", "named": "Player", "component": "starter.Walker", "path": "yaw"},
                {"label": "frame rate", "stat": "fps"},
            ],
        })
        tool("mira_pane_open", {
            "id": "forward", "kind": "plot", "title": "How far forward (z)",
            "source": {"named": "Player", "component": "mira.Transform", "path": "translation.2"},
        })
        tool("mira_pane_open", {
            "id": "map", "kind": "view", "title": "Map, following you", "follow": "Player",
            "from": [0, 30, 0.01], "at": [0, 0, 0], "top_down": 28,
        })
        text("I've opened three panes on the right: where you are, how far forward you've gone, and a map that follows you. They update as you play.")
    else:
        tool("mira_pane_open", {"id": "note", "kind": "text", "title": "Stand-in agent", "text": f"You asked: *{asked.strip()}*\n\nThis is a stand-in for Claude Code. Ask about the player to see live panes."})
        text("I'm a stand-in for Claude Code here, so I can only open panes about the player. Ask me where you are.")
    say({"type": "result", "subtype": "success", "result": ""})


if __name__ == "__main__":
    main()
