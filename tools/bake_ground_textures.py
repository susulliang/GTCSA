#!/usr/bin/env python3
"""Deterministic procedural ground texture bake (v0.3.1 Wave 0, W0-C).

Generates license-clean ground material sets under
`assets/textures/ground/<set_name>/` for the `WS-P0D` ground shading stack.
Every pixel is synthesised from fixed seeds using only PIL + the Python
standard library (numpy is not required), so reruns are byte-identical.

Per set (layout matches the engine's existing PBR pack loader plus the
additive maps for the new ground shader stack):

    albedo.jpg   512x512 RGB  sRGB tileable albedo
    normal.jpg   512x512 RGB  tangent-space normal, OpenGL +Y up (green up)
    rough.jpg    512x512 RGB  greyscale-packed roughness (R=G=B)
    macro.png    256x256 RGBA low-frequency macro variation (tileable)
                              R = value drift, G = hue drift,
                              B = wear/dirt accumulation, A = 255
    seams.png    512x512 RGBA joint/seam mask (tileable)
                              R = joint line mask, G = per-brick hash,
                              B = height/bevel, A = 255
    height.png   512x512 L    8-bit height for POM (tileable)

The script rewrites `tools/fixtures/ground_textures.json` (manifest with
sha256 per file) and `tools/fixtures/v031_visual_contract.json` (frozen
downstream contract for W1/W2 agents) on every run.

Usage:
    py -3 tools/bake_ground_textures.py
"""

from __future__ import annotations

import hashlib
import json
import math
import random
import sys
import time
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
OUT_ROOT = ROOT / "assets" / "textures" / "ground"
MANIFEST_PATH = ROOT / "tools" / "fixtures" / "ground_textures.json"
CONTRACT_PATH = ROOT / "tools" / "fixtures" / "v031_visual_contract.json"

SCHEMA_VERSION = 1
GENERATOR = "tools/bake_ground_textures.py"
SEED = 20270102
N = 512
N2 = N * N
MACRO_N = 256
INV255 = 1.0 / 255.0


# ---------------------------------------------------------------------------
# Deterministic helpers
# ---------------------------------------------------------------------------


def ihash(x: int, y: int, s: int = 0) -> int:
    """Integer avalanche hash -> unsigned 32-bit."""
    h = (x * 374761393 + y * 668265263 + s * 1442695041) & 0xFFFFFFFF
    h = ((h ^ (h >> 13)) * 1274126177) & 0xFFFFFFFF
    return (h ^ (h >> 16)) & 0xFFFFFFFF


def ihash01(x: int, y: int, s: int = 0) -> float:
    return ihash(x, y, s) / 4294967296.0


def name_seed(name: str) -> int:
    digest = hashlib.sha256(name.encode("utf-8")).digest()
    return SEED ^ int.from_bytes(digest[:4], "little")


def smoothstep(e0: float, e1: float, x: float) -> float:
    if e1 <= e0:
        return 1.0 if x >= e1 else 0.0
    t = (x - e0) / (e1 - e0)
    if t <= 0.0:
        return 0.0
    if t >= 1.0:
        return 1.0
    return t * t * (3.0 - 2.0 * t)


def clamp8(v: float) -> int:
    if v <= 0.0:
        return 0
    if v >= 255.0:
        return 255
    return int(v + 0.5)


def noise_field(size: int, cells: int, seed: int) -> bytes:
    """Seamless smooth value noise, size x size, values 0..255.

    A cells x cells random grid is tiled 3x3, upscaled with bicubic and the
    centre tile cropped, which keeps opposite edges periodic.
    """
    rng = random.Random(seed)
    grid = bytes(rng.randrange(256) for _ in range(cells * cells))
    im = Image.frombytes("L", (cells, cells), grid)
    tile = Image.new("L", (cells * 3, cells * 3))
    for j in range(3):
        for i in range(3):
            tile.paste(im, (i * cells, j * cells))
    up = tile.resize((size * 3, size * 3), Image.Resampling.BICUBIC)
    crop = up.crop((size, size, size * 2, size * 2))
    return crop.tobytes()


def normal_from_height(height: list[float], strength: float) -> Image.Image:
    """Sobel-free central difference height -> tangent-space normal map.

    Encodes OpenGL +Y up (green up), matching `tools/make_cq_proc_textures.py`
    and the committed texture packs.
    """
    n = N
    prev = [(x - 1) % n for x in range(n)]
    nxt = [(x + 1) % n for x in range(n)]
    out = bytearray(n * n * 3)
    k = 0
    for y in range(n):
        row = y * n
        ym = ((y - 1) % n) * n
        yp = ((y + 1) % n) * n
        for x in range(n):
            dx = (height[row + nxt[x]] - height[row + prev[x]]) * strength
            dy = (height[yp + x] - height[ym + x]) * strength
            inv = 1.0 / math.sqrt(dx * dx + dy * dy + 1.0)
            nx = -dx * inv * 0.5 + 0.5
            ny = dy * inv * 0.5 + 0.5
            nz = inv * 0.5 + 0.5
            out[k] = clamp8(nx * 255.0)
            out[k + 1] = clamp8(ny * 255.0)
            out[k + 2] = clamp8(nz * 255.0)
            k += 3
    return Image.frombytes("RGB", (n, n), bytes(out))


def macro_image(seed: int) -> Image.Image:
    """256x256 RGBA tileable macro variation: smooth low-frequency drift."""
    m = MACRO_N
    a = noise_field(m, 3, seed + 101)   # broad value drift
    b = noise_field(m, 4, seed + 102)   # hue drift
    c = noise_field(m, 5, seed + 103)   # wear / dirt accumulation
    d = noise_field(m, 2, seed + 104)   # very broad bias
    rgba = bytearray(m * m * 4)
    k = 0
    for i in range(m * m):
        av = a[i] - 128.0
        bv = b[i] - 128.0
        cv = c[i] - 128.0
        dv = d[i] - 128.0
        r = 128.0 + 0.85 * av + 0.35 * dv
        g = 128.0 + 0.95 * bv
        bl = 112.0 + 0.70 * cv + 0.30 * av + 0.20 * dv
        rgba[k] = clamp8(r)
        rgba[k + 1] = clamp8(g)
        rgba[k + 2] = clamp8(bl)
        rgba[k + 3] = 255
        k += 4
    return Image.frombytes("RGBA", (m, m), bytes(rgba))


def pack_seams(jmask: bytearray, hmap: bytearray, height_bytes: bytes) -> Image.Image:
    rgba = bytearray(N2 * 4)
    rgba[0::4] = jmask
    rgba[1::4] = hmap
    rgba[2::4] = height_bytes
    rgba[3::4] = b"\xff" * N2
    return Image.frombytes("RGBA", (N, N), bytes(rgba))


def pack_rgb(ar: bytearray, ag: bytearray, ab: bytearray) -> bytes:
    rgb = bytearray(N2 * 3)
    rgb[0::3] = ar
    rgb[1::3] = ag
    rgb[2::3] = ab
    return bytes(rgb)


def float_to_bytes(vals: list[float]) -> bytes:
    return bytes(clamp8(v * 255.0) for v in vals)


# ---------------------------------------------------------------------------
# Tiling layouts (pixel rects, integer, may extend past the tile and wrap)
# ---------------------------------------------------------------------------


def running_bond_rects(cols: int, rows: int, stagger: bool = True) -> list:
    bw = N // cols
    bh = N // rows
    rects = []
    for row in range(rows):
        off = (bw // 2) if (stagger and row % 2 == 1) else 0
        y0 = row * bh
        y1 = y0 + bh
        for col in range(cols):
            x0 = col * bw + off
            rects.append((x0, y0, x0 + bw, y1))
    return rects


def herringbone_rects(periods: int) -> list:
    """2:1 herringbone; 4-unit period, `periods` repeats across the tile."""
    p = 4 * periods
    u = N // p
    rects = []
    for j in range(p):
        for i in range(p):
            r = (i - j) % 4
            if r == 0:
                rects.append((i * u, j * u, (i + 2) * u, (j + 1) * u))
            elif r == 3:
                rects.append((i * u, j * u, (i + 1) * u, (j + 2) * u))
    return rects


# ---------------------------------------------------------------------------
# Brick / paver / slab shader
# ---------------------------------------------------------------------------


def build_brick_set(cfg: dict) -> dict:
    seed = cfg["seed"]
    rects = cfg["rects"]
    nb = len(rects)

    bid = [-1] * N2
    edge = [0] * N2
    for idx, (x0, y0, x1, y1) in enumerate(rects):
        for yy in range(y0, y1):
            row = (yy % N) * N
            ey = yy - y0
            ey2 = y1 - 1 - yy
            if ey2 < ey:
                ey = ey2
            for xx in range(x0, x1):
                i = row + (xx % N)
                bid[i] = idx
                ex = xx - x0
                ex2 = x1 - 1 - xx
                if ex2 < ex:
                    ex = ex2
                edge[i] = ex if ex < ey else ey

    # Per-brick attributes.
    base_r, base_g, base_b = cfg["base_rgb"]
    vv = cfg["var_val"]
    vh = cfg["var_hue"]
    vw = cfg["var_warm"]
    stain = cfg.get("brick_stain", 0.0)
    br = [0.0] * nb
    bg = [0.0] * nb
    bb = [0.0] * nb
    broug = [0.0] * nb
    bhgt = [0.0] * nb
    bhash = [0] * nb
    rough_base = cfg["rough_base"]
    rough_var = cfg["rough_var"]
    for k in range(nb):
        h = ihash01(k, 7, seed)
        h2 = ihash01(k, 19, seed)
        h3 = ihash01(k, 31, seed)
        bhash[k] = clamp8(h * 255.0)
        val = 1.0 + vv * (h2 * 2.0 - 1.0)
        hue = vh * (h3 * 2.0 - 1.0)
        warm = vw * (ihash01(k, 43, seed) * 2.0 - 1.0)
        st = 1.0 - stain * (h3 * h3)
        br[k] = base_r * val * (1.0 + hue) * (1.0 + warm) * st
        bg[k] = base_g * val * (1.0 + warm * 0.35) * st
        bb[k] = base_b * val * (1.0 - hue) * (1.0 - warm * 0.55) * st
        broug[k] = rough_base + rough_var * (h3 * 2.0 - 1.0)
        bhgt[k] = cfg["brick_height_var"] * (h2 * 2.0 - 1.0)

    joint_px = cfg["joint_px"]
    bevel_px = cfg["bevel_px"]
    L = 128
    jl = [1.0 - smoothstep(0.0, joint_px, e) for e in range(L)]
    bl = [smoothstep(0.0, bevel_px, e) for e in range(L)]

    fine = noise_field(N, cfg["fine_cells"], seed + 11)
    mid = noise_field(N, cfg["mid_cells"], seed + 12)
    low = noise_field(N, cfg["low_cells"], seed + 13)

    speckle = cfg["speckle_amp"]
    grime = cfg["grime_amp"]
    low_amp = cfg["low_amp"]
    flecks = cfg.get("flecks", 0.0)
    joint_mix = cfg.get("joint_mix", 0.0)
    jr, jg, jb = cfg.get("joint_rgb", (0.0, 0.0, 0.0))
    joint_dark = cfg["joint_dark"]
    bevel_dark = cfg["bevel_dark"]
    base_h = cfg["base_height"]
    bevel_amp = cfg["bevel_amp"]
    joint_depth = cfg["joint_depth"]
    h_noise = cfg["height_noise"]
    h_mid = cfg["height_mid"]
    r_noise = cfg["rough_noise"]
    r_joint = cfg["joint_rough"]
    r_low = cfg["rough_low"]
    domes = cfg.get("domes", False)
    dome_radius = cfg.get("dome_radius", 0.0)
    dome_amp = cfg.get("dome_amp", 0.0)
    dome_wear = cfg.get("dome_wear", 0.0)

    ar = bytearray(N2)
    ag = bytearray(N2)
    ab = bytearray(N2)
    rough = [0.0] * N2
    height = [0.0] * N2
    jmask = bytearray(N2)
    hmap = bytearray(N2)

    # Dome grid for tactile paving: 12x12 across the 2x2 tactile tiles.
    if domes:
        spacing = N / 12.0
        dome_r = dome_radius * spacing
        dome_r2 = dome_r * dome_r
        inv_sp = 12.0 / N

    for i in range(N2):
        b = bid[i]
        e = edge[i]
        if e < L:
            jt = jl[e]
            bv = bl[e]
        else:
            jt = 0.0
            bv = 1.0
        fv = fine[i] * INV255
        mv = mid[i] * INV255
        lv = low[i] * INV255
        sp = fv - 0.5
        r = br[b] + sp * speckle + (mv - 0.5) * grime * base_r + (lv - 0.5) * low_amp * base_r
        g = bg[b] + sp * speckle + (mv - 0.5) * grime * base_g + (lv - 0.5) * low_amp * base_g
        bl_ = bb[b] + sp * speckle + (mv - 0.5) * grime * base_b + (lv - 0.5) * low_amp * base_b

        if flecks > 0.0:
            if fv > 0.82:
                t = (fv - 0.82) * 5.5556 * flecks
                r += (232.0 - r) * t
                g += (230.0 - g) * t
                bl_ += (224.0 - bl_) * t
            elif fv < 0.18:
                t = (0.18 - fv) * 5.5556 * flecks
                r += (36.0 - r) * t
                g += (36.0 - g) * t
                bl_ += (38.0 - bl_) * t

        hgt = base_h + bhgt[b] + bevel_amp * bv - joint_depth * jt + sp * h_noise + (mv - 0.5) * h_mid
        rg = broug[b] + sp * r_noise + jt * r_joint + (lv - 0.5) * r_low

        if domes:
            x = i % N
            y = i // N
            u = (x * inv_sp) % 1.0 - 0.5
            v = (y * inv_sp) % 1.0 - 0.5
            d2 = (u * u + v * v) * spacing * spacing
            if d2 < dome_r2:
                dh = math.sqrt(1.0 - d2 / dome_r2)
                hgt += dome_amp * dh
                # worn dome crowns: lighter, less saturated, slightly glossier
                t = dome_wear * dh * dh
                r += (238.0 - r) * t
                g += (214.0 - g) * t
                bl_ += (120.0 - bl_) * t
                rg -= 0.22 * t

        if jt > 0.0:
            if joint_mix > 0.0:
                t = jt * joint_mix
                r += (jr - r) * t
                g += (jg - g) * t
                bl_ += (jb - bl_) * t
            d = 1.0 - joint_dark * jt
            r *= d
            g *= d
            bl_ *= d
        if bv < 1.0:
            d = 1.0 - bevel_dark * (1.0 - bv)
            r *= d
            g *= d
            bl_ *= d

        ar[i] = clamp8(r)
        ag[i] = clamp8(g)
        ab[i] = clamp8(bl_)

        if hgt < 0.01:
            hgt = 0.01
        elif hgt > 0.99:
            hgt = 0.99
        height[i] = hgt
        if rg < 0.04:
            rg = 0.04
        elif rg > 0.99:
            rg = 0.99
        rough[i] = rg
        jmask[i] = clamp8(jt * 255.0)
        hmap[i] = bhash[b]

    height_bytes = float_to_bytes(height)
    return {
        "albedo_rgb": pack_rgb(ar, ag, ab),
        "normal": normal_from_height(height, cfg["normal_strength"]),
        "rough_bytes": float_to_bytes(rough),
        "macro": macro_image(seed),
        "seams": pack_seams(jmask, hmap, height_bytes),
        "height_bytes": height_bytes,
    }


# ---------------------------------------------------------------------------
# Stamped-stone sets (soil / gravel / terrazzo)
# ---------------------------------------------------------------------------


def stamp_stones(
    count: int,
    rng: random.Random,
    rmin: float,
    rmax: float,
    aspect_min: float,
    aspect_max: float,
    palette: list,
    height: list,
    rough: list,
    ar: bytearray,
    ag: bytearray,
    ab: bytearray,
    hmap: bytearray,
    h_base: float,
    h_gain: float,
    rough_base: float,
    rough_var: float,
    edge_soft: float,
    write_rough: bool = True,
) -> None:
    n = N
    for _ in range(count):
        cx = rng.uniform(0.0, n)
        cy = rng.uniform(0.0, n)
        rx = rng.uniform(rmin, rmax)
        ry = rx * rng.uniform(aspect_min, aspect_max)
        ang = rng.uniform(0.0, math.pi)
        ca = math.cos(ang)
        sa = math.sin(ang)
        col = palette[rng.randrange(len(palette))]
        hv = rng.random()
        rg = rough_base + rough_var * (rng.random() * 2.0 - 1.0)
        hg = h_gain * (0.65 + 0.7 * hv)
        v = 1.0 + 0.14 * (rng.random() * 2.0 - 1.0)
        cr = col[0] * v
        cg = col[1] * v
        cb = col[2] * v
        hbyte = clamp8(hv * 255.0)
        rad = int(math.ceil(max(rx, ry))) + 1
        x0 = int(cx) - rad
        x1 = int(cx) + rad + 1
        y0 = int(cy) - rad
        y1 = int(cy) + rad + 1
        inv_rx2 = 1.0 / (rx * rx)
        inv_ry2 = 1.0 / (ry * ry)
        inv_soft = 1.0 / edge_soft
        for yy in range(y0, y1):
            dy = yy + 0.5 - cy
            row = (yy % n) * n
            for xx in range(x0, x1):
                dx = xx + 0.5 - cx
                lx = dx * ca + dy * sa
                ly = -dx * sa + dy * ca
                d = lx * lx * inv_rx2 + ly * ly * inv_ry2
                if d >= 1.0:
                    continue
                t = (1.0 - d) * inv_soft
                if t > 1.0:
                    t = 1.0
                i = row + (xx % n)
                if t < 0.999:
                    it = 1.0 - t
                    ar[i] = clamp8(ar[i] * it + cr * t)
                    ag[i] = clamp8(ag[i] * it + cg * t)
                    ab[i] = clamp8(ab[i] * it + cb * t)
                    height[i] = height[i] * it + (h_base + hg * (0.35 + 0.65 * t)) * t
                    if write_rough:
                        rough[i] = rough[i] * it + rg * t
                    if t > 0.5:
                        hmap[i] = hbyte
                else:
                    ar[i] = clamp8(cr)
                    ag[i] = clamp8(cg)
                    ab[i] = clamp8(cb)
                    height[i] = h_base + hg
                    if write_rough:
                        rough[i] = rg
                    hmap[i] = hbyte


def build_stamped_set(cfg: dict) -> dict:
    seed = cfg["seed"]
    rng = random.Random(seed ^ 0x51A7)
    kind = cfg["stamped_kind"]
    base_r, base_g, base_b = cfg["base_rgb"]

    # Binder / soil base from tileable noise.
    fine = noise_field(N, 150, seed + 21)
    mid = noise_field(N, 48, seed + 22)
    low = noise_field(N, 6, seed + 23)

    ar = bytearray(N2)
    ag = bytearray(N2)
    ab = bytearray(N2)
    height = [0.0] * N2
    rough = [0.0] * N2
    hmap = bytearray(N2)
    jmask = bytearray(N2)

    sp_amp = cfg["speckle_amp"]
    low_amp = cfg["low_amp"]
    h_base = cfg["base_height"]
    h_noise = cfg["height_noise"]
    r_base = cfg["rough_base"]
    r_noise = cfg["rough_noise"]
    for i in range(N2):
        fv = fine[i] * INV255
        mv = mid[i] * INV255
        lv = low[i] * INV255
        sp = fv - 0.5
        lw = lv - 0.5
        ar[i] = clamp8(base_r * (1.0 + lw * low_amp) + sp * sp_amp + (mv - 0.5) * 22.0)
        ag[i] = clamp8(base_g * (1.0 + lw * low_amp) + sp * sp_amp + (mv - 0.5) * 22.0)
        ab[i] = clamp8(base_b * (1.0 + lw * low_amp) + sp * sp_amp + (mv - 0.5) * 22.0)
        height[i] = h_base + sp * h_noise + (mv - 0.5) * h_noise * 0.8
        rough[i] = r_base + sp * r_noise + lw * 0.08
        hmap[i] = clamp8(ihash01(i, 3, seed) * 255.0)

    if kind == "soil":
        chips = [
            (98, 68, 42),
            (80, 54, 34),
            (114, 80, 48),
            (68, 46, 30),
            (90, 62, 40),
            (122, 94, 60),
            (74, 50, 32),
        ]
        stamp_stones(
            cfg["chip_count"], rng, 4.0, 13.0, 0.22, 0.45, chips,
            height, rough, ar, ag, ab, hmap,
            h_base=0.36, h_gain=0.34, rough_base=0.9, rough_var=0.05, edge_soft=0.3,
        )
        pebbles = [(118, 114, 106), (136, 130, 120), (96, 94, 90), (150, 142, 128)]
        stamp_stones(
            cfg["pebble_count"], rng, 1.6, 4.2, 0.65, 1.0, pebbles,
            height, rough, ar, ag, ab, hmap,
            h_base=0.5, h_gain=0.22, rough_base=0.72, rough_var=0.06, edge_soft=0.35,
        )
    elif kind == "gravel":
        stones = [
            (128, 124, 116),
            (104, 100, 94),
            (148, 142, 132),
            (88, 86, 82),
            (166, 158, 144),
            (118, 112, 102),
            (72, 70, 68),
            (138, 122, 102),
            (156, 148, 136),
        ]
        stamp_stones(
            cfg["stone_count"], rng, 2.0, 7.0, 0.62, 1.0, stones,
            height, rough, ar, ag, ab, hmap,
            h_base=0.32, h_gain=0.44, rough_base=0.82, rough_var=0.07, edge_soft=0.45,
        )
    elif kind == "terrazzo":
        # Chips are flush, polished and crisp-edged; brass divider strips are
        # applied afterwards in the main loop.
        chips = [
            (238, 234, 226),
            (228, 222, 210),
            (204, 202, 196),
            (152, 150, 146),
            (62, 62, 66),
            (188, 166, 140),
            (158, 98, 76),
            (112, 128, 112),
            (244, 240, 232),
        ]
        stamp_stones(
            cfg["chip_count"], rng, 2.2, 9.5, 0.45, 1.0, chips,
            height, rough, ar, ag, ab, hmap,
            h_base=0.5, h_gain=0.035, rough_base=0.17, rough_var=0.05, edge_soft=0.12,
        )

    # Terrazzo: brass divider strips on a 2x2 grid + slab hash per quadrant.
    if kind == "terrazzo":
        strip = cfg["strip_px"]
        for y in range(N):
            row = y * N
            for x in range(N):
                i = row + x
                # distance to the 2x2 divider grid (0 and 256)
                ex = min(x % 256, 256 - (x % 256))
                ey = min(y % 256, 256 - (y % 256))
                e = ex if ex < ey else ey
                if e < strip:
                    t = 1.0 - e / float(strip)
                    t = t * t
                    ar[i] = clamp8(ar[i] * (1.0 - t) + 176.0 * t)
                    ag[i] = clamp8(ag[i] * (1.0 - t) + 146.0 * t)
                    ab[i] = clamp8(ab[i] * (1.0 - t) + 84.0 * t)
                    height[i] = height[i] * (1.0 - t) + 0.44 * t
                    rough[i] = rough[i] * (1.0 - t) + 0.36 * t
                    jmask[i] = clamp8(t * 255.0)
                else:
                    jmask[i] = 0
                qx = 1 if x >= 256 else 0
                qy = 1 if y >= 256 else 0
                hmap[i] = clamp8(ihash01(qx, qy, seed + 77) * 255.0)

    height_bytes = float_to_bytes(height)
    return {
        "albedo_rgb": pack_rgb(ar, ag, ab),
        "normal": normal_from_height(height, cfg["normal_strength"]),
        "rough_bytes": float_to_bytes(rough),
        "macro": macro_image(seed),
        "seams": pack_seams(jmask, hmap, height_bytes),
        "height_bytes": height_bytes,
    }


# ---------------------------------------------------------------------------
# Asphalt sets (continuous aggregate surface, no joints)
# ---------------------------------------------------------------------------


def build_asphalt_set(cfg: dict) -> dict:
    seed = cfg["seed"]
    rng = random.Random(seed ^ 0xA5FA)
    base_r, base_g, base_b = cfg["base_rgb"]

    agg = noise_field(N, cfg["agg_cells"], seed + 31)
    fine = noise_field(N, 190, seed + 32)
    mid = noise_field(N, 40, seed + 33)
    low = noise_field(N, 5, seed + 34)
    crack_a = noise_field(N, 5, seed + 35)
    crack_b = noise_field(N, 7, seed + 36)

    ar = bytearray(N2)
    ag = bytearray(N2)
    ab = bytearray(N2)
    height = [0.0] * N2
    rough = [0.0] * N2
    hmap = bytearray(N2)
    jmask = bytearray(N2)

    agg_amp = cfg["agg_amp"]
    agg_h = cfg["agg_height"]
    r_base = cfg["rough_base"]
    r_var = cfg["rough_noise"]
    for i in range(N2):
        av = agg[i] * INV255
        fv = fine[i] * INV255
        mv = mid[i] * INV255
        lv = low[i] * INV255
        sp = fv - 0.5
        sa = av - 0.5
        # aggregate: light stones and dark binder voids
        r = base_r + sa * agg_amp + sp * (agg_amp * 0.55) + (mv - 0.5) * 16.0
        g = base_g + sa * agg_amp + sp * (agg_amp * 0.55) + (mv - 0.5) * 16.0
        b = base_b + sa * agg_amp * 0.96 + sp * (agg_amp * 0.55) + (mv - 0.5) * 14.0
        # worn / bleached patches and subtle grime
        lw = lv - 0.5
        r += lw * 20.0
        g += lw * 20.0
        b += lw * 18.0
        h = 0.42 + sa * agg_h + sp * agg_h * 0.5 + (mv - 0.5) * 0.06
        rg = r_base + (0.5 - lv) * 0.14 + sp * r_var + (mv - 0.5) * 0.05
        # hairline cracks along tileable contour lines of two low-freq fields
        cd = abs(crack_a[i] - crack_b[i]) * INV255
        if cd < 0.012:
            t = (1.0 - cd / 0.012) ** 2 * cfg["crack_strength"]
            r *= 1.0 - 0.55 * t
            g *= 1.0 - 0.55 * t
            b *= 1.0 - 0.55 * t
            h -= 0.10 * t
            rg += 0.08 * t
            jmask[i] = clamp8(t * 255.0)
        else:
            jmask[i] = 0
        ar[i] = clamp8(r)
        ag[i] = clamp8(g)
        ab[i] = clamp8(b)
        height[i] = min(0.98, max(0.02, h))
        rough[i] = min(0.99, max(0.05, rg))
        hmap[i] = clamp8(ihash(i, 11, seed) / 16777216.0 % 256.0)

    # Coarse asphalt gets visible scattered aggregate stones on top.
    if cfg.get("stone_count", 0) > 0:
        stones = [
            (112, 110, 106),
            (138, 134, 126),
            (92, 90, 88),
            (154, 148, 136),
            (76, 76, 78),
            (124, 118, 108),
        ]
        stamp_stones(
            cfg["stone_count"], rng, 1.4, 4.6, 0.62, 1.0, stones,
            height, rough, ar, ag, ab, hmap,
            h_base=0.56, h_gain=0.22, rough_base=0.82, rough_var=0.07, edge_soft=0.4,
        )

    height_bytes = float_to_bytes(height)
    return {
        "albedo_rgb": pack_rgb(ar, ag, ab),
        "normal": normal_from_height(height, cfg["normal_strength"]),
        "rough_bytes": float_to_bytes(rough),
        "macro": macro_image(seed),
        "seams": pack_seams(jmask, hmap, height_bytes),
        "height_bytes": height_bytes,
    }


# ---------------------------------------------------------------------------
# Set definitions
# ---------------------------------------------------------------------------

BRICK_BASE = {
    "var_val": 0.12,
    "var_hue": 0.03,
    "var_warm": 0.04,
    "brick_stain": 0.10,
    "fine_cells": 150,
    "mid_cells": 40,
    "low_cells": 6,
    "speckle_amp": 24.0,
    "grime_amp": 0.10,
    "low_amp": 0.12,
    "joint_mix": 0.75,
    "joint_dark": 0.35,
    "bevel_dark": 0.16,
    "brick_height_var": 0.035,
    "base_height": 0.46,
    "height_noise": 0.05,
    "height_mid": 0.05,
    "rough_noise": 0.10,
    "rough_low": 0.08,
    "normal_strength": 11.0,
}


def brick_cfg(name, **kw):
    cfg = dict(BRICK_BASE)
    cfg["seed"] = name_seed(name)
    cfg.update(kw)
    return cfg


def stamped_cfg(name, **kw):
    cfg = dict(kw)
    cfg["seed"] = name_seed(name)
    return cfg


SET_SPECS = [
    {
        "name": "granite_pavers_running_bond",
        "kind": "bricks",
        "tile_metres": 2.4,
        "use": ["sidewalk", "plaza"],
        "notes": "Grey granite setts 0.6x0.3 m, running bond, flamed face, dark fine joints.",
        "cfg": brick_cfg(
            "granite_pavers_running_bond",
            rects=running_bond_rects(4, 8),
            base_rgb=(150.0, 148.0, 144.0),
            var_val=0.14,
            var_hue=0.035,
            var_warm=0.05,
            flecks=0.85,
            speckle_amp=26.0,
            grime_amp=0.11,
            low_amp=0.12,
            joint_rgb=(52.0, 50.0, 47.0),
            joint_mix=0.85,
            joint_dark=0.35,
            bevel_dark=0.18,
            joint_px=3.0,
            bevel_px=10.0,
            bevel_amp=0.34,
            joint_depth=0.46,
            rough_base=0.56,
            rough_var=0.10,
            joint_rough=0.30,
            normal_strength=11.0,
        ),
    },
    {
        "name": "granite_pavers_herringbone",
        "kind": "bricks",
        "tile_metres": 2.4,
        "use": ["sidewalk", "plaza"],
        "notes": "Grey granite pavers 0.3x0.15 m laid 90-degree herringbone, flamed face.",
        "cfg": brick_cfg(
            "granite_pavers_herringbone",
            rects=herringbone_rects(4),
            base_rgb=(142.0, 140.0, 136.0),
            var_val=0.15,
            var_hue=0.04,
            var_warm=0.05,
            flecks=0.85,
            speckle_amp=26.0,
            grime_amp=0.12,
            low_amp=0.12,
            joint_rgb=(48.0, 46.0, 44.0),
            joint_mix=0.85,
            joint_dark=0.35,
            bevel_dark=0.18,
            joint_px=3.0,
            bevel_px=8.0,
            bevel_amp=0.32,
            joint_depth=0.46,
            rough_base=0.58,
            rough_var=0.10,
            joint_rough=0.28,
            normal_strength=11.0,
        ),
    },
    {
        "name": "granite_slabs",
        "kind": "bricks",
        "tile_metres": 2.4,
        "use": ["plaza", "sidewalk"],
        "notes": "Honed light-grey granite slabs 1.2x1.2 m, wide bevels, thin joints, subtle saw cut.",
        "cfg": brick_cfg(
            "granite_slabs",
            rects=running_bond_rects(2, 2, stagger=False),
            base_rgb=(160.0, 158.0, 152.0),
            var_val=0.11,
            var_hue=0.045,
            var_warm=0.05,
            brick_stain=0.08,
            flecks=0.55,
            speckle_amp=16.0,
            fine_cells=170,
            grime_amp=0.09,
            low_amp=0.13,
            joint_rgb=(70.0, 68.0, 64.0),
            joint_mix=0.85,
            joint_dark=0.40,
            bevel_dark=0.14,
            joint_px=2.5,
            bevel_px=16.0,
            bevel_amp=0.40,
            joint_depth=0.50,
            rough_base=0.42,
            rough_var=0.08,
            joint_rough=0.38,
            normal_strength=10.0,
        ),
    },
    {
        "name": "concrete_pavers",
        "kind": "bricks",
        "tile_metres": 1.6,
        "use": ["sidewalk", "plaza"],
        "notes": "Warm grey concrete pavers 0.4x0.2 m, running bond, chamfered edges, stained units.",
        "cfg": brick_cfg(
            "concrete_pavers",
            rects=running_bond_rects(4, 8),
            base_rgb=(170.0, 164.0, 154.0),
            var_val=0.12,
            var_hue=0.02,
            var_warm=0.055,
            brick_stain=0.20,
            speckle_amp=20.0,
            grime_amp=0.13,
            low_amp=0.12,
            joint_rgb=(96.0, 92.0, 84.0),
            joint_mix=0.85,
            joint_dark=0.35,
            bevel_dark=0.16,
            joint_px=3.0,
            bevel_px=8.0,
            bevel_amp=0.36,
            joint_depth=0.48,
            rough_base=0.78,
            rough_var=0.09,
            joint_rough=0.14,
            normal_strength=11.0,
        ),
    },
    {
        "name": "brick_herringbone",
        "kind": "bricks",
        "tile_metres": 1.6,
        "use": ["sidewalk", "plaza"],
        "notes": "Clay brick pavers 0.2x0.1 m in 90-degree herringbone, grey mortar joints.",
        "cfg": brick_cfg(
            "brick_herringbone",
            rects=herringbone_rects(4),
            base_rgb=(152.0, 86.0, 64.0),
            var_val=0.16,
            var_hue=0.06,
            var_warm=0.09,
            brick_stain=0.18,
            speckle_amp=22.0,
            fine_cells=120,
            grime_amp=0.15,
            low_amp=0.14,
            joint_rgb=(122.0, 116.0, 106.0),
            joint_mix=0.90,
            joint_dark=0.42,
            bevel_dark=0.18,
            joint_px=4.0,
            bevel_px=7.0,
            bevel_amp=0.30,
            joint_depth=0.52,
            rough_base=0.82,
            rough_var=0.08,
            joint_rough=0.12,
            normal_strength=11.0,
        ),
    },
    {
        "name": "curb_granite",
        "kind": "bricks",
        "tile_metres": 2.0,
        "use": ["road", "sidewalk"],
        "notes": "Long granite kerb stones 1.0x0.5 m, running bond, deep bevels, wet-cut joints.",
        "cfg": brick_cfg(
            "curb_granite",
            rects=running_bond_rects(2, 4),
            base_rgb=(146.0, 144.0, 140.0),
            var_val=0.12,
            var_hue=0.03,
            var_warm=0.04,
            brick_stain=0.08,
            flecks=0.80,
            speckle_amp=24.0,
            grime_amp=0.10,
            low_amp=0.12,
            joint_rgb=(58.0, 56.0, 54.0),
            joint_mix=0.85,
            joint_dark=0.40,
            bevel_dark=0.18,
            joint_px=3.5,
            bevel_px=18.0,
            bevel_amp=0.52,
            joint_depth=0.58,
            rough_base=0.50,
            rough_var=0.09,
            joint_rough=0.34,
            normal_strength=12.0,
        ),
    },
    {
        "name": "tactile_yellow",
        "kind": "bricks",
        "tile_metres": 0.6,
        "use": ["sidewalk"],
        "notes": "Yellow tactile warning paving, 2x2 tiles of 0.3 m with 6x6 truncated domes each.",
        "cfg": brick_cfg(
            "tactile_yellow",
            rects=running_bond_rects(2, 2, stagger=False),
            base_rgb=(226.0, 178.0, 34.0),
            var_val=0.09,
            var_hue=0.02,
            var_warm=0.03,
            brick_stain=0.10,
            speckle_amp=16.0,
            grime_amp=0.10,
            low_amp=0.10,
            joint_rgb=(84.0, 68.0, 34.0),
            joint_mix=0.85,
            joint_dark=0.45,
            bevel_dark=0.12,
            joint_px=4.0,
            bevel_px=5.0,
            bevel_amp=0.16,
            joint_depth=0.38,
            base_height=0.30,
            brick_height_var=0.02,
            height_noise=0.025,
            height_mid=0.02,
            rough_base=0.70,
            rough_var=0.06,
            rough_noise=0.06,
            rough_low=0.06,
            joint_rough=0.22,
            domes=True,
            dome_radius=0.30,
            dome_amp=0.52,
            dome_wear=0.55,
            normal_strength=15.0,
        ),
    },
    {
        "name": "asphalt_fine",
        "kind": "asphalt",
        "tile_metres": 2.4,
        "use": ["road"],
        "notes": "Fine dense-graded asphalt, dark binder, light aggregate speckle, hairline cracks.",
        "cfg": {
            "seed": name_seed("asphalt_fine"),
            "base_rgb": (52.0, 52.0, 54.0),
            "agg_cells": 190,
            "agg_amp": 42.0,
            "agg_height": 0.26,
            "rough_base": 0.80,
            "rough_noise": 0.12,
            "crack_strength": 0.75,
            "stone_count": 0,
            "normal_strength": 12.0,
        },
    },
    {
        "name": "asphalt_coarse",
        "kind": "asphalt",
        "tile_metres": 2.4,
        "use": ["road"],
        "notes": "Coarse asphalt with exposed aggregate stones, tar-rich binder, hairline cracks.",
        "cfg": {
            "seed": name_seed("asphalt_coarse"),
            "base_rgb": (60.0, 59.0, 56.0),
            "agg_cells": 70,
            "agg_amp": 34.0,
            "agg_height": 0.30,
            "rough_base": 0.86,
            "rough_noise": 0.10,
            "crack_strength": 0.85,
            "stone_count": 1500,
            "normal_strength": 13.0,
        },
    },
    {
        "name": "terrazzo_interior",
        "kind": "stamped",
        "stamped_kind": "terrazzo",
        "tile_metres": 2.4,
        "use": ["interior"],
        "notes": "Polished terrazzo, cream-grey binder with marble chips, 1.2 m brass divider strips.",
        "cfg": stamped_cfg(
            "terrazzo_interior",
            stamped_kind="terrazzo",
            base_rgb=(198.0, 192.0, 182.0),
            speckle_amp=10.0,
            low_amp=0.07,
            base_height=0.5,
            height_noise=0.02,
            rough_base=0.22,
            rough_noise=0.05,
            chip_count=2600,
            strip_px=3,
            normal_strength=4.0,
        ),
    },
    {
        "name": "soil_mulch",
        "kind": "stamped",
        "stamped_kind": "soil",
        "tile_metres": 2.0,
        "use": ["planter"],
        "notes": "Dark planting soil with bark mulch chips and scattered small pebbles.",
        "cfg": stamped_cfg(
            "soil_mulch",
            stamped_kind="soil",
            base_rgb=(64.0, 48.0, 34.0),
            speckle_amp=18.0,
            low_amp=0.16,
            base_height=0.30,
            height_noise=0.10,
            rough_base=0.92,
            rough_noise=0.06,
            chip_count=950,
            pebble_count=170,
            normal_strength=12.0,
        ),
    },
    {
        "name": "roof_gravel",
        "kind": "stamped",
        "stamped_kind": "gravel",
        "tile_metres": 2.0,
        "use": ["roof"],
        "notes": "Loose roof-ballast gravel, rounded grey/beige stones over dark membrane.",
        "cfg": stamped_cfg(
            "roof_gravel",
            stamped_kind="gravel",
            base_rgb=(58.0, 56.0, 52.0),
            speckle_amp=16.0,
            low_amp=0.12,
            base_height=0.26,
            height_noise=0.08,
            rough_base=0.86,
            rough_noise=0.06,
            stone_count=4200,
            normal_strength=13.0,
        ),
    },
]

FILE_LAYOUT = [
    ("albedo.jpg", N, N),
    ("normal.jpg", N, N),
    ("rough.jpg", N, N),
    ("macro.png", MACRO_N, MACRO_N),
    ("seams.png", N, N),
    ("height.png", N, N),
]


# ---------------------------------------------------------------------------
# Output + manifest + contract
# ---------------------------------------------------------------------------


def save_set(name: str, out: dict) -> None:
    d = OUT_ROOT / name
    d.mkdir(parents=True, exist_ok=True)
    Image.frombytes("RGB", (N, N), out["albedo_rgb"]).save(
        d / "albedo.jpg", quality=93, subsampling=0
    )
    out["normal"].save(d / "normal.jpg", quality=95, subsampling=0)
    Image.frombytes("L", (N, N), out["rough_bytes"]).convert("RGB").save(
        d / "rough.jpg", quality=95, subsampling=0
    )
    out["macro"].save(d / "macro.png")
    out["seams"].save(d / "seams.png")
    Image.frombytes("L", (N, N), out["height_bytes"]).save(d / "height.png")


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 16), b""):
            h.update(chunk)
    return h.hexdigest()


def build_manifest() -> dict:
    sets = []
    for spec in SET_SPECS:
        name = spec["name"]
        d = OUT_ROOT / name
        files = {}
        for fname, w, h in FILE_LAYOUT:
            p = d / fname
            files[fname] = {
                "sha256": sha256_file(p),
                "width": w,
                "height": h,
                "bytes": p.stat().st_size,
            }
        sets.append(
            {
                "name": name,
                "dir": f"assets/textures/ground/{name}",
                "tile_metres": spec["tile_metres"],
                "intended_use": spec["use"],
                "notes": spec["notes"],
                "files": files,
            }
        )
    return {
        "schema_version": SCHEMA_VERSION,
        "generator": GENERATOR,
        "seed": SEED,
        "resolution": {
            "albedo.jpg": N,
            "normal.jpg": N,
            "rough.jpg": N,
            "macro.png": MACRO_N,
            "seams.png": N,
            "height.png": N,
        },
        "sets": sets,
    }


def build_contract() -> dict:
    return {
        "schema_version": SCHEMA_VERSION,
        "contract": "v0.3.1-wave0-visual-contract",
        "owner": "W0-C",
        "frozen": True,
        "notes": "Frozen Wave 0 contract consumed by W1 (P0D/P0E/P0F) and W2 (P1A-P1E) agents. Do not rename fields; additive changes only.",
        "ground": {
            "root": "assets/textures/ground",
            "manifest": "tools/fixtures/ground_textures.json",
            "generator": "tools/bake_ground_textures.py",
            "naming": "<root>/<set_name>/<map_file>",
            "sets": [s["name"] for s in SET_SPECS],
            "tile_metres": {s["name"]: s["tile_metres"] for s in SET_SPECS},
            "intended_use": {s["name"]: s["use"] for s in SET_SPECS},
            "files": {
                "albedo.jpg": {
                    "size": [N, N],
                    "format": "jpeg",
                    "channels": "RGB",
                    "color_space": "sRGB",
                    "wrap": "repeat",
                    "filter": "linear+mipmap",
                    "content": "base colour with per-stone tone variation, aggregate speckle, joint darkening and subtle grime; no baked lighting",
                },
                "normal.jpg": {
                    "size": [N, N],
                    "format": "jpeg",
                    "channels": "RGB",
                    "color_space": "linear",
                    "convention": "tangent-space, OpenGL +Y up (green up), matches existing packs and pbr.wgsl",
                    "wrap": "repeat",
                    "derived_from": "height.png",
                },
                "rough.jpg": {
                    "size": [N, N],
                    "format": "jpeg",
                    "channels": "RGB greyscale-packed (R=G=B=roughness)",
                    "color_space": "linear",
                    "range": "0=glossy, 255=fully rough",
                    "wrap": "repeat",
                },
                "macro.png": {
                    "size": [MACRO_N, MACRO_N],
                    "format": "png",
                    "channels": "RGBA",
                    "color_space": "linear",
                    "wrap": "repeat",
                    "packing": {
                        "R": "value drift, 128 = neutral",
                        "G": "hue drift (warm/cool), 128 = neutral",
                        "B": "wear/dirt accumulation, 0 = clean, 255 = dirty",
                        "A": "255",
                    },
                    "world_scale_m": "8-32 m per macro tile (sample at 1/4..1/12 of ground UV density)",
                },
                "seams.png": {
                    "size": [N, N],
                    "format": "png",
                    "channels": "RGBA",
                    "color_space": "linear",
                    "wrap": "repeat",
                    "packing": {
                        "R": "joint line mask (1 = joint/mortar/divider, 0 = open face)",
                        "G": "per-brick/stone hash value (stable 0..1 per brick; constant per brick)",
                        "B": "height/bevel (same field as height.png)",
                        "A": "255",
                    },
                },
                "height.png": {
                    "size": [N, N],
                    "format": "png",
                    "channels": "L (8-bit greyscale)",
                    "color_space": "linear",
                    "range": "0 = lowest (joint floor), 255 = highest (stone crown)",
                    "wrap": "repeat",
                    "use": "POM / parallax offset",
                },
            },
            "uv_conventions": {
                "projection": "world-space top-down planar projection onto the ground plane (XZ)",
                "axes": "U = world +X, V = world +Z; uv = world_xz / tile_metres",
                "tile_scale": "one texture tile covers tile_metres x tile_metres in world metres (from manifest)",
                "tile_bombing": "stochastic per-cell hash rotation (0/90/180/270) and offset over world cells of tile_metres to break tiling",
                "macro_sampling": "macro.png sampled in world XZ at 1 / (8 * tile_metres) so one macro tile spans 8-12 ground tiles",
                "normal_convention": "OpenGL +Y up; tangent frame derived from the XZ projection",
            },
            "shader_chunk": "assets/shaders/inc/ground_detail.wgsl",
            "shader_prefix": "gd_",
            "material_descriptor_fields": [
                "albedo",
                "normal",
                "rough",
                "height",
                "macro",
                "seams",
            ],
        },
        "decals": {
            "root": "assets/textures/decals",
            "manifest": "tools/fixtures/decal_atlas.json",
            "atlas": {
                "albedo": "decal_atlas_albedo.png",
                "normal": "decal_atlas_normal.png",
                "size": [2048, 2048],
                "grid": [8, 8],
                "cell_px": 256,
                "cell_index": "row-major, index = row * 8 + col; (col, row) with row 0 at the top of the atlas",
                "cell_uv": "u = (col + u_local) / 8, v = (row + v_local) / 8; v=0 at top of cell (image space)",
                "albedo_format": "PNG RGBA, sRGB, alpha = coverage mask; colour bled to cell edge (no gutter)",
                "normal_format": "PNG RGB, linear, OpenGL +Y up; flat (128,128,255) for cells without authored normal detail",
                "optional_normal": "normal atlas may be omitted per-decal; cells without detail stay flat",
            },
            "manifest_fields": {
                "name": "unique decal id (snake_case)",
                "cell": "[col, row] integer cell coordinates in the 8x8 grid",
                "world_size_m": "projected decal extent in world metres (square footprint)",
                "opacity": "0..1 alpha multiplier",
                "roughness": "0..1 target roughness written by the decal",
                "category": "one of the categories list",
            },
            "categories": [
                "poster",
                "sign",
                "stain",
                "oil",
                "tire",
                "crack",
                "road_paint",
                "manhole",
                "graffiti",
            ],
        },
        "shader_chunks": {
            "include_order": [
                "common.wgsl",
                "inc/emissive.wgsl",
                "inc/ground_detail.wgsl",
                "inc/surface_layers.wgsl",
                "inc/detail_maps.wgsl",
                "inc/wetness.wgsl",
                "inc/foliage.wgsl",
                "inc/clearcoat.wgsl",
            ],
            "hook_prefixes": {
                "inc/emissive.wgsl": "em_",
                "inc/ground_detail.wgsl": "gd_",
                "inc/surface_layers.wgsl": "sl_",
                "inc/detail_maps.wgsl": "dm_",
                "inc/wetness.wgsl": "wet_",
                "inc/foliage.wgsl": "fol_",
                "inc/clearcoat.wgsl": "cc_",
            },
            "hook_points": ["albedo", "roughness", "normal", "emissive", "clearcoat"],
        },
        "shared_structs": [
            "SsrParams",
            "PlanarParams",
            "TaaParams",
            "DecalInstance",
            "ExposureState",
            "DofParams",
            "MotionBlurParams",
            "LutParams",
            "RenderFeatureFlags",
        ],
        "quality_settings_fields": [
            "ssr_enabled",
            "ssr_half_res",
            "ssr_steps",
            "ssr_max_dist",
            "planar_reflections",
            "planar_res_scale",
            "taa_enabled",
            "taa_blend",
            "decal_enabled",
            "decal_capacity",
            "auto_exposure",
            "exposure_bias",
            "dof_enabled",
            "motion_blur_enabled",
            "motion_blur_shutter",
            "bloom_physical",
            "halation",
            "lens_dirt",
            "chromatic_aberration",
        ],
    }


def main() -> int:
    t0 = time.perf_counter()
    OUT_ROOT.mkdir(parents=True, exist_ok=True)
    MANIFEST_PATH.parent.mkdir(parents=True, exist_ok=True)

    for spec in SET_SPECS:
        kind = spec["kind"]
        if kind == "bricks":
            out = build_brick_set(spec["cfg"])
        elif kind == "stamped":
            out = build_stamped_set(spec["cfg"])
        elif kind == "asphalt":
            out = build_asphalt_set(spec["cfg"])
        else:
            raise ValueError(f"unknown set kind: {kind}")
        save_set(spec["name"], out)
        print(f"baked {spec['name']}", flush=True)

    manifest = build_manifest()
    MANIFEST_PATH.write_text(
        json.dumps(manifest, indent=2, sort_keys=False) + "\n", encoding="utf-8"
    )
    CONTRACT_PATH.write_text(
        json.dumps(build_contract(), indent=2, sort_keys=False) + "\n",
        encoding="utf-8",
    )
    dt = time.perf_counter() - t0
    print(f"baked {len(SET_SPECS)} sets ({len(SET_SPECS) * len(FILE_LAYOUT)} files) in {dt:.1f}s")
    return 0


if __name__ == "__main__":
    sys.exit(main())
