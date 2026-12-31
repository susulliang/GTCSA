#!/usr/bin/env bash
# GTCSA v0.2.7 wave gate: the minimal check between waves and between
# intermediate integrations. The full suite and the release gate are reserved
# for the pre-release candidate and run only on the final tagged tree.
#
# The standing policy (docs/gate-test-selection.md section 8) splits the gates:
#
#   * every wave / intermediate integration -> tools/gate_wave.sh (this script)
#   * pre-release candidate and the final tagged tree -> tools/gate_release.sh
#     (which is tools/gate_full.sh: section 7, the workspace suite, the double
#     regeneration, the packaged and fresh-checkout runs)
#
# A wave gate is not a quick gate and not a release gate. It answers one
# question in a couple of minutes: "did this wave break the compiled world?"
# It runs, in order:
#
#   cargo fmt --all -- --check
#   cargo check -p <crate> --all-targets          (default crate: GTCSA)
#   python3 tools/validate_plan_v0217.py           only when plan data changed
#   python3 tools/export_plan_v0217_svg.py --check only when plan data changed
#   a pinned list of world invariants (below), each one filtered run against the
#   GTCSA test binary built once for the gate
#
# Plan data changed means a `git diff` against --base (default origin/main) plus
# the untracked files touches `assets/maps/hk_downtown/plan_v0217/**`,
# `tools/plan_v0217*`, or the checker itself (`tools/validate_plan_v0217.py`,
# `tools/export_plan_v0217*.py`). The two checker files are included on purpose:
# the wave that edits a checker is the wave that has to run it. Every other wave
# skips those two steps and says so in the report.
#
# The pinned list is deliberately small (12 tests, not a second quick gate). Each
# row is one invariant that fails loudly when the world breaks:
#
#   district compile / committed fixture   the sixty-chunk dispositions and the
#                                          byte-identical world fixture
#   pilot / kit test paths                 the W1 pilot block and the W3 kit
#   metamap lane geometry                  floor-addressed chunks and the
#                                          sampled curved centreline
#   lane graph                             the authored graph stays the single
#                                          lane source and matches the metamap
#   vehicle support                        deck-qualified spawn slots and static
#                                          wheel contact
#   editor ids                             committed documents index stable ids
#   minimap ids                            compiled ids drive the minimap
#
# Every row is pinned in both directions: fewer passing tests, more passing
# tests, or a non-zero exit fails the gate. No test is deleted, renamed or
# `#[ignore]`d to make a wave green -- the full suite still runs in
# tools/gate_full.sh and its totals are still asserted there.
#
# Usage:
#   tools/gate_wave.sh                             # gate against origin/main
#   tools/gate_wave.sh --base v0.2.6               # gate against an older ref
#   tools/gate_wave.sh --crate engine_render       # lane touched one engine crate
#   tools/gate_wave.sh --list                      # print the plan, run nothing
#   CARGO=/path/to/cargo PYTHON=/path/to/python3 tools/gate_wave.sh
#
# Exit status: 0 every step passed or was explicitly skipped, 1 a step failed,
# 2 the checkout, a pinned row or a tool is unusable.

set -uo pipefail

ROOT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
CARGO="${CARGO:-cargo}"
PYTHON="${PYTHON:-python3}"
BASE_REF="origin/main"
CRATE="GTCSA"
LIST_ONLY=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --base)
            [[ $# -ge 2 ]] || { echo "gate_wave: --base needs a git ref" >&2; exit 2; }
            BASE_REF="$2"
            shift 2
            ;;
        --crate)
            [[ $# -ge 2 ]] || { echo "gate_wave: --crate needs a package name" >&2; exit 2; }
            CRATE="$2"
            shift 2
            ;;
        --list) LIST_ONLY=1; shift ;;
        -h|--help)
            sed -n '2,60p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            echo "gate_wave: unknown argument '$1'" >&2
            exit 2
            ;;
    esac
done

# Pinned world invariants: <libtest filter>|<expected passing>|<why>.
# `cargo test -p GTCSA --bin GTCSA <filter>` is the same target and filter form
# as the plan's section 7 bin filters, so a row here resolves to the same test
# the release gate runs.
WAVE_TESTS=(
    "city_chunks::district_plan::tests::accepted_districts_compile_all_sixty_chunk_dispositions|1|district compile: every accepted district reaches the sixty chunks"
    "city_chunks::district_plan::tests::committed_fixture_matches_the_compiler_output|1|district fixture: committed world document equals the compiler output"
    "city_chunks::pilot::tests::two_compiles_are_byte_identical_and_committed_fixture_matches|1|pilot path: two compiles are byte-identical to the fixture"
    "city_chunks::kit_w3::tests::kit_has_four_families_and_two_conditions|1|kit path: the W3 building kit keeps its four families"
    "metamap::schema::tests::chunks_are_floor_addressed_and_lanes_stay_inside_their_chunk|1|metamap geometry: chunks are floor-addressed and lanes stay inside"
    "metamap::spatial_index::tests::w2_curved_lane_uses_the_sampled_centreline|1|metamap geometry: the curved lane snaps to its sampled centreline"
    "lane_graph::tests::authored_graph_is_the_single_lane_source|1|lane graph: the authored graph stays the single lane source"
    "lane_graph::tests::metamap_source_reproduces_the_authored_driving_graph|1|lane graph: the compiled metamap reproduces the driving graph"
    "vehicles::registry::tests::w2_spawn_slot_prefers_deck_qualified_authored_support_and_records_it|1|vehicle support: deck-qualified spawn slots are preferred and recorded"
    "vehicles::tests::authored_wheel_mounts_keep_static_contact_on_the_ground|1|vehicle support: authored wheel mounts keep static ground contact"
    "editor::world::tests::committed_documents_parse_and_index_stable_ids|1|editor ids: committed documents index stable lot ids"
    "minimap_data::tests::compiled_ids_drive_the_minimap_and_one_switch_keeps_the_other_four|1|minimap ids: compiled ids drive the minimap, one switch keeps the rest"
)

# Paths whose change makes the plan validator and exporter mandatory. Prefixes,
# so a directory and the scripts inside it match as well as the documents.
PLAN_PREFIXES=(
    "assets/maps/hk_downtown/plan_v0217/"
    "tools/plan_v0217"
    "tools/validate_plan_v0217.py"
    "tools/export_plan_v0217"
)

if [[ $LIST_ONLY -eq 1 ]]; then
    echo "gate_wave: GTCSA v0.2.7 wave gate (minimal; full gate is tools/gate_release.sh)"
    echo
    echo "  step  command"
    printf '  %-4s %s\n' 1 "cargo fmt --all -- --check"
    printf '  %-4s %s\n' 2 "cargo check -p $CRATE --all-targets"
    printf '  %-4s %s\n' 3 "python3 tools/validate_plan_v0217.py            (plan data changed vs $BASE_REF)"
    printf '  %-4s %s\n' 4 "python3 tools/export_plan_v0217_svg.py --check  (plan data changed vs $BASE_REF)"
    printf '  %-4s %s\n' 5 "the pinned world invariants below"
    echo
    echo "  plan-change triggers (prefix match on the diff against $BASE_REF):"
    for prefix in "${PLAN_PREFIXES[@]}"; do
        echo "    $prefix"
    done
    echo
    echo "  pinned invariants (${#WAVE_TESTS[@]} filtered runs against one test binary):"
    total=0
    for row in "${WAVE_TESTS[@]}"; do
        IFS='|' read -r filter expected note <<< "$row"
        total=$((total + expected))
        printf '    %-100s %2s  %s\n' "$filter" "$expected" "$note"
    done
    echo
    echo "  ${total} tests selected; the workspace suite, the release build, the double"
    echo "  regeneration and the packaged runs are not run here by design."
    exit 0
fi

if [[ ! -d "$ROOT_DIR/.git" ]]; then
    echo "gate_wave: $ROOT_DIR is not a git checkout" >&2
    exit 2
fi
if ! command -v "$CARGO" >/dev/null 2>&1; then
    echo "gate_wave: '$CARGO' not found on PATH (set CARGO=/path/to/cargo)" >&2
    exit 2
fi
if ! command -v "$PYTHON" >/dev/null 2>&1; then
    echo "gate_wave: '$PYTHON' not found on PATH (set PYTHON=/path/to/python3)" >&2
    exit 2
fi

cd "$ROOT_DIR" || exit 2

if ! BASE_SHA="$(git rev-parse --verify --quiet "$BASE_REF^{commit}")"; then
    echo "gate_wave: cannot resolve --base '$BASE_REF' to a commit" >&2
    exit 2
fi

# Gates never regenerate the committed world fixture: with the switch set,
# `committed_fixture_matches_the_compiler_output` rewrites the fixture instead
# of asserting it.
if [[ -n "${GTCSA_REGEN_WORLD_FIXTURE:-}" ]]; then
    echo "gate_wave: clearing GTCSA_REGEN_WORLD_FIXTURE=${GTCSA_REGEN_WORLD_FIXTURE} (gates never regenerate the fixture)"
    unset GTCSA_REGEN_WORLD_FIXTURE
fi

now_ms() { date +%s%3N; }

FAILURES=0
declare -a SKIPPED=()
STEP_NAMES=() STEP_MS=() STEP_VERDICT=()

record() {
    STEP_NAMES+=("$1")
    STEP_MS+=("$2")
    STEP_VERDICT+=("$3")
}

# Run one command, capture its output, print PASS/FAIL plus the first lines of a
# failure. The output is kept so a red step names the real error, not just an
# exit code.
run_step() {
    local label=$1
    shift
    local started elapsed status output
    started=$(now_ms)
    output=$("$@" 2>&1)
    status=$?
    elapsed=$(( $(now_ms) - started ))
    if [[ $status -eq 0 ]]; then
        record "$label" "$elapsed" "PASS"
        printf '   PASS  %6d ms  %s\n' "$elapsed" "$label"
    else
        record "$label" "$elapsed" "FAIL"
        FAILURES=$((FAILURES + 1))
        printf '   FAIL  %6d ms  %s (exit %d)\n' "$elapsed" "$label" "$status"
        printf '%s\n' "$output" | tail -n 20 | sed 's/^/         /'
    fi
    return $status
}

echo "gate_wave: GTCSA v0.2.7 wave gate"
echo "gate_wave: base $(git rev-parse --short "$BASE_SHA") ($BASE_REF), HEAD $(git rev-parse --short HEAD)," \
    "crate $CRATE"
echo "gate_wave: minimal between waves; tools/gate_release.sh is the pre-release gate"
echo

# 1. Formatting. Cheap, and a formatting break is always the developer's, never
#    the environment's.
echo "== format"
run_step "cargo fmt --all -- --check" "$CARGO" fmt --all -- --check
echo

# 2. Scoped compile. One crate, every target: enough to catch a broken module,
#    a missing dependency edge or a test that no longer compiles, without paying
#    for the whole workspace.
echo "== scoped compile"
if ! run_step "cargo check -p $CRATE --all-targets" "$CARGO" check -p "$CRATE" --all-targets; then
    echo
    echo "gate_wave: FAIL - the scoped compile failed; the pinned tests cannot run" >&2
    printf 'gate_wave: %d step(s) ran, %d failed\n' "${#STEP_NAMES[@]}" "$FAILURES" >&2
    exit 1
fi
echo

# 3. Plan validator and exporter, only when plan data or the checker changed.
echo "== plan documents"
declare -a PLAN_CHANGES=()
while IFS= read -r path; do
    [[ -z "$path" ]] && continue
    for prefix in "${PLAN_PREFIXES[@]}"; do
        if [[ "$path" == "$prefix"* ]]; then
            PLAN_CHANGES+=("$path")
            break
        fi
    done
done < <(
    {
        git diff --name-only "$BASE_SHA" --
        git ls-files --others --exclude-standard
    } | sort -u
)

if [[ ${#PLAN_CHANGES[@]} -eq 0 ]]; then
    echo "   SKIP           plan validator and exporter: no plan data or checker change" \
        "since $(git rev-parse --short "$BASE_SHA")"
    SKIPPED+=("plan validator + exporter (no plan data change since $(git rev-parse --short "$BASE_SHA"))")
else
    echo "   plan data changed since $(git rev-parse --short "$BASE_SHA") (${#PLAN_CHANGES[@]} path(s)):"
    printf '%s\n' "${PLAN_CHANGES[@]}" | head -n 10 | sed 's/^/     /'
    if [[ ${#PLAN_CHANGES[@]} -gt 10 ]]; then
        echo "     ... $(( ${#PLAN_CHANGES[@]} - 10 )) more"
    fi
    run_step "python3 tools/validate_plan_v0217.py" "$PYTHON" tools/validate_plan_v0217.py
    run_step "python3 tools/export_plan_v0217_svg.py --check" \
        "$PYTHON" tools/export_plan_v0217_svg.py --check
fi
echo

# 4. Pinned world invariants. Build the test binary once, resolve it from cargo's
#    artifact stream, then run each row against that binary directly. A per-row
#    `cargo test` would pay cargo's startup and fingerprint cost (tens of seconds
#    on a cold or slow target directory) twelve times; the rows are plain libtest
#    filters, so the binary is the only thing needed.
echo "== pinned world invariants (${#WAVE_TESTS[@]} rows)"
build_json="$(mktemp)"
build_err="$(mktemp)"
trap 'rm -f "$build_json" "$build_err"' EXIT
started=$(now_ms)
if ! "$CARGO" test -p GTCSA --bin GTCSA --no-run --message-format=json \
    >"$build_json" 2>"$build_err"; then
    elapsed=$(( $(now_ms) - started ))
    record "cargo test -p GTCSA --bin GTCSA --no-run" "$elapsed" "FAIL"
    FAILURES=$((FAILURES + 1))
    echo "gate_wave: FAIL - the GTCSA test binary did not build" >&2
    tail -n 20 "$build_err" | sed 's/^/         /' >&2
    exit 1
fi
TEST_EXE=""
while IFS= read -r line; do
    [[ $line == *'"executable":"'* ]] || continue
    [[ $line =~ \"profile\":\{[^}]*\"test\":true ]] || continue
    [[ $line =~ \"manifest_path\":\"([^\"]*)/crates/GTCSA/Cargo.toml\" ]] || continue
    [[ $line =~ \"name\":\"GTCSA\" ]] || continue
    [[ $line =~ \"executable\":\"([^\"]*)\" ]] && TEST_EXE="${BASH_REMATCH[1]}"
done < "$build_json"
elapsed=$(( $(now_ms) - started ))
record "cargo test -p GTCSA --bin GTCSA --no-run" "$elapsed" "PASS"
printf '   PASS  %6d ms  %s\n' "$elapsed" "cargo test -p GTCSA --bin GTCSA --no-run"
if [[ -z "$TEST_EXE" || ! -x "$TEST_EXE" ]]; then
    echo "gate_wave: FAIL - could not resolve the GTCSA test binary from cargo's artifact stream" >&2
    exit 2
fi

TESTS_RAN=0
TESTS_EXPECTED=0
for row in "${WAVE_TESTS[@]}"; do
    IFS='|' read -r filter expected note <<< "$row"
    TESTS_EXPECTED=$((TESTS_EXPECTED + expected))
    started=$(now_ms)
    output=$("$TEST_EXE" "$filter" --nocapture 2>&1)
    status=$?
    elapsed=$(( $(now_ms) - started ))
    summary="$(printf '%s\n' "$output" | grep -E '^test result:' | tail -n 1)"
    passed="$(printf '%s\n' "$summary" | sed -nE 's/^test result: [A-Za-z]+\. ([0-9]+) passed;.*/\1/p')"
    failed="$(printf '%s\n' "$summary" | sed -nE 's/^test result: [A-Za-z]+\. [0-9]+ passed; ([0-9]+) failed;.*/\1/p')"
    passed="${passed:-0}"
    failed="${failed:-0}"
    TESTS_RAN=$((TESTS_RAN + passed))

    verdict="ok"
    if [[ $status -ne 0 || $failed -ne 0 ]]; then
        verdict="FAIL"
        FAILURES=$((FAILURES + 1))
    elif [[ $passed -eq 0 ]]; then
        verdict="NO MATCH"
        FAILURES=$((FAILURES + 1))
    elif [[ $passed -ne $expected ]]; then
        verdict="DRIFT (expected $expected)"
        FAILURES=$((FAILURES + 1))
    fi
    printf '  %-6s %6d ms  %2d/%2d  %s\n' "$verdict" "$elapsed" "$passed" "$expected" "$filter"
    if [[ "$verdict" != "ok" ]]; then
        printf '         %s\n' "$note"
        printf '%s\n' "$output" | grep -E '^(test .* FAILED|test result:|thread .* panicked)' \
            | head -n 6 | sed 's/^/         /'
    fi
done
echo

# 5. Report: name what ran, what was skipped, and what this gate never covers.
{
    echo "gate_wave: ledger"
    for i in "${!STEP_NAMES[@]}"; do
        printf '  %-4s %6s ms  %s\n' "${STEP_VERDICT[$i]}" "${STEP_MS[$i]}" "${STEP_NAMES[$i]}"
    done
    printf '  %-4s %6s      %s\n' "INFO" "$TESTS_RAN" \
        "pinned tests executed of $TESTS_EXPECTED selected"
    echo
    if [[ ${#SKIPPED[@]} -gt 0 ]]; then
        echo "gate_wave: skipped by this run (named, never implied):"
        for entry in "${SKIPPED[@]}"; do
            echo "  $entry"
        done
    fi
    echo "gate_wave: not run here by design (pre-release only):"
    echo "  cargo test --workspace, cargo check --workspace --all-targets,"
    echo "  cargo build --locked --release -p GTCSA --bin GTCSA,"
    echo "  tools/gate_regen.sh (+ --self-test), tools/gate_package.sh (+ --fresh-checkout),"
    echo "  python3 -m unittest discover -s tools/tests -- all of them in tools/gate_release.sh"
}

if [[ $FAILURES -gt 0 ]]; then
    echo "gate_wave: FAIL - $FAILURES failure(s); the pre-release gate must not run on this tree"
    exit 1
fi
echo "gate_wave: PASS - formatting, $CRATE compile check, $TESTS_RAN pinned world invariants"
exit 0
