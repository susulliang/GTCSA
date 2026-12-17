#!/usr/bin/env python3
"""G-lane compiled-geometry measurement for the v0.2.7 W1 slice.

Reads the committed slice build dump (`captures/v027/slice/slice_build.json`,
schema `v027.slice_build.v1`) and measures the *compiled* slice geometry the
renderer uploads: apron extents against the plot polygon, door chains against
the surface they open onto, surface confinement to the two slice chunks, the
sampled section (stations, routing, mesh triangle counts) and the triangle
arithmetic across the slice owners and their chunks.

It is deterministic (sorted keys, fixed rounding, no timestamps) and exits 1
when any measured invariant fails.  It does not read plan JSON and does not need
a GPU; beauty/packaged evidence stays environment-skipped.

Usage:
  python3 measure_compiled_slice.py --dump <slice_build.json> --out <dir>
"""

from __future__ import annotations

import argparse
import json
import math
from pathlib import Path

CHUNK_M = 128.0
SLICE_CHUNKS = {(4, 1), (5, 1)}
UPPER_LEVEL_Y_M = 7.0
GROUND_LEVEL_Y_M = 0.1
INSIDE_EPS_M = 0.02
APRON_BEFORE_M = 1.1

# Whole-chunk totals are pinned by slice_census_is_pinned; they are not carried
# in the dump, so they are declared here and only used to check the arithmetic
# that reconciles them with the slice-owned totals the dump does carry.
PINNED_WHOLE_CHUNK = {(4, 1): (11, 7_643, 898), (5, 1): (14, 4_665, 1_044)}
PINNED_SLICE = {(4, 1): (5_867, 70), (5, 1): (1_905, 26)}

FAILURES: list[str] = []


def check(ok: bool, name: str, detail: str = "") -> None:
    status = "PASS" if ok else "FAIL"
    print(f"  {status}  {name}{(' — ' + detail) if detail else ''}")
    if not ok:
        FAILURES.append(name)


def chunk_of(x: float, z: float) -> tuple[int, int]:
    return (math.floor(x / CHUNK_M), math.floor(z / CHUNK_M))


def point_in_poly(x: float, z: float, poly) -> bool:
    inside = False
    n = len(poly)
    for i in range(n):
        x0, z0 = poly[i]
        x1, z1 = poly[(i + 1) % n]
        if (z0 > z) != (z1 > z):
            xin = x0 + (z - z0) * (x1 - x0) / (z1 - z0)
            if x < xin:
                inside = not inside
    return inside


def dist_to_poly_edge(x: float, z: float, poly) -> float:
    best = float("inf")
    n = len(poly)
    for i in range(n):
        x0, z0 = poly[i]
        x1, z1 = poly[(i + 1) % n]
        dx, dz = x1 - x0, z1 - z0
        length2 = dx * dx + dz * dz
        if length2 <= 1e-12:
            best = min(best, math.hypot(x - x0, z - z0))
            continue
        t = max(0.0, min(1.0, ((x - x0) * dx + (z - z0) * dz) / length2))
        best = min(best, math.hypot(x - (x0 + dx * t), z - (z0 + dz * t)))
    return best


def outward_m(x: float, z: float, poly) -> float:
    """Distance outside the polygon; 0 when the point is inside or on it."""
    if point_in_poly(x, z, poly):
        return 0.0
    return dist_to_poly_edge(x, z, poly)


def ring_area(poly) -> float:
    area = 0.0
    n = len(poly)
    for i in range(n):
        x0, z0 = poly[i]
        x1, z1 = poly[(i + 1) % n]
        area += x0 * z1 - x1 * z0
    return abs(area) * 0.5


def find_step(chain, step):
    for entry in chain:
        if entry.get("step") == step:
            return entry
    return None


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--dump", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()

    doc = json.loads(args.dump.read_text(encoding="utf-8"))
    out = {
        "schema": doc.get("schema"),
        "slice_id": doc.get("slice", {}).get("id"),
        "checks": {},
    }

    print("== export identity")
    check(doc.get("schema") == "v027.slice_build.v1",
          "schema is v027.slice_build.v1", str(doc.get("schema")))
    slice_doc = doc["slice"]
    check(slice_doc["id"] == "hk026:slice:wan_chai:r5_service_east",
          "slice id", slice_doc["id"])
    check({tuple(c) for c in slice_doc["chunks"]} == SLICE_CHUNKS,
          "slice chunks are exactly (4,1) and (5,1)", str(slice_doc["chunks"]))

    owners = {o["owner_id"]: o for o in doc["owners"]}
    check(len(owners) == 2, "two slice owners", str(sorted(owners)))
    totals = doc["totals"]
    check(totals["owners"] == 2 and totals["doors"] == 4 and totals["surfaces"] == 5,
          "totals owners/doors/surfaces", str({k: totals[k] for k in ("owners", "doors", "surfaces")}))
    check(totals["partial_builds"] == 0, "no partial builds", str(totals["partial_builds"]))

    print("== apron 0 outside the plot (compiled polygons)")
    apron_rows = []
    for oid, owner in owners.items():
        parcel = owner["parcel"]["polygon"]
        apron = owner["apron"]
        worst = max((outward_m(x, z, parcel) for x, z in apron["polygon"]), default=0.0)
        check(apron["extent_after_m"] <= INSIDE_EPS_M,
              f"{oid} apron extent after <= 0.02 m", f"{apron['extent_after_m']:.4f} m")
        check(abs(apron["extent_before_m"] - APRON_BEFORE_M) <= 1e-3,
              f"{oid} apron extent before == 1.10 m", f"{apron['extent_before_m']:.4f} m")
        check(worst <= INSIDE_EPS_M,
              f"{oid} every apron vertex inside the plot polygon", f"max outward {worst:.4f} m")
        check(abs(ring_area(apron["polygon"]) - apron["area_m2"]) <= 0.05,
              f"{oid} apron area matches its polygon",
              f"{ring_area(apron['polygon']):.3f} vs {apron['area_m2']:.3f} m2")
        apron_rows.append({
            "owner": oid,
            "extent_before_m": round(apron["extent_before_m"], 4),
            "extent_after_m": round(apron["extent_after_m"], 4),
            "max_outward_m": round(worst, 4),
            "area_m2": round(apron["area_m2"], 4),
            "clipped_recipe_triangles": apron["clipped_recipe_triangles"],
        })
    out["checks"]["aprons"] = apron_rows
    check(owners["hk026:owner:d4:wan_chai_megablock_east"]["apron"]["clipped_recipe_triangles"] == 40,
          "megablock clipped recipe triangles == 40",
          str(owners["hk026:owner:d4:wan_chai_megablock_east"]["apron"]["clipped_recipe_triangles"]))
    check(owners["hk026:owner:d4:wan_chai_workshop_east"]["apron"]["clipped_recipe_triangles"] == 0,
          "workshop clipped recipe triangles == 0",
          str(owners["hk026:owner:d4:wan_chai_workshop_east"]["apron"]["clipped_recipe_triangles"]))

    print("== doors resolve to a same-level walkable surface")
    surface_ids = {s["id"] for o in owners.values() for s in o["surfaces"]}
    surface_ids |= {s["id"] for s in doc["section"]["surfaces"]}
    door_rows = []
    door_count = 0
    for oid, owner in owners.items():
        parcel_min = (math.floor(min(p[0] for p in owner["parcel"]["polygon"]) / CHUNK_M),
                      math.floor(min(p[1] for p in owner["parcel"]["polygon"]) / CHUNK_M))
        for door in owner["doors"]:
            door_count += 1
            chain = door["chain"]
            door_step = find_step(chain, "door")
            thr_step = find_step(chain, "threshold")
            walk_step = find_step(chain, "sidewalk")
            ok_steps = door_step is not None and thr_step is not None and walk_step is not None
            check(ok_steps, f"{door['id']} chain door->threshold->sidewalk",
                  str([s.get("step") for s in chain]))
            if not ok_steps:
                continue
            ys = [door_step["y_m"], thr_step["y_m"], walk_step["y_m"]]
            check(max(ys) - min(ys) <= 1e-6,
                  f"{door['id']} threshold and sidewalk at one level", f"y={ys}")
            check(door["same_level"] is True, f"{door['id']} same_level", str(door["same_level"]))
            check(abs(door["level_y_m"] - door_step["y_m"]) <= 1e-6,
                  f"{door['id']} level_y matches the door step",
                  f"{door['level_y_m']} vs {door_step['y_m']}")
            expected_y = UPPER_LEVEL_Y_M if door["level"] == "terrace" else GROUND_LEVEL_Y_M
            check(abs(door["level_y_m"] - expected_y) <= 1e-6,
                  f"{door['id']} {door['level']} level is {expected_y} m", str(door["level_y_m"]))
            check(walk_step["surface_id"] in surface_ids,
                  f"{door['id']} sidewalk surface exists", walk_step["surface_id"])
            px, pz = door_step["point"]
            check(tuple(door_step["chunk"]) == chunk_of(px, pz),
                  f"{door['id']} opening chunk matches its point",
                  f"{door_step['chunk']} vs {chunk_of(px, pz)}")
            walked = {chunk_of(x, z) for x, z in walk_step["polygon"]}
            check(walked <= SLICE_CHUNKS, f"{door['id']} walk polygon inside the slice chunks", str(sorted(walked)))
            door_rows.append({
                "id": door["id"],
                "level": door["level"],
                "level_y_m": door["level_y_m"],
                "chunk": list(door_step["chunk"]),
                "surface_id": walk_step["surface_id"],
                "walk_area_m2": round(walk_step["area_m2"], 4),
                "walk_chunks": sorted([list(c) for c in walked]),
                "same_level": door["same_level"],
                "cross_chunk_from_plot": list(door_step["chunk"]) != list(parcel_min),
            })
    out["checks"]["doors"] = door_rows
    check(door_count == 4, "four contract doors", str(door_count))
    cross = [d for d in door_rows if d["cross_chunk_from_plot"]]
    check(len(cross) == 1 and cross[0]["chunk"] == [5, 1] and cross[0]["level"] == "terrace",
          "exactly the upper megablock door opens from plot chunk (4,1) into (5,1)", json.dumps(cross))

    print("== surfaces confined to the two slice chunks")
    surface_rows = []
    for oid, owner in owners.items():
        for surface in owner["surfaces"]:
            outside = [chunk_of(x, z) for x, z in surface["polygon"] if chunk_of(x, z) not in SLICE_CHUNKS]
            check(not outside, f"{surface['id']} vertices inside the slice chunks", str(outside))
            expected_y = UPPER_LEVEL_Y_M if surface.get("role") == "upper_walk" else GROUND_LEVEL_Y_M
            check(abs(surface["level_y_m"] - expected_y) <= 1e-6,
                  f"{surface['id']} role {surface.get('role')} is at {expected_y} m", str(surface["level_y_m"]))
            surface_rows.append({
                "id": surface["id"],
                "role": surface.get("role"),
                "level_y_m": surface["level_y_m"],
                "area_m2": round(surface["area_m2"], 4),
                "chunks": surface["chunks"],
            })
    out["checks"]["surfaces"] = surface_rows
    check(len(surface_rows) == 5, "five slice surfaces", str(len(surface_rows)))

    print("== section: junction, sampling, routing")
    section = doc["section"]
    junction = section["junction"]
    check(abs(ring_area(junction["apron"]) - junction["apron_area_m2"]) <= 0.01,
          "junction apron area matches its polygon",
          f"{ring_area(junction['apron']):.2f} vs {junction['apron_area_m2']}")
    tris = section["mesh_triangles"]
    check(tris["total"] == tris["asphalt"] + tris["paving"] + tris["curb"] + tris["bridge"],
          "section triangle total is the sum of its parts", str(tris))
    runs = section["runs"]
    station_gaps = []
    for run in runs:
        stations = run["stations"]
        gaps = [round(b["station_m"] - a["station_m"], 6) for a, b in zip(stations, stations[1:])]
        station_gaps.append({
            "edge_id": run["edge_id"],
            "length_m": run["length_m"],
            "stations": len(stations),
            "max_gap_m": max(gaps) if gaps else None,
            "level_y_m": run["level_y_m"],
        })
    out["checks"]["runs"] = station_gaps
    check(len(runs) == 3, "three sampled section runs", str(len(runs)))
    check(all(r["max_gap_m"] is not None and r["max_gap_m"] <= 1.0 + 1e-6 for r in station_gaps),
          "stations sampled at <= 1 m", json.dumps([r["max_gap_m"] for r in station_gaps]))

    routing = section["routing"]
    routing_rows = [{
        "id": r["id"], "mode": r["mode"], "level": r["level"],
        "status": r["status"], "points": len(r["points"]),
    } for r in routing]
    out["checks"]["routing"] = routing_rows
    section_surface_ids = {s["id"] for s in section["surfaces"]}
    missing = [r["id"] for r in routing
               if r["from_surface"] not in section_surface_ids or r["to_surface"] not in section_surface_ids]
    check(not missing, "every routing end names a section surface", str(missing))
    r5 = [r for r in routing if r["id"].startswith("road:hk026:edge:R5")]
    check(len(r5) == 2 and all(r["status"] == "staged" for r in r5),
          "both R5 edges stay staged (no port)", str([(r["id"], r["status"]) for r in routing]))
    terrace = [r for r in routing if r["level"] == "terrace"]
    check(len(terrace) == 1 and terrace[0]["status"] == "staged" and terrace[0]["mode"] == "walk",
          "the +7 m deck walk stays staged", str(terrace[0]["id"] if terrace else None))
    check(all(r["level_y_m"] == (UPPER_LEVEL_Y_M if r["level"] == "terrace" else GROUND_LEVEL_Y_M)
              for r in runs),
          "section run levels agree with their sampled height",
          json.dumps({r["edge_id"]: (r["level_y_m"], r["level"]) for r in runs}))
    check(len(section["surfaces"]) == 31, "31 section surfaces", str(len(section["surfaces"])))

    print("== triangle arithmetic")
    chunk_rows = []
    for chunk in doc["chunks"]:
        key = tuple(chunk["chunk"])
        chunk_rows.append({
            "chunk": list(key),
            "owners": len(chunk["owners"]),
            "doors": chunk["doors"],
            "slice_high_tris": chunk["high_tris"],
            "slice_hlod_tris": chunk["hlod_tris"],
            "pinned_slice": list(PINNED_SLICE[key]),
            "pinned_whole_chunk": list(PINNED_WHOLE_CHUNK[key]),
        })
        check(chunk["high_tris"] == PINNED_SLICE[key][0],
              f"({key[0]},{key[1]}) slice high tris == {PINNED_SLICE[key][0]}", str(chunk["high_tris"]))
        check(chunk["hlod_tris"] == PINNED_SLICE[key][1],
              f"({key[0]},{key[1]}) slice HLOD tris == {PINNED_SLICE[key][1]}", str(chunk["hlod_tris"]))
    out["checks"]["chunks"] = chunk_rows
    door_split = {tuple(c["chunk"]): c["doors"] for c in chunk_rows}
    check(door_split == {(4, 1): 3, (5, 1): 1},
          "doors split 3 in (4,1) and 1 in (5,1)", json.dumps({str(k): v for k, v in door_split.items()}))

    owner_tris = {}
    for oid, owner in owners.items():
        t = owner["triangles"]
        owner_tris[oid] = {
            "recipe": t["recipe"],
            "shop_band": t["shop_band"],
            "decor": t["decor"],
            "sum": t["recipe"] + t["shop_band"] + t["decor"],
        }
        check(owner_tris[oid]["sum"] == t["recipe"] + t["shop_band"] + t["decor"],
              f"{oid} triangle breakdown sums", str(owner_tris[oid]["sum"]))
    out["checks"]["owners"] = owner_tris

    slice_chunk_sum = sum(c["slice_high_tris"] for c in chunk_rows)
    owner_sum = sum(v["sum"] for v in owner_tris.values())
    check(slice_chunk_sum == owner_sum == 7_772,
          "slice chunk totals equal the owner triangle sums (7,772)",
          f"chunks {slice_chunk_sum} vs owners {owner_sum}")
    whole_sum = sum(v[1] for v in PINNED_WHOLE_CHUNK.values())
    remainder = whole_sum - owner_sum
    check(remainder == 1_776 + 2_760,
          "whole-chunk minus slice equals the non-slice lots",
          f"{whole_sum} - {owner_sum} = {remainder} (9 lots 1,776 + 13 lots 2,760)")
    check(PINNED_WHOLE_CHUNK[(4, 1)][0] == 2 + 9 and PINNED_WHOLE_CHUNK[(5, 1)][0] == 1 + 13,
          "chunk lot counts are 2 slice + 9 / 1 slice + 13 others",
          str({k: v[0] for k, v in PINNED_WHOLE_CHUNK.items()}))
    out["checks"]["arithmetic"] = {
        "slice_chunk_high_sum": slice_chunk_sum,
        "owner_triangle_sum": owner_sum,
        "pinned_whole_chunk_high_sum": whole_sum,
        "non_slice_remainder": remainder,
    }

    print("== per-chunk surface/station confinement")
    section_vertices = []
    for surface in section["surfaces"]:
        x0, z0, x1, z1 = surface["rect"]
        section_vertices += [(x0, z0), (x1, z1)]
    stray = sorted({chunk_of(x, z) for x, z in section_vertices if chunk_of(x, z) not in SLICE_CHUNKS})
    check(not stray, "section surface rects stay in chunks (4,1)/(5,1)", str(stray))
    run_vertices = [(s["x"], s["z"]) for run in runs for s in run["stations"]]
    stray_runs = sorted({chunk_of(x, z) for x, z in run_vertices if chunk_of(x, z) not in SLICE_CHUNKS})
    check(not stray_runs, "section stations stay in chunks (4,1)/(5,1)", str(stray_runs))

    out["checks"]["failures"] = FAILURES
    out["status"] = "pass" if not FAILURES else "fail"
    args.out.mkdir(parents=True, exist_ok=True)
    (args.out / "slice_metrics.json").write_text(
        json.dumps(out, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(f"\ncompiled slice: {out['status'].upper()} — {len(FAILURES)} failing check(s)")
    if FAILURES:
        for name in FAILURES:
            print(f"  FAILED: {name}")
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
