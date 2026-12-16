# Admiralty (D3) — v0.2.6 Wave 2 lane P9 contract-gate submission

- Branch: `v026/w2-districts`, base freeze commit `5401be0db8f42f17f9483bd250e050bacfb51c34` (branch `origin/v026/w2-w0`)
- Directory: `assets/maps/hk_downtown/plan_v026/districts/admiralty/`
- Gate: contract only. Detailing, materials and surveyed measurements wait for the playable gate.
- Environment: no `/dev/dri`, no `vulkaninfo`, no GPU/Vulkan in this sandbox. Every capture here is a CPU vector greybox; no frame was rendered by the engine.

## 1. Reference log

| field | value |
|---|---|
| filename | `target_look/targetlook2.tiff` |
| sha256 | `9d1c244fe923255a06e8f9e5d5fef3e44fc5cbf0fd910876f05093a61b40b7ce` |
| provenance | `team_supplied_district_look` |
| authoritative plan | no |
| visible fact | A yellow-and-black striped crossing sits in direct sun beyond a dark overhead deck; a white and gold banded facade faces it, and two spans cross above at clearly different angles. |
| inference | The level change is legible mainly through the shade/sun boundary; the lower crossing must be shaded by the P1 arcade while the far junction stays sunlit, and the two upper spans must not read as one deck. |
| resulting design / test | Shade the X1 lower freight crossing under P1 (+7.1 m), keep the eastern junction open to sky, hold U1 at +14.1 m on a visibly different angle, and test no wrong-level turn and no collision under either deck. |
| camera pose | pos `[236.00, 1.70, 112.00]`, yaw `3.1416` rad, pitch `0.25` rad, fov `70.0`° |
| camera note | Proposed lower X1 pose looking toward the crossing; unshot, no GPU/Vulkan. |
| reverse pose | pos `[236.00, 8.50, 96.00]`, yaw `1.99` rad, pitch `-0.05` rad |

Reproduce the pose on a GPU host:

```
cargo run --release -p GTCSA -- --cam-pos 236.0,1.7,112.0 --cam-yaw 3.1416 --cam-pitch 0.25 --screenshot admiralty_ref.png
```

`target_look/city_plan.png` is a third-party Night City mood reference only. It was not traced and no boundary, coordinate, port or grade here comes from it. No image bytes are copied into this submission.

## 2. Footprint overlay

- Owned footprint (half-open): x[128,384) × z[-256,256)
- Frozen chunk count: **8** — matches `spines.json` district `hk026:district:admiralty` (8 chunks) and the committed graph.

| chunk | coord | disposition | reason |
|---|---|---|---|
| `hk026:chunk:1,-2` | 1,-2 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:2,-2` | 2,-2 | `excluded` | As-built zero eligible land in building_lots.json (waterfront or infrastructure reservation); v0.2.6 adds no parcels here. |
| `hk026:chunk:1,-1` | 1,-1 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:2,-1` | 2,-1 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:1,0` | 1,0 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:2,0` | 2,0 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:1,1` | 1,1 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:2,1` | 2,1 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |

Overlay: [overlay.svg](overlay.svg) · [overlay.png](overlay.png)

## 3. Block plan

5 parcels, 1 open space, 7 exclusions. Every parcel is checked against the ground corridor (carriageway half width + 3 m walk for road/tram, + 1 m for walk/stair) and against every other parcel.

| parcel | use | polygon XZ | area m² | levels m | silhouette | frontage | doors |
|---|---|---|---|---|---|---|---|
| `north_commercial_block` | commercial_block | [[150, -100], [204, -100], [204, -24], [150, -24]] | 4104 | [0.1] | `rounded_wedge_podium` | `R1`, `R2` | 6 |
| `north_service_podium` | service_podium | [[212, -100], [260, -100], [260, -24], [212, -24]] | 3648 | [0.1] | `recessed_service_base` | `R2` | 3 |
| `x1_east_block` | commercial_block | [[296, 84], [356, 84], [356, 114], [296, 114]] | 1800 | [0.1] | `terraced_slab` | `U1` | 3 |
| `rounded_corner_tower` | corner_tower | [[306, 120], [356, 120], [356, 160], [306, 160]] | 2000 | [0.1] | `rounded_corner_tower` | `x1_freight`, `P1` | 2 |
| `south_commercial_block` | commercial_block | [[152, 210], [216, 210], [216, 248], [152, 248]] | 2432 | [0.1] | `terraced_slab` | `R3` | 4 |

Parcel reasons:

- `north_commercial_block` — North commercial block between R1 and the R2 bend; its south frontage faces the X1 approach.
- `north_service_podium` — Service podium east of the north commercial block with an 8 m service gap; no arcade.
- `x1_east_block` — Low block under the U1 east approach, 10 m clear of the deck; frontage on the upper-road shadow line.
- `rounded_corner_tower` — Rounded corner tower at the P1 east landing; two reachable podium entrances, one from the arcade and one from x1_freight.
- `south_commercial_block` — South commercial block on R3; keeps the waterfront walk and the X1 landing clear.

Open space:

- `x1_east_forecourt` — [[288, 162], [304, 162], [304, 180], [288, 180]], 288 m² at 0.1 m. Small public forecourt at the foot of the P1 east stair between x1_freight and the rounded corner tower; clear of the freight carriageway and reachable from both podium entrances.

Exclusions:

| kind | ref | reason |
|---|---|---|
| `chunk` | `hk026:chunk:2,-2` | As-built zero eligible land (waterfront reservation); no parcels added. |
| `structure_owner` | `hk026:edge:U1` | W0 owns the U1 through-deck; D3 owns only the landings and adjacent parcels. |
| `swept_corridor` | `hk026:edge:R1` | Waterfront trunk reservation: 20 m carriageway plus 3 m walk each side. |
| `swept_corridor` | `hk026:edge:R2` | Tram arterial reservation: 20 m carriageway plus 3 m walk each side. |
| `swept_corridor` | `hk026:edge:R3` | Inner urban trunk reservation: 16 m carriageway plus 3 m walk each side. |
| `swept_corridor` | `hk026:edge:x1_freight` | X1 ground freight street reservation: 8 m carriageway plus clear volume. |
| `swept_corridor` | `hk026:edge:P1` | W0 arcade deck at +7.1 m; D3 keeps the clear volume below. |

## 4. Profile

- Route: `d3_x1_stack`
- Surfaces: `hk026:surface:x1_freight`, `hk026:surface:P1`, `hk026:surface:U1`
- Three distinct support IDs at X1: x1_freight at grade, P1 arcade at +7.1 m, U1 upper at +14.1 m. There is no implicit level link; the only ways up are p1_stair_west/east (30.65 / 24.07 %) and u1_ramp_west/east (11.78 / 8.89 %). W0 owns the U1 through-deck.

| from | y m | to | y m | via | mode | run m | avg grade % | max grade % | limit % | width m | source |
|---|---|---|---|---|---|---|---|---|---|---|---|
| ground | 0.1 | arcade | 7.1 | p1_stair_west / p1_stair_east | `stair` | 22.84 | 30.65 | 30.65 | 60 | 2.40 | graph |
| ground | 0.1 | upper | 14.1 | u1_ramp_west up, u1_ramp_east down; W0 owns the U1 deck | `ramp` | 118.83 | 11.78 | 11.78 | 15 | 7.00 | graph |

## 5. Neighbour ports

### `hk026:port:admiralty-wan-chai:road`

| field | value |
|---|---|
| pair_id | `hk026:pair:admiralty-wan-chai` |
| edge_id | `hk026:edge:R2` |
| mode / level | `road` / `ground` |
| station_m | 962.1499 |
| pos (XYZ) | [384.00, 0.10, -2.51] |
| tangent | [0.891039, 0.000000, -0.453926] |
| yaw_deg | -26.9958 |
| grade_pct | 0.0 (limit 12) |
| clear_width_m | 20.0 (min 4) |
| surface_id / kind | `hk026:surface:R2` / `ribbon` |
| owner → affected | `admiralty` → `wan_chai` |
| status / signed_by | `proposed` / `null` |
| replaced_by | `null` |
| crossing_test_id | `HK026-PORT-ADMIRALTY_WAN_CHAI-ROAD` |

Both-side crossing test — march the frozen edge 12 m either side of the port station at 0.05 m, interpolate the border-plane crossing, compare with the signed sample, then repeat reversed:

- **owner → neighbour**: from `[372.1255, 0.1, -2.262]` (admiralty) at yaw -26.9958° over 24.00 m to `[394.6925, 0.1, -7.9565]` (wan_chai). Crossing at station 0.0000 m from the signed station, position delta 0.0000 m, along-border offset 0.0000 m, surface `hk026:surface:R2`, level `ground`, grade 0.0000 %, rise 0.000 m vs 0.000 m, clear width 20.00 m → **PASS**
- **neighbour → owner**: from `[394.6925, 0.1, -7.9565]` (wan_chai) at yaw 153.0042° over 24.00 m to `[372.1255, 0.1, -2.262]` (admiralty). Crossing at station 0.0000 m from the signed station, position delta 0.0000 m, along-border offset 0.0000 m, surface `hk026:surface:R2`, level `ground`, grade 0.0000 %, rise 0.000 m vs -0.000 m, clear width 20.00 m → **PASS**

Verdict: **pass**, symmetric (yaw reversed within 1e-6°): **True**. Resample of the frozen edge reproduces the signed sample: pos Δ 0.000043 m, yaw Δ 0.000038°, grade Δ 0.000000 % — inside the 0.25 m / 0.05 m / 0.05 % tolerances.

### `hk026:port:admiralty-mid-levels:road`

| field | value |
|---|---|
| pair_id | `hk026:pair:admiralty-mid-levels` |
| edge_id | `hk026:edge:adm_ml_ramp` |
| mode / level | `ramp` / `terrace` |
| station_m | 36.713 |
| pos (XYZ) | [292.80, 3.60, 256.00] |
| tangent | [-0.195180, 0.097590, 0.975900] |
| yaw_deg | 101.3099 |
| grade_pct | 9.8058 (limit 15) |
| clear_width_m | 9.0 (min 2.4) |
| surface_id / kind | `hk026:surface:adm_ml_ramp` / `ramp` |
| owner → affected | `admiralty` → `mid_levels` |
| status / signed_by | `proposed` / `null` |
| replaced_by | `null` |
| crossing_test_id | `HK026-PORT-ADMIRALTY_MID_LEVELS-ROAD` |

Both-side crossing test — march the frozen edge 12 m either side of the port station at 0.05 m, interpolate the border-plane crossing, compare with the signed sample, then repeat reversed:

- **owner → neighbour**: from `[295.1534, 2.4233, 244.2331]` (admiralty) at yaw 101.3099° over 24.00 m to `[290.4466, 4.7767, 267.767]` (mid_levels). Crossing at station 0.0000 m from the signed station, position delta 0.0000 m, along-border offset 0.0000 m, surface `hk026:surface:adm_ml_ramp`, level `terrace`, grade 9.8058 %, rise 2.353 m vs 2.353 m, clear width 9.00 m → **PASS**
- **neighbour → owner**: from `[290.4466, 4.7767, 267.767]` (mid_levels) at yaw -78.6901° over 24.00 m to `[295.1534, 2.4233, 244.2331]` (admiralty). Crossing at station 0.0000 m from the signed station, position delta 0.0000 m, along-border offset 0.0000 m, surface `hk026:surface:adm_ml_ramp`, level `terrace`, grade 9.8058 %, rise -2.353 m vs -2.353 m, clear width 9.00 m → **PASS**

Verdict: **pass**, symmetric (yaw reversed within 1e-6°): **True**. Resample of the frozen edge reproduces the signed sample: pos Δ 0.000020 m, yaw Δ 0.000032°, grade Δ 0.000000 % — inside the 0.25 m / 0.05 m / 0.05 % tolerances.

## 6. Greybox route capture

Mode `mixed`, 8 stations, 461 m total. Captures: [route_capture.svg](route_capture.svg) · [route_capture.png](route_capture.png) · [route_capture.json](route_capture.json).

| # | XZ | station m | level m | leg | camera `--cam-pos` | `--cam-yaw` |
|---|---|---|---|---|---|---|
| S0 | [236, 112] | 0.0 | 0.10 | `start` | `[236, 1.8, 112]` | `3.1416` |
| S1 | [236, 96] | 16.0 | 0.10 | `walk` | `[236, 1.8, 96]` | `0.8442` |
| S2 | [281, 136] | 76.2 | 7.10 | `stair:p1_stair_east` | `[281, 8.8, 136]` | `0.7124` |
| S3 | [300, 158] | 105.3 | 0.10 | `walk` | `[300, 1.8, 158]` | `-2.2655` |
| S4 | [168, 48] | 277.1 | 7.10 | `stair:p1_stair_west` | `[168, 8.8, 48]` | `-0.661` |
| S5 | [154, 66] | 299.9 | 0.10 | `walk` | `[154, 1.8, 66]` | `1.2201` |
| S6 | [236, 96] | 387.2 | 7.10 | `ramp:u1_ramp_west` | `[236, 8.8, 96]` | `2.0832` |
| S7 | [300, 60] | 460.6 | 14.10 | `ramp:u1_ramp_west` | `[300, 15.8, 60]` | `2.0832` |

Lower X1 crossing -> P1 arcade -> east stair -> x1_freight -> west stair -> P1 -> U1 landing. Walk the lower route and drive U1 separately.

The greybox was walked/driven as a CPU vector pass: station spacing, level per station and the traversal of every leg were checked against the frozen edges. It was not walked in the engine, because this sandbox has no GPU/Vulkan surface; every row above can be re-shot with the listed `--cam-pos` / `--cam-yaw` on a GPU host.

## 7. Measured baseline

| metric | before (measured) | after (proposed) | source |
|---|---|---|---|
| longest blank eligible frontage (m) | 80.0 | 30.0 | v024_world_fixture.json#frontage max(longest_blank_m) over the district chunks |
| frontage served by doors or active uses (%) | 23.89 | 52.0 | v024_world_fixture.json#frontage 100*sum(covered_frontage_m)/sum(buildable_frontage_m) over the district chunks |
| playable level changes | 0 | 2 | metamap.json nodes at y>=0.5 m excluding named flyovers |
| distinct silhouettes | 5 | 9 | building_lots.json archetypes over the district chunks plus the parcel silhouettes that replace covered lots |
| public dead ends | 0 | 0 | metamap.json lane nodes of degree 1 inside the district, map-edge stubs excluded |

## 8. District obligations

| requirement | how this block plan meets it |
|---|---|
| own X1 landings and adjacent commercial parcels | four landing sockets adopted; five parcels around X1; U1 deck stays W0-owned |
| W0 owns the U1 through-deck | U1 excluded from district geometry; D3 only shapes the landings and parcels |
| rounded corner tower | rounded corner tower at the P1 east landing (306-356, 120-160) |
| arcade | P1 arcade at +7.1 m, shaded lower crossing, sunlit east junction |
| two reachable podium entrances | one from the P1 arcade landing and one from x1_freight, both at grade/arcade level |

## 9. Local verification

`python3 verify.py` recomputes the footprint, chunk count, parcel areas and clearances, the profile grades, both port samples with both-side crossing tests, and the route stations from the frozen `spines.json` / `ports.json`. Last run: **100 checks, PASS**.

## 10. Open items for W0 / W1

- No change is requested to the shared `plan_v026/{schema,ports,spines}.json`. The eight-row D-survey reconciliation table is filed in `../mid_levels/w0_port_reconciliation.json`.

