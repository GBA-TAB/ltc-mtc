#!/usr/bin/env python3
"""Makes src/font.bin, the bitmap font for the Stream Deck keys, from a TrueType font.

    python3 scripts/mkfont.py [/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf]

Needs Pillow (python3-pil). The result is checked in, so building ltc-mtc needs neither.

Format (little endian): b"LMF1", u8 number of sizes; per size: u8 pixel size, u8 line height,
u16 number of glyphs; per glyph: u32 code point, u8 advance, u8 width, u8 height, i8 x offset,
i8 y offset from the top of the line, then width x height alpha bytes, rows from the top.
"""
import struct
import sys

from PIL import Image, ImageDraw, ImageFont

FONT = sys.argv[1] if len(sys.argv) > 1 else "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"
SIZES = [9, 11, 13, 15, 18, 21, 25, 30, 36]
CHARS = [chr(c) for c in range(0x20, 0x7F)] + [chr(c) for c in range(0xA0, 0x100)] + list("–—‘’“”…•→←↑↓▶◀■●▲▼€✓✕×")

out = bytearray(b"LMF1")
out.append(len(SIZES))
for size in SIZES:
    font = ImageFont.truetype(FONT, size)
    ascent, descent = font.getmetrics()
    glyphs = bytearray()
    for ch in CHARS:
        adv = round(font.getlength(ch))
        l, t, r, b = font.getbbox(ch)
        w, h = max(0, r - l), max(0, b - t)
        img = Image.new("L", (max(w, 1), max(h, 1)), 0)
        if w and h:
            ImageDraw.Draw(img).text((-l, -t), ch, font=font, fill=255)
        glyphs += struct.pack("<IBBBbb", ord(ch), min(adv, 255), w, h, l, t)
        if w and h:
            glyphs += img.tobytes()
    out += struct.pack("<BBH", size, ascent + descent, len(CHARS))
    out += glyphs
open("src/font.bin", "wb").write(out)
print(f"src/font.bin: {len(out)} bytes, {len(SIZES)} sizes, {len(CHARS)} glyphs")
