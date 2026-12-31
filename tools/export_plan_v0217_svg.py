#!/usr/bin/env python3
"""Export deterministic plan vectors from the current v0.2.17 W0 graph.

Inputs (read-only):
  assets/maps/hk_downtown/plan_v0217/{spines,ports}.json
  assets/maps/hk_downtown/{metamap,building_lots}.json   (as-built and parcel overlays)

Outputs (default ``captures/v026/plan``):
  city-plan.svg                     full plan with independently toggleable layers
  before-after.svg                  v0.2.5 as-built vs plan at identical coordinates
  districts/<district>.svg          one enlarged inset per district
  profiles/<approach>.svg           station/elevation profile per hillside approach
  sections/<crossing>.svg           one section per stacked crossing, X1 first
  index.json                        source/output digests and the layer contract

Determinism contract:
  * every collection is sorted before it is drawn (ids, then coordinates);
  * every coordinate is printed with ``f()``, a fixed two-decimal formatter that
    never emits ``-0.00`` or exponent notation;
  * no timestamp, worktree path, host name or environment value is written;
  * the same JSON inputs therefore produce byte-identical output.

No reference image content is embedded or traced. ``--check`` regenerates into a
temporary directory and compares every byte with the committed vectors.

Usage:
  python3 tools/export_plan_v0217_svg.py
  python3 tools/export_plan_v0217_svg.py --check
  python3 tools/export_plan_v0217_svg.py --out-dir /tmp/plan-vectors
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import shutil
import sys
import tempfile
from pathlib import Path
from xml.sax.saxutils import escape

ROOT = Path(__file__).resolve().parent.parent
PLAN = ROOT / "assets" / "maps" / "hk_downtown" / "plan_v0217"
MAP = ROOT / "assets" / "maps" / "hk_downtown"
DEFAULT_OUT = ROOT / "captures" / "v026" / "plan"

DISTRICT_COLOURS = {
    "sheung_wan": "#6a7c6b",
    "central": "#6c6f86",
    "admiralty": "#5b7392",
    "wan_chai": "#8a6a70",
    "mid_levels": "#5f7f70",
}
LEVEL_COLOURS = {"ground": "#e5c264", "terrace": "#c7874f", "arcade": "#62c4a8", "upper": "#7aa8ff"}
LEVEL_ORDER = ["ground", "terrace", "arcade", "upper"]

FULL = dict(width=1000, height=760, left=64.0, top=56.0, scale=0.62)
INSET = dict(width=980, height=700, left=54.0, top=48.0)

# Draw order of the citywide document. Each entry is one <g> the reviewer can
# switch off on its own; the ids are part of the exported contract.
CITY_LAYERS = ["grid", "districts", "open-spaces", "exclusions", "parcels", "as-built",
               "structures", "roads", "trams", "walks", "portals", "labels", "legend"]
DISTRICT_LAYERS = ["districts", "open-spaces", "exclusions", "parcels", "structures",
                   "roads", "trams", "walks", "portals", "labels"]

# Committed profile names are kept for the two approaches that already ship a
# vector; any further hillside approach derives its slug from its alignment.
PROFILE_SLUGS = {"R4": "r4-west-ascent", "R5": "r5-east-ascent"}


def load(path: Path):
    with open(path, "r", encoding="utf-8") as fh:
        return json.load(fh)


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as fh:
        for block in iter(lambda: fh.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def f(v: float) -> str:
    """Fixed two-decimal formatting that is stable byte for byte."""
    text = f"{float(v):.2f}"
    if text.startswith("-") and float(text) == 0.0:
        return text[1:]
    return text


def by_id(rows):
    return sorted(rows, key=lambda row: row["id"])


def envelope_rect(envelope):
    (x0, z0), (x1, z1) = envelope
    return min(x0, x1), min(z0, z1), max(x0, x1), max(z0, z1)


def sorted_envelopes(envelopes):
    return sorted(envelopes, key=envelope_rect)


def sorted_chunks(chunks):
    return sorted(chunks, key=lambda chunk: (chunk["coord"][1], chunk["coord"][0]))


def sorted_lot_chunks(chunks):
    return sorted(chunks, key=lambda chunk: (chunk["cz"], chunk["cx"]))


def sorted_crossings(crossings):
    """X1 leads, then the remaining crossings by id."""
    return sorted(crossings, key=lambda c: (0 if c["id"].endswith(":X1") else 1, c["id"]))


def hillside_approaches(edges):
    """Authored ribbons that climb the hillside off the ground datum."""
    return sorted((e for e in edges
                   if e.get("alignment") and e["mode"] == "road" and e["level"] != "ground"
                   and e["surface_kind"] in ("ribbon", "deck")),
                  key=lambda e: e["alignment"])


def attrs(**kwargs) -> str:
    parts = []
    for key, value in kwargs.items():
        if value is None:
            continue
        name = {"class_": "class", "text_anchor": "text-anchor"}.get(key, key.replace("_", "-"))
        parts.append(f'{name}="{escape(str(value), {chr(34): "&quot;"})}"')
    return " ".join(parts)


def text(x, y, value, cls="label", anchor=None, extra=""):
    a = attrs(x=f(x), y=f(y), class_=cls, text_anchor=anchor)
    return f"<text {a}{extra}>{escape(str(value))}</text>"


class Projection:
    def __init__(self, bounds, canvas, pad_m=0.0):
        self.minx, self.minz, self.maxx, self.maxz = bounds
        w = max(self.maxx - self.minx, 1.0) + pad_m * 2
        h = max(self.maxz - self.minz, 1.0) + pad_m * 2
        self.scale = min((canvas["width"] - canvas["left"] * 2) / w / 1.0,
                         (canvas["height"] - canvas["top"] * 2) / h)
        self.ox = canvas["left"] + (canvas["width"] - canvas["left"] * 2 - w * self.scale) / 2
        self.oy = canvas["top"] + (canvas["height"] - canvas["top"] * 2 - h * self.scale) / 2
        self.minx -= pad_m
        self.minz -= pad_m

    def x(self, x):
        return self.ox + (x - self.minx) * self.scale

    def y(self, z):
        return self.oy + (z - self.minz) * self.scale

    def point(self, p):
        return self.x(p[0]), self.y(p[2])


def path_of(controls, proj, close=False):
    pts = [proj.point(p) for p in controls]
    d = "M" + " L".join(f"{f(x)} {f(y)}" for x, y in pts)
    if close:
        d += " Z"
    return d


def district_bounds(district):
    xs, zs = [], []
    for (x0, z0), (x1, z1) in district["envelopes"]:
        xs += [x0, x1]
        zs += [z0, z1]
    return min(xs), min(zs), max(xs), max(zs)


def style_block():
    return """<style>
text{font-family:Helvetica,Arial,sans-serif;fill:#20302c}
.title{font-size:30px;font-weight:bold}
.sub{font-size:13px;fill:#4b5b55}
.label{font-size:10px;font-weight:bold;fill:#20302c}
.micro{font-size:9px;fill:#4b5b55}
.chunk{font-size:9px;font-weight:bold;fill:#20302c}
.legend{font-size:12px}
.edge{fill:none;stroke-linecap:round;stroke-linejoin:round}
.asbuilt{fill:none;stroke:#8b9388;stroke-width:1.1;opacity:.45}
.parcel{fill:#6b5a4f;opacity:.55}
.port{fill:#fff6dc;stroke:#243b36;stroke-width:1.8}
.pier{fill:#5f4a3c;stroke:#2e241d;stroke-width:1.2}
.wall{stroke:#7b5a44;stroke-width:4;stroke-linecap:round}
.clear{fill:none;stroke:#467c8f;stroke-width:1.4;stroke-dasharray:6 4}
.hero{fill:none;stroke:#a83a54;stroke-width:2;stroke-dasharray:8 5}
.grid{stroke:#b9c4bd;stroke-width:.7;opacity:.55}
.scale{stroke:#20302c;stroke-width:2}
</style>"""


def svg_document(title, body, width, height):
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" '
        f'role="img" aria-labelledby="title desc">\n'
        f'<title id="title">{escape(title)}</title>\n'
        '<desc id="desc">GTCSA v0.2.6 W0 derived vector. World X east, Z south, Y up, metres. '
        'Design input, not an as-built survey. No reference image content is embedded or traced.</desc>\n'
        + style_block() + "\n" + body + "\n</svg>\n"
    )


def layer(name, rows, extra=""):
    """One independently toggleable group: stable id, toggle key and hit title."""
    toggle = name[:-1] if name.endswith("s") else name
    head = (f'<g id="{name}" data-layer="{name}" data-toggle="{toggle}" class="layer"{extra}>\n'
            f'<title>{name} layer</title>')
    return head + "\n" + "\n".join(rows) + "\n</g>"


def edge_stroke(e):
    if e["mode"] == "tram":
        return "#d7e3a2", "11 5", 3.0
    colour = LEVEL_COLOURS.get(e["level"], "#333")
    if e["mode"] == "stair":
        return colour, "2 3", 2.4
    if e["mode"] == "walk":
        return colour, None, 2.6
    if e["mode"] == "ramp":
        return colour, None, 4.5
    if e["level"] == "upper":
        return colour, None, 7.0
    if e["level"] == "terrace":
        return colour, None, 5.0
    return colour, None, max(3.0, min(10.0, e["width_m"] * 0.42))


def edge_svg(e, proj):
    colour, dash, width = edge_stroke(e)
    dash_attr = f' stroke-dasharray="{dash}"' if dash else ""
    title = (f'{e["id"]} | {e["mode"]}/{e["usage"]}/{e["level"]} | {f(e["length_m"])} m | '
             f'{f(e["width_m"])} m clear | max grade {f(e["max_abs_grade_pct"])}%')
    d = path_of(e["controls_x_y_z_m"], proj)
    row = (f'<path id="{escape(e["id"])}" data-id="{escape(e["id"])}" data-mode="{e["mode"]}" '
           f'data-level="{e["level"]}" data-alignment="{e["alignment"] or ""}" class="edge" '
           f'd="{d}" stroke="{colour}" stroke-width="{f(width)}"{dash_attr}>'
           f"<title>{escape(title)}</title></path>")
    if e["mode"] in ("walk", "stair"):
        row += f'\n<path data-for="{escape(e["id"])}" class="edge" d="{d}" stroke="#f7f3e7" stroke-width="1.1"/>'
    return row


def chunk_rect(chunk, proj, colour, cls="chunk-area", label=None):
    cx, cz = chunk["coord"]
    x0, z0 = cx * 128.0, cz * 128.0
    x1, z1 = x0 + 128.0, z0 + 128.0
    px0, py0 = proj.x(x0), proj.y(z0)
    px1, py1 = proj.x(x1), proj.y(z1)
    title = f'{chunk["id"]} | {chunk["disposition"]} | {chunk["reason"]}'
    rect = (f'<rect id="{escape(chunk["id"])}" data-id="{escape(chunk["id"])}" class="{cls}" '
            f'x="{f(px0)}" y="{f(py0)}" width="{f(px1 - px0)}" height="{f(py1 - py0)}" '
            f'fill="{colour}" fill-opacity="0.30" stroke="{colour}" stroke-width="1">'
            f"<title>{escape(title)}</title></rect>")
    if label:
        rect += "\n" + text((px0 + px1) / 2, (py0 + py1) / 2, label, "chunk", "middle")
    return rect


def full_plan(spines, ports, metamap, lots):
    proj = Projection((-384.0, -256.0, 896.0, 512.0), FULL)
    chunks = {(c["coord"][0], c["coord"][1]): c for c in spines["chunks"]}
    edge_by_id = {e["id"]: e for e in spines["edges"]}
    rows = {
        "grid": [], "districts": [], "open-spaces": [], "exclusions": [], "parcels": [],
        "as-built": [], "structures": [], "roads": [], "trams": [], "walks": [],
        "portals": [], "labels": [],
    }
    # Grid every 128 m.
    for x in range(-384, 897, 128):
        rows["grid"].append(f'<path class="grid" d="M{f(proj.x(x))} {f(proj.y(-256))} L{f(proj.x(x))} {f(proj.y(512))}"/>')
    for z in range(-256, 513, 128):
        rows["grid"].append(f'<path class="grid" d="M{f(proj.x(-384))} {f(proj.y(z))} L{f(proj.x(896))} {f(proj.y(z))}"/>')
    # District fills. A district may own several envelopes, so the element id
    # carries the envelope index while data-id keeps the graph id. The name tag
    # rides in the labels group so later fills cannot cover it, and repeats the
    # district toggle key so one selector hides the fill and its name together.
    for d in by_id(spines["districts"]):
        wire = d["id"].split(":")[-1]
        for index, env in enumerate(sorted_envelopes(d["envelopes"])):
            x0, z0, x1, z1 = envelope_rect(env)
            rows["districts"].append(
                f'<rect id="{escape(d["id"])}:env{index}" data-id="{escape(d["id"])}" '
                f'data-toggle="district" x="{f(proj.x(x0))}" y="{f(proj.y(z0))}" '
                f'width="{f((x1 - x0) * proj.scale)}" height="{f((z1 - z0) * proj.scale)}" '
                f'fill="{DISTRICT_COLOURS[wire]}" fill-opacity="0.28" '
                f'stroke="{DISTRICT_COLOURS[wire]}" stroke-width="1.2">'
                f'<title>{escape(d["label"])} | {d["owner"]} | {d["chunks"]} chunks | '
                f'envelope {index + 1} of {len(d["envelopes"])}</title></rect>')
            rows["labels"].append(
                text(proj.x(x0) + 6, proj.y(z0) + 14, f"{wire} / {d['owner']}", "label",
                     extra=f' data-for="{escape(d["id"])}" data-toggle="district"'))
    # Chunk dispositions.
    for key, chunk in sorted(chunks.items(), key=lambda kv: (kv[0][1], kv[0][0])):
        if chunk["disposition"] == "excluded":
            rows["exclusions"].append(chunk_rect(chunk, proj, "#b6544c"))
        elif chunk["disposition"] == "public_open_space":
            rows["open-spaces"].append(chunk_rect(chunk, proj, "#4f9a62"))
    # As-built parcel centres (read-only import; W3 owns the plan).
    parcels = []
    for chunk in sorted_lot_chunks(lots["chunks"]):
        for lot in chunk["lots"]:
            x, z = lot["center"]
            parcels.append((float(x), float(z), f'as-built:parcel:{chunk["cx"]},{chunk["cz"]}:{lot["id"]}'))
    for x, z, parcel_id in sorted(parcels):
        rows["parcels"].append(
            f'<circle class="parcel" data-id="{escape(parcel_id)}" '
            f'cx="{f(proj.x(x))}" cy="{f(proj.y(z))}" r="1.3"/>')
    # As-built lane chords.
    node_pos = {n["id"]: n["pos"] for n in by_id(metamap["nodes"])}
    for lane in by_id(metamap["lanes"]):
        pts = lane.get("control_points") or [node_pos[lane["from_node"]], node_pos[lane["to_node"]]]
        d = path_of(pts, proj)
        rows["as-built"].append(
            f'<path class="asbuilt" data-id="as-built:lane:{lane["id"]}" d="{d}">'
            f'<title>{escape(lane.get("street_name", "lane"))} | as-built v0.2.5 centreline</title></path>')
    hx0, hz0 = -128.0, -128.0
    hx1, hz1 = 128.0, 128.0
    rows["as-built"].append(
        f'<rect class="hero" data-id="as-built:hero-envelope" x="{f(proj.x(hx0))}" y="{f(proj.y(hz0))}" '
        f'width="{f((hx1 - hx0) * proj.scale)}" height="{f((hz1 - hz0) * proj.scale)}">'
        '<title>Hero envelope [-128,128] x [-128,128]; signed seam is chunk (-2,-1)</title></rect>')
    sx, sz = -2, -1
    rows["as-built"].append(
        f'<rect class="hero" data-id="as-built:seam-chunk" x="{f(proj.x(sx * 128))}" y="{f(proj.y(sz * 128))}" '
        f'width="{f(128 * proj.scale)}" height="{f(128 * proj.scale)}"><title>Signed seam chunk (-2,-1)</title></rect>')
    # Structures.
    for s in by_id(spines["structures"]):
        kind = s["kind"]
        if kind == "pier":
            rows["structures"].append(
                f'<circle class="pier" id="{escape(s["id"])}" data-id="{escape(s["id"])}" '
                f'cx="{f(proj.x(s["pos"][0]))}" cy="{f(proj.y(s["pos"][2]))}" r="{f(max(2.5, s["radius_m"] * proj.scale * 4))}">'
                f'<title>{escape(s["id"])} | pier r={f(s["radius_m"])} m</title></circle>')
        elif kind == "retaining_wall":
            d = path_of([[x, 0.0, z] for x, z in s["polyline_xz"]], proj)
            rows["structures"].append(
                f'<path class="wall" id="{escape(s["id"])}" data-id="{escape(s["id"])}" d="{d}">'
                f'<title>{escape(s["id"])} | retaining wall {f(s["base_y_m"])}..{f(s["top_y_m"])} m</title></path>')
        elif kind == "foundation":
            d = path_of([[x, 0.0, z] for x, z in s["polygon_xz"]], proj, close=True)
            rows["structures"].append(
                f'<path id="{escape(s["id"])}" data-id="{escape(s["id"])}" d="{d}" fill="none" '
                f'stroke="#7b5a44" stroke-width="1" stroke-dasharray="7 4"><title>{escape(s["id"])} | foundation reserve</title></path>')
        elif kind == "clear_volume":
            box = s["box_m"]
            x0, z0 = box["min"][0], box["min"][2]
            x1, z1 = box["max"][0], box["max"][2]
            rows["structures"].append(
                f'<rect class="clear" id="{escape(s["id"])}" data-id="{escape(s["id"])}" '
                f'x="{f(proj.x(x0))}" y="{f(proj.y(z0))}" width="{f((x1 - x0) * proj.scale)}" '
                f'height="{f((z1 - z0) * proj.scale)}"><title>{escape(s["id"])} | {s["for"]} clear volume '
                f'{f(box["min"][1])}..{f(box["max"][1])} m</title></rect>')
        elif kind in ("bridge_deck", "walk_deck"):
            e = edge_by_id.get(s.get("edge_id"))
            if e:
                d = path_of(e["controls_x_y_z_m"], proj)
                rows["structures"].append(
                    f'<path id="{escape(s["id"])}" data-id="{escape(s["id"])}" d="{d}" fill="none" '
                    f'stroke="#314c63" stroke-width="{f(max(2.0, e["width_m"] * proj.scale * 0.35))}" '
                    f'stroke-opacity=".55"><title>{escape(s["id"])} | {kind} top {f(s["top_y_m"])} m '
                    f'underside {f(s["underside_y_m"])} m</title></path>')
    # Edges.
    alignment_labels = set()
    for e in by_id(spines["edges"]):
        if e["mode"] == "tram":
            rows["trams"].append(edge_svg(e, proj))
        elif e["mode"] in ("walk", "stair"):
            rows["walks"].append(edge_svg(e, proj))
        else:
            rows["roads"].append(edge_svg(e, proj))
        mid = e["controls_x_y_z_m"][len(e["controls_x_y_z_m"]) // 2]
        if e["alignment"]:
            alignment_labels.add(e["alignment"])
            rows["labels"].append(text(proj.x(mid[0]) + 3, proj.y(mid[2]) - 4, e["alignment"], "label"))
    # Portals.
    for p in by_id(ports["ports"]):
        x, y = proj.point(p["pos"])
        rows["portals"].append(
            f'<circle class="port" id="{escape(p["id"])}" data-id="{escape(p["id"])}" data-pair="{escape(p["pair_id"])}" '
            f'cx="{f(x)}" cy="{f(y)}" r="4.6"><title>{escape(p["id"])} | {p["mode"]} | '
            f'({f(p["pos"][0])}, {f(p["pos"][1])}, {f(p["pos"][2])}) | yaw {f(p["yaw_deg"])} | '
            f'{f(p["clear_width_m"])} m | {p["status"]}</title></circle>')
    # Stacked crossing markers. The tag is only drawn when the crossing id is
    # not already carried by an edge alignment label, so it never doubles up.
    for c in sorted_crossings(spines["crossings"]):
        x, y = proj.x(c["at_xz"][0]), proj.y(c["at_xz"][1])
        label = c["id"].split(":")[-1]
        rows["labels"].append(
            f'<circle id="{escape(c["id"])}" data-id="{escape(c["id"])}" cx="{f(x)}" cy="{f(y)}" r="13" '
            f'fill="none" stroke="#243b36" stroke-width="2"><title>{escape(c["id"])} | '
            f'{len(c["supports"])} stacked supports</title></circle>')
        if label not in alignment_labels:
            rows["labels"].append(text(x + 18, y + 26, label, "label"))
    body = [
        '<rect width="100%" height="100%" fill="#f7f3e7"/>',
        text(64, 34, "GTCSA v0.2.6 / W0 city graph and port plan", "title"),
        text(64, 52, "World metres, X east, Z south. Derived from plan_v0217; proposed, not an as-built survey. "
                      "No reference content embedded.", "sub"),
    ]
    for name in CITY_LAYERS[:-1]:
        body.append(layer(name, rows[name]))
    # Legend.
    lx, ly = 64.0, 660.0
    legend = [
        text(lx, ly - 24, "LEVELS / LAYERS", "label"),
        f'<path d="M{f(lx)} {f(ly)} h30" stroke="{LEVEL_COLOURS["ground"]}" stroke-width="5"/>',
        text(lx + 38, ly + 4, "ground datum 0.1 m", "legend"),
        f'<path d="M{f(lx + 180)} {f(ly)} h30" stroke="{LEVEL_COLOURS["terrace"]}" stroke-width="5"/>',
        text(lx + 218, ly + 4, "terrace 6.0 m (proposed)", "legend"),
        f'<path d="M{f(lx + 450)} {f(ly)} h30" stroke="{LEVEL_COLOURS["arcade"]}" stroke-width="5"/>',
        text(lx + 488, ly + 4, "arcade 7.1 m", "legend"),
        f'<path d="M{f(lx + 650)} {f(ly)} h30" stroke="{LEVEL_COLOURS["upper"]}" stroke-width="5"/>',
        text(lx + 688, ly + 4, "upper 14.1 m", "legend"),
        f'<path d="M{f(lx)} {f(ly + 24)} h30" stroke="#d7e3a2" stroke-width="3" stroke-dasharray="11 5"/>',
        text(lx + 38, ly + 28, "tram wire", "legend"),
        f'<circle class="port" cx="{f(lx + 195)}" cy="{f(ly + 24)}" r="4.2"/>',
        text(lx + 206, ly + 28, f"port ({'/'.join(sorted({p['status'] for p in ports['ports']}))})", "legend"),
        f'<rect class="hero" x="{f(lx + 380)}" y="{f(ly + 14)}" width="26" height="20"/>',
        text(lx + 414, ly + 28, "hero envelope / signed seam", "legend"),
        f'<rect x="{f(lx + 700)}" y="{f(ly + 14)}" width="22" height="20" fill="#b6544c" fill-opacity=".3"/>',
        text(lx + 730, ly + 28, "excluded chunk", "legend"),
        f'<path class="scale" d="M{f(lx)} {f(ly + 56)} h{f(128 * proj.scale)}"/>',
        f'<path class="scale" d="M{f(lx)} {f(ly + 51)} v10 M{f(lx + 128 * proj.scale)} {f(ly + 51)} v10"/>',
        text(lx + 134 * proj.scale, ly + 60, "128 m", "legend"),
        text(lx, ly + 82, "Toggle groups: " + " | ".join(CITY_LAYERS[:-1]), "micro"),
        text(lx, ly + 94, f'Plan scale {f(1 / proj.scale)} m per SVG unit / full extent 1280 x 768 m', "micro"),
    ]
    body.append(layer("legend", legend))
    return svg_document("GTCSA v0.2.6 W0 city plan", "\n".join(body), FULL["width"], FULL["height"])


def before_after(spines, ports, metamap):
    canvas = dict(width=980, height=1140, left=54.0, top=44.0)
    proj = Projection((-384.0, -256.0, 896.0, 512.0), dict(width=980, height=520, left=54.0, top=44.0))
    rows = ['<rect width="100%" height="100%" fill="#f7f3e7"/>',
            text(54, 30, "v0.2.5 as-built vs v0.2.6 plan / identical coordinates", "title")]
    node_pos = {n["id"]: n["pos"] for n in by_id(metamap["nodes"])}
    before = []
    for lane in by_id(metamap["lanes"]):
        pts = lane.get("control_points") or [node_pos[lane["from_node"]], node_pos[lane["to_node"]]]
        before.append(f'<path class="asbuilt" data-id="as-built:lane:{lane["id"]}" d="{path_of(pts, proj)}"/>')
    for chunk in sorted_chunks(spines["chunks"]):
        if chunk["disposition"] in ("excluded",):
            before.append(chunk_rect(chunk, proj, "#b6544c"))
    after = []
    for e in by_id(spines["edges"]):
        after.append(edge_svg(e, proj))
    for p in by_id(ports["ports"]):
        x, y = proj.point(p["pos"])
        after.append(f'<circle class="port" data-id="{escape(p["id"])}" cx="{f(x)}" cy="{f(y)}" r="4.2"/>')
    body = [
        '<g transform="translate(0 30)">',
        text(54, 52, "BEFORE / v0.2.5 as-built centre lines", "label"),
        layer("before", before),
        "</g>",
        '<g transform="translate(0 572)">',
        text(54, 52, "AFTER / plan_v0217 trunk, walks and proposed ports", "label"),
        layer("after", after),
        "</g>",
    ]
    return svg_document("GTCSA v0.2.6 W0 before/after overlay", "\n".join(rows + body), canvas["width"], canvas["height"])


def district_inset(district, spines, ports, lots):
    x0, z0, x1, z1 = district_bounds(district)
    proj = Projection((x0, z0, x1, z1), INSET, pad_m=20.0)
    rows = {
        "districts": [], "open-spaces": [], "exclusions": [], "parcels": [], "structures": [],
        "roads": [], "trams": [], "walks": [], "portals": [], "labels": [],
    }
    wire = district["id"].split(":")[-1]
    for index, env in enumerate(sorted_envelopes(district["envelopes"])):
        ax, az, bx, bz = envelope_rect(env)
        rows["districts"].append(
            f'<rect id="{escape(district["id"])}:env{index}" data-id="{escape(district["id"])}" '
            f'x="{f(proj.x(ax))}" y="{f(proj.y(az))}" width="{f((bx - ax) * proj.scale)}" '
            f'height="{f((bz - az) * proj.scale)}" '
            f'fill="{DISTRICT_COLOURS[wire]}" fill-opacity=".24" stroke="{DISTRICT_COLOURS[wire]}" stroke-width="1.4">'
            f'<title>{escape(district["label"])} | envelope {index + 1} of {len(district["envelopes"])}</title></rect>')
    for chunk in sorted_chunks(spines["chunks"]):
        if chunk["district"] != wire:
            continue
        if chunk["disposition"] == "excluded":
            rows["exclusions"].append(chunk_rect(chunk, proj, "#b6544c"))
        elif chunk["disposition"] == "public_open_space":
            rows["open-spaces"].append(chunk_rect(chunk, proj, "#4f9a62"))
    for chunk in sorted_lot_chunks(lots["chunks"]):
        if chunk["district"] != wire:
            continue
        for lot in chunk["lots"]:
            x, z = lot["center"]
            rows["parcels"].append(
                f'<circle class="parcel" data-id="as-built:parcel:{chunk["cx"]},{chunk["cz"]}:{lot["id"]}" '
                f'cx="{f(proj.x(x))}" cy="{f(proj.y(z))}" r="1.5"/>')
    for e in by_id(spines["edges"]):
        if wire not in e["districts"]:
            continue
        if e["mode"] == "tram":
            rows["trams"].append(edge_svg(e, proj))
        elif e["mode"] in ("walk", "stair"):
            rows["walks"].append(edge_svg(e, proj))
        else:
            rows["roads"].append(edge_svg(e, proj))
        mid = e["controls_x_y_z_m"][len(e["controls_x_y_z_m"]) // 2]
        if e["mode"] in ("road", "tram"):
            rows["labels"].append(text(proj.x(mid[0]) + 3, proj.y(mid[2]) - 4,
                                       e["alignment"] or e["id"].split(":")[-1], "label"))
    for s in by_id(spines["structures"]):
        if s["kind"] == "pier":
            inside = x0 <= s["pos"][0] <= x1 and z0 <= s["pos"][2] <= z1
            if inside:
                rows["structures"].append(
                    f'<circle class="pier" id="{escape(s["id"])}" data-id="{escape(s["id"])}" '
                    f'cx="{f(proj.x(s["pos"][0]))}" cy="{f(proj.y(s["pos"][2]))}" r="3">'
                    f'<title>{escape(s["id"])} | pier</title></circle>')
        elif s["kind"] == "retaining_wall":
            d = path_of([[x, 0.0, z] for x, z in s["polyline_xz"]], proj)
            rows["structures"].append(
                f'<path class="wall" id="{escape(s["id"])}" data-id="{escape(s["id"])}" d="{d}">'
                f'<title>{escape(s["id"])} | retaining wall</title></path>')
        elif s["kind"] == "clear_volume":
            box = s["box_m"]
            ax, az = box["min"][0], box["min"][2]
            bx, bz = box["max"][0], box["max"][2]
            rows["structures"].append(
                f'<rect class="clear" id="{escape(s["id"])}" data-id="{escape(s["id"])}" '
                f'x="{f(proj.x(ax))}" y="{f(proj.y(az))}" '
                f'width="{f((bx - ax) * proj.scale)}" height="{f((bz - az) * proj.scale)}">'
                f'<title>{escape(s["id"])} | clear volume</title></rect>')
    for pair in by_id(ports["pairs"]):
        if wire not in pair["districts"]:
            continue
        for p in by_id(ports["ports"]):
            if p["pair_id"] != pair["id"]:
                continue
            x, y = proj.point(p["pos"])
            rows["portals"].append(
                f'<circle class="port" id="{escape(p["id"])}" data-id="{escape(p["id"])}" '
                f'cx="{f(x)}" cy="{f(y)}" r="5">'
                f'<title>{escape(p["id"])} | {p["mode"]} | ({f(p["pos"][0])}, {f(p["pos"][2])})</title></circle>')
    body = [
        f'<rect width="100%" height="100%" fill="#f7f3e7"/>',
        text(54, 30, f'{district["label"]} / {district["owner"]} / {district["chunks"]} chunks', "title"),
        text(54, 47, f'Envelope {district["envelopes"]} | datum {district["datum_y_m"]} m | IDs resolve to plan_v0217', "sub"),
    ]
    for name in ("districts", "open-spaces", "exclusions", "parcels", "structures", "roads", "trams", "walks", "portals", "labels"):
        body.append(layer(name, rows[name]))
    return svg_document(f'GTCSA v0.2.6 W0 district {district["label"]}', "\n".join(body), INSET["width"], INSET["height"])


def profile(edge, title):
    width, height = 900, 430
    left, top, right, bottom = 74.0, 54.0, 40.0, 64.0
    stations = edge["stations_m"]
    ys = [p[1] for p in edge["controls_x_y_z_m"]]
    smin, smax = 0.0, max(stations[-1], 1.0)
    ymin, ymax = min(0.0, min(ys) - 1.0), max(ys) + 3.0

    def px(s):
        return left + (s - smin) / (smax - smin) * (width - left - right)

    def py(y):
        return height - bottom - (y - ymin) / (ymax - ymin) * (height - top - bottom)

    rows = [f'<rect width="100%" height="100%" fill="#f7f3e7"/>',
            text(left, 30, title, "title"),
            text(left, 48, f'{edge["id"]} | {f(edge["length_m"])} m | max grade {f(edge["max_abs_grade_pct"])}% | '
                           f'elevation basis: {edge["elevation_basis"]} (design proposal, not surveyed)', "sub")]
    # Grid.
    for s in range(0, int(smax) + 1, 100):
        rows.append(f'<path class="grid" d="M{f(px(s))} {f(py(ymin))} L{f(px(s))} {f(py(ymax))}"/>')
        rows.append(text(px(s), height - bottom + 16, f"{s} m", "micro", "middle"))
    for y in range(0, int(ymax) + 1, 3):
        rows.append(f'<path class="grid" d="M{f(px(smin))} {f(py(y))} L{f(px(smax))} {f(py(y))}"/>')
        rows.append(text(left - 8, py(y) + 3, f"{y} m", "micro", "end"))
    # Ground datum.
    rows.append(f'<path d="M{f(px(smin))} {f(py(0.1))} L{f(px(smax))} {f(py(0.1))}" stroke="#9aa89f" stroke-width="1.4" stroke-dasharray="6 4"/>')
    rows.append(text(px(smax) - 4, py(0.1) - 5, "as-built datum 0.1 m", "micro", "end"))
    # Profile.
    d = "M" + " L".join(f"{f(px(s))} {f(py(y))}" for s, y in zip(stations, ys))
    rows.append(f'<path id="{escape(edge["id"])}" data-id="{escape(edge["id"])}" d="{d}" fill="none" stroke="#b06a3c" stroke-width="4"/>')
    for s, y in zip(stations, ys):
        rows.append(f'<circle cx="{f(px(s))}" cy="{f(py(y))}" r="3" fill="#20302c"/>')
        rows.append(text(px(s) + 5, py(y) - 6, f(y), "micro"))
    rows.append(text(left, height - 16, "Station is horizontal XZ arc length; vertical rise is shown separately. "
                                       "W1 must replace this proposal with terrain-derived grades before freezing ports.", "micro"))
    return svg_document(f"GTCSA v0.2.6 W0 profile {edge['id']}", "\n".join(rows), width, height)


def section(crossing, edges, structures):
    """One section per stacked crossing. Supports are drawn bottom-up by level."""
    width, height = 900, 520
    left, right, top, bottom = 90.0, 60.0, 70.0, 90.0
    edge_by_id = {e["id"]: e for e in edges}
    label = crossing["id"].split(":")[-1]
    at_x, at_z = crossing["at_xz"]
    supports = sorted(crossing["supports"],
                      key=lambda s: (LEVEL_ORDER.index(s["level"]) if s["level"] in LEVEL_ORDER else 99,
                                     s["support_id"]))
    ground = supports[0]
    xmin, xmax = at_x - 120.0, at_x + 120.0
    ymin = -1.0
    ymax = max(s["top_y_m"] for s in supports) + 3.0

    def px(x):
        return left + (x - xmin) / (xmax - xmin) * (width - left - right)

    def py(y):
        return height - bottom - (y - ymin) / (ymax - ymin) * (height - top - bottom)

    link_count = len(crossing.get("level_links", []))
    rows = [f'<rect width="100%" height="100%" fill="#f7f3e7"/>',
            text(left, 32, f"Section {label} / stacked crossing at ({f(at_x)}, {f(at_z)})", "title"),
            text(left, 50, f"{len(supports)} different support IDs. Level changes exist only through the "
                           f"{link_count} declared stairs/ramps. Not to scale; heights from plan_v0217.", "sub")]
    for y in range(0, int(ymax) + 1, 3):
        rows.append(f'<path class="grid" d="M{f(px(xmin))} {f(py(y))} L{f(px(xmax))} {f(py(y))}"/>')
        rows.append(text(left - 8, py(y) + 3, f"{y} m", "micro", "end"))
    # Lowest support: the as-built street the crossing sits on.
    rows.append(f'<path data-id="{escape(ground["support_id"])}" d="M{f(px(xmin))} {f(py(ground["top_y_m"]))} '
                f'L{f(px(xmax))} {f(py(ground["top_y_m"]))}" stroke="#7f6c58" stroke-width="3">'
                f'<title>{escape(ground["support_id"])} | {ground["level"]} {f(ground["top_y_m"])} m</title></path>')
    rows.append(text(px(xmin) + 4, py(ground["top_y_m"]) - 6,
                     f'{ground["support_id"].split(":")[-1]} {ground["level"]} / {f(ground["top_y_m"])} m', "micro"))
    # Decks above the street.
    for support in supports[1:]:
        sid = support["support_id"]
        y0, y1 = support["underside_y_m"], support["top_y_m"]
        colour = LEVEL_COLOURS.get(support["level"], "#333")
        rows.append(f'<rect id="{escape(sid)}:deck" data-id="{escape(sid)}" x="{f(px(xmin + 10))}" '
                    f'y="{f(py(y1))}" width="{f(px(xmax - 10) - px(xmin + 10))}" '
                    f'height="{f(py(y0) - py(y1))}" fill="{colour}" fill-opacity=".45" '
                    f'stroke="{colour}" stroke-width="2"><title>{escape(sid)} | {support["level"]} '
                    f'{f(y0)}..{f(y1)} m</title></rect>')
        rows.append(text(px(xmin + 16), py((y0 + y1) / 2) + 4,
                         f'{sid.split(":")[-1]} {support["level"]} / {f(y1)} m', "label"))
    # Clearances between stacked supports, one dimension line each.
    by_support = {s["support_id"]: s for s in supports}
    for index, row in enumerate(sorted(crossing.get("clearance_m", []),
                                       key=lambda r: (r["under"], r["over"]))):
        under, over = by_support.get(row["under"]), by_support.get(row["over"])
        if under is None or over is None:
            continue
        x = at_x - 30.0 + 24.0 * index
        rows.append(f'<path data-clearance-under="{escape(row["under"])}" data-clearance-over="{escape(row["over"])}" '
                    f'd="M{f(px(x))} {f(py(over["top_y_m"]))} L{f(px(x))} {f(py(under["underside_y_m"]))}" '
                    f'stroke="#a83a54" stroke-width="1.4"><title>{f(row["clear_m"])} m {row["requirement"]} '
                    f'clearance</title></path>')
        rows.append(text(px(x) + 6, py((over["top_y_m"] + under["underside_y_m"]) / 2),
                         f'{f(row["clear_m"])} m {row["requirement"]} clearance', "micro"))
    # Piers inside the section window.
    for s in by_id(structures):
        if s["kind"] != "pier" or not (xmin <= s["pos"][0] <= xmax):
            continue
        rows.append(f'<rect class="pier" id="{escape(s["id"])}" data-id="{escape(s["id"])}" '
                    f'x="{f(px(s["pos"][0]) - 5)}" y="{f(py(s["top_y_m"]))}" width="10" '
                    f'height="{f(py(s["base_y_m"]) - py(s["top_y_m"]))}">'
                    f'<title>{escape(s["id"])}</title></rect>')
    rows.append(text(left, height - 18, "Clear volumes are checked along the whole swept envelope, not only at the crossing centre. "
                                        "Piers stay outside the freight and lowest-deck envelopes.", "micro"))
    return svg_document(f"GTCSA v0.2.6 W0 section {label}", "\n".join(rows), width, height)


def write_outputs(out_dir: Path):
    spines = load(PLAN / "spines.json")
    ports = load(PLAN / "ports.json")
    metamap = load(MAP / "metamap.json")
    lots = load(MAP / "building_lots.json")
    out_dir.mkdir(parents=True, exist_ok=True)
    for sub in ("districts", "profiles", "sections"):
        (out_dir / sub).mkdir(parents=True, exist_ok=True)
    outputs = {}
    outputs["city-plan.svg"] = full_plan(spines, ports, metamap, lots)
    outputs["before-after.svg"] = before_after(spines, ports, metamap)
    for district in by_id(spines["districts"]):
        wire = district["id"].split(":")[-1]
        outputs[f"districts/{wire}.svg"] = district_inset(district, spines, ports, lots)
    for edge in hillside_approaches(spines["edges"]):
        slug = PROFILE_SLUGS.get(edge["alignment"], f'{edge["alignment"].lower()}-ascent')
        outputs[f"profiles/{slug}.svg"] = profile(edge, f'{edge["alignment"]} hillside approach / station-elevation')
    for crossing in sorted_crossings(spines["crossings"]):
        slug = crossing["id"].split(":")[-1].lower()
        outputs[f"sections/{slug}.svg"] = section(crossing, spines["edges"], spines["structures"])
    for rel, text_body in sorted(outputs.items()):
        path = out_dir / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text_body, encoding="utf-8")
    index = {
        "generated_by": "tools/export_plan_v0217_svg.py",
        "schema": "assets/maps/hk_downtown/plan_v0217/schema.json",
        "sources": {
            "assets/maps/hk_downtown/plan_v0217/spines.json": sha256(PLAN / "spines.json"),
            "assets/maps/hk_downtown/plan_v0217/ports.json": sha256(PLAN / "ports.json"),
            "assets/maps/hk_downtown/metamap.json": sha256(MAP / "metamap.json"),
            "assets/maps/hk_downtown/building_lots.json": sha256(MAP / "building_lots.json"),
        },
        "outputs": [{"path": rel, "sha256": sha256(out_dir / rel)} for rel in sorted(outputs)],
        "groups": {"city-plan.svg": CITY_LAYERS, "districts/*.svg": DISTRICT_LAYERS},
        "notes": "Derived vectors are committed. Rebuild with --check to prove byte equality. "
                 "Every group id is an independent toggle; no timestamps or paths are embedded.",
    }
    (out_dir / "index.json").write_text(json.dumps(index, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    return sorted(outputs) + ["index.json"]


def tree_files(root: Path):
    return sorted(str(p.relative_to(root)) for p in root.rglob("*") if p.is_file())


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out-dir", type=Path, default=DEFAULT_OUT)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args(argv)
    if args.check:
        temp = Path(tempfile.mkdtemp(prefix="plan-v0217-"))
        try:
            write_outputs(temp)
            committed = tree_files(args.out_dir) if args.out_dir.exists() else []
            rebuilt = tree_files(temp)
            if committed != rebuilt:
                print(f"vector tree drift: committed {committed} != rebuilt {rebuilt}")
                return 1
            drift = [rel for rel in rebuilt if (args.out_dir / rel).read_bytes() != (temp / rel).read_bytes()]
            if drift:
                print("vector byte drift: " + ", ".join(drift))
                return 1
            print(f"plan vectors OK ({len(rebuilt)} files, byte-identical)")
            return 0
        finally:
            shutil.rmtree(temp, ignore_errors=True)
    files = write_outputs(args.out_dir)
    print(f"wrote {len(files)} plan vector files to {args.out_dir}")
    for rel in files:
        print(f"  {rel}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
