#!/usr/bin/env python3
"""Regenerate `SOURCE_CATALOG.json` from the fetched manifests plus the fixed
source evaluation below.

The evaluation table is deliberately static (it records *judgements*: licence
terms, attribution obligations, suitability), while everything hash-bearing is
read from `textures/textures_manifest.json`, `models/models_manifest.json` and
`models/massing/massing_report.json` so the catalogue can never drift from the
files on disk.

Usage
-----
    python3 map_sources/chongqing/tools/build_catalog.py
"""

from __future__ import annotations

import json
import os

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
BASE = os.path.join(ROOT, "map_sources/chongqing")
OUT = os.path.join(BASE, "SOURCE_CATALOG.json")

SOURCES = [
    {
        "id": "openstreetmap_overpass",
        "role": "massing geometry + street/water reference",
        "status": "adopted",
        "license": "ODbL-1.0",
        "attribution": "© OpenStreetMap contributors",
        "redistribution": (
            "Derived database (cache + massing GLBs) must stay ODbL and carry the "
            "attribution in the shipped credits; do not re-license as CC0."
        ),
        "access": "Public Overpass API, no account; 4 quadrants x 3 layers cached",
        "strengths": [
            "real Jiefangbei footprints with height/building:levels tags on landmark towers",
            "free, scriptable, no tile terms, same source the HK map already uses",
        ],
        "limits": [
            "heights missing on many residential buildings (fallback: typology default)",
            "outer way rings only in this pass (no multipolygon courtyards)",
            "no facade, roof or signage detail",
        ],
    },
    {
        "id": "ambientcg",
        "role": "PBR texture families",
        "status": "adopted",
        "license": "CC0-1.0",
        "attribution": "ambientCG / Lennart Demes (not required, recorded)",
        "redistribution": "Unrestricted (CC0); keep the source URL for audit.",
        "access": "Public API /api/v2/full_json + 1K-JPG zip, no account",
        "strengths": [
            "clean tileable facades, concrete, asphalt, paving, corrugated steel",
            "consistent PBR channel layout (colour/normalGL/roughness/AO/metalness)",
        ],
        "limits": [
            "no geometry",
            "some assets are floor-oriented; facade use must be checked per asset",
            "1K is the useful ceiling for this renderer",
        ],
    },
    {
        "id": "polyhaven_textures",
        "role": "PBR texture families",
        "status": "adopted",
        "license": "CC0-1.0",
        "attribution": "Poly Haven contributors (not required, recorded)",
        "redistribution": "Unrestricted (CC0); keep the source URL for audit.",
        "access": "Public API /files/{id}, 1k JPG maps, no account",
        "strengths": [
            "facade tile and concrete tile families that ambientCG's HK set lacks",
            "arm map provided directly (R=AO, G=roughness, B=metal)",
        ],
        "limits": ["no building massing", "JPG-only 1k export for most maps"],
    },
    {
        "id": "polyhaven_models",
        "role": "street and podium prop kit",
        "status": "adopted",
        "license": "CC0-1.0",
        "attribution": "Poly Haven contributors (not required, recorded)",
        "redistribution": "Unrestricted (CC0).",
        "access": "Public API /files/{id}, glTF 1k export (external .bin + JPG)",
        "strengths": [
            "exterior_aircon_unit, modular_fire_escape, rollershutter_door, "
            "utility boxes, concrete barriers",
            "real-world scale, sane topology, PBR materials",
        ],
        "limits": [
            "no high-rise massing models at all (522 assets are props/structures)",
            "no TANGENT accessor, external textures: needs the GLB packer in fetch_models.py",
            "modular facade kits measure ~270k triangles / 15 MB after conversion, "
            "so they need offline decimation before runtime use",
        ],
    },
    {
        "id": "sketchfab_cc0",
        "role": "potential hero landmark / one-off props",
        "status": "evaluated_not_adopted",
        "license": "CC0-1.0 per model (verify each)",
        "attribution": "author + model URL per Sketchfab terms (CC0 does not require it)",
        "redistribution": (
            "CC0 models may be redistributed, but the download API requires an OAuth "
            "token and the site terms forbid implying endorsement."
        ),
        "access": "public search API; download needs an authenticated token",
        "strengths": ["occasional scanned or hand-modelled landmark objects"],
        "limits": [
            "no anonymous, CI-reproducible download (OAuth token required)",
            "five architecture queries returned three CC0 downloadable results in total; "
            "the only building-ish item is a 370-vertex wall, so the usable pool is empty",
            "license label must be re-checked per model; the search surface mixes CC0, "
            "CC-BY and unlicensed results",
        ],
    },
    {
        "id": "osm_buildings_tiles",
        "role": "prebuilt 3D city tiles",
        "status": "evaluated_not_adopted",
        "license": "ODbL-1.0 data, tile service terms on top",
        "attribution": "© OpenStreetMap contributors + tile provider",
        "redistribution": "Derived data stays ODbL; tile service terms restrict bulk extraction.",
        "access": "tile API / Cesium ion account depending on provider",
        "strengths": ["already meshed city with roofs and some facade colour"],
        "limits": [
            "third-party tile terms and availability have to be re-verified at use time",
            "geometry is not authored for this renderer: no metre UVs, arbitrary material splits",
            "Cesium OSM Buildings needs an ion token and does not permit offline redistribution",
        ],
    },
]


def load(path: str) -> dict | None:
    if not os.path.isfile(path):
        return None
    with open(path, "r", encoding="utf-8") as handle:
        return json.load(handle)


def main() -> int:
    textures = load(os.path.join(BASE, "textures/textures_manifest.json"))
    models = load(os.path.join(BASE, "models/models_manifest.json"))
    massing = load(os.path.join(BASE, "models/massing/massing_report.json"))

    adopted = {
        "texture_families": [
            {
                "id": family["id"],
                "source": family["source"],
                "upstream_url": family["upstream_url"],
                "license": family["license"],
                "author": family["author"],
                "metres_per_tile": family["metres_per_tile"],
                "use": family["use"],
                "bytes": family["total_bytes"],
            }
            for family in (textures or {}).get("families", [])
        ],
        "models": [
            {
                "id": model["id"],
                "upstream_url": model["upstream_url"],
                "license": model["license"],
                "author": model["author"],
                "kind": model["kind"],
                "use": model["use"],
                "triangles": model["census"]["triangles"],
                "bytes": model["bytes"],
            }
            for model in (models or {}).get("models", [])
        ],
        "massing": None if massing is None else {
            "source": massing["source_cache"],
            "license": massing["licence"],
            "chunks_built": massing["chunks_built"],
            "buildings_in_window": massing["buildings_in_window"],
            "triangles_in_window": massing["triangles_in_window"],
            "height_histogram_all": massing["height_histogram_all"],
        },
    }

    catalog = {
        "schema_version": 1,
        "generated_by": "map_sources/chongqing/tools/build_catalog.py",
        "scope": "Second city map — Chongqing CBD (Jiefangbei), GTCSA",
        "sources": SOURCES,
        "adopted": adopted,
        "license_summary": {
            "CC0-1.0": [f["id"] for f in adopted["texture_families"]]
                        + [m["id"] for m in adopted["models"]],
            "ODbL-1.0": ["chongqing_osm_raw.json", "models/massing/*.glb"],
        },
    }
    with open(OUT, "w", encoding="utf-8") as handle:
        json.dump(catalog, handle, indent=2)
    print(f"wrote {OUT}")
    print(f"  {len(adopted['texture_families'])} families, {len(adopted['models'])} models, "
          f"massing={'yes' if adopted['massing'] else 'no'}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
