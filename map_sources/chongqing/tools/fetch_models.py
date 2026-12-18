#!/usr/bin/env python3
"""Fetch Poly Haven CC0 props, convert them to engine-ready GLB, and catalogue them.

`engine_render`/`image` accepts PNG and JPEG only (no KTX2/Basis/WebP/DDS), the
`gltf` crate wants a self-contained GLB for the prop path, and the shader needs a
per-vertex tangent frame for the tangent-space normal maps. Poly Haven ships a
`.gltf` + external `.bin` + external JPGs and (usually) no TANGENT accessor, so
this script performs the three conversion steps the pipeline requires:

1. pack the buffer and every referenced image into one GLB BIN chunk;
2. re-encode textures to PNG (the repository's `tools/validate_glb.py` contract)
   at a bounded edge length, so a prop never ships a 4K map into a 1024 px stream;
3. generate `TANGENT` (float VEC4, MikkTSpace-style per-vertex accumulation) when
   the source has none, because `GpuMesh::load_gltf_cpu` falls back to a constant
   +X tangent and the normal map would shade incorrectly.

Upstream: Poly Haven (https://polyhaven.com), licence CC0 1.0. Every source file,
its URL and its SHA-256 are recorded in `models/models_manifest.json`.

Usage
-----
    python3 map_sources/chongqing/tools/fetch_models.py
    python3 map_sources/chongqing/tools/fetch_models.py --only exterior_aircon_unit
    python3 map_sources/chongqing/tools/fetch_models.py --check
    python3 map_sources/chongqing/tools/fetch_models.py --cache /tmp/cq_model_cache
"""

from __future__ import annotations

import argparse
import hashlib
import io
import json
import os
import struct
import urllib.request

from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
OUT_ROOT = os.path.join(ROOT, "map_sources/chongqing/models")
MANIFEST = os.path.join(OUT_ROOT, "models_manifest.json")

FILES_API = "https://api.polyhaven.com/files/{asset}"
LICENCE = "CC0-1.0"
LICENCE_URL = "https://creativecommons.org/publicdomain/zero/1.0/"
AUTHOR = "Poly Haven contributors"
FETCHED = "2026-12-18"

JSON_CHUNK = 0x4E4F534A
BIN_CHUNK = 0x004E4942

#: Props chosen for a dense Chongqing CBD street/podium kit. Poly Haven has no
#: high-rise massing models (see the evaluation in ../../SOURCE_CATALOG.md), so
#: these are the facade/street-level pieces massing geometry cannot supply.
MODELS = [
    {
        "id": "exterior_aircon_unit",
        "upstream_id": "exterior_aircon_unit",
        "kind": "facade_prop",
        "use": "wall-mounted AC condensers, stacked on residential facades",
        "target_extent_m": 0.9,
    },
    {
        "id": "modular_fire_escape",
        "kind": "facade_kit",
        "upstream_id": "modular_fire_escape",
        "use": "external fire escape, Chongqing hillside stair access",
        "target_extent_m": 4.0,
    },
    {
        "id": "rollershutter_door",
        "kind": "street_prop",
        "upstream_id": "rollershutter_door",
        "use": "podium shop shutters, market frontage",
        "target_extent_m": 3.0,
    },
    {
        "id": "utility_box_01",
        "kind": "street_prop",
        "upstream_id": "utility_box_01",
        "use": "kerbside utility cabinet",
        "target_extent_m": 1.2,
    },
    {
        "id": "concrete_road_barrier",
        "kind": "street_prop",
        "upstream_id": "concrete_road_barrier",
        "use": "road works barrier, ramp closures",
        "target_extent_m": 2.4,
    },
]

TEXTURE_EDGE = 512


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: str) -> str:
    with open(path, "rb") as handle:
        return sha256_bytes(handle.read())


def http_get(url: str) -> bytes:
    request = urllib.request.Request(
        url, headers={"User-Agent": "GTCSA-art-toolchain/1.0 (Chongqing CBD source pass)"}
    )
    with urllib.request.urlopen(request, timeout=240) as response:
        return response.read()


# ---------------------------------------------------------------------------
# glTF accessor helpers
# ---------------------------------------------------------------------------

COMPONENT = {5120: ("b", 1), 5121: ("B", 1), 5122: ("h", 2),
             5123: ("H", 2), 5125: ("I", 4), 5126: ("f", 4)}
NCOMP = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}


def read_accessor(doc: dict, binary: bytes, index: int) -> list[tuple]:
    acc = doc["accessors"][index]
    view = doc["bufferViews"][acc["bufferView"]]
    fmt, size = COMPONENT[acc["componentType"]]
    ncomp = NCOMP[acc["type"]]
    stride = view.get("byteStride") or size * ncomp
    base = view.get("byteOffset", 0) + acc.get("byteOffset", 0)
    unpack = struct.Struct("<" + fmt * ncomp).unpack_from
    return [unpack(binary, base + i * stride) for i in range(acc["count"])]


def append_bytes(binary: bytearray, data: bytes) -> tuple[int, int]:
    while len(binary) % 4:
        binary.append(0)
    offset = len(binary)
    binary.extend(data)
    return offset, len(data)


def generate_tangents(doc: dict, binary: bytearray, prim: dict) -> None:
    """Add a float VEC4 TANGENT accessor to one primitive (per-vertex accumulation)."""
    attrs = prim["attributes"]
    positions = read_accessor(doc, bytes(binary), attrs["POSITION"])
    normals = read_accessor(doc, bytes(binary), attrs["NORMAL"])
    uvs = read_accessor(doc, bytes(binary), attrs["TEXCOORD_0"])
    if prim.get("indices") is not None:
        indices = [v[0] for v in read_accessor(doc, bytes(binary), prim["indices"])]
    else:
        indices = list(range(len(positions)))

    tan1 = [[0.0, 0.0, 0.0] for _ in positions]
    tan2 = [[0.0, 0.0, 0.0] for _ in positions]
    for tri in range(0, len(indices) - 2, 3):
        i0, i1, i2 = indices[tri], indices[tri + 1], indices[tri + 2]
        p0, p1, p2 = positions[i0], positions[i1], positions[i2]
        w0, w1, w2 = uvs[i0], uvs[i1], uvs[i2]
        e1 = (p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2])
        e2 = (p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2])
        du1, dv1 = w1[0] - w0[0], w1[1] - w0[1]
        du2, dv2 = w2[0] - w0[0], w2[1] - w0[1]
        det = du1 * dv2 - du2 * dv1
        if abs(det) < 1e-12:
            continue
        r = 1.0 / det
        sdir = ((e1[0] * dv2 - e2[0] * dv1) * r,
                (e1[1] * dv2 - e2[1] * dv1) * r,
                (e1[2] * dv2 - e2[2] * dv1) * r)
        tdir = ((e2[0] * du1 - e1[0] * du2) * r,
                (e2[1] * du1 - e1[1] * du2) * r,
                (e2[2] * du1 - e1[2] * du2) * r)
        for idx in (i0, i1, i2):
            for axis in range(3):
                tan1[idx][axis] += sdir[axis]
                tan2[idx][axis] += tdir[axis]

    payload = bytearray()
    for i, normal in enumerate(normals):
        nx, ny, nz = normal
        tx, ty, tz = tan1[i]
        dot = nx * tx + ny * ty + nz * tz
        tx, ty, tz = tx - nx * dot, ty - ny * dot, tz - nz * dot
        length = (tx * tx + ty * ty + tz * tz) ** 0.5
        if length < 1e-8:
            # Degenerate UVs: pick any tangent orthogonal to the normal.
            tx, ty, tz = (1.0, 0.0, 0.0) if abs(nx) < 0.9 else (0.0, 1.0, 0.0)
            dot = nx * tx + ny * ty + nz * tz
            tx, ty, tz = tx - nx * dot, ty - ny * dot, tz - nz * dot
            length = (tx * tx + ty * ty + tz * tz) ** 0.5 or 1.0
        tx, ty, tz = tx / length, ty / length, tz / length
        ux, uy, uz = tan2[i]
        w = -1.0 if (nx * (uy * tz - uz * ty) + ny * (uz * tx - ux * tz)
                     + nz * (ux * ty - uy * tx)) < 0.0 else 1.0
        payload.extend(struct.pack("<4f", tx, ty, tz, w))

    offset, length = append_bytes(binary, bytes(payload))
    doc["bufferViews"].append({"buffer": 0, "byteOffset": offset, "byteLength": length})
    doc["accessors"].append({
        "buffer": 0,
        "bufferView": len(doc["bufferViews"]) - 1,
        "componentType": 5126,
        "count": len(normals),
        "type": "VEC4",
    })
    attrs["TANGENT"] = len(doc["accessors"]) - 1


# ---------------------------------------------------------------------------
# Fetch + pack
# ---------------------------------------------------------------------------


def fetch_asset(entry: dict, cache_dir: str | None) -> tuple[dict, dict[str, bytes], dict]:
    files = json.loads(http_get(FILES_API.format(asset=entry["upstream_id"])).decode("utf-8"))
    node = files.get("gltf", {}).get("1k", {}).get("gltf")
    if node is None:
        raise SystemExit(f"{entry['upstream_id']}: no 1k gltf export on Poly Haven")

    if cache_dir:
        os.makedirs(cache_dir, exist_ok=True)
    sources: dict[str, bytes] = {}
    provenance: dict[str, dict] = {}

    def grab(name: str, url: str) -> None:
        data = http_get(url)
        sources[name] = data
        provenance[name] = {"url": url, "bytes": len(data), "sha256": sha256_bytes(data)}
        if cache_dir:
            flat = os.path.basename(name)
            with open(os.path.join(cache_dir, flat), "wb") as handle:
                handle.write(data)

    grab(f"{entry['upstream_id']}.gltf", node["url"])
    for name, info in node.get("include", {}).items():
        grab(name, info["url"])
    doc = json.loads(sources[f"{entry['upstream_id']}.gltf"].decode("utf-8"))
    return doc, sources, provenance


def pack_glb(entry: dict, doc: dict, sources: dict[str, bytes]) -> tuple[bytes, dict]:
    binary = bytearray()

    uri_to_name = {os.path.basename(name): name for name in sources}

    # 1. base buffer (single .bin on all Poly Haven exports)
    buffers = doc.get("buffers", [])
    if len(buffers) != 1:
        raise SystemExit(f"{entry['upstream_id']}: expected one buffer, found {len(buffers)}")
    bin_name = os.path.basename(buffers[0]["uri"])
    binary.extend(sources[uri_to_name[bin_name]])
    doc["buffers"] = [{"byteLength": len(binary)}]

    # 2. images: decode, downscale, re-encode PNG, embed as bufferView
    image_stats = []
    for i, image in enumerate(doc.get("images", [])):
        uri = image.get("uri")
        if uri is None:
            image_stats.append({"index": i, "embedded": "already"})
            continue
        data = sources[uri_to_name[os.path.basename(uri)]]
        source = Image.open(io.BytesIO(data))
        mode = "RGBA" if (source.mode == "RGBA" or "A" in source.getbands()) else "RGB"
        source = source.convert(mode)
        if max(source.size) > TEXTURE_EDGE:
            scale = TEXTURE_EDGE / float(max(source.size))
            source = source.resize(
                (max(1, round(source.width * scale)), max(1, round(source.height * scale))),
                Image.LANCZOS,
            )
        png = io.BytesIO()
        source.save(png, format="PNG", optimize=True)
        payload = png.getvalue()
        offset, length = append_bytes(binary, payload)
        doc["bufferViews"].append({"buffer": 0, "byteOffset": offset, "byteLength": length})
        image.pop("uri", None)
        image["bufferView"] = len(doc["bufferViews"]) - 1
        image["mimeType"] = "image/png"
        image_stats.append({"index": i, "width": source.width, "height": source.height,
                            "png_bytes": len(payload)})

    # 3. guarantee the validator's material contract: baseColor + metallicRoughness
    if not doc.get("samplers"):
        doc["samplers"] = [{"magFilter": 9729, "minFilter": 9987, "wrapS": 10497, "wrapT": 10497}]
    if "textures" not in doc:
        doc["textures"] = []

    def white_texture() -> int:
        png = Image.new("RGB", (1, 1), (255, 255, 255))
        buffer = io.BytesIO()
        png.save(buffer, format="PNG")
        payload = buffer.getvalue()
        offset, length = append_bytes(binary, payload)
        doc["bufferViews"].append({"buffer": 0, "byteOffset": offset, "byteLength": length})
        doc["images"].append({"bufferView": len(doc["bufferViews"]) - 1,
                              "mimeType": "image/png"})
        doc["textures"].append({"sampler": 0, "source": len(doc["images"]) - 1})
        return len(doc["textures"]) - 1

    for material in doc.get("materials", []):
        pbr = material.setdefault("pbrMetallicRoughness", {})
        if "baseColorTexture" not in pbr:
            pbr["baseColorTexture"] = {"index": white_texture(), "texCoord": 0}
            pbr.setdefault("baseColorFactor", [0.8, 0.8, 0.8, 1.0])
        if "metallicRoughnessTexture" not in pbr:
            pbr["metallicRoughnessTexture"] = {"index": white_texture(), "texCoord": 0}

    # 4. tangents for every primitive the engine will shade
    generated = 0
    for mesh in doc.get("meshes", []):
        for prim in mesh.get("primitives", []):
            attrs = prim.get("attributes", {})
            if prim.get("material") is None:
                continue
            if all(key in attrs for key in ("POSITION", "NORMAL", "TEXCOORD_0")) \
                    and "TANGENT" not in attrs:
                generate_tangents(doc, binary, prim)
                generated += 1

    # 5. GLB container
    while len(binary) % 4:
        binary.append(0)
    json_bytes = json.dumps(doc, separators=(",", ":")).encode("utf-8")
    while len(json_bytes) % 4:
        json_bytes += b" "
    total = 12 + 8 + len(json_bytes) + 8 + len(binary)
    glb = bytearray()
    glb.extend(struct.pack("<III", 0x46546C67, 2, total))
    glb.extend(struct.pack("<II", len(json_bytes), JSON_CHUNK))
    glb.extend(json_bytes)
    glb.extend(struct.pack("<II", len(binary), BIN_CHUNK))
    glb.extend(binary)
    return bytes(glb), {
        "tangents_generated": generated,
        "images": image_stats,
        "glb_bytes": len(glb),
    }


def glb_census(glb: bytes) -> dict:
    json_len, _ = struct.unpack_from("<II", glb, 12)
    doc = json.loads(glb[20:20 + json_len].decode("utf-8"))
    tris = 0
    verts = 0
    for mesh in doc.get("meshes", []):
        for prim in mesh.get("primitives", []):
            attrs = prim.get("attributes", {})
            if "POSITION" in attrs:
                verts += doc["accessors"][attrs["POSITION"]]["count"]
            if prim.get("indices") is not None:
                tris += doc["accessors"][prim["indices"]]["count"] // 3
    return {
        "meshes": len(doc.get("meshes", [])),
        "primitives": sum(len(m.get("primitives", [])) for m in doc.get("meshes", [])),
        "materials": len(doc.get("materials", [])),
        "vertices": verts,
        "triangles": tris,
        "images": len(doc.get("images", [])),
    }


def build(only: set[str] | None, cache_dir: str | None) -> int:
    os.makedirs(OUT_ROOT, exist_ok=True)
    produced = []
    for entry in MODELS:
        if only and entry["id"] not in only:
            continue
        print(f"fetching {entry['id']} <- polyhaven:{entry['upstream_id']}")
        doc, sources, provenance = fetch_asset(entry, cache_dir)
        glb, pack_stats = pack_glb(entry, doc, sources)
        out_dir = os.path.join(OUT_ROOT, entry["id"])
        os.makedirs(out_dir, exist_ok=True)
        out_path = os.path.join(out_dir, f"{entry['id']}.glb")
        with open(out_path, "wb") as handle:
            handle.write(glb)
        census = glb_census(glb)
        produced.append({
            "id": entry["id"],
            "kind": entry["kind"],
            "use": entry["use"],
            "upstream_id": entry["upstream_id"],
            "upstream_url": f"https://polyhaven.com/a/{entry['upstream_id']}",
            "license": LICENCE,
            "license_url": LICENCE_URL,
            "author": AUTHOR,
            "fetched": FETCHED,
            "file": f"map_sources/chongqing/models/{entry['id']}/{entry['id']}.glb",
            "bytes": len(glb),
            "sha256": sha256_bytes(glb),
            "target_extent_m": entry["target_extent_m"],
            "conversion": {
                "container": "GLB (JSON + BIN, embedded PNG images)",
                "texture_edge": TEXTURE_EDGE,
                "tangents_generated": pack_stats["tangents_generated"],
                "image_count": len(pack_stats["images"]),
                "notes": "external .bin/JPG packed in; TANGENT added where missing",
            },
            "census": census,
            "source_files": provenance,
        })
        print(f"  {census['triangles']} tris, {census['vertices']} verts, {len(glb) / 1024:.0f} KiB")

    if os.path.isfile(MANIFEST):
        with open(MANIFEST, "r", encoding="utf-8") as handle:
            previous = {model["id"]: model for model in json.load(handle)["models"]}
    else:
        previous = {}
    for model in produced:
        previous[model["id"]] = model

    manifest = {
        "schema_version": 1,
        "namespace": "map_sources/chongqing/models",
        "generated_by": "map_sources/chongqing/tools/fetch_models.py",
        "note": (
            "Poly Haven CC0 props converted to engine-ready GLB. These are "
            "street/podium kit pieces; CBD high-rise massing comes from the "
            "OSM footprint extrusion in build_massing.py."
        ),
        "models": [previous[key] for key in sorted(previous)],
    }
    with open(MANIFEST, "w", encoding="utf-8") as handle:
        json.dump(manifest, handle, indent=2)
    return 0


def check() -> int:
    if not os.path.isfile(MANIFEST):
        print(f"missing manifest {MANIFEST}")
        return 1
    with open(MANIFEST, "r", encoding="utf-8") as handle:
        manifest = json.load(handle)
    problems = 0
    for model in manifest["models"]:
        path = os.path.join(ROOT, model["file"])
        if not os.path.isfile(path):
            print(f"MISSING {path}")
            problems += 1
        elif sha256_file(path) != model["sha256"]:
            print(f"HASH MISMATCH {path}")
            problems += 1
    print(f"checked {len(manifest['models'])} models, {problems} problems")
    return 1 if problems else 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="verify recorded hashes only")
    parser.add_argument("--only", action="append", default=None)
    parser.add_argument("--cache", default=None)
    args = parser.parse_args()
    if args.check:
        return check()
    return build(set(args.only) if args.only else None, args.cache)


if __name__ == "__main__":
    raise SystemExit(main())
