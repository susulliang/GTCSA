#!/usr/bin/env python3
"""Strict reader for the committed Overpass street snapshot.

The bake reads **one** file: ``map_sources/chongqing/old_city/raw/osm_street_network.json``
(604 ways, ``osm3s.timestamp_osm_base`` 2026-12-20T12:57:06Z).  This module
refuses to guess: a way whose ``nodes`` and ``geometry`` arrays disagree in
length is a corrupt snapshot, not something to repair by nearest rendered line.
"""

from __future__ import annotations

import json
from dataclasses import dataclass, field
from pathlib import Path

from . import frame

ROOT = Path(__file__).resolve().parents[2]
RAW_STREETS = ROOT / "map_sources" / "chongqing" / "old_city" / "raw" / "osm_street_network.json"


@dataclass
class Way:
    """One OSM way, projected once into the slice frame."""

    id: int
    nodes: list[int]
    tags: dict
    points: list[tuple[float, float]] = field(default_factory=list)
    lonlat: list[tuple[float, float]] = field(default_factory=list)

    @property
    def name_zh(self) -> str | None:
        """Local spelling: ``name:zh`` if present, else ``name`` when it is CJK."""
        zh = self.tags.get("name:zh")
        if zh and str(zh).strip():
            return str(zh).strip()
        name = str(self.tags.get("name") or "").strip()
        if name and _has_cjk(name):
            return name
        return None

    @property
    def name_en(self) -> str | None:
        en = str(self.tags.get("name:en") or "").strip()
        return en or None

    @property
    def pinyin(self) -> str | None:
        value = str(self.tags.get("name:zh-Latn-pinyin") or "").strip()
        return value or None

    @property
    def closed(self) -> bool:
        """A ring: same node twice, or two node ids at the same place."""
        if len(self.points) < 3:
            return False
        if self.nodes[0] == self.nodes[-1]:
            return True
        first, last = self.points[0], self.points[-1]
        return ((last[0] - first[0]) ** 2 + (last[1] - first[1]) ** 2) ** 0.5 < 0.05

    def length_m(self) -> float:
        return sum(
            ((b[0] - a[0]) ** 2 + (b[1] - a[1]) ** 2) ** 0.5
            for a, b in zip(self.points, self.points[1:])
        )


@dataclass
class Node:
    """One OSM node, projected once into the slice frame."""

    id: int
    tags: dict
    lon: float
    lat: float
    x: float
    z: float

    @property
    def is_crossing(self) -> bool:
        """Pedestrian crossing node: a tagged crossing, not a kerb ramp."""
        if str(self.tags.get("highway") or "") == "crossing":
            return True
        if str(self.tags.get("footway") or "") == "crossing":
            return True
        return "crossing" in self.tags and str(self.tags.get("crossing") or "") not in {
            "no",
            "none",
        }

    @property
    def crossing_kind(self) -> str:
        """``zebra`` / ``traffic_signals`` / ``unmarked`` from the node tags."""
        crossing = str(self.tags.get("crossing") or "").strip()
        if crossing and crossing not in {"yes", "no", "none"}:
            return crossing
        return "unmarked"


def _has_cjk(text: str) -> bool:
    return any(0x2E80 <= ord(ch) <= 0x9FFF for ch in text)


@dataclass
class Snapshot:
    """The parsed street snapshot plus the metadata a manifest has to record."""

    path: Path
    elements: list[Way]
    timestamp: str
    generator: str
    copyright: str
    #: Node elements in the answer.  The committed snapshot has none, which is
    #: why the bake records a crossing data gap instead of inventing geometry.
    nodes: list[Node] = field(default_factory=list)
    rejected_nodes: int = 0

    @property
    def crossing_nodes(self) -> list[Node]:
        return [node for node in self.nodes if node.is_crossing]

    def node_uses(self) -> dict[int, int]:
        """How many ways reference each node (traversability is decided later)."""
        uses: dict[int, int] = {}
        for way in self.elements:
            for node in set(way.nodes):
                uses[node] = uses.get(node, 0) + 1
        return uses


def load_snapshot(path: Path | None = None) -> Snapshot:
    """Parse and structurally validate the committed Overpass answer."""
    path = Path(path or RAW_STREETS)
    document = json.loads(path.read_text(encoding="utf-8"))
    elements = document.get("elements")
    if not isinstance(elements, list) or not elements:
        raise ValueError(f"{path}: no `elements` array")
    ways: list[Way] = []
    nodes: list[Node] = []
    for element in elements:
        kind = element.get("type")
        if kind == "node":
            nodes.append(
                Node(
                    id=int(element["id"]),
                    tags=element.get("tags") or {},
                    lon=float(element["lon"]),
                    lat=float(element["lat"]),
                    x=frame.project(float(element["lon"]), float(element["lat"]))[0],
                    z=frame.project(float(element["lon"]), float(element["lat"]))[1],
                )
            )
            continue
        if kind != "way":
            raise ValueError(f"{path}: element {element.get('id')} is not a way")
        node_ids = element.get("nodes") or []
        geometry = element.get("geometry") or []
        if len(node_ids) != len(geometry):
            raise ValueError(
                f"{path}: way {element.get('id')} has {len(node_ids)} nodes but "
                f"{len(geometry)} geometry points; the snapshot is incomplete"
            )
        if len(node_ids) < 2:
            raise ValueError(f"{path}: way {element.get('id')} has fewer than two nodes")
        tags = element.get("tags") or {}
        lonlat = [(float(point["lon"]), float(point["lat"])) for point in geometry]
        points = [frame.project(lon, lat) for lon, lat in lonlat]
        ways.append(
            Way(
                id=int(element["id"]),
                nodes=[int(node) for node in node_ids],
                tags=tags,
                points=points,
                lonlat=lonlat,
            )
        )
    osm3s = document.get("osm3s") or {}
    return Snapshot(
        path=path,
        elements=ways,
        timestamp=str(osm3s.get("timestamp_osm_base") or ""),
        generator=str(document.get("generator") or ""),
        copyright=str(osm3s.get("copyright") or ""),
        nodes=nodes,
    )
