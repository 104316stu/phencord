#!/usr/bin/env python3
"""Build the icon files in assets/ from the two drawings.

    uv run --with pillow --with resvg-py scripts/make_icons.py

phencord.svg is the icon. phencord-small.svg is the same bird with fewer and
heavier shapes, it takes over up to 40 pixels. Needs macOS for iconutil.
"""

import io
import pathlib
import struct
import subprocess
import tempfile

import resvg_py
from PIL import Image

ASSETS = pathlib.Path(__file__).resolve().parent.parent / "assets"
LAST_SMALL_SIZE = 40
WINDOWS_SIZES = (16, 20, 24, 32, 40, 48, 64, 128, 256)
MACOS_SIZES = (16, 32, 128, 256, 512)


def draw(size: int) -> Image.Image:
    name = "phencord-small.svg" if size <= LAST_SMALL_SIZE else "phencord.svg"
    svg = (ASSETS / name).read_text()
    png = resvg_py.svg_to_bytes(svg_string=svg, width=size, height=size)
    return Image.open(io.BytesIO(bytes(png))).convert("RGBA")


def draw_for_macos(size: int) -> Image.Image:
    """An icon on macOS keeps 100 of 1024 pixels free on every side."""
    tile = 2 * round(size * 824 / 2048)
    icon = Image.new("RGBA", (size, size))
    icon.paste(draw(tile), ((size - tile) // 2,) * 2)
    return icon


def ico_frame(size: int) -> bytes:
    """A PNG at 256 pixels, below that a bitmap, which older code expects."""
    image = draw(size)
    if size == 256:
        png = io.BytesIO()
        image.save(png, "PNG", optimize=True)
        return png.getvalue()
    pixels = image.tobytes("raw", "BGRA", 0, -1)
    mask = bytes((size + 31) // 32 * 4 * size)
    header = struct.pack(
        "<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, len(pixels + mask), 0, 0, 0, 0
    )
    return header + pixels + mask


def write_ico(path: pathlib.Path) -> None:
    frames = [ico_frame(size) for size in WINDOWS_SIZES]
    index = struct.pack("<HHH", 0, 1, len(frames))
    offset = len(index) + 16 * len(frames)
    for size, frame in zip(WINDOWS_SIZES, frames):
        side = size % 256
        index += struct.pack("<BBBBHHII", side, side, 0, 0, 1, 32, len(frame), offset)
        offset += len(frame)
    path.write_bytes(index + b"".join(frames))


def write_icns(path: pathlib.Path) -> None:
    with tempfile.TemporaryDirectory() as folder:
        iconset = pathlib.Path(folder, "phencord.iconset")
        iconset.mkdir()
        for size in MACOS_SIZES:
            draw_for_macos(size).save(iconset / f"icon_{size}x{size}.png")
            draw_for_macos(size * 2).save(iconset / f"icon_{size}x{size}@2x.png")
        subprocess.run(["iconutil", "-c", "icns", iconset, "-o", path], check=True)


if __name__ == "__main__":
    write_ico(ASSETS / "phencord.ico")
    write_icns(ASSETS / "Phencord.icns")
    draw(128).save(ASSETS / "phencord-128.png", optimize=True)
    draw_for_macos(1024).save(ASSETS / "phencord.png", optimize=True)
