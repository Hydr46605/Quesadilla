"""A porch light and the first visitor. Render with the existing card palette."""

from math import cos, sin, tau

from PIL import Image
from nightshift import sparks
from scenes import INK, PAPER, ROOT, box, disc, dither, field, mist, poly, sprite
from setup_scenes import crescent, hills


def porch(t):
    p = t * tau
    sky = field(lambda x, y: mist(x, y, 170, 50))
    sparks(sky, p, 56, 33)
    crescent(sky, 64, 21, 14)
    hills(sky, 39, 8, 2, 63)
    hills(sky, 49, 7, 4, 29)
    for x in [14, 22, 31, 89, 105, 232, 238, 254, 274, 287]:
        h = 15 + x % 22
        poly(sky, INK, (x-9, 59), (x, 59-h), (x+9, 59))
    box(sky, INK, 0, 57, 300, 78)
    box(sky, INK, 157, 28, 219, 58)
    poly(sky, INK, (147, 30), (187, 5), (228, 30))
    poly(sky, 63, (187, 5), (228, 30), (225, 30))
    glow = round(180 + 36*cos(p))
    for x in (164, 201):
        box(sky, glow, x, 34, x+10, 44)
        box(sky, INK, x+5, 34, x+5, 44)
        box(sky, INK, x, 39, x+10, 39)
    box(sky, PAPER, 181, 30, 194, 57)
    poly(sky, 110, (181, 57), (194, 57), (184, 78), (93, 78))
    for i in range(4):
        box(sky, 29, 174-i*8, 59+i*4, 198-i*3, 60+i*4)
    for i in range(8):
        disc(sky, glow, 112 + i*6, 31+10*sin(p+i), .8)
    dither(sky)
    sprite(sky, 139+3*sin(p), 46-3*cos(p*2), 25, -81+5*sin(p),
           "happy" if cos(p) > .5 else "open", gaze=2)
    return sky.resize((1200, 312), Image.Resampling.NEAREST)


def guard(t):
    p = t * tau
    sky = field(lambda x, y: mist(x, y, 149, 42))
    sparks(sky, p, 80, 34)
    disc(sky, 218, 150, 37, 34)
    hills(sky, 47, 6, 5, 63)
    hills(sky, 58, 7, 1, 29)
    for x in (0, 217):
        for i in range(6):
            left = x+i*16
            box(sky, INK, left, 34, left+2, 70)
            poly(sky, INK, (left-2, 34), (left+1, 29), (left+4, 34))
        box(sky, INK, x, 42, x+82, 44)
        box(sky, INK, x, 57, x+82, 59)
    for x in (87, 213):
        box(sky, INK, x-9, 28, x+9, 71)
        box(sky, 29, x-8, 32, x-4, 67)
        box(sky, INK, x-11, 26, x+11, 30)
        disc(sky, INK, x, 20, 8)
        disc(sky, PAPER, x, 20, 6)
        disc(sky, PAPER, x, 20, 7+sin(p))
    box(sky, INK, 0, 67, 300, 78)
    poly(sky, 63, (128, 67), (172, 67), (208, 78), (92, 78))
    dither(sky)
    y = round(43+sin(p))
    sprite(sky, 150, y, 43, -76, "wink" if .68<t<.75 else "open", gaze=round(2*sin(p)))
    poly(sky, INK, (131,y-12), (126,y-22), (150,y-31), (174,y-22), (169,y-12))
    poly(sky, 63, (132,y-17), (129,y-21), (150,y-29), (171,y-21), (168,y-17))
    box(sky, 168, 132,y-16,168,y-15)
    poly(sky, INK, (130,y-13),(170,y-13),(164,y-9),(136,y-9))
    poly(sky,PAPER,(146,y-23),(150,y-25),(154,y-23),(153,y-19),(150,y-17),(147,y-19))
    # Shield with a check mark, angled away from the face.
    for r, tone in [(16,INK),(14,PAPER),(12,29)]:
        poly(sky,tone,(170-r,54-r*.6),(170,54-r),(170+r,54-r*.6),
             (170+r*.8,58),(170,54+r),(170-r*.8,58))
    poly(sky,PAPER,(163,54),(165,52),(169,55),(176,48),(178,50),(169,60))
    for x in (117,184):
        r = max(0, 3*sin(p+x))
        poly(sky,PAPER,(x-r,26),(x-1,25),(x,26-r*1.6),(x+1,25),(x+r,26),(x,27+r))
    return sky.resize((1200,312),Image.Resampling.NEAREST)


if __name__ == "__main__":
    for name, scene in [("arrival", porch), ("guard", guard)]:
        frames = [scene(i/64) for i in range(64)]
        frames[0].save(ROOT / f"{name}.png", optimize=True)
        frames[0].save(ROOT / f"{name}.gif", save_all=True, append_images=frames[1:],
                       duration=90, loop=0, disposal=1, optimize=True)
