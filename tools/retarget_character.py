#!/usr/bin/env python3
"""Retarget a rigged humanoid glTF/GLB onto CS3's 17-bone character skeleton.

CS3's runtime (`crates/GTCSA/src/character_rig.rs`) expects a very specific
skeleton: exactly 17 joints with identity rest rotations, one skinned mesh,
one material, JOINTS_0 (u8) + WEIGHTS_0 (f32). Source packs (e.g. Quaternius
Ultimate Modular Men/Women, CC0) ship 40-50 joints, several meshes/skins and
flat per-material colors, so they cannot be loaded directly.

This tool:
  * bakes every skinned primitive of every mesh into bind-pose world space,
  * remaps source joint weights onto the 17 CS3 bones (fingers -> hand,
    shoulders -> upper arm, abdomen/torso -> spine, toes -> foot),
  * normalizes the character to 1.80 m with feet on y=0,
  * bakes the source material baseColor/metallic/roughness into tiny palette
    textures so the single-material CS3 pipeline keeps per-part colors,
  * writes a single-primitive GLB with 17 identity-rotation joints, IBMs and
    a palette PBR material.

Unrigged photogrammetry scans (a single static mesh with no skin) can be
auto-rigged instead: the scan is welded at UV-seam splits, adaptively
decimated, given a synthesized 17-bone skeleton, procedural capsule weights
and an authored palette PBR (see `--autorig`).

Usage:
  python3 tools/retarget_character.py <input.glb> <output_rigged.glb> \
      [--name NAME] [--drop-mesh Sword] [--feet-y 0.095]
  python3 tools/retarget_character.py <scan.glb> assets/characters/silver_fox/silver_fox.glb \
      --name silver_fox --autorig --palette tools/palettes/silver_fox.json

No third-party Python packages are required.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import struct
import zlib

# ---------------------------------------------------------------------------
# CS3 canonical skeleton (must match BONE_* constants in character_rig.rs)
# ---------------------------------------------------------------------------
BONE_NAMES = [
    "Hips",
    "Spine",
    "Chest",
    "Neck",
    "Head",
    "UpperArmL",
    "ForeArmL",
    "HandL",
    "UpperArmR",
    "ForeArmR",
    "HandR",
    "ThighL",
    "ShinL",
    "ThighR",
    "ShinR",
    "FootL",
    "FootR",
]
BONE_PARENT = [
    None,  # Hips
    0,     # Spine
    1,     # Chest
    2,     # Neck
    3,     # Head
    2,     # UpperArmL
    5,     # ForeArmL
    6,     # HandL
    2,     # UpperArmR
    8,     # ForeArmR
    9,     # HandR
    0,     # ThighL
    11,    # ShinL
    0,     # ThighR
    13,    # ShinR
    12,    # FootL
    14,    # FootR
]

FINGER_PREFIXES = ("index", "middle", "ring", "pinky", "thumb")

# When several source joints collapse onto one CS3 bone, keep the joint that
# best represents that bone (lower score wins).  This matters for the Hips
# (pack rigs also expose a ground-level Root) and the spine (Abdomen/Torso).
NAME_PRIORITY = {
    "hips": 0, "pelvis": 1, "body": 2, "root": 3,
    "torso": 0, "spine": 1, "spine1": 1, "abdomen": 2, "spine2": 3,
    "chest": 0,
    "neck": 0,
    "head": 0, "head_end": 5,
    "upperarm.l": 0, "shoulder.l": 5, "arm.l": 3,
    "forearm.l": 0, "lowerarm.l": 1, "elbow.l": 3,
    "hand.l": 0, "wrist.l": 2,
    "upperarm.r": 0, "shoulder.r": 5, "arm.r": 3,
    "forearm.r": 0, "lowerarm.r": 1, "elbow.r": 3,
    "hand.r": 0, "wrist.r": 2,
    "thigh.l": 0, "upperleg.l": 1, "leg.l": 3,
    "shin.l": 0, "lowerleg.l": 1, "calf.l": 2, "knee.l": 3,
    "thigh.r": 0, "upperleg.r": 1, "leg.r": 3,
    "shin.r": 0, "lowerleg.r": 1, "calf.r": 2, "knee.r": 3,
    "foot.l": 0, "toe.l": 5, "foot_end.l": 6, "toe_end.l": 6, "pt.l": 4,
    "foot.r": 0, "toe.r": 5, "foot_end.r": 6, "toe_end.r": 6, "pt.r": 4,
}

# Source-name -> canonical bone index. Names are lower-cased first.
NAME_MAP = {
    "root": 0,
    "body": 0,
    "hips": 0,
    "pelvis": 0,
    "abdomen": 1,
    "torso": 1,
    "spine": 1,
    "spine1": 1,
    "spine2": 2,
    "chest": 2,
    "neck": 3,
    "head": 4,
    "head_end": 4,
    "shoulder.l": 5,
    "upperarm.l": 5,
    "arm.l": 5,
    "lowerarm.l": 6,
    "forearm.l": 6,
    "elbow.l": 6,
    "hand.l": 7,
    "wrist.l": 7,
    "shoulder.r": 8,
    "upperarm.r": 8,
    "arm.r": 8,
    "lowerarm.r": 9,
    "forearm.r": 9,
    "elbow.r": 9,
    "hand.r": 10,
    "wrist.r": 10,
    "upperleg.l": 11,
    "thigh.l": 11,
    "leg.l": 11,
    "lowerleg.l": 12,
    "shin.l": 12,
    "calf.l": 12,
    "knee.l": 12,
    "upperleg.r": 13,
    "thigh.r": 13,
    "leg.r": 13,
    "lowerleg.r": 14,
    "shin.r": 14,
    "calf.r": 14,
    "knee.r": 14,
    "foot.l": 15,
    "toe.l": 15,
    "toe_end.l": 15,
    "foot_end.l": 15,
    "pt.l": 15,
    "foot.r": 16,
    "toe.r": 16,
    "toe_end.r": 16,
    "foot_end.r": 16,
    "pt.r": 16,
    "weapon": 10,
}

COMPONENT = {
    5120: ("b", 1),
    5121: ("B", 1),
    5122: ("h", 2),
    5123: ("H", 2),
    5125: ("I", 4),
    5126: ("f", 4),
}
TYPE_SIZE = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}


# ---------------------------------------------------------------------------
# Small row-major 4x4 matrix helpers (translation lives in column 3)
# ---------------------------------------------------------------------------
def mat_identity():
    return [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]


def mat_mul(a, b):
    return [[sum(a[i][k] * b[k][j] for k in range(4)) for j in range(4)] for i in range(4)]


def mat_from_quat(q):
    x, y, z, w = q
    n = math.sqrt(x * x + y * y + z * z + w * w) or 1.0
    x, y, z, w = x / n, y / n, z / n, w / n
    return [
        [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w), 0.0],
        [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w), 0.0],
        [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y), 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]


def mat_from_trs(t, r, s):
    m = mat_from_quat(r)
    for i in range(3):
        for j in range(3):
            m[i][j] *= s[j]
        m[i][3] = t[i]
    return m


def mat_from_column_major(values):
    # glTF matrices are stored column-major.
    return [[values[0], values[4], values[8], values[12]],
            [values[1], values[5], values[9], values[13]],
            [values[2], values[6], values[10], values[14]],
            [values[3], values[7], values[11], values[15]]]


def mat_apply_point(m, p):
    return [m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2] + m[i][3] for i in range(3)]


def mat_apply_dir(m, v):
    return [m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2] for i in range(3)]


def vec_normalize(v):
    n = math.sqrt(v[0] * v[0] + v[1] * v[1] + v[2] * v[2])
    if n < 1e-12:
        return [0.0, 1.0, 0.0]
    return [v[0] / n, v[1] / n, v[2] / n]


# ---------------------------------------------------------------------------
# GLB container
# ---------------------------------------------------------------------------
def parse_glb(path):
    data = open(path, "rb").read()
    magic, version, total = struct.unpack_from("<III", data, 0)
    if magic != 0x46546C67 or version != 2:
        raise ValueError(f"{path}: not a glTF 2.0 GLB")
    offset = 12
    json_chunk = None
    bin_chunk = b""
    while offset < total:
        length, kind = struct.unpack_from("<II", data, offset)
        offset += 8
        payload = data[offset:offset + length]
        offset += length
        if kind == 0x4E4F534A:
            json_chunk = json.loads(payload)
        elif kind == 0x004E4942:
            bin_chunk = payload
    if json_chunk is None:
        raise ValueError(f"{path}: missing JSON chunk")
    return json_chunk, bin_chunk


def read_accessor(doc, blob, index):
    acc = doc["accessors"][index]
    view = doc["bufferViews"][acc["bufferView"]]
    fmt, csize = COMPONENT[acc["componentType"]]
    count = TYPE_SIZE[acc["type"]]
    stride = view.get("byteStride") or csize * count
    base = view.get("byteOffset", 0) + acc.get("byteOffset", 0)
    normalized = bool(acc.get("normalized"))
    out = []
    for i in range(acc["count"]):
        raw = struct.unpack_from("<" + fmt * count, blob, base + i * stride)
        if normalized and fmt in "bBhH":
            if fmt in "bB":
                raw = tuple(v / 255.0 for v in raw)
            else:
                raw = tuple(v / 65535.0 for v in raw)
        out.append(raw)
    return out


# ---------------------------------------------------------------------------
# Skeleton / weight retargeting
# ---------------------------------------------------------------------------
def build_parent_map(doc):
    parents = {}
    for i, node in enumerate(doc.get("nodes", [])):
        for child in node.get("children", []):
            parents[child] = i
    return parents


def node_world_matrices(doc):
    parents = build_parent_map(doc)
    cache = {}

    def world(idx):
        if idx in cache:
            return cache[idx]
        node = doc["nodes"][idx]
        if "matrix" in node:
            local = mat_from_column_major(node["matrix"])
        else:
            local = mat_from_trs(
                node.get("translation", [0.0, 0.0, 0.0]),
                node.get("rotation", [0.0, 0.0, 0.0, 1.0]),
                node.get("scale", [1.0, 1.0, 1.0]),
            )
        result = mat_mul(world(parents[idx]), local) if idx in parents else local
        cache[idx] = result
        return result

    return world


def build_skin_joint_map(doc, skin, source_parents):
    """Map each source joint in `skin` to a canonical CS3 bone index."""
    joints = skin["joints"]
    name_by_node = {i: n.get("name", "") for i, n in enumerate(doc["nodes"])}
    idx_by_name = {}
    for i, n in enumerate(doc["nodes"]):
        idx_by_name.setdefault(n.get("name", "").strip().lower(), i)

    def resolve(node_idx, depth=0):
        name = name_by_node.get(node_idx, "").strip().lower()
        if name in NAME_MAP:
            return NAME_MAP[name]
        if name.endswith(".l") and name.split(".")[0].rstrip("0123456789") in FINGER_PREFIXES:
            return 7
        if name.endswith(".r") and name.split(".")[0].rstrip("0123456789") in FINGER_PREFIXES:
            return 10
        if depth > 32:
            return 0
        parent = source_parents.get(node_idx)
        if parent is None:
            return 0
        return resolve(parent, depth + 1)

    return [resolve(j) for j in joints]


def material_key(doc, material_index):
    mat = doc.get("materials", [{}])[material_index] if material_index is not None else {}
    pbr = mat.get("pbrMetallicRoughness", {})
    color = pbr.get("baseColorFactor", [1.0, 1.0, 1.0, 1.0])
    metallic = float(pbr.get("metallicFactor", 1.0))
    roughness = float(pbr.get("roughnessFactor", 1.0))
    # Quaternius exports tag every flat material with the same metallic 0.4,
    # which turns skin and cloth into dull metal in a PBR renderer.  Keep
    # genuine metal accents, make everything else matte.
    name = str(mat.get("name", "")).lower()
    if any(token in name for token in ("metal", "earring", "blade", "chrome")):
        metallic = max(metallic, 0.75)
        roughness = min(roughness, 0.35)
    elif "visor" in name:
        metallic = 0.15
        roughness = 0.15
    elif "eye" in name:
        metallic = 0.0
        roughness = 0.25
    else:
        metallic = min(metallic, 0.06)
        roughness = max(roughness, 0.55)
    return (tuple(round(float(c), 6) for c in color[:4]),
            round(metallic, 6), round(roughness, 6))


def linear_to_srgb_byte(value):
    value = max(0.0, min(1.0, float(value)))
    if value <= 0.0031308:
        s = value * 12.92
    else:
        s = 1.055 * (value ** (1.0 / 2.4)) - 0.055
    return max(0, min(255, int(round(s * 255.0))))


def make_png(width, height, rgba):
    raw = bytearray()
    for y in range(height):
        raw.append(0)
        start = y * width * 4
        raw.extend(rgba[start:start + width * 4])
    compressed = zlib.compress(bytes(raw), 9)

    def chunk(tag, payload):
        return (struct.pack(">I", len(payload)) + tag + payload
                + struct.pack(">I", zlib.crc32(tag + payload) & 0xFFFFFFFF))

    return (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", compressed)
            + chunk(b"IEND", b""))


def align4(buf):
    while len(buf) % 4:
        buf.append(0)


def append_bytes(binary, data):
    align4(binary)
    offset = len(binary)
    binary.extend(data)
    return offset, len(data)


def convert(input_path, output_path, name, drop_meshes, feet_y):
    doc, blob = parse_glb(input_path)
    world = node_world_matrices(doc)
    parents = build_parent_map(doc)
    node_names = {i: n.get("name", "") for i, n in enumerate(doc["nodes"])}

    drop = {m.strip().lower() for m in drop_meshes}

    # Gather canonical joint world positions from any skin that has a known bone.
    joint_world = [None] * len(BONE_NAMES)
    joint_score = [999] * len(BONE_NAMES)

    positions = []
    normals = []
    joints_out = []
    weights_out = []
    indices = []
    vertex_material = []

    used_materials = []
    material_lookup = {}

    def palette_index(material_index):
        key = material_key(doc, material_index)
        if key not in material_lookup:
            material_lookup[key] = len(used_materials)
            used_materials.append(key)
        return material_lookup[key]

    for node_index, node in enumerate(doc["nodes"]):
        if "mesh" not in node:
            continue
        mesh = doc["meshes"][node["mesh"]]
        mesh_name = mesh.get("name", "").strip().lower()
        if mesh_name in drop:
            continue
        if "skin" not in node:
            continue
        skin = doc["skins"][node["skin"]]
        ibms = read_accessor(doc, blob, skin["inverseBindMatrices"])
        joint_nodes = skin["joints"]
        skin_mats = [mat_mul(world(jn), mat_from_column_major(ibm)) for jn, ibm in zip(joint_nodes, ibms)]
        joint_map = build_skin_joint_map(doc, skin, parents)

        for canonical, source_node in zip(joint_map, joint_nodes):
            name = node_names.get(source_node, "").strip().lower()
            score = NAME_PRIORITY.get(name, 50)
            if score < joint_score[canonical]:
                joint_world[canonical] = mat_apply_point(world(source_node), [0.0, 0.0, 0.0])
                joint_score[canonical] = score

        for prim in mesh["primitives"]:
            attrs = prim["attributes"]
            src_pos = read_accessor(doc, blob, attrs["POSITION"])
            src_nrm = read_accessor(doc, blob, attrs["NORMAL"]) if "NORMAL" in attrs else [(0.0, 1.0, 0.0)] * len(src_pos)
            src_jnt = read_accessor(doc, blob, attrs["JOINTS_0"]) if "JOINTS_0" in attrs else None
            src_wgt = read_accessor(doc, blob, attrs["WEIGHTS_0"]) if "WEIGHTS_0" in attrs else None
            src_idx = read_accessor(doc, blob, prim["indices"]) if "indices" in prim else [(i,) for i in range(len(src_pos))]

            base_vertex = len(positions)
            mat_idx = palette_index(prim.get("material", 0))

            for vi, p in enumerate(src_pos):
                wp = [0.0, 0.0, 0.0]
                wn = [0.0, 0.0, 0.0]
                acc = {}
                if src_jnt is not None and src_wgt is not None:
                    for k in range(4):
                        weight = float(src_wgt[vi][k])
                        if weight <= 0.0:
                            continue
                        source_joint = int(src_jnt[vi][k])
                        if source_joint >= len(skin_mats):
                            continue
                        sk = skin_mats[source_joint]
                        sp = mat_apply_point(sk, p)
                        sn = mat_apply_dir(sk, src_nrm[vi])
                        for c in range(3):
                            wp[c] += sp[c] * weight
                            wn[c] += sn[c] * weight
                        bone = joint_map[source_joint]
                        acc[bone] = acc.get(bone, 0.0) + weight
                else:
                    wp = list(p)
                    wn = list(src_nrm[vi])
                    acc[0] = 1.0

                if not acc:
                    acc[0] = 1.0
                ordered = sorted(acc.items(), key=lambda kv: kv[1], reverse=True)[:4]
                total = sum(w for _, w in ordered) or 1.0
                padded = ordered + [(0, 0.0)] * (4 - len(ordered))
                weights_out.append([w / total for _, w in padded])
                joints_out.append([b for b, _ in padded])
                positions.append(wp)
                normals.append(vec_normalize(wn))
                vertex_material.append(mat_idx)

            indices.extend(int(i[0]) + base_vertex for i in src_idx)

    if not positions:
        raise RuntimeError("no skinned primitives found (check --drop-mesh / source skin)")

    # Fill missing canonical bones from sensible neighbors so the FBX stays valid.
    def fallback(bone, parent_bone):
        if joint_world[bone] is None:
            base = joint_world[parent_bone] or [0.0, 0.0, 0.0]
            joint_world[bone] = [base[0], base[1] + 0.15, base[2]]

    for bone, parent in enumerate(BONE_PARENT):
        if parent is not None:
            fallback(bone, parent)

    # Normalize to 1.80 m, ground the feet and align the hips over the origin.
    min_y = min(p[1] for p in positions)
    max_y = max(p[1] for p in positions)
    height = max(max_y - min_y, 1e-4)
    scale = 1.80 / height
    hips = joint_world[0] or [0.0, 0.0, 0.0]
    center_x = hips[0]
    center_z = hips[2]

    def transform(p):
        return [(p[0] - center_x) * scale, (p[1] - min_y) * scale, (p[2] - center_z) * scale]

    positions = [transform(p) for p in positions]
    joint_world = [transform(p) for p in joint_world]

    # The AnimGraph contacts the ground with a fixed -9.5 cm sole offset below
    # the foot joint, so sit the foot joint at the canonical ankle height.
    joint_world[15][1] = feet_y
    joint_world[16][1] = feet_y

    # Parent-relative rest translations + inverse bind translations.
    local_translations = []
    for bone, parent in enumerate(BONE_PARENT):
        if parent is None:
            local = list(joint_world[bone])
        else:
            local = [joint_world[bone][i] - joint_world[parent][i] for i in range(3)]
        local_translations.append(local)

    # Palette textures: one 8x8 block per source material.
    palette_count = max(1, len(used_materials))
    palette = used_materials or [((1.0, 1.0, 1.0, 1.0), 0.0, 0.0)]
    width = palette_count * 8
    height = 8
    albedo_px = bytearray(width * height * 4)
    arm_px = bytearray(width * height * 4)
    for idx, (color, metallic, roughness) in enumerate(palette):
        r = linear_to_srgb_byte(color[0])
        g = linear_to_srgb_byte(color[1])
        b = linear_to_srgb_byte(color[2])
        rough = max(0, min(255, int(round(roughness * 255.0))))
        metal = max(0, min(255, int(round(metallic * 255.0))))
        for y in range(8):
            for x in range(idx * 8, idx * 8 + 8):
                o = (y * width + x) * 4
                albedo_px[o:o + 4] = bytes((r, g, b, 255))
                arm_px[o:o + 4] = bytes((255, rough, metal, 255))
    albedo_png = make_png(width, height, albedo_px)
    arm_png = make_png(width, height, arm_px)

    uvs = []
    for mat_idx in vertex_material:
        u = (mat_idx * 8 + 4) / width
        uvs.append((u, 0.5))

    # ------------------------------------------------------------------
    # Binary chunk
    # ------------------------------------------------------------------
    binary = bytearray()
    views = []

    def add_view(payload, target=None):
        offset, length = append_bytes(binary, payload)
        view = {"buffer": 0, "byteOffset": offset, "byteLength": length}
        if target is not None:
            view["target"] = target
        views.append(view)
        return len(views) - 1

    pos_bytes = b"".join(struct.pack("<3f", *p) for p in positions)
    nrm_bytes = b"".join(struct.pack("<3f", *n) for n in normals)
    uv_bytes = b"".join(struct.pack("<2f", *uv) for uv in uvs)
    jnt_bytes = b"".join(struct.pack("<4B", *j) for j in joints_out)
    wgt_bytes = b"".join(struct.pack("<4f", *w) for w in weights_out)
    idx_bytes = b"".join(struct.pack("<I", i) for i in indices)
    ibm_bytes = b"".join(struct.pack("<16f", *([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0,
                                               -joint_world[i][0], -joint_world[i][1], -joint_world[i][2], 1]))
                           for i in range(len(BONE_NAMES)))
    albedo_view = add_view(albedo_png)
    arm_view = add_view(arm_png)

    pos_view = add_view(pos_bytes, 34962)
    nrm_view = add_view(nrm_bytes, 34962)
    uv_view = add_view(uv_bytes, 34962)
    jnt_view = add_view(jnt_bytes, 34962)
    wgt_view = add_view(wgt_bytes, 34962)
    idx_view = add_view(idx_bytes, 34963)
    ibm_view = add_view(ibm_bytes)

    align4(binary)

    vertex_count = len(positions)
    bmin = [min(p[c] for p in positions) for c in range(3)]
    bmax = [max(p[c] for p in positions) for c in range(3)]

    accessors = [
        {"bufferView": pos_view, "componentType": 5126, "count": vertex_count, "type": "VEC3",
         "min": bmin, "max": bmax},
        {"bufferView": nrm_view, "componentType": 5126, "count": vertex_count, "type": "VEC3"},
        {"bufferView": uv_view, "componentType": 5126, "count": vertex_count, "type": "VEC2"},
        {"bufferView": jnt_view, "componentType": 5121, "count": vertex_count, "type": "VEC4"},
        {"bufferView": wgt_view, "componentType": 5126, "count": vertex_count, "type": "VEC4"},
        {"bufferView": idx_view, "componentType": 5125, "count": len(indices), "type": "SCALAR"},
        {"bufferView": ibm_view, "componentType": 5126, "count": len(BONE_NAMES), "type": "MAT4"},
    ]

    # Node hierarchy: node 0 = skinned mesh, nodes 1..17 = canonical joints.
    children = [[] for _ in BONE_NAMES]
    for bone, parent in enumerate(BONE_PARENT):
        if parent is not None:
            children[parent].append(bone + 1)
    nodes = [{"name": f"{name}_rigged", "mesh": 0, "skin": 0}]
    for bone, bone_name in enumerate(BONE_NAMES):
        node = {
            "name": bone_name,
            "translation": [round(v, 6) for v in local_translations[bone]],
        }
        if children[bone]:
            node["children"] = children[bone]
        nodes.append(node)

    gltf = {
        "asset": {"version": "2.0", "generator": "CS3_GLBRetarget"},
        "scene": 0,
        "scenes": [{"nodes": [0, 1]}],
        "nodes": nodes,
        "meshes": [{
            "name": f"{name}_rigged_mesh",
            "primitives": [{
                "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2, "JOINTS_0": 3, "WEIGHTS_0": 4},
                "indices": 5,
                "material": 0,
            }],
        }],
        "skins": [{
            "inverseBindMatrices": 6,
            "skeleton": 1,
            "joints": list(range(1, len(BONE_NAMES) + 1)),
        }],
        "materials": [{
            "name": "palette_pbr",
            "pbrMetallicRoughness": {
                "baseColorTexture": {"index": 0},
                "metallicRoughnessTexture": {"index": 1},
                "metallicFactor": 1.0,
                "roughnessFactor": 1.0,
            },
        }],
        "textures": [{"sampler": 0, "source": 0}, {"sampler": 0, "source": 1}],
        "samplers": [{"magFilter": 9729, "minFilter": 9729, "wrapS": 33071, "wrapT": 33071}],
        "images": [
            {"bufferView": albedo_view, "mimeType": "image/png"},
            {"bufferView": arm_view, "mimeType": "image/png"},
        ],
        "buffers": [{"byteLength": len(binary)}],
        "bufferViews": views,
        "accessors": accessors,
    }

    json_bytes = json.dumps(gltf, separators=(",", ":")).encode("utf-8")
    while len(json_bytes) % 4:
        json_bytes += b" "
    total_len = 12 + 8 + len(json_bytes) + 8 + len(binary)
    out = bytearray()
    out.extend(struct.pack("<III", 0x46546C67, 2, total_len))
    out.extend(struct.pack("<II", len(json_bytes), 0x4E4F534A))
    out.extend(json_bytes)
    out.extend(struct.pack("<II", len(binary), 0x004E4942))
    out.extend(binary)
    with open(output_path, "wb") as handle:
        handle.write(out)

    print(f"[retarget] {input_path} -> {output_path}")
    print(f"  verts={vertex_count} tris={len(indices) // 3} palette={len(palette)} "
          f"height={bmax[1] - bmin[1]:.3f}m size={len(out) / 1e6:.2f}MB")
    return out


# ---------------------------------------------------------------------------
# Autorig for unrigged photogrammetry scans
# ---------------------------------------------------------------------------
AUTORIG_REGIONS = ["skin", "hair", "jacket", "collar", "shirt", "pants", "shoes", "metal"]

# (x, y, z) joint centres for a 1.80 m humanoid in the CS3 bind convention,
# measured from the Silver Fox scan silhouette (arms in a relaxed A-pose).
AUTORIG_JOINTS = [
    (0.000, 0.841, 0.008),   # Hips
    (0.000, 1.019, 0.000),   # Spine
    (0.000, 1.235, -0.015),  # Chest
    (0.000, 1.489, 0.000),   # Neck
    (0.000, 1.613, 0.000),   # Head
    (0.232, 1.435, -0.046),  # UpperArmL
    (0.293, 1.134, -0.031),  # ForeArmL
    (0.363, 0.841, 0.085),   # HandL
    (-0.232, 1.435, -0.046), # UpperArmR
    (-0.293, 1.134, -0.031), # ForeArmR
    (-0.363, 0.841, 0.085),  # HandR
    (0.111, 0.826, -0.008),  # ThighL
    (0.120, 0.463, -0.039),  # ShinL
    (-0.111, 0.826, -0.008), # ThighR
    (-0.120, 0.463, -0.039), # ShinR
    (0.126, 0.095, -0.008),  # FootL
    (-0.126, 0.095, -0.008), # FootR
]

# Adaptive decimation cell size per body region (metres, 1.80 m character).
AUTORIG_CELLS = [0.018, 0.0075, 0.0075, 0.008, 0.007, 0.009]


def _seg_dist(p, a, b):
    abx, aby, abz = b[0] - a[0], b[1] - a[1], b[2] - a[2]
    apx, apy, apz = p[0] - a[0], p[1] - a[1], p[2] - a[2]
    denom = abx * abx + aby * aby + abz * abz
    t = 0.0 if denom < 1e-12 else (apx * abx + apy * aby + apz * abz) / denom
    t = max(0.0, min(1.0, t))
    dx, dy, dz = apx - abx * t, apy - aby * t, apz - abz * t
    return math.sqrt(dx * dx + dy * dy + dz * dz)


def _build_neighbors(faces, count):
    neighbors = [set() for _ in range(count)]
    for tri in faces:
        a, b, c = tri
        neighbors[a].update((b, c))
        neighbors[b].update((a, c))
        neighbors[c].update((a, b))
    return [sorted(n) for n in neighbors]


def _smooth_vec3(values, neighbors, iterations, keep):
    for _ in range(iterations):
        out = []
        for i, v in enumerate(values):
            ns = neighbors[i]
            if not ns:
                out.append(list(v))
                continue
            inv = 1.0 / len(ns)
            avg = [0.0, 0.0, 0.0]
            for j in ns:
                w = values[j]
                avg[0] += w[0]
                avg[1] += w[1]
                avg[2] += w[2]
            out.append([v[c] * keep + avg[c] * inv * (1.0 - keep) for c in range(3)])
        values = out
    return values


def _smooth_weights(weights, neighbors, iterations):
    for _ in range(iterations):
        out = []
        for i, row in enumerate(weights):
            ns = neighbors[i]
            if not ns:
                out.append(row)
                continue
            inv = 1.0 / len(ns)
            acc = [0.0] * len(row)
            for j in ns:
                other = weights[j]
                for k in range(len(row)):
                    acc[k] += other[k]
            mixed = [row[k] * 0.5 + acc[k] * inv * 0.5 for k in range(len(row))]
            total = sum(mixed) or 1.0
            out.append([v / total for v in mixed])
        weights = out
    return weights


def _top4(row):
    order = sorted(range(len(row)), key=lambda k: row[k], reverse=True)[:4]
    picked = [(k, row[k]) for k in order if row[k] > 0.0]
    if not picked:
        picked = [(0, 1.0)]
    total = sum(w for _, w in picked) or 1.0
    picked = [(k, w / total) for k, w in picked]
    padded = picked + [(picked[0][0], 0.0)] * (4 - len(picked))
    return [k for k, _ in padded], [w for _, w in padded]


def _weld_positions(positions, indices, quantum):
    lookup = {}
    welded = []
    remap = [0] * len(positions)
    for vi, p in enumerate(positions):
        key = (round(p[0] / quantum), round(p[1] / quantum), round(p[2] / quantum))
        ci = lookup.get(key)
        if ci is None:
            ci = len(welded)
            lookup[key] = ci
            welded.append([p[0], p[1], p[2]])
        remap[vi] = ci
    faces = []
    for tri in indices:
        a, b, c = remap[tri[0]], remap[tri[1]], remap[tri[2]]
        if a != b and b != c and a != c:
            faces.append((a, b, c))
    return welded, faces


def _region_levels(positions):
    """0 body, 1 head, 2 hands, 3 feet, 4 collar, 5 centre placket."""
    levels = []
    for p in positions:
        x, y, z = p
        r_neck = math.hypot(x, z + 0.02)
        level = 0
        if y > 1.45:
            level = 1
        if abs(x) > 0.30 and 0.68 < y < 0.96:
            level = 2
        if y < 0.09:
            level = 3
        if 1.32 < y < 1.50 and r_neck < 0.21:
            level = 4
        if 0.84 < y < 1.40 and abs(x) < 0.10 and z > 0.02:
            level = 5
        levels.append(level)
    return levels


def _decimate_adaptive(positions, faces, levels, cells):
    lookup = {}
    remap = [0] * len(positions)
    clusters = []
    for vi, p in enumerate(positions):
        cell = cells[levels[vi]]
        key = (levels[vi], math.floor(p[0] / cell), math.floor(p[1] / cell), math.floor(p[2] / cell))
        ci = lookup.get(key)
        if ci is None:
            ci = len(clusters)
            lookup[key] = ci
            clusters.append([0.0, 0.0, 0.0, 0.0])
        remap[vi] = ci
        c = clusters[ci]
        c[0] += p[0]
        c[1] += p[1]
        c[2] += p[2]
        c[3] += 1.0
    out_pos = [[c[0] / c[3], c[1] / c[3], c[2] / c[3]] for c in clusters]
    out_faces = []
    for tri in faces:
        a, b, c = remap[tri[0]], remap[tri[1]], remap[tri[2]]
        if a != b and b != c and a != c:
            out_faces.append((a, b, c))
    return out_pos, out_faces


def _face_normals(positions, faces):
    normals = [[0.0, 0.0, 0.0] for _ in positions]
    for tri in faces:
        a, b, c = (positions[i] for i in tri)
        e1 = (b[0] - a[0], b[1] - a[1], b[2] - a[2])
        e2 = (c[0] - a[0], c[1] - a[1], c[2] - a[2])
        nx = e1[1] * e2[2] - e1[2] * e2[1]
        ny = e1[2] * e2[0] - e1[0] * e2[2]
        nz = e1[0] * e2[1] - e1[1] * e2[0]
        for i in tri:
            normals[i][0] += nx
            normals[i][1] += ny
            normals[i][2] += nz
    for n in normals:
        length = math.sqrt(n[0] * n[0] + n[1] * n[1] + n[2] * n[2]) or 1.0
        n[0] /= length
        n[1] /= length
        n[2] /= length
    return normals


def _auto_weights(positions, joints):
    head = joints[4]
    hand_l = joints[7]
    hand_r = joints[10]
    foot_l = joints[15]
    foot_r = joints[16]
    segments = [
        (joints[0], joints[1], 0.17),
        (joints[1], joints[2], 0.17),
        (joints[2], joints[3], 0.16),
        (joints[3], joints[4], 0.10),
        ((head[0], head[1] + 0.19, head[2]), head, 0.11),
        (joints[5], joints[6], 0.095),
        (joints[6], joints[7], 0.085),
        ((hand_l[0] + 0.02, hand_l[1] - 0.08, hand_l[2] + 0.02), hand_l, 0.085),
        (joints[8], joints[9], 0.095),
        (joints[9], joints[10], 0.085),
        ((hand_r[0] - 0.02, hand_r[1] - 0.08, hand_r[2] + 0.02), hand_r, 0.085),
        (joints[11], joints[12], 0.105),
        (joints[12], joints[15], 0.095),
        ((foot_l[0], foot_l[1], foot_l[2] + 0.14), foot_l, 0.10),
        (joints[13], joints[14], 0.105),
        (joints[14], joints[16], 0.095),
        ((foot_r[0], foot_r[1], foot_r[2] + 0.14), foot_r, 0.10),
    ]
    weights = []
    for p in positions:
        x, y, z = p
        row = []
        for bi, (a, b, radius) in enumerate(segments):
            w = math.exp(-((_seg_dist(p, a, b) / radius) ** 2))
            if bi in (5, 6, 7) and x < -0.02:
                w = 0.0
            elif bi in (8, 9, 10) and x > 0.02:
                w = 0.0
            elif bi in (11, 12, 13) and x < -0.01:
                w = 0.0
            elif bi in (14, 15, 16) and x > 0.01:
                w = 0.0
            row.append(w)
        if y > joints[3][1] + 0.02:
            row[3] *= 0.15
        if y < 0.35:
            for k in range(5):
                row[k] *= 0.1
        if y < 0.75:
            row[0] *= 0.2
        total = sum(row) or 1.0
        weights.append([w / total for w in row])
    return weights


def _classify_regions(positions):
    regions = []
    for p in positions:
        x, y, z = p
        region = 2  # jacket
        if y < 0.075:
            region = 6  # shoes
        elif y < 0.885:
            region = 5  # pants
        if y > 1.465:
            region = 1  # hair
            if z > 0.005 and y < 1.705 and abs(x) < 0.098:
                region = 0  # face
        if abs(x) > 0.315 and 0.70 < y < 0.862:
            region = 0  # exposed hands
        if 1.40 <= y <= 1.465 and abs(x) < 0.088 and z > 0.0:
            region = 0  # neck
        r_neck = math.hypot(x, z + 0.02)
        if 1.375 < y < 1.468 and 0.065 < r_neck < 0.165:
            region = 3  # silver fur collar
        if 0.885 <= y < 1.40 and abs(x) < 0.075 and z > 0.03:
            region = 4  # centre shirt placket
        regions.append(region)
    return regions


def _load_palette(path):
    palette = {
        "layout": [4, 2],
        "regions": {
            "skin": [0.78, 0.61, 0.50, 0.60, 0.0],
            "hair": [0.81, 0.83, 0.85, 0.34, 0.05],
            "jacket": [0.18, 0.20, 0.22, 0.72, 0.0],
            "collar": [0.85, 0.86, 0.88, 0.58, 0.0],
            "shirt": [0.10, 0.06, 0.07, 0.68, 0.0],
            "pants": [0.08, 0.09, 0.10, 0.78, 0.0],
            "shoes": [0.84, 0.82, 0.76, 0.55, 0.0],
            "metal": [0.66, 0.68, 0.71, 0.28, 0.90],
        },
    }
    if path:
        with open(path, encoding="utf-8") as handle:
            override = json.load(handle)
        palette["layout"] = override.get("layout", palette["layout"])
        for name, spec in override.get("regions", {}).items():
            if name not in palette["regions"]:
                raise ValueError(f"unknown palette region '{name}'")
            palette["regions"][name] = spec
    return palette


def _palette_uvs(regions, layout):
    cols, rows = layout
    uvs = []
    for region in regions:
        col = region % cols
        row = region // cols
        uvs.append(((col + 0.5) / cols, (row + 0.5) / rows))
    return uvs


def _palette_textures(palette, out_dir):
    cols, rows = palette["layout"]
    width, height = 256, 256
    tile_w, tile_h = width // cols, height // rows
    albedo = bytearray(width * height * 4)
    arm = bytearray(width * height * 4)
    for idx, name in enumerate(AUTORIG_REGIONS):
        spec = palette["regions"][name]
        r = max(0, min(255, int(round(spec[0] * 255.0))))
        g = max(0, min(255, int(round(spec[1] * 255.0))))
        b = max(0, min(255, int(round(spec[2] * 255.0))))
        rough = max(0, min(255, int(round((spec[3] if len(spec) > 3 else 0.7) * 255.0))))
        metal = max(0, min(255, int(round((spec[4] if len(spec) > 4 else 0.0) * 255.0))))
        col = idx % cols
        row = idx // cols
        for y in range(row * tile_h, (row + 1) * tile_h):
            for x in range(col * tile_w, (col + 1) * tile_w):
                o = (y * width + x) * 4
                albedo[o:o + 4] = bytes((r, g, b, 255))
                arm[o:o + 4] = bytes((255, rough, metal, 255))
    albedo_png = make_png(width, height, albedo)
    arm_png = make_png(width, height, arm)
    with open(os.path.join(out_dir, "albedo.png"), "wb") as handle:
        handle.write(albedo_png)
    with open(os.path.join(out_dir, "rough.png"), "wb") as handle:
        handle.write(arm_png)
    return albedo_png, arm_png


def _write_autorig_glb(output_path, name, positions, normals, uvs, joints_out, weights_out,
                       indices, joint_world, albedo_png, arm_png):
    binary = bytearray()
    views = []

    def add_view(payload, target=None):
        offset, length = append_bytes(binary, payload)
        view = {"buffer": 0, "byteOffset": offset, "byteLength": length}
        if target is not None:
            view["target"] = target
        views.append(view)
        return len(views) - 1

    local_translations = []
    for bone, parent in enumerate(BONE_PARENT):
        if parent is None:
            local = list(joint_world[bone])
        else:
            local = [joint_world[bone][i] - joint_world[parent][i] for i in range(3)]
        local_translations.append(local)

    pos_bytes = b"".join(struct.pack("<3f", *p) for p in positions)
    nrm_bytes = b"".join(struct.pack("<3f", *n) for n in normals)
    uv_bytes = b"".join(struct.pack("<2f", *uv) for uv in uvs)
    jnt_bytes = b"".join(struct.pack("<4B", *j) for j in joints_out)
    wgt_bytes = b"".join(struct.pack("<4f", *w) for w in weights_out)
    idx_bytes = b"".join(struct.pack("<I", i) for i in indices)
    ibm_bytes = b"".join(struct.pack("<16f", *([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0,
                                               -joint_world[i][0], -joint_world[i][1], -joint_world[i][2], 1]))
                           for i in range(len(BONE_NAMES)))
    albedo_view = add_view(albedo_png)
    arm_view = add_view(arm_png)
    pos_view = add_view(pos_bytes, 34962)
    nrm_view = add_view(nrm_bytes, 34962)
    uv_view = add_view(uv_bytes, 34962)
    jnt_view = add_view(jnt_bytes, 34962)
    wgt_view = add_view(wgt_bytes, 34962)
    idx_view = add_view(idx_bytes, 34963)
    ibm_view = add_view(ibm_bytes)
    align4(binary)

    vertex_count = len(positions)
    def f32(v):
        return struct.unpack("<f", struct.pack("<f", v))[0]
    bmin = [f32(min(p[c] for p in positions)) for c in range(3)]
    bmax = [f32(max(p[c] for p in positions)) for c in range(3)]
    accessors = [
        {"bufferView": pos_view, "componentType": 5126, "count": vertex_count, "type": "VEC3",
         "min": bmin, "max": bmax},
        {"bufferView": nrm_view, "componentType": 5126, "count": vertex_count, "type": "VEC3"},
        {"bufferView": uv_view, "componentType": 5126, "count": vertex_count, "type": "VEC2"},
        {"bufferView": jnt_view, "componentType": 5121, "count": vertex_count, "type": "VEC4"},
        {"bufferView": wgt_view, "componentType": 5126, "count": vertex_count, "type": "VEC4"},
        {"bufferView": idx_view, "componentType": 5125, "count": len(indices), "type": "SCALAR"},
        {"bufferView": ibm_view, "componentType": 5126, "count": len(BONE_NAMES), "type": "MAT4"},
    ]
    children = [[] for _ in BONE_NAMES]
    for bone, parent in enumerate(BONE_PARENT):
        if parent is not None:
            children[parent].append(bone + 1)
    nodes = [{"name": f"{name}_rigged", "mesh": 0, "skin": 0}]
    for bone, bone_name in enumerate(BONE_NAMES):
        node = {"name": bone_name, "translation": [round(v, 6) for v in local_translations[bone]]}
        if children[bone]:
            node["children"] = children[bone]
        nodes.append(node)
    gltf = {
        "asset": {"version": "2.0", "generator": "CS3_GLBRetarget_autorig"},
        "scene": 0,
        "scenes": [{"nodes": [0, 1]}],
        "nodes": nodes,
        "meshes": [{
            "name": f"{name}_rigged_mesh",
            "primitives": [{
                "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2, "JOINTS_0": 3, "WEIGHTS_0": 4},
                "indices": 5,
                "material": 0,
            }],
        }],
        "skins": [{
            "inverseBindMatrices": 6,
            "skeleton": 1,
            "joints": list(range(1, len(BONE_NAMES) + 1)),
        }],
        "materials": [{
            "name": "palette_pbr",
            "pbrMetallicRoughness": {
                "baseColorTexture": {"index": 0},
                "metallicRoughnessTexture": {"index": 1},
                "metallicFactor": 1.0,
                "roughnessFactor": 1.0,
            },
        }],
        "textures": [{"sampler": 0, "source": 0}, {"sampler": 0, "source": 1}],
        "samplers": [{"magFilter": 9729, "minFilter": 9729, "wrapS": 33071, "wrapT": 33071}],
        "images": [
            {"bufferView": albedo_view, "mimeType": "image/png"},
            {"bufferView": arm_view, "mimeType": "image/png"},
        ],
        "buffers": [{"byteLength": len(binary)}],
        "bufferViews": views,
        "accessors": accessors,
    }
    json_bytes = json.dumps(gltf, separators=(",", ":")).encode("utf-8")
    while len(json_bytes) % 4:
        json_bytes += b" "
    total_len = 12 + 8 + len(json_bytes) + 8 + len(binary)
    out = bytearray()
    out.extend(struct.pack("<III", 0x46546C67, 2, total_len))
    out.extend(struct.pack("<II", len(json_bytes), 0x4E4F534A))
    out.extend(json_bytes)
    out.extend(struct.pack("<II", len(binary), 0x004E4942))
    out.extend(binary)
    with open(output_path, "wb") as handle:
        handle.write(out)
    return len(out), bmin, bmax


def convert_unrigged(input_path, output_path, name, palette_path, feet_y, cells):
    doc, blob = parse_glb(input_path)
    world = node_world_matrices(doc)
    positions = []
    flat = []
    for node_index, node in enumerate(doc["nodes"]):
        if "mesh" not in node:
            continue
        mesh = doc["meshes"][node["mesh"]]
        base = len(positions)
        m = world(node_index)
        for prim in mesh["primitives"]:
            attrs = prim["attributes"]
            src_pos = read_accessor(doc, blob, attrs["POSITION"])
            src_idx = read_accessor(doc, blob, prim["indices"]) if "indices" in prim else [(i,) for i in range(len(src_pos))]
            positions.extend(mat_apply_point(m, p) for p in src_pos)
            flat.extend(int(i[0]) + base for i in src_idx)
            base = len(positions)
    if not positions:
        raise RuntimeError("no mesh primitives found in scan")
    indices = [(flat[i], flat[i + 1], flat[i + 2]) for i in range(0, len(flat) - 2, 3)]

    height = max(p[1] for p in positions) - min(p[1] for p in positions)
    if height < 1e-4:
        raise RuntimeError("degenerate scan height")
    quantum = max(height * 1e-4, 1e-7)
    welded, faces = _weld_positions(positions, indices, quantum)
    print(f"[autorig] welded {len(positions)} -> {len(welded)} verts, {len(faces)} tris")

    min_y = min(p[1] for p in welded)
    max_y = max(p[1] for p in welded)
    scale = 1.80 / max(max_y - min_y, 1e-4)
    hip_lo = min_y + (max_y - min_y) * 0.42
    hip_hi = min_y + (max_y - min_y) * 0.52
    hip_x = [p[0] for p in welded if hip_lo <= p[1] <= hip_hi]
    center_x = sum(hip_x) / len(hip_x) if hip_x else 0.0
    normalized = [((p[0] - center_x) * scale, (p[1] - min_y) * scale, p[2] * scale) for p in welded]
    positions = normalized

    levels = _region_levels(positions)
    decimated_pos, decimated_faces = _decimate_adaptive(positions, faces, levels, cells)
    print(f"[autorig] decimated to {len(decimated_pos)} verts, {len(decimated_faces)} tris")
    used = sorted({i for tri in decimated_faces for i in tri})
    remap = {old: new for new, old in enumerate(used)}
    decimated_pos = [decimated_pos[i] for i in used]
    decimated_faces = [(remap[a], remap[b], remap[c]) for a, b, c in decimated_faces]
    neighbors = _build_neighbors(decimated_faces, len(decimated_pos))
    decimated_pos = _smooth_vec3(decimated_pos, neighbors, 2, 0.65)
    low = min(p[1] for p in decimated_pos)
    high = max(p[1] for p in decimated_pos)
    rescale = 1.80 / max(high - low, 1e-6)
    for p in decimated_pos:
        p[0] *= rescale
        p[1] = (p[1] - low) * rescale
        p[2] *= rescale
    normals = _face_normals(decimated_pos, decimated_faces)
    normals = _smooth_vec3(normals, neighbors, 3, 0.50)
    for n in normals:
        length = math.sqrt(n[0] * n[0] + n[1] * n[1] + n[2] * n[2])
        if length < 1e-8:
            n[0], n[1], n[2] = 0.0, 1.0, 0.0
        else:
            n[0] /= length
            n[1] /= length
            n[2] /= length

    joints = [[p[0] * rescale, (p[1] - low) * rescale, p[2] * rescale] for p in AUTORIG_JOINTS]
    joints[15][1] = feet_y
    joints[16][1] = feet_y

    weights = _auto_weights(decimated_pos, joints)
    weights = _smooth_weights(weights, neighbors, 2)
    joints_out = []
    weights_out = []
    for row in weights:
        j, w = _top4(row)
        joints_out.append(j)
        weights_out.append(w)

    palette = _load_palette(palette_path)
    regions = _classify_regions(decimated_pos)
    uvs = _palette_uvs(regions, palette["layout"])
    out_dir = os.path.dirname(os.path.abspath(output_path))
    os.makedirs(out_dir, exist_ok=True)
    albedo_png, arm_png = _palette_textures(palette, out_dir)

    indices = [i for tri in decimated_faces for i in tri]
    size, bmin, bmax = _write_autorig_glb(
        output_path, name, decimated_pos, normals, uvs, joints_out, weights_out,
        indices, joints, albedo_png, arm_png)
    counts = [0] * len(AUTORIG_REGIONS)
    for r in regions:
        counts[r] += 1
    print(f"[autorig] {input_path} -> {output_path}")
    print(f"  verts={len(decimated_pos)} tris={len(indices) // 3} "
          f"height={bmax[1] - bmin[1]:.3f}m size={size / 1e6:.2f}MB")
    print(f"  regions={dict(zip(AUTORIG_REGIONS, counts))}")
    return size


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input")
    parser.add_argument("output")
    parser.add_argument("--name", default="character")
    parser.add_argument("--drop-mesh", action="append", default=[])
    parser.add_argument("--feet-y", type=float, default=0.095)
    parser.add_argument("--autorig", action="store_true",
                        help="auto-rig an unrigged scan (weld, decimate, synthesize skeleton)")
    parser.add_argument("--palette", default=None,
                        help="JSON palette for --autorig (sRGB colours + roughness/metallic)")
    parser.add_argument("--density", type=float, default=1.0,
                        help="--autorig decimation cell multiplier (smaller = denser)")
    args = parser.parse_args()
    if args.autorig:
        cells = [c * args.density for c in AUTORIG_CELLS]
        convert_unrigged(args.input, args.output, args.name.lower(), args.palette,
                         args.feet_y, cells)
    else:
        convert(args.input, args.output, args.name.lower(), args.drop_mesh, args.feet_y)


if __name__ == "__main__":
    main()
