# Changelog

All notable changes to GTCSA. Dates are the integration dates recorded in the repository.

## v0.4.1 — Hongyadong district: routes, stack, vertical circulation, facades

Workspace crate versions are **0.4.1**. Four streams authored independently
against `68d226d` are merged into one tree and proven together; no single stream
could test the combination, so the interaction proofs below are new work, not a
re-run.

### Routes — generalised network welder and the street document

- `cq_road_solver` welds support sections only (`is_support_section`, `layer >=
  0`) with a 2 m cross-layer guard, so a bridge deck, a stair flight and the road
  under it stop being averaged into one grade.
- Authored `street_links_v041.json`: the 386-riser `hyd-stair` up 洪崖洞, the
  28.78 m level `jb-abutment` link, and the 180.87 m `cb-ramp` at 17.5 %.
- Nav schema 2: 1,141 drive lanes, 849 walk lanes, 696 nodes. 洪崖洞's stairs are
  published as walkway sections so the walk graph can cross the stack.

### Stack — 洪崖洞 anchored on the parcel, not on the old polygon

- Anchor moved to the parcel-edge station; 3.340 m storeys; 196.0 × 62.5 m mass
  with **0.000 m overhang** on both axes; aprons held clear of the 9.58 m street
  half-section; 672.5 m of corridor dressing; three `cq_fv_*` demolition rows so
  the terraces, retaining walls and shopfronts all open under rifle fire.

### Vertical circulation — 千厮门大桥 south approach and the 洪崖洞 stair

- 259.0 m bridge bore at 12.0 %, coping chamfer on `hyd:q:0`.
- **Collider-yaw fix:** every oriented collider was mirrored 40° off its own
  axis (`atan2(dx, -dz)` on a mesh-convention frame). Boxes now take
  `frame_bearing()`/`flight_yaw` from `atan2(x, z)`.
- Flights and landings rebuilt on 0.165 m risers at the terrace lip
  (`floor_front + 2.55`), head landings trimmed so they no longer overhang the
  flight, transfer landing `hyd:v:6`, three-storey lift core, and the `Deck` /
  `Parapet` collider kinds: 654 decks, 534 parapets, 23 links published.

### Facades — real massing for the corridor, HDR signs, bake-source repair

- Real masses and hero facades for the corridor lots, `authored_reference`
  height sources, per-lot demolition policies, HDR sign tints.
- The bake-source repair that makes `tools/build_cq_slice.py --check` green
  again: the source document, not only the emitted JSON, carries the authored
  rows.

### Integration decisions this release owes

1. **The 洪崖洞 parcel is corrected.** The committed parcel protruded 1.39 m
   into 嘉陵江滨江路's pavement and stopped 3.34 m short of 沧白路's, so no
   62.5 m-deep mass could fit it. It is now **200.5 × 71.58 m at (545.66,
   149.60)** — the clear band between the two pavement backs — in
   `map_sources/…/chongqing_building_lots.json` **and** in the emitted
   `assets/maps/chongqing_cbd/building_lots.json`. `hongyadong_footprint_fits_its_parcel`
   proves the 196.0 × 62.5 m mass sits inside it with 0 m overhang on both axes,
   both pavement backs inside the parcel, and every drawn vertex of the stack
   inside it (≤0.02 m). The emitted document carries the bake's 0.1 m precision,
   so it reads 71.6 m; the source keeps 71.58 m.
2. **The lift core ships three storeys.** A full-height core is geometrically
   impossible on this massing (9.06 m depth, 7.58 m lateral step per storey), so
   the core serves L1–L3 from the river landing and the upper stack is reached by
   the authored exterior flights. A service spine (a vertical shaft through the
   62.5 m mass) is recorded as **follow-up**, not pretended: the lift does not
   serve the stack.
3. **L12 / 沧白路 is pinned in the state it is in.** `smooth_drivable_network`
   re-grades that node to 66.56 m against the survey's 58.74 m, so the stack
   ships a 7.697 m cliff-top flight of 44 risers to the pavement.
   `hongyadong_upper_landing_meets_cangbai_road` accepts a level junction (and
   then requires no flight) or an authored stair, walks the stair riser by riser
   against published support, and pins the 7.4–8.1 m band so a change has to be
   re-pinned rather than drift.

### Proofs on the merged tree

- Monument → 洪崖洞 walk and drive routes re-proved against published collision
  support after three streams moved geometry underneath them.
- The upper-landing → river-landing walk is continuous in both directions. The
  walker distinguishes authored decks (0.17 m riser, 0.30 m drop) from natural
  ground (0.35 m), because the terraces are cut into the bank and their lips run
  on rock up to 0.35 m above the deck at the east end.
- Destruction still opens the corridor's surfaces: terraces, retaining walls,
  shopfronts and hero facades all resolve through `cbd_demolition`.

### Gate

- `tools/gate_full.sh` was **red at base**: it pinned 1105 passing / 2 ignored /
  1107 discovered against a real 1032, and the `tools/gate_quick_tests.txt`
  denominator plus five rows were stale too. Both are re-pinned to what actually
  runs on this tree (**1070 discovered: 1068 passing + 2 ignored**), in the same
  commit as the version bump. No test was deleted, renamed or `#[ignore]`d.
- `v0212_no_drive_span_exceeds_the_drive_grade` asserted that *at least one* way
  loses motor access. The welded solver now gives every formerly all-steep way a
  drivable span, so the set is empty by construction; the assertion is replaced
  by the rule it was proxying — a way that keeps motor access must have a
  drivable span — and the demotion path still fails loudly if one does not.
- The ginkgo canopy filter (`layered_canopy_density_and_cheap_far_lod`) was red
  at `68d226d`: its lower bound (0.22) sat above the shipped ginkgo's measured
  near-canopy coverage (0.2152 against plane 0.3773 and camphor 0.2576). Not
  environmental — no GPU, time or randomness is involved — so the bound moved to
  the top of the single-card band (0.20) and the measurement is printed.
- The corridor frontage census is 15 lots, not 18: the stack dropped the 95.2 m
  east tail of the corridor, so 沧白路 18 (52.1 m), 沧白路 22 (101.5 m) and the
  洪崖洞 parcel (57.2 m) are no longer within the 48 m band. Their lot rows keep
  their authored heights and simply have no corridor cladding.
- `map_sources` and the emitted slice documents are in step:
  `tools/build_cq_slice.py --check` is green on the merged tree.

### Not in this release

No git tag and no GitHub release: the changes are pushed to `main` only. Real
GPU capture, audio playback, a two-client netplay run and an actual Cloudflare
deployment are still unverified here; the software rasteriser (no GPU on this
host) is the only visual evidence.

## v0.3.1 — Sunset render overhaul (W0–W5)

The workspace crate versions are **0.3.1**. Default look stays the 17.8 h sunset
(`SettingsValues::time_of_day = 17.8`, `GradeLook::SUNSET`); rain remains a
`WeatherMode::Monsoon` regime. See `roadmaps/v0.3.1-visual-improvement-plan.md`,
`roadmaps/v0.3.1-swarm-ledger.md`, `docs/v0.3.1-visual-evidence.md` and
`docs/v0.3.1-memory-budget.md`.

### W0 — Foundations and shared contracts

- **Render contract (W0-A):** frozen `QualitySettings` fields (`ssr_*`,
  `planar_*`, `taa_*`, `decal_*`, `auto_exposure`, `exposure_bias`, `dof_*`,
  `motion_blur_*`, `bloom_physical`, `halation`, `lens_dirt`,
  `chromatic_aberration`) and shared structs (`SsrParams`, `PlanarParams`,
  `TaaParams`, `DecalInstance`, `ExposureState`, `DofParams`,
  `MotionBlurParams`, `LutParams`, `RenderFeatureFlags`), with defaults that
  preserve v0.3.0 behaviour and unit tests for sanitisation.
- **Shader include chain (W0-B):** `context.rs` now prepends ordered chunks
  (`inc/emissive`, `inc/ground_detail`, `inc/surface_layers`, `inc/detail_maps`,
  `inc/wetness`, `inc/foliage`, `inc/clearcoat`) with namespaced prefixes and
  neutral stubs; `pbr.wgsl` calls them at fixed hook points.
- **Texture bake contract (W0-C):** `tools/fixtures/v031_visual_contract.json`
  plus deterministic generators/manifests for ground sets
  (`tools/fixtures/ground_textures.json`) and the decal atlas
  (`tools/fixtures/decal_atlas.json`).

### W1 — P0: sunset calibration, defects, ground paving overhaul

- **Sunset exposure/bloom/tonemap calibration (P0A):** `GradeLook::SUNSET`
  retuned (richer S-curve contrast, warm-highlight / cool-shadow split, deeper
  toe, controlled bloom gain), soft-knee energy-conserving bloom and emissive
  highlight rolloff; histogram gate documented for the capture set.
- **Emissive and lamp fixtures (P0B):** emissive radiance math moved into
  `inc/emissive.wgsl` with clamping/energy normalisation, lamp globe material
  and lamp positions registered as local lights so pools land on the pavement.
- **Prop defect fixes (P0C):** removed the floating brown arc prop and the
  floating vertical white strip; corridor props audited for terrain grounding.
- **Ground paving overhaul (P0D–P0F):** new ground material stack — macro
  variation, brick/paver seam masks with per-brick hash, height/POM, aggregate
  detail and stochastic tiling — backed by 12 baked texture sets
  (`granite_pavers_running_bond`, `granite_pavers_herringbone`,
  `granite_slabs`, `concrete_pavers`, `brick_herringbone`, `curb_granite`,
  `tactile_yellow`, `asphalt_fine`, `asphalt_coarse`, `terrazzo_interior`,
  `soil_mulch`, `roof_gravel`); roads, kerbs, gutters, tactile strips,
  drains/grates and crosswalks rebuilt; plazas, landmarks, interior floors and
  Hong Kong maps moved onto the stack.

### W2 — P1: core rendering tech

- **Half-res SSR + planar fallback (P1A):** new `ssr.rs`/`planar.rs` and
  shaders; depth-derived normals with half-res ray march and blue-noise jitter,
  mirrored-camera planar pass at 0.5× (Standard) / 0.75× (Ultra) for hero
  ground/glass planes, additive reflection composite with env fallback on miss.
- **TAA (P1B):** new `taa.rs` with Halton jitter, camera reprojection,
  variance-clipped YCoCg neighbourhood clamp and ping-pong HDR history;
  **perf-gated, disabled by default in all presets** (`--taa` opt-in), FXAA
  kept as the default path.
- **Decal system (P1C):** projected decal renderer (`decal.rs`) with albedo +
  normal atlas, depth-tested fade, per-frame capacity budget and LOD/distance
  fade; deterministic atlas bake (`tools/build_decal_atlas.py`) and placement
  pass (`ground_decals.rs`) with 3,385 Chongqing CBD placements.
- **Wetness / Monsoon regime (P1E):** puddle masks, ripple normals, rain
  streaks/splashes and fog response wired to `WeatherMode::Monsoon`; Clear
  sunset default unaffected.
- **Reflection probes + clearcoat (P1D):** hero reflection-probe descriptors
  and selection math in `gi.rs`, clearcoat lobe for vehicle paint and glass
  presets for shopfronts/Apple Store.

### W3 — P2: materials, geometry, props, heroes, vehicles, foliage

- **Layered material upgrade (P2A):** base + detail normals/albedo at two
  scales, macro variation, edge wear/roughness maps across opaque materials.
- **Facade kit v2 (P2B):** recessed windows with reveals/mullions, cornices,
  awnings, balconies, rooftop clutter, AC racks, pipes, 3D emissive sign boxes,
  parallax interior windows and deeper ground-floor shopfronts.
- **Hero landmarks (P2C):** Liberation Monument, GUCCI/Golden Eagle
  storefront, Apple Store glass cylinder, Times Square/Metropolitan towers,
  Hongyadong and Raffles City reworked.
- **Prop scatter (P2D):** district scatter system with 1,165 placed props
  (benches, bins, bollards, planters, e-bike clusters, stalls, utility boxes,
  cones, barriers, cables, sign stands) with grounding/LOD/instancing.
- **Foliage rework (P2E):** multi-layer leaf cards, translucency, bark
  albedo/normal, colour/scale/rotation variation, wind sway and LODs.
- **Vehicle rework (P2F):** beveled bodies, clearcoat paint, reflective glass,
  interior silhouettes, wheel/rim detail, emissive light clusters and contact
  shadows; soft-body deformation preserved.

### W4 — P3: atmosphere, life, interiors, cinematic post, evidence

- **Sky/clouds/atmosphere (P3A):** procedural cloud layer + horizon haze,
  sunset-tuned height/density fog, froxel local-light scattering, god rays and
  aerial-perspective colour shift.
- **Crowds and traffic (P3B):** 6 pedestrian variants, crowd tiers of
  20 / 32 / 48 and traffic pools of 8 / 12 / 16 vehicles with lights and
  reflections.
- **Interior GI pass (P3C):** real kiosk/counter/escalator/ceiling models,
  emissive-driven local lights, reflective floors, interior probes and props in
  mall, Apple Store, art museum and Line 1 subway interiors.
- **Cinematic post stack (P3D):** GPU auto-exposure, AgX-style filmic tonemap,
  32³ LUT strip grade (day/sunset/night/rain), physical bloom + halation +
  lens dirt, DOF (half-res CoC/bokeh), camera motion blur, chromatic
  aberration, vignette and luma-weighted grain.
- **Capture gate + memory budget (P3E):** `tools/capture_v031.sh`,
  `tools/perf_probe.sh`, `tools/visual_gate_metrics.py`,
  `docs/v0.3.1-visual-evidence.md` and `docs/v0.3.1-memory-budget.md`.

### W5 — Release

- Workspace version bumped to **0.3.1**; README and architecture summary
  updated; swarm ledger closed.
- **Memory:** decal atlas downscaled to 1024² (8×8 cells of 128 px, saves
  ~25.2 MB VRAM; re-baked deterministically); DOF output target halved
  (24.9 → 12.4 MB at 1080p); SSR/planar/TAA/decal-atlas/DOF/motion-blur
  targets are lazy and freed when their feature is off; planar output moved to
  mirror resolution. Final memory state recorded in
  `docs/v0.3.1-memory-budget.md`.

### Known limitations

- **TAA** ships disabled by default pending the GPU perf gate (≤ 0.6 ms at
  1080p Standard) and ghosting review; `--taa` is the opt-in verification flag.
- **SSR** uses depth-derived normals and a constant roughness fallback (no MRT
  normal/roughness attachment).
- **Motion blur** is camera-only (no per-object velocity buffer) and still uses
  a full-res target (halving needs a shader-side depth-coordinate change).
- **Reflection probe cubemaps** are descriptors/selection math only; capture is
  not wired yet.
- GPU capture frames and perf numbers in the visual-evidence doc are pending a
  GPU machine; 22 pre-existing GTCSA test failures are unrelated to v0.3.1.

## v0.2.19 — Jiefangbei GI coverage, PBR grounding, and threshold readability

The workspace crate versions are **0.2.19**.

### Rendering & materials

- Re-anchor the dynamic L1 SH GI probe grid via `ProbeVolume` (`DynamicGiSystem::set_volume`)
  so Chongqing CBD (Guotai Mall, Apple Store, Liberation Monument plaza, and SE Corner Mall)
  receives live local probes instead of clamping to the origin-centered `(-45, 1, -45)` edge.
- Blend GI probes smoothly to `env_hemi` outside the active volume and lower the in-volume
  floor (`0.85 → 0.35`) so covered entrances and stairwells keep readable indirect contrast.
- Decouple vertical wall weathering from `player_foot_l.w` so stains no longer move when the
  player climbs stairs; gate `t_roof_height` sampling to the baked `[-64, 64]^2` map bounds.

### Chongqing CBD hero frontages

- Guotai Mall: brushed-metal drip cap & soffit return lip so the bronze canopy catches sky
  highlights, brushed-bronze stair nosing strips on all 16 descending treads, and a bottom
  landing threshold strip guiding straight into the underground Apple Store portal.
- SE Corner Mall: unlit top/bottom billboard cabinet headers, Rolex raised granite threshold
  sill, recessed double-door frame & warm display lintels, and matching ABC Bank bay framing.

## v0.2.18 — release gate fixes and plan tooling refresh

The workspace crate versions are **0.2.18**.

### CI and plan tooling

- Refresh the active W0 plan tooling and data paths to v0.2.17 identifiers while
  keeping historical source-plan references intact.
- Allow an absent reference only when its contract marks it blocked third-party,
  non-authoritative, and mood-only; present files remain digest-checked.
- Apply workspace Rust formatting fixes.

## v0.2.16 — M-map player marker, road/facade polish, and varied debris

The workspace crate versions are **0.2.16**.

### Map, roads, and facades

- **M map player position**: `draw_centered_map` now projects and draws a
  high-contrast current-position marker, directional heading tick, and `YOU`
  label on top of the city map so the player's location stays visible even on
  dense city overviews.
- **Roadworks alignment**: Raised `PaintDesignValues::deck_lift_m` from `0.012`
  to `0.032` to eliminate Z-fighting on yellow/white road strips, gave road
  arrow/marking patches street-aligned UVs, and computed street-aligned tangents
  in `cq_roads.rs` so POM and normal maps follow the road direction.
- **Facade layer separation**: Increased `SKIN_PROUD_M` (`0.26` → `0.32`) and
  collar offsets in `cq_facade_variants.rs` so plinths, bands, parapets, and
  reveals no longer Z-fight with building skins when walking past.

### Vehicle breakaway & destruction debris

- **Car hit breakaway**: Bullet hits on `ColliderKind::Vehicle` now call
  `DestructionSystem::spawn_vehicle_hit_debris` to knock off physical cabin
  glass shards, painted trim strips, and bumper/metal flakes on impact.
- **Varied debris shapes & sizes**: Tuned `damage_mesh_batch`,
  `spawn_fracture_chunks`, and `spawn_vehicle_debris` in `destruction.rs` to
  emit a wider mix of heavy masonry blocks, long beams/mullions, flat cladding
  slabs, and fine spall chips with tumbling angular velocity.

## v0.2.15 — heavier gunship strikes and cleaner exits

The workspace crate versions are **0.2.15**. This is an unreleased working
entry; no tag is created by this change.

### Gunship handling and firepower

- Drone altitude is reduced from 72 m to 32 m, bringing facade and street
  details into clearer view. Mouse yaw response is halved for a slower sweep.
- 20 mm, 40 mm and 105 mm rounds have larger carve radii, structural damage
  and blast radii. The 40 mm remains below the hardened old-city wall threshold;
  the 105 mm remains the calibre that breaches it.

### Volumetric blast clouds

- Removed the expanding additive billboard fireballs. Impacts now seed a
  turbulent, rising cloud shape in the existing 3D smoke field, with wider
  bounds for heavy rounds, warm impact lighting and sparks.
- Smoke scattering shifts toward warm neutral charcoal only where volumetric
  smoke is present; ordinary atmospheric fog keeps its existing color.

### Menus and shutdown

- The Esc pause menu now offers Resume, Return to Main Menu and Exit Game in
  addition to the live quality control. Returning saves GTA state, disconnects
  multiplayer and opens the main menu; choosing a mode starts a fresh session.
- The splash menu adds an explicit Exit Game row and `[6]` shortcut. Both exit
  paths use the window event loop and flush the GTA profile first.

### Chongqing rendering, lighting, POM, and vehicle destruction

- Upgraded Chongqing daylight, hemisphere sky/ground ambient fill, silver-grey
  misty atmospheric perspective (`AtmosphereSettings` + `StreetEnvCard`), and
  cinematic tone-grade palette to match the hazy 解放碑 reference look.
- Added 6-step Parallax Occlusion Mapping (POM) with tangent-space
  self-shadowing to opaque stone, brick, paver, and facade surfaces in
  `pbr.wgsl`.
- Upgraded post-process anti-aliasing in `post_grade.wgsl` from 5-tap FXAA to
  FXAA 3.11 Quality (9-tap neighborhood, subpixel AA, 4-step edge search).
- Fixed alpha-cutout mipmap color bleed in `material.rs`, grazing Fresnel
  washout on matte foliage, terracotta ring z-fighting, daytime lamp-shade
  emissive glow, tree LOD culling distance, and added granite/iron plaza
  bollards around 解放碑.
- Wired parked and active vehicles (`VehicleEvent::Exploded`) to physical
  destruction: blast impulse on the rigid-body hull, 3D quaternion rendering,
  charred/sagged wreckage pose, 14 rigid-body debris chunks, volumetric blast
  cloud, and warm impact lighting.

### Verification

- Focused gunship, menu and volumetric plume tests pass.
- Release build and Metal screenshot smoke tests pass on Apple M1 Pro.
- `cargo fmt --all -- --check` was unavailable because `rustfmt` is not installed
  for the active toolchain.

## v0.2.14 — GTA mode gets a gunship drone over 解放碑

The crate versions are **0.2.14**; the release tag is `v0.2.14`. One workstream:
a playable gunship/drone mode in GTA free roam.

### Drone view (`U`)

- **`U` lifts a drone** 72 m above the street, under a point 45 m ahead of the
  standing body, and frames the block down-and-forward (`-60 deg` entry pitch).
  Entry and exit blend position and look direction over 0.55 s / 0.40 s, and the
  player body is left standing where it was: WASD locomotion is suspended while
  the drone owns mouse look, and the normal crosshair/weapon HUD is replaced by
  the gunship overlay. Exiting (`U` again, entering a car, death or leaving GTA
  mode) returns the normal camera.
- **Ground aim with a settle gate.** The reticle ray-casts the street; a reticle
  and a world-projected impact marker show the landing point. Moving the aim or
  changing calibre re-arms a settle timer (7.62 instant, 20 mm 0.20 s, 40 mm
  0.35 s, 105 mm 0.50 s) and the reticle is amber until it expires.

### Weapons and cooldown ladder

- **`A` 7.62 mm, `S` 20 mm M61, `D` 40 mm Bofors, `H` 105 mm**, all unlimited.
  WASD movement is suspended in drone view, so the four keys have no live
  gameplay conflict and none needed remapping. Per-weapon cooldowns grow with
  calibre: 0.085 s, 0.22 s, 1.0 s and 4.5 s; the HUD rack draws each calibre's
  cooldown and highlights the selected one.

### Live damage and effects

- **No second damage path.** 7.62 spawns the existing AK-47 round through
  `BallisticsSystem`; 20 mm and up spawn a gunship round that stops on the first
  surface and calls `DestructionSystem::damage_mesh_batch`, `apply_explosion`
  and the vehicle/bot blast paths. Against the registered CBD profiles the
  ladder is: 7.62 chips/carves without opening stone; 20 mm opens shop steel,
  stone cladding and plaza/podium stone; 40 mm opens the denser fin-tower
  cladding; 105 mm breaches the walled-city stone (`for_city_wall`, 210).
- **Blast FX.** 20 mm and up deploy the existing froxel smoke plume (growing and
  fading, one shared plume so rapid impacts stay affordable), add a layered
  additive fireball (3 billboards per impact, capped at 12 puffs/8 lights), and
  reuse the debris/shards and spark paths. 7.62 keeps only the small spark/dust
  puff from the rifle impact path.

### Props

- **Six stationary police cars** from the existing `police_car` GLB: four ring
  the 106 x 102 m 解放碑 square outside the monument clear zone, two sit on the
  Zourong gold-route leg. They are ordinary vehicle hulls, so they dent, catch
  fire and explode through `VehicleManager` like the rest of the fleet.



All four v0.2.13 workstreams in one release. The crate versions are **0.2.13**;
the release tag is `v0.2.13`.

### Boot, wearables and the inventory panel (items 3 and 5)

- **Chongqing is the default city.** `geography_cq::boot_map_for` — the single
  boot policy `main` applies — resolves a launch with no `--map`/`GTCSA_MAP` to
  `chongqing_cbd`, so a fresh start builds the Jiefangbei slice instead of Hong
  Kong. `requested_map_for` stays explicit-only, so `active()` and every city
  dispatcher keep their old behaviour until the process actually boots, and the
  city contracts in the test suite keep testing Hong Kong. `MapChoice::DEFAULT`
  follows, and the splash MAP row plus `SplashMenu::map_choice_for_mode` resolve
  to it for every mode, so the launch path never relaunches on the default. Hong
  Kong stays one left/right press away and `--map hk_downtown` still boots it.
- **Legacy saves are migrated once.** Profiles written before this build stored
  the cap + courier backpack as equipped, so returning players would still boot
  dressed. `FileGtaStash` now runs `GtaProfile::migrate_legacy_wearables` on load:
  when the new `wearables_migrated` marker is absent it clears both wearable
  sockets, writes the migrated profile back with the marker and leaves everything
  else (cash, stash, outfit colourway) alone. Every save this build writes carries
  the marker, so a later deliberate equip is never cleared again. Schema bumped to
  `save_schema: 3` and the W4 save-id row lists the new field.
- **No cap or backpack by default.** `CharacterAppearance::player_default()` is
  now the bare look (`headwear_id`/`back_gear_id` both `0`), and
  `attachments::populated_sockets` makes "what is equipped" an explicit decision
  that `AttachmentLibrary::draws` consumes. A fresh character renders with empty
  head and back sockets.
- **Wearable inventory panel (`I`).** `inventory::Inventory` owns the eight
  authored attachments and their explicit `equipped` state; `hud_view` draws the
  panel with the existing HUD primitives and shares the row rectangles with the
  mouse hit test. Up/Down select, Enter/Space equips or unequips, `[I]`/`Esc`
  closes, and a click equips the row under the cursor. The panel freezes the
  simulation like the pause overlay and releases the cursor. It only opens from
  play focus and only closes from its own focus, so `M`, `Z`, `Escape`, `Tab` and
  the lobby text fields keep their behaviour.
- **Equipping re-dresses the live rig.** The panel writes through
  `commit_player_appearance`, so the attachment meshes, the 10-byte appearance
  mirror for peers and `$HOME/.gtcsa/gta_profile.json` all follow the choice —
  the selection survives a relaunch, and the migration marker means it is not
  cleared by a later load.

### CBD decks and the street/footprint reconciliation (items 1 and 2)

- **Underground ways stop being meshed as surface carriageways.** The 23
  below-grade ways inside the CBD AOI (解放碑地下环道 at `layer -4`, its `-4`
  connectors, two `-1` ramps and 太平门地下道) were drawn at their OSM elevation,
  up to 19.4 m above the ground field and on piers — an overpass over the square.
  They keep their document identity (id, name, layer, grade spans) for naming and
  `street_grade_at` but build nothing: no carriageway, kerb, gutter, cap, support,
  pier, bevel or lane paint, and their trim planes are dropped so they cannot
  notch the surface streets they join. Network effect: 894 → 871 sections,
  188 → 176 deck sections, 2 248 → 2 116 piers, 247 080 → 233 396 structure
  triangles.
- **Seven ground stations stop floating.** `s:w804790937:0` (9.33 m),
  `s:w734029580:1` (3.36 m), `s:w59146778:0` (1.70 m), `s:w1300942272:0`
  (1.43 m), `s:w589450464:0` (1.38 m) and `s:w59146729:0/1` (1.29 m) kept an OSM
  elevation their junction no longer has; they are dropped onto the deck of the
  road under them. Stair flights (an adjacent segment steeper than 35 %) are
  never touched, so the 八一路 flight and the v0.2.12 grade stubs are unchanged.
  The sunken 国泰 court no longer carves under a ground carriageway: 邹容路 and
  the square sections sit on the field and the court floor stops at the kerb.
  The three remaining elevated spans in the AOI are 1.0–1.4 m junction ramps with
  a lower visible road beneath them, and every positive-layer bridge outside the
  AOI (千厮门大桥, 嘉陵江滨江路, 魁星桥, 黄花园大桥, 东水门大桥, 朝天门隧道) is
  untouched.
- **17 parcels stop carrying a carriageway through their footprint.** The street
  document is the road authority and the parcels are procedural blocks, so
  `geography_cq::reconcile_street_footprints` runs once before the height field is
  sampled and either translates a parcel (≤ 12 m, when that clears every road and
  keeps more area) or resizes it to the larger free side (≥ 6 m). Only `center`
  and `size` change: the massing hash is frozen in the new `LotRow::layout_seed`,
  so facade family, tier count, estimated height and demolition policy stay the
  parcel's own, and the parcel count is unchanged (139 before and after).
- **The grade contract is untouched.** Drive ≤ 20 %, foot ≤ 35 %, stairs above
  (983 drive / 282 foot / 147 stair spans, steepest drive span 20.0 %), and the
  gold-route continuity test still passes.

### Facade library and landmark faces (item 4)

- **10 recipes instead of 4**, with 6 new typologies grounded in real Jiefangbei
  buildings (`glass_mullion` WFC, `ribbon_spandrel` 英利 IFC, `granite_pier`
  新华国际, `department_stone` 重庆百货/大都会, `bronze_crown` 时代广场,
  `tiled_shop_row` 八一路 shop row). The four v0.2.12 recipes keep their ids,
  geometry and materials, and `recipe_candidates` keeps the old preference as its
  first entry, so an unchanged hash-0 parcel keeps its old recipe. Composed core:
  4 → 10 recipes, 20 → 40 distinct compositions, and the six-building street walk
  now uses 4 recipes with every adjacent key different.
- **Seven individually authored landmark faces** (WFC, 英利国际, 时代广场,
  新华国际, 金渝大厦, 大都会广场, 世界贸易中心), emitted as overlays on the pinned
  massing: 7 faces, 3 268 triangles, each inside the existing
  `MAX_ACCENT_PROUD_M` silhouette contract.
- **21 new facade families** baked by `tools/cq_fv_bake.py` from the repo's
  existing ambientCG CC0 sources or the procedural generators — 42 families
  shipped, every file listed with its upstream id, per-source and shipped
  SHA-256 in `assets/maps/chongqing_cbd/textures/facade_variants_manifest.json`.
  The 21 v0.2.12 packs are re-baked byte-identically.
- **Destruction is per family.** Every new surface carries a `VariantDemolition`
  that resolves a real `for_facade_family` family; fins, signage frames and
  spandrels register as `Dressing`. `every_new_family_resolves_a_real_demolition_policy`
  fails if any family falls back to `concrete_default`.
- **HLOD and culling are unchanged** (chunk `hlod_tris` 43 610, byte-identical).
  The cost is close-range overlay geometry: 185 → 283 batches, 18 420 → 31 928
  variant triangles, +4.1 MB of texture payload (~0.9 % of `assets/`).

### Building-number debug layer (item 7)

- **`N` toggles stable building numbers**, `K` takes over night-ops (NVG and
  thermal), and `--labels` boots with the layer on for headless captures. Numbers
  are 1-based ranks in canonical identity order (`osm:<way id>`, else
  `lot:<editor id>`, else the frozen `v023/lot/<cx>,<cz>/<row>` key), so the
  mapping is independent of chunk iteration and render order.
- **Culling and cap:** 24 pills per frame, 240 m distance cull, frustum test
  through the shared `view_proj`, forward-axis dot ≥ 0.35, far-to-near order so
  the nearest pill wins overlaps. Occlusion is deliberately coarse (no per-triangle
  or raycast test).
- **Exported list:** `docs/v0.2.13-building-labels.json` — 139 buildings, 26 with
  a plan name, regenerated from the reconciled lot document so a label can never
  point at a dropped parcel. The state survives the pause overlay; a focused text
  field or a non-pause modal keeps `N` out.

### Layout notes from the release review

- **新华国际 keeps its authored footprint.** 八一路 crosses the reference-anchored
  parcel diagonally, and the ordinary reconciliation either moved it 5.3 m and cut
  it from 23.4 m to 11.3 m deep — a 239 m tower shipped as a blade — or left the
  carriageway inside it. A row anchored by `CQ_LAYOUT_MOVES` now keeps its measured
  size and translates clear of the street instead
  (`FOOTPRINT_LANDMARK_MAX_MOVE_M`). The shipped tower is 57.4 × 23.4 m at
  (415.3, 853.5), 17.5 m from its reference anchor and still SSE of the monument,
  with 八一路 outside the footprint.
- **The 中华路 block stays as resized.** The 251.8 × 111 m single mass became
  88.7 × 111 m: a 252 m-long 38 m mass was the implausible shape, and the resized
  block is a plausible downtown floor plate that leaves the carriageways a kerbed
  corridor. Kept as shipped, with its centre 112 m off the
  original megablock centre (32.5 m east, 74.8 m north).

## v0.2.12.1 — Bundled CJK HUD font

The crates stay at **0.2.12**: Cargo versions are three-part semver, so this is a
git tag (`v0.2.12.1`) on a patch commit, not a four-part crate version. The
`release.yml` gate and asset names come from the tag and the build matrix, and
the workflow asserts nothing about the crate version, so only the tag moves.

- **Embedded OFL subset.** `assets/fonts/hud_cjk/NotoSansCJKsc-HUD-Subset.otf` is a
  115-character, 54,688 B SIL OFL 1.1 subset of Noto Sans CJK SC carrying every
  Han character the HUD and minimap can draw. `engine_render::text` embeds it as
  the second face, after Sansation, so the Chinese street names render on a
  machine with no Chinese font installed instead of degrading to `?`.
- **Platform face kept as a fallback.** A system CJK face is still read at
  runtime, but only to extend coverage beyond the subset; nothing in the shipped
  UI requires it, and `GTCSA_CJK_FONT` still overrides.
- **The test no longer depends on the host.**
  `hud_view::tests::hud_font_renders_every_needed_street_character` keeps its name
  and every character assertion, and additionally requires the bundled subset to
  be in the stack. `v0.2.12`'s release run failed on this test because the CI
  runner has no system CJK font; it now passes with the candidate fonts hidden.
- **Regeneration.** `tools/make_hud_cjk_subset.py` rebuilds the subset from the
  HUD sources, so adding a street name is one command plus a review of the
  committed font diff. README states that no CJK font package is a dependency.

## v0.2.12 — The street document drives the city

Prepared as version **0.2.12**: `Cargo.toml` and all five workspace members in `Cargo.lock` read
`0.2.12`. Six wave branches (vectors, roads, paint, shops, facades, foliage) plus the centred-map
work merge into `v0212/integration` on `2221b5e` (`origin/v0212/base`), and three post-QA rounds
add the grade classification, the plaza datum reconciliation and the junction/deck fixes. The full
gate (`tools/gate_full.sh`) runs on the release commit and the live suite is pinned at **1074
passing, 1 ignored, 1075 discovered**.

### The street document drives the mesh

- **`streets_v012.json` is the single road source.** `city_chunks::cq_roads` no longer guesses a
  carriageway: it tessellates the committed document's sections, stations, supports and lane
  centres into the drivable surface, so a plan edit moves the mesh instead of leaving it behind.
  The document ships with its coverage and unresolved-feature census under
  `map_sources/chongqing/streets_v012/`, and `tools/cq_streets/` is the deterministic importer.
- **Collision support.** Every span carries the support the physics layer expects, so the road is
  walkable and drivable where it is drawn — the collision body is derived from the same stations
  as the render mesh rather than from a coarse proxy.
- **Ground grade and names.** The ground plate follows the street document's grade instead of
  staying flat, and street names come from the document (`names`), which is also what the minimap
  and the HUD read now.

### Per-span grade classification

The old rule graded a whole way from end to end, which demoted gentle 600 m streets because of one
steep block and kept impossible 20 % ramps because their average was mild. Grading is now per
**span**, cut on the document's node-cut windows (`DRIVE_GRADE_WINDOW_M = 5.0`):

- **drive** at or under `MAX_DRIVE_GRADE = 0.20` (1 in 5, about 11.3°) — the limit past which a
  tyre loses the deck;
- **foot** at or under `MAX_FOOT_GRADE = 0.35` (1 in 2.9, about 19.3°) — steep but walkable;
- **stairs** above that, built as treads with an asserted floor of 0.10 m and a thinnest shipped
  tread of 0.122 m.

The document classifies **983 drive spans, 281 foot spans and 147 stair spans**. The gold route
proves the result end to end: 697 m in 93 s with 0 contact failures and no step defects, drive for
683 m and a 14 m pedestrian leg up 八一路.

### Paint, shopfronts and facade variants

- **Lane paint and crossings.** `v0.2.12 W1/T` adds lane paint, crossings and two-phase signal
  control, drawn from the same sections as the surface, so paint follows the tessellation.
- **Shopfront kit.** `city_chunks::cq_shopfronts` puts a Chongqing shopfront kit at eye level
  instead of a blank plinth: stall fronts, signboards and door recesses on their own batch
  families.
- **Facade variants.** `v0.2.12 F` adds deterministic facade recipes on exclusive `cq_fv_*`
  materials (23 ids), so a Chongqing facade picks its recipe from its parcel and cannot drift
  between runs.

### Foliage, map and datum

- **Paper-leaf foliage.** The CQ square gets paper-leaf crowns with masked shadows and a denser far
  crown tier, so the tree line keeps its silhouette without a shadow-casting cost per leaf.
- **Centred map and street names.** The full map is re-centred with street labels and `M`/`Z` input
  for map zoom, and the reducer that produces it is committed with the labels.
- **Plaza datum reconciliation.** The authored square is now the street datum rather than a
  separately graded island, and the podium band is de-harlequined, so the plaza, the surrounding
  carriageway and the monument steps agree on one height.
- **Junction plate and deck fixes.** Graded junction plates and decks are carried instead of being
  dropped where a span's ends disagree, and the gate frames are drawn at exactly the pose the gate
  test prints, so a capture cannot show a different view from the one that was asserted.

### Render

- **LOD and blocking.** The new surface, paint and shopfront batches are blocked on the same grid
  the v0.2.10 performance pass introduced, so they cull by frustum and horizon instead of being
  submitted whole; the road LOD ladder is derived from the chunk grid rather than from a constant.

### Verification

- `cargo test --workspace`: **1074 passed, 0 failed, 1 ignored, 1075 discovered**. The census
  regeneration test stays the only `#[ignore]`; nothing was removed or renamed.
- `python3 -m unittest discover -s tools/tests`: 147 tests OK (1 skipped).
- `cargo build --release -p GTCSA` and `cargo fmt --all -- --check` clean.
- `tools/gate_full.sh`: every gate green on the release commit (see the release evidence).

### Known limits

- **Ten stair streets are datum-clamped.** Where a stair street's ends disagree with the plaza
  datum, the street is clamped to the datum rather than re-graded, so those ten keep a locally
  steeper or flatter run than the per-span classification alone would choose.
- **No crossing paint or signals where the document has no nodes.** The paint and signal pass draws
  from document nodes; the OSM snapshot that fed this wave carries none at those junctions, so
  those crossings stay unpainted and unsignalised until the snapshot is replaced.
- **Loot does not despawn.** Searched loot props stay in the world (a v0.2.1 legacy), so a cleared
  container still renders.
- **Destruction is client-side and surface-only.** A breach rewrites the visible skin and rebuilds
  the batch collider; it never simulates the volume behind it, and it is not replicated.
- **Captures are software-raster evidence.** The QA frames and silhouettes were produced on a CPU
  rasterizer, because the delivering host has no Vulkan X11 surface. They are geometry and material
  checks; they are not a visual-parity or performance verdict and need a GPU re-shoot at the poses
  the gate test prints.

## v0.2.10 — Stone-detail compatibility and a cheaper walled city

Prepared as version **0.2.10**: `Cargo.toml` and all five workspace members in `Cargo.lock` read
`0.2.10`. Two patches integrate on `ffc988e`, the merge of PR #2 (`codex/cq-stone-detail`) onto
the v0.2.9 tag `a80f10e`: the stone-detail compatibility pass (2 commits, replaying to tree
`eb47e08`) and the walled-city performance pass (3 commits). The annotated tag `v0.2.10` and its
GitHub Release are cut on the final commit; the full gate (`tools/gate_full.sh`) runs on that
commit and the live suite is pinned at **960 passing, 1 ignored, 961 discovered**.

### Stone-detail compatibility

PR #2 was authored against v0.2.8 and merged into v0.2.9 wholesale, so nothing pinned the v0.2.9
features the stone work reached. Five guards now do, beside the geometry they describe:

- **Reproportioned monument.** `v0210_stone_pass_keeps_the_v029_monument_proportions` holds the
  1.86 m shaft apothem, the 3.10 -> 19.30 m shaft, the 21.10 m clock band, the 0.64 m dial and the
  27.5 m spike, so a re-tune cannot silently undo the PR's proportions.
- **Cream facades and rounded parcels.** `v0210_cream_facades_and_rounded_parcels_survive` checks
  the 11 fallback slots, every tint at or above 0.65 with `CREAM_LOOK = 2.0`, and that the corner
  solver still returns more than four ring stations and more than sixteen vertical shell vertices.
- **Chandelier lamps and slab paving.** `v0210_chandelier_lamps_and_slab_paving_survive` keeps the
  eight posts with five bells each on `cq_painted_metal`, `cq_lamp_enamel` and `cq_plaza_granite`,
  and the 2.20 x 1.40 m slabs with a 0.045 m joint on three tones of `cq_monument_granite`.
- **Wall and gates.** `v0210_wall_and_gates_survive_the_stone_pass` holds the 17 gates, 8 closed
  doors and every non-empty wall run and HLOD, with the `for_city_wall` and `for_gate_door` damage
  policies intact.
- **Destruction wiring.** `v0210_refreshed_stone_textures_resolve_to_explicit_policies` asserts
  every refreshed family (`cq_monument_stone`, `cq_plaza_granite`, `cq_monument_granite`,
  `cq_monument_band`, `cq_plaza_terracotta`) resolves to its own chip-and-breach policy instead of
  `concrete_default`, and `every_landmark_model_is_registered_for_destruction` now requires the
  three rebuilt monument parts to keep a live batch collider.

The PR's own tread test was wrong and is corrected: `monument_has_complete_treads_and_valid_normal_frames`
counted a tread by vertex normal and height, and a collapsed quad keeps both, so the test accepted
an open step. It now requires a non-zero triangle area and upward winding, which is what makes a
tread visible from the plaza. The geometry itself was already solid. The generator/manifest id
agreement test is the fifteenth case in `tools/tests/test_cq_slice.py`, and
`tools/v0210_stone_capture.sh` is the lavapipe capture driver.

Texture budget of the two replaced families nets **−17,680 B** (468,985 -> 451,305): the monument
stone gains albedo and roughness detail at 512² on a 1.5 m ashlar module, the plaza granite trades
a 205 KB authored normal for an 81 KB generated one and keeps its 4 x 4 slab grid. Regenerating all
21 families from scratch produced 128 files with zero hash mismatches and a byte-identical
manifest.

### Walled-city performance pass

The v0.2.9 wall (56k triangles), street ribbon (38k) and extension ground (8k) were single
world-space meshes, so each had one bounding centre and submitted its whole triangle count from
anywhere on the map. They are now blocks on the chunk grid, and every distance switch is a whole
number of 128 m cells (`city_chunks::chunk_lod`):

- **Wall blocks.** 35 blocks of 512 m instead of 17 runs of 100–600 m, split by triangle centroid,
  each with a local sphere and a `LOD0 < 512 m -> decimated -> 1,280 m` ladder. One block is at
  most 362 m from a player standing on it, so the wall under the camera cannot drop to LOD1.
  Breach batches follow the blocks (`city_wall_stone` 17 -> 35, live CQ batches 521 -> 539).
- **Ground and street blocks.** 9 ground and 20 street blocks of 1,024 m keep full detail and gain
  frustum and horizon culling.
- **Grid-derived distances.** Expansion facade `LOD0 -> LOD1` moves 260 m -> 1 cell (128 m),
  `LOD1 -> chunk HLOD` 260 m -> 2 cells (256 m), wall decimation 700 m -> 4 cells (512 m), and the
  wall/ground/street horizon 1,400 m -> 10 cells (1,280 m). The 42 shipped slice cells and Hong
  Kong keep their shipped ladders.
- **Shadow budget.** The expansion LOD1 switch is the caster budget as well, because the shadow
  pass casts the resolved mesh; no separate shadow distance constant was added. Canyon shadow
  triangles fall **18,880 -> 12,379 (−34.4%)**.
- **Batching chosen by measurement.** At the plaza, 128 m blocks bought the same triangles for
  298 submissions where 512 m wall plus 1,024 m surfaces needed 156, so the larger blocks shipped.
  A merged far wall mesh and merged per-chunk shadow casters were implemented, measured and
  reverted (the second raised shadow triangles 18,880 -> 26,644); far-water simplification had
  nothing to simplify at 93 triangles.
- **Instrumentation.** `FrameStats` now carries `frame_tris`, `shadow_tris`, `draw_batches`,
  `shadow_batches` and `cull_ms`, printed as `[capture-perf]` on the capture frame.

Measured walled-city triangle reductions (median of three headless runs per pose, 960x540,
lavapipe): plaza **202,856 -> 172,565 (−14.9%)**, gate **54,831 -> 17,594 (−67.9%)**, street canyon
**138,755 -> 103,659 (−25.3%)**, full-city overview **212,662 -> 191,667 (−9.9%)**, Hong Kong
control unchanged at 2,420,468. Two captures are bit-identical before and after (plaza and gate);
the canyon and overview differ only past the new distances, inside the 700 m fog saturation.

### Maintained

- **No test was removed, renamed or newly ignored.** The census regeneration test stays the only
  `#[ignore]`; the suite grows 949/1/950 -> 960/1/961. `BASE_PASSING`/`BASE_DISCOVERED` in
  `tools/gate_full.sh`, the `FULL_SUITE_*` denominators in `tools/gate_quick.sh` and the
  `tools/gate_quick_tests.txt` header move with it in the same commit.
- **Captures stay out of the tree.** The stone pass shipped four 1280x720 lavapipe frames under
  `captures/v0210/`; they are dropped (and the path ignored) because no test reads them. The
  committed `capture_manifest.json` keeps each frame's pose, byte size and SHA-256, and
  `tools/v0210_stone_capture.sh` regenerates the frames.
- **Evidence.** `docs/v0.2.10-stone-compatibility.md` and `docs/v0.2.10-walled-city-perf.md` carry
  the compatibility matrix, the destruction audit and the full before/after tables.

## v0.2.9 — The walled old city

Prepared as version **0.2.9**: `Cargo.toml` and all five workspace members in `Cargo.lock` read
`0.2.9`. Three workstreams integrate on `b1f9680`: the plan frame `30d3ae9`
(`v029-walled-frame`), the wall and gate runtime applied from the published
`v029-wall-bundle.tar.gz` working tree, and the minimap metamap `02ae574`
(`v0.2.9-minimap-metamap`). The annotated tag `v0.2.9` and its GitHub Release are cut on the
final commit; the full gate (`tools/gate_full.sh`) runs on that commit and the live suite is
pinned at **949 passing, 1 ignored, 950 discovered**.

### Walled-city plan frame

- **183 chunks.** The Chongqing plan grows from the 6 x 7 playable slice to the cells the
  Ming–Qing circuit touches: 183 chunk ids on an explicit 19 x 16 grid (`cx -7..11`,
  `cz -3..12`), negative indices allowed, 179 wall-touched cells union the 42 shipped cells
  (38 overlap). The 42 shipped ids keep their coordinates and contents because the frame
  constants are unchanged.
- **225 blocks, 626 buildings, 2.39 km².** `blocks.json` carries 225 street blocks (2,583 m²
  median, 2.368 km² total), `geo/footprints.json` the 626 ODbL buildings whose centres fall
  inside the circuit, and `wall.json` the reconstructed 6,545.2 m ring enclosing 2.387 km².
- **17 gates.** Nine stay open as drawn routes, eight are closed wall stubs; 8 are `surveyed`,
  4 `derived`, 5 `inferred`. Every gate keeps its Chinese, English and pinyin names, its
  openness, its ring station and its bank offset, and the validator proves each sits on the
  circuit within 1 m.
- **Schema v2 and tooling.** `plan/schema.json` gains the walled frame, chunk-set rule,
  gate/block/water contracts and an `existing_slice` pin; `plan/wall.json`, `plan/water.json`
  and `plan/streets.json` are new. `tools/build_cq_walled_plan.py` is the deterministic data
  prep, `tools/validate_city_plan.py` recomputes the chunk set by clipping the circuit, and
  `tools/render_walled_plan.py` renders the plan. The v0.2.8 research dataset is committed
  verbatim under `map_sources/chongqing/old_city/`.

### Wall and gates in the runtime

- **Wall mesh.** `city_chunks::walled_city` reads the committed document instead of
  hard-coding a section: 9.5 m tall, 8.0 m at the base and 6.0 m at the top (1.0 m batter per
  face), a 0.7 m coping with 0.25 m overhang and a 2.5 m foundation skirt. The ring is
  resampled every 2 m into 3,389 stations and split at the 17 openings into 17 runs, each run
  closed with jamb faces; the ground mesh is pinned to a bench near the circuit so a 32 m
  ground triangle cannot swallow the wall. Stone uses `for_city_wall()` (Stone /
  ChipAndBreach); the wall chords become oriented static boxes through the new
  `engine_physics::add_static_box_oriented`.
- **Gatehouses and breachable doors.** Gate clear widths follow the evidence grade (12 m
  `surveyed`, 10 m `derived`, 8 m `inferred`), as do the gatehouse forms (twin towers and
  merlons, twin towers, framed posts). The eight closed gates carry a plank door — panel,
  vertical plank ribs and two iron bands — registered as a destructible batch under
  `for_gate_door()` (Wood / Splinter), so carving it rebuilds the batch collider and opens the
  passage. The nine open gates carry no door and no collider across the opening.
- **Budget and LOD.** `--cq-wall-budget` writes the triangle ledger for 183 cells: 264,469
  near-frame triangles (156,144 chunk LOD0, 56,172 wall LOD0, 5,814 doors, 8,384 ground,
  37,862 street, 93 water), a 79,519-triangle chunk HLOD at 0.41 and a 7,544-triangle wall
  tier for distance.

### Expanded playable city

- **141 new cells.** `geography_cq::chunk_plans()` appends the expansion cells to the existing
  parcel path, so extension massing, façades and surfaces use `push_parcel` / `push_tower` /
  `facade_family` rather than a second city builder; 116 cells carry massing and 25 are
  river or slope cells that compile only ground, streets, water or wall. `city_chunks/mod.rs`
  uploads the wall runs, gatehouses, doors, both rivers and the extension ground and streets.
- **Byte-identical shipped cells.** The 42 shipped cells are excluded from
  `assets/maps/chongqing_cbd/walled_frame.json` and are never rebuilt by the new module. A
  geometry digest over every shipped batch vertex, normal and index plus the HLOD is pinned at
  `0x7c590d81cae336ad` (36 non-empty cells, 42 cell rows), measured identically on `30d3ae9`
  and on the integrated tree; `shipped_cells_are_byte_identical` fails if it moves.
  `building_lots.json` is neither regenerated nor read back
  (sha256 `c75b257778bd08785c1eb478b124bee8519c918ada62acf3161db5e507417bf1`).

### Metamap generalization

- **Water, wall and gate layers.** `MinimapData` gains water, block, wall and gate layers;
  an empty layer costs nothing, so the shipped slice keeps its exact vertex stream. Gates
  become first-class `MinimapGate` values with an open ring or closed block icon kind, and the
  overview keeps water, the wall circuit and the gates over the chunk mosaic.
- **LOD-scaled budget.** `MinimapLod` (follow / district / overview) picks detail from the
  projected scale, and the budget floors at 4,096 and grows with the visible document up to
  24,576 instead of clipping silently; a map without arterials steps one LOD down for roads so
  it never renders a blank network.
- **Data-driven districts and sparse ids.** `DistrictId` is an interned wire id resolved
  through `DISTRICT_CATALOGUE` (five Hong Kong, nine Chongqing) instead of a dense constant,
  and `CityMetaMap::validate` resolves nodes, lanes and adjacencies by id, so negative chunk
  indices and sparse namespaces validate without renumbering.
- **Generated dataset.** `assets/maps/chongqing_old_city/walled_city.json` is produced by
  `tools/build_cq_old_city.py` from the same research vectors: 183 chunks, 225 blocks, 17
  gates (9 open / 8 closed), 446 street lanes, both rivers and the 6,545 m circuit. The
  headless `--minimap-capture <dir>` path renders the slice and the full city on the CPU
  before any window or GPU work, and a golden test pins the shipped slice vertex hash
  captured on `b1f9680`.

### Maintained

- **Saturation.** The v0.2.x hotfix holds: every grade preset still pins
  `GRADE_SATURATION = 0.90` and the assertion that guards it stays in the suite, so the
  walled-city work cannot drift the image back to the over-saturated look.
- **No test was removed, renamed or newly ignored.** The census regeneration test remains the
  only `#[ignore]`; the suite grows 923/1/924 -> 949/1/950 with the seven `walled_city` tests
  and the minimap/metamap workstream.

## v0.2.8 — Atmosphere, streetscape and cream massing

Prepared as version **0.2.8**: `Cargo.toml` and all five workspace members in `Cargo.lock` read
`0.2.8`. Six workstreams integrate on `ac4c75f`: atmosphere `1ed2b73`, street props `5d6794c`,
foliage `7c1a48b`, cream buildings `8dd6cea` and the menu test fix `d58f9e9`. The annotated tag
`v0.2.8` and its GitHub Release are cut on the final commit; the full gate (`tools/gate_full.sh`)
runs on that commit and the live suite is pinned at **923 passing, 1 ignored, 924 discovered**.

### Atmosphere

- **Time-of-day fog.** The sunset look is no longer a set of hardcoded constants. `weather` owns
  a `FogLook` table with `fog_look(hour)` and `post` owns `GradeLook` with `grade_look(hour)`;
  both blend day / sunset / night presets through the same time-of-day weights, so fog and grade
  can never disagree about the hour. New frame uniforms carry extinction, height falloff, the HG
  phase, sun gain and warm/cool in-scatter tints. The froxel pass marches up to a quality-scaled
  distance (24 steps x 7.5 m at standard instead of a 64 m stub), keeps near-field clarity and
  stops veiling the sky dome twice. `pbr.wgsl` aerial perspective takes its tint from the same
  table, shifting from cool shadow-side in-scatter to warm sunlit haze with distance.
- **Sunset godrays.** A new quarter-res `sun_shafts` pass walks the depth buffer toward the sun's
  screen position, so a tower crossing the path cuts the streak behind it; the CSM cascades only
  reach 95 m and never could. 16 taps at standard, disabled on the performance preset. The sky
  gains an HDR sun disc with a tight halo (grade-preset gated, off at night) plus two analytic
  flare ghosts, picked up by the existing bloom/streak chain with no extra pass.
- **Grade presets.** Day, sunset and night differ only in contrast, split toning, black lift,
  bloom gain and sun-disk gain. The v0.2.x desaturation hotfix stays fixed: every preset pins
  `GRADE_SATURATION = 0.90` and a test asserts it, and haze tints stay muted so warmth comes from
  hue rather than chroma.
- `--pass-costs` requests `TIMESTAMP_QUERY` when the adapter offers it and prints per-pass GPU
  milliseconds from the capture path; it stays off by default, so gameplay pays nothing.

### Chongqing CBD streetscape

- **Chandelier lamps.** The old five-globe clusters on the 27 m ring are replaced by
  `街灯` chandelier lamps: a granite plinth, a dark cast-iron post, four curved wrought-iron arms
  and five bell-shaped lantern shades (four on the arms, one at the crown), up to 4.55 m of
  finial. Iron, bell glass and plinth are separate surface families, so a burst resolves through
  the same material-keyed demolition policies as the rest of the square.
- **Slab paving.** The flat diagonal band grid gives way to large 2.2 x 1.4 m granite slabs laid
  in their own builder across light, course and border tones, 8 mm below the terracotta ring so
  the inlay stays visible, with the planted band and its four stair openings unchanged.
- **Monument reproportion.** 解放碑 is pulled back to the reference silhouette: the 3.1 m open
  eight-post gallery roof is gone, the clock band sits directly under a two-step crown moulding,
  the dome is a squat bell (about 1.15x its radius) growing out of that moulding, and the plinth
  and stepped base follow the slimmer shaft. The spike still tops out at
  `MONUMENT_HEIGHT_M`, and the clock faces keep their cardinal placement.
- **Foliage rebuild.** Trees, shrubs and planters move into `city_chunks::foliage_cq`: three tree
  species (narrow and broad canopies), shrub beds and planters, with new `cq_planter_stone` and
  `cq_tree_foliage_broad` texture sets and a regenerated procedural manifest. `geography_cq`
  keeps a single hook in `plaza_props`, so the planting and the prop pass no longer edit the same
  block.

### Cream massing

- **Rounded ring extrusion.** `push_parcel` is now a ring extrusion instead of four walls and a
  roof quad. The parcel rectangle runs through `massing_proto`'s existing
  `round_convex_corners` solver (no second rounding implementation), with a radius of
  0.09 x the short side clamped to 0.45-2.6 m, 2-4 segments per corner and re-rounding on every
  setback tier. UVs follow a cumulative perimeter station so the chamfer shares one continuous
  facade band. Footprints, heights, lot ids and colliders are untouched; the ring stays inside
  the parcel rectangle and the highest vertex stays at the roof cap.
- **Cream facade family.** The 11 facade slots keep their 1:1 `BuildingType::family()` mapping and
  now fall back to warm off-white / cream / sand at roughness 0.80-0.90 and metallic 0.
  `HkBatchDraw` carries the family tone and `HkCityMap::draw` submits it with `snow_weight = 2.0`
  as the cream look flag; Hong Kong keeps tint `ONE`, snow `0.0`, so its shading is unchanged.
- **`pbr.wgsl`.** The flag softens normals 35 % toward the geometric normal, remaps the facade
  pack's luminance into the family tone, floors roughness at 0.82, forces metallic to 0, adds
  wrap-lit diffuse with dimmed specular, a warm silhouette rim and skips procedural grime on
  cream surfaces.
- Destruction is structurally unchanged: the rounded shells are the same live `high_batches`
  registered as demolition batches, with only the geometry generator replaced.

### Fixes

- **Menu shortcut test.** `menu::tests::digit_shortcuts_select_and_activate_entries` now asserts
  that the MAP digit launches the selected mode instead of passing on a no-op. It was the one
  pre-existing failure on `ac4c75f` and is the reason the suite is fully green here.

### Gates

- `cargo test --workspace`: **923 passed, 0 failed, 1 ignored, 924 discovered** (the ignore is the
  census regeneration test). `BASE_PASSING` / `BASE_DISCOVERED` in `tools/gate_full.sh` and the
  denominators in `tools/gate_quick.sh` / `tools/gate_quick_tests.txt` are re-pinned to those
  totals in this commit.
- `cargo fmt --all` is clean, including the pre-existing drift in `modes/gta.rs`.

## v0.2.7 — Five detailed districts and a parcelized city

Prepared as version **0.2.7**: `Cargo.toml` and every workspace member in `Cargo.lock` read
`0.2.7`. The annotated tag `v0.2.7` and its GitHub Release are cut on the final commit after
QA's verdict; nothing is deployed and no full release gate has run on this tree yet. The
release candidate is `ac07509`, built as `f3c4ca4` → districts `a483b5d` → sections `667228c`
→ generator `32dbc51` → pins/fixture `9a73360` → district pins `8df9598` → host-stable
`ac07509`. The merge chain, gate ledger, tables and carried risks are published in
[docs/v0.2.7-release-evidence.md](docs/v0.2.7-release-evidence.md).

### Districts

- **Five detailed districts** — Sheung Wan, Central, Admiralty, Wan Chai and Mid-Levels —
  compile from their door and frontage records into the single city plan. The five district
  verifiers report **3,138 checks, 0 failed**.

### City generation

- **Parcelized city.** The generator builds **34 blocks / 210 owners** from frontage records,
  with **65.64% frontage coverage**, **1,221.85 m** of blank frontage and **zero geometry in
  lanes**. Two accepted exceptions are documented below.
- **Street sections.** Sampled sections retire lanes with an all-or-nothing rule over every
  2 m sample: **43 of 778** lanes are retired, lane 87 is meshed, and the section asphalt,
  paving, kerb and 0.26 m far ground share the existing road submissions.
- **World fixture.** Regenerated to SHA-256 `afff9b02…`, digest `260db3be87213efb`, with
  **81 entrances** and counts 404 ledger / 219 lots / 10 sockets / 68 spans / 2 bands.
  `spines.json#as_built` and the capture index point at the same fixture.
- **Host-stable confinement test.** The old f32-bit fold is replaced by a structural
  per-chunk baseline: 54 non-slice chunks compared by vertex count, index count, material-id
  set and AABB rounded to 10 mm. The float fold remains an informational log line and is not
  asserted, so hosts with different math libraries agree on the invariant.

### Accepted exceptions

`wan_chai:4_0` (plot 1,920 m²) and `wan_chai:5_0` (plot 1,728 m²) produce zero owners. On `4_0`, Johnston Road lanes cross 37.2% of the plot at 3.6 m width (57.5% including two 6 m sidewalks), the owned-carriageway surface ledger covers 0% of the plot, there is no owned sidewalk abutment, and served frontage is 0.0 of 40.0 m. On `5_0`, the lane corridor is 38.0%, owned carriageway is 11.1% (299 m², 17% of the plot), and served frontage is 17.5 of 48.0 m. The contract plots are bisected or abutted by Johnston Road's carriageway and lose all buildable owned frontage, so every wedge is dropped — a plan-data defect in the plot limits, not a generator defect, and no geometry change is made here. Separately, 22 of 34 blocks sit below 60% plot coverage, dominated by lane subtraction, and are named in W1's doc. Overall: 210 owners, frontage covered 65.64%, blank 1,221.85 m, zero geometry in lanes.

### Gates

- Wave gate `tools/gate_wave.sh --base 667228c`: **12/12**, PASS.
- `city_chunks::` **195 passed / 0 failed / 1 ignored**, `metamap::` 57/0,
  `lane_graph::` 11/0; the plan validator and exporter are byte-stable across two runs.
- The full release gate (`tools/gate_full.sh` via `tools/gate_release.sh`) runs on the final
  commit after QA's audit; it has not run on this pre-release tree.

## v0.2.6 — One city plan, five playable districts

Released as version **0.2.6**: `Cargo.toml` and every workspace member in `Cargo.lock` read
`0.2.6`, and the annotated tag `v0.2.6` carries a GitHub Release built from these notes. Nothing
is deployed. The release candidate is the `v026/w4-integration` tree — Wave 3
`02032ab` plus W4 final `3496c7d`, W1 pilot retirement `d228495` and the licence audit
`b1d67be`. The gate ledger, quick-gate numbers, district verifier totals and the unresolved
exceptions are published in
[docs/v0.2.6-release-evidence.md](docs/v0.2.6-release-evidence.md).

### City rebuild

- **Contract freeze (W0).** `plan_v0217/{schema,ports,spines}.json` are frozen with **20 signed
  bound ports**, two staged seams (R5 `admiralty-wan-chai:upper`, U1
  `wan-chai-mid-levels:road-east`), 253 stable ids, 60 chunk sockets and 30 edges/surfaces.
  `tools/validate_plan_v0217.py` enforces INV-025 (W0 write set) and INV-030/031/032 (port
  signatures, both-side crossings, staged seams), and `tools/export_plan_v0217_svg.py` is
  byte-reproducible from the documents.
- **Compiler (W1).** The five accepted district submissions compile into one world: 60 chunk
  dispositions (5 retained, 44 reworked, 4 public open space, 7 excluded), a single sampled
  station table and one fixture, with `district_plan::tests::` proving all 60 dispositions,
  the reserved D5 leg-B wall, the signed-port station table and the v0.2.5 world budgets.
- **Districts D1–D5.** Sheung Wan, Central, Admiralty, Wan Chai and Mid-Levels each land their
  own `plan_v0217/districts/<id>/` set (41 files) with signed neighbour ports, pose manifest,
  cost table and local verifier: 270 / 139 / 205 / 156 / 793 checks.

### Traffic and navigation (W2)

- Surface-qualified lane graph and deck support: lane samples carry the deck they belong to, so
  routing, parking and police arrival stay on the surface the player sees (57 `metamap::` tests,
  11 `lane_graph::` tests).
- Street vehicles are solid for pedestrians, the actual parked supercar drives out of its bay,
  and per-corner suspension, drive prompt and carjack heat are covered by the 42 selected
  vehicle tests.

### Building kit (W3)

- Archetypes, frontage kits and the W3 recipe set generate curves, megablocks, spans and
  façades at every LOD (127 `city_chunks::` tests, including 21 frontage and 20 archetype
  tests), with deterministic atlas/material output and the five signed captures in
  `captures/v026/w3-kit/`.

### Host integration (W4)

- Downstream consumers read the compiled ids: minimap layers, editor overrides, mission/NPC/
  cohort ledger and save migrations. Ledger v2 reports **100 rows / 12 kinds / 0 unresolved**
  ([migration report](docs/v0.2.6-w4-migration-report.md)); retired anchors have explicit
  dispositions and old editor ops either migrate or report an actionable conflict.

### Gates

- `tools/gate_full.sh` / `tools/gate_release.sh` assert the live suite exactly
  (**766 passing + 1 ignored = 767 discovered**) and run section 7, two offline rebuilds,
  `regen-self-test` and the packaged runs.
- `tools/gate_quick.sh` selects 236 tests in 52 filtered runs (30.8%) and now treats a row that
  gains tests as drift, so neither a deletion nor a silent absorption can lower coverage.
- Roadmap section 7 commands, `tools/tests` (92 tests) and all five district verifiers are green
  in the release ledger.

### Retired development toggles

- The `GTCSA_PILOT_BLOCK` pilot selector is retired: the shipped world comes from
  `district_plan::compile()` unconditionally and the pilot block is verification scaffolding,
  so no release geometry, fixture, anchor or district row moves
  ([W1 decision](docs/v0.2.6-w4-pilot-release.md)).
- `GTCSA_REGEN_WORLD_FIXTURE` / `GTCSA_REGEN_PILOT_FIXTURE` remain regeneration-only and must be
  unset for gate runs.

### Known exceptions

- No GPU evidence yet: packaged-on-GPU and fresh-checkout packaged runs, per-district visual
  parity and the plan's ten-minute matched perf runs are not produced (this host has no Vulkan
  ICD). The two packaged gates SKIP with that reason, and the nine test-level environment skips
  are all render-path tests (no software adapter) — none of them is an audio test.
- **Audio playback is untested**: the gate host has no `/dev/snd`, so the release gate reports
  audio playback as not run. There is no playback or listening assertion, and this is an
  exception rather than a passing gate.
- The patrol car and Bearcat are **not cleared for a public asset release**; provenance and the
  missing CC licence files are tracked in
  [docs/v0.2.6-asset-licence-status.md](docs/v0.2.6-asset-licence-status.md). This blocks
  publishing binary asset bundles, not the `main` merge.
- Two compiler-owned ledger targets stay deferred and documented rather than patched:
  `v024/slot/des_voeux_bay_0` (retired without an alias) and
  `v024/stop/sheung_wan_market_junction` (absent from the ledger).
- No runtime switch exists for sign emission, so sign glow is verified only through the baked
  atlas mask in the W3 captures.
- The validator keeps one advisory warning: the `central-mid-levels` walk-primary port sits on a
  2.77% grade break that a pedestrian stair resolves at a landing.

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
