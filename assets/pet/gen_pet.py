#!/usr/bin/env python3
"""Draws the dingdong rocket pet and writes the sprite atlas the island embeds.

    python3 assets/pet/gen_pet.py            # -> crates/island/assets/pet.png (+ assets/pet/preview.png)

Hand-drawn pixel art (16 x 32 art pixels, drawn 2x), one body and four flame states, each rotated
in 16 steps of 22.5 degrees about the middle of the body so the island can aim it at a target.
Atlas: 16 columns (angle, clockwise from "nose up") x 4 rows (idle-0, idle-1, fly-0, fly-1),
cells of CELL x CELL pixels. Keep ANGLES / ROWS / CELL in sync with crates/island/src/pet.rs.
"""
import pathlib
import sys

from PIL import Image

SCALE, CELL, ANGLES = 2, 96, 16
OUT = pathlib.Path(__file__).resolve().parent.parent.parent / "crates/island/assets/pet.png"

PAL = {
    ".": None,
    "K": (0x1B, 0x2A, 0x4A), "W": (0xF4, 0xF6, 0xFB), "S": (0xC4, 0xCF, 0xE6),
    "R": (0xE8, 0x45, 0x4B), "r": (0xB3, 0x2F, 0x3A), "H": (0xFF, 0xB3, 0xB6),
    "B": (0x4C, 0xC3, 0xFF), "b": (0x2A, 0x7F, 0xD0), "L": (0xE8, 0xFA, 0xFF),
    "s": (0x5B, 0x64, 0x78),
    "O": (0xFF, 0x8A, 0x2A), "Y": (0xFF, 0xD3, 0x4E), "F": (0xFF, 0xF6, 0xC8),
}

BODY = """
.......KK.......
......KRRK......
.....KRRRRK.....
.....KRRRRK.....
....KRRRRRRK....
....KRHRRRRK....
...KRRHRRRRRK...
...KrrrrrrrrK...
...KWWKKKKSSK...
...KWKBBBBKSK...
...KWKBLBBKSK...
...KWKbbbbKSK...
...KWKbbbbKSK...
...KWWKKKKSSK...
...KWWWWWWSSK...
..KKWWWWWWSSKK..
.KRKWWWWWWSSKRK.
KRRKWWWWWWSSKRRK
KRRKWWWWWWSSKRRK
KrrKWWWWWWSSKrrK
.KKKKKKKKKKKKKK.
....KssssssK....
.....KKKKKK.....
""".strip().split("\n")

FLAMES = {
    "idle0": ["......OOOO......", "......OYYO......", ".......YY.......", ".......OO......."],
    "idle1": ["......OOOO......", "......OYYO......", ".......YY.......", ".......YY.......", ".......OO......."],
    "fly0": [".....OOOOOO.....", ".....OYYYYO.....", "......OYYO......", "......OYYO......",
             ".......YY.......", ".......YY.......", ".......OO......."],
    "fly1": [".....OOOOOO.....", ".....OYYYYO.....", ".....OYFFYO.....", "......OYYO......",
             "......OYYO......", ".......YY.......", ".......YY.......", ".......OO.......", ".......OO......."],
}
ROWS = ["idle0", "idle1", "fly0", "fly1"]
# art pixel the rocket turns about: the middle of the body
PIVOT = (8.0, 12.0)


def art(flame: str) -> Image.Image:
    rows = BODY + FLAMES[flame]
    assert all(len(r) == 16 for r in rows), [len(r) for r in rows]
    im = Image.new("RGBA", (16, len(rows)), (0, 0, 0, 0))
    for y, row in enumerate(rows):
        for x, ch in enumerate(row):
            c = PAL[ch]
            if c:
                im.putpixel((x, y), (*c, 255))
    return im.resize((16 * SCALE, len(rows) * SCALE), Image.NEAREST)


def cell(flame: str, deg: float) -> Image.Image:
    im = art(flame)
    canvas = Image.new("RGBA", (CELL, CELL), (0, 0, 0, 0))
    canvas.paste(im, (int(CELL / 2 - PIVOT[0] * SCALE), int(CELL / 2 - PIVOT[1] * SCALE)), im)
    return canvas.rotate(-deg, resample=Image.NEAREST, center=(CELL / 2, CELL / 2)) if deg else canvas


def main() -> None:
    atlas = Image.new("RGBA", (ANGLES * CELL, len(ROWS) * CELL), (0, 0, 0, 0))
    for r, flame in enumerate(ROWS):
        for a in range(ANGLES):
            atlas.paste(cell(flame, a * 360 / ANGLES), (a * CELL, r * CELL))
    OUT.parent.mkdir(parents=True, exist_ok=True)
    atlas.save(OUT, optimize=True)
    # a contact sheet to look at: row 0 and 2 on a dark panel
    sheet = Image.new("RGBA", (ANGLES * CELL, len(ROWS) * CELL), (34, 36, 44, 255))
    sheet.alpha_composite(atlas)
    sheet.save(pathlib.Path(__file__).resolve().parent / "preview.png")
    print(f"wrote {OUT} ({OUT.stat().st_size} bytes), atlas {atlas.size}")


if __name__ == "__main__":
    sys.exit(main())
