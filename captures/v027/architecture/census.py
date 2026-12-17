#!/usr/bin/env python3
"""Structural census of the v0.2.7 W0 architecture audit.

Reads only committed inputs (``metamap.json`` and ``building_lots.json``) and
writes ``census.json`` next to itself.  No GPU, no engine build, no map output:
this is the measurement the audit table cites, reproducible offline.

The numbers describe what the *document* carries, i.e. what the release
compiler can still know after ``LotRow`` -> ``LotSpec``.  They are not a visual
verdict.
"""

from __future__ import annotations

import json
import math
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
METAMAP = ROOT / "assets" / "maps" / "hk_downtown" / "metamap.json"
LOTS = ROOT / "assets" / "maps" / "hk_downtown" / "building_lots.json"
OUT = Path(__file__).with_name("census.json")

# The renderer's assumed shop face (archetypes.rs::chunk_storefront_signs).
ASSUMED_FACE = (0.0, 1.0)  # local +Z


def segments(metamap: dict) -> list[tuple[float, float, float, float]]:
    nodes = {node["id"]: node["pos"] for node in metamap["nodes"]}
    out: list[tuple[float, float, float, float]] = []
    for lane in metamap["lanes"]:
        points = lane.get("control_points")
        if not points:
            a = nodes.get(lane.get("from_node"))
            b = nodes.get(lane.get("to_node"))
            points = [a, b] if a and b else []
        for p, q in zip(points, points[1:]):
            out.append((p[0], p[2], q[0], q[2]))
    return out


def point_segment_distance(px: float, pz: float, seg) -> tuple[float, float, float]:
    ax, az, bx, bz = seg
    dx, dz = bx - ax, bz - az
    length_sq = dx * dx + dz * dz
    t = 0.0 if length_sq < 1e-9 else max(0.0, min(1.0, ((px - ax) * dx + (pz - az) * dz) / length_sq))
    cx, cz = ax + dx * t, az + dz * t
    return math.hypot(px - cx, pz - cz), cx, cz


def nearest_lane(px: float, pz: float, segs) -> tuple[float, float, float]:
    best = (float("inf"), px, pz)
    for seg in segs:
        d = point_segment_distance(px, pz, seg)
        if d[0] < best[0]:
            best = d
    return best


def local_axes(yaw: float) -> tuple[tuple[float, float], tuple[float, float]]:
    sin, cos = math.sin(yaw), math.cos(yaw)
    return (cos, sin), (-sin, cos)


def face_centres(lot: dict) -> dict[str, tuple[float, float]]:
    cx, cz = lot["center"]
    w, d = lot["size"]
    (x_axis, z_axis) = local_axes(lot["yaw_rad"])
    out = {}
    for name, (sx, sz) in {
        "+x": (w * 0.5, 0.0),
        "-x": (-w * 0.5, 0.0),
        "+z": (0.0, d * 0.5),
        "-z": (0.0, -d * 0.5),
    }.items():
        out[name] = (cx + x_axis[0] * sx + z_axis[0] * sz, cz + x_axis[1] * sx + z_axis[1] * sz)
    return out


def face_normal(yaw: float, face: str) -> tuple[float, float]:
    x_axis, z_axis = local_axes(yaw)
    sx, sz = {"+x": (1, 0), "-x": (-1, 0), "+z": (0, 1), "-z": (0, -1)}[face]
    return (x_axis[0] * sx + z_axis[0] * sz, x_axis[1] * sx + z_axis[1] * sz)


def rect_gap(a: dict, b: dict) -> float:
    """Separating-axis gap between two oriented rectangles (negative = overlap)."""
    gap = -float("inf")
    axes = list(local_axes(a["yaw_rad"])) + list(local_axes(b["yaw_rad"]))
    dx = b["center"][0] - a["center"][0]
    dz = b["center"][1] - a["center"][1]
    for axis in axes:
        ra = abs(axis[0]) * a["size"][0] * 0.5 + abs(axis[1]) * a["size"][1] * 0.5
        rb = abs(axis[0]) * b["size"][0] * 0.5 + abs(axis[1]) * b["size"][1] * 0.5
        gap = max(gap, abs(dx * axis[0] + dz * axis[1]) - ra - rb)
    return gap


def main() -> None:
    metamap = json.loads(METAMAP.read_text())
    document = json.loads(LOTS.read_text())
    segs = segments(metamap)

    generated = [chunk for chunk in document["chunks"] if not chunk["authored"]]
    lots = [(chunk["district"], lot) for chunk in generated for lot in chunk["lots"]]

    face_closest = {"+x": 0, "-x": 0, "+z": 0, "-z": 0}
    frontage_lots = 0
    assumed_ok = 0
    nearest_dists = []
    per_district: dict[str, dict[str, int]] = {}
    assumed_shore = 0
    chunk_rows = []

    for district, lot in lots:
        row = per_district.setdefault(district, {"lots": 0, "frontage": 0, "assumed_ok": 0})
        row["lots"] += 1
        best_face, best_distance = None, float("inf")
        for face, (fx, fz) in face_centres(lot).items():
            distance, lx, lz = nearest_lane(fx, fz, segs)
            if distance < best_distance:
                best_face, best_distance = face, distance
                normal = face_normal(lot["yaw_rad"], face)
                to_lane = (lx - fx, lz - fz)
        if best_distance <= 12.0:
            face_closest[best_face] += 1
            frontage_lots += 1
            row["frontage"] += 1
            nearest_dists.append(best_distance)
            # Does the renderer's assumed face look at that lane?
            dot = normal[0] * to_lane[0] + normal[1] * to_lane[1]
            if dot > 0.0:
                assumed_ok += 1
                row["assumed_ok"] += 1
            if best_face != "+z":
                assumed_shore += 1

    # HLOD detail allocation: paint_hlod_lot's `detail` flag is
    # `index < HLOD_DETAILED_LOTS` over the document order for the chunk.
    detailed_frontage = 0
    detailed_lots = 0
    for chunk in generated:
        ordered = chunk["lots"]
        for index, lot in enumerate(ordered):
            face_best = float("inf")
            for fx, fz in face_centres(lot).values():
                face_best = min(face_best, nearest_lane(fx, fz, segs)[0])
            if index < 10:
                detailed_lots += 1
                if face_best <= 12.0:
                    detailed_frontage += 1
        chunk_rows.append(
            {
                "chunk": [chunk["cx"], chunk["cz"]],
                "district": chunk["district"],
                "lots": len(ordered),
                "detailed_by_order": min(10, len(ordered)),
                "detailed_that_touch_a_lane": sum(
                    1
                    for lot in ordered[:10]
                    if min(nearest_lane(fx, fz, segs)[0] for fx, fz in face_centres(lot).values()) <= 12.0
                ),
            }
        )

    # Party wall / gap census across neighbours inside one chunk.
    gaps = []
    for chunk in generated:
        chunk_lots = chunk["lots"]
        for i, a in enumerate(chunk_lots):
            best = min(rect_gap(a, b) for j, b in enumerate(chunk_lots) if i != j) if len(chunk_lots) > 1 else 0.0
            gaps.append(best)
    gaps.sort()
    touching = sum(1 for g in gaps if g <= 0.6)

    apron_area = sum(
        (lot["size"][0] + 2.2) * (lot["size"][1] + 2.2) - lot["size"][0] * lot["size"][1] for _, lot in lots
    )
    footprint_area = sum(lot["size"][0] * lot["size"][1] for _, lot in lots)

    census = {
        "source": {
            "metamap": str(METAMAP.relative_to(ROOT)),
            "lots": str(LOTS.relative_to(ROOT)),
            "schema_version": document["schema_version"],
        },
        "chunks": {"total": len(document["chunks"]), "generated": len(generated), "authored": document["chunks"].__len__() - len(generated)},
        "buildings": {
            "generated_lots": len(lots),
            "footprint_m2": round(footprint_area, 1),
            "apron_extra_m2": round(apron_area, 1),
        },
        "frontage": {
            "definition": "nearest lane face within 12 m of a face centre (metamap lane polyline)",
            "frontage_lots": frontage_lots,
            "nearest_face_is_plus_z": face_closest["+z"],
            "nearest_face_histogram": face_closest,
            "renderer_assumed_plus_z_faces_the_lane": assumed_ok,
            "share_assumed_face_correct": round(assumed_ok / frontage_lots, 4) if frontage_lots else None,
            "median_nearest_face_distance_m": round(nearest_dists[len(nearest_dists) // 2], 2) if nearest_dists else None,
            "per_district": per_district,
        },
        "party_walls": {
            "pairs": len(gaps),
            "within_0_6_m": touching,
            "share_within_0_6_m": round(touching / len(gaps), 4) if gaps else None,
            "median_gap_m": round(gaps[len(gaps) // 2], 2) if gaps else None,
        },
        "hlod_detail": {
            "rule": "archetypes.rs paint_hlod_lot(detail = index < HLOD_DETAILED_LOTS=10)",
            "detailed_lots": detailed_lots,
            "detailed_lots_touching_a_lane": detailed_frontage,
            "share_detailed_that_are_public_faces": round(detailed_frontage / detailed_lots, 4) if detailed_lots else None,
            "chunks": chunk_rows,
        },
    }
    OUT.write_text(json.dumps(census, indent=2, sort_keys=True) + "\n")
    print(json.dumps({k: census[k] for k in ("chunks", "buildings", "frontage", "party_walls", "hlod_detail") if k != "hlod_detail"}, indent=2))
    print("hlod detail share:", census["hlod_detail"]["share_detailed_that_are_public_faces"])


if __name__ == "__main__":
    main()
