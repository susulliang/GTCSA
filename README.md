# GTCSA

<p align="center">
  <img src="assets/icon/png/icon-256.png" alt="GTCSA icon" width="140">
</p>

<p align="center">
  <strong>Open-world third-person tactical shooter & sandbox set in Chongqing Jiefangbei CBD and Cyberpunk Hong Kong.</strong><br>
  Built from scratch in <strong>Rust</strong> and <strong>wgpu</strong> on the CS3 engine (v0.4.4).
</p>

---

## Screenshots

<p align="center">
  <img src="docs/media/gtcsa-social-preview.png" alt="GTCSA social preview banner" width="100%">
</p>

<p align="center">
  <img src="docs/screenshots/qiansimen_hongyadong_night.png" alt="Qiansimen Jialing River Bridge and 12-storey Hongyadong at night" width="100%">
  <br><em>Qiansimen Jialing River Bridge (grey shuttle pylon, orange stay cables, double-deck road-over-rail truss) beside glowing 12-storey Hongyadong at night.</em>
</p>

<p align="center">
  <img src="docs/screenshots/plaza_night_v043.png" alt="Jiefangbei Monument plaza at night with four side spotlights and LED skyline" width="49%">
  <img src="docs/screenshots/hongyadong_river_v043.png" alt="Unobstructed 12-storey Hongyadong stilt-house stack above Jiabin Road" width="49%">
  <br><em>Side-lit Jiefangbei Monument & night LED skyline (left) and unobstructed 12-storey Hongyadong above Jiabin Road (right).</em>
</p>

<p align="center">
  <img src="docs/screenshots/mtr_entrance_v043.png" alt="MTR Line 1 Jiefangbei entrance canopy with boulevard trees" width="49%">
  <img src="docs/screenshots/mtr_platform_v043.png" alt="Redecorated moody dark MTR Line 1 platform with warm amber ceiling strips" width="49%">
  <br><em>MTR Line 1 Jiefangbei street entrance (left) and redecorated Line 1 underground platform (right).</em>
</p>

<p align="center">
  <img src="docs/screenshots/cbd_taxi_gucci.png" alt="Tokyo Taxi parked in front of GUCCI at sunset in Jiefangbei CBD" width="49%">
  <img src="docs/screenshots/cbd_mall_interior.png" alt="Enterable dark-luxe mall interior with LED lighting and kiosks" width="49%">
  <br><em>Tokyo Taxi sedan beside GUCCI at sunset (left) and enterable dark-luxe mall interior (right).</em>
</p>

---

## About the Game

**GTCSA** drops you into a dense, destructible urban sandbox inspired by **Chongqing's Jiefangbei CBD** and **Hong Kong Downtown**. Walk or sprint through neon-lit plazas, step inside multi-storey malls and the underground Apple Store, hijack taxis, cyber sedans, or police cruisers, and cause dynamic destruction with gunfire, rockets, and high-speed crashes.

### Highlights

- **Open-City Exploration & Landmarks** — Real-world-inspired Jiefangbei CBD featuring the side-lit People's Liberation Monument, **Qiansimen Jialing River Bridge** (`千厮门大桥`: single grey weaving-shuttle pylon, orange stay cables, double-deck road-over-rail truss, and Yuzhong Peninsula cliff tunnel portal), unobstructed **12-storey Hongyadong** (`洪崖洞`), **Chongqing Art Museum**, **MTR Line 1** underground stations, Times Square, Chongqing Department Store, Golden Eagle / GUCCI plaza, Twin Semicircular Hotel Towers, GuoTai Mall entrance, and an enterable glass-cylinder Apple Store with spiral stairs leading underground.
- **Drivable & Deformable Vehicles** — Hijack and drive **Tokyo Taxi sedans**, **futuristic white cyber sedans**, **police patrol cars**, and armored rigs. Vehicles feature hinged swinging doors, timed enter/exit character animations, steering/spinning wheels, and a **soft-body plastic deformation solver**: collisions crunch panels, droop doors, induce steering pull, and progressively disable the engine.
- **Destructible World** — Shoot or rocket through glass, storefronts, lamp posts, trees, and structural facades with pooled physical debris, lazy toppling physics, and bullet-hole decals.
- **Tactical Combat & Bullet Time** — Full arsenal including an **AK-47**, **M4**, **AWP**, **MP9**, **Shotgun**, a **silenced pistol** (unlimited 18-round mags with suppressed audio and toned-down tracers), **Rocket Launcher**, and grenades. Hold `Tab` to trigger **Bullet Time** (`0.1×` speed).
- **Dynamic Police & Crowd AI** — Pedestrians stroll, talk, and react with physics-driven bump and ragdoll recovery. Escalating wanted heat dispatches patrolling police units.
- **Multiple Modes** — Free-roam **GTA Sandbox**, **Hunt**, **Gunrace**, **Co-op Siege**, **Raid (extraction)**, and a built-in **Level Editor** (`--editor`).
- **Atmosphere & Weather** — Golden sunset god-rays by default, layered clouds and height fog, dynamic time-of-day, weather regimes (`Clear` / `Snow` / `Monsoon` with wetness/puddle reflections), and spatial 3D audio.
- **v0.3.1 Sunset Render Overhaul** — Ground paving overhaul (macro variation, seams, height, stochastic tiling across 12 texture sets and rebuilt roads/kerbs/tactile paving), half-res SSR with planar fallback, decals (projected atlas, ~3.4k placements), clearcoat and reflection probes, TAA (opt-in, perf-gated), reworked facades/landmarks/props/foliage/vehicles, populated crowds and traffic, interior GI, and a cinematic post stack (auto-exposure, AgX tonemap, 32³ LUTs, physical bloom/halation/lens dirt, DOF, motion blur, CA/vignette/grain).

---

## Controls

| Action | Key |
| --- | --- |
| Move | `W` `A` `S` `D` |
| Walk / Sprint | `Alt` / `Shift` |
| Jump / Crouch | `Space` / `C` |
| Aim / Fire / Reload | `RMB` / `LMB` / `R` |
| Weapons (click active to holster) | `1`–`5` (`2` = Silenced Pistol, `3` = Rocket Launcher) |
| Bullet Time | Hold `Tab` |
| Enter / Exit Vehicle | `E` (or `F`) |
| Drive | `W` Accelerate · `S` Brake/Reverse · `A`/`D` Steer |
| Full Map | `M` |
| Flashlight / Optics (NVG/Thermal) / Laser | `F` / `N` / `L` |
| Time of Day / Weather / FXAA | `F1` / `F2` / `F3` |
| Pause / Menu | `Esc` |

---

## Quick Start

Pre-built binaries for **macOS (arm64)**, **Windows (x64)**, and **Linux (x64 / arm64)** are published automatically on [GitHub Releases](https://github.com/susulliang/GTCSA/releases).

### Build from Source

Requires [Rust](https://rustup.rs/) (stable, edition 2024).

```bash
# Run Chongqing CBD in GTA sandbox mode
cargo run --release --bin GTCSA -- --gta --map chongqing_cbd

# Launch the level editor
cargo run --release --bin GTCSA -- --editor
```

---

## Architecture (Concise)

The workspace (`CS3`) is split into five focused Rust crates:

- **`engine_core`** — Math, timing, input, networking protocol, and shared types.
- **`engine_physics`** — Hybrid `rapier3d` world, raycasts, vehicle hulls, and mesh destruction.
- **`engine_render`** — `wgpu` HDR PBR pipeline (4-cascade CSM shadows, layered ground/material stack with POM, half-res SSR + planar reflections, decals, clearcoat, reflection probes, GTAO, Dual-Kawase bloom + anamorphic streak, volumetric fog, L1 SH GI, and a cinematic post stack: auto-exposure, AgX tonemap, 32³ LUT grade, physical bloom/halation/lens dirt, DOF, motion blur, CA/vignette/grain, FXAA/RCAS, with perf-gated opt-in TAA).
- **`engine_audio`** — `kira` 3D spatial sound engine and procedural weapon/impact synthesis.
- **`GTCSA`** — Game loop, city/facade generators, rigged 17-bone procedural characters, vehicles + soft-body deformation solver, AI, HUD, and modes.

---

## License

App icons live under `assets/icon/` and are regenerated with `python3 tools/gen_game_icon.py`.

Dual-licensed under **MIT** or **Apache-2.0**.
