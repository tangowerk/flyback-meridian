#!/usr/bin/env python3
"""The lights of the world's night, for planet.frag: tools/scene/film/towns.py NOISE.raw OUT.raw [PICTURE.png]

The land is that of planet.frag, from the same noise. Rivers run down to its coasts and join; people live where rivers, coasts and good land meet; roads take the cheapest way between towns and
join as well; then each light is put down by itself: close together in the middle of a city, single farms far out. Two bytes for each place, roots of the light: warm, and white.
WINDOW and SIDE as in planet.frag.
"""
import sys

import numpy as np
from scipy import ndimage, sparse
from scipy.sparse import csgraph

SIDE, ROUGH = 2048, 512
WINDOW = (0.04, -0.38, 0.24, 0.30)  # first corner and size, in planet.frag's `p`
random = np.random.default_rng(3)


def noise_of(raw):
    def read(x, y):
        x, y = x * 512 - 0.5, y * 512 - 0.5
        return ndimage.map_coordinates(raw, [y % 512, x % 512], order=1, mode="grid-wrap")
    return read


def main():
    raw = np.fromfile(sys.argv[1], np.uint8).reshape(512, 512) / 255.0
    noise = noise_of(raw)
    hills = lambda x, y: noise(x, y) * 0.6 + noise(x * 3.7 + 0.31, y * 3.7 + 0.31) * 0.28 + noise(x * 13.3 + 0.73, y * 13.3 + 0.73) * 0.12

    def grid(n):
        at = (np.arange(n) + 0.5) / n
        x, y = np.meshgrid(WINDOW[0] + at * WINDOW[2], WINDOW[1] + at * WINDOW[3])
        return x, y

    def rough(size, seed):
        """Noise of several sizes that never repeats, 0 to 1."""
        out, r = np.zeros((ROUGH, ROUGH)), np.random.default_rng(seed)
        for i in range(5):
            out += ndimage.gaussian_filter(r.standard_normal((ROUGH, ROUGH)), size / 2**i, mode="reflect") * size / 2**i * 0.6**i
        return ndimage.uniform_filter(out, 1).argsort(axis=None).argsort().reshape(ROUGH, ROUGH) / ROUGH**2

    x, y = grid(ROUGH)
    land = hills(x * 1.3 + 0.17, y * 1.3 + 0.17) > 0.523
    inland = ndimage.distance_transform_edt(land)

    # The way of the water: cheapest ways to the sea over uneven ground are a tree.
    ground = 0.15 + rough(14, 1) ** 2 * 4 + random.random((ROUGH, ROUGH)) * 0.5
    where = np.arange(ROUGH * ROUGH).reshape(ROUGH, ROUGH)

    def ways(cost):
        rows, columns, values = [], [], []
        for dy, dx in ((0, 1), (1, 0), (1, 1), (1, -1)):
            a = where[: ROUGH - dy, max(0, -dx): ROUGH - max(0, dx)].ravel()
            b = where[dy:, max(0, dx): ROUGH + min(0, dx)].ravel()
            rows.append(a), columns.append(b), values.append((cost.ravel()[a] + cost.ravel()[b]) * 0.5 * np.hypot(dx, dy))
        return sparse.csr_matrix((np.concatenate(values), (np.concatenate(rows), np.concatenate(columns))), shape=(ROUGH**2,) * 2)

    shore = where[land & (inland < 1.5)]
    far, before, _ = csgraph.dijkstra(ways(np.where(land, ground, 1e4)), directed=False, indices=shore, return_predecessors=True, min_only=True)
    water = np.where(land.ravel(), 1.0, 0.0)
    for i in np.argsort(-far, kind="stable"):
        if before[i] >= 0 and land.flat[i]:
            water[before[i]] += water[i]
    water = water.reshape(ROUGH, ROUGH)
    river = ndimage.gaussian_filter(np.clip(np.log2(np.maximum(water, 1)) - 5, 0, 6) / 6, 1.2)
    mouth = ndimage.gaussian_filter(np.where(inland < 3, np.clip(water - 60, 0, 1500), 0), 1.5)

    # Where people live. Some land is empty: high, dry or cold.
    good = np.clip(rough(60, 2) * 1.7 - 0.45, 0.02, 1)
    worth = land * good * (0.10 + 1.2 * river + 0.9 * np.exp(-inland / 3) + 2.5 * mouth / mouth.max() + 0.25 * rough(8, 5) ** 3)
    towns, free = [], np.ones((ROUGH, ROUGH))
    yy, xx = np.mgrid[:ROUGH, :ROUGH]
    # Many small ones for each large one.
    for rank in range(1, 1900):
        size = 13 / rank**0.50
        chance = worth**(2.2 if rank < 60 else 1.5) * free
        i = random.choice(ROUGH**2, p=chance.ravel() / chance.sum())
        ty, tx = divmod(int(i), ROUGH)
        towns.append((tx + random.random(), ty + random.random(), size * random.uniform(0.75, 1.3)))
        apart = 1.9 * size + 1.5
        y0, y1, x0, x1 = max(0, int(ty - 4 * apart)), int(ty + 4 * apart) + 1, max(0, int(tx - 4 * apart)), int(tx + 4 * apart) + 1
        free[y0:y1, x0:x1] *= 1 - np.exp(-((yy[y0:y1, x0:x1] - ty) ** 2 + (xx[y0:y1, x0:x1] - tx) ** 2) / (2 * apart**2))

    # Roads between the larger ones: where there is one already, the next one uses it.
    cost, used, lines = np.where(land, 0.35 + rough(9, 7) ** 2 * 3.5 + 0.5 * random.random((ROUGH, ROUGH)), 60.0), np.zeros((ROUGH, ROUGH)), []
    cell = lambda t: int(t[1]) * ROUGH + int(t[0])
    for n, town in enumerate(towns[:230]):
        larger = sorted(towns[:n], key=lambda t: np.hypot(t[0] - town[0], t[1] - town[1]) / t[2] ** 0.3)[: 3 if n < 40 else 1]
        if not larger:
            continue
        _, back = csgraph.dijkstra(ways(cost), directed=False, indices=cell(town), return_predecessors=True, limit=400)
        for other in larger:
            way, i = [], cell(other)
            while i >= 0 and len(way) < 600:
                way.append(i)
                i = back[i]
            if len(way) < 3 or not land.flat[way].mean() > 0.9:
                continue
            fresh = [i for i in way if used.flat[i] == 0]
            used.flat[way] += min(town[2], other[2])
            cost.flat[way] = np.minimum(cost.flat[way], 0.22)
            if fresh:
                points = np.array([(i % ROUGH + 0.5, i // ROUGH + 0.5) for i in way], float)
                smooth = ndimage.gaussian_filter1d(points, 1.6, axis=0, mode="nearest")
                keep = np.isin(way, fresh)
                lines.append((smooth, keep, min(town[2], other[2]), max(town[2], other[2])))

    # Each light: place in the rough grid, strength, how white.
    lights = []
    put = lambda x, y, much, white: lights.append(np.stack(np.broadcast_arrays(x, y, much, white), 1).astype(float))
    uneven = ndimage.zoom(rough(5, 11), SIDE // ROUGH, order=1)
    for n, (tx, ty, size) in enumerate(towns):
        count = int(34 * size**1.9 + 3)
        # Arms along valleys and roads: no city is round.
        arms, turn = random.uniform(0, 1, 5), random.uniform(0, 2 * np.pi, 5)
        a = random.uniform(0, 2 * np.pi, count * 3)
        r = random.exponential(size * 0.62, count * 3) * (0.45 + 0.9 * sum(k * np.maximum(np.cos((a - t) * (1 + i % 3) / 1), 0) ** (2 + 3 * i) for i, (k, t) in enumerate(zip(arms, turn))))
        px, py = tx + np.cos(a) * r, ty + np.sin(a) * r
        ok = (px > 0) & (py > 0) & (px < ROUGH - 1) & (py < ROUGH - 1)
        px, py, r = px[ok], py[ok], r[ok]
        scale = SIDE // ROUGH
        ok = random.random(len(px)) < 0.12 + 1.1 * uneven[(py * scale).astype(int), (px * scale).astype(int)] ** 1.6
        px, py, r = px[ok][:count], py[ok][:count], r[ok][:count]
        tone = random.choice([0.05, 0.3, 0.6, 0.95])
        much = random.lognormal(-1.0, 0.75, len(px)) * np.exp(-r / (size * 1.5 + 0.4)) * (0.55 + 0.20 * min(size, 3))
        put(px, py, much, np.clip(tone * np.exp(-r / (size * 0.7 + 0.2)) + random.normal(0, 0.18, len(px)), 0, 1))
    for smooth, keep, small, large in lines:
        step = np.hypot(*np.diff(smooth, axis=0).T)
        length = np.concatenate([[0], np.cumsum(step)])
        at = np.sort(random.uniform(0, length[-1], int(length[-1] * (1.1 + 0.5 * min(small, 3)))))
        px, py = np.interp(at, length, smooth[:, 0]), np.interp(at, length, smooth[:, 1])
        ok = keep[np.clip(np.searchsorted(length, at) - 1, 0, len(keep) - 1)]
        near = np.exp(-np.minimum(at, length[-1] - at) / (3 + 2.5 * large))
        much = random.lognormal(-1.9, 0.6, len(at)) * (0.45 + 1.1 * near) * (0.6 + 0.25 * min(small, 2.5))
        put(px[ok], py[ok], much[ok], np.full(ok.sum(), 0.12))
    # Villages and farms: more of them where there are towns.
    around = np.zeros((ROUGH, ROUGH))
    for tx, ty, size in towns:
        around[int(ty), int(tx)] += size**1.3
    wide = ndimage.gaussian_filter(around, 7) * 60 + ndimage.gaussian_filter(around, 2.5) * 14
    chance = land * good * (0.05 + np.minimum(wide, 6)) * (0.25 + river + rough(4, 13) ** 2)
    i = random.choice(ROUGH**2, 9000, p=chance.ravel() / chance.sum())
    put(i % ROUGH + random.random(len(i)), i // ROUGH + random.random(len(i)), random.lognormal(-2.5, 0.7, len(i)), np.clip(random.normal(0.2, 0.25, len(i)), 0, 1))

    lights = np.concatenate(lights)
    fx, fy = lights[:, 0] * SIDE / ROUGH - 0.5, lights[:, 1] * SIDE / ROUGH - 0.5
    x, y = grid(SIDE)
    dry = hills(x * 1.3 + 0.17, y * 1.3 + 0.17) > 0.519
    out = np.zeros((2, SIDE, SIDE))
    ix, iy = np.floor(fx).astype(int), np.floor(fy).astype(int)
    for dx in (0, 1):
        for dy in (0, 1):
            share = np.abs(1 - dx - (fx - ix)) * np.abs(1 - dy - (fy - iy)) * lights[:, 2]
            ok = (ix + dx >= 0) & (iy + dy >= 0) & (ix + dx < SIDE) & (iy + dy < SIDE)
            for c, part in enumerate((1 - lights[:, 3], lights[:, 3])):
                np.add.at(out[c], (iy[ok] + dy, ix[ok] + dx), (share * part)[ok])
    for c in range(2):
        point = ndimage.gaussian_filter(out[c], 0.62) * 2.2 * dry
        # The air over a city shines a little.
        out[c] = point + ndimage.gaussian_filter(out[c], 5) * 0.30 + ndimage.gaussian_filter(out[c], 16) * 0.10
    # Nothing at the edge: outside of it there are no towns.
    at = np.minimum(np.arange(SIDE), np.arange(SIDE)[::-1]) / 90
    edge = np.clip(np.minimum(at[None], at[:, None]), 0, 1)
    out = np.sqrt(np.clip(1 - np.exp(-out * 0.95), 0, 1) * edge)
    data = np.round(out * 255).astype(np.uint8).transpose(1, 2, 0)
    data.tofile(sys.argv[2])
    if len(sys.argv) > 3:
        from PIL import Image
        light = (out[0]**2)[..., None] * np.array([1.0, 0.50, 0.17]) + (out[1]**2)[..., None] * np.array([0.92, 0.88, 0.80])
        sea = np.where(dry, 0.02, 0.0)[..., None] * np.array([0.6, 0.8, 1.0])
        Image.fromarray((np.clip(light + sea, 0, 1) ** (1 / 2.2) * 255).astype(np.uint8)).save(sys.argv[3])


if __name__ == "__main__":
    main()
