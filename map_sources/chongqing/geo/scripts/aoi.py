#!/usr/bin/env python3
"""Area of interest, projection and taxonomy tables for the Chongqing CBD map.

This module is the single source of truth shared by the three pipeline steps
(``extract_aoi.py`` -> ``build_dem_grid.py`` -> ``normalize_chongqing.py``).
Nothing here reads the network or the game assets; every constant is authored
and versioned in this file so a rebuild is byte-reproducible.

Coordinate frame
----------------
The repo's HK city document uses a local metre frame:

    x_m = (lon - lon0) * metres_per_degree_lon     (east positive)
    z_m = (lat0 - lat) * metres_per_degree_lat     (south positive)

Chongqing keeps that convention, with ``lon0/lat0`` at the centre of the AOI
(the Jiefangbei axis, on the Yuzhong peninsula).  ``z`` therefore grows south,
``-z`` is north across the Jialing to Jiangbeizui, ``+x`` is east across the
Yangtze to Danzishi.  Chunk addressing is the repo's floor-based 128 m grid:

    cx = floor(x_m / 128), cz = floor(z_m / 128)

District slots
--------------
``metamap.json``'s ``district`` field is a five-value enum
(``sheung_wan``/``central``/``admiralty``/``wan_chai``/``mid_levels``).  The
Chongqing document keeps that enum so the document stays loadable by the
existing ``CityMetaMap`` deserialiser, and publishes the real administrative
name in ``district_name``.  ``DISTRICTS`` is the authoritative mapping table.
"""

from __future__ import annotations

import math
from dataclasses import dataclass

# ---------------------------------------------------------------------------
# Contract constants (mirror crates/GTCSA/src/metamap/schema.rs)
# ---------------------------------------------------------------------------

SCHEMA_VERSION = 3
CHUNK_SIZE_M = 128.0
#: Vertical headroom of the city bounding box (matches the HK document).
CITY_BOUNDS_MIN_Y = -8.0
CITY_BOUNDS_MAX_Y = 320.0

# ---------------------------------------------------------------------------
# Area of interest: four sub-areas of the central Chongqing CBD
# ---------------------------------------------------------------------------

#: ``(south, west, north, east)`` WGS84 boxes.  They are unioned, not summed:
#: the peninsula/Jiangbeizui/Danzishi boxes deliberately overlap at the river
#: confluences so the AOI has no slivers.
AOI_SUBAREAS = (
    {
        "key": "yuzhong_core",
        "label": "Yuzhong core — Jiefangbei, Hongyadong, Chaotianmen, Xiaoshizi",
        "bbox": (29.5520, 106.5650, 29.5700, 106.5910),
    },
    {
        "key": "yuzhong_west",
        "label": "Yuzhong west — Liziba, Eling, Caiyuanba (monorail line 2 corridor)",
        "bbox": (29.5480, 106.5380, 29.5720, 106.5700),
    },
    {
        "key": "jiangbeizui",
        "label": "Jiangbeizui — Jiangbei mouth, Grand Theatre, Beibin",
        "bbox": (29.5680, 106.5600, 29.5940, 106.5920),
    },
    {
        "key": "danzishi",
        "label": "Danzishi — Nan'an east bank, Longmenhao, Nanbin",
        "bbox": (29.5550, 106.5820, 29.5800, 106.6120),
    },
)

#: Union bounding box of :data:`AOI_SUBAREAS` (south, west, north, east).
AOI_BBOX = (
    min(box["bbox"][0] for box in AOI_SUBAREAS),
    min(box["bbox"][1] for box in AOI_SUBAREAS),
    max(box["bbox"][2] for box in AOI_SUBAREAS),
    max(box["bbox"][3] for box in AOI_SUBAREAS),
)

#: Projection origin: centre of the AOI bbox, on the Jiefangbei axis.
PROJECT_LON_0 = round((AOI_BBOX[1] + AOI_BBOX[3]) * 0.5, 4)   # 106.5785
PROJECT_LAT_0 = round((AOI_BBOX[0] + AOI_BBOX[2]) * 0.5, 4)   # 29.5710

# WGS84 ellipsoid radii of curvature at the projection origin.
_WGS84_A = 6378137.0
_WGS84_E2 = 0.00669437999014


def _metres_per_degree(lat_deg: float) -> tuple[float, float]:
    """``(m per degree latitude, m per degree longitude)`` on the WGS84 ellipsoid."""
    lat = math.radians(lat_deg)
    sin_lat = math.sin(lat)
    denom = math.sqrt(1.0 - _WGS84_E2 * sin_lat * sin_lat)
    meridional = _WGS84_A * (1.0 - _WGS84_E2) / denom**3
    prime_vertical = _WGS84_A / denom
    return meridional * math.pi / 180.0, prime_vertical * math.cos(lat) * math.pi / 180.0


M_PER_DEG_LAT, M_PER_DEG_LON = _metres_per_degree(PROJECT_LAT_0)


def to_world(lon: float, lat: float) -> tuple[float, float]:
    """WGS84 -> world metres ``(x east, z south)``."""
    return (
        (lon - PROJECT_LON_0) * M_PER_DEG_LON,
        (PROJECT_LAT_0 - lat) * M_PER_DEG_LAT,
    )


def chunk_of(x: float, z: float) -> tuple[int, int]:
    """Floor-based 128 m chunk address (identical to ``ChunkCoord::from_position``)."""
    return (math.floor(x / CHUNK_SIZE_M), math.floor(z / CHUNK_SIZE_M))


# ---------------------------------------------------------------------------
# District slots (contract enum <- real Chongqing sub-area)
# ---------------------------------------------------------------------------

@dataclass(frozen=True)
class District:
    slot: str          #: value written to metamap.json's `district` field
    name: str          #: real name, written to `district_name`
    label: str
    bbox: tuple[float, float, float, float]  #: south, west, north, east


#: Ordered by priority: the first district whose box contains a point wins, so
#: the peninsula core keeps Jiefangbei/Hongyadong even though the neighbouring
#: boxes overlap it.
DISTRICTS = (
    District("central", "jiefangbei", "Jiefangbei / Hongyadong / Chaotianmen",
             (29.5520, 106.5650, 29.5700, 106.5910)),
    District("sheung_wan", "yuzhong_west", "Yuzhong west / Liziba / Eling",
             (29.5480, 106.5380, 29.5720, 106.5700)),
    District("admiralty", "jiangbeizui", "Jiangbeizui / Jiangbei mouth",
             (29.5680, 106.5600, 29.5940, 106.5920)),
    District("wan_chai", "danzishi", "Danzishi / Nan'an east bank",
             (29.5550, 106.5820, 29.5800, 106.6120)),
    District("mid_levels", "south_bank", "South bank / Lianglukou terraces",
             (29.5480, 106.5380, 29.5940, 106.6120)),  # catch-all, lowest priority
)


def district_for(lon: float, lat: float) -> District:
    for district in DISTRICTS:
        south, west, north, east = district.bbox
        if south <= lat <= north and west <= lon <= east:
            return district
    return DISTRICTS[-1]


# ---------------------------------------------------------------------------
# Road taxonomy (OSM highway -> contract RoadClass)
# ---------------------------------------------------------------------------

#: contract class -> (posted limit m/s, carriageway width m).  The speed values
#: are the authored defaults from schema.rs; Chongqing's urban motorways are
#: slower than a coastal expressway, so the motorway mapping is documented here
#: and not silently inherited.
ROAD_CLASS_SPEED = {
    "waterfront_highway": 19.4,
    "tram_arterial": 13.9,
    "urban_main": 12.5,
    "side_street": 9.7,
    "steep_alley": 4.2,
    "elevated_flyover": 16.7,
}

#: OSM ``highway=*`` -> contract class.  ``*_link`` ramps join their parent.
OSM_HIGHWAY_TO_CLASS = {
    "motorway": "waterfront_highway",
    "motorway_link": "waterfront_highway",
    "trunk": "waterfront_highway",
    "trunk_link": "waterfront_highway",
    "primary": "urban_main",
    "primary_link": "urban_main",
    "secondary": "urban_main",
    "secondary_link": "urban_main",
    "tertiary": "side_street",
    "tertiary_link": "side_street",
    "unclassified": "side_street",
    "residential": "side_street",
    "living_street": "side_street",
    "service": "side_street",
    "pedestrian": "steep_alley",
    "footway": "steep_alley",
    "steps": "steep_alley",
    "path": "steep_alley",
    "cycleway": "steep_alley",
}

#: Drivable classes (the lane graph only gets these); foot/step ways are
#: published as walk-only lanes with ``lane_kind = "service"``.
WALK_ONLY_HIGHWAYS = {"pedestrian", "footway", "steps", "path", "cycleway"}

#: Default painted-lane width used when OSM has no ``width``/``lanes``.
LANE_WIDTH_M = 3.25
#: Carriageway width when OSM gives neither ``width`` nor ``lanes``.
DEFAULT_CARRIAGEWAY_M = {
    "waterfront_highway": 22.0,
    "tram_arterial": 14.0,
    "urban_main": 14.0,
    "side_street": 7.0,
    "steep_alley": 3.0,
    "elevated_flyover": 12.0,
}
#: Default lane count per direction when OSM gives no ``lanes`` tag.
DEFAULT_LANES_PER_DIRECTION = {
    "waterfront_highway": 3,
    "tram_arterial": 2,
    "urban_main": 2,
    "side_street": 1,
    "steep_alley": 1,
    "elevated_flyover": 2,
}

#: A bridge/tunnel longer than this is promoted to ``elevated_flyover`` (the
#: contract's only grade-separated class).  Shorter structures keep their
#: traffic class and carry ``bridge``/``tunnel`` extension flags instead.
GRADE_SEPARATION_MIN_M = 120.0

# ---------------------------------------------------------------------------
# Building taxonomy (OSM building -> contract archetype)
# ---------------------------------------------------------------------------

#: OSM ``building=*`` -> archetype id from ``tools/build_hk_chunks.py``.
OSM_BUILDING_TO_ARCHETYPE = {
    "office": "glass_curtain_wall_tower",
    "commercial": "neon_cyber_arcade",
    "retail": "neon_cyber_arcade",
    "supermarket": "neon_cyber_arcade",
    "hotel": "glass_curtain_wall_tower",
    "apartments": "mid_rise_residential",
    "residential": "mid_rise_residential",
    "dormitory": "mid_rise_residential",
    "house": "tong_lau_shophouse",
    "terrace": "tong_lau_shophouse",
    "yes": "mid_rise_residential",
    "school": "colonial_bank_colonnade",
    "university": "colonial_bank_colonnade",
    "hospital": "colonial_bank_colonnade",
    "civic": "colonial_bank_colonnade",
    "public": "colonial_bank_colonnade",
    "government": "colonial_bank_colonnade",
    "industrial": "waterfront_warehouse",
    "warehouse": "waterfront_warehouse",
    "garage": "waterfront_warehouse",
    "garages": "waterfront_warehouse",
    "construction": "elevated_flyover_pylon",
    "roof": "elevated_flyover_pylon",
    "transportation": "steel_glass_footbridge",
    "train_station": "steel_glass_footbridge",
    "temple": "colonial_bank_colonnade",
    "religious": "colonial_bank_colonnade",
    "church": "colonial_bank_colonnade",
    "mosque": "colonial_bank_colonnade",
}
DEFAULT_ARCHETYPE = "mid_rise_residential"

#: Storey height used to turn ``building:levels`` into metres when ``height``
#: is absent.  Chongqing residential towers are ~3.0 m per level; the HK
#: generator uses 3.0-3.6 m, so this stays inside its band.
STOREY_HEIGHT_M = 3.2

# ---------------------------------------------------------------------------
# Geometry helpers (pure python; shapely is only needed for AOI union work)
# ---------------------------------------------------------------------------


def ring_area(points: list[tuple[float, float]]) -> float:
    """Unsigned shoelace area of a closed ring, in m^2."""
    total = 0.0
    for index in range(len(points) - 1):
        x0, z0 = points[index]
        x1, z1 = points[index + 1]
        total += x0 * z1 - x1 * z0
    return abs(total) * 0.5


def simplify_ring(points: list[tuple[float, float]], tolerance: float) -> list[tuple[float, float]]:
    """Douglas-Peucker on a closed ring, keeping the ring closed.

    Footprints from OSM carry vertex noise at building corners; a 0.25 m
    tolerance removes digitising jitter without moving a wall.
    """
    if len(points) <= 4 or tolerance <= 0.0:
        return points
    ring = points[:-1] if points[0] == points[-1] else points[:]
    if len(ring) <= 3:
        return points

    def dp(seq: list[tuple[float, float]]) -> list[tuple[float, float]]:
        if len(seq) < 3:
            return seq
        (x0, z0), (x1, z1) = seq[0], seq[-1]
        dx, dz = x1 - x0, z1 - z0
        length = math.hypot(dx, dz)
        best_index, best_dist = 1, -1.0
        for index in range(1, len(seq) - 1):
            px, pz = seq[index]
            if length < 1e-9:
                dist = math.hypot(px - x0, pz - z0)
            else:
                dist = abs(dz * px - dx * pz + x1 * z0 - z1 * x0) / length
            if dist > best_dist:
                best_index, best_dist = index, dist
        if best_dist <= tolerance:
            return [seq[0], seq[-1]]
        left = dp(seq[: best_index + 1])
        right = dp(seq[best_index:])
        return left[:-1] + right

    # Split the ring at the vertex farthest from the first one so both halves
    # are real polylines, otherwise a closed ring degenerates to two points.
    anchor = max(range(len(ring)), key=lambda i: math.hypot(ring[i][0] - ring[0][0], ring[i][1] - ring[0][1]))
    part_a = dp(ring[: anchor + 1])
    part_b = dp(ring[anchor:] + [ring[0]])
    merged = part_a[:-1] + part_b
    if len(merged) < 4:
        return points
    if merged[0] != merged[-1]:
        merged.append(merged[0])
    return merged


def simplify_polyline(points: list[tuple[float, float]], tolerance: float) -> list[int]:
    """Douglas-Peucker on an open polyline; returns the kept indices."""
    if len(points) <= 2 or tolerance <= 0.0:
        return list(range(len(points)))
    keep = {0, len(points) - 1}
    stack = [(0, len(points) - 1)]
    while stack:
        first, last = stack.pop()
        if last <= first + 1:
            continue
        x0, z0 = points[first]
        x1, z1 = points[last]
        dx, dz = x1 - x0, z1 - z0
        length = math.hypot(dx, dz)
        best_index, best_dist = -1, tolerance
        for index in range(first + 1, last):
            px, pz = points[index]
            if length < 1e-9:
                dist = math.hypot(px - x0, pz - z0)
            else:
                dist = abs(dz * px - dx * pz + x1 * z0 - z1 * x0) / length
            if dist > best_dist:
                best_index, best_dist = index, dist
        if best_index >= 0:
            keep.add(best_index)
            stack.append((first, best_index))
            stack.append((best_index, last))
    return sorted(keep)


def point_in_ring(x: float, z: float, ring: list[tuple[float, float]]) -> bool:
    """Even-odd ray cast; used for water/land-use point tests."""
    inside = False
    count = len(ring)
    for index in range(count - 1):
        x0, z0 = ring[index]
        x1, z1 = ring[index + 1]
        if (z0 > z) != (z1 > z):
            t = (z - z0) / (z1 - z0)
            if x < x0 + t * (x1 - x0):
                inside = not inside
    return inside


def slug(text: str) -> str:
    return "".join(ch.lower() if ch.isalnum() else "_" for ch in text).strip("_") or "unnamed"


def clean_name(raw: str) -> str:
    """Prefer the latin half of ``'洪崖洞 Hongyadong'``, falling back to the CJK name."""
    if not raw:
        return ""
    ascii_index = next((i for i, ch in enumerate(raw) if ord(ch) < 128 and ch.isalpha()), None)
    if ascii_index is None:
        return raw.strip()
    latin = raw[ascii_index:].strip(" ()（）：:·-—")
    return latin or raw.strip()
