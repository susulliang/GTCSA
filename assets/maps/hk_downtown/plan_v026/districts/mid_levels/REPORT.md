# Mid-Levels (D5) — v0.2.6 Wave 2 lane P9 contract-gate submission

- Branch: `v026/w2-districts`, base freeze commit `5401be0db8f42f17f9483bd250e050bacfb51c34` (branch `origin/v026/w2-w0`)
- Directory: `assets/maps/hk_downtown/plan_v026/districts/mid_levels/`
- Gate: contract only. Detailing, materials and surveyed measurements wait for the playable gate.
- Environment: no `/dev/dri`, no `vulkaninfo`, no GPU/Vulkan in this sandbox. Every capture here is a CPU vector greybox; no frame was rendered by the engine.

## 1. Reference log

| field | value |
|---|---|
| filename | `target_look/targetlook4.tiff` |
| sha256 | `08f4a5f1d62830c0bb9c6ed0d0248bb8f6d34b535f33337fbc2bd2b2f9e3c06d` |
| provenance | `team_supplied_district_look` |
| authoritative plan | no |
| visible fact | A diagonal overhead route crosses the frame from upper left; a round crown/billboard closes the right side; cables and fans hang against a low sun in a gap between towers. |
| inference | A round silhouette terminating the diagonal is the district landmark; the two street levels must read from below as a stepped base, not as one tall wall. |
| resulting design / test | Put the round crown at the east end of the upper terrace walk, cut a sunken 0.1 m loading lane into the 6.0 m terrace, and test an uphill entrance and a different-elevation exit plus the reverse low-angle view from the lower service lane. |
| camera pose | pos `[32.00, 1.70, 300.00]`, yaw `-1.22` rad, pitch `0.15` rad, fov `70.0`° |
| camera note | Proposed lower reverse view; unshot, no GPU/Vulkan. |
| reverse pose | pos `[-39.00, 6.00, 330.00]`, yaw `1.13` rad, pitch `-0.05` rad |

Reproduce the pose on a GPU host:

```
cargo run --release -p GTCSA -- --cam-pos 32.0,1.7,300.0 --cam-yaw -1.22 --cam-pitch 0.15 --screenshot mid_levels_ref.png
```

`target_look/city_plan.png` is a third-party Night City mood reference only. It was not traced and no boundary, coordinate, port or grade here comes from it. No image bytes are copied into this submission.

## 2. Footprint overlay

- Owned footprint (half-open): x[-384,384) × z[256,384) plus x[-384,896) × z[384,512)
- Frozen chunk count: **16** — matches `spines.json` district `hk026:district:mid_levels` (16 chunks) and the committed graph.
- **Footprint reading.** The lane brief lists the upper band as `x[384,896) × z[384,512)`; the frozen `spines.json` district declares envelopes `x[-384,384) × z[256,384)` and `x[-384,896) × z[384,512)`. This submission follows the frozen graph, because the four D5 parcels at z 400-472 / x 144-352 sit inside it and leg C (the D4 border) is `x[384,896)` under either reading. The difference is recorded here instead of being silently reconciled; W0 should settle the brief text in the next revision.

| chunk | coord | disposition | reason |
|---|---|---|---|
| `hk026:chunk:-3,2` | -3,2 | `reworked` | Mid-Levels block rebuilt against the proposed terrace, R4/R5 approaches and signed border ports. |
| `hk026:chunk:-2,2` | -2,2 | `reworked` | Mid-Levels block rebuilt against the proposed terrace, R4/R5 approaches and signed border ports. |
| `hk026:chunk:-1,2` | -1,2 | `public_open_space` | Mid-Levels terrace reserve with zero as-built lanes and 16,384 m2 eligible land; deliberately kept open, no through-street. |
| `hk026:chunk:0,2` | 0,2 | `public_open_space` | Mid-Levels terrace reserve with zero as-built lanes and 16,384 m2 eligible land; deliberately kept open, no through-street. |
| `hk026:chunk:1,2` | 1,2 | `reworked` | Mid-Levels block rebuilt against the proposed terrace, R4/R5 approaches and signed border ports. |
| `hk026:chunk:2,2` | 2,2 | `reworked` | Mid-Levels block rebuilt against the proposed terrace, R4/R5 approaches and signed border ports. |
| `hk026:chunk:-3,3` | -3,3 | `reworked` | Mid-Levels block rebuilt against the proposed terrace, R4/R5 approaches and signed border ports. |
| `hk026:chunk:-2,3` | -2,3 | `reworked` | Mid-Levels block rebuilt against the proposed terrace, R4/R5 approaches and signed border ports. |
| `hk026:chunk:-1,3` | -1,3 | `public_open_space` | Mid-Levels terrace reserve with zero as-built lanes and 16,384 m2 eligible land; deliberately kept open, no through-street. |
| `hk026:chunk:0,3` | 0,3 | `public_open_space` | Mid-Levels terrace reserve with zero as-built lanes and 16,384 m2 eligible land; deliberately kept open, no through-street. |
| `hk026:chunk:1,3` | 1,3 | `reworked` | Mid-Levels block rebuilt against the proposed terrace, R4/R5 approaches and signed border ports. |
| `hk026:chunk:2,3` | 2,3 | `reworked` | Mid-Levels block rebuilt against the proposed terrace, R4/R5 approaches and signed border ports. |
| `hk026:chunk:3,3` | 3,3 | `reworked` | Mid-Levels block rebuilt against the proposed terrace, R4/R5 approaches and signed border ports. |
| `hk026:chunk:4,3` | 4,3 | `reworked` | Mid-Levels block rebuilt against the proposed terrace, R4/R5 approaches and signed border ports. |
| `hk026:chunk:5,3` | 5,3 | `reworked` | Mid-Levels block rebuilt against the proposed terrace, R4/R5 approaches and signed border ports. |
| `hk026:chunk:6,3` | 6,3 | `reworked` | Mid-Levels block rebuilt against the proposed terrace, R4/R5 approaches and signed border ports. |

Overlay: [overlay.svg](overlay.svg) · [overlay.png](overlay.png)

## 3. Block plan

4 parcels, 1 open space, 8 exclusions. Every parcel is checked against the ground corridor (carriageway half width + 3 m walk for road/tram, + 1 m for walk/stair) and against every other parcel.

| parcel | use | polygon XZ | area m² | levels m | silhouette | frontage | doors |
|---|---|---|---|---|---|---|---|
| `two_level_podium` | two_level_podium | [[144, 296], [224, 296], [224, 368], [144, 368]] | 5760 | [0.1, 6.0] | `stepped_two_level_podium` | `terrace_walk`, `sunken_service_lane` | 2 |
| `terrace_block_west` | terrace_residential | [[144, 404], [232, 404], [232, 472], [144, 472]] | 5984 | [6.0] | `terraced_slab` | `terrace_walk` | 5 |
| `terrace_block_east` | terrace_residential | [[272, 400], [352, 400], [352, 472], [272, 472]] | 5760 | [6.0] | `terraced_slab` | `terrace_walk` | 4 |
| `terrace_block_east_arm` | terrace_residential | [[800, 420], [880, 420], [880, 492], [800, 492]] | 5760 | [6.0] | `terraced_slab` | `R5` | 4 |

Parcel reasons:

- `two_level_podium` — One building with two street levels: lower loading door at 0.1 m on the sunken lane, uphill public entrance at 6.0 m on the terrace walk; stepped foundation between.
- `terrace_block_west` — Terrace residential block north of the two-level podium; stepped foundation follows the 6.0 m terrace.
- `terrace_block_east` — East terrace block; its west face frames the upper walk to the round crown.
- `terrace_block_east_arm` — East-arm terrace block beside the R5 descent; proves the L-shaped arm is buildable without touching the R5 grade.

Open space:

- `terrace_park` — [[-128, 332], [128, 332], [128, 384], [-128, 384]], 13312 m² at 6.0 m. Upper terrace park on the 6.0 m terrace east of the P3 landing; z=332 is the retaining step P3 climbs and z=384 is the upper wall line.

Exclusions:

| kind | ref | reason |
|---|---|---|
| `chunk` | `hk026:chunk:-1,2` | Mid-Levels terrace reserve with zero as-built lanes; deliberately kept open, no through street. |
| `chunk` | `hk026:chunk:0,2` | Mid-Levels terrace reserve with zero as-built lanes; deliberately kept open, no through street. |
| `chunk` | `hk026:chunk:-1,3` | Mid-Levels terrace reserve with zero as-built lanes; deliberately kept open, no through street. |
| `chunk` | `hk026:chunk:0,3` | Mid-Levels terrace reserve with zero as-built lanes; deliberately kept open, no through street. |
| `swept_corridor` | `hk026:edge:R4` | West ascent reservation: 9 m carriageway plus 3 m walk each side. |
| `swept_corridor` | `hk026:edge:R5` | East ascent reservation: 9 m carriageway plus 3 m walk each side. |
| `swept_corridor` | `hk026:edge:P3` | P3 pedestrian stair reservation: 2.4 m clear width. |
| `structure` | `hk026:structure:ml_terrace_foundation` | Stepped foundation reserve top 6.0 m / bottom -8.0 m; W1 owns the actual terraces. |

## 4. Profile

- Route: `d5_two_level_grade`
- Surfaces: `hk026:surface:P3`, `hk026:proposed_surface:terrace_walk`, `hk026:proposed_surface:sunken_service_lane`
- R4 gives the vehicle ascent to the terrace at max 6.0 m; R5 gives the east return. P3 is the pedestrian grade proof (156.2 m at 5.52 %) and lands at (-39,326) at 6.0 m. The sunken loading lane descends 5.9 m over 72 m (8.19 %, inside the 12 % road limit).

| from | y m | to | y m | via | mode | run m | avg grade % | max grade % | limit % | width m | source |
|---|---|---|---|---|---|---|---|---|---|---|---|
| ground | 0.1 | terrace | 6.0 | P3 stair, 156.2 m, average 3.78 % at max 5.52 % | `stair` | 156.16 | 3.78 | 5.52 | 60 | 2.40 | graph |
| terrace | 6.0 | ground | 0.1 | sunken loading lane cut east of the two-level podium, 72 m at 8.19 % | `road` | 72.00 | 8.19 | 8.19 | 12 | 6.00 | proposed |

## 5. Neighbour ports

### `hk026:port:central-mid-levels:walk-alternate`

| field | value |
|---|---|
| pair_id | `hk026:pair:central-mid-levels` |
| edge_id | `hk026:edge:walk_central_ml_east_ramp` |
| mode / level | `ramp` / `terrace` |
| station_m | 20.2353 |
| pos (XYZ) | [83.08, 2.21, 256.00] |
| tangent | [0.151237, 0.103730, 0.983040] |
| yaw_deg | 81.2538 |
| grade_pct | 10.4292 (limit 15) |
| clear_width_m | 2.4 (min 2.4) |
| surface_id / kind | `hk026:surface:walk_central_ml_east_ramp` / `ramp` |
| owner → affected | `central` → `mid_levels` |
| status / signed_by | `proposed` / `null` |
| replaced_by | `null` |
| crossing_test_id | `HK026-PORT-CENTRAL_MID_LEVELS-WALK_ALTERNATE` |

Both-side crossing test — march the frozen edge 12 m either side of the port station at 0.05 m, interpolate the border-plane crossing, compare with the signed sample, then repeat reversed:

- **owner → neighbour**: from `[81.2522, 0.9589, 244.1395]` (central) at yaw 81.2538° over 24.00 m to `[84.7837, 3.4619, 267.8774]` (mid_levels). Crossing at station 0.0000 m from the signed station, position delta 0.0000 m, along-border offset 0.0000 m, surface `hk026:surface:walk_central_ml_east_ramp`, level `terrace`, grade 10.4292 %, rise 2.503 m vs 2.503 m, clear width 2.40 m → **PASS**
- **neighbour → owner**: from `[84.7837, 3.4619, 267.8774]` (mid_levels) at yaw -98.7462° over 24.00 m to `[81.2522, 0.9589, 244.1395]` (central). Crossing at station 0.0000 m from the signed station, position delta 0.0000 m, along-border offset 0.0000 m, surface `hk026:surface:walk_central_ml_east_ramp`, level `terrace`, grade 10.4292 %, rise -2.503 m vs -2.503 m, clear width 2.40 m → **PASS**

Verdict: **pass**, symmetric (yaw reversed within 1e-6°): **True**. Resample of the frozen edge reproduces the signed sample: pos Δ 0.000028 m, yaw Δ 0.000038°, grade Δ 0.000000 % — inside the 0.25 m / 0.05 m / 0.05 % tolerances.

### `hk026:port:wan-chai-mid-levels:walk-primary`

| field | value |
|---|---|
| pair_id | `hk026:pair:wan-chai-mid-levels` |
| edge_id | `hk026:edge:walk_wc_ml_west_stair` |
| mode / level | `stair` / `terrace` |
| station_m | 22.3035 |
| pos (XYZ) | [675.67, 2.70, 384.00] |
| tangent | [0.163294, 0.115731, 0.979766] |
| yaw_deg | 80.5377 |
| grade_pct | 11.6513 (limit 60) |
| clear_width_m | 2.4 (min 1.5) |
| surface_id / kind | `hk026:surface:walk_wc_ml_west_stair` / `stair` |
| owner → affected | `wan_chai` → `mid_levels` |
| status / signed_by | `proposed` / `null` |
| replaced_by | `null` |
| crossing_test_id | `HK026-PORT-WAN_CHAI_MID_LEVELS-WALK_PRIMARY` |

Both-side crossing test — march the frozen edge 12 m either side of the port station at 0.05 m, interpolate the border-plane crossing, compare with the signed sample, then repeat reversed:

- **owner → neighbour**: from `[673.6939, 1.3005, 372.1633]` (wan_chai) at yaw 80.5377° over 24.00 m to `[677.5164, 4.0969, 395.8565]` (mid_levels). Crossing at station 0.0000 m from the signed station, position delta 0.0001 m, along-border offset 0.0000 m, surface `hk026:surface:walk_wc_ml_west_stair`, level `terrace`, grade 11.6513 %, rise 2.796 m vs 2.796 m, clear width 2.40 m → **PASS**
- **neighbour → owner**: from `[677.5164, 4.0969, 395.8565]` (mid_levels) at yaw -99.4623° over 24.00 m to `[673.6939, 1.3005, 372.1633]` (wan_chai). Crossing at station 0.0000 m from the signed station, position delta 0.0001 m, along-border offset 0.0000 m, surface `hk026:surface:walk_wc_ml_west_stair`, level `terrace`, grade 11.6513 %, rise -2.796 m vs -2.796 m, clear width 2.40 m → **PASS**

Verdict: **pass**, symmetric (yaw reversed within 1e-6°): **True**. Resample of the frozen edge reproduces the signed sample: pos Δ 0.000056 m, yaw Δ 0.000022°, grade Δ 0.000000 % — inside the 0.25 m / 0.05 m / 0.05 % tolerances.

## 6. Greybox route capture

Mode `mixed`, 9 stations, 904 m total. Captures: [route_capture.svg](route_capture.svg) · [route_capture.png](route_capture.png) · [route_capture.json](route_capture.json).

| # | XZ | station m | level m | leg | camera `--cam-pos` | `--cam-yaw` |
|---|---|---|---|---|---|---|
| S0 | [32, 224] | 0.0 | 0.10 | `start` | `[32, 1.8, 224]` | `-0.3029` |
| S1 | [22, 256] | 33.5 | 1.95 | `walk:R3_approach` | `[22, 3.65, 256]` | `-0.7168` |
| S2 | [-39, 326] | 126.3 | 6.00 | `stair:P3` | `[-39, 7.7, 326]` | `1.5708` |
| S3 | [144, 326] | 309.3 | 6.00 | `walk:terrace_walk` | `[144, 7.7, 326]` | `0.761` |
| S4 | [184, 368] | 367.3 | 6.00 | `walk:terrace_walk` | `[184, 7.7, 368]` | `3.1416` |
| S5 | [184, 296] | 439.3 | 0.10 | `road:sunken_loading_lane` | `[184, 1.8, 296]` | `-1.4711` |
| S6 | [144, 300] | 479.5 | 0.10 | `walk` | `[144, 1.8, 300]` | `-1.511` |
| S7 | [-190, 320] | 814.1 | 6.00 | `walk` | `[-190, 7.7, 320]` | `-1.5708` |
| S8 | [-280, 320] | 904.1 | 6.00 | `walk` | `[-280, 7.7, 320]` | `-1.5708` |

R3 -> P3 -> terrace walk -> two-level podium upper entrance -> lower loading lane -> reverse to the two former dead-end tops. Drive R4 and R5 separately to prove the long grades.

The greybox was walked/driven as a CPU vector pass: station spacing, level per station and the traversal of every leg were checked against the frozen edges. It was not walked in the engine, because this sandbox has no GPU/Vulkan surface; every row above can be re-shot with the listed `--cam-pos` / `--cam-yaw` on a GPU host.

## 7. Measured baseline

| metric | before (measured) | after (proposed) | source |
|---|---|---|---|
| longest blank eligible frontage (m) | 128.0 | 36.0 | v024_world_fixture.json#frontage max(longest_blank_m) over the district chunks |
| frontage served by doors or active uses (%) | 20.49 | 50.0 | v024_world_fixture.json#frontage 100*sum(covered_frontage_m)/sum(buildable_frontage_m) over the district chunks |
| playable level changes | 1 | 2 | metamap.json nodes at y>=0.5 m excluding named flyovers |
| distinct silhouettes | 4 | 6 | building_lots.json archetypes over the district chunks plus the parcel silhouettes that replace covered lots |
| public dead ends | 2 | 0 | metamap.json lane nodes of degree 1 inside the district, map-edge stubs excluded |

## 8. District obligations

| requirement | how this block plan meets it |
|---|---|
| two street levels on one building | two_level_podium with a 0.1 m loading door and a 6.0 m uphill public entrance |
| lower loading door, uphill public entrance | lower door on the sunken lane at (184,296); upper door on the terrace walk at (184,368) |
| stepped foundations and retaining walls | stepped foundation from -8.0 to 6.0 m; west wall at z=256 and east wall at z=384; the missing x=384 z[256,384) leg is flagged for W1 |
| P3 links into an upper walk | P3 lands at (-39,326) at 6.0 m and the terrace walk continues east to the two-level podium |
| prove the L-shaped border | border audit covers leg A z=256 x[-384,384), leg B x=384 z[256,384) with a 5.9 m step and no port, and leg C z=384 x[384,896) with three ports |

## 9. Local verification

`python3 verify.py` recomputes the footprint, chunk count, parcel areas and clearances, the profile grades, both port samples with both-side crossing tests, and the route stations from the frozen `spines.json` / `ports.json`. Last run: **80 checks, PASS**.

## 10. Open items for W0 / W1

- **L-border leg B has no structure and no port.** `hk026:structure:ml_east_retaining_wall` covers only leg C (z=384, x[384,896)). The x=384, z[256,384) leg of the D5 border carries a 5.9 m step with no retaining wall record and no port record, so the terrace edge is currently unowned geometry. D5 does not author it; W1 should extend the retaining wall and W0 should record the leg.
- Leg A (z=256, x[-384,384)) carries the D1/D2/D3 approach ports; leg C (z=384, x[384,896)) carries the three wan-chai-mid-levels ports. Both are frozen W0 geometry and are not edited here.
- The reconciliation of the eight D-survey border proposals is filed once for all five districts in [w0_port_reconciliation.json](w0_port_reconciliation.json).

