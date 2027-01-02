#!/usr/bin/env bash
# v0.3.1 WS-P1B: reproducible TAA performance probe.
#
# Measures the GPU frame cost of the renderer with and without TAA and checks
# the hard gate from roadmaps/v0.3.1-visual-improvement-plan.md section 5.6:
#
#     TAA added cost <= 0.6 ms at 1080p on the Standard preset
#
# How it measures
# ---------------
# The renderer's existing `--pass-costs` flag (pass_timer.rs) enables GPU
# timestamp queries; combined with `--screenshot` the capture frame prints one
# line:
#
#     [pass-costs] shadow=.. world=.. volumetric=.. sun_shafts=.. viewmodel=..
#                  gtao_bloom=.. composite=.. grade=.. total=..
#
# The probe runs the same fixed pose N times with TAA off (baseline) and N times
# with TAA on, parses the `[pass-costs]` `total=` value (GPU milliseconds) from
# every run, and compares the means. If no `[pass-costs]` line is present it
# falls back to parsing `[perf] ... mean=` / `[stats] X ms/frame` lines.
#
# TAA toggle
# ----------
# TAA is wired by integrator I2. This script never invents CLI flags: the TAA
# toggle is auto-detected from the CLI parser source (crates/GTCSA/src), or
# passed explicitly with `--taa-arg "<real flag>"`. Every flag used for the TAA
# and baseline runs is verified against the CLI sources before a run.
#
# Usage (Windows Git Bash, macOS, Linux):
#   tools/perf_probe.sh [--bin PATH] [--runs N] [--warmup N] [--size 1920x1080]
#                       [--quality standard] [--gate 0.6] [--out DIR]
#                       [--taa-arg "--taa"] [--baseline-arg "--no-taa"]
#                       [--cam-pos X,Y,Z] [--look-at X,Y,Z] [--tod H]
#
# Exit codes: 0 = PASS, 1 = FAIL (gate exceeded), 2 = usage/setup error,
#             3 = TAA toggle not wired yet or measurement unavailable.

set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
BIN="${GTCSA_BIN:-$ROOT/target/release/GTCSA}"
if [ ! -x "$BIN" ] && [ -x "$ROOT/target/release/GTCSA.exe" ]; then
  BIN="$ROOT/target/release/GTCSA.exe"
fi
if [ ! -x "$BIN" ] && [ -x "$ROOT/target/debug/GTCSA.exe" ]; then
  BIN="$ROOT/target/debug/GTCSA.exe"
fi

RUNS=5
WARMUP=120
SIZE="1920x1080"
QUALITY="standard"
GATE="0.6"
OUT="$ROOT/target/perf_probe"
TAA_ARGS=""
BASELINE_ARGS=""
CAM_POS="352.8,82.7,722.0"
LOOK_AT="352.8,86.0,696.7"
TOD="17.8"
WEATHER="clear"

while [ $# -gt 0 ]; do
  case "$1" in
    --bin) BIN=$2; shift 2 ;;
    --runs) RUNS=$2; shift 2 ;;
    --warmup) WARMUP=$2; shift 2 ;;
    --size) SIZE=$2; shift 2 ;;
    --quality) QUALITY=$2; shift 2 ;;
    --gate) GATE=$2; shift 2 ;;
    --out) OUT=$2; shift 2 ;;
    --taa-arg) TAA_ARGS=$2; shift 2 ;;
    --baseline-arg) BASELINE_ARGS=$2; shift 2 ;;
    --cam-pos) CAM_POS=$2; shift 2 ;;
    --look-at) LOOK_AT=$2; shift 2 ;;
    --tod) TOD=$2; shift 2 ;;
    --weather) WEATHER=$2; shift 2 ;;
    -h|--help)
      sed -n '2,45p' "$0"
      exit 0
      ;;
    *) echo "perf_probe: unknown argument: $1" >&2; exit 2 ;;
  esac
done

case "$RUNS" in
  ''|*[!0-9]*) echo "perf_probe: --runs must be a positive integer" >&2; exit 2 ;;
esac
if [ "$RUNS" -lt 1 ]; then
  echo "perf_probe: --runs must be >= 1" >&2
  exit 2
fi
case "$WARMUP" in
  ''|*[!0-9]*) echo "perf_probe: --warmup must be a non-negative integer" >&2; exit 2 ;;
esac

if [ ! -x "$BIN" ]; then
  echo "perf_probe: missing executable: $BIN" >&2
  echo "build it with: cargo build --release -p GTCSA --bin GTCSA" >&2
  exit 2
fi

CLI_SRC="$ROOT/crates/GTCSA/src"

# A flag is real only if its literal appears in the CLI parsing source.
flag_is_real() {
  local flag=$1
  grep -R -q -F -- "\"$flag\"" "$CLI_SRC" 2>/dev/null
}

# Validate an extra-args string: every `--flag` token must exist in the CLI.
validate_extra_args() {
  local label=$1 extra=$2
  local token
  for token in $extra; do
    case "$token" in
      --*)
        if [ "$token" = "--" ]; then
          continue
        fi
        if ! flag_is_real "$token"; then
          echo "perf_probe: $label uses unknown CLI flag '$token' (not found in $CLI_SRC)." >&2
          echo "perf_probe: refusing to pass invented flags; check crates/GTCSA/src/app/boot.rs." >&2
          exit 2
        fi
        ;;
    esac
  done
}

validate_extra_args "--baseline-arg" "$BASELINE_ARGS"

if [ -z "$TAA_ARGS" ]; then
  # Auto-detect the toggle I2 wires. Only real flags from the CLI parser count.
  for candidate in --taa --taa-on --enable-taa; do
    if flag_is_real "$candidate"; then
      TAA_ARGS=$candidate
      break
    fi
  done
fi
if [ -z "$TAA_ARGS" ]; then
  echo "perf_probe: no TAA CLI toggle found in $CLI_SRC." >&2
  echo "perf_probe: TAA is not wired into the CLI yet (integrator I2 owns that patch)." >&2
  echo "perf_probe: once a real flag exists (e.g. --taa), rerun or pass --taa-arg \"--taa\"." >&2
  exit 3
fi
validate_extra_args "--taa-arg" "$TAA_ARGS"

echo "perf_probe: bin=$BIN"
echo "perf_probe: quality=$QUALITY size=$SIZE warmup=$WARMUP runs=$RUNS gate=${GATE}ms"
echo "perf_probe: pose cam-pos=$CAM_POS look-at=$LOOK_AT tod=$TOD weather=$WEATHER"
echo "perf_probe: baseline-args='${BASELINE_ARGS}' taa-args='${TAA_ARGS}'"

mkdir -p "$OUT"
rm -f "$OUT/base_totals.txt" "$OUT/taa_totals.txt" "$OUT/base_costs.txt" "$OUT/taa_costs.txt"

# Extract the pass-costs line's key=value fragment (without the prefix).
pass_cost_fragment() {
  awk '/^\[pass-costs\]/ { last = $0 } END {
    if (last == "") { exit 1 }
    sub(/^\[pass-costs\][ \t]*/, "", last)
    print last
  }' "$1"
}

# Extract the total GPU ms from a pass-costs line.
pass_cost_total() {
  awk '/^\[pass-costs\]/ { last = $0 } END {
    if (last == "") { exit 1 }
    if (match(last, /total=[0-9.]+/)) {
      v = substr(last, RSTART + 6, RLENGTH - 6)
      print v
    } else { exit 1 }
  }' "$1"
}

# Fallback: parse `[perf] ... mean=X` or `[stats] X ms/frame`.
fallback_total() {
  local log=$1 val
  val=$(sed -n 's/.*\[perf\][^ ]* .*mean=\([0-9.][0-9.]*\).*/\1/p' "$log" | tail -n 1)
  if [ -z "$val" ]; then
    val=$(sed -n 's/.*\[stats\] \([0-9.][0-9.]*\) ms\/frame.*/\1/p' "$log" | tail -n 1)
  fi
  [ -n "$val" ] && printf '%s\n' "$val"
}

extract_metric() {
  local log=$1
  if pass_cost_total "$log" >/dev/null 2>&1; then
    printf 'pass-costs\t%s\n' "$(pass_cost_total "$log")"
    return 0
  fi
  local fb
  fb=$(fallback_total "$log" || true)
  if [ -n "$fb" ]; then
    printf 'fallback\t%s\n' "$fb"
    return 0
  fi
  return 1
}

run_arm() {
  local arm=$1 extra=$2 count=$3 totals_file=$4 costs_file=$5
  local i=1
  while [ "$i" -le "$count" ]; do
    local shot="$OUT/${arm}_${i}.png"
    local log="$OUT/${arm}_${i}.log"
    rm -f "$shot"
    local args=(
      --map chongqing_cbd
      --quality "$QUALITY"
      --screenshot "$shot"
      --screenshot-size "$SIZE"
      --warmup "$WARMUP"
      --pass-costs
      --tod "$TOD"
      --weather "$WEATHER"
      --exposure-lock 1.0
      --no-hud
      --cam-pos "$CAM_POS"
      --look-at "$LOOK_AT"
    )
    # shellcheck disable=SC2206
    if [ -n "$extra" ]; then
      args+=($extra)
    fi
    if ! "$BIN" "${args[@]}" >"$log" 2>&1; then
      echo "perf_probe: $arm run $i failed; last log lines:" >&2
      tail -n 20 "$log" >&2 || true
      exit 2
    fi
    local metric kind value
    if ! metric=$(extract_metric "$log"); then
      echo "perf_probe: $arm run $i printed no [pass-costs] or [perf]/[stats] timing line." >&2
      if grep -q "pass timestamps unavailable" "$log" 2>/dev/null; then
        echo "perf_probe: adapter has no TIMESTAMP_QUERY support; cannot measure GPU pass cost on this device." >&2
      fi
      tail -n 20 "$log" >&2 || true
      exit 3
    fi
    kind=${metric%%$'\t'*}
    value=${metric#*$'\t'}
    printf '%s\n' "$value" >>"$totals_file"
    if [ "$kind" = "pass-costs" ]; then
      pass_cost_fragment "$log" >>"$costs_file" || true
    fi
    printf 'perf_probe: %s run %d/%d %s=%.3f ms\n' "$arm" "$i" "$count" "$kind" "$value"
    i=$((i + 1))
  done
}

echo "perf_probe: --- baseline (TAA off) ---"
run_arm base "$BASELINE_ARGS" "$RUNS" "$OUT/base_totals.txt" "$OUT/base_costs.txt"
echo "perf_probe: --- TAA on ---"
run_arm taa "$TAA_ARGS" "$RUNS" "$OUT/taa_totals.txt" "$OUT/taa_costs.txt"

mean_of() {
  awk '{ s += $1; n += 1 } END { if (n == 0) exit 1; printf "%.4f", s / n }' "$1"
}
BASE_MEAN=$(mean_of "$OUT/base_totals.txt")
TAA_MEAN=$(mean_of "$OUT/taa_totals.txt")
DELTA=$(awk -v a="$BASE_MEAN" -v b="$TAA_MEAN" 'BEGIN { printf "%.4f", b - a }')

# Per-pass mean breakdown (shows taa= when pass_timer.rs lists the pass).
print_breakdown() {
  local label=$1 file=$2
  [ -s "$file" ] || return 0
  awk -v label="$label" '
    {
      for (i = 1; i <= NF; i++) {
        if ($i ~ /=/) {
          split($i, kv, "=")
          key = kv[1]
          val = kv[2] + 0
          if (!(key in sum)) { order[++n] = key }
          sum[key] += val
          cnt[key] += 1
        }
      }
    }
    END {
      line = label
      for (i = 1; i <= n; i++) {
        k = order[i]
        line = line sprintf(" %s=%.3f", k, sum[k] / cnt[k])
      }
      print line
    }
  ' "$file"
}

echo "perf_probe: --- results ---"
print_breakdown "perf_probe: base passes:" "$OUT/base_costs.txt"
print_breakdown "perf_probe: taa  passes:" "$OUT/taa_costs.txt"
printf 'perf_probe: baseline mean = %.4f ms (%d runs)\n' "$BASE_MEAN" "$RUNS"
printf 'perf_probe: taa      mean = %.4f ms (%d runs)\n' "$TAA_MEAN" "$RUNS"
printf 'perf_probe: added cost   = %+.4f ms (gate <= %s ms)\n' "$DELTA" "$GATE"

if awk -v d="$DELTA" -v g="$GATE" 'BEGIN { exit !(d <= g) }'; then
  printf 'perf_probe: PASS — TAA added cost %+.4f ms <= %s ms at %s %s\n' "$DELTA" "$GATE" "$SIZE" "$QUALITY"
  exit 0
else
  printf 'perf_probe: FAIL — TAA added cost %+.4f ms > %s ms at %s %s (ship TAA disabled by default, keep FXAA)\n' "$DELTA" "$GATE" "$SIZE" "$QUALITY"
  exit 1
fi
