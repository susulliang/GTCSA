#!/usr/bin/env python3
"""Compile the walled old-city frame into the runtime extension document.

Input  (authored plan + ODbL / Copernicus layers, all committed):
    map_sources/chongqing/plan/compiled/building_lots.json  the 183-cell compile
    map_sources/chongqing/plan/wall.json                    circuit + 17 gates
    map_sources/chongqing/plan/water.json                   Yangtze / Jialing rings
    map_sources/chongqing/plan/geo/roads.json               604 network ways
    map_sources/chongqing/plan/geo/dem.json                 Copernicus GLO-30 grid
    map_sources/chongqing/plan/districts.json               9 districts

Output (new file only; no shipped asset is read back or rewritten):
    assets/maps/chongqing_cbd/walled_frame.json             `cq_walled_frame` v1

The document carries exactly the cells the shipped 6 x 7 slice does **not**
own (141 of the 183).  The 42 shipped cells keep their committed document and
their compiled geometry byte-for-byte, which is what `frame_census.json` pins;
the expansion is therefore additive at the document level, not a merge.

Frame: the shipped slice frame, no re-projection.

    x_m = (lon - 106.575) * 96898.57  + 512
    z_m = (29.571 - lat) * 110845.24 - 512

Vertical datum: river surface = 0 m.  Every `y` published here is the ODbL /
Copernicus elevation minus the 168 m confluence level, so the extension shares
the slice's datum and its ground blends into the slice at the old window edge.

Wall construction parameters are *not* in the plan (the plan records the
circuit, not a section): the section this tool writes is the one the research
note describes for the Ming-Qing Chongqing wall, and the runtime reads it from
the document instead of hard-coding it:

    height 9.5 m, base thickness 8.0 m, top thickness 6.0 m (batter 1.0 m per
    face), coping course 0.7 m tall with a 0.25 m overhang, foundation skirt
    2.5 m below grade.

Gate clear widths follow the evidence grade: 12 m `surveyed`, 10 m `derived`,
8 m `inferred`; the gatehouse tower and lintel sizes scale with the same grade.
`openness` decides whether the opening carries a door (closed) or is a passage
(open); the door is a destructible batch at runtime.

Run:
    python3 tools/build_cq_walled_frame.py            # write the document
    python3 tools/build_cq_walled_frame.py --check    # drift gate (no writes)
"""

from __future__ import annotations

import argparse
import json
import math
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PLAN = ROOT / "map_sources" / "chongqing" / "plan"
OUT = ROOT / "assets" / "maps" / "chongqing_cbd" / "walled_frame.json"

DOC = "cq_walled_frame"
SCHEMA_VERSION = 1

#: Shipped slice frame (schema.json#frame, geography_cq.rs constants).
ORIGIN_LON = 106.575
ORIGIN_LAT = 29.571
M_PER_DEG_LON = 96898.57
M_PER_DEG_LAT = 110845.24
OFFSET_X_M = 512.0
OFFSET_Z_M = -512.0
RIVER_DATUM_M = 168.0
CHUNK_SIZE_M = 128.0

#: The 42 shipped cells (`cq028:chunk:<cx>,<cz>`, cx 0..5, cz 0..6).
SHIPPED_CX = (0, 5)
SHIPPED_CZ = (0, 6)

#: Section of the reconstructed wall (see the module docstring).
WALL = {
    "height_m": 9.5,
    "base_thickness_m": 8.0,
    "top_thickness_m": 6.0,
    "coping_height_m": 0.7,
    "coping_overhang_m": 0.25,
    "foundation_depth_m": 2.5,
    "material": "stone",
}
#: Per-evidence-grade gate section: clear width, tower footprint, tower height,
#: lintel underside.
GATE_SECTION = {
    "surveyed": {
        "clear_width_m": 12.0,
        "tower_size_m": 9.0,
        "tower_height_m": 15.0,
        "lintel_height_m": 7.5,
    },
    "derived": {
        "clear_width_m": 10.0,
        "tower_size_m": 7.5,
        "tower_height_m": 13.0,
        "lintel_height_m": 6.2,
    },
    "inferred": {
        "clear_width_m": 8.0,
        "tower_size_m": 6.0,
        "tower_height_m": 11.5,
        "lintel_height_m": 5.2,
    },
}
#: Terrain grid of the extension, metres (32 m keeps the document small and is
#: still finer than the 128 m chunk it grounds).
DEM_CELL_M = 16.0
#: Ground blend band that stitches the extension into the shipped window.
BLEND_BAND_M = 48.0


def project(lon: float, lat: float) -> tuple[float, float]:
    x = (lon - ORIGIN_LON) * M_PER_DEG_LON + OFFSET_X_M
    z = (ORIGIN_LAT - lat) * M_PER_DEG_LAT + OFFSET_Z_M
    return (round(x, 1), round(z, 1))


def load(name: str) -> dict:
    path = PLAN / name
    return json.loads(path.read_text(encoding="utf-8"))


def shipped(cx: int, cz: int) -> bool:
    return SHIPPED_CX[0] <= cx <= SHIPPED_CX[1] and SHIPPED_CZ[0] <= cz <= SHIPPED_CZ[1]


def build_dem(feature: dict, x0: float, z0: float, cols: int, rows: int) -> dict:
    """Resamples the Copernicus feature onto the extension grid (river datum)."""
    cell = float(feature["cell_size_m"])
    origin_x, origin_z = project(feature["origin"][0], feature["origin"][1])
    src_cols = int(feature["cols"])
    src_rows = int(feature["rows"])
    heights = feature["heights_m"]

    def sample(x: float, z: float) -> float:
        fx = (x - origin_x) / cell
        fz = (z - origin_z) / cell
        fx = min(max(fx, 0.0), src_cols - 1.001)
        fz = min(max(fz, 0.0), src_rows - 1.001)
        ix, iz = int(fx), int(fz)
        tx, tz = fx - ix, fz - iz
        i0 = iz * src_cols + ix
        i1 = i0 + 1
        i2 = i0 + src_cols
        i3 = i2 + 1
        h00, h10, h01, h11 = heights[i0], heights[i1], heights[i2], heights[i3]
        top = h00 + (h10 - h00) * tx
        bottom = h01 + (h11 - h01) * tx
        return top + (bottom - top) * tz

    grid: list[float] = []
    for row in range(rows):
        z = z0 + row * DEM_CELL_M
        for col in range(cols):
            x = x0 + col * DEM_CELL_M
            grid.append(round(sample(x, z) - RIVER_DATUM_M, 1))
    return {
        "origin": [x0, z0],
        "cell_m": DEM_CELL_M,
        "cols": cols,
        "rows": rows,
        "datum": "metres above the river surface (Copernicus GLO-30 minus 168 m)",
        "heights_m": grid,
    }


def build() -> dict:
    compiled = load("compiled/building_lots.json")
    wall = load("wall.json")
    water = load("water.json")
    roads = load("geo/roads.json")
    dem = load("geo/dem.json")["features"][0]
    districts = load("districts.json")

    bounds = compiled["city_bounds"]["min"] + compiled["city_bounds"]["max"]
    x_min, z_min = float(bounds[0]), float(bounds[1])
    x_max, z_max = float(bounds[2]), float(bounds[3])
    margin = 64.0
    x0 = math.floor((x_min - margin) / DEM_CELL_M) * DEM_CELL_M
    z0 = math.floor((z_min - margin) / DEM_CELL_M) * DEM_CELL_M
    cols = int(math.ceil((x_max + margin - x0) / DEM_CELL_M)) + 1
    rows = int(math.ceil((z_max + margin - z0) / DEM_CELL_M)) + 1

    chunk_rows = []
    lots_total = 0
    facilities_total = 0
    for chunk in compiled["chunks"]:
        cx, cz = int(chunk["cx"]), int(chunk["cz"])
        if shipped(cx, cz):
            continue
        lots = []
        for row in chunk["lots"]:
            ctx = row.get("plan_context") or {}
            support = ctx.get("support_level_m")
            lots.append(
                {
                    "stable_id": row["stable_id"],
                    "archetype": row["archetype"],
                    "center": [round(float(row["center"][0]), 1), round(float(row["center"][1]), 1)],
                    "size": [round(float(row["size"][0]), 1), round(float(row["size"][1]), 1)],
                    "yaw_rad": round(float(row["yaw_rad"]), 4),
                    "floors": int(row["floors"]),
                    "height_m": round(float(row["height_m"]), 1),
                    "support_level_m": None
                    if support is None
                    else round(float(support) - RIVER_DATUM_M, 1),
                    "land_use": row.get("land_use", ""),
                }
            )
        facilities = [
            {
                "kind": row["kind"],
                "center": [round(float(row["center"][0]), 1), round(float(row["center"][1]), 1)],
                "size": [round(float(row["size"][0]), 1), round(float(row["size"][1]), 1)],
                "yaw_rad": round(float(row["yaw_rad"]), 4),
            }
            for row in chunk.get("facilities", [])
        ]
        lots_total += len(lots)
        facilities_total += len(facilities)
        chunk_rows.append(
            {
                "cx": cx,
                "cz": cz,
                "district": chunk["district"],
                "lots": lots,
                "facilities": facilities,
            }
        )

    gates = []
    for gate in wall["gates"]:
        section = dict(GATE_SECTION[gate["confidence"]])
        section.update(
            {
                "id": gate["id"],
                "name_zh": gate["name_zh"],
                "name_en": gate["name_en"],
                "name_pinyin": gate["name_pinyin"],
                "openness": gate["openness"],
                "confidence": gate["confidence"],
                "pos": [round(float(gate["local"][0]), 1), round(float(gate["local"][1]), 1)],
                "station_m": round(float(gate["ring_station_m"]), 1),
                "bank_offset_m": round(float(gate["bank_offset_m"]), 1),
                "note": gate["note"],
            }
        )
        gates.append(section)

    # `wall.json#wall.ring` is one closed LineString of WGS84 points; the plan's
    # `length_m`/`area_km2` are already in frame metres, the ring is not.
    ring = [list(project(lon, lat)) for lon, lat in wall["wall"]["ring"]]

    streets = []
    for feature in roads["features"]:
        xsf = [project(lon, lat) for lon, lat in feature["points"]]
        xs = [p[0] for p in xsf]
        zs = [p[1] for p in xsf]
        if max(xs) < x_min - margin or min(xs) > x_max + margin:
            continue
        if max(zs) < z_min - margin or min(zs) > z_max + margin:
            continue
        streets.append(
            {
                "id": feature["id"],
                "class": feature["class"],
                "name": feature.get("name") or "",
                "width_m": round(float(feature["width_m"]), 1),
                "bridge": bool(feature.get("bridge")),
                "tunnel": bool(feature.get("tunnel")),
                "points": [list(p) for p in xsf],
            }
        )

    water_bodies = []
    for body in water["bodies"]:
        water_bodies.append(
            {
                "id": body["id"],
                "name_zh": body["name_zh"],
                "name_en": body["name_en"],
                "kind": body["kind"],
                "level_m": round(float(body["level_m"]) - RIVER_DATUM_M, 2),
                "ring": [list(project(lon, lat)) for lon, lat in body["ring"]],
            }
        )

    district_rows = [
        {
            "id": row["id"],
            "label": row["label"],
            "label_zh": row["label_zh"],
            "chunks": [list(map(int, cell)) for cell in row["chunks"] if not shipped(int(cell[0]), int(cell[1]))],
        }
        for row in districts["districts"]
    ]

    document = {
        "doc": DOC,
        "schema_version": SCHEMA_VERSION,
        "city": "chongqing_cbd",
        "generated_by": "tools/build_cq_walled_frame.py",
        "source_plan": "map_sources/chongqing/plan/compiled/building_lots.json",
        "provenance": {
            "source": "OpenStreetMap (wall, gates, streets, water, building footprints) + Copernicus DEM GLO-30",
            "license": "ODbL-1.0 / Copernicus DEM Instrument",
            "attribution": "(c) OpenStreetMap contributors; (c) DLR e.V. / Airbus, provided under Copernicus",
            "extracted_utc": "2026-12-20",
        },
        "frame": {
            "crs": "EPSG:4326",
            "origin": [ORIGIN_LON, ORIGIN_LAT],
            "units": "metres",
            "x_formula": "x_m = (lon - 106.575) * 96898.57 + 512",
            "z_formula": "z_m = (29.571 - lat) * 110845.24 - 512",
            "chunk_size_m": CHUNK_SIZE_M,
            "datum_m": RIVER_DATUM_M,
            "shipped_window": {
                "cx": [SHIPPED_CX[0], SHIPPED_CX[1]],
                "cz": [SHIPPED_CZ[0], SHIPPED_CZ[1]],
                "cells": 42,
            },
            "expansion_cells": len(chunk_rows),
            "bounds_m": {"min": [x_min, z_min], "max": [x_max, z_max]},
            "blend_band_m": BLEND_BAND_M,
        },
        "dem": build_dem(dem, x0, z0, cols, rows),
        "wall": {
            "name_zh": wall["wall"]["name_zh"],
            "period": wall["wall"]["period"],
            "confidence": wall["wall"]["confidence"],
            "length_m": wall["wall"]["length_m"],
            "area_km2": wall["wall"]["area_km2"],
            "section": WALL,
            "ring": ring,
        },
        "gates": gates,
        "water": water_bodies,
        "streets": streets,
        "districts": district_rows,
        "chunks": chunk_rows,
        "counts": {
            "chunks": len(chunk_rows),
            "lots": lots_total,
            "facilities": facilities_total,
            "gates": len(gates),
            "gates_open": sum(1 for g in gates if g["openness"] == "open"),
            "gates_closed": sum(1 for g in gates if g["openness"] == "closed"),
            "wall_ring_stations": len(ring),
            "streets": len(streets),
            "water_bodies": len(water_bodies),
        },
    }
    return document


def serialise(document: dict) -> str:
    return json.dumps(document, ensure_ascii=False, sort_keys=False, separators=(",", ":")) + "\n"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--check", action="store_true", help="verify the committed document matches a fresh build")
    parser.add_argument("--out", type=Path, default=OUT, help="output path (default: the committed asset)")
    args = parser.parse_args(argv)

    document = build()
    text = serialise(document)
    if args.check:
        if not args.out.exists():
            print(f"[walled-frame] FAIL missing {args.out}", file=sys.stderr)
            return 1
        committed = args.out.read_text(encoding="utf-8")
        if committed != text:
            print(f"[walled-frame] FAIL {args.out} is out of date; rerun without --check", file=sys.stderr)
            return 1
        print(f"[walled-frame] OK {args.out} in sync ({len(text)} bytes)")
        return 0

    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(text, encoding="utf-8")
    counts = document["counts"]
    print(
        "[walled-frame] wrote {path}: {chunks} chunks / {lots} lots / {gates} gates "
        "({gates_open} open, {gates_closed} closed) / {streets} streets / {water_bodies} water bodies "
        "({size} bytes)".format(
            path=args.out, size=len(text), **counts
        )
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
