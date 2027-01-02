#!/usr/bin/env bash
# GTCSA full release gate: section 7 of the v0.2.6 plan, the double offline
# regeneration and the packaged run, as one command.
#
# roadmaps/v0.2.6-implementation-plan.md section 7 lists the acceptance gates
# and adds three requirements with no runnable entry point of their own:
#
#   "Run from an integrated checkout with GTCSA_REGEN_WORLD_FIXTURE unset ...
#    --check validates the map documents; also rebuild twice offline into
#    isolated working trees and compare digests/SVG bytes."
#   "Fresh packaged run resolves all map inputs without source-tree paths or
#    private reference art."
#
# This script is that single command. It runs, in order:
#
#   python3 tools/build_hk_metamap.py --check
#   python3 tools/build_hk_chunks.py --check
#   python3 tools/validate_plan_v0217.py               (W0 plan validator)
#   python3 tools/export_plan_v0217_svg.py --check     (W0 graph-to-SVG exporter)
#   python3 -m unittest discover -s tools/tests
#   cargo fmt --all -- --check
#   cargo test -p GTCSA --bin GTCSA city_chunks::
#   cargo test -p GTCSA --bin GTCSA metamap::
#   cargo test -p GTCSA --bin GTCSA lane_graph::
#   cargo test --workspace
#   cargo check --workspace --all-targets
#   cargo build --locked --release -p GTCSA --bin GTCSA
#   tools/gate_regen.sh          two offline rebuilds in isolated trees
#   tools/gate_regen.sh --self-test
#                                regression check: an intentionally invalid plan
#                                must fail that gate with the validator's error,
#                                never print a pass
#   tools/gate_package.sh        packaged run from an isolated bundle
#   tools/gate_package.sh --fresh-checkout
#                                same run, built and staged from a pristine
#                                `git archive HEAD` export (no untracked files,
#                                no target_look reference art, no local cargo
#                                mirror config)
#
# Three rules the gate enforces on itself:
#
#   * a gate fails loudly: any non-zero exit fails the run (exit 1) unless the
#     gate reports an explicit environment skip (exit 3), which is listed as
#     SKIP with its reason and never as a pass;
#   * the workspace totals are asserted against the measured baseline below, so
#     a removed test or a new `#[ignore]` fails here instead of shrinking the
#     suite quietly;
#   * `GTCSA_REGEN_WORLD_FIXTURE` is cleared for every child: gates run from an
#     unmodified checkout and intentional fixture regeneration is a separate
#     reviewed action. The committed documents are never rewritten here.
#
# Usage:
#   tools/gate_full.sh                 # every gate, stop at the first failure
#   tools/gate_full.sh --keep-going    # run every gate, then report
#   tools/gate_full.sh --list          # print the gate commands
#   GTCSA_GATE_OUT=/tmp/v026 tools/gate_full.sh   # evidence root
#   CARGO=/path/to/cargo PYTHON=/path/to/python3 tools/gate_full.sh
#
# Exit status: 0 every gate passed or explicitly skipped by the environment,
# 1 a gate failed, 2 the checkout or a required tool is unusable.

set -uo pipefail

ROOT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
CARGO="${CARGO:-cargo}"
PYTHON="${PYTHON:-python3}"
OUT_DIR="${GTCSA_GATE_OUT:-${TMPDIR:-/tmp}/gtcsa-gate-full}"

# The live suite on this tree, measured with `cargo test --workspace` on the
# v0.4.1 release tree: 1349 pass, 9 are `#[ignore]`d (2 in the GTCSA bin, 7
# `ignore` doctests in engine_render), 1358 are discovered.
#
# The pins were red before this: they claimed 1105/2/1107 from the v0.2.14 tree
# while the tree at 68d226d already ran 1345/9/1354, so the gate could not pass
# for reasons that had nothing to do with a regression. Re-pinning is part of
# the v0.4.1 release, in the same commit as the version bump: 1105 -> 1345 ->
# 1349 (the v0.4.1 integration adds four). No test was removed, renamed or
# newly `#[ignore]`d to reach these numbers.
# The v0.2.12 baseline was 1074/1/1075; the +24 passing and +1 ignored came from the
# four v0.2.13 workstreams: the CBD deck and street/footprint reconciliation
# tests (floating-deck inventory, carriageway clearance, the reference-landmark
# footprint), the facade library and landmark-face gates, the boot/inventory
# panel and wearable-migration tests, and the building-number layer. The extra
# ignore is `building_labels::tests::regenerate_exported_list`, the exporter that
# rewrites docs/v0.2.13-building-labels.json on demand. No test was removed or
# renamed. The assertion below is exact in both directions: a smaller suite means
# tests were deleted, a larger one means this baseline and the denominator in
# tools/gate_quick_tests.txt must be raised in the same commit.
BASE_PASSING=1349
BASE_IGNORED=9
BASE_DISCOVERED=1358

KEEP_GOING=0
LIST_ONLY=0
ONLY_ID=""

while [[ $# -gt 0 ]]; do
    case "$1" in
        --keep-going) KEEP_GOING=1; shift ;;
        --list) LIST_ONLY=1; shift ;;
        --only)
            [[ $# -ge 2 ]] || { echo "gate_full: --only needs a gate id (see --list)" >&2; exit 2; }
            ONLY_ID="$2"
            shift 2
            ;;
        -h|--help)
            sed -n '2,60p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            echo "gate_full: unknown argument '$1'" >&2
            exit 2
            ;;
    esac
done

declare -a IDS=() DESCS=() CMDS=()
add_gate() {
    IDS+=("$1")
    DESCS+=("$2")
    CMDS+=("$3")
}

# Section 7 order. The three bin filters keep libtest's default capture off so
# the environment-skip lines stay visible; the workspace run does the same.
add_gate metamap-check "plan metamap document --check" \
    "$PYTHON tools/build_hk_metamap.py --check"
add_gate chunks-check "plan building_lots document --check" \
    "$PYTHON tools/build_hk_chunks.py --check"
add_gate plan-validator "W0 plan validator" \
    "$PYTHON tools/validate_plan_v0217.py"
add_gate plan-exporter "W0 graph-to-SVG exporter --check" \
    "$PYTHON tools/export_plan_v0217_svg.py --check"
add_gate python-tests "tools/tests unit suite" \
    "$PYTHON -m unittest discover -s tools/tests"
add_gate rust-fmt "rustfmt check" \
    "$CARGO fmt --all -- --check"
add_gate test-city-chunks "cargo test -p GTCSA --bin GTCSA city_chunks::" \
    "$CARGO test -p GTCSA --bin GTCSA city_chunks:: -- --nocapture"
add_gate test-metamap "cargo test -p GTCSA --bin GTCSA metamap::" \
    "$CARGO test -p GTCSA --bin GTCSA metamap:: -- --nocapture"
add_gate test-lane-graph "cargo test -p GTCSA --bin GTCSA lane_graph::" \
    "$CARGO test -p GTCSA --bin GTCSA lane_graph:: -- --nocapture"
add_gate workspace-tests "cargo test --workspace (suite totals asserted)" \
    "$CARGO test --workspace -- --nocapture"
add_gate check-all-targets "cargo check --workspace --all-targets" \
    "$CARGO check --workspace --all-targets"
add_gate release-build "cargo build --locked --release -p GTCSA --bin GTCSA" \
    "$CARGO build --locked --release -p GTCSA --bin GTCSA"
add_gate regen "two offline rebuilds in isolated trees (digests + SVG bytes)" \
    "tools/gate_regen.sh"
add_gate regen-self-test "invalid plan fixture fails the regeneration gate" \
    "tools/gate_regen.sh --self-test"
add_gate package "packaged run resolves every map input" \
    "tools/gate_package.sh"
add_gate package-fresh "fresh-checkout packaged run (git archive HEAD)" \
    "tools/gate_package.sh --fresh-checkout"

if [[ $LIST_ONLY -eq 1 ]]; then
    echo "gate_full: GTCSA v0.2.6 section 7 + determinism + packaging, in order"
    for i in "${!IDS[@]}"; do
        printf '  %-18s %-58s %s\n' "${IDS[$i]}" "${DESCS[$i]}" "${CMDS[$i]}"
    done
    echo
    echo "gate_full: workspace baseline asserted: ${BASE_PASSING} passing," \
        "${BASE_IGNORED} ignored, ${BASE_DISCOVERED} discovered"
    exit 0
fi

if ! command -v "$CARGO" >/dev/null 2>&1; then
    echo "gate_full: '$CARGO' not found on PATH (set CARGO=/path/to/cargo)" >&2
    exit 2
fi
if ! command -v "$PYTHON" >/dev/null 2>&1; then
    echo "gate_full: '$PYTHON' not found on PATH (set PYTHON=/path/to/python3)" >&2
    exit 2
fi
for script in tools/gate_regen.sh tools/gate_package.sh; do
    if [[ ! -x "$ROOT_DIR/$script" ]]; then
        echo "gate_full: $script is missing or not executable" >&2
        exit 2
    fi
done

cd "$ROOT_DIR" || exit 2
mkdir -p "$OUT_DIR/logs"
echo "gate_full: GTCSA v0.2.6 section 7 gate (${#IDS[@]} gates, logs: $OUT_DIR/logs)"

# Section 7: gates run from an integrated checkout with fixture regeneration
# off. Clear the switch so a developer shell cannot change what is asserted.
if [[ -n "${GTCSA_REGEN_WORLD_FIXTURE:-}" ]]; then
    echo "gate_full: clearing GTCSA_REGEN_WORLD_FIXTURE=${GTCSA_REGEN_WORLD_FIXTURE} (gates never regenerate the fixture)"
fi
unset GTCSA_REGEN_WORLD_FIXTURE
unset GTCSA_ASSET_ROOT

PASSED=0
FAILED=0
SKIPPED=0
declare -a LEDGER=() SKIP_REASONS=() ENV_SKIPS=()

record_env_skips() {
    local id=$1
    local log=$2
    local line name
    while IFS= read -r line; do
        [[ -z "$line" ]] && continue
        name="${line#skip }"
        name="${name%%:*}"
        ENV_SKIPS+=("$id|$name|${line#*: }")
    done < <(grep -E '^skip [A-Za-z0-9_:]+: ' "$log" 2>/dev/null || true)
}

run_gate() {
    local id=$1
    local desc=$2
    local cmd=$3
    local log="$OUT_DIR/logs/$id.log"
    local started status elapsed passed ignored

    echo "== $id: $desc"
    started=$(date +%s%3N)
    # Fixed commands from the literal list above; no user input reaches this
    # shell.
    bash -c "$cmd" >"$log" 2>&1
    status=$?
    elapsed=$(( $(date +%s%3N) - started ))

    passed=$(sed -nE 's/^test result: [A-Za-z]+\. ([0-9]+) passed;.*/\1/p' "$log" \
        | awk '{ total += $1 } END { print total + 0 }')
    ignored=$(sed -nE 's/^test result: [A-Za-z]+\. [0-9]+ passed; [0-9]+ failed; ([0-9]+) ignored;.*/\1/p' "$log" \
        | awk '{ total += $1 } END { print total + 0 }')
    passed="${passed:-0}"
    ignored="${ignored:-0}"

    if [[ $status -eq 3 ]]; then
        SKIPPED=$((SKIPPED + 1))
        local reason
        reason="$(grep -m1 -E 'SKIP|skip' "$log" 2>/dev/null || true)"
        reason="${reason#gate_}"
        printf '   SKIP  %6d ms  %s (%s)\n' "$elapsed" "$desc" "${reason:-exit 3}"
        LEDGER+=("SKIP|$id|$desc|${elapsed}ms|${reason:-exit 3}")
        SKIP_REASONS+=("$id|${reason:-exit 3}")
        return 0
    fi

    if [[ $status -ne 0 ]]; then
        FAILED=$((FAILED + 1))
        printf '   FAIL  %6d ms  %s (exit %d)  log=%s\n' "$elapsed" "$desc" "$status" "$log"
        tail -n 25 "$log" | sed 's/^/         /'
        LEDGER+=("FAIL|$id|$desc|${elapsed}ms|exit $status")
        return 0
    fi

    record_env_skips "$id" "$log"
    PASSED=$((PASSED + 1))
    if [[ $passed -gt 0 || $ignored -gt 0 ]]; then
        printf '   PASS  %6d ms  %s (tests=%s, ignored=%s)\n' "$elapsed" "$desc" "$passed" "$ignored"
    else
        printf '   PASS  %6d ms  %s\n' "$elapsed" "$desc"
    fi
    LEDGER+=("PASS|$id|$desc|${elapsed}ms|tests=$passed ignored=$ignored")
}

# The workspace run is the only gate whose totals are part of the contract: a
# smaller suite means tests were deleted, a larger ignored count means coverage
# was hidden behind `#[ignore]`.
check_workspace_baseline() {
    local log="$OUT_DIR/logs/workspace-tests.log"
    local passed ignored discovered
    passed=$(sed -nE 's/^test result: [A-Za-z]+\. ([0-9]+) passed;.*/\1/p' "$log" \
        | awk '{ total += $1 } END { print total + 0 }')
    ignored=$(sed -nE 's/^test result: [A-Za-z]+\. [0-9]+ passed; [0-9]+ failed; ([0-9]+) ignored;.*/\1/p' "$log" \
        | awk '{ total += $1 } END { print total + 0 }')
    passed="${passed:-0}"
    ignored="${ignored:-0}"
    discovered=$((passed + ignored))
    echo "   suite ${passed} passing + ${ignored} ignored = ${discovered} discovered" \
        "(baseline ${BASE_PASSING} + ${BASE_IGNORED} = ${BASE_DISCOVERED})"

    if [[ $ignored -ne $BASE_IGNORED ]]; then
        echo "   FAIL  ignored count is ${ignored}, baseline is ${BASE_IGNORED};" \
            "a gate must never hide coverage behind #[ignore]" >&2
        return 1
    fi
    if [[ $passed -ne $BASE_PASSING ]]; then
        if [[ $passed -lt $BASE_PASSING ]]; then
            echo "   FAIL  $((BASE_PASSING - passed)) test(s) disappeared from the suite;" \
                "restore them, or raise/lower BASE_PASSING plus BASE_DISCOVERED here and the" \
                "denominator in tools/gate_quick_tests.txt in the same commit" >&2
        else
            echo "   FAIL  +$((passed - BASE_PASSING)) test(s) appeared since the baseline;" \
                "raise BASE_PASSING/BASE_DISCOVERED here and the denominator in" \
                "tools/gate_quick_tests.txt in the same commit" >&2
        fi
        return 1
    fi
    return 0
}

for i in "${!IDS[@]}"; do
    id="${IDS[$i]}"
    if [[ -n "$ONLY_ID" && "$id" != "$ONLY_ID" ]]; then
        continue
    fi
    run_gate "$id" "${DESCS[$i]}" "${CMDS[$i]}"
    if [[ "$id" == "workspace-tests" && $FAILED -eq 0 ]]; then
        if ! check_workspace_baseline; then
            FAILED=$((FAILED + 1))
            LEDGER[${#LEDGER[@]}-1]="FAIL|workspace-tests|${DESCS[$i]}|-|suite totals drifted"
        fi
    fi
    echo
    if [[ $FAILED -gt 0 && $KEEP_GOING -eq 0 ]]; then
        echo "gate_full: FAIL - stopped at $id; rerun with --keep-going for the full report" >&2
        exit 1
    fi
done

# Environment skips are recorded, never counted as passes.
if [[ ${#ENV_SKIPS[@]} -gt 0 ]]; then
    echo "gate_full: environment-skipped tests (not evidence of a pass):"
    for entry in "${ENV_SKIPS[@]}"; do
        IFS='|' read -r skip_id skip_name skip_reason <<< "$entry"
        printf '   SKIP  %-18s %-52s %s\n' "$skip_id" "$skip_name" "$skip_reason"
    done
    echo
fi

{
    echo "gate_full: ledger"
    for line in "${LEDGER[@]}"; do
        echo "  $line"
    done
    echo
    echo "gate_full: $PASSED passed, $FAILED failed, $SKIPPED gate(s) environment-skipped," \
        "${#ENV_SKIPS[@]} test(s) environment-skipped"
    echo "gate_full: not run by this gate (named, never implied):"
    echo "  visual and physical parity  needs a hardware GPU, the ten-minute matched"
    echo "                              --stats --perf run and the read-only target_look"
    echo "                              references; tools/gate_v026.sh --with-visual covers"
    echo "                              fixed poses on a lavapipe host"
    if [[ -e /dev/snd ]]; then
        echo "  audio playback              an audio device exists on this host, but no gate"
        echo "                              asserts audible output; engine_audio coverage is"
        echo "                              structural only"
    else
        echo "  audio playback              no audio device on this host (/dev/snd absent);"
        echo "                              engine_audio coverage is structural only"
    fi
} | tee "$OUT_DIR/gate.log"

if [[ $FAILED -gt 0 ]]; then
    echo "gate_full: FAIL - $FAILED gate(s) failed, $SKIPPED skipped; logs in $OUT_DIR/logs"
    exit 1
fi
echo "gate_full: PASS - $PASSED gate(s) passed, $SKIPPED environment-skipped; logs in $OUT_DIR/logs"
exit 0
