# CS3 Import Constraints — what the renderer actually accepts

This is the contract the Chongqing source pipeline is built against. Every claim
below is read from the current tree (`engine_render`), not from an external spec;
line references are to the files in this repository.

The one-line summary: **one UV channel, PNG/JPEG textures decoded to RGBA8, three
fixed channel maps plus an optional packed mask, no material uniforms, no
compression containers, 128 m chunks, three LOD tiers.**

---

## 1. Mesh

### 1.1 Vertex format

One interleaved vertex, 12 floats / 48 bytes
([mesh.rs](../../crates/engine_render/src/mesh.rs#L6-L38)):

| attribute | shader location | format |
|---|---|---|
| position | 0 | `Float32x3` |
| normal | 1 | `Float32x3` |
| uv | 2 | `Float32x2` |
| tangent | 3 | `Float32x4` (xyz + handedness w) |

Consequences for imported models:

* **One UV set only.** No `TEXCOORD_1`, no lightmap UV, no vertex colours, no
  second tangent basis. A Source/glTF asset that relies on a second UV channel
  must be rebaked into `TEXCOORD_0`.
* **Tangents are required for normal mapping.** If a glTF has no `TANGENT`,
  `load_gltf_cpu` fills `[1, 0, 0, 1]` for every vertex
  ([mesh.rs](../../crates/engine_render/src/mesh.rs#L711-L714)), which is wrong for
  arbitrary geometry. `tools/fetch_models.py` generates tangents at conversion.
* World geometry is not skinned. Skinned GLBs only work through the character
  path (`character_rig.rs`), never through the world/chunk path.

### 1.2 Accepted containers and formats

* glTF 2.0 `.gltf` + `.bin` or `.glb`, parsed by the `gltf` crate
  (`gltf = 1.4`, features `extras`, `KHR_materials_emissive_strength`).
* FBX, OBJ, USD, USDZ are **not** loadable at runtime. Convert offline (the repo
  already does this in `tools/fbx_probe.py` / `tools/convert_caiman.py`).
* Images are decoded by `image 0.25` with **only** `png`, `jpeg`, `hdr` enabled
  ([Cargo.toml](../../Cargo.toml#L14)). KTX2, Basis, DDS, WebP, TIFF, EXR are
  rejected. There is **no GPU texture compression path**: every texture is
  uploaded as RGBA8, so VRAM is `w * h * 4 * 4/3` bytes.
* Draco / meshopt compression is not enabled in the `gltf` feature set; ship
  uncompressed buffers.

### 1.3 What the prop loader does to your model

`GpuMesh::load_gltf_cpu` ([mesh.rs](../../crates/engine_render/src/mesh.rs#L684-L750)):

* merges **every** mesh primitive of the document into one `CpuMesh`;
* **ignores node transforms** and skins — geometry is used in mesh-local space;
* normalises the result: centre on the AABB, then scale so the largest extent
  equals `target_extent`. Units in the file therefore do not matter, but
  non-uniform node scales baked into a node transform *do* get lost;
* falls back to `+Y` normals and `[0, 0]` UVs when the attributes are missing.

For anything with a node hierarchy or several placed copies, use the prefab path
in `map_hk_cyberpunk.rs` ([load_gltf_prefab](../../crates/GTCSA/src/map_hk_cyberpunk.rs#L298-L470)),
which walks nodes, applies transforms, batches per material and keeps a
bottom-centre pivot.

### 1.4 Instancing and draw batching

* Instances are a growable storage buffer of `model: mat4` + `tint_snow: vec4`
  indexed by `@builtin(instance_index)`
  ([renderer.rs](../../crates/engine_render/src/renderer.rs#L70-L122),
  [pbr.wgsl](../../assets/shaders/pbr.wgsl#L25-L32)).
* All variation between instances is `model` matrix and `tint_snow.rgb` tint.
  There are **no per-instance material parameters**, so building-to-building
  variety must come from choosing a different material family, from the tint,
  or from tiled texture detail.
* Draws are keyed by `(mesh_id, material_id)`; the chunk builder merges every
  primitive that shares a material into one batch. Fewer material families per
  chunk = fewer draw calls.

### 1.5 Chunk contract

`CHUNK_SIZE_M = 128`
([lod.rs](../../crates/engine_render/src/lod.rs#L20-L21)). The HK city grid is
`10 x 6` chunks = `1,280 x 768 m`. The massing builder emits one GLB per 128 m
chunk with a `(cx * 128, 0, cz * 128)` origin so a chunk can be instanced at
that origin without rescaling.

---

## 2. Textures

### 2.1 File names and channel packing

`PbrMaterial` looks for exactly these names inside the material directory
([material.rs](../../crates/engine_render/src/material.rs#L179-L286)):

| file | meaning | colour space |
|---|---|---|
| `albedo.jpg` / `albedo.png` | base colour (alpha < 0.45 is discarded — cutout) | sRGB |
| `normal.jpg` / `normal.png` | tangent-space normal, **OpenGL +Y** | linear |
| `rough.jpg` / `rough.png` | packed **ARM: R = AO, G = roughness, B = metallic** | linear |
| `surface_mask.png` | optional packed mask (see 2.4) | linear |

Notes:

* There is no separate `metalness`/`ao` slot at runtime. The shipped HK packs
  keep `roughness.jpg`, `ao.jpg`, `metalness.jpg` as *audit* maps beside `rough.jpg`;
  only `rough.jpg` is sampled.
* Roughness is clamped to `[0.06, 0.98]` in the shader
  ([pbr.wgsl](../../assets/shaders/pbr.wgsl#L347)); albedo alpha < 0.45 discards
  the fragment ([pbr.wgsl](../../assets/shaders/pbr.wgsl#L331-L334)).
* Normal maps must be OpenGL +Y (green up). Convert DirectX (−Y) maps by
  inverting green. The `normal.jpg` in each family is exactly the trimmed
  `*_normalgl` source.

### 2.2 Size and streaming budget

* Always-resident low mip: **128 px** (`LOW_MIP_SIZE`).
* Streamed high set: **1024 px** on Standard/Ultra, **512 px** on Performance.
* Promotion when a referencing draw is closer than `high_res_tex_radius`
  (95 m Standard, 55 m Performance, 150 m Ultra); eviction at 130 m.
* The decode clamps requests to `[128, 4096]` and preserves aspect ratio
  ([streaming.rs](../../crates/engine_render/src/streaming.rs#L202-L279)).
* Only 2 material sets upload per frame; a map that promotes dozens of 1K
  families at once will visibly pop.

Practical rule: ship **1K** families (1024 longest edge). Higher source
resolutions are wasted because the streamed set is 1K and the resident set is
128. The `*_low.jpg` 128 px thumbnails in the HK packs are audit artefacts of the
old pipeline — the current decoder derives the low mip from the full map — but
this pipeline keeps emitting them so `validate_samples.py` can compare both.

### 2.3 Sampling / UV rules

* One `repeat` sampler for all world materials
  ([pbr.wgsl](../../assets/shaders/pbr.wgsl#L16-L23)); UVs may exceed `[0, 1]`.
* **No `KHR_texture_transform`.** The shader samples `in.uv` directly, so the
  physical metres-per-tile must be baked into the UVs at build time. This is why
  every massing primitive declares `extras.metres_per_tile`.
* No parallax depth (`arm.a`) except on the glass interior path
  (`tint_snow.w` in `(-1.5, -0.5)`), so ARM alpha is free for a depth map if a
  family wants interior parallax — HK's facade glass uses it.

### 2.4 Packed surface mask (signage, puddles, shelter)

Optional `surface_mask.png`
([material.rs](../../crates/engine_render/src/material.rs#L31-L36),
[pbr.wgsl](../../assets/shaders/pbr.wgsl#L19-L23)):

| channel | meaning |
|---|---|
| R | gutter / basin (puddle pooling weight) |
| G | cover / shelter (dry under awnings) |
| B | **sign-letter emission mask** |
| A | presence (>= 0.5 → mask active) |

When A < 0.5 the shader keeps the legacy panel-wide behaviour, so a family
without a mask is always safe. This is the only mechanism for localising sign
emission; without it the entire quad emits.

### 2.5 Multi-family atlas

A directory whose name is **not** listed in `../facades_manifest.json` and which
contains only `albedo.jpg` is treated as a `4 x 4` atlas; the families listed in
that manifest provide the per-cell normal and ARM channels
([material.rs](../../crates/engine_render/src/material.rs#L1134-L1272)). The
manifest schema is `{ "materials": [ { "id": ... } ] }`. The grid is hard-coded to
4×4 (16 cells, 12 used by HK), so the Chongqing facade table must be its own
enum/atlas, not an append to `FacadeMaterial` (see
[city_chunks/mod.rs](../../crates/GTCSA/src/city_chunks/mod.rs#L675-L681)).

---

## 3. Material / shader expectations

Bind group 1 is fixed: albedo, normal, ARM, mask
([material.rs](../../crates/engine_render/src/material.rs#L38-L96)). There is no
per-material uniform block, so:

* no per-material roughness/metallic scalar at runtime — they are baked into
  `rough.jpg`, or supplied as the solid fallback of the material constructor;
* no normal scale, no emissive colour slot, no clearcoat/transmission/sheen.

**Emission** is derived from the instance tint: `max(tint.rgb - 1.4, 0) * albedo * mask.b`
([pbr.wgsl](../../assets/shaders/pbr.wgsl#L528-L534)). To make a sign glow you
must (a) exceed 1.4 in the instance tint on the sign draw, (b) make the letters
bright in albedo, and (c) ship a `surface_mask.png` whose B channel is the
lettering.

**Lighting features that assume tiled, metre-UV world geometry**
([pbr.wgsl](../../assets/shaders/pbr.wgsl#L360-L416)):

* world-space procedural grime/rust/rain streaks keyed to `world_pos` — free
  detail, but it means UV scale is visually reinforced;
* wetness pooling needs `face_sign`/geometric up and, with a mask, the R basin;
* snow/roof occlusion samples a **128 × 128 roof height map covering ±64 m around
  the world origin** ([weather.rs](../../crates/engine_render/src/weather.rs#L354-L393)).
  The map is rebuilt from roof AABBs. Beyond ±64 m the lookup clamps, so on a
  1+ km map wetness/snow shelter is only authored near the origin until the roof
  map is tiled or re-anchored.

**GI** is a `16 × 4 × 16` L1-SH probe grid at 6 m spacing anchored at
`(-45, 1, -45)` ([gi.rs](../../crates/engine_render/src/gi.rs#L5-L8)), i.e. a
96 × 18 × 96 m box around the origin. A second, much larger map needs either a
re-anchored probe volume or baked per-district `StreetEnvCard`s. The street card
is a single global uniform ([lighting.rs](../../crates/engine_render/src/lighting.rs#L95-L150),
[renderer.rs](../../crates/engine_render/src/renderer.rs#L1038-L1046)) — one card
at a time, switched per region.

---

## 4. LOD

* Prop ladder: LOD1 at **40 m**, LOD2 at **110 m**, cull at **260 m**.
* Building/chunk ladder: LOD1 at **60 m**, combined HLOD at **220 m**, cull at
  **1,400 m**.
* Generated LOD1 uses a 24-cell vertex cluster (~35 % triangles), LOD2 a 10-cell
  cluster (~12 %) ([lod.rs](../../crates/engine_render/src/lod.rs#L23-L37)).
* `Renderer::add_mesh_with_lods` accepts explicit tiers and generates any that are
  `None` ([renderer.rs](../../crates/engine_render/src/renderer.rs#L1066-L1108)).
  Chunk HLOD at 220 m must be a **single material** draw — the HK map uses the
  4×4 atlas for that.
* Meshes under 96 vertices are never simplified.

Implication for Chongqing: per chunk, keep LOD0 facade batches small (one batch
per material), and ship an explicit HLOD box mesh using one roof/facade family
so the far field is one draw per chunk.

---

## 5. Culling and visibility

Distance tiers come from world extent
([culling.rs](../../crates/engine_render/src/culling.rs#L22-L85)):

| tier | extent | budget | shadow cut |
|---|---|---|---|
| small prop | < 1.2 m | 95 m × lod_bias | 60 m |
| medium prop / vehicle | < 7.0 m | 260 m × lod_bias | 110 m |
| building | >= 7.0 m | 1,400 m (hard) | infinite |

Buildings are never distance-culled inside 1.4 km; the map must therefore keep
per-chunk triangle counts bounded rather than rely on culling.

---

## 6. Quality presets and `--perf`

From [quality.rs](../../crates/engine_render/src/quality.rs#L71-L140):

| knob | Performance | Standard | Ultra |
|---|---|---|---|
| render scale | 0.75 | 1.0 | 1.0 |
| CSM | 2 × 1024 hard | 4 × 1536 4-tap | 4 × 2048 9-tap soft |
| GTAO | off | 4×2 | 6×3 bilateral |
| bloom mips | 3 | 5 | 5 |
| volumetric steps | 12 | 24 | 36 |
| particle fraction | 0.30 | 0.70 | 1.0 |
| LOD bias | 0.70 | 1.0 | 1.35 |
| high-res texture radius | 55 m | 95 m | 150 m |

`--perf` (or `--stats`) enables the bounded W0 profiler
([main.rs](../../crates/GTCSA/src/main.rs#L262-L270),
[perf_diagnostics.rs](../../crates/GTCSA/src/perf_diagnostics.rs#L1-L20)): a
1,024-frame ring, a 512-frame p50/p95/p99 window, a hitch ring at 50/100/200 ms
and nine CPU stage timings. The wave gate runs
`--gta --quality performance --stats --perf` for a fixed number of seconds
([gate_v026.sh](../../tools/gate_v026.sh#L318-L336)); the Chongqing budget below
is expressed in the same terms.

---

## 7. Hard repository rules for this pass

* `assets/` (462 MB licensed art, unresolved police-vehicle provenance) is
  **read-only** for this workstream.
* `target_look/`, `captures/`, `docs/`, `roadmaps/`, `CHANGELOG.md` and the
  version numbers are untouched.
* HK map data (`assets/maps/hk_downtown`, `map_hk_*.rs`, `city_chunks`) is
  untouched.
* New art lives under `map_sources/chongqing/{textures,models}` and is not yet
  referenced by the runtime; wiring it up is a separate change to
  `city_chunks`/`runtime_paths` with its own tests.

## 8. Import checklist

1. Source is CC0 (or ODbL for OSM-derived geometry) with a recorded URL.
2. Mesh: glTF 2.0, triangles only, one UV set, unit normals, tangents present.
3. Textures: 1K PNG/JPEG, `albedo` sRGB, `normal` OpenGL +Y, `rough` = ARM.
4. UVs tile in metres; the family declares `metres_per_tile`.
5. Signage: lettering in albedo + `surface_mask.png` B channel + instance tint > 1.4.
6. Chunks are 128 m, origin on the chunk lattice, HLOD mesh per chunk.
7. `python3 map_sources/chongqing/tools/validate_samples.py` passes.
8. Only then add a runtime chunk/material registration and a gate test.
