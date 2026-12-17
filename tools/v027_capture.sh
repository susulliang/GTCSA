#!/usr/bin/env bash
# v0.2.7 Wave 0 (G) fixed-pose capture.
#
# Runs the ordinary release binary (no test build, no pilot flag) on the
# Performance preset and writes the v0.2.6 field poses plus the control and the
# plan section 3 example pose.  Software Vulkan (lavapipe) is used when no GPU
# exists; the manifest records that this is not a visual-parity verdict.
#
# Usage:
#   tools/v027_capture.sh [--bin PATH] [--out DIR] [--warmup N] [--tod H]
#
# The poses are read from tools/v026_poses.txt so the v0.2.6 evidence table stays
# the single source.  `wan_chai_plan_example` repeats `non_adjacent_wan_chai`
# because the plan's example coordinates are the same pose.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
BIN="${GTCSA_BIN:-$ROOT/target/release/GTCSA}"
OUT="$ROOT/captures/v027/baseline"
WARMUP=120
TOD=18
WEATHER=clear
[ -n "${VK_ICD_FILENAMES:-}" ] || export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json

while [ $# -gt 0 ]; do
  case "$1" in
    --bin) BIN=$2; shift 2 ;;
    --out) OUT=$2; shift 2 ;;
    --warmup) WARMUP=$2; shift 2 ;;
    --tod) TOD=$2; shift 2 ;;
    --weather) WEATHER=$2; shift 2 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

if [ ! -x "$BIN" ]; then
  echo "missing release binary: $BIN" >&2
  echo "build it with: cargo build --locked --release -p GTCSA --bin GTCSA" >&2
  exit 2
fi

mkdir -p "$OUT/logs"
MANIFEST="$OUT/pose_manifest.json"
: > "$OUT/.pose_rows.jsonl"

pose_args() {
  local name=$1
  awk -F'|' -v want="$name" '$1 == want { print $2 "|" $3 "|" $4 "|" $5 }' \
    "$ROOT/tools/v026_poses.txt"
}

capture() {
  local name=$1 pose=$2 role=$3 note=$4
  local row cam yaw pitch extra
  row=$(pose_args "$pose")
  if [ -z "$row" ]; then
    echo "pose $pose not found in tools/v026_poses.txt" >&2
    exit 2
  fi
  IFS='|' read -r cam yaw pitch extra <<< "$row"
  local log="$OUT/logs/${name}.log"
  local png="$OUT/${name}.png"
  local -a args=(
    --gta --quality performance --warmup "$WARMUP"
    --tod "$TOD" --weather "$WEATHER"
    --screenshot-size 1280x720
    --cam-pos "$cam" --cam-yaw "$yaw"
    --screenshot "$png"
  )
  if [ -n "$pitch" ]; then
    args+=(--cam-pitch "$pitch")
  fi
  if [ -n "$extra" ]; then
    # shellcheck disable=SC2206
    args+=($extra)
  fi
  echo "== capture $name (pose $pose, $role)"
  timeout 420 "$BIN" "${args[@]}" > "$log" 2>&1
  python3 - "$name" "$pose" "$role" "$note" "$cam" "$yaw" "$pitch" "$png" "$log" \
    "$WARMUP" "$TOD" "$WEATHER" >> "$OUT/.pose_rows.jsonl" <<'PY'
import hashlib, json, re, sys
from pathlib import Path

name, pose, role, note, cam, yaw, pitch, png, log, warmup, tod, weather = sys.argv[1:13]
text = Path(log).read_text(encoding="utf-8", errors="replace")

def grab(pattern, default=None):
    match = re.search(pattern, text, re.MULTILINE)
    return match.group(1) if match else default

cam_pos = [float(value) for value in cam.split(",")]
yaw_value = float(yaw)
pitch_value = float(pitch) if pitch else 0.0
camera_vec = re.search(r"\[capture-cam\] cam=Vec3\(([^)]*)\)", text)
player_vec = re.search(r"player=Vec3\(([^)]*)\)", text)
if camera_vec:
    cam_pos = [float(value) for value in camera_vec.group(1).split(",")]
player_pos = [float(value) for value in player_vec.group(1).split(",")] if player_vec else None

def chunk_of(pos):
    if not pos:
        return None
    import math
    return [math.floor(pos[0] / 128.0), math.floor(pos[2] / 128.0)]

adapter = grab(r"\[render\] adapter: ([^|]+)\|")
backend = grab(r"\[render\] adapter: .*\| backend ([^|]+)\|")
adapter_type = grab(r"\[render\] adapter: .*\| ([A-Za-z]+)\s*$")
stats = grab(r"\[capture-stats\] ([^\n]+)")
city_match = re.search(
    r"\[city\] hk_city chunks=(\d+) authored=(\d+) lots=(\d+) batches=(\d+) hlod_meshes=(\d+)",
    text,
)
minimap_match = re.search(
    r"\[minimap\] roads=(\d+) buildings=(\d+) districts=(\d+) markers=(\d+) overview_roads=(\d+)",
    text,
)
png_sha = hashlib.sha256(Path(png).read_bytes()).hexdigest() if Path(png).exists() else None
row = {
    "name": name,
    "pose_name": pose,
    "role": role,
    "note": note,
    "cam_pos": cam_pos,
    "cam_yaw": yaw_value,
    "cam_pitch": pitch_value,
    "player_pos": player_pos,
    "fov_deg": 76.0,
    "fov_source": "code default (not aiming); the binary does not log FOV",
    "preset": "performance",
    "resolution": [1280, 720],
    "tod_hour": float(tod),
    "weather": weather,
    "precipitation_pct": 0,
    "warmup_frames": int(warmup),
    "frame_index": int(warmup),
    "frame_index_source": "capture triggers when the warm-up counter >= --warmup; the exact counter is not logged",
    "camera_chunk": chunk_of(cam_pos),
    "player_chunk": chunk_of(player_pos),
    "renderer_adapter": adapter.strip() if adapter else None,
    "render_backend": backend.strip() if backend else None,
    "adapter_type": adapter_type.strip() if adapter_type else None,
    "software_vulkan": bool(adapter and "llvmpipe" in adapter.lower()),
    "visual_parity_verdict": False,
    "city_counts": city_match.groups() if city_match else None,
    "minimap_counts": minimap_match.groups() if minimap_match else None,
    "capture_stats": stats,
    "png_sha256": png_sha,
    "png": f"{name}.png",
    "log": f"logs/{name}.log",
    "log_local_only": True,
}
print(json.dumps(row, sort_keys=True))
PY
}

capture hero_edge hero_edge control \
  "Hero-edge control. Inside the authored playable block; must not be redesigned."
capture near_generated_block near_generated_block failure_pattern_A_proxy \
  "v0.2.6 field pose used as a proxy for screenshot A's broad foreground / blank plinth pattern; not the user's exact view."
capture non_adjacent_wan_chai non_adjacent_wan_chai failure_pattern_B_proxy \
  "v0.2.6 field pose used as a proxy for screenshot B's unarticulated walls / mapped corridor pattern; not the user's exact view."
capture wan_chai_plan_example non_adjacent_wan_chai plan_example_pose \
  "Same camera as non_adjacent_wan_chai; the plan section 3 example pose, captured separately so the command is reproducible."

python3 - "$OUT" <<'PY'
import json, sys
from pathlib import Path
out = Path(sys.argv[1])
rows = [json.loads(line) for line in (out / ".pose_rows.jsonl").read_text().splitlines() if line.strip()]
manifest = {
    "schema": "gtcsa/v027-baseline-poses/1",
    "baseline_tag": "v0.2.6",
    "baseline_commit": "643e01cd64eb617bfa7691e84f5e08596c2b82d5",
    "pose_source": "tools/v026_poses.txt",
    "render_note": "Software Vulkan (lavapipe/llvmpipe) has no visual-parity authority; run the same manifest on a real GPU for release evidence.",
    "poses": rows,
}
(out / "pose_manifest.json").write_text(json.dumps(manifest, indent=2, sort_keys=True) + "\n", encoding="utf-8")
(out / ".pose_rows.jsonl").unlink()
print(f"wrote {out / 'pose_manifest.json'} ({len(rows)} poses)")
PY
