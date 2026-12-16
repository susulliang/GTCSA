# Sheung Wan (D1) — v0.2.6 Wave 2 lane P9 contract-gate submission

- Branch: `v026/w2-districts`, base freeze commit `5401be0db8f42f17f9483bd250e050bacfb51c34` (branch `origin/v026/w2-w0`)
- Directory: `assets/maps/hk_downtown/plan_v026/districts/sheung_wan/`
- Gate: contract only. Detailing, materials and surveyed measurements wait for the playable gate.
- Environment: no `/dev/dri`, no `vulkaninfo`, no GPU/Vulkan in this sandbox. Every capture here is a CPU vector greybox; no frame was rendered by the engine.

## 1. Reference log

| field | value |
|---|---|
| filename | `target_look/targetlook1.tiff` |
| sha256 | `dd2b765ca835bdc3f7fd75a27ac39bcbfded4d8b82c9efc2043e9b2cb6e34424` |
| provenance | `team_supplied_district_look` |
| authoritative plan | no |
| visible fact | High-angle night view: mustard-yellow stall roofs form a continuous band under three or more crossing strings of red lanterns and black cable spans; a central mast and an upper gallery edge frame a wet aisle that stays visible between the bays. |
| inference | The aisle is the legible spine, not the stall roofs; three overhead layers can coexist if the aisle stays straight and the lantern field hangs above head height. |
| resulting design / test | Put two market-bay clusters with a 6 m clear aisle off R2, hang the lantern field at +4.5 m over the aisle, and test that the aisle reads from the +6 m gallery pose with three overhead layers in frame, plus a ground reverse view. |
| camera pose | pos `[-278.00, 6.00, -112.00]`, yaw `-0.4` rad, pitch `-0.2` rad, fov `60.0`° |
| camera note | Proposed gallery pose; unshot because this sandbox has no GPU/Vulkan. |
| reverse pose | pos `[-262.00, 1.70, -18.00]`, yaw `-2.42` rad, pitch `0.0` rad |

Reproduce the pose on a GPU host:

```
cargo run --release -p GTCSA -- --cam-pos -278.0,6.0,-112.0 --cam-yaw -0.4 --cam-pitch -0.2 --screenshot sheung_wan_ref.png
```

`target_look/city_plan.png` is a third-party Night City mood reference only. It was not traced and no boundary, coordinate, port or grade here comes from it. No image bytes are copied into this submission.

## 2. Footprint overlay

- Owned footprint (half-open): x[-384,-128) × z[-256,256)
- Frozen chunk count: **8** — matches `spines.json` district `hk026:district:sheung_wan` (8 chunks) and the committed graph.

| chunk | coord | disposition | reason |
|---|---|---|---|
| `hk026:chunk:-3,-2` | -3,-2 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:-2,-2` | -2,-2 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:-3,-1` | -3,-1 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:-2,-1` | -2,-1 | `retained` | Signed D5 Des Voeux seam: W3 leaves parcels, covered frontage and street sockets unchanged. |
| `hk026:chunk:-3,0` | -3,0 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:-2,0` | -2,0 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:-3,1` | -3,1 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |
| `hk026:chunk:-2,1` | -2,1 | `reworked` | Lowland district block rebuilt against R1-R3, its signed border ports and the reference hierarchy. |

Overlay: [overlay.svg](overlay.svg) · [overlay.png](overlay.png)

## 3. Block plan

5 parcels, 1 open space, 6 exclusions. Every parcel is checked against the ground corridor (carriageway half width + 3 m walk for road/tram, + 1 m for walk/stair) and against every other parcel.

| parcel | use | polygon XZ | area m² | levels m | silhouette | frontage | doors |
|---|---|---|---|---|---|---|---|
| `market_bay_west` | market_bays | [[-220, -84], [-188, -84], [-188, -66], [-220, -66]] | 576 | [0.1] | `stall_canopy` | `R2`, `P2` | 6 |
| `market_bay_north` | market_bays | [[-262, -124], [-214, -124], [-214, -96], [-262, -96]] | 1344 | [0.1] | `stall_canopy` | `P2` | 8 |
| `service_podium_a` | service_podium | [[-270, 44], [-228, 44], [-228, 92], [-270, 92]] | 2016 | [0.1, 6.0] | `stepped_service_podium` | `R4` | 3 |
| `service_podium_b` | service_podium | [[-220, 56], [-178, 56], [-178, 104], [-220, 104]] | 2016 | [0.1, 6.0] | `stepped_service_podium` | `R4` | 3 |
| `market_edge_podium` | market_edge_commercial | [[-168, 44], [-136, 44], [-136, 100], [-168, 100]] | 1792 | [0.1] | `recessed_service_base` | `walk_sw_central_market` | 4 |

Parcel reasons:

- `market_bay_west` — Small stall cluster 15.5 m off R2 and 13.6 m from P2; keeps the R2 sightline and the Des Voeux seam clear.
- `market_bay_north` — Second bay cluster north of P2; forms the west side of the market court without touching the retained Des Voeux chunk.
- `service_podium_a` — West service podium on R4 with a +6 m gallery; the skewed link to podium B leaves an 8 m delivery alley.
- `service_podium_b` — East service podium; its door faces the delivery alley and the +6 m link from podium A.
- `market_edge_podium` — Low commercial edge facing the D1/D2 market walk; no height added so the hero skyline east of x=-128 stays readable.

Open space:

- `market_court` — [[-262, -96], [-220, -96], [-220, -70], [-262, -70]], 1092 m² at 0.1 m. Market court enclosed by the north bay cluster (z=-96) and the west bay cluster (x=-220); 15 m clear of the R2/R4/T1 corridor and no through street.

Exclusions:

| kind | ref | reason |
|---|---|---|
| `chunk` | `hk026:chunk:-2,-1` | Retained Des Voeux seam: parcels, covered frontage and street sockets stay unchanged. |
| `swept_corridor` | `hk026:edge:R1` | Waterfront trunk reservation: 20 m carriageway plus 3 m walk each side. |
| `swept_corridor` | `hk026:edge:R2` | Tram arterial reservation: 20 m carriageway plus 3 m walk each side; the curved Des Voeux seam is kept clear. |
| `swept_corridor` | `hk026:edge:R3` | Inner urban trunk reservation: 16 m carriageway plus 3 m walk each side. |
| `swept_corridor` | `hk026:edge:R4` | West ascent reservation: 9 m carriageway plus 3 m walk each side. |
| `swept_corridor` | `hk026:edge:P2` | Pedestrian circuit reservation: 3.6 m clear width. |

## 4. Profile

- Route: `d1_market_circuit`
- Surfaces: `hk026:surface:P2`, `hk026:surface:R2`, `hk026:surface:R4`
- P2 is flat at the 0.1 m datum. The only level change is the +6 m gallery, reached by a proposed 24 m stair from the P2 west landing (24.6 %, within the 60 % stair limit). R2, R4 and P2 stay at grade.

| from | y m | to | y m | via | mode | run m | avg grade % | max grade % | limit % | width m | source |
|---|---|---|---|---|---|---|---|---|---|---|---|
| ground | 0.1 | terrace | 6.0 | proposed gallery stair at the P2 west landing | `stair` | 24.00 | 24.60 | 24.60 | 60 | 2.40 | proposed |

## 5. Neighbour ports

### `hk026:port:sw-central:road`

| field | value |
|---|---|
| pair_id | `hk026:pair:sw-central` |
| edge_id | `hk026:edge:R2` |
| mode / level | `road` / `ground` |
| station_m | 288.5563 |
| pos (XYZ) | [-128.00, 0.10, -12.00] |
| tangent | [0.992278, 0.000000, -0.124035] |
| yaw_deg | -7.125 |
| grade_pct | 0.0 (limit 12) |
| clear_width_m | 20.0 (min 4) |
| surface_id / kind | `hk026:surface:R2` / `ribbon` |
| owner → affected | `sheung_wan` → `central` |
| status / signed_by | `proposed` / `null` |
| replaced_by | `null` |
| crossing_test_id | `HK026-PORT-SW_CENTRAL-ROAD` |

Both-side crossing test — march the frozen edge 12 m either side of the port station at 0.05 m, interpolate the border-plane crossing, compare with the signed sample, then repeat reversed:

- **owner → neighbour**: from `[-139.9073, 0.1, -10.5116]` (sheung_wan) at yaw -7.776° over 24.00 m to `[-116.1295, 0.1, -13.7586]` (central). Crossing at station 0.0000 m from the signed station, position delta 0.0000 m, along-border offset 0.0000 m, surface `hk026:surface:R2`, level `ground`, grade 0.0000 %, rise 0.000 m vs 0.000 m, clear width 20.00 m → **PASS**
- **neighbour → owner**: from `[-116.1295, 0.1, -13.7586]` (central) at yaw 172.224° over 24.00 m to `[-139.9073, 0.1, -10.5116]` (sheung_wan). Crossing at station 0.0000 m from the signed station, position delta 0.0000 m, along-border offset 0.0000 m, surface `hk026:surface:R2`, level `ground`, grade 0.0000 %, rise 0.000 m vs -0.000 m, clear width 20.00 m → **PASS**

Verdict: **pass**, symmetric (yaw reversed within 1e-6°): **True**. Resample of the frozen edge reproduces the signed sample: pos Δ 0.000000 m, yaw Δ 0.000016°, grade Δ 0.000000 % — inside the 0.25 m / 0.05 m / 0.05 % tolerances.

### `hk026:port:sheung-wan-mid-levels:road`

| field | value |
|---|---|
| pair_id | `hk026:pair:sheung-wan-mid-levels` |
| edge_id | `hk026:edge:R4` |
| mode / level | `road` / `terrace` |
| station_m | 679.8367 |
| pos (XYZ) | [-256.23, 2.57, 256.00] |
| tangent | [-0.804166, 0.031837, 0.593551] |
| yaw_deg | 143.5691 |
| grade_pct | 3.1853 (limit 12) |
| clear_width_m | 9.0 (min 4) |
| surface_id / kind | `hk026:surface:R4` / `ribbon` |
| owner → affected | `sheung_wan` → `mid_levels` |
| status / signed_by | `proposed` / `null` |
| replaced_by | `null` |
| crossing_test_id | `HK026-PORT-SHEUNG_WAN_MID_LEVELS-ROAD` |

Both-side crossing test — march the frozen edge 12 m either side of the port station at 0.05 m, interpolate the border-plane crossing, compare with the signed sample, then repeat reversed:

- **owner → neighbour**: from `[-246.5709, 2.1851, 248.8738]` (sheung_wan) at yaw 143.5691° over 24.00 m to `[-266.4008, 2.8956, 262.1198]` (mid_levels). Crossing at station 0.0000 m from the signed station, position delta 0.0000 m, along-border offset 0.0000 m, surface `hk026:surface:R4`, level `terrace`, grade 3.1853 %, rise 0.711 m vs 0.710 m, clear width 9.00 m → **PASS**
- **neighbour → owner**: from `[-266.4008, 2.8956, 262.1198]` (mid_levels) at yaw -36.4309° over 24.00 m to `[-246.5709, 2.1851, 248.8738]` (sheung_wan). Crossing at station 0.0000 m from the signed station, position delta 0.0000 m, along-border offset 0.0000 m, surface `hk026:surface:R4`, level `terrace`, grade 3.1853 %, rise -0.711 m vs -0.710 m, clear width 9.00 m → **PASS**

Verdict: **pass**, symmetric (yaw reversed within 1e-6°): **True**. Resample of the frozen edge reproduces the signed sample: pos Δ 0.000008 m, yaw Δ 0.000042°, grade Δ 0.000000 % — inside the 0.25 m / 0.05 m / 0.05 % tolerances.

## 6. Greybox route capture

Mode `walk`, 7 stations, 308 m total. Captures: [route_capture.svg](route_capture.svg) · [route_capture.png](route_capture.png) · [route_capture.json](route_capture.json).

| # | XZ | station m | level m | leg | camera `--cam-pos` | `--cam-yaw` |
|---|---|---|---|---|---|---|
| S0 | [-262, -18] | 0.0 | 0.10 | `start` | `[-262, 1.8, -18]` | `-2.9675` |
| S1 | [-278, -109] | 92.4 | 0.10 | `walk` | `[-278, 1.8, -109]` | `0.8885` |
| S2 | [-262, -96] | 113.0 | 0.10 | `walk` | `[-262, 1.8, -96]` | `0.6747` |
| S3 | [-238, -66] | 151.4 | 0.10 | `walk` | `[-238, 1.8, -66]` | `1.0335` |
| S4 | [-191, -38] | 206.1 | 0.10 | `walk` | `[-191, 1.8, -38]` | `0.8921` |
| S5 | [-160, -13] | 245.9 | 0.10 | `walk` | `[-160, 1.8, -13]` | `0.3985` |
| S6 | [-136, 44] | 307.7 | 0.10 | `walk` | `[-136, 1.8, 44]` | `0.3985` |

Tram frontage -> market bay west -> market court -> P2 -> R2 return -> market edge podium. Gallery loop at +6 m from the P2 west landing.

The greybox was walked/driven as a CPU vector pass: station spacing, level per station and the traversal of every leg were checked against the frozen edges. It was not walked in the engine, because this sandbox has no GPU/Vulkan surface; every row above can be re-shot with the listed `--cam-pos` / `--cam-yaw` on a GPU host.

## 7. Measured baseline

| metric | before (measured) | after (proposed) | source |
|---|---|---|---|
| longest blank eligible frontage (m) | 96.0 | 28.0 | v024_world_fixture.json#frontage max(longest_blank_m) over the district chunks |
| frontage served by doors or active uses (%) | 19.92 | 48.0 | v024_world_fixture.json#frontage 100*sum(covered_frontage_m)/sum(buildable_frontage_m) over the district chunks |
| playable level changes | 0 | 1 | metamap.json nodes at y>=0.5 m excluding named flyovers |
| distinct silhouettes | 5 | 8 | building_lots.json archetypes over the district chunks plus the parcel silhouettes that replace covered lots |
| public dead ends | 1 | 0 | metamap.json lane nodes of degree 1 inside the district, map-edge stubs excluded |

## 8. District obligations

| requirement | how this block plan meets it |
|---|---|
| market bays off R2 | two bay clusters at 15.5 m and 30+ m off R2 with a 6 m aisle |
| skewed links between service podiums | one +6 m skewed door-to-door link across the 8 m delivery alley |
| quieter delivery alley | 8 m alley between service podium A and B, service-only lighting |
| P2 pedestrian circuit | P2 kept as the circuit spine; the market court and bay clusters connect to both ends |
| curved Des Voeux seam clear | retained chunk -2,-1; no parcel or deck within it |
| Option B P2 replaces Option A P2 (~60 m apart) | Option B used; mean A/B vertex-to-polyline separation 65.2 m (start 98.4 m, end 18.0 m); replaced_by hk026:edge:P2 |

## 9. Local verification

`python3 verify.py` recomputes the footprint, chunk count, parcel areas and clearances, the profile grades, both port samples with both-side crossing tests, and the route stations from the frozen `spines.json` / `ports.json`. Last run: **81 checks, PASS**.

## 10. Open items for W0 / W1

- No change is requested to the shared `plan_v026/{schema,ports,spines}.json`. The eight-row D-survey reconciliation table is filed in `../mid_levels/w0_port_reconciliation.json`.

