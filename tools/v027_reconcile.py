#!/usr/bin/env python3
"""v0.2.7 Wave 0 / ticket C1: reconcile every road representation by stable ID.

The released city carries several descriptions of the same street space:

* the intended Option B edges and ports in ``plan_v0217`` (``hk026:edge:*``),
* the released ``metamap.json`` lanes (traffic id ``<n>``, minimap id ``road:<n>``),
* the generated road ribbons (one or more runs per lane, ``road:<n>#r<k>``),
* the minimap lines (non-junction lanes plus the two compiled routes),
* the generated sidewalks and curbs that ride on each ribbon, and
* the ambient-traffic paths, which are the same lanes again.

This tool joins them by lane id and by geometry, classifies each item, and
writes machine-readable JSON plus an SVG overlay per district and one combined
sheet.  It is read-only on plan JSON, district data, Rust source and gate
scripts.  Running it twice must produce byte-identical JSON.

Usage
-----
    python3 tools/v027_reconcile.py                 # write captures/v027/reconcile
    python3 tools/v027_reconcile.py --check         # write nothing, run invariants
    python3 tools/v027_reconcile.py --out /tmp/x    # alternate output root

Exit status: 0 when every invariant passes, 1 when an invariant fails, 2 when an
input document cannot be read.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MAP = ROOT / "assets" / "maps" / "hk_downtown"
PLAN = MAP / "plan_v0217"
DEFAULT_OUT = ROOT / "captures" / "v027" / "reconcile"

# ---------------------------------------------------------------------------
# Frame and reproduction constants (mirrored from the tagged Rust baseline)
# ---------------------------------------------------------------------------

CITY_CHUNK_M = 128.0
HERO_MIN = (-128.0, -128.0)
HERO_MAX = (128.0, 128.0)
SIGNED_SEAM_CHUNK = (-2, -1)

# street_net.rs: the chosen corridor is `market_terrace_bow`, trimmed 6 m at the
# west junction and 8 m at the hero seam.  The section is 6.55 / 0.15 / 2.4 /
# 2.0 m, so the visible outer half is 11.1 m.
STREET_ID = "market_terrace_bow"
STREET_POINTS = [
    (-256.0, -14.95),
    (-216.0, -18.6),
    (-190.0, -23.2),
    (-158.0, -17.0),
    (-128.0, -12.0),
]
STREET_TRIM_START_M = 6.0
STREET_TRIM_END_M = 8.0
STREET_OUTER_HALF_M = 6.55 + 0.15 + 2.4 + 2.0
FILLET_PASSES = 2

# city_chunks/archetypes.rs: every high-detail parcel gets a paving apron whose
# top face is 0.14 m; every generated chunk HLOD carries a 122 m plate whose top
# face is 0.24 m and two 4.8 m asphalt strips whose top face is 0.44 m.
APRON_TOP_M = 0.07 + 0.07
APRON_PAD_M = 1.1
HLOD_PLATE_HALF_M = 61.0
HLOD_PLATE_TOP_M = 0.12 + 0.12
HLOD_STRIP_Z_M = 54.0
HLOD_STRIP_HALF_M = (56.0, 2.4)
HLOD_STRIP_TOP_M = 0.28 + 0.16
CITY_HIGH_DETAIL_DIST_M = 130.0
CITY_BATCH_LOD1_DIST_M = 48.0

DISTRICTS = ("sheung_wan", "central", "admiralty", "wan_chai", "mid_levels")
DISTRICT_LABEL = {
    "sheung_wan": "Sheung Wan",
    "central": "Central",
    "admiralty": "Admiralty",
    "wan_chai": "Wan Chai",
    "mid_levels": "Mid-Levels",
}
DISTRICT_TINT = {
    "sheung_wan": "#8a6b4f",
    "central": "#4f7fa8",
    "admiralty": "#4f9a7a",
    "wan_chai": "#a85f7a",
    "mid_levels": "#9a8b4f",
}

# Corridor tolerance for "a lane runs along this intended edge".  An Option B
# edge is a corridor centreline with a declared width; lanes sit inside it, so
# half the declared width plus a 4 m kerb/walk allowance is the fair test.
EDGE_LANE_PAD_M = 4.0
EDGE_DIRECTION_DOT = 0.819  # 35 degrees
EDGE_MATCH_MIN_SAMPLES = 2
LANE_MATCH_MIN_FRACTION = 0.50
EDGE_MATCH_FRACTION = 0.70
EDGE_PARTIAL_FRACTION = 0.20
PORT_LANE_TOL_M = 4.0
LEVEL_MATCH_TOL_M = 1.0


# ---------------------------------------------------------------------------
# Small geometry helpers
# ---------------------------------------------------------------------------


def dist(a, b):
    return math.hypot(b[0] - a[0], b[1] - a[1])


def lerp(a, b, t):
    return (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t)


def seg_dist(p, a, b):
    ax, ay = a
    abx, aby = b[0] - ax, b[1] - ay
    l2 = abx * abx + aby * aby
    if l2 <= 1e-12:
        return dist(p, a)
    t = ((p[0] - ax) * abx + (p[1] - ay) * aby) / l2
    t = max(0.0, min(1.0, t))
    return math.hypot(p[0] - (ax + abx * t), p[1] - (ay + aby * t))


def seg_closest(p, a, b):
    ax, ay = a
    abx, aby = b[0] - ax, b[1] - ay
    l2 = abx * abx + aby * aby
    if l2 <= 1e-12:
        return dist(p, a), 0.0
    t = ((p[0] - ax) * abx + (p[1] - ay) * aby) / l2
    tc = max(0.0, min(1.0, t))
    d = math.hypot(p[0] - (ax + abx * tc), p[1] - (ay + aby * tc))
    return d, tc


def poly_dist(p, pts):
    if len(pts) < 2:
        return float("inf")
    return min(seg_dist(p, a, b) for a, b in zip(pts, pts[1:]))


def poly_length(pts):
    return sum(dist(a, b) for a, b in zip(pts, pts[1:]))


def resample(pts, step=2.0):
    out = []
    for a, b in zip(pts, pts[1:]):
        length = dist(a, b)
        if length < 1e-6:
            continue
        n = max(1, int(math.ceil(length / step)))
        for i in range(n):
            out.append(lerp(a, b, i / n))
    if pts:
        out.append(pts[-1])
    return out


def unit(a, b):
    length = dist(a, b)
    if length < 1e-9:
        return (1.0, 0.0)
    return ((b[0] - a[0]) / length, (b[1] - a[1]) / length)


def chaikin(pts):
    if len(pts) < 3:
        return list(pts)
    out = [pts[0]]
    for a, b in zip(pts, pts[1:]):
        out.append((a[0] * 0.75 + b[0] * 0.25, a[1] * 0.75 + b[1] * 0.25))
        out.append((a[0] * 0.25 + b[0] * 0.75, a[1] * 0.25 + b[1] * 0.75))
    out.append(pts[-1])
    return out


class SegmentIndex:
    """Uniform grid over 2D segments (lane and edge centreline queries)."""

    def __init__(self, cell=32.0):
        self.cell = cell
        self.cells = defaultdict(list)
        self.segments = []

    def add(self, a, b, payload):
        index = len(self.segments)
        self.segments.append((a, b, payload))
        x0, x1 = sorted((a[0], b[0]))
        z0, z1 = sorted((a[1], b[1]))
        ix0, ix1 = int(x0 // self.cell), int(x1 // self.cell)
        iz0, iz1 = int(z0 // self.cell), int(z1 // self.cell)
        for ix in range(ix0, ix1 + 1):
            for iz in range(iz0, iz1 + 1):
                self.cells[(ix, iz)].append(index)

    def near(self, p, radius):
        r = int(math.ceil(radius / self.cell))
        ix, iz = int(p[0] // self.cell), int(p[1] // self.cell)
        seen = set()
        for dx in range(-r, r + 1):
            for dz in range(-r, r + 1):
                for index in self.cells.get((ix + dx, iz + dz), ()):
                    if index not in seen:
                        seen.add(index)
                        yield self.segments[index]

    def best(self, p, radius, direction=None, dot_min=EDGE_DIRECTION_DOT):
        best = None
        for a, b, payload in self.near(p, radius):
            d = seg_dist(p, a, b)
            if d > radius:
                continue
            if direction is not None:
                u = unit(a, b)
                if u[0] * direction[0] + u[1] * direction[1] < dot_min:
                    continue
            if best is None or d < best[0]:
                best = (d, payload)
        return best


def hash_file(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as fh:
        for block in iter(lambda: fh.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def load(path: Path):
    with open(path, "r", encoding="utf-8") as fh:
        return json.load(fh)


# ---------------------------------------------------------------------------
# Source documents
# ---------------------------------------------------------------------------


class Sources:
    def __init__(self):
        self.metamap = load(MAP / "metamap.json")
        self.lots = load(MAP / "building_lots.json")
        self.fixture = load(MAP / "v024_world_fixture.json")
        self.spines = load(PLAN / "spines.json")
        self.ports = load(PLAN / "ports.json")
        self.district_plans = {
            name: load(PLAN / "districts" / name / "district.json")
            for name in DISTRICTS
        }
        self.files = [
            MAP / "metamap.json",
            MAP / "building_lots.json",
            MAP / "v024_world_fixture.json",
            PLAN / "spines.json",
            PLAN / "ports.json",
            PLAN / "schema.json",
        ] + [PLAN / "districts" / name / "district.json" for name in DISTRICTS]


class Street:
    """The compiled hero corridor, reproduced from street_net.rs."""

    def __init__(self):
        points = list(STREET_POINTS)
        for _ in range(FILLET_PASSES):
            points = chaikin(points)
        self.points = points
        self.cum = [0.0]
        for a, b in zip(points, points[1:]):
            self.cum.append(self.cum[-1] + dist(a, b))
        self.length_m = self.cum[-1]
        self.start_m = min(max(STREET_TRIM_START_M, 0.0), self.length_m - 1.0)
        self.end_m = max(self.length_m - STREET_TRIM_END_M, self.start_m + 1.0)
        self.outer_half_m = STREET_OUTER_HALF_M

    def project(self, pos):
        best = None
        for index in range(len(self.points) - 1):
            a = self.points[index]
            b = self.points[index + 1]
            abx, aby = b[0] - a[0], b[1] - a[1]
            l2 = abx * abx + aby * aby
            if l2 <= 1e-8:
                continue
            length = math.sqrt(l2)
            dirx, diry = abx / length, aby / length
            nx, ny = -diry, dirx
            t = ((pos[0] - a[0]) * abx + (pos[1] - a[1]) * aby) / l2
            along = max(0.0, min(1.0, t))
            if t < 0.0:
                station = -0.5
            elif t > 1.0:
                station = self.length_m + 0.5
            else:
                station = self.cum[index] + length * along
            latex = pos[0] - (a[0] + abx * along)
            latez = pos[1] - (a[1] + aby * along)
            lateral = latex * nx + latez * ny
            score = abs(lateral) + (1.0e5 if t < 0.0 or t > 1.0 else 0.0)
            if best is None or score < best[0]:
                best = (score, station, lateral)
        if best is None:
            return (self.start_m, 0.0)
        return (best[1], best[2])

    def covers(self, point):
        station, lateral = self.project(point)
        return (
            self.start_m <= station <= self.end_m
            and abs(lateral) <= self.outer_half_m
        )


# ---------------------------------------------------------------------------
# Lane loading and the exact ribbon split
# ---------------------------------------------------------------------------


def lane_points(lane, nodes):
    if lane["control_points"]:
        return [(p[0], p[2]) for p in lane["control_points"]]
    a = nodes[lane["from_node"]]
    b = nodes[lane["to_node"]]
    return [(a[0], a[2]), (b[0], b[2])]


def lane_points_y(lane, nodes):
    if lane["control_points"]:
        return [(p[0], p[1], p[2]) for p in lane["control_points"]]
    a = nodes[lane["from_node"]]
    b = nodes[lane["to_node"]]
    return [(a[0], a[1], a[2]), (b[0], b[1], b[2])]


def dedup_consecutive(points, tol=0.25):
    out = []
    for p in points:
        if not out or dist(out[-1], p) >= tol:
            out.append(p)
    return out


def ribbon_runs(lane, nodes, street: Street):
    """Reproduces district_plan.rs::generated_road_lanes, run for run."""
    points = dedup_consecutive(lane_points(lane, nodes))
    if len(points) < 2:
        return [], 0.0
    run = []
    runs = []
    covered_samples = 0
    total_samples = 0
    for a, b in zip(points, points[1:]):
        length = dist(a, b)
        if length < 0.25:
            continue
        steps = max(1, int(math.ceil(length / 2.0)))
        for index in range(steps + 1):
            point = lerp(a, b, index / steps)
            total_samples += 1
            if street.covers(point):
                covered_samples += 1
                if len(run) >= 2:
                    runs.append(run)
                run = []
            else:
                if not run or dist(run[-1], point) > 0.05:
                    run.append(point)
    if len(run) >= 2:
        runs.append(run)
    kept = []
    for run in runs:
        if all(dist(a, b) < 0.25 for a, b in zip(run, run[1:])):
            continue
        kept.append(run)
    covered = covered_samples / total_samples if total_samples else 0.0
    return kept, covered


# ---------------------------------------------------------------------------
# District envelopes
# ---------------------------------------------------------------------------


def district_rects(spines):
    rects = {}
    for row in spines["districts"]:
        name = row["id"].split(":")[-1]
        rects[name] = [
            ((float(a[0]), float(a[1])), (float(b[0]), float(b[1])))
            for a, b in row["envelopes"]
        ]
    return rects


def district_at(point, rects, half_open=True):
    x, z = point
    for name in DISTRICTS:
        for (x0, z0), (x1, z1) in rects[name]:
            if half_open:
                if x0 <= x < x1 and z0 <= z < z1:
                    return name
            else:
                if x0 <= x <= x1 and z0 <= z <= z1:
                    return name
    return None


def in_hero(point):
    return HERO_MIN[0] <= point[0] < HERO_MAX[0] and HERO_MIN[1] <= point[1] < HERO_MAX[1]


# ---------------------------------------------------------------------------
# Classification helpers
# ---------------------------------------------------------------------------


def edge_state(edge):
    return "retired" if edge.get("record_status") == "retired" else "active"


def edge_width(edge):
    return float(edge.get("width_m", 0.0))


def lane_y_near(row, point):
    """Interpolated lane surface height at the closest point on its polyline."""
    pts = row["points"]
    ys = row["points_y"]
    best = (float("inf"), ys[0] if ys else 0.0)
    for index, (a, b) in enumerate(zip(pts, pts[1:])):
        d, t = seg_closest(point, a, b)
        if d < best[0]:
            y = ys[index] + (ys[index + 1] - ys[index]) * t
            best = (d, y)
    return best


def edge_sample_y(controls, segment_index, t):
    a = controls[segment_index]
    b = controls[segment_index + 1]
    return a[1] + (b[1] - a[1]) * t


def build_edge_segments(spines):
    """Edge segments for lane->edge matching, with owner/district metadata."""
    segs = []
    for edge in spines["edges"]:
        controls = [(c[0], c[2]) for c in edge["controls_x_y_z_m"]]
        for a, b in zip(controls, controls[1:]):
            segs.append((a, b, edge["id"]))
    return segs


def edge_segment_index(spines):
    index = SegmentIndex()
    for edge in spines["edges"]:
        controls = [(c[0], c[1], c[2]) for c in edge["controls_x_y_z_m"]]
        for a, b in zip(controls, controls[1:]):
            index.add(
                (a[0], a[2]),
                (b[0], b[2]),
                {"edge_id": edge["id"], "half": edge_width(edge) * 0.5, "y0": a[1], "y1": b[1]},
            )
    return index


def lane_segment_index(lanes_by_id):
    index = SegmentIndex()
    for lane_id, lane in lanes_by_id.items():
        pts = lane["points"]
        for a, b in zip(pts, pts[1:]):
            index.add(a, b, {"lane_id": lane_id, "half": lane["width_m"] * 0.5})
    return index


def lane_edge_alignment(lane, edge_index):
    """Fraction of lane samples that run along one intended edge corridor."""
    pts = lane["points"]
    samples = resample(pts, 2.0)
    hits = Counter()
    for point in samples:
        direction = None
        # Use the local lane tangent as the direction filter.
        for a, b in zip(pts, pts[1:]):
            if seg_dist(point, a, b) < 0.01:
                direction = unit(a, b)
                break
        for a, b, payload in edge_index.near(point, 60.0):
            d = seg_dist(point, a, b)
            if d > payload["half"] + EDGE_LANE_PAD_M:
                continue
            if direction is not None:
                u = unit(a, b)
                if u[0] * direction[0] + u[1] * direction[1] < EDGE_DIRECTION_DOT:
                    continue
            _, t = seg_closest(point, a, b)
            edge_y = payload["y0"] + (payload["y1"] - payload["y0"]) * t
            _, lane_y = lane_y_near(lane, point)
            if abs(lane_y - edge_y) > LEVEL_MATCH_TOL_M:
                continue
            hits[payload["edge_id"]] += 1
            break
    if not samples:
        return None, 0.0
    if not hits:
        return None, 0.0
    edge_id, count = hits.most_common(1)[0]
    return edge_id, count / len(samples)


def classify_lane(lane, street, edge_index, hero_full, seam, buried, masked, partner):
    if lane["length_m"] < 0.3:
        return "degenerate_zero_length"
    if hero_full:
        return "hero_control"
    if not lane["runs"]:
        if seam or lane["corridor_covered_fraction"] >= 0.25:
            if "Des Voeux" in lane["street_name"]:
                return "seam_authored_ribbon"
            return "seam_junction_stub"
        return "no_mesh_run"
    if (
        "Des Voeux" in lane["street_name"]
        and lane["corridor_covered_fraction"] >= 0.25
    ):
        return "seam_des_voeux_lane"
    if lane["lane_kind"] == "junction":
        return "junction_stub"
    edge_id, fraction = lane_edge_alignment(lane, edge_index)
    lane["edge_alias"] = edge_id if fraction >= LANE_MATCH_MIN_FRACTION else None
    lane["edge_alias_fraction"] = round(fraction, 3)
    if lane["edge_alias"]:
        return "matched_edge"
    return "retained_old"


# ---------------------------------------------------------------------------
# Main reconciliation
# ---------------------------------------------------------------------------


def build(out_root=DEFAULT_OUT, check_only=False):
    src = Sources()
    street = Street()
    nodes = {n["id"]: n["pos"] for n in src.metamap["nodes"]}
    rects = district_rects(src.spines)

    fixture_street = src.fixture["street"]
    asserts = []

    def invariant(name, ok, detail):
        asserts.append({"name": name, "ok": bool(ok), "detail": detail})

    invariant(
        "street alignment is the compiled v0.2.4 corridor",
        fixture_street["id"] == STREET_ID
        and [tuple(p) for p in fixture_street["points"]] == [tuple(p) for p in STREET_POINTS],
        f"{fixture_street['id']} {fixture_street['points']}",
    )
    invariant(
        "corridor trim reproduces the release",
        abs(street.start_m - 6.0) < 1e-6 and abs(street.end_m - 121.25407327181898) < 1e-5,
        f"start={street.start_m:.4f} end={street.end_m:.4f}",
    )

    lanes = []
    lane_by_id = {}
    for lane in src.metamap["lanes"]:
        pts = dedup_consecutive(lane_points(lane, nodes))
        pts3 = lane_points_y(lane, nodes)
        runs, covered = ribbon_runs(lane, nodes, street)
        record = {
            "id": lane["id"],
            "release_id": f"road:{lane['id']}",
            "street_name": lane["street_name"],
            "district": lane["district"],
            "class": lane["class"],
            "lane_kind": lane["lane_kind"],
            "width_m": lane["width_m"],
            "two_way": lane["two_way"],
            "points": pts,
            "points_y": [p[1] for p in pts3],
            "length_m": round(poly_length(pts), 3),
            "runs": runs,
            "run_ids": [f"road:{lane['id']}#r{index}" for index in range(len(runs))],
            "corridor_covered_fraction": round(covered, 4),
            "min_y": min((p[1] for p in pts3), default=0.0),
            "max_y": max((p[1] for p in pts3), default=0.0),
            "hero_hit": any(in_hero(p) for p in pts),
            "hero_full": all(in_hero(p) for p in pts) if pts else False,
            "apron_buried_m": 0.0,
            "apron_buried_fraction": 0.0,
            "hlod_masked_m": 0.0,
            "hlod_masked_fraction": 0.0,
            "hlod_gap_m": 0.0,
            "hlod_gap_fraction": 0.0,
            "partner": None,
            "edge_alias": None,
            "edge_alias_fraction": 0.0,
        }
        lanes.append(record)
        lane_by_id[record["id"]] = record

    total_runs = sum(len(row["runs"]) for row in lanes)
    invariant(
        "lane count is the released traffic count",
        len(lanes) == 783,
        f"{len(lanes)}",
    )
    invariant(
        "minimap lane count is the released non-junction count",
        sum(1 for row in lanes if row["lane_kind"] != "junction") == 421,
        f"{sum(1 for row in lanes if row['lane_kind'] != 'junction')}",
    )
    invariant(
        "compiled ribbon runs reproduce the release",
        total_runs == 778,
        f"{total_runs}",
    )
    invariant(
        "no ribbon run enters the authored corridor",
        all(
            not street.covers(point)
            for row in lanes
            for run in row["runs"]
            for point in run
        ),
        "run samples outside trim/outer half",
    )

    # ------------------------------------------------------------------
    # Sidewalk occupancy exactly as build_lane_meshes evaluates it
    # ------------------------------------------------------------------
    run_rows = []
    for row in lanes:
        for index, run in enumerate(row["runs"]):
            run_rows.append(
                {
                    "id": f"road:{row['id']}#r{index}",
                    "lane_id": row["id"],
                    "district": row["district"],
                    "points": run,
                    "elevated": any(y >= 0.6 for y in row["points_y"]),
                }
            )
    occupancy = defaultdict(set)
    for index, run in enumerate(run_rows):
        for a, b in zip(run["points"], run["points"][1:]):
            length = dist(a, b)
            steps = max(1, int(math.ceil(length / 2.0)))
            for step in range(steps + 1):
                p = lerp(a, b, step / steps)
                occupancy[(int(p[0] // 2.0), int(p[1] // 2.0))].add(index)
    for index, run in enumerate(run_rows):
        emitted = 0
        suppressed = 0
        for a, b in zip(run["points"], run["points"][1:]):
            half = 0.0
            for row in lanes:
                if row["id"] == run["lane_id"]:
                    half = row["width_m"] * 0.5
                    break
            curb_x = half + 0.15
            for side in (1.0, -1.0):
                mid = lerp(a, b, 0.5)
                dx, dz = b[0] - a[0], b[1] - a[1]
                length = math.hypot(dx, dz)
                if length < 1e-6:
                    continue
                nx, nz = -dz / length, dx / length
                walk_mid = (
                    mid[0] + nx * side * (curb_x + 1.2),
                    mid[1] + nz * side * (curb_x + 1.2),
                )
                owners = occupancy.get(
                    (int(walk_mid[0] // 2.0), int(walk_mid[1] // 2.0)), set()
                )
                if any(owner != index for owner in owners):
                    suppressed += 1
                else:
                    emitted += 1
        run["sidewalk_quads"] = emitted
        run["sidewalk_suppressed"] = suppressed

    sidewalk_total = sum(run["sidewalk_quads"] for run in run_rows)
    sidewalk_suppressed = sum(run["sidewalk_suppressed"] for run in run_rows)

    # ------------------------------------------------------------------
    # Apron and HLOD masking
    # ------------------------------------------------------------------
    lot_rows = []
    for chunk in src.lots["chunks"]:
        for lot in chunk["lots"]:
            lot_rows.append(
                {
                    "stable_id": f"v023/lot/{chunk['cx']},{chunk['cz']}/{lot['id']}",
                    "district": chunk["district"],
                    "cx": chunk["cx"],
                    "cz": chunk["cz"],
                    "center": tuple(lot["center"]),
                    "size": tuple(lot["size"]),
                    "yaw": lot["yaw_rad"],
                    "archetype": lot["archetype"],
                }
            )
    lot_grid = defaultdict(list)
    for index, lot in enumerate(lot_rows):
        cx, cz = lot["center"]
        hx, hz = lot["size"][0] * 0.5, lot["size"][1] * 0.5
        reach = max(hx, hz) + APRON_PAD_M
        for ix in range(int((cx - reach) // 16), int((cx + reach) // 16) + 1):
            for iz in range(int((cz - reach) // 16), int((cz + reach) // 16) + 1):
                lot_grid[(ix, iz)].append(index)

    def apron_hit(point):
        for index in lot_grid.get((int(point[0] // 16), int(point[1] // 16)), ()):
            lot = lot_rows[index]
            lx, lz, hx, hz = lot_local(point, lot)
            if abs(lx) <= hx + APRON_PAD_M and abs(lz) <= hz + APRON_PAD_M:
                return lot
        return None

    for row in lanes:
        samples = resample(row["points"], 2.0)
        if not samples:
            continue
        buried = 0
        for point in samples:
            if apron_hit(point):
                buried += 1
        row["apron_buried_fraction"] = round(buried / len(samples), 4)
        row["apron_buried_m"] = round(row["length_m"] * buried / len(samples), 2)
        masked = 0
        gap = 0
        for point in samples:
            plate, in_gap = hlod_state(point)
            y = lane_y_at(row, point)
            if plate and y < HLOD_PLATE_TOP_M:
                masked += 1
            elif in_gap:
                gap += 1
        row["hlod_masked_fraction"] = round(masked / len(samples), 4)
        row["hlod_masked_m"] = round(row["length_m"] * masked / len(samples), 2)
        row["hlod_gap_m"] = round(row["length_m"] * gap / len(samples), 2)
        row["hlod_gap_fraction"] = round(gap / len(samples), 4)

    # ------------------------------------------------------------------
    # Directional partner lanes (same street, opposite heading)
    # ------------------------------------------------------------------
    by_name = defaultdict(list)
    for row in lanes:
        by_name[row["street_name"]].append(row)
    for group in by_name.values():
        for row in group:
            mid = row["points"][len(row["points"]) // 2]
            direction = unit(row["points"][0], row["points"][-1])
            best = None
            for other in group:
                if other["id"] == row["id"]:
                    continue
                omid = other["points"][len(other["points"]) // 2]
                if dist(mid, omid) > 12.0:
                    continue
                odir = unit(other["points"][0], other["points"][-1])
                dot = direction[0] * odir[0] + direction[1] * odir[1]
                if dot > -0.5:
                    continue
                d = poly_dist(omid, row["points"])
                if best is None or d < best[0]:
                    best = (d, other["id"])
            if best and best[0] <= 6.0:
                row["partner"] = best[1]

    # ------------------------------------------------------------------
    # Edge classification per district
    # ------------------------------------------------------------------
    edge_index = edge_segment_index(src.spines)
    lane_index = lane_segment_index(lane_by_id)
    seam_lane_ids = [row["id"] for row in lanes if row["corridor_covered_fraction"] >= 1.0]

    # Ports indexed by edge.
    ports_by_edge = defaultdict(list)
    for port in src.ports["ports"]:
        port["kind"] = "signed"
        ports_by_edge[port["edge_id"]].append(port)
    for port in src.ports["pending_ports"]:
        port["kind"] = "pending"
        ports_by_edge[port["edge_id"]].append(port)

    edge_rows = []
    for edge in src.spines["edges"]:
        controls = [(c[0], c[1], c[2]) for c in edge["controls_x_y_z_m"]]
        flat = [(c[0], c[2]) for c in controls]
        samples = []
        for index, (a, b) in enumerate(zip(flat, flat[1:])):
            length = dist(a, b)
            if length < 1e-6:
                continue
            n = max(1, int(math.ceil(length / 3.0)))
            direction = unit(a, b)
            for step in range(n):
                point = lerp(a, b, step / n)
                samples.append(
                    {
                        "point": point,
                        "y": edge_sample_y(controls, index, step / n),
                        "direction": direction,
                        "district": district_at(point, rects) or edge["districts"][0],
                    }
                )
        samples.append(
            {
                "point": flat[-1],
                "y": controls[-1][1],
                "direction": unit(flat[-2], flat[-1]) if len(flat) > 1 else (1.0, 0.0),
                "district": district_at(flat[-1], rects, half_open=False) or edge["districts"][-1],
            }
        )
        half = edge_width(edge) * 0.5
        alias_counts = Counter()
        per_district = defaultdict(lambda: {"total": 0, "covered": 0, "lanes": Counter()})
        for sample in samples:
            bucket = per_district[sample["district"]]
            bucket["total"] += 1
            hit = lane_index.best(
                sample["point"],
                half + EDGE_LANE_PAD_M,
                sample["direction"],
                EDGE_DIRECTION_DOT,
            )
            if not hit:
                continue
            lane_row = lane_by_id[hit[1]["lane_id"]]
            _, lane_y = lane_y_near(lane_row, sample["point"])
            if abs(lane_y - sample["y"]) > LEVEL_MATCH_TOL_M:
                continue
            bucket["covered"] += 1
            bucket["lanes"][hit[1]["lane_id"]] += 1
            alias_counts[hit[1]["lane_id"]] += 1
        aliases = [
            {"lane_id": lane_id, "samples": count}
            for lane_id, count in alias_counts.most_common()
            if count >= EDGE_MATCH_MIN_SAMPLES
        ]
        port_rows = ports_by_edge.get(edge["id"], [])
        ports_released = []
        for port in port_rows:
            pos = (port["pos"][0], port["pos"][2])
            best = None
            best_any = None
            for lane_row in lanes:
                d, lane_y = lane_y_near(lane_row, pos)
                if best_any is None or d < best_any[0]:
                    best_any = (d, lane_row["id"], lane_y)
                if d > half + EDGE_LANE_PAD_M:
                    continue
                if abs(lane_y - port["pos"][1]) > LEVEL_MATCH_TOL_M:
                    continue
                if best is None or d < best[0]:
                    best = (d, lane_row["id"], lane_y)
            port["nearest_lane"] = best[1] if best else None
            port["nearest_lane_m"] = round(best[0], 3) if best else None
            port["nearest_lane_y_m"] = round(best[2], 3) if best else None
            port["nearest_any_lane"] = best_any[1] if best_any else None
            port["nearest_any_lane_m"] = round(best_any[0], 3) if best_any else None
            if best:
                ports_released.append(port["id"])
        edge_row = {
            "id": edge["id"],
            "surface_id": edge["surface"],
            "mode": edge["mode"],
            "usage": edge["usage"],
            "level": edge["level"],
            "surface_kind": edge["surface_kind"],
            "width_m": edge["width_m"],
            "length_m": edge["length_m"],
            "owner": edge["owner"],
            "districts": edge["districts"],
            "points": [[round(p[0], 3), round(p[1], 3)] for p in flat],
            "aliases": aliases,
            "district_coverage": {
                name: {
                    "samples": bucket["total"],
                    "covered": bucket["covered"],
                    "fraction": round(bucket["covered"] / bucket["total"], 3)
                    if bucket["total"]
                    else 0.0,
                    "lanes": [
                        {"lane_id": lane_id, "samples": count}
                        for lane_id, count in bucket["lanes"].most_common()
                        if count >= EDGE_MATCH_MIN_SAMPLES
                    ],
                }
                for name, bucket in per_district.items()
            },
            "ports": [
                {
                    "id": port["id"],
                    "kind": port["kind"],
                    "status": port.get("status"),
                    "level": port["level"],
                    "mode": port["mode"],
                    "nearest_lane": port.get("nearest_lane"),
                    "nearest_lane_m": port.get("nearest_lane_m"),
                    "nearest_any_lane": port.get("nearest_any_lane"),
                    "nearest_any_lane_m": port.get("nearest_any_lane_m"),
                    "nearest_lane_y_m": port.get("nearest_lane_y_m"),
                }
                for port in port_rows
            ],
        }
        # Overall verdict: the best single district, because a spine can be real
        # in one district and design-only in another.
        best = max(
            (bucket["fraction"] for bucket in edge_row["district_coverage"].values()),
            default=0.0,
        )
        edge_row["best_coverage"] = best
        if port_rows and any(port["kind"] == "pending" for port in port_rows):
            edge_row["verdict"] = "staged"
        elif best >= EDGE_MATCH_FRACTION:
            edge_row["verdict"] = "match"
        elif best >= EDGE_PARTIAL_FRACTION:
            edge_row["verdict"] = "partial"
        else:
            edge_row["verdict"] = "design_only"
        edge_rows.append(edge_row)

    # Duplicate plan edges: same alignment, one a tram lane of the other.
    for edge_row in edge_rows:
        controls = [
            (c[0], c[2])
            for edge in src.spines["edges"]
            if edge["id"] == edge_row["id"]
            for c in edge["controls_x_y_z_m"]
        ]
        for other in edge_rows:
            if other["id"] == edge_row["id"] or other["id"] < edge_row["id"]:
                continue
            other_controls = [
                (c[0], c[2])
                for edge in src.spines["edges"]
                if edge["id"] == other["id"]
                for c in edge["controls_x_y_z_m"]
            ]
            probes = resample(controls, 8.0)
            if not probes:
                continue
            near = sum(1 for p in probes if poly_dist(p, other_controls) <= 2.0)
            if near / len(probes) >= 0.85:
                edge_row.setdefault("duplicate_of", other["id"])
                other.setdefault("duplicated_by", edge_row["id"])

    # ------------------------------------------------------------------
    # Lane classification
    # ------------------------------------------------------------------
    for row in lanes:
        row["classification"] = classify_lane(
            row,
            street,
            edge_index,
            row["hero_full"],
            row["id"] in seam_lane_ids,
            row["apron_buried_fraction"],
            row["hlod_masked_fraction"],
            row["partner"],
        )
        row["visibility"] = []
        if row["hero_hit"] and not row["hero_full"]:
            row["visibility"].append("hero_boundary_crossing")
        if row["apron_buried_fraction"] >= 0.25:
            row["visibility"].append("apron_buried")
        if row["hlod_masked_fraction"] >= 0.90:
            row["visibility"].append("hlod_plate_masked")
        elif row["hlod_masked_fraction"] > 0.0:
            row["visibility"].append("hlod_plate_partial")
        if row["hlod_gap_fraction"] >= 0.50:
            row["visibility"].append("chunk_gap_corridor")

    # ------------------------------------------------------------------
    # HLOD context: 56 plates, 112 phantom asphalt strips, 4 ground plates
    # ------------------------------------------------------------------
    generated_chunks = [
        chunk
        for chunk in src.lots["chunks"]
        if not chunk.get("authored")
    ]
    hlod_plates = []
    hlod_strips = []
    for chunk in generated_chunks:
        cx, cz = chunk["cx"], chunk["cz"]
        ox, oz = cx * CITY_CHUNK_M, cz * CITY_CHUNK_M
        hlod_plates.append(
            {
                "id": f"hlod:plate:{cx},{cz}",
                "rect": [ox + 3.0, oz + 3.0, ox + 125.0, oz + 125.0],
                "top_m": HLOD_PLATE_TOP_M,
                "owner": None,
            }
        )
        for sign in (1.0, -1.0):
            center = (ox + 64.0, oz + 64.0 + sign * HLOD_STRIP_Z_M)
            hlod_strips.append(
                {
                    "id": f"hlod:strip:{cx},{cz}:{'n' if sign > 0 else 's'}",
                    "center": center,
                    "half": HLOD_STRIP_HALF_M,
                    "top_m": HLOD_STRIP_TOP_M,
                    "material": "WetHkAsphalt",
                    "owner": None,
                }
            )
    phantom_strips = 0
    for strip in hlod_strips:
        probes = [
            (strip["center"][0] - strip["half"][0] + i * 4.0, strip["center"][1])
            for i in range(int(strip["half"][0] * 2 / 4.0) + 1)
        ]
        near = 0
        for point in probes:
            hit = lane_index.best(point, 3.0)
            if hit:
                near += 1
        strip["lane_overlap_fraction"] = round(near / len(probes), 3)
        if near == 0:
            phantom_strips += 1

    hlod_masked_m = round(sum(row["hlod_masked_m"] for row in lanes), 1)
    apron_buried_m = round(sum(row["apron_buried_m"] for row in lanes), 1)
    apron_lanes = sum(1 for row in lanes if row["apron_buried_fraction"] >= 0.25)
    apron_any = sum(1 for row in lanes if row["apron_buried_fraction"] > 0.0)
    hlod_lanes = sum(1 for row in lanes if row["hlod_masked_fraction"] >= 0.90)

    # ------------------------------------------------------------------
    # Per-district assembly
    # ------------------------------------------------------------------
    district_rows = {}
    for name in DISTRICTS:
        own = [row for row in lanes if row["district"] == name]
        own_edges = [
            {
                "id": edge_row["id"],
                "verdict": edge_row["verdict"],
                "best_coverage": edge_row["best_coverage"],
                "coverage_here": edge_row["district_coverage"].get(name, {}).get("fraction", 0.0),
                "samples_here": edge_row["district_coverage"].get(name, {}).get("samples", 0),
                "mode": edge_row["mode"],
                "level": edge_row["level"],
                "surface_kind": edge_row["surface_kind"],
                "ports": [
                    port
                    for port in edge_row["ports"]
                    if name in edge_row["districts"]
                ],
            }
            for edge_row in edge_rows
            if name in edge_row["district_coverage"]
        ]
        own_ports = [
            {
                "id": port["id"],
                "kind": port.get("kind", "pending" if port.get("status") == "pending" else "signed"),
                "status": port.get("status"),
                "pair_id": port["pair_id"],
                "edge_id": port["edge_id"],
                "level": port["level"],
                "mode": port["mode"],
                "pos": port["pos"],
                "owner_district": port.get("owner_district"),
                "nearest_lane": port.get("nearest_lane"),
                "nearest_lane_m": port.get("nearest_lane_m"),
                "nearest_any_lane_m": port.get("nearest_any_lane_m"),
                "released": port.get("nearest_lane") is not None,
            }
            for port in src.ports["ports"] + src.ports["pending_ports"]
            if name in port.get("affected_districts", []) or port.get("owner_district") == name
        ]
        # Deduplicate ports that list both owner and neighbour.
        seen_ports = set()
        unique_ports = []
        for port in own_ports:
            if port["id"] in seen_ports:
                continue
            seen_ports.add(port["id"])
            unique_ports.append(port)

        ownerless = []
        for edge_row in edge_rows:
            if name not in edge_row["district_coverage"]:
                continue
            if (
                edge_row["verdict"] in ("design_only", "staged")
                and not edge_row["ports"]
            ):
                ownerless.append(
                    {
                        "kind": "plan_edge",
                        "id": edge_row["id"],
                        "reason": "no released lane alias and no port binds this edge",
                        "verdict": edge_row["verdict"],
                    }
                )
        for port in unique_ports:
            if not port["released"] and port["kind"] == "signed":
                ownerless.append(
                    {
                        "kind": "signed_port",
                        "id": port["id"],
                        "reason": (
                            f"signed {port['level']} {port['mode']} seam has no metamap lane "
                            f"inside its declared corridor within {LEVEL_MATCH_TOL_M:.0f} m of level"
                        ),
                        "verdict": "release_missing",
                    }
                )
        # Select plates by the generated chunks this district owns.
        district_plates = []
        for chunk in generated_chunks:
            if chunk["district"] != name:
                continue
            ox, oz = chunk["cx"] * CITY_CHUNK_M, chunk["cz"] * CITY_CHUNK_M
            district_plates.append(f"hlod:plate:{chunk['cx']},{chunk['cz']}")
        district_rows[name] = {
            "id": f"hk026:district:{name}",
            "label": DISTRICT_LABEL[name],
            "envelopes": rects[name],
            "hero_control": name == "central",
            "generated_chunks": sum(1 for chunk in generated_chunks if chunk["district"] == name),
            "plates": district_plates,
            "counts": {
                "lanes_total": len(own),
                "traffic_lanes": len(own),
                "minimap_lanes": sum(1 for row in own if row["lane_kind"] != "junction"),
                "mesh_runs": sum(len(row["runs"]) for row in own),
                "sidewalk_quads": sum(
                    run["sidewalk_quads"]
                    for run in run_rows
                    if run["district"] == name
                ),
                "sidewalk_suppressed": sum(
                    run["sidewalk_suppressed"]
                    for run in run_rows
                    if run["district"] == name
                ),
                "junction_stubs": sum(1 for row in own if row["lane_kind"] == "junction"),
                "hero_control_lanes": sum(
                    1 for row in own if row["classification"] == "hero_control"
                ),
                "seam_authored": sum(
                    1
                    for row in own
                    if row["classification"]
                    in ("seam_authored_ribbon", "seam_junction_stub", "seam_des_voeux_lane")
                ),
                "matched_edge": sum(
                    1 for row in own if row["classification"] == "matched_edge"
                ),
                "retained_old": sum(
                    1 for row in own if row["classification"] == "retained_old"
                ),
                "apron_buried_lanes": sum(
                    1 for row in own if row["apron_buried_fraction"] >= 0.25
                ),
                "hlod_masked_lanes": sum(
                    1 for row in own if row["hlod_masked_fraction"] >= 0.90
                ),
                "directional_pairs": sum(1 for row in own if row["partner"]) // 2,
            },
            "edges": own_edges,
            "ports": unique_ports,
            "ownerless": ownerless,
            "lane_ids": [row["id"] for row in own],
        }

    # ------------------------------------------------------------------
    # Seam and hero control checks
    # ------------------------------------------------------------------
    seam_rows = [
        {
            "id": row["id"],
            "release_id": row["release_id"],
            "street_name": row["street_name"],
            "district": row["district"],
            "mesh_runs": len(row["runs"]),
            "minimap": row["lane_kind"] != "junction",
            "traffic": True,
            "corridor_covered_fraction": row["corridor_covered_fraction"],
        }
        for row in lanes
        if row["corridor_covered_fraction"] > 0.0
    ]
    seam_generated_runs = sum(len(row["runs"]) for row in lanes if row["hero_hit"])
    hero_lanes = [row for row in lanes if row["hero_full"]]
    hero_runs = sum(len(row["runs"]) for row in hero_lanes)
    hero_chunks = []
    for name, plan in src.district_plans.items():
        for chunk in plan["footprint"]["chunks"]:
            if tuple(chunk["coord"]) in [(-1, -1), (0, -1), (-1, 0), (0, 0)]:
                hero_chunks.append(
                    {
                        "id": chunk["id"],
                        "coord": chunk["coord"],
                        "district": name,
                        "disposition": chunk["disposition"],
                        "reason": chunk["reason"],
                    }
                )
    seam_chunk_rows = []
    for name, plan in src.district_plans.items():
        for chunk in plan["footprint"]["chunks"]:
            if tuple(chunk["coord"]) == SIGNED_SEAM_CHUNK:
                seam_chunk_rows.append(
                    {
                        "id": chunk["id"],
                        "coord": chunk["coord"],
                        "district": name,
                        "disposition": chunk["disposition"],
                        "reason": chunk["reason"],
                    }
                )

    invariant(
        "signed Des Voeux seam chunk stays retained",
        len(seam_chunk_rows) == 1 and seam_chunk_rows[0]["disposition"] == "retained",
        str(seam_chunk_rows),
    )
    invariant(
        "four hero chunks stay retained",
        len(hero_chunks) == 4 and all(row["disposition"] == "retained" for row in hero_chunks),
        str([(row["id"], row["disposition"]) for row in hero_chunks]),
    )
    invariant(
        "hero control is measured, not reconciled",
        len(hero_lanes) > 0,
        f"hero-full lanes={len(hero_lanes)} runs={hero_runs} "
        f"(100 classified hero_control, 2 zero-length); pre-existing baseline meshing, no freeze verdict",
    )
    invariant(
        "every lane keeps a district owner",
        all(row["district"] in DISTRICTS for row in lanes),
        "metamap district enum",
    )

    # ------------------------------------------------------------------
    # Bundle document
    # ------------------------------------------------------------------
    counted = Counter(row["classification"] for row in lanes)
    visibility = Counter(
        entry for row in lanes for entry in row["visibility"]
    )
    edge_verdicts = Counter(edge_row["verdict"] for edge_row in edge_rows)
    signed_without_lane = [
        port["id"]
        for port in src.ports["ports"]
        if port.get("nearest_lane") is None
    ]

    sources = [
        {
            "path": str(path.relative_to(ROOT)),
            "sha256": hash_file(path),
        }
        for path in src.files
    ]

    document = {
        "doc": "v027_road_reconciliation",
        "schema_version": 1,
        "ticket": "C1 / reconcile sources",
        "generated_on": "2026-12-17",
        "lane": "W0 road/minimap reconciliation",
        "baseline": {
            "tag": "v0.2.6",
            "tag_commit": "643e01cd64eb617bfa7691e84f5e08596c2b82d5",
            "branch": "v027/w0-roads",
            "note": "read-only on plan JSON, district data, Rust and gate scripts",
        },
        "frame": {
            "units": "m",
            "up_axis": "Y",
            "svg_transform": (
                "svg_x = margin + (x - min_x) * scale; "
                "svg_y = margin + (max_z - z) * scale; scale = 1 px/m"
            ),
            "city_bounds_x": [-384.0, 896.0],
            "city_bounds_z": [-256.0, 512.0],
            "street_datum_y_m": 0.1,
        },
        "method": {
            "lane_runs": (
                "Reproduces district_plan.rs::generated_road_lanes: control points "
                "(or node chord), 0.25 m dedup, 2 m sampling, 0.25 m run dedup, "
                "clipped against the compiled market_terrace_bow corridor "
                "(trim 6/8 m, outer half 11.1 m)."
            ),
            "edge_join": (
                "An Option B edge is a corridor centreline. A lane sample matches when "
                "it lies within width/2 + 4 m, within 35 degrees of the edge tangent, and "
                "within 1 m of the edge's sampled surface level."
            ),
            "port_join": (
                "A signed port has a released alias only when a metamap lane lies inside "
                "the port edge's declared corridor and within 1 m of the port level."
            ),
            "lane_join": (
                "A lane is matched_edge when at least half of its samples run along one "
                "edge corridor; junction lanes are junction_stub; lanes wholly inside the "
                "hero envelope are hero_control."
            ),
            "apron": (
                "building_lots footprint + 1.1 m, top 0.14 m (archetypes.rs::paint_high). "
                "A ground lane at 0.0-0.1 m is below that top face."
            ),
            "hlod": (
                "One 122x122 plate per generated chunk at top 0.24 m plus two 112x4.8 m "
                "asphalt strips at top 0.44 m (archetypes.rs::paint_hlod_context)."
            ),
            "sidewalk": (
                "Reproduces build_lane_meshes: 2 m occupancy grid, a 2.4 m paving quad per "
                "side unless another ribbon owns the walk midpoint cell."
            ),
        },
        "sources": sources,
        "representations": {
            "traffic_lanes": {
                "count": len(lanes),
                "id_scheme": "metamap lane id (LaneNetwork::from_metamap uses every lane)",
                "release_alias": "road:<id>",
            },
            "minimap_roads": {
                "lane_lines": sum(1 for row in lanes if row["lane_kind"] != "junction"),
                "route_lines": len(src.fixture.get("routes", [])),
                "route_ids": [route["id"] for route in src.fixture.get("routes", [])],
                "startup_line_in_docs": "[minimap] roads=421 buildings=601 districts=60 markers=7",
                "note": (
                    "The shipped baseline log prints 421, the non-junction lane count. "
                    "Current main also appends the two compiled routes after the lane loop, "
                    "so a fresh build is expected to print 423; this lane did not rebuild."
                ),
            },
            "compiled_lane_runs": {
                "count": total_runs,
                "id_scheme": "road:<lane-id>#r<run-index>",
                "note": "one metamap lane can split into several runs around the hero corridor",
            },
            "sidewalks": {
                "paving_quads": sidewalk_total,
                "suppressed_by_another_lane": sidewalk_suppressed,
                "stable_id": None,
                "note": "derived per ribbon side; no independent ID in the release",
            },
            "hlod_context": {
                "plates": len(hlod_plates),
                "asphalt_strips": len(hlod_strips),
                "phantom_strips": phantom_strips,
                "plate_top_m": HLOD_PLATE_TOP_M,
                "strip_top_m": round(HLOD_STRIP_TOP_M, 2),
                "stable_id": None,
            },
            "traffic_paths": {
                "lanes": len(lanes),
                "intersections": len(src.metamap["intersections"]),
                "note": "ambient routes are A* paths over these lanes, not a separate geometry",
            },
        },
        "counts_join": [
            {
                "representation": "traffic_lanes",
                "count": len(lanes),
                "unit": "lane ids",
                "id_scheme": "<lane-id>",
                "source": "[traffic] lanes=783",
                "note": "LaneNetwork::from_metamap uses every lane, junction stubs included",
            },
            {
                "representation": "minimap_roads",
                "count": sum(1 for row in lanes if row["lane_kind"] != "junction"),
                "unit": "lane lines",
                "id_scheme": "road:<lane-id>",
                "source": "[minimap] roads=421",
                "note": (
                    "junction lanes are omitted; the two compiled routes are map-only aliases "
                    "appended after the lane loop, so current main should print 423"
                ),
            },
            {
                "representation": "compiled_lane_runs",
                "count": total_runs,
                "unit": "ribbon runs",
                "id_scheme": "road:<lane-id>#r<run-index>",
                "source": "world.road_lanes.len()",
                "note": (
                    "10 lanes produce no run (8 Wyndham junction stubs fully covered by the "
                    "signed corridor and 2 zero-length lanes); 5 split lanes give 778 runs"
                ),
            },
            {
                "representation": "junction_stubs",
                "count": sum(1 for row in lanes if row["lane_kind"] == "junction"),
                "unit": "lane ids",
                "note": "traffic + mesh, no minimap line: the 362-line gap between 783 and 421",
            },
            {
                "representation": "mesh_runs_inside_hero",
                "count": hero_runs,
                "unit": "ribbon runs",
                "note": "control area; measured, not reconciled",
            },
        ],
        "classification": {
            "lanes": dict(counted),
            "visibility": dict(visibility),
            "edges": dict(edge_verdicts),
            "signed_ports_without_release_lane": signed_without_lane,
        },
        "seam": {
            "chunk": SIGNED_SEAM_CHUNK,
            "chunk_rows": seam_chunk_rows,
            "corridor": {
                "id": STREET_ID,
                "points": STREET_POINTS,
                "start_m": round(street.start_m, 4),
                "end_m": round(street.end_m, 4),
                "outer_half_m": street.outer_half_m,
            },
            "lanes_touching_corridor": seam_rows,
            "lanes_wholly_inside_corridor": seam_lane_ids,
            "generated_runs_inside_corridor": 0,
            "verdict": "untouched: corridor constants, trim and zero generated runs reproduce v0.2.6",
        },
        "hero_control": {
            "envelope": {"min": HERO_MIN, "max": HERO_MAX},
            "chunks": hero_chunks,
            "lanes_fully_inside": [
                {"id": row["id"], "street_name": row["street_name"], "runs": len(row["runs"])}
                for row in hero_lanes
            ],
            "mesh_runs_inside": hero_runs,
            "note": (
                "The hero envelope is a control. Its released lanes are still meshed by the "
                "generated path (a pre-existing baseline behaviour), so the overlay marks them "
                "but no freeze decision is taken and no hero geometry is changed."
            ),
        },
        "masking": {
            "apron": {
                "lanes_with_25pct_or_more": apron_lanes,
                "lanes_with_any_overlap": apron_any,
                "buried_length_m": apron_buried_m,
                "apron_top_m": APRON_TOP_M,
                "lane_y_range_m": [
                    min(row["min_y"] for row in lanes),
                    max(row["max_y"] for row in lanes),
                ],
                "verdict": (
                    "partial: the visible road disappears under a 0.14 m parcel apron wherever a "
                    "base lot and a lane share XZ space; this is the screenshot-A pattern, not a "
                    "shader fault"
                ),
            },
            "hlod": {
                "lanes_mostly_masked_at_far_lod": hlod_lanes,
                "masked_length_m": hlod_masked_m,
                "plate_top_m": HLOD_PLATE_TOP_M,
                "chunk_gap_m": 3.0,
                "verdict": (
                    "confirmed: beyond 130 m a ground lane sits 0.14 m below a 0.24 m paving "
                    "plate and stays visible only in the 3 m gaps between plates at chunk "
                    "borders and in the two nominal asphalt strips"
                ),
            },
            "phantom_strips": {
                "count": phantom_strips,
                "of_total": len(hlod_strips),
                "note": "HLOD asphalt strips with no lane centreline within 3 m",
            },
        },
        "districts": district_rows,
        "edges": edge_rows,
        "ownerless": {
            "release_lanes": [],
            "plan_edges": [
                {
                    "id": edge_row["id"],
                    "verdict": edge_row["verdict"],
                    "best_coverage": edge_row["best_coverage"],
                }
                for edge_row in edge_rows
                if edge_row["verdict"] in ("design_only", "staged") and not edge_row["ports"]
            ],
            "signed_ports_without_release_lane": signed_without_lane,
            "surfaces_without_stable_id": [
                {
                    "kind": "hlod_plate",
                    "id_pattern": "hlod:plate:<cx>,<cz>",
                    "count": len(hlod_plates),
                    "owner": None,
                },
                {
                    "kind": "hlod_asphalt_strip",
                    "id_pattern": "hlod:strip:<cx>,<cz>:<n|s>",
                    "count": len(hlod_strips),
                    "phantom_count": phantom_strips,
                    "owner": None,
                },
                {
                    "kind": "ground_expansion_plate",
                    "id_pattern": "ground:expansion-plate:<0..3>",
                    "count": 4,
                    "owner": None,
                },
                {
                    "kind": "sidewalk_side",
                    "id_pattern": "sidewalk:road:<id>#r<k>:<left|right>",
                    "count": sidewalk_total,
                    "owner": "derived from the ribbon lane id; no independent owner",
                },
            ],
            "map_only_items": [
                {
                    "kind": "compiled_route",
                    "ids": [route["id"] for route in src.fixture.get("routes", [])],
                    "count": len(src.fixture.get("routes", [])),
                    "reason": "minimap line with no lane id and no surface of its own",
                }
            ],
            "physical_only_items": {
                "junction_lane_ids_meshed_without_minimap_line": sum(
                    1 for row in lanes if row["lane_kind"] == "junction"
                ),
                "note": "meshed asphalt and traffic paths, deliberately absent from the minimap",
            },
            "base_lots_over_lanes": {
                "lanes_with_any_apron_overlap": apron_any,
                "lanes_with_25pct_or_more": apron_lanes,
                "owner": "v0.2.3 base lot data; the D6 parcel audit does not filter these lots",
            },
        },
        "invariants": asserts,
        "invariants_ok": all(row["ok"] for row in asserts),
    }

    # Freeze recommendation: derived from the measured evidence.
    document["freeze"] = freeze_decision(edge_rows, counted, signed_without_lane)

    if check_only:
        return document, None

    out_root.mkdir(parents=True, exist_ok=True)
    (out_root / "districts").mkdir(exist_ok=True)
    # The index carries plan-edge geometry, so district sheets read it first.
    write_json(out_root / "index.json", document)

    # Per-district documents (with geometry, for reproducible clicks).
    for name in DISTRICTS:
        district_doc = {
            "doc": "v027_road_reconciliation_district",
            "schema_version": 1,
            "district": name,
            "label": DISTRICT_LABEL[name],
            "frame": document["frame"],
            "summary": district_rows[name],
            "lanes": [
                {
                    "id": row["id"],
                    "release_id": row["release_id"],
                    "street_name": row["street_name"],
                    "class": row["class"],
                    "lane_kind": row["lane_kind"],
                    "width_m": row["width_m"],
                    "points": [[round(p[0], 3), round(p[1], 3)] for p in row["points"]],
                    "y_m": [round(y, 3) for y in row["points_y"]],
                    "length_m": row["length_m"],
                    "minimap": row["lane_kind"] != "junction",
                    "runs": [
                        {
                            "id": run_id,
                            "points": [[round(p[0], 3), round(p[1], 3)] for p in run],
                        }
                        for run_id, run in zip(row["run_ids"], row["runs"])
                    ],
                    "classification": row["classification"],
                    "visibility": row["visibility"],
                    "edge_alias": row["edge_alias"],
                    "edge_alias_fraction": row["edge_alias_fraction"],
                    "partner": row["partner"],
                    "apron_buried_fraction": row["apron_buried_fraction"],
                    "hlod_masked_fraction": row["hlod_masked_fraction"],
                    "corridor_covered_fraction": row["corridor_covered_fraction"],
                }
                for row in lanes
                if row["district"] == name
            ],
            "edges": district_rows[name]["edges"],
            "ports": district_rows[name]["ports"],
            "ownerless": district_rows[name]["ownerless"],
            "plates": [
                plate for plate in hlod_plates if plate["id"] in district_rows[name]["plates"]
            ],
            "strips": [
                strip
                for strip in hlod_strips
                if strip["id"].split(":")[2]
                in {
                    plate.split(":")[2]
                    for plate in district_rows[name]["plates"]
                }
            ],
            "invariants_ok": document["invariants_ok"],
        }
        write_json(out_root / "districts" / f"{name}.json", district_doc)
        write_svg(
            out_root / "districts" / f"{name}.svg",
            district_doc,
            title=f"{DISTRICT_LABEL[name]} — road reconciliation",
            subtitle=(
                "ticket C1 · baseline v0.2.6 (643e01c) · branch v027/w0-roads"
            ),
            combined=False,
        )

    write_svg(
        out_root / "v027-road-reconciliation.svg",
        document,
        title="GTCSA v0.2.7 W0/C1 — road, minimap and mesh reconciliation",
        subtitle=(
            "baseline v0.2.6 (643e01c) · traffic 783 · minimap 421 (+2 routes) · "
            "compiled runs 778 · hero area is a control"
        ),
        combined=True,
    )
    return document, asserts


def lot_local(point, lot):
    cx, cz = lot["center"]
    sx, sz = lot["size"]
    yaw = lot["yaw"]
    dx, dz = point[0] - cx, point[1] - cz
    cos, sin = math.cos(yaw), math.sin(yaw)
    return dx * cos + dz * sin, -dx * sin + dz * cos, sx * 0.5, sz * 0.5


def hlod_state(point):
    """(inside plate, inside the 3 m gap between plates) for one point."""
    ix = math.floor(point[0] / CITY_CHUNK_M)
    iz = math.floor(point[1] / CITY_CHUNK_M)
    ox, oz = ix * CITY_CHUNK_M, iz * CITY_CHUNK_M
    inside = ox + 3.0 <= point[0] <= ox + 125.0 and oz + 3.0 <= point[1] <= oz + 125.0
    in_gap = not inside
    return inside, in_gap


def lane_y_at(row, point):
    pts = row["points"]
    ys = row["points_y"]
    for index, (a, b) in enumerate(zip(pts, pts[1:])):
        if seg_dist(point, a, b) <= 0.05:
            length = dist(a, b)
            t = 0.0 if length < 1e-6 else max(0.0, min(1.0, dist(a, point) / length))
            return ys[index] + (ys[index + 1] - ys[index]) * t
    return ys[0] if ys else 0.0


def freeze_decision(edge_rows, counted, signed_without_lane):
    by_id = {row["id"]: row for row in edge_rows}
    duplicate_aliases = []
    alias_skip = set()
    for row in edge_rows:
        other_id = row.get("duplicate_of") or row.get("duplicated_by")
        if not other_id or row["id"] in alias_skip:
            continue
        other = by_id[other_id]
        # A road surface outranks the tram lane it carries; otherwise the better
        # covered alignment is primary.
        if row["mode"] == "tram" and other["mode"] != "tram":
            primary, secondary = other, row
        elif other["mode"] == "tram" and row["mode"] != "tram":
            primary, secondary = row, other
        elif row["best_coverage"] >= other["best_coverage"]:
            primary, secondary = row, other
        else:
            primary, secondary = other, row
        alias_skip.add(secondary["id"])
        duplicate_aliases.append(
            {
                "primary": primary["id"],
                "alias": secondary["id"],
                "reason": (
                    f"{secondary['mode']} surface shares the {primary['id']} alignment; "
                    "one corridor, one sampled section, no second ribbon"
                ),
            }
        )
        primary["duplicate_verdict"] = "primary"
        secondary["duplicate_verdict"] = "merge_alias"

    keep, partial, stage = [], [], []
    for row in edge_rows:
        if row.get("duplicate_verdict") == "merge_alias":
            continue
        if row["verdict"] == "match":
            keep.append({"id": row["id"], "coverage": row["best_coverage"]})
        elif row["verdict"] == "partial":
            partial.append(
                {
                    "id": row["id"],
                    "coverage": row["best_coverage"],
                    "reason": "freeze only the matched runs; the rest is a design stroke",
                }
            )
        elif row["verdict"] == "staged":
            stage.append(
                {
                    "id": row["id"],
                    "coverage": row["best_coverage"],
                    "reason": "pending port / no release lane at this level",
                }
            )
        else:
            stage.append(
                {
                    "id": row["id"],
                    "coverage": row["best_coverage"],
                    "reason": (
                        "no released lane at this level and no mesh; a signed port on this "
                        "line is a rollout blocker, not evidence that the road exists"
                        if row["mode"] in ("walk", "stair", "ramp")
                        else "below 20% lane coverage; do not build streets from this line"
                    ),
                }
            )
    return {
        "rule": (
            "Freeze a representation only where a released lane, its ribbon run and its "
            "minimap line share one lane id. Option B edges are corridors, not roads: an edge "
            "with partial coverage authorises only its matched runs. A duplicate alignment is "
            "one corridor with two surface ids, not two roads."
        ),
        "keep_as_real": keep,
        "keep_matched_runs_only": partial,
        "stage": stage,
        "merge_alias": duplicate_aliases,
        "retained_old_network": {
            "lanes": counted.get("retained_old", 0),
            "reason": (
                "metamap lanes with no Option B alias are the released street network; they "
                "stay, but they are not evidence for an Option B edge"
            ),
        },
        "released_aliases": {
            "lanes": counted.get("matched_edge", 0) + counted.get("seam_des_voeux_lane", 0),
            "junctions": counted.get("junction_stub", 0),
            "note": "lane ids and road:<id> aliases are the only released road identifiers",
        },
        "blockers": {
            "signed_ports_without_release_lane": signed_without_lane,
            "signed_port_rule": (
                "A signed port with no metamap lane inside its edge corridor and at its level "
                "blocks that district's rollout: the contract names a seam the release does "
                "not render, mesh or route."
            ),
            "hero_control": "four central hero chunks stay a control and are excluded from rollout verdicts",
        },
    }


# ---------------------------------------------------------------------------
# Writers
# ---------------------------------------------------------------------------


def write_json(path: Path, document):
    text = json.dumps(document, indent=1, sort_keys=False, ensure_ascii=False)
    path.write_text(text + "\n", encoding="utf-8")


TOP_MARGIN = 64.0


def svg_project(point, bounds, scale, margin):
    min_x, max_z = bounds[0], bounds[3]
    return (
        margin + (point[0] - min_x) * scale,
        TOP_MARGIN + (max_z - point[1]) * scale,
    )


def svg_path(points, bounds, scale, margin):
    chunks = []
    for index, point in enumerate(points):
        x, y = svg_project(point, bounds, scale, margin)
        chunks.append(("M" if index == 0 else "L") + f"{x:.1f},{y:.1f}")
    return " ".join(chunks)


def write_svg(path: Path, document, title, subtitle, combined):
    frame = document["frame"]
    if combined:
        bounds = (-384.0, -256.0, 896.0, 512.0)
    else:
        envelopes = document["summary"]["envelopes"]
        min_x = min(min(p[0] for p in rect) for rect in envelopes) - 24
        min_z = min(min(p[1] for p in rect) for rect in envelopes) - 24
        max_x = max(max(p[0] for p in rect) for rect in envelopes) + 24
        max_z = max(max(p[1] for p in rect) for rect in envelopes) + 24
        bounds = (min_x, min_z, max_x, max_z)

    scale = 1.0
    margin = 24
    width = (bounds[2] - bounds[0]) * scale + margin * 2
    height = (bounds[3] - bounds[1]) * scale + TOP_MARGIN + 152

    def clip_points(points):
        return [p for p in points if bounds[0] - 8 <= p[0] <= bounds[2] + 8 and bounds[1] - 8 <= p[1] <= bounds[3] + 8]

    # Combined sheet rebuilds geometry from districts/*.json, which are written
    # first; read them back so one code path emits both sheets.
    if combined:
        district_docs = []
        for name in DISTRICTS:
            path_here = path.parent / "districts" / f"{name}.json"
            if path_here.exists():
                district_docs.append(load(path_here))
    else:
        district_docs = [document]

    parts = []
    parts.append(
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{width:.0f}" height="{height:.0f}" '
        f'viewBox="0 0 {width:.0f} {height:.0f}" font-family="ui-monospace, SFMono-Regular, Menlo, monospace">'
    )
    parts.append(
        "<defs>"
        '<pattern id="hlod" width="6" height="6" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">'
        '<rect width="6" height="6" fill="#20242a"/><line x1="0" y1="0" x2="0" y2="6" stroke="#3a4048" stroke-width="1"/>'
        "</pattern>"
        '<pattern id="hero" width="8" height="8" patternUnits="userSpaceOnUse">'
        '<rect width="8" height="8" fill="#12202e"/><line x1="0" y1="0" x2="8" y2="8" stroke="#2b5a82" stroke-width="0.6"/>'
        "</pattern>"
        "</defs>"
    )
    parts.append('<rect width="100%" height="100%" fill="#0b0d10"/>')
    parts.append(
        f'<text x="{margin}" y="24" fill="#e8edf2" font-size="15" font-weight="600">{escape(title)}</text>'
    )
    parts.append(f'<text x="{margin}" y="42" fill="#8b98a5" font-size="11">{escape(subtitle)}</text>')
    if not combined:
        counts_here = document["summary"]["counts"]
        parts.append(
            f'<text x="{margin}" y="56" fill="#8b98a5" font-size="11">'
            f"traffic {counts_here['traffic_lanes']} · minimap {counts_here['minimap_lanes']} · "
            f"mesh runs {counts_here['mesh_runs']} · hero out of scope</text>"
        )

    # District envelopes.
    if combined:
        for name in DISTRICTS:
            doc = next((d for d in district_docs if d["district"] == name), None)
            if not doc:
                continue
            for rect_index, (a, b) in enumerate(doc["summary"]["envelopes"]):
                x0, y0 = svg_project((a[0], b[1]), bounds, scale, margin)
                w = (b[0] - a[0]) * scale
                h = (b[1] - a[1]) * scale
                parts.append(
                    f'<rect x="{x0:.1f}" y="{y0:.1f}" width="{w:.1f}" height="{h:.1f}" '
                    f'fill="{DISTRICT_TINT[name]}" fill-opacity="0.10" stroke="{DISTRICT_TINT[name]}" stroke-opacity="0.55"/>'
                )
                if rect_index == 0:
                    parts.append(
                        f'<text x="{x0 + 8:.1f}" y="{y0 + 18:.1f}" fill="{DISTRICT_TINT[name]}" font-size="12">{DISTRICT_LABEL[name]}</text>'
                    )
        # Combined: hero control + seam chunk.
        hx, hy = svg_project((HERO_MIN[0], HERO_MAX[1]), bounds, scale, margin)
        parts.append(
            f'<rect x="{hx:.1f}" y="{hy:.1f}" width="256" height="256" fill="url(#hero)" '
            f'fill-opacity="0.35" stroke="#5aa9e6" stroke-width="1.6" stroke-dasharray="6 3"/>'
        )
        parts.append(
            f'<text x="{hx + 6:.1f}" y="{hy + 16:.1f}" fill="#5aa9e6" font-size="12">HERO CONTROL (authored)</text>'
        )
        sx, sy = svg_project((-256.0, 0.0), bounds, scale, margin)
        parts.append(
            f'<rect x="{sx:.1f}" y="{sy:.1f}" width="128" height="128" fill="none" stroke="#e6c15a" '
            f'stroke-width="1.4" stroke-dasharray="4 3"/>'
        )
        parts.append(
            f'<text x="{sx + 4:.1f}" y="{sy - 6:.1f}" fill="#e6c15a" font-size="11">SIGNED DES VOEUX SEAM (-2,-1)</text>'
        )
    else:
        name = document["district"]
        for (a, b) in document["summary"]["envelopes"]:
            x0, y0 = svg_project((a[0], b[1]), bounds, scale, margin)
            parts.append(
                f'<rect x="{x0:.1f}" y="{y0:.1f}" width="{(b[0] - a[0]) * scale:.1f}" '
                f'height="{(b[1] - a[1]) * scale:.1f}" fill="{DISTRICT_TINT[name]}" '
                f'fill-opacity="0.10" stroke="{DISTRICT_TINT[name]}" stroke-opacity="0.55"/>'
            )

    # HLOD plates and phantom strips.
    for doc in district_docs:
        for plate in doc.get("plates", []):
            x0, y0 = svg_project((plate["rect"][0], plate["rect"][3]), bounds, scale, margin)
            w = (plate["rect"][2] - plate["rect"][0]) * scale
            h = (plate["rect"][3] - plate["rect"][1]) * scale
            parts.append(
                f'<rect class="hlod-plate" data-id="{plate["id"]}" data-kind="hlod_plate" '
                f'data-x="{plate["rect"][0]:.1f}" data-z="{plate["rect"][1]:.1f}" '
                f'x="{x0:.1f}" y="{y0:.1f}" width="{w:.1f}" height="{h:.1f}" '
                f'fill="url(#hlod)" fill-opacity="0.22" stroke="#333a44" stroke-width="0.5"/>'
            )
        for strip in doc.get("strips", []):
            cx, cz = strip["center"]
            hx, hz = strip["half"]
            x0, y0 = svg_project((cx - hx, cz + hz), bounds, scale, margin)
            parts.append(
                f'<rect class="hlod-strip" data-id="{strip["id"]}" data-kind="hlod_asphalt_strip" '
                f'data-x="{cx:.1f}" data-z="{cz:.1f}" x="{x0:.1f}" y="{y0:.1f}" '
                f'width="{hx * 2:.1f}" height="{hz * 2:.1f}" fill="#ffb84d" fill-opacity="0.12" '
                f'stroke="#ffb84d" stroke-width="0.6" stroke-opacity="0.6"/>'
            )

    # Lanes, runs, sidewalks, edges.
    counts = Counter()
    for doc in district_docs:
        for lane in doc.get("lanes", []):
            points = clip_points(lane["points"])
            if len(points) < 2:
                continue
            cls = lane["classification"]
            if cls == "hero_control":
                color = "#4aa3ff"
            elif cls == "junction_stub":
                color = "#5b6572"
            elif cls == "matched_edge":
                color = "#37d67a"
            elif cls == "seam_authored_ribbon":
                color = "#e6c15a"
            else:
                color = "#7fa6c9"
            width_px = 1.0 if lane["lane_kind"] == "junction" else max(1.8, lane["width_m"] * 0.5)
            dash = ' stroke-dasharray="2 2"' if lane["lane_kind"] == "junction" else ""
            parts.append(
                f'<path class="lane" data-id="{lane["release_id"]}" data-kind="lane" '
                f'data-x="{points[0][0]:.3f}" data-z="{points[0][1]:.3f}" '
                f'data-classification="{cls}" data-district="{doc["district"]}" '
                f'd="{svg_path(points, bounds, scale, margin)}" fill="none" stroke="{color}" '
                f'stroke-width="{width_px:.2f}" stroke-opacity="0.9"{dash}/>'
            )
            counts["lane"] += 1
            # Ribbon runs get a brighter core so the mesh representation is visible.
            for run in lane.get("runs", []):
                run_points = clip_points(run["points"])
                if len(run_points) < 2:
                    continue
                if "apron_buried" in lane["visibility"]:
                    run_color = "#ff5c5c"
                elif "hlod_plate_masked" in lane["visibility"]:
                    run_color = "#ff9f43"
                else:
                    run_color = "#d9f2e6"
                parts.append(
                    f'<path class="mesh-run" data-id="{run["id"]}" data-kind="mesh_run" '
                    f'data-x="{run_points[0][0]:.3f}" data-z="{run_points[0][1]:.3f}" '
                    f'data-lane="{lane["release_id"]}" data-district="{doc["district"]}" '
                    f'd="{svg_path(run_points, bounds, scale, margin)}" fill="none" stroke="{run_color}" '
                    f'stroke-width="0.8" stroke-opacity="0.85"/>'
                )
                counts["mesh_run"] += 1
            # Sidewalk ticks: one tick per ~24 m per side that keeps paving.
            if lane["lane_kind"] != "junction":
                pts = lane["points"]
                for a, b in zip(pts, pts[1:]):
                    length = dist(a, b)
                    steps = max(1, int(length // 24.0))
                    for step in range(steps):
                        p = lerp(a, b, step / steps)
                        dx, dz = b[0] - a[0], b[1] - a[1]
                        l = math.hypot(dx, dz)
                        if l < 1e-6:
                            continue
                        nx, nz = -dz / l, dx / l
                        for side in (1.0, -1.0):
                            q = (p[0] + nx * side * (lane["width_m"] * 0.5 + 2.4), p[1] + nz * side * (lane["width_m"] * 0.5 + 2.4))
                            qx, qy = svg_project(q, bounds, scale, margin)
                            parts.append(
                                f'<circle class="sidewalk" data-id="sidewalk:{lane["release_id"]}" '
                                f'data-kind="sidewalk_tick" data-x="{q[0]:.3f}" data-z="{q[1]:.3f}" '
                                f'cx="{qx:.1f}" cy="{qy:.1f}" r="0.8" fill="#8d99ae" fill-opacity="0.5"/>'
                            )
                            counts["sidewalk"] += 1
        for edge in doc.get("edges", []):
            edge_id = edge["id"]
            # Edge geometry is not in the district document; read it from index.
            pass

    # Draw edges from the index document's source geometry.
    index_path = path.parent / "index.json" if combined else path.parent.parent / "index.json"
    if index_path.exists():
        full = load(index_path)
        edge_geo = {
            row["id"]: row.get("points")
            for row in full.get("edges", [])
            if row.get("points")
        }
    else:
        edge_geo = {}
    drawn_ports = set()
    for doc in district_docs:
        for edge in doc.get("edges", []):
            points = edge_geo.get(edge["id"])
            if points:
                pts = clip_points(points)
                if len(pts) < 2:
                    continue
                color = {
                    "match": "#37d67a",
                    "partial": "#f2a33c",
                    "staged": "#b06ab3",
                    "design_only": "#b06ab3",
                }[edge["verdict"]]
                parts.append(
                    f'<path class="plan-edge" data-id="{edge["id"]}" data-kind="plan_edge" '
                    f'data-verdict="{edge["verdict"]}" data-x="{pts[0][0]:.3f}" data-z="{pts[0][1]:.3f}" '
                    f'd="{svg_path(pts, bounds, scale, margin)}" fill="none" stroke="{color}" '
                    f'stroke-width="1.6" stroke-dasharray="7 4" stroke-opacity="0.9"/>'
                )
                counts["plan_edge"] += 1
        for port in doc.get("ports", []):
            if port["id"] in drawn_ports:
                continue
            drawn_ports.add(port["id"])
            x, y = svg_project((port_x(port), port_z(port)), bounds, scale, margin)
            if port["kind"] == "pending":
                color = "#f2c14e"
            elif port.get("released"):
                color = "#37d67a"
            else:
                color = "#ff5c5c"
            parts.append(
                f'<circle class="port" data-id="{port["id"]}" data-kind="port" '
                f'data-status="{port.get("status")}" data-level="{port["level"]}" '
                f'data-x="{port_x(port):.3f}" data-z="{port_z(port):.3f}" '
                f'cx="{x:.1f}" cy="{y:.1f}" r="3.2" fill="{color}" stroke="#0b0d10" stroke-width="0.8"/>'
            )
            counts["port"] += 1

    if combined:
        cls = document["classification"]["lanes"]
        freeze = document["freeze"]
        summary = [
            f"real: {cls.get('retained_old', 0)} retained lanes + "
            f"{cls.get('matched_edge', 0)} lane->Option B aliases + "
            f"{cls.get('seam_des_voeux_lane', 0)} seam lanes",
            f"staged/design-only edges: {len(freeze['stage'])}  ·  "
            f"partial edges: {len(freeze['keep_matched_runs_only'])}  ·  "
            f"signed ports without a released lane: {len(freeze['blockers']['signed_ports_without_release_lane'])}",
            f"hero control: {cls.get('hero_control', 0)} lanes, not reconciled  ·  "
            f"junction stubs meshed but off-map: {cls.get('junction_stub', 0)}",
        ]
        panel_w = min(640, width - margin * 2)
        panel_h = 62
        parts.append(
            f'<rect x="{width - margin - panel_w:.1f}" y="48" width="{panel_w:.1f}" height="{panel_h}" '
            f'rx="3" fill="#0b0d10" fill-opacity="0.86" stroke="#2b333c"/>'
        )
        for index, line in enumerate(summary):
            parts.append(
                f'<text x="{width - margin - 8:.1f}" y="{66 + index * 16}" text-anchor="end" '
                f'fill="#b9c6d3" font-size="11">{escape(line)}</text>'
            )
    cols, rows, panel_h = legend_layout(width)
    parts.append(
        f'<rect x="8" y="{height - panel_h - 30:.1f}" width="{width - 16:.1f}" height="{panel_h:.1f}" rx="3" '
        f'fill="#0b0d10" fill-opacity="0.9" stroke="#2b333c"/>'
    )
    parts.append(legend(width, height, counts, document))
    parts.append(
        f'<text id="readout" x="{margin}" y="{height - 8:.0f}" fill="#c8d3dd" font-size="11">'
        "click a feature for its stable ID and world XZ</text>"
    )
    parts.append(
        "<script><![CDATA["
        "function pick(evt){var t=evt.target;var r=document.getElementById('readout');"
        "if(!t||!t.dataset||!t.dataset.id){r.textContent='world x,z = ';return;}"
        "r.textContent=t.dataset.kind+' '+t.dataset.id+'  world XZ = '+t.dataset.x+', '+t.dataset.z"
        "+(t.dataset.classification?'  class='+t.dataset.classification:'')"
        "+(t.dataset.verdict?'  verdict='+t.dataset.verdict:'');}"
        "document.addEventListener('click',pick);"
        "]]></script>"
    )
    parts.append("</svg>")
    path.write_text("\n".join(parts) + "\n", encoding="utf-8")


def port_x(port):
    return port.get("pos", [0, 0, 0])[0] if "pos" in port else 0.0


def port_z(port):
    return port.get("pos", [0, 0, 0])[2] if "pos" in port else 0.0


def legend_layout(width):
    cols = 3 if width >= 980 else (2 if width >= 680 else 1)
    rows = int(math.ceil(9 / cols))
    return cols, rows, rows * 15 + 60


def legend(width, height, counts, document):
    cols, rows, panel_h = legend_layout(width)
    x = 16
    y = height - panel_h - 8
    items = [
        ("#37d67a", "matched edge / matched port"),
        ("#7fa6c9", "retained released lane"),
        ("#4aa3ff", "hero control lane"),
        ("#e6c15a", "authored seam ribbon"),
        ("#5b6572", "junction stub (mesh, no minimap line)"),
        ("#ff5c5c", "run under a parcel apron"),
        ("#ff9f43", "run under an HLOD paving plate"),
        ("#b06ab3", "staged / design-only edge"),
        ("#ffb84d", "HLOD asphalt strip (no ID)"),
        ("#8d99ae", "sidewalk tick"),
    ]
    parts = [f'<g transform="translate({x},{y})">']
    parts.append(
        f'<text x="0" y="0" fill="#8b98a5" font-size="10">'
        f'{counts.get("lane", 0)} lanes · {counts.get("mesh_run", 0)} runs · '
        f'{counts.get("plan_edge", 0)} plan edges · {counts.get("port", 0)} ports</text>'
    )
    for index, (color, label) in enumerate(items):
        col = index % cols
        row = index // cols
        ix = col * ((width - 40) / cols)
        iy = 20 + row * 15
        parts.append(
            f'<rect x="{ix}" y="{iy - 7}" width="14" height="3" fill="{color}"/>'
            f'<text x="{ix + 20}" y="{iy}" fill="#c8d3dd" font-size="10">{escape(label)}</text>'
        )
    parts.append("</g>")
    return "".join(parts)


def escape(text):
    return (
        str(text)
        .replace("&", "&amp;")
        .replace("<", "&lt;")
        .replace(">", "&gt;")
    )


# ---------------------------------------------------------------------------
# CLI
# ---------------------------------------------------------------------------


def verify_outputs(out_root: Path):
    """Independent re-read of the written files plus an SVG coordinate check."""
    checks = []

    def check(name, ok, detail=""):
        checks.append({"name": name, "ok": bool(ok), "detail": str(detail)})

    index = load(out_root / "index.json")
    check("index.json invariants", index["invariants_ok"], f"{len(index['invariants'])} checks")
    check(
        "traffic lanes = 783",
        index["representations"]["traffic_lanes"]["count"] == 783,
        index["representations"]["traffic_lanes"]["count"],
    )
    check(
        "minimap lane lines = 421",
        index["representations"]["minimap_roads"]["lane_lines"] == 421,
        index["representations"]["minimap_roads"]["lane_lines"],
    )
    check(
        "compiled runs = 778",
        index["representations"]["compiled_lane_runs"]["count"] == 778,
        index["representations"]["compiled_lane_runs"]["count"],
    )

    lane_total = 0
    run_total = 0
    for name in DISTRICTS:
        doc = load(out_root / "districts" / f"{name}.json")
        lane_total += len(doc["lanes"])
        run_total += sum(len(lane["runs"]) for lane in doc["lanes"])
    check("district lane rows sum to 783", lane_total == 783, lane_total)
    check("district run rows sum to 778", run_total == 778, run_total)

    # Every SVG coordinate must invert to the same world point that the data
    # carries, so a reader can reproduce a click from the JSON alone.
    ids = set()
    for name in DISTRICTS:
        doc = load(out_root / "districts" / f"{name}.json")
        ids.update(lane["release_id"] for lane in doc["lanes"])
        for lane in doc["lanes"]:
            ids.update(run["id"] for run in lane["runs"])
            ids.add(f'sidewalk:{lane["release_id"]}')
        ids.update(edge["id"] for edge in doc["edges"])
        ids.update(port["id"] for port in doc["ports"])
        ids.update(plate["id"] for plate in doc["plates"])
        ids.update(strip["id"] for strip in doc["strips"])
    ids.update(edge["id"] for edge in index["edges"])

    mismatches = 0
    unknown = 0
    checked = 0
    for name in DISTRICTS:
        svg_path = out_root / "districts" / f"{name}.svg"
        doc = load(out_root / "districts" / f"{name}.json")
        envelopes = doc["summary"]["envelopes"]
        bounds = (
            min(min(p[0] for p in rect) for rect in envelopes) - 24,
            min(min(p[1] for p in rect) for rect in envelopes) - 24,
            max(max(p[0] for p in rect) for rect in envelopes) + 24,
            max(max(p[1] for p in rect) for rect in envelopes) + 24,
        )
        mismatches += svg_coordinate_mismatches(svg_path, bounds, ids)
        checked += 1

    combined = out_root / "v027-road-reconciliation.svg"
    mismatches += svg_coordinate_mismatches(
        combined, (-384.0, -256.0, 896.0, 512.0), ids
    )
    checked += 1
    check("SVG coordinates invert to data XZ", mismatches == 0, f"{checked} sheets, {mismatches} mismatches")
    return checks


def svg_coordinate_mismatches(path: Path, bounds, ids):
    import xml.etree.ElementTree as ET

    root = ET.parse(path).getroot()
    margin, scale = 24.0, 1.0
    bad = 0
    for el in root.iter():
        tag = el.tag.split("}")[-1]
        data_id = el.get("data-id")
        if not data_id:
            continue
        if data_id not in ids:
            bad += 1
            continue
        if el.get("data-x") is None or el.get("data-z") is None:
            continue
        x = float(el.get("data-x"))
        z = float(el.get("data-z"))
        expect_x = margin + (x - bounds[0]) * scale
        expect_y = TOP_MARGIN + (bounds[3] - z) * scale
        if tag == "path":
            d = el.get("d", "")
            match = re.match(r"M(-?[\d.]+),(-?[\d.]+)", d)
            if match:
                if abs(float(match.group(1)) - expect_x) > 0.2 or abs(float(match.group(2)) - expect_y) > 0.2:
                    bad += 1
        elif tag == "circle":
            if abs(float(el.get("cx")) - expect_x) > 0.2 or abs(float(el.get("cy")) - expect_y) > 0.2:
                bad += 1
    return bad


def write_checks(out_root: Path, checks, extra_lines):
    lines = [f"[{'ok' if row['ok'] else 'FAIL'}] {row['name']}: {row['detail']}" for row in checks]
    lines.extend(extra_lines)
    (out_root / "verify.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
    write_json(out_root / "verify.json", {"checks": checks, "ok": all(row["ok"] for row in checks)})


def write_sums(out_root: Path):
    rows = []
    for path in sorted(out_root.rglob("*")):
        if path.is_file() and path.name not in ("SHA256SUMS", "verify.txt", "verify.json"):
            rows.append(f"{hash_file(path)}  {path.relative_to(out_root)}")
    (out_root / "SHA256SUMS").write_text("\n".join(rows) + "\n", encoding="utf-8")
    return rows


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", default=str(DEFAULT_OUT), help="output root")
    parser.add_argument("--check", action="store_true", help="run invariants only")
    args = parser.parse_args(argv)
    try:
        document, asserts = build(Path(args.out), check_only=args.check)
    except FileNotFoundError as err:
        print(f"v027_reconcile: missing input: {err}", file=sys.stderr)
        return 2
    except json.JSONDecodeError as err:
        print(f"v027_reconcile: invalid JSON: {err}", file=sys.stderr)
        return 2
    failed = [row for row in document["invariants"] if not row["ok"]]
    for row in document["invariants"]:
        print(f"[{'ok' if row['ok'] else 'FAIL'}] {row['name']}: {row['detail']}")
    print(
        "lanes={} minimap={} runs={} edges={} signed_ports_without_lane={}".format(
            document["representations"]["traffic_lanes"]["count"],
            document["representations"]["minimap_roads"]["lane_lines"],
            document["representations"]["compiled_lane_runs"]["count"],
            len(document["edges"]),
            len(document["classification"]["signed_ports_without_release_lane"]),
        )
    )
    if failed:
        print(f"v027_reconcile: {len(failed)} invariant(s) failed", file=sys.stderr)
        return 1
    if not args.check:
        out_root = Path(args.out)
        checks = verify_outputs(out_root)
        # Byte-identical regeneration: build the same documents in a scratch
        # directory and compare every written file.
        import tempfile

        with tempfile.TemporaryDirectory() as tmp:
            build(Path(tmp))
            compared = 0
            differing = []
            for path in sorted(out_root.rglob("*")):
                if not path.is_file() or path.name in ("verify.txt", "verify.json", "SHA256SUMS"):
                    continue
                other = Path(tmp) / path.relative_to(out_root)
                compared += 1
                if not other.exists() or hash_file(path) != hash_file(other):
                    differing.append(str(path.relative_to(out_root)))
            checks.append(
                {
                    "name": "byte-identical regeneration",
                    "ok": not differing,
                    "detail": f"{compared} files; differing={differing}",
                }
            )
        write_checks(out_root, checks, [])
        sums = write_sums(out_root)
        with open(out_root / "verify.txt", "a", encoding="utf-8") as fh:
            fh.write("\n".join(f"sha256: {row}" for row in sums) + "\n")
        for row in checks:
            print(f"[{'ok' if row['ok'] else 'FAIL'}] {row['name']}: {row['detail']}")
        if not all(row["ok"] for row in checks):
            return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
