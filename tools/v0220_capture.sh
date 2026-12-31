#!/usr/bin/env bash
# v0.2.20 AAA visual realism roadmap — locked-pose A/B capture harness (W0).
#
# Captures the five golden poses in tools/cq_v0220_poses.json at locked exposure
# and writes SHA-256 digests + pose metadata to capture_manifest.json so before
# and after images can be compared honestly (same exposure, FOV, weather, tod).
#
# Usage:
#   tools/v0220_capture.sh --out captures/v0220/before [--tag label]
#                          [--bin PATH] [--quality standard] [--warmup 60]
#                          [--size 1280x720] [--only POSE_ID]
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
BIN="${GTCSA_BIN:-$ROOT/target/release/GTCSA}"
OUT=""
QUALITY="standard"
WARMUP=60
SIZE="1280x720"
ONLY=""

while [ $# -gt 0 ]; do
  case "$1" in
    --bin) BIN=$2; shift 2 ;;
    --out) OUT=$2; shift 2 ;;
    --quality) QUALITY=$2; shift 2 ;;
    --warmup) WARMUP=$2; shift 2 ;;
    --size) SIZE=$2; shift 2 ;;
    --only) ONLY=$2; shift 2 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

if [ -z "$OUT" ]; then
  echo "usage: tools/v0220_capture.sh --out DIR [options]" >&2
  exit 2
fi

if [ ! -x "$BIN" ]; then
  echo "missing executable binary: $BIN" >&2
  echo "build it with: cargo build --release -p GTCSA --bin GTCSA" >&2
  exit 2
fi

mkdir -p "$OUT"
POSES_JSON="$ROOT/tools/cq_v0220_poses.json"

python3 - "$POSES_JSON" "$ONLY" <<'PY' | while IFS=$'\t' read -r ID CP LA TOD WEATHER; do
import json, sys
doc = json.load(open(sys.argv[1]))
only = sys.argv[2]
for p in doc["poses"]:
    if only and p["id"] != only:
        continue
    cp = ",".join(f"{v:g}" for v in p["cam_pos"])
    la = ",".join(f"{v:g}" for v in p["look_at"])
    print(f"{p['id']}\t{cp}\t{la}\t{p['tod']:g}\t{p['weather']}")
PY
  SHOT="$OUT/${ID}.png"
  echo "v0220_capture: $ID -> $SHOT"
  "$BIN" --gta --map chongqing_cbd --quality "$QUALITY" \
    --cam-pos "$CP" --look-at "$LA" --tod "$TOD" --weather "$WEATHER" \
    --exposure-lock 1.0 --warmup "$WARMUP" --no-hud \
    --screenshot-size "$SIZE" --pass-costs --screenshot "$SHOT"
done

python3 - "$OUT" "$BIN" "$QUALITY" "$WARMUP" "$SIZE" "$POSES_JSON" <<'PY'
import hashlib, json, os, sys
out, bin_path, quality, warmup, size, poses_path = sys.argv[1:7]
doc = json.load(open(poses_path))
entries = []
for p in doc["poses"]:
    shot = os.path.join(out, p["id"] + ".png")
    if not os.path.isfile(shot):
        continue
    digest = hashlib.sha256(open(shot, "rb").read()).hexdigest()
    entries.append({
        "id": p["id"],
        "file": os.path.basename(shot),
        "sha256": digest,
        "cam_pos": p["cam_pos"],
        "look_at": p["look_at"],
        "tod": p["tod"],
        "weather": p["weather"],
        "exposure_lock": 1.0,
        "quality": quality,
        "warmup": int(warmup),
        "size": size,
        "binary": bin_path,
    })
manifest = {"poses_file": os.path.relpath(poses_path), "captures": entries}
with open(os.path.join(out, "capture_manifest.json"), "w") as fh:
    json.dump(manifest, fh, indent=2)
print(f"v0220_capture: wrote {len(entries)} manifest entries")
PY
