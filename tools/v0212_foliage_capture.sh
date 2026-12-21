#!/usr/bin/env bash
# v0.2.12 foliage pass: fixed-pose gate captures on the 解放碑 square.
#
# Reuses the two v0.2.8 poses (`plaza`, `street`) so the paper-leaf crown can be
# diffed against the blob canopy, and adds the four poses this wave is judged on:
#
#   crown_backlit  eye level east of a south-row 法桐, low sunset behind the crown
#                  (backlit isolated crown: leaf gaps must glow, no solid disc)
#   row_eye        pedestrian height on the paving, south row at eye level
#   tier_near/mid/far
#                  the same camera axis 15 / 35 / 65 m from one tree, crossing the
#                  plane's 24 m near->mid and 54 m mid->far switch distances, so a
#                  reviewer can step the three frames and catch tier pops
#
# Each frame's log is kept, and the `[capture-perf]`, `[capture-budget]` and
# `[cq-destruction]` lines are copied into `stats.txt` and the manifest: those
# carry the LOD-resolved triangle count, material batches and shadow draws the
# gate asks to count. Every frame's SHA-256 lands in capture_manifest.json.
#
# A host without a GPU re-enters under Xvfb with lavapipe (Mesa software
# Vulkan), so the frames prove geometry/material wiring, not visual parity.
#
# Usage:
#   tools/v0212_foliage_capture.sh --tag before
#   tools/v0212_foliage_capture.sh --tag after
#   tools/v0212_foliage_capture.sh --bin PATH --out DIR --tag after
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
BIN="${GTCSA_BIN:-$ROOT/target/release/GTCSA}"
TAG="after"
OUT=""

while [ $# -gt 0 ]; do
  case "$1" in
    --bin) BIN=$2; shift 2 ;;
    --out) OUT=$2; shift 2 ;;
    --tag) TAG=$2; shift 2 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

[ -n "$OUT" ] || OUT="$ROOT/captures/v0212-foliage/$TAG"

if [ -z "${DISPLAY:-}" ] && [ -z "${WAYLAND_DISPLAY:-}" ] && [ -z "${GTCSA_CQ_XVFB:-}" ]; then
  if command -v xvfb-run >/dev/null 2>&1; then
    echo "v0212_foliage_capture: no display; re-running under xvfb-run"
    exec env GTCSA_CQ_XVFB=1 xvfb-run -a --server-args="-screen 0 1280x720x24" "$0" \
      --bin "$BIN" --out "$OUT" --tag "$TAG"
  fi
  echo "v0212_foliage_capture: SKIP - no display and no xvfb-run" >&2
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
STATS="$OUT/stats.txt"
: >"$STATS"
first=1
printf '{\n  "tag": "%s",\n  "map": "chongqing_cbd",\n  "quality": "performance",\n  "size": "1280x720",\n  "captures": [\n' "$TAG" >"$MANIFEST"

capture() {
  local name=$1 note=$2
  shift 2
  local file="$OUT/$name.png"
  local log="$OUT/$name.log"
  echo "v0212_foliage_capture: $name"
  "$BIN" --map chongqing_cbd --quality performance --screenshot "$file" \
    --screenshot-size 1280x720 --warmup 40 --weather clear \
    "$@" >"$log" 2>&1
  if [ ! -s "$file" ]; then
    echo "v0212_foliage_capture: $name produced no frame (see $name.log)" >&2
    exit 1
  fi
  {
    echo "## $name"
    grep -E '^\[(capture-perf|capture-budget|cq-destruction)\]' "$log" || true
    echo
  } >>"$STATS"
  local sha perf
  sha=$(sha256sum "$file" | cut -d' ' -f1)
  perf=$(grep -E '^\[capture-perf\]' "$log" | tail -1 | sed 's/"/\\"/g')
  [ $first -eq 1 ] || printf ',\n' >>"$MANIFEST"
  first=0
  printf '    {"name": "%s", "note": "%s", "pose": "%s", "file": "%s", "sha256": "%s", "perf": "%s"}' \
    "$name" "$note" "$*" "$(basename "$file")" "$sha" "$perf" >>"$MANIFEST"
}

# v0.2.8 poses, unchanged so the two waves can be diffed frame for frame.
capture plaza "3/4 view from the south-east paving across the tree rows to the cenotaph" \
  --tod 15.2 --cam-pos 398.0,84.0,738.0 --look-at 330.0,86.0,700.0
capture street "eye level beside the east row, looking north along the planter/tree line" \
  --tod 15.2 --cam-pos 403.0,83.2,728.0 --look-at 400.2,84.8,660.0

# Gate poses. The south-row 法桐 at (332.6, 651.3) has a 12 m spread and a
# 7.6 m crown centre, i.e. near < 24 m, mid 24-54 m, far > 54 m.
capture crown_backlit "isolated south-row crown, camera east, low sun behind the leaves" \
  --tod 17.6 --cam-pos 342.6,84.6,651.3 --look-at 332.6,87.0,651.3
capture row_eye "pedestrian height on the paving, south row at eye level" \
  --tod 15.2 --cam-pos 386.2,82.7,641.3 --look-at 386.2,85.5,651.3
capture tier_near "same axis, 15 m from the crown (near: leaf and cluster cards)" \
  --tod 15.2 --cam-pos 332.6,83.0,636.3 --look-at 332.6,88.6,651.3
capture tier_mid "same axis, 35 m from the crown (mid: branch-oriented clusters)" \
  --tod 15.2 --cam-pos 332.6,83.0,686.3 --look-at 332.6,88.6,651.3
capture tier_far "same axis, 65 m from the crown (far: sparse silhouette cards)" \
  --tod 15.2 --cam-pos 332.6,83.0,716.3 --look-at 332.6,88.6,651.3

printf '\n  ]\n}\n' >>"$MANIFEST"
echo "v0212_foliage_capture: wrote $(ls "$OUT"/*.png | wc -l) frames -> $OUT"
echo "v0212_foliage_capture: perf/batch/shadow lines -> $STATS"
