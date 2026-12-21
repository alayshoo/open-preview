"""Renders assets/open-preview.ico at every Windows icon size.

Same artwork as src/icon.rs (the runtime window icon), drawn on a 64-unit grid
and rasterized per size so small icons stay crisp. Requires Pillow.

The app's shape and colour: Material 3 Expressive's nine-lobed "cookie" in
the default deep blue, lit from the top left, with a rounded play glyph.
"""

import math
import pathlib

from PIL import Image

# Tones of the default palette (hue 258, chroma 48): 50 at the lit corner,
# 35 at the far one, and the glyph at 95.
A = (60, 121, 192)
B = (0, 83, 151)
GLYPH = (235, 241, 255)
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]

LOBES = 9
RADIUS = 31.0  # to the lobes' tips
DEPTH = 0.075
# Play triangle, nudged right of centre so it looks centred, and its corner
# rounding.
TRIANGLE = [(24.5, 19.0), (45.5, 32.0), (24.5, 45.0)]
ROUND = 3.0


def cookie(fx, fy):
    """Signed distance (roughly) outside the scalloped shape."""
    dx, dy = fx - 32.0, fy - 32.0
    a = math.atan2(dy, dx) + math.pi / 2  # a lobe straight up
    r = RADIUS * (1 - DEPTH + DEPTH * math.cos(LOBES * a))
    return math.hypot(dx, dy) - r


def segment(px, py, a, b):
    (ax, ay), (bx, by) = a, b
    dx, dy = bx - ax, by - ay
    t = max(0.0, min(1.0, ((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)))
    return math.hypot(px - ax - t * dx, py - ay - t * dy)


def inside(px, py, poly):
    # Clockwise on screen: inside is right of every edge.
    for (ax, ay), (bx, by) in zip(poly, poly[1:] + poly[:1]):
        if (bx - ax) * (py - ay) - (by - ay) * (px - ax) < 0:
            return False
    return True


def shrink(poly, r):
    """The triangle pulled in by r, so growing it back by r rounds its corners:
    scaled about its incentre, every edge moves in by exactly r."""
    (ax, ay), (bx, by), (cx, cy) = poly
    a, b, c = math.dist(poly[1], poly[2]), math.dist(poly[2], poly[0]), math.dist(poly[0], poly[1])
    ix, iy = (a * ax + b * bx + c * cx) / (a + b + c), (a * ay + b * by + c * cy) / (a + b + c)
    area = abs((bx - ax) * (cy - ay) - (cx - ax) * (by - ay)) / 2
    k = 1 - r / (2 * area / (a + b + c))  # inradius
    return [(ix + (x - ix) * k, iy + (y - iy) * k) for x, y in poly]


CORE = shrink(TRIANGLE, ROUND)


def glyph(fx, fy):
    d = min(segment(fx, fy, a, b) for a, b in zip(CORE, CORE[1:] + CORE[:1]))
    return (-d if inside(fx, fy, CORE) else d) - ROUND


def render(n):
    img = Image.new("RGBA", (n, n))
    s = n / 64.0  # pixels per design unit
    px = img.load()
    for y in range(n):
        for x in range(n):
            fx, fy = (x + 0.5) / s, (y + 0.5) / s
            cover = min(max(0.5 - cookie(fx, fy) * s, 0.0), 1.0)
            if cover <= 0:
                continue
            t = min(max((fx + fy - 12) / 104.0, 0.0), 1.0)
            c = [a + (b - a) * t for a, b in zip(A, B)]
            g = min(max(0.5 - glyph(fx, fy) * s, 0.0), 1.0)
            rgb = [round(ci + (gi - ci) * g) for ci, gi in zip(c, GLYPH)]
            px[x, y] = (*rgb, round(cover * 255))
    return img


if __name__ == "__main__":
    out = pathlib.Path(__file__).resolve().parent.parent / "assets" / "open-preview.ico"
    out.parent.mkdir(exist_ok=True)
    images = [render(n) for n in SIZES]
    images[-1].save(out, sizes=[(n, n) for n in SIZES], append_images=images[:-1])
    images[-1].save(out.with_suffix(".png"))
    print(f"wrote {out}")
