#!/usr/bin/env python3
"""Export the current v0.2.17 W0 plan vectors (CLI for ``export_plan_v0217_svg``).

The renderer, the layer contract and the byte-for-byte ``--check`` live in
``tools/export_plan_v0217_svg.py`` so there is exactly one implementation. This
entry point keeps the short name used by the tooling branch and by the build
notes; it forwards every argument and the exit status unchanged.

Outputs (default ``captures/v026/plan``): city-plan.svg, before-after.svg,
districts/<district>.svg, profiles/*.svg, sections/x1.svg and index.json.

Usage:
  python3 tools/export_plan_v0217.py
  python3 tools/export_plan_v0217.py --check
  python3 tools/export_plan_v0217.py --out-dir /tmp/plan-vectors
"""

from __future__ import annotations

import sys

import export_plan_v0217_svg


def main(argv=None) -> int:
    return export_plan_v0217_svg.main(argv)


if __name__ == "__main__":
    sys.exit(main())
