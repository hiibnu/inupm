#!/usr/bin/env python3
"""Draws the icons of the app from crates/app/icon/icon.svg. Needs macOS.

icon.icns is for macOS, icon.png for Linux, and icon.res for Windows: what its
resource compiler would make of an .ico, so that a build needs no such compiler.
"""

import struct
import subprocess
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent / "crates/app/icon"
SOURCE = (HERE / "icon.svg").read_text()
WHOLE = 'viewBox="0 0 1024 1024" width="1024" height="1024"'
TILE = "100 100 824 824"
RT_ICON, RT_GROUP_ICON = 3, 14


def draw(folder: Path, size: int, part: str = "0 0 1024 1024") -> bytes:
    assert SOURCE.count(WHOLE) == 1, f"icon.svg must have {WHOLE}"
    svg, png = folder / "drawn.svg", folder / "drawn.png"
    svg.write_text(SOURCE.replace(WHOLE, f'viewBox="{part}" width="{size}" height="{size}"'))
    subprocess.run(
        ["sips", "-s", "format", "png", svg, "--out", png], check=True, stdout=subprocess.DEVNULL
    )
    data = png.read_bytes()
    assert struct.unpack(">II", data[16:24]) == (size, size)
    return data


def resource(kind: int, name: int, data: bytes) -> bytes:
    header = struct.pack("<IIHHHHIHHII", len(data), 32, 0xFFFF, kind, 0xFFFF, name, 0, 0, 0, 0, 0)
    return header + data + bytes(-len(data) % 4)


def windows(pictures: dict[int, bytes]) -> bytes:
    # An empty resource opens every .res file.
    out = resource(0, 0, b"")
    group = struct.pack("<HHH", 0, 1, len(pictures))
    for name, (size, png) in enumerate(pictures.items(), 1):
        out += resource(RT_ICON, name, png)
        # 256 does not fit into the byte and is written as 0.
        group += struct.pack("<BBBBHHIH", size % 256, size % 256, 0, 0, 1, 32, len(png), name)
    # GPUI takes the icon of its windows from number 1.
    return out + resource(RT_GROUP_ICON, 1, group)


with tempfile.TemporaryDirectory() as made:
    folder = Path(made)
    iconset = folder / "icon.iconset"
    iconset.mkdir()
    for size in (16, 32, 128, 256, 512):
        (iconset / f"icon_{size}x{size}.png").write_bytes(draw(folder, size))
        (iconset / f"icon_{size}x{size}@2x.png").write_bytes(draw(folder, size * 2))
    subprocess.run(["iconutil", "-c", "icns", iconset, "-o", HERE / "icon.icns"], check=True)
    (HERE / "icon.png").write_bytes(draw(folder, 512, TILE))
    sizes = (16, 24, 32, 48, 64, 256)
    (HERE / "icon.res").write_bytes(windows({size: draw(folder, size, TILE) for size in sizes}))
