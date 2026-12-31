#!/usr/bin/env python3
"""Generate the v0.2.21 meta-navigation document for chongqing_cbd.

Reads ``assets/maps/chongqing_cbd/metamap.json`` and writes
``assets/maps/chongqing_cbd/nav_v0221.json``, the drivable subset of the
slice road graph that traffic and pedestrian planners consume:

* ``drive_lanes`` keeps only ``lane_kind == "road"`` lanes whose end-to-end
  grade ``|dy| / horizontal_dist`` (first to last control point) is at or
  under the 20 % hard cap. Steeper lanes are excluded here — they come back
  as foot routes in a later phase, never in this file. Lanes in the
  12–20 % band are retained as the documented "hard exception on short
  ramps" (roadmap v0.2.21 §4.3) and carry ``demoted_from_grade`` recording
  the grade that demoted them from full drivability; lanes at or under the
  12 % drivability cap omit the field.
* ``drive_nodes`` is every node referenced by at least one drive lane.
* ``junctions`` is every intersection touching at least one drive lane,
  with the drive-lane-filtered incoming/outgoing lists and a default
  two-phase signal on every drivable junction (24 s cycle, ``(id*7) % 24``
  offset). ``authored`` marks the intersections the metamap gave a real
  traffic light; the rest are the default signal model.

The script is deterministic and idempotent: same input, byte-identical
output. Run from anywhere as ``python3 tools/gen_cq_nav.py``; it prints a
census summary and is safe to re-run.
"""

from __future__ import annotations

import json
import math
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[1]
SOURCE_PATH = REPO_ROOT / "assets/maps/chongqing_cbd/metamap.json"
OUTPUT_PATH = REPO_ROOT / "assets/maps/chongqing_cbd/nav_v0221.json"

SOURCE_LABEL = "metamap.json v0.2.21"
SCHEMA_VERSION = 1

# Hard cap: a lane steeper than this is not a drive lane at all.
DRIVE_GRADE_CAP = 0.20
# Soft cap: lanes between this and the hard cap stay drivable only as the
# documented exception ramps, and are flagged via ``demoted_from_grade``.
DEMOTE_GRADE = 0.12
# Default signal model applied to every drivable junction.
SIGNAL_PHASES = 2
SIGNAL_CYCLE_SECS = 24.0


def end_to_end_grade(control_points: list[list[float]]) -> float:
    """End-to-end grade of a lane: |dy| over the straight horizontal span."""
    first, last = control_points[0], control_points[-1]
    dy = last[1] - first[1]
    horizontal = math.hypot(last[0] - first[0], last[2] - first[2])
    if horizontal <= 1e-9:
        # Degenerate vertical stack: flat when y does not move, impassable
        # (infinite grade) when it does.
        return 0.0 if abs(dy) <= 1e-9 else math.inf
    return abs(dy) / horizontal


def polyline_length_m(control_points: list[list[float]]) -> float:
    """3D length of the lane centreline."""
    return sum(
        math.dist(control_points[i], control_points[i + 1])
        for i in range(len(control_points) - 1)
    )


def main() -> None:
    with SOURCE_PATH.open(encoding="utf-8") as handle:
        metamap = json.load(handle)

    lanes = metamap["lanes"]
    nodes = {node["id"]: node for node in metamap["nodes"]}
    intersections = metamap["intersections"]

    drive_lanes = []
    excluded_over_grade = 0
    excluded_non_road = 0
    demoted_count = 0
    total_drive_length = 0.0
    for lane in sorted(lanes, key=lambda item: item["id"]):
        grade = end_to_end_grade(lane["control_points"])
        if lane.get("lane_kind") != "road":
            excluded_non_road += 1
            continue
        if grade > DRIVE_GRADE_CAP:
            excluded_over_grade += 1
            continue
        entry = {
            "id": lane["id"],
            "street_name": lane["street_name"],
            "class": lane["class"],
            "from_node": lane["from_node"],
            "to_node": lane["to_node"],
            "width_m": lane["width_m"],
            "speed_limit_mps": lane["speed_limit_mps"],
            "control_points": lane["control_points"],
            "lanes_total": lane["lanes_total"],
        }
        if grade > DEMOTE_GRADE:
            entry["demoted_from_grade"] = round(grade, 4)
            demoted_count += 1
        drive_lanes.append(entry)
        total_drive_length += polyline_length_m(lane["control_points"])

    drive_lane_ids = {entry["id"] for entry in drive_lanes}
    drive_node_ids = sorted(
        {entry["from_node"] for entry in drive_lanes}
        | {entry["to_node"] for entry in drive_lanes}
    )
    drive_nodes = [
        {"id": node_id, "pos": nodes[node_id]["pos"]} for node_id in drive_node_ids
    ]

    junctions = []
    authored_signals = 0
    for intersection in sorted(intersections, key=lambda item: item["id"]):
        incoming = [
            lane_id
            for lane_id in intersection["incoming_lanes"]
            if lane_id in drive_lane_ids
        ]
        outgoing = [
            lane_id
            for lane_id in intersection["outgoing_lanes"]
            if lane_id in drive_lane_ids
        ]
        if not incoming and not outgoing:
            continue
        if intersection.get("has_traffic_light"):
            authored_signals += 1
        junctions.append(
            {
                "id": intersection["id"],
                "center": intersection["center"],
                "radius_m": intersection["radius_m"],
                "incoming_drive_lanes": incoming,
                "outgoing_drive_lanes": outgoing,
                "signal": {
                    "phases": SIGNAL_PHASES,
                    "cycle_secs": SIGNAL_CYCLE_SECS,
                    "offset_secs": (intersection["id"] * 7) % 24,
                    "authored": bool(intersection.get("has_traffic_light")),
                },
            }
        )

    document = {
        "schema_version": SCHEMA_VERSION,
        "source": SOURCE_LABEL,
        "drive_lanes": drive_lanes,
        "drive_nodes": drive_nodes,
        "junctions": junctions,
        "stats": {
            "lanes_total": len(lanes),
            "drive_lanes": len(drive_lanes),
            "drive_nodes": len(drive_nodes),
            "junctions": len(junctions),
            "demoted_lanes": demoted_count,
            "excluded_over_grade": excluded_over_grade,
            "excluded_non_road": excluded_non_road,
            "total_drive_length_m": round(total_drive_length, 2),
        },
    }

    text = json.dumps(document, ensure_ascii=False, indent=2) + "\n"
    OUTPUT_PATH.write_text(text, encoding="utf-8")

    over_cap = [
        lane
        for lane in lanes
        if end_to_end_grade(lane["control_points"]) > DRIVE_GRADE_CAP
    ]
    print(
        f"nav_v0221 census: {len(lanes)} metamap lanes -> {len(drive_lanes)} drive lanes "
        f"({demoted_count} demoted 12-20 %, {excluded_over_grade} road lanes over the "
        f"{DRIVE_GRADE_CAP:.0%} cap, {excluded_non_road} non-road lanes), "
        f"{len(over_cap)} lanes over-cap overall"
    )
    print(
        f"  drive nodes: {len(drive_nodes)}; junctions: {len(junctions)} "
        f"({authored_signals} authored signals, rest default two-phase); "
        f"total drive length {total_drive_length:.1f} m"
    )
    print(f"  wrote {OUTPUT_PATH.relative_to(REPO_ROOT)}")


if __name__ == "__main__":
    main()
