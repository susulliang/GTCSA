# Chongqing CBD — visual reference package

Reference material for the second GTCSA city map (Yuzhong peninsula, Chongqing CBD), to be
built in the structure and mood of the game 遗骸 / Last Remains. The existing Hong Kong map
(`map_hk_*`, `assets/maps/hk_downtown/`) is untouched.

**Status: reference only.** Nothing here is loaded by the engine, packed into `assets/`,
or referenced from Rust. Nothing here is a layout authority. Geometry the map team ships
must come from its own design documents (as the HK map does from the SVG framework), not
from these notes or diagrams.

---

## Contents

| Path | What it is | Third-party rights |
|---|---|---|
| [reference-brief.md](reference-brief.md) | The main brief: 遗骸 analysis, real Chongqing morphology, six-layer massing model, landmark list, six signature sightlines, palette/light/weather, gameplay implications, open questions | GTCSA-authored text; facts cited to public sources |
| [imagery-sources.md](imagery-sources.md) | Imagery catalogue with licence, attribution, resolution, coverage, download feasibility and a commit/link/blocked decision per source | GTCSA-authored |
| [imagery-sources.json](imagery-sources.json) | Same catalogue, machine-readable (`gtcsa.chongqing.imagery_sources/1`) | GTCSA-authored |
| [massing/chongqing-cbd-massing.svg](massing/chongqing-cbd-massing.svg) | Schematic plan: district zones, landmark anchors, bridges, monorail, S1–S6 sightlines, chokepoints | GTCSA drawing; landmark coordinates from OSM (ODbL) |
| [massing/vertical-stack.svg](massing/vertical-stack.svg) | Schematic S→N section: real elevations, L0–L5 stack, building masses | GTCSA drawing |
| [samples/README.md](samples/README.md) | Provenance, licence, digests and retrieval commands for the two committed images | — |
| `samples/satellite/modis-truecolor_2025-11-28_520.jpg` | MODIS true colour, regional context | **Public domain** (NASA) |
| `samples/terrain/copernicus-dem-hillshade_1100.png` | Copernicus DEM GLO-30 hillshade, the accurate terrain shape | **Free/open, attribution** (ESA) |

Total committed image payload: ~692 KB.

## Licence posture

- **Committed:** only the two samples above, both of which clearly permit redistribution
  (NASA public domain; Copernicus DEM free/open with attribution). Digests are in
  `samples/README.md`.
- **Linked, never copied:** Sentinel-2, Landsat, Mapillary, KartaView, Wikimedia Commons,
  OSM, government planning documents. See `imagery-sources.md`.
- **Blocked:** Esri World Imagery, Sentinel-2 cloudless (NC), Maxar Open Data (NC),
  Google/Baidu/Gaode/Tencent, Tianditu, and all 遗骸 assets.
- **OSM:** the landmark coordinates quoted in the brief and the diagrams are a factual
  extraction from OpenStreetMap (© OpenStreetMap contributors, **ODbL 1.0**, resolved
  2026-12-18). If a future build step caches OSM geometry, it must follow
  `assets/maps/hk_downtown/ATTRIBUTION.md`.

## Reproducing the samples

Commands and hashes are in `samples/README.md`. Both sources need no authentication:

- NASA GIBS WMS — `https://gibs.earthdata.nasa.gov/wms/epsg4326/best/wms.cgi`
- Copernicus DEM — `https://copernicus-dem-30m.s3.amazonaws.com/...N29_00_E106_00_DEM.tif`

The 46.7 MB DEM tile is a source, not an artefact: download it to a temp directory, render
the window, commit only the hillshade.

## Not in this package, on purpose

- No 遗骸 screenshots, models, textures, UI or level layouts. The game is cited as a design
  reference only.
- No Esri/Google/Baidu imagery, even as a trace base. Those terms prohibit caching,
  redistribution and derivative works.
- No licensed art, and no changes to `assets/`, `target_look/`, `captures/`, `docs/`,
  `roadmaps/`, `CHANGELOG.md`, version numbers or `workers/gtcsa-sfu`.

## Suggested next steps

1. Map team decides the playable extent (§7 of the brief) before any geometry is authored.
2. If real geometry is wanted, add an OSM fetch/build pair under `map_sources/chongqing/`
   modelled on `tools/fetch_osm_hk.py` + `tools/build_hk_metamap.py`, with ODbL attribution.
3. Negotiate the interior budget: 40–60 enterable rooms per block, not 遗骸's 4000.
4. Decide on the monorail (static, scripted or moving platform) and on height fog in
   `engine_render`.
