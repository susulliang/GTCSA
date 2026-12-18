#!/usr/bin/env python3
"""Clip the Chongqing OSM extract down to the CBD area of interest.

Input
-----
``$GTCSA_MAP_CACHE/osm/chongqing-latest.osm.pbf`` — the municipality extract
produced by ``scripts/fetch_osm_chongqing.sh`` (ODbL 1.0).

Outputs (committed, small)
--------------------------
* ``raw/chongqing_aoi.osm.pbf``   — nodes/ways (and wholly-contained relations)
  whose geometry intersects the AOI, ready for ``normalize_chongqing.py`` and
  for any other OSM tool.
* ``raw/chongqing_areas.json.gz`` — *assembled* polygons (water, riverbank,
  land use, leisure, administrative boundaries, multipolygon buildings).  They
  are assembled here, on the full extract, because a clipped PBF cannot close a
  multipolygon whose members leave the AOI: the Yangtze/Jialing riverbanks and
  the 渝中/江北/南岸 district boundaries all extend well past it.
* ``raw/extract_manifest.json``   — provenance, hashes and element census.

Usage
-----
    python3 scripts/extract_aoi.py
    python3 scripts/extract_aoi.py --pbf /path/to/chongqing-latest.osm.pbf
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import json
import os
import sys
from datetime import datetime, timezone
from pathlib import Path

import osmium

import aoi

ROOT = Path(__file__).resolve().parent.parent
RAW = ROOT / "raw"
CACHE_ROOT = Path(
    os.environ.get("GTCSA_MAP_CACHE", Path(os.environ.get("XDG_CACHE_HOME", Path.home() / ".cache")) / "gtcsa" / "map_sources")
)
DEFAULT_PBF = CACHE_ROOT / "osm" / "chongqing-latest.osm.pbf"

AOI_PBF = RAW / "chongqing_aoi.osm.pbf"
AOI_AREAS = RAW / "chongqing_areas.json.gz"
MANIFEST = RAW / "extract_manifest.json"

#: Metres of slack around the AOI so a way that crosses the edge keeps its
#: outside vertex (otherwise the last segment is cut mid-air).
EDGE_BUFFER_M = 60.0

#: Way tags worth carrying into the raw extract.
KEPT_WAY_KEYS = {
    "highway", "railway", "building", "building:levels", "building:min_level", "height",
    "min_height", "name", "name:en", "natural", "waterway", "water", "landuse", "leisure",
    "amenity", "man_made", "tourism", "historic", "bridge", "tunnel", "layer", "lanes",
    "lanes:forward", "lanes:backward", "oneway", "oneway:bicycle", "width", "surface",
    "sidewalk", "maxspeed", "junction", "access", "service", "public_transport",
    "station", "ref", "route", "barrier", "place", "admin_level", "boundary", "religion",
    "denomination", "shop", "office", "residential", "addr:housenumber", "addr:street",
}

#: Area tag keys kept in the assembled-polygon document.
KEPT_AREA_KEYS = KEPT_WAY_KEYS


def _sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def _inside_envelope(lon: float, lat: float) -> bool:
    lat_pad = EDGE_BUFFER_M / aoi.M_PER_DEG_LAT
    lon_pad = EDGE_BUFFER_M / aoi.M_PER_DEG_LON
    south, west, north, east = aoi.AOI_BBOX
    return south - lat_pad <= lat <= north + lat_pad and west - lon_pad <= lon <= east + lon_pad


class ExtractionHandler(osmium.SimpleHandler):
    """Collects AOI nodes/ways and assembles AOI areas in one pass."""

    def __init__(self) -> None:
        super().__init__()
        self.nodes: dict[int, tuple[float, float, dict]] = {}
        #: ref -> (lon, lat) for every node a kept way needs, including the
        #: untagged shape points that the node callback skips.
        self.node_locations: dict[int, tuple[float, float]] = {}
        self.ways: dict[int, tuple[list[int], dict]] = {}
        self.relations: list[tuple[int, dict, list[tuple[str, int]]]] = []
        self.areas: list[dict] = []
        self.census = {
            "nodes_seen": 0, "ways_seen": 0, "relations_seen": 0, "areas_seen": 0,
            "nodes_kept": 0, "ways_kept": 0, "relations_kept": 0, "areas_kept": 0,
            "buildings": 0, "highways": 0, "railways": 0, "water_areas": 0,
            "boundary_areas": 0, "landuse_areas": 0, "multipolygon_buildings": 0,
            "parking_areas": 0,
        }

    # -- nodes -----------------------------------------------------------
    def node(self, node: osmium.osm.Node) -> None:
        self.census["nodes_seen"] += 1
        if not node.tags or not node.location.valid():
            return
        if not _inside_envelope(node.location.lon, node.location.lat):
            return
        tags = {key: value for key, value in node.tags if key in KEPT_WAY_KEYS}
        if not tags:
            return
        self.nodes[node.id] = (node.location.lon, node.location.lat, tags)
        self.census["nodes_kept"] += 1

    # -- ways ------------------------------------------------------------
    def way(self, way: osmium.osm.Way) -> None:
        self.census["ways_seen"] += 1
        try:
            refs = [node.ref for node in way.nodes]
            inside = any(
                node.location.valid() and _inside_envelope(node.location.lon, node.location.lat)
                for node in way.nodes
            )
        except osmium.InvalidLocationError:
            return
        if not inside or len(refs) < 2:
            return
        tags = {key: value for key, value in way.tags if key in KEPT_WAY_KEYS}
        if not tags:
            return
        for node in way.nodes:
            if node.ref not in self.node_locations and node.location.valid():
                self.node_locations[node.ref] = (node.location.lon, node.location.lat)
        self.ways[way.id] = (refs, tags)
        self.census["ways_kept"] += 1
        if tags.get("building"):
            self.census["buildings"] += 1
        if tags.get("highway"):
            self.census["highways"] += 1
        if tags.get("railway"):
            self.census["railways"] += 1

    # -- relations -------------------------------------------------------
    def relation(self, relation: osmium.osm.Relation) -> None:
        self.census["relations_seen"] += 1
        members = [(member.type, member.ref) for member in relation.members]
        # Only keep a relation when every member way survives the clip, so the
        # committed PBF never has a dangling reference.
        way_members = [ref for kind, ref in members if kind == "w"]
        if not way_members or not all(ref in self.ways for ref in way_members):
            return
        tags = {key: value for key, value in relation.tags if key in KEPT_WAY_KEYS}
        if not tags:
            return
        self.relations.append((relation.id, tags, members))
        self.census["relations_kept"] += 1

    # -- assembled areas -------------------------------------------------
    def area(self, area: osmium.osm.Area) -> None:
        self.census["areas_seen"] += 1
        tags = {key: value for key, value in dict(area.tags).items() if key in KEPT_AREA_KEYS}
        if not tags:
            return

        is_water = tags.get("natural") == "water" or tags.get("waterway") in {"riverbank", "canal"} \
            or tags.get("water") is not None
        is_landuse = tags.get("landuse") is not None or tags.get("leisure") is not None
        is_boundary = area.from_way() is False and (
            tags.get("boundary") == "administrative" or tags.get("admin_level") is not None
        )
        is_building = tags.get("building") is not None
        is_parking = tags.get("amenity") in {"parking", "parking_space"}
        if not (is_water or is_landuse or is_boundary or is_building or is_parking):
            return

        outer_rings = []
        inner_groups: list[list[list[tuple[float, float]]]] = []
        for ring in area.outer_rings():
            coords = [(round(node.lon, 7), round(node.lat, 7)) for node in ring if node.location.valid()]
            if len(coords) < 4:
                continue
            outer_rings.append(coords)
            holes = []
            for hole in area.inner_rings(ring):
                hole_coords = [(round(node.lon, 7), round(node.lat, 7)) for node in hole if node.location.valid()]
                if len(hole_coords) >= 4:
                    holes.append(hole_coords)
            inner_groups.append(holes)
        if not outer_rings:
            return
        # Quick reject: no outer vertex inside the AOI envelope.
        if not any(_inside_envelope(lon, lat) for ring in outer_rings for lon, lat in ring):
            return

        kind = (
            "water" if is_water
            else "boundary" if is_boundary
            else "building" if is_building
            else "parking" if is_parking
            else "landuse"
        )
        self.census["areas_kept"] += 1
        self.census[{"water": "water_areas", "boundary": "boundary_areas",
                     "landuse": "landuse_areas", "building": "multipolygon_buildings",
                     "parking": "parking_areas"}[kind]] += 1
        self.areas.append(
            {
                "osm_type": "relation" if not area.from_way() else "way",
                "osm_id": area.orig_id(),
                "kind": kind,
                "tags": tags,
                "outer": outer_rings,
                "inner": inner_groups,
            }
        )


def write_pbf(handler: ExtractionHandler, destination: Path) -> dict:
    """Write the clipped elements as a standards-compliant ``.osm.pbf``.

    Order matters: every way reference must already exist in the file, so the
    node table is written first (tagged AOI nodes plus the untagged shape points
    the kept ways need), then the ways, then the relations.
    """
    mutable = osmium.osm.mutable
    destination.parent.mkdir(parents=True, exist_ok=True)
    # libosmium's writer refuses to open an existing path.
    destination.unlink(missing_ok=True)
    needed: set[int] = set()
    for refs, _tags in handler.ways.values():
        needed.update(refs)

    written_nodes = written_ways = written_relations = 0
    writer = osmium.SimpleWriter(str(destination))
    try:
        for ref in sorted(needed):
            location = handler.node_locations.get(ref)
            if location is None:
                continue
            lon, lat = location
            tags = handler.nodes.get(ref, (0.0, 0.0, {}))[2]
            writer.add_node(
                mutable.Node(id=ref, location=osmium.osm.Location(lon, lat), tags=dict(tags))
            )
            written_nodes += 1
        for way_id in sorted(handler.ways):
            refs, tags = handler.ways[way_id]
            if any(ref not in needed for ref in refs):
                continue
            writer.add_way(mutable.Way(id=way_id, nodes=list(refs), tags=dict(tags)))
            written_ways += 1
        for relation_id, tags, members in handler.relations:
            writer.add_relation(
                mutable.Relation(
                    id=relation_id,
                    members=[(kind[0], ref, "") for kind, ref in members],
                    tags=dict(tags),
                )
            )
            written_relations += 1
    finally:
        writer.close()
    return {
        "nodes_written": written_nodes,
        "ways_written": written_ways,
        "relations_written": written_relations,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--pbf", type=Path, default=DEFAULT_PBF)
    parser.add_argument("--force", action="store_true", help="overwrite existing raw outputs")
    args = parser.parse_args(argv)

    if not args.pbf.exists():
        print(f"[extract] missing {args.pbf}; run scripts/fetch_osm_chongqing.sh first", file=sys.stderr)
        return 2
    if AOI_PBF.exists() and not args.force:
        print(f"[extract] reusing {AOI_PBF.relative_to(ROOT)}; pass --force to rebuild")
        return 0

    print(f"[extract] reading {args.pbf} ({args.pbf.stat().st_size / 1e6:.1f} MB)")
    handler = ExtractionHandler()
    handler.apply_file(str(args.pbf), locations=True)
    print(f"[extract] {handler.census}")

    written = write_pbf(handler, AOI_PBF)
    print(f"[extract] {written}")

    with gzip.open(AOI_AREAS, "wt", encoding="utf-8", compresslevel=9) as handle:
        json.dump(
            {
                "format": "gtcsa.chongqing_areas/1",
                "generated_by": "scripts/extract_aoi.py",
                "aoi_bbox_wgs84": {
                    "south": aoi.AOI_BBOX[0], "west": aoi.AOI_BBOX[1],
                    "north": aoi.AOI_BBOX[2], "east": aoi.AOI_BBOX[3],
                },
                "note": "assembled on the full municipality extract; clipped PBFs cannot close "
                        "multipolygons whose members leave the AOI",
                "areas": sorted(handler.areas, key=lambda row: (row["kind"], row["osm_type"], row["osm_id"])),
            },
            handle,
            ensure_ascii=False,
        )
        handle.write("\n")

    manifest = {
        "generated_by": "scripts/extract_aoi.py",
        "generated_utc": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "aoi": {
            "subareas": [
                {"key": box["key"], "label": box["label"], "bbox": list(box["bbox"])}
                for box in aoi.AOI_SUBAREAS
            ],
            "bbox_wgs84": {
                "south": aoi.AOI_BBOX[0], "west": aoi.AOI_BBOX[1],
                "north": aoi.AOI_BBOX[2], "east": aoi.AOI_BBOX[3],
            },
            "edge_buffer_m": EDGE_BUFFER_M,
        },
        "source": {
            "file": args.pbf.name,
            "bytes": args.pbf.stat().st_size,
            "sha256": _sha256(args.pbf),
            "license": "ODbL-1.0",
            "copyright": "© OpenStreetMap contributors",
        },
        "outputs": {
            AOI_PBF.name: {"bytes": AOI_PBF.stat().st_size, "sha256": _sha256(AOI_PBF)},
            AOI_AREAS.name: {"bytes": AOI_AREAS.stat().st_size, "sha256": _sha256(AOI_AREAS)},
        },
        "census": {**handler.census, **written},
    }
    MANIFEST.write_text(json.dumps(manifest, indent=1) + "\n", encoding="utf-8")
    print(f"[extract] wrote {AOI_PBF.relative_to(ROOT)} ({AOI_PBF.stat().st_size / 1e6:.1f} MB)")
    print(f"[extract] wrote {AOI_AREAS.relative_to(ROOT)} ({AOI_AREAS.stat().st_size / 1e6:.2f} MB)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
