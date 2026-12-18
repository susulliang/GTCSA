# Chongqing CBD — open geo source layer

Open-geodata source layer for a second GTCSA city map modelled on the central
Chongqing CBD, collected from OSM (ODbL) and Copernicus DEM, normalized into the
repo's map-document shape.

The shipped Hong Kong map and its data (`assets/maps/hk_downtown/`, the Rust
city chunks, the plan documents) are **untouched** by everything here. This is a
data source tree; wiring it into the runtime is the next step, not part of it.

## What is here

```
map_sources/chongqing/geo/
├── README.md                 this file
├── SCHEMA.md                 contract mapping, projection, extensions, validation
├── PROVENANCE.md             licence manifest, attribution notices, rejected sources
├── COVERAGE.md               counts, coverage ratios and the explicit gap list
├── manifest.json             machine-readable index of every file (+ hashes)
├── scripts/
│   ├── aoi.py                AOI boxes, projection, taxonomy tables (single source of truth)
│   ├── fetch_osm_chongqing.sh    download the municipality OSM extract (cached, not committed)
│   ├── extract_aoi.py            clip to the AOI + assemble areas -> raw/
│   ├── fetch_dem_copernicus.py   Copernicus GLO-30 AOI window -> raw/dem/
│   ├── build_dem_grid.py         30 m elevation grid -> normalized/chongqing_elevation.json
│   ├── normalize_chongqing.py    the normalization pass (+ --check)
│   └── requirements.txt
├── raw/
│   ├── chongqing_aoi.osm.pbf     clipped OSM extract (nodes/ways/relations)
│   ├── chongqing_areas.json.gz   assembled water/land-use/boundary/parking areas
│   ├── extract_manifest.json     source hash, AOI boxes, element census
│   └── dem/                      Copernicus DEM crop of the AOI + provenance
└── normalized/                   the deliverables the pipeline consumes
    ├── chongqing_metamap.json
    ├── chongqing_building_lots.json
    ├── chongqing_water_landuse.json
    ├── chongqing_landmarks.json
    ├── chongqing_transit.json
    ├── chongqing_boundary.json
    ├── chongqing_elevation.json
    └── coverage_stats.json
```

## Headline numbers (see COVERAGE.md for the full table)

| | |
|---|---|
| AOI | 7.17 km E-W × 5.10 km N-S, 29.548–29.594 N / 106.538–106.612 E |
| chunks populated | 2 089 cells of 16 384 m² (34.2 km², of which 5.9 km² water) |
| road graph | 5 324 nodes, 10 875 directed lanes, 1 707 junctions (17 signalised), 1 001 lane-km |
| road tagging | 38.3 % one-way, 14.0 % `lanes`, 0.1 % `width`, 1.4 % `maxspeed`, 28.7 % named |
| structures | 368 bridge ways, 211 tunnel ways |
| buildings | 4 805 parcels, 4.08 km² footprint, **18.0 % with an observed height** (80 `height`, 784 `building:levels`), 454 named |
| water | 7 bodies, 6.36 km² — 长江 4.35 km², 嘉陵江 1.96 km² |
| land use | 411 polygons (forest, park, residential, railway, industrial, …) |
| landmarks | 41 (10 curated CBD landmarks + 31 OSM towers/attractions/stations) |
| transit | 121 line ways — monorail 2号线/3号线 + metro, 58 stations/entrances |
| boundaries | 24 OSM administrative areas (渝中区, 两江新区, 南岸区, 21 street units) |

## Reproduce

```bash
cd map_sources/chongqing/geo
python3 -m venv .venv && . .venv/bin/activate
pip install -r scripts/requirements.txt          # uses the host's PIP_INDEX_URL mirror

scripts/fetch_osm_chongqing.sh                   # 34 MB OSM municipality extract -> host cache
python3 scripts/extract_aoi.py                   # -> raw/chongqing_aoi.osm.pbf + areas
python3 scripts/fetch_dem_copernicus.py          # -> raw/dem/*.tif (AOI window, 123 KiB)
python3 scripts/build_dem_grid.py                # -> normalized/chongqing_elevation.json
python3 scripts/normalize_chongqing.py           # -> all normalized/*.json
python3 scripts/normalize_chongqing.py --check   # contract + hash validation
```

* Network is only needed by the two `fetch_*` steps; everything after that reads
  the committed `raw/` files.
* Regeneration is byte-identical (the coverage report's timestamp comes from the
  raw extract, not the wall clock).
* The 34 MB municipality PBF and the 47 MB Copernicus parent tile stay in
  `$GTCSA_MAP_CACHE` (default `~/.cache/gtcsa/map_sources`) and are never
  committed; mirror/proxy settings are host-only environment variables.

## Licence

OSM content is **ODbL 1.0** (© OpenStreetMap contributors) and stays ODbL in
every derived file here — not CC0. Elevation is **Copernicus DEM GLO-30**
(© DLR/Airbus, provided under COPERNICUS by the EU and ESA). Both notices must
ship with the credits panel once a Chongqing map is distributed. Details,
including the rejected sources, are in [PROVENANCE.md](PROVENANCE.md).

## Recommended next integration step

1. **Pick the playable window.** `chongqing_metamap.json` publishes four
   chunk-aligned 1 280 × 768 m windows in `extensions.playable_windows`
   (Jiefangbei/Hongyadong, Jiangbeizui, Danzishi, Liziba). Start with
   `jiefangbei_hongyadong`: it covers Hongyadong, the Jiefangbei monument, the
   Chaotianmen tip and both river crossings — the strongest read of the city.
2. **Re-base `y`.** The documents keep real elevations (167–576 m). Because the
   HK engine treats `y = 0` as street level, subtract the river level
   (`chongqing_elevation.json → statistics.river_level_estimate_m`) or the window
   minimum when generating a city document, and keep the DEM grid as the
   authoritative terrain source for chunk meshing.
3. **Copy, do not move.** Publish the chosen window as
   `assets/maps/chongqing_cbd/{metamap,building_lots}.json` (a *new* directory),
   add `crates/GTCSA/src/city_chunks/geography_cq.rs` with its own
   `CITY_BOUNDS_*` constants, and leave `geography.rs` (HK) alone.
4. **Decide the two contract extensions that need Rust work before they are
   consumed**: `DistrictId` needs the real Chongqing sub-areas (today they are
   mapped onto the five HK slots), and `MetaLaneSegment` needs
   `lanes_total`/`bridge`/`tunnel` if the traffic mix is to read them.
5. Then run `cargo test -p GTCSA city_chunks` and the wave gate — no test may be
   deleted, renamed or ignored to get there.
