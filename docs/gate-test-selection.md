# GTCSA — Quick Gate Test Selection (v0.2.6 Wave 2/3 baseline)

| Field | Value |
|---|---|
| Document | Quick gate test selection and verification record |
| Baseline | merged Wave 3/4 tree — W1 `c300e30` + W4 `0602f74` + the Wave 2 baseline commits (`fe1a7fc`) |
| Owner | QA Engineer |
| Working branch | `v026/w2-integration` (baseline and manifest commits) merged up into W1/W4; not merged into `main`, not tagged |
| Date | 2026-12-17 |
| Status | Active — re-baselined against the live suite; notation wired to section 7 of the v0.2.6 plan |
| Companion files | `tools/gate_wave.sh`, `tools/gate_quick.sh`, `tools/gate_quick_tests.txt`, `tools/gate_full.sh`, `tools/gate_regen.sh`, `tools/gate_package.sh` |
| Full suite | 767 discovered, 766 passing, 1 `#[ignore]`d, `cargo test --workspace`, unchanged and still the release gate |

## 0. Denominators (read this before quoting a test count)

Earlier trees used 526 (v0.2.4 `main`), 566, 679, 696 (v0.2.6 Wave 1,
`a900c85`) and 753 (Wave 2 integration, `83a2f00`). They are not in conflict;
they are different trees. The live suite on the Wave 3 W1 regen tree is:

| Measurement | Command | Value |
|---|---|---|
| Discovered tests | `cargo test --workspace`, all `test result:` lines | 767 |
| Passing tests | same run, `passed` field summed | 766 |
| Ignored tests | same run, `ignored` field summed | 1 |

The single ignored test is the V repro harness
`vehicles::registry::tests::v_repro_visible_vehicle_frame`. It is listed by its
`#[ignore]` reason in the source and is never counted as passing:
`tools/gate_quick.sh` prints it, `tools/gate_full.sh` fails if the ignored count
changes in either direction, and the manifest pins `<passed>+<ignored>` per row.

`tools/gate_full.sh` asserts 766/1/767 exactly (no upward "newly added" slack),
the quick gate uses 766 as its percentage denominator, and every manifest row is
pinned in both directions — a row that gains tests is now drift, not a
`+N newly selected` note — so this document, the manifest and the scripts cannot
drift apart silently again.

### 0.1 The four W1 tests that moved the baseline

`983861e` (W1's regenerated tree) adds four intentional tests in
`crates/GTCSA/src/city_chunks/district_plan.rs`, all inside the module already
selected by the `city_chunks::district_plan::tests::` row:

| Test | What it pins |
|---|---|
| `accepted_districts_compile_all_sixty_chunk_dispositions` | all five accepted districts compile into the sixty-chunk dispositions |
| `d5_leg_b_wall_is_reserved_without_an_intruding_lane_route_or_building` | the D5 leg-B wall stays reserved: no lane route or building intrudes |
| `one_sampled_station_table_resolves_every_signed_port` | one sampled station table resolves every signed port |
| `district_compilation_preserves_the_v025_world_budgets` | district compilation keeps the v0.2.5 world budgets |

752 + 4 = 756 passing, so the baseline moved by design and no test was cut.
Because they land inside an already-selected row, the row was lifted from 28 to
32 and `SELECTION_TOTAL` moved 231 → 235 (no row added or removed, no test
touched); see section 7.

### 0.2 The ten W4 tests that moved the baseline again

W4 (`0602f74`) takes the suite from 756 to 766 passing: **eleven new test names,
one of which renames an existing test 1-for-1**, so the net is +10. None of them
replaces a removed assertion; the old name simply no longer exists.

| Module | Test | In the curated selection? |
|---|---|---|
| `editor::runtime::tests::` | `in_progress_save_survives_a_chunk_unload_and_reload` | no — editor runtime only, the `editor::tests::` row covers the schema layer |
| `editor::runtime::tests::` | `two_features_at_the_same_xz_round_trip_and_select_by_level` | no |
| `editor::runtime::tests::` | `retired_ids_have_a_disposition_and_a_save_rule` | no |
| `editor::runtime::tests::` | `disconnected_landings_are_displayed` | no |
| `editor::world::tests::` | `trust_mode_skips_only_satisfied_baked_ops` (renames `baked_entities_are_not_reapplied_in_trust_mode`) | no |
| `gta_persist::tests::` | `legacy_ids_are_preserved_and_never_rebound` | **yes — row lifted 2 → 3**, it is the saved-id migration rule of the GTA vitals group already selected |
| `minimap_data::tests::` | `compiled_ids_drive_the_minimap_and_one_switch_keeps_the_other_four` | no |
| `minimap_data::tests::` | `minimap_projection_follows_the_compiled_bend_and_names_the_surface` | no |
| `w4_manifest::tests::` | `host_consumers_share_one_compiled_id_set` | no |
| `w4_manifest::tests::` | `one_switch_per_district_keeps_the_other_four_on` | no |
| `w4_manifest::tests::` | `packaged_dist_resolves_the_compiled_fixture_without_the_dev_tree` | no |

So the selection moves 235 → 236 by one deliberate row bump, not by new rows:
the GTA persistence row already owns that contract. W4's other nine net tests are
presentation/manifest wiring and stay in the full gate.

---

## 1. Scope and contract

The quick gate is a **selection**, not a reduction:

- No test is deleted, renamed, `#[ignore]`d, or feature-gated. All 766 passing
  and 1 ignored tests still exist in the tree and still run in the release gate.
- `tools/gate_quick.sh` also runs the cheap commands of the plan's section 7 gate
  (`build_hk_metamap.py --check`, `build_hk_chunks.py --check`,
  `validate_plan_v0217.py`, `export_plan_v0217_svg.py --check`,
  `cargo fmt --all -- --check`) and the plan's `metamap::` and `lane_graph::`
  bin filters as manifest rows.
- `tools/gate_full.sh` (section 7 + double regeneration + packaged run) stays the release
  gate. The quick gate is only the day-to-day iteration loop.
- Selection was made by risk: every group maps to a contract that has either regressed
  before in this repo or is expensive to debug after the fact (asset layout, rig/skeleton
  contract, suspension geometry, the 420/420 vitals rule, map seams and colliders, editor
  revisions, render-path selection, deterministic map output).
- The gate is additive: adding a row to the manifest can only add coverage, and the
  curated total is pinned (`SELECTION_TOTAL`) so deleting a row fails the gate.

## 2. How to run

```bash
tools/gate_quick.sh              # plan section 7 fast checks, then the 236 selected tests
tools/gate_quick.sh --list       # print the selection and the expected count, no build
tools/gate_full.sh               # release gate: section 7 + double regen + packaged run
cargo test --workspace           # identical to the workspace step of gate_full.sh
```

`tools/gate_quick.sh`:

1. runs the cheap section 7 static commands (both plan `--check`s, the W0
   validator and exporter, `cargo fmt --check`) and fails before compiling if one
   fails,
2. builds every workspace test binary once with `cargo test --workspace --no-run`
   (so a cold sandbox pays the compile cost once, not once per filter),
3. resolves each manifest row to its test binary from cargo's JSON artifact stream,
4. runs the binary directly with the row's libtest filter and `--nocapture`, so a
   self-skipped test (`skip <name>: no software adapter`) is reported as an
   environment skip instead of a pass, and
5. prints `passed/expected`, per-row wall time, the ignored and environment-skip
   ledgers, and a final `selected N executed tests = x% of 766`.

It exits non-zero when a test fails **or** when the selection drifts (a filter matches
fewer tests than the manifest expects, matches nothing, its ignored count changes, or the
manifest no longer sums to `SELECTION_TOTAL`). A failing plan `--check`, validator,
exporter or `cargo fmt` also fails the gate (exit 1). Exit code 2 means the manifest, the
toolchain, or a test target is unusable.

Requirements: bash ≥ 4 (associative arrays) and GNU `date` for the millisecond timings
(Linux, WSL, or Git Bash). `CARGO=/path/to/cargo` and `PYTHON=/path/to/python3` override
the binaries.

### Manifest format

`tools/gate_quick_tests.txt`, one row per filtered run:

```text
<package> | <target> | <libtest filter> | <expected tests> | <why it is selected>
```

`<target>` is `lib`, `bin:<name>` or `test:<name>`. An empty filter means "every test in that
target" (used for the `engine_render` `flat` integration target). The expected count is the
drift guard: fewer matches than expected fails the gate, more matches is reported as
`+N newly selected` but does not fail.

## 3. Selected groups (236 tests, 30.8% of 766)

52 filtered runs, 236 passing tests (the 1 ignored test is pinned as well, never
counted as passing). Group columns: rows in the manifest, tests selected.

| # | Group | Rows | Tests | What it locks down |
|---|---|---|---|---|
| 1 | Asset path resolution and fallback character | 5 | 10 | `runtime_paths` resolution order (packaged root, `assets/`, CLI flag vs env vs dev fallback, unresolved-only reporting), packaged-layout character load, asset preflight over every shipped character GLB, per-file preflight failures, player rig is never `None` |
| 2 | Character rig, material and attachment scale | 8 | 24 | 1.80 m rig height, 17-bone contract for every authored/converted/fixer/police character, anim LOD bands and half-band reskin cadence, walk-kit phase keys, attachment manifest/budget, socket bone indices, socket scale about the bone origin, world boxes staying human scale, palette bake determinism, ORM channel packing, selector tile repaint, selector coverage, preset socket scaling |
| 3 | Vehicle registry, drivability, suspension | 2 | 42 | every vehicle kind drivable, parked/police anchors enterable, GLB loads, slot budget, streaming/despawn/return, deck support, static contact, bump/rebound clamps, high-speed turn wheel separation, drive prompt hull test, taxi drive/turn/bollard, carjack heat, bail-out scrape damage, burnt hull explosion, impact dents, per-corner suspension in the render pose (the V repro harness stays `#[ignore]`d and pinned as `21+1`) |
| 4 | GTA vitals: 420 HP / 420 armor and respawn | 7 | 9 | start at 420/420, respawn restores 420 armor, damage absorption order through 420 armor, vitals are run state and never persisted, bomb mode keeps 100 HP, profile store defaults and reopen, respawn health override, and W4's saved-id migration (`legacy_ids_are_preserved_and_never_rebound`) |
| 5 | Map seams, colliders, anchors, Wave 2/3 plan modules | 22 | 131 | `city_chunks::district_plan::tests::` 32 (D1–D5 contract, seams, ports, plus the four W1 district-compilation tests), `city_chunks::pilot::tests::` 8 (W1 pilot, X1), `city_chunks::kit_w3::tests::` 6 (W3 kit), the plan's `metamap::` 57 and `lane_graph::` 11 filters, plus 17 individual seam, collider-top, two-layer bridge, anchor-table, 10×6 grid, hero-row, chunk-coverage, LOD1-footprint and GTA spawn rows |
| 6 | Editor override round-trip and revision invalidation | 1 | 10 | canonical schema round-trip, sorted ops and canonical values, tombstone deletes, duplicate id rejection, stale base revision rejection, unknown target/revision rejection, parser rejection of unknown kinds/ops/members, NaN/non-positive scale rejection, degenerate roadway, district/road-class taxonomy |
| 7 | Flat and HDR render paths | 7 | 10 | default render path is HDR PBR, both variants construct, quality preset table/clamping/hot-swap targets, every WGSL shader parses and validates, flat pipeline on a software adapter, flat path declares no shadow/GI/volumetric bindings, lavapipe flat capture. On a host with no Vulkan adapter these self-skip and the gate reports them as environment skips |

## 4. Deferred to the full gate (525 passing tests)

The arithmetic is 766 − 236 = **530 passing tests**, plus the 1 ignored test which
is listed separately and never counted as passing. The measured large blocks are
network protocol v3 (19), weapons and ballistics (10), the physics core (13) and
the remaining `city_chunks` modules (81: frontage, archetypes, street_net,
geography, massing_proto and the lane/road singletons already covered by
`lane_graph::`). The rest of the 530 is the v0.2.4 accounting below, kept for the
reasoning rather than as a sum: game modes, authored `map_hk_cyberpunk` geometry,
`v023_integration_tests`, menu/HUD presentation, bots, the remaining
`character_custom` and `vehicles` presentation rows, `engine_render` minimap/HUD/
culling/streaming rows, `minimap_data`, `police_response`, destruction detail,
demo harnesses, `engine_audio` and the small helper modules.

The quick gate also does not replace the capture workflow. On a machine without a Vulkan
adapter the three `engine_render` `flat` tests print `skip ...: no software adapter`; the
gate reports those as **environment skips**, not passes, so a green quick gate means "the
flat path's structure is intact", not "the flat path renders". Visual sign-off still needs
`--screenshot` on a GPU or lavapipe host.

## 5. Why the 31% selection is safe for iteration

1. **The kept tests are the ones that invalidate a build, not the ones that describe it.**
   Asset resolution, the skeleton/attachment contract, suspension numbers, the 420/420 rule,
   seam/collider agreement, editor revision rejection and shader validation are all
   "everything downstream is wrong if this breaks" checks.
2. **Cheap, deterministic invariants are over-represented.** Byte-identical map compiles and
   fixture comparisons and canonical editor schemas are the cheapest way to catch a silent
   format change; they cost milliseconds and stay in.
3. **The deferred tests are mostly presentation, single-mode rules, and integration walks.**
   A HUD label or a raid timer failing does not block a gameplay or rendering branch from
   iterating, and those suites are re-run by the full gate before anything merges.
4. **Nothing is relaxed.** The gate adds no `#[ignore]`, no feature flag, and no assertion
   change; the full suite is the same command it was before this document existed.
5. **Drift is a failure, not a warning.** If a rename or a refactor drops a selected test, or
   a row is deleted from the manifest, the gate fails and the selection has to be re-curated
   deliberately.

Iteration rule of thumb for the team: run `tools/gate_wave.sh` on every wave and every
intermediate integration (section 8), `tools/gate_quick.sh` when the change is inside the
curated selection, and `tools/gate_release.sh` only on the pre-release candidate and the
final tagged tree. Neither a wave-gate pass nor a quick-gate pass is a release sign-off.

## 6. Verification

### 6.1 Wave 2 integration (`83a2f00`, 2026-12-17)

Environment: Linux x86-64 Debian 13, Rust 1.100.1 stable, debug profile
(`cargo test` default), no Vulkan ICD on the host (so the packaged gates SKIP and
the three `flat` rows self-skip), assets present in the checkout, dependencies
installed from mainland mirrors (apt via the host proxy, TUNA crates). Those
mirror settings are host-only and are not committed.

| Command | Result | Tests executed | Wall clock |
|---|---|---|---|
| `tools/gate_quick.sh` | PASS (exit 0) | 228 executed of 231 selected (`30.3%` of 752) | 75 s warm |
| `tools/gate_full.sh` | PASS (exit 0) | 14 gates incl. 752 passing + 1 ignored, regen + `regen-self-test` | see section 6.3 |
| `tools/gate_quick.sh` with one row deleted | FAIL (exit 1) | `manifest selects 210 tests, the curated selection is 231` | — |

The three unexecuted rows are the `engine_render` `flat` tests, reported as
environment skips; the ignored ledger reports the V repro harness.

That run predates the `district_plan` row lift: the manifest then expected 231 (row 28) and
this tree still matches 28, so after the lift to 32 the same tree reports
`DRIFT (28/32)` by design. On the W1/W4 trees, which carry the four new tests, the row
matches 32 and the gate is green.

### 6.2 Merged Wave 3/4 baseline (`766`)

W1 `c300e30` + W4 `0602f74` + the Wave 2 baseline commits is the tree this document is
pinned to: 767 discovered, 766 passing, 1 ignored, 236 selected in 52 rows (30.8%), 233
executed once the three `flat` rows self-skip (30.4%), 1 pinned ignored. `tools/gate_full.sh`
asserts 766/1/767 exactly, `tools/gate_quick_tests.txt` sums to `SELECTION_TOTAL=236`, and
W4 runs the full release gate on that merged tree.

This commit cannot show those numbers locally: the `v026/w2-integration` tree still has 752
passing tests, so `gate_quick` reports `DRIFT (28/32)` for `city_chunks::district_plan::tests::`
and `DRIFT (expected 3, got 2)` for `gta_persist::tests::`, and `gate_full` reports
`4 test(s) disappeared from the suite` against the 766 baseline. Both are the honest
pre-merge signal; they go green the moment this lands on W4's tree.

`--list` is the cheap check that the file and the scripts agree:
`gate_quick: 236 tests selected in 52 filtered runs`.

### 6.3 Wall-clock finding

The section 7 wiring dominates the quick gate: the two plan bin filters cost
tens of seconds and the cheap document checks ~1.5 s. The dominant single test is
still `character_rig::tests::rigged_character_glb_is_valid_and_1_8m_tall`
(debug `gltf::import` of `assets/characters/sul_rigged.glb`, then a
vertex-by-vertex height and skin-weight scan). The full gate runs the same tests
once more inside `cargo test --workspace`, which is why the release gate is not
the iteration loop.

### 6.4 Negative-path checks

- A row whose filter matches nothing makes the gate exit 1 with `NO MATCH`,
  `selected N executed tests (manifest expects at least N+1)` and
  `gate_quick: FAIL - ... 1 selection drift(s)`.
- A row whose ignored count changes reports `IGNORED DRIFT (expected I, got J)`
  and fails, so a new `#[ignore]` cannot shrink the selection quietly.
- Deleting a row leaves the selection short of `SELECTION_TOTAL` and fails before
  the build (`manifest selects N tests, the curated selection is 236`).
- A row that gains tests is drift too: `DRIFT (expected N, got M)` and exit 1. The former
  `+N newly selected` note was removed after it let W4's extra `gta_persist` test pass as a
  tolerance; re-pinning a row is now a deliberate, reviewed edit.
- A failing plan `--check`, validator, exporter or `cargo fmt` fails before the
  workspace build.
- `tools/gate_package.sh --fresh-checkout` refuses a dirty tracked tree, so the
  packaged run always corresponds to a commit.

### 6.5 Environment skips

Recorded as skips, never as passes:

| Command | Why it can skip | Recorded as |
|---|---|---|
| `engine_render` `flat` / `exposure` tests | no Vulkan adapter (they print `skip <name>: no software adapter`) | per-test `SKIP` lines in `gate_quick` and `gate_full` |
| `tools/gate_package.sh` / `--fresh-checkout` | no Vulkan ICD or no display and no `xvfb-run` | `SKIP` gate with the reason (exit 3) in `gate_full` |
| visual and physical parity (`tools/gate_v026.sh --with-visual`) | needs a hardware GPU, the ten-minute matched `--stats --perf` run and the read-only `target_look` references | named as **not run** in the `gate_full` ledger |
| audio playback | no audio device (or no audible assertion even when one exists) | named as **not run** in the `gate_full` ledger |

## 7. Maintenance

- **A selected module gained tests**: this is now drift, not a note — the gate reports
  `DRIFT (expected N, got M)` and fails until the expected column is re-pinned. Two cases
  went through it: the four W1 tests in `city_chunks::district_plan::tests::` (28 → 32,
  `SELECTION_TOTAL` 231 → 235) and W4's `gta_persist::tests::legacy_ids_are_preserved_and_never_rebound`
  (2 → 3, 235 → 236). Both lifts are landed on `v026/w2-integration` and reach green on the
  W1/W4 trees; on the Wave 2 tree those rows still match the old counts, so the quick gate
  reports the honest drift until this commit is merged upward.
- **A selected test was renamed or removed**: the row reports `DRIFT (expected N)` and the gate
  fails. Re-point the filter at the renamed test; do not delete the row unless the coverage
  decision changed.
- **Adding coverage**: add one row per filter with the count produced by
  `tools/gate_quick.sh --list` plus a fresh run, and raise `SELECTION_TOTAL` in the same
  commit. The current budget is 235 tests / ~75 s warm; a further change to that budget is a
  QA decision that should be recorded in this document.
- **A selected test is ignored**: write the row as `<passed>+<ignored>` so the
  ignore is pinned. An ignored test is reported, never counted as a pass, and a
  changed ignored count fails the gate.
- **The suite total changes**: update `BASE_PASSING`/`BASE_IGNORED`/
  `BASE_DISCOVERED` in `tools/gate_full.sh`, `FULL_SUITE_*` and `SELECTION_TOTAL` in
  `tools/gate_quick.sh`, and the header of `tools/gate_quick_tests.txt` together.
  `gate_full.sh` fails when a test disappears or appears, so a stale baseline cannot hide a
  shrunken or padded suite.
- **Never** make a red quick gate green by ignoring, deleting, or weakening a test. If the
  expected behaviour is unclear, confirm it with the owning coder and update the test and this
  document together.

---

## 8. v0.2.7 standing policy: wave gate between waves, release gate pre-release

From v0.2.7 onwards the gate tiers are fixed by policy, not by preference:

| Tier | Command | When it is mandatory | What it costs |
|---|---|---|---|
| Wave gate | `tools/gate_wave.sh` | every wave and every intermediate integration, before the branch is handed on | a couple of minutes warm |
| Quick gate | `tools/gate_quick.sh` | when the change is inside the 236-test curated selection (optional on a wave) | ~75 s warm |
| Release gate | `tools/gate_release.sh` (= `tools/gate_full.sh`) | **only** on the pre-release candidate and on the final tagged tree | section 7 + workspace suite + double regeneration + packaged runs |

The rule the tiering encodes: **a wave only has to prove it did not break the compiled
world.** The full workspace suite, the locked release build, the double offline regeneration
and the packaged/fresh-checkout runs are pre-release evidence; running them per wave spends
the release gate's budget on trees that are not candidates.

Two constraints hold across all tiers, unchanged:

1. **No test is deleted, renamed, `#[ignore]`d or feature-gated to make a tier green.** The
   suite in `cargo test --workspace` is the same suite it was before this policy; the wave
   gate only *selects*, it never removes.
2. **A red wave gate blocks the hand-off.** The pre-release gate is not run on a tree whose
   wave gate is red, and a red pre-release gate is never made green by weakening a check.

### 8.1 Wave-gate scope (`tools/gate_wave.sh`)

| Step | Command | When |
|---|---|---|
| 1 | `cargo fmt --all -- --check` | every run |
| 2 | `cargo check -p <crate> --all-targets` (default `GTCSA`, `--crate` for a single-lane engine crate) | every run |
| 3 | `python3 tools/validate_plan_v0217.py` | only when plan data or a plan checker changed vs `--base` |
| 4 | `python3 tools/export_plan_v0217_svg.py --check` | same trigger |
| 5 | the 12 pinned world invariants below | every run, after the scoped compile |

Plan data changed means the diff against `--base` (default `origin/main`, i.e. the newest
integrated commit) plus the untracked files touches a path with one of these prefixes:

```text
assets/maps/hk_downtown/plan_v0217/
tools/plan_v0217
tools/validate_plan_v0217.py
tools/export_plan_v0217
```

The two checker files are in the trigger set on purpose: the wave that edits a checker is the
wave that has to run it. Every other wave skips steps 3 and 4 and the report says so, with the
base it compared against, instead of implying the plan documents were validated.

### 8.2 The pinned invariants (12 tests)

Each row is one libtest filter against the GTCSA test binary (built once per gate, so the
rows do not each pay cargo's startup cost), pinned to its exact passing count. Fewer passing
tests, more passing tests (an unranked new test inside a pinned filter), a non-zero exit, or
no match at all fails the gate.

| Invariant | Test | Catches |
|---|---|---|
| district compile | `city_chunks::district_plan::tests::accepted_districts_compile_all_sixty_chunk_dispositions` | a district that no longer compiles into the sixty chunk dispositions |
| district fixture | `city_chunks::district_plan::tests::committed_fixture_matches_the_compiler_output` | a world document that drifted from the compiler output |
| pilot path | `city_chunks::pilot::tests::two_compiles_are_byte_identical_and_committed_fixture_matches` | non-deterministic or drifted pilot compilation |
| kit path | `city_chunks::kit_w3::tests::kit_has_four_families_and_two_conditions` | the W3 building kit losing a family or condition |
| metamap geometry | `metamap::schema::tests::chunks_are_floor_addressed_and_lanes_stay_inside_their_chunk` | floor addressing or a lane escaping its chunk |
| metamap geometry | `metamap::spatial_index::tests::w2_curved_lane_uses_the_sampled_centreline` | a snapped centreline that stopped following the sampled bend |
| lane graph | `lane_graph::tests::authored_graph_is_the_single_lane_source` | a second lane source appearing beside the authored graph |
| lane graph | `lane_graph::tests::metamap_source_reproduces_the_authored_driving_graph` | the compiled metamap diverging from the driving graph |
| vehicle support | `vehicles::registry::tests::w2_spawn_slot_prefers_deck_qualified_authored_support_and_records_it` | a spawn slot losing its deck qualification |
| vehicle support | `vehicles::tests::authored_wheel_mounts_keep_static_contact_on_the_ground` | wheels lifted off the ground by a hull or mount change |
| editor ids | `editor::world::tests::committed_documents_parse_and_index_stable_ids` | committed editor documents failing to parse or index stable lot ids |
| minimap ids | `minimap_data::tests::compiled_ids_drive_the_minimap_and_one_switch_keeps_the_other_four` | minimap ids drifting from the compiled ids |

Why these and not more: they are the cheapest assertions that fail loudly when the compiled
world breaks — a fixture that no longer matches, a graph that lost its single source, a lane
that left its chunk, a vehicle that floats, an id set that no longer indexes. Presentation,
network protocol, weapons, the physics core and the remaining `city_chunks` modules stay in the
release gate; adding any of them here would turn the wave gate into a second quick gate, which
is exactly what this policy avoids.

### 8.3 Exit status and reporting

`0` every step passed or was explicitly skipped, `1` a step failed, `2` the checkout, a pinned
row or a tool is unusable (no `cargo`, no `python3`, an unresolvable `--base`). A failed scoped
compile stops the run before the pinned tests, because those tests cannot run on a tree that
does not compile. The report is a ledger of every step with its wall time and verdict, the
count of pinned tests executed, the skipped steps with their reason, and the named list of what
this gate never covers (`cargo test --workspace`, `cargo check --workspace --all-targets`, the
locked release build, the double regeneration, the packaged and fresh-checkout runs, the
`tools/tests` unit suite).

`tools/gate_wave.sh --list` prints the plan — steps, trigger prefixes and pinned rows — without
building anything, so the scope can be reviewed in a second.

### 8.4 Maintenance

- **Re-pinning a row** is a reviewed edit: change the expected count in `WAVE_TESTS` inside
  `tools/gate_wave.sh` and record why here, in the same commit.
- **Adding or removing a row** is a QA decision recorded in this section, not a way to make a
  wave green. A failing row is fixed or the covering change is reverted; it is never deleted.
- **A pinned test was renamed** fails the row with `NO MATCH`; re-point the filter at the new
  name. The release gate's exact workspace totals (`BASE_PASSING`/`BASE_IGNORED`/
  `BASE_DISCOVERED`) are untouched by this policy and still fail on any suite change.
- **The wave gate is green but the release gate is red**: the release gate was right and the
  wave gate simply does not cover that area (network, presentation, physics, packaging). The
  fix belongs to the release candidate, not to a weaker wave gate.
