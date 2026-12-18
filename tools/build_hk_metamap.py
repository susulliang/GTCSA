#!/usr/bin/env python3
"""Build `assets/maps/hk_downtown/metamap.json` — the v0.2.3 city geography layer.

Inputs
------
* `tools/cache/hk_osm_raw.json` — the cached OpenStreetMap reference envelope
  (see `tools/fetch_osm_hk.py`; ODbL, (c) OpenStreetMap contributors).
* `crates/GTCSA/src/metamap/fixtures/hk_central_v022.json` — the shipped v0.2.2
  Central hero block (60 nodes / 82 lanes / 4 intersections / 3 parked spawns).
  It is copied into the city document **verbatim**, ids included, so the driving
  graph, the police response and every v0.2.1 / v0.2.2 anchor keep working.

Output
------
A schema-version-3 `CityMetaMap` covering **1,280 m x 768 m** as a contiguous
`10 x 6` grid of `128 m` chunks (`x -384..896`, `z -256..512`):

* the hero block (chunks `(-1,-1) (0,-1) (-1,0) (0,0)`) is untouched;
* four east-west corridor bands follow roadmap section 3 (waterfront highway,
  tram arterial, Queen's Road / Queensway, Hollywood Road / Caine Road);
* ten north-south cross streets carry the **real OSM street names and real
  longitudes** of Sheung Wan / Central / Admiralty / Wan Chai, snapped to a
  `16 m` authoring lattice;
* signalised junctions with per-corridor signal cycles, kerbside parked-vehicle
  spawns, three stepped alleys (`steep_alley`) and the Rumsey Street flyover
  (`elevated_flyover`).

Expansion is **outward only**: nothing inside the hero envelope is moved or
rescaled.  The only new geometry inside the envelope continues an existing
street axis through unbuilt ground (gateways / tapers) or crosses its empty
southern strip (Queen's Road band), so C2 can mesh the hero block unchanged.

Usage
-----
    python3 tools/build_hk_metamap.py             # build + self-check
    python3 tools/build_hk_metamap.py --check     # validate the committed file
    python3 tools/build_hk_metamap.py --check --overrides path/to/editor_overrides.json
    python3 tools/build_hk_metamap.py --allow-synthetic   # ignore the OSM cache

``--check`` also validates ``assets/maps/hk_downtown/editor_overrides.json``
when it exists (schema in ``tools/hk_editor_overrides.py``); an absent patch
passes with a notice.
"""

from __future__ import annotations

import argparse
import json
import math
import sys
from pathlib import Path

import city_pipeline
import hk_editor_overrides

ROOT = Path(__file__).resolve().parent.parent
#: The HK profile resolves to exactly the committed HK paths this generator has
#: always used; ``--city`` below only lets tooling state that explicitly.
PROFILE = city_pipeline.HK
OSM_CACHE = ROOT / "tools" / "cache" / "hk_osm_raw.json"
HERO_FIXTURE = ROOT / "crates" / "GTCSA" / "src" / "metamap" / "fixtures" / "hk_central_v022.json"
OUTPUT = PROFILE.metamap
LOTS = PROFILE.building_lots

# ---------------------------------------------------------------------------
# City envelope & projection
# ---------------------------------------------------------------------------

CHUNK_SIZE_M = 128.0
CITY_MIN_X = -384.0
CITY_MAX_X = 896.0
CITY_MIN_Z = -256.0
CITY_MAX_Z = 512.0
CITY_CHUNKS_X = 10
CITY_CHUNKS_Z = 6

#: WGS84 envelope (south, west, north, east) — the roadmap reference window.
OSM_ENVELOPE = (22.275, 114.152, 22.287, 114.178)
#: Longitude of Pedder Street / Des Voeux Road Central, mapped to `x = 0`.
PROJECT_LON_0 = 114.1586
#: Metres per degree of longitude: 2,476 m of shoreline -> 1,280 m (1.935:1).
PROJECT_X_SCALE = (CITY_MAX_X - CITY_MIN_X) / (OSM_ENVELOPE[3] - OSM_ENVELOPE[1])
#: Metres per degree of latitude for the reference z projection (0.576:1).
PROJECT_Z_SCALE = 64000.0
PROJECT_LAT_NORTH = 22.287

#: Hero envelope: the four chunks the v0.2.2 Central block occupies.
HERO_CHUNKS = ((-1, -1), (0, -1), (-1, 0), (0, 0))
HERO_MIN_X, HERO_MAX_X = -128.0, 128.0
HERO_MIN_Z, HERO_MAX_Z = -128.0, 128.0

#: `PLAYABLE_BOUNDS_*` in map_hk_v021_anchors.rs must stay byte-identical; the
#: city envelope is a separate, larger bound handed to C2 / phase G.
PLAYABLE_BOUNDS_MIN = (-94.0, 0.0, -112.0)
PLAYABLE_BOUNDS_MAX = (72.0, 20.0, 56.0)

# ---------------------------------------------------------------------------
# Street composition (roadmap section 3)
# ---------------------------------------------------------------------------

#: North-south cross streets: (OSM name, curated class, curated speed m/s).
#: The x position is *read from the cached OSM data* (real longitude) and only
#: snapped to the 16 m authoring lattice.
NS_STREETS = (
    ("Hillier Street", "side_street", 9.7),
    ("Rumsey Street", "urban_main", 12.5),
    ("Wyndham Street", "side_street", 9.7),
    ("Murray Road", "urban_main", 12.5),
    ("Tim Wa Avenue", "urban_main", 12.5),
    ("Lung Hop Street", "urban_main", 12.5),
    ("Fenwick Street", "side_street", 9.7),
    ("Luard Road", "side_street", 9.7),
    ("O'Brien Road", "side_street", 9.7),
    ("Fleming Road", "urban_main", 12.5),
)
NS_LATTICE_M = 16.0
NS_MIN_ABS_X = 176.0
NS_MIN_SPACING_M = 56.0

#: East-west corridor bands.  `eb` / `wb` are lateral offsets from the band
#: centreline; Hong Kong drives on the left, so eastbound sits on the `-z` side.
CORRIDORS = (
    {
        "key": "connaught",
        "z": -208.0,
        "y": 0.0,
        "class": "waterfront_highway",
        "speed": 19.4,
        "width": 3.6,
        "eb": (-1.8, -5.4, -9.0),
        "wb": (1.8, 5.4, 9.0),
        "tram": False,
        "cycle": 64.0,
        "names": (
            (-128.0, "Connaught Road West"),
            (128.0, "Connaught Road Central"),
            (480.0, "Harcourt Road"),
            (float("inf"), "Gloucester Road"),
        ),
        "label": "Connaught Road",
    },
    {
        "key": "desvoeux",
        "z": -12.0,
        "y": 0.1,
        "class": "tram_arterial",
        "speed": 13.9,
        "width": 4.0,
        "eb": (-2.95, -6.55),
        "wb": (2.95, 6.55),
        "tram": True,
        "cycle": 56.0,
        "names": (
            (-128.0, "Des Voeux Road West"),
            (384.0, "Des Voeux Road Central"),
            (float("inf"), "Hennessy Road"),
        ),
        "label": "Des Voeux Road",
    },
    {
        "key": "queens",
        "z": 96.0,
        "y": 0.1,
        "class": "urban_main",
        "speed": 12.5,
        "width": 3.6,
        "eb": (-2.4, -6.0),
        "wb": (2.4, 6.0),
        "tram": False,
        "cycle": 48.0,
        "names": (
            (-128.0, "Queen's Road Central"),
            (384.0, "Queensway"),
            (float("inf"), "Johnston Road"),
        ),
        "label": "Queen's Road",
    },
    {
        "key": "hollywood",
        "z": 224.0,
        "y": 0.1,
        "class": "side_street",
        "speed": 9.7,
        "width": 4.0,
        "eb": (-2.0,),
        "wb": (2.0,),
        "tram": False,
        "cycle": 40.0,
        "names": (
            (0.0, "Hollywood Road"),
            (float("inf"), "Caine Road"),
        ),
        "label": "Hollywood Road",
    },
)

#: Stepped pedestrian alleys climbing from the Hollywood Road band.
STEEP_ALLEYS = (
    ("Pottinger Street", -190.0, 6.0),
    ("Shelley Street", -280.0, 6.0),
    ("Tai Yuen Street", 864.0, 0.1),
)
ALLEY_MOUTH_Z = 224.0
ALLEY_TOP_Z = 320.0
ALLEY_WIDTH_M = 2.4
ALLEY_SPEED_MPS = 4.2

#: x stations the Queen's Road band adds so the hero block's northbound streets
#: (Central Boulevard / East Market Avenue) can junction onto it.
HERO_LINK_XS = (0.0, 28.0)

#: Rumsey Street flyover: grade-separated waterfront ramp (roadmap C1).
FLYOVER = {
    "name": "Rumsey Street Flyover",
    "z": -180.0,
    "peak_y": 6.5,
    "x_start": -320.0,
    "x_ramp_up": -288.0,
    "x_ramp_down": -208.0,
    "x_end": -176.0,
    "width": 3.6,
    "speed": 16.7,
}

#: Kerbside parked-vehicle archetypes per district (asset ids from workstream E).
PARKED_ARCHETYPES = {
    "sheung_wan": ("hk_taxi", "delivery_van", "minibus_red"),
    "central": ("hk_taxi", "cyber_coupe", "delivery_van"),
    "admiralty": ("hk_taxi", "cyber_coupe", "police_car"),
    "wan_chai": ("minibus_red", "hk_taxi", "delivery_van"),
    "mid_levels": ("cyber_coupe", "delivery_van", "hk_taxi"),
}

#: Landmark stops the outer city publishes (bus stands / taxi ranks for C2).
CORRIDOR_STOPS = (
    ("city_central_piers", -208.0, 32.0),
    ("city_wanchai_ferry", -208.0, 736.0),
    ("city_sheung_wan_market", -12.0, -240.0),
    ("city_wanchai_market", -12.0, 784.0),
    ("city_admiralty_station", 96.0, 304.0),
    ("city_midlevels_terrace", 224.0, -280.0),
)


# ---------------------------------------------------------------------------
# Small helpers
# ---------------------------------------------------------------------------


def project_lon(lon: float) -> float:
    return (lon - PROJECT_LON_0) * PROJECT_X_SCALE


def project_lat(lat: float) -> float:
    return (PROJECT_LAT_NORTH - lat) * PROJECT_Z_SCALE + CITY_MIN_Z


def snap(value: float, lattice: float) -> float:
    return round(value / lattice) * lattice


def district_of_chunk(cx: int, cz: int) -> str:
    if cz >= 3:
        return "mid_levels"
    if cz == 2 and cx <= 2:
        return "mid_levels"
    if cx <= -2:
        return "sheung_wan"
    if cx <= 0:
        return "central"
    if cx <= 2:
        return "admiralty"
    return "wan_chai"


def chunk_of(x: float, z: float) -> tuple[int, int]:
    return (int(math.floor(x / CHUNK_SIZE_M)), int(math.floor(z / CHUNK_SIZE_M)))


def district_at(x: float, z: float) -> str:
    return district_of_chunk(*chunk_of(x, z))


def corridor_street_name(corridor: dict, x: float) -> str:
    for limit, name in corridor["names"]:
        if x < limit:
            return name
    return corridor["names"][-1][1]


def clean_name(name: str) -> str:
    """`'林士街 Rumsey Street'` -> `'Rumsey Street'` (ASCII suffix)."""
    index = next((i for i, ch in enumerate(name) if ord(ch) < 128), 0)
    return name[index:].strip() or name


def slug(text: str) -> str:
    return "".join(ch.lower() if ch.isalnum() else "_" for ch in text).strip("_")


# ---------------------------------------------------------------------------
# OSM reference extraction
# ---------------------------------------------------------------------------


def load_osm_reference(allow_synthetic: bool) -> dict:
    if not OSM_CACHE.exists():
        if not allow_synthetic:
            raise SystemExit(
                f"{OSM_CACHE} is missing; run tools/fetch_osm_hk.py (or pass --allow-synthetic)"
            )
        return {"available": False, "streets": {}, "buildings": {}, "fetched_utc": None}

    document = json.loads(OSM_CACHE.read_text(encoding="utf-8"))
    drivable = {
        "trunk",
        "trunk_link",
        "primary",
        "primary_link",
        "secondary",
        "secondary_link",
        "tertiary",
        "tertiary_link",
        "residential",
        "unclassified",
        "living_street",
    }
    streets: dict[str, dict] = {}
    buildings: dict[tuple[int, int], int] = {}
    for element in document.get("elements", []):
        tags = element.get("tags") or {}
        name = tags.get("name")
        if tags.get("building"):
            center = element.get("center")
            if not center:
                continue
            x = project_lon(center["lon"])
            z = project_lat(center["lat"])
            if CITY_MIN_X <= x < CITY_MAX_X and CITY_MIN_Z <= z < CITY_MAX_Z:
                key = chunk_of(x, z)
                buildings[key] = buildings.get(key, 0) + 1
            continue
        geometry = element.get("geometry")
        if not name or not geometry or tags.get("highway") not in drivable:
            continue
        entry = streets.setdefault(clean_name(name), {"lons": [], "name_zh": name, "classes": set()})
        entry["lons"].extend(point["lon"] for point in geometry)
        entry["classes"].add(tags["highway"])
    for entry in streets.values():
        entry["lon"] = sum(entry["lons"]) / len(entry["lons"])
        entry["classes"] = sorted(entry["classes"])
        del entry["lons"]

    return {
        "available": True,
        "streets": streets,
        "buildings": buildings,
        "fetched_utc": document.get("fetched_utc"),
        "attribution": document.get("source", {}),
    }


def resolve_ns_streets(reference: dict, allow_synthetic: bool) -> list[dict]:
    resolved = []
    used_x: list[float] = []
    for index, (name, road_class, speed) in enumerate(NS_STREETS):
        osm = reference["streets"].get(name)
        if osm is None:
            if not allow_synthetic:
                raise SystemExit(f"OSM cache has no '{name}'; rerun tools/fetch_osm_hk.py")
            lon = PROJECT_LON_0 + (-300.0 + index * 128.0) / PROJECT_X_SCALE
            osm = {"lon": lon, "name_zh": name, "classes": []}
        raw_x = project_lon(osm["lon"])
        x = snap(raw_x, NS_LATTICE_M)
        if abs(x) < NS_MIN_ABS_X:
            x = math.copysign(NS_MIN_ABS_X, raw_x if raw_x else 1.0)
        if any(abs(x - other) < NS_MIN_SPACING_M for other in used_x):
            raise SystemExit(f"cross street '{name}' lands at x={x:.0f} m, too close to a neighbour")
        used_x.append(x)
        resolved.append(
            {
                "name": name,
                "name_zh": osm.get("name_zh", name),
                "x": x,
                "osm_lon": osm["lon"],
                "osm_x": raw_x,
                "class": road_class,
                "speed": speed,
                "osm_classes": osm.get("classes", []),
            }
        )
    resolved.sort(key=lambda street: street["x"])
    return resolved


# ---------------------------------------------------------------------------
# Document builder
# ---------------------------------------------------------------------------


class Builder:
    def __init__(self, hero: dict):
        self.nodes: list[dict] = []
        self.lanes: list[dict] = []
        self.intersections: list[dict] = []
        self.parked: list[dict] = []
        self.node_by_pos: dict[tuple[float, float, float], int] = {}
        self.path_lanes: dict[tuple[str, str], list[tuple[float, list[int]]]] = {}
        self.junction_specs: list[dict] = []
        self.hero = hero
        self.lane_start = len(hero["lanes"])
        self.node_start = len(hero["nodes"])
        self.nodes.extend(json.loads(json.dumps(hero["nodes"])))
        self.lanes.extend(json.loads(json.dumps(hero["lanes"])))
        self.intersections.extend(json.loads(json.dumps(hero["intersections"])))
        self.parked.extend(json.loads(json.dumps(hero["parked_vehicles"])))
        for node in hero["nodes"]:
            key = (round(node["pos"][0], 3), round(node["pos"][1], 3), round(node["pos"][2], 3))
            self.node_by_pos[key] = node["id"]

    # -- nodes -----------------------------------------------------------
    def node(
        self,
        x: float,
        y: float,
        z: float,
        *,
        name: str,
        width: float,
        kind: str,
        stop: str | None = None,
    ) -> int:
        key = (round(x, 3), round(y, 3), round(z, 3))
        existing = self.node_by_pos.get(key)
        if existing is not None:
            if stop and not self.nodes[existing].get("stop"):
                self.nodes[existing]["stop"] = stop
            return existing
        node_id = len(self.nodes)
        self.nodes.append(
            {
                "id": node_id,
                "name": name,
                "pos": [round(x, 3), round(y, 3), round(z, 3)],
                "junction_id": None,
                "width_m": width,
                "lane_kind": kind,
                "stop": stop,
            }
        )
        self.node_by_pos[key] = node_id
        return node_id

    def node_at(self, x: float, y: float, z: float) -> int | None:
        return self.node_by_pos.get((round(x, 3), round(y, 3), round(z, 3)))

    # -- lanes -----------------------------------------------------------
    def lane(
        self,
        from_node: int,
        to_node: int,
        *,
        street: str,
        road_class: str,
        width: float,
        speed: float,
        kind: str = "road",
        tram: bool = False,
        two_way: bool = False,
        stop: str | None = None,
        control: list[list[float]] | None = None,
    ) -> int:
        a = self.nodes[from_node]["pos"]
        b = self.nodes[to_node]["pos"]
        lane_id = len(self.lanes)
        self.lanes.append(
            {
                "id": lane_id,
                "street_name": street,
                "district": district_at((a[0] + b[0]) * 0.5, (a[2] + b[2]) * 0.5),
                "class": road_class,
                "from_node": from_node,
                "to_node": to_node,
                "left_adjacent_lane": None,
                "right_adjacent_lane": None,
                "width_m": width,
                "speed_limit_mps": round(speed, 4),
                "is_tram_track": tram,
                "control_points": control or [],
                "lane_kind": kind,
                "two_way": two_way,
                "stop_label": stop,
            }
        )
        return lane_id

    def path(
        self,
        stations: list,
        *,
        street,
        road_class: str,
        width: float,
        speed: float,
        kind: str = "road",
        tram: bool = False,
        two_way: bool = False,
        stop: str | None = None,
        group: tuple[str, str] | None = None,
        offset: float = 0.0,
        prefix: str = "lane",
    ) -> list[int]:
        """Create a node chain plus one lane per consecutive station pair.

        `stations` entries are `(x, y, z[, stop])` tuples or existing node ids.
        `street` may be a callable taking the segment midpoint x.
        """
        node_ids: list[int] = []
        for index, station in enumerate(stations):
            if isinstance(station, int):
                node_ids.append(station)
                continue
            x, y, z = station[0], station[1], station[2]
            node_ids.append(
                self.node(
                    x,
                    y,
                    z,
                    name=f"{prefix}_{index}",
                    width=width,
                    kind=kind,
                    stop=station[3] if len(station) > 3 else None,
                )
            )
        created: list[int] = []
        for a, b in zip(node_ids, node_ids[1:]):
            mid_x = (self.nodes[a]["pos"][0] + self.nodes[b]["pos"][0]) * 0.5
            name = street(mid_x) if callable(street) else street
            created.append(
                self.lane(
                    a,
                    b,
                    street=name,
                    road_class=road_class,
                    width=width,
                    speed=speed,
                    kind=kind,
                    tram=tram,
                    two_way=two_way,
                    stop=stop,
                    control=[],
                )
            )
        if group is not None:
            self.path_lanes.setdefault(group, []).append((offset, created))
        return created

    # -- junctions -------------------------------------------------------
    def add_junction(self, x: float, z: float, name: str, cycle: float) -> None:
        if any(abs(s["x"] - x) < 1e-3 and abs(s["z"] - z) < 1e-3 for s in self.junction_specs):
            return
        self.junction_specs.append({"x": x, "z": z, "name": name, "cycle": cycle})

    def junction_nodes(self, spec: dict) -> list[int]:
        """The box nodes of a junction: inner corridor lanes, cross lanes, mouth."""
        corridor = next((c for c in CORRIDORS if abs(c["z"] - spec["z"]) < 1e-3), None)
        nodes: list[int] = []
        if corridor is not None:
            for offset in (corridor["eb"][0], corridor["wb"][0]):
                node = self.node_at(spec["x"], corridor["y"], spec["z"] + offset)
                if node is not None:
                    nodes.append(node)
        for dx in (2.4, -2.4, 0.0):
            node = self.node_at(spec["x"] + dx, 0.1, spec["z"])
            if node is not None and node not in nodes:
                nodes.append(node)
        return nodes


def build(allow_synthetic: bool = False) -> dict:
    hero = json.loads(HERO_FIXTURE.read_text(encoding="utf-8"))
    reference = load_osm_reference(allow_synthetic)
    ns_streets = resolve_ns_streets(reference, allow_synthetic)

    builder = Builder(hero)
    ns_xs = [street["x"] for street in ns_streets]
    alley_xs = [x for _, x, _ in STEEP_ALLEYS]

    for corridor in CORRIDORS:
        stations_x = [CITY_MIN_X] + ns_xs + [CITY_MAX_X]
        if corridor["key"] == "hollywood":
            stations_x = sorted({CITY_MIN_X, *ns_xs, *alley_xs, CITY_MAX_X})
        if corridor["key"] == "queens":
            stations_x = sorted({*stations_x, *HERO_LINK_XS})
        # Split the long hero-envelope crossing so every chunk in the band owns
        # at least one lane segment (C2 streams chunks independently).
        if corridor["key"] != "desvoeux":
            stations_x = sorted({*stations_x, 0.0})
        if corridor["key"] == "desvoeux":
            _build_des_voeux_band(builder, corridor, ns_xs)
        else:
            for direction, offsets in (("eb", corridor["eb"]), ("wb", corridor["wb"])):
                for offset in offsets:
                    ordered = stations_x if direction == "eb" else list(reversed(stations_x))
                    builder.path(
                        [(x, corridor["y"], corridor["z"] + offset) for x in ordered],
                        street=lambda mid, c=corridor: corridor_street_name(c, mid),
                        road_class=corridor["class"],
                        width=corridor["width"],
                        speed=corridor["speed"],
                        group=(corridor["key"], direction),
                        offset=offset,
                        prefix=f"{corridor['key']}_{direction}_{slug(str(offset))}",
                    )
        for x in ns_xs:
            builder.add_junction(x, corridor["z"], f"{ns_streets[ns_xs.index(x)]['name']} / {corridor['label']}", corridor["cycle"])

    # north-south cross streets
    ns_z = [CITY_MIN_Z, -208.0, -12.0, 96.0, 224.0, 384.0, CITY_MAX_Z]
    for street in ns_streets:
        x = street["x"]
        for direction, dx in (("ub", 2.4), ("db", -2.4)):
            ordered = ns_z if direction == "ub" else list(reversed(ns_z))
            builder.path(
                [(x + dx, 0.1, z) for z in ordered],
                street=street["name"],
                road_class=street["class"],
                width=4.0,
                speed=street["speed"],
                group=("ns:" + street["name"], direction),
                offset=x + dx,
                prefix=f"{slug(street['name'])}_{direction}",
            )

    _build_alleys(builder)
    _build_flyover(builder)
    _build_hero_links(builder)
    _connect_junctions(builder, ns_streets)
    _apply_adjacency(builder)
    _apply_corridor_stops(builder)
    _emit_intersections(builder)
    _emit_parked(builder, ns_streets)
    chunks = _emit_chunks(builder, reference)

    return {
        "schema_version": 3,
        "generated_by": "v0.2.3 workstream C1: tools/build_hk_metamap.py",
        "source": {
            "osm_cache": "tools/cache/hk_osm_raw.json",
            "osm_fetched_utc": reference.get("fetched_utc"),
            "license": "ODbL-1.0",
            "copyright": "© OpenStreetMap contributors",
            "attribution": "assets/maps/hk_downtown/ATTRIBUTION.md",
            "hero_fixture": "crates/GTCSA/src/metamap/fixtures/hk_central_v022.json",
        },
        "projection": {
            "crs": "EPSG:4326 -> world metres",
            "envelope": {
                "south": OSM_ENVELOPE[0],
                "west": OSM_ENVELOPE[1],
                "north": OSM_ENVELOPE[2],
                "east": OSM_ENVELOPE[3],
            },
            "x": "x_m = (lon - 114.1586) * 49230.77  (longitude, 1.935:1 compression)",
            "z_reference": "z_m = (22.287 - lat) * 64000 - 256  (reference only; corridor bands are stylised)",
            "z_note": "the four corridor z bands follow roadmap section 3 so the hero block keeps its coordinates",
        },
        "city_bounds": {
            "min": [CITY_MIN_X, -8.0, CITY_MIN_Z],
            "max": [CITY_MAX_X, 320.0, CITY_MAX_Z],
            "chunk_size_m": CHUNK_SIZE_M,
            "chunks_x": CITY_CHUNKS_X,
            "chunks_z": CITY_CHUNKS_Z,
        },
        "hero_envelope": {
            "min": [HERO_MIN_X, 0.0, HERO_MIN_Z],
            "max": [HERO_MAX_X, 20.0, HERO_MAX_Z],
            "playable_bounds_min": list(PLAYABLE_BOUNDS_MIN),
            "playable_bounds_max": list(PLAYABLE_BOUNDS_MAX),
            "note": "v0.2.1 PLAYABLE_BOUNDS stay authoritative for the hero block; city_bounds is the C2/G envelope",
        },
        "street_reference": [
            {
                "name": street["name"],
                "name_zh": street["name_zh"],
                "x_m": street["x"],
                "osm_lon": round(street["osm_lon"], 6),
                "osm_classes": street["osm_classes"],
                "class": street["class"],
            }
            for street in ns_streets
        ],
        "chunk_size_m": CHUNK_SIZE_M,
        "chunks": chunks,
        "nodes": builder.nodes,
        "lanes": builder.lanes,
        "intersections": builder.intersections,
        "parked_vehicles": builder.parked,
    }


def _build_des_voeux_band(builder: Builder, corridor: dict, ns_xs: list[float]) -> None:
    """Des Voeux / Hennessy: 2+2 road lanes + two tram tracks through the hero.

    The hero block already owns the x -87..37 section.  The band is built as a
    west continuation that ends on `dv_e_west` / `dv_w_west` and an east
    continuation that leaves `sc_e_east` / `sc_w_east`, with tapers for the outer
    lane and tram tracks that continue the hero tramway.
    """
    z, y = corridor["z"], corridor["y"]
    west_ns = [x for x in ns_xs if x < HERO_MIN_X]
    east_ns = [x for x in ns_xs if x > HERO_MAX_X]
    eb_inner, eb_outer = corridor["eb"]
    wb_inner, wb_outer = corridor["wb"]
    street = lambda mid, c=corridor: corridor_street_name(c, mid)

    def hero_node(x: float, dz: float) -> int:
        node = builder.node_at(x, y, z + dz)
        if node is None:
            raise SystemExit(f"hero node at ({x}, {z + dz}) is missing from the fixture")
        return node

    hero_eb_west = hero_node(-87.0, eb_inner)
    hero_wb_west = hero_node(-87.0, wb_inner)
    hero_eb_east = hero_node(37.0, eb_inner)
    hero_wb_east = hero_node(37.0, wb_inner)
    tram_eb_west = hero_node(-86.0, -2.8)
    tram_wb_west = hero_node(-86.0, 2.8)
    tram_eb_east = hero_node(-50.0, -2.8)
    tram_wb_east = hero_node(-50.0, 2.8)

    west_xs = [CITY_MIN_X] + west_ns
    east_xs = east_ns + [CITY_MAX_X]

    builder.path(
        [(x, y, z + eb_inner) for x in west_xs] + [hero_eb_west],
        street=street,
        road_class=corridor["class"],
        width=corridor["width"],
        speed=corridor["speed"],
        group=("desvoeux", "eb"),
        offset=eb_inner,
        prefix="dv_eb_west",
    )
    taper_west = builder.node(-128.0, y, z + eb_outer, name="dv_eb_taper_west", width=corridor["width"], kind="road")
    builder.path(
        [(x, y, z + eb_outer) for x in west_xs] + [taper_west],
        street=street,
        road_class=corridor["class"],
        width=corridor["width"],
        speed=corridor["speed"],
        group=("desvoeux", "eb"),
        offset=eb_outer,
        prefix="dv_eb_outer_west",
    )
    builder.lane(
        taper_west,
        hero_eb_west,
        street=corridor_street_name(corridor, -100.0),
        road_class=corridor["class"],
        width=corridor["width"],
        speed=corridor["speed"],
        control=[[-108.0, y, z + (eb_outer + eb_inner) * 0.5], [-87.0, y, z + eb_inner]],
    )

    builder.path(
        [hero_wb_west] + [(x, y, z + wb_inner) for x in reversed(west_xs)],
        street=street,
        road_class=corridor["class"],
        width=corridor["width"],
        speed=corridor["speed"],
        group=("desvoeux", "wb"),
        offset=wb_inner,
        prefix="dv_wb_west",
    )
    taper_west_wb = builder.node(-128.0, y, z + wb_outer, name="dv_wb_taper_west", width=corridor["width"], kind="road")
    builder.lane(
        hero_wb_west,
        taper_west_wb,
        street=corridor_street_name(corridor, -100.0),
        road_class=corridor["class"],
        width=corridor["width"],
        speed=corridor["speed"],
        control=[[-108.0, y, z + (wb_outer + wb_inner) * 0.5], [-128.0, y, z + wb_outer]],
    )
    builder.path(
        [(x, y, z + wb_outer) for x in reversed(west_xs)] + [taper_west_wb],
        street=street,
        road_class=corridor["class"],
        width=corridor["width"],
        speed=corridor["speed"],
        group=("desvoeux", "wb"),
        offset=wb_outer,
        prefix="dv_wb_outer_west",
    )

    diverge = builder.node(76.0, y, z + eb_outer, name="dv_eb_diverge_east", width=corridor["width"], kind="road")
    builder.lane(
        hero_eb_east,
        diverge,
        street=corridor_street_name(corridor, 50.0),
        road_class=corridor["class"],
        width=corridor["width"],
        speed=corridor["speed"],
        control=[[56.0, y, z + eb_inner], [76.0, y, z + eb_outer]],
    )
    builder.path(
        [hero_eb_east] + [(x, y, z + eb_inner) for x in east_xs],
        street=street,
        road_class=corridor["class"],
        width=corridor["width"],
        speed=corridor["speed"],
        group=("desvoeux", "eb"),
        offset=eb_inner,
        prefix="dv_eb_east",
    )
    builder.path(
        [diverge] + [(x, y, z + eb_outer) for x in east_xs],
        street=street,
        road_class=corridor["class"],
        width=corridor["width"],
        speed=corridor["speed"],
        group=("desvoeux", "eb"),
        offset=eb_outer,
        prefix="dv_eb_outer_east",
    )

    diverge_wb = builder.node(76.0, y, z + wb_outer, name="dv_wb_diverge_east", width=corridor["width"], kind="road")
    builder.lane(
        diverge_wb,
        hero_wb_east,
        street=corridor_street_name(corridor, 50.0),
        road_class=corridor["class"],
        width=corridor["width"],
        speed=corridor["speed"],
        control=[[56.0, y, z + wb_outer], [37.0, y, z + wb_inner]],
    )
    builder.path(
        [hero_wb_east] + [(x, y, z + wb_inner) for x in reversed(east_xs)],
        street=street,
        road_class=corridor["class"],
        width=corridor["width"],
        speed=corridor["speed"],
        group=("desvoeux", "wb"),
        offset=wb_inner,
        prefix="dv_wb_east",
    )
    builder.path(
        [(x, y, z + wb_outer) for x in reversed(east_xs)] + [diverge_wb],
        street=street,
        road_class=corridor["class"],
        width=corridor["width"],
        speed=corridor["speed"],
        group=("desvoeux", "wb"),
        offset=wb_outer,
        prefix="dv_wb_outer_east",
    )

    for direction, ordered, anchor, dz, anchor_first in (
        ("eb_west", west_xs, tram_eb_west, -2.8, False),
        ("wb_west", list(reversed(west_xs)), tram_wb_west, 2.8, True),
        ("eb_east", east_xs, tram_eb_east, -2.8, True),
        ("wb_east", list(reversed(east_xs)), tram_wb_east, 2.8, False),
    ):
        stations: list = [(x, y, z + dz) for x in ordered]
        stations = [anchor] + stations if anchor_first else stations + [anchor]
        builder.path(
            stations,
            street="Des Voeux Road Central Tramway",
            road_class=corridor["class"],
            width=2.6,
            speed=corridor["speed"],
            kind="tram",
            tram=True,
            prefix=f"tram_{direction}",
        )


def _build_alleys(builder: Builder) -> None:
    for name, x, top_y in STEEP_ALLEYS:
        mouth = builder.node_at(x, 0.1, ALLEY_MOUTH_Z)
        if mouth is None:
            mouth = builder.node(x, 0.1, ALLEY_MOUTH_Z, name=f"{slug(name)}_mouth", width=ALLEY_WIDTH_M, kind="service")
        top = builder.node(x, top_y, ALLEY_TOP_Z, name=f"{slug(name)}_top", width=ALLEY_WIDTH_M, kind="service")
        builder.lane(
            mouth,
            top,
            street=name,
            road_class="steep_alley",
            width=ALLEY_WIDTH_M,
            speed=ALLEY_SPEED_MPS,
            kind="service",
            two_way=True,
            control=[[x, (0.1 + top_y) * 0.5, ALLEY_MOUTH_Z + 48.0], [x, top_y, ALLEY_TOP_Z]],
        )
        # Connect the alley mouth to the Hollywood Road carriageways.
        for offset in (CORRIDORS[3]["eb"][0], CORRIDORS[3]["wb"][0]):
            corridor_node = builder.node_at(x, 0.1, 224.0 + offset)
            if corridor_node is None:
                continue
            builder.lane(
                corridor_node,
                mouth,
                street=name,
                road_class="side_street",
                width=ALLEY_WIDTH_M,
                speed=ALLEY_SPEED_MPS,
                kind="service",
                two_way=True,
            )
        builder.add_junction(x, ALLEY_MOUTH_Z, f"{name} Steps", 0.0)


def _build_flyover(builder: Builder) -> None:
    spec = FLYOVER
    xs = (spec["x_start"], spec["x_ramp_up"], spec["x_ramp_down"], spec["x_end"])
    heights = (0.0, spec["peak_y"], spec["peak_y"], 0.0)
    for direction, dz in (("eb", -1.8), ("wb", 1.8)):
        ordered = range(len(xs)) if direction == "eb" else reversed(range(len(xs)))
        nodes = []
        for index in ordered:
            nodes.append(
                builder.node(
                    xs[index],
                    heights[index],
                    spec["z"] + dz,
                    name=f"rumsey_flyover_{direction}_{index}",
                    width=spec["width"],
                    kind="road",
                )
            )
        for a, b in zip(nodes, nodes[1:]):
            builder.lane(
                a,
                b,
                street=spec["name"],
                road_class="elevated_flyover",
                width=spec["width"],
                speed=spec["speed"],
                control=[builder.nodes[a]["pos"], builder.nodes[b]["pos"]],
            )
    # Slip roads: flyover entry and exit for both directions.
    connaught = next(c for c in CORRIDORS if c["key"] == "connaught")
    for direction, entry_x, exit_x in (
        ("eb", spec["x_start"], spec["x_end"]),
        ("wb", spec["x_end"], spec["x_start"]),
    ):
        dz = -1.8 if direction == "eb" else 1.8
        highway_z = connaught["z"] + (connaught["eb"][0] if direction == "eb" else connaught["wb"][0])
        ramp_z = spec["z"] + dz
        entry_ramp = builder.node_at(entry_x, 0.0, ramp_z)
        entry_highway = builder.node_at(entry_x, connaught["y"], highway_z)
        exit_ramp = builder.node_at(exit_x, 0.0, ramp_z)
        exit_highway = builder.node_at(exit_x, connaught["y"], highway_z)
        if entry_ramp is not None and entry_highway is not None:
            builder.lane(
                entry_highway,
                entry_ramp,
                street=spec["name"],
                road_class="elevated_flyover",
                width=spec["width"],
                speed=spec["speed"],
                control=[[entry_x, 0.0, (ramp_z + highway_z) * 0.5], [entry_x, 0.0, ramp_z]],
            )
        if exit_ramp is not None and exit_highway is not None:
            builder.lane(
                exit_ramp,
                exit_highway,
                street=spec["name"],
                road_class="elevated_flyover",
                width=spec["width"],
                speed=spec["speed"],
                control=[[exit_x, 0.0, (ramp_z + highway_z) * 0.5], [exit_x, 0.0, highway_z]],
            )


def _build_hero_links(builder: Builder) -> None:
    """Carry the hero block's two north-south streets up to Queen's Road.

    The hero block's own lanes stop at z = 26 / 28 m.  These four continuation
    lanes run north along the same x axes (through unbuilt ground inside the
    hero envelope) to the Queen's Road band, and four connector lanes join the
    junction box.  Nothing authored by v0.2.2 moves.
    """
    corridor = next(c for c in CORRIDORS if c["key"] == "queens")
    y = corridor["y"]
    links = (
        ("Central Boulevard", -3.4, -3.4, 26.0, 0.0),
        ("Central Boulevard", 3.4, 3.4, 26.0, 0.0),
        ("East Market Avenue", 29.4, 29.4, 28.0, 28.0),
        ("East Market Avenue", 26.6, 26.6, 28.0, 28.0),
    )
    for name, x, _hero_x, hero_z, junction_x in links:
        northbound = hero_z < 96.0 and x in (-3.4, 29.4)
        tip = builder.node(x, y, corridor["z"], name=f"{slug(name)}_{x:+.1f}_tip", width=4.0, kind="road")
        hero_node = builder.node_at(x, 0.1, hero_z)
        if hero_node is None:
            continue
        if northbound:
            builder.lane(
                hero_node,
                tip,
                street=name,
                road_class="urban_main",
                width=4.0,
                speed=12.5,
                control=[[x, y, 60.0], [x, y, 96.0]],
            )
        else:
            builder.lane(
                tip,
                hero_node,
                street=name,
                road_class="urban_main",
                width=4.0,
                speed=12.5,
                control=[[x, y, 60.0], [x, y, hero_z]],
            )
        for offset in (corridor["eb"][0], corridor["wb"][0]):
            corridor_node = builder.node_at(junction_x, y, corridor["z"] + offset)
            if corridor_node is None:
                continue
            a, b = (tip, corridor_node) if northbound else (corridor_node, tip)
            builder.lane(
                a,
                b,
                street=name,
                road_class="urban_main",
                width=3.4,
                speed=12.5,
                kind="junction",
            )
        builder.add_junction(junction_x, corridor["z"], f"{name} / Queen's Road", corridor["cycle"])


def _connect_junctions(builder: Builder, ns_streets: list[dict]) -> None:
    """Eight directional turn edges through each signalised junction box."""
    for street in ns_streets:
        for corridor in CORRIDORS:
            x = street["x"]
            z = corridor["z"]
            y = corridor["y"]
            eb = builder.node_at(x, y, z + corridor["eb"][0])
            wb = builder.node_at(x, y, z + corridor["wb"][0])
            ub = builder.node_at(x + 2.4, 0.1, z)
            db = builder.node_at(x - 2.4, 0.1, z)
            if None in (eb, wb, ub, db):
                continue
            for a, b in ((eb, ub), (eb, db), (wb, ub), (wb, db), (ub, eb), (ub, wb), (db, eb), (db, wb)):
                builder.lane(
                    a,
                    b,
                    street=street["name"],
                    road_class=corridor["class"],
                    width=3.4,
                    speed=min(street["speed"], corridor["speed"]),
                    kind="junction",
                )


def _apply_adjacency(builder: Builder) -> None:
    for paths in builder.path_lanes.values():
        ordered = sorted(paths, key=lambda entry: entry[0])
        depth = min(len(lane_ids) for _, lane_ids in ordered)
        for segment in range(depth):
            column = [lane_ids[segment] for _, lane_ids in ordered]
            for index, lane_id in enumerate(column):
                if index > 0:
                    builder.lanes[lane_id]["left_adjacent_lane"] = column[index - 1]
                if index + 1 < len(column):
                    builder.lanes[lane_id]["right_adjacent_lane"] = column[index + 1]


def _apply_corridor_stops(builder: Builder) -> None:
    for label, z, x in CORRIDOR_STOPS:
        best = None
        for lane in builder.lanes[builder.lane_start :]:
            if lane["class"] not in {"waterfront_highway", "tram_arterial", "urban_main", "side_street"}:
                continue
            a = builder.nodes[lane["from_node"]]["pos"]
            b = builder.nodes[lane["to_node"]]["pos"]
            mid_x = (a[0] + b[0]) * 0.5
            mid_z = (a[2] + b[2]) * 0.5
            if abs(mid_z - z) > 6.0 or abs(mid_x - x) > 60.0:
                continue
            distance = abs(mid_x - x)
            if best is None or distance < best[0]:
                best = (distance, lane)
        if best is not None:
            best[1]["stop_label"] = label
            builder.nodes[best[1]["from_node"]]["stop"] = label


def _emit_intersections(builder: Builder) -> None:
    for spec in builder.junction_specs:
        spec["nodes"] = builder.junction_nodes(spec)
    node_to_spec: dict[int, dict] = {}
    for spec in builder.junction_specs:
        for node in spec["nodes"]:
            node_to_spec[node] = spec
        spec["incoming"] = []
        spec["outgoing"] = []
    for lane in builder.lanes[builder.lane_start :]:
        for node, bucket in ((lane["from_node"], "outgoing"), (lane["to_node"], "incoming")):
            spec = node_to_spec.get(node)
            if spec is not None and lane["id"] not in spec[bucket]:
                spec[bucket].append(lane["id"])
    next_id = len(builder.intersections)
    for spec in sorted(builder.junction_specs, key=lambda item: (item["z"], item["x"])):
        incoming = sorted(spec["incoming"])
        outgoing = sorted(spec["outgoing"])
        if not incoming and not outgoing:
            continue
        signalised = spec["cycle"] > 0.0
        builder.intersections.append(
            {
                "id": next_id,
                "name": spec["name"],
                "center": [round(spec["x"], 3), 0.1, round(spec["z"], 3)],
                "radius_m": 9.0 if signalised else 4.0,
                "incoming_lanes": incoming,
                "outgoing_lanes": outgoing,
                "has_traffic_light": signalised,
                "cycle_secs": spec["cycle"],
                "signal_offset_secs": round((abs(spec["x"]) * 0.37) % spec["cycle"], 2) if signalised else 0.0,
            }
        )
        for node in spec.get("nodes", []):
            builder.nodes[node]["junction_id"] = next_id
        next_id += 1


def _emit_parked(builder: Builder, ns_streets: list[dict]) -> None:
    for corridor in CORRIDORS:
        z = corridor["z"]
        for street in ns_streets:
            x = street["x"]
            archetypes = list(PARKED_ARCHETYPES[district_at(x, z)])
            builder.parked.append(
                {
                    "pos": [round(x + 2.4, 3), round(corridor["y"] + 0.1, 3), round(z + 9.0, 3)],
                    "yaw_rad": round(math.pi * 0.5, 4),
                    "allowed_archetypes": archetypes,
                }
            )
            builder.parked.append(
                {
                    "pos": [round(x - 2.4, 3), round(corridor["y"] + 0.1, 3), round(z - 9.0, 3)],
                    "yaw_rad": round(math.pi * 1.5, 4),
                    "allowed_archetypes": archetypes,
                }
            )
    for x, z in ((-64.0, -208.0), (208.0, 96.0), (656.0, 224.0), (-320.0, 224.0)):
        builder.parked.append(
            {
                "pos": [round(x, 3), 0.2, round(z + 6.0, 3)],
                "yaw_rad": 0.0,
                "allowed_archetypes": list(PARKED_ARCHETYPES[district_at(x, z)]),
            }
        )


def _emit_chunks(builder: Builder, reference: dict) -> list[dict]:
    chunks = []
    for cx, cz in HERO_CHUNKS:
        chunks.append(
            {
                "coord": {"cx": cx, "cz": cz},
                "district": district_of_chunk(cx, cz),
                "lane_count": 0,
                "building_lots": 0,
            }
        )
    hero = set(HERO_CHUNKS)
    building_counts = reference.get("buildings", {})
    for cz in range(int(CITY_MIN_Z // CHUNK_SIZE_M), int(CITY_MAX_Z // CHUNK_SIZE_M)):
        for cx in range(int(CITY_MIN_X // CHUNK_SIZE_M), int(CITY_MAX_X // CHUNK_SIZE_M)):
            if (cx, cz) in hero:
                continue
            chunks.append(
                {
                    "coord": {"cx": cx, "cz": cz},
                    "district": district_of_chunk(cx, cz),
                    "lane_count": 0,
                    "building_lots": building_counts.get((cx, cz), 0),
                }
            )
    index = {(chunk["coord"]["cx"], chunk["coord"]["cz"]): chunk for chunk in chunks}
    for lane in builder.lanes:
        a = builder.nodes[lane["from_node"]]["pos"]
        b = builder.nodes[lane["to_node"]]["pos"]
        chunk = index.get(chunk_of((a[0] + b[0]) * 0.5, (a[2] + b[2]) * 0.5))
        if chunk is not None:
            chunk["lane_count"] += 1
    return chunks


# ---------------------------------------------------------------------------
# Self-check
# ---------------------------------------------------------------------------


def check(document: dict) -> list[str]:
    problems: list[str] = []
    nodes = document["nodes"]
    lanes = document["lanes"]
    if document["schema_version"] != 3:
        problems.append("schema_version must be 3")
    if abs(document["chunk_size_m"] - CHUNK_SIZE_M) > 1e-6:
        problems.append("chunk_size_m must be 128.0")
    if len(document["chunks"]) != CITY_CHUNKS_X * CITY_CHUNKS_Z:
        problems.append(f"expected {CITY_CHUNKS_X * CITY_CHUNKS_Z} chunks, got {len(document['chunks'])}")
    coords = {(chunk["coord"]["cx"], chunk["coord"]["cz"]) for chunk in document["chunks"]}
    for cx in range(int(CITY_MIN_X // CHUNK_SIZE_M), int(CITY_MAX_X // CHUNK_SIZE_M)):
        for cz in range(int(CITY_MIN_Z // CHUNK_SIZE_M), int(CITY_MAX_Z // CHUNK_SIZE_M)):
            if (cx, cz) not in coords:
                problems.append(f"missing chunk ({cx},{cz})")
    for index, node in enumerate(nodes):
        if node["id"] != index:
            problems.append(f"node {index} id is {node['id']}")
        x, _, z = node["pos"]
        if not (CITY_MIN_X <= x <= CITY_MAX_X and CITY_MIN_Z <= z <= CITY_MAX_Z):
            problems.append(f"node {node['name']} escapes the city envelope at ({x},{z})")
    for index, lane in enumerate(lanes):
        if lane["id"] != index:
            problems.append(f"lane {index} id is {lane['id']}")
        for key in ("from_node", "to_node"):
            if not (0 <= lane[key] < len(nodes)):
                problems.append(f"lane {index} {key}={lane[key]} is out of range")
        if lane["from_node"] == lane["to_node"]:
            problems.append(f"lane {index} is a self loop")
        if not (0.5 <= lane["speed_limit_mps"] <= 70.0):
            problems.append(f"lane {index} speed {lane['speed_limit_mps']}")
        if lane["width_m"] <= 0.0:
            problems.append(f"lane {index} width")
        if len(lane["control_points"]) == 1:
            problems.append(f"lane {index} has a one-point centreline")
        for adjacent in (lane["left_adjacent_lane"], lane["right_adjacent_lane"]):
            if adjacent is not None:
                if not (0 <= adjacent < len(lanes)):
                    problems.append(f"lane {index} adjacent {adjacent} out of range")
                else:
                    other = lanes[adjacent]
                    if (other["from_node"], other["to_node"]) == (lane["from_node"], lane["to_node"]):
                        problems.append(f"lane {index} marks its parallel twin {adjacent} as adjacent")
    for intersection in document["intersections"]:
        for lane in intersection["incoming_lanes"] + intersection["outgoing_lanes"]:
            if not (0 <= lane < len(lanes)):
                problems.append(f"intersection {intersection['id']} references lane {lane}")
        if intersection["has_traffic_light"] and intersection["cycle_secs"] <= 0.0:
            problems.append(f"intersection {intersection['id']} has no cycle")
        if intersection["radius_m"] <= 0.0:
            problems.append(f"intersection {intersection['id']} has no radius")
    return problems


def census(document: dict) -> str:
    kinds: dict[str, int] = {}
    classes: dict[str, int] = {}
    districts: dict[str, int] = {}
    for lane in document["lanes"]:
        kinds[lane["lane_kind"]] = kinds.get(lane["lane_kind"], 0) + 1
        classes[lane["class"]] = classes.get(lane["class"], 0) + 1
        districts[lane["district"]] = districts.get(lane["district"], 0) + 1
    signalised = sum(1 for row in document["intersections"] if row["has_traffic_light"])
    return (
        f"chunks={len(document['chunks'])} nodes={len(document['nodes'])} lanes={len(document['lanes'])} "
        f"intersections={len(document['intersections'])} (signalised={signalised}) "
        f"parked={len(document['parked_vehicles'])}\n"
        f"  lane_kind={kinds}\n  class={classes}\n  district={districts}"
    )


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    city_pipeline.add_city_argument(parser, default=PROFILE.id)
    parser.add_argument("--check", action="store_true", help="validate the committed document instead of rebuilding")
    parser.add_argument("--allow-synthetic", action="store_true", help="build without the OSM cache")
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
    args = parser.parse_args(argv)

    if args.city != PROFILE.id:
        parser.error(
            f"{Path(__file__).name} owns the {PROFILE.id!r} profile; "
            f"run tools/build_city_plan.py --city {args.city} for another city"
        )

    overrides = args.overrides or hk_editor_overrides.DEFAULT_OVERRIDES

    if args.check:
        if not OUTPUT.exists():
            print(f"[city] {OUTPUT} is missing", file=sys.stderr)
            return 1
        document = json.loads(OUTPUT.read_text(encoding="utf-8"))
        problems = check(document)
        if problems:
            print(f"[city] {len(problems)} problem(s):", file=sys.stderr)
            for problem in problems:
                print("  - " + problem, file=sys.stderr)
            return 1
        print("[city] " + census(document))
        print("[city] OK")
        lots = json.loads(LOTS.read_text(encoding="utf-8")) if LOTS.exists() else None
        if not hk_editor_overrides.check_and_report(
            overrides, document, lots, explicit=args.overrides is not None
        ):
            return 1
        return 0

    document = build(args.allow_synthetic)
    # Workstream E: parked slots get a stable identity in the pristine build so
    # the editor can persist `car:<slot_id>` records across regenerations.
    hk_editor_overrides.assign_parked_slot_ids(document)
    problems = check(document)
    if problems:
        print(f"[city] {len(problems)} problem(s):", file=sys.stderr)
        for problem in problems[:40]:
            print("  - " + problem, file=sys.stderr)
        return 1

    # Workstream E: the patch was authored against the committed documents, so
    # validate it against those (never against the document we are about to
    # write) and then apply the absolute operations to the fresh build.
    if overrides.exists() or args.overrides is not None:
        current_metamap = (
            json.loads(OUTPUT.read_text(encoding="utf-8")) if OUTPUT.exists() else document
        )
        current_lots = json.loads(LOTS.read_text(encoding="utf-8")) if LOTS.exists() else None
        if not hk_editor_overrides.check_and_report(
            overrides,
            current_metamap,
            current_lots,
            explicit=args.overrides is not None,
        ):
            return 1
        if overrides.exists():
            patch = hk_editor_overrides.load_json(overrides)
            try:
                notes = hk_editor_overrides.apply_to_metamap(document, patch)
            except hk_editor_overrides.OverrideApplyError as exc:
                print(f"[editor] cannot apply overrides: {exc}", file=sys.stderr)
                return 1
            print(
                f"[editor] applied {len(patch['ops'])} op(s) to the metamap "
                f"({sum(1 for note in notes if 'editor-only' in note)} editor-only marker(s))"
            )

    problems = check(document)
    if problems:
        print(f"[city] {len(problems)} problem(s) after overrides:", file=sys.stderr)
        for problem in problems[:40]:
            print("  - " + problem, file=sys.stderr)
        return 1
    output = args.out or OUTPUT
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(document, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"[city] wrote {output} ({output.stat().st_size / 1024:.0f} KiB)")
    print("[city] " + census(document))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
