#!/usr/bin/env python3
"""Generate the procedural Chongqing texture families the CC0 packs lack.

The 解放碑 slice needs surfaces no CC0 family in
`map_sources/chongqing/textures` covers: the granite paving, the terracotta
ring around the monument, the planted band, the monument limestone, the Apple
Store glass and metal, the LED media walls, the tree bark/foliage and the white
lamp enamel. Everything is generated from fixed seeds, so the output is
reproducible and carries no external licence. Each family ships the same PBR
pack layout as the committed CC0 families:

    <family>/albedo.jpg      albedo_low.jpg
    <family>/normal.jpg      normal_low.jpg
    <family>/rough.jpg       rough_low.jpg

`cq_apple_glass` is the one exception: its albedo is `albedo.png`, because the
glass opacity lives in the albedo alpha channel (the PBR shader cuts out
anything below 0.45 and blends by the alpha of the survivor).

The script also writes `procedural_manifest.json` next to the families: unlike
the CC0 photo packs in `map_sources/chongqing/textures/textures_manifest.json`,
these have no upstream URL, so the manifest records the generator, the licence
dedication and a SHA-256 per shipped file.
"""

from __future__ import annotations

import hashlib
import json
import math
import random
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parent.parent
TEX_ROOT = ROOT / "assets" / "maps" / "chongqing_cbd" / "textures"
SEED = 20261219
SIZE = 512
PROP_SIZE = 256
# v0.2.12 paper-leaf atlas: four species rows x four cutout variants, one
# square RGBA cell each. The Rust card mesh maps a cell to one folded plane, so
# the grid and gutter are duplicated in `foliage_cq` and checked by a test.
LEAF_ATLAS_SIZE = 1024
LEAF_GRID = 4
LEAF_CELL = LEAF_ATLAS_SIZE // LEAF_GRID
LEAF_GUTTER = 10

PROC_FAMILIES = [
    "cq_plaza_granite",
    "cq_plaza_terracotta",
    "cq_monument_stone",
    "cq_apple_glass",
    "cq_apple_metal",
    "cq_led_cyan",
    "cq_led_amber",
    "cq_led_red",
    "cq_tree_bark",
    "cq_tree_foliage",
    "cq_tree_foliage_broad",
    "cq_leaf_atlas",
    "cq_plaza_hedge",
    "cq_planter_stone",
    "cq_lamp_enamel",
    "cq_glass_tower_teal",
    "cq_glass_tower_bronze",
    "cq_podium_facets",
    "cq_metal_column",
    "cq_monument_band",
    "cq_monument_dome",
    "cq_monument_spike",
]


def clamp8(value: float) -> int:
    return max(0, min(255, int(value)))


def write_normal(height: list[float], size: int, strength: float = 2.0) -> Image.Image:
    """Sobel height -> tangent-space normal map (OpenGL +Y green)."""
    image = Image.new("RGB", (size, size))
    pixels = image.load()
    for y in range(size):
        for x in range(size):
            xm = height[y * size + ((x - 1) % size)]
            xp = height[y * size + ((x + 1) % size)]
            ym = height[((y - 1) % size) * size + x]
            yp = height[((y + 1) % size) * size + x]
            dx = (xp - xm) * strength
            dy = (yp - ym) * strength
            length = math.sqrt(dx * dx + dy * dy + 1.0)
            nx = (-dx / length) * 0.5 + 0.5
            ny = (dy / length) * 0.5 + 0.5
            nz = (1.0 / length) * 0.5 + 0.5
            pixels[x, y] = (clamp8(nx * 255.0), clamp8(ny * 255.0), clamp8(nz * 255.0))
    return image


def write_arm(
    size: int,
    rough: float,
    metal: float,
    rough_noise: float = 0.0,
    seed: int = 0,
) -> Image.Image:
    rng = random.Random(seed)
    image = Image.new("RGB", (size, size))
    pixels = image.load()
    for y in range(size):
        for x in range(size):
            r = rough + (rng.uniform(-rough_noise, rough_noise) if rough_noise else 0.0)
            pixels[x, y] = (255, clamp8(max(0.04, min(1.0, r)) * 255.0), clamp8(metal * 255.0))
    return image


def save_family(
    name: str,
    albedo: Image.Image,
    normal: Image.Image,
    arm: Image.Image,
    albedo_ext: str = "jpg",
) -> None:
    out = TEX_ROOT / name
    out.mkdir(parents=True, exist_ok=True)
    if albedo_ext == "png":
        # Drop a stale jpg so the loader cannot pick the opaque version first.
        out.joinpath("albedo.jpg").unlink(missing_ok=True)
        albedo.save(out / "albedo.png")
        albedo.resize((128, 128), Image.Resampling.LANCZOS).save(
            out / "albedo_low.png"
        )
        albedo.convert("RGB").resize((128, 128), Image.Resampling.LANCZOS).save(
            out / "albedo_low.jpg", quality=90
        )
    else:
        out.joinpath("albedo.png").unlink(missing_ok=True)
        albedo.save(out / "albedo.jpg", quality=92)
        albedo.resize((128, 128), Image.Resampling.LANCZOS).save(
            out / "albedo_low.jpg", quality=90
        )
    normal.save(out / "normal.jpg", quality=95)
    normal.resize((128, 128), Image.Resampling.LANCZOS).save(
        out / "normal_low.jpg", quality=95
    )
    arm.save(out / "rough.jpg", quality=95)
    arm.resize((128, 128), Image.Resampling.LANCZOS).save(
        out / "rough_low.jpg", quality=95
    )


# ---------------------------------------------------------------------------
# One family per surface the slice draws
# ---------------------------------------------------------------------------


def mineral_field(size: int, cells: int, rng: random.Random) -> Image.Image:
    """Wrap the interpolation neighbourhood across both tile boundaries."""
    grid = Image.new("L", (cells, cells))
    grid.putdata([rng.randrange(256) for _ in range(cells * cells)])
    wrapped = Image.new("L", (3 * cells, 3 * cells))
    for row in range(3):
        for col in range(3):
            wrapped.paste(grid, (col * cells, row * cells))
    return wrapped.resize(
        (size, size), Image.Resampling.BICUBIC, box=(cells, cells, 2 * cells, 2 * cells)
    )


def stone_tile(name: str, seed: int, slabs: int, base: tuple[int, int, int]) -> None:
    """Correlate mineral colour, grain relief, joint occlusion and polish."""
    rng = random.Random(seed)
    size = SIZE
    slab = size // slabs
    granite_floor = slabs > 1
    tones = [rng.uniform(-10, 10) for _ in range(slabs * slabs)]
    fields = [mineral_field(size, cells, rng) for cells in (6, 24, 128)]
    cloud, fleck, crystal = [field.load() for field in fields]
    image = Image.new("RGB", (size, size))
    arm = Image.new("RGB", (size, size))
    pixels, surface = image.load(), arm.load()
    height = []
    for y in range(size):
        row, v = divmod(y, slab)
        for x in range(size):
            col, u = divmod(x, slab)
            edge = min(u, v, slab - 1 - u, slab - 1 - v)
            joint = max(0.0, 1.0 - edge / 2.5) ** 2
            grain = rng.gauss(0, 1)
            mineral = (cloud[x, y] - 128) / 128
            spots = (fleck[x, y] - 128) / 128
            grit = (crystal[x, y] - 128) / 128
            if granite_floor:
                # Dark mica clusters and pale quartz in a cooler matrix.
                variation = tones[row * slabs + col] + 6 * mineral + 8 * spots
                relief = 12 * grit + 10 * grain - 38 * max(0, -grit - 0.4)
                polish = 172 + 12 * mineral
            else:
                # Thin, broken calcite seams along warped bedding planes.
                phase = math.tau * (3 * y + x) / size + 2 * mineral + 0.45 * spots
                vein = max(0.0, 1 - 9 * abs(math.sin(phase))) * (1 + spots)
                variation = 9 * mineral + 5 * spots - 12 * vein
                relief = 4 * grit + 4 * grain
                polish = 163 + 8 * spots
            shade = variation + relief - joint * 48
            pixels[x, y] = tuple(clamp8(channel + shade) for channel in base)
            surface[x, y] = (clamp8(255 - 48 * joint), clamp8(polish - relief * 0.45 + 38 * joint), 0)
            height.append(0.5 + relief * 0.002 - joint * 0.28)
    save_family(name, image, write_normal(height, size, 1.1), arm)


def granite() -> None:
    stone_tile("cq_plaza_granite", SEED, 4, (168, 166, 161))


def terracotta() -> None:
    size = PROP_SIZE
    seed = SEED + 11
    rng = random.Random(seed)
    image = Image.new("RGB", (size, size), (152, 82, 62))
    pixels = image.load()
    height = [0.5] * (size * size)
    # Long radial pavers: 6 x 2 blocks in the tile.
    for y in range(size):
        for x in range(size):
            jitter = rng.randint(-9, 9)
            tile = ((x // 42) + (y // 64)) % 2
            base = 152 + tile * 6 + jitter
            pixels[x, y] = (clamp8(base), clamp8(82 + jitter), clamp8(62 + jitter // 2))
            height[y * size + x] = 0.5 + jitter / 40.0
    for y in range(size):
        for x in range(size):
            if x % 42 < 2 or y % 64 < 2:
                pixels[x, y] = (104, 58, 46)
                height[y * size + x] = 0.08
    save_family(
        "cq_plaza_terracotta",
        image,
        write_normal(height, size, 1.4),
        write_arm(size, 0.82, 0.0, 0.05, seed + 1),
    )


def hedge() -> None:
    size = PROP_SIZE
    seed = SEED + 21
    rng = random.Random(seed)
    image = Image.new("RGB", (size, size), (48, 86, 44))
    pixels = image.load()
    height = [0.5] * (size * size)
    for y in range(size):
        for x in range(size):
            leaf = rng.random()
            if leaf < 0.18:
                r, g, b = 96, 132, 62
                h = 0.9
            elif leaf < 0.36:
                r, g, b = 34, 62, 34
                h = 0.2
            else:
                r, g, b = 52, 96, 46
                h = 0.55 + rng.uniform(-0.1, 0.1)
            pixels[x, y] = (clamp8(r + rng.randint(-6, 6)), clamp8(g + rng.randint(-6, 6)), clamp8(b))
            height[y * size + x] = h
    save_family(
        "cq_plaza_hedge",
        image,
        write_normal(height, size, 2.4),
        write_arm(size, 0.86, 0.0, 0.03, seed + 1),
    )


def monument_stone() -> None:
    stone_tile("cq_monument_stone", SEED + 31, 1, (232, 226, 215))


def apple_glass() -> None:
    size = PROP_SIZE
    seed = SEED + 41
    rng = random.Random(seed)
    image = Image.new("RGBA", (size, size), (198, 214, 220, 115))
    pixels = image.load()
    height = [0.5] * (size * size)
    for y in range(size):
        for x in range(size):
            # Vertical reflection bands + a faint sky gradient.
            band = math.sin(x * 0.09 + y * 0.004) * 0.5 + 0.5
            sky = y / size
            shade = 188 + band * 22 + sky * 18
            pixels[x, y] = (
                clamp8(shade),
                clamp8(shade + 10),
                clamp8(shade + 14),
                115,
            )
            height[y * size + x] = 0.5 + band * 0.04 + rng.uniform(-0.01, 0.01)
    save_family(
        "cq_apple_glass",
        image,
        write_normal(height, size, 0.60),
        write_arm(size, 0.06, 0.35, 0.02, seed + 1),
        albedo_ext="png",
    )


def apple_metal() -> None:
    size = PROP_SIZE
    seed = SEED + 51
    rng = random.Random(seed)
    image = Image.new("RGB", (size, size), (176, 178, 182))
    pixels = image.load()
    height = [0.5] * (size * size)
    for y in range(size):
        for x in range(size):
            brush = rng.randint(-7, 7)
            shade = 176 + brush + math.sin(x * 0.5) * 2.0
            pixels[x, y] = (clamp8(shade), clamp8(shade + 2), clamp8(shade + 5))
            height[y * size + x] = 0.5 + brush / 60.0
    save_family(
        "cq_apple_metal",
        image,
        write_normal(height, size, 0.8),
        write_arm(size, 0.26, 0.92, 0.04, seed + 1),
    )


def led_media(name: str, base: tuple[int, int, int], accent: tuple[int, int, int], seed: int) -> None:
    size = PROP_SIZE
    rng = random.Random(seed)
    image = Image.new("RGB", (size, size), (10, 12, 18))
    pixels = image.load()
    # 8 x 4 media tiles with a bright centre and dark bezel; the emissive tint
    # on the draw supplies the final HDR gain.
    for ty in range(4):
        for tx in range(8):
            on = rng.random() < 0.62
            for y in range(ty * 64, ty * 64 + 64):
                for x in range(tx * 32, tx * 32 + 32):
                    if x % 32 < 2 or y % 64 < 2:
                        pixels[x, y] = (14, 16, 22)
                        continue
                    if not on:
                        pixels[x, y] = (24, 27, 36)
                        continue
                    fade = 1.0 - abs((x % 32) - 16) / 22.0
                    mix = max(0.0, min(1.0, fade))
                    r = base[0] * mix + accent[0] * (1.0 - mix)
                    g = base[1] * mix + accent[1] * (1.0 - mix)
                    b = base[2] * mix + accent[2] * (1.0 - mix)
                    jitter = rng.randint(-8, 8)
                    pixels[x, y] = (clamp8(r + jitter), clamp8(g + jitter), clamp8(b + jitter))
    height = [0.5] * (size * size)
    save_family(
        name,
        image,
        write_normal(height, size, 1.0),
        write_arm(size, 0.24, 0.0, 0.02, seed + 1),
    )


def bark() -> None:
    size = PROP_SIZE
    seed = SEED + 71
    rng = random.Random(seed)
    image = Image.new("RGB", (size, size), (74, 60, 48))
    pixels = image.load()
    height = [0.5] * (size * size)
    for y in range(size):
        for x in range(size):
            ridge = math.sin(x * 0.35 + math.sin(y * 0.03) * 2.0) * 0.5 + 0.5
            shade = 62 + ridge * 26 + rng.randint(-6, 6)
            pixels[x, y] = (clamp8(shade), clamp8(shade - 12), clamp8(shade - 20))
            height[y * size + x] = ridge
    save_family(
        "cq_tree_bark",
        image,
        write_normal(height, size, 2.0),
        write_arm(size, 0.88, 0.0, 0.04, seed + 1),
    )


def leaf_canopy(
    name: str,
    seed: int,
    base: tuple[int, int, int],
    palette: list[tuple[int, int, int]],
    leaf_count: int,
    leaf_radius: int,
    rough: float,
) -> None:
    """Irregular leaf-cluster canopy.

    The earlier `cq_tree_foliage` used a sine lattice, which tiled into a visible
    checkerboard on the low-poly crown shells. This paints overlapping leaf
    ellipses at fixed seeds instead, so no orientation or scale reads as a grid.
    """
    size = PROP_SIZE
    rng = random.Random(seed)
    image = Image.new("RGB", (size, size), base)
    pixels = image.load()
    height = [0.45] * (size * size)
    for y in range(size):
        for x in range(size):
            grain = rng.randint(-7, 7)
            pixels[x, y] = (
                clamp8(base[0] + grain),
                clamp8(base[1] + grain),
                clamp8(base[2] + grain),
            )
            height[y * size + x] = 0.45 + grain / 40.0
    for _ in range(leaf_count):
        cx = rng.randrange(size)
        cy = rng.randrange(size)
        rx = rng.randint(max(2, leaf_radius // 2), leaf_radius)
        ry = rng.randint(max(2, leaf_radius // 2), leaf_radius)
        tint = palette[rng.randrange(len(palette))]
        for y in range(cy - ry, cy + ry + 1):
            for x in range(cx - rx, cx + rx + 1):
                dx = (x - cx) / rx
                dy = (y - cy) / ry
                distance = dx * dx + dy * dy
                if distance > 1.0:
                    continue
                px = x % size
                py = y % size
                shade = 1.0 - 0.34 * distance
                pixels[px, py] = (
                    clamp8(tint[0] * shade),
                    clamp8(tint[1] * shade),
                    clamp8(tint[2] * shade),
                )
                height[py * size + px] = 0.80 - 0.30 * distance
    save_family(
        name,
        image,
        write_normal(height, size, 2.6),
        write_arm(size, rough, 0.0, 0.03, seed + 1),
    )


def foliage() -> None:
    leaf_canopy(
        "cq_tree_foliage",
        SEED + 81,
        (28, 52, 30),
        [
            (36, 74, 38),
            (48, 92, 44),
            (60, 108, 50),
            (30, 62, 32),
            (82, 118, 54),
        ],
        leaf_count=720,
        leaf_radius=5,
        rough=0.84,
    )


def broadleaf() -> None:
    """Large broadleaf canopy: bigger leaf clusters than `cq_tree_foliage`.

    The v0.2.8 法桐 (plane) crowns use this family; the medium camphor and the
    narrow ginkgo keep the finer `cq_tree_foliage` leaves so the three species
    read apart by texture as well as silhouette.
    """
    leaf_canopy(
        "cq_tree_foliage_broad",
        SEED + 171,
        (30, 60, 32),
        [
            (42, 88, 46),
            (58, 110, 52),
            (76, 128, 58),
            (34, 70, 36),
            (96, 136, 64),
        ],
        leaf_count=430,
        leaf_radius=9,
        rough=0.88,
    )


# ---------------------------------------------------------------------------
# v0.2.12 paper-leaf atlas
# ---------------------------------------------------------------------------
#
# One 1024 square RGBA sheet, four species rows by four cutout variants:
#
#   row 0  法桐 / plane   broad lobed palmate leaf
#   row 1  香樟 / camphor pointed oval, three veins from the base
#   row 2  银杏 / ginkgo  fan with a central notch and radiating veins
#   row 3  clipped hedge  low creeping sprigs for the planter beds
#
# Column 0 is a single leaf, 1-2 are two/three-leaf sprigs and column 3 is a
# dense spray used for the far-tier silhouette card. Every cell carries a
# visible centre vein, an asymmetric tip and a gentle left/right value split so
# the folded card reads as two faces of one leaf. Alpha is a hard cutout mask
# with a soft 1 px edge; the RGB under transparent texels is dilated before the
# atlas is written, so the CPU mip chain never averages black into a leaf edge.

LEAF_SS = 3
LEAF_ROWS = ("plane", "camphor", "ginkgo", "hedge")
# Base albedo, lobe/edge highlight and vein colour per row.
LEAF_PALETTES = {
    "plane": ((58, 102, 48), (112, 154, 72), (34, 64, 32)),
    "camphor": ((42, 86, 44), (84, 132, 62), (26, 56, 30)),
    "ginkgo": ((126, 154, 62), (174, 190, 84), (96, 118, 44)),
    "hedge": ((50, 96, 42), (98, 142, 58), (30, 62, 30)),
}


def _rotate(x: float, y: float, angle: float) -> tuple[float, float]:
    cos, sin = math.cos(angle), math.sin(angle)
    return x * cos - y * sin, x * sin + y * cos


def _plane_outline(rng: random.Random) -> tuple[list[tuple[float, float]], list[list[tuple[float, float]]]]:
    """Broad palmate leaf: five soft lobes, asymmetric tip, petiole."""
    steps = 44
    left: list[tuple[float, float]] = []
    right: list[tuple[float, float]] = []
    widths: list[tuple[float, float]] = []
    for i in range(steps + 1):
        t = i / steps
        base = 0.30 * math.sin(math.pi * (0.05 + 0.90 * t)) ** 0.55
        lobe = 1.0 + 0.24 * math.sin(5.0 * math.pi * t + 0.35) * math.sin(math.pi * t)
        w = max(0.015, base * lobe)
        asym = 0.024 * math.sin(2.0 * math.pi * t) + 0.012 * t
        widths.append((t, w))
        left.append((-w + asym, 0.50 - t))
        right.append((w + asym, 0.50 - t))
    outline = left + list(reversed(right))
    # Petiole: a short stem below the blade, clipped by the mask like the leaf.
    outline += [(-0.014, 0.50), (-0.012, 0.63), (0.012, 0.63), (0.014, 0.50)]
    veins: list[list[tuple[float, float]]] = [[(0.0, 0.60), (0.006, -0.48)]]
    for stop, w in widths[::6]:
        if 0.18 < stop < 0.86:
            reach = 0.62 + 0.12 * rng.random()
            veins.append([(0.0, 0.50 - stop), (-w * reach, 0.50 - stop - 0.16)])
            veins.append([(0.0, 0.50 - stop), (w * reach, 0.50 - stop - 0.15)])
    return outline, veins


def _camphor_outline(rng: random.Random) -> tuple[list[tuple[float, float]], list[list[tuple[float, float]]]]:
    """Pointed oval evergreen leaf with an off-centre tip."""
    steps = 44
    left: list[tuple[float, float]] = []
    right: list[tuple[float, float]] = []
    for i in range(steps + 1):
        t = i / steps
        w = 0.185 * math.sin(math.pi * t) ** 0.80 * (1.0 + 0.05 * math.sin(5.0 * math.pi * t))
        w = max(0.006, w)
        off = 0.058 * t * t - 0.014
        left.append((-w + off, 0.50 - t))
        right.append((w + off, 0.50 - t))
    outline = left + list(reversed(right))
    outline += [(-0.010, 0.50), (-0.008, 0.66), (0.008, 0.66), (0.010, 0.50)]
    veins: list[list[tuple[float, float]]] = [[(0.055, 0.56), (0.006, -0.48)]]
    for stop in (0.22, 0.40, 0.58, 0.76):
        w = 0.185 * math.sin(math.pi * stop) ** 0.80
        off = 0.058 * stop * stop - 0.014
        veins.append([(off, 0.50 - stop), (-w * 0.85 + off, 0.50 - stop - 0.13)])
        veins.append([(off, 0.50 - stop), (w * 0.85 + off, 0.50 - stop - 0.12)])
    return outline, veins


def _ginkgo_outline(rng: random.Random) -> tuple[list[tuple[float, float]], list[list[tuple[float, float]]]]:
    """Fan blade with a central notch and radiating veins."""
    base = (0.0, 0.44)
    radius = 0.47
    outline = [base]
    for i in range(37):
        deg = 26.0 + (154.0 - 26.0) * i / 36.0
        rad = math.radians(deg)
        notch = 1.0 - 0.20 * math.exp(-(((deg - 90.0) / 13.0) ** 2))
        r = radius * notch * (1.0 + 0.03 * math.sin(deg * 0.7))
        outline.append((base[0] + r * math.cos(rad), base[1] - r * math.sin(rad)))
    outline += [(-0.011, 0.44), (-0.009, 0.66), (0.009, 0.66), (0.011, 0.44)]
    veins: list[list[tuple[float, float]]] = []
    for i in range(9):
        deg = 32.0 + (148.0 - 32.0) * i / 8.0
        rad = math.radians(deg)
        notch = 1.0 - 0.20 * math.exp(-(((deg - 90.0) / 13.0) ** 2))
        r = radius * notch * 0.94
        veins.append(
            [
                (0.0, 0.44),
                (r * math.cos(rad) * 0.45, 0.44 - r * math.sin(rad) * 0.45),
                (r * math.cos(rad), 0.44 - r * math.sin(rad)),
            ]
        )
    return outline, veins


def _oval_outline(rng: random.Random) -> tuple[list[tuple[float, float]], list[list[tuple[float, float]]]]:
    """Small creeping leaf for the clipped hedge beds."""
    steps = 26
    left: list[tuple[float, float]] = []
    right: list[tuple[float, float]] = []
    for i in range(steps + 1):
        t = i / steps
        w = 0.20 * math.sin(math.pi * (0.04 + 0.92 * t)) ** 0.9
        off = 0.03 * t * t
        left.append((-max(0.004, w) + off, 0.50 - t))
        right.append((max(0.004, w) + off, 0.50 - t))
    outline = left + list(reversed(right))
    veins: list[list[tuple[float, float]]] = [[(0.0, 0.52), (0.012, -0.46)]]
    for stop in (0.28, 0.52, 0.74):
        w = 0.20 * math.sin(math.pi * stop) ** 0.9
        veins.append([(0.0, 0.50 - stop), (-w * 0.8, 0.50 - stop - 0.10)])
        veins.append([(0.0, 0.50 - stop), (w * 0.8, 0.50 - stop - 0.09)])
    return outline, veins


LEAF_SHAPES = {
    "plane": _plane_outline,
    "camphor": _camphor_outline,
    "ginkgo": _ginkgo_outline,
    "hedge": _oval_outline,
}


def _leaf_slots(kind: str, variant: int, rng: random.Random) -> list[tuple[float, float, float, float]]:
    """`(cx, cy, length, rotation)` for every leaf drawn in one cell."""
    sway = lambda amount: (rng.random() - 0.5) * amount
    if kind == "hedge":
        count = (1, 4, 7, 11)[variant]
        slots = []
        for i in range(count):
            t = (i + 0.5) / count
            cx = 0.5 + math.sin(t * math.pi * 1.7) * 0.19 + sway(0.05)
            cy = 0.14 + t * 0.70
            rot = -1.15 + 2.30 * t + sway(0.22)
            slots.append((cx, cy, 0.62 - 0.12 * abs(t - 0.5), rot))
        return slots
    if variant == 0:
        return [(0.5, 0.50, 0.84, sway(0.06))]
    if variant == 1:
        return [
            (0.42, 0.46, 0.62, -0.34 + sway(0.05)),
            (0.60, 0.53, 0.56, 0.30 + sway(0.05)),
        ]
    if variant == 2:
        return [
            (0.36, 0.44, 0.54, -0.52 + sway(0.05)),
            (0.50, 0.50, 0.60, 0.06 + sway(0.05)),
            (0.65, 0.45, 0.50, 0.56 + sway(0.05)),
        ]
    # Silhouette patch for the mid and far tiers: a dense, ragged cluster of
    # blades with deliberate gaps. Big cards must still read as leaf mass with
    # sky holes, never as a solid stamp or a ribbon of dashes.
    patch_len = {"plane": 0.30, "camphor": 0.38, "ginkgo": 0.34, "hedge": 0.36}[kind]
    slots = []
    for gy in range(5):
        for gx in range(5):
            if rng.random() < 0.22 and not (gx == 2 and gy == 2):
                continue  # irregular holes through the patch
            cx = 0.5 + (gx - 2) * 0.192 + sway(0.050)
            cy = 0.50 + (gy - 2) * 0.192 + sway(0.050)
            slots.append(
                (
                    cx,
                    cy,
                    patch_len * (0.88 + 0.30 * rng.random()),
                    -1.2 + 2.4 * rng.random(),
                )
            )
    return slots


def paint_leaf_cell(kind: str, variant: int, rng: random.Random) -> tuple[Image.Image, Image.Image, Image.Image]:
    """Paint one atlas cell. Returns `(rgb, alpha, height)` at cell resolution."""
    ss = LEAF_SS
    size = LEAF_CELL * ss
    color = Image.new("RGB", (size, size), (0, 0, 0))
    mask = Image.new("L", (size, size), 0)
    height = Image.new("L", (size, size), 0)
    cdraw = ImageDraw.Draw(color)
    mdraw = ImageDraw.Draw(mask)
    hdraw = ImageDraw.Draw(height)
    base, edge, vein_col = LEAF_PALETTES[kind]
    shape = LEAF_SHAPES[kind]
    slots = _leaf_slots(kind, variant, rng)
    # Keep every blade inside the cell: a shape clipped by the cell edge would
    # become a straight card border in the mesh silhouette.
    slots = [
        (0.5 + (cx - 0.5) * 0.90, 0.5 + (cy - 0.5) * 0.90, length * 0.92, rot)
        for cx, cy, length, rot in slots
    ]
    if kind == "hedge" and len(slots) > 1:
        # A visible creeping runner through the blade anchors, so a bed card
        # reads as one stem with leaves instead of loose confetti.
        stem = [(0.5 + (slots[0][0] - 0.5) * 0.9, min(0.97, slots[0][1] + 0.10))]
        stem += [(cx, cy) for cx, cy, _, _ in slots]
        stem += [(0.5 + (slots[-1][0] - 0.5) * 0.9, max(0.03, slots[-1][1] - 0.10))]
        stem_px = [(x * size, y * size) for x, y in stem]
        cdraw.line(stem_px, fill=vein_col, width=max(2, int(ss * 2.4)), joint="curve")
        mdraw.line(stem_px, fill=255, width=max(2, int(ss * 2.4)), joint="curve")
        hdraw.line(stem_px, fill=200, width=max(2, int(ss * 2.4)), joint="curve")
    for cx, cy, length, rot in slots:
        outline, veins = shape(rng)
        # Per-leaf value spread keeps a sprig from reading as one flat stamp.
        lift = 0.84 + 0.30 * rng.random()
        fill = tuple(clamp8(channel * lift) for channel in base)
        points = []
        for lx, ly in outline:
            sx, sy = _rotate(lx, ly, rot)
            points.append(((cx + sx * length) * size, (cy + sy * length) * size))
        cdraw.polygon(points, fill=fill)
        mdraw.polygon(points, fill=255)
        hdraw.polygon(points, fill=150)
        # Centre vein plus side veins: the visible midrib the folded card needs.
        for index, line in enumerate(veins):
            path = []
            for lx, ly in line:
                sx, sy = _rotate(lx, ly, rot)
                path.append(((cx + sx * length) * size, (cy + sy * length) * size))
            width = max(1, int(ss * (1.6 if index == 0 else 0.9)))
            cdraw.line(path, fill=vein_col, width=width, joint="curve")
            hdraw.line(path, fill=230, width=width, joint="curve")
        # A lighter edge along the sunlit half keeps the blade from reading flat.
        rim = []
        for lx, ly in outline[: max(2, len(outline) // 3)]:
            sx, sy = _rotate(lx * 0.94, ly, rot)
            rim.append(((cx + sx * length) * size, (cy + sy * length) * size))
        if len(rim) > 1:
            cdraw.line(rim, fill=edge, width=max(1, int(ss * 0.8)))

    rgb = color.resize((LEAF_CELL, LEAF_CELL), Image.Resampling.LANCZOS)
    alpha = mask.resize((LEAF_CELL, LEAF_CELL), Image.Resampling.LANCZOS)
    relief = height.resize((LEAF_CELL, LEAF_CELL), Image.Resampling.LANCZOS)
    return rgb, alpha, relief


def leaf_atlas() -> None:
    """Compose the four-species cutout sheet, dilate edges, write the pack."""
    size = LEAF_ATLAS_SIZE
    albedo = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    heights: list[float] = [0.0] * (size * size)
    coverage: dict[str, float] = {}
    rng = random.Random(SEED + 211)
    for row, kind in enumerate(LEAF_ROWS):
        for col in range(LEAF_GRID):
            rgb, alpha, relief = paint_leaf_cell(kind, col, rng)
            ox = col * LEAF_CELL
            oy = row * LEAF_CELL
            px = alpha.load()
            cx = ox + LEAF_CELL // 2
            cy = oy + LEAF_CELL // 2
            covered = 0
            for y in range(LEAF_CELL):
                for x in range(LEAF_CELL):
                    a = px[x, y]
                    if a < 10:
                        a = 0
                    if a > 127:
                        covered += 1
                    r, g, b = rgb.getpixel((x, y))
                    # The colour layer was downsampled over black, so partially
                    # transparent edge texels are premultiplied. Unmix them, or
                    # dilation would spread near-black into the gutter.
                    if 0 < a < 250:
                        gain = 255.0 / a
                        r = min(255, round(r * gain))
                        g = min(255, round(g * gain))
                        b = min(255, round(b * gain))
                    # Fold value split: the left half is the shaded face, the
                    # right half the lit face. A base-to-tip gradient adds the
                    # gentle front/back change the brief asks for.
                    half = 0.93 if x < LEAF_CELL // 2 else 1.05
                    tip = 0.86 + 0.22 * (1.0 - y / (LEAF_CELL - 1))
                    shade = half * tip * (1.0 + rng.uniform(-0.035, 0.035))
                    albedo.putpixel(
                        (ox + x, oy + y),
                        (
                            clamp8(r * shade),
                            clamp8(g * shade),
                            clamp8(b * shade),
                            a,
                        ),
                    )
                    heights[(oy + y) * size + ox + x] = 0.18 + 0.62 * (a / 255.0) + (
                        0.22 * relief.getpixel((x, y)) / 255.0
                    )
            coverage[f"{kind}:{col}"] = covered / (LEAF_CELL * LEAF_CELL)

    albedo = _dilate_edges(albedo, radius=6)
    normal = write_normal(heights, size, 2.1)
    arm = write_arm(size, 0.62, 0.0, 0.05, SEED + 212)
    save_family("cq_leaf_atlas", albedo, normal, arm, albedo_ext="png")
    print(
        "[cq] leaf atlas cells: "
        + " ".join(f"{key}={value:.2f}" for key, value in sorted(coverage.items()))
    )


def _dilate_edges(image: Image.Image, radius: int) -> Image.Image:
    """Grow opaque RGB into transparent texels so mip filtering cannot darken.

    Alpha is left untouched: the cutout mask must keep its coverage. Only the
    colour of already-transparent texels changes, which is what the mip chain
    averages next to a leaf edge.
    """
    rgb = image.convert("RGB")
    alpha = image.getchannel("A")
    solid = alpha.point(lambda value: 255 if value >= 8 else 0)
    for _ in range(max(1, radius)):
        grown = rgb.filter(ImageFilter.MaxFilter(3))
        rgb = Image.composite(rgb, grown, solid)
    out = rgb.convert("RGBA")
    out.putalpha(alpha)
    return out


def planter_stone() -> None:
    """Cast-stone planter: warm pale aggregate with sawn coping joints."""
    size = PROP_SIZE
    seed = SEED + 161
    rng = random.Random(seed)
    image = Image.new("RGB", (size, size), (178, 174, 164))
    pixels = image.load()
    height = [0.5] * (size * size)
    for y in range(size):
        for x in range(size):
            grain = rng.randint(-10, 10)
            aggregate = 8 if (x * 7 + y * 13) % 23 == 0 else 0
            shade = 176 + grain + aggregate
            pixels[x, y] = (clamp8(shade), clamp8(shade - 3), clamp8(shade - 11))
            height[y * size + x] = 0.5 + grain / 70.0 + aggregate / 30.0
    # Coping joint and the vertical form joint of the mould.
    for y in range(size):
        for x in range(size):
            if y % 64 < 2 or x % 128 < 2:
                pixels[x, y] = (146, 142, 134)
                height[y * size + x] = 0.15
    save_family(
        "cq_planter_stone",
        image,
        write_normal(height, size, 1.1),
        write_arm(size, 0.80, 0.0, 0.03, seed + 1),
    )


def lamp_enamel() -> None:
    size = PROP_SIZE
    seed = SEED + 91
    rng = random.Random(seed)
    image = Image.new("RGB", (size, size), (236, 234, 228))
    pixels = image.load()
    height = [0.5] * (size * size)
    for y in range(size):
        for x in range(size):
            shade = 236 + rng.randint(-4, 4)
            pixels[x, y] = (clamp8(shade), clamp8(shade - 2), clamp8(shade - 7))
            height[y * size + x] = 0.5 + rng.uniform(-0.02, 0.02)
    save_family(
        "cq_lamp_enamel",
        image,
        write_normal(height, size, 0.5),
        write_arm(size, 0.34, 0.05, 0.02, seed + 1),
    )


def glass_curtain(
    name: str,
    panel: tuple[int, int, int],
    reflection: tuple[int, int, int],
    spandrel: tuple[int, int, int],
    rough: float,
    metal: float,
    seed: int,
    columns: int = 8,
    rows: int = 8,
) -> None:
    """Reflective curtain wall: glass panels, dark mullions, spandrel bands.

    The slice shades its facades as opaque glazing, so the sky reflection is
    painted into the albedo instead of relying on an alpha channel; the ARM map
    carries the low roughness and high metalness that make the tower read as
    glass rather than painted concrete.
    """
    size = SIZE
    rng = random.Random(seed)
    image = Image.new("RGB", (size, size), (30, 34, 36))
    pixels = image.load()
    height = [0.5] * (size * size)
    cw = size // columns
    ch = size // rows
    for y in range(size):
        for x in range(size):
            cx = x % cw
            cy = y % ch
            if cx < 3 or cy < 4:
                pixels[x, y] = (26, 30, 32)
                height[y * size + x] = 0.15
                continue
            if cy > ch - 12:
                shade = rng.randint(-6, 6)
                pixels[x, y] = (
                    clamp8(spandrel[0] + shade),
                    clamp8(spandrel[1] + shade),
                    clamp8(spandrel[2] + shade),
                )
                height[y * size + x] = 0.35
                continue
            row = (y // ch) / rows
            band = math.sin((cx / cw) * math.pi) * 0.35 + row * 0.55
            jitter = rng.randint(-5, 5)
            pixels[x, y] = (
                clamp8(panel[0] * (1.0 - band) + reflection[0] * band + jitter),
                clamp8(panel[1] * (1.0 - band) + reflection[1] * band + jitter),
                clamp8(panel[2] * (1.0 - band) + reflection[2] * band + jitter),
            )
            height[y * size + x] = 0.5 + band * 0.05 + jitter / 120.0
    save_family(
        name,
        image,
        write_normal(height, size, 0.9),
        write_arm(size, rough, metal, 0.03, seed + 1),
    )


def podium_facets() -> None:
    """Faceted retail podium: smoked diamond glazing in a dark metal frame.

    One tile is a field of triangular facets split along the diagonal into two
    shades, so a flat band still reads as folded glass.  The palette stays
    inside one glazing family (graphite, smoked teal, bronze reflection, muted
    amber, one pale signage panel): the earlier six-hue harlequin read as a
    debug palette at gameplay distance, because a 4.2 m band tiles around a
    whole podium.
    """
    size = SIZE
    seed = SEED + 111
    rng = random.Random(seed)
    palette = [
        (40, 46, 50),
        (34, 56, 58),
        (92, 74, 46),
        (140, 104, 44),
        (66, 74, 80),
        (176, 166, 146),
    ]
    cols, rows = 4, 6
    cw = size // cols
    ch = size // rows
    image = Image.new("RGB", (size, size), (22, 24, 26))
    pixels = image.load()
    height = [0.5] * (size * size)
    for y in range(size):
        for x in range(size):
            offset = (y // ch % 2) * (cw // 2)
            xx = (x + offset) % size
            if xx % cw < 3 or y % ch < 3:
                pixels[x, y] = (20, 22, 24)
                height[y * size + x] = 0.1
                continue
            tri = 0 if (xx % cw) * ch > (y % ch) * cw else 1
            idx = ((xx // cw) * 2 + (y // ch) * 5 + tri) % len(palette)
            base = palette[idx]
            grad = 0.78 + 0.30 * (xx % cw) / cw
            jitter = rng.randint(-6, 6)
            pixels[x, y] = (
                clamp8(base[0] * grad + jitter),
                clamp8(base[1] * grad + jitter),
                clamp8(base[2] * grad + jitter),
            )
            height[y * size + x] = 0.55 + tri * 0.08 + jitter / 160.0
    save_family(
        "cq_podium_facets",
        image,
        write_normal(height, size, 1.6),
        write_arm(size, 0.26, 0.32, 0.04, seed + 1),
    )


def metal_column() -> None:
    """Anodized blue-grey metal column: vertical flutes, no emission.

    The plaza's decorative columns are anodized aluminium, not light props: the
    albedo stays below 1.0 so the PBR tint never reaches the shader's emissive
    threshold, and the flutes give the shaft a column read from any angle.
    """
    size = PROP_SIZE
    seed = SEED + 121
    rng = random.Random(seed)
    image = Image.new("RGB", (size, size), (116, 130, 146))
    pixels = image.load()
    height = [0.5] * (size * size)
    for y in range(size):
        for x in range(size):
            flute = math.sin(x * 0.18) * 0.5 + 0.5
            brush = rng.randint(-6, 6)
            shade = 142.0 + flute * 30.0 + brush
            pixels[x, y] = (
                clamp8(shade * 0.86),
                clamp8(shade * 0.96),
                clamp8(shade * 1.10),
            )
            height[y * size + x] = 0.35 + flute * 0.4 + brush / 120.0
    save_family(
        "cq_metal_column",
        image,
        write_normal(height, size, 1.5),
        write_arm(size, 0.38, 0.85, 0.05, seed + 1),
    )


def monument_band() -> None:
    """Dark enamel clock band: near-black green panels with fine joints."""
    size = PROP_SIZE
    seed = SEED + 131
    rng = random.Random(seed)
    image = Image.new("RGB", (size, size), (28, 34, 32))
    pixels = image.load()
    height = [0.5] * (size * size)
    for y in range(size):
        for x in range(size):
            joint = x % 64 < 2 or y % 64 < 2
            shade = 26 + rng.randint(-3, 3)
            if joint:
                pixels[x, y] = (16, 20, 19)
                height[y * size + x] = 0.1
                continue
            pixels[x, y] = (clamp8(shade), clamp8(shade + 7), clamp8(shade + 4))
            height[y * size + x] = 0.5 + rng.uniform(-0.03, 0.03)
    save_family(
        "cq_monument_band",
        image,
        write_normal(height, size, 0.8),
        write_arm(size, 0.36, 0.35, 0.03, seed + 1),
    )


def monument_dome() -> None:
    """Weathered grey-green copper dome: patina panels with vertical seams."""
    size = PROP_SIZE
    seed = SEED + 141
    rng = random.Random(seed)
    image = Image.new("RGB", (size, size), (104, 122, 110))
    pixels = image.load()
    height = [0.5] * (size * size)
    for y in range(size):
        for x in range(size):
            seam = x % 32 < 2
            patina = math.sin(y * 0.05 + x * 0.02) * 0.5 + 0.5
            shade = 96 + patina * 18 + rng.randint(-5, 5)
            if seam:
                pixels[x, y] = (62, 76, 68)
                height[y * size + x] = 0.15
                continue
            pixels[x, y] = (clamp8(shade * 0.94), clamp8(shade), clamp8(shade * 0.86))
            height[y * size + x] = 0.45 + patina * 0.12
    save_family(
        "cq_monument_dome",
        image,
        write_normal(height, size, 1.2),
        write_arm(size, 0.46, 0.72, 0.05, seed + 1),
    )


def monument_spike() -> None:
    """Slim grey metal finial/spike: brushed, slightly darker than the dome."""
    size = PROP_SIZE
    seed = SEED + 151
    rng = random.Random(seed)
    image = Image.new("RGB", (size, size), (104, 108, 110))
    pixels = image.load()
    height = [0.5] * (size * size)
    for y in range(size):
        for x in range(size):
            brush = rng.randint(-5, 5)
            shade = 102.0 + brush + math.sin(x * 0.4) * 3.0
            pixels[x, y] = (clamp8(shade), clamp8(shade + 4), clamp8(shade + 6))
            height[y * size + x] = 0.5 + brush / 90.0
    save_family(
        "cq_monument_spike",
        image,
        write_normal(height, size, 0.7),
        write_arm(size, 0.32, 0.88, 0.04, seed + 1),
    )


def write_manifest() -> int:
    """Record generator, licence and per-file SHA-256 for the 12 generated packs."""
    families = []
    missing = []
    for family in PROC_FAMILIES:
        out = TEX_ROOT / family
        if not out.is_dir():
            missing.append(family)
            continue
        files = {}
        for path in sorted(out.iterdir()):
            if path.is_file():
                files[path.name] = {
                    "bytes": path.stat().st_size,
                    "sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
                }
        families.append(
            {
                "id": family,
                "source": "procedural",
                "generator": "tools/make_cq_proc_textures.py",
                "license": "CC0-1.0",
                "license_url": "https://creativecommons.org/publicdomain/zero/1.0/",
                "note": "generated from fixed seeds; no external imagery",
                "files": files,
            }
        )
    manifest = {
        "schema_version": 1,
        "namespace": "assets/maps/chongqing_cbd/textures",
        "generated_by": "tools/make_cq_proc_textures.py",
        "note": (
            "Procedural families that have no CC0 upstream pack. The photo-based "
            "facades and stone live in "
            "map_sources/chongqing/textures/textures_manifest.json instead."
        ),
        "families": families,
    }
    (TEX_ROOT / "procedural_manifest.json").write_text(
        json.dumps(manifest, indent=2) + "\n", encoding="utf-8"
    )
    print(f"[cq] recorded {len(families)} procedural families")
    if missing:
        print(f"[cq] missing procedural families: {', '.join(missing)}", file=sys.stderr)
    return 1 if missing else 0


def main() -> int:
    if "--manifest-only" in sys.argv[1:]:
        return write_manifest()
    # Per-family generators. `--only <family>` rebuilds one pack without
    # restamping the committed JPEGs of every other family; the v0.2.8 foliage
    # pass uses it to add its two new maps reproducibly.
    builders = {
        "cq_plaza_granite": granite,
        "cq_plaza_terracotta": terracotta,
        "cq_monument_stone": monument_stone,
        "cq_apple_glass": apple_glass,
        "cq_apple_metal": apple_metal,
        "cq_led_cyan": lambda: led_media("cq_led_cyan", (40, 170, 235), (230, 250, 255), SEED + 61),
        "cq_led_amber": lambda: led_media("cq_led_amber", (240, 168, 40), (255, 236, 190), SEED + 62),
        "cq_led_red": lambda: led_media("cq_led_red", (222, 48, 58), (255, 210, 190), SEED + 63),
        "cq_tree_bark": bark,
        "cq_tree_foliage": foliage,
        "cq_tree_foliage_broad": broadleaf,
        "cq_leaf_atlas": leaf_atlas,
        "cq_plaza_hedge": hedge,
        "cq_planter_stone": planter_stone,
        "cq_lamp_enamel": lamp_enamel,
        "cq_glass_tower_teal": lambda: glass_curtain(
            "cq_glass_tower_teal",
            panel=(38, 82, 84),
            reflection=(126, 172, 164),
            spandrel=(30, 58, 58),
            rough=0.13,
            metal=0.55,
            seed=SEED + 101,
        ),
        "cq_glass_tower_bronze": lambda: glass_curtain(
            "cq_glass_tower_bronze",
            panel=(78, 58, 32),
            reflection=(190, 150, 92),
            spandrel=(52, 40, 24),
            rough=0.16,
            metal=0.62,
            seed=SEED + 102,
        ),
        "cq_podium_facets": podium_facets,
        "cq_metal_column": metal_column,
        "cq_monument_band": monument_band,
        "cq_monument_dome": monument_dome,
        "cq_monument_spike": monument_spike,
    }
    only = [arg for arg in sys.argv[1:] if not arg.startswith("--")]
    unknown = [family for family in only if family not in builders]
    if unknown:
        print(f"[cq] unknown procedural family: {', '.join(unknown)}", file=sys.stderr)
        return 2
    selected = only or PROC_FAMILIES
    for family in selected:
        builders[family]()
    print(f"[cq] wrote {len(selected)} procedural texture families to {TEX_ROOT}")
    return write_manifest()


if __name__ == "__main__":
    raise SystemExit(main())
