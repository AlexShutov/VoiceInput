#!/usr/bin/env python3
"""Generate minimal VoiceInput icons (PNG set + .icns) without external packages."""
import os
import struct
import subprocess
import sys
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
ICONS_DIR = os.path.join(HERE, "..", "src-tauri", "icons")


def png_chunk(kind: bytes, data: bytes) -> bytes:
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)


def write_png(path: str, width: int, height: int, pixels: bytearray) -> None:
    raw = bytearray()
    stride = width * 4
    for y in range(height):
        raw.append(0)
        raw.extend(pixels[y * stride:(y + 1) * stride])
    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    data = (
        b"\x89PNG\r\n\x1a\n"
        + png_chunk(b"IHDR", ihdr)
        + png_chunk(b"IDAT", zlib.compress(bytes(raw), 9))
        + png_chunk(b"IEND", b"")
    )
    with open(path, "wb") as f:
        f.write(data)


def rounded_rect_alpha(x: int, y: int, w: int, h: int, r: float) -> bool:
    cx = min(max(x, r), w - 1 - r)
    cy = min(max(y, r), h - 1 - r)
    return (x - cx) ** 2 + (y - cy) ** 2 <= r * r


def make_icon(size: int, template: bool) -> bytearray:
    pix = bytearray(size * size * 4)
    scale = size / 64.0
    for y in range(size):
        for x in range(size):
            fx, fy = x / scale, y / scale
            inside_bg = rounded_rect_alpha(x, y, size, size, size * 0.22)
            # microphone capsule + stand glyph in 64x64 coordinate space
            capsule = 22 <= fx <= 42 and 10 <= fy <= 40
            cap_round = ((fx - 32) ** 2 / 100.0 + (fy - 12) ** 2 / 40.0 <= 1) or (
                (fx - 32) ** 2 / 100.0 + (fy - 38) ** 2 / 40.0 <= 1
            )
            capsule = (22 <= fx <= 42 and 12 <= fy <= 38) or cap_round
            stand = (29 <= fx <= 35 and 40 <= fy <= 47) or (
                18 <= fx <= 46 and 46 <= fy <= 50
            ) or (22 <= fx <= 42 and 50 <= fy <= 53 and False)
            idx = (y * size + x) * 4
            if template:
                black = capsule or stand
                if black:
                    pix[idx:idx + 4] = bytes((0, 0, 0, 255))
                elif inside_bg:
                    pix[idx:idx + 4] = bytes((0, 0, 0, 140))
            else:
                if capsule or stand:
                    pix[idx:idx + 4] = bytes((255, 255, 255, 255))
                elif inside_bg:
                    # blue rounded background
                    pix[idx:idx + 4] = bytes((10, 132, 255, 255))
    return pix


def make_tray(size: int, rgba: tuple[int, int, int, int]) -> bytearray:
    pix = bytearray(size * size * 4)
    scale = size / 64.0
    for y in range(size):
        for x in range(size):
            fx, fy = x / scale, y / scale
            capsule = (24 <= fx <= 40 and 12 <= fy <= 36) or ((fx - 32) ** 2 / 64.0 + (fy - 14) ** 2 / 25.0 <= 1) or (
                (fx - 32) ** 2 / 64.0 + (fy - 34) ** 2 / 25.0 <= 1
            )
            stand = (29 <= fx <= 35 and 36 <= fy <= 45) or (20 <= fx <= 44 and 44 <= fy <= 48)
            if capsule or stand:
                idx = (y * size + x) * 4
                pix[idx:idx + 4] = bytes(rgba)
    return pix


def main() -> int:
    os.makedirs(ICONS_DIR, exist_ok=True)
    for size, name in ((32, "32x32.png"), (128, "128x128.png"), (256, "128x128@2x.png"), (512, "icon.png")):
        write_png(os.path.join(ICONS_DIR, name), size, size, make_icon(size, template=False))
    write_png(os.path.join(ICONS_DIR, "tray.png"), 32, 32, make_tray(32, (0, 0, 0, 255)))
    write_png(os.path.join(ICONS_DIR, "tray_idle.png"), 32, 32, make_tray(32, (142, 142, 147, 255)))
    write_png(os.path.join(ICONS_DIR, "tray_listening.png"), 32, 32, make_tray(32, (10, 132, 255, 255)))
    write_png(os.path.join(ICONS_DIR, "tray_recording.png"), 32, 32, make_tray(32, (255, 59, 48, 255)))
    write_png(os.path.join(ICONS_DIR, "tray_processing.png"), 32, 32, make_tray(32, (255, 204, 0, 255)))

    iconset = os.path.join(ICONS_DIR, "VoiceInput.iconset")
    os.makedirs(iconset, exist_ok=True)
    for base, scale in ((16, 1), (16, 2), (32, 1), (32, 2), (128, 1), (128, 2), (256, 1), (256, 2), (512, 1), (512, 2)):
        px = base * scale
        name = f"icon_{base}x{base}{'@2x' if scale == 2 else ''}.png"
        write_png(os.path.join(iconset, name), px, px, make_icon(px, template=False))
    icns = os.path.join(ICONS_DIR, "icon.icns")
    try:
        subprocess.run(["iconutil", "-c", "icns", iconset, "-o", icns], check=True)
    except Exception as exc:  # pragma: no cover - fallback for non-mac hosts
        print(f"iconutil failed: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
