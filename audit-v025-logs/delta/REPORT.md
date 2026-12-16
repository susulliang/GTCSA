# v0.2.5 delta audit — e961ed3..d95b9f2

- Candidate: `trae/v025-integration` = `d95b9f2041289fa60efb058324c571f2fab1e25a`
- Parent: `e961ed39f661161c86fe0e1d53eca670b7913c81` (verified)
- Base: `main` = `origin/main` = `ddec5d9e67048f20478785a0fb5dd5d992566e44`
- Date: 2026-12-16; same private toolchain + lavapipe sandbox as the full audit
- Checkout: local branch `audit/v025-d95b9f2` at the exact SHA; tracked tree clean; no asset diff

## Reference and diff scope

| Check | Result |
|---|---|
| Remote SHA | `git ls-remote origin` → `refs/heads/trae/v025-integration d95b9f2041289fa60efb058324c571f2fab1e25a` |
| Parent | `git rev-list --parents -n1 d95b9f2` → `d95b9f2 e961ed3 …` |
| `main` untouched | `main` = `origin/main` = `ddec5d9` |
| No v0.2.5 tag | local 0, remote 0 (`v0.2.4` remains at `ddec5d9`) |
| Diff limited | 4 files, +123/−16; **0 files under `assets/`** |

```
12  1  crates/GTCSA/src/main.rs
22  0  crates/GTCSA/src/modes/gta.rs
82 11  crates/GTCSA/src/vehicles/registry.rs
 7  4  tools/gate_quick.sh
```

`main.rs` = comment + suppressed branch; `gta.rs` = new test only (production code byte-identical);
`registry.rs` = `release_police` hard reset + test updates; `gate_quick.sh` = `FULL_SUITE=679` and the
comment/format lines. Nothing else.

## Row 1 — Suppressed shots: PASS (fix) / **FAIL (regression-test claim)**

Fix (correct):
- `main.rs:6244-6248` branches to `on_gunshot_observed(false, 1)` when `fired_suppressed`, else `on_gunshot()`.
- `report_discharge(false)` returns before any mutation (`gta.rs:669-671`), so heat, stars and
  `quiet_secs` (only reset at `gta.rs:672` for witnessed shots) are untouched; `last_gunfire_secs` is
  not consumed. Loud fire still reports `GTA_GUNFIRE_HEAT` once per interval.
- `suppressed_shots_report_no_heat_while_loud_ones_still_do` passes (`gta.rs:3644`): 16 suppressed
  discharges leave heat 0 / stars 0; one loud discharge adds exactly `GTA_GUNFIRE_HEAT`, 0 stars.
- Quiet-timer immunity is code-verified, not asserted by the test.

Regression-test claim (not true):
- The test lives in `modes::gta` and calls `GtaState::on_gunshot_observed` directly; it never executes
  the `fired_suppressed` branch in `main.rs`. `gta.rs` production code is unchanged in this delta.
- Empirical check: detached worktree at `e961ed3` with the same test assertions inserted → **1 passed,
  0 failed** (547 filtered). It would **not** fail against the old path.
- No host-level test covers `main.rs:6244-6248`, and `modes::gta::tests::` is not a group in
  `tools/gate_quick_tests.txt`, so `gate_quick.sh` never runs this test.
- Smallest gap fix (not applied): add a host/helper-level test that routes a suppressed shot through the
  same branch (or extract `fn heat_for_shot(gta, suppressed)` and test it). Non-blocking for the fix.

## Row 2 — Mode-exit hulls: PASS

- `release_police` (`registry.rs:638-650`) finds the slot, removes it and calls
  `manager.despawn(world, slot.vehicle)`; `despawn` (`vehicles/mod.rs:741-752`) removes the actor,
  physics body, collider and clears `driven`. Idempotent (second call returns false).
- `end_dispatch` (`registry.rs:529-546`) is unchanged: flips `Responding→Abandoned`, sets `Empty`,
  leaves the body in place. Tier-change path still calls it (`main.rs:3263`); mode restart loops all
  app-side entries in reverse (`main.rs:1480-1482`).
- `gta_restarts_leave_no_ghost_hulls_and_keep_the_dispatch_budget` passes: after each of 2 restarts
  `police_count()==0` and `manager.actors.len()==0`; 4 fresh dispatches all succeed, ending at
  `police_count()==POLICE_ACTIVE_BUDGET` and 4 actors.
- `police_unit_is_enterable_after_dismount` passes: after `end_dispatch` the hull stays `Empty`,
  `drive_prompt` is `Some`, and 30 s at close range is never collected.
- `repeated_police_activation_does_not_duplicate_or_retire` passes: end_dispatch keeps the body
  (`actors==1`), release removes slot+body, a later dispatch gets a new id.

## Gates on d95b9f2

| Gate | Result |
|---|---|
| `cargo fmt --all --check` | PASS (exit 0) |
| `cargo test --workspace --locked` | PASS — **679 passed, 0 failed** (549+15+6+20+18+64+4+3) |
| `cargo check --workspace --all-targets --locked` | PASS (exit 0, no warnings) |
| `cargo build --workspace --release --locked` | PASS (exit 0; `target/release/GTCSA` 29,499,464 B) |
| `tools/gate_quick.sh` | PASS — 178 selected (manifest ≥159) = **26.2% of the 679-test full suite**, no drift |
| `gate_quick.sh --list` | prints `(full suite: 679)` |
| `validate_assets.py` | PASS — 21/21 contract GLBs, 27 manifest entries |
| `validate_glb.py assets/characters` | PASS — 9 GLB, 0 failed |
| `validate_glb.py assets/vehicles` | PASS — 7 GLB, 0 failed |
| `validate_icons.py` | PASS — 102 icon checks |
| `check_vehicle_glb.py` | PASS — 7 GLB, 0 failed |
| `build_hk_chunks.py --check` | PASS — building lots OK, 49 buildable, 55 facilities |
| `build_hk_metamap.py --check` | PASS — 60 chunks, 460 nodes, 783 lanes, 49 intersections, 87 parked |

Note: quick-gate count rose 177→178 because the new registry test is auto-selected by the existing
`vehicles::registry::tests::` group (13/7, "+6 newly selected"). The new GTA test is not selected.

## Verdict

**GO for v0.2.5.** Both release blockers are functionally resolved, the full suite is 679/679 green,
the denominator is correct, and refs/tags/assets are untouched. One non-blocking caveat: the F1
regression test does not exercise the host branch (it passes on `e961ed3`) and is not in the quick
gate; the behavior fix itself is correct by code path and unit test. Audio-listening and frame-drop
attribution remain BLOCKED by this sandbox, as previously documented.

Logs: `audit-v025-logs/delta/` (fmt, cargo-test, cargo-check, release-build, gate-quick,
validate-*, map-*-check).
