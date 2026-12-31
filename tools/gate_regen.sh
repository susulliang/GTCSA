#!/usr/bin/env bash
# GTCSA v0.2.6 section 7: the double offline regeneration gate.
#
# The plan requires the map documents to be rebuilt twice, offline, into
# isolated working trees and then compared by digest (and by SVG bytes once a
# vector exporter has produced one):
#
#   "Run from an integrated checkout with GTCSA_REGEN_WORLD_FIXTURE unset;
#    intentional fixture regeneration is a separate reviewed action. --check
#    validates the map documents; also rebuild twice offline into isolated
#    working trees and compare digests/SVG bytes."
#
# Each throwaway tree contains only the files the compilers, the W0 validator
# and the W0 exporter read, so an accidental dependency on the rest of the
# checkout (or on the network) fails loudly:
#
#   * tree A and tree B each regenerate metamap.json then building_lots.json;
#   * A and B must match byte for byte (determinism);
#   * A must also match the committed documents (the checkout is current);
#   * in both trees tools/validate_plan_v0217.py and
#     tools/export_plan_v0217_svg.py --check must pass, and every regenerated
#     SVG must be byte-identical between A, B and the committed vectors.
#
# Every step is checked on its own. Before v026/w2-gates the validator ran
# inside an unchecked subshell, so a plan the validator rejected still produced
# an "SVG exporter: PASS" line and a green gate: the exporter that ran last
# masked the validator's exit status. A failure now stops the tree, prints the
# tool's own error text and fails the gate. `--self-test` pins that behaviour
# with an intentionally invalid plan fixture.
#
# The third-party Night City city_plan.png under target_look/ is a visual
# reference only. target_look/ and the root target.tiff are staged because the
# W0 validator records their digests (INV-022); no generator reads them, and the
# validator rejects any document that treats them as a plan source.
#
# Network access is redirected to a closed proxy for the child processes, so a
# generator that starts fetching instead of reading tools/cache/ fails.
#
# Usage:
#   tools/gate_regen.sh             # stage two trees, regenerate, compare
#   tools/gate_regen.sh --keep      # keep the trees for inspection
#   tools/gate_regen.sh --self-test # prove an invalid plan fails the gate
#   tools/gate_regen.sh --plan-fixture DIR
#                                   # run the gate against another plan_v0217
#                                   # directory (regression checks)
#
# Exit status: 0 all comparisons passed (or, for --self-test, the invalid
# fixture was rejected), 1 a mismatch, a failing plan tool or a self-test that
# did not reject the fixture, 2 the checkout or a tool is unusable.

set -uo pipefail

ROOT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
PYTHON="${PYTHON:-python3}"
KEEP=0
SELF_TEST=0
PLAN_FIXTURE=""

while [[ $# -gt 0 ]]; do
    case "$1" in
        --keep) KEEP=1; shift ;;
        --self-test) SELF_TEST=1; shift ;;
        --plan-fixture)
            [[ $# -ge 2 ]] || { echo "gate_regen: --plan-fixture needs a directory" >&2; exit 2; }
            PLAN_FIXTURE="$2"
            shift 2
            ;;
        -h|--help)
            sed -n '2,50p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            echo "gate_regen: unknown argument '$1' (see --help)" >&2
            exit 2
            ;;
    esac
done

if ! command -v "$PYTHON" >/dev/null 2>&1; then
    echo "gate_regen: '$PYTHON' not found on PATH (set PYTHON=/path/to/python3)" >&2
    exit 2
fi

MAP_DIR="$ROOT_DIR/assets/maps/hk_downtown"
PLAN_SRC="$MAP_DIR/plan_v0217"
SVG_EXPORTER_REL="tools/export_plan_v0217_svg.py"
VALIDATOR_REL="tools/validate_plan_v0217.py"
for required in \
    "$ROOT_DIR/tools/build_hk_metamap.py" \
    "$ROOT_DIR/tools/build_hk_chunks.py" \
    "$ROOT_DIR/tools/hk_editor_overrides.py" \
    "$ROOT_DIR/tools/cache/hk_osm_raw.json" \
    "$ROOT_DIR/crates/GTCSA/src/metamap/fixtures/hk_central_v022.json" \
    "$ROOT_DIR/crates/GTCSA/src/city_chunks/geography.rs" \
    "$MAP_DIR/metamap.json" \
    "$MAP_DIR/building_lots.json" \
    "$PLAN_SRC/schema.json" \
    "$PLAN_SRC/spines.json" \
    "$PLAN_SRC/ports.json"; do
    if [[ ! -e "$required" ]]; then
        echo "gate_regen: missing required input: ${required#"$ROOT_DIR"/}" >&2
        exit 2
    fi
done

# The plan runs every gate with fixture regeneration off: with the switch set,
# `committed_fixture_matches_the_compiler_output` rewrites the fixture instead
# of asserting it. Clear it here so a shell from a previous capture run cannot
# weaken any cargo gate this release gate goes on to run.
if [[ -n "${GTCSA_REGEN_WORLD_FIXTURE:-}" ]]; then
    echo "gate_regen: clearing GTCSA_REGEN_WORLD_FIXTURE=${GTCSA_REGEN_WORLD_FIXTURE} (gates never regenerate the Rust fixture)"
    unset GTCSA_REGEN_WORLD_FIXTURE
fi

WORK="$(mktemp -d "${TMPDIR:-/tmp}/gtcsa-gate-regen.XXXXXX")" || {
    echo "gate_regen: cannot create a temporary directory" >&2
    exit 2
}
cleanup() {
    if [[ $KEEP -eq 1 ]]; then
        echo "gate_regen: kept working trees under $WORK"
    else
        rm -rf "$WORK"
    fi
}
trap cleanup EXIT

# Uses the same seeds as the real compilers: no extra flags, no network.
stage_tree() {
    local tree="$1"
    mkdir -p \
        "$tree/tools/cache" \
        "$tree/crates/GTCSA/src/metamap/fixtures" \
        "$tree/crates/GTCSA/src/city_chunks" \
        "$tree/assets/maps/hk_downtown" || return 1
    # Every top-level tool module travels, so the W0 validator, the W0 exporter
    # and any sibling import they grow resolve without editing this list.
    cp -a "$ROOT_DIR"/tools/*.py "$tree/tools/" || return 1
    cp -a "$ROOT_DIR/tools/cache/hk_osm_raw.json" "$tree/tools/cache/" || return 1
    cp -a \
        "$ROOT_DIR/crates/GTCSA/src/metamap/fixtures/hk_central_v022.json" \
        "$tree/crates/GTCSA/src/metamap/fixtures/" || return 1
    cp -a \
        "$ROOT_DIR/crates/GTCSA/src/city_chunks/geography.rs" \
        "$tree/crates/GTCSA/src/city_chunks/" || return 1
    # The regeneration path validates editor_overrides.json against the
    # committed pair, so the tree starts from exactly those documents. The same
    # copy carries plan_v0217/ and any committed SVG into the tree.
    cp -a "$MAP_DIR/." "$tree/assets/maps/hk_downtown/" || return 1
    # --plan-fixture / --self-test swap the plan documents the W0 tools read.
    if [[ "$PLAN_SRC" != "$MAP_DIR/plan_v0217" ]]; then
        rm -rf "$tree/assets/maps/hk_downtown/plan_v0217" || return 1
        cp -a "$PLAN_SRC" "$tree/assets/maps/hk_downtown/plan_v0217" || return 1
    fi
    # The W0 validator records the digest of every reviewed reference image
    # (INV-022) and rejects any document that treats one as a plan input, so the
    # images travel as validation inputs only. No generator reads them: the
    # compilers take tools/cache and the committed map documents.
    if [[ -d "$ROOT_DIR/target_look" ]]; then
        cp -a "$ROOT_DIR/target_look" "$tree/target_look" || return 1
    fi
    if [[ -e "$ROOT_DIR/target.tiff" ]]; then
        cp -a "$ROOT_DIR/target.tiff" "$tree/target.tiff" || return 1
    fi
    # The W0 exporter compares its rebuild against the committed vectors, so the
    # vector tree travels with the isolated checkout.
    if [[ -d "$ROOT_DIR/captures/v026/plan" ]]; then
        mkdir -p "$tree/captures/v026" || return 1
        cp -a "$ROOT_DIR/captures/v026/plan" "$tree/captures/v026/" || return 1
    fi
}

# Run one step inside a tree and stop the tree on the first failure, keeping the
# failing tool's own stdout/stderr on screen. `label` is what the log names.
run_tree_step() {
    local tree="$1"
    local label="$2"
    shift 2
    echo "gate_regen: [$label]"
    (
        cd "$tree" || exit 1
        "$@"
    )
    local status=$?
    if [[ $status -ne 0 ]]; then
        echo "gate_regen: FAIL - $label exited $status in the isolated tree"
    fi
    return $status
}

regenerate() {
    local tree="$1"
    # A closed proxy makes a generator that starts fetching fail instead of
    # silently succeeding on a network this gate does not control.
    export http_proxy="http://127.0.0.1:9" https_proxy="http://127.0.0.1:9" \
        HTTP_PROXY="http://127.0.0.1:9" HTTPS_PROXY="http://127.0.0.1:9" \
        ALL_PROXY="http://127.0.0.1:9" all_proxy="http://127.0.0.1:9" \
        NO_PROXY="" no_proxy=""
    unset GTCSA_REGEN_WORLD_FIXTURE GTCSA_ASSET_ROOT

    run_tree_step "$tree" "build_hk_metamap.py" "$PYTHON" tools/build_hk_metamap.py || return 1
    run_tree_step "$tree" "build_hk_chunks.py" "$PYTHON" tools/build_hk_chunks.py || return 1
    run_tree_step "$tree" "build_hk_metamap.py --check" "$PYTHON" tools/build_hk_metamap.py --check || return 1
    run_tree_step "$tree" "build_hk_chunks.py --check" "$PYTHON" tools/build_hk_chunks.py --check || return 1

    if [[ -f "$tree/$SVG_EXPORTER_REL" ]]; then
        # The validator is its own step: its exit status propagates, so an
        # invalid plan can never be masked by the exporter that runs after it.
        run_tree_step "$tree" "validate_plan_v0217.py" "$PYTHON" "$VALIDATOR_REL" || return 1
        run_tree_step "$tree" "export_plan_v0217_svg.py --check" \
            "$PYTHON" "$SVG_EXPORTER_REL" --check || return 1
        # A second, independent write lets the two trees be compared by bytes
        # without trusting the committed copy.
        run_tree_step "$tree" "export_plan_v0217_svg.py --out-dir .gate-vectors" \
            "$PYTHON" "$SVG_EXPORTER_REL" --out-dir .gate-vectors || return 1
        touch "$tree/.gate-plan-verified" || return 1
    fi
    return 0
}

digest_of() {
    "$PYTHON" - "$1" <<'PY'
import hashlib
import sys
from pathlib import Path

path = Path(sys.argv[1])
print(hashlib.sha256(path.read_bytes()).hexdigest())
PY
}

# Stage, regenerate and compare. Returns 0 only when both trees agree with each
# other, with the committed documents and with the committed vectors.
run_flow() {
    local tree

    echo "gate_regen: GTCSA v0.2.6 double offline regeneration"
    if [[ "$PLAN_SRC" != "$MAP_DIR/plan_v0217" ]]; then
        echo "gate_regen: plan documents from $PLAN_SRC"
    fi
    echo

    for tree in a b; do
        echo "gate_regen: staging isolated tree $tree"
        if ! stage_tree "$WORK/$tree"; then
            echo "gate_regen: FAIL - could not stage tree $tree"
            return 1
        fi
        echo "gate_regen: regenerating tree $tree (network closed)"
        if ! regenerate "$WORK/$tree"; then
            echo "gate_regen: FAIL - regeneration failed in tree $tree"
            return 1
        fi
        echo
    done

    local failures=0
    local relative a b committed digest_a digest_b digest_committed verdict
    echo "gate_regen: comparing regenerated documents"
    for relative in assets/maps/hk_downtown/metamap.json assets/maps/hk_downtown/building_lots.json; do
        a="$WORK/a/$relative"
        b="$WORK/b/$relative"
        committed="$ROOT_DIR/$relative"
        digest_a="$(digest_of "$a")"
        digest_b="$(digest_of "$b")"
        digest_committed="$(digest_of "$committed")"
        verdict="ok"
        if ! cmp -s "$a" "$b"; then
            verdict="FAIL tree A != tree B"
            failures=$((failures + 1))
        elif ! cmp -s "$a" "$committed"; then
            verdict="FAIL tree A != committed"
            failures=$((failures + 1))
        fi
        printf '  %-46s sha256 %s..  %s\n' "$relative" "${digest_a:0:16}" "$verdict"
        if [[ "$digest_a" != "$digest_b" ]]; then
            printf '  %-46s tree B   %s..\n' "" "${digest_b:0:16}"
        fi
        if [[ "$digest_a" != "$digest_committed" ]]; then
            printf '  %-46s commit %s..\n' "" "${digest_committed:0:16}"
        fi
    done

    # SVG half of the plan's "digests/SVG bytes" comparison. The PASS line is
    # only allowed when both trees recorded a completed validator + exporter
    # run, so a rejected plan cannot be reported as verified vectors.
    if [[ -f "$ROOT_DIR/$SVG_EXPORTER_REL" ]]; then
        if [[ -f "$WORK/a/.gate-plan-verified" && -f "$WORK/b/.gate-plan-verified" ]]; then
            echo "  SVG exporter: PASS - validate_plan_v0217.py and $SVG_EXPORTER_REL --check passed in both trees"
        else
            echo "  SVG exporter: FAIL - the plan tools did not verify in both trees"
            failures=$((failures + 1))
        fi
        # Prefer the freshly written vectors; fall back to whatever SVG the tree holds.
        local svg_root="$WORK/a"
        if [[ -d "$WORK/a/.gate-vectors" ]]; then
            svg_root="$WORK/a/.gate-vectors"
        fi
        local svg_found=0
        while IFS= read -r -d '' svg; do
            svg_found=$((svg_found + 1))
            relative="${svg#"$WORK/a/"}"
            if ! cmp -s "$WORK/a/$relative" "$WORK/b/$relative"; then
                echo "  $relative: FAIL tree A != tree B"
                failures=$((failures + 1))
            else
                echo "  $relative: ok (SVG bytes identical)"
            fi
        done < <(find "$svg_root" -type f -name '*.svg' -print0 2>/dev/null)

        if [[ $svg_found -eq 0 ]]; then
            echo "  SVG bytes: SKIP - the exporter --check passed but wrote no SVG document in the trees"
        else
            echo "  SVG bytes: PASS - $svg_found regenerated document(s) byte-identical between trees"
        fi
    else
        echo "  SVG documents: SKIP - $SVG_EXPORTER_REL does not exist yet;"
        echo "                 the optional W0 SVG-byte check activates automatically when it lands"
    fi

    echo
    if [[ $failures -ne 0 ]]; then
        echo "gate_regen: FAIL - $failures comparison(s) disagreed"
        return 1
    fi
    echo "gate_regen: PASS - both trees are byte-identical and match the committed documents"
    return 0
}

# An intentionally invalid plan fixture: a reference state outside the schema
# enum, which INV-022 must reject. The mutation only touches the throwaway copy.
make_invalid_plan() {
    local broken="$1"
    cp -a "$PLAN_SRC" "$broken" || return 1
    "$PYTHON" - "$broken/spines.json" <<'PY' || return 1
import json
import sys
from pathlib import Path

path = Path(sys.argv[1])
document = json.loads(path.read_text())
review = document.setdefault("reference_review", {})
review["state"] = "self_test_invalid_state"
path.write_text(json.dumps(document, indent=2, sort_keys=True) + "\n")
PY
}

if [[ $SELF_TEST -eq 1 ]]; then
    if [[ -n "$PLAN_FIXTURE" ]]; then
        echo "gate_regen: --self-test builds its own fixture; drop --plan-fixture" >&2
        exit 2
    fi
    BROKEN_PLAN="$WORK/plan_v0217_invalid"
    if ! make_invalid_plan "$BROKEN_PLAN"; then
        echo "gate_regen: FAIL - could not build the invalid plan fixture" >&2
        exit 2
    fi
    PLAN_SRC="$BROKEN_PLAN"
    echo "gate_regen: self-test - the gate must fail on an invalid plan fixture"
    fixture_output="$(run_flow 2>&1)"
    fixture_status=$?
    printf '%s\n' "$fixture_output"
    echo
    if [[ $fixture_status -eq 0 ]]; then
        echo "gate_regen: self-test FAIL - the gate passed an invalid plan fixture"
        exit 1
    fi
    if [[ "$fixture_output" != *"INV-022"* ]]; then
        echo "gate_regen: self-test FAIL - the validator's own error text was not reported"
        exit 1
    fi
    if [[ "$fixture_output" == *"SVG exporter: PASS"* ]]; then
        echo "gate_regen: self-test FAIL - the vectors were reported as verified for an invalid plan"
        exit 1
    fi
    if [[ "$fixture_output" == *"gate_regen: PASS"* ]]; then
        echo "gate_regen: self-test FAIL - a green gate line was printed for an invalid plan"
        exit 1
    fi
    echo "gate_regen: self-test PASS - the invalid plan fixture failed the gate (exit $fixture_status)"
    echo "gate_regen: the validator error above is the text the gate now propagates"
    exit 0
fi

if [[ -n "$PLAN_FIXTURE" ]]; then
    if [[ ! -d "$PLAN_FIXTURE" ]]; then
        echo "gate_regen: --plan-fixture '$PLAN_FIXTURE' is not a directory" >&2
        exit 2
    fi
    PLAN_SRC="$(cd "$PLAN_FIXTURE" && pwd -P)"
    for required in schema.json spines.json ports.json; do
        if [[ ! -e "$PLAN_SRC/$required" ]]; then
            echo "gate_regen: --plan-fixture is missing $required" >&2
            exit 2
        fi
    done
fi

run_flow
exit $?
