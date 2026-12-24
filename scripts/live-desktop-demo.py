#!/usr/bin/env python3
"""Plays the part of an agent at Mira Live on the desktop: opens live panes beside the game
and walks the player about, so the panes can be seen to move. For trying Mira Live without
an agent, and for the "Mira Live desktop" workflow, which takes pictures of the window as
this runs.

    mira-live > live.log &          # prints where the game's tools are
    python3 scripts/live-desktop-demo.py live.log

Each step prints what it did and how long the call took. With --shots DIR, it runs
`SHOOT` (an environment variable: a command with {} for the file) at each moment worth
seeing, for example `import -window root {}` under a virtual display.
"""

import json
import os
import re
import subprocess
import sys
import time
import urllib.request


def where(log_path, wait=240):
    """The game's MCP address and token, from what mira-live printed."""
    deadline = time.time() + wait
    while time.time() < deadline:
        try:
            text = open(log_path, encoding="utf-8", errors="replace").read()
        except FileNotFoundError:
            text = ""
        url = re.search(r"tools are at (http://\S+/mcp)", text)
        token = re.search(r"Bearer ([A-Za-z0-9_\-]+)", text)
        if url and token:
            return url.group(1), token.group(1)
        time.sleep(0.5)
    sys.exit(f"mira-live never said where its tools are (looked in {log_path})")


class Mira:
    def __init__(self, url, token):
        self.url, self.token, self.id = url, token, 0

    def rpc(self, method, params=None):
        self.id += 1
        body = json.dumps({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params or {}}).encode()
        request = urllib.request.Request(
            self.url,
            data=body,
            headers={
                "Content-Type": "application/json",
                "Accept": "application/json, text/event-stream",
                "Authorization": f"Bearer {self.token}",
                "MCP-Protocol-Version": "2025-06-18",
            },
        )
        with urllib.request.urlopen(request, timeout=60) as answer:
            return json.loads(answer.read())

    def tool(self, name, **arguments):
        started = time.time()
        answer = self.rpc("tools/call", {"name": name, "arguments": arguments})
        took = (time.time() - started) * 1000
        result = answer.get("result", {})
        words = " ".join(part.get("text", "") for part in result.get("content", []) if part.get("type") == "text")
        failed = result.get("isError") or "error" in answer
        print(f"{'FAILED ' if failed else ''}{name} ({took:.0f} ms): {words[:300]}", flush=True)
        if failed:
            raise SystemExit(f"{name} failed: {words or answer}")
        return words


def shoot(shots, name):
    if not shots:
        return
    command = os.environ.get("SHOOT", "import -window root {}")
    path = os.path.join(shots, name)
    subprocess.run(command.replace("{}", path), shell=True, check=False)
    print(f"picture: {path}", flush=True)


def main():
    args = sys.argv[1:]
    shots = None
    if "--shots" in args:
        at = args.index("--shots")
        shots = args[at + 1]
        del args[at : at + 2]
        os.makedirs(shots, exist_ok=True)
    log_path = args[0] if args else "live.log"
    mira = Mira(*where(log_path))
    mira.rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "live-desktop-demo", "version": "1"}})
    mira.tool("mira_status")
    time.sleep(2)
    shoot(shots, "1-game-alone.png")

    # What an agent asked "show me where I am and how fast I'm going" might open.
    mira.tool(
        "mira_pane_open",
        id="player",
        kind="watch",
        title="Player",
        rows=[
            {"label": "position", "named": "Player", "component": "mira.Transform", "path": "translation"},
            {"label": "facing", "named": "Player", "component": "starter.Walker", "path": "yaw"},
            {"label": "walk speed", "named": "Player", "component": "starter.Walker", "path": "speed"},
            {"label": "frame rate", "stat": "fps"},
        ],
    )
    mira.tool(
        "mira_pane_open",
        id="depth",
        kind="plot",
        title="How far forward (z)",
        source={"named": "Player", "component": "mira.Transform", "path": "translation.2"},
        history=400,
    )
    mira.tool(
        "mira_pane_open",
        id="map",
        kind="view",
        title="Map, following you",
        follow="Player",
        **{"from": [0, 30, 0.01], "at": [0, 0, 0]},
        top_down=28,
        width=480,
        height=300,
    )
    mira.tool(
        "mira_pane_open",
        id="notes",
        kind="text",
        title="What I'm doing",
        text="Watching the player while you walk. **W** walks forward.",
    )
    time.sleep(1.5)
    shoot(shots, "2-panes-opened.png")

    # Walk forward and turn, as the person would.
    mira.tool("mira_input", key="KeyW", action="press")
    time.sleep(1.2)
    mira.tool("mira_input", key="ArrowLeft", action="press")
    time.sleep(0.8)
    mira.tool("mira_input", key="ArrowLeft", action="release")
    time.sleep(1.0)
    mira.tool("mira_pane_update", id="notes", append="You walked about 5 m forward and turned left.")
    shoot(shots, "3-walking.png")
    time.sleep(1.0)
    mira.tool("mira_input", key="KeyW", action="release")
    mira.tool(
        "mira_pane_open",
        id="lights",
        kind="table",
        title="Lights",
        **{"with": "mira.PointLight"},
        columns=[{"path": "name"}, {"component": "mira.PointLight", "path": "intensity"}, {"component": "mira.PointLight", "path": "range"}],
    )
    time.sleep(1.0)
    shoot(shots, "4-table-added.png")
    print(mira.tool("mira_panes")[:2000])


if __name__ == "__main__":
    main()
