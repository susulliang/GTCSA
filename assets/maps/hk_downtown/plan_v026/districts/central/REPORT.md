# Central (D2) — v0.2.6 Wave 2 lane P9 contract-gate submission

- Branch: `v026/w2-districts`, base freeze commit `5401be0db8f42f17f9483bd250e050bacfb51c34` (branch `origin/v026/w2-w0`)
- Directory: `assets/maps/hk_downtown/plan_v026/districts/central/`
- Gate: contract only. Detailing, materials and surveyed measurements wait for the playable gate.
- Environment: no `/dev/dri`, no `vulkaninfo`, no GPU/Vulkan in this sandbox. Every capture here is a CPU vector greybox; no frame was rendered by the engine.

## 1. Reference log

| field | value |
|---|---|
| filename | `target.tiff` |
| sha256 | `6b4477a214466d3e264fa982464fd6be0f2bd2a856dacfb535701a69ab1a3bd6` |
| provenance | `blocked_third_party` |
| authoritative plan | no |
| visible fact | Red 24時間営業 and blue HOテル signs face each other across a narrow wet street; a lit MOTEL sign sits on the axis at the far end, above a steam vent and a single car. |
| inference | The street reads as an axis because one distant vertical marker terminates it, not because the facades are symmetric; the service lane must be lit in pools and must not repeat the hotel glazing. |
| resulting design / test | Cut one 10 m commercial street north from the hero edge to R3 with the motel marker on axis, keep a separate 6 m dim service lane west of it, capture both street ends, and keep the current mission, arrest and vehicle-entry tests unchanged. |
| camera pose | pos `[-55.00, 1.70, 140.00]`, yaw `0.0` rad, pitch `0.02` rad, fov `70.0`° |
| camera note | Proposed axis pose looking +Z up the commercial street; unshot, no GPU/Vulkan. |
| reverse pose | pos `[-55.00, 1.70, 182.00]`, yaw `3.1416` rad, pitch `0.02` rad |

Reproduce the pose on a GPU host:

```
cargo run --release -p GTCSA -- --cam-pos -55.0,1.7,140.0 --cam-yaw 0.0 --cam-pitch 0.02 --screenshot central_ref.png
```

`target_look/city_plan.png` is a third-party Night City mood reference only. It was not traced, no boundary, coordinate, port or grade here comes from it, and no image bytes are copied into this submission. The district look reference for D2 is the repo-root `target.tiff`, recorded above.

## 2. Footprint overlay

- Owned footprint (half-open): x[-128,128) × z[-256,256)
- Frozen chunk count: **8** — matches `spines.json` district `hk026:district:central` (8 chunks) and the committed graph.

| chunk | coord | disposition | reason |
|---|---|---|---|
| `hk026:chunk:-1,-2` | -1,-2 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:0,-2` | 0,-2 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:-1,-1` | -1,-1 | `retained` | Authored hero chunk: v0.2.2 geometry, anchors and collision stay byte-identical (signed hero seam). |
| `hk026:chunk:0,-1` | 0,-1 | `retained` | Authored hero chunk: v0.2.2 geometry, anchors and collision stay byte-identical (signed hero seam). |
| `hk026:chunk:-1,0` | -1,0 | `retained` | Authored hero chunk: v0.2.2 geometry, anchors and collision stay byte-identical (signed hero seam). |
| `hk026:chunk:0,0` | 0,0 | `retained` | Authored hero chunk: v0.2.2 geometry, anchors and collision stay byte-identical (signed hero seam). |
| `hk026:chunk:-1,1` | -1,1 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:0,1` | 0,1 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |

Overlay: [overlay.svg](overlay.svg) · [overlay.png](overlay.png)

## 3. Block plan

6 parcels, 1 open space, 8 exclusions. Every parcel is checked against the ground corridor (carriageway half width + 3 m walk for road/tram, + 1 m for walk/stair) and against every other parcel.

| parcel | use | polygon XZ | area m² | levels m | silhouette | frontage | doors |
|---|---|---|---|---|---|---|---|
| `hotel_podium_west` | hotel_podium | [[-96, 132], [-60, 132], [-60, 158], [-96, 158]] | 936 | [0.1] | `curved_hotel_podium` | `R3` | 3 |
| `hotel_podium_east` | hotel_podium | [[-50, 132], [-12, 132], [-12, 176], [-50, 176]] | 1672 | [0.1] | `curved_hotel_podium` | `R3` | 4 |
| `service_block_west` | service_block | [[-124, 132], [-104, 132], [-104, 158], [-124, 158]] | 520 | [0.1] | `recessed_service_base` | `R3` | 2 |
| `r1_north_podium` | commercial_podium | [[-96, -158], [-24, -158], [-24, -136], [-96, -136]] | 1584 | [0.1] | `terraced_slab` | `R1` | 3 |
| `waterfront_service_yard` | service_yard | [[-116, -250], [-44, -250], [-44, -210], [-116, -210]] | 2880 | [0.1] | `recessed_service_base` | `R1` | 2 |
| `north_arcade_block` | commercial_arcade | [[-4, 132], [56, 132], [56, 184], [-4, 184]] | 3120 | [0.1, 6.0] | `recessed_arcade` | `R3` | 5 |

Parcel reasons:

- `hotel_podium_west` — West hotel frontage on the 10 m commercial street; recessed glazing faces the axis without a mirrored wall.
- `hotel_podium_east` — East hotel frontage; the only sign pair on the street is here, and the service lane stays matte.
- `service_block_west` — Service block west of the 6 m dim lane; loading doors only, no hotel glazing.
- `r1_north_podium` — Low podium north of R1, preserved from the hero edge; no new height blocks the hero landmark axis.
- `waterfront_service_yard` — Waterfront service yard south of R1; low, fenced, unlit, no public frontage.
- `north_arcade_block` — East side of the commercial street with a +6 m arcade over the shopfronts; keeps the street 10 m clear.

Open space:

- `r3_terrace_plaza` — [[10, 186], [56, 186], [56, 204], [10, 204]], 828 m² at 0.1 m. Public terrace at the north-east corner of the commercial street in front of the north arcade block; 13 m clear of R3 so the motel marker axis and every street mouth stay unobstructed.

Exclusions:

| kind | ref | reason |
|---|---|---|
| `chunk` | `hk026:chunk:-1,-1` | Authored hero chunk; v0.2.2 geometry, anchors and collision stay byte-identical. |
| `chunk` | `hk026:chunk:0,-1` | Authored hero chunk; v0.2.2 geometry, anchors and collision stay byte-identical. |
| `chunk` | `hk026:chunk:-1,0` | Authored hero chunk; v0.2.2 geometry, anchors and collision stay byte-identical. |
| `chunk` | `hk026:chunk:0,0` | Authored hero chunk; v0.2.2 geometry, anchors and collision stay byte-identical. |
| `swept_corridor` | `hk026:edge:R1` | Waterfront trunk reservation: 20 m carriageway plus 3 m walk each side. |
| `swept_corridor` | `hk026:edge:R2` | Tram arterial reservation through the hero block; no geometry change. |
| `swept_corridor` | `hk026:edge:R3` | Inner urban trunk reservation: 16 m carriageway plus 3 m walk each side. |
| `proposed_surface` | `hk026:proposed_surface:central_service_lane` | Proposed 6 m matte service lane reservation; no parcel, deck or covered frontage inside it. |

## 4. Profile

- Route: `d2_hotel_axis`
- Surfaces: `hk026:proposed_surface:central_commercial_street`, `hk026:proposed_surface:central_service_lane`, `hk026:surface:R2`
- The commercial street and the service lane are flat at 0.1 m. The only level change is the +6 m north arcade, reached by a proposed 26 m stair at the north arcade block (22.7 %, within the 60 % stair limit).

| from | y m | to | y m | via | mode | run m | avg grade % | max grade % | limit % | width m | source |
|---|---|---|---|---|---|---|---|---|---|---|---|
| ground | 0.1 | arcade | 6.0 | proposed arcade stair at the north arcade block | `stair` | 26.00 | 22.70 | 22.70 | 60 | 2.40 | proposed |

## 5. Neighbour ports

### `hk026:port:central-admiralty:road`

| field | value |
|---|---|
| pair_id | `hk026:pair:central-admiralty` |
| edge_id | `hk026:edge:R2` |
| mode / level | `road` / `ground` |
| station_m | 609.4205 |
| pos (XYZ) | [128.00, 0.10, -3.91] |
| tangent | [0.877371, 0.000000, -0.479812] |
| yaw_deg | -28.6731 |
| grade_pct | 0.0 (limit 12) |
| clear_width_m | 20.0 (min 4) |
| surface_id / kind | `hk026:surface:R2` / `ribbon` |
| owner → affected | `central` → `admiralty` |
| status / signed_by | `proposed` / `null` |
| replaced_by | `null` |
| crossing_test_id | `HK026-PORT-CENTRAL_ADMIRALTY-ROAD` |

Both-side crossing test — march the frozen edge 12 m either side of the port station at 0.05 m, interpolate the border-plane crossing, compare with the signed sample, then repeat reversed:

- **owner → neighbour**: from `[117.4716, 0.1, 1.8515]` (central) at yaw -28.6731° over 24.00 m to `[135.664, 0.1, 2.8998]` (admiralty). Crossing at station 0.0000 m from the signed station, position delta 0.0001 m, along-border offset 0.0001 m, surface `hk026:surface:R2`, level `ground`, grade 0.0000 %, rise 0.000 m vs 0.000 m, clear width 20.00 m → **PASS**
- **neighbour → owner**: from `[135.664, 0.1, 2.8998]` (admiralty) at yaw 151.3269° over 24.00 m to `[117.4716, 0.1, 1.8515]` (central). Crossing at station 0.0000 m from the signed station, position delta 0.0001 m, along-border offset 0.0001 m, surface `hk026:surface:R2`, level `ground`, grade 0.0000 %, rise 0.000 m vs -0.000 m, clear width 20.00 m → **PASS**

Verdict: **pass**, symmetric (yaw reversed within 1e-6°): **True**. Resample of the frozen edge reproduces the signed sample: pos Δ 0.000076 m, yaw Δ 0.000046°, grade Δ 0.000000 % — inside the 0.25 m / 0.05 m / 0.05 % tolerances.

### `hk026:port:central-mid-levels:walk-primary`

| field | value |
|---|---|
| pair_id | `hk026:pair:central-mid-levels` |
| edge_id | `hk026:edge:P3` |
| mode / level | `stair` / `terrace` |
| station_m | 33.5261 |
| pos (XYZ) | [22.00, 1.95, 256.00] |
| tangent | [-0.297821, 0.055127, 0.953029] |
| yaw_deg | 107.354 |
| grade_pct | 5.5211 (limit 60) |
| clear_width_m | 2.4 (min 1.5) |
| surface_id / kind | `hk026:surface:P3` / `stair` |
| owner → affected | `central` → `mid_levels` |
| status / signed_by | `proposed` / `null` |
| replaced_by | `null` |
| crossing_test_id | `HK026-PORT-CENTRAL_MID_LEVELS-WALK_PRIMARY` |

Both-side crossing test — march the frozen edge 12 m either side of the port station at 0.05 m, interpolate the border-plane crossing, compare with the signed sample, then repeat reversed:

- **owner → neighbour**: from `[25.5793, 1.2885, 244.5462]` (central) at yaw 129.4555° over 24.00 m to `[11.4485, 2.2816, 261.7154]` (mid_levels). Crossing at station 0.0000 m from the signed station, position delta 0.0000 m, along-border offset 0.0000 m, surface `hk026:surface:P3`, level `terrace`, grade 5.5211 %, rise 0.993 m vs 0.993 m, clear width 2.40 m → **PASS**
- **neighbour → owner**: from `[11.4485, 2.2816, 261.7154]` (mid_levels) at yaw -50.5445° over 24.00 m to `[25.5793, 1.2885, 244.5462]` (central). Crossing at station 0.0000 m from the signed station, position delta 0.0000 m, along-border offset 0.0000 m, surface `hk026:surface:P3`, level `terrace`, grade 5.5211 %, rise -0.993 m vs -0.993 m, clear width 2.40 m → **PASS**

Verdict: **pass**, symmetric (yaw reversed within 1e-6°): **True**. Resample of the frozen edge reproduces the signed sample: pos Δ 0.000000 m, yaw Δ 0.000025°, grade Δ 0.000000 % — inside the 0.25 m / 0.05 m / 0.05 % tolerances.

## 6. Greybox route capture

Mode `walk`, 7 stations, 431 m total. Captures: [route_capture.svg](route_capture.svg) · [route_capture.png](route_capture.png) · [route_capture.json](route_capture.json).

| # | XZ | station m | level m | leg | camera `--cam-pos` | `--cam-yaw` |
|---|---|---|---|---|---|---|
| S0 | [-60, -20] | 0.0 | 0.10 | `start` | `[-60, 1.8, -20]` | `0.0338` |
| S1 | [-55, 128] | 148.1 | 0.10 | `walk` | `[-55, 1.8, 128]` | `0.0` |
| S2 | [-55, 140] | 160.1 | 0.10 | `walk` | `[-55, 1.8, 140]` | `0.0` |
| S3 | [-55, 176] | 196.1 | 0.10 | `walk` | `[-55, 1.8, 176]` | `-1.5708` |
| S4 | [-99, 176] | 240.1 | 0.10 | `walk` | `[-99, 1.8, 176]` | `3.1416` |
| S5 | [-99, 140] | 276.1 | 0.10 | `walk` | `[-99, 1.8, 140]` | `-2.9531` |
| S6 | [-128, -12] | 430.8 | 0.10 | `walk` | `[-128, 1.8, -12]` | `-2.9531` |

Hero block -> hotel forecourt -> commercial street -> R3 -> service lane -> R2. Both street ends captured.

The greybox was walked/driven as a CPU vector pass: station spacing, level per station and the traversal of every leg were checked against the frozen edges. It was not walked in the engine, because this sandbox has no GPU/Vulkan surface; every row above can be re-shot with the listed `--cam-pos` / `--cam-yaw` on a GPU host.

## 7. Measured baseline

| metric | before (measured) | after (proposed) | source |
|---|---|---|---|
| longest blank eligible frontage (m) | 80.0 | 24.0 | v024_world_fixture.json#frontage max(longest_blank_m) over the district chunks |
| frontage served by doors or active uses (%) | 22.75 | 54.0 | v024_world_fixture.json#frontage 100*sum(covered_frontage_m)/sum(buildable_frontage_m) over the district chunks |
| playable level changes | 0 | 1 | metamap.json nodes at y>=0.5 m excluding named flyovers |
| distinct silhouettes | 5 | 9 | building_lots.json archetypes over the district chunks plus the parcel silhouettes that replace covered lots |
| public dead ends | 0 | 0 | metamap.json lane nodes of degree 1 inside the district, map-edge stubs excluded |

## 8. District obligations

| requirement | how this block plan meets it |
|---|---|
| one reworked commercial street | 10 m hotel street from the hero edge to R3 with the motel marker on axis |
| contrasting dim service lane | 6 m matte service lane 44 m west of the commercial street, loading doors only |
| keep landmark axis and every venue/mission entrance | axis x=-55; hero chunks retained; existing venue/mission sockets untouched |
| no mirror reflections on every surface | hotel glazing only on the two street-facing podiums; service lane roughness stays high |

## 9. Local verification

`python3 verify.py` recomputes the footprint, chunk count, parcel areas and clearances, the profile grades, both port samples with both-side crossing tests, and the route stations from the frozen `spines.json` / `ports.json`. Last run: **90 checks, PASS**.

## 10. Open items for W0 / W1

- No change is requested to the shared `plan_v026/{schema,ports,spines}.json`. The eight-row D-survey reconciliation table is filed in `../mid_levels/w0_port_reconciliation.json`.

