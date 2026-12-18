#!/usr/bin/env python3
"""Fetch and derive the CC0 PBR families for the Chongqing CBD map.

The runtime material contract is fixed by `engine_render` (see
`../IMPORT_CONSTRAINTS.md`): one directory per family holding

    albedo.jpg    sRGB base colour, longest edge 1024
    normal.jpg    linear tangent-space normal, OpenGL +Y (green up), 1024
    roughness.jpg linear scalar roughness (source/audit map), 1024
    rough.jpg     packed ARM, R = AO, G = roughness, B = metallic, 512
    albedo_low.jpg / normal_low.jpg / rough_low.jpg   128 px audit thumbnails
    surface_mask.png   optional packed mask, only for the signage family

Two upstream sources are used, both CC0 1.0:

* ambientCG  — `https://ambientcg.com/view?id=<id>`, author ambientCG / Lennart Demes.
* Poly Haven — `https://polyhaven.com/a/<id>`, author Poly Haven contributors.

Every file's SHA-256, the upstream URL, the licence and the physical tile extent
are recorded in `textures/textures_manifest.json` next to the derived files so
the set can be rebuilt and audited without trusting a download.

Usage
-----
    python3 map_sources/chongqing/tools/fetch_textures.py
    python3 map_sources/chongqing/tools/fetch_textures.py --only cq_curtain_glass
    python3 map_sources/chongqing/tools/fetch_textures.py --check
    python3 map_sources/chongqing/tools/fetch_textures.py --cache /tmp/cq_tex_cache
"""

from __future__ import annotations

import argparse
import hashlib
import io
import json
import os
import urllib.request
import zipfile

from PIL import Image, ImageDraw

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
OUT_ROOT = os.path.join(ROOT, "map_sources/chongqing/textures")
MANIFEST = os.path.join(OUT_ROOT, "textures_manifest.json")

AMBIENTCG_API = "https://ambientcg.com/api/v2/full_json?id={asset}&include=downloadData"
POLYHAVEN_FILES = "https://api.polyhaven.com/files/{asset}"
LICENCE_CC0 = "CC0-1.0"
LICENCE_URL = "https://creativecommons.org/publicdomain/zero/1.0/"
AUTHOR_AMBIENTCG = "ambientCG / Lennart Demes"
AUTHOR_POLYHAVEN = "Poly Haven contributors"
FETCHED = "2026-12-18"

#: Derived edge lengths. The engine streams 1024 (512 on Performance) and keeps
#: 128 resident, so 1K sources are an exact match and never upscale.
FULL_EDGE = 1024
ARM_EDGE = 512
LOW_EDGE = 128

#: One entry per runtime material family. `metres_per_tile` is baked into the
#: massing UVs, so it is a gameplay/level-design number, not a texture property.
FAMILIES = [
    {
        "id": "cq_curtain_glass",
        "source": "ambientcg",
        "upstream_id": "Facade005",
        "family": "modern reflective blue-green glass curtain wall",
        "use": "CBD towers >= 120 m, full curtain-wall massing",
        "metres_per_tile": 4.0,
        "fallback_rgb": [0.30, 0.38, 0.40],
        "fallback_rough": 0.18,
        "fallback_metal": 0.55,
    },
    {
        "id": "cq_office_grid",
        "source": "ambientcg",
        "upstream_id": "Facade006",
        "family": "office window grid with mullions",
        "use": "60-120 m office/commercial slabs",
        "metres_per_tile": 4.0,
        "fallback_rgb": [0.34, 0.36, 0.37],
        "fallback_rough": 0.28,
        "fallback_metal": 0.35,
    },
    {
        "id": "cq_glass_warm_night",
        "source": "ambientcg",
        "upstream_id": "Facade011",
        "family": "warm-lit office windows (night albedo)",
        "use": "hotel/apartment towers, night hero facades",
        "metres_per_tile": 4.0,
        "fallback_rgb": [0.30, 0.29, 0.26],
        "fallback_rough": 0.22,
        "fallback_metal": 0.30,
    },
    {
        "id": "cq_old_tiles",
        "source": "ambientcg",
        "upstream_id": "Tiles093",
        "family": "old dark mosaic/cladding tiles",
        "use": "1990s residential towers and podium skins",
        "metres_per_tile": 2.0,
        "fallback_rgb": [0.30, 0.30, 0.29],
        "fallback_rough": 0.55,
        "fallback_metal": 0.05,
    },
    {
        "id": "cq_board_concrete",
        "source": "ambientcg",
        "upstream_id": "Concrete034",
        "family": "board-formed light concrete",
        "use": "brutalist slabs, shear cores, retaining walls",
        "metres_per_tile": 3.0,
        "fallback_rgb": [0.55, 0.54, 0.51],
        "fallback_rough": 0.72,
        "fallback_metal": 0.0,
    },
    {
        "id": "cq_stained_concrete",
        "source": "ambientcg",
        "upstream_id": "Concrete036",
        "family": "dark stained concrete",
        "use": "roof decks, soffits, service cores",
        "metres_per_tile": 2.5,
        "fallback_rgb": [0.24, 0.24, 0.24],
        "fallback_rough": 0.80,
        "fallback_metal": 0.0,
    },
    {
        "id": "cq_wet_asphalt",
        "source": "ambientcg",
        "upstream_id": "Asphalt012",
        "family": "cracked asphalt",
        "use": "roadway and ramp surfaces",
        "metres_per_tile": 4.0,
        "fallback_rgb": [0.14, 0.14, 0.15],
        "fallback_rough": 0.62,
        "fallback_metal": 0.0,
    },
    {
        "id": "cq_paving_hex",
        "source": "ambientcg",
        "upstream_id": "PavingStones130",
        "family": "hexagonal paving stones",
        "use": "sidewalks, plazas, raised pedestrian decks",
        "metres_per_tile": 2.0,
        "fallback_rgb": [0.42, 0.41, 0.39],
        "fallback_rough": 0.66,
        "fallback_metal": 0.0,
    },
    {
        "id": "cq_shutter_steel",
        "source": "ambientcg",
        "upstream_id": "CorrugatedSteel005",
        "family": "corrugated painted steel",
        "use": "podium roll shutters, market stalls, hoardings",
        "metres_per_tile": 1.5,
        "fallback_rgb": [0.30, 0.32, 0.33],
        "fallback_rough": 0.48,
        "fallback_metal": 0.55,
    },
    {
        "id": "cq_enamel_sign",
        "source": "ambientcg",
        "upstream_id": "PaintedMetal004",
        "family": "painted enamel sheet metal",
        "use": "sign housings, brackets, meter cabinets",
        "metres_per_tile": 1.0,
        "fallback_rgb": [0.45, 0.16, 0.12],
        "fallback_rough": 0.42,
        "fallback_metal": 0.12,
        "sign_mask": True,
    },
    {
        "id": "ph_rect_facade_tiles",
        "source": "polyhaven",
        "upstream_id": "rectangular_facade_tiles",
        "family": "rectangular facade tiles, weathered",
        "use": "residential infill towers, secondary facades",
        "metres_per_tile": 3.0,
        "fallback_rgb": [0.40, 0.38, 0.34],
        "fallback_rough": 0.58,
        "fallback_metal": 0.03,
    },
    {
        "id": "ph_concrete_tile_facade",
        "source": "polyhaven",
        "upstream_id": "concrete_tile_facade",
        "family": "concrete tile facade",
        "use": "podium and mid-rise cladding",
        "metres_per_tile": 3.0,
        "fallback_rgb": [0.45, 0.44, 0.41],
        "fallback_rough": 0.62,
        "fallback_metal": 0.02,
    },
]


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: str) -> str:
    with open(path, "rb") as handle:
        return sha256_bytes(handle.read())


def http_get(url: str, attempts: int = 4) -> bytes:
    """Download `url` with bounded retries; the CDNs occasionally drop a large zip."""
    import time

    last_error: Exception | None = None
    for attempt in range(attempts):
        try:
            request = urllib.request.Request(
                url,
                headers={"User-Agent": "GTCSA-art-toolchain/1.0 (Chongqing CBD source pass)",
                         "Connection": "close"},
            )
            with urllib.request.urlopen(request, timeout=240) as response:
                return response.read()
        except Exception as exc:  # noqa: BLE001 - retry any transport error
            last_error = exc
            time.sleep(1.5 * (attempt + 1))
    raise SystemExit(f"download failed after {attempts} attempts: {url}: {last_error}")


def fit(img: Image.Image, edge: int) -> Image.Image:
    """Scale so the longest edge is `edge`, preserving aspect (no upscaling)."""
    longest = max(img.width, img.height)
    if longest <= edge:
        return img
    scale = edge / float(longest)
    return img.resize(
        (max(1, round(img.width * scale)), max(1, round(img.height * scale))),
        Image.LANCZOS,
    )


def sign_mask(size: int = ARM_EDGE) -> Image.Image:
    """Packed surface mask for the signage family (GTCSA-authored, CC0-equivalent).

    R = gutter/basin (0), G = cover (0), B = letter emission, A = presence (255).
    The glyph blocks are deterministic strokes, not a font, so no third-party
    typeface licence applies. Real storefront lettering is authored later.
    """
    mask = Image.new("RGBA", (size, size), (0, 0, 0, 255))
    draw = ImageDraw.Draw(mask)
    cells = 4
    cell = size // cells
    for cy in range(cells):
        for cx in range(cells):
            ox, oy = cx * cell, cy * cell
            inset = cell // 8
            # sign plate outline stays dark; the strokes inside emit
            plate = [ox + inset, oy + inset, ox + cell - inset, oy + cell - inset]
            draw.rectangle(plate, outline=(0, 0, 40, 255), width=max(1, cell // 24))
            glyph = [
                (plate[0] + cell * 0.16, plate[1] + cell * 0.20),
                (plate[2] - cell * 0.16, plate[1] + cell * 0.20),
                (plate[2] - cell * 0.16, plate[1] + cell * 0.46),
                (plate[0] + cell * 0.16, plate[1] + cell * 0.46),
                (plate[0] + cell * 0.44, plate[1] + cell * 0.46),
                (plate[0] + cell * 0.44, plate[3] - cell * 0.18),
                (plate[0] + cell * 0.62, plate[3] - cell * 0.18),
                (plate[0] + cell * 0.62, plate[1] + cell * 0.52),
                (plate[2] - cell * 0.16, plate[1] + cell * 0.52),
                (plate[2] - cell * 0.16, plate[1] + cell * 0.74),
                (plate[2] - cell * 0.34, plate[1] + cell * 0.74),
                (plate[0] + cell * 0.16, plate[1] + cell * 0.74),
            ]
            for step in range(len(glyph) - 1):
                x0, y0 = glyph[step]
                x1, y1 = glyph[step + 1]
                draw.line((x0, y0, x1, y1), fill=(0, 0, 255, 255), width=max(2, cell // 16))
    return mask


def derive_common(out_dir: str, albedo: Image.Image, normal: Image.Image,
                  rough: Image.Image, ao: Image.Image | None,
                  metal: Image.Image | None) -> dict:
    os.makedirs(out_dir, exist_ok=True)
    albedo = fit(albedo.convert("RGB"), FULL_EDGE)
    normal = fit(normal.convert("RGB"), FULL_EDGE)
    rough = fit(rough.convert("L"), FULL_EDGE)
    ao_l = fit(ao.convert("L"), ARM_EDGE) if ao else Image.new("L", (ARM_EDGE, ARM_EDGE), 255)
    metal_l = fit(metal.convert("L"), ARM_EDGE) if metal else Image.new("L", (ARM_EDGE, ARM_EDGE), 0)
    rough_arm = fit(rough, ARM_EDGE)
    if ao_l.size != rough_arm.size:
        ao_l = ao_l.resize(rough_arm.size, Image.LANCZOS)
    if metal_l.size != rough_arm.size:
        metal_l = metal_l.resize(rough_arm.size, Image.LANCZOS)

    albedo.save(os.path.join(out_dir, "albedo.jpg"), quality=90, optimize=True)
    normal.save(os.path.join(out_dir, "normal.jpg"), quality=92, optimize=True)
    rough.save(os.path.join(out_dir, "roughness.jpg"), quality=88, optimize=True)
    Image.merge("RGB", (ao_l, rough_arm, metal_l)).save(
        os.path.join(out_dir, "rough.jpg"), quality=90, optimize=True
    )
    albedo.resize((LOW_EDGE, LOW_EDGE), Image.LANCZOS).save(
        os.path.join(out_dir, "albedo_low.jpg"), quality=88, optimize=True
    )
    normal.resize((LOW_EDGE, LOW_EDGE), Image.LANCZOS).save(
        os.path.join(out_dir, "normal_low.jpg"), quality=88, optimize=True
    )
    rough.resize((LOW_EDGE, LOW_EDGE), Image.LANCZOS).save(
        os.path.join(out_dir, "rough_low.jpg"), quality=88, optimize=True
    )
    return {}


def fetch_ambientcg(entry: dict, cache_dir: str | None) -> dict:
    payload = json.loads(http_get(AMBIENTCG_API.format(asset=entry["upstream_id"])).decode("utf-8"))
    assets = payload.get("foundAssets", [])
    if not assets:
        raise SystemExit(f"ambientCG has no asset {entry['upstream_id']}")
    asset = assets[0]
    categories = asset["downloadFolders"]["default"]["downloadFiletypeCategories"]["zip"]["downloads"]
    picked = None
    for candidate in categories:
        if candidate.get("attribute") == "1K-JPG":
            picked = candidate
            break
    if picked is None:
        raise SystemExit(f"{entry['upstream_id']}: no 1K-JPG zip offered")

    zip_bytes = http_get(picked["downloadLink"])
    if cache_dir:
        os.makedirs(cache_dir, exist_ok=True)
        with open(os.path.join(cache_dir, picked["fileName"]), "wb") as handle:
            handle.write(zip_bytes)

    archive = zipfile.ZipFile(io.BytesIO(zip_bytes))

    def member(suffix: str):
        for name in archive.namelist():
            if os.path.basename(name).lower().endswith(suffix):
                with archive.open(name) as handle:
                    return Image.open(io.BytesIO(handle.read()))
        return None

    colour, normal = member("_color.jpg"), member("_normalgl.jpg")
    roughness = member("_roughness.jpg")
    if colour is None or normal is None or roughness is None:
        raise SystemExit(f"{entry['upstream_id']}: zip is missing colour/normal/roughness")
    derive_common(
        os.path.join(OUT_ROOT, entry["id"]),
        colour,
        normal,
        roughness,
        member("_ambientocclusion.jpg"),
        member("_metalness.jpg"),
    )
    return {
        "upstream_url": f"https://ambientcg.com/view?id={entry['upstream_id']}",
        "author": AUTHOR_AMBIENTCG,
        "upstream_zip": picked["fileName"],
        "upstream_zip_bytes": len(zip_bytes),
        "upstream_zip_sha256": sha256_bytes(zip_bytes),
        "source_maps": ["_color.jpg", "_normalgl.jpg", "_roughness.jpg",
                        "_ambientocclusion.jpg", "_metalness.jpg"],
    }


def fetch_polyhaven(entry: dict, cache_dir: str | None) -> dict:
    files = json.loads(http_get(POLYHAVEN_FILES.format(asset=entry["upstream_id"])).decode("utf-8"))
    wanted = {"Diffuse": "diffuse", "nor_gl": "normal_gl", "Rough": "roughness", "AO": "ao"}
    images: dict[str, Image.Image] = {}
    hashes = {}
    for key, label in wanted.items():
        node = files.get(key)
        if not node:
            continue
        variant = node.get("1k", {}).get("jpg") or node.get("1k", {}).get("png")
        if not variant:
            continue
        data = http_get(variant["url"])
        if cache_dir:
            os.makedirs(cache_dir, exist_ok=True)
            with open(os.path.join(cache_dir, os.path.basename(variant["url"])), "wb") as handle:
                handle.write(data)
        images[label] = Image.open(io.BytesIO(data))
        hashes[label] = {"url": variant["url"], "sha256": sha256_bytes(data), "bytes": len(data)}
    for required in ("diffuse", "normal_gl", "roughness"):
        if required not in images:
            raise SystemExit(f"{entry['upstream_id']}: Poly Haven is missing the {required} map")
    derive_common(
        os.path.join(OUT_ROOT, entry["id"]),
        images["diffuse"],
        images["normal_gl"],
        images["roughness"],
        images.get("ao"),
        None,
    )
    return {
        "upstream_url": f"https://polyhaven.com/a/{entry['upstream_id']}",
        "author": AUTHOR_POLYHAVEN,
        "source_maps": hashes,
    }


def file_census(directory: str) -> dict:
    files = {}
    for name in sorted(os.listdir(directory)):
        path = os.path.join(directory, name)
        if os.path.isfile(path):
            files[name] = {"bytes": os.path.getsize(path), "sha256": sha256_file(path)}
    return files


def build(only: set[str] | None, cache_dir: str | None) -> int:
    os.makedirs(OUT_ROOT, exist_ok=True)
    produced = []
    for entry in FAMILIES:
        if only and entry["id"] not in only:
            continue
        print(f"fetching {entry['id']} <- {entry['source']}:{entry['upstream_id']}")
        if entry["source"] == "ambientcg":
            upstream = fetch_ambientcg(entry, cache_dir)
        else:
            upstream = fetch_polyhaven(entry, cache_dir)
        out_dir = os.path.join(OUT_ROOT, entry["id"])
        if entry.get("sign_mask"):
            sign_mask().save(os.path.join(out_dir, "surface_mask.png"), optimize=True)
        files = file_census(out_dir)
        produced.append({
            "id": entry["id"],
            "source": entry["source"],
            "upstream_id": entry["upstream_id"],
            "family": entry["family"],
            "use": entry["use"],
            "license": LICENCE_CC0,
            "license_url": LICENCE_URL,
            "fetched": FETCHED,
            "metres_per_tile": entry["metres_per_tile"],
            "normal_convention": "OpenGL +Y (green up), tangent space, linear data",
            "arm_packing": "R=ambient occlusion, G=roughness, B=metallic (all linear)",
            "engine_dir": f"map_sources/chongqing/textures/{entry['id']}",
            "fallback": {
                "rgb": entry["fallback_rgb"],
                "roughness": entry["fallback_rough"],
                "metallic": entry["fallback_metal"],
            },
            "surface_mask": "surface_mask.png" if entry.get("sign_mask") else None,
            "files": files,
            "total_bytes": sum(info["bytes"] for info in files.values()),
            **upstream,
        })

    if os.path.isfile(MANIFEST):
        with open(MANIFEST, "r", encoding="utf-8") as handle:
            previous = {family["id"]: family for family in json.load(handle)["families"]}
    else:
        previous = {}
    for family in produced:
        previous[family["id"]] = family

    manifest = {
        "schema_version": 1,
        "namespace": "map_sources/chongqing/textures",
        "generated_by": "map_sources/chongqing/tools/fetch_textures.py",
        "note": (
            "Second city map (Chongqing CBD) source pass. Textures are 1K JPG so "
            "the engine's 1024 px streamed mip and 128 px resident mip decode "
            "without upscaling. Only CC0 upstream assets are listed."
        ),
        "families": [previous[key] for key in sorted(previous)],
    }
    with open(MANIFEST, "w", encoding="utf-8") as handle:
        json.dump(manifest, handle, indent=2)

    for family in produced:
        print(f"  {family['id']}: {family['total_bytes'] / 1024:.0f} KiB")
    return 0


def check() -> int:
    if not os.path.isfile(MANIFEST):
        print(f"missing manifest {MANIFEST}")
        return 1
    with open(MANIFEST, "r", encoding="utf-8") as handle:
        manifest = json.load(handle)
    problems = 0
    for family in manifest["families"]:
        for name, info in family["files"].items():
            path = os.path.join(OUT_ROOT, family["id"], name)
            if not os.path.isfile(path):
                print(f"MISSING {path}")
                problems += 1
            elif sha256_file(path) != info["sha256"]:
                print(f"HASH MISMATCH {path}")
                problems += 1
    print(f"checked {len(manifest['families'])} families, {problems} problems")
    return 1 if problems else 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="verify recorded hashes only")
    parser.add_argument("--only", action="append", default=None,
                        help="fetch only this family id (repeatable)")
    parser.add_argument("--cache", default=None, help="keep upstream downloads here")
    args = parser.parse_args()
    if args.check:
        return check()
    return build(set(args.only) if args.only else None, args.cache)


if __name__ == "__main__":
    raise SystemExit(main())
