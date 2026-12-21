# v0.2.12 Wave 1 — map and input control sheet (owner U)

## Binding

| Context | Key | Result |
|---|---|---|
| Playing | `M` | Open the centered city map |
| Playing | `Z` | Open the multiplayer lobby (not in HUNT) |
| City map | `M` / `Esc` | Close the map |
| City map | `Z` | Absorbed; the map is the top layer |
| Lobby (browse) | `Z` / `Esc` | Close the lobby |
| Lobby (browse) | `M` | Absorbed; printable `m` never leaks to gameplay |
| Lobby (text field) | printable keys incl. `m` / `z` | Owned by the field |
| Lobby (text field) | `Esc` | Close the lobby |
| Menu / pause / journal / buy / editor | `M` / `Z` / `Esc` | Deferred to that layer |
| Anywhere with `Ctrl` | `Ctrl+Z` | Deferred to the editor undo |

The old small fixed-view toggle is retired.

## Ownership rule

`hud_view::reduce_map_key` is the only decision point. Both hosts pass
`pressed && !repeat && !modified`:

* the winit event path calls `hud_view::event_map_action` for modal map/lobby
  states and consumes the key (it does not feed `InputState`);
* the polled path calls `hud_view::poll_map_hotkeys`, whose `InputState` drops
  held-key repeats.

Therefore one physical press produces at most one `OpenMap` / `CloseMap` /
`OpenLobby` / `CloseLobby` action. The replay test is
`hud_view::tests::physical_key_replay_toggles_once_in_event_and_polled_paths`.

The host wiring is delivered as `docs/v0212-map-host.patch` (the only main.rs
change; apply by the host owner).

## Map layers

* Follow radar: nearby roads from the active city plus a current-street chip.
  The chip is fed by a tracker with a 1.8 m sidewalk margin, a 3 m switch
  margin and a 0.4 s hold; it clears itself in an unnamed alley, plaza or
  unmapped area.
* Candidate lookup is limited to the player's 128 m label cell plus its eight
  neighbours. The grid is baked once at load time.
* Centered map (`M`): 80% of the safe area, centred within one physical pixel,
  north-up, aspect-preserving letterbox, road-class widths, pedestrian paths,
  rivers, merged district tints, player facing, north arrow, legend,
  attribution and `M / ESC CLOSE`.
* Labels are ranked current → arterial → collector → local, fitted to
  low-curvature visible spans, kept upright, clamped away from the panel edge,
  the player icon, the badge and already-accepted text boxes. A second label is
  only allowed on a separated span of the same run. Static candidates are
  cached and only translated per frame.

## Text

* `name:zh` is used for the Chinese UI; `name:en` for the Latin UI.
* Only verified Latin spellings from
  `map_sources/chongqing/old_city/streets.geojson` are used. A name without a
  verified spelling falls back to the local name; no translation is invented.
* `minimap_data::VERIFIED_STREET_NAMES` is the runtime table and
  `hud_view::tests::hud_font_renders_every_needed_street_character` proves the
  HUD font stack resolves every needed character (including CJK). If a host
  lacks a CJK fallback, package an OFL glyph subset and extend `text.rs`.

## Attribution

`© OpenStreetMap contributors · ODbL 1.0` and
`Elevation © DLR e.V. 2010-2014 & © Airbus DS 2014-2018 · Copernicus DEM` are
drawn on the centered map and recorded in
`assets/maps/chongqing_cbd/ATTRIBUTION.md`.
