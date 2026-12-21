# v0.2.12 Wave 1 — S: parcel to pavement (shopfronts at eye level)

Owner: S (Character Artist). Branch `v0212/shops`, cut from `origin/v0212/base`
(`2221b5e`). No push, no version bump, no `main.rs` change.

## 1. What shipped

| Path | Lines / size | SHA-256 |
| --- | --- | --- |
| `crates/GTCSA/src/city_chunks/cq_shopfronts.rs` | 3918 lines | `95ad409019afacbad0741284786a99b9cc8993c62f2a0647004deff331d70c08` |
| `tools/build_cq_shop_atlas.py` | 655 lines | `02146b007d89af6f387293c99ee6358c8d4caf376727f63e9ba4aaf6e16347dd` |
| `assets/textures/cq_shops/atlas.png` | 2048×2048 RGBA, 1 390 862 B | `b1b5f58c9a49411c401c4b8f0fcaea9c5d404aec499a6d7573505e7d419ff4cb` |
| `assets/textures/cq_shops/atlas_manifest.json` | 32 tiles, 31 glyphs | `dcb958d61ba2418a94cd00822125a9ae3e6e9af34b345ac5ee3dc49770db4b74` |
| `captures/v0212-shops/eye-row-fixture.png` | 1280×720 | `964858e0bac4daf252017684a43480e022ff82256cfa97dd9d8fc28501275b2f` |
| `captures/v0212-shops/eye-row-slope.png` | 1280×720 | `b049eab0e55714b85c8a021df28f5862b9af77c2f043729b26383af8ab06361e` |
| `captures/v0212-shops/eye-corner.png` | 1280×720 | `deb4ea50815d0e0e2ca2df27b1eef28d0931b0edf68feb1a529cb6fd3acd9706` |
| `captures/v0212-shops/capture_manifest.json` | poses + digests | `f9e957a6eadf394a0dff9f70a8dbc608704a58e04e11a169371dad9b035da210` |
| `crates/GTCSA/src/city_chunks/mod.rs` | +1 line (`pub mod cq_shopfronts;`) | host registration only |

The only edit outside S's own paths is that single `mod.rs` line: without it the
module cannot be compiled or tested at all. It is also listed as the exact host
registration request in §7 so C can re-point it during integration.

## 2. Behaviour

Entry point:

```rust
pub fn plan_shopfronts(document: &StreetDocument, options: &ShopOptions) -> ShopfrontPlan
```

`ShopfrontPlan` carries `bays`, `skips`, `doorways`, `signs`, `clear_paths`,
`corners` and `batches` (chunk + atlas tile + `CpuMesh`), plus
`digest_sha256()` for reload checks.

* **Frontage-first, never nearest XZ.** A bay exists only inside a
  `Frontage` interval on a `Walk` section. Every point comes from
  `Section::sample(station)`; the front plane sits at
  `width/2 − KERB_SETBACK_M` on the frontage's own side. Frontage stations are
  0..length and are converted to station0-based samples in one place
  (`abs_station`), so a clipped way resumes instead of restarting.
* **Skips are recorded, not silent** (`SkipReason`): `EmptyInterval`,
  `NotWalkable`, `UnmeasuredWidth` (null `width_m` is never guessed),
  `NoClearPath`, `ReservedHeroFacade`, `ReservedLandmark`,
  `UnderElevatedDeck`, `TooNarrow`, `MissingSignName`, `ThresholdTooHigh`,
  `StationOutOfRange`.
* **Elevated decks.** Before planning, each frontage's XZ band is tested against
  every `Road` envelope; a deck with 0.15 m…4.0 m headroom over the bay skips the
  whole frontage with the deck's id in the detail string. Nothing is placed by
  proximity.
* **Obstacles split the run** before bays are laid: site-plan entries, stairs,
  service gaps, poles and pits, plus contract `Door`, `TreePit`, `Crossing`,
  `SignalVisibility` and `Landmark` envelopes projected to stations. A lot's
  *own* `door:<lot>` reservation is a door bay, not an obstacle. Remnants
  shorter than 3 m merge across a narrow gap (≤0.9 m) so a 0.3 m pole becomes a
  pier instead of deleting a bay.
* **Bays 3–6 m.** `count = clamp(round(L/4.4), ceil(L/6), floor(L/3))`, equal
  division with ±4 % per-lot jitter, renormalised; a full 30 m row shows all four
  recipes.
* **Thresholds step.** `ShopBay` stores `deck_start/end`, `deck_low/high`,
  `slope`, `sill_y_m` and `plinth_low/high`. Non-door bays clamp their sill to
  `deck_high + 0.02…0.18`; the door bay uses the contract `door_y_m` lifted to the
  highest pavement in the bay, and `Doorway` records both (`sill_y_m` and
  `contract_door_y_m`) plus the resulting `step_m` (≤0.45 m or the lot is
  skipped). The kick plate is a wedge: `plinth_high_m ≤ 0.18 m` is the riser at
  the high side; `plinth_low_m` is the taller lower edge and is reported, not
  hidden.
* **Corners turn.** Frontages that reach a shared traversable node with ≥25°
  direction change at the same deck form a `CornerJoint`; the lexicographically
  smaller lot owns the return (wrap board + corner pier), the neighbour's board
  stops `CORNER_RETURN_M` (0.45 m) short. Collinear seams stay one row (no joint).
* **Four recipes** — `SmallEatery`, `ConvenienceShop`, `Pharmacy`,
  `ShutteredServiceBay` — differ in glazing tile, shutter, awning, blade sign and
  lit interior panel. Kit contents per bay: wedge kick plate, threshold band,
  side reveals, recessed glazing (0.30 m) with mullions, shop door + transom,
  interior depth card at 3.2 m with a lit ceiling panel, sign band with surround,
  optional awning and projecting blade, piers that wrap the corner.
* **Signs are sockets.** `SignSocket { no_collision: true, min_clearance_m }`;
  board and blade are `Band`/`Blade` and their surfaces have
  `policy().collides == false`. Blade bottom is 3.0 m above the floor and its
  0.62 m projection is inside the 1.8 m path.
* **Batching and policy.** Geometry is grouped by `(chunk, ShopSurface)` in a
  `BTreeMap`, so a chunk is one draw per atlas tile and the order is
  deterministic. `ShopSurface::policy()` marks only the hard kit surfaces
  (`roller_shutter`, `shutter_housing`, `kick_plate` → `HardPanel`) as
  destruction candidates; glazing, boards, awnings and interior cards get
  `None`.
* **Pedestrian band.** `CLEAR_PATH_MIN_M` = 1.8 m. The front plane is set back
  `KERB_SETBACK_M` (0.06 m) so the proud pier (+0.05 m) never eats the band;
  each row publishes a 4-point `ClearPathReservation` of `clear_zone_m` depth.

Fixture result (`streets_v012_fixture.json`, default options):
5 bays · 2 doorways · 9 sign sockets · 2 clear-path reservations · 29 batches ·
250 triangles · recipes present: `convenience_shop`, `shuttered_service_bay` ·
1 skip (`lot:cq:zhonghua-1209`, `empty_interval`).
Uphill row on `cz:zh:main-s`: sills 219.059 → 219.200 → 219.220 with plinth
risers 0.180 / 0.155 / 0.020 at the high side.

## 3. Shop kit atlas

`assets/textures/cq_shops/atlas.png` — 8×8 tiles of 256 px.
0–7 tenant boards, 8–15 tenant blades, 16–23 kit materials, 24–31 trim.
`ShopSurface` is the code contract and a test asserts the manifest and the code
agree tile-for-tile (ids, order, tenant names, glyph inventory, image digest).

Bays are 3–6 m; boards are 3.62 − 2.84 = 0.78 m tall inside the sign band,
0.16 m inset at bay ends, with a 0.26 m kick plate, 0.30 m glazing recess and a
1.05 m awning projection. These follow the municipal rule (below) that a
ground-floor board sits between the shop lintel and the first-floor sill and is
never wider than the tenancy.

## 4. Research, sources and licences

The manifest is `assets/textures/cq_shops/atlas_manifest.json`; every entry
records URL, licence and the exact bytes/regions used. No third-party photograph
is shipped, and no logo, wordmark or real tenant appears in the atlas.

| Source | Licence | Used for |
| --- | --- | --- |
| [重庆市户外招牌管理办法](https://cgj.cq.gov.cn/zwgk_173/fdzdgknr/lzyj/zffz/202611/t20261102_16336026.html) art. 11(1) | Official regulation; not a copyright work (PRC Copyright Law art. 5). Text paraphrased. | Board band between shop lintel and first-floor sill; board width ≤ tenancy width |
| same, art. 9(2) | as above | One lot may set a corner-wrapping sign → `CornerRole::Owner` |
| same, art. 14(4) | as above | Signs may not occupy the pavement → no-collision sockets above head height |
| `assets/textures/hk_surfaces/aged_enamel` (ambientCG PaintedMetal004) | CC0 1.0, ambientCG / Lennart Demes | Red enamel sheet → kick plate, board surround |
| `assets/textures/hk_facades/corrugated_roll_shutter` (CorrugatedSteel005) | CC0 1.0, ambientCG / Lennart Demes | Galvanised shutter steel |
| `assets/textures/hk_facades/terrazzo_podium_stone` (Terrazzo013) | CC0 1.0, ambientCG / Lennart Demes | Light terrazzo → pier stone, threshold, reveal tints |
| `assets/textures/hk_facades/sidewalk_paving_blocks` (PavingStones130) | CC0 1.0, ambientCG / Lennart Demes | Beige pavement block reference |
| `assets/textures/hk_facades/hk_mosaic_tile_cream` (Tiles093) | CC0 1.0, ambientCG / Lennart Demes | Dark stone mosaic → interior floor |
| Noto Sans CJK SC (Bold), face index 2 | SIL OFL 1.1 — rasterised glyphs only, font file not redistributed | 31 reviewed glyphs for the eight boards and blades |

Colour evidence is sampled from the central half of each committed CC0 albedo;
the manifest stores each source's SHA-256, rect and mean sRGB, so a reviewer can
re-derive every base tone.

**Negative results, recorded rather than papered over**

* `map_sources/chongqing/data/chongqing_osm_raw.json` (ODbL) contains nine
  `shop=mall` polygons and **no street-level shop points**, so it cannot evidence
  bay proportions. Real tenant names were not used.
* Wikimedia Commons and Openverse were unreachable from this sandbox (proxy
  allowlist); no CC0 photograph could be fetched or measured. Consequently no
  photograph is cited, and proportions rest on the regulation plus the plan's
  3–6 m design band — we do not claim a sourced numeric bay width.
* Two pack *names* are misleading and are labelled by what the pixels show:
  `hk_mosaic_tile_cream` is a dark stone (used for the interior floor) and
  `granite_retaining_wall` is red brick (not used at all).
* The historical map image is not traced, opened or referenced.

The eight tenants are authored fiction for this release, marked
`provenance: authored_fictional` in the manifest: 石阶小面, 梯坎便利, 雾都药房,
铁门五金, 半岛凉茶, 嘉陵杂货, 巷口裁缝, 渝都书局 (the last is the contract's
`n:shop:yudu`, so the fixture row renders exactly that name). Pinyin is reviewed
and printed on the boards.

## 5. Tests

`cargo test -p GTCSA --bin GTCSA cq_shopfronts` — **13 passed**.

| Test | Asserts |
| --- | --- |
| `apple_landmark_approach_is_reserved` | a frontage through the Apple platform is skipped `reserved_landmark`, and plans when the reservation is off |
| `fixture_frontages_fit_the_contract_interval` | bays tile 18..30 m exactly, widths in 3..6 m, one door, contract board used, non-empty batches, signs non-colliding |
| `uphill_thresholds_step_with_the_pavement` | sills never fall uphill, sill ≥ highest pavement + 2 cm, riser ≤ 18 cm, door step ≤ 45 cm, contract sill recorded |
| `plan_is_byte_stable_across_reload_and_frontage_order` | identical SHA-256 over bays + vertices + indices across a reload that reverses `frontages` and `sections` |
| `no_shop_under_an_elevated_deck` | a 0.4 m-headroom deck produces zero bays and one `under_elevated_deck` skip |
| `bays_follow_their_frontage_station_not_the_nearest_xz` | a decoy deck 1 m away / 4 m higher captures nothing; front plane stays on its own section |
| `corner_lots_turn_instead_of_fighting` | one joint, 90° turn, one `Owner` bay and one `Neighbour` bay |
| `four_recipes_appear_on_a_full_row` | a 30 m row shows all four recipes |
| `inaccessible_frontages_are_skipped_with_a_reason` | narrow / unmeasured / empty / drive-only frontages each record their own reason |
| `pedestrian_band_and_sign_clearance_are_kept` | ≥1.8 m reservations, board clearance ≥2.4 m, blade inside the path, risers ≤18 cm |
| `obstacles_split_the_row_and_narrow_gaps_are_absorbed` | no bay spans a 1.2 m building entry; a 0.3 m pole is absorbed |
| `atlas_manifest_matches_the_kit_contract` | tiles/ids/tenants/glyphs agree with code; shipped PNG matches `image_sha256` |
| `eye_height_captures` | renders the three 1280×720 frames (no-op unless `GTCSA_CQ_SHOP_CAPTURE=1`) |

Captures: `GTCSA_CQ_SHOP_CAPTURE=1 cargo test -p GTCSA --bin GTCSA cq_shopfronts::captures`.

## 6. Captures at 1280×720

All three are eye height (1.62 m), 2× supersampled, from
`cq_shopfronts::preview`, a CPU rasteriser over the kit's own vertex/index
buffers and the committed atlas.

* `eye-row-fixture.png` — the contract fixture row on `cz:zh:main-s`, three bays
  with the 渝都书局 board, mullions, door and stepped kick plates.
* `eye-row-slope.png` — a 24 m row at 4.2 %, six bays, four tenant boards, teal
  awning under the band, plinth steps climbing with the pavement.
* `eye-corner.png` — the L corner: owner wraps the return, neighbour board stops
  short, corner pier closes the reveal.

Poses, triangle counts and PNG digests are in `capture_manifest.json`.

## 7. Integration request for C (host)

```rust
// crates/GTCSA/src/city_chunks/mod.rs
pub mod cq_shopfronts;

// build (once the baked street document lands):
let options = cq_shopfronts::ShopOptions {
    reserved_hero_lots: apple_lots,            // whatever the Apple parcel ids become
    features: site_plan.features_for(&coverage), // entries, stairs, gaps, poles, pits
    ..Default::default()
};
let shops = cq_shopfronts::plan_shopfronts(&street_document, &options);

// each ShopBatch -> one material (CQ_SHOP_ATLAS) + one draw per chunk/tile.
// destruction: batch.surface.policy().destruction == Some(HardPanel) -> register
//   with the existing destruction system; collides == false -> skip collision.
// signs: plan.signs are lighting/culling sockets only, never colliders.
// clear path: plan.clear_paths must stay free of props/vehicles.
```

Two host obligations: register one albedo material for
`assets/textures/cq_shops/atlas.png` (sRGB, repeat/clamp per tile is baked into
UVs, so clamp is fine), and keep the atlas manifest next to the asset so
`atlas_manifest_matches_the_kit_contract` keeps passing.

## 8. Limits and notes

* **No GPU here.** This sandbox has no Vulkan ICD, no display and no C compiler;
  builds ran with a zig-cc shim. The shipped engine's `--screenshot` path could
  not run, so the frames are CPU renders of the generated geometry and atlas —
  layout, silhouette and colour evidence, **not** a GPU visual-parity verdict.
* **Rows are fixture + synthetic.** The baked Chongqing street document does not
  exist yet (V), so the row captures use the contract fixture plus test-only
  scenarios (24 m slope, L corner). The planner only reads `StreetDocument`.
* **The kit stops at the sign band** (`SIGN_BAND_TOP_M`). Upper floors, cornices
  and roofs remain F's facade work; the preview therefore shows sky above the
  boards.
* **Planned but not built here:** interior rooms (only a depth card), per-tenant
  door opening (a `Doorway` is reported, the leaf is decorative), glass breakage
  (glazing carries no destruction policy), and signage lighting (sockets only).
* **Pre-existing failure:** `city_chunks::walled_city::tests::shipped_cells_are_byte_identical`
  fails on the clean base `2221b5e` with this work stashed (verified), pinning a
  v0.2.8 digest of the 42 shipped cells. Not caused by this branch; full bin run
  is 818 passed, 1 failed, 1 ignored.
* No push, no version bump, no `CHANGELOG`/`README` edit.
