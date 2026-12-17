# v0.2.7 W1 slice — independent G-lane acceptance on the integrated tree

- **Audited ref (published):** `origin/v027/w1-integration` = **`3ba3a812e508920edbef92f415716d9ab32f48de`** (2026-12-17 12:27 +0800).
- **Local audit refs:** `audit/v027-w1-integration` @ `3ba3a81` (clean tip, used for every gate below) and
  `audit/v027-w1-integration-overlay` @ `f9a3d5f` (diagnostic merge of the overlay lane, used only to see whether the
  overlay proofs could be replayed).
- **Host:** 5 vCPU / 9 GB, no Vulkan ICD, no GPU. Rust 1.100.1. The host shipped **without `cc`, `pkg-config` or libc
  headers**; QA installed `build-essential`, `pkg-config` and the desktop dev packages from the Debian tuna mirror to
  attempt the compile. That setup is host-only and not committed.
- **Deliverable of record:** this report plus the logs and harness outputs in this directory.

## 0. Delivery integrity — the named commit and bundle are missing

| Item | Stated by the brief | What exists |
|---|---|---|
| Integration commit | `e92aa58` | **Not found** locally or on `origin` (`git cat-file -t e92aa58` fails; `git ls-remote` has no ref at that SHA) |
| Integration bundle | `captures/v027/w1-integration/v027-w1-integration.bundle` (B&R shared disk) | **Absent** — no such path in any `/trae/shared/agv2_*` directory |
| Published branch | `v027/w1-integration` | Tip is `3ba3a81`, 11 stacking/merge commits on `5ab8030` |

`3ba3a81` therefore **is** the integrated tree this audit measures, but it is **not** the tree the brief named. The
overlay lane (`origin/v027/w1-overlay` = `8760a70`, delivered 12:28, one minute after the integration tip) is **not
merged** into it.

## 1. §6 re-measurement — five district walks + extended harness

Harness: `tools/v027_metrics.py` in the integrated tree. It is **byte-identical** to the Wave 0 walk harness
(`sha256 5844c64b…`), and `--check` / `--check-walks` reproduce `metrics.json` and `walk_metrics.json`
byte-for-byte. Outputs written to `captures/v027/w1-integration-audit/`.

### 1.1 Five district walks (before → after)

| walk | fallback % | served frontage % | longest blank | road ≤1 m % | wrong-level count | moved? |
|---|---:|---:|---:|---:|---:|---|
| `d1_sheung_wan_market_aisle` | 34.71 → 34.71 | 22.66 → 22.66 | 96.0 → 96.0 m | 12.73 → 12.73 | 0 → 0 | **no** |
| `d2_central_hotel_bend` | 58.91 → 58.91 | 35.42 → 35.42 | 80.0 → 80.0 m | 12.26 → 12.26 | 0 → 0 | **no** |
| `d3_admiralty_arcade_deck` | 48.49 → 48.49 | 22.04 → 22.04 | 64.0 → 64.0 m | 14.49 → 14.49 | 113 → 113 | **no** |
| `d4_wan_chai_curved_approach` | 43.03 → 43.03 | 27.20 → 27.20 | 96.0 → 96.0 m | 11.54 → 11.54 | 0 → 0 | **no** |
| `d5_mid_levels_hillside_stair` | 49.98 → 49.98 | 20.78 → 20.78 | 128.0 → 128.0 m | 14.91 → 14.91 | 95 → 95 | **no** |

`walk_metrics.json` and `walk_report.md` are **bit-identical** to the committed baseline; all five walks remain
`blocked` with the same ready/blocked gate split.

### 1.2 56-chunk aggregate

| metric | before | after |
|---|---:|---:|
| rendered ground | 39.84% | 39.84% |
| contract-only / residual fallback | 60.16% | 60.16% |
| `residual_fallback` owner | 53.41% | 53.41% |
| served frontage (7,601 m / 32,896 m) | 23.11% | 23.11% |
| longest blank run | 128.0 m | 128.0 m |
| road+tram nearest lane p95 | 44.58 m | 44.58 m |
| level-mismatched samples | 1,418 | 1,418 |
| minimap lane lines | 421 | 421 |
| ports position delta | 0.024 m | 0.024 m |

`chunk_census.csv`, `road_agreement.csv` and `ports.csv` are byte-identical to the Wave 0 baseline.

### 1.3 What this means — no gate moved, and the harness cannot see the slice

**No §6 gate moved.** The reason is structural, not a hidden pass: the harness reads committed plan/lot documents
and mirrored source constants. The slice is generated in Rust by `city_chunks/slice_build.rs`, and the slice branch
deliberately did **not** edit `assets/maps/hk_downtown/**` plan JSON. The census/walk harness has no reader for the
generated slice, so it is **blind to the change by construction**. Passing it is not evidence that the slice is
correct; identical output is the expected result.

## 2. The two overlay proofs — BLOCKED, no integrated binary exists

The published integration tip does **not contain** the overlay module or the `--v027-overlay*` flags
(`git grep v027-overlay 3ba3a81` → nothing). I merged `origin/v027/w1-overlay` (`8760a70`) into the integration tip on
`f9a3d5f`; the merge is clean (overlay touches only `main.rs` + a new `v027_overlay.rs`). **That tree does not compile
either** (same errors as §3), so no integrated binary can be produced and neither proof can be replayed.

For the record only — **lane self-report, pre-slice, not accepted as QA evidence** (`8760a70`, cut from `830bbbb`):

| pose | base hit | hide `apron` | verdict |
|---|---|---|---|
| P2 `(668, 1.8, 228)` | `apron` LOD1, 0.140 m | `road_asphalt` LOD0, **0.105 m** | road appears (pre-slice) |
| P4 `(598, 1.8, 148)` | `apron` LOD1, 0.140 m, edge `hk026:edge:R5` | **`building` at 0.000 m** | **defect: a lot owns the claimed carriageway** |

The post-slice result the brief asks for — `(598,1.8,148)` hide apron → **asphalt ≈0.101 m, edge R5, no parcel, no
building left on the contract carriageway** — is **unverified on this host**. It is exactly what the slice build is
supposed to change, and it is the single most important runtime proof for the slice; it cannot be produced until the
tree compiles.

## 3. Slice checklist — not executed; the test binary cannot be built

The slice tests are present and assert the right things, but **none ran**: `cargo check -p GTCSA --all-targets`
fails on the clean tip `3ba3a81` with `E0061` arity errors (9 in the bin target, 10 in the test target; 10 distinct
call sites), so the test binary does not link.

| checklist item | test that would prove it | result |
|---|---|---|
| apron 0 outside the plot | `slice_build_tests::apron_never_exceeds_the_plot_polygon` (every recipe/frontage vertex inside the ring ±0.02 m; `apron_after_m ≤ 0.02`) | **NOT RUN** |
| doors resolve to a same-level sidewalk, incl. cross-chunk upper door | `slice_build_tests::every_door_resolves_door_threshold_and_same_level_sidewalk` (threshold = door = walk level; walk at 0.1 or 7.0 m; cross-chunk upper door lands in `(5,1)`) | **NOT RUN** |
| only chunks `4,1` / `5,1` changed | `slice_build_tests::only_the_two_slice_chunks_change` + `district_plan::…::generated_geometry_is_confined_to_the_two_slice_chunks` (`CONFINEMENT_HASH 0xdcd2309b5f7e883c`, 54 chunks) | **NOT RUN** |
| R5 and the +7 m deck still staged (no port, 421 minimap roads) | `street_net::…::minimap_and_routing_are_exported_from_the_same_sampled_run` (all R5 edges `staged`; the only `Terrace` edge `staged`/`walk`), `v023_integration_tests::minimap_document_is_bounded` (`roads.len() == 421`), `…::metamap_matches_the_committed_document` (783 lanes / 421 carriageways) | **NOT RUN** |

Static reading confirms the assertions exist and encode the requested values. Static reading is **not** a pass.

## 4. Wave gate — FAIL

`tools/gate_wave.sh` (the correct v0.2.7 gate between waves; `gate_release.sh` was not run) on `f9a3d5f`:

```
== format
   FAIL   cargo fmt --all -- --check           (slice_build.rs:1677)
== scoped compile
   FAIL   cargo check -p GTCSA --all-targets   (exit 101, E0061: bin 9 / test 10)
gate_wave: FAIL - the scoped compile failed; the pinned tests cannot run
```

The clean tip `3ba3a81` (no overlay) was verified separately in a throwaway worktree:
`cargo fmt --all -- --check` → rc 1; `cargo check -p GTCSA --bin GTCSA` → rc 101, 9 × E0061. Logs:
`fmt-integration-tip.log`, `compile-integration-tip.log`, `gate_wave.log`, `compile.log`.

### 4.1 Root cause — a silent semantic conflict between W1 lanes

Two merged lanes changed three shared geometry APIs; the slice lane was written before either change:

| API | `830bbbb` / slice lane | integrated tree | changed by |
|---|---|---|---|
| `street_net::MeshAcc::quad` (`vertex` along/across) | 3 args | **5 args** | `035b92e` (material-fixes, street tangents) |
| `archetypes::push_box` | 5 args | **6 args** (`material`) | `7749d0c` (uv-scale) |
| `archetypes::uv_point` | 3 args | **4 args** (`repeat`) | `7749d0c` (uv-scale) |

`v027/w1-frontage-record` (`slice_build.rs` and the restored C2 road wiring) was written against the old signatures.
The integration merge `3ba3a81` combined them textually but not semantically. The 10 distinct stale call sites:

- `street_net.rs:2464, 2484, 2508, 2545, 2568` — `acc.quad(…)` with 3 of 5 args
- `slice_build.rs:711, 1021, 1072` — `push_box(…)` with 5 of 6 args
- `archetypes.rs:4186` — `push_box(…)` with 5 of 6 args
- `archetypes.rs:2892` — `uv_point(…)` with 3 of 4 args

This is an integration defect, not a slice-geometry defect; it is invisible to either lane alone and was never
compile-verified before the integration tip was published.

## 5. §3.4 integration-gate verdict

The plan gate requires: **compiles and packages; drives through the junction and walks to the door in both directions,
not only in a test binary.**

| clause | result on this host |
|---|---|
| compiles | **NO** — `E0061` arity errors (10 distinct sites); wave gate fails at format and scoped compile |
| packages | **NO / environment-skipped** — no binary to package; packaging additionally needs a Vulkan adapter |
| drives through the junction | **UNPROVABLE** — no binary, no GPU, no input-replay harness |
| walks to the door in both directions | **UNPROVABLE** — same |
| “not only in a test binary” | **NOT MET** — the test binary itself does not build |

## 6. GO / NO-GO for district rollout

**NO-GO.**

Blocking items, in order:

1. **`B1` — the integrated tree does not compile.** 10 distinct `E0061` call sites left stale by the `035b92e`
   (`quad`) and `7749d0c` (`push_box` / `uv_point`) API changes. Fix: adapt `slice_build.rs` and the five
   `street_net.rs` call sites to the new signatures (or revert those signature changes and re-derive the
   tangent/extent work).
2. **`B2` — the slice lane is not `cargo fmt` clean** (`slice_build.rs:1677`). One-line fix, but it fails the gate.
3. **`B3` — delivery mismatch.** `e92aa58` and `captures/v027/w1-integration/v027-w1-integration.bundle` do not exist;
   the published `3ba3a81` is broken and does not contain the overlay lane. Re-publish an integration commit that
   actually compiles, with the bundle, and state the exact SHA.
4. **`B4` — the §6 harness cannot see the slice.** All five district walks and the 56-chunk census are unchanged
   because they read plan JSON, not `slice_build` output. The slice needs its own gate evidence (the pinned Rust slice
   tests plus an extended census that reads the generated plans), otherwise “§6 green” is meaningless for rollout.
5. **`B5` — the runtime proof is absent.** The plan's drive-through-junction and walk-to-the-door-in-both-directions
   checks require a GPU/packaged host; nothing on this host substitutes for them. The two overlay proofs (including
   the decisive `(598,1.8,148)` carriageway ownership check) are also blocked behind `B1`.

### What remains unprovable on this host

- Any GPU/packaged evidence: rendering, LOD handoff pixels, material residency, frame time, the overlay **beauty** pass.
- Both post-slice overlay proofs, especially “no building on the contract carriageway”.
- The runtime junction drive and the two-direction door walk required by plan §3.4.
- Whether the slice geometry itself is correct — its tests exist but cannot execute until `B1`/`B2` are fixed.

### Re-entry condition for district rollout

Fix `B1` + `B2`, publish the real integration SHA with its bundle (`B3`), get `tools/gate_wave.sh` green and the
targeted slice tests (`slice_build_tests`, `frontage_record_tests`, `surface_registration_tests`,
`minimap_and_routing…`, `minimap_document_is_bounded`) passing, then repeat the two overlay proofs and the
junction/door walk on a GPU/packaged host (`B5`), and extend the §6 harness (`B4`). Only then can the five-district
rollout be assessed.

## 7. Reproduce

```sh
git fetch origin '+refs/heads/v027/w1-integration:refs/remotes/origin/v027/w1-integration'
git switch -c audit/v027-w1-integration origin/v027/w1-integration   # 3ba3a81

python3 tools/v027_metrics.py --out captures/v027/w1-integration-audit
python3 tools/v027_metrics.py --walks \
  --walks-dir captures/v027/w1-integration-audit/walks \
  --out captures/v027/w1-integration-audit
python3 tools/v027_metrics.py --check --out captures/v027/w1-integration-audit

cargo fmt --all -- --check                       # FAIL (slice_build.rs:1677)
cargo check -p GTCSA --all-targets               # FAIL (13 × E0061)
tools/gate_wave.sh                               # FAIL (format + scoped compile)
```

The overlay replay is blocked at the same compile step; `f9a3d5f` is `3ba3a81` + a clean merge of `8760a70` and was
used only to confirm the overlay lane does not repair the build.

## 8. Re-audit attempt after the accepted NO-GO — prerequisites still absent (2026-12-17 14:40–14:57 +0800)

The re-audit scope agreed after the NO-GO was accepted is conditional on three deliveries: published branch
`v027/w1-integration-2`, its bundle on the shared disk, and Rendering's deterministic export of the slice's generated
surfaces / aprons / door chains / section stations. **None had arrived** when this recheck ran, so nothing was
re-measured and no verdict clause changed.

| prerequisite | where checked | result |
|---|---|---|
| `refs/heads/v027/w1-integration-2` | `git ls-remote origin` (15 polls, 14:40 → 14:57) | **absent** — the only integration ref is still `v027/w1-integration` = `3ba3a81` |
| integration-2 bundle | `/trae/shared/agv2_*/` scan (all 11 agent scopes, depth 4) | **absent** — newest subdir is my own `v027-w1-g-acceptance` (14:30); no `*.bundle`/`*.tar.gz` newer than 12:35 |
| Rendering slice export | same shared-disk scan + full origin ref list | **absent** — no export file, no export branch, no new tag |

Consequences, unchanged from §1–§6:

- **§6 table stands as reported.** No new tree to measure, so the five walks and the 56-chunk census stay at their
  baseline values; per the re-audit scope they must be re-run against the new export, not accepted as-is.
- **Both overlay proofs remain unrun.** Still no compiling binary.
- **Slice checklist remains NOT RUN.** Its tests cannot link without `B1`/`B2`.
- **Verdict unchanged: NO-GO.** The blocking item is still `B1` (10 stale `E0061` call sites on the published tree),
  followed by `B2`–`B5`.

Host state for re-entry: `cc`/`gcc`/`pkg-config`, libc headers, `alsa` 1.2.14 and `dbus-1` 1.16.6 are now present and a
1.7 GB workspace `target/` cache exists, so the compile step of the next attempt needs no re-provisioning. That is
host setup only; no source file in the audited tree was modified.
