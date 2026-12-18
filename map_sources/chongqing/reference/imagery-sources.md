# Imagery source catalogue — Chongqing CBD

Reference material for the Chongqing map. **Nothing here is a runtime asset** unless it
appears in `samples/` with a matching entry in `samples/README.md`.

Two rules govern every row:

1. **Commit only what the licence clearly allows us to redistribute** inside a
   commercial game repository. If a licence is unclear, non-commercial, or requires a
   per-file permission we do not have, the row is **LINK** (cite + fetch on demand) or
   **BLOCKED** (do not use).
2. Every committed file carries URL, licence, attribution string and a SHA-256 digest.
   Linked material is cited only; no downloaded copy enters the tree.

Decision legend: **COMMIT** = redistributable, sample committed here ·
**LINK** = usable in-browser / on demand, cite only · **BLOCKED** = do not use.

---

## 1. Satellite and aerial

| ID | Source | What it gives | Ground resolution | CBD coverage | Licence | Commit? |
|---|---|---|---|---|---|---|
| SAT-01 | **Copernicus Sentinel-2 L2A** (ESA) | True-colour + NIR; peninsula shape, river width, roof-density texture, green/bare ground | 10 m (B02/B03/B04), 20 m (B08A/B11), 60 m (B01/B09) | Full; ~5-day revisit, frequent cloud in the basin | Free, full and open — Copernicus Sentinel Data Legal Notice (commonly CC BY-SA 3.0 IGO) | **LINK** |
| SAT-02 | **Sentinel-2 cloudless** (EOX) | Cloud-free annual mosaic, pleasant basemap look | 10 m | Full | **CC BY-NC-SA 4.0** | **BLOCKED** (non-commercial) |
| SAT-03 | **Landsat 8/9 Collection 2 Level-2** (USGS) | Surface reflectance, 40-year archive, dry-season composites | 30 m (15 m pan) | Full; 16-day revisit | **Public domain** (USGS) | **LINK** (allowed, not sampled) |
| SAT-04 | **NASA GIBS / Worldview** (VIIRS + MODIS true colour) | Daily regional context: confluence, ridge, haze | 250 m (VIIRS I-band), 500 m (MODIS) | Regional only — no street detail | **Public domain** (NASA) | **COMMIT** — `samples/satellite/` |
| SAT-05 | **Copernicus DEM GLO-30** (ESA, 2021 release, AWS Open Data) | DSM terrain: cliff lines, ridge, river terraces, slope | 30 m (1 arc-second) | Full | Free and open, attribution required (Copernicus DEM licence) | **COMMIT** (derived hillshade) — `samples/terrain/` |
| SAT-06 | **Esri World Imagery** | 0.3–1 m commercial basemap — the best quick look at real block grain | 0.3–1 m | Full | Proprietary (Esri Master Agreement; credits: Esri, Maxar, Earthstar Geographics, GIS User Community) | **BLOCKED for the repo** — internal viewing in a browser only, never cached, screenshotted into the tree, or traced |
| SAT-07 | **Maxar Open Data / OpenAerialMap** | Event imagery | 0.3–0.5 m | No Chongqing event coverage | Maxar Open Data: CC BY-NC 4.0; OAM: per-image | **BLOCKED** (NC) |
| SAT-08 | **Google Earth / Baidu / Gaode / Tencent satellite** | Best detail | 0.3–0.5 m | Full | Proprietary, no redistribution, no derivative works | **BLOCKED** |

### Notes and access

- **SAT-01 Sentinel-2.** Free account on the Copernicus Data Space Ecosystem, then either
  the Browser UI or a STAC/OAuth client-credentials flow. Useful products: a summer
  true-colour composite (dense green, high humidity haze), a winter composite (bare
  trees, lower sun), and NDVI to separate the vegetated ridge (Eling / Pipa Shan) from
  built-up slopes. Because the basin is cloudy, plan on a multi-date median composite
  instead of a single scene. Keep raw SAFE/COG downloads out of the repo (hundreds of MB).
- **SAT-03 Landsat.** Public domain and therefore committable in principle, but EarthExplorer
  requires a login and the AWS mirror is requester-pays; 30 m is also too coarse to read
  CBD blocks. Use it only for a multi-decade urban-growth story if the narrative needs one.
  (Re-verify the public-domain statement on the USGS Landsat data-access page at the time
  of use; USGS has never asserted copyright over Landsat data.)
- **SAT-05 Copernicus DEM.** The GLO-30 tile `N29_00_E106_00` covers the whole peninsula.
  It is a **surface** model, so towers are baked into the height field: sample open ground
  (river promenades, plazas, park paths), never rooftops, when you want street elevation.
  The committed hillshade is our own rendering (azimuth 315°, altitude 45°, 3× vertical
  exaggeration) of a 106.50–106.62 E / 29.53–29.61 N window.
- **SAT-06 Esri.** The Master Agreement permits internal use but not co-branding or
  redistribution, and static map exceptions are narrow (non-revenue sites). A game
  repository is neither. Treat Esri imagery as *eyes only*: open it in a browser, take
  notes and measurements, close the tab. Do not trace it into the massing SVGs — those are
  drawn from published dimensions and our own site reading.
- **SAT-08.** Baidu/Gaode/Tencent terms prohibit extraction and derivative use. Their
  imagery is also geometrically offset (GCJ-02), which would silently corrupt any
  coordinate work.

---

## 2. Street-level imagery

| ID | Source | What it gives | Resolution | CBD coverage | Licence | Commit? |
|---|---|---|---|---|---|---|
| STR-01 | **Mapillary** | Eyeball-level facade, signage, stair and escalator geometry, kerb detail | 2–8 MP equirect / flat | Patchy in mainland China — check per street before planning a shoot | **CC BY-SA 4.0** per image (contributor holds copyright) | **LINK** |
| STR-02 | **KartaView** | Same role, smaller archive | 2–8 MP | Sparse in Chongqing | **CC BY-SA 4.0** | **LINK** |
| STR-03 | **Wikimedia Commons** street photography | Landmark documentation, night views, festival lighting | Varies (often 2–12 MP) | Good for the six headline landmarks | Per file: CC0 / CC BY / CC BY-SA | **LINK** (per-file review if we ever want to commit one) |
| STR-04 | **Baidu / Tencent street panoramas** | Dense coverage | High | Full | Proprietary, no scraping, no derivative use | **BLOCKED** |
| STR-05 | **Flickr / Unsplash / Pexels** | Mood boards | Varies | Varies | Mixed; Unsplash/Pexels licences forbid using photos as the basis of a competing / redistributed asset in some readings | **BLOCKED** for the repo; do not rely on "free" photo sites |

### Notes and access

- **STR-01 Mapillary.** Needs a free access token for the Graph API
  (`https://graph.mapillary.com/images?bbox=…&fields=id,thumb_1024_url,captured_at,compass_angle,creator`).
  CC BY-SA means any committed image must carry "© *contributor*, CC BY-SA 4.0, via
  Mapillary" and the ShareAlike term attaches to adaptations (crops, paint-overs,
  photobashes). For a commercial game that is an avoidable entanglement: **link, do not
  commit**, and re-shoot anything we actually need with our own camera or buy a licence.
- **STR-02 KartaView.** Same CC BY-SA 4.0 terms, thinner coverage. Useful as a second
  opinion on a specific stair or bridge approach.
- **STR-03 Wikimedia Commons.** The only street-level pool where a *specific* file can be
  CC0/PD and therefore safely committed. If we want one canonical night shot of
  Hongyadong in the repo, pick a CC0/PD file, record author + licence + SHA-256, and keep
  it under `samples/`. Not done yet — every candidate found so far was CC BY-SA.
- Neither Mapillary nor KartaView could be reached from this build network (TLS reset), so
  coverage numbers above are an estimate to re-check from a normal connection.

---

## 3. Vector / map data

| ID | Source | What it gives | Licence | Commit? |
|---|---|---|---|---|
| VEC-01 | **OpenStreetMap** (Overpass + planet extracts) | Road centre lines, building footprints and counts, steps, escalators, monorail alignment, bridge decks, POI coordinates | **ODbL 1.0** | **LINK** now; a future `map_sources/chongqing/` build step may cache a *derived* document under ODbL, exactly like `assets/maps/hk_downtown/` |
| VEC-02 | **OSM Carto / OSM tile servers** | Human-readable basemap | ODbL + tile usage policy | **BLOCKED for bulk download**; browsable only |
| VEC-03 | **Chongqing municipal planning documents** (渝中区国土空间生态保护修复规划 2021–2035, district government pages) | Authoritative terrain, elevation, district statistics, project lists | Government work, no open licence | **LINK** — cite text and numbers, never copy figures |
| VEC-04 | **天地图 / Tianditu (National Geomatics Center)** | Authoritative Chinese basemap and geocoding | Requires key; terms forbid caching/redistribution | **BLOCKED** |

### Notes and access

- **VEC-01 OSM.** This is the right long-term source for the actual playable geometry,
  and the repo already has the pattern: `tools/fetch_osm_hk.py` caches a raw Overpass
  response and `tools/build_hk_metamap.py` distils it, with attribution in
  `assets/maps/hk_downtown/ATTRIBUTION.md`. The landmarks in
  `reference-brief.md` were resolved from OSM on 2026-12-18 and are quoted as
  coordinates only, which is a factual extraction, not a database copy. Any future
  polygon/road cache must be ODbL and attributed.
- **VEC-03 planning documents.** The 渝中区 ecological-restoration plan is the single best
  free source for the terrain numbers (district area, 167 m / 394 m extremes, 227 m
  relief, climate description). Quote the numbers with the citation; the maps inside are
  copyrighted figures.
- **VEC-04 Tianditu.** The only Chinese basemap with clean licensing intent, but the key
  terms still prohibit offline storage. Not usable for a shipped map.

---

## 4. Game and mood reference

| ID | Source | Use | Licence | Commit? |
|---|---|---|---|---|
| REF-01 | **遗骸 / Last Remains** Steam store page (app 3267430) and public screenshots | Structural and mood reference for a Chongqing-set map | © Earn Alliance / Renderer Game Studios | **LINK** — cite and describe; no screenshots, no traced layouts |
| REF-02 | **遗骸 "致玩家的一封信"** (bilibili, 2024-12-03) | Authoritative statements on map scope, room count, landmarks, design intent | Text quoted with attribution | **LINK** |
| REF-03 | Press coverage (3DM, 游侠, 新浪财经) | Map size, player count, weather, landmark claims | Publisher copyright | **LINK** |

**Hard rule.** No frame, texture, model, UI element or level layout from 遗骸 may enter
this repository, and our map must not reproduce its block layout or interiors. What we
borrow is a *design thesis* (vertical, continuous, landmark-navigated city), not assets.

---

## 5. Climate / weather data

| ID | Source | Use | Licence | Commit? |
|---|---|---|---|---|
| WX-01 | China Weather (中国天气网) Chongqing pages | Fog-day statistics, seasonal fog window | Publisher copyright, factual data | **LINK** — cite figures |
| WX-02 | 渝中区 planning PDF (see VEC-03) | "Cloudy, humid, low wind, long rainy season" climate description | Government work | **LINK** |
| WX-03 | Local station / reanalysis (ERA5, NOAA ISD) | Hourly visibility, wind, precipitation for a fog/rain probability curve | ERA5: Copernicus C3S licence (free, attribution); ISD: public domain | **LINK** — a small derived CSV could be committed later |

---

## 6. What is committed in this package

| File | Source | Licence | Digest |
|---|---|---|---|
| `samples/satellite/modis-truecolor_2025-11-28_520.jpg` | NASA GIBS, MODIS Terra Corrected Reflectance | Public domain (NASA) | see `samples/README.md` |
| `samples/terrain/copernicus-dem-hillshade_1100.png` | Copernicus DEM GLO-30 tile N29E106, rendered by us | Free/open, attribution required | see `samples/README.md` |

Everything else in this package (`reference-brief.md`, `massing/*.svg`, this catalogue,
`imagery-sources.json`) is GTCSA-authored text or drawing and carries no third-party
rights.
