# Walled old city — dataset and integration plan (v0.2.9 research)

Base: `origin/main` = `b1f9680` (`release: v0.2.8`). Branch: `research/v028-old-city`.
This pass produces a georeferenced vector dataset, a review drawing and this plan.
**No gameplay, renderer, asset or map-runtime code is touched.**

Deliverables in this directory:

| File | What it is |
|---|---|
| `wall.geojson` | wall circuit (closed LineString) + 17 gates as named Points |
| `streets.geojson` | 20 main streets inside the wall, clipped to the circuit |
| `rivers.geojson` | Yangtze and Jialing shorelines that edge the city |
| `old-city.svg` | review rendering of the three layers (metres, north-up) |
| `old-city.png` | the same drawing as a raster preview |
| `stats.json` | the census quoted below |
| `sources.md` | every source, its licence and what it contributes |
| `build_old_city.py` | deterministic generator (no network) |
| `raw/` | the Overpass extracts the generator reads (ODbL) |

---

## 1. Summary

The walled city between 朝天门 and 通远门 reconstructs to **2.39 km² inside a
6,545 m circuit** (documented Ming–Qing length 8,720 m; 4,364 m still standing), with
**17 gates** — 9 open, 8 closed. In the runtime slice's frame that is a
**2,299 m × 1,914 m** footprint, **183 chunks** at the current 128 m edge (42 shipped +
141 new), **225 street blocks**, and **626 measured OSM buildings**.

The shipped Chongqing slice covers **0.57 km² of it (23.7 %)** and holds 3 of the 17
gates. Everything from 东水门 eastward to 朝天门 and everything south of 太平门 is
outside the current window.

---

## 2. Georeferencing

### 2.1 Frame

Coordinates are **WGS84 lon/lat (EPSG:4326)**. The generator works in the frame the
runtime already uses, so nothing has to be re-projected to be consumed:

```
x_m = (lon - 106.575) * 96898.57 + 512      # +x east
z_m = (29.571 - lat) * 110845.24 - 512      # +z south
```

Those are exactly the constants the shipped slice publishes in
`assets/maps/chongqing_cbd/metamap.json → projection` and that
[geography_cq.rs](file:///workspace/GTCSA-789t1rct/crates/GTCSA/src/city_chunks/geography_cq.rs#L57-L74)
compiles in. The frame was **verified, not assumed**: the CQ monument constants
`MONUMENT_X = 352.8`, `MONUMENT_Z = 696.7` invert to 106.57336 E / 29.56009 N, and OSM's
`抗战胜利纪功碑暨人民解放纪念碑` way 589752618 sits at 106.57336 E / 29.56010 N — agreement
inside 1 m. The local scale factors are therefore good to ~1 m over the 2 km of interest.

### 2.2 Control points

Gates are the control points, graded by evidence (`sources.md` §1):

| grade | count | what it means |
|---|---|---|
| `surveyed` | 8 | an OSM element tagged as the gate itself (`historic=city_gate`, `historic=archaeological_site`): 东水门, 太平门, 人和门, 储奇门, 金紫门, 凤凰门, 通远门, 金汤门 |
| `derived` | 4 | a documented site rather than a gate tag: 朝天门 (land tip), 太安门 (surviving wall stub), 洪崖门 (洪崖洞), 千厮门 (bridge abutment) |
| `inferred` | 5 | no coordinate evidence; placed by documented order between neighbours: 翠微门, 南纪门, 定远门, 临江门, 西水门 |

All 17 points land on the reconstructed circuit (worst residual 0.0 m — they are anchors,
not observations fitted afterwards). The interesting measurement is the **bank offset**,
i.e. how far inland each gate sat: 96 m (东水门) to 282 m (金汤门) on the Yangtze,
60–90 m on the Jialing; `stats.json → gates.bank_offset_m` has the table.

### 2.3 Wall construction

Between two anchored gates that both face a river, the wall is not a straight chord: a ray
is marched from each chord sample towards *that* river's polygon, the first water hit is
the bank, and the vertex is placed the interpolated gate offset short of it. The bulge is
single-valued in the chord parameter, so the curve cannot self-intersect the way a
normal-offset of the bank polyline does (that failure mode was observed and discarded — it
stapled 200 m spikes near the 千厮门 wharves).

Two stretches have no river: **金汤门 → 通远门** (the west closure) and
**通远门 → 临江门** (the diagonal past 定远门). They are straight chords and are graded
`inferred`.

Result: 297-point closed ring, 6,545 m, 2.387 km², valid polygon, all 20 streets inside.

The ring is **25 % shorter than the 8,720 m in the gazetteer/区政府 record**. That gap is
the meander detail no source gives us (each straight reach between gates), not a scaling
error — area and the gate positions both check out. A runtime wall that follows the
documented length needs ~2.2 km of extra bends that this pass does not invent.

### 2.4 What a rectified scan would add

The 1850 《渝城圖》 and the 光绪 《重庆府治全图》 are the right witnesses, but both are
raster: `upload.wikimedia.org` and the Commons API are unreachable from this host, so no
pixels were obtained and **nothing was traced**. With the sheets, the method becomes a
six-parameter affine (or thin-plate spline) fit on the same gate control points, and the
wall can be traced at ~5 m rather than interpolated. That would settle §7 items 1, 3, 4, 5,
6, 9 at once. It is the single highest-value follow-up.

---

## 3. The current Chongqing map against the walled city

### 3.1 Two frames exist, and only one is georeferenced

| | shipped slice | authored plan |
|---|---|---|
| path | `assets/maps/chongqing_cbd/metamap.json`, embedded by [geography_cq.rs](file:///workspace/GTCSA-789t1rct/crates/GTCSA/src/city_chunks/geography_cq.rs#L57-L74) | `map_sources/chongqing/plan/` |
| chunk grid | 6 × 7 = 42 chunks, 768 × 896 m | 6 × 4 = 24 chunks, 768 × 512 m |
| projection | `x=(lon-106.575)*96898.57+512`, `z=(29.571-lat)*110845.24-512` | `x=(lon-106.5785)*111320*cos(29.5585)`, `z=(29.5585-lat)*110540` |
| WGS84 window | 106.5697–106.5776 E, 29.5583–29.5664 N | nominal only (see below) |
| content | real OSM roads + measured footprints (315 nodes / 610 lanes / 68 intersections / 139 lots) | schema + authored lots; `districts.json` puts 江北嘴 in the **north** strip |

The two disagree. The slice is verifiable against OSM to ~1 m (§2.1). The plan's
`projection.origin` is *nominal*: its own `districts.json` labels the northern strip
`jiangbeizui`, but that strip projects to the 解放碑 ridge, and its `geo/footprints.json`
sample (`cq028:fp:jbz_01`) sits at the origin, on the south bank. **The plan frame is a
schematic local frame, not a georeference.** An expansion must therefore be authored in the
slice frame; the plan's 6 × 4 window cannot be carried into WGS84 as it stands. Reconciling
the two is a prerequisite (see §5, step 0).

### 3.2 Coverage today

The shipped slice spans local x 0–768, z 0–896. Against the walled city it covers the
north-west quadrant: 临江门 and the 洪崖洞/千厮门 waterfront, 解放碑 square, the northern
half of the 民族路/民权路 grid. Overlap with the reconstructed city: **0.566 km² (23.7 %)**.

Gates present: **临江门 (97, 214), 洪崖门 (541, 145), 千厮门 (646, 111)** — all three on the
slice's north edge, none with room for the wall behind them.

### 3.3 What is missing between 朝天门 and 通远门

In slice-frame metres (x, z):

| missing | where | why it matters |
|---|---|---|
| everything east of x = 768 | 太安门 (1190, 793), 东水门 (1394, 527), 翠微门 (1460, 327), 朝天门 (1513, 162) | the east gate group and the confluence approach — the map's strongest identity |
| everything south of z = 896 | 太平门 (888, 1211), 人和门 (642, 1414), 储奇门 (480, 1509), 金紫门 (336, 1495), 凤凰门 (−164, 1618), 南纪门 (−480, 1510) | the Yangtze wall and the 白象街/望龙门 warehouse belt |
| everything west of x = 0 | 定远门 (−268, 571), 通远门 (−632, 927), 金汤门 (−785, 1375) | the west closure and the 七星岗/较场口 ridge |
| the Jialing north edge | 西水门 (1203, −241) | the only part of the city that reaches north of the slice origin |

### 3.4 Census at the current 128 m chunk scale

| metric | shipped | full walled city | added |
|---|---|---|---|
| chunks (any overlap) | 42 | **183** | **+141** |
| chunks (≥ 50 % land) | — | 145 | |
| axis-aligned bbox cells | 6 × 7 | 19 × 16 = 304 | |
| area | 0.69 km² | 2.387 km² | +1.70 km² |
| street blocks (≥ 400 m²) | — | **225** (median 2,583 m²) | |
| buildings / lots | 139 lots | **626** OSM buildings; ≈ 600 lots at the slice's lot density | +461 … +487 |

The chunk number is measured, not extrapolated: every 128 m cell of the slice grid that the
wall polygon touches is counted. 179 cells overlap the walled city, 145 of them are ≥ 50 %
land, and 141 of those 179 are new; the shipped 42 plus those 141 give **183 chunks** —
the other 4 shipped cells (the Jialing waterfront strip at the top of the slice) fall
outside the old city, which is why the shipped total is still the right base. The wall
polygon's bbox is 19 × 16 cells and about a quarter of it is river.

---

## 4. What the minimap needs

### 4.1 Layers

Requested layer order, bottom to top (this is a superset of what
[build_minimap_data](file:///workspace/GTCSA-789t1rct/crates/GTCSA/src/minimap_data.rs#L111-L187)
already produces):

1. **river fill** — both shorelines closed against the map edge, flat cool tint. Today the
   minimap has no water layer at all.
2. **land / district tint** — one polygon per district, as now.
3. **block fill** — optional, one quad per derived block (225), only above ~1:4000.
4. **street ribbons** — three classes (arterial / main / side), as now, class-filtered by zoom.
5. **wall ribbon** — a closed band at least 2 px wide, warm dark, drawn *above* streets so
   the city edge reads as a boundary; at overview scale it is the main silhouette cue.
6. **gate markers** — 17, open vs closed distinguished (see 4.3).
7. **building footprints** — follow view only, as now (they are dropped in overview).
8. **markers** — extraction / fixer / loot, unchanged.

### 4.2 LOD at minimap scale

The renderer is vector, not a baked bitmap: `MINIMAP_VERTEX_BUDGET = 4096` vertices per
frame against a 65,536-vertex HUD pool
([minimap.rs:29](file:///workspace/GTCSA-789t1rct/crates/engine_render/src/minimap.rs#L29)).
Hong Kong's 421 carriageway lanes already consume that budget, which is why the follow view
drops junction stubs and the fixed view
([build_minimap_overview](file:///workspace/GTCSA-789t1rct/crates/GTCSA/src/minimap_data.rs#L192-L210))
keeps only major roads, district rectangles and markers.

The expansion is ~2,650 lanes (610 lanes / 42 chunks × 183 chunks), roughly **4× Hong
Kong** and **6× the budget**. Three LOD steps are needed:

* **follow (≤ 1:1500, ~200 m across)**: current behaviour; wall ribbon + gates + local streets.
* **district (1:1500–1:5000)**: side streets dropped, blocks drawn, gates still labelled.
* **overview (> 1:5000, whole 2.3 km city in the 136-px panel = ~17 m/px)**:
  arterials + wall ribbon + **open gates only**, closed gates clustered into a single
  per-district "8 closed gates" tick. 17 icons in a 136 px panel are 8 px apart — they
  collide, so this is a correctness requirement, not polish.

The atlas is not the constraint: `ATLAS_WIDTH/HEIGHT = 2048 × 1024` R8
([text.rs:30-32](file:///workspace/GTCSA-789t1rct/crates/engine_render/src/text.rs#L30-L32))
is a *glyph* atlas shared with the HUD, not a baked map image, so a bigger city costs no
atlas pixels. Gate *labels* are the CJK question, not the geometry question — the fallback
chain needs a system CJK face, and on a bare build host every label degrades to `?`
(the code says so itself). QA must set `GTCSA_CJK_FONT` for the CJK gate names to render.

### 4.3 Gate points of interest

* 17 pins, each `MapMarker` with a new `MinimapIconKind` variant for open and one for closed
  gates. `MinimapIconKind::COUNT = 6` today
  ([minimap.rs:191](file:///workspace/GTCSA-789t1rct/crates/engine_render/src/minimap.rs#L191));
  adding two variants means the icon atlas/`index()` and every `match` on it move together.
* Gate pins should **clamp to the panel edge** (like `Extraction`), not cull: a walled-city
  gate is a navigation target, not a hostile.
* Labels: 朝天门 / 通远门 / 金汤门 … plus pinyin. At district LOD label open gates only.

### 4.4 Wall visibility

At 17 m/px the reconstructed wall is a sub-pixel line. It must be drawn as a ribbon with a
**minimum screen width of 2 px** (world width ~3 m at follow scale, clamped in screen space
at overview), otherwise the city silhouette disappears and the map reads as a road blob.
Colour must stay distinct from the arterial palette (the current road fills are warm), so a
desaturated stone tone with a dark outline is the safe choice.

---

## 5. Assumptions the expansion breaks

Checked against the committed pipeline; each item names the code that would have to move.

| # | Assumption | Where | Breaks how |
|---|---|---|---|
| 1 | Chunk grid is a compile-time constant pair | [geography_cq.rs:57-74](file:///workspace/GTCSA-789t1rct/crates/GTCSA/src/city_chunks/geography_cq.rs#L57-L74) `CQ_CHUNK_SIZE_M/CQ_CHUNKS_X|Z/CQ_BOUNDS_MIN|MAX`; HK does the same at `build_hk_metamap.py:69-75` (10 × 6) and `geography.rs:29-38` | 6 × 7 → 19 × 16, and chunks with **negative** `cx/cz` (the city reaches x = −785, z = −272). Every bounds check (`pos.x >= CQ_BOUNDS_MIN…`, line 178) starts rejecting content that is legitimately inside the city. |
| 2 | Node and lane ids are dense `0..N` | [schema.rs:597-640](file:///workspace/GTCSA-789t1rct/crates/GTCSA/src/metamap/schema.rs#L597-L640) `validate()` | two documents cannot be concatenated; the merger must renumber and keep a stable mapping, or the id-based anchors (§7) drift. |
| 3 | `chunk_size_m == 128` is a hard contract | same `validate()` | fine — 128 m is kept; this is the one assumption that does **not** break and should be preserved. |
| 4 | 4,096-vertex minimap frame | [minimap.rs:29](file:///workspace/GTCSA-789t1rct/crates/engine_render/src/minimap.rs#L29), overview at [minimap_data.rs:192](file:///workspace/GTCSA-789t1rct/crates/GTCSA/src/minimap_data.rs#L192) | ~2,650 lanes ≈ 4× Hong Kong; needs the three-step LOD of §4.2, and the overview path must become zoom-driven instead of a single fixed "overview" mode. |
| 5 | Marker list is a fixed 14-entry array | [minimap_data.rs:328](file:///workspace/GTCSA-789t1rct/crates/GTCSA/src/minimap_data.rs#L328) `COMPILED_MARKER_IDS: [(&str, bool); 14]` | +17 gates changes the array *type*; every id is resolved through the compiled ledger and **a missing row is a hard error, never a fallback**. 17 new ledger rows are required before a single pin can appear. |
| 6 | Icon kinds are a closed 6-variant enum | [minimap.rs:180-211](file:///workspace/GTCSA-789t1rct/crates/engine_render/src/minimap.rs#L180-L211) | open/closed gate icon kinds, plus the `clamps_to_edge` rule for them. |
| 7 | Districts are a closed 8-variant enum | [schema.rs:123-149](file:///workspace/GTCSA-789t1rct/crates/GTCSA/src/metamap/schema.rs#L123-L149) `DistrictId` | the walled city is not three districts; it needs (suggested) Chaotianmen, Dongshuimen, Taipingmen/Nanjimen, Jiaochangkou, Tongyuanmen, plus `label()`, `from_wire()`, the tint table and `district_label()` in `minimap_data.rs`. |
| 8 | Chunk ids are `hk026:chunk:<cx>,<cz>`, 60 of them | `CompiledMinimapIndex.chunk_ids` doc, `compiled_district_at` (`coord * 128` rect) | the ledger holds **404 rows / 403 unique ids** for 60 HK chunks; a 183-chunk CQ city needs its own namespace and 183 chunk rows, and `compiled_district_at` must not assume non-negative coords. |
| 9 | One CQ frame | `map_sources/chongqing/plan/schema.json` (6 × 4, origin 106.5785) vs the slice (6 × 7, origin 106.575) | §3.1: the plan frame is schematic and cannot be projected. Pick the slice frame for anything georeferenced; retire or re-origin the plan frame. |
| 10 | Terrain datum sits at 168 m (river = 0) | `CQ_RIVER_DATUM_M` (geography_cq.rs:69) | holds for the whole walled city (it all drains to the same confluence), but the ridge above 通远门/七星岗 climbs ~60–80 m higher than 解放碑 — `CQ_BOUNDS_MAX.y = 480` is already tight for the west end. |

**Not** a break, worth stating: the wall band and gates are *static* geometry, so they cost
the same few hundred vertices at every zoom and can be baked once into the cached static
triangle buffer the minimap already keeps — they do not scale with the chunk count.

---

## 6. Proposed integration sequence

0. **Frame reconciliation** (blocking). Decide that the slice frame is the CQ
   georeference; re-origin `map_sources/chongqing/plan` or mark it schematic. Land the
   `CQ_CHUNKS_*` change as a *data-driven* bounds read instead of constants.
1. **Chunk mesh**: generate the 141 new chunk lots from OSM footprints (the existing
   `tools/build_cq_slice.py` window parameter is the hook — it already takes
   `WINDOW`/`CHUNKS_X/Z`), with the wall as an `ExpansionCollider` band so the player
   cannot walk off the city edge.
2. **Metamap**: extend the CQ metamap to 183 chunks with dense renumbering; add the
   `DistrictId` variants; regenerate the ledger with 183 chunk rows and 17 gate rows.
3. **Minimap**: water layer, wall ribbon, gate POIs, three-step LOD (§4).
4. **Risk/reward routes** (this is the raid map, so the wall is a gameplay boundary):
   the two land gates (通远门, and the 朝天门 waterfront) are the natural extraction
   anchors; the eight closed gates are the "no exit here" beats.
5. **Lighting**: wall-top lantern string + 洪崖洞 lantern mass as the north-side key, with
   the Yangtze wall dark — hand this to Rendering Coder once geometry lands.

---

## 7. Uncertainty register

Nothing below is invented as fact; each row says what would settle it.

| # | Open question | Current handling | Evidence that would settle it |
|---|---|---|---|
| 1 | 朝天门's exact site (the 来福士 reclamation moved the shoreline) | placed on the reconstructed wall at OSM's land tip (1513, 162) | 1930s 1:500 city map or a georeferenced 1940s aerial; 重庆市考古所 朝天门 瓮城 report |
| 2 | 临江门: OSM node 4139951945 is 380 m inland (metro station + bus stops) | treated as the modern toponym; gate placed on the wall at that longitude | 民国 临江门 码头/城门 survey; 嘉滨路 construction records |
| 3 | 西水门 vs 福兴门 — 明代 lists give 福兴, later ones 西水 | 西水门 used, `sources.md` §5 records the variant | 道光《重庆府志》 or 乾隆《巴县志》 full gate list with bearings |
| 4 | 定远门's position, and whether the 通远门–临江门 reach is inland or on the Jialing bank | straight chord, midpoint marker, graded `inferred` | 大溪沟 岸线 map c.1900; the 定远碑 site; a surviving wall survey between 七星岗 and 临江门 |
| 5 | 翠微门's position (no coordinate source at all) | 45 % along 朝天门 → 东水门, graded `inferred` | 《重庆府治全图》 detail; the 朝天门–东水门 surviving wall survey |
| 6 | 南纪门's position | midpoint 凤凰门 → 金汤门; the toponym is 250 m inland | 南纪门 城门遗址 report; 长江 北岸 cadastral line |
| 7 | Wall length 6,545 m reconstructed vs 8,720 m documented | reported as a 25 % shortfall from un-modelled meanders | the 4,364 m of extant wall surveyed to cm; a 1930s city map |
| 8 | 金汤门 node is 282 m from the Yangtze — gate or toponym? | used as surveyed, drives the SW corner | 金汤门 excavation notes; 金汤街 street register |
| 9 | Whether 通远门 really is ~900 m inland of the Jialing (my model) or the wall hugged the bank | chord + diagonal, graded `inferred` | 嘉陵江 南岸 1900s shoreline; 大溪沟/黄花园 land reclamation history |
| 10 | Building count: 626 OSM footprints is a floor, not a survey | stated as a floor | a full 渝中 building footprint pull, or the 2020 房屋普查 |
| 11 | 《重庆府治全图》 licence | cited, marked unverified | fetch the Commons file page and confirm the PD tag |

Rows 1, 3, 4, 5, 6, 9 collapse into one action: **rectify the two PD sheets** (§2.4). Until
then the dataset is explicitly a *reconstruction*, and `wall.geojson` says so in
`properties.confidence`.
