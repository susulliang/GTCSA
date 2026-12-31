#!/usr/bin/env bash
# GTCSA v0.2.6 section 7: the packaged-path gate.
#
# The plan's packaging row requires:
#
#   "Fresh packaged run resolves all map inputs without source-tree paths or
#    private reference art."
#
# This script stages exactly what a release archive ships -- the executable and
# its assets/ directory -- and boots that copy from an empty working directory
# with GTCSA_ASSET_ROOT cleared. The only resolver rule that can win is
# `<exe_dir>/assets`, so a build that still leans on the checkout (or on the
# development fallback) fails here instead of on a player machine. The
# reference-only target_look/ tree is never staged: --fresh-checkout strips it
# from the export before the build and re-runs the W0 plan validator inside that
# stripped tree.
#
# Evidence captured from the run log:
#   * [assets] root=<bundle> source=exe/assets (never dev-fallback)
#   * the compiled city document loads ([city] ... hk_city chunks=...)
#   * the minimap layer loads from the packaged lots ([minimap] ...)
#   * --editor reads metamap.json, building_lots.json and the overrides patch
#     through runtime_paths, so the map documents themselves are exercised
#   * a non-empty screenshot proves the frame path completed.
#
# GPU: the run needs a Vulkan adapter. Lavapipe is preferred so CI is
# deterministic; GTCSA_GATE_VK_ICD overrides the ICD. With no Vulkan driver at
# all the gate reports SKIP (exit 3) instead of failing, exactly like the
# headless render tests -- pass --require-gpu to turn that skip into a failure.
#
# X11: the boot needs winit's X11 runtime libraries, and a missing one fails
# (exit 1) before the boot with the package to install, instead of the bare
# xkbcommon-dl loading panic that hid every packaged-path check.
#
# Usage:
#   tools/gate_package.sh                       # build if needed, stage, run
#   tools/gate_package.sh --binary target/release/GTCSA
#   tools/gate_package.sh --keep                # keep the staged bundle + log
#   tools/gate_package.sh --require-gpu         # a missing adapter fails
#   tools/gate_package.sh --fresh-checkout      # export `git archive HEAD` to a
#                                               # pristine tree, build there and
#                                               # stage from that tree only
#
# --fresh-checkout is the plan's "fresh packaged run": nothing untracked can
# reach the build (no local target/, no editor scratch files, no target_look/
# reference art, no .cargo mirror config), so a map input that only exists on
# the developer's disk fails here. It refuses a working tree with uncommitted
# tracked changes, so the run always corresponds to a commit.
#
# Exit status: 0 resolved, 1 broken packaged layout or run, 2 unusable tool,
# 3 skipped because no Vulkan adapter is installed.

set -uo pipefail

ROOT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
CARGO="${CARGO:-cargo}"
PYTHON="${PYTHON:-python3}"
BINARY=""
KEEP=0
REQUIRE_GPU=0
FRESH_CHECKOUT=0
TIMEOUT_S="${GTCSA_GATE_TIMEOUT:-300}"

while [[ $# -gt 0 ]]; do
    case "$1" in
        --binary)
            [[ $# -ge 2 ]] || { echo "gate_package: --binary needs a path" >&2; exit 2; }
            BINARY="$2"
            shift 2
            ;;
        --keep) KEEP=1; shift ;;
        --require-gpu) REQUIRE_GPU=1; shift ;;
        --fresh-checkout) FRESH_CHECKOUT=1; shift ;;
        -h|--help)
            sed -n '2,51p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            echo "gate_package: unknown argument '$1'" >&2
            exit 2
            ;;
    esac
done

if ! command -v "$CARGO" >/dev/null 2>&1; then
    echo "gate_package: '$CARGO' not found on PATH (set CARGO=/path/to/cargo)" >&2
    exit 2
fi
if [[ $FRESH_CHECKOUT -eq 1 ]] && ! command -v "$PYTHON" >/dev/null 2>&1; then
    echo "gate_package: --fresh-checkout needs '$PYTHON' (set PYTHON=/path/to/python3)" >&2
    exit 2
fi

cd "$ROOT_DIR" || exit 2

# A missing window server is not a missing GPU: re-enter under xvfb-run when it
# is installed, then keep the same checkout and options here. This happens
# before the export/build so a headless host without xvfb skips in seconds.
if [[ -z "${DISPLAY:-}" && -z "${WAYLAND_DISPLAY:-}" && -z "${GTCSA_GATE_XVFB:-}" ]]; then
    if command -v xvfb-run >/dev/null 2>&1; then
        echo "gate_package: no display; re-running under xvfb-run"
        reexec=()
        [[ -n "$BINARY" ]] && reexec+=(--binary "$BINARY")
        [[ $KEEP -eq 1 ]] && reexec+=(--keep)
        [[ $REQUIRE_GPU -eq 1 ]] && reexec+=(--require-gpu)
        [[ $FRESH_CHECKOUT -eq 1 ]] && reexec+=(--fresh-checkout)
        exec env GTCSA_GATE_XVFB=1 xvfb-run -a --server-args="-screen 0 1280x720x24" \
            "$0" "${reexec[@]}"
    fi
    echo "gate_package: SKIP - no display and xvfb-run is not installed" >&2
    exit 3
fi

ICD="${GTCSA_GATE_VK_ICD:-}"
if [[ -z "$ICD" ]]; then
    for candidate in /usr/share/vulkan/icd.d/lvp_icd*.json /usr/share/vulkan/icd.d/*lvp*.json; do
        if [[ -e "$candidate" ]]; then
            ICD="$candidate"
            break
        fi
    done
fi
if [[ -z "$ICD" ]]; then
    shopt -s nullglob
    any_icd=(/usr/share/vulkan/icd.d/*.json)
    shopt -u nullglob
    if [[ ${#any_icd[@]} -eq 0 ]]; then
        if [[ $REQUIRE_GPU -eq 1 ]]; then
            echo "gate_package: FAIL --require-gpu and no Vulkan ICD in /usr/share/vulkan/icd.d" >&2
            exit 1
        fi
        echo "gate_package: SKIP - no Vulkan ICD installed (install mesa-vulkan-drivers for lavapipe)"
        echo "gate_package: packaged layout was staged but not executed"
        exit 3
    fi
    ICD="${any_icd[0]}"
fi

# Runtime libraries the packaged boot dlopen()s, checked before the boot so a
# missing one is reported as an installable package instead of the bare panic
# trace winit produces. The failure this replaces:
#
#   thread 'main' panicked: xkbcommon-dl: libxkbcommon-x11.so.0: cannot open
#   shared object file ... (exit 101)
#
# which also made every asset/minimap/frame check fail downstream. A missing
# X11 library is an environment defect, so the gate fails here (it does not
# skip), and the X11 set is only required when the run really uses an X11
# display. The Vulkan loader keeps the documented skip: without it there is no
# adapter, which is what SKIP (exit 3) already means.
LDCONFIG_CACHE=""
if command -v ldconfig >/dev/null 2>&1; then
    LDCONFIG_CACHE="$(ldconfig -p 2>/dev/null || true)"
fi
# ldconfig -p is a fast index but not authoritative (a host without an
# /etc/ld.so.cache prints "No matches found" and lists nothing), so the probe
# also walks the usual library directories, multiarch ones included.
library_dirs=(
    /lib /lib64 /usr/lib /usr/lib64 /usr/local/lib
    /lib/*-linux-gnu* /usr/lib/*-linux-gnu*
)
have_soname() {
    local soname="$1" dir
    if [[ -n "$LDCONFIG_CACHE" ]] && grep -qF -- "$soname" <<<"$LDCONFIG_CACHE"; then
        return 0
    fi
    for dir in "${library_dirs[@]}"; do
        if [[ -e "$dir/$soname" ]]; then
            return 0
        fi
    done
    return 1
}

missing_sonames=()
missing_packages=()
if [[ -n "${DISPLAY:-}" ]]; then
    x11_libraries=(
        "libxkbcommon.so.0|libxkbcommon0"
        "libxkbcommon-x11.so.0|libxkbcommon-x11-0"
        "libX11.so.6|libx11-6"
        "libX11-xcb.so.1|libx11-xcb1"
        "libxcb.so.1|libxcb1"
        "libXcursor.so.1|libxcursor1"
        "libXrandr.so.2|libxrandr2"
        "libXi.so.6|libxi6"
    )
    for entry in "${x11_libraries[@]}"; do
        soname="${entry%%|*}"
        package="${entry##*|}"
        if ! have_soname "$soname"; then
            missing_sonames+=("$soname")
            missing_packages+=("$package")
        fi
    done
fi
if [[ ${#missing_sonames[@]} -gt 0 ]]; then
    echo "gate_package: FAIL - the packaged boot needs X11 runtime libraries that are not installed:" >&2
    for i in "${!missing_sonames[@]}"; do
        printf 'gate_package:   %s (package %s)\n' "${missing_sonames[$i]}" "${missing_packages[$i]}" >&2
    done
    printf 'gate_package: install them with: sudo apt-get install -y --no-install-recommends' >&2
    printf ' %s' "${missing_packages[@]}" >&2
    printf '\n' >&2
    echo "gate_package: xkbcommon-dl panics without libxkbcommon-x11.so.0, which hides every" >&2
    echo "gate_package: packaged-path check behind a loading trace; this failure is not a skip" >&2
    exit 1
fi
if ! have_soname libvulkan.so.1; then
    if [[ $REQUIRE_GPU -eq 1 ]]; then
        echo "gate_package: FAIL --require-gpu and the Vulkan loader libvulkan.so.1 is missing" >&2
        echo "gate_package: install libvulkan1 (Debian/Ubuntu) or the platform Vulkan loader" >&2
        exit 1
    fi
    echo "gate_package: SKIP - the Vulkan loader libvulkan.so.1 is not installed (install libvulkan1)"
    echo "gate_package: packaged layout was staged but not executed"
    exit 3
fi

# Fresh-checkout mode: build and stage from a pristine `git archive HEAD`
# export, so nothing untracked (a local target/ tree, editor scratch files,
# target_look/ reference art, a local cargo mirror config) can reach the build.
STAGE_ROOT="$ROOT_DIR"
FRESH_DIR=""
if [[ $FRESH_CHECKOUT -eq 1 ]]; then
    if ! command -v git >/dev/null 2>&1; then
        echo "gate_package: --fresh-checkout needs git on PATH" >&2
        exit 2
    fi
    # The build cannot see the working tree at all (it comes from `git archive
    # HEAD`), so the guard only refuses a tree whose tracked content differs from
    # the commit -- except for captures/: the unit suite rewrites that evidence
    # directory on every run, and on a rasterizer other than the one that
    # produced the committed bytes those PNGs legitimately differ. Captures never
    # reach the build, so they cannot make this run describe a different commit.
    dirty="$(git -C "$ROOT_DIR" status --porcelain --untracked-files=no \
        | grep -vE '^.. captures/' || true)"
    if [[ -n "$dirty" ]]; then
        echo "gate_package: FAIL - --fresh-checkout requires a clean tracked working tree" >&2
        echo "gate_package: commit or stash first; the run must correspond to a commit" >&2
        printf '%s\n' "$dirty" | sed 's/^/         /' >&2
        exit 1
    fi
    if [[ -n "$(git -C "$ROOT_DIR" status --porcelain --untracked-files=no -- captures)" ]]; then
        echo "gate_package: note - ignoring regenerated capture evidence under captures/"
    fi
    FRESH_DIR="$(mktemp -d "${TMPDIR:-/tmp}/gtcsa-fresh.XXXXXX")" || {
        echo "gate_package: cannot create the fresh export directory" >&2
        exit 2
    }
    echo "gate_package: exporting git archive HEAD to $FRESH_DIR"
    if ! git -C "$ROOT_DIR" archive --format=tar HEAD | tar -x -C "$FRESH_DIR"; then
        echo "gate_package: FAIL - git archive HEAD failed" >&2
        exit 1
    fi
    for absent in .git .cargo/config.toml .cargo/config; do
        if [[ -e "$FRESH_DIR/$absent" ]]; then
            echo "gate_package: FAIL - the fresh export contains '$absent'" >&2
            case "$absent" in
                .cargo/*) echo "gate_package: local cargo mirror configuration must never be committed" >&2 ;;
            esac
            exit 1
        fi
    done
    # The W0 validator is the authority on "the map documents need no private
    # reference art": it checks the reference protocol (each file present with
    # its recorded digest), rejects embedded binaries and third-party authority
    # claims. Run it in the pristine export first, then strip target_look/ and
    # build: if anything in the build or the packaged run needed those images,
    # the run below fails.
    plan_report="$(mktemp)"
    if ! "$PYTHON" "$FRESH_DIR/tools/validate_plan_v0217.py" >"$plan_report" 2>&1; then
        echo "gate_package: FAIL - the W0 plan validator rejects the fresh export" >&2
        tail -n 20 "$plan_report" | sed 's/^/         /' >&2
        rm -f "$plan_report"
        exit 1
    fi
    rm -f "$plan_report"
    echo "gate_package: W0 plan validator passes on the pristine export"
    if [[ -d "$FRESH_DIR/target_look" ]]; then
        echo "gate_package: stripping target_look/ before the build (review-only reference art)"
        rm -rf "$FRESH_DIR/target_look"
    fi
    echo "gate_package: building the release binary from the fresh export"
    if ! ( cd "$FRESH_DIR" && CARGO_TARGET_DIR="$ROOT_DIR/target" \
        "$CARGO" build --locked --release -p GTCSA --bin GTCSA ); then
        echo "gate_package: FAIL - the fresh export did not build with --locked" >&2
        exit 1
    fi
    STAGE_ROOT="$FRESH_DIR"
    BINARY="$ROOT_DIR/target/release/GTCSA"
fi

if [[ -z "$BINARY" ]]; then
    BINARY="target/release/GTCSA"
fi
if [[ ! -x "$BINARY" ]]; then
    echo "gate_package: $BINARY is missing; building it with --locked"
    if ! "$CARGO" build --locked --release -p GTCSA --bin GTCSA; then
        echo "gate_package: FAIL - the release binary did not build" >&2
        exit 1
    fi
fi
BINARY_ABS="$(cd "$(dirname "$BINARY")" && pwd -P)/$(basename "$BINARY")"

for required in \
    assets/maps/hk_downtown/metamap.json \
    assets/maps/hk_downtown/building_lots.json \
    assets/maps/hk_downtown/v024_world_fixture.json \
    assets/characters; do
    if [[ ! -e "$STAGE_ROOT/$required" ]]; then
        echo "gate_package: FAIL - packaged input missing from ${STAGE_ROOT#"$ROOT_DIR"/}: $required" >&2
        exit 1
    fi
done

mkdir -p "$ROOT_DIR/target"
WORK="$(mktemp -d "$ROOT_DIR/target/gate-package.XXXXXX")" || {
    echo "gate_package: cannot create a staging directory under target/" >&2
    exit 2
}
cleanup() {
    if [[ $KEEP -eq 1 ]]; then
        echo "gate_package: kept bundle under $WORK"
        [[ -n "$FRESH_DIR" ]] && echo "gate_package: kept fresh export under $FRESH_DIR"
    else
        rm -rf "$WORK"
        [[ -n "$FRESH_DIR" ]] && rm -rf "$FRESH_DIR"
    fi
}
trap cleanup EXIT

BUNDLE="$WORK/bundle"
mkdir -p "$BUNDLE" "$WORK/run" || exit 2
cp "$BINARY_ABS" "$BUNDLE/GTCSA" || exit 2
chmod +x "$BUNDLE/GTCSA"
# Hard links keep the 455 MB asset tree cheap; fall back to a copy when the
# staging directory is on another filesystem (the fresh export lives in /tmp).
# The partial destination has to go before the copy, otherwise `cp -a src dst`
# with an existing dst nests the tree as dst/src.
if ! cp -al "$STAGE_ROOT/assets" "$BUNDLE/assets" 2>/dev/null; then
    rm -rf "$BUNDLE/assets"
    cp -a "$STAGE_ROOT/assets" "$BUNDLE/assets" || exit 2
fi

CANONICAL_BUNDLE="$(cd "$BUNDLE" && pwd -P)"

for forbidden in crates tools roadmaps captures target_look .git; do
    if [[ -e "$BUNDLE/$forbidden" ]]; then
        echo "gate_package: FAIL - the packaged bundle contains the source-only tree '$forbidden'" >&2
        exit 1
    fi
done
for required in \
    assets/maps/hk_downtown/metamap.json \
    assets/maps/hk_downtown/building_lots.json \
    assets/maps/hk_downtown/v024_world_fixture.json; do
    if [[ ! -e "$BUNDLE/$required" ]]; then
        echo "gate_package: FAIL - staged bundle is missing $required" >&2
        exit 1
    fi
done

LOG="$WORK/run.log"
SCREENSHOT="$WORK/frame.png"
echo "gate_package: staged $CANONICAL_BUNDLE"
echo "gate_package: ICD ${ICD:-system default}"
echo "gate_package: booting the packaged copy from an empty working directory"
echo

(
    cd "$WORK/run" || exit 1
    env -u GTCSA_ASSET_ROOT -u GTCSA_REGEN_WORLD_FIXTURE \
        ${ICD:+VK_ICD_FILENAMES=$ICD} \
        timeout "$TIMEOUT_S" "$BUNDLE/GTCSA" \
        --editor --quality performance --require-assets --screenshot "$SCREENSHOT"
) >"$LOG" 2>&1
status=$?

assets_line="$(grep -m1 '^\[assets\] root=' "$LOG" || true)"
city_line="$(grep -m1 '^\[city\] .*hk_city chunks=' "$LOG" || true)"
minimap_line="$(grep -m1 '^\[minimap\]' "$LOG" || true)"
expected_root="[assets] root=$CANONICAL_BUNDLE source=exe/assets"

failures=0
check() {
    local ok="$1" label="$2" detail="${3:-}"
    if [[ "$ok" == "1" ]]; then
        printf '  PASS %s%s\n' "$label" "${detail:+ ($detail)}"
    else
        printf '  FAIL %s%s\n' "$label" "${detail:+ ($detail)}"
        failures=$((failures + 1))
    fi
}

check "$( [[ "$assets_line" == "$expected_root" ]] && echo 1 || echo 0 )" \
    "asset root is the packaged bundle" "${assets_line:-no [assets] line}"
check "$( [[ -n "$city_line" ]] && echo 1 || echo 0 )" \
    "compiled city document loaded" "${city_line##*: }"
check "$( [[ -n "$minimap_line" ]] && echo 1 || echo 0 )" \
    "minimap lots loaded" "${minimap_line##*: }"
if grep -q 'development fallback root' "$LOG"; then
    check 0 "resolver never fell back to the development tree" "dev-fallback warning present"
else
    check 1 "resolver never fell back to the development tree"
fi
if [[ $status -ne 0 ]]; then
    check 0 "packaged run exited 0" "exit $status"
else
    check 1 "packaged run exited 0"
fi
if [[ -s "$SCREENSHOT" ]]; then
    check 1 "captured a non-empty frame" "$(wc -c <"$SCREENSHOT") bytes"
else
    check 0 "captured a non-empty frame" "missing $SCREENSHOT"
fi

# Source-tree independence: the run must not name the checkout, the fresh
# export or the private reference tree anywhere in its log. The bundle and the
# screenshot path we pass on the command line live under the checkout's target/,
# so those two are filtered out first; anything else under the checkout is a
# real source-tree dependency.
if [[ -n "$FRESH_DIR" ]]; then
    if grep -qF "$FRESH_DIR" "$LOG"; then
        check 0 "no path to the fresh export in the run log" "$(grep -m1F "$FRESH_DIR" "$LOG")"
    else
        check 1 "no path to the fresh export in the run log"
    fi
fi
source_paths="$(grep -vF "$CANONICAL_BUNDLE" "$LOG" \
    | grep -vF "$SCREENSHOT" \
    | grep -vF "$WORK" \
    | grep -F "$ROOT_DIR/" || true)"
if [[ -n "$source_paths" ]]; then
    check 0 "no path to the source checkout in the run log" \
        "$(printf '%s\n' "$source_paths" | head -n 1)"
else
    check 1 "no path to the source checkout in the run log"
fi
if grep -qi 'target_look' "$LOG"; then
    check 0 "no private reference art referenced" "$(grep -m1i 'target_look' "$LOG")"
else
    check 1 "no private reference art referenced"
fi

echo
if [[ $failures -ne 0 ]]; then
    echo "gate_package: FAIL - $failures packaged-path check(s) failed; log follows"
    echo "----- $LOG -----"
    tail -n 80 "$LOG"
    echo "----------------"
    exit 1
fi
echo "gate_package: PASS - the packaged copy resolves every map input without the source tree"
