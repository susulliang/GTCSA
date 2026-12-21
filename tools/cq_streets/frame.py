#!/usr/bin/env python3
"""Projection, area of interest and vertical profile for the v0.2.12 street bake.

One frame only: the shipped ``cq_slice_xz_m`` frame that ``metamap.json``,
``slice.json`` and ``walled_frame.json`` publish and that
``crates/GTCSA/src/city_chunks/cq_street_contract.rs`` freezes.

    x_m = (lon - 106.575) * 96898.57 + 512
    z_m = (29.571 - lat) * 110845.24 - 512

``+x`` is east, ``+z`` is south, ``y`` is metres above sea level (the contract's
``CQ_WORLD_Y_M`` band, river datum 168 m, plaza deck 249 m).  The runtime's
``y`` is this minus 168 m; the contract owns the ASL convention, so this module
never subtracts the datum.

The elevation profile is deliberately the *shipped* algorithm from
``map_sources/chongqing/geo/scripts/normalize_chongqing.py`` (street-level 25th
percentile of a 25 m ring, bridge deck floor, [1,2,1] smoothing) so the street
document and the existing lane graph cannot disagree about the grade by more
than the sampling difference.  It is re-implemented here, in pure Python, rather
than imported, because that script also builds buildings and needs numpy.
"""

from __future__ import annotations

import json
import math
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

SLICE_DOC = ROOT / "assets" / "maps" / "chongqing_cbd" / "slice.json"
WALLED_FRAME_DOC = ROOT / "assets" / "maps" / "chongqing_cbd" / "walled_frame.json"
ELEVATION_DOC = (
    ROOT / "map_sources" / "chongqing" / "geo" / "normalized" / "chongqing_elevation.json"
)

#: Published by ``metamap.json -> projection`` and ``walled_frame.json -> frame``.
M_PER_DEG_LON = 96898.57
M_PER_DEG_LAT = 110845.24
LON0 = 106.575
LAT0 = 29.571
SHIFT_X_M = 512.0
SHIFT_Z_M = -512.0

#: Contract world envelope: mirrors ``CQ_WORLD_X_M`` / ``CQ_WORLD_Z_M`` in
#: ``cq_street_contract.rs``.  A section vertex outside this box is rejected, so
#: the bake clips to the intersection of the AOI and this envelope.
WORLD_X_M = (-896.0, 1536.0)
WORLD_Z_M = (-384.0, 1664.0)
WORLD_Y_M = (100.0, 400.0)

#: Vertical profile constants (mirror ``normalize_chongqing.py``).
RIVER_DATUM_M = 168.0
DSM_BIAS_M = 16.0
DSM_BIAS_FULL_ABOVE_RIVER_M = 60.0
#: Ring radius and percentile for the street-level DEM estimate.
STREET_RING_M = 25.0
STREET_RING_SAMPLES = 6
STREET_RING_PERCENTILE = 0.25
#: Bridge deck floor above the river when the DEM only sees water underneath.
BRIDGE_CLEARANCE_M = 30.0
#: Halo around the union of the shipped slice and the walled frame, metres.
DEFAULT_HALO_M = 50.0


def project(lon: float, lat: float) -> tuple[float, float]:
    """WGS84 lon/lat -> slice-frame metres ``(x east, z south)``."""
    return (
        (lon - LON0) * M_PER_DEG_LON + SHIFT_X_M,
        (LAT0 - lat) * M_PER_DEG_LAT + SHIFT_Z_M,
    )


def unproject(x: float, z: float) -> tuple[float, float]:
    """Slice-frame metres -> WGS84 ``(lon, lat)``; used to bound fetch boxes."""
    return (
        (x - SHIFT_X_M) / M_PER_DEG_LON + LON0,
        LAT0 - (z - SHIFT_Z_M) / M_PER_DEG_LAT,
    )


def bbox_wgs84(polygon_xz: list[tuple[float, float]]) -> dict[str, float]:
    """Bounding ``south/west/north/east`` box of a slice-frame polygon."""
    lons, lats = [], []
    for x, z in polygon_xz:
        lon, lat = unproject(x, z)
        lons.append(lon)
        lats.append(lat)
    return {
        "south": round(min(lats), 7),
        "west": round(min(lons), 7),
        "north": round(max(lats), 7),
        "east": round(max(lons), 7),
    }


def _rect(entry: dict) -> tuple[float, float, float, float]:
    return (entry["x"][0], entry["z"][0], entry["x"][1], entry["z"][1])


def aoi_rects() -> list[dict]:
    """Shipped slice and walled frame extents, read from the shipped documents.

    The two extents are the plan's §3.1 inputs: the playable 768 x 896 m slice
    and the 2 432 x 2 048 m walled-city frame that contains it.
    """
    slice_doc = json.loads(SLICE_DOC.read_text(encoding="utf-8"))
    walled = json.loads(WALLED_FRAME_DOC.read_text(encoding="utf-8"))
    window = slice_doc["window_geo_m"]
    shift = slice_doc["shift_m"]
    slice_x = (window["x0"] + shift["x"], window["x1"] + shift["x"])
    slice_z = (window["z0"] + shift["z"], window["z1"] + shift["z"])
    bounds = walled["frame"]["bounds_m"]
    return [
        {
            "id": "shipped_slice",
            "source": "assets/maps/chongqing_cbd/slice.json",
            "x": [float(slice_x[0]), float(slice_x[1])],
            "z": [float(slice_z[0]), float(slice_z[1])],
        },
        {
            "id": "walled_frame",
            "source": "assets/maps/chongqing_cbd/walled_frame.json",
            "x": [float(bounds["min"][0]), float(bounds["max"][0])],
            "z": [float(bounds["min"][1]), float(bounds["max"][1])],
        },
    ]


def _contains_rect(outer: tuple[float, float, float, float], inner) -> bool:
    return (
        outer[0] <= inner[0]
        and outer[1] <= inner[1]
        and inner[2] <= outer[2]
        and inner[3] <= outer[3]
    )


def aoi_polygon(halo_m: float = DEFAULT_HALO_M) -> dict:
    """The plan's AOI: union of the two extents grown by ``halo_m``.

    The walled frame contains the shipped slice today, so the union is one
    rectangle.  The containment is asserted instead of assumed: if a later
    slice moves outside the walled frame this raises rather than silently
    clipping a new area.
    """
    rects = aoi_rects()
    slice_rect = _rect(rects[0])
    frame_rect = _rect(rects[1])
    if not _contains_rect(frame_rect, slice_rect):
        raise ValueError(
            "the shipped slice is not inside the walled frame; the AOI union is "
            "no longer a rectangle and tools/cq_streets/frame.py:aoi_polygon "
            "needs a real polygon union"
        )
    x0, z0, x1, z1 = frame_rect
    polygon = [
        (x0 - halo_m, z0 - halo_m),
        (x1 + halo_m, z0 - halo_m),
        (x1 + halo_m, z1 + halo_m),
        (x0 - halo_m, z1 + halo_m),
    ]
    return {
        "halo_m": halo_m,
        "rects": rects,
        "polygon_xz": polygon,
    }


def clip_polygon(aoi: dict) -> dict:
    """AOI clipped to the contract's world envelope.

    Contract geometry must sit inside ``CQ_WORLD_X_M``/``CQ_WORLD_Z_M``, so the
    bake polygon is the AOI intersected with that box.  The excluded halo ring is
    reported separately (it is what the halo is for: seeing what lies just
    outside before deciding it is out of scope).
    """
    x0, z0, x1, z1 = aoi["polygon_xz"][0][0], aoi["polygon_xz"][0][1], aoi["polygon_xz"][2][0], aoi["polygon_xz"][2][1]
    cx0 = max(x0, WORLD_X_M[0])
    cz0 = max(z0, WORLD_Z_M[0])
    cx1 = min(x1, WORLD_X_M[1])
    cz1 = min(z1, WORLD_Z_M[1])
    if not (cx0 < cx1 and cz0 < cz1):
        raise ValueError("the AOI does not intersect the contract world envelope")
    return {
        "polygon_xz": [(cx0, cz0), (cx1, cz0), (cx1, cz1), (cx0, cz1)],
        "aoi_polygon_xz": aoi["polygon_xz"],
        "world_x_m": list(WORLD_X_M),
        "world_z_m": list(WORLD_Z_M),
        "excluded_halo_x_m": [x0, cx0, cx1, x1],
        "excluded_halo_z_m": [z0, cz0, cz1, z1],
    }


# ---------------------------------------------------------------------------
# Elevation
# ---------------------------------------------------------------------------


class Elevation:
    """Copernicus GLO-30 sampler on the geo layer's 30 m lattice (ASL metres).

    ``map_sources/chongqing/geo/normalized/chongqing_elevation.json`` stores
    decimetres in a row-major ``rows x cols`` grid whose pixel centres sit on
    the lattice, so a sample is a bilinear read at ``(x - origin) / step - 0.5``
    with nodata returning ``None`` (the caller falls back to the mean).
    """

    def __init__(self, document: dict | None = None) -> None:
        document = document or json.loads(ELEVATION_DOC.read_text(encoding="utf-8"))
        grid = document["elevation"]
        self.origin_x = float(grid["origin_x_m"])
        self.origin_z = float(grid["origin_z_m"])
        self.step = float(grid["step_m"])
        self.cols = int(grid["cols"])
        self.rows = int(grid["rows"])
        self.heights = document["heights_dm"]
        stats = document["statistics"]
        self.mean_m = float(stats["mean_m"])
        self.river_level_m = float(stats["river_level_estimate_m"])
        self.min_m = float(stats["min_m"])
        self.max_m = float(stats["max_m"])
        self.nodata_samples = 0

    def sample(self, x: float, z: float) -> float | None:
        """Bilinear elevation in metres ASL at slice-frame ``(x, z)``."""
        # The DEM lattice lives in the geo layer's unshifted frame.
        gx = x - SHIFT_X_M
        gz = z - SHIFT_Z_M
        col = (gx - self.origin_x) / self.step - 0.5
        row = (gz - self.origin_z) / self.step - 0.5
        if not (0.0 <= row <= self.rows - 1 and 0.0 <= col <= self.cols - 1):
            return None
        r0 = int(math.floor(row))
        c0 = int(math.floor(col))
        r1 = min(r0 + 1, self.rows - 1)
        c1 = min(c0 + 1, self.cols - 1)
        fr = row - r0
        fc = col - c0

        def cell(r: int, c: int) -> float | None:
            value = self.heights[r][c]
            return None if value is None else value / 10.0

        corners = (cell(r0, c0), cell(r0, c1), cell(r1, c0), cell(r1, c1))
        if any(value is None for value in corners):
            return None
        top = corners[0] * (1.0 - fc) + corners[1] * fc
        bottom = corners[2] * (1.0 - fc) + corners[3] * fc
        return top * (1.0 - fr) + bottom * fr

    def _fallback(self, x: float, z: float) -> float:
        value = self.sample(x, z)
        if value is None:
            self.nodata_samples += 1
            return self.mean_m
        return value

    def street_elevation(self, x: float, z: float, bridge: bool) -> float:
        """Street-level elevation: 25th percentile of a 25 m ring under the DSM.

        The DEM is a surface model, so the cell on a street between two towers
        can return a roof; the low percentile of a small ring biases the result
        back to the carriageway.  A bridge keeps a deck floor above the river so
        a span over water does not sink to the waterline.
        """
        samples = [self._fallback(x, z)]
        for index in range(STREET_RING_SAMPLES):
            angle = index * math.pi / 3.0
            samples.append(
                self._fallback(
                    x + STREET_RING_M * math.cos(angle),
                    z + STREET_RING_M * math.sin(angle),
                )
            )
        samples.sort()
        index = max(0, min(len(samples) - 1, int(len(samples) * STREET_RING_PERCENTILE)))
        value = samples[index]
        if bridge:
            value = max(value, self.river_level_m + BRIDGE_CLEARANCE_M)
        return round(value, 2)

    def profile(self, points: list[tuple[float, float]], bridge: bool) -> list[float]:
        """Smoothed ASL profile for one way's polyline, point per point.

        The [1,2,1] pass is the shipped one: it keeps a single roof return from
        putting a kink in a lane, and it is applied before clipping so the two
        halves of a clipped way cannot disagree at the seam.
        """
        elevations = [self.street_elevation(x, z, bridge) for x, z in points]
        if len(elevations) >= 3:
            smoothed = elevations[:]
            for index in range(1, len(elevations) - 1):
                smoothed[index] = round(
                    (elevations[index - 1] + elevations[index] * 2.0 + elevations[index + 1]) / 4.0,
                    2,
                )
            elevations = smoothed
        return elevations


def contract_y(elevation_asl_m: float) -> float:
    """ASL elevation -> the contract's ``y`` (calibrated ASL).

    The shipped slice subtracts a surface-model bias of up to 16 m above 60 m
    over the river so the verified 解放碑 deck lands on 249 m ASL; the contract
    publishes ASL ``y``, so the bias stays and the 168 m datum does not.
    """
    above = max(0.0, elevation_asl_m - RIVER_DATUM_M)
    bias = DSM_BIAS_M * min(1.0, above / DSM_BIAS_FULL_ABOVE_RIVER_M)
    return elevation_asl_m - bias


def runtime_y(contract_y_m: float) -> float:
    """Contract ASL ``y`` -> runtime metres above the 168 m river datum."""
    return contract_y_m - RIVER_DATUM_M
