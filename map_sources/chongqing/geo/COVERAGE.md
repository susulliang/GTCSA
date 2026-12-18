# Coverage report — Chongqing CBD geo layer

All numbers below are produced by `scripts/normalize_chongqing.py` and stored
machine-readably in `normalized/coverage_stats.json` (same values, plus file
hashes). Regenerate with `python3 scripts/normalize_chongqing.py`.

## 1. Area of interest

| | |
|---|---|
| sub-areas | Yuzhong core (Jiefangbei/Hongyadong/Chaotianmen), Yuzhong west (Liziba/Eling/Caiyuanba), Jiangbeizui, Danzishi |
| bbox (WGS84) | 29.548 – 29.594 N, 106.538 – 106.612 E |
| size | 7.17 km E-W × 5.10 km N-S |
| populated chunks | 2 089 of 128 m cells = 34.23 km² |
| water inside the AOI | 5.92 km² (17.3 %) |
| land | 28.31 km² |
| chunks with lanes / buildings | 1 426 / 658 |
| water-dominated chunks (> 5 000 m² water) | 393 |

### Extraction funnel

The municipality extract is 34.6 MB (5 604 942 nodes, 272 730 ways, 7 898
relations, SHA-256 `ac1de0d1…b991f1ee`). Clipping to the AOI with a 60 m edge
buffer keeps:

| | municipality | AOI extract |
|---|---|---|
| ways | 272 730 | 6 988 |
| nodes | 5 604 942 | 56 613 (50 985 referenced + 1 740 tagged POIs) |
| assembled areas | 77 061 | 2 939 |
| relations | 7 898 | 51 |

Of the 2 939 assembled AOI areas: 2 427 multipolygon buildings, 436 land-use,
24 boundary, 44 parking, 8 water. The clipped PBF is 408 KiB (ODbL).

## 2. Road network

| layer | count |
|---|---|
| highway ways in the extract | 3 547 |
| walk-only ways (`steps`, `footway`, `path`, `pedestrian`) | 1 347 (38.0 %) |
| directed lanes published | 10 875 |
| graph nodes | 5 324 |
| junctions (undirected degree ≥ 3) | 1 707 |
| signalised junctions (OSM `highway=traffic_signals` within 25 m) | 17 |
| lane length (one direction per lane) | 1 001 km |
| bridge-tagged ways | 368 |
| tunnel-tagged ways | 211 |

Lane length by contract class:

| class | lane-km |
|---|---|
| `steep_alley` (stairs/pedestrian) | 143.9 |
| `side_street` | 191.5 |
| `urban_main` | 84.2 |
| `elevated_flyover` (bridges/tunnels ≥ 120 m + monorail) | 59.2 |
| `waterfront_highway` (motorway/trunk) | 21.8 |

Tag completeness (share of highway ways):

| tag | tagged | note |
|---|---|---|
| `oneway` | 38.3 % | the rest modelled as two-way |
| `lanes` | 14.0 % | the rest use the class default |
| `width` | 0.1 % | carriageway width falls back to `lanes × 3.25 m`, then to the class default |
| `maxspeed` | 1.4 % | speed falls back to the class default |
| `name` | 28.7 % | 283 named streets in `street_reference` |

## 3. Buildings and height coverage

This is the weakest layer of Chinese OSM and the number that matters most for
massing.

| metric | value |
|---|---|
| parcels | 4 805 |
| footprint area | 4.08 km² (14.4 % of land) |
| median footprint | 466 m² |
| named | 454 (9.4 %) |
| **observed height (`height`)** | **80 (1.7 %)** |
| **observed storeys (`building:levels`)** | **784 (16.3 %)** |
| **share with an observed height** | **18.0 % of parcels, 17.9 % by footprint area** |
| estimated (`district_median_estimate`) | 3 941 (82.0 %) |
| height range (after estimation) | 3.2 m min, 28.8 m median, 350 m max |

Height distribution of the published lots:

| band | parcels |
|---|---|
| < 10 m | 496 |
| 10 – 20 m | 965 |
| 20 – 35 m | 1 932 |
| 35 – 60 m | 1 224 |
| 60 – 100 m | 68 |
| 100 – 200 m | 68 |
| ≥ 200 m | 52 |

`building=*` distribution → archetypes (after the height refinement):

| archetype | parcels |
|---|---|
| `mid_rise_residential` | 3 930 |
| `alley_shophouse` | 510 |
| `glass_curtain_wall_tower` | 135 |
| `neon_cyber_arcade` | 120 |
| `colonial_bank_colonnade` | 60 |
| `elevated_flyover_pylon` | 28 |
| `steel_glass_footbridge` | 16 |
| `tong_lau_shophouse` | 4 |
| `waterfront_warehouse` | 2 |

Per sub-area: Yuzhong west 2 041, Jiefangbei 1 384, south bank 783,
Jiangbeizui 363, Danzishi 234.

## 4. Water, land use, boundaries

| layer | value |
|---|---|
| water bodies | 7 (6.36 km²) — 长江 4.35 km², 嘉陵江 1.96 km², plus 5 ponds/canals (3 named by nearest river centreline, 2 unnamed) |
| land use polygons | 411 (3.35 km² forest in two polygons, 141 residential, 64 commercial, 57 sports pitches, 42 parks, 29 grass, 28 construction, 10 retail/industrial/railway, …) |
| administrative areas | 24 — 渝中区 10.89 km², 南岸区 14.48 km², 两江新区 11.19 km² at `admin_level=6`; 21 street/town units at `admin_level=8` (解放碑, 朝天门, 江北城, 弹子石, 龙门浩, 菜园坝, 大溪沟, 两路口, 七星岗, …) |
| AOI union polygon | published in `chongqing_boundary.json → aoi.polygon` |

## 5. Landmarks and transit

| layer | value |
|---|---|
| landmarks | 41 — 32 towers, 4 landmarks, 2 bridges, 1 monument, 1 park, 1 station |
| tallest mapped | 重庆环球金融中心 (Chongqing World Financial Center) 340 m, 重庆来福士 T3N/T4N 350 m |
| curated landmark matches | 7 of 10 resolved to the right OSM element by name *and* type (洪崖洞, 抗战胜利纪功碑暨人民解放纪念碑, 朝天门13码头, 重庆来福士广场, 重庆大剧院, 东水门大桥, 千厮门大桥); 鹅岭公园, 李子坝站 and 弹子石老街 keep their authored reference point and are listed in the gap list |
| transit line ways | 121 — monorail 19 (2 号线 Liziba corridor, 3 号线 river crossing), metro 102 |
| transit line length | 89.9 km of centreline inside the AOI (both tracks of each tunnel counted) |
| stations / entrances | 58 — 11 `railway=station`, 47 `subway_entrance` |
| parked-vehicle anchors | 41 (OSM `amenity=parking` nodes and areas) |

## 6. Elevation

| | |
|---|---|
| source | Copernicus DEM GLO-30 (1 arc-second DSM) |
| grid | 240 × 170 cells at 30 m, EPSG:4326 → local metres, 578 nodata cells (outside the crop) |
| range | 167.0 – 575.3 m, mean 259.2 m, σ 81.1 m |
| river surface | ≈ 168 m (2nd percentile) |
| hill tops | ≈ 499 m (98th percentile) |
| relief inside the AOI | 408 m over 7 km — the reason the map needs real terrain, not a plane |

Per-chunk `terrain.{min,max,mean}_y_m` is embedded in every chunk record, so a
chunk mesher can size its geometry without re-reading the grid.

## 7. Known gaps

Each of these is deliberate and reported rather than papered over:

1. **Building heights: 82 % estimated.** Only 80 parcels carry `height` and 784
   carry `building:levels`; the remaining 3 941 get a per-district estimate
   (median of the 9–60 m band, clamped 12–45 m, footprint floors at 400 m² and
   1 200 m²). `height_source` marks every parcel, so a future import with real
   heights can be diffed against this layer instead of replacing it blindly.
   `building:levels=1` appears on 1 080 parcels; above 400 m² it is treated as a
   placeholder, not as a real single-storey building.
2. **Carriageway width is essentially untagged** (0.1 %). Widths are derived
   from `lanes × 3.25 m` or the class default; nothing here can distinguish a
   3.0 m Chongqing lane from a 3.75 m one.
3. **Lane model is one lane per direction.** OSM maps a carriageway, not painted
   lanes, so `left_adjacent_lane`/`right_adjacent_lane` are `null` (the Rust
   validator rejects parallel twins as adjacency) and dual carriageways split
   across two ways become two one-way lanes.
4. **Traffic signals are barely mapped** — 17 signalised junctions in 1 707. The
   rest are uncontrolled in the document; a runtime signal policy will have to
   be authored per class/degree rather than read from OSM.
5. **Terrain is a 30 m DSM.** Canopy and rooftops are in it (street height uses
   the 25th percentile of a 25 m ring to compensate), vertical cliff faces and
   river embankments are aliased, and the 4 km-long peninsula ridge needs
   authored terraces or retaining walls for playable slopes.
6. **Geometry registration.** OSM in China is offset from the local survey
   datum (GCJ-02) by tens of metres in places; no GCJ-02 correction was applied
   because the source is already WGS84 and a fake correction would be worse than
   the offset. Expect landmark and riverbank positions to disagree with any
   GCJ-02 basemap by ~50 m. Three curated landmarks (鹅岭公园, 李子坝站,
   弹子石老街) have no OSM element with a matching name *and* type, so they keep
   their authored reference point instead of being snapped to a same-named
   street.
7. **Buildings are sparse outside the CBD core.** Chongqing's residential
   hillsides and newer estates are largely unmapped: 658 of 2 089 chunks carry
   any parcel, and Jiangbeizui — a tower district in reality — has only 363
   parcels. A playable window in Jiangbeizui would need synthetic infill.
8. **Multipolygon interiors are dropped.** Building and water holes (courtyards,
   islands) are stored in `raw/chongqing_areas.json.gz → inner` but not
   subtracted from areas in the normalized documents.
9. **`building:part` volumes are ignored**, so a podium-plus-tower complex is one
   footprint at the height of its tallest part.
