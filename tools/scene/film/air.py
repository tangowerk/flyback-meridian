#!/usr/bin/env python3
"""The light of the sky for the film: tools/scene/film/air.py LIGHT.json DIR     writes around.raw (a small cube, rougher with each level) and table.raw (what the air does)

The sun's direction is that of the land's light.json, so ship and ground are lit from the same side.
"""
import json
import pathlib
import sys

import numpy as np

OUT = pathlib.Path(sys.argv[2])
SUN = np.array(json.loads(pathlib.Path(sys.argv[1]).read_text())["to_sun"], float)
SUN /= np.linalg.norm(SUN)
LIGHT, RAY, MIE, THIN = np.array([8.5, 5.4, 2.9]), np.array([.9e-5, 2.0e-5, 4.6e-5]), 1.0e-5, 1 / 1400


def light():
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
light()
