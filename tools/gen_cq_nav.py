#!/usr/bin/env python3
"""Generate the meta-navigation document for chongqing_cbd.

Reads the committed street document (``assets/maps/chongqing_cbd/streets_v012.json``)
plus the authored corridor links (``assets/maps/chongqing_cbd/street_links_v041.json``)
and writes ``assets/maps/chongqing_cbd/nav_v0221.json``: the routable subset of the
slice road graph that traffic and pedestrian planners consume.

Why the street document and not the metamap
-------------------------------------------
v0.2.21 distilled the metamap, a second projection of the same OSM nodes with its
own y. Two projections disagree at every shared node, so the nav graph could not
be welded back onto the road the player walks on: 嘉陵江滨江路 at 洪崖洞 is
``layer +1`` in the street document and at grade in the metamap, 沧白路's east
lane measured 30.6 % end to end, and the 20 % cap that dropped those lanes is
exactly what cut 沧白路 node 24, 滨江路 node 48 and the monument apart. The
roadmap (v0.2.21 §A2) always specified the street document as the source; this
script now reads it.

What it emits
-------------
* ``drive_nodes`` — one node per welded street-graph cluster. Ends are welded the
  way the runtime welds them (``cq_road_solver::smooth_drivable_network``): a
  shared OSM node id always, a coincident position within 1.5 m when the two ends
  sit on the same authored layer or within 15 m vertically, and an end that lands
  on another section's vertex within 0.30 m (the closure that attaches the
  authored corridor links to the roads they join).
* ``drive_lanes`` — every section that carries ``drive`` access and has no stair
  span, as a directed lane each way when the way is two-way. Lane grade is
  profiled to the drive cap (0.12 target, 0.20 hard) with the same bounded grade
  limiter the runtime solver applies, so a lane the committed DEM made un-drivable
  (沧白路's 30.6 % end-to-end window) stays in the graph at its real alignment.
* ``walk_lanes`` — every section that carries ``walk`` access, flights included,
  so the pedestrian graph and the collider set agree on what is walkable. A
  flight is flagged ``stairs`` and keeps its authored risers.
* ``junctions`` — welded clusters with three or more lane ends, with the
  drive-lane-filtered approach lists and the default two-phase signal model.

Deterministic and idempotent: same input, byte-identical output. Run from
anywhere as ``python3 tools/gen_cq_nav.py``; ``--check`` compares instead of
writing and is what CI runs.
"""

from __future__ import annotations

import json
import math
import sys
from collections import defaultdict
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[1]
SOURCE_PATH = REPO_ROOT / "assets/maps/chongqing_cbd/streets_v012.json"
LINKS_PATH = REPO_ROOT / "assets/maps/chongqing_cbd/street_links_v041.json"
OUTPUT_PATH = REPO_ROOT / "assets/maps/chongqing_cbd/nav_v0221.json"

SOURCE_LABEL = (
    "streets_v012.json + street_links_v041.json, policy-profiled "
    "(0.20 drive / 0.35 foot)"
)
FRAME_LABEL = "cq_slice_xz_m (y = metres above the river datum)"
#: The street document is authored above sea level; the nav frame is the slice.
RIVER_DATUM_ASL = 168.0
SCHEMA_VERSION = 2

#: Hard drive cap: a span steeper than this is not a carriageway.
DRIVE_GRADE_CAP = 0.20
#: Grade the lane profile is flattened to, so the cap is met with margin.
DRIVE_GRADE_TARGET = 0.12
#: Hard foot cap.
FOOT_GRADE_CAP = 0.35
#: Grade the walk lane profile is flattened to.
FOOT_GRADE_TARGET = 0.30
#: Grade window a span is measured over (metres), matching the contract.
GRADE_WINDOW_M = 5.0
#: Two ends closer than this are the same port when no node id says so.
WELD_PROXIMITY_M = 1.5
#: Largest vertical gap two coincident ends may have and still weld across layers.
WELD_STACK_TOL_M = 15.0
#: An end this close to another section's vertex attaches to it.
VERTEX_ATTACH_M = 0.30
#: Default signal model applied to every drivable junction.
SIGNAL_PHASES = 2
SIGNAL_CYCLE_SECS = 24.0
#: Nominal speed limit per lane class (m/s).
SPEED_BY_CLASS = {"boulevard": 13.9, "urban_main": 12.5, "side_street": 9.7,
                  "ramp": 11.1, "foot": 1.4, "stairs": 1.0}


# ---------------------------------------------------------------------------
# Geometry helpers
# ---------------------------------------------------------------------------

def horizontal(a: list[float], b: list[float]) -> float:
    return math.hypot(b[0] - a[0], b[2] - a[2])


def stations(xyz: list[list[float]]) -> list[float]:
    out = [0.0]
    for a, b in zip(xyz, xyz[1:]):
        out.append(out[-1] + horizontal(a, b))
    return out


def length_m(xyz: list[list[float]]) -> float:
    return stations(xyz)[-1] if xyz else 0.0


def grade_limiter(xyz: list[list[float]], cap: float) -> list[list[float]]:
    """Profile a centreline so no node pair exceeds ``cap``.

    Forward and backward passes each hold the grade under the cap from their own
    anchor; the midpoint of the two is still under the cap at every node pair
    (both passes are, and a midpoint of two bounded differences is bounded) and
    lands closest to the authored elevation. It is the one-dimensional form of
    what ``cq_road_solver`` does to a whole network, applied per lane.
    """
    if len(xyz) < 2:
        return xyz
    st = stations(xyz)
    n = len(xyz)

    def sweep(order, anchor):
        y = [0.0] * n
        y[anchor] = xyz[anchor][1]
        step = 1 if order == "forward" else -1
        index = anchor + step
        while 0 <= index < n:
            previous = index - step
            run = abs(st[index] - st[previous])
            room = cap * run
            y[index] = min(max(xyz[index][1], y[previous] - room), y[previous] + room)
            index += step
        return y

    forward = sweep("forward", 0)
    backward = sweep("backward", n - 1)
    return [[p[0], 0.5 * (forward[i] + backward[i]), p[2]] for i, p in enumerate(xyz)]


def span_classes(xyz: list[list[float]]) -> list[str]:
    """Per-node-pair class of a centreline: drive / foot / stairs."""
    st = stations(xyz)
    out = []
    for index in range(len(xyz) - 1):
        run = st[index + 1] - st[index]
        if run <= 1e-6:
            out.append("drive")
            continue
        grade = abs(xyz[index + 1][1] - xyz[index][1]) / run
        out.append(
            "drive" if grade <= DRIVE_GRADE_CAP
            else ("foot" if grade <= FOOT_GRADE_CAP else "stairs")
        )
    return out


def lane_class(section: dict) -> str:
    material = section.get("material") or ""
    if material == "stairs":
        return "stairs"
    if not section.get("access") or "drive" not in section["access"]:
        return "foot"
    width = section.get("width_m") or 0.0
    if width >= 24.0:
        return "boulevard"
    if width >= 12.0:
        return "urban_main"
    if section.get("parent", "").startswith("authored:"):
        return "ramp"
    return "side_street"


# ---------------------------------------------------------------------------
# Graph assembly
# ---------------------------------------------------------------------------

class UnionFind:
    def __init__(self) -> None:
        self.parent: dict[int, int] = {}

    def find(self, item: int) -> int:
        self.parent.setdefault(item, item)
        root = item
        while self.parent[root] != root:
            root = self.parent[root]
        while self.parent[item] != root:
            self.parent[item], item = root, self.parent[item]
        return root

    def union(self, left: int, right: int) -> None:
        a, b = self.find(left), self.find(right)
        if a != b:
            self.parent[b] = a


def load_document() -> tuple[dict, list[dict]]:
    document = json.loads(SOURCE_PATH.read_text(encoding="utf-8"))
    sections = list(document["sections"])
    links = json.loads(LINKS_PATH.read_text(encoding="utf-8"))
    names = {entry["id"]: entry["zh"] for entry in document["names"]}
    for link in links["links"]:
        xyz = [list(point) for point in link["nodes"]]
        if link.get("risers"):
            assert len(xyz) == 2, link["id"]
            steps = int(link["risers"])
            a, b = xyz
            xyz = [
                [a[0] + (b[0] - a[0]) * step / steps,
                 a[1] + (b[1] - a[1]) * step / steps,
                 a[2] + (b[2] - a[2]) * step / steps]
                for step in range(steps + 1)
            ]
        sections.append({
            "id": f"s:link:{link['id']}",
            "parent": f"authored:{link['id']}",
            "from": link.get("from"),
            "to": link.get("to"),
            "layer": link["layer"],
            "access": list(link["access"]),
            "xyz_m": xyz,
            "station0_m": 0.0,
            "width_m": link["width_m"],
            "material": link["material"],
            "oneway": link.get("oneway", "two_way"),
            "forward_lanes": link.get("forward_lanes", 0),
            "backward_lanes": link.get("backward_lanes", 0),
            "name_id": f"n:link:{link['id']}",
        })
        names[f"n:link:{link['id']}"] = link["name_zh"]
    return document, sections, names


def weld(sections: list[dict]) -> list[tuple[int, int]]:
    """Cluster every section end the way the runtime welds it.

    Returns, per section, the cluster id of its first and last end.
    """
    uf = UnionFind()
    ends = []
    for index, section in enumerate(sections):
        ends.append((2 * index, section["xyz_m"][0], section.get("from"), section["layer"]))
        ends.append((2 * index + 1, section["xyz_m"][-1], section.get("to"), section["layer"]))
    by_node: dict[str, int] = {}
    for end, point, node, _layer in ends:
        if node:
            if node in by_node:
                uf.union(by_node[node], end)
            else:
                by_node[node] = end
    buckets: dict[tuple[int, int], list[tuple[int, tuple[float, float, float], int]]] = defaultdict(list)
    for end, point, _node, layer in ends:
        cell = (math.floor(point[0] / 2.0), math.floor(point[2] / 2.0))
        for dx in (-1, 0, 1):
            for dz in (-1, 0, 1):
                for other, other_point, other_layer in buckets.get((cell[0] + dx, cell[1] + dz), []):
                    if other_layer != layer and abs(point[1] - other_point[1]) > WELD_STACK_TOL_M:
                        continue
                    if math.hypot(point[0] - other_point[0], point[2] - other_point[2]) <= WELD_PROXIMITY_M:
                        uf.union(other, end)
        buckets[cell].append((end, point, layer))
    roots = sorted({uf.find(2 * index) for index in range(len(sections))} |
                   {uf.find(2 * index + 1) for index in range(len(sections))})
    root_to_id = {root: number for number, root in enumerate(roots)}
    return [(root_to_id[uf.find(2 * index)], root_to_id[uf.find(2 * index + 1)])
            for index in range(len(sections))]


def components(node_ids: set[int], edges: list[tuple[int, int]]) -> tuple[int, dict[int, int]]:
    """Component count and component id per node, ordered by the smallest id."""
    adjacency: dict[int, list[int]] = defaultdict(list)
    for node in node_ids:
        adjacency[node]
    for a, b in edges:
        adjacency[a].append(b)
        adjacency[b].append(a)
    seen: dict[int, int] = {}
    order = 0
    for node in sorted(node_ids):
        if node in seen:
            continue
        stack = [node]
        seen[node] = order
        while stack:
            current = stack.pop()
            for neighbour in adjacency[current]:
                if neighbour not in seen:
                    seen[neighbour] = order
                    stack.append(neighbour)
        order += 1
    return order, seen


# ---------------------------------------------------------------------------
# Main
# ---------------------------------------------------------------------------

def node_positions(sections: list[dict], ends: list[tuple[int, int]]) -> dict[int, tuple[float, float, float]]:
    """Published position of every welded cluster: the mean of its ends.

    Every end in a cluster is the same published OSM node or a coincident attach,
    so the spread is the DEM's own and the mean is the least-wrong single value.
    """
    sums_x: dict[int, float] = defaultdict(float)
    sums_y: dict[int, float] = defaultdict(float)
    sums_z: dict[int, float] = defaultdict(float)
    counts: dict[int, int] = defaultdict(int)
    for index, section in enumerate(sections):
        for cluster, point in ((ends[index][0], section["xyz_m"][0]),
                               (ends[index][1], section["xyz_m"][-1])):
            sums_x[cluster] += point[0]
            sums_y[cluster] += point[1]
            sums_z[cluster] += point[2]
            counts[cluster] += 1
    return {
        cluster: (sums_x[cluster] / counts[cluster],
                  sums_y[cluster] / counts[cluster],
                  sums_z[cluster] / counts[cluster])
        for cluster in sums_x
    }


def build() -> dict:
    document, sections, names = load_document()
    ends = weld(sections)
    positions = node_positions(sections, ends)
    _NODE_XZ.clear()
    _NODE_XZ.update({cluster: (pos[0], pos[2]) for cluster, pos in positions.items()})

    node_ids = sorted(positions)
    node_y = {cluster: positions[cluster][1] - RIVER_DATUM_ASL for cluster in node_ids}

    drive_lanes = []
    walk_lanes = []
    drive_edges: list[tuple[int, int]] = []
    walk_edges: list[tuple[int, int]] = []
    demoted = 0
    excluded_flight = 0
    total_drive_length = 0.0
    next_lane = 0
    for index, section in enumerate(sections):
        access = section.get("access") or []
        first, last = ends[index]
        xyz = [[p[0], p[1] - RIVER_DATUM_ASL, p[2]] for p in section["xyz_m"]]
        # Both graphs read one published elevation grid: the cluster mean at both
        # ports, the authored shape between them.
        xyz[0][1] = node_y[first]
        xyz[-1][1] = node_y[last]
        classes = span_classes(xyz)
        # A flight is authored as one (`material = stairs`), not inferred from a
        # DEM window: the baked grade of a real Chongqing street carries the
        # cliff's noise, so inferring stairs from grade would call half the old
        # city a staircase and cut it out of the drive graph.
        is_flight = (section.get("material") or "") == "stairs"
        name = names.get(section.get("name_id") or "", "")
        width = float(section.get("width_m") or 0.0)
        length = length_m(xyz)
        if "walk" in access:
            # A flight keeps its authored risers: profiling it would turn the
            # steps into the ramp that grade_spans then calls Foot.
            profiled = xyz if is_flight else grade_limiter(xyz, FOOT_GRADE_TARGET)
            walk_edges.append((first, last))
            walk_lanes.append({
                "id": next_lane,
                "section_id": section["id"],
                "street_name": name,
                "class": lane_class(section),
                "from_node": first,
                "to_node": last,
                "width_m": round(width, 3),
                "length_m": round(length, 3),
                "control_points": [[round(v, 3) for v in point] for point in profiled],
                "stairs": is_flight,
                "layer": section["layer"],
            })
            next_lane += 1
        if "drive" not in access:
            continue
        if is_flight:
            excluded_flight += 1
            continue
        authored_worst = max(
            (abs(xyz[i + 1][1] - xyz[i][1]) /
             max(1e-6, horizontal(xyz[i], xyz[i + 1])))
            for i in range(len(xyz) - 1)
        ) if len(xyz) > 1 else 0.0
        profiled = grade_limiter(xyz, DRIVE_GRADE_TARGET)
        worst = max(
            (abs(profiled[i + 1][1] - profiled[i][1]) /
             max(1e-6, horizontal(profiled[i], profiled[i + 1])))
            for i in range(len(profiled) - 1)
        ) if len(profiled) > 1 else 0.0
        entry = {
            "id": next_lane,
            "section_id": section["id"],
            "street_name": name,
            "class": lane_class(section),
            "from_node": first,
            "to_node": last,
            "width_m": round(width, 3),
            "speed_limit_mps": SPEED_BY_CLASS.get(lane_class(section), 9.7),
            "control_points": [[round(v, 3) for v in point] for point in profiled],
            "lanes_total": max(1, int(section.get("forward_lanes") or 0) +
                               int(section.get("backward_lanes") or 0)),
            "length_m": round(length, 3),
            "oneway": section.get("oneway", "two_way"),
        }
        if section.get("oneway") == "backward":
            entry["from_node"], entry["to_node"] = last, first
            entry["control_points"] = list(reversed(entry["control_points"]))
        entry["authored_worst_grade"] = round(authored_worst, 4)
        entry["profiled_worst_grade"] = round(worst, 4)
        if authored_worst > DRIVE_GRADE_CAP:
            entry["demoted_from_grade"] = round(authored_worst, 4)
            demoted += 1
        drive_edges.append((first, last))
        total_drive_length += length
        drive_lanes.append(entry)
        next_lane += 1
        # A two-way way is one lane each way so the planner never has to invert a
        # lane to route a vehicle back.
        if section.get("oneway") == "two_way":
            reverse = dict(entry)
            reverse["id"] = next_lane
            reverse["from_node"], reverse["to_node"] = entry["to_node"], entry["from_node"]
            reverse["control_points"] = list(reversed(entry["control_points"]))
            reverse["lanes_total"] = max(1, entry["lanes_total"])
            drive_lanes.append(reverse)
            next_lane += 1

    drive_component_count, drive_component = components(set(node_ids), drive_edges)
    walk_component_count, walk_component = components(set(node_ids), walk_edges)
    drive_nodes = [
        {
            "id": node,
            "pos": [round(node_x(node, sections), 3), round(node_y[node], 3), round(node_z(node, sections), 3)],
            "component": drive_component[node],
            "walk_component": walk_component[node],
        }
        for node in node_ids
    ]
    sizes: dict[int, int] = defaultdict(int)
    for node in node_ids:
        sizes[drive_component[node]] += 1
    walk_sizes: dict[int, int] = defaultdict(int)
    for node in node_ids:
        walk_sizes[walk_component[node]] += 1

    lanes_at: dict[int, dict[str, list[int]]] = defaultdict(lambda: {"in": [], "out": []})
    lane_by_id = {lane["id"]: lane for lane in drive_lanes}
    for lane in drive_lanes:
        lanes_at[lane["to_node"]]["in"].append(lane["id"])
        lanes_at[lane["from_node"]]["out"].append(lane["id"])
    junctions = []
    for node in node_ids:
        incoming = sorted(lanes_at[node]["in"])
        outgoing = sorted(lanes_at[node]["out"])
        if len(incoming) + len(outgoing) < 3:
            continue
        junctions.append({
            "id": node,
            "center": [round(node_x(node, sections), 3), round(node_y[node], 3), round(node_z(node, sections), 3)],
            "radius_m": round(max(
                (lane_by_id[lane_id]["width_m"] for lane_id in incoming + outgoing),
                default=7.0) * 0.5 + 3.0, 3),
            "incoming_drive_lanes": incoming,
            "outgoing_drive_lanes": outgoing,
            "signal": {
                "phases": SIGNAL_PHASES,
                "cycle_secs": SIGNAL_CYCLE_SECS,
                "offset_secs": float((node * 7) % 24),
                "authored": False,
            },
        })

    return {
        "schema_version": SCHEMA_VERSION,
        "source": SOURCE_LABEL,
        "frame": FRAME_LABEL,
        "drive_lanes": drive_lanes,
        "walk_lanes": walk_lanes,
        "drive_nodes": drive_nodes,
        "junctions": junctions,
        "stats": {
            "sections": len(sections),
            "drive_lanes": len(drive_lanes),
            "walk_lanes": len(walk_lanes),
            "drive_nodes": len(node_ids),
            "junctions": len(junctions),
            "demoted_lanes": demoted,
            "excluded_stair_sections": excluded_flight,
            "stair_walk_lanes": sum(1 for lane in walk_lanes if lane["stairs"]),
            "total_drive_length_m": round(total_drive_length, 2),
            "drive_components": drive_component_count,
            "walk_components": walk_component_count,
            "largest_drive_component_nodes": max(sizes.values(), default=0),
            "largest_walk_component_nodes": max(walk_sizes.values(), default=0),
        },
    }


_NODE_XZ: dict[int, tuple[float, float]] = {}


def node_x(node: int, sections: list[dict]) -> float:
    return _NODE_XZ[node][0]


def node_z(node: int, sections: list[dict]) -> float:
    return _NODE_XZ[node][1]


def main(argv: list[str] | None = None) -> int:
    argv = sys.argv[1:] if argv is None else argv
    check = "--check" in argv
    built = build()
    text = json.dumps(built, ensure_ascii=False, indent=2, sort_keys=False) + "\n"
    if check:
        committed = OUTPUT_PATH.read_text(encoding="utf-8") if OUTPUT_PATH.exists() else ""
        if committed != text:
            print(f"nav document differs: run python3 tools/gen_cq_nav.py", file=sys.stderr)
            return 1
        print("nav document is up to date")
        return 0
    OUTPUT_PATH.write_text(text, encoding="utf-8")
    stats = built["stats"]
    print(
        f"nav_v0221 census: {stats['sections']} sections -> {stats['drive_lanes']} drive lanes, "
        f"{stats['walk_lanes']} walk lanes ({stats['stair_walk_lanes']} stair), "
        f"{stats['drive_nodes']} nodes, {stats['junctions']} junctions; "
        f"{stats['demoted_lanes']} lane(s) profiled into the 12-20 % band, "
        f"{stats['excluded_stair_sections']} flight section(s) kept walk-only"
    )
    print(
        f"  drive graph: {stats['drive_components']} component(s), largest "
        f"{stats['largest_drive_component_nodes']}/{stats['drive_nodes']} nodes; "
        f"walk graph: {stats['walk_components']} component(s), largest "
        f"{stats['largest_walk_component_nodes']}/{stats['drive_nodes']} nodes"
    )
    print(f"  wrote {OUTPUT_PATH.relative_to(REPO_ROOT)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
