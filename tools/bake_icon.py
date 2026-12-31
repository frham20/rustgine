"""Bake the icon of the program, a low-poly block of terrain, into assets/app. Requires Pillow."""
from pathlib import Path

from PIL import Image, ImageDraw

SIZES = (16, 20, 24, 32, 40, 48, 64, 128, 256)
SCALE = 8  # supersampling

# Heights of the corners of the facets, rows from the back of the block to the front.
# The small sizes take the coarse grid, whose shapes survive a few pixels.
FINE = (
    (30, 34, 40, 36, 30, 24, 18),
    (34, 64, 100, 70, 40, 28, 20),
    (38, 96, 172, 104, 62, 46, 24),
    (10, 56, 104, 72, 80, 72, 30),
    (6, 8, 30, 40, 46, 40, 24),
    (6, 4, 6, 18, 28, 26, 18),
    (6, 4, 4, 6, 18, 20, 14),
)
COARSE = (
    (30, 46, 34, 20),
    (44, 170, 70, 28),
    (8, 10, 58, 34),
    (6, 6, 20, 18),
)
WATER = 14

GRASS = (92, 170, 66)
MEADOW = (132, 190, 72)
ROCK = (134, 122, 112)
SNOW = (244, 248, 252)
SAND = (222, 196, 132)
LAKE = (44, 142, 214)
SOIL = (156, 102, 62)
BEDROCK = (104, 68, 48)
OUTLINE = (22, 30, 40)


def shade(colour, light):
    return tuple(min(255, round(c * light)) for c in colour) + (255,)


def normal(a, b, c):
    u = [b[i] - a[i] for i in range(3)]
    v = [c[i] - a[i] for i in range(3)]
    n = (u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0])
    length = sum(x * x for x in n) ** 0.5
    n = tuple(x / length for x in n)
    return n if n[1] > 0 else tuple(-x for x in n)


def ground(triangle):
    """The colour of a facet below the snow, from its height and its slope, and its normal."""
    heights = [p[1] for p in triangle]
    mean = sum(heights) / 3
    if max(heights) <= WATER:
        return LAKE, (0.0, 1.0, 0.0)
    n = normal(*triangle)
    if mean > 54 or n[1] < 0.45:
        return ROCK, n
    if mean < 17:
        return SAND, n
    return (GRASS if mean > 30 else MEADOW), n


def clip(polygon, height, above):
    """The part of a polygon above, or below, a height."""
    kept = []
    for a, b in zip(polygon, polygon[1:] + polygon[:1]):
        inside = [(p[1] >= height) == above for p in (a, b)]
        if inside[0]:
            kept.append(a)
        if inside[0] != inside[1]:
            t = (height - a[1]) / (b[1] - a[1])
            kept.append(tuple(a[k] + (b[k] - a[k]) * t for k in range(3)))
    return kept


def render(size):
    # The small sizes get more snow, or the cap would vanish.
    grid, snow_line = (COARSE, 88) if size <= 32 else (FINE, 100)
    cells = len(grid) - 1
    canvas = size * SCALE
    unit = canvas / 256.0
    half_width, half_depth, base = 122.0, 64.0, 40.0

    def project(x, y, z):
        # x and z run from 0 to 1 along the two edges of the block, y is a height.
        return (
            (128 + (x - z) * half_width) * unit,
            (98 + (x + z) * half_depth - y * 0.72) * unit,
        )

    def point(i, j):
        return (i / cells, max(grid[j][i], WATER), j / cells)

    image = Image.new("RGBA", (canvas, canvas), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)

    def face(points, colour):
        draw.polygon([project(*p) for p in points], fill=colour)

    # The two cut sides that face the viewer: soil on bedrock, and the water over them.
    front = [point(i, cells) for i in range(cells + 1)]
    right = [point(cells, j) for j in range(cells, -1, -1)]
    for edge, light in ((front, 1.0), (right, 0.72)):
        for a, b in zip(edge, edge[1:]):
            raw = [grid[round(p[2] * cells)][round(p[0] * cells)] for p in (a, b)]
            floor = [(p[0], min(h, p[1]), p[2]) for p, h in zip((a, b), raw)]
            low = [(p[0], -base, p[2]) for p in (a, b)]
            middle = [(p[0], -base * 0.45, p[2]) for p in (a, b)]
            face([floor[0], floor[1], middle[1], middle[0]], shade(SOIL, light))
            face([middle[0], middle[1], low[1], low[0]], shade(BEDROCK, light))
            if min(raw) < WATER:
                face([a, b, floor[1], floor[0]], shade(LAKE, light * 0.82))

    # The ground, from the back to the front.
    sun = (-0.55, 0.72, 0.42)
    order = sorted(((i, j) for j in range(cells) for i in range(cells)), key=sum)
    for i, j in order:
        a, b, c, d = point(i, j), point(i + 1, j), point(i + 1, j + 1), point(i, j + 1)
        # Cut each cell along its higher diagonal, so that ridges stay sharp.
        if a[1] + c[1] >= b[1] + d[1]:
            triangles = ((a, b, c), (a, c, d))
        else:
            triangles = ((a, b, d), (b, c, d))
        for triangle in triangles:
            colour, n = ground([(p[0] * 240, p[1], p[2] * 240) for p in triangle])
            facing = max(0.0, sum(n[k] * sun[k] for k in range(3)))
            foot = clip(list(triangle), snow_line, False)
            if len(foot) >= 3:
                face(foot, shade(colour, 0.45 + 0.8 * facing))
            cap = clip(list(triangle), snow_line, True)
            if len(cap) >= 3:
                # Snow stays bright on the side away from the Sun.
                face(cap, shade(SNOW, 0.72 + 0.4 * facing))

    if size <= 24:
        return image.resize((size, size), Image.LANCZOS)
    alpha = image.getchannel("A")
    rim = max(1, round(canvas / 110))
    grown = Image.new("L", image.size, 0)
    for dx in (-rim, 0, rim):
        for dy in (-rim, 0, rim):
            grown.paste(255, (dx, dy), alpha)
    backing = Image.new("RGBA", image.size, OUTLINE + (0,))
    backing.putalpha(grown)
    backing.alpha_composite(image)
    return backing.resize((size, size), Image.LANCZOS)


def main():
    out = Path(__file__).resolve().parent.parent / "assets" / "app"
    out.mkdir(parents=True, exist_ok=True)
    images = [render(size) for size in SIZES]
    images[-1].save(
        out / "rustgine.ico",
        sizes=[(size, size) for size in SIZES],
        append_images=images[:-1],
    )


if __name__ == "__main__":
    main()
