# GTCSA

<p align="center">
  <img src="assets/icon/png/icon-256.png" alt="GTCSA icon" width="140">
</p>

<p align="center">
  <strong>Open-world third-person tactical shooter & sandbox set in Chongqing Jiefangbei CBD and Cyberpunk Hong Kong.</strong><br>
  Built from scratch in <strong>Rust</strong> and <strong>wgpu</strong> on the CS3 engine (v0.2.21).
</p>

---

## Screenshots

<p align="center">
  <img src="docs/screenshots/cbd_taxi_gucci.png" alt="Tokyo Taxi parked in front of GUCCI at sunset in Jiefangbei CBD" width="100%">
  <br><em>Tokyo Taxi sedan parked beside the GUCCI storefront along Zourong Road at sunset.</em>
</p>

<p align="center">
  <img src="docs/screenshots/cbd_minquan_street.png" alt="Drivable Tokyo Taxi and white cyber sedan on Minquan Road with pedestrian signals and streetlights" width="49%">
  <img src="docs/screenshots/cbd_street_signals.png" alt="Zourong Road NE with pedestrian crossing signals and sidewalk lamps" width="49%">
  <br><em>Drivable fleet & street furniture along Minquan Road and Zourong Road.</em>
</p>

<p align="center">
  <img src="docs/screenshots/cbd_plaza_trees.png" alt="Jiefangbei monument plaza with boulevard trees and surrounding skyscrapers" width="49%">
  <img src="docs/screenshots/cbd_mall_interior.png" alt="Enterable dark-luxe mall interior with LED lighting and kiosks" width="49%">
  <br><em>Jiefangbei plaza & boulevard foliage (left) and enterable mall interior (right).</em>
</p>

---

## About the Game

**GTCSA** drops you into a dense, destructible urban sandbox inspired by **Chongqing's Jiefangbei CBD** and **Hong Kong Downtown**. Walk or sprint through neon-lit plazas, step inside multi-storey malls and the underground Apple Store, hijack taxis, cyber sedans, or police cruisers, and cause dynamic destruction with gunfire, rockets, and high-speed crashes.

### Highlights

- **Open-City Exploration & Landmarks** — Real-world-inspired Jiefangbei CBD featuring the People's Liberation Monument, Times Square, Chongqing Department Store, Golden Eagle / GUCCI plaza, Twin Semicircular Hotel Towers, GuoTai Mall entrance, and an enterable glass-cylinder Apple Store with spiral stairs leading underground.
- **Drivable & Deformable Vehicles** — Hijack and drive **Tokyo Taxi sedans**, **futuristic white cyber sedans**, **police patrol cars**, and armored rigs. Vehicles feature hinged swinging doors, timed enter/exit character animations, steering/spinning wheels, and a **soft-body plastic deformation solver**: collisions crunch panels, droop doors, induce steering pull, and progressively disable the engine.
- **Destructible World** — Shoot or rocket through glass, storefronts, lamp posts, trees, and structural facades with pooled physical debris, lazy toppling physics, and bullet-hole decals.
- **Tactical Combat & Bullet Time** — Full arsenal including an **AK-47**, **M4**, **AWP**, **MP9**, **Shotgun**, a **silenced pistol** (unlimited 18-round mags with suppressed audio and toned-down tracers), **Rocket Launcher**, and grenades. Hold `Tab` to trigger **Bullet Time** (`0.1×` speed).
- **Dynamic Police & Crowd AI** — Pedestrians stroll, talk, and react with physics-driven bump and ragdoll recovery. Escalating wanted heat dispatches patrolling police units.
- **Multiple Modes** — Free-roam **GTA Sandbox**, **Hunt**, **Gunrace**, **Co-op Siege**, **Raid (extraction)**, and a built-in **Level Editor** (`--editor`).
- **Atmosphere & Weather** — Golden sunset god-rays by default, height fog, dynamic time-of-day, weather regimes (`Clear` / `Snow` / `Monsoon`), and spatial 3D audio.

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

The [repository social preview](docs/media/gtcsa-social-preview.png) and platform icon assets are generated from `assets/icon/game-icon.png` by `python3 tools/gen_game_icon.py` (requires Pillow).

---

## Architecture (Concise)

The workspace (`CS3`) is split into five focused Rust crates:

- **`engine_core`** — Math, timing, input, networking protocol, and shared types.
- **`engine_physics`** — Hybrid `rapier3d` world, raycasts, vehicle hulls, and mesh destruction.
- **`engine_render`** — `wgpu` HDR PBR pipeline (4-cascade CSM shadows, Dual-Kawase bloom, GTAO, ACES tonemapping, FXAA, volumetric fog, L1 SH GI, and parallax occlusion mapping).
- **`engine_audio`** — `kira` 3D spatial sound engine and procedural weapon/impact synthesis.
- **`GTCSA`** — Game loop, city/facade generators, rigged 17-bone procedural characters, vehicles + soft-body deformation solver, AI, HUD, and modes.

---

## License

Dual-licensed under **MIT** or **Apache-2.0**.
