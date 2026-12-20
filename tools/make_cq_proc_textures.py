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

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
TEX_ROOT = ROOT / "assets" / "maps" / "chongqing_cbd" / "textures"
SEED = 20261219
SIZE = 512
PROP_SIZE = 256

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


def granite() -> None:
    size = SIZE
    slabs = 4
    seed = SEED
    rng = random.Random(seed)
    image = Image.new("RGB", (size, size), (168, 166, 161))
    pixels = image.load()
    height = [0.5] * (size * size)
    for y in range(size):
        for x in range(size):
            grain = rng.randint(-16, 16)
            warm = rng.randint(-4, 4)
            pixels[x, y] = (
                clamp8(168 + grain + warm),
                clamp8(166 + grain),
                clamp8(161 + grain - warm),
            )
            height[y * size + x] = 0.5 + grain / 64.0
    slab = size // slabs
    for index in range(slabs + 1):
        pos = min(size - 1, index * slab)
        for t in range(2):
            for y in range(size):
                pixels[min(size - 1, pos + t), y] = (118, 117, 114)
                height[y * size + min(size - 1, pos + t)] = 0.1
            for x in range(size):
                pixels[x, min(size - 1, pos + t)] = (118, 117, 114)
                height[min(size - 1, pos + t) * size + x] = 0.1
    save_family(
        "cq_plaza_granite",
        image,
        write_normal(height, size, 1.2),
        write_arm(size, 0.69, 0.0, 0.04, seed + 1),
    )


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
    size = PROP_SIZE
    seed = SEED + 31
    rng = random.Random(seed)
    image = Image.new("RGB", (size, size), (232, 226, 212))
    pixels = image.load()
    height = [0.5] * (size * size)
    for y in range(size):
        for x in range(size):
            vein = math.sin(x * 0.05 + y * 0.012) * 0.5 + math.sin(y * 0.07 - x * 0.02) * 0.5
            grain = rng.randint(-5, 5)
            shade = 232 + vein * 6.0 + grain
            pixels[x, y] = (clamp8(shade), clamp8(shade - 5), clamp8(shade - 16))
            height[y * size + x] = 0.5 + vein * 0.08 + grain / 90.0
    # Two sawn joints on the 2 m tile.
    for y in range(size):
        for x in range(size):
            if x < 2 or y < 2:
                pixels[x, y] = (198, 192, 180)
                height[y * size + x] = 0.15
    save_family(
        "cq_monument_stone",
        image,
        write_normal(height, size, 1.0),
        write_arm(size, 0.64, 0.0, 0.03, seed + 1),
    )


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
    """Colourful faceted retail podium: diamond glazing in a dark metal frame.

    One tile is a harlequin field of triangular facets in the 时代广场 podium
    palette (amber, green, blue, orange, magenta, cream). Every facet is split
    along its diagonal into two shades, so a flat band still reads as folded
    glass.
    """
    size = SIZE
    seed = SEED + 111
    rng = random.Random(seed)
    palette = [
        (206, 172, 62),
        (92, 158, 84),
        (58, 120, 186),
        (198, 96, 52),
        (150, 74, 132),
        (214, 208, 190),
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
