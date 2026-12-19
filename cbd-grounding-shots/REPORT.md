# Chongqing Jiefangbei CBD — grounding + reference-layout pass

Branch: `fix/cbd-grounding` · commit `f19cc94` · base `6fb6a03` (`origin/chongqing/playable`)

## 0. Repo state (important)

`origin/main` is still `30a0ec7` (2026-12-17) — the remote had **not** moved, so a
"pull latest main" is a no-op. The Chongqing CBD map is not on `main`: it lives
on `origin/chongqing/playable` (`6fb6a03`, +32 commits vs `main`). All work below
is based on that branch; `main` was not touched and nothing was pushed.

## 1. How the CBD map is defined

| Layer | Source |
|---|---|
| Map id / HUD label | `crates/GTCSA/src/city_chunks/geography_cq.rs` — `MAP_ID = "chongqing_cbd"`, `CQ_MAP_LABEL = "MAP · CHONGQING — JIEFANGBEI CBD"` |
| Road graph | `assets/maps/chongqing_cbd/metamap.json` (schema v3, 610 lanes / 292 nodes, embedded with `include_str!`) |
| Building lots | `assets/maps/chongqing_cbd/building_lots.json` (139 measured OSM footprints, 6×7 chunk grid, 768 × 896 m) |
| Frame / scale | 1 unit = 1 m; `+x` east, `+z` south; river surface = 0 m (`y = elevation − 168 m`); monument at `(352.8, 696.7)` |
| Material table | `build_hk_city_map` in `city_chunks/mod.rs`: 7 facade families + carriageway + paving = 9 CQ materials |
| Meshing | `geography_cq::chunk_plans()` → per-chunk facade batches + HLOD, drawn at `Mat4::IDENTITY` (world-space) |

## 2. Grounding audit (baseline `6fb6a03`)

Full 139-row table: `grounding_audit_baseline.md` (columns: id, name, x, z, chunk
plate y, parcel grade y, delta, height, osm_id, height source).

Summary: **120/139 lots deviated > 3 m**, 112 were buried and 8 floated.

Root causes, all in `geography_cq.rs` at the baseline commit:

1. **Chunk plate instead of parcel grade** — `chunk_ground_y()` used the lowest
   road node in a 128 m chunk (0–133 m), so a lot's base was the chunk minimum,
   not its measured `support_level_m`. Worst case `(451.7, 209.4)`: plate 4.47 m
   vs grade 88.5 m → façade buried **84.0 m**.
2. **Plaza pin leaked into whole chunks** — `chunk_overlaps_plaza()` pinned chunks
   `(2,5)` and `(3,5)` to the 81 m deck, burying 凯悦 `(504.3, 747.3)` (grade
   113.6 m, −32.6 m) and 扬子岛酒店 `(443.7, 686.7)` (−29.7 m).
3. **No per-lot Y** — `LotSpec` has no height field and every lot in a chunk
   shared one base; intra-chunk relief up to ~60 m was lost.
4. **One flat quad per chunk** with no vertical walls — the plate edges are the
   cliffs visible in the report screenshot.
5. **Datum inconsistency** — nodes/lots use `elev − 168 − bias`, but
   `PLAZA_DECK_Y = 249 − 168 = 81` omitted the bias.
6. **No foundation geometry** — any base/grade mismatch was a visible gap or a
   buried façade with nothing in between.

Floating lots (delta > 0, base above grade):

| name | x | z | delta |
|---|---:|---:|---:|
| 韩国光复军总司令部旧址 | 576.0 | 851.8 | +28.27 |
| 半岛国际大厦 | 614.4 | 806.6 | +21.17 |
| 重庆时代广场 | 353.3 | 595.0 | +11.54 |
| (unnamed, 846586986) | 637.9 | 429.9 | +10.76 |
| (unnamed, 704026253) | 114.7 | 719.2 | +10.51 |
| (unnamed, 809713458) | 630.6 | 320.4 | +5.66 |
| (unnamed, 704006918) | 27.9 | 539.4 | +3.22 |
| A栋 | 76.6 | 766.4 | +3.21 |

Deepest burials: `(451.7, 209.4) −84.03`, `(433.9, 242.0) −82.43`,
`(212.3, 651.5) −81.80`, `(350.9, 235.4) −78.19`, `(392.7, 224.3) −77.03`,
`(296.6, 242.2) −76.39`.

## 3. Fix (grounding by construction)

* **Height field** `terrain_y(x, z)` — 8 m grid (97 × 113) from inverse-distance
  samples of every parcel's `support_level_m` (weight 1, soft 144) and every road
  node (weight 6, soft 900), three 3×3 relaxation passes, then the surveyed
  plaza deck (`249 m ASL − 0.06`) and the sunken 国泰 court (`deck − 6 m`) with
  18 m / 7 m rim blends. Bilinear at query time.
* **Per-lot base** `lot_base_y()` = *highest* terrain under the four footprint
  corners + 0.02 m; `lot_foot_bottom()` = *lowest* corner − 0.35 m. `chunk_plans`
  emits a foundation skirt from the bottom to the slab in the lot's own facade
  batch, then the tower and the 4.2 m podium. A base can never sit below the
  ground, and the skirt always reaches it.
* **Collision** — the per-chunk ground boxes are replaced by one terrain trimesh
  (`terrain_trimesh()`, installed in `main.rs` next to the expansion colliders).
  Ground box count 36 → 0; backstop 1.
* **Ground mesh** — continuous terrain + plaza paving strips (pit stays a real
  opening) + 4-border cut-bank skirt down to `y = −8`, so the slice no longer
  reads as a card over the sky.

Result: **139/139 lots meet the terrain, 0 gaps**. Largest skirt is 27.96 m
(洪崖洞, a cliff stack); next largest 19.7 m `(17.3, 349.2)`, 19.2 m 国泰广场.
This is the honest remaining shape of the relief — the ground is a slope, so a
large footprint needs a retaining skirt on its downhill side; nothing floats or
sinks.

Invariants added as tests: `every_building_base_meets_the_terrain`,
`terrain_field_has_no_chunk_cliffs`, `moved_landmarks_stand_clear_of_the_carriageway`,
`reference_layout_is_applied_to_the_document`.

## 4. Reference layout deltas

Reference: `Screenshot 2026-12-19 at 21.19.05.png`, read at 0.5 m/px with the
monument at the centre (up = Chaotianmen, left = Linjiangmen, down = Jiaochangkou).

Applied:

| block | from | to | delta |
|---|---|---:|---|
| 新华国际 / Xinhua International | (295.5, 845.1) | (400.0, 845.0) | +104.5 m E; bearing 201° → 162°, 160 → 156 m |
| 重百大楼 / Cbest Building | unnamed row (262.9, 701.0) | same footprint, named | — |
| 八一 / 民族 / 五一 / 中华 / 五四 roads | OSM corridors | unchanged geometry, now drawn | — |

Retained deltas (measured, with the blocking reason — also encoded in
`CQ_LAYOUT_RETAINED`):

| block | current | reference | why retained |
|---|---|---|---|
| 重庆时代广场 / Times Plaza | (353.3, 595.0) | (338.3, 592.7) | 15 m, inside plan tolerance |
| 重庆大都会广场 / Metropolis | (541.9, 645.8) | (544.8, 580.2) | 66 m; 182 × 88 m measured mall, north edge already on the anchor |
| 凯悦解放碑 / Hyatt Regency | (504.3, 747.3) | (537.3, 675.2) | 82 m; target lies inside 大都会 / 威斯汀 measured footprints |
| 重庆环球金融中心 / WFC | (434.5, 495.7) | (259.8, 485.2) | 175 m; reference label is clipped at the frame edge, survey 22°/215 m is the verified WFC |
| Apple Jiefangbei | (314.0, 664.0) | (194.8, 625.2) | 120 m; the store is the sunken 国泰 court feature inside the plaza |
| 重庆世界贸易中心 / WTC | (108.7, 626.6) | (109.8, 902.7) | 276 m; reference label is clipped at the SW edge, real tower is ~570 m SSW (outside the 896 m slice), 82 × 85 m footprint cannot be fitted over the named SW block |

Streets: carriageways are now meshed from the OSM graph at the documented
`CQ_STREETS` widths — 民族路 30 m, 邹容路 30 m, 民权路 22 m, 八一路 22 m,
民生路 16 m, 五一路 24 m, 中华路 24 m, 五四路 18 m. Build: 23,528 verts /
11,764 tris, one draw, `cq_old_tiles` reused as wet asphalt (no new texture).

## 5. Facade inventory (for the parallel facade pass)

Slot order in `facade_materials` (CQ): `[0..7]` = facade families, `[7]` =
carriageway, `[8]` = paving. All textures are under
`assets/maps/chongqing_cbd/textures/<family>/` with `albedo`, `normal`, `rough`.

| slot | family dir | batch tag (`FacadeMaterial`) | albedo | normal | rough | building type / use |
|---:|---|---|---|---|---|---|
| 0 | `cq_board_concrete` | `BrutalistBoardConcrete` | 1024×512 | 1024×512 | 512×256 | plaza-ring retail / low-rise board concrete |
| 1 | `cq_old_tiles` | `HkMosaicTileTeal` | 1024² | 1024² | 512² | mid/low infill tiles; **also reused as asphalt** |
| 2 | `cq_office_grid` | `OfficeConcreteGrid` | 1024² | 1024² | 512² | 英利 / WTC / 新华 + 90–150 m offices |
| 3 | `cq_curtain_glass` | `CurtainGlassModern` | 1024² | 1024² | 512² | WFC + towers ≥ 150 m |
| 4 | `cq_glass_warm_night` | `CurtainGlassWarm` | 1024² | 1024² | 512² | taller towers, alternating glass |
| 5 | `ph_rect_facade_tiles` | `HkMosaicTileCream` | 1024² | 1024² | 512² | 大都会 + 90 m band |
| 6 | `ph_concrete_tile_facade` | `CorrugatedRollShutter` | 1024² | 1024² | 512² | 时代广场 + low band |
| — | `cq_plaza_granite` (last slot) | paving | 512² | 512² | 512² | terrain + 解放碑 deck |
| — | `cq_old_tiles` (slot 7) | carriageway | 1024² | 1024² | 512² | streets |

Note: the batch-tag names are **registration slots**, not descriptions — e.g.
family 0 (`cq_board_concrete`) is tagged `BrutalistBoardConcrete` and family 1
(`cq_old_tiles`) is tagged `HkMosaicTileTeal`; `material_index_for_tag` maps
tag → slot 1:1.

Assignment rule (`facade_family()`): WFC → glass; 英利 / WTC / 新华 → office
grid; 时代广场 → concrete tile; 大都会 → rect tiles; ≥ 150 m → glass families;
plaza ring (≤ 95 m) → board concrete / tiles; 90–150 m → office grid / rect
tiles. `archetype` does **not** drive CQ facades.

Landmark/prop families (all 256×256 albedo/normal/rough unless noted):
`cq_monument_stone`, `cq_plaza_terracotta`, `cq_apple_glass`, `cq_apple_metal`,
`cq_led_cyan`, `cq_led_amber`, `cq_led_red`, `cq_plaza_hedge`, `cq_tree_bark`,
`cq_tree_foliage`, `cq_lamp_enamel`; `cq_paving_hex` 1024² (512² rough);
`cq_stained_concrete` 1024² (512² rough, currently unused by the CBD draw).

**No facade texture was authored or rethemed by this pass.**

## 6. Verification

* `cargo fmt --all -- --check` clean.
* `cargo test -p GTCSA city_chunks::geography_cq`: 34/34.
* `cargo test -p GTCSA`: 743 passed, 1 ignored.
* `cargo test --workspace`: 886 passed total (743 + 15 + 6 + 20 + 24 + 71 + 4 + 3).
* GPU: this host has no hardware GPU; the engine ran through Mesa
  **lavapipe/llvmpipe** under Xvfb `:99` (`--map chongqing_cbd`, Vulkan ICD
  default). ~20–40 s per 1280×720 frame, so all captures are software-rendered.
  Audio is likewise absent.
* In-engine captures (1280×720, in `cbd-grounding-shots/` and copied here):
  * `overview_noon.png` / `plan_noon.png` — reference-oriented overview
    (camera at `(240,560,940)` looking at `(352.8,60,690)`; up = Chaotianmen).
  * `overview_sunset.png` — same frame at the scene's 17.9 h.
  * `spawn.png` — the reported viewpoint; tower bases meet the plaza, no hover.
  * `street_wusi.png` — 五四路 at eye level: asphalt ribbon, terrain verge and
    building bases in contact.
  * `overview_noon.png` etc. show the street grid around the plaza; heavy
    atmospheric haze beyond ~400 m is the map's authored mist band, not a
    geometry gap.

## 7. Deliverables

Shared directory:
`/trae/shared/agv2_d67031c7aabbb7fd8bc193ebc50842178f275e86/cbd-grounding/`

| file | size | sha256 |
|---|---:|---|
| `cbd-grounding.bundle` (thin, prerequisite `6fb6a03`) | 14 KB | `c0f1b9ec454f30853064ff89f22a3a9c782608b39a0e2b4720fefaa2e1da991e` |
| `cbd-grounding.patch` (same commit as a mailbox patch) | 56 KB | `2aa190c9af86512140f1b433c6a3514e231be6f8c6faaa982d5558b439ca91ed` |
| `grounding_audit_baseline.md` | 14 KB | — |
| `overview_noon.png`, `plan_noon.png`, `overview_sunset.png`, `spawn.png`, `street_wusi.png` | ~1.4 MB each | — |

The full branch bundle was rejected as a handoff: it is 557 MB because the
branch carries the 475 MB `assets/` history. The thin bundle contains only
`6fb6a03..fix/cbd-grounding`; apply it on top of `origin/chongqing/playable`, or
use the patch:

```
git fetch /path/cbd-grounding.bundle fix/cbd-grounding
# or
git am cbd-grounding.patch
```

Mirror configuration used for apt/cargo on this host is local-only
(`/etc/apt/...`, `~/.cargo/config.toml`) and is **not** part of the commit.
