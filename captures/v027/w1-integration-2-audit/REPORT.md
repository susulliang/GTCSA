# v0.2.7 W1 slice — G-lane re-audit of the published integration-2 tree

- **Audited ref:** `origin/v027/w1-integration-2` = **`f3c4ca411d1c57b20c4eefe9045d1708f21e6ea3`** (2026-12-17).
- **Bundle:** `/trae/shared/agv2_f439341b50a04c1a86f64df502568eb5a65c991a/v027-w1-integration/v027-w1-integration-2.bundle`,
  size 36,778,807 B, **sha256 `ae966389bf2c14905af8164693f41f00be1dca23cd435de913cc7eb3909488e5`** (verified before use).
  Thin bundle; prerequisites `5ab80303e1dbc8e000f0b658d36f63711b336f3b` and
  `830bbbb351c20d8fcb7980cbb9f5c5f9248f7c06` were fetched by full SHA first, then `git bundle verify` passed.
- **Fresh tree:** `git init` in a new directory, prerequisites fetched from `origin`, bundle fetched as
  `refs/heads/v027/w1-integration-2`, clean checkout, empty `target/`. Nothing from the previous audit tree was reused.
- **Slice export:** `captures/v027/slice/slice_build.json`, schema `v027.slice_build.v1`, sha256
  `5fc615ae34adfa5d0be773ce777a190b64774f7a5bb0f24b210e0a8811d6f565` (copy kept here as `slice_build.json`).
- **Host:** 5 vCPU, no GPU / no Vulkan ICD. The OS package layer was reset between sessions, so `build-essential`,
  `pkg-config` and the desktop dev packages were reinstalled from the Debian mirror; that is host setup only and no
  audited source file was modified.

## 1. Compile and format — both pass

| step | command | result |
|---|---|---|
| format | `cargo fmt --all -- --check` | **PASS**, rc 0 |
| compile | `cargo check -p GTCSA --all-targets` | **PASS**, rc 0, 4 m 47 s |
| wave gate | `tools/gate_wave.sh --base 5ab8030` | **PASS**, rc 0 — see §2 |

The previous NO-GO blockers `B1` (10 stale `E0061` sites) and `B2` (`slice_build.rs:1677` format) are both cleared on
the published tree.

## 2. Wave gate — PASS, 12/12, reproduced rather than taken on faith

`tools/gate_wave.sh --base 5ab8030` (not `gate_release.sh`):

| step | time | result |
|---|---:|---|
| `cargo fmt --all -- --check` | 1.97 s | PASS |
| `cargo check -p GTCSA --all-targets` | 52.9 s | PASS |
| `tools/validate_plan_v026.py` (plan data changed) | 59.8 s | PASS |
| `tools/export_plan_v026_svg.py --check` | 4.6 s | PASS |
| `cargo test -p GTCSA --bin GTCSA --no-run` | 242.2 s | PASS |
| pinned world invariants | — | **12 / 12 `ok`** |

Log: `gate_wave.log`. This matches Build & Release's claim, measured here from the bundle.

## 3. Slice checklist — 10/10 tests pass

| checklist item | test | result |
|---|---|---|
| apron 0 outside the plot | `slice_build::tests::apron_never_exceeds_the_plot_polygon` | **ok** (4.15 s) |
| doors resolve same-level sidewalk, incl. cross-chunk upper door | `slice_build::tests::every_door_resolves_door_threshold_and_same_level_sidewalk` | **ok** (4.01 s) |
| only chunks `4,1` / `5,1` changed | `slice_build::tests::only_the_two_slice_chunks_change`; `district_plan::tests::generated_geometry_is_confined_to_the_two_slice_chunks` | **ok** / **ok** |
| R5 and +7 m deck staged, 421 minimap roads | `street_net::tests::minimap_and_routing_are_exported_from_the_same_sampled_run`; `v023_integration_tests::minimap_document_is_bounded`; `…::metamap_matches_the_committed_document` | **ok** / **ok** / **ok** |
| census pinning (whole chunk vs slice owner) | `slice_build::tests::slice_census_is_pinned` | **ok** (4.24 s) |
| dump freshness / determinism | `slice_build::tests::slice_dump_is_reproducible_and_matches_the_emitted_mesh`; `…::committed_slice_dump_matches_the_current_build` | **ok** / **ok** |

## 4. The two overlay proofs — both pass on the integrated binary

Headless run of the built binary at `f3c4ca4`, contract
`captures/v027/w1-overlay/inputs/surfaces.json` (sha256 `a7b5e6ec…c35c`), 960x540 CPU owner/albedo/edge passes.
The binary was compiled with `GTCSA_BUILD_SHA`, so `overlay_manifest.json` records
`build_sha = f3c4ca411d1c57b20c4eefe9045d1708f21e6ea3` (sha256 `5f28a631…72ec`); 10 capture records, 30 CPU raster
slots, 10 beauty slots `environment_skipped`. Beauty is **not** claimed as passed.

| pose | base hit | hide `apron` | required | verdict |
|---|---|---|---|---|
| **P2** `(668, 1.8, 228)` | `apron` LOD1, 0.140 m, 6.41 m | `road_asphalt` LOD0, **0.1052 m**, 6.55 m | asphalt appears | **PASS** (unchanged; P2 is outside the plot, so the slice does not own it) |
| **P4** `(598, 1.8, 148)` | **`road_asphalt` LOD0, 0.1010 m**, surface `carriageway_r5_west`, kind `carriageway`, edge `hk026:edge:R5`, block `hk026:block:wan_chai:r5_service_east`, **parcel `null`** | `road_asphalt` LOD0, **0.1010 m** — identical | asphalt ≈0.101 m, edge R5, no parcel, no building left on the carriageway | **PASS** |

P4 is the decisive one: pre-slice this pose returned `apron` at 0.140 m and, with the apron hidden, a **`building` box
at 0.000 m**. It now returns the contract carriageway at 0.101 m with R5 and no parcel in the base pass, so **no
building remains on the contract carriageway**. Controls unchanged: P1 hide `hlod` → `road_paving` 0.225 m; P5 hide
`hlod` → `ground_plate` −0.050 m (ground, not road), so "road appears" is still a measured result.

## 5. §6 five district walks — re-measured, identical to the baseline (before → after)

| walk | fallback % | served frontage % | longest blank | road ≤1 m % | wrong-level |
|---|---:|---:|---:|---:|---:|
| `d1_sheung_wan_market_aisle` | 34.71 → 34.71 | 22.66 → 22.66 | 96.0 → 96.0 m | 12.73 → 12.73 | 0 → 0 |
| `d2_central_hotel_bend` | 58.91 → 58.91 | 35.42 → 35.42 | 80.0 → 80.0 m | 12.26 → 12.26 | 0 → 0 |
| `d3_admiralty_arcade_deck` | 48.49 → 48.49 | 22.04 → 22.04 | 64.0 → 64.0 m | 14.49 → 14.49 | 113 → 113 |
| `d4_wan_chai_curved_approach` | 43.03 → 43.03 | 27.20 → 27.20 | 96.0 → 96.0 m | 11.54 → 11.54 | 0 → 0 |
| `d5_mid_levels_hillside_stair` | 49.98 → 49.98 | 20.78 → 20.78 | 128.0 → 128.0 m | 14.91 → 14.91 | 95 → 95 |

`--check-walks` reproduces the manifests and metrics byte-for-byte; all five walks remain `blocked` with the same
gate split. 56-chunk aggregate also unchanged: rendered 39.84 %, fallback 60.16 %, served frontage 23.11 %
(7,601 / 32,896 m), longest blank 128.0 m, road p95 44.58 m, level mismatches 1,418, ports position 0.024 m;
`--check` reproduces `metrics.json` byte-for-byte.

**Why identical:** the walk/census harness reads committed plan/lot documents, and this branch changed only
`plan_v026/surfaces/**` (the W1 surface ledger) plus source — not the lane/lot inputs the harness samples. The §6
numbers are therefore the unchanged district baseline, not evidence about the slice. The slice evidence is §6.

## 6. Compiled-geometry measurement from the new export — PASS, 0 failing checks

`measure_compiled_slice.py` reads the dump and measures uploaded geometry (no plan JSON, no GPU); output
`slice_metrics.json`.

### 6.1 Apron against the plot polygon

| owner | extent before | extent after | max vertex outside plot | apron area | clipped recipe tris |
|---|---:|---:|---:|---:|---:|
| `…:wan_chai_megablock_east` | 1.100 m | **0.000 m** | **0.000 m** | 182.12 m² | 40 |
| `…:wan_chai_workshop_east` | 1.100 m | **0.000 m** | **0.000 m** | 87.30 m² | 0 |

Every apron vertex is inside its plot ring (0.02 m tolerance); no apron crosses the build-to line.

### 6.2 Doors

4 doors, split 3 in chunk `(4,1)` and 1 in `(5,1)`. Each chain is `door → threshold → sidewalk` at one level
(ground 0.1 m or terrace 7.0 m), `same_level: true`, the named sidewalk exists, and the opening's chunk matches its
point. **Exactly one door crosses from the plot** — `megablock_east:south_upper` opens in `(5,1)` on terrace level,
with a same-level 7.0 m walk of 56.65 m² fully inside `(5,1)`. The workshop upper door stays in `(4,1)`.

### 6.3 Section and confinement

- 31 section surfaces, all rects inside chunks `(4,1)`/`(5,1)`; 3 sampled runs with 1.0 m station spacing and
  stations inside the two chunks.
- Junction apron 99.00 m² (polygon area matches), 1 instance, 2 curb returns, 2 permitted turns.
- Mesh triangles 1,628 = asphalt 308 + paving 476 + curb 844 + bridge 0.
- Routing 5 rows: both **R5 edges `staged`** (no port), the terrace `valley_link` **`staged`/`walk` at 7.0 m**, and
  the two slice-owned ground edges. Every routing end names a section surface.
- 5 slice surfaces: 3 ground (0.1 m) and 2 upper walk (7.0 m), all vertices inside the two chunks.

### 6.4 Triangle arithmetic — checked from the dump, not from the message

| quantity | value | source |
|---|---:|---|
| chunk `(4,1)` slice high / HLOD | 5,867 / 70 | dump `chunks[]` |
| chunk `(5,1)` slice high / HLOD | 1,905 / 26 | dump `chunks[]` |
| slice chunk sum | **7,772** = 5,867 + 1,905 | dump |
| owner sum | **7,772** = 4,996 (764 + 4,160 + 72) + 2,776 (194 + 2,498 + 84) | dump `owners[].triangles` |
| whole chunk `(4,1)` | 7,643 high / 898 HLOD, 11 lots | pinned `slice_census_is_pinned` (ran, ok) |
| whole chunk `(5,1)` | 4,665 high / 1,044 HLOD, 14 lots | pinned `slice_census_is_pinned` (ran, ok) |
| remainder | 1,776 (9 non-slice lots) + 2,760 (13 non-slice lots) = **4,536** = 12,308 − 7,772 | arithmetic |

The two numbers are consistent: the dump counts only slice-owned geometry (5,867 / 1,905), the pinned test counts the
whole chunk (7,643 / 4,665), and the remainder is exactly the 9 and 13 non-slice lots. Both scopes sum to 7,772 on the
slice side.

## 7. Plan §3.4 integration-gate verdict

| clause | result on this host |
|---|---|
| compiles | **YES** — fmt and `cargo check -p GTCSA --all-targets` pass; wave gate 12/12 |
| packages | **environment-skipped** — packaging is release-gate scope; the debug binary links and runs, but no packaged/GPU build was produced or claimed |
| drives through the junction | **environment-skipped** — requires a GPU/packaged host and input replay; the CPU overlay attributes the junction but does not drive it |
| walks to the door in both directions | **environment-skipped** — same; door topology is proven by the tests/export, the physical walk is not |
| "not only in a test binary" | **partly met** — the real binary builds the world and runs the overlay; the two runtime clauses above are still open |

## 8. GO / NO-GO for district rollout

**GO.**

Everything this host can prove is green on the published tree: `f3c4ca4` compiles and formats clean, the wave gate is
12/12, all 10 slice tests pass, the slice export measured from the dump satisfies apron / door / confinement / staging
invariants, both overlay proofs pass (P4 now returns the contract carriageway at 0.101 m with edge R5 and no parcel),
and the district §6 baseline is unchanged.

Carried items — open, to be executed on a GPU/packaged host and **not** passed here:

1. **R1 — runtime proof.** The plan's drive-through-junction and walk-to-the-door-in-both-directions checks still need
   a packaged build on an adapter; the headless overlay cannot stand in for them.
2. **R2 — beauty/packaged evidence.** `beauty.png` and the packaged capture remain `environment_skipped`; the CPU
   owner/albedo/edge rasters are supporting evidence only.
3. **R3 — district gates stay blocked.** The five walks are still `blocked` on `surface_coverage` and `road_agreement`
   (unchanged baseline). Rollout starts from that baseline; this slice does not move those district gates.

No blocking defect was found in the slice itself.

## 9. Reproduce

```sh
git fetch origin 5ab80303e1dbc8e000f0b658d36f63711b336f3b 830bbbb351c20d8fcb7980cbb9f5c5f9248f7c06
git fetch /trae/shared/agv2_f439341b50a04c1a86f64df502568eb5a65c991a/v027-w1-integration/v027-w1-integration-2.bundle \
  'refs/heads/v027/w1-integration-2:refs/heads/v027/w1-integration-2'
git switch v027/w1-integration-2                      # f3c4ca4

cargo fmt --all -- --check
cargo check -p GTCSA --all-targets
tools/gate_wave.sh --base 5ab8030

for t in apron_never_exceeds_the_plot_polygon every_door_resolves_door_threshold_and_same_level_sidewalk \
         only_the_two_slice_chunks_change generated_geometry_is_confined_to_the_two_slice_chunks \
         minimap_and_routing_are_exported_from_the_same_sampled_run minimap_document_is_bounded \
         metamap_matches_the_committed_document slice_census_is_pinned \
         slice_dump_is_reproducible_and_matches_the_emitted_mesh committed_slice_dump_matches_the_current_build; do
  cargo test -q -p GTCSA --bin GTCSA "$t"
done

GTCSA_BUILD_SHA=$(git rev-parse HEAD) cargo build -p GTCSA --bin GTCSA
./target/debug/GTCSA --v027-overlay-cpu \
  --v027-overlay-manifest captures/v027/w1-overlay/poses.json \
  --v027-overlay-slice captures/v027/w1-overlay/inputs/surfaces.json \
  --v027-overlay-capture captures/v027/w1-integration-2-audit/overlay/run --v027-overlay-size 960x540

python3 tools/v027_metrics.py --build-walks --walks-dir <audit>/walks --out <audit>
python3 tools/v027_metrics.py --walks --walks-dir <audit>/walks --out <audit>
python3 tools/v027_metrics.py --check-walks --walks-dir <audit>/walks --out <audit>
python3 tools/v027_metrics.py --out <audit> && python3 tools/v027_metrics.py --check --out <audit>
python3 captures/v027/w1-integration-2-audit/measure_compiled_slice.py \
  --dump captures/v027/slice/slice_build.json --out <audit>
```
