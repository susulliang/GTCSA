#!/usr/bin/env python3
"""Build the v0.2.9 research dataset for the walled old city of Chongqing.

Outputs (all WGS84 / EPSG:4326, written next to this script):

* ``wall.geojson``    — the Ming/Qing wall circuit plus all 17 gates as points
* ``streets.geojson`` — the main streets inside the wall
* ``rivers.geojson``  — the Yangtze and Jialing shorelines edging the city
* ``old-city.svg``    — a review rendering of the three layers
* ``old-city.png``    — the same drawing as a raster preview
* ``stats.json``      — the census the integration plan quotes

Inputs are the cached Overpass extracts in ``raw/`` (ODbL 1.0, (c)
OpenStreetMap contributors).  Nothing here downloads anything; see
``sources.md`` for the document trail and the licences.

Method (argued in ``plan.md`` §2):

    The wall is rebuilt **from gates**, not traced from a raster.  Every gate is
    an anchor with an evidence grade.  Between two anchors that both sit on a
    river, the wall is the OSM river bank offset inland by an offset that is
    linearly interpolated between the two anchors' measured bank distances, then
    rubber-sheeted so the segment starts and ends exactly on its gates.  Two
    stretches have no river (the 金汤门–通远门 west closure and the
    通远门–临江门 diagonal through 定远门); they are drawn as straight chords and
    graded ``inferred``.

Requires ``shapely`` (>= 2.0) and ``pillow``.  On a mainland host install both
from a mirror kept in host-local config only, e.g.::

    python3 -m venv /tmp/venv
    /tmp/venv/bin/pip install --index-url https://pypi.tuna.tsinghua.edu.cn/simple shapely pillow
"""

from __future__ import annotations

import json
import math
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont
from shapely.geometry import LineString, Point, Polygon
from shapely.ops import unary_union

HERE = Path(__file__).resolve().parent
RAW = HERE / "raw"

ODBL = "ODbL-1.0"
ATTRIB = "(c) OpenStreetMap contributors"

# ---------------------------------------------------------------------------
# Projection — identical constants to the shipped slice in
# crates/GTCSA/src/city_chunks/geography_cq.rs / tools/build_cq_slice.py, so this
# dataset and the runtime map share one frame.
# ---------------------------------------------------------------------------
LON0, LAT0 = 106.575, 29.571
MX, MZ = 96898.57, 110845.24
DX, DZ = 512.0, -512.0

CHUNK = 128.0
SLICE = (0.0, 0.0, 768.0, 896.0)        # x0, z0, x1, z1 of the shipped slice
SLICE_CHUNKS = (6, 7)


def to_local(lon: float, lat: float) -> tuple[float, float]:
    return ((lon - LON0) * MX + DX, (LAT0 - lat) * MZ + DZ)


def to_wgs84(x: float, z: float) -> tuple[float, float]:
    return (LON0 + (x - DX) / MX, LAT0 - (z - DZ) / MZ)


def ll(p) -> list[float]:
    lon, lat = to_wgs84(p[0], p[1])
    return [round(lon, 7), round(lat, 7)]


# ---------------------------------------------------------------------------
# The 17 gates.  Circuit order is clockwise from 朝天门: south along the
# Yangtze, up the west side, then east along the Jialing.
# evidence: surveyed | derived | inferred  (plan.md §5)
# ---------------------------------------------------------------------------
GATES = [
    dict(id="chaotianmen", zh="朝天门", en="Chaotian Gate", pinyin="Chao Tian Men",
         openness="open", lon=None, lat=None, evidence="derived",
         note="east tip where the Jialing meets the Yangtze; placed on the wall at the "
              "easternmost point of the land polygon. The largest of the nine open gates."),
    dict(id="cuiweimen", zh="翠微门", en="Cuiwei Gate", pinyin="Cui Wei Men",
         openness="closed", lon=None, lat=None, evidence="inferred", frac=(0, 2, 0.45),
         note="no coordinate evidence; placed by documented order between 朝天门 and 东水门."),
    dict(id="dongshuimen", zh="东水门", en="Dongshui Gate", pinyin="Dong Shui Men",
         openness="open", lon=106.584107, lat=29.561626, evidence="surveyed",
         note="OSM way 966988452 — surviving gate building, historic=city_gate."),
    dict(id="taianmen", zh="太安门", en="Tai'an Gate", pinyin="Tai An Men",
         openness="closed", lon=106.58200, lat=29.55923, evidence="derived",
         note="OSM way 1316609607 “太安门城墙遗址” — the surviving wall stub, not the gate."),
    dict(id="taipingmen", zh="太平门", en="Taiping Gate", pinyin="Tai Ping Men",
         openness="open", lon=106.57888, lat=29.55546, evidence="surveyed",
         note="OSM way 1328811300 — surviving gate with barbican, historic=city_gate."),
    dict(id="renhemen", zh="人和门", en="Renhe Gate", pinyin="Ren He Men",
         openness="closed", lon=106.57634, lat=29.55362, evidence="surveyed",
         note="OSM node 12294008825, historic=archaeological_site."),
    dict(id="chuqimen", zh="储奇门", en="Chuqi Gate", pinyin="Chu Qi Men",
         openness="open", lon=106.57467, lat=29.55277, evidence="surveyed",
         note="OSM node 12294008826, historic=archaeological_site."),
    dict(id="jinzimen", zh="金紫门", en="Jinzi Gate", pinyin="Jin Zi Men",
         openness="open", lon=106.57318, lat=29.55289, evidence="surveyed",
         note="OSM node 12294008830, historic=archaeological_site (明代名单写作 金子门)."),
    dict(id="fenghuangmen", zh="凤凰门", en="Fenghuang Gate", pinyin="Feng Huang Men",
         openness="closed", lon=106.56802, lat=29.55178, evidence="surveyed",
         note="OSM node 12294008833, historic=archaeological_site."),
    dict(id="nanjimen", zh="南纪门", en="Nanji Gate", pinyin="Nan Ji Men",
         openness="open", lon=None, lat=None, evidence="inferred", frac=(8, 10, 0.5),
         note="no gate tag in OSM; placed by order between 凤凰门 and 金汤门 at the "
              "南纪门 toponym's longitude. The toponym (station, bridge) is ~250 m inland."),
    dict(id="jintangmen", zh="金汤门", en="Jintang Gate", pinyin="Jin Tang Men",
         openness="closed", lon=106.56161, lat=29.55398, evidence="surveyed",
         note="OSM node 9457722013, historic=city_gate; 金汤街 runs north from it."),
    dict(id="tongyuanmen", zh="通远门", en="Tongyuan Gate", pinyin="Tong Yuan Men",
         openness="open", lon=106.56319, lat=29.55802, evidence="surveyed",
         note="OSM way 1329402396 plus 通远门城墙遗址公园 — the only land gate, to 成都."),
    dict(id="dingyuanmen", zh="定远门", en="Dingyuan Gate", pinyin="Ding Yuan Men",
         openness="closed", lon=None, lat=None, evidence="inferred", frac=(11, 13, 0.5),
         note="no coordinate evidence; placed by order on the 通远门–临江门 diagonal."),
    dict(id="linjiangmen", zh="临江门", en="Linjiang Gate", pinyin="Lin Jiang Men",
         openness="open", lon=None, lat=None, evidence="inferred",
         note="OSM node 4139951945 (historic=yes) sits ~380 m inland of the Jialing shore "
              "and reads as the modern toponym (metro station, bus stops); the gate is put "
              "on the wall at that node's longitude."),
    dict(id="hongyamen", zh="洪崖门", en="Hongya Gate", pinyin="Hong Ya Men",
         openness="closed", lon=106.57530, lat=29.56507, evidence="derived",
         note="OSM way 939578294 “洪崖洞” — the attraction occupies the gate's site."),
    dict(id="qiansimen", zh="千厮门", en="Qiansi Gate", pinyin="Qian Si Men",
         openness="open", lon=106.57638, lat=29.56538, evidence="derived",
         note="south abutment of 千厮门大桥 (OSM way 1499800768), named for the gate."),
    dict(id="xishuimen", zh="西水门", en="Xishui Gate", pinyin="Xi Shui Men",
         openness="closed", lon=None, lat=None, evidence="inferred", frac=(15, 0, 0.5),
         note="no coordinate evidence; 明代 gazetteers give this gate as 福兴门 — plan.md §5."),
]

#: the two stretches with no river to follow (see plan.md §2)
CHORD_PAIRS = {("jintangmen", "tongyuanmen"), ("tongyuanmen", "linjiangmen")}

#: gates whose wall runs along the Jialing; everything else borders the Yangtze
NORTH_CHAIN = {"linjiangmen", "hongyamen", "qiansimen", "chaotianmen"}

STREETS = [
    ("民族路", "Minzu Rd", "north-south spine, 临江门 → 解放碑"),
    ("民权路", "Minquan Rd", "解放碑 → 较场口; the old 都邮街 axis"),
    ("邹容路", "Zourong Rd", "解放碑 → 临江门, east of the monument"),
    ("中华路", "Zhonghua Rd", "parallel spine west of 民族路"),
    ("新华路", "Xinhua Rd", "小什字 → 打铜街, the east approach"),
    ("陕西路", "Shaanxi Rd", "朝天门 → 小什字; the old 陕西街"),
    ("打铜街", "Datong St", "小什字 → 太平门"),
    ("棉花街", "Mianhua St", "千厮门 → 小什字"),
    ("临江路", "Linjiang Rd", "临江门 gate → 民生路"),
    ("沧白路", "Cangbai Rd", "along the Jialing below 洪崖门"),
    ("民生路", "Minsheng Rd", "临江门 → 较场口"),
    ("八一路", "Bayi Rd", "解放碑 → 较场口"),
    ("解放东路", "Jiefang East Rd", "小什字 → 望龙门"),
    ("解放西路", "Jiefang West Rd", "南纪门 → 较场口"),
    ("凯旋路", "Kaixuan Rd", "较场口 → 南纪门"),
    ("中山一路", "Zhongshan 1st Rd", "通远门 → 七星岗"),
    ("金汤街", "Jintang St", "通远门 → 金汤门, the west wall street"),
    ("白象街", "Baixiang St", "太平门 → 望龙门, the old warehouse street"),
    ("和平路", "Heping Rd", "通远门 → 较场口"),
    ("大同路", "Datong Rd", "解放碑 → 民生路"),
]


# ---------------------------------------------------------------------------
# geometry helpers
# ---------------------------------------------------------------------------
def load(name: str) -> dict:
    with (RAW / name).open(encoding="utf-8") as fh:
        return json.load(fh)


RIVER_FILES = {"yangtze": "osm_water_9087399.json", "jialing": "osm_water_12982622.json"}


def river_polygon(key: str) -> Polygon:
    doc = load(RIVER_FILES[key])
    outer = [m for m in doc["elements"][0]["members"] if m["role"] == "outer"][0]
    return Polygon([to_local(p["lon"], p["lat"]) for p in outer["geometry"]])


def water_union() -> Polygon:
    return unary_union([river_polygon(k) for k in RIVER_FILES])


def bank_pieces(water) -> list[LineString]:
    out = []
    for geom in getattr(water.boundary, "geoms", [water.boundary]):
        line = LineString(list(geom.coords))
        if line.length > 40.0:
            out.append(line)
    return out


def densify(pts, step=10.0):
    out = [pts[0]]
    for a, b in zip(pts, pts[1:]):
        d = math.dist(a, b)
        n = max(1, int(d // step))
        for i in range(1, n + 1):
            t = i / n
            out.append((a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t))
    return out


def arc(pts):
    acc = [0.0]
    for a, b in zip(pts, pts[1:]):
        acc.append(acc[-1] + math.dist(a, b))
    return acc


def nearest_on(pts, acc, p):
    """(arclength, distance) of the closest polyline point, segments included."""
    best = (0.0, math.inf)
    for i in range(len(pts) - 1):
        a, b = pts[i], pts[i + 1]
        vx, vz = b[0] - a[0], b[1] - a[1]
        ll = vx * vx + vz * vz
        t = 0.0 if ll == 0 else max(0.0, min(1.0, ((p[0] - a[0]) * vx + (p[1] - a[1]) * vz) / ll))
        fx, fz = a[0] + vx * t, a[1] + vz * t
        d = math.hypot(p[0] - fx, p[1] - fz)
        if d < best[1]:
            best = (acc[i] + (acc[i + 1] - acc[i]) * t, d)
    return best


def sub(pts, acc, s0, s1):
    lo, hi = min(s0, s1), max(s0, s1)
    sel = [p for p, s in zip(pts, acc) if lo <= s <= hi]
    if s0 > s1:
        sel.reverse()
    return sel


#: study rectangle that the land polygon is cut from (local metres)
BOX = (-2600.0, -2800.0, 1800.0, 2400.0)


def banks_from_land(water):
    """Ordered bank polylines starting at the eastern tip, one per river."""
    from shapely.geometry import box as sbox
    land = sbox(*BOX).difference(water)
    if land.geom_type == "MultiPolygon":
        land = max(land.geoms, key=lambda g: g.area)
    ring = list(land.exterior.coords)

    def on_box_edge(p):
        x0, z0, x1, z1 = BOX
        return (abs(p[0] - x0) < 3 or abs(p[0] - x1) < 3
                or abs(p[1] - z0) < 3 or abs(p[1] - z1) < 3)

    tip_i = max(range(len(ring)), key=lambda i: ring[i][0])

    def walk(step):
        run = [ring[tip_i]]
        i = tip_i
        for _ in range(len(ring) - 1):
            i = (i + step) % len(ring)
            if on_box_edge(ring[i]):
                break
            run.append(ring[i])
        return run

    a, b = walk(1), walk(-1)
    # the Jialing bank is the one that stays further north (smaller z)
    jialing, yangtze = (a, b) if (sum(p[1] for p in a) / len(a)) < (sum(p[1] for p in b) / len(b)) else (b, a)
    return yangtze, jialing, ring[tip_i]


def shore_offsets(gates, water, tip, lin_pt):
    """Distance from each anchored gate to the nearest water, in metres."""
    out = {}
    for g in GATES:
        p = gates.get(g["id"])
        if p is None:
            continue
        out[g["id"]] = water.distance(Point(p))
    return out


def bulge_segment(a, b, off_a, off_b, water, step=15.0, max_ray=700.0):
    """``water`` is the polygon of the river this segment borders."""
    """Wall between two anchored gates: the chord pushed out to the river bank.

    A ray is marched from each chord sample towards the river; the first water
    hit is the bank, and the vertex stops ``off`` metres short of it.  Unlike a
    normal-offset of the bank polyline this cannot self-intersect, because the
    bulge is a single-valued function of the chord parameter.
    """
    length = math.dist(a, b)
    if length < 1.0:
        return [a, b]
    n = max(1, int(length // step))
    tx, tz = (b[0] - a[0]) / length, (b[1] - a[1]) / length
    # two candidate normals; keep the one that reaches water
    cands = [(-tz, tx), (tz, -tx)]
    best = None
    for nx, nz in cands:
        hits = 0
        for i in range(1, n):
            t = i / n
            p = (a[0] + tx * length * t, a[1] + tz * length * t)
            if _ray_hit(p, (nx, nz), water, max_ray):
                hits += 1
        if best is None or hits > best[0]:
            best = (hits, (nx, nz))
    if not best or best[0] == 0:
        return [a, b]
    nx, nz = best[1]

    bulge = []
    for i in range(n + 1):
        t = i / n
        p = (a[0] + tx * length * t, a[1] + tz * length * t)
        off = off_a + (off_b - off_a) * t
        d = _ray_hit(p, (nx, nz), water, max_ray) or 0.0
        bulge.append(max(0.0, min(420.0, d - off)))
    raw = bulge[:]
    for i in range(len(raw)):
        a_i = max(0, i - 3)
        b_i = min(len(raw), i + 4)
        bulge[i] = sum(raw[a_i:b_i]) / (b_i - a_i)
    bulge[0] = bulge[-1] = 0.0
    pts = []
    for i in range(n + 1):
        t = i / n
        p = (a[0] + tx * length * t, a[1] + tz * length * t)
        pts.append((p[0] + nx * bulge[i], p[1] + nz * bulge[i]))
    return pts


def _ray_hit(p, n, water, max_ray, step=4.0):
    d = step
    while d <= max_ray:
        if water.contains(Point(p[0] + n[0] * d, p[1] + n[1] * d)):
            return d
        d += step
    return 0.0


def build_wall(water):
    yangtze, jialing, tip = banks_from_land(water)
    known = {g["id"]: to_local(g["lon"], g["lat"]) for g in GATES if g["lon"] is not None}

    # 朝天门 sits on the wall at the easternmost land point; 临江门 on the wall
    # at the longitude of the OSM toponym (its node is 380 m inland).
    chaotianmen_pt = (tip[0] - 55.0, tip[1] + 55.0)
    jc = densify(jialing, 14.0)
    jacc = arc(jc)
    s_lin, _ = nearest_on(jc, jacc, to_local(106.57069, 29.56450))
    lp = point_at(jc, jacc, s_lin)
    lin_pt = (lp[0], lp[1] + 55.0)

    anchors = dict(known)
    anchors["chaotianmen"] = chaotianmen_pt
    anchors["linjiangmen"] = lin_pt

    river = {k: river_polygon(k) for k in RIVER_FILES}
    offs = {gid: min(river["yangtze"].distance(Point(p)),
                      river["jialing"].distance(Point(p))) for gid, p in anchors.items()}
    offs["chaotianmen"] = 70.0
    offs["linjiangmen"] = 60.0

    # circuit order, anchored gates only; the six inferred gates are placed
    # afterwards by order, so they never bend the geometry
    chain = ["chaotianmen", "dongshuimen", "taianmen", "taipingmen", "renhemen",
             "chuqimen", "jinzimen", "fenghuangmen", "jintangmen", "tongyuanmen",
             "linjiangmen", "hongyamen", "qiansimen", "chaotianmen"]
    ring = [anchors[chain[0]]]
    for g0, g1 in zip(chain, chain[1:]):
        a, b = anchors[g0], anchors[g1]
        on_river = (g0, g1) not in CHORD_PAIRS and (g1, g0) not in CHORD_PAIRS
        if on_river:
            north = g0 in NORTH_CHAIN and g1 in NORTH_CHAIN
            seg = bulge_segment(a, b, offs[g0], offs[g1],
                                river[( "jialing" if north else "yangtze" )])
        else:
            seg = [a, b]
        ring += seg[1:]

    clean = [ring[0]]
    for p in ring[1:]:
        if math.dist(p, clean[-1]) > 2.0:
            clean.append(p)
    if math.dist(clean[0], clean[-1]) > 2.0:
        clean.append(clean[0])
    return clean, chaotianmen_pt, lin_pt, known, tip


def gate_positions(ring, chaotianmen_pt, lin_pt):
    """Resolve every gate: measured where known, else by order along the ring."""
    acc = arc(ring)
    out = {}
    for g in GATES:
        if g["lon"] is not None:
            p = to_local(g["lon"], g["lat"])
        else:
            p = None
        out[g["id"]] = p
    out["chaotianmen"] = chaotianmen_pt
    out["linjiangmen"] = lin_pt
    for g in GATES:
        if "frac" in g:
            i, j, t = g["frac"]
            a, b = GATES[i]["id"], GATES[j]["id"]
            s_a, _ = nearest_on(ring, acc, out[a])
            s_b, _ = nearest_on(ring, acc, out[b])
            if j == 0 and i > 0:      # pair wraps past the ring start
                s_b = acc[-1]
            s = s_a + (s_b - s_a) * t
            out[g["id"]] = point_at(ring, acc, s)
    return out


def point_at(pts, acc, s):
    for i in range(len(pts) - 1):
        if acc[i] <= s <= acc[i + 1]:
            span = acc[i + 1] - acc[i] or 1.0
            t = (s - acc[i]) / span
            a, b = pts[i], pts[i + 1]
            return (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t)
    return pts[-1]


# ---------------------------------------------------------------------------
# streets
# ---------------------------------------------------------------------------
def build_streets(wall_poly):
    doc = load("osm_streets_named.json")
    by_name: dict[str, list[list[tuple[float, float]]]] = {}
    wanted = {s[0]: s for s in STREETS}
    for el in doc["elements"]:
        name = el["tags"].get("name")
        if name not in wanted:
            continue
        geom = el.get("geometry") or []
        if len(geom) < 2:
            continue
        by_name.setdefault(name, []).append([to_local(p["lon"], p["lat"]) for p in geom])

    corridor = wall_poly.buffer(45.0)
    out = []
    for name, zh_en in ((k, v) for k, v in wanted.items()):
        if name not in by_name:
            continue
        clipped = []
        for pts in by_name[name]:
            part = LineString(pts).intersection(corridor)
            for g in getattr(part, "geoms", [part]):
                if g.geom_type == "LineString" and g.length > 30.0:
                    clipped.append(g.simplify(4.0))
        if not clipped:
            continue
        merged = unary_union(clipped)
        parts = [g for g in getattr(merged, "geoms", [merged]) if g.length > 30.0]
        if not parts:
            continue
        out.append((name, zh_en, sorted(parts, key=lambda g: -g.length)))
    return out


# ---------------------------------------------------------------------------
# writers
# ---------------------------------------------------------------------------
def feature(geom, props):
    return {"type": "Feature", "geometry": geom, "properties": props}


def write_wall(path, ring, gates, ring_len):
    feats = [feature(
        {"type": "LineString", "coordinates": [ll(p) for p in ring]},
        dict(name_zh="重庆古城墙", name_en="Chongqing city wall", name_pinyin="Chong Qing Gu Cheng Qiang",
             feature="wall_circuit", period="Ming Hongwu 1371 – Qing (razed from 1927)",
             wall_length_m=round(ring_len, 1),
             confidence="reconstructed",
             method="gates anchored on OSM evidence; shoreline offset interpolated between "
                    "anchors; two riverless stretches drawn as chords",
             source_osm="OpenStreetMap via Overpass (river areas 9087399/12982622, gate ways "
                        "966988452 / 1328811300 / 1329402396 / 1316609607, gate nodes)",
             licence=ODBL, attribution=ATTRIB))]
    for g in GATES:
        p = gates[g["id"]]
        feats.append(feature(
            {"type": "Point", "coordinates": ll(p)},
            dict(name_zh=g["zh"], name_en=g["en"], name_pinyin=g["pinyin"],
                 feature="city_gate", gate_id=g["id"], openness=g["openness"],
                 gate_kind="open" if g["openness"] == "open" else "closed",
                 evidence=g["evidence"], note=g["note"],
                 osm_lon=g["lon"], osm_lat=g["lat"],
                 licence=ODBL, attribution=ATTRIB)))
    doc = {"type": "FeatureCollection",
           "name": "cq_old_city_wall",
           "description": "Walled city of Chongqing (渝中半岛东端), 朝天门 → 通远门. "
                          "WGS84 lon/lat; see sources.md and plan.md §2.",
           "features": feats}
    path.write_text(json.dumps(doc, ensure_ascii=False, indent=1), encoding="utf-8")


def write_streets(path, streets):
    feats = []
    for name, meta, parts in streets:
        coords = []
        for g in parts:
            coords.append([ll(p) for p in g.coords])
        feats.append(feature(
            {"type": "MultiLineString", "coordinates": coords},
            dict(name_zh=name, name_en=meta[1], feature="street", role=meta[2],
                 length_m=round(sum(g.length for g in parts), 1),
                 source_osm="OpenStreetMap highway ways by name", licence=ODBL, attribution=ATTRIB)))
    doc = {"type": "FeatureCollection", "name": "cq_old_city_streets",
           "description": "Main streets inside the wall; modern OSM alignments clipped to the "
                          "reconstructed wall polygon. WGS84 lon/lat.",
           "features": feats}
    path.write_text(json.dumps(doc, ensure_ascii=False, indent=1), encoding="utf-8")


def write_rivers(path, segments):
    feats = []
    for name, name_en, pts in segments:
        feats.append(feature(
            {"type": "LineString", "coordinates": [ll(p) for p in pts]},
            dict(name_zh=name, name_en=name_en, feature="shoreline", side="city edge",
                 length_m=round(LineString(pts).length, 1),
                 source_osm="OpenStreetMap natural=water multipolygon outer ring",
                 licence=ODBL, attribution=ATTRIB)))
    doc = {"type": "FeatureCollection", "name": "cq_old_city_rivers",
           "description": "Yangtze and Jialing shorelines that form the walled city's edge. "
                          "WGS84 lon/lat.",
           "features": feats}
    path.write_text(json.dumps(doc, ensure_ascii=False, indent=1), encoding="utf-8")


# ---------------------------------------------------------------------------
# rendering
# ---------------------------------------------------------------------------
WATER = (168, 208, 232)
WALL_FILL = (247, 238, 219)
WALL_LINE = (150, 40, 32)
STREET = (214, 168, 108)
GATE_OPEN = (150, 30, 30)
GATE_CLOSED = (60, 60, 60)


def viewport(poly):
    x0, z0, x1, z1 = poly.bounds
    return x0 - 260, z0 - 200, x1 + 260, z1 + 220


def svg_path(points, close=False):
    d = "M" + " L".join(f"{p[0]:.1f},{p[1]:.1f}" for p in points)
    return d + (" Z" if close else "")


def write_svg(path, wall_poly, ring, gates, streets, rivers, meta):
    x0, z0, x1, z1 = viewport(wall_poly)
    w, h = x1 - x0, z1 - z0
    out = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{w/4:.0f}" height="{h/4:.0f}" '
        f'viewBox="{x0:.0f} {z0:.0f} {w:.0f} {h:.0f}" font-family="Noto Sans CJK SC, Source Han Sans SC, sans-serif">',
        f'<rect x="{x0:.0f}" y="{z0:.0f}" width="{w:.0f}" height="{h:.0f}" fill="#fbf9f4"/>',
    ]
    for name, pts in rivers:
        out.append(f'<path d="{svg_path(pts)}" fill="none" stroke="{rgb(WATER)}" stroke-width="26" '
                   f'stroke-linejoin="round" opacity="0.95"/>')
    out.append(f'<path d="{svg_path(list(wall_poly.exterior.coords), True)}" fill="{rgb(WALL_FILL)}" '
               f'stroke="none"/>')
    for _, _, parts in streets:
        for g in parts:
            out.append(f'<path d="{svg_path(list(g.coords))}" fill="none" stroke="{rgb(STREET)}" '
                       f'stroke-width="9" stroke-linecap="round" opacity="0.9"/>')
    out.append(f'<path d="{svg_path(ring)}" fill="none" stroke="{rgb(WALL_LINE)}" stroke-width="14" '
               f'stroke-linejoin="round"/>')
    for g in GATES:
        p = gates[g["id"]]
        open_gate = g["openness"] == "open"
        fill = rgb(GATE_OPEN) if open_gate else "#fbf9f4"
        stroke = rgb(GATE_OPEN) if open_gate else rgb(GATE_CLOSED)
        out.append(f'<circle cx="{p[0]:.0f}" cy="{p[1]:.0f}" r="{34 if open_gate else 26}" '
                   f'fill="{fill}" stroke="{stroke}" stroke-width="8"/>')
        dx, dz = p[0] + 44, p[1] - 30
        out.append(f'<text x="{dx:.0f}" y="{dz:.0f}" font-size="34" fill="#3a2b22">{g["zh"]}</text>')
        out.append(f'<text x="{dx:.0f}" y="{dz+30:.0f}" font-size="21" fill="#7a6a5c">{g["en"]}</text>')
    for (tx, tz, text, fs, col) in meta["annotations"]:
        out.append(f'<text x="{tx:.0f}" y="{tz:.0f}" font-size="{fs}" fill="{col}">{text}</text>')
    # scale bar + legend + north arrow
    bx, bz = x0 + 80, z1 - 90
    out.append(f'<rect x="{bx}" y="{bz}" width="500" height="16" fill="#3a2b22"/>')
    out.append(f'<text x="{bx}" y="{bz-16}" font-size="26" fill="#3a2b22">0 – 500 m</text>')
    out.append(f'<text x="{x1-150:.0f}" y="{z0+150:.0f}" font-size="40" fill="#3a2b22">N ↑</text>')
    lx, lz = x0 + 80, z0 + 120
    lines = meta["legend"]
    out.append(f'<rect x="{lx-30}" y="{lz-46}" width="960" height="{46+34*len(lines)}" '
               f'fill="#ffffff" opacity="0.86" stroke="#d8cfc0"/>')
    for i, line in enumerate(lines):
        out.append(f'<text x="{lx}" y="{lz+34*i}" font-size="27" fill="#3a2b22">{line}</text>')
    out.append("</svg>")
    path.write_text("\n".join(out) + "\n", encoding="utf-8")


def rgb(t):
    return "#%02x%02x%02x" % t


def write_png(path, wall_poly, ring, gates, streets, rivers, meta, scale=0.42):
    x0, z0, x1, z1 = viewport(wall_poly)
    w, h = int((x1 - x0) * scale), int((z1 - z0) * scale)
    img = Image.new("RGB", (w, h), (251, 249, 244))
    dr = ImageDraw.Draw(img, "RGBA")
    font_path = None
    for cand in ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
                 "/usr/share/fonts/opentype/noto/NotoSerifCJK-Regular.ttc",
                 "/usr/share/fonts/opentype/noto/NotoSerifCJK-Bold.ttc"):
        if Path(cand).exists():
            font_path = cand
            break
    f_big = ImageFont.truetype(font_path, 15) if font_path else ImageFont.load_default()
    f_small = ImageFont.truetype(font_path, 10) if font_path else ImageFont.load_default()

    def t(p):
        return ((p[0] - x0) * scale, (p[1] - z0) * scale)

    for name, pts in rivers:
        dr.line([t(p) for p in pts], fill=WATER + (255,), width=max(2, int(24 * scale)), joint="curve")
    dr.polygon([t(p) for p in wall_poly.exterior.coords], fill=WALL_FILL + (255,))
    for _, _, parts in streets:
        for g in parts:
            dr.line([t(p) for p in g.coords], fill=STREET + (235,), width=max(1, int(8 * scale)))
    dr.line([t(p) for p in ring], fill=WALL_LINE + (255,), width=max(2, int(13 * scale)), joint="curve")
    for g in GATES:
        p = t(gates[g["id"]])
        r = 6 if g["openness"] == "open" else 4
        dr.ellipse([p[0] - r, p[1] - r, p[0] + r, p[1] + r],
                   fill=GATE_OPEN if g["openness"] == "open" else (251, 249, 244),
                   outline=GATE_OPEN if g["openness"] == "open" else GATE_CLOSED, width=2)
        dr.text((p[0] + 7, p[1] - 12), g["zh"], fill=(58, 43, 34), font=f_big)
        dr.text((p[0] + 7, p[1] + 2), g["en"], fill=(122, 106, 92), font=f_small)
    for (tx, tz, text, fs, col) in meta["annotations"]:
        dr.text(t((tx, tz)), text, fill=col, font=f_small)
    lx, lz = x0 + 60, z0 + 70
    for i, line in enumerate(meta["legend"]):
        dr.text((lx, lz + 13 * i), line, fill=(58, 43, 34), font=f_small)
    bx, bz = t((x0 + 80, z1 - 90))
    dr.rectangle([bx, bz, bx + 500 * scale, bz + 4], fill=(58, 43, 34))
    dr.text((bx, bz - 13), "0 - 500 m", fill=(58, 43, 34), font=f_small)
    img.save(path)


# ---------------------------------------------------------------------------
# census
# ---------------------------------------------------------------------------
def chunk_census(poly, water):
    from shapely.geometry import box as sbox
    x0, z0, x1, z1 = poly.bounds
    touched, half = [], []
    for cx in range(int(math.floor(x0 / CHUNK)), int(math.floor(x1 / CHUNK)) + 1):
        for cz in range(int(math.floor(z0 / CHUNK)), int(math.floor(z1 / CHUNK)) + 1):
            cell = sbox(cx * CHUNK, cz * CHUNK, (cx + 1) * CHUNK, (cz + 1) * CHUNK)
            inter = poly.intersection(cell).area
            if inter <= 1.0:
                continue
            touched.append((cx, cz))
            if inter >= 0.5 * CHUNK * CHUNK:
                half.append((cx, cz))
    existing = {(cx, cz) for cx in range(SLICE_CHUNKS[0]) for cz in range(SLICE_CHUNKS[1])}
    added = [c for c in touched if c not in existing]
    return dict(
        grid_origin="x=0, z=0 of the shipped slice (128 m cells)",
        touched=len(touched), touched_ge50pct=len(half),
        existing_slice_chunks=len(existing),
        added_chunks=len(added),
        axis_aligned_bbox_chunks=(
            int(math.floor(x1 / CHUNK)) - int(math.floor(x0 / CHUNK)) + 1,
            int(math.floor(z1 / CHUNK)) - int(math.floor(z0 / CHUNK)) + 1),
        total_with_slice=len(existing) + len(added),
        water_share_of_bbox=round(
            water.intersection(sbox(x0, z0, x1, z1)).area / max(1.0, (x1 - x0) * (z1 - z0)), 3),
    )


def building_census(poly):
    doc = load("osm_buildings.json")
    inside, in_slice, total = 0, 0, 0
    for el in doc["elements"]:
        c = el.get("center")
        if not c:
            continue
        total += 1
        p = to_local(c["lon"], c["lat"])
        if poly.contains(Point(p)):
            inside += 1
        if SLICE[0] <= p[0] <= SLICE[2] and SLICE[1] <= p[1] <= SLICE[3]:
            in_slice += 1
    return dict(queried_bbox=total, inside_wall=inside, inside_shipped_slice=in_slice)


def main():
    water = water_union()
    ring, chaotianmen_pt, lin_pt, known, tip = build_wall(water)
    wall_poly = Polygon(ring)
    if not wall_poly.is_valid:
        wall_poly = wall_poly.buffer(0)
    gates = gate_positions(ring, chaotianmen_pt, lin_pt)
    acc = arc(ring)

    # measured distance from each gate to the river bank it faces
    water_all = water_union()
    for g in GATES:
        g["bank_m"] = round(water_all.distance(Point(gates[g["id"]])), 1)

    print("gates:", len(gates), "ring pts:", len(ring))
    print("area km2 %.3f  perimeter m %.0f" % (wall_poly.area / 1e6, LineString(ring).length))

    streets = build_streets(wall_poly)
    print("streets:", len(streets))

    # rivers: the banks from the tip west past the two west corners
    yangtze, jialing, _ = banks_from_land(water)
    ys, ya = densify(yangtze, 15.0), arc(densify(yangtze, 15.0))
    js, ja = densify(jialing, 15.0), arc(densify(jialing, 15.0))
    s_jt, _ = nearest_on(ys, ya, known["jintangmen"])
    s_lj, _ = nearest_on(js, ja, lin_pt)
    yangtze_clip = [p for p, s in zip(ys, ya) if s <= s_jt + 400]
    jialing_clip = [p for p, s in zip(js, ja) if s <= s_lj + 400]
    rivers = [("长江", "Yangtze River", yangtze_clip),
              ("嘉陵江", "Jialing River", jialing_clip)]

    x0, z0, x1, z1 = wall_poly.bounds
    stats = dict(
        dataset="cq_old_city_wall v0.2.9 research",
        crs="EPSG:4326 (WGS84 lon/lat); local working frame = the shipped Chongqing "
            "slice frame (x=(lon-106.575)*96898.57+512, z=(29.571-lat)*110845.24-512)",
        licence=ODBL, attribution=ATTRIB,
        wall=dict(
            length_m=round(LineString(ring).length, 1),
            area_km2=round(wall_poly.area / 1e6, 3),
            bbox_local=[round(v, 1) for v in wall_poly.bounds],
            bbox_wgs84=[ll((x0, z1)), ll((x1, z0))],
            size_m=[round(x1 - x0, 0), round(z1 - z0, 0)],
            documented_length_m=8720,
            documented_surviving_m=4364,
        ),
        gates=dict(
            total=len(GATES),
            open=sum(1 for g in GATES if g["openness"] == "open"),
            closed=sum(1 for g in GATES if g["openness"] == "closed"),
            surveyed=sum(1 for g in GATES if g["evidence"] == "surveyed"),
            derived=sum(1 for g in GATES if g["evidence"] == "derived"),
            inferred=sum(1 for g in GATES if g["evidence"] == "inferred"),
            bank_offset_m={g["id"]: g["bank_m"] for g in GATES},
        ),
        chunks=chunk_census(wall_poly, water),
        buildings=building_census(wall_poly),
        streets=dict(count=len(streets),
                     length_km=round(sum(sum(g.length for g in parts) for _, _, parts in streets) / 1000, 2)),
        shipped_slice=dict(bounds_local=list(SLICE), chunks=SLICE_CHUNKS[0] * SLICE_CHUNKS[1],
                           size_m=[SLICE[2] - SLICE[0], SLICE[3] - SLICE[1]],
                           overlap_km2=round(wall_poly.intersection(
                               __import__("shapely.geometry", fromlist=["box"]).box(*SLICE)).area / 1e6, 3)),
        rivers=dict(yangtze_edge_m=round(LineString(yangtze_clip).length, 1),
                    jialing_edge_m=round(LineString(jialing_clip).length, 1)),
    )
    (HERE / "stats.json").write_text(json.dumps(stats, ensure_ascii=False, indent=1), encoding="utf-8")
    print(json.dumps({k: stats[k] for k in ("wall", "chunks", "buildings")}, ensure_ascii=False, indent=1)[:1200])

    write_wall(HERE / "wall.geojson", ring, gates, stats["wall"]["length_m"])
    write_streets(HERE / "streets.geojson", streets)
    write_rivers(HERE / "rivers.geojson", rivers)

    meta = dict(
        annotations=[
            (x0 + 160, z0 + 330, "朝天门 — east tip, Jialing/Yangtze confluence", 24,
             (122, 106, 92)),
            (x0 + 160, z0 + 396, "通远门 — the only land gate, west closure", 24,
             (122, 106, 92)),
        ],
        legend=[
            "重庆古城墙 / Chongqing walled old city (Ming–Qing), reconstruction v0.2.9",
            "solid circle = 九开 open gate · hollow = 八闭 closed gate",
            "wall: gates anchored on OSM evidence, shoreline offset between anchors",
            "base data © OpenStreetMap contributors, ODbL 1.0 — not a survey",
        ],
    )
    write_svg(HERE / "old-city.svg", wall_poly, ring, gates, streets,
              [(n, p) for n, _, p in rivers], meta)
    write_png(HERE / "old-city.png", wall_poly, ring, gates, streets,
              [(n, p) for n, _, p in rivers], meta)
    print("wrote geojson + svg + png")


if __name__ == "__main__":
    main()
