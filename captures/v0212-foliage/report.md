# v0.2.12 Wave 1 — owner L (landscape): paper-leaf crowns on the 解放碑 square

Branch: `v0212/foliage`, based on `origin/v0212/base` (`2221b5e`).
Commits: `0344b69` (leaf pass), `a64e005` (far-tier density), `befb540` (CPU
evidence + this report), plus report-only follow-ups (see `git log v0212/foliage`).
No version bump, no push. Worktree stays on the branch (not detached).

## 1. What replaced what

`crates/GTCSA/src/city_chunks/foliage_cq.rs` no longer emits canopy blobs. The
V0.2.8 ellipsoid rings, their monochrome-quantised species materials and — most
importantly — the dark inner core mesh are gone. Everything the brief says to
keep is intact and is re-asserted by tests:

* same 19 legacy square slots (rows at 45.4 / 44.8 m, east row at 47.4 m) plus the
  nine perimeter-strip 银杏;
* same species split (12 plane / 7 camphor / 9 ginkgo), same fork heights,
  limb counts, twig counts, limb bends and trunk tubes;
* same Apple-platform (15.5 m) and cenotaph (27 m) exclusions, planter clearance,
  grate inner radius, 2.9 m planter footprint and sunken-court clearance;
* same destruction families for stone, grate and bed base, and a new organic
  carve family for the leaf sheet.

The crown primitive is now a folded paper card: two quads across the midrib with a
seeded dihedral, a quadratic tip droop, and alpha from an original RGBA atlas.
Cards are two-sided. Near tier stacks 10 (plane) leaf/cluster cards on every
terminal twig plus a stratified volume fill; mid tier uses fewer, larger
branch-oriented clusters on the limbs plus its own volume fill; far tier is a
sparse set of silhouette cards spread through the crown envelope (44 / 36 / 30
cards per plane / camphor / ginkgo tree). Beds are a
separate creeping recipe (hedge sprigs lying nearly flat over a clipped dark
base, with a planting gap around each tree).

Seeds are derived from the quantised world position and species, never from a
list index, so a crown is identical across chunk rebuilds and when a row is
reordered.

## 2. Atlas

`assets/maps/chongqing_cbd/textures/cq_leaf_atlas/` — 1024², 4 species rows ×
4 cutout variants, written by `tools/make_cq_proc_textures.py::leaf_atlas()`:

| row | species | cell 0 | cell 1 | cell 2 | cell 3 |
| --- | --- | --- | --- | --- | --- |
| 0 | 法桐 plane | lobed leaf | pair | 3-leaf sprig | ragged patch |
| 1 | 香樟 camphor | pointed oval | pair | 3-leaf sprig | ragged patch |
| 2 | 银杏 ginkgo | fan + notch | pair | 3-leaf sprig | ragged patch |
| 3 | hedge | creeping leaf | sprig | sprig | ragged patch |

Alpha coverage per cell 0.09–0.64 (asserted 0.06–0.70: no solid stamp, no empty
cell). Every blade has a centre vein, side veins, an asymmetric tip, a
left/right value split (0.93 / 1.05) and a base-to-tip gradient — the front/back
change is baked in and also produced by the fold normals. RGB under transparent
texels is dilated 6 px (alpha untouched), and partially transparent edge texels
are un-premultiplied before saving, so the CPU mip chain that `material.rs`
builds cannot average black into a leaf edge. A test walks every transparent
texel adjacent to an opaque one and fails if it is not dilated.

## 3. Render path

* Colour: leaves are opaque + `double_sided` + albedo-alpha cutout, so they take
  the existing `pbr_pipeline_double_sided`; the existing `pbr.wgsl` `alb_s.a < 0.45`
  discard and its `front_facing` normal flip are exactly the two-sided masked
  path needed. No leaf-only colour shader was added and `pbr.wgsl` is untouched,
  so no other vegetation changes.
* Shadow: `assets/shaders/shadow_masked.wgsl` + a second CSM depth pipeline
  (`PbrMaterial::alpha_test`). It binds the material group at group 1 and a
  linear sampler in the cascade group, samples the same albedo at the same
  interpolated UV with the same 0.45 cutoff and mip selection, so a leaf card
  casts dappled leaf shadow instead of its quad. Unmasked casters keep the
  vertex-only pipeline.
* No blended/sorted leaf transparency: alpha is a mask, depth writes stay on.
* Alpha-to-coverage is intentionally not enabled: every HDR/depth target in this
  renderer is single-sample (`multisample: Default`), where A2C is not available.
  The deterministic 0.45 cutoff is the shipped fallback; A2C belongs behind an
  MSAA target and is not part of this wave.
* Tiers: `LodRegistry::set_hysteresis` + `LodGroup::select_level_sticky`. A tier
  only changes once the distance clears the threshold by 14 % of it; hysteresis
  is opt-in per mesh and every other ladder keeps the stateless thresholds.
  Distances scale with crown radius (`d1 = 4·rx`, `d2 = 9·rx`, cull at `24·rx`),
  i.e. by projected size: plane 24/54 m, camphor 15/34 m, ginkgo 9/19 m.
* `Renderer::replace_raw_mesh_ds` now ORs the incoming flag with the mesh's
  existing one, so a carve rewrite cannot silently turn leaf cards back into
  single-sided geometry.

## 4. Counts (CPU census, `cargo test ... tiers_step_down -- --nocapture`)

```
[foliage-v0212] trees=28 props=36 leaf_draws=28 leaf_material_batches=1
                all_material_batches=7 shadow_casters=35
                near=36680 mid=14504 far=8400 bark=11742
                beds=6016 near+bark=48422
```

* Near frame, whole square: 48,422 tree triangles (v0.2.8: ~32.6 k) plus 6,016
  creeping-bed triangles. The increase is the cost of paper leaves; it stays
  below the 60 k tree budget and only one tier is resident in a frame.
* Material batches: 7 total for the whole plaza (bark, leaf, planter, soil,
  grate, bed base, creeping bed). All 28 leaf meshes share **one** leaf material
  because tint is per draw; the plaza prop loop now deduplicates materials by
  (family, surface constants, alpha flags), so the 1024² sheet is decoded once.
* Draws: 28 leaf draws (one per tree, whichever tier resolves) + 3 bark + 5 hard
  props. Shadow casters: 35 props; masked casters are the 28 crowns + bed cards.

## 5. Gate matrix

| Gate | Status | Evidence |
| --- | --- | --- |
| Backlit isolated crown | CPU mask only | `cpu/plane_near_*.png`, `cpu/camphor_near_*.png`, `cpu/ginkgo_near_*.png` (alpha-mask silhouette from the shipped atlas); lens-lit frame needs GPU |
| Eye-height row | CPU mask + poses | `cpu/*_near_0.0.png`; GPU pose `row_eye` in `tools/v0212_foliage_capture.sh` |
| Moving mid/far transition | covered | combined silhouette-coverage test (mid ≥ 55 % of near, far ≥ 55 %), hysteresis unit test, `tier_near/mid/far` poses at 15/35/65 m |
| 3 species identifiable by silhouette | covered | crown scale test (height/width gaps ≥ 0.3 / 1.2 m) + aspect separation (>0.10 between species) |
| No round core | covered | `core_coverage < 0.98` and edge isoperimetric quotient > 1.6 on 12 silhouettes per tier; no inner-core mesh exists |
| No card borders | partially | all atlas cells keep a ≥ 3 % inset from the cell edge and every UV is asserted inside one cell; the 1024² gutter is 10 px |
| No single-sided disappearance | covered by construction | leaf meshes are `double_sided`, `pbr_pipeline_double_sided`, and carve rewrites can no longer downgrade them |
| No floating shadows | covered by construction + shader parse test | masked CSM samples the same albedo/UV at the same cutoff (naga-parsed, no GPU) |
| Organic carve response | covered | `cq_leaf_atlas` → Organic profile; existing demolition tests still pass |
| Planter destruction | covered | `cq_planter_stone` / `cq_apple_metal` / `cq_plaza_hedge` unchanged |

Not verifiable in this environment: **no Vulkan ICD, no Xvfb, no GPU** (`/usr/share/vulkan`
absent, `vk_swiftshader`/`lavapipe` absent). `tools/v0212_foliage_capture.sh` is
written and syntax-checked but has not been executed; every GPU row above must
be re-run on a host with lavapipe or a real driver. The CPU silhouettes are
alpha-mask orthographic rasterisations of the exact shipped geometry and atlas,
not lit frames.

## 6. Checks run

* `cargo fmt --all` (unrelated formatting noise reverted).
* `cargo check --workspace --all-targets` — clean except the pre-existing
  `unused_mut` warning in `geography_cq.rs`.
* `cargo test --workspace` — 985 passed, 0 failed, 1 ignored.
* `cargo test -p engine_render --lib` — includes the naga parse test for
  `shadow_masked.wgsl` and the new LOD hysteresis test.
* `cargo build --locked --release -p GTCSA --bin GTCSA`.
* `python3 tools/make_cq_proc_textures.py --only cq_leaf_atlas` (deterministic,
  digest recorded below).

## 7. Host-registration request for C (already applied on this branch)

These are additive and are the only edits outside `foliage_cq.rs` + engine_render:

1. `geography_cq.rs`: `PropMesh` gained `double_sided`, `alpha_test` and
   `lods: Option<PropLods>`; `textured()` sets them to `false/false/None`.
2. `city_chunks/mod.rs`: the landmark loop registers `lods` through
   `add_mesh_with_lods` + `set_lod_group`/`set_lod_hysteresis`, applies
   `mesh.double_sided`, `material.with_alpha_test()`, and deduplicates prop
   materials.
3. `cbd_demolition.rs`: one arm, `cq_leaf_atlas` → Organic
   (`tree_leaf_cards`, carve 0.38, 15 m).

## 8. Risks

* +25 leaf draws and +25 destruction batches (one per tree, not per species).
  Per-tree meshes are what make projected-size tiering and local carving
  correct; if the draw budget is tighter than expected, grouping by row is the
  trade (coarser tier switch).
* After a carve, only the near (lod0) mesh is rewritten; mid/far keep the
  uncarved crown. Visible only while the camera is inside the near radius.
* Far tier at 24 m for ginkgo is aggressive (d2 = 19 m); the silhouette test
  passes but a real-GPU pop check at the ginkgo strip is still owed.

## 9. Digests (sha256)

```
92bdf7d4b57b76726d34ba4f856b6c60f069eaba15790b5779162eba8cd2e8b0  assets/maps/chongqing_cbd/textures/cq_leaf_atlas/albedo.png
92b318f64ef454159fe9bb03d8b06c21d7365f3b9e8969f03b01069201897da3  assets/maps/chongqing_cbd/textures/cq_leaf_atlas/normal.jpg
2f093595d81e60456196ead8d4cb979f9ad9e3697c6243b3dc31ef69f649e8b6  assets/maps/chongqing_cbd/textures/cq_leaf_atlas/rough.jpg
5453646e0c13098097919133b073d01f432668cecc9c01b731870ad4bb4e8d91  assets/maps/chongqing_cbd/textures/procedural_manifest.json
56857a3979b4f0aacafa785e46ee78ee3fd9b753df42ad62b783984bb87909e5  assets/shaders/shadow_masked.wgsl
d723b3b63084694b95a354bb3a12fa2cf8de76c3f3441f328bba2a38955e6838  crates/GTCSA/src/city_chunks/foliage_cq.rs
266b4e65ba507cb084e99343d1fc2dc134c2fde669e7bcf733cbe8b978969a9b  tools/make_cq_proc_textures.py
d3ffe5729a4052140b252af52409fecf35a583cb7066afd972a08838ee680b2f  tools/v0212_foliage_capture.sh
```

CPU silhouette evidence (36 frames, 3 species × 3 tiers × 4 yaws) is in `cpu/`;
`sha256sum cpu/*.png` reproduces their digests.

Reproduce the CPU evidence on any host:

```
python3 tools/make_cq_proc_textures.py --only cq_leaf_atlas
GTCSA_FOLIAGE_EVIDENCE=1 cargo test -p GTCSA --bin GTCSA city_chunks::foliage_cq -- --nocapture
```

GPU gate, on a host with lavapipe or a real driver:

```
cargo build --locked --release -p GTCSA --bin GTCSA
tools/v0212_foliage_capture.sh --tag after
```

## Mailbox patch

The integrator consumes code, not prose. The branch is published as a `git am`
stream relative to `origin/v0212/base` (`2221b5e`): the leaf pass, far-tier
density, CPU evidence, and report follow-ups. The stream is self-contained, so the
integrator does not need the branch or any out-of-band file.

```
<shared>/v0212-foliage/v0212-foliage.patch      # git format-patch 2221b5e..HEAD
<shared>/v0212-foliage/v0212-foliage.patch.sha256
```

Apply with `git am --3way < v0212-foliage.patch` on a checkout of `2221b5e`.
Verified by applying the patch to a throwaway worktree at `2221b5e`: every commit
replayed, worktree clean. The stream is ~1.7 MB because it carries the generated
atlas binaries inline (`albedo.png` 592 KB, `rough.jpg` 366 KB, `normal.jpg`
158 KB); the code delta alone is a few hundred KB. `Cargo.lock` gains one line
(`naga`, dev-dependency for the shader parse test).
