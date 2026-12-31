#!/usr/bin/env python3
"""v0.2.7 Wave 0 (G) baseline metrics harness.

Computes the plan section 6 measurements that the committed v0.2.6 data can
support, without a GPU, a pick buffer or a runtime overlay:

* per-chunk surface/ground ownership census for the 56 generated chunks;
* fallback-ground samples on walkable street sections and frontage bands;
* duplicate exposed owners per level (street level);
* served frontage / longest blank run from the compiled frontage audit;
* plan-edge <-> released-lane <-> minimap join by stable edge id;
* port closure against the declared schema tolerances;
* the far-LOD HLOD context plate's geometric overlap with released lanes.

Everything is derived from committed documents plus constants mirrored from the
tagged baseline source.  The constants are re-read from the source on every run
so a silent constant change fails the run instead of mis-measuring.

Usage:
  python3 tools/v027_metrics.py                 # write the baseline artifacts
  python3 tools/v027_metrics.py --check         # recompute and diff the committed JSON
  python3 tools/v027_metrics.py --out DIR       # write elsewhere
  python3 tools/v027_metrics.py --poses         # add the capture pose census
  python3 tools/v027_metrics.py --build-walks   # write the five district walk manifests
  python3 tools/v027_metrics.py --walks         # measure section 6 gates on those walks
  python3 tools/v027_metrics.py --check-walks   # require byte-identical manifests and metrics

The output is deterministic: sorted keys, fixed rounding, no timestamps.
"""

from __future__ import annotations

import argparse
import csv
import hashlib
import json
import math
import re
import sys
import tempfile
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MAP_DIR = ROOT / "assets/maps/hk_downtown"
DEFAULT_OUT = ROOT / "captures/v027/baseline"

# Mirrored from the tagged v0.2.6 source; verified against the source below.
CHUNK_M = 128.0
GROUND_STITCH_OVERLAP_M = 2.0
CURB_WIDTH_M = 0.15
CURB_HEIGHT_M = 0.12
WALK_WIDTH_M = 2.4
CITY_HIGH_DETAIL_DIST = 130.0
CITY_BATCH_LOD1_DIST = 48.0
BUILDING_APRON_M = 1.1
FACILITY_APRON_M = 0.6
HLOD_PLATE_HALF_M = 61.0
HLOD_PLATE_TOP_M = 0.24
HLOD_STRIP_HALF_X_M = 56.0
HLOD_STRIP_HALF_Z_M = 2.4
HLOD_STRIP_OFFSET_Z_M = 54.0
HLOD_STRIP_TOP_M = 0.44
PORT_POSITION_TOLERANCE_M = 0.25
PORT_BORDER_TOLERANCE_M = 2.0
GRADE_TOLERANCE_PCT = 0.05
STATION_TOLERANCE_M = 0.05

# Sanity anchors from the tagged tests/logs.  A mismatch means the inputs or the
# generator moved and the metric definitions must be re-reviewed, not nudged.
EXPECTED_GENERATED_CHUNKS = 56
EXPECTED_BUILDING_LOTS = 601
EXPECTED_FACILITIES = 62
EXPECTED_MINIMAP_ROADS = 421
EXPECTED_ROAD_LANE_RUNS = 778
EXPECTED_PLAN_EDGES = 30
EXPECTED_PLAN_STATIONS_4M = 2870

OWNER_ORDER = [
    "building_footprint",
    "facility_footprint",
    "parcel_apron",
    "facility_apron",
    "compiled_corridor",
    "lane_walk",
    "lane_asphalt",
    "named_recess",
    "plan_parcel_ground",
    "residual_fallback",
]
RENDERED_OWNERS = {
    "building_footprint",
    "facility_footprint",
    "parcel_apron",
    "facility_apron",
    "compiled_corridor",
    "lane_walk",
    "lane_asphalt",
}
CONTRACT_ONLY_OWNERS = {"named_recess", "plan_parcel_ground"}

SOURCE_CONSTANT_CHECKS = [
    ("CHUNK_M", "crates/GTCSA/src/city_chunks/geography.rs", r"CITY_CHUNK_SIZE_M: f32 = 128\.0"),
    ("GROUND_STITCH_OVERLAP_M", "crates/GTCSA/src/city_chunks/geography.rs", r"GROUND_STITCH_OVERLAP_M: f32 = 2\.0"),
    ("CURB_WIDTH_M", "crates/GTCSA/src/city_chunks/street_net.rs", r"CURB_WIDTH_M: f32 = 0\.15"),
    ("CURB_HEIGHT_M", "crates/GTCSA/src/city_chunks/street_net.rs", r"CURB_HEIGHT_M: f32 = 0\.12"),
    ("WALK_WIDTH_M", "crates/GTCSA/src/city_chunks/street_net.rs", r"WALK_WIDTH_M: f32 = 2\.4"),
    ("CITY_HIGH_DETAIL_DIST", "crates/GTCSA/src/city_chunks/mod.rs", r"CITY_HIGH_DETAIL_DIST: f32 = 130\.0"),
    ("CITY_BATCH_LOD1_DIST", "crates/GTCSA/src/city_chunks/mod.rs", r"CITY_BATCH_LOD1_DIST: f32 = 48\.0"),
    ("building apron", "crates/GTCSA/src/city_chunks/archetypes.rs", r"hx \+ 1\.1, 0\.07, hz \+ 1\.1"),
    ("facility apron", "crates/GTCSA/src/city_chunks/archetypes.rs", r"hx \+ 0\.6, 0\.08, hz \+ 0\.6"),
    ("HLOD plate", "crates/GTCSA/src/city_chunks/archetypes.rs", r"Vec3::new\(61\.0, 0\.12, 61\.0\)"),
    ("HLOD strips", "crates/GTCSA/src/city_chunks/archetypes.rs", r"base \+ Vec3::new\(0\.0, 0\.28, sign \* 54\.0\)"),
    ("HLOD strip half", "crates/GTCSA/src/city_chunks/archetypes.rs", r"Vec3::new\(56\.0, 0\.16, 2\.4\)"),
]


# ---------------------------------------------------------------------------
# small geometry helpers
# ---------------------------------------------------------------------------


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def load_json(path: Path):
    with path.open("r", encoding="utf-8") as handle:
        return json.load(handle)


def planar(a, b) -> float:
    return math.hypot(a[0] - b[0], a[2] - b[2]) if len(a) == 3 else math.hypot(a[0] - b[0], a[1] - b[1])


def point_segment(x: float, z: float, x0: float, z0: float, x1: float, z1: float):
    dx, dz = x1 - x0, z1 - z0
    length2 = dx * dx + dz * dz
    if length2 <= 1e-12:
        return math.hypot(x - x0, z - z0), 0.0
    t = max(0.0, min(1.0, ((x - x0) * dx + (z - z0) * dz) / length2))
    px, pz = x0 + dx * t, z0 + dz * t
    return math.hypot(x - px, z - pz), t


def point_in_poly(x: float, z: float, poly) -> bool:
    inside = False
    count = len(poly)
    for i in range(count):
        x0, z0 = poly[i]
        x1, z1 = poly[(i + 1) % count]
        if (z0 > z) != (z1 > z):
            xin = x0 + (z - z0) * (x1 - x0) / (z1 - z0)
            if x < xin:
                inside = not inside
    return inside


def bbox_of_poly(poly):
    xs = [p[0] for p in poly]
    zs = [p[1] for p in poly]
    return min(xs), min(zs), max(xs), max(zs)


def lot_contains(lot, x: float, z: float, pad: float) -> bool:
    dx, dz = x - lot["center"][0], z - lot["center"][1]
    cos, sin = math.cos(-lot["yaw"]), math.sin(-lot["yaw"])
    lx = dx * cos - dz * sin
    lz = dx * sin + dz * cos
    return abs(lx) <= lot["size"][0] * 0.5 + pad and abs(lz) <= lot["size"][1] * 0.5 + pad


def lot_bbox(lot, pad: float):
    hx, hz = lot["size"][0] * 0.5 + pad, lot["size"][1] * 0.5 + pad
    radius = math.hypot(hx, hz)
    return (lot["center"][0] - radius, lot["center"][1] - radius,
            lot["center"][0] + radius, lot["center"][1] + radius)


def pct(done: float, total: float) -> float:
    return round(100.0 * done / total, 2) if total > 0 else 0.0


# ---------------------------------------------------------------------------
# compiled inputs
# ---------------------------------------------------------------------------


class World:
    def __init__(self) -> None:
        self.metamap = load_json(MAP_DIR / "metamap.json")
        self.lots_doc = load_json(MAP_DIR / "building_lots.json")
        self.fixture = load_json(MAP_DIR / "v024_world_fixture.json")
        self.spines = load_json(MAP_DIR / "plan_v0217/spines.json")
        self.ports = load_json(MAP_DIR / "plan_v0217/ports.json")

        self.nodes = {n["id"]: n for n in self.metamap["nodes"]}
        self.lane_meta = {}
        self.segments = []
        self._build_lanes()
        self._build_street()
        self._build_lots()
        self._build_districts()

    # -- lanes ------------------------------------------------------------
    def lane_points(self, lane):
        points = [(p[0], p[1], p[2]) for p in lane.get("control_points") or []]
        if len(points) < 2:
            a = self.nodes[lane["from_node"]]["pos"]
            b = self.nodes[lane["to_node"]]["pos"]
            points = [(a[0], a[1], a[2]), (b[0], b[1], b[2])]
        deduped = []
        for point in points:
            if not deduped or math.dist(deduped[-1], point) > 0.25:
                deduped.append(point)
        return deduped

    def _build_lanes(self) -> None:
        for lane in self.metamap["lanes"]:
            points = self.lane_points(lane)
            if len(points) < 2:
                continue
            self.lane_meta[lane["id"]] = lane
            for a, b in zip(points, points[1:]):
                if math.hypot(a[0] - b[0], a[2] - b[2]) < 0.05:
                    continue
                self.segments.append({
                    "lane": lane["id"],
                    "kind": lane["lane_kind"],
                    "street": lane["street_name"],
                    "width": lane["width_m"],
                    "two_way": lane["two_way"],
                    "x0": a[0], "z0": a[2], "y0": a[1],
                    "x1": b[0], "z1": b[2], "y1": b[1],
                })
        self.segments.sort(key=lambda s: (s["lane"], s["x0"], s["z0"], s["x1"], s["z1"]))
        # 16 m spatial hash for nearest-segment queries.
        self.grid = defaultdict(list)
        for index, seg in enumerate(self.segments):
            x0, x1 = sorted((seg["x0"], seg["x1"]))
            z0, z1 = sorted((seg["z0"], seg["z1"]))
            for gx in range(math.floor(x0 / 16), math.floor(x1 / 16) + 1):
                for gz in range(math.floor(z0 / 16), math.floor(z1 / 16) + 1):
                    self.grid[(gx, gz)].append(index)

    def nearest_lane(self, x: float, z: float, radius: float = 60.0, exclude_junction: bool = False):
        best = None
        gx, gz = math.floor(x / 16), math.floor(z / 16)
        rings = int(math.ceil(radius / 16))
        seen = set()
        for ring in range(0, rings + 1):
            candidates = []
            for ix in range(gx - ring, gx + ring + 1):
                for iz in range(gz - ring, gz + ring + 1):
                    if max(abs(ix - gx), abs(iz - gz)) != ring:
                        continue
                    for index in self.grid.get((ix, iz), ()):
                        if index not in seen:
                            seen.add(index)
                            candidates.append(index)
            for index in candidates:
                seg = self.segments[index]
                if exclude_junction and seg["kind"] == "junction":
                    continue
                distance, t = point_segment(x, z, seg["x0"], seg["z0"], seg["x1"], seg["z1"])
                y = seg["y0"] + (seg["y1"] - seg["y0"]) * t
                if best is None or distance < best[0]:
                    best = (distance, seg, y)
            if best is not None and best[0] <= max(0.0, (ring - 1) * 16):
                break
        return best

    def lanes_within(self, x: float, z: float, radius: float):
        out = {}
        gx, gz = math.floor(x / 16), math.floor(z / 16)
        span = int(math.ceil(radius / 16))
        for ix in range(gx - span, gx + span + 1):
            for iz in range(gz - span, gz + span + 1):
                for index in self.grid.get((ix, iz), ()):
                    seg = self.segments[index]
                    distance, t = point_segment(x, z, seg["x0"], seg["z0"], seg["x1"], seg["z1"])
                    if distance <= radius:
                        y = seg["y0"] + (seg["y1"] - seg["y0"]) * t
                        key = (seg["lane"], round(distance, 3), round(y, 3))
                        if key not in out:
                            out[key] = (distance, seg, y)
        return list(out.values())

    # -- hero / compiled street corridor ---------------------------------
    def _build_street(self) -> None:
        street = self.fixture["street"]
        self.street_points = [(p[0], p[1]) for p in street["points"]]
        self.street_cum = [0.0]
        for a, b in zip(self.street_points, self.street_points[1:]):
            self.street_cum.append(self.street_cum[-1] + math.dist(a, b))
        section = street["section_m"]
        self.street_outer = (
            section["half_carriageway"] + section["curb"] + section["walk"] + section["frontage_bay"]
        )
        self.street_start = street["trim"]["start_station_m"]
        self.street_end = street["trim"]["end_station_m"]

    def project_street(self, x: float, z: float):
        best = None
        for index, (a, b) in enumerate(zip(self.street_points, self.street_points[1:])):
            distance, t = point_segment(x, z, a[0], a[1], b[0], b[1])
            station = self.street_cum[index] + math.hypot(b[0] - a[0], b[1] - a[1]) * t
            if best is None or distance < best[0]:
                best = (distance, station)
        return best

    def in_corridor(self, x: float, z: float) -> bool:
        distance, station = self.project_street(x, z)
        return distance <= self.street_outer and self.street_start <= station <= self.street_end

    # -- lots -------------------------------------------------------------
    def _build_lots(self) -> None:
        seam = (self.lots_doc["seam_chunk"]["cx"], self.lots_doc["seam_chunk"]["cz"])
        self.seam_chunk = seam
        self.buildings = []
        self.facilities = []
        for chunk in self.lots_doc["chunks"]:
            if chunk["authored"]:
                continue
            coord = (chunk["cx"], chunk["cz"])
            if coord == seam:
                continue
            for lot in chunk["lots"]:
                self.buildings.append({
                    "id": f"v023/lot/{coord[0]},{coord[1]}/{lot['id']}",
                    "chunk": coord, "center": lot["center"], "size": lot["size"],
                    "yaw": lot["yaw_rad"],
                })
        for row in self.fixture["lots"]:
            coord = tuple(row["chunk"])
            if row.get("kind") == "building" and coord == seam:
                self.buildings.append({
                    "id": row["id"], "chunk": coord, "center": row["center"],
                    "size": row["size"], "yaw": row["yaw_rad"],
                })
            elif row.get("kind") == "facility":
                self.facilities.append({
                    "id": row["id"], "chunk": coord, "center": row["center"],
                    "size": row["size"], "yaw": row["yaw_rad"],
                    "kind": row.get("content") or "facility",
                })
        for parcel in self.fixture["massing"]["parcels"]:
            self.buildings.append({
                "id": parcel["id"], "chunk": tuple(parcel["chunk"]),
                "center": parcel["center"], "size": parcel["size"],
                "yaw": parcel["yaw_rad"],
            })
        self.buildings.sort(key=lambda lot: lot["id"])
        self.facilities.sort(key=lambda lot: lot["id"])

    # -- district contract ------------------------------------------------
    def _build_districts(self) -> None:
        districts = self.fixture["districts"]
        self.chunk_disposition = {}
        self.chunk_parcels = {}
        self.chunk_district = {}
        for row in districts["chunks"]:
            coord = tuple(row["chunk"])
            self.chunk_disposition[coord] = row["disposition"]
            self.chunk_parcels[coord] = row["parcels"]
            self.chunk_district[coord] = row["district"]
        self.parcels = {}
        for parcel in districts["parcels"]:
            self.parcels[parcel["id"]] = parcel
        self.voids = []
        for void in districts["reserved_voids"]:
            self.voids.append({
                "id": void["id"], "kind": void["kind"],
                "poly": [(p[0], p[1]) for p in void["polygon_xz"]],
                "bbox": bbox_of_poly([(p[0], p[1]) for p in void["polygon_xz"]]),
            })

    def generated_chunks(self):
        return sorted(
            (chunk["cx"], chunk["cz"])
            for chunk in self.lots_doc["chunks"]
            if not chunk["authored"]
        )

    def is_authored(self, coord) -> bool:
        for chunk in self.lots_doc["chunks"]:
            if (chunk["cx"], chunk["cz"]) == coord:
                return bool(chunk["authored"])
        return False


# ---------------------------------------------------------------------------
# census helpers
# ---------------------------------------------------------------------------


def lane_owner_flags(world: World, x: float, z: float):
    """Return (asphalt lanes, walk lanes) claiming a *street-level* ground point."""
    asphalt = set()
    walk = set()
    candidates = [
        (distance, seg, y)
        for distance, seg, y in world.lanes_within(x, z, 5.0)
        if abs(y) <= 0.5
    ]
    near_lanes = {seg["lane"] for distance, seg, _y in candidates if distance <= 2.0}
    for distance, seg, _y in candidates:
        half = seg["width"] * 0.5
        if distance <= half:
            asphalt.add(seg["lane"])
        elif distance <= half + CURB_WIDTH_M + WALK_WIDTH_M:
            # The ribbon builder suppresses a walk quad when another lane owns
            # the same 2 m occupancy cell.  A 2 m centreline distance is the
            # static approximation; junction stubs are the common case.
            others = near_lanes - {seg["lane"]}
            covered_by_other = any(
                d <= other["width"] * 0.5
                for d, other, _ in candidates
                if other["lane"] != seg["lane"]
            )
            if not others and not covered_by_other:
                walk.add(seg["lane"])
    return asphalt, walk


def classify_point(world: World, x: float, z: float, chunk_lots, chunk_facilities,
                   chunk_parcels, chunk_voids):
    flags = set()
    if world.in_corridor(x, z):
        flags.add("compiled_corridor")

    apron_hits = 0
    for lot, pad, footprint, apron, bbox in chunk_lots:
        if not (bbox[0] <= x <= bbox[2] and bbox[1] <= z <= bbox[3]):
            continue
        if not lot_contains(lot, x, z, pad):
            continue
        apron_hits += 1
        flags.add(footprint if lot_contains(lot, x, z, 0.0) else apron)

    facility_hits = 0
    for lot in chunk_facilities:
        if not lot_contains(lot, x, z, FACILITY_APRON_M):
            continue
        facility_hits += 1
        flags.add("facility_footprint" if lot_contains(lot, x, z, 0.0) else "facility_apron")

    if apron_hits > 1 or facility_hits > 1:
        flags.add("apron_overlap")

    asphalt, walk = lane_owner_flags(world, x, z)
    if asphalt:
        flags.add("lane_asphalt")
    if walk:
        flags.add("lane_walk")

    for void in chunk_voids:
        if void["bbox"][0] <= x <= void["bbox"][2] and void["bbox"][1] <= z <= void["bbox"][3]:
            if point_in_poly(x, z, void["poly"]):
                flags.add("named_recess")
                break

    for parcel in chunk_parcels:
        poly = parcel["polygon_xz"]
        bbox = parcel["bbox"]
        if bbox[0] <= x <= bbox[2] and bbox[1] <= z <= bbox[3]:
            if point_in_poly(x, z, poly):
                flags.add("plan_parcel_ground")
                break

    rendered = flags & RENDERED_OWNERS
    if not rendered:
        flags.add("residual_fallback")
    owner = next((name for name in OWNER_ORDER if name in flags), "residual_fallback")
    return owner, flags


# ---------------------------------------------------------------------------
# district walk manifests (plan section 5) and gate measurement (section 6)
# ---------------------------------------------------------------------------

WALK_DIR = ROOT / "captures/v027/walks"

# The v0.2.7 section 5 text is not committed to this checkout; these specs encode
# the five D1-D5 walks from the v0.2.6 district briefs plus the sequence and
# comparison vocabulary in the Wave 0 brief.  Every station is anchored to a
# committed plan edge or an explicitly named connector; a connector is never
# presented as a released surface.
WALK_SPECS = {
    "d1_sheung_wan_market_aisle": {
        "district": "sheung_wan",
        "title": "Collector frontage -> market aisle -> return collector",
        "proves": ["collector to tram frontage", "market aisle continuity", "return by another way"],
        "reference": {"image": "target_look/targetlook1.tiff", "kind": "high-angle market capture"},
        "comparison_targets": [
            {"target": "paving boundary", "where": "P2 aisle stations 3-5"},
        ],
        "capture_pitch": -12.0,
        "capture_mid": [-238.0, -66.0],
        "blocked_detail": [
            "P2 aisle paving has no material/UV boundary mesh in the fixture",
            "no market canopy or drainage section geometry",
            "aisle recipe is declared but not proven consumed",
        ],
        "segments": [
            {"edge": "hk026:edge:T1", "from": [-300.0, 36.0], "to": [-278.0, 36.0], "surface": "asphalt", "note": "tram/collector frontage"},
            {"connector": [[-278.0, 0.2, 36.0], [-278.0, 0.1, 0.0], [-268.0, 0.1, -57.0]], "surface": "sidewalk", "note": "frontage to R2 bend"},
            {"edge": "hk026:edge:R2", "from": [-268.0, -57.0], "to": [-191.0, -38.0], "surface": "asphalt", "note": "collector bend"},
            {"edge": "hk026:edge:P2", "from": [-191.0, -38.0], "to": [-278.0, -109.0], "surface": "sidewalk", "note": "market aisle, reverse direction"},
            {"connector": [[-278.0, 0.1, -109.0], [-268.0, 0.1, -57.0]], "surface": "sidewalk", "note": "aisle exit"},
            {"edge": "hk026:edge:R2", "from": [-268.0, -57.0], "to": [-152.0, -9.0], "surface": "asphalt", "note": "return collector"},
        ],
    },
    "d2_central_hotel_bend": {
        "district": "central",
        "title": "Hero block -> hotel bend -> service lane -> R2",
        "proves": ["hero exit into hotel street", "hotel bend", "service door/lane", "return to R2"],
        "reference": {"image": "target.tiff", "kind": "axial hotel street capture"},
        "comparison_targets": [
            {"target": "canopy drainage", "where": "hotel bend stations"},
            {"target": "hotel glass vs stone plinth", "where": "hotel frontage stations"},
            {"target": "service asphalt", "where": "service connector stations"},
        ],
        "capture_pitch": -8.0,
        "capture_mid": [-12.0, 55.0],
        "blocked_detail": [
            "hotel glass and stone plinth materials are not in the fixture",
            "no canopy/drainage section geometry",
            "the service lane is a provisional connector, not a plan edge",
            "hotel recipe is declared but not proven consumed",
        ],
        "segments": [
            {"connector": [[-120.0, 0.1, -12.0], [-128.0, 0.1, -12.0]], "surface": "sidewalk", "note": "hero edge to R2"},
            {"edge": "hk026:edge:R2", "from": [-128.0, -12.0], "to": [-12.0, 55.0], "surface": "asphalt", "note": "hotel bend"},
            {"connector": [[-12.0, 0.1, 55.0], [-12.0, 0.1, 95.0], [66.0, 0.1, 95.0], [66.0, 0.1, 30.0]], "surface": "service_asphalt", "note": "provisional service lane; not a plan edge"},
            {"edge": "hk026:edge:R2", "from": [66.0, 30.0], "to": [130.0, -5.0], "surface": "asphalt", "note": "return to R2"},
        ],
    },
    "d3_admiralty_arcade_deck": {
        "district": "admiralty",
        "title": "U1 deck -> P1 arcade -> X1 asphalt / soffit crossing",
        "proves": ["upper deck", "stacked arcade below deck", "lower X1 crossing", "sidewalk level change"],
        "reference": {"image": "target_look/targetlook2.tiff", "kind": "shaded-to-sunlit crossing capture"},
        "comparison_targets": [
            {"target": "asphalt vs deck soffit vs sidewalk", "where": "X1 station below U1 at 236,96"},
        ],
        "capture_pitch": -6.0,
        "capture_mid": [236.0, 96.0],
        "blocked_detail": [
            "no U1 deck soffit mesh or material",
            "no P1 arcade ceiling/sidewalk section",
            "no X1 sidewalk/curb section at the stacked crossing",
            "arcade recipe is declared but not proven consumed",
        ],
        "segments": [
            {"edge": "hk026:edge:u1_ramp_west", "from": [40.0, 200.0], "to": [148.0, 151.0], "surface": "deck_ramp", "note": "ascend to deck"},
            {"edge": "hk026:edge:U1", "from": [148.0, 151.0], "to": [236.0, 96.0], "surface": "deck", "note": "upper deck over X1"},
            {"edge": "hk026:edge:P1", "from": [236.0, 96.0], "to": [281.0, 136.0], "surface": "arcade", "note": "arcade 7.0 m below deck"},
            {"edge": "hk026:edge:p1_stair_east", "from": [281.0, 136.0], "to": [300.0, 158.0], "surface": "stair", "note": "arcade to street"},
            {"connector": [[300.0, 0.1, 158.0], [281.0, 0.1, 136.0]], "surface": "sidewalk", "note": "street return"},
            {"edge": "hk026:edge:x1_freight", "from": [281.0, 136.0], "to": [148.0, 151.0], "surface": "asphalt", "note": "lower X1 crossing, reverse direction"},
        ],
    },
    "d4_wan_chai_curved_approach": {
        "district": "wan_chai",
        "title": "Curved R2 approach -> under U1 -> R5 valley",
        "proves": ["curved approach", "car stays on asphalt", "cross under U1", "long tower valley"],
        "reference": {"image": "target_look/targetlook3.tiff", "kind": "oblique guideway capture"},
        "comparison_targets": [
            {"target": "service asphalt", "where": "R5 lower service stations"},
            {"target": "valley framing", "where": "R5 688,32 to 688,108"},
        ],
        "capture_pitch": -5.0,
        "capture_mid": [610.0, -34.0],
        "blocked_detail": [
            "no tower sections to measure valley framing",
            "R5 service asphalt has no separate owner/material from the arterial",
            "no named vista polygon to excuse the valley opening",
            "curved-approach recipe is declared but not proven consumed",
        ],
        "segments": [
            {"edge": "hk026:edge:R2", "from": [436.0, -29.0], "to": [610.0, -34.0], "surface": "asphalt", "note": "curved approach west"},
            {"edge": "hk026:edge:R2", "from": [610.0, -34.0], "to": [833.0, 21.0], "surface": "asphalt", "note": "curved approach east"},
            {"connector": [[833.0, 0.1, 21.0], [760.0, 0.1, 44.0], [688.0, 0.1, 32.0]], "surface": "service_asphalt", "note": "provisional service link"},
            {"edge": "hk026:edge:R5", "from": [688.0, 32.0], "to": [688.0, 108.0], "surface": "service_asphalt", "note": "valley service road"},
        ],
    },
    "d5_mid_levels_hillside_stair": {
        "district": "mid_levels",
        "title": "P3 hillside stair -> upper terrace -> R4 ridge return",
        "proves": ["uphill entrance", "different exit elevation", "long return grade", "circular landmark reappears"],
        "reference": {"image": "target_look/targetlook4.tiff", "kind": "backlit low-angle capture"},
        "comparison_targets": [
            {"target": "retaining-wall joints and gutters", "where": "P3 stair and R4 ridge stations"},
        ],
        "capture_pitch": -10.0,
        "capture_mid": [-2.0, 269.0],
        "blocked_detail": [
            "no retaining-wall joint or gutter section mesh",
            "the upper terrace link is a provisional connector",
            "P3 stair and R4 terrace recipes are declared but not proven consumed",
        ],
        "segments": [
            {"edge": "hk026:edge:P3", "from": [32.0, 224.0], "to": [-39.0, 326.0], "surface": "stair", "note": "hillside stair"},
            {"connector": [[-39.0, 6.0, 326.0], [-120.0, 5.2, 310.0], [-187.0, 4.6, 293.0]], "surface": "terrace", "note": "provisional terrace link"},
            {"edge": "hk026:edge:R4", "from": [-187.0, 293.0], "to": [-216.0, 438.0], "surface": "terrace_asphalt", "note": "ridge return grade"},
        ],
    },
}

DATA_REQUIREMENTS = {
    "surface_ownership": "district parcels name recipes and doors, but no per-cell rendered owner, material or UV for walk cells",
    "section_meshes": "no canopy, soffit, retaining-wall section or joint geometry is exported by the v0.2.6 fixture",
    "recipe_consumption": "parcel.recipe strings exist, but there is no executed-recipe or baked-material ledger to prove consumption",
    "pick_overlay": "GPU-only pick/overlay probe is absent on this host",
    "named_vista": "no named vista polygons exist in v024_world_fixture; frontage exclusions cannot be separated from generic voids",
}



def verify_source_constants() -> list:
    checks = []
    for name, relative, pattern in SOURCE_CONSTANT_CHECKS:
        path = ROOT / relative
        body = path.read_text(encoding="utf-8", errors="replace")
        ok = re.search(pattern, body) is not None
        checks.append({
            "id": f"source-constant:{name}",
            "status": "pass" if ok else "fail",
            "detail": relative,
        })
    return checks


def verify_plan_sampler(world: World):
    """Prove the 4 m sampler reproduces the committed sampled_stations table."""
    table = world.fixture["sampled_stations"]
    rows = table["rows"]
    by_edge = defaultdict(dict)
    for row in rows:
        by_edge[row[0]][round(row[5], 2)] = (row[6], row[7], row[8])
    matched = 0
    max_delta = 0.0
    for edge in world.spines["edges"]:
        committed = by_edge.get(edge["id"], {})
        for station, x, y, z in sample_edge(edge, 4.0):
            key = round(station, 2)
            if key not in committed:
                # Accept the nearest committed station within one step.
                if not committed:
                    continue
                key = min(committed, key=lambda item: abs(item - station))
                if abs(key - station) > 0.01:
                    continue
            cx, cy, cz = committed[key]
            max_delta = max(max_delta, math.sqrt((x - cx) ** 2 + (y - cy) ** 2 + (z - cz) ** 2))
            matched += 1
    ok = len(rows) == EXPECTED_PLAN_STATIONS_4M and len(world.spines["edges"]) == EXPECTED_PLAN_EDGES and max_delta <= 0.01
    return {
        "id": "plan-sampler-4m",
        "status": "pass" if ok else "fail",
        "detail": f"{matched} matched rows, {len(rows)} committed, max delta {max_delta:.4f} m",
    }


def measure_chunks(world: World):
    rows = []
    totals = Counter()
    totals_by_disposition = defaultdict(Counter)
    totals_by_district = defaultdict(Counter)
    district_chunks = Counter()
    conflicts = Counter()
    conflict_rows = []
    building_by_chunk = defaultdict(list)
    for lot in world.buildings:
        building_by_chunk[lot["chunk"]].append(lot)
    facility_by_chunk = defaultdict(list)
    for lot in world.facilities:
        facility_by_chunk[lot["chunk"]].append(lot)

    for coord in world.generated_chunks():
        cx, cz = coord
        chunk_lots = [
            (lot, BUILDING_APRON_M, "building_footprint", "parcel_apron", lot_bbox(lot, BUILDING_APRON_M))
            for lot in building_by_chunk.get(coord, [])
        ]
        facilities = facility_by_chunk.get(coord, [])
        chunk_parcels = []
        for parcel_id in world.chunk_parcels.get(coord, []):
            parcel = world.parcels.get(parcel_id)
            if parcel is not None:
                polys = [(p[0], p[1]) for p in parcel["polygon_xz"]]
                parcel = dict(parcel)
                parcel["bbox"] = bbox_of_poly(polys)
                parcel["polygon_xz"] = polys
                chunk_parcels.append(parcel)
        chunk_voids = []
        for void in world.voids:
            bbox = void["bbox"]
            if bbox[2] >= cx * CHUNK_M and bbox[0] <= (cx + 1) * CHUNK_M \
                    and bbox[3] >= cz * CHUNK_M and bbox[1] <= (cz + 1) * CHUNK_M:
                chunk_voids.append(void)

        area = Counter()
        duplicate_cells = Counter()
        for zi in range(128):
            z = cz * CHUNK_M + zi + 0.5
            for xi in range(128):
                x = cx * CHUNK_M + xi + 0.5
                # The 1 m cell is attributed to the topmost rendered owner.
                owner, flags = classify_point(
                    world, x, z, chunk_lots, facilities, chunk_parcels, chunk_voids
                )
                area[owner] += 1
                if len(flags & {"parcel_apron", "building_footprint"}) and "lane_asphalt" in flags:
                    duplicate_cells["apron over lane asphalt"] += 1
                if len(flags & {"facility_apron", "facility_footprint"}) and "lane_asphalt" in flags:
                    duplicate_cells["facility apron over lane asphalt"] += 1
                apron_count = len(flags & {"parcel_apron", "building_footprint"})
                if "apron_overlap" in flags:
                    duplicate_cells["apron over apron"] += 1
                if "compiled_corridor" in flags and "lane_asphalt" in flags:
                    duplicate_cells["compiled corridor over generated lane"] += 1
                if len(flags & {"parcel_apron", "building_footprint"}) and "compiled_corridor" in flags:
                    duplicate_cells["apron over compiled corridor"] += 1

        total = 128 * 128
        owner_pct = {name: pct(area[name], total) for name in OWNER_ORDER}
        rendered = sum(area[name] for name in RENDERED_OWNERS)
        contract_only = sum(area[name] for name in CONTRACT_ONLY_OWNERS)
        fallback_total = area["residual_fallback"] + contract_only
        dominant = max(OWNER_ORDER, key=lambda name: (area[name], -OWNER_ORDER.index(name)))
        disposition = world.chunk_disposition.get(coord, "unknown")
        rows.append({
            "chunk": [cx, cz],
            "district": world.chunk_district.get(coord, "unknown"),
            "disposition": disposition,
            "rendered_pct": pct(rendered, total),
            "contract_only_pct": pct(contract_only, total),
            "fallback_pct": pct(fallback_total, total),
            "residual_fallback_pct": owner_pct["residual_fallback"],
            "dominant_owner": dominant,
            "owner_pct": owner_pct,
            "duplicate_m2": dict(sorted(duplicate_cells.items())),
        })
        totals.update(area)
        totals_by_disposition[disposition].update(area)
        totals_by_district[world.chunk_district.get(coord, "unknown")].update(area)
        district_chunks[world.chunk_district.get(coord, "unknown")] += 1
        for pair, cells in duplicate_cells.items():
            conflicts[pair] += cells
        if duplicate_cells:
            conflict_rows.append({
                "chunk": [cx, cz], "district": world.chunk_district.get(coord, "unknown"),
                "duplicate_m2": dict(sorted(duplicate_cells.items())),
            })

    total_cells = 128 * 128 * len(rows)
    fallback_values = sorted(row["fallback_pct"] for row in rows)
    by_district = {}
    for name in sorted(totals_by_district):
        cells = 128 * 128 * district_chunks[name]
        district_totals = totals_by_district[name]
        by_district[name] = {
            "chunks": district_chunks[name],
            "rendered_pct": pct(sum(district_totals[owner] for owner in RENDERED_OWNERS), cells),
            "fallback_pct": pct(
                district_totals["residual_fallback"] + sum(district_totals[owner] for owner in CONTRACT_ONLY_OWNERS),
                cells,
            ),
        }
    summary = {
        "generated_chunks": len(rows),
        "cells_per_chunk": 128 * 128,
        "total_cells": total_cells,
        "owner_area_m2": {name: totals[name] for name in OWNER_ORDER},
        "owner_pct": {name: pct(totals[name], total_cells) for name in OWNER_ORDER},
        "rendered_pct": pct(sum(totals[name] for name in RENDERED_OWNERS), total_cells),
        "contract_only_pct": pct(sum(totals[name] for name in CONTRACT_ONLY_OWNERS), total_cells),
        "fallback_pct": pct(totals["residual_fallback"] + sum(totals[name] for name in CONTRACT_ONLY_OWNERS), total_cells),
        "residual_fallback_pct": pct(totals["residual_fallback"], total_cells),
        "fallback_pct_min": fallback_values[0],
        "fallback_pct_median": fallback_values[len(fallback_values) // 2],
        "fallback_pct_max": fallback_values[-1],
        "chunks_fallback_over_60pct": sum(1 for value in fallback_values if value > 60.0),
        "by_district": by_district,
        "by_disposition": {
            disposition: {
                "chunks": sum(1 for row in rows if row["disposition"] == disposition),
                "rendered_pct": pct(
                    sum(values[name] for name in RENDERED_OWNERS),
                    128 * 128 * max(1, sum(1 for row in rows if row["disposition"] == disposition)),
                ),
                "fallback_pct": pct(
                    values["residual_fallback"] + sum(values[name] for name in CONTRACT_ONLY_OWNERS),
                    128 * 128 * max(1, sum(1 for row in rows if row["disposition"] == disposition)),
                ),
                "owner_pct": {name: pct(values[name], 128 * 128 * max(1, sum(1 for row in rows if row["disposition"] == disposition))) for name in OWNER_ORDER},
            }
            for disposition, values in sorted(totals_by_disposition.items())
        },
    }
    return rows, summary, dict(conflicts), conflict_rows


def lot_corners(lot):
    hx, hz = lot["size"][0] * 0.5, lot["size"][1] * 0.5
    cos, sin = math.cos(lot["yaw"]), math.sin(lot["yaw"])
    out = []
    for lx, lz in ((-hx, -hz), (hx, -hz), (hx, hz), (-hx, hz)):
        out.append((
            lot["center"][0] + lx * cos - lz * sin,
            lot["center"][1] + lx * sin + lz * cos,
        ))
    return out


def reproduce_fixture_lane_conflicts(world: World):
    """Re-run `district_plan::audit_lane_conflicts` exactly.

    That audit uses lane node endpoints (a straight chord), the lane half width,
    the 5x5 footprint samples and the base generated lots only.
    """
    chords = []
    for lane in world.metamap["lanes"]:
        if lane["lane_kind"] == "junction":
            continue
        a = world.nodes[lane["from_node"]]["pos"]
        b = world.nodes[lane["to_node"]]["pos"]
        chords.append((lane["id"], a[0], a[2], b[0], b[2], lane["width_m"] * 0.5))
    conflicts = 0
    for chunk in world.lots_doc["chunks"]:
        if chunk["authored"]:
            continue
        coord = (chunk["cx"], chunk["cz"])
        for raw in chunk["lots"]:
            lot = {"center": raw["center"], "size": raw["size"], "yaw": raw["yaw_rad"]}
            corners = lot_corners(lot)
            min_x = min(c[0] for c in corners)
            max_x = max(c[0] for c in corners)
            min_z = min(c[1] for c in corners)
            max_z = max(c[1] for c in corners)
            for _lane_id, x0, z0, x1, z1, half in chords:
                if max_x < min(x0, x1) - half or min_x > max(x0, x1) + half:
                    continue
                if max_z < min(z0, z1) - half or min_z > max(z0, z1) + half:
                    continue
                hit = False
                for i in range(5):
                    for j in range(5):
                        u = (i + 0.5) / 5.0
                        v = (j + 0.5) / 5.0
                        px = corners[0][0] + (corners[1][0] - corners[0][0]) * u + (corners[3][0] - corners[0][0]) * v
                        pz = corners[0][1] + (corners[1][1] - corners[0][1]) * u + (corners[3][1] - corners[0][1]) * v
                        distance, _t = point_segment(px, pz, x0, z0, x1, z1)
                        if distance < half:
                            hit = True
                            break
                    if hit:
                        break
                if hit:
                    conflicts += 1
                    break
    return conflicts


def measure_lot_lane_conflicts(world: World):
    """Count lots whose footprint (and apron) is claimed by a lane asphalt."""
    footprint_lots = 0
    apron_lots = 0
    for lot in world.buildings:
        bbox = lot_bbox(lot, BUILDING_APRON_M)
        footprint_hit = False
        apron_hit = False
        step = 2.0
        x = bbox[0]
        while x <= bbox[2] and not apron_hit:
            z = bbox[1]
            while z <= bbox[3]:
                if lot_contains(lot, x, z, BUILDING_APRON_M):
                    asphalt, _walk = lane_owner_flags(world, x, z)
                    if asphalt:
                        apron_hit = True
                        if lot_contains(lot, x, z, 0.0):
                            footprint_hit = True
                        break
                z += step
            x += step
        footprint_lots += 1 if footprint_hit else 0
        apron_lots += 1 if apron_hit else 0
    return {
        "building_lots": len(world.buildings),
        "footprint_over_lane_lots": footprint_lots,
        "apron_over_lane_lots": apron_lots,
        "fixture_recorded_lane_conflicts": len(world.fixture["audit"]["lane_conflicts"]),
        "fixture_audit_reproduced": reproduce_fixture_lane_conflicts(world),
    }


def measure_walkable(world: World):
    """1 m station/lateral samples across released street sections."""
    stats = Counter()
    threshold = Counter()
    junction_gaps = Counter()

    # Reproduce the ribbon builder's 2 m XZ occupancy for walk suppression.
    occupancy = defaultdict(list)
    for index, seg in enumerate(world.segments):
        length = math.hypot(seg["x1"] - seg["x0"], seg["z1"] - seg["z0"])
        steps = max(1, math.ceil(length / 2.0))
        for step in range(steps + 1):
            t = step / steps
            x = seg["x0"] + (seg["x1"] - seg["x0"]) * t
            z = seg["z0"] + (seg["z1"] - seg["z0"]) * t
            occupancy[(math.floor(x / 2.0), math.floor(z / 2.0))].append(seg["lane"])

    building_by_chunk = defaultdict(list)
    for lot in world.buildings:
        building_by_chunk[lot["chunk"]].append(lot)
    facility_by_chunk = defaultdict(list)
    for lot in world.facilities:
        facility_by_chunk[lot["chunk"]].append(lot)

    for seg in world.segments:
        if seg["kind"] == "junction":
            continue
        if abs(seg["y0"]) > 0.5 or abs(seg["y1"]) > 0.5:
            continue
        coord = (math.floor(((seg["x0"] + seg["x1"]) * 0.5) / CHUNK_M),
                 math.floor(((seg["z0"] + seg["z1"]) * 0.5) / CHUNK_M))
        if coord not in world.chunk_disposition:
            continue
        if world.is_authored(coord):
            continue
        chunk_lots = [
            (lot, BUILDING_APRON_M, "building_footprint", "parcel_apron", lot_bbox(lot, BUILDING_APRON_M))
            for lot in building_by_chunk.get(coord, [])
        ]
        facilities = facility_by_chunk.get(coord, [])
        chunk_parcels = []
        for parcel_id in world.chunk_parcels.get(coord, []):
            parcel = world.parcels.get(parcel_id)
            if parcel is not None:
                polys = [(p[0], p[1]) for p in parcel["polygon_xz"]]
                parcel = dict(parcel)
                parcel["bbox"] = bbox_of_poly(polys)
                parcel["polygon_xz"] = polys
                chunk_parcels.append(parcel)
        chunk_voids = []
        for void in world.voids:
            bbox = void["bbox"]
            if bbox[2] >= coord[0] * CHUNK_M and bbox[0] <= (coord[0] + 1) * CHUNK_M \
                    and bbox[3] >= coord[1] * CHUNK_M and bbox[1] <= (coord[1] + 1) * CHUNK_M:
                chunk_voids.append(void)

        half = seg["width"] * 0.5
        length = math.hypot(seg["x1"] - seg["x0"], seg["z1"] - seg["z0"])
        steps = max(1, int(math.ceil(length)))
        if length < 0.05:
            continue
        dirx, dirz = (seg["x1"] - seg["x0"]) / length, (seg["z1"] - seg["z0"]) / length
        nx, nz = -dirz, dirx
        for step in range(steps + 1):
            t = step / steps
            x = seg["x0"] + (seg["x1"] - seg["x0"]) * t
            z = seg["z0"] + (seg["z1"] - seg["z0"]) * t
            # Carriageway sample: centreline plus one 1 m offset each side.
            for lateral in (-half * 0.5, 0.0, half * 0.5):
                sx, sz = x + nx * lateral, z + nz * lateral
                owner, _ = classify_point(world, sx, sz, chunk_lots, facilities, chunk_parcels, chunk_voids)
                stats["carriageway"] += 1
                if owner in ("lane_asphalt", "compiled_corridor"):
                    stats["carriageway_covered"] += 1
                else:
                    stats["carriageway_uncovered"] += 1
            # Walk band samples: 1 m centres across the 2.4 m footpath.
            for side in (-1.0, 1.0):
                for walk_offset in (0.5, 1.5):
                    lateral = side * (half + CURB_WIDTH_M + walk_offset)
                    sx, sz = x + nx * lateral, z + nz * lateral
                    cell = (math.floor(sx / 2.0), math.floor(sz / 2.0))
                    suppressed = any(other != seg["lane"] for other in occupancy.get(cell, ()))
                    stats["walk_band"] += 1
                    if suppressed:
                        stats["walk_suppressed"] += 1
                        junction_gaps[coord] += 1
                        continue
                    owner, _ = classify_point(world, sx, sz, chunk_lots, facilities, chunk_parcels, chunk_voids)
                    if owner in ("lane_walk", "compiled_corridor"):
                        stats["walk_rendered"] += 1
                    elif owner in ("parcel_apron", "building_footprint", "facility_apron", "facility_footprint"):
                        stats["walk_parcel"] += 1
                    elif owner == "lane_asphalt":
                        stats["walk_other_carriageway"] += 1
                    else:
                        stats["walk_fallback"] += 1
            # Frontage threshold: 1 m outside the outer walk edge.
            for side in (-1.0, 1.0):
                lateral = side * (half + CURB_WIDTH_M + WALK_WIDTH_M + 1.0)
                sx, sz = x + nx * lateral, z + nz * lateral
                owner, _ = classify_point(world, sx, sz, chunk_lots, facilities, chunk_parcels, chunk_voids)
                threshold["samples"] += 1
                if owner in ("parcel_apron", "building_footprint"):
                    threshold["parcel"] += 1
                elif owner in ("facility_apron", "facility_footprint"):
                    threshold["facility"] += 1
                elif owner in ("named_recess", "plan_parcel_ground"):
                    threshold["contract_only"] += 1
                elif owner == "lane_walk":
                    threshold["parallel_walk"] += 1
                elif owner == "lane_asphalt":
                    threshold["parallel_road"] += 1
                else:
                    threshold["fallback"] += 1

    walkable = {
        "carriageway_samples": stats["carriageway"],
        "carriageway_covered_pct": pct(stats["carriageway_covered"], stats["carriageway"]),
        "walk_band_samples": stats["walk_band"],
        "walk_rendered_pct": pct(stats["walk_rendered"], stats["walk_band"]),
        "walk_suppressed_pct": pct(stats["walk_suppressed"], stats["walk_band"]),
        "walk_on_parcel_pct": pct(stats["walk_parcel"], stats["walk_band"]),
        "walk_on_other_carriageway_pct": pct(stats["walk_other_carriageway"], stats["walk_band"]),
        "walk_fallback_pct": pct(stats["walk_fallback"], stats["walk_band"]),
        "walk_section_fallback_pct": pct(
            stats["walk_fallback"],
            stats["walk_rendered"] + stats["walk_parcel"] + stats["walk_other_carriageway"] + stats["walk_fallback"],
        ),
        "junction_walk_gap_chunks": len(junction_gaps),
        "frontage_band_samples": threshold["samples"],
        "frontage_band_parcel_pct": pct(threshold["parcel"], threshold["samples"]),
        "frontage_band_facility_pct": pct(threshold["facility"], threshold["samples"]),
        "frontage_band_contract_only_pct": pct(threshold["contract_only"], threshold["samples"]),
        "frontage_band_parallel_walk_pct": pct(threshold["parallel_walk"], threshold["samples"]),
        "frontage_band_parallel_road_pct": pct(threshold["parallel_road"], threshold["samples"]),
        "frontage_band_fallback_pct": pct(threshold["fallback"], threshold["samples"]),
        "frontage_band_land_samples": (
            threshold["parcel"] + threshold["facility"] + threshold["contract_only"] + threshold["fallback"]
        ),
        "frontage_band_unowned_of_land_pct": pct(
            threshold["fallback"],
            threshold["parcel"] + threshold["facility"] + threshold["contract_only"] + threshold["fallback"],
        ),
        "frontage_band_combined_fallback_pct": pct(
            threshold["fallback"] + threshold["contract_only"], threshold["samples"]
        ),
    }
    gap_rows = [
        {"chunk": list(coord), "suppressed_walk_samples": count}
        for coord, count in sorted(junction_gaps.items())
    ]
    return walkable, gap_rows


def measure_frontage(world: World):
    rows = world.fixture["frontage"]
    total_buildable = sum(row["buildable_frontage_m"] for row in rows)
    total_covered = sum(row["covered_frontage_m"] for row in rows)
    buildable_rows = [row for row in rows if row["buildable_frontage_m"] > 0]
    district = {}
    for name in sorted({row["district"] for row in rows}):
        chunk_rows = [row for row in rows if row["district"] == name]
        buildable = sum(row["buildable_frontage_m"] for row in chunk_rows)
        covered = sum(row["covered_frontage_m"] for row in chunk_rows)
        district[name] = {
            "chunks": len(chunk_rows),
            "buildable_frontage_m": round(buildable, 2),
            "covered_frontage_m": round(covered, 2),
            "served_pct": pct(covered, buildable),
            "longest_blank_m": max(row["longest_blank_m"] for row in chunk_rows),
            "chunks_blank_over_25m": sum(1 for row in chunk_rows if row["longest_blank_m"] > 25.0),
        }
    top = sorted(rows, key=lambda row: (-row["longest_blank_m"], row["chunk"]))
    return {
        "chunks": len(rows),
        "chunks_with_buildable_frontage": len(buildable_rows),
        "chunks_without_buildable_frontage": len(rows) - len(buildable_rows),
        "buildable_frontage_m": round(total_buildable, 2),
        "covered_frontage_m": round(total_covered, 2),
        "served_pct": pct(total_covered, total_buildable),
        "longest_blank_m": max(row["longest_blank_m"] for row in rows),
        "chunks_blank_over_25m": sum(1 for row in rows if row["longest_blank_m"] > 25.0),
        "by_district": district,
        "top_blank": [
            {
                "chunk": row["chunk"], "district": row["district"],
                "longest_blank_m": row["longest_blank_m"], "blank_runs": row["blank_runs"],
                "served_pct": row["covered_pct"], "entrances": row["entrances"],
                "excluded_reasons": row["excluded_reasons"],
            }
            for row in top[:10]
        ],
    }


def edge_controls(edge):
    return [(p[0], p[1], p[2]) for p in edge["controls_x_y_z_m"]]


def edge_point_at(edge, station_m: float):
    """Interpolate a plan edge at a cumulative horizontal station."""
    controls = edge_controls(edge)
    remaining = max(0.0, station_m)
    for a, b in zip(controls, controls[1:]):
        dx, dz = b[0] - a[0], b[2] - a[2]
        horizontal = math.hypot(dx, dz)
        if horizontal < 1e-9:
            continue
        if remaining <= horizontal:
            t = remaining / horizontal
            return (a[0] + dx * t, a[1] + (b[1] - a[1]) * t, a[2] + dz * t)
        remaining -= horizontal
    return controls[-1]


def edge_length(edge) -> float:
    controls = edge_controls(edge)
    return sum(math.hypot(b[0] - a[0], b[2] - a[2]) for a, b in zip(controls, controls[1:]))


def sample_edge(edge, step_m: float):
    """Sample a plan edge at global stations plus every control-point station.

    The committed `sampled_stations` table keeps both the 4 m grid and the
    control points (so a bend never disappears); reproduce that union exactly.
    """
    controls = edge_controls(edge)
    stations = [0.0]
    cumulative = 0.0
    for a, b in zip(controls, controls[1:]):
        cumulative += math.hypot(b[0] - a[0], b[2] - a[2])
        stations.append(cumulative)
    length = cumulative
    station = step_m
    while station < length - 1e-9:
        stations.append(station)
        station += step_m
    stations.append(length)
    stations = sorted(set(round(value, 6) for value in stations))
    return [(station, *edge_point_at(edge, station)) for station in stations]


def measure_road_agreement(world: World):
    rows = []
    all_distances = []
    road_distances = []
    road_within_corridor = 0
    level_mismatches = 0
    road_edges = []
    for edge in world.spines["edges"]:
        samples = sample_edge(edge, 2.0)
        records = []
        lane_ids = Counter()
        street_names = Counter()
        occupancy = []
        for station, x, y, z in samples:
            nearest = world.nearest_lane(x, z, 60.0)
            if nearest is None:
                continue
            distance, seg, lane_y = nearest
            records.append((distance, lane_y, y))
            all_distances.append(distance)
            lane_ids[seg["lane"]] += 1
            street_names[seg["street"]] += 1
            inside = world.lanes_within(x, z, edge["width_m"] * 0.5)
            lane_set = {seg["lane"] for _d, seg, _y in inside}
            occupancy.append((len(lane_set), sum(seg["width"] for _d, seg, _y in inside)))
        distances = sorted(record[0] for record in records)
        count = len(distances)
        def q(frac):
            return round(distances[min(count - 1, int(frac * (count - 1)))], 2) if count else None
        row = {
            "edge_id": edge["id"],
            "mode": edge["mode"],
            "level": edge["level"],
            "width_m": edge["width_m"],
            "stations": count,
            "nearest_lane_p50_m": q(0.50),
            "nearest_lane_p95_m": q(0.95),
            "nearest_lane_max_m": round(distances[-1], 2) if count else None,
            "within_2m_pct": pct(sum(1 for d in distances if d <= 2.0), count),
            "within_5m_pct": pct(sum(1 for d in distances if d <= 5.0), count),
            "within_plan_half_width_pct": pct(
                sum(1 for distance, _lane_y, _plan_y in records if distance <= edge["width_m"] * 0.5),
                count,
            ),
            "level_mismatch_samples": sum(
                1 for _d, lane_y, plan_y in records if abs(lane_y - plan_y) > 1.0
            ),
            "top_lanes": [{"lane_id": lane, "street": world.lane_meta[lane]["street_name"]}
                          for lane, _ in lane_ids.most_common(3)],
            "top_streets": [name for name, _ in street_names.most_common(3)],
            "median_lanes_in_plan_width": round(
                sorted(item[0] for item in occupancy)[len(occupancy) // 2], 1
            ) if occupancy else 0,
            "median_released_width_in_plan_m": round(
                sorted(item[1] for item in occupancy)[len(occupancy) // 2], 2
            ) if occupancy else 0.0,
        }
        level_mismatches += row["level_mismatch_samples"]
        rows.append(row)
        if edge["mode"] in ("road", "tram"):
            road_edges.append(row)
            for distance, _lane_y, _plan_y in records:
                road_distances.append(distance)
                if distance <= edge["width_m"] * 0.5:
                    road_within_corridor += 1

    # Minimap roads: the same lane polylines minus junction stubs.
    minimap_lanes = [lane for lane in world.metamap["lanes"] if lane["lane_kind"] != "junction"]
    minimap_distances = []
    for edge in world.spines["edges"]:
        for station, x, y, z in sample_edge(edge, 4.0):
            nearest = world.nearest_lane(x, z, 60.0, exclude_junction=True)
            minimap_distances.append(nearest[0] if nearest is not None else 999.0)
    minimap_distances.sort()
    minimap_count = len(minimap_distances)
    minimap_p95 = round(minimap_distances[int(0.95 * (minimap_count - 1))], 2)

    # Ribbon runs: the Rust test pins 778 runs after hero-corridor clipping.
    runs = 0
    for lane in world.metamap["lanes"]:
        points = world.lane_points(lane)
        sampled = []
        for a, b in zip(points, points[1:]):
            length = math.hypot(a[0] - b[0], a[2] - b[2])
            steps = max(1, int(math.ceil(length / 2.0)))
            for index in range(steps + 1):
                t = index / steps
                point = (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t,
                         a[2] + (b[2] - a[2]) * t)
                if not sampled or math.dist(sampled[-1], point) > 0.05:
                    sampled.append(point)
        run = []
        for point in sampled:
            if world.in_corridor(point[0], point[2]):
                if len(run) >= 2 and not all(
                    math.dist(a, b) < 0.25 for a, b in zip(run, run[1:])
                ):
                    runs += 1
                run = []
            else:
                run.append(point)
        if len(run) >= 2 and not all(math.dist(a, b) < 0.25 for a, b in zip(run, run[1:])):
            runs += 1

    total_lanes = len(world.metamap["lanes"])
    junction_lanes = sum(1 for lane in world.metamap["lanes"] if lane["lane_kind"] == "junction")
    return {
        "plan_edges": len(rows),
        "plan_stations_2m": sum(row["stations"] for row in rows),
        "nearest_lane_p50_m": round(sorted(all_distances)[len(all_distances) // 2], 2),
        "nearest_lane_p95_m": round(sorted(all_distances)[int(0.95 * (len(all_distances) - 1))], 2),
        "nearest_lane_max_m": round(max(all_distances), 2),
        "level_mismatch_samples": level_mismatches,
        "road_station_samples": len(road_distances),
        "road_station_nearest_lane_p50_m": round(sorted(road_distances)[len(road_distances) // 2], 2),
        "road_station_nearest_lane_p95_m": round(sorted(road_distances)[int(0.95 * (len(road_distances) - 1))], 2),
        "road_station_within_plan_corridor_pct": pct(road_within_corridor, len(road_distances)),
        "road_edges": len(road_edges),
        "road_edges_within_2m_pct": pct(
            sum(1 for row in road_edges if row["within_2m_pct"] >= 99.0), len(road_edges)
        ),
        "released_network": {
            "metamap_lanes": total_lanes,
            "junction_stubs": junction_lanes,
            "minimap_roads_lane_derived": len(minimap_lanes),
            "minimap_compiled_route_overlays": len(world.fixture.get("routes", [])),
            "minimap_roads_runtime_total": len(minimap_lanes) + len(world.fixture.get("routes", [])),
            "ribbon_runs_after_corridor_clip": runs,
            "expected_ribbon_runs": EXPECTED_ROAD_LANE_RUNS,
        },
        "minimap_join": {
            "sampled_stations": minimap_count,
            "nearest_minimap_road_p95_m": minimap_p95,
            "nearest_minimap_road_max_m": round(max(minimap_distances), 2),
            "centerline_source": "same metamap lane polylines minus junction stubs, plus 2 compiled route overlays",
            "lane_width_median_m": round(sorted(lane["width_m"] for lane in minimap_lanes)[len(minimap_lanes) // 2], 2),
            "minimap_band_width_median_m": round(
                2.0 * sorted(lane["width_m"] for lane in minimap_lanes)[len(minimap_lanes) // 2], 2
            ),
            "rendered_ribbon_width_median_m": round(
                sorted(lane["width_m"] for lane in minimap_lanes)[len(minimap_lanes) // 2], 2
            ),
            "rendered_section_median_m": round(
                sorted(lane["width_m"] for lane in minimap_lanes)[len(minimap_lanes) // 2]
                + 2.0 * (CURB_WIDTH_M + WALK_WIDTH_M), 2
            ),
        },
        "edge_rows": rows,
    }


def measure_ports(world: World):
    edges = {edge["id"]: edge for edge in world.spines["edges"]}
    pairs = {pair["id"]: pair for pair in world.ports["pairs"]}
    rows = []
    max_position = 0.0
    max_grade = 0.0
    max_border = 0.0
    for port in world.ports["ports"]:
        edge = edges[port["edge_id"]]
        samples = sample_edge(edge, 0.05)
        # Nearest sample to the declared station.
        best = min(samples, key=lambda item: abs(item[0] - port["station_m"]))
        station, x, y, z = best
        position_delta = math.sqrt((x - port["pos"][0]) ** 2 + (y - port["pos"][1]) ** 2 + (z - port["pos"][2]) ** 2)
        station_delta = abs(station - port["station_m"])
        pair = pairs[port["pair_id"]]
        border = pair["border"]
        value = port["pos"][2] if border["axis"] == "z" else port["pos"][0]
        border_delta = abs(value - border["value"])
        # The port contract samples the grade of the containing edge segment,
        # not a local finite difference across a grade break.
        cumulative = 0.0
        segment_index = 0
        controls = edge_controls(edge)
        for index, (a, b) in enumerate(zip(controls, controls[1:])):
            cumulative += math.hypot(b[0] - a[0], b[2] - a[2])
            if port["station_m"] <= cumulative + 1e-6:
                segment_index = index
                break
        grade = edge["grades_pct"][segment_index] if segment_index < len(edge["grades_pct"]) else 0.0
        grade_delta = abs(grade - port["grade_pct"])
        max_grade = max(max_grade, grade_delta)
        max_position = max(max_position, position_delta)
        max_border = max(max_border, border_delta)
        rows.append({
            "port_id": port["id"],
            "pair_id": port["pair_id"],
            "edge_id": port["edge_id"],
            "status": port["status"],
            "level": port["level"],
            "position_delta_m": round(position_delta, 3),
            "station_delta_m": round(station_delta, 3),
            "border_delta_m": round(border_delta, 3),
            "grade_pct": port["grade_pct"],
            "grade_delta_pp": round(grade_delta, 3),
            "position_ok": position_delta <= PORT_POSITION_TOLERANCE_M,
            "station_ok": station_delta <= STATION_TOLERANCE_M,
            "border_ok": border_delta <= PORT_BORDER_TOLERANCE_M,
            "grade_ok": grade_delta <= GRADE_TOLERANCE_PCT,
        })
    rows.sort(key=lambda row: row["port_id"])
    return {
        "ports": len(rows),
        "signed": sum(1 for row in rows if row["status"] == "signed"),
        "max_position_delta_m": round(max_position, 3),
        "max_border_delta_m": round(max_border, 3),
        "max_grade_delta_pp": round(max_grade, 3),
        "position_tolerance_m": PORT_POSITION_TOLERANCE_M,
        "border_tolerance_m": PORT_BORDER_TOLERANCE_M,
        "grade_tolerance_pp": GRADE_TOLERANCE_PCT,
        "all_position_ok": all(row["position_ok"] for row in rows),
        "all_station_ok": all(row["station_ok"] for row in rows),
        "all_border_ok": all(row["border_ok"] for row in rows),
        "all_grade_ok": all(row["grade_ok"] for row in rows),
        "rows": rows,
    }


def measure_hlod(world: World):
    total_lane_length = 0.0
    under_plate = 0.0
    under_strip = 0.0
    gutter = 0.0
    chunks_with_lane_under_strip = 0
    per_chunk = []
    for coord in world.generated_chunks():
        cx, cz = coord
        chunk_x0, chunk_x1 = cx * CHUNK_M, (cx + 1) * CHUNK_M
        chunk_z0, chunk_z1 = cz * CHUNK_M, (cz + 1) * CHUNK_M
        x_min, x_max = cx * CHUNK_M + 3.0, cx * CHUNK_M + 125.0
        z_min, z_max = cz * CHUNK_M + 3.0, cz * CHUNK_M + 125.0
        strip_z = [cz * CHUNK_M + 64.0 - HLOD_STRIP_OFFSET_Z_M, cz * CHUNK_M + 64.0 + HLOD_STRIP_OFFSET_Z_M]
        chunk_total = 0.0
        chunk_plate = 0.0
        chunk_strip = 0.0
        chunk_gutter = 0.0
        for seg in world.segments:
            if seg["kind"] == "junction":
                continue
            if abs(seg["y0"]) > 0.5 or abs(seg["y1"]) > 0.5:
                continue
            length = math.hypot(seg["x1"] - seg["x0"], seg["z1"] - seg["z0"])
            if length < 0.05:
                continue
            if not (min(seg["x0"], seg["x1"]) <= chunk_x1 and max(seg["x0"], seg["x1"]) >= chunk_x0
                    and min(seg["z0"], seg["z1"]) <= chunk_z1 and max(seg["z0"], seg["z1"]) >= chunk_z0):
                continue
            steps = max(1, int(math.ceil(length / 2.0)))
            for index in range(steps):
                t0, t1 = index / steps, (index + 1) / steps
                mx = seg["x0"] + (seg["x1"] - seg["x0"]) * (t0 + t1) * 0.5
                mz = seg["z0"] + (seg["z1"] - seg["z0"]) * (t0 + t1) * 0.5
                step_len = length / steps
                if not (chunk_x0 <= mx <= chunk_x1 and chunk_z0 <= mz <= chunk_z1):
                    continue
                chunk_total += step_len
                if x_min <= mx <= x_max and z_min <= mz <= z_max:
                    chunk_plate += step_len
                    if any(abs(mz - z) <= HLOD_STRIP_HALF_Z_M
                           and abs(mx - (cx * CHUNK_M + 64.0)) <= HLOD_STRIP_HALF_X_M
                           for z in strip_z):
                        chunk_strip += step_len
                else:
                    chunk_gutter += step_len
        total_lane_length += chunk_total
        under_plate += chunk_plate
        under_strip += chunk_strip
        gutter += chunk_gutter
        if chunk_strip > 0.0:
            chunks_with_lane_under_strip += 1
        per_chunk.append({
            "chunk": [cx, cz],
            "lane_length_m": round(chunk_total, 2),
            "under_context_plate_m": round(chunk_plate, 2),
            "on_fixed_asphalt_strip_m": round(chunk_strip, 2),
            "in_plate_gutter_m": round(chunk_gutter, 2),
        })
    plate_area = (HLOD_PLATE_HALF_M * 2.0) ** 2
    strip_area = 2.0 * (HLOD_STRIP_HALF_X_M * 2.0) * (HLOD_STRIP_HALF_Z_M * 2.0)
    return {
        "generated_chunks": len(per_chunk),
        "lane_length_sampled_m": round(total_lane_length, 2),
        "lane_length_under_context_plate_m": round(under_plate, 2),
        "lane_length_under_context_plate_pct": pct(under_plate, total_lane_length),
        "lane_length_on_fixed_asphalt_strip_pct": pct(under_strip, total_lane_length),
        "chunks_with_lane_under_strip": chunks_with_lane_under_strip,
        "plate_top_m": HLOD_PLATE_TOP_M,
        "lane_surface_m": 0.001,
        "plate_area_m2": round(plate_area, 1),
        "fixed_asphalt_strip_area_m2": round(strip_area, 1),
        "fixed_asphalt_share_of_far_ground_pct": pct(strip_area, plate_area),
        "draw_distance_m": CITY_HIGH_DETAIL_DIST,
        "rows": per_chunk,
    }


def edge_by_id(world: World, edge_id: str):
    for edge in world.spines["edges"]:
        if edge["id"] == edge_id:
            return edge
    raise KeyError(edge_id)


def station_for_point(edge, x: float, z: float) -> float:
    best = (1e18, 0.0)
    length = edge_length(edge)
    station = 0.0
    while station <= length:
        px, _py, pz = edge_point_at(edge, station)
        distance = math.hypot(px - x, pz - z)
        if distance < best[0]:
            best = (distance, station)
        station += 1.0
    return best[1]


def walk_points(world: World, segments):
    """Flatten edge ranges and explicit connectors into an ordered 3D polyline."""
    points = []
    for segment in segments:
        if "edge" in segment:
            edge = edge_by_id(world, segment["edge"])
            start = station_for_point(edge, *segment["from"])
            end = station_for_point(edge, *segment["to"])
            low, high = sorted((start, end))
            stations = [low + offset for offset in range(0, int(high - low) + 1, 2)]
            if stations[-1] < high:
                stations.append(high)
            if end < start:
                stations.reverse()
            for station in stations:
                x, y, z = edge_point_at(edge, station)
                points.append({
                    "x": x, "y": y, "z": z, "surface": segment["surface"],
                    "edge_id": segment["edge"], "note": segment["note"],
                })
        else:
            for x, y, z in segment["connector"]:
                points.append({
                    "x": x, "y": y, "z": z, "surface": segment["surface"],
                    "edge_id": None, "note": segment["note"],
                })
    deduped = []
    for point in points:
        if not deduped or math.hypot(point["x"] - deduped[-1]["x"], point["z"] - deduped[-1]["z"]) > 0.05:
            deduped.append(point)
    return deduped


def resample_walk(points, step_m: float):
    out = []
    distance = 0.0
    next_station = 0.0
    for a, b in zip(points, points[1:]):
        length = math.hypot(b["x"] - a["x"], b["z"] - a["z"])
        if length < 1e-9:
            continue
        while next_station <= distance + length + 1e-9:
            t = max(0.0, min(1.0, (next_station - distance) / length))
            out.append({
                "x": a["x"] + (b["x"] - a["x"]) * t,
                "y": a["y"] + (b["y"] - a["y"]) * t,
                "z": a["z"] + (b["z"] - a["z"]) * t,
                "s": next_station,
                "surface": b["surface"], "edge_id": b["edge_id"], "note": b["note"],
                "dx": b["x"] - a["x"], "dz": b["z"] - a["z"], "dy": b["y"] - a["y"],
            })
            next_station += step_m
        distance += length
    if not out:
        point = points[0]
        out.append({**point, "s": 0.0, "dx": 0.0, "dz": 0.0, "dy": 0.0})
    elif out[-1]["s"] < distance - 0.01:
        point = points[-1]
        previous = points[-2] if len(points) > 1 else points[-1]
        out.append({
            **point, "s": distance,
            "dx": point["x"] - previous["x"], "dz": point["z"] - previous["z"],
            "dy": point["y"] - previous["y"],
        })
    return out


def station_payload(world: World, point) -> dict:
    horizontal = math.hypot(point["dx"], point["dz"])
    yaw = math.atan2(-point["dx"], -point["dz"]) if horizontal > 1e-9 else 0.0
    pitch = math.atan2(point.get("dy", 0.0), max(horizontal, 1e-9))
    return {
        "chunk": [math.floor(point["x"] / CHUNK_M), math.floor(point["z"] / CHUNK_M)],
        "xyz": [round(point["x"], 3), round(point["y"], 3), round(point["z"], 3)],
        "yaw_rad": round(yaw, 4),
        "pitch_rad": round(pitch, 4),
        "surface": point["surface"],
        "edge_id": point["edge_id"],
        "note": point["note"],
    }


def write_walk_manifests(world: World, out_dir: Path) -> None:
    out_dir.mkdir(parents=True, exist_ok=True)
    frontage_by_chunk = {tuple(row["chunk"]): row for row in world.fixture["frontage"]}
    parcels_by_chunk = defaultdict(list)
    for parcel in world.fixture["districts"]["parcels"]:
        parcels_by_chunk[tuple(parcel["chunk"])].append(parcel)
    for walk_id, spec in WALK_SPECS.items():
        points = walk_points(world, spec["segments"])
        stations = []
        for index, point in enumerate(resample_walk(points, 10.0)):
            payload = station_payload(world, point)
            payload["index"] = index
            payload["station_m"] = round(point["s"], 2)
            stations.append(payload)
        total = stations[-1]["station_m"] if stations else 0.0
        capture_stations = [
            ("start", stations[0]),
            ("mid", min(stations, key=lambda station: math.hypot(
                station["xyz"][0] - spec["capture_mid"][0],
                station["xyz"][2] - spec["capture_mid"][1],
            ))),
            ("end", stations[-1]),
        ]
        capture_poses = []
        for role, station in capture_stations:
            pose = {
                "role": role,
                "name": f"{walk_id}_{role}",
                "cam_pos": [station["xyz"][0], round(station["xyz"][1] + 1.7, 3), station["xyz"][2]],
                "yaw_rad": station["yaw_rad"],
                "pitch_rad": round(math.radians(spec["capture_pitch"]), 4),
                "chunk": station["chunk"],
                "note": "fixed pose; not captured on this host (GPU evidence skipped)",
                "preset": "performance",
                "resolution": [1280, 720],
            }
            pose["command"] = (
                f"./target/release/GTCSA --gta --quality performance --warmup 120 "
                f"--tod 18 --weather clear --screenshot-size 1280x720 "
                f"--cam-pos {pose['cam_pos'][0]},{pose['cam_pos'][1]},{pose['cam_pos'][2]} "
                f"--cam-yaw {pose['yaw_rad']} --cam-pitch {pose['pitch_rad']} "
                f"--screenshot captures/v027/walks/{pose['name']}.png"
            )
            capture_poses.append(pose)
        mid = capture_poses[1]
        reverse_yaw = mid["yaw_rad"] + math.pi
        while reverse_yaw > math.pi:
            reverse_yaw -= 2.0 * math.pi
        reverse = {
            **mid,
            "role": "reverse",
            "name": f"{walk_id}_reverse",
            "yaw_rad": round(reverse_yaw, 4),
            "note": "unflattering reverse/service view; not captured on this host (GPU evidence skipped)",
        }
        reverse["command"] = (
            f"./target/release/GTCSA --gta --quality performance --warmup 120 "
            f"--tod 18 --weather clear --screenshot-size 1280x720 "
            f"--cam-pos {reverse['cam_pos'][0]},{reverse['cam_pos'][1]},{reverse['cam_pos'][2]} "
            f"--cam-yaw {reverse['yaw_rad']} --cam-pitch {reverse['pitch_rad']} "
            f"--screenshot captures/v027/walks/{reverse['name']}.png"
        )
        capture_poses.append(reverse)

        chunks = sorted({tuple(station["chunk"]) for station in stations})
        walk_parcels = [parcel for chunk in chunks for parcel in parcels_by_chunk.get(chunk, [])]
        frontage_rows = [frontage_by_chunk[chunk] for chunk in chunks if chunk in frontage_by_chunk]
        buildable = sum(row["buildable_frontage_m"] for row in frontage_rows)
        covered = sum(row["covered_frontage_m"] for row in frontage_rows)
        void_kinds = Counter()
        for coord in chunks:
            for void in world.voids:
                if void["bbox"][2] >= coord[0] * CHUNK_M and void["bbox"][0] <= (coord[0] + 1) * CHUNK_M \
                        and void["bbox"][3] >= coord[1] * CHUNK_M and void["bbox"][1] <= (coord[1] + 1) * CHUNK_M:
                    void_kinds[void["kind"]] += 1
        surface_status = "partial" if walk_parcels else "missing"
        enclosure_status = "partial" if buildable > 0 else "missing"
        data_requirements = {
            "surface_ownership": {
                "status": surface_status,
                "parcels_on_walk_chunks": len(walk_parcels),
                "detail": DATA_REQUIREMENTS["surface_ownership"],
            },
            "frontage_audit": {
                "status": enclosure_status,
                "buildable_frontage_m": round(buildable, 2),
                "audited_chunks": len(frontage_rows),
                "walk_chunks": len(chunks),
                "detail": "the compiled audit covers generated chunks only; hero-adjacent Central chunks have no row"
                if buildable == 0 else f"{len(frontage_rows)} of {len(chunks)} walk chunks have a frontage row",
            },
            "section_meshes": {"status": "missing", "detail": DATA_REQUIREMENTS["section_meshes"]},
            "recipe_consumption": {"status": "missing", "detail": DATA_REQUIREMENTS["recipe_consumption"]},
            "pick_overlay": {"status": "skipped", "detail": DATA_REQUIREMENTS["pick_overlay"]},
            "named_vista": {"status": "missing", "detail": DATA_REQUIREMENTS["named_vista"]},
            "reference_image": {
                "status": "present" if (ROOT / spec["reference"]["image"]).exists() else "missing",
                "path": spec["reference"]["image"],
            },
        }
        blocked = []
        if data_requirements["section_meshes"]["status"] != "ready":
            blocked.append("section meshes for the compared canopy/soffit/retaining-wall detail are absent")
        if data_requirements["recipe_consumption"]["status"] != "ready":
            blocked.append("no executed-recipe ledger proves the named recipe is consumed")
        if data_requirements["named_vista"]["status"] != "ready":
            blocked.append("named vista exclusions are absent, so blank frontage cannot be excused")
        if data_requirements["pick_overlay"]["status"] != "ready":
            blocked.append("pick/overlay ownership proof is GPU-only and skipped here")
        if enclosure_status == "missing":
            blocked.append("no frontage audit covers the walk chunks")
        manifest = {
            "schema": "gtcsa/v027-district-walk/1",
            "walk_id": walk_id,
            "district": spec["district"],
            "title": spec["title"],
            "proves": spec["proves"],
            "reference": spec["reference"],
            "comparison_targets": spec["comparison_targets"],
            "status": "blocked" if blocked else "ready",
            "ready_gates": ["surface_coverage", "road_agreement"],
            "partial_gates": ["enclosure"] if enclosure_status == "partial" else [],
            "blocked_gates": [target["target"] for target in spec["comparison_targets"]]
            + (["enclosure"] if enclosure_status == "missing" else []),
            "blocked_reasons": blocked,
            "blocked_detail": spec["blocked_detail"],
            "hero_control_ref": "captures/v027/baseline/pose_manifest.json#hero_edge",
            "data_requirements": data_requirements,
            "walk_chunks": [list(chunk) for chunk in chunks],
            "walk_length_m": round(total, 2),
            "surface_summary": {
                "eligible_frontage_m": round(buildable, 2),
                "covered_frontage_m": round(covered, 2),
                "served_pct": pct(covered, buildable),
                "parcels_on_walk_chunks": len(walk_parcels),
                "named_negative_voids": dict(sorted(void_kinds.items())),
                "named_vista_exclusions": [],
            },
            "stations": stations,
            "capture_poses": capture_poses,
            "capture_status": "not_run_on_this_host",
            "gate_thresholds": {
                "minimap_tolerance_m": 1.0,
                "wrong_level_delta_m": 1.0,
                "blank_frontage_warn_m": 25.0,
            },
        }
        (out_dir / f"{walk_id}.json").write_text(
            json.dumps(manifest, indent=2, sort_keys=True) + "\n", encoding="utf-8"
        )


def point_polyline_distance(x: float, z: float, poly):
    best = 1e18
    for a, b in zip(poly, poly[1:] + poly[:1]):
        distance, _t = point_segment(x, z, a[0], a[1], b[0], b[1])
        best = min(best, distance)
    return best


def chunk_walk_context(world: World, coord):
    building_by_chunk = defaultdict(list)
    for lot in world.buildings:
        building_by_chunk[lot["chunk"]].append(lot)
    facility_by_chunk = defaultdict(list)
    for lot in world.facilities:
        facility_by_chunk[lot["chunk"]].append(lot)
    chunk_lots = [
        (lot, BUILDING_APRON_M, "building_footprint", "parcel_apron", lot_bbox(lot, BUILDING_APRON_M))
        for lot in building_by_chunk.get(coord, [])
    ]
    parcels = []
    for parcel_id in world.chunk_parcels.get(coord, []):
        parcel = world.parcels.get(parcel_id)
        if parcel is not None:
            polys = [(p[0], p[1]) for p in parcel["polygon_xz"]]
            parcel = dict(parcel)
            parcel["bbox"] = bbox_of_poly(polys)
            parcel["polygon_xz"] = polys
            parcels.append(parcel)
    voids = []
    for void in world.voids:
        bbox = void["bbox"]
        if bbox[2] >= coord[0] * CHUNK_M and bbox[0] <= (coord[0] + 1) * CHUNK_M \
                and bbox[3] >= coord[1] * CHUNK_M and bbox[1] <= (coord[1] + 1) * CHUNK_M:
            voids.append(void)
    return chunk_lots, facility_by_chunk.get(coord, []), parcels, voids


def measure_walks(world: World, walks_dir: Path):
    manifests = []
    for path in sorted(walks_dir.glob("d*.json")):
        manifests.append(load_json(path))
    frontage_by_chunk = {tuple(row["chunk"]): row for row in world.fixture["frontage"]}
    results = []
    for manifest in manifests:
        points = [
            {"x": station["xyz"][0], "y": station["xyz"][1], "z": station["xyz"][2],
             "surface": station["surface"], "edge_id": station["edge_id"], "note": station["note"]}
            for station in manifest["stations"]
        ]
        samples = resample_walk(points, 2.0)
        cell_owner_counts = Counter()
        served = 0
        blank = 0
        named_void = 0
        coverage_cells = 0
        within_1m_all = 0
        within_1m_minimap = 0
        road_samples = 0
        wrong_level = 0
        contexts = {}
        chunks = sorted({(math.floor(sample["x"] / CHUNK_M), math.floor(sample["z"] / CHUNK_M)) for sample in samples})
        for sample in samples:
            coord = (math.floor(sample["x"] / CHUNK_M), math.floor(sample["z"] / CHUNK_M))
            if coord not in contexts:
                contexts[coord] = chunk_walk_context(world, coord)
            chunk_lots, facilities, parcels, voids = contexts[coord]
            _owner, flags = classify_point(world, sample["x"], sample["z"], chunk_lots, facilities, parcels, voids)
            if "named_recess" in flags:
                named_void += 1
            length = math.hypot(sample["dx"], sample["dz"])
            nx, nz = (-sample["dz"] / length, sample["dx"] / length) if length > 1e-9 else (1.0, 0.0)
            for offset in (-4, -3, -2, -1, 0, 1, 2, 3, 4):
                cell_x = sample["x"] + nx * offset
                cell_z = sample["z"] + nz * offset
                cell_coord = (math.floor(cell_x / CHUNK_M), math.floor(cell_z / CHUNK_M))
                if cell_coord not in contexts:
                    contexts[cell_coord] = chunk_walk_context(world, cell_coord)
                cell_lots, cell_facilities, cell_parcels, cell_voids = contexts[cell_coord]
                cell_owner, cell_flags = classify_point(
                    world, cell_x, cell_z, cell_lots, cell_facilities, cell_parcels, cell_voids
                )
                cell_owner_counts[cell_owner] += 1
                coverage_cells += 1
                if "named_recess" in cell_flags:
                    named_void += 1
            nearest = world.nearest_lane(sample["x"], sample["z"], 60.0)
            nearest_minimap = world.nearest_lane(sample["x"], sample["z"], 60.0, exclude_junction=True)
            road_surface = sample["surface"] in (
                "asphalt", "deck", "deck_ramp", "service_asphalt", "terrace_asphalt"
            )
            if road_surface and nearest is not None:
                road_samples += 1
                if nearest[0] <= 1.0:
                    within_1m_all += 1
                if abs(nearest[2] - sample["y"]) > 1.0:
                    wrong_level += 1
                if nearest_minimap is not None and nearest_minimap[0] <= 1.0:
                    within_1m_minimap += 1
            best_parcel = None
            best_distance = 1e18
            for parcel in parcels:
                distance = point_polyline_distance(sample["x"], sample["z"], parcel["polygon_xz"])
                if distance < best_distance:
                    best_distance = distance
                    best_parcel = parcel
            if best_parcel is not None and best_distance <= 12.0 \
                    and best_parcel["frontage_condition"] in ("active", "arcade", "mixed") \
                    and best_parcel["doors"] > 0:
                served += 1
            else:
                blank += 1
        frontage_rows = [frontage_by_chunk[chunk] for chunk in chunks if chunk in frontage_by_chunk]
        buildable = sum(row["buildable_frontage_m"] for row in frontage_rows)
        covered = sum(row["covered_frontage_m"] for row in frontage_rows)
        excluded_reasons = sorted({
            reason for row in frontage_rows for reason in row.get("excluded_reasons", [])
        })
        result = {
            "walk_id": manifest["walk_id"],
            "district": manifest["district"],
            "status": manifest["status"],
            "walk_length_m": round(samples[-1]["s"], 2) if samples else 0.0,
            "samples_2m": len(samples),
            "walk_chunks": [list(chunk) for chunk in chunks],
            "surface_coverage": {
                "cells_1m": coverage_cells,
                "owner_pct": {name: pct(cell_owner_counts[name], coverage_cells) for name in OWNER_ORDER},
                "fallback_pct": pct(
                    cell_owner_counts["residual_fallback"]
                    + cell_owner_counts["named_recess"]
                    + cell_owner_counts["plan_parcel_ground"],
                    coverage_cells,
                ),
                "named_void_cells": named_void,
            },
            "enclosure": {
                "buildable_frontage_m": round(buildable, 2),
                "covered_frontage_m": round(covered, 2),
                "served_pct": pct(covered, buildable),
                "longest_blank_m": max((row["longest_blank_m"] for row in frontage_rows), default=0.0),
                "chunks_blank_over_25m": sum(1 for row in frontage_rows if row["longest_blank_m"] > 25.0),
                "samples_served_pct": pct(served, len(samples)),
                "samples_blank_pct": pct(blank, len(samples)),
                "excluded_reasons": excluded_reasons,
                "named_vista_exclusions": manifest["surface_summary"]["named_vista_exclusions"],
                "named_vista_status": manifest["data_requirements"]["named_vista"]["status"],
                "status": manifest["data_requirements"]["frontage_audit"]["status"],
            },
            "road_agreement": {
                "samples_with_lane": road_samples,
                "within_1m_all_pct": pct(within_1m_all, road_samples),
                "within_1m_minimap_pct": pct(within_1m_minimap, road_samples),
                "wrong_level_samples": wrong_level,
                "minimap_tolerance_m": 1.0,
                "wrong_level_delta_m": 1.0,
                "minimap_tolerance_pass": pct(within_1m_minimap, road_samples) >= 99.0,
                "wrong_level_pass": wrong_level == 0,
            },
            "ready_gates": manifest["ready_gates"],
            "partial_gates": manifest.get("partial_gates", []),
            "blocked_gates": manifest["blocked_gates"],
            "blocked_reasons": manifest["blocked_reasons"],
        }
        results.append(result)
    summary = {
        "schema": "gtcsa/v027-district-walk-metrics/1",
        "walks": results,
        "districts": {
            result["district"]: {
                "walk_id": result["walk_id"],
                "status": result["status"],
                "ready_gates": result["ready_gates"],
                "partial_gates": result["partial_gates"],
                "blocked_gates": result["blocked_gates"],
                "blocked_reasons": result["blocked_reasons"],
            }
            for result in results
        },
    }
    return summary


def write_walk_report(metrics: dict, out_dir: Path) -> None:
    lines = [
        "# v0.2.7 district walk manifests — gate readiness",
        "",
        "Generated by `tools/v027_metrics.py --walks`. Status is `blocked` wherever a section mesh,",
        "recipe-consumption ledger, named vista exclusion or pick/overlay proof is missing; the",
        "measurable gates are still reported and are not promoted to passed GPU evidence.",
        "",
        "| district | walk | status | ready gates | partial gates | blocked comparisons |",
        "|---|---|---|---|---|---|",
    ]
    for district, row in sorted(metrics["districts"].items()):
        lines.append(
            f"| {district} | `{row['walk_id']}` | **{row['status']}** | "
            f"{', '.join(row['ready_gates'])} | {', '.join(row['partial_gates'])} | "
            f"{', '.join(row['blocked_gates'])} |"
        )
    lines.append("")
    lines.append("| walk | length | samples | cells 1 m | fallback | served frontage | longest blank | road within 1 m | minimap within 1 m | wrong level | minimap pass | level pass |")
    lines.append("|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---|")
    for row in metrics["walks"]:
        lines.append(
            f"| `{row['walk_id']}` | {row['walk_length_m']:.1f} m | {row['samples_2m']} | "
            f"{row['surface_coverage']['cells_1m']} | {row['surface_coverage']['fallback_pct']:.2f}% | "
            f"{row['enclosure']['served_pct']:.2f}% | "
            f"{row['enclosure']['longest_blank_m']:.1f} m | {row['road_agreement']['within_1m_all_pct']:.2f}% | "
            f"{row['road_agreement']['within_1m_minimap_pct']:.2f}% | {row['road_agreement']['wrong_level_samples']} | "
            f"{row['road_agreement']['minimap_tolerance_pass']} | {row['road_agreement']['wrong_level_pass']} |"
        )
    lines.append("")
    lines.append("## Missing data by district")
    lines.append("")
    lines.append("| district | surface ownership | frontage audit | section meshes | recipe consumption | pick/overlay | named vista |")
    lines.append("|---|---|---|---|---|---|---|")
    for manifest_path in sorted(out_dir.glob("d*.json")):
        manifest = load_json(manifest_path)
        req = manifest["data_requirements"]
        frontage = req["frontage_audit"]
        lines.append(
            f"| {manifest['district']} | {req['surface_ownership']['status']} | "
            f"{frontage['status']} ({frontage['audited_chunks']}/{frontage['walk_chunks']}) | "
            f"{req['section_meshes']['status']} | {req['recipe_consumption']['status']} | "
            f"{req['pick_overlay']['status']} | {req['named_vista']['status']} |"
        )
    lines.append("")
    lines.append("## District-specific blockers")
    lines.append("")
    for manifest_path in sorted(out_dir.glob("d*.json")):
        manifest = load_json(manifest_path)
        lines.append(f"- **{manifest['district']}** (`{manifest['walk_id']}`): " + "; ".join(manifest["blocked_detail"]))
    lines.append("")
    lines.append("The hero control stays separate: `captures/v027/baseline/pose_manifest.json` "
                 "`hero_edge` is the unchanged control and is not one of these five district walks.")
    lines.append("")
    (out_dir / "walk_report.md").write_text("\n".join(lines) + "\n", encoding="utf-8")
    with (out_dir / "blocked_ready.csv").open("w", encoding="utf-8", newline="") as handle:
        writer = csv.writer(handle, lineterminator="\n")
        writer.writerow(["district", "walk_id", "status", "ready_gates", "partial_gates", "blocked_gates", "blocked_reasons"])
        for district, row in sorted(metrics["districts"].items()):
            writer.writerow([
                district, row["walk_id"], row["status"],
                ";".join(row["ready_gates"]), ";".join(row["partial_gates"]),
                ";".join(row["blocked_gates"]), ";".join(row["blocked_reasons"]),
            ])



def pose_census(world: World, pose_manifest_path: Path):
    if not pose_manifest_path.exists():
        return None
    manifest = load_json(pose_manifest_path)
    poses = manifest.get("poses", manifest if isinstance(manifest, list) else [])
    out = []
    for pose in poses:
        pos = pose.get("cam_pos") or pose.get("player_pos")
        if not pos:
            continue
        cx, cz = math.floor(pos[0] / CHUNK_M), math.floor(pos[2] / CHUNK_M)
        coord = (cx, cz)
        player = pose.get("player_pos")
        player_chunk = None
        if player:
            player_chunk = [math.floor(player[0] / CHUNK_M), math.floor(player[2] / CHUNK_M)]
        out.append({
            "name": pose.get("name"),
            "role": pose.get("role"),
            "camera_chunk": [cx, cz],
            "player_chunk": player_chunk,
            "district": world.chunk_district.get(coord, "authored_hero" if world.is_authored(coord) else "unknown"),
            "disposition": world.chunk_disposition.get(coord, "authored_hero"),
        })
    return out


# ---------------------------------------------------------------------------
# report
# ---------------------------------------------------------------------------


def build_metrics(world: World) -> dict:
    chunk_rows, chunk_summary, conflicts, conflict_rows = measure_chunks(world)
    lot_conflicts = measure_lot_lane_conflicts(world)
    walkable, gap_rows = measure_walkable(world)
    frontage = measure_frontage(world)
    road = measure_road_agreement(world)
    ports = measure_ports(world)
    hlod = measure_hlod(world)

    checks = verify_source_constants()
    checks.append(verify_plan_sampler(world))
    reproduced = reproduce_fixture_lane_conflicts(world)
    recorded = len(world.fixture["audit"]["lane_conflicts"])
    checks.append({
        "id": "fixture-lane-conflicts-reproduce",
        "status": "pass" if reproduced == recorded else "fail",
        "detail": f"{reproduced} reproduced, {recorded} recorded",
    })
    checks.extend([
        {
            "id": "generated-chunks",
            "status": "pass" if len(chunk_rows) == EXPECTED_GENERATED_CHUNKS else "fail",
            "detail": f"{len(chunk_rows)} (expected {EXPECTED_GENERATED_CHUNKS})",
        },
        {
            "id": "building-lots",
            "status": "pass" if len(world.buildings) == EXPECTED_BUILDING_LOTS else "fail",
            "detail": f"{len(world.buildings)} (expected {EXPECTED_BUILDING_LOTS})",
        },
        {
            "id": "facilities",
            "status": "pass" if len(world.facilities) == EXPECTED_FACILITIES else "fail",
            "detail": f"{len(world.facilities)} (expected {EXPECTED_FACILITIES})",
        },
        {
            "id": "minimap-roads",
            "status": "pass" if road["released_network"]["minimap_roads_lane_derived"] == EXPECTED_MINIMAP_ROADS else "fail",
            "detail": f"{road['released_network']['minimap_roads_lane_derived']} lane lines (expected {EXPECTED_MINIMAP_ROADS}) + {road['released_network']['minimap_compiled_route_overlays']} route overlays",
        },
        {
            "id": "ribbon-runs",
            "status": "pass" if road["released_network"]["ribbon_runs_after_corridor_clip"] == EXPECTED_ROAD_LANE_RUNS else "fail",
            "detail": f"{road['released_network']['ribbon_runs_after_corridor_clip']} (expected {EXPECTED_ROAD_LANE_RUNS})",
        },
        {
            "id": "plan-edges",
            "status": "pass" if len(world.spines["edges"]) == EXPECTED_PLAN_EDGES else "fail",
            "detail": f"{len(world.spines['edges'])} (expected {EXPECTED_PLAN_EDGES})",
        },
        {
            "id": "frontage-rows",
            "status": "pass" if len(world.fixture["frontage"]) == EXPECTED_GENERATED_CHUNKS else "fail",
            "detail": f"{len(world.fixture['frontage'])} rows",
        },
    ])

    inputs = {}
    for name, path in [
        ("metamap", MAP_DIR / "metamap.json"),
        ("building_lots", MAP_DIR / "building_lots.json"),
        ("world_fixture", MAP_DIR / "v024_world_fixture.json"),
        ("plan_spines", MAP_DIR / "plan_v0217/spines.json"),
        ("plan_ports", MAP_DIR / "plan_v0217/ports.json"),
    ]:
        inputs[name] = {"path": str(path.relative_to(ROOT)), "sha256": sha256_file(path)}

    return {
        "schema": "gtcsa/v027-baseline-metrics/1",
        "baseline": {"tag": "v0.2.6", "commit": "643e01cd64eb617bfa7691e84f5e08596c2b82d5"},
        "inputs": inputs,
        "constants": {
            "chunk_m": CHUNK_M,
            "ground_stitch_overlap_m": GROUND_STITCH_OVERLAP_M,
            "curb_width_m": CURB_WIDTH_M,
            "curb_height_m": CURB_HEIGHT_M,
            "walk_width_m": WALK_WIDTH_M,
            "high_detail_dist_m": CITY_HIGH_DETAIL_DIST,
            "batch_lod1_dist_m": CITY_BATCH_LOD1_DIST,
            "building_apron_m": BUILDING_APRON_M,
            "facility_apron_m": FACILITY_APRON_M,
            "hlod_plate_half_m": HLOD_PLATE_HALF_M,
            "hlod_plate_top_m": HLOD_PLATE_TOP_M,
            "hlod_strip_half_x_m": HLOD_STRIP_HALF_X_M,
            "hlod_strip_half_z_m": HLOD_STRIP_HALF_Z_M,
            "hlod_strip_offset_z_m": HLOD_STRIP_OFFSET_Z_M,
            "hlod_strip_top_m": HLOD_STRIP_TOP_M,
        },
        "checks": checks,
        "levels": {
            "street_segments": sum(1 for seg in world.segments if abs(seg["y0"]) <= 0.5 and abs(seg["y1"]) <= 0.5),
            "elevated_segments": sum(1 for seg in world.segments if abs(seg["y0"]) > 0.5 or abs(seg["y1"]) > 0.5),
            "elevated_lane_ids": sorted({
                seg["lane"] for seg in world.segments if abs(seg["y0"]) > 0.5 or abs(seg["y1"]) > 0.5
            }),
            "duplicate_census_scope": "street level (|y| <= 0.5 m) only; elevated decks are a separate level and need the overlay probe",
        },
        "chunk_census": {
            "summary": chunk_summary,
            "rows": chunk_rows,
            "duplicate_owner_totals_m2": dict(sorted(conflicts.items())),
            "duplicate_owner_rows": conflict_rows,
            "lot_lane_conflicts": lot_conflicts,
        },
        "walkable_sections": {
            "summary": walkable,
            "junction_walk_gap_rows": gap_rows,
        },
        "frontage": frontage,
        "road_agreement": road,
        "ports": ports,
        "hlod_context": hlod,
    }


def write_csv(path: Path, rows, columns) -> None:
    with path.open("w", encoding="utf-8", newline="") as handle:
        writer = csv.DictWriter(handle, fieldnames=columns, lineterminator="\n")
        writer.writeheader()
        for row in rows:
            writer.writerow({column: row.get(column, "") for column in columns})


def write_artifacts(metrics: dict, out_dir: Path) -> None:
    out_dir.mkdir(parents=True, exist_ok=True)
    (out_dir / "metrics.json").write_text(
        json.dumps(metrics, indent=2, sort_keys=True) + "\n", encoding="utf-8"
    )

    lines = []
    lines.append("# v0.2.7 W0 (G) baseline metrics — v0.2.6 (`643e01c`)")
    lines.append("")
    lines.append("Generated by `tools/v027_metrics.py`. These are baseline values, not targets.")
    lines.append("")
    census = metrics["chunk_census"]["summary"]
    lines.append("## Surface ownership, 56 generated chunks (1 m grid)")
    lines.append("")
    lines.append("| owner | area m² | share |")
    lines.append("|---|---:|---:|")
    for name, area in census["owner_area_m2"].items():
        lines.append(f"| `{name}` | {area:,} | {census['owner_pct'][name]:.2f}% |")
    lines.append(f"| **rendered ground** | | **{census['rendered_pct']:.2f}%** |")
    lines.append(f"| **contract-only / residual fallback** | | **{census['fallback_pct']:.2f}%** |")
    lines.append("")
    lines.append(
        f"Per chunk fallback: min {census['fallback_pct_min']:.2f}%, median {census['fallback_pct_median']:.2f}%, "
        f"max {census['fallback_pct_max']:.2f}%; {census['chunks_fallback_over_60pct']} / {census['generated_chunks']} chunks over 60%."
    )
    lines.append("")
    lines.append("| district (generated) | chunks | rendered | fallback |")
    lines.append("|---|---:|---:|---:|")
    for name, row in census["by_district"].items():
        lines.append(f"| {name} | {row['chunks']} | {row['rendered_pct']:.2f}% | {row['fallback_pct']:.2f}% |")
    lines.append("")
    lines.append("## Chunk dispositions")
    lines.append("")
    lines.append("| disposition | chunks | rendered | contract-only / fallback |")
    lines.append("|---|---:|---:|---:|")
    for name, row in census["by_disposition"].items():
        lines.append(f"| {name} | {row['chunks']} | {row['rendered_pct']:.2f}% | {row['fallback_pct']:.2f}% |")
    lines.append("")
    walk = metrics["walkable_sections"]["summary"]
    lines.append("## Walkable sections (1 m samples)")
    lines.append("")
    lines.append("| metric | value |")
    lines.append("|---|---:|")
    for key in [
        "carriageway_samples", "carriageway_covered_pct",
        "walk_band_samples", "walk_rendered_pct", "walk_suppressed_pct",
        "walk_on_other_carriageway_pct", "walk_fallback_pct", "junction_walk_gap_chunks",
        "frontage_band_samples", "frontage_band_parcel_pct",
        "frontage_band_parallel_road_pct", "frontage_band_unowned_of_land_pct",
        "frontage_band_combined_fallback_pct",
    ]:
        lines.append(f"| `{key}` | {walk[key]} |")
    lines.append("")
    dup = metrics["chunk_census"]["duplicate_owner_totals_m2"]
    lines.append("## Duplicate exposed owners (street level, m²)")
    lines.append("")
    for name, area in dup.items():
        lines.append(f"- `{name}`: {area:,}")
    if not dup:
        lines.append("- none")
    lots = metrics["chunk_census"]["lot_lane_conflicts"]
    levels = metrics["levels"]
    lines.append("")
    lines.append(
        f"- census scope: street level only; {levels['street_segments']} street segments, "
        f"{levels['elevated_segments']} elevated segments excluded (separate deck level)"
    )
    lines.append("")
    lines.append(
        f"- lots with a footprint on lane asphalt: {lots['footprint_over_lane_lots']} / {lots['building_lots']} "
        f"(1 m sampled) vs {lots['fixture_recorded_lane_conflicts']} recorded by the v0.2.6 audit "
        f"({lots['fixture_audit_reproduced']} reproduced exactly)"
    )
    lines.append(f"- lots with a 1.1 m apron on lane asphalt: {lots['apron_over_lane_lots']} / {lots['building_lots']}")
    lines.append("")
    front = metrics["frontage"]
    lines.append("## Frontage (compiled audit, 56 chunks)")
    lines.append("")
    lines.append(f"- buildable frontage: {front['buildable_frontage_m']:,.2f} m")
    lines.append(f"- covered/served: {front['covered_frontage_m']:,.2f} m ({front['served_pct']:.2f}%)")
    lines.append(f"- longest blank run: {front['longest_blank_m']:.2f} m")
    lines.append(f"- chunks with a blank run > 25 m: {front['chunks_blank_over_25m']} / {front['chunks']}")
    lines.append("")
    lines.append("| district | chunks | served | longest blank | chunks >25 m |")
    lines.append("|---|---:|---:|---:|---:|")
    for name, row in front["by_district"].items():
        lines.append(
            f"| {name} | {row['chunks']} | {row['served_pct']:.2f}% | {row['longest_blank_m']:.1f} m | {row['chunks_blank_over_25m']} |"
        )
    lines.append("")
    lines.append("| worst blank chunk | district | longest blank | served |")
    lines.append("|---|---|---:|---:|")
    for row in front["top_blank"][:5]:
        lines.append(
            f"| {row['chunk'][0]},{row['chunk'][1]} | {row['district']} | {row['longest_blank_m']:.0f} m | {row['served_pct']:.2f}% |"
        )
    lines.append("")
    road = metrics["road_agreement"]
    lines.append("## Road / lane / minimap join")
    lines.append("")
    lines.append("| metric | value |")
    lines.append("|---|---:|")
    for key in [
        "plan_edges", "plan_stations_2m", "nearest_lane_p50_m",
        "nearest_lane_p95_m", "nearest_lane_max_m", "level_mismatch_samples",
        "road_station_samples", "road_station_nearest_lane_p50_m",
        "road_station_nearest_lane_p95_m", "road_station_within_plan_corridor_pct",
    ]:
        lines.append(f"| `{key}` | {road[key]} |")
    net = road["released_network"]
    lines.append(f"| metamap lanes | {net['metamap_lanes']} |")
    lines.append(f"| junction stubs | {net['junction_stubs']} |")
    lines.append(f"| minimap lane lines | {net['minimap_roads_lane_derived']} |")
    lines.append(f"| minimap compiled route overlays | {net['minimap_compiled_route_overlays']} |")
    lines.append(f"| minimap runtime total | {net['minimap_roads_runtime_total']} |")
    lines.append(f"| ribbon runs after corridor clip | {net['ribbon_runs_after_corridor_clip']} |")
    lines.append(f"| minimap join p95 | {road['minimap_join']['nearest_minimap_road_p95_m']} m |")
    lines.append("")
    hlod = metrics["hlod_context"]
    lines.append("## Far-LOD context plate (predicted, >130 m)")
    lines.append("")
    lines.append(f"- released lane length under the 122 m plate: {hlod['lane_length_under_context_plate_pct']:.2f}%")
    lines.append(f"- released lane length on the two fixed asphalt strips: {hlod['lane_length_on_fixed_asphalt_strip_pct']:.2f}%")
    lines.append(f"- fixed asphalt share of far ground: {hlod['fixed_asphalt_share_of_far_ground_pct']:.2f}%")
    lines.append(f"- chunks with a lane under a fixed strip: {hlod['chunks_with_lane_under_strip']} / {hlod['generated_chunks']}")
    lines.append(f"- plate top {hlod['plate_top_m']:.2f} m vs lane surface {hlod['lane_surface_m']:.3f} m: the plate is above the released ribbons")
    lines.append("")
    lines.append("## Ports")
    lines.append("")
    ports = metrics["ports"]
    lines.append(f"- {ports['ports']} ports ({ports['signed']} signed)")
    lines.append(f"- max position delta {ports['max_position_delta_m']} m (tolerance {ports['position_tolerance_m']} m)")
    lines.append(f"- max border delta {ports['max_border_delta_m']} m (tolerance {ports['border_tolerance_m']} m)")
    lines.append(f"- max grade delta {ports['max_grade_delta_pp']} pp (tolerance {ports['grade_tolerance_pp']} pp)")
    lines.append(f"- all position/station/border/grade within tolerance: {ports['all_position_ok'] and ports['all_station_ok'] and ports['all_border_ok'] and ports['all_grade_ok']}")
    lines.append("")
    lines.append("## Input hashes")
    lines.append("")
    for name, row in metrics["inputs"].items():
        lines.append(f"- `{name}`: `{row['sha256']}`")
    lines.append("")
    (out_dir / "metrics.md").write_text("\n".join(lines) + "\n", encoding="utf-8")

    write_csv(
        out_dir / "chunk_census.csv",
        [
            {
                "chunk": f"{row['chunk'][0]},{row['chunk'][1]}",
                "district": row["district"],
                "disposition": row["disposition"],
                "dominant_owner": row["dominant_owner"],
                "rendered_pct": row["rendered_pct"],
                "contract_only_pct": row["contract_only_pct"],
                "fallback_pct": row["fallback_pct"],
                **{f"{name}_pct": row["owner_pct"][name] for name in OWNER_ORDER},
            }
            for row in metrics["chunk_census"]["rows"]
        ],
        ["chunk", "district", "disposition", "dominant_owner", "rendered_pct",
         "contract_only_pct", "fallback_pct"] + [f"{name}_pct" for name in OWNER_ORDER],
    )
    write_csv(
        out_dir / "road_agreement.csv",
        metrics["road_agreement"]["edge_rows"],
        ["edge_id", "mode", "level", "width_m", "stations", "nearest_lane_p50_m",
         "nearest_lane_p95_m", "nearest_lane_max_m", "within_2m_pct", "within_5m_pct",
         "within_plan_half_width_pct", "level_mismatch_samples",
         "median_lanes_in_plan_width", "median_released_width_in_plan_m"],
    )
    write_csv(
        out_dir / "ports.csv",
        metrics["ports"]["rows"],
        ["port_id", "pair_id", "edge_id", "status", "level", "position_delta_m",
         "station_delta_m", "border_delta_m", "grade_pct", "position_ok", "station_ok", "border_ok"],
    )


def main(argv) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=DEFAULT_OUT)
    parser.add_argument("--check", action="store_true",
                        help="recompute and compare with the committed metrics.json")
    parser.add_argument("--poses", action="store_true",
                        help="include captures/v027/baseline/pose_manifest.json in the census")
    parser.add_argument("--build-walks", action="store_true",
                        help="write the five district walk manifests under captures/v027/walks")
    parser.add_argument("--walks", action="store_true",
                        help="measure the district walk manifests and write walk_metrics.json / walk_report.md")
    parser.add_argument("--check-walks", action="store_true",
                        help="rebuild manifests and walk metrics, then require byte-identical output")
    parser.add_argument("--walks-dir", type=Path, default=WALK_DIR)
    parser.add_argument("--quiet", action="store_true")
    args = parser.parse_args(argv)

    if args.build_walks or args.walks or args.check_walks:
        world = World()
        if args.build_walks:
            write_walk_manifests(world, args.walks_dir)
            if not args.quiet:
                print(f"wrote {len(WALK_SPECS)} walk manifests to {args.walks_dir}")
        if args.walks:
            summary = measure_walks(world, args.walks_dir)
            (args.walks_dir / "walk_metrics.json").write_text(
                json.dumps(summary, indent=2, sort_keys=True) + "\n", encoding="utf-8"
            )
            write_walk_report(summary, args.walks_dir)
            if not args.quiet:
                for district, row in sorted(summary["districts"].items()):
                    print(f"{district}: {row['status']} ready={','.join(row['ready_gates'])}")
        if args.check_walks:
            with tempfile.TemporaryDirectory() as temp:
                temp_path = Path(temp)
                write_walk_manifests(world, temp_path)
                for expected in sorted(args.walks_dir.glob("d*.json")):
                    actual = temp_path / expected.name
                    if not actual.exists() or actual.read_bytes() != expected.read_bytes():
                        print(f"manifest mismatch: {expected}", file=sys.stderr)
                        return 1
                summary = measure_walks(world, args.walks_dir)
                committed = args.walks_dir / "walk_metrics.json"
                if not committed.exists():
                    print(f"missing {committed}", file=sys.stderr)
                    return 2
                if json.dumps(json.loads(committed.read_text(encoding="utf-8")), sort_keys=True) \
                        != json.dumps(summary, sort_keys=True):
                    print("walk metrics differ from the committed baseline", file=sys.stderr)
                    return 1
            print("walk manifests and metrics reproduce byte-for-byte", file=sys.stderr)
            return 0
        return 0

    world = World()
    metrics = build_metrics(world)
    if args.poses:
        manifest = pose_census(world, args.out / "pose_manifest.json")
        if manifest is not None:
            metrics["poses"] = manifest

    failed = [check for check in metrics["checks"] if check["status"] != "pass"]
    if not args.quiet:
        for check in metrics["checks"]:
            if check["status"] != "pass":
                print(f"CHECK FAIL {check['id']}: {check['detail']}", file=sys.stderr)
        print(
            "census: rendered {:.2f}% fallback {:.2f}% | frontage served {:.2f}% longest {:.1f} m | "
            "road p95 {:.2f} m level mismatches {} | ports pos {:.3f} m".format(
                metrics["chunk_census"]["summary"]["rendered_pct"],
                metrics["chunk_census"]["summary"]["fallback_pct"],
                metrics["frontage"]["served_pct"],
                metrics["frontage"]["longest_blank_m"],
                metrics["road_agreement"]["nearest_lane_p95_m"],
                metrics["road_agreement"]["level_mismatch_samples"],
                metrics["ports"]["max_position_delta_m"],
            )
        )

    if args.check:
        committed = args.out / "metrics.json"
        if not committed.exists():
            print(f"missing committed metrics: {committed}", file=sys.stderr)
            return 2
        existing = json.loads(committed.read_text(encoding="utf-8"))
        # The pose census is optional and depends on capture artifacts.
        existing.pop("poses", None)
        metrics.pop("poses", None)
        if json.dumps(existing, sort_keys=True) != json.dumps(metrics, sort_keys=True):
            print("metrics differ from the committed baseline", file=sys.stderr)
            return 1
        print("metrics reproduce byte-for-byte", file=sys.stderr)
        return 0 if not failed else 1

    write_artifacts(metrics, args.out)
    return 0 if not failed else 1


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
