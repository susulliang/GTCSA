# Chongqing CBD — second map source pass

Source-side assets, tooling and plans for the **Jiefangbei (解放碑) / Jiangbeizui**
CBD of Yuzhong, Chongqing — the second city map for GTCSA, in the dense,
vertical, neon-stained mood of *遗骸*.

This tree is **not wired into the game yet**. It contains:

* a documented read of the renderer/asset pipeline
  ([`IMPORT_CONSTRAINTS.md`](IMPORT_CONSTRAINTS.md));
* a source evaluation and catalogue
  ([`SOURCE_CATALOG.md`](SOURCE_CATALOG.md), [`SOURCE_CATALOG.json`](SOURCE_CATALOG.json));
* licensing and attribution obligations ([`LICENSING.md`](LICENSING.md));
* the visual build plan ([`IMPORT_PLAN.md`](IMPORT_PLAN.md));
* reproducible fetch/convert/validate scripts ([`tools/`](tools/));
* a sample set that is downloaded, converted and validated in this repository:
  12 CC0 texture families, 5 CC0 props converted to engine-ready GLB, and OSM
  massing chunks for a 7 × 7 chunk window (896 m) around the tallest building.

Nothing under `assets/`, `target_look/`, `captures/`, `docs/`, `roadmaps/`, the
HK map data or the worker was created, modified or deleted by this pass.

## Tree

```
map_sources/chongqing/
├── README.md                 this file
├── IMPORT_CONSTRAINTS.md     what engine_render accepts (vertex/UV/material/LOD/streaming)
├── IMPORT_PLAN.md            massing, facades, signage, roofs, LOD, GI/weather, --perf targets
├── SOURCE_CATALOG.md         source evaluation + adopted families and props
├── SOURCE_CATALOG.json       machine-readable catalogue (regenerated)
├── LICENSING.md              CC0 / ODbL obligations and attribution
├── data/
│   ├── chongqing_osm_raw.json        Overpass cache (ODbL, ~1.7 x 1.8 km)
│   └── sketchfab_cc0_candidates.json evaluation record (no assets)
├── textures/<family>/                12 CC0 PBR families, 1K + 128 px mips
│   └── textures_manifest.json        per-file SHA-256, URL, licence, m/tile
├── models/<prop>/<prop>.glb           5 CC0 props, PNG textures, generated tangents
│   ├── models_manifest.json          source hashes + conversion record
│   └── massing/                      OSM-extruded chunk GLBs + HLOD + census
│       └── massing_preview.png       top-down footprints coloured by height band
└── tools/
    ├── fetch_textures.py       ambientCG + Poly Haven -> CS3 channel contract
    ├── fetch_models.py         Poly Haven glTF -> packed GLB (PNG, tangents)
    ├── fetch_osm.py            Overpass -> cached ODbL reference
    ├── build_massing.py        footprints -> 128 m chunk GLBs + HLOD + report
    ├── build_catalog.py        manifests -> SOURCE_CATALOG.json
    ├── sketchfab_catalog.py    CC0 candidate census (token-gated downloads)
    ├── validate_samples.py     textures + props + massing, optionally via engine probe
    └── engine_probe/           standalone crate: loads samples via engine_render
```

## Reproduce

```bash
python3 map_sources/chongqing/tools/fetch_textures.py --cache /tmp/cq_tex_cache
python3 map_sources/chongqing/tools/fetch_models.py   --cache /tmp/cq_model_cache
python3 map_sources/chongqing/tools/fetch_osm.py
python3 map_sources/chongqing/tools/build_massing.py --chunk-window 3
python3 map_sources/chongqing/tools/build_catalog.py
python3 map_sources/chongqing/tools/validate_samples.py
```

Every fetcher has a `--check` mode that verifies the recorded SHA-256 values
without touching the network; `fetch_osm.py --offline` does the same for the OSM
cache. Downloads are cached outside the repository.

## Sample validation

`sample_validation.json` is the authoritative record; the summary is:

* **12 texture families** pass the channel/size contract (`albedo` sRGB 1K,
  `normal` OpenGL +Y 1K, `rough` packed ARM 512, 128 px mips, signage mask).
* **5 props** (1,104-60,928 triangles) pass `tools/validate_glb.py` (its loot-only
  sibling `albedo.png` / `rough.png` requirement is exempted because these GLBs
  embed their PNGs) and load through the engine's own
  `GpuMesh::load_gltf_cpu`, with generated LOD1/LOD2 triangle counts recorded per
  asset.
* **41 OSM massing chunks** (158 buildings, 3,946 triangles, 3.6 primitives/chunk)
  pass the world-geometry checks (accessor bounds, index range, unit normals,
  finite tiled UVs, back-face winding, chunk origin, triangle census) and load
  through `GpuMesh::load_gltf_cpu`.
* **87 assets loaded through the engine importer, 0 failures**; the full run is
  `sample_validation.json` (`summary.failures == 0`).

The engine probe used for the last two items is a standalone crate in
[`tools/engine_probe/`](tools/engine_probe/) — it depends on
`crates/engine_render` by path and is deliberately outside the game workspace, so
it cannot affect the shipping build or the gates:

```bash
cd map_sources/chongqing/tools/engine_probe
cargo run --release -- 0.9 ../../models/exterior_aircon_unit/exterior_aircon_unit.glb
```

`validate_samples.py --probe <binary>` calls it once per sample and records the
per-asset triangle counts in `sample_validation.json`.

## The one-paragraph engine contract

One UV channel, PNG/JPEG textures decoded to RGBA8 (no KTX2/Basis/DDS, no GPU
compression), three fixed maps (`albedo`, `normal` OpenGL +Y, `rough` = ARM),
one optional packed `surface_mask.png`, no per-material uniforms, emission only
via instance tint > 1.4 × albedo × mask B, 128 m chunks, three LOD tiers
(prop 40/110/260 m, building 60/220/1400 m), texture streaming 128 px resident →
1024 px (512 on Performance) within 55-150 m. Details and line references:
[`IMPORT_CONSTRAINTS.md`](IMPORT_CONSTRAINTS.md).

## Licensing snapshot

* Textures and props: **CC0 1.0** (ambientCG, Poly Haven) — unrestricted, source
  URLs and hashes recorded.
* OSM cache, massing GLBs and census: **ODbL 1.0** — attribution
  "© OpenStreetMap contributors" must ship with the map, and the derived data
  stays ODbL.
* Sketchfab and Cesium OSM Buildings: evaluated, **no asset included**.
* `assets/` (including the unresolved police-vehicle provenance) is untouched.

Full obligations: [`LICENSING.md`](LICENSING.md).

## What the pipeline still needs

1. **Runtime integration**: a Chongqing material table (12 families, own 4 × 4
   atlas), a `city_chunks`-style plan from `massing_chunks.json`, and a
   `--map chongqing_cbd` selector that leaves the HK map untouched.
2. **Density infill** — the cached envelope holds 557 building ways over ~3.2 km²
   (~167/km²), well below the real Jiefangbei grain, so the CBD needs authored
   infill on top of the OSM footprints.
3. **Terrain / hillside stilts** — OSM has no elevation, and the Yuzhong slope is
   the signature Chongqing read.
4. **Height completion** for untagged residential ways (442 of 534 usable
   footprints currently use the typology default).
5. **Multipolygon buildings** (only outer way rings are extruded today).
6. **Signage art** — the emitted mask is a procedural technical sample.
7. **Per-district GI and roof-occlusion coverage** — the probe grid is a 96 × 18 ×
   96 m box at the origin and the roof map is ±64 m; both need re-anchoring for a
   kilometre-scale map.
8. **Ground pass** — roads, kerbs, crosswalks, retaining walls; only massing and
   facades are built here.
