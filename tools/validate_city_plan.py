#!/usr/bin/env python3
"""Validate one city plan through the shared profile registry.

``--city hk``      runs the read-only HK gates: ``validate_plan_v026.py`` plus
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
import json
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
        ("validate_plan_v026.py", ()),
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
    except SystemExit as exc:
        rows.append({"check": "compiled.document", "ok": False, "detail": str(exc)})
    return rows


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
