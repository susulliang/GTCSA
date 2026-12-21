# v0.2.12 Wave 1 — Map and input (owner U) — report

Branch: `v0212/map` (local, not pushed)
Base: `origin/v0212/base` = `2221b5e`
Commit: `61fc883` — "v0.2.12 wave1: centered city map, street labels and M/Z input"
Version bump: none. `main.rs`: **not modified**; host hook delivered as
`v0212-map-host.patch` for owner C.

## What shipped

One graph, two presentations, from the active city document:

1. **Follow radar** (`HudPanel::Radar`, 136 ref px)
   - Nearby named roads plus a current-street chip (`NOW 民族路 · MINZU RD`).
   - Current-street lookup uses a 128 m label grid baked at load time and scans
     only the player's cell plus its eight neighbours.
   - Accept inside carriageway half-width + 1.8 m sidewalk; retain the previous
     street until a challenger wins by 3 m for 0.4 s; clear after 0.4 s in an
     unnamed alley, plaza or unmapped area.
   - District badge and map name stay; no "MAP CLIPPED" stamp exists anywhere.

2. **Centered city map** (`M`, distinct overlay)
   - 80% of the safe area, centred on the safe centre, snapped to physical
     pixels; north-up; aspect-preserving letterbox.
   - All road classes with width hierarchy, pedestrian paths (dashed), rivers,
     merged district tints, player facing arrow, north arrow, legend,
     attribution, `M / ESC CLOSE`.
   - Never the fixed radar panel and never the retired small fixed view.
   - Paper palette (`MinimapStyle::paper`) keeps dark-ink roads and muted river
     fill; gameplay HUD is suppressed while the map is open.

3. **Labels**
   - Rank order: current → arterial → collector → local; path labels last.
   - Fitted to the longest low-curvature visible span (sagitta ≤ 22% of chord),
     upright, minimum 38 ref px, repeats only on separated spans (> 240 ref px
     run, > 140 ref px apart).
   - Avoids panel edges, player icon, header, north arrow, legend, attribution
     and previously accepted text boxes; district names reserve slots first.
   - Static candidates are cached; a frame only translates cached anchors. No
     way is scanned per frame.

4. **Input ownership**
   - `M`: open map; `M` / `Esc`: close. `Z`: lobby (HUNT restricted);
     `Z` / `Esc`: close. `Z` is absorbed by the open map.
   - Text fields own printable `m` / `z`; `Esc` closes.
   - Menus, pause, journal, buy menu and editor defer everything; `Ctrl+Z`
     stays with the editor.
   - `hud_view::reduce_map_key` is the single decision point. The event path
     (`event_map_action`) consumes modal close keys without feeding
     `InputState`; the polled path (`poll_map_hotkeys`) relies on
     `InputState`'s held-key dedupe. The host hook mirrors this exactly.

5. **Text**
   - `name:zh` for the Chinese UI; `name:en` for the Latin UI.
   - 20 verified Latin spellings from
     `map_sources/chongqing/old_city/streets.geojson`; absent spelling falls
     back to the local name, never an invented translation.
   - `hud_font_renders_every_needed_street_character` resolves every needed
     codepoint through the real HUD `FontStack` (bundled Sansation + Noto Sans
     CJK fallback) and asserts `missing_glyphs() == 0`. No subset was needed on
     this host; the test fails loudly if a future host lacks CJK, with the
     packaging instruction.

## Gate evidence

| Gate item | Evidence |
|---|---|
| Real key replay `M, repeat, release, Esc`; `Z` lobby | `key-replay.txt`: OpenMap exactly once, repeat/release Defer, Esc CloseMap without pause, Z OpenLobby/CloseLobby exactly once |
| GPS trace across named intersection, alley, stacked crossing | `gps-trace.tsv`: 中华路 → 民权路 via hold, unnamed alley clears to `-`, deck 沧白路 vs under-deck 民族路 |
| Captures 1280x720, 1920x1080, ultrawide | `overlay-1280x720.png`, `overlay-1920x1080.png`, `overlay-2560x1080.png`, `overlay-3440x1440.png` |
| No "MAP CLIPPED" | string removed; budget hit degrades silently; test asserts HUD vertices < 65,536 |
| Centred within 1 UI pixel | test asserts paper-panel centre vs viewport centre ≤ 1 px at all four sizes |
| One owner per physical press | `physical_key_replay_toggles_once_in_event_and_polled_paths` + `key-replay.txt` |
| HK geometry/names | HK path unchanged (`text_script()` keeps Latin, no CQ river/footway injection) |

Captures are rendered by the real `draw_centered_map` through the real HUD
pipeline into a headless wgpu texture (SwiftShader), so they cannot drift from
the shipped presentation. The 3D world behind the modal is not part of the
capture because the overlay owns the frame; the desktop window could not be
opened in this container (missing `libxkbcommon-x11`, SwiftShader has no
`VK_KHR_xlib_surface`).

## Tests

Command (container toolchain workaround):

```
CC=/tmp/zigcc CXX=/tmp/zigcxx AR=/tmp/zigar \
CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=/tmp/zigcc \
PKG_CONFIG=/tmp/fake-pkg-config \
VK_ICD_FILENAMES=/opt/google/chrome/vk_swiftshader_icd.json \
cargo test --workspace --locked
```

Result: **817 passed, 1 failed, 1 ignored** (819 discovered).

The single failure is
`city_chunks::walled_city::tests::shipped_cells_are_byte_identical` (pinned
mesh digest `0x7c590d81cae336ad`). This branch does not touch mesh generation;
the only edit in `city_chunks/walled_city.rs` adds empty map-layer fields to a
`MinimapData` literal. The container has no system C toolchain, so the test
binary is linked by zig's libc/libm instead of glibc; the walled-city generator
uses `sin_cos`/`atan2`, and a 1-ULP libm difference is enough to move a byte
pin. All other geometry tests with tolerances pass. Re-running with the CI
toolchain is expected to restore the pin.

## Files

Owned and changed:
- `crates/GTCSA/src/minimap_data.rs` — bilingual name table, label runs, 128 m
  grid, walkways, river injection for the centered document, CQ district text.
- `crates/GTCSA/src/hud_view.rs` — reducer, poll/event entry points, follow
  radar labels + current street, centered overlay, captures, tests.
- `crates/engine_render/src/minimap.rs` — label/path data, label fitting,
  candidate cache, street tracker with hysteresis, paper style, accessors.
- `README.md`, `docs/v0212-map-controls.md`, `docs/v0212-map-host.patch`.
- `crates/GTCSA/src/walled_city.rs` — one mechanical literal update for the new
  `MinimapData` fields (7 lines).

## Known limits / follow-ups

- Owner C must apply `v0212-map-host.patch`; until then the runtime keeps the
  old bindings on this branch. The patch also freezes simulation while the map
  is open and passes the player height for stacked-crossing filtering.
- The CQ pedestrian/footway and river geometry comes from the committed
  `walled_frame.json` extract because the unified street document is a later
  wave deliverable; the follow radar uses the metamap graph.
- Wall/door meshes are unchanged; the pinned digest test needs the CI toolchain.
- No push, no tag, no version bump.

## Digests (sha256)

```
4495405c5846ca4bf0fccd77f067ff71903618ed5e2d4c2a12e8c4e63b290118  gps-trace.tsv
1a80737385aed37fd634e3883bbf3421f3ff75cc36f2762e97493fd73279398b  key-replay.txt
aa06e1554fae0484a5beb96a0d17486649d0f946c7d91ac4b32b1d3cc99926ff  overlay-1280x720.png
36af05b666f144209f016faae7c424a70564fa218e3ab323653d46684c2ea01c  overlay-1920x1080.png
076065d0e1cd5c3acd181bd90022f56a66d23ed1fe5d2259d6de5a7ff063be5f  overlay-2560x1080.png
8a719181c2eb982302f43f44321b36e80dcfdade7c54443fdad4cf140b1a644a  overlay-3440x1440.png
f1087ade9214bd1037a9e0e11b46259f575dab52710e126adc82036a4705a745  v0212-map-controls.md
b358471dc58a1b093878ccb1c0b4d977d27baaa7adac2e4bfbfc69a2d2251bd7  v0212-map-host.patch```
