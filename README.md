# GTCSA — Cyberpunk Hong Kong Third-Person Tactical Shooter (Rust + wgpu)

<p align="center">
  <img src="assets/icon/png/icon-256.png" alt="GTCSA application icon: a helmeted operator with mint visor optics above a neon Hong Kong skyline" width="160">
</p>

**GTCSA** is a third-person tactical action shooter built from scratch in **Rust** and **wgpu** on the modular **CS3** engine (`rapier3d` hybrid physics, `kira` spatial audio, procedural mesh destruction, rigged GLB characters, and Bullet Time).

This document covers the **v0.2.5** release line, which builds on the v0.2.4 `ddec5d9` release with the low-heat police approach/challenge/arrest encounter and police-hull persistence, the witness-aware gunfire heat rebalance, the generated street grid and Rumsey Street Flyover, district frontage and skyline coherence, storefront sign de-duplication, de-ringed impact audio and the `--perf` frame profiler.

---

## Key Features

- **Low-heat police encounters (v0.2.5)**
  - Low wanted heat now produces a measured response instead of immediate gunfire: the patrol crew closes to speaking range with weapons down and the lead officer shows and speaks `POLICE: Stop here and lower your weapon` inside a 4.0 s window, 7 m range, line of sight and the same deck. A compliant player is arrested, heat is cleared and the safe respawn runs once; running past 14 m becomes a non-lethal pursuit, while aiming, firing or a higher tier hands the unit to the existing hostile response.
  - The opening star tier stays pinned while every compliant condition holds, so the 6 s decay grace plus the 4 s window cannot clear the meter mid-challenge; aiming, firing, fleeing or the hostile hand-over releases the pin immediately.
- **Police hull persistence (v0.2.5)**
  - Ending a dispatch ends the route, not the car: a retired hull stays parked and enterable, is only collected after being abandoned, unoccupied and outside 45 m for 8 s, and is never collected while driven or with a pending interaction prompt. A tier change during an approach keeps the previous hull enterable, and live plus retired hulls share the budget so no duplicate body spawns.
- **Witness-aware gunfire heat (v0.2.5)**
  - `GTA_GUNFIRE_HEAT` is 2.0 against the unchanged 10/30/50/72/90 star thresholds, credited at most once per 1.0 s of simulation time no matter how many pellets or render frames a burst has. Only the open street witnesses a discharge (Mid-Levels alleys and MTR tunnels break line of sight), and explicit crimes keep their full weight (robbery 30, witness 6, property damage 10, officer down 45).
- **Generated street grid, frontage and skyline (v0.2.5)**
  - `street_net` meshes 778 lane runs (40,759 m, 99.7 % of what the minimap drew) into four merged submissions (8 street draws with the hero corridor), so generated districts finally have asphalt, kerbs and footpaths. The Rumsey Street Flyover becomes 190 deck spans (top 6.50 m, underside 5.50 m, piers every 24 m) with published deck/pier colliders and a layer-aware ground query.
  - 142 W3 parcels across 35 of 49 buildable chunks raise covered frontage from 13.6 % to 23.1 % and usable entrances from 197 to 339 under five district massing rules, with five 96–148 m skyline landmarks. The signed seam, hero chunks and 55 facilities stay untouched.
- **Storefront signage and impact audio (v0.2.5)**
  - Every shopfront socket `(lot face, bay, level, slot)` has exactly one owning emitter, and a bay never repeats the artwork of the boards before it in street order, so a strip reads as separate shops rather than a repeated decal. `SignOwner::{Archetype, FrontageKit}` keeps one emitter per socket, and a `duplicate_faces` ledger names anything that had to be collapsed.
  - Ordinary bullet strikes now play a dry `SoundId::SurfaceImpact` transient instead of borrowing a ringing cue; `is_ringing_cue()` reserves `Tinnitus`, `FlashRing`, `HelmetDink` and `CasingBounce` for their own events, and `BulletWhiz` stays a pass-by/ricochet only.
- **Frame profiler (`--perf`, v0.2.5)**
  - A bounded, allocation-free profiler records a 1024-frame ring, a 512-frame p50/p95/p99 window, a 64-entry hitch ring (50/100/200 ms) and nine CPU stage timings plus counters and gauges, printed on the `--stats` cadence. With `--perf` absent every call is a single branch.

- **Pre-game splash menu (v0.2)**
  - A deterministic, testable menu state machine with **Single Player**, **Multiplayer** and **Settings** entries.
  - Single Player opens a **mode select** page (`BOMB DEFUSAL` / `HUNT`) before deploying.
  - Settings edits time of day, snowfall, FXAA and auto-daylight live through the existing `F1`/`F2`/`F3` engine knobs.
  - Automated `--screenshot` runs bypass the splash so capture tooling still produces in-game frames.

- **In-game level editor (v0.2.4)**
  - `--editor` opens a Hammer-style editor on the flat-lit `RenderPath::FlatEditor`, with free-fly and top-down cameras, picking, placement of buildings, walkways, roadways, parked cars and GTA cohort anchors, grid snap, undo/redo and nudge/rotate/scale.
  - Saving writes the canonical v1 `editor_overrides.json` patch (tombstones for deletes, stale base revisions rejected) and regenerates `metamap.json` + `building_lots.json` through `tools/build_hk_metamap.py` / `tools/build_hk_chunks.py`. See **Level editor** under Controls for the full key map.

- **Exposure, wet street and signage pass (v0.2.4)**
  - A packed per-material surface mask (`R` basin, `G` cover, `B` sign-letter emission, `A` presence) drives wet pooling from the geometric up vector, so puddles stay in gutters, wheel bands stay dry and sheltered thresholds stay out of the rain; mask-less materials keep the legacy path through a neutral 1×1 fallback.
  - Sign emission is limited to the lettering mask, keeping housings dark and glyphs legible through exposure and bloom, with a baked local street environment card (L0+L1 SH) standing in for the analytic sky reflection, a three-band atmospheric mist, diagnostic views (roughness, emission, cover, wet pool, geometric up/basin, street env), an exposure lock and a scene-grading toggle.

- **District density and facilities (v0.2.4)**
  - All 56 generated chunks are filled to a 20–45 % footprint band with deterministic street-oriented infill (453 lots: 241 legacy + 212 D6) while the four authored hero chunks and the D5 seam slice keep their signed layout; the seam itself goes from 18.7 % to 40.4 % footprint.
  - Every chunk publishes a facility row from the eight `ContentKind` ids, waterfront chunks get piers, parks and plazas instead of massing, each district owns a park plus a civic facility, and `building_lots.json` schema 2 records `buildable_m2`, `target_lots`, `fill_from` and `facilities` with a density table that explains every exception.

- **One drivable-vehicle registry (v0.2.4)**
  - `vehicles/registry.rs` is the single spawn hand-off: all 87 authored parking anchors are registered, per-source budgets (24 parked bodies within 400 m, 4 police hulls, 6 traffic cars) replace the old hard 24-car cap, and taken/returned state follows the slot id.
  - Police units hand their pose to a manager-owned rapier body, so the patrol car, Caiman and **Bearcat** are enterable once the crew dismounts, and `E` (interact) takes the wheel when a car is in reach while `F` stays an alias.

- **GTA sandbox vitals (v0.2.4)**
  - GTA mode starts and respawns at **420 HP / 420 armor** (`GTA_SANDBOX_MAX_HP` / `GTA_SANDBOX_MAX_ARMOR`, with `PlayerState::max_armor` restored on respawn); every other mode keeps its 100/100/100 baseline, and HP/armor stay run state rather than persisted profile data.

- **Packaged-build character loading (v0.2.4)**
  - Character, fixer, NPC and attachment assets resolve through `RuntimePaths` (`--asset-root`, `GTCSA_ASSET_ROOT`, `<exe>/assets`, `<exe>/../assets`, `<cwd>/assets`, dev fallback last) instead of a compile-time `CARGO_MANIFEST_DIR` join, so a `dist/` unpack works on a player machine.
  - Startup preflights the 9 base rigs, 4 fixer and 8 attachment GLBs (`--require-assets` fails the run when the player rig is missing) and a missing rig falls back to the 1.80 m, 17-bone `fallback_player.glb` mannequin with a `[assets] FALLBACK` HUD tag — never an invisible player.

- **Four game modes (`crates/GTCSA/src/modes`)**
  - **HUNT** — single-player, one-life PvE contract: three sequential high-value targets (Runner, Juggernaut, Sniper), an eight-minute clock, kill heals and a short stage break. `F5` restarts the contract.
  - **GUNRACE** — 2–8 player free-for-all ladder over 7 weapon tiers (Deagle → MP9 → Shotgun → M4A4 → AK-47 → AWP → Knife). Kills promote, deaths demote, a knife kill wins; 12-minute cap.
  - **COOP_SIEGE** — 2–4 player PvE wave defence around a shared core, with preparation/buy phases, repair, downed/bleed-out/revive rules and escalating wave HP.
  - **RAID (v0.2.1)** — 1–4 operator extraction contract: 25-minute clock, 8 loot containers on the map's high-value anchors, three rotating extraction points with a 120 s open window and signal smoke, keep-or-lose gear, a recoverable death drop for teammates, a persistent stash (`PlayerVault` on the Worker) and a settlement screen. `F6` restarts the raid, `--raid` boots straight into it.
  - All rules are deterministic, UI-free state machines with unit tests; the HUD only reads their snapshots.

- **Cyberpunk Hong Kong Downtown (`HK CYBERPUNK`) — four-layer vertical level (v0.1.2)**
  - Rebuilt from a flat street grid into four connected layers: ground streets (`0.20 m`), an L1 skywalk ring (`4.72 m`), an L2 elevated terrace and a rooftop L3 deck, linked by stairs, ramps and service towers.
  - Neon signage, skybridges, elevated rail tracks, cyberpunk vehicles, street props, steaming manholes and wet-asphalt reflections on every layer.
  - The HK cyberpunk map is the only playable map; `--map` accepts `hk_cyberpunk` and any other id falls back to it with a warning.

- **v0.2.1 map expansion & extraction anchors**
  - The HK map gained the Des Voeux Road / Mid-Levels / Queen's Road districts with new stacked geometry, climbable wedges and street-level wayfinding.
  - `map_hk_v021_anchors` exports the authored placement data: three **extraction anchors** (Mid-Levels Helipad rooftop, Star Ferry Pier Tunnel, MTR Emergency Exit) and eight **high-value loot anchors** covering all four layers. Raid containers and the rotating extraction window are driven by these anchors instead of generic waypoints.
  - Nine CC0 loot props (`assets/models/loot`, catalogued in `loot_manifest.json`) are loaded from the manifest at build time and placed on the loot anchors, sharing the existing PBR material pipeline. Containers stay static scenery once searched (no per-container hide animation yet).

- **Police response fleet (v0.2.2)**
  - Wanted 1–2 stars dispatch a **patrol car** with two `police` officers; 3+ stars send the 6x6 **Caiman MRAP** with a `police_tactical` crew (the Bearcat is the fallback if the Caiman asset is missing). Both plan an A* route over the authored lane graph, drive it with the same pure-pursuit controller as the armoured van (rolling/steering wheels, red-blue light bar), park 14 m out, dismount the crew and stay behind as cover.
  - The vehicle GLBs load through a node-aware loader that keeps the `wheel_fl|fr|rl|rr` pivots, both LOD scenes and the collision proxy; a unit that cannot route falls back to the existing infantry response.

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
  - **v0.2.2 resolution-scaled HUD:** every panel and menu is authored at 1920×1080, anchored to nine safe-area anchors and multiplied by `clamp(min(w/1920, h/1080), 0.6, 2.0)`; DPI is divided out first so 4K at 200% is not double-scaled, and ultrawide keeps the centre cluster reference-sized. `--ui-scale` or the Settings row pins 0.75×–1.5×, text uses the bundled Sansation face (OFL 1.1) with per-codepoint system CJK fallback, and `--font-diag` reports atlas/missing-glyph state.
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

### Multiplayer lobby (`Z`)

| Action | Key / Input |
|---|---|
| Switch username / lobby-id field | `Tab` |
| Select character | `1`–`6` (`Sul`, `Botty`, `Ninja`, `Swat`, `Sci-Fi`, `Punk`) |
| Room mode | `F4` `GUNRACE` · `F5` `COOP_SIEGE` · `F6` `DEATHMATCH` · `F7` `RAID` (protocol 3) |
| Join lobby | `Enter` |
| Disconnect | `D` |
| Close lobby | `Z` / `Esc` |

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
| City map (centered overlay) | `M` · close with `M` / `Esc` |
| Multiplayer lobby | `Z` (HUNT restricted) |
| Plant C4 (bomb defusal) | `E` (near Bombsite A or B) |
| Buy Menu | `B` (`1`–`9` to purchase weapons & utility) |
| Search raid container / plant C4 | `E` |
| Restart HUNT contract | `F5` (HUNT only) |
| Restart RAID contract | `F6` (raid only) |
| Tactical laser | `L` (`off` → `visible` → `IR`) |
| Flashlight | `F` |
| Night vision / thermal | `K` (normal → NVG → thermal) |
| Building number labels (debug) | `N` (Chongqing CBD / any plan; `--labels` on boot) |
| Environment Toggles | `F1` Time-of-Day · `F2` Weather regime (snow → monsoon → clear) · `F3` FXAA |
| Lock / Unlock Mouse | Click Window / `Esc` |

`M` opens the centered city map (about 80% of the safe area, north-up, letterboxed, with street hierarchy, pedestrian paths, rivers, districts, labels, legend and attribution); `M` or `Esc` closes it. It is a separate overlay and never the fixed top-left radar. The lobby moved to `Z` and keeps the HUNT restriction.

`F5` is intentionally context-sensitive: it restarts the single-player HUNT contract, while inside the multiplayer lobby it selects the `COOP_SIEGE` room mode. `F6` restarts the local raid in game and selects `DEATHMATCH` in the lobby; `F7` only exists in the lobby and joins the protocol-3 RAID room.

### Level editor (`--editor`, v0.2.4 E)

```bash
cargo run -p GTCSA -- --editor
cargo run -p GTCSA -- --editor --editor-focus lot:0:1:0
```

`--editor` launches the Hammer-style editor on the flat-lit `RenderPath::FlatEditor`
(no shadows, GI, volumetrics or post-processing). It loads the committed
`assets/maps/hk_downtown/metamap.json` + `building_lots.json`, applies the pending
records in `assets/maps/hk_downtown/editor_overrides.json` (stale revisions are
rejected, never applied) and edits buildings, walkways, roadways, parked cars and GTA
cohort anchors.

| Action | Key / Input |
|---|---|
| Free-fly camera | `W` `A` `S` `D` · `Space` / `C` up/down · `Shift` boost · mouse look |
| Top-down orthographic | `O` |
| Pick / select | `Left Mouse` (screen-centre crosshair) · `Tab` cycles |
| Place / delete | `P` · `Delete` |
| Placement kind | `1` building · `2` walkway · `3` roadway · `4` parked car · `5` cohort anchor |
| Next palette archetype | `X` |
| Nudge selection | `Ctrl` + `W` `A` `S` `D` (`Q` / `E` up/down) |
| Rotate / scale selection | `Ctrl` + `R` / `F` · `Ctrl` + `+` / `-` |
| Grid snap on/off (0.5 m / 15°) | `G` |
| Undo / redo | `Ctrl` + `Z` / `Y` |
| Save + regenerate metamap/lots | `F5` |
| Reload compiled documents | `F6` · regenerate without saving `F8` |
| Leave editor | `F1` / `Esc` |

Saving writes the canonical v1 patch (one resolved record per entity ID, deletes as
tombstones) and then runs `tools/build_hk_metamap.py --overrides …` followed by
`tools/build_hk_chunks.py --overrides …`, re-stamping `base_layout_revision` between
the two compilers. The result (revision, applied record count or the failing
validation reason) is shown in the editor HUD. `--editor-output <path>` writes the
patch somewhere else; regeneration needs the Python tools (a packaged build reports
the manual command instead). `F1` only toggles the editor in a process started with
`--editor`/`--editor-focus`; otherwise it keeps the in-game time-of-day hotkey.

---

## Build & Run

Linux (Debian/Ubuntu) build dependencies:

```bash
sudo apt-get install build-essential pkg-config \
  libdbus-1-dev libasound2-dev libxkbcommon-dev libwayland-dev \
  libx11-dev libxcursor-dev libxi-dev libxrandr-dev libvulkan-dev
```

No CJK font package is a dependency. The HUD and minimap draw Chinese street
names from a bundled SIL OFL subset (`assets/fonts/hud_cjk/`, 54 KB, 115
characters, embedded in the binary); a system CJK font such as `fonts-noto-cjk`
is read at runtime only to extend coverage beyond that subset, so a machine
without one still renders every street name. Regenerate the subset with
`python3 tools/make_hud_cjk_subset.py` after adding a street name, and note that
`hud_view::tests::hud_font_renders_every_needed_street_character` fails until it
is regenerated.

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
cargo test --workspace        # full release gate
tools/gate_release.sh         # pre-release only: section 7 + regen + packaged run
tools/gate_wave.sh            # between waves: fmt, scoped compile, 12 world invariants
tools/gate_quick.sh           # plan gates + risk-ranked iteration selection
tools/gate_quick.sh --list    # print the quick-gate selection, no build
```

`tools/gate_full.sh` is the v0.2.6 single release command: the plan's section 7
commands, two offline map-document rebuilds compared by digest and SVG bytes, and
a packaged plus fresh-checkout run
([gate list](roadmaps/v0.2.6-implementation-plan.md)). `tools/gate_quick.sh` is
the day-to-day loop: it runs the cheap section 7 checks (both `--check`s, the W0
validator and exporter, `cargo fmt`) plus the selection in
`tools/gate_quick_tests.txt` (236 tests on this tree), fails when a filter or an
ignored count drifts, and never removes a test from `cargo test --workspace`
([selection record](docs/gate-test-selection.md)). CI runs the same gates in the
`v0.2.17 plan gates` workflow and in the `verify` job before the four-platform
packaging.

From v0.2.7 the gate tiers are policy: **every wave and every intermediate
integration runs only `tools/gate_wave.sh`** — formatting, one `cargo check -p
<crate> --all-targets`, the plan validator and exporter only when plan data
changed versus `--base` (default `origin/main`), and 12 pinned world invariants
(district compile/fixture, pilot/kit, metamap lane geometry, lane graph, vehicle
support, editor ids, minimap ids). **The full suite and `tools/gate_release.sh`
run only on the pre-release candidate and on the final tagged tree.** No test is
deleted, renamed or `#[ignore]`d to make either tier green; the workspace totals
in `tools/gate_full.sh` are still asserted exactly
([policy and wave-gate scope](docs/gate-test-selection.md#8-v027-standing-policy-wave-gate-between-waves-release-gate-pre-release)).

**v0.2.7 release status.** The release is version **0.2.7** (`Cargo.toml` and every
workspace member in `Cargo.lock`). The final commit `ac07509` is the release candidate:
districts `a483b5d`, sections `667228c`, generator `32dbc51`, pins/fixture `9a73360`,
district pins `8df9598`, host-stable `ac07509`. The annotated tag `v0.2.7` and its GitHub
Release are cut on that commit after QA's verdict; nothing is deployed. The evidence
document — merge chain, gate ledger, fixture/digest tables, accepted exceptions and carried
risks (GPU-only evidence, untested audio, the two zero-owner Wan Chai blocks, the 2.7×
triangle budget, and the police-car/Bearcat licence blocking public asset redistribution) —
is [docs/v0.2.7-release-evidence.md](docs/v0.2.7-release-evidence.md). `tools/gate_wave.sh`
is the between-wave tier used on this tree; `tools/gate_full.sh` (aliased by
`tools/gate_release.sh`) is the pre-release/final-tree gate and does not run until QA's
verdict is in.

**v0.2.6 release status.** The release is version **0.2.6** (`Cargo.toml` and every workspace
member in `Cargo.lock`), tagged `v0.2.6` on `main` with a GitHub Release built from the
CHANGELOG section. The release candidate is the `v026/w4-integration` tree (Wave 3
`02032ab` plus W4 final `3496c7d`, W1 pilot retirement `d228495` and the licence audit
`b1d67be`). Nothing is deployed. The gate ledger, quick-gate numbers, district
verifier totals and the unresolved exceptions (no GPU evidence, packaged runs skipped on a
host without a Vulkan ICD, two deferred compiler ledger targets) are published in
[docs/v0.2.6-release-evidence.md](docs/v0.2.6-release-evidence.md). Publishing binary asset
bundles is still blocked by the police-fleet provenance audit in
[docs/v0.2.6-asset-licence-status.md](docs/v0.2.6-asset-licence-status.md); that blocks the
public asset release, not the `main` merge.

The v0.2.4 asset tree is ~455 MB after the cleanup: the Cenote reference export
and five unused Poly Haven prop packs that no loader, manifest or map referenced
were removed (33 files, 105,250,991 bytes).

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
| `--ui-scale auto\|0.75\|1.0\|1.25\|1.5` | HUD/menu scale; `auto` derives it from the window resolution |
| `--font-diag` | Draw the Latin + CJK font sample and log the glyph atlas report |
| `--screenshot-size <WxH>` / `--ui-dpi <n>` / `--menu-screen <page>` | Capture harness: physical size, simulated DPI and menu page |
| `--no-postfx` / `--tod <hour>` / `--stats` | Post-processing, time-of-day and stats overrides |
| `--perf` | Bounded frame profiler (1024-frame ring, p50/p95/p99, hitch ring, nine CPU stages) printed with `--stats` |
| `--gta-heat <1-5>` | Boot GTA with that wanted star level (capture/debug) |
| `--gta-police-demo patrol\|caiman\|bearcat` | Capture harness: parks a responding police unit at the Des Voeux market beat with its crew deployed |
| `--drive <hk_taxi\|minibus_red\|cyber_coupe\|delivery_van\|patrol_car\|caiman\|bearcat>` | Spawns and enters that car on boot (all seven kinds are drivable) |
| `--asset-root <dir>` / `GTCSA_ASSET_ROOT` | Bundle root (the directory holding `assets/`) for packaged builds |
| `--require-assets` | Fail startup when the player rig does not validate (CI and capture runs) |
| `--editor` / `--editor-focus <target>` / `--editor-output <path>` | In-game level editor, optional initial selection and patch path |
| `--test-shatter` / `--bullet-time` | Destruction and slow-motion test harnesses |

---

## Application icon & branding (v0.2.2)

The icon artwork (`assets/icon/game-icon.png`, 1024×1024 RGBA, the unmodified master) is converted into every per-platform artifact by one script, and every packaging reference is checked by one validator:

```bash
python3 -m pip install pillow
python3 tools/gen_game_icon.py      # regenerate (only needed when the master changes)
python3 tools/validate_icons.py     # stdlib-only CI check, no Pillow required
```

| Artifact | Purpose |
|---|---|
| `assets/icon/game-icon.png` | Master 1024×1024 RGBA artwork (kept byte-identical to the source) |
| `assets/icon/gtcsa.ico` | Windows exe/shortcut icon — 16/24/32/48/64/128/256 px frames (DIB below 128 px, PNG above) |
| `assets/icon/gtcsa.icns` | macOS app-bundle icon — `icp4`…`ic14`, 16–1024 px at @1x and @2x |
| `assets/icon/png/icon-<N>.png` | Linux hicolor PNGs at 16/24/32/48/64/128/256/512 px |
| `assets/icon/linux/gtcsa.desktop` | freedesktop launcher with `Icon=gtcsa`, `Exec=GTCSA` |
| `docs/media/gtcsa-social-preview.png` | 1280×640 GitHub social preview (upload manually in repo settings) |

Wiring:

- **Runtime window:** [`crates/GTCSA/src/icon_assets.rs`](crates/GTCSA/src/icon_assets.rs) embeds `assets/icon/png/icon-256.png` with `include_bytes!`, decodes it to RGBA and applies it through `winit::window::Icon::from_rgba` in `resumed()`. If decoding or validation fails it logs once and falls back to a procedural 32×32 tile, so boot never aborts on a broken asset.
- **Windows:** [`crates/GTCSA/build.rs`](crates/GTCSA/build.rs) compiles `assets/icon/gtcsa.ico` plus `FileDescription`/`ProductName`/`ProductVersion`/`FileVersion` version info into the exe via `winres`; the release zip also ships `gtcsa.ico` for shortcuts.
- **macOS:** the release job assembles `GTCSA.app` with `Contents/Resources/gtcsa.icns` and `CFBundleIconFile=gtcsa.icns` in `Info.plist`. The game still resolves `assets/` relative to the working directory, so launch it from the extracted folder (`./GTCSA.app/Contents/MacOS/GTCSA`); the bundle supplies the Dock/Finder icon.
- **Linux:** the release tarball ships `share/icons/hicolor/<N>x<N>/apps/gtcsa.png` for all eight sizes plus `share/applications/gtcsa.desktop`, so `cp -r share/* /usr/local/share/` installs a launcher with the icon.
- **CI gate:** `.github/workflows/release.yml` runs `tools/validate_icons.py` in a dedicated job before any platform build starts.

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

## Workspace Crates

- `crates/engine_core`: Fixed-timestep (`128 Hz`) simulation clock, input state, material penetration properties, and the shared v3 net protocol (mode identity, room descriptor, `mode_state` and `raid_state` payload types).
- `crates/engine_audio`: `kira` spatial audio manager and procedural/PCM sound bank.
- `crates/engine_physics`: Hybrid `rapier3d` world, CS-style kinematic controller, swept raycasting, and procedural mesh/voxel destruction.
- `crates/engine_render`: `wgpu` HDR PBR renderer, mipmapped materials, split post chain, soft CSM shadows, dynamic SH GI grid, froxel volumetrics, weather regimes, tactical optics (flashlight / laser / NVG / thermal), and frame pacing.
- `crates/GTCSA`: `GTCSA` gameplay, splash menu, HUNT/GUNRACE/COOP_SIEGE/RAID rules, the HK Cyberpunk map (v0.2.1 districts + anchors), loot props, rigged characters, per-part health, ballistics, explosives, squad bots, acoustics, HUD and SFU lobby client.

Third-party character/texture sources are listed in `assets/ASSETS_LICENSES.md`; the v0.2.1 loot props and their manifest are CC0 and generated by `tools/gen_loot_props.py` (see `assets/models/loot/loot_manifest.json`). The v0.2.2 police rigs (`assets/characters/police`, `assets/characters/police_tactical`) are CC0, generated by `tools/gen_police_character.py` and documented in `assets/characters/characters_manifest.json`; they are asset-ready but not in the lobby roster yet. The v0.2.2 police vehicles (`assets/vehicles`) are split: the **Caiman MRAP** is a CGTrader free model by `soukousya` under the CGTrader Royalty Free License (no AI), with the license text and attribution in `assets/vehicles/caiman/LICENSE.md`; the patrol car and the retired-to-fallback Bearcat were uploaded by the team, but the repository records no source URL, author, licence variant/version or licence text for either model, so their earlier "CC license" description is **unverified**. A public build or release asset set must **not** ship those two models until provenance and a licence file are supplied; the audit, the missing evidence and the options are in [`docs/v0.2.6-asset-licence-status.md`](docs/v0.2.6-asset-licence-status.md). This is a public-asset-release blocker, not a code blocker for the `main` merge or for local/integration builds. The UI font (`assets/fonts/sansation/Sansation-Regular.ttf`) is **Sansation** by Bernd Montag under the **SIL Open Font License 1.1**, shipping with its `OFL.txt`; CJK glyphs come from the platform font at runtime (never bundled), and both are recorded in `assets/ASSETS_LICENSES.md`.

### Art toolchain (v0.2.4 workstream H)

Two offline, re-runnable scripts back the street-kit work. Both need `Pillow`
(`python3 -m pip install --user pillow`) and nothing else; neither needs a GPU.

- `python3 tools/audit_hk_assets.py` reads the GLB JSON/BIN chunks of the candidate
  models plus the twelve `hk_facades` packs, cross-references which asset paths the
  Rust sources actually mention, and writes `captures/v0.2.4-art/h1_asset_audit.{json,md}`
  with 1 m-checker / 1.8 m-figure staging PNGs for each candidate. `--no-render`
  skips the images; `--models a.glb b.glb` audits an explicit list.
- `python3 tools/fetch_hk_surfaces.py` downloads the three CC0 ambientCG families the
  shipped packs do not cover (stained soffit, trench-repaired asphalt, aged enamel),
  packs albedo/normal/roughness/ARM at 1K/512/128 into `assets/textures/hk_surfaces/`,
  and records the upstream id, page URL, licence, zip SHA-256, per-file SHA-256,
  metres per tile and the +Y normal convention in `surfaces_manifest.json`.
  `--check` re-verifies the committed hashes instead of downloading.
- `python3 tools/art_preview.py --obj|--glb <path> --out <png>` renders a dry-clay
  frame with the same checker and figure, used for the frontage LOD review.

The 40 m frontage kit itself lives in `crates/GTCSA/src/city_chunks/frontage.rs`
(metric bays, shop tenancies, canopy/socket chains, hero and procedural adapters).

---

## v0.2.1 verification

- `cargo check --workspace`, `cargo test --workspace` and both `cargo build -p GTCSA` (debug) and `cargo build --release -p GTCSA` pass on the integration branch.
- `npx tsc --noEmit` and `npx wrangler deploy --dry-run` pass for `workers/gtcsa-sfu` (bindings: `LOBBY_ROOM`, `PLAYER_VAULT`).
- Software-Vulkan smoke (`Xvfb` + `lavapipe`, 1280×720) renders the splash (`GTCSA 0.2.1 - CS3`), HUNT HUD, RAID HUD, monsoon + flashlight + NVG/thermal frames and the six-character lobby without panicking; the debug binary was part of that run.
- **Gaps:** no real-GPU frame-rate/audio measurement (no audio device in CI), no two-client room rehearsal against the deployed Worker, the loot props never disappear once a container is searched, and the `raid_state` bridge is clock/rotation-level (no remote drop claiming yet).

---

## v0.2.5 verification and open limits

- The version reads `0.2.5` in `Cargo.toml`, all five workspace members in
  `Cargo.lock`, `workers/gtcsa-sfu/package.json` and the `package-lock.json` root;
  the splash footer derives from `CARGO_PKG_VERSION` and the release binary
  reports `GTCSA 0.2.5 - CS3`.
- `cargo test --workspace` passes (677 tests), `cargo check --workspace --all-targets`
  and `cargo build --release -p GTCSA` succeed, and `npx tsc --noEmit` plus
  `npx wrangler deploy --dry-run` pass in `workers/gtcsa-sfu`. The GLB and icon
  validators pass.
- CI still publishes from `v*` tags: exactly four platform builds (macOS arm64,
  Windows x64, Linux x64/arm64) gated on `needs: [icons, verify]`, and `verify`
  runs the full `cargo test --workspace` rather than the quick gate.
- **Open limits:** the reported 5–10 FPS hitch has no attribution — the profiler
  ships the per-stage data path, but on llvmpipe every frame is ~320–410 ms, so a
  50–150 ms excursion is inside the software floor. Impact-audio de-ringing is
  code-and-test verified only, because listening tests need a real audio device.
  Real-GPU frame rates and the art/sign-off pass remain the user's test pass.
  The frontage kit is still unwired: the live generated path emits signs as
  `SignOwner::Archetype` until the kit is connected to `city_chunk_plans`.
