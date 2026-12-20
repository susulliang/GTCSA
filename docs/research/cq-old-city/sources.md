# Sources — walled old city of Chongqing (v0.2.9 research)

Pass: `v0.2.9 research` · base `origin/main` = `b1f9680` (`release: v0.2.8`)
Scope: vector dataset + integration plan only. No gameplay, renderer or asset code
was changed, and **no historical map scan is redistributed** by this pass.

Two independently licensed datasets carry the geometry; three further sources are
cited as historical evidence only. The distinction matters: only rows 1–2 are
redistributed inside `wall.geojson` / `streets.geojson` / `rivers.geojson`.

| # | Source | Licence | Redistributed here? | Contribution |
|---|---|---|---|---|
| 1 | OpenStreetMap via Overpass API | **ODbL 1.0** | yes | river shorelines, 8 surveyed gate positions, 4 wall remnants, street alignments, building census |
| 2 | 《渝城圖》 (1850), 艾仕元, BnF Gallica via Wikimedia Commons | **Public domain** (PD-scan of a PD original; copyright expired in the PRC) | no — cited only | gate order, wall course as drawn, the 17-gate set, river-bounded city form |
| 3 | 《重庆府治全图》, 张云轩, 清光绪, via Wikimedia Commons | Public domain expected (**unverified**, see §3) | no — cited only | corroborates gate order and the walled city's extent |
| 4 | 重庆市渝中区人民政府, 古城墙遗址传统风貌区 page | Government site, **not** an open licence | no — fact citation | 明清城墙 length 8,720 m, extant 4,364 m, four surviving gates |
| 5 | 重庆市地方志办公室, 《重庆民风民俗》 and 戴鼎 article | Government site, **not** an open licence | no — fact citation | 九开/八闭 gate lists; the 明《太祖高皇帝实录》卷 66 quotation |

---

## 1. OpenStreetMap — ODbL 1.0 (the only redistributed geometry)

**Access.** Overpass API, 2026-12-20. `overpass-api.de` front-ends, `overpass.kumi.systems`
and `overpass.private.coffee` were rotated because the first two answered `502` /
`runtime error: open64 … osm3s_osm_base` intermittently; the working mirror is recorded
per extract only in the shell history, not in the data. No personal data was fetched;
only geometry, names and `historic`/`building` tags.

Queries (verbatim, re-runnable):

```overpassql
// rivers — docs/research/cq-old-city/raw/osm_water_9087399.json, osm_water_12982622.json
[out:json][timeout:120]; rel(9087399); out geom;
[out:json][timeout:120]; rel(12982622); out geom;

// gates + surviving wall — raw/osm_city_wall_gates.json, raw/osm_gate_toponyms.json
[out:json][timeout:120];
( way(29.53,106.54,29.59,106.61)["historic"="city_wall"];
  way(29.53,106.54,29.59,106.61)["barrier"="city_wall"];
  way(29.53,106.54,29.59,106.61)["historic"="city_gate"];
  node(29.53,106.54,29.59,106.61)["historic"="city_gate"];
  node(29.53,106.54,29.59,106.61)["name"~"^(朝天门|东水门|太安门|太平门|人和门|储奇门|金紫门|南纪门|凤凰门|金汤门|通远门|定远门|临江门|洪崖门|千厮门|西水门|翠微门|福兴门)$"] );
out geom tags;

// named streets — raw/osm_streets_named.json ; full network — raw/osm_street_network.json
[out:json][timeout:120]; way(29.550,106.555,29.572,106.592)["highway"]["name"~"^(…20 names…)$"]; out geom tags;
[out:json][timeout:180]; way(29.549,106.559,29.572,106.590)["highway"~"^(motorway|trunk|primary|secondary|tertiary|unclassified|residential|living_street|pedestrian|service|…_link)$"]; out geom;

// building census — raw/osm_buildings.json (866 ways in the envelope)
[out:json][timeout:180]; way(29.5490,106.5590,29.5720,106.5900)["building"]; out center tags;
```

**What it contributes.**

* River areas `9087399` (Yangtze, outer ring 1,223 nodes) and `12982622` (Jialing,
  373 nodes) — the shorelines in `rivers.geojson` and the offset reference for the wall.
* Eight gate positions with first-hand tags: `东水门` way 966988452 and `太平门` way
  1328811300 (`historic=city_gate`, surviving buildings), `人和门` node 12294008825,
  `储奇门` node 12294008826, `金紫门` node 12294008830, `凤凰门` node 12294008833
  (`historic=archaeological_site`), `通远门` way 1329402396 (`historic=city_gate`,
  plus `通远门城墙遗址公园`), `金汤门` node 9457722013 (`historic=city_gate`).
* Wall remnants: `太安门城墙遗址` way 1316609607 (`barrier=city_wall`, brick),
  unnamed `barrier=city_wall` way 1271204042.
* 20 named through-streets (115 ways) and a 604-way full network for the block census.
* 866 buildings with centroids; 626 of them fall inside the reconstructed wall.

**Required attribution** (ship it in the credits panel when any of this reaches the game):

> © OpenStreetMap contributors — data available under the Open Database License (ODbL) 1.0.
> https://www.openstreetmap.org/copyright

**Obligations.** The extracts in `raw/`, the three GeoJSON files and `stats.json` are a
derivative database and stay **ODbL 1.0**. Do not re-license them as project art. If a
modified form is distributed, ODbL share-alike applies to that database only — not to the
game code or to unrelated art.

**Known limits of the OSM layer.** Building coverage in 渝中 is visibly incomplete (866
ways over 2.4 km² of high-rise), so the census in `stats.json` is a floor, not a survey.
Only four gate elements are tagged as gates; the rest of the circuit is reconstructed (see
`plan.md` §2 and §7).

## 2. 《渝城圖》 — public domain, cited only

* File: <https://commons.wikimedia.org/wiki/File:渝城圖.jpg> (23,077 × 11,631 px, 76.87 MB)
* Original: Bibliothèque nationale de France, Gallica —
  <https://gallica.bnf.fr/ark:/12148/btv1b55009588k/f1.item>
* Date on the file page: 7 January 1850 · author 艾仕元
* Licence on the file page: {{PD-scan}} plus "public domain in China because its term of
  copyright has expired" (PRC Copyright Law, 50 years p.m.a.). Fetched and read 2026-12-20.

**What it contributes.** The 1850 sheet is the primary witness for the wall's *topology*:
the city closed between 朝天门 at the confluence and 通远门 at the west, the wall running
just above the Yangtze on the south and the Jialing on the north-west, with 17 named gates.
It is the source of the gate order used by the generator (九开 then 八闭 in circuit order),
and it is the reason the reconstruction takes a *shoreline offset* rather than a circle.

**What it does not contribute.** No pixels. `upload.wikimedia.org` and the Commons
`api.php` endpoint are unreachable from this host (TLS reset / 20 s timeout), so the sheet
could not be downloaded, georectified or traced. Nothing from it is redistributed. This is
recorded as a limitation, not hidden: see `plan.md` §2.4 for the georeferencing that the
scan would enable and §7 for the uncertainty it leaves open.

## 3. 《重庆府治全图》 — public domain expected, unverified

* File: <https://commons.wikimedia.org/wiki/File:重庆府治全图.张云轩绘.纸本.清光绪时期重庆捕厅署.jpg>
  (18,227 × 10,232 px, 69.29 MB)
* Author 张云轩, 清光绪 period, 重庆捕厅署
* Licence: **not confirmed.** The file page and the category listing were checked; the
  listing gives title, size and date but the file page body could not be fetched from this
  host. A 19th-century Chinese sheet is PD by the same rule as §2, but this pass did not
  verify the tag, so treat it as corroboration only and re-check before any reuse.

**What it contributes.** Independent confirmation of the gate order and of the city
extent used in §2 — two separately drawn Qing sheets agreeing is what lets the 17-gate
list be treated as settled even where coordinates are not.

## 4–5. Government sources — fact citations, no licence grant

* 重庆市渝中区人民政府, "古城墙遗址传统风貌区项目有序推进":
  <https://www.cqyz.gov.cn/zwgk_229/fdzdgknr/zfxxgkzdxm/201801/t20180108_2837788.html>
  — 明清城墙约 8,720 m, 现存 4,364 m, four surviving gates (通远门, 东水门, 太平门 incl.
  barbican, 人和门), and the "九开八闭 17 门" framing.
* 重庆市地方志办公室, 《重庆民风民俗》村寨城镇 and 《重庆历史政德人物——戴鼎》:
  <https://dfz.cq.gov.cn/zqlswh/msmf_417820/202406/t20240604_13261940.html>,
  <https://dfz.cq.gov.cn/zqlswh/rwby_417819/202311/t20231102_12510538.html>
  — the 九开 (朝天、东水、太平、储奇、金紫、南纪、通远、临江、千厮) and 八闭
  (翠微、金汤、人和、凤凰、太安、定远、洪崖、西水) lists, and the 明《太祖高皇帝实录》
  卷 66 quotation of the 17 gate names.

Both are Chinese government web pages. Facts (lengths, gate names) are not copyrightable
and are used as evidence; no text is copied into this repository.

---

## What could not be reached (and why it matters)

| Host | Symptom (2026-12-20) | Consequence |
|---|---|---|
| `upload.wikimedia.org`, `commons.wikimedia.org/w/api.php` | 20 s timeout / crawler returned empty | no scan download → no raster georectification (§2.4 of the plan) |
| `api.openstreetmap.org` | TLS `unexpected eof` | had to go through Overpass mirrors |
| `overpass-api.de` (part of the window) | `502` / missing `osm3s_osm_base` socket | rotated mirrors; retries logged in `build_old_city.py` docstring |
| `gallica.bnf.fr` IIIF | `403` | no IIIF tile source for the 1850 sheet |
| `archive.org`, `query.wikidata.org`, `overpass.openhistoricalmap.org` | TLS reset | OpenHistoricalMap (CC0) could not be checked as a fourth source |

## Mirrors used — host-only configuration

No mirror is committed. The package mirror lived in a throwaway virtualenv:

```bash
python3 -m venv /tmp/venv
/tmp/venv/bin/pip install --index-url https://pypi.tuna.tsinghua.edu.cn/simple shapely pillow
```

`pip.conf` was deliberately not written to the repository or to `~/.config`; the index URL
is passed per command. Overpass mirrors are named in the queries above and are likewise not
baked into any committed file or script default.

## Reproduction

```bash
cd docs/research/cq-old-city
/tmp/venv/bin/python build_old_city.py     # reads raw/, writes the three GeoJSON + SVG + PNG + stats.json
```

`build_old_city.py` is deterministic: no network access, no timestamps in the output.
sha256 of every published file is in `SHA256SUMS`.
