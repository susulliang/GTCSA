# v0.2.6 Wave 1 — D survey: five districts against the Option B plan

Branch `trae/v026-d-survey`, based on `main` `1537d392179b601c00099263b76be1a3ba664903`.
Reference import from `origin/trae/v026-target-look` `4455a2efea5aae4e4a34107269707cb6b18f14d3`.
Author role: Level Designer (D survey). **Survey only:** no D1–D5 layout, no map or
generated-data edit, no reference content invented, no screenshot claimed.

The authoritative city plan is [`roadmaps/v0.2.6-city-framework-b.svg`](../../../roadmaps/v0.2.6-city-framework-b.svg)
(Option B, "Contour city"). Option A is retained for comparison only; this survey does not
build both. Units are world X/Z metres, Y up, local street datum Y = 0 unless stated.

## 1. Plan parse: SVG frame → district frame

The SVG has `viewBox="0 0 1400 1060"` and one plan group `transform="translate(444 380)"` with
**no scale**. Therefore one SVG unit is one metre and the path coordinates are already world
coordinates: `world_x = svg_x`, `world_z = svg_y` (Z grows downward on the sheet). The plan
rectangle inside the group is `x ∈ [-384, 896)`, `z ∈ [-256, 512)`, i.e. **1280 × 768 m**, which
matches `metamap.json → city_bounds` and `chunk_size_m = 128` (10 × 6 = 60 chunks).

The zone path `M-128 -256V256M128 -256V256M384 -256V384H896M-384 256H384` draws exactly the
five half-open district rectangles of the implementation plan, and the `DistrictId` wire ids in
`crates/GTCSA/src/metamap/schema.rs:123` match one-to-one:

| SVG index / label | `DistrictId` | world X range (m) | world Z range (m) | chunks (cx, cz) | chunks |
| --- | --- | --- | --- | --- | ---: |
| 01 `SHEUNG WAN` | `sheung_wan` | `[-384, -128)` | `[-256, 256)` | cx −3..−2, cz −2..1 | 8 |
| 02 `CENTRAL` | `central` | `[-128, 128)` | `[-256, 256)` | cx −1..0, cz −2..1 | 8 (4 hero) |
| 03 `ADMIRALTY` | `admiralty` | `[128, 384)` | `[-256, 256)` | cx 1..2, cz −2..1 | 8 |
| 04 `WAN CHAI` | `wan_chai` | `[384, 896)` | `[-256, 384)` | cx 3..6, cz −2..2 | 20 |
| 05 `MID-LEVELS` | `mid_levels` | `[-384, 384)` and `[-384, 896)` | `[256, 384)` and `[384, 512)` | cz 2 (cx −3..2) + cz 3 (cx −3..6) | 6 + 10 = 16 |

Checked against the shipped data, not inferred: `metamap.json` chunk districts are
`sheung_wan 8 / central 8 / admiralty 8 / wan_chai 20 / mid_levels 16` and their chunk
bounding boxes reproduce the table above. The L-shaped Mid-Levels border (`z = 384` east of
`x = 384`) is already the same in data and SVG.

## 2. Reference set: exact paths, bytes and district mapping

The `target_look/` folder did **not** exist on `main` `1537d39` (not in the tree and never in
`git log --all -- target_look`). It was imported byte-exact from `4455a2e`. The five
`target_look/` digests below were re-computed with `sha256sum` and match `target_look/README.md`;
the root `target.tiff` digest was computed here because the README does not cover that file.

| exact path | district | role in plan | bytes | pixels | SHA-256 (verified) |
| --- | --- | --- | ---: | --- | --- |
| `target_look/city_plan.png` | all five | plan (claimed "district-level plan" in §0) | 1,017,343 | 590 × 936 RGBA | `f95c4e7e…9b57` |
| `target_look/targetlook1.tiff` | **D1** `sheung_wan` | elevated market / lantern aisle | 6,224,550 | 1920 × 1080 RGB | `dd2b765c…4424` |
| `target_look/targetlook2.tiff` | **D3** `admiralty` | sunlit striped junction under overhang | 602,370 | 596 × 335 RGB | `9d1c244f…b7ce` |
| `target_look/targetlook3.tiff` | **D4** `wan_chai` | ochre panels, teal bracing, guideway | 923,470 | 739 × 415 RGB | `9c51ae4e…a198` |
| `target_look/targetlook4.tiff` | **D5** `mid_levels` | diagonal route, round crown, daylight | 694,598 | 640 × 360 RGB | `08f4a5f1…c06d` |
| `target.tiff` (repo root, pre-existing) | **D2** `central` | opposing signs, curved hotel glazing, wet patches, distant motel marker | 6,224,550 | 1920 × 1080 RGB | `6b4477a2…a3bd6` |

The five `target_look/` files are byte-exact; the D2 reference deliberately stays at the repo
root (`v0.2.6-implementation-plan.md` §0: *"The existing root `target.tiff` is not the reference
directory"*, while the D2 row names `target.tiff`). Root `target.tiff` and
`targetlook1.tiff` have the same byte size but **different pixels** (verified by RGB pixel
digest), so they are not duplicates.

**Content finding — `city_plan.png` is not a plan of these five districts.** The visible labels
are `NIGHT CITY`, `WATSON`, `WESTBROOK`, `KABUKI`, `JAPANTOWN`, `HEYWOOD`, `PACIFICA`,
`ESTERO BAY`, `CORONADO BAY`, plus a yellow route network and red service icons. It is a
third-party game map, not an original plan for Sheung Wan…Mid-Levels and not the Yuzhong study
referenced by the Option B brief. Consequence for this survey: the SVG remains the only
authoritative layout; `city_plan.png` is recorded as a mood/hierarchy reference only, no street,
block or coastline is traced from it (the plan forbids tracing copyrighted layouts). This is
escalated as missing input in §7.

## 3. Reference studies (mandatory protocol record)

Facts below are visible, inferences are labelled, and every pose is a **proposal on the Y = 0
street datum** (deck heights +7 / +14 m come from the SVG caption, not from a survey).

| D | file | one visible fact | one inference | resulting design / test | proposed pose (unshot, no GPU) |
| --- | --- | --- | --- | --- | --- |
| D1 | `targetlook1.tiff` | Yellow/mustard stall roofs read as a continuous band under strings of red lanterns and a cable lattice; a central mast and a stepped terrace sit above the aisle. | Three overhead layers still leave the aisle legible from a high angle. | Market bays off R2, gallery above the aisle; test that the aisle reads from the gallery pose and that the Des Voeux seam stays clear. | street `--cam-pos -262,1.7,-18 --cam-yaw -2.42 --cam-pitch 0`; gallery `--cam-pos -278,6.0,-112 --cam-yaw -0.40 --cam-pitch -0.20` |
| D2 | `target.tiff` | Opposed neon signs (`24時間営業`, `HOテル`) frame a single axis to a `MOTEL` sign; wet asphalt carries a steam vent; awnings left, railings right. | One continuous sightline to a distant marker organises the street better than sign density. | Keep a landmark axis at the hotel bend and a contrasting dim service lane; test the axis from inside the hero block to R2. | `--cam-pos -96,1.7,-4 --cam-yaw -1.71 --cam-pitch 0` |
| D3 | `targetlook2.tiff` | A yellow-block crossing is in sun behind a dark overhead deck; a white/gold banded facade faces it; two elevated spans cross at clearly different angles. | Level change reads through light contrast (shaded under-deck, sunlit junction on the far side). | X1 landings under a shaded deck with a sunlit junction beyond; test both decks for wrong-level turn and collision. | lower `--cam-pos 236,1.7,112 --cam-yaw 3.1416 --cam-pitch 0.25`; upper `--cam-pos 236,8.5,96 --cam-yaw 1.99 --cam-pitch -0.05` |
| D4 | `targetlook3.tiff` | Ochre perforated panels carry a large white `01`; a neighbouring tower uses teal/green bracing; a sweeping yellow guideway crosses above a darker road. | Identifiers and structure language separate megablocks better than colour alone. | U1 east approach sweeping over a darker road with one identifier per megablock; test another car staying on the asphalt below. | `--cam-pos 430,1.7,150 --cam-yaw 2.43 --cam-pitch 0.18` |
| D5 | `targetlook4.tiff` | A diagonal overhead route crosses the frame; a round crown/billboard closes the right; cables and wires hang against a low sun in a tower gap. | A round silhouette terminating a diagonal view is the district's identifying landmark. | Circular landmark at the end of the R5 / terrace sightline; test an unflattering low-angle reverse view from the lower service lane. | lower `--cam-pos 32,1.7,300 --cam-yaw -1.22 --cam-pitch 0.15`; uphill `--cam-pos -39,6.0,330 --cam-yaw 1.13 --cam-pitch -0.05` |

Yaw convention taken from the existing captures (`tools/w0_baseline_run.sh`,
`captures/v025-w3-city/REPORT.md`): radians, forward `(sin yaw, 0, cos yaw)`, so `-1.5708` looks
west (−X), `+1.571` east (+X) and `0` looks toward +Z; negative pitch looks down. Every pose
above aims at a named SVG control. The poses are **not captured**: this sandbox has no
GPU/Vulkan, so same-pose evidence stays open (§7).

## 4. Current geometry inventory (as-built at `1537d39`)

Frame and units: `metamap.json` schema 3, 60 chunks × 128 m, city `x [-384,896)`, `z [-256,512)`,
`y` node elevation almost flat (451 of 460 nodes between 0.0 and 0.2 m; the only higher nodes are
four at 6.5 m on Rumsey and two at 6.0 m on the Mid-Levels alleys). `building_lots.json` schema 2
carries 453 lots; `v024_world_fixture.json` publishes 219 lots (157 buildings + 62 facilities),
461 colliders, 10 sockets, 2 tram stops, 3 parking bays and 2 routes.

| district | chunks | lane runs | lane m | elevated runs / m | intersections | parked | building lots | fixture lots (bldg + facility) | tallest lot | landmark | buildable frontage | covered now | entrances | boundary links | W3 massing parcels |
| --- | ---: | ---: | ---: | --- | ---: | ---: | ---: | --- | ---: | --- | ---: | ---: | ---: | ---: | ---: |
| `sheung_wan` | 8 | 198 | 7,960 | 6 / 291 | 14 | 25 | 69 | 26 + 14 | 91.9 m | market crown 96 m | 6,952 m | 19.9 % | 73 | 24 | 11 |
| `central` | 8 (4 hero) | 129 | 6,255 | 0 / 0 | 6 | 4 | 27 | 7 + 4 | 207.9 m | financial spire 148 m | 2,048 m | 22.8 % | 18 | 11 | 7 |
| `admiralty` | 8 | 98 | 4,437 | 0 / 0 | 8 | 17 | 40 | 16 + 8 | 228.7 m | harbour glass 132 m | 5,568 m | 23.9 % | 43 | 31 | 16 |
| `wan_chai` | 20 | 324 | 18,500 | 0 / 0 | 21 | 41 | 109 | 86 + 20 | 99.9 m | neon crown 104 m | 10,784 m | 26.7 % | 135 | 71 | 86 |
| `mid_levels` | 16 | 32 | 4,256 | 2 / 96 | **0** | 0 | 208 | 22 + 16 | 99.7 m | ridge tower 118 m | 7,544 m | 20.5 % | 70 | 55 | 22 |
| total | 60 | 781 | 41,408 | 8 / 387 | 49 | 87 | 453 | 157 + 62 | — | 5 | 32,896 m | 23.1 % | 339 | 192 | 142 |

Notes on the table (all measured from the checked-in JSON):

- `metamap.json` holds 783 lanes; all 783 endpoints resolve, 2 lanes have coincident ends and
  produce no run, so 781 distinct runs reach the renderer. 680 lanes carry **zero** control
  points (straight `from_node → to_node` chords) and 103 carry exactly **two**; no lane has three
  or more, i.e. **there is no curved centreline anywhere**. The v0.2.5 report's 778 meshed runs /
  40,759 m is the clipped-and-meshed subset of the same data.
- The only authored `StreetSpec` is the 128 m v0.2.4 Des Voeux corridor `x [-256,-128]` with a
  0.45 m market table and one 6.4 m-clear footbridge (`district_plan.rs:299–366`).
- Elevated geometry citywide is **8 lane runs / 387 m**: the Rumsey Street Flyover
  (`x -320…-176`, `z -182/-178`, top 6.50 m) in Sheung Wan and two steep alleys
  (Pottinger `x -190`, Shelley `x -280`, `z 272→320`, `y 3.05→6.00`, ≈6 % over 48 m) in Mid-Levels.
- Those 8 runs produce 190 generated deck spans (≈2 m each, 1.0 m thick) → 191 `bridge_deck`
  colliders (190 + the authored seam footbridge) but only **2 `bridge_pier` colliders**.
- Ground is flat: everything outside the 128 m corridor answers `y = 0` from four stitch plates
  (`geography.rs::city_ground_rects`), and no lot in `building_lots.json` carries a height.
- **Four chunks have no lane at all**: `(-1,2)`, `(0,2)`, `(-1,3)`, `(0,3)` — that is
  `x [-128,128) × z [256,512)`, **65,536 m² (6.7 % of the city)**. They are exactly the
  Mid-Levels core where P3, R4/R5 and the ridge collector meet in the SVG.
- Archetype mix is generic per district: `mid_levels` 208 lots are 106 mid-rise residential,
  69 alley shophouse, 24 flyover pylon, 9 colonial colonnade — no two-level building type exists.
- `metamap.json` has **0 intersections in `mid_levels`** (49 citywide are all in the four
  lowland districts).

## 5. SVG element → current geometry

Nearest-lane distances are measured to the shipped lane polylines (not to the SVG).

| SVG id | intent | world samples (m) | current geometry | verdict |
| --- | --- | --- | --- | --- |
| `R1` | waterfront trunk | `(-366,-186) … (869,-169)` | `waterfront_highway` 152 runs / 7,920 m along `z [-217,-199]`, straight | **corridor exists, displaced** 8–33 m north (harbourward) of the SVG line |
| `R2` | Des Voeux tram arterial with market and hotel bends | `(-366,36) … (865,32)` | `tram_arterial` 160 runs / 8,337 m along `z [-19,-5]`; authored bow only `x [-256,-128]` | **partly exists**; market bend 12–42 m, hotel bend 15 m from any lane |
| `R3` | inner urban trunk | `(-365,185) … (863,159)` | `urban_main` 243 runs / 13,987 m, Caine/Hollywood/Johnston at `z ≈ 150–260` | **corridor exists**, straight, no emphasised crossings |
| `R4` | west ascent to Mid-Levels | `(-278,-205) → (-216,438)` | Hillier/Rumsey straight at `y 0.1`; 2 steep alleys only | **missing** as a graded route; lower end 37.6 m from a lane |
| `R5` | east ascent to Mid-Levels | `(698,-132) → (629,453)` | Luard/O'Brien/Fenwick straight at `y 0.1` | **missing** as a graded route; no elevation change |
| `U1` | upper road at +14 m | `(148,151) → (562,69)` | nearest ground lane 25.6 m / 11.6 m; max lane `y = 0.1` | **absent** — no elevated deck east of Rumsey |
| `X1` | three-level crossing 0 / +7 / +14 | `(236,96)` | Queensway at `y 0.1`, 2.4 m in plan | **absent** — no second or third level, no turn prohibition to test |
| `P1` | podium bypass foot link | `(168,48) → (281,136)` | none; no pedestrian graph module | **absent**; 5.6 m / 20.6 m from Murray Rd / Tim Wa Ave |
| `P2` | market stair circuit | `(-278,-109) → (-191,-38)` | none | **absent**; 19.6 m / 12.6 m from Rumsey St / Wyndham St |
| `P3` | pedestrian stair shortcut | `(32,224) → (-39,326)` | none | **absent**; top 2.0 m from Caine Rd, **bottom 100 m from any lane** |
| `market-ring` | irregular market loop | `(-326,6) … (-264,13)` | straight Hillier/Rumsey/Wyndham lanes | **absent**; ring centre 3.6 m from Hillier St but no loop |
| `ridge-collector` | ridge street | `(-216,438) … (629,453)` | 4 chunks with no lane; nearest 34.6 m / 50.6 m | **absent** across the whole Mid-Levels core |
| `Terrace walk` label | upper pedestrian terrace | `(85,389)` | nothing within the empty core | **absent** |

### 5b. Route survey (proposed eye-level routes, no geometry built)

The second half of the Wave 1 D prompt is a route survey. Each route is read off the SVG
controls; "blocker" is what the current world does not contain.

| D | proposed route (world X,Z) | chunks crossed | level change | current blocker |
| --- | --- | --- | --- | --- |
| D1 | tram frontage `(-262,-18)` → market aisle `(-290,-50)` → gallery `(-278,-109)` → P2 `(-238,-66)` → `(-191,-38)` → R2 return `(-160,-13)` | `(-3,-1)`, `(-2,-1)` (signed seam) | 0 → +6 m (proposed gallery) | no market-loop lane, no gallery or stair; seam chunk must stay clear |
| D2 | hero block `(-60,-20)` → hotel street `(-96,8)` → service lane `(-96,-40)` → R2 `(-128,-12)` | `(-1,0)`, `(-1,-1)` | 0 m | hotel bend is 15 m from any lane; no distinct service lane; hero geometry is authored and must be preserved |
| D3 | X1 lower `(236,112)` → deck `(236,96)` (+7 m) → U1 `(300,60)` (+14 m) → arcade `(168,48)` → P1 `(281,136)` | `(1,0)`, `(2,0)`, `(2,1)` | 0 → +7 → +14 → 0 m | only Queensway at `y 0.1`; no decks, no stairs, no arcade sockets |
| D4 | curved approach `(474,99)` → `(562,69)` → cross under `(593,251)` → above-grade walk between two blocks | `(3,0)`, `(4,0)`, `(4,1)` | 0 → +14 → 0 m | no guideway above the darker road; no above-grade pedestrian link; no valley void |
| D5 | uphill entrance `(32,224)` → P3 `(-39,326)` → terrace walk `(85,389)` → R4 lower `(-216,438)` → landmark | `(0,1)`, `(-1,2)`, `(0,3)`, `(-2,3)` | 0 → +6 → +? m (proposed) | P3 absent, landing 100 m from any lane, 4 lane-free chunks, flat plate |

Also absent relative to the plan's schema: `plan_v0217/{schema,ports,spines}.json`, the shared
graph/validator/exporter, district folders, `lane_graph.rs`, and any walk-graph module. The
runtime knows two published routes only (`v025/route/seam_market_walk`, `v025/route/des_voeux_taxi`),
both in Sheung Wan, and no surface-qualified walkable edge for stairs or spans.

## 6. Gaps that block the five districts

1. **No street network in the Mid-Levels core.** 4 chunks / 65,536 m² / 0 m of lane, 0
   intersections, yet 208 lots and 16 chunks of district. D5's route and P3's landing have no
   surface to stand on.
2. **No vertical stack.** U1 (+14 m), X1 (+7/+14 m) and every D3 test ("no wrong-level turn or
   collision under either deck") have nothing to test; the only deck in the world is Rumsey at
   6.5 m, ≈400 m west of X1.
3. **No curve in the graph.** 781/781 runs are straight chords; R2's market/hotel bends, R4/R5
   contour ascents and the Option B "winding collectors" cannot be expressed without new sampled
   runs (one station table, per `street_net`).
4. **No pedestrian/stair layer.** P1–P3 and every "walk between two blocks above grade" proof
   need edges with traversal masks; today `walk` colliders (150) are only roadside footpaths.
5. **No terrain.** 451/460 nodes sit at 0.0–0.2 m; grade appears only on Rumsey (ramp) and two
   48 m alleys. A "two street levels on one building" D5 proof needs terrain and retaining walls
   that do not exist.
6. **Blocks do not correspond to the SVG design masses.** 453 generated lots come from the OSM
   lot pipeline; the SVG's block shapes are design studies. District agents need a sanctioned
   old→new parcel mapping (W1), not a visual trace of the sheet.
7. **Reference authority is partly unresolved.** `city_plan.png` is a third-party Night City map
   (§2), and the D2 reference (`target.tiff`) sits outside `target_look/` and outside its
   README hash table.
8. **Evidence environment.** No GPU/Vulkan here, so the required same-pose captures and the
   "unflattering reverse view" cannot be produced in this task.

## 7. Remaining missing input after the reference import

| item | state | needed from |
| --- | --- | --- |
| `target_look/city_plan.png` | present, byte-exact — but shows Night City districts, not the five GTCSA districts | coordinator: confirm it is mood/hierarchy only, or supply an original district-level plan |
| `target_look/targetlook1–4.tiff` | present, byte-exact, all four mapping to D1/D3/D4/D5 | none |
| D2 reference | root `target.tiff` present and matches the D2 brief, but is **not** in `target_look/` and has no entry in `target_look/README.md` | coordinator: add a manifest row (bytes/pixels/hash) or move it into `target_look/` under the protocol name |
| reference provenance/licence | `target_look/README.md` has no source/licence line, unlike `assets/ASSETS_LICENSES.md`; images are marked not-for-redistribution | coordinator / Technical Artist |
| W0 shared plan | `assets/maps/hk_downtown/plan_v0217/` absent; no `schema.json`, `ports.json`, `spines.json`, validator or graph-to-SVG exporter | W0 plan lead |
| signed port manifest | absent, including X1/U1 elevations and tangents | W0 + D3 |
| GPU capture path | unavailable in this sandbox | Build/Release or Rendering owner |

## 8. First D1–D5 prerequisites (in order)

1. **W0 publishes `plan_v0217` schema + ports + spines and the validator/exporter.** Without the
   shared graph there is nothing to overlay a district footprint on (kick-start step 2).
2. **Resolve reference authority:** coordinator decision on `city_plan.png`, a manifest row for
   root `target.tiff`, and a provenance line for the reference set. Until then reference sign-off
   cannot happen even though the files are byte-exact.
3. **Freeze the through-routes and ports** — R2's market/hotel bends, R4/R5 ascents, U1 deck plane
   and the X1 three-level stack (IDs, elevations, tangents, clear width) — so D3 can own X1
   landings while W0 owns the U1 through-deck, and D1 can route P2 without touching the Des Voeux
   seam.
4. **W1 states how the four lane-free chunks get streets** (`x [-128,128) × z [256,512)`) and where
   P3 lands, before D5 walks a greybox route.
5. **Provide the graph fixture and district folders** (`plan_v0217/districts/<id>/`), the only path
   D agents may write; none exist yet.
6. **Agree the pose-evidence pipeline** (fixed pos/yaw/pitch/tod, `--screenshot`), including who
   runs it on a GPU host, so the per-district two-view and reverse-view proof is obtainable.
7. Only after 1–6: D1–D5 kickoff (reference pose, footprint overlay, block plan/profile, two
   neighbour ports, greybox walk).

## 9. Verification and limits

| check | result |
| --- | --- |
| `sha256sum target_look/*` vs `target_look/README.md` | all five match; sizes and pixel dimensions match the README |
| `python3 tools/build_hk_metamap.py --check` | OK (`[city] OK`, `[editor] OK`) |
| `python3 tools/build_hk_chunks.py --check` | OK — 60 chunks, D6 49 buildable chunks, footprint 24.0–50.7 % |
| `python3 -m unittest discover -s tools/tests` | 25 tests, 24 pass, 1 skipped, 1 environment failure: `test_h4_surface_provenance_and_size_cap` needs `PIL` (`ModuleNotFoundError`), not a data failure |
| screenshots | none — no GPU/Vulkan in this sandbox |

Deliberately not done: no D1–D5 block plan, port, recipe or pose manifest; no edit to
`assets/maps/hk_downtown/*.json`, `district_plan.rs`, `street_net.rs`, `building_lots.json` or
any generated document; no geometry traced from any reference image; no fixture regeneration
(`GTCSA_REGEN_WORLD_FIXTURE` untouched).
