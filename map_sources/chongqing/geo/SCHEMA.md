# Chongqing CBD geo — schema note

This directory holds the normalized open-geodata source layer for a second
GTCSA city map modelled on the central Chongqing CBD. Nothing here is loaded by
the game yet: the Rust city documents still live in `assets/maps/hk_downtown/`,
which this tree does not touch.

The documents are shaped after the repo's existing map-document contract so the
integration step is a data copy plus a small loader, not a schema migration:

| contract | authority | what this tree publishes |
|---|---|---|
| `CityMetaMap`, schema v3 | `crates/GTCSA/src/metamap/schema.rs`, `assets/maps/hk_downtown/metamap.json` | `normalized/chongqing_metamap.json` |
| `building_lots`, schema v2 | `tools/build_hk_chunks.py`, `assets/maps/hk_downtown/building_lots.json` | `normalized/chongqing_building_lots.json` |

---

## 1. Coordinate frame

The HK city uses a local metric frame in which `x` grows east and `z` grows
south, addressed by floor-based 128 m chunks. Chongqing keeps exactly that
convention:

```text
x_m = (lon - 106.5750) * 96 898.57      # metres east of the AOI centre
z_m = (29.5710 - lat) * 110 845.24      # metres south of the AOI centre
cx  = floor(x_m / 128)
cz  = floor(z_m / 128)
```

`metres_per_degree_*` are the WGS84 radii of curvature evaluated at
`lat0 = 29.5710`, printed in full in the documents' `projection` / `crs`
blocks. Consequences worth knowing:

* The Jialing and Jiangbeizui are at **negative z** (north), the Yangtze and
  Danzishi at **positive z** (south), Jiefangbei near `z ≈ +1 500 m`.
* Chunk `(0, 0)` is the AOI centre; `cx/cz` are negative where the HK map's are
  negative, so `ChunkCoord::from_position` behaves identically.
* Vertical datum is the Copernicus DEM geoid (EGM2008); `y` is metres above it.
  The HK document instead uses `y = 0` as street level and `y = 320` as tower
  headroom; Chongqing uses real elevations (`y ≈ 167..576 m`), and
  `city_bounds.min.y = -8` / `max.y = 320` is kept only as a *relative*
  headroom contract — the integration step must decide whether to re-base `y`
  to the local river level (see §5).

## 2. Documents

| file | contents | shape |
|---|---|---|
| `normalized/chongqing_metamap.json` | city document: chunks, road node/lane graph, junctions, parked spawns, street table | `CityMetaMap` v3 + `extensions` |
| `normalized/chongqing_building_lots.json` | per-chunk building parcels with footprints and heights | `building_lots` v2 + per-lot extensions |
| `normalized/chongqing_water_landuse.json` | Yangtze/Jialing water polygons, land use, parks | `gtcsa.chongqing_water_landuse/1` |
| `normalized/chongqing_landmarks.json` | monuments, towers, stations, viewpoints, curated CBD landmarks | `gtcsa.chongqing_landmarks/1` |
| `normalized/chongqing_transit.json` | monorail/metro line ways and station nodes | `gtcsa.chongqing_transit/1` |
| `normalized/chongqing_boundary.json` | AOI union polygon + OSM administrative district boundaries | `gtcsa.chongqing_boundary/1` |
| `normalized/chongqing_elevation.json` | 30 m elevation grid over the AOI | `gtcsa.chongqing_elevation/1` |
| `normalized/coverage_stats.json` | counts, coverage ratios, gap list, file hashes | `gtcsa.chongqing_coverage/1` |
| `manifest.json` | dataset registry: source URL, licence, attribution, file hashes | `gtcsa.chongqing_geo_manifest/1` |
| `raw/chongqing_aoi.osm.pbf` | clipped OSM extract (nodes/ways) of the AOI | OSM PBF |
| `raw/chongqing_areas.json.gz` | assembled OSM areas (water/land use/boundary/multipolygon buildings) | `gtcsa.chongqing_areas/1` |
| `raw/extract_manifest.json` | source hashes, AOI boxes, element census | — |
| `raw/dem/*.tif` | Copernicus GLO-30 crop of the AOI | GeoTIFF, EPSG:4326 |

`CityMetaMap` in Rust is `#[derive(Deserialize)]` **without**
`deny_unknown_fields`, so every added key is ignored by the current loader: the
metamap document parses as-is with the shipped binary. The added keys are still
namespaced, either as an obvious top-level sibling of the HK document's own
extra keys (`source`, `projection`, `street_reference`, `extensions`) or as
per-record fields prefixed by their source (`osm_*`, `*_source`).

Water bodies are named from the nearest `waterway=river` centreline
(`name_source: "osm_waterway_vote_<n>/<total>"`) because the riverbank
multipolygons in this extract are unnamed: 长江 and 嘉陵江 are recovered that
way, and a body whose boundary vertices do not reach a 60 % majority stays
unnamed rather than guessed.

`chongqing_metamap.json → extensions` documents the whole deviation set in one
place: `contract` (which schema and why extras are safe), `coverage_rule`,
`district_slots`, `lane_representation`, `buildable_m2`, `aoi_subareas`,
`height_estimation`, and `playable_windows` — four chunk-aligned
1 280 × 768 m windows (Jiefangbei/Hongyadong, Jiangbeizui, Danzishi, Liziba) that
match the shipped HK city envelope for a first integration.

## 3. Contract mapping

### chunks

HK emits one entry per cell of the `city_bounds` rectangle. Chongqing's AOI is
four overlapping sub-areas around two rivers, so the document emits **one entry
per 128 m cell that intersects an AOI sub-area polygon**, plus any cell that
actually carries a lane or a parcel (the 60 m extraction buffer can put geometry
just outside a sub-area box; dropping it would break the metamap↔lots join).
`extensions.coverage_rule` states the rule, and each chunk carries
`in_aoi: true|false`. `city_bounds` is the chunk-aligned bounding box of the
emitted cells, so `chunks_x * chunks_z` is an upper bound, not the entry count.
Lane and parcel geometry whose midpoint falls outside the AOI envelope + 150 m is
discarded — a riverbank path or a metro line that merely touches the AOI would
otherwise stretch `city_bounds` across the whole municipality.

Each chunk carries the contract fields `coord`, `district`, `lane_count`,
`building_lots`, plus:

| field | meaning |
|---|---|
| `district_name` | real sub-area (`jiefangbei`, `yuzhong_west`, `jiangbeizui`, `danzishi`, `south_bank`) |
| `buildable_m2` | chunk area minus mapped **water** (`131 072 - water_m2`) — not the HK road-clearance area |
| `water_m2` | water polygon area inside the cell |
| `in_aoi` | whether the cell intersects an AOI sub-area box |
| `terrain` | `{min_y_m, max_y_m, mean_y_m}` from the DEM cells inside the chunk |

### district

`district` is the five-value contract enum
(`sheung_wan`/`central`/`admiralty`/`wan_chai`/`mid_levels`), because the Rust
`DistrictId` deserialiser only accepts those five strings. The Chongqing
sub-areas are mapped onto them in `extensions.district_slots`:

| contract slot | Chongqing sub-area |
|---|---|
| `central` | Jiefangbei / Hongyadong / Chaotianmen / Xiaoshizi |
| `sheung_wan` | Yuzhong west: Liziba, Eling, Caiyuanba (monorail line 2) |
| `admiralty` | Jiangbeizui / Jiangbei mouth / Grand Theatre |
| `wan_chai` | Danzishi / Nan'an east bank / Longmenhao |
| `mid_levels` | south bank catch-all (Lianglukou terraces, Nanping) |

The real name is always present as `district_name`; a future
`DistrictId::Jiefangbei` variant can replace the mapping without touching
geometry.

### lanes

The HK document models **painted lanes**: one directed `MetaLaneSegment` per
lane, laterally offset, with `left_adjacent_lane`/`right_adjacent_lane` links.
Chongqing's source is an OSM way per carriageway, so this tree publishes **one
directed lane per carriageway direction**:

* a two-way OSM way yields a forward and a reverse lane sharing the way's nodes;
* `oneway=yes` yields the forward lane only, `oneway=-1` the reverse one;
* `width_m` is the **per-direction** carriageway width
  (`total width / directions`, clamped to 24 m), not a painted-lane width;
* `lanes_total` carries the OSM painted-lane count, `lanes_direction` the
  per-direction share;
* adjacency links stay `null` — two lanes of one way are parallel twins and the
  Rust validator explicitly rejects marking a twin as adjacent;
* `control_points` holds the full OSM centreline (including endpoints) whenever
  the way has interior vertices, matching `MetaLaneSegment::lane_polyline`.

Per-lane extra fields: `osm_way_id`, `osm_highway`, `oneway`, `lanes_total`,
`lanes_direction`, `width_source` (`lanes` / `width` / `class_default`),
`speed_source` (`maxspeed` / `class_default`), `bridge`, `tunnel`, `layer`,
`surface`, `name_zh`, `length_m`.

Class mapping (`scripts/aoi.py: OSM_HIGHWAY_TO_CLASS`):

| OSM `highway` | contract `class` | default speed |
|---|---|---|
| `motorway`, `trunk` (+`_link`) | `waterfront_highway` | 19.4 m/s |
| `primary`, `secondary` (+`_link`) | `urban_main` | 12.5 m/s |
| `tertiary`, `residential`, `unclassified`, `living_street`, `service` | `side_street` | 9.7 m/s |
| `footway`, `steps`, `pedestrian`, `path`, `cycleway` | `steep_alley` (walk-only, `lane_kind = service`) | 4.2 m/s |
| bridge/tunnel ≥ 120 m long | `elevated_flyover` | 16.7 m/s |
| `railway=monorail` | `elevated_flyover`, `lane_kind = tram`, `is_tram_track = true` | 16.7 m/s |

Chongqing's stair streets (`steps`) map onto `steep_alley` because the game
already has that class with walking-speed lanes and stepped geometry.

### intersections

A node with in-degree + out-degree ≥ 3 becomes a `MetaIntersection`. Signal
state is **data-driven**: a node is marked `has_traffic_light` only when an OSM
`highway=traffic_signals` node lies within 25 m; those get the 56 s cycle the
HK corridors use, otherwise `cycle_secs = 0` (uncontrolled). Radius is 9 m on
road-kind nodes, 6 m on walk/service nodes.

### parked_vehicles

The HK spawns are authored kerbside slots. Chongqing's are the centroids of OSM
`amenity=parking` nodes inside the AOI, with archetypes picked per district and
a stable `slot_id` (`cq_slot_0000`…). This is a *spawn anchor* list, not a
parking-lot model.

### building_lots

Each lot keeps the contract core (`id`, `archetype`, `center`, `size`,
`yaw_rad`, `floors`, `height_m`) plus:

| field | meaning |
|---|---|
| `polygon` | the real OSM footprint ring, world metres, 0.25 m Douglas-Peucker, closed |
| `footprint_m2` | ring area |
| `height_source` | `osm_height` / `osm_levels` / `district_median_estimate` |
| `levels` | `building:levels`, else `round(height / 3.2)` |
| `name`, `name_zh`, `building`, `osm_type`, `osm_id` | provenance and style hints |

`center` / `size` / `yaw_rad` are the **minimum-area oriented rectangle** of the
footprint (rotating calipers over the convex hull), so a rotated block gets a
rectangle that hugs it instead of its axis-aligned bounding box.

`height_m` is always positive because the contract requires it; the three
`height_source` values are how the coverage report distinguishes surveyed from
estimated. The estimate is not a plain median: the observed heights are bimodal
(1 080 parcels carry `building:levels=1`, and the rest of the evidence is
towers), so the estimator takes the **per-district median of the 9–60 m mid-rise
band**, clamps it to 12–45 m, and floors it by footprint (400 m² → 18 m,
1 200 m² → 30 m). The exact bases and thresholds are published in
`extensions.height_estimation`. `levels=1` above 400 m² is treated as a
placeholder and re-estimated rather than trusted.

Generic `building=*` tags are additionally re-read by height for archetype
selection: ≥ 100 m → `glass_curtain_wall_tower`, < 15 m → `alley_shophouse`,
otherwise `mid_rise_residential`. Explicit tags (`office`, `retail`,
`industrial`, …) keep their table mapping.

Archetypes reuse `tools/build_hk_chunks.py`'s ten ids through
`aoi.OSM_BUILDING_TO_ARCHETYPE` (`office` → `glass_curtain_wall_tower`,
`apartments` → `mid_rise_residential`, `retail` → `neon_cyber_arcade`, …).

## 4. Elevation

`chongqing_elevation.json` is a **30 m** grid over the AOI: `heights_dm` is
row-major from north to south, west to east, in decimetres, `null` where the
source has no data. The grid keeps the DEM's native 1 arc-second spacing on
purpose — resampling a 30 m DSM to 1 m would fabricate detail.

Road nodes take their `y` from a street-level estimate: the 25th percentile of
the DEM sampled at the point plus a 25 m ring, then a 3-tap smoothing along the
lane. The DSM sees rooftops between towers, so the plain bilinear value would
put lanes on roofs; the percentile biases back to the carriageway. Long bridges
are additionally lifted to `river_level + 30 m`.

## 5. Validation

`scripts/normalize_chongqing.py --check` re-validates the committed documents
against the contract rules that the Rust loader and `tools/build_hk_chunks.py`
enforce (dense ids, finite positions, positive widths, speed band, no
one-point centrelines, junction lane references, signal cycles, unique chunks,
positive lot heights/floors, lots inside their chunk, closed polygons) and
re-hashes every file against `coverage_stats.json`.

The pipeline never writes outside `map_sources/chongqing/geo/`.

## 6. Reproduction

```bash
cd map_sources/chongqing/geo
python3 -m venv .venv && . .venv/bin/activate && pip install -r scripts/requirements.txt

scripts/fetch_osm_chongqing.sh          # 34 MB municipality PBF into the host cache
python3 scripts/extract_aoi.py          # -> raw/chongqing_aoi.osm.pbf + areas
python3 scripts/fetch_dem_copernicus.py # -> raw/dem/*.tif (AOI window only)
python3 scripts/build_dem_grid.py       # -> normalized/chongqing_elevation.json
python3 scripts/normalize_chongqing.py  # -> all normalized/*.json
python3 scripts/normalize_chongqing.py --check
```

The heavy inputs (the 34 MB municipality PBF, the 47 MB Copernicus tile) stay in
the host cache (`$GTCSA_MAP_CACHE`, default `~/.cache/gtcsa/map_sources`) and
are never committed; only the clipped AOI extract, the DEM crop and the
normalized JSON are.
