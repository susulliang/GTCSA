# Mid-Levels (D5) — v0.2.6 Wave 3 detail submission

> **Superseded in part by §14 (v0.2.7 W2).** Sections 3-10 record the v0.2.6 W3 submission.
> The W2 compliance pass moved the public doors onto the measured frontage edges, replaced the
> walk route and recomputed the five baseline metrics. `compliance.md` and §14 are the current
> record; the old upper-door coordinates and route stations here are historical.

- Branch: `v026/w3-d5-mid-levels`, cut from `v026/w2-integration` = `5d4e42f47e202809594ef758c18589cfd44e5682`
- Prerequisite: `a900c85958b2ef8c0aa9458e611906b5a135334c` (present, fetched from `origin/trae/v026-wave1`)
- Directory: `assets/maps/hk_downtown/plan_v0217/districts/mid_levels/`
- Evidence: `captures/v026/mid_levels/`
- Gate: playable detail. Geometry, poses and grades are design proposals; no engine frame was rendered.
- Environment: no `/dev/dri`, no `vulkaninfo`, no GPU/Vulkan surface. Every capture or drive below is marked as an environment skip.

## 1. Reference log (kickoff and handoff)

Both images were opened at kickoff and re-opened at handoff. Full log with hashes and poses: [captures/v026/mid_levels/reference_log.md](../../../../../../captures/v026/mid_levels/reference_log.md).

| field | `target_look/targetlook4.tiff` | `target_look/city_plan.png` |
|---|---|---|
| sha256 | `08f4a5f1d62830c0bb9c6ed0d0248bb8f6d34b535f33337fbc2bd2b2f9e3c06d` | `f95c4e7e9c250d3090df66a874acf955461b0f19cf981312a4da9a34b02c9b57` |
| visible fact | A diagonal guideway crosses from upper left; a round crown/billboard closes the right side; fans and cables hang against a low sun in the gap. | A few emphasised yellow through-routes sit over a denser pale local network, with an enclosed basin and limited crossings. |
| inference | The crown terminating the diagonal is the landmark; the lower street reads as a service level beneath the terrace, not one tall wall. | Readability comes from a few legible routes and one landmark edge, not from drawing every street. |
| design / test | Crescent crown at the east end of the walk; 0.1 m lane 5.9 m below the 6.0 m terrace; uphill entrance, different-elevation exit, 72 m return grade, reverse low-angle view. | No D5 coordinate, boundary, port or grade is taken from this image; the derived SVG must stay legible at thumbnail scale. |
| matching pose | `(370.0, 1.8, 292.0)` yaw `-0.896` pitch `0.53` | `(32.0, 7.7, 340.0)` yaw `1.5708` pitch `0.0` |

`target_look/city_plan.png` is a blocked third-party mood reference only. It was not traced, digitised, used as a base map or redistributed; no image bytes are copied into this submission. The sole layout authority is `roadmaps/v0.2.6-city-framework-b.svg` (sha256 `026bd17d6b58a739eaace9dc0135c10682c9e9f9c6117f8e9f325a8489b3e80b`), whose D5 envelope is `M-384 256H384V384H896V512H-384Z`.

## 2. Footprint overlay

- Owned footprint (half-open): `[-384,384) × [256,384)` (rectangle A, 6 chunks) plus `[-384,896) × [384,512)` (rectangle B, 10 chunks) = **16 chunks**.
- Matches `spines.json` district `hk026:district:mid_levels` (16 chunks) and the frozen graph.
- **Footprint reading.** The lane brief lists the upper band as `x[384,896) × z[384,512)`; the frozen `spines.json` district declares `x[-384,384) × z[256,384)` and `x[-384,896) × z[384,512)`. This submission follows the frozen graph because the four D5 parcels at z 400–476 / x 144–352 sit inside it and leg C (the D4 border) is `x[384,896)` under either reading. The difference is recorded here, not silently reconciled; W0 should settle the brief text in the next revision.

The 16-row disposition table is unchanged from the contract gate: `hk026:chunk:-1,2`, `0,2`, `-1,3`, `0,3` are `public_open_space`; the other 12 are `reworked`. Overlay: [overlay.svg](overlay.svg) · [overlay.png](overlay.png) · detail sheet [overlay_detail.svg](../../../../../../captures/v026/mid_levels/overlay_detail.svg).

## 3. Block plan — 12 two-level buildings + 4 open-space chunks

Every reworked chunk now carries one two-level building. The four open-space chunks stay building-free, but keep the same stepped foundation and 6.0 m terrace park above the 0.1 m lower level. Full 16-row table: [recipe_table.md](../../../../../../captures/v026/mid_levels/recipe_table.md).

| chunk | parcel | recipe (W3 id) | frontage | levels m | lower door XYZ | upper door XYZ | area m² |
|---|---|---|---|---|---|---|---|
| `-3,2` | `ml_two_level_west` | `stepped_terrace` | arcade | 0.1 / 6.0 | (‑366.0, 0.1, 332.0) | (‑366.0, 6.0, 380.0) | 1728 |
| `-2,2` | `ml_service_megablock` | `perforated_megablock` | service | 0.1 / 6.0 | (‑146.0, 0.1, 300.0) | (‑146.0, 6.0, 380.0) | 2880 |
| `1,2` | `ml_two_level_podium` | `recessed_service_base` | service | 0.1 / 6.0 | (184.0, 0.1, 296.0) | (184.0, 6.0, 368.0) | 5760 |
| `2,2` | `ml_crown_podium` | `crescent_podium` | arcade | 0.1 / 6.0 | (290.0, 0.1, 300.0) | (310.0, 6.0, 380.0) | 6080 |
| `-3,3` | `ml_terrace_perforated_west` | `perforated_megablock` | arcade | 0.1 / 6.0 | (‑298.0, 0.1, 476.0) | (‑298.0, 6.0, 404.0) | 4608 |
| `-2,3` | `ml_terrace_step_west` | `stepped_terrace` | service | 0.1 / 6.0 | (‑156.0, 0.1, 476.0) | (‑156.0, 6.0, 400.0) | 3648 |
| `1,3` | `ml_terrace_block_west` | `stepped_terrace` | arcade | 0.1 / 6.0 | (188.0, 0.1, 472.0) | (188.0, 6.0, 404.0) | 5984 |
| `2,3` | `ml_terrace_block_east` | `stepped_terrace` | arcade | 0.1 / 6.0 | (312.0, 0.1, 472.0) | (312.0, 6.0, 400.0) | 5760 |
| `3,3` | `ml_crown_east` | `crescent_podium` | service | 0.1 / 6.0 | (448.0, 0.1, 476.0) | (448.0, 6.0, 400.0) | 7296 |
| `4,3` | `ml_service_base_mid` | `recessed_service_base` | service | 0.1 / 6.0 | (560.0, 0.1, 440.0) | (560.0, 6.0, 392.0) | 3840 |
| `5,3` | `ml_service_base_east` | `recessed_service_base` | service | 0.1 / 6.0 | (680.0, 0.1, 496.0) | (680.0, 6.0, 460.0) | 2592 |
| `6,3` | `ml_terrace_arm` | `stepped_terrace` | arcade | 0.1 / 6.0 | (804.0, 0.1, 412.0) | (840.0, 6.0, 472.0) | 4800 |

Open space: `terrace_park`, `[[-128, 332], [128, 332], [128, 384], [-128, 384]]`, 13,312 m² at 6.0 m, above the 0.1 m A-lane and the stepped foundation.

Every building row carries:

- **lower loading door** at 0.1 m on a 6.0 m service dock;
- **uphill public entrance** at 6.0 m on the terrace walk;
- **stepped foundation** `bottom -8.0 m / step 0.1 m / top 6.0 m`;
- **retaining edge** `base 0.1 m / top 6.0 m / thickness 1.2 m / one dock opening`;
- a 5.9 m vertical separation between the two doors.

Three lower service lanes at 0.1 m keep the back of house dark but navigable:

| lane | flat run XZ | ramp | serves |
|---|---|---|---|
| `ml_service_lane_a` | `[-360,291] → [300,291]` | `[300,291] → [372,291]`, 72 m, 8.19 % | 4 buildings in rectangle A |
| `ml_service_lane_b_west` | `[-300,503] → [-136,503]` | `[-300,503] → [-372,503]`, 72 m, 8.19 % | 2 buildings in rectangle B |
| `ml_service_lane_b_east` | `[136,503] → [808,503]` | `[808,503] → [880,503]`, 72 m, 8.19 % | 6 buildings in rectangle B |

## 4. Profile and elevation transitions

| from | y m | to | y m | via | mode | run m | grade % | limit % | width m |
|---|---|---|---|---|---|---|---|---|---|
| ground | 0.1 | terrace | 6.0 | P3 stair, max 5.52 % | `stair` | 156.16 | 3.78 | 60 | 2.40 |
| terrace | 6.0 | ground | 0.1 | sunken loading lane east of the podium | `road` | 72.00 | 8.19 | 12 | 6.00 |
| terrace | 6.0 | lower lane | 0.1 | A-lane ramp | `ramp` | 72.00 | 8.19 | 15 | 6.00 |
| lower lane | 0.1 | terrace | 6.0 | B-west / B-east ramps | `ramp` | 72.00 | 8.19 | 15 | 6.00 |

The hero podium proof is the two doors at the same XZ face but different elevations: enter uphill at `(184, 6.0, 368)`, exit at `(184, 0.1, 296)`. P3 still lands at `(-39, 326)` at 6.0 m and the terrace walk continues east to the crown at `(310, 6, 340)`.

## 5. Neighbour ports and countersignature (F2 fixed)

`district.json#ports[]` now carries all **11** bound ports that touch D5, in `ports.json` revision-2 order, with the frozen `status=signed`, `signed_by` order and `signed_at=2026-12-16`. Geometry is copied from `ports.json`; `verify.py` asserts equality for `status`, `signed_by`, `signed_at`, `pos`, `tangent`, `yaw`, `grade` and `width`. This is a D5-submission copy fix only; no shared JSON changed.

| # | port | pair | pos | yaw | grade % | width | signed_by |
|---:|---|---|---|---:|---:|---:|---|
| 0 | `admiralty-mid-levels:road` | `admiralty-mid-levels` | `[292.8, 3.6, 256.0]` | 101.31 | 9.81 | 9.0 | admiralty / mid_levels |
| 1 | `admiralty-mid-levels:walk-alternate` | `admiralty-mid-levels` | `[333.3333, 1.9899, 256.0]` | 99.46 | 11.65 | 2.4 | admiralty / mid_levels |
| 2 | `admiralty-mid-levels:walk-primary` | `admiralty-mid-levels` | `[253.0, 2.2262, 256.0]` | 99.46 | 11.65 | 2.4 | admiralty / mid_levels |
| 3 | `central-mid-levels:walk-alternate` | `central-mid-levels` | `[83.0769, 2.2104, 256.0]` | 81.25 | 10.43 | 2.4 | central / mid_levels |
| 4 | `central-mid-levels:walk-primary` | `central-mid-levels` | `[22.0, 1.951, 256.0]` | 107.35 | 5.52 | 2.4 | central / mid_levels |
| 5 | `sheung-wan-mid-levels:road` | `sheung-wan-mid-levels` | `[-256.2258, 2.5673, 256.0]` | 143.57 | 3.19 | 9.0 | sheung_wan / mid_levels |
| 6 | `sheung-wan-mid-levels:walk-alternate` | `sheung-wan-mid-levels` | `[-373.0909, 2.1549, 256.0]` | 79.70 | 12.64 | 2.4 | sheung_wan / mid_levels |
| 7 | `sheung-wan-mid-levels:walk-primary` | `sheung-wan-mid-levels` | `[-344.3636, 2.6686, 256.0]` | 79.70 | 12.64 | 2.4 | sheung_wan / mid_levels |
| 8 | `wan-chai-mid-levels:road` | `wan-chai-mid-levels` | `[700.4444, 3.7778, 384.0]` | 102.53 | 10.85 | 9.0 | wan_chai / mid_levels |
| 9 | `wan-chai-mid-levels:walk-alternate` | `wan-chai-mid-levels` | `[763.3333, 2.4624, 384.0]` | 80.54 | 11.65 | 2.4 | wan_chai / mid_levels |
| 10 | `wan-chai-mid-levels:walk-primary` | `wan-chai-mid-levels` | `[675.6667, 2.6987, 384.0]` | 80.54 | 11.65 | 2.4 | wan_chai / mid_levels |

**Crossing-test copies.** For the two D5-authored tests (`central-mid-levels:walk-alternate`, `wan-chai-mid-levels:walk-primary`) `district.json#ports[]` restores the W0 `crossing_test` blocks verbatim, including both directions, their `checks.pass` records, the unchanged stations/positions and the positive `run_m` (24.0). The other nine D5-touching ports keep both directions as copied from `ports.json`; `verify.py` now asserts presence, pass flags, station spans and mirror reciprocity for all eleven (805 checks).

**Countersignature row.** D5 countersigns `ports.json` revision 2 (`frozen_at 2026-12-16`, base `a900c85`, survey `fc581c4`): 11 bound ports, all `signed`, both-side crossing tests pass in `verify.py` (owner→neighbour and neighbour→owner for each). This adds the row that was missing from the contract-gate report; it does not alter any port value.

Both-side crossing tests (frozen edge marched 12 m either side at 0.05 m, interpolated at the border plane, then reversed):

- `hk026:port:central-mid-levels:walk-alternate` — owner→neighbour crossing at station delta 0.0000 m, pos Δ 0.0000 m, rise 2.503 m vs 2.503 m, width 2.40 m, surface/level match → **PASS**; neighbour→owner mirrored → **PASS**.
- `hk026:port:wan-chai-mid-levels:walk-primary` — owner→neighbour delta 0.0001 m, rise 2.796 m vs 2.796 m, width 2.40 m → **PASS**; neighbour→owner → **PASS**.
- The other 9 ports run the same two-direction march in `verify.py`; all pass.

R5 (`hk026:pending:wan-chai-mid-levels:road-east`) **stays staged and unusable**: `status=pending`, `bound=false`, not promoted, and no lane uses its seam. U1 also stays staged.

## 6. Route replay and playable proof

Full table: [route_replay.md](../../../../../../captures/v026/mid_levels/route_replay.md).

**Walk replay** (`d5_greybox_route`, 904 m, 9 stations): R3 approach → P3 (0.1 → 6.0 m) → terrace walk → podium uphill entrance `(184, 6.0, 368)` → lower loading lane `(184, 0.1, 296)` → reverse to the two former dead-end tops. Station poses carry exact `--cam-pos/--cam-yaw` CLI strings.

**Drive replay** (`d5_service_return_drive`, 1464 m, 5 stations):

| # | XZ | station m | level m | leg |
|---|---|---:|---:|---|
| D0 | [372,291] | 0.0 | 6.0 | start on terrace |
| D1 | [300,291] | 72.0 | 0.1 | ramp down 8.19 % |
| D2 | [-360,291] | 732.0 | 0.1 | flat lower lane |
| D3 | [300,291] | 1392.0 | 0.1 | flat return |
| D4 | [372,291] | 1464.0 | 6.0 | ramp up 8.19 %; crown reappears |

At D4 the crescent crown at `(310, 6, 340)` is 78 m away and 46 m tall, so the round landmark reappears above the terrace after the climb. **The drive is environment-skipped**: no engine run, so wheel contact / no grounding is declared, not measured. The L-border transition is proven by construction: leg A has 8 ports and leg C has 3; leg B has none and is closed by the wall in Section 8. The A-lane stops at x=372, 12 m short of leg B; the B-lanes sit at z=503.

## 7. Five baseline metrics, split by rectangle

Full table: [metrics.md](../../../../../../captures/v026/mid_levels/metrics.md).

| rectangle | longest blank m | served % | level changes | silhouettes | dead ends |
|---|---|---:|---:|---:|---:|
| A `[-384,384)×[256,384)` | 128 → 36 | 23.75 → 50.00 | 1 → 2 | 4 → 8 | 2 → 0 |
| B `[-384,896)×[384,512)` | 128 → 28 | 18.83 → 48.00 | 0 → 2 | 4 → 8 | 0 → 0 |
| **total** | 128 → 36 | 20.49 → 48.68 | 1 → 2 | 4 → 8 | 2 → 0 |

“Before” is measured from `v024_world_fixture.json`, `building_lots.json` and `metamap.json`; “after” is the proposal. Rectangle A dead ends before: `pottinger_street_top`, `shelley_street_top`.

## 8. Cost, split by rectangle

Full table: [cost_table.md](../../../../../../captures/v026/mid_levels/cost_table.md).

| rectangle | buildings | high tris | HLOD tris | max parcel HLOD | batches |
|---|---:|---:|---:|---:|---:|
| A | 4 | 3,336 | 132 | 48 | 9 shared |
| B | 8 | 6,696 | 300 | 48 | 9 shared |
| **total** | 12 | 10,032 | 432 | 48 | **9** |

The W3 kit merges by existing atlas tile, so the two rectangles share one 9-batch set (not 18). Budgets: 64 high-batch submissions (9 measured), 1,500 HLOD triangles per parcel (48 measured). No new material, shader or bitmap.

## 9. Precision set (poses)

Full manifest: [pose_manifest.md](../../../../../../captures/v026/mid_levels/pose_manifest.md). All are unshot.

| id | purpose | camera | yaw | pitch |
|---|---|---|---|---|
| `backlit_low_angle` | D5 required backlit low-angle view | `(370.0, 1.8, 292.0)` | ‑0.896 | 0.53 |
| `reverse_service` | unflattering reverse/service view | `(184.0, 1.8, 296.0)` | 3.1416 | 0.05 |
| `camera_height_walkthrough` | eye height from P3 landing to the crown | `(32.0, 7.7, 340.0)` | 1.5708 | 0.0 |
| `signs_on` | sign emission on at the backlit pose | `(370.0, 1.8, 292.0)` | ‑0.896 | 0.53 |
| `signs_off` | same pose, sign emission off | `(370.0, 1.8, 292.0)` | ‑0.896 | 0.53 |

`main.rs` has no sign-emission switch, so the sign pair is a W4/W3 request and is environment-skipped; no image pair is claimed.

## 10. Leg B closure (F3 kept as a proposal, not a spine)

| field | value |
|---|---|
| id | `hk026:proposed_structure:d5_leg_b_retaining_wall` |
| kind / level | `retaining_wall` / `terrace` |
| alignment | leg B, `x=384`, `z[256,384)` |
| start / end XYZ | `[384.0, 6.0, 256.0]` / `[384.0, 6.0, 384.0]` |
| length | 128.0 m |
| base / top | 0.1 m / 6.0 m |
| height (step) | 5.9 m |
| thickness | 1.2 m |
| openings / ports | 0 / 0 |
| owner | `d5` (`mid_levels`) |
| elevation basis / status | `design_proposal` / `proposed` |
| port_possible | `false` |

**Why no port is possible.** A port may only bind a frozen edge station that already carries a surface id and a sampled grade. No edge crosses `x=384` anywhere in `z[256,384)`: the through routes on this border cross at leg A (`R4`, `P3`, `adm_ml_ramp`, `walk_adm_ml_west_ramp`, `walk_adm_ml_east_ramp`, `walk_central_ml_east_ramp`) and at leg C (`R5`, `wc_ml_ramp`, `walk_wc_ml_west_stair`, `walk_wc_ml_east_stair`). A port here would be a new W0 spine, not a district port. The 5.9 m step also excludes an at-grade road seam, and a vehicle ramp at the 15 % schema limit would need 39.3 m of run with no lane on either side to receive it.

The proposal stays unbroken: zero openings, zero ports. `border_audit` leg B keeps `ports: []`, `port_possible: false`, `structure_owner: d5`, `step_m: 5.9` and the no-port reason. `verify.py` recomputes the 128 m length, the 5.9 m step, the zero frozen edges crossing `x=384` in `z[256,384)`, and the zero ports on that leg. No spine, port or lane is added across leg B.

Full row and proof: [leg_b_proposal.md](../../../../../../captures/v026/mid_levels/leg_b_proposal.md). The wall is not in `spines.json#structures`; W0 may promote it in a later revision.

## 11. Environment skips

Full list: [environment_skip.md](../../../../../../captures/v026/mid_levels/environment_skip.md). Declared, not executed: podium uphill-entry/lower-exit walk; A-lane return drive wheel contact; landmark reappearance; L-border walk/drive; the three precision captures; sign-on/off; “after” metric values (proposal, not a build).

## 12. Local verification

`python3 verify.py` recomputes the footprint, chunk count, parcel areas and clearances, profile grades, the 11 signed port copies against `ports.json`, both-side crossing tests, the 16 chunk-detail rows, the service lanes and ramps, the drive replay, the cost split and the evidence files from the frozen `spines.json` / `ports.json`.

Last run: **805 checks, PASS** (contract baseline 105 preserved, including the leg-B closure checks; W3 adds the signed port copies, crossing-test reciprocity, chunk detail, lanes, cost, drive and evidence checks). W0 validator: **OK** on two consecutive runs (`w0_validator_run1.txt`, `w0_validator_run2.txt`); `tools/gate_regen.sh`: **PASS** (`gate_regen_output.txt`). No INV-031 or INV-021 error remains. Output: [verify_output.txt](../../../../../../captures/v026/mid_levels/verify_output.txt).

## 13. Open items for W0 / W1 / W4

- **W0:** settle the brief/frozen-graph footprint text; record leg B as a closed terrace edge or promote `d5_leg_b_retaining_wall` in a later schema revision. This lane does not edit shared plan files.
- **W1:** adopt the stepped foundation, the three 0.1 m service lanes and the R4-under-A-lane stacked crossing when the terraces are built.
- **W4 / W3:** add a sign-emission toggle so the sign-on/off pair can be captured; then run the five poses and the drive replay on a GPU host.

## 14. v0.2.7 W2 compliance pass

- Branch `v027/w2-d5-mid-levels`, cut from `v027/w1-integration-2` = `f3c4ca411d1c57b20c4eefe9045d1708f21e6ea3`.
- Data only: `districts/mid_levels/district.json`, `route_capture.json`, `compliance.json`, `compliance.md`, `verify.py`. No street, port, spine or shared plan file is edited.
- Frozen: terrace grades (0.1 / 6.0 m) and the leg-B retaining wall (128 m, 5.9 m step, zero openings, zero ports).
- Environment: no `/dev/dri`, so no engine capture. Every number below is structural and recomputed by `verify.py`.

### 14.1 What the audit found

The 16 owned chunks hold 12 parcels and 4 open-space chunks. Every parcel already carried two doors, but the doors named no level and no surface. The frozen W0 contract owns 166 D5 surfaces, **all at terrace 6.0 m and none at ground 0.1 m**, so the lower level the district designs (three service lanes, three ramps, twelve docks) was unowned. The 128 m blank frontage and the wrong-level samples were both on that terrace/ground split.

### 14.2 What changed

1. One frontage edge per parcel, measured to the nearest same-level owned walk. `build_to_m` is the measured offset; `on_build_to <= 6 m`, `set_back <= 25 m`.
2. One public door socket per parcel, on that edge at 6.0 m, bound to the W0 threshold/sidewalk/open-space at the same level (12/12).
3. One service door socket per parcel at 0.1 m, bound to a district dock and lane at 0.1 m (12/12).
4. Eighteen district ground surfaces (three lane flats, three ramps, twelve docks) declared at 0.1 m, plus one extra dock leg.
5. The walk route now climbs only on P3 (stair) and the A-lane ramp; the 335 m `walk` climb is gone.
6. Party walls are measured: no two parcels share a boundary (nearest gap 20 m), so the table reports zero shared edges.

### 14.3 Metrics

| metric | before | after |
|---|---:|---:|
| served frontage | 20.49% | **88.00%** |
| longest blank run | 128.0 m | **48.0 m** |
| fallback ground cells | 12309 | **0** |
| door wrong-level samples | 24 | **0** |
| route wrong-level samples | 219 | **0** |
| distinct silhouettes | 4 | 8 |

The served/blank denominators changed from the fixture's chunk frontage to the district's parcel frontage; the two are reported side by side and are not interchangeable. Two parcels stay beyond the 12 m served radius (`ml_two_level_west` 22.26 m, `ml_service_base_mid` 14.0 m) and hold the remaining 36 m and 48 m blank runs.

The W1 walk metric still prints **95 wrong-level samples**. That number is produced by `tools/v027_metrics.py` from its own walk spec, joining terrace stations to the nearest lane at any level; D5 has no released 6.0 m lane (C1: all 32 lanes are ground, R4/R5 are design-only). District data cannot move it.

### 14.4 Per-chunk table

See [compliance.md](compliance.md) for the 16-row table and the generated `compliance.json` for the machine form.

### 14.5 Blockers

- **A1 / walk_parcel_overlap** — The frozen W0 sidewalk/public open space crosses three parcel polygons in plan: ml_terrace_block_west 792 m2, ml_terrace_block_east 960 m2, ml_terrace_step_west 20 m2. Either the parcel is a lot with an inset building or the walk must be clipped; otherwise the building footprint erases an owned sidewalk.
- **B1 / sidewalk_socket** — Six of the twelve public doors open onto a named public open space at 6.0 m, not onto a sidewalk or threshold: ml_service_megablock, ml_terrace_perforated_west, ml_terrace_step_west, ml_crown_east, ml_service_base_mid, ml_terrace_arm. If the generator requires a curb socket, B1 must add a sidewalk along those park/reserve edges; the district data names the walk either way.
- **W0/A1 / surface_contract** — The frozen surfaces contract has 166 D5 surfaces, all at terrace 6.0 m and zero at ground 0.1 m. The lower level (three service lanes, three ramps, twelve docks) is district-proposed only; W0 must adopt the 18 ground surfaces or the generator will drop the lower level.
- **W0/A1 / stacked_levels** — The 0.1 m service lanes share XZ with 6.0 m carriageway/sidewalk surfaces (5.9 m separation >= 2.5 m minimum). The XZ-only occupancy check must not suppress either level.
- **W0/A1 / door_contract** — Twelve frozen W0 doors sit 1.4-25.8 m from their parcel wall (they were placed on the sidewalk edge). The district now publishes the wall socket and the approach length; W0 should either move the door to the wall or record the approach as a plot threshold.
- **B / enclosure** — Two parcels stay set back more than the 12 m served radius: ml_two_level_west 22.26 m and ml_service_base_mid 14.0 m. They are the remaining 36 m and 48 m blank runs.
- **C1 / walk_metric** — The W1 walk metric still reports 95 wrong-level samples because it joins terrace stations to the nearest ground lane. D5 has no released 6.0 m lane; C1 must either release R4/R5 at terrace level or the metric needs a level-aware join. District data cannot change this count.
- **B / party_walls** — No two D5 parcels share a boundary (nearest gap > 6 m), so no party wall exists. A continuous shophouse wall needs B1 to re-cut the blocks; district data alone cannot create one.
