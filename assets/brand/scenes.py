"""Render Quesadilla's four monochrome card scenes offline with Pillow and CairoSVG."""

from functools import cache
from io import BytesIO
from itertools import pairwise
from math import cos, exp, pi, sin, tau
from pathlib import Path
from xml.etree import ElementTree

import cairosvg
from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).parent
W, H = 300, 78
INK, PAPER = 10, 250
LEVELS = (INK, 29, 63, 110, 168, 218, PAPER)
BAYER = ((0, 8, 2, 10), (12, 4, 14, 6), (3, 11, 1, 9), (15, 7, 13, 5))


def field(light):
    image = Image.new("L", (W, H))
    image.putdata([round(light(x, y)) for y in range(H) for x in range(W)])
    return image.resize((2 * W, 2 * H), Image.Resampling.NEAREST)


def dither(image):
    # One threshold per 4 px tile, but keep the edges of the architecture at 2 px.
    tones = []
    for value in range(256):
        lo, hi = next(((a, b) for a, b in pairwise(LEVELS) if b >= value), (PAPER, PAPER))
        # Avoid isolated flecks near the ends of each ramp.
        count = round(16 * (value - lo) / max(hi - lo, 1))
        count = 0 if count < 3 else 16 if count > 13 else count
        tones.append([hi if i < count else lo for i in range(16)])
    image.putdata(
        [tones[v][BAYER[(i // (4 * W)) % 4][(i // 2) % 4]] for i, v in enumerate(image.tobytes())]
    )


def poly(image, tone, *points):
    ImageDraw.Draw(image).polygon([(round(2 * x), round(2 * y)) for x, y in points], round(tone))


def box(image, tone, x, y, right, bottom):
    ImageDraw.Draw(image).rectangle(tuple(round(v * 2) for v in (x, y, right, bottom)), tone)


def disc(image, tone, x, y, r):
    ImageDraw.Draw(image).ellipse(tuple(round(v * 2) for v in (x - r, y - r, x + r, y + r)), tone)


@cache
def mark():
    svg = ElementTree.parse(ROOT / "mark-white.svg").getroot()
    group = svg.find("{*}g")
    group.remove(group.find("{*}path[@id='anello']"))
    svg.set("viewBox", "638 659 318 309")
    png = cairosvg.svg2png(
        bytestring=ElementTree.tostring(svg), output_width=320, output_height=320
    )
    return Image.open(BytesIO(png)).getchannel("A")


def sprite(image, x, y, size, angle, expression, blink=0, gaze=0):
    shape = mark().rotate(angle, Image.Resampling.BICUBIC, expand=True)
    shape = shape.crop(shape.getbbox())
    shape.thumbnail((size * 2, size * 2), Image.Resampling.LANCZOS)
    shape = shape.point(lambda alpha: 255 if alpha >= 128 else 0)
    # Centre the face on the mass of the triangle, not its bounding rectangle.
    dots = [(i % shape.width, i // shape.width) for i, a in enumerate(shape.tobytes()) if a]
    left = round(x * 2 - sum(px for px, _ in dots) / len(dots))
    top = round(y * 2 - sum(py for _, py in dots) / len(dots))
    mask = Image.new("L", image.size)
    mask.paste(shape, (left, top))
    outline = mask.filter(ImageFilter.MaxFilter(7))
    image.paste(INK, mask=outline)
    image.paste(PAPER, mask=mask)
    face = ImageDraw.Draw(image)
    for side in (-1, 1):
        cx = 2 * x + side * 7 + (3 if expression == "rush" else gaze)
        cy = 2 * y - 1 + {"curious": side, "rush": -side}.get(expression, 0)
        if expression == "happy" or (expression == "wink" and side == 1):
            face.arc((cx - 4, cy - 3, cx + 4, cy + 6), 178, 362, INK, 3)
        else:
            height = round(4 * (1 - blink))
            face.rounded_rectangle((cx - 2, cy - height - 1, cx + 2, cy + height), 2, INK)
    return outline


def mist(x, y, focus, horizon):
    falloff = ((x - focus) / 118) ** 2 + ((y - horizon) / 31) ** 2
    return INK + 144 * exp(-falloff)


def water(image, horizon, phase):
    """Break the reflected silhouette into horizontal, progressively wider ripples."""
    source = image.copy()
    for y in range(2 * horizon, 2 * H):
        depth = (y - 2 * horizon) / 2
        offset = round(depth * (0.38 * sin(y * 1.8 + phase) + 0.18 * cos(y * 0.45)))
        row = round(2 * horizon - 1 - depth * 2.7)
        line = source.crop((0, row, 2 * W, row + 1))
        opacity = (0.57 + 0.19 * sin(y * 0.95 + phase)) * exp(-depth / 17)
        line = line.point(lambda n, alpha=opacity: round(INK + (n - INK) * alpha))
        box(image, INK, 0, y / 2, W, y / 2)
        image.paste(line, (offset, y))


def monolith(image, x, y, width, base, face, edge):
    box(image, face, x, y, x + width, base)
    side = width * 0.3
    poly(
        image,
        edge,
        (x + width, y),
        (x + width + side, y + side * 0.7),
        (x + width + side, base),
        (x + width, base),
    )


def stairs(image, x, y, count, step, rise, depth, light):
    # A single smooth soffit beneath the steps keeps the silhouette readable.
    end = x + count * step
    height = y - (count - 1) * rise
    edge = [(x + i * step + u, y - i * rise) for i in range(count) for u in (0, step)]
    poly(image, INK, *edge, (end, height + 6), (x, y + 6))
    poly(
        image,
        29,
        (x, y + 6),
        (end, height + 6),
        (end - depth, height + 6 + depth * 0.45),
        (x - depth, y + 6 + depth * 0.45),
    )
    for i in range(count):
        u, v = x + i * step, y - i * rise
        glow = max(0, 1 - abs(i - light) / 3)
        poly(
            image,
            63 + 187 * glow,
            (u, v),
            (u - depth, v + depth * 0.45),
            (u - depth, v + depth * 0.45 + rise),
            (u, v + rise),
        )
        poly(
            image,
            218 + 32 * glow,
            (u, v),
            (u + step, v),
            (u + step - depth, v + depth * 0.45),
            (u - depth, v + depth * 0.45),
        )


def route(phase, x, lift):
    image = field(lambda x, y: mist(x, y, 165, 57))
    disc(image, 218, 222, 32, 25)
    for args in [
        (30, 22, 15, 63, 29, 63),
        (58, 39, 9, 63, 63, 110),
        (97, 49, 5, 63, 86, 149),
        (252, 24, 17, 63, 29, INK),
        (277, 3, 34, 63, INK, INK),
    ]:
        monolith(image, *args)
    water(image, 63, 0)
    light = 40 * phase - 5
    stairs(image, 46, 81, 17, 6, 2.5, 13, light)
    box(image, INK, 148, 41, 182, 47)
    poly(image, 218, (148, 41), (182, 41), (169, 47), (135, 47))
    stairs(image, 182, 38.5, 9, 5, 2.5, 13, light - 22)
    ImageDraw.Draw(image).ellipse((2 * x - 23 + lift, 86, 2 * x + 22 - lift, 90), 110)
    dither(image)
    return image


def flight(phase):
    return (
        round(219 + 11 * sin(tau * phase)),
        round(29 - 6 * sin(2 * tau * phase)),
        round(-110 + 8 * (cos(2 * tau * phase) - 1)),
    )


def speed(phase=0):
    vanish = 103
    image = field(lambda x, y: INK + 205 * exp(-(((x - vanish) / 57) ** 2) - ((y - 42) / 22) ** 2))
    fog = image.copy()
    # Each bay takes the previous one's place; the farthest pair fades in.
    for bay in range(-1, 6):
        radius = 13 * 1.618 ** (bay + phase)
        for side in (-1, 1):
            x = vanish + side * radius
            w = radius * 0.27 * side
            top = 40 - radius * 0.58
            base = 40 + radius * 0.22
            value = 116 * exp(-radius / 40)
            poly(
                image,
                INK + value,
                (x, top),
                (x + w, top - abs(w) * 0.58),
                (x + w, base + abs(w) * 0.22),
                (x, base),
            )
            poly(image, 110 + value, (x, top), (x + w * 0.1, top), (x + w * 0.1, base), (x, base))
            poly(
                image,
                value + INK,
                (x, base),
                (x + w, base + abs(w) * 0.22),
                (x + w, H),
                (x, H),
            )
        if bay == -1:
            image = Image.blend(fog, image, phase)
    poly(image, 29, (0, 69), (vanish, 42), (W, 94), (W, H), (0, H))
    poly(image, INK, (16, 78), (vanish, 42), (190, 78))
    poly(image, 63, (90, 78), (vanish, 42), (116, 78))
    dither(image)
    # A single tapered ribbon coming out of the distant vanishing point.
    head_x, _, _ = flight(phase)
    for i in range(321):
        t = i / 320
        x = vanish + (head_x - vanish) * t - 183 * t * (1 - t) ** 2
        sway = sin(2 * tau * (phase - 0.14 * (1 - t)))
        y = 42 + 22 * sin(t * pi) - 13 * t - 6 * sway * t**2
        r = 0.35 + 2.6 * t**2
        disc(image, 168 if t < 0.25 else 218 if t < 0.6 else PAPER, x, y, r)
    return image


def arch(image, x, base, radius, top, tone):
    disc(image, tone, x, top + radius, radius)
    box(image, tone, x - radius, top + radius, x + radius, base)


def arrival(phase, lift):
    image = field(lambda x, y: mist(x, y, 150, 57))
    for side in (-1, 1):
        for x, width, tone, glow in [(99, 13, 63, 168), (66, 22, 29, 110), (11, 39, INK, 29)]:
            center = x if side == -1 else W - x
            box(image, tone, center - width - 6, 0, center + width + 6, 60)
            arch(image, center - side * 3, 60, width, 38 - width, glow)
            arch(image, center + side * 2, 60, width, 38 - width, INK)
    arch(image, 150, 60, 26, 4, 26)
    arch(image, 150, 60, 23, 7, 100)
    arch(image, 150, 60, 22, 8, INK)
    arch(image, 150, 60, 18, 12, 218)
    water(image, 60, 1 + tau * phase)
    poly(image, 187, (132, 59), (168, 59), (203, 78), (97, 78))
    for y in (61, 64, 69, 76):
        half = 18 + (y - 59) * 1.83
        box(image, 34, 150 - half, y, 150 + half, y + 0.5)
    dither(image)
    ImageDraw.Draw(image).ellipse((281 + lift, 107, 319 - lift, 111), 108 + 5 * lift)
    return image


def departure(phase):
    image = field(lambda x, y: mist(x, y, 172, 58) * 0.71 + 6)
    moon = Image.new("L", image.size)
    disc(moon, 255, 209, 27, 20)
    disc(moon, 0, 216, 21, 18)
    image.paste(PAPER, mask=moon)
    for x, y, width, tone in [
        (14, 16, 22, 14),
        (56, 28, 15, 26),
        (88, 37, 11, 43),
        (113, 44, 8, 57),
        (131, 49, 6, 69),
        (145, 53, 4, 83),
    ]:
        monolith(image, x, y, width, 58, tone, tone + 36)
    poly(image, 25, (247, 58), (272, 49), (W, 45), (W, 58))
    poly(image, 15, (267, 58), (291, 50), (W, 48), (W, 58))
    water(image, 58, 4 + tau * phase)
    dither(image)
    return image


def hop(phase, start, end):
    t = (phase - start) / (end - start)
    return 4 * t * (1 - t) if 0 < t < 1 else 0


def render(name, phase=0):
    phase %= 1
    if name == "help":
        glance = -sin(tau * phase)
        lift = round(3 * sin(phase * tau) ** 2)
        x, y = 154 + round(4 * glance), 23 - lift
        scene = route(phase, x, lift)
        blink = max(0, 1 - abs(phase - 0.5) * 42)
        outline = sprite(
            scene, x, y, 27, -8 - round(10 * glance), "curious", blink, round(3 * glance)
        )
    elif name == "ping":
        x, y, angle = flight(phase)
        scene = speed(phase)
        blink = min(1, max(0, 2.5 - abs(phase * 64 - 43)))
        outline = sprite(scene, x, y, 31, angle, "rush", blink)
    elif name == "welcome":
        crouch = hop(phase, 0.10, 0.20)
        leap = hop(phase, 0.20, 0.43)
        rebound = hop(phase, 0.43, 0.56)
        lift = round(7 * leap + 3 * rebound - 2 * crouch)
        x, y = 150, 38 - lift
        scene = arrival(phase, lift)
        tilt = round(14 * leap - 9 * rebound - 5 * crouch)
        mood = "open" if 0.63 < phase < 0.95 else "happy"
        outline = sprite(scene, x, y, 26, -28 + tilt, mood)
    elif name == "goodbye":
        drift = (1 - cos(tau * phase)) / 2
        x, y = 163 + round(7 * drift), 36 - round(3 * drift)
        scene = departure(phase)
        wink = min(phase, 1 - phase) < 0.045
        outline = sprite(scene, x, y, 24, -103 - round(10 * drift), "wink" if wink else "open")
    else:
        raise ValueError(name)
    layer = Image.new("LA", scene.size)
    layer.paste(Image.merge("LA", (scene, outline)), mask=outline)
    cell = layer.crop((x * 2 - 40, y * 2 - 40, x * 2 + 40, y * 2 + 40))
    return scene.resize((1200, 312), Image.Resampling.NEAREST), cell


def export_loop(name, count, delay):
    first, cell = render(name)
    first.save(ROOT / f"{name}.png", optimize=True)
    frames = [render(name, i / count)[0] for i in range(1, count)]
    first.save(
        ROOT / f"{name}.gif",
        save_all=True,
        append_images=frames,
        duration=delay,
        loop=0,
        disposal=1,
        optimize=True,
    )
    return cell


if __name__ == "__main__":
    strip = Image.new("LA", (4 * 80, 80))
    for i, (name, count, delay) in enumerate(
        [("help", 100, 50), ("ping", 64, 50), ("welcome", 80, 50), ("goodbye", 100, 70)]
    ):
        cell = export_loop(name, count, delay)
        strip.paste(cell, (i * 80, 0))
    strip.save(ROOT / "expressions.png", optimize=True)
