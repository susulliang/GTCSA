#!/usr/bin/env python3
"""Bake the v0.2.12 facade-variant PBR families (workstream F).

`crates/GTCSA/src/city_chunks/cq_facade_variants.rs` names one material family
per *accent layer* of the four gold-route frontage recipes (retail high-rise,
office, older mixed-use, civic/hillside).  Those families are exclusively named
`cq_fv_*` and live beside the shipped CC0 facades, so they register through the
same streaming path and never borrow a batch tag from `geography_cq`.

Two source kinds are used, both CC0 1.0:

* **derive** — the committed ambientCG packs in
  `map_sources/chongqing/textures/<family>` (sRGB albedo, OpenGL +Y normal,
  scalar roughness).  The bake applies a documented linear gain / desaturation,
  a target roughness and metallic, an optional facade-scale overlay (rain
  streaks, stone courses) and re-packs the ARM map.  No download is needed and
  the upstream ZIP SHA-256 is carried over from
  `map_sources/chongqing/textures/textures_manifest.json`.
* **procedural** — brick courses, ceramic tile and awning canvas have no CC0
  photo pack in this checkout, so they are generated from fixed seeds exactly
  like `tools/make_cq_proc_textures.py` does.  No external imagery, no tracing.

Every shipped file's SHA-256, its upstream id / URL / licence / author and the
source file digests are recorded in
`assets/maps/chongqing_cbd/textures/facade_variants_manifest.json`, which the
Rust module embeds and cross-checks in its tests.

File layout is the engine contract (see `engine_render::material`):

    albedo.jpg  sRGB base colour, 512 px
    normal.jpg  linear tangent-space normal, OpenGL +Y (green up), 512 px
    roughness.jpg  linear scalar roughness (audit map), 512 px
    rough.jpg   packed ARM, R = AO, G = roughness, B = metallic, 512 px
    albedo_low.jpg / normal_low.jpg / rough_low.jpg   128 px thumbnails

Usage
-----
    python3 tools/cq_fv_bake.py             # write the families + manifest
    python3 tools/cq_fv_bake.py --check     # verify the shipped digests
    python3 tools/cq_fv_bake.py --only cq_fv_office_curtain_teal
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import sys
from pathlib import Path

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
TEX_ROOT = ROOT / "assets" / "maps" / "chongqing_cbd" / "textures"
SOURCE_ROOT = ROOT / "map_sources" / "chongqing" / "textures"
SOURCE_MANIFEST = SOURCE_ROOT / "textures_manifest.json"
MANIFEST = TEX_ROOT / "facade_variants_manifest.json"

SIZE = 512
LOW = 128
LICENCE = "CC0-1.0"
LICENCE_URL = "https://creativecommons.org/publicdomain/zero/1.0/"
AUTHOR_AMBIENTCG = "ambientCG / Lennart Demes"
BAKED = "2026-12-21"

# ---------------------------------------------------------------------------
# Family table: one entry per accent material named by the Rust module.
# `transform` applies to the source albedo (sRGB-coded 0..1) only; normal and
# roughness are rebuilt from the source relief and the target values.
# ---------------------------------------------------------------------------
FAMILIES = [
    # --- retail high-rise: pale stone shop base, champagne/bronze fins, cap ---
    {
        "id": "cq_fv_retail_stone_pale",
        "recipe": "retail_high_rise",
        "layer": "skin",
        "source": {"kind": "derive", "family": "cq_monument_granite"},
        "transform": {
            "gain": [1.16, 1.12, 1.03],
            "desaturate": 0.10,
            "roughness": 0.58,
            "metallic": 0.0,
            "normal_strength": 0.70,
            "courses_m": 0.62,
        },
        "metres_per_tile": [3.0, 3.6],
        "fallback": [[0.81, 0.77, 0.70], 0.58, 0.0],
        "demolition": "facade:cq_stone_department",
        "note": "honed pale limestone shop base; warm-neutral, no gloss",
    },
    {
        "id": "cq_fv_retail_stone_warm",
        "recipe": "retail_high_rise",
        "layer": "skin",
        "source": {"kind": "derive", "family": "cq_monument_granite"},
        "transform": {
            "gain": [0.86, 0.83, 0.78],
            "desaturate": 0.20,
            "roughness": 0.66,
            "metallic": 0.0,
            "normal_strength": 0.80,
            "courses_m": 0.62,
        },
        "metres_per_tile": [3.0, 3.6],
        "fallback": [[0.60, 0.57, 0.53], 0.66, 0.0],
        "demolition": "facade:cq_stone_department",
        "note": "second pale-stone finish so two neighbouring retail blocks separate in greyscale",
    },
    {
        "id": "cq_fv_retail_stone_grey",
        "recipe": "retail_high_rise",
        "layer": "skin",
        "source": {"kind": "derive", "family": "cq_monument_granite"},
        "transform": {
            "gain": [1.00, 1.00, 1.02],
            "desaturate": 0.15,
            "roughness": 0.64,
            "metallic": 0.0,
            "normal_strength": 0.75,
        },
        "metres_per_tile": [3.0, 3.6],
        "fallback": [[0.67, 0.66, 0.64], 0.64, 0.0],
        "demolition": "facade:cq_stone_department",
        "note": "third stone finish: neutral grey between the pale and warm values",
    },
    {
        "id": "cq_fv_retail_fin_champagne",
        "recipe": "retail_high_rise",
        "layer": "fin",
        "source": {"kind": "derive", "family": "cq_painted_metal"},
        "transform": {
            "gain": [1.42, 1.18, 0.74],
            "desaturate": 0.0,
            "roughness": 0.34,
            "metallic": 0.86,
            "normal_strength": 1.10,
        },
        "metres_per_tile": [1.2, 1.2],
        "fallback": [[0.69, 0.63, 0.43], 0.34, 0.86],
        "demolition": "dressing",
        "note": "champagne anodized fin: narrow metal highlight, no demolition policy",
    },
    {
        "id": "cq_fv_retail_fin_bronze",
        "recipe": "retail_high_rise",
        "layer": "fin",
        "source": {"kind": "derive", "family": "cq_painted_metal"},
        "transform": {
            "gain": [1.08, 0.82, 0.52],
            "desaturate": 0.0,
            "roughness": 0.40,
            "metallic": 0.82,
            "normal_strength": 1.10,
        },
        "metres_per_tile": [1.2, 1.2],
        "fallback": [[0.53, 0.44, 0.30], 0.40, 0.82],
        "demolition": "dressing",
        "note": "darker bronze fin alternative; same geometry, different value",
    },
    {
        "id": "cq_fv_retail_cap_recess",
        "recipe": "retail_high_rise",
        "layer": "cap",
        "source": {"kind": "derive", "family": "cq_stained_concrete"},
        "transform": {
            "gain": [0.72, 0.72, 0.74],
            "desaturate": 0.30,
            "roughness": 0.86,
            "metallic": 0.0,
            "normal_strength": 0.60,
        },
        "metres_per_tile": [2.4, 2.4],
        "fallback": [[0.42, 0.41, 0.40], 0.86, 0.0],
        "demolition": "facade:cq_board_concrete",
        "note": "recessed roof cap / soffit band under the retail crown",
    },
    # --- office: clear glazed entrance, teal or smoke curtain, mech band ------
    {
        "id": "cq_fv_office_glass_clear",
        "recipe": "office",
        "layer": "entrance",
        "source": {"kind": "derive", "family": "cq_glass_tower_blue"},
        "transform": {
            "gain": [1.78, 1.78, 1.76],
            "desaturate": 0.74,
            "roughness": 0.11,
            "metallic": 0.32,
            "normal_strength": 0.55,
        },
        "metres_per_tile": [8.0, 16.0],
        "fallback": [[0.52, 0.53, 0.54], 0.11, 0.32],
        "demolition": "facade:cq_glass_tower_blue",
        "note": "clear glazed entrance: neutral glass, mullions read as dark lines",
    },
    {
        "id": "cq_fv_office_curtain_teal",
        "recipe": "office",
        "layer": "skin",
        "source": {"kind": "derive", "family": "cq_glass_tower_blue"},
        "transform": {
            "gain": [0.82, 1.06, 1.04],
            "desaturate": 0.0,
            "roughness": 0.24,
            "metallic": 0.34,
            "normal_strength": 0.85,
        },
        "metres_per_tile": [12.0, 21.6],
        "fallback": [[0.22, 0.32, 0.34], 0.24, 0.34],
        "demolition": "facade:cq_glass_tower_teal",
        "note": "teal curtain wall band; matte mullions separate the reflections",
    },
    {
        "id": "cq_fv_office_curtain_smoke",
        "recipe": "office",
        "layer": "skin",
        "source": {"kind": "derive", "family": "cq_glass_tower_ribbon"},
        "transform": {
            "gain": [0.78, 0.80, 0.80],
            "desaturate": 0.55,
            "roughness": 0.28,
            "metallic": 0.30,
            "normal_strength": 0.85,
        },
        "metres_per_tile": [12.0, 21.6],
        "fallback": [[0.37, 0.39, 0.39], 0.28, 0.30],
        "demolition": "facade:cq_glass_tower_ribbon",
        "note": "smoke curtain wall alternative to the teal band",
    },
    {
        "id": "cq_fv_office_curtain_graphite",
        "recipe": "office",
        "layer": "skin",
        "source": {"kind": "derive", "family": "cq_glass_tower_blue"},
        "transform": {
            "gain": [0.62, 0.64, 0.66],
            "desaturate": 0.35,
            "roughness": 0.30,
            "metallic": 0.36,
            "normal_strength": 0.90,
        },
        "metres_per_tile": [12.0, 21.6],
        "fallback": [[0.20, 0.22, 0.24], 0.30, 0.36],
        "demolition": "facade:cq_glass_tower_ribbon",
        "note": "graphite curtain wall, the dark third finish",
    },
    {
        "id": "cq_fv_office_mech_band",
        "recipe": "office",
        "layer": "band",
        "source": {"kind": "derive", "family": "cq_shutter_steel"},
        "transform": {
            "gain": [0.74, 0.76, 0.78],
            "desaturate": 0.25,
            "roughness": 0.56,
            "metallic": 0.44,
            "normal_strength": 1.30,
        },
        "metres_per_tile": [1.6, 1.6],
        "fallback": [[0.45, 0.46, 0.48], 0.56, 0.44],
        "demolition": "facade:cq_board_concrete",
        "note": "louvred mechanical band; corrugation supplies the vertical rhythm",
    },
    # --- older mixed-use: awnings, warm ceramic tile or brick, parapet --------
    {
        "id": "cq_fv_mixed_ceramic_warm",
        "recipe": "older_mixed_use",
        "layer": "skin",
        "source": {"kind": "procedural", "generator": "ceramic_tile"},
        "transform": {"roughness": 0.40, "metallic": 0.0},
        "metres_per_tile": [1.20, 0.90],
        "fallback": [[0.64, 0.54, 0.41], 0.40, 0.0],
        "demolition": "facade:cq_podium_frontage",
        "note": "warm glazed ceramic tile, 300 x 150 mm cells with recessed grout",
    },
    {
        "id": "cq_fv_mixed_brick_warm",
        "recipe": "older_mixed_use",
        "layer": "skin",
        "source": {"kind": "procedural", "generator": "brick_course"},
        "transform": {"roughness": 0.78, "metallic": 0.0},
        "metres_per_tile": [1.35, 1.20],
        "fallback": [[0.49, 0.36, 0.29], 0.78, 0.0],
        "demolition": "facade:cq_stone_department",
        "note": "215 x 75 mm running-bond brick; readable masonry scale at 1.7 m eye height",
    },
    {
        "id": "cq_fv_mixed_render_warm",
        "recipe": "older_mixed_use",
        "layer": "skin",
        "source": {"kind": "derive", "family": "cq_stained_concrete"},
        "transform": {
            "gain": [1.18, 1.08, 0.92],
            "desaturate": 0.18,
            "roughness": 0.84,
            "metallic": 0.0,
            "normal_strength": 0.70,
        },
        "metres_per_tile": [2.4, 2.4],
        "fallback": [[0.66, 0.58, 0.48], 0.84, 0.0],
        "demolition": "facade:cq_panel_midrise",
        "note": "warm rendered stucco between the ceramic and brick values",
    },
    {
        "id": "cq_fv_mixed_parapet_weather",
        "recipe": "older_mixed_use",
        "layer": "parapet",
        "source": {"kind": "derive", "family": "cq_stained_concrete"},
        "transform": {
            "gain": [1.06, 1.02, 0.96],
            "desaturate": 0.18,
            "roughness": 0.88,
            "metallic": 0.0,
            "normal_strength": 0.75,
            "streaks": 0.10,
        },
        "metres_per_tile": [2.4, 1.2],
        "fallback": [[0.62, 0.59, 0.52], 0.88, 0.0],
        "demolition": "facade:cq_panel_midrise",
        "note": "parapet band with vertical rain streaks from the ledge",
    },
    {
        "id": "cq_fv_mixed_awning_canvas",
        "recipe": "older_mixed_use",
        "layer": "awning",
        "source": {"kind": "procedural", "generator": "awning_canvas"},
        "transform": {"roughness": 0.84, "metallic": 0.0},
        "metres_per_tile": [2.0, 1.0],
        "fallback": [[0.43, 0.37, 0.29], 0.84, 0.0],
        "demolition": "dressing",
        "note": "woven canvas awning with a muted warm stripe; dressing, no demolition",
    },
    # --- civic / hillside: stone plinth, pale concrete strips, stepped roof ---
    {
        "id": "cq_fv_civic_stone_plinth",
        "recipe": "civic_hillside",
        "layer": "plinth",
        "source": {"kind": "derive", "family": "cq_monument_granite"},
        "transform": {
            "gain": [0.78, 0.78, 0.76],
            "desaturate": 0.12,
            "roughness": 0.72,
            "metallic": 0.0,
            "normal_strength": 1.00,
            "courses_m": 0.45,
        },
        "metres_per_tile": [2.0, 1.0],
        "fallback": [[0.55, 0.54, 0.52], 0.72, 0.0],
        "demolition": "facade:cq_stone_tower_dark",
        "note": "stone retaining plinth; horizontal courses so the slope base reads as built",
    },
    {
        "id": "cq_fv_civic_concrete_pale",
        "recipe": "civic_hillside",
        "layer": "skin",
        "source": {"kind": "derive", "family": "cq_board_concrete"},
        "transform": {
            "gain": [1.12, 1.12, 1.10],
            "desaturate": 0.10,
            "roughness": 0.70,
            "metallic": 0.0,
            "normal_strength": 0.90,
        },
        "metres_per_tile": [3.0, 3.6],
        "fallback": [[0.81, 0.81, 0.79], 0.70, 0.0],
        "demolition": "facade:cq_panel_midrise",
        "note": "pale board-marked concrete strip; no universal cream override",
    },
    {
        "id": "cq_fv_civic_concrete_ash",
        "recipe": "civic_hillside",
        "layer": "skin",
        "source": {"kind": "derive", "family": "cq_board_concrete"},
        "transform": {
            "gain": [0.80, 0.80, 0.79],
            "desaturate": 0.16,
            "roughness": 0.74,
            "metallic": 0.0,
            "normal_strength": 0.95,
        },
        "metres_per_tile": [3.0, 3.6],
        "fallback": [[0.58, 0.58, 0.57], 0.74, 0.0],
        "demolition": "facade:cq_panel_midrise",
        "note": "second civic finish: ash-grey concrete so two adjacent civic blocks separate in value",
    },
    {
        "id": "cq_fv_civic_concrete_white",
        "recipe": "civic_hillside",
        "layer": "skin",
        "source": {"kind": "derive", "family": "cq_board_concrete"},
        "transform": {
            "gain": [0.98, 0.98, 0.97],
            "desaturate": 0.06,
            "roughness": 0.68,
            "metallic": 0.0,
            "normal_strength": 0.85,
        },
        "metres_per_tile": [3.0, 3.6],
        "fallback": [[0.70, 0.70, 0.69], 0.68, 0.0],
        "demolition": "facade:cq_panel_midrise",
        "note": "white concrete, the mid finish between pale and ash",
    },
    {
        "id": "cq_fv_civic_soffit_reveal",
        "recipe": "civic_hillside",
        "layer": "reveal",
        "source": {"kind": "derive", "family": "cq_stained_concrete"},
        "transform": {
            "gain": [0.60, 0.60, 0.62],
            "desaturate": 0.30,
            "roughness": 0.90,
            "metallic": 0.0,
            "normal_strength": 0.55,
        },
        "metres_per_tile": [1.8, 1.8],
        "fallback": [[0.35, 0.35, 0.33], 0.90, 0.0],
        "demolition": "facade:cq_board_concrete",
        "note": "deep reveal / soffit shadow band under the stepped roof",
    },
    # --- v0.2.13 Jiefangbei landmark typologies ---------------------------
    {
        "id": "cq_fv_retail_stone_limestone",
        "recipe": "department_stone",
        "recipes": ["retail_high_rise", "department_stone", "granite_pier"],
        "layer": "skin",
        "source": {"kind": "derive", "family": "cq_stone_department"},
        "transform": {
            "gain": [1.18, 1.14, 1.06],
            "desaturate": 0.12,
            "roughness": 0.60,
            "metallic": 0.0,
            "normal_strength": 0.70,
            "courses_m": 0.62,
        },
        "metres_per_tile": [3.0, 3.6],
        "fallback": [[0.83, 0.80, 0.73], 0.60, 0.0],
        "demolition": "facade:cq_stone_department",
        "source_building": "重庆百货 / 重庆大都会广场 stone base",
        "style": "honed pale limestone with 0.62 m courses",
        "note": "重百 / 大都会 pale limestone, honed with 0.62 m courses",
    },
    {
        "id": "cq_fv_retail_stone_sandstone",
        "recipe": "department_stone",
        "recipes": ["retail_high_rise", "department_stone", "granite_pier"],
        "layer": "skin",
        "source": {"kind": "derive", "family": "cq_stone_department"},
        "transform": {
            "gain": [1.02, 0.92, 0.78],
            "desaturate": 0.18,
            "roughness": 0.72,
            "metallic": 0.0,
            "normal_strength": 0.78,
            "courses_m": 0.62,
        },
        "metres_per_tile": [3.0, 3.6],
        "fallback": [[0.68, 0.59, 0.47], 0.72, 0.0],
        "demolition": "facade:cq_stone_department",
        "source_building": "金渝大厦 (原纽约纽约大厦), 228 m",
        "style": "warm sandstone pier infill",
        "note": "金渝-class warm sandstone pier infill, the second department finish",
    },
    {
        "id": "cq_fv_retail_stone_basalt",
        "recipe": "granite_pier",
        "recipes": ["granite_pier"],
        "layer": "skin",
        "source": {"kind": "derive", "family": "cq_stone_tower_dark"},
        "transform": {
            "gain": [0.98, 0.98, 1.00],
            "desaturate": 0.10,
            "roughness": 0.58,
            "metallic": 0.0,
            "normal_strength": 0.85,
        },
        "metres_per_tile": [3.0, 3.6],
        "fallback": [[0.33, 0.34, 0.35], 0.58, 0.0],
        "demolition": "facade:cq_stone_tower_dark",
        "source_building": "新华国际 / 重庆世界贸易中心",
        "style": "dark basalt-granite pier field",
        "note": "新华 / WTC dark basalt-granite pier field",
    },
    {
        "id": "cq_fv_glass_mullion_silver",
        "recipe": "glass_mullion",
        "recipes": ["glass_mullion", "ribbon_spandrel"],
        "layer": "skin",
        "source": {"kind": "derive", "family": "cq_glass_tower_blue"},
        "transform": {
            "gain": [1.10, 1.14, 1.20],
            "desaturate": 0.05,
            "roughness": 0.18,
            "metallic": 0.45,
            "normal_strength": 0.55,
        },
        "metres_per_tile": [12.0, 21.6],
        "fallback": [[0.46, 0.54, 0.62], 0.18, 0.45],
        "demolition": "facade:cq_glass_tower_blue",
        "source_building": "重庆环球金融中心 / WFC, 339 m",
        "style": "silver-blue vertical-line hidden-frame glass",
        "note": "WFC silver-blue vertical-line curtain wall, hidden-frame glazing",
    },
    {
        "id": "cq_fv_glass_mullion_blue",
        "recipe": "glass_mullion",
        "recipes": ["glass_mullion", "ribbon_spandrel", "bronze_crown"],
        "layer": "skin",
        "source": {"kind": "derive", "family": "cq_glass_tower_blue"},
        "transform": {
            "gain": [0.78, 0.94, 1.08],
            "desaturate": 0.0,
            "roughness": 0.22,
            "metallic": 0.40,
            "normal_strength": 0.60,
        },
        "metres_per_tile": [12.0, 21.6],
        "fallback": [[0.28, 0.41, 0.52], 0.22, 0.40],
        "demolition": "facade:cq_glass_tower_blue",
        "source_building": "英利国际购物中心 / Yingli IFC, 288 m",
        "style": "double-skin breathing blue glass",
        "note": "英利 IFC double-skin breathing glass, the cooler blue outer pane",
    },
    {
        "id": "cq_fv_glass_spandrel_pale",
        "recipe": "ribbon_spandrel",
        "recipes": ["ribbon_spandrel", "glass_mullion"],
        "layer": "skin",
        "source": {"kind": "derive", "family": "cq_glass_tower_ribbon"},
        "transform": {
            "gain": [1.12, 1.10, 1.05],
            "desaturate": 0.05,
            "roughness": 0.34,
            "metallic": 0.22,
            "normal_strength": 0.70,
        },
        "metres_per_tile": [18.0, 28.8],
        "fallback": [[0.58, 0.62, 0.62], 0.34, 0.22],
        "demolition": "facade:cq_glass_tower_ribbon",
        "source_building": "重庆世界贸易中心 / WTC, 262 m",
        "style": "pale spandrel band over green-grey glazing",
        "note": "WTC / ribbon-office pale spandrel over green-grey glazing",
    },
    {
        "id": "cq_fv_glass_bronze_amber",
        "recipe": "bronze_crown",
        "recipes": ["bronze_crown"],
        "layer": "skin",
        "source": {"kind": "derive", "family": "cq_glass_tower_ribbon"},
        "transform": {
            "gain": [1.22, 0.94, 0.62],
            "desaturate": 0.05,
            "roughness": 0.26,
            "metallic": 0.38,
            "normal_strength": 0.55,
        },
        "metres_per_tile": [12.0, 21.6],
        "fallback": [[0.64, 0.47, 0.29], 0.26, 0.38],
        "demolition": "facade:cq_glass_tower_bronze",
        "source_building": "重庆时代广场 / Times Square, 195 m",
        "style": "amber-bronze curtain wall over a department podium",
        "note": "时代广场 amber-bronze curtain wall over the department podium",
    },
    {
        "id": "cq_fv_glass_bronze_smoke",
        "recipe": "bronze_crown",
        "recipes": ["bronze_crown"],
        "layer": "skin",
        "source": {"kind": "derive", "family": "cq_glass_tower_ribbon"},
        "transform": {
            "gain": [0.92, 0.72, 0.50],
            "desaturate": 0.10,
            "roughness": 0.30,
            "metallic": 0.34,
            "normal_strength": 0.58,
        },
        "metres_per_tile": [12.0, 21.6],
        "fallback": [[0.42, 0.33, 0.25], 0.30, 0.34],
        "demolition": "facade:cq_glass_tower_bronze",
        "source_building": "重庆时代广场 / Times Square dark pane",
        "style": "smoke-bronze pane",
        "note": "deeper smoke-bronze pane for a second 时代广场-class tower",
    },
    {
        "id": "cq_fv_mixed_tile_cream",
        "recipe": "tiled_shop_row",
        "recipes": ["tiled_shop_row", "department_stone"],
        "layer": "skin",
        "source": {"kind": "procedural", "generator": "ceramic_tile"},
        "procedural": {
            "seed": 51,
            "base": [0.72, 0.68, 0.57],
            "grout": [0.46, 0.43, 0.37],
        },
        "transform": {"roughness": 0.40, "metallic": 0.0, "normal_strength": 1.00},
        "metres_per_tile": [1.20, 0.90],
        "fallback": [[0.72, 0.68, 0.57], 0.40, 0.0],
        "demolition": "facade:cq_panel_midrise",
        "source_building": "解放碑 / 八一路 1990s shop row",
        "style": "cream glazed wall tile, 300 x 150 mm",
        "note": "cream glazed wall tile, 300 x 150 mm, the 1990s 解放碑 shop row",
    },
    {
        "id": "cq_fv_mixed_tile_green",
        "recipe": "tiled_shop_row",
        "recipes": ["tiled_shop_row"],
        "layer": "skin",
        "source": {"kind": "procedural", "generator": "ceramic_tile"},
        "procedural": {
            "seed": 53,
            "base": [0.55, 0.63, 0.56],
            "grout": [0.38, 0.44, 0.39],
        },
        "transform": {"roughness": 0.40, "metallic": 0.0, "normal_strength": 1.00},
        "metres_per_tile": [1.20, 0.90],
        "fallback": [[0.55, 0.63, 0.56], 0.40, 0.0],
        "demolition": "facade:cq_panel_midrise",
        "source_building": "解放碑 / 八一路 shop row",
        "style": "pale green glazed tile",
        "note": "pale green glazed tile, the second 八一路 shop-row finish",
    },
    {
        "id": "cq_fv_mixed_panel_terracotta",
        "recipe": "tiled_shop_row",
        "recipes": ["tiled_shop_row"],
        "layer": "skin",
        "source": {"kind": "derive", "family": "cq_panel_midrise"},
        "transform": {
            "gain": [1.02, 0.88, 0.72],
            "desaturate": 0.18,
            "roughness": 0.66,
            "metallic": 0.0,
            "normal_strength": 0.80,
        },
        "metres_per_tile": [2.4, 2.4],
        "fallback": [[0.66, 0.55, 0.44], 0.66, 0.0],
        "demolition": "facade:cq_panel_midrise",
        "source_building": "解放碑 back-block 1990s mixed-use row",
        "style": "terracotta rainscreen panel",
        "note": "terracotta rainscreen panel between tile and brick",
    },
    {
        "id": "cq_fv_dept_stone_ash",
        "recipe": "department_stone",
        "recipes": ["department_stone", "granite_pier"],
        "layer": "skin",
        "source": {"kind": "derive", "family": "cq_stone_tower_dark"},
        "transform": {
            "gain": [1.14, 1.14, 1.12],
            "desaturate": 0.12,
            "roughness": 0.62,
            "metallic": 0.0,
            "normal_strength": 0.72,
        },
        "metres_per_tile": [3.0, 3.6],
        "fallback": [[0.53, 0.53, 0.51], 0.62, 0.0],
        "demolition": "facade:cq_stone_tower_dark",
        "source_building": "金鹰财富中心 / 银座广场, 解放碑",
        "style": "ash stone cladding",
        "note": "金鹰 / 银座 ash stone cladding, the cooler department finish",
    },
    {
        "id": "cq_fv_mullion_fin_silver",
        "recipe": "glass_mullion",
        "recipes": ["glass_mullion", "ribbon_spandrel"],
        "layer": "fin",
        "source": {"kind": "derive", "family": "cq_painted_metal"},
        "transform": {
            "gain": [1.20, 1.20, 1.22],
            "desaturate": 0.05,
            "roughness": 0.30,
            "metallic": 0.88,
            "normal_strength": 1.10,
        },
        "metres_per_tile": [0.9, 1.2],
        "fallback": [[0.74, 0.75, 0.76], 0.30, 0.88],
        "demolition": "dressing",
        "source_building": "重庆环球金融中心 / WFC vertical mullion",
        "style": "silver anodized mullion at a 0.9 m pitch",
        "note": "WFC silver anodized mullion fin at a 0.9 m pitch",
    },
    {
        "id": "cq_fv_pier_stone_dark",
        "recipe": "granite_pier",
        "recipes": ["granite_pier", "department_stone"],
        "layer": "fin",
        "source": {"kind": "derive", "family": "cq_stone_tower_dark"},
        "transform": {
            "gain": [0.92, 0.92, 0.94],
            "desaturate": 0.10,
            "roughness": 0.70,
            "metallic": 0.0,
            "normal_strength": 1.00,
        },
        "metres_per_tile": [3.6, 3.6],
        "fallback": [[0.31, 0.32, 0.33], 0.70, 0.0],
        "demolition": "facade:cq_stone_tower_dark",
        "source_building": "新华国际 / 重庆世界贸易中心 granite pier",
        "style": "dark granite pier, 0.85 m wide at a 3.6 m pitch",
        "note": "新华 / WTC wide granite pier, 0.85 m wide at a 3.6 m pitch",
    },
    {
        "id": "cq_fv_spandrel_band_pale",
        "recipe": "ribbon_spandrel",
        "recipes": ["ribbon_spandrel", "glass_mullion", "bronze_crown"],
        "layer": "band",
        "source": {"kind": "derive", "family": "cq_glass_tower_ribbon"},
        "transform": {
            "gain": [1.20, 1.18, 1.12],
            "desaturate": 0.05,
            "roughness": 0.40,
            "metallic": 0.20,
            "normal_strength": 1.20,
        },
        "metres_per_tile": [3.6, 1.6],
        "fallback": [[0.62, 0.66, 0.66], 0.40, 0.20],
        "demolition": "dressing",
        "source_building": "英利 IFC / WTC spandrel band",
        "style": "pale spandrel band under the crown",
        "note": "pale spandrel band under the crown, the ribbon-office rhythm",
    },
    {
        "id": "cq_fv_crown_bronze_lit",
        "recipe": "bronze_crown",
        "recipes": ["bronze_crown"],
        "layer": "cap",
        "source": {"kind": "derive", "family": "cq_painted_metal"},
        "transform": {
            "gain": [1.30, 0.98, 0.55],
            "desaturate": 0.05,
            "roughness": 0.34,
            "metallic": 0.55,
            "normal_strength": 0.60,
        },
        "metres_per_tile": [2.4, 2.4],
        "fallback": [[0.72, 0.52, 0.26], 0.34, 0.55],
        "demolition": "facade:cq_glass_tower_bronze",
        "source_building": "重庆时代广场 / Times Square lit crown band",
        "style": "lit bronze crown band",
        "note": "lit bronze crown band, the 时代广场 night signature",
    },
    {
        "id": "cq_fv_sign_frame_red",
        "recipe": "department_stone",
        "recipes": ["department_stone", "tiled_shop_row"],
        "layer": "fin",
        "source": {"kind": "derive", "family": "cq_red_band"},
        "transform": {
            "gain": [0.95, 0.95, 0.95],
            "desaturate": 0.0,
            "roughness": 0.48,
            "metallic": 0.30,
            "normal_strength": 0.90,
        },
        "metres_per_tile": [2.0, 1.0],
        "fallback": [[0.52, 0.17, 0.13], 0.48, 0.30],
        "demolition": "dressing",
        "source_building": "重庆百货 / 八一路 storefront signage",
        "style": "red signage frame over the shop band",
        "note": "red signage frame over the shop band, 重百 / 八一路 storefront",
    },
    {
        "id": "cq_fv_landmark_wfc_crown",
        "recipe": "landmark_wfc",
        "recipes": [],
        "layer": "cap",
        "source": {"kind": "derive", "family": "cq_glass_tower_blue"},
        "transform": {
            "gain": [1.35, 1.42, 1.50],
            "desaturate": 0.0,
            "roughness": 0.14,
            "metallic": 0.60,
            "normal_strength": 0.45,
        },
        "metres_per_tile": [3.0, 1.8],
        "fallback": [[0.64, 0.72, 0.80], 0.14, 0.60],
        "demolition": "facade:cq_glass_tower_blue",
        "source_building": "重庆环球金融中心 / WFC faceted star crown",
        "style": "hidden-frame reflective faceted glass crown",
        "note": "WFC faceted star crown, hidden-frame reflective glass",
    },
    {
        "id": "cq_fv_landmark_times_crown",
        "recipe": "landmark_times",
        "recipes": [],
        "layer": "cap",
        "source": {"kind": "derive", "family": "cq_painted_metal"},
        "transform": {
            "gain": [1.35, 1.02, 0.55],
            "desaturate": 0.0,
            "roughness": 0.30,
            "metallic": 0.65,
            "normal_strength": 0.55,
        },
        "metres_per_tile": [3.0, 1.8],
        "fallback": [[0.74, 0.55, 0.28], 0.30, 0.65],
        "demolition": "facade:cq_glass_tower_bronze",
        "source_building": "重庆时代广场 / Times Square gold crown",
        "style": "gold stepped crown with an LED band",
        "note": "时代广场 gold crown and LED band above the bronze curtain wall",
    },
    {
        "id": "cq_fv_landmark_xinhua_node",
        "recipe": "landmark_xinhua",
        "recipes": [],
        "layer": "band",
        "source": {"kind": "derive", "family": "cq_stone_tower_dark"},
        "transform": {
            "gain": [1.22, 1.18, 1.10],
            "desaturate": 0.08,
            "roughness": 0.58,
            "metallic": 0.0,
            "normal_strength": 0.95,
        },
        "metres_per_tile": [3.0, 1.2],
        "fallback": [[0.57, 0.55, 0.50], 0.58, 0.0],
        "demolition": "facade:cq_stone_tower_dark",
        "source_building": "新华国际 / Xinhua '竹节' node band",
        "style": "three-storey stone node band with chamfered corners",
        "note": "新华 '竹节' three-storey node band with chamfered corners",
    },
    {
        "id": "cq_fv_landmark_daduhui_ribbon",
        "recipe": "landmark_daduhui",
        "recipes": [],
        "layer": "band",
        "source": {"kind": "derive", "family": "cq_glass_tower_ribbon"},
        "transform": {
            "gain": [1.15, 1.15, 1.12],
            "desaturate": 0.05,
            "roughness": 0.38,
            "metallic": 0.18,
            "normal_strength": 0.70,
        },
        "metres_per_tile": [4.0, 1.2],
        "fallback": [[0.70, 0.70, 0.66], 0.38, 0.18],
        "demolition": "facade:cq_glass_tower_ribbon",
        "source_building": "重庆大都会东方广场 horizontal facade",
        "style": "silk-ribbon panel and box-module fascia",
        "note": "大都会 horizontal silk-ribbon panel and box-module fascia",
    },
]

# Real Jiefangbei buildings / styles each v0.2.12 recipe language is grounded
# in.  A spec may override these; otherwise the recipe's grounding is recorded
# so every shipped family names a real source building/style in the manifest.
GROUNDING_BY_RECIPE = {
    "retail_high_rise": (
        "解放碑 1990s stone retail block (重百 / 大都会 language)",
        "honed pale stone shop base, metal fins and a recessed cap",
    ),
    "office": (
        "WFC / 英利 / WTC class curtain-wall tower",
        "clear glazed entrance, teal or smoke curtain wall, mechanical band",
    ),
    "older_mixed_use": (
        "解放碑 back-block mixed-use row (八一路 shop-row language)",
        "warm ceramic tile or brick, awnings and a weathered parapet",
    ),
    "civic_hillside": (
        "国泰艺术中心 / 洪崖洞 hillside civic block",
        "stone plinth, pale concrete strips and a stepped roof",
    ),
}


def grounding(spec: dict) -> tuple[str, str]:
    if spec.get("source_building") and spec.get("style"):
        return spec["source_building"], spec["style"]
    return GROUNDING_BY_RECIPE.get(
        spec["recipe"],
        (
            "Jiefangbei CBD facade study",
            spec.get("note", "composed facade finish"),
        ),
    )


# ---------------------------------------------------------------------------
# Small image helpers
# ---------------------------------------------------------------------------


def digest_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def digest_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def load_rgb(path: Path, size: int) -> np.ndarray:
    image = Image.open(path).convert("RGB")
    if image.size != (size, size):
        image = image.resize((size, size), Image.Resampling.LANCZOS)
    return np.asarray(image, dtype=np.float32) / 255.0


def load_gray(path: Path, size: int) -> np.ndarray:
    image = Image.open(path).convert("L")
    if image.size != (size, size):
        image = image.resize((size, size), Image.Resampling.LANCZOS)
    return np.asarray(image, dtype=np.float32) / 255.0


def normal_from_height(height: np.ndarray, strength: float) -> np.ndarray:
    """Sobel height field -> tangent-space normal (OpenGL +Y, wrap-around)."""
    xm = np.roll(height, 1, axis=1)
    xp = np.roll(height, -1, axis=1)
    ym = np.roll(height, 1, axis=0)
    yp = np.roll(height, -1, axis=0)
    dx = (xp - xm) * strength
    dy = (yp - ym) * strength
    length = np.sqrt(dx * dx + dy * dy + 1.0)
    nx = (-dx / length) * 0.5 + 0.5
    ny = (dy / length) * 0.5 + 0.5
    nz = (1.0 / length) * 0.5 + 0.5
    return np.stack([nx, ny, nz], axis=-1)


def flatten_normal(normal: np.ndarray, keep: float) -> np.ndarray:
    flat = np.array([0.5, 0.5, 1.0], dtype=np.float32)
    out = flat + (normal - flat) * np.clip(keep, 0.0, 1.25)
    return np.clip(out, 0.0, 1.0)


def overlay_courses(albedo: np.ndarray, height: np.ndarray, courses_m: float, tile_v: float) -> None:
    """Darken one row band per course and recess it in the height field."""
    if courses_m <= 0.0:
        return
    rows = max(4.0, SIZE * courses_m / max(tile_v, 0.1))
    y = np.arange(SIZE, dtype=np.float32)[:, None]
    phase = np.mod(y, rows) / rows
    joint = np.clip(1.0 - np.minimum(phase, 1.0 - phase) * rows / 2.2, 0.0, 1.0) ** 2
    albedo *= (1.0 - 0.16 * joint)[..., None]
    height -= 0.10 * joint


def overlay_streaks(albedo: np.ndarray, amount: float, seed: int = 7) -> np.ndarray:
    """Vertical rain streaks below a ledge, deterministic noise only."""
    if amount <= 0.0:
        return albedo
    rng = np.random.default_rng(seed)
    columns = rng.normal(0.0, 1.0, SIZE).astype(np.float32)
    kernel = np.hanning(9)
    kernel /= kernel.sum()
    columns = np.convolve(columns, kernel, mode="same")
    columns = np.clip(columns, -1.0, 1.0)
    y = np.arange(SIZE, dtype=np.float32) / SIZE
    falloff = np.clip(1.0 - y, 0.0, 1.0) ** 0.6
    streak = columns[None, :] * falloff[:, None]
    return albedo * (1.0 + amount * streak)[..., None]


def encode_albedo(albedo: np.ndarray, path: Path) -> None:
    data = np.clip(albedo * 255.0, 0.0, 255.0).astype(np.uint8)
    Image.fromarray(data, "RGB").save(path, quality=92)


def save_thumbnail(path: Path, dest: Path, quality: int) -> None:
    Image.open(path).resize((LOW, LOW), Image.Resampling.LANCZOS).save(dest, quality=quality)


# ---------------------------------------------------------------------------
# Procedural generators (no external imagery, fixed seeds)
# ---------------------------------------------------------------------------


def brick_course(seed: int = 41) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """215 x 75 mm running bond at 1.35 x 1.20 m per tile."""
    rng = np.random.default_rng(seed)
    brick_h = max(4, int(round(SIZE * 0.075 / 1.20)))
    brick_w = max(8, int(round(SIZE * 0.225 / 1.35)))
    rows = SIZE // brick_h + 1
    cols = SIZE // brick_w + 2
    tone = rng.uniform(-0.09, 0.09, (rows, cols)).astype(np.float32)
    albedo = np.zeros((SIZE, SIZE, 3), dtype=np.float32)
    height = np.zeros((SIZE, SIZE), dtype=np.float32)
    base = np.array([0.47, 0.32, 0.24], dtype=np.float32)
    mortar = np.array([0.55, 0.52, 0.47], dtype=np.float32)
    joint_px = max(2, brick_h // 6)
    for cy in range(rows):
        offset = (brick_w // 2) if cy % 2 else 0
        y0 = cy * brick_h
        y1 = y0 + brick_h
        for cx in range(cols):
            x0 = cx * brick_w - offset
            x1 = x0 + brick_w
            y0c, y1c = y0, min(y1, SIZE)
            for x0c, x1c in ((x0, x1), (x0 + SIZE, x1 + SIZE), (x0 - SIZE, x1 - SIZE)):
                ax0, ax1 = max(0, x0c), min(SIZE, x1c)
                if ax0 >= ax1 or y0c >= y1c:
                    continue
                shade = tone[cy, cx]
                albedo[y0c:y1c, ax0:ax1] = np.clip(
                    base + np.array([shade, shade * 0.8, shade * 0.6], dtype=np.float32),
                    0.0,
                    1.0,
                )
                # Recessed mortar on the brick's own right and bottom edge.
                albedo[y0c:y1c, ax0 : min(ax1, ax0 + joint_px)] = mortar
                albedo[min(y1c - 1, y1c - joint_px) : y1c, ax0:ax1] = mortar
                height[y0c:y1c, ax0:ax1] = 0.55 + shade
    grain = rng.normal(0.0, 0.006, (SIZE, SIZE)).astype(np.float32)
    albedo = np.clip(albedo + grain[..., None], 0.0, 1.0)
    height = np.clip(height + rng.normal(0.0, 0.01, (SIZE, SIZE)).astype(np.float32), 0.0, 1.0)
    rough = np.full((SIZE, SIZE), 0.78, dtype=np.float32)
    rough += rng.normal(0.0, 0.05, (SIZE, SIZE)).astype(np.float32)
    return albedo, height, np.clip(rough, 0.05, 0.98)


def ceramic_tile(
    seed: int = 43,
    base: tuple = (0.66, 0.56, 0.42),
    grout: tuple = (0.42, 0.38, 0.32),
) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """300 x 150 mm glazed tile at 1.20 x 0.90 m per tile."""
    rng = np.random.default_rng(seed)
    cell_w = max(8, int(round(SIZE * 0.30 / 1.20)))
    cell_h = max(6, int(round(SIZE * 0.15 / 0.90)))
    cols = SIZE // cell_w + 1
    rows = SIZE // cell_h + 1
    tone = rng.uniform(-0.05, 0.05, (rows, cols)).astype(np.float32)
    albedo = np.zeros((SIZE, SIZE, 3), dtype=np.float32)
    height = np.zeros((SIZE, SIZE), dtype=np.float32)
    base = np.array(base, dtype=np.float32)
    grout = np.array(grout, dtype=np.float32)
    for cy in range(rows):
        for cx in range(cols):
            x0 = cx * cell_w
            y0 = cy * cell_h
            x1 = min(SIZE, x0 + cell_w)
            y1 = min(SIZE, y0 + cell_h)
            albedo[y0:y1, x0:x1] = np.clip(base + tone[cy, cx], 0.0, 1.0)
            albedo[y0:y1, x0 : min(x1, x0 + 2)] = grout
            albedo[y0:y1, max(x0, x1 - 2) : x1] = grout
            albedo[y0 : min(y1, y0 + 2), x0:x1] = grout
            albedo[max(y0, y1 - 2) : y1, x0:x1] = grout
            height[y0 + 2 : y1 - 2, x0 + 2 : x1 - 2] = 0.75
    glaze = rng.normal(0.0, 0.004, (SIZE, SIZE)).astype(np.float32)
    albedo = np.clip(albedo + glaze[..., None], 0.0, 1.0)
    rough = np.where(height > 0.5, 0.34, 0.72).astype(np.float32)
    rough += rng.normal(0.0, 0.02, (SIZE, SIZE)).astype(np.float32)
    return albedo, height, np.clip(rough, 0.05, 0.98)


def awning_canvas(seed: int = 47) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """Woven canvas with one muted warm stripe; 2.0 x 1.0 m per tile."""
    rng = np.random.default_rng(seed)
    xs = np.arange(SIZE, dtype=np.float32)[:, None]
    ys = np.arange(SIZE, dtype=np.float32)[None, :]
    weave = 0.5 + 0.5 * np.sin(xs * math.tau / 4.0) * np.sin(ys * math.tau / 4.0)
    height = 0.45 + 0.18 * weave
    stripe = np.mod(np.floor(xs / (SIZE / 24.0)), 2.0)
    base = np.array([0.47, 0.40, 0.31], dtype=np.float32)
    accent = np.array([0.40, 0.34, 0.27], dtype=np.float32)
    albedo = np.where(stripe > 0.5, accent, base) + (weave - 0.5)[..., None] * 0.05
    albedo = np.broadcast_to(albedo, (SIZE, SIZE, 3)).copy()
    albedo = np.clip(albedo + rng.normal(0.0, 0.004, albedo.shape).astype(np.float32), 0.0, 1.0)
    rough = np.full((SIZE, SIZE), 0.84, dtype=np.float32)
    return albedo, height, rough


PROCEDURAL = {
    "brick_course": brick_course,
    "ceramic_tile": ceramic_tile,
    "awning_canvas": awning_canvas,
}

# ---------------------------------------------------------------------------
# One family
# ---------------------------------------------------------------------------


def build_family(spec: dict, source_meta: dict) -> dict:
    ident = spec["id"]
    transform = spec.get("transform", {})
    tile_u, tile_v = spec["metres_per_tile"]
    target_rough = float(transform.get("roughness", 0.6))
    target_metal = float(transform.get("metallic", 0.0))

    if spec["source"]["kind"] == "derive":
        src_family = spec["source"]["family"]
        src_dir = SOURCE_ROOT / src_family
        albedo = load_rgb(src_dir / "albedo.jpg", SIZE)
        normal = load_rgb(src_dir / "normal.jpg", SIZE)
        detail = load_gray(src_dir / "roughness.jpg", SIZE)
        gain = np.array(transform.get("gain", [1.0, 1.0, 1.0]), dtype=np.float32)
        albedo = albedo * gain
        desat = float(transform.get("desaturate", 0.0))
        if desat > 0.0:
            luma = (albedo * np.array([0.2126, 0.7152, 0.0722], dtype=np.float32)).sum(axis=-1)
            albedo = albedo * (1.0 - desat) + luma[..., None] * desat
        height = 0.5 + (normal[..., 1] - 0.5)
        overlay_courses(albedo, height, float(transform.get("courses_m", 0.0)), tile_v)
        albedo = overlay_streaks(albedo, float(transform.get("streaks", 0.0)))
        normal = flatten_normal(normal, float(transform.get("normal_strength", 1.0)))
        rough = np.clip(target_rough + (detail - float(detail.mean())) * 0.10, 0.05, 0.98)
        source_record = {
            "kind": "derive",
            "family": src_family,
            **source_meta[src_family],
            "transform": {
                "gain": [round(float(v), 4) for v in gain],
                "desaturate": round(desat, 4),
                "roughness": round(target_rough, 4),
                "metallic": round(target_metal, 4),
                "normal_strength": round(float(transform.get("normal_strength", 1.0)), 4),
                "courses_m": round(float(transform.get("courses_m", 0.0)), 4),
                "streaks": round(float(transform.get("streaks", 0.0)), 4),
            },
        }
    else:
        generator = spec["source"]["generator"]
        options = spec.get("procedural", {})
        albedo, height, rough = PROCEDURAL[generator](**options)
        normal = normal_from_height(height, 2.2)
        source_record = {
            "kind": "procedural",
            "generator": f"tools/cq_fv_bake.py:{generator}",
            "seed": "fixed",
            "note": "generated from a fixed seed; no external imagery",
        }

    albedo = np.clip(albedo, 0.0, 1.0)
    out = TEX_ROOT / ident
    out.mkdir(parents=True, exist_ok=True)
    encode_albedo(albedo, out / "albedo.jpg")
    values = np.clip(normal * 255.0, 0.0, 255.0).astype(np.uint8)
    Image.fromarray(values, "RGB").save(out / "normal.jpg", quality=95)
    rough_gray = np.clip(rough * 255.0, 0.0, 255.0).astype(np.uint8)
    Image.fromarray(rough_gray, "L").save(out / "roughness.jpg", quality=95)
    arm = np.stack(
        [
            np.full((SIZE, SIZE), 255.0, dtype=np.float32),
            rough,
            np.full((SIZE, SIZE), target_metal, dtype=np.float32),
        ],
        axis=-1,
    )
    Image.fromarray(np.clip(arm * 255.0, 0.0, 255.0).astype(np.uint8), "RGB").save(
        out / "rough.jpg", quality=95
    )
    save_thumbnail(out / "albedo.jpg", out / "albedo_low.jpg", 90)
    save_thumbnail(out / "normal.jpg", out / "normal_low.jpg", 95)
    save_thumbnail(out / "rough.jpg", out / "rough_low.jpg", 95)

    files = {}
    total = 0
    for name in (
        "albedo.jpg",
        "albedo_low.jpg",
        "normal.jpg",
        "normal_low.jpg",
        "rough.jpg",
        "rough_low.jpg",
        "roughness.jpg",
    ):
        path = out / name
        size = path.stat().st_size
        total += size
        files[name] = {"bytes": size, "sha256": digest_file(path)}

    fallback_rgb, fallback_rough, fallback_metal = spec["fallback"]
    source_building, style = grounding(spec)
    return {
        "id": ident,
        "runtime_dir": f"assets/maps/chongqing_cbd/textures/{ident}",
        "recipe": spec["recipe"],
        "recipes": spec.get("recipes", [spec["recipe"]]),
        "layer": spec["layer"],
        "note": spec["note"],
        "source_building": source_building,
        "style": style,
        "license": LICENCE,
        "license_url": LICENCE_URL,
        "baked": BAKED,
        "metres_per_tile": tile_u,
        "metres_per_tile_v": tile_v,
        "normal_convention": "OpenGL +Y (green up), tangent space, linear data",
        "arm_packing": "R=ambient occlusion, G=roughness, B=metallic (all linear)",
        "fallback": {
            "rgb": [round(float(v), 4) for v in fallback_rgb],
            "roughness": round(float(fallback_rough), 4),
            "metallic": round(float(fallback_metal), 4),
        },
        "demolition": spec["demolition"],
        "source": source_record,
        "files": files,
        "total_bytes": total,
    }


def load_source_meta() -> dict:
    manifest = json.loads(SOURCE_MANIFEST.read_text())
    out = {}
    for family in manifest["families"]:
        upstream = {
            "upstream_id": family.get("upstream_id"),
            "upstream_url": family.get("upstream_url"),
            "author": family.get("author"),
            "license": family.get("license"),
            "license_url": family.get("license_url"),
            "upstream_zip_sha256": family.get("upstream_zip_sha256"),
            "source_files": {},
        }
        for name in ("albedo.jpg", "normal.jpg", "roughness.jpg"):
            record = family.get("files", {}).get(name)
            if record:
                upstream["source_files"][name] = record["sha256"]
        out[family["id"]] = upstream
    return out


def research_notes() -> list:
    """CC0 catalogue research: which real material each frontage type needs.

    These are the ambientCG CC0 1.0 assets the recipes are matched against.
    Families already committed in this checkout are marked `bundled`; the rest
    are recorded as reviewed candidates for a future source swap.  Nothing here
    is traced into geometry.
    """
    return [
        {
            "frontage": "retail_high_rise / pale honed stone base",
            "upstream_id": "Granite002A",
            "upstream_url": "https://ambientcg.com/view?id=Granite002A",
            "license": LICENCE,
            "bundled_as": "cq_monument_granite",
            "note": "pale grey granite, 1.2 m tile; honed by lowering normal strength, not by recolouring the whole map",
        },
        {
            "frontage": "retail_high_rise / champagne and bronze fins",
            "upstream_id": "Metal032",
            "upstream_url": "https://ambientcg.com/view?id=Metal032",
            "license": LICENCE,
            "bundled_as": "cq_painted_metal",
            "note": "smooth painted metal; the two fin finishes are linear gains on one CC0 sheet, metallic 0.82-0.86",
        },
        {
            "frontage": "office / clear glazed entrance and curtain wall",
            "upstream_id": "Facade001",
            "upstream_url": "https://ambientcg.com/view?id=Facade001",
            "license": LICENCE,
            "bundled_as": "cq_glass_tower_blue",
            "note": "blue-grey reflective curtain wall with a mullion grid; desaturated for clear glass, tinted for the teal band",
        },
        {
            "frontage": "office / smoke curtain wall",
            "upstream_id": "Facade006",
            "upstream_url": "https://ambientcg.com/view?id=Facade006",
            "license": LICENCE,
            "bundled_as": "cq_glass_tower_ribbon",
            "note": "spandrel ribbon over green-grey glazing; the smoke variant keeps the spandrel rhythm and drops the green",
        },
        {
            "frontage": "office / darker mechanical band",
            "upstream_id": "CorrugatedSteel005",
            "upstream_url": "https://ambientcg.com/view?id=CorrugatedSteel005",
            "license": LICENCE,
            "bundled_as": "cq_shutter_steel",
            "note": "corrugated steel; the corrugation is the louvre rhythm, so no painted-on louvres",
        },
        {
            "frontage": "older_mixed_use / warm ceramic tile",
            "upstream_id": "Tiles074",
            "upstream_url": "https://ambientcg.com/view?id=Tiles074",
            "license": LICENCE,
            "bundled_as": None,
            "note": "reviewed CC0 glazed wall tile; the shipped family is procedural (fixed seed) because no CC0 wall tile is committed in this checkout",
        },
        {
            "frontage": "older_mixed_use / warm brick",
            "upstream_id": "Bricks075A",
            "upstream_url": "https://ambientcg.com/view?id=Bricks075A",
            "license": LICENCE,
            "bundled_as": None,
            "note": "reviewed CC0 brick; the shipped family is procedural at a real 215 x 75 mm course so the masonry scale reads at eye height",
        },
        {
            "frontage": "older_mixed_use / awning canvas",
            "upstream_id": "Fabric066",
            "upstream_url": "https://ambientcg.com/view?id=Fabric066",
            "license": LICENCE,
            "bundled_as": None,
            "note": "reviewed CC0 woven fabric; the shipped family is procedural with a muted warm stripe",
        },
        {
            "frontage": "civic_hillside / stone retaining plinth, pale concrete, deep reveal",
            "upstream_id": "Concrete034",
            "upstream_url": "https://ambientcg.com/view?id=Concrete034",
            "license": LICENCE,
            "bundled_as": "cq_board_concrete",
            "note": "board-formed concrete; plinth courses and the dark reveal are the same CC0 sheet at different gains and normal strengths",
        },
    ]


def build_manifest(families: list, source_meta: dict) -> dict:
    used_sources = {}
    for family in families:
        source = family["source"]
        if source["kind"] == "derive":
            used_sources[source["family"]] = {
                key: source[key]
                for key in (
                    "family",
                    "upstream_id",
                    "upstream_url",
                    "author",
                    "license",
                    "license_url",
                    "upstream_zip_sha256",
                    "source_files",
                )
                if key in source
            }
    return {
        "schema_version": 1,
        "namespace": "assets/maps/chongqing_cbd/textures",
        "generated_by": "tools/cq_fv_bake.py",
        "baked": BAKED,
        "owner": "F (facades), v0.2.13",
        "engine_contract": {
            "files": [
                "albedo.jpg",
                "albedo_low.jpg",
                "normal.jpg",
                "normal_low.jpg",
                "rough.jpg",
                "rough_low.jpg",
                "roughness.jpg",
            ],
            "albedo": "sRGB, 512 px, 128 px thumbnail resident",
            "normal": "linear OpenGL +Y tangent space",
            "arm": "rough.jpg: R=AO, G=roughness, B=metallic",
            "uv": "metres_per_tile is the facade U repeat in metres, metres_per_tile_v the storey repeat",
        },
        "license": LICENCE,
        "license_url": LICENCE_URL,
        "no_tracing": (
            "Derived families are arithmetic transforms of committed ambientCG CC0 1.0 "
            "photo scans; procedural families are fixed-seed synthesis. No photograph, "
            "map tile or architectural drawing was traced to produce geometry or texture."
        ),
        "sources": used_sources,
        "research": research_notes(),
        "families": families,
        "totals": {
            "families": len(families),
            "bytes": sum(family["total_bytes"] for family in families),
            "derived": sum(1 for family in families if family["source"]["kind"] == "derive"),
            "procedural": sum(
                1 for family in families if family["source"]["kind"] == "procedural"
            ),
        },
    }


def write_manifest(manifest: dict) -> None:
    MANIFEST.write_text(json.dumps(manifest, indent=2, sort_keys=False) + "\n")


def verify_source_digests(source_meta: dict) -> list:
    problems = []
    for family, meta in source_meta.items():
        for name, expected in meta.get("source_files", {}).items():
            path = SOURCE_ROOT / family / name
            if not path.is_file():
                problems.append(f"missing source {path}")
                continue
            actual = digest_file(path)
            if actual != expected:
                problems.append(f"source digest drift {path}: {actual} != {expected}")
    return problems


def check() -> int:
    if not MANIFEST.is_file():
        print(f"missing manifest: {MANIFEST}", file=sys.stderr)
        return 1
    manifest = json.loads(MANIFEST.read_text())
    problems = []
    for family in manifest["families"]:
        for name, record in family["files"].items():
            path = TEX_ROOT / family["id"] / name
            if not path.is_file():
                problems.append(f"missing {path}")
                continue
            actual = digest_file(path)
            if actual != record["sha256"]:
                problems.append(f"digest mismatch {path}")
    problems.extend(verify_source_digests(load_source_meta()))
    for line in problems:
        print(f"cq_fv_bake: {line}", file=sys.stderr)
    if problems:
        return 1
    print(
        "cq_fv_bake: OK "
        f"{manifest['totals']['families']} families / {manifest['totals']['bytes']} bytes"
    )
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="verify shipped digests")
    parser.add_argument("--only", action="append", default=[], help="bake one family id")
    args = parser.parse_args()

    if args.check:
        return check()

    source_meta = load_source_meta()
    problems = verify_source_digests(source_meta)
    if problems:
        for line in problems:
            print(f"cq_fv_bake: {line}", file=sys.stderr)
        print("cq_fv_bake: refusing to bake from drifted CC0 sources", file=sys.stderr)
        return 1

    selected = [spec for spec in FAMILIES if not args.only or spec["id"] in args.only]
    if not selected:
        print(f"cq_fv_bake: no family matched {args.only}", file=sys.stderr)
        return 1

    baked = {}
    for spec in selected:
        record = build_family(spec, source_meta)
        baked[spec["id"]] = record
        print(f"cq_fv_bake: {spec['id']} {record['total_bytes']} bytes")

    # `--only` keeps the manifest complete: reuse the previous record for the
    # families that were not re-baked in this run.
    if args.only and MANIFEST.is_file():
        previous = {family["id"]: family for family in json.loads(MANIFEST.read_text())["families"]}
        for spec in FAMILIES:
            baked.setdefault(spec["id"], previous.get(spec["id"]))
    families = [baked[spec["id"]] for spec in FAMILIES if baked.get(spec["id"])]
    missing = [spec["id"] for spec in FAMILIES if not baked.get(spec["id"])]
    if missing:
        print(f"cq_fv_bake: manifest would miss {missing}", file=sys.stderr)
        return 1

    manifest = build_manifest(families, source_meta)
    write_manifest(manifest)
    print(
        "cq_fv_bake: wrote "
        f"{manifest['totals']['families']} families, {manifest['totals']['bytes']} bytes -> {MANIFEST.relative_to(ROOT)}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
