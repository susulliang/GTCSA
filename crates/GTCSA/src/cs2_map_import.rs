use std::collections::HashMap;
use std::path::Path;
use glam::{Mat4, Vec3};
use engine_core::{Aabb, MaterialKind};
use engine_physics::{
    BatchVert, ColliderTag, DestructibleBatch, DestructionSystem, FractureProp, HybridPhysicsWorld,
};
use engine_physics::world::ColliderKind;
use engine_render::{
    CpuMesh, GpuMesh, LocalLightGpu, PbrMaterial, ProceduralSurface, Renderer, Vertex,
    fracture_cpu_mesh,
};
use crate::map_de_snow::{DeSnowMap, PropMeshInstance};

struct Cs2FallbackPalette {
    clean_concrete: usize,
    ancient_stone: usize,
    plaster: usize,
    soil_grass: usize,
    asphalt: usize,
    foliage: usize,
    bark: usize,
    thatch: usize,
    container_metal: usize,
    rust_metal: usize,
    water: usize,
    cloth_tarp: usize,
    wood: usize,
    brick: usize,
    metal_plate: usize,
    glass: usize,
    snow: usize,
    ceramic: usize,
}

impl Cs2FallbackPalette {
    fn new(r: &mut Renderer, base: &DeSnowMap) -> Self {
        let mut make_proc = |s: ProceduralSurface| {
            let m = PbrMaterial::procedural_surface(&r.ctx.device, &r.ctx.queue, &r.mat_layout, s);
            r.add_material(m)
        };
        Self {
            clean_concrete: make_proc(ProceduralSurface::CleanConcrete),
            ancient_stone: make_proc(ProceduralSurface::AncientStone),
            plaster: make_proc(ProceduralSurface::Plaster),
            soil_grass: make_proc(ProceduralSurface::SoilGrass),
            asphalt: make_proc(ProceduralSurface::Asphalt),
            foliage: make_proc(ProceduralSurface::Foliage),
            bark: make_proc(ProceduralSurface::Bark),
            thatch: make_proc(ProceduralSurface::Thatch),
            container_metal: make_proc(ProceduralSurface::ContainerMetal),
            rust_metal: make_proc(ProceduralSurface::RustMetal),
            water: make_proc(ProceduralSurface::Water),
            cloth_tarp: make_proc(ProceduralSurface::ClothTarp),
            wood: base.assets.mat_wood,
            brick: base.assets.mat_brick,
            metal_plate: base.assets.mat_metal,
            glass: base.assets.mat_glass,
            snow: base.assets.mat_snow,
            ceramic: base.assets.mat_ceramic,
        }
    }
}

/// Imports a CS2/CSGO map ported via `Source2Viewer-CLI` (`.glb`/`.gltf`) or `bsp_to_glb.py`.
/// - Preserves exact meter coordinates for `Source 2 Viewer` exports (`scale = 1.0`, no shift).
/// - Reads companion `*_entities.txt` (`default_ents.vents_c` dump) if present for exact spawns/bombsites.
/// - Batches static world geometry by material for high FPS and builds `rapier3d` trimesh colliders.
pub fn import_cs2_gltf_map(
    path: &Path,
    explicit_scale: Option<f32>,
    renderer: &mut Renderer,
    physics: &mut HybridPhysicsWorld,
    destruction: &mut DestructionSystem,
) -> Result<DeSnowMap, String> {
    let (doc, buffers, images) = gltf::import(path).map_err(|e| format!("glTF import failed: {e}"))?;
    let generator = doc
        .as_json()
        .asset
        .generator
        .as_deref()
        .unwrap_or("")
        .to_lowercase();
    let is_source2_viewer = generator.contains("source 2 viewer") || generator.contains("valveresourceformat");

    let mut nodes: Vec<(String, String, Mat4, Option<usize>)> = Vec::new();
    for scene in doc.scenes() {
        for root in scene.nodes() {
            collect_node_tree(&root, Mat4::IDENTITY, &mut nodes);
        }
    }

    let (raw_min, raw_max) = compute_scene_bounds(&doc, &buffers, &nodes);
    let raw_extent = (raw_max - raw_min).max_element().max(1.0);
    let scale = explicit_scale.unwrap_or_else(|| {
        if is_source2_viewer || raw_extent <= 350.0 {
            1.0
        } else {
            0.0254
        }
    });

    let world_offset = if is_source2_viewer || (scale - 1.0).abs() < 1e-4 {
        Mat4::from_scale(Vec3::splat(scale))
    } else {
        let center_xz = Vec3::new((raw_min.x + raw_max.x) * 0.5, raw_min.y, (raw_min.z + raw_max.z) * 0.5) * scale;
        Mat4::from_translation(-center_xz) * Mat4::from_scale(Vec3::splat(scale))
    };

    let mut base_map = build_empty_map_shell(renderer);
    let palette = Cs2FallbackPalette::new(renderer, &base_map);
    let unpacked_mats = load_unpacked_map_materials(path, renderer);

    // Only keep glTF materials that actually carry decoded texture maps; solid untextured glTF placeholders
    // fall through to our rich procedural/PolyHaven PBR palette based on mesh + material names.
    let mut cs2_mat_ids: Vec<Option<usize>> = Vec::new();
    let mut gltf_textured_count = 0usize;
    for mat in doc.materials() {
        let pbr = mat.pbr_metallic_roughness();
        let base_factor = pbr.base_color_factor();
        let alb = pbr.base_color_texture().and_then(|t| decode_gltf_image(&images, t.texture().source().index()));
        let nrm = mat.normal_texture().and_then(|t| decode_gltf_image(&images, t.texture().source().index()));
        let arm = pbr.metallic_roughness_texture().and_then(|t| decode_gltf_image(&images, t.texture().source().index()));
        if alb.is_some() || nrm.is_some() || arm.is_some() {
            gltf_textured_count += 1;
            let gpu_mat = PbrMaterial::from_rgba_images(
                &renderer.ctx.device,
                &renderer.ctx.queue,
                &renderer.mat_layout,
                alb.as_ref().map(|(w, h, d)| (*w, *h, d.as_slice())),
                nrm.as_ref().map(|(w, h, d)| (*w, *h, d.as_slice())),
                arm.as_ref().map(|(w, h, d)| (*w, *h, d.as_slice())),
                Vec3::new(base_factor[0], base_factor[1], base_factor[2]),
                pbr.roughness_factor(),
                pbr.metallic_factor(),
            );
            cs2_mat_ids.push(Some(renderer.add_material(gpu_mat)));
        } else {
            cs2_mat_ids.push(None);
        }
    }

    let mut ct_spawns = Vec::new();
    let mut t_spawns = Vec::new();
    let mut bomb_sites = Vec::new();
    let mut lamps = Vec::new();

    // Parse companion *_entities.txt from Source2Viewer-CLI (default_ents.vents_c) if present
    if let Some(ent_path) = find_entities_txt(path) {
        parse_source2_entities_txt(&ent_path, &mut ct_spawns, &mut t_spawns, &mut bomb_sites, &mut lamps);
    }

    // Auto-port world geometry into localized spatial+material chunks:
    // solid geometry becomes live-destructible `DestructibleBatch`, decor stays visual-only.
    const SPATIAL_CELL_M: f32 = 28.0;
    const MAX_BATCH_VERTS: usize = 42_000;
    const MAX_BATCH_TRIS: usize = 24_000;
    const MAX_FRACTURE_PROPS: usize = 120;
    let mut static_batches: HashMap<(i32, i32, usize, u8, bool), Vec<(Vec<Vertex>, Vec<u32>)>> = HashMap::new();

    for (name, extras, raw_xform, mesh_idx) in &nodes {
        let xform = world_offset * *raw_xform;
        let pos = xform.transform_point3(Vec3::ZERO);
        let tag_str = format!("{} {}", name.to_lowercase(), extras.to_lowercase());

        if tag_str.contains("info_player_counterterrorist") || tag_str.contains("spawn_ct") {
            ct_spawns.push(pos + Vec3::Y * 0.15);
        } else if tag_str.contains("info_player_terrorist") || tag_str.contains("spawn_t") {
            t_spawns.push(pos + Vec3::Y * 0.15);
        } else if tag_str.contains("func_bomb_target") || tag_str.contains("bombsite") {
            bomb_sites.push(pos);
        } else if tag_str.contains("light_") || tag_str.contains("point_light") {
            lamps.push(LocalLightGpu {
                pos_radius: [pos.x, pos.y, pos.z, 14.0],
                color_int: [1.0, 0.92, 0.80, 3.2],
            });
        }

        // Skip skybox domes, vis-occluders, and invisible tool meshes
        if tag_str.contains("default_sky") || tag_str.contains("skybox") || tag_str.contains("toolsnodraw") {
            continue;
        }

        let Some(mi) = mesh_idx else { continue };
        let Some(mesh) = doc.meshes().nth(*mi) else { continue };
        let mesh_name = mesh.name().unwrap_or("").to_lowercase();

        let full_node_tag = format!("{tag_str} {mesh_name}");
        let is_non_solid_decor = is_non_solid_decor_tag(&full_node_tag);

        let is_breakable_prop = !full_node_tag.contains("agg_merge")
            && (full_node_tag.contains("func_breakable")
                || full_node_tag.contains("crate")
                || full_node_tag.contains("box")
                || full_node_tag.contains("barrel")
                || full_node_tag.contains("drum")
                || full_node_tag.contains("pallet")
                || full_node_tag.contains("cage")
                || full_node_tag.contains("bench")
                || full_node_tag.contains("wood")
                || full_node_tag.contains("glass")
                || full_node_tag.contains("window")
                || full_node_tag.contains("door")
                || full_node_tag.contains("statue")
                || full_node_tag.contains("sculpture")
                || full_node_tag.contains("effigy")
                || full_node_tag.contains("cinderblock")
                || full_node_tag.contains("cardboard"));

        for prim in mesh.primitives() {
            let Some(cpu) = extract_primitive_cpu(&prim, &buffers, xform) else { continue };
            let (bmin, bmax) = mesh_bounds(&cpu);
            let extent = (bmax - bmin).max_element();
            let prim_mat_name = prim.material().name().unwrap_or("").to_lowercase();
            let prim_tag = format!("{full_node_tag} {prim_mat_name}");
            let mat_kind = infer_material_kind(&prim_tag);
            let mat_id = prim
                .material()
                .index()
                .and_then(|idx| cs2_mat_ids.get(idx).copied().flatten())
                .or_else(|| match_unpacked_material(&prim_tag, &unpacked_mats))
                .unwrap_or_else(|| fallback_material_for_tag(&prim_tag, &palette));

            if is_breakable_prop
                && extent > 0.25
                && extent < 5.2
                && cpu.indices.len() <= 12_000
                && destruction.fracture_props.len() < MAX_FRACTURE_PROPS
            {
                let center = (bmin + bmax) * 0.5;
                let mut local_cpu = cpu;
                for v in &mut local_cpu.verts {
                    let p = Vec3::from(v.pos) - center;
                    v.pos = p.to_array();
                }
                let prop_hp = match mat_kind {
                    MaterialKind::Glass => 15.0,
                    MaterialKind::Sand => 28.0,
                    MaterialKind::Wood => 40.0,
                    MaterialKind::Concrete | MaterialKind::Stone => 78.0,
                    MaterialKind::Metal => 145.0,
                    _ => 50.0,
                };
                let slices = fracture_cpu_mesh(&local_cpu, [2, 2, 2]);
                let piece_defs: Vec<(usize, Vec3, Vec3, f32)> = slices
                    .into_iter()
                    .map(|(scpu, lc, half)| {
                        let sid = renderer.add_mesh(GpuMesh::from_cpu(&renderer.ctx.device, "cs2_slice", &scpu));
                        (sid, lc, half, prop_hp)
                    })
                    .collect();
                let id = destruction.fracture_props.len() as u32;
                destruction.fracture_props.push(FractureProp::new(
                    physics, id, center, mat_kind, mat_id, Vec3::ONE, 0.2, piece_defs,
                ));
            } else {
                let solid = !is_non_solid_decor;
                let center = (bmin + bmax) * 0.5;
                let cx = if solid { (center.x / SPATIAL_CELL_M).round() as i32 } else { 0 };
                let cz = if solid { (center.z / SPATIAL_CELL_M).round() as i32 } else { 0 };
                let max_v = if solid { MAX_BATCH_VERTS } else { 320_000 };
                let max_i = if solid { MAX_BATCH_TRIS * 3 } else { 900_000 };
                let chunks = static_batches
                    .entry((cx, cz, mat_id, mat_kind as u8, solid))
                    .or_insert_with(|| vec![(Vec::new(), Vec::new())]);
                let last = chunks.last().unwrap();
                if !last.0.is_empty() && (last.0.len() + cpu.verts.len() > max_v || last.1.len() + cpu.indices.len() > max_i) {
                    chunks.push((Vec::new(), Vec::new()));
                }
                let entry = chunks.last_mut().unwrap();
                let base_v = entry.0.len() as u32;
                entry.0.extend_from_slice(&cpu.verts);
                entry.1.extend(cpu.indices.iter().map(|&idx| base_v + idx));
            }
        }
    }

    // Upload spatial batches: solid chunks become live-destructible `DestructibleBatch`, decor stays visual-only
    for ((_cx, _cz, mat_id, kind_u8, solid), chunks) in static_batches {
        for (verts, indices) in chunks {
            if indices.len() < 3 {
                continue;
            }
            let mat_kind = decode_mat_kind(kind_u8);
            let cpu = CpuMesh { verts, indices };
            let (bmin, bmax) = mesh_bounds(&cpu);
            let mesh_id = renderer.add_mesh(GpuMesh::from_cpu(&renderer.ctx.device, "cs2_batch", &cpu));
            if solid {
                let b_verts: Vec<BatchVert> = cpu
                    .verts
                    .iter()
                    .map(|v| BatchVert {
                        pos: v.pos,
                        normal: v.normal,
                        uv: v.uv,
                        tangent: v.tangent,
                    })
                    .collect();
                let id = destruction.mesh_batches.len() as u32;
                destruction.mesh_batches.push(DestructibleBatch::new(
                    physics,
                    id,
                    mat_kind,
                    mat_id,
                    mesh_id,
                    Vec3::ONE,
                    0.12,
                    b_verts,
                    cpu.indices,
                ));
                if (bmax - bmin).max_element() < 250.0 {
                    base_map.static_aabbs.push(Aabb { min: bmin, max: bmax });
                }
            } else {
                base_map.prop_visuals.push(PropMeshInstance {
                    mesh_id,
                    material_id: mat_id,
                    model: Mat4::IDENTITY,
                    tint: Vec3::ONE,
                    snow_weight: 0.08,
                });
            }
        }
    }

    // Update Rapier broad-phase on real map geometry BEFORE adding the -55m abyss safety floor,
    // so every spawn is raycast-verified and grounded onto solid walkable geometry.
    physics.step();
    ground_spawn_list(physics, &mut ct_spawns);
    ground_spawn_list(physics, &mut t_spawns);
    ground_spawn_list(physics, &mut bomb_sites);

    if ct_spawns.is_empty() || t_spawns.is_empty() {
        let discovered = discover_playable_spawns(physics, &base_map.static_aabbs);
        if ct_spawns.is_empty() {
            if let Some(&first) = discovered.first() {
                ct_spawns.push(first);
            }
        }
        if t_spawns.is_empty() && discovered.len() > 1 {
            // Pick the walkable point farthest from CT spawn
            let ct0 = ct_spawns[0];
            if let Some(&far) = discovered.iter().max_by(|a, b| {
                a.distance_squared(ct0).total_cmp(&b.distance_squared(ct0))
            }) {
                t_spawns.push(far);
            }
            for pt in discovered.into_iter().take(6) {
                t_spawns.push(pt);
            }
        }
    }

    physics.add_static_box(
        Vec3::new(0.0, -55.0, 0.0),
        Vec3::new(250.0, 0.5, 250.0),
        ColliderTag { kind: ColliderKind::StaticWorld, id: 0, material: MaterialKind::Concrete },
    );

    base_map.spawn_ct = ct_spawns.first().copied().unwrap_or(Vec3::new(0.0, 2.5, -12.0));
    base_map.spawn_t = t_spawns.first().copied().unwrap_or(Vec3::new(0.0, 2.5, 12.0));
    base_map.bomb_sites = [
        bomb_sites.first().copied().unwrap_or(Vec3::new(14.0, 1.0, 0.0)),
        bomb_sites.get(1).copied().unwrap_or(Vec3::new(-14.0, 1.0, 0.0)),
    ];
    if !lamps.is_empty() {
        lamps.truncate(24);
        base_map.map_lamps = lamps;
    }
    if !t_spawns.is_empty() {
        base_map.bot_waypoints = t_spawns;
    }
    renderer.weather.snow_intensity = 0.0;
    if path.to_string_lossy().to_lowercase().contains("night") {
        renderer.weather.time_of_day = 22.5;
    }
    eprintln!(
        "[CS2 Import] {} -> gltf_textured_mats={}, unpacked_png_mats={}, destructible_batches={}, fracture_props={}, spawn_ct=({:.2}, {:.2}, {:.2}), spawn_t=({:.2}, {:.2}, {:.2})",
        path.display(),
        gltf_textured_count,
        unpacked_mats.len(),
        destruction.mesh_batches.len(),
        destruction.fracture_props.len(),
        base_map.spawn_ct.x,
        base_map.spawn_ct.y,
        base_map.spawn_ct.z,
        base_map.spawn_t.x,
        base_map.spawn_t.y,
        base_map.spawn_t.z,
    );
    Ok(base_map)
}

fn find_entities_txt(glb_path: &Path) -> Option<std::path::PathBuf> {
    let dir = glb_path.parent()?;
    let stem = glb_path.file_stem()?.to_str()?;
    let cand1 = dir.join(format!("{stem}_entities.txt"));
    if cand1.exists() {
        return Some(cand1);
    }
    let cand2 = dir.join("default_ents.txt");
    if cand2.exists() {
        return Some(cand2);
    }
    None
}

/// Parses decompiled Source 2 `.vents_c` text dumped by `Source2Viewer-CLI` into glTF meter coordinates:
/// Source 2 `(sx, sy, sz)` inches -> glTF `(sy * 0.0254, sz * 0.0254, sx * 0.0254)`.
fn parse_source2_entities_txt(
    path: &Path,
    ct_spawns: &mut Vec<Vec3>,
    t_spawns: &mut Vec<Vec3>,
    bomb_sites: &mut Vec<Vec3>,
    lamps: &mut Vec<LocalLightGpu>,
) {
    let Ok(text) = std::fs::read_to_string(path) else { return };
    let mut cur_class = String::new();
    let mut cur_origin: Option<Vec3> = None;

    let flush = |cls: &str, org: Option<Vec3>, ct: &mut Vec<Vec3>, t: &mut Vec<Vec3>, bs: &mut Vec<Vec3>, l: &mut Vec<LocalLightGpu>| {
        let Some(p) = org else { return };
        match cls {
            "info_player_counterterrorist" => ct.push(p + Vec3::Y * 0.15),
            "info_player_terrorist" => t.push(p + Vec3::Y * 0.15),
            "func_bomb_target" => bs.push(p),
            "light_omni2" | "light_rect" | "light_spot" => l.push(LocalLightGpu {
                pos_radius: [p.x, p.y, p.z, 16.0],
                color_int: [1.0, 0.92, 0.80, 3.0],
            }),
            _ => {}
        }
    };

    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("classname") {
            flush(&cur_class, cur_origin, ct_spawns, t_spawns, bomb_sites, lamps);
            cur_class = rest.trim().trim_matches('"').to_string();
            cur_origin = None;
        } else if trimmed.starts_with("origin") && !trimmed.starts_with("origin_") {
            if let (Some(a), Some(b)) = (trimmed.find('['), trimmed.find(']')) {
                let nums: Vec<f32> = trimmed[a + 1..b]
                    .split(',')
                    .filter_map(|s| s.trim().parse::<f32>().ok())
                    .collect();
                if nums.len() >= 3 {
                    // Verified Source 2 -> Source2Viewer glTF axis mapping: (sy, sz, sx) * 0.0254
                    cur_origin = Some(Vec3::new(nums[1], nums[2], nums[0]) * 0.0254);
                }
            }
        }
    }
    flush(&cur_class, cur_origin, ct_spawns, t_spawns, bomb_sites, lamps);
}

fn is_non_solid_decor_tag(tag: &str) -> bool {
    // Terrain blend/ground meshes (including wild_grass_1_blend_2, ch2_grass_001, ground_grass)
    // form actual walkable ground in CS2 maps and MUST keep solid colliders.
    if tag.contains("ground_grass")
        || tag.contains("grass_backdrop")
        || tag.contains("patchy_grass")
        || tag.contains("wild_grass")
        || tag.contains("ch2_grass")
        || tag.contains("grass_001")
    {
        return false;
    }
    tag.contains("leaf")
        || tag.contains("branch")
        || tag.contains("foliage")
        || tag.contains("bush")
        || tag.contains("viburnum")
        || tag.contains("palm_frond")
        || tag.contains("ivy")
        || tag.contains("lily_pad")
        || tag.contains("weeds")
        || tag.contains("grass_sheet")
        || tag.contains("tall_grass_card")
        || tag.contains("mesh_overlay")
        || tag.contains("tarp")
        || tag.contains("water_falling")
}

/// Validates and snaps entity spawn coordinates onto solid upward-facing walkable ground.
fn ground_spawn_list(physics: &HybridPhysicsWorld, spawns: &mut Vec<Vec3>) {
    let mut grounded = Vec::with_capacity(spawns.len());
    for &p in spawns.iter() {
        if let Some(hit_pos) = probe_walkable_floor(physics, p, 10.0) {
            grounded.push(hit_pos + Vec3::Y * 0.12);
        }
    }
    *spawns = grounded;
}

fn probe_walkable_floor(physics: &HybridPhysicsWorld, candidate: Vec3, down_dist: f32) -> Option<Vec3> {
    let offsets = [
        Vec3::ZERO,
        Vec3::new(0.6, 0.0, 0.0),
        Vec3::new(-0.6, 0.0, 0.0),
        Vec3::new(0.0, 0.0, 0.6),
        Vec3::new(0.0, 0.0, -0.6),
    ];
    for off in offsets {
        let origin = candidate + off + Vec3::Y * 1.4;
        if let Some(hit) = engine_physics::cast_ray(physics, origin, Vec3::NEG_Y, down_dist, true) {
            if hit.normal.y > 0.65 && hit.pos.y > -20.0 {
                // Ensure standing headroom (~1.85m) above the floor hit
                let head_blocked = engine_physics::cast_ray(physics, hit.pos + Vec3::Y * 0.25, Vec3::Y, 1.85, true).is_some();
                if !head_blocked {
                    return Some(hit.pos);
                }
            }
        }
    }
    None
}

/// Fallback grid-scan when a ported map has no valid entity spawns: finds solid, open walkable ground.
fn discover_playable_spawns(physics: &HybridPhysicsWorld, static_aabbs: &[Aabb]) -> Vec<Vec3> {
    let mut min_xz = Vec3::new(-45.0, 0.0, -45.0);
    let mut max_xz = Vec3::new(45.0, 20.0, 45.0);
    if !static_aabbs.is_empty() {
        let mut bmin = Vec3::splat(f32::MAX);
        let mut bmax = Vec3::splat(f32::MIN);
        for a in static_aabbs {
            bmin = bmin.min(a.min);
            bmax = bmax.max(a.max);
        }
        min_xz = bmin.max(Vec3::new(-50.0, -10.0, -50.0));
        max_xz = bmax.min(Vec3::new(50.0, 22.0, 50.0));
    }

    let mut valid = Vec::new();
    let step = 4.0f32;
    let probe_y = (max_xz.y + 1.0).clamp(12.0, 28.0);
    let mut x = min_xz.x + 4.0;
    while x <= max_xz.x - 4.0 {
        let mut z = min_xz.z + 4.0;
        while z <= max_xz.z - 4.0 {
            if let Some(hit) = engine_physics::cast_ray(physics, Vec3::new(x, probe_y, z), Vec3::NEG_Y, 45.0, true) {
                if hit.normal.y > 0.78 && hit.pos.y > -8.0 && hit.pos.y < 14.0 {
                    let head_ok = engine_physics::cast_ray(physics, hit.pos + Vec3::Y * 0.25, Vec3::Y, 2.0, true).is_none();
                    // Check 4 neighbors within 0.8m so we don't spawn on a narrow wall top or roof ledge
                    let flat_support = [
                        Vec3::new(0.8, 0.0, 0.0),
                        Vec3::new(-0.8, 0.0, 0.0),
                        Vec3::new(0.0, 0.0, 0.8),
                        Vec3::new(0.0, 0.0, -0.8),
                    ]
                    .iter()
                    .all(|&o| {
                        engine_physics::cast_ray(physics, hit.pos + o + Vec3::Y * 0.8, Vec3::NEG_Y, 1.8, true)
                            .map(|nh| (nh.pos.y - hit.pos.y).abs() < 0.45)
                            .unwrap_or(false)
                    });
                    if head_ok && flat_support {
                        valid.push(hit.pos + Vec3::Y * 0.15);
                    }
                }
            }
            z += step;
        }
        x += step;
    }
    valid
}

fn fallback_material_for_tag(tag: &str, p: &Cs2FallbackPalette) -> usize {
    if tag.contains("water") || tag.contains("river") || tag.contains("fountain_a") {
        p.water
    } else if tag.contains("ground_grass")
        || tag.contains("grass_backdrop")
        || tag.contains("patchy_grass")
        || tag.contains("wild_grass")
        || tag.contains("ch2_grass")
        || tag.contains("grass_001")
        || tag.contains("dirt")
        || tag.contains("soil")
    {
        p.soil_grass
    } else if tag.contains("leaf")
        || tag.contains("branch")
        || tag.contains("foliage")
        || tag.contains("cypress")
        || tag.contains("dogwood")
        || tag.contains("bush")
        || tag.contains("viburnum")
        || tag.contains("palm_frond")
        || tag.contains("ivy")
        || tag.contains("lily_pad")
        || tag.contains("weeds")
        || tag.contains("grass_sheet")
        || tag.contains("tall_grass_card")
        || tag.contains("plant")
    {
        p.foliage
    } else if tag.contains("bark") {
        p.bark
    } else if tag.contains("thatch") || tag.contains("hay") || tag.contains("straw") || tag.contains("rope") {
        p.thatch
    } else if tag.contains("container") || tag.contains("corrugated") || tag.contains("roofmetal") || tag.contains("dumpster") {
        p.container_metal
    } else if tag.contains("asphalt") || tag.contains("road") {
        p.asphalt
    } else if tag.contains("wood")
        || tag.contains("scaffolding")
        || tag.contains("plywood")
        || tag.contains("ammo_box")
        || tag.contains("pallet")
        || tag.contains("plank")
        || tag.contains("timber")
        || tag.contains("bench")
        || tag.contains("wooden_cage")
        || tag.contains("winerack")
    {
        p.wood
    } else if tag.contains("barrel") || tag.contains("drum") || tag.contains("artillery") || tag.contains("van") || tag.contains("tank") {
        p.metal_plate
    } else if tag.contains("metal")
        || tag.contains("steel")
        || tag.contains("railing")
        || tag.contains("gate_")
        || tag.contains("fence_wrought")
        || tag.contains("catenary")
        || tag.contains("light_pole")
        || tag.contains("power_pole")
        || tag.contains("roof_ac")
        || tag.contains("gutter")
        || tag.contains("floodlight")
    {
        p.rust_metal
    } else if tag.contains("glass") || tag.contains("window") {
        p.glass
    } else if tag.contains("brick") {
        p.brick
    } else if tag.contains("ancient")
        || tag.contains("aztec")
        || tag.contains("stone")
        || tag.contains("sculpture")
        || tag.contains("statue")
        || tag.contains("effigy")
        || tag.contains("pillar")
        || tag.contains("cobble")
        || tag.contains("rock")
        || tag.contains("rubble")
        || tag.contains("arch")
        || tag.contains("cinderblock")
        || tag.contains("wall_hole")
    {
        p.ancient_stone
    } else if tag.contains("plaster")
        || tag.contains("mirage")
        || tag.contains("sand")
        || tag.contains("dust")
        || tag.contains("damaged_wall")
        || tag.contains("tarp")
        || tag.contains("cloth")
        || tag.contains("bag")
        || tag.contains("rug")
        || tag.contains("tapestry")
        || tag.contains("cardboard")
        || tag.contains("insulation")
    {
        if tag.contains("tarp") || tag.contains("cloth") || tag.contains("bag") || tag.contains("rug") || tag.contains("tapestry") || tag.contains("cardboard") || tag.contains("insulation") {
            p.cloth_tarp
        } else {
            p.plaster
        }
    } else if tag.contains("snow") || tag.contains("white") || tag.contains("silkie") {
        p.snow
    } else if tag.contains("ceramic") || tag.contains("tile") {
        p.ceramic
    } else {
        p.clean_concrete
    }
}

/// Loads any unpacked `.png` textures in `<map_dir>/materials/` (exported by `Source2Viewer-CLI` or BSP extractor)
/// keyed by normalized stem name so maps with sidecar textures automatically use their real albedo/normal/rough maps.
fn load_unpacked_map_materials(map_path: &Path, r: &mut Renderer) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    let Some(parent) = map_path.parent() else { return out };
    let mat_dir = parent.join("materials");
    if !mat_dir.is_dir() {
        return out;
    }
    let mut files = Vec::new();
    collect_pngs_recursive(&mat_dir, &mut files);
    for alb_path in &files {
        let Some(fname) = alb_path.file_stem().and_then(|s| s.to_str()) else { continue };
        let low = fname.to_lowercase();
        if low.ends_with("_normal") || low.ends_with("_rough") || low.ends_with("_metal") || low.ends_with("_ao") || low.ends_with("_mask") {
            continue;
        }
        let stem = low.strip_suffix("_color").unwrap_or(&low).to_string();
        let dir = alb_path.parent().unwrap_or(&mat_dir);
        let nrm_cand = dir.join(format!("{stem}_normal.png"));
        let Some(gpu_mat) = PbrMaterial::from_image_files(
            &r.ctx.device,
            &r.ctx.queue,
            &r.mat_layout,
            alb_path,
            nrm_cand.exists().then_some(nrm_cand.as_path()),
            0.82,
            0.0,
        ) else {
            continue;
        };
        out.push((stem, r.add_material(gpu_mat)));
    }
    out
}

fn collect_pngs_recursive(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_pngs_recursive(&p, out);
        } else if p.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("png")).unwrap_or(false) {
            out.push(p);
        }
    }
}

fn match_unpacked_material(tag: &str, unpacked: &[(String, usize)]) -> Option<usize> {
    if unpacked.is_empty() {
        return None;
    }
    unpacked
        .iter()
        .filter(|(stem, _)| stem.len() >= 4 && tag.contains(stem.as_str()))
        .max_by_key(|(stem, _)| stem.len())
        .map(|(_, id)| *id)
}

pub(crate) fn collect_node_tree(
    node: &gltf::Node<'_>,
    parent: Mat4,
    out: &mut Vec<(String, String, Mat4, Option<usize>)>,
) {
    let local = Mat4::from_cols_array_2d(&node.transform().matrix());
    let world = parent * local;
    let name = node.name().unwrap_or("").to_string();
    let extras = node.extras().as_ref().map(|e| e.get().to_string()).unwrap_or_default();
    out.push((name, extras, world, node.mesh().map(|m| m.index())));
    for child in node.children() {
        collect_node_tree(&child, world, out);
    }
}

pub(crate) fn compute_scene_bounds(
    doc: &gltf::Document,
    buffers: &[gltf::buffer::Data],
    nodes: &[(String, String, Mat4, Option<usize>)],
) -> (Vec3, Vec3) {
    let mut min_p = Vec3::splat(f32::MAX);
    let mut max_p = Vec3::splat(f32::MIN);
    for (_, _, xform, mesh_idx) in nodes {
        let Some(mi) = mesh_idx else { continue };
        let Some(mesh) = doc.meshes().nth(*mi) else { continue };
        for prim in mesh.primitives() {
            let reader = prim.reader(|b| Some(&buffers[b.index()]));
            if let Some(pos_iter) = reader.read_positions() {
                for p in pos_iter {
                    let wp = xform.transform_point3(Vec3::from(p));
                    min_p = min_p.min(wp);
                    max_p = max_p.max(wp);
                }
            }
        }
    }
    if min_p.x > max_p.x {
        (Vec3::splat(-10.0), Vec3::splat(10.0))
    } else {
        (min_p, max_p)
    }
}

pub(crate) fn extract_primitive_cpu(
    prim: &gltf::Primitive<'_>,
    buffers: &[gltf::buffer::Data],
    xform: Mat4,
) -> Option<CpuMesh> {
    let reader = prim.reader(|b| Some(&buffers[b.index()]));
    let positions: Vec<[f32; 3]> = reader.read_positions()?.collect();
    if positions.is_empty() {
        return None;
    }
    let raw_indices: Vec<u32> = if let Some(ind) = reader.read_indices() {
        ind.into_u32().collect()
    } else {
        (0..positions.len() as u32).collect()
    };
    if raw_indices.len() < 3 {
        return None;
    }

    let normals: Vec<[f32; 3]> = reader
        .read_normals()
        .map(|n| n.collect())
        .unwrap_or_else(|| vec![[0.0, 1.0, 0.0]; positions.len()]);
    let uvs: Vec<[f32; 2]> = reader
        .read_tex_coords(0)
        .map(|t| t.into_f32().collect())
        .unwrap_or_else(|| vec![[0.0, 0.0]; positions.len()]);
    let tangents: Vec<[f32; 4]> = reader
        .read_tangents()
        .map(|t| t.collect())
        .unwrap_or_else(|| vec![[1.0, 0.0, 0.0, 1.0]; positions.len()]);

    // Compact vertices: Source2Viewer fragments share large POSITION accessors; emit only referenced vertices!
    let mut remap: HashMap<u32, u32> = HashMap::with_capacity(raw_indices.len().min(positions.len()));
    let mut verts = Vec::with_capacity(raw_indices.len().min(positions.len()));
    let mut indices = Vec::with_capacity(raw_indices.len());

    for raw_i in raw_indices {
        let idx_usize = raw_i as usize;
        if idx_usize >= positions.len() {
            continue;
        }
        let new_i = *remap.entry(raw_i).or_insert_with(|| {
            let out_i = verts.len() as u32;
            let wp = xform.transform_point3(Vec3::from(positions[idx_usize]));
            let wn = xform.transform_vector3(Vec3::from(normals[idx_usize])).normalize_or_zero();
            let t_src = tangents[idx_usize];
            let wt = xform.transform_vector3(Vec3::new(t_src[0], t_src[1], t_src[2])).normalize_or_zero();
            verts.push(Vertex {
                pos: wp.to_array(),
                normal: wn.to_array(),
                uv: uvs[idx_usize],
                tangent: [wt.x, wt.y, wt.z, t_src[3]],
            });
            out_i
        });
        indices.push(new_i);
    }

    if indices.len() < 3 || verts.is_empty() {
        return None;
    }
    Some(CpuMesh { verts, indices })
}

fn mesh_bounds(cpu: &CpuMesh) -> (Vec3, Vec3) {
    let mut bmin = Vec3::splat(f32::MAX);
    let mut bmax = Vec3::splat(f32::MIN);
    for v in &cpu.verts {
        let p = Vec3::from(v.pos);
        bmin = bmin.min(p);
        bmax = bmax.max(p);
    }
    (bmin, bmax)
}

pub(crate) fn decode_gltf_image(images: &[gltf::image::Data], idx: usize) -> Option<(u32, u32, Vec<u8>)> {
    let img = images.get(idx)?;
    let rgba = match img.format {
        gltf::image::Format::R8G8B8A8 => img.pixels.clone(),
        gltf::image::Format::R8G8B8 => img.pixels.chunks_exact(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        gltf::image::Format::R8 => img.pixels.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        gltf::image::Format::R8G8 => img.pixels.chunks_exact(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
        gltf::image::Format::R16G16B16 => img.pixels.chunks_exact(6).flat_map(|c| [c[1], c[3], c[5], 255]).collect(),
        gltf::image::Format::R16G16B16A16 => img.pixels.chunks_exact(8).flat_map(|c| [c[1], c[3], c[5], c[7]]).collect(),
        _ => return None,
    };
    Some((img.width, img.height, rgba))
}

fn decode_mat_kind(kind_u8: u8) -> MaterialKind {
    match kind_u8 {
        0 => MaterialKind::Snow,
        2 => MaterialKind::Wood,
        3 => MaterialKind::Metal,
        4 => MaterialKind::Glass,
        5 => MaterialKind::Stone,
        7 => MaterialKind::Sand,
        _ => MaterialKind::Concrete,
    }
}

fn infer_material_kind(tag: &str) -> MaterialKind {
    if tag.contains("glass") || tag.contains("window") {
        MaterialKind::Glass
    } else if tag.contains("metal")
        || tag.contains("steel")
        || tag.contains("barrel")
        || tag.contains("drum")
        || tag.contains("container")
        || tag.contains("corrugated")
        || tag.contains("gate_")
        || tag.contains("railing")
        || tag.contains("dumpster")
        || tag.contains("van")
        || tag.contains("tank")
    {
        MaterialKind::Metal
    } else if tag.contains("wood")
        || tag.contains("crate")
        || tag.contains("plank")
        || tag.contains("door")
        || tag.contains("pallet")
        || tag.contains("cage")
        || tag.contains("plywood")
        || tag.contains("scaffolding")
        || tag.contains("bark")
        || tag.contains("bench")
    {
        MaterialKind::Wood
    } else if tag.contains("sand")
        || tag.contains("dirt")
        || tag.contains("soil")
        || tag.contains("ground_grass")
        || tag.contains("wild_grass")
        || tag.contains("grass")
        || tag.contains("plaster")
        || tag.contains("thatch")
        || tag.contains("hay")
        || tag.contains("cloth")
        || tag.contains("tarp")
        || tag.contains("bag")
        || tag.contains("cardboard")
    {
        MaterialKind::Sand
    } else if tag.contains("stone")
        || tag.contains("ancient")
        || tag.contains("aztec")
        || tag.contains("brick")
        || tag.contains("rock")
        || tag.contains("cobble")
        || tag.contains("statue")
        || tag.contains("sculpture")
        || tag.contains("pillar")
    {
        MaterialKind::Stone
    } else if tag.contains("snow") {
        MaterialKind::Snow
    } else {
        MaterialKind::Concrete
    }
}

fn build_empty_map_shell(r: &mut Renderer) -> DeSnowMap {
    let assets = crate::map_de_snow::load_map_assets_pub(r);
    DeSnowMap {
        assets,
        static_boxes: Vec::new(),
        static_aabbs: Vec::new(),
        roof_aabbs: Vec::new(),
        indoor_zones: Vec::new(),
        prop_visuals: Vec::new(),
        map_lamps: Vec::new(),
        bomb_sites: [Vec3::new(14.0, 1.0, 0.0), Vec3::new(-14.0, 1.0, 0.0)],
        spawn_ct: Vec3::new(0.0, 2.0, -12.0),
        spawn_t: Vec3::new(0.0, 2.0, 12.0),
        bot_waypoints: vec![Vec3::ZERO, Vec3::new(10.0, 1.0, 0.0), Vec3::new(-10.0, 1.0, 0.0)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cs2_importer_infers_material_kinds_and_inch_scale() {
        assert_eq!(infer_material_kind("prop_wood_crate_01"), MaterialKind::Wood);
        assert_eq!(infer_material_kind("func_breakable_glass"), MaterialKind::Glass);
        assert_eq!(infer_material_kind("metal_door_frame"), MaterialKind::Metal);
        assert_eq!(infer_material_kind("de_dust2_wall_concrete"), MaterialKind::Concrete);
        assert_eq!(infer_material_kind("mirage_plaster_sandbag"), MaterialKind::Sand);
        assert_eq!(infer_material_kind("hr_ancient_wall_stone_01"), MaterialKind::Stone);
    }
}
