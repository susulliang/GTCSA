#!/usr/bin/env python3
"""Regenerate the bundled HUD CJK subset (assets/fonts/hud_cjk/).

The HUD and the minimap draw Chinese street names, so the game cannot depend on
the host having a Chinese font: the release runner that failed v0.2.12 proved
exactly that. `engine_render::text` embeds a small OFL subset next to the
bundled Sansation face, and this script reproduces that file byte-for-byte.

Charset: every Han character that appears in the HUD/minimap sources (a superset
of what the UI can draw today) plus ASCII, Latin-1 punctuation, general
punctuation, CJK punctuation and fullwidth forms. Adding a street name with a
new Han character therefore means re-running this script, which is what the
`hud_font_renders_every_needed_street_character` test enforces.

Source: Noto Sans CJK SC (face 2 of NotoSansCJK-Regular.ttc), SIL OFL 1.1.
Reserved Font Name in that licence is "Source"; this file keeps the Noto name and
ships OFL.txt beside it.

Usage:
    python3 tools/make_hud_cjk_subset.py                       # default paths
    python3 tools/make_hud_cjk_subset.py --source /path/font.ttc --font-number 2
Requires fontTools (`pip install fonttools`).
"""

import argparse
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
DEFAULT_SOURCE = "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"
OUT = ROOT / "assets/fonts/hud_cjk/NotoSansCJKsc-HUD-Subset.otf"
SOURCES = [
    ROOT / "crates/GTCSA/src/minimap_data.rs",
    ROOT / "crates/GTCSA/src/hud_view.rs",
]
# Unicodes beyond the Han sweep: ASCII, Latin-1 (c, R, middle dot), general
# punctuation (dashes, quotes, ellipsis), CJK punctuation and fullwidth forms.
UNICODE_RANGES = "U+0020-007E,U+00A0-00FF,U+2000-206F,U+3000-303F,U+FF00-FFEF"
EXTRA = "©®·—–…‘’“”、。，：；！？（）《》「」【】％＋－×÷"


def charset() -> str:
    han = set()
    for path in SOURCES:
        text = path.read_text(encoding="utf-8")
        han |= {c for c in text if "\u4e00" <= c <= "\u9fff"}
    if not han:
        sys.exit("make_hud_cjk_subset: no Han characters found in the HUD sources")
    return "".join(sorted(han | set(EXTRA)))


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--source", default=DEFAULT_SOURCE)
    parser.add_argument("--font-number", type=int, default=2)
    parser.add_argument("--out", default=str(OUT))
    args = parser.parse_args()

    chars = charset()
    chart_path = pathlib.Path(args.out).with_suffix(".charset.txt")
    chart_path.parent.mkdir(parents=True, exist_ok=True)
    chart_path.write_text(chars, encoding="utf-8")

    cmd = [
        sys.executable, "-m", "fontTools.subset", args.source,
        f"--font-number={args.font_number}",
        f"--text-file={chart_path}",
        f"--unicodes={UNICODE_RANGES}",
        "--layout-features=",
        "--no-hinting",
        "--name-IDs=*",
        "--name-languages=*",
        f"--output-file={args.out}",
    ]
    subprocess.run(cmd, check=True)
    chart_path.unlink()
    print(f"make_hud_cjk_subset: {len(chars)} characters -> {args.out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
