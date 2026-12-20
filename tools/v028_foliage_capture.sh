#!/usr/bin/env bash
# v0.2.8 foliage pass: fixed-pose before/after captures on the 解放碑 square.
#
# Two views cover the request:
#   plaza  - eye level on the south paving, looking north across the tree rows
#            at the cenotaph;
#   street - eye level inside the south-west corner, looking east along the
#            south planter/tree row.
#
# A host without a GPU re-enters under Xvfb and uses lavapipe (Mesa software
# Vulkan), so the frames are a geometry/material check, not a visual-parity
# verdict. Every frame's SHA-256 and exact pose land in capture_manifest.json.
#
# Usage:
#   tools/v028_foliage_capture.sh --tag before
#   tools/v028_foliage_capture.sh --tag after
#   tools/v028_foliage_capture.sh --bin PATH --out DIR --tag after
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

[ -n "$OUT" ] || OUT="$ROOT/captures/v028-foliage/$TAG"

if [ -z "${DISPLAY:-}" ] && [ -z "${WAYLAND_DISPLAY:-}" ] && [ -z "${GTCSA_CQ_XVFB:-}" ]; then
  if command -v xvfb-run >/dev/null 2>&1; then
    echo "v028_foliage_capture: no display; re-running under xvfb-run"
    exec env GTCSA_CQ_XVFB=1 xvfb-run -a --server-args="-screen 0 1280x720x24" "$0" \
      --bin "$BIN" --out "$OUT" --tag "$TAG"
  fi
  echo "v028_foliage_capture: SKIP - no display and no xvfb-run" >&2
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
first=1
printf '{\n  "tag": "%s",\n  "map": "chongqing_cbd",\n  "quality": "performance",\n  "tod": 15.2,\n  "size": "1280x720",\n  "captures": [\n' "$TAG" >"$MANIFEST"

capture() {
  local name=$1 note=$2
  shift 2
  local file="$OUT/$name.png"
  echo "v028_foliage_capture: $name"
  "$BIN" --map chongqing_cbd --quality performance --screenshot "$file" \
    --screenshot-size 1280x720 --warmup 40 --tod 15.2 --weather clear \
    "$@" >"$OUT/$name.log" 2>&1
  if [ ! -s "$file" ]; then
    echo "v028_foliage_capture: $name produced no frame (see $name.log)" >&2
    exit 1
  fi
  local sha
  sha=$(sha256sum "$file" | cut -d' ' -f1)
  [ $first -eq 1 ] || printf ',\n' >>"$MANIFEST"
  first=0
  printf '    {"name": "%s", "note": "%s", "pose": "%s", "file": "%s", "sha256": "%s"}' \
    "$name" "$note" "$*" "$(basename "$file")" "$sha" >>"$MANIFEST"
}

capture plaza "3/4 view from the south-east paving across the tree rows to the cenotaph" \
  --cam-pos 398.0,84.0,738.0 --look-at 330.0,86.0,700.0
capture street "eye level beside the east row, looking north along the planter/tree line" \
  --cam-pos 403.0,83.2,728.0 --look-at 400.2,84.8,660.0

printf '\n  ]\n}\n' >>"$MANIFEST"
echo "v028_foliage_capture: wrote $(ls "$OUT"/*.png | wc -l) frames -> $OUT"
