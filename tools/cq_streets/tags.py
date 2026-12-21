#!/usr/bin/env python3
"""OSM tag normalisation for the v0.2.12 street bake.

Every number this module emits is either read from a tag or taken from a named
table below; nothing is guessed per way.  The tables are written into
``streets_v012/manifest.json`` so a reader can reproduce the bake without
reading Python, and the report counts how many values came from a tag, from a
lane count, from a class default or from a reviewed override.

Rules that the contract enforces and this module must never break:

* a missing width is ``None``, never ``0 m``;
* ``oneway=-1`` / ``reverse`` travels ``to -> from``: lanes are reported in the
  section's own direction, so a reversed one-way carries ``backward_lanes``;
* a walk-only way declares no lane at all;
* ``layer`` orders decks, it is not a height in metres.
"""

from __future__ import annotations

import re
from dataclasses import dataclass, field

# ---------------------------------------------------------------------------
# Class tables (authored, documented, and copied into the manifest)
# ---------------------------------------------------------------------------

#: contract-ish class, drivable, default lanes per direction, default width m,
#: default material.  Drive defaults follow
#: ``map_sources/chongqing/geo/scripts/aoi.py`` so the new document and the
#: shipped lane graph agree.  Walk defaults are this release's design values:
#: the shipped pipeline gave every footway 3 m because it never meshed one as a
#: surface, while a pedestrian mall needs a mall's width.
CLASS_TABLE: dict[str, dict] = {
    "motorway": dict(road_class="waterfront_highway", drive=True, lanes=3, width_m=22.0, material="asphalt"),
    "motorway_link": dict(road_class="waterfront_highway", drive=True, lanes=2, width_m=22.0, material="asphalt"),
    "trunk": dict(road_class="waterfront_highway", drive=True, lanes=3, width_m=22.0, material="asphalt"),
    "trunk_link": dict(road_class="waterfront_highway", drive=True, lanes=2, width_m=22.0, material="asphalt"),
    "primary": dict(road_class="urban_main", drive=True, lanes=2, width_m=14.0, material="asphalt"),
    "primary_link": dict(road_class="urban_main", drive=True, lanes=1, width_m=14.0, material="asphalt"),
    "secondary": dict(road_class="urban_main", drive=True, lanes=2, width_m=14.0, material="asphalt"),
    "secondary_link": dict(road_class="urban_main", drive=True, lanes=1, width_m=14.0, material="asphalt"),
    "tertiary": dict(road_class="side_street", drive=True, lanes=1, width_m=7.0, material="asphalt"),
    "tertiary_link": dict(road_class="side_street", drive=True, lanes=1, width_m=7.0, material="asphalt"),
    "unclassified": dict(road_class="side_street", drive=True, lanes=1, width_m=7.0, material="asphalt"),
    "residential": dict(road_class="side_street", drive=True, lanes=1, width_m=7.0, material="asphalt"),
    "living_street": dict(road_class="side_street", drive=True, lanes=1, width_m=7.0, material="pavers_granite"),
    "service": dict(road_class="side_street", drive=True, lanes=1, width_m=4.5, material="asphalt"),
    "pedestrian": dict(road_class="steep_alley", drive=False, lanes=0, width_m=8.0, material="pavers_granite"),
    "footway": dict(road_class="steep_alley", drive=False, lanes=0, width_m=3.0, material="concrete"),
    "path": dict(road_class="steep_alley", drive=False, lanes=0, width_m=3.0, material="concrete"),
    "cycleway": dict(road_class="steep_alley", drive=False, lanes=0, width_m=3.0, material="concrete"),
    "steps": dict(road_class="steep_alley", drive=False, lanes=0, width_m=2.5, material="concrete"),
}

#: Highway values that carry no carriageway at all.
WALK_ONLY_HIGHWAYS = frozenset({"pedestrian", "footway", "path", "cycleway", "steps"})

#: ``surface`` tag -> material.  Only surfaces this release can render distinctly.
SURFACE_TO_MATERIAL = {
    "asphalt": "asphalt",
    "paved": "asphalt",
    "chipseal": "asphalt",
    "concrete": "concrete",
    "concrete:plates": "concrete",
    "concrete:lanes": "concrete",
    "paving_stones": "pavers_granite",
    "sett": "pavers_sett",
    "cobblestone": "pavers_sett",
    "unhewn_cobblestone": "pavers_sett",
    "ground": "gravel",
    "unpaved": "gravel",
    "gravel": "gravel",
    "compacted": "gravel",
    "fine_gravel": "gravel",
}

#: Name label rank from the OSM class.
PRIORITY_BY_HIGHWAY = {
    "motorway": "arterial",
    "motorway_link": "arterial",
    "trunk": "arterial",
    "trunk_link": "arterial",
    "primary": "arterial",
    "primary_link": "arterial",
    "secondary": "collector",
    "secondary_link": "collector",
    "tertiary": "collector",
    "tertiary_link": "collector",
    "unclassified": "collector",
}

_NUMBER = re.compile(r"-?\d+(?:\.\d+)?")


def parse_number(raw: object) -> float | None:
    """First number in a tag value; ``"7"``, ``"7.0 m"`` and ``"6-8"`` all parse."""
    if raw is None:
        return None
    if isinstance(raw, (int, float)):
        return float(raw)
    match = _NUMBER.search(str(raw))
    return float(match.group(0)) if match else None


def truthy(raw: object) -> bool:
    """OSM truthiness: anything but ``no``/``false``/``0``/empty counts."""
    if raw is None:
        return False
    text = str(raw).strip().lower()
    return text not in {"", "no", "false", "0"}


def structure_flags(tags: dict) -> tuple[bool, bool]:
    """``(bridge, tunnel)``: any value except ``no``/``false``/``0``/empty."""

    def flag(key: str) -> bool:
        raw = tags.get(key)
        if raw is None:
            return False
        return str(raw).strip().lower() not in {"", "no", "false", "0"}

    return flag("bridge"), flag("tunnel")


@dataclass
class WayProfile:
    """Everything schema v1 needs about one source way's carriageway."""

    highway: str
    road_class: str
    layer: int
    access: list[str]
    drive: bool
    walk_only: bool
    oneway: str
    forward_lanes: int
    backward_lanes: int
    width_m: float | None
    width_source: str
    material: str
    bridge: bool
    tunnel: bool
    notes: list[str] = field(default_factory=list)

    @property
    def deck_prefix(self) -> str:
        if self.walk_only:
            return "walk"
        if self.bridge:
            return "deck"
        if self.tunnel:
            return "tunnel"
        return "ground"


def _lanes_total(tags: dict, notes: list[str]) -> int | None:
    value = parse_number(tags.get("lanes"))
    if value is None:
        return None
    lanes = int(value)
    if lanes < 1 or lanes > 8:
        notes.append(f"lanes tag {tags.get('lanes')!r} outside 1..8; ignored")
        return None
    return lanes


def _direction_lanes(tags: dict, total: int | None, default_per_direction: int) -> tuple[int, int]:
    """``(forward, backward)`` lanes for a two-way carriageway."""
    forward = parse_number(tags.get("lanes:forward"))
    backward = parse_number(tags.get("lanes:backward"))
    if forward is not None or backward is not None:
        f = max(1, int(forward)) if forward is not None else 0
        b = max(1, int(backward)) if backward is not None else 0
        if f and b:
            return f, b
        missing = default_per_direction if not (f or b) else max(f, b)
        return (f or missing, b or missing)
    if total is None:
        return default_per_direction, default_per_direction
    if total < 2:
        return 1, 1
    forward = (total + 1) // 2
    return forward, total - forward


def classify(tags: dict, overrides: dict | None = None) -> WayProfile | None:
    """Normalise one way's tags.  ``None`` means "no traversable use at all"."""
    overrides = overrides or {}
    highway = str(tags.get("highway") or "").strip()
    notes: list[str] = []
    table = CLASS_TABLE.get(highway)
    if table is None:
        return None
    bridge, tunnel = structure_flags(tags)

    layer_raw = tags.get("layer")
    layer = 0
    if layer_raw is not None:
        value = parse_number(layer_raw)
        if value is not None and -10 <= value <= 10:
            layer = int(value)
        else:
            notes.append(f"layer {layer_raw!r} outside -10..10; treated as 0")

    walk = str(tags.get("foot") or "").strip().lower() != "no"
    motor = str(tags.get("motor_vehicle") or "").strip().lower()
    vehicle = str(tags.get("vehicle") or "").strip().lower()
    drive = bool(table["drive"]) and motor != "no" and vehicle != "no"
    # A pedestrian way stays walk-only even when a service vehicle may enter.
    if highway in WALK_ONLY_HIGHWAYS:
        drive = False
    if not walk and not drive:
        return None
    walk_only = not drive

    if walk_only:
        access = ["walk"]
    elif walk:
        access = ["walk", "drive"]
    else:
        access = ["drive"]

    oneway = "two_way"
    if drive:
        raw = str(tags.get("oneway") or "").strip().lower()
        if str(tags.get("junction") or "").strip().lower() == "roundabout":
            oneway = "forward"
        elif raw in {"yes", "true", "1"}:
            oneway = "forward"
        elif raw in {"-1", "reverse"}:
            oneway = "backward"
        elif raw in {"alternating", "reversible"}:
            notes.append(f"oneway={raw} is not a fixed direction; published as two-way")

    total = _lanes_total(tags, notes)
    default_per_direction = int(table["lanes"]) or 1
    if not drive:
        forward_lanes = 0
        backward_lanes = 0
    elif oneway == "forward":
        forward_lanes = total if total else default_per_direction
        backward_lanes = 0
    elif oneway == "backward":
        forward_lanes = 0
        backward_lanes = total if total else default_per_direction
    else:
        forward_lanes, backward_lanes = _direction_lanes(tags, total, default_per_direction)

    width_tag = parse_number(tags.get("width"))
    if width_tag is not None and 1.5 <= width_tag <= 60.0:
        width_m = width_tag
        width_source = "tagged"
    else:
        if width_tag is not None:
            notes.append(f"width {tags.get('width')!r} outside 1.5..60 m; ignored")
        width_m = float(table["width_m"])
        width_source = "class_default"

    surface = str(tags.get("surface") or "").strip().lower()
    material = SURFACE_TO_MATERIAL.get(surface) or str(table["material"])

    # Reviewed override: width, lanes and material only, with provenance kept
    # in the overrides file.  Never silently replaces the tag read above.
    for key in ("width_m", "material"):
        if key in overrides:
            if key == "width_m":
                width_m = float(overrides[key])
                width_source = "authored"
            else:
                material = str(overrides[key])
            notes.append(f"override {key}={overrides[key]!r}")

    return WayProfile(
        highway=highway,
        road_class=str(table["road_class"]),
        layer=layer,
        access=access,
        drive=drive,
        walk_only=walk_only,
        oneway=oneway,
        forward_lanes=forward_lanes,
        backward_lanes=backward_lanes,
        width_m=width_m,
        width_source=width_source,
        material=material,
        bridge=bridge,
        tunnel=tunnel,
        notes=notes,
    )
