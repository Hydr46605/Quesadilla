"""Export the optional server emoji from the cursor sheet and two outlined glyphs."""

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
    }
    preview = Image.new("L", (960, 200), 8)
    for index, (name, icon) in enumerate(icons.items()):
        icon.save(ROOT / f"q_{name}.png", optimize=True)
        preview.paste(icon.getchannel("L"), (116 + 200 * index, 36), icon.getchannel("A"))
    preview.save(ROOT / "icons.png", optimize=True)
