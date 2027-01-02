#!/usr/bin/env python3
"""Deterministic procedural decal atlas bake (v0.3.1 Wave 2, WS-P1C).

Generates the decal atlas defined by `tools/fixtures/v031_visual_contract.json`
(`decals` section):

    assets/textures/decals/decal_atlas_albedo.png   1024x1024 RGBA, sRGB,
                                                    alpha = coverage mask
    assets/textures/decals/decal_atlas_normal.png   1024x1024 RGB, linear,
                                                    OpenGL +Y up (green up)
    tools/fixtures/decal_atlas.json                 manifest with sha256

The atlas is an 8x8 grid of 128 px cells, row-major, index = row * 8 + col,
row 0 at the top. Cell UV convention: `u = (col + u_local) / 8`,
`v = (row + v_local) / 8`, `v = 0` at the top of the cell (image space).

Every pixel is synthesised from fixed seeds using only PIL + the Python
standard library (numpy is not required), so reruns are byte-identical.
Decals are original procedural artwork (license-clean): posters, Chinese and
Latin sign lettering, grime/stains, oil patches, tire marks, cracks, road
paint (arrows, lines, zebra fragments, 慢/停 text), manhole covers and
graffiti. Unused cells stay transparent / flat-neutral.

Usage:
    py -3 tools/build_decal_atlas.py
"""

from __future__ import annotations

import hashlib
import json
import math
import random
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageFont

ROOT = Path(__file__).resolve().parent.parent
OUT_DIR = ROOT / "assets" / "textures" / "decals"
MANIFEST_PATH = ROOT / "tools" / "fixtures" / "decal_atlas.json"
CONTRACT_PATH = ROOT / "tools" / "fixtures" / "v031_visual_contract.json"

SCHEMA_VERSION = 1
GENERATOR = "tools/build_decal_atlas.py"
SEED = 20270103
ATLAS = 1024
GRID = 8
CELL = 128
# Cells are authored on a fixed 512 px canvas (4x supersampling of the 128 px
# cell) and downsampled with Lanczos, so the artwork layout is resolution
# independent and only the final cell size changed (256 -> 128 px, F1).
SS = 4
CANVAS = CELL * SS

CATEGORIES = [
    "poster",
    "sign",
    "stain",
    "oil",
    "tire",
    "crack",
    "road_paint",
    "manhole",
    "graffiti",
]

FLAT_NORMAL = (128, 128, 255)

FONT_CJK = [
    "C:/Windows/Fonts/msyhbd.ttc",
    "C:/Windows/Fonts/msyh.ttc",
    "C:/Windows/Fonts/simhei.ttf",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc",
    "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
]
FONT_LATIN = [
    "C:/Windows/Fonts/impact.ttf",
    "C:/Windows/Fonts/arialbd.ttf",
    "C:/Windows/Fonts/arial.ttf",
    "C:/Windows/Fonts/DejaVuSans-Bold.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
]


# ---------------------------------------------------------------------------
# Deterministic helpers
# ---------------------------------------------------------------------------


def ihash(x: int, y: int, s: int = 0) -> int:
    h = (x * 374761393 + y * 668265263 + s * 1442695041) & 0xFFFFFFFF
    h = ((h ^ (h >> 13)) * 1274126177) & 0xFFFFFFFF
    return (h ^ (h >> 16)) & 0xFFFFFFFF


def ihash01(x: int, y: int, s: int = 0) -> float:
    return ihash(x, y, s) / 4294967296.0


def name_seed(name: str) -> int:
    digest = hashlib.sha256(name.encode("utf-8")).digest()
    return SEED ^ int.from_bytes(digest[:4], "little")


def clamp8(v: float) -> int:
    if v <= 0.0:
        return 0
    if v >= 255.0:
        return 255
    return int(v + 0.5)


def smoothstep(e0: float, e1: float, x: float) -> float:
    if e1 <= e0:
        return 1.0 if x >= e1 else 0.0
    t = (x - e0) / (e1 - e0)
    if t <= 0.0:
        return 0.0
    if t >= 1.0:
        return 1.0
    return t * t * (3.0 - 2.0 * t)


def lowres_noise(size: int, cells: int, seed: int) -> Image.Image:
    """Smooth value noise `size x size` (L, 0..255) from a hashed grid."""
    grid = bytes(ihash(x, y, seed) & 0xFF for y in range(cells) for x in range(cells))
    im = Image.frombytes("L", (cells, cells), grid)
    return im.resize((size, size), Image.Resampling.BICUBIC)


def value_noise(x: float, y: float, scale: float, seed: int) -> float:
    """Smooth lattice value noise in 0..1 at continuous coordinates."""
    fx = x * scale
    fy = y * scale
    x0 = int(math.floor(fx))
    y0 = int(math.floor(fy))
    tx = fx - x0
    ty = fy - y0
    tx = tx * tx * (3.0 - 2.0 * tx)
    ty = ty * ty * (3.0 - 2.0 * ty)
    a = ihash01(x0, y0, seed)
    b = ihash01(x0 + 1, y0, seed)
    c = ihash01(x0, y0 + 1, seed)
    d = ihash01(x0 + 1, y0 + 1, seed)
    top = a + (b - a) * tx
    bot = c + (d - c) * tx
    return top + (bot - top) * ty


def fbm(x: float, y: float, scale: float, seed: int, octaves: int = 3) -> float:
    total = 0.0
    amp = 0.5
    norm = 0.0
    for i in range(octaves):
        total += value_noise(x, y, scale * (2**i), seed + i * 17) * amp
        norm += amp
        amp *= 0.5
    return total / norm


def load_font(paths: list[str], size: int) -> ImageFont.FreeTypeFont | ImageFont.ImageFont:
    for path in paths:
        try:
            return ImageFont.truetype(path, size)
        except Exception:
            continue
    return ImageFont.load_default()


def fit_font(
    paths: list[str], text: str, max_w: int, max_h: int, start: int = 200
) -> ImageFont.FreeTypeFont | ImageFont.ImageFont:
    size = start
    while size > 12:
        font = load_font(paths, size)
        try:
            bbox = font.getbbox(text)
        except Exception:
            bbox = (0, 0, max_w, max_h)
        if (bbox[2] - bbox[0]) <= max_w and (bbox[3] - bbox[1]) <= max_h:
            return font
        size -= 6
    return load_font(paths, 12)


def text_size(draw: ImageDraw.ImageDraw, text: str, font) -> tuple[int, int, int, int]:
    bbox = draw.textbbox((0, 0), text, font=font)
    return bbox[0], bbox[1], bbox[2] - bbox[0], bbox[3] - bbox[1]


def draw_text_centered(
    draw: ImageDraw.ImageDraw,
    cx: float,
    cy: float,
    text: str,
    font,
    fill,
    stroke_width: int = 0,
    stroke_fill=None,
) -> None:
    bx, by, bw, bh = text_size(draw, text, font)
    draw.text(
        (cx - bw * 0.5 - bx, cy - bh * 0.5 - by),
        text,
        font=font,
        fill=fill,
        stroke_width=stroke_width,
        stroke_fill=stroke_fill,
    )


def normal_from_height(hbytes: bytes, n: int, strength: float) -> Image.Image:
    """Central-difference height -> tangent-space normal, OpenGL +Y up.

    Matches `tools/bake_ground_textures.py` and `pbr.wgsl`; edges clamp instead
    of wrapping because each atlas cell is an independent decal.
    """
    out = bytearray(n * n * 3)
    k = 0
    for y in range(n):
        row = y * n
        ym = max(y - 1, 0) * n
        yp = min(y + 1, n - 1) * n
        for x in range(n):
            xl = x - 1 if x > 0 else 0
            xr = x + 1 if x < n - 1 else n - 1
            dx = (hbytes[row + xr] - hbytes[row + xl]) * strength / 255.0
            dy = (hbytes[yp + x] - hbytes[ym + x]) * strength / 255.0
            inv = 1.0 / math.sqrt(dx * dx + dy * dy + 1.0)
            out[k] = clamp8((-dx * inv * 0.5 + 0.5) * 255.0)
            out[k + 1] = clamp8((dy * inv * 0.5 + 0.5) * 255.0)
            out[k + 2] = clamp8((inv * 0.5 + 0.5) * 255.0)
            k += 3
    return Image.frombytes("RGB", (n, n), bytes(out))


def finalize(
    rgb: Image.Image,
    alpha: Image.Image,
    height: Image.Image | None = None,
    normal_strength: float = 8.0,
) -> tuple[Image.Image, Image.Image]:
    """Downsample a supersampled cell to `CELL` px and derive its normal map."""
    rgb = rgb.convert("RGB").resize((CELL, CELL), Image.Resampling.LANCZOS)
    a = alpha.convert("L").resize((CELL, CELL), Image.Resampling.LANCZOS)
    albedo = Image.merge("RGBA", (*rgb.split(), a))
    if height is None:
        normal = Image.new("RGB", (CELL, CELL), FLAT_NORMAL)
    else:
        h = height.convert("L").resize((CELL, CELL), Image.Resampling.LANCZOS)
        # Height gradients are per-pixel; scale strength with the cell size so
        # a 128 px cell keeps the same normal slope as the old 256 px cell.
        strength = normal_strength * (CELL / 256.0)
        normal = normal_from_height(h.tobytes(), CELL, strength)
    return albedo, normal


def paper_texture(rgb: Image.Image, seed: int, strength: float = 0.18) -> Image.Image:
    """Multiply a subtle deterministic fibre/grime noise into a colour layer."""
    n = lowres_noise(CANVAS, 32, seed)
    dark = Image.merge("RGB", (n, n, n))
    return Image.blend(rgb, ImageChops.multiply(rgb, dark), strength)


def worn_mask(mask: Image.Image, seed: int, amount: float, cells: int = 28) -> Image.Image:
    """Erode a coverage mask with speckle noise (paint chips / paper wear).

    `amount` in 0..1 sets the lowest-noise tail that gets punched out; the
    transition is soft so chips have slightly feathered edges.
    """
    noise = lowres_noise(CANVAS, cells, seed)
    thr = int(255.0 * max(0.0, min(0.95, amount * 1.6)))
    if thr <= 0:
        return mask
    soft = max(24, thr // 2)
    lut = [0 if v < thr else clamp8(255.0 * (v - thr) / soft) for v in range(256)]
    wear = noise.point(lut)
    return ImageChops.multiply(mask, wear)


# ---------------------------------------------------------------------------
# Posters
# ---------------------------------------------------------------------------

POSTERS = [
    {
        "name": "poster_concert_red",
        "bg": (188, 28, 34),
        "fg": (248, 238, 216),
        "accent": (16, 14, 18),
        "title": "山城之夜",
        "sub": "LIVE · JIEFANGBEI",
        "lines": ["SAT 20:00 · 解放碑", "TICKETS 80 / 120"],
    },
    {
        "name": "poster_noodles_yellow",
        "bg": (246, 194, 30),
        "fg": (146, 22, 20),
        "accent": (28, 20, 14),
        "title": "小面",
        "sub": "NOODLES 24H",
        "lines": ["二两 12 元", "HOT & SPICY"],
    },
    {
        "name": "poster_missing_cat",
        "bg": (240, 236, 224),
        "fg": (32, 30, 28),
        "accent": (160, 30, 30),
        "title": "寻猫",
        "sub": "MISSING CAT",
        "lines": ["橘猫 · ORANGE TABBY", "TEL 138-0000-0000"],
    },
    {
        "name": "poster_sale_starburst",
        "bg": (22, 56, 118),
        "fg": (250, 248, 240),
        "accent": (244, 208, 44),
        "title": "大促",
        "sub": "SALE 50%",
        "lines": ["全场五折", "THIS WEEK ONLY"],
    },
    {
        "name": "poster_tech_blue",
        "bg": (12, 18, 30),
        "fg": (232, 242, 250),
        "accent": (64, 190, 232),
        "title": "雾都数码",
        "sub": "WUDU TECH",
        "lines": ["PHONE · LAPTOP · REPAIR", "解放碑 81 号"],
    },
    {
        "name": "poster_teahouse_green",
        "bg": (24, 92, 66),
        "fg": (238, 236, 214),
        "accent": (244, 206, 86),
        "title": "茶馆",
        "sub": "OLD TEA HOUSE",
        "lines": ["盖碗茶 · 8 元", "SINCE 1988"],
    },
    {
        "name": "poster_movie_noir",
        "bg": (22, 20, 24),
        "fg": (232, 222, 198),
        "accent": (206, 62, 48),
        "title": "雾都疑云",
        "sub": "THE FOG",
        "lines": ["A FILM BY CQ", "IN CINEMAS NOW"],
    },
    {
        "name": "poster_notice_white",
        "bg": (236, 234, 226),
        "fg": (40, 40, 44),
        "accent": (120, 30, 30),
        "title": "通知",
        "sub": "NOTICE",
        "lines": ["NOTICE TO RESIDENTS", "请勿在此停车", "BY DISTRICT OFFICE"],
    },
]


def make_poster(spec: dict) -> tuple[Image.Image, Image.Image]:
    name = spec["name"]
    seed = name_seed(name)
    rng = random.Random(seed)
    S = CANVAS
    rgb = Image.new("RGB", (S, S), spec["bg"])
    draw = ImageDraw.Draw(rgb)

    # Layout variation keyed on the seed.
    style = seed % 4
    margin = 28
    if style == 0:
        # Header band with title, image block, footer lines.
        draw.rectangle((margin, margin, S - margin, margin + 150), fill=spec["accent"])
        font = fit_font(FONT_CJK, spec["title"], S - 2 * margin - 24, 120, 150)
        draw_text_centered(draw, S / 2, margin + 75, spec["title"], font, spec["fg"])
        draw.rectangle((margin, margin + 170, S - margin, S - margin - 120), fill=spec["fg"])
        draw.ellipse(
            (S * 0.22, S * 0.32, S * 0.78, S * 0.88),
            fill=spec["bg"],
            outline=spec["accent"],
            width=10,
        )
    elif style == 1:
        # Big diagonal slash + centred title.
        draw.polygon(
            [(0, S * 0.62), (S, S * 0.38), (S, S * 0.52), (0, S * 0.76)], fill=spec["accent"]
        )
        font = fit_font(FONT_CJK, spec["title"], S - 2 * margin - 16, 190, 220)
        draw_text_centered(draw, S / 2, S * 0.34, spec["title"], font, spec["fg"], 6, spec["accent"])
    elif style == 2:
        # Side stripe + stacked title.
        draw.rectangle((margin, margin, margin + 46, S - margin), fill=spec["accent"])
        font = fit_font(FONT_CJK, spec["title"], S - 140, 160, 200)
        draw_text_centered(draw, S * 0.56, S * 0.30, spec["title"], font, spec["fg"])
    else:
        # Bordered notice.
        draw.rectangle((margin, margin, S - margin, S - margin), outline=spec["fg"], width=12)
        draw.rectangle((margin, margin, S - margin, margin + 104), fill=spec["fg"])
        font = fit_font(FONT_CJK, spec["title"], S - 2 * margin - 30, 84, 130)
        draw_text_centered(draw, S / 2, margin + 52, spec["title"], font, spec["bg"])

    # Subtitle (Latin, uppercase).
    sub_font = fit_font(FONT_LATIN, spec["sub"], S - 2 * margin - 20, 62, 84)
    sub_y = S * 0.80 if style != 3 else S * 0.42
    draw_text_centered(draw, S / 2, sub_y, spec["sub"], sub_font, spec["fg"], 2, spec["accent"])

    # Body lines.
    line_font = fit_font(FONT_CJK, spec["lines"][0], S - 2 * margin - 40, 34, 48)
    for i, line in enumerate(spec["lines"]):
        y = S * 0.88 + i * 42
        if y < S - margin - 10:
            draw_text_centered(draw, S / 2, y, line, line_font, spec["fg"])

    # Barcode block.
    bx = S - margin - 92
    by = S - margin - 92
    draw.rectangle((bx, by, bx + 80, by + 66), fill=(246, 244, 238))
    for i in range(13):
        x = bx + 6 + i * 5
        if rng.random() < 0.7:
            draw.rectangle((x, by + 6, x + 2, by + 60), fill=(18, 18, 20))

    rgb = paper_texture(rgb, seed + 3, 0.22)

    # Coverage mask: slightly irregular paper shape with torn notches.
    alpha = Image.new("L", (S, S), 0)
    adraw = ImageDraw.Draw(alpha)
    poly = [
        (margin, margin + 6),
        (S - margin - 10, margin),
        (S - margin, S - margin - 8),
        (margin + 8, S - margin),
    ]
    adraw.polygon(poly, fill=255)
    # Torn corners / nicks.
    adraw.polygon([(margin, margin + 6), (margin + 70, margin + 4), (margin, margin + 54)], fill=0)
    adraw.polygon(
        [(S - margin, S - margin - 8), (S - margin - 46, S - margin - 4), (S - margin, S - margin - 44)],
        fill=0,
    )
    for _ in range(7):
        edge = rng.randrange(4)
        t = rng.uniform(0.15, 0.85)
        if edge == 0:
            x, y = margin + t * (S - 2 * margin), margin
        elif edge == 1:
            x, y = S - margin, margin + t * (S - 2 * margin)
        elif edge == 2:
            x, y = margin + t * (S - 2 * margin), S - margin
        else:
            x, y = margin, margin + t * (S - 2 * margin)
        r = rng.uniform(8, 22)
        adraw.ellipse((x - r, y - r, x + r, y + r), fill=0)
    alpha = alpha.filter(ImageFilter.GaussianBlur(0.8))
    alpha = worn_mask(alpha, seed + 9, 0.06, 40)

    # Height: paper + faint fold creases.
    height = Image.new("L", (S, S), 168)
    hd = ImageDraw.Draw(height)
    hd.line([(margin, S * 0.5), (S - margin, S * 0.5)], fill=120, width=6)
    hd.line([(S * 0.5, margin), (S * 0.5, S - margin)], fill=132, width=4)
    height = height.filter(ImageFilter.GaussianBlur(3))
    return finalize(rgb, alpha, height, 5.0)


# ---------------------------------------------------------------------------
# Signs (Chinese + Latin lettering, transparent background)
# ---------------------------------------------------------------------------


def make_sign(
    name: str,
    lines: list[str],
    colors: tuple[tuple[int, int, int], tuple[int, int, int], tuple[int, int, int]],
    boxed: bool,
    vertical: bool = False,
) -> tuple[Image.Image, Image.Image]:
    """Transparent sign lettering. `colors` = (fill, outline, bleed)."""
    seed = name_seed(name)
    fill, outline, bleed = colors
    S = CANVAS
    rgb = Image.new("RGB", (S, S), bleed)
    alpha = Image.new("L", (S, S), 0)
    rd = ImageDraw.Draw(rgb)
    ad = ImageDraw.Draw(alpha)

    margin = 26
    if boxed:
        # Sign board: rounded rect panel with outline.
        rd.rounded_rectangle((margin, margin, S - margin, S - margin), 26, fill=outline)
        rd.rounded_rectangle(
            (margin + 14, margin + 14, S - margin - 14, S - margin - 14), 18, fill=bleed
        )
        ad.rounded_rectangle((margin, margin, S - margin, S - margin), 26, fill=255)

    inner = margin + 34 if boxed else 20
    avail = S - 2 * inner
    if vertical:
        # Stack glyphs vertically (one glyph per row).
        n = len(lines)
        cell_h = avail // max(n, 1)
        for i, line in enumerate(lines):
            font = fit_font(FONT_CJK, line, avail, cell_h - 16, 180)
            cy = inner + cell_h * (i + 0.5)
            draw_text_centered(rd, S / 2, cy, line, font, fill, 4, outline)
            draw_text_centered(ad, S / 2, cy, line, font, 255, 4, 255)
    else:
        n = len(lines)
        cell_h = avail // max(n, 1)
        for i, line in enumerate(lines):
            cjk = any(ord(ch) > 0x2E80 for ch in line)
            paths = FONT_CJK if cjk else FONT_LATIN
            font = fit_font(paths, line, avail, int(cell_h * 0.86), 200)
            cy = inner + cell_h * (i + 0.5)
            draw_text_centered(rd, S / 2, cy, line, font, fill, 5, outline)
            draw_text_centered(ad, S / 2, cy, line, font, 255, 5, 255)

    # Weathering: a few chips in the paint.
    alpha = worn_mask(alpha, seed + 11, 0.10, 26)
    alpha = alpha.filter(ImageFilter.GaussianBlur(0.5))

    # Slight emboss height from the alpha (raised letters / board).
    height = Image.new("L", (S, S), 110)
    height.paste(alpha, (0, 0))
    if boxed:
        hd = ImageDraw.Draw(height)
        hd.rounded_rectangle((margin, margin, S - margin, S - margin), 26, outline=190, width=8)
    height = height.filter(ImageFilter.GaussianBlur(1.6))
    return finalize(rgb, alpha, height, 7.0)


SIGN_SPECS = [
    ("sign_noodles_zh", ["面馆", "NOODLES"], ((250, 230, 170), (110, 20, 16), (96, 18, 14)), True, False),
    ("sign_pharmacy_zh", ["药房", "PHARMACY"], ((240, 248, 242), (18, 112, 66), (14, 92, 54)), True, False),
    ("sign_books_zh", ["书局", "BOOKS"], ((246, 236, 206), (36, 42, 92), (28, 32, 76)), False, False),
    ("sign_convenience_zh", ["便利", "24H"], ((250, 250, 246), (214, 48, 36), (176, 34, 26)), True, False),
    ("sign_hotpot_zh", ["火锅", "HOTPOT"], ((255, 220, 120), (140, 22, 14), (112, 16, 10)), False, False),
    ("sign_coffee_en", ["COFFEE"], ((244, 226, 190), (46, 30, 22), (40, 26, 18)), True, False),
    ("sign_bar_en", ["BAR", "酒吧"], ((250, 190, 214), (86, 16, 66), (64, 12, 48)), False, False),
    ("sign_market_zh", ["超市", "MARKET"], ((236, 248, 250), (16, 96, 132), (12, 78, 110)), True, False),
]


# ---------------------------------------------------------------------------
# Stains / grime
# ---------------------------------------------------------------------------


def proc_cell(seed: int, fn) -> Image.Image:
    """Evaluate `fn(u, v, x, y) -> (r, g, b, a)` on a 96x96 grid, upscale."""
    n = 96
    buf = bytearray(n * n * 4)
    k = 0
    for y in range(n):
        v = (y + 0.5) / n
        for x in range(n):
            u = (x + 0.5) / n
            r, g, b, a = fn(u, v, x, y)
            buf[k] = clamp8(r)
            buf[k + 1] = clamp8(g)
            buf[k + 2] = clamp8(b)
            buf[k + 3] = clamp8(a)
            k += 4
    return Image.frombytes("RGBA", (n, n), bytes(buf)).resize(
        (CANVAS, CANVAS), Image.Resampling.BICUBIC
    )


def blob_field(seed: int, scale: float, octaves: int = 3):
    def field(u: float, v: float, x: int, y: int) -> float:
        dx = u - 0.5
        dy = v - 0.5
        r = math.sqrt(dx * dx + dy * dy) * 2.0
        n = fbm(u, v, scale, seed, octaves)
        return max(0.0, 1.0 - r * (0.75 + 0.55 * n)) * (0.55 + 0.45 * n)

    return field


def make_stain(name: str, kind: str) -> tuple[Image.Image, Image.Image]:
    seed = name_seed(name)
    if kind == "grime":
        f = blob_field(seed, 3.2)

        def fn(u, v, x, y):
            m = f(u, v, x, y)
            n = fbm(u, v, 9.0, seed + 7)
            a = smoothstep(0.16, 0.55, m) * (0.55 + 0.45 * n)
            tone = 34 + 34 * n
            return tone * 0.95, tone * 0.92, tone * 0.84, a * 190

    elif kind == "water_ring":
        def fn(u, v, x, y):
            dx = u - 0.5
            dy = v - 0.5
            r = math.sqrt(dx * dx + dy * dy) * 2.0
            n = fbm(u, v, 4.5, seed, 3)
            ring = math.exp(-(((r - (0.62 + 0.10 * n)) / 0.055) ** 2))
            inner = 0.10 * (1.0 - smoothstep(0.0, 0.62, r))
            a = min(1.0, (ring * 0.85 + inner) * (0.6 + 0.4 * n))
            tone = 58 + 26 * n
            return tone, tone - 2, tone - 8, a * 150

    elif kind == "gum":
        def fn(u, v, x, y):
            best = 0.0
            for i in range(14):
                cx = ihash01(i, 3, seed)
                cy = ihash01(i, 7, seed)
                rr = 0.025 + 0.035 * ihash01(i, 11, seed)
                d = math.hypot(u - cx, v - cy) / rr
                best = max(best, 1.0 - smoothstep(0.65, 1.0, d))
            n = fbm(u, v, 12.0, seed + 5)
            tone = 46 + 40 * n
            return tone, tone, tone * 0.96, best * 205

    elif kind == "rust_drip":
        def fn(u, v, x, y):
            # Vertical streaks starting near the top edge.
            streak = 0.0
            for i in range(9):
                cx = ihash01(i, 21, seed)
                w = 0.025 + 0.05 * ihash01(i, 23, seed)
                length = 0.35 + 0.55 * ihash01(i, 27, seed)
                if v < length:
                    wob = 0.04 * math.sin(v * 14.0 + i * 1.7)
                    d = abs(u - cx - wob) / w
                    streak = max(streak, (1.0 - smoothstep(0.4, 1.0, d)) * (1.0 - v / length))
            n = fbm(u, v, 7.0, seed + 3)
            a = clamp01(streak * (0.65 + 0.35 * n))
            return 112 + 40 * n, 62 + 20 * n, 30 + 10 * n, a * 190

    elif kind == "leaf_litter":
        def fn(u, v, x, y):
            best = 0.0
            tone = 0.0
            for i in range(26):
                cx = ihash01(i, 31, seed)
                cy = ihash01(i, 37, seed)
                ang = ihash01(i, 41, seed) * math.tau
                ln = 0.035 + 0.04 * ihash01(i, 43, seed)
                wd = ln * 0.42
                du = u - cx
                dv = v - cy
                lx = du * math.cos(ang) + dv * math.sin(ang)
                ly = -du * math.sin(ang) + dv * math.cos(ang)
                d = (lx / ln) ** 2 + (ly / wd) ** 2
                if d < 1.0:
                    vv = 1.0 - d
                    if vv > best:
                        best = vv
                        tone = ihash01(i, 47, seed)
            if best <= 0.0:
                return 40, 38, 26, 0
            r = 70 + 100 * tone
            g = 78 + 52 * tone
            b = 26 + 20 * tone
            return r, g, b, smoothstep(0.0, 0.35, best) * 220

    elif kind == "food_spill":
        f = blob_field(seed, 5.0)

        def fn(u, v, x, y):
            m = f(u, v, x, y)
            n = fbm(u, v, 13.0, seed + 9)
            a = smoothstep(0.24, 0.6, m) * (0.5 + 0.5 * n)
            return 86 + 34 * n, 56 + 22 * n, 30 + 12 * n, a * 185

    elif kind == "paint_drip":
        def fn(u, v, x, y):
            streak = 0.0
            for i in range(7):
                cx = 0.12 + 0.76 * ihash01(i, 51, seed)
                w = 0.02 + 0.045 * ihash01(i, 53, seed)
                length = 0.4 + 0.55 * ihash01(i, 57, seed)
                if v < length:
                    d = abs(u - cx) / w
                    streak = max(streak, (1.0 - smoothstep(0.35, 1.0, d)) * (1.0 - v / length))
            n = fbm(u, v, 8.0, seed + 5)
            a = clamp01(streak * (0.7 + 0.3 * n))
            return 214 + 20 * n, 212 + 20 * n, 204 + 18 * n, a * 200

    elif kind == "moss":
        f = blob_field(seed, 6.0)

        def fn(u, v, x, y):
            m = f(u, v, x, y)
            n = fbm(u, v, 16.0, seed + 4)
            a = smoothstep(0.2, 0.55, m) * (0.5 + 0.5 * n)
            return 58 + 40 * n, 86 + 46 * n, 40 + 22 * n, a * 190

    else:  # soot / default dark stain
        f = blob_field(seed, 3.6)

        def fn(u, v, x, y):
            m = f(u, v, x, y)
            n = fbm(u, v, 10.0, seed + 2)
            a = smoothstep(0.15, 0.5, m) * (0.5 + 0.5 * n)
            tone = 24 + 26 * n
            return tone, tone, tone * 1.04, a * 200

    img = proc_cell(seed, fn)
    rgb = img.convert("RGB")
    alpha = img.getchannel("A")
    # Stains are flat on the surface: faint relief only.
    height = alpha.filter(ImageFilter.GaussianBlur(4.0))
    return finalize(rgb, alpha, height, 2.2)


def clamp01(v: float) -> float:
    return 0.0 if v < 0.0 else (1.0 if v > 1.0 else v)


# ---------------------------------------------------------------------------
# Oil patches
# ---------------------------------------------------------------------------


def make_oil(name: str, kind: str) -> tuple[Image.Image, Image.Image]:
    seed = name_seed(name)
    f = blob_field(seed, 4.0)
    if kind == "rainbow":
        def fn(u, v, x, y):
            m = f(u, v, x, y)
            n = fbm(u, v, 11.0, seed + 4)
            a = smoothstep(0.18, 0.5, m) * (0.6 + 0.4 * n)
            hue = 0.5 + 0.5 * math.sin((u * 5.0 + v * 3.0 + n * 2.0) * math.pi)
            r = 14 + 28 * hue
            g = 14 + 24 * (1.0 - hue)
            b = 22 + 40 * hue
            return r, g, b, a * 225
    elif kind == "drip_trail":
        def fn(u, v, x, y):
            # Straight-ish smear along u with ragged edges and a soft tail.
            wob = 0.5 + 0.05 * math.sin(u * 6.0 + seed % 7)
            band = 1.0 - smoothstep(0.10, 0.30, abs(v - wob))
            taper = smoothstep(0.0, 0.10, u) * (1.0 - smoothstep(0.78, 1.0, u))
            n = fbm(u, v, 8.0, seed + 2)
            a = band * taper * (0.55 + 0.45 * n)
            tone = 12 + 18 * n
            return tone, tone, tone + 8, a * 220
    else:
        def fn(u, v, x, y):
            m = f(u, v, x, y)
            n = fbm(u, v, 12.0, seed + 6)
            a = smoothstep(0.2, 0.52, m) * (0.65 + 0.35 * n)
            tone = 10 + 16 * n
            return tone, tone + 1, tone + 6, a * 228

    img = proc_cell(seed, fn)
    rgb = img.convert("RGB")
    alpha = img.getchannel("A")
    height = alpha.filter(ImageFilter.GaussianBlur(3.0))
    return finalize(rgb, alpha, height, 3.0)


# ---------------------------------------------------------------------------
# Tire marks
# ---------------------------------------------------------------------------


def make_tire(name: str, kind: str) -> tuple[Image.Image, Image.Image]:
    seed = name_seed(name)
    rng = random.Random(seed)
    S = CANVAS
    rgb = Image.new("RGB", (S, S), (22, 22, 24))
    alpha = Image.new("L", (S, S), 0)
    ad = ImageDraw.Draw(alpha)

    def streak(y_base: float, thickness: float, amp: float, phase: float, x0: int, x1: int) -> None:
        pts = []
        steps = 24
        for i in range(steps + 1):
            t = i / steps
            x = x0 + (x1 - x0) * t
            y = y_base + amp * math.sin(t * math.tau * 1.4 + phase) + rng.uniform(-2.0, 2.0)
            pts.append((x, y))
        # Draw as a chain of soft ellipses so the width varies naturally.
        for i, (x, y) in enumerate(pts):
            t = i / max(len(pts) - 1, 1)
            fade = math.sin(math.pi * min(1.0, max(0.0, t * 1.1 + 0.05))) ** 0.5
            r = thickness * (0.55 + 0.45 * fade)
            ad.ellipse((x - r * 2.2, y - r, x + r * 2.2, y + r), fill=int(200 * fade + 30))

    if kind == "single":
        streak(S * 0.50, 18, 7, 0.4, 8, S - 8)
    elif kind == "double":
        streak(S * 0.38, 15, 6, 0.2, 8, S - 8)
        streak(S * 0.62, 15, 6, 0.2, 8, S - 8)
    elif kind == "skid_curve":
        streak(S * 0.40, 17, 46, 0.0, 8, S - 8)
        streak(S * 0.60, 15, 38, 0.5, 8, S - 8)
    else:  # short broken
        streak(S * 0.50, 16, 5, 0.9, S * 0.18, S * 0.82)

    # Rubber tread texture: punch fine breaks along the streaks.
    noise = lowres_noise(S, 64, seed + 3)
    lut = [255 if v > 74 else int(255 * (v / 74.0) ** 2) for v in range(256)]
    alpha = ImageChops.multiply(alpha, noise.point(lut))
    alpha = alpha.filter(ImageFilter.GaussianBlur(2.4))
    alpha = alpha.point(lambda v: int(min(255, v * 1.15)))

    height = Image.new("L", (S, S), 160)
    height = ImageChops.subtract(height, alpha.point(lambda v: v // 2))
    return finalize(rgb, alpha, height, 3.0)


# ---------------------------------------------------------------------------
# Cracks
# ---------------------------------------------------------------------------


def make_crack(name: str, kind: str) -> tuple[Image.Image, Image.Image]:
    seed = name_seed(name)
    rng = random.Random(seed)
    S = CANVAS
    rgb = Image.new("RGB", (S, S), (26, 24, 22))
    alpha = Image.new("L", (S, S), 0)
    ad = ImageDraw.Draw(alpha)

    def walk(x: float, y: float, ang: float, length: float, width: int, depth: int) -> None:
        pts = [(x, y)]
        steps = max(4, int(length / 18))
        for i in range(steps):
            ang += rng.uniform(-0.42, 0.42)
            step = length / steps
            x += math.cos(ang) * step
            y += math.sin(ang) * step
            pts.append((x, y))
            if depth > 0 and rng.random() < 0.16:
                branch_ang = ang + rng.choice([-1, 1]) * rng.uniform(0.5, 1.1)
                walk(x, y, branch_ang, length * rng.uniform(0.25, 0.5), max(2, width - 1), depth - 1)
        w = width
        ad.line(pts, fill=255, width=w, joint="curve")
        for px, py in pts:
            r = w * 0.55
            ad.ellipse((px - r, py - r, px + r, py + r), fill=255)

    if kind == "single_long":
        walk(S * 0.06, S * 0.42, 0.22, S * 0.92, 7, 2)
    elif kind == "branching":
        walk(S * 0.08, S * 0.30, 0.55, S * 0.78, 8, 3)
    elif kind == "spider":
        for i in range(5):
            walk(S * 0.5, S * 0.5, i * 1.256 + rng.uniform(-0.2, 0.2), S * 0.48, 6, 1)
    elif kind == "pothole_edge":
        walk(S * 0.10, S * 0.32, 0.10, S * 0.72, 8, 2)
        walk(S * 0.18, S * 0.70, 0.85, S * 0.55, 6, 2)
        walk(S * 0.70, S * 0.20, 1.25, S * 0.5, 5, 1)
    elif kind == "paver_seam":
        # Straight-ish joint with hairline spurs.
        pts = [(S * 0.08, S * 0.18), (S * 0.92, S * 0.82)]
        ad.line(pts, fill=255, width=6)
        walk(S * 0.35, S * 0.42, 0.2, S * 0.35, 4, 1)
        walk(S * 0.62, S * 0.64, -1.0, S * 0.28, 4, 1)
    elif kind == "hairline_diag":
        walk(S * 0.12, S * 0.16, 0.9, S * 0.9, 3, 1)
    elif kind == "corner_network":
        walk(S * 0.5, S * 0.04, 1.35, S * 0.6, 6, 2)
        walk(S * 0.04, S * 0.55, 0.35, S * 0.8, 5, 2)
        walk(S * 0.55, S * 0.55, 0.8, S * 0.5, 4, 1)
    else:  # wall_vertical
        walk(S * 0.5, S * 0.06, 1.5, S * 0.88, 6, 2)

    # Chipped edges: faint halo under the dark core.
    halo = alpha.filter(ImageFilter.GaussianBlur(3.5)).point(lambda v: int(v * 0.55))
    alpha = ImageChops.lighter(alpha, halo)
    alpha = alpha.filter(ImageFilter.GaussianBlur(0.7))

    # Height: crack recessed below the surrounding surface.
    height = Image.new("L", (S, S), 176)
    groove = alpha.filter(ImageFilter.GaussianBlur(1.6))
    height = ImageChops.subtract(height, groove.point(lambda v: int(v * 0.85)))
    return finalize(rgb, alpha, height, 14.0)


# ---------------------------------------------------------------------------
# Road paint
# ---------------------------------------------------------------------------


def make_road_paint(name: str, kind: str, color: tuple[int, int, int]) -> tuple[Image.Image, Image.Image]:
    seed = name_seed(name)
    S = CANVAS
    rgb = Image.new("RGB", (S, S), color)
    alpha = Image.new("L", (S, S), 0)
    ad = ImageDraw.Draw(alpha)
    margin = 18

    if kind == "arrow_straight":
        ad.polygon(
            [
                (S * 0.44, S * 0.86),
                (S * 0.56, S * 0.86),
                (S * 0.56, S * 0.42),
                (S * 0.74, S * 0.42),
                (S * 0.50, S * 0.12),
                (S * 0.26, S * 0.42),
                (S * 0.44, S * 0.42),
            ],
            fill=255,
        )
    elif kind == "arrow_left":
        ad.polygon(
            [
                (S * 0.50, S * 0.86),
                (S * 0.62, S * 0.86),
                (S * 0.62, S * 0.52),
                (S * 0.40, S * 0.52),
                (S * 0.40, S * 0.68),
                (S * 0.14, S * 0.44),
                (S * 0.40, S * 0.20),
                (S * 0.40, S * 0.36),
                (S * 0.78, S * 0.36),
                (S * 0.78, S * 0.52),
                (S * 0.50, S * 0.52),
            ],
            fill=255,
        )
    elif kind == "arrow_right":
        ad.polygon(
            [
                (S * 0.50, S * 0.86),
                (S * 0.38, S * 0.86),
                (S * 0.38, S * 0.52),
                (S * 0.60, S * 0.52),
                (S * 0.60, S * 0.68),
                (S * 0.86, S * 0.44),
                (S * 0.60, S * 0.20),
                (S * 0.60, S * 0.36),
                (S * 0.22, S * 0.36),
                (S * 0.22, S * 0.52),
                (S * 0.50, S * 0.52),
            ],
            fill=255,
        )
    elif kind == "line_dash":
        # A dashed stripe along u (image x).
        y = S * 0.5
        for i in range(3):
            x0 = margin + i * (S - 2 * margin) / 3 + 8
            x1 = x0 + (S - 2 * margin) / 3 - 26
            ad.rounded_rectangle((x0, y - 20, x1, y + 20), 6, fill=255)
    elif kind == "zebra":
        # Bars long along u (traffic direction), stacked across v.
        bars = 5
        pitch = (S - 2 * margin) / bars
        for i in range(bars):
            y0 = margin + i * pitch + pitch * 0.18
            y1 = margin + i * pitch + pitch * 0.62
            ad.rectangle((margin, y0, S - margin, y1), fill=255)
    elif kind in ("text_man", "text_stop"):
        glyph = "慢" if kind == "text_man" else "停"
        font = fit_font(FONT_CJK, glyph, 300, 300, 300)
        # Draw upright glyph on a temp mask, stretch along u, rotate so the
        # glyph's vertical axis follows the travel direction (u).
        tmp = Image.new("L", (S, S), 0)
        td = ImageDraw.Draw(tmp)
        draw_text_centered(td, S / 2, S / 2, glyph, font, 255, 0, 255)
        bbox = tmp.getbbox() or (0, 0, S, S)
        glyph_img = tmp.crop(bbox)
        gw, gh = glyph_img.size
        # Stretched 1.9x along the road (u) after rotation: target (h, w).
        target_w = int(S * 0.78)
        target_h = min(int(S * 0.86), int(target_w * (gh / max(gw, 1)) * 0.62))
        glyph_img = glyph_img.resize((target_h, target_w), Image.Resampling.LANCZOS)
        glyph_img = glyph_img.rotate(90, expand=True)
        layer = Image.new("L", (S, S), 0)
        layer.paste(
            glyph_img,
            ((S - glyph_img.width) // 2, (S - glyph_img.height) // 2),
        )
        alpha = layer
    else:  # "solid_bar" / fallback
        ad.rectangle((margin, S * 0.44, S - margin, S * 0.56), fill=255)

    # Paint wear: aggregate chips, heavier at the edges.
    noise = lowres_noise(S, 48, seed + 2)
    edge = Image.new("L", (S, S), 0)
    ed = ImageDraw.Draw(edge)
    ed.rectangle((margin - 8, margin - 8, S - margin + 8, S - margin + 8), fill=255)
    edge = edge.filter(ImageFilter.GaussianBlur(18))
    edge_n = ImageChops.multiply(noise, edge)
    lut = [255 if v > 54 else int(255 * (v / 54.0) ** 2.0) for v in range(256)]
    alpha = ImageChops.multiply(alpha, edge_n.point(lut))
    alpha = ImageChops.multiply(alpha, noise.point([255 if v > 20 else 0 for v in range(256)]))
    alpha = alpha.filter(ImageFilter.GaussianBlur(0.8))

    height = Image.new("L", (S, S), 150)
    height = ImageChops.add(height, alpha.point(lambda v: int(v * 0.16)))
    height = height.filter(ImageFilter.GaussianBlur(1.2))
    return finalize(rgb, alpha, height, 6.0)


# ---------------------------------------------------------------------------
# Manhole covers
# ---------------------------------------------------------------------------


def make_manhole(name: str, kind: str) -> tuple[Image.Image, Image.Image]:
    seed = name_seed(name)
    S = CANVAS
    iron = (58, 56, 54)
    rgb = Image.new("RGB", (S, S), iron)
    draw = ImageDraw.Draw(rgb)
    alpha = Image.new("L", (S, S), 0)
    ad = ImageDraw.Draw(alpha)
    height = Image.new("L", (S, S), 90)
    hd = ImageDraw.Draw(height)

    cx = cy = S / 2
    if kind == "cast_iron_round":
        R = S * 0.45
        draw.ellipse((cx - R, cy - R, cx + R, cy + R), fill=(64, 62, 60), outline=(34, 32, 30), width=16)
        draw.ellipse((cx - R * 0.82, cy - R * 0.82, cx + R * 0.82, cy + R * 0.82), fill=(52, 50, 48))
        ad.ellipse((cx - R, cy - R, cx + R, cy + R), fill=255)
        hd.ellipse((cx - R, cy - R, cx + R, cy + R), fill=170)
        hd.ellipse((cx - R * 0.82, cy - R * 0.82, cx + R * 0.82, cy + R * 0.82), fill=110)
        # Concentric + radial pattern.
        for rr in (0.62, 0.40, 0.20):
            w = int(S * rr * 2)
            draw.ellipse((cx - w / 2, cy - w / 2, cx + w / 2, cy + w / 2), outline=(30, 28, 26), width=7)
            hd.ellipse((cx - w / 2, cy - w / 2, cx + w / 2, cy + w / 2), outline=70, width=9)
        for i in range(12):
            ang = i * math.tau / 12
            x0 = cx + math.cos(ang) * R * 0.22
            y0 = cy + math.sin(ang) * R * 0.22
            x1 = cx + math.cos(ang) * R * 0.80
            y1 = cy + math.sin(ang) * R * 0.80
            draw.line((x0, y0, x1, y1), fill=(32, 30, 28), width=6)
            hd.line((x0, y0, x1, y1), fill=72, width=8)
        for i in range(6):
            ang = i * math.tau / 6 + 0.3
            bx = cx + math.cos(ang) * R * 0.90
            by = cy + math.sin(ang) * R * 0.90
            draw.ellipse((bx - 8, by - 8, bx + 8, by + 8), fill=(88, 86, 82))
            hd.ellipse((bx - 8, by - 8, bx + 8, by + 8), fill=190)
    elif kind == "square_utility":
        m = S * 0.08
        draw.rectangle((m, m, S - m, S - m), fill=(62, 60, 58), outline=(32, 30, 28), width=14)
        ad.rectangle((m, m, S - m, S - m), fill=255)
        hd.rectangle((m, m, S - m, S - m), fill=170)
        hd.rectangle((m + 18, m + 18, S - m - 18, S - m - 18), fill=108)
        for i in range(1, 5):
            t = m + (S - 2 * m) * i / 5
            draw.line((t, m + 20, t, S - m - 20), fill=(30, 28, 26), width=8)
            hd.line((t, m + 20, t, S - m - 20), fill=64, width=10)
            draw.line((m + 20, t, S - m - 20, t), fill=(30, 28, 26), width=8)
            hd.line((m + 20, t, S - m - 20, t), fill=64, width=10)
        draw.rectangle((S * 0.38, S * 0.44, S * 0.62, S * 0.56), fill=(96, 92, 86))
        hd.rectangle((S * 0.38, S * 0.44, S * 0.62, S * 0.56), fill=205)
    elif kind == "drain_grate":
        m = S * 0.06
        draw.rounded_rectangle((m, S * 0.16, S - m, S * 0.84), 14, fill=(54, 52, 50), outline=(28, 26, 24), width=12)
        ad.rounded_rectangle((m, S * 0.16, S - m, S * 0.84), 14, fill=255)
        hd.rounded_rectangle((m, S * 0.16, S - m, S * 0.84), 14, fill=180)
        slots = 7
        for i in range(slots):
            x0 = m + 30 + i * (S - 2 * m - 44) / slots
            x1 = x0 + (S - 2 * m - 44) / slots * 0.55
            draw.rounded_rectangle((x0, S * 0.24, x1, S * 0.76), 10, fill=(12, 12, 13))
            ad.rounded_rectangle((x0, S * 0.24, x1, S * 0.76), 10, fill=0)
            hd.rounded_rectangle((x0, S * 0.24, x1, S * 0.76), 10, fill=30)
    else:  # water_valve
        R = S * 0.36
        draw.ellipse((cx - R, cy - R, cx + R, cy + R), fill=(60, 58, 56), outline=(30, 28, 26), width=12)
        ad.ellipse((cx - R, cy - R, cx + R, cy + R), fill=255)
        hd.ellipse((cx - R, cy - R, cx + R, cy + R), fill=175)
        draw.rectangle((cx - 26, cy - 26, cx + 26, cy + 26), fill=(104, 98, 88), outline=(30, 28, 26), width=6)
        hd.rectangle((cx - 26, cy - 26, cx + 26, cy + 26), fill=215)
        for i in range(4):
            ang = i * math.pi / 2 + math.pi / 4
            draw.line(
                (cx + math.cos(ang) * 30, cy + math.sin(ang) * 30, cx + math.cos(ang) * R * 0.78, cy + math.sin(ang) * R * 0.78),
                fill=(34, 32, 30),
                width=9,
            )
            hd.line(
                (cx + math.cos(ang) * 30, cy + math.sin(ang) * 30, cx + math.cos(ang) * R * 0.78, cy + math.sin(ang) * R * 0.78),
                fill=80,
                width=10,
            )

    # Rust/wear noise and grime.
    n = lowres_noise(S, 40, seed + 5)
    rgb = Image.blend(rgb, ImageChops.multiply(rgb, Image.merge("RGB", (n, n, n))), 0.35)
    # Slight rim dirt.
    alpha = alpha.filter(ImageFilter.GaussianBlur(1.2))
    height = height.filter(ImageFilter.GaussianBlur(1.5))
    return finalize(rgb, alpha, height, 15.0)


# ---------------------------------------------------------------------------
# Graffiti
# ---------------------------------------------------------------------------


def make_graffiti(name: str, kind: str, color: tuple[int, int, int]) -> tuple[Image.Image, Image.Image]:
    seed = name_seed(name)
    rng = random.Random(seed)
    S = CANVAS
    rgb = Image.new("RGB", (S, S), color)
    draw = ImageDraw.Draw(rgb)
    alpha = Image.new("L", (S, S), 0)
    ad = ImageDraw.Draw(alpha)
    accent = tuple(max(0, min(255, 255 - c)) for c in color)

    if kind == "tag_text":
        text = "雾都" if seed % 2 == 0 else "CQ"
        paths = FONT_CJK if any(ord(ch) > 0x2E80 for ch in text) else FONT_LATIN
        font = fit_font(paths, text, S - 90, S - 160, 240)
        # Spray outline + fill.
        outline_mask = Image.new("L", (S, S), 0)
        od = ImageDraw.Draw(outline_mask)
        draw_text_centered(od, S / 2, S / 2, text, font, 255, 26, 255)
        fill_mask = Image.new("L", (S, S), 0)
        fd = ImageDraw.Draw(fill_mask)
        draw_text_centered(fd, S / 2, S / 2, text, font, 255)
        rgb.paste(accent, (0, 0, S, S), fill_mask)
        alpha = ImageChops.lighter(outline_mask, fill_mask)
        # Drips.
        drip_mask = Image.new("L", (S, S), 0)
        dd = ImageDraw.Draw(drip_mask)
        for _ in range(5):
            x = rng.uniform(S * 0.2, S * 0.8)
            y0 = rng.uniform(S * 0.55, S * 0.72)
            y1 = y0 + rng.uniform(30, 90)
            dd.line((x, y0, x, y1), fill=255, width=7)
        alpha = ImageChops.lighter(alpha, drip_mask)
    elif kind == "sticker_arrow":
        # Bold arrow + ring sticker.
        ad.polygon(
            [
                (S * 0.16, S * 0.56),
                (S * 0.50, S * 0.56),
                (S * 0.50, S * 0.34),
                (S * 0.84, S * 0.62),
                (S * 0.50, S * 0.86),
                (S * 0.50, S * 0.70),
                (S * 0.16, S * 0.70),
            ],
            fill=255,
        )
        ad.ellipse((S * 0.10, S * 0.16, S * 0.46, S * 0.52), outline=255, width=16)
    else:  # smiley
        R = S * 0.34
        cx = cy = S / 2
        ad.ellipse((cx - R, cy - R, cx + R, cy + R), outline=255, width=22)
        ad.ellipse((cx - R * 0.42, cy - R * 0.36, cx - R * 0.18, cy - R * 0.08), fill=255)
        ad.ellipse((cx + R * 0.18, cy - R * 0.36, cx + R * 0.42, cy - R * 0.08), fill=255)
        ad.arc((cx - R * 0.62, cy - R * 0.28, cx + R * 0.62, cy + R * 0.72), 20, 160, fill=255, width=22)

    # Spray halo + soft edges.
    halo = alpha.filter(ImageFilter.GaussianBlur(7)).point(lambda v: int(v * 0.35))
    alpha = ImageChops.lighter(alpha.filter(ImageFilter.GaussianBlur(1.4)), halo)
    alpha = worn_mask(alpha, seed + 4, 0.16, 30)
    height = Image.new("L", (S, S), 150)
    height = ImageChops.add(height, alpha.point(lambda v: int(v * 0.12)))
    return finalize(rgb, alpha, height.filter(ImageFilter.GaussianBlur(2.0)), 5.0)


# ---------------------------------------------------------------------------
# Cell table: (col, row, name, category, generator, manifest metadata)
# ---------------------------------------------------------------------------

# Each entry: (name, category, builder_name, args, world_size_m, opacity, roughness, notes)
CELLS = []


def add(col, row, name, category, builder, args, world_size, opacity, roughness, notes):
    CELLS.append(
        {
            "name": name,
            "cell": [col, row],
            "category": category,
            "builder": builder,
            "args": args,
            "world_size_m": world_size,
            "opacity": opacity,
            "roughness": roughness,
            "notes": notes,
        }
    )


def build_cell_table() -> None:
    CELLS.clear()
    # Row 0: posters.
    for col, spec in enumerate(POSTERS):
        add(col, 0, spec["name"], "poster", "poster", (spec,), 1.4, 1.0, 0.78,
            "paper poster, torn edges, grime wear")

    # Row 1: signs (Chinese + Latin lettering, transparent background).
    for col, (name, lines, colors, boxed, vertical) in enumerate(SIGN_SPECS):
        add(col, 1, name, "sign", "sign", (name, lines, colors, boxed, vertical), 2.0, 0.95, 0.52,
            "sign lettering with transparent background")

    # Row 2: stains / grime.
    stains = [
        ("stain_grime_patch_01", "grime", 2.8, 0.86, 0.92),
        ("stain_grime_patch_02", "grime", 3.0, 0.84, 0.92),
        ("stain_water_ring", "water_ring", 2.0, 0.74, 0.86),
        ("stain_gum_spots", "gum", 1.4, 0.80, 0.90),
        ("stain_rust_drip", "rust_drip", 1.8, 0.82, 0.90),
        ("stain_leaf_litter", "leaf_litter", 2.2, 0.88, 0.94),
        ("stain_food_spill", "food_spill", 1.6, 0.82, 0.90),
        ("stain_paint_drip", "paint_drip", 1.6, 0.76, 0.78),
    ]
    for col, (name, kind, ws, op, ro) in enumerate(stains):
        add(col, 2, name, "stain", "stain", (name, kind), ws, op, ro, f"{kind} ground stain")

    # Row 3: oil patches + tire marks.
    oils = [
        ("oil_patch_dark_01", "patch", 2.0, 0.88, 0.26),
        ("oil_patch_dark_02", "patch", 2.4, 0.86, 0.24),
        ("oil_stain_rainbow", "rainbow", 1.8, 0.84, 0.22),
        ("oil_drip_trail", "drip_trail", 2.6, 0.86, 0.30),
    ]
    for col, (name, kind, ws, op, ro) in enumerate(oils):
        add(col, 3, name, "oil", "oil", (name, kind), ws, op, ro, "glossy oil patch (low roughness)")

    tires = [
        ("tire_mark_single_01", "single", 3.6, 0.82, 0.60),
        ("tire_mark_double_01", "double", 4.0, 0.82, 0.60),
        ("tire_mark_skid_curve", "skid_curve", 4.4, 0.84, 0.58),
        ("tire_mark_short", "short", 2.8, 0.78, 0.62),
    ]
    for i, (name, kind, ws, op, ro) in enumerate(tires):
        add(4 + i, 3, name, "tire", "tire", (name, kind), ws, op, ro,
            "rubber streak along travel direction (u)")

    # Row 4: cracks.
    cracks = [
        ("crack_single_long", "single_long", 3.0, 0.88, 0.92),
        ("crack_branching", "branching", 3.2, 0.88, 0.92),
        ("crack_spider_web", "spider", 2.4, 0.86, 0.92),
        ("crack_pothole_edge", "pothole_edge", 3.2, 0.88, 0.92),
        ("crack_paver_seam", "paver_seam", 2.8, 0.84, 0.92),
        ("crack_hairline_diag", "hairline_diag", 2.6, 0.80, 0.92),
        ("crack_corner_network", "corner_network", 3.0, 0.86, 0.92),
        ("crack_wall_vertical", "wall_vertical", 2.6, 0.86, 0.92),
    ]
    for col, (name, kind, ws, op, ro) in enumerate(cracks):
        add(col, 4, name, "crack", "crack", (name, kind), ws, op, ro, f"{kind} crack with recessed normal")

    # Row 5: road paint.
    road = [
        ("road_arrow_straight_white", "arrow_straight", (238, 236, 228), 2.8, 0.92, 0.72),
        ("road_arrow_left_white", "arrow_left", (238, 236, 228), 2.8, 0.92, 0.72),
        ("road_arrow_right_white", "arrow_right", (238, 236, 228), 2.8, 0.92, 0.72),
        ("road_line_yellow_dash", "line_dash", (228, 184, 32), 3.0, 0.90, 0.72),
        ("road_line_white_dash", "line_dash", (238, 236, 228), 3.0, 0.90, 0.72),
        ("road_zebra_fragment", "zebra", (238, 236, 228), 3.0, 0.90, 0.72),
        ("road_text_man", "text_man", (238, 236, 228), 3.2, 0.92, 0.72),
        ("road_text_stop", "text_stop", (238, 236, 228), 3.2, 0.92, 0.72),
    ]
    for col, (name, kind, color, ws, op, ro) in enumerate(road):
        add(col, 5, name, "road_paint", "road_paint", (name, kind, color), ws, op, ro,
            "worn road marking paint")

    # Row 6: manhole covers + graffiti.
    manholes = [
        ("manhole_cast_iron_round", "cast_iron_round", 0.9, 1.0, 0.50),
        ("manhole_square_utility", "square_utility", 0.9, 1.0, 0.52),
        ("manhole_drain_grate", "drain_grate", 0.8, 1.0, 0.48),
        ("manhole_water_valve", "water_valve", 0.8, 1.0, 0.52),
    ]
    for col, (name, kind, ws, op, ro) in enumerate(manholes):
        add(col, 6, name, "manhole", "manhole", (name, kind), ws, op, ro,
            "cast-iron cover with raised rim normal")

    graffiti = [
        ("graffiti_tag_cyan", "tag_text", (34, 204, 228), 2.0, 0.86, 0.82),
        ("graffiti_tag_magenta", "tag_text", (224, 46, 162), 2.0, 0.86, 0.82),
        ("graffiti_arrow_sticker", "sticker_arrow", (242, 210, 44), 1.6, 0.88, 0.80),
        ("graffiti_smiley", "smiley", (236, 232, 220), 1.4, 0.84, 0.82),
    ]
    for i, (name, kind, color, ws, op, ro) in enumerate(graffiti):
        add(4 + i, 6, name, "graffiti", "graffiti", (name, kind, color), ws, op, ro,
            "spray paint tag with soft halo")


def render_cell(spec: dict) -> tuple[Image.Image, Image.Image]:
    b = spec["builder"]
    args = spec["args"]
    if b == "poster":
        return make_poster(args[0])
    if b == "sign":
        return make_sign(*args)
    if b == "stain":
        return make_stain(*args)
    if b == "oil":
        return make_oil(*args)
    if b == "tire":
        return make_tire(*args)
    if b == "crack":
        return make_crack(*args)
    if b == "road_paint":
        return make_road_paint(*args)
    if b == "manhole":
        return make_manhole(*args)
    if b == "graffiti":
        return make_graffiti(*args)
    raise ValueError(f"unknown builder {b}")


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def build_manifest(albedo_path: Path, normal_path: Path) -> dict:
    cells = []
    for spec in sorted(CELLS, key=lambda c: c["cell"][1] * GRID + c["cell"][0]):
        col, row = spec["cell"]
        cells.append(
            {
                "name": spec["name"],
                "cell": [col, row],
                "cell_index": row * GRID + col,
                "atlas_rect": [col / GRID, row / GRID, 1.0 / GRID, 1.0 / GRID],
                "world_size_m": spec["world_size_m"],
                "opacity": spec["opacity"],
                "roughness": spec["roughness"],
                "category": spec["category"],
                "notes": spec["notes"],
            }
        )
    used = {(c["cell"][0], c["cell"][1]) for c in CELLS}
    unused = [
        [col, row]
        for row in range(GRID)
        for col in range(GRID)
        if (col, row) not in used
    ]
    return {
        "schema_version": SCHEMA_VERSION,
        "generator": GENERATOR,
        "contract": "tools/fixtures/v031_visual_contract.json",
        "seed": SEED,
        "atlas": {
            "size": [ATLAS, ATLAS],
            "grid": [GRID, GRID],
            "cell_px": CELL,
            "cell_index": "row-major, index = row * 8 + col; (col, row) with row 0 at the top of the atlas",
            "cell_uv": "u = (col + u_local) / 8, v = (row + v_local) / 8; v=0 at top of cell (image space)",
            "albedo": {
                "path": "assets/textures/decals/decal_atlas_albedo.png",
                "format": "PNG RGBA, sRGB, alpha = coverage mask",
                "width": ATLAS,
                "height": ATLAS,
                "sha256": sha256_file(albedo_path),
            },
            "normal": {
                "path": "assets/textures/decals/decal_atlas_normal.png",
                "format": "PNG RGB, linear, OpenGL +Y up",
                "width": ATLAS,
                "height": ATLAS,
                "sha256": sha256_file(normal_path),
            },
        },
        "categories": CATEGORIES,
        "cells": cells,
        "unused_cells": unused,
    }


def main() -> int:
    build_cell_table()
    OUT_DIR.mkdir(parents=True, exist_ok=True)

    albedo_atlas = Image.new("RGBA", (ATLAS, ATLAS), (0, 0, 0, 0))
    normal_atlas = Image.new("RGB", (ATLAS, ATLAS), FLAT_NORMAL)

    for spec in CELLS:
        col, row = spec["cell"]
        albedo, normal = render_cell(spec)
        assert albedo.size == (CELL, CELL) and normal.size == (CELL, CELL)
        albedo_atlas.paste(albedo, (col * CELL, row * CELL))
        normal_atlas.paste(normal, (col * CELL, row * CELL))

    albedo_path = OUT_DIR / "decal_atlas_albedo.png"
    normal_path = OUT_DIR / "decal_atlas_normal.png"
    albedo_atlas.save(albedo_path, format="PNG", optimize=False)
    normal_atlas.save(normal_path, format="PNG", optimize=False)

    manifest = build_manifest(albedo_path, normal_path)
    MANIFEST_PATH.write_text(
        json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )

    used = len(CELLS)
    print(f"[decal-atlas] {ATLAS}x{ATLAS}, {GRID}x{GRID} cells of {CELL}px")
    print(f"[decal-atlas] filled {used}/{GRID * GRID} cells, {GRID * GRID - used} unused")
    counts: dict[str, int] = {}
    for spec in CELLS:
        counts[spec["category"]] = counts.get(spec["category"], 0) + 1
    print("[decal-atlas] categories: " + ", ".join(f"{k}={counts.get(k, 0)}" for k in CATEGORIES))
    print(f"[decal-atlas] albedo sha256={manifest['atlas']['albedo']['sha256']}")
    print(f"[decal-atlas] normal sha256={manifest['atlas']['normal']['sha256']}")
    print(f"[decal-atlas] wrote {MANIFEST_PATH.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
