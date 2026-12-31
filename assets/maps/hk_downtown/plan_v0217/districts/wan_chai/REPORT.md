# Wan Chai (D4) — v0.2.6 Wave 3 detail submission

- Branch: `v026/w3-d4-wan-chai`, cut from `5d4e42f47e202809594ef758c18589cfd44e5682`
  (bundle prerequisite `a900c85`; both commits confirmed present before cutting).
- Directory: `assets/maps/hk_downtown/plan_v0217/districts/wan_chai/`
- Gate: detail. All 20 owned chunks carry a role, W3 recipe ids, door counts, above-grade
  links and a per-chunk cost row. No shared JSON, Rust, `main.rs` or gate script is edited.
- Environment: no `/dev/dri`, no `vulkaninfo`, no Vulkan/GPU, no engine run. Every image in
  `captures/v026/wan_chai/` is a CPU vector greybox, never an engine frame.
- First playable slice was handed off in `captures/v026/wan_chai/FIRST_SLICE.md` before the
  last chunk was dressed, so the D3–D4 and D4–D5 pairs could start.

## 1. Reference protocol — kickoff and handoff (plan line 24)

| field | kickoff | handoff |
|---|---|---|
| filename | `target_look/targetlook3.tiff` | `target_look/targetlook3.tiff` |
| sha256 | `9c51ae4e3a9c566bd6c034cdd2cef79548e70c9505cf1bddf4fd8c7e22e9a198` | same |
| provenance / authority | `team_supplied_district_look`, not a plan | same |
| one visible fact | An ochre perforated megablock carries a large white `01`; a neighbouring tower uses teal and green bracing; a sweeping ochre guideway crosses above a darker road with cars, and a long gap opens between the towers. | The `01`, the teal bracing silhouette, the guideway over the darker road and the valley gap all still read at handoff. |
| one inference | One identifier per megablock plus a continuous guideway is enough to read the pair; the valley gap, not the tower height, separates the two silhouettes. | The guideway and the gap, not tower height, are the district signature; a tower filling the gap would erase it. |
| resulting design / test | Group megablocks at the U1 landing and R3/R5 node, keep a long valley, use one `01` identifier per block, and test a car below staying on the asphalt while a pedestrian crosses the +7 m link. | Keep the 108 × 102 m valley unbridged, keep one identifier per megablock, and replay the drive + above/below walk. |
| matching in-engine pose | `--cam-pos 430,1.7,150 --cam-yaw 2.43 --cam-pitch 0.18` | same pose (P0/P1 in the pose manifest) |

`target_look/city_plan.png` (`f95c4e7e9c250d3090df66a874acf955461b0f19cf981312a4da9a34b02c9b57`)
was opened at kickoff and again at handoff as **mood only**. Visible fact: a few bright yellow
arterial ribbons and red service icons carry the hierarchy over dense dark blocks. Inference:
one continuous bright guideway reads better than block-by-block decoration. Design/test: keep
one uninterrupted guideway ribbon over darker blocks and test it at night. It was never traced,
digitised, used as a base map or redistributed; the SVG remains the sole layout authority.

No reference image bytes are copied into this submission.

## 2. Footprint

- Owned footprint (half-open): x `[384,896)` × z `[-256,384)`, 20 chunks, 128 m grid.
- Matches `spines.json` district `hk026:district:wan_chai` (20 chunks) and `geography.rs`.
- 6 chunks excluded (waterfront/infrastructure; zero eligible land), 14 reworked.

Detailed chunk roles and costs are in section 4. Overlay:
[overlay.svg](overlay.svg) · [overlay.png](overlay.png).

## 3. Per-chunk recipe table (20 rows)

Recipe ids are the W3 kit ids from `crates/GTCSA/src/city_chunks/kit_w3.rs`
(`crescent_podium`, `stepped_terrace`, `perforated_megablock`, `recessed_service_base`).
`masses` is the number of W3 massing instances originating in that chunk; `doors` includes
the authored parcel doors. Cost is the W3 kit census (section 7), not an engine measurement.

| chunk | disposition | role | W3 recipes | masses | doors | max h (m) | high tris | HLOD tris | batches | signs |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|
| `3,-2` | excluded | waterfront_reservation | — | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `4,-2` | excluded | waterfront_reservation | — | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `5,-2` | excluded | waterfront_reservation | — | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `6,-2` | excluded | waterfront_reservation | — | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `3,-1` | excluded | waterfront_transition | — | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `4,-1` | excluded | waterfront_transition | — | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `5,-1` | reworked | r2_r5_north_gateway | `perforated_megablock` ×1, `stepped_terrace` ×1, `recessed_service_base` ×1 | 3 | 3 | 52 | 2,484 | 108 | 9 | 9 |
| `6,-1` | reworked | r2_waterfront_frontage | `stepped_terrace` ×2, `recessed_service_base` ×1 | 3 | 3 | 34 | 2,424 | 120 | 9 | 12 |
| `3,0` | reworked | u1_east_landing_valley_west | `perforated_megablock` ×1, `stepped_terrace` ×1, `recessed_service_base` ×1 | 3 | 6 | 52 | 2,484 | 108 | 9 | 9 |
| `4,0` | reworked | valley_floor_r2_frontage | `perforated_megablock` ×1, `stepped_terrace` ×1, `recessed_service_base` ×1 | 3 | 7 | 52 | 2,484 | 108 | 9 | 9 |
| `5,0` | reworked | u1_east_ramp_foot | `perforated_megablock` ×1, `crescent_podium` ×1 | 2 | 2 | 52 | 1,848 | 60 | 9 | 7 |
| `6,0` | reworked | east_valley_head | `crescent_podium` ×1, `recessed_service_base` ×1 | 2 | 2 | 46 | 1,404 | 48 | 8 | 7 |
| `3,1` | reworked | r3_south_frontage | `stepped_terrace` ×1, `recessed_service_base` ×1 | 2 | 2 | 34 | 1,488 | 72 | 9 | 7 |
| `4,1` | reworked | low_workshop_pair | `recessed_service_base` ×2, `stepped_terrace` ×1 | 3 | 6 | 34 | 2,040 | 96 | 9 | 9 |
| `5,1` | reworked | r3_r5_approach | `stepped_terrace` ×1, `crescent_podium` ×1 | 2 | 2 | 46 | 1,788 | 72 | 8 | 10 |
| `6,1` | reworked | r3_r5_transit_node | `perforated_megablock` ×1, `crescent_podium` ×1 | 2 | 5 | 52 | 1,848 | 60 | 9 | 7 |
| `3,2` | reworked | r3_south_edge | `stepped_terrace` ×1, `recessed_service_base` ×1 | 2 | 2 | 34 | 1,488 | 72 | 9 | 7 |
| `4,2` | reworked | wc_ml_ramp_approach | `crescent_podium` ×1, `stepped_terrace` ×1 | 2 | 2 | 46 | 1,788 | 72 | 8 | 10 |
| `5,2` | reworked | wc_ml_ramp_head | `perforated_megablock` ×1, `recessed_service_base` ×1 | 2 | 2 | 52 | 1,548 | 60 | 6 | 4 |
| `6,2` | reworked | r5_east_climb | `crescent_podium` ×1, `recessed_service_base` ×1 | 2 | 2 | 46 | 1,404 | 48 | 8 | 7 |

Every reworked chunk has at least one mass; every excluded chunk has none. Each mass is at
least a 30 m service base, the three transit nodes reach 52 m, and only the U1 landing and the
R3/R5 node carry tall brutalist megablocks.

## 4. Block plan and the long valley

| parcel | W3 recipe | use | polygon XZ | area m² | levels m | silhouette | frontage | doors |
|---|---|---|---|---|---:|---|---|---:|
| `megablock_west` | `perforated_megablock` | megablock | [[416,36],[486,36],[486,100],[416,100]] | 4,480 | 0.1–52.0 | `perforated_brutalist_megablock` | U1 | 4 |
| `megablock_east` | `perforated_megablock` | megablock | [[600,80],[676,80],[676,160],[600,160]] | 6,080 | 0.1–52.0 | `braced_megablock` | R5 | 5 |
| `megablock_r3r5` | `perforated_megablock` | megablock | [[744,130],[820,130],[820,174],[744,174]] | 3,344 | 0.1–52.0 | `perforated_brutalist_megablock` | R3, R5 | 4 |
| `workshop_west` | `recessed_service_base` | low_workshop | [[500,146],[560,146],[560,170],[500,170]] | 1,440 | 0.1–30.0 | `low_workshop` | R3 | 3 |
| `workshop_east` | `recessed_service_base` | low_workshop | [[600,164],[640,164],[640,196],[600,196]] | 1,280 | 0.1–30.0 | `low_workshop` | R5 | 2 |

The contract version listed 14 m for every parcel; that was a deck level, not a silhouette
height. Detailing raises the three megablocks to the W3 `perforated_megablock` census (52 m) and
the two workshops to the `recessed_service_base` census (30 m), so "tall at transit nodes, low
workshops between them" is now true in the data. Footprints, areas, clearances and doors are
unchanged.

**Valley correction.** The contract version claimed two skewed links. A second link could only
cross the protected valley, so this submission keeps **one** door-to-door link and states it:

- `hk026:link:valley_workshop_roof`, stair, level +7.0 m, from `wc:door:workshop_east:upper`
  `(620,7.0,164)` to `wc:door:megablock_east:south-upper` `(648,7.0,160)`, run 28.28 m,
  0.0 % grade, 2.4 m clear width, 6.0 m clear below, `crosses_valley=false`.
- The 6.9 m climb from the 0.1 m street to the +7.0 m terrace is a block-core stair (42 m run,
  16.4 %, inside the 60 % stair limit), not a second span; that is why the valley stays open.
- The `long_valley` open space stays `[[496,40],[600,40],[600,142],[496,142]]`, 10,608 m² at
  0.1 m, 108 × 102 m, unbridged. No parcel overlaps it and the link stops at its edge.

W3 must publish an upper-door socket on `workshop_east` and `megablock_east`; the district data
names both doors so the link cannot become a free-standing span.

## 5. Profile

| from | y m | to | y m | via | mode | run m | avg grade % | max grade % | limit % | width m | source |
|---|---|---|---:|---|---|---:|---:|---:|---:|---:|---|
| upper | 14.1 | ground | 0.1 | `u1_ramp_east`, 157.5 m at max 8.89 % | `ramp` | 157.52 | 8.89 | 8.89 | 15 | 7.00 | graph |
| ground | 0.1 | terrace | 7.0 | block-core stair to the +7 m terrace, then the level door-to-door link, 42 m core run | `stair` | 42.00 | 16.40 | 16.40 | 60 | 2.40 | proposed |

The 42 m core stair climbs 6.9 m at 16.4 %. The separate +7.0 m link is level because both
named doors sit on the terrace; it clears the 6.0 m service lane below and does not bridge
the valley.

## 6. Neighbour ports and F2 countersignature

Both ports in `district.json#ports[]` now copy `ports.json` revision 2 exactly: `status=signed`,
`signed_by` in the revision-2 order and the frozen `signed_at=2026-12-16`. Position, tangent,
yaw, grade and width are unchanged. Nothing else in those records changed.

| seam | port | status | signed_by (rev-2 order) | signed_at | countersigned in |
|---|---|---|---|---|---|
| admiralty ↔ wan_chai | `hk026:port:admiralty-wan-chai:walk-primary` | `signed` | `["admiralty","wan_chai"]` | `2026-12-16` | `district.json#ports[0]`, this row |
| wan_chai ↔ mid_levels | `hk026:port:wan-chai-mid-levels:road` | `signed` | `["wan_chai","mid_levels"]` | `2026-12-16` | `district.json#ports[1]`, this row |

Full machine diff: `captures/v026/wan_chai/port_signature.diff`.

Both-side crossing tests are unchanged and still pass: the walk seam at
`(384.0, 0.1, 124.0)`, station 16.4924 m, 4.0 m wide, 0.0 %; the ramp seam at
`(700.4444, 3.7778, 384.0)`, station 34.8294 m, 9.0 m wide, 10.8465 %. The two staged seams
(`hk026:pending:admiralty-wan-chai:upper` on U1, `hk026:pending:wan-chai-mid-levels:road-east`
on R5) stay `pending`, `bound=false`, and no id from either appears in this submission. No W0
request is raised because no port change is needed.

## 7. Route replay and playable proof

Mode `mixed`, 10 stations, 599.5 m total. Full machine record:
`captures/v026/wan_chai/route_replay.json`; capture `route_capture.svg` / `route_capture.png`.

| # | XZ | station m | level m | leg | camera `--cam-pos` | `--cam-yaw` |
|---|---|---|---:|---|---|---|
| S0 | [562, 69] | 0.0 | 14.10 | `start` | `[562, 15.8, 69]` | `1.8034` |
| S1 | [600, 60] | 39.1 | 10.60 | `drive:u1_ramp_east` | `[600, 12.3, 60]` | `1.7682` |
| S2 | [650, 50] | 90.1 | 6.10 | `drive:u1_ramp_east` | `[650, 7.8, 50]` | `1.7798` |
| S3 | [716, 36] | 157.6 | 0.10 | `drive:u1_ramp_east` | `[716, 1.8, 36]` | `-0.8008` |
| S4 | [650, 100] | 249.5 | 0.10 | `walk:valley_floor` | `[650, 1.8, 100]` | `-0.588` |
| S5 | [620, 145] | 303.6 | 7.00 | `stair:valley_link` | `[620, 8.7, 145]` | `0.5191` |
| S6 | [640, 180] | 343.9 | 0.10 | `walk` | `[640, 1.8, 180]` | `1.0603` |
| S7 | [715, 222] | 429.9 | 0.10 | `walk` | `[715, 1.8, 222]` | `-0.4218` |
| S8 | [680, 300] | 515.4 | 0.10 | `walk` | `[680, 1.8, 300]` | `-0.0476` |
| S9 | [676, 384] | 599.5 | 3.80 | `walk` | `[676, 5.5, 384]` | `-0.0476` |

Playable proof (plan line 132):

| proof | route / pose | result |
|---|---|---|
| follow the curved approach while another car stays on the asphalt | drive S0→S3; observe R2 from `--cam-pos 650,7.8,50 --cam-yaw -2.01 --cam-pitch -0.25` | **environment-skipped**, no engine run; route and pose recorded |
| walk between two blocks above grade | S5 `--cam-pos 620,8.7,145 --cam-yaw 0.5191 --cam-pitch 0` on the +7 m link | CPU vector greybox pass; the link joins two named doors |
| cross underneath | S6 `--cam-pos 640,1.8,180 --cam-yaw 1.0603 --cam-pitch 0` | CPU vector greybox pass; 6.0 m clear below |
| signs and LODs from both sides | S4 valley side and S6 south side, signs on/off pair | **environment-skipped** for the engine pass; pose pair recorded |

## 8. Pose manifest and precision set

Machine record: `captures/v026/wan_chai/pose_manifest.json`. All 11 poses sit inside the
footprint and carry a `--cam-pos/--cam-yaw/--cam-pitch/--screenshot` command.

| # | id | purpose | camera | yaw / pitch | status |
|---|---|---|---|---|---|
| P0 | `P0_kickoff_reference` | reference protocol | 430, 1.7, 150 | 2.43 / 0.18 | skipped |
| P1 | `P1_oblique_guideway` | precision: oblique guideway | 430, 1.7, 150 | 2.43 / 0.18 | CPU greybox |
| P2 | `P2_reverse_service` | precision: reverse / service view | 610, 1.7, 300 | 0.60 / 0.05 | CPU greybox |
| P3 | `P3_camera_height_walkthrough` | precision: camera-height walk | 650, 1.7, 100 | −0.588 / 0 | CPU greybox |
| P4 | `P4_signs_on` | precision: signs on | 620, 1.7, 145 | 0.5191 / 0 | CPU greybox |
| P5 | `P5_signs_off` | precision: signs off (same pose) | 620, 1.7, 145 | 0.5191 / 0 | skipped |
| P6 | `P6_in_traffic_observe` | playable proof: car on asphalt | 650, 7.8, 50 | −2.01 / −0.25 | skipped |
| P7 | `P7_above_grade_link` | playable proof: above grade | 620, 8.7, 145 | 0.5191 / 0 | CPU greybox |
| P8 | `P8_cross_underneath` | playable proof: cross underneath | 640, 1.8, 180 | 1.0603 / 0 | CPU greybox |
| P9 | `P9_valley_side_lod` | signs / LOD from valley side | 650, 1.8, 100 | −0.588 / 0 | skipped |
| P10 | `P10_south_side_lod` | signs / LOD from south side | 640, 1.8, 180 | 1.0603 / 0 | skipped |

CPU vector captures in `captures/v026/wan_chai/`:
[precision_oblique_guideway.png](../../../../../../captures/v026/wan_chai/precision_oblique_guideway.png),
[precision_reverse_service.png](../../../../../../captures/v026/wan_chai/precision_reverse_service.png),
[precision_walkthrough.png](../../../../../../captures/v026/wan_chai/precision_walkthrough.png),
[precision_signs_on.png](../../../../../../captures/v026/wan_chai/precision_signs_on.png),
[precision_signs_off.png](../../../../../../captures/v026/wan_chai/precision_signs_off.png).

## 9. Five baseline metrics (before / after)

| metric | before (measured) | after (proposed) | source |
|---|---:|---:|---|
| longest blank eligible frontage (m) | 128.0 | 40.0 | `v024_world_fixture.json#frontage` over the 20 chunks |
| frontage served by doors or active uses (%) | 26.65 | 56.0 | same table, `sum(covered)/sum(buildable)` |
| playable level changes | 0 | 1 | `metamap.json` nodes ≥ 0.5 m, flyovers excluded |
| distinct silhouettes | 5 | 8 | `building_lots.json` archetypes + parcel silhouettes |
| public dead ends | 1 | 0 | `metamap.json` lane nodes of degree 1 |

All five baselines are recomputed by `verify.py` from the shipped as-built files; the after
values are proposals, not engine measurements.

## 10. Cost — per chunk and envelope (not a district total that hides a hot chunk)

Model: the W3 kit census per recipe (`crescent_podium` 852 high / 24 HLOD / 5 signs;
`stepped_terrace` 936 / 48 / 5; `perforated_megablock` 996 / 36 / 2;
`recessed_service_base` 552 / 24 / 2), applied to each chunk's `recipe_counts`. Batches are
the union of the recipe material sets capped at the 12 atlas tiles.

| measure | value |
|---|---:|
| masses across the district | 33 |
| high triangles across the district | 26,520 |
| HLOD triangles across the district | 1,104 |
| doors across the district | 46 |
| signs across the district | 114 |
| **max high tris in one chunk (hot)** | **2,484** (`5,-1`, tied with `3,0` and `4,0`) |
| max HLOD tris in one chunk | 120 (`6,-1`) |
| max high batches in one chunk | 9 |
| max signs in one chunk | 12 (`6,-1`) |

Per-chunk rows are in section 3 and `captures/v026/wan_chai/cost_table.json`. Per-chunk
envelope: 2,484 high tris, 120 HLOD tris, 9 batches, 12 signs. The HLOD budget is 1,500 per
parcel (the 120 is spread over three parcels); the high-batch budget is 64 submissions. No
single chunk approaches either, and the hot chunk is named rather than averaged away.

## 11. Environment-skip list

| id | item | why |
|---|---|---|
| ES-01 | curved-approach in-traffic observation (P6) | no GPU/Vulkan and no engine run; a car AI cannot be observed here |
| ES-02 | signs-off capture (P5) | the build exposes no sign-emission switch; W3 sign ownership is a compile-time pass |
| ES-03 | LOD transitions from both sides (P9/P10) | needs the engine renderer; only CPU vector greybox is available |
| ES-04 | all five precision captures (P1–P5) | no GPU/Vulkan; the PNGs are diagrams, not frames |

## 12. Local verification

`python3 verify.py` now runs **156 checks, 0 failed**: the original 88-check contract baseline
plus 68 new checks. New checks assert:

- `district.json#ports[]` copy equals `ports.json` for `status`, `signed_by`, `signed_at`,
  `pos`, `tangent`, `yaw_deg`, `grade_pct` and `clear_width_m`/`width_m` (F2);
- all 20 chunks are detailed exactly once, W3 recipe ids are valid, excluded chunks have no
  massing, reworked chunks have massing, door counts and per-chunk costs recompute;
- the per-chunk envelope matches the detail and stays inside the per-parcel HLOD and
  12-tile batch limits;
- the long valley is unbridged and no parcel fills it; the one link joins one origin and one
  landing door outside the valley;
- no staged R5/U1 id is consumed and both pending seams remain `pending`/`bound=false`;
- the pose manifest contains the precision set and the signs on/off pair, and the in-traffic
  pose is marked environment-skipped;
- the route replay recomputes its station table and crosses the +7 m level change;
- the cost table and the first-slice handoff exist and agree;
- the kickoff and handoff reference records match the assigned D4 look and its SHA-256.

Full output: `captures/v026/wan_chai/verify_output.txt`.

## 13. Staged seams and write set

- R5 (`hk026:pending:wan-chai-mid-levels:road-east`) and U1
  (`hk026:pending:admiralty-wan-chai:upper`) remain pending and unusable. No parcel, link,
  route or pose binds either id. No promotion is requested.
- Writes are confined to `assets/maps/hk_downtown/plan_v0217/districts/wan_chai/**` and
  `captures/v026/wan_chai/**`. No shared JSON, Rust, `main.rs`, gate script, generator or
  private traffic layer was created or edited.

## 14. Bundle

At handoff the branch is committed locally and exported as a thin bundle with prerequisite
`5d4e42f47e202809594ef758c18589cfd44e5682`. Bundle path, SHA-256 and `git bundle verify`
output are recorded in the final task report; the bundle is not committed to the repository.

## 15. Open items

- W0: none. The two signed ports and both staged seams are used exactly as frozen.
- W3: publish the two upper-door sockets named in section 4 and the sign-emission control
  needed by P5.
- W1/W4: the three megablock heights (52 m) and two workshop heights (30 m) are design
  proposals for the detail gate; they do not move any footprint, port or level change.

## 16. v0.2.7 Wave 2 — D4 compliance audit (city-wide generation readiness)

Base `v027/w1-integration-2` = `f3c4ca4`, branch `v027/w2-d4-wan-chai`. This wave audits all
20 owned chunks parcel by parcel against the frozen surface contract (`surfaces.json`
revision 3, 1,084 surfaces, 56 blocks) and against the frozen W0 slice that the contract
folds into chunks `4,1`/`5,1`. The machine-readable record is
[v027_compliance.json](v027_compliance.json) (`v027.d4_compliance.v1`); this section is its
human summary. No street, port, minimap or Rust change was made. R5 stays staged with
0 ports activated. Engine captures are skipped: this workspace has no GPU/Vulkan.

### 16.1 What changed in the district data

- `links[0]` now names the canonical frozen doors
  `hk026:door:wan_chai:workshop_east:upper` and `hk026:door:wan_chai:megablock_east:south_upper`;
  the legacy `wc:` ids are preserved in `legacy_from_door` / `legacy_to_door`. Run, rise and
  both door positions are unchanged.
- Every parcel carries a `v027` block: fragment refs, `frontage_on_ground`, frontage
  surface, support, door sockets (fixture + contract), party-wall count, nearest owned
  surface and status. `frontage_on` is left untouched as design intent because two parcels
  declare an upper-level or far-away edge (B9).
- Every `chunk_detail` row carries a `contract` block: block id, fragment ids, frontage,
  served frontage, blank frontage and contract/fixture door counts. Before this wave chunk
  `5,1` declared no authored parcel although the contract holds two there.
- `metrics_v027` records the measured contract values next to the untouched W3 `metrics`.
- Top-level `v027` records the compliance pointer, the staged R5 state, the frozen fixtures,
  the blocker ids and the gate result.

### 16.2 Per-fragment compliance (10 plot fragments: 7 contract rows + 3 frozen rows)

| fragment | source | frontage edge | street | build-to | owned frontage surface | served / length | doors | status |
|---|---|---|---|---|---|---|---|---|
| 3,0/megablock_west | contract | 2 | R2 | 49.65 m | — | 0.0 / 70.0 m | 1 | `blocked_frontage` |
| 4,0/megablock_east | contract | 3 | R2 | 97.45 m | — | 0.0 / 40.0 m | 1 | `blocked_frontage` |
| 5,0/megablock_east | contract | 3 | R5 | 10.02 m | carriageway 1 | 17.5 / 48.0 m | 1 | `conflict_plot_over_street` |
| 3,1/workshop_west | contract | 1 | R3 | 16.88 m | — | 0.0 / 12.0 m | 1 | `blocked_frontage` |
| 4,1/workshop_west | contract | 3 | R3 | 36.71 m | — | 0.0 / 48.0 m | 1 | `blocked_frontage` |
| 5,1/megablock_r3r5 | contract | 1 | R3 | 33.35 m | — | 0.0 / 24.0 m | 1 | `blocked_frontage` |
| 6,1/megablock_r3r5 | contract | 3 | R3 | 21.86 m | — | 0.0 / 52.0 m | 1 | `blocked_frontage` |
| 4,1/megablock_east | frozen | 2 | R5 | 7.07 m | sidewalk sidewalk_north | 64.0 / 64.0 m | 2 | `compliant` |
| 5,1/megablock_east | frozen | 2 | R5 | 7.07 m | sidewalk sidewalk_north | 64.0 / 64.0 m | 2 | `compliant` |
| 4,1/workshop_east | frozen | 0 | service_lane_east | 3.00 m | sidewalk sidewalk_workshop_front | 40.0 / 40.0 m | 3 | `compliant_fixture_overlay` |

The two `megablock_east` rows are the two chunk portions of one frozen record (plot
600-664 x 128-140, frontage z=140 on R5, build-to 7.07 m, 64 m frontage, 2 doors); the
`workshop_east` row is the frozen plot 600-640 x 164-196 with 40 m frontage on the
six-metre service lane at build-to 3.00 m. Neither id nor door moved. `5,0` keeps only
17.5 m of served frontage, and that reach is a carriageway rather than a footpath, while the
plot puts 299 m2 of itself under an owned R5 carriageway: it is the one
`conflict_plot_over_street` row.

### 16.3 Per-chunk compliance table (20 owned chunks)

| chunk | disposition | contract block | fragments | frontage | served | blank | doors c/f | masses | high tris | status |
|---|---|---|---|---|---|---|---|---|---|---|
| 3,-2 | excluded | 3_-2 | — | 0.0 | 0.0 | 0.0 | 0/0 | 0 | 0 | `excluded` |
| 4,-2 | excluded | 4_-2 | — | 0.0 | 0.0 | 0.0 | 0/0 | 0 | 0 | `excluded` |
| 5,-2 | excluded | 5_-2 | — | 0.0 | 0.0 | 0.0 | 0/0 | 0 | 0 | `excluded` |
| 6,-2 | excluded | 6_-2 | — | 0.0 | 0.0 | 0.0 | 0/0 | 0 | 0 | `excluded` |
| 3,-1 | excluded | 3_-1 | — | 0.0 | 0.0 | 0.0 | 0/0 | 0 | 0 | `excluded` |
| 4,-1 | excluded | 4_-1 | — | 0.0 | 0.0 | 0.0 | 0/0 | 0 | 0 | `excluded` |
| 5,-1 | reworked | 5_-1 | — | 0.0 | 0.0 | 0.0 | 0/0 | 3 | 2484 | `no_contract_plot` |
| 6,-1 | reworked | 6_-1 | — | 0.0 | 0.0 | 0.0 | 0/0 | 3 | 2424 | `no_contract_plot` |
| 3,0 | reworked | 3_0 | megablock_west | 70.0 | 0.0 | 70.0 | 1/0 | 3 | 2484 | `blocked_frontage` |
| 4,0 | reworked | 4_0 | megablock_east | 40.0 | 0.0 | 40.0 | 1/0 | 3 | 2484 | `blocked_frontage` |
| 5,0 | reworked | 5_0 | megablock_east | 48.0 | 17.5 | 30.5 | 1/0 | 2 | 1848 | `conflict_plot_over_street` |
| 6,0 | reworked | 6_0 | — | 0.0 | 0.0 | 0.0 | 0/0 | 2 | 1404 | `no_contract_plot` |
| 3,1 | reworked | 3_1 | workshop_west | 12.0 | 0.0 | 12.0 | 1/0 | 2 | 1488 | `blocked_frontage` |
| 4,1 | reworked | 4_1 | workshop_west, megablock_east, workshop_east | 128.0 | 80.0 | 48.0 | 3/3 | 3 | 2040 | `partial` |
| 5,1 | reworked | 5_1 | megablock_r3r5, megablock_east | 48.0 | 24.0 | 24.0 | 2/1 | 2 | 1788 | `partial` |
| 6,1 | reworked | 6_1 | megablock_r3r5 | 52.0 | 0.0 | 52.0 | 1/0 | 2 | 1848 | `blocked_frontage` |
| 3,2 | reworked | 3_2 | — | 0.0 | 0.0 | 0.0 | 0/0 | 2 | 1488 | `no_contract_plot` |
| 4,2 | reworked | 4_2 | — | 0.0 | 0.0 | 0.0 | 0/0 | 2 | 1788 | `no_contract_plot` |
| 5,2 | reworked | 5_2 | — | 0.0 | 0.0 | 0.0 | 0/0 | 2 | 1548 | `no_contract_plot` |
| 6,2 | reworked | 6_2 | — | 0.0 | 0.0 | 0.0 | 0/0 | 2 | 1404 | `no_contract_plot` |

Status mix: 6 `excluded`, 7 `no_contract_plot`, 4 `blocked_frontage`, 2 `partial`,
1 `conflict_plot_over_street` — 20 of 20 rows accounted for.

### 16.4 Metrics before / after

| metric | W3 before | W3 after (claimed) | v0.2.7 measured |
|---|---|---|---|
| longest blank eligible frontage | 128 m | 40 m | 70.0 m (3,0/megablock_west) |
| frontage served by doors or active uses | 26.65% | 56.0% | 30.53% (121.5 of 398.0 m) |
| playable level changes | 0 | 1 | 1 (+7.0 m door-to-door link) |
| distinct silhouettes | 5 | 8 | 8 |
| public dead ends | 1 | 0 | 0 |
| doors | 46 | 46 | 10 contract + 4 frozen = 14 |
| blank frontage | — | — | 276.5 m |
| fallback fragments (0 m served) | — | — | 6 |
| plot over owned street | — | — | 379 m2 |
| long valley | 10,608 m2 | 10,608 m2 | 10,608 m2, unbridged |

The W3 "after" pair does not survive the folded contract: 56.0%% served and a 40 m blank
run were computed from the W3 massing rows, while the contract measures 30.53% served and a
70.0 m blank run at `3,0/megablock_west`. The W3 values stay untouched in `metrics` so the older checks
keep their meaning; `metrics_v027` is authoritative for generation.

Data-readiness deltas from this wave: chunks with a contract declaration 0 → 20/20;
parcels with fragment records 0 → 5/5; canonical link door refs 0/2 → 2/2; door sockets
recorded 0/14 → 14/14; ground frontage declared 0/5 → 5/5; R5 corridor recorded 0 → 1
staged record.

### 16.5 Doors, party walls, cost and the valley

- 14 distinct doors: 10 contract (one per plot clip) and 4 frozen. All 14 resolve a
  same-level threshold or sidewalk chain. Only 1 contract door sits on its own plot
  (chunk `5,0`, 11.98 m from the edge); 9 were authored against the district parcel and
  land 0.85-70.74 m outside their chunk clip (B7). The frozen `south_upper` door is 20 m
  outside its plot and stays a fixture.
- No party wall exists between two distinct parcels: the slice parcels face each other
  across the 6 m service lane. The four shared edges are intra-parcel chunk splits at
  x=512, x=640 (twice) and x=768; they are listed so generation does not strip detail.
- Per-chunk cost is unchanged: 33 masses, 26,520 high triangles, 1,104 HLOD triangles,
  114 signs, hot chunk `5,-1` at 2,484 high triangles, at most 9 batches per chunk.
- The long valley stays 10,608 m2 and unbridged; the one level change is the +7 m link.

### 16.6 R5 corridor, still staged

The slice demonstrates R5 with `sidewalk_north`, `sidewalk_south`, a 9 m carriageway and a
second sidewalk in front of the workshop. The folded contract keeps none of those under
the two fixture plots: it emits `residual_terrain` there. Worse, the contract clip
`4,1 / megablock_east` (600-640 x 128-160) overlaps 720 m2 of slice R5 walking and driving
surfaces and the `5,1` clip (640-676 x 128-160) overlaps 382 m2. In the other direction the
frozen plot overlaps the folded R5 band by 23 m2 in `4,1` and 229 m2 in `5,1`, because the
slice R5 runs east-west at z 145-152 while the spine R5 curves through (639,141). R5 stays
`staged`, `bound=false`, 0 ports activated, no minimap change; the delta is recorded, not
resolved, because it needs a contract re-cut (B1-B4).

### 16.7 Gate

```
python3 tools/validate_plan_v0217.py
  result    : OK   (60 chunks, 1084 surfaces, 42 district files, fallback_cells 0)
python3 tools/export_plan_v0217_svg.py --check
  plan vectors OK (11 files, byte-identical)
python3 assets/maps/hk_downtown/plan_v0217/districts/wan_chai/verify.py
  wan_chai: 206 checks, 0 failed
```

`verify.py` grew from 156 to 206 checks: 50 new checks recompute the 20-chunk table, the 10
fragment rows (plot, frontage, build-to, surface, served length, blank runs, support,
recipe, status), the 14-door census and its threshold chains, the party-wall exclusion, the
headline metrics, the frozen plots and doors, the R5 deltas and the district copy. No
`gate_release`, no tag: `gate_release: skipped`, `tag: none`.

### 16.8 Blockers for the generator

- **B1** the folded contract drops the slice's R5 frontage surfaces. Evidence: the all-chunk contract emits residual_terrain under both fixture plots; sidewalk_north and sidewalk_workshop_front exist only in captures/v027/w1-overlay/inputs/surfaces.json. Handover: consume the frozen slice surfaces for these two parcels, as the R1 frontage record already does (`Game Planner (surface contract)`).
- **B2** contract plot clips overlap the slice's R5 corridor. Evidence: the 4,1 megablock clip overlaps 720 m2 of slice R5 walking/driving surfaces (sidewalk_north 160, sidewalk_south 200, carriageway_r5_west 280, service lane 80); the 5,1 clip overlaps 382 m2. Handover: re-cut both clips; this wave declares the frozen plot as the fixture plot limit (`Game Planner (surface contract)`).
- **B3** the fixture plot overlaps the folded R5 band. Evidence: 23 m2 in 4,1 and 229 m2 in 5,1 against the folded contract's R5 carriageway/sidewalk. Handover: pick one R5 alignment before city-wide generation; the slice plot stays frozen meanwhile (`Game Planner + Level Designer`).
- **B4** the 5,0 plot sits under an owned street. Evidence: 299 m2 of owned R5 carriageway/sidewalk under the 640-676 x 80-128 clip. Handover: re-cut the 5,0 clip along R5 (`Game Planner (surface contract)`).
- **B5** six fragments have no owned frontage. Evidence: build-to 49.65 m (3,0), 97.45 m (4,0), 16.88 m (3,1), 36.71 m (4,1 workshop_west), 33.35 m (5,1 megablock_r3r5), 21.86 m (6,1 megablock_r3r5). Handover: extend the owned sidewalk/carriageway to these plots or re-cut them; district data marks them blocked (`Game Planner (surface contract)`).
- **B6** seven reworked chunks have no contract plot limit. Evidence: chunks 5,-1 6,-1 6,0 3,2 4,2 5,2 6,2 carry 16 W3 masses and 16 doors but zero plot_limits. Handover: publish plot limits for these chunks (`Game Planner (surface contract)`).
- **B7** contract doors are authored against the district parcel, not the chunk clip. Evidence: 9 of 10 contract doors sit 0.85-70.74 m outside their fragment; only the 5,0 door stays inside (11.98 m from its edge). Handover: use the frozen fixture doors where they exist and re-derive the rest after the plot re-cut (`Game Planner (surface contract)`).
- **B8** there is no party wall between distinct parcels. Evidence: all six shared edges are intra-parcel chunk splits at x=512, x=640 and x=768. Handover: read party_walls; intra_parcel_splits lists the exclusions (`Level Designer (recorded)`).
- **B9** frontage_on design intent is not a ground frontage. Evidence: megablock_west declares U1 (level upper, y 14.1) and megablock_r3r5 declares R5 at 71.47 m. Handover: read frontage_on_ground; frontage_on stays as design intent only (`Level Designer (recorded)`).
- **B10** R5 stays staged and unactivated. Evidence: ports.json keeps R5 pending and unbound; no port, street or minimap change in this wave. Handover: wait for the port activation wave (`Level Designer + Game Planner`).

Structural CPU evidence only: no engine frame, no GPU capture. The bundle, its SHA-256 and
the full `verify.py` output live in `captures/v027/w2-d4-wan-chai/`.
