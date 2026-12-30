"""Render the five ticket-desk monochrome scenes offline with the existing primitives."""

from math import cos, pi, sin, tau

from PIL import Image, ImageDraw
from nightshift import sparks
from scenes import INK, PAPER, ROOT, box, disc, dither, field, mist, poly, sprite, water
from setup_scenes import crescent, hills


def pines(scene, xs, base=60):
    for x in xs:
        top = 18 + (x * 19) % 20
        box(scene, INK, x - 1, top, x + 1, base)
        for y in range(top, base - 8, 6):
            w = 3 + (y - top) / 4
            poly(scene, INK, (x - w, y + 12), (x, y - 3), (x + w, y + 12))


def verified(t):
    """The gate stands open, a lit path winds to the moon and Q waves you through."""
    p = tau * t
    scene = field(lambda x, y: mist(x, y, 130, 52))
    sparks(scene, p, 42, 30)
    disc(scene, 218, 84, 20, 15)
    disc(scene, PAPER, 84, 20, 11)
    hills(scene, 40, 6, 2, 63)
    hills(scene, 48, 7, 5, 29)
    # Winding bright trail from the gate towards the moonlit hills.
    for i in range(22):
        u = i / 21
        x = 180 - 96 * u + 12 * sin(u * pi)
        y = 67 - 24 * u + 3 * sin(u * 2 * pi)
        glow = 218 if (i + round(4 * t)) % 3 else PAPER
        disc(scene, glow, x, y, 2 - 1.2 * u)
    # Fence line with the gate leaf swung open inwards.
    for side in (0, 1):
        start = 206 * side
        end = 150 if side == 0 else 300
        for x in range(start, end, 14):
            box(scene, INK, x, 38, x + 2, 68)
            poly(scene, INK, (x - 1, 38), (x + 1, 34), (x + 3, 38))
        box(scene, INK, start, 44, end, 46)
        box(scene, INK, start, 58, end, 60)
    # Gate posts and the open leaf, breathing a few degrees.
    box(scene, INK, 146, 32, 152, 68)
    box(scene, INK, 200, 32, 206, 68)
    swing = 17 + 2 * sin(p)
    leaf = [(152, 36), (152 + swing, 42), (152 + swing, 68), (152, 68)]
    poly(scene, 29, *leaf)
    for i in range(3):
        y = 42 + i * 9
        box(scene, 168, 152, y, 152 + swing - 2, y + 2)
    poly(scene, INK, (152, 36), (154, 36), (154, 68), (152, 68))
    box(scene, INK, 0, 66, 300, 78)
    poly(scene, 63, (166, 66), (194, 66), (229, 78), (131, 78))
    dither(scene)
    # Smiling Q in front of the opening, sparkles either side.
    y = 48 + round(sin(p))
    sprite(scene, 191, y, 30, -102 + round(4 * sin(p)), "happy", gaze=-3)
    for sx, sy in ((163, 30), (217, 27)):
        r = max(0.0, 1.6 * sin(p + sx)) + 0.6
        box(scene, PAPER, sx - r, sy, sx + r, sy)
        box(scene, PAPER, sx, sy - r, sx, sy + r)
    # A sparkle beside the open gate.
    for sx, sy in ((168, 24), (134, 18)):
        r = max(0.0, 2 * sin(p + sx))
        if r:
            box(scene, PAPER, sx - r, sy, sx + r, sy)
            box(scene, PAPER, sx, sy - r, sx, sy + r)
    return scene


def opened(t):
    """Q peeks over an unfolded letter among the pines."""
    p = tau * t
    scene = field(lambda x, y: mist(x, y, 150, 50) * 1.1)
    crescent(scene, 232, 19, 12)
    sparks(scene, p, 30, 26)
    hills(scene, 42, 7, 1, 63)
    hills(scene, 52, 6, 4, 29)
    pines(scene, (26, 44, 78, 96, 210, 226, 262, 280))
    box(scene, INK, 0, 62, 300, 78)
    water(scene, 64, p)
    # Unfolded letter: open envelope below, sheet rising out of it.
    y = 46
    rise = round(2 * sin(p))
    poly(scene, INK, (118, y + 12), (150, y - 2), (182, y + 12), (182, y + 30), (118, y + 30))
    poly(scene, 168, (121, y + 12), (150, y + 1), (179, y + 12), (150, y + 24))
    box(scene, 63, 121, y + 12, 179, y + 27)
    # The sheet itself, ajar above the envelope.
    top = y - 24 + rise
    box(scene, INK, 131, top - 1, 169, y + 14)
    box(scene, PAPER, 132, top, 168, y + 13)
    for i in range(4):
        box(scene, 110, 136, top + 4 + i * 5, 164 - 8 * (i % 2), top + 5 + i * 5)
    dither(scene)
    # Q peeks over the sheet's upper edge.
    sprite(scene, 150, top - 2 + rise, 24, -78 + round(4 * sin(p)), "curious", gaze=round(2 * sin(p)))
    poly(scene, 218, (121, y + 12), (150, y + 24), (179, y + 12), (179, y + 27), (121, y + 27))
    for base, shade in ((24, INK), (27, PAPER)):
        poly(scene, shade, (121, y + base), (150, y + base - 12), (179, y + base))
    return scene


def desk(t):
    """Q writes at the desk under a gooseneck lamp, the moon in the window."""
    p = tau * t
    scene = field(lambda x, y: INK + 56 * sin(x / 91) ** 2 + 30)
    # Window with the night sky on the right wall.
    box(scene, INK, 216, 8, 286, 44)
    box(scene, 29, 219, 11, 283, 41)
    pane = Image.new("L", scene.size)
    box(pane, 255, 220, 12, 282, 40)
    night = field(lambda x, y: INK + 92 * sin(x / 60) ** 2)
    scene.paste(night, mask=pane)
    crescent(scene, 269, 18, 6)
    for i in range(9):
        x, y = 222 + (i * 17) % 58, 14 + (i * 23) % 24
        disc(scene, 168 if sin(p + i) < 0.6 else PAPER, x, y, 0.5)
    box(scene, INK, 250, 11, 252, 41)
    box(scene, INK, 219, 25, 283, 27)
    box(scene, INK, 0, 0, 300, 3)
    # Desk surface.
    box(scene, INK, 0, 56, 300, 78)
    box(scene, 63, 0, 56, 300, 58)
    poly(scene, 29, (0, 58), (300, 58), (300, 62), (0, 62))
    # Gooseneck lamp at the left of the desk, glow pulsing gently.
    lx, ly = 68, 56
    box(scene, INK, lx - 8, ly - 2, lx + 8, ly)
    glow = round(200 + 30 * sin(p))
    curve = [(2 * (lx + round(4 * sin(i / 6))), 2 * (ly - i)) for i in range(2, 22, 2)]
    ImageDraw.Draw(scene).line(curve, INK, 4)
    shade_x, shade_y = lx + 6, ly - 24
    poly(scene, INK, (shade_x - 7, shade_y - 4), (shade_x + 7, shade_y - 4), (shade_x + 4, shade_y + 3), (shade_x - 4, shade_y + 3))
    disc(scene, glow, shade_x, shade_y + 3, 2)
    for i in range(5):
        spread = 3 + i * 4
        tone = 63 + round(40 * (1 - i / 5))
        poly(scene, tone, (shade_x - spread // 2, shade_y + 4 + i * 5), (shade_x + spread // 2, shade_y + 4 + i * 5), (shade_x + spread, shade_y + 9 + i * 5), (shade_x - spread, shade_y + 9 + i * 5))
    box(scene, glow, shade_x - 12, ly - 1, shade_x + 12, ly)
    # Papers on the desk, top sheet fluttering.
    flutter = round(sin(2 * p))
    for i, px in enumerate((178, 172)):
        poly(scene, 218, (px, 51 + 2 * i), (px + 20, 50 + 2 * i), (px + 20, 55 + 2 * i), (px, 56 + 2 * i))
    poly(scene, PAPER, (166, 48), (186, 47 + flutter), (186, 54), (166, 55))
    for i in range(2):
        box(scene, 110, 169, 49 + i * 3, 183, 50 + i * 3)
    dither(scene)
    # Q behind the desk, writing, gaze down at the papers.
    sprite(scene, 128, 44 + round(sin(p)), 27, -95 + round(3 * sin(p)), "open", gaze=2)
    return scene


def closed(t):
    """The sealed letter rests by the lake, Q asleep beside it under the moon."""
    p = tau * t
    scene = field(lambda x, y: mist(x, y, 150, 46))
    sparks(scene, p, 34, 26)
    moon_x, moon_y = 150, 22
    disc(scene, PAPER, moon_x, moon_y, 13)
    hills(scene, 40, 6, 3, 63)
    hills(scene, 48, 5, 1, 29)
    pines(scene, (18, 36, 74, 234, 252, 278), base=58)
    # Sealed envelope centred above the shore line.
    y = 40
    box(scene, INK, 115, y - 1, 185, y + 27)
    box(scene, 168, 117, y + 1, 183, y + 25)
    for base, shade in ((1, 218), (3, INK)):
        poly(scene, shade, (117, y + base), (150, y + base + 12), (183, y + base))
    # Checkmark seal.
    disc(scene, INK, 150, y + 15, 6)
    disc(scene, 110, 150, y + 15, 5)
    poly(scene, PAPER, (146, y + 15), (148, y + 13), (150, y + 15), (155, y + 9), (157, y + 11), (150, y + 19), (146, y + 17))
    box(scene, INK, 0, 62, 300, 78)
    water(scene, 64, p)
    dither(scene)
    # Q resting against the envelope, eyes closed, gently breathing.
    rest = round(sin(p))
    sprite(scene, 103, 52 + rest, 22, -118, "open", blink=1)
    return scene


def archive(t):
    """The filing shelves at night: one drawer open, a small lamp, Q peeking."""
    p = tau * t
    scene = field(lambda x, y: INK + 48 * sin(x / 80) ** 2 + 26)
    # Small lamp on top of the cabinet, glow breathing.
    glow = round(190 + 40 * sin(p))
    box(scene, INK, 52, 4, 60, 12)
    disc(scene, glow, 56, 4, 2)
    for i in range(3):
        spread = 5 + i * 6
        tone = 63 + round(30 * (1 - i / 3))
        poly(scene, tone, (56 - spread // 2, 6 + i * 3), (56 + spread // 2, 6 + i * 3), (56 + spread, 9 + i * 3), (56 - spread, 9 + i * 3))
    # Shelving cabinet across the wall.
    box(scene, 29, 30, 12, 250, 68)
    box(scene, INK, 30, 12, 250, 14)
    box(scene, INK, 30, 66, 250, 69)
    # Shelf rows of book-spine folders, varied heights, tones and leans.
    for row, top in ((0, 17), (1, 38)):
        shelf = top + 13
        box(scene, INK, 30, shelf, 250, shelf + 2)
        x = 36
        seed = row * 5
        while x < 236:
            seed = (seed * 7 + 3) % 11
            h = 8 + seed % 5
            w = 4 + seed % 3
            lean = (seed % 3) - 1 if seed % 4 == 0 else 0
            tone = (63, 110, 168, 218)[seed % 4]
            poly(scene, tone, (x, shelf), (x + lean, shelf - h), (x + w + lean, shelf - h), (x + w, shelf))
            x += w + 3 + seed % 4
    # Open drawer in the bottom row, folders fanning out of it.
    box(scene, INK, 60, 52, 150, 69)
    box(scene, 110, 62, 54, 148, 69)
    disc(scene, INK, 105, 60, 2)
    for i in range(4):
        x = 68 + i * 18
        lift = round(2 * sin(p + i))
        tone = (168, 218, 110, 168)[i]
        tilt = 3 - i * 2
        poly(scene, INK, (x - 1, 54), (x + tilt - 1, 42 - lift), (x + tilt + 11, 42 - lift), (x + 13, 54))
        poly(scene, tone, (x, 54), (x + tilt, 43 - lift), (x + tilt + 10, 43 - lift), (x + 12, 54))
    box(scene, INK, 58, 66, 152, 70)
    dither(scene)
    # Q peeks out from behind the cabinet's right edge.
    peek = round(3 * sin(p))
    sprite(scene, 246 + peek, 32, 24, -70 + round(4 * sin(p)), "curious", gaze=-2)
    box(scene, INK, 258, 10, 300, 70)
    box(scene, 29, 256, 10, 258, 70)
    return scene


SCENES = [
    ("verified", verified),
    ("ticket-open", opened),
    ("ticket-desk", desk),
    ("ticket-closed", closed),
    ("ticket-archive", archive),
]


def contact(sheet):
    out = Image.new("L", (1200, 312 * len(SCENES)))
    for i, (_, frame) in enumerate(sheet):
        out.paste(frame, (0, 312 * i))
    return out


if __name__ == "__main__":
    sheet = []
    for name, scene in SCENES:
        frames = [scene(i / 48).resize((1200, 312), Image.Resampling.NEAREST) for i in range(48)]
        frames[0].save(ROOT / f"{name}.png", optimize=True)
        frames[0].save(
            ROOT / f"{name}.gif",
            save_all=True,
            append_images=frames[1:],
            duration=100,
            loop=0,
            disposal=1,
            optimize=True,
        )
        sheet.append((name, frames[0]))
    target = ROOT.parent.parent / "target" / "review"
    target.mkdir(parents=True, exist_ok=True)
    contact(sheet).save(target / "desk2160.png", optimize=True)
    print("rendered", [name for name, _ in SCENES])
