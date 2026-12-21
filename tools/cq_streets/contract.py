#!/usr/bin/env python3
"""Schema v1 of the Chongqing street document, mirrored in Python.

``crates/GTCSA/src/city_chunks/cq_street_contract.rs`` is the authority (commit
2221b5e).  This module exists so the producer can refuse a bad bake before it is
written, and so ``bake --check`` can prove the committed artifact is the one the
current sources produce.  It mirrors, field by field:

* the wire order of every struct (serde serialises in declaration order);
* ``StreetDocument::validate`` and its stable error codes;
* ``StreetDocument::bake`` / ``canonicalize`` (1 mm quantization, sorted arrays,
  rings rotated to their lexicographically smallest vertex);
* ``serde_json::to_string_pretty`` formatting, two-space indent, one array
  element per line, shortest round-tripping ``f32`` decimals — so the artifact is
  byte-identical to what the Rust writer would produce from the same content.

Anything that differs between the two writers shows up as a ``--check`` diff,
which is how the handoff keeps the frozen schema honest.
"""

from __future__ import annotations

import struct
from dataclasses import dataclass

SCHEMA_VERSION = 1
FRAME = "cq_slice_xz_m"
BOUNDARY_PORT_PREFIX = "b:"
STATION_EPS_M = 0.001
MIN_SEGMENT_M = 0.01
STOP_LINE_MIN_UPSTREAM_M = 1.0
FRONTAGE_CLEAR_MIN_M = 1.8
DOOR_Y_TOLERANCE_M = 1.2
CQ_WORLD_X_M = (-896.0, 1536.0)
CQ_WORLD_Z_M = (-384.0, 1664.0)
CQ_WORLD_Y_M = (100.0, 400.0)
DEGREE_SUSPICION_M = 180.0

ACCESS_ORDER = {"walk": 0, "drive": 1}
ENVELOPE_PURPOSE_ORDER = {
    "road": 0,
    "walkway": 1,
    "plaza": 2,
    "landmark": 3,
    "tree_pit": 4,
    "door": 5,
    "crossing": 6,
    "signal_visibility": 7,
}

DOCUMENT_FIELDS = (
    "schema",
    "doc",
    "frame",
    "source_manifest",
    "note",
    "coverage",
    "names",
    "sections",
    "junctions",
    "frontages",
    "name_runs",
    "envelopes",
    "crossings",
    "data_gaps",
)
SECTION_FIELDS = (
    "id",
    "parent",
    "from",
    "to",
    "surface_id",
    "layer",
    "access",
    "xyz_m",
    "station0_m",
    "width_m",
    "width_source",
    "material",
    "forward_lanes",
    "backward_lanes",
    "oneway",
    "name_id",
    "clipped",
)
NAME_FIELDS = ("id", "zh", "en", "source", "kind")
COVERAGE_FIELDS = ("polygon_xz", "crossing_ways")
JUNCTION_FIELDS = ("id", "surface_id", "layer", "approaches", "allowed_turns", "footprint_xz")
APPROACH_FIELDS = ("id", "section_id", "end", "movement_group", "stop_station_m")
TURN_FIELDS = ("from", "to")
FRONTAGE_FIELDS = (
    "lot_id",
    "section_id",
    "side",
    "s0_m",
    "s1_m",
    "door_y_m",
    "clear_zone_m",
    "sign_name_id",
)
NAME_RUN_FIELDS = ("name_id", "section_ids", "bounds_xz", "levels", "priority")
ENVELOPE_FIELDS = ("surface_id", "polygon_xz", "y_min_m", "y_max_m", "purpose")
CROSSING_FIELDS = ("node_id", "x_m", "z_m", "section_id", "station_m", "kind", "way_id")
DATA_GAP_FIELDS = ("id", "status", "detail")


# ---------------------------------------------------------------------------
# Numbers: 1 mm quantization and serde_json-compatible printing
# ---------------------------------------------------------------------------


def f32(value: float) -> float:
    """Round-trip a Python float through IEEE binary32."""
    return struct.unpack("<f", struct.pack("<f", float(value)))[0]


def q3(value: float) -> float:
    """Quantize to 1 mm the way the Rust ``q3`` does, ``-0.0`` folded to ``0.0``."""
    quantized = f32(round(f32(f32(value) * 1000.0)) / 1000.0)
    return 0.0 if quantized == 0.0 else quantized


def _shortest_f32(value: float) -> str:
    """Shortest fixed-point decimal that parses back to exactly this binary32.

    Fixed notation matches what ``serde_json`` writes for the magnitudes a
    street document contains (quantized to 1 mm, so 0.001 .. a few thousand);
    ryu only switches to exponent form below 1e-4, which quantization cannot
    reach without becoming zero.
    """
    target = f32(value)
    for decimals in range(0, 10):
        text = f"{target:.{decimals}f}"
        if f32(float(text)) == target:
            return text
    return format(target, ".9f")


def format_f32(value: float) -> str:
    """``ryu``-compatible float text: ``300.0``, ``-12.345``, ``0.001``."""
    value = f32(value)
    if value == 0.0:
        return "0.0"
    text = _shortest_f32(value)
    if "e" in text or "E" in text:
        mantissa, exponent = text.lower().split("e")
        return f"{mantissa}e{int(exponent)}"
    if "." not in text:
        text += ".0"
    return text


def _dump(value, indent: int) -> str:
    """``serde_json::to_string_pretty`` with a two-space indent."""
    pad = "  " * indent
    inner = "  " * (indent + 1)
    if value is None:
        return "null"
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, str):
        return _escape(value)
    if isinstance(value, int):
        return str(value)
    if isinstance(value, float):
        return format_f32(value)
    if isinstance(value, (list, tuple)):
        if not value:
            return "[]"
        body = ",\n".join(f"{inner}{_dump(item, indent + 1)}" for item in value)
        return f"[\n{body}\n{pad}]"
    if isinstance(value, dict):
        if not value:
            return "{}"
        body = ",\n".join(
            f"{inner}{_escape(str(key))}: {_dump(item, indent + 1)}" for key, item in value.items()
        )
        return f"{{\n{body}\n{pad}}}"
    raise TypeError(f"cannot serialise {type(value).__name__}")


def _escape(text: str) -> str:
    """JSON string escaping equivalent to serde_json's compact writer."""
    out = ['"']
    for ch in text:
        code = ord(ch)
        if ch == '"':
            out.append('\\"')
        elif ch == "\\":
            out.append("\\\\")
        elif ch == "\n":
            out.append("\\n")
        elif ch == "\r":
            out.append("\\r")
        elif ch == "\t":
            out.append("\\t")
        elif ch == "\b":
            out.append("\\b")
        elif ch == "\f":
            out.append("\\f")
        elif code < 0x20:
            out.append(f"\\u{code:04x}")
        else:
            out.append(ch)
    out.append('"')
    return "".join(out)


# ---------------------------------------------------------------------------
# Geometry helpers (mirroring the contract's private helpers)
# ---------------------------------------------------------------------------


def horizontal_distance(a, b) -> float:
    return ((b[0] - a[0]) ** 2 + (b[2] - a[2]) ** 2) ** 0.5


def polygon_area(ring) -> float:
    total = 0.0
    for index in range(len(ring)):
        a = ring[index]
        b = ring[(index + 1) % len(ring)]
        total += a[0] * b[1] - b[0] * a[1]
    return total * 0.5


def point_on_segment(point, a, b) -> bool:
    cross = (b[0] - a[0]) * (point[1] - a[1]) - (b[1] - a[1]) * (point[0] - a[0])
    if abs(cross) > 1e-3:
        return False
    dot = (point[0] - a[0]) * (b[0] - a[0]) + (point[1] - a[1]) * (b[1] - a[1])
    return -1e-3 <= dot <= (b[0] - a[0]) ** 2 + (b[1] - a[1]) ** 2 + 1e-3


def ring_contains(ring, point) -> bool:
    if len(ring) < 3:
        return False
    for index in range(len(ring)):
        if point_on_segment(point, ring[index], ring[(index + 1) % len(ring)]):
            return True
    inside = False
    previous = ring[-1]
    for current in ring:
        if (current[1] > point[1]) != (previous[1] > point[1]):
            dx = previous[0] - current[0]
            dz = previous[1] - current[1]
            x = current[0] + dx * (point[1] - current[1]) / dz
            if point[0] < x:
                inside = not inside
        previous = current
    return inside


def station_list(xyz: list[list[float]], station0: float) -> list[float]:
    stations = [station0]
    station = station0
    for pair in zip(xyz, xyz[1:]):
        station += horizontal_distance(pair[0], pair[1])
        stations.append(station)
    return stations


def section_length(section: dict) -> float:
    stations = station_list(section["xyz_m"], section["station0_m"])
    return stations[-1] - stations[0]


def port_station(section: dict, end: str) -> float:
    return section["station0_m"] if end == "start" else section["station0_m"] + section_length(section)


def canonical_ring(ring):
    if len(ring) < 2:
        return [[q3(p[0]), q3(p[1])] for p in ring]
    start = min(range(len(ring)), key=lambda index: (ring[index][0], ring[index][1]))
    return [
        [q3(ring[(start + offset) % len(ring)][0]), q3(ring[(start + offset) % len(ring)][1])]
        for offset in range(len(ring))
    ]


# ---------------------------------------------------------------------------
# Errors
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class ContractError:
    code: str
    path: str
    detail: str

    def __str__(self) -> str:
        return f"{self.path} [{self.code}]: {self.detail}"


def _error(code: str, path: str, detail: str) -> ContractError:
    return ContractError(code, path, detail)


# ---------------------------------------------------------------------------
# Validation
# ---------------------------------------------------------------------------


def validate(document: dict) -> list[ContractError]:
    """Every structural failure, in document order.  Empty list means valid."""
    errors: list[ContractError] = []

    if document.get("schema") != SCHEMA_VERSION:
        errors.append(_error("schema_version", "schema", f"schema {document.get('schema')!r} is not supported"))
    if document.get("frame") != FRAME:
        errors.append(_error("frame", "frame", f"frame {document.get('frame')!r} is not {FRAME}"))
    if not str(document.get("source_manifest") or "").strip():
        errors.append(_error("source_manifest", "source_manifest", "a bake without a manifest digest is not reproducible"))

    coverage = document.get("coverage") or {}
    ring = coverage.get("polygon_xz") or []
    if len(ring) < 3:
        errors.append(_error("degenerate_polygon", "coverage.polygon_xz", "coverage needs at least three vertices"))
    elif not all(isinstance(v, (int, float)) and v == v and abs(v) != float("inf") for point in ring for v in point):
        errors.append(_error("coordinate_not_finite", "coverage.polygon_xz", "coverage vertex is not finite"))
    elif abs(polygon_area(ring)) < 1.0:
        errors.append(_error("degenerate_polygon", "coverage.polygon_xz", "coverage has no usable area"))

    names = {}
    name_entries = document.get("names") or []
    if not name_entries:
        errors.append(_error("empty_document", "names", "a street document needs a name table"))
    for entry in name_entries:
        path = f"names[{entry.get('id')}]"
        if not str(entry.get("id") or "").strip():
            errors.append(_error("invalid_id", "names", "empty name id"))
            continue
        if entry["id"] in names:
            errors.append(_error("duplicate_id", path, "duplicate name id"))
        names[entry["id"]] = entry
        if not str(entry.get("zh") or "").strip():
            errors.append(_error("missing_name_text", path, "no local spelling"))
        if not str(entry.get("source") or "").strip():
            errors.append(_error("missing_provenance", path, "no name provenance"))
        if entry.get("kind") == "shop" and not str(entry.get("en") or "").strip():
            errors.append(_error("bilingual_sign", path, "a shop sign needs both scripts"))

    sections = {}
    section_entries = document.get("sections") or []
    if not section_entries:
        errors.append(_error("empty_document", "sections", "no street sections"))
    for section in section_entries:
        sid = str(section.get("id") or "")
        path = f"sections[{sid}]"
        if sid in sections:
            errors.append(_error("duplicate_id", path, "duplicate section id"))
        sections[sid] = section
        errors.extend(_validate_section(section, names, coverage, path))

    represented = {section["parent"] for section in section_entries if section.get("parent")}
    for way in coverage.get("crossing_ways") or []:
        if way not in represented:
            errors.append(
                _error(
                    "through_way_lost_by_endpoint_filter",
                    f"coverage.crossing_ways[{way}]",
                    "this way intersects the coverage polygon but no section carries it",
                )
            )

    node_uses: dict[str, int] = {}
    for section in section_entries:
        for port in (section.get("from"), section.get("to")):
            if port and not str(port).startswith(BOUNDARY_PORT_PREFIX):
                node_uses[str(port)] = node_uses.get(str(port), 0) + 1
    for node, uses in sorted(node_uses.items()):
        if uses < 2:
            errors.append(
                _error(
                    "node_port_dangling",
                    f"sections[*].ports[{node}]",
                    "a node port used by one section is an interior dangle; use null",
                )
            )

    for section in section_entries:
        to = section.get("to")
        if not to:
            continue
        for other in section_entries:
            if other.get("parent") != section.get("parent") or other is section:
                continue
            if other.get("from") != to:
                continue
            expected = section["station0_m"] + section_length(section)
            if abs(other["station0_m"] - expected) > STATION_EPS_M:
                errors.append(
                    _error(
                        "station_continuity",
                        f"sections[{other.get('id')}]",
                        f"resumes at {other['station0_m']:.3f} m but {section.get('id')} ends at {expected:.3f} m",
                    )
                )

    errors.extend(_validate_junctions(document.get("junctions") or [], sections))
    errors.extend(_validate_frontages(document.get("frontages") or [], sections, names))
    errors.extend(_validate_name_runs(document.get("name_runs") or [], sections, names))
    errors.extend(_validate_envelopes(document.get("envelopes") or []))
    errors.extend(_validate_crossings(document.get("crossings") or [], sections, coverage))
    errors.extend(_validate_data_gaps(document.get("data_gaps") or [], document))
    return errors


def _validate_crossings(crossings: list, sections: dict, coverage: dict) -> list[ContractError]:
    """A crossing has to be a real tagged node on a real section in the AOI."""
    errors: list[ContractError] = []
    seen: set[str] = set()
    ring = coverage.get("polygon_xz") or []
    for crossing in crossings:
        path = f"crossings[{crossing.get('node_id')}]"
        node_id = str(crossing.get("node_id") or "")
        if not node_id:
            errors.append(_error("invalid_id", path, "empty crossing node id"))
            continue
        if node_id in seen:
            errors.append(_error("duplicate_id", path, "two crossings share one node id"))
        seen.add(node_id)
        for field in ("x_m", "z_m", "station_m"):
            value = crossing.get(field)
            if not isinstance(value, (int, float)) or value != value or abs(value) == float("inf"):
                errors.append(_error("coordinate_not_finite", path, f"{field} is not finite"))
        section = sections.get(str(crossing.get("section_id") or ""))
        if section is None:
            errors.append(_error("unknown_section", path, "crossing names no section"))
            continue
        if ring and not ring_contains(ring, (crossing["x_m"], crossing["z_m"])):
            errors.append(_error("outside_coverage", path, "crossing lies outside the AOI"))
        station = crossing.get("station_m")
        if isinstance(station, (int, float)):
            start = section["station0_m"]
            end = start + sum(
                ((b[0] - a[0]) ** 2 + (b[2] - a[2]) ** 2) ** 0.5
                for a, b in zip(section["xyz_m"], section["xyz_m"][1:])
            )
            if station < start - 0.01 or station > end + 0.01:
                errors.append(
                    _error("station_out_of_range", path, "crossing station is off its section")
                )
    return errors


def _validate_data_gaps(gaps: list, document: dict) -> list[ContractError]:
    """A stated gap must be explicit, and a crossing gap cannot hide crossings."""
    errors: list[ContractError] = []
    seen: set[str] = set()
    for gap in gaps:
        path = f"data_gaps[{gap.get('id')}]"
        gap_id = str(gap.get("id") or "")
        if not gap_id:
            errors.append(_error("invalid_id", path, "empty data gap id"))
            continue
        if gap_id in seen:
            errors.append(_error("duplicate_id", path, "two data gaps share one id"))
        seen.add(gap_id)
        if not str(gap.get("status") or "").strip():
            errors.append(_error("missing_status", path, "a data gap needs a status"))
        if not str(gap.get("detail") or "").strip():
            errors.append(_error("missing_detail", path, "a data gap needs a detail"))
        if gap_id == "osm_crossing_nodes" and document.get("crossings"):
            errors.append(
                _error("stale_data_gap", path, "the crossing gap is declared but crossings exist")
            )
    return errors


def _validate_section(section: dict, names: dict, coverage: dict, path: str) -> list[ContractError]:
    errors: list[ContractError] = []
    if not str(section.get("id") or "").strip():
        errors.append(_error("invalid_id", path, "empty section id"))
    if not str(section.get("parent") or "").strip():
        errors.append(_error("missing_provenance", path, "empty parent way id"))
    if not str(section.get("surface_id") or "").strip():
        errors.append(_error("invalid_id", path, "empty surface_id"))
    xyz = section.get("xyz_m") or []
    if len(xyz) < 2:
        return errors + [_error("empty_geometry", path, "a section needs at least two centreline points")]

    degree_like = True
    for index, point in enumerate(xyz):
        if not all(isinstance(v, (int, float)) and v == v and abs(v) != float("inf") for v in point):
            errors.append(_error("coordinate_not_finite", path, f"point {index} is not finite"))
            continue
        if not (CQ_WORLD_X_M[0] <= point[0] <= CQ_WORLD_X_M[1]) or not (
            CQ_WORLD_Z_M[0] <= point[2] <= CQ_WORLD_Z_M[1]
        ) or not (CQ_WORLD_Y_M[0] <= point[1] <= CQ_WORLD_Y_M[1]):
            errors.append(_error("coordinate_out_of_world", path, f"point {index} is outside the metric frame"))
        if abs(point[0]) > DEGREE_SUSPICION_M or abs(point[2]) > DEGREE_SUSPICION_M:
            degree_like = False
    if degree_like:
        errors.append(_error("looks_like_degrees", path, "every point fits inside ±180 m of XZ"))

    for index, pair in enumerate(zip(xyz, xyz[1:])):
        step = horizontal_distance(pair[0], pair[1])
        if step < MIN_SEGMENT_M:
            errors.append(_error("zero_length_segment", path, f"segment {index} is {step:.6f} m long"))

    if not isinstance(section.get("station0_m"), (int, float)) or section["station0_m"] < 0:
        errors.append(_error("station_not_monotone", path, "station0_m is not a finite non-negative station"))

    width = section.get("width_m")
    if width is not None:
        if not isinstance(width, (int, float)) or width != width:
            errors.append(_error("width_not_finite", path, f"width {width}"))
        elif width <= 0:
            errors.append(_error("width_not_positive", path, f"width {width} m; a missing width is null"))

    access = section.get("access") or []
    if not access:
        errors.append(_error("lane_access_mismatch", path, "no access list"))
    elif len(set(access)) != len(access):
        errors.append(_error("lane_access_mismatch", path, "duplicate access"))
    drive = "drive" in access
    forward = int(section.get("forward_lanes") or 0)
    backward = int(section.get("backward_lanes") or 0)
    if not drive and (forward or backward):
        errors.append(_error("lane_access_mismatch", path, "walk-only section declares lanes"))
    if drive and not forward and not backward:
        errors.append(_error("lane_access_mismatch", path, "driveable section declares no lane"))
    oneway = section.get("oneway")
    if drive:
        if oneway == "forward" and backward > 0:
            errors.append(_error("oneway_lane_mismatch", path, "oneway=forward with backward lanes"))
        elif oneway == "backward" and forward > 0:
            errors.append(_error("oneway_lane_mismatch", path, "oneway=-1 but forward lanes"))
        elif oneway == "two_way" and (not forward or not backward):
            errors.append(_error("oneway_lane_mismatch", path, "two-way section needs lanes both ways"))

    name_id = section.get("name_id")
    if name_id is not None:
        entry = names.get(name_id)
        if entry is None:
            errors.append(_error("unknown_reference", path, f"name {name_id} is not in the table"))
        elif entry.get("kind") != "street":
            errors.append(_error("unknown_reference", path, f"name {name_id} is not a street"))

    if coverage:
        ring = coverage.get("polygon_xz") or []
        first_inside = ring_contains(ring, (xyz[0][0], xyz[0][2]))
        last_inside = ring_contains(ring, (xyz[-1][0], xyz[-1][2]))
        if not first_inside and not str(section.get("from") or "").startswith(BOUNDARY_PORT_PREFIX):
            errors.append(_error("port_outside_coverage", path, "start is outside coverage without a boundary port"))
        if not last_inside and not str(section.get("to") or "").startswith(BOUNDARY_PORT_PREFIX):
            errors.append(_error("port_outside_coverage", path, "end is outside coverage without a boundary port"))
        interior_inside = any(ring_contains(ring, (p[0], p[2])) for p in xyz[1:-1])
        if not first_inside and not last_inside and interior_inside and not section.get("clipped"):
            errors.append(
                _error("through_way_lost_by_endpoint_filter", path, "both ends outside but the middle is inside")
            )
    if section.get("clipped"):
        ports = (str(section.get("from") or ""), str(section.get("to") or ""))
        if not any(port.startswith(BOUNDARY_PORT_PREFIX) for port in ports):
            errors.append(_error("clipped_without_boundary", path, "`clipped: true` needs a boundary port"))
    return errors


def _validate_junctions(junctions: list, sections: dict) -> list[ContractError]:
    errors: list[ContractError] = []
    surfaces: set[str] = set()
    ids: set[str] = set()
    for junction in junctions:
        path = f"junctions[{junction.get('id')}]"
        if junction.get("id") in ids:
            errors.append(_error("duplicate_id", path, "duplicate junction id"))
        ids.add(junction.get("id"))
        if junction.get("surface_id") in surfaces:
            errors.append(_error("duplicate_id", path, "two junctions share one surface id"))
        surfaces.add(junction.get("surface_id"))
        approaches = junction.get("approaches") or []
        if len(approaches) < 2:
            errors.append(_error("junction_too_small", path, "a junction needs at least two approaches"))
        footprint = junction.get("footprint_xz") or []
        if len(footprint) < 3 or abs(polygon_area(footprint)) < 0.25:
            errors.append(_error("degenerate_polygon", path, "junction footprint needs a non-degenerate polygon"))
        approach_ids = set()
        for approach in approaches:
            apath = f"{path}.approaches[{approach.get('id')}]"
            if approach.get("id") in approach_ids:
                errors.append(_error("duplicate_id", apath, "duplicate approach id"))
            approach_ids.add(approach.get("id"))
            section = sections.get(approach.get("section_id"))
            if section is None:
                errors.append(_error("unknown_reference", apath, "section is not in the document"))
                continue
            if section.get("layer") != junction.get("layer"):
                errors.append(_error("junction_level_mismatch", apath, "section and junction differ in layer"))
            stop = approach.get("stop_station_m")
            if stop is not None:
                port = port_station(section, approach.get("end"))
                upstream = port - stop if approach.get("end") == "end" else stop - port
                if upstream < STOP_LINE_MIN_UPSTREAM_M:
                    errors.append(_error("stop_line_not_upstream", apath, f"stop line only {upstream:.3f} m upstream"))
        for turn in junction.get("allowed_turns") or []:
            if turn.get("from") not in approach_ids or turn.get("to") not in approach_ids:
                errors.append(_error("turn_unknown_approach", path, "turn names an approach outside this junction"))
    return errors


def _validate_frontages(frontages: list, sections: dict, names: dict) -> list[ContractError]:
    errors: list[ContractError] = []
    for frontage in frontages:
        path = f"frontages[{frontage.get('section_id')}/{frontage.get('lot_id')}]"
        section = sections.get(frontage.get("section_id"))
        if section is None:
            errors.append(_error("unknown_reference", path, "section is not in the document"))
            continue
        if "walk" not in (section.get("access") or []):
            errors.append(_error("frontage_not_walkable", path, "section has no walk access"))
        s0, s1 = float(frontage.get("s0_m")), float(frontage.get("s1_m"))
        if s1 < s0 - STATION_EPS_M:
            errors.append(_error("frontage_inverted", path, f"s1 {s1} is before s0 {s0}"))
        length = section_length(section)
        if s0 < -STATION_EPS_M or s1 > length + STATION_EPS_M:
            errors.append(_error("frontage_beyond_section", path, f"interval {s0}..{s1} is outside 0..{length:.3f}"))
        if abs(s1 - s0) <= STATION_EPS_M:
            continue
        if float(frontage.get("clear_zone_m", 0.0)) < FRONTAGE_CLEAR_MIN_M:
            errors.append(_error("frontage_clear_too_narrow", path, "clear zone below the provisional path"))
        sign = frontage.get("sign_name_id")
        if sign is not None and sign not in names:
            errors.append(_error("unknown_reference", path, f"sign {sign} is not in the name table"))
    return errors


def _validate_name_runs(runs: list, sections: dict, names: dict) -> list[ContractError]:
    errors: list[ContractError] = []
    for run in runs:
        name_id = run.get("name_id")
        path = f"name_runs[{name_id}]"
        entry = names.get(name_id)
        if entry is None:
            errors.append(_error("unknown_reference", path, "name is not in the name table"))
            continue
        if entry.get("kind") != "street":
            errors.append(_error("unknown_reference", path, "a run labels a street"))
        ids = run.get("section_ids") or []
        if not ids:
            errors.append(_error("name_run_not_connected", path, "run has no section"))
            continue
        if not run.get("levels"):
            errors.append(_error("name_run_level_scope", path, "run declares no level"))
        run_sections = []
        for sid in ids:
            section = sections.get(sid)
            if section is None:
                errors.append(_error("unknown_reference", path, f"section {sid} is not in the document"))
                continue
            if section.get("name_id") != name_id:
                errors.append(_error("name_run_unnamed_section", path, f"section {sid} is not tagged with this name"))
            if section.get("layer") not in (run.get("levels") or []):
                errors.append(_error("name_run_level_scope", path, f"section {sid} layer is not declared"))
            run_sections.append(section)
        if len(run_sections) == len(ids):
            reached = {run_sections[0].get("id")}
            grew = True
            while grew:
                grew = False
                for section in run_sections:
                    if section.get("id") in reached:
                        continue
                    if any(
                        other.get("id") in reached and _shares_port(section, other)
                        for other in run_sections
                    ):
                        reached.add(section.get("id"))
                        grew = True
            if len(reached) != len(run_sections):
                errors.append(_error("name_run_not_connected", path, "sections of one run are not connected"))
        bounds = run.get("bounds_xz") or [[0, 0], [0, 0]]
        if bounds[0][0] > bounds[1][0] or bounds[0][1] > bounds[1][1]:
            errors.append(_error("name_run_bounds", path, "bounds are not [[min_x, min_z], [max_x, max_z]]"))
        for section in run_sections:
            for point in section.get("xyz_m") or []:
                if (
                    point[0] < bounds[0][0] - STATION_EPS_M
                    or point[0] > bounds[1][0] + STATION_EPS_M
                    or point[2] < bounds[0][1] - STATION_EPS_M
                    or point[2] > bounds[1][1] + STATION_EPS_M
                ):
                    errors.append(_error("name_run_bounds", path, "bounds do not contain a section point"))
                    break
    return errors


def _shares_port(a: dict, b: dict) -> bool:
    left = [a.get("from"), a.get("to")]
    right = [b.get("from"), b.get("to")]
    return any(
        port and not str(port).startswith(BOUNDARY_PORT_PREFIX) and port in right
        for port in left
    )


def _validate_envelopes(envelopes: list) -> list[ContractError]:
    errors: list[ContractError] = []
    seen: set[str] = set()
    for envelope in envelopes:
        path = f"envelopes[{envelope.get('surface_id')}]"
        if envelope.get("surface_id") in seen:
            errors.append(_error("duplicate_id", path, "two envelopes share one surface id"))
        seen.add(envelope.get("surface_id"))
        ring = envelope.get("polygon_xz") or []
        if len(ring) < 3:
            errors.append(_error("envelope_not_finite", path, "envelope polygon needs three vertices"))
        elif abs(polygon_area(ring)) < 0.05:
            errors.append(_error("envelope_degenerate", path, "envelope polygon has no usable area"))
        ymin, ymax = envelope.get("y_min_m"), envelope.get("y_max_m")
        if not isinstance(ymin, (int, float)) or not isinstance(ymax, (int, float)) or ymax - ymin < 0.05:
            errors.append(_error("envelope_height", path, f"height band {ymin}..{ymax} is not usable"))
    return errors


# ---------------------------------------------------------------------------
# Canonical writer
# ---------------------------------------------------------------------------


def canonicalize(document: dict) -> dict:
    """Sorted, quantized, schema-ordered copy.  Geometry order is preserved."""
    coverage = {
        "polygon_xz": canonical_ring(document["coverage"]["polygon_xz"]),
        "crossing_ways": sorted(set(document["coverage"].get("crossing_ways") or [])),
    }
    names = sorted(
        (
            {
                "id": entry["id"],
                "zh": entry["zh"],
                "en": entry.get("en"),
                "source": entry["source"],
                "kind": entry["kind"],
            }
            for entry in document["names"]
        ),
        key=lambda entry: entry["id"],
    )
    sections = []
    for section in document["sections"]:
        sections.append(
            {
                "id": section["id"],
                "parent": section["parent"],
                "from": section.get("from"),
                "to": section.get("to"),
                "surface_id": section["surface_id"],
                "layer": int(section["layer"]),
                "access": sorted(section["access"], key=lambda value: ACCESS_ORDER.get(value, 9)),
                "xyz_m": [[q3(p[0]), q3(p[1]), q3(p[2])] for p in section["xyz_m"]],
                "station0_m": q3(section["station0_m"]),
                "width_m": None if section.get("width_m") is None else q3(section["width_m"]),
                "width_source": section["width_source"],
                "material": section["material"],
                "forward_lanes": int(section["forward_lanes"]),
                "backward_lanes": int(section["backward_lanes"]),
                "oneway": section["oneway"],
                "name_id": section.get("name_id"),
                "clipped": bool(section.get("clipped", False)),
            }
        )
    sections.sort(key=lambda section: section["id"])
    junctions = []
    for junction in document.get("junctions") or []:
        approaches = [
            {
                "id": approach["id"],
                "section_id": approach["section_id"],
                "end": approach["end"],
                "movement_group": approach["movement_group"],
                "stop_station_m": None
                if approach.get("stop_station_m") is None
                else q3(approach["stop_station_m"]),
            }
            for approach in sorted(junction["approaches"], key=lambda approach: approach["id"])
        ]
        turns = sorted(
            {(turn["from"], turn["to"]) for turn in junction.get("allowed_turns") or []}
        )
        junctions.append(
            {
                "id": junction["id"],
                "surface_id": junction["surface_id"],
                "layer": int(junction["layer"]),
                "approaches": approaches,
                "allowed_turns": [{"from": a, "to": b} for a, b in turns],
                "footprint_xz": canonical_ring(junction["footprint_xz"]),
            }
        )
    junctions.sort(key=lambda junction: junction["id"])
    frontages = []
    for frontage in document.get("frontages") or []:
        frontages.append(
            {
                "lot_id": frontage["lot_id"],
                "section_id": frontage["section_id"],
                "side": frontage["side"],
                "s0_m": q3(frontage["s0_m"]),
                "s1_m": q3(frontage["s1_m"]),
                "door_y_m": q3(frontage["door_y_m"]),
                "clear_zone_m": q3(frontage["clear_zone_m"]),
                "sign_name_id": frontage.get("sign_name_id"),
            }
        )
    frontages.sort(key=lambda f: (f["section_id"], f["s0_m"], f["lot_id"]))
    name_runs = []
    for run in document.get("name_runs") or []:
        name_runs.append(
            {
                "name_id": run["name_id"],
                "section_ids": sorted(set(run["section_ids"])),
                "bounds_xz": [
                    [q3(run["bounds_xz"][0][0]), q3(run["bounds_xz"][0][1])],
                    [q3(run["bounds_xz"][1][0]), q3(run["bounds_xz"][1][1])],
                ],
                "levels": sorted(set(int(level) for level in run["levels"])),
                "priority": run["priority"],
            }
        )
    name_runs.sort(key=lambda run: (run["name_id"], run["section_ids"][0] if run["section_ids"] else ""))
    envelopes = []
    for envelope in document.get("envelopes") or []:
        envelopes.append(
            {
                "surface_id": envelope["surface_id"],
                "polygon_xz": canonical_ring(envelope["polygon_xz"]),
                "y_min_m": q3(envelope["y_min_m"]),
                "y_max_m": q3(envelope["y_max_m"]),
                "purpose": envelope["purpose"],
            }
        )
    envelopes.sort(key=lambda e: (ENVELOPE_PURPOSE_ORDER.get(e["purpose"], 9), e["surface_id"]))

    crossings = []
    for crossing in document.get("crossings") or []:
        crossings.append(
            {
                "node_id": crossing["node_id"],
                "x_m": q3(crossing["x_m"]),
                "z_m": q3(crossing["z_m"]),
                "section_id": crossing["section_id"],
                "station_m": q3(crossing["station_m"]),
                "kind": crossing["kind"],
                "way_id": crossing["way_id"],
            }
        )
    crossings.sort(key=lambda crossing: (crossing["node_id"],))

    data_gaps = [
        {
            "id": gap["id"],
            "status": gap["status"],
            "detail": gap["detail"],
        }
        for gap in document.get("data_gaps") or []
    ]
    data_gaps.sort(key=lambda gap: gap["id"])

    canonical = {
        "schema": int(document["schema"]),
        "doc": document["doc"],
        "frame": document["frame"],
        "source_manifest": document["source_manifest"],
    }
    if document.get("note"):
        canonical["note"] = document["note"]
    canonical["coverage"] = coverage
    canonical["names"] = names
    canonical["sections"] = sections
    canonical["junctions"] = junctions
    canonical["frontages"] = frontages
    canonical["name_runs"] = name_runs
    canonical["envelopes"] = envelopes
    canonical["crossings"] = crossings
    canonical["data_gaps"] = data_gaps
    return canonical


def bake(document: dict) -> str:
    """Canonical artifact text; raises ``ValueError`` when the document is invalid."""
    errors = validate(document)
    if errors:
        raise ValueError("document is invalid:\n  " + "\n  ".join(str(error) for error in errors[:20]))
    text = _dump(canonicalize(document), 0)
    return text + "\n"


def document_from_text(text: str) -> dict:
    """Parse an artifact back into the plain-dict document shape used here."""
    import json

    return json.loads(text)
