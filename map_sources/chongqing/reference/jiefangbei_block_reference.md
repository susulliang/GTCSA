# 解放碑 (Jiefangbei) block — real-world reference brief

Status: research note for the Chongqing map slice. Reference only — **no third-party imagery is committed**.
Owner: 参考影像研究员 (TeamCQ2077). Writes confined to `map_sources/chongqing/reference/`.

## 0. Datum, method, confidence

| Item | Value | Source / method |
|---|---|---|
| Monument centre | 29.560110 N, 106.573357 E | OSM node "抗战胜利纪功碑暨人民解放纪念碑" via Photon, 2026-12 |
| Plaza deck level | **249 m ASL** (±2 m), taken as local datum ±0.00 | 重庆日报 "山脊…延展到解放碑，海拔上升到249米"; 华龙网 "重庆塔所在地海拔为249米" |
| Peninsula spot heights | 朝天门 168 m, 解放碑 249 m, 枇杷山 340 m, 鹅岭 394 m | 渝中区国土空间生态修复规划 (2021–2035) |
| Building positions | OSM building polygons (bbox centre) → distance/bearing from monument | Photon/OSM query; ±10 m horizontal |
| Building footprints | OSM axis-aligned bbox; tower shafts smaller where a podium exists | OSM; ±3 m, not a survey |
| Street widths | 2003 《解放碑中心片区城市设计》 road inventory (length × 路幅) | book118 doc 57766368 |
| Ground profile between buildings | interpolated between published spot heights; **not surveyed, ±5 m** | derived |

Convention: bearings are true-north clockwise from the monument; distances are ground-plane metres from the monument centre.
Anything marked **(est)** or **(?)** is an estimate and must not be treated as verified.

## 1. Massing table — towers and podiums within ~500 m

| # | Building | Height (m) | Floors | Footprint (m, bbox) | Dist. / bearing | Facade | Dominant colour | Height source |
|---|---|---|---|---|---|---|---|---|
| 1 | 重庆环球金融中心 WFC | **339** | 72 | 65 × 64 (podium); shaft ≈45×45 tapering | 215 m / 022° | Tapered curtain glass, triangulated crown | pale blue-green `#b0cbda` lit, `#7d9aa8` shade | CTBUH Skyscraper Center (339 m / 72 fl, 2015) |
| 2 | 英利国际金融中心 Yingli IFC | **288** (318 to rooftop plant) | 58 | podium 107 × 116; shaft ≈50×45 | 239 m / 229° | Curtain glass over stone base | silver-blue `#c3d2d8` | 英利 official / 搜楼 (288 m, 58F, 2011-12) |
| 3 | 重庆世界贸易中心 WTC | **262** | 62 | 87 × 86 (block); shaft ≈45×45 | 245 m / 286° | Mixed: granite podium + blue-grey glass | `#8fa3ad` | 房天下/焦点 (262 m, 62F, 2006); 2026 govt article repeats 262 m |
| 4 | 新华国际 Xinhua Int'l | **238.6** | 53 (+4 basement) | 48 × 61 | 160 m / 201° | Glass with vertical stone piers | `#b9c3c6` piers / `#4a5a63` glass | 新华国际 official (238.6 m, 53F, 2010) |
| 5 | 重庆时代广场 Times Square | **195** | 41 (3×38F + 1×43F) | block 107 × 102 | 104 m / 357° | Stone/panel with punched windows | beige `#cfc7b6` | 新浪 2013 tower list (195 m/41F); cqadi project record |
| 6 | JW 万豪 JW Marriott | **155 roof / 178 spire** | 45 (+5 basement) | ≈45 × 40 | 595 m / 271° | Cream stone + dark glass banding | `#d8cfc0` | SkyscraperPage (roof 509 ft, spire 584 ft, 45F, 1999) |
| 7 | 大都会东方广场 Metropolitan Oriental Plaza | **144.7** office / **136.7** hotel tower; podium **33** | 34 / 33 / 8 | block 133 × 192 | 200 m / 078° | 1997 granite + tile podium, renovated 2020 | `#c9b6a6`, maroon `#7a4a42` | 房天下/本地宝 project data (136.65 m 33F; 144.7 m 34F; podium 33 m) |
| 8 | 重庆塔 Chongqing Tower (**unbuilt**) | 431 planned / 101F; 2025–26 proposal to cap ≈250 m | 101 | pit only | ≈300 m / 250° **(?)** | None — 8 basement levels, exposed concrete "city pit" | `#8a8f8c` | 人民网 2016 (430 m); aroundus (431 m/101F); 渝中区 2026 plan report "重庆塔…未完成处置" |
| 9 | 来福士 T3N / T4N (朝天门) | **354.5** | 67 | sail plan: 31 m E–W × 45–61 m N–S | 1,250 m / 048° | Silver aluminium + glass sail | `#d9e2e6` | 央广网 (T4N 350 m/67F); CapitaLand (2×350, 6×250) |
| 10 | 来福士 T1/T2/T5/T6 (250 m class) | 250 architectural (227–238 structural) | 46–48 | as above | 1,250 m / 048° | same | same | 掌阅 project book; 银火 project notes |
| 11 | 重庆百货 重百大楼 | ≈70 **(est)** | ~12 **(est)** | 64 × 75 | 68 m / 248° | Concrete panel + full-height LED signage | `#b7b3a8` | no published height found — floor count from street observation |
| 12 | 国泰广场 Guotai Plaza | ≈40 **(est)** | ~8 **(est)** | block 143 × 255 **(?)** | 213 m / 338° | Panel + glazed mall front | `#c2bcae` | no published height |
| 13 | 王府井百货 / 环球购物中心 | ≈40 (WFC podium) **(est)** | 6–8 | inside WFC block | 215 m / 022° | Glass + LED media wall | `#9fb4bf` | — |
| 14 | 重庆书城 | ≈35 **(est)** | 8 | ≈40 × 35 | 70 m / 270° | Stone panel, punched windows | `#bfb6a4` | — |
| 15 | 解放碑地下环道 portals | −8 to −12 (below deck) | — | ring under plaza | 0 m | concrete | `#8f8f8b` | 2020 商务部 evaluation note |

Notes
- WFC is sometimes quoted as 79 floors; CTBUH's 72 is used here as the architectural count.
- Yingli: 288 m is the roof/architectural figure most sources use; 318 m refers to the top of rooftop plant.
- 重庆塔 has been on hold since 2002 (only 8 basement levels built) and is now proposed at ≈250 m; treat as **absent or a pit** in the slice, not a 431 m tower.
- Raffles City is 1.25 km outside the 500 m ring but is the only 300 m+ object on the NE horizon — it must be in the distant skyline ring, not the block mesh.

## 2. Plaza and street layout

**Plaza.** OSM `place=square 解放碑广场` polygon: **106 m E–W × 102 m N–S** (≈1.08 ha), centred on the monument. This is the widened node of the pedestrian cross, not the 400 × 300 m "解放碑商圈" figure that some encyclopaedias quote (that is the wider commercial district, 2.24–2.44 ha of pedestrian surface in the 1997 scheme).

**Monument.** Octagonal shaft, side 2.55 m, total height **27.5 m**, 8 internal levels (spiral stair), clock + direction vanes + anemometer at top, front face oriented **north-by-east**. Three-tier marble base (枫叶红 granite cladding after the restoration), 8 engaged columns. Fenced/planted enclosure ≈**24 × 24 m** (OSM bbox; matches the 642 m² protection area). Circular flower bed around the base 280 m² (planted 1958). Plaza deck sits ≈1.2–1.8 m below the base platform; steps on all four sides (the attached photo shows the south-west flight, 7–9 risers).

**Streets** (2003 survey, 路幅 = kerb-to-kerb width):

| Street | Role | Length | Width | Pedestrianised |
|---|---|---|---|---|
| 民族路 (Minzu Rd) | main N–NE radial to 小什字 / 朝天门 | 560 m (mall) + 443 m (carriageway) | **30 m** mall / 24 m road | mall segment yes (1997) |
| 邹容路 (Zourong Rd) | E–W radial, plaza → 小什字 (E) and WTC (W) | 303 m (mall) + 418 m (carriageway) | **30 m** mall / 30 m road | mall segment yes |
| 民权路 (Minquan Rd) | SW radial to 较场口 | 380 m | **22 m** | partly; repaved 2020 |
| 八一路 (Bayi Rd) | S radial, 好吃街 food street | 186 m (mall) + 364 m (road) | **22 m** | full pedestrian since 2020 |
| 青年路 (Qingnian Rd) | W radial, past 时代广场 / JW Marriott | 470 m | **20 m** | full pedestrian since 2020 |
| 中华路 (Zhonghua Rd) | NW, to 临江门 | 715 m | 18 m | no |
| 民生路 (Minsheng Rd) | W, to 七星岗 | 545 m | 16 m | no |
| 五一路 (Wuyi Rd) | N of 大都会 | 728 m | 24 m | repaved 2020 |
| 新华路 (Xinhua Rd) | E, toward 小什字 | 1,145 m | 22 m | no |
| 大同路 (Datong Rd) | NW | 368 m | 20 m | repaved 2020 |

The cross is rotated roughly 30° from N–S: 民族路 leaves at ≈020–025°, 邹容路 at ≈075°, 民权路 at ≈215°, 八一路 at ≈170°. (Bearings cross-checked against 民族路77号 WFC at 022°, 邹容路68号 大都会 at 078°, 民权路40号 英利 at 229°. Take final centrelines from OSM when the block is cut.)

**Streetscape**
- Paving: 40,000+ granite tiles in the 1997 works; warm grey `#9a9a94`, 600 × 300 mm modules laid with the long edge parallel to the street axis; a darker band (~1.2 m) marks the plaza perimeter.
- Trees: 小叶榕 (Ficus microcarpa) in raised tree pits along both edges of the malls, 8–10 m spacing, 6–8 m canopy, 4–6 m clear trunk — they read as a continuous low canopy at 4–10 m, which is the main mid-height occluder in the slice.
- Lamps: white multi-globe clusters (5 globes, ~6 m column) at 25–30 m spacing, plus taller twin-head poles on the carriageway edges. In the attached photo the globes read as the brightest small highlights in the lower third.
- Seating/planters: timber benches, 花钵 and seasonal flower beds (orange/marigold `#b98040`), low granite kerb planters.
- LED: large-format media on 重百 (west), 大都会 (east) and 王府井/WFC podium (north) — three of the four plaza walls carry emissive screens at 8–30 m.
- Setbacks: retail frontage sits 0–3 m from the mall edge (continuous street wall); 4–8 storey podiums; tower shafts set back 12–30 m behind the podium line, so the plaza reads as a low bowl ringed by glass above ~30 m.
- Level changes: plaza essentially flat; monument podium +1.5 m; 大都会 has a **sunken plaza** on the 八一路 side (−6 m, 3-storey void, escalators + stair); 解放碑地下环道 beneath the deck (−8 to −12 m) with 4 vehicle portals; 轨道2号线 runs elevated along the 嘉陵江 side near 临江门 (500 m N), visible as a viaduct from the north exit.

## 3. Cross-sections

Projected sections through the monument: buildings within ±60 m of the section line are projected onto it at their true height. Deck = 249 m ASL = ±0.00. Ground values between buildings are interpolated between published spot heights and are **±5 m, not surveyed**.

### 3.1 North–South (x = 0, through the monument), south → north

| y (m) | Element | Ground (m ASL) | Height (m) | Top (m ASL) |
|---|---|---|---|---|
| −420 | 较场口 edge, 5–7F mixed blocks | 222 | 25 | 247 |
| −300 | 八一路 food-street frontage | 228 | 20 | 248 |
| −190 … −152 | 新华国际 (45–70 m W of line) | 240 | 238.6 | **479** |
| −100 … −60 | 重百 block (25 m W) | 245 | 70 (est) | 315 |
| −30 … +30 | **解放碑广场**, monument | 249 | 27.5 | **276.5** |
| +53 … +155 | 时代广场 | 249 | 195 | **444** |
| +90 … +308 | 国泰广场 (25 m W) | 247 | 40 (est) | 287 |
| +168 … +232 | WFC (47 m E) | 250 | 339 | **589** |
| +420 | 临江门, Line 2 viaduct + 洪崖洞 rim | 236 | — | — |

```
 N  +589 ┤                    ██ WFC
    +444 ┤              ██ 时代广场
    +276 ┤        ▕碑▏ 27.5
    +249 ┤━━━━━━━━━━━━━━━━━━━━━━━━  deck
    +315 ┤   ██ 重百          (behind)
    +247 ┤ ▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁▁ 较场口 fall
         └───┬────┬────┬────┬───
           −420  −150   0   +230  +420  (m)
```

### 3.2 East–West (y = 0, through the monument), west → east

| x (m) | Element | Ground (m ASL) | Height (m) | Top (m ASL) |
|---|---|---|---|---|
| −420 | 民生路 blocks | 240 | 50 | 290 |
| −250 … −190 | 世界贸易中心 WTC (20–110 m N) | 246 | 262 | **508** |
| −90 … −25 | 重百大楼 | 247 | 70 (est) | 317 |
| −10 … +10 | **monument** | 249 | 27.5 | **276.5** |
| +130 … +260 | 大都会: 8F podium / towers | 248 | 33 / 144.7 | 281 / **393** |
| +420 | 新华路 blocks (to 小什字) | 240 | 80 | 320 |

```
 W  +508 ┤        ██ WTC
    +393 ┤                        ██ 大都会
    +276 ┤      ▕碑▏
    +249 ┤━━━━━━━━━━━━━━━━━━━━━━━━━━━━  deck
         └────┬──────┬───┬──────┬────
           −420   −220   0    +200  +420  (m)
```

### 3.3 Distant NE silhouette (for the skyline ring, not the block)

| Object | Distance | Bearing | Base (m ASL) | Height | Top |
|---|---|---|---|---|---|
| 来福士 T3N/T4N | 1,250 m | 048° | ≈175 | 354.5 | **≈530** |
| 来福士 250 m towers | 1,250 m | 048° | ≈180 | 250 | ≈430 |
| 南山 春天岭 (backdrop) | 6–8 km | 090–110° | — | — | 681 |

Sightline consequence: from the plaza, WFC subtends ≈58° of vertical angle (fills the north sky, its crown exits most upward camera framings); Raffles City subtends only ≈12.6° and sits *below* the plaza's horizon line made by 大都会/时代广场 roofs. The correct in-game read is "WFC looms immediately north, Raffles is a low silver sail far NE, never a second looming tower".

## 4. Multi-angle image references (links only — nothing committed)

All Wikimedia Commons files are individually licensed; licences vary per file (many CC BY-SA 4.0, some CC0). **Decision: link only, do not commit** — BY-SA is incompatible with shipping art, and no file has been re-licensed for us. Verify the licence box on each file page before any use.

| # | View | Link | Camera (position / direction) | Licence status |
|---|---|---|---|---|
| 1 | Plaza level, south side | https://commons.wikimedia.org/wiki/File:Chongqing,_January_22,_2024.jpg | Standing on the 八一路/民权路 corner ≈35–45 m SSW of the monument, looking NNE (≈020°) so WFC closes the frame behind the shaft | check file page (Commons) |
| 2 | Plaza level, west, monument + 重百 LED | https://commons.wikimedia.org/wiki/File:Jiefangbei_CBD_31339-Chongqing_(46298279662).jpg | 民权路 mall edge ≈40 m W, looking E across the monument toward 大都会 | check file page |
| 3 | From 民族路 (north approach) | https://commons.wikimedia.org/wiki/File:Jiefangbei_CBD_31341-Chongqing_(32476721438).jpg | On 民族路 mall ≈150–200 m NNE of the plaza, looking SSW down the street axis onto the monument | check file page |
| 4 | Yingli IFC from street | https://commons.wikimedia.org/wiki/File:Jiefangbei_CBD_31334-Chongqing_(45625478034)_(Yingli_Tower).jpg | Base of 民权路 / 八一广场, looking SW and up (≈230°) at the 288 m shaft | check file page |
| 5 | Elevated / rooftop panorama | https://commons.wikimedia.org/wiki/File:Chongqing_-_Jiefangbei.jpg | Approx. 150–200 m up on a podium roof SE of the plaza, wide pan W→N; the 4793 × 1669 strip is the best single skyline silhouette reference | check file page |
| 6 | Aerial / drone | https://commons.wikimedia.org/wiki/File:Jiefangbei_CBD_20240721.jpg | 12,032 × 9,024 ortho-like oblique from the S at ≈300 m, looking N over the plaza — use for block massing traces | check file page |
| 7 | Night, plaza | https://commons.wikimedia.org/wiki/File:2015解放碑-除夕之夜_-_panoramio.jpg | Plaza level, SW corner, looking N at the floodlit shaft; shows lamp globes and LED walls at their night balance | check file page (Panoramio import) |
| 8 | Night skyline | https://commons.wikimedia.org/wiki/File:2015解放碑-除夕之夜2_-_panoramio.jpg | Same night, wider: WFC crown + 时代广场 crown lighting | check file page |
| 9 | Street-level walkthrough collection | https://commons.wikimedia.org/wiki/Category:Chongqing_People%27s_Liberation_Monument | 47 files, mostly plaza-level orbits of the monument — pick per angle | per file |
| 10 | Block/skyline collection | https://commons.wikimedia.org/wiki/Category:Jiefangbei | 20+ CBD files incl. construction-era shots | per file |

Fallback for verified camera poses (all figures above marked "check" are inferred from title/aspect, not from EXIF): Mapillary has continuous capture on 民族路 / 民权路 / 邹容路; query the coverage map at https://www.mapillary.com/app/?lat=29.5601&lng=106.5734&z=17 and note the image key for each reference angle. Mapillary imagery is CC BY-SA 4.0 — link only, same restriction.

The user-supplied photo (`file_oedzgjuo22bg6.`) is used as colour/scale evidence only: monument centred, WFC closing the left of frame, eastern LED block right, 7–9 steps to the base, 5-globe lamp posts at both edges, orange flower beds. Its framing implies a camera ≈35–45 m from the shaft at azimuth ≈045–050°, i.e. between 民权路 and 邹容路 on the south-west side.

## 5. Facade palette and texture-family mapping

Hex values marked *(photo)* are medians sampled from the supplied photo — the frame is hazy and over-exposed (sky `#f7fcff`), so use hue relationships, not absolute values. *(inferred)* values are material-based estimates for buildings not in that frame.

| Element | Hex | Material | Texture family | Fit |
|---|---|---|---|---|
| WFC shaft | `#b0cbda` (photo) / `#7d9aa8` shade | coated unitised curtain wall, 1.5 m module, horizontal shadow band every 4 floors | `cq_curtain_glass` | good |
| WFC crown | `#c9d6dd` | perforated metal + glass fin | `cq_curtain_glass` (fin mask) | partial |
| 英利 IFC | `#c3d2d8` | silver-blue curtain wall, stone fin base | `cq_curtain_glass` + `cq_stained_concrete` base | good |
| WTC | `#8fa3ad` / granite `#a8998a` | blue-grey glass over pink-grey granite podium; 1,400 m² helipad roof | `cq_office_grid` + `cq_stained_concrete` | good |
| 新华国际 | piers `#b9c3c6`, glass `#4a5a63` | stone piers + recessed dark glass, 3-floor rhythm | `cq_office_grid` | good |
| 时代广场 | `#cfc7b6` | precast panel + punched window, beige | `cq_office_grid` (panel variant) | partial — needs panel joints |
| 大都会 podium | `#c9b6a6` / `#7a4a42` | 1997 polished granite + maroon tile band; 2020 dark-metal shopfronts | `cq_old_tiles` + `cq_stained_concrete` | good |
| JW Marriott | `#d8cfc0` | cream stone, horizontal dark glass band per floor | `cq_stained_concrete` | good |
| 重百 / 新世纪 | `#b7b3a8` | painted concrete panel, fully covered by LED at 8–20 m | `cq_stained_concrete` | good (facade mostly hidden) |
| 国泰广场 | `#c2bcae` | panel + glazed mall front | `cq_office_grid` | partial |
| 来福士 sails | `#d9e2e6` | anodised aluminium sail + low-iron glass, 31 m-wide plan | none | **gap** — propose `cq_sail_panel` |
| 重庆塔 pit | `#8a8f8c` | raw concrete, rebar, standing water | `cq_stained_concrete` | good |
| Monument shaft | `#ddd3c2` (photo) | cream 洗石 concrete, 8 engaged columns | none | **gap** — propose `cq_monument_stone` |
| Monument base | `#b99d82` (photo) | 枫叶红 granite, 3 tiers | none | **gap** — propose `cq_granite_plinth` |
| Plaza paving | `#9a9a94` | flamed granite 600×300, darker perimeter band | none | **gap** — propose `cq_polished_granite` |
| LED media walls | cool `#2b6fb5`, warm `#e0a34a` | emissive, 8–30 m, animated | none | **gap** — needs emissive `cq_led_media` |
| Street trees | `#6b7a4a` | 小叶榕 canopy | (foliage atlas) | n/a |
| Flower beds | `#b98040` (photo) | seasonal planting | (foliage atlas) | n/a |
| Fog / haze | `#f7fcff` → `#cfd8de` | humidity haze, 60–75% RH typical | (weather) | n/a |

`map_sources/chongqing/textures/` is **not present in this workspace snapshot** (no ref, branch or working tree contains `map_sources/`), so the four family names above come from the brief, not from inspected files. The texture track must confirm exact names/paths before the map team binds them; treat every "gap" row as a request, not a finding.

## 6. Licensing ledger

| Source | URL | Licence | Attribution | Redistribution | Decision |
|---|---|---|---|---|---|
| CTBUH Skyscraper Center (WFC) | https://global.ctbuh.org/companies/4561 | site terms, data citation | "CTBUH Skyscraper Center" | facts only, no asset | cite in doc |
| SkyscraperPage (JW Marriott) | https://skyscraperpage.com/cities/?buildingID=21671 | site terms | "SkyscraperPage.com" | facts only | cite in doc |
| 重庆市人民政府 / 渝中区政府 (monument, plaza) | https://www.cq.gov.cn/zjcq/cycq/jplyxl/dsy/dsjp/202608/t20260826_15982337.html | gov public info | 重庆市人民政府网 | facts only | cite |
| 重庆日报 (ridge elevations) | https://www.cqrb.cn/zhongqingzhanggu/2025-02-06/2168642_pc.html | © 重庆日报 | — | quote short facts | cite |
| 渝中区国土空间生态修复规划 PDF | http://ghzrzyj.cq.gov.cn/zz/yzq/zwgk/jczwgk/stxf/202503/P020250313355693876153.pdf | gov public document | 重庆市渝中区规划和自然资源局 | facts only | cite |
| 解放碑中心片区城市设计 (2003) | https://m.book118.com/html/2016/1008/57766368.shtm | uploader copy, © original authors | — | road widths quoted as facts | cite, no copy |
| CapitaLand / 央广网 (Raffles City) | https://www.capitaland.com/en/about-capitaland/newsroom/news-releases/international/2021/may/RCCQ-scores-hat-trick-at-the-2021-CTBUH-Awards.html ; https://cq.cnr.cn/tp/20181112/t20181112_524412631.shtml | © CapitaLand / 央广网 | — | facts only | cite |
| OSM building/plaza geometry | https://www.openstreetmap.org (via Photon) | **ODbL 1.0** | "© OpenStreetMap contributors" | derived tables OK with attribution; do **not** ship OSM geometry as-is without ODbL compliance | cite + attribution string in map docs |
| Esri World Imagery tiles (used for eyeballing only) | https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer | Esri/vendor terms | Esri, Maxar, Earthstar | **no** redistribution, no derivative assets | analysis only, nothing saved |
| Wikimedia Commons photos | see §4 | per-file (CC BY-SA 4.0 / CC0 / others) | per file | BY-SA blocks shipping | **link only** |
| Mapillary | https://www.mapillary.com/app/?lat=29.5601&lng=106.5734&z=17 | CC BY-SA 4.0 | per contributor | **link only** | link only |

No files were downloaded into the repo. Tile/imagery work stayed in `/tmp` and only numeric measurements were carried over.

## 7. Game-space notes for the slice

- **Chokepoints.** The four mall mouths are 22–30 m wide and all pass through the plaza — a single 106 × 102 m arena with exactly four exits. Good for HUNT rotations, bad for vehicle entry (no road enters the deck).
- **Vertical routes.** 大都会 sunken plaza (−6 m) + escalators; 解放碑地下环道 portals (−8…−12 m); Line 2 viaduct 500 m N at 临江门; WFC podium roof ≈+40 m; 大都会 podium roof ≈+33 m. Two independent below-deck routes and one above-deck route is enough to make the plaza feel three-layered without inventing geometry.
- **Sightlines.** The monument (27.5 m) is the only object that breaks the deck plane; WFC's 339 m shaft is visible from every point of the plaza and is the natural compass. Keep the 106 m plaza diagonal clear so WFC → monument → 八一路 is one continuous sightline.
- **Silhouette.** From plaza level the ring of 33–45 m podiums hides everything beyond 300 m except WFC (58°) and the 时代广场/WTC tops; Raffles City must stay a low NE sail (12.6°). Getting this ratio wrong is the fastest way to break recognition.
- **Weather.** Summer humidity haze (`#cfd8de`) at 60–75% RH compresses contrast beyond 400 m — cheap fog is period-correct, not a cheat.

## Open questions
1. Verified heights/floors for 重百, 国泰广场, 王府井 podium and 重庆书城 — currently estimates.
2. Surveyed street centrelines and kerb offsets (my bearings come from building centroids).
3. Exact 重庆塔 site polygon and current proposal height (250 m cap is reported, not confirmed).
4. Does `map_sources/chongqing/textures/` exist in the texture track? Four families referenced, four gaps proposed.
5. Confirm 解放碑 protection-area dimensions against a survey drawing; 24 × 24 m is from an OSM bbox.
