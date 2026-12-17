#!/usr/bin/env python3
"""v0.2.7 W0-A2 material board and pack census (read-only).

Answers the questions ticket A2 asks *before* anything is imported or rebound:

* for every shipping facade/surface set: physical repeat, channel convention,
  albedo colour space, normal convention, roughness range, provenance and the
  surfaces that actually bind it;
* which maps the release loader will really open, and which required map is
  missing so the runtime falls back to a solid texel;
* what the far (HLOD atlas) path binds versus what merely exists on disk.

Nothing here writes to `assets/`, changes a binding or touches Rust. The tool
re-derives every number from the committed bytes on each run and fails if the
runtime contract it documents has drifted away from the source.

Usage:
  python3 tools/report_v027_materials.py                 # census + images
  python3 tools/report_v027_materials.py --no-render     # census only
  python3 tools/report_v027_materials.py --out-dir DIR   # default captures/v027/materials

Exit code 0 when every structural check passes, 1 when a FAIL is recorded.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import sys

from PIL import Image, ImageChops, ImageDraw, ImageStat

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FACADES = "assets/textures/hk_facades"
SURFACES = "assets/textures/hk_surfaces"
FACADE_MANIFEST = os.path.join(FACADES, "facades_manifest.json")
SURFACE_MANIFEST = os.path.join(SURFACES, "surfaces_manifest.json")
ATLAS = os.path.join(FACADES, "atlas", "albedo.jpg")
DEFAULT_OUT = "captures/v027/materials"

# ---------------------------------------------------------------------------
# The runtime contract, as grepped from the release source.
#
# Each entry is (check id, relative file, needle, must_be_present, note). A
# missing needle means the contract this report documents no longer matches the
# code, so the census is stale and must not be quoted as release evidence.
# ---------------------------------------------------------------------------

CONTRACT = [
    ("C01", "crates/engine_render/src/streaming.rs",
     "pub const LOW_MIP_SIZE: u32 = 128;", True,
     "always-resident mip edge"),
    ("C02", "crates/engine_render/src/streaming.rs",
     "pub const HIGH_RES_SIZE: u32 = 1024;", True,
     "Standard/Ultra promotion edge"),
    ("C03", "crates/engine_render/src/streaming.rs",
     "pub const HIGH_RES_SIZE_PERFORMANCE: u32 = 512;", True,
     "Performance promotion edge"),
    ("C04", "crates/engine_render/src/streaming.rs",
     '&["rough.jpg", "rough.png"]', True,
     "packed ARM is the only roughness source the streamer reads"),
    ("C05", "crates/engine_render/src/streaming.rs",
     "fn fit_edge(", True,
     "promotion fits inside max_edge and keeps the source aspect (v0.2.7 W1)"),
    ("C06", "crates/engine_render/src/material.rs",
     '&[d.join("albedo.jpg"), d.join("albedo.png")]', True,
     "initial low-mip albedo candidate list"),
    ("C07", "crates/engine_render/src/material.rs",
     "pub const SURFACE_MASK_FILE: &str = \"surface_mask.png\";", True,
     "basin/cover/emission mask name"),
    ("C08", "crates/GTCSA/src/city_chunks/archetypes.rs",
     "pub const STOREY_MODULE_M: f32 = 3.6;", True,
     "single wall UV denominator"),
    ("C09", "crates/GTCSA/src/city_chunks/archetypes.rs",
     "base.x / repeat.x.max(0.01),", True,
     "wall UV projection divides by the family's own repeat"),
    ("C10", "crates/GTCSA/src/city_chunks/street_net.rs",
     "let u_a0 = station / asphalt_repeat.x;", True,
     "road U = cumulative station / the asphalt family repeat"),
    ("C11", "crates/GTCSA/src/city_chunks/street_net.rs",
     "Vec2::new(u_c1, CURB_HEIGHT_M / curb_repeat.y),", True,
     "curb V = face height / the granite family repeat"),
    ("C12", "crates/GTCSA/src/city_chunks/street_net.rs",
     "Vec2::new(u_p1, WALK_WIDTH_M / paving_repeat.y),", True,
     "paving V = width / the paving family repeat"),
    ("C13", "crates/GTCSA/src/city_chunks/street_net.rs",
     "tangent: [1.0, 0.0, 0.0, 1.0],", False,
     "street ribbons no longer hardcode a +X tangent (fixed in 035b92e)"),
    ("C14", "crates/GTCSA/src/city_chunks/mod.rs",
     "let ground_material = facade_materials[FacadeMaterial::SidewalkPavingBlocks.index()];",
     True, "expansion plate and every apron share one paving material"),
    ("C15", "crates/GTCSA/src/city_chunks/mod.rs",
     "Some(&crate::runtime_paths::asset_path(FACADE_ATLAS_DIR)),", True,
     "far path binds the atlas directory"),
    ("C16", "assets/shaders/pbr.wgsl",
     "let arm = textureSample(t_arm, s_linear, sample_uv);", True,
     "shader samples one packed ARM texture"),
    ("C17", "assets/shaders/pbr.wgsl", "t_emission", False,
     "no emissive texture binding exists in the PBR shader"),
    ("C18", "tools/build_hk_chunks.py", "scale=256:256", True,
     "the atlas squeezes every family into a square 256 cell"),
    ("C19", "crates/GTCSA/src/city_chunks/archetypes.rs",
     "pub const FACADE_EXTENTS: [FacadeExtent; 12] = [", True,
     "per-family metres_per_repeat_uv table (v0.2.7 W1)"),
    ("C20", "crates/GTCSA/src/city_chunks/archetypes.rs",
     "pub fn extent_qa_failures(", True,
     "extent QA: implied module range and one-repeat-per-family"),
]

#: Surface families the twelve packs were declared to cover, and the physical
#: repeat the release UV projection imposes on each. `None` means "no declared
#: physical extent exists anywhere in the repository".
def parse_facade_repeats() -> dict:
    """`metres_per_repeat_uv` per family, read from the Rust table."""
    try:
        source = open(
            os.path.join(ROOT, "crates/GTCSA/src/city_chunks/archetypes.rs"),
            encoding="utf-8",
        ).read()
        block = source[source.index("pub const FACADE_EXTENTS"):]
        block = block[: block.index("\n];")]
    except (OSError, ValueError):
        return {}
    repeats = {}
    for chunk in block.split("FacadeExtent {")[1:]:
        name = re.search(r"material:\s*FacadeMaterial::(\w+)", chunk)
        metres_u = re.search(r"metres_u:\s*([0-9.]+)", chunk)
        metres_v = re.search(r"metres_v:\s*([0-9.]+)", chunk)
        if name and metres_u and metres_v:
            key = re.sub(r"(?<!^)(?=[A-Z])", "_", name.group(1)).lower()
            repeats[key] = (float(metres_u.group(1)), float(metres_v.group(1)))
    return repeats


REPEATS = parse_facade_repeats()
WALL_REPEAT = (3.6, 3.6)
ROAD_REPEAT = (4.0, 4.0)
PAVING_REPEAT = (4.0, 2.0)
CURB_REPEAT = (4.0, 1.0)
PLATE_REPEAT = (3.6, 3.6)

#: What each family is bound to in the release binary, with the strongest
#: source reference. Read from `city_chunks/mod.rs` and `archetypes.rs`.
ROLES = {
    "curtain_glass_modern": (
        "tower/office facades (`GlassCurtainWallTower`, `SteelGlassFootbridge`)",
        WALL_REPEAT),
    "curtain_glass_warm": (
        "arcade facades (`NeonCyberArcade`)", WALL_REPEAT),
    "office_concrete_grid": (
        "warehouse/office facades (`WaterfrontWarehouse`), police station",
        WALL_REPEAT),
    "brutalist_board_concrete": (
        "financial tower, flyover pylons, podiums", WALL_REPEAT),
    "hk_mosaic_tile_teal": (
        "mid-rise residential, plaza", WALL_REPEAT),
    "hk_mosaic_tile_cream": (
        "tong lau, alley shophouse upper floors", WALL_REPEAT),
    "terrazzo_podium_stone": (
        "bank colonnade, pier promenade", WALL_REPEAT),
    "corrugated_roll_shutter": (
        "shop shutters, alley frontage, AND every bridge deck/soffit/pier",
        WALL_REPEAT),
    "weathered_red_brick": (
        "colonial bank, fire station", WALL_REPEAT),
    "granite_retaining_wall": (
        "retaining walls AND every street curb face (`hk_v024_street_curb`)",
        CURB_REPEAT),
    "wet_hk_asphalt": (
        "every carriageway ribbon (`hk_v024_street_asphalt`, `hk_v025_roads_asphalt`)",
        ROAD_REPEAT),
    "sidewalk_paving_blocks": (
        "footpaths (`_paving` groups), the 122 m expansion plate and every apron",
        PAVING_REPEAT),
}

#: Families bound at more than one scale. The census records the pedestrian
#: role above; this records the second context so a reviewer sees both repeats.
ALT_ROLES = {
    "granite_retaining_wall": "also wall cladding at 3.6 x 3.6 m",
    "corrugated_roll_shutter": "also every bridge deck/soffit/pier at one repeat per face",
    "sidewalk_paving_blocks": "also the 122 m expansion plate at 3.6 x 3.6 m",
    "wet_hk_asphalt": "lane ribbons and the hero street both use station / 4 m",
}

#: Pedestrian-distance board rows ticket A2 asks for.
BOARD = [
    ("asphalt with aggregate and repairs", "wet_hk_asphalt",
     "aggregate only; `hk_surfaces/asphalt_repair` exists but no Rust path opens it"),
    ("jointed granite curb", "granite_retaining_wall",
     "curb faces are bound to Bricks090 (brick masonry), not granite"),
    ("directional pavers with drain edge", "sidewalk_paving_blocks",
     "generic paving; no directional bond, no drain or channel edge"),
    ("rough service concrete", None,
     "no service-grade concrete family; nearest is the near-flat Concrete034"),
    ("glazed tile", "hk_mosaic_tile_cream",
     "small-format ceramic mosaic, not a glazed wall tile"),
    ("board-formed concrete", "brutalist_board_concrete",
     "Concrete034 has no board impressions and only 2.2% albedo contrast"),
    ("shop glass/metal", "curtain_glass_warm",
     "`emission.jpg` is never bound; no aluminium shopfront frame family"),
    ("soffit", "hk_surfaces/stained_soffit",
     "derived pack exists on disk; the bridge soffit is drawn with the shutter map"),
]

#: Maps each board row needs at pedestrian distance, and which are absent.
REQUIRED_MAPS = {
    "asphalt": ["albedo", "normal", "roughness(ARM)", "repair/aggregate mask"],
    "curb": ["albedo", "normal", "roughness(ARM)", "joint/kerb module"],
    "pavers": ["albedo", "normal", "roughness(ARM)", "drain edge / channel"],
    "service concrete": ["albedo", "normal", "roughness(ARM)", "pour-joint mask"],
    "glazed tile": ["albedo", "normal", "roughness(ARM)", "glaze/craze detail"],
    "board-formed": ["albedo", "normal", "roughness(ARM)", "board-seam normal"],
    "shop glass/metal": ["albedo", "normal", "roughness(ARM)", "emission"],
    "soffit": ["albedo", "normal", "roughness(ARM)", "stain mask"],
}


# ---------------------------------------------------------------------------
# Small helpers
# ---------------------------------------------------------------------------

def sha256_file(path: str) -> str:
    with open(path, "rb") as handle:
        return hashlib.sha256(handle.read()).hexdigest()


def rel(path: str) -> str:
    return os.path.relpath(path, ROOT)


def channel_stats(image: Image.Image) -> dict:
    if image.mode != "L":
        image = image.convert("L")
    stat = ImageStat.Stat(image)
    return {"mean": round(stat.mean[0], 2), "std": round(stat.stddev[0], 2),
            "min": image.getextrema()[0], "max": image.getextrema()[1]}


def arm_verification(directory: str) -> dict:
    """Checks that `rough.jpg` really is R=AO, G=roughness, B=metalness."""
    arm_path = os.path.join(directory, "rough.jpg")
    if not os.path.isfile(arm_path):
        return {"packed": False, "reason": "rough.jpg absent"}
    arm = Image.open(arm_path).convert("RGB")
    channels = arm.split()
    out = {"packed": True, "size": list(arm.size), "channels": {}}
    for index, name, source in ((0, "ao", "ao.jpg"), (1, "roughness", "roughness.jpg"),
                                (2, "metalness", "metalness.jpg")):
        file_path = os.path.join(directory, source)
        if not os.path.isfile(file_path):
            extrema = channels[index].getextrema()
            out["channels"][name] = {
                "source": "absent",
                "channel_mean": round(ImageStat.Stat(channels[index]).mean[0], 2),
                "channel_min": extrema[0],
                "channel_max": extrema[1],
            }
            continue
        reference = Image.open(file_path).convert("L").resize(arm.size, Image.LANCZOS)
        diff = ImageStat.Stat(ImageChops.difference(reference, channels[index]))
        extrema = channels[index].getextrema()
        out["channels"][name] = {
            "source": source,
            "mae": round(diff.mean[0], 2),
            "max_abs": max(diff.extrema[0]),
            "source_mean": round(ImageStat.Stat(reference).mean[0], 2),
            "channel_mean": round(ImageStat.Stat(channels[index]).mean[0], 2),
            "channel_min": extrema[0],
            "channel_max": extrema[1],
        }
    return out


def dominant_pitch(gray: Image.Image, axis: str, repeat_m: float) -> dict:
    """Coarse autocorrelation of the row/column mean profile.

    Returns the strongest periodic pitch in texels plus the module size that
    pitch implies under the runtime repeat. A pitch is only reported as
    *confident* when it is longer than 24 texels and correlates above 0.8;
    everything else is marked inconclusive rather than quoted as a measurement.
    """
    width, height = gray.size
    pixels = gray.load()
    if axis == "x":
        profile = [sum(pixels[x, y] for y in range(0, height, 4)) / len(range(0, height, 4))
                   for x in range(width)]
    else:
        profile = [sum(pixels[x, y] for x in range(0, width, 4)) / len(range(0, width, 4))
                   for y in range(height)]
    mean = sum(profile) / len(profile)
    profile = [value - mean for value in profile]
    energy = sum(value * value for value in profile)
    if energy <= 1e-6:
        return {"pitch_px": None, "features_per_repeat": None, "correlation": None,
                "confident": False, "implied_module_m": None}
    limit = len(profile) // 2
    best_lag, best_score = 0, -1.0
    for lag in range(12, limit):
        acc = 0.0
        for i in range(len(profile) - lag):
            acc += profile[i] * profile[i + lag]
        score = acc / (len(profile) - lag) / (energy / len(profile))
        if score > best_score:
            best_score, best_lag = score, lag
    if best_lag == 0:
        return {"pitch_px": None, "features_per_repeat": None, "correlation": None,
                "confident": False, "implied_module_m": None}
    features = len(profile) / best_lag
    confident = best_lag >= 24 and best_score >= 0.8
    return {
        "pitch_px": best_lag,
        "features_per_repeat": round(features, 2),
        "correlation": round(best_score, 3),
        "confident": confident,
        "implied_module_m": round(repeat_m / features, 3) if confident else None,
    }


def find_line(path: str, needle: str) -> int | None:
    try:
        with open(path, "r", encoding="utf-8", errors="replace") as handle:
            for number, line in enumerate(handle, start=1):
                if needle in line:
                    return number
    except OSError:
        return None
    return None


def texels_per_metre(size_px: tuple[int, int], repeat: tuple[float, float]):
    return round(size_px[0] / repeat[0], 1), round(size_px[1] / repeat[1], 1)


# ---------------------------------------------------------------------------
# Census
# ---------------------------------------------------------------------------

def facade_census(manifest: dict) -> list[dict]:
    declared = {entry["id"]: entry for entry in manifest["materials"]}
    rows = []
    for directory in sorted(os.listdir(os.path.join(ROOT, FACADES))):
        path = os.path.join(ROOT, FACADES, directory)
        if not os.path.isdir(path) or directory == "atlas":
            continue
        albedo_path = os.path.join(path, "albedo.jpg")
        if not os.path.isfile(albedo_path):
            continue
        albedo = Image.open(albedo_path)
        rgba = albedo.convert("RGBA")
        alpha_min = rgba.split()[3].getextrema()[0]
        role, repeat = ROLES.get(directory, ("unassigned", WALL_REPEAT))
        repeat = REPEATS.get(directory, repeat)
        entry = declared.get(directory, {})
        normal = Image.open(os.path.join(path, "normal.jpg")) if os.path.isfile(
            os.path.join(path, "normal.jpg")) else None
        arm = arm_verification(path)
        row = {
            "id": directory,
            "namespace": FACADES,
            "runtime_role": role,
            "alt_role": ALT_ROLES.get(directory),
            "albedo": {
                "file": "albedo.jpg",
                "size": list(albedo.size),
                "mode": albedo.mode,
                "sha256": sha256_file(albedo_path)[:16],
                "contrast": channel_stats(albedo.convert("L")),
                "alpha_min": alpha_min,
                "uploaded_format": "Rgba8UnormSrgb",
            },
            "normal": {
                "file": "normal.jpg",
                "size": list(normal.size) if normal else None,
                "declared_convention": "OpenGL +Y (green up), tangent space, linear data",
                "verified": "declared only: handedness cannot be proved without a GPU render",
            },
            "arm": arm,
            "physical_repeat": {
                "declared": entry.get("metres_per_tile") or (
                    list(REPEATS[directory]) if directory in REPEATS else None),
                "declared_source": (
                    "manifest metres_per_tile" if entry.get("metres_per_tile")
                    else "FACADE_EXTENTS metres_per_repeat_uv (crates/GTCSA)"),
                "runtime_imposed": list(repeat),
                "basis": "uv_point(Tiled) = metres / the family's metres_per_repeat_uv",
            },
            "texels_per_metre": list(texels_per_metre(albedo.size, repeat)),
            "provenance": {
                "upstream_id": entry.get("upstream_id"),
                "upstream_url": entry.get("upstream_url"),
                "license": entry.get("license"),
                "description": entry.get("description"),
            },
            "manifest_declared_size": "1024x1024",
            "manifest_size_matches": albedo.size == (1024, 1024),
        }
        row["period_probe"] = {
            axis: dominant_pitch(albedo.convert("L"), axis, repeat[0 if axis == "x" else 1])
            for axis in ("x", "y")
        }
        rows.append(row)
    return rows


def atlas_census(order: list[str]) -> dict:
    atlas = Image.open(os.path.join(ROOT, ATLAS)).convert("RGB")
    width, height = atlas.size
    cell_w, cell_h = width // 4, height // 4
    pack_means = {}
    for material in order:
        path = os.path.join(ROOT, FACADES, material, "albedo.jpg")
        stat = ImageStat.Stat(Image.open(path).convert("RGB").resize((128, 128)))
        pack_means[material] = stat.mean
    cells = []
    for index in range(16):
        row, col = divmod(index, 4)
        crop = atlas.crop((col * cell_w, row * cell_h, (col + 1) * cell_w, (row + 1) * cell_h))
        stat = ImageStat.Stat(crop)
        mean = stat.mean
        nearest, distance = None, None
        for material, reference in pack_means.items():
            delta = sum((a - b) ** 2 for a, b in zip(reference, mean)) ** 0.5
            if distance is None or delta < distance:
                nearest, distance = material, delta
        declared = order[index] if index < len(order) else "(placeholder)"
        cells.append({
            "cell": index,
            "declared": declared,
            "nearest": nearest if index < len(order) else None,
            "distance_rgb": round(distance, 2) if index < len(order) else None,
            "mean_rgb": [round(value, 1) for value in mean],
            "std": round(stat.stddev[0], 2),
            "matches": (index >= len(order)) or nearest == declared,
        })
    # 3% island pad on a 256 px cell: how far the gutter survives minification.
    pad_px = cell_w * 0.03
    gutter_survival = 0
    while pad_px / (2 ** (gutter_survival + 1)) >= 1.0:
        gutter_survival += 1
    return {
        "file": ATLAS,
        "size": [width, height],
        "grid": "4x4",
        "cell_px": [cell_w, cell_h],
        "used_cells": len(order),
        "placeholder_rgb": [52, 58, 64],
        "island_pad_ratio": 0.03,
        "island_pad_px": round(pad_px, 2),
        "gutters_survive_to_mip": gutter_survival,
        "gutters_survive_to_cell_px": cell_w // (2 ** gutter_survival),
        "bound_channels": ["albedo"],
        "solid_channels": ["normal (flat)", "ARM (rough 0.62 / metal 0.18)"],
        "cells": cells,
    }


def surface_census() -> list[dict]:
    path = os.path.join(ROOT, SURFACE_MANIFEST)
    if not os.path.isfile(path):
        return []
    manifest = json.load(open(path, "r", encoding="utf-8"))
    rows = []
    for surface in manifest["surfaces"]:
        directory = os.path.join(ROOT, SURFACES, surface["id"])
        albedo = Image.open(os.path.join(directory, "albedo.jpg"))
        rows.append({
            "id": surface["id"],
            "namespace": SURFACES,
            "upstream_id": surface["upstream_id"],
            "upstream_url": surface["upstream_url"],
            "license": surface["license"],
            "use": surface["use"],
            "albedo_size": list(albedo.size),
            "contrast": channel_stats(albedo.convert("L")),
            "declared_metres_per_tile": surface["metres_per_tile"],
            "normal_convention": surface["normal_convention"],
            "arm_packing": surface["arm_packing"],
            "runtime_reference": "none: no Rust file opens this namespace",
            "hash_verified": all(
                os.path.isfile(os.path.join(directory, name))
                and sha256_file(os.path.join(directory, name)) == info["sha256"]
                for name, info in surface["files"].items()
            ),
        })
    return rows


def loader_probe() -> dict:
    """The exact file names the release loader opens for each namespace."""
    probe = {
        "streaming_high": {
            "candidates": ["albedo.jpg|albedo.png", "normal.jpg|normal.png", "rough.jpg|rough.png"],
            "sizes": {"standard": 1024, "performance": 512, "low": 128},
            "square_resize": True,
        },
        "initial_low": {
            "candidates": ["albedo.jpg|albedo.png", "normal.jpg|normal.png",
                           "rough.jpg|rough.png", "surface_mask.png"],
            "max_size": 128,
            "square_resize": False,
        },
        "far_atlas": {
            "dir": "assets/textures/hk_facades/atlas",
            "candidates": ["albedo.jpg|albedo.png", "normal.jpg|normal.png",
                           "rough.jpg|rough.png", "surface_mask.png"],
            "max_size": None,
        },
    }
    found = {}
    for name, entry in probe.items():
        directory = os.path.join(ROOT, FACADES, "atlas") if name == "far_atlas" else None
        per_map = {}
        for candidate in entry["candidates"]:
            first = candidate.split("|")[0]
            if directory:
                per_map[first] = os.path.isfile(os.path.join(directory, first))
            else:
                per_map[first] = "checked per material"
        found[name] = dict(entry, resolved=per_map)
    return found


def orphan_census() -> dict:
    """Files that exist on disk but no release code path opens."""
    bound_by_name = {"albedo.jpg", "albedo.png", "normal.jpg", "normal.png",
                     "rough.jpg", "rough.png", "surface_mask.png"}
    orphans = {}
    for root_dir in (FACADES, SURFACES):
        for directory in sorted(os.listdir(os.path.join(ROOT, root_dir))):
            path = os.path.join(ROOT, root_dir, directory)
            if not os.path.isdir(path):
                continue
            for name in sorted(os.listdir(path)):
                if name in bound_by_name or name.endswith(".json"):
                    continue
                orphans.setdefault(name, []).append(f"{root_dir}/{directory}/{name}")
    return {name: paths for name, paths in sorted(orphans.items())}


def binding_rows(facade_rows: list[dict], atlas: dict) -> list[dict]:
    """Which of the three PBR channels resolve to a real map per bound material."""
    rows = []
    for entry in facade_rows:
        directory = os.path.join(ROOT, FACADES, entry["id"])
        status = {}
        for channel, file_name in (("albedo", "albedo.jpg"), ("normal", "normal.jpg"),
                                   ("arm", "rough.jpg")):
            present = os.path.isfile(os.path.join(directory, file_name))
            status[channel] = "bound" if present else "SOLID FALLBACK"
        rows.append({"id": entry["id"], "path": "near/streaming", **status})
    rows.append({
        "id": "facade_atlas (far HLOD >130 m)",
        "path": "far/atlas",
        "albedo": "bound (1024 atlas, 256 px per family)",
        "normal": "SOLID FALLBACK (flat 128,128,255)",
        "arm": "SOLID FALLBACK (rough 0.62 / metal 0.18 for every family)",
    })
    return rows


# ---------------------------------------------------------------------------
# Images
# ---------------------------------------------------------------------------

def with_metre_grid(albedo: Image.Image, repeat: tuple[float, float],
                    panel: int) -> Image.Image:
    """Pastes the albedo into a square panel and draws a 1 m grid over it."""
    canvas = Image.new("RGB", (panel, panel), (24, 24, 24))
    scaled = albedo.convert("RGB").resize((panel, panel), Image.LANCZOS)
    canvas.paste(scaled, (0, 0))
    draw = ImageDraw.Draw(canvas)
    step_x = panel / repeat[0]
    step_y = panel / repeat[1]
    x = 0.0
    while x <= panel:
        draw.line([(x, 0), (x, panel)], fill=(0, 220, 255), width=1)
        x += step_x
    y = 0.0
    while y <= panel:
        draw.line([(0, y), (panel, y)], fill=(0, 220, 255), width=1)
        y += step_y
    draw.rectangle([0, 0, panel - 1, panel - 1], outline=(90, 90, 90))
    draw.text((6, 4), f"1 m grid, repeat {repeat[0]:g}x{repeat[1]:g} m (as promoted)",
              fill=(255, 240, 120))
    return canvas


def pack_sheet(row: dict, panel: int) -> Image.Image:
    directory = os.path.join(ROOT, FACADES, row["id"])
    albedo = Image.open(os.path.join(directory, "albedo.jpg"))
    tiles = [with_metre_grid(albedo, tuple(row["physical_repeat"]["runtime_imposed"]), panel)]

    normal = Image.open(os.path.join(directory, "normal.jpg")).convert("RGB").resize(
        (panel, panel), Image.LANCZOS)
    normal_draw = ImageDraw.Draw(normal)
    normal_draw.rectangle([0, 0, panel - 1, panel - 1], outline=(90, 90, 90))
    normal_draw.text((6, 4), "normal (declared +Y)", fill=(255, 240, 120))
    tiles.append(normal)

    arm = Image.open(os.path.join(directory, "rough.jpg")).convert("RGB").resize(
        (panel, panel), Image.LANCZOS)
    arm_draw = ImageDraw.Draw(arm)
    arm_draw.rectangle([0, 0, panel - 1, panel - 1], outline=(90, 90, 90))
    arm_draw.text((6, 4), "packed ARM: R=AO G=rough B=metal", fill=(255, 240, 120))
    tiles.append(arm)

    split = Image.new("RGB", (panel, panel), (24, 24, 24))
    channels = arm.split()
    third = panel // 3
    for index, (channel, tint) in enumerate(zip(channels, [(255, 120, 120),
                                                           (120, 255, 120),
                                                           (120, 160, 255)])):
        gray = channel.resize((third, panel), Image.LANCZOS)
        coloured = Image.new("RGB", (third, panel), (0, 0, 0))
        coloured.paste(Image.merge("RGB", [gray.point(lambda v, t=t: v * t // 255)
                                           for t in tint]))
        split.paste(coloured, (index * third, 0))
    split_draw = ImageDraw.Draw(split)
    split_draw.rectangle([0, 0, panel - 1, panel - 1], outline=(90, 90, 90))
    split_draw.text((6, 4), "ARM split (AO | rough | metal)", fill=(255, 240, 120))
    tiles.append(split)

    sheet = Image.new("RGB", (panel * len(tiles), panel + 34), (16, 16, 16))
    for index, tile in enumerate(tiles):
        sheet.paste(tile, (index * panel, 34))
    draw = ImageDraw.Draw(sheet)
    provenance = row["provenance"]["upstream_id"] or "?"
    draw.text((6, 4),
              f"{row['id']}  {row['albedo']['size'][0]}x{row['albedo']['size'][1]}"
              f"  {provenance}  {row['provenance']['license']}"
              f"  contrast std={row['albedo']['contrast']['std']}",
              fill=(235, 235, 235))
    draw.text((6, 18),
              f"role: {row['runtime_role'][:110]}",
              fill=(180, 180, 180))
    return sheet


def atlas_sheet(atlas: dict, panel: int) -> Image.Image:
    image = Image.open(os.path.join(ROOT, ATLAS)).convert("RGB").resize(
        (panel, panel), Image.LANCZOS)
    draw = ImageDraw.Draw(image)
    cell = panel // 4
    for index in range(16):
        row, col = divmod(index, 4)
        draw.rectangle([col * cell, row * cell, (col + 1) * cell, (row + 1) * cell],
                       outline=(0, 220, 255))
        label = atlas["cells"][index]["declared"]
        draw.text((col * cell + 4, row * cell + 4), f"{index} {label[:12]}",
                  fill=(255, 240, 120))
    header = 78
    sheet = Image.new("RGB", (panel, panel + header), (16, 16, 16))
    sheet.paste(image, (0, header))
    out = ImageDraw.Draw(sheet)
    out.text((6, 4), "far HLOD atlas: albedo only, 4 x 4 cells of 256 px", fill=(235, 235, 235))
    out.text((6, 22),
             f"island pad 3% = {atlas['island_pad_px']} px; gutters survive to mip "
             f"{atlas['gutters_survive_to_mip']} ({atlas['gutters_survive_to_cell_px']} px cell)",
             fill=(190, 190, 190))
    out.text((6, 40), "normal = flat fallback; ARM = solid rough 0.62 / metal 0.18",
             fill=(255, 150, 150))
    out.text((6, 58), "cells 12-15 are the 0x343a40 placeholder", fill=(190, 190, 190))
    return sheet


def board_sheet(board_rows: list[dict], panel: int) -> Image.Image:
    row_height = panel + 30
    sheet = Image.new("RGB", (panel * 2 + 320, row_height * len(board_rows) + 30),
                      (16, 16, 16))
    draw = ImageDraw.Draw(sheet)
    draw.text((6, 6), "A2 pedestrian-distance material board", fill=(235, 235, 235))
    for index, entry in enumerate(board_rows):
        top = 30 + index * row_height
        label_top = top + 26
        source = entry["source"]
        if source and source.startswith("hk_surfaces/"):
            draw.rectangle([6, label_top, panel, top + row_height - 6], fill=(60, 30, 30))
            draw.text((10, label_top + 8), "on disk only:", fill=(255, 160, 160))
            draw.text((10, label_top + 22), source, fill=(255, 160, 160))
            draw.text((10, label_top + 36), "no Rust path binds it", fill=(200, 200, 200))
        elif source:
            path = os.path.join(ROOT, FACADES, source, "albedo.jpg")
            repeat = tuple(REPEATS.get(source) or ROLES.get(source, ("", WALL_REPEAT))[1])
            tile = with_metre_grid(Image.open(path), repeat, panel)
            sheet.paste(tile, (6, label_top))
        else:
            draw.rectangle([6, label_top, panel, top + row_height - 6], fill=(45, 45, 45))
            draw.text((10, label_top + 8), "MISSING: no family", fill=(255, 160, 160))
            draw.text((10, label_top + 22), "ships as a fallback or", fill=(200, 200, 200))
            draw.text((10, label_top + 36), "borrows a neighbouring pack", fill=(200, 200, 200))
        # Row label and verdict are drawn last so a paste can never cover them.
        draw.text((6, top + 6), f"{index + 1}. {entry['row']}", fill=(255, 240, 120))
        status_colour = {"COVERED": (150, 240, 150), "PARTIAL": (255, 220, 130),
                         "SUBSTITUTED": (255, 150, 150), "DISK ONLY": (255, 150, 150),
                         "MISSING": (255, 150, 150)}.get(entry["status"], (220, 220, 220))
        draw.text((panel + 16, top + 8), f"{entry['status']}  <-  {source or 'none'}",
                  fill=status_colour)
        for offset, line in enumerate(entry["notes"]):
            draw.text((panel + 16, top + 26 + offset * 14), line[:78], fill=(200, 200, 200))
    return sheet


# ---------------------------------------------------------------------------
# Report
# ---------------------------------------------------------------------------

def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out-dir", default=DEFAULT_OUT)
    parser.add_argument("--no-render", action="store_true")
    args = parser.parse_args()

    out_dir = os.path.join(ROOT, args.out_dir)
    os.makedirs(out_dir, exist_ok=True)

    manifest = json.load(open(os.path.join(ROOT, FACADE_MANIFEST), "r", encoding="utf-8"))
    order = [entry["id"] for entry in manifest["materials"]]

    facade_rows = facade_census(manifest)
    atlas = atlas_census(order)
    surfaces = surface_census()
    orphans = orphan_census()
    bindings = binding_rows(facade_rows, atlas)

    # --- structural checks -------------------------------------------------
    results = []

    def record(check_id: str, ok: bool, message: str) -> None:
        results.append({"id": check_id, "status": "PASS" if ok else "FAIL",
                        "message": message})

    for check_id, file_path, needle, expect_present, note in CONTRACT:
        line = find_line(os.path.join(ROOT, file_path), needle)
        present = line is not None
        ok = present if expect_present else not present
        where = f"{file_path}:{line}" if line else file_path
        record(check_id, ok, f"{note} ({where})")

    record("A01", len(facade_rows) == 12,
           f"{len(facade_rows)} facade packs on disk, 12 declared in the manifest")
    declared_ids = {entry["id"] for entry in manifest["materials"]}
    on_disk_ids = {row["id"] for row in facade_rows}
    record("A02", declared_ids == on_disk_ids,
           f"manifest/disk id drift: {sorted(declared_ids ^ on_disk_ids)}")

    mismatched = [row["id"] for row in facade_rows if not row["manifest_size_matches"]]
    record("A03", not mismatched,
           f"packs whose albedo is not the declared 1024x1024: {mismatched}")

    undeclared = [row["id"] for row in facade_rows
                  if row["physical_repeat"]["declared"] is None]
    record("A04", not undeclared,
           f"packs with no declared physical repeat: {len(undeclared)}/12 "
           f"(declared in FACADE_EXTENTS since v0.2.7 W1; the manifest still omits it)")

    bad_arm = []
    for row in facade_rows:
        arm = row["arm"]
        if not arm.get("packed"):
            bad_arm.append(row["id"])
            continue
        rough = arm["channels"]["roughness"]
        if rough.get("source") != "absent" and rough["mae"] > 8.0:
            bad_arm.append(f"{row['id']}:G mae {rough['mae']}")
        metal = arm["channels"]["metalness"]
        if metal.get("source") != "absent" and metal["mae"] > 30.0:
            bad_arm.append(f"{row['id']}:B mae {metal['mae']}")
    record("A05", not bad_arm, f"packed ARM disagrees with its sources: {bad_arm}")

    record("A06", all(cell["matches"] for cell in atlas["cells"]),
           "atlas cell order matches FacadeMaterial::ALL")
    record("A07", atlas["gutters_survive_to_mip"] >= 4,
           f"atlas island gutter survives minification only to mip "
           f"{atlas['gutters_survive_to_mip']} (cell "
           f"{atlas['gutters_survive_to_cell_px']} px)")

    masks = [path for root_dir in (FACADES, SURFACES)
             for directory in os.listdir(os.path.join(ROOT, root_dir))
             if os.path.isdir(os.path.join(ROOT, root_dir, directory))
             and os.path.isfile(os.path.join(ROOT, root_dir, directory, "surface_mask.png"))]
    record("A08", bool(masks),
           f"surface_mask.png packs: {len(masks)} (basin/cover/emission mask path is "
           f"dead without one)")

    record("A09", all(row["albedo"]["alpha_min"] >= 45 for row in facade_rows),
           "no albedo alpha below the 0.45 discard threshold")
    record("A10", not any(s["runtime_reference"].startswith("none") for s in surfaces),
           f"{len(surfaces)} derived surface packs are hash-verified; unbound ones ship "
           f"as nothing: {[s['id'] for s in surfaces if s['runtime_reference'].startswith('none')]}")
    record("A11", atlas["solid_channels"] == [],
           "far atlas directory ships albedo only; v0.2.7 W1 composes normal/ARM from "
           "the LowMip companions at bind time, so the on-disk gap stays open here")

    # --- JSON --------------------------------------------------------------
    census = {
        "schema_version": 1,
        "generated_by": "tools/report_v027_materials.py",
        "branch_point": "v0.2.6 643e01c",
        "namespace": "read-only; no asset, binding or UV change",
        "contract": {
            "metres_per_repeat_uv": REPEATS,
            "wall_repeat_m": WALL_REPEAT,
            "road_repeat_m": ROAD_REPEAT,
            "paving_repeat_m": PAVING_REPEAT,
            "curb_repeat_m": CURB_REPEAT,
            "plate_repeat_m": PLATE_REPEAT,
        },
        "facade_packs": facade_rows,
        "derived_surfaces": surfaces,
        "atlas": atlas,
        "loader": loader_probe(),
        "bindings": bindings,
        "orphan_files": orphans,
        "board": [],
        "checks": results,
    }

    board_rows = []
    for label, source, note in BOARD:
        if source and source.startswith("hk_surfaces/"):
            status = "DISK ONLY"
            notes = [note, "derived pack is never registered"]
        elif source is None:
            status = "MISSING"
            notes = [note]
        elif label.startswith("jointed granite"):
            status = "SUBSTITUTED"
            notes = [note, "upstream Bricks090 is brick, not granite"]
        else:
            status = "PARTIAL"
            notes = [note]
        board_rows.append({"row": label, "source": source, "status": status,
                           "notes": notes})
        census["board"].append({"row": label, "source": source, "status": status,
                                "note": note})

    # --- images ------------------------------------------------------------
    if not args.no_render:
        panel = 384
        for row in facade_rows:
            pack_sheet(row, panel).save(os.path.join(out_dir, f"pack_{row['id']}.png"))
        atlas_sheet(atlas, 768).save(os.path.join(out_dir, "atlas_cells.png"))
        board_sheet(board_rows, panel).save(os.path.join(out_dir, "board_sheet.png"))

    with open(os.path.join(out_dir, "census.json"), "w", encoding="utf-8") as handle:
        json.dump(census, handle, indent=2)

    # --- console + verify.txt ---------------------------------------------
    lines = []
    lines.append(f"v0.2.7 W0-A2 material census  ({len(facade_rows)} facade packs, "
                 f"{len(surfaces)} derived surfaces, 1 far atlas)")
    lines.append("")
    lines.append("== shipping sets ==")
    header = (f"{'id':28s} {'size':10s} {'repeat m':10s} {'texel/m':12s} "
              f"{'std':5s} {'ARM G mae':9s} {'role'}")
    lines.append(header)
    for row in facade_rows:
        arm_g = row["arm"]["channels"]["roughness"]
        mae = arm_g.get("mae", "constant")
        repeat = row["physical_repeat"]["runtime_imposed"]
        texels = row["texels_per_metre"]
        lines.append(
            f"{row['id']:28s} {row['albedo']['size'][0]}x{row['albedo']['size'][1]:<5d} "
            f"{repeat[0]:g}x{repeat[1]:<6g} {texels[0]:g}x{texels[1]:<8g} "
            f"{row['albedo']['contrast']['std']:<5} {str(mae):9s} "
            f"{row['runtime_role'].split('(')[0].strip()[:38]}")
    lines.append("")
    lines.append("== derived surfaces (disk only unless a Rust path opens them) ==")
    for row in surfaces:
        lines.append(f"{row['id']:18s} {row['upstream_id']:16s} "
                     f"{row['declared_metres_per_tile']} m/tile  "
                     f"std={row['contrast']['std']:<5} {row['use'][:52]}")
    lines.append("")
    lines.append("== far atlas ==")
    lines.append(f"1024x1024, 4x4 cells of {atlas['cell_px'][0]} px, "
                 f"{atlas['used_cells']} used, {16 - atlas['used_cells']} placeholder")
    lines.append(f"island pad {atlas['island_pad_px']} px; gutters >=1 texel through mip "
                 f"{atlas['gutters_survive_to_mip']}; below that families bleed")
    lines.append(f"bound: {atlas['bound_channels']}; solid: {atlas['solid_channels']}")
    lines.append("")
    lines.append("== orphan assets (on disk, never opened) ==")
    for name, paths in orphans.items():
        lines.append(f"{name:16s} {len(paths):2d} file(s)  e.g. {paths[0]}")
    lines.append("")
    lines.append("== checks ==")
    for item in results:
        lines.append(f"{item['status']:4s} {item['id']}  {item['message']}")
    failures = sum(1 for item in results if item["status"] == "FAIL")
    lines.append("")
    lines.append(f"{len(results)} checks, {len(results) - failures} pass, {failures} fail")

    text = "\n".join(lines)
    print(text)
    with open(os.path.join(out_dir, "verify.txt"), "w", encoding="utf-8") as handle:
        handle.write(text + "\n")
    return 0 if failures == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
