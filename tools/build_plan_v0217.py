#!/usr/bin/env python3
"""Audit the current v0.2.17 W0 as-built import and reference images.

Inputs (read-only):
  assets/maps/hk_downtown/plan_v0217/spines.json   pinned as_built rows + review
  assets/maps/hk_downtown/plan_v0217/schema.json   reference_protocol contract
  assets/maps/hk_downtown/{metamap,building_lots,editor_overrides,v024_world_fixture}.json
  target_look/*, target.tiff                      reference files on disk

The authoritative contract pins source digests and counts inside
``spines.as_built`` and forbids extra files in the plan directory (INV-025), so
this tool never writes into ``plan_v0217``. It recomputes every pinned value and
reports drift; ``--emit`` projects the refreshed block to a path outside the
plan directory when a caller needs a standalone baseline snapshot.

Usage:
  python3 tools/build_plan_v0217.py
  python3 tools/build_plan_v0217.py --check
  python3 tools/build_plan_v0217.py --emit /tmp/as_built.json
  python3 tools/build_plan_v0217.py --plan-dir /tmp/plan-copy --json

Exit status: 0 when every pinned value and reference file matches, 1 on drift,
2 when the plan documents cannot be read.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

import plan_v0217 as plan


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--plan-dir", type=Path, default=plan.PLAN,
                        help="directory holding schema.json, spines.json and ports.json")
    parser.add_argument("--check", action="store_true", help="print only failures")
    parser.add_argument("--json", action="store_true", help="emit the audit as JSON")
    parser.add_argument("--emit", type=Path, help="write the refreshed as_built projection")
    args = parser.parse_args(argv)

    try:
        schema = plan.load(args.plan_dir / "schema.json")
        spines = plan.load(args.plan_dir / "spines.json")
    except (OSError, json.JSONDecodeError) as exc:
        print(f"cannot read the plan documents: {exc}", file=sys.stderr)
        return 2

    baseline = plan.as_built_drift(spines)
    references = plan.reference_audit(schema, spines)
    failures = [row for row in baseline + references if not row["ok"]]

    if args.emit:
        args.emit.parent.mkdir(parents=True, exist_ok=True)
        args.emit.write_text(json.dumps(plan.derived_baseline(spines), indent=2) + "\n",
                             encoding="utf-8")
        print(f"wrote as_built projection to {args.emit}")

    if args.json:
        print(json.dumps({"baseline": baseline, "references": references,
                          "failures": len(failures)}, indent=2))
    else:
        for row in baseline + references:
            if row["ok"] and args.check:
                continue
            mark = "ok  " if row["ok"] else "DRIFT"
            if "path" in row:
                print(f"{mark} {row['path']} {row['field']}: pinned {row['pinned']!r} "
                      f"observed {row['observed']!r}")
            else:
                print(f"{mark} {row['code']}: {row['detail']}")
        print(f"\nv0.2.17 W0 as-built audit: {len(failures)} failure(s) over "
              f"{len(baseline)} pinned values and {len(references)} reference checks")

    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
