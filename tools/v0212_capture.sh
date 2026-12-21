#!/usr/bin/env bash
# v0.2.12 Q capture runner: the "before/after" side of every street-overhaul comparison.
#
# Captures a fixed pose manifest (tools/v0212_poses.json) at fixed resolutions with
# pinned time-of-day and weather, records the SHA-256 of every frame, and records the
# per-pose cost numbers (frame ms, triangles, draw calls). The same command must be
# usable before and after a wave: `--route cbd-gold --tag before` then
# `--route cbd-gold --tag after` into the same output root.
#
# This runner only reads game code and the committed data; it never edits either.
# On a host without a GPU it re-enters under Xvfb and uses Mesa lavapipe, which
# makes every frame software-raster evidence: layout and geometry presence, not
# real-GPU shading or frame time.
#
# Usage:
#   tools/v0212_capture.sh --route cbd-gold --tag before
#   tools/v0212_capture.sh --route cbd-gold --tag after --out DIR --resolution both
#   tools/v0212_capture.sh --list                       # print the route's poses
#   tools/v0212_capture.sh --route cbd-gold --tag before --only 01_monument_chaotianmen
#
# Options:
#   --route NAME        pose route in tools/v0212_poses.json (default cbd-gold)
#   --tag before|after  output subdirectory name (default before)
#   --out DIR           output root (default captures/v0212)
#   --bin PATH          binary (default target/release/GTCSA)
#   --resolution both|1280x720|1920x1080   (default both)
#   --tod H             override every pose's hour
#   --weather W         override every pose's weather: clear | snow | rain
#   --warmup N          warm-up frames before the capture (default 40)
#   --quality Q         performance | standard | ultra (default standard)
#   --only NAME         capture just one pose (comma separated names allowed)
#   --no-controls       skip the night/wet control poses
#   --costs 0|1         run the timed cost pass after the frames (default 1)
#   --cost-secs N       wall-clock budget per cost run (default 90)
#   --cost-runs N       repeats per pose for the cost pass (default 3, as plan section 9)
#   --gpu-costs 0|1     also capture one --pass-costs frame per pose for the per-pass GPU
#                       numbers (default 1). Those frames are NOT in frames.sha256: enabling
#                       timestamp queries makes the pixels unpinned, so they are kept apart.
#   --skip-existing     reuse a pose/resolution frame whose PNG and log already exist, so a
#                       cost pass can be re-run without re-shooting (hashes are recomputed).
#   --list              print the route's poses and exit
#
# Outputs under OUT/<tag>/:
#   *.png, logs/*.log, frames.sha256, pose_manifest.json, costs.json, manifest.json,
#   poses_source.json (the exact pose document used)
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
BIN="${GTCSA_BIN:-$ROOT/target/release/GTCSA}"
POSES_DOC="$ROOT/tools/v0212_poses.json"
ROUTE="cbd-gold"
TAG="before"
OUT_ROOT="$ROOT/captures/v0212"
RESOLUTION="both"
TOD_OVERRIDE=""
WEATHER_OVERRIDE=""
WARMUP=40
QUALITY="standard"
ONLY=""
CONTROLS=1
COSTS=1
COST_SECS=100
COST_RUNS=3
GPU_COSTS=1
SKIP_EXISTING=0
LIST=0

while [ $# -gt 0 ]; do
  case "$1" in
    --route) ROUTE=$2; shift 2 ;;
    --tag) TAG=$2; shift 2 ;;
    --out) OUT_ROOT=$2; shift 2 ;;
    --bin) BIN=$2; shift 2 ;;
    --resolution) RESOLUTION=$2; shift 2 ;;
    --tod) TOD_OVERRIDE=$2; shift 2 ;;
    --weather) WEATHER_OVERRIDE=$2; shift 2 ;;
    --warmup) WARMUP=$2; shift 2 ;;
    --quality) QUALITY=$2; shift 2 ;;
    --only) ONLY=$2; shift 2 ;;
    --no-controls) CONTROLS=0; shift ;;
    --costs) COSTS=$2; shift 2 ;;
    --cost-secs) COST_SECS=$2; shift 2 ;;
    --cost-runs) COST_RUNS=$2; shift 2 ;;
    --gpu-costs) GPU_COSTS=$2; shift 2 ;;
    --skip-existing) SKIP_EXISTING=1; shift ;;
    --list) LIST=1; shift ;;
    *) echo "v0212_capture: unknown argument: $1" >&2; exit 2 ;;
  esac
done

case "$RESOLUTION" in
  both) RES_LIST=("1280x720" "1920x1080") ;;
  1280x720|1920x1080) RES_LIST=("$RESOLUTION") ;;
  *) echo "v0212_capture: --resolution must be both | 1280x720 | 1920x1080" >&2; exit 2 ;;
esac

# Resolve the pose list first: a route typo must fail before any window work.
POSE_TSV=$(python3 - "$POSES_DOC" "$ROUTE" "$ONLY" "$CONTROLS" <<'PY'
import json, sys
doc_path, route, only, controls = sys.argv[1:5]
doc = json.load(open(doc_path, encoding="utf-8"))
routes = doc.get("routes", {})
if route not in routes:
    print(f"v0212_capture: unknown route '{route}'; known: {sorted(routes)}", file=sys.stderr)
    raise SystemExit(2)
entry = routes[route]
wanted = {name.strip() for name in only.split(",") if name.strip()}

def row(pose, kind, default_res):
    name = pose["name"]
    cam = ",".join(f"{v:g}" for v in pose["cam_pos"])
    look = ",".join(f"{v:g}" for v in pose["look_at"])
    res = ",".join(pose.get("resolutions", default_res))
    return "\t".join([
        name, kind, cam, look, f"{pose.get('tod', 13.5):g}",
        pose.get("weather", "clear"), res, pose.get("role", kind),
    ])

for pose in entry.get("poses", []):
    if wanted and pose["name"] not in wanted:
        continue
    print(row(pose, "gold", ["1280x720", "1920x1080"]))
if controls == "1":
    by_name = {pose["name"]: pose for pose in entry.get("poses", [])}
    for control in entry.get("controls", []):
        if wanted and control["name"] not in wanted:
            continue
        base = dict(by_name[control["copies"]])
        base.update({k: v for k, v in control.items() if k != "copies"})
        base["name"] = control["name"]
        print(row(base, "control", ["1280x720"]))
PY
) || exit 2

if [ "$LIST" = "1" ]; then
  printf 'route %s (%s)\n' "$ROUTE" "$RESOLUTION"
  printf '%s\n' "$POSE_TSV" | while IFS=$'\t' read -r name kind cam look tod weather res role; do
    printf '  %-34s %-8s tod=%-5s %-6s cam=%s look=%s res=%s\n' \
      "$name" "$kind" "$tod" "$weather" "$cam" "$look" "$res"
  done
  exit 0
fi

# A display is required (winit needs a window even for --screenshot). Re-enter
# under Xvfb when the host has none, the same way the v0.2.8 captures do.
if [ -z "${DISPLAY:-}" ] && [ -z "${WAYLAND_DISPLAY:-}" ] && [ -z "${GTCSA_V0212_XVFB:-}" ]; then
  if command -v xvfb-run >/dev/null 2>&1; then
    echo "v0212_capture: no display; re-running under xvfb-run"
    re_args=(--route "$ROUTE" --tag "$TAG" --out "$OUT_ROOT" --bin "$BIN"
             --resolution "$RESOLUTION" --warmup "$WARMUP" --quality "$QUALITY"
             --costs "$COSTS" --cost-secs "$COST_SECS" --cost-runs "$COST_RUNS"
             --gpu-costs "$GPU_COSTS")
    [ -n "$TOD_OVERRIDE" ] && re_args+=(--tod "$TOD_OVERRIDE")
    [ -n "$WEATHER_OVERRIDE" ] && re_args+=(--weather "$WEATHER_OVERRIDE")
    [ -n "$ONLY" ] && re_args+=(--only "$ONLY")
    [ "$CONTROLS" = "1" ] || re_args+=(--no-controls)
    [ "$SKIP_EXISTING" = "1" ] && re_args+=(--skip-existing)
    exec env GTCSA_V0212_XVFB=1 xvfb-run -a --server-args="-screen 0 1920x1080x24" \
      "$0" "${re_args[@]}"
  fi
  echo "v0212_capture: SKIP - no display and no xvfb-run" >&2
  exit 2
fi

if [ ! -x "$BIN" ]; then
  echo "v0212_capture: missing binary: $BIN" >&2
  echo "build it with: cargo build --locked --release -p GTCSA --bin GTCSA" >&2
  exit 2
fi

# Prefer the software Vulkan ICD when the host has no real GPU, but never
# override an ICD the caller pinned.
if [ -z "${VK_ICD_FILENAMES:-}" ]; then
  for icd in /usr/share/vulkan/icd.d/lvp_icd.json /usr/share/vulkan/icd.d/lvp_icd.*.json; do
    [ -f "$icd" ] && export VK_ICD_FILENAMES="$icd" && break
  done
fi

OUT="$OUT_ROOT/$TAG"
mkdir -p "$OUT/logs" "$OUT/cost-logs"
SHAS="$OUT/frames.sha256"
: > "$SHAS"
ROWS="$OUT/.frame_rows.jsonl"
: > "$ROWS"
cp "$POSES_DOC" "$OUT/poses_source.json"

COMMIT=$(git -C "$ROOT" rev-parse HEAD 2>/dev/null || echo unknown)
BIN_SHA=$(sha256sum "$BIN" | cut -d' ' -f1)

capture_frame() {
  local name=$1 cam=$2 look=$3 tod=$4 weather=$5 w=$6 h=$7 kind=$8 role=$9
  local stem="${name}_${w}x${h}"
  local png="$OUT/${stem}.png" log="$OUT/logs/${stem}.log"
  local -a args=(
    --map chongqing_cbd --quality "$QUALITY"
    --screenshot "$png" --screenshot-size "${w}x${h}"
    --warmup "$WARMUP" --tod "$tod" --weather "$weather"
    --cam-pos "$cam" --look-at "$look"
  )
  echo "v0212_capture: [$kind] $stem tod=$tod $weather"
  if [ "$SKIP_EXISTING" = "1" ] && [ -s "$png" ] && [ -s "$log" ]; then
    echo "v0212_capture: [reuse] $stem (frame and log already present)"
  else
    timeout 420 "$BIN" "${args[@]}" >"$log" 2>&1 || true
  fi
  if [ ! -s "$png" ]; then
    echo "v0212_capture: $name produced no frame at ${w}x${h} (see $log)" >&2
    return 1
  fi
  local sha bytes
  sha=$(sha256sum "$png" | cut -d' ' -f1)
  bytes=$(stat -c %s "$png")
  printf '%s  %s.png\n' "$sha" "$stem" >> "$SHAS"
  python3 - "$ROWS" "$name" "$stem" "$kind" "$role" "$cam" "$look" "$tod" "$weather" \
    "$w" "$h" "$png" "$log" "$sha" "$bytes" "$WARMUP" "$QUALITY" <<'PY'
import hashlib, json, re, sys
from pathlib import Path

(rows_path, name, stem, kind, role, cam, look, tod, weather, w, h,
 png, log, sha, size, warmup, quality) = sys.argv[1:18]
text = Path(log).read_text(encoding="utf-8", errors="replace")

def grab(pattern, default=None):
    m = re.search(pattern, text, re.MULTILINE)
    return m.group(1) if m else default

row = {
    "name": name,
    "kind": kind,
    "role": role,
    "cam_pos": [float(v) for v in cam.split(",")],
    "look_at": [float(v) for v in look.split(",")],
    "tod_hour": float(tod),
    "weather": weather,
    "quality": quality,
    "resolution": [int(w), int(h)],
    "warmup_frames": int(warmup),
    "png": f"{stem}.png",
    "png_sha256": sha,
    "png_bytes": int(size),
    "log": f"logs/{stem}.log",
    "capture_cam": grab(r"\[capture-cam\] ([^\n]+)"),
    "capture_stats": grab(r"\[capture-stats\] ([^\n]+)"),
    "capture_perf": grab(r"\[capture-perf\] ([^\n]+)"),
    "capture_budget": grab(r"\[capture-budget\] ([^\n]+)"),
    "capture_look": grab(r"\[capture-look\] ([^\n]+)"),
    "renderer_adapter": grab(r"\[render\] adapter: ([^\n]+)"),
    "city_streets": grab(r"\[city\] cq streets ([^\n]+)"),
    "city_wall": grab(r"\[cq-wall\] ([^\n]+)"),
    "minimap": grab(r"\[minimap\] ([^\n]+)"),
    "software_raster": bool(re.search(r"llvmpipe|lavapipe|swiftshader|software", text, re.I)),
    "visual_parity_verdict": False,
}
with open(rows_path, "a", encoding="utf-8") as handle:
    handle.write(json.dumps(row, sort_keys=True) + "\n")
PY
}

cost_run() {
  local name=$1 cam=$2 look=$3 tod=$4 weather=$5 w=$6 h=$7 run=$8
  local log="$OUT/cost-logs/${name}_${w}x${h}.r${run}.log"
  local -a args=(
    --map chongqing_cbd --quality "$QUALITY" --stats --perf
    --screenshot-size "${w}x${h}" --tod "$tod" --weather "$weather"
    --cam-pos "$cam" --look-at "$look"
  )
  timeout "$COST_SECS" "$BIN" "${args[@]}" >"$log" 2>&1 || true
  python3 - "$log" "$OUT/cost_rows.jsonl" "$name" "$run" "$w" "$h" "$tod" "$weather" <<'PY'
import json, re, sys
from pathlib import Path

log, rows_path, name, run, w, h, tod, weather = sys.argv[1:9]
text = Path(log).read_text(encoding="utf-8", errors="replace")
stats = re.findall(r"^\[stats\] ([0-9.]+) ms/frame \(([0-9.]+) fps\) draws=(\d+) visible=(\d+) quality=(\S+)", text, re.MULTILINE)
perf = re.findall(r"^\[perf\] frames=(\d+) window=(\d+) mean=([0-9.]+) p50=([0-9.]+) p95=([0-9.]+) p99=([0-9.]+) max=([0-9.]+)", text, re.MULTILINE)
costs = re.findall(r"^\[pass-costs\] ([^\n]+)", text, re.MULTILINE)
row = {
    "pose": name,
    "run": int(run),
    "resolution": [int(w), int(h)],
    "tod_hour": float(tod),
    "weather": weather,
    "stats_samples": [
        {"ms": float(m), "fps": float(f), "draws": int(d), "visible": int(v), "quality": q}
        for m, f, d, v, q in stats
    ],
    "perf": ({"frames": int(perf[-1][0]), "window": int(perf[-1][1]), "mean_ms": float(perf[-1][2]),
              "p50_ms": float(perf[-1][3]), "p95_ms": float(perf[-1][4]), "p99_ms": float(perf[-1][5]),
              "max_ms": float(perf[-1][6])} if perf else None),
    "pass_costs": costs[-1] if costs else None,
    "log": str(Path(log).name),
}
with open(rows_path, "a", encoding="utf-8") as handle:
    handle.write(json.dumps(row, sort_keys=True) + "\n")
PY
}

captured=0
failed=0
# Per-pass GPU cost: one capture frame with timestamp queries on. Kept out of
# frames.sha256 on purpose, because enabling queries makes the pixels unpinned.
gpu_capture() {
  local name=$1 cam=$2 look=$3 tod=$4 weather=$5 w=$6 h=$7
  local stem="${name}_${w}x${h}"
  local png="$OUT/gpu/${stem}.png" log="$OUT/gpu-logs/${stem}.log"
  echo "v0212_capture: [gpu-cost] $stem"
  timeout 420 "$BIN" --map chongqing_cbd --quality "$QUALITY" \
    --screenshot "$png" --screenshot-size "${w}x${h}" --warmup "$WARMUP" \
    --tod "$tod" --weather "$weather" --cam-pos "$cam" --look-at "$look" \
    --pass-costs >"$log" 2>&1 || true
  python3 - "$log" "$OUT/gpu_costs.jsonl" "$name" "$stem" "$w" "$h" <<'PY'
import json, re, sys
from pathlib import Path

log, rows_path, name, stem, w, h = sys.argv[1:7]
text = Path(log).read_text(encoding="utf-8", errors="replace")

def grab(pattern):
    m = re.search(pattern, text, re.MULTILINE)
    return m.group(1) if m else None

row = {
    "pose": name,
    "stem": stem,
    "resolution": [int(w), int(h)],
    "pass_costs": grab(r"\[pass-costs\] ([^\n]+)"),
    "capture_perf": grab(r"\[capture-perf\] ([^\n]+)"),
    "capture_stats": grab(r"\[capture-stats\] ([^\n]+)"),
    "timestamps_enabled": "pass timestamps enabled" in text,
    "log": "gpu-logs/" + Path(log).name,
}
with open(rows_path, "a", encoding="utf-8") as handle:
    handle.write(json.dumps(row, sort_keys=True) + "\n")
PY
}

while IFS=$'\t' read -r name kind cam look tod weather allowed_res role; do  [ -n "$TOD_OVERRIDE" ] && tod="$TOD_OVERRIDE"
  [ -n "$WEATHER_OVERRIDE" ] && weather="$WEATHER_OVERRIDE"
  IFS=',' read -r -a pose_res <<< "$allowed_res"
  for res in "${RES_LIST[@]}"; do
    skip=1
    for allowed in "${pose_res[@]}"; do [ "$allowed" = "$res" ] && skip=0; done
    [ "$skip" = "1" ] && continue
    w=${res%x*}; h=${res#*x}
    if capture_frame "$name" "$cam" "$look" "$tod" "$weather" "$w" "$h" "$kind" "$role"; then
      captured=$((captured + 1))
    else
      failed=$((failed + 1))
    fi
  done
done <<< "$POSE_TSV"

if [ "$COSTS" = "1" ] && [ "$captured" -gt 0 ]; then
  : > "$OUT/cost_rows.jsonl"
  while IFS=$'\t' read -r name kind cam look tod weather allowed_res role; do
    [ "$kind" = "gold" ] || continue
    [ -n "$TOD_OVERRIDE" ] && tod="$TOD_OVERRIDE"
    [ -n "$WEATHER_OVERRIDE" ] && weather="$WEATHER_OVERRIDE"
    # The cost pass runs once per pose at the smaller pinned resolution so the
    # three repeats stay inside a software-raster budget.
    for run in $(seq 1 "$COST_RUNS"); do
      echo "v0212_capture: [cost] $name run $run/${COST_RUNS} (${COST_SECS}s cap)"
      cost_run "$name" "$cam" "$look" "$tod" "$weather" 1280 720 "$run"
    done
  done <<< "$POSE_TSV"
fi

if [ "$GPU_COSTS" = "1" ] && [ "$captured" -gt 0 ] && [ "$COSTS" = "1" ]; then
  mkdir -p "$OUT/gpu" "$OUT/gpu-logs"
  : > "$OUT/gpu_costs.jsonl"
  while IFS=$'\t' read -r name kind cam look tod weather allowed_res role; do
    [ "$kind" = "gold" ] || continue
    [ -n "$TOD_OVERRIDE" ] && tod="$TOD_OVERRIDE"
    [ -n "$WEATHER_OVERRIDE" ] && weather="$WEATHER_OVERRIDE"
    gpu_capture "$name" "$cam" "$look" "$tod" "$weather" 1280 720
  done <<< "$POSE_TSV"
fi

python3 - "$OUT" "$ROUTE" "$TAG" "$COMMIT" "$BIN_SHA" "$BIN" "$QUALITY" \
  "$WARMUP" "$RESOLUTION" "$COSTS" "$COST_SECS" "$COST_RUNS" "${VK_ICD_FILENAMES:-}" \
  "${DISPLAY:-}" "$captured" "$failed" <<'PY'
import hashlib, json, sys
from pathlib import Path

(out, route, tag, commit, bin_sha, binary, quality, warmup, resolution,
 costs, cost_secs, cost_runs, icd, display, captured, failed) = sys.argv[1:17]
out = Path(out)
rows = [json.loads(line) for line in (out / ".frame_rows.jsonl").read_text().splitlines() if line.strip()]
adapter = next((row.get("renderer_adapter") for row in rows if row.get("renderer_adapter")), None)
cost_rows = []
cost_path = out / "cost_rows.jsonl"
if cost_path.exists():
    cost_rows = [json.loads(line) for line in cost_path.read_text().splitlines() if line.strip()]
gpu_rows = []
gpu_path = out / "gpu_costs.jsonl"
if gpu_path.exists():
    gpu_rows = [json.loads(line) for line in gpu_path.read_text().splitlines() if line.strip()]

def summarise(pose_rows):
    samples = [s for row in pose_rows for s in row.get("stats_samples", [])]
    perfs = [row["perf"] for row in pose_rows if row.get("perf")]
    out = {"runs": len(pose_rows), "stats_samples": len(samples)}
    if samples:
        ms = sorted(s["ms"] for s in samples)
        out["median_ms"] = round(ms[len(ms) // 2], 3)
        out["max_ms"] = round(ms[-1], 3)
        out["last_draws"] = samples[-1]["draws"]
        out["last_visible_draws"] = samples[-1]["visible"]
    if perfs:
        best = perfs[-1]
        out["perf_p50_ms"] = best["p50_ms"]
        out["perf_p95_ms"] = best["p95_ms"]
        out["perf_frames"] = best["frames"]
    return out

costs_by_pose = {}
for row in cost_rows:
    costs_by_pose.setdefault(row["pose"], []).append(row)
cost_summary = {pose: summarise(rows_) for pose, rows_ in sorted(costs_by_pose.items())}

manifest = {
    "schema": "gtcsa/v0212-captures/1",
    "route": route,
    "tag": tag,
    "commit": commit,
    "map": "chongqing_cbd",
    "quality": quality,
    "warmup_frames": int(warmup),
    "resolution_request": resolution,
    "frames_captured": int(captured),
    "frames_failed": int(failed),
    "binary": binary,
    "binary_sha256": bin_sha,
    "renderer_adapter": adapter.strip() if adapter else None,
    "vk_icd_filenames": icd or None,
    "display": display or None,
    "costs_enabled": costs == "1",
    "cost_wall_clock_cap_s": int(cost_secs),
    "cost_runs_per_pose": int(cost_runs),
    "evidence_class": "software-raster (lavapipe/llvmpipe under Xvfb) when renderer_adapter names llvmpipe; otherwise the adapter line records the real GPU. Software frames prove layout and geometry presence, never visual parity or frame time on target hardware.",
    "hashes_file": "frames.sha256",
    "frames": rows,
    "cost_summary": cost_summary,
    "gpu_cost_frames": gpu_rows,
}
outs = {
    "manifest.json": manifest,
    "pose_manifest.json": {
        "schema": "gtcsa/v0212-pose-manifest/1",
        "route": route,
        "tag": tag,
        "commit": commit,
        "source": "tools/v0212_poses.json",
        "poses": [
            {k: row[k] for k in ("name", "kind", "role", "cam_pos", "look_at", "tod_hour",
                                 "weather", "quality", "resolution", "png", "png_sha256")}
            for row in rows
        ],
    },
    "costs.json": {
        "schema": "gtcsa/v0212-costs/1",
        "route": route,
        "tag": tag,
        "commit": commit,
        "note": "Wall-clock frame time under the adapter in manifest.json, three repeats per pose, capped at cost_wall_clock_cap_s; each report covers 120 frames because the binary prints [stats]/[perf] on a 120-frame cadence. gpu_pass_costs holds one extra --pass-costs capture per pose; those frames are excluded from frames.sha256 because timestamp queries make the pixels unpinned. Draw and triangle counts come from the in-process [capture-perf]/[capture-stats] lines.",
        "summary": cost_summary,
        "runs": cost_rows,
        "gpu_pass_costs": gpu_rows,
    },
}
for name, payload in outs.items():
    (out / name).write_text(json.dumps(payload, indent=2, sort_keys=True) + "\n", encoding="utf-8")

print(f"v0212_capture: {captured} frame(s), {failed} failure(s) -> {out}")
print(f"v0212_capture: wrote manifest.json, pose_manifest.json, costs.json, frames.sha256")
PY

rm -f "$ROWS"
if [ "$failed" -gt 0 ]; then
  echo "v0212_capture: $failed frame(s) failed" >&2
  exit 1
fi
