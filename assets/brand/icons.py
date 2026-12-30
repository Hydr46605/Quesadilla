"""Export the server emoji and the preview shown before installation."""

from io import BytesIO
from pathlib import Path

import cairosvg
from PIL import Image

ROOT = Path(__file__).parent


def glyph(path):
    svg = f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32">
      <g stroke-linecap="round" stroke-linejoin="round" fill="none">
        <path d="{path}" stroke="#0a0a0a" stroke-width="6.5"/>
        <path d="{path}" stroke="#fafafa" stroke-width="4"/>
      </g>
    </svg>"""
    data = cairosvg.svg2png(bytestring=svg.encode(), output_width=128, output_height=128)
    return Image.open(BytesIO(data)).convert("LA")


def expression(index):
    with Image.open(ROOT / "expressions.png") as sheet:
        sprite = sheet.crop((index * 80, 0, index * 80 + 80, 80))
    sprite = sprite.crop(sprite.getbbox())
    sprite = sprite.resize(
        tuple(round(n * 114 / max(sprite.size)) for n in sprite.size), Image.Resampling.NEAREST
    )
    tile = Image.new("LA", (128, 128))
    tile.paste(sprite, ((128 - sprite.width) // 2, (128 - sprite.height) // 2))
    return tile


if __name__ == "__main__":
    icons = {
        "happy": expression(2),
        "wink": expression(3),
        "home": glyph("M4 14 L16 4 L28 14 M7 12 V27 H25 V12 M16 27 V20"),
        "check": glyph("M5 16 L13 24 L27 8"),
        "settings": glyph("M5 9 H27 M5 23 H27 M11 5 V13 M21 19 V27"),
        "ping": glyph("M4 17 H10 L14 6 L19 26 L23 15 H28"),
        "info": glyph("M16 4 A12 12 0 1 0 16.01 4 M16 15 V22 M16 10 V10.2"),
        "channel": glyph("M12 5 L8 27 M24 5 L20 27 M6 11 H27 M5 21 H26"),
        "notice": glyph("M5 12 H12 L26 5 V25 L12 18 H5 Z M10 19 L13 27"),
        "edit": glyph("M5 27 L7 20 L22 5 L27 10 L12 25 Z M18 9 L23 14"),
        "roles": glyph("M16 4 L27 10 V22 L16 28 L5 22 V10 Z M11 16 L15 20 L22 12"),
        "shield": glyph("M16 4 L27 8 V14 Q27 23 16 28 Q5 23 5 14 V8 Z M16 11 V19"),
        "ticket": glyph("M4 7 H28 V12 A4 4 0 0 0 28 20 V25 H4 V20 A4 4 0 0 0 4 12 Z M18 8 V11 M18 21 V24"),
        "book": glyph("M4 6 Q12 5 16 9 Q20 5 28 6 V24 Q21 23 16 27 Q11 23 4 24 Z M16 9 V26"),
        "archive": glyph("M4 5 H28 V12 H4 Z M6 13 V27 H26 V13 M13 18 H19"),
    }
    preview = Image.new("L", (960, 486), 8)
    for index, (name, icon) in enumerate(icons.items()):
        icon.save(ROOT / f"q_{name}.png", optimize=True)
        row, column = divmod(index, 5)
        mark = icon.resize((106, 106), Image.Resampling.LANCZOS)
        preview.paste(
            mark.getchannel("L"), (87 + 170 * column, 40 + 150 * row), mark.getchannel("A")
        )
    preview.save(ROOT / "icons.png", optimize=True)
