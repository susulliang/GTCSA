# Sheung Wan (D1) — v0.2.6 Wave 3 detail gate + v0.2.7 Wave 2 frontage compliance

> **Current authority: §0 (v0.2.7 Wave 2).** The W3 sections below remain the historical
> detail-gate record; where their parcel areas or socket counts disagree with §0, §0 wins.

## 0. v0.2.7 Wave 2 — frontage data compliance

- Branch `v027/w2-d1-sheung-wan`, cut from `v027/w1-integration-2` = `f3c4ca4`; exact submitted
  HEAD and tree are in `captures/v027/w2-d1-sheung-wan/commit.txt`.
- Scope: `districts/sheung_wan/**` only. No street, port, spine, hero-envelope, schema, Rust,
  other-district or gate-script edit. Units are metres; plan is X/Z, Y is up; support datum is
  **0.10 m**.
- Environment: no `/dev/dri`, no Vulkan/GPU surface. **All engine captures are
  environment-skipped.** Evidence in this wave is CPU structural vector only.

### 0.1 Audit method

Every parcel was tested against the frozen surface ledger
(`plan_v0217/surfaces/surfaces.json`, 1 084 surfaces, 0 fallback cells):

1. one parcel edge, sampled every 0.25 m, must lie within **12.0 m** of a real owned street
   surface (`sidewalk` or `carriageway`, owner role `street`, level `ground`, y `0.10`);
   12.0 m mirrors `FRONTAGE_LANE_TOLERANCE_M` in `district_plan.rs`;
2. the run is clipped to the sampled interval that is actually within tolerance, so a long
   polygon edge cannot claim frontage it does not face;
3. 1.2 m `:seam:` sidewalk slivers were excluded as frontage runs (they are real owned cells but
   cannot serve a shop front);
4. the frontage edge may not be a shared party-wall edge;
5. a recipe must be one of the four frozen families or `MidRiseInfill`;
6. at least one socket must sit on the frontage edge and resolve to a same-level sidewalk
   (approach ≤ 12.0 m); a named threshold is only authoritative when it touches the wall;
7. party walls are reciprocal and measured from shared edges ≥ 1.0 m.

### 0.2 Per-chunk compliance (8/8 owned chunks, 11/11 parcels)

Every parcel failed before the fix: no `frontage` record, no build-to line, no support level,
`frontage_on` naming a spine alias (`hk026:edge:R1…R4/P2`) rather than a ledger surface, no
resolving street door, and no party-wall declaration. Three also failed the 12 m tolerance:
`service_podium_b` **27.00 m**, `market_edge_podium` **15.00 m**, `waterfront_bay` **13.24 m**.

| chunk | parcel | before | after: street surface / run / build-to | sockets | party walls |
|---|---|---|---|---:|---:|
| `-2,-1` | `market_bay_west` | FAIL — R2/P2 alias; 0/6 doors resolve; no build-to/support | `sidewalk:4` / 25.25 m / 2.74 m | 3 | 0 |
| `-3,-1 / -2,-1` | `market_bay_north` | FAIL — P2 alias; 0/8 doors resolve; 6.57 m in tolerance | `sidewalk:1` / 14.25 m / 8.28 m | 2 | 0 |
| `-3,0 / -2,0` | `service_podium_a` | FAIL — R4 alias; 0/3 doors resolve; 6.57 m | `sidewalk:2` / 22.00 m / 7.35 m | 1 | 0 |
| `-2,0` | `service_podium_b` | FAIL — R4 alias; **27.00 m > 12 m**; 0/3 doors | `sidewalk:4` / 42.00 m / 0.00 m | 3 | 1 |
| `-2,0` | `market_edge_podium` | FAIL — walk alias; **15.00 m > 12 m**; 0/4 doors | `sidewalk:4` / 42.00 m / 0.00 m | 6 | 1 |
| `-3,-2` | `waterfront_row` | FAIL — R1 alias; 0/2 doors resolve; 6.39 m | `sidewalk:3` / 23.09 m / 6.39 m | 2 | 0 |
| `-2,-2` | `waterfront_bay` | FAIL — R1 alias; **13.24 m > 12 m**; 0/2 doors | `sidewalk:6` / 9.09 m / 2.68 m | 1 | 0 |
| `-3,-1` | `west_service_row` | FAIL — R4 alias; 0/2 doors resolve; 4.61 m | `sidewalk:4` / 38.51 m / 4.61 m | 3 | 0 |
| `-3,0` | `west_terrace` | FAIL — R4 alias; 0/2 doors resolve; 8.21 m | `sidewalk:5` / 8.52 m / 8.21 m | 1 | 0 |
| `-3,1` | `north_landmark_podium` | FAIL — R3 alias; 0/2 doors resolve; 8.37 m | `sidewalk:1` / 26.51 m / 8.59 m | 3 | 0 |
| `-2,1` | `north_market_row` | FAIL — R3 alias; 0/3 doors resolve; 6.10 m | `sidewalk:3` / 26.01 m / 6.10 m | 3 | 0 |

All 8 chunks therefore resolve, with no empty chunk. Surface ids are abbreviated; the full ids
are `hk026:surface:sheung_wan:<chunk>:sidewalk:<n>`, owned by `hk026:street:sheung_wan:*`.
Party wall: `service_podium_b` east ↔ `market_edge_podium` west, **71.00 m**, declared both ways.

### 0.3 Before / after metrics (recomputed, not restated)

| metric | before | after | method |
|---|---:|---:|---|
| eligible frontage | 0.00 m (no records) | **277.23 m** | sum `frontage.run_m` |
| served frontage | 0.00 m / 0 % | **277.23 m / 100.0 %** | runs with ≥1 resolving socket |
| fallback share | **100 %** | **0.0 %** | run on a non-ledger surface |
| longest blank run | 96.0 m (v0.2.5 fixture) | **12.00 m** | max gap between sockets |
| frontage doors | 0 resolving | **28** | sockets ≤ 12 m from a sidewalk |
| legacy doors | 0/37 resolve | 8 street, 26 set-back, 3 internal | `entrances[].surface_status` |
| party walls | 0 pairs | **1 pair / 71.00 m** | reciprocal shared edges |
| build-to max | no line | **8.59 m** | sampled edge-to-sidewalk minimum |
| playable level changes | 0 | **1** | +6.0 m gallery stair |
| distinct silhouettes | 4 | **9** | 4 recipe ids + 5 kept lot archetypes |

`verify.py` prints the same numbers as `[w2-before]` / `[w2-after]` and fails if any metric is
restated rather than recomputed: **860 checks, 0 failed**.

### 0.4 Data changes (dimensions and areas)

Only three authored footprints changed; no height changed and no new parcel was added:

| parcel | change | area before → after |
|---|---|---:|
| `service_podium_b` | south edge extended from z=56 to z=29 (27 m) onto the R4 sidewalk; existing W0 threshold:2 now touches the wall | 2 016 → **3 150 m²** (+1 134) |
| `market_edge_podium` | south edge extended from z=44 to z=29 (15 m) and west to x=-178, closing the 10 m gap to `service_podium_b`; existing threshold:3 touches the wall | 1 792 → **2 982 m²** (+1 190) |
| `waterfront_bay` | 7 m × 12.4 m east wing onto the R1-side sidewalk; no threshold reference needed | 2 176 → **2 264.37 m²** (+88.37) |

The 10 m × 71 m gap is registered as `interior_fill` (`rear_infill_wing`, `mid_rise_infill`,
710 m²) attached to `market_edge_podium`, creating the 71 m party wall. Total footprint increase
**+2 412.37 m²**; parcel count stays **11** so the compiler's pinned 39-parcel district count is
unchanged. The frontage sockets are additive; the 37 W3 entrances are preserved with a
`surface_resolution` block.

### 0.5 Evidence and gate

- Plan: [`frontage_plan.svg`](../../../../../../captures/v027/w2-d1-sheung-wan/frontage_plan.svg)
  (8 chunk panels, ledger streets, frontage runs, sockets, party walls, build-to leaders).
- Sections: [`frontage_section.svg`](../../../../../../captures/v027/w2-d1-sheung-wan/frontage_section.svg)
  (support 0.10 m, wall at build-to, 2.0–2.4 m door void, 6 m gallery line).
- Verify log: [`verify.txt`](../../../../../../captures/v027/w2-d1-sheung-wan/verify.txt).
- Minimal gate: `tools/validate_plan_v0217.py` → `result: OK`; `tools/export_plan_v0217_svg.py
  --check` → `plan vectors OK (11 files, byte-identical)`; `verify.py` → `860 checks, 0 failed`.
  No `gate_release`, tag or version bump.

### 0.6 Blockers the city generator must know

1. **Partial runs are intentional.** Only the `frontage.run_interval_m` is street-facing; the rest
   of the polygon edge is rear/interior (`frontage.interior_m2`). Do not extrude public detail over
   the full edge. Examples: `west_terrace` 8.52 m of 56 m, `waterfront_bay` 9.09 m, `north_market_row`
   26.01 m of 66 m. The frozen ledger has no sidewalk along the remainder; W0 must extend sidewalks
   if fuller frontage is wanted, not the generator.
2. **Legacy W3 doors are mostly forecourt doors.** 26/37 `entrances[]` are > 12 m from a sidewalk
   (`surface_status: set_back`). Use `frontage.sockets` as the 28 street openings; do not emit legacy
   entrances as street doors. Their `surface_id` now points at a real ledger surface, with the
   distance recorded.
3. **Only 2 ledger thresholds are authoritative.** `threshold:2` (service_podium_b) and
   `threshold:3` (market_edge) touch their walls. The other W0 thresholds are 0.6–27 m off the
   authored walls; they were not moved (out of district scope). Trust
   `frontage.sockets[].threshold_surface_id` only when non-null.
4. **Residual overlays.** The three re-cut wings and the 710 m² infill wing sit over
   `residual_terrain` owned by the residual owner. A1 allows building footprints to replace only
   residual terrain; the generator must clip residual under these footprints before meshing.
5. **Compiler digest canary.** `district_plan.rs:8468` pins `BASELINE_DIGEST =
   "d7bfce570a788960"` for the compiled world fixture. Any district data change alters that digest;
   the compiler owner must re-baseline it when this branch lands. No Rust file was edited here.
6. **District frontage is not consumed yet.** `district_plan.rs` parses the document and ignores
   the additive `frontage` block (serde default). The W1 consumer must read `frontage` before the
   city-wide generator can emit these walls.

## 1. Reference protocol (v0.2.6 W3, historical)


| stage | file | sha256 | visible fact | inference | design / test | pose |
|---|---|---|---|---|---|---|
| kickoff | `target_look/targetlook1.tiff` | `dd2b765c…34424` | patchwork stall roofs at two tilts; lantern strings at more than one height; the clearest floor slot runs diagonally between bays | overhead layers must be staggered in plan, or the aisle disappears from above | offset awning 3.0 / lanterns 4.5 / gallery soffit 5.35 by ≥1.5 m in plan; test a 6 m × 20 m slot from +6 m | `--cam-pos -256,7.8,-84 --cam-yaw -2.8633 --cam-pitch -0.42` |
| handoff | `target_look/targetlook1.tiff` | `dd2b765c…34424` | central mast and cable bundle converge above the aisle; gallery edges stay below the lantern field; wet paving is the brightest surface | keep the gallery edge below the lanterns and let paving carry light | gallery top 6.0 m, soffit 5.35 m; lanterns 4.5 m; no new shader | `--cam-pos -260,7.8,-70 --cam-yaw -2.72 --cam-pitch -0.36` |
| mood | `target_look/city_plan.png` | `f95c4e7e…c9b57` | fine irregular block grain inside a coarse arterial ring | two parcel scales and wedges at the ring, not a repeated rectangle | 576 m² and 1 344 m² bays plus five-sided wedges; SVG remains the only authority | `--cam-pos -244,1.8,-70 --cam-yaw -1.57 --cam-pitch 0` |

`city_plan.png` was not traced, digitised or redistributed. Full log and the five GPU commands: [`captures/v026/sheung_wan/REFERENCE_LOG.md`](../../../../../../captures/v026/sheung_wan/REFERENCE_LOG.md), [`poses.json`](../../../../../../captures/v026/sheung_wan/poses.json).

## 2. Footprint and per-chunk detailing

8/8 owned chunks select a frozen W3 recipe and one frontage condition. Chunk `-2,-1` stays **retained** (Des Voeux seam): no new mass or deck, existing covered frontage recorded and only dressed.

| chunk | disposition | recipe | frontage | parcels | notes |
|---|---|---|---|---|---|
| `-3,-2` | reworked | `perforated_megablock` | `service` | `waterfront_row` | R1 warehouse wedge; service yard behind the footway |
| `-2,-2` | reworked | `stepped_terrace` | `arcade` | `waterfront_bay` | low waterfront bay on R1 |
| `-3,-1` | reworked | `recessed_service_base` | `service` | `market_bay_north`, `west_service_row` | market north bay on P2; narrow service row on R4 |
| `-2,-1` | retained | `stepped_terrace` | `arcade` | `market_bay_west`, `market_bay_north` (retained frontage) | Des Voeux seam clear; contract parcels unchanged, `new_massing: false` |
| `-3,0` | reworked | `stepped_terrace` | `service` | `service_podium_a`, `west_terrace` | +6 m podium gallery and a stepped back-street terrace |
| `-2,0` | reworked | `perforated_megablock` | `service` | `service_podium_a`, `service_podium_b`, `market_edge_podium` | two service podiums + 8 m delivery alley; low market-walk edge |
| `-3,1` | reworked | `crescent_podium` | `arcade` | `north_landmark_podium` | round crown ends the short R3/R4 sightline |
| `-2,1` | reworked | `stepped_terrace` | `arcade` | `north_market_row` | quieter north market row on R3 |

### Parcel detail

| parcel | chunk | recipe | frontage | area m² | levels m | sockets | reserved voids |
|---|---|---|---|---:|---|---:|---:|
| `market_bay_west` | -2,-1 | `recessed_service_base` | `arcade` | 576 | 0.1 / 3.0 / 4.5 | 6 | 2 |
| `market_bay_north` | -3,-1 / -2,-1 | `stepped_terrace` | `arcade` | 1 344 | 0.1 / 3.0 / 7.0 | 8 | 2 |
| `service_podium_a` | -3,0 / -2,0 | `stepped_terrace` | `service` | 2 016 | 0.1 / 6.0 / 12.0 / 18.0 | 3 | 2 |
| `service_podium_b` | -2,0 | `perforated_megablock` | `service` | 2 016 | 0.1 / 6.0 / 26.0 | 3 | 2 |
| `market_edge_podium` | -2,0 | `recessed_service_base` | `arcade` | 1 792 | 0.1 / 9.0 | 4 | 1 |
| `waterfront_row` | -3,-2 | `perforated_megablock` | `service` | 2 098 | 0.1 / 21.0 | 2 | 1 |
| `waterfront_bay` | -2,-2 | `stepped_terrace` | `arcade` | 2 176 | 0.1 / 5.0 / 10.0 | 2 | 1 |
| `west_service_row` | -3,-1 | `recessed_service_base` | `service` | 1 744 | 0.1 / 12.0 | 2 | 1 |
| `west_terrace` | -3,0 | `stepped_terrace` | `arcade` | 2 160 | 0.1 / 6.0 / 16.0 | 2 | 1 |
| `north_landmark_podium` | -3,1 | `crescent_podium` | `arcade` | 3 248 | 0.1 / 7.0 / 34.0 | 2 | 1 |
| `north_market_row` | -2,1 | `stepped_terrace` | `arcade` | 2 636 | 0.1 / 6.0 / 12.0 | 3 | 1 |

Every parcel records its entrance sockets (world XYZ, facing yaw, surface, clear width), a grade block (datum, levels, crossfall) and reserved voids. Fit notes are in `district.json#parcels[].fit_note`; if a recipe did not fit, the narrower type was used rather than narrowing a path:

- `market_bay_west` 16 m deep after setback → single narrow `recessed_service_base` bay; 6 m aisle and P2 untouched.
- `west_service_row` 18 m deep → 16 m single service bay; R4 footway untouched.
- `waterfront_row` 64 m × 40 m wedge → one 40 × 26 m megablock bay plus a service yard.

## 3. Market brief

| requirement | how it is met |
|---|---|
| compact irregular bays off R2 | `market_bay_west` (576 m², 16 m deep) and `market_bay_north` (1 344 m²) sit 15–30 m off R2/P2; five-sided wedges at R1/R3 |
| skewed links only between service podiums | one +6.0 m skewed door-to-door link from `service_podium_a` `[-228,6.0,78]` to `service_podium_b` `[-220,6.0,66]` across the 8 m alley; no other skewed link |
| quieter delivery alley | 8.0 m alley x[-228,-220] z[56,104], 4.6 m clear, service-only doors/sockets and restrained lamps |
| P2 is the pedestrian circuit | P2 3.6 m clear kept; the court and both bay clusters connect at S1/S3/S4/S10; no new public lane is authored |
| curved Des Voeux seam clear | chunk `-2,-1` retained, no parcel or deck added inside it; R2 port geometry untouched |
| shops on inside corners | west bay court corner, north bay court corner, market-walk shops and the crescent podium arcade |
| landmarks ending short sightlines | `north_landmark_podium` crown ends the R3/R4 view; market mast at the aisle end |
| service doors on return streets | R4 service recesses, delivery-alley sockets, market-walk north service socket |
| public paths never shrunk | P2 3.6 m, R2 20 m, R4 9 m, aisle 6.0 m, alley 8.0 m — recorded as reserved voids and in `verify.py` |

## 4. Profile, gallery and three-layer aisle

| from | y m | to | y m | via | mode | run m | grade % | limit % | width m |
|---|---|---|---:|---|---|---:|---:|---:|---:|
| ground | 0.1 | terrace | 6.0 | gallery stair at the P2 west landing | stair | 24.76 | 23.83 | 60 | 2.4 |
| terrace | 6.0 | ground | 0.1 | gallery return stair into the market court | stair | 16.00 | 36.88 | 60 | 2.4 |

Gallery deck x[-262,-250] z[-120,-64], top +6.00 m, thickness 0.65 m, soffit +5.35 m. Aisle `hk026:aisle:sheung_wan:market`, 6.0 m wide, three layers: awning 3.00 m, lantern string 4.50 m, gallery soffit 5.35 m, staggered in plan. Section drawing: [`aisle_section.svg`](../../../../../../captures/v026/sheung_wan/aisle_section.svg).

## 5. Neighbour ports and F2 countersignature

Port geometry was not touched. Only `status`, `signed_by` (same order as `ports.json` revision 2) and the frozen `signed_at` changed in `district.json#ports[]`.

| port | mode / level | pos XYZ | yaw ° | grade % | clear width m | status | signed_by | signed_at |
|---|---|---|---|---|---|---:|---|---|---|
| `hk026:port:sw-central:road` | road / ground | [-128.0, 0.1, -12.0] | -7.125 | 0.0 | 20.0 | `signed` | `[sheung_wan, central]` | `2026-12-16` |
| `hk026:port:sheung-wan-mid-levels:road` | road / terrace | [-256.2258, 2.5673, 256.0] | 143.5691 | 3.1853 | 9.0 | `signed` | `[sheung_wan, mid_levels]` | `2026-12-16` |

Both-side crossing tests are unchanged and still pass (0.0000 m position delta, 0.0000 m along-border offset, symmetric). `verify.py` now asserts the copy equals `ports.json` for `status`, `signed_by`, `signed_at`, `pos`, `tangent`, `yaw_deg`, `grade_pct` and `clear_width_m` (13 signature checks). No port change request is filed: every port is served without averaging or moving.

## 6. Route replay

11 stations, 205.8 m: tram frontage → market court → 6 m aisle → north inside-corner shops → P2 west landing → 24.76 m stair → **+6 m viewing gallery (S7)** → gallery landing → 16 m return stair into the court → P2 end → tram frontage. Full table: [`ROUTE.md`](../../../../../../captures/v026/sheung_wan/ROUTE.md). Vector replay passes; engine replay is environment-skipped.

## 7. Measured baseline before/after

| metric | before (measured) | after (proposed) | method |
|---|---:|---:|---|
| longest blank eligible frontage (m) | 96.0 | 12.3 | before = max measured blank; after = designed blank ceiling on reworked parcels (W3 service wall 12.3 m). Retained `-2,-1` seam excluded from the after claim |
| frontage served by doors or active uses (%) | 19.92 | 28.39 | after = retained measured covered frontage of lots not replaced + each parcel's designed active frontage, over the measured 6 952 m buildable frontage; recomputed by `verify.py` |
| playable level changes | 0 | 1 | one +6.0 m gallery level (two stairs are the access, not extra levels) |
| distinct silhouettes | 5 | 9 | 5 kept lot archetypes + 4 frozen recipe silhouettes; recomputed by `verify.py` |
| public dead ends | 1 | 0 | no new stub lane; every parcel fronts R1/R2/R3/R4/P2 or the market walk |

"Before" is the v0.2.5 as-built fixture. "After" is a design proposal, not a survey measurement.

## 8. Cost against the pilot

Pilot ceilings: 64 high-batch submissions world-wide, 1 500 HLOD triangles per parcel (`captures/v026/w3-kit/REFERENCE_LOG.md`). Per-recipe pilot census: crescent 852 tris / 24 HLOD / 5 batches; stepped 936 / 48 / 5; perforated 996 / 36 / 5; recessed 552 / 24 / 5.

| chunk | parcels in load | high tris | HLOD tris (max) | batches (unmerged) |
|---|---|---:|---:|---:|
| `-3,-2` | `waterfront_row` | 996 | 36 | 5 |
| `-2,-2` | `market_bay_west`, `waterfront_bay` | 1 488 | 48 | 10 |
| `-3,-1` | `market_bay_north`, `west_service_row` | 1 488 | 48 | 10 |
| `-2,-1` | retained frontage only | 0 new | 0 | 0 |
| `-3,0` | `service_podium_a`, `west_terrace` | 1 872 | 48 | 10 |
| `-2,0` | `service_podium_a`, `service_podium_b`, `market_edge_podium` | 2 484 | 48 | 15 |
| `-3,1` | `north_landmark_podium` | 852 | 24 | 5 |
| `-2,1` | `north_market_row` | 936 | 48 | 5 |
| **district** | 11 parcels, 4 recipes | **9 180** | **≤48 per parcel** | **≤12 merged by atlas tile** |

The whole district stays under the 64-submission budget after the kit's material merge (pilot: 4 parcels → 9 batches), and every parcel is far below the 1 500-triangle HLOD ceiling. The pilot kit's 3 336 high triangles cover 4 parcels; this district's 9 180 cover 11 parcels at the same per-parcel ceiling. No mesh, texture or shader is emitted by this district data.

## 9. Precision capture set

| # | file | status | proves |
|---:|---|---|---|
| 1 | `01_high_angle_market.png` | **environment-skipped** | high-angle market/aisle with three overhead layers |
| 2 | `02_street_eye_level.png` | **environment-skipped** | pedestrian eye height down the market |
| 3 | `03_street_reverse.png` | **environment-skipped** | the same street in reverse |
| 4 | `04_signs_on.png` | **environment-skipped** | signs on |
| 5 | `05_sign_emission_off.png` | **environment-skipped** | emission channel isolated; no sign-emission disable switch exists at `5d4e42f` |
| 6 | `06_gallery_north.png` | **environment-skipped** | gallery rail, soffit and aisle edge |

Commands and poses are in [`poses.json`](../../../../../../captures/v026/sheung_wan/poses.json). Nothing in this table was rendered on this host.

CPU vector evidence: [`overlay.svg`](overlay.svg) / [`overlay.png`](overlay.png), [`route_capture.svg`](route_capture.svg) / [`route_capture.png`](route_capture.png), [`detailed_plan.svg`](../../../../../../captures/v026/sheung_wan/detailed_plan.svg), [`aisle_section.svg`](../../../../../../captures/v026/sheung_wan/aisle_section.svg), [`REFERENCE_LOG.md`](../../../../../../captures/v026/sheung_wan/REFERENCE_LOG.md).

## 10. Verification

```
python3 assets/maps/hk_downtown/plan_v0217/districts/sheung_wan/verify.py
sheung_wan: 270 checks, 0 failed
```

Baseline contract gate was **81 checks**. Detailing adds 6 parcels (72 parcel checks) and 117 detailing/signature checks, including 13 that compare the district port copy with `ports.json` revision 2. `district.json#validation.checks = 270`.

## 11. Open items

- No W0 port change request: both signed ports are served.
- W4 dependency: a true "sign emission off" frame needs a `--no-sign-emission` switch; this revision only has `--debug-view emission`.
- W1/W4 integration still owns emitted geometry, tenancy dressing and real-GPU captures; this lane supplies data, tests and poses only.
