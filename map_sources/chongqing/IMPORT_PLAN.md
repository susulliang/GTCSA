# Chongqing CBD — Visual Build and Import Plan

Target: a playable **Jiefangbei** slice that reads as the dense, vertical,
neon-stained Chongqing CBD in the mood of *遗骸*, built with the existing CS3
renderer (no new shader features required for the first slice).

References: [`IMPORT_CONSTRAINTS.md`](IMPORT_CONSTRAINTS.md) for what the renderer
accepts, [`SOURCE_CATALOG.md`](SOURCE_CATALOG.md) for where the art comes from.

---

## 1. Envelope and chunk grid

* OSM envelope cached by `tools/fetch_osm.py`: `29.5488..29.5652 N`,
  `106.5678..106.5888 E` ≈ **1.7 × 1.8 km**.
* Chunk size is fixed at **128 m** (`CHUNK_SIZE_M`), so the full envelope is
  ~14 × 14 chunks. The first playable slice should be **8 × 6 chunks
  (1,024 × 768 m)** — the same footprint as the HK downtown — centred on the
  Jiefangbei pedestrian core, with the Jiangbeizui waterfront as the north edge.
* Every chunk GLB is emitted with origin `(cx * 128, 0, cz * 128)`; there is no
  rescaling at runtime and no negative-height geometry.

## 2. Massing by height and typology

Height source order: `height` tag → `building:levels * 3.3 + 1.2` → typology
default with deterministic ±15 % jitter. The census for the cached envelope is in
`models/massing/massing_report.json`.

| band | typology (OSM tags) | massing recipe | facade family |
|---|---|---|---|
| **≥ 120 m** | office / commercial landmark (`重庆环球金融中心` 340 m, `英利国际购物中心` 288 m, `重庆世界贸易中心` 262 m, `重庆时代广场` 195 m, `凯悦解放碑` 137 m) | podium 18 m at full footprint + tower inset to 70 % of the ring, one setback; crown box 6 m | `cq_curtain_glass`, tinted cooler than HK glass |
| **80-120 m** | office, hotel | single prism, optional 12 m podium if footprint > 2,500 m² | `cq_office_grid` / `cq_glass_warm_night` |
| **45-80 m** | apartments, residential, dormitory | prism with a 4-6 m podium band, roof bulkhead | `cq_old_tiles` / `ph_rect_facade_tiles` |
| **18-45 m** | residential, retail, mixed | prism, shopfront band on the street face | `cq_board_concrete` / `ph_concrete_tile_facade` |
| **< 18 m** | retail, market, garage, temple | single-storey prism, awning line at 4 m | `cq_shutter_steel` |
| **hillside/stilt** | any building on the Yuzhong slope | *not yet built* — needs terrain; plan is a stilt-column kit plus stepped plinths | concrete |

Deliberate composition rules:

1. **Vertical stack-up.** Chongqing reads as layered slabs, not isolated towers:
   keep the podium taller than HK (12-24 m) and let towers overlap in plan, so
   the street canyon is 8-14 m wide in the pedestrian core.
2. **Skyline rhythm.** Enforce at least one ≥ 200 m tower and a 120-160 m cluster
   within the 8 × 6 slice; do not average heights (the OSM gaps would flatten it).
3. **No flat roofs at street level.** Every roof gets a parapet (0.9 m) and at
   least one bulkhead/AC cluster so the top-down roof map and the snow/wet
   occlusion pass see structure.

## 3. Facades, windows and signage

### 3.1 Window strategy

Windows are **baked into the albedo**, not modelled and not a separate shader:
the renderer has one material per primitive and no glass/transmission path. Two
consequences:

* the night look comes from picking a warm-lit albedo family
  (`cq_glass_warm_night`) and raising the instance tint above 1.4 on the window
  bays, not from a separate window mesh;
* facade UV tiling must align with the storey height. `metres_per_tile` is
  chosen per family (4 m for glass, 2-3 m for tile/concrete) so a 3.3 m storey
  lands inside one texture tile; do not stretch UVs to fit a building.

### 3.2 Signage kit

Three sign types, each a thin box (0.12-0.25 m) offset 0.15 m from the facade:

| type | geometry | material | emission |
|---|---|---|---|
| fascia band | 0.9 m tall box along the shopfront, 6-12 m long | `cq_enamel_sign` | tint > 1.4, mask B = letters |
| blade sign | 0.6 × 2.4 m plate perpendicular to the wall, 4-8 m up | `cq_enamel_sign` | same |
| LED billboard | 2-4 m panel on the podium top edge | `cq_curtain_glass` + tint | whole-panel emission (mask A = 0) |

`cq_enamel_sign` is the only family shipping `surface_mask.png`. Real lettering
art still has to be authored; the shipped mask is a technical placeholder with
procedural strokes (see [`LICENSING.md`](LICENSING.md#4-signage-emission-mask-gtcsa-authored)).

### 3.3 Street-level detail

From the Poly Haven kit, instanced on the building bases and along the kerb:
`exterior_aircon_unit` (stacked on 45-80 m residential facades — the single
strongest Chongqing cue), `modular_fire_escape`, `rollershutter_door`,
`utility_box_01`, `concrete_road_barrier`. Props use the prop LOD ladder
(40 m / 110 m / 260 m) and are normalised to their declared target extent.

## 4. Roofs

* Roof deck: `cq_stained_concrete` at 2.5 m/tile, planar XZ UVs.
* Parapet ring 0.9 m high, same family, 0.3 m thick.
* Bulkheads (stair/lift overruns) 3 × 3 × 2.8 m, one per 600 m² of roof.
* Service clutter: AC condenser clusters, water tanks (cylinder, 2 m), satellite
  dishes (sphere section), vent pipes. These are also what makes the CSM
  self-shadowing readable from above.
* Roof height feeds `WeatherSystem::update_roof_map`
  ([weather.rs](../../crates/engine_render/src/weather.rs#L354-L393)), which is
  **±64 m around the world origin** at 1 m/texel. Until that map is tiled or
  re-anchored, snow/wet shelter is only correct in the origin chunk window.

## 5. LOD strategy

| tier | switch | content | budget |
|---|---|---|---|
| LOD0 | < 60 m | one batch per material family per chunk, full facade detail | ≤ 6 batches / chunk |
| LOD1 | 60-220 m | vertex-clustered (24-cell, ~35 % tris) | same material ids |
| HLOD | > 220 m | one box per building, **single atlas material**, one draw per chunk | ≤ 1 draw / chunk |
| prop LOD0/1/2 | 40 / 110 / 260 m | generated by `add_mesh_with_lods` | 1-2 draws per prop |

Rules:

* The HLOD must be a single material because the 220 m far field is where draw
  calls matter; the HK map uses its 4 × 4 facade atlas for this. Chongqing needs
  its own 12-family atlas (see §8).
* Do not ship explicit LOD meshes unless the generated cluster visibly breaks
  (thin signs, railings); the generator is cheap and consistent.
* Facades under 96 vertices are never simplified, so a one-primitive "box
  building" gets no LOD benefit — keep the facade split at material level.

Measured from the generated sample (7 × 7 chunk window around the tallest OSM
building, 896 m span): **41 non-empty chunks, 158 buildings, 3,946 triangles
(1,590 in the HLODs), 96.7 triangles/chunk, 3.6 primitives/chunk**. The massing
itself is deliberately cheap (roughly 25 triangles per building); the cost centre
is texture promotion and draw count, not geometry. Full census:
`models/massing/massing_chunks.json` and `massing_report.json`.

## 6. GI / weather interplay

* **GI probes** are a 96 × 18 × 96 m L1-SH volume anchored at the world origin
  ([gi.rs](../../crates/engine_render/src/gi.rs#L5-L8)). Options for the second
  map, in order of preference:
  1. re-anchor/expand the probe volume per active district (code change, keeps
     dynamic GI);
  2. bake one `StreetEnvCard` per district and switch it on region entry
     (`Renderer::set_street_env_card`, one card at a time);
  3. accept the origin-only volume for the first slice and keep gameplay inside
     it — **not** acceptable for an 8 × 6 slice.
* **Wetness / monsoon.** `WeatherMode::Monsoon` drives the wetness uniform; the
  shader darkens and smooths vertical faces, adds rain streaks and pools water
  only where the mask R (basin) is high and the cover G is low
  ([pbr.wgsl](../../assets/shaders/pbr.wgsl#L387-L416)). Author basins on road
  crowns and recessed plazas, not on every surface.
* **Night.** Sign emission + bloom mips (5 on Standard) do the neon work. Keep
  emitted albedo bright and the housing dark so bloom reads as lettering, not as
  a glowing slab.
* **Fog/mist.** The shader's mist band is distance-based; because the CBD has a
  river, plan the waterfront buildings to sit inside the mid band so the far
  bank fades instead of popping.
* **Snow** is a HK-weather artifact; Chongqing should use `Monsoon`/`Clear` as
  the defaults, and the snow path is only a debug view. Snow accumulation still
  depends on the ±64 m roof map, same caveat.

## 7. `--perf` validation targets

Run the same shape as the wave gate:
`--gta --quality performance --stats --perf` for ≥ 600 s
([gate_v026.sh](../../tools/gate_v026.sh#L318-L336)), then a Standard run for
visual parity. Provisional targets for the 8 × 6 slice (to be reconciled against
the HK downtown baseline in the same session):

| metric | target |
|---|---|
| frame p95, Performance 1080p | ≤ 16.7 ms |
| frame p99 | ≤ 25 ms |
| frames ≥ 100 ms after the first 60 s | 0 |
| frames ≥ 50 ms | < 1 % of the window |
| draw calls at street level (whole slice) | ≤ 450 |
| facade batches per chunk | ≤ 6 |
| HLOD draws per chunk | 1 |
| texture promotions per 100 m of travel | ≤ 8 (2/frame upload budget) |
| streamed texture VRAM (12 families, 1K, RGBA8) | ≤ 400 MB (≈ 12 × 16 MB high set + low mips) |
| massing triangles per chunk | ≤ 40 k (measured sample is far below) |

Also verify no `[materials-qa]` fallback lines for the Chongqing families in the
run log: a missing directory silently falls back to a flat colour and would show
up as "flat" buildings rather than an error.

## 8. Runtime integration (not done in this pass)

The sample set is source-side only; nothing is wired into the game yet. The
integration steps, in order, are:

1. Add a `ChongqingFacade` material table (12 families, explicit
   `metres_per_tile`, fallback rgb/rough/metal from `textures_manifest.json`)
   beside — **not inside** — `FacadeMaterial`, so the HK 4 × 4 atlas order and its
   tests do not shift.
2. Add a `map_sources/chongqing` runtime namespace (or copy the approved subset
   into `assets/maps/chongqing/` in a separate, licensed change) and register the
   materials through `PbrMaterial::from_dir_streaming` + `add_streaming_material`.
3. Convert `massing_chunks.json` + the chunk GLBs into a `city_chunks`-style
   plan: per-chunk facade batches keyed by family, one HLOD batch, one ground
   plate. Reuse `add_mesh_with_lods`, the 48 m / 130 m batch distances and the
   220 m HLOD switch.
4. Build the Chongqing 4 × 4 atlas (12 families) for the far field, with
   `<family>/normal_low.jpg` and `rough_low.jpg` companions, and a
   `facades_manifest.json` whose `materials[].id` matches the family ids.
5. Add the map selection (`--map chongqing_cbd`) without touching the HK map or
   its data files; add a gate test that asserts chunk counts, material ids and
   the ODbL attribution string.

## 9. What is still missing

* **Terrain and hillside stilts.** OSM has no elevation; Yuzhong's slope is the
  most recognisable Chongqing feature after density and needs a heightfield or
  hand-authored plinths.
* **Footprint density.** The cached envelope holds 557 building ways over
  ~3.2 km² (~167/km²), well below the real Jiefangbei grain; OSM coverage in the
  CBD is partial. A dense CBD needs authored infill (procedural lot subdivision
  inside the OSM blocks, HK `city_chunks` style) on top of the real footprints.
* **Multipolygon buildings and courtyards** (only outer way rings are extruded).
* **Height completion** for untagged residential ways (442 of the 534 usable
  footprints use the typology default, not a survey).
* **Signage art** — the mask is procedural; storefront lettering, shop names and
  brand-free blade signs need authoring.
* **Per-district GI / roof-map coverage** as described in §6.
* **Decimation** for heavy CC0 props (the Poly Haven modular facade kits measure
  ~270 k triangles, 15 MB at 512 px textures, and are not shipped in the sample
  set for that reason).
* **Ground detail** — road markings, kerbs, crosswalks, retaining walls; the
  textures exist but the geometry is a later pass.
