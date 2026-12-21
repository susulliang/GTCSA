use glam::{Mat4, Vec2, Vec3};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

struct BoneDef {
    name: &'static str,
    parent: Option<usize>,
    pos: Vec3,
    end_pos: Vec3,
}

fn skeleton_defs() -> [BoneDef; 17] {
    [
        BoneDef {
            name: "Hips",
            parent: None,
            pos: Vec3::new(0.0, 0.92, 0.0),
            end_pos: Vec3::new(0.0, 1.10, 0.0),
        },
        BoneDef {
            name: "Spine",
            parent: Some(0),
            pos: Vec3::new(0.0, 1.10, 0.0),
            end_pos: Vec3::new(0.0, 1.30, 0.0),
        },
        BoneDef {
            name: "Chest",
            parent: Some(1),
            pos: Vec3::new(0.0, 1.30, 0.0),
            end_pos: Vec3::new(0.0, 1.49, 0.0),
        },
        BoneDef {
            name: "Neck",
            parent: Some(2),
            pos: Vec3::new(0.0, 1.49, 0.0),
            end_pos: Vec3::new(0.0, 1.62, 0.01),
        },
        BoneDef {
            name: "Head",
            parent: Some(3),
            pos: Vec3::new(0.0, 1.62, 0.01),
            end_pos: Vec3::new(0.0, 1.80, 0.01),
        },
        BoneDef {
            name: "UpperArmL",
            parent: Some(2),
            pos: Vec3::new(0.20, 1.40, -0.01),
            end_pos: Vec3::new(0.31, 1.12, -0.01),
        },
        BoneDef {
            name: "ForeArmL",
            parent: Some(5),
            pos: Vec3::new(0.31, 1.12, -0.01),
            end_pos: Vec3::new(0.39, 0.85, 0.01),
        },
        BoneDef {
            name: "HandL",
            parent: Some(6),
            pos: Vec3::new(0.39, 0.85, 0.01),
            end_pos: Vec3::new(0.43, 0.72, 0.01),
        },
        BoneDef {
            name: "UpperArmR",
            parent: Some(2),
            pos: Vec3::new(-0.20, 1.40, -0.01),
            end_pos: Vec3::new(-0.31, 1.12, -0.01),
        },
        BoneDef {
            name: "ForeArmR",
            parent: Some(8),
            pos: Vec3::new(-0.31, 1.12, -0.01),
            end_pos: Vec3::new(-0.39, 0.85, 0.01),
        },
        BoneDef {
            name: "HandR",
            parent: Some(9),
            pos: Vec3::new(-0.39, 0.85, 0.01),
            end_pos: Vec3::new(-0.43, 0.72, 0.01),
        },
        BoneDef {
            name: "ThighL",
            parent: Some(0),
            pos: Vec3::new(0.11, 0.88, 0.0),
            end_pos: Vec3::new(0.11, 0.47, 0.0),
        },
        BoneDef {
            name: "ShinL",
            parent: Some(11),
            pos: Vec3::new(0.11, 0.47, 0.0),
            end_pos: Vec3::new(0.11, 0.095, 0.0),
        },
        BoneDef {
            name: "ThighR",
            parent: Some(0),
            pos: Vec3::new(-0.11, 0.88, 0.0),
            end_pos: Vec3::new(-0.11, 0.47, 0.0),
        },
        BoneDef {
            name: "ShinR",
            parent: Some(13),
            pos: Vec3::new(-0.11, 0.47, 0.0),
            end_pos: Vec3::new(-0.11, 0.095, 0.0),
        },
        BoneDef {
            name: "FootL",
            parent: Some(12),
            pos: Vec3::new(0.11, 0.095, 0.0),
            end_pos: Vec3::new(0.11, 0.015, 0.14),
        },
        BoneDef {
            name: "FootR",
            parent: Some(14),
            pos: Vec3::new(-0.11, 0.095, 0.0),
            end_pos: Vec3::new(-0.11, 0.015, 0.14),
        },
    ]
}

fn dist_to_segment(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 < 1e-8 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

fn compute_skin_weights(p: Vec3, bones: &[BoneDef; 17]) -> ([u8; 4], [f32; 4]) {
    let arm_cut_x = if p.y < 1.05 {
        0.24
    } else {
        0.19 + (1.35 - p.y).clamp(0.0, 0.30) * 0.16
    };
    let mut candidates: Vec<usize> = if p.x.abs() > arm_cut_x && p.y >= 0.58 && p.y <= 1.50 {
        if p.x >= 0.0 {
            vec![2, 5, 6, 7]
        } else {
            vec![2, 8, 9, 10]
        }
    } else if p.y < 0.085 {
        if p.x >= 0.0 {
            vec![15, 12]
        } else {
            vec![16, 14]
        }
    } else if p.y < 0.96 {
        if p.x >= 0.0 {
            vec![0, 11, 12, 15]
        } else {
            vec![0, 13, 14, 16]
        }
    } else if p.y > 1.46 && p.x.abs() <= 0.17 {
        vec![2, 3, 4]
    } else {
        vec![0, 1, 2, 3]
    };

    candidates.sort_by(|&a, &b| {
        let da = dist_to_segment(p, bones[a].pos, bones[a].end_pos);
        let db = dist_to_segment(p, bones[b].pos, bones[b].end_pos);
        da.total_cmp(&db)
    });

    let mut j = [0u8; 4];
    let mut w = [0.0f32; 4];
    let mut sum = 0.0f32;
    for (slot, &bi) in candidates.iter().take(4).enumerate() {
        let d = dist_to_segment(p, bones[bi].pos, bones[bi].end_pos);
        let raw_w = 1.0 / (d * d + 0.0006).powi(2);
        j[slot] = bi as u8;
        w[slot] = raw_w;
        sum += raw_w;
    }
    if sum > 0.0 {
        for slot in 0..4 {
            w[slot] /= sum;
        }
    } else {
        w[0] = 1.0;
    }
    (j, w)
}

fn align4(buf: &mut Vec<u8>, pad: u8) -> usize {
    while buf.len() % 4 != 0 {
        buf.push(pad);
    }
    buf.len()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let in_str = args
        .get(1)
        .map(String::as_str)
        .unwrap_or("assets/characters/sul_highpoly_model.glb");
    let out_str = args
        .get(2)
        .map(String::as_str)
        .unwrap_or("assets/characters/sul_rigged.glb");
    let in_path = Path::new(in_str);
    let out_path = Path::new(out_str);
    let output_stem = out_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("character");
    let character_name = output_stem.strip_suffix("_rigged").unwrap_or(output_stem);

    println!("Loading {}...", in_path.display());
    let raw_glb = fs::read(in_path).expect("read input glb");
    let gltf_parsed = gltf::Gltf::from_slice(&raw_glb).expect("parse glTF header");
    let blob = gltf_parsed.blob.as_deref().expect("GLB binary blob");
    let (doc, buffers, _) = gltf::import_slice(&raw_glb).expect("import GLB");

    // Extract raw embedded images byte-for-byte from source GLB (preserves high-res JPEG size!)
    let mut embedded_images: Vec<(&str, &[u8])> = Vec::new();
    for img in doc.images() {
        if let gltf::image::Source::View { view, mime_type } = img.source() {
            let start = view.offset();
            let end = start + view.length();
            embedded_images.push((mime_type, &blob[start..end]));
        }
    }
    println!("Extracted {} embedded PBR images", embedded_images.len());

    // Read source vertices & indices
    let mesh = doc.meshes().next().expect("mesh 0");
    let prim = mesh.primitives().next().expect("prim 0");
    let reader = prim.reader(|b| Some(&buffers[b.index()]));
    let src_pos: Vec<[f32; 3]> = reader.read_positions().expect("POSITION").collect();
    let src_nrm: Vec<[f32; 3]> = reader.read_normals().expect("NORMAL").collect();
    let src_uv: Vec<[f32; 2]> = reader
        .read_tex_coords(0)
        .expect("TEXCOORD_0")
        .into_f32()
        .collect();
    let src_idx: Vec<u32> = reader.read_indices().expect("INDICES").into_u32().collect();

    let mut raw_min = Vec3::splat(f32::MAX);
    let mut raw_max = Vec3::splat(f32::MIN);
    for &p in &src_pos {
        let v = Vec3::from(p);
        raw_min = raw_min.min(v);
        raw_max = raw_max.max(v);
    }
    let raw_h = (raw_max.y - raw_min.y).max(0.001);
    let scale = 1.80 / raw_h;
    let center_xz = Vec3::new(
        (raw_min.x + raw_max.x) * 0.5,
        raw_min.y,
        (raw_min.z + raw_max.z) * 0.5,
    );
    println!(
        "Source: {} verts, {} tris | raw height={:.4}m -> scale={:.5}",
        src_pos.len(),
        src_idx.len() / 3,
        raw_h,
        scale
    );

    // Build connected UV charts via iterative Union-Find across source triangles
    // (vertices across a UV seam share 3D pos but have distinct vertex indices & UVs).
    let mut dsu: Vec<u32> = (0..src_pos.len() as u32).collect();
    let find_root = |dsu: &mut [u32], mut x: usize| -> u32 {
        while dsu[x] as usize != x {
            let p = dsu[x] as usize;
            dsu[x] = dsu[p];
            x = p;
        }
        x as u32
    };
    for tri in src_idx.chunks_exact(3) {
        let r0 = find_root(&mut dsu, tri[0] as usize);
        let r1 = find_root(&mut dsu, tri[1] as usize);
        let r2 = find_root(&mut dsu, tri[2] as usize);
        if r0 != r1 {
            dsu[r1 as usize] = r0;
        }
        let r2 = find_root(&mut dsu, r2 as usize);
        if r0 != r2 {
            dsu[r2 as usize] = r0;
        }
    }
    let mut chart_id = vec![0u32; src_pos.len()];
    for i in 0..src_pos.len() {
        chart_id[i] = find_root(&mut dsu, i);
    }

    // Two-pass watertight decimation:
    // Pass 1: spatial cells only -> single shared canonical 3D position & normal per cell (zero cracks).
    // Pass 2: group by (qx, qy, qz, chart_id) and pick the real UV closest to cell_pos (zero chart-gutter bleeding).
    let pos_grid = if src_idx.len() / 3 <= 30_000 {
        0.0045f32
    } else {
        0.0115f32
    };
    let scaled_pos: Vec<Vec3> = src_pos
        .iter()
        .map(|&p| (Vec3::from(p) - center_xz) * scale)
        .collect();

    struct SpatialAccum {
        pos_sum: Vec3,
        nrm_sum: Vec3,
        count: u32,
    }
    let mut spatial_map: HashMap<(i32, i32, i32), SpatialAccum> = HashMap::with_capacity(28_000);
    for i in 0..src_pos.len() {
        let p = scaled_pos[i];
        let n = Vec3::from(src_nrm[i]);
        let key = (
            (p.x / pos_grid).round() as i32,
            (p.y / pos_grid).round() as i32,
            (p.z / pos_grid).round() as i32,
        );
        if let Some(a) = spatial_map.get_mut(&key) {
            a.pos_sum += p;
            a.nrm_sum += n;
            a.count += 1;
        } else {
            spatial_map.insert(
                key,
                SpatialAccum {
                    pos_sum: p,
                    nrm_sum: n,
                    count: 1,
                },
            );
        }
    }
    let cell_canon: HashMap<(i32, i32, i32), (Vec3, Vec3)> = spatial_map
        .into_iter()
        .map(|(k, a)| {
            let inv = 1.0 / a.count as f32;
            (k, (a.pos_sum * inv, a.nrm_sum.normalize_or_zero()))
        })
        .collect();

    struct ChartCluster {
        pos: Vec3,
        nrm: Vec3,
        best_uv: Vec2,
        best_dist2: f32,
    }
    let mut cluster_map: HashMap<(i32, i32, i32, u32), u32> = HashMap::with_capacity(48_000);
    let mut clusters: Vec<ChartCluster> = Vec::with_capacity(48_000);
    let mut v_remap = vec![0u32; src_pos.len()];

    for i in 0..src_pos.len() {
        let p = scaled_pos[i];
        let uv = Vec2::from(src_uv[i]);
        let cell_key = (
            (p.x / pos_grid).round() as i32,
            (p.y / pos_grid).round() as i32,
            (p.z / pos_grid).round() as i32,
        );
        let (canon_pos, canon_nrm) = cell_canon[&cell_key];
        let dist2 = p.distance_squared(canon_pos);
        let key = (cell_key.0, cell_key.1, cell_key.2, chart_id[i]);
        let cid = if let Some(&existing) = cluster_map.get(&key) {
            let c = &mut clusters[existing as usize];
            if dist2 < c.best_dist2 {
                c.best_dist2 = dist2;
                c.best_uv = uv;
            }
            existing
        } else {
            let id = clusters.len() as u32;
            cluster_map.insert(key, id);
            clusters.push(ChartCluster {
                pos: canon_pos,
                nrm: canon_nrm,
                best_uv: uv,
                best_dist2: dist2,
            });
            id
        };
        v_remap[i] = cid;
    }

    let bones = skeleton_defs();
    let mut out_pos: Vec<[f32; 3]> = Vec::with_capacity(clusters.len());
    let mut out_nrm: Vec<[f32; 3]> = Vec::with_capacity(clusters.len());
    let mut out_uv: Vec<[f32; 2]> = Vec::with_capacity(clusters.len());
    let mut out_joints: Vec<[u8; 4]> = Vec::with_capacity(clusters.len());
    let mut out_weights: Vec<[f32; 4]> = Vec::with_capacity(clusters.len());

    let mut bmin = Vec3::splat(f32::MAX);
    let mut bmax = Vec3::splat(f32::MIN);

    for c in &clusters {
        bmin = bmin.min(c.pos);
        bmax = bmax.max(c.pos);
        let (j, w) = compute_skin_weights(c.pos, &bones);
        out_pos.push(c.pos.to_array());
        out_nrm.push(c.nrm.to_array());
        out_uv.push(c.best_uv.to_array());
        out_joints.push(j);
        out_weights.push(w);
    }

    // Remap triangles, preserve outward winding against source faces, and drop only exact zero-area slivers
    let mut seen_tris: HashSet<[u32; 3]> = HashSet::with_capacity(src_idx.len() / 6);
    let mut out_indices: Vec<u32> = Vec::with_capacity(src_idx.len() / 6);
    for tri in src_idx.chunks_exact(3) {
        let (t0, t1, t2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let a = v_remap[t0];
        let mut b = v_remap[t1];
        let mut c = v_remap[t2];
        if a == b || b == c || c == a {
            continue;
        }
        let pa = Vec3::from(out_pos[a as usize]);
        let pb = Vec3::from(out_pos[b as usize]);
        let pc = Vec3::from(out_pos[c as usize]);
        let tri_n = (pb - pa).cross(pc - pa);
        if tri_n.length_squared() < 1e-14 {
            continue;
        }
        let mut src_fn = (scaled_pos[t1] - scaled_pos[t0]).cross(scaled_pos[t2] - scaled_pos[t0]);
        if src_fn.length_squared() < 1e-12 {
            src_fn = Vec3::from(src_nrm[t0]) + Vec3::from(src_nrm[t1]) + Vec3::from(src_nrm[t2]);
        }
        if tri_n.dot(src_fn) < 0.0 {
            std::mem::swap(&mut b, &mut c);
        }
        let rot = if a < b && a < c {
            [a, b, c]
        } else if b < c {
            [b, c, a]
        } else {
            [c, a, b]
        };
        if seen_tris.insert(rot) {
            out_indices.extend_from_slice(&[a, b, c]);
        }
    }

    // Compact out unreferenced vertices from dropped degenerate triangles
    let mut compact_map = vec![u32::MAX; out_pos.len()];
    let mut c_pos = Vec::new();
    let mut c_nrm = Vec::new();
    let mut c_uv = Vec::new();
    let mut c_jnt = Vec::new();
    let mut c_wgt = Vec::new();
    for idx in &mut out_indices {
        let old = *idx as usize;
        if compact_map[old] == u32::MAX {
            compact_map[old] = c_pos.len() as u32;
            c_pos.push(out_pos[old]);
            c_nrm.push(out_nrm[old]);
            c_uv.push(out_uv[old]);
            c_jnt.push(out_joints[old]);
            c_wgt.push(out_weights[old]);
        }
        *idx = compact_map[old];
    }
    out_pos = c_pos;
    out_nrm = c_nrm;
    out_uv = c_uv;
    out_joints = c_jnt;
    out_weights = c_wgt;

    let mut flipped_against_nrm = 0usize;
    for tri in out_indices.chunks_exact(3) {
        let pa = Vec3::from(out_pos[tri[0] as usize]);
        let pb = Vec3::from(out_pos[tri[1] as usize]);
        let pc = Vec3::from(out_pos[tri[2] as usize]);
        let fn_out = (pb - pa).cross(pc - pa);
        let vn = Vec3::from(out_nrm[tri[0] as usize])
            + Vec3::from(out_nrm[tri[1] as usize])
            + Vec3::from(out_nrm[tri[2] as usize]);
        if fn_out.dot(vn) < 0.0 {
            flipped_against_nrm += 1;
        }
    }

    println!(
        "Decimated & Rigged: {} verts, {} tris | flipped_against_nrm={} | bounds min=({:.3},{:.3},{:.3}) max=({:.3},{:.3},{:.3})",
        out_pos.len(),
        out_indices.len() / 3,
        flipped_against_nrm,
        bmin.x,
        bmin.y,
        bmin.z,
        bmax.x,
        bmax.y,
        bmax.z
    );

    // Pack binary chunk
    let mut bin: Vec<u8> = Vec::new();
    let add_slice = |bin: &mut Vec<u8>, bytes: &[u8]| -> (usize, usize) {
        let off = align4(bin, 0);
        bin.extend_from_slice(bytes);
        (off, bytes.len())
    };

    let mut pos_bytes = Vec::with_capacity(out_pos.len() * 12);
    for p in &out_pos {
        for f in p {
            pos_bytes.extend_from_slice(&f.to_le_bytes());
        }
    }
    let (pos_off, pos_len) = add_slice(&mut bin, &pos_bytes);

    let mut nrm_bytes = Vec::with_capacity(out_nrm.len() * 12);
    for n in &out_nrm {
        for f in n {
            nrm_bytes.extend_from_slice(&f.to_le_bytes());
        }
    }
    let (nrm_off, nrm_len) = add_slice(&mut bin, &nrm_bytes);

    let mut uv_bytes = Vec::with_capacity(out_uv.len() * 8);
    for u in &out_uv {
        for f in u {
            uv_bytes.extend_from_slice(&f.to_le_bytes());
        }
    }
    let (uv_off, uv_len) = add_slice(&mut bin, &uv_bytes);

    let mut jnt_bytes = Vec::with_capacity(out_joints.len() * 4);
    for j in &out_joints {
        jnt_bytes.extend_from_slice(j);
    }
    let (jnt_off, jnt_len) = add_slice(&mut bin, &jnt_bytes);

    let mut wgt_bytes = Vec::with_capacity(out_weights.len() * 16);
    for w in &out_weights {
        for f in w {
            wgt_bytes.extend_from_slice(&f.to_le_bytes());
        }
    }
    let (wgt_off, wgt_len) = add_slice(&mut bin, &wgt_bytes);

    let mut idx_bytes = Vec::with_capacity(out_indices.len() * 4);
    for i in &out_indices {
        idx_bytes.extend_from_slice(&i.to_le_bytes());
    }
    let (idx_off, idx_len) = add_slice(&mut bin, &idx_bytes);

    let mut ibm_bytes = Vec::with_capacity(17 * 64);
    for b in &bones {
        let m = Mat4::from_translation(-b.pos).to_cols_array();
        for f in m {
            ibm_bytes.extend_from_slice(&f.to_le_bytes());
        }
    }
    let (ibm_off, ibm_len) = add_slice(&mut bin, &ibm_bytes);

    let mut img_bv_json = Vec::new();
    let mut img_json = Vec::new();
    let mut bv_idx = 7usize;
    for (mime, data) in &embedded_images {
        let (off, len) = add_slice(&mut bin, data);
        img_bv_json.push(format!(
            r#"{{"buffer":0,"byteOffset":{off},"byteLength":{len}}}"#
        ));
        img_json.push(format!(r#"{{"bufferView":{bv_idx},"mimeType":"{mime}"}}"#));
        bv_idx += 1;
    }
    align4(&mut bin, 0);

    // Build nodes: node 0 = mesh+skin, nodes 1..=17 = 17 bone hierarchy nodes
    let mut children_of: Vec<Vec<usize>> = vec![Vec::new(); 17];
    for (i, b) in bones.iter().enumerate() {
        if let Some(p) = b.parent {
            children_of[p].push(i + 1); // node index = bone + 1
        }
    }
    let mut nodes_json = vec![format!(
        r#"{{"name":"{character_name}_character","mesh":0,"skin":0}}"#
    )];
    for (i, b) in bones.iter().enumerate() {
        let rel = if let Some(p) = b.parent {
            b.pos - bones[p].pos
        } else {
            b.pos
        };
        let ch_str = if children_of[i].is_empty() {
            String::new()
        } else {
            let list: Vec<String> = children_of[i].iter().map(|c| c.to_string()).collect();
            format!(r#","children":[{}]"#, list.join(","))
        };
        nodes_json.push(format!(
            r#"{{"name":"{}","translation":[{:.6},{:.6},{:.6}]{}}}"#,
            b.name, rel.x, rel.y, rel.z, ch_str
        ));
    }

    let joint_nodes_list: Vec<String> = (1..=17).map(|i| i.to_string()).collect();
    let textures_block = if embedded_images.len() >= 3 {
        r#","textures":[{"sampler":0,"source":0},{"sampler":0,"source":1},{"sampler":0,"source":2}],"samplers":[{"magFilter":9729,"minFilter":9987,"wrapS":10497,"wrapT":10497}]"#
    } else {
        ""
    };
    let mat_block = if embedded_images.len() >= 3 {
        r#"{"pbrMetallicRoughness":{"baseColorTexture":{"index":0},"metallicRoughnessTexture":{"index":1},"metallicFactor":1.0,"roughnessFactor":1.0},"normalTexture":{"index":2}}"#
    } else {
        r#"{"pbrMetallicRoughness":{"baseColorFactor":[0.8,0.8,0.8,1.0],"metallicFactor":0.2,"roughnessFactor":0.7}}"#
    };

    let vcount = out_pos.len();
    let icount = out_indices.len();
    let json_str = format!(
        r#"{{"asset":{{"version":"2.0","generator":"CS3_AutoRigger"}},"scene":0,"scenes":[{{"nodes":[0,1]}}],"nodes":[{nodes}],"skins":[{{"inverseBindMatrices":6,"skeleton":1,"joints":[{joints}]}}],"meshes":[{{"name":"{character_name}_rigged_mesh","primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2,"JOINTS_0":3,"WEIGHTS_0":4}},"indices":5,"material":0}}]}}],"materials":[{mat}],"images":[{imgs}]{texs},"buffers":[{{"byteLength":{bin_len}}}],"bufferViews":[{{"buffer":0,"byteOffset":{pos_off},"byteLength":{pos_len},"target":34962}},{{"buffer":0,"byteOffset":{nrm_off},"byteLength":{nrm_len},"target":34962}},{{"buffer":0,"byteOffset":{uv_off},"byteLength":{uv_len},"target":34962}},{{"buffer":0,"byteOffset":{jnt_off},"byteLength":{jnt_len},"target":34962}},{{"buffer":0,"byteOffset":{wgt_off},"byteLength":{wgt_len},"target":34962}},{{"buffer":0,"byteOffset":{idx_off},"byteLength":{idx_len},"target":34963}},{{"buffer":0,"byteOffset":{ibm_off},"byteLength":{ibm_len}}}{extra_bvs}],"accessors":[{{"bufferView":0,"componentType":5126,"count":{vcount},"type":"VEC3","min":[{:.6},{:.6},{:.6}],"max":[{:.6},{:.6},{:.6}]}},{{"bufferView":1,"componentType":5126,"count":{vcount},"type":"VEC3"}},{{"bufferView":2,"componentType":5126,"count":{vcount},"type":"VEC2"}},{{"bufferView":3,"componentType":5121,"count":{vcount},"type":"VEC4"}},{{"bufferView":4,"componentType":5126,"count":{vcount},"type":"VEC4"}},{{"bufferView":5,"componentType":5125,"count":{icount},"type":"SCALAR"}},{{"bufferView":6,"componentType":5126,"count":17,"type":"MAT4"}}]}}"#,
        bmin.x,
        bmin.y,
        bmin.z,
        bmax.x,
        bmax.y,
        bmax.z,
        nodes = nodes_json.join(","),
        joints = joint_nodes_list.join(","),
        mat = mat_block,
        imgs = img_json.join(","),
        texs = textures_block,
        bin_len = bin.len(),
        extra_bvs = if img_bv_json.is_empty() {
            String::new()
        } else {
            format!(",{}", img_bv_json.join(","))
        },
    );

    let mut json_bytes = json_str.into_bytes();
    align4(&mut json_bytes, b' ');

    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut out_glb = Vec::with_capacity(total_len);
    out_glb.extend_from_slice(&0x46546C67u32.to_le_bytes()); // "glTF"
    out_glb.extend_from_slice(&2u32.to_le_bytes());
    out_glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    out_glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out_glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes()); // "JSON"
    out_glb.extend_from_slice(&json_bytes);
    out_glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out_glb.extend_from_slice(&0x004E4942u32.to_le_bytes()); // "BIN\0"
    out_glb.extend_from_slice(&bin);

    fs::write(out_path, &out_glb).expect("write sul_rigged.glb");
    println!(
        "Wrote {} ({:.2} MB)",
        out_path.display(),
        out_glb.len() as f64 / 1e6
    );

    // Self-verify written GLB via gltf::import
    let (vdoc, vbufs, vimgs) = gltf::import(out_path).expect("verify sul_rigged.glb import");
    assert_eq!(vdoc.skins().count(), 1, "expected 1 skin");
    let skin = vdoc.skins().next().unwrap();
    assert_eq!(skin.joints().count(), 17, "expected 17 joints");
    assert_eq!(vimgs.len(), 3, "expected 3 PBR textures");
    let vm = vdoc.meshes().next().unwrap();
    let vp = vm.primitives().next().unwrap();
    let vr = vp.reader(|b| Some(&vbufs[b.index()]));
    assert!(vr.read_joints(0).is_some(), "JOINTS_0 missing");
    assert!(vr.read_weights(0).is_some(), "WEIGHTS_0 missing");
    println!(
        "Verified {} OK (1 skin, 17 joints, 3 textures, JOINTS_0 + WEIGHTS_0 valid)",
        out_path.display()
    );
}
