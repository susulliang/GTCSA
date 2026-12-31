#!/usr/bin/env python3
"""Validate one city plan through the shared profile registry.

``--city hk``      runs the read-only HK gates: ``validate_plan_v0217.py`` plus
                   the ``--check`` path of both HK generators.  Nothing is
                   written and no HK document changes.
``--city chongqing`` validates the authored plan (schema/districts/land use/
                   terrain/lots), the normalized geo import and, when it
                   exists, the committed compiled lot document.

Usage
-----
    python3 tools/validate_city_plan.py --city chongqing
    python3 tools/validate_city_plan.py --city chongqing --json
    python3 tools/validate_city_plan.py --city hk

Exit status: 0 when every check passes, 1 on any failure, 2 when a document
cannot be read.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import subprocess
import sys
from pathlib import Path

import build_city_plan
import city_pipeline
import geo_import

ROOT = city_pipeline.ROOT
TOOLS = ROOT / "tools"


def _run_hk() -> list[dict]:
    rows = []
    for script, extra in (
        ("validate_plan_v0217.py", ()),
        ("build_hk_metamap.py", ("--check",)),
        ("build_hk_chunks.py", ("--check",)),
    ):
        result = subprocess.run(
            [sys.executable, str(TOOLS / script), *extra],
            cwd=ROOT,
            capture_output=True,
            text=True,
        )
        detail = (result.stdout + result.stderr).strip().splitlines()
        rows.append(
            {
                "check": script,
                "ok": result.returncode == 0,
                "detail": detail[-1] if detail else f"exit {result.returncode}",
            }
        )
    return rows


def _run_chongqing(plan_dir: Path) -> list[dict]:
    rows: list[dict] = []
    try:
        plan = build_city_plan.load_plan(plan_dir)
    except SystemExit as exc:
        return [{"check": "plan.load", "ok": False, "detail": str(exc)}]

    for name, check in (
        ("plan.documents", lambda: build_city_plan.validate_plan_documents(plan)),
        ("plan.geography", lambda: build_city_plan.validate_geography(plan)),
    ):
        try:
            check()
            rows.append({"check": name, "ok": True, "detail": "ok"})
        except SystemExit as exc:
            rows.append({"check": name, "ok": False, "detail": str(exc)})

    rows.extend(_frame_checks(plan))
    rows.extend(_confinement_checks(plan))

    geo_rows = geo_import.validate_import(plan_dir)
    bad = geo_import.failures(geo_rows)
    rows.append(
        {
            "check": "geo.import",
            "ok": not bad,
            "detail": f"{len(geo_rows)} checks, {len(bad)} failure(s)",
        }
    )
    rows.extend({"check": f"geo.{row['layer']}.{row['code']}", "ok": False, "detail": row["detail"]} for row in bad)

    document_path = plan_dir / "compiled" / "building_lots.json"
    if not document_path.exists():
        rows.append(
            {"check": "compiled.document", "ok": False, "detail": f"{document_path} is missing"}
        )
        return rows
    try:
        document = city_pipeline.load_json(document_path)
        build_city_plan.validate_document(document, plan)
        fresh = build_city_plan.compile_document(plan)
        drifted = json.dumps(document, indent=1) != json.dumps(fresh, indent=1)
        rows.append(
            {
                "check": "compiled.document",
                "ok": not drifted,
                "detail": "matches a fresh compile" if not drifted else "drifted from a fresh compile",
            }
        )
        rows.extend(_census_checks(plan, document))
    except SystemExit as exc:
        rows.append({"check": "compiled.document", "ok": False, "detail": str(exc)})
    return rows


# ---------------------------------------------------------------------------
# Wall / chunk-set / block / census / confinement gates (v0.2.9)
# ---------------------------------------------------------------------------


def _frame_checks(plan) -> list[dict]:
    checks = [
        ("frame.chunk_set", lambda: _check_chunk_set(plan)),
        ("frame.wall", lambda: _check_wall(plan)),
        ("frame.water", lambda: _check_water(plan)),
        ("frame.blocks", lambda: _check_blocks(plan)),
    ]
    rows = []
    for name, check in checks:
        try:
            detail = check()
            rows.append({"check": name, "ok": True, "detail": detail or "ok"})
        except SystemExit as exc:
            rows.append({"check": name, "ok": False, "detail": str(exc)})
    return rows


def _check_chunk_set(plan) -> str:
    """Recompute the wall-touched cells from wall.json and compare."""
    ring = plan.geo.project_points(plan.wall["wall"]["ring"])
    grid = plan.chunk_grid
    chunk = float(plan.frame["chunk_size_m"])
    touched = set()
    half = 0
    for cx in range(int(grid["cx_min"]), int(grid["cx_max"]) + 1):
        for cz in range(int(grid["cz_min"]), int(grid["cz_max"]) + 1):
            area = _clip_area(ring, cx * chunk, cz * chunk, (cx + 1) * chunk, (cz + 1) * chunk)
            if area > 1.0:
                touched.add((cx, cz))
                if area >= 0.5 * chunk * chunk:
                    half += 1
    shipped = {(cx, cz) for cx in range(6) for cz in range(7)}
    expected = touched | shipped
    declared = {
        (int(cx), int(cz))
        for district in plan.districts["districts"]
        for cx, cz in district["chunks"]
    }
    if declared != expected:
        missing = sorted(expected - declared)
        extra = sorted(declared - expected)
        raise SystemExit(f"chunk set does not match the circuit: missing {missing[:6]} extra {extra[:6]}")
    schema = plan.schema["chunk_set"]
    if len(touched) != int(schema["wall_touched"]):
        raise SystemExit(f"wall touches {len(touched)} cells, schema.json declares {schema['wall_touched']}")
    if half != int(schema["wall_touched_ge50pct"]):
        raise SystemExit(f"{half} cells are at least half land, schema.json declares {schema['wall_touched_ge50pct']}")
    if len(declared) != int(schema["total"]):
        raise SystemExit(f"chunk set has {len(declared)} cells, schema.json declares {schema['total']}")
    return f"{len(declared)} chunks = {len(touched)} wall-touched + 42 shipped ({len(touched & shipped)} overlap)"


def _check_wall(plan) -> str:
    ring = plan.geo.project_points(plan.wall["wall"]["ring"])
    length = sum(
        math.hypot(b[0] - a[0], b[1] - a[1]) for a, b in zip(ring, ring[1:])
    )
    declared = float(plan.wall["wall"]["length_m"])
    if abs(length - declared) > 1.0:
        raise SystemExit(f"wall.json length_m {declared} does not match the ring ({length:.1f} m)")
    area = abs(_ring_area(ring)) / 1_000_000.0
    if abs(area - float(plan.wall["wall"]["area_km2"])) > 0.01:
        raise SystemExit("wall.json area_km2 does not match the ring")
    bounds = plan.frame["bounds_m"]
    for gate in plan.wall["gates"]:
        point = plan.geo.project(*gate["point"])
        if not (
            bounds["min"][0] <= point[0] <= bounds["max"][0]
            and bounds["min"][1] <= point[1] <= bounds["max"][1]
        ):
            raise SystemExit(f"gate {gate['id']} falls outside the frame bounds")
    return f"{length:.1f} m, {area:.3f} km2, {len(plan.wall['gates'])} gates"


def _check_water(plan) -> str:
    bodies = {row["id"]: row for row in plan.water["bodies"]}
    areas = {
        key: abs(_ring_area(plan.geo.project_points(row["ring"]))) for key, row in bodies.items()
    }
    yangtze = areas["cq028:water:yangtze"]
    jialing = areas["cq028:water:jialing"]
    if yangtze <= jialing:
        raise SystemExit("the Yangtze body must be larger than the Jialing body")
    if yangtze + jialing < 1_000_000:
        raise SystemExit("the water bodies are too small to be the two rivers")
    return f"Yangtze {yangtze / 1e6:.2f} km2, Jialing {jialing / 1e6:.2f} km2"


def _check_blocks(plan) -> str:
    ring = plan.geo.project_points(plan.wall["wall"]["ring"])
    wall_area = abs(_ring_area(ring))
    water = [plan.geo.project_points(body["ring"]) for body in plan.water["bodies"]]
    total = 0.0
    for block in plan.blocks["blocks"]:
        area = float(block["area_m2"])
        if area < float(plan.schema["block_contract"]["min_area_m2"]):
            raise SystemExit(f"block {block['id']} is under the area floor")
        centre = (float(block["center"][0]), float(block["center"][1]))
        if not _point_in_ring(centre, ring):
            raise SystemExit(f"block {block['id']} centre is outside the circuit")
        if any(_point_in_ring(centre, body) for body in water):
            raise SystemExit(f"block {block['id']} centre stands in water")
        total += area
    if total > wall_area:
        raise SystemExit("the blocks cover more ground than the circuit encloses")
    return f"{len(plan.blocks['blocks'])} blocks, {total / 1e6:.3f} of {wall_area / 1e6:.3f} km2"


def _confinement_checks(plan) -> list[dict]:
    try:
        detail = _check_confinement(plan)
        return [{"check": "frame.confinement", "ok": True, "detail": detail}]
    except SystemExit as exc:
        return [{"check": "frame.confinement", "ok": False, "detail": str(exc)}]


def _check_confinement(plan) -> str:
    """Pin the shipped 42 chunks and prove the plan still carries their buildings."""
    shipped_path = ROOT / "assets" / "maps" / "chongqing_cbd" / "building_lots.json"
    shipped = city_pipeline.load_json(shipped_path)
    rows = shipped["chunks"]
    canonical = json.dumps(rows, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode("utf-8")
    digest = hashlib.sha256(canonical).hexdigest()
    census_path = plan.plan_dir / "compiled" / "frame_census.json"
    if not census_path.exists():
        raise SystemExit("compiled/frame_census.json is missing")
    census = city_pipeline.load_json(census_path)
    pinned = census["existing_slice"]
    if pinned["rows_sha256"] != digest:
        raise SystemExit(
            "the shipped chongqing_cbd chunk rows changed: the v0.2.9 expansion is not confined"
        )
    coords = {(int(row["cx"]), int(row["cz"])) for row in rows}
    if coords != {(cx, cz) for cx in range(6) for cz in range(7)}:
        raise SystemExit("the shipped slice is no longer the 6 x 7 window")
    declared = {
        (int(cx), int(cz))
        for district in plan.districts["districts"]
        for cx, cz in district["chunks"]
    }
    if not coords <= declared:
        raise SystemExit("the plan chunk set dropped a shipped slice chunk")
    footprints = {int(feature["osm_id"]): feature for feature in plan.geo.features("footprints")}
    heights = {feature["footprint_id"]: feature for feature in plan.geo.features("heights")}
    matched = 0
    outside = []
    for row in rows:
        for lot in row["lots"]:
            osm_id = lot.get("osm_id")
            feature = footprints.get(osm_id)
            if feature is None:
                outside.append(osm_id)
                continue
            if max(
                abs(float(feature["size_m"][0]) - float(lot["size"][0])),
                abs(float(feature["size_m"][1]) - float(lot["size"][1])),
            ) > 0.05:
                raise SystemExit(f"shipped lot {osm_id} changed size in the plan")
            height = heights[feature["id"]]["height_m"]
            if abs(float(height) - float(lot["height_m"])) > 0.05:
                raise SystemExit(f"shipped lot {osm_id} changed height in the plan")
            centre = plan.geo.project(*feature["center"])
            if math.hypot(centre[0] - lot["center"][0], centre[1] - lot["center"][1]) > 0.02:
                raise SystemExit(f"shipped lot {osm_id} moved in the plan")
            matched += 1
    expected_outside = int(pinned["lots"]) - matched
    if expected_outside != 5:
        raise SystemExit(
            f"{expected_outside} shipped lots are outside the plan building set, the documented count is 5"
        )
    return (
        f"42 shipped chunks digest {digest[:12]}, {matched}/{pinned['lots']} lots identical "
        f"({expected_outside} lie outside the circuit)"
    )


def _census_checks(plan, document) -> list[dict]:
    try:
        detail = _check_census(plan, document)
        return [{"check": "frame.census", "ok": True, "detail": detail}]
    except SystemExit as exc:
        return [{"check": "frame.census", "ok": False, "detail": str(exc)}]


def _check_census(plan, document) -> str:
    path = plan.plan_dir / "compiled" / "frame_census.json"
    census = city_pipeline.load_json(path)
    counts = document["counts"]
    frame = document["frame_census"]
    if int(census["chunks"]["total"]) != counts["chunks"]:
        raise SystemExit("census chunk count disagrees with the compiled rows")
    if int(census["blocks"]["total"]) != len(plan.blocks["blocks"]):
        raise SystemExit("census block count disagrees with blocks.json")
    if int(census["buildings"]["total"]) != len(plan.geo.features("footprints")):
        raise SystemExit("census building count disagrees with geo/footprints.json")
    if int(census["buildings"]["total"]) != int(frame["buildings"]["total"]):
        raise SystemExit("census building count disagrees with the compiled frame census")
    if int(census["gates"]["total"]) != len(plan.wall["gates"]):
        raise SystemExit("census gate count disagrees with wall.json")
    if abs(float(census["wall"]["length_m"]) - float(plan.wall["wall"]["length_m"])) > 0.5:
        raise SystemExit("census wall length disagrees with wall.json")
    if int(census["chunks"]["total"]) != int(plan.schema["chunk_set"]["total"]):
        raise SystemExit("census chunk count disagrees with schema.json#chunk_set")
    if census["licence"]["osm"].split(",")[0] != "ODbL-1.0":
        raise SystemExit("census lost the ODbL licence line")
    return (
        f"{census['chunks']['total']} chunks, {census['blocks']['total']} blocks, "
        f"{census['buildings']['total']} buildings, {census['wall']['length_m']:.0f} m wall, "
        f"{census['gates']['total']} gates"
    )


def _ring_area(points) -> float:
    total = 0.0
    for (ax, az), (bx, bz) in zip(points, points[1:] + points[:1]):
        total += ax * bz - bx * az
    return total * 0.5


def _point_in_ring(point, ring) -> bool:
    x, z = point
    inside = False
    for (ax, az), (bx, bz) in zip(ring, ring[1:]):
        if (az > z) != (bz > z):
            if x < ax + (z - az) * (bx - ax) / (bz - az):
                inside = not inside
    return inside


def _clip_area(ring, x0: float, z0: float, x1: float, z1: float) -> float:
    """Area of a polygon clipped to an axis-aligned rectangle (Sutherland-Hodgman)."""
    polygon = list(ring)
    for inside, intersect in (
        (lambda p: p[0] >= x0, lambda a, b: _cut_x(a, b, x0)),
        (lambda p: p[0] <= x1, lambda a, b: _cut_x(a, b, x1)),
        (lambda p: p[1] >= z0, lambda a, b: _cut_z(a, b, z0)),
        (lambda p: p[1] <= z1, lambda a, b: _cut_z(a, b, z1)),
    ):
        polygon = _clip_edge(polygon, inside, intersect)
        if not polygon:
            return 0.0
    return abs(_ring_area(polygon + [polygon[0]]))


def _clip_edge(polygon, inside, intersect):
    output = []
    previous = polygon[-1]
    for current in polygon:
        if inside(current):
            if not inside(previous):
                output.append(intersect(previous, current))
            output.append(current)
        elif inside(previous):
            output.append(intersect(previous, current))
        previous = current
    return output


def _cut_x(a, b, x):
    t = (x - a[0]) / (b[0] - a[0])
    return (x, a[1] + t * (b[1] - a[1]))


def _cut_z(a, b, z):
    t = (z - a[1]) / (b[1] - a[1])
    return (a[0] + t * (b[0] - a[0]), z)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    city_pipeline.add_city_argument(parser)
    parser.add_argument("--json", action="store_true", help="emit the checks as JSON")
    parser.add_argument(
        "--plan-dir",
        type=Path,
        default=None,
        help="validate a copied plan directory instead of the committed one",
    )
    args = parser.parse_args(argv)

    profile = city_pipeline.profile(args.city)
    if profile.id == "hk":
        rows = _run_hk()
    else:
        rows = _run_chongqing(args.plan_dir or profile.plan_dir)

    failures = [row for row in rows if not row["ok"]]
    if args.json:
        print(json.dumps({"city": profile.id, "checks": rows, "failures": len(failures)}, indent=2))
    else:
        for row in rows:
            mark = "ok  " if row["ok"] else "FAIL"
            print(f"{mark} {row['check']}: {row['detail']}")
        print(f"\n{profile.id}: {len(rows) - len(failures)} passed, {len(failures)} failed")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
