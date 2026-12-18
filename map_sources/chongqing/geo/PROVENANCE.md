# Provenance and licence manifest — Chongqing CBD geo layer

Every dataset below has an explicit licence and an explicit redistribution
constraint. Nothing in this tree is committed under an unclear licence.

## 1. OpenStreetMap (roads, buildings, water, land use, POIs, boundaries)

| field | value |
|---|---|
| source | OpenStreetMap, municipality extract for **Chongqing (重庆市)** |
| download | `https://download.openstreetmap.fr/extracts/asia/china/chongqing-latest.osm.pbf` (OSM France regional extract service) |
| fetched | see `raw/extract_manifest.json` → `source.sha256` / `generated_utc` |
| licence | **ODbL 1.0** (Open Database License) — *not* CC0, *not* public domain |
| copyright | **© OpenStreetMap contributors** |
| attribution | https://www.openstreetmap.org/copyright |
| licence text | https://opendatacommons.org/licenses/odbl/1-0/ |
| redistribution | permitted; derived databases must stay ODbL (share-alike) |

Required attribution notice, to be shown in-game wherever the derived map is
distributed (credits / pause-menu legal panel), exactly as the HK map does:

> © OpenStreetMap contributors — data available under the Open Database License
> (ODbL) 1.0. https://www.openstreetmap.org/copyright

### What is derived from OSM here

* `raw/chongqing_aoi.osm.pbf` — clipped extract (ODbL; a *Derivative Database*)
* `raw/chongqing_areas.json.gz` — assembled area polygons (ODbL)
* `normalized/chongqing_metamap.json` — road graph, junctions, chunks (ODbL)
* `normalized/chongqing_building_lots.json` — footprints, heights, names (ODbL)
* `normalized/chongqing_water_landuse.json` — water/land use (ODbL)
* `normalized/chongqing_landmarks.json` — POIs (ODbL)
* `normalized/chongqing_transit.json` — monorail/metro lines (ODbL)
* `normalized/chongqing_boundary.json` — administrative boundaries (ODbL)
* `normalized/coverage_stats.json` — statistics over the above (ODbL)

Because these are *Derivative Databases*, they stay ODbL. Raster or mesh output
the game bakes from them (minimap, street-sign textures, chunk meshes) is a
"Produced Work" under ODbL §4.3: attribution is required, share-alike applies to
the database, not to the produced image.

Do **not** re-license any file in this tree as CC0.

### Curated landmark positions

`normalized/chongqing_landmarks.json` contains entries with
`"source": "curated"` for the brief's named landmarks (Hongyadong, Jiefangbei,
Chaotianmen, Raffles City, Liziba station, Jiangbeizui theatre, Danzishi Old
Street, two river bridges, Eling Park, Ciqikou, Chongqing North station). Those
coordinates are authored reference points, not OSM data; where OSM has a
matching name within 400 m the entry is upgraded to `"curated+osm"` and carries
the OSM id. They are GTCSA-authored facts (public landmark positions) and are
not part of the ODbL database.

## 2. Copernicus DEM GLO-30 (elevation)

| field | value |
|---|---|
| source | Copernicus DEM GLO-30, `Copernicus_DSM_COG_10_N29_00_E106_00_DEM` |
| download | `https://copernicus-dem-30m.s3.amazonaws.com/Copernicus_DSM_COG_10_N29_00_E106_00_DEM/Copernicus_DSM_COG_10_N29_00_E106_00_DEM.tif` (AWS Open Data) |
| fetched | `raw/dem/dem_provenance.json` → `fetched_utc`, `crop_sha256` |
| licence | Copernicus DEM Instrument — free and open, attribution required |
| copyright | **© DLR e.V. 2010-2014 and © Airbus Defence and Space GmbH 2014-2018, provided under COPERNICUS by the European Union and ESA; all rights reserved** |
| redistribution | permitted, including derived products, with the notice above |
| product | DSM (surface model): includes canopy and rooftops |
| grid | 1 arc-second (~30 m), EPSG:4326, EGM2008 geoid |

Required notice for any redistribution of the elevation document or of terrain
baked from it:

> Elevation: © DLR e.V. 2010-2014 and © Airbus Defence and Space GmbH 2014-2018,
> provided under COPERNICUS by the European Union and ESA; all rights reserved.

## 3. Not used / rejected

| dataset | why not |
|---|---|
| Overpass API (live queries) | every public mirror reachable from this build host was either region-limited (Switzerland-only) or had a broken database during collection; the municipality PBF above carries the same ODbL data |
| OSM Buildings (osmbuildings.org) | now a hosted display service with per-key terms; its height data are OSM-derived anyway |
| Google Open Buildings / Microsoft Global ML Building Footprints | no heights; Microsoft's set is ODbL (compatible) but adds nothing this AOI already has from OSM |
| Overture Maps buildings | CDLA-Permissive-2.0 and usable, but its building heights are predominantly OSM-derived; kept as a documented fallback rather than a second source of truth |
| SRTM 1-arcsec (NASA/USGS, public domain) | lower vertical accuracy than Copernicus GLO-30 for a 400 m relief city; kept as a fallback tile (`N29E106.hgt`) if the Copernicus bucket is unreachable |
| Amap/Baidu/腾讯 map data | proprietary terms, incompatible with redistribution |

## 4. Host-only configuration

Mirror and proxy settings used while collecting (`GTCSA_MAP_CACHE`,
`PIP_INDEX_URL`, `http_proxy`) live in the environment of the build host and are
**never committed**. The scripts read them from the environment only; the
default download endpoints in the scripts are the public data publishers.

## 5. File-level manifest

`normalized/coverage_stats.json` carries the machine-readable manifest:
`files[]` with path, byte size and SHA-256 for every normalized document, plus
`inputs` (clipped extract paths and the element census).
`raw/extract_manifest.json` carries the source PBF hash, AOI boxes, per-layer
element counts and the hashes of the two raw outputs.
`raw/dem/dem_provenance.json` carries the DEM tile identity, crop hash and the
licence block.
