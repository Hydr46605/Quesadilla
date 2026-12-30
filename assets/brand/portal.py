"""Render the website's arcade at two pixels per halftone cell."""

from math import hypot, sin
from pathlib import Path
from random import Random

from PIL import Image, ImageDraw
from scenes import BAYER

SIZE = 360
OUT = Path(__file__).resolve().parents[2] / "site" / "public"
PALETTE = (
    "#100e12",
    "#23141c",
    "#471424",
    "#781431",
    "#ad153e",
    "#e6214b",
    "#ff405c",
    "#ff7180",
    "#ffacac",
    "#fff6ea",
)


def arcade():
    scene = Image.new("L", (SIZE, SIZE))
    pen = ImageDraw.Draw(scene)
    rng = Random(70)
    for j in range(268):
        for i in range(18, 342):
            radius = hypot(i - 180, j - 163)
            if radius < 152:
                value = 2.1 + 5.5 * j / 268 + 0.65 * (1 - radius / 152)
                pen.point((i, j), round(value * 24))
    for _ in range(125):
        x, y = rng.randrange(60, 300), rng.randrange(12, 196)
        if hypot(x - 180, y - 163) < 145:
            pen.point((x, y), rng.randrange(120, 220))
    for i in range(30):
        x = rng.randrange(42, 126)
        if i % 2:
            x = 360 - x
        y = rng.randrange(98, 218)
        for k in range(rng.randint(1, 4)):
            size = rng.randint(12, 45)
            pen.line(
                (max(28, x - size), y + k * 2, min(332, x + size), y + k * 2),
                rng.randint(135, 196),
            )
    for y in range(215, 303):
        for x in range(27, 333):
            if hypot(x - 180, y - 163) < 152:
                r = abs(x - 180)
                pen.point((x, y), round(24 * (6.7 - (y - 215) / 19 - r / 73)))
    for _ in range(410):
        x, y = rng.randrange(35, 326), rng.randrange(216, 289)
        if hypot(x - 180, y - 163) < 150:
            pen.line((x, y, x + rng.randrange(2, 17), y), rng.randrange(42, 176))
    # The paired arches converge at the top of the steps.
    for i in range(3):
        x = [118, 84, 25][i]
        w = [17, 30, 55][i]
        y = [176, 140, 95][i]
        base = [232, 248, 273][i]
        for u in range(w):
            top = int(y + w - (w * w - u * u) ** 0.5)
            inner = int(top + w * 0.23)
            for v in range(top, base):
                value = 0 if v >= inner else 42 + i * 10
                if u > w * 0.72:
                    value = 16 + i * 6
                if u > w * 0.92:
                    value = 113
                for k in (x + u, 359 - x - u):
                    pen.point((k, v), value)
        for j in range(w):
            h = int(y + w - (w * w - j * j) ** 0.5)
            for k in (x + j, 359 - x - j):
                pen.line((k, h, k, h + 2), 151)
    for i in range(360):
        d = abs(180 - i)
        floor = int(235 + 18 * sin(i / 39) + 56 * (1 - d / 185))
        pen.line((i, floor, i, 360), 0)
        if d > 100:
            pen.line((i, int(239 - (d - 100) * 0.3), i, 360), 0)
    for n in reversed(range(15)):
        y = 208 + n * 4 + n * n // 3
        span = 27 + n * 2 + int(0.34 * n * n)
        h = 3 + n // 2
        pen.rectangle((180 - span, y, 180 + span, y + h), 0)
        pen.rectangle(
            (180 - span, y, 180 + span, y + max(1, n // 4)), max(26, 207 - n * 12)
        )
        for x in (180 - span, 180 + span):
            pen.line((x, y, x, y + h), max(0, 145 - 14 * n))
    image = Image.new("RGB", scene.size)
    output = ImageDraw.Draw(image)
    for y in range(SIZE):
        for x in range(SIZE):
            value = scene.getpixel((x, y)) / 24
            if y > 239:
                value *= max(0, 1 - (y - 239) / 91)
            index = int(value) + (value % 1 > (BAYER[y % 4][x % 4] + 0.5) / 16)
            output.point((x, y), PALETTE[min(9, index)])
    image.save(OUT / "portal.png", optimize=True)


if __name__ == "__main__":
    arcade()
