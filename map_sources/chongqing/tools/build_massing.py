#!/usr/bin/env python3
"""Extrude cached OSM footprints into engine-scale Chongqing CBD massing GLBs.

Input : `../data/chongqing_osm_raw.json`  (ODbL 1.0, (c) OpenStreetMap contributors)
Output: `../models/massing/<cx>_<cz>_massing.glb`    detailed facade massing
        `../models/massing/<cx>_<cz>_hlod.glb`       one box per building, HLOD
        `../models/massing/massing_chunks.json`      per-chunk census / transforms
        `../models/massing/massing_report.json`      height + typology + budget report
        `../models/massing/buildings.csv`            per-building audit table

Geometry follows the CS3 chunk contract (`CHUNK_SIZE_M = 128`): each chunk is a
self-contained 128 m tile whose origin is `(cx * 128, 0, cz * 128)`, so a chunk
GLB can be instanced at that origin without rescaling.

Textures are **not** embedded: walls carry UVs in metres divided by the family's
`metres_per_tile`, and every primitive names its runtime family in
`primitive.extras.material_family`, which is exactly what the runtime chunk
builder needs to bind `map_sources/chongqing/textures/<family>/`.

Height rule (documented as game composition, not OSM truth):
  1. `height` tag, 2. `building:levels` * 3.3 m, 3. typology default,
  4. deterministic +/-15% jitter for untagged buildings only.

Usage
-----
    python3 map_sources/chongqing/tools/build_massing.py
    python3 map_sources/chongqing/tools/build_massing.py --chunk-window 5
    python3 map_sources/chongqing/tools/build_massing.py --check
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import struct

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
CACHE = os.path.join(ROOT, "map_sources/chongqing/data/chongqing_osm_raw.json")
OUT_ROOT = os.path.join(ROOT, "map_sources/chongqing/models/massing")

CHUNK = 128.0
LAT_REF = 29.5570
LON_REF = 106.5783
M_PER_DEG_LAT = 111132.92 - 559.82 * math.cos(2 * math.radians(LAT_REF)) \
    + 1.175 * math.cos(4 * math.radians(LAT_REF))
M_PER_DEG_LON = 111412.84 * math.cos(math.radians(LAT_REF)) \
    - 93.5 * math.cos(3 * math.radians(LAT_REF))

#: family, metres per tile (must match textures_manifest.json)
TILE_METRES = {
    "cq_curtain_glass": 4.0,
    "cq_office_grid": 4.0,
    "cq_glass_warm_night": 4.0,
    "cq_old_tiles": 2.0,
    "cq_board_concrete": 3.0,
    "cq_stained_concrete": 2.5,
    "cq_shutter_steel": 1.5,
    "ph_rect_facade_tiles": 3.0,
    "ph_concrete_tile_facade": 3.0,
}

JSON_CHUNK = 0x4E4F534A
BIN_CHUNK = 0x004E4942


# ---------------------------------------------------------------------------
# Projection / helpers
# ---------------------------------------------------------------------------


def project(lat: float, lon: float) -> tuple[float, float]:
    """WGS84 -> local metres, +x east, +z south (matches the HK map's convention)."""
    x = (lon - LON_REF) * M_PER_DEG_LON
    z = (LAT_REF - lat) * M_PER_DEG_LAT
    return x, z


def osm_seed(element_id: int) -> int:
    h = hashlib.sha256(str(element_id).encode("ascii")).digest()
    return int.from_bytes(h[:4], "little")


def parse_metric(tags: dict, keys: tuple[str, ...]) -> float | None:
    for key in keys:
        raw = tags.get(key)
        if not raw:
            continue
        cleaned = "".join(ch if (ch.isdigit() or ch == ".") else " " for ch in raw)
        for token in cleaned.split():
            try:
                value = float(token)
            except ValueError:
                continue
            if 1.0 <= value <= 900.0:
                return value
    return None


TYPOLOGY_DEFAULT = {
    "office": 78.0,
    "commercial": 62.0,
    "hotel": 96.0,
    "retail": 18.0,
    "apartments": 54.0,
    "residential": 46.0,
    "dormitory": 40.0,
    "house": 10.0,
    "detached": 10.0,
    "terrace": 12.0,
    "temple": 14.0,
    "church": 18.0,
    "school": 20.0,
    "hospital": 44.0,
    "parking": 16.0,
    "garage": 12.0,
    "yes": 26.0,
}


def classify(tags: dict) -> str:
    kind = (tags.get("building") or "").lower()
    if kind in TYPOLOGY_DEFAULT and kind != "yes":
        return kind
    if tags.get("office") == "yes" or "office" in tags:
        return "office"
    if tags.get("shop") or tags.get("retail"):
        return "retail"
    if tags.get("tourism") == "hotel":
        return "hotel"
    return "yes"


def building_height(tags: dict, typology: str, seed: int) -> tuple[float, str]:
    explicit = parse_metric(tags, ("height", "building:height"))
    if explicit is not None:
        return max(6.0, min(explicit, 320.0)), "height_tag"
    levels = parse_metric(tags, ("building:levels", "building:levels:aboveground"))
    if levels is not None:
        return max(6.0, min(levels * 3.3 + 1.2, 320.0)), "levels_tag"
    base = TYPOLOGY_DEFAULT.get(typology, 26.0)
    jitter = 0.85 + 0.30 * ((seed >> 8) & 0xFFFF) / 65535.0
    return max(6.0, base * jitter), "typology_default"


def facade_family(typology: str, height: float, seed: int, podium: bool) -> str:
    if podium:
        if typology in ("retail", "commercial") or (seed & 3) == 0:
            return "cq_shutter_steel"
        return "cq_stained_concrete"
    if height >= 120.0:
        return "cq_curtain_glass"
    if height >= 80.0:
        return "cq_glass_warm_night" if (seed & 1) else "cq_office_grid"
    if height >= 45.0:
        return "ph_rect_facade_tiles" if (seed & 1) else "cq_old_tiles"
    return "ph_concrete_tile_facade" if (seed & 1) else "cq_board_concrete"


ROOF_FAMILY = "cq_stained_concrete"


# ---------------------------------------------------------------------------
# Geometry helpers
# ---------------------------------------------------------------------------


def signed_area(ring: list[tuple[float, float]]) -> float:
    total = 0.0
    for i, (x0, z0) in enumerate(ring):
        x1, z1 = ring[(i + 1) % len(ring)]
        total += x0 * z1 - x1 * z0
    return total * 0.5


def simplify_ring(ring: list[tuple[float, float]], min_edge: float = 0.35,
                  collinear: float = 0.08) -> list[tuple[float, float]]:
    if len(ring) < 3:
        return ring
    pts = list(ring)
    changed = True
    while changed and len(pts) > 3:
        changed = False
        for i in range(len(pts)):
            _ = i
            break
        keep: list[tuple[float, float]] = []
        for i, point in enumerate(pts):
            prev = pts[(i - 1) % len(pts)]
            nxt = pts[(i + 1) % len(pts)]
            if math.dist(point, prev) < min_edge:
                changed = True
                continue
            ax, az = point[0] - prev[0], point[1] - prev[1]
            bx, bz = nxt[0] - prev[0], nxt[1] - prev[1]
            cross = abs(ax * bz - az * bx)
            length = math.hypot(bx, bz) or 1.0
            if cross / length < collinear:
                changed = True
                continue
            keep.append(point)
        pts = keep
    return pts


def point_in_tri(p, a, b, c) -> bool:
    def side(p0, p1, p2):
        return (p1[0] - p0[0]) * (p2[1] - p0[1]) - (p1[1] - p0[1]) * (p2[0] - p0[0])
    d1 = side(a, b, p)
    d2 = side(b, c, p)
    d3 = side(c, a, p)
    has_neg = d1 < 0 or d2 < 0 or d3 < 0
    has_pos = d1 > 0 or d2 > 0 or d3 > 0
    return not (has_neg and has_pos)


def triangulate(ring: list[tuple[float, float]]) -> list[tuple[int, int, int]]:
    """Ear clipping for a CCW ring; fan fallback keeps a malformed footprint solid."""
    count = len(ring)
    if count < 3:
        return []
    if signed_area(ring) < 0:
        ring = list(reversed(ring))
    if count == 3:
        return [(0, 1, 2)]
    remaining = list(range(count))
    faces: list[tuple[int, int, int]] = []
    guard = 0
    while len(remaining) > 3 and guard < count * count:
        guard += 1
        ear = None
        for k in range(len(remaining)):
            i0 = remaining[k - 1]
            i1 = remaining[k]
            i2 = remaining[(k + 1) % len(remaining)]
            a, b, c = ring[i0], ring[i1], ring[i2]
            if (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]) <= 1e-9:
                continue
            if any(point_in_tri(ring[j], a, b, c) for j in remaining if j not in (i0, i1, i2)):
                continue
            ear = (k, (i0, i1, i2))
            break
        if ear is None:
            break
        k, tri = ear
        faces.append(tri)
        remaining.pop(k)
    if len(remaining) == 3:
        faces.append((remaining[0], remaining[1], remaining[2]))
    elif len(remaining) > 3:
        faces.extend((remaining[0], remaining[k], remaining[k + 1])
                     for k in range(1, len(remaining) - 1))
    return faces


class MeshBuilder:
    """Accumulates one primitive per material family."""

    def __init__(self) -> None:
        self.parts: dict[str, dict] = {}

    def part(self, family: str) -> dict:
        return self.parts.setdefault(family, {"positions": [], "normals": [],
                                             "uvs": [], "tangents": [], "indices": []})

    def quad(self, family: str, points: list[tuple], normals: list[tuple],
             uvs: list[tuple], tangents: list[tuple]) -> None:
        part = self.part(family)
        base = len(part["positions"])
        for i in range(4):
            part["positions"].append(points[i])
            part["normals"].append(normals[i])
            part["uvs"].append(uvs[i])
            part["tangents"].append(tangents[i])
        part["indices"].extend([base, base + 1, base + 2, base, base + 2, base + 3])

    def tri(self, family: str, points: list[tuple], normal: tuple,
            uvs: list[tuple]) -> None:
        # Ear clipping can emit a sliver on near-collinear footprints; a triangle
        # below ~1e-4 m² is invisible and would only confuse winding checks.
        ab = [points[1][i] - points[0][i] for i in range(3)]
        ac = [points[2][i] - points[0][i] for i in range(3)]
        cross = (ab[1] * ac[2] - ab[2] * ac[1],
                 ab[2] * ac[0] - ab[0] * ac[2],
                 ab[0] * ac[1] - ab[1] * ac[0])
        if sum(c * c for c in cross) < 1e-8:
            return
        part = self.part(family)
        base = len(part["positions"])
        tangent = (1.0, 0.0, 0.0, 1.0)
        for i in range(3):
            part["positions"].append(points[i])
            part["normals"].append(normal)
            part["uvs"].append(uvs[i])
            part["tangents"].append(tangent)
        part["indices"].extend([base, base + 1, base + 2])

    def triangle_count(self) -> int:
        return sum(len(part["indices"]) // 3 for part in self.parts.values())


def add_prism(builder: MeshBuilder, ring: list[tuple[float, float]], base_y: float,
              top_y: float, family: str, roof_family: str) -> None:
    tile = TILE_METRES[family]
    roof_tile = TILE_METRES[roof_family]
    run = 0.0
    for i, (x0, z0) in enumerate(ring):
        x1, z1 = ring[(i + 1) % len(ring)]
        dx, dz = x1 - x0, z1 - z0
        edge = math.hypot(dx, dz)
        if edge < 1e-4:
            continue
        nx, nz = dz / edge, -dx / edge  # outward for a CCW (x,z) ring
        u0, u1 = run / tile, (run + edge) / tile
        v0, v1 = base_y / tile, top_y / tile
        p0 = (x0, base_y, z0)
        p1 = (x1, base_y, z1)
        t0 = (x0, top_y, z0)
        t1 = (x1, top_y, z1)
        builder.quad(
            family,
            [p0, t0, t1, p1],
            [(nx, 0.0, nz)] * 4,
            [(u0, v0), (u0, v1), (u1, v1), (u1, v0)],
            [(dx / edge, 0.0, dz / edge, 1.0)] * 4,
        )
        run += edge

    # Roof cap. The renderer culls back faces, and a CCW ring in (x, z) needs the
    # reversed order so the cross product points at +Y.
    ring_ccw = ring if signed_area(ring) > 0 else list(reversed(ring))
    for i0, i1, i2 in triangulate(ring_ccw):
        a, b, c = ring_ccw[i0], ring_ccw[i1], ring_ccw[i2]
        # Ear clipping can emit an inverted sliver on near-collinear footprints;
        # a CCW ring only has positive-area ears.
        orient = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        if orient <= 1e-6:
            continue
        builder.tri(
            roof_family,
            [(a[0], top_y, a[1]), (c[0], top_y, c[1]), (b[0], top_y, b[1])],
            (0.0, 1.0, 0.0),
            [(a[0] / roof_tile, a[1] / roof_tile),
             (c[0] / roof_tile, c[1] / roof_tile),
             (b[0] / roof_tile, b[1] / roof_tile)],
        )


def inset_ring(ring: list[tuple[float, float]], factor: float) -> list[tuple[float, float]]:
    cx = sum(p[0] for p in ring) / len(ring)
    cz = sum(p[1] for p in ring) / len(ring)
    return [(cx + (x - cx) * factor, cz + (z - cz) * factor) for x, z in ring]


def ring_contains(ring: list[tuple[float, float]], point: tuple[float, float]) -> bool:
    """Ray-casting point-in-polygon; used to keep a scaled tower inside its podium."""
    x, z = point
    inside = False
    for i, (x0, z0) in enumerate(ring):
        x1, z1 = ring[(i + 1) % len(ring)]
        if (z0 > z) != (z1 > z):
            hit = x0 + (z - z0) * (x1 - x0) / ((z1 - z0) or 1e-12)
            if hit > x:
                inside = not inside
    return inside


# ---------------------------------------------------------------------------
# GLB writer
# ---------------------------------------------------------------------------


def write_glb(path: str, builder: MeshBuilder) -> int:
    binary = bytearray()
    views = []
    accessors = []
    meshes = []

    for family in sorted(builder.parts):
        part = builder.parts[family]
        if not part["indices"]:
            continue
        primitives = {}
        for name, data, kind, ctype, ncomp in (
            ("POSITION", part["positions"], "VEC3", 5126, 3),
            ("NORMAL", part["normals"], "VEC3", 5126, 3),
            ("TEXCOORD_0", part["uvs"], "VEC2", 5126, 2),
            ("TANGENT", part["tangents"], "VEC4", 5126, 4),
        ):
            while len(binary) % 4:
                binary.append(0)
            offset = len(binary)
            flat = [value for item in data for value in item]
            binary.extend(struct.pack("<" + "f" * len(flat), *flat))
            views.append({"buffer": 0, "byteOffset": offset, "byteLength": len(flat) * 4})
            accessor = {
                "bufferView": len(views) - 1,
                "componentType": ctype,
                "count": len(data),
                "type": kind,
            }
            if name == "POSITION":
                accessor["min"] = [min(item[axis] for item in data) for axis in range(3)]
                accessor["max"] = [max(item[axis] for item in data) for axis in range(3)]
            accessors.append(accessor)
            primitives[name] = len(accessors) - 1

        while len(binary) % 4:
            binary.append(0)
        offset = len(binary)
        binary.extend(struct.pack("<" + "I" * len(part["indices"]), *part["indices"]))
        views.append({"buffer": 0, "byteOffset": offset,
                      "byteLength": len(part["indices"]) * 4})
        accessors.append({
            "bufferView": len(views) - 1,
            "componentType": 5125,
            "count": len(part["indices"]),
            "type": "SCALAR",
        })
        meshes.append({
            "name": family,
            "primitives": [{
                "attributes": primitives,
                "indices": len(accessors) - 1,
                "mode": 4,
                "extras": {"material_family": family, "metres_per_tile": TILE_METRES[family]},
            }],
        })

    while len(binary) % 4:
        binary.append(0)

    doc = {
        "asset": {"version": "2.0", "generator": "GTCSA build_massing.py"},
        "scene": 0,
        "scenes": [{"nodes": list(range(len(meshes)))}],
        "nodes": [{"mesh": i, "name": meshes[i]["name"]} for i in range(len(meshes))],
        "meshes": meshes,
        "buffers": [{"byteLength": len(binary)}],
        "bufferViews": views,
        "accessors": accessors,
    }
    json_bytes = json.dumps(doc, separators=(",", ":")).encode("utf-8")
    while len(json_bytes) % 4:
        json_bytes += b" "
    total = 12 + 8 + len(json_bytes) + 8 + len(binary)
    with open(path, "wb") as handle:
        handle.write(struct.pack("<III", 0x46546C67, 2, total))
        handle.write(struct.pack("<II", len(json_bytes), JSON_CHUNK))
        handle.write(json_bytes)
        handle.write(struct.pack("<II", len(binary), BIN_CHUNK))
        handle.write(binary)
    return len(meshes)


# ---------------------------------------------------------------------------
# Build
# ---------------------------------------------------------------------------


def segments_cross(a, b, c, d) -> bool:
    def cross(o, p, q):
        return (p[0] - o[0]) * (q[1] - o[1]) - (p[1] - o[1]) * (q[0] - o[0])
    d1, d2 = cross(a, b, c), cross(a, b, d)
    d3, d4 = cross(c, d, a), cross(c, d, b)
    return ((d1 > 0) != (d2 > 0)) and ((d3 > 0) != (d4 > 0))


def is_simple_ring(ring: list[tuple[float, float]]) -> bool:
    count = len(ring)
    if count < 4:
        return True
    for i in range(count):
        for j in range(i + 2, count):
            if i == 0 and j == count - 1:
                continue
            if segments_cross(ring[i], ring[(i + 1) % count],
                              ring[j], ring[(j + 1) % count]):
                return False
    return True


def load_buildings() -> tuple[list[dict], list[int]]:
    if not os.path.isfile(CACHE):
        raise SystemExit(f"missing {CACHE}; run fetch_osm.py first")
    with open(CACHE, "r", encoding="utf-8") as handle:
        document = json.load(handle)
    buildings = []
    skipped_rings: list[int] = []
    for element in document["elements"]:
        tags = element.get("tags", {})
        if "building" not in tags:
            continue
        geometry = element.get("geometry") or []
        ring = []
        for point in geometry:
            if point is None:
                continue
            ring.append(project(point["lat"], point["lon"]))
        ring = simplify_ring(ring)
        if len(ring) < 3:
            continue
        area = abs(signed_area(ring))
        if area < 24.0:
            continue
        if not is_simple_ring(ring):
            skipped_rings.append(element["id"])
            continue
        typology = classify(tags)
        seed = osm_seed(element["id"])
        height, height_source = building_height(tags, typology, seed)
        cx_center = sum(p[0] for p in ring) / len(ring)
        cz_center = sum(p[1] for p in ring) / len(ring)
        buildings.append({
            "id": element["id"],
            "name": tags.get("name"),
            "tags": {k: v for k, v in tags.items()
                     if k in ("building", "height", "building:levels", "name", "shop",
                              "office", "tourism", "amenity")},
            "typology": typology,
            "height_m": round(height, 2),
            "height_source": height_source,
            "footprint_m2": round(area, 1),
            "ring": ring,
            "center": (cx_center, cz_center),
            "seed": seed,
        })
    return buildings, skipped_rings


def pick_window(buildings: list[dict], window: int) -> tuple[int, int, int]:
    tallest = max(buildings, key=lambda b: b["height_m"])
    cx = math.floor(tallest["center"][0] / CHUNK)
    cz = math.floor(tallest["center"][1] / CHUNK)
    return cx, cz, window


def build_chunk(buildings: list[dict], cx: int, cz: int) -> dict:
    origin_x, origin_z = cx * CHUNK, cz * CHUNK
    mesh = MeshBuilder()
    hlod = MeshBuilder()
    material_mix: dict[str, int] = {}
    heights = []

    for building in buildings:
        ring = [(x - origin_x, z - origin_z) for x, z in building["ring"]]
        height = building["height_m"]
        typology = building["typology"]
        seed = building["seed"]
        heights.append(height)

        podium = building["footprint_m2"] > 2500.0 and height >= 50.0
        podium_height = min(18.0, height * 0.32) if podium else 0.0
        tower_family = facade_family(typology, height, seed, podium=False)

        if podium:
            add_prism(mesh, ring, 0.0, podium_height, "cq_shutter_steel", ROOF_FAMILY)
            material_mix["cq_shutter_steel"] = material_mix.get("cq_shutter_steel", 0) + 1
            tower_ring = inset_ring(ring, 0.70)
            # A centroid scale is only a true setback on a roughly convex ring;
            # on a concave footprint it can push the tower outside the podium, so
            # fall back to the full ring.
            if abs(signed_area(tower_ring)) < 40.0 or not all(
                    ring_contains(ring, point) for point in tower_ring):
                tower_ring = ring
            add_prism(mesh, tower_ring, podium_height, height, tower_family, ROOF_FAMILY)
        else:
            add_prism(mesh, ring, 0.0, height, tower_family, ROOF_FAMILY)
        material_mix[tower_family] = material_mix.get(tower_family, 0) + 1
        material_mix[ROOF_FAMILY] = material_mix.get(ROOF_FAMILY, 0) + 1

        # HLOD: one box per building, axis-aligned in chunk space.
        xs = [p[0] for p in ring]
        zs = [p[1] for p in ring]
        x0, x1, z0, z1 = min(xs), max(xs), min(zs), max(zs)
        box = [(x0, z0), (x1, z0), (x1, z1), (x0, z1)]
        add_prism(hlod, box, 0.0, height, facade_family(typology, height, seed, True),
                  ROOF_FAMILY)

    return {
        "cx": cx,
        "cz": cz,
        "origin": [origin_x, 0.0, origin_z],
        "buildings": len(heights),
        "triangles": mesh.triangle_count(),
        "hlod_triangles": hlod.triangle_count(),
        "height_max": round(max(heights), 1) if heights else 0.0,
        "height_mean": round(sum(heights) / len(heights), 1) if heights else 0.0,
        "materials": material_mix,
        "mesh": mesh,
        "hlod": hlod,
    }


def write_preview(buildings: list[dict], cx0: int, cz0: int, window: int,
                  origin_x: float, origin_z: float) -> str:
    """Top-down massing preview: footprints coloured by height band, 2 px/m."""
    from PIL import Image, ImageDraw

    span = window * CHUNK
    ppm = 2.0
    size = int(span * ppm)
    image = Image.new("RGB", (size, size), (16, 18, 22))
    draw = ImageDraw.Draw(image)
    bands = [
        (0.0, (74, 80, 86)),
        (20.0, (94, 104, 110)),
        (45.0, (120, 132, 138)),
        (80.0, (150, 164, 168)),
        (120.0, (196, 210, 210)),
    ]

    def to_px(x: float, z: float) -> tuple[float, float]:
        return ((x - origin_x) * ppm, (z - origin_z) * ppm)

    for chunk_cx in range(cx0 - window // 2, cx0 - window // 2 + window + 1):
        gx = to_px(chunk_cx * CHUNK, 0)[0]
        draw.line([(gx, 0), (gx, size)], fill=(34, 40, 46), width=1)
    for chunk_cz in range(cz0 - window // 2, cz0 - window // 2 + window + 1):
        gz = to_px(0, chunk_cz * CHUNK)[1]
        draw.line([(0, gz), (size, gz)], fill=(34, 40, 46), width=1)

    for building in buildings:
        colour = bands[0][1]
        for threshold, band_colour in bands:
            if building["height_m"] >= threshold:
                colour = band_colour
        draw.polygon([to_px(x, z) for x, z in building["ring"]], fill=colour,
                     outline=(20, 20, 22))

    path = os.path.join(OUT_ROOT, "massing_preview.png")
    image.save(path, optimize=True)
    return path


def build(window: int) -> int:
    buildings, skipped_rings = load_buildings()
    cx0, cz0, _ = pick_window(buildings, window)
    half = window // 2
    chunks = []
    for cx in range(cx0 - half, cx0 - half + window):
        for cz in range(cz0 - half, cz0 - half + window):
            selected = [
                b for b in buildings
                if math.floor(b["center"][0] / CHUNK) == cx
                and math.floor(b["center"][1] / CHUNK) == cz
            ]
            if not selected:
                continue
            chunks.append(build_chunk(selected, cx, cz))

    os.makedirs(OUT_ROOT, exist_ok=True)
    census = []
    for chunk in chunks:
        stem = f"{chunk['cx']}_{chunk['cz']}"
        massing_path = os.path.join(OUT_ROOT, f"{stem}_massing.glb")
        hlod_path = os.path.join(OUT_ROOT, f"{stem}_hlod.glb")
        prims = write_glb(massing_path, chunk["mesh"])
        write_glb(hlod_path, chunk["hlod"])
        census.append({
            "chunk": stem,
            "cx": chunk["cx"],
            "cz": chunk["cz"],
            "origin": chunk["origin"],
            "buildings": chunk["buildings"],
            "materials": chunk["materials"],
            "primitives": prims,
            "triangles": chunk["triangles"],
            "hlod_triangles": chunk["hlod_triangles"],
            "height_max_m": chunk["height_max"],
            "height_mean_m": chunk["height_mean"],
            "massing_glb": f"map_sources/chongqing/models/massing/{stem}_massing.glb",
            "hlod_glb": f"map_sources/chongqing/models/massing/{stem}_hlod.glb",
            "massing_sha256": hashlib.sha256(open(massing_path, "rb").read()).hexdigest(),
            "hlod_sha256": hashlib.sha256(open(hlod_path, "rb").read()).hexdigest(),
        })
        print(f"  chunk {stem}: {chunk['buildings']} buildings, "
              f"{chunk['triangles']} tris, {prims} primitives")

    with open(os.path.join(OUT_ROOT, "massing_chunks.json"), "w", encoding="utf-8") as handle:
        json.dump({
            "schema_version": 1,
            "generated_by": "map_sources/chongqing/tools/build_massing.py",
            "chunk_size_m": CHUNK,
            "origin_convention": "world = chunk.origin + glb_vertex",
            "licence": "ODbL-1.0 (derived from OpenStreetMap footprints)",
            "attribution": "(c) OpenStreetMap contributors",
            "chunks": census,
        }, handle, indent=2)

    with open(os.path.join(OUT_ROOT, "buildings.csv"), "w", encoding="utf-8") as handle:
        handle.write("osm_id,name,typology,height_m,height_source,footprint_m2,tags\n")
        for building in buildings:
            name = (building["name"] or "").replace(",", " ")
            tag_text = " ".join(f"{k}={v}" for k, v in sorted(building["tags"].items()))
            handle.write(
                f"{building['id']},{name},{building['typology']},{building['height_m']},"
                f"{building['height_source']},{building['footprint_m2']},\"{tag_text}\"\n"
            )

    total_tris = sum(c["triangles"] for c in census)
    total_hlod = sum(c["hlod_triangles"] for c in census)
    total_buildings = sum(c["buildings"] for c in census)
    histogram: dict[str, int] = {}
    sources: dict[str, int] = {}
    typologies: dict[str, int] = {}
    for building in buildings:
        height = building["height_m"]
        band = ("<20" if height < 20 else "20-45" if height < 45 else
                "45-80" if height < 80 else "80-120" if height < 120 else ">=120")
        histogram[band] = histogram.get(band, 0) + 1
        sources[building["height_source"]] = sources.get(building["height_source"], 0) + 1
        typologies[building["typology"]] = typologies.get(building["typology"], 0) + 1

    report = {
        "schema_version": 1,
        "generated_by": "map_sources/chongqing/tools/build_massing.py",
        "source_cache": "map_sources/chongqing/data/chongqing_osm_raw.json",
        "licence": "ODbL-1.0",
        "attribution": "(c) OpenStreetMap contributors",
        "window_chunks": window,
        "chunks_built": len(census),
        "buildings_all": len(buildings),
        "buildings_in_window": total_buildings,
        "triangles_in_window": total_tris,
        "hlod_triangles_in_window": total_hlod,
        "triangles_per_chunk_mean": round(total_tris / max(1, len(census)), 1),
        "draw_calls_per_chunk_mean": round(
            sum(c["primitives"] for c in census) / max(1, len(census)), 1),
        "height_histogram_all": histogram,
        "height_source_census": sources,
        "typology_census": typologies,
        "chunk_size_m": CHUNK,
        "skipped_self_intersecting_rings": len(skipped_rings),
        "skipped_ring_osm_ids": skipped_rings,
        "notes": [
            "Heights use OSM height/levels where tagged; untagged buildings use the "
            "typology default with deterministic jitter (game composition).",
            "Only outer way rings are extruded; multipolygon relations and courtyards "
            "are not yet handled.",
            "Materials are named per primitive; textures stay external in "
            "map_sources/chongqing/textures/.",
        ],
    }
    preview_buildings = [
        b for b in buildings
        if (cx0 - half) * CHUNK <= b["center"][0] < (cx0 - half + window) * CHUNK
        and (cz0 - half) * CHUNK <= b["center"][1] < (cz0 - half + window) * CHUNK
    ]
    preview_path = write_preview(preview_buildings, cx0, cz0, window,
                                 (cx0 - half) * CHUNK, (cz0 - half) * CHUNK)
    report["preview_png"] = os.path.relpath(preview_path, ROOT)
    report["preview_note"] = (
        "Top-down footprints coloured by height band (<20, 20-45, 45-80, 80-120, "
        ">=120 m), 2 px/m, 128 m chunk grid."
    )
    with open(os.path.join(OUT_ROOT, "massing_report.json"), "w", encoding="utf-8") as handle:
        json.dump(report, handle, indent=2)
    print(f"built {len(census)} chunks, {total_buildings} buildings, {total_tris} tris")
    print(f"mean {report['triangles_per_chunk_mean']} tris/chunk, "
          f"{report['draw_calls_per_chunk_mean']} draws/chunk")
    return 0


def check() -> int:
    manifest_path = os.path.join(OUT_ROOT, "massing_chunks.json")
    if not os.path.isfile(manifest_path):
        print("no massing_chunks.json; run the builder first")
        return 1
    with open(manifest_path, "r", encoding="utf-8") as handle:
        manifest = json.load(handle)
    problems = 0
    for chunk in manifest["chunks"]:
        for key in ("massing_glb", "hlod_glb"):
            path = os.path.join(ROOT, chunk[key])
            if not os.path.isfile(path):
                print(f"MISSING {path}")
                problems += 1
                continue
            digest = hashlib.sha256(open(path, "rb").read()).hexdigest()
            if digest != chunk[key.replace("_glb", "_sha256")]:
                print(f"HASH MISMATCH {path}")
                problems += 1
    print(f"checked {len(manifest['chunks'])} chunks, {problems} problems")
    return 1 if problems else 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--chunk-window", type=int, default=3,
                        help="N x N chunk window around the tallest OSM building (default 3)")
    parser.add_argument("--check", action="store_true", help="verify generated GLB hashes")
    args = parser.parse_args()
    if args.check:
        return check()
    return build(max(1, args.chunk_window))


if __name__ == "__main__":
    raise SystemExit(main())
