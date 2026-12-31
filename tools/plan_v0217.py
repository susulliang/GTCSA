#!/usr/bin/env python3
"""Shared helpers for the current v0.2.17 W0 plan documents.

The authoritative contract is ``assets/maps/hk_downtown/plan_v0217/schema.json``
with ``spines.json`` and ``ports.json`` beside it. This module does not validate
the graph (``tools/validate_plan_v0217.py`` owns the INV catalogue); it provides
the pieces the authoring tools share:

* paths and read-only JSON loading,
* source digests and the counts pinned in ``spines.as_built.sources``,
* the reference-image audit (bytes, pixels, digest) for ``target_look/`` and the
  repo-root ``target.tiff``,
* PNG/TIFF header parsing so the audit needs no Pillow dependency.

Every function is read-only: nothing here rewrites a committed document.
"""

from __future__ import annotations

import hashlib
import json
import struct
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PLAN = ROOT / "assets" / "maps" / "hk_downtown" / "plan_v0217"
MAP = ROOT / "assets" / "maps" / "hk_downtown"
CAPTURES = ROOT / "captures" / "v026" / "plan"
SCHEMA = PLAN / "schema.json"
SPINES = PLAN / "spines.json"
PORTS = PLAN / "ports.json"
FIXTURE = ROOT / "tools" / "fixtures" / "plan_v0217" / "sample_plan.json"


def load(path: Path):
    with open(path, "r", encoding="utf-8") as fh:
        return json.load(fh)


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as fh:
        for block in iter(lambda: fh.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def image_size(path: Path) -> tuple[int, int] | None:
    """Return (width, height) for PNG and TIFF, None for anything else."""
    with open(path, "rb") as fh:
        head = fh.read(8)
        if head == b"\x89PNG\r\n\x1a\n":
            fh.seek(16)
            width, height = struct.unpack(">II", fh.read(8))
            return int(width), int(height)
        fh.seek(0)
        order = fh.read(2)
        if order not in (b"II", b"MM"):
            return None
        endian = "<" if order == b"II" else ">"
        if struct.unpack(endian + "H", fh.read(2))[0] != 42:
            return None
        offset = struct.unpack(endian + "I", fh.read(4))[0]
        fh.seek(offset)
        entries = struct.unpack(endian + "H", fh.read(2))[0]
        size = {}
        for _ in range(entries):
            tag, kind, count = struct.unpack(endian + "HHI", fh.read(8))
            raw = fh.read(4)
            if tag in (256, 257) and count == 1:
                value = struct.unpack(endian + ("H" if kind == 3 else "I"), raw[: 2 if kind == 3 else 4])[0]
                size[tag] = int(value)
        if 256 in size and 257 in size:
            return size[256], size[257]
    return None


def source_counts() -> dict[str, dict]:
    """Recompute the per-input counts pinned in ``spines.as_built.sources``."""
    metamap = load(MAP / "metamap.json")
    lots = load(MAP / "building_lots.json")
    overrides = load(MAP / "editor_overrides.json")
    fixture = load(MAP / "v024_world_fixture.json")
    return {
        "assets/maps/hk_downtown/metamap.json": {
            "chunks": len(metamap["chunks"]),
            "nodes": len(metamap["nodes"]),
            "lanes": len(metamap["lanes"]),
            "intersections": len(metamap["intersections"]),
            "parked_vehicles": len(metamap["parked_vehicles"]),
            "tram_lanes": sum(1 for lane in metamap["lanes"] if lane.get("is_tram_track")),
            "stops": sum(1 for node in metamap["nodes"] if node.get("stop")),
        },
        "assets/maps/hk_downtown/building_lots.json": {
            "chunks": len(lots["chunks"]),
            "lots": sum(len(chunk["lots"]) for chunk in lots["chunks"]),
            "facilities": sum(len(chunk.get("facilities", [])) for chunk in lots["chunks"]),
            "buildable_m2": round(sum(chunk["buildable_m2"] for chunk in lots["chunks"]), 1),
        },
        "assets/maps/hk_downtown/editor_overrides.json": {"ops": len(overrides["ops"])},
        "assets/maps/hk_downtown/v024_world_fixture.json": {
            "digest": fixture["digest"],
            "ledger": len(fixture["ledger"]),
            "lots": len(fixture["lots"]),
            "sockets": len(fixture["sockets"]),
            "anchors": sum(1 for row in fixture["ledger"] if row["class"] == "anchor"),
            "routes": len(fixture["routes"]),
        },
    }


def as_built_drift(spines: dict) -> list[dict]:
    """Compare the pinned as-built rows with the current inputs.

    Returns one row per compared field: path, field, pinned, observed and a
    boolean. A missing input is reported once with field ``"<missing>"``.
    """
    rows: list[dict] = []
    recomputed = source_counts()
    pinned = {row["path"]: row for row in spines.get("as_built", {}).get("sources", [])}
    for path, expected in recomputed.items():
        row = pinned.get(path)
        if row is None:
            rows.append({"path": path, "field": "<pinned row>", "pinned": None,
                         "observed": "present", "ok": False})
            continue
        disk = ROOT / path
        rows.append({"path": path, "field": "sha256", "pinned": row.get("sha256"),
                     "observed": sha256_file(disk) if disk.exists() else None,
                     "ok": disk.exists() and sha256_file(disk) == row.get("sha256")})
        for field, value in expected.items():
            rows.append({"path": path, "field": field, "pinned": row.get("counts", {}).get(field),
                         "observed": value, "ok": row.get("counts", {}).get(field) == value})
    return rows


def reference_audit(schema: dict, spines: dict) -> list[dict]:
    """Check every reference entry against the bytes on disk and the review.

    Rows use ``code`` for the check family and ``ok`` for the outcome, so the
    caller can print a table or feed a test. D2's root-path assignment and any
    separately recorded mood-only duplicate are checked without treating either
    as authoritative plan input.
    """
    protocol = schema.get("reference_protocol", {})
    review = spines.get("reference_review", {})
    rows: list[dict] = []

    def add(code: str, ok: bool, detail: str):
        rows.append({"code": code, "ok": ok, "detail": detail})

    for meta in protocol.get("files", []):
        path = meta["path"]
        disk = ROOT / path
        if not disk.exists():
            absent_ok = (
                meta.get("provenance") == "blocked_third_party"
                and meta.get("authoritative_plan") is False
                and meta.get("usage") == "mood_reference_only"
            )
            add(
                "reference.exists",
                absent_ok,
                f"{path} is missing but is explicitly blocked mood-only third-party"
                if absent_ok else f"{path} exists",
            )
            continue
        add("reference.exists", True, f"{path} exists")
        add("reference.bytes", disk.stat().st_size == meta.get("bytes"),
            f"{path} bytes {disk.stat().st_size} vs {meta.get('bytes')}")
        add("reference.sha256", sha256_file(disk) == meta.get("sha256"),
            f"{path} sha256 matches the contract")
        pixels = image_size(disk)
        add("reference.pixels", pixels == tuple(meta.get("pixels", ())),
            f"{path} pixels {pixels} vs {tuple(meta.get('pixels', ()))}")

    files = {meta["path"]: meta for meta in protocol.get("files", [])}
    root_ref = files.get("target.tiff")
    add("reference.d2_root_tiff", root_ref is not None, "target.tiff is listed as a reference file")
    if root_ref:
        add("reference.d2_root_tiff", root_ref.get("provenance") == "blocked_third_party",
            "root target.tiff is third-party mood-only")
        add("reference.d2_root_tiff", root_ref.get("authoritative_plan") is False,
            "root target.tiff is not an authoritative plan")
        add("reference.d2_root_tiff", root_ref.get("usage") == "mood_reference_only",
            "root target.tiff is mood_reference_only")

    assignments = review.get("district_assignments", [])
    central = [row for row in assignments if row.get("district") == "central"]
    add("reference.d2_assignment", bool(central), "D2 central records its assigned reference")
    add("reference.d2_assignment", any(row.get("file") == "target.tiff" for row in central),
        "D2 central points at the root target.tiff")

    evidence = {row.get("filename") for row in review.get("evidence", [])}
    for path in review.get("mood_references", []):
        add("reference.evidence", path in evidence, f"{path} has an evidence row")
    for path in review.get("assigned_images", []):
        add("reference.evidence", path in evidence, f"{path} has an evidence row")

    absent = set(protocol.get("path_reconciliation", {}).get("absent_paths", []))
    cited = set(files) | set(review.get("mood_references", [])) | set(review.get("assigned_images", []))
    cited |= {row.get("filename") for row in review.get("evidence", [])}
    add("reference.phantom", not (cited & absent),
        f"no document cites the absent path(s) {sorted(absent)} as a file")
    for path in absent:
        add("reference.phantom", not (ROOT / path).exists(), f"{path} is absent as recorded")
    return rows


def derived_baseline(spines: dict) -> dict:
    """Project ``spines.as_built`` with freshly measured digests and counts."""
    as_built = spines.get("as_built", {})
    recomputed = source_counts()
    return {
        "doc": "as_built_projection",
        "schema_version": 1,
        "derived_from": "assets/maps/hk_downtown/plan_v0217/spines.json#as_built",
        "authoritative": False,
        "source_main_commit": as_built.get("source_main_commit"),
        "target_look_commit": as_built.get("target_look_commit"),
        "sources": [
            {
                "path": path,
                "sha256": sha256_file(ROOT / path),
                "counts": counts,
            }
            for path, counts in sorted(recomputed.items())
        ],
        "layers": as_built.get("layers", {}),
    }
