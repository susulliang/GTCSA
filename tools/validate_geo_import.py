#!/usr/bin/env python3
"""Validate a city's normalized OSM geo import (``plan/geo``).

The contract lives in :mod:`tools.geo_import`: an ``index.json`` manifest plus
six projected-at-load layers (roads, footprints, heights, land use, water, DEM),
each carrying its own licensing provenance block.

Usage
-----
    python3 tools/validate_geo_import.py --city chongqing
    python3 tools/validate_geo_import.py --city chongqing --json
    python3 tools/validate_geo_import.py --plan-dir /tmp/plan-copy

Exit status: 0 when every check passes, 1 on any failure, 2 when the manifest
cannot be read.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

import city_pipeline
import geo_import


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    city_pipeline.add_city_argument(parser)
    parser.add_argument("--json", action="store_true", help="emit every check as JSON")
    parser.add_argument("--plan-dir", type=Path, default=None, help="validate a copied plan directory")
    args = parser.parse_args(argv)

    profile = city_pipeline.profile(args.city)
    plan_dir = args.plan_dir or profile.plan_dir
    try:
        rows = geo_import.validate_import(plan_dir)
    except geo_import.GeoImportError as exc:
        print(str(exc), file=sys.stderr)
        return 2
    bad = geo_import.failures(rows)

    if args.json:
        print(json.dumps({"city": profile.id, "checks": len(rows), "failures": bad}, indent=2))
    else:
        for row in bad:
            print(f"FAIL {row['layer']} {row['code']}: {row['detail']}")
        print(f"{profile.id} geo import: {len(rows) - len(bad)} passed, {len(bad)} failed")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
