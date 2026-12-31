#!/usr/bin/env bash
# GTCSA v0.2.6 acceptance gate (QA/G).
#
# Encodes the gate list from roadmaps/v0.2.6-implementation-plan.md section 7
# and adds the two G-owned stages the plan asks for:
#
#   static       the nine Section 7 commands, run from the integrated checkout
#   determinism  rebuild the map documents twice in isolated worktrees and
#                compare SHA-256 digests (and SVG bytes when W0 ships them)
#   visual       fixed-pose captures + `--stats --perf` runs, opt-in because a
#                Vulkan adapter/display is required
#
# The gate never regenerates the committed map documents in this checkout:
# GTCSA_REGEN_WORLD_FIXTURE must be unset and the generators are only run inside
# throwaway worktrees. Logs and captures go outside the repository by default.
#
# Usage:
#   tools/gate_v026.sh                    # static + determinism
#   tools/gate_v026.sh --with-visual      # add captures + perf smoke
#   tools/gate_v026.sh --list             # print the gates without running
#   tools/gate_v026.sh --only visual      # one stage
#   V026_GATE_OUT=/tmp/v026 tools/gate_v026.sh
#   V026_PERF_SECS=600 tools/gate_v026.sh --with-visual   # plan's matched run
#
# Exit status: 0 every executed gate passed (skips allowed), 1 a gate failed,
# 2 the environment or an argument is unusable.
set -uo pipefail

ROOT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
CARGO="${CARGO:-cargo}"
PYTHON="${PYTHON:-python3}"
OUT_DIR="${V026_GATE_OUT:-${TMPDIR:-/tmp}/gtcsa-v026-gate}"
PERF_SECS="${V026_PERF_SECS:-600}"
POSES_FILE="$ROOT_DIR/tools/v026_poses.txt"
RUN_STATIC=1
RUN_DETERMINISM=1
RUN_VISUAL=0
LIST_ONLY=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --list) LIST_ONLY=1; shift ;;
        --with-visual) RUN_VISUAL=1; shift ;;
        --only)
            [[ $# -ge 2 ]] || { echo "gate_v026: --only needs static|determinism|visual" >&2; exit 2; }
            RUN_STATIC=0; RUN_DETERMINISM=0; RUN_VISUAL=0
            case "$2" in
                static) RUN_STATIC=1 ;;
                determinism) RUN_DETERMINISM=1 ;;
                visual) RUN_VISUAL=1 ;;
                *) echo "gate_v026: unknown stage '$2'" >&2; exit 2 ;;
            esac
            shift 2 ;;
        *) echo "gate_v026: unknown argument '$1'" >&2; exit 2 ;;
    esac
done

if [[ $LIST_ONLY -eq 1 ]]; then
    cat <<'EOF'
gate_v026 static stage (roadmaps/v0.2.6-implementation-plan.md section 7):
  metamap-check        python3 tools/build_hk_metamap.py --check
  chunks-check         python3 tools/build_hk_chunks.py --check
  python-tests         python3 -m unittest discover -s tools/tests
  rust-fmt             cargo fmt --all -- --check
  test-city-chunks     cargo test -p GTCSA --bin GTCSA city_chunks::
  test-metamap         cargo test -p GTCSA --bin GTCSA metamap::
  test-lane-graph      cargo test -p GTCSA --bin GTCSA lane_graph::
  workspace-tests      cargo test --workspace
  check-all-targets    cargo check --workspace --all-targets
  release-build        cargo build --locked --release -p GTCSA --bin GTCSA
gate_v026 determinism stage:
  two isolated worktrees at HEAD, regenerate metamap.json/building_lots.json
  and any committed *.svg plan output, compare SHA-256 across both and HEAD
gate_v026 visual stage (opt-in, needs Vulkan; software adapters are not release evidence):
  fixed poses from tools/v026_poses.txt at 1024x576 -> captures/*.png
  one `--gta --quality performance --stats --perf` run of V026_PERF_SECS seconds
EOF
    exit 0
fi

if ! command -v "$CARGO" >/dev/null 2>&1; then
    echo "gate_v026: '$CARGO' not found on PATH (set CARGO=/path/to/cargo)" >&2
    exit 2
fi
if ! command -v "$PYTHON" >/dev/null 2>&1; then
    echo "gate_v026: '$PYTHON' not found on PATH (set PYTHON=/path/to/python3)" >&2
    exit 2
fi
if [[ -n "${GTCSA_REGEN_WORLD_FIXTURE:-}" ]]; then
    echo "gate_v026: GTCSA_REGEN_WORLD_FIXTURE is set; the gate must run against the committed fixture" >&2
    echo "gate_v026: unset it (intentional regeneration is a separate reviewed action)" >&2
    exit 2
fi
if ! "$PYTHON" -c 'import PIL' >/dev/null 2>&1; then
    echo "gate_v026: Python Pillow is missing; tools/tests/test_validators.py needs it (pip install Pillow)" >&2
    exit 2
fi

cd "$ROOT_DIR" || exit 2
mkdir -p "$OUT_DIR/logs" "$OUT_DIR/captures"
LOG_FILE="$OUT_DIR/gate.log"

PASSED=0
FAILED=0
SKIPPED=0
declare -a SUMMARY=()

record() { SUMMARY+=("$1"); }

# run_gate <id> <description> [--min-tests N] -- <command...>
# Logs stdout+stderr, prints a PASS/FAIL line with the wall time, and keeps the
# last libtest summary so filters that silently match nothing fail the gate.
run_gate() {
    local id=$1
    local desc=$2
    local min_tests=0
    shift 2
    if [[ "${1:-}" == "--min-tests" ]]; then
        min_tests=$2
        shift 2
    fi
    [[ "${1:-}" == "--" ]] && shift

    local started elapsed status passed
    echo "== $id: $desc"
    started=$(date +%s%3N)
    "$@" >"$OUT_DIR/logs/$id.log" 2>&1
    status=$?
    elapsed=$(( $(date +%s%3N) - started ))
    passed=$(sed -nE 's/^test result: [A-Za-z]+\. ([0-9]+) passed;.*/\1/p' "$OUT_DIR/logs/$id.log" \
        | awk '{ total += $1 } END { print total + 0 }')
    passed=${passed:-0}

    if [[ $status -eq 0 && $passed -lt $min_tests ]]; then
        status=1
        echo "gate_v026: $id matched $passed test(s), expected at least $min_tests" >>"$OUT_DIR/logs/$id.log"
    fi

    if [[ $status -eq 0 ]]; then
        PASSED=$((PASSED + 1))
        printf '   PASS  %6d ms  %s (tests=%s)\n' "$elapsed" "$desc" "$passed"
        record "PASS|$id|$desc|${elapsed}ms|tests=$passed"
    else
        FAILED=$((FAILED + 1))
        printf '   FAIL  %6d ms  %s (tests=%s)  log=%s\n' "$elapsed" "$desc" "$passed" "$OUT_DIR/logs/$id.log"
        tail -n 20 "$OUT_DIR/logs/$id.log" | sed 's/^/         /'
        record "FAIL|$id|$desc|${elapsed}ms|tests=$passed"
    fi
    return 0
}

skip_gate() {
    local id=$1
    local desc=$2
    local why=$3
    SKIPPED=$((SKIPPED + 1))
    printf '   SKIP  %s (%s)\n' "$desc" "$why"
    record "SKIP|$id|$desc|-|$why"
}

if [[ $RUN_STATIC -eq 1 ]]; then
    echo "gate_v026: static stage (logs: $OUT_DIR/logs)"
    run_gate metamap-check "python3 tools/build_hk_metamap.py --check" -- "$PYTHON" tools/build_hk_metamap.py --check
    run_gate chunks-check "python3 tools/build_hk_chunks.py --check" -- "$PYTHON" tools/build_hk_chunks.py --check
    run_gate python-tests "python3 -m unittest discover -s tools/tests" -- "$PYTHON" -m unittest discover -s tools/tests
    run_gate rust-fmt "cargo fmt --all -- --check" -- "$CARGO" fmt --all -- --check
    run_gate test-city-chunks "cargo test -p GTCSA --bin GTCSA city_chunks::" --min-tests 1 -- "$CARGO" test -p GTCSA --bin GTCSA city_chunks::
    run_gate test-metamap "cargo test -p GTCSA --bin GTCSA metamap::" --min-tests 1 -- "$CARGO" test -p GTCSA --bin GTCSA metamap::
    run_gate test-lane-graph "cargo test -p GTCSA --bin GTCSA lane_graph::" --min-tests 1 -- "$CARGO" test -p GTCSA --bin GTCSA lane_graph::
    run_gate workspace-tests "cargo test --workspace" -- "$CARGO" test --workspace
    run_gate check-all-targets "cargo check --workspace --all-targets" -- "$CARGO" check --workspace --all-targets
    run_gate release-build "cargo build --locked --release -p GTCSA --bin GTCSA" -- "$CARGO" build --locked --release -p GTCSA --bin GTCSA
fi

# Determinism: build the documents twice in detached worktrees at HEAD and
# compare digests. Nothing is written to this checkout.
run_determinism() {
    local id=determinism
    local desc="two offline rebuilds in isolated worktrees match HEAD digests"
    local started status
    local tmp
    tmp=$(mktemp -d "${TMPDIR:-/tmp}/gtcsa-v026-det.XXXXXX")
    started=$(date +%s%3N)

    echo "== $id: $desc"
    local -a trees=("$tmp/w1" "$tmp/w2")
    local tree
    for tree in "${trees[@]}"; do
        if ! git -C "$ROOT_DIR" worktree add --detach --quiet "$tree" HEAD >>"$OUT_DIR/logs/$id.log" 2>&1; then
            echo "gate_v026: cannot create a detached worktree at HEAD" >>"$OUT_DIR/logs/$id.log"
            status=1
            break
        fi
        if ! "$PYTHON" "$tree/tools/build_hk_metamap.py" >>"$OUT_DIR/logs/$id.log" 2>&1 ||
           ! "$PYTHON" "$tree/tools/build_hk_chunks.py" >>"$OUT_DIR/logs/$id.log" 2>&1; then
            echo "gate_v026: regeneration failed in $tree" >>"$OUT_DIR/logs/$id.log"
            status=1
            break
        fi
    done

    if [[ ${status:-0} -eq 0 ]]; then
        status=0
        local rel
        for rel in assets/maps/hk_downtown/metamap.json assets/maps/hk_downtown/building_lots.json; do
            local h1 h2 h0
            h1=$(sha256sum "$tmp/w1/$rel" | cut -d' ' -f1)
            h2=$(sha256sum "$tmp/w2/$rel" | cut -d' ' -f1)
            h0=$(sha256sum "$ROOT_DIR/$rel" | cut -d' ' -f1)
            printf '%s  %s  %s  %s\n' "$rel" "$h1" "$h2" "$h0" >>"$OUT_DIR/logs/$id.log"
            if [[ "$h1" != "$h2" ]]; then
                echo "gate_v026: $rel differs between the two rebuilds" >>"$OUT_DIR/logs/$id.log"
                status=1
            elif [[ "$h1" != "$h0" ]]; then
                echo "gate_v026: $rel is not reproducible from HEAD (rebuild != committed)" >>"$OUT_DIR/logs/$id.log"
                status=1
            fi
        done
        # W0's graph-to-SVG exporter is not in the tree yet; compare plan SVGs
        # byte-for-byte when it is, so the gate starts covering it automatically.
        local svg
        for svg in "$ROOT_DIR"/assets/maps/hk_downtown/plan_v0217/*.svg "$ROOT_DIR"/assets/maps/hk_downtown/*.svg; do
            [[ -e "$svg" ]] || continue
            rel=${svg#"$ROOT_DIR"/}
            if [[ ! -e "$tmp/w1/$rel" || ! -e "$tmp/w2/$rel" ]]; then
                echo "gate_v026: $rel is missing from a rebuild" >>"$OUT_DIR/logs/$id.log"
                status=1
                continue
            fi
            cmp -s "$tmp/w1/$rel" "$tmp/w2/$rel" || {
                echo "gate_v026: $rel differs between the two rebuilds" >>"$OUT_DIR/logs/$id.log"
                status=1
            }
            cmp -s "$tmp/w1/$rel" "$ROOT_DIR/$rel" || {
                echo "gate_v026: $rel is not reproducible from HEAD" >>"$OUT_DIR/logs/$id.log"
                status=1
            }
        done
    fi

    for tree in "${trees[@]}"; do
        git -C "$ROOT_DIR" worktree remove --force "$tree" >>"$OUT_DIR/logs/$id.log" 2>&1 || true
    done
    rm -rf "$tmp"

    local elapsed=$(( $(date +%s%3N) - started ))
    if [[ ${status:-1} -eq 0 ]]; then
        PASSED=$((PASSED + 1))
        printf '   PASS  %6d ms  %s\n' "$elapsed" "$desc"
        record "PASS|$id|$desc|${elapsed}ms|-"
    else
        FAILED=$((FAILED + 1))
        printf '   FAIL  %6d ms  %s  log=%s\n' "$elapsed" "$desc" "$OUT_DIR/logs/$id.log"
        tail -n 20 "$OUT_DIR/logs/$id.log" | sed 's/^/         /'
        record "FAIL|$id|$desc|${elapsed}ms|-"
    fi
}

if [[ $RUN_DETERMINISM -eq 1 ]]; then
    if git -C "$ROOT_DIR" rev-parse --git-dir >/dev/null 2>&1; then
        run_determinism
    else
        skip_gate determinism "isolated rebuild determinism" "not a git checkout"
    fi
fi

# Visual: fixed poses and a short perf run. The plan's release evidence needs a
# real GPU and a ten-minute matched run; a software adapter is recorded but is
# not a frame-rate verdict.
run_visual() {
    local bin="$ROOT_DIR/target/release/GTCSA"
    if [[ ! -x "$bin" ]]; then
        skip_gate visual "fixed-pose captures + perf run" "missing target/release/GTCSA (run the static stage)"
        return
    fi
    if [[ ! -f "$POSES_FILE" ]]; then
        skip_gate visual "fixed-pose captures + perf run" "missing tools/v026_poses.txt"
        return
    fi
    if ! command -v xvfb-run >/dev/null 2>&1 && [[ -z "${DISPLAY:-}" ]]; then
        skip_gate visual "fixed-pose captures + perf run" "no DISPLAY and no xvfb-run"
        return
    fi

    local -a prefix=()
    if [[ -z "${DISPLAY:-}" ]]; then
        prefix=(xvfb-run -a)
    fi
    if [[ -z "${VK_ICD_FILENAMES:-}" && -f /usr/share/vulkan/icd.d/lvp_icd.json ]]; then
        export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json
    fi
    local adapter_note="ICD=${VK_ICD_FILENAMES:-default}"
    echo "gate_v026: visual stage ($adapter_note)"

    local name cam_pos cam_yaw cam_pitch extra
    while IFS='|' read -r name cam_pos cam_yaw cam_pitch extra; do
        [[ -z "$name" || "$name" == \#* ]] && continue
        local -a args=(--gta --quality performance --screenshot "$OUT_DIR/captures/$name.png"
            --screenshot-size 1024x576 --cam-pos "$cam_pos" --cam-yaw "$cam_yaw")
        [[ -n "$cam_pitch" ]] && args+=(--cam-pitch "$cam_pitch")
        [[ -n "$extra" ]] && args+=($extra)
        local started elapsed status
        started=$(date +%s%3N)
        timeout 180 "${prefix[@]}" "$bin" "${args[@]}" >"$OUT_DIR/logs/capture_$name.log" 2>&1
        status=$?
        elapsed=$(( $(date +%s%3N) - started ))
        if [[ $status -eq 0 && -s "$OUT_DIR/captures/$name.png" ]]; then
            PASSED=$((PASSED + 1))
            printf '   PASS  %6d ms  capture %s\n' "$elapsed" "$name"
            record "PASS|capture-$name|fixed-pose capture|${elapsed}ms|png"
        else
            FAILED=$((FAILED + 1))
            printf '   FAIL  %6d ms  capture %s  log=%s\n' "$elapsed" "$name" "$OUT_DIR/logs/capture_$name.log"
            tail -n 10 "$OUT_DIR/logs/capture_$name.log" | sed 's/^/         /'
            record "FAIL|capture-$name|fixed-pose capture|${elapsed}ms|-"
        fi
    done < "$POSES_FILE"

    local started elapsed status
    started=$(date +%s%3N)
    timeout "$PERF_SECS" "${prefix[@]}" "$bin" --gta --quality performance --stats --perf \
        >"$OUT_DIR/logs/perf_smoke.log" 2>&1
    status=$?
    elapsed=$(( $(date +%s%3N) - started ))
    local frames_line
    frames_line=$(grep '^\[perf\] frames=' "$OUT_DIR/logs/perf_smoke.log" | tail -n 1)
    if [[ -n "$frames_line" ]]; then
        PASSED=$((PASSED + 1))
        printf '   PASS  %6d ms  perf smoke (%s s): %s\n' "$elapsed" "$PERF_SECS" "$frames_line"
        record "PASS|perf|--stats --perf ${PERF_SECS}s|${elapsed}ms|$frames_line"
    else
        FAILED=$((FAILED + 1))
        printf '   FAIL  %6d ms  perf smoke produced no [perf] frame line  log=%s\n' "$elapsed" "$OUT_DIR/logs/perf_smoke.log"
        tail -n 10 "$OUT_DIR/logs/perf_smoke.log" | sed 's/^/         /'
        record "FAIL|perf|--stats --perf ${PERF_SECS}s|${elapsed}ms|-"
    fi
}

if [[ $RUN_VISUAL -eq 1 ]]; then
    run_visual
fi

{
    echo
    echo "gate_v026: $PASSED passed, $FAILED failed, $SKIPPED skipped"
    for line in "${SUMMARY[@]}"; do
        echo "  $line"
    done
} | tee -a "$LOG_FILE"

if [[ $FAILED -gt 0 ]]; then
    echo "gate_v026: FAIL"
    exit 1
fi
echo "gate_v026: PASS"
echo "gate_v026: evidence root: $OUT_DIR"
exit 0
