# Admiralty (D3) — v0.2.7 Wave 2 compliance submission

- Branch: `v027/w2-d3-admiralty`, cut from `v027/w1-integration-2` =
  `f3c4ca411d1c57b20c4eefe9045d1708f21e6ea3`.
- Directory: `assets/maps/hk_downtown/plan_v0217/districts/admiralty/`
- Gate: detail. Minimal gate only: `tools/validate_plan_v0217.py`,
  `tools/export_plan_v0217.py --check` and `verify.py`. No `gate_release`, no tag.
- Writes are confined to this directory. No shared JSON, `spines.json`, `ports.json`,
  `surfaces/`, Rust, `main.rs`, gate script or `captures/v027/walks/` edit.
- Environment: no `/dev/dri`, no `vulkaninfo`, no Vulkan/GPU, no engine run. Evidence here is
  structural CPU data; engine captures are skipped.
- Sections 1-15 keep the v0.2.6 W3 detail record. Section 16 is the v0.2.7 Wave 2 compliance
  audit and the before/after metrics the generator should consume.

## 1. Reference protocol — kickoff and handoff (plan line 24)

| field | kickoff | handoff |
|---|---|---|
| filename | `target_look/targetlook2.tiff` | `target_look/targetlook2.tiff` |
| sha256 | `9d1c244fe923255a06e8f9e5d5fef3e44fc5cbf0fd910876f05093a61b40b7ce` | same |
| provenance / authority | `team_supplied_district_look`, not a plan | same |
| one visible fact | A yellow-and-black striped crossing sits in direct sun beyond a dark angular deck; a white-and-gold banded facade faces it; two overhead spans cross at clearly different angles, one broad dark soffit and one thin lit span. | At handoff the striped crossing still reads in sun beyond the P1 soffit, the banded facade still faces it, and the two decks still separate by thickness and angle. |
| one inference | The level change is legible mainly through the shade/sun boundary and span thickness, not through signage; the lower crossing must be shaded while the far junction stays open to the sky. | A second deck of the same depth would flatten the three levels into one; the thickness difference must survive detailing. |
| resulting design / test | Shade the lower freight crossing under P1 (+7.1 m), keep the eastern junction open to sky, hold U1 at +14.1 m on a visibly different heading, and test both decks for a wrong-level turn and for collision under either deck. | Re-run the lower and upper views, keep the 6.35 m / 5.80 m section arithmetic, and replay the lower/upper route. |
| matching in-engine pose | `--cam-pos 236,1.7,112 --cam-yaw 3.1416 --cam-pitch 0.25` | same pose (P0/P1/P6 in the pose manifest) |

`target_look/city_plan.png` (`f95c4e7e9c250d3090df66a874acf955461b0f19cf981312a4da9a34b02c9b57`)
was opened at kickoff and again at handoff as **mood only**. Visible fact: a few bright yellow
arterial ribbons and red service icons carry the hierarchy over dense dark blocks and teal
water. Inference: one continuous bright through-route reads better than block-by-block
decoration. Design/test: keep U1 as one uninterrupted ribbon at +14.1 m and test it against
the P1 arcade. It was never traced, digitised, used as a base map or redistributed; the SVG
remains the sole layout authority. No reference image bytes are copied into this submission.

Inputs read before detailing: the frozen `spines.json` (X1 crossing record), the pilot
sampled table `assets/maps/hk_downtown/pilot_block_v026.json` (P1 0.65 m / U1 1.20 m deck,
6.35 m and 5.80 m clearances), the D3 contract submission in this directory, and the W3 kit
recipe ids `crescent_podium`, `stepped_terrace`, `perforated_megablock`,
`recessed_service_base`.

## 2. Footprint and chunk dispositions

- Owned footprint (half-open): x `[128,384)` × z `[-256,256)`, 8 chunks on the 128 m grid.
- Matches `spines.json` district `hk026:district:admiralty` (8 chunks) and `geography.rs`.
- 7 chunks reworked, 1 excluded (waterfront, zero eligible land).

Detailed roles, recipes and costs are in section 3. Overlay:
[overlay.svg](overlay.svg) · [overlay.png](overlay.png).

## 3. Per-chunk recipe table (8 rows)

Recipe ids are the W3 kit ids (`crescent_podium`, `stepped_terrace`,
`perforated_megablock`, `recessed_service_base`). `masses` counts W3 massing instances
originating in the chunk; `doors` includes authored parcel doors plus one entrance per
generic mass. Cost is the W3 kit census (section 9), not an engine measurement.

| chunk | disposition | role | W3 recipes | masses | doors | max h (m) | high tris | HLOD tris | batches | signs |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|
| `1,-2` | reworked | r1_waterfront_setback | `stepped_terrace` ×1, `recessed_service_base` ×1 | 2 | 2 | 34 | 1,488 | 72 | 9 | 7 |
| `2,-2` | excluded | waterfront_reservation | — | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `1,-1` | reworked | r1_r2_north_commercial | `crescent_podium` ×1, `recessed_service_base` ×2 | 3 | 10 | 46 | 1,956 | 72 | 8 | 9 |
| `2,-1` | reworked | r2_north_frontage | `perforated_megablock` ×1, `recessed_service_base` ×1 | 2 | 2 | 52 | 1,548 | 60 | 6 | 4 |
| `1,0` | reworked | r2_p1_west_landing | `crescent_podium` ×1, `recessed_service_base` ×1 | 2 | 2 | 46 | 1,404 | 48 | 8 | 7 |
| `2,0` | reworked | x1_east_arcade_block | `stepped_terrace` ×1 | 1 | 3 | 34 | 936 | 48 | 8 | 5 |
| `1,1` | reworked | r3_south_commercial | `stepped_terrace` ×1, `recessed_service_base` ×1 | 2 | 5 | 34 | 1,488 | 72 | 9 | 7 |
| `2,1` | reworked | x1_rounded_tower_forecourt | `crescent_podium` ×1, `recessed_service_base` ×1 | 2 | 3 | 46 | 1,404 | 48 | 8 | 7 |

Every reworked chunk has at least one mass; the excluded chunk has none. Generic masses are
sited outside the swept corridor + footway envelope and outside the P1/U1 clear volumes, so
only the five authored parcels enter the parcel-clearance tests.

## 4. Block plan

| parcel | W3 recipe | use | polygon XZ | area m² | levels m | silhouette | frontage | doors |
|---|---|---|---|---|---:|---|---|---:|
| `north_commercial_block` | `crescent_podium` | commercial_block | [[150,-100],[204,-100],[204,-24],[150,-24]] | 4,104 | 0.1–46.0 | `rounded_wedge_podium` | R1, R2 | 6 |
| `north_service_podium` | `recessed_service_base` | service_podium | [[212,-100],[260,-100],[260,-24],[212,-24]] | 3,648 | 0.1–30.0 | `recessed_service_base` | R2 | 3 |
| `x1_east_block` | `stepped_terrace` | commercial_block | [[296,84],[356,84],[356,114],[296,114]] | 1,800 | 0.1–34.0 | `terraced_slab` | U1 | 3 |
| `rounded_corner_tower` | `crescent_podium` | corner_tower | [[306,120],[356,120],[356,160],[306,160]] | 2,000 | 0.1–46.0 | `rounded_corner_tower` | x1_freight, P1 | 2 |
| `south_commercial_block` | `stepped_terrace` | commercial_block | [[152,210],[216,210],[216,248],[152,248]] | 2,432 | 0.1–34.0 | `stepped_terrace` | R3 | 4 |

Open space: `x1_east_forecourt` [[288,162],[304,162],[304,180],[288,180]], 288 m² at 0.1 m,
at the foot of the P1 east stair, clear of the freight carriageway.

**Rounded tower, arcade and two reachable entrances.** The tower keeps its contract footprint
at the P1 east landing. Its two doors are named and reachable without an implicit level jump:

| door | level | pos | approach | mask |
|---|---|---|---|---|
| `adm:door:rounded_tower:arcade` | arcade +7.1 m | `(306, 7.1, 132)` | `hk026:link:adm_p1_east_arcade` from the P1 east end `(281,7.1,136)` | `pedestrian` |
| `adm:door:rounded_tower:grade` | ground 0.1 m | `(330, 0.1, 160)` | x1_freight south footway | `pedestrian` |

The arcade link is a declared edge, not a magic connection: mode `walk`, level `arcade`,
run 25.318 m, 0.0 % grade, 3.6 m clear width, 0.65 m deck, 6.45 m underside and 6.35 m over
the x1_freight datum. It is the only above-grade link this lane adds; no U1 spine record is
touched.

## 5. X1: three distinct levels and the recomputed section

The frozen crossing `hk026:crossing:X1` at `(236,96)` keeps three separate support ids.
There is no junction between them; the only level changes are four declared edges with
traversal masks.

| support | level | top y m | deck m | underside y m | width m | mask |
|---|---|---:|---:|---:|---:|---|
| `hk026:edge:x1_freight` | ground | 0.10 | at grade (edge 0.40) | — | 8.0 | `vehicle` |
| `hk026:edge:P1` | arcade | 7.10 | 0.65 | 6.45 | 3.6 | `pedestrian` |
| `hk026:edge:U1` | upper | 14.10 | 1.20 | 12.90 | 12.0 | `vehicle` |

| under | over | formula | clearance m | requirement | minimum m | result |
|---|---|---|---:|---|---:|---|
| `P1` | `x1_freight` | 7.10 − 0.65 − 0.10 | **6.35** | vehicle | 4.6 | PASS |
| `U1` | `P1` | 14.10 − 1.20 − 7.10 | **5.80** | pedestrian | 2.7 | PASS |
| `U1` | `x1_freight` | 14.10 − 1.20 − 0.10 | **12.80** | clear volume | 4.6 | PASS |

Level links (all frozen edges, masks copied byte-for-byte):

| edge | mode | mask | rise | run m | grade % | limit % |
|---|---|---|---:|---:|---:|---:|
| `p1_stair_west` | stair | `pedestrian` | 7.0 | 22.84 | 30.65 | 60 |
| `p1_stair_east` | stair | `pedestrian` | 7.0 | 29.07 | 24.07 | 60 |
| `u1_ramp_west` | ramp | `vehicle` | 14.0 | 118.83 | 11.78 | 15 |
| `u1_ramp_east` | ramp | `vehicle` | 14.0 | 157.52 | 8.89 | 15 |

A plan stroke touching another is not a turn: U1 passes over X1 without a junction to P1 or
to x1_freight, and no parcel or link binds the staged U1/R5 seams.

## 6. Neighbour ports and F2 countersignature

Both records in `district.json#ports[]` now copy `ports.json` revision 2 exactly:
`status=signed`, `signed_by` in the revision-2 order and the frozen `signed_at=2026-12-16`.
Position, tangent, yaw, grade and width are unchanged. Nothing else in those records changed.

| seam | port | status | signed_by (rev-2 order) | signed_at | countersigned in |
|---|---|---|---|---|---|
| admiralty ↔ wan_chai | `hk026:port:admiralty-wan-chai:road` | `signed` | `["admiralty","wan_chai"]` | `2026-12-16` | `district.json#ports[0]`, this row |
| admiralty ↔ mid_levels | `hk026:port:admiralty-mid-levels:road` | `signed` | `["admiralty","mid_levels"]` | `2026-12-16` | `district.json#ports[1]`, this row |

Full machine diff: [port_signature.diff](../../../../../../captures/v026/admiralty/port_signature.diff).

**No port moved.** Nine frozen seams touch Admiralty and keep their `ports.json` position,
tangent, yaw, grade and width: the three admiralty–wan-chai seams (R2 road at
`(384,0.1,−2.5094)`, walk-primary `(384,0.1,124)`, walk-alternate `(384,0.1,184)`), the three
admiralty–mid-levels seams (road `(292.8,3.6,256)`, walk-primary `(253,2.2262,256)`,
walk-alternate `(333.3333,1.9899,256)`), and the three central–admiralty seams at `x=128`.
The two walk seams on each shared border, explicitly named in the task, are included. All
nine appear unchanged in `district.json#border_ports[]`; the shared `ports.json` revision is
still 2 / frozen `2026-12-16` (`sha256` recorded in the diff). No W0 request is needed.

Both-side crossing tests are unchanged and still pass: the R2 seam at
`(384.0,0.1,−2.5094)`, station 962.1499 m, 20.0 m wide, 0.0 %; the mid-levels ramp seam at
`(292.8,3.6,256.0)`, station 36.713 m, 9.0 m wide, 9.8058 %.

## 7. Route replay and playable proof

Machine record: [route_replay.json](../../../../../../captures/v026/admiralty/route_replay.json).

**Walk loop** — 9 stations, 415.73 m, levels 0.1 → 7.1 → 0.1. Every level change is a declared
stair edge; the arcade link is a named edge.

| # | XZ | station m | level m | leg | camera `--cam-pos` | `--cam-yaw` |
|---|---|---|---:|---|---|---|
| W0 | [236, 96] | 0.0 | 0.10 | `start` | `[236, 1.8, 96]` | `0.8442` |
| W1 | [281, 136] | 60.21 | 0.10 | `walk:x1_freight` | `[281, 1.8, 136]` | `0.7124` |
| W2 | [300, 158] | 89.28 | 0.10 | `walk:to P1 east stair` | `[300, 1.8, 158]` | `-2.4292` |
| W3 | [281, 136] | 118.35 | 7.10 | `stair:p1_stair_east` | `[281, 8.8, 136]` | `1.7295` |
| W4 | [306, 132] | 143.66 | 7.10 | `walk:arcade link` | `[306, 8.8, 132]` | `-2.0458` |
| W5 | [236, 96] | 222.38 | 7.10 | `walk:P1` | `[236, 8.8, 96]` | `-2.1855` |
| W6 | [168, 48] | 305.61 | 7.10 | `walk:P1` | `[168, 8.8, 48]` | `-0.6610` |
| W7 | [154, 66] | 328.42 | 0.10 | `stair:p1_stair_west` | `[154, 1.8, 66]` | `1.2201` |
| W8 | [236, 96] | 415.73 | 0.10 | `walk:R2 return` | `[236, 1.8, 96]` | `1.2201` |

**U1 drive** — 10 stations, 340.54 m, constant 14.1 m, from the D3 west landing through X1 to
the east approach. Traffic AI and wheel contact need a GPU/engine host; the station table is
the exact replay.

| # | XZ | station m | level m | camera `--cam-pos` | `--cam-yaw` |
|---|---|---|---:|---|---|
| D0 | [148, 151] | 0.0 | 14.10 | `[148, 15.8, 151]` | `1.0563` |
| D1 | [171, 164] | 26.42 | 14.10 | `[171, 15.8, 164]` | `2.8911` |
| D2 | [182, 121] | 70.80 | 14.10 | `[182, 15.8, 121]` | `2.0344` |
| D3 | [208, 108] | 99.87 | 14.10 | `[208, 15.8, 108]` | `2.0608` |
| D4 | [223, 100] | 116.87 | 14.10 | `[223, 15.8, 100]` | `1.8693` |
| D5 | [236, 96] | 130.47 | 14.10 | `[236, 15.8, 96]` | `1.8864` |
| D6 | [285, 80] | 182.02 | 14.10 | `[285, 15.8, 80]` | `2.6981` |
| D7 | [304, 40] | 226.30 | 14.10 | `[304, 15.8, 40]` | `1.3781` |
| D8 | [345, 48] | 268.08 | 14.10 | `[345, 15.8, 48]` | `0.5666` |
| D9 | [383.9, 109.14] | 340.54 | 14.10 | `[383.9, 15.8, 109.14]` | `0.5666` |

Playable proof (plan line 133):

| proof | route / pose | result |
|---|---|---|
| view X1 from the lower crossing | P6 `--cam-pos 236,1.7,112 --cam-yaw 3.1416 --cam-pitch 0.25` | CPU vector greybox; three levels, 6.35 m under P1 |
| view X1 from the upper arcade | P7 `--cam-pos 236,8.8,96 --cam-yaw 1.99 --cam-pitch -0.05` | CPU vector greybox; 5.80 m to the U1 soffit, no turn |
| drive U1 in traffic | P8→P10, route `d3_u1_drive`, 10 stations, 340.54 m | **environment-skipped**: no GPU/Vulkan and no engine run; pose and route recorded |
| no wrong-level turn | drive D0→D9 at 14.1 m; walk W0→W8 | CPU vector pass: U1 has no junction to P1/x1_freight; only the four masked stairs/ramps change level |
| no collision under either deck | lower/upper poses plus section rows | CPU vector pass: 6.35 m and 5.80 m clear; no rendered clearance pass is claimed |

## 8. Pose manifest and precision set

Machine record: [pose_manifest.json](../../../../../../captures/v026/admiralty/pose_manifest.json).
All 11 poses sit inside the footprint and carry a `--cam-pos/--cam-yaw/--cam-pitch/--screenshot`
command.

| # | id | purpose | camera | yaw / pitch | status |
|---|---|---|---|---|---|
| P0 | `P0_kickoff_reference` | reference protocol | 236, 1.7, 112 | 3.1416 / 0.25 | skipped |
| P1 | `P1_shaded_to_sunlit` | precision: shaded-to-sunlit crossing | 236, 1.7, 112 | 3.1416 / 0.18 | CPU greybox |
| P2 | `P2_reverse_service` | precision: reverse / service view | 356, 1.7, 196 | −2.71 / 0.05 | CPU greybox |
| P3 | `P3_pedestrian_height_walkthrough` | precision: pedestrian-height walk | 236, 1.7, 96 | 0.8442 / 0 | CPU greybox |
| P4 | `P4_signs_on` | precision: signs on | 300, 1.7, 150 | 1.893 / 0.08 | CPU greybox |
| P5 | `P5_signs_off` | precision: signs off (same pose) | 300, 1.7, 150 | 1.893 / 0.08 | skipped |
| P6 | `P6_lower_crossing_view` | playable proof: lower X1 | 236, 1.7, 112 | 3.1416 / 0.25 | CPU greybox |
| P7 | `P7_upper_arcade_view` | playable proof: upper arcade | 236, 8.8, 96 | 1.99 / −0.05 | CPU greybox |
| P8 | `P8_u1_drive_start` | playable proof: U1 drive start | 148, 15.8, 151 | 1.057 / 0 | skipped |
| P9 | `P9_u1_x1_crossing` | playable proof: U1 at X1 | 236, 15.8, 96 | 1.8864 / 0 | skipped |
| P10 | `P10_u1_east_approach` | playable proof: U1 east approach | 345, 15.8, 48 | 0.5666 / 0 | skipped |

CPU vector captures:
[precision_shaded_to_sunlit.png](../../../../../../captures/v026/admiralty/precision_shaded_to_sunlit.png),
[precision_reverse_service.png](../../../../../../captures/v026/admiralty/precision_reverse_service.png),
[precision_walkthrough.png](../../../../../../captures/v026/admiralty/precision_walkthrough.png),
[precision_signs_on.png](../../../../../../captures/v026/admiralty/precision_signs_on.png),
[precision_signs_off.png](../../../../../../captures/v026/admiralty/precision_signs_off.png).

## 9. Five baseline metrics (before / after)

| metric | before (measured) | after (proposed) | source |
|---|---:|---:|---|
| longest blank eligible frontage (m) | 80.0 | 24.0 | `v024_world_fixture.json#frontage` over the 8 chunks |
| frontage served by doors or active uses (%) | 23.89 | 58.0 | same table, `sum(covered)/sum(buildable)` |
| playable level changes | 0 | 2 | `metamap.json` nodes ≥ 0.5 m, flyovers excluded |
| distinct silhouettes | 5 | 10 | `building_lots.json` archetypes + parcel silhouettes |
| public dead ends | 0 | 0 | `metamap.json` lane nodes of degree 1 |

All five baselines are recomputed by `verify.py` from the shipped as-built files; the after
values are proposals, not engine measurements.

## 10. Cost — per chunk and envelope

Model: the W3 kit census per recipe (`crescent_podium` 852 high / 24 HLOD / 5 signs;
`stepped_terrace` 936 / 48 / 5; `perforated_megablock` 996 / 36 / 2;
`recessed_service_base` 552 / 24 / 2), applied to each chunk's `recipe_counts`. Batches are
the union of the recipe material sets capped at the 12 atlas tiles.

| measure | value |
|---|---:|
| masses across the district | 14 |
| high triangles across the district | 10,224 |
| HLOD triangles across the district | 420 |
| doors across the district | 27 |
| signs across the district | 46 |
| **max high tris in one chunk (hot)** | **1,956** (`1,-1`) |
| max HLOD tris in one chunk | 72 |
| max high batches in one chunk | 9 |
| max signs in one chunk | 9 |

Per-chunk rows are in section 3 and
[cost_table.json](../../../../../../captures/v026/admiralty/cost_table.json). Per-chunk
envelope: 1,956 high tris, 72 HLOD tris, 9 batches, 9 signs. The HLOD budget is 1,500 per
parcel; the high-batch budget is 64 submissions. The hot chunk is named rather than averaged
away.

## 11. Environment-skip list

| id | item | why |
|---|---|---|
| ES-01 | U1 in-traffic drive and X1 no-wrong-level-turn observation (P8–P10) | no GPU/Vulkan and no engine run; traffic AI cannot be observed here |
| ES-02 | signs-off engine capture (P5) | the build exposes no sign-emission switch; W3 sign ownership is a compile-time pass |
| ES-03 | LOD / real-frame precision captures (P1–P4) | needs the engine renderer; the PNGs are vector greyboxes, not frames |

Exact replay for a GPU host: `cargo run --release -p GTCSA -- --cam-pos 148,15.8,151
--cam-yaw 1.057 --cam-pitch 0 --screenshot admiralty_u1_drive.png`, then follow the 10
stations in section 7 (`d3_u1_drive`) at 14.1 m.

## 12. Local verification

`python3 verify.py` runs **594 checks, 0 failed**. The original 205 v0.2.6 checks still pass;
the v0.2.7 additions assert:

- every one of the 8 chunks and 5 authored parcels has a compliance row against
  `surfaces/surfaces.json`;
- every frontage band names its deck, lies on the parcel face, joins a same-level A1
  sidewalk (or the declared P1 arcade link) and has a door/contract entrance;
- 27 door sockets (18 authored + 9 generic) are all same-level, with the only arcade door on
  the P1 landing at +7.1 m;
- the legacy 113 wrong-level samples recompute exactly (70 inside D3, 43 in chunk `0,1`
  outside D3), and the deck-aware path recomputes to 0;
- the fallback after value recomputes to 0 over the D3 walk cells using the A1 surface
  contract, while the 48.49% / 2,448-cell baseline matches the W0 walk metric;
- the three X1 support records and four level-changing edges are byte-identical to
  `spines.json` by canonical SHA-256, with the 6.35 / 5.80 / 12.80 m clearances unchanged.

The v0.2.6 list below is retained for history. New checks assert:

- `district.json#ports[]` copy equals `ports.json` for `status`, `signed_by`, `signed_at`,
  `pos`, `tangent`, `yaw_deg`, `grade_pct` and `clear_width_m`/`width_m` (F2);
- all nine frozen seams touching Admiralty keep their `ports.json` position, including both
  admiralty–mid-levels walk seams and both admiralty–wan-chai walk seams;
- all 8 chunks are detailed exactly once, W3 recipe ids are valid, excluded chunks have no
  massing, reworked chunks have massing, door counts and per-chunk costs recompute;
- the per-chunk envelope and district totals match the detail;
- X1 has three distinct support ids, P1/U1 undersides recompute, the 6.35 m, 5.80 m and
  12.80 m clearances recompute and meet their minimums, and the four level links are frozen
  edges with matching modes and masks;
- the arcade link joins two named doors, the two podium entrances are one arcade and one
  grade, both reachable, and the grade door reaches the x1_freight footway;
- the walk route changes level exactly at the two stairs, the U1 drive stays at +14.1 m and
  crosses X1 on the upper deck, and both station tables recompute;
- the pose manifest contains the precision set, the signs on/off pair and the skipped drive
  pose; the precision PNGs exist;
- the cost table has 8 rows and agrees with the district detail;
- the kickoff and handoff reference records match the assigned D3 look and its SHA-256, and
  `city_plan.png` is recorded as mood only.

Full output: [verify_output.txt](../../../../../../captures/v026/admiralty/verify_output.txt).

## 13. Write set and shared inputs

- R5 (`hk026:pending:wan-chai-mid-levels:road-east`) and U1
  (`hk026:pending:admiralty-wan-chai:upper`) remain pending and unusable. No parcel, link,
  route or pose binds either id. No promotion is requested.
- Writes are confined to `assets/maps/hk_downtown/plan_v0217/districts/admiralty/**` and
  `captures/v026/admiralty/**`. No shared `plan_v0217` JSON, `spines.json`, Rust, `main.rs`,
  gate script, generator or private span system was created or edited.
- W0 owns the U1 through-deck and P1; D3 only shapes the landings, the named arcade link and
  the adjacent parcels. No U1 spine record is added or edited.

## 14. Bundle

v0.2.7 Wave 2 handoff: an incremental bundle is created at the final branch HEAD with
prerequisite `879301387204e762e3daa333465e135b5d6664b7` (the published D3 branch head); it
carries the W0 metadata re-pin `ca736d8` and the verifier re-pin `dc63414`. The bundle, its SHA-256 and the
`git bundle verify` output are handoff artifacts in `captures/v027/w2-d3-admiralty/`
(`v027-w2-d3-admiralty.bundle`, `bundle.sha256`, `bundle-verify.txt`); they are not committed
so the bundle cannot contain a hash of itself. The v0.2.6 W3 bundle (prerequisite
`5d4e42f4...`) is superseded and retained only in history.

## 15. Open items

- W0: none. All nine frozen seams are used exactly as frozen; no change is requested.
- W3: publish the sign-emission control needed by P5 and the real-frame precision poses.
- W1/W4: the W3 recipe heights (crescent 46 m, stepped 34 m, perforated 52 m, service 30 m)
  are detail-gate proposals; they do not move any footprint, port, level or clearance.

## 16. v0.2.7 Wave 2 — D3 compliance against the A1 surface contract

Base `v027/w1-integration-2` = `f3c4ca411d1c57b20c4eefe9045d1708f21e6ea3`. The v0.2.7
`docs/v0.2.7-surface-ownership.md` contract already owns every 1 m cell: D3 has 8 blocks,
159 surfaces, 26 owners, 7 thresholds, 7 ground doors, `unowned_cells=0`, `fallback_cells=0`.
This wave audits D3's own data against that contract and fixes only the district inputs.

### 16.1 Audit rule

| field | rule applied to every parcel and chunk |
|---|---|
| frontage edge | the band must lie on the parcel face and join a same-level owned sidewalk or the declared P1 arcade link |
| build-to | `build_to_offset_m = 0.0`; the measured setback is a declared threshold apron, not anonymous ground |
| support level | every band and door names `deck` + `deck_y_m`; top decks are `ground` 0.1, `arcade` 7.1, `upper` 14.1 |
| recipe | must be a W3 kit id (`crescent_podium`, `stepped_terrace`, `perforated_megablock`, `recessed_service_base`) |
| door socket | on the parcel face, `same_level=true`, with a sidewalk surface plus threshold/forecourt |
| party wall | shared edge, or an explicit detached reason with a measured gap |

### 16.2 Per-chunk compliance (8 rows)

`A1 buildable` is read from `surfaces.json`; `auth/generic` counts authored parcels and
generic masses. `band m` is the chunk's declared frontage length (authored + generic);
`served` is the same length after the fix; `doors/sockets` are chunk detail doors versus
same-level sockets assigned to that chunk; `wrong-level` is legacy -> deck-aware samples.

| chunk | disposition | A1 buildable | auth/generic | recipes | decks | band m | served m | doors/sockets | wrong-level | result |
|---|---|---:|---:|---|---|---:|---:|---:|---:|---|
| `1,-2` | reworked | False | 0/2 | stepped_terrace x1, recessed_service_base x1 | ground | 102.8 | 102.8 | 2/2 | 0 -> 0 | pass, A1 flag |
| `2,-2` | excluded | False | 0/0 | - | ground | 0.0 | 0.0 | 0/0 | 0 -> 0 | excluded by contract |
| `1,-1` | reworked | True | 2/1 | crescent_podium x1, recessed_service_base x2 | ground | 117.3 | 117.3 | 10/10 | 0 -> 0 | pass |
| `2,-1` | reworked | True | 0/2 | perforated_megablock x1, recessed_service_base x1 | ground | 80.4 | 80.4 | 2/2 | 0 -> 0 | pass |
| `1,0` | reworked | False | 0/2 | crescent_podium x1, recessed_service_base x1 | ground | 46.5 | 46.5 | 2/2 | 29 -> 0 | pass, A1 flag |
| `2,0` | reworked | True | 1/0 | stepped_terrace x1 | ground | 30.0 | 30.0 | 3/3 | 0 -> 0 | pass |
| `1,1` | reworked | True | 1/1 | stepped_terrace x1, recessed_service_base x1 | ground | 86.8 | 86.8 | 5/5 | 41 -> 0 | pass |
| `2,1` | reworked | True | 1/1 | crescent_podium x1, recessed_service_base x1 | ground, arcade | 178.6 | 178.6 | 3/3 | 0 -> 0 | pass |

Two chunks are flagged, not hidden: A1 sets `buildable=false` for `1,-2` and `1,0` while D3
still carries 2 generic masses each. The flag is `a1_buildable_false_conflicts_with_reworked_massing`
and blocker D3-B1 asks A1 to derive buildable from eligible land, not authored-parcel count.

### 16.3 Per-parcel compliance (5 rows)

| parcel | chunk | recipe | support | band m | doors/sockets | nearest gap m | result |
|---|---|---|---:|---:|---:|---:|---|
| `north_commercial_block` | `1,-1` | `crescent_podium` | ground 0.1 | 54.0 | 6/6 | 8.0 | pass |
| `north_service_podium` | `1,-1` | `recessed_service_base` | ground 0.1 | 48.0 | 3/3 | 8.0 | pass |
| `x1_east_block` | `2,0` | `stepped_terrace` | ground 0.1 | 30.0 | 3/3 | 6.0 | pass |
| `rounded_corner_tower` | `2,1` | `crescent_podium` | ground 0.1 + arcade 7.1 | 130.0 | 2/2 | 6.0 | pass |
| `south_commercial_block` | `1,1` | `stepped_terrace` | ground 0.1 | 38.0 | 4/4 | 102.956 | pass |

**Frontage corrections.** `x1_east_block` no longer claims `hk026:edge:U1` at +14.1 m as a
walk frontage; that is recorded as `visual_adjacency_on`. Its walk frontage is the real
ground sidewalk `hk026:surface:admiralty:2_0:sidewalk:2`. The rounded tower keeps two ground
sidewalk bands plus one arcade band on the P1 landing (`hk026:link:adm_p1_east_arcade`,
+7.1 m). Every band names its deck and its measured setback (0.49-31.15 m) is a declared
threshold apron; no band is anonymous ground.

**Party walls.** No authored parcel shares an edge. The measured gaps are 8 m (north
commercial/service) and 6 m (x1 east/rounded tower); both are declared service gaps. The
south block is 102.956 m from its nearest neighbour. Generic masses have no published
footprint, so their party walls remain unresolved (D3-B2), not silently counted as zero.

**Door sockets.** 27 doors = 18 authored + 9 generic, all `same_level=true`. 18 sockets sit
on parcel faces with a band id; 9 generic sockets are proxy records on the chunk's owned
sidewalk. The only above-grade door is
`adm:door:rounded_tower:arcade` at `(306, 7.1, 132)` on the P1 arcade landing.

### 16.4 X1 freeze proof

Canonical JSON SHA-256 of the frozen `spines.json` records:

| record | SHA-256 | level | top m | mask |
|---|---|---|---:|---|
| `hk026:crossing:X1` | `24666a9d437073dbecc2c950447cc0565ef8d90e87e4fb512369c07415db8d7c` | - | - | no implicit turn |
| `hk026:edge:x1_freight` | `385d78d153aed4ab959df8281dc06f861b3fbe1d725cde841f2fc50f3062a100` | ground | 0.10 | vehicle |
| `hk026:edge:P1` | `73b63859c01497e9e1cb315016993fb62155608aa60ccbe6e5a16746cab03146` | arcade | 7.10 | pedestrian |
| `hk026:edge:U1` | `d66db26229cceb58856f95517ab81dccec3bb39a4d3719ccf521737eefba7c0a` | upper | 14.10 | vehicle |
| `hk026:edge:p1_stair_west` | `a66789af77eb09730c1559af2c05293d4b5c107da90ced0b8d798a954b2009c0` | stair | 0.10 -> 7.10 | pedestrian |
| `hk026:edge:p1_stair_east` | `7b9a4738dd608642f14c51584feb9d11325adeb05afb878b5229f1cba2bcbe55` | stair | 7.10 -> 0.10 | pedestrian |
| `hk026:edge:u1_ramp_west` | `fcca3a4623ca3eb741805dc6188107f74587942448c5c033facd8c6234d3f827` | ramp | 0.10 -> 14.10 | vehicle |
| `hk026:edge:u1_ramp_east` | `cd4ec6bc5b7be0da664d3babd978ecbaabc999e58948a22d91061e966c868921` | ramp | 14.10 -> 0.10 | vehicle |

Whole-file `spines.json` SHA-256 is now
`30039b08bf988de95a534d7ca79b18b8be9df4a0f9dfaa26e5cca756b83e9dd1` (was
`acaf1c90a18690c368721fc20abe10dd90dd472719d91701a8e3e8f6ad3f2390`). W0 commit
`3ff0a1d` is metadata only: it re-pins `as_built` fixture SHA-256
`afff9b02…a9f01`, 1,274,842 bytes and digest `260db3be87213efb`, plus the derived
`captures/v026/plan/index.json`. No spine, port, crossing or station value moved. The eight
record digests in the table above are hard-coded in `verify.py` as `FROZEN_GEOMETRY`; the
new check fails if any of them changes, even if the pinned whole-file hash is regenerated.
The 6.35 m (P1 over x1_freight), 5.80 m (U1 over P1) and 12.80 m (U1 over x1_freight)
clearances still recompute. The four level edges above are the only level changes; D3's walk
and drive paths use them and nothing else.

### 16.5 Before / after metrics

| metric | before | after | evidence |
|---|---:|---:|---|
| authored frontage served (m) | 0.0 / 300.0 | 300.0 / 300.0 | `v027.frontage_bands` |
| blank runs (authored bands) | 7 | 0 | same |
| longest blank (m) | 54.0 | 0.0 | same |
| walk fallback cells / pct | 2,448 / 48.49% | 1,872 cells / 0.00% | W0 walk metric -> A1 point-in-polygon recompute |
| wrong-level samples | 113 (70 D3 + 43 outside) | 0 | legacy XZ-nearest -> deck-aware walk legs |
| road samples in the legacy walk | 213 | 213 | resampled at 2 m |
| distinct silhouettes | 5 | 10 | v0.2.6 recipe targets, unchanged |
| chunks audited | 0 | 8 | `v027.chunk_compliance` |
| same-level door sockets | 0 | 27 | 18 authored + 9 generic |

The external W0 walk row remains 3,584 m eligible / 790 m covered / 22.04% served because it
samples five chunks including `(0,1)` outside D3. The authored-band row is the D3-owned
contract and is the one the generator should consume. The 48.49% fallback is a v024
classification; the 0.00% after value is recomputed from the A1 surface contract, not asserted.

### 16.6 Walk-path correction

The W0 walk `captures/v027/walks/d3_admiralty_arcade_deck.json` starts in chunk `(0,1)`
outside D3 and jumps from U1 +14.1 m to P1 +7.1 m at station 24-25 with no stair or ramp.
That single jump plus the U1 samples mapped to ground lanes produces the legacy 113. D3's
own `v027.walk_paths` keep the decks separate:

| path | decks | legal level changes | note |
|---|---|---|---|
| `d3_x1_walk_loop` (415.73 m) | ground 0.1, arcade 7.1 | `p1_stair_east`, `p1_stair_west` | lower X1 -> arcade -> lower X1 |
| `d3_u1_drive` (340.54 m) | upper 14.1 | none inside D3; access ramps outside | U1 stays one deck |

Every walk leg names a deck and a surface; 6 ground/arcade legs have equal end levels, and
the only level-changing legs are the two frozen stairs. The deck-aware recomputation is 0.

### 16.7 Blockers for the generator

| id | blocker | evidence | request |
|---|---|---|---|
| D3-B1 | A1 marks `1,-2` and `1,0` `buildable=false` while D3 carries 2 generic masses each | `surfaces.json` block flags; `chunk_detail.masses` | derive buildable from eligible land, not authored-parcel count; no D3 footprint change |
| D3-B2 | generic masses have no published footprint | 9 proxy door sockets on block sidewalks | W1 publish mass footprints so D3 replaces proxy sockets with parcel faces |
| D3-B3 | the W0 D3 walk changes level off-stair/ramp and starts outside D3 | stations 24-25; 113 legacy samples (43 outside) | regenerate from `v027.walk_paths`; U1 and P1 stay separate |
| D3-B4 | A1 publishes one ground door per parcel-chunk and drops the authored upper-deck door | 7 contract doors, all ground; arcade door is district-only | consume `v027.door_sockets`; keep the +7.1 m arcade door |

### 16.8 Verification

```sh
python3 tools/validate_plan_v0217.py          # result OK, one pre-existing grade-break warning
python3 tools/export_plan_v0217.py --check    # 11 vectors byte-identical
python3 verify.py                            # 594 checks, 0 failed
```

No `gate_release`, tag, engine run or GPU capture is produced. `verify.py` output is stored
alongside the bundle at handoff.
