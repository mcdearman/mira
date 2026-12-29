#!/usr/bin/env python3
"""Plays Urbs (examples/rome) on a virtual display for its pictures and a clip: the first
page of history, a city already grown, a temple's reach shown before it is laid, a new year,
and a few streets laid by hand. For the "Urbs" workflow.

    MIRA_MCP=127.0.0.1:7880 Urbs > urbs.log 2>&1 &
    python3 scripts/rome-pictures.py shots

The game is driven as a person would drive it, with the pointer (xdotool), and told to grow
its city and turn its calendar over MCP, by its signals `rome.demo` and `rome.days`.
Pictures are taken of the window with ImageMagick's `import`, and the clip with ffmpeg.
"""

import json
import os
import subprocess
import sys
import time
import urllib.request

MCP = "http://" + os.environ.get("MIRA_MCP", "127.0.0.1:7880") + "/mcp"
# The world's height the camera shows, in metres (Rome.idl's setCameraOrthographic).
SHOWN = 17.0


def rpc(method, params=None, id=[0]):
    id[0] += 1
    body = json.dumps({"jsonrpc": "2.0", "id": id[0], "method": method, "params": params or {}}).encode()
    request = urllib.request.Request(MCP, data=body, headers={"Content-Type": "application/json", "Accept": "application/json, text/event-stream", "MCP-Protocol-Version": "2025-06-18"})
    with urllib.request.urlopen(request, timeout=60) as answer:
        return json.loads(answer.read())


def signal(name, value):
    answer = rpc("tools/call", {"name": "mira_signal_set", "arguments": {"name": name, "value": value}})
    print(f"{name} = {value}: {json.dumps(answer.get('result', answer))[:200]}", flush=True)


def window():
    """The game's window: where it is and how big, on the virtual display."""
    for _ in range(240):
        found = subprocess.run(["xdotool", "search", "--name", "Urbs"], capture_output=True, text=True).stdout.split()
        if found:
            said = subprocess.run(["xdotool", "getwindowgeometry", "--shell", found[0]], capture_output=True, text=True).stdout
            g = dict(line.split("=", 1) for line in said.split())
            return found[0], int(g["X"]), int(g["Y"]), int(g["WIDTH"]), int(g["HEIGHT"])
        time.sleep(0.5)
    sys.exit("the window never opened")


class Screen:
    def __init__(self):
        self.id, self.x, self.y, self.w, self.h = window()
        self.scale = self.h / SHOWN
        print(f"window {self.id} at {self.x},{self.y}, {self.w} by {self.h}", flush=True)

    def at(self, x, z):
        """Where a place in the world is on the display."""
        return round(self.x + self.w / 2 + x * self.scale), round(self.y + self.h / 2 + z * self.scale)

    def move(self, x, z):
        px, py = self.at(x, z)
        subprocess.run(["xdotool", "mousemove", str(px), str(py)])
        time.sleep(0.6)

    def click(self, x, z):
        self.move(x, z)
        subprocess.run(["xdotool", "mousedown", "1"])
        time.sleep(0.4)
        subprocess.run(["xdotool", "mouseup", "1"])
        time.sleep(0.6)

    def drag(self, points):
        self.move(*points[0])
        subprocess.run(["xdotool", "mousedown", "1"])
        for x, z in points[1:]:
            px, py = self.at(x, z)
            subprocess.run(["xdotool", "mousemove", str(px), str(py)])
            time.sleep(0.5)
        subprocess.run(["xdotool", "mouseup", "1"])
        time.sleep(0.5)

    def tile(self, tx, tz):
        """A tile's middle (Rome.idl: x from -10, z from -7)."""
        return tx - 9.5, tz - 6.5

    def button(self, slot):
        return -12.75, -7.0 + (slot + 0.5) * 0.93

    def shoot(self, shots, name):
        path = os.path.join(shots, name)
        subprocess.run(["import", "-window", "root", "-crop", f"{self.w}x{self.h}+{self.x}+{self.y}", path])
        print(f"picture: {path}", flush=True)


def main():
    shots = sys.argv[1] if len(sys.argv) > 1 else "shots"
    os.makedirs(shots, exist_ok=True)
    for _ in range(240):
        try:
            rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "rome-pictures", "version": "1"}})
            break
        except OSError:
            time.sleep(1)
    else:
        sys.exit("the game's MCP never answered")
    screen = Screen()
    time.sleep(12)
    screen.shoot(shots, "1-the-first-page.png")

    signal("rome.demo", True)
    time.sleep(8)
    screen.move(*screen.tile(14, 7))
    screen.shoot(shots, "2-a-city-grown.png")

    # The temple (the seventh button in 55 BC) held over the Esquiline: its reach is shown.
    screen.click(*screen.button(6))
    screen.move(*screen.tile(16, 6))
    time.sleep(2)
    screen.shoot(shots, "3-a-temple-shows-its-reach.png")
    # A fullonica shows the harm it does beside it.
    screen.click(*screen.button(10))
    screen.move(*screen.tile(15, 11))
    time.sleep(2)
    screen.shoot(shots, "4-a-fullonica-harms-its-neighbours.png")
    screen.click(*screen.button(10))

    clip = subprocess.Popen(
        ["ffmpeg", "-y", "-loglevel", "error", "-f", "x11grab", "-framerate", "12", "-video_size", f"{screen.w}x{screen.h}", "-i", f"{os.environ.get('DISPLAY', ':99')}+{screen.x},{screen.y}", "-t", "26", "-vf", "scale=960:-2", "-pix_fmt", "yuv420p", os.path.join(shots, "Urbs clip.mp4")]
    )
    time.sleep(1)
    # A street laid by hand: a road dragged, houses beside it, a market and a temple.
    screen.click(*screen.button(0))
    screen.drag([screen.tile(x, 12) for x in range(9, 19)])
    screen.click(*screen.button(1))
    for x in (13, 15, 16, 17):
        screen.click(*screen.tile(x, 13))
    screen.click(*screen.button(5))
    screen.click(*screen.tile(18, 13))
    screen.click(*screen.button(6))
    screen.click(*screen.tile(16, 11))
    screen.click(*screen.button(6))
    time.sleep(6)
    signal("rome.days", 1.0)
    time.sleep(5)
    clip.wait()
    screen.shoot(shots, "5-a-new-year.png")
    screen.click(*screen.tile(0, 0))
    time.sleep(6)
    screen.shoot(shots, "6-the-street-grown.png")


if __name__ == "__main__":
    main()
