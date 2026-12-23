#!/usr/bin/env python3
"""Checks that a still picture in a desktop gets to the viewer exactly.

    scripts/check-color.py make FOLDER WIDTH HEIGHT    writes picture.html there
    scripts/check-color.py compare SAVED.png              with what the viewer saved

It needs only Python 3.
"""

import struct
import sys
import zlib
from pathlib import Path


# Chrome can have a notice at the top, so only what is below these lines counts.
NOTICE = 120


def original(width, height):
    """Thin color lines, which are hard for video, over soft color."""
    lines = [(255, 0, 0), (0, 255, 0), (0, 0, 255), (255, 0, 255), (0, 255, 255), (0, 0, 0)]
    for y in range(height):
        row = bytearray()
        for x in range(width):
            if x < width // 3:
                row += bytes(lines[x // 2 % 6] if x % 2 else (255, 255, 255))
            elif x < width // 3 * 2:
                row += bytes(lines[y // 2 % 6] if y % 2 else (255, 255, 255))
            else:
                row += bytes((x * 255 // width, y * 255 // height, (x + y) % 256))
        yield row


def write(path, width, height):
    def part(kind, data):
        check = zlib.crc32(kind + data)
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", check)

    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    pixels = zlib.compress(b"".join(b"\0" + row for row in original(width, height)))
    path.write_bytes(
        b"\x89PNG\r\n\x1a\n"
        + part(b"IHDR", header) + part(b"IDAT", pixels) + part(b"IEND", b"")
    )


def predict(kind, left, above, corner):
    """What each kind of row in a PNG file adds the difference to."""
    if kind < 4:
        return (0, left, above, (left + above) // 2)[kind]
    near = left + above - corner
    return min((left, above, corner), key=lambda value: abs(near - value))


def read(path):
    data, at, pixels = path.read_bytes(), 8, b""
    while at < len(data):
        length, kind = struct.unpack(">I4s", data[at : at + 8])
        body = data[at + 8 : at + 8 + length]
        if kind == b"IHDR":
            width, height, depth, color = struct.unpack(">IIBB", body[:10])
        elif kind == b"IDAT":
            pixels += body
        at += length + 12
    assert depth == 8 and color in (2, 6), "not an ordinary PNG file"
    size, pixels = {2: 3, 6: 4}[color], zlib.decompress(pixels)
    rows, line = [], width * size
    above = bytearray(line)
    for start in range(0, len(pixels), line + 1):
        kind, row = pixels[start], bytearray(pixels[start + 1 : start + 1 + line])
        if kind:
            for i in range(line):
                left, corner = (row[i - size], above[i - size]) if i >= size else (0, 0)
                row[i] = (row[i] + predict(kind, left, above[i], corner)) % 256
        rows.append(row)
        above = row
    return width, height, size, rows


def compare(path):
    width, height, size, rows = read(path)
    wrong = largest = 0
    lines = list(zip(rows, original(width, height)))[NOTICE:]
    for row, expected in lines:
        colors = [row[i::size] for i in range(3)]
        if colors == [expected[i::3] for i in range(3)]:
            continue
        for x in range(width):
            worst = max(abs(row[x * size + i] - expected[x * 3 + i]) for i in range(3))
            wrong += worst > 0
            largest = max(largest, worst)
    result = "PASS" if wrong == 0 else "FAIL"
    share = 100 - 100 * wrong / (width * len(lines))
    print(f"{result} {share:.2f}% of the pixels are exact, the largest error is {largest}")
    return wrong > 0


if len(sys.argv) == 5 and sys.argv[1] == "make":
    folder, width, height = Path(sys.argv[2]), int(sys.argv[3]), int(sys.argv[4])
    write(folder / "picture.png", width, height)
    style = "body{margin:0;overflow:hidden}img{position:fixed;left:0;bottom:0}"
    page = f"<title>Color</title><style>{style}</style><img src=picture.png>"
    (folder / "picture.html").write_text(page)
elif len(sys.argv) == 3 and sys.argv[1] == "compare":
    sys.exit(compare(Path(sys.argv[2])))
else:
    sys.exit(__doc__)
