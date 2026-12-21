#!/usr/bin/env python3
"""Coverage clipping and way splitting in XZ.

Two rules from the plan drive this module:

* **Split a crossing way at the polygon even when neither end is inside.**  An
  endpoint-membership filter deletes exactly those ways, so the clip runs on
  segments and keeps whatever part lies inside.
* **Interior shape nodes preserve curvature.**  A node is a port only when it is
  a shared traversable node or a coverage boundary; the rest stay centreline
  points and must not become junctions.

Stations are horizontal metres from the *start of the parent way*, so the second
half of a clipped way resumes instead of restarting.
"""

from __future__ import annotations

from dataclasses import dataclass

Rect = tuple[float, float, float, float]  # (x0, z0, x1, z1)


@dataclass
class Vertex:
    """One centreline vertex of a clipped, optionally split way."""

    x: float
    z: float
    #: OSM node id when the vertex is an original node, ``None`` when the clip
    #: inserted it on a polygon edge.
    node: int | None
    #: True path station from the parent way's first node, metres.
    station: float
    #: Smoothed elevation (metres ASL) at the vertex.
    elevation: float


def clip_segment(
    a: tuple[float, float], b: tuple[float, float], rect: Rect
) -> tuple[float, float] | None:
    """Liang–Barsky clip of one segment against an axis-aligned rect.

    Returns the surviving parameter interval ``(t0, t1)`` with ``0 <= t0 <= t1 <= 1``,
    or ``None`` when the segment misses the rect.
    """
    x0, z0, x1, z1 = rect
    dx = b[0] - a[0]
    dz = b[1] - a[1]
    t0, t1 = 0.0, 1.0
    for p, q in (
        (-dx, a[0] - x0),
        (dx, x1 - a[0]),
        (-dz, a[1] - z0),
        (dz, z1 - a[1]),
    ):
        if abs(p) <= 1e-12:
            if q < 0.0:
                return None
            continue
        t = q / p
        if p < 0.0:
            if t > t1:
                return None
            if t > t0:
                t0 = t
        else:
            if t < t0:
                return None
            if t < t1:
                t1 = t
    if t1 - t0 <= 1e-12:
        return None
    return t0, t1


def contains(rect: Rect, point: tuple[float, float], eps: float = 1e-6) -> bool:
    x0, z0, x1, z1 = rect
    return x0 - eps <= point[0] <= x1 + eps and z0 - eps <= point[1] <= z1 + eps


def clip_polyline(
    points: list[tuple[float, float]],
    nodes: list[int],
    stations: list[float],
    elevations: list[float],
    rect: Rect,
) -> list[list[Vertex]]:
    """Clip one way's polyline to ``rect``; returns one vertex list per inside run."""
    runs: list[list[Vertex]] = []
    current: list[Vertex] | None = None
    for index in range(len(points) - 1):
        a, b = points[index], points[index + 1]
        sa, sb = stations[index], stations[index + 1]
        ea, eb = elevations[index], elevations[index + 1]
        span = clip_segment(a, b, rect)
        if span is None:
            current = None
            continue
        t0, t1 = span
        if current is None:
            current = []
            runs.append(current)
            if t0 > 0.0:
                current.append(
                    Vertex(
                        x=a[0] + (b[0] - a[0]) * t0,
                        z=a[1] + (b[1] - a[1]) * t0,
                        node=None,
                        station=sa + (sb - sa) * t0,
                        elevation=ea + (eb - ea) * t0,
                    )
                )
            else:
                current.append(Vertex(x=a[0], z=a[1], node=nodes[index], station=sa, elevation=ea))
        if t1 < 1.0:
            current.append(
                Vertex(
                    x=a[0] + (b[0] - a[0]) * t1,
                    z=a[1] + (b[1] - a[1]) * t1,
                    node=None,
                    station=sa + (sb - sa) * t1,
                    elevation=ea + (eb - ea) * t1,
                )
            )
            current = None
        else:
            current.append(Vertex(x=b[0], z=b[1], node=nodes[index + 1], station=sb, elevation=eb))
    return [run for run in runs if len(run) >= 2]


def split_run(run: list[Vertex], is_split_node) -> list[list[Vertex]]:
    """Split one inside run at vertices whose node is a shared traversable node."""
    pieces: list[list[Vertex]] = []
    start = 0
    for index in range(1, len(run) - 1):
        if run[index].node is not None and is_split_node(run[index].node):
            pieces.append(run[start : index + 1])
            start = index
    pieces.append(run[start:])
    return [piece for piece in pieces if len(piece) >= 2]


def degree_like(vertices: list[Vertex], limit: float = 180.0) -> bool:
    """True when every vertex of a section fits inside ±180 m of XZ.

    The contract reads that as WGS84 degrees in a metric frame and rejects it, so
    a split that would create such a piece is refused before it is written.
    """
    return all(abs(v.x) <= limit and abs(v.z) <= limit for v in vertices)
