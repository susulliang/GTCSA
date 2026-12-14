#!/usr/bin/env python3
"""Validate GTCSA loot GLBs against glTF 2.0 and the CS3 loader expectations.

This is a CPU-only check that fills the gap left by `cargo`/GPU screenshot runs
in headless CI. It parses the GLB container, validates the JSON graph and all
accessor/buffer bounds, decodes the embedded PNGs, and re-implements the vertex
gather that `GpuMesh::load_gltf_cpu` (`crates/engine_render/src/mesh.rs`)
performs so a broken asset fails here instead of at runtime.

Usage:
  python3 tools/validate_glb.py                      # validate assets/models/loot
  python3 tools/validate_glb.py path/to/foo.glb ...
  python3 tools/validate_glb.py assets/models/loot --quiet

Exit status is non-zero when any check fails.
"""

from __future__ import annotations

import json
import os
import struct
import sys
import zlib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

COMPONENT_SIZE = {5120: 1, 5121: 1, 5122: 2, 5123: 2, 5125: 4, 5126: 4}
COMPONENT_FMT = {5120: "b", 5121: "B", 5122: "h", 5123: "H", 5125: "I", 5126: "f"}
TYPE_COMPONENTS = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4,
                   "MAT2": 4, "MAT3": 9, "MAT4": 16}
JSON_CHUNK = 0x4E4F534A
BIN_CHUNK = 0x004E4942


class Checker:
    def __init__(self, path):
        self.path = path
        self.errors = []
        self.warnings = []
        self.stats = {}

    def fail(self, msg):
        self.errors.append(msg)

    def warn(self, msg):
        self.warnings.append(msg)

    def ok(self):
        return not self.errors


def decode_png(data):
    """Return (width, height, channels) after inflating the PNG pixel stream."""
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("bad PNG signature")
    pos = 8
    width = height = depth = color_type = None
    idat = bytearray()
    saw_iend = False
    while pos + 8 <= len(data):
        length, tag = struct.unpack_from(">I4s", data, pos)
        payload = data[pos + 8:pos + 8 + length]
        if len(payload) != length:
            raise ValueError(f"truncated PNG chunk {tag!r}")
        if tag == b"IHDR":
            width, height, depth, color_type, comp, filt, inter = struct.unpack(
                ">IIBBBBB", payload)
            if comp != 0 or filt != 0 or inter != 0:
                raise ValueError("unsupported PNG compression/filter/interlace")
        elif tag == b"IDAT":
            idat.extend(payload)
        elif tag == b"IEND":
            saw_iend = True
        pos += 12 + length
    if width is None or height is None:
        raise ValueError("missing IHDR")
    if not saw_iend:
        raise ValueError("missing IEND")
    channels = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}[color_type]
    raw = zlib.decompress(bytes(idat))
    expected = height * (1 + width * channels * (depth // 8))
    if len(raw) < expected:
        raise ValueError(f"inflated size {len(raw)} < expected {expected}")
    return width, height, channels, depth


def load_glb(path, ck):
    data = open(path, "rb").read()
    ck.stats["bytes"] = len(data)
    if len(data) < 20:
        ck.fail("file shorter than a GLB header")
        return None, None
    magic, version, length = struct.unpack_from("<III", data, 0)
    if magic != 0x46546C67:
        ck.fail("bad GLB magic")
        return None, None
    if version != 2:
        ck.fail(f"GLB version {version} != 2")
    if length != len(data):
        ck.fail(f"header length {length} != file size {len(data)}")

    pos = 12
    json_doc = None
    binary = b""
    chunks = []
    while pos + 8 <= len(data):
        chunk_len, chunk_type = struct.unpack_from("<II", data, pos)
        body = data[pos + 8:pos + 8 + chunk_len]
        if len(body) != chunk_len:
            ck.fail("truncated chunk")
            break
        if chunk_len % 4 != 0:
            ck.fail(f"chunk 0x{chunk_type:08X} length {chunk_len} not 4-byte aligned")
        chunks.append((chunk_type, chunk_len))
        if chunk_type == JSON_CHUNK:
            if json_doc is not None:
                ck.fail("duplicate JSON chunk")
            try:
                json_doc = json.loads(body.decode("utf-8"))
            except Exception as exc:  # noqa: BLE001
                ck.fail(f"JSON chunk is not valid UTF-8 JSON: {exc}")
        elif chunk_type == BIN_CHUNK:
            if binary:
                ck.fail("duplicate BIN chunk")
            binary = body
        else:
            ck.warn(f"unknown chunk type 0x{chunk_type:08X}")
        pos += 8 + chunk_len
    if pos != len(data):
        ck.fail(f"{len(data) - pos} trailing bytes after last chunk")
    if json_doc is None:
        ck.fail("missing JSON chunk")
    if not chunks or chunks[0][0] != JSON_CHUNK:
        ck.fail("first chunk is not JSON")
    return json_doc, binary


def validate(path, manifest_entry=None, quiet=False):
    ck = Checker(path)
    doc, binary = load_glb(path, ck)
    if doc is None:
        return ck

    # --- asset / structure ------------------------------------------------
    asset = doc.get("asset", {})
    if asset.get("version") != "2.0":
        ck.fail("asset.version is not 2.0")
    for required in ("scenes", "nodes", "meshes", "accessors", "bufferViews", "buffers"):
        if required not in doc:
            ck.fail(f"missing root array '{required}'")
    scenes = doc.get("scenes", [])
    if not scenes:
        ck.fail("no scenes")
    if doc.get("scene", 0) >= len(scenes):
        ck.fail("default scene index out of range")
    for scene in scenes:
        for node_id in scene.get("nodes", []):
            if node_id >= len(doc.get("nodes", [])):
                ck.fail(f"scene node {node_id} out of range")

    buffers = doc.get("buffers", [])
    if len(buffers) != 1:
        ck.warn(f"{len(buffers)} buffers (expected 1 embedded buffer)")
    if buffers and buffers[0].get("uri") is not None:
        ck.fail("buffer 0 should be the embedded GLB BIN chunk")
    if buffers and buffers[0].get("byteLength", 0) > len(binary):
        ck.fail(f"buffer 0 byteLength {buffers[0]['byteLength']} > BIN chunk {len(binary)}")

    views = doc.get("bufferViews", [])
    for i, view in enumerate(views):
        off = view.get("byteOffset", 0)
        blen = view.get("byteLength", 0)
        if view.get("buffer", 0) >= len(buffers):
            ck.fail(f"bufferView {i} references missing buffer")
        if blen <= 0:
            ck.fail(f"bufferView {i} has empty byteLength")
        if off % 4 != 0:
            ck.fail(f"bufferView {i} byteOffset {off} not 4-byte aligned")
        if off + blen > len(binary):
            ck.fail(f"bufferView {i} overruns BIN chunk ({off}+{blen} > {len(binary)})")

    accessors = doc.get("accessors", [])

    def accessor_values(index):
        acc = accessors[index]
        view_id = acc.get("bufferView")
        if view_id is None or view_id >= len(views):
            raise ValueError(f"accessor {index} references invalid bufferView {view_id}")
        view = views[view_id]
        ctype = acc["componentType"]
        ncomp = TYPE_COMPONENTS[acc["type"]]
        csize = COMPONENT_SIZE[ctype]
        count = acc["count"]
        base = view.get("byteOffset", 0) + acc.get("byteOffset", 0)
        stride = view.get("byteStride") or (csize * ncomp)
        if base + stride * (count - 1) + csize * ncomp > len(binary):
            raise ValueError(f"accessor {index} reads past BIN chunk")
        fmt = "<" + COMPONENT_FMT[ctype] * ncomp
        return [struct.unpack_from(fmt, binary, base + i * stride) for i in range(count)]

    # --- accessors --------------------------------------------------------
    for i, acc in enumerate(accessors):
        ctype = acc.get("componentType")
        if ctype not in COMPONENT_SIZE:
            ck.fail(f"accessor {i} has invalid componentType {ctype}")
            continue
        if acc.get("type") not in TYPE_COMPONENTS:
            ck.fail(f"accessor {i} has invalid type {acc.get('type')}")
            continue
        if acc.get("count", 0) <= 0:
            ck.fail(f"accessor {i} has non-positive count")
        if acc.get("bufferView", 0) >= len(views):
            ck.fail(f"accessor {i} references missing bufferView")
            continue
        if acc.get("byteOffset", 0) % COMPONENT_SIZE[ctype] != 0:
            ck.fail(f"accessor {i} byteOffset not aligned to component size")
        try:
            accessor_values(i)
        except ValueError as exc:
            ck.fail(str(exc))
    for name, i in doc.get("meshes", [{}])[0].get("primitives", [{}])[0].get(
            "attributes", {}).items():
        if i >= len(accessors):
            ck.fail(f"attribute {name} references missing accessor")

    # --- meshes -----------------------------------------------------------
    meshes = doc.get("meshes", [])
    prim_count = 0
    total_tris = 0
    total_verts = 0
    materials = doc.get("materials", [])
    for mi, mesh in enumerate(meshes):
        prims = mesh.get("primitives", [])
        if not prims:
            ck.fail(f"mesh {mi} has no primitives")
        for pi, prim in enumerate(prims):
            prim_count += 1
            attrs = prim.get("attributes", {})
            for required in ("POSITION", "NORMAL", "TEXCOORD_0"):
                if required not in attrs:
                    ck.fail(f"mesh {mi} prim {pi} missing {required}")
            pos_id = attrs.get("POSITION")
            if pos_id is None:
                continue
            try:
                positions = accessor_values(pos_id)
            except ValueError as exc:
                ck.fail(str(exc))
                continue
            total_verts += len(positions)
            pos_acc = accessors[pos_id]
            if "min" not in pos_acc or "max" not in pos_acc:
                ck.fail(f"mesh {mi} prim {pi} POSITION accessor has no min/max")
            else:
                for axis in range(3):
                    lo = min(p[axis] for p in positions)
                    hi = max(p[axis] for p in positions)
                    if abs(lo - pos_acc["min"][axis]) > 1e-4 or abs(hi - pos_acc["max"][axis]) > 1e-4:
                        ck.fail(f"mesh {mi} prim {pi} POSITION min/max mismatch on axis {axis}")

            nrm_id = attrs.get("NORMAL")
            if nrm_id is not None:
                try:
                    normals = accessor_values(nrm_id)
                except ValueError as exc:
                    ck.fail(str(exc))
                    normals = []
                for n in normals:
                    length = sum(c * c for c in n) ** 0.5
                    if abs(length - 1.0) > 1e-3:
                        ck.fail(f"mesh {mi} prim {pi} non-unit normal ({length:.4f})")
                        break

            uv_id = attrs.get("TEXCOORD_0")
            if uv_id is not None:
                try:
                    uvs = accessor_values(uv_id)
                except ValueError as exc:
                    ck.fail(str(exc))
                    uvs = []
                for uv in uvs:
                    if not (-0.001 <= uv[0] <= 1.001 and -0.001 <= uv[1] <= 1.001):
                        ck.fail(f"mesh {mi} prim {pi} UV outside [0,1]: {uv}")
                        break

            if prim.get("mode", 4) != 4:
                ck.fail(f"mesh {mi} prim {pi} mode {prim.get('mode')} is not TRIANGLES")
            idx_id = prim.get("indices")
            if idx_id is None:
                ck.fail(f"mesh {mi} prim {pi} has no index buffer")
                continue
            idx_acc = accessors[idx_id]
            if idx_acc["componentType"] not in (5121, 5123, 5125):
                ck.fail(f"mesh {mi} prim {pi} index componentType invalid")
            try:
                indices = [v[0] for v in accessor_values(idx_id)]
            except ValueError as exc:
                ck.fail(str(exc))
                continue
            if len(indices) % 3 != 0:
                ck.fail(f"mesh {mi} prim {pi} index count {len(indices)} not a multiple of 3")
            if indices and max(indices) >= len(positions):
                ck.fail(f"mesh {mi} prim {pi} index {max(indices)} out of range for {len(positions)} vertices")
            total_tris += len(indices) // 3

            mat_id = prim.get("material")
            if mat_id is not None:
                if mat_id >= len(materials):
                    ck.fail(f"mesh {mi} prim {pi} references missing material")
                else:
                    pbr = materials[mat_id].get("pbrMetallicRoughness", {})
                    for slot in ("baseColorTexture", "metallicRoughnessTexture"):
                        tex = pbr.get(slot)
                        if tex is None:
                            ck.fail(f"material {mat_id} missing {slot}")
                            continue
                        if tex.get("index", -1) >= len(doc.get("textures", [])):
                            ck.fail(f"material {mat_id} {slot} texture index out of range")
                        if tex.get("texCoord", 0) != 0:
                            ck.fail(f"material {mat_id} {slot} uses texCoord {tex.get('texCoord')}")

    # --- textures / images ------------------------------------------------
    for ti, tex in enumerate(doc.get("textures", [])):
        if tex.get("source", -1) >= len(doc.get("images", [])):
            ck.fail(f"texture {ti} references missing image")
        if tex.get("sampler", -1) >= len(doc.get("samplers", [])):
            ck.fail(f"texture {ti} references missing sampler")
    image_sizes = []
    for ii, image in enumerate(doc.get("images", [])):
        if image.get("mimeType") != "image/png":
            ck.fail(f"image {ii} mimeType is not image/png")
        view_id = image.get("bufferView")
        if view_id is None or view_id >= len(views):
            ck.fail(f"image {ii} has no valid bufferView")
            continue
        view = views[view_id]
        start = view.get("byteOffset", 0)
        data = binary[start:start + view.get("byteLength", 0)]
        try:
            w, h, ch, depth = decode_png(data)
        except Exception as exc:  # noqa: BLE001
            ck.fail(f"image {ii} does not decode: {exc}")
            continue
        if depth != 8:
            ck.warn(f"image {ii} bit depth {depth} (expected 8)")
        image_sizes.append((w, h, ch, len(data)))

    # --- engine loader simulation ----------------------------------------
    # GpuMesh::load_gltf_cpu merges every primitive, requires POSITION and
    # falls back for NORMAL/UV, then normalises to target_extent.
    merged_verts = 0
    merged_indices = 0
    for mesh in meshes:
        for prim in mesh.get("primitives", []):
            attrs = prim.get("attributes", {})
            if "POSITION" not in attrs:
                continue
            merged_verts += accessors[attrs["POSITION"]]["count"]
            if prim.get("indices") is not None:
                merged_indices += accessors[prim["indices"]]["count"]
    if merged_verts == 0 or merged_indices == 0:
        ck.fail("load_gltf_cpu would return None (no vertices/indices)")

    ck.stats.update({
        "meshes": len(meshes),
        "primitives": prim_count,
        "materials": len(materials),
        "draw_calls": prim_count,
        "images": image_sizes,
        "vertices": total_verts,
        "triangles": total_tris,
        "indices": merged_indices,
    })

    # --- sibling texture directory (PbrMaterial::from_dir_or_solid) -------
    base_dir = os.path.dirname(path)
    for name in ("albedo.png", "rough.png"):
        candidate = os.path.join(base_dir, name)
        if not os.path.isfile(candidate):
            ck.fail(f"missing material directory texture {name}")
            continue
        try:
            w, h, ch, depth = decode_png(open(candidate, "rb").read())
        except Exception as exc:  # noqa: BLE001
            ck.fail(f"{name} does not decode: {exc}")
            continue
        if (w, h) != (256, 256):
            ck.fail(f"{name} is {w}x{h}, expected 256x256")
        if ch != 4:
            ck.warn(f"{name} has {ch} channels (expected RGBA)")

    # --- manifest cross-check --------------------------------------------
    if manifest_entry is not None:
        if manifest_entry.get("glb_bytes") != ck.stats.get("bytes"):
            ck.fail("manifest glb_bytes does not match file size")
        if manifest_entry.get("triangles") != total_tris:
            ck.fail("manifest triangles does not match GLB")
        if manifest_entry.get("vertices") != total_verts:
            ck.fail("manifest vertices does not match GLB")
        if manifest_entry.get("draw_calls") != prim_count:
            ck.fail("manifest draw_calls does not match primitive count")

    return ck


def collect_targets(argv):
    targets = []
    for arg in argv:
        if os.path.isdir(arg):
            for name in sorted(os.listdir(arg)):
                sub = os.path.join(arg, name)
                if os.path.isdir(sub):
                    candidate = os.path.join(sub, name + ".glb")
                    if os.path.isfile(candidate):
                        targets.append(candidate)
            manifest_path = os.path.join(arg, "loot_manifest.json")
            if os.path.isfile(manifest_path):
                targets.append(manifest_path)
        elif arg.endswith(".glb"):
            targets.append(arg)
    return targets


def main():
    argv = [a for a in sys.argv[1:] if not a.startswith("-")]
    quiet = "--quiet" in sys.argv[1:]
    root = os.path.join(ROOT, "assets", "models", "loot")
    targets = collect_targets(argv) if argv else collect_targets([root])
    if not targets:
        print("no GLB files found")
        return 1

    manifest = None
    manifest_path = None
    for target in list(targets):
        if target.endswith("loot_manifest.json"):
            manifest_path = target
            targets.remove(target)
    if manifest_path:
        with open(manifest_path, encoding="utf-8") as handle:
            manifest = json.load(handle)
        entries = {os.path.join(ROOT, e["glb"]): e for e in manifest.get("items", [])}

    failures = 0
    rows = []
    for path in targets:
        entry = None
        if manifest is not None:
            entry = entries.get(os.path.abspath(path))
        ck = validate(path, entry)
        rows.append((path, ck))
        if not ck.ok():
            failures += 1

    for path, ck in rows:
        rel = os.path.relpath(path, ROOT)
        stats = ck.stats
        name = os.path.basename(path)
        if ck.ok():
            status = "PASS"
        else:
            status = "FAIL"
        print(f"[{status}] {rel}")
        if not quiet:
            print(f"        bytes={stats.get('bytes', 0)}  meshes={stats.get('meshes')}  "
                  f"prims={stats.get('primitives')}  materials={stats.get('materials')}  "
                  f"draw_calls={stats.get('draw_calls')}")
            print(f"        verts={stats.get('vertices')}  tris={stats.get('triangles')}  "
                  f"images={[(w, h) for w, h, _, _ in stats.get('images', [])]}")
        for err in ck.errors:
            print(f"        ERROR: {err}")
        for warn in ck.warnings:
            print(f"        WARN:  {warn}")

    print(f"\n{len(rows)} GLB checked, {failures} failed")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
