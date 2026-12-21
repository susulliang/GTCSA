#!/usr/bin/env python3
"""Orchestration for the v0.2.12 street bake: inputs, controls, outputs, --check.

``bake`` never touches the network.  It reads the committed snapshot, the
reviewed overrides and the shipped frame documents, rebuilds every output byte
for byte, and either writes them or (``--check``) compares them with what is
committed.
"""

from __future__ import annotations

import json
import tempfile
from pathlib import Path

from . import build, clip, contract, frame, manifest, osm, report, route, tags

ROOT = Path(__file__).resolve().parents[2]
CONTROL_NODES = (6294449391, 733201309, 13451904316)


class CheckFailure(RuntimeError):
    """A generated output differs from (or is missing next to) the committed one."""


def load_override_bundle(directory: Path = manifest.OVERRIDE_DIR) -> dict:
    """Read every override file into ``{"names", "ways", "matches"}``.

    ``names`` is keyed by local spelling, ``ways`` by OSM way id, and ``matches``
    holds reviewed name-to-values entries that are expanded against the snapshot
    (a width override applies to every way carrying that street name).
    """
    bundle: dict = {"names": {}, "ways": {}, "matches": []}
    for path in sorted(Path(directory).glob("*.json")):
        document = json.loads(path.read_text(encoding="utf-8"))
        for entry in document.get("entries") or []:
            way_id = entry.get("way_id")
            if "zh" in entry and way_id is None:
                bundle["names"][entry["zh"]] = entry
            if way_id is not None:
                values = bundle["ways"].setdefault(int(way_id), {})
                for key in ("name_zh", "name_en", "width_m", "material"):
                    if key in entry:
                        values[key] = entry[key]
                    elif key in (entry.get("set") or {}):
                        values[key] = entry["set"][key]
                # A way-level name entry may spell the pair the way a name entry does.
                if "zh" in entry:
                    values.setdefault("name_zh", entry["zh"])
                if "en" in entry:
                    values.setdefault("name_en", entry["en"])
        for entry in document.get("matches") or []:
            bundle["matches"].append(entry)
    return bundle


def _apply_matches(bundle: dict, snapshot) -> None:
    """Expand reviewed name matches onto the ways that carry that name."""
    for entry in bundle["matches"]:
        match = entry.get("match") or {
            key: entry[key] for key in ("name_zh", "way_id") if key in entry
        }
        name = match.get("name_zh")
        if not name:
            continue
        for way in snapshot.elements:
            if way.name_zh == name:
                bundle["ways"].setdefault(way.id, {}).update(entry.get("set") or {})


def control_points(snapshot) -> list[dict]:
    """Verify the projection against the shipped compiler on three nodes.

    Each control is an OSM node the shipped pipeline also compiled into
    ``assets/maps/chongqing_cbd/metamap.json``; the residual is the distance
    between this bake's projection and that published position.  Three
    non-collinear nodes make a swapped lat/lon or a wrong scale visible, which a
    single landmark cannot.
    """
    metamap = json.loads((ROOT / "assets/maps/chongqing_cbd/metamap.json").read_text(encoding="utf-8"))
    positions = {
        node["osm_node_id"]: (node["pos"][0], node["pos"][2])
        for node in metamap["nodes"]
        if node.get("osm_node_id")
    }
    raw: dict[int, tuple[float, float]] = {}
    for way in snapshot.elements:
        for node, point in zip(way.nodes, way.points):
            raw.setdefault(node, point)
    controls = []
    for node in CONTROL_NODES:
        if node not in positions or node not in raw:
            raise CheckFailure(f"control node {node} is missing from the snapshot or the shipped metamap")
        projected = raw[node]
        residual = (
            (projected[0] - positions[node][0]) ** 2 + (projected[1] - positions[node][1]) ** 2
        ) ** 0.5
        controls.append(
            {
                "id": f"osm_node:{node}",
                "method": "project the raw node, compare with the position the shipped compiler published",
                "expected_xz": [round(positions[node][0], 3), round(positions[node][1], 3)],
                "actual_xz": [round(projected[0], 3), round(projected[1], 3)],
                "residual_m": round(residual, 4),
            }
        )
    # Fourth, independent control: the curated monument position against the
    # engine's verified plaza constant.
    landmarks = json.loads(
        (ROOT / "map_sources/chongqing/geo/normalized/chongqing_landmarks.json").read_text(encoding="utf-8")
    )
    monument = next((item for item in landmarks["landmarks"] if item.get("osm_id") == 589752618), None)
    if monument is not None:
        # landmarks.json is in the geo layer's unshifted frame.
        actual = (monument["x"] + frame.SHIFT_X_M, monument["z"] + frame.SHIFT_Z_M)
        residual = (
            (actual[0] - route.MONUMENT_XZ[0]) ** 2 + (actual[1] - route.MONUMENT_XZ[1]) ** 2
        ) ** 0.5
        controls.append(
            {
                "id": "landmark:jiefangbei",
                "method": "curated landmark bounds centre against the engine's verified MONUMENT_X/Z",
                "expected_xz": [route.MONUMENT_XZ[0], route.MONUMENT_XZ[1]],
                "actual_xz": [round(actual[0], 3), round(actual[1], 3)],
                "residual_m": round(residual, 4),
            }
        )
    return controls


def _non_collinear(controls: list[dict]) -> bool:
    points = [control["expected_xz"] for control in controls[:3]]
    if len(points) < 3:
        return False
    (x0, z0), (x1, z1), (x2, z2) = points
    return abs((x1 - x0) * (z2 - z0) - (x2 - x0) * (z1 - z0)) * 0.5 > 1000.0


def _halo_only_ways(snapshot, aoi_polygon, baked_polygon) -> set[int]:
    """Ways inside the 50 m halo polygon but outside the baked coverage polygon."""
    baked = tuple(baked_polygon["polygon_xz"][0] + baked_polygon["polygon_xz"][2])
    halo = (
        aoi_polygon["polygon_xz"][0][0],
        aoi_polygon["polygon_xz"][0][1],
        aoi_polygon["polygon_xz"][2][0],
        aoi_polygon["polygon_xz"][2][1],
    )
    zeros = None
    found: set[int] = set()
    for way in snapshot.elements:
        zeros = [0.0] * len(way.points)
        if clip.clip_polyline(way.points, way.nodes, zeros, zeros, baked):
            continue
        if clip.clip_polyline(way.points, way.nodes, zeros, zeros, halo):
            found.add(way.id)
    return found


def _outputs() -> tuple[dict[Path, bytes], dict]:
    """Rebuild every committed output in memory."""
    snapshot = osm.load_snapshot()
    elevation = frame.Elevation()
    aoi = frame.aoi_polygon()
    baked = frame.clip_polygon(aoi)
    overrides = load_override_bundle()
    _apply_matches(overrides, snapshot)
    halo_ways = _halo_only_ways(snapshot, aoi, baked)

    result = build.build(snapshot, elevation, overrides, aoi, baked, halo_ways)
    document = result["document"]

    rows = manifest.source_rows()
    digest = manifest.bundle_digest(rows)
    document["source_manifest"] = f"streets_v012/manifest:{digest}"

    errors = contract.validate(document)
    if errors:
        raise CheckFailure(
            "bake produced an invalid document:\n  "
            + "\n  ".join(str(error) for error in errors[:20])
        )
    artifact = contract.bake(document).encode("utf-8")
    canonical = contract.document_from_text(artifact.decode("utf-8"))

    controls = control_points(snapshot)
    if not _non_collinear(controls):
        raise CheckFailure("the three control points are collinear; the projection is not proven")
    worst = max(control["residual_m"] for control in controls[:3])
    if worst > 0.05:
        raise CheckFailure(f"projection residual {worst} m exceeds the 5 cm control tolerance")

    coverage = dict(result["coverage"])
    coverage["aoi"] = {
        "halo_m": aoi["halo_m"],
        "rects": aoi["rects"],
        "polygon_xz": [list(point) for point in aoi["polygon_xz"]],
        "baked_polygon_xz": [list(point) for point in baked["polygon_xz"]],
        "excluded_halo_ways": sorted(halo_ways),
    }
    coverage["counts"] = result["counts"]
    coverage["width_basis"] = result["width_basis"]
    coverage["names_by_source"] = _counts_by(
        [entry["source"] for entry in canonical["names"]]
    )
    coverage["overrides_applied"] = _overrides_applied(overrides, canonical, snapshot)
    coverage["exceptions"] = report.exception_summary(result["diagnostics"])
    coverage["named_length_by_name_m"] = report.length_by_name(canonical)
    coverage["gold_route"] = route.gold_route_report(canonical)
    coverage["controls"] = controls

    extra = {
        "frame": {
            "crs": "EPSG:4326",
            "units": "metres, y = metres above sea level (runtime subtracts 168 m)",
            "x_formula": "x_m = (lon - 106.575) * 96898.57 + 512",
            "z_formula": "z_m = (29.571 - lat) * 110845.24 - 512",
            "origin": [frame.LON0, frame.LAT0],
            "metres_per_degree": [frame.M_PER_DEG_LON, frame.M_PER_DEG_LAT],
            "shift_m": [frame.SHIFT_X_M, frame.SHIFT_Z_M],
            "world_x_m": list(frame.WORLD_X_M),
            "world_z_m": list(frame.WORLD_Z_M),
            "world_y_m": list(frame.WORLD_Y_M),
        },
        "aoi": coverage["aoi"],
        "coverage": {
            "length_m_frame": coverage["length_m_frame"],
            "length_m_shipped_slice": coverage["length_m_shipped_slice"],
            "named_length_m_frame": coverage["named_length_m_frame"],
            "named_length_m_shipped_slice": coverage["named_length_m_shipped_slice"],
            "share_of_frame_in_shipped_slice": coverage["share_of_frame_in_shipped_slice"],
        },
        "classes": {
            "table": tags.CLASS_TABLE,
            "surface_to_material": tags.SURFACE_TO_MATERIAL,
            "walk_only_highways": sorted(tags.WALK_ONLY_HIGHWAYS),
            "notes": "Drive widths and lane counts follow the shipped geo-layer table; "
            "walkway widths are this release's authored design values.",
        },
        "elevation_profile": {
            "source": "map_sources/chongqing/geo/normalized/chongqing_elevation.json",
            "method": "25th percentile of a 25 m ring, then [1,2,1] smoothing along the way",
            "ring_m": frame.STREET_RING_M,
            "percentile": frame.STREET_RING_PERCENTILE,
            "bridge_clearance_m": frame.BRIDGE_CLEARANCE_M,
            "river_datum_m": frame.RIVER_DATUM_M,
            "dsm_bias_m": frame.DSM_BIAS_M,
            "nodata_samples": elevation.nodata_samples,
            "note": "Bridges keep a deck floor above the river; tunnels stay on the DEM grade "
            "because the snapshot carries no bore profile (reported, not invented).",
        },
        "controls": controls,
        "overrides": {
            "directory": manifest.OVERRIDE_DIR.relative_to(ROOT).as_posix(),
            "names": len(overrides["names"]),
            "ways": len(overrides["ways"]),
        },
        "queries": sorted(
            path.relative_to(ROOT).as_posix() for path in manifest.QUERY_DIR.glob("*.overpassql")
        ),
        "counts": result["counts"],
        "width_basis": result["width_basis"],
    }

    outputs: dict[Path, bytes] = {}
    outputs[manifest.ARTIFACT_PATH] = artifact
    outputs[manifest.COVERAGE_PATH] = manifest.dump_json(coverage).encode("utf-8")
    outputs[manifest.MANIFEST_PATH] = manifest.dump_json(
        manifest.manifest_document(rows, digest, canonical, artifact, extra)
    ).encode("utf-8")
    outputs[manifest.DEBUG_DIR / "unresolved_features.csv"] = report.csv_bytes(result["diagnostics"])
    outputs[manifest.DEBUG_DIR / "streets_v012.svg"] = _svg_bytes(canonical, snapshot, baked, aoi)
    info = {
        "artifact": str(manifest.ARTIFACT_PATH.relative_to(ROOT)),
        "sha256": manifest.sha256_bytes(artifact),
        "bytes": len(artifact),
        "sections": len(canonical["sections"]),
        "junctions": len(canonical["junctions"]),
        "names": len(canonical["names"]),
        "name_runs": len(canonical["name_runs"]),
        "envelopes": len(canonical["envelopes"]),
        "counts": result["counts"],
        "coverage": coverage,
        "controls": controls,
    }
    return outputs, info


def run(check: bool = False) -> dict:
    """Bake and either write the outputs or verify the committed ones."""
    outputs, info = _outputs()
    if not check:
        for path, data in outputs.items():
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        return info
    differences = []
    for path, data in outputs.items():
        if not path.exists():
            differences.append(f"missing: {path.relative_to(ROOT)}")
        elif path.read_bytes() != data:
            differences.append(f"differs: {path.relative_to(ROOT)}")
    if differences:
        raise CheckFailure("bake --check failed:\n  " + "\n  ".join(sorted(differences)))
    info["checked"] = len(outputs)
    return info


def _counts_by(values) -> dict:
    counts: dict[str, int] = {}
    for value in values:
        counts[str(value)] = counts.get(str(value), 0) + 1
    return dict(sorted(counts.items()))


def _overrides_applied(bundle: dict, document: dict, snapshot) -> list[dict]:
    """Which reviewed override touched which way, so a reviewer can audit one by one."""
    applied = []
    for entry in bundle["matches"]:
        name = entry.get("name_zh") or (entry.get("match") or {}).get("name_zh")
        ways = sorted(way.id for way in snapshot.elements if way.name_zh == name)
        applied.append(
            {
                "kind": "width",
                "street": name,
                "value": entry.get("set", {}).get("width_m"),
                "owner": entry.get("owner"),
                "date": entry.get("date"),
                "ways": ways,
            }
        )
    for way_id, values in sorted(bundle["ways"].items()):
        if "name_zh" not in values:
            continue
        applied.append(
            {
                "kind": "name",
                "way_id": way_id,
                "zh": values.get("name_zh"),
                "en": values.get("name_en"),
                "owner": "V",
                "date": "2026-12-21",
            }
        )
    for entry in applied:
        if entry["kind"] == "width" and not entry["ways"]:
            entry["ways"] = []
    return applied


def _svg_bytes(document, snapshot, baked, aoi) -> bytes:
    with tempfile.TemporaryDirectory() as directory:
        path = Path(directory) / "debug.svg"
        report.debug_svg(
            document,
            snapshot,
            [tuple(point) for point in baked["polygon_xz"]],
            [tuple(point) for point in aoi["polygon_xz"]],
            {"way_ids": route.GOLD_ROUTE["way_ids"], "anchors": route.GOLD_ROUTE["anchors"]},
            path,
        )
        return path.read_bytes()
