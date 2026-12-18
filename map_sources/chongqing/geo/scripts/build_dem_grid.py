#!/usr/bin/env python3
"""Resample the Copernicus DEM crop into the contract's elevation document.

The DEM crop written by ``fetch_dem_copernicus.py`` is 1 arc-second (~30 m)
EPSG:4326.  This step publishes it as an axis-aligned grid in the *local metre
frame* used by the map documents:

* ``elevation.origin_x_m / origin_z_m`` — north-west corner of the grid,
* ``elevation.step_m`` — square cell size (30 m, i.e. the native DEM spacing),
* ``elevation.heights_dm`` — row-major heights in decimetres, north to south,
  west to east (``null`` for nodata cells).

Heights are stored in decimetres so the JSON stays compact and exactly
representable; ``heights_m(row, col) = heights_dm / 10``.

The grid deliberately stays at the native 30 m spacing: upsampling a DSM to
1-4 m would invent detail that the source does not contain.  Consumers that
need a finer surface must interpolate (bilinear) and smooth it themselves, or
author terrain; see SCHEMA.md.

Usage
-----
    python3 scripts/build_dem_grid.py
    python3 scripts/build_dem_grid.py --check   # verify the committed grid
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import sys
from datetime import datetime, timezone
from pathlib import Path

import aoi

ROOT = Path(__file__).resolve().parent.parent
RAW_DEM = ROOT / "raw" / "dem" / "chongqing_aoi_copernicus_glo30_window.tif"
PROVENANCE = ROOT / "raw" / "dem" / "dem_provenance.json"
OUTPUT = ROOT / "normalized" / "chongqing_elevation.json"

STEP_M = 30.0
NODATA_SENTINEL = -32768


def _decode_geotiff(path: Path):
    """Read the crop as ``(lon_ul, lat_ul, step_lon, step_lat, heights)``."""
    import numpy as np
    import rasterio

    with rasterio.open(path) as source:
        data = source.read(1).astype("float64")
        transform = source.transform
        nodata = source.nodata
        if nodata is not None:
            data = np.where(data == nodata, np.nan, data)
        # Copernicus water/void cells come back as NaN or a large negative.
        data = np.where(data < -1000.0, np.nan, data)
        return {
            "lon_ul": transform.c,
            "lat_ul": transform.f,
            "step_lon": transform.a,
            "step_lat": transform.e,   # negative: rows run north -> south
            "width": data.shape[1],
            "height": data.shape[0],
            "data": data,
        }


def build() -> dict:
    import numpy as np

    raster = _decode_geotiff(RAW_DEM)
    data = raster["data"]

    # World frame: x east of PROJECT_LON_0, z south of PROJECT_LAT_0.  The grid
    # origin is snapped to the west edge of the city envelope, not to the crop,
    # so the published origin is independent of GDAL's pixel registration.
    west_lon = raster["lon_ul"]
    north_lat = raster["lat_ul"]
    origin_x = (west_lon - aoi.PROJECT_LON_0) * aoi.M_PER_DEG_LON
    origin_z = (aoi.PROJECT_LAT_0 - north_lat) * aoi.M_PER_DEG_LAT
    origin_x = math.floor(origin_x / STEP_M) * STEP_M
    origin_z = math.floor(origin_z / STEP_M) * STEP_M

    # Bilinear resample from the 1 arc-second lattice onto the 30 m metric grid.
    south_z = (aoi.PROJECT_LAT_0 - aoi.AOI_BBOX[0]) * aoi.M_PER_DEG_LAT
    east_x = (aoi.AOI_BBOX[3] - aoi.PROJECT_LON_0) * aoi.M_PER_DEG_LON
    rows = int(math.ceil((south_z - origin_z) / STEP_M))
    cols = int(math.ceil((east_x - origin_x) / STEP_M))
    grid = np.full((rows, cols), np.nan)

    lat_axis = north_lat + raster["step_lat"] * (np.arange(raster["height"]) + 0.5)
    lon_axis = west_lon + raster["step_lon"] * (np.arange(raster["width"]) + 0.5)

    for row in range(rows):
        z = origin_z + (row + 0.5) * STEP_M
        lat = aoi.PROJECT_LAT_0 - z / aoi.M_PER_DEG_LAT
        src_row = (lat - lat_axis[0]) / raster["step_lat"]
        r0 = int(math.floor(src_row))
        fr = src_row - r0
        for col in range(cols):
            x = origin_x + (col + 0.5) * STEP_M
            lon = aoi.PROJECT_LON_0 + x / aoi.M_PER_DEG_LON
            src_col = (lon - lon_axis[0]) / raster["step_lon"]
            c0 = int(math.floor(src_col))
            fc = src_col - c0
            if 0 <= r0 and r0 + 1 < raster["height"] and 0 <= c0 and c0 + 1 < raster["width"]:
                patch = data[r0 : r0 + 2, c0 : c0 + 2]
                if np.isnan(patch).any():
                    grid[row, col] = np.nanmean(patch)
                else:
                    top = patch[0, 0] * (1 - fc) + patch[0, 1] * fc
                    bottom = patch[1, 0] * (1 - fc) + patch[1, 1] * fc
                    grid[row, col] = top * (1 - fr) + bottom * fr

    valid = grid[~np.isnan(grid)]
    heights_dm = [
        [None if np.isnan(value) else int(round(value * 10.0)) for value in row]
        for row in grid
    ]
    provenance = json.loads(PROVENANCE.read_text(encoding="utf-8")) if PROVENANCE.exists() else {}

    return {
        "format": "gtcsa.chongqing_elevation/1",
        "generated_by": "map_sources/chongqing/geo/scripts/build_dem_grid.py",
        "generated_utc": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "source": {
            "dataset": provenance.get("dataset", "Copernicus DEM GLO-30"),
            "tile": provenance.get("tile", "Copernicus_DSM_COG_10_N29_00_E106_00_DEM"),
            "tile_url": provenance.get("tile_url"),
            "licence": provenance.get("licence", {}),
            "crop": provenance.get("crop"),
            "crop_sha256": provenance.get("crop_sha256"),
        },
        "crs": {
            "horizontal": "local ENU metres: x=(lon-lon0)*M_PER_DEG_LON, z=(lat0-lat)*M_PER_DEG_LAT",
            "lon0": aoi.PROJECT_LON_0,
            "lat0": aoi.PROJECT_LAT_0,
            "metres_per_degree_lon": round(aoi.M_PER_DEG_LON, 4),
            "metres_per_degree_lat": round(aoi.M_PER_DEG_LAT, 4),
            "vertical": "metres above the EGM2008 geoid (Copernicus DEM vertical datum)",
        },
        "elevation": {
            "origin_x_m": origin_x,
            "origin_z_m": origin_z,
            "step_m": STEP_M,
            "cols": cols,
            "rows": rows,
            "height_unit": "decimetres",
            "layout": "row-major, north (min z) to south, west (min x) to east",
            "nodata": None,
            "native_resolution_m": 30.0,
            "interpolation": "bilinear from the 1 arc-second source onto the 30 m metric lattice",
        },
        "statistics": {
            "min_m": round(float(valid.min()), 2),
            "max_m": round(float(valid.max()), 2),
            "mean_m": round(float(valid.mean()), 2),
            "std_m": round(float(valid.std()), 2),
            "valid_cells": int(valid.size),
            "nodata_cells": int(grid.size - valid.size),
            "river_level_estimate_m": round(float(np.percentile(valid, 2.0)), 2),
            "hill_top_estimate_m": round(float(np.percentile(valid, 98.0)), 2),
        },
        "heights_dm": heights_dm,
    }


def load_grid(document: dict):
    """``heights_dm`` -> numpy array of metres (NaN for nodata)."""
    import numpy as np

    rows = document["elevation"]["rows"]
    cols = document["elevation"]["cols"]
    flat = document["heights_dm"]
    values = np.array(
        [np.nan if cell is None else cell / 10.0 for row in flat for cell in row],
        dtype="float64",
    )
    return values.reshape(rows, cols)


def sample(document: dict, grid, x: float, z: float) -> float | None:
    """Bilinear elevation at a world position (``None`` outside the grid)."""
    import numpy as np

    elevation = document["elevation"]
    col = (x - elevation["origin_x_m"]) / elevation["step_m"] - 0.5
    row = (z - elevation["origin_z_m"]) / elevation["step_m"] - 0.5
    if not (0.0 <= row <= grid.shape[0] - 1 and 0.0 <= col <= grid.shape[1] - 1):
        return None
    r0, c0 = int(math.floor(row)), int(math.floor(col))
    r1 = min(r0 + 1, grid.shape[0] - 1)
    c1 = min(c0 + 1, grid.shape[1] - 1)
    fr, fc = row - r0, col - c0
    patch = grid[r0 : r1 + 1, c0 : c1 + 1]
    if np.isnan(patch).any():
        finite = patch[~np.isnan(patch)]
        return float(finite.mean()) if finite.size else None
    top = patch[0, 0] * (1 - fc) + patch[0, 1] * fc
    bottom = patch[1, 0] * (1 - fc) + patch[1, 1] * fc
    return float(top * (1 - fr) + bottom * fr)


def check() -> int:
    if not OUTPUT.exists():
        print(f"[dem] missing {OUTPUT}", file=sys.stderr)
        return 1
    document = json.loads(OUTPUT.read_text(encoding="utf-8"))
    elevation = document["elevation"]
    problems = []
    if document.get("format") != "gtcsa.chongqing_elevation/1":
        problems.append("format marker")
    if len(document["heights_dm"]) != elevation["rows"]:
        problems.append("row count")
    if any(len(row) != elevation["cols"] for row in document["heights_dm"]):
        problems.append("column count")
    if elevation["step_m"] != STEP_M:
        problems.append("step")
    if not (document["statistics"]["min_m"] < document["statistics"]["mean_m"] < document["statistics"]["max_m"]):
        problems.append("statistics ordering")
    if problems:
        print(f"[dem] {len(problems)} problem(s): {problems}", file=sys.stderr)
        return 1
    stats = document["statistics"]
    print(
        f"[dem] OK {elevation['cols']}x{elevation['rows']} @ {elevation['step_m']:.0f} m, "
        f"{stats['min_m']}..{stats['max_m']} m, {stats['nodata_cells']} nodata cells"
    )
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--check", action="store_true", help="validate the committed grid")
    parser.add_argument("--out", type=Path, default=OUTPUT)
    args = parser.parse_args(argv)

    if args.check:
        return check()
    if not RAW_DEM.exists():
        print(f"[dem] missing {RAW_DEM}; run scripts/fetch_dem_copernicus.py first", file=sys.stderr)
        return 2

    document = build()
    args.out.parent.mkdir(parents=True, exist_ok=True)
    text = json.dumps(document, separators=(",", ":"))
    args.out.write_text(text + "\n", encoding="utf-8")
    digest = hashlib.sha256(text.encode()).hexdigest()[:16]
    stats = document["statistics"]
    print(
        f"[dem] wrote {args.out.relative_to(ROOT)} ({args.out.stat().st_size / 1024:.0f} KiB, sha256 {digest}) "
        f"{document['elevation']['cols']}x{document['elevation']['rows']} @ 30 m, "
        f"{stats['min_m']}..{stats['max_m']} m"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
