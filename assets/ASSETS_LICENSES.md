# Asset Licenses & Attribution Ledger

All external assets downloaded for **CS3** are licensed under Creative Commons Zero (**CC0 1.0 Universal**).

## PBR Materials (1K) — Poly Haven (CC0)
- `assets/textures/snow_02/` — Poly Haven (`snow_02`, CC0)
- `assets/textures/anti_slip_concrete/` — Poly Haven (`anti_slip_concrete`, CC0)
- `assets/textures/brown_planks_03/` — Poly Haven (`brown_planks_03`, CC0)
- `assets/textures/brick_wall_001/` — Poly Haven (`brick_wall_001`, CC0)
- `assets/textures/blue_metal_plate/` — Poly Haven (`blue_metal_plate`, CC0)

## 3D Props, Weapons & Lights (glTF 2.0, 1K) — Poly Haven (CC0)
- `assets/models/bolt_action_rifle_7_62/` — Poly Haven (`bolt_action_rifle_7_62`, CC0)
- `assets/models/service_pistol/` — Poly Haven (`service_pistol`, CC0)
- `assets/models/stick_grenade/` — Poly Haven (`stick_grenade`, CC0)
- `assets/models/fish_knife/` — Poly Haven (`fish_knife`, CC0)
- `assets/models/old_military_crate/` — Poly Haven (`old_military_crate`, CC0)
- `assets/models/wooden_military_crate/` — Poly Haven (`wooden_military_crate`, CC0)
- `assets/models/barrel_03/` — Poly Haven (`barrel_03`, CC0)
- `assets/models/concrete_road_barrier/` — Poly Haven (`concrete_road_barrier`, CC0)
- `assets/models/ammo_box/` — Poly Haven (`ammo_box`, CC0)
- `assets/models/caged_hanging_light/` — Poly Haven (`caged_hanging_light`, CC0)

## Rigged Characters (glTF 2.0) — Quaternius (CC0 1.0)
Converted to the CS3 17-bone AnimGraph skeleton with `tools/retarget_character.py`
(source joints collapsed onto the canonical bones, source flat material colors baked
into small palette PNGs). Only the converted `*_rigged.glb` files are committed.

- `assets/characters/swat_rigged.glb` — Quaternius **Ultimate Modular Men Pack**, `Swat` (CC0 1.0)
  - Upstream: https://quaternius.com/packs/ultimatemodularcharacters.html
  - Direct download used: https://github.com/trebeljahr/quaternius-showcase (`public/glb/modular_men/Swat.glb`; the mirror keeps the upstream CC0 license, see its `LICENSES.md`)
- `assets/characters/scifi_rigged.glb` — Quaternius **Ultimate Modular Women Pack**, `SciFi` (CC0 1.0)
  - Upstream: https://quaternius.com/packs/ultimatemodularwomen.html
  - Direct download used: https://github.com/trebeljahr/quaternius-showcase (`public/glb/modular_women/SciFi.glb`; CC0 per mirror `LICENSES.md`)
- `assets/characters/punk_rigged.glb` — Quaternius **Ultimate Modular Men Pack**, `Punk` (CC0 1.0)
  - Upstream: https://quaternius.com/packs/ultimatemodularcharacters.html
  - Direct download used: https://github.com/trebeljahr/quaternius-showcase (`public/glb/modular_men/Punk.glb`; CC0 per mirror `LICENSES.md`)

The pre-existing `sul_rigged.glb`, `ai_robot_rigged.glb`, and `cyber_ninja_rigged.glb`
are unchanged by this addition.

## Loot Props (v0.2.1) — procedural, CC0 1.0
All nine extraction-loot props under `assets/models/loot/` are authored in-repo by
`tools/gen_loot_props.py` (pure Python, no third-party geometry, textures or fonts).
No external asset was downloaded for them, so the whole set is released as
**CC0 1.0 Universal** together with the rest of the project's art.
Per-item geometry, texture and draw-call statistics live in
`assets/models/loot/loot_manifest.json`; `assets/models/loot/loot_contact_sheet.png`
is the CPU reference render used for review (not a runtime asset).

- Containers: `tech_crate_01`, `tech_crate_02`, `intel_crate_01`, `dogtag_01`
- Weapon mods: `weapon_mod_suppressor`, `weapon_mod_scope`, `weapon_mod_extmag`,
  `weapon_mod_laser`, `weapon_mod_compensator`

Each item is a single GLB with one mesh, one primitive and one material (one draw
call) that samples a 256×256 albedo/ORM atlas. The same PNGs are written next to
the GLB (`albedo.png`, `rough.png`) so `PbrMaterial::from_dir_or_solid` can load
them exactly like the weapon folders.

## Boss Character — Silver Fox (v0.2.2) — user-supplied, license pending
- `assets/characters/silver_fox/silver_fox.glb` — supplied directly by the project owner as a
  task attachment (`Silver Fox GLB`, 2026-12-15). **No license has been provided yet.**
  Recorded as *user-supplied, license pending*; the asset is not cleared for redistribution
  and no specific license is claimed for it.
- Source inspection: a single static, unrigged photogrammetry-style mesh — 1 node, 1 mesh,
  1 primitive, 324,374 vertices / 499,144 triangles, 3 embedded 4096² JPEG maps
  (baseColor, metallicRoughness, normal; 7.5 MB total), no skin, no skeleton and no
  animations. Source units are arbitrary (1.166 m tall, Y-up, facing +Z).
- Retargeted with `tools/retarget_character.py --autorig` and the palette in
  `tools/palettes/silver_fox.json`: position weld at UV-chart seams, adaptive decimation,
  a synthesized CS3 17-bone skeleton, procedural normalized weights and an authored
  palette PBR (silver hair, silver fur collar, charcoal bomber, dark oxblood inner shirt,
  black trousers, bone-white sneakers). The scan's JPEG maps are **not** shipped; the
  runtime material samples the 256² palette `albedo.png` / `rough.png` embedded in the GLB
  and mirrored next to it for the directory-material path.
- Stats: 1 mesh / 1 primitive / 1 material / 1 draw call, 28,482 vertices, 66,354 triangles,
  2.28 MB GLB, 1.80 m tall, feet at y = 0, 17 joints in canonical order, identity rest
  rotations.
- The pre-existing `sul_rigged.glb`, `ai_robot_rigged.glb`, and `cyber_ninja_rigged.glb`
  remain unchanged.

## Audio
- Procedural PCM sound effects synthesized in `engine_audio::synth` (engine-native, CC0/MIT).
