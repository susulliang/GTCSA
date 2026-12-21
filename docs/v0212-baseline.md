# GTCSA v0.2.12 Wave 0 — independent QA baseline (owner Q)

**Purpose.** This is the "before" side of every comparison in the v0.2.12 street overhaul.
It records what the suite, the geometry owners, the input bindings and the radar actually do at
the release base, and it pins a reproducible capture set so a later wave can be judged against
pixels, hashes and numbers instead of intent.

| Field | Value |
|---|---|
| Base commit | `beded05cb43b62bbbc72165085b324c7b6cae1ff` (`docs: plan the v0.2.12 Chongqing streets and map overhaul`) |
| Branch | `trae/agent-1b47562b2a1b936d` (tracking `origin/main` = `beded05`) |
| Plan reference | `roadmaps/v0.2.12-implementation-plan.md` sections 2 and 9 |
| Toolchain | `cargo 1.100.1 (3acc79c0c 2026-11-05)`, `rustc 1.100.1 (20ddd0171 2026-11-25)`, `--locked` |
| Map under test | `chongqing_cbd` (`geography_cq::MAP_ID`) |
| Renderer | `llvmpipe (LLVM 19.1.7, 256 bits) | backend Vulkan | Cpu` — **software raster** |

## 0. Evidence classes (read this before quoting anything)

| Class | Applies to | Can be cited for |
|---|---|---|
| **Deterministic host-side** | the test suite, the geometry census, the binding audit | pass/fail, triangle counts, producer ownership, key handling |
| **Software-raster pixels** | every PNG in this pack | layout, presence/absence of geometry, material family, framing |
| **NOT evidence here** | frame time and GPU cost on target hardware | nothing — lavapipe timings are wall clock on a CPU rasteriser |

No frame in this pack is a visual-parity verdict, and no millisecond in it is a target-hardware
budget. The plan's section 9 `cost` gate (600 measured frames, three runs, target Metal) is
**not** satisfied by this pack; what it provides is the matching *shape* of evidence and a
reproducible command whose numbers can be compared before/after on the same machine and backend.

Local checkout limitation: this clone has `git rev-list --count HEAD == 1`, so `v0.2.11`
(`fc713d3`) is not in the object database and a `fc713d3..beded05` diff cannot be produced here.
`origin/main` and `HEAD` both resolve to `beded05`, so the baseline is the plan's own base commit.

## 1. Clean suite baseline

```sh
git rev-parse HEAD          # beded05cb43b62bbbc72165085b324c7b6cae1ff
cargo test --locked --workspace
```

**Result: 966 passed, 0 failed, 1 ignored** (`EXIT=0`), across 13 test binaries.

| Test target | Result |
|---|---|
| `GTCSA` `src/main.rs` (unittests) | 798 passed, 0 failed, 1 ignored, 190.38 s |
| `GTCSA` `tests/perf_diagnostics.rs` | 15 passed |
| `engine_render` `src/lib.rs` | 92 passed |
| `engine_physics` `src/lib.rs` | 27 passed |
| `engine_core` `src/lib.rs` | 21 passed |
| `engine_audio` `src/lib.rs` | 6 passed |
| `engine_render` `tests/exposure.rs` | 4 passed |
| `engine_render` `tests/flat.rs` | 3 passed |
| `GTCSA` `src/bin/rig_character.rs` | 0 tests |
| Doc-tests (`engine_audio`, `engine_core`, `engine_physics`, `engine_render`) | 0 tests |

The single ignored test is `city_chunks::slice_build::city_generate_tests::regenerate_city_census`,
ignored by design (`#[ignore = "regenerates captures/v027/w2-city-generate/city_census.json"]`).
It is not counted as a pass anywhere in this report.

### 1.1 The suite is not side-effect free (found while taking this baseline)

`cargo test --locked --workspace` **rewrites committed evidence files**:

| Writer | Path | Files touched |
|---|---|---|
| `engine_render/tests/exposure.rs` ([tests/exposure.rs:93](file:///workspace/GTCSA-n1in20ls/crates/engine_render/tests/exposure.rs#L93)) | `captures/v024-exposure/` | 22 PNG/metrics files |
| `city_chunks/massing_proto.rs` ([massing_proto.rs:2657](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/city_chunks/massing_proto.rs#L2657)) | `captures/v026/w3-proto/` | 6 PNG files |

The exposure metrics are not reproducible across runs on the same host:
`metrics_env.txt` moved from `env_card_mean_abs_diff 0.0231` (committed) to `0.0353` in this run.
Both sets were restored with `git checkout --` after the baseline so the pack does not ship them.

Consequence for later waves: a green suite leaves a dirty tree, and a wave that commits "its"
capture diff can silently publish lavapipe exposure drift instead. Either the two test writers get
a `--update` opt-in (owner of the respective test) or the directories become gitignored; until
then, `git status` after a suite run is not a reviewable diff. These tests also need a working
Vulkan device (lavapipe here), so on a host without one they fail rather than skip.

### 1.2 The three tests the plan names

The plan (§9) says the prior release run reported failures in three tests. **All three pass at
`beded05`.** Each was re-run alone, not inferred from the aggregate:

```sh
cargo test -p GTCSA --bin GTCSA --locked <name> -- --exact --nocapture
```

| Test | Result | What it pins | Fixture a wave must regenerate (and who owns it) |
|---|---|---|---|
| `city_chunks::slice_build::city_generate_tests::committed_city_census_matches_the_owner_totals` | **ok** (8.69 s) | `totals.{owners,skipped_owners,doors,doors_moved,doors_dropped,clipped_triangles,legacy_owners}` and `triangles_in_lanes == 0`, `doors_in_lanes == 0` against the committed census | `captures/v027/w2-city-generate/city_census.json` — regenerate with `regenerate_city_census` (ignored test), owner **C** |
| `city_chunks::district_plan::frontage_record_tests::generated_geometry_is_confined_to_the_two_slice_chunks` | **ok** (9.22 s) | `world.digest() == BASELINE_DIGEST`, the per-chunk vert/index/material/AABB-mm baseline rows, and that `(4,1)`+`(5,1)` stay the only authored slice chunks | `BASELINE_DIGEST` + `CONFINEMENT_BASELINE` in `city_chunks/district_plan.rs`, owner **C** |
| `city_chunks::walled_city::tests::shipped_cells_are_byte_identical` | **ok** (0.27 s) | `shipped_chunk_digest() == 0x7c59_0d81_cae3_36ad` over the 42 shipped cell meshes | `PINNED` in `city_chunks/walled_city.rs`, owner **C** |

So the plan's "reproduce or clear each" resolves to **clear**, on this base. Two consequences for
later waves:

1. These three are *change detectors*, not bug reports. Any wave that edits generated geometry,
   the walled frame or the lot census will fail them, and that is correct; the owner listed above
   must regenerate the fixture in the same change and say so in the handoff.
2. They do not currently cover the CQ ground surface at all: `street_mesh`, `ground_mesh`,
   `terrain_trimesh` and `paving_parts` have no hash/census pin. Nothing in the suite would notice
   a silently doubled or deleted ground ribbon. That is the gap the R and C handoffs have to close
   with new pins, and section 9's `source-audit`/`alignment` evidence is what proves it meanwhile.

### 1.3 The Python gate is already red at the base

```sh
python3 -m unittest discover -s tools/tests    # the tools/gate_full.sh "python-tests" step
```

**Result: 156 tests, 3 failures, 1 skipped, 794.7 s.** All three failures cascade from one asset
contract problem, not from anything this baseline touched (`git status` is clean after the run):

```
[FAIL] assets/characters/ronan_rigged.glb (character, 11001552 bytes)
       - manifest entry declares no albedo texture path
characters: 1 failure(s)
```

- `test_validators.ValidateAssetsTests.test_repository_tree_passes` — the validator run above.
- `test_validators.ValidateAssetsTests.test_json_report_is_complete_and_clean` — no clean JSON
  report because the validator exits 1.
- `test_validators.ValidateAssetsTests.test_renamed_glb_exits_1_and_names_the_file` — same exit 1.

The entry is `ronan` in [characters_manifest.json:707](file:///workspace/GTCSA-n1in20ls/assets/characters/characters_manifest.json#L707):
every other character row declares its albedo path, this one stops at `"textures": {"embedded": true, …}`.

Impact: the plan's release gate lists `tools/gate_full.sh`, whose `python-tests` step therefore
cannot go green at `beded05` no matter what a wave does. Owner: **T** (asset toolchain) fixes the
manifest row, or the validator learns that "embedded" is a valid albedo source; until then the
9 pose-contract tests added in `tools/tests/test_v0212_poses.py` pass inside a suite that is red
for an unrelated reason.

## 2. Geometry-owner inventory — who draws walkable ground in the CQ map

Counts are exact integers. `printed` means the release binary printed it in the baseline capture
log; `recount` means the emitter's own loop was replicated over the committed data
(`assets/maps/chongqing_cbd/metamap.json`, `building_lots.json`) and cross-checked against a
printed value where one exists.

| # | Producer (file:line) | Emits | Tris | Count source | Material family | Draw label / registration | v0.2.12 owner & disposition |
|---|---|---|---|---|---|---|---|
| 1 | `geography_cq::terrain_mesh` [geography_cq.rs:1277](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/city_chunks/geography_cq.rs#L1277) | 8 m height field, 97 × 113 verts, 96 × 112 quads | 64,512 | recount | `cq_plaza_granite` | inside `cq_slice_ground`, [mod.rs:1430](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/city_chunks/mod.rs#L1430) | **R** — retain the field as support, drape new ribbons on it |
| 2 | `geography_cq::ground_mesh` [geography_cq.rs:1413](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/city_chunks/geography_cq.rs#L1413) | terrain + 解放碑 deck (4 strips around the 国泰 court pit) + catch plate + cut-bank skirt | **65,354** (64,512 + 8 + 2 + 832) | recount | `cq_plaza_granite` | `"cq_slice_ground"` | **R** — retain deck and skirt; keep the pit a real opening |
| 3 | `geography_cq::street_mesh` [geography_cq.rs:1324](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/city_chunks/geography_cq.rs#L1324) | per-lane quad strips resampled every 4 m, lifted 0.10 m, plaza-interior segments skipped | **11,764** | **printed** `[city] cq streets verts=23528 tris=11764 material=71`; recount agrees (5,882 quads, 62 plaza-skipped) | `cq_old_tiles` used as wet asphalt (`road_material_index`, [geography_cq.rs:4810](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/city_chunks/geography_cq.rs#L4810)) | `"cq_slice_streets"`, [mod.rs:1515](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/city_chunks/mod.rs#L1515) | **R** — **replace** with station-based ribbons; the only street-surface producer in the slice |
| 4 | `geography_cq::paving_parts` [geography_cq.rs:3343](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/city_chunks/geography_cq.rs#L3343) | 2.2 × 1.4 m granite slab field, running bond, 45 mm joints, 18 mm over the deck; pit and monument footprint skipped | **6,427** (3,218 slabs: light 4,432 / course 1,106 / border 889) | recount | `cq_plaza_granite` (three tints) | landmark props, [geography_cq.rs:4413](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/city_chunks/geography_cq.rs#L4413) → one draw per tone | **S** — retain as the plaza surface; it is the pedestrian spine's visual, not a road quad |
| 5 | `walled_city::build_ground` [walled_city.rs:1496](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/city_chunks/walled_city.rs#L1496) → `ground_render_blocks` [walled_city.rs:738](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/city_chunks/walled_city.rs#L738) | ground for the extension cells (42 shipped of 141 buildable), split on a 128 m grid into 9 near blocks | **8,384** | `--cq-wall-budget` totals | ground material (`cq_plaza_granite`) | `"cq_walled_ground_<bx>_<bz>"`, [mod.rs:1907](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/city_chunks/mod.rs#L1907) | **R** — retain; must not be re-cut by the street work |
| 6 | `walled_city::build_streets` [walled_city.rs:1593](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/city_chunks/walled_city.rs#L1593) → `street_render_blocks` [walled_city.rs:743](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/city_chunks/walled_city.rs#L743) | walled-frame routes (a segment is kept only if its midpoint falls outside 768 × 896), batched into 20 near blocks | **37,862** | `--cq-wall-budget` totals | `cq_old_tiles` (road slot) | `"cq_walled_street_<bx>_<bz>"`, [mod.rs:1921](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/city_chunks/mod.rs#L1921) | **R** — retain existing routes; only adapt the ID mapping |
| 7 | **elevated decks — no producer** | 43 `bridge` + 93 `tunnel` lanes are skipped at [geography_cq.rs:1329](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/city_chunks/geography_cq.rs#L1329); the walled frame skips tunnels at [walled_city.rs:1599](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/city_chunks/walled_city.rs#L1599) and draws only outside the slice; `street_net` decks are HK-only ([mod.rs:1531](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/city_chunks/mod.rs#L1531)) | **0** | code read + frame 05 | — | — | **R** — nothing to replace; the Qiansimen deck and every riverside flyover currently have **no surface at all** |
| 8 | `terrain_trimesh` / `ground_trimesh` (colliders, not draws) | whole `ground_mesh` handed to rapier; walled ground likewise | 65,354 / 8,384 | recount / budget | — | [geography_cq.rs:1550](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/city_chunks/geography_cq.rs#L1550), [walled_city.rs:769](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/city_chunks/walled_city.rs#L769) | **R** — support must be generated from the same samples as the visuals |

Walkable-ground totals drawn in the shipped slice: **83,545** tris (65,354 ground + 11,764 street
ribbons + 6,427 plaza slabs). Extension ring: **46,246** tris (8,384 ground + 37,862 streets).

Notes that matter for the road work:

- `street_mesh` is the **only** street-surface producer inside the slice, and it is a per-lane
  quad strip: no junction caps, no curb, no sidewalk, 0.10 m float, repeated per-span UVs
  (`uv = [0, 0] … [width/3, 1]`), and a *midpoint* plaza test (`mid` inside the plaza rect is
  skipped) rather than a polygon reservation. All four are exactly the failure modes plan §4.2
  and §4.3 name.
- The plaza deck is a 4-strip quad set around the pit with a real −6 m opening, so the sunken court
  and the monument platform are already polygons; R must keep them, not re-derive them by midpoint.
- `street_parts(ground)` ([geography_cq.rs:3571](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/city_chunks/geography_cq.rs#L3571)) is **not** a ground producer: it is the
  8-post chandelier lamp ring (iron / enamel / granite plinth). It appears in plan §1 next to
  `street_mesh` and must not be retired as a street span.
- Materials: there is no asphalt family in the slice. `CQ_ROAD_FAMILY = "cq_old_tiles"` is reused
  as wet asphalt ([geography_cq.rs:1042](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/city_chunks/geography_cq.rs#L1042)), i.e. every carriageway currently shares the
  old-city tile albedo. Plan §4.5's "asphalt is a material" has no material to land on yet.

## 3. Binding audit — `M`, `Z`, `Ctrl+Z` today

Two paths exist and they are not symmetric:

- **Event path** — `WindowEvent::KeyboardInput` ([main.rs:9014](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/main.rs#L9014)) consumes a press in order:
  editor (`handle_editor_key`), F1 editor toggle, menu, lobby block, then `self.input.on_key(...)`.
- **Polled path** — `handle_hotkeys` ([main.rs:5570](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/main.rs#L5570)) runs once per redraw *unless* the editor is
  active ([main.rs:9248](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/main.rs#L9248)), reads `InputState::was_key_pressed`, and `input.end_frame()` clears the
  edge at [main.rs:9263](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/main.rs#L9263). `on_key` inserts into `just_pressed_keys` only on the
  not-already-held transition ([input.rs:18](file:///workspace/GTCSA-n1in20ls/crates/engine_core/src/input.rs#L18)), so a held key does not repeat.

| Focus | Key | Event path | Polled path | What actually happens |
|---|---|---|---|---|
| Playing (any mode except `Hunt`) | `M` | not consumed, falls through to `on_key` | `lobby_open = !lobby_open`, buy menu closed, cursor lock released ([main.rs:5574](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/main.rs#L5574)) | **opens/closes the multiplayer lobby** |
| Playing, `Hunt` mode | `M` | falls through | guarded by `self.mode() != GameMode::Hunt` | nothing (lobby restricted in Hunt) |
| Playing | `Z` | falls through | `minimap_full = !minimap_full` ([main.rs:5597](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/main.rs#L5597)) | **swaps the follow radar to the fixed full-map view** |
| Playing | `Ctrl` | falls through | n/a | **crouch** ([main.rs:6374](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/main.rs#L6374)) — `Ctrl+Z` in play therefore crouches and does nothing else |
| Lobby open | `M` / `Esc` | `lobby_open = false`, cursor re-locked, **returns before `on_key`** ([main.rs:9041](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/main.rs#L9041)) | never sees the press | closes the lobby; the polled `M` toggle cannot fire twice |
| Lobby open | `Z` | falls to the `_` arm and appends the typed character to `lobby_username` ([main.rs:9148](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/main.rs#L9148)) then returns | never sees the press | **types `z` into the player name** |
| Lobby open, digit focus | `M` | same `KeyM` arm — the arm is *before* the text arm | — | `m` can never be typed into the lobby name, because closing the lobby wins |
| Menu / splash | any | `handle_menu_input` on press | `handle_hotkeys` returns early (`menu.is_open()`, [main.rs:5571](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/main.rs#L5571)) | neither `M` nor `Z` leaks behind the menu |
| Pause overlay | `M`, `Z` | `on_key` (no interception) | `M` toggles lobby *behind* the pause overlay; `Z` still toggles the radar | **both act while paused** (code read, not replayed: `pause_open` stays true and the draw order picks the pause menu at [main.rs:8034](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/main.rs#L8034), so the lobby opens invisibly). The plan's focus table forbids this |
| Editor (F1 in a `--editor` process) | `Ctrl+Z` | `handle_editor_key` → `editor.undo()` ([main.rs:8676](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/main.rs#L8676)); `Ctrl+Y` redo; `Ctrl` state read from `is_key_down` ([main.rs:8624](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/main.rs#L8624)) | `handle_hotkeys` is skipped entirely | **undo works only in the editor**; the editor has no `M`/`Z` binding |

Stale documentation found by the audit (owner **U** must fix, plan §8.5):

- [main.rs:423](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/main.rs#L423) `/// Full-map overlay toggled with [M].` on `minimap_full` — the real key is `Z`.
- [hud_view.rs:2440](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/hud_view.rs#L2440) `"[V]CAM [F1]SKY [F2]PRECIP [M]LOBBY"` is **consistent** with the code (M = lobby).
- There is **no** on-screen hint for `Z` anywhere in `hud_view.rs`, and `README.md` documents
  neither `M` nor `Z` (its control table only covers the editor, where `Ctrl+Z` is correct).
- Lobby strings `[M]` at [hud_view.rs:2817](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/hud_view.rs#L2817) and [hud_view.rs:2889](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/hud_view.rs#L2889) describe the lobby itself.

### 3.1 Which dataset and bounds the fixed radar uses

`Z` sets `minimap_full`, which selects a *different document and a different view* at
[main.rs:7994](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/main.rs#L7994):

| | Follow radar (default) | Fixed radar (`Z`) |
|---|---|---|
| View | `MinimapView::Follow` | `MinimapView::Fixed(minimap_data::city_bounds())` |
| Bounds | follow window around the player | `active_bounds_xz()` → `geography_cq::playable_bounds()` = `CQ_BOUNDS_MIN` (0, −8, 0) … `CQ_BOUNDS_MAX`, i.e. the 768 × 896 m slice |
| Document | `self.minimap_data` from `build_compiled_minimap` ([main.rs:3078](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/main.rs#L3078)) | `self.minimap_overview` = `build_minimap_overview(&minimap_data)` ([main.rs:3090](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/main.rs#L3090)) |
| Roads | 612 polylines: every non-junction CQ lane plus the 4 compiled gameplay routes | **1** — `build_minimap_overview` keeps only `Highway \| Arterial` ([minimap_data.rs:251](file:///workspace/GTCSA-n1in20ls/crates/GTCSA/src/minimap_data.rs#L251)); CQ lanes are `steep_alley`/`side_street`/`urban_main`/`elevated_flyover` and map to none of those, so the only survivor is a compiled route whose `kind == "taxi"` is mapped to `Arterial` |
| Buildings | 139 lot AABBs | none (dropped by the overview) |
| Districts | 60 district polygons from `district_plan::compile()` — the `hk_downtown` v0.2.4 fixture (60 rows, 5 names: `central`, `admiralty`, `mid_levels`, `sheung_wan`, `wan_chai`), not CQ | 5 merged rectangles, one per HK district name, still at Hong Kong coordinates and therefore drawn across the Chongqing panel |
| Markers | 14 | 14 |

Measured in the baseline capture log: `[minimap] roads=612 buildings=139 districts=60 markers=14
overview_roads=1`, next to `[w4] compiled ids minimap chunks=60 lanes=610 markers=14 districts=5`
and `[w4] packaged inputs fixture=.../assets/maps/hk_downtown/v024_world_fixture.json
... matches=true/true/true`.

So today's `Z` view is: correct CQ bounds, **one** road in the whole city (a taxi route, not a
street), and five Hong Kong zoning rectangles laid over the Chongqing slice. The panel therefore
cannot be "made centered" by changing a binding or a fit: the dataset behind it has to become a CQ
overview. That is the U handoff in plan §8, and the numbers to move are `overview_roads` (1 → a CQ
hierarchy) and the district source (HK fixture → CQ), not the panel rectangle.

Two smaller findings from the same log:

- The packaged-input preflight on the CQ map validates the **HK** fixture
  (`assets/maps/hk_downtown/v024_world_fixture.json`) and reports `matches=true`; nothing checks a
  CQ packaged map. A CQ package smoke test currently cannot fail.
- `[city] ground colliders ground=0 backstop=1 buildings=0 total=1`: the slice's 672 walled-frame
  colliders and the terrain trimesh are the only support; the box path is empty by design.

## 4. `tools/v0212_capture.sh` — reproducible capture runner

```sh
tools/v0212_capture.sh --route cbd-gold --tag before      # this pack
tools/v0212_capture.sh --route cbd-gold --tag after       # the same poses after a wave
tools/v0212_capture.sh --route cbd-gold --list            # print resolved poses, no window
```

| Option | Meaning |
|---|---|
| `--route NAME` | pose route in `tools/v0212_poses.json` (today only `cbd-gold`, a stub — the way IDs are not asserted yet) |
| `--tag before\|after` | output subdirectory |
| `--resolution both\|1280x720\|1920x1080` | fixed sizes; poses may opt out of a size (`resolutions` field) |
| `--tod H`, `--weather clear\|snow\|rain` | override every pose's time of day / weather |
| `--warmup N` | warm-up frames before the shot (default 40) |
| `--only a,b` | capture a subset by pose name |
| `--costs 0\|1`, `--cost-secs S`, `--cost-runs R` | the timed cost pass (default on, 100 s cap, 3 runs) |
| `--gpu-costs 0\|1` | one extra `--pass-costs` capture per pose for the per-pass GPU numbers; those frames are **not** in `frames.sha256` |
| `--skip-existing` | reuse a pose/resolution frame whose PNG and log exist, so the cost pass can be re-run without re-shooting (hashes are recomputed) |
| `--out DIR`, `--bin PATH` | output root (default `captures/v0212`), binary |

Behaviour worth knowing:

- Fails before any window work on an unknown route or a bad `--resolution`.
- Re-enters under `xvfb-run` when there is no `DISPLAY`/`WAYLAND_DISPLAY`, and picks
  `/usr/share/vulkan/icd.d/lvp_icd.json` when the caller did not pin `VK_ICD_FILENAMES`.
- Writes `manifest.json` (commit, binary SHA-256, adapter line, ICD, display, per-frame rows),
  `pose_manifest.json` (the resolved poses), `frames.sha256` (one line per frame, `sha256sum`
  format), `costs.json` (per-run samples + summary) and `poses_source.json` (the exact pose
  document used), plus `logs/<pose>.log` and `cost-logs/<pose>.rN.log`.
- Never edits game code, assets or hashes; it only reads them.

### 4.1 Pose manifest (`tools/v0212_poses.json`, route `cbd-gold`)

Every coordinate comes from the committed lane graph or the CQ constants in `geography_cq.rs` —
the notes in the JSON carry the lane/intersection ID and the control points.

| Pose | Role | cam (x, y, z) | look-at | tod / weather | Res |
|---|---|---|---|---|---|
| `01_monument_chaotianmen` | gold-route start: monument toward Chaotianmen, Apple Store on the left | 322, 82.72, 748 | 352.8, 96, 690 | 13.5 clear | 1280×720 + 1920×1080 |
| `02_shop_street_linjiang` | named shopping street (临江支路, densest two-sided frontage in the slice) | 550, 100.9, 349 | 564.7, 97.9, 379 | 13.5 clear | both |
| `03_junction_wusi_youqing` | same-level junction 五四路 × 青年路 | 331.6, 87.45, 548.3 | 346.5, 87.2, 524.5 | 13.5 clear | both |
| `04_sloping_side_street` | steepest shipped street: 八一路 lane 301, 40 m rise / 75 m (53.5 %) | 616, 73.6, 464 | 566, 88, 522 | 13.5 clear | both |
| `05_stacked_crossing_jiabin` | stacked crossing: 嘉陵江滨江路 at y 22.0 over a ground lane at y 9.8 | 600, 110, 55 | 440, 20, 150 | 13.5 clear | both |
| `01_monument_chaotianmen_night` | night grade control | as pose 01 | as pose 01 | 20.5 clear | 1280×720 |
| `02_shop_street_linjiang_wet` | monsoon/wet control | as pose 02 | as pose 02 | 13.5 rain | 1280×720 |

Pose 05 is deliberately documented as an absence check: bridge and tunnel lanes have no surface in
this release (row 7 above), so the frame records the empty corridor that R has to fill. Do not
"fix" it by moving the camera.

## 5. Baseline frames, hashes and cost numbers

Captured with `tools/v0212_capture.sh --route cbd-gold --tag before --resolution both --costs 1`
at `beded05`, 12 frames, 0 failures, adapter `llvmpipe`. The same files are written by the runner
into `captures/v0212/before/`.

**Reproducibility check:** the command was run twice end-to-end. All 12 PNG SHA-256 values were
identical between the two runs (`diff` of `frames.sha256` empty), so on this machine, adapter and
warm-up the hashes are a usable comparison key — a hash change after a wave is a real pixel change,
not capture noise. A third capture of pose 05 at 1280×720 with `DISPLAY` unset (the runner's
`xvfb-run` branch, screen 1920×1080×24) reproduced the same hash
`23ac7a443c25d8c59b0dd10488233aa25e73200bf582ec7cbafeca7311b2965c`, so the pixels do not depend on
which X server held the window. That does **not** transfer to another GPU/backend: the manifest
records the adapter line precisely so a mismatch is visible instead of silent.

The five `--pass-costs` frames in `gpu/` (section 5.3) are also byte-identical to their pinned
counterparts, so enabling GPU timestamp queries did not perturb the pixels here. Those five stay
out of `frames.sha256` by policy (the runner cannot promise that on a real GPU with timer-driven
pacing), but the equality is checked and true at this baseline.

Host: 5 vCPU / 9 GB RAM, `llvmpipe (LLVM 19.1.7, 256 bits)` on Vulkan 1.4.309, window 1280×720 or
1920×1080 as recorded per frame, `--warmup 40`, quality `standard`.

Control-frame deltas, measured on the 1280×720 pairs (mean absolute channel difference):

| Pair | mean abs diff | max | pixels changed > 4 levels |
|---|---|---|---|
| pose 01 day vs night (20.5 h) | 63.465 | 220 | 100.0 % |
| pose 02 dry vs `--weather rain` | 2.635 | 77 | 28.5 % |

The night control clearly does its job. The wet control is **weak**: it changes 28.5 % of pixels
but only by ~2.6 levels on average, so "retain material differences when wet" cannot be judged
from this frame as captured. Plan §5's wet-asphalt evidence needs a pose with asphalt in the
foreground (the plaza is granite) and probably a later time of day; that is a U/R/T item, recorded
here rather than papered over.

### 5.1 Frames (fixed pose, time of day, weather, resolution, SHA-256)

| Pose | Kind | Res | tod / weather | frame_tris | draw batches | visible/world draws | SHA-256 |
|---|---|---|---|---|---|---|---|
| `01_monument_chaotianmen` | gold | 1280×720 | 13.5 / clear | 171364 | 151 | 158/725 | `da96c489ae4d4a5a2f1baf172cd61dfcf7097c453903bf81b70b2c86a4787e06` |
| `01_monument_chaotianmen` | gold | 1920×1080 | 13.5 / clear | 169270 | 143 | 149/725 | `8878f5c5ca94c0873709cdf411e97e63cc79454d3712545d950dca2aad806dd6` |
| `02_shop_street_linjiang` | gold | 1280×720 | 13.5 / clear | 154857 | 151 | 157/725 | `480b50ba79a7670bb8a5ba741fb10276cf3234664f538c8c682fbe58f506a1b4` |
| `02_shop_street_linjiang` | gold | 1920×1080 | 13.5 / clear | 142505 | 131 | 137/725 | `2d0391f412c1fbc0517f8ec82de20a34142b8594507d636a071598a70767defc` |
| `03_junction_wusi_youqing` | gold | 1280×720 | 13.5 / clear | 98958 | 97 | 103/725 | `d2376facdab7ce97dfc83e0e3a0386194e60329a871ba332d336b61f7aba64c4` |
| `03_junction_wusi_youqing` | gold | 1920×1080 | 13.5 / clear | 95037 | 86 | 92/725 | `2ed5e794ead87f9f8e17d6a0ff196f1e5378a0f9f78f170562950e833b5734f3` |
| `04_sloping_side_street` | gold | 1280×720 | 13.5 / clear | 169603 | 173 | 179/725 | `2b80e79a3cac68bb0a4f3ab656bf18190383d7b8b7ee7a629e67b71de8a5f7a9` |
| `04_sloping_side_street` | gold | 1920×1080 | 13.5 / clear | 165503 | 169 | 175/725 | `2f20ef89c3cc15c170c470f56b90360fc9630dcb432dcd46e51673d0f0d4c4d1` |
| `05_stacked_crossing_jiabin` | gold | 1280×720 | 13.5 / clear | 164988 | 136 | 137/725 | `23ac7a443c25d8c59b0dd10488233aa25e73200bf582ec7cbafeca7311b2965c` |
| `05_stacked_crossing_jiabin` | gold | 1920×1080 | 13.5 / clear | 163911 | 132 | 133/725 | `9e5a3c3cf5ea8d0d8f1578a7d308b2be88c948332cb690c8e2903b83089df268` |
| `01_monument_chaotianmen_night` | control | 1280×720 | 20.5 / clear | 171364 | 151 | 158/725 | `430b6e99b50986520e364778642d9591b1278155e4d85e89e107fa5c53cec273` |
| `02_shop_street_linjiang_wet` | control | 1280×720 | 13.5 / rain | 154857 | 151 | 157/725 | `6201522926d70113345344543a318a763e12221d3841bf718e84cb2eb7656106` |

### 5.2 Cost per pose (lavapipe, 1280×720, `standard`, 3 runs each)

| Pose | runs | frames reported | mean ms | p50 ms | p95 ms | p99 ms | visible/world draws |
|---|---|---|---|---|---|---|---|
| `01_monument_chaotianmen` | 3 | 119 | 449.16 | 396.25 | 428.54 | 1342.57 | 162/729 |
| `02_shop_street_linjiang` | 3 | 359 | 264.98 | 246.19 | 269.51 | 283.80 | 157/729 |
| `03_junction_wusi_youqing` | 3 | 359 | 262.88 | 242.70 | 266.77 | 283.50 | 103/729 |
| `04_sloping_side_street` | 3 | 359 | 246.05 | 226.74 | 248.41 | 264.98 | 179/729 |
| `05_stacked_crossing_jiabin` | 3 | 479 | 202.16 | 187.18 | 207.99 | 223.35 | 137/729 |

Median of the three run percentiles; `frames reported` is the largest 120-frame report window reached inside the 100 s wall-clock cap.

### 5.3 GPU pass costs (one `--pass-costs` capture per pose, 1280×720)

| Pose | total ms | shadow | world | gtao+bloom | composite | grade | volumetric | other |
|---|---|---|---|---|---|---|---|---|
| `01_monument_chaotianmen` | 356.76 | 44.56 | 252.84 | 28.87 | 11.42 | 14.59 | 4.00 | 0.48 |
| `02_shop_street_linjiang` | 227.57 | 31.36 | 122.70 | 43.10 | 11.49 | 14.49 | 4.00 | 0.43 |
| `03_junction_wusi_youqing` | 225.55 | 20.78 | 128.04 | 44.69 | 11.52 | 14.46 | 4.30 | 1.77 |
| `04_sloping_side_street` | 193.96 | 24.22 | 110.77 | 27.39 | 11.33 | 14.67 | 5.04 | 0.55 |
| `05_stacked_crossing_jiabin` | 180.51 | 5.92 | 98.64 | 27.23 | 11.53 | 13.79 | 22.93 | 0.48 |

## 6. How later waves are judged against this pack

1. **Suite**: `cargo test --locked --workspace` must stay at 966/0/1, or every changed count is
   explained in the handoff. A wave that edits generated geometry regenerates the three fixtures in
   §1.1 with the listed owner and says which.
2. **Ground ownership**: no section may end up with two surfaces from §2 (e.g. `cq_slice_streets`
   still drawn under a new `cq_roads` ribbon). The retirement is inside the accepted coverage mask
   only, and the walled-frame routes in rows 5–6 are preserved.
3. **Bindings**: after U+C land, `M` opens a centered map, `Z` opens the lobby, `Esc` closes the
   map without opening pause, lobby text entry still types, and editor `Ctrl+Z` still undoes. The
   three defects this baseline records (pause overlay leaks `M`/`Z`, `m` cannot be typed in the
   lobby, no `Z` hint anywhere) must be gone; `overview_roads` must no longer be 1.
4. **Pixels**: re-run `--tag after` at the same commit-scoped machine and compare
   `frames.sha256` and the pose table. Hash inequality is expected wherever a wave lands; the
   comparison is per pose and per role, not a single global hash.
5. **Costs**: compare `costs.json` summary per pose. Percentages are only meaningful when the
   adapter line matches; on this host that line is `llvmpipe`, which makes the comparison a
   regression *smoke* (did it get 10× slower?) rather than the plan's 10 % p95 gate.

## 7. Pack contents

Published to `$TRAE_USER_SHARED_PATH/agv2_0b6590a598fb75d867c1910c94966b14d4fe6dcb/v0212-baseline/`:

| File | Content |
|---|---|
| `BASELINE-REPORT.md` | this report |
| `pose-manifest-source.json` | `tools/v0212_poses.json` as committed (edit this to change poses) |
| `pose-manifest-resolved.json` | the poses actually captured, with per-frame hashes |
| `frames.sha256` | one SHA-256 line per captured frame |
| `capture-manifest.json` | commit, binary SHA-256, adapter, ICD, display, per-frame stats |
| `costs.json` | three cost runs per pose + the five GPU pass-cost captures |
| `frames/` | the seven 1280×720 frames (five gold + two controls) |
| `v0212_capture.sh`, `test_v0212_poses.py` | the runner and its pose-contract tests |

In the repository (not part of the commit unless asked): `docs/v0212-baseline.md`,
`tools/v0212_capture.sh`, `tools/v0212_poses.json`, `tools/tests/test_v0212_poses.py`, and the
29 MB capture tree at `captures/v0212/before/` (12 frames at both resolutions, the 5 GPU-cost
frames, every log). `captures/v0212/` is currently untracked; it is not added to `.gitignore` so a
later wave can decide whether the evidence belongs in history.

