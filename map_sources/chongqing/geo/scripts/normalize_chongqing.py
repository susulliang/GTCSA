#!/usr/bin/env python3
"""Normalize the clipped Chongqing OSM extract into GTCSA map documents.

The repo's map-document contract is ``CityMetaMap``
(``crates/GTCSA/src/metamap/schema.rs``) plus the ``building_lots`` document
(``tools/build_hk_chunks.py``).  This step publishes the Chongqing data in that
shape and keeps every extra field in a clearly namespaced extension, so the
existing Rust loader and the Python lot tools can read the files as they are.

Outputs (``normalized/``)
-------------------------
``chongqing_metamap.json``        schema-v3 city document (chunks, nodes, lanes,
                                  intersections, parked spawns, street table)
``chongqing_building_lots.json``  per-chunk building parcels with real footprints
``chongqing_water_landuse.json``  river/water bodies and land-use polygons
``chongqing_landmarks.json``      POIs, towers, monuments, stations, viewpoints
``chongqing_transit.json``        monorail/subway lines and stations
``chongqing_boundary.json``       administrative district boundaries + AOI union
``coverage_stats.json``           counts, coverage ratios, gap list, file hashes

Usage
-----
    python3 scripts/normalize_chongqing.py
    python3 scripts/normalize_chongqing.py --check     # validate committed files
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import json
import math
import re
import sys
from datetime import datetime, timezone
from pathlib import Path

import osmium

import aoi
import build_dem_grid as demgrid

ROOT = Path(__file__).resolve().parent.parent
RAW_PBF = ROOT / "raw" / "chongqing_aoi.osm.pbf"
RAW_AREAS = ROOT / "raw" / "chongqing_areas.json.gz"
DEM_DOC = ROOT / "normalized" / "chongqing_elevation.json"
OUT = ROOT / "normalized"

METAMAP = OUT / "chongqing_metamap.json"
LOTS = OUT / "chongqing_building_lots.json"
WATER_LANDUSE = OUT / "chongqing_water_landuse.json"
LANDMARKS = OUT / "chongqing_landmarks.json"
TRANSIT = OUT / "chongqing_transit.json"
BOUNDARY = OUT / "chongqing_boundary.json"
STATS = OUT / "coverage_stats.json"
MANIFEST_DOC = ROOT / "manifest.json"

OSM_LICENSE = {
    "license": "ODbL-1.0",
    "license_url": "https://opendatacommons.org/licenses/odbl/1-0/",
    "copyright": "© OpenStreetMap contributors",
    "attribution_url": "https://www.openstreetmap.org/copyright",
    "attribution": "map_sources/chongqing/geo/PROVENANCE.md",
}

#: Building-height fallbacks, used only when neither `height` nor
#: `building:levels` exists.  Reported as `district_median_estimate`.
DEFAULT_BUILDING_HEIGHT_M = 24.0
#: Parcel size above which an estimated height is floored at a mid-rise value.
LARGE_PARCEL_M2 = 400.0
LARGE_PARCEL_MIN_HEIGHT_M = 18.0
VERY_LARGE_PARCEL_M2 = 1200.0
VERY_LARGE_PARCEL_MIN_HEIGHT_M = 30.0
ESTIMATE_MIN_HEIGHT_M = 12.0
ESTIMATE_MAX_HEIGHT_M = 45.0
#: Observed heights used as estimate evidence: mid-rise band only.
OBSERVED_BAND_MIN_M = 9.0
OBSERVED_BAND_MAX_M = 60.0
#: Parcel rectangle (contract massing) never drops below this footprint.
MIN_FOOTPRINT_M2 = 8.0
#: Footprint simplification tolerance in metres.
FOOTPRINT_SIMPLIFY_M = 0.25
#: Road centreline simplification tolerance; 1 m keeps the carriageway shape
#: while dropping the digitising noise OSM imports carry.
ROAD_SIMPLIFY_M = 1.0
#: Area simplification tolerance for water / land use / boundaries.
AREA_SIMPLIFY_M = 1.0
BOUNDARY_SIMPLIFY_M = 3.0
#: Bridge deck clearance above the river surface used when the DEM only sees
#: water under a long bridge.
BRIDGE_CLEARANCE_M = 30.0
#: Ring radius used to take the street-level percentile of the DEM.
STREET_RING_M = 25.0

PARKED_ARCHETYPES = {
    "central": ("cq_taxi", "delivery_van", "cyber_coupe"),
    "sheung_wan": ("cq_taxi", "minibus_red", "delivery_van"),
    "admiralty": ("cq_taxi", "cyber_coupe", "delivery_van"),
    "wan_chai": ("minibus_red", "cq_taxi", "delivery_van"),
    "mid_levels": ("delivery_van", "cq_taxi", "minibus_red"),
}

CURATED_LANDMARKS = (
    ("hongyadong", "洪崖洞", "Hongyadong stilt-house complex", "landmark", 29.56370, 106.57920),
    ("jiefangbei_monument", "解放碑", "Jiefangbei monument", "monument", 29.55750, 106.57700),
    ("chaotianmen", "朝天门", "Chaotianmen gate / cruise terminal", "landmark", 29.56640, 106.58600),
    ("raffles_city", "来福士广场", "Raffles City Chongqing", "tower", 29.56500, 106.58360),
    ("liziba_station", "李子坝站", "Liziba monorail station (line 2)", "station", 29.55950, 106.55480),
    ("jiangbeizui_theatre", "重庆大剧院", "Jiangbeizui Grand Theatre", "landmark", 29.57960, 106.57560),
    ("danzishi_old_street", "弹子石老街", "Danzishi Old Street", "landmark", 29.57290, 106.59360),
    ("dongshuimen_bridge", "东水门长江大桥", "Dongshuimen Yangtze bridge", "bridge", 29.56060, 106.58360),
    ("qiansimen_bridge", "千厮门嘉陵江大桥", "Qiansimen Jialing bridge", "bridge", 29.56570, 106.58150),
    ("eling_park", "鹅岭公园", "Eling Park", "park", 29.55660, 106.54200),
)


# ---------------------------------------------------------------------------
# Small parsers
# ---------------------------------------------------------------------------


def parse_number(raw: str | None) -> float | None:
    """First number in a tag value (``'12 m'``, ``'11.5-14'``, ``'40;60'``)."""
    if not raw:
        return None
    match = re.search(r"[-+]?\d+(?:\.\d+)?", raw.replace(",", ""))
    if not match:
        return None
    try:
        return float(match.group(0))
    except ValueError:
        return None


def parse_height(tags) -> float | None:
    """``height`` tag in metres (``'120'``, ``'120 m'``, ``'88.5'``)."""
    value = parse_number(tags.get("height"))
    if value is None and tags.get("height:ft"):
        feet = parse_number(tags.get("height:ft"))
        value = feet * 0.3048 if feet else None
    if value is not None and 1.0 <= value <= 800.0:
        return round(value, 1)
    return None


def parse_levels(tags) -> int | None:
    value = parse_number(tags.get("building:levels"))
    if value is None:
        return None
    levels = int(round(value))
    if 1 <= levels <= 200:
        return levels
    return None


def parse_bool(raw: str | None) -> bool:
    return raw in {"yes", "true", "1", "-1"}


# ---------------------------------------------------------------------------
# Geometry helpers
# ---------------------------------------------------------------------------


def polygon_area(points: list[tuple[float, float]]) -> float:
    return aoi.ring_area(points)


def polygon_centroid(points: list[tuple[float, float]]) -> tuple[float, float]:
    area = 0.0
    cx = 0.0
    cz = 0.0
    for index in range(len(points) - 1):
        x0, z0 = points[index]
        x1, z1 = points[index + 1]
        cross = x0 * z1 - x1 * z0
        area += cross
        cx += (x0 + x1) * cross
        cz += (z0 + z1) * cross
    if abs(area) < 1e-9:
        return points[0]
    return (cx / (3.0 * area), cz / (3.0 * area))


def convex_hull(points: list[tuple[float, float]]) -> list[tuple[float, float]]:
    """Andrew's monotone chain; hull order is counter-clockwise, closed."""
    pts = sorted(set(points))
    if len(pts) <= 3:
        return pts + [pts[0]] if pts else []

    def cross(o, a, b):
        return (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])

    lower: list[tuple[float, float]] = []
    for point in pts:
        while len(lower) >= 2 and cross(lower[-2], lower[-1], point) <= 0:
            lower.pop()
        lower.append(point)
    upper: list[tuple[float, float]] = []
    for point in reversed(pts):
        while len(upper) >= 2 and cross(upper[-2], upper[-1], point) <= 0:
            upper.pop()
        upper.append(point)
    hull = lower[:-1] + upper[:-1]
    return hull + [hull[0]]


def min_area_rect(points: list[tuple[float, float]]) -> tuple[float, float, float, float, float]:
    """Minimum-area oriented rectangle: ``(cx, cz, width, depth, yaw)``.

    Footprints become the contract's rectangle massing, so the rectangle has to
    hug a rotated block instead of its axis-aligned bounding box.
    """
    hull = convex_hull(points)
    if len(hull) < 4:
        hull = points
    best = None
    for index in range(len(hull) - 1):
        x0, z0 = hull[index]
        x1, z1 = hull[index + 1]
        length = math.hypot(x1 - x0, z1 - z0)
        if length < 1e-6:
            continue
        ux, uz = (x1 - x0) / length, (z1 - z0) / length
        vx, vz = -uz, ux
        projections_u = [px * ux + pz * uz for px, pz in hull]
        projections_v = [px * vx + pz * vz for px, pz in hull]
        width = max(projections_u) - min(projections_u)
        depth = max(projections_v) - min(projections_v)
        area = width * depth
        if best is None or area < best[0]:
            center_u = (max(projections_u) + min(projections_u)) * 0.5
            center_v = (max(projections_v) + min(projections_v)) * 0.5
            cx = center_u * ux + center_v * vx
            cz = center_u * uz + center_v * vz
            best = (area, cx, cz, width, depth, math.atan2(uz, ux))
    if best is None:
        xs = [p[0] for p in points]
        zs = [p[1] for p in points]
        return ((min(xs) + max(xs)) * 0.5, (min(zs) + max(zs)) * 0.5,
                max(xs) - min(xs), max(zs) - min(zs), 0.0)
    _area, cx, cz, width, depth, yaw = best
    return (cx, cz, max(width, 0.5), max(depth, 0.5), yaw)


def clip_shapely(points: list[tuple[float, float]], clip_box, simplify_m: float) -> list[list[tuple[float, float]]]:
    """Clip a ring to ``clip_box`` and simplify; returns a list of rings."""
    from shapely.geometry import Polygon

    if len(points) < 4:
        return []
    polygon = Polygon(points)
    if not polygon.is_valid:
        polygon = polygon.buffer(0)
    if polygon.is_empty:
        return []
    clipped = polygon.intersection(clip_box)
    if clipped.is_empty:
        return []
    if simplify_m > 0.0:
        clipped = clipped.simplify(simplify_m, preserve_topology=True)
    polygons = [clipped] if clipped.geom_type == "Polygon" else list(getattr(clipped, "geoms", []))
    rings = []
    for part in polygons:
        if part.is_empty or part.geom_type != "Polygon":
            continue
        coords = [(round(x, 1), round(z, 1)) for x, z in part.exterior.coords]
        if len(coords) >= 4:
            rings.append(coords)
    return rings


# ---------------------------------------------------------------------------
# OSM scan
# ---------------------------------------------------------------------------


class Scan(osmium.SimpleHandler):
    def __init__(self) -> None:
        super().__init__()
        self.ways: list[dict] = []
        self.poi_nodes: list[dict] = []
        self.census = {"nodes_scanned": 0, "ways_scanned": 0, "highways": 0, "buildings": 0,
                       "railways": 0, "poi_nodes": 0}

    def node(self, node: osmium.osm.Node) -> None:
        self.census["nodes_scanned"] += 1
        if not node.tags or not node.location.valid():
            return
        tags = dict(node.tags)
        interesting = any(
            key in tags for key in
            ("tourism", "historic", "man_made", "amenity", "railway", "highway", "natural", "place", "shop")
        )
        if not interesting:
            return
        self.poi_nodes.append(
            {"osm_id": node.id, "lon": node.location.lon, "lat": node.location.lat, "tags": tags}
        )
        self.census["poi_nodes"] += 1

    def way(self, way: osmium.osm.Way) -> None:
        self.census["ways_scanned"] += 1
        tags = dict(way.tags)
        if not tags:
            return
        if not any(key in tags for key in ("highway", "railway", "building", "area:highway", "waterway")):
            return
        try:
            refs = [node.ref for node in way.nodes if node.location.valid()]
            coords = [(node.lon, node.lat) for node in way.nodes if node.location.valid()]
        except osmium.InvalidLocationError:
            return
        if len(coords) < 2:
            return
        if tags.get("highway"):
            self.census["highways"] += 1
        if tags.get("building"):
            self.census["buildings"] += 1
        if tags.get("railway"):
            self.census["railways"] += 1
        self.ways.append({"osm_id": way.id, "tags": tags, "coords": coords, "refs": refs})


# ---------------------------------------------------------------------------
# Normalizer
# ---------------------------------------------------------------------------


class Normalizer:
    def __init__(self, dem_document: dict, dem_grid) -> None:
        self.dem_document = dem_document
        self.dem_grid = dem_grid
        self.dem_stats = dem_document["statistics"]
        self.river_level = float(self.dem_stats["river_level_estimate_m"])

        self.nodes: list[dict] = []
        self.node_index: dict[int, int] = {}
        #: How many kept ways reference each OSM node; >= 2 means a fork, so the
        #: lane graph has to split there.
        self.node_use: dict[int, int] = {}
        self.lanes: list[dict] = []
        self.intersections: list[dict] = []
        self.parked: list[dict] = []

        self.buildings: list[dict] = []
        self.transit_lines: list[dict] = []
        self.transit_stations: list[dict] = []
        self.landmarks: list[dict] = []
        self.water_bodies: list[dict] = []
        self.landuse: list[dict] = []
        self.boundaries: list[dict] = []

        self.water_rings: list[list[tuple[float, float]]] = []
        #: AOI envelope in world metres, padded: anything whose midpoint falls
        #: outside it is a way that merely *touches* the AOI (a riverbank path
        #: running for kilometres) and would drag `city_bounds` across the map.
        x0, z0 = aoi.to_world(aoi.AOI_BBOX[1], aoi.AOI_BBOX[2])
        x1, z1 = aoi.to_world(aoi.AOI_BBOX[3], aoi.AOI_BBOX[0])
        pad = 150.0
        self.world_envelope = (min(x0, x1) - pad, min(z0, z1) - pad, max(x0, x1) + pad, max(z0, z1) + pad)
        self.signal_points: list[tuple[float, float]] = []
        self.parking_points: list[tuple[float, float, str]] = []
        self.gaps: list[str] = []
        self.counters = {
            "highway_ways": 0, "walk_only_ways": 0, "oneway_ways": 0, "bridge_ways": 0,
            "tunnel_ways": 0, "named_highway_ways": 0, "width_tagged": 0, "lanes_tagged": 0,
            "speed_tagged": 0, "rail_ways": 0, "building_ways": 0, "multipolygon_buildings": 0,
            "buildings_height": 0, "buildings_levels": 0, "buildings_estimated": 0,
            "levels_placeholder": 0,
            "buildings_named": 0, "water_areas": 0, "landuse_areas": 0,
        }

    # -- terrain ---------------------------------------------------------
    def in_envelope(self, x: float, z: float) -> bool:
        return (self.world_envelope[0] <= x <= self.world_envelope[2]
                and self.world_envelope[1] <= z <= self.world_envelope[3])

    def elevation(self, x: float, z: float) -> float:
        value = demgrid.sample(self.dem_document, self.dem_grid, x, z)
        if value is None:
            return float(self.dem_stats["mean_m"])
        return value

    def street_elevation(self, x: float, z: float, bridge: bool, tunnel: bool) -> float:
        """Street-level height: 25th percentile of a 25 m ring below the DSM.

        The DEM is a surface model, so a cell between two 100 m towers returns a
        roof.  Taking the low percentile of a small ring biases the result back
        to the carriageway, which is where a lane has to sit.
        """
        samples = [self.elevation(x, z)]
        for index in range(6):
            angle = index * math.pi / 3.0
            samples.append(
                self.elevation(x + STREET_RING_M * math.cos(angle), z + STREET_RING_M * math.sin(angle))
            )
        samples.sort()
        value = samples[max(0, min(len(samples) - 1, int(len(samples) * 0.25)))]
        if bridge:
            value = max(value, self.river_level + BRIDGE_CLEARANCE_M)
        return round(value, 2)

    # -- graph -----------------------------------------------------------
    def node_for(self, osm_id: int, lon: float, lat: float, name: str, width: float,
                 kind: str, elevation: float) -> int:
        existing = self.node_index.get(osm_id)
        if existing is not None:
            return existing
        x, z = aoi.to_world(lon, lat)
        node_id = len(self.nodes)
        self.nodes.append(
            {
                "id": node_id,
                "name": name or f"osm_{osm_id}",
                "pos": [round(x, 2), elevation, round(z, 2)],
                "junction_id": None,
                "width_m": width,
                "lane_kind": kind,
                "stop": None,
                "osm_node_id": osm_id,
            }
        )
        self.node_index[osm_id] = node_id
        return node_id

    # -- roads -----------------------------------------------------------
    def add_highway(self, way: dict) -> None:
        tags = way["tags"]
        highway = tags["highway"]
        if highway not in aoi.OSM_HIGHWAY_TO_CLASS:
            return
        class_ = aoi.OSM_HIGHWAY_TO_CLASS[highway]
        walk_only = highway in aoi.WALK_ONLY_HIGHWAYS
        bridge = parse_bool(tags.get("bridge")) or (tags.get("bridge") not in (None, "no"))
        tunnel = parse_bool(tags.get("tunnel")) or (tags.get("tunnel") not in (None, "no"))
        layer = parse_number(tags.get("layer"))

        coords = way["coords"]
        if len(coords) < 2:
            return
        if way["refs"][0] == way["refs"][-1]:
            return
        points = [aoi.to_world(lon, lat) for lon, lat in coords]
        length = sum(math.hypot(b[0] - a[0], b[1] - a[1]) for a, b in zip(points, points[1:]))
        if length < 1.0:
            return
        if (bridge or tunnel) and length >= aoi.GRADE_SEPARATION_MIN_M:
            class_ = "elevated_flyover"

        lanes_total = parse_number(tags.get("lanes"))
        lanes_total = int(lanes_total) if lanes_total and 1 <= lanes_total <= 16 else None
        oneway_tag = tags.get("oneway", "")
        oneway = oneway_tag in {"yes", "true", "1", "reverse"} or tags.get("junction") == "roundabout"
        oneway_reverse = oneway_tag == "reverse"

        width_tag = parse_number(tags.get("width"))
        if lanes_total:
            carriageway = lanes_total * aoi.LANE_WIDTH_M
            width_source = "lanes"
        elif width_tag and 2.5 <= width_tag <= 45.0:
            carriageway = width_tag
            width_source = "width"
        else:
            carriageway = aoi.DEFAULT_CARRIAGEWAY_M[class_]
            width_source = "class_default"
        directions = 1 if oneway else 2
        per_direction = max(2.0, round(carriageway / directions, 1))
        width_m = min(24.0, per_direction)

        maxspeed = parse_number(tags.get("maxspeed"))
        if maxspeed and 5.0 <= maxspeed <= 140.0:
            speed = maxspeed / 3.6
            speed_source = "maxspeed"
        else:
            speed = aoi.ROAD_CLASS_SPEED[class_]
            speed_source = "class_default"
        speed = max(0.5, min(70.0, round(speed, 4)))

        street = aoi.clean_name(tags.get("name", ""))
        lane_kind = "service" if walk_only or tags.get("service") else "road"
        if highway == "steps":
            lane_kind = "service"

        elevations = [
            self.street_elevation(x, z, bridge, tunnel) for x, z in points
        ]
        # Smooth the profile so a single roof return cannot put a kink in a lane.
        if len(elevations) >= 3:
            smoothed = elevations[:]
            for index in range(1, len(elevations) - 1):
                smoothed[index] = round(
                    (elevations[index - 1] + elevations[index] * 2.0 + elevations[index + 1]) / 4.0, 2
                )
            elevations = smoothed

        prefix = aoi.slug(street) if street else f"w{way['osm_id']}"
        refs = way["refs"]

        # Graph nodes exist only where the network actually forks: a way's two
        # ends plus every vertex shared with another kept way.  Everything else
        # stays inside `control_points`, which keeps the node table an order of
        # magnitude smaller without breaking connectivity.
        cut_indices = [0]
        for index in range(1, len(points) - 1):
            if self.node_use.get(refs[index], 0) >= 2:
                cut_indices.append(index)
        cut_indices.append(len(points) - 1)

        for start, end in zip(cut_indices, cut_indices[1:]):
            if end <= start:
                continue
            mid_x = (points[start][0] + points[end][0]) * 0.5
            mid_z = (points[start][1] + points[end][1]) * 0.5
            if not self.in_envelope(mid_x, mid_z):
                continue
            segment_refs = refs[start : end + 1]
            if segment_refs[0] == segment_refs[-1]:
                continue
            seg_points = points[start : end + 1]
            seg_elevations = elevations[start : end + 1]
            kept = aoi.simplify_polyline(seg_points, ROAD_SIMPLIFY_M)
            if len(kept) < 2:
                kept = [0, len(seg_points) - 1]

            from_node = self.node_for(
                segment_refs[kept[0]],
                coords[start + kept[0]][0],
                coords[start + kept[0]][1],
                f"{prefix}_{start + kept[0]}",
                width_m,
                lane_kind,
                seg_elevations[kept[0]],
            )
            to_node = self.node_for(
                segment_refs[kept[-1]],
                coords[start + kept[-1]][0],
                coords[start + kept[-1]][1],
                f"{prefix}_{start + kept[-1]}",
                width_m,
                lane_kind,
                seg_elevations[kept[-1]],
            )
            control = [
                [round(seg_points[index][0], 2), round(seg_elevations[index], 2), round(seg_points[index][1], 2)]
                for index in kept
            ]
            segment_length = sum(
                math.hypot(b[0] - a[0], b[1] - a[1]) for a, b in zip(seg_points, seg_points[1:])
            )

            directions: list[tuple[int, int, bool]] = []
            if not oneway_reverse:
                directions.append((from_node, to_node, False))
            if not oneway:
                directions.append((to_node, from_node, True))

            for lane_from, lane_to, reversed_control in directions:
                # A straight two-point run needs no control points: the contract
                # falls back to the two node positions (`lane_polyline`).
                points_out = [] if len(control) <= 2 else (
                    list(reversed(control)) if reversed_control else [point[:] for point in control]
                )
                self.lanes.append(
                    {
                        "id": len(self.lanes),
                        "street_name": street,
                        "district": aoi.district_for(coords[0][0], coords[0][1]).slot,
                        "class": class_,
                        "from_node": lane_from,
                        "to_node": lane_to,
                        "left_adjacent_lane": None,
                        "right_adjacent_lane": None,
                        "width_m": round(width_m, 1),
                        "speed_limit_mps": speed,
                        "is_tram_track": False,
                        "control_points": points_out,
                        "lane_kind": lane_kind,
                        "two_way": False,
                        "stop_label": None,
                        "osm_way_id": way["osm_id"],
                        "osm_highway": highway,
                        "oneway": oneway,
                        "lanes_total": lanes_total,
                        "lanes_direction": (lanes_total if oneway else (lanes_total // 2 if lanes_total else None)),
                        "width_source": width_source,
                        "speed_source": speed_source,
                        "bridge": bridge,
                        "tunnel": tunnel,
                        "layer": layer,
                        "surface": tags.get("surface"),
                        "name_zh": tags.get("name", ""),
                        "length_m": round(segment_length, 1),
                    }
                )

        self.counters["highway_ways"] += 1
        if walk_only:
            self.counters["walk_only_ways"] += 1
        if oneway:
            self.counters["oneway_ways"] += 1
        if bridge:
            self.counters["bridge_ways"] += 1
        if tunnel:
            self.counters["tunnel_ways"] += 1
        if street:
            self.counters["named_highway_ways"] += 1
        if tags.get("width"):
            self.counters["width_tagged"] += 1
        if tags.get("lanes"):
            self.counters["lanes_tagged"] += 1
        if tags.get("maxspeed"):
            self.counters["speed_tagged"] += 1

    # -- rail (monorail / metro) -----------------------------------------
    def add_railway(self, way: dict) -> None:
        tags = way["tags"]
        railway = tags.get("railway")
        if railway not in {"monorail", "subway", "light_rail", "rail"}:
            return
        coords = way["coords"]
        if len(coords) < 2:
            return
        points = [aoi.to_world(lon, lat) for lon, lat in coords]
        length = sum(math.hypot(b[0] - a[0], b[1] - a[1]) for a, b in zip(points, points[1:]))
        if length < 5.0:
            return
        mid_x = sum(point[0] for point in points) / len(points)
        mid_z = sum(point[1] for point in points) / len(points)
        if not self.in_envelope(mid_x, mid_z):
            # A metro line runs for tens of kilometres; only the stretch inside
            # the AOI belongs in this document.
            return
        name = aoi.clean_name(tags.get("name", ""))
        elevations = [self.street_elevation(x, z, True, False) for x, z in points]
        self.transit_lines.append(
            {
                "osm_id": way["osm_id"],
                "name": name,
                "name_zh": tags.get("name", ""),
                "railway": railway,
                "line_ref": tags.get("ref"),
                "colour": tags.get("colour"),
                "operator": tags.get("operator"),
                "bridge": parse_bool(tags.get("bridge")),
                "tunnel": parse_bool(tags.get("tunnel")),
                "length_m": round(length, 1),
                "polyline": [
                    [round(x, 2), round(y, 2), round(z, 2)] for (x, z), y in zip(points, elevations)
                ],
                "district": aoi.district_for(coords[0][0], coords[0][1]).slot,
                "district_name": aoi.district_for(coords[0][0], coords[0][1]).name,
            }
        )
        self.counters["rail_ways"] += 1

        # The monorail corridor is also published as lanes so the driving graph
        # and the traffic mix see it: grade-separated, tram-kind, monorail
        # speed.  `tram_arterial`'s 13.9 m/s is a road+track class; the
        # elevated_flyover default (16.7 m/s = 60 km/h) matches the monorail.
        class_ = "elevated_flyover"
        width_m = 7.0
        prefix = aoi.slug(name) if name else f"rail{way['osm_id']}"
        first = self.node_for(way["refs"][0], coords[0][0], coords[0][1], f"{prefix}_a", width_m, "tram", elevations[0])
        last = self.node_for(way["refs"][-1], coords[-1][0], coords[-1][1], f"{prefix}_b", width_m, "tram", elevations[-1])
        self.lanes.append(
            {
                "id": len(self.lanes),
                "street_name": name,
                "district": aoi.district_for(coords[0][0], coords[0][1]).slot,
                "class": class_,
                "from_node": first,
                "to_node": last,
                "left_adjacent_lane": None,
                "right_adjacent_lane": None,
                "width_m": width_m,
                "speed_limit_mps": aoi.ROAD_CLASS_SPEED[class_],
                "is_tram_track": True,
                "control_points": [[round(x, 2), round(y, 2), round(z, 2)] for (x, z), y in zip(points, elevations)],
                "lane_kind": "tram",
                "two_way": False,
                "stop_label": None,
                "osm_way_id": way["osm_id"],
                "osm_highway": None,
                "railway": railway,
                "oneway": True,
                "bridge": parse_bool(tags.get("bridge")),
                "tunnel": parse_bool(tags.get("tunnel")),
                "name_zh": tags.get("name", ""),
                "length_m": round(length, 1),
            }
        )

    # -- buildings --------------------------------------------------------
    def add_building(self, tags: dict, ring_lonlat: list[tuple[float, float]],
                     osm_type: str, osm_id: int) -> None:
        if len(ring_lonlat) < 4:
            return
        if ring_lonlat[0] != ring_lonlat[-1]:
            ring_lonlat = ring_lonlat + [ring_lonlat[0]]
        points = [aoi.to_world(lon, lat) for lon, lat in ring_lonlat]
        simplified = aoi.simplify_ring(points, FOOTPRINT_SIMPLIFY_M)
        if len(simplified) < 4:
            return
        area = polygon_area(simplified)
        if area < MIN_FOOTPRINT_M2:
            return
        cx, cz = polygon_centroid(simplified)
        if not self.in_envelope(cx, cz):
            return
        width, depth, yaw = 0.0, 0.0, 0.0
        _cx, _cz, width, depth, yaw = min_area_rect(simplified)
        if width * depth < MIN_FOOTPRINT_M2:
            return

        height = parse_height(tags)
        levels = parse_levels(tags)
        height_source = None
        if height is not None:
            height_source = "osm_height"
            self.counters["buildings_height"] += 1
        elif levels is not None:
            height = round(levels * aoi.STOREY_HEIGHT_M, 1)
            height_source = "osm_levels"
            self.counters["buildings_levels"] += 1
        else:
            self.counters["buildings_estimated"] += 1

        district = aoi.district_for(
            aoi.PROJECT_LON_0 + cx / aoi.M_PER_DEG_LON,
            aoi.PROJECT_LAT_0 - cz / aoi.M_PER_DEG_LAT,
        )
        name = tags.get("name", "")
        if name:
            self.counters["buildings_named"] += 1
        building_tag = tags.get("building", "yes")
        self.buildings.append(
            {
                "osm_type": osm_type,
                "osm_id": osm_id,
                "building": building_tag,
                "archetype": aoi.OSM_BUILDING_TO_ARCHETYPE.get(building_tag, aoi.DEFAULT_ARCHETYPE),
                "name": aoi.clean_name(name),
                "name_zh": name,
                "center": [round(cx, 2), round(cz, 2)],
                "size": [round(width, 1), round(depth, 1)],
                "yaw_rad": round(yaw, 4),
                "height_m": height,
                "height_source": height_source,
                "levels": levels,
                "footprint_m2": round(area, 1),
                "polygon": [[round(x, 2), round(z, 2)] for x, z in simplified],
                "district": district.slot,
                "district_name": district.name,
            }
        )
        self.counters["building_ways"] += 1

    # -- areas (water / land use / boundaries / multipolygon buildings) ---
    def add_areas(self, document: dict) -> None:
        from shapely.geometry import box as shapely_box

        west, north = aoi.to_world(aoi.AOI_BBOX[1], aoi.AOI_BBOX[2])
        east, south = aoi.to_world(aoi.AOI_BBOX[3], aoi.AOI_BBOX[0])
        clip_box = shapely_box(west, north, east, south)
        self.clip_box = clip_box

        for area in document["areas"]:
            tags = area["tags"]
            outers = area["outer"]
            if not outers:
                continue
            if area["kind"] == "building":
                self.add_building(tags, outers[0], area["osm_type"], area["osm_id"])
                self.counters["multipolygon_buildings"] += 1
                continue
            rings: list[list[tuple[float, float]]] = []
            simplify_m = BOUNDARY_SIMPLIFY_M if area["kind"] == "boundary" else AREA_SIMPLIFY_M
            for outer in outers:
                if len(outer) < 4:
                    continue
                world = [aoi.to_world(lon, lat) for lon, lat in outer]
                rings.extend(clip_shapely(world, clip_box, simplify_m))
            if not rings:
                continue
            area_m2 = sum(polygon_area(ring) for ring in rings)
            if area_m2 < 200.0:
                continue
            name = tags.get("name", "")
            if area["kind"] == "water":
                self.water_bodies.append(
                    {
                        "osm_type": area["osm_type"],
                        "osm_id": area["osm_id"],
                        "name": aoi.clean_name(name),
                        "name_zh": name,
                        "name_source": "osm" if name else None,
                        "water": tags.get("water") or tags.get("waterway") or tags.get("natural") or "water",
                        "area_m2": round(area_m2, 1),
                        "polygons": [[[round(x, 1), round(z, 1)] for x, z in ring] for ring in rings],
                    }
                )
                self.water_rings.extend(
                    [(x, z) for ring in rings for x, z in ring]
                )
                self.counters["water_areas"] += 1
            elif area["kind"] == "landuse":
                self.landuse.append(
                    {
                        "osm_type": area["osm_type"],
                        "osm_id": area["osm_id"],
                        "kind": "landuse" if tags.get("landuse") else "leisure",
                        "value": tags.get("landuse") or tags.get("leisure"),
                        "name": aoi.clean_name(name),
                        "name_zh": name,
                        "area_m2": round(area_m2, 1),
                        "polygons": [[[round(x, 1), round(z, 1)] for x, z in ring] for ring in rings],
                    }
                )
                self.counters["landuse_areas"] += 1
            elif area["kind"] == "parking":
                # Parking lots are the only surface OSM maps reliably for
                # vehicle staging, so they become the parked-vehicle anchors.
                for ring in rings:
                    cx, cz = polygon_centroid(ring)
                    self.parking_points.append((round(cx, 2), round(cz, 2), name))
                    break
            else:
                self.boundaries.append(
                    {
                        "osm_type": area["osm_type"],
                        "osm_id": area["osm_id"],
                        "name": aoi.clean_name(name),
                        "name_zh": name,
                        "admin_level": tags.get("admin_level"),
                        "area_m2": round(area_m2, 1),
                        "polygons": [[[round(x, 1), round(z, 1)] for x, z in ring] for ring in rings],
                    }
                )

    # -- POIs --------------------------------------------------------------
    def add_poi_nodes(self, nodes: list[dict]) -> None:
        for poi in nodes:
            tags = poi["tags"]
            x, z = aoi.to_world(poi["lon"], poi["lat"])
            if tags.get("highway") == "traffic_signals":
                self.signal_points.append((x, z))
            if tags.get("amenity") == "parking" or tags.get("amenity") == "parking_space":
                self.parking_points.append((x, z, tags.get("name", "")))
            railway = tags.get("railway")
            if railway in {"station", "halt", "subway_entrance", "tram_stop"}:
                self.transit_stations.append(
                    {
                        "osm_type": "node",
                        "osm_id": poi["osm_id"],
                        "name": aoi.clean_name(tags.get("name", "")),
                        "name_zh": tags.get("name", ""),
                        "railway": railway,
                        "station": tags.get("station"),
                        "line_ref": tags.get("ref"),
                        "pos": [round(x, 2), round(self.elevation(x, z), 2), round(z, 2)],
                        "district": aoi.district_for(poi["lon"], poi["lat"]).slot,
                        "district_name": aoi.district_for(poi["lon"], poi["lat"]).name,
                    }
                )
            kind = None
            if tags.get("tourism") in {"attraction", "museum", "viewpoint", "artwork"}:
                kind = "attraction"
            elif tags.get("historic"):
                kind = "historic"
            elif tags.get("man_made") in {"tower", "observation_tower"}:
                kind = "tower"
            elif tags.get("natural") == "peak":
                kind = "peak"
            elif tags.get("amenity") in {"place_of_worship", "theatre", "marketplace"}:
                kind = "civic"
            if kind and tags.get("name"):
                self.landmarks.append(
                    {
                        "id": f"osm_{poi['osm_id']}",
                        "name": aoi.clean_name(tags.get("name", "")),
                        "name_zh": tags.get("name", ""),
                        "kind": kind,
                        "source": "osm",
                        "osm_type": "node",
                        "osm_id": poi["osm_id"],
                        "x": round(x, 2),
                        "z": round(z, 2),
                        "elevation_m": round(self.elevation(x, z), 2),
                        "tags": {key: tags[key] for key in ("tourism", "historic", "man_made", "natural", "amenity") if key in tags},
                    }
                )

    # -- junctions ---------------------------------------------------------
    def build_intersections(self) -> None:
        incoming: dict[int, list[int]] = {}
        outgoing: dict[int, list[int]] = {}
        neighbours: dict[int, set[int]] = {}
        for lane in self.lanes:
            if lane["lane_kind"] != "road":
                # Footpaths and stair lanes attach to the network but do not
                # create a carriageway junction.
                continue
            outgoing.setdefault(lane["from_node"], []).append(lane["id"])
            incoming.setdefault(lane["to_node"], []).append(lane["id"])
            neighbours.setdefault(lane["from_node"], set()).add(lane["to_node"])
            neighbours.setdefault(lane["to_node"], set()).add(lane["from_node"])
        signal_cells: dict[tuple[int, int], list[tuple[float, float]]] = {}
        for x, z in self.signal_points:
            signal_cells.setdefault((int(x // 64), int(z // 64)), []).append((x, z))

        for node_id in sorted(neighbours):
            in_lanes = sorted(incoming.get(node_id, []))
            out_lanes = sorted(outgoing.get(node_id, []))
            # Topology, not lane count: two ways meeting end-to-end form a
            # degree-2 node even though four directed lanes touch it, and that
            # is a street continuation, not a junction.
            if len(neighbours[node_id]) < 3:
                continue
            node = self.nodes[node_id]
            x, y, z = node["pos"]
            key = (int(x // 64), int(z // 64))
            nearby = [
                point
                for dx in (-1, 0, 1)
                for dz in (-1, 0, 1)
                for point in signal_cells.get((key[0] + dx, key[1] + dz), [])
                if math.hypot(point[0] - x, point[1] - z) <= 25.0
            ]
            signalised = bool(nearby)
            cycle = 56.0 if signalised else 0.0
            intersection_id = len(self.intersections)
            self.intersections.append(
                {
                    "id": intersection_id,
                    "name": node["name"],
                    "center": [x, y, z],
                    "radius_m": 9.0 if node["lane_kind"] == "road" else 6.0,
                    "incoming_lanes": in_lanes,
                    "outgoing_lanes": out_lanes,
                    "has_traffic_light": signalised,
                    "cycle_secs": cycle,
                    "signal_offset_secs": round((abs(x) * 0.37) % cycle, 2) if signalised else 0.0,
                    "osm_node_id": node.get("osm_node_id"),
                }
            )
            node["junction_id"] = intersection_id

    # -- parked vehicles ---------------------------------------------------
    def build_parked(self) -> None:
        for x, z, _name in sorted(self.parking_points):
            lon = aoi.PROJECT_LON_0 + x / aoi.M_PER_DEG_LON
            lat = aoi.PROJECT_LAT_0 - z / aoi.M_PER_DEG_LAT
            district = aoi.district_for(lon, lat)
            self.parked.append(
                {
                    "pos": [round(x, 2), round(self.elevation(x, z), 2), round(z, 2)],
                    "yaw_rad": 0.0,
                    "allowed_archetypes": list(PARKED_ARCHETYPES[district.slot]),
                    "slot_id": f"cq_slot_{len(self.parked):04d}",
                    "source": "osm_amenity_parking",
                }
            )
        if not self.parked:
            self.gaps.append("no amenity=parking nodes in the AOI; parked spawns are empty")

    # -- curated landmark reconciliation ----------------------------------
    def reconcile_curated_landmarks(self, poi_nodes: list[dict], ways: list[dict],
                                   areas: list[dict]) -> None:
        """Match the authored CBD landmark list against OSM.

        The map brief names Hongyadong, Jiefangbei, Chaotianmen, Raffles City,
        the Liziba monorail station, the Jiangbeizui theatre and Danzishi; each
        one is looked up by name within 800 m (bridges and complexes are wide
        and on a ridge or over a river, so their mapped geometry is often far
        from the point a guidebook gives).  Nodes, way centroids and area
        centroids all participate, because these landmarks are mapped as
        buildings and bridges far more often than as nodes.  A miss is recorded
        as a gap instead of being invented.
        """
        candidates: list[tuple[str, str, int, float, float, dict]] = []
        for poi in poi_nodes:
            name = poi["tags"].get("name", "")
            if not name:
                continue
            x, z = aoi.to_world(poi["lon"], poi["lat"])
            candidates.append((name, "node", poi["osm_id"], x, z, poi["tags"]))
        for way in ways:
            name = way["tags"].get("name", "")
            if not name or len(way["coords"]) < 2:
                continue
            xs = [aoi.to_world(lon, lat)[0] for lon, lat in way["coords"]]
            zs = [aoi.to_world(lon, lat)[1] for lon, lat in way["coords"]]
            candidates.append((name, "way", way["osm_id"], sum(xs) / len(xs), sum(zs) / len(zs), way["tags"]))
        for area in areas:
            name = area["tags"].get("name", "")
            if not name or not area["outer"]:
                continue
            ring = area["outer"][0]
            xs = [aoi.to_world(lon, lat)[0] for lon, lat in ring]
            zs = [aoi.to_world(lon, lat)[1] for lon, lat in ring]
            candidates.append(
                (name, area["osm_type"], area["osm_id"], sum(xs) / len(xs), sum(zs) / len(zs), area["tags"])
            )

        for key, name_zh, label, kind, lat, lon in CURATED_LANDMARKS:
            x, z = aoi.to_world(lon, lat)
            if not (aoi.AOI_BBOX[1] <= lon <= aoi.AOI_BBOX[3] and aoi.AOI_BBOX[0] <= lat <= aoi.AOI_BBOX[2]):
                self.gaps.append(f"curated landmark {key} ({name_zh}) falls outside the AOI bbox")
                continue
            best = None
            # Exact-name containment first, then the 3- and 2-character CJK
            # stems, because OSM writes 「李子坝」 where the brief says
            # 「李子坝站」 and 「鹅岭」 for 「鹅岭公园」.
            stems = [name_zh] + [name_zh[:length] for length in (3, 2) if len(name_zh) >= length]
            for stem_rank, stem in enumerate(stems):
                for name, osm_type, osm_id, px, pz, tags in candidates:
                    if stem not in name or not _kind_compatible(kind, tags, px, pz):
                        continue
                    distance = math.hypot(px - x, pz - z)
                    if distance > 800.0:
                        continue
                    score = (stem_rank, distance)
                    if best is None or score < best[0]:
                        best = (score, name, osm_type, osm_id, px, pz)
                if best is not None:
                    break
            if best is None:
                self.landmarks.append(
                    {
                        "id": f"curated_{key}",
                        "name": label,
                        "name_zh": name_zh,
                        "kind": kind,
                        "source": "curated",
                        "osm_type": None,
                        "osm_id": None,
                        "x": round(x, 2),
                        "z": round(z, 2),
                        "elevation_m": round(self.elevation(x, z), 2),
                        "match": "none",
                    }
                )
                self.gaps.append(
                    f"curated landmark {key} ({name_zh}) has no OSM element with a matching name within 800 m; "
                    "position is the authored reference point"
                )
            else:
                _score, name, osm_type, osm_id, px, pz = best
                distance = math.hypot(px - x, pz - z)
                self.landmarks.append(
                    {
                        "id": f"curated_{key}",
                        "name": label,
                        "name_zh": name_zh,
                        "kind": kind,
                        "source": "curated+osm",
                        "osm_type": osm_type,
                        "osm_id": osm_id,
                        "x": round(px, 2),
                        "z": round(pz, 2),
                        "elevation_m": round(self.elevation(px, pz), 2),
                        "osm_name": name,
                        "match": f"name within {distance:.0f} m",
                    }
                )

    def add_tall_buildings_as_landmarks(self) -> None:
        """Towers above 100 m that OSM names are published as landmarks."""
        for building in sorted(self.buildings, key=lambda row: -(row["height_m"] or 0.0)):
            if not building["name"] or (building["height_m"] or 0.0) < 100.0:
                continue
            self.landmarks.append(
                {
                    "id": f"osm_{building['osm_type']}_{building['osm_id']}",
                    "name": building["name"],
                    "name_zh": building["name_zh"],
                    "kind": "tower",
                    "source": "osm",
                    "osm_type": building["osm_type"],
                    "osm_id": building["osm_id"],
                    "x": building["center"][0],
                    "z": building["center"][1],
                    "elevation_m": round(self.elevation(*building["center"]), 2),
                    "height_m": building["height_m"],
                }
            )

    # -- water body naming from the river centrelines ----------------------
    def name_water_bodies(self, ways: list[dict]) -> None:
        """Name unnamed water polygons from the nearest named `waterway=river` way.

        In this extract the Yangtze and Jialing banks are unnamed riverbank
        multipolygons while the river *centreline* ways carry 长江 / 嘉陵江.
        Nearest-centreline naming is data-driven and survives a coastline edit.
        """
        rivers: list[tuple[str, float, float]] = []
        for way in ways:
            tags = way["tags"]
            if tags.get("waterway") not in {"river", "canal"} or not tags.get("name"):
                continue
            for lon, lat in way["coords"]:
                x, z = aoi.to_world(lon, lat)
                rivers.append((aoi.clean_name(tags["name"]), x, z))
        if not rivers:
            return
        for body in self.water_bodies:
            if body["name"]:
                continue
            votes: dict[str, int] = {}
            total = 0
            for ring in body["polygons"]:
                # Vote with every fourth boundary vertex: an unnamed riverbank
                # relation can wrap both banks, so a single centroid would lie
                # in the middle of the peninsula and pick the wrong river.
                for x, z in ring[::4]:
                    best = None
                    for name, rx, rz in rivers:
                        distance = math.hypot(rx - x, rz - z)
                        if best is None or distance < best[0]:
                            best = (distance, name)
                    total += 1
                    if best and best[0] <= 500.0:
                        votes[best[1]] = votes.get(best[1], 0) + 1
            if not votes or not total:
                continue
            name, count = max(votes.items(), key=lambda item: item[1])
            if count / total >= 0.6:
                body["name"] = name
                body["name_source"] = f"osm_waterway_vote_{count}/{total}"

    # -- chunks ------------------------------------------------------------
    def build_chunks(self) -> list[dict]:
        import numpy as np
        from shapely.geometry import Polygon, box as shapely_box
        from shapely.ops import unary_union

        subarea_boxes = []
        for subarea in aoi.AOI_SUBAREAS:
            south, west, north, east = subarea["bbox"]
            x0, z0 = aoi.to_world(west, north)
            x1, z1 = aoi.to_world(east, south)
            subarea_boxes.append(shapely_box(min(x0, x1), min(z0, z1), max(x0, x1), max(z0, z1)))
        aoi_union = unary_union(subarea_boxes)

        water_polygons = [
            Polygon(ring)
            for body in self.water_bodies
            for ring in body["polygons"]
            if len(ring) >= 4
        ]
        water_union = unary_union([poly.buffer(0) for poly in water_polygons]) if water_polygons else None

        west, north = aoi.to_world(aoi.AOI_BBOX[1], aoi.AOI_BBOX[2])
        east, south = aoi.to_world(aoi.AOI_BBOX[3], aoi.AOI_BBOX[0])
        cx_min, cz_min = aoi.chunk_of(west, north)
        cx_max, cz_max = aoi.chunk_of(east, south)

        lanes_by_chunk: dict[tuple[int, int], int] = {}
        for lane in self.lanes:
            a = self.nodes[lane["from_node"]]["pos"]
            b = self.nodes[lane["to_node"]]["pos"]
            key = aoi.chunk_of((a[0] + b[0]) * 0.5, (a[2] + b[2]) * 0.5)
            lanes_by_chunk[key] = lanes_by_chunk.get(key, 0) + 1
        buildings_by_chunk: dict[tuple[int, int], int] = {}
        for building in self.buildings:
            key = aoi.chunk_of(*building["center"])
            buildings_by_chunk[key] = buildings_by_chunk.get(key, 0) + 1

        grid = self.dem_grid
        elevation = self.dem_document["elevation"]
        step = elevation["step_m"]

        def cell_range(low: float, high: float, origin: float, cells: int) -> tuple[int, int]:
            first = max(0, int(math.floor((low - origin) / step)))
            last = min(cells, int(math.ceil((high - origin) / step)))
            return first, max(first, last)

        chunks = []
        # Coverage is the AOI union, plus any chunk that actually carries a lane
        # or a building (the 60 m extraction buffer can put geometry just
        # outside a sub-area box; dropping it would break the lot/metamap join).
        covered: set[tuple[int, int]] = set(lanes_by_chunk) | set(buildings_by_chunk)
        for cx in range(cx_min, cx_max + 1):
            for cz in range(cz_min, cz_max + 1):
                x0, z0 = cx * aoi.CHUNK_SIZE_M, cz * aoi.CHUNK_SIZE_M
                if shapely_box(x0, z0, x0 + aoi.CHUNK_SIZE_M, z0 + aoi.CHUNK_SIZE_M).intersects(aoi_union):
                    covered.add((cx, cz))

        for cx, cz in sorted(covered, key=lambda coord: (coord[1], coord[0])):
            x0, z0 = cx * aoi.CHUNK_SIZE_M, cz * aoi.CHUNK_SIZE_M
            cell = shapely_box(x0, z0, x0 + aoi.CHUNK_SIZE_M, z0 + aoi.CHUNK_SIZE_M)
            in_aoi = cell.intersects(aoi_union)
            water_m2 = 0.0
            if water_union is not None and cell.intersects(water_union):
                water_m2 = round(cell.intersection(water_union).area, 1)
            land_m2 = round(aoi.CHUNK_SIZE_M * aoi.CHUNK_SIZE_M - water_m2, 1)
            lon = aoi.PROJECT_LON_0 + (x0 + aoi.CHUNK_SIZE_M * 0.5) / aoi.M_PER_DEG_LON
            lat = aoi.PROJECT_LAT_0 - (z0 + aoi.CHUNK_SIZE_M * 0.5) / aoi.M_PER_DEG_LAT
            district = aoi.district_for(lon, lat)

            r0, r1 = cell_range(z0, z0 + aoi.CHUNK_SIZE_M, elevation["origin_z_m"], grid.shape[0])
            c0, c1 = cell_range(x0, x0 + aoi.CHUNK_SIZE_M, elevation["origin_x_m"], grid.shape[1])
            patch = grid[r0:r1, c0:c1]
            terrain = {"min_y_m": None, "max_y_m": None, "mean_y_m": None}
            if patch.size:
                finite = patch[~np.isnan(patch)]
                if finite.size:
                    terrain = {
                        "min_y_m": round(float(finite.min()), 1),
                        "max_y_m": round(float(finite.max()), 1),
                        "mean_y_m": round(float(finite.mean()), 1),
                    }
            chunks.append(
                {
                    "coord": {"cx": cx, "cz": cz},
                    "district": district.slot,
                    "district_name": district.name,
                    "lane_count": lanes_by_chunk.get((cx, cz), 0),
                    "building_lots": buildings_by_chunk.get((cx, cz), 0),
                    "buildable_m2": land_m2,
                    "water_m2": water_m2,
                    "in_aoi": in_aoi,
                    "terrain": terrain,
                }
            )
        return chunks

    # -- street reference table -------------------------------------------
    def street_reference(self) -> list[dict]:
        totals: dict[str, dict] = {}
        for lane in self.lanes:
            name = lane["street_name"]
            if not name or lane.get("is_tram_track"):
                continue
            entry = totals.setdefault(
                name,
                {"name": name, "name_zh": lane.get("name_zh", name), "class": lane["class"],
                 "length_m": 0.0, "lanes_total": lane.get("lanes_total"), "oneway": lane.get("oneway", False),
                 "x": [], "z": []},
            )
            entry["length_m"] += lane.get("length_m") or 0.0
            points = lane["control_points"] or []
            if points:
                entry["x"].append(points[0][0])
                entry["z"].append(points[0][2])
        table = []
        for entry in sorted(totals.values(), key=lambda row: -row["length_m"]):
            if entry["length_m"] < 150.0:
                continue
            table.append(
                {
                    "name": entry["name"],
                    "name_zh": entry["name_zh"],
                    "class": entry["class"],
                    "length_m": round(entry["length_m"], 1),
                    "lanes_total": entry["lanes_total"],
                    "oneway": entry["oneway"],
                    "x_m": round(sum(entry["x"]) / len(entry["x"]), 1) if entry["x"] else 0.0,
                    "z_m": round(sum(entry["z"]) / len(entry["z"]), 1) if entry["z"] else 0.0,
                }
            )
        return table

    # -- height estimation for parcels without survey data -----------------
    def estimate_missing_heights(self) -> dict:
        """Fill ``height_m`` for parcels whose observed height is unusable.

        Two OSM data-quality facts force this:

        * 1 080 parcels carry ``building:levels=1``.  A one-storey kiosk with a
          60 m² footprint is real; a 1 200 m² block tagged one storey is a
          placeholder, so ``levels=1`` only counts as observed below
          [`LARGE_PARCEL_M2`].
        * the observed heights are bimodal (placeholders at 3.2 m, towers at
          50-350 m), so any single percentile is a coin flip — in this AOI the
          raw p70 landed at 112 m in Jiefangbei and 3.2 m in Yuzhong west.

        The estimator therefore uses the district's **60th percentile of
        observed heights >= 9 m**, clamped to 12..80 m, then floors it by
        footprint (400 m² → 18 m, 1 200 m² → 30 m).  Everything filled is
        flagged ``district_median_estimate`` so coverage reporting stays honest.
        """
        for building in self.buildings:
            observed_ok = (
                building["height_source"] == "osm_height"
                or (building["height_source"] == "osm_levels"
                    and (building["levels"] or 0) >= 2)
                or (building["height_source"] == "osm_levels"
                    and building["footprint_m2"] < LARGE_PARCEL_M2)
            )
            if not observed_ok:
                if building["height_source"] == "osm_levels":
                    self.counters["levels_placeholder"] += 1
                building["height_m"] = None
                building["levels"] = None
                building["height_source"] = None

        observed: dict[str, list[float]] = {}
        for building in self.buildings:
            # Only mid-rise evidence: the >= 60 m values are individually tagged
            # towers and would drag a percentile up into the skyline, while the
            # sub-9 m values are the placeholders handled above.
            if building["height_m"] and OBSERVED_BAND_MIN_M <= building["height_m"] <= OBSERVED_BAND_MAX_M:
                observed.setdefault(building["district"], []).append(building["height_m"])
        global_values = sorted(value for values in observed.values() for value in values)
        global_base = self._clamp_base(
            global_values[len(global_values) // 2] if global_values else DEFAULT_BUILDING_HEIGHT_M
        )

        bases = {}
        for district in aoi.DISTRICTS:
            values = sorted(observed.get(district.slot, []))
            bases[district.slot] = self._clamp_base(
                values[len(values) // 2] if values else global_base
            )

        for building in self.buildings:
            if not building["height_m"]:
                base = bases.get(building["district"], global_base)
                area = building["footprint_m2"]
                if area >= VERY_LARGE_PARCEL_M2:
                    base = max(base, VERY_LARGE_PARCEL_MIN_HEIGHT_M)
                elif area >= LARGE_PARCEL_M2:
                    base = max(base, LARGE_PARCEL_MIN_HEIGHT_M)
                building["height_m"] = round(base, 1)
                building["height_source"] = "district_median_estimate"
            if building["levels"] is None:
                building["levels"] = max(1, int(round(building["height_m"] / aoi.STOREY_HEIGHT_M)))
            # `building=yes` is most of Chongqing's stock, so a single archetype
            # would flatten the skyline.  Generic tags are re-read by height:
            # mega-towers become curtain-wall towers, walk-ups become alley
            # shophouses.  Explicit tags (office, retail, industrial, …) keep
            # their mapping.
            if building["building"] in {"yes", "residential", "apartments", "dormitory", "house", "terrace"}:
                height = building["height_m"]
                if height >= 100.0:
                    building["archetype"] = "glass_curtain_wall_tower"
                elif height < 15.0:
                    building["archetype"] = "alley_shophouse"
        return {
            "method": "per-district median of observed heights inside the 9..60 m mid-rise band, "
                      f"clamped to {ESTIMATE_MIN_HEIGHT_M:.0f}..{ESTIMATE_MAX_HEIGHT_M:.0f} m, floored by "
                      f"footprint (>= {LARGE_PARCEL_M2:.0f} m2 -> {LARGE_PARCEL_MIN_HEIGHT_M:.0f} m, "
                      f">= {VERY_LARGE_PARCEL_M2:.0f} m2 -> {VERY_LARGE_PARCEL_MIN_HEIGHT_M:.0f} m)",
            "bases_m": bases,
            "global_base_m": round(global_base, 1),
            "levels_equals_one_treated_as_placeholder_above_m2": LARGE_PARCEL_M2,
            "archetype_refinement": "generic building=* is re-read by height: >=100 m -> "
                                    "glass_curtain_wall_tower, <15 m -> alley_shophouse",
        }

    @staticmethod
    def _clamp_base(value: float) -> float:
        return round(max(ESTIMATE_MIN_HEIGHT_M, min(ESTIMATE_MAX_HEIGHT_M, value)), 1)


# ---------------------------------------------------------------------------
# Documents
# ---------------------------------------------------------------------------


def city_bounds(chunks: list[dict]) -> dict:
    cx = [chunk["coord"]["cx"] for chunk in chunks]
    cz = [chunk["coord"]["cz"] for chunk in chunks]
    return {
        "min": [min(cx) * aoi.CHUNK_SIZE_M, aoi.CITY_BOUNDS_MIN_Y, min(cz) * aoi.CHUNK_SIZE_M],
        "max": [(max(cx) + 1) * aoi.CHUNK_SIZE_M, aoi.CITY_BOUNDS_MAX_Y, (max(cz) + 1) * aoi.CHUNK_SIZE_M],
        "chunk_size_m": aoi.CHUNK_SIZE_M,
        "chunks_x": max(cx) - min(cx) + 1,
        "chunks_z": max(cz) - min(cz) + 1,
    }


def playable_windows() -> list[dict]:
    """Chunk-aligned 1,280 x 768 m windows around the four landmark clusters."""
    anchors = (
        ("jiefangbei_hongyadong", "Jiefangbei / Hongyadong / Chaotianmen", 29.5600, 106.5785),
        ("jiangbeizui", "Jiangbeizui / Grand Theatre", 29.5796, 106.5756),
        ("danzishi", "Danzishi / Nan'an east bank", 29.5729, 106.5936),
        ("liziba_monorail", "Liziba monorail corridor", 29.5595, 106.5548),
    )
    windows = []
    for key, label, lat, lon in anchors:
        x, z = aoi.to_world(lon, lat)
        x0 = math.floor((x - 640.0) / aoi.CHUNK_SIZE_M) * aoi.CHUNK_SIZE_M
        z0 = math.floor((z - 384.0) / aoi.CHUNK_SIZE_M) * aoi.CHUNK_SIZE_M
        windows.append(
            {
                "key": key,
                "label": label,
                "min": [x0, aoi.CITY_BOUNDS_MIN_Y, z0],
                "max": [x0 + 1280.0, aoi.CITY_BOUNDS_MAX_Y, z0 + 768.0],
                "size_m": [1280.0, 768.0],
                "note": "chunk aligned; the same footprint as the shipped HK city envelope",
            }
        )
    return windows


def metamap_document(normalizer: Normalizer, chunks: list[dict], streets: list[dict],
                     height_estimate: dict) -> dict:
    bounds = city_bounds(chunks)
    return {
        "schema_version": aoi.SCHEMA_VERSION,
        "generated_by": "map_sources/chongqing/geo/scripts/normalize_chongqing.py (v1)",
        "chunk_size_m": aoi.CHUNK_SIZE_M,
        "city_bounds": bounds,
        "chunks": chunks,
        "nodes": normalizer.nodes,
        "lanes": normalizer.lanes,
        "intersections": normalizer.intersections,
        "parked_vehicles": normalizer.parked,
        "street_reference": streets,
        "source": {
            **OSM_LICENSE,
            "dataset": "OpenStreetMap extract for Chongqing municipality",
            "extract": "raw/chongqing_aoi.osm.pbf",
            "elevation": "Copernicus DEM GLO-30 (normalized/chongqing_elevation.json)",
        },
        "projection": {
            "crs": "EPSG:4326 -> local ENU metres",
            "lon0": aoi.PROJECT_LON_0,
            "lat0": aoi.PROJECT_LAT_0,
            "x": f"x_m = (lon - {aoi.PROJECT_LON_0}) * {aoi.M_PER_DEG_LON:.2f}",
            "z": f"z_m = ({aoi.PROJECT_LAT_0} - lat) * {aoi.M_PER_DEG_LAT:.2f}",
            "note": "z grows south; the Jialing is at negative z, the Yangtze at positive z",
        },
        "extensions": {
            "contract": "CityMetaMap schema_version 3 (crates/GTCSA/src/metamap/schema.rs); "
                        "every key outside the Rust struct is an additive extension",
            "coverage_rule": "one chunk per 128 m cell that intersects an AOI sub-area polygon",
            "district_slots": [
                {"slot": district.slot, "district_name": district.name, "label": district.label,
                 "bbox": list(district.bbox)}
                for district in aoi.DISTRICTS
            ],
            "lane_representation": "one directed lane per carriageway direction; the painted lane "
                                   "count is carried in `lanes_total`, the per-direction width in `width_m`",
            "buildable_m2": "chunk area minus mapped water polygons (not road-clearance area)",
            "playable_windows": playable_windows(),
            "height_estimation": height_estimate,
            "aoi_subareas": [
                {"key": box["key"], "label": box["label"], "bbox": list(box["bbox"])}
                for box in aoi.AOI_SUBAREAS
            ],
        },
    }


def lots_document(normalizer: Normalizer, chunks: list[dict], height_estimate: dict) -> dict:
    index = {(chunk["coord"]["cx"], chunk["coord"]["cz"]): chunk for chunk in chunks}
    by_chunk: dict[tuple[int, int], list[dict]] = {}
    for building in normalizer.buildings:
        key = aoi.chunk_of(*building["center"])
        by_chunk.setdefault(key, []).append(building)

    output_chunks = []
    for key in sorted(by_chunk, key=lambda coord: (coord[1], coord[0])):
        cx, cz = key
        chunk = index.get(key, {})
        lots = sorted(by_chunk[key], key=lambda row: (row["center"][1], row["center"][0]))
        records = []
        for lot_id, building in enumerate(lots):
            records.append(
                {
                    "id": lot_id,
                    "archetype": building["archetype"],
                    "center": building["center"],
                    "size": building["size"],
                    "yaw_rad": building["yaw_rad"],
                    "floors": building["levels"],
                    "height_m": building["height_m"],
                    "height_source": building["height_source"],
                    "footprint_m2": building["footprint_m2"],
                    "polygon": building["polygon"],
                    "name": building["name"],
                    "name_zh": building["name_zh"],
                    "building": building["building"],
                    "osm_type": building["osm_type"],
                    "osm_id": building["osm_id"],
                }
            )
        output_chunks.append(
            {
                "cx": cx,
                "cz": cz,
                "district": chunk.get("district", aoi.DISTRICTS[-1].slot),
                "district_name": chunk.get("district_name"),
                "building_lots": len(records),
                "buildable_m2": chunk.get("buildable_m2", 0.0),
                "water_m2": chunk.get("water_m2", 0.0),
                "lots": records,
            }
        )

    return {
        "schema_version": 2,
        "generated_by": "map_sources/chongqing/geo/scripts/normalize_chongqing.py (v1)",
        "source_metamap": "normalized/chongqing_metamap.json",
        "chunk_size_m": aoi.CHUNK_SIZE_M,
        "city_bounds": city_bounds(chunks),
        "density_contract": {
            "footprint_policy": "measured OSM footprints, no synthetic fill; `footprint_m2` is the "
                                "simplified ring area, `size` is the minimum-area rectangle",
            "height_policy": height_estimate,
            "archetype_policy": "OSM building tag -> tools/build_hk_chunks.py archetype",
            "archetype_table": aoi.OSM_BUILDING_TO_ARCHETYPE,
        },
        "archetypes": [
            {"id": ident}
            for ident in sorted({lot["archetype"] for chunk in output_chunks for lot in chunk["lots"]})
        ],
        "chunks": output_chunks,
    }


def water_landuse_document(normalizer: Normalizer) -> dict:
    water_area = sum(body["area_m2"] for body in normalizer.water_bodies)
    return {
        "format": "gtcsa.chongqing_water_landuse/1",
        "generated_by": "map_sources/chongqing/geo/scripts/normalize_chongqing.py (v1)",
        "source": OSM_LICENSE,
        "crs": {"lon0": aoi.PROJECT_LON_0, "lat0": aoi.PROJECT_LAT_0, "unit": "metres"},
        "water": {
            "count": len(normalizer.water_bodies),
            "area_m2": round(water_area, 1),
            "bodies": sorted(normalizer.water_bodies, key=lambda row: -row["area_m2"]),
        },
        "landuse": {
            "count": len(normalizer.landuse),
            "by_kind": _tally(normalizer.landuse, "value"),
            "areas": sorted(normalizer.landuse, key=lambda row: -row["area_m2"]),
        },
    }


def landmarks_document(normalizer: Normalizer) -> dict:
    unique = {}
    for landmark in normalizer.landmarks:
        unique.setdefault(landmark["id"], landmark)
    landmarks = sorted(unique.values(), key=lambda row: (row["kind"], -row.get("height_m", 0.0), row["id"]))
    return {
        "format": "gtcsa.chongqing_landmarks/1",
        "generated_by": "map_sources/chongqing/geo/scripts/normalize_chongqing.py (v1)",
        "source": OSM_LICENSE,
        "count": len(landmarks),
        "by_kind": _tally(landmarks, "kind"),
        "landmarks": landmarks,
    }


def transit_document(normalizer: Normalizer) -> dict:
    by_line = _tally(normalizer.transit_lines, "railway")
    return {
        "format": "gtcsa.chongqing_transit/1",
        "generated_by": "map_sources/chongqing/geo/scripts/normalize_chongqing.py (v1)",
        "source": OSM_LICENSE,
        "lines": {
            "count": len(normalizer.transit_lines),
            "by_railway": by_line,
            "length_m": round(sum(line["length_m"] for line in normalizer.transit_lines), 1),
            "ways": sorted(normalizer.transit_lines, key=lambda row: (-row["length_m"], row["osm_id"])),
        },
        "stations": {
            "count": len(normalizer.transit_stations),
            "by_railway": _tally(normalizer.transit_stations, "railway"),
            "nodes": sorted(normalizer.transit_stations, key=lambda row: row["osm_id"]),
        },
    }


def boundary_document(normalizer: Normalizer) -> dict:
    from shapely.geometry import box as shapely_box
    from shapely.ops import unary_union

    boxes = []
    for subarea in aoi.AOI_SUBAREAS:
        south, west, north, east = subarea["bbox"]
        x0, z0 = aoi.to_world(west, north)
        x1, z1 = aoi.to_world(east, south)
        boxes.append(shapely_box(min(x0, x1), min(z0, z1), max(x0, x1), max(z0, z1)))
    aoi_union = unary_union(boxes)
    ring = [[round(x, 1), round(z, 1)] for x, z in aoi_union.exterior.coords]
    return {
        "format": "gtcsa.chongqing_boundary/1",
        "generated_by": "map_sources/chongqing/geo/scripts/normalize_chongqing.py (v1)",
        "source": OSM_LICENSE,
        "aoi": {
            "subareas": [
                {"key": box["key"], "label": box["label"], "bbox": list(box["bbox"])}
                for box in aoi.AOI_SUBAREAS
            ],
            "bbox_wgs84": {
                "south": aoi.AOI_BBOX[0], "west": aoi.AOI_BBOX[1],
                "north": aoi.AOI_BBOX[2], "east": aoi.AOI_BBOX[3],
            },
            "polygon": ring,
            "area_m2": round(aoi_union.area, 1),
        },
        "districts": {
            "count": len(normalizer.boundaries),
            "areas": sorted(normalizer.boundaries, key=lambda row: -row["area_m2"]),
        },
    }


def _kind_compatible(kind: str, tags: dict, x: float, z: float) -> bool:
    """Guard the curated-landmark name match against a same-named wrong element.

    Without this, 「千厮门大桥」 matches 千厮门行街 (a street), 「鹅岭公园」
    matches 鹅岭正街, and the Jiefangbei monument matches a shopping mall that
    carries the name.
    """
    if kind == "bridge":
        return tags.get("bridge") not in (None, "no") or tags.get("man_made") == "bridge"
    if kind == "park":
        return tags.get("leisure") in {"park", "garden", "nature_reserve"} or tags.get("landuse") in {"forest", "grass"}
    if kind == "station":
        return tags.get("railway") in {"station", "halt", "subway_entrance", "tram_stop"}
    if kind == "monument":
        return tags.get("historic") in {"monument", "memorial"} or tags.get("man_made") in {"monument", "obelisk"}
    if kind == "tower":
        height = parse_height(tags)
        return tags.get("man_made") in {"tower", "observation_tower"} or (height is not None and height >= 100.0) \
            or tags.get("building") in {"office", "hotel", "commercial"}
    return True


def _tally(rows: list[dict], key: str) -> dict:
    counts: dict[str, int] = {}
    for row in rows:
        value = row.get(key) or "unset"
        counts[value] = counts.get(value, 0) + 1
    return dict(sorted(counts.items(), key=lambda item: -item[1]))


# ---------------------------------------------------------------------------
# Coverage statistics
# ---------------------------------------------------------------------------


def manifest_document(files: dict, stats: dict) -> dict:
    """Machine-readable dataset registry: source, licence, files and hashes."""
    dem_provenance_path = ROOT / "raw" / "dem" / "dem_provenance.json"
    dem_provenance = json.loads(dem_provenance_path.read_text(encoding="utf-8")) if dem_provenance_path.exists() else {}
    extract = json.loads((ROOT / "raw" / "extract_manifest.json").read_text(encoding="utf-8"))
    return {
        "format": "gtcsa.chongqing_geo_manifest/1",
        "generated_by": "map_sources/chongqing/geo/scripts/normalize_chongqing.py (v1)",
        "generated_utc": stats["generated_utc"],
        "crs": {
            "horizontal": "local ENU metres (x east, z south) from EPSG:4326",
            "lon0": aoi.PROJECT_LON_0,
            "lat0": aoi.PROJECT_LAT_0,
            "vertical": "metres above the EGM2008 geoid (Copernicus DEM)",
            "chunk_size_m": aoi.CHUNK_SIZE_M,
        },
        "aoi": stats["aoi"],
        "datasets": [
            {
                "id": "osm_chongqing",
                "title": "OpenStreetMap — Chongqing municipality extract",
                "layers": ["roads", "buildings", "water", "landuse", "poi", "rail", "boundaries"],
                "source_url": "https://download.openstreetmap.fr/extracts/asia/china/chongqing-latest.osm.pbf",
                "source_sha256": extract["source"]["sha256"],
                "source_bytes": extract["source"]["bytes"],
                "license": "ODbL-1.0",
                "license_url": OSM_LICENSE["license_url"],
                "attribution": "© OpenStreetMap contributors",
                "attribution_url": OSM_LICENSE["attribution_url"],
                "redistribution": "permitted; derivative databases must remain ODbL (share-alike)",
                "files": [
                    "raw/chongqing_aoi.osm.pbf",
                    "raw/chongqing_areas.json.gz",
                    "normalized/chongqing_metamap.json",
                    "normalized/chongqing_building_lots.json",
                    "normalized/chongqing_water_landuse.json",
                    "normalized/chongqing_landmarks.json",
                    "normalized/chongqing_transit.json",
                    "normalized/chongqing_boundary.json",
                ],
            },
            {
                "id": "copernicus_dem_glo30",
                "title": "Copernicus DEM GLO-30 (1 arc-second DSM)",
                "layers": ["elevation"],
                "source_url": dem_provenance.get("tile_url"),
                "source_crop_sha256": dem_provenance.get("crop_sha256"),
                "license": "Copernicus DEM Instrument",
                "license_url": "https://dataspace.copernicus.eu/explore-data/data-collections/copernicus-contributing-missions/collections-description/COP-DEM",
                "attribution": "© DLR e.V. 2010-2014 and © Airbus Defence and Space GmbH 2014-2018, "
                               "provided under COPERNICUS by the European Union and ESA; all rights reserved",
                "redistribution": "permitted, including derived products, with the notice above",
                "files": [
                    "raw/dem/chongqing_aoi_copernicus_glo30_window.tif",
                    "normalized/chongqing_elevation.json",
                ],
            },
            {
                "id": "gtcsa_authored",
                "title": "GTCSA-authored enrichment (projection, district mapping, landmark reference points)",
                "license": "same as the repository",
                "attribution": "GTCSA project",
                "redistribution": "internal to the project",
                "files": ["normalized/coverage_stats.json", "manifest.json"],
            },
        ],
        "files": files,
        "counts": stats["counts"],
    }


def _extract_timestamp() -> str:
    """Timestamp of the raw AOI extract (keeps regeneration byte-identical)."""
    manifest = ROOT / "raw" / "extract_manifest.json"
    if manifest.exists():
        try:
            return json.loads(manifest.read_text(encoding="utf-8")).get("generated_utc") or "unknown"
        except json.JSONDecodeError:
            pass
    return "unknown"


def coverage_statistics(normalizer: Normalizer, chunks: list[dict], streets: list[dict],
                        metamap: dict, lots: dict) -> dict:
    buildings = normalizer.buildings
    total = len(buildings)
    height_tagged = sum(1 for row in buildings if row["height_source"] == "osm_height")
    levels_tagged = sum(1 for row in buildings if row["height_source"] == "osm_levels")
    estimated = total - height_tagged - levels_tagged
    footprint_total = sum(row["footprint_m2"] for row in buildings)
    footprint_observed_height = sum(
        row["footprint_m2"] for row in buildings if row["height_source"] in {"osm_height", "osm_levels"}
    )

    lane_length: dict[str, float] = {}
    lane_count: dict[str, int] = {}
    for lane in normalizer.lanes:
        if lane["lane_kind"] == "tram":
            continue
        length = lane.get("length_m") or 0.0
        lane_length[lane["class"]] = lane_length.get(lane["class"], 0.0) + length * 0.5
        lane_count[lane["class"]] = lane_count.get(lane["class"], 0) + 1

    highway_ways = max(1, normalizer.counters["highway_ways"])
    roads = {
        "highway_ways": normalizer.counters["highway_ways"],
        "walk_only_ways": normalizer.counters["walk_only_ways"],
        "kilometres_by_class": {key: round(value / 1000.0, 2) for key, value in sorted(lane_length.items())},
        "lanes_by_class": dict(sorted(lane_count.items())),
        "oneway_share": round(normalizer.counters["oneway_ways"] / highway_ways, 3),
        "lanes_tagged_share": round(normalizer.counters["lanes_tagged"] / highway_ways, 3),
        "width_tagged_share": round(normalizer.counters["width_tagged"] / highway_ways, 3),
        "maxspeed_tagged_share": round(normalizer.counters["speed_tagged"] / highway_ways, 3),
        "named_share": round(normalizer.counters["named_highway_ways"] / highway_ways, 3),
        "bridge_ways": normalizer.counters["bridge_ways"],
        "tunnel_ways": normalizer.counters["tunnel_ways"],
        "total_lane_length_km": round(
            sum((lane.get("length_m") or 0.0) for lane in normalizer.lanes if lane["lane_kind"] != "tram") / 1000.0, 2
        ),
    }

    chunk_total = len(chunks)
    with_lanes = sum(1 for chunk in chunks if chunk["lane_count"] > 0)
    with_buildings = sum(1 for chunk in chunks if chunk["building_lots"] > 0)
    water_chunks = sum(1 for chunk in chunks if chunk["water_m2"] > 5000.0)
    chunk_area = chunk_total * aoi.CHUNK_SIZE_M * aoi.CHUNK_SIZE_M
    water_area = sum(chunk["water_m2"] for chunk in chunks)

    gaps = list(dict.fromkeys(normalizer.gaps))
    if estimated:
        gaps.append(
            f"{estimated} of {total} buildings ({estimated / total * 100:.1f}%) have neither a height nor a "
            "building:levels tag; their height_m is a per-district median estimate flagged "
            "height_source=district_median_estimate"
        )
    if normalizer.counters["width_tagged"] / highway_ways < 0.5:
        gaps.append(
            "carriageway width is tagged on only "
            f"{normalizer.counters['width_tagged'] / highway_ways * 100:.1f}% of highway ways; the rest uses "
            "lanes x 3.25 m or the class default"
        )
    gaps.append(
        "terrain is a 30 m Copernicus DSM: it includes canopy and rooftops, so street height uses the 25th "
        "percentile of a 25 m ring; cliff faces and embankments are aliased at 30 m and need authored terraces"
    )
    gaps.append(
        "lane geometry keeps the OSM centreline; a dual carriageway split across two ways becomes two "
        "one-way lanes, and parallel-lane adjacency links are not modelled (one lane per direction)"
    )

    return {
        "format": "gtcsa.chongqing_coverage/1",
        "generated_by": "map_sources/chongqing/geo/scripts/normalize_chongqing.py (v1)",
        # The timestamp is the *input* extract's, not the wall clock, so a
        # regeneration from the same raw inputs is byte-identical.
        "generated_utc": _extract_timestamp(),
        "aoi": {
            "subareas": [
                {"key": box["key"], "label": box["label"], "bbox": list(box["bbox"])}
                for box in aoi.AOI_SUBAREAS
            ],
            "bbox_wgs84": {
                "south": aoi.AOI_BBOX[0], "west": aoi.AOI_BBOX[1],
                "north": aoi.AOI_BBOX[2], "east": aoi.AOI_BBOX[3],
            },
            "size_km": {
                "width": round((aoi.AOI_BBOX[3] - aoi.AOI_BBOX[1]) * aoi.M_PER_DEG_LON / 1000.0, 2),
                "depth": round((aoi.AOI_BBOX[2] - aoi.AOI_BBOX[0]) * aoi.M_PER_DEG_LAT / 1000.0, 2),
            },
        },
        "counts": {
            "chunks": chunk_total,
            "nodes": len(normalizer.nodes),
            "lanes": len(normalizer.lanes),
            "intersections": len(normalizer.intersections),
            "signalised_intersections": sum(1 for row in normalizer.intersections if row["has_traffic_light"]),
            "parked_spawns": len(normalizer.parked),
            "buildings": total,
            "named_streets": len(streets),
            "water_bodies": len(normalizer.water_bodies),
            "landuse_areas": len(normalizer.landuse),
            "landmarks": len(landmarks_document(normalizer)["landmarks"]),
            "transit_line_ways": len(normalizer.transit_lines),
            "transit_stations": len(normalizer.transit_stations),
            "district_boundaries": len(normalizer.boundaries),
        },
        "coverage": {
            "buildings": {
                "total": total,
                "height_tagged": height_tagged,
                "levels_tagged": levels_tagged,
                "estimated": estimated,
                "share_with_observed_height": round((height_tagged + levels_tagged) / total, 3) if total else 0.0,
                "share_height_tag_only": round(height_tagged / total, 3) if total else 0.0,
                "named": sum(1 for row in buildings if row["name"]),
                "footprint_area_m2": round(footprint_total, 1),
                "footprint_area_with_observed_height_m2": round(footprint_observed_height, 1),
                "footprint_share_with_observed_height": round(
                    footprint_observed_height / footprint_total, 3
                ) if footprint_total else 0.0,
                "by_archetype": _tally(buildings, "archetype"),
                "by_district": _tally(buildings, "district_name"),
            },
            "roads": roads,
            "chunks": {
                "total": chunk_total,
                "with_lanes": with_lanes,
                "with_buildings": with_buildings,
                "water_dominated": water_chunks,
                "covered_area_km2": round(chunk_area / 1e6, 2),
                "water_area_km2": round(water_area / 1e6, 2),
                "land_area_km2": round((chunk_area - water_area) / 1e6, 2),
            },
            "transit": {
                "monorail_ways": sum(1 for row in normalizer.transit_lines if row["railway"] == "monorail"),
                "subway_ways": sum(1 for row in normalizer.transit_lines if row["railway"] == "subway"),
                "stations": len(normalizer.transit_stations),
            },
        },
        "gaps": gaps,
        "files": {},
    }


# ---------------------------------------------------------------------------
# Contract validation (mirrors schema.rs and build_hk_chunks.py)
# ---------------------------------------------------------------------------


def validate_metamap(document: dict) -> list[str]:
    problems: list[str] = []
    if document.get("schema_version") != aoi.SCHEMA_VERSION:
        problems.append(f"schema_version {document.get('schema_version')} != {aoi.SCHEMA_VERSION}")
    if abs(float(document.get("chunk_size_m", 0.0)) - aoi.CHUNK_SIZE_M) > 1e-3:
        problems.append("chunk_size_m does not match the 128 m streaming contract")
    nodes, lanes = document["nodes"], document["lanes"]
    if not nodes:
        problems.append("document has no road nodes")
    if not lanes:
        problems.append("document has no lanes")
    for index, node in enumerate(nodes):
        if node["id"] != index:
            problems.append(f"node {index} id is {node['id']}")
            break
        if not node["name"]:
            problems.append(f"node {index} has no name")
            break
        if not all(isinstance(value, (int, float)) and math.isfinite(value) for value in node["pos"]):
            problems.append(f"node {index} has a non-finite position")
            break
        if node["width_m"] <= 0.0:
            problems.append(f"node {index} has no lane width")
            break
    node_ids = {node["id"] for node in nodes}
    for index, lane in enumerate(lanes):
        if lane["id"] != index:
            problems.append(f"lane {index} id is {lane['id']}")
            break
        if lane["from_node"] not in node_ids or lane["to_node"] not in node_ids:
            problems.append(f"lane {index} references an unknown node")
            break
        if lane["from_node"] == lane["to_node"]:
            problems.append(f"lane {index} starts and ends on one node")
            break
        if lane["width_m"] <= 0.0:
            problems.append(f"lane {index} has no width")
            break
        if not (0.5 <= lane["speed_limit_mps"] <= 70.0):
            problems.append(f"lane {index} speed {lane['speed_limit_mps']} m/s is implausible")
            break
        if len(lane["control_points"]) == 1:
            problems.append(f"lane {index} has a one-point centreline")
            break
        if lane["left_adjacent_lane"] == lane["id"] or lane["right_adjacent_lane"] == lane["id"]:
            problems.append(f"lane {index} is its own neighbour")
            break
    lane_ids = {lane["id"] for lane in lanes}
    for intersection in document["intersections"]:
        for lane in intersection["incoming_lanes"] + intersection["outgoing_lanes"]:
            if lane not in lane_ids:
                problems.append(f"intersection {intersection['id']} references unknown lane {lane}")
                break
        if intersection["has_traffic_light"] and intersection["cycle_secs"] <= 0.0:
            problems.append(f"intersection {intersection['id']} has no cycle length")
            break
        if intersection["radius_m"] <= 0.0:
            problems.append(f"intersection {intersection['id']} has no radius")
            break
    coords = [(chunk["coord"]["cx"], chunk["coord"]["cz"]) for chunk in document["chunks"]]
    if len(coords) != len(set(coords)):
        problems.append("duplicate chunk coordinates")
    for spawn in document["parked_vehicles"]:
        if not all(isinstance(value, (int, float)) and math.isfinite(value) for value in spawn["pos"]):
            problems.append("parked spawn has a non-finite position")
            break
    return problems


def validate_lots(document: dict, metamap: dict) -> list[str]:
    problems: list[str] = []
    chunks = {(chunk["coord"]["cx"], chunk["coord"]["cz"]): chunk for chunk in metamap["chunks"]}
    seen: set[tuple[int, int]] = set()
    archetypes = {entry["id"] for entry in document["archetypes"]}
    for chunk in document["chunks"]:
        coord = (chunk["cx"], chunk["cz"])
        if coord in seen:
            problems.append(f"duplicate lot chunk {coord}")
            break
        seen.add(coord)
        if coord not in chunks:
            problems.append(f"lot chunk {coord} is not in the metamap")
            break
        if chunk["building_lots"] != len(chunk["lots"]):
            problems.append(f"lot chunk {coord} count {chunk['building_lots']} != {len(chunk['lots'])}")
            break
        origin_x, origin_z = coord[0] * aoi.CHUNK_SIZE_M, coord[1] * aoi.CHUNK_SIZE_M
        for lot in chunk["lots"]:
            if lot["archetype"] not in archetypes:
                problems.append(f"chunk {coord} lot {lot['id']} has an unknown archetype")
                break
            if lot["height_m"] is None or lot["height_m"] <= 0.0:
                problems.append(f"chunk {coord} lot {lot['id']} has no height")
                break
            if lot["floors"] is None or lot["floors"] <= 0:
                problems.append(f"chunk {coord} lot {lot['id']} has no floors")
                break
            if not (origin_x <= lot["center"][0] < origin_x + aoi.CHUNK_SIZE_M
                    and origin_z <= lot["center"][1] < origin_z + aoi.CHUNK_SIZE_M):
                problems.append(f"chunk {coord} lot {lot['id']} centre is outside the chunk")
                break
            if lot["polygon"][0] != lot["polygon"][-1]:
                problems.append(f"chunk {coord} lot {lot['id']} polygon is not closed")
                break
    return problems


# ---------------------------------------------------------------------------
# IO
# ---------------------------------------------------------------------------


def write_json(path: Path, document: dict, compact: bool = False) -> dict:
    path.parent.mkdir(parents=True, exist_ok=True)
    body = json.dumps(document, separators=(",", ":"), ensure_ascii=False) if compact \
        else json.dumps(document, indent=1, ensure_ascii=False)
    text = body + "\n"
    path.write_text(text, encoding="utf-8")
    return {
        "path": str(path.relative_to(ROOT)),
        "bytes": path.stat().st_size,
        "sha256": hashlib.sha256(text.encode()).hexdigest(),
    }


def load_inputs() -> tuple[dict, object, dict, list[dict]]:
    if not DEM_DOC.exists():
        raise SystemExit(f"missing {DEM_DOC}; run scripts/build_dem_grid.py first")
    if not RAW_PBF.exists():
        raise SystemExit(f"missing {RAW_PBF}; run scripts/extract_aoi.py first")
    if not RAW_AREAS.exists():
        raise SystemExit(f"missing {RAW_AREAS}; run scripts/extract_aoi.py first")
    dem_document = json.loads(DEM_DOC.read_text(encoding="utf-8"))
    dem_grid = demgrid.load_grid(dem_document)
    with gzip.open(RAW_AREAS, "rt", encoding="utf-8") as handle:
        areas_document = json.load(handle)
    scan = Scan()
    scan.apply_file(str(RAW_PBF), locations=True)
    return dem_document, dem_grid, areas_document, scan


def build_normalizer() -> tuple[Normalizer, dict, dict]:
    dem_document, dem_grid, areas_document, scan = load_inputs()
    normalizer = Normalizer(dem_document, dem_grid)

    ways = sorted(scan.ways, key=lambda row: row["osm_id"])
    for way in ways:
        tags = way["tags"]
        if tags.get("highway") or tags.get("railway"):
            for ref in set(way["refs"]):
                normalizer.node_use[ref] = normalizer.node_use.get(ref, 0) + 1
    for way in ways:
        tags = way["tags"]
        if tags.get("building"):
            if way["coords"][0] == way["coords"][-1]:
                normalizer.add_building(tags, way["coords"], "way", way["osm_id"])
        elif tags.get("railway"):
            normalizer.add_railway(way)
        elif tags.get("highway"):
            normalizer.add_highway(way)

    normalizer.add_areas(areas_document)
    normalizer.name_water_bodies(scan.ways)
    normalizer.add_poi_nodes(scan.poi_nodes)
    normalizer.reconcile_curated_landmarks(scan.poi_nodes, scan.ways, areas_document["areas"])
    normalizer.add_tall_buildings_as_landmarks()
    normalizer.build_intersections()
    normalizer.build_parked()

    height_estimate = normalizer.estimate_missing_heights()
    chunks = normalizer.build_chunks()
    streets = normalizer.street_reference()
    return normalizer, {"height_estimate": height_estimate, "chunks": chunks, "streets": streets}, scan.census


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--check", action="store_true", help="validate the committed documents")
    parser.add_argument("--compact", action="store_true", help="write minified JSON")
    args = parser.parse_args(argv)

    if args.check:
        for path in (METAMAP, LOTS, WATER_LANDUSE, LANDMARKS, TRANSIT, BOUNDARY, STATS, MANIFEST_DOC):
            if not path.exists():
                print(f"[normalize] missing {path}", file=sys.stderr)
                return 1
        metamap = json.loads(METAMAP.read_text(encoding="utf-8"))
        lots = json.loads(LOTS.read_text(encoding="utf-8"))
        problems = validate_metamap(metamap) + validate_lots(lots, metamap)
        if problems:
            print(f"[normalize] {len(problems)} contract problem(s):", file=sys.stderr)
            for problem in problems[:20]:
                print("  - " + problem, file=sys.stderr)
            return 1
        stats = json.loads(STATS.read_text(encoding="utf-8"))
        for name, entry in stats.get("files", {}).items():
            path = ROOT / entry["path"]
            digest = hashlib.sha256(path.read_text(encoding="utf-8").encode()).hexdigest()
            if digest != entry["sha256"]:
                print(f"[normalize] {name} sha256 drifted from coverage_stats.json", file=sys.stderr)
                return 1
        print(
            f"[normalize] OK chunks={len(metamap['chunks'])} nodes={len(metamap['nodes'])} "
            f"lanes={len(metamap['lanes'])} intersections={len(metamap['intersections'])} "
            f"lots={sum(chunk['building_lots'] for chunk in lots['chunks'])}"
        )
        return 0

    normalizer, derived, scan_census = build_normalizer()
    chunks = derived["chunks"]
    heights = derived["height_estimate"]
    metamap = metamap_document(normalizer, chunks, derived["streets"], heights)
    lots = lots_document(normalizer, chunks, heights)
    water = water_landuse_document(normalizer)
    landmark_doc = landmarks_document(normalizer)
    transit = transit_document(normalizer)
    boundary = boundary_document(normalizer)

    problems = validate_metamap(metamap) + validate_lots(lots, metamap)
    if problems:
        print(f"[normalize] {len(problems)} contract problem(s):", file=sys.stderr)
        for problem in problems[:20]:
            print("  - " + problem, file=sys.stderr)
        return 1

    stats = coverage_statistics(normalizer, chunks, derived["streets"], metamap, lots)
    files = {}
    files["metamap"] = write_json(METAMAP, metamap, compact=args.compact)
    files["building_lots"] = write_json(LOTS, lots, compact=args.compact)
    files["water_landuse"] = write_json(WATER_LANDUSE, water, compact=args.compact)
    files["landmarks"] = write_json(LANDMARKS, landmark_doc, compact=args.compact)
    files["transit"] = write_json(TRANSIT, transit, compact=args.compact)
    files["boundary"] = write_json(BOUNDARY, boundary, compact=args.compact)
    files["elevation"] = {
        "path": str(DEM_DOC.relative_to(ROOT)),
        "bytes": DEM_DOC.stat().st_size,
        "sha256": hashlib.sha256(DEM_DOC.read_text(encoding="utf-8").encode()).hexdigest(),
    }
    stats["files"] = files
    stats["inputs"] = {
        "osm_aoi_pbf": str(RAW_PBF.relative_to(ROOT)),
        "osm_areas": str(RAW_AREAS.relative_to(ROOT)),
        "encoder": "pyosmium + shapely + numpy + rasterio",
        "scan": scan_census,
    }
    write_json(STATS, stats)
    manifest = manifest_document(files, stats)
    write_json(MANIFEST_DOC, manifest)
    print(
        f"[normalize] chunks={len(chunks)} nodes={len(normalizer.nodes)} lanes={len(normalizer.lanes)} "
        f"intersections={len(normalizer.intersections)} buildings={len(normalizer.buildings)} "
        f"water={len(normalizer.water_bodies)} landuse={len(normalizer.landuse)} "
        f"landmarks={landmark_doc['count']} transit={len(normalizer.transit_lines)}"
    )
    for name, entry in files.items():
        print(f"[normalize] {name:<14} {entry['bytes'] / 1024:9.1f} KiB  {entry['path']}")
    print(f"[normalize] coverage     {STATS.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())



