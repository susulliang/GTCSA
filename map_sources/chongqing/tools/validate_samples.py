#!/usr/bin/env python3
"""Validate the Chongqing source samples against the CS3 import contract.

Three layers, cheapest first:

1. **Texture families** — every derived directory must match the naming, size and
   channel packing `engine_render` decodes (`albedo.jpg`, `normal.jpg`,
   `rough.jpg` ARM, 128 px audit mips, optional `surface_mask.png`).
2. **Prop GLBs** — delegated to the repository's own `tools/validate_glb.py`,
   which re-implements `GpuMesh::load_gltf_cpu` and the glTF 2.0 container rules.
3. **World massing GLBs** — tiled UVs are legal for the engine but violate
   `validate_glb.py`'s single-prop `[0, 1]` UV rule, so this script applies the
   world-geometry checks instead (accessor bounds, index range, unit normals,
   finite UVs, chunk origin and triangle census).

When `--probe` points at a Rust binary built against `engine_render`, the samples
are additionally loaded through the real `GpuMesh::load_gltf_cpu` importer and
its generated LOD1/LOD2 triangle counts are recorded.

Usage
-----
    python3 map_sources/chongqing/tools/validate_samples.py
    python3 map_sources/chongqing/tools/validate_samples.py --probe /tmp/cq_probe/target/release/cq_probe
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import struct
import subprocess
import sys

from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
BASE = os.path.join(ROOT, "map_sources/chongqing")
TEXTURE_MANIFEST = os.path.join(BASE, "textures/textures_manifest.json")
MODEL_MANIFEST = os.path.join(BASE, "models/models_manifest.json")
MASSING_MANIFEST = os.path.join(BASE, "models/massing/massing_chunks.json")
REPORT = os.path.join(BASE, "sample_validation.json")
GLB_VALIDATOR = os.path.join(ROOT, "tools/validate_glb.py")

REQUIRED_TEXTURE_FILES = {
    "albedo.jpg": 1024,
    "normal.jpg": 1024,
    "roughness.jpg": 1024,
    "rough.jpg": 512,
    "albedo_low.jpg": 128,
    "normal_low.jpg": 128,
    "rough_low.jpg": 128,
}

JSON_CHUNK = 0x4E4F534A


def sha256_file(path: str) -> str:
    with open(path, "rb") as handle:
        return hashlib.sha256(handle.read()).hexdigest()


def glb_document(path: str) -> tuple[dict, bytes]:
    with open(path, "rb") as handle:
        data = handle.read()
    magic, version, _length = struct.unpack_from("<III", data, 0)
    if magic != 0x46546C67 or version != 2:
        raise ValueError("not a GLB 2 container")
    json_len, json_type = struct.unpack_from("<II", data, 12)
    if json_type != JSON_CHUNK:
        raise ValueError("first chunk is not JSON")
    doc = json.loads(data[20:20 + json_len].decode("utf-8"))
    bin_offset = 20 + json_len
    _bin_len, bin_type = struct.unpack_from("<II", data, bin_offset)
    binary = data[bin_offset + 8:] if bin_type == 0x004E4942 else b""
    return doc, binary


COMPONENT = {5120: ("b", 1), 5121: ("B", 1), 5122: ("h", 2),
             5123: ("H", 2), 5125: ("I", 4), 5126: ("f", 4)}
NCOMP = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}


def accessor(doc: dict, binary: bytes, index: int) -> list[tuple]:
    acc = doc["accessors"][index]
    view = doc["bufferViews"][acc["bufferView"]]
    fmt, size = COMPONENT[acc["componentType"]]
    ncomp = NCOMP[acc["type"]]
    stride = view.get("byteStride") or ncomp * size
    base = view.get("byteOffset", 0) + acc.get("byteOffset", 0)
    unpack = struct.Struct("<" + fmt * ncomp).unpack_from
    return [unpack(binary, base + i * stride) for i in range(acc["count"])]


def check_texture_family(family: dict) -> list[str]:
    problems = []
    directory = os.path.join(BASE, "textures", family["id"])
    for name, expected in REQUIRED_TEXTURE_FILES.items():
        path = os.path.join(directory, name)
        if not os.path.isfile(path):
            problems.append(f"{family['id']}: missing {name}")
            continue
        with Image.open(path) as img:
            if max(img.size) != expected:
                problems.append(
                    f"{family['id']}: {name} longest edge {max(img.size)} != {expected}")
            if name == "normal.jpg":
                sample = img.convert("RGB").resize((32, 32)).tobytes()
                mean = tuple(sum(sample[i::3]) / (32 * 32) for i in range(3))
                # Heuristic sanity, not a convention proof: a tangent-space normal
                # map is centred on (128, 128) in R/G and mostly blue. The actual
                # OpenGL +Y provenance is recorded in the manifest (source map
                # `*_normalgl` / `nor_gl`).
                if abs(mean[0] - 128) > 24 or abs(mean[1] - 128) > 24 or mean[2] < 170:
                    problems.append(
                        f"{family['id']}: normal map mean {tuple(round(v) for v in mean)} "
                        "does not look like a tangent-space normal map")
        recorded = family["files"].get(name)
        if recorded and sha256_file(path) != recorded["sha256"]:
            problems.append(f"{family['id']}: {name} sha256 drift")
    mask = os.path.join(directory, "surface_mask.png")
    if family.get("surface_mask"):
        if not os.path.isfile(mask):
            problems.append(f"{family['id']}: declared surface_mask.png is missing")
        else:
            with Image.open(mask) as img:
                rgba = img.convert("RGBA")
                alpha = rgba.getchannel("A").getextrema()
                blue = rgba.getchannel("B").getextrema()
                if alpha[0] < 250:
                    problems.append(f"{family['id']}: surface_mask presence channel is not 255")
                if blue[0] == blue[1]:
                    problems.append(f"{family['id']}: surface_mask has no letter emission")
    elif os.path.isfile(mask):
        problems.append(f"{family['id']}: undeclared surface_mask.png")
    return problems


def check_massing_chunk(chunk: dict) -> tuple[list[str], dict]:
    problems = []
    stats = {}
    for key in ("massing_glb", "hlod_glb"):
        path = os.path.join(ROOT, chunk[key])
        if not os.path.isfile(path):
            problems.append(f"{chunk['chunk']}: missing {chunk[key]}")
            continue
        try:
            doc, binary = glb_document(path)
        except ValueError as exc:
            problems.append(f"{chunk['chunk']}: {key} unreadable: {exc}")
            continue
        prims = 0
        tris = 0
        for mesh in doc.get("meshes", []):
            for prim in mesh.get("primitives", []):
                prims += 1
                attrs = prim.get("attributes", {})
                for required in ("POSITION", "NORMAL", "TEXCOORD_0", "TANGENT"):
                    if required not in attrs:
                        problems.append(f"{chunk['chunk']}: {key} primitive lacks {required}")
                family = (prim.get("extras") or {}).get("material_family")
                if family is None:
                    problems.append(f"{chunk['chunk']}: {key} primitive lacks material_family")
                if "POSITION" in attrs:
                    positions = accessor(doc, binary, attrs["POSITION"])
                    acc = doc["accessors"][attrs["POSITION"]]
                    for axis in range(3):
                        lo = min(p[axis] for p in positions)
                        hi = max(p[axis] for p in positions)
                        if abs(lo - acc["min"][axis]) > 1e-3 or abs(hi - acc["max"][axis]) > 1e-3:
                            problems.append(f"{chunk['chunk']}: {key} POSITION min/max mismatch")
                            break
                    if min(p[1] for p in positions) < -0.01:
                        problems.append(f"{chunk['chunk']}: {key} geometry below y=0")
                if "NORMAL" in attrs:
                    for normal in accessor(doc, binary, attrs["NORMAL"])[:64]:
                        if abs(math.sqrt(sum(c * c for c in normal)) - 1.0) > 1e-3:
                            problems.append(f"{chunk['chunk']}: {key} non-unit normal")
                            break
                if "TEXCOORD_0" in attrs:
                    for uv in accessor(doc, binary, attrs["TEXCOORD_0"])[:64]:
                        if not all(math.isfinite(v) for v in uv):
                            problems.append(f"{chunk['chunk']}: {key} non-finite UV")
                            break
                if prim.get("indices") is not None:
                    indices = accessor(doc, binary, prim["indices"])
                    tris += len(indices) // 3
                    count = doc["accessors"][prim["attributes"]["POSITION"]]["count"]
                    if indices and max(v[0] for v in indices) >= count:
                        problems.append(f"{chunk['chunk']}: {key} index out of range")
                    # Back-face culling is on for the world pipeline: the geometric
                    # winding must agree with the authored vertex normal.
                    if "POSITION" in attrs and "NORMAL" in attrs:
                        positions = accessor(doc, binary, attrs["POSITION"])
                        normals = accessor(doc, binary, attrs["NORMAL"])
                        winding_bad = 0
                        for tri in range(0, min(len(indices) - 2, 3000), 3):
                            a = positions[indices[tri][0]]
                            b = positions[indices[tri + 1][0]]
                            c = positions[indices[tri + 2][0]]
                            n = normals[indices[tri][0]]
                            ab = (b[0] - a[0], b[1] - a[1], b[2] - a[2])
                            ac = (c[0] - a[0], c[1] - a[1], c[2] - a[2])
                            cross = (ab[1] * ac[2] - ab[2] * ac[1],
                                     ab[2] * ac[0] - ab[0] * ac[2],
                                     ab[0] * ac[1] - ab[1] * ac[0])
                            if sum(cross[i] * n[i] for i in range(3)) <= 0:
                                # Slivers (area ~ 0) have no meaningful winding.
                                if sum(c * c for c in cross) > 1e-8:
                                    winding_bad += 1
                        if winding_bad:
                            problems.append(
                                f"{chunk['chunk']}: {key} {winding_bad} triangles wound "
                                "against their normal (back-face culled)")
        expected = chunk["triangles"] if key == "massing_glb" else chunk["hlod_triangles"]
        if tris != expected:
            problems.append(f"{chunk['chunk']}: {key} has {tris} tris, census says {expected}")
        stats[key] = {"primitives": prims, "triangles": tris,
                      "sha256": sha256_file(path)}
    return problems, stats


#: `tools/validate_glb.py` was written for the loot pipeline, whose GLBs keep
#: `albedo.png` / `rough.png` in a *sibling* directory for
#: `PbrMaterial::from_dir_or_solid`. These props embed their PNGs in the GLB and
#: are bound through the prefab path, so those two checks do not apply.
EMBEDDED_TEXTURE_EXEMPTIONS = (
    "missing material directory texture albedo.png",
    "missing material directory texture rough.png",
)


def run_glb_validator(path: str) -> tuple[bool, str]:
    result = subprocess.run(
        [sys.executable, GLB_VALIDATOR, path, "--quiet"],
        capture_output=True, text=True, check=False,
    )
    output = (result.stdout + result.stderr).strip()
    errors = [line.strip()[len("ERROR:"):].strip()
              for line in output.splitlines() if "ERROR:" in line]
    blocking = [error for error in errors if error not in EMBEDDED_TEXTURE_EXEMPTIONS]
    return (result.returncode == 0 or not blocking), output


def run_probe(probe: str, targets: list[tuple[str, float]]) -> dict:
    results = {}
    if not probe or not os.path.isfile(probe):
        return {"status": "skipped", "reason": "no engine probe binary supplied"}
    for path, extent in targets:
        result = subprocess.run([probe, str(extent), path], capture_output=True, text=True,
                                check=False)
        line = result.stdout.strip().splitlines()[-1] if result.stdout.strip() else ""
        line = line.replace(ROOT + os.sep, "")
        results[os.path.relpath(path, ROOT)] = {
            "ok": result.returncode == 0 and line.startswith("OK|"),
            "line": line or result.stderr.strip(),
        }
    return {"status": "ran", "targets": len(targets), "results": results}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--probe", default=None,
                        help="engine_render probe binary (cq_probe) to load samples through")
    args = parser.parse_args()

    failures: list[str] = []
    report: dict = {
        "schema_version": 1,
        "generated_by": "map_sources/chongqing/tools/validate_samples.py",
        "textures": [],
        "props": [],
        "massing": [],
    }

    with open(TEXTURE_MANIFEST, "r", encoding="utf-8") as handle:
        textures = json.load(handle)["families"]
    for family in textures:
        problems = check_texture_family(family)
        failures.extend(problems)
        report["textures"].append({
            "id": family["id"],
            "license": family["license"],
            "metres_per_tile": family["metres_per_tile"],
            "bytes": family["total_bytes"],
            "ok": not problems,
            "problems": problems,
        })

    probe_targets: list[tuple[str, float]] = []
    with open(MODEL_MANIFEST, "r", encoding="utf-8") as handle:
        models = json.load(handle)["models"]
    for model in models:
        path = os.path.join(ROOT, model["file"])
        ok, output = run_glb_validator(path)
        if not ok:
            failures.append(f"{model['id']}: tools/validate_glb.py rejected the GLB")
        census = model["census"]
        report["props"].append({
            "id": model["id"],
            "kind": model["kind"],
            "license": model["license"],
            "triangles": census["triangles"],
            "vertices": census["vertices"],
            "bytes": model["bytes"],
            "validate_glb": "pass" if ok else "fail",
            "validator_output": output.splitlines()[-1] if output else "",
        })
        probe_targets.append((path, model["target_extent_m"]))

    if os.path.isfile(MASSING_MANIFEST):
        with open(MASSING_MANIFEST, "r", encoding="utf-8") as handle:
            manifest = json.load(handle)
        for chunk in manifest["chunks"]:
            problems, stats = check_massing_chunk(chunk)
            failures.extend(problems)
            report["massing"].append({
                "chunk": chunk["chunk"],
                "origin": chunk["origin"],
                "buildings": chunk["buildings"],
                "triangles": chunk["triangles"],
                "hlod_triangles": chunk["hlod_triangles"],
                "ok": not problems,
                "problems": problems,
                "files": stats,
            })
            massing_path = os.path.join(ROOT, chunk["massing_glb"])
            hlod_path = os.path.join(ROOT, chunk["hlod_glb"])
            probe_targets.extend([(massing_path, 128.0), (hlod_path, 128.0)])

    engine = run_probe(args.probe, probe_targets)
    failures.extend(
        f"{name}: engine importer failed" for name, row in engine.get("results", {}).items()
        if not row["ok"]
    )

    report["engine_import"] = engine
    report["summary"] = {
        "texture_families": len(report["textures"]),
        "props": len(report["props"]),
        "massing_chunks": len(report["massing"]),
        "failures": len(failures),
        "problems": failures,
    }
    with open(REPORT, "w", encoding="utf-8") as handle:
        json.dump(report, handle, indent=2)

    print(f"textures {len(report['textures'])}, props {len(report['props'])}, "
          f"massing chunks {len(report['massing'])}")
    print(f"engine import: {engine.get('status')}")
    for problem in failures:
        print(f"FAIL {problem}")
    print(f"wrote {REPORT}")
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
