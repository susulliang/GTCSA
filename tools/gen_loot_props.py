#!/usr/bin/env python3
"""Generate CC0 low-poly loot props for the v0.2.1 extraction loop.

Every prop is authored procedurally here (no third-party art, CC0 1.0) and
baked into a self-contained GLB that follows the existing CS3 asset layout:

  assets/models/loot/<item>/<item>.glb   single mesh / single primitive / single material
  assets/models/loot/<item>/albedo.png   sRGB atlas shared by GLB + PbrMaterial::from_dir_or_solid
  assets/models/loot/<item>/rough.png    ORM (R=AO, G=roughness, B=metallic), linear

The GLB embeds the same two PNGs so `gltf::import` based prefab loading
(`GpuMesh::load_gltf_cpu`, `load_gltf_prefab`) works with no extra files, and
the directory copy keeps `PbrMaterial::from_dir_or_solid` working exactly like
the weapon folders under assets/models/weapons/.

Materials live in one 256x256, 16-tile atlas; every face samples one tile, so
the whole prop is a single material / single draw call.

Usage:
  python3 tools/gen_loot_props.py                 # write assets/models/loot/**
  python3 tools/gen_loot_props.py --preview /tmp  # also render CPU previews

No third-party Python packages are required.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import struct
import zlib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT_DIR = os.path.join(ROOT, "assets", "models", "loot")

TEX_SIZE = 256
TILE_SIZE = 64
TILE_COLS = TEX_SIZE // TILE_SIZE
TILE_PAD = 2.0  # pixels of inset per tile edge, avoids mip bleeding

LICENSE = "CC0-1.0"
AUTHOR = "GTCSA team (procedural)"

# ---------------------------------------------------------------------------
# Atlas tiles
# ---------------------------------------------------------------------------
(GUNMETAL, TEAL, HAZARD, RUST, NEON_CYAN, NEON_MAGENTA, RUBBER, LABEL,
 BRASS, GLASS, STENCIL, OLIVE, CHROME, HEX, RED, ORANGE) = range(16)

TILE_BASE = {
    GUNMETAL: (46, 52, 60),
    TEAL: (30, 78, 80),
    HAZARD: (214, 176, 30),
    RUST: (82, 62, 46),
    NEON_CYAN: (58, 246, 232),
    NEON_MAGENTA: (255, 52, 140),
    RUBBER: (24, 26, 30),
    LABEL: (212, 205, 186),
    BRASS: (172, 138, 76),
    GLASS: (12, 46, 78),
    STENCIL: (222, 219, 205),
    OLIVE: (46, 60, 46),
    CHROME: (150, 158, 168),
    HEX: (30, 42, 50),
    RED: (148, 32, 30),
    ORANGE: (198, 94, 34),
}

TILE_ORM = {
    GUNMETAL: (0.42, 0.95),
    TEAL: (0.55, 0.35),
    HAZARD: (0.52, 0.25),
    RUST: (0.82, 0.30),
    NEON_CYAN: (0.28, 0.00),
    NEON_MAGENTA: (0.30, 0.00),
    RUBBER: (0.88, 0.00),
    LABEL: (0.62, 0.00),
    BRASS: (0.34, 0.92),
    GLASS: (0.10, 0.65),
    STENCIL: (0.58, 0.05),
    OLIVE: (0.66, 0.18),
    CHROME: (0.18, 1.00),
    HEX: (0.40, 0.88),
    RED: (0.55, 0.22),
    ORANGE: (0.48, 0.30),
}

TILE_NAMES = {
    GUNMETAL: "gunmetal_panel", TEAL: "hk_jade_paint", HAZARD: "hazard_stripe",
    RUST: "oxidised_steel", NEON_CYAN: "neon_cyan", NEON_MAGENTA: "neon_magenta",
    RUBBER: "rubber", LABEL: "stencil_label", BRASS: "brass", GLASS: "optic_glass",
    STENCIL: "stencil_white", OLIVE: "olive_drab", CHROME: "chrome",
    HEX: "hex_vent", RED: "warning_red", ORANGE: "safety_orange",
}


def clamp8(v):
    return 0 if v < 0 else (255 if v > 255 else int(v))


def mix(c0, c1, t):
    return tuple(c0[i] + (c1[i] - c0[i]) * t for i in range(3))


def hash01(x, y, seed):
    n = (x * 374761393 + y * 668265263 + seed * 1442695040888963407) & 0xFFFFFFFF
    n = ((n ^ (n >> 13)) * 1274126177) & 0xFFFFFFFF
    n ^= n >> 16
    return (n & 0xFFFFFF) / float(0xFFFFFF)


class Canvas:
    def __init__(self, width, height, alpha=255):
        self.w = width
        self.h = height
        self.data = bytearray(width * height * 4)
        if alpha:
            for i in range(width * height):
                self.data[i * 4 + 3] = alpha

    def set(self, x, y, color, a=255):
        if 0 <= x < self.w and 0 <= y < self.h:
            i = (y * self.w + x) * 4
            self.data[i] = clamp8(color[0])
            self.data[i + 1] = clamp8(color[1])
            self.data[i + 2] = clamp8(color[2])
            self.data[i + 3] = a

    def get(self, x, y):
        i = (y * self.w + x) * 4
        return self.data[i], self.data[i + 1], self.data[i + 2]

    def rect(self, x0, y0, x1, y1, color):
        for y in range(int(y0), int(y1) + 1):
            for x in range(int(x0), int(x1) + 1):
                self.set(x, y, color)

    def line(self, x0, y0, x1, y1, color):
        steps = int(max(abs(x1 - x0), abs(y1 - y0))) + 1
        for i in range(steps + 1):
            t = i / steps
            self.set(int(round(x0 + (x1 - x0) * t)), int(round(y0 + (y1 - y0) * t)), color)

    def disc(self, cx, cy, radius, color):
        r2 = radius * radius
        for y in range(int(cy - radius) - 1, int(cy + radius) + 2):
            for x in range(int(cx - radius) - 1, int(cx + radius) + 2):
                if (x - cx) ** 2 + (y - cy) ** 2 <= r2:
                    self.set(x, y, color)

    def to_png(self, mask=None):
        raw = bytearray()
        for y in range(self.h):
            raw.append(0)
            row = self.data[y * self.w * 4:(y + 1) * self.w * 4]
            if mask is not None:
                row = bytearray(row)
                for i in range(0, len(row), 4):
                    row[i] &= mask
                    row[i + 1] &= mask
                    row[i + 2] &= mask
            raw.extend(row)
        compressed = zlib.compress(bytes(raw), 9)

        def chunk(tag, payload):
            return (struct.pack(">I", len(payload)) + tag + payload
                    + struct.pack(">I", zlib.crc32(tag + payload) & 0xFFFFFFFF))

        return (b"\x89PNG\r\n\x1a\n"
                + chunk(b"IHDR", struct.pack(">IIBBBBB", self.w, self.h, 8, 6, 0, 0, 0))
                + chunk(b"IDAT", compressed)
                + chunk(b"IEND", b""))


def paint_albedo_tile(cv, tile, seed):
    ox = (tile % TILE_COLS) * TILE_SIZE
    oy = (tile // TILE_COLS) * TILE_SIZE
    base = TILE_BASE[tile]
    s = TILE_SIZE

    for y in range(s):
        for x in range(s):
            n = hash01(x, y, seed + tile * 7)
            c = base
            if tile == HAZARD:
                band = ((x + y) % 24) < 12
                c = (222, 178, 26) if band else (26, 28, 32)
            elif tile == LABEL:
                c = mix((206, 198, 178), (226, 220, 202), n)
            elif tile == GLASS:
                d = math.hypot(x - 30, y - 26)
                c = mix((26, 92, 140), (6, 22, 44), min(1.0, d / 40.0))
                if d < 7:
                    c = mix(c, (150, 230, 255), 0.55)
                if 16 < d < 19:
                    c = mix(c, (90, 190, 235), 0.35)
            elif tile == HEX:
                hx = (x % 16) - 8
                hy = (y % 28) - 14
                edge = abs(hx) > 6 or abs(hy) > 11
                c = mix(base, (18, 30, 36), 0.55 if edge else 0.0)
                if not edge and hash01(x // 2, y // 2, seed) > 0.93:
                    c = mix(c, (52, 150, 150), 0.5)
            elif tile == CHROME:
                sheen = 0.5 + 0.32 * math.sin(x * 0.16 + y * 0.09)
                c = mix((118, 126, 136), (172, 180, 190), sheen)
                grit = hash01(x // 3, y // 3, seed + 71)
                if grit > 0.88:
                    c = mix(c, (198, 204, 212), 0.30)
            elif tile == NEON_CYAN or tile == NEON_MAGENTA:
                glow = max(0.0, 1.0 - abs(y - s * 0.5) / (s * 0.5))
                c = mix(base, (255, 255, 255), 0.30 * (glow ** 2))
                c = mix(c, (0, 0, 0), 0.55 if (x < 3 or y < 3 or x > s - 4 or y > s - 4) else 0.0)
            elif tile == STENCIL:
                c = mix((186, 184, 174), (232, 230, 218), n)
                if (x + y) > 70:
                    c = (168, 34, 30)
            elif tile == RUST:
                m = hash01(x // 3, y // 3, seed + 91)
                c = mix((60, 54, 46), (128, 78, 36), m)
                c = mix(c, (172, 104, 48), 0.5 if n > 0.86 else 0.0)
            elif tile == RUBBER:
                c = mix((18, 20, 24), (38, 41, 47), 0.35 if (y % 11) < 2 else n * 0.35)
            elif tile == OLIVE:
                c = mix((38, 50, 38), (58, 72, 54), n)
                if hash01(x // 5, y // 5, seed + 5) > 0.8:
                    c = mix(c, (30, 40, 32), 0.6)
            elif tile == RED:
                c = mix((126, 26, 26), (174, 46, 40), n)
            elif tile == ORANGE:
                c = mix((176, 78, 26), (222, 122, 44), n)
            elif tile == BRASS:
                c = mix((146, 114, 60), (196, 162, 96), 0.5 + 0.5 * math.sin(x * 0.32 + y * 0.17))
                if hash01(x // 2, y // 2, seed + 33) > 0.9:
                    c = mix(c, (120, 90, 46), 0.5)
            elif tile == TEAL:
                c = mix((22, 62, 64), (42, 96, 96), n)
                if hash01(x // 4, y // 4, seed + 17) > 0.88:
                    c = mix(c, (86, 90, 92), 0.7)  # chipped paint -> bare metal
            else:  # GUNMETAL and fallbacks
                c = mix((34, 39, 46), (60, 68, 78), 0.35 + 0.65 * n)
            cv.set(ox + x, oy + y, c)

    # per-tile detail pass
    if tile == GUNMETAL:
        cv.line(ox + 2, oy + 21, ox + s - 3, oy + 21, (26, 30, 36))
        cv.line(ox + 2, oy + 22, ox + s - 3, oy + 22, (72, 80, 90))
        for cx, cy in ((9, 9), (s - 9, 9), (9, s - 9), (s - 9, s - 9)):
            cv.disc(ox + cx, oy + cy, 2.4, (86, 94, 104))
            cv.disc(ox + cx, oy + cy, 1.3, (40, 46, 54))
    elif tile == HAZARD:
        for y in range(s):
            for x in range(s):
                if hash01(x, y, seed + 3) > 0.9:
                    cv.set(ox + x, oy + y, (120, 108, 70))
    elif tile == LABEL:
        cv.line(ox + 1, oy + 1, ox + s - 2, oy + 1, (114, 106, 90))
        cv.line(ox + 1, oy + s - 2, ox + s - 2, oy + s - 2, (114, 106, 90))
        cv.line(ox + 1, oy + 1, ox + 1, oy + s - 2, (114, 106, 90))
        cv.line(ox + s - 2, oy + 1, ox + s - 2, oy + s - 2, (114, 106, 90))
        for y in range(38, 57, 3):
            x = 5
            while x < s - 6:
                w = 1 + int(hash01(x, y, seed) * 3)
                cv.rect(ox + x, oy + y, ox + x + w, oy + y + 1, (34, 36, 40))
                x += w + 2
        for i in range(3):
            cv.rect(ox + 7, oy + 8 + i * 7, ox + 7 + 30 - i * 6, oy + 10 + i * 7, (58, 60, 62))
        cv.rect(ox + 6, oy + 32, ox + 24, oy + 34, (120, 40, 36))
    elif tile == STENCIL:
        for i in range(4):
            cv.rect(ox + 8 + i * 13, oy + 16, ox + 16 + i * 13, oy + 20, (60, 62, 58))
            cv.rect(ox + 8 + i * 13, oy + 26, ox + 13 + i * 13, oy + 47, (60, 62, 58))
    elif tile == HEX:
        for y in range(0, s, 16):
            cv.line(ox + 2, oy + y, ox + s - 3, oy + y, (12, 22, 28))
    elif tile == RED:
        for i in range(4):
            cv.rect(ox + 4, oy + 12 + i * 11, ox + s - 5, oy + 13 + i * 11, (96, 20, 20))
    elif tile == BRASS:
        cv.line(ox + 3, oy + 8, ox + s - 4, oy + 5, (128, 98, 50))
        cv.line(ox + 3, oy + 44, ox + s - 4, oy + 48, (132, 102, 54))
    elif tile == ORANGE:
        for i in range(3):
            cv.rect(ox + 4, oy + 10 + i * 16, ox + s - 5, oy + 12 + i * 16, (154, 68, 22))


def paint_orm_tile(cv, tile, seed):
    ox = (tile % TILE_COLS) * TILE_SIZE
    oy = (tile // TILE_COLS) * TILE_SIZE
    rough, metal = TILE_ORM[tile]
    s = TILE_SIZE
    for y in range(s):
        for x in range(s):
            edge = min(x, y, s - 1 - x, s - 1 - y)
            ao = 0.70 + 0.30 * min(1.0, edge / 10.0)
            # low-frequency variation keeps the ORM PNG tiny (long runs)
            n = (hash01(x // 4, y // 4, seed + tile * 13) - 0.5) * 0.08
            r = max(0.0, min(1.0, rough + n))
            m = max(0.0, min(1.0, metal + n * 0.5))
            cv.set(ox + x, oy + y, (ao * 255.0, r * 255.0, m * 255.0))


def build_textures(seed):
    albedo = Canvas(TEX_SIZE, TEX_SIZE)
    orm = Canvas(TEX_SIZE, TEX_SIZE)
    for tile in range(16):
        paint_albedo_tile(albedo, tile, seed)
        paint_orm_tile(orm, tile, seed)
    return albedo, orm


def tile_uv(tile, u, v):
    col = tile % TILE_COLS
    row = tile // TILE_COLS
    ux = (col * TILE_SIZE + TILE_PAD + u * (TILE_SIZE - 2 * TILE_PAD)) / TEX_SIZE
    uy = (row * TILE_SIZE + TILE_PAD + v * (TILE_SIZE - 2 * TILE_PAD)) / TEX_SIZE
    return ux, uy


# ---------------------------------------------------------------------------
# Tiny matrix / mesh helpers
# ---------------------------------------------------------------------------
class Mat(list):
    """Row-major 4x4 matrix that supports `a @ b` composition."""

    def __matmul__(self, other):
        return Mat(mat_mul(self, other))


def mat_identity():
    return Mat([1.0, 0.0, 0.0, 0.0,
                0.0, 1.0, 0.0, 0.0,
                0.0, 0.0, 1.0, 0.0,
                0.0, 0.0, 0.0, 1.0])


def mat_mul(a, b):
    out = [0.0] * 16
    for r in range(4):
        for c in range(4):
            out[r * 4 + c] = sum(a[r * 4 + k] * b[k * 4 + c] for k in range(4))
    return out


def mat_translate(x, y, z):
    m = mat_identity()
    m[3], m[7], m[11] = x, y, z
    return Mat(m)


def mat_scale(sx, sy=None, sz=None):
    if sy is None:
        sy = sz = sx
    m = mat_identity()
    m[0], m[5], m[10] = sx, sy, sz
    return Mat(m)


def mat_rot_x(deg):
    c, s = math.cos(math.radians(deg)), math.sin(math.radians(deg))
    m = mat_identity()
    m[5], m[6], m[9], m[10] = c, -s, s, c
    return Mat(m)


def mat_rot_y(deg):
    c, s = math.cos(math.radians(deg)), math.sin(math.radians(deg))
    m = mat_identity()
    m[0], m[2], m[8], m[10] = c, s, -s, c
    return Mat(m)


def mat_rot_z(deg):
    c, s = math.cos(math.radians(deg)), math.sin(math.radians(deg))
    m = mat_identity()
    m[0], m[1], m[4], m[5] = c, -s, s, c
    return Mat(m)


def mat_basis(x_axis, y_axis, z_axis, origin):
    return Mat([x_axis[0], y_axis[0], z_axis[0], origin[0],
                x_axis[1], y_axis[1], z_axis[1], origin[1],
                x_axis[2], y_axis[2], z_axis[2], origin[2],
                0.0, 0.0, 0.0, 1.0])


def xf_point(m, p):
    x, y, z = p
    return (m[0] * x + m[1] * y + m[2] * z + m[3],
            m[4] * x + m[5] * y + m[6] * z + m[7],
            m[8] * x + m[9] * y + m[10] * z + m[11])


def xf_dir(m, v):
    x, y, z = v
    return (m[0] * x + m[1] * y + m[2] * z,
            m[4] * x + m[5] * y + m[6] * z,
            m[8] * x + m[9] * y + m[10] * z)


def sub(a, b):
    return (a[0] - b[0], a[1] - b[1], a[2] - b[2])


def cross(a, b):
    return (a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0])


def dot(a, b):
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


def norm(v):
    l = math.sqrt(dot(v, v))
    if l < 1e-9:
        return (0.0, 1.0, 0.0)
    return (v[0] / l, v[1] / l, v[2] / l)


class Mesh:
    """Flat-shaded triangle soup; every triangle carries one atlas tile."""

    def __init__(self):
        self.verts = []
        self.normals = []
        self.uvs = []
        self.tris = []  # (i0, i1, i2, tile)

    def _push(self, p, uv, n):
        self.verts.append(p)
        self.uvs.append(uv)
        self.normals.append(n)
        return len(self.verts) - 1

    def tri(self, a, b, c, tile, xf=None, outward=None):
        if xf is not None:
            a, b, c = xf_point(xf, a), xf_point(xf, b), xf_point(xf, c)
        n = norm(cross(sub(b, a), sub(c, a)))
        if outward is not None:
            ow = outward
            if xf is not None:
                ow = xf_dir(xf, ow)
            if dot(n, ow) < 0.0:
                b, c = c, b
                n = norm(cross(sub(b, a), sub(c, a)))
        i0 = self._push(a, tile_uv(tile, 0.0, 0.0), n)
        i1 = self._push(b, tile_uv(tile, 1.0, 0.0), n)
        i2 = self._push(c, tile_uv(tile, 1.0, 1.0), n)
        self.tris.append((i0, i1, i2, tile))

    def quad(self, a, b, c, d, tile, xf=None, outward=None):
        if xf is not None:
            a, b, c, d = (xf_point(xf, p) for p in (a, b, c, d))
        n = norm(cross(sub(b, a), sub(d, a)))
        if outward is not None:
            ow = outward
            if xf is not None:
                ow = xf_dir(xf, ow)
            if dot(n, ow) < 0.0:
                b, d = d, b
                n = norm(cross(sub(b, a), sub(d, a)))
        i0 = self._push(a, tile_uv(tile, 0.0, 0.0), n)
        i1 = self._push(b, tile_uv(tile, 1.0, 0.0), n)
        i2 = self._push(c, tile_uv(tile, 1.0, 1.0), n)
        i3 = self._push(d, tile_uv(tile, 0.0, 1.0), n)
        self.tris.append((i0, i1, i2, tile))
        self.tris.append((i0, i2, i3, tile))

    def chamfer_box(self, center, size, chamfer, tile, edge_tile=None,
                    corner_tile=None, xf=None):
        cx, cy, cz = center
        sx, sy, sz = size
        hx, hy, hz = sx * 0.5, sy * 0.5, sz * 0.5
        ch = max(0.0, min(chamfer, min(hx, hy, hz) * 0.9))
        edge_tile = tile if edge_tile is None else edge_tile
        corner_tile = edge_tile if corner_tile is None else corner_tile
        lo = (cx - hx, cy - hy, cz - hz)
        hi = (cx + hx, cy + hy, cz + hz)
        half = (hx, hy, hz)

        panels = {}
        for axis in range(3):
            for sign in (-1, 1):
                other = [i for i in range(3) if i != axis]
                corners2 = [(sa, sb) for sa in (-1, 1) for sb in (-1, 1)]
                pts = []
                for sa, sb in corners2:
                    p = [0.0, 0.0, 0.0]
                    p[axis] = (hi[axis] if sign > 0 else lo[axis])
                    p[other[0]] = (cx, cy, cz)[other[0]] + sa * (half[other[0]] - ch)
                    p[other[1]] = (cx, cy, cz)[other[1]] + sb * (half[other[1]] - ch)
                    pts.append(tuple(p))
                # outward order for a quad
                order = [pts[0], pts[1], pts[3], pts[2]]
                outward = [0.0, 0.0, 0.0]
                outward[axis] = float(sign)
                self.quad(order[0], order[1], order[2], order[3], tile,
                          xf=xf, outward=tuple(outward))
                panels[(axis, sign)] = pts

        if ch <= 1e-6:
            return

        # 12 chamfer edges
        for axis in range(3):
            for axis_b in range(3):
                if axis_b == axis:
                    continue
                axis_c = 3 - axis - axis_b
                for sa in (-1, 1):
                    for sb in (-1, 1):
                        p = {}
                        for sgn_c in (-1, 1):
                            pa = [0.0, 0.0, 0.0]
                            pa[axis] = (hi[axis] if sa > 0 else lo[axis])
                            pa[axis_b] = (cx, cy, cz)[axis_b] + sb * (half[axis_b] - ch)
                            pa[axis_c] = (cx, cy, cz)[axis_c] + sgn_c * (half[axis_c] - ch)
                            pb = [0.0, 0.0, 0.0]
                            pb[axis] = (cx, cy, cz)[axis] + sa * (half[axis] - ch)
                            pb[axis_b] = (hi[axis_b] if sb > 0 else lo[axis_b])
                            pb[axis_c] = (cx, cy, cz)[axis_c] + sgn_c * (half[axis_c] - ch)
                            p[(sgn_c, 0)] = tuple(pa)
                            p[(sgn_c, 1)] = tuple(pb)
                        a0, a1 = p[(-1, 0)], p[(1, 0)]
                        b1, b0 = p[(1, 1)], p[(-1, 1)]
                        outward = [0.0, 0.0, 0.0]
                        outward[axis] = float(sa)
                        outward[axis_b] = float(sb)
                        self.quad(a0, a1, b1, b0, edge_tile, xf=xf,
                                  outward=tuple(outward))

        # 8 corner triangles
        for sx in (-1, 1):
            for sy in (-1, 1):
                for sz in (-1, 1):
                    px = (cx + sx * hx, cy + sy * (hy - ch), cz + sz * (hz - ch))
                    py = (cx + sx * (hx - ch), cy + sy * hy, cz + sz * (hz - ch))
                    pz = (cx + sx * (hx - ch), cy + sy * (hy - ch), cz + sz * hz)
                    self.tri(px, py, pz, corner_tile, xf=xf,
                             outward=(float(sx), float(sy), float(sz)))

    def box(self, center, size, tile, edge_tile=None, xf=None):
        self.chamfer_box(center, size, 0.0, tile, edge_tile, xf=xf)

    def cylinder(self, center, radius, length, segments, side_tile, cap_tile,
                 xf=None, radius_end=None, cap_front=True, cap_back=True):
        radius_end = radius if radius_end is None else radius_end
        cx, cy, cz = center
        z0, z1 = cz - length * 0.5, cz + length * 0.5
        rings = []
        for i in range(segments):
            a = 2.0 * math.pi * i / segments
            ca, sa = math.cos(a), math.sin(a)
            rings.append(((cx + ca * radius, cy + sa * radius, z0),
                          (cx + ca * radius_end, cy + sa * radius_end, z1),
                          (ca, sa, 0.0)))
        for i in range(segments):
            a0, a1 = rings[i], rings[(i + 1) % segments]
            outward = (a0[2][0] + a1[2][0], a0[2][1] + a1[2][1], 0.0)
            self.quad(a0[0], a0[1], a1[1], a1[0], side_tile, xf=xf, outward=outward)
        if cap_back:
            for i in range(segments):
                a0, a1 = rings[i], rings[(i + 1) % segments]
                self.tri((cx, cy, z0), a1[0], a0[0], cap_tile, xf=xf, outward=(0.0, 0.0, -1.0))
        if cap_front:
            for i in range(segments):
                a0, a1 = rings[i], rings[(i + 1) % segments]
                self.tri((cx, cy, z1), a0[1], a1[1], cap_tile, xf=xf, outward=(0.0, 0.0, 1.0))

    def rounded_plate(self, center, width, depth, thickness, corner, tile_top,
                      tile_side, segments=3):
        cx, cy, cz = center
        hw, hd = width * 0.5, depth * 0.5
        r = min(corner, hw * 0.95, hd * 0.95)
        outline = []
        quadrants = ((1, 1), (-1, 1), (-1, -1), (1, -1))
        for qx, qy in quadrants:
            ccx, ccy = qx * (hw - r), qy * (hd - r)
            base_ang = {(1, 1): 0.0, (-1, 1): math.pi * 0.5,
                        (-1, -1): math.pi, (1, -1): math.pi * 1.5}[(qx, qy)]
            for i in range(segments + 1):
                a = base_ang + (math.pi * 0.5) * i / segments
                outline.append((cx + ccx + math.cos(a) * r, cy, cz + ccy + math.sin(a) * r))
        n = len(outline)
        top_y = cy + thickness * 0.5
        bot_y = cy - thickness * 0.5
        top = [(p[0], top_y, p[2]) for p in outline]
        bot = [(p[0], bot_y, p[2]) for p in outline]
        center_top = (cx, top_y, cz)
        center_bot = (cx, bot_y, cz)
        for i in range(n):
            j = (i + 1) % n
            self.tri(center_top, top[i], top[j], tile_top, outward=(0.0, 1.0, 0.0))
            self.tri(center_bot, bot[j], bot[i], tile_side, outward=(0.0, -1.0, 0.0))
            nx = (outline[i][0] + outline[j][0]) * 0.5 - cx
            nz = (outline[i][2] + outline[j][2]) * 0.5 - cz
            self.quad(bot[i], bot[j], top[j], top[i], tile_side, outward=(nx, 0.0, nz))

    def chain_link(self, center, radius_x, radius_y, tube, segments, tile, xf=None):
        cx, cy, cz = center
        t = tube * 0.5
        rings = []
        for i in range(segments):
            a = 2.0 * math.pi * i / segments
            ca, sa = math.cos(a), math.sin(a)
            px = cx + ca * radius_x
            py = cy + sa * radius_y
            rd = norm((ca / max(radius_x, 1e-6), sa / max(radius_y, 1e-6), 0.0))
            bn = (0.0, 0.0, 1.0)
            rings.append([(px + rd[0] * su * t + bn[0] * sv * t,
                           py + rd[1] * su * t + bn[1] * sv * t,
                           cz + rd[2] * su * t + bn[2] * sv * t)
                          for su, sv in ((1, 1), (-1, 1), (-1, -1), (1, -1))])
        for i in range(segments):
            a, b = rings[i], rings[(i + 1) % segments]
            for k in range(4):
                k2 = (k + 1) % 4
                mid = tuple((a[k][c] + a[k2][c] + b[k][c] + b[k2][c]) * 0.25 for c in range(3))
                outward = (mid[0] - cx, mid[1] - cy, 0.0)
                self.quad(a[k], b[k], b[k2], a[k2], tile, xf=xf, outward=outward)


# ---------------------------------------------------------------------------
# Props
# ---------------------------------------------------------------------------
def build_tech_crate_01():
    m = Mesh()
    m.chamfer_box((0, 0.25, 0), (0.62, 0.39, 0.44), 0.018, GUNMETAL, CHROME)
    m.chamfer_box((0, 0.457, 0), (0.58, 0.024, 0.40), 0.008, GUNMETAL, CHROME)
    for sx in (-1, 1):
        m.box((sx * 0.245, 0.028, 0), (0.05, 0.056, 0.40), RUBBER)
        for sy in (0.115, 0.385):
            for sz in (-1, 1):
                m.box((sx * 0.297, sy, sz * 0.207), (0.036, 0.115, 0.036), CHROME)
    # front hex vent panel + status lights
    m.box((0, 0.255, 0.219), (0.40, 0.21, 0.014), HEX, CHROME)
    for i in range(4):
        m.box((-0.135 + i * 0.09, 0.255, 0.2265), (0.062, 0.14, 0.002), GUNMETAL)
    m.box((-0.06, 0.394, 0.2225), (0.16, 0.020, 0.006), NEON_CYAN)
    m.box((0.075, 0.394, 0.2225), (0.024, 0.020, 0.006), NEON_MAGENTA)
    m.box((-0.215, 0.127, 0.224), (0.19, 0.056, 0.006), HAZARD)
    m.box((0.185, 0.15, 0.224), (0.16, 0.10, 0.006), LABEL)
    m.box((0.185, 0.055, 0.223), (0.13, 0.03, 0.004), STENCIL)
    # top handle
    for sx in (-1, 1):
        m.box((sx * 0.095, 0.485, 0), (0.03, 0.032, 0.044), CHROME)
    m.box((0, 0.50, 0), (0.22, 0.024, 0.032), RUBBER)
    # side vent slats
    for sx in (-1, 1):
        for i in range(3):
            m.box((sx * 0.313, 0.20 + i * 0.045, 0), (0.008, 0.018, 0.17), RUBBER)
    return m


def build_tech_crate_02():
    m = Mesh()
    m.chamfer_box((0, 0.145, 0), (0.42, 0.23, 0.32), 0.014, TEAL, CHROME)
    m.chamfer_box((0, 0.272, 0), (0.39, 0.026, 0.29), 0.008, TEAL, CHROME)
    for sx in (-1, 1):
        m.box((sx * 0.145, 0.017, 0), (0.09, 0.034, 0.22), RUBBER)
    m.box((0, 0.226, 0.158), (0.20, 0.02, 0.012), NEON_MAGENTA)
    m.box((0, 0.226, 0.165), (0.20, 0.006, 0.003), GLASS)
    for sx in (-1, 1):
        m.box((sx * 0.105, 0.222, 0.163), (0.052, 0.048, 0.016), CHROME)
        m.box((sx * 0.105, 0.207, 0.172), (0.03, 0.012, 0.006), ORANGE)
    for i in range(3):
        m.box((0.213, 0.085 + i * 0.052, -0.02), (0.028, 0.03, 0.06), BRASS)
        m.box((0.228, 0.085 + i * 0.052, -0.02), (0.008, 0.016, 0.036), RUBBER)
    m.box((0, 0.2865, -0.04), (0.14, 0.004, 0.09), LABEL)
    m.box((0.075, 0.2865, -0.03), (0.07, 0.004, 0.05), STENCIL)
    m.box((-0.16, 0.083, 0.158), (0.075, 0.052, 0.008), HAZARD)
    for sx in (-1, 1):
        m.box((sx * 0.19, 0.145, -0.155), (0.03, 0.09, 0.014), CHROME)
    return m


def build_intel_crate_01():
    m = Mesh()
    m.chamfer_box((0, 0.071, 0), (0.46, 0.11, 0.34), 0.012, OLIVE, CHROME)
    m.chamfer_box((0, 0.143, 0), (0.41, 0.036, 0.30), 0.008, OLIVE, CHROME)
    m.box((0, 0.121, 0), (0.468, 0.014, 0.348), CHROME)
    m.box((0, 0.118, 0.1755), (0.36, 0.008, 0.005), NEON_CYAN)
    for sx in (-1, 1):
        m.box((sx * 0.062, 0.170, 0), (0.032, 0.020, 0.03), CHROME)
        m.box((sx * 0.155, 0.113, 0.172), (0.056, 0.046, 0.014), CHROME)
        m.box((sx * 0.155, 0.098, 0.180), (0.034, 0.012, 0.006), ORANGE)
        m.box((sx * 0.125, 0.113, -0.172), (0.062, 0.036, 0.012), CHROME)
    m.box((0, 0.184, 0), (0.17, 0.018, 0.028), CHROME)
    m.box((0, 0.189, 0), (0.10, 0.012, 0.020), RUBBER)
    m.box((-0.03, 0.075, 0.172), (0.185, 0.072, 0.006), LABEL)
    m.box((0.135, 0.075, 0.172), (0.095, 0.06, 0.006), STENCIL)
    for sx in (-1, 1):
        m.box((sx * 0.16, 0.008, 0.10), (0.06, 0.016, 0.05), RUBBER)
        m.box((sx * 0.16, 0.008, -0.10), (0.06, 0.016, 0.05), RUBBER)
        m.box((sx * 0.20, 0.045, -0.175), (0.03, 0.05, 0.012), BRASS)
    return m


def build_dogtag_01():
    m = Mesh()
    loop_r = 0.058
    links = 16
    for i in range(links):
        a = 2.0 * math.pi * i / links
        cx, cz = math.cos(a) * loop_r, math.sin(a) * loop_r
        tangent = (-math.sin(a), 0.0, math.cos(a))
        radial = (math.cos(a), 0.0, math.sin(a))
        up = (0.0, 1.0, 0.0)
        if i % 2 == 0:
            xf = mat_basis(tangent, radial, up, (cx, 0.005, cz))
            m.chain_link((0, 0, 0), 0.0125, 0.0075, 0.0022, 6, BRASS, xf=xf)
        else:
            xf = mat_basis(tangent, up, (-radial[0], 0.0, -radial[2]), (cx, 0.006, cz))
            m.chain_link((0, 0, 0), 0.0125, 0.0095, 0.0022, 6, BRASS, xf=xf)
    # clasp ring at the front of the loop
    m.chain_link((0, 0, 0), 0.0065, 0.0055, 0.0024, 8, CHROME,
                 xf=mat_translate(0, 0.006, loop_r) @ mat_rot_x(90.0))
    # two stamped tags lying flat, one slightly rotated
    m.rounded_plate((0.014, 0.0045, loop_r + 0.044), 0.054, 0.028, 0.0026, 0.008,
                    BRASS, BRASS)
    m.rounded_plate((-0.014, 0.0080, loop_r + 0.031), 0.052, 0.027, 0.0026, 0.008,
                    BRASS, BRASS)
    xf = mat_translate(-0.014, 0.0096, loop_r + 0.031) @ mat_rot_y(-22.0)
    m.box((0, 0, 0), (0.032, 0.0012, 0.010), LABEL, xf=xf)
    xf2 = mat_translate(0.014, 0.0062, loop_r + 0.044) @ mat_rot_y(7.0)
    m.box((0, 0, 0), (0.034, 0.0012, 0.005), STENCIL, xf=xf2)
    m.box((0, 0, 0), (0.026, 0.0012, 0.0035), RED,
          xf=mat_translate(0.014, 0.0066, loop_r + 0.054) @ mat_rot_y(7.0))
    # small link joining tags to the loop
    m.chain_link((0, 0, 0), 0.0075, 0.005, 0.0022, 6, BRASS,
                 xf=mat_translate(0, 0.0055, loop_r + 0.016) @ mat_rot_x(90.0))
    m.chain_link((0, 0, 0), 0.0070, 0.005, 0.0022, 6, BRASS,
                 xf=mat_translate(0, 0.0055, loop_r + 0.028) @ mat_rot_x(90.0))
    return m


def build_weapon_mod_suppressor():
    m = Mesh()
    xf = mat_translate(0, 0.0235, 0) @ mat_rot_y(90.0)
    m.cylinder((0, 0, 0), 0.021, 0.20, 14, GUNMETAL, RUBBER, xf=xf)
    for zz in (-0.088, -0.052, 0.052, 0.088):
        m.cylinder((0, 0, zz), 0.0235, 0.010, 14, CHROME, CHROME, xf=xf)
    m.cylinder((0, 0, 0.101), 0.0225, 0.012, 14, CHROME, GLASS, xf=xf)
    m.cylinder((0, 0, -0.104), 0.0155, 0.016, 12, CHROME, RUBBER, xf=xf)
    m.box((0, 0.0448, 0), (0.08, 0.002, 0.016), HAZARD)
    m.box((-0.03, 0.0458, 0.024), (0.04, 0.002, 0.008), STENCIL)
    return m


def build_weapon_mod_scope():
    m = Mesh()
    xf = mat_translate(0, 0.036, 0) @ mat_rot_y(90.0)
    m.cylinder((0, 0, 0), 0.0165, 0.15, 14, GUNMETAL, RUBBER, xf=xf)
    m.cylinder((0, 0, 0.082), 0.0245, 0.036, 14, GUNMETAL, GLASS, xf=xf)
    m.cylinder((0, 0, 0.101), 0.0245, 0.006, 14, CHROME, GLASS, xf=xf)
    m.cylinder((0, 0, -0.082), 0.020, 0.03, 14, GUNMETAL, GLASS, xf=xf)
    m.cylinder((0, 0, -0.10), 0.0205, 0.012, 14, CHROME, RUBBER, xf=xf)
    # elevation turret + windage knob
    m.cylinder((0, 0, 0), 0.011, 0.026, 12, CHROME, RUBBER,
               xf=mat_translate(0, 0.053, 0) @ mat_rot_x(90.0))
    m.cylinder((0, 0, 0), 0.009, 0.024, 12, CHROME, RUBBER,
               xf=mat_translate(0.024, 0.036, 0) @ mat_rot_y(90.0))
    for xx in (-0.045, 0.045):
        m.box((xx, 0.020, 0), (0.026, 0.020, 0.03), CHROME)
        m.box((xx, 0.006, 0), (0.034, 0.012, 0.038), GUNMETAL)
        m.box((xx, 0.010, 0.028), (0.010, 0.012, 0.010), ORANGE)
    return m


def build_weapon_mod_extmag():
    m = Mesh()
    m.chamfer_box((0, 0.095, 0), (0.070, 0.135, 0.036), 0.006, GUNMETAL, CHROME)
    m.chamfer_box((0, 0.175, 0), (0.058, 0.038, 0.032), 0.004, GUNMETAL, CHROME)
    m.chamfer_box((0, 0.020, 0), (0.084, 0.028, 0.044), 0.005, ORANGE, CHROME)
    for i in range(3):
        m.box((0, 0.055 + i * 0.045, 0.019), (0.062, 0.016, 0.004), CHROME)
        m.box((0, 0.055 + i * 0.045, -0.019), (0.062, 0.016, 0.004), CHROME)
    for i in range(4):
        m.box((0.0365, 0.055 + i * 0.033, 0), (0.006, 0.017, 0.014), RUBBER)
    m.box((0, 0.196, 0), (0.046, 0.014, 0.028), CHROME)
    m.box((0, 0.205, 0), (0.034, 0.010, 0.020), RUBBER)
    m.box((0, 0.145, 0.019), (0.036, 0.032, 0.003), STENCIL)
    return m


def build_weapon_mod_laser():
    m = Mesh()
    m.chamfer_box((0, 0.045, 0), (0.072, 0.034, 0.034), 0.005, GUNMETAL, CHROME)
    m.chamfer_box((0, 0.014, 0), (0.052, 0.028, 0.030), 0.004, GUNMETAL, CHROME)
    m.box((0, 0.003, 0.011), (0.046, 0.005, 0.008), CHROME)
    m.box((0, 0.003, -0.011), (0.046, 0.005, 0.008), CHROME)
    xf = mat_translate(0, 0.045, 0) @ mat_rot_y(90.0)
    m.cylinder((0, 0, 0), 0.012, 0.016, 12, CHROME, GLASS,
               xf=xf @ mat_translate(0, 0, 0.040))
    m.cylinder((0, 0, 0), 0.0125, 0.003, 12, NEON_CYAN, NEON_CYAN,
               xf=xf @ mat_translate(0, 0, 0.045))
    m.cylinder((0, 0, 0), 0.006, 0.002, 12, RED, GLASS,
               xf=xf @ mat_translate(0, 0, 0.0475))
    m.cylinder((0, 0, 0), 0.0075, 0.013, 12, RUBBER, ORANGE,
               xf=mat_translate(0, 0.0685, 0) @ mat_rot_x(90.0))
    m.box((-0.024, 0.045, -0.017), (0.024, 0.02, 0.004), RUBBER)
    m.box((0.026, 0.062, 0.0), (0.014, 0.006, 0.016), TEAL)
    m.box((0, 0.045, 0.0175), (0.034, 0.011, 0.003), LABEL)
    m.box((-0.037, 0.045, 0.0), (0.004, 0.014, 0.018), ORANGE)
    return m


def build_weapon_mod_compensator():
    m = Mesh()
    xf = mat_translate(0, 0.024, 0) @ mat_rot_y(90.0)
    m.cylinder((0, 0, 0), 0.021, 0.070, 12, GUNMETAL, RUBBER, xf=xf)
    m.cylinder((0, 0, -0.041), 0.0225, 0.014, 12, CHROME, RUBBER, xf=xf)
    for i in range(3):
        m.cylinder((0, 0, -0.018 + i * 0.020), 0.0220, 0.006, 12, RUBBER, RUBBER, xf=xf)
    m.cylinder((0, 0, 0.038), 0.0225, 0.008, 12, CHROME, RUBBER, xf=xf)
    return m


ITEMS = [
    {
        "id": "tech_crate_01",
        "category": "loot_container",
        "label": "Tech Crate Mk1 (server case)",
        "builder": build_tech_crate_01,
        "target_extent": 0.62,
        "seed": 11,
        "notes": "Rarity-tier tech loot box: hex-vent front, cyan status bar, hazard band.",
    },
    {
        "id": "tech_crate_02",
        "category": "loot_container",
        "label": "Tech Crate Mk2 (data shard case)",
        "builder": build_tech_crate_02,
        "target_extent": 0.42,
        "seed": 23,
        "notes": "Smaller jade-painted case with magenta charge strip and brass data ports.",
    },
    {
        "id": "intel_crate_01",
        "category": "loot_container",
        "label": "Intel Case (diplomatic briefcase)",
        "builder": build_intel_crate_01,
        "target_extent": 0.46,
        "seed": 37,
        "notes": "Olive intel briefcase, chrome rim, cyan seal strip, stencil + barcode label.",
    },
    {
        "id": "dogtag_01",
        "category": "loot_container",
        "label": "Dogtags (pair on chain)",
        "builder": build_dogtag_01,
        "target_extent": 0.13,
        "seed": 41,
        "notes": "Two stamped brass tags on a 12-link chain lying flat, red stripe + label plate.",
    },
    {
        "id": "weapon_mod_suppressor",
        "category": "weapon_mod",
        "label": "Suppressor",
        "builder": build_weapon_mod_suppressor,
        "target_extent": 0.22,
        "seed": 53,
        "notes": "Cylindrical suppressor with chrome end rings and knurled collar.",
    },
    {
        "id": "weapon_mod_scope",
        "category": "weapon_mod",
        "label": "4x Optic",
        "builder": build_weapon_mod_scope,
        "target_extent": 0.21,
        "seed": 67,
        "notes": "Tube scope with objective bell, turret, and two rail mounts.",
    },
    {
        "id": "weapon_mod_extmag",
        "category": "weapon_mod",
        "label": "Extended Magazine",
        "builder": build_weapon_mod_extmag,
        "target_extent": 0.21,
        "seed": 79,
        "notes": "Tapered box magazine with witness holes and orange baseplate.",
    },
    {
        "id": "weapon_mod_laser",
        "category": "weapon_mod",
        "label": "Laser / Illuminator Module",
        "builder": build_weapon_mod_laser,
        "target_extent": 0.12,
        "seed": 83,
        "notes": "Rail-mounted laser box with glass emitter and toggle switch.",
    },
    {
        "id": "weapon_mod_compensator",
        "category": "weapon_mod",
        "label": "Muzzle Compensator",
        "builder": build_weapon_mod_compensator,
        "target_extent": 0.12,
        "seed": 97,
        "notes": "Short compensator with three port bands and crown prongs.",
    },
]


# ---------------------------------------------------------------------------
# GLB writing
# ---------------------------------------------------------------------------
def align4(buf):
    while len(buf) % 4:
        buf.append(0)


def append_bytes(binary, data):
    align4(binary)
    offset = len(binary)
    binary.extend(data)
    return offset, len(data)


def write_glb(path, mesh, name, albedo_png, orm_png, category):
    # Normalise pivot: bottom-centre at origin, keep real-world metres.
    xs = [v[0] for v in mesh.verts]
    ys = [v[1] for v in mesh.verts]
    zs = [v[2] for v in mesh.verts]
    cx = (min(xs) + max(xs)) * 0.5
    cy = min(ys)
    cz = (min(zs) + max(zs)) * 0.5
    verts = [(v[0] - cx, v[1] - cy, v[2] - cz) for v in mesh.verts]
    bmin = [min(v[i] for v in verts) for i in range(3)]
    bmax = [max(v[i] for v in verts) for i in range(3)]

    binary = bytearray()
    pos_bytes = b"".join(struct.pack("<3f", *v) for v in verts)
    nrm_bytes = b"".join(struct.pack("<3f", *n) for n in mesh.normals)
    uv_bytes = b"".join(struct.pack("<2f", *uv) for uv in mesh.uvs)
    idx_bytes = b"".join(struct.pack("<H", i) for tri in mesh.tris for i in tri[:3])
    idx_count = len(mesh.tris) * 3

    pos_off, pos_len = append_bytes(binary, pos_bytes)
    nrm_off, nrm_len = append_bytes(binary, nrm_bytes)
    uv_off, uv_len = append_bytes(binary, uv_bytes)
    idx_off, idx_len = append_bytes(binary, idx_bytes)
    alb_off, alb_len = append_bytes(binary, albedo_png)
    orm_off, orm_len = append_bytes(binary, orm_png)
    align4(binary)

    accessors = [
        {"bufferView": 0, "byteOffset": 0, "componentType": 5126,
         "count": len(verts), "type": "VEC3", "min": bmin, "max": bmax},
        {"bufferView": 1, "byteOffset": 0, "componentType": 5126,
         "count": len(verts), "type": "VEC3"},
        {"bufferView": 2, "byteOffset": 0, "componentType": 5126,
         "count": len(verts), "type": "VEC2"},
        {"bufferView": 3, "byteOffset": 0, "componentType": 5123,
         "count": idx_count, "type": "SCALAR"},
    ]
    buffer_views = [
        {"buffer": 0, "byteOffset": pos_off, "byteLength": pos_len, "target": 34962},
        {"buffer": 0, "byteOffset": nrm_off, "byteLength": nrm_len, "target": 34962},
        {"buffer": 0, "byteOffset": uv_off, "byteLength": uv_len, "target": 34962},
        {"buffer": 0, "byteOffset": idx_off, "byteLength": idx_len, "target": 34963},
        {"buffer": 0, "byteOffset": alb_off, "byteLength": alb_len},
        {"buffer": 0, "byteOffset": orm_off, "byteLength": orm_len},
    ]

    doc = {
        "asset": {
            "version": "2.0",
            "generator": "GTCSA loot generator (tools/gen_loot_props.py)",
            "copyright": "(CC0-1.0) GTCSA team",
        },
        "scene": 0,
        "scenes": [{"name": name, "nodes": [0]}],
        "nodes": [{"name": name, "mesh": 0}],
        "meshes": [{
            "name": name,
            "primitives": [{
                "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2},
                "indices": 3,
                "material": 0,
                "mode": 4,
            }],
        }],
        "materials": [{
            "name": name,
            "pbrMetallicRoughness": {
                "baseColorFactor": [1.0, 1.0, 1.0, 1.0],
                "baseColorTexture": {"index": 0},
                "metallicFactor": 1.0,
                "roughnessFactor": 1.0,
                "metallicRoughnessTexture": {"index": 1},
            },
            "doubleSided": False,
            "extras": {"license": LICENSE, "author": AUTHOR, "source": "procedural"},
        }],
        "textures": [{"sampler": 0, "source": 0}, {"sampler": 0, "source": 1}],
        "samplers": [{
            "magFilter": 9729, "minFilter": 9987,
            "wrapS": 33071, "wrapT": 33071,
        }],
        "images": [
            {"bufferView": 4, "mimeType": "image/png", "name": "albedo"},
            {"bufferView": 5, "mimeType": "image/png", "name": "orm"},
        ],
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": [{"byteLength": len(binary)}],
        "extras": {
            "license": LICENSE,
            "author": AUTHOR,
            "category": category,
            "atlasTiles": {str(k): v for k, v in TILE_NAMES.items()},
        },
    }

    json_bytes = bytearray(json.dumps(doc, separators=(",", ":")).encode("utf-8"))
    while len(json_bytes) % 4:
        json_bytes.append(0x20)
    total = 12 + 8 + len(json_bytes) + 8 + len(binary)
    out = bytearray()
    out.extend(struct.pack("<III", 0x46546C67, 2, total))
    out.extend(struct.pack("<II", len(json_bytes), 0x4E4F534A))
    out.extend(json_bytes)
    out.extend(struct.pack("<II", len(binary), 0x004E4942))
    out.extend(binary)
    with open(path, "wb") as handle:
        handle.write(out)
    tris = len(mesh.tris)
    return {
        "bytes": len(out),
        "vertices": len(verts),
        "triangles": tris,
        "bbox": [round(bmax[i] - bmin[i], 4) for i in range(3)],
    }


# ---------------------------------------------------------------------------
# CPU preview (no GPU in CI): orthographic 3/4 render of the generated mesh
# ---------------------------------------------------------------------------
def render_item(mesh, albedo, size):
    ss = 2
    w = h = size * ss
    color = bytearray(w * h * 3)
    zbuf = [-1e9] * (w * h)
    # background gradient
    for y in range(h):
        t = y / (h - 1)
        bg = (24 + int(18 * t), 26 + int(20 * t), 32 + int(24 * t))
        for x in range(w):
            i = (y * w + x) * 3
            color[i], color[i + 1], color[i + 2] = bg

    az, el = math.radians(38.0), math.radians(24.0)
    view = (math.cos(el) * math.sin(az), math.sin(el), math.cos(el) * math.cos(az))
    right = norm(cross((0.0, 1.0, 0.0), view))
    up = cross(view, right)
    cx = (min(v[0] for v in mesh.verts) + max(v[0] for v in mesh.verts)) * 0.5
    cy = (min(v[1] for v in mesh.verts) + max(v[1] for v in mesh.verts)) * 0.5
    cz = (min(v[2] for v in mesh.verts) + max(v[2] for v in mesh.verts)) * 0.5
    center = (cx, cy, cz)

    proj = []
    for p in mesh.verts:
        d = sub(p, center)
        proj.append((dot(d, right), dot(d, up), dot(d, view)))
    span = max(max(abs(p[0]) for p in proj), max(abs(p[1]) for p in proj)) * 2.0
    scale = (w * 0.80) / max(span, 1e-6)

    light = norm((-0.42, 0.80, 0.52))
    tri_list = []
    for i0, i1, i2, tile in mesh.tris:
        tri_list.append((i0, i1, i2, tile))

    for i0, i1, i2, tile in tri_list:
        pa, pb, pc = mesh.verts[i0], mesh.verts[i1], mesh.verts[i2]
        n = norm(cross(sub(pb, pa), sub(pc, pa)))
        facing = dot(n, view)
        if facing <= 0.0:
            continue
        lam = max(0.0, dot(n, light))
        sky = 0.5 + 0.5 * n[1]
        hv = norm((light[0] + view[0], light[1] + view[1], light[2] + view[2]))
        spec = max(0.0, dot(n, hv)) ** 24 * 0.35
        light_col = 0.38 + 0.55 * lam + 0.16 * sky

        p0, p1, p2 = proj[i0], proj[i1], proj[i2]
        uv0, uv1, uv2 = mesh.uvs[i0], mesh.uvs[i1], mesh.uvs[i2]
        sx0 = w * 0.5 + p0[0] * scale
        sy0 = h * 0.5 - p0[1] * scale
        sx1 = w * 0.5 + p1[0] * scale
        sy1 = h * 0.5 - p1[1] * scale
        sx2 = w * 0.5 + p2[0] * scale
        sy2 = h * 0.5 - p2[1] * scale
        minx = max(0, int(min(sx0, sx1, sx2)))
        maxx = min(w - 1, int(max(sx0, sx1, sx2)) + 1)
        miny = max(0, int(min(sy0, sy1, sy2)))
        maxy = min(h - 1, int(max(sy0, sy1, sy2)) + 1)
        area = (sx1 - sx0) * (sy2 - sy0) - (sx2 - sx0) * (sy1 - sy0)
        if abs(area) < 1e-9:
            continue
        inv = 1.0 / area
        for py in range(miny, maxy + 1):
            for px in range(minx, maxx + 1):
                x = px + 0.5
                y = py + 0.5
                w0 = ((sx1 - x) * (sy2 - y) - (sx2 - x) * (sy1 - y)) * inv
                w1 = ((sx2 - x) * (sy0 - y) - (sx0 - x) * (sy2 - y)) * inv
                w2 = 1.0 - w0 - w1
                if w0 < 0 or w1 < 0 or w2 < 0:
                    continue
                z = p0[2] * w0 + p1[2] * w1 + p2[2] * w2
                idx = py * w + px
                if z <= zbuf[idx]:
                    continue
                zbuf[idx] = z
                u = uv0[0] * w0 + uv1[0] * w1 + uv2[0] * w2
                v = uv0[1] * w0 + uv1[1] * w1 + uv2[1] * w2
                tx = min(TEX_SIZE - 1, max(0, int(u * TEX_SIZE)))
                ty = min(TEX_SIZE - 1, max(0, int(v * TEX_SIZE)))
                alb = albedo.get(tx, ty)
                i = idx * 3
                color[i] = clamp8(alb[0] * light_col + spec * 255.0)
                color[i + 1] = clamp8(alb[1] * light_col + spec * 255.0)
                color[i + 2] = clamp8(alb[2] * light_col + spec * 255.0)

    out = Canvas(size, size)
    for y in range(size):
        for x in range(size):
            r = g = b = 0
            for oy in range(ss):
                for ox in range(ss):
                    i = ((y * ss + oy) * w + (x * ss + ox)) * 3
                    r += color[i]
                    g += color[i + 1]
                    b += color[i + 2]
            n = ss * ss
            out.set(x, y, (r / n, g / n, b / n))
    return out


def build_contact_sheet(previews, cell=320, gap=10):
    cols = 3
    rows = (len(previews) + cols - 1) // cols
    sheet = Canvas(cols * cell + (cols + 1) * gap, rows * cell + (rows + 1) * gap)
    for i in range(sheet.w * sheet.h):
        sheet.data[i * 4] = 16
        sheet.data[i * 4 + 1] = 17
        sheet.data[i * 4 + 2] = 21
    for i, img in enumerate(previews):
        ox = gap + (i % cols) * (cell + gap)
        oy = gap + (i // cols) * (cell + gap)
        for y in range(cell):
            for x in range(cell):
                sheet.set(ox + x, oy + y, img.get(x, y))
    return sheet


# ---------------------------------------------------------------------------
def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", default=OUT_DIR)
    parser.add_argument("--preview", default=None,
                        help="directory for CPU preview PNGs (not committed)")
    args = parser.parse_args()

    os.makedirs(args.out, exist_ok=True)
    manifest = {
        "version": "v0.2.1",
        "generated_by": "tools/gen_loot_props.py",
        "license": LICENSE,
        "author": AUTHOR,
        "atlas": {
            "size": [TEX_SIZE, TEX_SIZE],
            "tiles": {str(k): v for k, v in TILE_NAMES.items()},
            "albedo": "albedo.png (sRGB)",
            "orm": "rough.png (linear, R=AO G=roughness B=metallic)",
        },
        "pipeline": {
            "geometry": "assets/models/loot/<id>/<id>.glb (1 mesh / 1 primitive / 1 material)",
            "material_dir": "assets/models/loot/<id>/ (albedo.png + rough.png for PbrMaterial::from_dir_or_solid)",
            "engine_load": "gltf::import -> GpuMesh::load_gltf_cpu / load_gltf_prefab",
            "units": "metres, +Y up, front +Z, pivot bottom-centre",
        },
        "preview": "loot_contact_sheet.png (CPU reference render, regenerate with --preview)",
        "items": [],
    }

    previews = []
    for spec in ITEMS:
        item_dir = os.path.join(args.out, spec["id"])
        os.makedirs(item_dir, exist_ok=True)
        mesh = spec["builder"]()
        albedo, orm = build_textures(spec["seed"])
        albedo_png = albedo.to_png(0xF8)
        orm_png = orm.to_png(0xF8)
        glb_path = os.path.join(item_dir, spec["id"] + ".glb")
        stats = write_glb(glb_path, mesh, spec["id"], albedo_png, orm_png,
                          spec["category"])
        with open(os.path.join(item_dir, "albedo.png"), "wb") as handle:
            handle.write(albedo_png)
        with open(os.path.join(item_dir, "rough.png"), "wb") as handle:
            handle.write(orm_png)

        entry = {
            "id": spec["id"],
            "label": spec["label"],
            "category": spec["category"],
            "glb": os.path.relpath(glb_path, ROOT).replace(os.sep, "/"),
            "material_dir": os.path.relpath(item_dir, ROOT).replace(os.sep, "/"),
            "target_extent_m": spec["target_extent"],
            "mesh_count": 1,
            "primitive_count": 1,
            "material_count": 1,
            "draw_calls": 1,
            "vertices": stats["vertices"],
            "triangles": stats["triangles"],
            "bbox_m": stats["bbox"],
            "glb_bytes": stats["bytes"],
            "albedo_bytes": len(albedo_png),
            "orm_bytes": len(orm_png),
            "texture_size": [TEX_SIZE, TEX_SIZE],
            "license": LICENSE,
            "source": "procedural, tools/gen_loot_props.py (self-authored)",
            "notes": spec["notes"],
        }
        manifest["items"].append(entry)
        print(f"[loot] {spec['id']:<26} tris={stats['triangles']:<5} "
              f"verts={stats['vertices']:<5} glb={stats['bytes'] / 1024:6.1f}KB "
              f"tex={(len(albedo_png) + len(orm_png)) / 1024:5.1f}KB "
              f"bbox={stats['bbox']}")

        if args.preview:
            previews.append(render_item(mesh, albedo, 320))

    manifest_path = os.path.join(args.out, "loot_manifest.json")
    with open(manifest_path, "w", encoding="utf-8") as handle:
        json.dump(manifest, handle, indent=2)
        handle.write("\n")

    total = sum(i["glb_bytes"] + i["albedo_bytes"] + i["orm_bytes"]
                for i in manifest["items"])
    print(f"[loot] {len(manifest['items'])} items, total {total / 1024:.1f}KB, "
          f"manifest={os.path.relpath(manifest_path, ROOT)}")

    if args.preview and previews:
        os.makedirs(args.preview, exist_ok=True)
        sheet = build_contact_sheet(previews)
        path = os.path.join(args.preview, "loot_contact_sheet.png")
        with open(path, "wb") as handle:
            handle.write(sheet.to_png())
        print(f"[loot] preview -> {path}")


if __name__ == "__main__":
    main()
