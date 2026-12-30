#!/usr/bin/env python3
"""Makes what the trial of the effects draws: assets.py DIR MATERIALS ASTCENC [PART...]     (light, ship, materials, land)

DIR gets the files; MATERIALS has the folders of ambientCG's Grass004, Ground037, Ground054, Rock030 and Snow010A (1K-JPG, https://ambientcg.com, CC0 1.0);
ASTCENC is Arm's encoder. Everything else is calculated: a coast, a ship that is only a body to measure with, clouds, waves, the light of the sky.
"""
import pathlib
import struct
import subprocess
import sys

import numpy as np
from PIL import Image
from scipy import ndimage

HERE = pathlib.Path(__file__).parent
OUT, MATERIALS, ASTCENC = map(pathlib.Path, sys.argv[1:4])
SIDE, WORLD = 2048, 16384.0
SUN = np.array([-.80, .30, -.52])
SUN /= np.linalg.norm(SUN)
LIGHT, RAY, MIE, THIN = np.array([8.5, 5.4, 2.9]), np.array([.9e-5, 2.0e-5, 4.6e-5]), 1.0e-5, 1 / 1400
rng = np.random.default_rng(7)


def noise(side, cells, seed):
    """Smooth, from 0 to 1, repeats at the edges."""
    g = np.random.default_rng(seed).random((cells, cells)).astype(np.float32)
    x = np.arange(side) * cells / side
    return ndimage.map_coordinates(g, np.meshgrid(x, x, indexing="ij"), order=3, mode="grid-wrap")


def layers(side, cells, count, seed, gain=.5):
    out, much = np.zeros((side, side), np.float32), 1.0
    for i in range(count):
        if cells << i > side // 2:
            break
        out += (noise(side, cells << i, seed + i) - .5) * much
        much *= gain
    return out


def ridges(side, cells, count, seed):
    """Crests; the small ones only where the large ones are high. Bent, or they run in long curves."""
    bent = [np.arange(side)[:, None] + layers(side, 7, 6, seed + 50) * 330, np.arange(side)[None] + layers(side, 7, 6, seed + 70) * 330]
    out, much, weight = np.zeros((side, side), np.float32), 1.0, 1.0
    for i in range(count):
        n = (1 - np.abs(ndimage.map_coordinates(noise(side, cells << i, seed + i), bent, order=1, mode="grid-wrap") * 2 - 1) * 1.6).clip(0, 1) ** 2 * weight
        out += n * much
        weight, much = (n * 1.8).clip(0, 1), much * .5
    return out


def smooth(a, b, x):
    t = ((x - a) / (b - a)).clip(0, 1)
    return t * t * (3 - 2 * t)


def astc(name, picture, block, srgb=False):
    """With all levels, in one file: side, block, levels, then for each its bytes."""
    levels, img = [], picture.astype(np.float32)
    work = OUT / "work"
    work.mkdir(exist_ok=True)
    while True:
        Image.fromarray(img.round().clip(0, 255).astype(np.uint8)).save(work / "l.png")
        subprocess.run([ASTCENC, "-cs" if srgb else "-cl", work / "l.png", work / "l.astc", f"{block}x{block}", "-medium", "-silent", "-j", "4"], check=True)
        levels.append((work / "l.astc").read_bytes()[16:])
        if img.shape[0] == 1:
            break
        light = (img / 255) ** 2.2 if srgb else img / 255
        light = light.reshape(img.shape[0] // 2, 2, img.shape[1] // 2, 2, -1).mean((1, 3))
        img = (light ** (1 / 2.2) if srgb else light) * 255
    data = struct.pack("<4I", picture.shape[0], block, len(levels), srgb) + b"".join(struct.pack("<I", len(l)) + l for l in levels)
    (OUT / f"{name}.tex").write_bytes(data)
    print(name, picture.shape, f"{block}x{block}", len(data) >> 10, "KB")


def land():
    axis = (np.arange(SIDE) + .5) / SIDE * WORLD - WORLD / 2
    z, x = np.meshgrid(axis, axis, indexing="ij")
    wide = layers(SIDE, 3, 6, 20)
    # Sea in the south (+z), a bay, a flat place for the city, mountains behind.
    inland = -(z - 1500) / 1000 + wide * 3.2 + 1.2 * np.exp(-((x - 3600) ** 2 + (z - 2400) ** 2) / 1.6e6) - 1.5 * np.exp(-((x + 900) ** 2 + (z - 1500) ** 2) / 1.2e6)
    h = 60 * np.tanh(inland * .9) + 40 * inland.clip(0, 4) * (layers(SIDE, 12, 6, 40) + .5)
    high = smooth(1.2, 5.5, inland)
    h += high * (ridges(SIDE, 6, 8, 60) * 980 + 90)
    h = h.astype(np.float32)
    h.tofile(OUT / "land.raw")
    subprocess.run(["cc", "-O3", "-march=native", "-ffast-math", HERE / "erode.c", "-o", OUT / "erode", "-lm"], check=True)
    subprocess.run([OUT / "erode", OUT / "land.raw", str(SIDE), "2500000", str(WORLD / SIDE)], check=True)
    h = ndimage.gaussian_filter(np.fromfile(OUT / "land.raw", np.float32).reshape(SIDE, SIDE), .6)
    city = np.exp(-(((x - 700) / 900) ** 2 + ((z - 2500) / 620) ** 2) ** 2)
    h = h * (1 - city) + 21 * city
    h.astype("<f4").tofile(OUT / "land.raw")

    fine = ndimage.zoom(h, 2, order=3, grid_mode=True, mode="nearest")
    steep = np.hypot(*np.gradient(fine, WORLD / SIDE / 2))
    fine += ndimage.zoom(layers(SIDE, 128, 4, 90), 2, order=1) * (4 + 26 * steep.clip(0, 1)) * (fine > 3) * (1 - ndimage.zoom(city, 2, order=1))
    cell = WORLD / SIDE / 2
    gz, gx = np.gradient(fine, cell)
    n = np.stack([-gx, np.ones_like(gx), -gz], -1)
    n /= np.linalg.norm(n, axis=-1, keepdims=True)
    # Open to the sky: how much higher the surroundings are, near and far.
    open_ = np.ones_like(fine)
    for r in (4, 12, 40, 110):
        open_ -= ((ndimage.gaussian_filter(fine, r) - fine) / (r * cell) * .8).clip(-.05, .25)
    # Shadow of the land on itself, soft at its edge: how far under the line of the sun the ground is.
    step = 1.5
    d = SUN[[2, 0]] / np.hypot(SUN[0], SUN[2]) * step
    rise = SUN[1] / np.hypot(SUN[0], SUN[2]) * step * cell
    lit, i = np.ones_like(fine), 1
    while i < 900:
        dz, dx = (d * i).round().astype(int)
        far = np.full_like(fine, -1e4)
        s = fine[max(dz, 0):fine.shape[0] + min(dz, 0), max(dx, 0):fine.shape[1] + min(dx, 0)]
        far[max(-dz, 0):max(-dz, 0) + s.shape[0], max(-dx, 0):max(-dx, 0) + s.shape[1]] = s
        lit = np.minimum(lit, 1 - ((far - fine - rise * i) / (i * step * cell * .012 + 1)).clip(0, 1))
        i += max(1, i // 24)
    lit = ndimage.gaussian_filter(lit, .7)
    astc("facing", np.dstack([n[..., 0] * .5 + .5, n[..., 2] * .5 + .5, open_.clip(.15, 1), lit]) * 255, 6)
    # The same land with its materials and its light in one picture, for all that isn't near. A quarter of the light, or the snow is too bright for it.
    def grain(name):
        return (np.asarray(Image.open(MATERIALS / name / f"{name}_1K-JPG_Color.jpg").convert("RGB")).astype(np.float32) / 255) ** 2.2
    wide = ndimage.zoom(layers(SIDE, 26, 6, 700), 2, order=1)[..., None]
    grass = grain("Grass004").mean((0, 1)) * np.array([.85, .62, .50]) * (1 + wide * 1.1) + np.array([.05, .03, .0]) * wide.clip(0)
    rock, sand = grain("Rock030").mean((0, 1)) * np.array([1.8, 1.45, 1.1]) * (1 + wide * .7), grain("Ground054").mean((0, 1)) * (1 + wide * .3)
    w = wide[..., 0]
    beach = 1 - smooth(3, 16, fine + w * 14)
    steep = smooth(.10, .26, 1 - n[..., 1] + w * .12)
    white = smooth(640, 860, fine + w * 420) * smooth(.62, .80, n[..., 1])
    c = grass
    for much, other in ((beach, sand), (steep, rock), (white, np.array([.78, .84, .92]))):
        c = c * (1 - much[..., None]) + other * much[..., None]
    c = c * (LIGHT * .3183 * ((n @ SUN).clip(0, 1) * lit)[..., None] + np.array([.30, .36, .48]) * (open_.clip(.15, 1) * (.6 + .4 * n[..., 1]))[..., None])
    astc("baked", (c / 4).clip(0, 1) ** (1 / 2.2) * 255, 6, True)
    shade = (n @ SUN).clip(0, 1) * lit * .8 + open_ * .2
    Image.fromarray((shade[::4, ::4] * 255 * np.where(fine[::4, ::4] < 0, .3, 1)).clip(0, 255).astype(np.uint8)).save(OUT / "land.png")
    return h


def materials():
    def read(name, what):
        return np.asarray(Image.open(MATERIALS / name / f"{name}_1K-JPG_{what}.jpg").convert("RGB")).astype(np.float32)
    a, b = read("Grass004", "Color"), read("Ground037", "Color")
    m = smooth(.42, .58, noise(1024, 4, 5))[..., None] * .55
    astc("grass", (a * (1 - m) + b * m) * np.array([.92, .80, .72]), 6, True)
    astc("grass_n", (read("Grass004", "NormalGL") * (1 - m) + read("Ground037", "NormalGL") * m), 6)
    astc("rock", (read("Rock030", "Color") * np.array([1.30, 1.18, 1.05])), 6, True)
    astc("rock_n", read("Rock030", "NormalGL"), 6)
    astc("sand", read("Ground054", "Color") * 1.05, 6, True)
    astc("snow", read("Snow010A", "Color") * .97, 8, True)


def ship():
    """A smooth body to measure with: a long drop, a ring around its waist on four fins, and two pods. About 36,000 triangles."""
    places, normals, alongs, wheres, faces = [], [], [], [], []

    def sheet(f, nu, nv, box, swap=False):
        """A surface by two numbers from 0 to 1, with its part of the map."""
        u, v = np.meshgrid(np.linspace(0, 1, nu + 1), np.linspace(0, 1, nv + 1), indexing="ij")
        e = 1e-4
        p, du, dv = f(u, v), (f(u + e, v) - f(u - e, v)), (f(u, v + e) - f(u, v - e))
        n = np.cross(du, dv)
        n /= np.linalg.norm(n, axis=-1, keepdims=True).clip(1e-12)
        if swap:
            n = -n
        t = du / np.linalg.norm(du, axis=-1, keepdims=True).clip(1e-12)
        base = sum(len(q) for q in places)
        places.append(p.reshape(-1, 3)), normals.append(n.reshape(-1, 3))
        side = np.sign((np.cross(n, t) * dv).sum(-1))
        alongs.append(np.dstack([t, np.where(side == 0, 1, side)]).reshape(-1, 4))
        wheres.append(np.stack([box[0] + u * (box[2] - box[0]), box[1] + v * (box[3] - box[1])], -1).reshape(-1, 2))
        i, j = np.meshgrid(np.arange(nu), np.arange(nv), indexing="ij")
        a = base + i * (nv + 1) + j
        q = np.stack([a, a + nv + 1, a + 1, a + 1, a + nv + 1, a + nv + 2], -1)
        faces.append((q[..., [0, 2, 1, 3, 5, 4]] if swap else q).reshape(-1, 3))

    def round_(z0, z1, r, flat=1.0, cx=0.0, cy=0.0):
        def f(u, v):
            a = -v * 2 * np.pi
            k = r(u.clip(1e-3, 1 - 1e-3))
            return np.stack([cx + np.cos(a) * k, cy + np.sin(a) * k * flat, z0 + (z1 - z0) * u], -1)
        return f

    hull = lambda u: 3.1 * np.sin(np.pi * u ** .62) ** .8 * (1 - .25 * u) + .05
    sheet(round_(-19, 13, hull, .62), 100, 72, (.01, .01, .99, .49))

    def ring(u, v):
        a, b = u * 2 * np.pi, v * 2 * np.pi
        c, s = np.cos(b), np.sin(b)
        r = 8.2 + .42 * s * (1.25 - c * .6)
        return np.stack([np.cos(a) * r, np.sin(a) * r * .55, 5 + 1.9 * c], -1)
    sheet(ring, 160, 40, (.01, .51, .99, .74))
    for k in range(4):
        a = np.pi / 4 + k * np.pi / 2
        root, tip = np.array([np.cos(a) * 2, np.sin(a) * 1.3, 3.5]), np.array([np.cos(a) * 8.0, np.sin(a) * 8.0 * .55, 5.2])
        up = np.cross(tip - root, [0, 0, 1.0])
        up /= np.linalg.norm(up)

        def fin(u, v, root=root, tip=tip, up=up):
            b, w = v * 2 * np.pi, (2.3 - 1.2 * u)[..., None]
            return root + (tip - root) * u[..., None] + np.array([0, 0, 1.0]) * np.cos(b)[..., None] * w + up * (np.sin(b) * (1.2 - np.cos(b) * .5) * .16)[..., None]
        sheet(fin, 20, 24, (.01 + k * .12, .76, .12 + k * .12, .99), True)
    pod = lambda u: 1.05 * np.sin(np.pi * (.12 + .74 * u)) ** .6
    for k, x in enumerate((-1.9, 1.9)):
        sheet(round_(4, 14.5, pod, 1, x, -.2), 60, 40, (.51 + k * .245, .76, .745 + k * .245, .99))
    p, n, t, w, f = (np.concatenate(q) for q in (places, normals, alongs, wheres, faces))
    # Outward, whatever the order of the sheet was.
    v = p[f]
    flat = np.cross(v[:, 1] - v[:, 0], v[:, 2] - v[:, 0])
    turned = (flat * n[f].sum(1)).sum(-1) < 0
    f[turned] = f[turned][:, [0, 2, 1]]
    ten = lambda q, last: sum((np.round(q[:, i].clip(-1, 1) * 511).astype(np.int64) & 1023) << 10 * i for i in range(3)) | (last.astype(np.int64) & 3) << 30
    out = np.zeros(len(p), np.dtype([("p", "<f4", 3), ("n", "<u4"), ("t", "<u4"), ("w", "<u2", 2)]))
    out["p"], out["n"], out["t"], out["w"] = p, ten(n, np.zeros(len(n))), ten(t, t[:, 3]), (w * 65535).round()
    (OUT / "ship.mesh").write_bytes(struct.pack("<2I", len(out), f.size) + out.tobytes() + f.astype("<u4").tobytes())
    print("ship", len(out), "corners", len(f), "triangles")

    side = 2048
    y, x = np.mgrid[0:side, 0:side].astype(np.float32)
    height, tone = np.zeros((side, side), np.float32), np.zeros((side, side), np.float32)
    for size, deep in ((256, 1.0), (96, .5)):
        row = np.floor(y / size)
        shift = np.random.default_rng(size).random(64)[row.astype(int) % 64] * size
        w = size * 1.7
        col = np.floor((x + shift) / w)
        edge = np.minimum(np.minimum(y % size, size - y % size), np.minimum((x + shift) % w, w - (x + shift) % w))
        height -= (1 - smooth(1, 4, edge)) * deep
        tone += (np.sin(row * 91.7 + col * 37.3) * 43758.5 % 1 - .5) * deep
    dirt = layers(side, 8, 7, 300, .65)
    gy, gx = np.gradient(ndimage.gaussian_filter(height, .8))
    astc("ship_n", np.dstack([(-gx * .9 * .5 + .5).clip(0, 1), (-gy * .9 * .5 + .5).clip(0, 1), np.ones_like(gx)]) * 255, 5)
    base = np.array([196, 199, 205]) * (1 + .10 * tone + .16 * dirt)[..., None] * (1 + height * .35)[..., None]
    band = (np.abs(x / side - .62) < .02) & (y < side * .5) | (np.abs(y / side - .53) < .012)
    base = np.where(band[..., None], np.array([172, 62, 26]) * (1 + .2 * dirt)[..., None], base)
    glass = (np.abs(x / side - .24) < .055) & (np.abs(y / side - .375) < .035)
    base = np.where(glass[..., None], np.array([12, 15, 20]), base)
    astc("ship_c", base, 6, True)
    rough = np.where(glass, .06, (.34 + .10 * tone + .35 * dirt - height * .3).clip(.12, .9))
    metal = np.where(glass | band, 0, .85)
    astc("ship_s", np.dstack([(1 + height * .5).clip(0, 1), rough, metal]) * 255, 6)
    glow = np.zeros((side, side, 3), np.float32)
    ends = (y > side * .76) & (x > side * .505) & (((x / side - .505) % .245) > .218)
    glow[ends] = np.array([90, 170, 255])
    window = (y > side * .305) & (y < side * .312) & (x % 22 < 11) & (x > side * .35) & (x < side * .58)
    glow[window] = np.array([255, 190, 110])
    astc("ship_g", glow, 8, True)


def light():
    noise_ = layers(512, 4, 7, 500, .55)
    noise_ = (noise_ - noise_.min()) / np.ptp(noise_)
    noise_.__imul__(255)
    (OUT / "noise.raw").write_bytes(noise_.astype(np.uint8).tobytes())
    y, x = np.mgrid[0:512, 0:512] / 512 * 2 * np.pi
    h = np.zeros((512, 512))
    for _ in range(90):
        k = rng.normal(0, 1, 2) * rng.uniform(4, 26)
        k = k.round()
        l = np.hypot(*k)
        if l > 0:
            h += np.sin(x * k[0] + y * k[1] + rng.uniform(0, 7)) / l ** 1.15 * (1.3 if k[0] > 0 else .7)
    gy, gx = np.gradient(h)
    m = max(np.abs(gx).max(), np.abs(gy).max())
    (OUT / "waves.raw").write_bytes(((np.dstack([gx, gy]) / m * .5 + .5) * 255).round().astype(np.uint8).tobytes())

    def air(v, far, eye=150.0):
        k = v[..., 1] * THIN
        k = np.where(np.abs(k) < 1e-9, 1e-9, k)
        much = np.exp(-eye * THIN) * (1 - np.exp(-k * far)) / k
        mu = v @ SUN
        left = np.exp(-(RAY + MIE) * much[..., None])
        d = 1 + .74 ** 2 - 2 * .74 * mu
        in_ = (RAY * (.0597 * (1 + mu ** 2))[..., None] + MIE * (.0796 * (1 - .74 ** 2) / d ** 1.5)[..., None]) / (RAY + MIE) * 5
        return LIGHT * in_ * (1 - left), left

    def sky(v):
        up = v[..., 1]
        c = air(v, np.minimum(60000, 9000 / up.clip(.02)))[0] + np.array([.03, .07, .17]) * (.3 + up.clip(0))[..., None]
        ground = np.array([.10, .11, .12]) * (.7 + .3 * (v @ SUN))[..., None]
        return np.where((up > 0)[..., None], c, ground + c * np.exp(up * 9)[..., None].clip(0, 1) * .5)

    def side(face, n):
        a = (np.arange(n) + .5) / n * 2 - 1
        t, s = np.meshgrid(a, a, indexing="ij")
        o = np.ones_like(s)
        v = [(o, -t, -s), (-o, -t, s), (s, o, t), (s, -o, -t), (s, -t, o), (-s, -t, -o)][face]
        v = np.stack(v, -1)
        return v / np.linalg.norm(v, axis=-1, keepdims=True), (1 + s * s + t * t) ** -1.5

    # The sky from a small cube: six levels, each rougher.
    parts = [side(f, 24) for f in range(6)]
    dirs, area = np.concatenate([p[0].reshape(-1, 3) for p in parts]), np.concatenate([p[1].ravel() for p in parts])
    all_ = sky(dirs)
    data = b""
    for level in range(6):
        n = 64 >> level
        for f in range(6):
            v = side(f, n)[0]
            if level == 0:
                c = sky(v)
            else:
                sharp = 2 / (level / 5) ** 4 if level < 5 else 1.0
                w = (v.reshape(-1, 3) @ dirs.T).clip(0) ** sharp * area
                c = (w @ all_ / w.sum(1, keepdims=True)).reshape(n, n, 3)
            data += np.dstack([c, np.ones((n, n))]).astype("<f2").tobytes()
    (OUT / "around.raw").write_bytes(data)
    # What the air does, by the angle to the sun and the way.
    mu, far = np.meshgrid(np.linspace(-1, 1, 128), np.linspace(0, 1, 64) ** 2 * 24000 + .01)
    flat = np.stack([mu, np.zeros_like(mu), np.sqrt(1 - mu ** 2)], -1)
    frame = np.array([SUN[0], 0, SUN[2]]) / np.hypot(SUN[0], SUN[2])
    v = flat[..., :1] * frame + flat[..., 2:] * np.array([-frame[2], 0, frame[0]])
    c, left = air(v, far)
    (OUT / "table.raw").write_bytes(np.dstack([c, left.mean(-1)]).astype("<f2").tobytes())


OUT.mkdir(parents=True, exist_ok=True)
for part in (light, ship, materials, land):
    if not sys.argv[4:] or part.__name__ in sys.argv[4:]:
        part()
(OUT / "sun.txt").write_text(" ".join(map(str, SUN)))
