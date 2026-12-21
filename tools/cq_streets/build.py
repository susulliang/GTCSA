#!/usr/bin/env python3
"""The v0.2.12 street bake: raw Overpass ways -> schema v1 street document.

Deterministic and offline.  The pipeline is:

1. read the committed snapshot, classify every way's carriageway (``tags``);
2. project into ``cq_slice_xz_m`` and compute the vertical profile (``frame``);
3. clip each way to the coverage polygon, then split at shared traversable nodes;
4. assign ports (node ports only where another section shares them, boundary
   ports at the polygon), cumulative stations, name table, junctions, name runs
   and swept-volume envelopes;
5. canonicalise (sorted, 1 mm quantized) and serialise with the contract writer.

Nothing here fetches, and nothing here reads a rendered line: a missing node
position is an error, not something to snap to the nearest polyline.
"""

from __future__ import annotations

import math

from . import clip, contract, frame, tags as tagmod

SLICE_RECT = (0.0, 0.0, 768.0, 896.0)
#: Any pair of vertices closer than this after quantization collapses.
MIN_POINT_GAP_M = 0.02
#: Provenance strength for a name entry shared by several ways of one street.
#: A reviewed spelling outranks everything; an OSM name beats an override that
#: only repaired a way the snapshot left unnamed.
_SOURCE_RANK = {"authored": 0, "osm": 1, "curated": 2}


def _diag(diagnostics: list[dict], feature: str, way, detail: str, owner: str = "V", point=None) -> None:
    row = {
        "feature": feature,
        "way_id": str(way) if way is not None else "",
        "owner": owner,
        "detail": detail,
    }
    if point is not None:
        row["x"] = f"{point[0]:.1f}"
        row["z"] = f"{point[1]:.1f}"
    diagnostics.append(row)


def _quantize_points(vertices: list[clip.Vertex]) -> list[clip.Vertex]:
    """1 mm-quantize and drop vertices that collapse onto their predecessor."""
    quantized: list[clip.Vertex] = []
    for vertex in vertices:
        candidate = clip.Vertex(
            x=contract.q3(vertex.x),
            z=contract.q3(vertex.z),
            node=vertex.node,
            station=vertex.station,
            elevation=vertex.elevation,
        )
        if quantized:
            previous = quantized[-1]
            if math.hypot(candidate.x - previous.x, candidate.z - previous.z) < MIN_POINT_GAP_M:
                continue
        quantized.append(candidate)
    return quantized


def _length(xyz: list[list[float]]) -> float:
    return sum(math.hypot(b[0] - a[0], b[2] - a[2]) for a, b in zip(xyz, xyz[1:]))


def _slice_length(xyz: list[list[float]], rect) -> float:
    """Length of the part of a section whose midpoint lies inside ``rect``."""
    x0, z0, x1, z1 = rect
    total = 0.0
    for a, b in zip(xyz, xyz[1:]):
        mx = (a[0] + b[0]) * 0.5
        mz = (a[2] + b[2]) * 0.5
        if x0 <= mx <= x1 and z0 <= mz <= z1:
            total += math.hypot(b[0] - a[0], b[2] - a[2])
    return total


def _sector(dx: float, dz: float) -> str:
    """Compass sector of an XZ heading, ``n`` = north (``-z``)."""
    bearing = math.degrees(math.atan2(dx, -dz)) % 360.0
    return ("n", "ne", "e", "se", "s", "sw", "w", "nw")[int(round(bearing / 45.0)) % 8]


def _arrives(section: dict, end: str) -> bool:
    if end == "end":
        return section["oneway"] in ("forward", "two_way")
    return section["oneway"] in ("backward", "two_way")


def _departs(section: dict, end: str) -> bool:
    if end == "end":
        return section["oneway"] in ("backward", "two_way")
    return section["oneway"] in ("forward", "two_way")


def _arrival_heading(section: dict, end: str) -> tuple[float, float]:
    xyz = section["xyz_m"]
    if end == "end":
        return xyz[-1][0] - xyz[-2][0], xyz[-1][2] - xyz[-2][2]
    return xyz[0][0] - xyz[1][0], xyz[0][2] - xyz[1][2]


def _ribbon(xyz: list[list[float]], width_m: float) -> list[list[float]]:
    """Swept-volume ring for one section, offset on both sides by half width."""
    half = max(width_m, 1.0) * 0.5
    left: list[list[float]] = []
    right: list[list[float]] = []
    for index, point in enumerate(xyz):
        previous = xyz[index - 1] if index > 0 else point
        following = xyz[index + 1] if index + 1 < len(xyz) else point
        tx = following[0] - previous[0]
        tz = following[2] - previous[2]
        length = math.hypot(tx, tz)
        if length < 1e-6:
            tx, tz, length = 1.0, 0.0, 1.0
        sx, sz = tz / length, -tx / length
        left.append([point[0] + sx * half, point[2] + sz * half])
        right.append([point[0] - sx * half, point[2] - sz * half])
    return left + list(reversed(right))


def _slug(text: str) -> str:
    slug = "".join(ch.lower() if ch.isalnum() else "-" for ch in text)
    return "-".join(part for part in slug.split("-") if part and part.isascii()) or ""


def _name_slug(entry: dict) -> str:
    for text in (entry.get("en"), entry.get("pinyin"), entry.get("zh")):
        slug = _slug(str(text or ""))
        if slug:
            return slug
    return "zh-" + format(_fnv1a64(entry["zh"].encode("utf-8")), "08x")


def _fnv1a64(data: bytes) -> int:
    value = 0xCBF29CE484222325
    for byte in data:
        value ^= byte
        value = (value * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return value


def build(
    snapshot,
    elevation: frame.Elevation,
    overrides: dict,
    aoi: dict,
    clipped_polygon: dict,
    halo_ways: set[int],
):
    """Run the bake; returns a ``Built`` bundle (document + report inputs)."""
    rect = tuple(clipped_polygon["polygon_xz"][0] + clipped_polygon["polygon_xz"][2])
    diagnostics: list[dict] = []

    profiles: dict[int, tagmod.WayProfile] = {}
    candidates = []
    for way in snapshot.elements:
        profile = tagmod.classify(way.tags, overrides["ways"].get(way.id))
        if profile is None:
            _diag(diagnostics, "class_not_traversable", way.id, f"highway={way.tags.get('highway')!r}")
            continue
        profiles[way.id] = profile
        candidates.append(way)

    # 1. Clip every candidate way to the coverage polygon (segments, not ends).
    runs_by_way: dict[int, list[list[clip.Vertex]]] = {}
    for way in candidates:
        stations = [0.0]
        station = 0.0
        for a, b in zip(way.points, way.points[1:]):
            station += math.hypot(b[0] - a[0], b[1] - a[1])
            stations.append(station)
        elevations = elevation.profile(way.points, profiles[way.id].bridge)
        runs = clip.clip_polyline(way.points, way.nodes, stations, elevations, rect)
        if not runs:
            if way.id in halo_ways:
                _diag(
                    diagnostics,
                    "halo_only_way",
                    way.id,
                    "inside the 50 m AOI halo but outside the baked coverage polygon",
                )
            continue
        runs_by_way[way.id] = runs

    # 2. Shared traversable nodes among the ways that reach the polygon.
    node_uses: dict[int, int] = {}
    for way in candidates:
        if way.id not in runs_by_way:
            continue
        for node in set(way.nodes):
            node_uses[node] = node_uses.get(node, 0) + 1
    shared_nodes = {node for node, uses in node_uses.items() if uses >= 2}

    # 3. Split at shared nodes, quantize, and assign stations.
    drafts: list[dict] = []
    clipped_ways = 0
    for way in candidates:
        runs = runs_by_way.get(way.id)
        if not runs:
            continue
        profile = profiles[way.id]
        pieces: list[list[clip.Vertex]] = []
        for run in runs:
            pieces.extend(clip.split_run(run, lambda node: node in shared_nodes))
        if not pieces:
            _diag(diagnostics, "geometry_collapsed", way.id, "no piece survived clipping")
            continue
        # The contract rejects a section entirely inside ±180 m of XZ (its
        # swapped-axis heuristic).  Never create such a piece: keep the way whole.
        guarded: list[list[clip.Vertex]] = []
        for piece in pieces:
            if clip.degree_like(piece) and guarded:
                _diag(
                    diagnostics,
                    "degree_guard_merge",
                    way.id,
                    "split refused: the piece would sit entirely inside ±180 m and read as degrees",
                    point=(piece[0].x, piece[0].z),
                )
                guarded[-1] = guarded[-1] + piece[1:]
            else:
                guarded.append(piece)
        if len(guarded) == 1 and clip.degree_like(guarded[0]):
            _diag(diagnostics, "degree_guard_drop", way.id, "the whole way sits inside ±180 m; omitted")
            continue

        previous: dict | None = None
        emitted = 0
        way_clipped = False
        for order, piece in enumerate(guarded):
            vertices = _quantize_points(piece)
            if len(vertices) < 2:
                _diag(diagnostics, "geometry_collapsed", way.id, "piece collapsed below two points")
                previous = None
                continue
            first, last = vertices[0], vertices[-1]
            if previous is not None and abs(previous["_end_station"] - first.station) <= 1e-6:
                station0 = contract.q3(previous["station0_m"] + _length(previous["xyz_m"]))
            else:
                station0 = contract.q3(first.station)
            xyz = [[v.x, contract.q3(frame.contract_y(v.elevation)), v.z] for v in vertices]
            draft = {
                "way": way,
                "profile": profile,
                "order": order,
                "xyz_m": xyz,
                "station0_m": station0,
                "start_node": first.node,
                "end_node": last.node,
                "start_clipped": first.node is None,
                "end_clipped": last.node is None,
                "_end_station": last.station,
            }
            drafts.append(draft)
            previous = draft
            emitted += 1
            way_clipped = way_clipped or draft["start_clipped"] or draft["end_clipped"]
        if emitted and way_clipped:
            clipped_ways += 1
        if way.closed and emitted > 1 and not way_clipped:
            # A ring must not name the node it closes on from both sides: the
            # closing port stays null so stations resume instead of restarting.
            drafts[-1]["ring_seam"] = True
            _diag(
                diagnostics,
                "closed_ring_seam",
                way.id,
                "closed way split at shared nodes; the closing port is null and geometry still meets",
                point=(drafts[-1]["xyz_m"][-1][0], drafts[-1]["xyz_m"][-1][2]),
            )

    # 4. Ports.  A node port is written only when a second section shares it.
    node_port_count: dict[int, int] = {}
    for draft in drafts:
        nodes = [draft["start_node"]]
        if not draft.get("ring_seam"):
            nodes.append(draft["end_node"])
        for node in nodes:
            if node is not None:
                node_port_count[node] = node_port_count.get(node, 0) + 1
    for draft in drafts:
        draft["from"] = (
            f"b:w{draft['way'].id}:{draft['order']}:s"
            if draft["start_clipped"]
            else (f"n:{draft['start_node']}" if node_port_count.get(draft["start_node"], 0) >= 2 else None)
        )
        draft["to"] = (
            f"b:w{draft['way'].id}:{draft['order']}:e"
            if draft["end_clipped"]
            else (
                None
                if draft.get("ring_seam")
                else (f"n:{draft['end_node']}" if node_port_count.get(draft["end_node"], 0) >= 2 else None)
            )
        )
        if draft["start_clipped"] or draft["end_clipped"]:
            _diag(
                diagnostics,
                "clipped_at_coverage",
                draft["way"].id,
                "the way continues outside the coverage polygon",
                point=(draft["xyz_m"][0][0], draft["xyz_m"][0][2]),
            )

    # A null node port is either a true interior dangle or a place where two
    # ways touch but share no node.  The plan treats those differently, so the
    # CSV does too: an unshared coincidence is not a junction and not a turn.
    ends_at: dict[tuple[float, float], list[tuple[dict, str]]] = {}
    for draft in drafts:
        for end in ("from", "to"):
            point = draft["xyz_m"][0] if end == "from" else draft["xyz_m"][-1]
            ends_at.setdefault((round(point[0], 1), round(point[2], 1)), []).append((draft, end))
    for draft in drafts:
        for end, node in (("from", draft["start_node"]), ("to", draft["end_node"])):
            if draft[end] is not None or draft.get("ring_seam") or node is None:
                continue
            point = draft["xyz_m"][0] if end == "from" else draft["xyz_m"][-1]
            others = [other for other, _ in ends_at[(round(point[0], 1), round(point[2], 1))] if other is not draft]
            if others:
                _diag(
                    diagnostics,
                    "port_unshared_coincident",
                    draft["way"].id,
                    f"node {node} ends at the same point as {others[0]['way'].id} but the ways share no node; "
                    "not a junction, not a turn",
                    point=(point[0], point[2]),
                )
            else:
                _diag(
                    diagnostics,
                    "dangle",
                    draft["way"].id,
                    f"node {node} is a true interior dangle "
                    f"({draft['profile'].highway}, layer {draft['profile'].layer})",
                    point=(point[0], point[2]),
                )

    # 5. Name table, before sections reference it.
    entries: dict[str, dict] = {}
    way_name_key: dict[int, str | None] = {}
    for draft in drafts:
        way = draft["way"]
        override = overrides["ways"].get(way.id) or {}
        zh = override.get("name_zh") or way.name_zh
        if not zh:
            _diag(
                diagnostics,
                "way_without_name",
                way.id,
                f"highway={way.tags.get('highway')} has no local spelling; section stays unnamed",
            )
            way_name_key[way.id] = None
            continue
        curated = overrides["names"].get(zh)
        en = (curated or {}).get("en") or override.get("name_en") or way.name_en or way.pinyin
        if curated and (curated or {}).get("en"):
            source = "curated"
        elif override.get("name_zh"):
            source = "authored"
        else:
            source = "osm"
        key = f"{zh}|{en or ''}"
        if key not in entries:
            entries[key] = {
                "id": "",
                "zh": zh,
                "en": en,
                "source": source,
                "kind": "street",
                "pinyin": way.pinyin,
            }
        elif _SOURCE_RANK[source] > _SOURCE_RANK[entries[key]["source"]]:
            # The strongest provenance wins, so the result does not depend on
            # which of a street's ways the snapshot happens to list first.
            entries[key]["source"] = source
        way_name_key[way.id] = key
        if override.get("name_zh"):
            _diag(
                diagnostics,
                "name_override_applied",
                way.id,
                f"OSM carries no local spelling; {zh} comes from a reviewed override "
                f"(see overrides/names.json)",
            )
        if override.get("width_m") is not None:
            _diag(
                diagnostics,
                "width_override_applied",
                way.id,
                f"width {override['width_m']} m from a reviewed override "
                f"({zh}); class default would be {tagmod.CLASS_TABLE[profile.highway]['width_m']} m",
            )

    used_slugs: dict[str, int] = {}
    for key, entry in sorted(entries.items(), key=lambda item: item[1]["zh"]):
        base = _name_slug(entry)
        count = used_slugs.get(base, 0) + 1
        used_slugs[base] = count
        entry["id"] = f"n:{base}" if count == 1 else f"n:{base}-{count}"
    names = [
        {"id": entry["id"], "zh": entry["zh"], "en": entry["en"], "source": entry["source"], "kind": "street"}
        for _, entry in sorted(entries.items(), key=lambda item: item[1]["id"])
    ]

    # 6. Sections.
    sections: list[dict] = []
    highway_by_section: dict[str, str] = {}
    sections_by_way: dict[int, list[str]] = {}
    width_basis = {"tagged": 0, "class_default": 0, "authored": 0}
    for draft in drafts:
        way = draft["way"]
        profile: tagmod.WayProfile = draft["profile"]
        key = way_name_key.get(way.id)
        section = {
            "id": f"s:w{way.id}:{draft['order']}",
            "parent": f"w{way.id}",
            "from": draft["from"],
            "to": draft["to"],
            "surface_id": f"{profile.deck_prefix}:w{way.id}",
            "layer": profile.layer,
            "access": list(profile.access),
            "xyz_m": draft["xyz_m"],
            "station0_m": draft["station0_m"],
            "width_m": None if profile.width_m is None else contract.q3(profile.width_m),
            "width_source": profile.width_source,
            "material": profile.material,
            "forward_lanes": profile.forward_lanes,
            "backward_lanes": profile.backward_lanes,
            "oneway": profile.oneway,
            "name_id": entries[key]["id"] if key else None,
            "clipped": bool(draft["start_clipped"] or draft["end_clipped"]),
        }
        sections.append(section)
        highway_by_section[section["id"]] = profile.highway
        sections_by_way.setdefault(way.id, []).append(section["id"])
        width_basis[profile.width_source] = width_basis.get(profile.width_source, 0) + 1

    # 7. Junctions, name runs, swept volumes.
    junctions = _build_junctions(sections)
    name_runs = _build_runs(sections, entries, highway_by_section)
    envelopes = _build_envelopes(sections)
    crossings = _build_crossings(snapshot, sections, clipped_polygon["polygon_xz"])
    data_gaps = _crossing_data_gaps(snapshot, crossings)
    if crossings:
        _diag(
            diagnostics,
            "crossing_nodes",
            None,
            f"{len(crossings)} tagged crossing nodes inside the AOI become zebra, stop lines "
            "and arrows",
        )
    else:
        for gap in data_gaps:
            _diag(diagnostics, "crossing_data_gap", None, gap["detail"])

    document = {
        "schema": contract.SCHEMA_VERSION,
        "doc": "cq_streets_v012",
        "frame": contract.FRAME,
        "source_manifest": "",  # filled in by manifest.py
        "note": (
            "Generated by tools/cq_streets bake from the committed Overpass snapshot. "
            "Coordinates are metres in cq_slice_xz_m, y is metres above sea level, so the "
            "runtime subtracts the 168 m river datum. Street data (c) OpenStreetMap "
            "contributors, ODbL. Rebuild and licence: "
            "map_sources/chongqing/streets_v012/manifest.json."
        ),
        "coverage": {
            "polygon_xz": [list(point) for point in clipped_polygon["polygon_xz"]],
            "crossing_ways": sorted({f"w{way_id}" for way_id in sections_by_way}),
        },
        "names": names,
        "sections": sections,
        "junctions": junctions,
        "frontages": [],
        "name_runs": name_runs,
        "envelopes": envelopes,
        "crossings": crossings,
        "data_gaps": data_gaps,
    }

    counts = _counts(snapshot, candidates, sections, junctions, name_runs, names, envelopes, clipped_ways)
    counts["shared_traversable_nodes"] = len(shared_nodes)
    counts["stacked_crossing_pairs"] = _stacked_crossings(sections)
    counts["node_elements"] = len(snapshot.nodes)
    counts["crossing_nodes_in_snapshot"] = len(snapshot.crossing_nodes)
    counts["crossings_in_aoi"] = len(crossings)
    counts["crossing_data_gaps"] = len(data_gaps)
    coverage = _coverage(sections, profiles)
    return {
        "document": document,
        "diagnostics": diagnostics,
        "counts": counts,
        "width_basis": width_basis,
        "coverage": coverage,
        "sections_by_way": sections_by_way,
    }


def _build_crossings(snapshot, sections: list[dict], polygon: list) -> list[dict]:
    """Tagged OSM crossing nodes inside the AOI, snapped onto their way.

    The Overpass answer this release bakes from carries **ways only**, so this
    returns an empty list today; the reader still exists because a later snapshot
    with node elements is the only honest way to win a zebra.  Nothing here
    infers a crossing from a junction or from a gap in lane paint.
    """
    if not snapshot.crossing_nodes:
        return []
    ways_by_node: dict[int, list] = {}
    for way in snapshot.elements:
        for node_id in way.nodes:
            ways_by_node.setdefault(node_id, []).append(way)
    crossings: list[dict] = []
    for node in snapshot.crossing_nodes:
        if not contract.ring_contains(polygon, (node.x, node.z)):
            continue
        best = None
        for way in ways_by_node.get(node.id, []):
            for section in sections:
                if section["parent"] != f"w{way.id}":
                    continue
                xyz = section["xyz_m"]
                station = section["station0_m"]
                for index in range(len(xyz) - 1):
                    a, b = xyz[index], xyz[index + 1]
                    dx, dz = b[0] - a[0], b[2] - a[2]
                    length_sq = dx * dx + dz * dz
                    if length_sq <= 1e-9:
                        continue
                    t = max(
                        0.0,
                        min(1.0, ((node.x - a[0]) * dx + (node.z - a[2]) * dz) / length_sq),
                    )
                    px, pz = a[0] + dx * t, a[2] + dz * t
                    distance = ((node.x - px) ** 2 + (node.z - pz) ** 2) ** 0.5
                    segment = (b[0] - a[0]) ** 2 + (b[2] - a[2]) ** 2
                    station_end = station + segment**0.5
                    if best is None or distance < best[0]:
                        best = (
                            distance,
                            section["id"],
                            station + (station_end - station) * t,
                            way.id,
                        )
                    station = station_end
        if best is None or best[0] > 8.0:
            continue
        crossings.append(
            {
                "node_id": f"n{node.id}",
                "x_m": node.x,
                "z_m": node.z,
                "section_id": best[1],
                "station_m": best[2],
                "kind": node.crossing_kind,
                "way_id": f"w{best[3]}",
            }
        )
    crossings.sort(key=lambda crossing: (crossing["section_id"], crossing["station_m"]))
    return crossings


def _crossing_data_gaps(snapshot, crossings: list[dict]) -> list[dict]:
    """Why the document carries no crossing, recorded instead of guessed."""
    if crossings:
        return []
    if not snapshot.nodes:
        return [
            {
                "id": "osm_crossing_nodes",
                "status": "absent",
                "detail": (
                    f"the committed Overpass answer carries {len(snapshot.elements)} way elements "
                    "and no node elements, so tagged crossing nodes cannot be located inside the "
                    "AOI; the bake emits no zebra, stop line or arrow rather than invent one"
                ),
            }
        ]
    if not snapshot.crossing_nodes:
        return [
            {
                "id": "osm_crossing_nodes",
                "status": "untagged",
                "detail": (
                    f"the snapshot has {len(snapshot.nodes)} node elements but none carries a "
                    "crossing tag, so no crossing is emitted"
                ),
            }
        ]
    return [
        {
            "id": "osm_crossing_nodes",
            "status": "outside_aoi",
            "detail": (
                f"{len(snapshot.crossing_nodes)} tagged crossing nodes exist in the snapshot but "
                "none falls inside the coverage polygon"
            ),
        }
    ]


def _build_junctions(sections: list[dict]) -> list[dict]:
    ends: dict[str, list[tuple[dict, str]]] = {}
    for section in sections:
        for end, port in (("start", section["from"]), ("end", section["to"])):
            if port and not str(port).startswith(contract.BOUNDARY_PORT_PREFIX):
                ends.setdefault(str(port), []).append((section, end))
    junctions: list[dict] = []
    for port in sorted(ends):
        approaches = sorted(ends[port], key=lambda pair: pair[0]["id"] + pair[1])
        if len(approaches) < 3:
            continue
        layers = {section["layer"] for section, _ in approaches}
        if len(layers) != 1:
            continue
        if sum(1 for section, _ in approaches if "drive" in section["access"]) < 2:
            continue
        layer = layers.pop()
        node = port.split(":", 1)[1]
        point = approaches[0][0]["xyz_m"][0] if approaches[0][1] == "start" else approaches[0][0]["xyz_m"][-1]
        half = max(((section["width_m"] or 4.0) * 0.5 for section, _ in approaches), default=3.0)
        radius = max(3.0, half + 1.0)
        footprint = [
            [
                contract.q3(point[0] + radius * math.cos(index * math.pi / 6.0)),
                contract.q3(point[2] + radius * math.sin(index * math.pi / 6.0)),
            ]
            for index in range(12)
        ]
        records = []
        indexed = []
        for section, end in approaches:
            dx, dz = _arrival_heading(section, end)
            record = {
                "id": f"a:{section['id']}:{end}",
                "section_id": section["id"],
                "end": end,
                "movement_group": f"travel:{_sector(dx, dz)}",
                "stop_station_m": None,
            }
            records.append(record)
            indexed.append((record, section, end))
        turns = []
        for from_record, from_section, from_end in indexed:
            if "drive" not in from_section["access"] or not _arrives(from_section, from_end):
                continue
            for to_record, to_section, to_end in indexed:
                if to_record["id"] == from_record["id"] or "drive" not in to_section["access"]:
                    continue
                if _departs(to_section, to_end):
                    turns.append({"from": from_record["id"], "to": to_record["id"]})
        junctions.append(
            {
                "id": f"j:{port}",
                "surface_id": f"junction:{node}",
                "layer": layer,
                "approaches": records,
                "allowed_turns": sorted(turns, key=lambda turn: (turn["from"], turn["to"])),
                "footprint_xz": footprint,
            }
        )
    return junctions


def _build_runs(sections: list[dict], entries: dict, highway_by_section: dict[str, str]) -> list[dict]:
    groups: dict[tuple[str, int], list[dict]] = {}
    for section in sections:
        if section["name_id"]:
            groups.setdefault((section["name_id"], section["layer"]), []).append(section)
    runs: list[dict] = []
    for (name_id, layer), group in sorted(groups.items()):
        parent = {section["id"]: section["id"] for section in group}

        def find(item: str) -> str:
            while parent[item] != item:
                parent[item] = parent[parent[item]]
                item = parent[item]
            return item

        by_port: dict[str, list[str]] = {}
        for section in group:
            for port in (section["from"], section["to"]):
                if port and not str(port).startswith(contract.BOUNDARY_PORT_PREFIX):
                    by_port.setdefault(str(port), []).append(section["id"])
        for ids in by_port.values():
            for other in ids[1:]:
                a, b = find(ids[0]), find(other)
                if a != b:
                    parent[b] = a
        clusters: dict[str, list[dict]] = {}
        for section in group:
            clusters.setdefault(find(section["id"]), []).append(section)
        for cluster in clusters.values():
            xs = [point[0] for section in cluster for point in section["xyz_m"]]
            zs = [point[2] for section in cluster for point in section["xyz_m"]]
            ranks = [tagmod.PRIORITY_BY_HIGHWAY.get(highway_by_section[section["id"]], "local") for section in cluster]
            priority = "arterial" if "arterial" in ranks else ("collector" if "collector" in ranks else "local")
            runs.append(
                {
                    "name_id": name_id,
                    "section_ids": [section["id"] for section in cluster],
                    "bounds_xz": [[min(xs), min(zs)], [max(xs), max(zs)]],
                    "levels": [layer],
                    "priority": priority,
                }
            )
    return runs


def _build_envelopes(sections: list[dict]) -> list[dict]:
    envelopes: list[dict] = []
    for section in sections:
        ring = _ribbon(section["xyz_m"], section["width_m"] or 3.0)
        if abs(contract.polygon_area(ring)) < 0.06:
            continue
        ys = [point[1] for point in section["xyz_m"]]
        purpose = "walkway" if "drive" not in section["access"] else "road"
        envelopes.append(
            {
                "surface_id": f"{purpose}:{section['id']}",
                "polygon_xz": ring,
                "y_min_m": min(ys) - 0.2,
                "y_max_m": max(ys) + 0.2,
                "purpose": purpose,
            }
        )
    return envelopes


def _stacked_crossings(sections: list[dict]) -> int:
    """Count section pairs that cross in XZ on different decks without a junction."""
    boxes = []
    for section in sections:
        xs = [point[0] for point in section["xyz_m"]]
        zs = [point[2] for point in section["xyz_m"]]
        boxes.append((section["parent"], section["layer"], section, (min(xs), min(zs), max(xs), max(zs))))

    def crosses(a: dict, b: dict) -> bool:
        def segments(section):
            return [
                ((p[0], p[2]), (q[0], q[2])) for p, q in zip(section["xyz_m"], section["xyz_m"][1:])
            ]

        def cross(p, q, r):
            return (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])

        for p, q in segments(a):
            for r, s in segments(b):
                if cross(r, s, p) * cross(r, s, q) < 0 and cross(p, q, r) * cross(p, q, s) < 0:
                    return True
        return False

    total = 0
    for index in range(len(boxes)):
        parent_a, layer_a, a, box_a = boxes[index]
        for other in range(index + 1, len(boxes)):
            parent_b, layer_b, b, box_b = boxes[other]
            if parent_a == parent_b or layer_a == layer_b:
                continue
            if box_a[0] > box_b[2] or box_b[0] > box_a[2] or box_a[1] > box_b[3] or box_b[1] > box_a[3]:
                continue
            if crosses(a, b):
                total += 1
    return total


def _counts(snapshot, candidates, sections, junctions, runs, names, envelopes, clipped_ways) -> dict:
    by_class: dict[str, int] = {}
    by_layer: dict[str, int] = {}
    by_material: dict[str, int] = {}
    for section in sections:
        by_layer[str(section["layer"])] = by_layer.get(str(section["layer"]), 0) + 1
        by_material[section["material"]] = by_material.get(section["material"], 0) + 1
    for way in candidates:
        highway = str(way.tags.get("highway"))
        by_class[highway] = by_class.get(highway, 0) + 1
    return {
        "source_ways": len(snapshot.elements),
        "candidate_ways": len(candidates),
        "ways_in_coverage": len({section["parent"] for section in sections}),
        "clipped_ways": clipped_ways,
        "sections": len(sections),
        "clipped_sections": sum(1 for section in sections if section["clipped"]),
        "walk_only_sections": sum(1 for section in sections if "drive" not in section["access"]),
        "drive_sections": sum(1 for section in sections if "drive" in section["access"]),
        "directed_edges": sum(2 if section["oneway"] == "two_way" else 1 for section in sections),
        "unnamed_sections": sum(1 for section in sections if not section["name_id"]),
        "boundary_ports": sum(
            1
            for section in sections
            for port in (section["from"], section["to"])
            if port and str(port).startswith(contract.BOUNDARY_PORT_PREFIX)
        ),
        "names": len(names),
        "named_runs": len(runs),
        "junctions": len(junctions),
        "junction_approaches": sum(len(junction["approaches"]) for junction in junctions),
        "junction_turns": sum(len(junction["allowed_turns"]) for junction in junctions),
        "envelopes": len(envelopes),
        "ways_by_class": dict(sorted(by_class.items())),
        "sections_by_layer": dict(sorted(by_layer.items(), key=lambda item: int(item[0]))),
        "sections_by_material": dict(sorted(by_material.items())),
    }


def _coverage(sections: list[dict], profiles: dict[int, tagmod.WayProfile]) -> dict:
    """Shipped-slice versus walled-frame inventory, metres of centreline."""
    by_class_frame: dict[str, float] = {}
    by_class_slice: dict[str, float] = {}
    named_frame = 0.0
    named_slice = 0.0
    for section in sections:
        highway = profiles[int(section["parent"][1:])].highway
        length = _length(section["xyz_m"])
        in_slice = _slice_length(section["xyz_m"], SLICE_RECT)
        by_class_frame[highway] = by_class_frame.get(highway, 0.0) + length
        by_class_slice[highway] = by_class_slice.get(highway, 0.0) + in_slice
        if section["name_id"]:
            named_frame += length
            named_slice += in_slice
    total_frame = sum(by_class_frame.values())
    total_slice = sum(by_class_slice.values())
    return {
        "frame": "cq_slice_xz_m",
        "shipped_slice_rect_xz": list(SLICE_RECT),
        "length_m_frame": round(total_frame, 1),
        "length_m_shipped_slice": round(total_slice, 1),
        "named_length_m_frame": round(named_frame, 1),
        "named_length_m_shipped_slice": round(named_slice, 1),
        "share_of_frame_in_shipped_slice": round(total_slice / total_frame, 4) if total_frame else 0.0,
        "by_class_frame_m": {key: round(value, 1) for key, value in sorted(by_class_frame.items())},
        "by_class_shipped_slice_m": {
            key: round(by_class_slice.get(key, 0.0), 1) for key in sorted(by_class_frame)
        },
    }
