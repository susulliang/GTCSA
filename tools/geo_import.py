#!/usr/bin/env python3
"""Normalized geo import for the second-city content pipeline.

The HK map was authored from a cached OSM extract through
``tools/fetch_osm_hk.py`` + ``tools/build_hk_metamap.py``.  A second city needs
the same inputs without inheriting HK's stylised projection, so this module
defines one **normalized, projected-at-load** import contract:

``map_sources/<city>/plan/geo/``
    ``index.json``       import manifest: CRS, projection origin, layer list
    ``roads.json``       street centrelines (OSM ``highway`` ways)
    ``footprints.json``  building outlines (OSM ``building`` ways)
    ``heights.json``     per-footprint height evidence (OSM tags / levels / DEM)
    ``land_use.json``    land-use areas (OSM ``landuse`` areas)
    ``water.json``       rivers, harbour, lakes and canals

Every file is ``{doc, layer, schema_version, crs, provenance, features}`` and
every ``provenance`` block carries the licensing fields the repository requires
(source, URL, licence, attribution, redistribution constraint, extraction date,
geographic envelope).  Coordinates stay in WGS84; :meth:`GeoImport.project`
turns them into the game's local metre frame (+x east, +z south) exactly once,
so the loader is the only place that knows the projection.

The validator is deliberately CPU-only and dependency-free, like
``tools/validate_plan_v0217.py``: it recomputes ring closure, envelope and grid
shape instead of trusting the documents.

Usage
-----
    python3 tools/validate_geo_import.py --city chongqing
    python3 tools/validate_geo_import.py --city chongqing --json
"""

from __future__ import annotations

import json
import math
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

GEO_SCHEMA_VERSION = 1
CRS = "EPSG:4326"
LAYERS = ("roads", "footprints", "heights", "land_use", "water", "dem")

#: ``provenance`` keys every layer must publish (licensing discipline).
REQUIRED_PROVENANCE = (
    "source",
    "source_url",
    "license",
    "attribution",
    "redistribution",
    "extracted_utc",
    "envelope",
)

#: Highway vocabulary the import normalizes OSM ``highway=*`` into.
ROAD_CLASSES = (
    "motorway",
    "trunk",
    "primary",
    "secondary",
    "tertiary",
    "residential",
    "service",
    "pedestrian",
    "footway",
    "steps",
)

LAND_USE_CLASSES = (
    "commercial",
    "residential",
    "mixed_use",
    "industrial",
    "institutional",
    "green",
    "open_space",
)

WATER_KINDS = ("river", "harbour", "lake", "canal")

BUILDING_KINDS = (
    "yes",
    "commercial",
    "residential",
    "residential_commercial",
    "office",
    "retail",
    "hotel",
    "civic",
    "industrial",
    "warehouse",
)

#: Sources that are generated instead of imported.  They may leave
#: ``source_url`` empty, but only when they are declared internal-only.
SYNTHETIC_SOURCES = ("synthetic_sample", "synthetic_internal")

#: Mean metres per degree of latitude / longitude at the reference parallel.
M_PER_DEG_LAT = 110_540.0
M_PER_DEG_LON_EQUATOR = 111_320.0

#: Plausible building height envelope for the validator (metres).
MAX_HEIGHT_M = 900.0
MIN_HEIGHT_M = 2.0


class GeoImportError(SystemExit):
    """Raised when an import document is missing or structurally unreadable."""


@dataclass(frozen=True)
class GeoImport:
    """One loaded import: manifest, raw layers and the local projection."""

    plan_dir: Path
    index: dict
    layers: dict[str, dict]

    @property
    def origin(self) -> tuple[float, float]:
        lon, lat = self.index["projection"]["origin"]
        return float(lon), float(lat)

    @property
    def metres_per_degree_lon(self) -> float:
        """Declared scale if the manifest carries one, else the equirectangular one.

        A city whose frame is a shared runtime frame (Chongqing's slice frame is)
        must declare its exact constants; the default keeps older imports that
        only named an origin working.
        """
        declared = self.index["projection"].get("metres_per_degree_lon")
        if declared is not None:
            return float(declared)
        _, lat = self.origin
        return M_PER_DEG_LON_EQUATOR * math.cos(math.radians(lat))

    @property
    def metres_per_degree_lat(self) -> float:
        declared = self.index["projection"].get("metres_per_degree_lat")
        return float(declared) if declared is not None else M_PER_DEG_LAT

    @property
    def offset(self) -> tuple[float, float]:
        """Constant shift added after projection (the slice frame's +512 / -512)."""
        offset = self.index["projection"].get("offset_m") or (0.0, 0.0)
        return float(offset[0]), float(offset[1])

    def project(self, lon: float, lat: float) -> tuple[float, float]:
        """WGS84 degrees -> local metres (+x east, +z south of the origin)."""
        lon0, lat0 = self.origin
        dx, dz = self.offset
        return (
            (float(lon) - lon0) * self.metres_per_degree_lon + dx,
            (lat0 - float(lat)) * self.metres_per_degree_lat + dz,
        )

    def features(self, layer: str) -> list[dict]:
        return self.layers[layer].get("features", [])

    def project_points(self, points: list[list[float]]) -> list[tuple[float, float]]:
        return [self.project(point[0], point[1]) for point in points]

    def provenance(self, layer: str) -> dict:
        return self.layers[layer]["provenance"]


def layer_path(plan_dir: Path, layer: str) -> Path:
    return plan_dir / "geo" / f"{layer}.json"


def load_import(plan_dir: Path) -> GeoImport:
    """Reads ``geo/index.json`` plus every declared layer."""
    index_path = plan_dir / "geo" / "index.json"
    if not index_path.exists():
        raise GeoImportError(f"missing geo import manifest {index_path}")
    index = _read_json(index_path)
    declared = index.get("layers", {})
    missing = [layer for layer in LAYERS if layer not in declared]
    if missing:
        raise GeoImportError(f"{index_path} does not declare layer(s) {missing}")
    layers = {}
    for layer in LAYERS:
        path = layer_path(plan_dir, layer)
        if not path.exists():
            raise GeoImportError(f"missing geo import layer {path}")
        layers[layer] = _read_json(path)
    return GeoImport(plan_dir=plan_dir, index=index, layers=layers)


def _read_json(path: Path):
    with open(path, "r", encoding="utf-8") as handle:
        return json.load(handle)


# ---------------------------------------------------------------------------
# Validation
# ---------------------------------------------------------------------------


def validate_import(plan_dir: Path) -> list[dict]:
    """Validates one import directory; returns ``{layer, code, ok, detail}`` rows."""
    rows: list[dict] = []
    index_path = plan_dir / "geo" / "index.json"
    if not index_path.exists():
        return [_row("index", "geo.file_missing", False, f"{index_path} is missing")]
    try:
        index = _read_json(index_path)
    except (OSError, json.JSONDecodeError) as exc:
        return [_row("index", "geo.unreadable", False, f"{index_path}: {exc}")]

    _check_manifest(index, rows)
    declared = index.get("layers", {}) if isinstance(index, dict) else {}
    for layer in LAYERS:
        if layer not in declared:
            rows.append(_row(layer, "geo.layer_declared", False, "layer is not declared in index.json"))
            continue
        path = layer_path(plan_dir, layer)
        if not path.exists():
            rows.append(_row(layer, "geo.file_missing", False, f"{path} is missing"))
            continue
        try:
            document = _read_json(path)
        except (OSError, json.JSONDecodeError) as exc:
            rows.append(_row(layer, "geo.unreadable", False, f"{path}: {exc}"))
            continue
        _check_layer_document(document, layer, index, rows)
        features = document.get("features", []) if isinstance(document, dict) else []
        declared_count = declared.get(layer, {}).get("count")
        if declared_count is not None:
            rows.append(
                _row(
                    layer,
                    "geo.count",
                    declared_count == len(features),
                    f"declared {declared_count}, found {len(features)}",
                )
            )
        handler = _HANDLERS[layer]
        handler(features, document.get("provenance", {}), rows)
    return rows


def failures(rows: list[dict]) -> list[dict]:
    return [row for row in rows if not row["ok"]]


def _row(layer: str, code: str, ok: bool, detail: str) -> dict:
    return {"layer": layer, "code": code, "ok": bool(ok), "detail": detail}


def _check_manifest(index, rows: list[dict]) -> None:
    if not isinstance(index, dict):
        rows.append(_row("index", "geo.manifest", False, "index.json must be an object"))
        return
    rows.append(_row("index", "geo.doc", index.get("doc") == "geo_import_index",
                     f"doc={index.get('doc')!r}"))
    rows.append(_row("index", "geo.schema_version", index.get("schema_version") == GEO_SCHEMA_VERSION,
                     f"schema_version={index.get('schema_version')!r}"))
    rows.append(_row("index", "geo.crs", index.get("crs") == CRS, f"crs={index.get('crs')!r}"))
    projection = index.get("projection") or {}
    origin = projection.get("origin") or []
    in_range = (
        len(origin) == 2
        and -180.0 <= float(origin[0]) <= 180.0
        and -90.0 <= float(origin[1]) <= 90.0
    )
    rows.append(_row("index", "geo.projection", in_range, f"origin={origin!r}"))
    rows.append(_row("index", "geo.projection_units", projection.get("units") == "metres",
                     f"units={projection.get('units')!r}"))
    _check_provenance("index", index.get("provenance"), rows)


def _check_provenance(scope: str, provenance, rows: list[dict]) -> None:
    """Licensing fields every layer (and the manifest) must publish."""
    if not isinstance(provenance, dict):
        rows.append(_row(scope, "geo.provenance", False, "provenance must be an object"))
        return
    synthetic = provenance.get("source") in SYNTHETIC_SOURCES
    for key in REQUIRED_PROVENANCE:
        value = provenance.get(key)
        present = value not in (None, [], {})
        if key == "source_url" and synthetic:
            present = not value and provenance.get("redistribution") == "internal_only"
        rows.append(_row(scope, f"geo.provenance.{key}", present, f"{key}={value!r}"))
    envelope = provenance.get("envelope") or {}
    ok = (
        isinstance(envelope, dict)
        and all(key in envelope for key in ("south", "west", "north", "east"))
        and envelope["south"] < envelope["north"]
        and envelope["west"] < envelope["east"]
    )
    rows.append(_row(scope, "geo.provenance.envelope_shape", ok, f"envelope={envelope!r}"))


def _check_layer_document(document, layer: str, index: dict, rows: list[dict]) -> None:
    if not isinstance(document, dict):
        rows.append(_row(layer, "geo.document", False, "layer document must be an object"))
        return
    rows.append(_row(layer, "geo.doc", document.get("doc") == "geo_import",
                     f"doc={document.get('doc')!r}"))
    rows.append(_row(layer, "geo.layer", document.get("layer") == layer,
                     f"layer={document.get('layer')!r}"))
    rows.append(_row(layer, "geo.schema_version",
                     document.get("schema_version") == GEO_SCHEMA_VERSION,
                     f"schema_version={document.get('schema_version')!r}"))
    rows.append(_row(layer, "geo.crs", document.get("crs") == index.get("crs"),
                     f"crs={document.get('crs')!r}"))
    _check_provenance(layer, document.get("provenance"), rows)


def _envelope_contains(envelope: dict, lon: float, lat: float) -> bool:
    return (
        envelope["west"] - 1e-6 <= lon <= envelope["east"] + 1e-6
        and envelope["south"] - 1e-6 <= lat <= envelope["north"] + 1e-6
    )


def _check_coords(feature_id: str, points, envelope: dict, layer: str, rows: list[dict]) -> None:
    for point in points:
        if (
            not isinstance(point, (list, tuple))
            or len(point) != 2
            or not all(isinstance(value, (int, float)) for value in point)
        ):
            rows.append(_row(layer, "geo.coord_shape", False, f"{feature_id} has a malformed point"))
            return
        lon, lat = float(point[0]), float(point[1])
        if not (-180.0 <= lon <= 180.0 and -90.0 <= lat <= 90.0):
            rows.append(_row(layer, "geo.coord_range", False, f"{feature_id} point out of range"))
            return
        if envelope and not _envelope_contains(envelope, lon, lat):
            rows.append(
                _row(layer, "geo.coord_envelope", False,
                     f"{feature_id} point {point} escapes the provenance envelope")
            )
            return
    rows.append(_row(layer, "geo.coord", True, f"{feature_id} coordinates are in range"))


def _check_ring(feature_id: str, ring, layer: str, rows: list[dict]) -> None:
    if not isinstance(ring, list) or len(ring) < 4:
        rows.append(_row(layer, "geo.ring", False, f"{feature_id} ring needs >= 4 points"))
        return
    if list(ring[0]) != list(ring[-1]):
        rows.append(_row(layer, "geo.ring_closed", False, f"{feature_id} ring is not closed"))
        return
    area = 0.0
    for a, b in zip(ring, ring[1:]):
        area += float(a[0]) * float(b[1]) - float(b[0]) * float(a[1])
    if abs(area) < 1e-14:
        rows.append(_row(layer, "geo.ring_area", False, f"{feature_id} ring has zero area"))
        return
    rows.append(_row(layer, "geo.ring", True, f"{feature_id} ring is valid"))


def _check_features(features, provenance: dict, layer: str, rows: list[dict]):
    ids: set[str] = set()
    for feature in features:
        feature_id = str(feature.get("id", ""))
        if not feature_id:
            rows.append(_row(layer, "geo.feature_id", False, "feature without an id"))
            continue
        if feature_id in ids:
            rows.append(_row(layer, "geo.feature_id", False, f"duplicate id {feature_id}"))
        ids.add(feature_id)
        yield feature
    envelope = provenance.get("envelope") or {}


def _validate_roads(features, provenance, rows):
    for feature in _check_features(features, provenance, "roads", rows):
        feature_id = feature["id"]
        rows.append(_row("roads", "geo.road_class", feature.get("class") in ROAD_CLASSES,
                         f"{feature_id} class={feature.get('class')!r}"))
        points = feature.get("points") or []
        rows.append(_row("roads", "geo.road_points", len(points) >= 2,
                         f"{feature_id} has {len(points)} point(s)"))
        _check_coords(feature_id, points, provenance.get("envelope") or {}, "roads", rows)
        for key in ("width_m", "lanes"):
            value = feature.get(key)
            rows.append(_row("roads", f"geo.road_{key}",
                             isinstance(value, (int, float)) and value > 0,
                             f"{feature_id} {key}={value!r}"))


def _validate_footprints(features, provenance, rows):
    for feature in _check_features(features, provenance, "footprints", rows):
        feature_id = feature["id"]
        rows.append(_row("footprints", "geo.building_kind",
                         feature.get("building") in BUILDING_KINDS,
                         f"{feature_id} building={feature.get('building')!r}"))
        ring = feature.get("ring") or []
        _check_ring(feature_id, ring, "footprints", rows)
        _check_coords(feature_id, ring, provenance.get("envelope") or {}, "footprints", rows)


def _validate_heights(features, provenance, rows):
    for feature in _check_features(features, provenance, "heights", rows):
        feature_id = feature["id"]
        height = feature.get("height_m")
        rows.append(_row("heights", "geo.height_range",
                         isinstance(height, (int, float)) and MIN_HEIGHT_M <= height <= MAX_HEIGHT_M,
                         f"{feature_id} height_m={height!r}"))
        levels = feature.get("levels")
        rows.append(_row("heights", "geo.levels",
                         levels is None or (isinstance(levels, int) and levels >= 1),
                         f"{feature_id} levels={levels!r}"))
        rows.append(_row("heights", "geo.height_source",
                         feature.get("source") in ("osm_tag", "levels_estimate", "dem_estimate"),
                         f"{feature_id} source={feature.get('source')!r}"))
        reference = feature.get("footprint_id")
        rows.append(_row("heights", "geo.height_ref", bool(reference),
                         f"{feature_id} footprint_id={reference!r}"))


def _validate_land_use(features, provenance, rows):
    for feature in _check_features(features, provenance, "land_use", rows):
        feature_id = feature["id"]
        rows.append(_row("land_use", "geo.land_use_class",
                         feature.get("class") in LAND_USE_CLASSES,
                         f"{feature_id} class={feature.get('class')!r}"))
        ring = feature.get("ring") or []
        _check_ring(feature_id, ring, "land_use", rows)
        _check_coords(feature_id, ring, provenance.get("envelope") or {}, "land_use", rows)


def _validate_water(features, provenance, rows):
    for feature in _check_features(features, provenance, "water", rows):
        feature_id = feature["id"]
        kind = feature.get("kind")
        rows.append(_row("water", "geo.water_kind", kind in WATER_KINDS,
                         f"{feature_id} kind={kind!r}"))
        geometry = feature.get("ring") or feature.get("points") or []
        if kind in ("river", "canal") and feature.get("points"):
            rows.append(_row("water", "geo.water_points", len(geometry) >= 2,
                             f"{feature_id} has {len(geometry)} point(s)"))
            _check_coords(feature_id, geometry, provenance.get("envelope") or {}, "water", rows)
        else:
            _check_ring(feature_id, geometry, "water", rows)
            _check_coords(feature_id, geometry, provenance.get("envelope") or {}, "water", rows)
        level = feature.get("level_m")
        rows.append(_row("water", "geo.water_level", isinstance(level, (int, float)),
                         f"{feature_id} level_m={level!r}"))


def _validate_dem(features, provenance, rows):
    if not isinstance(features, list) or len(features) != 1:
        rows.append(_row("dem", "geo.dem_features", False, "dem.json must hold exactly one grid"))
        return
    grid = features[0]
    cols, row_count = grid.get("cols"), grid.get("rows")
    heights = grid.get("heights_m")
    shape_ok = (
        isinstance(cols, int)
        and isinstance(row_count, int)
        and isinstance(heights, list)
        and cols > 0
        and row_count > 0
        and len(heights) == cols * row_count
    )
    rows.append(_row("dem", "geo.dem_shape", shape_ok,
                     f"{cols}x{row_count} vs {len(heights) if isinstance(heights, list) else 'n/a'} samples"))
    if not shape_ok:
        return
    nodata = grid.get("nodata")
    cells = [value for value in heights if value != nodata]
    rows.append(_row("dem", "geo.dem_coverage", len(cells) > 0.5 * len(heights),
                     f"{len(cells)}/{len(heights)} cells carry a height"))
    rows.append(_row("dem", "geo.dem_range",
                     all(isinstance(value, (int, float)) and -50.0 <= value <= 2000.0 for value in cells),
                     f"min={min(cells):.1f} max={max(cells):.1f}"))
    rows.append(_row("dem", "geo.dem_cell",
                     isinstance(grid.get("cell_size_m"), (int, float)) and grid["cell_size_m"] > 0,
                     f"cell_size_m={grid.get('cell_size_m')!r}"))
    origin = grid.get("origin") or []
    rows.append(_row("dem", "geo.dem_origin", len(origin) == 2,
                     f"origin={origin!r}"))
    _check_coords("dem", [origin], provenance.get("envelope") or {}, "dem", rows)


_HANDLERS = {
    "roads": _validate_roads,
    "footprints": _validate_footprints,
    "heights": _validate_heights,
    "land_use": _validate_land_use,
    "water": _validate_water,
    "dem": _validate_dem,
}


# ---------------------------------------------------------------------------
# Geometry helpers the builder and the validator share
# ---------------------------------------------------------------------------


def point_in_ring(point, ring) -> bool:
    """Even-odd point-in-polygon test for a closed ring of ``[lon, lat]``."""
    x, y = float(point[0]), float(point[1])
    inside = False
    for a, b in zip(ring, ring[1:]):
        ax, ay = float(a[0]), float(a[1])
        bx, by = float(b[0]), float(b[1])
        if (ay > y) != (by > y):
            crossing = ax + (y - ay) * (bx - ax) / (by - ay)
            if x < crossing:
                inside = not inside
    return inside
