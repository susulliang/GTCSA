#!/usr/bin/env python3
"""The visual gold route of v0.2.12, as real OSM way and node ids.

Selected after inspecting the committed extract, not before: the ids below are
the ways the QA walk actually follows, and ``tests/test_bake.py`` re-checks each
claim against the baked document (the ways exist, the junction is a junction,
the side street really slopes, the crossing really stacks two decks).

Route, monument to a second named street:

* stand on the 解放碑 monument deck at (352.8, 696.7) facing 朝天门
  (1009.79, 435.75); the Apple Store at (314.0, 664.0) is on the left;
* the monument stands inside the 解放碑广场 pedestrian ring (way 1358370847);
* walk south-east on 邹容路, the pedestrian shopping street (way 589450449);
* pass the real same-level junction at node 733201264 (layer 0), shared by
  邹容路 (589450449, 1413835647) and 八一路 (59146720, 589450447);
* continue on 八一路 (way 59146720): a named street that climbs 12 % toward
  中华路;
* 正阳街 (way 59146704) is the sloping side street off 八一路 (node 733200978),
  and 八一路 passes over the underground 解放碑 service road at layer -4
  (way 1206032658), which is the stacked crossing.
"""

from __future__ import annotations

import math

#: Verified plaza deck centre (``geography_cq.rs: MONUMENT_X/Z``).
MONUMENT_XZ = (352.8, 696.7)
#: Verified Apple Store centre (``geography_cq.rs: APPLE_X/Z``).
APPLE_XZ = (314.0, 664.0)
#: 朝天门 gate / cruise terminal (``chongqing_landmarks.json``).
CHAOTIANMEN_XZ = (1009.79, 435.75)

GOLD_ROUTE = {
    "start_landmark": "解放碑 / Jiefangbei monument",
    "facing": "朝天门 / Chaotianmen",
    "plaza_ring_way": 1358370847,
    "shopping_street_way": 589450449,
    "shopping_street_name": "邹容路 / Zourong Rd",
    "junction_node": 733201264,
    "second_street_way": 59146720,
    "second_street_name": "八一路 / Bayi Rd",
    "third_street_way": 176968727,
    "third_street_name": "中华路 / Zhonghua Rd",
    "sloping_side_street_way": 59146704,
    "sloping_side_street_name": "正阳街 / Zhengyang St",
    "stacked_crossing_lower_way": 1206032658,
    "stacked_crossing_upper_way": 59146720,
    "way_ids": [1358370847, 589450449, 1413835647, 59146720, 176968727, 59146704, 1206032658],
    "anchors": {
        "解放碑 monument": MONUMENT_XZ,
        "Apple Store": APPLE_XZ,
        "朝天门 Chaotianmen": CHAOTIANMEN_XZ,
    },
}


def heading_deg(from_xz: tuple[float, float], to_xz: tuple[float, float]) -> float:
    """Bearing clockwise from north (+x east, +z south)."""
    dx = to_xz[0] - from_xz[0]
    dz = to_xz[1] - from_xz[1]
    return math.degrees(math.atan2(dx, -dz)) % 360.0


def apple_is_left(facing_from=MONUMENT_XZ, facing_to=CHAOTIANMEN_XZ, apple=APPLE_XZ) -> float:
    """Signed side of the Apple Store against the facing heading.

    Positive means left of the walker.  In this frame (x east, z south) the left
    normal of heading ``h`` is ``(h_z, -h_x)``.
    """
    hx = facing_to[0] - facing_from[0]
    hz = facing_to[1] - facing_from[1]
    ax = apple[0] - facing_from[0]
    az = apple[1] - facing_from[1]
    return ax * hz - az * hx


def gold_route_report(document: dict) -> dict:
    """Describe the route against the baked document (ids, classes, grades)."""
    sections_by_way: dict[int, list[dict]] = {}
    for section in document["sections"]:
        sections_by_way.setdefault(int(section["parent"][1:]), []).append(section)
    names = {entry["id"]: entry for entry in document["names"]}

    def describe(way_id: int) -> dict:
        sections = sections_by_way.get(way_id, [])
        if not sections:
            return {"way_id": way_id, "sections": []}
        name_ids = {section["name_id"] for section in sections if section["name_id"]}
        names_text = [
            f"{names[name_id]['zh']} / {names[name_id].get('en') or '-'}" for name_id in sorted(name_ids)
        ]
        rise = 0.0
        length = 0.0
        for section in sections:
            rise += section["xyz_m"][-1][1] - section["xyz_m"][0][1]
            length += sum(
                math.hypot(b[0] - a[0], b[2] - a[2])
                for a, b in zip(section["xyz_m"], section["xyz_m"][1:])
            )
        return {
            "way_id": way_id,
            "name": names_text,
            "sections": [section["id"] for section in sections],
            "layer": sorted({section["layer"] for section in sections}),
            "access": sorted({tuple(section["access"]) for section in sections})[0],
            "length_m": round(length, 1),
            "rise_m": round(rise, 1),
            "grade_percent": round(100.0 * abs(rise) / length, 1) if length else 0.0,
            "oneway": sorted({section["oneway"] for section in sections}),
            "width_m": sorted({section["width_m"] for section in sections if section["width_m"] is not None}),
        }

    junction_id = f"j:n:{GOLD_ROUTE['junction_node']}"
    junction = next((item for item in document["junctions"] if item["id"] == junction_id), None)
    return {
        "start": {
            "landmark": GOLD_ROUTE["start_landmark"],
            "monument_xz": list(MONUMENT_XZ),
            "facing": GOLD_ROUTE["facing"],
            "heading_deg": round(heading_deg(MONUMENT_XZ, CHAOTIANMEN_XZ), 1),
            "apple_xz": list(APPLE_XZ),
            "apple_side_sign": round(apple_is_left(), 1),
            "apple_is_left": apple_is_left() > 0,
            "distance_monument_to_chaotianmen_m": round(
                math.hypot(CHAOTIANMEN_XZ[0] - MONUMENT_XZ[0], CHAOTIANMEN_XZ[1] - MONUMENT_XZ[1]), 1
            ),
        },
        "plaza_ring": describe(GOLD_ROUTE["plaza_ring_way"]),
        "shopping_street": describe(GOLD_ROUTE["shopping_street_way"]),
        "junction": None
        if junction is None
        else {
            "id": junction["id"],
            "node": GOLD_ROUTE["junction_node"],
            "layer": junction["layer"],
            "approaches": [approach["id"] for approach in junction["approaches"]],
            "allowed_turns": len(junction["allowed_turns"]),
        },
        "second_street": describe(GOLD_ROUTE["second_street_way"]),
        "third_street": describe(GOLD_ROUTE["third_street_way"]),
        "sloping_side_street": describe(GOLD_ROUTE["sloping_side_street_way"]),
        "stacked_crossing": {
            "upper": describe(GOLD_ROUTE["stacked_crossing_upper_way"]),
            "lower": describe(GOLD_ROUTE["stacked_crossing_lower_way"]),
        },
    }
