"""Destinations, the observatory and the lighthouse. Render offline only."""

from math import cos, sin, tau

from PIL import Image, ImageDraw
from scenes import INK, PAPER, ROOT, box, disc, dither, field, mist, poly, sprite, water
from setup_scenes import crescent, hills


def cable(t):
    scene = field(lambda x, y: mist(x, y, 152, 44) * 1.25)
    disc(scene, 218, 207, 28, 22)
    for i, shade in enumerate([110, 63, 29, INK]):
        hills(scene, 41 + 10 * i, 10 + 4 * i, i * 3.4 + 2, shade)
    pen = ImageDraw.Draw(scene)
    for x in (22, 273):
        box(scene, INK, x - 3, 4, x + 3, 78)
        box(scene, INK, x - 11, 4, x + 11, 8)
        poly(scene, INK, (x - 11, 8), (x + 10, 8), (x, 19))
    pen.line([(x, round(25 - 18 * ((x - 300) / 267) ** 2)) for x in range(600)], INK, 4)
    x = 148 + round(21 * sin(tau * t))
    y = 44 + round(cos(tau * t))
    box(scene, INK, x - 2, 12, x + 2, y - 12)
    box(scene, INK, x - 7, 10, x + 7, 15)
    pen.rounded_rectangle(
        ((x - 29) * 2, (y - 24) * 2, (x + 29) * 2, (y + 24) * 2), 19, INK
    )
    pen.rounded_rectangle(
        ((x - 25) * 2, (y - 19) * 2, (x + 25) * 2, (y + 10) * 2), 12, 218
    )
    box(scene, 110, x - 24, y + 15, x + 24, y + 17)
    dither(scene)
    sprite(
        scene,
        x,
        y - 3,
        23,
        -79,
        "open",
        max(0, 1 - abs(t - 0.6) * 32),
        round(3 * cos(tau * t)),
    )
    return scene


def observatory(t):
    scene = field(lambda x, y: mist(x, y, 158, 56) * 0.87)
    crescent(scene, 222, 20, 14)
    hills(scene, 46, 7, 3, 63)
    hills(scene, 55, 8, 2, 29)
    disc(scene, 29, 94, 57, 43)
    disc(scene, INK, 99, 57, 40)
    box(scene, INK, 0, 57, 300, 78)
    box(scene, 110, 40, 54, 151, 56)
    for x in range(56, 142, 12):
        box(scene, 63, x, 61, x + 4, 68)
    for a, b, width, shade in [
        (0, 54, 6, INK),
        (12, 48, 4, 110),
        (49, 57, 9, INK),
        (55, 58, 8, PAPER),
    ]:

        def point(u, v):
            angle = 0.45 + 0.09 * sin(tau * t)
            return 113 + u * cos(angle) + v * sin(angle), 34 - u * sin(angle) + v * cos(
                angle
            )

        poly(
            scene,
            shade,
            point(a, -width),
            point(b, -width),
            point(b, width),
            point(a, width),
        )
    dither(scene)
    sprite(
        scene,
        174,
        41 + round(2 * sin(tau * t)),
        26,
        -92 + round(6 * cos(tau * t)),
        "curious",
        gaze=2,
    )
    return scene


def lighthouse(t):
    scene = field(lambda x, y: mist(x, y, 128, 55) * 0.63)
    hills(scene, 54, 6, 4, 29)
    y = 25 + 11 * sin(tau * t)
    poly(scene, 168, (108, 16), (280, y - 18), (280, y + 20), (108, 23))
    poly(scene, 218, (108, 16), (209, y - 6), (209, y + 9), (108, 23))
    for x in (0, 279):
        box(scene, INK, x, 0, x + 21, 60)
    poly(scene, INK, (43, 60), (79, 50), (122, 51), (139, 60))
    poly(scene, INK, (84, 52), (90, 24), (106, 24), (112, 52))
    poly(scene, 218, (99, 52), (99, 24), (106, 24), (112, 52))
    box(scene, INK, 85, 23, 111, 26)
    box(scene, PAPER, 90, 15, 106, 22)
    poly(scene, INK, (85, 14), (98, 4), (111, 14))
    water(scene, 60, t * tau)
    dither(scene)
    sprite(
        scene,
        165 + round(4 * cos(tau * t)),
        27 + round(5 * sin(tau * t)),
        27,
        -67,
        "wink" if 0.7 < t < 0.81 else "open",
    )
    return scene


if __name__ == "__main__":
    for name, scene, count in (
        ("channel", cable, 96),
        ("settings", observatory, 80),
        ("tools", lighthouse, 84),
    ):
        frames = [
            scene(i / count).resize((1200, 312), Image.Resampling.NEAREST)
            for i in range(count)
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
