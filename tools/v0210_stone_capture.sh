#!/usr/bin/env bash
# v0.2.10 stone compatibility captures for the Chongqing 解放碑 square.
#
# Runs the release binary on the CBD slice at four locked poses: the monument
# square, the plaza slab field, and two rifle bursts (`--test-shatter`) into the
# two stone families PR #2 regenerated — `cq_monument_stone` on the shaft and
# `cq_plaza_granite` on the stepped base. Every frame's SHA-256 and exact pose
# land in `capture_manifest.json`, and the burst lines the game prints
# (`[cq-capture] burst/batch`) are kept in the same manifest so a report can cite
# the batch id, material, style and triangle count instead of a file name.
#
# A host without a GPU re-enters under Xvfb and uses lavapipe (Mesa software
# Vulkan), so the frames are a geometry/material check, not a visual-parity
# verdict.
#
# Usage:
#   tools/v0210_stone_capture.sh [--bin PATH] [--out DIR]
#
# Defaults: target/release/GTCSA -> captures/v0210/.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
BIN="${GTCSA_BIN:-$ROOT/target/release/GTCSA}"
OUT="$ROOT/captures/v0210"

while [ $# -gt 0 ]; do
  case "$1" in
    --bin) BIN=$2; shift 2 ;;
    --out) OUT=$2; shift 2 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

if [ -z "${DISPLAY:-}" ] && [ -z "${WAYLAND_DISPLAY:-}" ] && [ -z "${GTCSA_V0210_XVFB:-}" ]; then
  if command -v xvfb-run >/dev/null 2>&1; then
    echo "v0210_stone_capture: no display; re-running under xvfb-run"
    exec env GTCSA_V0210_XVFB=1 xvfb-run -a --server-args="-screen 0 1280x720x24" "$0" \
      --bin "$BIN" --out "$OUT"
  fi
  echo "v0210_stone_capture: SKIP - no display and no xvfb-run" >&2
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
printf '{\n  "tag": "v0.2.10-stone",\n  "map": "chongqing_cbd",\n  "quality": "standard",\n  "tod": 17.9,\n  "driver": "%s",\n  "captures": [\n' \
  "${VK_ICD_FILENAMES:-default}" >"$MANIFEST"

capture() {
  local name=$1 kind=$2 pose=$3 args=$4
  local file="$OUT/$name.png"
  local log="$OUT/$name.log"
  echo "v0210_stone_capture: $name <- $pose"
  # shellcheck disable=SC2086
  "$BIN" --map chongqing_cbd --quality standard --screenshot "$file" \
    --screenshot-size 1280x720 --warmup 40 --tod 17.9 $args >"$log" 2>&1
  if [ ! -s "$file" ]; then
    echo "v0210_stone_capture: $name produced no frame (see $name.log)" >&2
    exit 1
  fi
  local sha bytes
  sha=$(sha256sum "$file" | cut -d' ' -f1)
  bytes=$(stat -c %s "$file")
  [ $first -eq 1 ] || printf ',\n' >>"$MANIFEST"
  first=0
  printf '    {"name": "%s", "kind": "%s", "pose": "%s", "file": "%s", "bytes": %s, "sha256": "%s"' \
    "$name" "$kind" "$pose" "$(basename "$file")" "$bytes" "$sha" >>"$MANIFEST"
  if [ "$kind" = "burst" ]; then
    local burst
    burst=$(grep '^\[cq-capture\]' "$log" | tr '\n' '|' | sed 's/|$//; s/"/\\"/g')
    printf ', "burst": "%s"' "$burst" >>"$MANIFEST"
    # A burst pose that misses the destructible batch is a failed check, not a
    # quiet success: the capture would show an intact wall with no crater.
    if ! grep -q '^\[cq-capture\] burst batch=' "$log"; then
      echo "v0210_stone_capture: $name did not hit a destructible batch" >&2
      exit 1
    fi
  fi
  printf '}' >>"$MANIFEST"
}

# The square from the south-east, full monument elevation.
capture monument_square still \
  "43 m south-east of the cenotaph, dome and spike in frame" \
  "--cam-pos 376,88,730 --look-at 352.8,100,696.7"
# The slab field, lamp ring and terracotta inlay across the deck.
capture plaza_paving still \
  "north-west across the 2.2 x 1.4 m slab field and lamp ring" \
  "--cam-pos 330,86,735 --look-at 360,81.6,700"
# Rifle burst into the regenerated `cq_monument_stone` shaft.
capture burst_monument_stone burst \
  "AK burst into the cream shaft from 18 m south, mid-shaft height" \
  "--test-shatter --cam-pos 352.8,90,715 --look-at 352.8,96,696.7"
# Rifle burst into the regenerated `cq_plaza_granite` stepped base.
capture burst_plaza_granite burst \
  "AK burst into the granite plinth face from 7 m south" \
  "--test-shatter --cam-pos 352.8,82.6,706 --look-at 352.8,82.2,698"

printf '\n  ]\n}\n' >>"$MANIFEST"
echo "v0210_stone_capture: wrote $(ls "$OUT"/*.png | wc -l) frames -> $OUT"
