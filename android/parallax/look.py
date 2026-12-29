"""Says in words what a picture of the screen looks like, for a log: how big it is, how bright, how much
there is to see in it, and its colours over a coarse grid. Reads a PNG as `adb screencap` writes one.

    look.py <picture.png>"""
import struct
import sys
import zlib

raw = open(sys.argv[1], "rb").read()
if raw[:8] != b"\x89PNG\r\n\x1a\n":
    sys.exit("not a picture")
at, packed = 8, b""
while at < len(raw):
    size, kind = struct.unpack(">I4s", raw[at : at + 8])
    body = raw[at + 8 : at + 8 + size]
    if kind == b"IHDR":
        wide, high, depth, colour = struct.unpack(">IIBB", body[:10])
    elif kind == b"IDAT":
        packed += body
    at += size + 12
assert depth == 8 and colour in (2, 6), (depth, colour)
per = 4 if colour == 6 else 3
data, row, before = zlib.decompress(packed), wide * per, bytearray(wide * per)
lines = []
for y in range(high):
    how, line = data[y * (row + 1)], bytearray(data[y * (row + 1) + 1 : (y + 1) * (row + 1)])
    for i in range(row):
        a, b, c = (line[i - per] if i >= per else 0), before[i], (before[i - per] if i >= per else 0)
        if how == 1:
            line[i] = (line[i] + a) & 255
        elif how == 2:
            line[i] = (line[i] + b) & 255
        elif how == 3:
            line[i] = (line[i] + (a + b) // 2) & 255
        elif how == 4:
            p = a + b - c
            near = min((abs(p - a), 0, a), (abs(p - b), 1, b), (abs(p - c), 2, c))[2]
            line[i] = (line[i] + near) & 255
    lines.append(line)
    before = line
ways = [[line[x * per + k] for k in range(3)] for line in lines[::4] for x in range(0, wide, 4)]
light = [sum(p) / 3 for p in ways]
mean = sum(light) / len(light)
spread = (sum((v - mean) ** 2 for v in light) / len(light)) ** 0.5
print(f"{wide}x{high}, brightness {mean:.0f} of 255, spread {spread:.0f}, {len({tuple(p) for p in ways})} colours in {len(ways)} dots")
for j in range(6):
    cells = []
    for i in range(12):
        dots = [lines[y][x * per : x * per + 3] for y in range(j * high // 6, (j + 1) * high // 6, 3) for x in range(i * wide // 12, (i + 1) * wide // 12, 3)]
        cells.append("%02x%02x%02x" % tuple(sum(d[k] for d in dots) // len(dots) for k in range(3)))
    print(" ".join(cells))
