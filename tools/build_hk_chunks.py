#!/usr/bin/env python3
"""Build the procedural HK building-lot document for the v0.2.4 city (C2 + D6).

Inputs
------
* ``assets/maps/hk_downtown/metamap.json`` — the C1 city document: chunk grid,
  districts, ``building_lots`` density and the road centrelines that the lots
  must not cover.
* ``crates/GTCSA/src/city_chunks/geography.rs`` — the authoritative envelope
  constants (``CITY_BOUNDS_MIN/MAX``, ``CITY_CHUNK_SIZE_M``, ``CITY_CHUNKS_X/Z``
  and ``HERO_ENVELOPE_MIN/MAX``).  They are parsed from Rust, not duplicated
  here, so the lot grid can never drift from the playback envelope.

Output
------
``assets/maps/hk_downtown/building_lots.json`` — a deterministic, committed
document consumed by ``crates/GTCSA/src/city_chunks/mod.rs``:

* 60 chunks (``10 x 6``); the four C1 hero chunks are marked ``authored`` with
  zero generated lots, so the authored ``map_hk_cyberpunk`` geometry is never
  touched or duplicated;
* every other chunk carries explicit lots (archetype id, centre, footprint,
  yaw, storey count and height), placed on a jittered lattice that rejects the
  road corridors, the sidewalk clearance and any overlapping neighbour;
* **D6 fill-out** keeps every existing lot and appends new parcels until the
  chunk reaches the plan's 20-45% building footprint target over buildable land
  and the district lot-count floor (6 in Central / Sheung Wan / Wan Chai, 4 in
  Admiralty / Mid-Levels).  The committed Des Voeux seam chunk is the D5
  signed slice and is left untouched here; the Rust world compiler owns its
  re-cut, its street-frame facilities and its D6 fill so the signed geometry
  cannot drift;
* every generated chunk also carries at least one ``facilities`` row from the
  eight non-building content kinds in ``city_chunks/archetypes.rs`` (pocket
  park, plaza, tram stop, police station, fire station, clinic, public toilet,
  pier promenade), so no expanded chunk is an empty block and every district
  owns a park and a civic facility;
* a chunk whose C1 ``building_lots`` is zero stays a building-free waterfront
  quay: it receives pier/park facilities instead of buildings and records the
  ``waterfront: no buildable land`` exception in the compiled density table.

The document contains no world geometry, only lot parameters: the Rust
``city_chunks::archetypes`` generators turn them into chunk ``high_batches`` and
the one-mesh 4x4-atlas HLOD.  The D6 pass is deterministic (seeded SHA-256
lattice, no Python hash randomisation) and reruns byte-identically.

Usage
-----
    python3 tools/build_hk_chunks.py             # generate + self-check
    python3 tools/build_hk_chunks.py --check     # validate the committed file
    python3 tools/build_hk_chunks.py --check --overrides path/to/editor_overrides.json
    python3 tools/build_hk_chunks.py --atlas     # rebuild the 1024^2 facade atlas

``--check`` also validates ``assets/maps/hk_downtown/editor_overrides.json``
when it exists (schema in ``tools/hk_editor_overrides.py``); an absent patch
passes with a notice.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import re
import subprocess
import sys
from pathlib import Path

import city_pipeline
import hk_editor_overrides

ROOT = Path(__file__).resolve().parent.parent
#: The HK profile resolves to exactly the committed HK paths this generator has
#: always used; ``--city`` below only lets tooling state that explicitly.
PROFILE = city_pipeline.HK
METAMAP = PROFILE.metamap
GEOGRAPHY = PROFILE.geography_rs
OUTPUT = PROFILE.building_lots
FACADES = ROOT / "assets" / "textures" / "hk_facades"
MANIFEST = FACADES / "facades_manifest.json"
ATLAS = FACADES / "atlas" / "albedo.jpg"

SCHEMA_VERSION = 2
LOT_MARGIN_M = 3.0
SIDEWALK_CLEARANCE_M = 6.0
CHUNK_EDGE_MARGIN_M = 5.0
MAX_LOTS_PER_CHUNK = 12

# ---------------------------------------------------------------------------
# D6 fill-out contract (roadmap v0.2.4 section 5, D6)
# ---------------------------------------------------------------------------

#: The Des Voeux seam chunk is the D5 signed slice: ``city_chunks::district_plan``
#: owns its corridor re-cut, its street-frame facilities and its own D6 fill, so
#: this generator never appends to it.  Any drift is caught by the Rust seam
#: tests, which compile the committed seam parcels.
SEAM_CHUNK = (-2, -1)

#: District floor for occupied building lots on a buildable generated chunk.
D6_MIN_OCCUPIED_LOTS = {
    "central": 6,
    "sheung_wan": 6,
    "wan_chai": 6,
    "admiralty": 4,
    "mid_levels": 4,
}

#: Building footprint share of *buildable land* (chunk area minus the road
#: corridors and their sidewalk), per D6.
D6_FOOTPRINT_MIN = 0.20
D6_FOOTPRINT_MAX = 0.45
#: Planning target the fill pass aims at, so later float quantisation and the
#: compiler's 2 m ground query stay comfortably inside the band.
D6_FOOTPRINT_TARGET = 0.24

#: Gap kept between two parcels (or a parcel and a facility).  Hong Kong
#: shophouses share party walls, so half a metre is enough to stop z-fighting
#: and still lets the fill pack the pockets the 6 m sidewalk leaves.
D6_PARCEL_GAP_M = 0.5

D6_CELL_M = 4.0
D6_FACILITY_CELL_M = 2.0

#: Footprint (metres) of each non-building content kind.  The eight kinds are
#: the ``ContentKind`` enum in ``city_chunks/archetypes.rs``; they all sample an
#: existing facade-atlas tile instead of adding a new bitmap.
FACILITY_SIZES = {
    "pocket_park": (18.0, 12.0),
    "plaza": (18.0, 10.0),
    "tram_stop": (16.0, 3.0),
    "police_station": (18.0, 14.0),
    "fire_station": (16.0, 12.0),
    "clinic": (14.0, 11.0),
    "public_toilet": (6.0, 6.0),
    "pier_promenade": (40.0, 10.0),
}
FACILITY_KINDS = tuple(FACILITY_SIZES)
PARKS = ("pocket_park", "plaza")
CIVIC = ("police_station", "fire_station", "clinic", "public_toilet")

#: One facility kind per generated chunk, cycled per district.  Every list
#: starts with a park and contains at least one civic kind, so the district
#: contract holds without a second pass; the waterfront override below replaces
#: the first slot with a pier promenade.
DISTRICT_FACILITY_CYCLE = {
    "central": (
        "police_station",
        "pocket_park",
        "plaza",
        "clinic",
        "tram_stop",
        "fire_station",
        "public_toilet",
        "pocket_park",
    ),
    "sheung_wan": (
        "pocket_park",
        "police_station",
        "plaza",
        "clinic",
        "public_toilet",
        "pocket_park",
        "fire_station",
        "plaza",
    ),
    "admiralty": (
        "plaza",
        "fire_station",
        "pocket_park",
        "clinic",
        "tram_stop",
        "public_toilet",
        "police_station",
        "pocket_park",
    ),
    "wan_chai": (
        "pocket_park",
        "clinic",
        "plaza",
        "public_toilet",
        "tram_stop",
        "pocket_park",
        "police_station",
        "plaza",
        "clinic",
        "pocket_park",
        "fire_station",
        "plaza",
        "public_toilet",
        "pocket_park",
        "clinic",
        "plaza",
        "tram_stop",
        "pocket_park",
        "plaza",
        "public_toilet",
    ),
    "mid_levels": (
        "pocket_park",
        "clinic",
        "plaza",
        "public_toilet",
        "pocket_park",
        "police_station",
        "plaza",
        "clinic",
        "pocket_park",
        "public_toilet",
        "plaza",
        "fire_station",
        "pocket_park",
        "clinic",
        "plaza",
        "public_toilet",
    ),
}

#: Waterfront facility cycle: the first quay chunk gets the pier, the rest get
#: open space so a water chunk never reads as an empty slab.
WATERFRONT_FACILITY_CYCLE = ("pier_promenade", "pocket_park", "plaza")

ARCHETYPES = [
    ("brutalist_financial_tower", "Brutalist financial tower"),
    ("tong_lau_shophouse", "Tong Lau shophouse"),
    ("neon_cyber_arcade", "Neon cyber-arcade / wet market"),
    ("steel_glass_footbridge", "Steel-glass footbridge tube"),
    ("colonial_bank_colonnade", "Colonial bank colonnade"),
    ("glass_curtain_wall_tower", "Glass curtain-wall tower"),
    ("mid_rise_residential", "Mid-rise residential mansion"),
    ("elevated_flyover_pylon", "Elevated flyover pylons"),
    ("alley_shophouse", "Alley shophouse"),
    ("waterfront_warehouse", "Waterfront warehouse"),
]

# Per-archetype footprint (min/max metres), storey range and total height range.
ARCHETYPE_SHAPE = {
    "brutalist_financial_tower": ((22.0, 30.0), (20.0, 26.0), (40, 70), (140.0, 245.0)),
    "tong_lau_shophouse": ((12.0, 19.0), (14.0, 22.0), (4, 6), (12.0, 20.0)),
    "neon_cyber_arcade": ((16.0, 26.0), (14.0, 22.0), (8, 14), (18.0, 34.0)),
    "steel_glass_footbridge": ((26.0, 40.0), (7.0, 10.0), (3, 4), (11.0, 15.0)),
    "colonial_bank_colonnade": ((18.0, 26.0), (16.0, 22.0), (3, 4), (12.0, 17.0)),
    "glass_curtain_wall_tower": ((20.0, 30.0), (18.0, 26.0), (28, 50), (110.0, 230.0)),
    "mid_rise_residential": ((12.0, 18.0), (14.0, 20.0), (18, 32), (55.0, 100.0)),
    "elevated_flyover_pylon": ((34.0, 46.0), (8.0, 11.0), (1, 2), (7.0, 9.0)),
    "alley_shophouse": ((9.0, 14.0), (10.0, 16.0), (3, 5), (10.0, 17.0)),
    "waterfront_warehouse": ((20.0, 30.0), (16.0, 24.0), (2, 3), (10.0, 16.0)),
}

DISTRICT_WEIGHTS = {
    "sheung_wan": {
        "tong_lau_shophouse": 5,
        "alley_shophouse": 3,
        "colonial_bank_colonnade": 2,
        "mid_rise_residential": 2,
        "waterfront_warehouse": 1,
    },
    "central": {
        "brutalist_financial_tower": 4,
        "glass_curtain_wall_tower": 4,
        "steel_glass_footbridge": 2,
        "colonial_bank_colonnade": 1,
        "mid_rise_residential": 1,
    },
    "admiralty": {
        "glass_curtain_wall_tower": 4,
        "brutalist_financial_tower": 3,
        "steel_glass_footbridge": 2,
        "elevated_flyover_pylon": 2,
        "mid_rise_residential": 1,
    },
    "wan_chai": {
        "neon_cyber_arcade": 4,
        "tong_lau_shophouse": 3,
        "alley_shophouse": 2,
        "mid_rise_residential": 2,
        "waterfront_warehouse": 1,
    },
    "mid_levels": {
        "mid_rise_residential": 4,
        "alley_shophouse": 2,
        "elevated_flyover_pylon": 2,
        "colonial_bank_colonnade": 1,
    },
}

HERO_CHUNKS = {(-1, -1), (0, -1), (-1, 0), (0, 0)}


# ---------------------------------------------------------------------------
# Geography parsing (single source of truth = Rust constants)
# ---------------------------------------------------------------------------


def parse_vec3_const(source: str, name: str) -> tuple[float, float, float]:
    match = re.search(
        rf"pub const {name}: Vec3 = Vec3::new\(\s*([-0-9.]+)\s*,\s*([-0-9.]+)\s*,\s*([-0-9.]+)\s*\)",
        source,
    )
    if not match:
        raise SystemExit(f"geometry: could not parse Vec3 constant {name}")
    return tuple(float(value) for value in match.groups())


def parse_f32_const(source: str, name: str) -> float:
    match = re.search(rf"pub const {name}: f32 = ([-0-9.]+);", source)
    if not match:
        raise SystemExit(f"geometry: could not parse f32 constant {name}")
    return float(match.group(1))


def parse_i16_const(source: str, name: str) -> int:
    match = re.search(rf"pub const {name}: i16 = ([-0-9]+);", source)
    if not match:
        raise SystemExit(f"geometry: could not parse i16 constant {name}")
    return int(match.group(1))


def read_geography() -> dict:
    source = GEOGRAPHY.read_text(encoding="utf-8")
    return {
        "bounds_min": parse_vec3_const(source, "CITY_BOUNDS_MIN"),
        "bounds_max": parse_vec3_const(source, "CITY_BOUNDS_MAX"),
        "chunk_size_m": parse_f32_const(source, "CITY_CHUNK_SIZE_M"),
        "chunks_x": parse_i16_const(source, "CITY_CHUNKS_X"),
        "chunks_z": parse_i16_const(source, "CITY_CHUNKS_Z"),
        "hero_min": parse_vec3_const(source, "HERO_ENVELOPE_MIN"),
        "hero_max": parse_vec3_const(source, "HERO_ENVELOPE_MAX"),
    }


# ---------------------------------------------------------------------------
# Deterministic RNG (no Python hash randomisation)
# ---------------------------------------------------------------------------


class Rng:
    def __init__(self, *seed_parts: object) -> None:
        digest = hashlib.sha256("|".join(str(part) for part in seed_parts).encode()).digest()
        self.state = int.from_bytes(digest[:8], "little") or 1

    def next_u64(self) -> int:
        x = self.state
        x ^= (x << 13) & 0xFFFF_FFFF_FFFF_FFFF
        x ^= x >> 7
        x ^= (x << 17) & 0xFFFF_FFFF_FFFF_FFFF
        self.state = x & 0xFFFF_FFFF_FFFF_FFFF
        return self.state

    def unit(self) -> float:
        return (self.next_u64() >> 11) / float(1 << 53)

    def range(self, lo: float, hi: float) -> float:
        return lo + (hi - lo) * self.unit()

    def int_range(self, lo: int, hi: int) -> int:
        return lo + self.next_u64() % (hi - lo + 1)

    def choice(self, weights: dict[str, int]) -> str:
        total = sum(weights.values())
        roll = self.next_u64() % total
        for key, weight in weights.items():
            if roll < weight:
                return key
            roll -= weight
        return next(iter(weights))


# ---------------------------------------------------------------------------
# Road rasterisation: lots must not cover a carriageway or its sidewalk
# ---------------------------------------------------------------------------


def lane_polyline(
    lane: dict, nodes: dict[int, dict], straight_lanes: bool = True
) -> list[tuple[float, float]]:
    """Lane centreline in plan metres.

    Most metamap lanes are straight node-to-node runs and carry no
    ``control_points``.  The D6 fill must see them, or a whole cross street reads
    as buildable land; the v0.2.3 base-lot raster deliberately saw only the
    authored polylines, and keeping that contract is what makes the committed
    base lots byte-identical across this change.
    """
    points = lane.get("control_points") or []
    if len(points) >= 2:
        return [(float(point[0]), float(point[2])) for point in points]
    if not straight_lanes:
        return []
    start = nodes.get(lane.get("from_node"))
    end = nodes.get(lane.get("to_node"))
    if start is None or end is None:
        return []
    return [
        (float(start["pos"][0]), float(start["pos"][2])),
        (float(end["pos"][0]), float(end["pos"][2])),
    ]


def rasterise_roads(
    metamap: dict, cell_m: float = 4.0, straight_lanes: bool = False
) -> dict[tuple[int, int], set[tuple[int, int]]]:
    nodes = {node["id"]: node for node in metamap["nodes"]}
    blocked: dict[tuple[int, int], set[tuple[int, int]]] = {}
    for lane in metamap["lanes"]:
        points = lane_polyline(lane, nodes, straight_lanes)
        if len(points) < 2:
            continue
        clearance = lane["width_m"] * 0.5 + SIDEWALK_CLEARANCE_M
        for a, b in zip(points, points[1:]):
            ax, az = a
            bx, bz = b
            length = math.hypot(bx - ax, bz - az)
            steps = max(1, int(length / (cell_m * 0.5)) + 1)
            for step in range(steps + 1):
                t = step / steps
                cx = ax + (bx - ax) * t
                cz = az + (bz - az) * t
                ix = math.floor(cx / cell_m)
                iz = math.floor(cz / cell_m)
                reach = int(math.ceil(clearance / cell_m)) + 1
                for dx in range(-reach, reach + 1):
                    for dz in range(-reach, reach + 1):
                        block = blocked.setdefault((ix + dx, iz + dz), set())
                        chunk_key = (math.floor((ix + dx) * cell_m / 128.0),
                                     math.floor((iz + dz) * cell_m / 128.0))
                        block.add(chunk_key)
    return blocked


def overlap(a: tuple[float, float, float, float], b: tuple[float, float, float, float]) -> bool:
    ax0, az0, ax1, az1 = a
    bx0, bz0, bx1, bz1 = b
    return ax0 < bx1 and bx0 < ax1 and az0 < bz1 and bz0 < az1


# ---------------------------------------------------------------------------
# D6 fill-out helpers: footprints, road clearance, facilities and density
# ---------------------------------------------------------------------------


def lane_segments(metamap: dict) -> list[tuple[float, float, float, float]]:
    """Every metamap lane segment as ``(ax, az, bx, bz)`` for orientation."""
    nodes = {node["id"]: node for node in metamap["nodes"]}
    segments: list[tuple[float, float, float, float]] = []
    for lane in metamap["lanes"]:
        points = lane_polyline(lane, nodes)
        for a, b in zip(points, points[1:]):
            segments.append((a[0], a[1], b[0], b[1]))
    return segments


def nearest_lane(px: float, pz: float, segments: list[tuple[float, float, float, float]]) -> tuple[float, float]:
    """``(yaw, distance)`` of the closest lane segment to a point.

    Parcels are oriented to the street they front, which is what makes the
    fill-out read as frontage instead of scattered boxes.
    """
    best_yaw = 0.0
    best_distance = float("inf")
    for ax, az, bx, bz in segments:
        dx = bx - ax
        dz = bz - az
        length_sq = dx * dx + dz * dz
        if length_sq <= 1e-9:
            continue
        t = ((px - ax) * dx + (pz - az) * dz) / length_sq
        t = max(0.0, min(1.0, t))
        qx = ax + dx * t
        qz = az + dz * t
        distance = math.hypot(px - qx, pz - qz)
        if distance < best_distance:
            best_distance = distance
            best_yaw = math.atan2(dz, dx)
    return best_yaw, best_distance


def rect_corners(px: float, pz: float, width: float, depth: float, yaw: float) -> list[tuple[float, float]]:
    sin, cos = math.sin(yaw), math.cos(yaw)
    hx, hz = width * 0.5, depth * 0.5
    return [
        (px + x * cos - z * sin, pz + x * sin + z * cos)
        for x, z in ((-hx, -hz), (hx, -hz), (hx, hz), (-hx, hz))
    ]


def aabb(points: list[tuple[float, float]]) -> tuple[float, float, float, float]:
    xs = [point[0] for point in points]
    zs = [point[1] for point in points]
    return (min(xs), min(zs), max(xs), max(zs))


def grow(box: tuple[float, float, float, float], amount: float) -> tuple[float, float, float, float]:
    return (box[0] - amount, box[1] - amount, box[2] + amount, box[3] + amount)


def footprint_blocked(
    px: float, pz: float, width: float, depth: float, yaw: float, blocked: set[tuple[int, int]]
) -> bool:
    """True when the footprint samples a road or sidewalk raster cell.

    The whole rotated footprint is sampled on a 2 m lattice, not only its
    corners: a 30 m tower must not bridge a carriageway whose cells fall
    between its corners.
    """
    x0, z0, x1, z1 = aabb(rect_corners(px, pz, width, depth, yaw))
    x = x0
    while x <= x1 + 1e-6:
        z = z0
        while z <= z1 + 1e-6:
            if (math.floor(x / D6_CELL_M), math.floor(z / D6_CELL_M)) in blocked:
                return True
            z += 2.0
        x += 2.0
    return False


def inside_chunk(
    px: float, pz: float, width: float, depth: float, yaw: float, cx: int, cz: int
) -> bool:
    origin_x = cx * 128.0
    origin_z = cz * 128.0
    # 5 cm of tolerance absorbs the 1e-4 rad yaw quantisation, whose rotated
    # footprint otherwise pokes a few micrometres past the margin.
    margin = CHUNK_EDGE_MARGIN_M - 0.05
    x0, z0, x1, z1 = aabb(rect_corners(px, pz, width, depth, yaw))
    return (
        x0 >= origin_x + margin
        and x1 <= origin_x + 128.0 - margin
        and z0 >= origin_z + margin
        and z1 <= origin_z + 128.0 - margin
    )


def buildable_area(cx: int, cz: int, blocked: set[tuple[int, int]]) -> float:
    """Chunk area whose 4 m cells are clear of every road and its sidewalk."""
    origin_x = cx * 128.0
    origin_z = cz * 128.0
    free = 0
    for ix in range(int(origin_x / D6_CELL_M), int((origin_x + 128.0) / D6_CELL_M)):
        for iz in range(int(origin_z / D6_CELL_M), int((origin_z + 128.0) / D6_CELL_M)):
            if (ix, iz) not in blocked:
                free += 1
    return free * D6_CELL_M * D6_CELL_M


def shuffled_cells(
    cx: int, cz: int, rng: Rng, step: float, margin: float
) -> list[tuple[float, float]]:
    """Deterministic seeded visit order of candidate centres inside one chunk."""
    origin_x = cx * 128.0
    origin_z = cz * 128.0
    cells = [
        (origin_x + x, origin_z + z)
        for x in (
            margin + step * 0.5 + index * step
            for index in range(int((128.0 - 2.0 * margin) / step))
        )
        for z in (
            margin + step * 0.5 + index * step
            for index in range(int((128.0 - 2.0 * margin) / step))
        )
    ]
    for index in range(len(cells) - 1, 0, -1):
        swap = rng.next_u64() % (index + 1)
        cells[index], cells[swap] = cells[swap], cells[index]
    return cells


def lot_aabb(lot: dict) -> tuple[float, float, float, float]:
    return grow(
        aabb(
            rect_corners(
                lot["center"][0], lot["center"][1], lot["size"][0], lot["size"][1], lot["yaw_rad"]
            )
        ),
        D6_PARCEL_GAP_M,
    )


def facility_aabb(facility: dict) -> tuple[float, float, float, float]:
    return grow(
        aabb(
            rect_corners(
                facility["center"][0],
                facility["center"][1],
                facility["size"][0],
                facility["size"][1],
                facility["yaw_rad"],
            )
        ),
        D6_PARCEL_GAP_M,
    )


def chunk_facility_kinds(metamap: dict) -> dict[tuple[int, int], str]:
    """One D6 facility kind per non-hero, non-seam generated chunk.

    The schedule is deterministic and district-cycled, the first waterfront
    chunk of each district takes the pier promenade, and a ``tram_stop`` is
    swapped onto a chunk that actually carries a ``tram`` lane.
    """
    hero = HERO_CHUNKS
    by_district: dict[str, list[tuple[int, int]]] = {}
    waterfront: set[tuple[int, int]] = set()
    for chunk in sorted(metamap["chunks"], key=lambda c: (c["coord"]["cz"], c["coord"]["cx"])):
        coord = (chunk["coord"]["cx"], chunk["coord"]["cz"])
        if coord in hero or coord == SEAM_CHUNK:
            continue
        by_district.setdefault(chunk["district"], []).append(coord)
        if chunk.get("building_lots", 0) == 0:
            waterfront.add(coord)

    # Chunks that physically carry a tram lane (straight node-to-node runs
    # included; most tram lanes carry no control points).
    tram_chunks: set[tuple[int, int]] = set()
    nodes = {node["id"]: node for node in metamap["nodes"]}
    for lane in metamap["lanes"]:
        if lane.get("lane_kind") != "tram":
            continue
        for x, z in lane_polyline(lane, nodes):
            tram_chunks.add((math.floor(x / 128.0), math.floor(z / 128.0)))

    plan: dict[tuple[int, int], str] = {}
    for district, coords in sorted(by_district.items()):
        cycle = DISTRICT_FACILITY_CYCLE[district]
        waterfront_slot = 0
        buildable_slot = 0
        for coord in sorted(coords, key=lambda c: (c[1], c[0])):
            if coord in waterfront:
                plan[coord] = WATERFRONT_FACILITY_CYCLE[waterfront_slot % len(WATERFRONT_FACILITY_CYCLE)]
                waterfront_slot += 1
            else:
                plan[coord] = cycle[buildable_slot % len(cycle)]
                buildable_slot += 1

    # Every district must own a park and a civic facility even after the swaps.
    for district, coords in by_district.items():
        kinds = [plan[coord] for coord in coords]
        if not any(kind in PARKS for kind in kinds):
            plan[coords[0]] = "pocket_park"
        if not any(kind in CIVIC for kind in kinds):
            target = coords[-1] if coords[-1] != coords[0] else coords[0]
            if plan[target] not in PARKS:
                target = coords[0]
            plan[target] = "clinic"

    # A tram stop must stand on a chunk that carries a tram lane.  Move each
    # stop onto the first tram-bearing chunk of its own district, swapping the
    # kind that chunk held so the one-per-chunk schedule survives.
    for district, coords in sorted(by_district.items()):
        donors = [coord for coord in coords if coord in tram_chunks and coord not in waterfront]
        for stop in [coord for coord in coords if plan[coord] == "tram_stop"]:
            if stop in tram_chunks:
                continue
            donor = next((coord for coord in donors if plan[coord] != "tram_stop"), None)
            if donor is not None:
                plan[donor], plan[stop] = plan[stop], plan[donor]
    return plan


def place_facility(
    cx: int,
    cz: int,
    kind: str,
    lots: list[dict],
    facilities: list[dict],
    rng: Rng,
    blocked: set[tuple[int, int]],
    segments: list[tuple[float, float, float, float]],
    waterfront: bool,
) -> dict | None:
    """Places one facility parcel on clear land, street-oriented when possible."""
    width, depth = FACILITY_SIZES[kind]
    cells = shuffled_cells(cx, cz, rng, D6_FACILITY_CELL_M, margin=6.0)
    if waterfront:
        # The harbour edge is the north (-z) side; scan it first.
        cells.sort(key=lambda cell: (round(cell[1], 3), round(cell[0], 3)))
    occupied = [lot_aabb(lot) for lot in lots] + [facility_aabb(facility) for facility in facilities]
    for px, pz in cells:
        # A pier deck is parallel to the quay, not to a carriageway.
        yaw = 0.0 if kind == "pier_promenade" else nearest_lane(px, pz, segments)[0]
        # Validate the exact quantised geometry that will be published, so the
        # 0.1 m / 1e-4 rad rounding cannot push a footprint into a road cell.
        px = round(px, 1)
        pz = round(pz, 1)
        yaw = round(yaw, 4)
        if not inside_chunk(px, pz, width, depth, yaw, cx, cz):
            continue
        box = grow(aabb(rect_corners(px, pz, width, depth, yaw)), D6_PARCEL_GAP_M)
        if any(overlap(box, other) for other in occupied):
            continue
        if footprint_blocked(px, pz, width, depth, yaw, blocked):
            continue
        facility = {
            "id": len(facilities),
            "kind": kind,
            "center": [px, pz],
            "size": [width, depth],
            "yaw_rad": yaw,
        }
        facilities.append(facility)
        occupied.append(facility_aabb(facility))
        return facility
    return None


def fill_chunk(
    cx: int,
    cz: int,
    district: str,
    lots: list[dict],
    facilities: list[dict],
    rng: Rng,
    blocked: set[tuple[int, int]],
    segments: list[tuple[float, float, float, float]],
    buildable: float,
) -> list[dict]:
    """Appends D6 parcels until the chunk meets its footprint and count floor.

    Existing v0.2.3 parcels are kept byte-identically and new ids continue after
    them; the fill never overlaps a kept parcel, a facility or a road corridor.
    """
    target_lots = D6_MIN_OCCUPIED_LOTS[district]
    target_area = D6_FOOTPRINT_TARGET * buildable
    footprint = sum(lot["size"][0] * lot["size"][1] for lot in lots)
    occupied = [lot_aabb(lot) for lot in lots] + [facility_aabb(facility) for facility in facilities]
    next_id = len(lots)
    # Infill repeats the block's existing facade family.  Every archetype paints
    # several materials, so letting the fill introduce new ones would multiply
    # the 130 m detail draw count; this keeps the high-batch budget bounded
    # while the citywide palette still uses all ten archetypes.
    base_archetypes = {lot["archetype"] for lot in lots}
    weights = {
        archetype: weight
        for archetype, weight in DISTRICT_WEIGHTS[district].items()
        if archetype in base_archetypes
    }
    if not weights:
        weights = DISTRICT_WEIGHTS[district]
    cells = shuffled_cells(cx, cz, rng, D6_FACILITY_CELL_M, margin=CHUNK_EDGE_MARGIN_M)
    added: list[dict] = []
    used: set[int] = set()
    attempts = 0
    for _pass in range(6):
        progressed = False
        for index, (px, pz) in enumerate(cells):
            if index in used:
                continue
            if footprint >= target_area and len(lots) >= target_lots:
                break
            attempts += 1
            if attempts > 40_000:
                break
            archetype = rng.choice(weights)
            (w_lo, w_hi), (d_lo, d_hi), (floor_lo, floor_hi), (h_lo, h_hi) = ARCHETYPE_SHAPE[archetype]
            width = round(rng.range(w_lo, w_hi), 1)
            depth = round(rng.range(d_lo, d_hi), 1)
            yaw, _ = nearest_lane(px, pz, segments)
            yaw += rng.choice({0.0: 1, 1.5708: 1})
            px = round(px, 1)
            pz = round(pz, 1)
            yaw = round(yaw, 4)
            if not inside_chunk(px, pz, width, depth, yaw, cx, cz):
                continue
            box = grow(aabb(rect_corners(px, pz, width, depth, yaw)), D6_PARCEL_GAP_M)
            if any(overlap(box, other) for other in occupied):
                continue
            if footprint_blocked(px, pz, width, depth, yaw, blocked):
                continue
            lot = {
                "id": next_id,
                "archetype": archetype,
                "center": [px, pz],
                "size": [width, depth],
                "yaw_rad": yaw,
                "floors": rng.int_range(floor_lo, floor_hi),
                "height_m": round(rng.range(h_lo, h_hi), 1),
            }
            next_id += 1
            lots.append(lot)
            added.append(lot)
            occupied.append(box)
            used.add(index)
            footprint += width * depth
            progressed = True
        if footprint >= target_area and len(lots) >= target_lots:
            break
        if not progressed:
            break
    return added


# ---------------------------------------------------------------------------
# Lot placement
# ---------------------------------------------------------------------------


def target_lot_count(building_lots: int) -> int:
    if building_lots <= 0:
        return 0
    # C1 stores the OSM parcel census; meshing every parcel would put >100
    # buildings in a 128 m block.  Compress it to a 3..12 massing count while
    # keeping density monotonic (dense Wan Chai / Mid-Levels stay denser).
    return max(3, min(MAX_LOTS_PER_CHUNK, int(round(math.sqrt(building_lots) * 0.9))))


def build_chunk(chunk: dict, district: str, rng: Rng) -> list[dict]:
    cx = chunk["coord"]["cx"]
    cz = chunk["coord"]["cz"]
    origin_x = cx * 128.0
    origin_z = cz * 128.0
    target = target_lot_count(chunk.get("building_lots", 0))
    if target == 0:
        return []

    weights = DISTRICT_WEIGHTS[district]
    occupied: list[tuple[float, float, float, float]] = []
    lots: list[dict] = []
    road_blocks = RASTER_CACHE
    cell = 4.0
    attempt = 0
    while len(lots) < target and attempt < target * 40:
        attempt += 1
        archetype = rng.choice(weights)
        (w_lo, w_hi), (d_lo, d_hi), (floor_lo, floor_hi), (h_lo, h_hi) = ARCHETYPE_SHAPE[archetype]
        width = round(rng.range(w_lo, w_hi), 1)
        depth = round(rng.range(d_lo, d_hi), 1)
        # Cardinal yaw keeps the HK street-wall reading and cheap collision.
        yaw = rng.choice({0.0: 5, math.pi * 0.5: 3, math.pi: 1, math.pi * 1.5: 1})
        if yaw in (math.pi * 0.5, math.pi * 1.5):
            width, depth = depth, width
        x = origin_x + CHUNK_EDGE_MARGIN_M + width * 0.5 + rng.range(
            0.0, 128.0 - 2.0 * CHUNK_EDGE_MARGIN_M - width
        )
        z = origin_z + CHUNK_EDGE_MARGIN_M + depth * 0.5 + rng.range(
            0.0, 128.0 - 2.0 * CHUNK_EDGE_MARGIN_M - depth
        )
        x = round(x, 1)
        z = round(z, 1)
        footprint = (x - width * 0.5, z - depth * 0.5, x + width * 0.5, z + depth * 0.5)
        if any(overlap(footprint, other) for other in occupied):
            continue

        # Sample the four corners and centre against the rasterised road mask.
        samples = [
            (footprint[0], footprint[1]),
            (footprint[0], footprint[3]),
            (footprint[2], footprint[1]),
            (footprint[2], footprint[3]),
            (x, z),
        ]
        blocked = False
        for sx, sz in samples:
            ix = math.floor(sx / cell)
            iz = math.floor(sz / cell)
            if (ix, iz) in road_blocks:
                blocked = True
                break
        if blocked:
            continue

        floors = rng.int_range(floor_lo, floor_hi)
        height = round(rng.range(h_lo, h_hi), 1)
        occupied.append(footprint)
        lots.append(
            {
                "id": len(lots),
                "archetype": archetype,
                "center": [x, z],
                "size": [width, depth],
                "yaw_rad": round(yaw, 4),
                "floors": floors,
                "height_m": height,
            }
        )
    return lots


# ---------------------------------------------------------------------------
# Document build / validation
# ---------------------------------------------------------------------------


def load_metamap() -> dict:
    return json.loads(METAMAP.read_text(encoding="utf-8"))


def validate_geography(geo: dict, metamap: dict) -> None:
    bounds = metamap["city_bounds"]
    if tuple(bounds["min"]) != geo["bounds_min"]:
        raise SystemExit(f"city_bounds.min {bounds['min']} != geography {geo['bounds_min']}")
    if tuple(bounds["max"]) != geo["bounds_max"]:
        raise SystemExit(f"city_bounds.max {bounds['max']} != geography {geo['bounds_max']}")
    if abs(bounds["chunk_size_m"] - geo["chunk_size_m"]) > 1e-4:
        raise SystemExit("metamap chunk_size_m does not match geography")
    expected_chunks = geo["chunks_x"] * geo["chunks_z"]
    if len(metamap["chunks"]) != expected_chunks:
        raise SystemExit(
            f"metamap has {len(metamap['chunks'])} chunks, geography expects {expected_chunks}"
        )
    if metamap["city_bounds"]["chunks_x"] != geo["chunks_x"]:
        raise SystemExit("metamap chunks_x does not match geography")
    if metamap["city_bounds"]["chunks_z"] != geo["chunks_z"]:
        raise SystemExit("metamap chunks_z does not match geography")


RASTER_CACHE: dict[tuple[int, int], set[tuple[int, int]]] = {}
#: Full-lane raster used by D6.  It includes the straight node-to-node lanes
#: that the v0.2.3 base-lot contract ignored, so the fill cannot build across a
#: cross street.  Base parcels keep [`RASTER_CACHE`] so they stay byte-identical.
D6_RASTER_CACHE: dict[tuple[int, int], set[tuple[int, int]]] = {}


def build_document() -> dict:
    geo = read_geography()
    metamap = load_metamap()
    validate_geography(geo, metamap)
    global RASTER_CACHE, D6_RASTER_CACHE
    RASTER_CACHE = rasterise_roads(metamap)
    D6_RASTER_CACHE = rasterise_roads(metamap, straight_lanes=True)
    segments = lane_segments(metamap)
    facility_plan = chunk_facility_kinds(metamap)

    chunks = sorted(metamap["chunks"], key=lambda c: (c["coord"]["cz"], c["coord"]["cx"]))
    output_chunks = []
    for chunk in chunks:
        cx = chunk["coord"]["cx"]
        cz = chunk["coord"]["cz"]
        district = chunk["district"]
        coord = (cx, cz)
        authored = coord in HERO_CHUNKS
        waterfront = chunk.get("building_lots", 0) == 0
        if authored:
            if not waterfront:
                raise SystemExit(f"hero chunk {coord} must keep building_lots = 0")
            lots = []
            facilities = []
            fill_start = 0
        else:
            rng = Rng("c2-building-lots", cx, cz, district, chunk.get("building_lots", 0))
            lots = build_chunk(chunk, district, rng)
            facilities = []
            fill_start = len(lots)
            if coord != SEAM_CHUNK:
                kind = facility_plan.get(coord)
                if kind is None:
                    raise SystemExit(f"chunk {coord} has no D6 facility in the schedule")
                placed = place_facility(
                    cx,
                    cz,
                    kind,
                    lots,
                    facilities,
                    Rng("d6-facility", cx, cz, district, kind),
                    D6_RASTER_CACHE,
                    segments,
                    waterfront,
                )
                if placed is None:
                    raise SystemExit(f"chunk {coord} could not place its {kind}")
                if not waterfront:
                    fill_chunk(
                        cx,
                        cz,
                        district,
                        lots,
                        facilities,
                        Rng("d6-fill", cx, cz, district, chunk.get("building_lots", 0)),
                        D6_RASTER_CACHE,
                        segments,
                        buildable_area(cx, cz, D6_RASTER_CACHE),
                    )
        buildable = 0.0 if waterfront else buildable_area(cx, cz, D6_RASTER_CACHE)
        output_chunks.append(
            {
                "cx": cx,
                "cz": cz,
                "district": district,
                "authored": authored,
                "building_lots": chunk.get("building_lots", 0),
                "buildable_m2": round(buildable, 1),
                "target_lots": 0 if waterfront else D6_MIN_OCCUPIED_LOTS[district],
                "fill_from": fill_start,
                "lots": lots,
                "facilities": facilities,
            }
        )

    # Coverage is a hard invariant: every chunk in the geography range appears.
    expected = {
        (cx, cz)
        for cx in range(int(geo["bounds_min"][0] / geo["chunk_size_m"]), int(geo["bounds_max"][0] / geo["chunk_size_m"]))
        for cz in range(int(geo["bounds_min"][2] / geo["chunk_size_m"]), int(geo["bounds_max"][2] / geo["chunk_size_m"]))
    }
    actual = {(c["cx"], c["cz"]) for c in output_chunks}
    if expected != actual:
        raise SystemExit(f"chunk coverage mismatch: missing {sorted(expected - actual)} extra {sorted(actual - expected)}")

    return {
        "schema_version": SCHEMA_VERSION,
        "generated_by": "v0.2.4 C2+D6: tools/build_hk_chunks.py",
        "source_metamap": "assets/maps/hk_downtown/metamap.json",
        "source_geography": "crates/GTCSA/src/city_chunks/geography.rs",
        "chunk_size_m": geo["chunk_size_m"],
        "city_bounds": {"min": list(geo["bounds_min"]), "max": list(geo["bounds_max"])},
        "hero_envelope": {"min": list(geo["hero_min"]), "max": list(geo["hero_max"])},
        "hero_chunks": [{"cx": cx, "cz": cz} for cx, cz in sorted(HERO_CHUNKS, key=lambda p: (p[1], p[0]))],
        "seam_chunk": {"cx": SEAM_CHUNK[0], "cz": SEAM_CHUNK[1]},
        "density_contract": {
            "min_occupied_lots": D6_MIN_OCCUPIED_LOTS,
            "footprint_min": D6_FOOTPRINT_MIN,
            "footprint_max": D6_FOOTPRINT_MAX,
            "footprint_target": D6_FOOTPRINT_TARGET,
            "buildable_note": "chunk area whose 4 m cells are clear of every metamap lane and its 6 m sidewalk",
        },
        "archetypes": [{"id": ident, "label": label} for ident, label in ARCHETYPES],
        "content_kinds": [
            {"id": kind, "label": kind.replace("_", " ").title()} for kind in FACILITY_KINDS
        ],
        "chunks": output_chunks,
    }


def validate_document(document: dict, metamap: dict, geo: dict) -> None:
    global RASTER_CACHE, D6_RASTER_CACHE
    if not RASTER_CACHE:
        RASTER_CACHE = rasterise_roads(metamap)
    if not D6_RASTER_CACHE:
        D6_RASTER_CACHE = rasterise_roads(metamap, straight_lanes=True)
    if document.get("schema_version") != SCHEMA_VERSION:
        raise SystemExit("building_lots schema_version mismatch")
    if abs(document["chunk_size_m"] - geo["chunk_size_m"]) > 1e-4:
        raise SystemExit("building_lots chunk_size_m mismatch")
    ids = [entry["id"] for entry in document["archetypes"]]
    if ids != [ident for ident, _ in ARCHETYPES]:
        raise SystemExit("archetype table drifted from the C2 contract")
    content_ids = [entry["id"] for entry in document["content_kinds"]]
    if content_ids != list(FACILITY_KINDS):
        raise SystemExit("content-kind table drifted from the D2 contract")
    by_coord = {(chunk["cx"], chunk["cz"]): chunk for chunk in document["chunks"]}
    if len(by_coord) != len(document["chunks"]) or len(by_coord) != len(metamap["chunks"]):
        raise SystemExit("building_lots has duplicate or missing chunks")
    meta_by_coord = {
        (chunk["coord"]["cx"], chunk["coord"]["cz"]): chunk for chunk in metamap["chunks"]
    }
    segments = lane_segments(metamap)
    kinds_seen: set[str] = set()
    district_kinds: dict[str, set[str]] = {}
    for coord, chunk in by_coord.items():
        meta = meta_by_coord.get(coord)
        if meta is None:
            raise SystemExit(f"building_lots chunk {coord} is not in the metamap")
        if chunk["district"] != meta["district"]:
            raise SystemExit(f"chunk {coord} district mismatch")
        if chunk["building_lots"] != meta.get("building_lots", 0):
            raise SystemExit(f"chunk {coord} building_lots count drifted from C1")
        for lot in chunk["lots"]:
            if lot["archetype"] not in ids:
                raise SystemExit(f"chunk {coord} lot {lot['id']} has an unknown archetype")
            width, depth = lot["size"]
            x, z = lot["center"]
            if lot["id"] >= chunk["fill_from"]:
                # D6 parcels are street-oriented at arbitrary angles, so their
                # rotated footprint must stay inside the chunk.
                x0, z0, x1, z1 = aabb(rect_corners(x, z, width, depth, lot["yaw_rad"]))
                if x0 < coord[0] * 128.0 - 0.01 or x1 > coord[0] * 128.0 + 128.01:
                    raise SystemExit(f"chunk {coord} D6 lot {lot['id']} escapes the chunk in x")
                if z0 < coord[1] * 128.0 - 0.01 or z1 > coord[1] * 128.0 + 128.01:
                    raise SystemExit(f"chunk {coord} D6 lot {lot['id']} escapes the chunk in z")
            else:
                # The v0.2.3 base parcels were authored on the axis-aligned
                # contract (their cardinal yaw swaps width/depth), so they keep
                # that check.
                if x - width * 0.5 < coord[0] * 128.0 - 0.01 or x + width * 0.5 > coord[0] * 128.0 + 128.01:
                    raise SystemExit(f"chunk {coord} lot {lot['id']} escapes the chunk in x")
                if z - depth * 0.5 < coord[1] * 128.0 - 0.01 or z + depth * 0.5 > coord[1] * 128.0 + 128.01:
                    raise SystemExit(f"chunk {coord} lot {lot['id']} escapes the chunk in z")
            if lot["height_m"] <= 0.0 or lot["floors"] <= 0:
                raise SystemExit(f"chunk {coord} lot {lot['id']} has an invalid massing")
        for facility in chunk["facilities"]:
            kind = facility["kind"]
            if kind not in FACILITY_SIZES:
                raise SystemExit(f"chunk {coord} facility {facility['id']} has an unknown kind")
            if facility["size"] != list(FACILITY_SIZES[kind]):
                raise SystemExit(f"chunk {coord} facility {facility['id']} size drifted")
            x, z = facility["center"]
            width, depth = facility["size"]
            yaw = facility["yaw_rad"]
            if not inside_chunk(x, z, width, depth, yaw, coord[0], coord[1]):
                raise SystemExit(f"chunk {coord} facility {facility['id']} escapes the chunk margin")
            if footprint_blocked(x, z, width, depth, yaw, D6_RASTER_CACHE):
                raise SystemExit(f"chunk {coord} facility {facility['id']} covers a road")
            kinds_seen.add(kind)
            district_kinds.setdefault(chunk["district"], set()).add(kind)

        if coord in HERO_CHUNKS:
            if not chunk["authored"] or chunk["lots"] or chunk["facilities"]:
                raise SystemExit(f"hero chunk {coord} must stay authored with zero lots/facilities")
            continue
        if chunk["authored"]:
            raise SystemExit(f"expansion chunk {coord} is wrongly marked authored")
        if chunk["building_lots"] == 0 and chunk["lots"]:
            raise SystemExit(f"waterfront chunk {coord} has building lots")
        if chunk["building_lots"] > 0 and not chunk["lots"]:
            raise SystemExit(f"chunk {coord} has density but no placed lots")
        if not chunk["lots"] and not chunk["facilities"]:
            raise SystemExit(f"chunk {coord} is an empty block")
        if coord == SEAM_CHUNK:
            # The D5 signed slice is compiled by the Rust world compiler, which
            # adds its street-frame facilities and density fill.  Only the
            # additive D6 fields must stay empty here.
            if chunk["facilities"] or not chunk["lots"] or chunk["fill_from"] != len(chunk["lots"]):
                raise SystemExit(f"seam chunk {coord} must stay untouched by D6")
            continue
        if not chunk["facilities"]:
            raise SystemExit(f"chunk {coord} has no D6 facility")
        # D6 density contract, measured over buildable land.
        buildable = buildable_area(coord[0], coord[1], D6_RASTER_CACHE)
        if chunk["fill_from"] > len(chunk["lots"]):
            raise SystemExit(f"chunk {coord} fill_from is past the lot list")
        if chunk["building_lots"] > 0:
            if abs(chunk["buildable_m2"] - buildable) > 0.5:
                raise SystemExit(f"chunk {coord} buildable_m2 drifted ({chunk['buildable_m2']} vs {buildable})")
            footprint = sum(lot["size"][0] * lot["size"][1] for lot in chunk["lots"])
            share = footprint / buildable if buildable > 0 else 0.0
            if not (D6_FOOTPRINT_MIN <= share <= D6_FOOTPRINT_MAX):
                legacy_only = all(lot["id"] < chunk["fill_from"] for lot in chunk["lots"])
                if not (share > D6_FOOTPRINT_MAX and legacy_only):
                    raise SystemExit(
                        f"chunk {coord} building footprint {share * 100:.1f}% is outside "
                        f"{D6_FOOTPRINT_MIN * 100:.0f}-{D6_FOOTPRINT_MAX * 100:.0f}%"
                    )
            if len(chunk["lots"]) < D6_MIN_OCCUPIED_LOTS[chunk["district"]]:
                raise SystemExit(
                    f"chunk {coord} has {len(chunk['lots'])} lots, below the "
                    f"{D6_MIN_OCCUPIED_LOTS[chunk['district']]} floor"
                )
            # D6 parcels may not cover a carriageway or its sidewalk.
            for lot in chunk["lots"]:
                if lot["id"] < chunk["fill_from"]:
                    continue
                if footprint_blocked(
                    lot["center"][0],
                    lot["center"][1],
                    lot["size"][0],
                    lot["size"][1],
                    lot["yaw_rad"],
                    D6_RASTER_CACHE,
                ):
                    raise SystemExit(f"chunk {coord} D6 lot {lot['id']} covers a road")
        # Nothing D6 adds may overlap: parcel/parcel, parcel/facility,
        # facility/facility.  The v0.2.3 base parcels keep their historical
        # geometry (the C2 contract checked an unrotated footprint, so a few of
        # them touch by a few centimetres); those are inventoried by the Rust
        # audit instead of being silently rewritten here.
        boxes = [
            (
                "lot",
                lot["id"],
                aabb(
                    rect_corners(
                        lot["center"][0],
                        lot["center"][1],
                        lot["size"][0],
                        lot["size"][1],
                        lot["yaw_rad"],
                    )
                ),
                lot["id"] >= chunk["fill_from"],
            )
            for lot in chunk["lots"]
        ]
        boxes += [
            (
                "facility",
                facility["id"],
                aabb(
                    rect_corners(
                        facility["center"][0],
                        facility["center"][1],
                        facility["size"][0],
                        facility["size"][1],
                        facility["yaw_rad"],
                    )
                ),
                True,
            )
            for facility in chunk["facilities"]
        ]
        for index, (kind_a, id_a, box_a, d6_a) in enumerate(boxes):
            for kind_b, id_b, box_b, d6_b in boxes[index + 1 :]:
                if not (d6_a or d6_b):
                    continue
                if overlap(box_a, box_b):
                    raise SystemExit(
                        f"chunk {coord} {kind_a} {id_a} overlaps {kind_b} {id_b}"
                    )
    if kinds_seen != set(FACILITY_KINDS):
        raise SystemExit(f"facility palette is incomplete: {sorted(set(FACILITY_KINDS) - kinds_seen)}")
    for district, kinds in sorted(district_kinds.items()):
        if not any(kind in PARKS for kind in kinds):
            raise SystemExit(f"district {district} has no park")
        if not any(kind in CIVIC for kind in kinds):
            raise SystemExit(f"district {district} has no civic facility")


def density_summary(document: dict) -> str:
    """One-line D6 evidence line for the generator and `--check`."""
    shares = []
    facilities = 0
    over = 0
    for chunk in document["chunks"]:
        facilities += len(chunk["facilities"])
        if chunk["authored"] or chunk["building_lots"] == 0:
            continue
        footprint = sum(lot["size"][0] * lot["size"][1] for lot in chunk["lots"])
        share = footprint / chunk["buildable_m2"] * 100.0
        shares.append(share)
        if share > D6_FOOTPRINT_MAX * 100.0:
            over += 1
    return (
        f"D6: {len(shares)} buildable chunks, footprint "
        f"{min(shares):.1f}-{max(shares):.1f}%, {facilities} facilities, "
        f"{over} legacy over-density exception(s)"
    )


def write_document(document: dict) -> None:
    OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    OUTPUT.write_text(json.dumps(document, indent=1) + "\n", encoding="utf-8")


def rebuild_atlas() -> None:
    manifest = json.loads(MANIFEST.read_text(encoding="utf-8"))
    ids = [entry["id"] for entry in manifest["materials"]]
    if len(ids) != 12:
        raise SystemExit(f"facade manifest must list 12 packs, found {len(ids)}")
    ATLAS.parent.mkdir(parents=True, exist_ok=True)
    command = ["ffmpeg", "-y", "-loglevel", "error"]
    for material_id in ids:
        command += ["-i", str(FACADES / material_id / "albedo.jpg")]
    for _ in range(16 - len(ids)):
        command += ["-f", "lavfi", "-i", "color=c=0x343a40:s=256x256:d=1"]
    filters = [f"[{slot}:v]scale=256:256,format=rgb24[v{slot}]" for slot in range(16)]
    layout = "|".join(f"{(slot % 4) * 256}_{(slot // 4) * 256}" for slot in range(16))
    filters.append(
        "".join(f"[v{slot}]" for slot in range(16))
        + f"xstack=inputs=16:layout={layout}:fill=black[out]"
    )
    command += [
        "-filter_complex",
        ";".join(filters),
        "-map",
        "[out]",
        "-frames:v",
        "1",
        "-q:v",
        "3",
        str(ATLAS),
    ]
    subprocess.run(command, check=True)
    print(f"atlas: wrote {ATLAS.relative_to(ROOT)} (1024x1024, 4x4 tiles)")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    city_pipeline.add_city_argument(parser, default=PROFILE.id)
    parser.add_argument("--check", action="store_true", help="validate the committed document")
    parser.add_argument("--atlas", action="store_true", help="rebuild the 4x4 facade atlas")
    parser.add_argument(
        "--overrides",
        type=Path,
        default=None,
        help="editor overrides patch applied before writing "
        f"(default: {hk_editor_overrides.DEFAULT_OVERRIDES.relative_to(ROOT)})",
    )
    parser.add_argument(
        "--out",
        type=Path,
        default=None,
        help="write the regenerated document here instead of the committed path "
        "(used by the editor/QA determinism tests)",
    )
    args = parser.parse_args()

    if args.city != PROFILE.id:
        parser.error(
            f"{Path(__file__).name} owns the {PROFILE.id!r} profile; "
            f"run tools/build_city_plan.py --city {args.city} for another city"
        )

    if args.atlas:
        rebuild_atlas()

    overrides = args.overrides or hk_editor_overrides.DEFAULT_OVERRIDES

    geo = read_geography()
    metamap = load_metamap()
    validate_geography(geo, metamap)

    if args.check:
        if not OUTPUT.exists():
            raise SystemExit(f"missing {OUTPUT.relative_to(ROOT)}")
        document = json.loads(OUTPUT.read_text(encoding="utf-8"))
        validate_document(document, metamap, geo)
        print(f"building_lots: OK ({len(document['chunks'])} chunks)")
        print(density_summary(document))
        if not hk_editor_overrides.check_and_report(
            overrides, metamap, document, explicit=args.overrides is not None
        ):
            return 1
        return 0

    document = build_document()
    validate_document(document, metamap, geo)

    # Workstream E: validate the patch against the committed pair the editor
    # saved against, then apply the absolute building records to the fresh
    # deterministic parcel layout.
    if overrides.exists() or args.overrides is not None:
        current_lots = json.loads(OUTPUT.read_text(encoding="utf-8")) if OUTPUT.exists() else None
        if not hk_editor_overrides.check_and_report(
            overrides,
            metamap,
            current_lots if current_lots is not None else document,
            explicit=args.overrides is not None,
        ):
            return 1
        if overrides.exists():
            patch = hk_editor_overrides.load_json(overrides)
            try:
                notes = hk_editor_overrides.apply_to_lots(document, patch)
            except hk_editor_overrides.OverrideApplyError as exc:
                print(f"[editor] cannot apply overrides: {exc}", file=sys.stderr)
                return 1
            print(f"[editor] applied {len(notes)} building record(s) to the lots")

    validate_document(document, metamap, geo)
    output = args.out or OUTPUT
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(document, indent=1) + "\n", encoding="utf-8")
    total = sum(len(chunk["lots"]) for chunk in document["chunks"])
    authored = sum(1 for chunk in document["chunks"] if chunk["authored"])
    print(
        f"building_lots: wrote {output} "
        f"({len(document['chunks'])} chunks, {authored} authored hero, {total} lots)"
    )
    print(density_summary(document))
    return 0


if __name__ == "__main__":
    sys.exit(main())
