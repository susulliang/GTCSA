# v0.2.9 walled frame — runtime build report

Branch `v029-walled-frame` (base `30d3ae9`), working tree only — nothing pushed.
Generated 2026-12-21 in the CI sandbox (llvmpipe, see *Limitations*).

## 1. What this delivers

| Requirement | Where it lives |
| --- | --- |
| Wall meshed from `wall.json` (6,545 m, thickness, batter, coping, broken at 17 gates) | [walled_city.rs](../../crates/GTCSA/src/city_chunks/walled_city.rs) `push_wall_segment` / `build_wall` |
| 17 gate structures from `confidence` + `openness`, doors on the 8 closed gates | `push_gatehouse`, `build_door`, `gate_platform` |
| 183-cell frame through the existing parcel path, 42 shipped cells untouched | `build_chunk_plans`, `chunk_plans()` append in [geography_cq.rs](../../crates/GTCSA/src/city_chunks/geography_cq.rs) |
| Colliders: wall/closed gates block, open gates pass | `build_wall_colliders` + `engine_physics::add_static_box_oriented` + the door's destructible batch collider |
| Triangle budget + HLOD | `--cq-wall-budget`, this report, LOD1/HLOD ladders |
| Captures | `wall_gate.png`, `overview.png`, `old_city_above.png` |

New/changed inputs and outputs:

* `tools/build_cq_walled_frame.py` → `assets/maps/chongqing_cbd/walled_frame.json`
  (141 cells, 483 lots, 4 facilities, 17 gates, 565 street ways, 2 rivers, 16 m DEM).
  `python3 tools/build_cq_walled_frame.py --check` is the drift gate; the committed
  document is 365,907 bytes,
  sha256 `a929ede7966178b38c905cdff488efba8f2a45283ec9f46ecc3eb22e802aa480`.
* `assets/maps/chongqing_cbd/building_lots.json` is **not** regenerated and not read back;
  its sha256 stays `c75b257778bd08785c1eb478b124bee8519c918ada62acf3161db5e507417bf1`.
* Rust: new `crates/GTCSA/src/city_chunks/walled_city.rs`, plus wiring in
  `city_chunks/mod.rs`, `city_chunks/geography_cq.rs`, `city_chunks/cbd_demolition.rs`,
  `engine_physics/src/world.rs` (`add_static_box_oriented`) and `main.rs`.

## 2. Wall section (read from the document, not hard-coded)

| Parameter | Value |
| --- | --- |
| Height | 9.5 m |
| Base / top thickness | 8.0 m / 6.0 m (batter 1.0 m per face) |
| Coping course | 0.7 m tall, 0.25 m overhang |
| Foundation skirt | 2.5 m below the bench |
| Material policy | stone: `cq_monument_granite`, `for_city_wall()` (Stone / ChipAndBreach, threshold 210) |
| Door policy | timber: `for_gate_door()` (Wood / Splinter, threshold 16) |

Ring: 297 WGS84 stations → 3389 stations at 2 m →
6545.4 m meshed (plan 6545.2 m);
17 wall runs split at the openings, jamb faces close each run.
Each station sits on a crest sample of its own footprint, and the ground mesh is
pinned to a bench within 10 m of the circuit, so a 32 m ground triangle can never
swallow the wall (the first captures showed exactly that failure).

## 3. Gates

| Name | English | Open/closed | Confidence | Clear width (m) | Tower h × w (m) | Lintel (m) | Ring station (m) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 东水门 | Dongshui Gate | open | surveyed | 12 | 15.0 × 9.0 | 7.5 | 385 |
| 太平门 | Taiping Gate | open | surveyed | 12 | 15.0 × 9.0 | 7.5 | 1242 |
| 人和门 | Renhe Gate | closed | surveyed | 12 | 15.0 × 9.0 | 7.5 | 1564 |
| 储奇门 | Chuqi Gate | open | surveyed | 12 | 15.0 × 9.0 | 7.5 | 1761 |
| 金紫门 | Jinzi Gate | open | surveyed | 12 | 15.0 × 9.0 | 7.5 | 1941 |
| 凤凰门 | Fenghuang Gate | closed | surveyed | 12 | 15.0 × 9.0 | 7.5 | 2480 |
| 金汤门 | Jintang Gate | closed | surveyed | 12 | 15.0 × 9.0 | 7.5 | 3151 |
| 通远门 | Tongyuan Gate | open | surveyed | 12 | 15.0 × 9.0 | 7.5 | 3624 |
| 朝天门 | Chaotian Gate | open | derived | 10 | 13.0 × 7.5 | 6.2 | 0 |
| 太安门 | Tai'an Gate | closed | derived | 10 | 13.0 × 7.5 | 6.2 | 724 |
| 洪崖门 | Hongya Gate | closed | derived | 10 | 13.0 × 7.5 | 6.2 | 5097 |
| 千厮门 | Qiansi Gate | open | derived | 10 | 13.0 × 7.5 | 6.2 | 5208 |
| 翠微门 | Cuiwei Gate | closed | inferred | 8 | 11.5 × 6.0 | 5.2 | 173 |
| 南纪门 | Nanji Gate | open | inferred | 8 | 11.5 × 6.0 | 5.2 | 2816 |
| 定远门 | Dingyuan Gate | closed | inferred | 8 | 11.5 × 6.0 | 5.2 | 4134 |
| 临江门 | Linjiang Gate | open | inferred | 8 | 11.5 × 6.0 | 5.2 | 4644 |
| 西水门 | Xishui Gate | closed | inferred | 8 | 11.5 × 6.0 | 5.2 | 5876 |

* 9 open gates have no door mesh and no wall/door collider across the clear width.
* 8 closed gates get a plank door (panel + vertical plank ribs + 2 iron bands) registered as a
  destructible batch: carving it rebuilds the batch collider, so the passage opens.
* `surveyed` gates get twin towers + merlons, `derived` twin towers, `inferred`
  framed posts; all carry the lintel and relieving-arch blocks.

## 4. Expansion of the frame

| | cells | lots | facilities |
| --- | --- | --- | --- |
| Shipped slice (untouched) | 42 | 139 | — |
| Walled expansion (new) | 141 | 483 | 4 |
| Total frame | 183 | 622 | 4 |

116 expansion cells carry massing; 25 are river/slope cells that compile only
ground, streets, water or wall. Surface geometry: 8,384
ground triangles (32 m grid, DEM + blend band), 37,862
street-ribbon triangles (565 ways, 565 kept), 93
water triangles (Jialing + Yangtze rings, clipped and ear-clipped).

**Byte-identical shipped cells.** The 42 shipped cells are excluded from
`walled_frame.json` and are never rebuilt by this module. A geometry digest
(FNV-1a over every shipped batch vertex/normal/index plus the HLOD) was measured
on a clean `30d3ae9` worktree and on the working tree:

```
base 30d3ae9 : 0x7c590d81cae336ad  (36 non-empty cells, 42 cell rows)
working tree : 0x7c590d81cae336ad
```

`shipped_cells_are_byte_identical` in `walled_city.rs` pins that value.

## 5. Triangle budget

| Slice | Triangles |
| --- | --- |
| Near frame (chunks LOD0 + wall LOD0 + doors + ground + streets + water) | 264,469 |
| Chunk near (LOD0) | 156,144 |
| Chunk HLOD (LOD1-merged, drawn instead beyond 260 m) | 79,519 |
| Wall near | 56,172 |
| Wall decimated tier (drawn beyond 700 m) | 7,544 |
| Closed-gate doors | 5,814 |
| Ground / streets / water | 8,384 / 37,862 / 93 |
| HLOD ratio (chunks) | 0.41 |

Worst cells by near-frame cost:

| cell | district | lots | LOD0 | wall | HLOD |
| --- | --- | --- | --- | --- | --- |
| -1,6 | jiefangbei | 19 | 3942 | 0 | 865 |
| 10,4 | dongshuimen | 11 | 2026 | 1780 | 511 |
| -1,10 | nanjimen | 17 | 3238 | 0 | 777 |
| 1,2 | jiefangbei | 11 | 3062 | 0 | 3062 |
| 11,1 | chaotianmen | 2 | 1060 | 1986 | 495 |
| 5,6 | jiefangbei | 11 | 2994 | 0 | 2994 |
| -3,6 | tongyuanmen | 13 | 2990 | 0 | 762 |
| 4,1 | hongyadong | 7 | 1760 | 1104 | 1760 |

Per-chunk ledger (all 183 cells; `near_frame_tris` = LOD0 + wall share):
full machine-readable copy in `budget.json`.

| cell (cx,cz) | kind | district | lots | LOD0 | HLOD | wall | near frame |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 9,-3 | expansion | chaotianmen | 0 | 0 | 0 | 436 | 436 |
| 10,-3 | expansion | chaotianmen | 0 | 0 | 0 | 750 | 750 |
| 8,-2 | expansion | chaotianmen | 0 | 0 | 0 | 738 | 738 |
| 9,-2 | expansion | chaotianmen | 2 | 1004 | 181 | 944 | 1948 |
| 10,-2 | expansion | chaotianmen | 2 | 1004 | 218 | 910 | 1914 |
| 6,-1 | expansion | hongyadong | 0 | 0 | 0 | 222 | 222 |
| 7,-1 | expansion | hongyadong | 2 | 756 | 309 | 1120 | 1876 |
| 8,-1 | expansion | chaotianmen | 3 | 900 | 254 | 502 | 1402 |
| 9,-1 | expansion | chaotianmen | 1 | 254 | 100 | 0 | 254 |
| 10,-1 | expansion | chaotianmen | 1 | 254 | 94 | 388 | 642 |
| 11,-1 | expansion | chaotianmen | 0 | 0 | 0 | 526 | 526 |
| 0,0 | shipped | jialing_riverside | 0 | 0 | 0 | 0 | 0 |
| 1,0 | shipped | jialing_riverside | 0 | 0 | 0 | 0 | 0 |
| 2,0 | shipped | hongyadong | 0 | 0 | 0 | 0 | 0 |
| 3,0 | shipped | hongyadong | 0 | 0 | 0 | 0 | 0 |
| 4,0 | shipped | hongyadong | 0 | 0 | 0 | 510 | 510 |
| 5,0 | shipped | hongyadong | 2 | 594 | 594 | 1602 | 2196 |
| 6,0 | expansion | hongyadong | 5 | 1494 | 486 | 822 | 2316 |
| 7,0 | expansion | hongyadong | 6 | 1212 | 406 | 0 | 1212 |
| 8,0 | expansion | chaotianmen | 4 | 964 | 326 | 0 | 964 |
| 9,0 | expansion | chaotianmen | 1 | 530 | 198 | 0 | 530 |
| 10,0 | expansion | chaotianmen | 9 | 1974 | 539 | 0 | 1974 |
| 11,0 | expansion | chaotianmen | 0 | 0 | 0 | 912 | 912 |
| 0,1 | shipped | jialing_riverside | 2 | 784 | 784 | 878 | 1662 |
| 1,1 | shipped | jialing_riverside | 0 | 0 | 0 | 946 | 946 |
| 2,1 | shipped | hongyadong | 3 | 872 | 872 | 944 | 1816 |
| 3,1 | shipped | hongyadong | 3 | 1096 | 1096 | 918 | 2014 |
| 4,1 | shipped | hongyadong | 7 | 1760 | 1760 | 1104 | 2864 |
| 5,1 | shipped | hongyadong | 9 | 2408 | 2408 | 0 | 2408 |
| 6,1 | expansion | hongyadong | 2 | 508 | 234 | 0 | 508 |
| 7,1 | expansion | hongyadong | 4 | 1016 | 286 | 0 | 1016 |
| 8,1 | expansion | chaotianmen | 6 | 1420 | 425 | 0 | 1420 |
| 9,1 | expansion | chaotianmen | 5 | 1062 | 350 | 0 | 1062 |
| 10,1 | expansion | chaotianmen | 1 | 254 | 154 | 0 | 254 |
| 11,1 | expansion | chaotianmen | 2 | 1060 | 495 | 1986 | 3046 |
| -1,2 | expansion | linjiangmen | 0 | 0 | 0 | 756 | 756 |
| 0,2 | shipped | jiefangbei | 2 | 508 | 508 | 528 | 1036 |
| 1,2 | shipped | jiefangbei | 11 | 3062 | 3062 | 0 | 3062 |
| 2,2 | shipped | jiefangbei | 10 | 2838 | 2838 | 0 | 2838 |
| 3,2 | shipped | jiefangbei | 4 | 1430 | 1430 | 0 | 1430 |
| 4,2 | shipped | jiefangbei | 8 | 2586 | 2586 | 0 | 2586 |
| 5,2 | shipped | jiefangbei | 6 | 1876 | 1876 | 0 | 1876 |
| 6,2 | expansion | hongyadong | 0 | 0 | 0 | 0 | 0 |
| 7,2 | expansion | hongyadong | 2 | 456 | 150 | 0 | 456 |
| 8,2 | expansion | dongshuimen | 6 | 1316 | 300 | 0 | 1316 |
| 9,2 | expansion | dongshuimen | 5 | 1166 | 354 | 0 | 1166 |
| 10,2 | expansion | dongshuimen | 2 | 404 | 266 | 0 | 404 |
| 11,2 | expansion | chaotianmen | 2 | 784 | 358 | 1192 | 1976 |
| -2,3 | expansion | linjiangmen | 2 | 300 | 130 | 788 | 1088 |
| -1,3 | expansion | linjiangmen | 5 | 1114 | 431 | 492 | 1606 |
| 0,3 | shipped | jiefangbei | 3 | 658 | 658 | 0 | 658 |
| 1,3 | shipped | jiefangbei | 4 | 1270 | 1270 | 0 | 1270 |
| 2,3 | shipped | jiefangbei | 3 | 1038 | 1038 | 0 | 1038 |
| 3,3 | shipped | jiefangbei | 3 | 1314 | 1314 | 0 | 1314 |
| 4,3 | shipped | jiefangbei | 4 | 1326 | 1326 | 0 | 1326 |
| 5,3 | shipped | jiefangbei | 2 | 646 | 646 | 0 | 646 |
| 6,3 | expansion | hongyadong | 7 | 1674 | 415 | 0 | 1674 |
| 7,3 | expansion | dongshuimen | 4 | 912 | 322 | 0 | 912 |
| 8,3 | expansion | dongshuimen | 8 | 1836 | 502 | 0 | 1836 |
| 9,3 | expansion | dongshuimen | 0 | 0 | 0 | 0 | 0 |
| 10,3 | expansion | dongshuimen | 4 | 704 | 336 | 100 | 804 |
| 11,3 | expansion | dongshuimen | 1 | 254 | 100 | 890 | 1144 |
| -3,4 | expansion | tongyuanmen | 1 | 254 | 164 | 1042 | 1296 |
| -2,4 | expansion | linjiangmen | 2 | 456 | 131 | 470 | 926 |
| -1,4 | expansion | linjiangmen | 4 | 860 | 243 | 0 | 860 |
| 0,4 | shipped | jiefangbei | 3 | 1314 | 1314 | 0 | 1314 |
| 1,4 | shipped | jiefangbei | 1 | 392 | 392 | 0 | 392 |
| 2,4 | shipped | jiefangbei | 1 | 392 | 392 | 0 | 392 |
| 3,4 | shipped | jiefangbei | 2 | 646 | 646 | 0 | 646 |
| 4,4 | shipped | jiefangbei | 5 | 1684 | 1684 | 0 | 1684 |
| 5,4 | shipped | jiefangbei | 1 | 392 | 392 | 0 | 392 |
| 6,4 | expansion | jiefangbei | 3 | 710 | 207 | 0 | 710 |
| 7,4 | expansion | dongshuimen | 7 | 1622 | 472 | 0 | 1622 |
| 8,4 | expansion | dongshuimen | 2 | 456 | 247 | 0 | 456 |
| 9,4 | expansion | dongshuimen | 11 | 1958 | 618 | 0 | 1958 |
| 10,4 | expansion | dongshuimen | 11 | 2026 | 511 | 1780 | 3806 |
| -4,5 | expansion | tongyuanmen | 0 | 0 | 0 | 850 | 850 |
| -3,5 | expansion | tongyuanmen | 1 | 202 | 125 | 432 | 634 |
| -2,5 | expansion | tongyuanmen | 2 | 784 | 258 | 0 | 784 |
| -1,5 | expansion | jiefangbei | 0 | 0 | 0 | 0 | 0 |
| 0,5 | shipped | jiefangbei | 4 | 1292 | 1292 | 0 | 1292 |
| 1,5 | shipped | jiefangbei | 2 | 508 | 508 | 0 | 508 |
| 2,5 | shipped | jiefangbei | 1 | 254 | 254 | 0 | 254 |
| 3,5 | shipped | jiefangbei | 2 | 646 | 646 | 0 | 646 |
| 4,5 | shipped | jiefangbei | 1 | 392 | 392 | 0 | 392 |
| 5,5 | shipped | jiefangbei | 4 | 1430 | 1430 | 0 | 1430 |
| 6,5 | expansion | jiefangbei | 2 | 508 | 170 | 0 | 508 |
| 7,5 | expansion | dongshuimen | 3 | 762 | 296 | 0 | 762 |
| 8,5 | expansion | dongshuimen | 1 | 392 | 182 | 0 | 392 |
| 9,5 | expansion | dongshuimen | 8 | 1420 | 483 | 688 | 2108 |
| 10,5 | expansion | dongshuimen | 2 | 364 | 212 | 500 | 864 |
| -5,6 | expansion | tongyuanmen | 0 | 0 | 0 | 872 | 872 |
| -4,6 | expansion | tongyuanmen | 2 | 456 | 216 | 408 | 864 |
| -3,6 | expansion | tongyuanmen | 13 | 2990 | 762 | 0 | 2990 |
| -2,6 | expansion | tongyuanmen | 14 | 2828 | 705 | 0 | 2828 |
| -1,6 | expansion | jiefangbei | 19 | 3942 | 865 | 0 | 3942 |
| 0,6 | shipped | jiefangbei | 4 | 1464 | 1464 | 0 | 1464 |
| 1,6 | shipped | jiefangbei | 4 | 1540 | 1540 | 0 | 1540 |
| 2,6 | shipped | jiefangbei | 1 | 392 | 392 | 0 | 392 |
| 3,6 | shipped | jiefangbei | 4 | 1108 | 1108 | 0 | 1108 |
| 4,6 | shipped | jiefangbei | 2 | 704 | 704 | 0 | 704 |
| 5,6 | shipped | jiefangbei | 11 | 2994 | 2994 | 0 | 2994 |
| 6,6 | expansion | taipingmen | 1 | 254 | 138 | 0 | 254 |
| 7,6 | expansion | taipingmen | 4 | 1016 | 365 | 0 | 1016 |
| 8,6 | expansion | taipingmen | 1 | 254 | 109 | 282 | 536 |
| 9,6 | expansion | dongshuimen | 0 | 0 | 0 | 1496 | 1496 |
| -6,7 | expansion | tongyuanmen | 0 | 0 | 0 | 670 | 670 |
| -5,7 | expansion | tongyuanmen | 2 | 456 | 170 | 1008 | 1464 |
| -4,7 | expansion | tongyuanmen | 1 | 202 | 100 | 0 | 202 |
| -3,7 | expansion | tongyuanmen | 3 | 658 | 281 | 0 | 658 |
| -2,7 | expansion | tongyuanmen | 3 | 958 | 303 | 0 | 958 |
| -1,7 | expansion | jiefangbei | 3 | 826 | 364 | 0 | 826 |
| 0,7 | expansion | jiefangbei | 2 | 508 | 213 | 0 | 508 |
| 1,7 | expansion | jiefangbei | 0 | 0 | 0 | 0 | 0 |
| 2,7 | expansion | jiefangbei | 1 | 254 | 92 | 0 | 254 |
| 3,7 | expansion | jiefangbei | 2 | 756 | 316 | 0 | 756 |
| 4,7 | expansion | jiefangbei | 2 | 508 | 140 | 0 | 508 |
| 5,7 | expansion | taipingmen | 5 | 1166 | 314 | 0 | 1166 |
| 6,7 | expansion | taipingmen | 4 | 912 | 318 | 0 | 912 |
| 7,7 | expansion | taipingmen | 2 | 508 | 228 | 0 | 508 |
| 8,7 | expansion | taipingmen | 3 | 554 | 164 | 1162 | 1716 |
| -6,8 | expansion | tongyuanmen | 2 | 456 | 182 | 952 | 1408 |
| -5,8 | expansion | tongyuanmen | 9 | 1842 | 528 | 0 | 1842 |
| -4,8 | expansion | tongyuanmen | 4 | 964 | 327 | 0 | 964 |
| -3,8 | expansion | tongyuanmen | 3 | 710 | 238 | 0 | 710 |
| -2,8 | expansion | tongyuanmen | 1 | 502 | 168 | 0 | 502 |
| -1,8 | expansion | jiefangbei | 0 | 0 | 0 | 0 | 0 |
| 0,8 | expansion | jiefangbei | 2 | 456 | 151 | 0 | 456 |
| 1,8 | expansion | jiefangbei | 5 | 1062 | 320 | 0 | 1062 |
| 2,8 | expansion | jiefangbei | 0 | 0 | 0 | 0 | 0 |
| 3,8 | expansion | jiefangbei | 3 | 710 | 255 | 0 | 710 |
| 4,8 | expansion | taipingmen | 3 | 658 | 267 | 0 | 658 |
| 5,8 | expansion | taipingmen | 5 | 1114 | 286 | 0 | 1114 |
| 6,8 | expansion | taipingmen | 3 | 710 | 203 | 0 | 710 |
| 7,8 | expansion | taipingmen | 1 | 254 | 116 | 996 | 1250 |
| 8,8 | expansion | taipingmen | 0 | 0 | 0 | 200 | 200 |
| -6,9 | expansion | tongyuanmen | 9 | 1870 | 434 | 952 | 2822 |
| -5,9 | expansion | tongyuanmen | 2 | 404 | 143 | 0 | 404 |
| -4,9 | expansion | nanjimen | 3 | 658 | 248 | 0 | 658 |
| -3,9 | expansion | nanjimen | 7 | 1674 | 464 | 0 | 1674 |
| -2,9 | expansion | nanjimen | 3 | 710 | 259 | 0 | 710 |
| -1,9 | expansion | nanjimen | 11 | 1962 | 563 | 0 | 1962 |
| 0,9 | expansion | jiefangbei | 7 | 1414 | 332 | 0 | 1414 |
| 1,9 | expansion | jiefangbei | 6 | 1264 | 357 | 0 | 1264 |
| 2,9 | expansion | jiefangbei | 8 | 1720 | 528 | 0 | 1720 |
| 3,9 | expansion | taipingmen | 6 | 1696 | 478 | 0 | 1696 |
| 4,9 | expansion | taipingmen | 4 | 1292 | 406 | 0 | 1292 |
| 5,9 | expansion | taipingmen | 4 | 1016 | 259 | 0 | 1016 |
| 6,9 | expansion | taipingmen | 3 | 710 | 327 | 1440 | 2150 |
| 7,9 | expansion | taipingmen | 0 | 0 | 0 | 542 | 542 |
| -7,10 | expansion | nanjimen | 0 | 0 | 0 | 1218 | 1218 |
| -6,10 | expansion | nanjimen | 3 | 606 | 268 | 618 | 1224 |
| -5,10 | expansion | nanjimen | 2 | 508 | 214 | 0 | 508 |
| -4,10 | expansion | nanjimen | 7 | 1674 | 490 | 0 | 1674 |
| -3,10 | expansion | nanjimen | 1 | 254 | 138 | 0 | 254 |
| -2,10 | expansion | nanjimen | 3 | 1010 | 342 | 0 | 1010 |
| -1,10 | expansion | nanjimen | 17 | 3238 | 777 | 0 | 3238 |
| 0,10 | expansion | nanjimen | 12 | 2332 | 614 | 0 | 2332 |
| 1,10 | expansion | jiefangbei | 13 | 2754 | 712 | 0 | 2754 |
| 2,10 | expansion | taipingmen | 4 | 860 | 297 | 0 | 860 |
| 3,10 | expansion | taipingmen | 2 | 784 | 335 | 0 | 784 |
| 4,10 | expansion | taipingmen | 8 | 1824 | 481 | 0 | 1824 |
| 5,10 | expansion | taipingmen | 4 | 808 | 300 | 1262 | 2070 |
| 6,10 | expansion | taipingmen | 0 | 0 | 0 | 448 | 448 |
| -6,11 | expansion | nanjimen | 1 | 150 | 100 | 746 | 896 |
| -5,11 | expansion | nanjimen | 4 | 912 | 304 | 1000 | 1912 |
| -4,11 | expansion | nanjimen | 4 | 1102 | 340 | 1030 | 2132 |
| -3,11 | expansion | nanjimen | 2 | 784 | 334 | 0 | 784 |
| -2,11 | expansion | nanjimen | 3 | 1010 | 418 | 0 | 1010 |
| -1,11 | expansion | nanjimen | 2 | 456 | 155 | 0 | 456 |
| 0,11 | expansion | nanjimen | 1 | 254 | 138 | 0 | 254 |
| 1,11 | expansion | nanjimen | 7 | 1674 | 427 | 32 | 1706 |
| 2,11 | expansion | taipingmen | 4 | 912 | 245 | 1794 | 2706 |
| 3,11 | expansion | taipingmen | 3 | 762 | 282 | 1554 | 2316 |
| 4,11 | expansion | taipingmen | 3 | 606 | 186 | 1310 | 1916 |
| 5,11 | expansion | taipingmen | 0 | 0 | 0 | 424 | 424 |
| -4,12 | expansion | nanjimen | 0 | 0 | 0 | 204 | 204 |
| -3,12 | expansion | nanjimen | 1 | 254 | 126 | 1008 | 1262 |
| -2,12 | expansion | nanjimen | 1 | 254 | 146 | 1712 | 1966 |
| -1,12 | expansion | nanjimen | 3 | 900 | 373 | 958 | 1858 |
| 0,12 | expansion | nanjimen | 0 | 0 | 0 | 982 | 982 |
| 1,12 | expansion | nanjimen | 3 | 658 | 327 | 974 | 1632 |
| 3,12 | expansion | taipingmen | 0 | 0 | 0 | 220 | 220 |

Streaming cost model: a chunk draws its LOD0 batches below 260 m and its merged,
decimated HLOD beyond; a wall run draws LOD0 below 700 m and its decimated body
out to the fog limit (1.8 km). Worst-case far frame = 79,519
(chunk HLODs) + 7,544 (wall LOD1) ≈
87,063 triangles, one draw per chunk/run.

## 6. Colliders

* 648 oriented wall chords (8 m each, yaw = local tangent) cover the circuit;
  the openings are excluded, so an open gate is a passage.
* 24 tower boxes for the 12 gates that have towers (`surveyed` 8 + `derived` 4).
* Closed-gate doors rely on the destructible batch trimesh collider, which is
  rebuilt from the carved triangles — breaching the door opens the passage.
* The extension ground gets its own static trimesh, so the player can walk the
  141 new cells instead of falling through the slice's terrain collider.

Runtime log confirms: `[cq-wall] colliders oriented=672` and
`[cq-wall] extension ground trimesh installed=true`.

## 7. Captures

| File | Shot | Camera | TOD |
| --- | --- | --- | --- |
| [wall_gate.png](wall_gate.png) | Renhe Gate (人和门), closed, surveyed | cam (674.6, 29.5, 1440.7) → look (641.8, 37.0, 1414.5) | 17:18 |
| [overview.png](overview.png) | Wall circuit + 141-cell expansion from the south-east | cam (900, 200, 1400) → look (430, 25, 820) | 17:36 |
| [old_city_above.png](old_city_above.png) | Walled old city from above, south wall in the foreground | cam (620, 260, 1760) → look (620, 0, 1000) | 17:36 |

All three are 1600×900, `--no-hud`, rendered by the game binary on llvmpipe
(Vulkan software rasteriser). The wall face in the gate shot is dusk-lit; the
two aerials are 17:36 with the engine's standard fog, which is why the far
skyline fades.

## 8. Reproduce

```bash
python3 tools/build_cq_walled_frame.py --check      # plan → document is in sync
cargo build -p GTCSA                                # or the release profile
./target/debug/GTCSA --map chongqing_cbd --cq-wall-budget budget.json
./target/debug/GTCSA --map chongqing_cbd --tod 17.3 \
  --cam-pos 674.6,29.5,1440.7 --look-at 641.8,37,1414.5 \
  --screenshot wall_gate.png --screenshot-size 1600x900 --warmup 30 --no-hud
cargo test --workspace
```

`cargo test --workspace`: 770 GTCSA tests + 15 + 6 + 21 + 27 + 84 + 4 + 3 + 6 pass
(1 ignored), including the seven walled-frame tests (document/frame, circuit
length, wall section thickness/batter, gate holes and bearings, doors, 183-cell
budget, flat water, byte-identical shipped digest).

## 9. Limitations / not verified

* No discrete GPU: captures and the collider smoke ran on llvmpipe; frame time is
  not representative. Triangle counts are geometry counts, not measured GPU cost.
* Wall breaching is wired to the CBD demolition profile but was not exercised
  end-to-end in a capture; the door's collider rebuild is engine behaviour shared
  with CBD facades, not separately re-verified here.
* The wall collider boxes stay solid after a wall (not gate-door) breach; only the
  gate doors are required to open a passage and they use the destructible collider.
* Gate dimensions (clear width, tower size/height, lintel) are a reconstruction
  policy per evidence grade, not surveyed values; the plan records the circuit,
  evidence grade and openness only.
* Ground/street/water are simple surfaces: the water is a flat plane, streets are
  ribbons, and 565 of the plan's network ways are drawn (tunnels skipped).
* Textures reuse the existing CC0 `cq_*` packs; the wall uses the granite pack.
