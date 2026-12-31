# Central (D2) — v0.2.6 Wave 3 detail submission (Wave 2 contract gate preserved)

- Branch: `v026/w3-d2-central`, cut from `5d4e42f47e202809594ef758c18589cfd44e5682` (Wave 2 integration tip; prerequisite `a900c85`)
- Wave 2 contract-gate evidence is preserved below; this pass adds the W3 detail layer and the F2 countersignature.
- Directory: `assets/maps/hk_downtown/plan_v0217/districts/central/`
- Gate: Wave 2 contract gate passed; Wave 3 details all 8 chunks without moving an anchor. Materials stay W3 recipe assignments, not surveyed measurements.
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

### 1.1 Wave 3 reference protocol — kickoff and handoff

Both required images were re-opened at kickoff and again at handoff. Full log: [reference_log.md](../../../../../../captures/v026/central/reference_log.md).

| stage | file | sha256 | one visible fact | one inference | resulting design / test | matching in-engine pose |
|---|---|---|---|---|---|---|
| kickoff | `target.tiff` | `6b4477a214466d3e264fa982464fd6be0f2bd2a856dacfb535701a69ab1a3bd6` | Red `24時間営業` and blue `HOテル` blades face each other across a narrow wet street; a white `MOTEL` marker sits on the far axis above a steam vent; the right glazing curves away. | The street reads as one axis because a single distant marker terminates it, not because the facades are symmetric; wetness is local to the asphalt and vent, while the service return stays matte. | 10 m hotel street at x=-55 with `MOTEL` on axis; separate 6 m matte service lane at x=-99 with two loading doors, six vents, three lamps; both street ends captured; mission/arrest/vehicle tests unchanged. | `D2-AX-NIGHT` `--cam-pos -55.0,1.65,132.0 --cam-yaw 0.0 --cam-pitch 0.02 --tod 21.5 --weather rain --exposure-lock 0.8` |
| kickoff | `target_look/city_plan.png` | `f95c4e7e9c250d3090df66a874acf955461b0f19cf981312a4da9a34b02c9b57` | A dark blue-grey city map with a yellow route hierarchy, small red service icons and third-party district labels; these five districts are not drawn on it. | It teaches route hierarchy and night palette, not block boundaries; one axis should carry the eye while service lanes recede into dark walls and small pools of light. | Mood only: one lit commercial axis, one dim service lane, no global neon wash and no mirror reflection on every surface. No boundary, coordinate, port or grade comes from it. | `D2-SERVICE-REVERSE` `--cam-pos -99.0,1.65,170.0 --cam-yaw 3.1416 --cam-pitch 0.0 --tod 21.5 --weather rain` |
| handoff | both | same two digests | unchanged | unchanged | Final state is the signed copy, eight chunk rows, six parcel detail rows and ten detail clusters. | same two poses |

`target_look/city_plan.png` was never traced, digitised, used as a base map or redistributed; the SVG is the sole layout authority. No image bytes are copied into this submission.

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
| status / signed_by | `signed` / `["central", "admiralty"]` |
| signed_at | `2026-12-16` |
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
| status / signed_by | `signed` / `["central", "mid_levels"]` |
| signed_at | `2026-12-16` |
| replaced_by | `null` |
| crossing_test_id | `HK026-PORT-CENTRAL_MID_LEVELS-WALK_PRIMARY` |

Both-side crossing test — march the frozen edge 12 m either side of the port station at 0.05 m, interpolate the border-plane crossing, compare with the signed sample, then repeat reversed:

- **owner → neighbour**: from `[25.5793, 1.2885, 244.5462]` (central) at yaw 129.4555° over 24.00 m to `[11.4485, 2.2816, 261.7154]` (mid_levels). Crossing at station 0.0000 m from the signed station, position delta 0.0000 m, along-border offset 0.0000 m, surface `hk026:surface:P3`, level `terrace`, grade 5.5211 %, rise 0.993 m vs 0.993 m, clear width 2.40 m → **PASS**
- **neighbour → owner**: from `[11.4485, 2.2816, 261.7154]` (mid_levels) at yaw -50.5445° over 24.00 m to `[25.5793, 1.2885, 244.5462]` (central). Crossing at station 0.0000 m from the signed station, position delta 0.0000 m, along-border offset 0.0000 m, surface `hk026:surface:P3`, level `terrace`, grade 5.5211 %, rise -0.993 m vs -0.993 m, clear width 2.40 m → **PASS**

Verdict: **pass**, symmetric (yaw reversed within 1e-6°): **True**. Resample of the frozen edge reproduces the signed sample: pos Δ 0.000000 m, yaw Δ 0.000025°, grade Δ 0.000000 % — inside the 0.25 m / 0.05 m / 0.05 % tolerances.

### 5.3 Countersignature (audit F2)

`district.json#ports[]` now copies the three signature fields from `ports.json` revision 2. No coordinate, tangent, yaw, grade, width, mode, owner, affected district, surface or crossing-test field changed.

| port | status | signed_by (ports.json order) | signed_at | copy check |
|---|---|---|---|---|
| `hk026:port:central-admiralty:road` | `signed` | `["central", "admiralty"]` | `2026-12-16` | exact, all 8 fields asserted |
| `hk026:port:central-mid-levels:walk-primary` | `signed` | `["central", "mid_levels"]` | `2026-12-16` | exact, all 8 fields asserted |

The frozen `ports.json` was not edited. The diff changes exactly three fields per port; the machine diff is in [port_signature_diff.json](../../../../../../captures/v026/central/port_signature_diff.json).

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

Machine copy: [metrics.json](../../../../../../captures/v026/central/metrics.json).

## 8. District obligations

| requirement | how this block plan meets it |
|---|---|
| one reworked commercial street | 10 m hotel street from the hero edge to R3 with the motel marker on axis |
| contrasting dim service lane | 6 m matte service lane 44 m west of the commercial street, loading doors only |
| keep landmark axis and every venue/mission entrance | axis x=-55; hero chunks retained; existing venue/mission sockets untouched |
| no mirror reflections on every surface | hotel glazing only on the two street-facing podiums; service lane roughness stays high |

## 9. Local verification

`python3 verify.py` recomputes the footprint, chunk count, parcel areas and clearances, the profile grades, both port samples with both-side crossing tests, and the route stations from the frozen `spines.json` / `ports.json`. It also asserts the F2 signature copy and the eight-chunk detail layer. Last run: **139 checks, 0 failed** (Wave 2 baseline 90; +16 F2 copy checks; +33 detail/anchor/cost checks). Full output: [verify_output.txt](../../../../../../captures/v026/central/verify_output.txt).

## 10. Open items for W0 / W1

- No change is requested to the shared `plan_v0217/{schema,ports,spines}.json`; no seam was averaged. The eight-row D-survey reconciliation table is filed in `../mid_levels/w0_port_reconciliation.json`.
- No W0 request was filed: every frozen port stays byte-identical and the two district copies now match revision 2. No rebinding request to W4 was needed; all 100 ledger ids keep their authored surfaces.


## 11. Wave 3 detail layer — all 8 chunks

The detail layer is data in `district.json#detail`. Hero chunks stay geometry-byte-identical; their rows are dressing-only and add no massing, door socket, collider or lane. Reworked chunks select W3 recipe ids only.

| chunk | disposition | detail mode | recipe assignments | detail clusters | anchors |
|---|---|---|---|---|---|
| `hk026:chunk:-1,-2` | reworked | `reworked_frontage` | `stepped_terrace/arcade` (R1 podium), `recessed_service_base/service` (service yard), two existing-lot `perforated_megablock/service` bases | C6 | all ledger rows kept; none moved |
| `hk026:chunk:0,-2` | reworked | `reworked_frontage` | existing-lot bases: `crescent_podium/arcade`, `stepped_terrace/arcade`, two `perforated_megablock/service`; tower silhouettes unchanged | C6 | all ledger rows kept; none moved |
| `hk026:chunk:-1,-1` | retained | `retained_dressing_only` | none — authored hero | C7 | 100/12 ledger check; 0 moved |
| `hk026:chunk:0,-1` | retained | `retained_dressing_only` | none — authored hero | C8, C9 | 100/12 ledger check; 0 moved |
| `hk026:chunk:-1,0` | retained | `retained_dressing_only` | none — authored hero | C1 | 100/12 ledger check; 0 moved |
| `hk026:chunk:0,0` | retained | `retained_dressing_only` | none — authored hero | C1 | 100/12 ledger check; 0 moved |
| `hk026:chunk:-1,1` | reworked | `reworked_commercial_street` | 3 parcel recipes + 5 existing-lot recipes (see §12) | C1-C4 | all ledger rows kept; none moved |
| `hk026:chunk:0,1` | reworked | `reworked_commercial_street` | 1 parcel recipe + 5 existing-lot recipes; editor lot retained | C3, C5, C10 | `lot:0:1:0` editor id retained in a 10x10 m void |

Detail sheet: [detail_overlay.svg](../../../../../../captures/v026/central/detail_overlay.svg) · [detail_overlay.png](../../../../../../captures/v026/central/detail_overlay.png).

## 12. Recipe and frontage table

All recipe ids are frozen W3 kit ids: `crescent_podium`, `stepped_terrace`, `perforated_megablock`, `recessed_service_base`. All conditions are `arcade` or `service`.

| parcel | chunk | recipe | frontage | doors | detail |
|---|---|---|---|---|---|
| `hotel_podium_west` | -1,1 | `crescent_podium` | `arcade` | 3 | recessed glazing + red 24時間営業 blade at z=143; matte rear wall to the service lane |
| `hotel_podium_east` | -1,1 | `crescent_podium` | `arcade` | 4 | blue HOテル blade at z=150; MOTEL marker on the x=-55 axis at z=171 |
| `service_block_west` | -1,1 | `recessed_service_base` | `service` | 2 | two deep loading doors, three flush vents, one lamp; no neon |
| `r1_north_podium` | -1,-2 | `stepped_terrace` | `arcade` | 3 | low R1 podium, one vent and one corner lamp; no new height on the axis |
| `waterfront_service_yard` | -1,-2 | `recessed_service_base` | `service` | 2 | fenced, low, unlit service yard; no public frontage |
| `north_arcade_block` | 0,1 | `stepped_terrace` | `arcade` | 5 | +6 m arcade over the shopfronts, terrace corner shop, one small blade sign |

Machine table: [recipe_table.json](../../../../../../captures/v026/central/recipe_table.json). Existing-lot recipe assignments outside the six parcels are listed in `district.json#detail.chunks[].recipes`; they treat the base/frontage only and leave the tower silhouette and height unchanged. No new massing is proposed inside a hero chunk. The `north_arcade_block` straddles the internal x=0 chunk boundary and is one parcel, not two duplicated decks.

## 13. Street, dressing and stopping points

| street | width | level / grade | traversal | frontage | wet patches | detail |
|---|---|---|---|---|---|---|
| Hotel street `hk026:proposed_surface:central_commercial_street` | 10 m | 0.1 m / 0 % | pedestrian, delivery access only | arcade / arcade | 3 local | opposed red/blue sign pair, MOTEL axis marker, 6 wall lamps, 7 entrances |
| Service lane `hk026:proposed_surface:central_service_lane` | 6 m | 0.1 m / 0 % | service walk | service / service | 1 sump | 2 loading doors, 3 vents, 3 low lamps, no neon, no glazing |

- **Landmark axis**: x=-55 from the hero edge to the MOTEL blade at z=171. No parcel on the axis is raised above 0.1 m. The north end opens to the R3 forecourt at z=183; south end is the hero edge at z=128.
- **Wetness stays local**: 8 patches only (3 hotel street, 1 service sump, 1 R3 gutter, 3 retained hero stopping points). Roughness 0.10-0.22; no mirror material on a facade or across every surface.
- **Detail concentration**: C1 south mouth, C2 opposed sign pair, C3 north forecourt, C4 loading recess, C5 R3/terrace corner, C6 R1 corner, C7 tram stop, C8 LKF mouth, C9 garage apron, C10 editor void.
- **Back lane restraint**: 2 loading doors, 6 vents and 3 lamps; no illuminated board on the blank service wall. The only flush plate reads `LOADING`.
- **Reserved voids**: R1/R2/R3/P3 swept corridors, the 6 m lane, the 10 m street, the public terrace, the +6 m arcade stair and a 10x10 m void around editor id `lot:0:1:0` at (69.8, 167.1).

## 14. Preserved anchors

- Source: `crates/GTCSA/src/main.rs#w4_ledger` v2, read-only. **100 rows, 12 kinds, 100 unique ids, 0 moved, 0 rebound, 0 retired.**
- Kinds: mission_start 4, mission_stage 12, mission_finish 4, marker 14, interaction_volume 3, npc_spawn 4, cohort_origin 6, patrol_waypoint 41, cleanup_bound 6, active_mission 4, save_id 1, editor_override 1.
- Full id list: [anchors_preserved.json](../../../../../../captures/v026/central/anchors_preserved.json). Every id is asserted to exist in `main.rs#w4_ledger` by `verify.py`.
- CPU ledger hook: `[w4] hook stages_ok=true patrol=41/41 mission=11 editor=1 catalogue_only=10 layout=layout-eb792024241a38ee unresolved=0`.
- No mission, marker, NPC, cohort, patrol, cleanup, save or editor anchor was moved. No new mission door was invented; ordinary parcel doors are named `hk026:door:central:*`, not ledger ids.

## 15. Playable proof (plan line 130)

Route: hero block -> hotel street -> pass service door -> R2. 7 stations, 430.8 m, level 0.1 m. Replay: [route_replay.json](../../../../../../captures/v026/central/route_replay.json) · [route_replay.png](../../../../../../captures/v026/central/route_replay.png).

| step | CPU evidence | in-engine result |
|---|---|---|
| current mission | **PASS** `modes::gta::tests::mission_walks_offered_active_and_completed_phases` | environment-skipped, no GPU/audio/input: no rendered mission walk |
| arrest | **PASS** `police_contact_host_tests::compliant_one_star_player_is_arrested_once_and_respawned_once` | environment-skipped: no rendered police encounter or arrest frame |
| vehicle entry | **PASS** `vehicles::registry::tests::parked_supercar_is_enterable` | environment-skipped: no rendered F-key entry, drive or re-entry |

The route enters the hotel street at S1 (-55,128), passes the service loading door at (-104,146) on the S5 leg without entering it, and reaches the signed sw-central R2 port at S6 (-128,-12). Both street ends are captured as poses `D2-END-SOUTH` and `D2-END-NORTH`; both are environment-skipped on this host. Details: [playable_proof.json](../../../../../../captures/v026/central/playable_proof.json).

## 16. Precision pose manifest

Pose file: [pose_manifest.json](../../../../../../captures/v026/central/pose_manifest.json). All engine poses are environment-skipped; the CPU vector sheet is not a rendered frame.

| pose | pos | yaw / pitch | purpose | status |
|---|---|---|---|---|
| `D2-AX-NIGHT` | `[-55.0, 1.65, 132.0]` | 0.0 / 0.02 | axial night street | GPU skipped; command in manifest |
| `D2-EYE-LEVEL` | `[-58.0, 1.65, 150.0]` | 0.10 / 0.0 | pedestrian eye height | GPU skipped |
| `D2-REVERSE` | `[-55.0, 1.65, 183.0]` | 3.1416 / 0.02 | reverse view | GPU skipped |
| `D2-END-SOUTH` | `[-55.0, 1.65, 127.5]` | 0.0 / 0.02 | south street end | GPU skipped |
| `D2-END-NORTH` | `[-55.0, 1.65, 180.0]` | 3.1416 / 0.02 | north street end | GPU skipped |
| `D2-SERVICE-REVERSE` | `[-99.0, 1.65, 170.0]` | 3.1416 / 0.0 | dim lane reverse | GPU skipped |
| `D2-SIGNS-ON` | same as AX | same | sign pair on | GPU skipped |
| `D2-SIGNS-OFF` | same as AX | same | sign emission off | **blocked**: 5d4e42f has no sign-emission-off flag; nearest diagnostic is `--debug-view emission` |

Both street ends are drawn in [street_ends.png](../../../../../../captures/v026/central/street_ends.png). A GPU host can run the exact commands in the manifest; this sandbox has no `/dev/dri`, `vulkaninfo`, Vulkan ICD or audio device.

## 17. Cost table

Prototype estimate from the W3 pilot kit census, not a compiled-mesh measurement.

| chunk | high tris | HLOD tris | new high batches |
|---|---|---|---|
| `-1,-2` | 3,480 | 144 | 3 |
| `0,-2` | 3,780 | 144 | 0 (replaces existing lot submissions) |
| `-1,-1` | 0 | 0 | 0 |
| `0,-1` | 0 | 0 | 0 |
| `-1,0` | 0 | 0 | 0 |
| `0,0` | 0 | 0 | 0 |
| `-1,1` | 6,036 | 216 | 5 |
| `0,1` | 4,800 | 216 | 2 |
| **total** | **18,096** | **720** | **10** |

Budgets: 64 high-batch submissions and 1,500 HLOD triangles per parcel. Max HLOD per assignment is 48 tris; 10 new batches; no new material, shader or bitmap. Full table: [cost.json](../../../../../../captures/v026/central/cost.json).

## 18. Port signature diff and verify

| port | changed fields | unchanged |
|---|---|---|
| `central-admiralty:road` | `status`, `signed_by`, `signed_at` | pos, tangent, yaw_deg, grade_pct, clear_width_m, mode, owner, affected, surface, crossing test |
| `central-mid-levels:walk-primary` | `status`, `signed_by`, `signed_at` | same |

`ports.json` revision 2 is the source; `district.json` copies it in order. Machine diff: [port_signature_diff.json](../../../../../../captures/v026/central/port_signature_diff.json). `verify.py` output: [verify_output.txt](../../../../../../captures/v026/central/verify_output.txt) — **139 checks, 0 failed** (baseline 90; 16 new copy checks; 33 detail checks).

## 19. Environment-skip list and handoff bundle

Environment-skipped: every engine-rendered capture (axis, eye level, reverse, both street ends, service reverse, signs on/off), the integrated mission walk, the arrest sequence, the vehicle entry drive, audio and the packaged run. Reason: no `/dev/dri`, no `vulkaninfo`, no Vulkan ICD, no audio device. CPU evidence is the five passing tests above plus the CPU vector sheets; nothing is reported as a rendered frame.

Handoff bundle: `captures/v026/central/handoff/v026-w3-d2-central.bundle`, prerequisite `5d4e42f47e202809594ef758c18589cfd44e5682`; its SHA-256 and `git bundle verify` output are written beside it as `bundle.sha256` and `bundle_verify.txt`.

## 20. v0.2.7 Wave 2 — D2 frontage compliance (hero chunks as control)

- Branch: `v027/w2-d2-central`, cut from `v027/w1-integration-2` = `f3c4ca4` (`f3c4ca411d1c57b20c4eefe9045d1708f21e6ea3`). The v0.2.7 contract documents `docs/v0.2.7-surface-ownership.md`, `docs/v0.2.7-road-reconciliation.md` and `docs/v0.2.7-architecture-audit.md` are present on this base.
- Scope: `districts/central/**` only. No street, port, spine, hero or engine change. The four authored hero chunks are control and are not edited.
- Evidence: [compliance_metrics.json](../../../../../../captures/v027/central/compliance_metrics.json), [hero_control_intersection.json](../../../../../../captures/v027/central/hero_control_intersection.json), [verify_output.txt](../../../../../../captures/v027/central/verify_output.txt).

### 20.1 Chunk compliance

| chunk | role | geometry_unchanged | parcels | frontage bands m | served m | doors | level changes | status |
|---|---|---|---|---|---|---|---|---|
| `hk026:chunk:-1,-2` | audited | no | 2 | 138.0 | 88.0 (63.77%) | 5 | 0 | compliant |
| `hk026:chunk:0,-2` | audited | no | 0 | 0.0 | 0.0 | 0 | 0 | **blocked** — no district parcel (D2-B1) |
| `hk026:chunk:-1,-1` | **control** | **yes** | 0 | 0.0 | — | 0 | 0 | authored hero, dressing-only |
| `hk026:chunk:0,-1` | **control** | **yes** | 0 | 0.0 | — | 0 | 0 | authored hero, dressing-only |
| `hk026:chunk:-1,0` | **control** | **yes** | 0 | 0.0 | — | 0 | 0 | authored hero, dressing-only |
| `hk026:chunk:0,0` | **control** | **yes** | 0 | 0.0 | — | 0 | 0 | authored hero, dressing-only |
| `hk026:chunk:-1,1` | audited | no | 3 | 122.0 | 86.0 (70.49%) | 9 | 0 | compliant |
| `hk026:chunk:0,1` | audited | no | 1 | 46.0 | 46.0 (100%) | 5 | 1 | compliant |

Hero control proof: envelope x[-128,128) × z[-128,128). Every parcel, door socket, frontage band, open space and proposed street was tested against it; **0 positive-area intersections**, evidence digest in `hero_control_intersection.json`. The four hero rows stay `retained` / `retained_dressing_only` with zero recipes and unchanged 128 m rects, and mirror the W0 `surfaces/surfaces.json#hero_controls` rows (`geometry_unchanged: true`, `surfaces_emitted: false`, owner `w0`/`d2`).

### 20.2 Parcel audit (non-hero)

| parcel | chunk | frontage surface | build-to m | support y m | recipe | doors | party walls |
|---|---|---|---|---|---|---|---|
| `hotel_podium_west` | -1,1 | commercial-street west walk; service-lane east walk | 0.0 | 0.1 | `crescent_podium` | 3 | none |
| `hotel_podium_east` | -1,1 | commercial-street east walk | 0.0 | 0.1 | `crescent_podium` | 4 | none |
| `service_block_west` | -1,1 | service-lane west walk | 0.0 | 0.1 | `recessed_service_base` | 2 | none |
| `r1_north_podium` | -1,-2 | r1 hero-seam walk | 0.0 | 0.1 | `stepped_terrace` | 3 | none |
| `waterfront_service_yard` | -1,-2 | waterfront service apron | 0.0 | 0.1 | `recessed_service_base` | 2 | none |
| `north_arcade_block` | 0,1 | r3 terrace plaza (46 m of a 60 m face) | 0.0 | 0.1 / 6.0 | `stepped_terrace` | 5 | none |

Every remaining edge is declared as `rear`, `service`, `seam_setback` or `district_edge` with a measured setback; the four edges of each parcel are fully accounted for (perimeter check ≤ 0.25 m). No two parcels share a party wall, and the audit asserts that none exists; existing v023 lots stacked over a parcel (ten footprints) are recorded as `base_under_existing_tower` massing, not a second ground owner.

### 20.3 Data fixes applied (district data only)

1. `service_block_west` east face moved from x=-104 to x=-102 (2 m) onto the service-lane west walk; area 520 → 572 m²; doors and vents moved with the face.
2. `north_arcade_block` north face moved from z=184 to z=186 (2 m) onto the r3 terrace plaza; area 3120 → 3240 m²; its five entrances are on the plaza face (the three west doors moved; the west/east faces are rear walls).
3. `waterfront_service_yard` east face trimmed from x=-44 to x=-50 so the new service apron clears lot `v023/lot/-1,-2/1`; area 2880 → 2640 m².
4. Commercial street and service lane now declare explicit sections: 2 m + 6 m + 2 m walks/carriageway and 1 m + 4 m + 1 m service walks, all at 0.1 m.
5. Two named owned ground surfaces added: `r1_hero_seam_walk` (576 m²) and `waterfront_yard_apron` (963.288 m², clamped to the sampled R1 offset).
6. `frontage_on` corrected from trunk edges to the surfaces actually touched; `r1_north_podium` door normals corrected to face outward (+Z); all 19 doors are now recorded as top-level `door_sockets` with surface, level and same-level flag.

### 20.4 Before / after metrics (four non-hero chunks)

| chunk | served frontage before → after | longest blank before → after (public / service) | doors before → after | fallback ground before → after | silhouettes |
|---|---|---|---|---|---|
| -1,-2 | 22.66% → **63.77%** | 78.0 → **0.0 / 0.0** | 3 → **5** | 62.74% → **37.34%** | 3 |
| 0,-2 | 7.03% → **7.03%** (no parcel) | 68.0 → **68.0** (no parcel) | 3 → **0** | 71.73% → **71.73%** | 2 |
| -1,1 | 7.03% → **70.49%** | 80.0 → **0.0 / 26.0** | 3 → **9** | 67.86% → **46.06%** | 5 |
| 0,1 | 13.28% → **100.0%** | 76.0 → **0.0 / 0.0** | 2 → **5** | 57.87% → **38.78%** | 4 |

District totals after audit: 306.0 m frontage bands, 220.0 m served (71.90%), 19 doors, 1 level change, 9 distinct silhouettes. "Before" is the measured `v024_world_fixture.json#frontage base` row; "after" is recomputed from the audited data by `verify.py` (1 m fallback grid, served rule in `compliance.rules`). The 26.0 m service blank is the hotel rear wall on the service lane, which deliberately has no door (AC units only).

### 20.5 Hotel street and service lane

| item | hotel street | service lane |
|---|---|---|
| width / level / grade | 10 m / 0.1 m / 0% | 6 m / 0.1 m / 0% |
| section | 2 m walk + 6 m carriageway + 2 m walk | 1 m service walk + 4 m lane + 1 m service walk |
| frontage / doors | 70 m / 7 doors, all same level | 52 m / 2 loading doors, all same level |
| detail | 6 lamps, 3 wet patches, red/blue sign pair, MOTEL axis at x=-55 | 3 lamps, 1 sump, 3 block vents, no glazing, no signs |

### 20.6 Gate

| check | result |
|---|---|
| `python3 tools/validate_plan_v0217.py` | OK (1 pre-existing pedestrian grade-break warning at `central-mid-levels:walk-primary`, unrelated) |
| `python3 tools/export_plan_v0217_svg.py --check` | OK, 11 files byte-identical |
| `python3 verify.py` | **235 checks, 0 failed** |

No `gate_release`, no `gate_full`, no engine capture and no tag. This host has no `/dev/dri`, no `vulkaninfo` and no Vulkan ICD, so every engine-rendered check is still environment-skipped; this section is structural CPU evidence only.

### 20.7 Blockers for the city-wide frontage generator

- **D2-B1 (`0,-2`)** — no district parcel exists; frontage can only be derived from the six v023 lots. Needs a W0/W1 decision, not a D2 edit.
- **D2-B2 (R3 rear edges)** — R3 is diagonal while the parcel rear faces are axis-aligned, so R3-facing rear setbacks run 9.1–16.7 m beyond the reserved walk. These are named setbacks; the generator must not emit shopfronts on them.
- **D2-B3 (plaza/lot overlap)** — the authored `r3_terrace_plaza` polygon overlaps retained lots `v023/lot/0,1/3` and `v023/lot/0,1/7`. A cut decision is required before generating plaza frontage.
- **D2-B4 (base-under-tower stacking)** — ten existing-lot footprints overlap the new parcels (13.2–716.3 m²). The generator must treat the parcel as ground owner and the lot as vertical massing, or it will emit duplicate exposed owners.
- **Bundle base** — the handoff is a thin bundle whose prerequisite is `f3c4ca4`, so it fetches onto `v027/w1-integration-2`; it is verified in a fresh repository that holds that prerequisite.
