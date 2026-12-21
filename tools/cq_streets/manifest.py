#!/usr/bin/env python3
"""Provenance for the street bake: hashes, the source bundle digest and the manifest.

The artifact carries one string, ``source_manifest``, that a consumer can trust:
it is the SHA-256 of this bundle, and the bundle covers every byte the bake read
plus the transform and compiler identifiers.  Changing a source, an override or
a query changes the digest; changing nothing keeps it.  The artifact's own hash
is stored in the manifest, never inside the bundle (that would be circular).
"""

from __future__ import annotations

import hashlib
import json
from pathlib import Path

COMPILER_NAME = "tools/cq_streets"
COMPILER_VERSION = "0.2.12.1"
TRANSFORM_VERSION = "cq_slice_xz_m/v1"

ROOT = Path(__file__).resolve().parents[2]
SOURCE_DIR = ROOT / "map_sources" / "chongqing" / "streets_v012"
MANIFEST_PATH = SOURCE_DIR / "manifest.json"
COVERAGE_PATH = SOURCE_DIR / "coverage.json"
QUERY_DIR = SOURCE_DIR / "queries"
OVERRIDE_DIR = SOURCE_DIR / "overrides"
DEBUG_DIR = SOURCE_DIR / "debug"
ARTIFACT_PATH = ROOT / "assets" / "maps" / "chongqing_cbd" / "streets_v012.json"

#: Every input the bake reads, with the role it plays.
INPUT_ROLES = (
    ("street_snapshot", "map_sources/chongqing/old_city/raw/osm_street_network.json"),
    ("elevation", "map_sources/chongqing/geo/normalized/chongqing_elevation.json"),
    ("shipped_slice", "assets/maps/chongqing_cbd/slice.json"),
    ("walled_frame", "assets/maps/chongqing_cbd/walled_frame.json"),
    ("curated_street_index", "map_sources/chongqing/old_city/streets.geojson"),
)


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: Path) -> str:
    return sha256_bytes(Path(path).read_bytes())


def source_rows() -> list[dict]:
    """``role/path/sha256/bytes`` for every committed input, queries and overrides."""
    rows: list[dict] = []
    for role, relative in INPUT_ROLES:
        path = ROOT / relative
        data = path.read_bytes()
        rows.append(
            {
                "role": role,
                "path": relative,
                "sha256": sha256_bytes(data),
                "bytes": len(data),
            }
        )
    for directory, role in ((QUERY_DIR, "query"), (OVERRIDE_DIR, "override")):
        for path in sorted(directory.glob("*")):
            if not path.is_file():
                continue
            data = path.read_bytes()
            rows.append(
                {
                    "role": role,
                    "path": path.relative_to(ROOT).as_posix(),
                    "sha256": sha256_bytes(data),
                    "bytes": len(data),
                }
            )
    return sorted(rows, key=lambda row: row["path"])


def bundle_digest(rows: list[dict]) -> str:
    """Digest of the input set, the transform and the compiler version."""
    lines = [f"transform\t{TRANSFORM_VERSION}", f"compiler\t{COMPILER_NAME}@{COMPILER_VERSION}"]
    lines += [f"{row['role']}\t{row['path']}\t{row['sha256']}" for row in rows]
    return sha256_bytes("\n".join(lines).encode("utf-8"))


def manifest_document(
    rows: list[dict],
    digest: str,
    document: dict,
    artifact_bytes: bytes,
    extra: dict,
) -> dict:
    """The committed manifest: how to rebuild, from what, and with what result."""
    return {
        "doc": "cq_streets_manifest",
        "schema": 1,
        "compiler": {
            "name": COMPILER_NAME,
            "version": COMPILER_VERSION,
            "transform_version": TRANSFORM_VERSION,
            "writer": "serde_json::to_string_pretty equivalent (2-space indent, shortest f32)",
        },
        "bundle_sha256": digest,
        "source_manifest": f"streets_v012/manifest:{digest}",
        "sources": rows,
        "licences": {
            "street_data": {
                "name": "OpenStreetMap",
                "licence": "ODbL-1.0",
                "attribution": "(c) OpenStreetMap contributors",
                "copyright_url": "https://www.openstreetmap.org/copyright",
                "derivative_database": "assets/maps/chongqing_cbd/streets_v012.json",
                "terms": "The street document is a Derivative Database under ODbL 1.0: "
                "attribution is required and the derived database must be offered "
                "under the same terms.",
            },
            "elevation": {
                "name": "Copernicus DEM GLO-30",
                "licence": "Copernicus DEM Instrument",
                "attribution": "(c) DLR e.V. 2010-2014 and (c) Airbus Defence and Space GmbH "
                "2014-2018, provided under COPERNICUS by the EU and ESA",
                "use": "vertical profile only; never a walkable surface",
            },
            "separate": "Source licences and produced artwork licences stay separate: see "
            "assets/maps/chongqing_cbd/ATTRIBUTION.md.",
        },
        "frame": extra["frame"],
        "aoi": extra["aoi"],
        "coverage": extra["coverage"],
        "classes": extra["classes"],
        "elevation_profile": extra["elevation_profile"],
        "controls": extra["controls"],
        "overrides": extra["overrides"],
        "queries": extra["queries"],
        "bake": {
            "artifact": ARTIFACT_PATH.relative_to(ROOT).as_posix(),
            "sha256": sha256_bytes(artifact_bytes),
            "bytes": len(artifact_bytes),
            "doc": document["doc"],
            "counts": extra["counts"],
            "width_basis": extra["width_basis"],
        },
        "commands": [
            "python3 -m tools.cq_streets bake --offline --manifest "
            "map_sources/chongqing/streets_v012/manifest.json",
            "python3 -m tools.cq_streets bake --offline --check",
            "python3 -m tools.cq_streets verify",
            "python3 -m unittest tools.cq_streets.tests.test_bake -v",
            "python3 -m tools.cq_streets fetch --online --layer streets "
            "(opt-in; never part of a bake and never run at startup)",
        ],
        "fetch_policy": {
            "default": "offline: the bake only reads the committed snapshot",
            "opt_in_flag": "--online",
            "client": "gtcsa-cq-streets/0.2.12 (+https://github.com/susulliang/GTCSA)",
            "timeout_s": 45,
            "min_interval_s": 2.0,
            "cache": "map_sources/chongqing/streets_v012/cache/<query sha256>.json",
            "retry_after": "honoured on 429/503; stops on 400/403/406 or a JSON `remark` error",
            "atomic": "raw answers are written to a temp file and renamed only after "
            "schema, completeness, timestamp and remark checks pass",
        },
    }


def dump_json(data) -> str:
    """Deterministic JSON for committed metadata files."""
    return json.dumps(data, indent=2, sort_keys=True, ensure_ascii=False) + "\n"
