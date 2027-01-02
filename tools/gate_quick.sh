#!/usr/bin/env bash
# GTCSA quick incremental QA gate: the plan's section 7 fast commands plus the
# risk-ranked test selection from tools/gate_quick_tests.txt.
#
# Section 7 of roadmaps/v0.2.6-implementation-plan.md is one gate list. This
# script owns the part of it that is cheap enough for the iteration loop, so a
# single `tools/gate_quick.sh` answers "did I break a plan gate?" before a
# commit:
#
#   * python3 tools/build_hk_metamap.py --check
#   * python3 tools/build_hk_chunks.py --check
#   * python3 tools/validate_plan_v0217.py            (W0 plan validator)
#   * python3 tools/export_plan_v0217_svg.py --check  (W0 graph-to-SVG exporter)
#   * cargo fmt --all -- --check
#   * the three plan bin filters -- city_chunks::, metamap:: and lane_graph:: --
#     run below as manifest rows, which is the same test binary and filter the
#     plan's `cargo test -p GTCSA --bin GTCSA <filter>` invocation selects
#   * the risk-ranked selection from tools/gate_quick_tests.txt
#
# The expensive section 7 commands (`python3 -m unittest discover -s tools/tests`,
# the full workspace suite, `--all-targets`, the locked release build), the double
# offline regeneration and the packaged/fresh-checkout run belong to
# tools/gate_full.sh. This script prints that split at the end so a green quick
# gate is never mistaken for the release result.
#
# The workspace is built once with `cargo test --no-run`, then each manifest row
# runs the matching test binary directly. That keeps the fixed cost of the gate
# at one build instead of one `cargo` process per filter.
#
# Ignored tests are counted, never folded into "passed": a manifest row may pin
# `<passed>+<ignored>` and the row fails when either number drifts.
#
# Usage:
#   tools/gate_quick.sh              # build, run the selection, print the count
#   tools/gate_quick.sh --list       # print the selection without building
#   CARGO=/path/to/cargo PYTHON=/path/to/python3 tools/gate_quick.sh
#
# Exit status: 0 all selected tests passed, 1 a test or selection check failed,
# 2 the manifest, the toolchain or the target layout is unusable.

set -uo pipefail

ROOT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
MANIFEST="$ROOT_DIR/tools/gate_quick_tests.txt"
CARGO="${CARGO:-cargo}"
PYTHON="${PYTHON:-python3}"
# Denominators for the coverage line, measured on this tree with
# `cargo test --workspace` (the v0.4.1 release tree): 1349 tests pass and 9 are
# `#[ignore]`d (2 in the GTCSA bin, 7 `ignore` doctests in engine_render), so
# 1358 are discovered. They were re-pinned with the v0.4.1 version bump: the
# previous 1105/2/1107 came from the v0.2.14 tree and had been stale since,
# which made tools/gate_full.sh red at 68d226d for reasons unrelated to any
# regression. tools/gate_full.sh asserts all three exactly, so a stale baseline
# fails the release gate instead of skewing the percentage.
FULL_SUITE_DISCOVERED=1358
FULL_SUITE_PASSING=1349
FULL_SUITE_IGNORED=9
# Curated selection size (18.8% of the 1349-test live suite). tools/gate_quick_tests.txt
# must add up to exactly this, so removing a row fails the gate instead of
# silently shrinking the selection. 231 -> 235 when the four W1
# district-compilation tests joined the city_chunks::district_plan::tests:: row,
# then 235 -> 236 when W4's gta_persist migration test joined that row, 236 -> 237
# when the formerly ignored V repro harness became a passing test, and 237 -> 239
# when the two v0.2.13 legacy-wearable migration tests joined the same
# gta_persist::tests:: row (3 -> 5), and 239 -> 246 for the v0.2.14 gunship
# rules (6) plus its live-batch calibre ladder (1). 246 -> 248 for the v0.4.1
# re-pin: every row was measured again on the merged tree (district_plan 32 -> 31,
# pilot 8 -> 7, kit_w3 6 -> 7, metamap 57 -> 59, engine_render context 1 -> 2,
# character_rig 11 -> 13, vehicles 21 -> 24, gunship 6 -> 7), so the selection
# grew by eight and no row was added or removed.
SELECTION_TOTAL=254

LIST_ONLY=0
if [[ "${1:-}" == "--list" ]]; then
    LIST_ONLY=1
elif [[ $# -gt 0 ]]; then
    echo "gate_quick: unknown argument '$1' (only --list is supported)" >&2
    exit 2
fi

if [[ ! -f "$MANIFEST" ]]; then
    echo "gate_quick: manifest not found: $MANIFEST" >&2
    exit 2
fi
if ! command -v "$CARGO" >/dev/null 2>&1; then
    echo "gate_quick: '$CARGO' not found on PATH (set CARGO=/path/to/cargo)" >&2
    exit 2
fi
if ! command -v "$PYTHON" >/dev/null 2>&1; then
    echo "gate_quick: '$PYTHON' not found on PATH (set PYTHON=/path/to/python3)" >&2
    exit 2
fi

cd "$ROOT_DIR" || exit 2

trim() {
    local value="$1"
    value="${value#"${value%%[![:space:]]*}"}"
    value="${value%"${value##*[![:space:]]}"}"
    printf '%s' "$value"
}

declare -a P_PKG=() P_TARGET=() P_FILTER=() P_EXPECTED=() P_IGNORED=() P_NOTE=()
while IFS='|' read -r raw_pkg raw_target raw_filter raw_expected raw_note; do
    case "$(trim "$raw_pkg")" in
        '' | '#'*) continue ;;
    esac
    pkg="$(trim "$raw_pkg")"
    target="$(trim "$raw_target")"
    expected="$(trim "$raw_expected")"
    # `<passed>` or `<passed>+<ignored>`. The second form pins the ignored tests
    # too, so adding `#[ignore]` to a selected test cannot look like a pass.
    if [[ ! "$expected" =~ ^([0-9]+)(\+([0-9]+))?$ ]]; then
        echo "gate_quick: bad expected count '$expected' in: $raw_pkg|$raw_target|$raw_filter" >&2
        exit 2
    fi
    passed_expected="${BASH_REMATCH[1]}"
    ignored_expected="${BASH_REMATCH[3]:-0}"
    case "$target" in
        lib | bin:* | test:*) ;;
        *)
            echo "gate_quick: bad target '$target' (use lib, bin:<name> or test:<name>)" >&2
            exit 2
            ;;
    esac
    P_PKG+=("$pkg")
    P_TARGET+=("$target")
    P_FILTER+=("$(trim "$raw_filter")")
    P_EXPECTED+=("$passed_expected")
    P_IGNORED+=("$ignored_expected")
    P_NOTE+=("$(trim "$raw_note")")
done < "$MANIFEST"

if [[ ${#P_PKG[@]} -eq 0 ]]; then
    echo "gate_quick: manifest has no test rows" >&2
    exit 2
fi

expected_total=0
ignored_total=0
for i in "${!P_EXPECTED[@]}"; do
    expected_total=$((expected_total + P_EXPECTED[i]))
    ignored_total=$((ignored_total + P_IGNORED[i]))
done

# The curated selection size is part of the contract. Without this check a
# deleted row (or a renamed filter) would quietly shrink the iteration gate and
# lower the reported percentage; re-curating the file and raising this number is
# a reviewed edit, deleting coverage is not.
if [[ $expected_total -ne $SELECTION_TOTAL ]]; then
    echo "gate_quick: FAIL - manifest selects ${expected_total} tests, the curated selection is" \
        "${SELECTION_TOTAL}; restore the row/filter, or re-curate tools/gate_quick_tests.txt and" \
        "update SELECTION_TOTAL in this script in the same commit" >&2
    exit 1
fi

if [[ $LIST_ONLY -eq 1 ]]; then
    echo "gate_quick: selection from tools/gate_quick_tests.txt"
    echo
    for i in "${!P_PKG[@]}"; do
        printf '  %-22s %-14s %-72s %3s%s  %s\n' \
            "${P_PKG[$i]}" "${P_TARGET[$i]}" "${P_FILTER[$i]:-(all)}" \
            "${P_EXPECTED[$i]}" \
            "$( ((P_IGNORED[i])) && printf '+%s' "${P_IGNORED[$i]}")" \
            "${P_NOTE[$i]}"
    done
    echo
    echo "gate_quick: ${expected_total} tests selected in ${#P_PKG[@]} filtered runs" \
        "(${ignored_total} pinned ignored; full suite: $FULL_SUITE_PASSING passing of" \
        "$FULL_SUITE_DISCOVERED discovered, $FULL_SUITE_IGNORED ignored)"
    echo "gate_quick: section 7 static checks run before the selection:" \
        "metamap --check, chunks --check, validate_plan_v0217.py," \
        "export_plan_v0217_svg.py --check, cargo fmt --all -- --check"
    exit 0
fi

# Section 7 static commands that are cheap enough for the iteration loop. They
# run before the workspace build so a broken plan document or unformatted source
# fails in seconds instead of after a compile.
echo "gate_quick: section 7 static checks (plan documents, vectors, formatting)"
static_failures=0
run_static() {
    local label=$1
    shift
    local started status elapsed
    started=$(date +%s%3N)
    local output
    output=$("$@" 2>&1)
    status=$?
    elapsed=$(( $(date +%s%3N) - started ))
    if [[ $status -eq 0 ]]; then
        printf '   PASS  %6d ms  %s\n' "$elapsed" "$label"
    else
        static_failures=$((static_failures + 1))
        printf '   FAIL  %6d ms  %s\n' "$elapsed" "$label"
        printf '%s\n' "$output" | tail -n 20 | sed 's/^/         /'
    fi
}

run_static "python3 tools/build_hk_metamap.py --check" "$PYTHON" tools/build_hk_metamap.py --check
run_static "python3 tools/build_hk_chunks.py --check" "$PYTHON" tools/build_hk_chunks.py --check
run_static "python3 tools/validate_plan_v0217.py" "$PYTHON" tools/validate_plan_v0217.py
run_static "python3 tools/export_plan_v0217_svg.py --check" "$PYTHON" tools/export_plan_v0217_svg.py --check
run_static "cargo fmt --all -- --check" "$CARGO" fmt --all -- --check

if [[ $static_failures -gt 0 ]]; then
    echo "gate_quick: FAIL - $static_failures section 7 static check(s) failed" >&2
    exit 1
fi
echo

# The plan runs every gate with fixture regeneration off: with the switch set,
# `committed_fixture_matches_the_compiler_output` rewrites the fixture instead of
# asserting it. Clear it so a developer shell cannot weaken the selection below.
if [[ -n "${GTCSA_REGEN_WORLD_FIXTURE:-}" ]]; then
    echo "gate_quick: clearing GTCSA_REGEN_WORLD_FIXTURE=${GTCSA_REGEN_WORLD_FIXTURE} (gates never regenerate the fixture)"
    unset GTCSA_REGEN_WORLD_FIXTURE
fi

echo "gate_quick: GTCSA incremental gate (manifest: tools/gate_quick_tests.txt)"
echo "gate_quick: building the workspace test binaries once"

build_json="$(mktemp)"
trap 'rm -f "$build_json"' EXIT

# Cargo's progress goes to stderr; leave it attached so a cold build is not
# silent. Only the JSON artifact stream is captured.
if ! "$CARGO" test --workspace --no-run --message-format=json >"$build_json"; then
    echo "gate_quick: FAIL - the workspace test binaries did not build" >&2
    exit 1
fi

# Map "<package>|<kind>|<target name>" -> test binary, from cargo's artifact
# stream. The package name is the crate directory name, which is what local
# `path+file:///...#<version>` package ids do not carry.
declare -A EXE=() LIB_NAME=()
while IFS= read -r line; do
    [[ $line == *'"executable":"'* ]] || continue
    pkg=""
    kind=""
    name=""
    exe=""
    [[ $line =~ \"manifest_path\":\"([^\"]*)/Cargo.toml\" ]] && pkg="${BASH_REMATCH[1]##*/}"
    [[ $line =~ \"kind\":\[\"([^\"]*)\"\] ]] && kind="${BASH_REMATCH[1]}"
    [[ $line =~ \"target\":\{[^}]*\"name\":\"([^\"]*)\" ]] && name="${BASH_REMATCH[1]}"
    [[ $line =~ \"executable\":\"([^\"]*)\" ]] && exe="${BASH_REMATCH[1]}"
    [[ -z "$pkg" || -z "$exe" ]] && continue
    # `cargo test` also emits the plain app binary (built for `CARGO_BIN_EXE_*`
    # in integration tests). It sits directly at target/<profile>/<name> and
    # boots the game instead of running a libtest harness, and cargo's artifact
    # order is not stable, so never let it overwrite the harness entry.
    exe_rel="${exe#"$ROOT_DIR"/target/}"
    if [[ "$exe_rel" != */*/* && "$(basename "$exe")" == "$name" ]]; then
        continue
    fi
    EXE["$pkg|$kind|$name"]="$exe"
    [[ "$kind" == "lib" ]] && LIB_NAME["$pkg"]="$name"
done < "$build_json"

echo

selected=0
selected_ignored=0
selected_skipped=0
failed_rows=0
drift_rows=0
declare -a failure_log=()
declare -a env_skip_log=()

for i in "${!P_PKG[@]}"; do
    pkg="${P_PKG[$i]}"
    target="${P_TARGET[$i]}"
    filter="${P_FILTER[$i]}"
    expected="${P_EXPECTED[$i]}"
    expected_ignored="${P_IGNORED[$i]}"

    case "$target" in
        lib) key="$pkg|lib|${LIB_NAME[$pkg]:-}" ;;
        bin:*) key="$pkg|bin|${target#bin:}" ;;
        test:*) key="$pkg|test|${target#test:}" ;;
    esac
    exe="${EXE[$key]:-}"
    if [[ -z "$exe" || ! -x "$exe" ]]; then
        echo "gate_quick: FAIL - no test binary for $pkg / $target" >&2
        echo "gate_quick: manifest row: $pkg | $target | $filter" >&2
        exit 2
    fi

    start_ms=$(date +%s%3N)
    # --nocapture keeps the self-skip lines ("skip <test>: no software adapter")
    # visible: libtest counts a self-skipped test as passed, and an environment
    # skip must never be reported as evidence.
    if [[ -n "$filter" ]]; then
        output="$("$exe" "$filter" --nocapture 2>&1)"
    else
        output="$("$exe" --nocapture 2>&1)"
    fi
    status=$?
    elapsed_ms=$(( $(date +%s%3N) - start_ms ))

    summary="$(printf '%s\n' "$output" | grep -E '^test result:' | tail -n 1)"
    passed="$(printf '%s\n' "$summary" | sed -nE 's/^test result: [A-Za-z]+\. ([0-9]+) passed;.*/\1/p')"
    failed="$(printf '%s\n' "$summary" | sed -nE 's/^test result: [A-Za-z]+\. [0-9]+ passed; ([0-9]+) failed;.*/\1/p')"
    ignored="$(printf '%s\n' "$summary" | sed -nE 's/^test result: [A-Za-z]+\. [0-9]+ passed; [0-9]+ failed; ([0-9]+) ignored;.*/\1/p')"
    passed="${passed:-0}"
    failed="${failed:-0}"
    ignored="${ignored:-0}"
    env_skip_lines="$(printf '%s\n' "$output" | grep -E '^skip [A-Za-z0-9_:]+: ' || true)"
    env_skips=0
    if [[ -n "$env_skip_lines" ]]; then
        env_skips="$(printf '%s\n' "$env_skip_lines" | grep -c .)"
    fi

    # A self-skipped test is never coverage: subtract it from the selection and
    # report it in the environment-skip ledger instead.
    selected=$((selected + passed - env_skips))
    selected_ignored=$((selected_ignored + ignored))
    selected_skipped=$((selected_skipped + env_skips))
    if [[ -n "$env_skip_lines" ]]; then
        while IFS= read -r skip_line; do
            env_skip_log+=("$pkg|$skip_line")
        done <<< "$env_skip_lines"
    fi

    verdict="ok"
    if [[ $status -ne 0 || $failed -ne 0 ]]; then
        verdict="FAIL"
        failed_rows=$((failed_rows + 1))
        failure_log+=("$(printf '%s\n' "$output" \
            | grep -E '^(test .* FAILED|failures:|-{4} .* stdout -{4}|thread .* panicked)' \
            | head -n 20)")
    elif [[ $passed -eq 0 ]]; then
        verdict="NO MATCH"
        drift_rows=$((drift_rows + 1))
    elif [[ $passed -lt $expected ]]; then
        verdict="DRIFT (expected $expected)"
        drift_rows=$((drift_rows + 1))
    elif [[ $ignored -ne $expected_ignored ]]; then
        # An ignored test is not a pass. Pinning the count catches a new
        # `#[ignore]` that silently removes coverage, and a restored test.
        verdict="IGNORED DRIFT (expected $expected_ignored, got $ignored)"
        drift_rows=$((drift_rows + 1))
    elif [[ $passed -gt $expected ]]; then
        # No upward tolerance: a filter that gained tests is coverage the owner
        # has to rank deliberately. Leaving it as a "+N newly selected" note let
        # the Wave 4 tests hide behind a stale expected count, so both directions
        # are drift now and the row has to be re-pinned on purpose.
        verdict="DRIFT (expected $expected, got $passed)"
        drift_rows=$((drift_rows + 1))
    fi

    printf '  %-22s %-14s %-72s %3d/%3d%s %6d ms  %s%s\n' \
        "$pkg" "$target" "${filter:-(all)}" "$passed" "$expected" \
        "$( ((expected_ignored)) && printf '+%s' "$expected_ignored")" \
        "$elapsed_ms" "$verdict" \
        "$( ((env_skips)) && printf '  [%d env-skipped]' "$env_skips")"

    if [[ "$verdict" == "FAIL" ]]; then
        printf '%s\n' "$output" | grep -E '^(test .* FAILED|test result:)' | sed 's/^/      /'
    fi
done

echo
if [[ $failed_rows -gt 0 ]]; then
    echo "gate_quick: $failed_rows failing selection group(s):"
    for entry in "${failure_log[@]}"; do
        [[ -n "$entry" ]] && printf '%s\n' "$entry" | sed 's/^/  /'
    done
    echo
fi

pct="$(awk -v a="$selected" -v b="$FULL_SUITE_PASSING" 'BEGIN { printf "%.1f", (a / b) * 100 }')"
echo "gate_quick: selected $selected executed tests (manifest expects at least $expected_total)" \
    "= ${pct}% of the ${FULL_SUITE_PASSING}-test runnable full suite"
echo "gate_quick: $selected_ignored selected test(s) reported as ignored (never counted as passed);" \
    "full suite discovers ${FULL_SUITE_DISCOVERED} tests, $FULL_SUITE_IGNORED of them ignored"

if [[ $selected_skipped -gt 0 ]]; then
    echo "gate_quick: $selected_skipped selected test(s) environment-skipped, never counted as passed:"
    for entry in "${env_skip_log[@]}"; do
        printf '            %-22s %s\n' "${entry%%|*}" "${entry#*|}"
    done
fi

if [[ $failed_rows -gt 0 || $drift_rows -gt 0 ]]; then
    echo "gate_quick: FAIL - $failed_rows failing group(s), $drift_rows selection drift(s)"
    echo "gate_quick: fix the failures or re-rank tools/gate_quick_tests.txt; do not skip tests"
    exit 1
fi

echo "gate_quick: PASS"
echo "gate_quick: deferred to tools/gate_full.sh: python3 -m unittest discover -s tools/tests,"
echo "            cargo test --workspace, cargo check --workspace --all-targets,"
echo "            cargo build --locked --release, the double regeneration and the packaged run"
exit 0
