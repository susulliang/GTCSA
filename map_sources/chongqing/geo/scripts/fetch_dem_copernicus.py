#!/usr/bin/env python3
"""Fetch the Copernicus DEM GLO-30 tile that covers the Chongqing AOI.

Dataset
-------
Copernicus DEM GLO-30 ("Copernicus_DSM_COG_10_*"), 1 arc-second (~30 m) DSM,
distributed as public Cloud-Optimised GeoTIFFs on AWS Open Data:

    https://copernicus-dem-30m.s3.amazonaws.com/Copernicus_DSM_COG_10_N29_00_E106_00_DEM/

Licence: free and open, provided under COPERNICUS by the European Union and ESA;
© DLR e.V. 2010-2014 and © Airbus Defence and Space GmbH 2014-2018.
Redistribution of the DEM and of derived products is permitted with attribution
(see PROVENANCE.md).  It is a *surface* model (DSM): it includes tree canopy
and rooftops, which is exactly what a city block's ground clearance wants.

Modes
-----
``--window`` (default) reads only the AOI window out of the remote COG with
GDAL's /vsicurl range reads and writes a small cropped GeoTIFF into
``raw/dem/``.  That keeps the 47 MB parent tile out of the repository.

``--full`` downloads the whole tile into the cache (for offline reprocessing).

Usage
-----
    python3 scripts/fetch_dem_copernicus.py
    python3 scripts/fetch_dem_copernicus.py --full
    python3 scripts/fetch_dem_copernicus.py --offline   # verify what is on disk
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys
import urllib.request
from datetime import datetime, timezone
from pathlib import Path

import aoi

ROOT = Path(__file__).resolve().parent.parent
RAW_DEM = ROOT / "raw" / "dem"
CACHE_ROOT = Path(
    os.environ.get("GTCSA_MAP_CACHE", Path(os.environ.get("XDG_CACHE_HOME", Path.home() / ".cache")) / "gtcsa" / "map_sources")
)

TILE = "Copernicus_DSM_COG_10_N29_00_E106_00_DEM"
BUCKET = "https://copernicus-dem-30m.s3.amazonaws.com"
TILE_URL = f"{BUCKET}/{TILE}/{TILE}.tif"
CROP_NAME = "chongqing_aoi_copernicus_glo30_window.tif"

LICENCE = {
    "name": "Copernicus DEM GLO-30",
    "licence": "Copernicus DEM Instrument (free, open, attribution required)",
    "copyright": "© DLR e.V. 2010-2014 and © Airbus Defence and Space GmbH 2014-2018, "
    "provided under COPERNICUS by the European Union and ESA; all rights reserved",
    "redistribution": "permitted with attribution; derived products must carry the notice above",
}


def _sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def fetch_full(destination: Path) -> None:
    destination.parent.mkdir(parents=True, exist_ok=True)
    print(f"[dem] downloading {TILE_URL}")
    request = urllib.request.Request(TILE_URL, headers={"User-Agent": "GTCSA-map-data/1.0"})
    with urllib.request.urlopen(request, timeout=600) as response, destination.open("wb") as handle:
        total = int(response.headers.get("Content-Length") or 0)
        written = 0
        while True:
            block = response.read(1 << 20)
            if not block:
                break
            handle.write(block)
            written += len(block)
            if total:
                print(f"\r[dem] {written / 1e6:.1f}/{total / 1e6:.1f} MB", end="", file=sys.stderr)
    print(file=sys.stderr)


def fetch_window(destination: Path) -> dict:
    """Crop the AOI window out of the remote COG (range reads only)."""
    import rasterio
    from rasterio.windows import from_bounds

    os.environ.setdefault("GDAL_DISABLE_READDIR_ON_OPEN", "EMPTY_DIR")
    url = f"/vsicurl/{TILE_URL}"
    south, west, north, east = aoi.AOI_BBOX
    print(f"[dem] reading AOI window from {TILE_URL}")
    with rasterio.open(url) as source:
        window = from_bounds(west, south, east, north, source.transform)
        data = source.read(1, window=window)
        transform = source.window_transform(window)
        profile = {
            "driver": "GTiff",
            "height": data.shape[0],
            "width": data.shape[1],
            "count": 1,
            "dtype": data.dtype.name,
            "crs": source.crs,
            "transform": transform,
            "compress": "deflate",
            "tiled": False,
        }
        nodata = source.nodata
        if nodata is not None:
            profile["nodata"] = nodata
        destination.parent.mkdir(parents=True, exist_ok=True)
        with rasterio.open(destination, "w", **profile) as sink:
            sink.write(data, 1)
        return {
            "window_px": [int(data.shape[1]), int(data.shape[0])],
            "bounds": [float(transform.c), float(transform.f + transform.e * data.shape[0]),
                       float(transform.c + transform.a * data.shape[1]), float(transform.f)],
            "min_m": float(data.min()),
            "max_m": float(data.max()),
            "mean_m": float(data.mean()),
            "crs": str(source.crs),
        }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--full", action="store_true", help="download the whole 47 MB tile into the cache")
    parser.add_argument("--offline", action="store_true", help="do not touch the network; report what exists")
    parser.add_argument("--out", type=Path, default=RAW_DEM / CROP_NAME)
    args = parser.parse_args(argv)

    if args.offline:
        if not args.out.exists():
            print(f"[dem] missing {args.out}", file=sys.stderr)
            return 1
        print(f"[dem] offline: {args.out} ({args.out.stat().st_size / 1024:.0f} KiB) sha256={_sha256(args.out)[:16]}")
        return 0

    if args.out.exists():
        print(f"[dem] reusing {args.out} ({args.out.stat().st_size / 1024:.0f} KiB); delete it to refetch")
        return 0

    stats: dict = {}
    if args.full:
        full_path = CACHE_ROOT / "dem" / f"{TILE}.tif"
        if not full_path.exists():
            fetch_full(full_path)
        import rasterio
        from rasterio.windows import from_bounds

        south, west, north, east = aoi.AOI_BBOX
        with rasterio.open(full_path) as source:
            window = from_bounds(west, south, east, north, source.transform)
            data = source.read(1, window=window)
            profile = {
                "driver": "GTiff", "height": data.shape[0], "width": data.shape[1], "count": 1,
                "dtype": data.dtype.name, "crs": source.crs,
                "transform": source.window_transform(window), "compress": "deflate",
            }
            args.out.parent.mkdir(parents=True, exist_ok=True)
            with rasterio.open(args.out, "w", **profile) as sink:
                sink.write(data, 1)
            stats = {
                "window_px": [int(data.shape[1]), int(data.shape[0])],
                "min_m": float(data.min()), "max_m": float(data.max()), "mean_m": float(data.mean()),
            }
    else:
        stats = fetch_window(args.out)

    manifest = {
        "dataset": LICENCE["name"],
        "tile": TILE,
        "tile_url": TILE_URL,
        "licence": LICENCE,
        "aoi_bbox_wgs84": {
            "south": aoi.AOI_BBOX[0], "west": aoi.AOI_BBOX[1],
            "north": aoi.AOI_BBOX[2], "east": aoi.AOI_BBOX[3],
        },
        "crop": str(args.out.relative_to(ROOT)),
        "crop_sha256": _sha256(args.out),
        "crop_bytes": args.out.stat().st_size,
        **stats,
        "fetched_utc": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    }
    (RAW_DEM / "dem_provenance.json").write_text(json.dumps(manifest, indent=1) + "\n", encoding="utf-8")
    print(f"[dem] wrote {args.out.relative_to(ROOT)} ({args.out.stat().st_size / 1024:.0f} KiB)")
    print(f"[dem] elevation {stats['min_m']:.1f}..{stats['max_m']:.1f} m (mean {stats['mean_m']:.1f})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
