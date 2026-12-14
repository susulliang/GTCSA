# GTCSA — Cyberpunk Hong Kong Third-Person Tactical Shooter (Rust + wgpu)

**GTCSA** is a third-person tactical action shooter built from scratch in **Rust** and **wgpu** on the modular **CS3** engine (`rapier3d` hybrid physics, `kira` spatial audio, procedural mesh destruction, rigged GLB characters, and Bullet Time).

---

## Key Features

- **Cyberpunk Hong Kong Downtown (`HK CYBERPUNK`)**
  - Multi-street Z/H-shaped urban layout with neon signage, skybridges, elevated rail tracks, cyberpunk vehicles, street props (food carts, bollards, trash bins, umbrellas, barriers), steaming manholes, and wet-asphalt reflections.
  - Switchable maps (`de_snow` and Source 2 `.glb` / `.vpk` map import support).

- **Third-Person Character & Tactical AI Bots**
  - 1.8m rigged GLB player character (`sul_rigged.glb`) with procedural 17-bone AnimGraph2-inspired locomotion: 3-tier gait (`Alt` Walk / Run / `Shift` Sprint), pre-jump anticipation & velocity-driven aerial poses, crouch IK, upper-body aim/eye-line gun alignment, and live contact/directional shadows.
  - Six selectable rigged characters (`Sul`, `Botty`, `Ninja`, `Swat`, `Sci-Fi`, `Punk`) chosen with `[1]`–`[6]` in the multiplayer lobby; the same templates are distributed across enemy bots.
  - Randomly spawned rigged enemy bots (`ai_robot_rigged.glb`, `cyber_ninja_rigged.glb`, `swat_rigged.glb`, `scifi_rigged.glb`, `punk_rigged.glb`) with tactical pathing, cover/combat behavior, armor/headshot hitboxes, **limb dismemberment on hit**, and **full-body physics shattering on death** (debris fades after 10s).

- **Bullet Time (`Tab`)**
  - Hold `Tab` to slow simulation time by **10×** (`0.1×` speed), tighten third-person camera zoom, desaturate non-target scenery while highlighting enemy silhouettes, boost aim accuracy to crouch precision, and track physical bullet tracers in flight.

- **Weapons, Ballistics & Armor**
  - Full arsenal powered by PBR-textured GLB models (`AK-47`, `M4A1/M4A4`, `AWP` sniper, `Suomi KP / MP9` SMG, `Shotgun`, `Makarov / Deagle` pistol, `Knife`, `Frag HE`, `Smoke`, `Flashbang`, and planted `C4`).
  - Physical projectile ballistics with gravity, drag, material penetration, glow-dot impacts, and fake-3D bullet-hole decals.
  - Spawn with full **Armor + Helmet** (**50%** body damage reduction, **30%** head damage reduction).

- **Procedural Environmental Destruction**
  - Dynamic shattering and cratering of walls, glass, wood, concrete, props, and vehicles with pooled debris physics and automatic GI probe updates.

- **HDR Rendering & Audio (`crates/engine_render`, `crates/engine_audio`)**
  - Cook-Torrance PBR (`Rgba16Float`) + **5-Mip Dual-Kawase HDR Bloom** (Karis-averaged soft-knee downsample + additive tent upsample).
  - **Half-Res GTAO** (Ground-Truth Ambient Occlusion with depth-bilateral blur) + **Screen-Space Contact Shadows**.
  - ACES Filmic tonemapping, auto-exposure, toggleable **FXAA** (`F3`), and **RCAS** contrast-adaptive sharpening.
  - 4-cascade texel-snapped Cascaded Shadow Maps (CSM), `16×4×16` L1 SH Dynamic GI probe grid, and **CSM-shadowed Exponential Height Fog** god-rays & 3D voxel smoke carved by bullets/explosions.
  - `kira` 3D spatial audio (gunshots, supersonic bullet whiz, footsteps, shattering debris, explosions, and subtle HK street ambience).

---

## Controls

| Action | Key / Input |
|---|---|
| Move | `W` `A` `S` `D` |
| Sprint / Walk | `Left Shift` (Sprint) · `Left Alt` (Walk) |
| Jump / Crouch | `Space` (Jump) · `Left Ctrl` (Crouch) |
| Fire / Throw | `Left Mouse` |
| Aim / Scope | `Right Mouse` |
| **Bullet Time (0.1×)** | Hold `Tab` |
| Reload | `R` |
| Switch Weapons | `1` Primary · `2` Pistol · `3` Knife · `4` Grenade (`G` cycles HE / Smoke / Flash) |
| Plant C4 | `E` (near Bombsite A or B) |
| Buy Menu | `B` (`1`–`9` to purchase weapons & utility) |
| Environment Toggles | `F1` Time-of-Day · `F2` Snow Intensity · `F3` FXAA |
| Lock / Unlock Mouse | Click Window / `Esc` |

---

## Build & Run

```bash
cargo run --release -p GTCSA
```

Run tests across the workspace:

```bash
cargo test --workspace
```

---

## Importing CS2 Maps (VPK → Source2Viewer-CLI → GTCSA)

Export any CS2 `.vpk` map (`de_dust2`, `de_mirage`, `cs_office`, etc.) to GLB using [Source2Viewer-CLI](https://valveresourceformat.github.io/):

```bash
Source2Viewer-CLI -i "/path/to/csgo/maps/de_dust2.vpk" -f "maps/de_dust2.vmap_c" -o "assets/maps/de_dust2.glb" \
  --gltf_export_format glb --gltf_export_materials --gltf_textures_adapt --gltf_export_extras
```

Load it directly (`0.0254` Source 2 inch-to-meter scaling is auto-detected, or override with `--map-scale`):

```bash
cargo run --release -p GTCSA -- --map assets/maps/de_dust2.glb
```

---

## Workspace Crates

- `crates/engine_core`: Fixed-timestep (`128 Hz`) simulation clock, input state, material penetration properties, and multiplayer-ready command/event types.
- `crates/engine_audio`: `kira` spatial audio manager and procedural/PCM sound bank.
- `crates/engine_physics`: Hybrid `rapier3d` world, CS-style kinematic controller, swept raycasting, and procedural mesh/voxel destruction.
- `crates/engine_render`: `wgpu` HDR PBR renderer, CSM shadows, dynamic SH GI grid, froxel volumetrics, weather, and post-processing.
- `crates/GTCSA`: `GTCSA` gameplay, HK Cyberpunk & `de_snow` maps, rigged characters, ballistics, explosives, bots, and HUD.
