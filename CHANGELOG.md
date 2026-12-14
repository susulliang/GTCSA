# Changelog

All notable changes to GTCSA. Dates are the integration dates recorded in the repository.

## v0.2.1 — 2026-12-15

Consolidated baseline `a6978bc` (v0.1.2 + v0.2) plus the v0.2.1 roadmap branches:
render, level, loot, gameplay, multiplayer and QA.

### Added

- **RAID mode** (`crates/GTCSA/src/modes/raid.rs`): 1–4 operator extraction contract with a
  25-minute clock, 8 seeded loot containers, 3 rotating extraction points (120 s open window,
  signal smoke), keep-or-lose gear, teammate death drops with recovery, settlement rewards and a
  persistent stash behind the `StashStore` trait (`MemoryStash` locally).
- **`--raid`, `--squad <1-4>`, `--raid-extract-open`** launch flags; `F6` restarts a raid in game.
- **v0.2.1 map districts**: Des Voeux Road, Mid-Levels and Queen's Road geometry with stacked
  layers and climbable wedges (`map_hk_v021*.rs`), plus `EXTRACTION_ANCHORS` and
  `HIGH_VALUE_LOOT_ANCHORS` exported for gameplay.
- **Loot props**: 9 CC0 GLB props with albedo/ORM textures and `loot_manifest.json`; the HK map
  loads them from the manifest and places them on the high-value anchors.
- **Weather regimes** (`CLEAR` / `SNOW` / `MONSOON`) driving particles, sky haze, wetness and
  surface shading; `F2` cycles them and `--weather clear|snow|rain` overrides.
- **Tactical optics**: flashlight spot light with volumetric cone (`F`, `--flashlight`),
  visible/IR laser sight (`L`, `--laser`), night vision and thermal palettes (`N`, `--nvg`,
  `--thermal`).
- **Protocol v3** (`engine_core::net_protocol`): `RAID` room id, `RaidSessionNet`,
  `RaidStateSnapshot`/`RaidNetState`, `ExtractionPointNet`, `RaidDropNet`, `StashNet` and the
  `raid_state` channel.
- **`PlayerVault` Durable Object** in `workers/gtcsa-sfu` for the durable raid stash.
- **Lobby `[F7]` RAID selector** and protocol-3 join path (`NetClient::connect_raid`).
- **Per-part health** (head, torso, stomach, arms, legs), armor mitigation, bleed-out/revive and
  limb penalties; **squad AI** roles with visual detection, hearing, contact reports and
  flash-bang reactions; a procedural **acoustics** layer (indoor/outdoor, MTR tunnel).
- **QA acceptance matrix** (`docs/v0.2.1-acceptance-test-matrix.md`).
- Integration test coverage for the raid wire bridge (`net_state`, `apply_remote`).

### Changed

- HUD telemetry now reports **precipitation intensity** (label `PRECIP`) instead of a snow-only
  percentage; the environment hint reads `[F2]PRECIP`.
- `F5` stays context-sensitive (HUNT restart in game, `COOP_SIEGE` in the lobby); `F6` is
  `DEATHMATCH` in the lobby and raid restart in game; `F7` is lobby-only.
- Raid containers and extraction points now come from the v0.2.1 anchor catalogue when the HK map
  is active (imported maps fall back to waypoints).
- Workspace package version bumped to `0.2.1`; the splash footer reads `GTCSA 0.2.1 - CS3`.

### Fixed

- `engine_render/material.rs` `u32` overflow in debug builds (`wrapping_mul`).

### Verification

- `cargo check --workspace`, `cargo test --workspace` (116 tests), debug and release builds pass.
- `npx tsc --noEmit` and `npx wrangler deploy --dry-run` pass (LOBBY_ROOM + PLAYER_VAULT).
- Software-Vulkan smoke (Xvfb + lavapipe) captured splash, HUNT, RAID, monsoon/NVG/thermal and the
  six-character lobby; no panic in the debug build.

### Known gaps

- No real-GPU frame-rate or audio validation (CI has no audio device).
- No two-client rehearsal against a deployed Worker; no server-authoritative simulation.
- Loot props are static scenery and do not disappear when a container is searched.
- `raid_state` bridging covers clock and extraction rotation; remote death-drop claiming is not
  wired into gameplay yet.

## v0.2 — 2026-12-14

### Added

- Splash menu with Single Player / Multiplayer / Settings and a single-player mode page.
- HUNT, GUNRACE and COOP_SIEGE rules (deterministic, unit-tested) with HUD panels.
- Multiplayer protocol v2: room modes, `mode_state` channel, 4-digit SFU lobby, character select.
- Six rigged characters (Sul, Botty, Ninja, Swat, Sci-Fi, Punk).

### Changed

- One shared `GameMode` type in `engine_core`; modes and multiplayer no longer duplicate it.
- HUNT `F5` restart and lobby mode keys documented as context-sensitive.

## v0.1.2 — 2026-12-14

### Added

- Four-layer vertical HK Cyberpunk level (streets, L1 skywalk, L2 terrace, L3 roof).
- Character work: three new rigged characters, 17-bone procedural locomotion.
- Renderer work: mipmapped textures, split LDR post chain with RCAS/vignette/CA/grain, soft CSM
  shadows, frame pacing (`--fps-cap`, present mode, max frame latency).

### Fixed

- Debug `engine_render/material.rs` overflow (verified in the v0.2.1 integration).
