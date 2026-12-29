"""Render the four card strips offline. Requires Pillow and CairoSVG."""

from io import BytesIO
from math import cos, exp, pi, sin
from pathlib import Path
from random import Random
from xml.etree import ElementTree

import cairosvg
from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).parent
W, H = 400, 104
INK, PAPER = 11, 248
BAYER = ((0, 8, 2, 10), (12, 4, 14, 6), (3, 11, 1, 9), (15, 7, 13, 5))


def cursor(image, x, y, size, angle):
    svg = ElementTree.parse(ROOT / "mark-white.svg").getroot()
    group = svg.find("{*}g")
    group.remove(group.find("{*}path[@id='anello']"))
    svg.set("viewBox", "638 659 318 309")
    png = cairosvg.svg2png(bytestring=ElementTree.tostring(svg),
                          output_width=size, output_height=size)
    shape = Image.open(BytesIO(png)).getchannel("A").rotate(angle, expand=True)
    mask = shape.point(lambda n: 255 if n > 127 else 0)
    px, py = x - mask.width // 2, y - mask.height // 2
    rim = Image.new("L", image.size)
    rim.paste(mask, (px, py))
    image.paste(INK, mask=rim.filter(ImageFilter.MaxFilter(5)))
    image.paste(PAPER, (px, py), mask)


def glow(image, x, y, rx, ry, strength):
    for j in range(H):
        for i in range(W):
            intensity = strength * exp(-((i-x)/rx)**2 - ((j-y)/ry)**2)
            if intensity > (BAYER[j%4][i%4]+0.5)/16:
                image.putpixel((i, j), 152)


def spark(d, x, y, r):
    d.line((x-r+1, y, x+r-1, y), PAPER)
    d.line((x, y-r, x, y+r), PAPER)
    if r > 4:
        d.rectangle((x-1, y-1, x+1, y+1), PAPER)


def sky(seed):
    image = Image.new("L", (W, H), INK)
    d = ImageDraw.Draw(image)
    rng = Random(seed)
    for _ in range(180):
        d.point((rng.randrange(W),rng.randrange(H)),rng.choice([52,82,133,201]))
    for i in range(7):
        spark(d, 13 + i*57 + rng.randrange(30), rng.randrange(9,48), rng.choice([2,3,5]))
    return image


def terrain(image, seed):
    d = ImageDraw.Draw(image)
    rng = Random(seed)
    for layer in range(4):
        shift = rng.randrange(150)
        for x in range(W):
            u = x + shift
            ridge = 72 + 11*layer - abs(x-200)*.12
            ridge += 8*sin(u/25) + 3*sin(u/11) + sin(u/4)
            y = round(ridge)
            d.line((x, y, x, H), INK)
            for j in range(y, H):
                lum = (0.75 - .18*layer) * exp(-(j-y)/12)
                if lum > (BAYER[j%4][x%4]+.5)/16:
                    d.point((x,j), 183)
            d.point((x,y), 211 - layer*39)
            if layer==3 and abs(x-200)>91 and rng.random()<.16:
                h = rng.randrange(5,18)
                for i in (0, 3, 6):
                    d.polygon([(x,y-h+i),(x-h//5-1,y-h//3+i),(x+h//5+1,y-h//3+i)], INK)
                d.line((x,y-h,x,y+1),INK)


def route():
    image = sky(41)
    glow(image, 200, 98, 190, 49, .56)
    d = ImageDraw.Draw(image)
    for j in range(641):
        t = j/640
        x = 53 + 297*t
        y = 36 - 14*sin(t*pi*3) + 12*t
        if j%16 < 9:
            d.line((x,y,x,y+1),PAPER)
    for t in (0,.22,.78,1):
        x,y = round(53+297*t),round(36 - 14*sin(t*pi*3) + 12*t)
        d.ellipse((x-4,y-4,x+4,y+4),INK,PAPER)
        d.point((x,y),PAPER)
    terrain(image, 61)
    cursor(image, 207, 40, 35, 0)
    for x,y in ((182,29),(191,16),(179,17)):
        d.line((x,y,x+4,y+4),PAPER)
    return image


def speed():
    image = sky(18)
    glow(image, 196, 51, 135, 23, .47)
    d = ImageDraw.Draw(image)
    rng = Random(405)
    for _ in range(39):
        x, y = rng.randrange(-30, 390), rng.randrange(5,140)
        if 170<x<320 and 55<y<119:
            continue
        n = rng.randrange(9,46)
        d.line((x, y-x*.18, x+n, y-(x+n)*.18), rng.choice([46,68,100,135]))
    for i in range(4):
        a = 24 - 5*i
        for j in range(360):
            t = j*pi/180
            d.point((207+cos(t)*a*.44,53+sin(t)*a*1.8), 195-i*39)
    for i,offset in enumerate([-12,-6,0,6,12]):
        x = [143,83,118,55,154][i]
        d.line((x,46+offset+(249-x)*.18,249,46+offset),PAPER,1+i%2)
    cursor(image, 253, 45, 37, -128)
    spark(d,293,33,6)
    return image


def arrival():
    image = sky(89)
    glow(image,200,66,96,51,.66)
    terrain(image,31)
    d = ImageDraw.Draw(image)
    for width in [33,27,22]:
        box = (200-width, 42-width, 200+width, 84)
        d.rounded_rectangle(box, radius=width, fill=PAPER if width==22 else INK,
                            outline=PAPER if width!=33 else 121)
        d.rectangle((200-width+1,48,200+width-1,84), PAPER if width==22 else INK)
    d.rectangle((163,80,237,103),INK)
    for j in range(6):
        half = 24 + j*j
        y = 80 + j*4
        d.rectangle((200-half,y,200+half,y+1),PAPER)
    cursor(image, 198, 55, 27, -98)
    return image


def departure():
    image = sky(10)
    glow(image, 260, 42, 69, 36, .51)
    d = ImageDraw.Draw(image)
    d.ellipse((236,16,284,64),PAPER)
    d.ellipse((248,10,289,51),INK)
    for i in range(285):
        t = i/284
        x, y = 92+124*t, 86-50*t-14*sin(t*pi)
        if i%17 < 9:
            d.point((x,y),PAPER)
    terrain(image, 95)
    cursor(image, 214, 35, 25, -118)
    return image


for name, draw in [("help",route),("ping",speed),("welcome",arrival),("goodbye",departure)]:
    draw().resize((1200,312), Image.Resampling.NEAREST).save(ROOT / f"{name}.png", optimize=True)
