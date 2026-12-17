#!/usr/bin/env python3
"""Structural plan captures for the v0.2.7 W0 architecture audit.

Draws one generated chunk from the committed documents only: metamap lanes, lot
footprints, the renderer's assumed +Z shop face, the 1.1 m apron, and the HLOD
detail split (`index < 10`).  No engine, no GPU: these are plan diagrams, not
beauty captures.
"""

from __future__ import annotations

import json
import math
from pathlib import Path

from census import METAMAP, LOTS, ROOT, face_centres, face_normal, local_axes, nearest_lane, segments

OUT_DIR = Path(__file__).parent
SIZE = 900
PAD = 60


def load():
    metamap = json.loads(METAMAP.read_text())
    document = json.loads(LOTS.read_text())
    return metamap, document, segments(metamap)


def chunk_bounds(chunk: dict) -> tuple[float, float, float, float]:
    x = chunk["cx"] * 128.0
    z = chunk["cz"] * 128.0
    return x, z, x + 128.0, z + 128.0


def projector(bounds, margin=24.0):
    min_x, min_z, max_x, max_z = bounds
    min_x, min_z, max_x, max_z = min_x - margin, min_z - margin, max_x + margin, max_z + margin

    def project(x, z):
        sx = PAD + (x - min_x) / (max_x - min_x) * (SIZE - 2 * PAD)
        sy = SIZE - PAD - (z - min_z) / (max_z - min_z) * (SIZE - 2 * PAD)
        return sx, sy

    return project


def polygon_points(points, project) -> str:
    return " ".join(f"{project(x, z)[0]:.1f},{project(x, z)[1]:.1f}" for x, z in points)


def corners(lot: dict):
    cx, cz = lot["center"]
    w, d = lot["size"]
    x_axis, z_axis = local_axes(lot["yaw_rad"])
    out = []
    for sx, sz in ((-w / 2, -d / 2), (w / 2, -d / 2), (w / 2, d / 2), (-w / 2, d / 2)):
        out.append((cx + x_axis[0] * sx + z_axis[0] * sz, cz + x_axis[1] * sx + z_axis[1] * sz))
    return out


def aabb(lot: dict):
    pts = corners(lot)
    xs = [p[0] for p in pts]
    zs = [p[1] for p in pts]
    return min(xs), min(zs), max(xs), max(zs)


def pick_chunk(lots_doc):
    best = None
    for chunk in lots_doc["chunks"]:
        if chunk["authored"] or not chunk["lots"]:
            continue
        wrong = 0
        facing = 0
        for lot in chunk["lots"]:
            best_distance, best_face = float("inf"), None
            normals = {}
            for face, (fx, fz) in face_centres(lot).items():
                distance, lx, lz = nearest_lane(fx, fz, SEGMENTS)
                normals[face] = (face_normal(lot["yaw_rad"], face), (lx - fx, lz - fz))
                if distance < best_distance:
                    best_distance, best_face = distance, face
            if best_distance <= 12.0:
                facing += 1
                normal, to_lane = normals["+z"]
                if normal[0] * to_lane[0] + normal[1] * to_lane[1] <= 0.0:
                    wrong += 1
        if facing:
            key = (wrong / facing, wrong, facing)
            if best is None or key > best[0]:
                best = (key, chunk)
    return best[1]


def clip_segment(ax, az, bx, bz, bounds):
    """Liang-Barsky clip of a lane segment to the drawing window."""
    min_x, min_z, max_x, max_z = bounds
    dx, dz = bx - ax, bz - az
    t0, t1 = 0.0, 1.0
    for p, q in (
        (-dx, ax - min_x),
        (dx, max_x - ax),
        (-dz, az - min_z),
        (dz, max_z - az),
    ):
        if abs(p) < 1e-9:
            if q < 0.0:
                return None
            continue
        t = q / p
        if p < 0.0:
            t0 = max(t0, t)
        else:
            t1 = min(t1, t)
        if t0 > t1:
            return None
    return (ax + dx * t0, az + dz * t0, ax + dx * t1, az + dz * t1)


def lane_paths(project, bounds, margin=24.0):
    min_x, min_z, max_x, max_z = bounds
    window = (min_x - margin, min_z - margin, max_x + margin, max_z + margin)
    out = []
    for ax, az, bx, bz in SEGMENTS:
        clipped = clip_segment(ax, az, bx, bz, window)
        if clipped is None:
            continue
        (x1, y1), (x2, y2) = project(clipped[0], clipped[1]), project(clipped[2], clipped[3])
        out.append(
            f'<line x1="{x1:.1f}" y1="{y1:.1f}" x2="{x2:.1f}" y2="{y2:.1f}" class="lane"/>'
        )
    return "\n".join(out)


def svg_header(title: str) -> str:
    return f"""<svg xmlns="http://www.w3.org/2000/svg" width="{SIZE}" height="{SIZE}" viewBox="0 0 {SIZE} {SIZE}">
<style>
  .bg {{ fill: #101216; }}
  .lane {{ stroke: #56606e; stroke-width: 5; stroke-linecap: round; }}
  .grid {{ stroke: #22262e; stroke-width: 1; }}
  .lot {{ fill: #2a3038; stroke: #8a939f; stroke-width: 1.2; }}
  .apron {{ fill: none; stroke: #6b5132; stroke-width: 1; stroke-dasharray: 4 3; }}
  .shop-ok {{ stroke: #3fa66a; stroke-width: 4; }}
  .shop-bad {{ stroke: #d2564c; stroke-width: 4; stroke-dasharray: 7 4; }}
  .rear {{ stroke: #d2564c; stroke-width: 2; stroke-dasharray: 2 3; opacity: .5; }}
  .normal {{ stroke: #e0b04a; stroke-width: 1.4; marker-end: url(#arrow); }}
  .collider {{ fill: none; stroke: #4a7fbd; stroke-width: 1; stroke-dasharray: 3 3; opacity: .8; }}
  .detail {{ fill: #4a7fbd; fill-opacity: .30; }}
  .label {{ fill: #c9d1dc; font: 13px/1.35 monospace; }}
  .small {{ fill: #9aa4b1; font: 11px monospace; }}
</style>
<defs><marker id="arrow" viewBox="0 0 8 8" refX="7" refY="4" markerWidth="6" markerHeight="6" orient="auto">
<path d="M0,0 L8,4 L0,8 z" fill="#e0b04a"/></marker></defs>
<rect class="bg" width="{SIZE}" height="{SIZE}"/>
<text class="label" x="{PAD}" y="34">{title}</text>
"""


def write_frontage(chunk, project, bounds):
    parts = [svg_header(f"chunk({chunk['cx']},{chunk['cz']}) {chunk['district']} — assumed +Z shop face vs nearest lane")]
    parts.append(lane_paths(project, bounds))
    for lot in chunk["lots"]:
        ring = corners(lot)
        parts.append(f'<polygon class="lot" points="{polygon_points(ring, project)}"/>')
        # apron outline: 1.1 m beyond the footprint on every side
        cx, cz = lot["center"]
        w, d = lot["size"]
        apron = []
        x_axis, z_axis = local_axes(lot["yaw_rad"])
        for sx, sz in (
            (-w / 2 - 1.1, -d / 2 - 1.1),
            (w / 2 + 1.1, -d / 2 - 1.1),
            (w / 2 + 1.1, d / 2 + 1.1),
            (-w / 2 - 1.1, d / 2 + 1.1),
        ):
            apron.append((cx + x_axis[0] * sx + z_axis[0] * sz, cz + x_axis[1] * sx + z_axis[1] * sz))
        parts.append(f'<polygon class="apron" points="{polygon_points(apron, project)}"/>')

        face, distance, normal, to_lane = None, float("inf"), None, None
        for name, (fx, fz) in face_centres(lot).items():
            d, lx, lz = nearest_lane(fx, fz, SEGMENTS)
            if d < distance:
                face, distance = name, d
                normal = face_normal(lot["yaw_rad"], name)
                to_lane = (lx - fx, lz - fz)
        shop = face_centres(lot)["+z"]
        shop_normal = face_normal(lot["yaw_rad"], "+z")
        target = (shop[0] + shop_normal[0] * 6.0, shop[1] + shop_normal[1] * 6.0)
        (sx, sy), (tx, ty) = project(*shop), project(*target)
        parts.append(f'<line class="normal" x1="{sx:.1f}" y1="{sy:.1f}" x2="{tx:.1f}" y2="{ty:.1f}"/>')

        if distance <= 12.0:
            # Colour the +Z elevation the release renderer actually decorates.
            a, b = ring[2], ring[3]
            facing_lane = normal[0] * to_lane[0] + normal[1] * to_lane[1] > 0.0
            css = "shop-ok" if facing_lane else "shop-bad"
            (x1, y1), (x2, y2) = project(*a), project(*b)
            parts.append(f'<line class="{css}" x1="{x1:.1f}" y1="{y1:.1f}" x2="{x2:.1f}" y2="{y2:.1f}"/>')
    parts.append(f'<text class="small" x="{PAD}" y="{SIZE - 36}">grey = metamap lane centrelines; green/red = the +Z shop face facing / turned away from its nearest lane; dotted = 1.1 m apron; arrow = +Z.</text>')
    parts.append(f'<text class="small" x="{PAD}" y="{SIZE - 18}">Lots with no coloured edge are interior: no lane within 12 m of any face centre.</text>')
    parts.append("</svg>\n")
    return "\n".join(parts)


def write_hlod(chunk, project, bounds):
    parts = [svg_header(f"chunk({chunk['cx']},{chunk['cz']}) {chunk['district']} — HLOD detail by list order (index &lt; 10)")]
    parts.append(lane_paths(project, bounds))
    for index, lot in enumerate(chunk["lots"]):
        ring = corners(lot)
        css = "lot detail" if index < 10 else "lot"
        parts.append(f'<polygon class="{css}" points="{polygon_points(ring, project)}"/>')
        cx, cz = lot["center"]
        px, py = project(cx, cz)
        parts.append(f'<text class="small" x="{px + 4:.1f}" y="{py - 4:.1f}">{index}</text>')
    parts.append(f'<text class="small" x="{PAD}" y="{SIZE - 34}">filled = gets the crown, podium, sign fin and facade fins in paint_hlod_lot; outline = prism only. Numbers are document order.</text>')
    parts.append("</svg>\n")
    return "\n".join(parts)


def main():
    global SEGMENTS
    metamap, document, SEGMENTS = load()
    chunk = pick_chunk(document)
    bounds = chunk_bounds(chunk)
    project = projector(bounds)
    stem = f"plan_{chunk['cx']}_{chunk['cz']}"
    (OUT_DIR / f"{stem}_frontage.svg").write_text(write_frontage(chunk, project, bounds))
    (OUT_DIR / f"{stem}_hlod.svg").write_text(write_hlod(chunk, project, bounds))
    print(f"wrote {stem}_frontage.svg and {stem}_hlod.svg ({len(chunk['lots'])} lots, {chunk['district']})")


if __name__ == "__main__":
    main()
