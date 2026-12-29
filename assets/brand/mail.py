"""Render the support desk's moonlit letter offline."""

from math import cos, sin, tau

from PIL import Image
from scenes import INK, PAPER, ROOT, box, disc, dither, field, mist, poly, sprite, water
from setup_scenes import crescent, hills


def letter(t):
    phase = tau * t
    scene = field(lambda x, y: mist(x, y, 154, 49) * 1.18)
    crescent(scene, 224, 21, 13)
    for i in range(28):
        x, y = (i * 43 + 23) % 289, (i * i * 11 + 5) % 32
        disc(scene, 168 if sin(phase + i) < 0.65 else PAPER, x, y, 0.5)
    for i, shade in enumerate((110, 63, 29, INK)):
        hills(scene, 38 + i * 6, 8, 1.3 + i * 3.6, shade)
    for x in (34, 40, 79, 99, 204, 218, 260, 264):
        top = 21 + (x * 19) % 22
        box(scene, INK, x - 1, top, x + 1, 60)
        for y in range(top, 53, 6):
            w = 3 + (y - top) / 4
            poly(scene, INK, (x - w, y + 12), (x, y - 3), (x + w, y + 12))
    y = 34 + round(1.5 * sin(phase))
    poly(scene, INK, (112, y), (150, y - 26), (188, y), (188, y + 28), (112, y + 28))
    poly(scene, 168, (115, y), (150, y - 23), (185, y), (150, y + 20))
    box(scene, 63, 115, y, 185, y + 24)
    dither(scene)
    sprite(scene, 149, y - 7 + round(5 * cos(phase)), 32, -75 + 5 * sin(phase),
           "wink" if 0.43 < t < 0.55 else "open", gaze=round(2 * sin(phase)))
    poly(scene, 218, (114, y), (150, y + 20), (186, y), (186, y + 26), (114, y + 26))
    for base, shade in ((23, INK), (26, PAPER)):
        poly(scene, shade, (114, y + base), (150, y + base - 15), (186, y + base))
    disc(scene, INK, 150, y + 16, 5)
    disc(scene, PAPER, 150, y + 16, 2)
    box(scene, INK, 0, 63, 300, 65)
    water(scene, 65, phase)
    return scene


if __name__ == "__main__":
    frames = [letter(i / 80).resize((1200, 312), Image.Resampling.NEAREST) for i in range(80)]
    frames[0].save(ROOT / "ticket.png", optimize=True)
    frames[0].save(ROOT / "ticket.gif", save_all=True, append_images=frames[1:],
                   duration=70, loop=0, disposal=1, optimize=True)
