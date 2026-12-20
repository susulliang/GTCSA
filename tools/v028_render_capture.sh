#!/usr/bin/env bash
# v0.2.8 renderer pass: fixed-pose before/after captures for the Chongqing CBD.
#
# Runs the ordinary release binary at three locked poses (monument square and a
# street canyon at sunset, plus a daytime canyon control) and writes every frame's
# SHA-256 next to the exact pose so a report can cite pixels, not file names.
# On a host without a GPU it re-enters under Xvfb and uses lavapipe, so the frames
# are a shading/geometry check, not a visual-parity verdict.
#
# Usage:
#   tools/v028_render_capture.sh --bin PATH --out DIR --tag before|after
#                               [--quality standard] [--warmup 40] [--pass-costs 0|1]
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
BIN="${GTCSA_BIN:-$ROOT/target/release/GTCSA}"
OUT=""
TAG="after"
QUALITY="standard"
WARMUP=40
PASS_COSTS=0

while [ $# -gt 0 ]; do
  case "$1" in
    --bin) BIN=$2; shift 2 ;;
    --out) OUT=$2; shift 2 ;;
    --tag) TAG=$2; shift 2 ;;
    --quality) QUALITY=$2; shift 2 ;;
    --warmup) WARMUP=$2; shift 2 ;;
    --pass-costs) PASS_COSTS=$2; shift 2 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
[ -n "$OUT" ] || OUT="$ROOT/captures/v028/$TAG"

if [ -z "${DISPLAY:-}" ] && [ -z "${WAYLAND_DISPLAY:-}" ] && [ -z "${GTCSA_V028_XVFB:-}" ]; then
  if command -v xvfb-run >/dev/null 2>&1; then
    echo "v028_render_capture: no display; re-running under xvfb-run"
    exec env GTCSA_V028_XVFB=1 xvfb-run -a --server-args="-screen 0 1280x720x24" "$0" \
      --bin "$BIN" --out "$OUT" --tag "$TAG" --quality "$QUALITY" \
      --warmup "$WARMUP" --pass-costs "$PASS_COSTS"
  fi
  echo "v028_render_capture: SKIP - no display and no xvfb-run" >&2
  exit 2
fi

if [ ! -x "$BIN" ]; then
  echo "missing release binary: $BIN" >&2
  echo "build it with: cargo build --locked --release -p GTCSA --bin GTCSA" >&2
  exit 2
fi

[ -n "${VK_ICD_FILENAMES:-}" ] || {
  for icd in /usr/share/vulkan/icd.d/lvp_icd.json /usr/share/vulkan/icd.d/lvp_icd.*.json; do
    [ -f "$icd" ] && export VK_ICD_FILENAMES="$icd" && break
  done
}

mkdir -p "$OUT"
MANIFEST="$OUT/capture_manifest.json"
ROWS="$OUT/.rows.jsonl"
: >"$ROWS"

capture() {
  local name=$1 tod=$2 pos=$3 look=$4 note=$5
  local png="$OUT/$name.png"
  local log="$OUT/$name.log"
  local -a extra=()
  if [ "$PASS_COSTS" = "1" ]; then extra+=(--pass-costs); fi
  echo "v028_render_capture: $name tod=$tod pos=$pos look-at=$look"
  # shellcheck disable=SC2086
  "$BIN" --map chongqing_cbd --quality "$QUALITY" --screenshot "$png" \
    --screenshot-size 1280x720 --warmup "$WARMUP" --tod "$tod" --weather clear \
    --cam-pos "$pos" --look-at "$look" "${extra[@]}" >"$log" 2>&1
  if [ ! -s "$png" ]; then
    echo "v028_render_capture: $name produced no frame (see $log)" >&2
    exit 1
  fi
  python3 - "$name" "$tod" "$pos" "$look" "$note" "$png" "$log" >>"$ROWS" <<'PY'
import hashlib, json, re, sys
from pathlib import Path

name, tod, pos, look, note, png, log = sys.argv[1:8]
text = Path(log).read_text(encoding="utf-8", errors="replace")

def grab(pattern):
    m = re.search(pattern, text, re.MULTILINE)
    return m.group(1) if m else None

rows = {
    "name": name,
    "note": note,
    "tod_hour": float(tod),
    "cam_pos": [float(v) for v in pos.split(",")],
    "look_at": [float(v) for v in look.split(",")],
    "resolution": [1280, 720],
    "png": Path(png).name,
    "sha256": hashlib.sha256(Path(png).read_bytes()).hexdigest(),
    "capture_stats": grab(r"\[capture-stats\] ([^\n]+)"),
    "capture_budget": grab(r"\[capture-budget\] ([^\n]+)"),
    "capture_cam": grab(r"\[capture-cam\] ([^\n]+)"),
    "pass_costs": grab(r"\[pass-costs\] ([^\n]+)"),
    "adapter": grab(r"\[render\] adapter: ([^\n]+)"),
    "log": Path(log).name,
}
print(json.dumps(rows, sort_keys=True))
PY
}

# Both sunset poses face the setting sun so light shafts between the towers are in
# frame; the daytime canyon is the control for the day grade preset. 17.2 keeps the
# sun just above the skyline, which is where the shafts and the disc read best.
capture monument_square 17.2 420,86,650 340,108,745 \
  "Monument square at sunset: cenotaph right of centre, tree line, plaza shadows, tower rows."
capture street_canyon 17.2 400,130,780 280,160,850 \
  "Street canyon at sunset: towers left, low sun disc over the podium roof, stone block right."
capture day_canyon 13 400,130,780 280,160,850 \
  "Same canyon pose at 13:00 as the daytime colour-preset control."

python3 - "$OUT" "$TAG" "$QUALITY" "$WARMUP" "$ROWS" "$BIN" <<'PY'
import hashlib, json, sys
from pathlib import Path

out, tag, quality, warmup, rows_path, binary = sys.argv[1:7]
out = Path(out)
rows = [json.loads(line) for line in Path(rows_path).read_text().splitlines() if line.strip()]
manifest = {
    "schema": "gtcsa/v028-render-captures/1",
    "tag": tag,
    "map": "chongqing_cbd",
    "quality": quality,
    "warmup_frames": int(warmup),
    "weather": "clear",
    "binary_sha256": hashlib.sha256(Path(binary).read_bytes()).hexdigest(),
    "render_note": "Software Vulkan (lavapipe/llvmpipe) is a shading check, not a visual-parity verdict; the same manifest must be re-run on a real GPU for release evidence.",
    "captures": rows,
}
(out / "capture_manifest.json").write_text(
    json.dumps(manifest, indent=2, sort_keys=True) + "\n", encoding="utf-8"
)
Path(rows_path).unlink()
print(f"wrote {out / 'capture_manifest.json'} ({len(rows)} frames)")
PY
