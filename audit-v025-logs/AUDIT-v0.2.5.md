# GTCSA v0.2.5 candidate — read-only QA audit

- Candidate: `trae/v025-integration` = `e961ed39f661161c86fe0e1d53eca670b7913c81`
- Base: `main` = `ddec5d9e67048f20478785a0fb5dd5d992566e44`
- Contract: `roadmaps/v0.2.5-gta-city-patch-plan.md`, `docs/v0.2.5-w0-baseline.md`
- Date / env: 2026-12-16, private toolchain (Rust 1.100.1 stable, rustfmt), private Debian sysroot (gcc 14, binutils, libc6-dev, ALSA/DBus dev), lavapipe (`lvp_icd`) on X11 `:99`
- Tree scope vs `main`: 33 files, +32,028 / −6,967 (18 source files +11,041 / −336; the rest is `assets/maps/hk_downtown/v024_world_fixture.json`)

## Verdict

**NOT READY to tag/publish v0.2.5.** All build/test/asset gates are green, but two acceptance rows fail:
suppressed gunfire still reports heat (unimplemented, currently unreachable in GTA), and the mode-exit
police-hull hard reset no longer despawns hulls (regression vs v0.2.4, leaks one hull and one registry
slot per GTA sandbox restart; dispatch stops producing hulls after 4 restarts in one process).
Both are small, local fixes. Listening tests and frame-drop attribution remain BLOCKED by the sandbox,
not by the candidate.

## Reference verification

| Check | Result | Evidence |
|---|---|---|
| Remote ref exists at requested SHA | PASS | `git ls-remote origin` → `refs/heads/trae/v025-integration e961ed39f661161c86fe0e1d53eca670b7913c81` |
| Base is `main` = `ddec5d9` | PASS | `git merge-base --is-ancestor ddec5d9 e961ed3` → true; `origin/main` = `ddec5d9` |
| `main` untouched | PASS | `main` = `origin/main` = `ddec5d9e67048f20478785a0fb5dd5d992566e44` |
| No v0.2.5 tag | PASS | `git tag --points-at HEAD` empty; `git ls-remote --tags` has `v0.2.4 → ddec5d9`, no v0.2.5 |
| No credential leak | PASS | added-line scan (`ghp_`, `github_pat_`, `api_key`, `secret`, `password`, `Bearer <token>`) → no hits |
| Worktree | PASS (untracked QA logs only) | `git status --porcelain` empty before `audit-v025-logs/` was added; local branch `audit/v025-e961ed3`, not detached |

## Issue matrix

| # | Row | Verdict | Evidence |
|---|---|---|---|
| 1 | Gunfire heat — isolated/sustained/rate | **FAIL** | 4 of 5 sub-items PASS; **suppressed shots still report**. See F1. |
| 1a | 3 isolated public shots stay 0 stars | PASS | `three_isolated_gunshots...`; heat 2/shot, 1-star gate 10 → 3 shots = 6 |
| 1b | 1 star ~4 s, 2 stars ~14 s | PASS | `sustained_public_gunfire...`: first dispatch at 4.0 s, `stars == 2` at 14.0 s |
| 1c | No per-pellet / per-witness credit | PASS | one `on_gunshot()` per trigger pull (`main.rs:6236`), outside pellet loop; `gunfire_heat_is_never_per_pellet_or_per_witness` |
| 1d | Hidden (zones) and bribe-suppressed report nothing | PASS | `hidden_or_suppressed_discharges_do_not_report` (zone + bribe) |
| 1e | 128 Hz and 32 Hz agree | PASS | `gunfire_gate_is_fixed_step_not_render_rate`; host runs 128 Hz (`main.rs:478`) |
| 2 | Traffic — 3D envelopes, tram, soak | PASS (caveat) | 5 sub-items PASS; soak longest wait **299.6 s** (entire 300 s run). See R2. |
| 2a | Flyover does not block/stop street traffic | PASS | `overpass_taxi_does_not_yield_to_the_tram_below` (`traffic_ai.rs:3323`), 3D swept-envelope separation with height check `stacked_decks_never_report_a_contact` (`vehicles/physics.rs:558`) |
| 2b | Parked tram = fixed footprint (no residual overlap) | PASS | `authored_parked_tram_envelope`, `taxi_stops_before_the_parked_tram`, soak asserts `worst_penetration ≤ 0.05 m` at every tick |
| 2c | 5-minute hero-corridor soak reported | PASS | `hero_corridor_five_minute_pass_at_two_qualities`: 19,200 ticks, held=0, truncated=2, checks 57,612, pool 3→3, penetration 0, flyover still 10 m/s |
| 3 | City coherence numbers | PASS | All numbers independently reproduced (see below) |
| 3a | 601 lots / 837 buildings | PASS | runtime `[city] … lots=601 … buildings=837`; fixture sums `building_lots = 601` |
| 3b | 23.1% citywide coverage | PASS | fixture `covered/buildable = 7,601/32,896 m = 23.106%` |
| 3c | 99.7% generated-lane road coverage | PASS | meshed 40,759.4 m; test asserts every 2 m lane sample has asphalt (100%) |
| 3d | 180,886 road tris | PASS | runtime `road_tris=180886`; probe `meshes.tri_count()=180886` |
| 3e | 190 flyover spans at 6.50/5.50 m | PASS | probe `flyover_spans=190 top=6.50`; deck thickness 1.0 m (test), highest top 6.50 → 5.50 underside |
| 3f | 63/64 street budget | PASS | probe `worst_high_batches=63`; `generated_roads_keep_the_street_draw_budget` |
| 3g | Anchors/lots/lanes unchanged | PASS | `d6_hero_chunks_and_every_authored_anchor_are_preserved`, `legacy_lot_ids_resolve_by_alias_or_retirement`, metamap `--check` (783 lanes, 87 parked) |
| 4 | Impact audio event table | PASS (listening BLOCKED) | |
| 4a | No `Tinnitus` on `HeatEscalated` | PASS | `main.rs:4088` → `HitmarkerBody`; `Tinnitus` only for helmet (`ballistics.rs:66-69`, 3 s), ambush and silent-alarm mission events (`main.rs:4167`, `main.rs:4486`); flashbang keeps its own ring (`FlashRing`, `explosives.rs:364`) |
| 4b | Hull hits + metal crunches = dry `SurfaceImpact` | PASS | `ImpactAudioEvent::VehicleHull` → `DRY_SURFACE` (`ballistics.rs:44-52`, played at `515`), test `vehicle_hull_hits_do_not_ping_like_a_casing` (`ballistics.rs:969`); prop `MetalCrunch → SoundId::SurfaceImpact` (`prop_impact.rs:125-127`, played at `main.rs:3086`), test at `prop_impact.rs:440`; `CasingBounce` only for ejected casings (`main.rs:6200`) and loot search (`main.rs:4916`) |
| 4c | Listening tests | **BLOCKED** | no `/dev/snd`, no ALSA card in sandbox; marked BLOCKED, not passed |
| 5 | Police hull lifecycle | **FAIL** | 4 of 5 sub-items PASS; **mode-exit hard reset no longer despawns**. See F2. |
| 5a | Hull stays enterable after dismount | PASS | `police_unit_is_enterable_after_dismount`; `vehicle_interaction_pending` treats police hulls as cars |
| 5b | Repeated dispatch does not duplicate | PASS | `repeated_police_activation_does_not_duplicate_or_retire` (`registry.rs:937`), `police_dispatch_identity_is_stable_from_spawn_to_interaction_range` |
| 5c | Collect once, only abandoned/unoccupied/far, >45 m + 8 s grace | PASS | `retired_police_hull_is_cleaned_up_exactly_once`; `collect_police` guard (`registry.rs:590`) |
| 5d | Live / player-driven / interaction-pending never collected | PASS | `player_driven_or_interaction_pending_police_hulls_are_never_collected` |
| 5e | Mode-exit hard reset | **FAIL** | `main.rs:1481` → `withdraw_police_vehicle` → `release_police` (`registry.rs:633`) now only `end_dispatch` |
| 6 | Arrest flow | PASS | |
| 6a | One-star compliant challenge → `POLICE arrested`, heat cleared, exactly one safe respawn | PASS | `police_response.rs:851`/`923`; host `main.rs:3480-3500` applies `HeatCleared` and calls `gta_safe_respawn()` once, then clears the encounter; host-level test `compliant_one_star_player_is_arrested_once_and_respawned_once` (`main.rs:9706`) |
| 6b | Flight/attack → Pursuit/Hostile, hold cleared | PASS | `police_heat_floor` returns `None` unless Challenge+compliant; `player_flight_or_attack_cancels_arrest_and_escalates_response` (`police_response.rs:964`) |
| 6c | Distant patrol stands down | PASS | `heat_cleared_before_contact_stands_down_without_pinning_heat` |
| 6d | 0.35 m kerb step regression test exists | PASS | `bots.rs:1336` `walking_bot_steps_onto_a_kerb_instead_of_sinking_through_the_street`; `STEP_UP_M = 0.35` |
| 7 | Signs | PASS (kit unwired, as stated) | |
| 7a | Adjacent-bay / cross-lot atlas repetition gone | PASS | `adjacent_bays_never_repeat_sign_artwork` (`frontage.rs:2363`), `adjacent_bays_and_lots_do_not_repeat_sign_artwork` (`archetypes.rs:2953`); one ownership ledger per lot |
| 7b | One socket = one owner | PASS | `one_owner_per_sign_socket_and_no_coincident_boards` (`frontage.rs:2334`), `storefront_signs_have_one_owner_per_socket_and_no_coincident_boards` (`archetypes.rs:2913`), `kit_emits_boards_only_when_it_owns_the_face` |
| 7c | HLOD and LOD0 same transform | PASS | `hlod_keeps_the_same_sign_transform_as_lod0` (`archetypes.rs:3016`); both painted from `storefronts` ledger |
| 7d | Required labels survive | PASS | `required_venue_labels_survive_adjacency_pressure` |
| 7e | No extra draw batch | PASS | boards merged into existing `LotMaterials`; runtime `batches=369`, worst high batches 63 ≤ 64 |
| 7f | Frontage kit not wired into the live path | NOTED | `archetypes.rs:2382` comment + ownership enum; live path is `SignOwner::Archetype` |
| 8 | Frame drops / profiler | **BLOCKED** (wired PASS; attribution BLOCKED) | See R8. |
| 8a | Profiler actually wired | PASS | `mod perf_diagnostics;`, `begin_frame`/`end_frame`/`record_stage`/`add`/`set_gauge` throughout `main.rs`; 9 unit tests + integration shim |
| 8b | `--perf` / `--stats` emit bounded data | PASS | 120-frame window, percentiles, hitch buckets, 8 stages, 12 counters, 4 gauges; `--stats` alone also prints `[perf]` (`main.rs` sets `diagnostics_enabled→true`) |
| 8c | 5–10 FPS hitch attributable | **BLOCKED** | lavapipe 1.2–2.6 FPS; 99% of frame in `RenderSubmit`; modal splash freezes simulation without input → gameplay stages read 0.00 |
| 8d | "fixed" claim | NOT FIXED | no attribution, no baseline comparison on this box |

## Failures

### F1 — Suppressed shots still report heat (issue 1)

- Where: `crates/GTCSA/src/main.rs:6236-6238` calls `gta.on_gunshot()` unconditionally;
  `crates/GTCSA/src/modes/gta.rs:2252` (`on_gunshot`) derives the witness purely from the escape
  zone and has no suppressed/audible input. `fired_suppressed` is used only for volume (`main.rs:6196`)
  and AI hearing radius (`main.rs:6204`).
- Evidence: `hidden_or_suppressed_discharges_do_not_report` (`modes/gta.rs:3784`) tests *bribe*
  suppression, not a suppressed weapon; no test or API path covers a suppressed discharge.
- Nuance: in GTA this is currently unreachable — `start_gta_sandbox` resets the loadout to unmodded
  weapons (`main.rs:1456-1462`) and the suppressor is only obtainable from RAID loot
  (`main.rs:6538`). It is an unimplemented acceptance path + misleading test name, not an exploitable live bug.
- Smallest fix: thread audibility into the hook and add one rules test. E.g. at `main.rs:6236`,
  `let events = if fired_suppressed { gta.on_gunshot_observed(false, 1) } else { gta.on_gunshot() };`
  (or add `GtaState::on_quiet_discharge()` that forwards `report_discharge(false)`), plus
  `suppressed_public_shot_reports_nothing` asserting 0 stars after a burst.

### F2 — Mode-exit hard reset leaves police hulls behind (issue 5)

- Where: `crates/GTCSA/src/vehicles/registry.rs:633-640` — `release_police` now delegates to
  `end_dispatch`, which only flips `Responding→Abandoned` and leaves the slot and the body.
  v0.2.4 removed the slot and called `manager.despawn` (verified via `git show ddec5d9:.../registry.rs`).
- Caller: `crates/GTCSA/src/main.rs:1481` (`start_gta_sandbox` → `withdraw_police_vehicle`, reason
  "mode restart") is the only non-test caller of `release_police`.
- Effect: every GTA sandbox restart in one process leaves one abandoned, enterable ghost hull in the
  new session and one permanent `PoliceSlot`. `ensure_police` gates on `self.police.len() >=
  POLICE_ACTIVE_BUDGET` (`registry.rs:485`, budget 4), so from the 5th dispatch onward it returns
  `None` and logs "no registry budget for a hull" — police dispatch silently stops for the session.
  No test covers the mode-restart path.
- Smallest fix: restore hard-reset semantics in `release_police` (remove the slot and
  `manager.despawn` the body) and keep `end_dispatch` (`registry.rs:529`) for the tier-change path
  (`main.rs:3254`, `end_police_dispatch`), which is already called directly. Update `registry.rs:972`
  (currently asserts `release_police` returns false after `end_dispatch`). This is ~6 lines in the registry.

## Non-blocking gaps / risks

- R2 (traffic soak): longest wait **299.6 s** is the whole 300 s run — the corridor taxis stay queued
  behind the permanently parked tram, never reroute, and are not recycled because they are in view
  (`BLOCKED_RECYCLE_SECS` requires `spawn_point_is_culled`). This satisfies "no residual overlap"
  and the deliberate parked-tram policy, but it is a persistent in-view queue and is in tension with
  the plan's "no persistent deadlock" wording. Decide whether a permanent queue behind a parked tram
  is acceptable before shipping; if not, allow a lane-switch reroute or out-of-view recycling of the
  tram queue.
- R8 (instrumentation): `Counter::TrafficSpawnAttempts` / `TrafficSpawnRejections` are never added
  (`metamap/traffic_ai.rs` `AmbientUpdate` has no attempt fields; `main.rs:3131` only records
  `spawned.len()`), `Counter::ResidencyUploadBytes` has no producer, and `Stage::PresentWait` is never
  recorded. The report is structurally bounded and works; those three sources are dead (always 0 / absent).
- `tools/gate_quick.sh` still prints the full-suite denominator as 526; the suite is now 677.
  Cosmetic only — `selected 177 (manifest ≥159)`, no drift, PASS.
- The `app.rs`-level "5–10 FPS hitch" cannot be attributed here: llvmpipe `p50 703 ms`, `p99 8003 ms`,
  `>33 ms` bucket 119/119, `submit` 766.84 ms mean of an 838.02 ms frame. The first window includes
  startup. Do not describe the hitch as fixed.

## Quality gates

| Gate | Result | Evidence |
|---|---|---|
| `cargo fmt --all --check` | PASS | `audit-v025-logs/cargo-fmt.log` (exit 0) |
| `cargo test --workspace --locked` | PASS | `audit-v025-logs/cargo-test.log` — **677 passed, 0 failed** (547+15+6+20+18+64+4+3) |
| `cargo check --workspace --all-targets --locked` | PASS | `audit-v025-logs/cargo-check.log` (exit 0, 0 warnings) |
| Release build | PASS | `audit-v025-logs/release-build.log`, `target/release/GTCSA` 29.5 MB, 2 m 49 s |
| `tools/gate_quick.sh` | PASS | `audit-v025-logs/gate-quick.log` — 177 selected (≥159), 33.7%, no drift |
| `validate_assets.py` | PASS | `audit-v025-logs/validate-assets.log` — 21/21 contract GLBs, 27 manifest entries |
| `validate_glb.py assets/characters` | PASS | 9 GLB checked, 0 failed |
| `validate_glb.py assets/vehicles` | PASS | 7 GLB checked, 0 failed |
| `validate_icons.py` | PASS | 102 icon checks passed |
| `check_vehicle_glb.py` | PASS | 7 vehicle GLBs, 0 failed |
| Map chunks `--check` | PASS | `map-chunks-check.log` — building lots OK, 49 buildable, 55 facilities |
| Metamap `--check` | PASS | `map-metamap-check.log` — 60 chunks, 460 nodes, 783 lanes, 49 intersections (45 signalised) |
| Two regenerations byte-identical | PASS | `/tmp/regen` copy, two runs, SHA-256 `e65caf77…76be` both times, equal to the committed fixture (`regen_hash1/2.txt`) |
| Generated assets untouched in repo | PASS | fixture hash unchanged; regeneration performed only in `/tmp/regen` |

## Reviewed diffs

- `tools/gate_quick.sh` (+8): skips `target/<profile>/<name>` (the plain app binary) and keeps
  `target/<profile>/deps/<name>-<hash>` (the test harness), so `bin:GTCSA` rows run the harness
  regardless of Cargo artifact order. Minimal, no change to `gate_quick_tests.txt`/`gate_full.sh`.
- `crates/GTCSA/src/bots.rs`: `RulesOfEngagement::HoldFire`, `STEP_UP_M 0.35`, `set_engagement`,
  and the kerb test. Scope is bots-only (no player/physics change); it does raise bot step-up from
  0.08 m to 0.35 m for all bots — intended and covered by the kerb test.

## Evidence paths

All logs: `audit-v025-logs/` (untracked; delete before tagging). Raw imports: `cargo-*.log`,
`gate-quick.log`, `validate-*.log`, `check-vehicle-glb.log`, `map-*-check.log`,
`release-build.log`, `perf-stats-smoke.log`, `perf-tracer-smoke.log`, `stats-only.log`,
`regen-run1/2.log`, `regen_hash1/2.txt`.

Runtime proof numbers came from `target/release/GTCSA --gta --quality performance --stats --perf`
under lavapipe: `lots=601 buildings=837 road_tris=180886 batches=369 chunks=56` and
`[minimap] roads=421 buildings=601 districts=60 markers=7`.

## Environment limits

No GPU (lavapipe only), no audio device, no display manager/input. Screenshot/visual regression,
listening tests, and hitch attribution remain manual/GPU-host items and are reported BLOCKED, not passed.
