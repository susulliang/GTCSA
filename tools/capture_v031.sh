#!/usr/bin/env bash
# v0.3.1 WS-P3E: fixed-pose hero capture harness for the visual gate.
#
# Runs the release binary on the Chongqing CBD map for a fixed list of hero
# poses and writes `captures/v031/<name>.png` plus a per-shot log under
# `captures/v031/logs/` and `captures/v031/capture_manifest.json`.
#
# Every CLI flag used here is verified against the real parser:
#   crates/GTCSA/src/app/boot.rs          (--screenshot, --screenshot-size,
#       --warmup, --pass-costs, --quality, --tod, --weather, --cam-pos,
#       --look-at, --no-hud, --exposure-lock, --ssr/--no-ssr, --planar/
#       --no-planar, --taa/--no-taa, --decals/--no-decals, --map is consumed
#       by city_chunks/geography_cq/mod.rs::requested_map)
#
# The script never runs on a headless/GPU-less host for evidence: run it on the
# machine with the real GPU. A software Vulkan (lavapipe) run is only useful as
# a geometry/material smoke check, not as a visual-parity verdict.
#
# Usage (Git Bash / macOS / Linux):
#   tools/capture_v031.sh [--bin PATH] [--out-dir DIR] [--only NAME[,NAME...]]
#                         [--size WxH] [--warmup N] [--quality PRESET]
#                         [--exposure-lock EV|auto] [--list]
#
# Exit codes: 0 = every requested frame exists and is non-empty,
#             1 = at least one requested frame is missing/empty,
#             2 = usage / setup error.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
BIN="${GTCSA_BIN:-$ROOT/target/release/GTCSA}"
if [ ! -x "$BIN" ] && [ -x "$BIN.exe" ]; then
  BIN="$BIN.exe"
fi
OUT="$ROOT/captures/v031"
ONLY=""
SIZE="1920x1080"
WARMUP=60
QUALITY="standard"
EXPOSURE_LOCK="1.0"
TOD_DEFAULT="17.8"
LIST_ONLY=0

while [ $# -gt 0 ]; do
  case "$1" in
    --bin) BIN=$2; shift 2 ;;
    --out-dir) OUT=$2; shift 2 ;;
    --only) ONLY=$2; shift 2 ;;
    --size) SIZE=$2; shift 2 ;;
    --warmup) WARMUP=$2; shift 2 ;;
    --quality) QUALITY=$2; shift 2 ;;
    --exposure-lock) EXPOSURE_LOCK=$2; shift 2 ;;
    --list) LIST_ONLY=1; shift 1 ;;
    -h|--help)
      sed -n '2,32p' "$0"
      exit 0
      ;;
    *) echo "capture_v031: unknown argument: $1" >&2; exit 2 ;;
  esac
done

case "$SIZE" in
  *x*|*X*) ;;
  *) echo "capture_v031: --size must be WxH (got '$SIZE')" >&2; exit 2 ;;
esac
case "$WARMUP" in
  ''|*[!0-9]*) echo "capture_v031: --warmup must be a non-negative integer" >&2; exit 2 ;;
esac

# --- Pose table -------------------------------------------------------------
# Each entry: name | note | extra args (beyond the common base args).
# Poses are anchored to committed landmark coordinates:
#   monument (352.8, 696.7), Apple Store (320.0, 668.0),
#   GUCCI / Eagle Fortune frontage (412.0, 688.0),
#   taxi slot Zourong NE (378.5, 676.0), Minquan SE apron (387.5, 712.5),
#   Rolex/Gucci mall lobby (368.0, 758.0),
#   Line 1 Jiefangbei platform centre (434.8, 689.2) @ y 61.0.
# Poses are look-dev starting points; tune a single shot with --only and rerun.
POSES=$(cat <<'EOF'
plaza_wide|plaza wide from the south-east paving across the tree rows to the monument|--cam-pos 398.0,84.0,738.0 --look-at 330.0,86.0,700.0
monument_close|monument close elevation with dome and spike|--cam-pos 376.0,88.0,730.0 --look-at 352.8,100.0,696.7
gucci_street|GUCCI / Golden Eagle storefront from the plaza side|--cam-pos 379.0,83.2,693.5 --look-at 412.0,90.0,688.0
minquan_corridor|Minquan Rd corridor looking north toward the plaza|--cam-pos 402.0,83.4,724.0 --look-at 398.0,88.0,688.0
street_signals|street signals and streetlights at the Minquan/Zourong corner|--cam-pos 386.0,83.2,722.0 --look-at 398.0,88.0,700.0
apple_store|Apple Store glass cylinder and stepped platform|--cam-pos 309.0,82.7,679.5 --look-at 320.0,86.5,668.0
taxi_hero|parked Tokyo taxi hero on Zourong Rd NE|--cam-pos 364.0,83.2,690.0 --look-at 378.5,82.6,676.0
mall_interior|Rolex/Gucci podium mall lobby interior|--cam-pos 363.7,82.9,740.6 --look-at 368.0,84.5,758.0
subway_platform|Line 1 Jiefangbei island platform|--cam-pos 427.16,62.67,695.63 --look-at 451.71,62.42,675.11
skyline_sunset|plaza south edge looking north across the towers at sunset|--cam-pos 352.0,98.0,800.0 --look-at 420.0,170.0,520.0
rain_street|rain (Monsoon) variant of the Minquan corridor|--weather rain --cam-pos 402.0,83.4,724.0 --look-at 398.0,88.0,688.0
night_plaza|night variant (tod 21.5) of the plaza wide pose|--tod 21.5 --cam-pos 398.0,84.0,738.0 --look-at 330.0,86.0,700.0
gucci_taa_on|optional TAA-on comparison for gucci_street (compare with gucci_street)|--taa --cam-pos 379.0,83.2,693.5 --look-at 412.0,90.0,688.0
minquan_ssr_off|SSR-off / planar-off comparison baseline for minquan_corridor|--no-ssr --no-planar --cam-pos 402.0,83.4,724.0 --look-at 398.0,88.0,688.0
minquan_ssr_on|SSR-on / planar-on comparison for minquan_corridor|--ssr --planar --cam-pos 402.0,83.4,724.0 --look-at 398.0,88.0,688.0
EOF
)

if [ "$LIST_ONLY" -eq 1 ]; then
  printf '%s\n' "$POSES" | while IFS='|' read -r name note _args; do
    [ -n "$name" ] && printf '%-20s %s\n' "$name" "$note"
  done
  exit 0
fi

if [ ! -x "$BIN" ]; then
  echo "capture_v031: missing executable: $BIN" >&2
  echo "capture_v031: build it with: cargo build --release -p GTCSA --bin GTCSA" >&2
  exit 2
fi

mkdir -p "$OUT/logs"

# `--only` accepts one name or a comma-separated list.
wants() {
  [ -z "$ONLY" ] && return 0
  local name=$1 item
  local IFS=','
  for item in $ONLY; do
    [ "$item" = "$name" ] && return 0
  done
  return 1
}

TIMEOUT_CMD=""
if command -v timeout >/dev/null 2>&1; then
  TIMEOUT_CMD="timeout 420"
fi

CAPTURED=0
FAILED=0
SKIPPED=0
ROWS=""

while IFS='|' read -r name note extra; do
  [ -z "$name" ] && continue
  if ! wants "$name"; then
    SKIPPED=$((SKIPPED + 1))
    continue
  fi
  png="$OUT/$name.png"
  log="$OUT/logs/$name.log"
  rm -f "$png"

  args=(
    --map chongqing_cbd
    --quality "$QUALITY"
    --screenshot "$png"
    --screenshot-size "$SIZE"
    --warmup "$WARMUP"
    --tod "$TOD_DEFAULT"
    --weather clear
    --no-hud
    --pass-costs
  )
  if [ "$EXPOSURE_LOCK" != "auto" ]; then
    args+=(--exposure-lock "$EXPOSURE_LOCK")
  fi
  # shellcheck disable=SC2206
  args+=($extra)

  echo "capture_v031: $name  ($note)"
  status=0
  if [ -n "$TIMEOUT_CMD" ]; then
    # shellcheck disable=SC2086
    $TIMEOUT_CMD "$BIN" "${args[@]}" >"$log" 2>&1 || status=$?
  else
    "$BIN" "${args[@]}" >"$log" 2>&1 || status=$?
  fi

  if [ "$status" -ne 0 ] || [ ! -s "$png" ]; then
    FAILED=$((FAILED + 1))
    echo "capture_v031: FAIL $name (exit=$status, output=$( [ -s "$png" ] && echo present || echo missing ), log=$log)" >&2
    ROWS="$ROWS$name|FAIL|$status|$SIZE|${args[*]}|$note
"
  else
    CAPTURED=$((CAPTURED + 1))
    bytes=$(wc -c < "$png" | tr -d ' ')
    echo "capture_v031: ok   $name  ${bytes} bytes"
    ROWS="$ROWS$name|OK|$status|$SIZE|${args[*]}|$note
"
  fi
done <<EOF
$POSES
EOF

# --- Manifest (optional: needs a Python interpreter for JSON + SHA-256) -----
PY=""
if command -v py >/dev/null 2>&1; then
  PY="py -3"
elif command -v python3 >/dev/null 2>&1; then
  PY="python3"
fi
if [ -n "$PY" ] && [ "$CAPTURED" -gt 0 ]; then
  # shellcheck disable=SC2086
  $PY - "$OUT" "$BIN" "$QUALITY" "$WARMUP" "$SIZE" "$TOD_DEFAULT" "$EXPOSURE_LOCK" <<PYEOF || true
import hashlib, json, os, sys
out, bin_path, quality, warmup, size, tod, exposure = sys.argv[1:8]
rows = []
for line in """$ROWS""".splitlines():
    if not line.strip():
        continue
    name, status, code, size_s, args_s, note = line.split("|", 5)
    png = os.path.join(out, name + ".png")
    entry = {
        "name": name,
        "status": status,
        "exit_code": int(code),
        "note": note,
        "args": args_s,
        "resolution": size_s,
        "quality": quality,
        "warmup": int(warmup),
        "default_tod": float(tod),
        "exposure_lock": None if exposure == "auto" else float(exposure),
        "file": os.path.basename(png),
        "log": "logs/" + name + ".log",
    }
    if status == "OK" and os.path.isfile(png):
        with open(png, "rb") as fh:
            entry["sha256"] = hashlib.sha256(fh.read()).hexdigest()
        entry["bytes"] = os.path.getsize(png)
    rows.append(entry)
manifest = {
    "schema": "gtcsa/v031-hero-captures/1",
    "binary": bin_path,
    "captures": rows,
}
with open(os.path.join(out, "capture_manifest.json"), "w", encoding="utf-8") as fh:
    json.dump(manifest, fh, indent=2)
    fh.write("\n")
print("capture_v031: wrote", os.path.join(out, "capture_manifest.json"), f"({len(rows)} entries)")
PYEOF
fi

echo "capture_v031: summary: captured=$CAPTURED failed=$FAILED skipped=$SKIPPED out=$OUT"
if [ "$FAILED" -ne 0 ]; then
  echo "capture_v031: FAIL — $FAILED requested capture(s) missing; inspect logs under $OUT/logs" >&2
  exit 1
fi
echo "capture_v031: PASS — all requested frames present"
exit 0
