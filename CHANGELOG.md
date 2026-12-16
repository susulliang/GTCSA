# Changelog

All notable changes to GTCSA. Dates are the integration dates recorded in the repository.

## v0.2.5 — Low-heat police encounters, a coherent street grid and a frame profiler

Six workstreams integrated as `c013bcd` (`trae/v025-integration`, built on
`trae/v025-w0-perf`, `-w1-w5-police`, `-w2-traffic`, `-w3-city`, `-w4-audio` and
`-w6-signs`) on top of the v0.2.4 `ddec5d9` release, plus the one-star arrest fix
`e961ed3`.

### Added

- **Low-heat police encounter (W1)** —
  `police_response::PoliceEncounter` runs `Approach → Challenge → Arrested`:
  officers close to speaking range with weapons down, the lead officer shows and
  speaks the exact `POLICE: Stop here and lower your weapon` line inside a 4.0 s
  response window, 7.0 m range, line of sight and the same deck (±1.6 m), and a
  compliant player is arrested instead of shot. Running beyond 14 m is
  `Pursuit` (chase, no fire), while aiming at an officer, firing or a tier
  escalation is `Hostile` and hands the unit back to the existing response.
  Arrest clears wanted heat and uses the safe respawn once; heat that clears
  before contact stands the unit down without pinning it. The host pins the
  opening star tier through `police_heat_floor` for as long as every compliant
  condition holds, because the 6 s decay grace plus the 4 s window would
  otherwise erase the meter before the arrest lands.
- **Police hull persistence (W5)** — ending a dispatch ends the route, not the
  car: a retired hull stays parked and enterable near the player and is only
  collected once it has been abandoned, unoccupied and outside the 45 m
  retirement radius for 8 s. A player-driven or interaction-pending hull is
  never collected, a tier change during an approach keeps the old hull
  enterable, and the budget counts live plus retired hulls so a second dispatch
  cannot spawn a duplicate.
- **Generated street network and frontage (W3)** —
  `street_net::build_lane_meshes` meshes 778 lane runs (40,759 m, 99.7 % of the
  40,873 m previously drawn only on the minimap) into four merged submissions,
  so the city runs 8 street draws with the hero corridor and keeps the
  63/64 high-batch budget. The Rumsey Street Flyover becomes 190 deck spans (top
  6.50 m, 1.0 m thick, underside 5.50 m, piers every 24 m) with published
  `bridge_deck` / `bridge_pier` colliders and a layer-aware ground query, so a
  tyre and a foot agree on their own layer. 142 W3 parcels on 35 of 49 buildable
  chunks lift covered frontage from 4,464 m to 7,601 m (13.6 % → 23.1 %),
  usable entrances from 197 to 339 and cut the mean longest blank frontage from
  75.5 m to 70.2 m under five district massing rules, adding five 96–148 m
  skyline landmarks. The signed seam, hero chunks, 55 facilities, anchors and
  draw budgets are unchanged; the regenerated fixture digest is
  `12a31ef35868c314`.
- **Storefront sign de-duplication (W6)** — one owner per
  `(lot face, bay, level, slot)` socket and one atlas artwork per bay, assigned
  in street order so a board never repeats the artwork of the boards before it.
  `SignOwner::{Archetype, FrontageKit}` guarantees exactly one emitter per
  socket: the kit path suppresses only the archetype's shop-face boards and
  keeps its fins and other elevations. The audit publishes `duplicate_faces`
  whenever a face would collapse, and `captures/v025-signs/` records 29 boards
  across three lots as a CSV plus a strip render.
- **Frame profiler and `--perf` (W0)** — a bounded, allocation-free
  `PerfDiagnostics` is wired into the host with a 1024-frame ring, a 512-frame
  percentile window, a 64-entry hitch ring (50/100/200 ms buckets), nine CPU
  stages (fixed simulation, traffic, bots, vehicles, city chunks, audio, render
  submit, persist, present wait), counters and gauges. `--perf` opts in and
  prints the report on the existing 120-frame `--stats` cadence; with the flag
  absent every call is one branch. The Gate A baseline and the reproduction
  matrix live in `docs/v0.2.5-w0-baseline.md`.

### Fixed

- **Gunfire no longer earns a star per shot (W1)** — `GTA_GUNFIRE_HEAT` drops
  from 12.0 to 2.0 against the unchanged 10/30/50/72/90 thresholds, so one
  discharge is a low-impact report rather than a wanted level. A witnessed
  discharge is credited at most once per 1.0 s of simulation time regardless of
  pellet count or render rate, the open street witnesses while Mid-Levels alleys
  and MTR tunnels break line of sight, and every explicit crime keeps its full
  weight (robbery alarm 30, witness 6, property damage 10, officer down 45).
  Trial pacing is one star at ~4 s and two stars at ~14 s of continuous public
  fire.
- **Traffic maintains physical separation (W2)** — one per-tick occupancy
  resolver replaces the same-lane-only gap check: swept envelopes with a 0.40 m
  air gap, 7 m lane slots, a fixed priority order (the authored parked tram as a
  static hull, then registry hulls, then ambient grants), conflict-aware
  truncation with lane-change and reroute fallbacks, and a bounded 0.06 m
  recovery step (≤160 ticks) instead of a teleport. A taxi on the flyover no
  longer yields to the tram below, a car stops before the parked tram and the
  queue clears once it is gone, and a blocked car recycles after 30 s out of
  view.
- **Ordinary bullet impacts no longer ring (W4)** — a new
  `SoundId::SurfaceImpact` (a ~35 ms low-passed noise transient with no tonal
  component) is the dry cue for an ordinary hard-surface strike.
  `SoundId::is_ringing_cue()` names the tonal cues (`Tinnitus`, `FlashRing`,
  `HelmetDink`, `CasingBounce`) and the tests keep ordinary hits off all of
  them, while `BulletWhiz` stays reserved for genuine pass-by and ricochet. The
  dry bank moved into `build_dry_bank()` so cue selection is testable on a
  machine with no audio output.

### Verified

- Version bump assertions: `Cargo.toml` `[workspace.package] version`, all five
  workspace members in `Cargo.lock`, `workers/gtcsa-sfu/package.json` and its
  `package-lock.json` root all read `0.2.5`; the splash footer is
  `concat!("GTCSA ", env!("CARGO_PKG_VERSION"), " - CS3")` with no hardcoded
  version in a UI string, and the release binary embeds `GTCSA 0.2.5 - CS3`.
- `cargo test --workspace`: **677 passed, 0 failed, 0 ignored** on Debian 13
  x86-64, Rust 1.96.0 stable.
- `cargo check --workspace --all-targets` and `cargo build --release -p GTCSA`
  succeed; `npx tsc --noEmit` and `npx wrangler deploy --dry-run` pass in
  `workers/gtcsa-sfu`; `tools/validate_glb.py` and `tools/validate_icons.py`
  pass.
- `.github/workflows/release.yml` is unchanged: `v*` tags (plus manual
  dispatch), exactly four platform builds (macOS arm64, Windows x64, Linux
  x64/arm64) gated on `needs: [icons, verify]`, and the verify job runs the full
  `cargo test --workspace`, not `tools/gate_quick.sh`.
- **Not verified here:** the reported 5–10 FPS hitch has no attribution — the
  profiler ships the per-stage data path, but on llvmpipe the whole run sits at
  2.4–3.1 fps, so a 50–150 ms excursion disappears inside the software floor.
  The impact-audio change is code-and-test verified only: listening tests need a
  real audio device. Real-GPU frame rates and the art/sign-off pass remain the
  user's test pass. The frontage-kit path is still unwired — the live generated
  path emits signs as `SignOwner::Archetype` until the kit is wired into
  `city_chunk_plans`.

## v0.2.4 — In-game editor, exposure pass, city density and the Wave 1 fixes

Six-part delivery integrated as `25172e7` (`trae/v024-integration`, built on the
`trae/v024-editor`, `trae/v024-quick-gate`, `trae/v024-exposure`,
`trae/v024-asset-cleanup` and `trae/v024-density` branches) on top of the v0.2.3
`b2d5f61` release.

### Added

- **In-game level editor (workstream E)** — `--editor` (and
  `--editor-focus lot:<x>:<y>:<idx>`) launches a Hammer-style editor on the new
  flat-lit `RenderPath::FlatEditor` (no shadows, GI, volumetrics or post). It loads
  the committed `metamap.json` + `building_lots.json`, edits buildings, walkways,
  roadways, parked cars and GTA cohort anchors (`editor/world.rs`,
  `editor/runtime.rs`, `editor/regen.rs`), and supports free-fly and top-down
  cameras, screen-centre picking, `Tab` cycling, placement and deletion, 0.5 m / 15°
  grid snap, undo/redo and nudge/rotate/scale of the selection. Saving writes the
  canonical v1 patch (`editor_overrides.json`, one resolved record per entity,
  deletes as tombstones, stale base revisions rejected) and then re-runs
  `tools/build_hk_metamap.py --overrides …` followed by
  `tools/build_hk_chunks.py --overrides …`, re-stamping `base_layout_revision`
  between the two compilers; the editor HUD reports the revision, the applied
  record count or the failing validation reason.
- **Exposure, wet street and sign pass (workstream I)** — a packed per-material
  surface mask (`R` gutter/basin, `G` cover/shelter, `B` sign-letter emission,
  `A` presence) with a neutral 1×1 fallback so mask-less materials keep the legacy
  path, plus loader and streaming support that preserves the mask across promotion
  and eviction. Wet pooling now keys off the geometric up vector plus basin/cover,
  which keeps dry wheel bands and sheltered thresholds dry; ripple detail stays
  inside the pool weight. Sign emission is confined to the lettering mask, so the
  housing stays dark and the glyphs stay legible under exposure and bloom (glyph
  contrast 3.56 masked vs 2.39 legacy, housing luma 0.26 vs 0.39). Added a baked
  local street environment card (L0+L1 SH, three multiplies per pixel, sky fallback
  when absent), a three-band atmospheric mist owned by `AtmosphereSettings`
  (22 / 70 / 97 m, 0.65 max mix, matching the legacy ramp), opt-in diagnostic views
  (roughness, emission, cover, wet pool, geometric up/basin, street env), an
  exposure lock and scene-grading toggle on `Renderer`, night-ops optics that skip
  grading, and a headless `RenderContext` for offscreen capture.
- **District density and facilities (D6)** — the layout pass now fills all 56
  generated chunks to the plan's 20–45 % footprint band and district lot floor
  (6 in Central / Sheung Wan / Wan Chai, 4 in Admiralty / Mid-Levels) with
  deterministic street-oriented infill, keeping the four authored hero chunks and
  the D5 seam slice intact. `building_lots.json` moves to schema 2 and records
  `buildable_m2`, `target_lots`, `fill_from` and `facilities`; every generated
  chunk publishes one of the eight `ContentKind` facility rows, waterfront chunks
  get a pier/park/plaza instead of massing, and each district owns a park plus a
  civic facility. The seam gains two authored fill parcels (18.7 % → 40.4 %) and
  D6 fill lots carry `v024` ids instead of impersonating legacy ledger entries.
  HLOD keeps the ten richest parcels detailed and prisms the rest, and generated
  facilities use a low-batch painter so the 130 m street batch budget holds at
  63/64. The regenerated documents are `building_lots.json` (453 lots: 241 legacy
  + 212 D6), a byte-identical `metamap.json` and `v024_world_fixture.json`
  (digest `362f19ca03846001`).
- **Reduced QA gate** — `tools/gate_quick.sh` runs a risk-ranked selection from
  `tools/gate_quick_tests.txt` (165 of the 566 workspace tests on this tree, 29.2 %,
  58 filtered runs), fails on a selection drift and prints per-row timing;
  `tools/gate_full.sh` stays the release gate (`cargo test --workspace`, unchanged
  and never reduced) and `docs/gate-test-selection.md` records the selection and
  its verification at `a74ae3f` (159 of 526). No test is deleted, renamed, ignored
  or feature-gated by the quick gate.

### Fixed

- **Wave 1 — the player character loads in shipped builds (workstream A)** — all
  character, fixer, NPC and attachment paths go through
  `runtime_paths::RuntimePaths` (`--asset-root`, `GTCSA_ASSET_ROOT`,
  `<exe>/assets`, `<exe>/../assets`, `<cwd>/assets`, dev fallback last) instead of
  a compile-time `CARGO_MANIFEST_DIR` join, so a packaged `GTCSA` + `assets/`
  layout resolves. Startup preflight reports the 9 base rigs, 4 fixer GLBs and 8
  attachment GLBs (21/21 on a shipped tree) with per-file failures, and
  `--require-assets` exits non-zero when the player rig does not validate. A
  missing rig now falls back to `assets/characters/fallback/fallback_player.glb`
  (single-primitive, 1.80 m, 17-bone-compatible mannequin) with a
  `[assets] FALLBACK` HUD tag instead of an invisible player.
- **Wave 1 — one drivable-vehicle registry (workstream B)** — `vehicles/registry.rs`
  owns the single `VehicleRegistry::spawn` hand-off with
  `VehicleSpawnSpec { kind, pos, yaw, source, occupant, priority }` and the
  `ParkedAnchor { slot_id }` / `PoliceDispatch { unit_id }` / `TrafficPool` /
  `Debug` sources, replacing the hard `spawned >= 24` cap with per-source budgets
  (24 parked bodies inside 400 m, 4 police hulls, 6 traffic cars). All 87 authored
  parking anchors are registered and nearby, highest-priority slots get a physics
  body; taken/returned state is carried by slot id. Police units now hand their
  pose to a manager-owned rapier body, so the patrol car, Caiman and Bearcat are
  enterable once the crew dismounts instead of being visual-only.
  `every_vehicle_kind_is_drivable`, `parked_anchors_are_all_registered`,
  `parked_supercar_is_enterable`, `police_unit_is_enterable_after_dismount` and
  `bearcat_and_patrol_car_glbs_load` lock the contract down.
- **Wave 1 — GTA sandbox vitals (workstream C)** — `GTA_SANDBOX_MAX_HP` and
  `GTA_SANDBOX_MAX_ARMOR` are 420, applied on GTA entry and on every respawn
  (including `--at` debug spawns); `PlayerState` gained `max_armor` and respawn
  restores it. Other modes keep the 100/100/100 baseline, armour absorption maths
  is unchanged, and HP/armor stay run state (never written to `gta_profile.json`).
- **Wave 1 — vehicle entry keys** — in GTA, `E` is the interact key but a car
  within reach wins, so the mission prompt no longer swallows the drive action;
  `F` stays an alias (outside GTA it remains the flashlight toggle).

### Removed

- **~100 MB of unreferenced assets** — deleted the ported Cenote reference export
  (`assets/maps/cenote`: VPK, entity dump, physics GLB, trigger PNGs — never
  loaded at runtime) and five raw Poly Haven CC0 prop imports no loader, manifest
  or map referenced (`ammo_box`, `bolt_action_rifle_7_62`, `old_military_crate`,
  `service_pistol`, `stick_grenade`): 33 tracked files, 105,250,991 bytes. Hero-map
  props, `hk_downtown` geography, `hk_facades` / `hk_surfaces` art kits, loot,
  vehicles, characters, radio and icon packaging are untouched; licence lines,
  `assets/maps/README.md` and the obsolete `cenote.glb` `.gitignore` rule were
  updated to match.

### Verified

- Version bump assertions: `Cargo.toml` `[workspace.package] version`, all five
  workspace members in `Cargo.lock`, `workers/gtcsa-sfu/package.json` and its
  `package-lock.json` root all read `0.2.4`; the splash footer is
  `concat!("GTCSA ", env!("CARGO_PKG_VERSION"), " - CS3")` with no hardcoded
  version in a UI string, and the release binary embeds `GTCSA 0.2.4 - CS3`.
- `cargo test --workspace`: **566 passed, 0 failed, 0 ignored** (12 test binaries)
  on Debian 13 x86-64, Rust 1.96.0 stable. `tools/gate_quick.sh`: PASS, 165
  selected tests in 58 filtered runs.
- `cargo build --release -p GTCSA` succeeds (27.5 MB binary); `npx tsc --noEmit`
  and `npx wrangler deploy --dry-run` pass in `workers/gtcsa-sfu`;
  `tools/validate_glb.py` passes 9 character and 7 vehicle GLBs and
  `tools/validate_icons.py` passes all 102 icon checks.
- These are the v0.2.4 release gates; CI runs the full gate in the `verify` job
  (`cargo test --workspace`, not the quick gate) before the four-platform
  packaging triggered by the `v0.2.4` tag.
- **Not verified here:** real-GPU frame rates, audio output, a two-client room
  rehearsal against the deployed Worker and a Cloudflare deployment, and the
  editor's save/regenerate path needs the Python compilers (a packaged build only
  prints the manual command).

## v0.2.3 — City-scale expansion, streaming, drivable vehicles and net v3

Ten-part roadmap delivery integrated as `bcff23a` (`v0.2.3-integration`, built on
`70c4454` / `3a2fe18` / `5cfcaf4`).

### Added

- **City expansion (C)** — `hk_downtown` grows from the v0.2.2 hero block to a 10 × 6
  chunk grid of 128 m chunks (`1,280 m × 768 m`) generated from real Hong Kong OSM +
  elevation reference data (`tools/fetch_osm_hk.py`, `tools/cache/hk_osm_raw.json`).
  Ten building archetypes (`city_chunks/archetypes.rs`) at a 3.6 m storey module,
  twelve CC0 PBR facade materials under `assets/textures/hk_facades/` (curtain glass,
  mosaic tile, granite, terrazzo, roll shutter and more) with a shared atlas, and a
  chunk HLOD baker that collapses dense lots into 800–1,500 triangle proxies.
- **Engine scalability (A)** — frustum + distance-tier culling over a growable
  instance storage buffer (`engine_render/culling.rs`), automatic 3-tier mesh LOD
  (`engine_render/lod.rs`) and proximity texture mip residency
  (`engine_render/streaming.rs`): materials beyond 135 m stay `LowOnly` (128×128) and
  promote to `HighResident` within 95 m.
- **City metamap and traffic (B)** — `CityMetaMap` schema (`city_chunks`/`metamap`),
  an O(1) 16 m lane spatial grid (`metamap/spatial_index.rs`), hierarchical A* road
  routing and IDM car-following traffic spacing (`metamap/traffic_ai.rs`), so civilian
  traffic keeps lane discipline and brakes instead of stacking.
- **Character appearance and attachments (D)** — runtime `CharacterAppearance`
  (headwear, back gear, palette) persisted across sessions, a 16-tile palette atlas
  baker (`character_custom/palette_baker.rs`), bone-socket rigid attachments on the
  canonical CS3 17-joint rig (`character_custom/attachments.rs`) and a 3-tier crowd
  animation LOD driven by camera distance (`character_rig.rs`).
- **Drivable vehicles (E)** — GTA-style raycast suspension and arcade drift physics
  (`vehicles/physics.rs`), seamless enter/exit on `F` with a chase camera
  (`vehicles/camera.rs`), and a vehicle-vs-prop destruction solver
  (`vehicles/prop_impact.rs`) that shatters breakable street props while the vehicle
  keeps most of its speed.
- **Ballistics recalibration (F)** — `WeaponSpec` and
  `engine_physics/mesh_destruction.rs` thresholds retuned so small-arms fire no longer
  excavates concrete: one Deagle/AK-47 round on solid concrete does not breach and
  removes no triangles, one round shatters glass, and 16 concentrated AK-47 rounds in
  an 18 cm cluster breach a 0.20 m partition.
- **Minimap** — `engine_render::MinimapRenderer` plus `minimap_data.rs` build a bounded
  city document (major roads, district shading, lots, markers) and draw it into the
  HUD in follow and fixed full-map views on a 4096-vertex budget, clipping loudly
  instead of overflowing.
- **HUD** — minimap panel, radio track line, vehicle speed/HP readouts and appearance
  labels integrated into the existing nine-anchor, resolution-scaled HUD at 1080p and
  4K.
- **Radio** — the GTA mode starts the licensed radio playlist from `assets/radio`,
  with `P` pause/resume and `F9`/`F10` previous/next; the current track title and
  paused state render in the HUD.
- **Network v3** — protocol v3 (see `workers/gtcsa-sfu/PROTOCOL.md`) mirrors
  `CharacterAppearance` on `char_select`/`state`, adds `vehicle` snapshots to `state`
  and `vehicle_claim`/`vehicle_release` driver-seat locks so two co-op players cannot
  claim the same seat, alongside the existing `GTA` room and `gta_state` channel.

### Fixed

- G2 integration fixes (`bcff23a`): the expansion chunks now generate solid ground and
  collision instead of empty air, the selected outfit persists through
  `gta_persist`, and HLOD switches early enough to keep street-level draw counts down.
- Crowd animation LOD now follows camera distance (`6d6f927`), and the C2 chunk API no
  longer warns outside tests (`70c4454`).
- Muzzle-origin tracers and the pre-sunset default time (`78cf984`), doubled bullet
  speed plus the objective, patrol and respawn gaps (`24a0cc8`).

### Known issues

- **Street-level draw budget miss:** the `10 × 6` downtown map records
  `visible_draws = 913` from street level against the roadmap target of `<= 650`
  (rooftop target `<= 950`). The expansion is playable but this acceptance gate is not
  met yet and must not be reported as passing.

### Verified

- `cargo test --workspace`: **436 passed, 0 failed** (0 warnings);
  `cargo build --release -p GTCSA` and `cargo fmt --all -- --check` pass on
  Rust 1.100.1 stable. `npx tsc --noEmit` and `npx wrangler deploy --dry-run` pass in
  `workers/gtcsa-sfu`. `tools/validate_glb.py` passes 9 character and 7 vehicle GLBs,
  and `tools/validate_icons.py` passes all 102 icon checks.
- These are the v0.2.3 release gates; CI runs them in the `verify` job before the
  four-platform packaging.

## v0.2.2 — Character integration: Silver Fox, Triads Guard, Cyber Runner

### Added

- **Per-character height** on `CharacterTemplate` / `RiggedCharacter` / `Bot` / `RemotePlayer`:
  collision body and head boxes, eye/aim pivot and weapon-IK reach now derive from the authored
  height instead of assuming 1.80 m. Silver Fox and Cyber Runner are 1.80 m; the Triads Guard keeps
  his authored 2.00 m silhouette with a raised capsule, +0.20 m eye/aim pivot and 1.11× weapon reach.
- **Silver Fox boss** at the rooftop relay Black-Lotus watch: 900 HP / 350 armour, M4A4, laser and
  flashbang pushes, three Black-Lotus bodyguards, a `SILVER FOX` nameplate, a boss health/armour bar
  on `UiLayout`, and a one-shot $8,500 + $4,000 stash + 150 REP payout with a crackable vault safe.
- **Triads Guard** as the 2.00 m Neon Dragons elite/guard variant, and **Cyber Runner** as the fast
  low-armour 1.80 m courier/flanker in the same cohort pool. Neither is a lobby playable choice.
- `--gta-characters silver_fox | height | runner | aim` stages the three characters with a fixed
  camera for reproducible in-engine captures.

### Verified

- `cargo test --workspace` passes, including the 17-bone GLB contract, 2.00 m head-box raycast,
  cohort variant selection and profile-stat tests. Debug/release builds and lavapipe captures are
  recorded under `screenshots/v022-characters/`.

## v0.2.2 — Phase 5b: Caiman MRAP swap

### Added

- **Caiman MRAP 6x6** (`assets/vehicles/caiman`, merged from `6aef5b5`): the active 3-star SWAT
  response vehicle, converted from the CGTrader free model by `soukousya` under the CGTrader
  Royalty Free License (no AI). 47,719 triangles in 8 LOD0 draws, a 4,233-triangle/1-draw LOD1 and
  the authored 6.651 × 2.402 × 2.510 m collision proxy; license text and attribution ship in
  `assets/vehicles/caiman/LICENSE.md`.
- **Six-wheel rigs**: `vehicle_glb.rs` now handles `wheel_fl|fr|ml|mr|rl|rr`, with only the front
  axle steering, and keeps the `*_spin` children, LOD0/LOD1 and collision scenes generic over 4 or
  6 wheels (the loader tests cover all three vehicles). When a GLB bakes its lenses into one merged
  primitive the lamp slots are derived from the body bounds, so the light bar still drives local
  lights.

### Changed

- 1–2 stars still send the patrol car with two `police` officers; 3+ stars now send the Caiman with
  four `police_tactical` officers and use its real collision box as cover. The **Bearcat is retired
  to fallback**: it answers only when the Caiman GLB cannot be loaded, keeping the 3-star response
  alive on asset-less builds.
- `--gta-police-demo` accepts `patrol | caiman | bearcat`; the demo pins the vehicle so the
  fallback path stays capturable.
- Vehicle licensing record: the Caiman is CGTrader Royalty Free (no AI) with `soukousya`
  attribution; the Bearcat entry is marked retired/fallback and still holds the pending
  license/attribution release gate alongside the patrol car.

## v0.2.2 — Phase 5: police response integration + route cleanup

### Added

- **Node-aware vehicle loader** (`crates/GTCSA/src/vehicle_glb.rs`): parses the GLB
  node tree instead of flattening it, keeping the `wheel_fl|fr|rl|rr` (and later `ml|mr`) steer
  pivots with their
  `*_spin` children, the LOD0/LOD1 scenes and the scene-2 collision proxy. Shared tyre geometry
  uploads once and still draws per wheel; every primitive gets its own model matrix, the lamps are
  read from the authored emissive slots (HDR tint + `LocalLight`) and the frontal `-Z` model axis is
  flipped to the engine's `+Z` forward. `cargo test` asserts the node contract of both GLBs with no
  GPU (4 wheel rigs, 14 draws per LOD, LOD1 lighter than LOD0, collision box, lamp slots).
- **Police response fleet** (`crates/GTCSA/src/police_response.rs`): 1–2 stars dispatch a patrol car
  with two `police` officers, 3+ stars the 6x6 **Caiman MRAP** with four `police_tactical` officers
  (the Bearcat answers only when the Caiman GLB is missing). The unit
  plans an A* route over the authored lane graph from the nearest `POLICE_RESPONSE_ENTRIES` point,
  drives it with the same pure-pursuit controller as the armoured van (wheels roll and steer, light
  bar alternates red/blue), stops 14 m out, dismounts the crew and leaves the hull as a static
  cover collider. A unit that cannot route keeps the existing infantry response as the fallback.
- **Road-network fix**: the Des Voeux east-switch junction edges (eastbound ↔ westbound at x = -39/-42)
  let the cash route double back inside the junction box. The van route drops from 235.9 m to
  64.8 m and route validation from 19 warnings to 0; the parked-tram links are pruned from the
  drivable graph and reported instead of being driven through.
- `--gta-police-demo patrol|caiman|bearcat` capture harness (parks the unit at the Des Voeux market
  beat with the crew deployed).

### Changed

- The `gltf` dependency enables `KHR_materials_emissive_strength` so the vehicle lamp slots keep the
  authored HDR strengths.
- `MISSING_SEGMENTS` documents the remaining map gaps (Central planter bypass, Des Voeux west bypass
  behind the parked tram).

### Verified

- `cargo test --workspace`: 186 GTCSA + 39 engine tests green; debug and release builds.
- Lavapipe captures: patrol car + officers, Caiman + tactical crew, the van on the cleaned route,
  and the default HK map after the engine-test map deletion (`v0.2.2-shots/`, gitignored).

## v0.2.2 — Phase 3: resolution-scaled HUD and scalable UI font

### Added

- **`UiLayout`** (`crates/engine_render/src/hud.rs`): every HUD and menu panel is authored in a
  1920×1080 reference space and placed on one of nine anchors (top-left, top-centre, top-right,
  centre-left, centre, centre-right, bottom-left, bottom-centre, bottom-right) inside a 16-unit
  safe area. The UI factor is `clamp(min(logical_w / 1920, logical_h / 1080), 0.6, 2.0)` where
  `logical = physical / DPI`, and geometry reaches the GPU as `units * scale * dpi`; 4K at 200%
  therefore resolves to 1920×1080 logical and scales 1.0 instead of 2.0. Rectangles are snapped to
  whole physical pixels and the 5×7-bitmap-era text sizes are preserved via a 10 px em per text
  unit, with a 9 px physical minimum.
- **`--ui-scale auto|0.75|1.0|1.25|1.5`** plus a `UI SCALE` row in the splash Settings page and
  the Esc pause overlay; `auto` is the resolution-derived factor, and the existing `--quality` /
  `--fps-cap` flags are unchanged.
- **Scalable UI font** (`crates/engine_render/src/text.rs`): Sansation Regular (SIL OFL 1.1,
  `assets/fonts/sansation/`) replaces the 5×7 bitmap glyph path for every Latin UI string, with
  per-codepoint fallback to the platform CJK font — STHeiti / Heiti SC (then PingFang) on macOS,
  Microsoft YaHei (then SimHei / SimSun) on Windows, Noto Sans CJK (then WenQuanYi / AR PL) on
  Linux, or `GTCSA_CJK_FONT`. No proprietary CJK font is bundled. Uncovered codepoints are
  reported once on stderr and drawn as `?`, never as a silent tofu box.
- **On-demand R8 glyph atlas** (2048×1024, 2 MiB) with shelf packing, 256-byte-aligned row
  uploads, nearest sampling and pixel-snapped quads; `--font-diag` draws a Latin + CJK sample
  (`GTCSA 香港 中环 撤离`) and reports faces, fallback state, atlas occupancy and missing glyphs.
- **Capture harness flags**: `--screenshot-size WxH` (physical render size), `--ui-dpi <n>`
  (simulates a compositor DPI factor) and `--menu-screen main|settings|modes|pause|lobby|journal`
  so automated captures cover every menu page and modal. `[capture-stats]` now reports
  `hud_verts` and `font_missing`.

### Changed

- HUD and menu geometry, text, margins, bars, markers, prompts and the compact HP/armor panels all
  scale from the reference layout; the centred top bar keeps its reference width on ultrawide
  (3440×1440) instead of stretching, and the buy menu lifts above the body-part panel on HiDPI
  windows with a short design space.
- The HUD text path costs 6 vertices per glyph instead of up to 210 for the 5×7 bitmap, so the
  documented **65,536-vertex** pool is restored from the interim 131,072 while the peak measured
  frame (Fixer journal at 4K) uses 6,060 vertices. The vertex is now 32 bytes (position + atlas UV
  + colour).
- Layout tests cover 1280×720, 1920×1080, 2560×1440, 3440×1440 and 3840×2160 at DPI 1.0/1.5/2.0:
  no main-panel overlaps, no safe-area clipping, every rect pixel-snapped and every scale in
  bounds.

### Fixed (merge follow-ups)

- The rewritten mode-select page described only two single-player modes, so the third row
  (`GTA: OPEN CITY`) indexed past the description list and panicked on `--menu-screen modes`. The
  list now covers all three modes, the rule panel grows with the row count instead of a fixed two
  rows, and the GTA row gets its own open-city summary lines.

### Verified (merged on top of the Caiman/icon branches)

- `cargo test --workspace`: 196 GTCSA + 24 engine_render + 4/15/9 engine tests green; debug and
  release builds; `cargo fmt --all --check` clean; `tools/validate_icons.py` (102 checks) still
  passes with the icon runtime hook in the same `resumed()` path.
- Lavapipe captures (`v0.2.2-shots/`, gitignored): 1080p open-city HUD with the **Caiman MRAP** and
  its four tactical officers (`CAIMAN MRAP RESPONDING`, `hud_verts=3000/65536`, `font_missing=0`),
  1080p patrol car, 4K splash, 4K Fixer journal (`hud_verts=6060/65536`) and the `--font-diag`
  Latin + CJK sample (`GTCSA 香港 中环 撤离`, CJK fallback `NotoSansCJK-Regular.ttc`).
- Remaining panel tuning: at logical scales below ~0.75 (e.g. a compositor-clamped 1364×934
  window) the 38-unit open-city top bar leaves the second stats row flush with its bottom edge;
  1080p and above keep a clean margin.

## v0.2.2 — Phase 1: live quality presets

### Added

- **`QualityPreset` / `QualitySettings`** (`crates/engine_render/src/quality.rs`): data-driven
  `PERFORMANCE` / `STANDARD` / `ULTRA` table covering render scale, CSM cascades/resolution/PCF,
  half-res GTAO, contact shadows, Dual-Kawase bloom mips/scatter, froxel volumetric steps and
  local-light shafts, precipitation particle share, debris budget, FXAA and RCAS. `STANDARD` is
  the default; values are clamped before reaching the GPU.
- **Live hot-swap**: `Renderer::apply_quality` reconfigures `ShadowCascadeSystem`, `PostSystem`,
  `VolumetricSystem` and `WeatherSystem` in place (no restart), recreating only targets whose
  shape changed and rebuilding the affected bind groups.
- **Menus**: quality row in the pre-game splash Settings page and a new Esc pause overlay;
  `F4` cycles presets in-game (the multiplayer lobby keeps its existing `F4` room-mode binding).
- **`--quality performance|standard|ultra`** CLI override for automated captures.
- Unit tests for preset mapping, clamping and the hot-swap change plan; `--stats` now reports the
  active quality label alongside frame time and draw counts.

### Changed

- Engine version bumped to `0.2.2`; render targets can run below swapchain resolution and are
  bilinearly/RCAS upscaled by the grade pass.
- Debris budget is now a runtime value (`DestructionSystem::set_debris_cap`) capped at 220 chunks.

## v0.2.2 — Phase 5: police fleet vehicle assets

Vehicle asset pass for the police fleet. Assets and tooling only; no gameplay code changed.

### Added

- **`assets/vehicles/police_car/police_car.glb`** — 4-door patrol sedan (23,545 tris, 14 draw
  calls, LOD1 at 7,298 tris) converted from the team's `Police Car 8.obj`. Metres, engine
  forward (-Z), origin on the ground under the vehicle centre, black body with white door
  livery, authored blue/red roof light bar, emissive headlight/taillight slots and a chrome
  push bar.
- **`assets/vehicles/bearcat/bearcat.glb`** — armoured tactical truck (90,580 tris, 14 draw
  calls, LOD1 at 17,851 tris) converted from `swat.obj`, the OBJ export of the uploaded
  `swat.fbx`. Matte black armour, roof riot light bar, emissive head/taillight and beacon
  slots, chrome push bumper.
- **Wheel rig**: each vehicle exposes `wheel_fl|fr|rl|rr` steer pivots (rotate +Y) with a
  `*_spin` child (rotate +X) so the gameplay layer can steer and roll the tyres; tyre meshes
  are authored around the hub and shared between axles.
- **Collision proxies**: one axis-aligned box per vehicle in scene 2, with the half extents
  also recorded in the manifest for direct physics use.
- **`tools/build_vehicles.py`** — repeatable pure-Python converter (OBJ read, unit/orientation
  normalisation, winding repair, crease normals, palette atlas, GLB writer, LOD1, collision
  proxy, CPU previews, structural check). **`tools/fbx_probe.py`** reads binary FBX 7.x scenes
  so the source choice can be justified with numbers.
- **`assets/vehicles/vehicles_manifest.json`** — geometry, draw-call, dimension, provenance and
  license status per vehicle, plus the FBX-vs-OBJ comparison.

### Changed

- `tools/validate_glb.py` no longer requires a UV set on materialless primitives, so it can
  check the vehicle collision proxies.

### Notes

- Both vehicle sources are team-supplied free models under a CC license; the exact license
  variant and attribution file are still pending. They are recorded as usable in local and
  integration builds, with a public-release gate that the license text + attribution must be
  added before a public build or release asset ships (see `assets/ASSETS_LICENSES.md`).
- No GPU, Vulkan ICD, Xvfb or Rust toolchain was available in the conversion environment, so
  validation is the Khronos glTF Validator 2.0 plus CPU structural checks and CPU renders of
  the committed GLBs; no in-engine capture was produced.

## v0.2.2 — Phase 5: police officer rigs

Character-art drop on top of `15a92cd` (v0.2.1). Assets, tooling, docs and the
character contract test only; no gameplay code changed.

### Added

- **Police officer rigs** — `assets/characters/police/police.glb` (patrol officer:
  navy short-sleeve uniform shirt, dark navy trousers, peaked cap with a gold cap
  badge, shoulder patches, duty belt with pouches/radio/grip-up holstered sidearm,
  black boots) and `assets/characters/police_tactical/police_tactical.glb`
  (tactical variant: black BDU, plate carrier with mag pouches, ballistic helmet).
  Both use the existing CS3 17-bone AnimGraph rig: 1 mesh / 1 primitive /
  1 material (1 draw call), 1.80 m tall, feet on y=0, bind pose, 256×256 palette
  PBR (albedo sRGB + ORM `R=AO G=roughness B=metallic`).
- **`tools/gen_police_character.py`** — procedural geometry, palette painting and
  GLB writer for both rigs, with built-in contract assertions and CPU preview views.
- **`assets/characters/character_manifest.json`** with per-asset mesh, triangle,
  texture and licence data.
- **Contract test** `police_rigs_match_cs3_17_bone_contract` in
  `crates/GTCSA/src/character_rig.rs`; `tools/validate_glb.py` now also
  cross-checks `character_manifest.json`.

### Notes

- Both GLBs pass Khronos glTF Validator 2.0 (0 errors, 0 warnings) and
  `tools/validate_glb.py`.
- The two characters are not selectable in the lobby yet (that needs a
  `CharacterChoice` gameplay change); no in-engine GPU frame was captured in the
  asset environment, so previews are CPU orthographic renders.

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
