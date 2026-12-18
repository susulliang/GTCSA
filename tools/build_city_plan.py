#!/usr/bin/env python3
"""Compile the Chongqing CBD plan into a chunk/lot document.

This is the second-city stage of the content pipeline.  It plays the part
``tools/build_hk_chunks.py`` plays for Hong Kong, but its inputs are the
authored plan under ``map_sources/chongqing/plan`` instead of the HK metamap:

* ``schema.json``       frame, enums, lot contract, archetype rules
* ``districts.json``    chunk partition, land-use mix, density targets
* ``land_use.json``     curated zoning (also produces the facility parcels)
* ``terrain.json``      elevation bands, slope classes, support-level rule
* ``lots.json``         authored lot overrides (optional per footprint)
* ``geo/*.json``        normalized OSM import (roads, footprints, heights,
                        land use, water, DEM) read through ``tools/geo_import.py``

The output, ``map_sources/chongqing/plan/compiled/building_lots.json``, keeps
the shape the HK lot document uses (``chunks[].lots`` / ``chunks[].facilities``)
and adds the two things the Rust ``LotSpec`` boundary drops today:

* ``plan_context``        frontage, door sockets and the DEM support level;
* ``lotspec_projection``  exactly the seven ``LotSpec`` columns a compiler sees.

No HK asset is read or written, and the build is deterministic: rerunning it
writes byte-identical JSON.

Usage
-----
    python3 tools/build_city_plan.py --city chongqing
    python3 tools/build_city_plan.py --city chongqing --check
    python3 tools/build_city_plan.py --city chongqing --out /tmp/lots.json
"""

from __future__ import annotations

import argparse
import json
import math
import sys
from dataclasses import dataclass
from pathlib import Path

import city_pipeline
import geo_import

ROOT = city_pipeline.ROOT
LOT_DOC_SCHEMA_VERSION = 1
PLAN_SCHEMA_VERSION = 1
CELL_M = 4.0
SIDEWALK_CLEARANCE_M = 6.0


# ---------------------------------------------------------------------------
# Plan loading
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class Plan:
    plan_dir: Path
    schema: dict
    districts: dict
    land_use: dict
    terrain: dict
    lots: dict
    geo: geo_import.GeoImport

    @property
    def frame(self) -> dict:
        return self.schema["frame"]


def load_plan(plan_dir: Path) -> Plan:
    def read(name: str) -> dict:
        path = plan_dir / name
        if not path.exists():
            raise SystemExit(f"missing plan document {path}")
        return city_pipeline.load_json(path)

    lots_path = plan_dir / "lots.json"
    lots = city_pipeline.load_json(lots_path) if lots_path.exists() else {"lots": []}
    return Plan(
        plan_dir=plan_dir,
        schema=read("schema.json"),
        districts=read("districts.json"),
        land_use=read("land_use.json"),
        terrain=read("terrain.json"),
        lots=lots,
        geo=geo_import.load_import(plan_dir),
    )


def rel(path: Path) -> str:
    return str(path.relative_to(ROOT))


def display_path(path: Path) -> str:
    """Repository-relative when possible, absolute for ``--out`` elsewhere."""
    try:
        return str(path.relative_to(ROOT))
    except ValueError:
        return str(path)


def validate_plan_documents(plan: Plan) -> None:
    """Structural checks over the authored plan, before any geometry is built."""
    schema = plan.schema
    if schema.get("doc") != "city_plan_schema":
        raise SystemExit("schema.json doc tag mismatch")
    if schema.get("schema_version") != PLAN_SCHEMA_VERSION:
        raise SystemExit("schema.json schema_version mismatch")
    if plan.districts.get("doc") != "city_districts":
        raise SystemExit("districts.json doc tag mismatch")
    if plan.land_use.get("doc") != "city_land_use":
        raise SystemExit("land_use.json doc tag mismatch")
    if plan.terrain.get("doc") != "city_terrain":
        raise SystemExit("terrain.json doc tag mismatch")
    contract = schema.get("geo_import_contract", {})
    if (
        contract.get("crs") != geo_import.CRS
        or contract.get("layers") != list(geo_import.LAYERS)
        or contract.get("provenance_required") != list(geo_import.REQUIRED_PROVENANCE)
        or contract.get("synthetic_sources") != list(geo_import.SYNTHETIC_SOURCES)
    ):
        raise SystemExit("schema.json#geo_import_contract drifted from tools/geo_import.py")

    ids = {district["id"] for district in plan.districts["districts"]}
    if ids != set(schema["enums"]["district_ids"]):
        raise SystemExit("districts.json ids drifted from schema.json#enums.district_ids")
    land_use_classes = set(schema["enums"]["land_use_classes"])
    if set(plan.land_use["classes"]) != land_use_classes:
        raise SystemExit("land_use.json classes drifted from schema.json")
    if plan.land_use["priority"] != schema["land_use_priority"]:
        raise SystemExit("land_use.json priority drifted from schema.json")

    chunks = [
        [int(cx), int(cz)]
        for district in plan.districts["districts"]
        for cx, cz in district["chunks"]
    ]
    frame = plan.frame
    expected = {
        (cx, cz)
        for cx in range(int(frame["chunks_x"]))
        for cz in range(int(frame["chunks_z"]))
    }
    if {tuple(coord) for coord in chunks} != expected:
        raise SystemExit("district chunk lists do not partition the frame")
    if len(chunks) != len(expected):
        raise SystemExit("a chunk is claimed by more than one district")

    archetypes = set(city_pipeline.rust_archetype_ids(city_pipeline.ARCHETYPES_RS))
    terrain = {row["district"]: row for row in plan.terrain["districts"]}
    for district in plan.districts["districts"]:
        mix = district["land_use_mix"]
        if not set(mix).issubset(land_use_classes):
            raise SystemExit(f"district {district['id']} mixes an unknown land use")
        if abs(sum(mix.values()) - 1.0) > 1e-6:
            raise SystemExit(f"district {district['id']} land_use_mix does not sum to 1")
        if not set(district["archetype_weights"]).issubset(archetypes):
            raise SystemExit(f"district {district['id']} weights an unknown archetype")
        row = terrain.get(district["id"])
        if row is None:
            raise SystemExit(f"district {district['id']} has no terrain row")
        if (
            row["base_m"] != district["elevation_m"]["base"]
            or row["range_m"] != district["elevation_m"]["range"]
        ):
            raise SystemExit(f"district {district['id']} elevation drifted from terrain.json")

    plan_ids = {parcel["id"] for parcel in plan.land_use["parcels"]}
    geo_ids = {feature["id"] for feature in plan.geo.features("land_use")}
    if plan_ids != geo_ids:
        raise SystemExit(
            f"plan zoning and the geo import disagree: "
            f"plan-only {sorted(plan_ids - geo_ids)} geo-only {sorted(geo_ids - plan_ids)}"
        )
    for parcel in plan.land_use["parcels"]:
        if parcel["class"] not in land_use_classes:
            raise SystemExit(f"land-use parcel {parcel['id']} has an unknown class")
        if parcel["district"] not in ids:
            raise SystemExit(f"land-use parcel {parcel['id']} names an unknown district")
        x0, z0, x1, z1 = parcel["rect_m"]
        if not (x1 > x0 and z1 > z0):
            raise SystemExit(f"land-use parcel {parcel['id']} has a degenerate rect")

    footprint_ids = {feature["id"] for feature in plan.geo.features("footprints")}
    height_ids = {feature["footprint_id"] for feature in plan.geo.features("heights")}
    if height_ids != footprint_ids:
        raise SystemExit(
            f"every footprint needs one height record: "
            f"missing {sorted(footprint_ids - height_ids)}"
        )
    for lot in plan.lots.get("lots", []):
        if lot["footprint_id"] not in footprint_ids:
            raise SystemExit(f"authored lot {lot['id']} names a missing footprint")
        if lot["archetype"] not in archetypes:
            raise SystemExit(f"authored lot {lot['id']} names an unknown archetype")
        if lot["height_m"] <= 0.0 or lot["floors"] < 1:
            raise SystemExit(f"authored lot {lot['id']} has an invalid massing")
        frontage = lot.get("frontage")
        if frontage is not None:
            if frontage["side"] not in schema["frontage_contract"]["sides"]:
                raise SystemExit(f"authored lot {lot['id']} frontage side is invalid")
            if frontage["street_id"] not in {
                feature["id"] for feature in plan.geo.features("roads")
            }:
                raise SystemExit(f"authored lot {lot['id']} frontage street does not exist")


# ---------------------------------------------------------------------------
# Geometry helpers
# ---------------------------------------------------------------------------


def q(value: float, digits: int = 1) -> float:
    rounded = round(float(value), digits)
    return 0.0 if rounded == 0.0 else rounded


def oriented_box(points: list[tuple[float, float]]) -> tuple[tuple[float, float], tuple[float, float], float]:
    """``(center, size, yaw)`` of the minimum frame aligned to the longest edge."""
    best = None
    for a, b in zip(points, points[1:]):
        length = math.hypot(b[0] - a[0], b[1] - a[1])
        if best is None or length > best[0]:
            best = (length, a, b)
    _, a, b = best
    yaw = math.atan2(b[1] - a[1], b[0] - a[0])
    yaw = snap_yaw(yaw)
    cos, sin = math.cos(yaw), math.sin(yaw)
    us = [px * cos + pz * sin for px, pz in points]
    vs = [-px * sin + pz * cos for px, pz in points]
    center_u = (min(us) + max(us)) * 0.5
    center_v = (min(vs) + max(vs)) * 0.5
    center = (center_u * cos - center_v * sin, center_u * sin + center_v * cos)
    return center, (max(us) - min(us), max(vs) - min(vs)), yaw


def snap_yaw(yaw: float) -> float:
    """Normalises yaw to ``[0, pi)`` and snaps it to the nearest cardinal."""
    yaw = yaw % math.pi
    for target in (0.0, math.pi * 0.5):
        if abs(yaw - target) < math.radians(2.0):
            return target
    if abs(yaw - math.pi) < math.radians(2.0):
        return 0.0
    return yaw


def closest_on_segment(px, pz, ax, az, bx, bz):
    dx, dz = bx - ax, bz - az
    length_sq = dx * dx + dz * dz
    if length_sq <= 1e-9:
        return ax, az, 0.0
    t = max(0.0, min(1.0, ((px - ax) * dx + (pz - az) * dz) / length_sq))
    return ax + dx * t, az + dz * t, t


def ring_samples(points: list[tuple[float, float]]) -> list[tuple[float, float]]:
    samples = []
    for a, b in zip(points, points[1:]):
        samples.append(a)
        samples.append(((a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5))
    return samples


def side_of(dx: float, dz: float) -> str:
    if abs(dx) >= abs(dz):
        return "east" if dx >= 0.0 else "west"
    return "south" if dz >= 0.0 else "north"


def point_in_ring(point, ring) -> bool:
    return geo_import.point_in_ring(point, ring)


# ---------------------------------------------------------------------------
# Terrain and land use
# ---------------------------------------------------------------------------


class Dem:
    def __init__(self, feature: dict, projection: geo_import.GeoImport):
        self.cols = int(feature["cols"])
        self.rows = int(feature["rows"])
        self.cell = float(feature["cell_size_m"])
        self.heights = [float(value) for value in feature["heights_m"]]
        self.origin = projection.project(*feature["origin"])

    def sample(self, x: float, z: float) -> float:
        gx = min(max((x - self.origin[0]) / self.cell, 0.0), self.cols - 1.0)
        gz = min(max((z - self.origin[1]) / self.cell, 0.0), self.rows - 1.0)
        col, row = int(gx), int(gz)
        fx, fz = gx - col, gz - row
        c1 = min(col + 1, self.cols - 1)
        r1 = min(row + 1, self.rows - 1)

        def height(c, r):
            return self.heights[r * self.cols + c]

        top = height(col, row) * (1.0 - fx) + height(c1, row) * fx
        bottom = height(col, r1) * (1.0 - fx) + height(c1, r1) * fx
        return top * (1.0 - fz) + bottom * fz


def land_use_class_at(point, parcels: list[dict], priority: list[str]) -> str | None:
    ranking = {cls: index for index, cls in enumerate(priority)}
    matches = [
        parcel["class"]
        for parcel in parcels
        if rect_contains(parcel["rect_m"], point)
    ]
    if not matches:
        return None
    return min(matches, key=lambda cls: ranking.get(cls, len(ranking)))


def rect_contains(rect: list[float], point) -> bool:
    x0, z0, x1, z1 = rect
    return x0 <= point[0] <= x1 and z0 <= point[1] <= z1


def archetype_for(land_use: str | None, height_m: float, rules: list[dict]) -> str | None:
    for rule in rules:
        if land_use in rule["land_use"] and height_m >= rule["min_height_m"]:
            return rule["archetype"]
    return None


# ---------------------------------------------------------------------------
# Buildable-land raster (water + road corridor + sidewalk), like HK D6
# ---------------------------------------------------------------------------


def buildable_area(cx: int, cz: int, blocked: set[tuple[int, int]], frame: dict) -> float:
    chunk = float(frame["chunk_size_m"])
    origin_x, origin_z = cx * chunk, cz * chunk
    free = 0
    for ix in range(int(origin_x / CELL_M), int((origin_x + chunk) / CELL_M)):
        for iz in range(int(origin_z / CELL_M), int((origin_z + chunk) / CELL_M)):
            if (ix, iz) not in blocked:
                free += 1
    return free * CELL_M * CELL_M


def block_cells(
    roads: list[dict], water: list[dict], frame: dict
) -> set[tuple[int, int]]:
    """4 m cells a carriageway, its sidewalk or water covers.

    A cell is blocked when its centre lies inside the corridor, or when the cell
    box can touch it (half a cell of slack), which is accurate to the 4 m grid
    instead of the over-square expansion a naive reach loop produces.
    """
    blocked: set[tuple[int, int]] = set()
    max_x = float(frame["bounds_m"]["max"][0])
    max_z = float(frame["bounds_m"]["max"][1])
    for road in roads:
        clearance = road["width_m"] * 0.5 + SIDEWALK_CLEARANCE_M
        reach = clearance + CELL_M * 0.5
        for (ax, az), (bx, bz) in zip(road["points"], road["points"][1:]):
            x0 = min(ax, bx) - reach
            x1 = max(ax, bx) + reach
            z0 = min(az, bz) - reach
            z1 = max(az, bz) + reach
            for ix in range(math.floor(x0 / CELL_M), math.ceil(x1 / CELL_M) + 1):
                for iz in range(math.floor(z0 / CELL_M), math.ceil(z1 / CELL_M) + 1):
                    qx, qz, _ = closest_on_segment(
                        (ix + 0.5) * CELL_M,
                        (iz + 0.5) * CELL_M,
                        ax,
                        az,
                        bx,
                        bz,
                    )
                    if math.hypot((ix + 0.5) * CELL_M - qx, (iz + 0.5) * CELL_M - qz) <= reach:
                        blocked.add((ix, iz))
    for ix in range(int(max_x / CELL_M)):
        for iz in range(int(max_z / CELL_M)):
            centre = ((ix + 0.5) * CELL_M, (iz + 0.5) * CELL_M)
            if any(point_in_ring(centre, body["ring"]) for body in water):
                blocked.add((ix, iz))
    return blocked


# ---------------------------------------------------------------------------
# Compile
# ---------------------------------------------------------------------------


def compile_document(plan: Plan) -> dict:
    frame = plan.frame
    chunk = float(frame["chunk_size_m"])
    chunks_x, chunks_z = int(frame["chunks_x"]), int(frame["chunks_z"])
    city_min = [float(value) for value in frame["bounds_m"]["min"]]
    city_max = [float(value) for value in frame["bounds_m"]["max"]]

    archetypes = set(city_pipeline.rust_archetype_ids(city_pipeline.ARCHETYPES_RS))
    content_kinds = set(city_pipeline.rust_content_kind_ids(city_pipeline.ARCHETYPES_RS))

    district_by_chunk: dict[tuple[int, int], dict] = {}
    for district in plan.districts["districts"]:
        for cx, cz in district["chunks"]:
            district_by_chunk[(int(cx), int(cz))] = district

    roads = [
        {
            "id": feature["id"],
            "class": feature["class"],
            "width_m": float(feature["width_m"]),
            "points": plan.geo.project_points(feature["points"]),
        }
        for feature in plan.geo.features("roads")
    ]
    water = [
        {
            "id": feature["id"],
            "kind": feature["kind"],
            "level_m": float(feature["level_m"]),
            "ring": plan.geo.project_points(feature["ring"]),
        }
        for feature in plan.geo.features("water")
    ]
    heights = {
        feature["footprint_id"]: feature for feature in plan.geo.features("heights")
    }
    dem_feature = plan.geo.features("dem")[0]
    dem = Dem(dem_feature, plan.geo)
    parcels = plan.land_use["parcels"]
    priority = plan.schema["land_use_priority"]
    facility_map = plan.schema["facility_by_land_use"]
    overrides = {lot["footprint_id"]: lot for lot in plan.lots.get("lots", [])}

    roads_with_station = []
    for road in roads:
        station = 0.0
        segments = []
        for a, b in zip(road["points"], road["points"][1:]):
            length = math.hypot(b[0] - a[0], b[1] - a[1])
            segments.append({"a": a, "b": b, "start": station, "length": length})
            station += length
        roads_with_station.append({**road, "segments": segments})

    lots: list[dict] = []
    max_frontage = float(plan.schema["frontage_contract"]["max_distance_m"])
    for feature in plan.geo.features("footprints"):
        ring = plan.geo.project_points(feature["ring"])
        center, size, yaw = oriented_box(ring)
        cx = int(math.floor(center[0] / chunk))
        cz = int(math.floor(center[1] / chunk))
        district = district_by_chunk.get((cx, cz))
        if district is None:
            continue
        override = overrides.get(feature["id"])
        height_record = heights.get(feature["id"])
        if height_record is None:
            raise SystemExit(f"footprint {feature['id']} has no height record")
        height_m = float(override["height_m"] if override else height_record["height_m"])
        floors = int(override["floors"] if override else round(height_m / 3.6))
        floors = max(1, floors)
        land_use = land_use_class_at(center, parcels, priority)
        archetype = override.get("archetype") if override else archetype_for(land_use, height_m, plan.schema["archetype_rules"])
        if archetype is None:
            continue
        frontage = nearest_frontage(ring, center, roads_with_station, max_frontage)
        if override and override.get("frontage") is not None:
            frontage = {key: override["frontage"][key] for key in ("side", "street_id", "station_m", "build_to_m")}
        support = dem.sample(center[0], center[1])
        if override and "support_level_m" in override:
            support = float(override["support_level_m"])
        doors = override.get("door_sockets") if override else None
        if doors is None:
            doors = [] if frontage is None else [default_door(frontage)]
        lots.append(
            {
                "stable_id": override["id"] if override else feature["id"].replace(":fp:", ":lot:"),
                "source": "authored" if override else "osm_footprint",
                "chunk": [cx, cz],
                "district": district["id"],
                "kind": "building",
                "archetype": archetype,
                "land_use": land_use,
                "center": [q(center[0]), q(center[1])],
                "size": [q(size[0]), q(size[1])],
                "yaw_rad": q(yaw, 4),
                "floors": floors,
                "height_m": q(height_m),
                "ownership": "generated",
                "frontage_station_m": None if frontage is None else q(frontage["station_m"]),
                "plan_context": {
                    "support_level_m": q(support),
                    "frontage": frontage,
                    "door_sockets": doors,
                },
            }
        )

    building_lots: dict[tuple[int, int], list[dict]] = {}
    for lot in lots:
        building_lots.setdefault(tuple(lot["chunk"]), []).append(lot)

    facilities: dict[tuple[int, int], list[dict]] = {}
    for parcel in parcels:
        kind = facility_map.get(parcel["class"])
        if kind is None or kind not in content_kinds:
            continue
        x0, z0, x1, z1 = parcel["rect_m"]
        center = ((x0 + x1) * 0.5, (z0 + z1) * 0.5)
        cx, cz = int(math.floor(center[0] / chunk)), int(math.floor(center[1] / chunk))
        if (cx, cz) not in district_by_chunk:
            continue
        facilities.setdefault((cx, cz), []).append(
            {
                "kind": kind,
                "stable_id": parcel["id"],
                "land_use_id": parcel["id"],
                "land_use_class": parcel["class"],
                "center": [q(center[0]), q(center[1])],
                "size": [q(x1 - x0), q(z1 - z0)],
                "yaw_rad": 0.0,
            }
        )

    blocked = block_cells(roads, water, frame)
    output_chunks = []
    for cz in range(chunks_z):
        for cx in range(chunks_x):
            district = district_by_chunk[(cx, cz)]
            chunk_lots = sorted(building_lots.get((cx, cz), []), key=lambda lot: lot["stable_id"])
            for index, lot in enumerate(chunk_lots):
                lot["id"] = index
                lot["lotspec_projection"] = lotspec_projection(lot)
            chunk_facilities = sorted(facilities.get((cx, cz), []), key=lambda row: row["stable_id"])
            for index, facility in enumerate(chunk_facilities):
                facility["id"] = index
            buildable = buildable_area(cx, cz, blocked, frame)
            footprint = sum(lot["size"][0] * lot["size"][1] for lot in chunk_lots)
            output_chunks.append(
                {
                    "chunk_id": f"cq028:chunk:{cx},{cz}",
                    "cx": cx,
                    "cz": cz,
                    "district": district["id"],
                    "buildable_m2": q(buildable),
                    "footprint_m2": q(footprint),
                    "footprint_share": q(footprint / buildable, 4) if buildable > 0 else 0.0,
                    "target_lots": int(district["density"]["min_lots_per_chunk"]),
                    "building_lots": len(chunk_lots),
                    "lots": chunk_lots,
                    "facilities": chunk_facilities,
                }
            )

    total_lots = sum(len(row["lots"]) for row in output_chunks)
    total_facilities = sum(len(row["facilities"]) for row in output_chunks)
    return {
        "doc": "city_building_lots",
        "schema_version": LOT_DOC_SCHEMA_VERSION,
        "city": plan.schema["city"],
        "map_id": plan.schema["map_id"],
        "generated_by": f"tools/build_city_plan.py --city {plan.schema['city']}",
        "source_plan": [
            rel(plan.plan_dir / name)
            for name in ("schema.json", "districts.json", "land_use.json", "terrain.json", "lots.json")
            if (plan.plan_dir / name).exists()
        ],
        "source_geo": rel(plan.plan_dir / "geo" / "index.json"),
        "source_geography": "plan/schema.json#frame (no Rust envelope constants exist for this city yet)",
        "chunk_size_m": chunk,
        "chunks_x": chunks_x,
        "chunks_z": chunks_z,
        "city_bounds": {"min": city_min, "max": city_max},
        "projection": frame,
        "districts": [
            {"id": district["id"], "label": district["label"], "chunks": district["chunks"]}
            for district in plan.districts["districts"]
        ],
        "counts": {
            "chunks": len(output_chunks),
            "lots": total_lots,
            "facilities": total_facilities,
            "authored_lots": sum(1 for lot in lots if lot["source"] == "authored"),
            "lots_with_frontage": sum(1 for lot in lots if lot["plan_context"]["frontage"]),
            "lots_with_doors": sum(1 for lot in lots if lot["plan_context"]["door_sockets"]),
            "archetypes": sorted({lot["archetype"] for lot in lots}),
            "archetypes_known": sorted(archetypes),
            "facility_kinds": sorted({row["kind"] for chunk in output_chunks for row in chunk["facilities"]}),
        },
        "lotspec_boundary": plan.schema["lot_contract"],
        "density_contract": plan.schema["density_contract"],
        "support_level": plan.schema["support_level"],
        "chunks": output_chunks,
    }


def lotspec_projection(lot: dict) -> dict:
    """Exactly the seven columns ``LotSpec`` keeps (archetypes.rs)."""
    return {
        "id": lot["id"] if "id" in lot else None,
        "archetype": lot["archetype"],
        "center": lot["center"],
        "size": lot["size"],
        "yaw_rad": lot["yaw_rad"],
        "floors": lot["floors"],
        "height_m": lot["height_m"],
    }


def nearest_frontage(
    ring: list[tuple[float, float]], center, roads: list[dict], max_distance_m: float
) -> dict | None:
    """Closest street face within the schema distance, in street terms."""
    best = None
    for point in ring_samples(ring):
        for road in roads:
            for segment in road["segments"]:
                ax, az = segment["a"]
                bx, bz = segment["b"]
                qx, qz, t = closest_on_segment(point[0], point[1], ax, az, bx, bz)
                distance = math.hypot(point[0] - qx, point[1] - qz)
                if best is None or distance < best[0]:
                    best = (distance, road, segment, qx, qz, t)
    if best is None:
        return None
    distance, road, segment, qx, qz, t = best
    if distance > max_distance_m:
        return None
    dx, dz = qx - center[0], qz - center[1]
    length = math.hypot(dx, dz) or 1.0
    side = side_of(dx / length, dz / length)
    half_width = road["width_m"] * 0.5
    return {
        "side": side,
        "street_id": road["id"],
        "station_m": q(segment["start"] + t * segment["length"]),
        "build_to_m": q(max(0.0, distance - half_width)),
    }


def default_door(frontage: dict) -> dict:
    return {
        "station_m": frontage["station_m"],
        "width_m": 1.05,
        "clear_height_m": 2.1,
        "kind": "door",
    }


# ---------------------------------------------------------------------------
# Validation
# ---------------------------------------------------------------------------


def validate_geography(plan: Plan) -> None:
    frame = plan.frame
    chunk = float(frame["chunk_size_m"])
    chunks_x, chunks_z = int(frame["chunks_x"]), int(frame["chunks_z"])
    district_chunks: dict[tuple[int, int], str] = {}
    for district in plan.districts["districts"]:
        for cx, cz in district["chunks"]:
            coord = (int(cx), int(cz))
            if coord in district_chunks:
                raise SystemExit(f"chunk {coord} claimed by two districts")
            district_chunks[coord] = district["id"]
    expected = {(cx, cz) for cx in range(chunks_x) for cz in range(chunks_z)}
    if set(district_chunks) != expected:
        missing = sorted(expected - set(district_chunks))
        extra = sorted(set(district_chunks) - expected)
        raise SystemExit(f"district chunk partition mismatch: missing {missing} extra {extra}")


def validate_document(document: dict, plan: Plan) -> None:
    frame = plan.frame
    chunk = float(frame["chunk_size_m"])
    chunks_x, chunks_z = int(frame["chunks_x"]), int(frame["chunks_z"])
    contract = plan.schema["lot_contract"]
    archetypes = set(city_pipeline.rust_archetype_ids(city_pipeline.ARCHETYPES_RS))
    content_kinds = set(city_pipeline.rust_content_kind_ids(city_pipeline.ARCHETYPES_RS))
    road_ids = {feature["id"] for feature in plan.geo.features("roads")}
    water = [
        plan.geo.project_points(feature["ring"]) for feature in plan.geo.features("water")
    ]
    roads = [
        {
            "id": feature["id"],
            "width_m": float(feature["width_m"]),
            "points": plan.geo.project_points(feature["points"]),
        }
        for feature in plan.geo.features("roads")
    ]
    blocked = block_cells(roads, [{"ring": ring} for ring in water], frame)
    dem = Dem(plan.geo.features("dem")[0], plan.geo)
    terrain = {row["district"]: row for row in plan.terrain["districts"]}
    door_contract = plan.schema["frontage_contract"]

    if document.get("schema_version") != LOT_DOC_SCHEMA_VERSION:
        raise SystemExit("building_lots schema_version mismatch")
    if document.get("city") != plan.schema["city"]:
        raise SystemExit("building_lots city mismatch")
    if abs(float(document["chunk_size_m"]) - chunk) > 1e-4:
        raise SystemExit("building_lots chunk_size_m mismatch")
    if document["chunks_x"] != chunks_x or document["chunks_z"] != chunks_z:
        raise SystemExit("building_lots chunk grid mismatch")
    if document["lotspec_boundary"] != contract:
        raise SystemExit("lotspec_boundary drifted from schema.json#lot_contract")

    chunks = document["chunks"]
    expected_order = [(cx, cz) for cz in range(chunks_z) for cx in range(chunks_x)]
    if [(row["cx"], row["cz"]) for row in chunks] != expected_order:
        raise SystemExit("building_lots chunk coverage/order mismatch")

    stable_ids: set[str] = set()
    claims = {
        (int(cx), int(cz)): district["id"]
        for district in plan.districts["districts"]
        for cx, cz in district["chunks"]
    }
    for row in chunks:
        coord = (row["cx"], row["cz"])
        if coord not in claims:
            raise SystemExit(f"chunk {coord} is not claimed by any district")
        if row["district"] != claims[coord]:
            raise SystemExit(f"chunk {coord} district mismatch")
        ids = [lot["id"] for lot in row["lots"]]
        if ids != list(range(len(ids))):
            raise SystemExit(f"chunk {coord} lot ids are not 0..n")
        for lot in row["lots"]:
            if lot["stable_id"] in stable_ids:
                raise SystemExit(f"duplicate stable_id {lot['stable_id']}")
            stable_ids.add(lot["stable_id"])
            if lot["archetype"] not in archetypes:
                raise SystemExit(f"lot {lot['stable_id']} names unknown archetype {lot['archetype']}")
            width, depth = lot["size"]
            if width <= 0.0 or depth <= 0.0 or lot["height_m"] <= 0.0 or lot["floors"] <= 0:
                raise SystemExit(f"lot {lot['stable_id']} has an invalid massing")
            x, z = lot["center"]
            margin = 0.6
            if not (row["cx"] * chunk <= x <= row["cx"] * chunk + chunk):
                raise SystemExit(f"lot {lot['stable_id']} escapes chunk {coord} in x")
            if not (row["cz"] * chunk <= z <= row["cz"] * chunk + chunk):
                raise SystemExit(f"lot {lot['stable_id']} escapes chunk {coord} in z")
            corners = rotated_corners(x, z, width, depth, lot["yaw_rad"])
            if any(
                px < row["cx"] * chunk - margin
                or px > row["cx"] * chunk + chunk + margin
                or pz < row["cz"] * chunk - margin
                or pz > row["cz"] * chunk + chunk + margin
                for px, pz in corners
            ):
                raise SystemExit(f"lot {lot['stable_id']} footprint escapes chunk {coord}")
            if any(point_in_ring((x, z), body) for body in water):
                raise SystemExit(f"lot {lot['stable_id']} stands in water")
            if footprint_blocked(x, z, width, depth, lot["yaw_rad"], blocked):
                raise SystemExit(f"lot {lot['stable_id']} covers a road or its sidewalk")
            context = lot["plan_context"]
            if list(context) != contract["plan_context_fields"]:
                raise SystemExit(f"lot {lot['stable_id']} plan_context keys drifted")
            support = context["support_level_m"]
            band = terrain[row["district"]]["range_m"]
            if not (band[0] - 2.0 <= support <= band[1] + 2.0):
                raise SystemExit(
                    f"lot {lot['stable_id']} support {support} m is outside {row['district']} band {band}"
                )
            if abs(support - dem.sample(x, z)) > 0.2 and lot["source"] != "authored":
                raise SystemExit(f"lot {lot['stable_id']} support level drifted from the DEM")
            frontage = context["frontage"]
            if frontage is not None:
                if frontage["street_id"] not in road_ids:
                    raise SystemExit(f"lot {lot['stable_id']} frontage street does not exist")
                if frontage["side"] not in door_contract["sides"]:
                    raise SystemExit(f"lot {lot['stable_id']} frontage side is invalid")
                low, high = door_contract["build_to_range_m"]
                if not (low <= frontage["build_to_m"] <= high):
                    raise SystemExit(f"lot {lot['stable_id']} build_to is out of range")
                if lot["frontage_station_m"] != frontage["station_m"]:
                    raise SystemExit(f"lot {lot['stable_id']} frontage station drifted")
            doors = context["door_sockets"]
            if frontage is not None and not doors:
                raise SystemExit(f"lot {lot['stable_id']} has frontage but no door socket")
            for door in doors:
                if door["width_m"] != door_contract["door"]["width_m"]:
                    raise SystemExit(f"lot {lot['stable_id']} door width drifted")
                if door["clear_height_m"] != door_contract["door"]["clear_height_m"]:
                    raise SystemExit(f"lot {lot['stable_id']} door height drifted")
                if not (0.0 <= door["station_m"]):
                    raise SystemExit(f"lot {lot['stable_id']} door station is invalid")
            projection = lot["lotspec_projection"]
            if list(projection) != contract["lotspec_fields"]:
                raise SystemExit(f"lot {lot['stable_id']} lotspec projection keys drifted")
            for field in ("archetype", "center", "size", "yaw_rad", "floors", "height_m"):
                if projection[field] != lot[field]:
                    raise SystemExit(f"lot {lot['stable_id']} lotspec projection changed {field}")
            if projection["id"] not in (lot["id"], None):
                raise SystemExit(f"lot {lot['stable_id']} lotspec projection id drifted")
        for facility in row["facilities"]:
            if facility["kind"] not in content_kinds:
                raise SystemExit(f"facility {facility['stable_id']} kind is unknown")
            x, z = facility["center"]
            width, depth = facility["size"]
            if not (row["cx"] * chunk <= x <= row["cx"] * chunk + chunk):
                raise SystemExit(f"facility {facility['stable_id']} escapes chunk {coord} in x")
            if not (row["cz"] * chunk <= z <= row["cz"] * chunk + chunk):
                raise SystemExit(f"facility {facility['stable_id']} escapes chunk {coord} in z")
            if width * 0.5 > chunk * 0.5 or depth * 0.5 > chunk * 0.5:
                raise SystemExit(f"facility {facility['stable_id']} is larger than a chunk")
            if footprint_blocked(x, z, width, depth, 0.0, blocked):
                raise SystemExit(f"facility {facility['stable_id']} covers a road or its sidewalk")
        if row["building_lots"] != len(row["lots"]):
            raise SystemExit(f"chunk {coord} building_lots count drifted")

    counts = document["counts"]
    if counts["lots"] != len(stable_ids):
        raise SystemExit("building_lots count drifted from the chunk rows")
    if counts["facilities"] != sum(len(row["facilities"]) for row in chunks):
        raise SystemExit("facility count drifted from the chunk rows")
    if not set(counts["archetypes"]).issubset(archetypes):
        raise SystemExit("compiled archetype census names an unknown archetype")
    validate_density(document, plan)


def validate_density(document: dict, plan: Plan) -> None:
    """Every district's footprint share must stay inside its own plan band."""
    density = district_density(document)
    for district in plan.districts["districts"]:
        row = density.get(district["id"])
        if row is None:
            raise SystemExit(f"district {district['id']} has no chunks")
        low, high = district["density"]["footprint_share"]
        if not (low <= row["footprint_share"] <= high):
            raise SystemExit(
                f"district {district['id']} footprint share {row['footprint_share'] * 100:.1f}% "
                f"is outside its {low * 100:.0f}-{high * 100:.0f}% band"
            )


def footprint_blocked(
    x: float, z: float, width: float, depth: float, yaw: float, blocked: set[tuple[int, int]]
) -> bool:
    """True when the rotated footprint samples a blocked 4 m cell.

    The lattice runs in the parcel's own frame and is inset by half a metre, so
    a facade that touches a kerb cell boundary is not reported as covering the
    carriageway.
    """
    cos, sin = math.cos(yaw), math.sin(yaw)
    hx = max(width * 0.5 - 0.5, 0.0)
    hz = max(depth * 0.5 - 0.5, 0.0)
    u = -hx
    while u <= hx + 1e-6:
        v = -hz
        while v <= hz + 1e-6:
            px = x + u * cos - v * sin
            pz = z + u * sin + v * cos
            if (math.floor(px / CELL_M), math.floor(pz / CELL_M)) in blocked:
                return True
            v += 2.0
        u += 2.0
    return False


def rotated_corners(x: float, z: float, width: float, depth: float, yaw: float):
    cos, sin = math.cos(yaw), math.sin(yaw)
    hx, hz = width * 0.5, depth * 0.5
    return [
        (x + px * cos - pz * sin, z + px * sin + pz * cos)
        for px, pz in ((-hx, -hz), (hx, -hz), (hx, hz), (-hx, hz))
    ]


def district_density(document: dict) -> dict[str, dict]:
    rows: dict[str, dict] = {}
    for chunk in document["chunks"]:
        row = rows.setdefault(
            chunk["district"], {"buildable_m2": 0.0, "footprint_m2": 0.0, "lots": 0, "chunks": 0}
        )
        row["buildable_m2"] += chunk["buildable_m2"]
        row["footprint_m2"] += chunk["footprint_m2"]
        row["lots"] += len(chunk["lots"])
        row["chunks"] += 1
    for row in rows.values():
        row["footprint_share"] = round(
            row["footprint_m2"] / row["buildable_m2"], 4
        ) if row["buildable_m2"] > 0 else 0.0
    return rows


def summary(document: dict) -> str:
    counts = document["counts"]
    density = district_density(document)
    shares = ", ".join(
        f"{district} {row['footprint_share'] * 100:.1f}%/{row['lots']} lots"
        for district, row in sorted(density.items())
    )
    return (
        f"chongqing: {counts['chunks']} chunks, {counts['lots']} lots "
        f"({counts['authored_lots']} authored), {counts['facilities']} facilities, "
        f"{counts['lots_with_frontage']} frontage rows, {counts['lots_with_doors']} with doors\n"
        f"  density: {shares}"
    )


def import_report(plan: Plan) -> tuple[dict, list[dict]]:
    rows = geo_import.validate_import(plan.plan_dir)
    bad = geo_import.failures(rows)
    report = {
        "doc": "geo_import_report",
        "schema_version": 1,
        "city": plan.schema["city"],
        "generated_by": "tools/build_city_plan.py --city chongqing",
        "layers": {
            layer: {
                "count": len(plan.geo.features(layer)),
                "license": plan.geo.provenance(layer)["license"],
                "source": plan.geo.provenance(layer)["source"],
            }
            for layer in geo_import.LAYERS
        },
        "checks": len(rows),
        "failures": bad,
    }
    return report, bad


def write_import_report(plan: Plan, path: Path) -> list[dict]:
    report, bad = import_report(plan)
    city_pipeline.write_json(path, report)
    return bad


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    city_pipeline.add_city_argument(parser)
    parser.add_argument("--check", action="store_true", help="validate the committed document instead of rebuilding")
    parser.add_argument("--out", type=Path, default=None, help="write the compiled document here")
    args = parser.parse_args(argv)

    profile = city_pipeline.profile(args.city)
    if profile.id != "chongqing":
        parser.error(
            f"city {profile.id!r} is owned by its own generators; "
            "use tools/validate_city_plan.py to check it read-only"
        )

    plan = load_plan(profile.plan_dir)
    validate_plan_documents(plan)
    validate_geography(plan)
    output = args.out or profile.plan_dir / "compiled" / "building_lots.json"

    geo_rows = geo_import.validate_import(profile.plan_dir)
    if geo_import.failures(geo_rows):
        for row in geo_import.failures(geo_rows):
            print(f"[geo] {row['layer']} {row['code']}: {row['detail']}", file=sys.stderr)
        return 1

    if args.check:
        if not output.exists():
            print(f"[city] missing {output}", file=sys.stderr)
            return 1
        document = city_pipeline.load_json(output)
        validate_document(document, plan)
        fresh = compile_document(plan)
        if json.dumps(document, indent=1) != json.dumps(fresh, indent=1):
            print("[city] committed document drifted from a fresh compile", file=sys.stderr)
            return 1
        if args.out is None:
            report_path = profile.plan_dir / "compiled" / "import_report.json"
            expected_report, _ = import_report(plan)
            if not report_path.exists():
                print(f"[city] missing {report_path}", file=sys.stderr)
                return 1
            committed = city_pipeline.load_json(report_path)
            if json.dumps(committed, indent=1) != json.dumps(expected_report, indent=1):
                print("[city] import_report.json drifted from the geo import", file=sys.stderr)
                return 1
        print(summary(document))
        return 0

    document = compile_document(plan)
    validate_document(document, plan)
    city_pipeline.write_json(output, document)
    if args.out is None:
        report_path = profile.plan_dir / "compiled" / "import_report.json"
        bad = write_import_report(plan, report_path)
        print(f"wrote {report_path.relative_to(ROOT)} ({len(bad)} geo failure(s))")
    print(
        f"wrote {display_path(output)} "
        f"({output.stat().st_size / 1024:.0f} KiB)"
    )
    print(summary(document))
    return 0


if __name__ == "__main__":
    sys.exit(main())
