#!/usr/bin/env python3
"""Convert a Source 1 CS:GO .bsp map (VBSP v20/v21, including displacements) into glTF 2.0 .glb."""

import io
import json
import math
import os
import re
import struct
import sys
import zipfile
import zlib

INCH_TO_M = 0.0254

SKIP_TOOLS = (
    "tools/toolsskybox",
    "tools/toolsnodraw",
    "tools/toolsclip",
    "tools/toolsplayerclip",
    "tools/toolsnpcclip",
    "tools/toolstrigger",
    "tools/toolsinvisible",
    "tools/toolsblack",
    "tools/toolsoccluder",
    "tools/toolsareaportal",
    "tools/toolshint",
    "tools/toolsskip",
)


def parse_entities(raw: str):
    entities = []
    for block in re.findall(r"\{([^}]*)\}", raw):
        kv = {}
        for k, v in re.findall(r'"([^"]+)"\s+"([^"]*)"', block):
            kv[k.lower()] = v
        if kv:
            entities.append(kv)
    return entities


def vec_src_to_gltf(x: float, y: float, z: float):
    return (x * INCH_TO_M, z * INCH_TO_M, -y * INCH_TO_M)


def mat_color_from_name(name: str, refl):
    n = name.lower()
    r, g, b = [max(0.08, min(1.0, c * 1.45)) for c in refl]
    if "sand" in n or "dust" in n:
        return [max(r, 0.62), max(g, 0.54), max(b, 0.40), 1.0], 0.88, 0.0
    if "tile" in n:
        return [r * 0.9, g * 1.05, b * 1.05, 1.0], 0.28, 0.05
    if "wood" in n or "crate" in n or "plank" in n:
        return [max(r, 0.45), max(g, 0.30), max(b, 0.18), 1.0], 0.78, 0.0
    if "glass" in n or "window" in n:
        return [0.55, 0.82, 0.92, 0.6], 0.08, 0.15
    if "metal" in n or "steel" in n or "door" in n:
        return [max(r, 0.38), max(g, 0.42), max(b, 0.48), 1.0], 0.35, 0.78
    if "brick" in n:
        return [max(r, 0.52), max(g, 0.28), max(b, 0.24), 1.0], 0.85, 0.0
    if "snow" in n:
        return [0.9, 0.94, 0.98, 1.0], 0.65, 0.0
    if max(r, g, b) < 0.15:
        return [0.52, 0.52, 0.54, 1.0], 0.82, 0.02
    return [r, g, b, 1.0], 0.80, 0.05


def decode_vtf_to_png(raw: bytes):
    """Decodes common Valve VTF (v7.2-7.5: DXT1, DXT5, BGRA8888, RGBA8888, BGR888) highest mip into PNG bytes."""
    if len(raw) < 64 or raw[:4] != b"VTF\x00":
        return None
    header_sz = struct.unpack_from("<I", raw, 12)[0]
    w, h, flags, frames = struct.unpack_from("<HHIH", raw, 16)
    img_fmt = struct.unpack_from("<i", raw, 52)[0]
    mip_count = raw[56] if len(raw) > 56 else 1
    if w == 0 or h == 0 or w > 2048 or h > 2048 or header_sz > len(raw):
        return None

    # Compute offset of mip 0 (largest mip is stored LAST in VTF!)
    def mip_size(mw: int, mh: int, fmt: int) -> int:
        mw, mh = max(1, mw), max(1, mh)
        if fmt == 13:  # DXT1
            return ((mw + 3) // 4) * ((mh + 3) // 4) * 8
        if fmt == 15:  # DXT5
            return ((mw + 3) // 4) * ((mh + 3) // 4) * 16
        if fmt in (0, 12):  # RGBA8888, BGRA8888
            return mw * mh * 4
        if fmt in (1, 2):  # ABGR8888, RGB888
            return mw * mh * (4 if fmt == 1 else 3)
        if fmt == 3:  # BGR888
            return mw * mh * 3
        return 0

    largest_sz = mip_size(w, h, img_fmt)
    if largest_sz == 0 or len(raw) < largest_sz:
        return None
    pix_data = raw[len(raw) - largest_sz:]
    rgba = bytearray(w * h * 4)

    def rgb565(c: int):
        return (((c >> 11) & 31) * 255 // 31, ((c >> 5) & 63) * 255 // 63, (c & 31) * 255 // 31)

    if img_fmt == 13:  # DXT1
        bw, bh = (w + 3) // 4, (h + 3) // 4
        pos = 0
        for by in range(bh):
            for bx in range(bw):
                if pos + 8 > len(pix_data):
                    break
                c0, c1, lut = struct.unpack_from("<HHI", pix_data, pos)
                pos += 8
                r0, g0, b0 = rgb565(c0)
                r1, g1, b1 = rgb565(c1)
                if c0 > c1:
                    pal = [(r0, g0, b0, 255), (r1, g1, b1, 255), ((2*r0+r1)//3, (2*g0+g1)//3, (2*b0+b1)//3, 255), ((r0+2*r1)//3, (g0+2*g1)//3, (b0+2*b1)//3, 255)]
                else:
                    pal = [(r0, g0, b0, 255), (r1, g1, b1, 255), ((r0+r1)//2, (g0+g1)//2, (b0+b1)//2, 255), (0, 0, 0, 255)]
                for py in range(4):
                    yy = by * 4 + py
                    if yy >= h: continue
                    for px in range(4):
                        xx = bx * 4 + px
                        if xx >= w: continue
                        col = pal[(lut >> (2 * (py * 4 + px))) & 3]
                        o = (yy * w + xx) * 4
                        rgba[o:o+4] = bytes(col)
    elif img_fmt == 15:  # DXT5
        bw, bh = (w + 3) // 4, (h + 3) // 4
        pos = 0
        for by in range(bh):
            for bx in range(bw):
                if pos + 16 > len(pix_data):
                    break
                a0, a1 = pix_data[pos], pix_data[pos + 1]
                abits = int.from_bytes(pix_data[pos + 2:pos + 8], "little")
                c0, c1, lut = struct.unpack_from("<HHI", pix_data, pos + 8)
                pos += 16
                apal = [a0, a1]
                if a0 > a1:
                    apal += [(6*a0+a1)//7, (5*a0+2*a1)//7, (4*a0+3*a1)//7, (3*a0+4*a1)//7, (2*a0+5*a1)//7, (a0+6*a1)//7]
                else:
                    apal += [(4*a0+a1)//5, (3*a0+2*a1)//5, (2*a0+3*a1)//5, (a0+4*a1)//5, 0, 255]
                r0, g0, b0 = rgb565(c0)
                r1, g1, b1 = rgb565(c1)
                cpal = [(r0, g0, b0), (r1, g1, b1), ((2*r0+r1)//3, (2*g0+g1)//3, (2*b0+b1)//3), ((r0+2*r1)//3, (g0+2*g1)//3, (b0+2*b1)//3)]
                for py in range(4):
                    yy = by * 4 + py
                    if yy >= h: continue
                    for px in range(4):
                        xx = bx * 4 + px
                        if xx >= w: continue
                        bi = py * 4 + px
                        rgb = cpal[(lut >> (2 * bi)) & 3]
                        av = apal[(abits >> (3 * bi)) & 7]
                        o = (yy * w + xx) * 4
                        rgba[o:o+4] = bytes((rgb[0], rgb[1], rgb[2], av))
    elif img_fmt in (0, 12):  # RGBA8888 / BGRA8888
        for i in range(w * h):
            b0, b1, b2, b3 = pix_data[i*4:i*4+4]
            rgba[i*4:i*4+4] = bytes((b2, b1, b0, b3) if img_fmt == 12 else (b0, b1, b2, b3))
    elif img_fmt in (2, 3):  # RGB888 / BGR888
        for i in range(w * h):
            b0, b1, b2 = pix_data[i*3:i*3+3]
            rgba[i*4:i*4+4] = bytes((b2, b1, b0, 255) if img_fmt == 3 else (b0, b1, b2, 255))
    else:
        return None

    # Encode minimal PNG via zlib
    raw_rows = bytearray()
    stride = w * 4
    for y in range(h):
        raw_rows.append(0)
        raw_rows.extend(rgba[y * stride:(y + 1) * stride])

    def png_chunk(ctype: bytes, cdata: bytes) -> bytes:
        return struct.pack(">I", len(cdata)) + ctype + cdata + struct.pack(">I", zlib.crc32(ctype + cdata) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + png_chunk(b"IHDR", ihdr) + png_chunk(b"IDAT", zlib.compress(bytes(raw_rows), 4)) + png_chunk(b"IEND", b"")


def extract_pak_textures(bsp_bytes: bytes):
    """Extracts and decodes custom non-cubemap .vtf textures packed inside VBSP Lump 40 zip."""
    idx = bsp_bytes.find(b"PK\x03\x04")
    if idx == -1:
        return {}
    out = {}
    try:
        zf = zipfile.ZipFile(io.BytesIO(bsp_bytes[idx:]))
        for name in zf.namelist():
            norm = name.replace("\\", "/").lower()
            if not norm.endswith(".vtf") or "/maps/" in norm or norm.startswith("materials/skybox/"):
                continue
            key = norm.removeprefix("materials/").removesuffix(".vtf")
            png = decode_vtf_to_png(zf.read(name))
            if png:
                out[key] = png
    except Exception:
        pass
    return out


def convert_bsp_to_glb(bsp_path: str, glb_path: str):
    with open(bsp_path, "rb") as f:
        data = f.read()

    sig, _ = struct.unpack_from("<4sI", data, 0)
    if sig != b"VBSP":
        raise ValueError(f"Unsupported BSP signature {sig}")

    lumps = [struct.unpack_from("<IIII", data, 8 + i * 16) for i in range(64)]

    def lump_bytes(idx):
        off, ln, _, _ = lumps[idx]
        return data[off : off + ln]

    entities = parse_entities(lump_bytes(0).decode("latin1", errors="ignore"))

    verts_raw = lump_bytes(3)
    verts = [struct.unpack_from("<3f", verts_raw, i) for i in range(0, len(verts_raw), 12)]

    edges_raw = lump_bytes(12)
    edges = [struct.unpack_from("<2H", edges_raw, i) for i in range(0, len(edges_raw), 4)]

    surf_raw = lump_bytes(13)
    surfedges = [struct.unpack_from("<i", surf_raw, i)[0] for i in range(0, len(surf_raw), 4)]

    faces_raw = lump_bytes(7)
    num_faces = len(faces_raw) // 56

    dispinfo_raw = lump_bytes(26)
    num_dispinfo = len(dispinfo_raw) // 176
    dispverts_raw = lump_bytes(33)
    num_dispverts = len(dispverts_raw) // 20

    texinfo_raw = lump_bytes(6)
    num_texinfo = len(texinfo_raw) // 72

    texdata_raw = lump_bytes(2)
    num_texdata = len(texdata_raw) // 32

    str_data = lump_bytes(43)
    str_table_raw = lump_bytes(44)
    str_offsets = [struct.unpack_from("<i", str_table_raw, i)[0] for i in range(0, len(str_table_raw), 4)]

    def get_tex_name(str_id: int) -> str:
        if str_id < 0 or str_id >= len(str_offsets):
            return "concrete"
        off = str_offsets[str_id]
        end = str_data.find(b"\x00", off)
        return str_data[off : end if end != -1 else len(str_data)].decode("latin1", errors="ignore")

    texdatas = []
    for i in range(num_texdata):
        rx, ry, rz, name_id = struct.unpack_from("<3fi", texdata_raw, i * 32)
        texdatas.append((get_tex_name(name_id), (rx, ry, rz)))

    texinfos = []
    for i in range(num_texinfo):
        s_vec = struct.unpack_from("<4f", texinfo_raw, i * 72)
        t_vec = struct.unpack_from("<4f", texinfo_raw, i * 72 + 16)
        flags, td_idx = struct.unpack_from("<ii", texinfo_raw, i * 72 + 64)
        texinfos.append((s_vec, t_vec, flags, td_idx))

    models_raw = lump_bytes(14)
    models = []
    for i in range(0, len(models_raw), 48):
        minx, miny, minz, maxx, maxy, maxz, _, _, _, headnode, firstface, numfaces = struct.unpack_from("<9f3i", models_raw, i)
        models.append((firstface, numfaces, ((minx + maxx) * 0.5, (miny + maxy) * 0.5, (minz + maxz) * 0.5)))

    model_entities = {}
    for ent in entities:
        m = ent.get("model", "")
        if m.startswith("*"):
            midx = int(m[1:])
            model_entities[midx] = ent

    pak_pngs = extract_pak_textures(data)

    bin_buf = bytearray()
    buffer_views = []
    accessors = []
    gltf_images = []
    gltf_textures = []
    gltf_meshes = []
    gltf_nodes = []

    def push_bytes(raw_bytes: bytes, target):
        while len(bin_buf) % 4 != 0:
            bin_buf.extend(b"\x00")
        off = len(bin_buf)
        bin_buf.extend(raw_bytes)
        bv_idx = len(buffer_views)
        bv = {"buffer": 0, "byteOffset": off, "byteLength": len(raw_bytes)}
        if target is not None:
            bv["target"] = target
        buffer_views.append(bv)
        return bv_idx

    gltf_materials = []
    td_to_mat = {}
    png_to_tex = {}
    for td_idx, (tname, refl) in enumerate(texdatas):
        col, rough, metal = mat_color_from_name(tname, refl)
        td_to_mat[td_idx] = len(gltf_materials)
        norm_tname = tname.replace("\\", "/").lower().removeprefix("materials/")
        pbr_dict = {
            "baseColorFactor": col,
            "roughnessFactor": rough,
            "metallicFactor": metal,
        }
        if norm_tname in pak_pngs:
            if norm_tname not in png_to_tex:
                ibv = push_bytes(pak_pngs[norm_tname], None)
                img_idx = len(gltf_images)
                gltf_images.append({"bufferView": ibv, "mimeType": "image/png", "name": norm_tname})
                tex_idx = len(gltf_textures)
                gltf_textures.append({"source": img_idx})
                png_to_tex[norm_tname] = tex_idx
            pbr_dict["baseColorTexture"] = {"index": png_to_tex[norm_tname]}
            pbr_dict["baseColorFactor"] = [1.0, 1.0, 1.0, 1.0]
        gltf_materials.append({
            "name": os.path.basename(tname) or f"mat_{td_idx}",
            "pbrMetallicRoughness": pbr_dict,
        })
    if not gltf_materials:
        gltf_materials.append({
            "name": "default",
            "pbrMetallicRoughness": {"baseColorFactor": [0.7, 0.7, 0.7, 1.0], "roughnessFactor": 0.8, "metallicFactor": 0.0},
        })

    def add_tri(bucket, v0, v1, v2, uv0, uv1, uv2):
        p_list, n_list, uv_list, idx_list = bucket
        ax, ay, az = v1[0] - v0[0], v1[1] - v0[1], v1[2] - v0[2]
        bx, by, bz = v2[0] - v0[0], v2[1] - v0[1], v2[2] - v0[2]
        nx, ny, nz = ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx
        nlen = math.sqrt(nx * nx + ny * ny + nz * nz)
        if nlen < 1e-6:
            return
        nrm = (nx / nlen, ny / nlen, nz / nlen)
        base_i = len(p_list)
        p_list.extend([v0, v1, v2])
        n_list.extend([nrm, nrm, nrm])
        uv_list.extend([uv0, uv1, uv2])
        idx_list.extend([base_i, base_i + 1, base_i + 2])

    def emit_displacement(bucket, poly, ox, oy, oz, disp_idx, s_vec, t_vec):
        if len(poly) != 4 or disp_idx < 0 or disp_idx >= num_dispinfo:
            return
        d_off = disp_idx * 176
        sx, sy, sz, v_start, _t_start, power = struct.unpack_from("<3f3i", dispinfo_raw, d_off)
        side = (1 << power) + 1
        if v_start < 0 or v_start + side * side > num_dispverts:
            return

        # Find corner closest to startPosition and order quad corners c0..c3
        best_k = min(range(4), key=lambda k: (poly[k][0] - sx) ** 2 + (poly[k][1] - sy) ** 2 + (poly[k][2] - sz) ** 2)
        c0 = poly[best_k]
        c1 = poly[(best_k + 1) % 4]
        c2 = poly[(best_k + 2) % 4]
        c3 = poly[(best_k + 3) % 4]

        grid = []
        grid_uv = []
        for row in range(side):
            v_frac = row / (side - 1)
            for col in range(side):
                u_frac = col / (side - 1)
                bx = (c0[0] * (1 - u_frac) + c3[0] * u_frac) * (1 - v_frac) + (c1[0] * (1 - u_frac) + c2[0] * u_frac) * v_frac
                by = (c0[1] * (1 - u_frac) + c3[1] * u_frac) * (1 - v_frac) + (c1[1] * (1 - u_frac) + c2[1] * u_frac) * v_frac
                bz = (c0[2] * (1 - u_frac) + c3[2] * u_frac) * (1 - v_frac) + (c1[2] * (1 - u_frac) + c2[2] * u_frac) * v_frac
                dv_off = (v_start + row * side + col) * 20
                dx, dy, dz, dist, _alpha = struct.unpack_from("<5f", dispverts_raw, dv_off)
                px, py, pz = bx + dx * dist, by + dy * dist, bz + dz * dist
                grid.append(vec_src_to_gltf(px + ox, py + oy, pz + oz))
                u = (px * s_vec[0] + py * s_vec[1] + pz * s_vec[2] + s_vec[3]) / 256.0
                v = (px * t_vec[0] + py * t_vec[1] + pz * t_vec[2] + t_vec[3]) / 256.0
                grid_uv.append((u, v))

        for row in range(side - 1):
            for col in range(side - 1):
                i0 = row * side + col
                i1 = i0 + 1
                i2 = (row + 1) * side + col
                i3 = i2 + 1
                add_tri(bucket, grid[i0], grid[i2], grid[i1], grid_uv[i0], grid_uv[i2], grid_uv[i1])
                add_tri(bucket, grid[i1], grid[i2], grid[i3], grid_uv[i1], grid_uv[i2], grid_uv[i3])

    def emit_model_mesh(model_idx: int, node_name: str, origin_src):
        firstface, numfaces, _ = models[model_idx]
        ox, oy, oz = origin_src
        prim_buckets = {}

        for fi in range(firstface, min(firstface + numfaces, num_faces)):
            f_off = fi * 56
            firstedge = struct.unpack_from("<i", faces_raw, f_off + 4)[0]
            numedges, ti_idx, dispinfo = struct.unpack_from("<hhh", faces_raw, f_off + 8)
            if numedges < 3 or ti_idx < 0 or ti_idx >= len(texinfos):
                continue
            s_vec, t_vec, flags, td_idx = texinfos[ti_idx]
            if flags & (0x0004 | 0x0008 | 0x0080 | 0x0200):
                continue
            tname = texdatas[td_idx][0].lower() if 0 <= td_idx < len(texdatas) else ""
            if any(skip in tname for skip in SKIP_TOOLS):
                continue

            poly = []
            for ei in range(numedges):
                se = surfedges[firstedge + ei]
                e = edges[abs(se)]
                vi = e[0] if se >= 0 else e[1]
                poly.append(verts[vi])
            if len(poly) < 3:
                continue

            mat_idx = td_to_mat.get(td_idx, 0)
            bucket = prim_buckets.setdefault(mat_idx, ([], [], [], []))

            if dispinfo >= 0:
                emit_displacement(bucket, poly, ox, oy, oz, dispinfo, s_vec, t_vec)
                continue

            v0 = vec_src_to_gltf(poly[0][0] + ox, poly[0][1] + oy, poly[0][2] + oz)
            uv0 = ((poly[0][0] * s_vec[0] + poly[0][1] * s_vec[1] + poly[0][2] * s_vec[2] + s_vec[3]) / 256.0,
                   (poly[0][0] * t_vec[0] + poly[0][1] * t_vec[1] + poly[0][2] * t_vec[2] + t_vec[3]) / 256.0)
            for k in range(1, len(poly) - 1):
                p1, p2 = poly[k], poly[k + 1]
                v1 = vec_src_to_gltf(p1[0] + ox, p1[1] + oy, p1[2] + oz)
                v2 = vec_src_to_gltf(p2[0] + ox, p2[1] + oy, p2[2] + oz)
                uv1 = ((p1[0] * s_vec[0] + p1[1] * s_vec[1] + p1[2] * s_vec[2] + s_vec[3]) / 256.0,
                       (p1[0] * t_vec[0] + p1[1] * t_vec[1] + p1[2] * t_vec[2] + t_vec[3]) / 256.0)
                uv2 = ((p2[0] * s_vec[0] + p2[1] * s_vec[1] + p2[2] * s_vec[2] + s_vec[3]) / 256.0,
                       (p2[0] * t_vec[0] + p2[1] * t_vec[1] + p2[2] * t_vec[2] + t_vec[3]) / 256.0)
                add_tri(bucket, v0, v1, v2, uv0, uv1, uv2)

        if not prim_buckets:
            return
        primitives = []
        for mat_idx, (p_list, n_list, uv_list, idx_list) in prim_buckets.items():
            if not idx_list:
                continue
            p_min = [min(p[c] for p in p_list) for c in range(3)]
            p_max = [max(p[c] for p in p_list) for c in range(3)]
            pbv = push_bytes(struct.pack(f"<{len(p_list)*3}f", *[x for p in p_list for x in p]), 34962)
            nbv = push_bytes(struct.pack(f"<{len(n_list)*3}f", *[x for n in n_list for x in n]), 34962)
            ubv = push_bytes(struct.pack(f"<{len(uv_list)*2}f", *[x for u in uv_list for x in u]), 34962)
            ibv = push_bytes(struct.pack(f"<{len(idx_list)}I", *idx_list), 34963)

            pa = len(accessors)
            accessors.append({"bufferView": pbv, "componentType": 5126, "count": len(p_list), "type": "VEC3", "min": p_min, "max": p_max})
            na = len(accessors)
            accessors.append({"bufferView": nbv, "componentType": 5126, "count": len(n_list), "type": "VEC3"})
            ua = len(accessors)
            accessors.append({"bufferView": ubv, "componentType": 5126, "count": len(uv_list), "type": "VEC2"})
            ia = len(accessors)
            accessors.append({"bufferView": ibv, "componentType": 5125, "count": len(idx_list), "type": "SCALAR"})

            primitives.append({"attributes": {"POSITION": pa, "NORMAL": na, "TEXCOORD_0": ua}, "indices": ia, "material": mat_idx})

        if primitives:
            mesh_idx = len(gltf_meshes)
            gltf_meshes.append({"name": node_name, "primitives": primitives})
            gltf_nodes.append({"name": node_name, "mesh": mesh_idx})

    emit_model_mesh(0, "worldspawn_static", (0.0, 0.0, 0.0))
    for midx, ent in model_entities.items():
        if midx <= 0 or midx >= len(models):
            continue
        cls = ent.get("classname", "func_brush")
        if cls == "func_bomb_target":
            _, _, mc = models[midx]
            gp = vec_src_to_gltf(mc[0], mc[1], mc[2])
            gltf_nodes.append({"name": f"func_bomb_target_{midx}", "translation": list(gp)})
            continue
        if "trigger" in cls or "areaportal" in cls or "buyzone" in cls:
            continue
        orig_str = ent.get("origin", "0 0 0").split()
        orig = tuple(float(x) for x in orig_str[:3]) if len(orig_str) >= 3 else (0.0, 0.0, 0.0)
        mat_hint = "wood" if ent.get("material", "") == "1" else "glass" if ent.get("material", "") == "0" else "metal"
        emit_model_mesh(midx, f"{cls}_{mat_hint}_{midx}", orig)

    for idx, ent in enumerate(entities):
        cls = ent.get("classname", "")
        if cls in ("info_player_counterterrorist", "info_player_terrorist", "light", "light_spot"):
            parts = ent.get("origin", "0 0 0").split()
            if len(parts) >= 3:
                gp = vec_src_to_gltf(float(parts[0]), float(parts[1]), float(parts[2]))
                gltf_nodes.append({"name": f"{cls}_{idx}", "translation": list(gp)})

    while len(bin_buf) % 4 != 0:
        bin_buf.extend(b"\x00")

    gltf_json = {
        "asset": {"version": "2.0", "generator": "cs3_bsp_to_glb"},
        "scene": 0,
        "scenes": [{"nodes": list(range(len(gltf_nodes)))}],
        "nodes": gltf_nodes,
        "meshes": gltf_meshes,
        "materials": gltf_materials,
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": [{"byteLength": len(bin_buf)}],
    }
    if gltf_images:
        gltf_json["images"] = gltf_images
        gltf_json["textures"] = gltf_textures

    json_bytes = json.dumps(gltf_json, separators=(",", ":")).encode("utf-8")
    while len(json_bytes) % 4 != 0:
        json_bytes += b" "

    total_len = 12 + 8 + len(json_bytes) + 8 + len(bin_buf)
    os.makedirs(os.path.dirname(os.path.abspath(glb_path)), exist_ok=True)
    with open(glb_path, "wb") as out:
        out.write(struct.pack("<3I", 0x46546C67, 2, total_len))
        out.write(struct.pack("<2I", len(json_bytes), 0x4E4F534A))
        out.write(json_bytes)
        out.write(struct.pack("<2I", len(bin_buf), 0x004E4942))
        out.write(bin_buf)

    print(f"Converted {bsp_path} -> {glb_path} ({len(gltf_meshes)} meshes, {len(gltf_materials)} materials, {len(gltf_nodes)} nodes)")


if __name__ == "__main__":
    if len(sys.argv) < 3:
        print("Usage: bsp_to_glb.py <input.bsp> <output.glb>")
        sys.exit(1)
    convert_bsp_to_glb(sys.argv[1], sys.argv[2])
