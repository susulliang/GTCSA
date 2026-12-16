#!/usr/bin/env python3
"""Build the procedural HK building-lot document for the v0.2.3 city (C2).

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
* a chunk whose C1 ``building_lots`` is zero stays a building-free waterfront
  quay: C2 meshes a quay, seawall and pier context there instead.

The document contains no world geometry, only lot parameters: the Rust
``city_chunks::archetypes`` generators turn them into chunk ``high_batches`` and
the one-mesh 4x4-atlas HLOD.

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

import hk_editor_overrides

ROOT = Path(__file__).resolve().parent.parent
METAMAP = ROOT / "assets" / "maps" / "hk_downtown" / "metamap.json"
GEOGRAPHY = ROOT / "crates" / "GTCSA" / "src" / "city_chunks" / "geography.rs"
OUTPUT = ROOT / "assets" / "maps" / "hk_downtown" / "building_lots.json"
FACADES = ROOT / "assets" / "textures" / "hk_facades"
MANIFEST = FACADES / "facades_manifest.json"
ATLAS = FACADES / "atlas" / "albedo.jpg"

SCHEMA_VERSION = 1
LOT_MARGIN_M = 3.0
SIDEWALK_CLEARANCE_M = 6.0
CHUNK_EDGE_MARGIN_M = 5.0
MAX_LOTS_PER_CHUNK = 12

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


def rasterise_roads(metamap: dict, cell_m: float = 4.0) -> dict[tuple[int, int], set[tuple[int, int]]]:
    blocked: dict[tuple[int, int], set[tuple[int, int]]] = {}
    for lane in metamap["lanes"]:
        points = lane.get("control_points") or []
        if len(points) < 2:
            continue
        clearance = lane["width_m"] * 0.5 + SIDEWALK_CLEARANCE_M
        for a, b in zip(points, points[1:]):
            ax, az = a[0], a[2]
            bx, bz = b[0], b[2]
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


def build_document() -> dict:
    geo = read_geography()
    metamap = load_metamap()
    validate_geography(geo, metamap)
    global RASTER_CACHE
    RASTER_CACHE = rasterise_roads(metamap)

    chunks = sorted(metamap["chunks"], key=lambda c: (c["coord"]["cz"], c["coord"]["cx"]))
    output_chunks = []
    for chunk in chunks:
        cx = chunk["coord"]["cx"]
        cz = chunk["coord"]["cz"]
        district = chunk["district"]
        authored = (cx, cz) in HERO_CHUNKS
        if authored:
            if chunk.get("building_lots", 0) != 0:
                raise SystemExit(f"hero chunk ({cx},{cz}) must keep building_lots = 0")
            lots = []
        else:
            rng = Rng("c2-building-lots", cx, cz, district, chunk.get("building_lots", 0))
            lots = build_chunk(chunk, district, rng)
        output_chunks.append(
            {
                "cx": cx,
                "cz": cz,
                "district": district,
                "authored": authored,
                "building_lots": chunk.get("building_lots", 0),
                "lots": lots,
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
        "generated_by": "v0.2.3 C2: tools/build_hk_chunks.py",
        "source_metamap": "assets/maps/hk_downtown/metamap.json",
        "source_geography": "crates/GTCSA/src/city_chunks/geography.rs",
        "chunk_size_m": geo["chunk_size_m"],
        "city_bounds": {"min": list(geo["bounds_min"]), "max": list(geo["bounds_max"])},
        "hero_envelope": {"min": list(geo["hero_min"]), "max": list(geo["hero_max"])},
        "hero_chunks": [{"cx": cx, "cz": cz} for cx, cz in sorted(HERO_CHUNKS, key=lambda p: (p[1], p[0]))],
        "archetypes": [{"id": ident, "label": label} for ident, label in ARCHETYPES],
        "chunks": output_chunks,
    }


def validate_document(document: dict, metamap: dict, geo: dict) -> None:
    if document.get("schema_version") != SCHEMA_VERSION:
        raise SystemExit("building_lots schema_version mismatch")
    if abs(document["chunk_size_m"] - geo["chunk_size_m"]) > 1e-4:
        raise SystemExit("building_lots chunk_size_m mismatch")
    ids = [entry["id"] for entry in document["archetypes"]]
    if ids != [ident for ident, _ in ARCHETYPES]:
        raise SystemExit("archetype table drifted from the C2 contract")
    by_coord = {(chunk["cx"], chunk["cz"]): chunk for chunk in document["chunks"]}
    if len(by_coord) != len(document["chunks"]) or len(by_coord) != len(metamap["chunks"]):
        raise SystemExit("building_lots has duplicate or missing chunks")
    meta_by_coord = {
        (chunk["coord"]["cx"], chunk["coord"]["cz"]): chunk for chunk in metamap["chunks"]
    }
    for coord, chunk in by_coord.items():
        meta = meta_by_coord.get(coord)
        if meta is None:
            raise SystemExit(f"building_lots chunk {coord} is not in the metamap")
        if chunk["district"] != meta["district"]:
            raise SystemExit(f"chunk {coord} district mismatch")
        if chunk["building_lots"] != meta.get("building_lots", 0):
            raise SystemExit(f"chunk {coord} building_lots count drifted from C1")
        if coord in HERO_CHUNKS:
            if not chunk["authored"] or chunk["lots"]:
                raise SystemExit(f"hero chunk {coord} must stay authored with zero lots")
            continue
        if chunk["authored"]:
            raise SystemExit(f"expansion chunk {coord} is wrongly marked authored")
        if chunk["building_lots"] == 0 and chunk["lots"]:
            raise SystemExit(f"waterfront chunk {coord} has building lots")
        if chunk["building_lots"] > 0 and not chunk["lots"]:
            raise SystemExit(f"chunk {coord} has density but no placed lots")
        origin_x = coord[0] * 128.0
        origin_z = coord[1] * 128.0
        for lot in chunk["lots"]:
            if lot["archetype"] not in ids:
                raise SystemExit(f"chunk {coord} lot {lot['id']} has an unknown archetype")
            width, depth = lot["size"]
            x, z = lot["center"]
            if x - width * 0.5 < origin_x - 0.01 or x + width * 0.5 > origin_x + 128.01:
                raise SystemExit(f"chunk {coord} lot {lot['id']} escapes the chunk in x")
            if z - depth * 0.5 < origin_z - 0.01 or z + depth * 0.5 > origin_z + 128.01:
                raise SystemExit(f"chunk {coord} lot {lot['id']} escapes the chunk in z")
            if lot["height_m"] <= 0.0 or lot["floors"] <= 0:
                raise SystemExit(f"chunk {coord} lot {lot['id']} has an invalid massing")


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
    return 0


if __name__ == "__main__":
    sys.exit(main())
