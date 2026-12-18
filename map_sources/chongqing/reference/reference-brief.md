# Chongqing CBD — visual reference brief

**Audience:** map design + art for the second GTCSA city (`map_chongqing_*`).
**Status:** reference only. Not a runtime asset, not a layout authority, not a licence to
copy another game. Writes stay under `map_sources/chongqing/`.

Confidence tags used throughout:

- **[F]** fact, with a source link.
- **[I]** inference or reading of the sources — challenge it.
- **[P]** our proposal for GTCSA — cheap to change.

Companion files: `imagery-sources.md` (licence catalogue), `massing/chongqing-cbd-massing.svg`
(plan), `massing/vertical-stack.svg` (section), `samples/` (two committed, licence-clean images).

---

## 1. The reference game: 遗骸 / Last Remains

### 1.1 What is verifiable

| Item | Value | Source |
|---|---|---|
| Title | 遗骸 / Last Remains | Steam app 3267430 |
| Developer / publisher | Renderer Game Studios / Earn Alliance | Steam page |
| Early access | 2025-02-17, ¥59, "Mixed" (51% of 916 reviews) | Steam page |
| Setting | A zombie-overrun Chongqing; one city map at EA | Steam page, press |
| Map claim | "over 1500 mu" ≈ **1.0 km²** (1 mu = 666.7 m²) | [3DM](https://dl.3dmgame.com/pc/143239.html), [indienova](https://indienova.com/game/last-remains) |
| Interiors | **4000+ enterable rooms**, "over a hundred" distinct layouts | [developer letter](https://www.bilibili.com/opus/1006645969472716807) |
| Circulation | "many stairs and skybridges linking the city's roads", buildings at different heights, densely packed towers | Steam description |
| Players | 30 per match, PvPvE extraction (Tarkov-like), persistent stash | [3DM](https://dl.3dmgame.com/pc/143239.html) |
| Combat | stealth / parkour / melee primary; guns deliberately rare | developer letter, Q6 |
| Environment | continuously changing weather | [3DM](https://dl.3dmgame.com/pc/143239.html) |
| Landmarks at EA | Jiefangbei pedestrian street, Qiansimen bridge | [游侠](https://0day.ali213.net/html/2024/116689.html) |
| Landmarks deferred | Hongyadong, Raffles City, air-raid shelters ("防空洞") | developer letter, Q10 |
| Team position | small Chongqing team, UE5, custom interiors (not asset-store kits) | developer letter, Q4 |

The developer letter also states they deliberately kept sensitive government and
military sites out of the map (Q5). We should hold the same line.

### 1.2 Structural reading [I]

1. **The map is a volume, not a plane.** 4000 rooms over 1.0 km² is 250 m² of ground per
   room if the *entire* footprint were interior — it is not, so a typical room is probably
   30–80 m² and interiors are stacked densely in a minority of buildings. The street
   network is comparatively thin; streets are connectors, floors are the map.
2. **Verticality is continuous, not layered.** Stairs and skybridges join streets at
   different elevations, so a single route can cross four or five "ground" levels without
   ever entering a building lobby. The Chongqing reading of "8D" is *connectivity between
   levels*, not just tall buildings.
3. **Landmarks are the compass.** With few long sightlines and heavy interior play, named
   landmarks (Jiefangbei monument, the Qiansimen deck, the Hongyadong cliff) are how
   players re-orient. That is a navigation system disguised as set dressing.
4. **Scarcity forces route choice.** Rare guns plus a stealth-first loop means the map is
   tuned for avoidance and vertical escape, not for arena firefights.
5. **Extraction framing.** Everything is built around reaching a risky exit with loot.
   Roofs, bridge decks and river level are natural extraction surfaces.

### 1.3 Art direction, and how far we can trust it [I]

There is no public art bible; the store page, the developer letter and press coverage are
the only statements. What they support:

- **Grounded realism, not stylisation.** The pitch is "highly restored Chongqing", custom
  interiors, UE5. Expect overcast humid light, real signage, lived-in grime.
- **Humid, low-contrast, rainy.** Chongqing is a river basin with a long rainy season and
  very low wind (see §2.4). Screenshots in coverage read as flat grey daylight, wet
  asphalt, warm shop light against cool sky.
- **Dense vertical signage**, but Chinese commercial signage rather than cyberpunk neon.

**The important negative:** 遗骸 is *not* cyberpunk. GTCSA is. Copy the **spatial thesis**
(volume, continuous vertical connection, landmark navigation, extract framing) and the
**weather envelope** (humid overcast, wet ground, layered fog). Do **not** copy its palette,
its signage grammar, or any block layout.

### 1.4 Borrow / do not borrow

| Borrow | Why | Do not borrow | Why |
|---|---|---|---|
| Landmark-as-navigation | Fits our HUNT/RAID loops; cheap to implement as anchors | 4000 enterable rooms | Perf and content cost; our bots and netcode do not need it |
| Stairs + skybridges as the primary route grammar | The defining Chongqing affordance | Its specific block layout / interiors | Copyright, and it would look like a clone |
| Multi-level "ground" | Breaks the HK map's flat-road habit | Rare-gun scarcity | GTCSA is a tactical shooter; weapons are the core verb |
| Wet, foggy, low-contrast envelope | Matches the real city and our monsoon mode | Its realistic-only palette | We need cyberpunk contrast and emissive density |

---

## 2. Real Chongqing CBD morphology

### 2.1 Terrain and hydrology [F]

Yuzhong (渝中) is the peninsula between the Jialing (north/west) and the Yangtze
(south/east), joined at Chaotianmen at the east tip.

| Metric | Value | Source |
|---|---|---|
| District area | 23.24 km², of which 5.32 km² is river and riverbank | [渝中区国土空间生态保护修复规划 2021–2035 (PDF)](http://ghzrzyj.cq.gov.cn/zz/yzq/zwgk/jczwgk/stxf/202503/P020250313355693876153.pdf) |
| Land area (historic "mother city") | ≈9 km² | [重庆日报](https://www.cqrb.cn/zhongqingzhanggu/2025-02-06/2168642_pc.html) |
| Lowest point | Shazuijiao at the confluence, **167 m** | same PDF |
| Highest point | Eling, **394 m** (district figure; a 423.74 m boundary peak is also cited) | same PDF / [百科](https://m.baike.com/wiki/%E6%B8%9D%E4%B8%AD%E5%8C%BA/658276) |
| Relief | **227 m** across ~9 km² | same PDF |
| Ridge profile east→west | 168 m (confluence) → **249 m** (Jiefangbei) → **340 m** (Pipa Shan) → ~400 m (Eling) | [重庆日报](https://www.cqrb.cn/zhongqingzhanggu/2025-02-06/2168642_pc.html) |
| Slope character | "south-west high, north-east low, bulging in the middle"; steep cliff faces on both rivers | same PDF |

Reading: the peninsula is a **ridge with two waterfront skirts**. Every north-south
street is a climb of 60–120 m over 500–1,500 m; the east tip is a low, flat, exposed
confluence plaza; the middle (Eling–Pipa Shan) is the high ground that owns the skyline.

Cross-checked in `samples/terrain/` against Copernicus DEM GLO-30 (30 m DSM). The
hillshade is the most accurate picture we have of the *shape*: the two rivers, their
widths, and the continuous Eling–Pipa Shan crest. The DEM is a **surface** model, so it
reads rooftops too:

| Point | DEM (3×3 median) | Published | Verdict |
|---|---:|---:|---|
| Pipa Shan (park) | 339 m | 340 m | matches |
| Nanbin Rd (promenade) | 204 m | ~195–200 m | matches within DSM noise |
| Jiefangbei (monument) | 278 m | 249 m | reads the monument + surrounding roofs |
| Chaotianmen (plaza) | 224 m | 167 m | reads the Raffles plinth above the plaza |

So: use the DEM for slope, ridge lines and district extents; use the published figures
(and a street-level survey) for walkable elevation.

### 2.2 District massing [F + I]

Anchors below are WGS84 coordinates resolved from OpenStreetMap on 2026-12-18 (factual
extraction, © OpenStreetMap contributors, ODbL 1.0). Areas and heights are from the cited
sources or marked [I].

| District | Anchor (lat, lon) | Ground | Vertical band | Grain | Role in a shooter |
|---|---|---|---|---|---|
| **Jiefangbei core** | 29.56011, 106.57337 | ~249 m | Podium 20–40 m; towers mostly 100–200 m, several 200 m+ | Fine grain, 1.2 km² pedestrian street inside a 1.61 km² CBD, 139 key office buildings | Navigation hub, dense cover, shopfront-to-shopfront fights |
| **Chaotianmen / Raffles City** | 29.56760, 106.58320 | ~168 m | 8 towers: 6 × **250 m**, 2 × **350 m**; **Crystal skybridge 300 m long at 250 m**, spanning 4 towers; 1.12 M m² total | Megablock on a plinth | Skyline icon, insertion/extraction, rooftop arena |
| **Hongyadong cliff** | 29.56507, 106.57530 | ~175 m at Jiabin Rd, ~245 m at Cangbai Rd | **13-level stilt complex** (11 public floors), ~60–75 m of cliff | Stacked timber-frame pastiche, lights at every level | Vertical POI, stair chokepoint, night-light landmark |
| **Jialing riverside (Jiabin Rd)** | ~29.5640, 106.5680 | ~175 m | 20–60 m frontage | Linear, fast road, retaining walls | Low route, vehicle lane, escape along the river |
| **Daijiaxiang cliff walk** | 29.56388, 106.57286 | 180 → 245 m | **60+ m height difference** to Jiabin Rd | Cliff path, stairs, view terraces | Vertical connector, exposed traverse |
| **Kuixinglou** | near Linjiangmen | ~250 m at plaza level | Plaza sits at what reads as the **22nd floor** above the riverside road | Tower + skybridges | Signature "which floor is the street?" moment |
| **Shibati** | 29.55189, 106.56889 | 245 → 190 m | 18 flights of steps down the slope | Stepped lane, old low-rise | Descent route, ambush stairs |
| **Baixiangju** | 29.55853, 106.58142 | ~210 → 175 m | 6 linked **24-storey** slabs, **no lifts**, exits on L1 / L10 / L15 to three different streets | Dense residential, bridges between slabs | The purest "stacked city" interior loop in the city |
| **Liziba** | 29.55548, 106.53331 | ~190 m | Station occupies **floors 6–7** of a **19-storey** mixed-use building (built 2004, 3,100 m² site, 6,000 m² floor area) | Monorail threading a tower | Vertical mid-air route, moving-platform set piece |
| **Eling / Pipa Shan ridge** | 29.55250, 106.53104 / 29.55692, 106.55376 | 394 m / 340 m | Parks and low-rise on top | Green, open, panoramic | Overwatch, falloff and skyline reference |
| **Jiangbeizui (north bank)** | opposite Chaotianmen | ~250 m | 200–350 m towers | New-build CBD grid | Skyline backdrop, long-range sightline target |
| **Nanbin Rd (south bank)** | 29.54309, 106.56916 | ~195 m | 20–100 m frontage | Waterfront promenade under the cliff | The classic postcard view *of* the peninsula |

Sources: Jiefangbei areas and tower count — [渝中区政府](https://www.cqyz.gov.cn/bm_229/zqjfbzyswqglwyh/zwxx_97154/dt/202601/t20260112_15305426.html);
Raffles City — [CapitaLand](https://www.capitaland.com.cn/development/our-portfolio/integrateddevelopment-urbandevelopment/rafflescitychongqing.html),
[Safdie Architects](https://www.safdiearchitects.com/projects/raffles-city-chongqing),
[有方](https://www.archiposition.com/items/20200923055321); Hongyadong — [重庆市政府](https://www.cq.gov.cn/zjcq/cycq/jplyxl/dsy/dsjp/202608/t20260826_15982330.html),
[Trip.com](https://www.trip.com/guide/attraction/hongyadong.html); Daijiaxiang — [重庆市政府](http://www.cq.gov.cn/ywdt/jrcq/202504/t20250421_14537250.html);
Kuixinglou — [华龙网](http://news.cqnews.net/1/detail/1135610856397754368/web/content_1135610856397754368.html); Baixiangju — [澎湃](https://m.thepaper.cn/newsDetail_forward_1957798);
Liziba — [重庆市政府](https://www.cq.gov.cn/zjcq/cycq/jplyxl/dsy/dsjp/202608/t20260826_15982335.html).

### 2.3 Infrastructure that generates gameplay [F]

| Structure | Numbers | Gameplay translation [P] |
|---|---|---|
| **Qiansimen (Jialing) bridge** | Single-pylon "spindle" cable-stayed, main span **312 m**, road + **Line 6**, lands beside Hongyadong | Two-deck bridge = a vertical shortcut between river road and ridge street; open deck = sniper exposure |
| **Dongshuimen (Yangtze) bridge** | Twin-pylon, main span **445 m**, 1,125 m total, upper deck 4-lane road, lower deck 2-track rail | The "other" crossing; rail deck is a dark, resonant tunnel-space |
| **Chaotianmen (Yangtze) bridge** | Double-deck steel truss arch, main span **552 m** (world record for an arch) | Skyline element east of the tip; a long, loud, exposed crossing |
| **Liziba monorail station** | Straddle monorail Line 2, station on floors 6–7 of a 19-storey building | Moving platform that passes *through* a building — a set piece and a tutorial for verticality |
| **Huangjuewan interchange** | **Five levels** of ramps stacked on a hillside | Reference for stacked road decks; do not build one at full complexity |
| **Peninsula link tunnel** | Qiansimen and Dongshuimen are joined by a tunnel through the peninsula | Interior vehicle route that bypasses the street grid — a "rat run" |
| **Public lifts / escalators** | Ubiquitous: cliff lifts, metro escalators, mall escalators act as streets | Vertical routes need to be *public*, legible and fast; not secret hatches |

### 2.4 Climate, light, weather [F]

| Metric | Value | Source |
|---|---|---|
| Fog (meteorological definition) | **34.1 days/year** (1980–2008) | [中国天气网](https://cq.weather.com.cn/zt/tqzt/2012362.shtml) |
| Mist/haze included | **103–104 days/year** | [中国天气网](http://cq.weather.com.cn/zt/tqzt/1760061.shtml), [百科](https://m.baike.com/wiki/%E9%87%8D%E5%BA%86%E5%B8%82/19456628) |
| Seasonal window | October–January is the foggy season | 中国天气网 |
| Climate | Hot summers, little sunshine, long rainy season, high humidity, **low wind**, much cloud | 渝中区 planning PDF |

Design consequence [P]: the default Chongqing look is **not** a clear night with sharp
neon. It is a **white-grey day or a hazy night with a 300–800 m visibility floor**, wet
ground, and lights blooming in the haze. That is very close to our existing
`WeatherMode::Monsoon` plus volumetrics, and it is a strong differentiator from the HK map's
rain-slick neon corridor.

---

## 3. Proposed massing model for GTCSA [P]

### 3.1 The six-layer stack

Use a single vertical datum so level design, bot nav and audio can talk about "L2" without
ambiguity. Local datum: **river surface = 0 m**. Real-world values in brackets.

| Layer | Height above river | Real equivalent | What lives here | Traversal |
|---|---|---|---|---|
| **L0 river** | 0–3 m | 167 m | Promenades, ferry piers, flood steps, boat extraction | Walk, boat, swim-blocked edges |
| **L1 lower city** | 8–25 m | 175–195 m | Jiabin / Changbin Rd, stilt bases, loading bays, car parks | Road, service alleys, funicular base |
| **L2 mid-slope** | 25–55 m | 195–225 m | Daijiaxiang cliff walk, escalator banks, stair streets, Shibati flights | Stairs, escalators, lifts, skybridge |
| **L3 ridge street** | 55–75 m | 225–242 m | Jiefangbei pedestrian grid, Cangbai / Zhonghua / Minzu roads, mall podiums | Street, tram-less avenue, plaza |
| **L4 air deck** | 75–95 m | 242–262 m | Monorail viaduct + station, Raffles Crystal, cross-block skybridges, bridge decks | Monorail, bridge, skybridge |
| **L5 roofs** | 95–190 m | 250–350 m | Tower roofs, plant rooms, helipads, media facades | Lifts, exterior ladders, drone/zip |

Rule of thumb: **every 25–30 m of height needs at least two public connections** (one
stairs/escalator, one lift or bridge), otherwise the map becomes a ladder and bots stall.

### 3.2 District blocks for a 1 km² playable slice

A full 1.0 km² of Yuzhong is too much to author at GTCSA fidelity. Recommend a
**compressed hero slice of ~0.55–0.7 km²** covering the east end of the peninsula, because
that is where the density of landmarks and level changes is highest.

| Block | Footprint (approx) | Floors | Density | Notes |
|---|---|---|---|---|
| Jiefangbei grid | 260 × 180 m | 4–12, two 40-storey | High | Pedestrian deck, monument plaza as the map's centre |
| Hongyadong cliff | 120 × 70 m | 13 stacked levels | Very high | One continuous staircase stack, 6 exits at 3 levels |
| Raffles plinth + 4 towers | 220 × 160 m | plinth 5, towers 60–80 | High | Crystal at L4/L5 is the map's "top floor" |
| Jialing waterfront strip | 400 × 50 m | 2–6 | Medium | Fast vehicle lane, low cover |
| Baixiangju-style slab cluster | 140 × 90 m | 24, no lifts, 3 street exits | Very high | The interior vertical loop |
| Shibati steps | 80 × 40 m corridor | stepped | Medium | Descent chokepoint |
| Liziba station block | 60 × 45 m | 19 with station at 6–7 | High | Monorail passes through; moving platform |
| Nanbin promenade | 300 × 40 m (across the river) | 1–3 | Low | Sightline origin, exfil by boat |

Interstitial: one park ridge (Eling/Pipa Shan analogue) for open sightlines and falloff
reference, and one tunnel portal pair for the vehicle rat-run.

### 3.3 Landmark list (build priority)

| ID | Landmark | Layer | Gameplay role | Priority |
|---|---|---|---|---|
| `cq_jiefangbei` | Jiefangbei monument + pedestrian grid | L3 | Map centre, nav beacon, loot hub | P0 |
| `cq_hongyadong` | Hongyadong stilt stack | L1–L3 | Vertical POI, stair chokepoint, night light landmark | P0 |
| `cq_raffles` | Raffles plinth + Crystal | L3–L5 | Rooftop objective, extraction, skyline | P0 |
| `cq_qiansimen_deck` | Qiansimen bridge deck | L4 | Crossing, exposure, vehicle route | P0 |
| `cq_baixiangju` | 24-storey no-lift slabs | L1–L3 | Interior vertical loop | P1 |
| `cq_shibati` | Stepped lane | L2 | Descent chokepoint | P1 |
| `cq_dongshuimen` | Dongshuimen rail deck | L4 | Dark rail crossing | P1 |
| `cq_liziba` | Monorail-through-building station | L4 | Moving-platform set piece | P1 |
| `cq_kuixinglou` | Plaza-at-22F + skybridges | L3–L4 | "Which floor is the street?" moment | P2 |
| `cq_daijiaxiang` | Cliff walk | L2 | Exposed traverse | P2 |
| `cq_chaotianmen` | Confluence plaza + ferry pier | L0–L1 | Insertion / boat exfil | P2 |
| `cq_nanbin` | South-bank promenade | L0 | Sightline origin, sniper nest | P3 |

### 3.4 Signature sightlines

These are the six shots that should read instantly in a screenshot. See the numbered
arrows on `massing/chongqing-cbd-massing.svg`.

| # | From → to | What it proves | Gameplay consequence |
|---|---|---|---|
| **S1** | Nanbin promenade → Hongyadong cliff | The postcard: 60–75 m of lit cliff above a black river | Extreme long sightline; keep it mostly non-playable, use as backdrop |
| **S2** | Chaotianmen plaza → confluence | Two rivers, two bridges, Raffles towers | Exposed insertion; fog must cut the far bank |
| **S3** | Hongyadong L11 terrace → Qiansimen deck | A 70 m vertical drop with a bridge at eye level | Vertical flank; falling is a real risk |
| **S4** | Jiefangbei axis → monument | Flat, dense, signage-funnelled street | Medium-range infantry lane; the map's "main street" |
| **S5** | Liziba platform → station mouth | A train disappearing into a building | Teaches the vertical rule without a tutorial |
| **S6** | Eling ridge → tower cluster | Roofscape + fog depth | Overwatch and atmospheric falloff reference |

---

## 4. Colour, light, weather, signage

### 4.1 Palette [P]

Sampled from the committed satellite and terrain samples and from the real city's material
vocabulary; hex values are proposals for the art team, not measurements.

| Role | Hex | Notes |
|---|---|---|
| Sky, overcast | `#C9CFD2` → `#8E9BA3` | Desaturated, slightly cool; never pure white |
| Fog, day | `#B7C1C6` | 300–800 m visibility; lifts blacks by 8–12% |
| Fog, night | `#1B2A33` | Blue-grey, picks up sodium glow |
| River water | `#3C4A46` day / `#101A1E` night | Opaque, silty; almost no reflection at night except lights |
| Wet asphalt | `#23282B` | Roughness 0.25–0.45, puddles 0.05 |
| Concrete / retaining wall | `#6E7168` | Green-grey, stained, granite-coped |
| Aged mosaic tile | `#4E7C74` teal / `#C9BFA6` cream | The HK packs already have these two |
| Brick, old town | `#7A4A3A` | Shibati / Baixiangju walls |
| Sodium street light | `#FFB35C` at 2000–2200 K | The dominant warm source |
| Cool LED / shop | `#BFE6FF` at 6000–6500 K | Use sparingly; it is the contrast |
| Neon / cyberpunk accent | `#FF3D7F`, `#38E1D6`, `#B48CFF` | Our addition; keep to signage and media facades |
| Warning / taxi yellow | `#E8B21F` | Chongqing's yellow cabs; also good for interactables |

Rules:
- **Value structure first.** Real Chongqing reads as a grey city with warm pockets. Keep
  70% of the frame in the grey-green family and spend saturation on 3–5 emissive elements.
- **Vertical light bands** on the cliff face (Hongyadong) and on tower edges; horizontal
  shop bands at L3. Avoid a uniform neon wash — it flattens the verticality we are selling.
- **Media facades** on Raffles/Jiangbeizui towers are the cyberpunk insert: large, low-frequency
  animated panels, not pixel-noise.

### 4.2 Weather presets

Map to `engine_render::weather::WeatherMode` and the froxel volumetrics budget in
`quality.rs` (`volumetric_steps` 12 / 24 / 36; `volumetric_local_lights` 2 / 4 / 8).

| Preset | Mode | Fog | Wetness | Wind | Use |
|---|---|---|---|---|---|
| `CQ_HAZE_DAY` | `Clear` + heavy height fog | 300–600 m, top ~120 m | 0.2 | 1–2 m/s | Default daylight; the "real Chongqing" look |
| `CQ_DRIZZLE` | `Monsoon` at 0.35 | 400–900 m | 0.55 | 2–3 m/s | Most common playable state |
| `CQ_DOWNPOUR` | `Monsoon` at 0.85 | 200–500 m | 0.95 | 6–7 m/s | Sightline breaker; loud rain masks footsteps |
| `CQ_FOG_NIGHT` | `Clear` + dense fog | 120–300 m | 0.3 | 0–1 m/s | Stealth pressure, strong light bloom |
| `CQ_CLEAR_DAWN` | `Clear` | 1.5–3 km | 0.1 | 1 m/s | Rare; used for establishing shots |

The engine has no height-fog term today (`weather.rs` covers precipitation, wetness and
wind only). A **height fog with a ~100–140 m falloff above the river** is the single
highest-value rendering addition for this map: it is what makes a stacked city read as
stacked.

### 4.3 Signage density

Real Yuzhong is saturated with signage, but it is **hierarchical**: giant roof signs and
media facades, mid-level shop bands, and small vertical blade signs at eye level.

- **L3 street:** 1 shop band per 8–12 m of frontage, 0.6–1.2 m tall; vertical blade signs
  every 15–25 m projecting 0.8–1.2 m.
- **L1/L2:** fewer, larger, dirtier — wholesale, repair, parking, mahjong parlours.
- **Roofs:** 1–2 large signs per block, 8–20 m tall, usually on lattice frames.
- **Language:** Simplified Chinese dominant; a minority of English/Japanese/Korean for
  the cyberpunk layer. Keep the HK map's visual language distinct — HK is dense Cantonese
  vertical neon; Chongqing should be **stacked horizontal bands + a few huge roof signs**.
- Every emissive sign needs a non-emissive back face and a bracket; floating glowing
  quads are the fastest way to make the city look fake.

### 4.4 Materials and props that carry the read

Granite retaining walls with green-grey staining; painted steel railings on every stair;
corrugated awnings; split AC units in serried rows; cable bundles strung between poles;
mosaic tile on 1990s residential; roll shutters; terrazzo stairs; concrete parapets with
tile coping; yellow taxis; e-bikes; plastic stools; mahjong tables; potted plants on
window ledges. The HK facade packs cover tile, concrete, shutters and asphalt; the gap is
**retaining walls, stair railings and AC/clutter kits**.

---

## 5. Gameplay-space implications

### 5.1 Chokepoints [P]

| Chokepoint | Why it works | Risk |
|---|---|---|
| Hongyadong stair stack (L1→L3) | Single 13-level core, 6 exits, all visible from the river | Campable; needs 2 alternate exits |
| Qiansimen deck (L4) | 24 m wide, no cover, 300 m of exposure | Vehicle + sniper magnet |
| Dongshuimen rail deck (L4) | Enclosed, dark, resonant | Grenade funnel |
| Baixiangju slab bridges (L3) | Connects three street levels without touching ground | One-dimensional if only one bridge per pair |
| Shibati steps (L3→L2) | 18 flights, switchbacks | Fall damage + crossfire from above |
| Liziba platform (L4) | Monorail dwell window | Timing-based, high skill ceiling |
| Tunnel portals (L1) | Vehicle rat-run | Needs infantry-side doors or it is a death box |

### 5.2 Vertical routes

- **Public and legible:** escalators, cliff lifts, wide stairs with handrails and lighting.
  These are streets, not secrets.
- **Service and risky:** external fire stairs, roof ladders, maintenance catwalks,
  goods lifts. These are the parkour/stealth routes.
- **Moving:** monorail, funicular, cableway. Use one, not three; each is a physics and
  streaming problem.
- Every vertical route should have a **landing** (a small platform with cover) every
  8–12 m, otherwise combat on stairs is just falling.

### 5.3 Extraction and risk/reward

- **Boat at L0** (Chaotianmen / Nanbin): slow, open, high value.
- **Bridge deck at L4**: fast, exposed, contested.
- **Rooftop at L5** (Raffles Crystal): requires the longest vertical climb, best loot.
- **Tunnel at L1**: vehicle exfil, needs a key/consumable.

Loot should be **height-weighted**: common at L1, rare at L4–L5. That single rule makes the
vertical city matter without any new systems.

### 5.4 Bots, navigation and performance

- Bot nav must be **3D**: a 2D navmesh plus explicit vertical links (stairs, lifts,
  monorail) with costs. Without lift edges, bots will refuse the upper city.
- Keep **interiors as pockets**, not a continuous 4000-room volume: aim for ~40–60
  enterable rooms per block with a few deep loops. This is the main place we should
  diverge from 遗骸.
- Streaming: reuse the HK chunk approach (`city_chunks`, HLOD, 128 m chunks). The
  peninsula slice at 0.55–0.7 km² is ~35–45 chunks.
- Volumetrics: budget `volumetric_steps` 24 on the medium preset; the cliff face plus
  river will otherwise eat fill rate.
- Occlusion: the ridge and the cliff are natural occluders — build them first and let them
  do the culling work.

---

## 6. Legal and cultural guardrails

1. **No 遗骸 assets, screenshots, layouts or interiors.** Design thesis only.
2. **No Esri / Google / Baidu imagery** in the repo — viewing only, never traced.
3. **No Mapillary/KartaView images committed** without per-image attribution and a
   ShareAlike decision.
4. **Real place names** are used as reference labels. 遗骸 shipped real names; we should
   confirm with the team whether the shipped map uses real names or fictionalised ones
   (the HK map uses real street names, so real names are consistent with our precedent).
5. **Sensitive sites:** follow 遗骸's own line — no government, military or security
   facilities. Also avoid depicting the map as an accurate survey of live infrastructure.
6. Any OSM-derived geometry cache must carry ODbL attribution, following
   `assets/maps/hk_downtown/ATTRIBUTION.md`.

---

## 7. Open questions for the map team

1. **Scale:** full ~1 km² like 遗骸, or the compressed ~0.6 km² hero slice proposed here?
   The HK map's playable extent should set the precedent, not 遗骸.
2. **River or no river?** A playable Yangtze edge means water physics, boats and a huge
   sightline. Cheaper alternative: make the river a non-playable backdrop and keep play
   between L1 and L5.
3. **One bank or both?** Including Nanbin gives S1 but doubles the art budget.
4. **Monorail:** static set piece, scripted pass-through, or a real moving platform? This
   is the single biggest engineering decision in the package.
5. **Interiors:** which 40–60 rooms, and do they need to be enterable at all in a
   third-person tactical shooter with bots?
6. **Height fog:** are we willing to add a height-fog term to `engine_render`, or do we
   fake it with layered fog cards and volumetrics only?
7. **Naming:** real Chongqing names, or fictionalised (e.g. "Yuzhong" → a GTCSA district
   name)? Real names are free to use as facts, but they carry a "this is a real place"
   expectation we must then meet.
8. **Signage:** do we commission a Chongqing sign atlas (like the HK neon generator), and
   who owns the font licensing for Simplified Chinese display faces?
9. **Vertical budget:** how many metres of climb is fun in a 15-minute match? Recommend
   testing 60 m (Hongyadong) before committing to 250 m (Raffles roof).
