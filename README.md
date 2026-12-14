# GTCSA — Cyberpunk Hong Kong Third-Person Tactical Shooter (Rust + wgpu)

**GTCSA** is a third-person tactical action shooter built from scratch in **Rust** and **wgpu** on the modular **CS3** engine (`rapier3d` hybrid physics, `kira` spatial audio, procedural mesh destruction, rigged GLB characters, and Bullet Time).

This document covers the **v0.2.1** release line, whose baseline consolidates the v0.1.2 engine, level and character work with the v0.2 game modes, multiplayer protocol and splash menu.

---

## Key Features

- **Pre-game splash menu (v0.2)**
  - A deterministic, testable menu state machine with **Single Player**, **Multiplayer** and **Settings** entries.
  - Single Player opens a **mode select** page (`BOMB DEFUSAL` / `HUNT`) before deploying.
  - Settings edits time of day, snowfall, FXAA and auto-daylight live through the existing `F1`/`F2`/`F3` engine knobs.
  - Automated `--screenshot` runs bypass the splash so capture tooling still produces in-game frames.

- **Four game modes (`crates/GTCSA/src/modes`)**
  - **HUNT** — single-player, one-life PvE contract: three sequential high-value targets (Runner, Juggernaut, Sniper), an eight-minute clock, kill heals and a short stage break. `F5` restarts the contract.
  - **GUNRACE** — 2–8 player free-for-all ladder over 7 weapon tiers (Deagle → MP9 → Shotgun → M4A4 → AK-47 → AWP → Knife). Kills promote, deaths demote, a knife kill wins; 12-minute cap.
  - **COOP_SIEGE** — 2–4 player PvE wave defence around a shared core, with preparation/buy phases, repair, downed/bleed-out/revive rules and escalating wave HP.
  - **RAID (v0.2.1)** — 1–4 operator extraction contract: 25-minute clock, 8 loot containers on the map's high-value anchors, three rotating extraction points with a 120 s open window and signal smoke, keep-or-lose gear, a recoverable death drop for teammates, a persistent stash (`PlayerVault` on the Worker) and a settlement screen. `F6` restarts the raid, `--raid` boots straight into it.
  - All rules are deterministic, UI-free state machines with unit tests; the HUD only reads their snapshots.

- **Cyberpunk Hong Kong Downtown (`HK CYBERPUNK`) — four-layer vertical level (v0.1.2)**
  - Rebuilt from a flat street grid into four connected layers: ground streets (`0.20 m`), an L1 skywalk ring (`4.72 m`), an L2 elevated terrace and a rooftop L3 deck, linked by stairs, ramps and service towers.
  - Neon signage, skybridges, elevated rail tracks, cyberpunk vehicles, street props, steaming manholes and wet-asphalt reflections on every layer.
  - Switchable maps (`de_snow` and Source 2 `.glb` / `.vpk` map import support).

- **v0.2.1 map expansion & extraction anchors**
  - The HK map gained the Des Voeux Road / Mid-Levels / Queen's Road districts with new stacked geometry, climbable wedges and street-level wayfinding.
  - `map_hk_v021_anchors` exports the authored placement data: three **extraction anchors** (Mid-Levels Helipad rooftop, Star Ferry Pier Tunnel, MTR Emergency Exit) and eight **high-value loot anchors** covering all four layers. Raid containers and the rotating extraction window are driven by these anchors instead of generic waypoints.
  - Nine CC0 loot props (`assets/models/loot`, catalogued in `loot_manifest.json`) are loaded from the manifest at build time and placed on the loot anchors, sharing the existing PBR material pipeline. Containers stay static scenery once searched (no per-container hide animation yet).

- **Third-Person Characters & Tactical AI Bots**
  - 1.8 m rigged GLB player character (`sul_rigged.glb`) with procedural 17-bone locomotion: 3-tier gait (`Alt` Walk / `Shift` Sprint), pre-jump anticipation and velocity-driven aerial poses, crouch IK, upper-body aim/eye-line gun alignment, and contact/directional shadows.
  - **Six selectable rigged characters** — `Sul`, `Botty`, `Ninja` plus the v0.1.2 additions **`Swat`**, **`Sci-Fi`** and **`Punk`** — picked with `[1]`–`[6]` in the multiplayer lobby. The same templates are distributed across enemy bots.
  - Randomly spawned rigged enemy bots with tactical pathing, cover/combat behaviour, armor/headshot hitboxes, **limb dismemberment on hit**, and **full-body physics shattering on death** (debris fades after 10 s).
  - **v0.2.1 combat model:** seven-part body health (head, torso, stomach, arms, legs), armor mitigation on top of per-part HP, leg/arm damage penalties, bleed-out and revive, plus squad AI roles with visual detection, hearing/noise investigation, contact reports and flash-bang reactions. A procedural acoustics layer (indoor/outdoor zones, MTR tunnel reverb) feeds both the mix and the bot hearing model.

- **Multiplayer lobby & protocol v3 (v0.2.1)**
  - 4-digit room lobbies over the Cloudflare Worker (`workers/gtcsa-sfu`), username + character selection before joining.
  - Room modes `DEATHMATCH`, `GUNRACE`, `COOP_SIEGE` and the v3 **`RAID`** room, selected with `F4`/`F5`/`F6`/`F7` in the lobby; the mode is fixed on first join.
  - Protocol v3 adds the **`raid_state` channel**: `RaidState::net_state()` publishes the shared clock, phase, rotation and extraction state through `NetClient::send_raid_state`, inbound snapshots are folded back with `RaidState::apply_remote`, and the Worker owns the server-anchored 25-minute session plus a `PlayerVault` durable object for the persistent stash.
  - Protocol v2's **`mode_state` channel** is unchanged: `GUNRACE` tier/kill progress and `COOP_SIEGE` core/wave/downed snapshots are published through `NetClient::send_mode_state`.
  - One shared `GameMode` type in `engine_core::net_protocol` is used by the CLI, HUD, gameplay rules and wire protocol, so modes and multiplayer no longer define duplicate mode/state types.

- **Bullet Time (`Tab`)**
  - Hold `Tab` to slow simulation time by **10×** (`0.1×` speed), tighten third-person camera zoom, desaturate non-target scenery while highlighting enemy silhouettes, boost aim accuracy to crouch precision, and track physical bullet tracers in flight.

- **Weapons, Ballistics & Armor**
  - Full arsenal powered by PBR-textured GLB models (`AK-47`, `M4A1/M4A4`, `AWP` sniper, `Suomi KP / MP9` SMG, `Shotgun`, `Makarov / Deagle` pistol, `Knife`, `Frag HE`, `Smoke`, `Flashbang`, and planted `C4`).
  - Physical projectile ballistics with gravity, drag, material penetration, glow-dot impacts, and fake-3D bullet-hole decals.
  - Spawn with full **Armor + Helmet** (**50 %** body damage reduction, **30 %** head damage reduction).

- **Procedural Environmental Destruction**
  - Dynamic shattering and cratering of walls, glass, wood, concrete, props, and vehicles with pooled debris physics and automatic GI probe updates.

- **HDR Rendering & Audio (`crates/engine_render`, `crates/engine_audio`)**
  - **v0.2.1 weather regimes:** one switch drives the particle compute pass, sky haze, wetness and surface shading across `CLEAR` → `SNOW` → `MONSOON` (`F2`, `--weather clear|snow|rain`). The HUD telemetry now reports **precipitation intensity** instead of a snow-only percentage.
  - **v0.2.1 tactical optics:** flashlight spot light with volumetric cone (`F`), visible / IR laser sight (`L`), night-vision overlay (`N`, first step) and thermal palette (`N`, second step), plus `--flashlight`, `--laser`, `--nvg` and `--thermal` launch flags.
  - **Debug-build fix (v0.1.2):** `engine_render/material.rs` no longer overflows `u32` while packing material/mip metadata, so debug runs match release behaviour.
  - **Mipmapped textures:** full mip chains are generated for PBR textures, with trilinear/anisotropic sampling and a CPU-side mip fallback.
  - **Split LDR post chain:** tonemap/FXAA and the new grade pass (`assets/shaders/post_grade.wgsl`) are separate passes, adding RCAS sharpening, vignette, chromatic aberration and film grain controls.
  - **Soft CSM shadows:** texel-snapped 4-cascade maps with a configurable soft-shadow PCF radius.
  - **Frame pacing:** optional `--fps-cap` limiter plus present-mode and max-frame-latency selection for stable frame times.
  - Cook-Torrance PBR (`Rgba16Float`) + **5-Mip Dual-Kawase HDR Bloom** (Karis-averaged soft-knee downsample + additive tent upsample).
  - **Half-Res GTAO** (Ground-Truth Ambient Occlusion with depth-bilateral blur) + **Screen-Space Contact Shadows**.
  - ACES Filmic tonemapping, auto-exposure, toggleable **FXAA** (`F3`), and **RCAS** contrast-adaptive sharpening.
  - `16×4×16` L1 SH dynamic GI probe grid, and **CSM-shadowed Exponential Height Fog** god-rays & 3D voxel smoke carved by bullets/explosions.
  - `kira` 3D spatial audio (gunshots, supersonic bullet whiz, footsteps, shattering debris, explosions, and subtle HK street ambience).

---

## Controls

### Splash menu

| Action | Key / Input |
|---|---|
| Navigate / confirm | `Up` `Down` (or `W` `S`) · `Enter` |
| Direct entry | `1` Single Player · `2` Multiplayer · `3` Settings |
| Settings adjust | `Left` / `Right` (or `A` / `D`) · `R` reset |
| Back / quit | `Esc` |

### Multiplayer lobby (`M`)

| Action | Key / Input |
|---|---|
| Switch username / lobby-id field | `Tab` |
| Select character | `1`–`6` (`Sul`, `Botty`, `Ninja`, `Swat`, `Sci-Fi`, `Punk`) |
| Room mode | `F4` `GUNRACE` · `F5` `COOP_SIEGE` · `F6` `DEATHMATCH` · `F7` `RAID` (protocol 3) |
| Join lobby | `Enter` |
| Disconnect | `D` |
| Close lobby | `M` / `Esc` |

### In game

| Action | Key / Input |
|---|---|
| Move | `W` `A` `S` `D` |
| Sprint / Walk | `Left Shift` (Sprint) · `Left Alt` (Walk) |
| Jump / Crouch | `Space` (Jump) · `Left Ctrl` (Crouch) |
| Fire / Aim | `Left Mouse` · `Right Mouse` (scope on scoped weapons) |
| **Bullet Time (0.1×)** | Hold `Tab` |
| Reload | `R` |
| Switch Weapons | `1` Primary · `2` Pistol · `3` Knife · `4` Grenade (`G` cycles HE / Smoke / Flash) |
| Camera mode | `V` |
| Plant C4 (bomb defusal) | `E` (near Bombsite A or B) |
| Buy Menu | `B` (`1`–`9` to purchase weapons & utility) |
| Search raid container / plant C4 | `E` |
| Restart HUNT contract | `F5` (HUNT only) |
| Restart RAID contract | `F6` (raid only) |
| Tactical laser | `L` (`off` → `visible` → `IR`) |
| Flashlight | `F` |
| Night vision / thermal | `N` (normal → NVG → thermal) |
| Environment Toggles | `F1` Time-of-Day · `F2` Weather regime (snow → monsoon → clear) · `F3` FXAA |
| Lock / Unlock Mouse | Click Window / `Esc` |

`F5` is intentionally context-sensitive: it restarts the single-player HUNT contract, while inside the multiplayer lobby it selects the `COOP_SIEGE` room mode. `F6` restarts the local raid in game and selects `DEATHMATCH` in the lobby; `F7` only exists in the lobby and joins the protocol-3 RAID room.

---

## Build & Run

Linux (Debian/Ubuntu) build dependencies:

```bash
sudo apt-get install build-essential pkg-config \
  libdbus-1-dev libasound2-dev libxkbcommon-dev libwayland-dev \
  libx11-dev libxcursor-dev libxi-dev libxrandr-dev libvulkan-dev
```

Build and run (release):

```bash
cargo build --release -p GTCSA
cargo run --release -p GTCSA
```

Debug builds are supported again after the `engine_render/material.rs` overflow fix:

```bash
cargo build -p GTCSA
cargo run -p GTCSA
```

Run tests across the workspace:

```bash
cargo test --workspace
```

Useful command-line flags:

| Flag | Meaning |
|---|---|
| `--mode bomb\|hunt\|gunrace\|siege` | Start directly in a mode (skips the splash mode page) |
| `--raid` / `--squad <1-4>` | Boot the v0.2.1 extraction raid with a squad size |
| `--raid-extract-open` | Raid debug: drop the active extraction into its open window |
| `--character sul\|botty\|ninja\|swat\|scifi\|punk` | Initial character |
| `--weather clear\|snow\|rain` | Weather regime override |
| `--flashlight` / `--laser` / `--nvg` / `--thermal` | Tactical optic overrides |
| `--map <path.glb>` / `--map-scale <f32>` | Load an imported Source 2 map |
| `--screenshot <out.png>` / `--hud` / `--no-hud` / `--show-player` / `--pose` | Offline capture mode (`--hud` keeps the HUD in captures) |
| `--fps-cap <fps>` / `--present-mode <mode>` / `--max-frame-latency <n>` | Frame pacing controls |
| `--no-postfx` / `--tod <hour>` / `--stats` | Post-processing, time-of-day and stats overrides |
| `--test-shatter` / `--bullet-time` | Destruction and slow-motion test harnesses |

---

## Multiplayer Worker (`workers/gtcsa-sfu`)

The lobby worker is a TypeScript Cloudflare Worker + Durable Objects that assign 4-digit room codes, validate usernames/characters, pin the room mode, relay player state plus the `mode_state` channel, and (protocol 3) own the RAID session clock, extraction rotation and the `PlayerVault` stash.

```bash
cd workers/gtcsa-sfu
npm install
npx tsc --noEmit          # type-check
npx wrangler deploy       # deploy (requires Cloudflare credentials)
npx wrangler deploy --dry-run   # bundle check without publishing
```

The Rust client connects to `GTCSA_SFU_URL` (defaults to `wss://gtcsa-sfu.econote.workers.dev`). See `workers/gtcsa-sfu/PROTOCOL.md` for the v3 wire format: `welcome` carries `raid_session` / `stash`, and the room relays `raid_state` frames next to `mode_state` (protocol 1/2 clients still connect in their legacy modes).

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

- `crates/engine_core`: Fixed-timestep (`128 Hz`) simulation clock, input state, material penetration properties, and the shared v3 net protocol (mode identity, room descriptor, `mode_state` and `raid_state` payload types).
- `crates/engine_audio`: `kira` spatial audio manager and procedural/PCM sound bank.
- `crates/engine_physics`: Hybrid `rapier3d` world, CS-style kinematic controller, swept raycasting, and procedural mesh/voxel destruction.
- `crates/engine_render`: `wgpu` HDR PBR renderer, mipmapped materials, split post chain, soft CSM shadows, dynamic SH GI grid, froxel volumetrics, weather regimes, tactical optics (flashlight / laser / NVG / thermal), and frame pacing.
- `crates/GTCSA`: `GTCSA` gameplay, splash menu, HUNT/GUNRACE/COOP_SIEGE/RAID rules, HK Cyberpunk (v0.2.1 districts + anchors) & `de_snow` maps, loot props, rigged characters, per-part health, ballistics, explosives, squad bots, acoustics, HUD and SFU lobby client.

Third-party character/texture sources are listed in `assets/ASSETS_LICENSES.md`; the v0.2.1 loot props and their manifest are CC0 and generated by `tools/gen_loot_props.py` (see `assets/models/loot/loot_manifest.json`).

---

## v0.2.1 verification

- `cargo check --workspace`, `cargo test --workspace` and both `cargo build -p GTCSA` (debug) and `cargo build --release -p GTCSA` pass on the integration branch.
- `npx tsc --noEmit` and `npx wrangler deploy --dry-run` pass for `workers/gtcsa-sfu` (bindings: `LOBBY_ROOM`, `PLAYER_VAULT`).
- Software-Vulkan smoke (`Xvfb` + `lavapipe`, 1280×720) renders the splash (`GTCSA 0.2.1 - CS3`), HUNT HUD, RAID HUD, monsoon + flashlight + NVG/thermal frames and the six-character lobby without panicking; the debug binary was part of that run.
- **Gaps:** no real-GPU frame-rate/audio measurement (no audio device in CI), no two-client room rehearsal against the deployed Worker, the loot props never disappear once a container is searched, and the `raid_state` bridge is clock/rotation-level (no remote drop claiming yet).
