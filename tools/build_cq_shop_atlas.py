#!/usr/bin/env python3
"""Build the v0.2.12 shop kit atlas and its manifest.

The atlas is a 2048x2048 RGBA PNG of 64 tiles (8 x 8, 256 px each).  Tile order is
the contract with `crates/GTCSA/src/city_chunks/cq_shopfronts.rs::ShopSurface`:
0..7 tenant sign boards, 8..15 tenant blade signs, 16..23 kit materials, 24..31
trim materials.  Everything is drawn here, from scratch, with a seeded RNG: no
photograph, logo, brand mark or real tenant enters the image.

Provenance:
  * Chinese board text is set in Noto Sans CJK SC (SIL Open Font License 1.1);
    only rasterised glyphs are stored, the font file is not redistributed.
  * Base colours are sampled from CC0 PBR albedos already committed under
    `assets/textures/` (see `assets/ASSETS_LICENSES.md`); each sample is recorded
    with the source file's SHA-256 and the sampled rect.
  * The eight shop names are fictional, authored for this release, and the
    romanisation on every board is reviewed before it is drawn.

Usage:
  python3 tools/build_cq_shop_atlas.py            # write atlas.png + manifest
  python3 tools/build_cq_shop_atlas.py --check    # verify the manifest digest
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import random
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = Path(__file__).resolve().parent.parent
OUT_DIR = ROOT / "assets" / "textures" / "cq_shops"
ATLAS = OUT_DIR / "atlas.png"
MANIFEST = OUT_DIR / "atlas_manifest.json"

GRID = 8
TILE = 256
SIZE = GRID * TILE

FONT_BOLD = Path("/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc")
FONT_LICENCE = "SIL Open Font License 1.1"
FONT_LICENCE_URL = "https://openfontlicense.org/open-font-license-official-text/"
FONT_FAMILY = "Noto Sans CJK SC"
FONT_SOURCE = "https://github.com/notofonts/noto-cjk"

# Fictional tenants.  `zh` is what a player reads; `pinyin` is the reviewed
# romanisation printed small beneath it; `recipe` documents which of the four bay
# recipes the tenant drives (the geometry decides it, this table keeps the atlas
# in step with it).
TENANTS = [
    {
        "id": "steps-noodles",
        "zh": "石阶小面",
        "pinyin": "SHI JIE XIAO MIAN",
        "en": "Stone Steps Noodles",
        "recipe": "small_eatery",
        "ground": "#26343a",
        "ink": "#f2e6cc",
        "accent": "#c4553a",
    },
    {
        "id": "tikan-convenience",
        "zh": "梯坎便利",
        "pinyin": "TI KAN BIAN LI",
        "en": "Tikan Convenience",
        "recipe": "convenience_shop",
        "ground": "#d9d2bd",
        "ink": "#1f2b2c",
        "accent": "#2f6f63",
    },
    {
        "id": "wudu-pharmacy",
        "zh": "雾都药房",
        "pinyin": "WU DU YAO FANG",
        "en": "Wudu Pharmacy",
        "recipe": "pharmacy",
        "ground": "#e6e7df",
        "ink": "#1c3f34",
        "accent": "#3f7d5d",
    },
    {
        "id": "iron-gate-hardware",
        "zh": "铁门五金",
        "pinyin": "TIE MEN WU JIN",
        "en": "Iron Gate Hardware",
        "recipe": "shuttered_service_bay",
        "ground": "#5c4a3a",
        "ink": "#e8dcc4",
        "accent": "#a2622f",
    },
    {
        "id": "peninsula-tea",
        "zh": "半岛凉茶",
        "pinyin": "BAN DAO LIANG CHA",
        "en": "Peninsula Herbal Tea",
        "recipe": "small_eatery",
        "ground": "#7d2b22",
        "ink": "#f4e3c1",
        "accent": "#d9a441",
    },
    {
        "id": "jialing-sundries",
        "zh": "嘉陵杂货",
        "pinyin": "JIA LING ZA HUO",
        "en": "Jialing Sundries",
        "recipe": "convenience_shop",
        "ground": "#1f4f58",
        "ink": "#f1ece0",
        "accent": "#c9a34a",
    },
    {
        "id": "alley-tailor",
        "zh": "巷口裁缝",
        "pinyin": "XIANG KOU CAI FENG",
        "en": "Alley Tailor",
        "recipe": "shuttered_service_bay",
        "ground": "#3c3b36",
        "ink": "#e5ddc8",
        "accent": "#8a6b45",
    },
    {
        "id": "yudu-books",
        "zh": "渝都书局",
        "pinyin": "YU DU SHU JU",
        "en": "Yudu Books",
        "recipe": "convenience_shop",
        "ground": "#2b3550",
        "ink": "#efe6d0",
        "accent": "#c2a15a",
    },
]

# CC0 albedos already committed, used as base-colour evidence.  The sampled rect
# is the central half of each map, which avoids the padded border and records the
# exact region in the manifest.  Each entry is labelled by what the committed
# image actually shows (the pack *names* are not reliable: `hk_mosaic_tile_cream`
# is a dark stone and `granite_retaining_wall` is red brick, so neither is used
# for a light reveal or a granite pier).
PALETTE_SOURCES = [
    ("assets/textures/hk_surfaces/aged_enamel/albedo.jpg", "red enamel sheet"),
    ("assets/textures/hk_facades/corrugated_roll_shutter/albedo.jpg", "galvanised shutter steel"),
    ("assets/textures/hk_facades/terrazzo_podium_stone/albedo.jpg", "light terrazzo stone"),
    ("assets/textures/hk_facades/sidewalk_paving_blocks/albedo.jpg", "beige pavement block"),
    ("assets/textures/hk_facades/hk_mosaic_tile_cream/albedo.jpg", "dark stone mosaic"),
]

# Authored design values, no source pixels.
AUTHORED_PALETTE = {
    "enamel_cream": "#ded6c2",
    "awning_teal": "#2f6f63",
    "awning_oxblood": "#7d2b22",
    "sunlit_warm": "#ffe3b0",
    "glass_cool": "#3d5b5e",
    "glass_deep": "#101b1e",
}


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def mean_rgb(image: Image.Image, rect: tuple[int, int, int, int]) -> list[int]:
    # BOX downsampling to one pixel is the exact mean of the sampled rect.
    pixel = image.convert("RGB").crop(rect).resize((1, 1), Image.BOX).getpixel((0, 0))
    return [round(channel) for channel in pixel]


def hex_to_rgb(value: str) -> tuple[int, int, int]:
    value = value.lstrip("#")
    return tuple(int(value[index : index + 2], 16) for index in (0, 2, 4))


def mix(a: tuple[int, int, int], b: tuple[int, int, int], t: float) -> tuple[int, int, int]:
    return tuple(round(a[i] + (b[i] - a[i]) * t) for i in range(3))


def find_cjk_face(path: Path) -> tuple[int, str]:
    for index in range(8):
        try:
            font = ImageFont.truetype(str(path), 32, index=index)
        except OSError:
            continue
        family = font.getname()[0]
        if family == FONT_FAMILY:
            return index, family
    raise SystemExit(f"{path} has no {FONT_FAMILY} face")


def glyph_mask(font: ImageFont.FreeTypeFont, char: str) -> bytes:
    canvas = Image.new("L", (96, 96), 0)
    ImageDraw.Draw(canvas).text((8, 8), char, font=font, fill=255)
    return canvas.tobytes()


def missing_glyph_mask(font: ImageFont.FreeTypeFont) -> bytes:
    # U+E000 is private use: no CJK face assigns it, so it draws .notdef.
    return glyph_mask(font, "\ue000")


def verify_glyphs(font: ImageFont.FreeTypeFont, chars: str) -> list[dict]:
    notdef = missing_glyph_mask(font)
    report = []
    for char in sorted(set(chars)):
        mask = glyph_mask(font, char)
        report.append(
            {
                "char": char,
                "codepoint": f"U+{ord(char):04X}",
                "present": mask != notdef,
            }
        )
    missing = [entry for entry in report if not entry["present"]]
    if missing:
        raise SystemExit(
            "font lacks glyphs: " + ", ".join(entry["codepoint"] for entry in missing)
        )
    return report


def add_grain(image: Image.Image, rng: random.Random, strength: int = 10) -> None:
    noise = Image.new("L", image.size)
    noise.putdata([128 + rng.randint(-strength, strength) for _ in range(image.width * image.height)])
    image.paste(Image.blend(image.convert("RGB"), noise.convert("RGB"), 0.06), (0, 0))


def vertical_gradient(size: tuple[int, int], top: tuple[int, int, int], bottom: tuple[int, int, int]) -> Image.Image:
    image = Image.new("RGB", size)
    draw = ImageDraw.Draw(image)
    for y in range(size[1]):
        draw.line([(0, y), (size[0], y)], fill=mix(top, bottom, y / max(1, size[1] - 1)))
    return image


def draw_rivets(draw: ImageDraw.ImageDraw, box: tuple[int, int, int, int], colour: tuple[int, int, int]) -> None:
    x0, y0, x1, y1 = box
    for x, y in ((x0 + 10, y0 + 10), (x1 - 10, y0 + 10), (x0 + 10, y1 - 10), (x1 - 10, y1 - 10)):
        draw.ellipse((x - 4, y - 4, x + 4, y + 4), fill=mix(colour, (255, 255, 255), 0.35))
        draw.ellipse((x - 4, y - 4, x + 4, y + 4), outline=mix(colour, (0, 0, 0), 0.4))


def sign_board(tenant: dict, fonts: dict[str, ImageFont.FreeTypeFont], rng: random.Random) -> Image.Image:
    ground = hex_to_rgb(tenant["ground"])
    ink = hex_to_rgb(tenant["ink"])
    accent = hex_to_rgb(tenant["accent"])
    image = vertical_gradient((TILE, TILE), mix(ground, (255, 255, 255), 0.10), mix(ground, (0, 0, 0), 0.22))
    draw = ImageDraw.Draw(image)
    # Board frame and a thin accent rule under the name, as a painted board would have.
    draw.rectangle((6, 6, TILE - 7, TILE - 7), outline=mix(ground, (0, 0, 0), 0.45), width=3)
    draw.rectangle((12, 12, TILE - 13, TILE - 13), outline=mix(accent, (255, 255, 255), 0.15), width=2)
    text = tenant["zh"]
    # Fit the name inside the board: a sign wider than its tenancy is illegal and
    # an overflowing glyph reads as a broken atlas.
    size = 64
    while size > 26:
        candidate = ImageFont.truetype(str(FONT_BOLD), size, index=fonts["face_index"])
        if draw.textlength(text, font=candidate) <= TILE - 56:
            break
        size -= 2
    big = ImageFont.truetype(str(FONT_BOLD), size, index=fonts["face_index"])
    width = draw.textlength(text, font=big)
    draw.text(((TILE - width) / 2, 58), text, font=big, fill=ink)
    rule_y = 148
    draw.line((44, rule_y, TILE - 44, rule_y), fill=mix(accent, ink, 0.2), width=3)
    small = fonts["pinyin"]
    pinyin_width = draw.textlength(tenant["pinyin"], font=small)
    draw.text(((TILE - pinyin_width) / 2, 162), tenant["pinyin"], font=small, fill=mix(ink, ground, 0.15))
    add_grain(image, rng, 8)
    # Weathering: three soft vertical streaks and a darkened lower edge.
    stain = Image.new("RGBA", image.size, (0, 0, 0, 0))
    stain_draw = ImageDraw.Draw(stain)
    for _ in range(3):
        x = rng.randint(16, TILE - 16)
        stain_draw.rectangle((x, 0, x + rng.randint(6, 18), TILE), fill=(20, 18, 14, 26))
    stain = stain.filter(ImageFilter.GaussianBlur(6))
    image = Image.alpha_composite(image.convert("RGBA"), stain)
    draw = ImageDraw.Draw(image)
    draw.rectangle((6, TILE - 20, TILE - 7, TILE - 7), fill=mix(ground, (0, 0, 0), 0.35))
    draw_rivets(draw, (12, 12, TILE - 13, TILE - 13), ground)
    return image


def blade_sign(tenant: dict, fonts: dict[str, ImageFont.FreeTypeFont], rng: random.Random) -> Image.Image:
    ground = hex_to_rgb(tenant["ground"])
    ink = hex_to_rgb(tenant["ink"])
    accent = hex_to_rgb(tenant["accent"])
    image = vertical_gradient((TILE, TILE), mix(ground, (255, 255, 255), 0.06), mix(ground, (0, 0, 0), 0.3))
    draw = ImageDraw.Draw(image)
    draw.rectangle((0, 0, TILE - 1, TILE - 1), outline=mix(ground, (0, 0, 0), 0.5), width=6)
    draw.rectangle((14, 14, TILE - 15, TILE - 15), outline=accent, width=3)
    # Vertical text: a projecting blade is read top to bottom.
    chars = tenant["zh"][:3]
    font = fonts["blade"]
    step = 58
    start_y = (TILE - step * len(chars)) / 2 - 14
    for index, char in enumerate(chars):
        width = draw.textlength(char, font=font)
        draw.text(((TILE - width) / 2, start_y + index * step), char, font=font, fill=ink)
    draw.line((36, TILE - 34, TILE - 36, TILE - 34), fill=accent, width=4)
    add_grain(image, rng, 8)
    return image


def glazing(lit: bool, rng: random.Random) -> Image.Image:
    top = hex_to_rgb(AUTHORED_PALETTE["glass_deep"])
    bottom = hex_to_rgb(AUTHORED_PALETTE["glass_cool"]) if not lit else (52, 44, 30)
    image = vertical_gradient((TILE, TILE), top, bottom)
    draw = ImageDraw.Draw(image)
    if lit:
        warm = hex_to_rgb(AUTHORED_PALETTE["sunlit_warm"])
        for shelf in range(4):
            y = 62 + shelf * 44
            draw.rectangle((18, y, TILE - 18, y + 8), fill=mix(warm, (90, 70, 40), 0.55))
            for slot in range(6):
                x = 26 + slot * 34
                colour = mix(warm, (120, 60, 40), rng.random() * 0.6)
                draw.rectangle((x, y - 22, x + 16, y - 3), fill=colour)
        glow = Image.new("RGBA", image.size, (255, 208, 140, 0))
        glow_draw = ImageDraw.Draw(glow)
        glow_draw.ellipse((24, 20, TILE - 24, 150), fill=(255, 208, 140, 70))
        glow = glow.filter(ImageFilter.GaussianBlur(26))
        image = Image.alpha_composite(image.convert("RGBA"), glow)
        draw = ImageDraw.Draw(image)
    # Reflection streaks, kept subtle: glass at eye height, not a barcode.
    streaks = Image.new("RGBA", image.size, (0, 0, 0, 0))
    streak_draw = ImageDraw.Draw(streaks)
    for index in range(2):
        x = 44 + index * 96 + rng.randint(-10, 10)
        streak_draw.polygon(
            [(x, TILE), (x + 54, TILE), (x + 96, 0), (x + 42, 0)],
            fill=(255, 255, 255, 12),
        )
    streaks = streaks.filter(ImageFilter.GaussianBlur(5))
    image = Image.alpha_composite(image.convert("RGBA"), streaks)
    draw = ImageDraw.Draw(image)
    draw.rectangle((0, 0, TILE - 1, TILE - 1), outline=(0, 0, 0, 120), width=4)
    add_grain(image, rng, 6)
    return image


def roller_shutter(base: tuple[int, int, int], rng: random.Random, housing: bool = False) -> Image.Image:
    image = Image.new("RGB", (TILE, TILE), base)
    draw = ImageDraw.Draw(image)
    pitch = 10 if not housing else 14
    for y in range(0, TILE, pitch):
        shade = 0.5 + 0.5 * math.sin(y / pitch * math.pi)
        colour = mix(mix(base, (0, 0, 0), 0.28), mix(base, (255, 255, 255), 0.22), shade)
        draw.rectangle((0, y, TILE, y + pitch - 1), fill=colour)
        draw.line((0, y + pitch - 1, TILE, y + pitch - 1), fill=mix(base, (0, 0, 0), 0.5))
    # Rust at the bottom, where a Chongqing shutter actually rusts.
    rust = Image.new("RGBA", image.size, (0, 0, 0, 0))
    rust_draw = ImageDraw.Draw(rust)
    for _ in range(26):
        x = rng.randint(0, TILE)
        y = rng.randint(int(TILE * 0.55), TILE)
        radius = rng.randint(2, 9)
        rust_draw.ellipse((x, y, x + radius, y + radius), fill=(112, 62, 34, rng.randint(30, 90)))
    rust = rust.filter(ImageFilter.GaussianBlur(3))
    image = Image.alpha_composite(image.convert("RGBA"), rust)
    draw = ImageDraw.Draw(image)
    draw.rectangle((0, 0, TILE - 1, TILE - 1), outline=mix(base, (0, 0, 0), 0.55), width=3)
    add_grain(image, rng, 10)
    return image


def interior_card(rng: random.Random) -> Image.Image:
    image = vertical_gradient((TILE, TILE), (52, 40, 30), (26, 22, 18))
    draw = ImageDraw.Draw(image)
    warm = hex_to_rgb(AUTHORED_PALETTE["sunlit_warm"])
    for shelf in range(3):
        y = 58 + shelf * 58
        draw.rectangle((10, y, TILE - 10, y + 7), fill=mix((86, 64, 44), (0, 0, 0), 0.25))
        for slot in range(7):
            x = 16 + slot * 34
            colour = mix((160, 130, 96), warm, rng.random() * 0.7)
            height = rng.randint(16, 30)
            draw.rectangle((x, y - height, x + 22, y - 2), fill=colour)
    draw.rectangle((0, 0, TILE - 1, TILE - 1), outline=(0, 0, 0), width=6)
    add_grain(image, rng, 6)
    return image


def interior_panel() -> Image.Image:
    image = vertical_gradient((TILE, TILE), (255, 232, 186), (232, 196, 138))
    draw = ImageDraw.Draw(image)
    for index in range(3):
        x = 28 + index * 80
        draw.rectangle((x, 40, x + 26, TILE - 40), fill=(255, 246, 222))
        draw.rectangle((x, 40, x + 26, TILE - 40), outline=(198, 176, 132), width=2)
    draw.rectangle((0, 0, TILE - 1, TILE - 1), outline=(176, 150, 108), width=6)
    return image


def kick_plate(base: tuple[int, int, int], rng: random.Random) -> Image.Image:
    image = vertical_gradient((TILE, TILE), mix(base, (255, 255, 255), 0.12), mix(base, (0, 0, 0), 0.3))
    draw = ImageDraw.Draw(image)
    for _ in range(40):
        x = rng.randint(0, TILE)
        y = rng.randint(0, TILE)
        draw.line((x, y, x + rng.randint(6, 40), y + rng.randint(-2, 2)), fill=(220, 210, 190, 40), width=1)
    draw.rectangle((0, 0, TILE - 1, TILE - 1), outline=mix(base, (0, 0, 0), 0.6), width=4)
    add_grain(image, rng, 8)
    return image


def awning(base: tuple[int, int, int], rng: random.Random) -> Image.Image:
    cream = hex_to_rgb(AUTHORED_PALETTE["enamel_cream"])
    image = Image.new("RGB", (TILE, TILE), base)
    draw = ImageDraw.Draw(image)
    stripe = 32
    for index in range(0, TILE, stripe * 2):
        draw.rectangle((index, 0, index + stripe, TILE), fill=cream)
    # Cloth shading as a translucent overlay: a slow sag plus darker seams.
    shade = Image.new("RGBA", image.size, (0, 0, 0, 0))
    shade_draw = ImageDraw.Draw(shade)
    for y in range(TILE):
        alpha = int(28 * (0.5 + 0.5 * math.sin(y / TILE * math.pi)))
        shade_draw.line((0, y, TILE, y), fill=(0, 0, 0, alpha))
    image = Image.alpha_composite(image.convert("RGBA"), shade)
    image = image.filter(ImageFilter.GaussianBlur(0.8))
    draw = ImageDraw.Draw(image)
    for index in range(0, TILE, stripe * 2):
        draw.line((index, 0, index, TILE), fill=(70, 62, 52), width=2)
    add_grain(image, rng, 8)
    return image


def stone(base: tuple[int, int, int], rng: random.Random, joint: bool = True, wet: bool = False) -> Image.Image:
    image = Image.new("RGB", (TILE, TILE), base)
    draw = ImageDraw.Draw(image)
    for _ in range(2600):
        x = rng.randint(0, TILE - 1)
        y = rng.randint(0, TILE - 1)
        shade = rng.choice([-24, -14, 10, 20])
        draw.point((x, y), fill=tuple(max(0, min(255, base[channel] + shade)) for channel in range(3)))
    if joint:
        draw.line((TILE // 2, 0, TILE // 2, TILE), fill=mix(base, (0, 0, 0), 0.45), width=3)
        draw.line((0, TILE // 2, TILE, TILE // 2), fill=mix(base, (0, 0, 0), 0.3), width=2)
    if wet:
        wet_layer = Image.new("RGBA", image.size, (0, 0, 0, 0))
        wet_draw = ImageDraw.Draw(wet_layer)
        wet_draw.ellipse((18, 120, TILE - 30, TILE - 10), fill=(30, 34, 34, 70))
        wet_layer = wet_layer.filter(ImageFilter.GaussianBlur(12))
        image = Image.alpha_composite(image.convert("RGBA"), wet_layer)
    add_grain(image, rng, 8)
    return image


def plaster(base: tuple[int, int, int], rng: random.Random) -> Image.Image:
    image = vertical_gradient((TILE, TILE), mix(base, (255, 255, 255), 0.08), mix(base, (0, 0, 0), 0.22))
    draw = ImageDraw.Draw(image)
    for _ in range(24):
        x = rng.randint(0, TILE)
        y = rng.randint(0, TILE)
        draw.line((x, y, x, y + rng.randint(20, 90)), fill=(60, 56, 48, 26), width=rng.randint(1, 3))
    add_grain(image, rng, 8)
    return image


def soffit(base: tuple[int, int, int], rng: random.Random) -> Image.Image:
    image = stone(base, rng, joint=False).convert("RGBA")
    streaks = Image.new("RGBA", image.size, (0, 0, 0, 0))
    streak_draw = ImageDraw.Draw(streaks)
    for _ in range(12):
        x = rng.randint(0, TILE)
        streak_draw.rectangle((x, 0, x + rng.randint(4, 14), TILE), fill=(0, 0, 0, 26))
    streaks = streaks.filter(ImageFilter.GaussianBlur(3))
    return Image.alpha_composite(image, streaks)


def build() -> tuple[Image.Image, dict]:
    face_index, family = find_cjk_face(FONT_BOLD)
    fonts = {
        "face_index": face_index,
        "pinyin": ImageFont.truetype(str(FONT_BOLD), 24, index=face_index),
        "blade": ImageFont.truetype(str(FONT_BOLD), 52, index=face_index),
    }
    glyph_font = ImageFont.truetype(str(FONT_BOLD), 48, index=face_index)
    glyphs = verify_glyphs(glyph_font, "".join(tenant["zh"] for tenant in TENANTS))

    palette = {}
    for relative, role in PALETTE_SOURCES:
        path = ROOT / relative
        if not path.is_file():
            raise SystemExit(f"missing palette source {relative}")
        source = Image.open(path)
        rect = (source.width // 4, source.height // 4, source.width // 2, source.height // 2)
        sampled = mean_rgb(source, rect)
        palette[role] = {
            "source": relative,
            "sha256": sha256_file(path),
            "rect": list(rect),
            "mean_rgb": sampled,
            "role": role,
        }

    atlas = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 255))
    tiles: list[dict] = []

    def place(index: int, image: Image.Image, tile_id: str, description: str) -> None:
        column = index % GRID
        row = index // GRID
        atlas.paste(image.convert("RGBA"), (column * TILE, row * TILE))
        tiles.append(
            {
                "index": index,
                "id": tile_id,
                "rect": [column * TILE, row * TILE, TILE, TILE],
                "description": description,
            }
        )

    rng = random.Random(0x5A17_2024)
    enamel = tuple(palette["red enamel sheet"]["mean_rgb"])
    shutter_steel = tuple(palette["galvanised shutter steel"]["mean_rgb"])
    terrazzo = tuple(palette["light terrazzo stone"]["mean_rgb"])
    pavement = tuple(palette["beige pavement block"]["mean_rgb"])
    dark_stone = tuple(palette["dark stone mosaic"]["mean_rgb"])
    pier_stone = mix(terrazzo, (70, 66, 62), 0.45)
    threshold_stone = mix(terrazzo, (34, 34, 34), 0.62)
    reveal = mix(terrazzo, (238, 230, 214), 0.55)
    interior_floor = mix(dark_stone, (74, 68, 62), 0.35)

    for index, tenant in enumerate(TENANTS):
        tile_id = tenant["id"].replace("-", "_")
        place(index, sign_board(tenant, fonts, rng), f"sign_{tile_id}", f"{tenant['zh']} shop board")
    for index, tenant in enumerate(TENANTS):
        tile_id = tenant["id"].replace("-", "_")
        place(8 + index, blade_sign(tenant, fonts, rng), f"blade_{tile_id}", f"{tenant['zh']} projecting blade")
    place(16, glazing(True, rng), "glazing_lit", "lit shop window with shelving and reflections")
    place(17, glazing(False, rng), "glazing_dark", "unlit shop window")
    place(18, roller_shutter(shutter_steel, rng), "roller_shutter", "corrugated roller shutter")
    place(19, interior_card(rng), "interior_card", "interior depth card, shelving silhouette")
    place(20, interior_panel(), "interior_panel", "lit ceiling panel behind the glass")
    place(21, kick_plate(mix(enamel, (52, 45, 40), 0.78), rng), "kick_plate", "enamel kick plate")
    place(22, awning(hex_to_rgb(AUTHORED_PALETTE["awning_teal"]), rng), "awning_teal", "teal striped canvas awning")
    place(23, awning(hex_to_rgb(AUTHORED_PALETTE["awning_oxblood"]), rng), "awning_oxblood", "oxblood striped canvas awning")
    place(24, vertical_gradient((TILE, TILE), (58, 52, 46), (34, 30, 27)).convert("RGBA"), "mullion", "anodised bronze mullion")
    place(25, stone(pier_stone, rng), "pier_stone", "terrazzo pier with joints")
    place(26, stone(threshold_stone, rng, joint=False, wet=True), "threshold_granite", "wet stone threshold")
    place(27, plaster(reveal, rng), "reveal_plaster", "painted reveal with grime streaks")
    place(28, soffit(mix(pier_stone, (92, 88, 82), 0.55), rng), "soffit", "stained concrete soffit")
    place(29, roller_shutter(mix(shutter_steel, (30, 30, 30), 0.4), rng, housing=True), "shutter_housing", "shutter box housing")
    place(30, kick_plate(mix(enamel, (20, 24, 24), 0.78), rng), "sign_edge_enamel", "board surround enamel")
    place(31, stone(interior_floor, rng, joint=False), "neutral", "dark interior floor")

    manifest = {
        "schema": 1,
        "doc": "cq_shop_kit_atlas",
        "image": "assets/textures/cq_shops/atlas.png",
        "grid": {"columns": GRID, "rows": GRID, "tile_px": TILE, "size_px": [SIZE, SIZE]},
        "uv_convention": "tile 0 at top-left; v runs up the face, so board text is upright",
        "tiles": tiles,
        "tenants": [
            {
                "index": index,
                "id": tenant["id"],
                "zh": tenant["zh"],
                "pinyin": tenant["pinyin"],
                "en": tenant["en"],
                "recipe": tenant["recipe"],
                "provenance": "authored_fictional",
                "note": "Invented shop name for this release; not a real tenant, no logo.",
            }
            for index, tenant in enumerate(TENANTS)
        ],
        "glyphs": {
            "unique": len(glyphs),
            "inventory": glyphs,
            "font": {
                "family": family,
                "face_index": face_index,
                "file": str(FONT_BOLD),
                "version": "Noto CJK 2.x",
                "licence": FONT_LICENCE,
                "licence_url": FONT_LICENCE_URL,
                "source": FONT_SOURCE,
                "usage": "Rasterised glyphs only; the font file is not redistributed.",
            },
        },
        "palette_sources": palette,
        "authored_colours": AUTHORED_PALETTE,
        "constraints": [
            {
                "claim": "A ground-floor shop board sits between the ground-floor door lintel and the first-floor window sill, and is no wider than the tenancy.",
                "source": "重庆市户外招牌管理办法 (Chongqing outdoor sign regulation), art. 11(1)",
                "url": "https://cgj.cq.gov.cn/zwgk_173/fdzdgknr/lzyj/zffz/202611/t20261102_16336026.html",
                "licence": "Official regulation; not a copyright work (PRC Copyright Law art. 5). Text paraphrased, no pixels used.",
            },
            {
                "claim": "A corner shop with two frontages may set a corner-wrapping sign, which is why one lot owns the corner return.",
                "source": "same regulation, art. 9(2)",
                "url": "https://cgj.cq.gov.cn/zwgk_173/fdzdgknr/lzyj/zffz/202611/t20261102_16336026.html",
                "licence": "Official regulation; not a copyright work (PRC Copyright Law art. 5).",
            },
            {
                "claim": "Signs may not occupy the pavement, so every board is a no-collision socket above head height.",
                "source": "same regulation, art. 14(4)",
                "url": "https://cgj.cq.gov.cn/zwgk_173/fdzdgknr/lzyj/zffz/202611/t20261102_16336026.html",
                "licence": "Official regulation; not a copyright work (PRC Copyright Law art. 5).",
            },
        ],
        "excluded": [
            {
                "source": "historical Chongqing map image",
                "reason": "The roadmap forbids tracing it; it is not used for geometry, colour or glyph shapes.",
            },
            {
                "source": "OpenStreetMap shop POIs in map_sources/chongqing/data/chongqing_osm_raw.json",
                "reason": "The committed extract has nine `shop=mall` polygons and no street-level shop points, so it cannot evidence bay proportions. Real tenant names are not used.",
            },
        ],
    }
    return atlas, manifest


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="verify the committed atlas against the manifest")
    args = parser.parse_args()

    if args.check:
        if not ATLAS.is_file() or not MANIFEST.is_file():
            raise SystemExit("atlas or manifest missing; run without --check")
        manifest = json.loads(MANIFEST.read_text())
        actual = sha256_file(ATLAS)
        expected = manifest.get("image_sha256")
        if actual != expected:
            raise SystemExit(f"atlas digest {actual} != manifest {expected}")
        print(f"atlas ok: {ATLAS.relative_to(ROOT)} {actual}")
        return 0

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    atlas, manifest = build()
    atlas.save(ATLAS, optimize=True)
    manifest["image_sha256"] = sha256_file(ATLAS)
    manifest["image_bytes"] = ATLAS.stat().st_size
    manifest["generator"] = "tools/build_cq_shop_atlas.py"
    manifest["generator_sha256"] = sha256_file(Path(__file__))
    MANIFEST.write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n")
    print(f"wrote {ATLAS.relative_to(ROOT)} ({manifest['image_bytes']} bytes, {manifest['image_sha256']})")
    print(f"wrote {MANIFEST.relative_to(ROOT)} ({len(manifest['tiles'])} tiles)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
