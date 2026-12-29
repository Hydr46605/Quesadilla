"""The setup triptych: a choice, a tea break and a light left on."""

from math import cos, exp, sin, tau

from PIL import Image, ImageDraw
from scenes import (
    INK,
    PAPER,
    ROOT,
    W,
    arch,
    box,
    disc,
    dither,
    field,
    mist,
    poly,
    sprite,
    water,
)


def hills(image, y, height, offset, tone):
    ridge = [(x, y + height * (sin(x / 34 + offset) + 0.4 * cos(x / 14))) for x in range(W + 1)]
    poly(image, tone, *ridge, (W, 78), (0, 78))


def crescent(scene, x, y, radius):
    moon = Image.new("L", scene.size)
    disc(moon, 255, x, y, radius)
    disc(moon, 0, x + 0.45 * radius, y - 0.43 * radius, radius * 0.92)
    scene.paste(PAPER, mask=moon)


def crossroads(t):
    turn = sin(tau * t)
    scene = field(lambda x, y: mist(x, y, 145, 56) + 27 * exp(-(((x - 100) / 72) ** 2)))
    hills(scene, 44, 6, 0, 63)
    hills(scene, 53, 4, 2.8, 29)
    for side in (-1, 1):
        x = 150 + side * 78
        arch(scene, x, 60, 24, 4, INK)
        arch(scene, x, 60, 21, 7, 110)
        arch(scene, x, 60, 20, 8, INK)
        arch(scene, x, 60, 17, 11, 218 if side < 0 else 29)
        if side < 0:
            disc(scene, PAPER, x, 28, 10)
            box(scene, 168, x - 17, 37, x + 17, 60)
        else:
            crescent(scene, x, 27, 10)
        for distance, top in ((116, 18), (137, -9)):
            edge = 150 + side * distance
            box(scene, INK, edge - 9, top, edge + 9, 60)
            box(scene, 63, edge - side * 7 - 2, top, edge - side * 7 + 2, 60)
    water(scene, 60, t * tau)
    for side in (-1, 1):
        for i in range(10):
            x = 150 + side * (78 - 6 * i)
            y = 44 + i * 1.55
            box(scene, INK, x - 10, y, x + 10, y + 5)
            light = 0.5 + 0.5 * side * turn
            box(scene, round(168 + 82 * light), x - 10, y, x + 10, y + 1)
    poly(scene, 218, (127, 57), (173, 57), (204, 78), (96, 78))
    for y in (60, 65, 73):
        half = 23 + (y - 57) * 1.47
        box(scene, 63, 150 - half, y, 150 + half, y + 1)
    dither(scene)
    ImageDraw.Draw(scene).ellipse((269, 112, 331, 117), 63)
    blink = max(0, 1 - abs(t - 0.48) * 45)
    sprite(
        scene,
        150 + round(4 * turn),
        34 - round(2 * cos(2 * tau * t)),
        32,
        -70 + round(9 * turn),
        "open",
        blink,
        round(turn * 4),
    )
    return scene


def tea(t):
    scene = field(lambda x, y: mist(x, y, 106, 46) * 0.85)
    crescent(scene, 92, 23, 16)
    hills(scene, 39, 8, 3, 63)
    hills(scene, 47, 7, 1.2, 29)
    hills(scene, 54, 6, 5, INK)
    for x in (0, 49, 124, 204, 269):
        box(scene, INK, x, 0, x + (32 if x in (0, 269) else 6), 64)
        box(scene, 63, x, 0, x + 1, 64)
    box(scene, INK, 0, 0, 300, 4)
    box(scene, 63, 0, 62, 300, 66)
    box(scene, INK, 0, 67, 300, 78)
    pen = ImageDraw.Draw(scene)
    pen.ellipse((243, 117, 394, 132), 29)
    pen.ellipse((254, 117, 382, 127), 218)
    for tone, radius in ((INK, 11), (PAPER, 9), (INK, 6)):
        disc(scene, tone, 181, 47, radius)
    for tone, pad in ((INK, 3), (218, 0)):
        pen.rounded_rectangle((276 - pad, 79 - pad, 356 + pad, 123 + pad), 23, tone)
        box(scene, tone, 138 - pad / 2, 38 - pad / 2, 178 + pad / 2, 48)
    pen.ellipse((276, 70, 356, 83), PAPER)
    pen.ellipse((281, 73, 351, 81), INK)
    steam = [(377 + round(5 * sin(y / 6 + t * tau)), y) for y in range(28, 68)]
    pen.line(steam, 168, 3)
    box(scene, 29, 210, 49, 246, 61)
    box(scene, 168, 212, 50, 247, 53)
    box(scene, 110, 207, 56, 244, 59)
    dither(scene)
    cup = scene.crop((270, 80, 362, 110))
    drift = sin(tau * t)
    sprite(
        scene,
        157,
        29 + round(2 * drift),
        29,
        -90 + round(5 * drift),
        "happy" if drift > 0.4 else "open",
        gaze=-2,
    )
    # The lip stays in front as the sprite settles into the cup.
    scene.paste(cup, (270, 80))
    pen.pieslice((276, 70, 356, 84), 0, 180, PAPER)
    return scene


def home(t):
    scene = field(lambda x, y: mist(x, y, 172, 44) * 1.36)
    disc(scene, PAPER, 176, 42, 31)
    hills(scene, 43, 7, 0.6, 110)
    hills(scene, 47, 6, 3.5, 63)
    hills(scene, 55, 4, 1.7, 29)
    for x, radius, y in ((9, 31, 12), (38, 14, 30), (260, 15, 28), (293, 27, 7)):
        disc(scene, INK, x, y + radius, radius)
        box(scene, INK, x - radius, y + radius, x + radius, 62)
    box(scene, INK, 0, 58, 300, 63)
    box(scene, INK, 114, 38, 186, 59)
    box(scene, 29, 114, 38, 151, 59)
    box(scene, INK, 168, 18, 174, 34)
    poly(scene, INK, (107, 39), (132, 19), (169, 19), (192, 39))
    poly(scene, 29, (114, 38), (132, 24), (150, 38))
    box(scene, PAPER, 128, 43, 136, 58)
    for x in (157, 172):
        box(scene, 218, x, 44, x + 7, 51)
        box(scene, INK, x + 3, 44, x + 3.5, 51)
    water(scene, 60, tau * t)
    poly(scene, 168, (128, 58), (136, 58), (118, 78), (80, 78))
    dither(scene)
    for i in range(3):
        x = 206 + i * 10 + round(2 * sin(tau * t))
        y = 19 + (i - 1) ** 2 * 4
        tip = round(2 * cos(tau * t * 3 + i))
        ImageDraw.Draw(scene).line(
            [(2 * x - 6, 2 * y - tip), (2 * x, 2 * y + 2), (2 * x + 6, 2 * y - tip)], INK, 2
        )
    sprite(
        scene,
        96,
        40 + round(2 * sin(tau * t)),
        27,
        -68 + round(4 * cos(tau * t)),
        "wink" if 0.65 < t < 0.75 else "happy",
    )
    return scene


if __name__ == "__main__":
    for name, scene, count in [("setup", crossroads, 80), ("tea", tea, 72), ("home", home, 96)]:
        frames = [
            scene(i / count).resize((1200, 312), Image.Resampling.NEAREST) for i in range(count)
        ]
        frames[0].save(ROOT / f"{name}.png", optimize=True)
        frames[0].save(
            ROOT / f"{name}.gif",
            save_all=True,
            append_images=frames[1:],
            duration=70,
            loop=0,
            disposal=1,
            optimize=True,
        )
