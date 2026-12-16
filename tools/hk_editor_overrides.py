#!/usr/bin/env python3
"""Validate `assets/maps/hk_downtown/editor_overrides.json` (v0.2.4 W0-2 schema v1).

The in-game editor (workstream E) writes a canonical patch of resolved edits on
top of the generated city. The Rust types in `crates/GTCSA/src/editor/mod.rs`
are authoritative; this module duplicates only the *checks* both consumers need
before the generators read the patch, so a bad patch fails in CI instead of
half-applying to `building_lots.json` / `metamap.json`.

Rules enforced here (see roadmap v0.2.4 section 1, W0-2/W0-4):

* top-level `schema_version` is 1 and `base_layout_revision` matches the
  generated documents it was authored against;
* `ops` are unique and sorted by `id` (byte order), so saving is deterministic
  and two saves of the same world are identical;
* every `op` / `kind` is known, and every `archetype` resolves against the
  building-lot archetypes or the metamap parked-vehicle archetypes;
* every number is finite and quantised to the canonical 1e-4 precision, and
  every scale / length / radius is strictly positive;
* every `pos` and roadway `points` vertex stays inside the city envelope.

The layout revision is a digest of the two committed generated documents, not a
hand-maintained integer: any regeneration that changes the world invalidates the
patch, which is exactly the "wrong base revision" rejection W0-2 asks for. The
expected value is printed whenever the check fails and when the patch is absent,
so an author can stamp a fresh file without reading this module.

Both generators call :func:`check_file` from `--check`:

    python3 tools/build_hk_chunks.py --check
    python3 tools/build_hk_metamap.py --check
"""

from __future__ import annotations

import hashlib
import json
import math
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_OVERRIDES = ROOT / "assets" / "maps" / "hk_downtown" / "editor_overrides.json"

SCHEMA_VERSION = 1
#: Canonical JSON precision: metres / radians rounded to 1e-4.
PRECISION_DIGITS = 4

KINDS = ("building", "walkway", "roadway", "parked_car", "cohort_anchor")
OPS = ("place", "move", "rotate", "scale", "delete")
TOP_LEVEL_KEYS = ("schema_version", "generated_by", "base_layout_revision", "ops")
OP_KEYS = (
    "id",
    "op",
    "kind",
    "archetype",
    "district",
    "pos",
    "yaw_rad",
    "scale",
    "length_m",
    "width_m",
    "class",
    "points",
    "cohort",
    "radius_m",
    "target",
)


# ---------------------------------------------------------------------------
# Canonical documents & layout revision
# ---------------------------------------------------------------------------


def canonical_text(value: object) -> str:
    """Stable JSON text used for digests and for cross-language golden files."""
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False)


def layout_revision(metamap: dict, lots: dict | None) -> str:
    """Digest of the generated world a patch must declare as its base.

    `building_lots.json` carries the archetype palette and the parcels;
    `metamap.json` carries roads, parking slots and the city envelope. Both are
    committed, deterministic outputs, so hashing their canonical text makes the
    revision reproducible on every platform and invalidates the patch whenever
    the compiled world actually changes.
    """
    digest = hashlib.sha256()
    digest.update(b"gtcsa-layout-v1\n")
    digest.update(canonical_text(metamap).encode("utf-8"))
    digest.update(b"\n")
    digest.update(b"<absent>" if lots is None else canonical_text(lots).encode("utf-8"))
    return "layout-" + digest.hexdigest()[:16]


def _reject_constant(name: str) -> float:
    """`json` accepts bare NaN/Infinity by default; the schema never does."""
    raise ValueError(f"non-finite JSON literal {name}")


def load_json(path: Path) -> object:
    """Parse a patch file, rejecting NaN/Infinity and invalid UTF-8 JSON."""
    return json.loads(path.read_text(encoding="utf-8"), parse_constant=_reject_constant)


# ---------------------------------------------------------------------------
# Reference data from the generated documents
# ---------------------------------------------------------------------------


def _reference(metamap: dict, lots: dict | None) -> dict:
    bounds = metamap.get("city_bounds") or {}
    lot_archetypes = {
        entry["id"] for entry in (lots or {}).get("archetypes", []) if "id" in entry
    }
    vehicle_archetypes = set()
    for slot in metamap.get("parked_vehicles", []):
        vehicle_archetypes.update(slot.get("allowed_archetypes", []))
    return {
        "bounds": bounds,
        "lot_archetypes": lot_archetypes,
        "vehicle_archetypes": vehicle_archetypes,
        "lane_classes": {lane.get("class") for lane in metamap.get("lanes", [])},
        "districts": {chunk.get("district") for chunk in metamap.get("chunks", [])},
    }


def _finite(value: object) -> bool:
    return isinstance(value, (int, float)) and not isinstance(value, bool) and math.isfinite(value)


def _quantised(value: float) -> bool:
    return round(value, PRECISION_DIGITS) == value


class _Ctx:
    def __init__(self, metamap: dict, lots: dict | None):
        self.ref = _reference(metamap, lots)
        self.problems: list[str] = []

    def fail(self, where: str, message: str) -> None:
        self.problems.append(f"{where}: {message}")

    # -- primitives --------------------------------------------------------
    def number(self, where: str, field: str, value: object, *, positive: bool) -> None:
        if not _finite(value):
            self.fail(where, f"{field} is not a finite number")
            return
        if positive and value <= 0.0:
            self.fail(where, f"{field} must be positive (got {value})")
            return
        if not _quantised(float(value)):
            self.fail(where, f"{field}={value} is not rounded to 1e-{PRECISION_DIGITS}")

    def vec3(self, where: str, field: str, value: object, *, positive: bool) -> None:
        if not isinstance(value, list) or len(value) != 3:
            self.fail(where, f"{field} must be a 3-element array")
            return
        for axis, component in enumerate(value):
            self.number(where, f"{field}[{axis}]", component, positive=positive)

    def in_bounds(self, where: str, field: str, value: list) -> None:
        bounds = self.ref["bounds"]
        if not bounds or "min" not in bounds or "max" not in bounds:
            self.fail(where, "cannot check bounds: the metamap has no city_bounds")
            return
        if not all(_finite(component) for component in value):
            return  # already reported as non-finite
        lo, hi = bounds["min"], bounds["max"]
        for axis, value_axis in enumerate(value):
            if not (lo[axis] <= value_axis <= hi[axis]):
                self.fail(
                    where,
                    f"{field}[{axis}]={value_axis} is outside the city envelope "
                    f"[{lo[axis]}, {hi[axis]}]",
                )
                return


# ---------------------------------------------------------------------------
# Public validation
# ---------------------------------------------------------------------------


def validate(document: object, metamap: dict, lots: dict | None) -> list[str]:
    """Return a readable list of schema problems; empty means the patch is valid."""
    ctx = _Ctx(metamap, lots)
    if not isinstance(document, dict):
        return ["editor overrides: the document root must be a JSON object"]

    for key in sorted(document):
        if key not in TOP_LEVEL_KEYS:
            ctx.fail("editor overrides", f"unknown top-level key '{key}'")
    if document.get("schema_version") != SCHEMA_VERSION:
        ctx.fail(
            "editor overrides",
            f"schema_version must be {SCHEMA_VERSION} (got {document.get('schema_version')!r})",
        )
    expected_revision = layout_revision(metamap, lots)
    if document.get("base_layout_revision") != expected_revision:
        ctx.fail(
            "editor overrides",
            f"base_layout_revision {document.get('base_layout_revision')!r} does not match "
            f"the compiled layout {expected_revision!r}",
        )

    ops = document.get("ops")
    if not isinstance(ops, list):
        ctx.fail("editor overrides", "'ops' must be an array")
        return ctx.problems
    if not ops:
        ctx.fail("editor overrides", "'ops' must not be empty")

    seen: dict[str, int] = {}
    previous: str | None = None
    for index, op in enumerate(ops):
        if not isinstance(op, dict):
            ctx.fail(f"ops[{index}]", "each op must be a JSON object")
            continue
        op_id = op.get("id")
        where = f"ops[{index}]" if not isinstance(op_id, str) or not op_id else f"op '{op_id}'"
        if not isinstance(op_id, str) or not op_id:
            ctx.fail(where, "id must be a non-empty string")
        elif op_id != op_id.strip() or any(ch.isspace() for ch in op_id):
            ctx.fail(where, "id must not contain whitespace")
        else:
            if previous is not None and op_id < previous:
                ctx.fail(
                    where,
                    f"ops are not sorted by id: '{op_id}' follows '{previous}'",
                )
            previous = op_id if previous is None else max(previous, op_id)
            if op_id in seen:
                ctx.fail(where, f"duplicate id (also ops[{seen[op_id]}])")
            else:
                seen[op_id] = index
        _validate_op(ctx, where, op)
    return ctx.problems


def _validate_op(ctx: _Ctx, where: str, op: dict) -> None:
    for key in sorted(op):
        if key not in OP_KEYS:
            ctx.fail(where, f"unknown key '{key}'")

    verb = op.get("op")
    if verb not in OPS:
        ctx.fail(where, f"unknown op {verb!r} (expected one of {list(OPS)})")
    kind = op.get("kind")
    if kind not in KINDS:
        ctx.fail(where, f"unknown kind {kind!r} (expected one of {list(KINDS)})")
        return

    if "district" in op and op["district"] not in ctx.ref["districts"]:
        ctx.fail(where, f"unknown district {op['district']!r}")
    if "yaw_rad" in op:
        ctx.number(where, "yaw_rad", op["yaw_rad"], positive=False)
    if "scale" in op:
        ctx.vec3(where, "scale", op["scale"], positive=True)
    for field in ("length_m", "width_m", "radius_m"):
        if field in op:
            ctx.number(where, field, op[field], positive=True)

    # A tombstone keeps only identity: everything else was already deleted.
    if verb == "delete":
        return

    if "pos" in op:
        ctx.vec3(where, "pos", op["pos"], positive=False)
        if isinstance(op["pos"], list) and len(op["pos"]) == 3:
            ctx.in_bounds(where, "pos", op["pos"])
    elif kind != "roadway":
        ctx.fail(where, "a non-delete op needs a 'pos'")

    if kind == "building":
        _require_archetype(ctx, where, op, ctx.ref["lot_archetypes"], "building")
    elif kind == "parked_car":
        _require_archetype(ctx, where, op, ctx.ref["vehicle_archetypes"], "parked-vehicle")
    elif kind == "roadway":
        if op.get("class") not in ctx.ref["lane_classes"]:
            ctx.fail(where, f"unknown roadway class {op.get('class')!r}")
        points = op.get("points")
        if not isinstance(points, list) or len(points) < 2:
            ctx.fail(where, "'points' must list at least two centreline points")
            return
        for point_index, point in enumerate(points):
            ctx.vec3(where, f"points[{point_index}]", point, positive=False)
            if isinstance(point, list) and len(point) == 3:
                ctx.in_bounds(where, f"points[{point_index}]", point)
    elif kind == "cohort_anchor":
        cohort = op.get("cohort")
        if not isinstance(cohort, str) or not cohort:
            ctx.fail(where, "'cohort' must be a non-empty string")


def _require_archetype(ctx: _Ctx, where: str, op: dict, palette: set, label: str) -> None:
    if "archetype" not in op:
        ctx.fail(where, f"a {label} op needs an 'archetype'")
        return
    archetype = op["archetype"]
    if not palette:
        ctx.fail(where, f"cannot check archetype {archetype!r}: the {label} palette is empty")
    elif archetype not in palette:
        ctx.fail(where, f"unknown {label} archetype {archetype!r}")


def check_file(
    path: Path,
    metamap: dict,
    lots: dict | None,
    *,
    explicit: bool = False,
) -> tuple[list[str], str | None]:
    """Validate a patch path.

    Returns `(problems, notice)`:

    * `(problems, None)` — the patch is present and broken;
    * `([], "…")` — the patch is absent and the check passed with a notice
      (only when the caller did not pass an explicit path);
    * `([] , None)` — the patch is present and valid.

    A missing *explicit* path is a problem: the caller asked for a specific
    file, so silently skipping it would hide a typo in a regeneration command.
    """
    path = Path(path)
    label = path.relative_to(ROOT) if path.is_absolute() and ROOT in path.parents else path
    if not path.exists():
        if explicit:
            return ([f"{label}: explicit --overrides file is missing"], None)
        return ([], f"{label} is absent — no editor overrides to validate")
    try:
        document = load_json(path)
    except (OSError, ValueError) as exc:  # noqa: BLE001 - surface the parser message
        return ([f"{label}: cannot parse editor overrides: {exc}"], None)
    problems = validate(document, metamap, lots)
    return ([f"{label}: {problem}" for problem in problems], None)


def check_and_report(
    path: Path,
    metamap: dict,
    lots: dict | None,
    *,
    explicit: bool = False,
) -> bool:
    """Run :func:`check_file` and print its result; returns True when it passes."""
    problems, notice = check_file(path, metamap, lots, explicit=explicit)
    if notice is not None:
        print(f"[editor] {notice}")
    if problems:
        print(f"[editor] {len(problems)} editor-overrides problem(s):", file=sys.stderr)
        for problem in problems:
            print("  - " + problem, file=sys.stderr)
        return False
    if notice is None:
        print("[editor] editor_overrides.json OK")
    return True


# ---------------------------------------------------------------------------
# Applying a patch during regeneration (granted to workstream E)
# ---------------------------------------------------------------------------


class OverrideApplyError(ValueError):
    """A syntactically valid patch that cannot be applied to this world."""


def _round(value: float) -> float:
    return round(float(value), PRECISION_DIGITS)


def _vec3(value: object) -> list[float]:
    if not isinstance(value, list) or len(value) != 3:
        raise OverrideApplyError(f"expected a 3-element position, got {value!r}")
    return [_round(component) for component in value]


def _polyline_center(points: list[list[float]]) -> tuple[float, float]:
    return (
        sum(point[0] for point in points) / len(points),
        sum(point[2] for point in points) / len(points),
    )


def _polyline_yaw(points: list[list[float]]) -> float:
    dx = points[-1][0] - points[0][0]
    dz = points[-1][2] - points[0][2]
    return math.atan2(-dx, -dz)


def _rotate_points(points: list[list[float]], delta: float) -> list[list[float]]:
    cx, cz = _polyline_center(points)
    cos, sin = math.cos(delta), math.sin(delta)
    out = []
    for x, y, z in points:
        ox, oz = x - cx, z - cz
        out.append([_round(cx + ox * cos + oz * sin), _round(y), _round(cz - ox * sin + oz * cos)])
    return out


def _scale_points(points: list[list[float]], sx: float, sz: float) -> list[list[float]]:
    cx, cz = _polyline_center(points)
    return [
        [_round(cx + (x - cx) * sx), _round(y), _round(cz + (z - cz) * sz)]
        for x, y, z in points
    ]


def assign_parked_slot_ids(document: dict) -> None:
    """Assigns the stable slot identity once, in deterministic build order.

    The editor persists `car:<slot_id>` records; re-generating from the same
    inputs always assigns the same IDs, and a moved slot keeps its ID because
    the override is applied to the freshly generated entry, not re-sorted.
    """
    for index, slot in enumerate(document.get("parked_vehicles", [])):
        slot.setdefault("slot_id", f"slot_{index:04d}")


def apply_to_metamap(document: dict, patch: dict) -> list[str]:
    """Applies roadway / parked-car records to a freshly built metamap.

    Walkway and cohort-anchor records are validated but have no metamap
    consumer yet (the Rust editor owns those authoring markers), so they are
    counted and skipped here. Building records belong to the lot document.
    """
    assign_parked_slot_ids(document)
    lanes = document.get("lanes", [])
    parked = document.setdefault("parked_vehicles", [])
    editor_roads = document.setdefault("editor_roads", [])
    notes: list[str] = []

    def lane_index(lane_id: int) -> int:
        for index, lane in enumerate(lanes):
            if lane.get("id") == lane_id:
                return index
        raise OverrideApplyError(f"roadway id road:{lane_id} is not in the regenerated lanes")

    def parked_index(slot_id: str) -> int:
        for index, slot in enumerate(parked):
            if slot.get("slot_id") == slot_id:
                return index
        raise OverrideApplyError(f"parked slot {slot_id} is not in the regenerated slots")

    for op in patch.get("ops", []):
        kind = op["kind"]
        verb = op["op"]
        op_id = op["id"]
        if kind == "cohort_anchor":
            notes.append(f"{op_id}: cohort anchor (editor-only marker, not in the metamap)")
            continue
        if kind == "walkway":
            notes.append(f"{op_id}: walkway (editor-only marker, not in the metamap)")
            continue
        if kind == "building":
            continue
        if kind == "parked_car":
            slot_id = op_id[len("car:"):] if op_id.startswith("car:") else op_id
            if verb == "place":
                entry = {
                    "slot_id": slot_id,
                    "pos": _vec3(op["pos"]),
                    "yaw_rad": _round(op["yaw_rad"]),
                    "allowed_archetypes": [op["archetype"]],
                }
                existing = next((i for i, slot in enumerate(parked) if slot.get("slot_id") == slot_id), None)
                if existing is None:
                    parked.append(entry)
                else:
                    parked[existing] = entry
            elif verb == "delete":
                parked.pop(parked_index(slot_id))
            elif verb == "move":
                parked[parked_index(slot_id)]["pos"] = _vec3(op["pos"])
            elif verb == "rotate":
                parked[parked_index(slot_id)]["yaw_rad"] = _round(op["yaw_rad"])
            else:
                raise OverrideApplyError(f"{op_id}: parked cars cannot be scaled")
            continue
        if kind != "roadway":
            raise OverrideApplyError(f"{op_id}: unknown kind {kind!r}")
        if op_id.startswith("road:") and verb != "place":
            index = lane_index(int(op_id[len("road:"):]))
            lane = lanes[index]
            points = [_vec3(point) for point in (lane.get("control_points") or [])]
            if len(points) < 2:
                nodes = {node["id"]: node["pos"] for node in document.get("nodes", [])}
                points = [
                    _vec3(nodes[lane["from_node"]]),
                    _vec3(nodes[lane["to_node"]]),
                ]
            if verb == "move":
                lane["control_points"] = [_vec3(point) for point in op["points"]]
            elif verb == "rotate":
                delta = _round(op["yaw_rad"]) - _polyline_yaw(points)
                lane["control_points"] = _rotate_points(points, delta)
            elif verb == "scale":
                scale = op["scale"]
                lane["control_points"] = _scale_points(points, scale[0], scale[2])
            elif verb == "delete":
                raise OverrideApplyError(
                    f"{op_id}: deleting a compiled roadway needs D's lane rebind; "
                    "remove it in the layout compiler first"
                )
            continue
        # Placed roadways live in the editor_roads authoring array.
        existing = next((i for i, road in enumerate(editor_roads) if road.get("id") == op_id), None)
        if verb == "place":
            entry = {
                "id": op_id,
                "class": op["class"],
                "points": [_vec3(point) for point in op["points"]],
            }
            if existing is None:
                editor_roads.append(entry)
            else:
                editor_roads[existing] = entry
        elif verb == "delete":
            if existing is None:
                raise OverrideApplyError(f"{op_id}: placed roadway is not in the regenerated document")
            editor_roads.pop(existing)
        elif existing is None:
            raise OverrideApplyError(f"{op_id}: roadway is not a compiled lane or a placed road")
        elif verb == "move":
            editor_roads[existing]["points"] = [_vec3(point) for point in op["points"]]
        elif verb == "rotate":
            points = [_vec3(point) for point in editor_roads[existing]["points"]]
            delta = _round(op["yaw_rad"]) - _polyline_yaw(points)
            editor_roads[existing]["points"] = _rotate_points(points, delta)
        elif verb == "scale":
            points = [_vec3(point) for point in editor_roads[existing]["points"]]
            scale = op["scale"]
            editor_roads[existing]["points"] = _scale_points(points, scale[0], scale[2])
        else:
            raise OverrideApplyError(f"{op_id}: unsupported roadway op {verb!r}")

    editor_roads.sort(key=lambda road: road["id"])
    return notes


#: Default massing per archetype, mirrored from
#: ``tools/build_hk_chunks.py::ARCHETYPE_SHAPE`` (midpoints); only used when the
#: editor places a building that the generator has not massed yet.
PLACE_SHAPE = {
    "brutalist_financial_tower": (26.0, 23.0, 55, 192.0),
    "tong_lau_shophouse": (15.5, 18.0, 5, 16.0),
    "neon_cyber_arcade": (21.0, 18.0, 11, 26.0),
    "steel_glass_footbridge": (33.0, 8.5, 3, 13.0),
    "colonial_bank_colonnade": (22.0, 19.0, 3, 14.5),
    "glass_curtain_wall_tower": (25.0, 22.0, 39, 170.0),
    "mid_rise_residential": (15.0, 17.0, 25, 77.0),
    "elevated_flyover_pylon": (40.0, 9.5, 1, 8.0),
    "alley_shophouse": (11.5, 13.0, 4, 13.5),
    "waterfront_warehouse": (25.0, 20.0, 2, 13.0),
}

HERO_CHUNKS = {(-1, -1), (0, -1), (-1, 0), (0, 0)}
CHUNK_SIZE_M = 128.0


def _chunk_of(x: float, z: float) -> tuple[int, int]:
    return (math.floor(x / CHUNK_SIZE_M), math.floor(z / CHUNK_SIZE_M))


def _find_lot(document: dict, op_id: str) -> tuple[dict, dict | None]:
    """Returns `(chunk, lot)` for a compiled lot ID or `(chunk, None)` for a new one."""
    chunks = document.get("chunks", [])
    if op_id.startswith("lot:"):
        try:
            cx, cz, lot_id = (int(part) for part in op_id[len("lot:"):].split(":"))
        except ValueError as exc:
            raise OverrideApplyError(f"{op_id}: malformed lot id") from exc
        for chunk in chunks:
            if (chunk["cx"], chunk["cz"]) != (cx, cz):
                continue
            for lot in chunk["lots"]:
                if lot["id"] == lot_id:
                    return chunk, lot
        raise OverrideApplyError(f"{op_id}: lot is not in the regenerated document")
    for chunk in chunks:
        for lot in chunk["lots"]:
            if lot.get("lot_id") == op_id:
                return chunk, lot
    return {}, None


def apply_to_lots(document: dict, patch: dict) -> list[str]:
    """Applies building records to a freshly built lot document.

    Moves stay inside the source chunk: a cross-chunk move would renumber
    parcels on the next compile, so it is rejected with a reason until D ships a
    re-chunk pass. A placed building is appended to the chunk containing its
    position and keeps the patch ID in `lot_id`.
    """
    notes: list[str] = []
    for op in patch.get("ops", []):
        if op["kind"] != "building":
            continue
        op_id = op["id"]
        verb = op["op"]
        if verb == "delete":
            chunk, lot = _find_lot(document, op_id)
            if lot is None:
                continue  # already gone (tombstone on an absent lot)
            chunk["lots"].remove(lot)
            notes.append(f"{op_id}: deleted")
            continue
        if verb == "place":
            target_x, _, target_z = _vec3(op["pos"])
            chunk, lot = _find_lot(document, op_id)
            if lot is None:
                coord = _chunk_of(target_x, target_z)
                chunk = next(
                    (row for row in document["chunks"] if (row["cx"], row["cz"]) == coord),
                    None,
                )
                if chunk is None:
                    raise OverrideApplyError(f"{op_id}: position is outside the chunk grid")
                if (chunk["cx"], chunk["cz"]) in HERO_CHUNKS:
                    raise OverrideApplyError(
                        f"{op_id}: the authored hero chunks keep their hand-built geometry"
                    )
                if not chunk.get("building_lots"):
                    raise OverrideApplyError(
                        f"{op_id}: chunk {coord} is a water/public realm chunk and takes no lots"
                    )
                width, depth, floors, height = PLACE_SHAPE.get(op["archetype"], (16.0, 16.0, 4, 18.0))
                scale = op.get("scale", [1.0, 1.0, 1.0])
                lot = {
                    "id": max((row["id"] for row in chunk["lots"]), default=-1) + 1,
                    "lot_id": op_id,
                    "archetype": op["archetype"],
                    "center": [target_x, target_z],
                    "size": [_round(width * scale[0]), _round(depth * scale[2])],
                    "yaw_rad": _round(op["yaw_rad"]),
                    "floors": floors,
                    "height_m": _round(height * scale[1]),
                }
                chunk["lots"].append(lot)
                notes.append(f"{op_id}: placed in chunk {coord}")
                continue
            # Upsert an existing lot from the resolved absolute record. The
            # freshly generated lot is pristine, so `scale` multiplies it once.
            scale = op.get("scale", [1.0, 1.0, 1.0])
            lot["center"] = [target_x, target_z]
            lot["yaw_rad"] = _round(op["yaw_rad"])
            lot["archetype"] = op["archetype"]
            pristine_w, pristine_d = lot["size"]
            pristine_h = lot["height_m"]
            lot["size"] = [_round(pristine_w * scale[0]), _round(pristine_d * scale[2])]
            lot["height_m"] = _round(pristine_h * scale[1])
            notes.append(f"{op_id}: updated")
            continue
        chunk, lot = _find_lot(document, op_id)
        if lot is None:
            continue
        if verb == "move":
            x, _, z = _vec3(op["pos"])
            origin_x = chunk["cx"] * CHUNK_SIZE_M
            origin_z = chunk["cz"] * CHUNK_SIZE_M
            half_w, half_d = lot["size"][0] * 0.5, lot["size"][1] * 0.5
            if x - half_w < origin_x - 0.01 or x + half_w > origin_x + CHUNK_SIZE_M + 0.01:
                raise OverrideApplyError(f"{op_id}: move escapes its source chunk in x")
            if z - half_d < origin_z - 0.01 or z + half_d > origin_z + CHUNK_SIZE_M + 0.01:
                raise OverrideApplyError(f"{op_id}: move escapes its source chunk in z")
            lot["center"] = [x, z]
        elif verb == "rotate":
            lot["yaw_rad"] = _round(op["yaw_rad"])
        elif verb == "scale":
            scale = op["scale"]
            lot["size"] = [
                _round(lot["size"][0] * scale[0]),
                _round(lot["size"][1] * scale[2]),
            ]
            lot["height_m"] = _round(lot["height_m"] * scale[1])
        else:
            raise OverrideApplyError(f"{op_id}: unsupported building op {verb!r}")
        notes.append(f"{op_id}: {verb}")
    return notes

