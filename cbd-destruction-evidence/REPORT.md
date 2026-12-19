# CBD shoot-to-break: facades join procedural destruction (by material ID)

Branch: `feat/cbd-destruction` @ `1af0bdb` (local only, not pushed)
Base: `origin/cbd-facades` `6fb6a03` (32 commits ahead of `origin/main` `30a0ec7`)

## 0. Pull result, and why the base is not `main`

`git fetch origin '+refs/heads/*:refs/remotes/origin/*'` moved nothing for `main`:
`origin/main` is still `30a0ec7` ("Correct the Wan Chai zero-owner plot-limit
wording", 2026-12-18 05:25 +0800). `main` contains no Chongqing code at all.

The CBD slice that the attached screenshot shows (`MAP: CHONGQING – JIEFANGBEI
CBD`) lives on `origin/cbd-facades`, which is also `origin/chongqing/playable`
(`6fb6a03`, 2026-12-19 14:01 +0800, +32 commits over `main`). Working on `main`
was not possible without inventing the map, so the branch is based on
`origin/cbd-facades`. No CBD layout, lot document, metamap or facade texture was
touched — `git diff --stat` covers 10 source files plus one new module.

## 1. Audit: how the engine decides what breaks

**Weapon impact path** — [ballistics.rs](file:///workspace/GTCSA-fyjg16z1/crates/GTCSA/src/ballistics.rs)
resolves every ray hit by `ColliderKind`:

| tag | result |
| --- | --- |
| `DestructibleWorldBatch` | `DestructionSystem::damage_mesh_batch` → carve/deform, collider rebuild, shards |
| `VoxelWall` / `DestructibleWall` / `DestructibleProp` / `FractureProp` | cell/prop destruction |
| `StaticWorld`, `DynamicProp`, `Building`, `_` | **decal + surface chips only** |

**Break policy** — [mesh_destruction.rs](file:///workspace/GTCSA-fyjg16z1/crates/engine_physics/src/mesh_destruction.rs)
`DestructibleBatch::apply_impact`:
damage stacks only inside an 18 cm spot (`accumulate_damage`); the surface opens
when accumulated damage beats a style threshold (`Shatter` 8, `Crumble` 115,
`ChipAndBreach` 185 × strength, `DentAndSpark` 240) **and** a ≤ 0.75 m thickness
probe finds a clean thin wall; mesh deformation is gated on impact radius
≥ 0.11 m (small arms skipped unless below the 45 % "spall" mark); carving
subdivides near the hit, drops triangles, caps the rim and rebuilds the collider
(trimesh ≤ 12k tris, else ≤ 160 compound cells).

**Why the CBD only ever got decals** — [main.rs](file:///workspace/GTCSA-fyjg16z1/crates/GTCSA/src/main.rs) `init_v023_city` registered
the slice's collision from `geography_cq::expansion_colliders()`: one axis-aligned
`StaticWorld` box per parcel, every one tagged `MaterialKind::Concrete`. So:

1. the tag was `StaticWorld` → the decal arm, never the destruction arm;
2. the box was the *inscribed* AABB of a **yawed** footprint, so on rotated
   parcels it protruded in front of the visible facade — rounds hit an invisible
   surface;
3. the facade geometry itself was only a chunk LOD mesh that nothing ever told
   the destruction system about.

## 2. Change (material / impact / destruction-policy only)

* **`MaterialKind::LedScreen`** (`engine_core/math.rs`): emissive sheet, `Shatter`,
  strength 0.14, low penetration cost, `ColliderTag` unpack/`mat_kind_code` entries.
* **`DemolitionProfile`** (`engine_physics/mesh_destruction.rs`): per-batch surface
  policy — `props`, `breach_threshold`, `thin_shell` (one-surface massing walls have
  no back face for the thickness probe), `min_effect_radius` (readable spall), and
  `widen_with_sustain` (sustained fire keeps widening a shattered opening, capped at
  2.6×). `DestructibleBatch::new_with_profile` registers with it; default stays
  `MaterialKind::props()` so every existing map is unchanged.
* **`DestructibleBatch::drawn_by_map`**: city batches are already submitted by their
  chunk LOD ladder; the destruction draw pass skips them while still rewriting the
  shared `mesh_id`.
* **`crates/GTCSA/src/city_chunks/cbd_demolition.rs`** (new): the registry.
  Resolved by **material ID / building type**, never by instance:

  | key | material | style | opens at |
  | --- | --- | --- | --- |
  | `cq_curtain_glass` | glass | Shatter | 6 |
  | `cq_glass_warm_night` | glass | Shatter | 9 |
  | `cq_old_tiles` | stone cladding | ChipAndBreach | 88 |
  | `ph_rect_facade_tiles` | stone cladding | ChipAndBreach | 96 |
  | `cq_board_concrete` | concrete | Crumble | 95 |
  | `ph_concrete_tile_facade` | concrete | Crumble | 105 |
  | `cq_office_grid` | metal mullion grid | DentAndSpark | 190 |
  | podium band (building type) | stone cladding | ChipAndBreach | 80 |
  | `cq_led_*` prop texture | LED media wall | Shatter | 5 |

* **Registration** (`city_chunks/mod.rs`): every facade-family batch per chunk joins
  as one live batch sharing the chunk's LOD0 mesh (`d1 == d2` for the slice so a
  hole is not replaced by the intact 48 m LOD1), and LED media props register
  instead of drawing statically. `geography_cq::expansion_colliders()` drops parcel
  envelope boxes for parcels whose shell collider now owns collision
  (`demolition_lot`, a plaza-radius predicate — no ids).
* **Ballistics**: `DestructibleWorldBatch` reads `destruction.mesh_batch_props(id)`
  instead of the coarse collider tag, and LED gets its own debris/audio/particle
  mapping.

## 3. Verification (software raster)

Host has no GPU; lavapipe (`mesa-vulkan-drivers`) + Xvfb `:99`, same software path
as earlier smoke captures. `apt` was repointed to a mainland mirror and routed
through the host proxy; that is host-only config, nothing in the repo.

```
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json DISPLAY=:99 \
./target/debug/GTCSA --map chongqing_cbd --screenshot OUT.png --screenshot-size 1280x720 \
  --no-hud --tod 12 --cam-pos 353,88,666 --look-at 353,88.6,660 [--test-shatter]
```

`--test-shatter` on the second city now fires an AK burst at whatever facade the
capture camera framed (probe ray → `DestructibleWorldBatch` → 18 rounds on one
18 cm spot + a ring of short bursts) and logs what happened.

```
[city] hk_city chunks=36 authored=4 lots=139 batches=142 hlod_meshes=36 hlod_tris=3640 high_tris=3640
[city] ground colliders ground=46 backstop=0 buildings=3 total=49          # was buildings=142
[cq-destruction] live facade batches=146 shells=142 dressing=4 by material:
  concrete_board=16 concrete_tile=10 glass_curtain=17 glass_curtain_warm=3
  led_media_wall=4 metal_mullion_grid=25 podium_stone_cladding=36
  stone_cladding=5 stone_cladding_rect=30
[cq-capture] burst batch=87 pos=Vec3(353.0, 88.577385, 660.22595) rounds=26 breached=12 smashed=22 debris=124
[cq-capture] batch=87 material=Stone style=ChipAndBreach tris=10->30820 hole=true drawn_by_map=true
[capture-budget] world_draws=376 visible_draws=177
```

Evidence (1280×720, same pose before/after):

| family | before | after |
| --- | --- | --- |
| stone cladding podium | [1-podium-stone-before.png](1-podium-stone-before.png) | [1-podium-stone-after.png](1-podium-stone-after.png) — torn opening + rubble |
| LED media wall | [2-led-media-before.png](2-led-media-before.png) | [2-led-media-after.png](2-led-media-after.png) — burst panel + falling lit shards |
| glass curtain wall | [3-glass-curtain-before.png](3-glass-curtain-before.png) | [3-glass-curtain-after.png](3-glass-curtain-after.png) — shattered pane + glass |
| board concrete | [4-concrete-before.png](4-concrete-before.png) | [4-concrete-after.png](4-concrete-after.png) — spall + craters |

`1-podium-stone-after-zoom.png` is the money shot: the 4.2 m stone podium band has a
~1.5 m ragged hole with cladding slabs on the pavement.

Tests: `cargo test --workspace` → 745 (GTCSA) + 71 + 27 (engine_physics) + 21
(engine_core) + 15 + 6 + 4 + 3, 0 failed. New coverage:
`glass_facade_shell_opens_on_the_first_round`,
`concrete_facade_shell_spalls_then_opens`,
`facade_policy_overrides_the_collider_tag_ballistics` (engine_physics);
`every_cbd_family_is_registered`, `glass_and_led_open_on_the_first_burst`,
`concrete_stone_and_metal_need_sustained_fire`, `every_shell_policy_declares_a_single_surface`,
`concrete_stone_and_metal_spall_at_rifle_scale`, `only_media_walls_join_from_the_prop_draws`
(GTCSA). `cargo fmt` applied.

## 4. Limits / what I did not verify

* Breaching a shell opens a **hollow** interior (massing shells have no floors): the
  player can shoot in and walk into the empty volume. The parcel envelope boxes are
  gone, so there is no invisible second wall either.
* A batch is the whole chunk-family mesh, so the first hole flips the batch to
  double-sided (pre-existing engine behaviour, now applied to merged city batches).
* Sustained widening is opt-in per policy (`widen_with_sustain`); masonry keeps its
  calibrated one-shot pocket size, so a *single* rifle round on concrete chips, and
  a burst opens it.
* Metal is registered as the `cq_office_grid` mullion grid (25 batches) and is unit
  tested, but I have no dedicated metal screenshot — the metal face I could frame was
  either inside another tower or unlit.
* Damage is client-side only (the repo has no server-authoritative sim yet); nothing
  about the network command types changed.
* Rendering/perf numbers come from lavapipe, not a GPU: `temp`/frame time from this
  host says nothing about real hardware.
* Mirror settings (apt → tuna, cargo already tuna) were applied on the host only and
  are not in the commit.

## 5. Handoff

* Bundle: `/trae/shared/agv2_d042ed23098c74561c1bbe84840469dcec82b6b8/cbd-destruction/feat-cbd-destruction.bundle`
  (66 MB, `git bundle verify` → okay; ref `refs/heads/feat/cbd-destruction` = `1af0bdb`,
  prerequisite `30a0ec7` = `origin/main`).
* sha256: `71520e4a21201102bef14f241b92ef5a21dab0c56276bf4a1c5d0a60afc80f33`
* Apply: `git fetch /path/feat-cbd-destruction.bundle feat/cbd-destruction:feat/cbd-destruction`
  (needs `origin/main` `30a0ec7` present; the bundle also carries the 32 CBD-slice
  commits from `origin/cbd-facades`).
* Round-trip checked: fetched into a fresh non-shallow clone of
  `https://github.com/susulliang/GTCSA` → `feat/cbd-destruction` = `1af0bdb`,
  `git rev-list --count feat/cbd-destruction ^main` = 33. (This sandbox's own
  working clone is shallow, which is why `git bundle verify` was the in-place check;
  `origin/main` really is still `30a0ec7`.)
* Evidence images live in the workspace at `cbd-destruction-evidence/` and are
  deliberately **not** committed (same convention as the earlier smoke captures).
