#!/usr/bin/env python3
"""Cache the OpenStreetMap reference for the Chongqing CBD (Jiefangbei) block.

The second city map is modelled on the **Jiefangbei / Jiangbeizui** CBD in
Yuzhong, Chongqing. This script pulls the real building footprints, street
centre-lines and waterfront from the public Overpass API and caches the raw
response so builds, tests and CI never need the network.

    map_sources/chongqing/data/chongqing_osm_raw.json   <- this script
    map_sources/chongqing/models/massing/*.glb          <- build_massing.py

Data licence: OpenStreetMap is (c) OpenStreetMap contributors and licensed under
the **Open Database License (ODbL) 1.0** — not CC0. The cached file and every
derived massing mesh stay ODbL; see `../LICENSING.md`.

Usage
-----
    python3 map_sources/chongqing/tools/fetch_osm.py
    python3 map_sources/chongqing/tools/fetch_osm.py --force
    python3 map_sources/chongqing/tools/fetch_osm.py --offline
    python3 map_sources/chongqing/tools/fetch_osm.py --endpoint https://overpass.kumi.systems/api/interpreter
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from datetime import datetime, timezone

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
CACHE_PATH = os.path.join(ROOT, "map_sources/chongqing/data/chongqing_osm_raw.json")
CACHE_FORMAT = "gtcsa.cq_osm_raw/1"

#: (south, west, north, east) — Jiefangbei + Jiangbeizui waterfront, ~1.7 x 1.8 km.
ENVELOPE = (29.5488, 106.5678, 29.5652, 106.5888)

#: The full envelope times out on loaded mirrors, so it is split into quadrants.
TILES = (
    (29.5488, 106.5678, 29.5570, 106.5783),
    (29.5488, 106.5783, 29.5570, 106.5888),
    (29.5570, 106.5678, 29.5652, 106.5783),
    (29.5570, 106.5783, 29.5652, 106.5888),
)

ENDPOINTS = (
    "https://overpass-api.de/api/interpreter",
    "https://overpass.kumi.systems/api/interpreter",
    "https://maps.mail.ru/osm/tools/overpass/api/interpreter",
    "https://overpass.monicz.dev/api/interpreter",
)

BUILDING_QUERY = """
[out:json][timeout:120];
(
  way["building"]({south},{west},{north},{east});
);
out tags geom;
""".strip()

ROAD_QUERY = """
[out:json][timeout:120];
(
  way["highway"]({south},{west},{north},{east});
);
out tags geom;
""".strip()

WATER_QUERY = """
[out:json][timeout:120];
(
  way["natural"="water"]({south},{west},{north},{east});
  way["waterway"]({south},{west},{north},{east});
);
out tags geom;
""".strip()

REQUEST_TIMEOUT_SECS = 90
REQUEST_ATTEMPTS = 2
USER_AGENT = "GTCSA-cq-cbd-c1/1.0 (second-map source pipeline; ODbL)"


def _post(endpoint: str, query: str) -> dict:
    payload = urllib.parse.urlencode({"data": query}).encode("utf-8")
    request = urllib.request.Request(
        endpoint,
        data=payload,
        headers={"User-Agent": USER_AGENT, "Content-Type": "application/x-www-form-urlencoded"},
    )
    with urllib.request.urlopen(request, timeout=REQUEST_TIMEOUT_SECS) as response:
        return json.loads(response.read().decode("utf-8"))


def _fetch_query(query: str, endpoints: tuple[str, ...], required: bool = True) -> tuple[dict, str]:
    last_error: Exception | None = None
    for endpoint in endpoints:
        for attempt in range(REQUEST_ATTEMPTS):
            try:
                return _post(endpoint, query), endpoint
            except (urllib.error.URLError, TimeoutError, json.JSONDecodeError, OSError) as exc:
                last_error = exc
                print(f"\n    {endpoint} attempt {attempt + 1} failed: {exc}",
                      file=sys.stderr, flush=True)
                time.sleep(1.5 * (attempt + 1))
    if not required:
        raise SystemExit("optional layer unavailable")
    raise SystemExit(f"every Overpass endpoint failed: {last_error}")


def fetch_raw(endpoints: tuple[str, ...] = ENDPOINTS) -> dict:
    elements: dict[tuple[str, int], dict] = {}
    used: list[str] = []
    layers = (("buildings", BUILDING_QUERY, True), ("roads", ROAD_QUERY, False),
              ("water", WATER_QUERY, False))
    for label, template, required in layers:
        for tile in TILES:
            south, west, north, east = tile
            query = template.format(south=south, west=west, north=north, east=east)
            print(f"  {label} tile {tile} ...", end="", flush=True)
            try:
                document, endpoint = _fetch_query(query, endpoints, required)
            except SystemExit:
                print(" unavailable (optional layer skipped)")
                continue
            used.append(endpoint)
            for element in document.get("elements", []):
                elements[(element["type"], element["id"])] = element
            print(f" {len(document.get('elements', []))} elements via {endpoint}")
    return {
        "format": CACHE_FORMAT,
        "licence": "ODbL-1.0",
        "attribution": "© OpenStreetMap contributors",
        "source": "OpenStreetMap via Overpass API",
        "fetched_at": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "envelope": {"south": ENVELOPE[0], "west": ENVELOPE[1],
                     "north": ENVELOPE[2], "east": ENVELOPE[3]},
        "tiles": TILES,
        "endpoints": sorted(set(used)),
        "element_count": len(elements),
        "elements": list(elements.values()),
    }


def load_cache() -> dict:
    if not os.path.isfile(CACHE_PATH):
        raise SystemExit(
            f"no cached OSM data at {CACHE_PATH}; run without --offline once to fetch it"
        )
    with open(CACHE_PATH, "r", encoding="utf-8") as handle:
        document = json.load(handle)
    if document.get("format") != CACHE_FORMAT:
        raise SystemExit(f"cache format {document.get('format')} != {CACHE_FORMAT}")
    return document


def save_cache(document: dict) -> None:
    os.makedirs(os.path.dirname(CACHE_PATH), exist_ok=True)
    with open(CACHE_PATH, "w", encoding="utf-8") as handle:
        json.dump(document, handle, separators=(",", ":"))
        handle.write("\n")


def census(document: dict) -> str:
    buildings = [e for e in document["elements"] if "building" in e.get("tags", {})]
    named = [e for e in buildings if e["tags"].get("name")]
    with_height = [e for e in buildings if e["tags"].get("height")]
    with_levels = [e for e in buildings if e["tags"].get("building:levels")]
    roads = [e for e in document["elements"] if "highway" in e.get("tags", {})]
    tallest = sorted(
        ((e["tags"].get("height", ""), e["tags"].get("name", "?")) for e in with_height),
        key=lambda pair: float("".join(ch for ch in pair[0] if ch.isdigit() or ch == ".") or 0),
        reverse=True,
    )[:5]
    return (
        f"{len(buildings)} buildings ({len(named)} named, {len(with_height)} with height, "
        f"{len(with_levels)} with levels), {len(roads)} road ways; tallest tagged: {tallest}"
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--force", action="store_true", help="refetch even if a cache exists")
    parser.add_argument("--offline", action="store_true", help="only verify the committed cache")
    parser.add_argument("--endpoint", action="append", default=None,
                        help="Overpass endpoint to try first (repeatable)")
    args = parser.parse_args()

    endpoints = tuple(args.endpoint) + ENDPOINTS if args.endpoint else ENDPOINTS

    if args.offline:
        document = load_cache()
        print(f"cache {CACHE_PATH}: {document['element_count']} elements")
        print(census(document))
        return 0

    if os.path.isfile(CACHE_PATH) and not args.force:
        document = load_cache()
        print(f"reusing {CACHE_PATH} ({document['fetched_at']})")
        print(census(document))
        return 0

    print(f"fetching {len(TILES)} tiles x 3 layers from Overpass")
    document = fetch_raw(endpoints)
    save_cache(document)
    print(f"wrote {CACHE_PATH} ({os.path.getsize(CACHE_PATH) / 1024:.0f} KiB)")
    print(census(document))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
