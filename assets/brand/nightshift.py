"""Render the profile cover and four card loops with the original Quesadilla sprite."""

from functools import cache
from io import BytesIO
from math import cos, sin, tau
from random import Random
from xml.etree import ElementTree

import cairosvg
from PIL import Image, ImageDraw
from scenes import INK, PAPER, ROOT, box, disc, dither, field, mist, poly, sprite, water
from setup_scenes import crescent, hills


def sparks(scene, phase, count, ceiling=38):
    rng = Random(21)
    for i in range(count):
        x, y = rng.randrange(300), rng.randrange(ceiling)
        size = 1 + int(sin(phase + i) > 0.88)
        if i % 8:
            disc(scene, 110 if size == 1 else 218, x, y, 0.4)
        else:
            box(scene, 218, x - size, y, x + size, y)
            box(scene, PAPER, x, y - size, x, y + size)


def cover(p):
    scene = Image.new("L", (600, 200))
    scene.paste(field(lambda x, y: mist(x, y, 121, 54) * 1.35))
    sparks(scene, p, 99, 50)
    for start, end, offset in [(94, 27, 0), (221, 132, 3)]:
        u = (p+offset) % tau / 1.8
        if u < 1:
            x, y = start+(end-start)*u, 3+24*u
            length = 24*sin(u*tau/2)
            poly(scene, 168, (x, y), (x+length, y-length*.32), (x+3, y))
            disc(scene, PAPER, x, y, sin(u*tau/2))
    disc(scene, 168, 103, 39, 28)
    disc(scene, PAPER, 103, 39, 27)
    for x, y, w in [(35, 31, 60), (57, 35, 28), (119, 45, 40), (126, 42, 12)]:
        poly(scene, 168, (x, y), (x + w * .6, y - 1), (x + w, y), (x, y + 1))
    rng = Random(17)
    for i, tone in enumerate([110, 63, 29, INK]):
        ridge = []
        for x in range(301):
            y = 45 + 7 * i + 7 * sin(x / 21 + i * 4) + 4 * cos(x / 10 + i)
            ridge.append((x, min(69, y + rng.random() * 1.5)))
        poly(scene, tone, *ridge, (300, 72), (0, 72))
        for x, y in ridge[::3]:
            if i < 2 or 70 < x < 210:
                continue
            h = rng.randint(3, 9) if i == 2 else rng.randint(4, 15) + max(0, abs(x-150)-100)*.45
            for j in range(3):
                w = h * (j + 2) / 21
                top = y - h + j * h / 4
                poly(scene, tone, (x-w, top+h*.55), (x, top), (x+w, top+h*.55))
    box(scene, INK, 0, 70, 300, 100)
    dither(scene)
    for x in range(109, 151, 5):
        box(scene, 218, x, 61 + x % 3, x+1, 62 + x % 3)
    for y in range(71, 100):
        src = scene.crop((0, 2*(141-y), 600, 2*(142-y)))
        shift = round(3*sin(p*2+y*1.2))
        scene.paste(src.point(lambda n: INK + (n-INK) * .68), (rng.randint(-5, 5)+shift, y*2))
        for _ in range(9):
            x = rng.randrange(300)
            box(scene, rng.choice([29, 63]), x, y, x+rng.randint(1, 10), y)
        x = 103 + rng.randint(-13, 12) + shift
        box(scene, rng.choice([110, 168, 218]), x, y, x+rng.randint(4, 22), y)
    for x in range(172, 300, 23):
        box(scene, INK, x, 61, x+4, 82)
        box(scene, 63, x, 61, x+1, 71)
    box(scene, INK, 164, 64, 300, 69)
    box(scene, 168, 164, 63, 300, 64)
    for x in range(176, 300, 12):
        box(scene, INK, x, 63, x+1, 64)
    # A small lantern beside the two travellers.
    box(scene, INK, 175, 47, 181, 62)
    box(scene, PAPER, 176, 50, 180, 58)
    poly(scene, INK, (173, 49), (178, 44), (183, 49))
    for y in range(72, 90, 3):
        box(scene, 168, 176+y%4, y, 182-y%3, y)
    sprite(scene, 202, 46-round(2*sin(p)**2), 32, -73+5*sin(p),
           "happy" if cos(p) > .25 else "open", gaze=2)
    sprite(scene, 231, 53-round(7*max(0,sin(p))**4), 20, -98-5*sin(p),
           "wink" if sin(p)>.89 else "curious", gaze=-2)
    for x, y in [(181, 32), (222, 21), (239, 35), (161, 56), (249, 49)]:
        disc(scene, PAPER, x+3*sin(p+y), y+2*cos(p+x), .8)
    x, y = 222, 36-round(6*sin(p))
    poly(scene, PAPER, (x, y+3), (x-4, y-2), (x-3, y-4), (x, y-3), (x+3, y-4), (x+4, y-2))
    return scene.resize((1200, 400), Image.Resampling.NEAREST)


@cache
def layer(part):
    svg = ElementTree.parse(ROOT / "mark-white.svg").getroot()
    svg.set("viewBox", "0 0 1254 1254")
    group = svg.find("{*}g")
    group.remove(group.find("{*}path[@id='" + part + "']"))
    data = cairosvg.svg2png(bytestring=ElementTree.tostring(svg), output_width=768, output_height=768)
    return Image.open(BytesIO(data)).getchannel("A")


def ease(t):
    u = min(1, max(0, t))
    return u*u*(3-2*u)


def avatar(t):
    frame = Image.new("L", (768, 768), 10)
    # Both shapes come from the wordmark. Only the cursor grows into a face.
    morph = ease((t-.14)/.21) * ease((.92-t)/.21)
    ring = layer("cursore")
    if morph < 1:
        side = round(768*(1-.42*morph))
        ring = ring.resize((side,side), Image.Resampling.LANCZOS)
        frame.paste(round(10+240*(1-morph)**2), ((768-side)//2,)*2, ring)
    tip = layer("anello")
    bounds = tip.getbbox()
    size = 1+1.19*morph
    tilt = morph*(14+10*cos(tau*(t-.48)*2))
    face = tip.crop(bounds).resize(tuple(round(n*size) for n in tip.crop(bounds).size),
                                  Image.Resampling.LANCZOS)
    face = face.rotate(tilt, Image.Resampling.BICUBIC, expand=True)
    x = round((bounds[0]+bounds[2])*.5*(1-morph)+401*morph)
    y = round((bounds[1]+bounds[3])*.5*(1-morph)+390*morph)
    frame.paste(PAPER, (x-face.width//2,y-face.height//2), face)
    pen = ImageDraw.Draw(frame)
    eyes = ease((t-.34)/.055)*ease((.73-t)/.055)
    wink = ease((t-.5)/.035)*ease((.64-t)/.035)
    if eyes:
        for side in (-1,1):
            cx, cy = 377 + side*53, 382
            blink = wink if side==1 else 0
            if blink>.5:
                pen.arc((cx-30, cy-14, cx+30, cy+42), 190, 350, INK, 16)
            else:
                h = round(39*eyes*(1-blink))
                pen.rounded_rectangle((cx-16, cy-h, cx+16, cy+h), 16, INK)
        for cx,cy,scale in [(554,182,1), (605,230,.54)]:
            r = round(41*scale*wink)
            if r:
                pen.polygon([(cx,cy-r),(cx+r//4,cy-r//4),(cx+r,cy),(cx+r//4,cy+r//4),
                             (cx,cy+r),(cx-r//4,cy+r//4),(cx-r,cy),(cx-r//4,cy-r//4)], PAPER)
    return frame.resize((384,384), Image.Resampling.LANCZOS).quantize(32, dither=Image.Dither.NONE)


def roles(p):
    scene = field(lambda x, y: mist(x, y, 161, 51))
    sparks(scene, p, 27)
    hills(scene, 49, 8, 3, 63)
    hills(scene, 55, 6, 2, 29)
    box(scene, INK, 0, 60, 300, 78)
    for i, x in enumerate((81, 150, 219)):
        tone = (63, 218, 110)[i]
        for r, shade in [(25, INK), (22, tone), (19, INK)]:
            disc(scene, shade, x, 38, r)
            box(scene, shade, x-r, 38, x+r, 60)
        shape = 4 + sin(p+i)
        if i == 1:
            poly(scene, 110, (x-18, 60), (x+18, 60), (x+35, 78), (x-35, 78))
            box(scene, 168, x-18, 38, x+18, 59)
            disc(scene, 168, x, 38, 18)
        else:
            disc(scene, tone, x, 38, shape)
            disc(scene, INK, x+2, 36, shape-1)
    dither(scene)
    sprite(scene, 150+round(5*sin(p)), 42+round(3*cos(p)), 27, -88+6*sin(p), "happy")
    return scene


def moderation(p):
    scene = field(lambda x, y: mist(x, y, 151, 50) * 1.3)
    sparks(scene, p, 42)
    crescent(scene, 203, 19, 12)
    for i in range(3):
        hills(scene, 40+9*i, 8, 3*i, (110, 63, 29)[i])
    for x in (76, 221):
        poly(scene, INK, (x-19, 64), (x-12, 24), (x+12, 24), (x+19, 64))
        box(scene, INK, x-16, 19, x+16, 26)
        for k in range(-2, 3):
            box(scene, INK, x+k*7-2, 14, x+k*7+2, 20)
        box(scene, 218, x-2, 29, x+2, 36)
        poly(scene, 168, (x, 33), (x+(90 if x<150 else -90), 26+16*sin(p)), (x, 35))
    box(scene, INK, 0, 48, 300, 64)
    for x in (118, 150, 182):
        disc(scene, 110, x, 63, 13)
    dither(scene)
    water(scene, 64, p)
    sprite(scene, 148+round(18*sin(p)), 33, 25, -86+7*cos(p), "curious", gaze=round(3*cos(p)))
    return scene


def faq(p):
    scene = field(lambda x, y: mist(x, y, 150, 44)*1.4)
    sparks(scene, p, 45)
    rng = Random(4)
    for x in (0, 55, 200, 255):
        box(scene, INK, x, 0, x+45, 78)
        for y in (13, 34, 55, 76):
            box(scene, 110, x, y, x+45, y+1)
            for u in range(x+3, x+44, 6):
                box(scene, rng.choice((29,63,110,168)), u, y-rng.randrange(9,19), u+3, y-1)
                box(scene, INK, u, y-5, u+3, y-4)
    for s in (-1, 1):
        for i, tone in enumerate((INK, 110, 168, PAPER)):
            base = 70 - i*3
            poly(scene, tone, (150, base), (150+s*37, base-10-i*2), (150+s*40, base-6), (150, base+3))
    dither(scene)
    sprite(scene, 150, 31+round(4*sin(p)), 32, -85+9*cos(p), "wink" if sin(p)>.94 else "open", gaze=round(2*sin(p)))
    return scene


def backup(p):
    scene = field(lambda x,y: mist(x,y,142,45))
    disc(scene, 218, 215, 36, 24)
    for i in range(3):
        hills(scene, 41+i*9, 7, i*3, (110,63,29)[i])
    for i in range(7):
        x = 20+i*41
        h = 39+round(8*sin(p+i))
        box(scene, INK, x, h, x+17, 67)
        poly(scene, 63, (x+17,h), (x+25,h-6), (x+25,67), (x+17,67))
        poly(scene, 168, (x,h), (x+8,h-6), (x+25,h-6), (x+17,h))
        box(scene, PAPER, x+6, h+4, x+10, h+5)
    dither(scene)
    water(scene, 65, p)
    sprite(scene, 149, 22+round(3*sin(p+3)), 25, -78+7*sin(p), "open", gaze=2)
    return scene


if __name__ == "__main__":
    for name, frames, delay in [
        ("moonrise", [cover(tau*i/100) for i in range(100)], 80),
        ("avatar", [avatar(i/120) for i in range(120)], 50),
    ]:
        frames[0].convert("L").save(ROOT / f"{name}.png", optimize=True)
        frames[0].save(ROOT / f"{name}.gif", save_all=True, append_images=frames[1:],
                       duration=delay, loop=0, disposal=1, optimize=True)
    for render in (roles, moderation, faq, backup):
        frames = [render(tau*i/64).resize((1200,312), Image.Resampling.NEAREST) for i in range(64)]
        frames[0].save(ROOT / f"{render.__name__}.png", optimize=True)
        frames[0].save(ROOT / f"{render.__name__}.gif", save_all=True, append_images=frames[1:],
                       duration=90, loop=0, disposal=1, optimize=True)
