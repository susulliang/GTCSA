#!/usr/bin/env python3
"""Validate the current v0.2.17 W0 city graph, ports and as-built import.

The graph was originally authored for the v0.2.6 plan. Its current contract
lives in ``assets/maps/hk_downtown/plan_v0217/schema.json``. This
validator is deliberately CPU-only and dependency-free: it recomputes station,
grade, tangent, border and clearance values instead of trusting the documents.

Usage
-----
    python3 tools/validate_plan_v0217.py
    python3 tools/validate_plan_v0217.py --json
    python3 tools/validate_plan_v0217.py --plan-dir /tmp/plan-copy
    python3 tools/validate_plan_v0217.py --fixture tools/fixtures/plan_v0217/sample_plan.json

Exit status: 0 when every invariant passes, 1 on any error, 2 when a document
cannot be read.

W2 tooling hardening (added on ``v026/w2-w0-tools``; P1 owns schema.json, so the
new thresholds are validator constants and these local ids are not declared
there). The W0 port contract does declare INV-030/031/032 for port signatures,
so those numbers carry two rule sets in this file: the port block below runs the
signed-port contract, the edge block runs the W2 hardening checks.
  INV-030  edge metrics: zero-length edge, sub-minimum segment, width/thickness <= 0
  INV-031  missing or shared surface id, surface_kind contradicting the edge mode
  INV-032  dangling socket, socket not named by its own edge, endpoint mismatch
  INV-033  socket mode / endpoint levels contradicting the edge mode and level
  INV-034  grade break under a port: a vehicle-bearing port fails, a pedestrian
           landing is reported as a warning for P1/W1 to confirm

INV-025 write set: ``schema.json``, ``spines.json`` and ``ports.json`` may sit in
``plan_v0217/``; the only other legal entry is the ``districts/`` tree, one
directory per graph district, each holding ``district.json`` plus support files
with a ``.json``/``.md``/``.svg``/``.png``/``.py`` suffix. Anything else at either
level is reported as an unexpected file.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_PLAN = ROOT / "assets" / "maps" / "hk_downtown" / "plan_v0217"
MAP = ROOT / "assets" / "maps" / "hk_downtown"
SCHEMA_FALLBACK = DEFAULT_PLAN / "schema.json"

# W2 tooling hardening. The thresholds live here instead of
# plan_v0217/schema.json because that document is owned by W0/P1 and this branch
# must not rewrite it. Each constant names the false negative it closes.
MIN_EDGE_LENGTH_M = 0.5        # shorter than this is a stray point, not a surface
MIN_SEGMENT_LENGTH_M = 0.05    # shorter station gap collapses the grade table
SURFACE_GRAMMAR = re.compile(r"^hk026:surface:[A-Za-z0-9_@.,:+-]+$")
SURFACE_KINDS_BY_MODE = {
    "road": {"ribbon", "deck", "bridge_deck"},
    "tram": {"ribbon", "deck", "bridge_deck"},
    "walk": {"ribbon", "deck", "walk_deck", "bridge_deck"},
    "stair": {"stair"},
    "ramp": {"ramp"},
}
LINK_MODES = ("stair", "ramp")
VEHICLE_MODES = ("road", "tram", "ramp")
PORT_GRADE_BREAK_TOL_M = 0.05  # a port this close to a control vertex straddles the break

# W0 write-set contract (INV-025). W0 owns the three frozen documents; every
# district submission lands in its own directory tree below plan_v0217/, so the
# tree is legal by contract while anything else at either level is unexpected.
W0_WRITE_SET = ("schema.json", "spines.json", "ports.json")
W0_WRITE_TREE = "districts"
W0_SURFACE_TREE = "surfaces"
SURFACE_REQUIRED_FILES = ("index.json", "surfaces.json", "exceptions.json", "material_families.json")
DISTRICT_REQUIRED_FILE = "district.json"
DISTRICT_FILE_SUFFIXES = (".json", ".md", ".svg", ".png", ".py")

# v0.2.7 Wave 0 surface ownership (INV-035..039). The slice grid samples the
# centre of every 1 m cell; a threshold must share at least this much edge.
SURFACE_GRID_M = 1.0
THRESHOLD_JOIN_MIN_M = 1.0
SUPPORT_KINDS_BY_SURFACE = {
    "carriageway": {"road_slab", "service_slab"},
    "sidewalk": {"sidewalk_slab", "walk_deck"},
    "curb_face": {"curb_face"},
    "threshold": {"sidewalk_slab", "walk_deck"},
    "service_yard": {"service_slab"},
    "public_open_space": {"sidewalk_slab", "terrain"},
    "residual_terrain": {"terrain"},
}


def load(path: Path):
    with open(path, "r", encoding="utf-8") as fh:
        return json.load(fh)


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as fh:
        for block in iter(lambda: fh.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def clamp(v, lo, hi):
    return max(lo, min(hi, v))


def norm(v):
    n = math.sqrt(sum(c * c for c in v))
    return [c / n for c in v] if n > 1e-12 else [0.0, 0.0, 0.0]


def xz_len(a, b):
    return math.hypot(b[0] - a[0], b[2] - a[2])


def stations_of(controls):
    out = [0.0]
    for a, b in zip(controls, controls[1:]):
        out.append(out[-1] + xz_len(a, b))
    return out


def sample(controls, stations, station):
    station = clamp(station, 0.0, stations[-1])
    for i in range(len(controls) - 1):
        if station <= stations[i + 1] + 1e-9:
            span = stations[i + 1] - stations[i]
            t = 0.0 if span <= 1e-9 else (station - stations[i]) / span
            a, b = controls[i], controls[i + 1]
            pos = [a[j] + (b[j] - a[j]) * t for j in range(3)]
            tangent = norm([b[j] - a[j] for j in range(3)])
            return pos, tangent, i
    a, b = controls[-2], controls[-1]
    return list(a), norm([b[j] - a[j] for j in range(3)]), len(controls) - 2


def point_segment_distance_2d(px, pz, ax, az, bx, bz):
    dx, dz = bx - ax, bz - az
    seg2 = dx * dx + dz * dz
    t = 0.0 if seg2 <= 1e-12 else clamp(((px - ax) * dx + (pz - az) * dz) / seg2, 0.0, 1.0)
    return math.hypot(px - (ax + dx * t), pz - (az + dz * t))


def circle_intersects_box(cx, cz, radius, box):
    x0, _, z0 = box["min"]
    x1, _, z1 = box["max"]
    nx = clamp(cx, min(x0, x1), max(x0, x1))
    nz = clamp(cz, min(z0, z1), max(z0, z1))
    return math.hypot(cx - nx, cz - nz) < radius


def z_crossing(controls, z):
    for a, b in zip(controls, controls[1:]):
        lo, hi = min(a[2], b[2]), max(a[2], b[2])
        if lo - 1e-9 <= z <= hi + 1e-9 and abs(b[2] - a[2]) > 1e-9:
            t = (z - a[2]) / (b[2] - a[2])
            return a[0] + (b[0] - a[0]) * t
    return None


def rect_of(envelope):
    (x0, z0), (x1, z1) = envelope
    return [min(x0, x1), min(z0, z1), max(x0, x1), max(z0, z1)]


def positive_overlap(a0, a1, b0, b1):
    return min(a1, b1) - max(a0, b0)


def rects_touch(r1, r2, tol=0.001):
    x_overlap = positive_overlap(r1[0], r1[2], r2[0], r2[2])
    z_overlap = positive_overlap(r1[1], r1[3], r2[1], r2[3])
    if x_overlap > tol and abs(r1[3] - r2[1]) < tol:
        return ("z", r1[3], max(r1[0], r2[0]), min(r1[2], r2[2]))
    if x_overlap > tol and abs(r2[3] - r1[1]) < tol:
        return ("z", r1[1], max(r1[0], r2[0]), min(r1[2], r2[2]))
    if z_overlap > tol and abs(r1[2] - r2[0]) < tol:
        return ("x", r1[2], max(r1[1], r2[1]), min(r1[3], r2[3]))
    if z_overlap > tol and abs(r2[2] - r1[0]) < tol:
        return ("x", r1[0], max(r1[1], r2[1]), min(r1[3], r2[3]))
    return None


def polygon_area(poly):
    return abs(sum(poly[i][0] * poly[(i + 1) % len(poly)][1]
                   - poly[(i + 1) % len(poly)][0] * poly[i][1]
                   for i in range(len(poly)))) / 2.0


def polygon_bbox(poly):
    xs = [p[0] for p in poly]
    zs = [p[1] for p in poly]
    return min(xs), min(zs), max(xs), max(zs)


def point_in_polygon(px, pz, poly, tol=1e-9):
    on_edge = False
    inside = False
    for i in range(len(poly)):
        x1, z1 = poly[i]
        x2, z2 = poly[(i + 1) % len(poly)]
        cross = (px - x1) * (z2 - z1) - (pz - z1) * (x2 - x1)
        if abs(cross) <= 1e-9 and min(x1, x2) - tol <= px <= max(x1, x2) + tol \
                and min(z1, z2) - tol <= pz <= max(z1, z2) + tol:
            on_edge = True
        if (z1 > pz) != (z2 > pz):
            x_hit = (x2 - x1) * (pz - z1) / (z2 - z1) + x1
            if px < x_hit:
                inside = not inside
    return inside or on_edge


def polygon_within(inner, outer):
    return all(point_in_polygon(x, z, outer) for x, z in inner)


def surface_contains(surface, px, pz):
    if not point_in_polygon(px, pz, surface.get("polygon_xz", [])):
        return False
    return not any(point_in_polygon(px, pz, hole) for hole in surface.get("holes_xz", []))


def shared_edge_length(a, b, tol=1e-6):
    best = 0.0
    for i in range(len(a)):
        p, q = a[i], a[(i + 1) % len(a)]
        for j in range(len(b)):
            r, s = b[j], b[(j + 1) % len(b)]
            if abs(p[1] - q[1]) <= tol and abs(r[1] - s[1]) <= tol and abs(p[1] - r[1]) <= tol:
                best = max(best, min(max(p[0], q[0]), max(r[0], s[0]))
                           - max(min(p[0], q[0]), min(r[0], s[0])))
            if abs(p[0] - q[0]) <= tol and abs(r[0] - s[0]) <= tol and abs(p[0] - r[0]) <= tol:
                best = max(best, min(max(p[1], q[1]), max(r[1], s[1]))
                           - max(min(p[1], q[1]), min(r[1], s[1])))
    return max(0.0, best)


def rect_intersects_polygon(rect, poly):
    rx0, rz0, rx1, rz1 = rect
    for x in (rx0, rx1):
        for z in (rz0, rz1):
            if point_in_polygon(x, z, poly):
                return True
    bx0, bz0, bx1, bz1 = polygon_bbox(poly)
    return not (rx1 < bx0 or bx1 < rx0 or rz1 < bz0 or bz1 < rz0)


def envelope_contains(envelope, px, pz):
    if isinstance(envelope, dict):
        if not point_in_polygon(px, pz, envelope.get("polygon_xz", [])):
            return False
        return not any(point_in_polygon(px, pz, hole) for hole in envelope.get("holes_xz", []))
    return point_in_polygon(px, pz, envelope)


def _segments_intersect(a, b, c, d, tol=1e-9):
    def cross(p, q, r):
        return (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
    def on(p, q, r):
        return min(p[0], q[0]) - tol <= r[0] <= max(p[0], q[0]) + tol \
            and min(p[1], q[1]) - tol <= r[1] <= max(p[1], q[1]) + tol
    d1, d2 = cross(c, d, a), cross(c, d, b)
    d3, d4 = cross(a, b, c), cross(a, b, d)
    if ((d1 > tol and d2 < -tol) or (d1 < -tol and d2 > tol)) \
            and ((d3 > tol and d4 < -tol) or (d3 < -tol and d4 > tol)):
        return True
    return (abs(d1) <= tol and on(c, d, a)) or (abs(d2) <= tol and on(c, d, b)) \
        or (abs(d3) <= tol and on(a, b, c)) or (abs(d4) <= tol and on(a, b, d))


def polygons_touch(a, b):
    if any(point_in_polygon(x, z, b) for x, z in a):
        return True
    if any(point_in_polygon(x, z, a) for x, z in b):
        return True
    for i in range(len(a)):
        p, q = a[i], a[(i + 1) % len(a)]
        for j in range(len(b)):
            r, s = b[j], b[(j + 1) % len(b)]
            if _segments_intersect(p, q, r, s):
                return True
    return False


class Report:
    def __init__(self):
        self.errors: list[dict] = []
        self.warnings: list[str] = []
        self.stats: dict = {}
        self.skipped: list[str] = []

    def error(self, invariant: str, message: str):
        self.errors.append({"invariant": invariant, "message": message})

    def warn(self, message: str):
        self.warnings.append(message)

    def require(self, invariant, condition, message):
        if not condition:
            self.error(invariant, message)
        return bool(condition)

    def ok(self):
        return not self.errors


def ids_in_order(rows):
    return [row["id"] for row in rows]


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--plan-dir", type=Path, default=DEFAULT_PLAN)
    parser.add_argument("--fixture", type=Path)
    parser.add_argument("--json", action="store_true")
    parser.add_argument("--grid-step", type=float, default=SURFACE_GRID_M,
                        help="coverage sample step in metres (default 1.0)")
    args = parser.parse_args(argv)

    report = Report()
    try:
        if args.fixture:
            fixture = load(args.fixture)
            schema = load(SCHEMA_FALLBACK)
            spines = fixture["spines"]
            ports = fixture["ports"]
            report.skipped = list(schema["fixture_contract"]["relaxed_invariants"])
        else:
            schema = load(args.plan_dir / "schema.json")
            spines = load(args.plan_dir / "spines.json")
            ports = load(args.plan_dir / "ports.json")
    except (OSError, json.JSONDecodeError, KeyError) as exc:
        print(f"cannot read plan documents: {exc}", file=sys.stderr)
        return 2

    enums = schema["enums"]
    required = schema["required_fields"]
    limits = schema["limits"]
    inv = lambda code: (code not in report.skipped)

    def fields(obj, names, where, code="INV-008"):
        if not isinstance(obj, dict):
            report.error(code, f"{where}: expected object")
            return False
        missing = [n for n in names if n not in obj]
        if missing:
            report.error(code, f"{where}: missing fields {missing}")
            return False
        return True

    def check_enum(value, name, where, code="INV-008", allow_none=False):
        allowed = enums.get(name)
        if value is None and allow_none:
            return True
        if allowed is None:
            return True
        if value not in allowed:
            report.error(code, f"{where}: {value!r} is not a valid {name}")
            return False
        return True

    # INV-001 documents and versions
    if inv("INV-001"):
        report.require("INV-001", schema.get("plan_schema_version") == 1, "schema plan_schema_version must be 1")
        report.require("INV-001", spines.get("doc") == "spines", "spines.doc must be 'spines'")
        report.require("INV-001", ports.get("doc") == "ports", "ports.doc must be 'ports'")
        report.require("INV-001", spines.get("schema_version") == 1, "spines.schema_version must be 1")
        report.require("INV-001", ports.get("schema_version") == 1, "ports.schema_version must be 1")
        if args.fixture:
            report.require("INV-001", fixture.get("doc") == "sample_plan", "fixture.doc must be 'sample_plan'")

    # INV-002 frame
    frame = spines.get("frame", {})
    if inv("INV-002"):
        report.require("INV-002", frame.get("units") == "m", "frame.units must be metres")
        report.require("INV-002", frame.get("up_axis") == "Y", "frame.up_axis must be Y")
        bounds = frame.get("city_bounds_m", {})
        report.require("INV-002", bounds.get("min") == schema["frame"]["city_bounds_m"]["min"],
                       "frame.city_bounds_m.min must match the schema")
        report.require("INV-002", bounds.get("max") == schema["frame"]["city_bounds_m"]["max"],
                       "frame.city_bounds_m.max must match the schema")

    city_min = schema["frame"]["city_bounds_m"]["min"]
    city_max = schema["frame"]["city_bounds_m"]["max"]

    def in_city(p, tol=0.0):
        return all(city_min[i] - tol <= p[i] <= city_max[i] + tol for i in range(3))

    # Required top-level records
    for key, names in (("spines", ["doc", "schema_version", "generated_by", "authored_utc", "frame", "districts",
                                   "chunks", "as_built", "nodes", "sockets", "edges", "junctions", "structures",
                                   "crossings", "alignments", "reference_review", "retired"]),
                       ("ports", required["ports_top"])):
        doc = spines if key == "spines" else ports
        if inv("INV-008"):
            missing = [n for n in names if n not in doc]
            if missing and not (args.fixture and key == "spines" and "as_built" in missing):
                report.error("INV-008", f"{key}: missing top-level fields {missing}")

    districts = spines.get("districts", [])
    chunks = spines.get("chunks", [])
    nodes = spines.get("nodes", [])
    sockets = spines.get("sockets", [])
    edges = spines.get("edges", [])
    junctions = spines.get("junctions", [])
    structures = spines.get("structures", [])
    crossings = spines.get("crossings", [])
    node_by_id = {n["id"]: n for n in nodes}
    edge_by_id = {e["id"]: e for e in edges}
    socket_by_id = {s["id"]: s for s in sockets}
    district_by_id = {d["id"]: d for d in districts}

    # INV-003 unique namespaced IDs
    if inv("INV-003"):
        seen: dict[str, str] = {}
        grammar = re.compile(schema["id"]["grammar"])
        collections = (
            ("districts", districts), ("chunks", chunks), ("nodes", nodes), ("sockets", sockets),
            ("edges", edges), ("junctions", junctions), ("structures", structures),
            ("crossings", crossings), ("pairs", ports.get("pairs", [])), ("ports", ports.get("ports", [])),
            ("spines.retired", spines.get("retired", [])), ("ports.retired", ports.get("retired", [])),
        )
        for collection, rows in collections:
            local: dict[str, int] = {}
            for row in rows:
                rid = row.get("id") if isinstance(row, dict) else None
                if not isinstance(rid, str):
                    report.error("INV-003", f"{collection}: record without a string id: {row!r}"[:200])
                    continue
                local[rid] = local.get(rid, 0) + 1
                if not grammar.match(rid):
                    report.error("INV-003", f"{collection}: id {rid!r} does not match {schema['id']['grammar']}")
                if rid in seen:
                    report.error("INV-003", f"duplicate id {rid!r}: {collection} repeats an id already used by {seen[rid]}")
                else:
                    seen[rid] = collection
            for rid, count in sorted(local.items()):
                report.require("INV-003", count == 1, f"{collection}: id {rid!r} appears {count} times")
        report.stats["ids"] = len(seen)

    # INV-004 references resolve
    if inv("INV-004"):
        for e in edges:
            for key in ("from_node", "to_node"):
                if e.get(key) not in node_by_id:
                    report.error("INV-004", f"{e.get('id')}: {key} {e.get(key)!r} does not resolve")
            for key in ("from_socket", "to_socket"):
                if e.get(key) not in socket_by_id:
                    report.error("INV-004", f"{e.get('id')}: {key} {e.get(key)!r} does not resolve")
        for s in sockets:
            if s.get("node_id") not in node_by_id:
                report.error("INV-004", f"{s.get('id')}: node {s.get('node_id')!r} does not resolve")
            if s.get("edge_id") not in edge_by_id:
                report.error("INV-004", f"{s.get('id')}: edge {s.get('edge_id')!r} does not resolve")
        for d in districts:
            if d.get("id") not in district_by_id:
                report.error("INV-004", f"district {d.get('id')!r} self-reference failed")
        for p in ports.get("ports", []):
            if p.get("edge_id") not in edge_by_id:
                report.error("INV-004", f"{p.get('id')}: edge {p.get('edge_id')!r} does not resolve")
        for pair in ports.get("pairs", []):
            for key in ("road_port", "primary_walk_port", "alternate_walk_port"):
                if pair.get(key) and pair[key] not in {p["id"] for p in ports.get("ports", [])}:
                    report.error("INV-004", f"{pair.get('id')}: {key} {pair[key]!r} does not resolve")

    # INV-005 five wire district IDs
    metamap = None
    lots = None
    fixture_doc = None
    if inv("INV-005") or inv("INV-006") or inv("INV-021"):
        try:
            metamap = load(MAP / "metamap.json")
            lots = load(MAP / "building_lots.json")
            fixture_doc = load(MAP / "v024_world_fixture.json")
        except OSError as exc:
            report.error("INV-021", f"as-built input unavailable: {exc}")
    if inv("INV-005") and metamap:
        metamap_districts = {c["district"] for c in metamap["chunks"]}
        report.require("INV-005", {d["id"].split(":")[-1] for d in districts} == metamap_districts,
                       "district IDs must equal the five metamap wire IDs")
        actual_counts = {d: sum(1 for c in metamap["chunks"] if c["district"] == d) for d in metamap_districts}
        for d in districts:
            wire = d["id"].split(":")[-1]
            report.require("INV-005", d.get("chunks") == actual_counts.get(wire),
                           f"{d['id']}: chunk count {d.get('chunks')} != metamap {actual_counts.get(wire)}")
        report.stats["districts"] = len(districts)

    # INV-006 / INV-007 chunks
    if inv("INV-006") and metamap and lots:
        expected = {(c["coord"]["cx"], c["coord"]["cz"]): c["district"] for c in metamap["chunks"]}
        got = {(c["coord"][0], c["coord"][1]): c for c in chunks}
        report.require("INV-006", len(chunks) == 60, f"expected 60 chunk dispositions, found {len(chunks)}")
        report.require("INV-006", set(got) == set(expected), "chunk coordinates must equal metamap.json")
        for key, row in got.items():
            report.require("INV-006", row.get("district") == expected.get(key),
                           f"chunk {key} district {row.get('district')} != metamap {expected.get(key)}")
            report.require("INV-006", row.get("id") == f"hk026:chunk:{key[0]},{key[1]}",
                           f"chunk {key} has a non-canonical id")
        report.stats["chunks"] = len(chunks)
    if inv("INV-007"):
        for c in chunks:
            check_enum(c.get("disposition"), "disposition", f"chunk {c.get('coord')}", "INV-007")
            reason = c.get("reason")
            report.require("INV-007", isinstance(reason, str) and len(reason.strip()) >= 20,
                           f"chunk {c.get('coord')}: disposition reason must be explicit")
        if chunks:
            report.stats["dispositions"] = {d: sum(1 for c in chunks if c["disposition"] == d)
                                            for d in enums["disposition"]}

    # INV-008 / INV-009 / INV-010 / INV-011 / INV-012 edges
    for e in edges:
        where = f"edge {e.get('id')}"
        if inv("INV-008"):
            fields(e, required["edge"], where)
            for key in ("mode", "usage", "level", "surface_kind", "elevation_basis"):
                check_enum(e.get(key), key, where)
            for side in e.get("sidewalk_sides", []):
                check_enum(side, "sidewalk_side", where)
            for mask in e.get("traversal_mask", []):
                check_enum(mask, "traversal", where)
            for d in e.get("districts", []):
                check_enum(d, "district", where)
            report.require("INV-008", bool(e.get("traversal_mask")), f"{where}: traversal_mask is empty")
            report.require("INV-008", e.get("thickness_m", 0) > 0, f"{where}: thickness must be positive")
        if inv("INV-009"):
            ctrl = e.get("controls_x_y_z_m") or []
            ok = len(ctrl) >= 2 and all(len(p) == 3 and all(math.isfinite(v) for v in p) for p in ctrl)
            report.require("INV-009", ok, f"{where}: controls must be >=2 finite XYZ points")
            if ok:
                report.require("INV-009", all(in_city(p, 1e-6) for p in ctrl),
                               f"{where}: a control point escapes the city envelope")
                dup = any(xz_len(a, b) <= 1e-9 for a, b in zip(ctrl, ctrl[1:]))
                report.require("INV-009", not dup, f"{where}: consecutive duplicate control points")
        if inv("INV-010"):
            ctrl = e.get("controls_x_y_z_m") or []
            st = e.get("stations_m") or []
            if len(ctrl) >= 2:
                recomputed = stations_of(ctrl)
                report.require("INV-010", len(st) == len(ctrl), f"{where}: stations_m length mismatch")
                report.require("INV-010", all(b > a - 1e-9 for a, b in zip(st, st[1:])),
                               f"{where}: stations must increase")
                for a, b in zip(st, recomputed):
                    report.require("INV-010", abs(a - b) <= limits["station_tolerance_m"],
                                   f"{where}: station {a} != recomputed {b:.4f}")
                report.require("INV-010", abs(e.get("length_m", -1) - recomputed[-1]) <= limits["station_tolerance_m"],
                               f"{where}: length_m does not match the station table")
        if inv("INV-011"):
            ctrl = e.get("controls_x_y_z_m") or []
            st = e.get("stations_m") or []
            grades = e.get("grades_pct") or []
            if len(ctrl) >= 2 and len(st) == len(ctrl):
                recomputed = []
                for i in range(len(ctrl) - 1):
                    run = st[i + 1] - st[i]
                    rise = ctrl[i + 1][1] - ctrl[i][1]
                    recomputed.append(100.0 * rise / run if run > 1e-6 else 0.0)
                report.require("INV-011", len(grades) == len(recomputed), f"{where}: grades_pct length mismatch")
                for a, b in zip(grades, recomputed):
                    report.require("INV-011", abs(a - b) <= limits["grade_tolerance_pct"],
                                   f"{where}: grade {a} != recomputed {b:.4f}")
                maximum = max(abs(g) for g in recomputed) if recomputed else 0.0
                report.require("INV-011", abs(e.get("max_abs_grade_pct", -1) - maximum) <= 0.01,
                               f"{where}: max_abs_grade_pct does not match the grade table")
                limit = limits["max_grade_pct"].get(e.get("mode"))
                report.require("INV-011", limit is None or maximum <= limit + 1e-6,
                               f"{where}: {maximum:.2f}% exceeds the {e.get('mode')} limit {limit}%")
            width = e.get("width_m", 0)
            minimum = limits["min_clear_width_m"].get(e.get("mode"), 0)
            report.require("INV-011", width >= minimum, f"{where}: width {width} < {minimum} m clear width")
        if inv("INV-012"):
            ctrl = e.get("controls_x_y_z_m") or []
            if ctrl:
                for key, node_key, point in (("from_socket", "from_node", ctrl[0]),
                                             ("to_socket", "to_node", ctrl[-1])):
                    node = node_by_id.get(e.get(node_key))
                    sock = socket_by_id.get(e.get(key))
                    report.require("INV-012", node is not None, f"{where}: {node_key} does not resolve")
                    report.require("INV-012", sock is not None, f"{where}: {key} does not resolve")
                    if node and sock:
                        d = math.dist(node["pos"], point)
                        report.require("INV-012", d <= limits["endpoint_position_tolerance_m"],
                                       f"{where}: {node_key} is {d:.3f} m from the edge endpoint")
                        report.require("INV-012", sock["pos"] == node["pos"], f"{where}: {key} pos != node pos")
                        report.require("INV-012", sock.get("level") == node.get("level"),
                                       f"{where}: socket/node level mismatch")
                        levels = {node_by_id[e["from_node"]]["level"], node_by_id[e["to_node"]]["level"]}
                        report.require("INV-012", e.get("level") in levels,
                                       f"{where}: edge level {e.get('level')} is not an endpoint level {sorted(levels)}")

    # INV-013 shared nodes and stacked separation
    if inv("INV-013"):
        users = {}
        for e in edges:
            for key in ("from_node", "to_node"):
                users.setdefault(e.get(key), []).append(e)
        for nid, rows in users.items():
            node = node_by_id.get(nid)
            endpoint_nodes = {
                r["from_node"] if r["from_node"] == nid else r["to_node"]
                for r in rows
            }
            endpoint_levels = {node_by_id[i].get("level") for i in endpoint_nodes if i in node_by_id}
            ys = {round(r["controls_x_y_z_m"][0 if r["from_node"] == nid else -1][1], 3) for r in rows}
            report.require("INV-013", len(endpoint_levels) == 1, f"node {nid}: shared edges disagree on level {endpoint_levels}")
            report.require("INV-013", len(ys) == 1, f"node {nid}: shared edges disagree on elevation {ys}")
        by_xz = {}
        for n in nodes:
            by_xz.setdefault((round(n["pos"][0], 3), round(n["pos"][2], 3)), []).append(n)
        for xz, rows in by_xz.items():
            for i, a in enumerate(rows):
                for b in rows[i + 1:]:
                    if a.get("level") == b.get("level"):
                        continue
                    gap = abs(a["pos"][1] - b["pos"][1])
                    report.require("INV-013", gap >= limits["min_stacked_level_separation_m"],
                                   f"stacked {a.get('level')}/{b.get('level')} nodes at {xz} are only {gap:.2f} m apart")

    # INV-014 design controls
    if inv("INV-014"):
        alignments = spines.get("alignments", {})
        expected = {"R1", "R2", "R3", "R4", "R5", "U1", "P1", "P2", "P3", "X1"}
        report.require("INV-014", set(alignments) == expected, f"alignments keys must be {sorted(expected)}")
        for name, edge_ids in alignments.items():
            for eid in edge_ids:
                report.require("INV-014", eid in edge_by_id, f"alignment {name}: edge {eid} does not resolve")
        for e in edges:
            if e.get("alignment"):
                report.require("INV-014", e["id"] in alignments.get(e["alignment"], []),
                               f"{e['id']}: alignment {e['alignment']} does not list this edge")

    # INV-015 / INV-016 crossings
    if inv("INV-015") or inv("INV-016"):
        report.require("INV-015", len(crossings) >= 1, "at least the X1 crossing is required")
        for c in crossings:
            fields(c, required["crossing"], f"crossing {c.get('id')}", "INV-015")
            supports = c.get("supports", [])
            ids = [s.get("support_id") for s in supports]
            report.require("INV-015", len(supports) >= 3, f"{c.get('id')}: three supports are required")
            report.require("INV-015", len(set(ids)) == len(ids), f"{c.get('id')}: support IDs must be distinct")
            for sid in ids:
                report.require("INV-015", sid in edge_by_id, f"{c.get('id')}: support edge {sid} does not resolve")
            report.require("INV-015", len({s.get("level") for s in supports}) == len(supports),
                           f"{c.get('id')}: supports must sit on different levels")
            report.require("INV-015", c.get("no_implicit_turn") is True,
                           f"{c.get('id')}: no_implicit_turn must be true")
            links = c.get("level_links", [])
            report.require("INV-015", len(links) >= 2,
                           f"{c.get('id')}: at least two declared stairs/ramps are required")
            support_levels = {s.get("level") for s in supports}
            for lid in links:
                link = edge_by_id.get(lid)
                report.require("INV-015", link is not None, f"{c.get('id')}: level link {lid} does not resolve")
                if link:
                    report.require("INV-015", link.get("mode") in ("stair", "ramp"),
                                   f"{c.get('id')}: level link {lid} must be an explicit stair or ramp")
                    levels = {node_by_id[link["from_node"]]["level"], node_by_id[link["to_node"]]["level"]}
                    report.require("INV-015", len(levels) == 2 and levels <= support_levels,
                                   f"{c.get('id')}: level link {lid} must join two declared support levels")
            # Any non-link edge crossing the same XZ between different levels would be implicit.
            at = c.get("at_xz", [0, 0])
            for e in edges:
                if e["id"] in ids or e["id"] in links:
                    continue
                if e.get("level") == "ground":
                    continue
                near = any(math.hypot(p[0] - at[0], p[2] - at[1]) <= 8.0 for p in e["controls_x_y_z_m"])
                if near:
                    report.error("INV-015", f"{c.get('id')}: edge {e['id']} touches the crossing without being a declared link")
            if inv("INV-016"):
                support_by_id = {s["support_id"]: s for s in supports}
                for row in c.get("clearance_m", []):
                    under = support_by_id.get(row.get("under"))
                    over = support_by_id.get(row.get("over"))
                    report.require("INV-016", under is not None and over is not None,
                                   f"{c.get('id')}: clearance rows must name declared supports")
                    if under and over:
                        actual = under["underside_y_m"] - over["top_y_m"]
                        report.require("INV-016", abs(actual - row["clear_m"]) <= 0.01,
                                       f"{c.get('id')}: clearance {row['clear_m']} != recomputed {actual:.2f}")
                        need = limits["min_vehicle_clearance_m"] if row.get("requirement") == "vehicle" else limits["min_pedestrian_clearance_m"]
                        report.require("INV-016", actual >= need,
                                       f"{c.get('id')}: clearance {actual:.2f} m < {need} m ({row.get('requirement')})")

    # INV-017 structures
    if inv("INV-017"):
        for s in structures:
            where = f"structure {s.get('id')}"
            fields(s, required["structure"], where, "INV-017")
            check_enum(s.get("kind"), "structure_kind", where, "INV-017")
            check_enum(s.get("level"), "level", where, "INV-017")
            kind = s.get("kind")
            if kind in ("bridge_deck", "walk_deck"):
                edge = edge_by_id.get(s.get("edge_id"))
                report.require("INV-017", edge is not None, f"{where}: edge does not resolve")
                if edge:
                    report.require("INV-017", abs((s["top_y_m"] - s["underside_y_m"]) - s["thickness_m"]) <= 0.01,
                                   f"{where}: deck thickness does not match top minus underside")
                    report.require("INV-017", s["top_y_m"] >= max(p[1] for p in edge["controls_x_y_z_m"]) - 0.5,
                                   f"{where}: deck top is below its edge controls")
            elif kind == "pier":
                report.require("INV-017", s.get("supported_edge_id") in edge_by_id, f"{where}: supported edge does not resolve")
                report.require("INV-017", s.get("radius_m", 0) > 0, f"{where}: radius must be positive")
                for e in edges:
                    if e["id"] == s.get("supported_edge_id"):
                        continue
                    for a, b in zip(e["controls_x_y_z_m"], e["controls_x_y_z_m"][1:]):
                        d = point_segment_distance_2d(s["pos"][0], s["pos"][2], a[0], a[2], b[0], b[2])
                        report.require("INV-017", d >= e["width_m"] / 2 + s["radius_m"] - 1e-6,
                                       f"{where}: intrudes into the {e['id']} swept envelope ({d:.2f} m)")
                for vol in structures:
                    if vol.get("kind") == "clear_volume":
                        report.require("INV-017", not circle_intersects_box(s["pos"][0], s["pos"][2], s["radius_m"], vol["box_m"]),
                                       f"{where}: intrudes into {vol['id']}")
            elif kind == "retaining_wall":
                poly = s.get("polyline_xz", [])
                report.require("INV-017", len(poly) >= 2, f"{where}: wall needs a polyline")
                report.require("INV-017", s.get("top_y_m", 0) > s.get("base_y_m", 0), f"{where}: wall top must be above base")
                openings = set(s.get("openings", []))
                for oid in openings:
                    report.require("INV-017", oid in edge_by_id, f"{where}: opening {oid} does not resolve")
                for line_a, line_b in zip(poly, poly[1:]):
                    z = line_a[1]
                    if abs(line_b[1] - z) > 1e-6:
                        continue
                    x0, x1 = sorted((line_a[0], line_b[0]))
                    crossing = {e["id"] for e in edges if (lambda x: x is not None and x0 <= x <= x1)(z_crossing(e["controls_x_y_z_m"], z))}
                    report.require("INV-017", crossing == openings,
                                   f"{where}: openings {sorted(openings)} do not match crossings {sorted(crossing)}")
            elif kind == "foundation":
                report.require("INV-017", len(s.get("polygon_xz", [])) >= 3, f"{where}: polygon must have 3+ points")
                report.require("INV-017", s.get("top_y_m", 0) > s.get("bottom_y_m", 0), f"{where}: top must be above bottom")
            elif kind == "clear_volume":
                box = s.get("box_m", {})
                ok = all(len(box.get(k, [])) == 3 for k in ("min", "max"))
                report.require("INV-017", ok, f"{where}: box_m needs min/max XYZ")
                if ok:
                    report.require("INV-017", all(box["min"][i] < box["max"][i] for i in range(3)),
                                   f"{where}: min must be below max on every axis")
                    report.require("INV-017", box["max"][1] - box["min"][1] >= limits["min_pedestrian_clearance_m"],
                                   f"{where}: clear volume is too low")

    # INV-018 junctions and turns
    if inv("INV-018"):
        junction_by_id = {j["id"]: j for j in junctions}
        for j in junctions:
            where = f"junction {j.get('id')}"
            fields(j, required["junction"], where, "INV-018")
            check_enum(j.get("kind"), "junction_kind", where, "INV-018")
            check_enum(j.get("level"), "level", where, "INV-018")
            support_edges = set()
            for s in j.get("supports", []):
                edge = edge_by_id.get(s.get("edge_id"))
                report.require("INV-018", edge is not None, f"{where}: support edge does not resolve")
                if edge:
                    support_edges.add(edge["id"])
                    report.require("INV-018", 0 <= s.get("station_m", -1) <= edge["length_m"] + 1e-6,
                                   f"{where}: station outside {edge['id']}")
                    _, _, _ = sample(edge["controls_x_y_z_m"], edge["stations_m"], s["station_m"])
            for m in j.get("permitted_movements", []):
                report.require("INV-018", m.get("from_edge_id") in support_edges and m.get("to_edge_id") in support_edges,
                               f"{where}: movement references an edge outside the junction")
                check_enum(m.get("movement"), "movement", where, "INV-018")
        for e in edges:
            for t in e.get("permitted_turns", []):
                j = junction_by_id.get(t.get("junction_id"))
                report.require("INV-018", j is not None, f"{e['id']}: turn junction does not resolve")
                if j:
                    pair = (e["id"], t.get("to_edge_id"), t.get("movement"))
                    declared = {(m["from_edge_id"], m["to_edge_id"], m["movement"]) for m in j["permitted_movements"]}
                    report.require("INV-018", pair in declared, f"{e['id']}: undeclared turn {pair}")
        for j in junctions:
            for m in j.get("permitted_movements", []):
                from_edge = edge_by_id.get(m["from_edge_id"])
                if from_edge:
                    report.require("INV-018", any(t.get("junction_id") == j["id"] and t.get("to_edge_id") == m["to_edge_id"]
                                                  and t.get("movement") == m["movement"]
                                                  for t in from_edge.get("permitted_turns", [])),
                                   f"{j['id']}: movement {m} is missing from the from-edge")

    # INV-019 ports
    port_rows = ports.get("ports", [])
    if inv("INV-019"):
        for p in port_rows:
            where = f"port {p.get('id')}"
            fields(p, required["port"], where, "INV-019")
            check_enum(p.get("mode"), "mode", where, "INV-019")
            check_enum(p.get("level"), "level", where, "INV-019")
            check_enum(p.get("status"), "port_status", where, "INV-019")
            edge = edge_by_id.get(p.get("edge_id"))
            report.require("INV-019", edge is not None, f"{where}: edge does not resolve")
            if not edge:
                continue
            station = p.get("station_m", -1)
            report.require("INV-019", 0 <= station <= edge["length_m"] + 1e-6, f"{where}: station outside the edge")
            pos, tangent, seg = sample(edge["controls_x_y_z_m"], edge["stations_m"], station)
            d = math.dist(pos, p.get("pos", [0, 0, 0]))
            report.require("INV-019", d <= limits["port_position_tolerance_m"],
                           f"{where}: position is {d:.3f} m from the edge at station {station}")
            report.require("INV-019", abs(math.sqrt(sum(c * c for c in p.get("tangent", [0, 0, 0]))) - 1.0) <= 1e-5,
                           f"{where}: tangent is not unit length")
            yaw = math.degrees(math.atan2(p["tangent"][2], p["tangent"][0]))
            report.require("INV-019", abs(math.sin(math.radians(yaw - p.get("yaw_deg", 0)))) <= 1e-5,
                           f"{where}: yaw does not match the tangent")
            report.require("INV-019", abs(edge["grades_pct"][seg] - p.get("grade_pct", 0)) <= limits["grade_tolerance_pct"],
                           f"{where}: grade does not match the edge at the station")
            report.require("INV-019", p.get("clear_width_m") == edge["width_m"], f"{where}: clear width != edge width")
            report.require("INV-019", p.get("surface_id") == edge["surface"], f"{where}: surface != edge surface")
            report.require("INV-019", p.get("level") == edge["level"], f"{where}: level != edge level")
            if p.get("status") == "signed":
                report.require("INV-019", bool(p.get("signed_by")) and bool(p.get("signed_at")),
                               f"{where}: signed ports need signed_by and signed_at")
            if p.get("status") == "retired":
                report.require("INV-019", bool(p.get("replaced_by")), f"{where}: retired ports need replaced_by")
        tests = [p.get("crossing_test_id") for p in port_rows]
        report.require("INV-019", len(set(tests)) == len(tests), "port crossing_test_id values must be unique")

    # INV-020 neighbor pairs
    if inv("INV-020"):
        port_by_id = {p["id"]: p for p in port_rows}
        adjacency = {}
        for i, a in enumerate(districts):
            for b in districts[i + 1:]:
                hits = []
                for ea in a.get("envelopes", []):
                    for eb in b.get("envelopes", []):
                        hit = rects_touch(rect_of(ea), rect_of(eb))
                        if hit:
                            hits.append(hit)
                if hits:
                    key = tuple(sorted((a["id"].split(":")[-1], b["id"].split(":")[-1])))
                    adjacency[key] = hits
        pairs = ports.get("pairs", [])
        report.require("INV-020", len(pairs) == len(adjacency),
                       f"expected {len(adjacency)} neighbor pairs, found {len(pairs)}")
        got_pairs = set()
        for pair in pairs:
            where = f"pair {pair.get('id')}"
            fields(pair, required["pair"], where, "INV-020")
            districts_pair = tuple(sorted(pair.get("districts", [])))
            got_pairs.add(districts_pair)
            report.require("INV-020", districts_pair in adjacency, f"{where}: districts are not adjacent")
            border = pair.get("border", {})
            hits = adjacency.get(districts_pair, [])
            matched = False
            for hit in hits:
                axis, value = hit[0], hit[1]
                lo, hi = sorted(hit[2:])
                rng = border.get("x_range") if axis == "z" else border.get("z_range")
                if border.get("axis") == axis and abs(border.get("value", 0) - value) <= 0.01 \
                        and rng and abs(rng[0] - lo) <= 0.01 and abs(rng[1] - hi) <= 0.01:
                    matched = True
            report.require("INV-020", matched,
                           f"{where}: border {border} does not match any shared district edge {hits}")
            check_enum(pair.get("divided_by"), "divided_by", where, "INV-020", allow_none=True)
            primary = port_by_id.get(pair.get("primary_walk_port"))
            alternate = port_by_id.get(pair.get("alternate_walk_port"))
            for label, port in (("primary", primary), ("alternate", alternate)):
                report.require("INV-020", port is not None, f"{where}: {label} walk port does not resolve")
                if port:
                    report.require("INV-020", port.get("pair_id") == pair["id"], f"{where}: {label} port pair mismatch")
                    edge = edge_by_id.get(port["edge_id"])
                    report.require("INV-020", edge is not None and "pedestrian" in edge.get("traversal_mask", []),
                                   f"{where}: {label} port is not pedestrian-traversable")
                    report.require("INV-020", edge is not None and edge.get("mode") in ("walk", "stair", "ramp"),
                                   f"{where}: {label} port must be a walk, stair or ramp")
            report.require("INV-020", primary is not None and alternate is not None
                           and primary.get("edge_id") != alternate.get("edge_id"),
                           f"{where}: primary and alternate must use different edges")
            if pair.get("divided_by"):
                report.require("INV-020", alternate is not None, f"{where}: a divided border needs alternate access")
            for p in port_rows:
                if p.get("pair_id") == pair["id"]:
                    pos = p.get("pos", [0, 0, 0])
                    axis, value = pair["border"]["axis"], pair["border"]["value"]
                    axis_index = 0 if axis == "x" else 2
                    other = pos[2] if axis == "x" else pos[0]
                    rng = pair["border"]["z_range"] if axis == "x" else pair["border"]["x_range"]
                    report.require("INV-019", abs(pos[axis_index] - value) <= limits["port_border_tolerance_m"],
                                   f"{p['id']}: is {abs(pos[axis_index] - value):.2f} m from border {axis}={value}")
                    report.require("INV-019", rng[0] - 0.01 <= other <= rng[1] + 0.01,
                                   f"{p['id']}: is outside the border range {rng}")
        report.require("INV-020", got_pairs == set(adjacency), f"missing neighbor pairs: {set(adjacency) - got_pairs}")

    # INV-030 port signatures
    if inv("INV-030"):
        signoff = ports.get("signoff", {})
        port_contract = schema["port_contract"]["signoff_contract"]
        report.require("INV-030", isinstance(signoff.get("rule"), str) and len(signoff["rule"]) >= 40,
                       "ports.signoff must state the multi-district signature rule")
        classes = signoff.get("evidence_classes", {})
        for p in port_rows:
            where = f"port {p.get('id')}"
            status = p.get("status")
            report.require("INV-030", status in ("signed", "signed_with_caveat"),
                           f"{where}: a bound port must be signed or signed_with_caveat, found {status!r}")
            expected = sorted({p.get("owner_district")} | set(p.get("affected_districts") or []))
            signed_by = p.get("signed_by")
            report.require("INV-030", isinstance(signed_by, list) and sorted(set(signed_by)) == expected,
                           f"{where}: signed_by {signed_by!r} must name exactly {expected}")
            report.require("INV-030", isinstance(p.get("signed_at"), str) and len(p.get("signed_at", "").strip()) >= 10,
                           f"{where}: a signed port needs a dated signed_at")
            if status == "signed_with_caveat":
                report.require("INV-030", isinstance(p.get("caveat"), str) and len(p["caveat"].strip()) >= 20,
                               f"{where}: signed_with_caveat needs explicit caveat text")
            else:
                report.require("INV-030", p.get("caveat") in (None, ""),
                               f"{where}: a plain signature must not carry a caveat")
            test = p.get("crossing_test") or {}
            report.require("INV-030", test.get("source") in classes,
                           f"{where}: crossing_test.source {test.get('source')!r} is not a declared evidence class")
        actual_counts = {
            "bound": len(port_rows),
            "signed": sum(1 for p in port_rows if p.get("status") == "signed"),
            "signed_with_caveat": sum(1 for p in port_rows if p.get("status") == "signed_with_caveat"),
            "pending": len(ports.get("pending_ports", [])),
            "rejected": sum(1 for r in ports.get("reconciliation", {}).get("rows", []) if r.get("verdict") == "rejected"),
        }
        report.require("INV-030", signoff.get("counts") == actual_counts,
                       f"ports.signoff.counts {signoff.get('counts')} does not match the documents {actual_counts}")
        report.require("INV-030", isinstance(signoff.get("port_count_note"), str)
                       and str(port_contract.get("bound_count")) in signoff["port_count_note"],
                       "ports.signoff must record why the bound port count is unchanged")

    # INV-031 both-side crossing tests resolving to district evidence
    if inv("INV-031"):
        districts_root = args.plan_dir / "districts"
        resolve_files = districts_root.is_dir()
        for p in port_rows:
            where = f"port {p.get('id')}"
            test = p.get("crossing_test")
            if not fields(test, ["id", "method", "source", "owner_to_neighbour", "neighbour_to_owner", "verdict"],
                          f"{where} crossing_test", "INV-031"):
                continue
            report.require("INV-031", test.get("id") == p.get("crossing_test_id"),
                           f"{where}: crossing_test.id does not match crossing_test_id")
            report.require("INV-031", test.get("verdict") == "pass", f"{where}: crossing_test verdict must be pass")
            pair = {p.get("owner_district")} | set(p.get("affected_districts") or [])
            seen_tests = set()
            for name, reverse_name in (("owner_to_neighbour", "neighbour_to_owner"),
                                       ("neighbour_to_owner", "owner_to_neighbour")):
                direction = test.get(name)
                if not fields(direction, ["test_id", "direction", "from_district", "to_district", "approach_station_m",
                                          "approach_pos", "exit_station_m", "exit_pos", "run_m", "pass", "evidence"],
                              f"{where} {name}", "INV-031"):
                    continue
                report.require("INV-031", direction.get("direction") == name,
                               f"{where}: {name}.direction is {direction.get('direction')!r}")
                report.require("INV-031", direction.get("pass") is True, f"{where}: {name} does not pass")
                report.require("INV-031", {direction.get("from_district"), direction.get("to_district")} == pair,
                               f"{where}: {name} must start and end in {sorted(pair)}")
                report.require("INV-031", direction.get("from_district") != direction.get("to_district"),
                               f"{where}: {name} never crosses the border")
                start_side = p.get("owner_district") if name == "owner_to_neighbour" else (p.get("affected_districts") or [None])[0]
                report.require("INV-031", direction.get("from_district") == start_side,
                               f"{where}: {name} must start in {start_side!r}")
                test_id = direction.get("test_id")
                report.require("INV-031", isinstance(test_id, str)
                               and test_id.startswith(str(p.get("crossing_test_id")) + "-"),
                               f"{where}: {name}.test_id must extend crossing_test_id")
                report.require("INV-031", test_id not in seen_tests, f"{where}: {name}.test_id is reused")
                seen_tests.add(test_id)
                station = p.get("station_m", 0.0)
                report.require("INV-031", abs(direction.get("approach_station_m", 0.0) - station) <= 12.0 + 1e-6
                               and abs(direction.get("exit_station_m", 0.0) - station) <= 12.0 + 1e-6,
                               f"{where}: {name} must march 12 m either side of the port station")
                run_m = direction.get("run_m")
                report.require("INV-031", isinstance(run_m, (int, float)) and not isinstance(run_m, bool)
                               and run_m > 0.0,
                               f"{where}: {name}.run_m must be a positive march length, got {run_m!r}")
                report.require("INV-031", isinstance(run_m, (int, float)) and not isinstance(run_m, bool)
                               and abs(run_m - abs(direction.get("exit_station_m", 0.0)
                                                   - direction.get("approach_station_m", 0.0))) <= 1e-6,
                               f"{where}: {name}.run_m must equal |exit_station_m - approach_station_m|")
                edge = edge_by_id.get(p.get("edge_id"))
                if edge:
                    for leg in ("approach", "exit"):
                        sampled = sample(edge["controls_x_y_z_m"], edge["stations_m"], direction.get(f"{leg}_station_m", 0.0))[0]
                        delta = math.dist(sampled, direction.get(f"{leg}_pos", [0, 0, 0]))
                        report.require("INV-031", delta <= limits["port_position_tolerance_m"],
                                       f"{where}: {name}.{leg} is {delta:.3f} m off the frozen edge")
                mirror = test.get(reverse_name) or {}
                if mirror.get("approach_pos") and mirror.get("exit_pos"):
                    report.require("INV-031",
                                   math.dist(direction.get("approach_pos", [0, 0, 0]), mirror["exit_pos"]) <= 0.05
                                   and math.dist(direction.get("exit_pos", [0, 0, 0]), mirror["approach_pos"]) <= 0.05,
                                   f"{where}: {name} is not the reverse of {reverse_name}")
                evidence = direction.get("evidence") or []
                report.require("INV-031", len(evidence) >= 2, f"{where}: {name} needs both districts as evidence")
                witnesses = {row.get("district") for row in evidence}
                report.require("INV-031", pair <= witnesses,
                               f"{where}: {name} evidence {sorted(w for w in witnesses if w)} does not cover {sorted(pair)}")
                kinds = {row.get("kind") for row in evidence}
                if test.get("source") == "district_crossing_test":
                    report.require("INV-031", "crossing_test" in kinds
                                   and test.get("author_district") in witnesses,
                                   f"{where}: {name} claims a district crossing test but cites none")
                for row in evidence:
                    anchor = str(row.get("anchor", ""))
                    anchor_id = anchor.split("[", 1)[1].split("]", 1)[0] if "[" in anchor and "]" in anchor else None
                    report.require("INV-031", bool(anchor_id), f"{where}: evidence anchor {anchor!r} is not parsable")
                    report.require("INV-031", row.get("kind") in ("crossing_test", "border_attestation"),
                                   f"{where}: unknown evidence kind {row.get('kind')!r}")
                    if not (resolve_files and anchor_id):
                        continue
                    target = args.plan_dir / str(row.get("path", ""))
                    if not report.require("INV-031", target.is_file(), f"{where}: evidence file {row.get('path')} is missing"):
                        continue
                    district_doc = load(target)
                    if anchor.startswith("border_ports["):
                        hit = next((r for r in district_doc.get("border_ports", []) if r.get("port") == anchor_id), None)
                        if report.require("INV-031", hit is not None,
                                          f"{where}: {row.get('district')} border audit does not list {anchor_id}"):
                            delta = math.dist(hit["pos"], p.get("pos", [0, 0, 0]))
                            report.require("INV-031", delta <= limits["port_position_tolerance_m"],
                                           f"{where}: {row.get('district')} attests {anchor_id} {delta:.3f} m from the signed port")
                    elif anchor.startswith("ports["):
                        hit = next((r for r in district_doc.get("ports", []) if r.get("id") == anchor_id), None)
                        if report.require("INV-031", hit is not None,
                                          f"{where}: {row.get('district')} files no crossing test for {anchor_id}"):
                            delta = math.dist(hit["pos"], p.get("pos", [0, 0, 0]))
                            report.require("INV-031", delta <= limits["port_position_tolerance_m"],
                                           f"{where}: {row.get('district')} port {anchor_id} is {delta:.3f} m from the signed port")
                            leg = anchor.rsplit(".", 1)[-1]
                            checks = (hit.get("crossing_test") or {}).get(leg, {}).get("checks", {})
                            report.require("INV-031", checks.get("pass") is True,
                                           f"{where}: {row.get('district')} {anchor_id} {leg} does not pass")
                    else:
                        report.error("INV-031", f"{where}: unsupported evidence anchor {anchor!r}")

    # INV-032 staged seams stay pending
    if inv("INV-032"):
        bound_ids = {p.get("id") for p in port_rows}
        pending_rows = ports.get("pending_ports", [])
        report.require("INV-032", isinstance(pending_rows, list), "ports.pending_ports must be a list")
        bound_count = schema["port_contract"]["signoff_contract"]["bound_count"]
        if not args.fixture:
            report.require("INV-032", len(port_rows) == bound_count,
                           f"the bound port count must stay {bound_count}, found {len(port_rows)}")
        for row in pending_rows:
            where = f"pending {row.get('id')}"
            report.require("INV-032", str(row.get("id", "")).startswith("hk026:pending:"),
                           f"{where}: staged ids use the hk026:pending: namespace")
            report.require("INV-032", row.get("status") == "pending", f"{where}: a staged seam must stay status=pending")
            report.require("INV-032", row.get("bound") is False, f"{where}: a staged seam must declare bound=false")
            report.require("INV-032", not row.get("signed_by") and not row.get("signed_at"),
                           f"{where}: a staged seam is never signed")
            target = row.get("promotes_to")
            report.require("INV-032", isinstance(target, str) and bool(target) and target not in bound_ids,
                           f"{where}: promotes_to {target!r} must be a future port id, not a bound one")

    # INV-021 as-built import
    if inv("INV-021") and metamap and lots and fixture_doc:
        as_built = spines.get("as_built", {})
        report.require("INV-021", as_built.get("source_main_commit", "").startswith("1537d392"),
                       "as_built.source_main_commit must name the plan baseline")
        counts_reference = {
            "assets/maps/hk_downtown/metamap.json": {
                "chunks": len(metamap["chunks"]), "nodes": len(metamap["nodes"]),
                "lanes": len(metamap["lanes"]), "intersections": len(metamap["intersections"]),
                "parked_vehicles": len(metamap["parked_vehicles"]),
                "tram_lanes": sum(1 for l in metamap["lanes"] if l.get("is_tram_track")),
                "stops": sum(1 for n in metamap["nodes"] if n.get("stop"))},
            "assets/maps/hk_downtown/building_lots.json": {
                "chunks": len(lots["chunks"]), "lots": sum(len(c["lots"]) for c in lots["chunks"]),
                "facilities": sum(len(c.get("facilities", [])) for c in lots["chunks"]),
                "buildable_m2": round(sum(c["buildable_m2"] for c in lots["chunks"]), 1)},
            "assets/maps/hk_downtown/editor_overrides.json": {"ops": len(load(MAP / "editor_overrides.json")["ops"])},
            "assets/maps/hk_downtown/v024_world_fixture.json": {
                "digest": fixture_doc["digest"], "ledger": len(fixture_doc["ledger"]),
                "lots": len(fixture_doc["lots"]), "sockets": len(fixture_doc["sockets"]),
                "anchors": sum(1 for r in fixture_doc["ledger"] if r["class"] == "anchor"),
                "routes": len(fixture_doc["routes"])},
        }
        sources = {s.get("path"): s for s in as_built.get("sources", [])}
        report.require("INV-021", set(sources) == set(counts_reference),
                       f"as_built sources {sorted(sources)} != {sorted(counts_reference)}")
        for path, expected in counts_reference.items():
            src = sources.get(path)
            if not src:
                continue
            report.require("INV-021", sha256(ROOT / path) == src.get("sha256"), f"{path}: digest is stale")
            report.require("INV-021", src.get("counts") == expected, f"{path}: counts drifted")
        layers = as_built.get("layers", {})
        for name in schema["as_built_contract"]["layers"]:
            if name in ("signed_hero_seam",):
                continue
            report.require("INV-021", name in layers, f"as_built.layers is missing {name}")

    # INV-022 reference protocol
    if inv("INV-022"):
        ref = spines.get("reference_review", {})
        protocol = schema["reference_protocol"]
        state = ref.get("state")
        report.require("INV-022", state in enums["reference_state"], f"reference_review.state {state!r} is invalid")
        files = {f["path"]: f for f in protocol["files"]}
        for path, meta in files.items():
            disk = ROOT / path
            provenance = meta.get("provenance")
            if provenance:
                check_enum(provenance, "reference_provenance", path, "INV-022")
            if not disk.exists():
                absent_ok = (
                    provenance == "blocked_third_party"
                    and meta.get("authoritative_plan") is False
                    and meta.get("usage") == "mood_reference_only"
                )
                report.require(
                    "INV-022",
                    absent_ok,
                    f"reference file {path} is missing"
                    + (" and is not an explicitly blocked mood-only third-party reference"
                       if not absent_ok else ""),
                )
            if disk.exists():
                report.require("INV-022", sha256(disk) == meta["sha256"], f"{path}: digest does not match the contract")
            if provenance == "blocked_third_party":
                report.require("INV-022", meta.get("authoritative_plan") is False,
                               f"{path}: third-party provenance must set authoritative_plan=false")
                report.require("INV-022", meta.get("usage") == "mood_reference_only",
                               f"{path}: third-party provenance is mood-reference only")
                report.require("INV-022", path not in ref.get("assigned_images", []),
                               f"{path}: third-party file may not be an assigned plan input")
        if state in ("reviewed", "mood_reference_only"):
            if state == "mood_reference_only":
                report.require("INV-022", ref.get("authoritative_plan") is False,
                               "mood_reference_only must record authoritative_plan=false")
                report.require("INV-022", ref.get("provenance") in enums["reference_provenance"],
                               "mood_reference_only must record a known provenance")
            evidence = ref.get("evidence", [])
            report.require("INV-022", bool(evidence), f"{state} reference needs at least one evidence row")
            covered = set()
            for row in evidence:
                filename = row.get("filename")
                covered.add(filename)
                report.require("INV-022", filename in files, f"reference evidence names an unlisted file {filename!r}")
                meta = files.get(filename, {})
                report.require("INV-022", row.get("sha256") == meta.get("sha256"),
                               f"{filename}: evidence digest is stale")
                provenance = row.get("provenance")
                check_enum(provenance, "reference_provenance", f"evidence {filename}", "INV-022")
                report.require("INV-022", provenance == meta.get("provenance"),
                               f"{filename}: evidence provenance does not match the file contract")
                report.require("INV-022", row.get("authoritative_plan") == meta.get("authoritative_plan"),
                               f"{filename}: evidence authoritative_plan does not match the file contract")
                if provenance == "blocked_third_party":
                    report.require("INV-022", row.get("authoritative_plan") is False,
                                   f"{filename}: a third-party map may not be authoritative")
                    fact = str(row.get("visible_fact", "")).lower()
                    report.require("INV-022", "third-party" in fact or "night city" in fact,
                                   f"{filename}: visible_fact must identify the third-party Night City map")
                for field in ("visible_fact", "inference", "design_or_test"):
                    report.require("INV-022", isinstance(row.get(field), str) and len(row[field].strip()) >= 15,
                                   f"{filename}: {field} must be explicit")
                pose = row.get("camera_pose", {})
                for field in protocol["camera_pose_fields"]:
                    report.require("INV-022", field in pose, f"{filename}: camera_pose is missing {field}")
            for path in ref.get("assigned_images", []):
                report.require("INV-022", path in covered, f"assigned image {path} has no evidence row")
            for path in ref.get("mood_references", []):
                report.require("INV-022", path in covered, f"mood reference {path} has no evidence row")
        for doc_name, doc in (("spines", spines), ("ports", ports), ("schema", schema)):
            text = json.dumps(doc)
            report.require("INV-022", "data:image" not in text, f"{doc_name}: embedded image data is forbidden")

    # INV-025 write set: the frozen documents plus the district submission tree
    if inv("INV-025") and not args.fixture:
        wire_names = {d["id"].split(":")[-1] for d in districts}
        district_files = 0
        for path in sorted(args.plan_dir.iterdir()):
            if path.name in W0_WRITE_SET:
                report.require("INV-025", path.is_file(),
                               f"W0 write set: {path.name} must be a regular file")
                continue
            if path.name not in (W0_WRITE_TREE, W0_SURFACE_TREE):
                report.error("INV-025", f"unexpected file in the W0 write set: {path.name}")
                continue
            if not report.require("INV-025", path.is_dir(),
                                  f"W0 write set: {path.name} must be a directory"):
                continue
            if path.name == W0_SURFACE_TREE:
                names = set()
                for item in sorted(path.iterdir()):
                    names.add(item.name)
                    where = f"{W0_SURFACE_TREE}/{item.name}"
                    if not report.require("INV-025", item.is_file() and not item.is_symlink(),
                                          f"unexpected entry in the W0 write set: {where} "
                                          f"(nested directories are not allowed)"):
                        continue
                    report.require("INV-025", item.suffix == ".json",
                                   f"unexpected file type in the W0 write set: {where} (only .json)")
                report.require("INV-025", names == set(SURFACE_REQUIRED_FILES),
                               f"{W0_SURFACE_TREE}: expected exactly {list(SURFACE_REQUIRED_FILES)}, found {sorted(names)}")
                report.stats["surface_contract_files"] = len(names)
                continue
            for entry in sorted(path.iterdir()):
                if not report.require("INV-025", entry.is_dir() and not entry.is_symlink(),
                                      f"unexpected file in the W0 write set: {W0_WRITE_TREE}/{entry.name} "
                                      f"(only per-district directories belong here)"):
                    continue
                if not report.require("INV-025", entry.name in wire_names,
                                      f"unexpected district directory: {W0_WRITE_TREE}/{entry.name} "
                                      f"(no such district in the graph, expected one of {sorted(wire_names)})"):
                    continue
                names = set()
                for item in sorted(entry.iterdir()):
                    names.add(item.name)
                    where = f"{W0_WRITE_TREE}/{entry.name}/{item.name}"
                    if not report.require("INV-025", item.is_file() and not item.is_symlink(),
                                          f"unexpected entry in the W0 write set: {where} "
                                          f"(nested directories are not allowed)"):
                        continue
                    report.require("INV-025", item.suffix in DISTRICT_FILE_SUFFIXES,
                                   f"unexpected file type in the W0 write set: {where} "
                                   f"(allowed {list(DISTRICT_FILE_SUFFIXES)})")
                    district_files += 1
                report.require("INV-025", DISTRICT_REQUIRED_FILE in names,
                               f"{W0_WRITE_TREE}/{entry.name}: {DISTRICT_REQUIRED_FILE} is required")
        report.stats["district_files"] = district_files

    # INV-023 retired records
    if inv("INV-023"):
        for doc_name, doc in (("spines", spines), ("ports", ports)):
            for row in doc.get("retired", []):
                report.require("INV-023", bool(row.get("id")), f"{doc_name}: retired record without id")
                report.require("INV-023", isinstance(row.get("reason"), str) and row["reason"].strip(),
                               f"{doc_name}/{row.get('id')}: retired record needs a reason")
                report.require("INV-023", bool(row.get("replaced_by")), f"{doc_name}/{row.get('id')}: retired record needs replaced_by")

    # INV-024 deterministic ordering
    if inv("INV-024"):
        for name, rows in (("nodes", nodes), ("sockets", sockets), ("edges", edges), ("junctions", junctions),
                           ("structures", structures), ("crossings", crossings),
                           ("pairs", ports.get("pairs", [])), ("ports", ports.get("ports", []))):
            ids = ids_in_order(rows)
            report.require("INV-024", ids == sorted(ids), f"{name} must be sorted by id")
        report.require("INV-024", [(c["coord"][1], c["coord"][0]) for c in chunks]
                       == sorted((c["coord"][1], c["coord"][0]) for c in chunks),
                       "chunks must be sorted by (cz, cx)")
        for doc_name, doc in (("spines", spines), ("ports", ports)):
            report.require("INV-024", isinstance(doc.get("generated_by"), str) and doc["generated_by"],
                           f"{doc_name}: generated_by is required for reproducibility")
            report.require("INV-024", isinstance(doc.get("authored_utc"), str) and doc["authored_utc"],
                           f"{doc_name}: authored_utc is required for reproducibility")

    # INV-025 write set (checked above, after the reference protocol block)

    # INV-026 fixture relaxations
    if inv("INV-026"):
        if args.fixture:
            declared = set(schema["fixture_contract"]["relaxed_invariants"])
            report.require("INV-026", declared == set(report.skipped),
                           f"fixture relaxations {sorted(declared)} != skipped {sorted(report.skipped)}")

    # INV-027 known ledger defects
    if inv("INV-027") and fixture_doc:
        defects = spines.get("as_built", {}).get("known_defects", {})
        ledger_ids = [r["id"] for r in fixture_doc["ledger"]]
        counts = {}
        for lid in ledger_ids:
            counts[lid] = counts.get(lid, 0) + 1
        expected_dupes = sorted([{"id": k, "rows": v} for k, v in counts.items() if v > 1], key=lambda r: r["id"])
        fixture_ids = set(counts) | {s["id"] for s in fixture_doc["sockets"]} | {l["id"] for l in fixture_doc["lots"]}
        fixture_ids |= {p["id"] for p in fixture_doc["parking"]} | {s["id"] for s in fixture_doc["stops"]}
        expected_dangling = sorted(
            [{"from": r["id"], "target": r["target"], "class": r["class"],
              "resolves_in_fixture_collection": r["target"] in fixture_ids}
             for r in fixture_doc["ledger"] if r.get("target") and r["target"] not in counts],
            key=lambda r: (r["from"], r["target"]))
        report.require("INV-027", defects.get("ledger_rows") == len(ledger_ids),
                       "known_defects.ledger_rows does not match the fixture")
        report.require("INV-027", defects.get("ledger_unique_ids") == len(counts),
                       "known_defects.ledger_unique_ids does not match the fixture")
        report.require("INV-027", defects.get("duplicate_ids") == expected_dupes,
                       "known_defects.duplicate_ids does not match the fixture")
        report.require("INV-027", defects.get("dangling_targets") == expected_dangling,
                       "known_defects.dangling_targets does not match the fixture")
        report.require("INV-027", defects.get("binding_status") == "blocked_until_prerequisites_repaired",
                       "bindings must stay blocked until the ledger defects are repaired")
        wire = defects.get("mission_wire", {})
        report.require("INV-027", wire.get("canonical") == "flat mission_id and mission_phase"
                       and wire.get("status") == "open",
                       "mission wire canonical shape and open status must be recorded")
        prereqs = {i["id"] for i in schema["migration_prerequisites"]["items"]}
        report.require("INV-027", set(defects.get("prerequisite_ids", [])) == prereqs,
                       "known_defects must reference every migration prerequisite")

    # INV-028 binding contract
    if inv("INV-028"):
        contract = schema.get("binding_contract", {})
        report.require("INV-028", contract.get("owner") == "w4", "binding contract owner must be w4")
        report.require("INV-028", "not stored" in contract.get("canonical_table", ""),
                       "the canonical binding table must stay outside the W0 graph documents")
        for field in ("anchor_id", "surface_id", "envelope", "local_offset_m", "facing_yaw_deg", "approach_route_id"):
            report.require("INV-028", field in contract.get("row_fields", []), f"binding_contract.row_fields is missing {field}")
        report.require("INV-028", set(contract.get("envelope_values", [])) == {"hero", "city"},
                       "binding rows must declare hero or city envelope")
        report.require("INV-028", len(contract.get("rules", [])) >= 5, "binding_contract needs explicit rules")

    # INV-029 envelope reconciliation
    if inv("INV-029") and metamap:
        hero = metamap["hero_envelope"]
        hero_min, hero_max = hero["min"], hero["max"]
        report.require("INV-029", all(hero_min[i] >= city_min[i] and hero_max[i] <= city_max[i] for i in range(3)),
                       "hero envelope must stay inside the city envelope")
        defects = spines.get("as_built", {}).get("known_defects", {}).get("envelopes", {})
        report.require("INV-029", defects.get("hero", {}).get("min") == hero_min
                       and defects.get("hero", {}).get("max") == hero_max,
                       "known_defects.envelopes.hero does not match metamap.hero_envelope")
        report.require("INV-029", defects.get("city", {}).get("min") == city_min
                       and defects.get("city", {}).get("max") == city_max,
                       "known_defects.envelopes.city does not match the frame")
        report.require("INV-029", defects.get("hero_contained_in_city") is True,
                       "known_defects must record that hero is contained in city")
        for d in districts:
            for env in d.get("envelopes", []):
                r = rect_of(env)
                report.require("INV-029", r[0] >= city_min[0] and r[1] >= city_min[2]
                               and r[2] <= city_max[0] and r[3] <= city_max[2],
                               f"{d['id']}: district envelope escapes the city bounds")

    # INV-030 edge metrics: no zero-length surface, no non-positive width
    if inv("INV-030"):
        for e in edges:
            where = f"edge {e.get('id')}"
            length = e.get("length_m")
            if isinstance(length, (int, float)) and math.isfinite(length):
                report.require("INV-030", length > 0.0, f"{where}: length_m {length} is not positive (zero-length edge)")
                report.require("INV-030", length >= MIN_EDGE_LENGTH_M,
                               f"{where}: length_m {length:.3f} m is below the {MIN_EDGE_LENGTH_M} m minimum")
            ctrl = e.get("controls_x_y_z_m") or []
            if len(ctrl) >= 2:
                segments = [xz_len(a, b) for a, b in zip(ctrl, ctrl[1:])]
                total = sum(segments)
                report.require("INV-030", total > 0.0, f"{where}: controls trace no horizontal length")
                shortest = min(segments)
                report.require("INV-030", shortest >= MIN_SEGMENT_LENGTH_M,
                               f"{where}: shortest control segment is {shortest:.3f} m, a zero-length segment")
            width = e.get("width_m")
            ok = isinstance(width, (int, float)) and math.isfinite(width)
            report.require("INV-030", ok, f"{where}: width_m {width!r} is not a finite number")
            if ok:
                report.require("INV-030", width > 0.0, f"{where}: width_m {width} is not positive")
            thickness = e.get("thickness_m")
            if isinstance(thickness, (int, float)):
                report.require("INV-030", thickness > 0.0, f"{where}: thickness_m {thickness} is not positive")

    # INV-031 one named surface per edge, compatible with the edge mode
    if inv("INV-031"):
        surface_owner: dict[str, list[str]] = {}
        for e in edges:
            where = f"edge {e.get('id')}"
            surface = e.get("surface")
            if not report.require("INV-031", isinstance(surface, str) and bool(surface.strip()),
                                  f"{where}: missing surface id"):
                continue
            report.require("INV-031", bool(SURFACE_GRAMMAR.match(surface)),
                           f"{where}: surface {surface!r} is not a namespaced hk026:surface id")
            kind = e.get("surface_kind")
            allowed = SURFACE_KINDS_BY_MODE.get(e.get("mode"))
            report.require("INV-031", allowed is None or kind in allowed,
                           f"{where}: surface_kind {kind!r} contradicts mode {e.get('mode')!r} "
                           f"(allowed {sorted(allowed) if allowed else 'any'})")
            surface_owner.setdefault(surface, []).append(str(e.get("id")))
        for surface, owners in sorted(surface_owner.items()):
            report.require("INV-031", len(owners) == 1,
                           f"surface {surface} is shared by edges {sorted(owners)}")
        report.stats["surfaces"] = len(surface_owner)

    # INV-032 sockets are bound back to exactly one edge endpoint
    if inv("INV-032"):
        claims: dict[str, list[str]] = {}
        for e in edges:
            for key in ("from_socket", "to_socket"):
                sid = e.get(key)
                if isinstance(sid, str):
                    claims.setdefault(sid, []).append(f"{e.get('id')}.{key}")
        for sid, owners in sorted(claims.items()):
            report.require("INV-032", len(owners) == 1,
                           f"socket {sid} is claimed by {len(owners)} edge endpoints {sorted(owners)}")
        for s in sockets:
            where = f"socket {s.get('id')}"
            check_enum(s.get("mode"), "mode", where, "INV-032")
            edge = edge_by_id.get(s.get("edge_id"))
            if not report.require("INV-032", edge is not None,
                                  f"{where}: edge {s.get('edge_id')!r} does not resolve (dangling socket)"):
                continue
            keys = [k for k in ("from_socket", "to_socket") if edge.get(k) == s.get("id")]
            if not report.require("INV-032", len(keys) == 1,
                                  f"{where}: {edge.get('id')} does not name it as from_socket or to_socket "
                                  f"(dangling socket)"):
                continue
            key = keys[0]
            node_key, control_index = ("from_node", 0) if key == "from_socket" else ("to_node", -1)
            report.require("INV-032", s.get("node_id") == edge.get(node_key),
                           f"{where}: node {s.get('node_id')!r} != {edge.get('id')} {node_key} "
                           f"{edge.get(node_key)!r}")
            ctrl = edge.get("controls_x_y_z_m") or []
            if ctrl:
                gap = math.dist(s.get("pos", [0.0, 0.0, 0.0]), ctrl[control_index])
                report.require("INV-032", gap <= limits["endpoint_position_tolerance_m"],
                               f"{where}: is {gap:.3f} m from the {key} control point")

    # INV-033 edge mode and level agree with its endpoint nodes
    if inv("INV-033"):
        for e in edges:
            where = f"edge {e.get('id')}"
            levels = []
            for key, node_key in (("from_socket", "from_node"), ("to_socket", "to_node")):
                sock = socket_by_id.get(e.get(key))
                if sock is not None:
                    report.require("INV-033", sock.get("mode") == e.get("mode"),
                                   f"{where}: {key} mode {sock.get('mode')!r} contradicts edge mode {e.get('mode')!r}")
                node = node_by_id.get(e.get(node_key))
                if node is not None:
                    levels.append(node.get("level"))
            endpoint_levels = set(levels)
            if e.get("mode") in LINK_MODES:
                report.require("INV-033", len(endpoint_levels) == 2,
                               f"{where}: a {e.get('mode')} must join two levels, found {sorted(endpoint_levels)}")
                report.require("INV-033", e.get("level") in endpoint_levels,
                               f"{where}: level {e.get('level')!r} is not an endpoint level {sorted(endpoint_levels)}")
            else:
                outside = endpoint_levels - {e.get("level"), "ground"}
                report.require("INV-033", not outside,
                               f"{where}: endpoint levels {sorted(outside)} are neither the edge level "
                               f"{e.get('level')!r} nor the ground datum")
                report.require("INV-033", len(endpoint_levels) == 1
                               or (e.get("max_abs_grade_pct") or 0.0) > 0.0,
                               f"{where}: endpoints sit on {sorted(endpoint_levels)} but the edge is flat, "
                               f"so the level change is contradicted")

    # INV-034 grade continuity where a port meets the edge
    if inv("INV-034"):
        breaks = 0
        for p in port_rows:
            where = f"port {p.get('id')}"
            edge = edge_by_id.get(p.get("edge_id"))
            if edge is None:
                continue
            stations = edge.get("stations_m") or []
            grades = edge.get("grades_pct") or []
            station = p.get("station_m")
            if len(stations) < 3 or len(grades) != len(stations) - 1 or not isinstance(station, (int, float)):
                continue
            for i in range(1, len(stations) - 1):
                if abs(station - stations[i]) > PORT_GRADE_BREAK_TOL_M:
                    continue
                step = abs(grades[i] - grades[i - 1])
                if step <= limits["grade_tolerance_pct"]:
                    continue
                breaks += 1
                message = (f"{where}: sits on a {step:.2f}% grade break at station {stations[i]:.2f} m "
                           f"({grades[i - 1]:.2f}% -> {grades[i]:.2f}%)")
                vehicle = p.get("mode") in VEHICLE_MODES or "vehicle" in (edge.get("traversal_mask") or [])
                if vehicle:
                    report.error("INV-034", message + "; a vehicle-bearing port needs one continuous grade")
                else:
                    report.warn(message + f"; pedestrian {edge.get('mode')} resolves it at a landing, "
                                          f"P1/W1 must confirm the landing is authored")
        report.stats["grade_breaks_at_ports"] = breaks

    # v0.2.7 Wave 0 A1 surface ownership: INV-035..INV-039
    surface_index = surface_detail = surface_exceptions = material_doc = None
    if not args.fixture:
        try:
            surface_index = load(args.plan_dir / W0_SURFACE_TREE / "index.json")
            surface_detail = load(args.plan_dir / W0_SURFACE_TREE / "surfaces.json")
            surface_exceptions = load(args.plan_dir / W0_SURFACE_TREE / "exceptions.json")
            material_doc = load(args.plan_dir / W0_SURFACE_TREE / "material_families.json")
        except (OSError, json.JSONDecodeError) as exc:
            report.error("INV-035", f"surface ownership documents unavailable: {exc}")

    if surface_index and surface_detail and surface_exceptions and material_doc:
        grid_step = max(0.5, float(args.grid_step))
        so_enums = schema["enums"]
        allowed_kinds = set(so_enums["surface_ownership_kind"])
        allowed_families = set(so_enums["material_family"])
        allowed_support = set(so_enums["support_surface_kind"])
        allowed_exceptions = set(so_enums["exception_kind"])
        kind_to_family = material_doc.get("kind_to_family", {})
        families = material_doc.get("families", {})
        surfaces = surface_detail.get("surfaces", [])
        blocks = surface_index.get("blocks", [])
        junction_aprons = surface_detail.get("junction_aprons", [])
        thresholds = surface_detail.get("thresholds", [])
        doors = surface_detail.get("doors", [])
        so_edges = surface_detail.get("edges", [])
        owners = surface_index.get("owners", [])
        supports = surface_index.get("support_surfaces", [])
        hlod_rows = surface_detail.get("hlod_context", [])
        street_envelopes = surface_index.get("street_envelopes", [])
        ids_doc = surface_index.get("ids", {})
        surface_by_id = {s.get("id"): s for s in surfaces}
        owner_by_id = {o.get("id"): o for o in owners}
        support_by_id = {s.get("id"): s for s in supports}
        door_by_id = {d.get("id"): d for d in doors}
        so_edge_by_id = {e.get("id"): e for e in so_edges}
        block_by_id = {b.get("id"): b for b in blocks}

        if inv("INV-035"):
            report.require("INV-035", surface_index.get("doc") == "surfaces_index",
                           "surfaces/index.json doc must be surfaces_index")
            report.require("INV-035", surface_detail.get("doc") == "surfaces",
                           "surfaces/surfaces.json doc must be surfaces")
            report.require("INV-035", surface_exceptions.get("doc") == "surface_exceptions",
                           "surfaces/exceptions.json doc must be surface_exceptions")
            report.require("INV-035", material_doc.get("doc") == "material_families",
                           "surfaces/material_families.json doc must be material_families")
            for doc_name, doc in (("index", surface_index), ("surfaces", surface_detail),
                                  ("exceptions", surface_exceptions), ("materials", material_doc)):
                report.require("INV-035", doc.get("contract_revision") == 3,
                               f"surfaces/{doc_name}: contract_revision must be 3")
            report.require("INV-035", surface_index.get("ids") == surface_detail.get("ids"),
                           "index and detail documents must publish the same ID registry")
            report.require("INV-035", surface_index.get("slice") == surface_detail.get("slice"),
                           "index and detail documents must publish the same slice")
            report.require("INV-035", set(kind_to_family) == allowed_kinds,
                           f"material kind_to_family keys {sorted(kind_to_family)} != {sorted(allowed_kinds)}")
            report.require("INV-035", set(families) == allowed_families,
                           f"material families {sorted(families)} != {sorted(allowed_families)}")

            seen_surface_ids = set()
            for s in surfaces:
                where = f"surface {s.get('id')}"
                if not fields(s, schema["required_fields"]["surface"], where, "INV-035"):
                    continue
                report.require("INV-035", s["id"] not in seen_surface_ids,
                               f"{where}: duplicate surface id")
                seen_surface_ids.add(s["id"])
                check_enum(s.get("kind"), "surface_ownership_kind", where, "INV-035")
                check_enum(s.get("exposure"), "surface_exposure", where, "INV-035")
                check_enum(s.get("level"), "level", where, "INV-035")
                report.require("INV-035", s.get("owner_id") in owner_by_id,
                               f"{where}: owner {s.get('owner_id')!r} does not resolve")
                report.require("INV-035", s.get("material_family") in allowed_families,
                               f"{where}: material family {s.get('material_family')!r} is not declared")
                report.require("INV-035", s.get("material_family") == kind_to_family.get(s.get("kind")),
                               f"{where}: material family does not match kind {s.get('kind')!r}")
                report.require("INV-035", s.get("support_surface") in support_by_id,
                               f"{where}: support surface {s.get('support_surface')!r} does not resolve")
                support = support_by_id.get(s.get("support_surface"))
                if support:
                    report.require("INV-035", support.get("kind") in SUPPORT_KINDS_BY_SURFACE.get(s.get("kind"), set()),
                                   f"{where}: support kind {support.get('kind')!r} cannot carry {s.get('kind')!r}")
                    report.require("INV-035", support.get("level") == s.get("level"),
                                   f"{where}: support level {support.get('level')!r} != surface level {s.get('level')!r}")
                poly = s.get("polygon_xz") or []
                report.require("INV-035", len(poly) >= 3 and polygon_area(poly) > 0,
                               f"{where}: polygon_xz needs 3+ points and positive area")
                src = s.get("source_polygon") or {}
                report.require("INV-035", isinstance(src.get("ref"), str) and src["ref"].startswith("hk026:"),
                               f"{where}: source_polygon.ref must be a namespaced source")
                report.require("INV-035", src.get("polygon_xz") == poly,
                               f"{where}: source polygon must be the same polygon the surface renders")

            for b in blocks:
                where = f"block {b.get('id')}"
                if not fields(b, schema["required_fields"]["block"], where, "INV-035"):
                    continue
                check_enum(b.get("district"), "district", where, "INV-035")
                report.require("INV-035", set(b.get("required_kinds", [])) == allowed_kinds,
                               f"{where}: every buildable block must require all seven surface kinds")
                poly = b.get("polygon_xz") or []
                report.require("INV-035", len(poly) >= 3 and polygon_area(poly) > 0,
                               f"{where}: block polygon needs 3+ points and positive area")
                block_surfs = [s for s in surfaces if s.get("block_id") == b.get("id")]
                report.require("INV-035", bool(block_surfs) or not b.get("buildable"),
                               f"{where}: a buildable block has no owned surfaces")
                for s in block_surfs:
                    report.require("INV-035", polygon_within(s.get("polygon_xz", []), poly),
                                   f"{where}: surface {s.get('id')} escapes the block polygon")
                for pid in b.get("parcel_ids", []):
                    report.require("INV-035", any(p.get("parcel_id") == pid for p in b.get("plot_limits", [])),
                                   f"{where}: parcel {pid} has no plot limit")
                present = {s.get("kind") for s in block_surfs}
                report.require("INV-035", not b.get("buildable") or present == allowed_kinds,
                               f"{where}: buildable kinds {sorted(present)} do not cover {sorted(allowed_kinds)}")
                hero = schema["frame"]["hero_envelope_m"]
                bx0, bz0, bx1, bz1 = polygon_bbox(poly)
                overlap = not (bx1 <= hero["min"][0] or bx0 >= hero["max"][0]
                               or bz1 <= hero["min"][2] or bz0 >= hero["max"][2])
                report.require("INV-035", b.get("hero_control") is False and not overlap,
                               f"{where}: the slice must sit outside the hero control envelope")
                report.require("INV-035", polygon_within(poly, [[city_min[0], city_min[2]], [city_max[0], city_min[2]],
                                                                [city_max[0], city_max[2]], [city_min[0], city_max[2]]]),
                               f"{where}: block escapes the city envelope")

            hero_controls = surface_index.get("hero_controls", [])
            hero_expected = {"hk026:chunk:-1,-1", "hk026:chunk:0,-1",
                             "hk026:chunk:-1,0", "hk026:chunk:0,0"}
            report.require("INV-035", len(hero_controls) == 4,
                           f"hero controls must record exactly four chunks, found {len(hero_controls)}")
            report.require("INV-035", {h.get("chunk_id") for h in hero_controls} == hero_expected,
                           "hero controls must name the four central hero chunks")
            for h in hero_controls:
                report.require("INV-035", h.get("geometry_unchanged") is True
                               and h.get("surfaces_emitted") is False,
                               f"hero control {h.get('chunk_id')}: geometry and proposed surfaces must stay unchanged")
            block_chunks = {c for b in blocks for c in b.get("chunks", [])}
            expected_nonhero = {c.get("id") for c in chunks} - hero_expected
            report.require("INV-035", block_chunks == expected_nonhero,
                           f"chunk coverage is {len(block_chunks)} blocks, expected all {len(expected_nonhero)} non-hero chunks")
            hero_env = schema["frame"]["hero_envelope_m"]
            for s in surfaces:
                bx0, bz0, bx1, bz1 = polygon_bbox(s.get("polygon_xz", []))
                if not (bx1 <= hero_env["min"][0] or bx0 >= hero_env["max"][0]
                        or bz1 <= hero_env["min"][2] or bz0 >= hero_env["max"][2]):
                    report.error("INV-035", f"surface {s.get('id')} enters the hero control envelope")
                    break

            expected_ids = {
                "surfaces": sorted(s.get("id") for s in surfaces),
                "owners": sorted(o.get("id") for o in owners),
                "parcels": sorted({p for b in blocks for p in b.get("parcel_ids", [])}),
                "edges": sorted(e.get("id") for e in so_edges),
                "doors": sorted(d.get("id") for d in doors),
                "blocks": sorted(b.get("id") for b in blocks),
                "exceptions": sorted(e.get("id") for e in surface_exceptions.get("exceptions", [])),
            }
            for key, expected in expected_ids.items():
                report.require("INV-035", ids_doc.get(key) == expected,
                               f"ids.{key} does not match the records ({len(expected)} expected)")

            # A 1 m grid over each block: no uncovered cell and no anonymous
            # residual paving inside a claimed street envelope.
            grid_uncovered = 0
            grid_fallback = 0
            for b in blocks:
                poly = b.get("polygon_xz") or []
                if len(poly) < 3:
                    continue
                bx0, bz0, bx1, bz1 = polygon_bbox(poly)
                uncovered, anonymous = [], []
                block_surfs = [s for s in surfaces if s.get("block_id") == b.get("id")]
                envelopes = b.get("walkable_envelopes", [])
                x = bx0 + grid_step * 0.37
                while x < bx1:
                    z = bz0 + grid_step * 0.37
                    while z < bz1:
                        if point_in_polygon(x, z, poly):
                            hits = [s for s in block_surfs if surface_contains(s, x, z)]
                            if not hits:
                                uncovered.append((round(x, 2), round(z, 2)))
                            else:
                                in_envelope = any(envelope_contains(e, x, z) for e in envelopes)
                                if in_envelope and all(s.get("kind") == "residual_terrain" for s in hits):
                                    anonymous.append((round(x, 2), round(z, 2)))
                        z += grid_step
                    x += grid_step
                report.require("INV-035", not uncovered,
                               f"{b.get('id')}: {len(uncovered)} uncovered block cells, first {uncovered[:4]}")
                report.require("INV-035", not anonymous,
                               f"{b.get('id')}: {len(anonymous)} walkable street cells render as residual terrain, "
                               f"first {anonymous[:4]}")
                grid_uncovered += len(uncovered)
                grid_fallback += len(anonymous)
                report.stats["surface_kinds"] = sorted({s.get("kind") for s in surfaces})
                report.stats["surfaces"] = len(surfaces)
                report.stats["surface_owners"] = len(owners)
            report.stats["unowned_cells"] = grid_uncovered
            report.stats["fallback_cells"] = grid_fallback

            for row in hlod_rows:
                where = f"hlod {row.get('id')}"
                if not fields(row, schema["required_fields"]["hlod_context"], where, "INV-035"):
                    continue
                src = surface_by_id.get(row.get("source_surface_id"))
                report.require("INV-035", src is not None,
                               f"{where}: source surface {row.get('source_surface_id')!r} does not resolve")
                if src:
                    report.require("INV-035", row.get("polygon_xz") == src.get("polygon_xz"),
                                   f"{where}: far ground must reuse the source surface polygon, not a strip")
                    report.require("INV-035", (row.get("holes_xz") or []) == (src.get("holes_xz") or []),
                                   f"{where}: far ground must reuse the source surface holes")
                    report.require("INV-035", row.get("material_family") == src.get("material_family"),
                                   f"{where}: far material must match the source surface family")
            all_surface_ids = {s.get("id") for s in surfaces}
            report.require("INV-035", {row.get("source_surface_id") for row in hlod_rows} == all_surface_ids,
                           "hlod_context must contain exactly one row per owned surface")
            report.require("INV-035", not any("strip" in str(row.get("id", "")).lower() for row in hlod_rows),
                           "hlod_context must not author parallel context strips")

        if inv("INV-036"):
            for b in blocks:
                poly = b.get("polygon_xz") or []
                if len(poly) < 3:
                    continue
                bx0, bz0, bx1, bz1 = polygon_bbox(poly)
                double = []
                block_surfs = [s for s in surfaces if s.get("block_id") == b.get("id")]
                x = bx0 + grid_step * 0.37
                while x < bx1:
                    z = bz0 + grid_step * 0.37
                    while z < bz1:
                        if point_in_polygon(x, z, poly):
                            owners_here = {s.get("owner_id") for s in block_surfs
                                           if s.get("exposure") == "exposed" and surface_contains(s, x, z)}
                            if len(owners_here) > 1:
                                double.append((round(x, 2), round(z, 2), sorted(owners_here)))
                        z += grid_step
                    x += grid_step
                report.require("INV-036", not double,
                               f"{b.get('id')}: {len(double)} cells expose two owners at the same level, "
                               f"first {double[:3]}")

        if inv("INV-037"):
            for t in thresholds:
                where = f"threshold {t.get('id')}"
                if not fields(t, schema["required_fields"]["threshold"], where, "INV-037"):
                    continue
                surface = surface_by_id.get(t.get("surface_id"))
                sidewalk = surface_by_id.get(t.get("joins_sidewalk"))
                door = door_by_id.get(t.get("door_id"))
                report.require("INV-037", surface is not None and surface.get("kind") == "threshold",
                               f"{where}: surface does not resolve to a threshold")
                report.require("INV-037", sidewalk is not None and sidewalk.get("kind") == "sidewalk",
                               f"{where}: joins_sidewalk does not resolve to a sidewalk")
                report.require("INV-037", door is not None, f"{where}: door does not resolve")
                if surface and sidewalk:
                    report.require("INV-037", surface.get("block_id") == sidewalk.get("block_id"),
                                   f"{where}: threshold and sidewalk must belong to one block")
                    report.require("INV-037", surface.get("level") == sidewalk.get("level") == t.get("level"),
                                   f"{where}: threshold, sidewalk and record must share one level")
                    joined = shared_edge_length(surface.get("polygon_xz", []), sidewalk.get("polygon_xz", []))
                    touching = polygons_touch(surface.get("polygon_xz", []), sidewalk.get("polygon_xz", []))
                    report.require("INV-037", joined >= THRESHOLD_JOIN_MIN_M or touching,
                                   f"{where}: threshold is not joined to its sidewalk "
                                   f"(shared edge {joined:.2f} m, minimum {THRESHOLD_JOIN_MIN_M} m)")
                if door and surface:
                    report.require("INV-037", door.get("approach_surface_id") == surface.get("id"),
                                   f"{where}: door approach surface does not resolve back to this threshold")
                    report.require("INV-037", door.get("level") == surface.get("level"),
                                   f"{where}: door and threshold levels disagree")
                    if door.get("cross_chunk"):
                        from_chunk = door.get("reached_from_chunk")
                        if from_chunk in {c.get("id") for c in chunks} and door.get("chunk") in {c.get("id") for c in chunks}:
                            from_row = next(c for c in chunks if c.get("id") == from_chunk)
                            to_row = next(c for c in chunks if c.get("id") == door.get("chunk"))
                            boundary = 128.0 * max(from_row["coord"][0], to_row["coord"][0])
                            report.require("INV-037", from_row["coord"] != to_row["coord"]
                                           and abs(door.get("boundary_x_m", 0) - boundary) <= 0.01,
                                           f"{where}: cross-chunk door must name the x={boundary} chunk boundary")
                        report.require("INV-037", door.get("reached_from_chunk") != door.get("chunk"),
                                       f"{where}: cross-chunk door cannot be reached from its own chunk")

        if inv("INV-038"):
            apron_ids = set()
            for b in blocks:
                block_poly = b.get("polygon_xz") or []
                plots = {p.get("parcel_id"): p.get("polygon_xz", []) for p in b.get("plot_limits", [])}
                for plot in b.get("plot_limits", []):
                    report.require("INV-038", polygon_area(plot.get("polygon_xz", []) or [[0, 0]]) > 0,
                                   f"{b.get('id')}: plot limit for {plot.get('parcel_id')} has no area")
                    report.require("INV-038", polygon_within(plot.get("polygon_xz", []), block_poly),
                                   f"{b.get('id')}: plot limit for {plot.get('parcel_id')} escapes the block")
                for apron in b.get("aprons", []):
                    where = f"apron {apron.get('id')}"
                    report.require("INV-038", apron.get("id") not in apron_ids, f"{where}: duplicate apron id")
                    apron_ids.add(apron.get("id"))
                    plot = plots.get(apron.get("parcel_id"))
                    report.require("INV-038", plot is not None,
                                   f"{where}: parcel {apron.get('parcel_id')!r} has no plot limit")
                    poly = apron.get("polygon_xz") or []
                    report.require("INV-038", len(poly) >= 3 and polygon_area(poly) > 0,
                                   f"{where}: apron polygon needs 3+ points and positive area")
                    if plot:
                        report.require("INV-038", polygon_within(poly, plot),
                                       f"{where}: apron extends beyond its plot limit")
                    report.require("INV-038", polygon_within(poly, block_poly),
                                   f"{where}: apron escapes the slice block")
            intersections = set()
            for j in junction_aprons:
                where = f"junction apron {j.get('id')}"
                if not fields(j, schema["required_fields"]["junction_apron"], where, "INV-038"):
                    continue
                report.require("INV-038", j.get("built_once") is True, f"{where}: must be built once")
                report.require("INV-038", j.get("intersection_id") not in intersections,
                               f"{where}: a second apron is authored for {j.get('intersection_id')!r}")
                intersections.add(j.get("intersection_id"))
                surface = surface_by_id.get(j.get("surface_id"))
                report.require("INV-038", surface is not None and surface.get("kind") == "carriageway",
                               f"{where}: surface must resolve to a carriageway surface")
                if surface:
                    report.require("INV-038", surface.get("polygon_xz") == j.get("polygon_xz"),
                                   f"{where}: apron polygon must equal its surface polygon")
                report.require("INV-038", len(j.get("support_edge_ids", [])) >= 2,
                               f"{where}: a junction apron joins at least two edges")
                for eid in j.get("support_edge_ids", []):
                    report.require("INV-038", eid in edge_by_id or eid in so_edge_by_id,
                                   f"{where}: support edge {eid!r} does not resolve")
                for b in blocks:
                    if polygon_within(j.get("polygon_xz", []), b.get("polygon_xz", [])):
                        break
                else:
                    report.error("INV-038", f"{where}: apron escapes every slice block")

        if inv("INV-039"):
            wire_names = {d["id"].split(":")[-1] for d in districts}
            district_sites = set()
            for d in districts:
                root = args.plan_dir / W0_WRITE_TREE / d["id"].split(":")[-1] / "district.json"
                if root.is_file():
                    doc = load(root)
                    district_sites |= {p.get("id") for p in doc.get("parcels", [])}
                    district_sites |= {o.get("id") for o in doc.get("open_space", [])}
            district_sites |= {c.get("id") for c in chunks}
            district_area = {}
            for d in districts:
                rects = [rect_of(e) for e in d.get("envelopes", [])]
                district_area[d["id"].split(":")[-1]] = sum(max(0.0, r[2] - r[0]) * max(0.0, r[3] - r[1])
                                                            for r in rects)
            for e in surface_exceptions.get("exceptions", []):
                where = f"exception {e.get('id')}"
                if not fields(e, schema["required_fields"]["exception"], where, "INV-039"):
                    continue
                check_enum(e.get("kind"), "exception_kind", where, "INV-039")
                report.require("INV-039", isinstance(e.get("reason"), str) and len(e["reason"].strip()) >= 20,
                               f"{where}: reason must be explicit")
                report.require("INV-039", isinstance(e.get("reviewer"), str) and len(e["reviewer"].strip()) >= 3,
                               f"{where}: reviewer must be named")
                report.require("INV-039", isinstance(e.get("reviewed_at"), str) and len(e["reviewed_at"]) >= 10,
                               f"{where}: reviewed_at must be dated")
                report.require("INV-039", e.get("bounded") is True and e.get("blanket") is False,
                               f"{where}: a named bounded exception is required, not a blanket waiver")
                report.require("INV-039", e.get("status") == "active", f"{where}: status must be active")
                report.require("INV-039", e.get("site") in district_sites,
                               f"{where}: site {e.get('site')!r} is not a real district parcel, open space or chunk")
                report.require("INV-039", set(e.get("districts", [])) <= wire_names and bool(e.get("districts")),
                               f"{where}: districts must name one or more wire districts")
                extent = e.get("extent") or {}
                poly = extent.get("polygon_xz") or []
                report.require("INV-039", len(poly) >= 3 and polygon_area(poly) > 0,
                               f"{where}: extent polygon needs 3+ points and positive area")
                measured = polygon_area(poly) if len(poly) >= 3 else 0.0
                declared = extent.get("area_m2", -1)
                report.require("INV-039", isinstance(declared, (int, float))
                               and abs(measured - declared) <= max(1.0, measured * 0.01),
                               f"{where}: declared area {declared} != measured {measured:.1f} m2")
                report.require("INV-039", all(city_min[0] <= x <= city_max[0] and city_min[2] <= z <= city_max[2]
                                              for x, z in poly),
                               f"{where}: extent escapes the city envelope")
                for name in e.get("districts", []):
                    report.require("INV-039", measured < district_area.get(name, 0.0),
                                   f"{where}: extent covers the whole {name} district")
                for s in surfaces:
                    src = s.get("source_polygon") or {}
                    if src.get("ref") == e.get("id"):
                        report.require("INV-039", polygon_within(s.get("polygon_xz", []), poly),
                                       f"{where}: surface {s.get('id')} escapes the exception extent")
            report.stats["exceptions"] = len(surface_exceptions.get("exceptions", []))
            report.stats["hlod_context"] = len(hlod_rows)

    # Summary stats
    report.stats.update({
        "edges": len(edges), "nodes": len(nodes), "sockets": len(sockets),
        "junctions": len(junctions), "structures": len(structures), "crossings": len(crossings),
        "pairs": len(ports.get("pairs", [])), "ports": len(port_rows),
    })

    payload = {
        "ok": report.ok(),
        "errors": report.errors,
        "warnings": report.warnings,
        "skipped_invariants": report.skipped,
        "stats": report.stats,
        "documents": {
            "schema": str((args.fixture and SCHEMA_FALLBACK) or args.plan_dir / "schema.json"),
            "spines": str(args.fixture or args.plan_dir / "spines.json"),
            "ports": str(args.fixture or args.plan_dir / "ports.json"),
        },
    }
    if args.json:
        print(json.dumps(payload, indent=2, sort_keys=True))
    else:
        print("W0 plan_v0217 validation")
        print(f"  documents : {payload['documents']}")
        print(f"  stats     : {json.dumps(report.stats, sort_keys=True)}")
        print(f"  skipped   : {report.skipped or 'none'}")
        for err in report.errors:
            print(f"  ERROR {err['invariant']}: {err['message']}")
        for warning in report.warnings:
            print(f"  WARN  {warning}")
        print("  result    :", "OK" if report.ok() else f"{len(report.errors)} error(s)")
    return 0 if report.ok() else 1


if __name__ == "__main__":
    sys.exit(main())
