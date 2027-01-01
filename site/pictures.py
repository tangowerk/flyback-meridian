"""One scene, drawn by the rules of each machine: its dots, its colours, and how many of them may meet in one place.

The scene is our own. What comes out is a likeness, not a screenshot: each picture keeps the limits that are given for it in machines.toml,
and nothing else about the machine.
"""
import numpy as np
from PIL import Image, ImageDraw, ImageFilter


# ---- The scene.

def mix(a, b, t):
    return a + (b - a) * t[..., None]


def rgb(text):
    return np.array([int(text[i:i + 2], 16) for i in (0, 2, 4)]) / 255


def ridge(x, seed, rough, steps=7):
    """The height of a mountain range at each x, 0 to 1."""
    rng = np.random.default_rng(seed)
    y = np.zeros_like(x)
    for k in range(steps):
        points = rng.random(2 ** (k + 1) + 2)
        y += np.interp(x * (len(points) - 1), np.arange(len(points)), points) * rough ** k
    return (y - y.min()) / (y.max() - y.min())


HORIZON = 0.64
MOON = (0.66, 0.29, 0.155)


def scene(w, h, portrait=False):
    """RGB from 0 to 1. Coordinates: y from 0 to 1, x so that a unit is as long as in y."""
    wide = 3 / 4 if portrait else 4 / 3
    y, x = np.mgrid[0:h, 0:w]
    y, x = (y + 0.5) / h, (x + 0.5) / w * wide
    mid = wide / 2
    # Sky: night above, the last light at the horizon.
    stops = [(0, "05061c"), (0.25, "101046"), (0.42, "3b1a78"), (0.54, "a02a8a"), (0.60, "f0566a"), (HORIZON, "ffc35a")]
    at = [s[0] for s in stops]
    out = np.stack([np.interp(y, at, [rgb(s[1])[c] for s in stops]) for c in range(3)], -1)
    # Stars.
    for sx, sy, size in STARS:
        top, left = int(sy * 0.42 * h), int(sx * w)
        near = np.s_[max(top - h // 80, 0):top + h // 80, max(left - h // 80, 0):left + h // 80]
        d = np.hypot(x[near] - sx * wide, y[near] - sy * 0.42)
        out[near] = mix(out[near], rgb("ffffff"), np.clip(1.4 - d / (0.0022 + 0.0022 * size), 0, 1))
    # The moon, with its glow and some seas.
    mx, my, r = MOON
    mx = mid + (mx - 0.5) * wide
    d = np.hypot(x - mx, y - my)
    out = mix(out, rgb("5fb8ff"), 0.55 * np.clip(1 - (d - r) / 0.16, 0, 1) ** 2 * (d >= r))
    shade = np.clip(0.55 + ((mx - x) * 0.7 + (my - y) * 0.9) / r * 0.55, 0, 1)
    face = mix(np.broadcast_to(rgb("3d63d8"), out.shape), rgb("dff6ff"), shade)
    for cx, cy, cr in ((-0.35, -0.2, 0.30), (0.15, 0.25, 0.36), (0.35, -0.35, 0.18), (-0.25, 0.5, 0.2)):
        sea = np.clip((cr - np.hypot((x - mx) / r - cx, (y - my) / r - cy)) * 9, 0, 1)
        face = mix(face, rgb("5a86e6"), sea * 0.6)
    out = mix(out, face, np.clip((r - d) * 300, 0, 1))
    # Two ranges of mountains.
    for seed, low, high, dark, light in ((5, 0.0, 0.20, "4a2a8c", "8b4fc0"), (11, -0.015, 0.11, "1c1244", "3a2170")):
        top = HORIZON - low - high * ridge(x / wide, seed, 0.52)
        inside = (y > top) & (y < HORIZON)
        face = mix(np.broadcast_to(rgb(light), out.shape), rgb(dark), np.clip((y - top) / 0.09, 0, 1))
        out = np.where(inside[..., None], face, out)
    # The floor: a grid that runs to the horizon, and the moon's light on it.
    deep = np.clip((y - HORIZON) / (1 - HORIZON), 1e-4, 1)
    floor = mix(np.broadcast_to(rgb("3a0f5e"), out.shape), rgb("0a0620"), deep ** 0.6)
    floor = mix(floor, rgb("4f9be8"), 0.55 * np.clip(1 - np.abs(x - mx) / (0.05 + 0.12 * deep), 0, 1) * (1 - deep * 0.5))
    far = 1 / deep
    dot = np.maximum(1 / h, 1 / 400)
    across = np.abs((far * 1.15) % 1 - 0.5)
    line = np.clip(1.15 - np.abs(0.5 - across) / (dot * 1.15 * far * far / (1 - HORIZON) * 0.9), 0, 1) * (far < 12)
    along = ((x - mid) * far * 2.6) % 1
    line = np.maximum(line, np.clip(1.15 - np.minimum(along, 1 - along) / (dot * far * 2.6 * 0.8), 0, 1) * (far < 16))
    floor = mix(floor, rgb("ff3fc4"), line * np.clip(1.15 - 0.05 * far, 0.35, 1))
    out = np.where((y >= HORIZON)[..., None], floor, out)
    # A ship on its way home.
    sx, sy, s = mid - 0.20 * wide, 0.37, 0.27 * min(wide, 1.15)
    u, v = (x - sx) / s, (y - sy) / s
    body = (np.abs(u) < 0.5) & (v < 0.055 * (1 - (2 * u) ** 2) + 0.01) & (v > -0.085 * np.clip(1 - (2 * u - 0.1) ** 2, 0, 1))
    wing = (u > -0.42) & (u < 0.12) & (v > 0.0) & (v < 0.16 * (0.12 - u) / 0.54)
    fin = (u > -0.5) & (u < -0.25) & (v < 0) & (v > -0.20 * (-0.25 - u) / 0.25)
    out = np.where(fin[..., None], rgb("ff8a3c"), out)
    out = np.where(wing[..., None], rgb("c8467a"), out)
    out = np.where(body[..., None], mix(np.broadcast_to(rgb("fff1d0"), out.shape), rgb("e8825a"), np.clip(0.5 + v * 8, 0, 1)), out)
    glass = (u > 0.14) & (u < 0.34) & (v < -0.02) & (v > -0.06)
    out = np.where((glass & body)[..., None], rgb("2b6fd8"), out)
    flame = (u < -0.48) & (u > -0.80) & (np.abs(v + 0.01) < 0.035 * (u + 0.80) / 0.32)
    out = np.where(flame[..., None], mix(np.broadcast_to(rgb("ff5a3c"), out.shape), rgb("fff3a0"), np.clip((u + 0.8) / 0.32, 0, 1)), out)
    return np.clip(out, 0, 1)


STARS = np.random.default_rng(3).random((70, 3))


MASTERS = {}


def shrunk(w, h, portrait=False):
    """The scene with w by h dots, each the mean of what is in it. It is drawn once, large."""
    if portrait not in MASTERS:
        size = (1080, 1440) if portrait else (1920, 1440)
        MASTERS[portrait] = [Image.fromarray(c.astype(np.float32)) for c in np.moveaxis(scene(*size, portrait), -1, 0)]
    return np.stack([np.asarray(c.resize((w, h), Image.Resampling.BOX)) for c in MASTERS[portrait]], -1).astype(float)


# ---- Palettes.

def hexes(text):
    return np.array([rgb(t) for t in text.split()])


def cube(r, g, b):
    return np.stack(np.meshgrid(np.linspace(0, 1, r), np.linspace(0, 1, g), np.linspace(0, 1, b), indexing="ij"), -1).reshape(-1, 3)


def hues(lumas, count=15, turn=0.0, strong=0.28, low=0.06, high=0.96):
    """Colours as a video chip makes them: a phase of the colour carrier for each hue, and grey."""
    out = []
    for hue in range(count + 1):
        for luma in np.linspace(low, high, lumas):
            a = np.deg2rad(turn + (hue - 1) * 360 / count)
            i, q = (strong * np.cos(a), strong * np.sin(a)) if hue else (0, 0)
            out.append([luma + 0.956 * i + 0.621 * q, luma - 0.272 * i - 0.647 * q, luma - 1.106 * i + 1.703 * q])
    return np.clip(np.array(out), 0, 1)


PALETTES = {
    "c64": hexes("000000 ffffff 813338 75cec8 8e3c97 56ac4d 2e2c9b edf171 8e5029 553800 c46c71 4a4a4a 7b7b7b a9ff9f 706deb b2b2b2"),
    "vic20": hexes("000000 ffffff 782922 87d6dd aa5fb6 55a049 40318d bfce72 aa7449 eab489 b86962 c7ffff ea9ff6 94e089 8071cc ffffb2"),
    "spectrum": hexes("000000 0000d7 d70000 d700d7 00d700 00d7d7 d7d700 d7d7d7 0000ff ff0000 ff00ff 00ff00 00ffff ffff00 ffffff"),
    "tms9918": hexes("000000 21c842 5edc78 5455ed 7d76fc d4524d 42ebf5 fc5554 ff7978 d4c154 e6ce80 21b03b c95bba cccccc ffffff"),
    "cpc": cube(3, 3, 3),
    "eight": cube(2, 2, 2),
    "cga": hexes("000000 55ffff ff55ff ffffff"),
    "ega": hexes("000000 0000aa 00aa00 00aaaa aa0000 aa00aa aa5500 aaaaaa 555555 5555ff 55ff55 55ffff ff5555 ff55ff ffff55 ffffff"),
    "apple2": hexes("000000 ffffff 14f53c ff44fd 14cffd ff6a3c"),
    "intellivision": hexes("000000 002dff ff3d10 c9cfab 386b3f 00a756 faea50 fffcff bdacc8 24b8ff ffb41f 546e00 ff4e57 a496ff 75cc80 b51a58"),
    "odyssey2": hexes("000000 0e3dd4 00981b 00bbd9 c70008 cc16b3 9d8710 e1dee1 5f6e6b 6aa1ff 3df07a 31ffff ff4255 ff98ff d9ad5d ffffff"),
    "channelf": hexes("101010 fdfdfd ff3153 02cc5d 4b3ff3 e0e0e0 91ffa6 ced0ff"),
    "coco": hexes("07ff00 ffff00 3b08ff cc003b ffffff 07e399 ff1cff ff8100 000000"),
    "thomson": hexes("000000 ff0000 00ff00 ffff00 0000ff ff00ff 00ffff ffffff bbbbbb dd7777 77dd77 dddd77 7777dd dd77ee bbffff ee7700"),
    "nes": hexes("626262 001fb2 2404c8 5200b2 730076 800024 730b00 522800 244400 005700 005c00 005324 003c76 000000 ababab 0d57ff 4b30ff 8a13ff bc08d6 d21269 c72e00 9d5400 607b00 209800 00a300 009942 007db4 "
                 "ffffff 53aeff 9085ff d365ff ff57ff ff5dcf ff7757 fa9e00 bdc700 7ae700 43f611 26ef7e 2cd5f6 4e4e4e b6e1ff ced1ff e9c3ff ffbcff ffbdf4 ffc6c3 ffd59a e9e681 cef481 b6fb9a a9fac3 a9f0f4 b8b8b8"),
    "grey2": hexes("000000 ffffff"),
    "paper": hexes("141414 f4f4ee"),
    "green4": hexes("081820 346856 88c070 e0f8d0"),
    "atari2600": hues(8, turn=-205, strong=0.22),
    "atari8": hues(16, turn=-205, strong=0.21),
    "ted": hues(8, turn=-30, strong=0.20),
}


# ---- From the scene to the machine's picture.

BAYER = np.array([[0, 2], [3, 1]])
for _ in range(2):
    BAYER = np.block([[4 * BAYER, 4 * BAYER + 2], [4 * BAYER + 3, 4 * BAYER + 1]])
BAYER = (BAYER + 0.5) / BAYER.size - 0.5


def dither(picture, strength):
    h, w = picture.shape[:2]
    return picture + np.tile(BAYER, (h // 8 + 1, w // 8 + 1))[:h, :w, None] * strength


def lab(c):
    """Oklab: as far apart as they look."""
    c = np.clip(c, 0, 1)
    c = np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)
    lms = np.cbrt(c @ np.array([[0.4122, 0.2119, 0.0883], [0.5363, 0.6807, 0.2817], [0.0514, 0.1074, 0.6300]]))
    return lms @ np.array([[0.2105, 1.9780, 0.0259], [0.7936, -2.4286, 0.7828], [-0.0041, 0.4506, -0.8087]])


def distances(pixels, palette):
    a, b = lab(pixels), lab(palette)
    return ((a[..., None, :] - b) ** 2 * np.array([1.0, 1.4, 1.4])).sum(-1)


def nearest(picture, palette):
    out = np.empty(picture.shape[:2], int)
    for y in range(0, len(picture), 16):
        out[y:y + 16] = distances(picture[y:y + 16], palette).argmin(-1)
    return palette[out]


def chosen(picture, count, levels=None):
    """The best `count` colours for this picture, each with `levels` steps of red, green and blue."""
    small = Image.fromarray((picture * 255).astype(np.uint8)).quantize(count, Image.Quantize.MEDIANCUT, kmeans=4)
    palette = np.array(small.getpalette()[:3 * count]).reshape(-1, 3) / 255
    return np.unique(steps(palette, levels), axis=0) if levels else palette


def steps(c, levels):
    n = np.broadcast_to(np.array(levels), (3,)) - 1
    return np.round(np.clip(c, 0, 1) * n) / n


def in_cells(picture, palette, cell, count, shared=0):
    """At most `count` colours in each cell; `shared` of them are the same everywhere."""
    h, w = picture.shape[:2]
    cw, ch = cell
    d = distances(picture, palette)
    d = d.reshape(h // ch, ch, w // cw, cw, -1).transpose(0, 2, 1, 3, 4).reshape(-1, cw * ch, len(palette))
    best = np.full(d.shape[:2], np.inf)
    allowed = np.zeros((len(d), len(palette)), bool)
    for k in range(count):
        gain = np.minimum(best[..., None], d).sum(1)
        pick = np.full(len(d), gain.sum(0).argmin()) if k < shared else gain.argmin(1)
        allowed[np.arange(len(d)), pick] = True
        best = np.minimum(best, d[np.arange(len(d)), :, pick])
    index = np.where(allowed[:, None, :], d, np.inf).argmin(-1)
    index = index.reshape(h // ch, w // cw, ch, cw).transpose(0, 2, 1, 3).reshape(h, w)
    return palette[index]


def vector(w, h, colour):
    """Lines of light, as a beam draws them: nothing is filled."""
    k = 2
    layer = Image.new("RGB", (w * k, h * k))
    pen = ImageDraw.Draw(layer)
    wide = w / h

    def line(points, tone, width=3):
        pen.line([(x / wide * w * k, y * h * k) for x, y in points], fill=tone if colour else "#dfeaff", width=width, joint="curve")
    mx, my, r = MOON
    mx = mx * wide
    turn = np.linspace(0, 2 * np.pi, 49)
    line([(mx + r * np.cos(a), my + r * np.sin(a)) for a in turn], "#58c8ff", 4)
    for cx, cy, cr in ((-0.35, -0.2, 0.30), (0.15, 0.3, 0.34), (0.4, -0.35, 0.16)):
        line([(mx + r * (cx + cr * np.cos(a)), my + r * (cy + cr * np.sin(a))) for a in turn[::4]], "#3c78e8", 2)
    x = np.linspace(0, 1, 34)
    line(list(zip(x * wide, HORIZON - 0.19 * ridge(x, 5, 0.52))), "#b060ff")
    line([(0, HORIZON), (wide, HORIZON)], "#ffc040")
    for far in (1, 1.25, 1.65, 2.3, 3.5, 6.5):
        y = HORIZON + (1 - HORIZON) / far * 0.995
        line([(0, y), (wide, y)], "#ff40c0", 2)
    for i in range(-9, 10):
        line([(wide / 2 + i * 0.026, HORIZON), (wide / 2 + i * 0.26, 1)], "#ff40c0", 2)
    sx, sy, s = 0.3 * wide, 0.37, 0.31
    for shape, tone in (([(-.5, 0), (-.46, -.19), (-.27, -.05), (.1, -.085), (.5, 0), (.1, .06), (-.5, .03), (-.5, 0)], "#ffe060"), ([(.12, .05), (-.42, .17), (-.36, .05)], "#ff6040"),
                        ([(.14, -.07), (.2, -.025), (.36, -.03)], "#58c8ff"), ([(-.5, 0), (-.72, .012), (-.5, .03)], "#ff6040")):
        line([(sx + u * s, sy + v * s) for u, v in shape], tone, 4)
    for i in range(26):
        a, b, _ = STARS[i]
        pen.ellipse([a * w * k - 2, b * 0.4 * h * k - 2, a * w * k + 2, b * 0.4 * h * k + 2], fill="#ffffff")
    light = np.asarray(layer) / 255
    glow = sum(np.asarray(layer.filter(ImageFilter.GaussianBlur(b))) / 255 * s for b, s in ((3, 1.1), (11, 0.9)))
    return np.clip(light + glow + np.array([0.012, 0.016, 0.03]), 0, 1)


def diffused(picture, palette):
    """Black and white, as Bill Atkinson did it: an eighth of the fault to six neighbours."""
    grey = picture @ np.array([0.30, 0.56, 0.14])
    grey = np.pad(np.clip((grey - 0.03) * 1.35, 0, 1) ** 0.8, ((0, 2), (1, 2)))
    h, w = picture.shape[:2]
    out = np.zeros((h, w), int)
    for y in range(h):
        for x in range(1, w + 1):
            out[y, x - 1] = on = grey[y, x] > 0.5
            e = (grey[y, x] - on) / 8
            for dy, dx in ((0, 1), (0, 2), (1, -1), (1, 0), (1, 1), (2, 0)):
                grey[y + dy, x + dx] += e
    return palette[out]


def draw(rules):
    """`rules` is the table `draws` of a machine."""
    w, h = rules["size"]
    how = rules.get("how", "palette")
    portrait = rules.get("portrait", False)
    if how == "vector":
        return vector(w, h, rules.get("colour", False))
    picture = shrunk(w, h, portrait)
    # Who has few colours shows more with strong ones.
    picture = np.clip((picture - 0.5) * rules.get("contrast", 1.0) + 0.5 + rules.get("light", 0.0), 0, 1)
    if how == "diffused":
        return diffused(picture, PALETTES[rules["palette"]])
    if how == "overlay":
        # White dots, and strips of coloured foil on the glass.
        on = dither(picture, 0.5) @ np.array([0.30, 0.56, 0.14]) > 0.36
        foil = np.ones((h, 1, 3))
        for a, b, tone in rules["foils"]:
            foil[int(a * h):int(b * h)] = rgb(tone)
        return on[..., None] * foil
    levels = rules.get("levels")
    if how == "chosen":
        palette = chosen(picture, rules["colours"], levels)
    elif how == "free":
        return steps(dither(picture, rules.get("dither", 1 / np.max(levels))), levels)
    else:
        palette = PALETTES[rules["palette"]]
    picture = dither(picture, rules.get("dither", 0.12))
    if "best" in rules:
        # Any of them, but only so many in the whole picture.
        d = distances(picture[::2, ::2].reshape(-1, 3), palette)
        best, picks = np.full(len(d), np.inf), []
        for _ in range(rules["best"]):
            pick = np.minimum(best[:, None], d).sum(0).argmin()
            picks.append(pick)
            best = np.minimum(best, d[:, pick])
        palette = palette[picks]
    if "cell" in rules:
        return in_cells(picture, palette, rules["cell"], rules["in_cell"], rules.get("shared", 0))
    return nearest(picture, palette)


def save(picture, path, size=(800, 600)):
    """Whole dots, large enough that a browser only has to make them smaller."""
    h, w = picture.shape[:2]
    if h > size[1]:
        kx = ky = 1
    else:
        kx, ky = -(-size[0] // w), -(-size[1] // h)
    data = np.round(np.repeat(np.repeat(picture, ky, 0), kx, 1) * 255).astype(np.uint8)
    Image.fromarray(data).save(path, lossless=True, quality=90, method=5)
