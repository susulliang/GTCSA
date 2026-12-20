# v0.2.8 — Street-prop and paving pass, 解放碑 CBD

**Branch** `v028-cq-props` **Commit** `5d6794c` (single commit on top of `ac4c75f`)
**Base** `ac4c75f` = `origin/main` at fetch time (verified with `git rev-parse HEAD` before branching)
**Files touched** `crates/GTCSA/src/city_chunks/geography_cq.rs` (+856/−305 total diff, 2 files), `crates/GTCSA/src/city_chunks/cbd_demolition.rs`
**Not pushed.** No changes outside `geography_cq.rs` and the prop/material file, so the parallel foliage pass merges cleanly.

---

## 1. What was replaced

| Element | Before | After |
| --- | --- | --- |
| Street lamps | tapered pole + 5 white emissive globes per post | granite plinth, dark cast-iron post, 4 curved arms, **5 bell shades** (4 on arms + 1 crown) |
| Plaza ground | flat deck + two families of 0.44 m diagonal strips (read as painted tiles) | **2.2 × 1.4 m granite slabs**, running bond, 45 mm open joints, darker course every 5th row, border course |
| Monument | fat 2.12 m shaft, dark band at 18.82, 2.7 m open gallery with a 3.12 m slab roof, 3.2 m dome on a 2.42 m base | slender 1.86 m shaft, band at 19.42 right under the crown, gallery removed, squat 2.3 m dome on a 2.02 m base, narrow lantern |

## 2. Reading the reference photo

Silhouette traced from the screenshot (`Screenshot 2026-12-20 at 11.55.12.png`, 1824 × 1002) by thresholding the monument against the hazy sky and measuring the contiguous run per row:

- **Monument** (crown crop): shaft edges are near-parallel; the clock stage is a single band sitting **immediately under** a two-step moulding; the dome is **squat** (height ≈ 1.15 × radius) and only ~1.1 × the shaft width; above it a small lantern and a thin needle. No gallery, no wide roof.
  Ratios used: plinth/shaft ≈ 1.45, dome/shaft ≈ 1.1, crown = cornice + 1.7 m band + dome + lantern + mast, total preserved at 27.5 m.
- **Lamps** (left lamp crop): dark cast-iron post with a stepped base, four arms leaving the head, curving up and out, each ending in a **downward-flaring bell** (tall cone, not a sphere), plus a crown bell on top; head at roughly 2.5 × player height.
- **Paving** (ground crop): large rectangular slabs in a running bond, thin dark joints, broad darker diagonal inlay bands crossing the square.

## 3. Geometry as built

### 3.1 Lamps — `street_parts()` / `push_lamp()`
- 8 posts on the existing 27 m ring (`LAMP_COUNT`, `LAMP_RING_R_M`), Ø 0.76 m granite plinth, iron pedestal Ø 0.44→0.30, post Ø 0.19 flat-to-flat, hub at 3.52–3.66 m.
- Arms: 6 chained square bars each (`prop_bar`), r 0.08 → 0.92 m, y 3.58 → 4.02 m (upward parabola) — the photo's curve without a spline.
- Bells: 5 per post, tall cones 0.54 m high over a 0.54 m mouth, mouth 3.34 m above the deck, crown bell 3.90–4.30 m.
- Total height **4.55 m** to the finial (`LAMP_HEIGHT_M`); bells hang well above the 1.7 m eye line, matching the photo's scale against pedestrians.
- Cost: iron 2,816 tris, glass 3,264 tris, plinths 256 tris for all eight posts.

### 3.2 Paving — `paving_parts()`
- Module 2.2 × 1.4 m (`PAVING_SLAB_U_M/V_M`), joint 45 mm (`PAVING_JOINT_M`), slab top 18 mm above the plaza deck (`PAVING_LIFT_M`) — the deck plate stays the walkable collider and acts as the joint bed, so joints read as recessed shadow lines.
- Grid runs in the rotated frame (30°, `STREET_CROSS_ROTATION_DEG`), running bond, clipped against the plaza rectangle by a convex XZ clip (`clip_poly_xz`), so boundary slabs are cut instead of leaving a ragged edge.
- Skips the sunken 国泰 court (expanded 1.5 m) and the monument footprint (< 4.4 m).
- Three granite tones by archetype: **light** 0.76, **course band** 0.58 every 5th row, **border** 0.44 in the outer 2.4 m.
- **3,215 slabs / 12,863 verts / 6,427 tris**, `no_shadow`.
- Reuses `cq_monument_granite` (plain speckled granite) rather than `cq_plaza_granite`, whose albedo carries a baked 4 × 4 tile grid that drew a second, finer joint pattern across the slabs at any UV scale.
- The terracotta ring was raised 8 mm above the slabs so the inlay stays visible.

### 3.3 Monument — `monument_meshes()`
| | Before | After |
| --- | --- | --- |
| Base steps | 4.20 / 3.90 / 3.62 / 3.30 | 3.90 / 3.62 / 3.36 / 3.06 |
| Plinth apothem | 2.86 (1.35 × shaft) | 2.66 (1.43 × shaft) |
| Shaft | 3.24–18.60 @ 2.12 | **3.10–19.30 @ 1.86** (−12 %) |
| Clock band | 18.82–21.20 @ 2.48 | **19.42–21.10 @ 2.02**, faces look at 20.26, dial r 0.64 |
| Gallery | 2.20–23.92, 8 posts + 3 rails + roof to 3.12 | **removed**, replaced by two stone mouldings 21.10–21.36 |
| Dome | 23.92–26.54, base 2.42, apex 0.30 | **21.36–23.66, base 2.02, apex 0.32** (height ≈ 1.15 R) |
| Lantern | 26.54–26.98, drum 0.36 | 23.66–24.26, drum 0.26, eave 0.34 |
| Spike tip | 27.50 | 27.50 (unchanged) |

`clock_face()` gained a `dial_r` argument so the bezel, ticks and hands scale with the shorter band instead of overflowing it.

## 4. Materials per surface

| Surface | Texture family | `MaterialKind` | rough / metal | Tint | Demolition label | Threshold |
| --- | --- | --- | --- | --- | --- | --- |
| Lamp post, arms, hangers, finial | `cq_painted_metal` | Metal | 0.40 / 0.82 | 0.30, 0.31, 0.32 | `painted_metal` (DentAndSpark) | 28 |
| Bell shades | `cq_lamp_enamel` | Glass | 0.26 / 0.0 | 1.95, 1.58, 1.10 (warm, emissive) | `lamp_shade_glass` (Shatter) | 8 |
| Lamp plinth | `cq_plaza_granite` | Stone | 0.80 / 0.0 | 0.52, 0.51, 0.49 | `plaza_stone` | 48 |
| Paving slabs (3 tones) | `cq_monument_granite` | Stone | 0.62 / 0.0 | 0.76 / 0.58 / 0.44 | `granite_stone` | 52 |

Only the bell glass emits (`max(tint − 1.4, 0)` in `pbr.wgsl`); every other new surface is non-emissive. No new texture families were added — the three families already ship albedo/normal/rough packs, which keeps the packed `assets/` size unchanged and avoids a `procedural_manifest.json` rewrite.

## 5. Destruction wiring

`landmark_props()` → `slice.landmark_props` → `mod.rs` registers one `DestructibleBatch` + collider per textured prop through `cbd_demolition::for_prop_texture`. The six new draws therefore join the live path automatically; this pass made their policies explicit:

- doc table extended with the four rows above, plus comments at each match arm;
- `cbd_demolition.rs` now names the lamp shades (`lamp_shade_glass`) and the granite (`granite_stone`) so the registration log identifies them.

**New test** `a_rifle_burst_breaks_every_street_prop` builds each real prop mesh into a batch with its policy and fires the AK-47 round (`12.5` damage, `2.6` penetration, `0.065 m` carve) into the face the player sees:

- asserts a collider exists and `thin_shell` is kept for all six props;
- iron post opens on **round 2**, bell glass on **round 1**, granite plinth on **round 4**;
- paving slabs: after three rounds the slab mesh is **carved** (triangle count grows) and **throws granite shards**, and `has_hole` stays false.

Paving caveat, by design: `apply_impact` treats any surface with `|normal.y| > 0.72` as floor/roof and refuses to breach it (`is_floor_or_roof`), so a slab craters but never opens a hole the player could fall through. The hollow-shell limitation is unchanged everywhere.

## 6. Verification

Environment installed for this run (host only, no repo change): `xvfb mesa-vulkan-drivers libvulkan-dev vulkan-tools libdbus-1-dev libasound2-dev libxkbcommon-dev libxkbcommon-x11-0 libwayland-dev libx11-xcb1 libxcursor1 libxi6 libxrandr2 libxinerama1 libudev-dev pkg-config cmake`. apt/cargo were pointed at mainland mirrors (`mirrors.tuna.tsinghua.edu.cn`, TUNA crates) via `/etc/apt/apt.conf.d/99trae-proxy` and `~/.cargo/config.toml` — both outside the repository and **not committed**.

| Check | Command | Result |
| --- | --- | --- |
| Format | `rustfmt --edition 2024 --check` on the two touched files | clean |
| Workspace suite | `cargo test --locked --workspace` | **756 passed, 1 failed, 1 ignored** |
| Build | `cargo build --locked --release -p GTCSA --bin GTCSA` | ok, binary at `target/release/GTCSA` |
| Captures | lavapipe + Xvfb, `--quality standard --tod 17.9 --warmup 40`, 1280×720 | 9 poses before / 9 poses after |

The single failure is **pre-existing at `ac4c75f` and unrelated**: `menu::tests::digit_shortcuts_select_and_activate_entries` (`menu.rs:691`, `left: StartSinglePlayer(BombDefusal) right: None`). Reproduced on a clean `git worktree` of `ac4c75f` before any edit; left untouched to keep this pass scoped.

Note on `cargo fmt`: `cargo fmt --all` rewrites `crates/GTCSA/src/modes/gta.rs`, which is **already not rustfmt-clean at `ac4c75f`** (`rustfmt --check` on the committed file fails). That drift was reverted so the diff stays inside the two files of this pass.

### Before / after, monument view at sunset
`--cam-pos 376,88,730 --look-at 352.8,100,696.7 --tod 17.9` (the pose used by `tools/cq_facade_capture.sh`):

- shaft reads slender, the dark clock band sits directly under the crown, the dome is small with a lantern and a needle, and the wide gallery hat is gone;
- lamps read as dark posts with warm bell clusters instead of white globes;
- the square reads as large slabs with joints, a diagonal course band and a border course.

## 7. Bundle contents (exact paths, sha256)

Root `/trae/shared/agv2_b68f00bd566b9edca603a4235e77ad834e7948e3/v028-props/` (18 MB total):

| Path | Bytes | sha256 |
| --- | --- | --- |
| `v028-cq-props.patch` | 59,507 | `e086c38a35657292504b43b4cc44c81c4a86cb2959417759387ab402b214ed0b` |
| `contact-sheet.png` | 2,689,696 | `20cea77988880faad108759798257a517201fe55e1818be216a1ba6abb1b25d7` |
| `before/monument.png` | 1,613,211 | `a594fb1f7670b8df07860e68cd2bb11564a745fe5206ec7791bf723c5f2bc5cb` |
| `before/reference.png` | 1,555,904 | `2d270ad075bbd6359a57f7ae8f8ef8fec0e31b2a493f24f07d02ebddf745d62b` |
| `before/plaza.png` | 1,568,730 | `edd0771cf493b40967ecce4106c54fa4ef52aaafaf180bbb6a9f01bfe6eea459` |
| `before/lamp_closeup.png` | 1,542,624 | `ea6e9dcca884b15eaaedf7457900aa49d17cde03c3926691e97eaaf2320c3016` |
| `before/paving_closeup.png` | 1,477,498 | `3d5ee9cc5a33042b191e00893fe0a9b9ff94c1825dd13ee075b81b4ca962b4bf` |
| `after/monument.png` | 1,612,429 | `e695c7dbaaa9a00043687f7adfee1df64c2b3b5253fb9154435395b7c52b9842` |
| `after/reference.png` | 1,602,150 | `f0c03942500051274f9e38fcc94589da9ee796d7d76ffd018a077eddd74e1872` |
| `after/plaza.png` | 1,588,270 | `da8598c9319baf6a986b945f08eb9d3d4f873aaee144c103320a6a80ad50c1e8` |
| `after/lamp_closeup.png` | 1,557,183 | `03c87efa6f4b6ef86baf3f5d60834035ad78b4868507edca8967915d1e46d422` |
| `after/paving_closeup.png` | 1,674,585 | `20ad5bfb27896d86467bad7cf498ab6c0492797496fc52340b34aed155c15185` |
| `REPORT-v0.2.8-cq-props.md` | this file | see `manifest.json` |

Also in the workspace (not in this bundle, full 9-pose set both tags): `captures/v028-props/{before,after}/` — `plaza`, `skyline`, `reference`, `monument`, `columns`, `tower_bronze`, `tower_teal` plus the two close-ups. `captures/v028-props/contact-sheet.png` is the same sheet shipped here.

## 8. Reproduce

```bash
# from the repository root, on branch v028-cq-props
cargo build --locked --release -p GTCSA --bin GTCSA

# full pose set (7 frames), twice: once on ac4c75f, once on the pass
tools/cq_facade_capture.sh --out captures/v028-props/before --tag before
tools/cq_facade_capture.sh --out captures/v028-props/after  --tag after

# close-ups used in this report
export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json
xvfb-run -a --server-args="-screen 0 1280x720x24" ./target/release/GTCSA \
  --map chongqing_cbd --quality standard --screenshot captures/v028-props/after/lamp_closeup.png \
  --screenshot-size 1280x720 --warmup 40 --tod 17.9 \
  --cam-pos 383,84,713 --look-at 377.8,86.0,707.0
xvfb-run -a --server-args="-screen 0 1280x720x24" ./target/release/GTCSA \
  --map chongqing_cbd --quality standard --screenshot captures/v028-props/after/paving_closeup.png \
  --screenshot-size 1280x720 --warmup 40 --tod 17.9 \
  --cam-pos 352.8,82.2,706 --look-at 352.8,81.35,690
```

## 9. Known limits

- Hollow-shell: a breached prop only opens its visible skin, unchanged by this pass.
- Paving never breaches (engine floor rule); it dents and throws shards only.
- The paving lip is 18 mm above the walkable deck, so feet sink by that amount — invisible at eye height, and it keeps one walkable collider instead of a second floor.
- Captures are lavapipe software Vulkan under Xvfb, so shading is indicative, not GPU parity.
- The foliage rebuild is a separate module; nothing here touches it.
