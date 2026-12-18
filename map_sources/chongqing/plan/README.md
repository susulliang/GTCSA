# Chongqing CBD — second city plan

This directory is the authored source for the GTCSA second city map. It sits
beside the Hong Kong map (`map_hk_*`, `assets/maps/hk_downtown`) without reading,
writing or moving any HK document: the HK generators and the HK map data are
untouched, and the HK pipeline is still byte-identical after this scaffold.

```
schema.json      frame (local metres), enums, lot contract, archetype rules
districts.json   chunk partition, land-use mix, density targets, character
land_use.json    curated zoning, also the source of the facility parcels
terrain.json     elevation bands, slope classes, support-level rule
lots.json        authored lot overrides (massing, frontage, doors, support)
geo/             normalized OSM import (see "Geo import" below)
compiled/        deterministic build output (do not hand-edit)
```

`compiled/building_lots.json` mirrors the shape of
`assets/maps/hk_downtown/building_lots.json` (`chunks[].lots`,
`chunks[].facilities`) and adds `plan_context` + `lotspec_projection` so the
information `LotSpec` drops is visible instead of silent.

## Run it

All commands run from the repository root.

```bash
# 1. validate the normalized geo import (licensing + geometry)
python3 tools/validate_geo_import.py --city chongqing

# 2. compile the plan into compiled/building_lots.json (+ import_report.json)
python3 tools/build_city_plan.py --city chongqing

# 3. validate the plan, the import and the committed compile in one pass
python3 tools/validate_city_plan.py --city chongqing

# 4. drift gate: the committed document must equal a fresh compile
python3 tools/build_city_plan.py --city chongqing --check

# 5. HK is still the same map (read-only, nothing is written)
python3 tools/validate_city_plan.py --city hk
```

`tools/build_city_plan.py --city hk` refuses to run: HK documents are
release-owned, and `tools/build_hk_metamap.py` / `tools/build_hk_chunks.py`
remain their only writers. Each of those scripts now accepts `--city hk`,
which resolves the same paths through `tools/city_pipeline.py`.

Byte-identity proof for HK (also asserted by the scoped tests):

```bash
python3 tools/build_hk_metamap.py --out /tmp/hk.json && cmp /tmp/hk.json assets/maps/hk_downtown/metamap.json
python3 tools/build_hk_chunks.py --out /tmp/lots.json && cmp /tmp/lots.json assets/maps/hk_downtown/building_lots.json
```

## Stage by stage

1. **Geo import** (`geo/`) — WGS84 features plus a manifest
   (`geo/index.json`): CRS, projection origin, layer list and per-layer
   licensing provenance. `tools/geo_import.py` loads it and projects once into
   the plan frame (+x east, +z south, 128 m chunks).
2. **Plan** (`schema/districts/land_use/terrain/lots`) — the same frame in local
   metres. Districts partition the `6 x 4` = 24 chunk grid; land use is curated
   zoning that must keep the same ids as the geo land-use import.
3. **Compile** (`tools/build_city_plan.py`) — footprints become lots: oriented
   box from the OSM ring, archetype from the schema's land-use rules (or the
   authored override), `floors` from height, frontage from the nearest road,
   door socket on the frontage, `support_level_m` from the DEM, facilities from
   green/open-space parcels. Buildable land excludes water and every road
   corridor plus its 6 m sidewalk, matching `tools/build_hk_chunks.py`.
4. **Validate** (`tools/validate_city_plan.py`, `tools/validate_geo_import.py`)
   — plan structure, chunk partition, density bands, lot contract, per-layer
   import checks and committed-vs-fresh equality.

## Frontage, doorway and elevation loss at `PlanLot -> LotSpec`

The v0.2.7 architecture audit (`docs/v0.2.7-architecture-audit.md`, rows L1, L2,
L3 and the support-level row) records that `PlanLot` carries street context but
`LotSpec` (`crates/GTCSA/src/city_chunks/archetypes.rs`) keeps only
`id, archetype, center, size, yaw_rad, floors, height_m`. This plan does not
regress that boundary and does not pretend the fields survive:

* every building lot publishes `plan_context` with `support_level_m`,
  `frontage` (`side`, `street_id`, `station_m`, `build_to_m`) and
  `door_sockets` (`station_m`, `width_m`, `clear_height_m`, `kind`);
* every lot also publishes `lotspec_projection`, the seven columns a compiler
  actually sees, so a diff shows exactly what would be lost;
* `schema.json#lot_contract.loss_register` names the four losses (L1 frontage
  edge, L2 build-to line, L3 door socket, ELEV support level), their effect and
  who needs them.

Where the new map needs the lost information first:

| Field | Needed by | Why Chongqing cannot default it |
| --- | --- | --- |
| `frontage.side` | storefront signs, canopies, HLOD detail ranking | ridge streets run north-south, so a fixed `FrontSide::PlusZ` decorates rear walls on ~half the parcels |
| `frontage.build_to_m` | street-wall continuity, 70% build-to gate | the quay and ridge blocks are set back by different amounts; a symmetric 1.1 m apron is wrong for both |
| `door_sockets` | traversal, mission entrances, physics door voids | wharf sheds and terrace blocks need street doors; no generated archetype emits one |
| `support_level_m` | ground stitch, collision, stair/ramp landings, camera | the map spans ~160-270 m; starting massing at `y = 0` floats every building below its terrain |

Promotion into the runtime is deliberately out of scope for this wave: it needs
`LotSpec` (or a sibling frontage record) to carry those fields, and the map
documents must move under `assets/`, which is release-owned. The plan and the
compiled document are the source that change will read.

## Geo import contract

Each layer file is `{doc, layer, schema_version, crs, provenance, features}`:

| Layer | Feature |
| --- | --- |
| `roads` | `id, class, name, points[[lon,lat]], width_m, lanes, oneway, bridge, tunnel, surface` |
| `footprints` | `id, building, ring[[lon,lat]]` (closed, >= 4 points) |
| `heights` | `id, footprint_id, height_m, levels, source, confidence` |
| `land_use` | `id, class, name, ring` |
| `water` | `id, kind, level_m`, plus `ring` (bodies) or `points` (river/canal lines) |
| `dem` | one grid: `origin, cell_size_m, cols, rows, datum, vertical_accuracy_m, nodata, heights_m` |

Every layer and the manifest must publish `source`, `source_url`, `license`,
`attribution`, `redistribution`, `extracted_utc` and `envelope`. Synthetic data
may leave `source_url` empty only when `source` is `synthetic_sample` /
`synthetic_internal` and `redistribution` is `internal_only`.

The committed sample is **synthetic** (`provenance.source = synthetic_sample`):
it exists so the loader, validator and compiler can be built and tested before
the real extract lands. It is not a survey of Chongqing and must not be shipped
as one.

## Remaining data dependencies

1. **Real OSM extract** for the CBD envelope (roads, footprints, heights, land
   use, water) with ODbL-1.0 attribution and the OSM copyright notice, fetched
   through a `tools/fetch_osm_*` step and converted into the layer contract.
2. **DEM**: a licensed elevation source (or a surveyed local grid) replacing the
   synthetic 13 x 9 grid; the manifest must record vertical accuracy.
3. **Curated zoning review**: `land_use.json` currently follows the synthetic
   footprints; it needs a planner pass against the real extract.
4. **Authored lot review**: the four rows in `lots.json` are examples of the
   override path, not final designs.
5. **Runtime promotion**: `LotSpec` frontage/door/support fields (or the audit's
   published frontage record), plus a release-owned copy under `assets/` and a
   `crates/GTCSA/src/city_chunks` city profile. Until then this city is
   source-only and cannot be loaded by the game.

## Boundaries

* Never write into `assets/`, `docs/`, `roadmaps/`, `target_look/` or
  `captures/` from this pipeline.
* HK map data and HK tests are out of scope; the HK generators keep their own
  documents and their own `--check` path.
* The compiled output is deterministic. Edit the plan, never `compiled/`.
