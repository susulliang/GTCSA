#!/usr/bin/env python3
"""Human-reviewable outputs of the street bake: debug SVG, unresolved CSV, coverage.

The SVG is the plan's §3 debug drawing: raw projected centreline against the
final section, junction ids, the coverage boundary, deck layers and the gold
route.  It is a diagnostic, never a runtime asset.
"""

from __future__ import annotations

import math
from pathlib import Path

STYLE = {
    "raw": 'stroke="#9aa0a6" stroke-width="1.2" fill="none"',
    "arterial": 'stroke="#1a73e8" stroke-width="4" fill="none"',
    "collector": 'stroke="#188038" stroke-width="3" fill="none"',
    "local": 'stroke="#5f6368" stroke-width="2" fill="none"',
    "walk": 'stroke="#b06000" stroke-width="2" fill="none" stroke-dasharray="6 4"',
    "deck": 'stroke="#8e24aa" stroke-width="3" fill="none"',
    "tunnel": 'stroke="#8e24aa" stroke-width="2" fill="none" stroke-dasharray="2 3"',
    "boundary": 'stroke="#d93025" stroke-width="2" fill="none" stroke-dasharray="10 6"',
    "gold": 'stroke="#f9ab00" stroke-width="6" fill="none" stroke-opacity="0.55"',
}


def _path(points: list[list[float]] | list[tuple[float, float]], closed: bool = False) -> str:
    first = points[0]
    parts = [f"M {first[0]:.1f} {first[1] if len(first) == 2 else first[2]:.1f}"]
    for point in points[1:]:
        parts.append(f"L {point[0]:.1f} {point[1] if len(point) == 2 else point[2]:.1f}")
    if closed:
        parts.append("Z")
    return " ".join(parts)


def debug_svg(
    document: dict,
    snapshot,
    coverage_polygon: list[tuple[float, float]],
    aoi_polygon: list[tuple[float, float]],
    gold_route: dict,
    path: Path,
) -> None:
    """Write the review drawing (metres, north up, x east)."""
    xs = [point[0] for point in coverage_polygon]
    zs = [point[1] for point in coverage_polygon]
    x0, x1 = min(xs) - 80.0, max(xs) + 80.0
    z0, z1 = min(zs) - 80.0, max(zs) + 80.0
    width = x1 - x0
    height = z1 - z0
    parts = [
        '<?xml version="1.0" encoding="UTF-8"?>',
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{x0:.1f} {z0:.1f} {width:.1f} {height:.1f}" '
        f'width="{width / 3:.0f}" height="{height / 3:.0f}">',
        f'<rect x="{x0:.1f}" y="{z0:.1f}" width="{width:.1f}" height="{height:.1f}" fill="#fbfbf8"/>',
        f'<path d="{_path(aoi_polygon, closed=True)}" {STYLE["raw"]} stroke-dasharray="4 8"/>',
        f'<path d="{_path(coverage_polygon, closed=True)}" {STYLE["boundary"]}/>',
    ]
    # Raw projected source, for the before/after overlay.
    for way in sorted(snapshot.elements, key=lambda item: item.id):
        parts.append(f'<path d="{_path(way.points)}" {STYLE["raw"]} stroke-opacity="0.55"/>')
    # Final sections, styled by label rank and deck.
    priority: dict[str, str] = {}
    for run in document["name_runs"]:
        for section_id in run["section_ids"]:
            priority[section_id] = run["priority"]
    for section in sorted(document["sections"], key=lambda item: item["id"]):
        if section["layer"] != 0:
            style = STYLE["deck"] if "walk" not in section["access"] else STYLE["walk"]
        elif "drive" not in section["access"]:
            style = STYLE["walk"]
        else:
            style = STYLE.get(priority.get(section["id"], "local"), STYLE["local"])
        parts.append(f'<path d="{_path(section["xyz_m"])}" {style}/>')
    # Gold route, drawn over the sections it uses.
    for section in document["sections"]:
        if int(section["parent"][1:]) in set(gold_route["way_ids"]):
            parts.append(f'<path d="{_path(section["xyz_m"])}" {STYLE["gold"]}/>')
    # Junctions.
    for junction in sorted(document["junctions"], key=lambda item: item["id"]):
        cx = sum(point[0] for point in junction["footprint_xz"]) / len(junction["footprint_xz"])
        cz = sum(point[1] for point in junction["footprint_xz"]) / len(junction["footprint_xz"])
        parts.append(f'<circle cx="{cx:.1f}" cy="{cz:.1f}" r="4" fill="#d93025"/>')
        if len(junction["approaches"]) >= 4:
            parts.append(
                f'<text x="{cx + 6:.1f}" y="{cz - 6:.1f}" font-family="sans-serif" '
                f'font-size="9" fill="#202124">{junction["id"]}</text>'
            )
    # Landmarks and the gold-route anchors.
    for label, (x, z) in gold_route["anchors"].items():
        parts.append(f'<circle cx="{x:.1f}" cy="{z:.1f}" r="3" fill="#202124"/>')
        parts.append(
            f'<text x="{x + 6:.1f}" y="{z + 12:.1f}" font-family="sans-serif" font-size="10" '
            f'fill="#202124">{_escape(label)}</text>'
        )
    parts.append(
        f'<text x="{x0 + 20:.1f}" y="{z1 - 20:.1f}" font-family="sans-serif" font-size="14" '
        f'fill="#202124">cq_streets_v012 - {len(document["sections"])} sections, '
        f'{len(document["junctions"])} junctions, {len(document["name_runs"])} name runs</text>'
    )
    parts.append(
        f'<text x="{x0 + 20:.1f}" y="{z1 - 40:.1f}" font-family="sans-serif" font-size="11" '
        f'fill="#5f6368">grey = raw Overpass centreline, coloured = baked section, '
        f'purple = deck/tunnel, orange dashes = walk-only</text>'
    )
    parts.append("</svg>")
    path.write_text("\n".join(parts) + "\n", encoding="utf-8")


def _escape(text: str) -> str:
    return (
        text.replace("&", "&amp;")
        .replace("<", "&lt;")
        .replace(">", "&gt;")
        .replace('"', "&quot;")
    )


def unresolved_csv(diagnostics: list[dict], path: Path) -> None:
    """Sorted CSV of everything the bake could not resolve on its own."""
    columns = ["feature", "way_id", "owner", "detail", "x", "z"]
    lines = [",".join(columns)]
    for row in sorted(
        diagnostics,
        key=lambda item: (item["feature"], item["way_id"], item["detail"]),
    ):
        values = []
        for column in columns:
            text = str(row.get(column, ""))
            values.append('"' + text.replace('"', '""') + '"' if "," in text or '"' in text else text)
        lines.append(",".join(values))
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")


def exception_summary(diagnostics: list[dict]) -> dict:
    counts: dict[str, int] = {}
    for row in diagnostics:
        counts[row["feature"]] = counts.get(row["feature"], 0) + 1
    return dict(sorted(counts.items()))


def length_by_name(document: dict) -> dict:
    """Named centreline length per street, for the coverage report."""
    totals: dict[str, float] = {}
    names = {entry["id"]: entry for entry in document["names"]}
    for section in document["sections"]:
        if not section["name_id"]:
            continue
        length = sum(
            math.hypot(b[0] - a[0], b[2] - a[2])
            for a, b in zip(section["xyz_m"], section["xyz_m"][1:])
        )
        entry = names.get(section["name_id"], {})
        label = f"{entry.get('zh', section['name_id'])} / {entry.get('en') or '-'}"
        totals[label] = totals.get(label, 0.0) + length
    return {key: round(value, 1) for key, value in sorted(totals.items(), key=lambda item: -item[1])}


def csv_bytes(diagnostics: list[dict]) -> bytes:
    """Sorted CSV of everything the bake could not resolve on its own."""
    columns = ["feature", "way_id", "owner", "detail", "x", "z"]
    lines = [",".join(columns)]
    for row in sorted(diagnostics, key=lambda item: (item["feature"], item["way_id"], item["detail"])):
        values = []
        for column in columns:
            text = str(row.get(column, ""))
            values.append('"' + text.replace('"', '""') + '"' if "," in text or '"' in text else text)
        lines.append(",".join(values))
    return ("\n".join(lines) + "\n").encode("utf-8")
