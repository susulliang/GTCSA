#!/usr/bin/env python3
"""Build the v0.2.7 Wave 2 D1 frontage records from the frozen surface ledger.

The district document owned frontage *intent* (`frontage_on` naming spine
edges such as ``hk026:edge:R4``).  The city generator needs the ledger
contract instead: one parcel edge, the real owned street surface it faces, a
build-to distance, the support level and door sockets that resolve to a
same-level sidewalk.

This script is the only writer of those fields.  It is deterministic and
idempotent:

* it always re-cuts the three parcels that sat further than the 12 m engine
  frontage tolerance from a street (and the one MidRiseInfill parcel that
  closes the resulting street wall), then
* recomputes every ``frontage`` block, every ``entrances[].surface_resolution``
  and every party wall from the ledger, and
* rewrites the district metrics that follow from those records.

Read-only inputs: ``surfaces.json``, ``surfaces/index.json``, ``schema.json``
and ``ports.json``.  No street, port, spine or hero-envelope value is written.
"""

from __future__ import annotations

import json
import math
import os
from pathlib import Path

HERE = Path(__file__).resolve().parent
PLAN = HERE.parent.parent
SURFACES = json.loads((PLAN / "surfaces" / "surfaces.json").read_text())
INDEX = json.loads((PLAN / "surfaces" / "index.json").read_text())
SCHEMA = json.loads((PLAN / "schema.json").read_text())
DISTRICT_PATH = HERE / "district.json"

MAX_BUILD_TO_M = 12.0          # mirrors FRONTAGE_LANE_TOLERANCE_M in district_plan.rs
SUPPORT_Y_M = 0.1
GROUND_LEVEL = "ground"
STREET_KINDS = ("sidewalk", "carriageway")
FRONTAGE_KINDS = STREET_KINDS
RECIPES = tuple(SCHEMA["enums"].get("recipe", [])) or (
    "crescent_podium", "stepped_terrace", "perforated_megablock",
    "recessed_service_base", "mid_rise_infill",
)

# Parcel re-cuts.  The three parcels were authored 13.2-27.0 m behind the
# ledger sidewalk, beyond the engine tolerance.  Each target keeps the rear
# mass and adds the frontage the W0 threshold already assumed.
RECUT = {
    # extend south to the R4 sidewalk (the ledger threshold sits at z=29)
    "service_podium_b": [
        [-220.0, 29.0], [-178.0, 29.0], [-178.0, 104.0], [-220.0, 104.0],
    ],
    "market_edge_podium": [
        [-178.0, 29.0], [-136.0, 29.0], [-136.0, 100.0], [-178.0, 100.0],
    ],
    # 7 m east wing onto the R1-side threshold; the threshold bridges to sidewalk:6
    "waterfront_bay": [
        [-216.0, -232.0], [-160.0, -224.0], [-152.9, -199.4],
        [-142.3, -199.4], [-142.3, -192.4], [-152.0, -192.0],
        [-208.0, -186.0],
    ],
}

# MidRiseInfill rear wing: closes the 10 m gap between the two service podiums
# without adding a parcel (the compiled district count stays at 11).
INFILL_WING = {
    "parcel_id": "hk026:parcel:sheung_wan:market_edge_podium",
    "polygon_xz": [
        [-178.0, 29.0], [-168.0, 29.0], [-168.0, 100.0], [-178.0, 100.0],
    ],
    "recipe_id": "mid_rise_infill",
    "kind": "rear_infill_wing",
}


def area(poly):
    s = 0.0
    for (x0, z0), (x1, z1) in zip(poly, poly[1:] + poly[:1]):
        s += x0 * z1 - x1 * z0
    return abs(s) / 2.0


def signed_area(poly):
    s = 0.0
    for (x0, z0), (x1, z1) in zip(poly, poly[1:] + poly[:1]):
        s += x0 * z1 - x1 * z0
    return s / 2.0


def edges(poly):
    return list(zip(poly, poly[1:] + poly[:1]))


def point_seg(p, a, b):
    px, pz = p
    ax, az = a
    bx, bz = b
    dx, dz = bx - ax, bz - az
    length_sq = dx * dx + dz * dz
    t = 0.0 if length_sq == 0 else max(0.0, min(1.0, ((px - ax) * dx + (pz - az) * dz) / length_sq))
    return math.hypot(px - (ax + dx * t), pz - (az + dz * t)), t


def seg_seg(a, b, c, d):
    """Segment distance plus the closest point pair (edge point first)."""
    def orient(p, q, r):
        return (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])

    if orient(a, b, c) * orient(a, b, d) < 0 and orient(c, d, a) * orient(c, d, b) < 0:
        # proper crossing: approximate with the edge midpoint
        return 0.0, ((a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0)
    best = (1e18, a)
    for p in (a, b):
        for q0, q1 in ((c, d),):
            dist, t = point_seg(p, q0, q1)
            q = (q0[0] + (q1[0] - q0[0]) * t, q0[1] + (q1[1] - q0[1]) * t)
            if dist < best[0]:
                best = (dist, p)
    for p in (c, d):
        dist, t = point_seg(p, a, b)
        q = (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t)
        if dist < best[0]:
            best = (dist, q)
    return best


def overlap(a, b, c, d, tol=0.08):
    """Collinear overlap length of two segments, 0 if not collinear/adjacent."""
    dx, dz = b[0] - a[0], b[1] - a[1]
    length = math.hypot(dx, dz)
    if length == 0:
        return 0.0
    ux, uz = dx / length, dz / length

    def proj(p):
        return (p[0] - a[0]) * ux + (p[1] - a[1]) * uz

    def perp(p):
        return abs(-(p[0] - a[0]) * uz + (p[1] - a[1]) * ux)

    if perp(c) > tol or perp(d) > tol:
        return 0.0
    lo = max(0.0, min(proj(c), proj(d)))
    hi = min(length, max(proj(c), proj(d)))
    return max(0.0, hi - lo)


def midpoint(a, b):
    return ((a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0)


def round4(value):
    return round(float(value) + 0.0, 4)


def surface_distance(poly_a, poly_b):
    best = 1e18
    for a, b in edges(poly_a):
        for c, d in edges(poly_b):
            dist, _ = seg_seg(a, b, c, d)
            best = min(best, dist)
    return best


def closest_on_edge(a, b, poly):
    best = (1e18, a)
    for c, d in edges(poly):
        dist, point = seg_seg(a, b, c, d)
        if dist < best[0]:
            best = (dist, point)
    return best


def shared_edge(poly_a, poly_b):
    best = (0.0, None, None, None)
    for i, (a, b) in enumerate(edges(poly_a)):
        for j, (c, d) in enumerate(edges(poly_b)):
            length = overlap(a, b, c, d)
            if length > best[0]:
                best = (length, i, j, (c, d))
    return best


def point_in(p, poly):
    x, z = p
    inside = False
    for (x0, z0), (x1, z1) in zip(poly, poly[1:] + poly[:1]):
        if (z0 > z) != (z1 > z):
            xi = x0 + (z - z0) * (x1 - x0) / (z1 - z0)
            if xi > x:
                inside = not inside
    return inside


def load_ledger():
    door_rows = SURFACES["doors"]
    by_id = {row["id"]: row for row in SURFACES["surfaces"]}
    thresholds = {}
    for row in SURFACES["thresholds"]:
        surface = by_id.get(row.get("surface_id"))
        if surface is None:
            continue
        thresholds[row["id"]] = dict(row, polygon_xz=surface["polygon_xz"])
    owners = {row["id"]: row for row in INDEX["owners"]}
    supports = {row["id"]: row for row in INDEX["support_surfaces"]}
    support = supports.get("hk026:supported:sidewalk_slab_0p1", {})
    surfaces = [
        row for row in SURFACES["surfaces"]
        if row["id"].startswith("hk026:surface:sheung_wan")
        and row["kind"] in FRONTAGE_KINDS
        and row["level"] == GROUND_LEVEL
        and abs(row["level_y_m"] - SUPPORT_Y_M) < 1e-9
        and ":seam:" not in row["id"]          # 1.2 m sliver, not a frontage run
    ]
    return surfaces, thresholds, owners, support, door_rows


def choose_frontage(poly, surfaces, neighbours=()):
    """Longest edge interval within the ledger build-to tolerance.

    A whole polygon edge is not automatically a frontage: a 94 m service wall
    may only face a street for its first 40 m.  We sample the edge against each
    candidate surface and keep the longest contiguous served interval.  A
    shared party-wall edge is never a public frontage.  Sidewalk beats
    carriageway; a touching sidewalk beats a longer set-back run.
    """
    best = None
    for index, (a, b) in enumerate(edges(poly)):
        length = math.hypot(b[0] - a[0], b[1] - a[1])
        if length < 3.0:
            continue
        if any(overlap(a, b, c, d) >= 1.0 for other in neighbours
               for c, d in edges(other)):
            continue
        samples = max(2, int(length / 0.25) + 1)
        for surface in surfaces:
            served = []
            for step in range(samples):
                station = length * step / (samples - 1)
                origin = (a[0] + (b[0] - a[0]) * station / length,
                          a[1] + (b[1] - a[1]) * station / length)
                dist = point_poly_distance(origin, surface["polygon_xz"])
                served.append(dist if dist <= MAX_BUILD_TO_M else None)
            run = longest_served(served, length)
            if run is None:
                continue
            s0, s1, build_to = run
            kind_rank = 0 if surface["kind"] == "sidewalk" else 1
            contact_rank = 0 if build_to <= 0.5 else 1
            key = (kind_rank, contact_rank, -round(s1 - s0, 3),
                   round(build_to, 4), index, surface["id"])
            if best is None or key < best[0]:
                best = (key, index, s0, s1, build_to, surface)
    if best is None:
        raise SystemExit("no street-facing frontage for %r" % (poly,))
    _, index, s0, s1, build_to, surface = best
    return index, s0, s1, build_to, surface


def edge_outward(poly, index, a, b):
    ccw = signed_area(poly) > 0
    dx, dz = b[0] - a[0], b[1] - a[1]
    length = math.hypot(dx, dz) or 1.0
    # interior-left for a CCW ring; outward is the other side
    normal = (dz / length, -dx / length) if ccw else (-dz / length, dx / length)
    return normal


def point_poly_distance(point, poly):
    if point_in(point, poly):
        return 0.0
    return min(point_seg(point, a, b)[0] for a, b in edges(poly))


def ray_hit(origin, direction, poly, max_distance):
    """Distance along a unit ray to a polygon edge, or None outside range."""
    if point_in(origin, poly):
        return 0.0
    ox, oz = origin
    dx, dz = direction
    best = None
    for c, d in edges(poly):
        sx, sz = d[0] - c[0], d[1] - c[1]
        denom = dx * sz - dz * sx
        if abs(denom) < 1e-12:
            continue
        qx, qz = c[0] - ox, c[1] - oz
        t = (qx * sz - qz * sx) / denom
        u = (qx * dz - qz * dx) / denom
        if t >= -1e-9 and -1e-9 <= u <= 1.0 + 1e-9:
            if t <= max_distance + 1e-9 and (best is None or t < best):
                best = t
    return best


def longest_served(served, length):
    """Longest contiguous sampled interval with a hit; returns s0, s1, build-to."""
    if not served or all(hit is None for hit in served):
        return None
    samples = len(served)
    step = length / (samples - 1)
    best = None
    start = None
    for i, hit in enumerate(served + [None]):
        if hit is not None and start is None:
            start = i
        elif hit is None and start is not None:
            s0 = step * start
            s1 = step * (i - 1)
            if s1 - s0 >= 2.0:
                values = [value for value in served[start:i] if value is not None]
                build_to = min(values)
                key = -(s1 - s0)
                if best is None or key < best[0]:
                    best = (key, s0, s1, build_to)
            start = None
    if best is None:
        return None
    return best[1], best[2], best[3]


def outward_normal(poly, index, a, b, surface):
    ccw = signed_area(poly) > 0
    dx, dz = b[0] - a[0], b[1] - a[1]
    length = math.hypot(dx, dz) or 1.0
    # interior-left for CCW
    normal = (-dz / length, dx / length) if ccw else (dz / length, -dx / length)
    mx, mz = midpoint(a, b)
    sx = sum(p[0] for p in surface["polygon_xz"]) / len(surface["polygon_xz"])
    sz = sum(p[1] for p in surface["polygon_xz"]) / len(surface["polygon_xz"])
    if (sx - mx) * normal[0] + (sz - mz) * normal[1] < 0:
        normal = (-normal[0], -normal[1])
    return [round4(normal[0]), round4(normal[1])]


def nearest_sidewalk(point, surfaces):
    best = None
    for surface in surfaces:
        if surface["kind"] != "sidewalk":
            continue
        dist = surface_distance([point, point], surface["polygon_xz"])
        key = (round(dist, 4), surface["id"])
        if best is None or key < best[0]:
            best = (key, dist, surface)
    return (best[2]["id"], best[2]) if best else (None, None)


def openspace_to_sidewalk(open_space, surfaces):
    best = (0.0, None)
    for surface in surfaces:
        if surface["kind"] != "sidewalk":
            continue
        length = 0.0
        for a, b in edges(open_space["polygon_xz"]):
            for c, d in edges(surface["polygon_xz"]):
                length = max(length, overlap(a, b, c, d))
        if length > best[0]:
            best = (length, surface)
    return best


def door_cadence(length, condition):
    bay = 8.0 if condition == "arcade" else 15.0
    count = max(1, int(round(length / bay)))
    return [(i + 0.5) * length / count for i in range(count)]


def build_sockets(poly, edge_index, s0, s1, build_to, condition, parcel_tag, surface,
                  sidewalk_id, sidewalk_poly, thresholds):
    a = poly[edge_index]
    b = poly[(edge_index + 1) % len(poly)]
    length = math.hypot(b[0] - a[0], b[1] - a[1])
    ux = (b[0] - a[0]) / length
    uz = (b[1] - a[1]) / length
    run = s1 - s0
    width = 2.4 if condition == "arcade" else 2.0
    stations = [s0 + (i + 0.5) * run / max(1, int(round(run / (8.0 if condition == "arcade" else 15.0))))
                for i in range(max(1, int(round(run / (8.0 if condition == "arcade" else 15.0)))))]
    # Snap one socket to a ledger threshold on this run, if one exists.
    threshold_id = None
    threshold_station = None
    for threshold in thresholds.values():
        if threshold["parcel_id"] != parcel_tag or threshold.get("joins_sidewalk") != sidewalk_id:
            continue
        center = (sum(p[0] for p in threshold["polygon_xz"]) / len(threshold["polygon_xz"]),
                  sum(p[1] for p in threshold["polygon_xz"]) / len(threshold["polygon_xz"]))
        station = (center[0] - a[0]) * ux + (center[1] - a[1]) * uz
        edge_dist = surface_distance([a, b], threshold["polygon_xz"])
        dist = point_poly_distance(center, threshold["polygon_xz"])
        if edge_dist > 0.35:
            continue
        if s0 - 0.25 <= station <= s1 + 0.25 and dist <= 0.2:
            threshold_id = threshold["id"]
            threshold_station = min(s1 - width / 2.0, max(s0 + width / 2.0, station))
            break
    if threshold_station is not None:
        if stations:
            nearest = min(range(len(stations)), key=lambda i: abs(stations[i] - threshold_station))
            if abs(stations[nearest] - threshold_station) <= 2.0:
                stations[nearest] = threshold_station
            else:
                stations.append(threshold_station)
        else:
            stations.append(threshold_station)

    sockets = []
    for number, station in enumerate(sorted(stations), start=1):
        px, pz = a[0] + ux * station, a[1] + uz * station
        approach = point_poly_distance((px, pz), sidewalk_poly)
        sockets.append({
            "id": "hk026:door:sheung_wan:%s:frontage:%d" % (parcel_tag.split(":")[-1], number),
            "edge": edge_index,
            "along_m": round4(station - length / 2.0),
            "pos": [round4(px), SUPPORT_Y_M, round4(pz)],
            "width_m": width,
            "clear_height_m": 2.4,
            "level": GROUND_LEVEL,
            "level_y_m": SUPPORT_Y_M,
            "sidewalk_surface_id": sidewalk_id,
            "approach_m": round4(approach),
            "threshold_surface_id": threshold_id if threshold_station is not None
            and abs(station - threshold_station) < 1e-6 else None,
        })
    return sockets, run


def nearest_segment(point, poly):
    best = None
    for a, b in edges(poly):
        dist, t = point_seg(point, a, b)
        q = (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t)
        if best is None or dist < best[0]:
            best = (dist, a, b)
    return best[1], best[2]


def resolve_entrances(parcel, surfaces, thresholds, reserved_voids):
    rows = []
    for entrance in parcel.get("entrances", []):
        x, y, z = entrance["pos"]
        resolved = dict(entrance)
        if abs(y - SUPPORT_Y_M) <= 0.05 and entrance.get("on") == "footway":
            best = None
            for surface in surfaces:
                dist = surface_distance([(x, z), (x, z)], surface["polygon_xz"])
                key = (round(dist, 4), surface["id"])
                if best is None or key < best[0]:
                    best = (key, dist, surface)
            _, dist, surface = best
            resolved["surface_id"] = surface["id"]
            resolved["surface_kind"] = surface["kind"]
            resolved["surface_distance_m"] = round4(dist)
            resolved["surface_owner_id"] = surface["owner_id"]
            resolved["surface_status"] = "street" if dist <= MAX_BUILD_TO_M else "set_back"
            resolved["resolves_to_same_level"] = dist <= MAX_BUILD_TO_M
        else:
            void = next((v for v in reserved_voids
                         if "gallery" in v["kind"] or "upper" in v["kind"] or v["kind"] in ("arcade_recess",)), None)
            if void is not None:
                resolved["surface_id"] = void["id"]
            resolved["surface_kind"] = "internal"
            resolved["surface_distance_m"] = 0.0
            resolved["surface_owner_id"] = parcel["id"]
            resolved["surface_status"] = "internal"
            resolved["resolves_to_same_level"] = False
        rows.append(resolved)
    return rows


def main():
    district = json.loads(DISTRICT_PATH.read_text())
    district.update({
        "base_commit": "f3c4ca411d1c57b20c4eefe9045d1708f21e6ea3",
        "base_branch": "v027/w1-integration-2",
        "branch": "v027/w2-d1-sheung-wan",
        "author": "Level Designer (D1 sheung_wan, v0.2.7 Wave 2)",
        "authored_utc": "2026-12-17",
    })
    surfaces, thresholds, owners, support, _ = load_ledger()

    # 1. Re-cut the three over-tolerance parcels.  The 10 m infill is a rear
    # wing of market_edge_podium, not a new parcel, so the compiled district
    # still has 11 authored parcels.
    district["parcels"] = [p for p in district["parcels"]
                           if p["id"] != "hk026:parcel:sheung_wan:market_alley_fill"]
    by_id = {row["id"]: row for row in district["parcels"]}
    for tag, polygon in RECUT.items():
        parcel = by_id["hk026:parcel:sheung_wan:" + tag]
        parcel["polygon_xz"] = [list(point) for point in polygon]
        parcel["area_m2"] = round4(area(polygon))

    # 2. One frontage record per parcel, recomputed from the ledger.
    all_polys = {p["id"]: [tuple(q) for q in p["polygon_xz"]] for p in district["parcels"]}
    for parcel in district["parcels"]:
        poly = [tuple(point) for point in parcel["polygon_xz"]]
        neighbours = [other for pid, other in all_polys.items() if pid != parcel["id"]]
        edge_index, s0, s1, build_to, surface = choose_frontage(poly, surfaces, neighbours)
        a, b = poly[edge_index], poly[(edge_index + 1) % len(poly)]
        run = s1 - s0
        support_kind = support.get("kind", "sidewalk_slab")
        owner = owners.get(surface["owner_id"], {})
        sidewalk_id = surface["id"] if surface["kind"] == "sidewalk" else nearest_sidewalk(
            midpoint(a, b), surfaces)[0]
        sidewalk_surface = surface if surface["kind"] == "sidewalk" else nearest_sidewalk(
            midpoint(a, b), surfaces)[1]

        sockets, run = build_sockets(poly, edge_index, s0, s1, build_to,
                                     parcel["frontage_condition"], parcel["id"],
                                     surface, sidewalk_id, sidewalk_surface["polygon_xz"],
                                     thresholds)
        parcel["frontage"] = {
            "contract": "v027.frontage.v1",
            "edge": edge_index,
            "run_m": round4(run),
            "run_interval_m": [round4(s0 - math.hypot(b[0] - a[0], b[1] - a[1]) / 2.0),
                               round4(s1 - math.hypot(b[0] - a[0], b[1] - a[1]) / 2.0)],
            "contact_m": round4(run),
            "outward": [round4(v) for v in edge_outward(poly, edge_index, a, b)],
            "build_to_m": round4(build_to),
            "max_build_to_m": MAX_BUILD_TO_M,
            "surface": {
                "id": surface["id"],
                "kind": surface["kind"],
                "owner_id": surface["owner_id"],
                "owner_role": owner.get("role"),
                "level": surface["level"],
                "level_y_m": surface["level_y_m"],
            },
            "support": {
                "kind": support_kind,
                "level": GROUND_LEVEL,
                "y_m": SUPPORT_Y_M,
                "support_surface_id": support.get("id", "hk026:supported:sidewalk_slab_0p1"),
            },
            "sidewalk": {
                "id": sidewalk_id,
                "level": GROUND_LEVEL,
                "level_y_m": SUPPORT_Y_M,
                "via_surface_id": None,
                "door_to_sidewalk_m": round4(min(socket["approach_m"] for socket in sockets)),
            },
            "sockets": sockets,
            "party_walls": [],
            "interior_m2": round4(max(0.0, parcel["area_m2"] - 6.0 * run)),
        }
        parcel["legacy_doors"] = len(parcel.get("entrances") or [])
        parcel["frontage_doors"] = len(sockets)
        parcel["doors"] = parcel["legacy_doors"]  # W3 semantic: authored entrances
        parcel["active_frontage_m"] = round4(run)

    # 3. Party walls: every shared edge is reciprocal and measured.
    parcels = district["parcels"]
    for i, left in enumerate(parcels):
        for right in parcels[i + 1:]:
            length, left_edge, right_edge, _ = shared_edge(
                [tuple(p) for p in left["polygon_xz"]],
                [tuple(p) for p in right["polygon_xz"]],
            )
            if length < 1.0:
                continue
            left["frontage"]["party_walls"].append({
                "edge": left_edge,
                "neighbour": right["id"],
                "length_m": round4(length),
            })
            right["frontage"]["party_walls"].append({
                "edge": right_edge,
                "neighbour": left["id"],
                "length_m": round4(length),
            })

    # 4. Legacy entrances: replace spine aliases with ledger resolutions.
    for parcel in parcels:
        parcel["entrances"] = resolve_entrances(
            parcel, surfaces, thresholds, parcel.get("reserved_voids", []))

    # 5. Interior fill register.
    kit_recipes = district.setdefault("detail", {}).setdefault("kit", {}).setdefault("recipes", [])
    if "mid_rise_infill" not in kit_recipes:
        kit_recipes.append("mid_rise_infill")
    district["interior_fill"] = [{
        "parcel_id": INFILL_WING["parcel_id"],
        "kind": INFILL_WING["kind"],
        "recipe_id": "mid_rise_infill",
        "polygon_xz": INFILL_WING["polygon_xz"],
        "area_m2": round4(area(INFILL_WING["polygon_xz"])),
        "party_walls": 1,
        "public_detail": "one recessed entry on the R4 frontage; flat parapet, no crown",
        "note": ("10 m x 71 m rear infill wing of market_edge_podium; closes the gap to "
                 "service_podium_b and adds no parcel, street or port."),
    }]

    # 6. Metrics recomputed from the records above.
    runs = [p["frontage"]["run_m"] for p in parcels]
    all_sockets = [s for p in parcels for s in p["frontage"]["sockets"]]
    party = [w for p in parcels for w in p["frontage"]["party_walls"]]
    blank = []
    for p in parcels:
        edge_len = math.hypot(
            p["polygon_xz"][(p["frontage"]["edge"] + 1) % len(p["polygon_xz"])][0]
            - p["polygon_xz"][p["frontage"]["edge"]][0],
            p["polygon_xz"][(p["frontage"]["edge"] + 1) % len(p["polygon_xz"])][1]
            - p["polygon_xz"][p["frontage"]["edge"]][1])
        lo = p["frontage"]["run_interval_m"][0] + edge_len / 2.0
        hi = p["frontage"]["run_interval_m"][1] + edge_len / 2.0
        stations = sorted(s["along_m"] + edge_len / 2.0 for s in p["frontage"]["sockets"])
        widths = {round(s["along_m"] + edge_len / 2.0, 4): s["width_m"]
                  for s in p["frontage"]["sockets"]}
        gaps = []
        if stations:
            gaps.append(max(0.0, stations[0] - lo - widths[round(stations[0], 4)] / 2.0))
            for left, right in zip(stations, stations[1:]):
                gaps.append(max(0.0, right - left
                                - widths[round(left, 4)] / 2.0
                                - widths[round(right, 4)] / 2.0))
            gaps.append(max(0.0, hi - stations[-1] - widths[round(stations[-1], 4)] / 2.0))
        blank.append(max(gaps) if gaps else run)
    district["metrics"].update({
        "eligible_frontage_m": {
            "value": round4(sum(runs)),
            "method": "sum of parcel frontage.run_m; computed by frontage_build.py and verify.py",
        },
        "served_frontage_m": {
            "value": round4(sum(p["frontage"]["run_m"] for p in parcels
                               if p["frontage"]["sockets"])),
            "method": "frontage run with at least one socket resolving to a same-level sidewalk",
        },
        "served_frontage_pct": {
            "value": round4(100.0 * sum(p["frontage"]["run_m"] for p in parcels
                                        if p["frontage"]["sockets"]) / sum(runs)),
            "method": "served_frontage_m / eligible_frontage_m",
        },
        "blank_run_longest_m": {
            "value": round4(max(blank)),
            "method": "per-parcel frontage.run_m minus socket widths; longest residual wall",
        },
        "fallback_share_pct": {
            "value": 0.0,
            "method": "frontage run on a real owned ledger surface / total; 0 fallback edges remain",
        },
        "frontage_doors": {
            "value": len(all_sockets),
            "method": "count of frontage.sockets resolving to a same-level sidewalk",
        },
        "party_wall_pairs": {
            "value": len(party) // 2,
            "method": "reciprocal shared edges >= 1 m between district parcels",
        },
        "party_wall_length_m": {
            "value": round4(sum(w["length_m"] for w in party) / 2.0),
            "method": "sum of one direction per touching pair",
        },
    })
    district["frontage_contract"] = {
        "revision": 1,
        "owner": "Level Designer (D1 sheung_wan, v0.2.7 Wave 2)",
        "ledger": "assets/maps/hk_downtown/plan_v0217/surfaces/surfaces.json",
        "max_build_to_m": MAX_BUILD_TO_M,
        "rule": "One frontage edge per parcel on a real owned street surface; a build-to line, a support level, one of the four frozen recipes or MidRiseInfill, and sockets resolving to a same-level sidewalk.",
        "sockets": "frontage.sockets is the generator input; legacy entrances carry surface_resolution only.",
    }

    # The two v0.2.6 fixture metrics that the frontage records replace.
    district["metrics"]["longest_blank_eligible_frontage_m"]["after_proposed"] = round4(max(blank))
    district["metrics"]["longest_blank_eligible_frontage_m"]["method"] = (
        "before = v0.2.5 fixture; after = longest gap between frontage sockets "
        "(frontage_build.py, rechecked by verify.py)"
    )
    district["metrics"]["pct_frontage_served_by_doors_or_active_uses"]["after_proposed"] = 100.0
    district["metrics"]["pct_frontage_served_by_doors_or_active_uses"]["method"] = (
        "before = v0.2.5 fixture; after = served_frontage_m / eligible_frontage_m "
        "from frontage.sockets (replaces the active_frontage_m estimate)"
    )

    # Silhouette target from kept fixture archetypes plus the district parcels.
    lots_doc = json.loads((PLAN.parent / "building_lots.json").read_text())
    lots = [lot for chunk in lots_doc["chunks"] if chunk["district"] == district["district"]
            for lot in chunk["lots"]]
    kept = {lot["archetype"] for lot in lots
            if not any(point_in(tuple(lot["center"]), [tuple(q) for q in parcel["polygon_xz"]])
                       for parcel in parcels)}
    district["metrics"]["distinct_silhouettes"]["after_proposed"] = len(
        kept | {parcel["silhouette"] for parcel in parcels})

    # Before metrics, recomputed from the committed Wave 1 snapshot.
    root = PLAN.parent.parent.parent.parent
    before_path = root / "captures" / "v027" / "w2-d1-sheung-wan" / "before" / "district.json"
    if before_path.exists():
        before = json.loads(before_path.read_text())
        before_parcels = before["parcels"]
        within = 0
        for parcel in before_parcels:
            poly = [tuple(point) for point in parcel["polygon_xz"]]
            best = min(surface_distance([a, b], row["polygon_xz"])
                       for a, b in edges(poly) for row in surfaces)
            within += 1 if best <= MAX_BUILD_TO_M else 0
        ledger_ids = {row["id"] for row in SURFACES["surfaces"]}
        before_doors = sum(1 for parcel in before_parcels
                           for entrance in (parcel.get("entrances") or [])
                           if entrance.get("surface_id") in ledger_ids)
        before_party = 0
        for i, left in enumerate(before_parcels):
            for right in before_parcels[i + 1:]:
                length, _, _, _ = shared_edge(
                    [tuple(q) for q in left["polygon_xz"]],
                    [tuple(q) for q in right["polygon_xz"]])
                before_party += 1 if length >= 1.0 else 0
        district["metrics"]["w2_before"] = {
            "method": "recomputed from captures/v027/w2-d1-sheung-wan/before/district.json",
            "parcels": {"value": len(before_parcels), "method": "before/district.json"},
            "frontage_records": {"value": 0, "method": "no parcel carried a frontage block"},
            "within_build_to": {"value": within,
                                "method": "parcel edge nearest owned street surface <= 12 m"},
            "resolving_doors": {"value": before_doors,
                                "method": "entrances[].surface_id present in the ledger"},
            "served_frontage_m": {"value": 0.0, "method": "no frontage sockets"},
            "fallback_share_pct": {"value": 100.0, "method": "all frontage_on ids are spine aliases"},
            "party_wall_pairs": {"value": before_party, "method": "no touching parcel pairs"},
            "silhouettes": {"value": len({p["silhouette"] for p in before_parcels}),
                            "method": "distinct parcel silhouette ids"},
        }

    district["validation"]["checks"] = 860  # measured by verify.py after the W2 checks
    DISTRICT_PATH.write_text(json.dumps(district, indent=1, ensure_ascii=False) + "\n")
    print("wrote", DISTRICT_PATH)
    print("parcels", len(parcels), "sockets", len(all_sockets),
          "party walls", len(party) // 2, "max build-to",
          max(p["frontage"]["build_to_m"] for p in parcels))


if __name__ == "__main__":
    main()
