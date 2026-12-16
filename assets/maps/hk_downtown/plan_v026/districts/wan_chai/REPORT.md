# Wan Chai (D4) — v0.2.6 Wave 2 lane P9 contract-gate submission

- Branch: `v026/w2-districts`, base freeze commit `5401be0db8f42f17f9483bd250e050bacfb51c34` (branch `origin/v026/w2-w0`)
- Directory: `assets/maps/hk_downtown/plan_v026/districts/wan_chai/`
- Gate: contract only. Detailing, materials and surveyed measurements wait for the playable gate.
- Environment: no `/dev/dri`, no `vulkaninfo`, no GPU/Vulkan in this sandbox. Every capture here is a CPU vector greybox; no frame was rendered by the engine.

## 1. Reference log

| field | value |
|---|---|
| filename | `target_look/targetlook3.tiff` |
| sha256 | `9c51ae4e3a9c566bd6c034cdd2cef79548e70c9505cf1bddf4fd8c7e22e9a198` |
| provenance | `team_supplied_district_look` |
| authoritative plan | no |
| visible fact | An ochre perforated megablock carries a large white 01; a neighbouring tower uses teal and green bracing; a sweeping ochre guideway crosses above a darker road with moving cars, and a long gap opens between the towers. |
| inference | One identifier per megablock plus a continuous guideway is enough to read the pair; the valley gap, not the tower height, separates the two silhouettes. |
| resulting design / test | Group two megablocks at the U1 east landing and the R3/R5 node, keep a 108 m open valley between them, use one 01-style identifier per block, and test that a car below stays on the asphalt while a pedestrian crosses the skewed +7 m link. |
| camera pose | pos `[430.00, 1.70, 150.00]`, yaw `2.43` rad, pitch `0.18` rad, fov `70.0`° |
| camera note | Proposed oblique guideway pose; unshot, no GPU/Vulkan. |
| reverse pose | pos `[610.00, 1.70, 300.00]`, yaw `0.6` rad, pitch `0.05` rad |

Reproduce the pose on a GPU host:

```
cargo run --release -p GTCSA -- --cam-pos 430.0,1.7,150.0 --cam-yaw 2.43 --cam-pitch 0.18 --screenshot wan_chai_ref.png
```

`target_look/city_plan.png` is a third-party Night City mood reference only. It was not traced and no boundary, coordinate, port or grade here comes from it. No image bytes are copied into this submission.

## 2. Footprint overlay

- Owned footprint (half-open): x[384,896) × z[-256,384)
- Frozen chunk count: **20** — matches `spines.json` district `hk026:district:wan_chai` (20 chunks) and the committed graph.

| chunk | coord | disposition | reason |
|---|---|---|---|
| `hk026:chunk:3,-2` | 3,-2 | `excluded` | As-built zero eligible land in building_lots.json (waterfront or infrastructure reservation); v0.2.6 adds no parcels here. |
| `hk026:chunk:4,-2` | 4,-2 | `excluded` | As-built zero eligible land in building_lots.json (waterfront or infrastructure reservation); v0.2.6 adds no parcels here. |
| `hk026:chunk:5,-2` | 5,-2 | `excluded` | As-built zero eligible land in building_lots.json (waterfront or infrastructure reservation); v0.2.6 adds no parcels here. |
| `hk026:chunk:6,-2` | 6,-2 | `excluded` | As-built zero eligible land in building_lots.json (waterfront or infrastructure reservation); v0.2.6 adds no parcels here. |
| `hk026:chunk:3,-1` | 3,-1 | `excluded` | As-built zero eligible land in building_lots.json (waterfront or infrastructure reservation); v0.2.6 adds no parcels here. |
| `hk026:chunk:4,-1` | 4,-1 | `excluded` | As-built zero eligible land in building_lots.json (waterfront or infrastructure reservation); v0.2.6 adds no parcels here. |
| `hk026:chunk:5,-1` | 5,-1 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:6,-1` | 6,-1 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:3,0` | 3,0 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:4,0` | 4,0 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:5,0` | 5,0 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:6,0` | 6,0 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:3,1` | 3,1 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:4,1` | 4,1 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:5,1` | 5,1 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:6,1` | 6,1 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:3,2` | 3,2 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:4,2` | 4,2 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:5,2` | 5,2 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:6,2` | 6,2 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |

Overlay: [overlay.svg](overlay.svg) · [overlay.png](overlay.png)

## 3. Block plan

5 parcels, 1 open space, 11 exclusions. Every parcel is checked against the ground corridor (carriageway half width + 3 m walk for road/tram, + 1 m for walk/stair) and against every other parcel.

| parcel | use | polygon XZ | area m² | levels m | silhouette | frontage | doors |
|---|---|---|---|---|---|---|---|
| `megablock_west` | megablock | [[416, 36], [486, 36], [486, 100], [416, 100]] | 4480 | [0.1, 14.0] | `perforated_brutalist_megablock` | `U1` | 4 |
| `megablock_east` | megablock | [[600, 80], [676, 80], [676, 160], [600, 160]] | 6080 | [0.1, 14.0] | `braced_megablock` | `R5` | 5 |
| `megablock_r3r5` | megablock | [[744, 130], [820, 130], [820, 174], [744, 174]] | 3344 | [0.1, 14.0] | `perforated_brutalist_megablock` | `R3`, `R5` | 4 |
| `workshop_west` | low_workshop | [[500, 146], [560, 146], [560, 170], [500, 170]] | 1440 | [0.1, 7.0] | `low_workshop` | `R3` | 3 |
| `workshop_east` | low_workshop | [[600, 164], [640, 164], [640, 196], [600, 196]] | 1280 | [0.1, 7.0] | `low_workshop` | `R5` | 2 |

Parcel reasons:

- `megablock_west` — Tall megablock at the U1 east approach; one 01-style identifier, perforated ochre panels, 11 m clear of U1.
- `megablock_east` — Second megablock at the R2/R5 transit node; teal bracing distinguishes it from the ochre block without changing height.
- `megablock_r3r5` — Third megablock at the R3/R5 node; its east face closes the long valley without bridging it.
- `workshop_west` — Low workshop on the valley edge; two floors, no identifier, so the megablock silhouettes stay distinct.
- `workshop_east` — Low workshop between the east megablock and R5; the skewed +7 m link lands on its roof-level door.

Open space:

- `long_valley` — [[496, 40], [600, 40], [600, 142], [496, 142]], 10608 m² at 0.1 m. Continuous valley floor between the west and east megablocks; U1 east ramp passes 10.5 m overhead at the west edge, so the valley stays one public surface and the long view is preserved.

Exclusions:

| kind | ref | reason |
|---|---|---|
| `chunk` | `hk026:chunk:3,-2` | As-built zero eligible land (waterfront reservation); no parcels added. |
| `chunk` | `hk026:chunk:4,-2` | As-built zero eligible land (waterfront reservation); no parcels added. |
| `chunk` | `hk026:chunk:5,-2` | As-built zero eligible land (waterfront reservation); no parcels added. |
| `chunk` | `hk026:chunk:6,-2` | As-built zero eligible land (waterfront reservation); no parcels added. |
| `chunk` | `hk026:chunk:3,-1` | As-built zero eligible land (waterfront reservation); no parcels added. |
| `chunk` | `hk026:chunk:4,-1` | As-built zero eligible land (waterfront reservation); no parcels added. |
| `swept_corridor` | `hk026:edge:R1` | Waterfront trunk reservation: 20 m carriageway plus 3 m walk each side. |
| `swept_corridor` | `hk026:edge:R2` | Tram arterial reservation: 20 m carriageway plus 3 m walk each side. |
| `swept_corridor` | `hk026:edge:R3` | Inner urban trunk reservation: 16 m carriageway plus 3 m walk each side. |
| `swept_corridor` | `hk026:edge:R5` | East ascent reservation: 9 m carriageway plus 3 m walk each side. |
| `swept_corridor` | `hk026:edge:U1` | W0 upper road reservation at +14.1 m. |

## 4. Profile

- Route: `d4_upper_approach`
- Surfaces: `hk026:surface:U1`, `hk026:surface:u1_ramp_east`
- U1 east approach descends on a curve to the 0.1 m datum at max 8.89 % (ramp limit 15 %). The skewed link over the valley service lane is a stair: 6.9 m rise over a 42 m run, 16.4 %, inside the 60 % stair limit, and it clears the 6.0 m lane below.

| from | y m | to | y m | via | mode | run m | avg grade % | max grade % | limit % | width m | source |
|---|---|---|---|---|---|---|---|---|---|---|---|
| upper | 14.1 | ground | 0.1 | u1_ramp_east, 157.5 m at max 8.89 % | `ramp` | 157.52 | 8.89 | 8.89 | 15 | 7.00 | graph |
| ground | 0.1 | terrace | 7.0 | skewed door-to-door stair over the valley service lane, 42 m run | `stair` | 42.00 | 16.40 | 16.40 | 60 | 2.40 | proposed |

## 5. Neighbour ports

### `hk026:port:admiralty-wan-chai:walk-primary`

| field | value |
|---|---|
| pair_id | `hk026:pair:admiralty-wan-chai` |
| edge_id | `hk026:edge:walk_admiralty_wc_queensway` |
| mode / level | `walk` / `ground` |
| station_m | 16.4924 |
| pos (XYZ) | [384.00, 0.10, 124.00] |
| tangent | [0.970143, 0.000000, 0.242536] |
| yaw_deg | 14.0362 |
| grade_pct | 0.0 (limit 8) |
| clear_width_m | 4.0 (min 2.4) |
| surface_id / kind | `hk026:surface:walk_admiralty_wc_queensway` / `ribbon` |
| owner → affected | `admiralty` → `wan_chai` |
| status / signed_by | `proposed` / `null` |
| replaced_by | `null` |
| crossing_test_id | `HK026-PORT-ADMIRALTY_WAN_CHAI-WALK_PRIMARY` |

Both-side crossing test — march the frozen edge 12 m either side of the port station at 0.05 m, interpolate the border-plane crossing, compare with the signed sample, then repeat reversed:

- **owner → neighbour**: from `[372.3583, 0.1, 121.0896]` (admiralty) at yaw 14.0362° over 24.00 m to `[395.6417, 0.1, 126.9104]` (wan_chai). Crossing at station 0.0000 m from the signed station, position delta 0.0000 m, along-border offset 0.0000 m, surface `hk026:surface:walk_admiralty_wc_queensway`, level `ground`, grade 0.0000 %, rise 0.000 m vs 0.000 m, clear width 4.00 m → **PASS**
- **neighbour → owner**: from `[395.6417, 0.1, 126.9104]` (wan_chai) at yaw -165.9638° over 24.00 m to `[372.3583, 0.1, 121.0896]` (admiralty). Crossing at station 0.0000 m from the signed station, position delta 0.0000 m, along-border offset 0.0000 m, surface `hk026:surface:walk_admiralty_wc_queensway`, level `ground`, grade 0.0000 %, rise 0.000 m vs -0.000 m, clear width 4.00 m → **PASS**

Verdict: **pass**, symmetric (yaw reversed within 1e-6°): **True**. Resample of the frozen edge reproduces the signed sample: pos Δ 0.000000 m, yaw Δ 0.000043°, grade Δ 0.000000 % — inside the 0.25 m / 0.05 m / 0.05 % tolerances.

### `hk026:port:wan-chai-mid-levels:road`

| field | value |
|---|---|
| pair_id | `hk026:pair:wan-chai-mid-levels` |
| edge_id | `hk026:edge:wc_ml_ramp` |
| mode / level | `ramp` / `terrace` |
| station_m | 34.8294 |
| pos (XYZ) | [700.44, 3.78, 384.00] |
| tangent | [-0.215666, 0.107833, 0.970495] |
| yaw_deg | 102.5288 |
| grade_pct | 10.8465 (limit 15) |
| clear_width_m | 9.0 (min 2.4) |
| surface_id / kind | `hk026:surface:wc_ml_ramp` / `ramp` |
| owner → affected | `wan_chai` → `mid_levels` |
| status / signed_by | `proposed` / `null` |
| replaced_by | `null` |
| crossing_test_id | `HK026-PORT-WAN_CHAI_MID_LEVELS-ROAD` |

Both-side crossing test — march the frozen edge 12 m either side of the port station at 0.05 m, interpolate the border-plane crossing, compare with the signed sample, then repeat reversed:

- **owner → neighbour**: from `[703.0476, 2.4762, 372.2858]` (wan_chai) at yaw 102.5288° over 24.00 m to `[697.8413, 5.0794, 395.7142]` (mid_levels). Crossing at station 0.0000 m from the signed station, position delta 0.0000 m, along-border offset 0.0000 m, surface `hk026:surface:wc_ml_ramp`, level `terrace`, grade 10.8465 %, rise 2.603 m vs 2.603 m, clear width 9.00 m → **PASS**
- **neighbour → owner**: from `[697.8413, 5.0794, 395.7142]` (mid_levels) at yaw -77.4712° over 24.00 m to `[703.0476, 2.4762, 372.2858]` (wan_chai). Crossing at station 0.0000 m from the signed station, position delta 0.0000 m, along-border offset 0.0000 m, surface `hk026:surface:wc_ml_ramp`, level `terrace`, grade 10.8465 %, rise -2.603 m vs -2.603 m, clear width 9.00 m → **PASS**

Verdict: **pass**, symmetric (yaw reversed within 1e-6°): **True**. Resample of the frozen edge reproduces the signed sample: pos Δ 0.000053 m, yaw Δ 0.000008°, grade Δ 0.000000 % — inside the 0.25 m / 0.05 m / 0.05 % tolerances.

## 6. Greybox route capture

Mode `mixed`, 10 stations, 600 m total. Captures: [route_capture.svg](route_capture.svg) · [route_capture.png](route_capture.png) · [route_capture.json](route_capture.json).

| # | XZ | station m | level m | leg | camera `--cam-pos` | `--cam-yaw` |
|---|---|---|---|---|---|---|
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

Drive U1 east approach down u1_ramp_east; walk the skewed link at +7 m over the valley lane; cross underneath at grade; continue to the wan-chai/mid-levels road port.

The greybox was walked/driven as a CPU vector pass: station spacing, level per station and the traversal of every leg were checked against the frozen edges. It was not walked in the engine, because this sandbox has no GPU/Vulkan surface; every row above can be re-shot with the listed `--cam-pos` / `--cam-yaw` on a GPU host.

## 7. Measured baseline

| metric | before (measured) | after (proposed) | source |
|---|---|---|---|
| longest blank eligible frontage (m) | 128.0 | 40.0 | v024_world_fixture.json#frontage max(longest_blank_m) over the district chunks |
| frontage served by doors or active uses (%) | 26.65 | 56.0 | v024_world_fixture.json#frontage 100*sum(covered_frontage_m)/sum(buildable_frontage_m) over the district chunks |
| playable level changes | 0 | 1 | metamap.json nodes at y>=0.5 m excluding named flyovers |
| distinct silhouettes | 5 | 8 | building_lots.json archetypes over the district chunks plus the parcel silhouettes that replace covered lots |
| public dead ends | 1 | 0 | metamap.json lane nodes of degree 1 inside the district, map-edge stubs excluded |

## 8. District obligations

| requirement | how this block plan meets it |
|---|---|
| tall brutalist megablocks at transit nodes | three 14 m megablocks at the U1 landing and the R2/R5 and R3/R5 nodes |
| low workshops between | two 7 m workshops on the valley edge; no identifier, no tall silhouette |
| skewed links only between doors | two skewed links, each from a named door to a named door; no free-standing span |
| preserve the long valley | 108 x 102 m open valley between the west and east megablocks |
| use U1's east approach | the drive route lands at (562,69) and descends u1_ramp_east past the west megablock |

## 9. Local verification

`python3 verify.py` recomputes the footprint, chunk count, parcel areas and clearances, the profile grades, both port samples with both-side crossing tests, and the route stations from the frozen `spines.json` / `ports.json`. Last run: **88 checks, PASS**.

## 10. Open items for W0 / W1

- No change is requested to the shared `plan_v026/{schema,ports,spines}.json`. The eight-row D-survey reconciliation table is filed in `../mid_levels/w0_port_reconciliation.json`.

