use crate::cs2_map_import::{
    collect_node_tree, compute_scene_bounds, decode_gltf_image, extract_primitive_cpu,
};
use crate::map_de_snow::{
    DeSnowMap, PropMeshInstance, StaticBox, load_map_assets_pub, sync_dirty_voxel_meshes,
};
use engine_core::{Aabb, MaterialKind};
use engine_physics::world::ColliderKind;
use engine_physics::{
    AnchorMode, BatchVert, ColliderTag, DestructibleBatch, DestructionSystem, FractureProp,
    HybridPhysicsWorld, VoxelWall,
};
use engine_render::{
    CpuMesh, GpuMesh, LocalLightGpu, PbrMaterial, Renderer, Vertex, fracture_cpu_mesh,
};
use glam::{Mat3, Mat4, Vec2, Vec3, Vec4};
use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, PI};

#[path = "map_hk_v021.rs"]
mod v021;
#[path = "map_hk_v021_anchors.rs"]
#[allow(dead_code)]
pub(crate) mod v021_anchors;
#[path = "map_hk_v021_wedges.rs"]
pub(crate) mod v021_wedges;
#[path = "map_hk_v022_gta_anchors.rs"]
#[allow(dead_code)]
pub(crate) mod v022_gta_anchors;
#[path = "map_hk_v022_gta_interiors.rs"]
mod v022_interiors;
#[path = "map_hk_v022_roads.rs"]
#[allow(dead_code)] // lane-graph query API for vehicles / police response, exercised by tests
pub(crate) mod v022_roads;

/// Deck audit helper for the GTA objective reachability tests.
#[allow(unused_imports)]
pub(crate) use v022_interiors::on_reachable_deck as gta_deck_is_reachable;

/// The v0.2.2 interior / route patrol points as `(id, room, position)`.
///
/// The bot patrol graph is built from positions only, so the W1 compatibility
/// importer reads the IDs through this accessor instead of duplicating the table.
pub(crate) fn patrol_waypoints() -> impl Iterator<Item = (&'static str, &'static str, Vec3)> {
    v022_interiors::WAYPOINTS
        .iter()
        .map(|point| (point.id, point.room, point.pos))
}

/// Named extraction anchors (Mid-Levels Helipad / Star Ferry Pier Tunnel / MTR Emergency Exit).
#[allow(unused_imports)]
pub use v021_anchors::{
    AnchorKind, EXTRACTION_ANCHORS, HIGH_VALUE_LOOT_ANCHORS, MapAnchor, PLAYABLE_BOUNDS_MAX,
    PLAYABLE_BOUNDS_MIN, extraction_anchor, extraction_anchors, high_value_loot_anchors,
    loot_anchor,
};

/// Typed GTA-mode anchor catalogue (Phase 3a): shops, fixers, security devices,
/// cash-transport beats, mission beats and event areas.
#[allow(unused_imports)]
pub use v022_gta_anchors::{
    ARMORED_CASH_ROUTE, AnchorCounts, CASH_ROUTE_WAYPOINTS, CashRouteAction, EVENT_AREAS,
    EventArea, EventKind, FIXERS, FixerAnchor, FixerRole, GTA_ANCHOR_COUNT, GTA_SPAWN_STORE_ID,
    MISSION_ANCHORS, MISSION_PROPS, MissionAnchor, MissionId, MissionPropSite, RouteWaypoint,
    SECURITY_DEVICES, STORES, SecurityDeviceAnchor, SecurityDeviceKind, StoreAnchor, StoreBrand,
    all_anchors, anchor_by_id, anchor_counts, cash_route_waypoint, cash_route_waypoints,
    event_area, event_areas, fixer, fixers, gta_spawn_point, inside_playable_bounds,
    mission_anchor, mission_anchors, mission_anchors_for, mission_prop_position, mission_props,
    mission_props_for, security_device, security_devices, store, store_by_anchor, stores,
};

struct PrefabPart {
    mesh_id: Option<usize>,
    material_id: usize,
    mat_kind: MaterialKind,
    tint: Vec3,
    cpu: Option<CpuMesh>,
}

struct GltfPrefab {
    parts: Vec<PrefabPart>,
    size: Vec3,
}

fn mat_kind_code(k: MaterialKind) -> u8 {
    match k {
        MaterialKind::Snow => 0,
        MaterialKind::Concrete => 1,
        MaterialKind::Wood => 2,
        MaterialKind::Metal => 3,
        MaterialKind::Glass => 4,
        MaterialKind::Stone => 5,
        MaterialKind::Flesh => 6,
        MaterialKind::Sand => 7,
        MaterialKind::LedScreen => 8,
    }
}

fn infer_prefab_material_kind(mname: &str, fallback: MaterialKind) -> MaterialKind {
    if mname.contains("glass")
        || mname.contains("window")
        || mname.contains("headlight")
        || mname.contains("brakelight")
        || mname.contains("taillight")
        || mname.contains("signallight")
        || mname.contains("mirror")
        || mname.contains("mug")
        || mname.contains("alphatrim")
    {
        MaterialKind::Glass
    } else if mname.contains("concrete") || mname.contains("barrier") || mname.contains("stone") {
        MaterialKind::Concrete
    } else if mname.contains("wood")
        || mname.contains("cart")
        || mname.contains("tire")
        || mname.contains("interior")
        || mname.contains("floormat")
        || mname.contains("dash")
        || mname.contains("props")
        || mname.contains("crate")
        || mname.contains("plastic")
        || mname.contains("bag")
        || mname.contains("chalkboard")
        || mname.contains("fabric")
        || mname.contains("chair")
        || mname.contains("table")
        || mname.contains("cardboard")
        || mname.contains("bench")
    {
        MaterialKind::Wood
    } else if mname.contains("paint")
        || mname.contains("rim")
        || mname.contains("metal")
        || mname.contains("hardware")
        || mname.contains("mech")
        || mname.contains("brake")
        || mname.contains("disc")
        || mname.contains("hydrant")
        || mname.contains("panel")
        || mname.contains("license")
        || mname.contains("trash")
        || mname.contains("bin")
        || mname.contains("propane")
        || mname.contains("utility")
        || mname.contains("barrel")
        || mname.contains("fence")
    {
        MaterialKind::Metal
    } else {
        fallback
    }
}

/// Spatially batches small primitives into 32m static visual buckets (skyline towers & flush decals)
/// and 20m live-destructible buckets (`DestructibleBatch`) for street architecture, signs & props.
struct StaticBatcher {
    static_buckets: HashMap<(i32, i32, usize, [i32; 3]), (Vec<Vertex>, Vec<u32>, Vec3)>,
    destruct_buckets:
        HashMap<(i32, i32, u8, usize, [i32; 3]), (MaterialKind, Vec<Vertex>, Vec<u32>, Vec3)>,
    static_prim_count: usize,
    destruct_prim_count: usize,
}

impl StaticBatcher {
    fn new() -> Self {
        Self {
            static_buckets: HashMap::new(),
            destruct_buckets: HashMap::new(),
            static_prim_count: 0,
            destruct_prim_count: 0,
        }
    }

    fn append_transformed(
        src: &CpuMesh,
        model: Mat4,
        out_verts: &mut Vec<Vertex>,
        out_indices: &mut Vec<u32>,
    ) {
        let base = out_verts.len() as u32;
        let norm_mat = Mat3::from_mat4(model).inverse().transpose();
        for v in &src.verts {
            let wp = model.transform_point3(Vec3::from(v.pos));
            let wn = (norm_mat * Vec3::from(v.normal)).normalize_or_zero();
            let wt = model
                .transform_vector3(Vec3::new(v.tangent[0], v.tangent[1], v.tangent[2]))
                .normalize_or_zero();
            out_verts.push(Vertex {
                pos: wp.to_array(),
                normal: wn.to_array(),
                uv: v.uv,
                tangent: [wt.x, wt.y, wt.z, v.tangent[3]],
            });
        }
        out_indices.extend(src.indices.iter().map(|&i| base + i));
    }

    fn push_static(&mut self, src: &CpuMesh, mat_id: usize, model: Mat4, tint: Vec3) {
        self.static_prim_count += 1;
        let pos = model.w_axis.truncate();
        let cx = (pos.x / 32.0).round() as i32;
        let cz = (pos.z / 32.0).round() as i32;
        let qt = [
            (tint.x * 20.0).round() as i32,
            (tint.y * 20.0).round() as i32,
            (tint.z * 20.0).round() as i32,
        ];
        let entry = self
            .static_buckets
            .entry((cx, cz, mat_id, qt))
            .or_insert_with(|| (Vec::new(), Vec::new(), tint));
        Self::append_transformed(src, model, &mut entry.0, &mut entry.1);
    }

    fn push_destructible(
        &mut self,
        src: &CpuMesh,
        mat_kind: MaterialKind,
        mat_id: usize,
        model: Mat4,
        tint: Vec3,
    ) {
        self.destruct_prim_count += 1;
        let pos = model.w_axis.truncate();
        let cx = (pos.x / 20.0).round() as i32;
        let cz = (pos.z / 20.0).round() as i32;
        let qt = [
            (tint.x * 20.0).round() as i32,
            (tint.y * 20.0).round() as i32,
            (tint.z * 20.0).round() as i32,
        ];
        let entry = self
            .destruct_buckets
            .entry((cx, cz, mat_kind_code(mat_kind), mat_id, qt))
            .or_insert_with(|| (mat_kind, Vec::new(), Vec::new(), tint));
        Self::append_transformed(src, model, &mut entry.1, &mut entry.2);
    }

    fn flush(
        self,
        physics: &mut HybridPhysicsWorld,
        destruction: &mut DestructionSystem,
        renderer: &mut Renderer,
        prop_visuals: &mut Vec<PropMeshInstance>,
    ) {
        let mut static_batches = 0usize;
        for ((_, _, mat_id, _), (verts, indices, tint)) in self.static_buckets {
            if indices.len() < 3 {
                continue;
            }
            let cpu = CpuMesh { verts, indices };
            let mesh_id = renderer.add_mesh(GpuMesh::from_cpu(
                &renderer.ctx.device,
                "hk_static_batch",
                &cpu,
            ));
            prop_visuals.push(PropMeshInstance {
                mesh_id,
                material_id: mat_id,
                model: Mat4::IDENTITY,
                tint,
                snow_weight: 0.0,
            });
            static_batches += 1;
        }
        let mut destruct_batches = 0usize;
        for ((_, _, _, mat_id, _), (mat_kind, verts, indices, tint)) in self.destruct_buckets {
            if indices.len() < 3 {
                continue;
            }
            let mesh_id = renderer.add_mesh(GpuMesh::from_raw(
                &renderer.ctx.device,
                "hk_destruct_batch",
                &verts,
                &indices,
            ));
            let b_verts = verts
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
                physics, id, mat_kind, mat_id, mesh_id, tint, 0.0, b_verts, indices,
            ));
            destruct_batches += 1;
        }
        eprintln!(
            "[HK Cyberpunk] Batcher merged {} static prims -> {} static batches, {} destructible prims -> {} live batches",
            self.static_prim_count, static_batches, self.destruct_prim_count, destruct_batches
        );
    }
}

fn load_gltf_prefab(
    renderer: &mut Renderer,
    path_str: &str,
    target_max_extent: Option<f32>,
    fallback_mat: usize,
    fallback_kind: MaterialKind,
    keep_cpu: bool,
) -> Option<GltfPrefab> {
    let path = crate::runtime_paths::asset_path(path_str);
    let (doc, buffers, images) = gltf::import(&path).ok()?;

    let mut nodes = Vec::new();
    for scene in doc.scenes() {
        for root in scene.nodes() {
            collect_node_tree(&root, Mat4::IDENTITY, &mut nodes);
        }
    }
    let (raw_min, raw_max) = compute_scene_bounds(&doc, &buffers, &nodes);
    let raw_size = (raw_max - raw_min).max(Vec3::splat(0.01));
    let scale = target_max_extent
        .map(|t| t / raw_size.max_element())
        .unwrap_or(1.0);
    let pivot = Vec3::new(
        (raw_min.x + raw_max.x) * 0.5,
        raw_min.y,
        (raw_min.z + raw_max.z) * 0.5,
    );
    let root_xform = Mat4::from_scale(Vec3::splat(scale)) * Mat4::from_translation(-pivot);

    let mut mat_map: Vec<(usize, Vec3, MaterialKind)> = Vec::new();
    for mat in doc.materials() {
        let pbr = mat.pbr_metallic_roughness();
        let bf = pbr.base_color_factor();
        let em = Vec3::from(mat.emissive_factor());
        let alb = pbr
            .base_color_texture()
            .and_then(|t| decode_gltf_image(&images, t.texture().source().index()))
            .or_else(|| {
                mat.emissive_texture()
                    .and_then(|t| decode_gltf_image(&images, t.texture().source().index()))
            });
        let mname = mat.name().unwrap_or("").to_lowercase();
        let mat_kind = infer_prefab_material_kind(&mname, fallback_kind);
        let is_paint = mname.contains("paint");
        let is_alloy =
            mname.contains("rim") || mname.contains("hardware") || mname.contains("mirror");
        let is_headlight = mname.contains("headlight");
        let is_brakelight = mname.contains("brakelight") || mname.contains("taillight");

        let nrm = if is_paint {
            None
        } else {
            mat.normal_texture()
                .and_then(|t| decode_gltf_image(&images, t.texture().source().index()))
        };
        let arm = if is_paint || is_alloy {
            None
        } else {
            pbr.metallic_roughness_texture()
                .and_then(|t| decode_gltf_image(&images, t.texture().source().index()))
        };

        let base_rgb = if alb.is_some() {
            Vec3::new(bf[0], bf[1], bf[2])
        } else if is_headlight {
            Vec3::new(1.0, 0.96, 0.85)
        } else if is_brakelight {
            Vec3::new(1.0, 0.14, 0.10)
        } else if is_alloy {
            Vec3::new(0.75, 0.78, 0.82)
        } else {
            (Vec3::new(bf[0], bf[1], bf[2]) + em).clamp(Vec3::ZERO, Vec3::ONE)
        };
        let rough = if is_paint {
            0.12
        } else if is_alloy || is_headlight || is_brakelight {
            0.16
        } else {
            pbr.roughness_factor()
        };
        let metal = if is_paint {
            0.68
        } else if is_alloy {
            0.90
        } else {
            pbr.metallic_factor()
        };

        let gpu_mat = PbrMaterial::from_rgba_images(
            &renderer.ctx.device,
            &renderer.ctx.queue,
            &renderer.mat_layout,
            alb.as_ref().map(|(w, h, d)| (*w, *h, d.as_slice())),
            nrm.as_ref().map(|(w, h, d)| (*w, *h, d.as_slice())),
            arm.as_ref().map(|(w, h, d)| (*w, *h, d.as_slice())),
            base_rgb,
            rough,
            metal,
        );
        let mid = renderer.add_material(gpu_mat);
        let hdr_tint = if is_headlight {
            Vec3::new(3.8, 3.5, 2.9)
        } else if is_brakelight {
            Vec3::new(5.0, 1.3, 1.1)
        } else if em.max_element() > 0.25 {
            Vec3::ONE + em * 2.4
        } else if alb.is_some() {
            Vec3::ONE
        } else {
            Vec3::new(bf[0], bf[1], bf[2]).max(Vec3::splat(0.16))
        };
        mat_map.push((mid, hdr_tint, mat_kind));
    }

    let mut batched: HashMap<(usize, u8), (MaterialKind, Vec<Vertex>, Vec<u32>, Vec3)> =
        HashMap::new();
    for (_, _, node_m, mesh_idx) in &nodes {
        let Some(mi) = mesh_idx else { continue };
        let Some(mesh) = doc.meshes().nth(*mi) else {
            continue;
        };
        let xf = root_xform * *node_m;
        for prim in mesh.primitives() {
            let Some(cpu) = extract_primitive_cpu(&prim, &buffers, xf) else {
                continue;
            };
            let (mat_id, tint, mat_kind) = prim
                .material()
                .index()
                .and_then(|idx| mat_map.get(idx).copied())
                .unwrap_or((fallback_mat, Vec3::ONE, fallback_kind));
            let entry = batched
                .entry((mat_id, mat_kind_code(mat_kind)))
                .or_insert_with(|| (mat_kind, Vec::new(), Vec::new(), tint));
            let base_v = entry.1.len() as u32;
            entry.1.extend_from_slice(&cpu.verts);
            entry.2.extend(cpu.indices.iter().map(|&i| base_v + i));
        }
    }

    let mut parts = Vec::new();
    for ((material_id, _), (mat_kind, verts, indices, tint)) in batched {
        if indices.len() >= 3 {
            let cpu = CpuMesh { verts, indices };
            let (mesh_id, saved_cpu) = if keep_cpu {
                (None, Some(cpu))
            } else {
                (
                    Some(renderer.add_mesh(GpuMesh::from_cpu(
                        &renderer.ctx.device,
                        path_str,
                        &cpu,
                    ))),
                    None,
                )
            };
            parts.push(PrefabPart {
                mesh_id,
                material_id,
                mat_kind,
                tint,
                cpu: saved_cpu,
            });
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(GltfPrefab {
        parts,
        size: raw_size * scale,
    })
}

#[allow(clippy::too_many_arguments)]
fn spawn_prefab(
    prefab: &Option<GltfPrefab>,
    physics: &mut HybridPhysicsWorld,
    static_aabbs: &mut Vec<Aabb>,
    roof_aabbs: &mut Vec<Aabb>,
    prop_visuals: &mut Vec<PropMeshInstance>,
    pos: Vec3,
    yaw: f32,
    scale_mul: Vec3,
    tint_mul: Vec3,
    solid_mat: Option<MaterialKind>,
    is_roof: bool,
) {
    let Some(pf) = prefab else { return };
    let model =
        Mat4::from_translation(pos) * Mat4::from_rotation_y(yaw) * Mat4::from_scale(scale_mul);
    for part in &pf.parts {
        let Some(mid) = part.mesh_id else { continue };
        prop_visuals.push(PropMeshInstance {
            mesh_id: mid,
            material_id: part.material_id,
            model,
            tint: part.tint * tint_mul,
            snow_weight: 0.0,
        });
    }
    if let Some(mat) = solid_mat {
        let c = yaw.cos().abs();
        let s = yaw.sin().abs();
        let sx = pf.size.x * scale_mul.x;
        let sz = pf.size.z * scale_mul.z;
        let sy = pf.size.y * scale_mul.y;
        let half = Vec3::new((sx * c + sz * s) * 0.46, sy * 0.5, (sx * s + sz * c) * 0.46)
            .max(Vec3::splat(0.15));
        let center = pos + Vec3::Y * half.y;
        physics.add_static_box(
            center,
            half,
            ColliderTag {
                kind: ColliderKind::StaticWorld,
                id: 0,
                material: mat,
            },
        );
        let aabb = Aabb::from_center_half(center, half);
        static_aabbs.push(aabb);
        if is_roof {
            roof_aabbs.push(aabb);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_destructible_prefab(
    prefab: &Option<GltfPrefab>,
    renderer: &mut Renderer,
    physics: &mut HybridPhysicsWorld,
    destruction: &mut DestructionSystem,
    static_aabbs: &mut Vec<Aabb>,
    roof_aabbs: &mut Vec<Aabb>,
    pos: Vec3,
    yaw: f32,
    scale_mul: Vec3,
    tint_mul: Vec3,
    is_roof: bool,
) {
    let Some(pf) = prefab else { return };
    let model =
        Mat4::from_translation(pos) * Mat4::from_rotation_y(yaw) * Mat4::from_scale(scale_mul);
    let norm_mat = Mat3::from_mat4(model).inverse().transpose();
    for part in &pf.parts {
        let Some(src) = &part.cpu else { continue };
        if src.indices.len() < 3 {
            continue;
        }
        let mut verts = Vec::with_capacity(src.verts.len());
        let mut b_verts = Vec::with_capacity(src.verts.len());
        for v in &src.verts {
            let wp = model.transform_point3(Vec3::from(v.pos)).to_array();
            let wn = (norm_mat * Vec3::from(v.normal))
                .normalize_or_zero()
                .to_array();
            let wt = model
                .transform_vector3(Vec3::new(v.tangent[0], v.tangent[1], v.tangent[2]))
                .normalize_or_zero();
            let tan = [wt.x, wt.y, wt.z, v.tangent[3]];
            verts.push(Vertex {
                pos: wp,
                normal: wn,
                uv: v.uv,
                tangent: tan,
            });
            b_verts.push(BatchVert {
                pos: wp,
                normal: wn,
                uv: v.uv,
                tangent: tan,
            });
        }
        let mesh_id = renderer.add_mesh(GpuMesh::from_raw(
            &renderer.ctx.device,
            "hk_prefab_destruct",
            &verts,
            &src.indices,
        ));
        let id = destruction.mesh_batches.len() as u32;
        let batch = DestructibleBatch::new(
            physics,
            id,
            part.mat_kind,
            part.material_id,
            mesh_id,
            part.tint * tint_mul,
            0.0,
            b_verts,
            src.indices.clone(),
        );
        let aabb = Aabb {
            min: batch.bmin,
            max: batch.bmax,
        };
        static_aabbs.push(aabb);
        if is_roof {
            roof_aabbs.push(aabb);
        }
        destruction.mesh_batches.push(batch);
    }
}

#[allow(clippy::too_many_arguments)]
fn push_destructible_box(
    physics: &mut HybridPhysicsWorld,
    renderer: &mut Renderer,
    destruction: &mut DestructionSystem,
    static_aabbs: &mut Vec<Aabb>,
    roof_aabbs: &mut Vec<Aabb>,
    center: Vec3,
    half: Vec3,
    mat: MaterialKind,
    mat_id: usize,
    tint: Vec3,
    uv_scale: Vec2,
    segs: [usize; 3],
    is_roof: bool,
) {
    let cpu = if segs == [1, 1, 1] {
        GpuMesh::unit_box_cpu(uv_scale)
    } else {
        GpuMesh::subdivided_box_cpu(uv_scale, segs)
    };
    let model = Mat4::from_translation(center) * Mat4::from_scale(half * 2.0);
    let mut verts = Vec::with_capacity(cpu.verts.len());
    let mut indices = Vec::with_capacity(cpu.indices.len());
    StaticBatcher::append_transformed(&cpu, model, &mut verts, &mut indices);
    let b_verts = verts
        .iter()
        .map(|v| BatchVert {
            pos: v.pos,
            normal: v.normal,
            uv: v.uv,
            tangent: v.tangent,
        })
        .collect();
    let mesh_id = renderer.add_mesh(GpuMesh::from_raw(
        &renderer.ctx.device,
        "hk_box_destruct",
        &verts,
        &indices,
    ));
    let id = destruction.mesh_batches.len() as u32;
    destruction.mesh_batches.push(DestructibleBatch::new(
        physics, id, mat, mat_id, mesh_id, tint, 0.0, b_verts, indices,
    ));
    let aabb = Aabb::from_center_half(center, half);
    static_aabbs.push(aabb);
    if is_roof {
        roof_aabbs.push(aabb);
    }
}

fn load_dir_mat(r: &mut Renderer, dir: &str, rgb: Vec3, rough: f32, met: f32) -> usize {
    let dir = crate::runtime_paths::asset_path(dir);
    let m = PbrMaterial::from_dir_or_solid(
        &r.ctx.device,
        &r.ctx.queue,
        &r.mat_layout,
        Some(&dir),
        rgb,
        rough,
        met,
    );
    r.add_material(m)
}

#[allow(clippy::too_many_arguments)]
fn push_box(
    physics: &mut HybridPhysicsWorld,
    static_boxes: &mut Vec<StaticBox>,
    static_aabbs: &mut Vec<Aabb>,
    roof_aabbs: &mut Vec<Aabb>,
    prop_visuals: &mut Vec<PropMeshInstance>,
    center: Vec3,
    half: Vec3,
    mat: MaterialKind,
    mat_id: usize,
    tint: Vec3,
    custom_mesh: Option<usize>,
    is_roof: bool,
) {
    physics.add_static_box(
        center,
        half,
        ColliderTag {
            kind: ColliderKind::StaticWorld,
            id: 0,
            material: mat,
        },
    );
    let aabb = Aabb::from_center_half(center, half);
    static_aabbs.push(aabb);
    if is_roof {
        roof_aabbs.push(aabb);
    }
    if let Some(mid) = custom_mesh {
        prop_visuals.push(PropMeshInstance {
            mesh_id: mid,
            material_id: mat_id,
            model: Mat4::from_translation(center) * Mat4::from_scale(half * 2.0),
            tint,
            snow_weight: 0.0,
        });
    } else {
        static_boxes.push(StaticBox {
            center,
            half,
            material_id: mat_id,
            tint,
            snow_weight: 0.0,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn add_stair_flight(
    physics: &mut HybridPhysicsWorld,
    batcher: &mut StaticBatcher,
    step_cpu: &CpuMesh,
    step_mat_kind: MaterialKind,
    mat_id: usize,
    start: Vec3,
    end: Vec3,
    width: f32,
    steps: usize,
) {
    let delta = end - start;
    let horiz = Vec3::new(delta.x, 0.0, delta.z);
    let len = horiz.length().max(0.5);
    let fwd = horiz / len;
    let yaw = fwd.x.atan2(fwd.z);

    for i in 0..steps {
        let t = (i as f32 + 0.5) / steps as f32;
        let p = start + delta * t;
        let step_len = (len / steps as f32) * 1.08;
        let m = Mat4::from_translation(p - Vec3::Y * 0.08)
            * Mat4::from_rotation_y(yaw)
            * Mat4::from_scale(Vec3::new(width, 0.18, step_len));
        batcher.push_destructible(
            step_cpu,
            step_mat_kind,
            mat_id,
            m,
            Vec3::new(0.62, 0.66, 0.72),
        );
    }

    // Offset smooth invisible walk ramp slightly below visible step tops so shots hit the destructible steps
    v021_wedges::add_climb_wedge(physics, start, end, width, step_mat_kind, 0.05);
}

/// Straight stair flight with tubular guardrails on both sides (ground <-> elevated skywalk access).
#[allow(clippy::too_many_arguments)]
fn add_stair_with_rails(
    physics: &mut HybridPhysicsWorld,
    batcher: &mut StaticBatcher,
    cyl_cpu: &CpuMesh,
    step_cpu: &CpuMesh,
    steel_mat: usize,
    start: Vec3,
    end: Vec3,
    width: f32,
    steps: usize,
) {
    add_stair_flight(
        physics,
        batcher,
        step_cpu,
        MaterialKind::Metal,
        steel_mat,
        start,
        end,
        width,
        steps,
    );
    let horiz = Vec3::new(end.x - start.x, 0.0, end.z - start.z);
    let side = Vec3::new(horiz.z, 0.0, -horiz.x).normalize_or_zero() * (width * 0.5 + 0.06);
    if side.length_squared() < 1e-6 {
        return;
    }
    add_steel_guardrail(batcher, cyl_cpu, steel_mat, start + side, end + side);
    add_steel_guardrail(batcher, cyl_cpu, steel_mat, start - side, end - side);
}

/// Smooth walkable ramp: a single static trimesh collider with an exactly matching textured slab mesh.
/// Used for the expressway on-ramp (a real inclined surface instead of stair steps).
#[allow(clippy::too_many_arguments)]
fn add_ramp(
    renderer: &mut Renderer,
    physics: &mut HybridPhysicsWorld,
    static_aabbs: &mut Vec<Aabb>,
    prop_visuals: &mut Vec<PropMeshInstance>,
    start: Vec3,
    end: Vec3,
    width: f32,
    thickness: f32,
    mat_id: usize,
    tint: Vec3,
) {
    let delta = end - start;
    let len = delta.length();
    if len < 0.5 {
        return;
    }
    let dir = delta / len;
    // Right-handed basis with local +Y pointing up: keeps the slab thickness *below* the walking
    // surface (otherwise a steep ramp rotated from +Z flips the slab above the walk line).
    let right = Vec3::Y.cross(dir).normalize_or_zero();
    let up = dir.cross(right).normalize_or_zero();
    let rot = glam::Quat::from_mat3(&Mat3::from_cols(right, up, dir));
    let center = (start + end) * 0.5 - up * (thickness * 0.5);
    let model = Mat4::from_translation(center)
        * Mat4::from_quat(rot)
        * Mat4::from_scale(Vec3::new(width, thickness, len));
    let src = GpuMesh::unit_box_cpu(Vec2::new(width * 0.5, len * 0.22));
    let norm_mat = Mat3::from_mat4(model).inverse().transpose();
    let mut verts = Vec::with_capacity(src.verts.len());
    let mut phys_verts = Vec::with_capacity(src.verts.len());
    let mut bmin = Vec3::splat(f32::MAX);
    let mut bmax = Vec3::splat(f32::MIN);
    for v in &src.verts {
        let p = model.transform_point3(Vec3::from(v.pos));
        let n = (norm_mat * Vec3::from(v.normal)).normalize_or_zero();
        let t = model
            .transform_vector3(Vec3::new(v.tangent[0], v.tangent[1], v.tangent[2]))
            .normalize_or_zero();
        verts.push(Vertex {
            pos: p.to_array(),
            normal: n.to_array(),
            uv: v.uv,
            tangent: [t.x, t.y, t.z, v.tangent[3]],
        });
        phys_verts.push(p);
        bmin = bmin.min(p);
        bmax = bmax.max(p);
    }
    let indices = src.indices;
    let tris: Vec<[u32; 3]> = indices
        .chunks_exact(3)
        .map(|c| [c[0], c[1], c[2]])
        .collect();
    physics.add_static_trimesh(
        phys_verts,
        tris,
        ColliderTag {
            kind: ColliderKind::StaticWorld,
            id: 0,
            material: MaterialKind::Concrete,
        },
    );
    static_aabbs.push(Aabb {
        min: bmin,
        max: bmax,
    });
    let mesh_id = renderer.add_mesh(GpuMesh::from_cpu(
        &renderer.ctx.device,
        "hk_ramp",
        &CpuMesh { verts, indices },
    ));
    prop_visuals.push(PropMeshInstance {
        mesh_id,
        material_id: mat_id,
        model: Mat4::IDENTITY,
        tint,
        snow_weight: 0.0,
    });
}

/// Compact 3-flight switchback stair tower (ground <-> elevated expressway) with concrete landings,
/// steel guardrails and exposed support columns.  Flight direction is along -Z; the top landing faces
/// the expressway to the south, where a short connector platform joins the deck.
#[allow(clippy::too_many_arguments)]
fn add_switchback_stair_tower(
    physics: &mut HybridPhysicsWorld,
    static_boxes: &mut Vec<StaticBox>,
    static_aabbs: &mut Vec<Aabb>,
    roof_aabbs: &mut Vec<Aabb>,
    prop_visuals: &mut Vec<PropMeshInstance>,
    batcher: &mut StaticBatcher,
    cyl_cpu: &CpuMesh,
    step_cpu: &CpuMesh,
    steel_mat: usize,
    concrete_mat: usize,
    center_x: f32,
    base_y: f32,
    top_y: f32,
    z_north: f32,
    z_south: f32,
    lane_dx: f32,
    width: f32,
) {
    let rise = (top_y - base_y) / 3.0;
    let y1 = base_y + rise;
    let y2 = base_y + rise * 2.0;
    let rail_dx = width * 0.5 + 0.06;
    let flights = [
        (center_x - lane_dx, base_y, z_north, y1, z_south),
        (center_x + lane_dx, y1, z_south, y2, z_north),
        (center_x - lane_dx, y2, z_north, top_y, z_south),
    ];
    for &(fx, fy0, fz0, fy1, fz1) in &flights {
        add_stair_flight(
            physics,
            batcher,
            step_cpu,
            MaterialKind::Metal,
            steel_mat,
            Vec3::new(fx, fy0, fz0),
            Vec3::new(fx, fy1, fz1),
            width,
            14,
        );
        for side in [-1.0f32, 1.0] {
            add_steel_guardrail(
                batcher,
                cyl_cpu,
                steel_mat,
                Vec3::new(fx + side * rail_dx, fy0, fz0),
                Vec3::new(fx + side * rail_dx, fy1, fz1),
            );
        }
    }

    let lhx = lane_dx + width * 0.5;
    let lhz = 1.1;
    // Lower & middle landings get a far-end rail; the top landing stays open towards the connector.
    let landings = [
        (y1, z_south - lhz, true),
        (y2, z_north + lhz, false),
        (top_y, z_south - lhz, false),
    ];
    for &(ly, lz, far_rail) in &landings {
        push_box(
            physics,
            static_boxes,
            static_aabbs,
            roof_aabbs,
            prop_visuals,
            Vec3::new(center_x, ly - 0.18, lz),
            Vec3::new(lhx, 0.18, lhz),
            MaterialKind::Concrete,
            concrete_mat,
            Vec3::splat(0.70),
            None,
            false,
        );
        for side in [-1.0f32, 1.0] {
            add_steel_guardrail(
                batcher,
                cyl_cpu,
                steel_mat,
                Vec3::new(center_x + side * (lhx - 0.08), ly, lz - lhz + 0.1),
                Vec3::new(center_x + side * (lhx - 0.08), ly, lz + lhz - 0.1),
            );
        }
        if far_rail {
            add_steel_guardrail(
                batcher,
                cyl_cpu,
                steel_mat,
                Vec3::new(center_x - lhx + 0.1, ly, lz - lhz + 0.08),
                Vec3::new(center_x + lhx - 0.1, ly, lz - lhz + 0.08),
            );
        }
    }
    // North edge rail of the middle landing (the upper flight passes over it, so keep a centre gap).
    add_steel_guardrail(
        batcher,
        cyl_cpu,
        steel_mat,
        Vec3::new(center_x - lhx + 0.1, y2, z_north + 2.0 * lhz - 0.08),
        Vec3::new(center_x - lane_dx, y2, z_north + 2.0 * lhz - 0.08),
    );
    add_steel_guardrail(
        batcher,
        cyl_cpu,
        steel_mat,
        Vec3::new(center_x + lane_dx, y2, z_north + 2.0 * lhz - 0.08),
        Vec3::new(center_x + lhx - 0.1, y2, z_north + 2.0 * lhz - 0.08),
    );

    for (px, pz) in [
        (center_x - lhx - 0.2, z_south - lhz),
        (center_x + lhx + 0.2, z_south - lhz),
        (center_x - lhx - 0.2, z_north + lhz),
        (center_x + lhx + 0.2, z_north + lhz),
    ] {
        batcher.push_destructible(
            cyl_cpu,
            MaterialKind::Metal,
            steel_mat,
            Mat4::from_translation(Vec3::new(px, top_y * 0.5, pz))
                * Mat4::from_scale(Vec3::new(0.34, top_y, 0.34)),
            Vec3::splat(0.45),
        );
    }
}

/// Smooth rounded tubular steel pedestrian guardrail with base flanges & vertical picket bars.
fn add_steel_guardrail(
    batcher: &mut StaticBatcher,
    cyl_cpu: &CpuMesh,
    dark_steel: usize,
    start: Vec3,
    end: Vec3,
) {
    let d = end - start;
    let len = d.length().max(0.4);
    let mid = (start + end) * 0.5;
    let dir = d / len;
    let rot_rail = glam::Quat::from_rotation_arc(Vec3::Y, dir);
    for ry in [0.90f32, 0.52] {
        let m = Mat4::from_translation(mid + Vec3::Y * ry)
            * Mat4::from_quat(rot_rail)
            * Mat4::from_scale(Vec3::new(0.06, len, 0.06));
        batcher.push_destructible(
            cyl_cpu,
            MaterialKind::Metal,
            dark_steel,
            m,
            Vec3::splat(0.55),
        );
    }
    let posts = (len / 1.5).ceil().max(2.0) as usize;
    for i in 0..=posts {
        let t = i as f32 / posts as f32;
        let p = start.lerp(end, t);
        let m = Mat4::from_translation(p + Vec3::Y * 0.46)
            * Mat4::from_scale(Vec3::new(0.08, 0.92, 0.08));
        batcher.push_destructible(
            cyl_cpu,
            MaterialKind::Metal,
            dark_steel,
            m,
            Vec3::splat(0.48),
        );
        let base_m = Mat4::from_translation(p + Vec3::Y * 0.025)
            * Mat4::from_scale(Vec3::new(0.16, 0.05, 0.16));
        batcher.push_destructible(
            cyl_cpu,
            MaterialKind::Metal,
            dark_steel,
            base_m,
            Vec3::splat(0.40),
        );
    }
    let pickets = (len / 0.55).floor().max(2.0) as usize;
    for i in 1..pickets {
        let t = i as f32 / pickets as f32;
        let p = start.lerp(end, t);
        let m = Mat4::from_translation(p + Vec3::Y * 0.71)
            * Mat4::from_scale(Vec3::new(0.028, 0.38, 0.028));
        batcher.push_destructible(
            cyl_cpu,
            MaterialKind::Metal,
            dark_steel,
            m,
            Vec3::splat(0.50),
        );
    }
}

/// Cantilevered brutalist megablock with destructible facade walls, shatterable windows & pods.
#[allow(clippy::too_many_arguments)]
fn add_brutalist_megablock(
    physics: &mut HybridPhysicsWorld,
    renderer: &mut Renderer,
    destruction: &mut DestructionSystem,
    static_aabbs: &mut Vec<Aabb>,
    roof_aabbs: &mut Vec<Aabb>,
    batcher: &mut StaticBatcher,
    mats: &HkMats,
    bevel_cpu: &CpuMesh,
    box_cpu: &CpuMesh,
    cyl_cpu: &CpuMesh,
    sign_cpu: &CpuMesh,
    facade_mat: usize,
    center_xz: Vec2,
    half_xz: Vec2,
    floors: usize,
    face_dir_x: f32,
    billboard_mat: Option<usize>,
) {
    let floor_h = 3.2;
    let total_h = 4.6 + floors as f32 * floor_h;
    push_destructible_box(
        physics,
        renderer,
        destruction,
        static_aabbs,
        roof_aabbs,
        Vec3::new(center_xz.x, total_h * 0.5, center_xz.y),
        Vec3::new(half_xz.x, total_h * 0.5, half_xz.y),
        MaterialKind::Concrete,
        facade_mat,
        Vec3::new(0.85, 0.88, 0.92),
        Vec2::new(2.0, 3.0),
        [3, 4, 3],
        true,
    );

    // Ground-floor corrugated shopfront & weathered rust/graffiti decals
    let front_x = center_xz.x + face_dir_x * (half_xz.x + 0.15);
    batcher.push_destructible(
        box_cpu,
        MaterialKind::Metal,
        mats.corrugated,
        Mat4::from_translation(Vec3::new(
            center_xz.x + face_dir_x * (half_xz.x - 0.3),
            2.1,
            center_xz.y,
        )) * Mat4::from_scale(Vec3::new(1.1, 4.0, half_xz.y * 1.85)),
        Vec3::new(0.42, 0.44, 0.48),
    );
    batcher.push_static(
        sign_cpu,
        mats.decal_graffiti,
        Mat4::from_translation(Vec3::new(
            front_x + face_dir_x * 0.28,
            1.9,
            center_xz.y - half_xz.y * 0.35,
        )) * Mat4::from_scale(Vec3::new(0.06, 1.8, 3.6)),
        Vec3::ONE,
    );
    batcher.push_static(
        sign_cpu,
        mats.decal_rust,
        Mat4::from_translation(Vec3::new(
            front_x + face_dir_x * 0.28,
            2.8,
            center_xz.y + half_xz.y * 0.45,
        )) * Mat4::from_scale(Vec3::new(0.06, 2.6, 2.6)),
        Vec3::ONE,
    );

    // Stacked chamfered/rounded cantilevered balcony pods + exterior AC units + shatterable window bays.
    // The first-floor row is omitted on purpose: the L1 skywalk promenade runs through that arcade band,
    // so the shopfronts below stay clear while the pods start above the promenade handrail.
    let bays = ((half_xz.y * 2.0) / 5.2).floor().max(2.0) as usize;
    let bay_span = (half_xz.y * 1.92) / bays as f32;
    for f in 1..floors {
        let fy = 5.2 + f as f32 * floor_h;
        for b in 0..bays {
            let bz = (center_xz.y - half_xz.y * 0.96) + (b as f32 + 0.5) * bay_span;
            let jut = if (f + b) % 3 == 0 { 1.95 } else { 1.40 };
            let pod_x = front_x + face_dir_x * (jut * 0.5);
            batcher.push_destructible(
                bevel_cpu,
                MaterialKind::Concrete,
                mats.concrete,
                Mat4::from_translation(Vec3::new(pod_x, fy, bz))
                    * Mat4::from_scale(Vec3::new(jut, 1.38, bay_span * 0.88)),
                Vec3::new(0.66, 0.69, 0.72),
            );
            batcher.push_destructible(
                bevel_cpu,
                MaterialKind::Metal,
                mats.dark_steel,
                Mat4::from_translation(Vec3::new(pod_x + face_dir_x * 0.14, fy - 0.76, bz))
                    * Mat4::from_scale(Vec3::new(jut + 0.28, 0.24, bay_span * 0.92)),
                Vec3::splat(0.6),
            );
            let is_lit = (f * 7 + b * 3) % 6 == 0;
            let is_cyan = (f * 5 + b * 11) % 8 == 0;
            let (wmat, wtint) = if is_lit {
                (facade_mat, Vec3::new(1.55, 1.32, 1.05))
            } else if is_cyan {
                (facade_mat, Vec3::new(1.05, 1.38, 1.50))
            } else {
                (mats.glass, Vec3::new(0.22, 0.34, 0.40))
            };
            let bay_mesh =
                v021::glass_cell_mesh(((f * 7 + b * 3) % 8) as f32, ((f * 5 + b * 11) % 8) as f32);
            batcher.push_destructible(
                &bay_mesh,
                MaterialKind::Glass,
                wmat,
                Mat4::from_translation(Vec3::new(front_x + face_dir_x * 0.22, fy + 1.25, bz))
                    * Mat4::from_scale(Vec3::new(0.45, 1.15, bay_span * 0.82)),
                wtint,
            );
            if (f + b) % 2 == 1 {
                batcher.push_destructible(
                    bevel_cpu,
                    MaterialKind::Metal,
                    mats.dark_steel,
                    Mat4::from_translation(Vec3::new(
                        front_x + face_dir_x * 0.85,
                        fy + 1.05,
                        bz + bay_span * 0.34,
                    )) * Mat4::from_scale(Vec3::new(0.55, 0.48, 0.62)),
                    Vec3::new(0.7, 0.72, 0.75),
                );
            }
        }
    }

    for &dz in &[-half_xz.y * 0.75, 0.0, half_xz.y * 0.75] {
        batcher.push_destructible(
            cyl_cpu,
            MaterialKind::Metal,
            mats.dark_steel,
            Mat4::from_translation(Vec3::new(
                front_x + face_dir_x * 0.55,
                total_h * 0.52,
                center_xz.y + dz,
            )) * Mat4::from_scale(Vec3::new(0.30, total_h * 0.94, 0.30)),
            Vec3::splat(0.5),
        );
    }
    batcher.push_destructible(
        cyl_cpu,
        MaterialKind::Metal,
        mats.corrugated,
        Mat4::from_translation(Vec3::new(
            center_xz.x,
            total_h + 1.8,
            center_xz.y + half_xz.y * 0.35,
        )) * Mat4::from_scale(Vec3::new(3.2, 3.6, 3.2)),
        Vec3::new(0.58, 0.62, 0.66),
    );

    if let Some(bb_mat) = billboard_mat {
        batcher.push_destructible(
            box_cpu,
            MaterialKind::Metal,
            mats.dark_steel,
            Mat4::from_translation(Vec3::new(
                front_x - face_dir_x * 0.5,
                total_h + 2.8,
                center_xz.y,
            )) * Mat4::from_scale(Vec3::new(0.3, 5.6, half_xz.y * 1.1)),
            Vec3::splat(0.45),
        );
        batcher.push_destructible(
            sign_cpu,
            MaterialKind::Glass,
            bb_mat,
            Mat4::from_translation(Vec3::new(
                front_x - face_dir_x * 0.3,
                total_h + 3.1,
                center_xz.y,
            )) * Mat4::from_scale(Vec3::new(0.24, 5.2, half_xz.y * 1.05)),
            Vec3::splat(2.1),
        );
    }
}

/// High-density background skyline megatower with rounded corner ribs & neon spire.
#[allow(clippy::too_many_arguments)]
fn add_skyline_megatower(
    prop_visuals: &mut Vec<PropMeshInstance>,
    batcher: &mut StaticBatcher,
    mats: &HkMats,
    bevel_cpu: &CpuMesh,
    cyl_cpu: &CpuMesh,
    tower_mesh: usize,
    pos_xz: Vec2,
    half_xz: Vec2,
    height: f32,
    facade_mat: usize,
    spine_mat: Option<usize>,
    spine_tint: Vec3,
) {
    prop_visuals.push(PropMeshInstance {
        mesh_id: tower_mesh,
        material_id: facade_mat,
        model: Mat4::from_translation(Vec3::new(pos_xz.x, height * 0.5, pos_xz.y))
            * Mat4::from_scale(Vec3::new(half_xz.x * 2.0, height, half_xz.y * 2.0)),
        tint: Vec3::new(0.85, 0.90, 0.98),
        snow_weight: 0.0,
    });
    for &sx in &[-1.0f32, 1.0] {
        for &sz in &[-1.0f32, 1.0] {
            batcher.push_static(
                bevel_cpu,
                mats.concrete,
                Mat4::from_translation(Vec3::new(
                    pos_xz.x + sx * half_xz.x * 0.95,
                    height * 0.5,
                    pos_xz.y + sz * half_xz.y * 0.95,
                )) * Mat4::from_scale(Vec3::new(1.15, height * 1.02, 1.15)),
                Vec3::new(0.65, 0.70, 0.76),
            );
        }
    }
    batcher.push_static(
        bevel_cpu,
        mats.dark_steel,
        Mat4::from_translation(Vec3::new(pos_xz.x, height + 2.5, pos_xz.y))
            * Mat4::from_scale(Vec3::new(half_xz.x * 1.3, 5.0, half_xz.y * 1.3)),
        Vec3::splat(0.55),
    );
    batcher.push_static(
        cyl_cpu,
        mats.dark_steel,
        Mat4::from_translation(Vec3::new(pos_xz.x, height + 10.0, pos_xz.y))
            * Mat4::from_scale(Vec3::new(0.5, 14.0, 0.5)),
        Vec3::splat(0.5),
    );
    if let Some(sm) = spine_mat {
        prop_visuals.push(PropMeshInstance {
            mesh_id: tower_mesh,
            material_id: sm,
            model: Mat4::from_translation(Vec3::new(
                pos_xz.x,
                height * 0.56,
                pos_xz.y - half_xz.y - 0.15,
            )) * Mat4::from_scale(Vec3::new(1.8, height * 0.62, 0.25)),
            tint: spine_tint,
            snow_weight: 0.0,
        });
    }
}

/// Domed 16-rib red cafe umbrella with cast-iron weighted plinth & underside struts.
fn add_cafe_umbrella(
    batcher: &mut StaticBatcher,
    map_lamps: &mut Vec<LocalLightGpu>,
    cyl_cpu: &CpuMesh,
    canopy_cpu: &CpuMesh,
    dark_steel: usize,
    umbrella_mat: usize,
    pos: Vec3,
) {
    batcher.push_destructible(
        cyl_cpu,
        MaterialKind::Metal,
        dark_steel,
        Mat4::from_translation(pos + Vec3::Y * 0.04)
            * Mat4::from_scale(Vec3::new(0.52, 0.08, 0.52)),
        Vec3::splat(0.38),
    );
    batcher.push_destructible(
        cyl_cpu,
        MaterialKind::Metal,
        dark_steel,
        Mat4::from_translation(pos + Vec3::Y * 1.32)
            * Mat4::from_scale(Vec3::new(0.065, 2.64, 0.065)),
        Vec3::splat(0.55),
    );
    batcher.push_destructible(
        canopy_cpu,
        MaterialKind::Wood,
        umbrella_mat,
        Mat4::from_translation(pos + Vec3::Y * 2.48)
            * Mat4::from_scale(Vec3::new(2.75, 0.62, 2.75)),
        Vec3::new(1.30, 0.85, 0.80),
    );
    batcher.push_destructible(
        cyl_cpu,
        MaterialKind::Metal,
        dark_steel,
        Mat4::from_translation(pos + Vec3::Y * 2.82)
            * Mat4::from_scale(Vec3::new(0.11, 0.12, 0.11)),
        Vec3::splat(0.60),
    );
    if map_lamps.len() < 52 {
        map_lamps.push(LocalLightGpu {
            pos_radius: [pos.x, pos.y + 2.0, pos.z, 7.5],
            color_int: [1.0, 0.32, 0.18, 2.8],
        });
    }
}

/// Refined streetlamp with stepped base plinth, tapered collar, diagonal gusset brace & hooded dual LED head.
fn add_cyber_streetlamp(
    batcher: &mut StaticBatcher,
    cyl_cpu: &CpuMesh,
    bevel_cpu: &CpuMesh,
    dark_steel: usize,
    led_mat: usize,
    pos: Vec3,
    arm_dir_x: f32,
) {
    batcher.push_destructible(
        cyl_cpu,
        MaterialKind::Metal,
        dark_steel,
        Mat4::from_translation(pos + Vec3::Y * 0.25)
            * Mat4::from_scale(Vec3::new(0.32, 0.50, 0.32)),
        Vec3::splat(0.45),
    );
    batcher.push_destructible(
        cyl_cpu,
        MaterialKind::Metal,
        dark_steel,
        Mat4::from_translation(pos + Vec3::Y * 0.75)
            * Mat4::from_scale(Vec3::new(0.24, 0.50, 0.24)),
        Vec3::splat(0.50),
    );
    batcher.push_destructible(
        cyl_cpu,
        MaterialKind::Metal,
        dark_steel,
        Mat4::from_translation(pos + Vec3::Y * 2.8) * Mat4::from_scale(Vec3::new(0.15, 5.4, 0.15)),
        Vec3::splat(0.55),
    );
    batcher.push_destructible(
        bevel_cpu,
        MaterialKind::Metal,
        dark_steel,
        Mat4::from_translation(pos + Vec3::new(arm_dir_x * 1.15, 5.38, 0.0))
            * Mat4::from_scale(Vec3::new(2.3, 0.14, 0.20)),
        Vec3::splat(0.55),
    );
    batcher.push_destructible(
        cyl_cpu,
        MaterialKind::Metal,
        dark_steel,
        Mat4::from_translation(pos + Vec3::new(arm_dir_x * 0.55, 5.05, 0.0))
            * Mat4::from_rotation_z(-arm_dir_x * 0.72)
            * Mat4::from_scale(Vec3::new(0.06, 1.15, 0.06)),
        Vec3::splat(0.50),
    );
    batcher.push_destructible(
        bevel_cpu,
        MaterialKind::Metal,
        dark_steel,
        Mat4::from_translation(pos + Vec3::new(arm_dir_x * 1.95, 5.42, 0.0))
            * Mat4::from_scale(Vec3::new(0.86, 0.12, 0.34)),
        Vec3::splat(0.42),
    );
    batcher.push_destructible(
        bevel_cpu,
        MaterialKind::Glass,
        led_mat,
        Mat4::from_translation(pos + Vec3::new(arm_dir_x * 1.95, 5.32, 0.0))
            * Mat4::from_scale(Vec3::new(0.76, 0.07, 0.26)),
        Vec3::new(3.0, 3.2, 3.4),
    );
}

/// Weathered Hong Kong Tong Lau brick shophouse with timber-shuttered balconies, awning & vertical neon sign.
#[allow(clippy::too_many_arguments)]
fn add_brick_shophouse_block(
    physics: &mut HybridPhysicsWorld,
    renderer: &mut Renderer,
    destruction: &mut DestructionSystem,
    static_aabbs: &mut Vec<Aabb>,
    roof_aabbs: &mut Vec<Aabb>,
    batcher: &mut StaticBatcher,
    mats: &HkMats,
    bevel_cpu: &CpuMesh,
    box_cpu: &CpuMesh,
    sign_cpu: &CpuMesh,
    center_xz: Vec2,
    half_xz: Vec2,
    floors: usize,
    face_dir: Vec2,
    neon_mat: usize,
    neon_tint: Vec3,
) {
    let floor_h = 3.1;
    let total_h = 4.2 + floors as f32 * floor_h;
    push_destructible_box(
        physics,
        renderer,
        destruction,
        static_aabbs,
        roof_aabbs,
        Vec3::new(center_xz.x, total_h * 0.5, center_xz.y),
        Vec3::new(half_xz.x, total_h * 0.5, half_xz.y),
        MaterialKind::Concrete,
        mats.brick,
        Vec3::new(0.85, 0.78, 0.74),
        Vec2::new(3.0, 4.0),
        [3, 4, 3],
        true,
    );

    let fdir = face_dir.normalize_or_zero();
    let yaw = fdir.x.atan2(fdir.y);
    let edge_d = half_xz.x * fdir.x.abs() + half_xz.y * fdir.y.abs();
    let span = half_xz.x * fdir.y.abs() + half_xz.y * fdir.x.abs();
    let front_c = Vec3::new(
        center_xz.x + fdir.x * (edge_d + 0.15),
        0.0,
        center_xz.y + fdir.y * (edge_d + 0.15),
    );

    // Corrugated ground-floor canopy awning & dark shutter roll-down door
    let awn_m = Mat4::from_translation(
        front_c + Vec3::Y * 3.85 + Vec3::new(fdir.x * 0.75, 0.0, fdir.y * 0.75),
    ) * Mat4::from_rotation_y(yaw)
        * Mat4::from_rotation_x(0.18)
        * Mat4::from_scale(Vec3::new(span * 1.85, 0.18, 1.85));
    batcher.push_destructible(
        box_cpu,
        MaterialKind::Metal,
        mats.corrugated,
        awn_m,
        Vec3::new(0.45, 0.48, 0.52),
    );

    let shop_m = Mat4::from_translation(front_c + Vec3::Y * 1.9)
        * Mat4::from_rotation_y(yaw)
        * Mat4::from_scale(Vec3::new(span * 1.75, 3.6, 0.35));
    batcher.push_destructible(
        box_cpu,
        MaterialKind::Metal,
        mats.dark_steel,
        shop_m,
        Vec3::new(0.50, 0.52, 0.56),
    );

    // Repeating wood/steel veranda bays & shatterable upper windows
    let bays = ((span * 2.0) / 3.8).floor().max(2.0) as usize;
    let right_2d = Vec2::new(fdir.y, -fdir.x);
    let b_span = (span * 1.8) / bays as f32;
    for f in 0..floors {
        let fy = 5.4 + f as f32 * floor_h;
        for b in 0..bays {
            let off = -span * 0.9 + (b as f32 + 0.5) * b_span;
            let bc = front_c + Vec3::new(right_2d.x * off, fy, right_2d.y * off);
            batcher.push_destructible(
                bevel_cpu,
                MaterialKind::Wood,
                mats.planks,
                Mat4::from_translation(bc + Vec3::new(fdir.x * 0.45, -0.55, fdir.y * 0.45))
                    * Mat4::from_rotation_y(yaw)
                    * Mat4::from_scale(Vec3::new(b_span * 0.85, 0.95, 0.90)),
                Vec3::new(0.75, 0.65, 0.55),
            );
            let lit = (f + b) % 3 == 0;
            batcher.push_destructible(
                box_cpu,
                MaterialKind::Glass,
                if lit { mats.warm_glow } else { mats.glass },
                Mat4::from_translation(bc + Vec3::new(fdir.x * 0.18, 0.65, fdir.y * 0.18))
                    * Mat4::from_rotation_y(yaw)
                    * Mat4::from_scale(Vec3::new(b_span * 0.68, 1.35, 0.22)),
                if lit {
                    Vec3::new(1.5, 1.25, 0.95)
                } else {
                    Vec3::new(0.22, 0.34, 0.42)
                },
            );
        }
    }

    // Projecting vertical Hong Kong neon signboard
    let sign_c = front_c + Vec3::new(fdir.x * 1.55, 6.2, fdir.y * 1.55);
    batcher.push_destructible(
        sign_cpu,
        MaterialKind::Glass,
        neon_mat,
        Mat4::from_translation(sign_c)
            * Mat4::from_rotation_y(yaw + FRAC_PI_2)
            * Mat4::from_scale(Vec3::new(1.9, 4.4, 0.20)),
        neon_tint,
    );
}

/// Sleek blue-steel & curtain-wall cyber midrise with glowing light fins & rooftop sign.
#[allow(clippy::too_many_arguments)]
fn add_cyber_glass_midrise(
    physics: &mut HybridPhysicsWorld,
    renderer: &mut Renderer,
    destruction: &mut DestructionSystem,
    static_aabbs: &mut Vec<Aabb>,
    roof_aabbs: &mut Vec<Aabb>,
    batcher: &mut StaticBatcher,
    mats: &HkMats,
    bevel_cpu: &CpuMesh,
    sign_cpu: &CpuMesh,
    center_xz: Vec2,
    half_xz: Vec2,
    height: f32,
    face_dir: Vec2,
    billboard_mat: usize,
) {
    push_destructible_box(
        physics,
        renderer,
        destruction,
        static_aabbs,
        roof_aabbs,
        Vec3::new(center_xz.x, height * 0.5, center_xz.y),
        Vec3::new(half_xz.x, height * 0.5, half_xz.y),
        MaterialKind::Concrete,
        mats.blue_metal,
        Vec3::new(0.45, 0.55, 0.72),
        Vec2::new(2.5, 4.0),
        [3, 4, 3],
        true,
    );
    let fdir = face_dir.normalize_or_zero();
    let yaw = fdir.x.atan2(fdir.y);
    let edge_d = half_xz.x * fdir.x.abs() + half_xz.y * fdir.y.abs();
    let span = half_xz.x * fdir.y.abs() + half_xz.y * fdir.x.abs();
    let front_c = Vec3::new(
        center_xz.x + fdir.x * (edge_d + 0.12),
        height * 0.52,
        center_xz.y + fdir.y * (edge_d + 0.12),
    );

    // Phase 3b: scale the facade UVs to the 1.6 x 2.6 m window module instead of
    // squeezing the whole 8x8 albedo tile into a single panel.
    let glass_mesh = v021::glass_pane_mesh(span * 1.72, height * 0.86, Vec2::new(0.5, 0.0));
    batcher.push_destructible(
        &glass_mesh,
        MaterialKind::Glass,
        mats.megablock_glass,
        Mat4::from_translation(front_c)
            * Mat4::from_rotation_y(yaw)
            * Mat4::from_scale(Vec3::new(span * 1.72, height * 0.86, 0.25)),
        Vec3::new(0.85, 0.95, 1.1),
    );
    // Vertical glowing cyan/steel architectural fins
    for s in [-0.72f32, 0.0, 0.72] {
        let rx = fdir.y * span * s;
        let rz = -fdir.x * span * s;
        batcher.push_destructible(
            bevel_cpu,
            MaterialKind::Glass,
            mats.cyan_glow,
            Mat4::from_translation(
                front_c + Vec3::new(rx + fdir.x * 0.25, 0.0, rz + fdir.y * 0.25),
            ) * Mat4::from_rotation_y(yaw)
                * Mat4::from_scale(Vec3::new(0.18, height * 0.88, 0.42)),
            Vec3::new(0.8, 2.2, 2.8),
        );
    }
    batcher.push_destructible(
        sign_cpu,
        MaterialKind::Glass,
        billboard_mat,
        Mat4::from_translation(front_c + Vec3::new(0.0, height * 0.50 + 2.0, 0.0))
            * Mat4::from_rotation_y(yaw)
            * Mat4::from_scale(Vec3::new(span * 1.35, 3.8, 0.26)),
        Vec3::splat(2.3),
    );
}

/// Rusted concrete + corrugated steel industrial warehouse block with loading canopy & rooftop tank.
#[allow(clippy::too_many_arguments)]
fn add_industrial_warehouse_block(
    physics: &mut HybridPhysicsWorld,
    renderer: &mut Renderer,
    destruction: &mut DestructionSystem,
    static_aabbs: &mut Vec<Aabb>,
    roof_aabbs: &mut Vec<Aabb>,
    batcher: &mut StaticBatcher,
    mats: &HkMats,
    bevel_cpu: &CpuMesh,
    box_cpu: &CpuMesh,
    cyl_cpu: &CpuMesh,
    center_xz: Vec2,
    half_xz: Vec2,
    height: f32,
    face_dir: Vec2,
) {
    push_destructible_box(
        physics,
        renderer,
        destruction,
        static_aabbs,
        roof_aabbs,
        Vec3::new(center_xz.x, height * 0.5, center_xz.y),
        Vec3::new(half_xz.x, height * 0.5, half_xz.y),
        MaterialKind::Concrete,
        mats.megablock_rust,
        Vec3::new(0.82, 0.80, 0.78),
        Vec2::new(2.0, 2.5),
        [3, 3, 3],
        true,
    );
    let fdir = face_dir.normalize_or_zero();
    let yaw = fdir.x.atan2(fdir.y);
    let edge_d = half_xz.x * fdir.x.abs() + half_xz.y * fdir.y.abs();
    let span = half_xz.x * fdir.y.abs() + half_xz.y * fdir.x.abs();
    let front_c = Vec3::new(
        center_xz.x + fdir.x * (edge_d + 0.14),
        0.0,
        center_xz.y + fdir.y * (edge_d + 0.14),
    );

    batcher.push_destructible(
        box_cpu,
        MaterialKind::Metal,
        mats.corrugated,
        Mat4::from_translation(front_c + Vec3::Y * (height * 0.35))
            * Mat4::from_rotation_y(yaw)
            * Mat4::from_scale(Vec3::new(span * 1.65, height * 0.65, 0.32)),
        Vec3::new(0.55, 0.52, 0.50),
    );
    batcher.push_destructible(
        bevel_cpu,
        MaterialKind::Metal,
        mats.dark_steel,
        Mat4::from_translation(front_c + Vec3::new(fdir.x * 1.1, 4.1, fdir.y * 1.1))
            * Mat4::from_rotation_y(yaw)
            * Mat4::from_scale(Vec3::new(span * 1.7, 0.28, 2.2)),
        Vec3::splat(0.5),
    );
    batcher.push_destructible(
        cyl_cpu,
        MaterialKind::Metal,
        mats.corrugated,
        Mat4::from_translation(Vec3::new(center_xz.x, height + 1.4, center_xz.y))
            * Mat4::from_scale(Vec3::new(3.0, 2.8, 3.0)),
        Vec3::new(0.55, 0.58, 0.62),
    );
}

/// Hong Kong Dai Pai Dong street food stand with corrugated sloped canopy, warm light bar, counter & glass sneeze guard.
#[allow(clippy::too_many_arguments)]
fn add_food_stand(
    batcher: &mut StaticBatcher,
    map_lamps: &mut Vec<LocalLightGpu>,
    box_cpu: &CpuMesh,
    cyl_cpu: &CpuMesh,
    bevel_cpu: &CpuMesh,
    sign_cpu: &CpuMesh,
    mats: &HkMats,
    pos: Vec3,
    yaw: f32,
    sign_mat: usize,
) {
    let base = Mat4::from_translation(pos) * Mat4::from_rotation_y(yaw);
    // Steel corner frame posts
    for (px, pz) in [
        (-1.35f32, -0.75f32),
        (1.35, -0.75),
        (-1.35, 0.75),
        (1.35, 0.75),
    ] {
        batcher.push_destructible(
            cyl_cpu,
            MaterialKind::Metal,
            mats.dark_steel,
            base * Mat4::from_translation(Vec3::new(px, 1.35, pz))
                * Mat4::from_scale(Vec3::new(0.08, 2.7, 0.08)),
            Vec3::splat(0.5),
        );
    }
    // Back panel & stainless/tiled service counter
    batcher.push_destructible(
        box_cpu,
        MaterialKind::Metal,
        mats.corrugated,
        base * Mat4::from_translation(Vec3::new(0.0, 1.25, -0.72))
            * Mat4::from_scale(Vec3::new(2.8, 2.4, 0.14)),
        Vec3::new(0.58, 0.62, 0.66),
    );
    batcher.push_destructible(
        bevel_cpu,
        MaterialKind::Concrete,
        mats.concrete,
        base * Mat4::from_translation(Vec3::new(0.0, 0.52, 0.35))
            * Mat4::from_scale(Vec3::new(2.8, 1.02, 0.92)),
        Vec3::new(0.75, 0.78, 0.80),
    );
    batcher.push_destructible(
        bevel_cpu,
        MaterialKind::Metal,
        mats.dark_steel,
        base * Mat4::from_translation(Vec3::new(0.0, 1.06, 0.35))
            * Mat4::from_scale(Vec3::new(2.92, 0.08, 1.04)),
        Vec3::splat(0.72),
    );
    // Shatterable glass sneeze guard above counter
    batcher.push_destructible(
        box_cpu,
        MaterialKind::Glass,
        mats.glass,
        base * Mat4::from_translation(Vec3::new(0.0, 1.48, 0.72))
            * Mat4::from_scale(Vec3::new(2.6, 0.72, 0.06)),
        Vec3::new(0.65, 0.90, 0.98),
    );
    // Sloped corrugated awning roof + warm glow tube + front menu board
    batcher.push_destructible(
        box_cpu,
        MaterialKind::Metal,
        mats.corrugated,
        base * Mat4::from_translation(Vec3::new(0.0, 2.72, 0.15))
            * Mat4::from_rotation_x(0.16)
            * Mat4::from_scale(Vec3::new(3.2, 0.12, 2.3)),
        Vec3::new(0.78, 0.38, 0.32),
    );
    batcher.push_destructible(
        cyl_cpu,
        MaterialKind::Glass,
        mats.warm_glow,
        base * Mat4::from_translation(Vec3::new(0.0, 2.48, 0.55))
            * Mat4::from_rotation_z(FRAC_PI_2)
            * Mat4::from_scale(Vec3::new(0.06, 2.5, 0.06)),
        Vec3::new(4.2, 2.8, 1.4),
    );
    batcher.push_destructible(
        sign_cpu,
        MaterialKind::Glass,
        sign_mat,
        base * Mat4::from_translation(Vec3::new(0.0, 2.95, 1.05))
            * Mat4::from_scale(Vec3::new(2.4, 0.65, 0.12)),
        Vec3::new(2.8, 2.2, 1.8),
    );
    if map_lamps.len() < 52 {
        let lpos = (base * Vec4::new(0.0, 2.35, 0.85, 1.0)).truncate();
        map_lamps.push(LocalLightGpu {
            pos_radius: [lpos.x, lpos.y, lpos.z, 10.5],
            color_int: [1.0, 0.66, 0.28, 4.4],
        });
    }
}

struct HkMats {
    road: usize,
    crosswalk: usize,
    asphalt: usize,
    pavement: usize,
    concrete: usize,
    /// v0.3.1 WS-P0F ground set: granite kerb stones along the sidewalks.
    curb: usize,
    /// v0.3.1 WS-P0F ground set: yellow tactile warning pads at crossings.
    tactile: usize,
    /// v0.3.1 WS-P0F ground set: polished terrazzo interior floors.
    interior_floor: usize,
    /// v0.3.1 WS-P0F ground set: concrete paver aprons / service yards.
    ground_concrete: usize,
    megablock_facade: usize,
    megablock_rust: usize,
    megablock_glass: usize,
    tower: usize,
    corrugated: usize,
    brick: usize,
    blue_metal: usize,
    planks: usize,
    dark_steel: usize,
    glass: usize,
    wood: usize,
    red_led: usize,
    warm_glow: usize,
    cyan_glow: usize,
    decal_rust: usize,
    decal_graffiti: usize,
    street_nathan: usize,
    street_warning: usize,
    manhole: usize,
    sign_motel: usize,
    sign_24h: usize,
    sign_hotel: usize,
    sign_kiroshi: usize,
    sign_redspine: usize,
    sign_billboard_1: usize,
    sign_billboard_2: usize,
    sign_static: usize,
    sign_synapse: usize,
    sign_vivarium: usize,
    neon_kowloon: usize,
    neon_cyber: usize,
    neon_market: usize,
    neon_pawn: usize,
    neon_tea: usize,
    neon_clinic: usize,
}

pub fn build_hk_cyberpunk_map(
    renderer: &mut Renderer,
    physics: &mut HybridPhysicsWorld,
    destruction: &mut DestructionSystem,
) -> DeSnowMap {
    let assets = load_map_assets_pub(renderer);

    let mats = {
        let dark_steel = renderer.add_material(PbrMaterial::from_dir_or_solid(
            &renderer.ctx.device,
            &renderer.ctx.queue,
            &renderer.mat_layout,
            None,
            Vec3::new(0.09, 0.10, 0.12),
            0.24,
            0.88,
        ));
        let red_led = renderer.add_material(PbrMaterial::from_dir_or_solid(
            &renderer.ctx.device,
            &renderer.ctx.queue,
            &renderer.mat_layout,
            None,
            Vec3::new(1.0, 0.08, 0.12),
            0.12,
            0.0,
        ));
        let warm_glow = renderer.add_material(PbrMaterial::from_dir_or_solid(
            &renderer.ctx.device,
            &renderer.ctx.queue,
            &renderer.mat_layout,
            None,
            Vec3::new(1.0, 0.64, 0.26),
            0.20,
            0.0,
        ));
        let cyan_glow = renderer.add_material(PbrMaterial::from_dir_or_solid(
            &renderer.ctx.device,
            &renderer.ctx.queue,
            &renderer.mat_layout,
            None,
            Vec3::new(0.18, 0.84, 1.0),
            0.20,
            0.0,
        ));
        HkMats {
            road: load_dir_mat(
                renderer,
                "assets/textures/hk_road",
                Vec3::splat(0.18),
                0.24,
                0.12,
            ),
            crosswalk: load_dir_mat(
                renderer,
                "assets/textures/hk_crosswalk",
                Vec3::splat(0.95),
                0.26,
                0.05,
            ),
            asphalt: load_dir_mat(
                renderer,
                "assets/textures/asphalt_04",
                Vec3::splat(0.14),
                0.30,
                0.08,
            ),
            // v0.3.1 WS-P0F: the sidewalk/plaza ground now binds the Wave-0
            // `granite_pavers_running_bond` set (2.4 m tile, 0.6 x 0.3 m setts)
            // so the ground stack supplies macro variation, seams and
            // world-space stochastic tiling instead of a flat checker grid.
            pavement: load_dir_mat(
                renderer,
                "assets/textures/ground/granite_pavers_running_bond",
                Vec3::splat(0.42),
                0.72,
                0.0,
            ),
            // Structural concrete keeps its brushed-concrete pack (facades and
            // buildings are unchanged); the ground concrete sets below are the
            // paving variants used on walkable surfaces.
            concrete: load_dir_mat(
                renderer,
                "assets/textures/brushed_concrete_03",
                Vec3::splat(0.28),
                0.68,
                0.06,
            ),
            curb: load_dir_mat(
                renderer,
                "assets/textures/ground/curb_granite",
                Vec3::splat(0.42),
                0.66,
                0.0,
            ),
            tactile: load_dir_mat(
                renderer,
                "assets/textures/ground/tactile_yellow",
                Vec3::new(0.82, 0.68, 0.12),
                0.72,
                0.0,
            ),
            interior_floor: load_dir_mat(
                renderer,
                "assets/textures/ground/terrazzo_interior",
                Vec3::new(0.62, 0.60, 0.55),
                0.32,
                0.0,
            ),
            ground_concrete: load_dir_mat(
                renderer,
                "assets/textures/ground/concrete_pavers",
                Vec3::new(0.50, 0.48, 0.45),
                0.78,
                0.0,
            ),
            megablock_facade: load_dir_mat(
                renderer,
                "assets/textures/hk_megablock_facade",
                Vec3::splat(0.90),
                0.48,
                0.25,
            ),
            megablock_rust: load_dir_mat(
                renderer,
                "assets/textures/hk_megablock_rust",
                Vec3::splat(0.92),
                0.55,
                0.45,
            ),
            megablock_glass: load_dir_mat(
                renderer,
                "assets/textures/hk_megablock_glass",
                Vec3::splat(0.95),
                0.18,
                0.68,
            ),
            tower: load_dir_mat(
                renderer,
                "assets/textures/hk_tower_facade",
                Vec3::splat(0.75),
                0.34,
                0.42,
            ),
            corrugated: load_dir_mat(
                renderer,
                "assets/textures/box_profile_metal_sheet",
                Vec3::splat(0.32),
                0.36,
                0.72,
            ),
            brick: load_dir_mat(
                renderer,
                "assets/textures/brick_wall_001",
                Vec3::new(0.72, 0.44, 0.36),
                0.84,
                0.02,
            ),
            blue_metal: load_dir_mat(
                renderer,
                "assets/textures/blue_metal_plate",
                Vec3::new(0.28, 0.42, 0.56),
                0.34,
                0.82,
            ),
            planks: load_dir_mat(
                renderer,
                "assets/textures/brown_planks_03",
                Vec3::new(0.62, 0.44, 0.30),
                0.76,
                0.0,
            ),
            dark_steel,
            glass: assets.mat_glass,
            wood: assets.mat_wood,
            red_led,
            warm_glow,
            cyan_glow,
            decal_rust: load_dir_mat(
                renderer,
                "assets/textures/hk_decal_rust",
                Vec3::splat(1.0),
                0.85,
                0.05,
            ),
            decal_graffiti: load_dir_mat(
                renderer,
                "assets/textures/hk_decal_graffiti",
                Vec3::splat(1.0),
                0.72,
                0.05,
            ),
            street_nathan: load_dir_mat(
                renderer,
                "assets/textures/hk_street_nathan",
                Vec3::splat(1.0),
                0.35,
                0.1,
            ),
            street_warning: load_dir_mat(
                renderer,
                "assets/textures/hk_street_warning",
                Vec3::splat(1.0),
                0.35,
                0.1,
            ),
            manhole: load_dir_mat(
                renderer,
                "assets/textures/hk_manhole",
                Vec3::splat(1.0),
                0.40,
                0.82,
            ),
            sign_motel: load_dir_mat(
                renderer,
                "assets/textures/hk_sign_motel",
                Vec3::splat(1.0),
                0.16,
                0.1,
            ),
            sign_24h: load_dir_mat(
                renderer,
                "assets/textures/hk_sign_24h",
                Vec3::splat(1.0),
                0.16,
                0.1,
            ),
            sign_hotel: load_dir_mat(
                renderer,
                "assets/textures/hk_sign_hotel",
                Vec3::splat(1.0),
                0.16,
                0.1,
            ),
            sign_kiroshi: load_dir_mat(
                renderer,
                "assets/textures/hk_sign_kiroshi",
                Vec3::splat(1.0),
                0.16,
                0.1,
            ),
            sign_redspine: load_dir_mat(
                renderer,
                "assets/textures/hk_sign_redspine",
                Vec3::splat(1.0),
                0.16,
                0.1,
            ),
            sign_billboard_1: load_dir_mat(
                renderer,
                "assets/textures/hk_sign_billboard_1",
                Vec3::splat(1.0),
                0.16,
                0.1,
            ),
            sign_billboard_2: load_dir_mat(
                renderer,
                "assets/textures/hk_sign_billboard_2",
                Vec3::splat(1.0),
                0.16,
                0.1,
            ),
            sign_static: load_dir_mat(
                renderer,
                "assets/textures/hk_sign_static",
                Vec3::splat(1.0),
                0.16,
                0.1,
            ),
            sign_synapse: load_dir_mat(
                renderer,
                "assets/textures/hk_sign_synapse",
                Vec3::splat(1.0),
                0.16,
                0.1,
            ),
            sign_vivarium: load_dir_mat(
                renderer,
                "assets/textures/hk_sign_vivarium",
                Vec3::splat(1.0),
                0.16,
                0.1,
            ),
            neon_kowloon: load_dir_mat(
                renderer,
                "assets/textures/hk_neon_kowloon",
                Vec3::splat(1.0),
                0.16,
                0.1,
            ),
            neon_cyber: load_dir_mat(
                renderer,
                "assets/textures/hk_neon_cyber",
                Vec3::splat(1.0),
                0.16,
                0.1,
            ),
            neon_market: load_dir_mat(
                renderer,
                "assets/textures/hk_neon_market",
                Vec3::splat(1.0),
                0.16,
                0.1,
            ),
            neon_pawn: load_dir_mat(
                renderer,
                "assets/textures/hk_neon_pawn",
                Vec3::splat(1.0),
                0.16,
                0.1,
            ),
            neon_tea: load_dir_mat(
                renderer,
                "assets/textures/hk_neon_tea",
                Vec3::splat(1.0),
                0.16,
                0.1,
            ),
            neon_clinic: load_dir_mat(
                renderer,
                "assets/textures/hk_neon_clinic",
                Vec3::splat(1.0),
                0.16,
                0.1,
            ),
        }
    };

    let pf_car = load_gltf_prefab(
        renderer,
        "assets/models/hk_cc0/CarConcept.glb",
        Some(4.55),
        mats.dark_steel,
        MaterialKind::Metal,
        true,
    );
    let pf_moto = load_gltf_prefab(
        renderer,
        "assets/models/hk_cc0/vehicle-motorcycle.glb",
        Some(2.35),
        mats.dark_steel,
        MaterialKind::Metal,
        true,
    );
    let pf_truck_red = load_gltf_prefab(
        renderer,
        "assets/models/hk_cc0/vehicle-truck-red.glb",
        Some(5.2),
        mats.dark_steel,
        MaterialKind::Metal,
        true,
    );
    let pf_truck_purple = load_gltf_prefab(
        renderer,
        "assets/models/hk_cc0/vehicle-truck-purple.glb",
        Some(5.2),
        mats.dark_steel,
        MaterialKind::Metal,
        true,
    );
    let pf_covered_car = load_gltf_prefab(
        renderer,
        "assets/models/covered_car/covered_car.gltf",
        Some(4.5),
        mats.concrete,
        MaterialKind::Wood,
        true,
    );
    let pf_tree = load_gltf_prefab(
        renderer,
        "assets/models/island_tree_01/island_tree_01.gltf",
        Some(6.8),
        mats.wood,
        MaterialKind::Wood,
        false,
    );
    let pf_cart = load_gltf_prefab(
        renderer,
        "assets/models/CoffeeCart_01/CoffeeCart_01.gltf",
        Some(2.3),
        mats.wood,
        MaterialKind::Wood,
        true,
    );
    let pf_hydrant = load_gltf_prefab(
        renderer,
        "assets/models/fire_hydrant/fire_hydrant.gltf",
        Some(0.90),
        mats.red_led,
        MaterialKind::Metal,
        true,
    );
    let pf_barrier = load_gltf_prefab(
        renderer,
        "assets/models/concrete_road_barrier/concrete_road_barrier.gltf",
        Some(2.1),
        mats.concrete,
        MaterialKind::Concrete,
        true,
    );
    let pf_barrier_02 = load_gltf_prefab(
        renderer,
        "assets/models/concrete_road_barrier_02/concrete_road_barrier_02.gltf",
        Some(2.1),
        mats.concrete,
        MaterialKind::Concrete,
        true,
    );
    let pf_lantern = load_gltf_prefab(
        renderer,
        "assets/models/hk_cc0/Lamp01.glb",
        Some(1.1),
        mats.red_led,
        MaterialKind::Glass,
        true,
    );
    let pf_trash_can = load_gltf_prefab(
        renderer,
        "assets/models/metal_trash_can/metal_trash_can.gltf",
        Some(0.92),
        mats.dark_steel,
        MaterialKind::Metal,
        true,
    );
    let pf_trashbag = load_gltf_prefab(
        renderer,
        "assets/models/trashbag/trashbag.gltf",
        Some(0.85),
        mats.dark_steel,
        MaterialKind::Wood,
        true,
    );
    let pf_fence = load_gltf_prefab(
        renderer,
        "assets/models/modular_chainlink_fence/modular_chainlink_fence.gltf",
        Some(3.2),
        mats.dark_steel,
        MaterialKind::Metal,
        false,
    );
    let pf_table_set = load_gltf_prefab(
        renderer,
        "assets/models/outdoor_table_chair_set_01/outdoor_table_chair_set_01.gltf",
        Some(1.6),
        mats.wood,
        MaterialKind::Wood,
        true,
    );
    let pf_chalkboard = load_gltf_prefab(
        renderer,
        "assets/models/standing_chalkboard_01/standing_chalkboard_01.gltf",
        Some(1.15),
        mats.wood,
        MaterialKind::Wood,
        true,
    );
    let pf_plastic_crate = load_gltf_prefab(
        renderer,
        "assets/models/plastic_crate_01/plastic_crate_01.gltf",
        Some(0.65),
        mats.blue_metal,
        MaterialKind::Wood,
        true,
    );
    let pf_propane = load_gltf_prefab(
        renderer,
        "assets/models/propane_tank/propane_tank.gltf",
        Some(0.95),
        mats.red_led,
        MaterialKind::Metal,
        true,
    );
    let pf_utility_box = load_gltf_prefab(
        renderer,
        "assets/models/utility_box_01/utility_box_01.gltf",
        Some(1.45),
        mats.dark_steel,
        MaterialKind::Metal,
        true,
    );
    let pf_bin = load_gltf_prefab(
        renderer,
        "assets/models/hk_cc0/Bin_01.glb",
        Some(0.95),
        mats.dark_steel,
        MaterialKind::Metal,
        true,
    );
    let pf_bench = load_gltf_prefab(
        renderer,
        "assets/models/hk_cc0/Bench_01.glb",
        Some(1.85),
        mats.wood,
        MaterialKind::Wood,
        true,
    );
    let pf_barrel = load_gltf_prefab(
        renderer,
        "assets/models/barrel_03/barrel_03.gltf",
        Some(0.95),
        mats.corrugated,
        MaterialKind::Metal,
        true,
    );
    let pf_cardboard = load_gltf_prefab(
        renderer,
        "assets/models/cardboard_box_01/cardboard_box_01.gltf",
        Some(0.62),
        mats.wood,
        MaterialKind::Wood,
        true,
    );
    let pf_crate = load_gltf_prefab(
        renderer,
        "assets/models/wooden_military_crate/wooden_military_crate.gltf",
        Some(1.05),
        mats.wood,
        MaterialKind::Wood,
        true,
    );

    // Reusable refined CPU primitives for `StaticBatcher`
    let box_cpu = GpuMesh::unit_box_cpu(Vec2::splat(2.0));
    let sign_cpu = GpuMesh::unit_box_cpu(Vec2::ONE);
    let bevel_cpu = GpuMesh::chamfered_box_cpu(Vec2::splat(2.0), 0.12);
    let cyl_cpu = GpuMesh::unit_cylinder_cpu(18);
    let canopy_cpu = GpuMesh::umbrella_canopy_cpu(16);

    let tower_mesh =
        renderer.add_mesh(GpuMesh::unit_box(&renderer.ctx.device, Vec2::new(3.0, 6.0)));

    let mut static_boxes: Vec<StaticBox> = Vec::new();
    let mut static_aabbs: Vec<Aabb> = Vec::new();
    let mut roof_aabbs: Vec<Aabb> = Vec::new();
    let mut indoor_zones: Vec<Aabb> = Vec::new();
    let mut prop_visuals: Vec<PropMeshInstance> = Vec::new();
    let mut map_lamps: Vec<LocalLightGpu> = Vec::new();
    let mut batcher = StaticBatcher::new();

    macro_rules! add_box {
        ($center:expr, $half:expr, $mat:expr, $mat_id:expr, $tint:expr, $cmesh:expr, $roof:expr) => {
            push_box(
                physics,
                &mut static_boxes,
                &mut static_aabbs,
                &mut roof_aabbs,
                &mut prop_visuals,
                $center,
                $half,
                $mat,
                $mat_id,
                $tint,
                $cmesh,
                $roof,
            )
        };
    }
    macro_rules! add_destruct_box {
        ($center:expr, $half:expr, $mat:expr, $mat_id:expr, $tint:expr, $uv:expr, $segs:expr, $roof:expr) => {
            push_destructible_box(
                physics,
                renderer,
                destruction,
                &mut static_aabbs,
                &mut roof_aabbs,
                $center,
                $half,
                $mat,
                $mat_id,
                $tint,
                $uv,
                $segs,
                $roof,
            )
        };
    }
    macro_rules! place_static {
        ($pf:expr, $pos:expr, $yaw:expr, $scale:expr, $tint:expr, $mat:expr, $roof:expr) => {
            spawn_prefab(
                &$pf,
                physics,
                &mut static_aabbs,
                &mut roof_aabbs,
                &mut prop_visuals,
                $pos,
                $yaw,
                $scale,
                $tint,
                $mat,
                $roof,
            )
        };
    }
    macro_rules! place_destruct {
        ($pf:expr, $pos:expr, $yaw:expr, $scale:expr, $tint:expr, $roof:expr) => {
            spawn_destructible_prefab(
                &$pf,
                renderer,
                physics,
                destruction,
                &mut static_aabbs,
                &mut roof_aabbs,
                $pos,
                $yaw,
                $scale,
                $tint,
                $roof,
            )
        };
    }

    // 1. H + Z MULTI-CORNER STREET NETWORK, SIDEWALKS, PLAZA & GUARDRAILS
    // Safety asphalt foundation covering [-60..60]^2 beneath destructible road slabs
    add_box!(
        Vec3::new(-11.0, -0.5, -26.0),
        Vec3::new(83.0, 0.5, 86.0),
        MaterialKind::Concrete,
        mats.asphalt,
        Vec3::ONE,
        None,
        false
    );

    // Central North-South Boulevard (X = [-7.2, +7.2], Z = [-44, +44])
    for si in 0..6 {
        let seg_len = 88.0 / 6.0;
        let cz = -44.0 + (si as f32 + 0.5) * seg_len;
        add_destruct_box!(
            Vec3::new(0.0, 0.015, cz),
            Vec3::new(7.2, 0.02, seg_len * 0.5),
            MaterialKind::Concrete,
            mats.road,
            Vec3::ONE,
            Vec2::new(1.0, 0.72),
            [2, 1, 3],
            false
        );
    }
    // South Cross Avenue (Z = [-17, -7], X = [-38, +38]) & North Cross Avenue (Z = [21, 31], X = [-38, +38])
    for &az in &[-12.0f32, 26.0] {
        for &(ax, ahx) in &[(-22.6f32, 15.4f32), (22.6, 15.4)] {
            add_destruct_box!(
                Vec3::new(ax, 0.018, az),
                Vec3::new(ahx, 0.02, 5.0),
                MaterialKind::Concrete,
                mats.asphalt,
                Vec3::ONE,
                Vec2::new(3.0, 1.0),
                [4, 1, 2],
                false
            );
        }
    }
    // West Neon Alley (X = [-32.2, -23.8], Z = [-7, +21]) completing Z-turn route
    for k in 0..2 {
        let cz = -7.0 + (k as f32 + 0.5) * 14.0;
        add_destruct_box!(
            Vec3::new(-28.0, 0.019, cz),
            Vec3::new(4.2, 0.02, 7.0),
            MaterialKind::Concrete,
            mats.asphalt,
            Vec3::ONE,
            Vec2::new(1.5, 2.2),
            [2, 1, 3],
            false
        );
    }
    // East Market Avenue (X = [23.6, 32.4], Z = [-34, +34]) completing H-grid route
    for &(ez, ehz) in &[(-25.5f32, 8.5f32), (7.0, 14.0), (32.5, 1.5)] {
        add_destruct_box!(
            Vec3::new(28.0, 0.019, ez),
            Vec3::new(4.4, 0.02, ehz),
            MaterialKind::Concrete,
            mats.road,
            Vec3::ONE,
            Vec2::new(1.0, ehz * 0.14),
            [2, 1, 3],
            false
        );
    }
    // East Market paved bazaar courtyard (X = [32.4, 42.0], Z = [-5, +19])
    // v0.3.1 WS-P0F: concrete-paver ground set (0.4 x 0.2 m units).
    add_destruct_box!(
        Vec3::new(37.2, 0.10, 7.0),
        Vec3::new(4.8, 0.10, 12.0),
        MaterialKind::Concrete,
        mats.ground_concrete,
        Vec3::new(0.82, 0.86, 0.90),
        Vec2::new(3.0, 6.0),
        [2, 1, 4],
        false
    );

    // Crosswalks at Central, West Neon & East Market intersections
    for &cz in &[-12.0f32, 26.0] {
        batcher.push_static(
            &sign_cpu,
            mats.crosswalk,
            Mat4::from_translation(Vec3::new(0.0, 0.038, cz))
                * Mat4::from_scale(Vec3::new(13.6, 0.012, 3.6)),
            Vec3::new(1.5, 1.4, 1.1),
        );
    }
    for &cx in &[-28.0f32, 28.0] {
        batcher.push_static(
            &sign_cpu,
            mats.crosswalk,
            Mat4::from_translation(Vec3::new(cx, 0.038, -12.0))
                * Mat4::from_rotation_y(FRAC_PI_2)
                * Mat4::from_scale(Vec3::new(9.2, 0.012, 2.8)),
            Vec3::new(1.4, 1.3, 1.05),
        );
        batcher.push_static(
            &sign_cpu,
            mats.crosswalk,
            Mat4::from_translation(Vec3::new(cx, 0.038, 26.0))
                * Mat4::from_rotation_y(FRAC_PI_2)
                * Mat4::from_scale(Vec3::new(9.2, 0.012, 2.8)),
            Vec3::new(1.4, 1.3, 1.05),
        );
    }

    // Sidewalks framing Central Blvd, Cross Avenues, West Neon Alley & East Market Ave
    let sw_rects: &[(f32, f32, f32, f32)] = &[
        (-8.4, -31.5, 1.2, 12.5),
        (-8.4, 7.0, 1.2, 12.0),
        (-8.4, 38.5, 1.2, 5.5),
        (8.4, -31.5, 1.2, 12.5),
        (8.4, 7.0, 1.2, 12.0),
        (8.4, 38.5, 1.2, 5.5),
        (-22.6, -18.0, 15.4, 1.0),
        (-15.7, -6.0, 6.1, 1.0),
        (15.6, -18.0, 6.0, 1.0),
        (15.6, -6.0, 6.0, 1.0),
        (36.2, -18.0, 1.8, 1.0),
        (36.2, -6.0, 1.8, 1.0),
        (-15.7, 20.0, 6.1, 1.0),
        (-22.6, 32.0, 15.4, 1.0),
        (15.6, 20.0, 6.0, 1.0),
        (15.6, 32.0, 6.0, 1.0),
        (36.2, 20.0, 1.8, 1.0),
        (36.2, 32.0, 1.8, 1.0),
        (-33.2, 7.0, 1.0, 14.0),
        (-22.8, 7.0, 1.0, 14.0),
        (22.6, -26.5, 1.0, 7.5),
        (22.6, 7.0, 1.0, 12.0),
        (22.6, 33.5, 1.0, 0.5),
        (33.4, -26.5, 1.0, 7.5),
    ];
    for &(sx, sz, hx, hz) in sw_rects {
        add_destruct_box!(
            Vec3::new(sx, 0.10, sz),
            Vec3::new(hx, 0.10, hz),
            MaterialKind::Concrete,
            mats.pavement,
            Vec3::ONE,
            Vec2::new(hx * 1.4, hz * 1.4),
            [1, 1, 2],
            false
        );
    }

    // v0.3.1 WS-P0F: yellow tactile warning pads where the Central crosswalks
    // meet the sidewalks, sitting 4 mm proud of the paver field.
    for &cz in &[-12.0f32, 26.0] {
        for &sx in &[-7.95f32, 7.95] {
            batcher.push_static(
                &box_cpu,
                mats.tactile,
                Mat4::from_translation(Vec3::new(sx, 0.202, cz))
                    * Mat4::from_scale(Vec3::new(0.90, 0.004, 3.6)),
                Vec3::ONE,
            );
        }
    }

    // Beveled curbs & refined tubular steel guardrails along sidewalks
    for &(z0, z1) in &[(-42.0f32, -20.5), (-3.5, 17.5), (34.0, 42.5)] {
        let len = z1 - z0;
        let cz = (z0 + z1) * 0.5;
        batcher.push_destructible(
            &bevel_cpu,
            MaterialKind::Concrete,
            mats.curb,
            Mat4::from_translation(Vec3::new(-7.32, 0.11, cz))
                * Mat4::from_scale(Vec3::new(0.28, 0.22, len)),
            Vec3::splat(0.75),
        );
        batcher.push_destructible(
            &bevel_cpu,
            MaterialKind::Concrete,
            mats.curb,
            Mat4::from_translation(Vec3::new(7.32, 0.11, cz))
                * Mat4::from_scale(Vec3::new(0.28, 0.22, len)),
            Vec3::splat(0.75),
        );
        add_steel_guardrail(
            &mut batcher,
            &cyl_cpu,
            mats.dark_steel,
            Vec3::new(-7.45, 0.2, z0),
            Vec3::new(-7.45, 0.2, z1),
        );
        add_steel_guardrail(
            &mut batcher,
            &cyl_cpu,
            mats.dark_steel,
            Vec3::new(7.45, 0.2, z0),
            Vec3::new(7.45, 0.2, z1),
        );
    }

    // 2. FOUR ARCHITECTURAL BUILDING STYLES FRAMING EVERY CORNER OF THE H+Z GRID
    // Central Blvd Brutalist Megablocks (kept cleanly inside block bounds)
    add_brutalist_megablock(
        physics,
        renderer,
        destruction,
        &mut static_aabbs,
        &mut roof_aabbs,
        &mut batcher,
        &mats,
        &bevel_cpu,
        &box_cpu,
        &cyl_cpu,
        &sign_cpu,
        mats.megablock_facade,
        Vec2::new(-18.2, -31.5),
        Vec2::new(6.8, 11.2),
        6,
        1.0,
        Some(mats.sign_billboard_1),
    );
    add_brutalist_megablock(
        physics,
        renderer,
        destruction,
        &mut static_aabbs,
        &mut roof_aabbs,
        &mut batcher,
        &mats,
        &bevel_cpu,
        &box_cpu,
        &cyl_cpu,
        &sign_cpu,
        mats.megablock_rust,
        Vec2::new(-15.7, 7.0),
        Vec2::new(4.8, 10.5),
        6,
        1.0,
        Some(mats.sign_kiroshi),
    );
    add_brutalist_megablock(
        physics,
        renderer,
        destruction,
        &mut static_aabbs,
        &mut roof_aabbs,
        &mut batcher,
        &mats,
        &bevel_cpu,
        &box_cpu,
        &cyl_cpu,
        &sign_cpu,
        mats.megablock_glass,
        Vec2::new(-18.2, 43.5),
        Vec2::new(6.8, 9.2),
        6,
        1.0,
        None,
    );
    add_brutalist_megablock(
        physics,
        renderer,
        destruction,
        &mut static_aabbs,
        &mut roof_aabbs,
        &mut batcher,
        &mats,
        &bevel_cpu,
        &box_cpu,
        &cyl_cpu,
        &sign_cpu,
        mats.megablock_facade,
        Vec2::new(15.6, -31.5),
        Vec2::new(4.8, 11.0),
        6,
        -1.0,
        Some(mats.sign_billboard_2),
    );
    add_brutalist_megablock(
        physics,
        renderer,
        destruction,
        &mut static_aabbs,
        &mut roof_aabbs,
        &mut batcher,
        &mats,
        &bevel_cpu,
        &box_cpu,
        &cyl_cpu,
        &sign_cpu,
        mats.megablock_facade,
        Vec2::new(15.6, 7.0),
        Vec2::new(4.8, 10.5),
        5,
        -1.0,
        Some(mats.sign_billboard_1),
    );

    // Weathered Hong Kong Brick Shophouses (West Neon Alley & South-West Corner)
    add_brick_shophouse_block(
        physics,
        renderer,
        destruction,
        &mut static_aabbs,
        &mut roof_aabbs,
        &mut batcher,
        &mats,
        &bevel_cpu,
        &box_cpu,
        &sign_cpu,
        Vec2::new(-32.0, -30.5),
        Vec2::new(5.2, 9.5),
        4,
        Vec2::Y,
        mats.neon_tea,
        Vec3::new(1.0, 0.78, 0.25) * 2.8,
    );
    add_brick_shophouse_block(
        physics,
        renderer,
        destruction,
        &mut static_aabbs,
        &mut roof_aabbs,
        &mut batcher,
        &mats,
        &bevel_cpu,
        &box_cpu,
        &sign_cpu,
        Vec2::new(-41.0, -0.5),
        Vec2::new(5.8, 6.2),
        5,
        Vec2::X,
        mats.neon_pawn,
        Vec3::new(0.25, 1.0, 0.55) * 2.8,
    );
    add_brick_shophouse_block(
        physics,
        renderer,
        destruction,
        &mut static_aabbs,
        &mut roof_aabbs,
        &mut batcher,
        &mats,
        &bevel_cpu,
        &box_cpu,
        &sign_cpu,
        Vec2::new(-41.0, 13.5),
        Vec2::new(5.8, 6.2),
        4,
        Vec2::X,
        mats.sign_synapse,
        Vec3::new(1.0, 0.30, 0.78) * 2.6,
    );

    // Cyber Steel & Glass Curtain-Wall Midrises (North Cross Ave & East Market Plaza)
    add_cyber_glass_midrise(
        physics,
        renderer,
        destruction,
        &mut static_aabbs,
        &mut roof_aabbs,
        &mut batcher,
        &mats,
        &bevel_cpu,
        &sign_cpu,
        Vec2::new(-32.5, 42.5),
        Vec2::new(5.8, 8.2),
        26.0,
        -Vec2::Y,
        mats.sign_vivarium,
    );
    add_cyber_glass_midrise(
        physics,
        renderer,
        destruction,
        &mut static_aabbs,
        &mut roof_aabbs,
        &mut batcher,
        &mats,
        &bevel_cpu,
        &sign_cpu,
        Vec2::new(15.6, 43.5),
        Vec2::new(4.8, 9.0),
        28.0,
        -Vec2::X,
        mats.sign_static,
    );
    add_cyber_glass_midrise(
        physics,
        renderer,
        destruction,
        &mut static_aabbs,
        &mut roof_aabbs,
        &mut batcher,
        &mats,
        &bevel_cpu,
        &sign_cpu,
        Vec2::new(47.2, 7.0),
        Vec2::new(5.0, 11.2),
        24.0,
        -Vec2::X,
        mats.sign_billboard_2,
    );

    // Rusted Corrugated Industrial Warehouses (East Market Ave corners)
    add_industrial_warehouse_block(
        physics,
        renderer,
        destruction,
        &mut static_aabbs,
        &mut roof_aabbs,
        &mut batcher,
        &mats,
        &bevel_cpu,
        &box_cpu,
        &cyl_cpu,
        Vec2::new(41.2, -26.5),
        Vec2::new(5.8, 6.8),
        16.0,
        -Vec2::X,
    );
    add_industrial_warehouse_block(
        physics,
        renderer,
        destruction,
        &mut static_aabbs,
        &mut roof_aabbs,
        &mut batcher,
        &mats,
        &bevel_cpu,
        &box_cpu,
        &cyl_cpu,
        Vec2::new(41.2, 42.5),
        Vec2::new(5.8, 8.2),
        18.0,
        -Vec2::Y,
    );

    // No-Tell Motel glowing red canopy on East Central corner facing South Cross Ave
    let motel_pos = Vec3::new(14.5, 3.95, -5.6);
    add_destruct_box!(
        motel_pos,
        Vec3::new(3.4, 0.36, 1.6),
        MaterialKind::Metal,
        mats.dark_steel,
        Vec3::splat(0.45),
        Vec2::splat(2.0),
        [2, 1, 2],
        true
    );
    for &dy in &[-0.20f32, 0.0, 0.20] {
        batcher.push_destructible(
            &cyl_cpu,
            MaterialKind::Glass,
            mats.red_led,
            Mat4::from_translation(motel_pos + Vec3::new(0.0, dy, -1.62))
                * Mat4::from_rotation_z(FRAC_PI_2)
                * Mat4::from_scale(Vec3::new(0.07, 6.8, 0.07)),
            Vec3::new(5.2, 1.2, 1.8),
        );
    }
    batcher.push_destructible(
        &sign_cpu,
        MaterialKind::Glass,
        mats.sign_motel,
        Mat4::from_translation(motel_pos + Vec3::new(0.0, 0.05, -1.72))
            * Mat4::from_scale(Vec3::new(5.2, 1.05, 0.14)),
        Vec3::new(3.6, 2.0, 2.2),
    );
    map_lamps.push(LocalLightGpu {
        pos_radius: [13.0, 2.5, -9.5, 16.5],
        color_int: [1.0, 0.10, 0.28, 7.0],
    });

    // 3. DISTANT SKYLINE MEGATOWERS (pushed outside |x|>=56 or |z|>=58 so all H+Z streets are clear)
    let skyline: &[(f32, f32, f32, f32, f32, bool, usize)] = &[
        (-30.0, 74.0, 9.0, 9.0, 92.0, true, mats.megablock_glass),
        (-9.5, 78.0, 8.5, 8.0, 108.0, false, mats.tower),
        (11.0, 76.0, 9.0, 8.5, 98.0, true, mats.megablock_glass),
        (34.0, 72.0, 9.5, 9.0, 86.0, false, mats.megablock_rust),
        (-112.0, 62.0, 10.0, 10.0, 78.0, false, mats.tower),
        (96.0, 62.0, 10.0, 10.0, 82.0, true, mats.tower),
        (-112.0, -28.0, 10.0, 12.0, 84.0, true, mats.megablock_glass),
        (-112.0, 8.0, 10.0, 12.0, 96.0, false, mats.tower),
        (-112.0, 38.0, 10.0, 11.0, 76.0, false, mats.megablock_rust),
        (96.0, -28.0, 10.0, 12.0, 88.0, false, mats.megablock_glass),
        (96.0, 22.0, 10.0, 12.0, 94.0, true, mats.tower),
        (-42.0, -118.0, 10.0, 8.0, 78.0, false, mats.tower),
        (22.0, -118.0, 10.0, 8.0, 84.0, true, mats.megablock_glass),
    ];
    for &(tx, tz, hx, hz, h, has_spine, fmat) in skyline {
        // Phase 3b: glass megatowers get a facade mesh whose UVs land on the
        // 1.6 x 2.6 m window module for *this* tower's size (a shared 3x6 tile
        // mesh shrank the windows to ~0.75 m).
        let facade_mesh = if fmat == mats.megablock_glass {
            renderer.add_mesh(GpuMesh::unit_box(
                &renderer.ctx.device,
                v021::glass_uv(hx * 2.0, h),
            ))
        } else {
            tower_mesh
        };
        add_skyline_megatower(
            &mut prop_visuals,
            &mut batcher,
            &mats,
            &bevel_cpu,
            &cyl_cpu,
            facade_mesh,
            Vec2::new(tx, tz),
            Vec2::new(hx, hz),
            h,
            fmat,
            if has_spine {
                Some(mats.sign_redspine)
            } else {
                None
            },
            Vec3::new(3.8, 1.5, 1.6),
        );
    }

    // 4. VERTICAL INTERCHANGE — L1 SKYWALK RING (4.72 m), L2 ELEVATED EXPRESSWAY (10.80 m),
    //    L3 ROOFTOP OVERWATCH (16.10 m).  All ground streets stay traversable underneath.
    let l1_top = 4.72f32;
    let l1_center = 4.50f32;
    let l2_top = 10.80f32;
    let l2_center = 10.35f32;

    // Suspended canyon billboards & the old high scenic span (kept as skyline dressing).
    add_destruct_box!(
        Vec3::new(0.0, 21.0, 14.0),
        Vec3::new(16.0, 0.9, 1.8),
        MaterialKind::Metal,
        mats.dark_steel,
        Vec3::splat(0.45),
        Vec2::splat(2.0),
        [4, 1, 2],
        true
    );
    batcher.push_destructible(
        &bevel_cpu,
        MaterialKind::Metal,
        mats.dark_steel,
        Mat4::from_translation(Vec3::new(0.0, 35.0, 52.0))
            * Mat4::from_rotation_z(-0.24)
            * Mat4::from_scale(Vec3::new(38.0, 2.2, 2.6)),
        Vec3::splat(0.42),
    );
    batcher.push_destructible(
        &sign_cpu,
        MaterialKind::Glass,
        mats.neon_kowloon,
        Mat4::from_translation(Vec3::new(-1.5, 22.8, 52.0))
            * Mat4::from_scale(Vec3::new(11.0, 4.2, 0.5)),
        Vec3::new(1.2, 2.8, 3.4),
    );
    batcher.push_destructible(
        &sign_cpu,
        MaterialKind::Glass,
        mats.sign_billboard_1,
        Mat4::from_translation(Vec3::new(2.0, 32.0, 62.0))
            * Mat4::from_scale(Vec3::new(12.0, 15.5, 0.6)),
        Vec3::splat(2.6),
    );
    batcher.push_destructible(
        &cyl_cpu,
        MaterialKind::Metal,
        mats.dark_steel,
        Mat4::from_translation(Vec3::new(0.0, 12.2, 2.0))
            * Mat4::from_rotation_z(FRAC_PI_2)
            * Mat4::from_scale(Vec3::new(0.24, 18.0, 0.24)),
        Vec3::splat(0.45),
    );
    batcher.push_destructible(
        &sign_cpu,
        MaterialKind::Glass,
        mats.sign_kiroshi,
        Mat4::from_translation(Vec3::new(3.6, 10.6, 2.0))
            * Mat4::from_scale(Vec3::new(6.8, 3.3, 0.24)),
        Vec3::splat(2.6),
    );
    batcher.push_destructible(
        &sign_cpu,
        MaterialKind::Glass,
        mats.sign_billboard_2,
        Mat4::from_translation(Vec3::new(-4.8, 13.8, 18.0))
            * Mat4::from_scale(Vec3::new(5.8, 6.8, 0.24)),
        Vec3::splat(2.5),
    );

    // ---------------------------------------------------------------------------------------------
    // 4A. L1 SKYWALK RING — continuous promenades, cross-boulevard skybridges & market catwalks
    // ---------------------------------------------------------------------------------------------
    for &sx in &[-9.5f32, 9.5] {
        add_box!(
            Vec3::new(sx, l1_center, -7.0),
            Vec3::new(1.6, 0.22, 26.0),
            MaterialKind::Concrete,
            mats.concrete,
            Vec3::splat(0.72),
            None,
            true
        );
        let outward = if sx < 0.0 { -1.0f32 } else { 1.0 };
        let outer_x = sx + outward * 1.10;
        let inner_x = sx - outward * 1.54;
        // Outer rail: gaps at the market bridges and the L1->L2 stair head.
        for &(z0, z1) in &[(-32.9f32, -19.55f32), (-17.25, 8.35), (11.65, 18.9)] {
            add_steel_guardrail(
                &mut batcher,
                &cyl_cpu,
                mats.dark_steel,
                Vec3::new(outer_x, l1_top, z0),
                Vec3::new(outer_x, l1_top, z1),
            );
        }
        // Inner rail: gaps where both skybridges and the market catwalks join the promenade.
        for &(z0, z1) in &[
            (-32.9f32, -13.85f32),
            (-10.15, 6.35),
            (9.65, 15.15),
            (18.85, 18.9),
        ] {
            add_steel_guardrail(
                &mut batcher,
                &cyl_cpu,
                mats.dark_steel,
                Vec3::new(inner_x, l1_top, z0),
                Vec3::new(inner_x, l1_top, z1),
            );
        }
        // End rails leave exactly the stair mouth open at each promenade end.
        add_steel_guardrail(
            &mut batcher,
            &cyl_cpu,
            mats.dark_steel,
            Vec3::new(sx - 1.5, l1_top, -32.95),
            Vec3::new(sx - 0.92, l1_top, -32.95),
        );
        add_steel_guardrail(
            &mut batcher,
            &cyl_cpu,
            mats.dark_steel,
            Vec3::new(sx + 0.92, l1_top, -32.95),
            Vec3::new(sx + 1.5, l1_top, -32.95),
        );
        add_steel_guardrail(
            &mut batcher,
            &cyl_cpu,
            mats.dark_steel,
            Vec3::new(sx - 1.5, l1_top, 18.95),
            Vec3::new(sx - 0.92, l1_top, 18.95),
        );
        add_steel_guardrail(
            &mut batcher,
            &cyl_cpu,
            mats.dark_steel,
            Vec3::new(sx + 0.92, l1_top, 18.95),
            Vec3::new(sx + 1.5, l1_top, 18.95),
        );
        for &cz in &[-32.0f32, -23.0, -14.0, -5.0, 4.0, 13.0] {
            batcher.push_destructible(
                &cyl_cpu,
                MaterialKind::Metal,
                mats.dark_steel,
                Mat4::from_translation(Vec3::new(sx, 2.16, cz))
                    * Mat4::from_scale(Vec3::new(0.42, 4.32, 0.42)),
                Vec3::splat(0.45),
            );
            batcher.push_destructible(
                &bevel_cpu,
                MaterialKind::Metal,
                mats.dark_steel,
                Mat4::from_translation(Vec3::new(sx, 4.14, cz))
                    * Mat4::from_scale(Vec3::new(1.5, 0.32, 1.5)),
                Vec3::splat(0.5),
            );
        }
        // Warm lantern string above the promenade (night-market glow, purely decorative).
        for k in 0..13 {
            let z = -31.0 + k as f32 * 3.7;
            if (8.2..11.8).contains(&z) {
                continue;
            }
            batcher.push_static(
                &sign_cpu,
                mats.warm_glow,
                Mat4::from_translation(Vec3::new(sx, 6.25, z))
                    * Mat4::from_scale(Vec3::splat(0.16)),
                Vec3::new(3.6, 2.3, 1.0),
            );
        }
    }

    // Ground -> L1 access stairs (south pair reuses the old balcony approach, north pair is new).
    add_stair_with_rails(
        physics,
        &mut batcher,
        &cyl_cpu,
        &bevel_cpu,
        mats.dark_steel,
        Vec3::new(-9.2, 0.2, -38.85),
        Vec3::new(-9.5, l1_top, -33.0),
        1.8,
        14,
    );
    add_stair_with_rails(
        physics,
        &mut batcher,
        &cyl_cpu,
        &bevel_cpu,
        mats.dark_steel,
        Vec3::new(9.2, 0.2, -39.0),
        Vec3::new(9.5, l1_top, -33.0),
        1.8,
        16,
    );
    add_stair_with_rails(
        physics,
        &mut batcher,
        &cyl_cpu,
        &bevel_cpu,
        mats.dark_steel,
        Vec3::new(-9.2, 0.2, 24.8),
        Vec3::new(-9.5, l1_top, 19.0),
        1.8,
        14,
    );
    add_stair_with_rails(
        physics,
        &mut batcher,
        &cyl_cpu,
        &bevel_cpu,
        mats.dark_steel,
        Vec3::new(9.2, 0.2, 24.8),
        Vec3::new(9.5, l1_top, 19.0),
        1.8,
        14,
    );

    // L1 cross-boulevard skybridges (south one runs beneath the expressway for layered sightlines).
    for &(bz, bmat, btint) in &[
        (-12.0f32, mats.neon_cyber, Vec3::new(1.0, 0.22, 0.78)),
        (17.0, mats.neon_market, Vec3::new(1.0, 0.52, 0.20)),
    ] {
        add_box!(
            Vec3::new(0.0, l1_center, bz),
            Vec3::new(11.0, 0.22, 1.8),
            MaterialKind::Concrete,
            mats.concrete,
            Vec3::splat(0.70),
            None,
            true
        );
        for side in [-1.0f32, 1.0] {
            add_steel_guardrail(
                &mut batcher,
                &cyl_cpu,
                mats.dark_steel,
                Vec3::new(-7.8, l1_top, bz + side * 1.74),
                Vec3::new(7.8, l1_top, bz + side * 1.74),
            );
        }
        batcher.push_static(
            &sign_cpu,
            bmat,
            Mat4::from_translation(Vec3::new(0.0, 4.29, bz))
                * Mat4::from_scale(Vec3::new(20.0, 0.05, 3.2)),
            btint * 1.9,
        );
        batcher.push_destructible(
            &sign_cpu,
            MaterialKind::Glass,
            bmat,
            Mat4::from_translation(Vec3::new(0.0, 6.45, bz))
                * Mat4::from_scale(Vec3::new(7.5, 1.15, 0.22)),
            btint * 3.0,
        );
        for &px in &[-10.65f32, 10.65] {
            batcher.push_destructible(
                &cyl_cpu,
                MaterialKind::Metal,
                mats.dark_steel,
                Mat4::from_translation(Vec3::new(px, 2.14, bz))
                    * Mat4::from_scale(Vec3::new(0.38, 4.28, 0.38)),
                Vec3::splat(0.42),
            );
        }
    }

    // East-market & West-neon elevated catwalks overlooking both bomb sites, linked to the promenades.
    for &mx in &[-28.0f32, 28.0] {
        add_box!(
            Vec3::new(mx, l1_center, 5.9),
            Vec3::new(1.6, 0.22, 8.9),
            MaterialKind::Concrete,
            mats.pavement,
            Vec3::splat(0.78),
            None,
            true
        );
        for side in [-1.0f32, 1.0] {
            let ex = mx + side * 1.54;
            for &(z0, z1) in &[(-2.95f32, 8.35f32), (11.65, 14.75)] {
                add_steel_guardrail(
                    &mut batcher,
                    &cyl_cpu,
                    mats.dark_steel,
                    Vec3::new(ex, l1_top, z0),
                    Vec3::new(ex, l1_top, z1),
                );
            }
        }
        add_steel_guardrail(
            &mut batcher,
            &cyl_cpu,
            mats.dark_steel,
            Vec3::new(mx - 1.54, l1_top, -2.95),
            Vec3::new(mx + 1.54, l1_top, -2.95),
        );
        add_steel_guardrail(
            &mut batcher,
            &cyl_cpu,
            mats.dark_steel,
            Vec3::new(mx - 1.5, l1_top, 14.75),
            Vec3::new(mx - 0.92, l1_top, 14.75),
        );
        add_steel_guardrail(
            &mut batcher,
            &cyl_cpu,
            mats.dark_steel,
            Vec3::new(mx + 0.92, l1_top, 14.75),
            Vec3::new(mx + 1.5, l1_top, 14.75),
        );
        for &cz in &[-2.0f32, 2.5, 13.2] {
            batcher.push_destructible(
                &cyl_cpu,
                MaterialKind::Metal,
                mats.dark_steel,
                Mat4::from_translation(Vec3::new(mx, 2.14, cz))
                    * Mat4::from_scale(Vec3::new(0.38, 4.28, 0.38)),
                Vec3::splat(0.42),
            );
        }
    }
    add_stair_with_rails(
        physics,
        &mut batcher,
        &cyl_cpu,
        &bevel_cpu,
        mats.dark_steel,
        Vec3::new(-28.0, 0.05, 20.8),
        Vec3::new(-28.0, l1_top, 14.8),
        1.8,
        14,
    );
    add_stair_with_rails(
        physics,
        &mut batcher,
        &cyl_cpu,
        &bevel_cpu,
        mats.dark_steel,
        Vec3::new(28.0, 0.05, 20.8),
        Vec3::new(28.0, l1_top, 14.8),
        1.8,
        14,
    );

    for &sx in &[-1.0f32, 1.0] {
        let cx = sx * 18.0;
        add_box!(
            Vec3::new(cx, l1_center, 10.0),
            Vec3::new(8.4, 0.22, 1.6),
            MaterialKind::Concrete,
            mats.pavement,
            Vec3::splat(0.76),
            None,
            true
        );
        let (rx0, rx1) = if cx > 0.0 {
            (11.15f32, 26.35f32)
        } else {
            (-26.35f32, -11.15f32)
        };
        for side in [-1.0f32, 1.0] {
            add_steel_guardrail(
                &mut batcher,
                &cyl_cpu,
                mats.dark_steel,
                Vec3::new(rx0, l1_top, 10.0 + side * 1.54),
                Vec3::new(rx1, l1_top, 10.0 + side * 1.54),
            );
        }
        for &px in &[sx * 10.6, sx * 25.4] {
            batcher.push_destructible(
                &cyl_cpu,
                MaterialKind::Metal,
                mats.dark_steel,
                Mat4::from_translation(Vec3::new(px, 2.14, 10.0))
                    * Mat4::from_scale(Vec3::new(0.36, 4.28, 0.36)),
                Vec3::splat(0.42),
            );
        }
    }

    // Skywalk dressing: vending clutter, a market cart and benches give the elevated ring cover & life.
    place_destruct!(
        pf_bin,
        Vec3::new(10.0, l1_top, -2.5),
        0.4,
        Vec3::ONE,
        Vec3::ONE,
        false
    );
    place_destruct!(
        pf_chalkboard,
        Vec3::new(10.05, l1_top, -6.0),
        -0.35,
        Vec3::ONE,
        Vec3::ONE,
        false
    );
    place_destruct!(
        pf_barrel,
        Vec3::new(-10.0, l1_top, -6.0),
        0.0,
        Vec3::ONE,
        Vec3::ONE,
        false
    );
    place_destruct!(
        pf_crate,
        Vec3::new(-10.0, l1_top, 2.0),
        0.3,
        Vec3::ONE,
        Vec3::ONE,
        false
    );
    place_destruct!(
        pf_bench,
        Vec3::new(10.05, l1_top, 3.0),
        1.5708,
        Vec3::ONE,
        Vec3::ONE,
        false
    );
    place_destruct!(
        pf_cart,
        Vec3::new(28.3, l1_top, 2.0),
        -0.35,
        Vec3::ONE,
        Vec3::ONE,
        false
    );
    place_destruct!(
        pf_table_set,
        Vec3::new(-28.4, l1_top, 1.0),
        0.5,
        Vec3::ONE,
        Vec3::ONE,
        false
    );

    // ---------------------------------------------------------------------------------------------
    // 4B. L2 ELEVATED EXPRESSWAY — deck, piers, guardrails, neon median, on-ramp & access towers
    // ---------------------------------------------------------------------------------------------
    add_box!(
        Vec3::new(0.0, l2_center, -12.0),
        Vec3::new(48.0, 0.45, 5.0),
        MaterialKind::Concrete,
        mats.road,
        Vec3::ONE,
        None,
        true
    );
    for side in [-1.0f32, 1.0] {
        batcher.push_static(
            &bevel_cpu,
            mats.dark_steel,
            Mat4::from_translation(Vec3::new(0.0, 9.72, -12.0 + side * 4.92))
                * Mat4::from_scale(Vec3::new(96.0, 0.86, 0.34)),
            Vec3::splat(0.44),
        );
        batcher.push_static(
            &sign_cpu,
            if side < 0.0 {
                mats.cyan_glow
            } else {
                mats.red_led
            },
            Mat4::from_translation(Vec3::new(0.0, 9.90, -12.0 + side * 4.55))
                * Mat4::from_scale(Vec3::new(94.0, 0.07, 0.12)),
            Vec3::new(2.8, 2.4, 2.6),
        );
    }
    // Piers (outboard of both promenades so the central span stays 26 m clear over the boulevard).
    for &px in &[-43.0f32, -28.0, -13.0, 13.0, 28.0, 43.0] {
        add_box!(
            Vec3::new(px, 4.95, -12.0),
            Vec3::new(0.9, 4.95, 0.9),
            MaterialKind::Concrete,
            mats.concrete,
            Vec3::splat(0.62),
            None,
            false
        );
        add_box!(
            Vec3::new(px, 0.70, -12.0),
            Vec3::new(1.35, 0.70, 1.35),
            MaterialKind::Concrete,
            mats.concrete,
            Vec3::splat(0.54),
            None,
            false
        );
        add_box!(
            Vec3::new(px, 9.55, -12.0),
            Vec3::new(1.5, 0.35, 4.8),
            MaterialKind::Concrete,
            mats.concrete,
            Vec3::splat(0.60),
            None,
            false
        );
    }
    // Deck guardrails with deliberate openings at the ramp merge, access towers, L1 stair & roof catwalk.
    for &(x0, x1) in &[
        (-47.0f32, -25.3f32),
        (-20.5, 1.9),
        (7.1, 20.5),
        (25.3, 47.0),
    ] {
        add_steel_guardrail(
            &mut batcher,
            &cyl_cpu,
            mats.dark_steel,
            Vec3::new(x0, l2_top, -7.15),
            Vec3::new(x1, l2_top, -7.15),
        );
    }
    for &(x0, x1) in &[(-47.0f32, 9.1f32), (14.2, 32.9)] {
        add_steel_guardrail(
            &mut batcher,
            &cyl_cpu,
            mats.dark_steel,
            Vec3::new(x0, l2_top, -16.85),
            Vec3::new(x1, l2_top, -16.85),
        );
    }
    // End caps so the deck reads as a continuing viaduct rather than an open drop.
    for &ex in &[-47.6f32] {
        add_steel_guardrail(
            &mut batcher,
            &cyl_cpu,
            mats.dark_steel,
            Vec3::new(ex, l2_top, -16.8),
            Vec3::new(ex, l2_top, -7.2),
        );
        batcher.push_static(
            &bevel_cpu,
            mats.dark_steel,
            Mat4::from_translation(Vec3::new(ex * 1.006, 12.4, -12.0))
                * Mat4::from_scale(Vec3::new(0.7, 3.4, 11.4)),
            Vec3::splat(0.35),
        );
    }
    // East deck end stays open for the v0.2.1 Mid-Levels L2 skybridge.
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(47.6, l2_top, -16.8),
        Vec3::new(47.6, l2_top, -13.8),
    );
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(47.6, l2_top, -10.2),
        Vec3::new(47.6, l2_top, -7.2),
    );
    // Dashed cyan median + expressway lamp masts.
    for k in 0..11 {
        let dx = -45.0 + k as f32 * 9.0;
        batcher.push_static(
            &sign_cpu,
            mats.cyan_glow,
            Mat4::from_translation(Vec3::new(dx, l2_top + 0.03, -12.0))
                * Mat4::from_scale(Vec3::new(4.2, 0.04, 0.28)),
            Vec3::new(2.6, 2.8, 3.0),
        );
    }
    for &(lx, dir) in &[(-36.0f32, 1.0f32), (-12.0, -1.0), (12.0, 1.0), (36.0, -1.0)] {
        add_cyber_streetlamp(
            &mut batcher,
            &cyl_cpu,
            &bevel_cpu,
            mats.dark_steel,
            mats.cyan_glow,
            Vec3::new(lx, l2_top, -8.0),
            dir,
        );
        add_cyber_streetlamp(
            &mut batcher,
            &cyl_cpu,
            &bevel_cpu,
            mats.dark_steel,
            mats.warm_glow,
            Vec3::new(lx + 4.5, l2_top, -15.9),
            -dir,
        );
    }

    // Abandoned vehicles & roadworks on the deck itself (cover along the 96 m sightline).
    place_destruct!(
        pf_car,
        Vec3::new(-34.0, l2_top, -13.4),
        0.04,
        Vec3::ONE,
        Vec3::new(0.30, 0.34, 0.40),
        false
    );
    place_destruct!(
        pf_barrier,
        Vec3::new(10.0, l2_top, -14.5),
        0.15,
        Vec3::ONE,
        Vec3::ONE,
        false
    );
    place_destruct!(
        pf_barrel,
        Vec3::new(-4.0, l2_top, -9.8),
        0.0,
        Vec3::ONE,
        Vec3::ONE,
        false
    );
    place_destruct!(
        pf_barrel,
        Vec3::new(30.0, l2_top, -14.2),
        0.0,
        Vec3::ONE,
        Vec3::ONE,
        false
    );

    // On-ramp: 5.1 m wide, ~22 deg, rising from the Central Blvd north segment onto the deck.
    add_ramp(
        renderer,
        physics,
        &mut static_aabbs,
        &mut prop_visuals,
        Vec3::new(4.55, 0.22, 19.5),
        Vec3::new(4.55, l2_top, -7.0),
        5.1,
        0.55,
        mats.asphalt,
        Vec3::ONE,
    );
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(2.03, 0.22, 19.5),
        Vec3::new(2.03, l2_top, -7.0),
    );
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(7.07, 0.22, 19.5),
        Vec3::new(7.07, l2_top, -7.0),
    );
    // Cyan edge dashes mark the on-ramp surface at night (visual only, one per guardrail bay).
    for k in 0..7 {
        let z = 18.5 - k as f32 * 4.0;
        let y = 0.22 + (l2_top - 0.22) * ((19.5 - z) / 26.5).clamp(0.0, 1.0) + 0.09;
        for &ex in &[2.10f32, 7.00] {
            batcher.push_static(
                &sign_cpu,
                mats.cyan_glow,
                Mat4::from_translation(Vec3::new(ex, y, z))
                    * Mat4::from_scale(Vec3::new(0.16, 0.05, 2.0)),
                Vec3::new(1.0, 1.7, 2.4),
            );
        }
    }
    for &rz in &[14.0f32, 8.0, 2.0] {
        let t = ((19.5 - rz) / 26.5).clamp(0.0, 1.0);
        let surface = 0.22 + (l2_top - 0.22) * t;
        let h = (surface - 0.34).max(0.4);
        add_box!(
            Vec3::new(4.55, h * 0.5, rz),
            Vec3::new(0.44, h * 0.5, 0.44),
            MaterialKind::Concrete,
            mats.concrete,
            Vec3::splat(0.5),
            None,
            false
        );
    }
    // Merge gantry above the ramp head.
    for &px in &[1.8f32, 7.3] {
        batcher.push_destructible(
            &cyl_cpu,
            MaterialKind::Metal,
            mats.dark_steel,
            Mat4::from_translation(Vec3::new(px, 11.9, -7.7))
                * Mat4::from_scale(Vec3::new(0.16, 2.2, 0.16)),
            Vec3::splat(0.5),
        );
    }
    batcher.push_destructible(
        &sign_cpu,
        MaterialKind::Glass,
        mats.neon_cyber,
        Mat4::from_translation(Vec3::new(4.55, 13.15, -7.7))
            * Mat4::from_scale(Vec3::new(6.4, 1.1, 0.2)),
        Vec3::new(1.0, 0.4, 1.0) * 3.2,
    );

    // Two ground <-> expressway switchback stair towers at the north edge of the deck.
    for &sx in &[-22.9f32, 22.9] {
        add_switchback_stair_tower(
            physics,
            &mut static_boxes,
            &mut static_aabbs,
            &mut roof_aabbs,
            &mut prop_visuals,
            &mut batcher,
            &cyl_cpu,
            &bevel_cpu,
            mats.dark_steel,
            mats.concrete,
            sx,
            0.2,
            l2_top,
            1.8,
            -4.4,
            1.25,
            2.2,
        );
        add_box!(
            Vec3::new(sx, 10.58, -6.4),
            Vec3::new(2.35, 0.22, 0.6),
            MaterialKind::Concrete,
            mats.concrete,
            Vec3::splat(0.70),
            None,
            false
        );
        add_box!(
            Vec3::new(sx, 0.10, -1.3),
            Vec3::new(2.6, 0.10, 5.5),
            MaterialKind::Concrete,
            mats.concrete,
            Vec3::splat(0.52),
            None,
            false
        );
        for side in [-1.0f32, 1.0] {
            add_steel_guardrail(
                &mut batcher,
                &cyl_cpu,
                mats.dark_steel,
                Vec3::new(sx + side * 2.35, l2_top, -7.0),
                Vec3::new(sx + side * 2.35, l2_top, -5.8),
            );
        }
    }

    // L1 promenade -> L2 deck compact double-deck switchback (south edge, east side).
    // Lower flight runs east, upper flight returns west directly above it, leaving the top exit
    // clear of both the warehouse facade and the expressway deck.
    add_stair_flight(
        physics,
        &mut batcher,
        &bevel_cpu,
        MaterialKind::Metal,
        mats.dark_steel,
        Vec3::new(10.1, l1_top, -18.4),
        Vec3::new(14.6, 7.80, -18.4),
        2.0,
        10,
    );
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(10.1, l1_top, -19.46),
        Vec3::new(14.6, 7.80, -19.46),
    );
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(10.1, l1_top, -17.34),
        Vec3::new(14.6, 7.80, -17.34),
    );
    add_stair_flight(
        physics,
        &mut batcher,
        &bevel_cpu,
        MaterialKind::Metal,
        mats.dark_steel,
        Vec3::new(14.6, 7.80, -18.4),
        Vec3::new(10.1, l2_top, -18.4),
        2.0,
        10,
    );
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(14.6, 7.80, -19.46),
        Vec3::new(10.1, l2_top, -19.46),
    );
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(14.6, 7.80, -17.34),
        Vec3::new(12.4, 9.36, -17.34),
    );
    add_box!(
        Vec3::new(15.0, 7.62, -18.4),
        Vec3::new(1.0, 0.18, 1.0),
        MaterialKind::Concrete,
        mats.concrete,
        Vec3::splat(0.68),
        None,
        false
    );
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(15.9, 7.80, -19.3),
        Vec3::new(15.9, 7.80, -17.5),
    );
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(14.1, 7.80, -19.42),
        Vec3::new(15.9, 7.80, -19.42),
    );
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(14.1, 7.80, -17.38),
        Vec3::new(15.9, 7.80, -17.38),
    );
    add_box!(
        Vec3::new(10.1, 10.62, -17.7),
        Vec3::new(0.95, 0.18, 0.75),
        MaterialKind::Concrete,
        mats.concrete,
        Vec3::splat(0.68),
        None,
        false
    );
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(9.2, l2_top, -18.4),
        Vec3::new(9.2, l2_top, -17.1),
    );
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(11.0, l2_top, -18.4),
        Vec3::new(11.0, l2_top, -17.1),
    );

    // ---------------------------------------------------------------------------------------------
    // 4C. L3 ROOFTOP OVERWATCH — catwalk + external stair onto the East Market warehouse roof
    // ---------------------------------------------------------------------------------------------
    add_box!(
        Vec3::new(41.2, 16.02, -26.5),
        Vec3::new(5.5, 0.07, 6.5),
        MaterialKind::Concrete,
        mats.concrete,
        Vec3::splat(0.72),
        None,
        true
    );
    add_box!(
        Vec3::new(40.0, 10.58, -18.0),
        Vec3::new(7.0, 0.22, 1.0),
        MaterialKind::Metal,
        mats.dark_steel,
        Vec3::splat(0.60),
        None,
        false
    );
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(33.2, l2_top, -19.0),
        Vec3::new(46.8, l2_top, -19.0),
    );
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(33.2, l2_top, -19.0),
        Vec3::new(33.2, l2_top, -17.0),
    );
    add_box!(
        Vec3::new(47.9, 10.58, -18.2),
        Vec3::new(1.1, 0.22, 1.2),
        MaterialKind::Concrete,
        mats.concrete,
        Vec3::splat(0.62),
        None,
        false
    );
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(49.0, l2_top, -19.4),
        Vec3::new(49.0, l2_top, -17.0),
    );
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(46.9, l2_top, -17.05),
        Vec3::new(49.0, l2_top, -17.05),
    );
    add_stair_with_rails(
        physics,
        &mut batcher,
        &cyl_cpu,
        &bevel_cpu,
        mats.dark_steel,
        Vec3::new(48.2, l2_top, -19.4),
        Vec3::new(48.2, 16.10, -26.2),
        1.8,
        18,
    );
    add_box!(
        Vec3::new(48.2, 15.92, -26.7),
        Vec3::new(1.1, 0.18, 1.0),
        MaterialKind::Concrete,
        mats.concrete,
        Vec3::splat(0.62),
        None,
        false
    );
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(49.3, 16.10, -27.7),
        Vec3::new(49.3, 16.10, -26.25),
    );
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(47.15, 16.10, -27.7),
        Vec3::new(49.3, 16.10, -27.7),
    );
    add_box!(
        Vec3::new(47.45, 16.02, -26.9),
        Vec3::new(0.8, 0.07, 0.9),
        MaterialKind::Concrete,
        mats.concrete,
        Vec3::splat(0.62),
        None,
        false
    );
    for &px in &[35.0f32, 44.0] {
        add_box!(
            Vec3::new(px, 5.18, -18.75),
            Vec3::new(0.28, 5.18, 0.28),
            MaterialKind::Concrete,
            mats.concrete,
            Vec3::splat(0.48),
            None,
            false
        );
    }
    for &(pz, ph) in &[(-21.0f32, 5.80f32), (-24.5, 7.15)] {
        add_box!(
            Vec3::new(49.25, ph, pz),
            Vec3::new(0.26, ph, 0.26),
            MaterialKind::Concrete,
            mats.concrete,
            Vec3::splat(0.48),
            None,
            false
        );
    }
    // Roof perimeter guardrails with an opening where the external stair arrives.
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(35.9, 16.10, -20.1),
        Vec3::new(46.6, 16.10, -20.1),
    );
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(35.9, 16.10, -32.9),
        Vec3::new(46.6, 16.10, -32.9),
    );
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(35.9, 16.10, -32.9),
        Vec3::new(35.9, 16.10, -20.1),
    );
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(46.6, 16.10, -32.9),
        Vec3::new(46.6, 16.10, -28.8),
    );
    add_steel_guardrail(
        &mut batcher,
        &cyl_cpu,
        mats.dark_steel,
        Vec3::new(46.6, 16.10, -24.2),
        Vec3::new(46.6, 16.10, -20.1),
    );
    // Rooftop dressing: neon billboard facing the expressway, HVAC skids, bar table & crates.
    add_destruct_box!(
        Vec3::new(38.6, 18.05, -20.4),
        Vec3::new(3.6, 1.9, 0.22),
        MaterialKind::Glass,
        mats.neon_cyber,
        Vec3::new(1.0, 0.35, 1.1) * 2.9,
        Vec2::splat(2.0),
        [2, 1, 1],
        false
    );
    for &px in &[35.6f32, 41.6] {
        batcher.push_destructible(
            &cyl_cpu,
            MaterialKind::Metal,
            mats.dark_steel,
            Mat4::from_translation(Vec3::new(px, 17.1, -20.5))
                * Mat4::from_scale(Vec3::new(0.2, 2.0, 0.2)),
            Vec3::splat(0.5),
        );
    }
    add_destruct_box!(
        Vec3::new(37.2, 16.75, -30.6),
        Vec3::new(1.5, 0.65, 1.0),
        MaterialKind::Metal,
        mats.corrugated,
        Vec3::splat(0.6),
        Vec2::splat(2.0),
        [1, 1, 1],
        false
    );
    add_destruct_box!(
        Vec3::new(43.4, 16.75, -30.6),
        Vec3::new(1.4, 0.65, 1.0),
        MaterialKind::Metal,
        mats.corrugated,
        Vec3::splat(0.6),
        Vec2::splat(2.0),
        [1, 1, 1],
        false
    );
    add_cafe_umbrella(
        &mut batcher,
        &mut map_lamps,
        &cyl_cpu,
        &canopy_cpu,
        mats.dark_steel,
        mats.red_led,
        Vec3::new(43.5, 16.10, -24.0),
    );
    place_destruct!(
        pf_table_set,
        Vec3::new(42.4, 16.10, -23.1),
        0.3,
        Vec3::ONE,
        Vec3::ONE,
        false
    );
    place_destruct!(
        pf_barrel,
        Vec3::new(36.6, 16.10, -23.0),
        0.4,
        Vec3::ONE,
        Vec3::ONE,
        false
    );
    place_destruct!(
        pf_crate,
        Vec3::new(39.8, 16.10, -23.4),
        0.2,
        Vec3::ONE,
        Vec3::ONE,
        false
    );

    // 5. NEON SIGNS ACROSS CORNERS, STEAMING MANHOLES, FOOD STANDS, TRASHBINS & VEHICLES
    let canyon_neons: &[(f32, f32, f32, f32, f32, f32, usize, Vec3, Vec3)] = &[
        (
            9.6,
            5.8,
            -26.0,
            0.16,
            2.6,
            9.5,
            mats.sign_24h,
            Vec3::new(4.4, 2.2, 2.4),
            Vec3::new(1.0, 0.16, 0.26),
        ),
        (
            -9.6,
            5.6,
            -24.0,
            0.16,
            2.6,
            9.5,
            mats.sign_hotel,
            Vec3::new(3.8, 3.6, 4.4),
            Vec3::new(0.24, 0.62, 1.0),
        ),
        (
            -9.6,
            7.6,
            -2.0,
            0.22,
            1.8,
            3.8,
            mats.neon_kowloon,
            Vec3::splat(3.0),
            Vec3::new(0.15, 0.92, 1.0),
        ),
        (
            9.6,
            8.2,
            8.0,
            0.22,
            4.6,
            1.8,
            mats.neon_cyber,
            Vec3::splat(3.1),
            Vec3::new(1.0, 0.22, 0.72),
        ),
        (
            -28.0,
            7.2,
            20.2,
            3.8,
            1.8,
            0.22,
            mats.neon_market,
            Vec3::splat(3.0),
            Vec3::new(1.0, 0.34, 0.14),
        ),
        (
            28.0,
            7.2,
            -17.4,
            3.8,
            1.8,
            0.22,
            mats.neon_clinic,
            Vec3::splat(3.0),
            Vec3::new(0.30, 0.68, 1.0),
        ),
        (
            22.2,
            6.5,
            4.0,
            0.22,
            4.2,
            1.8,
            mats.neon_tea,
            Vec3::splat(2.9),
            Vec3::new(1.0, 0.78, 0.22),
        ),
    ];
    for &(nx, ny, nz, sx, sy, sz, nmat, ntint, lrgb) in canyon_neons {
        batcher.push_destructible(
            &sign_cpu,
            MaterialKind::Glass,
            nmat,
            Mat4::from_translation(Vec3::new(nx, ny, nz)) * Mat4::from_scale(Vec3::new(sx, sy, sz)),
            ntint,
        );
        if map_lamps.len() < 52 {
            map_lamps.push(LocalLightGpu {
                pos_radius: [nx * 0.88, ny - 1.2, nz, 14.5],
                color_int: [lrgb.x, lrgb.y, lrgb.z, 4.4],
            });
        }
    }

    // Bilingual HK street signs at corners
    for &(sx, sz, smat, sw, sh, yaw) in &[
        (-7.6f32, -18.2, mats.street_nathan, 1.75, 0.65, 0.15),
        (7.6, -18.2, mats.street_warning, 0.85, 0.85, -0.18),
        (-22.8, -6.2, mats.street_nathan, 1.75, 0.65, -0.45),
        (22.6, 19.8, mats.street_warning, 0.85, 0.85, 0.35),
        (7.6, 19.8, mats.street_nathan, 1.75, 0.65, -0.15),
    ] {
        batcher.push_destructible(
            &cyl_cpu,
            MaterialKind::Metal,
            mats.dark_steel,
            Mat4::from_translation(Vec3::new(sx, 1.22, sz))
                * Mat4::from_scale(Vec3::new(0.08, 2.04, 0.08)),
            Vec3::splat(0.55),
        );
        batcher.push_destructible(
            &sign_cpu,
            MaterialKind::Metal,
            smat,
            Mat4::from_translation(Vec3::new(sx, 2.55, sz))
                * Mat4::from_rotation_y(yaw)
                * Mat4::from_scale(Vec3::new(sw, sh, 0.06)),
            Vec3::splat(1.1),
        );
    }

    // Hong Kong Street Food Stands + Seating + Props across Central, West Neon Alley, North Cross & East Market Plaza!
    let food_stands: &[(Vec3, f32, usize)] = &[
        (Vec3::new(35.8, 0.20, 4.5), -FRAC_PI_2, mats.neon_market),
        (Vec3::new(35.8, 0.20, 11.5), -FRAC_PI_2, mats.neon_tea),
        (Vec3::new(-33.4, 0.20, 6.5), FRAC_PI_2, mats.neon_kowloon),
        (Vec3::new(-14.5, 0.20, -18.2), 0.0, mats.sign_24h),
    ];
    for (i, &(fpos, fyaw, fsmat)) in food_stands.iter().enumerate() {
        add_food_stand(
            &mut batcher,
            &mut map_lamps,
            &box_cpu,
            &cyl_cpu,
            &bevel_cpu,
            &sign_cpu,
            &mats,
            fpos,
            fyaw,
            fsmat,
        );
        let fwd = Vec3::new(fyaw.sin(), 0.0, fyaw.cos());
        let right = Vec3::new(fyaw.cos(), 0.0, -fyaw.sin());
        place_destruct!(
            pf_propane,
            fpos + right * 1.9 + Vec3::Y * 0.0,
            fyaw,
            Vec3::ONE,
            Vec3::ONE,
            false
        );
        place_destruct!(
            pf_plastic_crate,
            fpos - right * 1.9,
            fyaw + 0.3,
            Vec3::ONE,
            Vec3::ONE,
            false
        );
        place_destruct!(
            pf_chalkboard,
            fpos + fwd * 1.9 + right * 1.3,
            fyaw - 0.35,
            Vec3::ONE,
            Vec3::ONE,
            false
        );
        if i < 3 {
            place_destruct!(
                pf_table_set,
                fpos + fwd * 3.1 - right * 0.8,
                fyaw + 0.2,
                Vec3::ONE,
                Vec3::ONE,
                false
            );
        }
    }

    // Refined Cafe Umbrellas paired with Outdoor Table/Chair Sets on East Central sidewalk & East Plaza
    for &uz in &[-30.0f32, -21.0, 0.0] {
        let upos = Vec3::new(8.5, 0.20, uz);
        add_cafe_umbrella(
            &mut batcher,
            &mut map_lamps,
            &cyl_cpu,
            &canopy_cpu,
            mats.dark_steel,
            mats.red_led,
            upos,
        );
        place_destruct!(
            pf_table_set,
            upos + Vec3::new(0.0, 0.0, 0.9),
            0.3,
            Vec3::ONE,
            Vec3::ONE,
            false
        );
    }

    // Street Trash Cans, Trash Bags, Bins, Benches & Utility Boxes at corners & alleys
    let trash_spots: &[(Vec3, f32)] = &[
        (Vec3::new(-8.2, 0.20, -21.5), 0.2),
        (Vec3::new(8.2, 0.20, -17.5), -0.4),
        (Vec3::new(-22.8, 0.20, -4.5), 0.8),
        (Vec3::new(-33.4, 0.20, 17.5), -0.3),
        (Vec3::new(22.6, 0.20, 16.5), 0.6),
        (Vec3::new(33.4, 0.20, -21.0), -0.7),
        (Vec3::new(-8.2, 0.20, 34.5), 0.1),
    ];
    for (ti, &(tpos, tyaw)) in trash_spots.iter().enumerate() {
        if ti % 2 == 0 {
            place_destruct!(pf_trash_can, tpos, tyaw, Vec3::ONE, Vec3::ONE, false);
        } else {
            place_destruct!(pf_bin, tpos, tyaw, Vec3::ONE, Vec3::ONE, false);
        }
        place_destruct!(
            pf_trashbag,
            tpos + Vec3::new(0.65, 0.0, 0.25),
            tyaw + 1.1,
            Vec3::ONE,
            Vec3::ONE,
            false
        );
        if ti < 4 {
            place_destruct!(
                pf_cardboard,
                tpos + Vec3::new(-0.55, 0.0, 0.45),
                tyaw + 0.5,
                Vec3::ONE,
                Vec3::ONE,
                false
            );
        }
    }
    for &(bpos, byaw) in &[
        (Vec3::new(-8.4, 0.20, 9.5), FRAC_PI_2),
        (Vec3::new(35.0, 0.20, 16.0), -FRAC_PI_2),
        (Vec3::new(-16.0, 0.20, 20.2), 0.0),
    ] {
        place_destruct!(pf_bench, bpos, byaw, Vec3::ONE, Vec3::ONE, false);
    }
    for &(upos, uyaw) in &[
        (Vec3::new(-11.0, 0.20, -5.8), 0.0),
        (Vec3::new(22.4, 0.20, -20.0), FRAC_PI_2),
        (Vec3::new(-33.2, 0.20, -4.0), FRAC_PI_2),
    ] {
        place_destruct!(pf_utility_box, upos, uyaw, Vec3::ONE, Vec3::ONE, false);
    }

    // Round cast-iron manhole covers + GPU translucent rising steam plumes (street level & beneath deck)
    let steam_vents = [
        Vec3::new(2.0, 0.04, -27.5),
        Vec3::new(-2.4, 0.04, -6.0),
        Vec3::new(-27.5, 0.04, 6.0),
        Vec3::new(27.8, 0.04, 8.0),
        Vec3::new(4.6, 0.04, -12.0),
        Vec3::new(-19.0, 0.04, -12.6),
        Vec3::new(19.5, 0.04, -11.4),
        Vec3::new(41.0, 0.04, -24.0),
    ];
    for &sv in &steam_vents {
        batcher.push_static(
            &cyl_cpu,
            mats.manhole,
            Mat4::from_translation(Vec3::new(sv.x, 0.032, sv.z))
                * Mat4::from_scale(Vec3::new(1.1, 0.024, 1.1)),
            Vec3::splat(0.95),
        );
    }
    renderer.set_steam_vents(&steam_vents);

    for &z in &[-36.0f32, -22.0, -2.0, 14.0, 36.0] {
        add_cyber_streetlamp(
            &mut batcher,
            &cyl_cpu,
            &bevel_cpu,
            mats.dark_steel,
            mats.cyan_glow,
            Vec3::new(-7.6, 0.2, z),
            1.0,
        );
        add_cyber_streetlamp(
            &mut batcher,
            &cyl_cpu,
            &bevel_cpu,
            mats.dark_steel,
            mats.warm_glow,
            Vec3::new(7.6, 0.2, z),
            -1.0,
        );
        if (z as i32).abs() % 16 < 10 {
            // Compact street trees kept below the L1 promenade soffit (4.28 m).
            place_static!(
                pf_tree,
                Vec3::new(-8.5, 0.2, z + 2.5),
                z,
                Vec3::splat(0.52),
                Vec3::new(0.55, 0.65, 0.55),
                Some(MaterialKind::Wood),
                false
            );
            place_static!(
                pf_tree,
                Vec3::new(8.5, 0.2, z - 2.5),
                -z,
                Vec3::splat(0.52),
                Vec3::new(0.55, 0.65, 0.55),
                Some(MaterialKind::Wood),
                false
            );
        }
        if z.abs() < 20.0 {
            place_destruct!(
                pf_lantern,
                Vec3::new(-10.15, l1_top, z),
                0.0,
                Vec3::splat(0.60),
                Vec3::new(2.6, 1.2, 1.0),
                false
            );
            place_destruct!(
                pf_lantern,
                Vec3::new(10.15, l1_top, z),
                0.0,
                Vec3::splat(0.60),
                Vec3::new(1.0, 1.4, 2.6),
                false
            );
        }
    }
    // Side-street lamps in West Neon Alley & East Market Ave
    for &(lx, lz, dir) in &[
        (-33.0, 0.0, 1.0),
        (-22.8, 12.0, -1.0),
        (22.6, -24.0, 1.0),
        (22.6, 4.0, 1.0),
    ] {
        add_cyber_streetlamp(
            &mut batcher,
            &cyl_cpu,
            &bevel_cpu,
            mats.dark_steel,
            mats.cyan_glow,
            Vec3::new(lx, 0.2, lz),
            dir,
        );
    }

    // Polished Vehicles (Full procedural denting & shattering!)
    let hero_car = Vec3::new(1.2, 0.03, -8.0);
    place_destruct!(
        pf_car,
        hero_car,
        0.03,
        Vec3::ONE,
        Vec3::new(0.24, 0.28, 0.34),
        false
    );
    batcher.push_destructible(
        &cyl_cpu,
        MaterialKind::Glass,
        mats.red_led,
        Mat4::from_translation(hero_car + Vec3::new(0.0, 0.60, -2.18))
            * Mat4::from_rotation_z(FRAC_PI_2)
            * Mat4::from_scale(Vec3::new(0.05, 1.75, 0.05)),
        Vec3::new(5.5, 1.3, 1.2),
    );
    map_lamps.push(LocalLightGpu {
        pos_radius: [hero_car.x, 0.55, hero_car.z - 2.6, 9.5],
        color_int: [1.0, 0.08, 0.08, 5.2],
    });
    map_lamps.push(LocalLightGpu {
        pos_radius: [hero_car.x, 0.65, hero_car.z + 3.2, 11.0],
        color_int: [1.0, 0.92, 0.78, 4.0],
    });

    place_destruct!(
        pf_moto,
        Vec3::new(8.2, 0.03, -10.5),
        -0.9,
        Vec3::ONE,
        Vec3::ONE,
        false
    );
    place_destruct!(
        pf_car,
        Vec3::new(-3.6, 0.03, 14.0),
        PI,
        Vec3::ONE,
        Vec3::new(0.32, 0.36, 0.42),
        false
    );
    map_lamps.push(LocalLightGpu {
        pos_radius: [-3.6, 0.65, 10.8, 10.0],
        color_int: [1.0, 0.92, 0.78, 3.6],
    });
    place_destruct!(
        pf_truck_red,
        Vec3::new(-18.0, 0.03, -12.0),
        FRAC_PI_2,
        Vec3::ONE,
        Vec3::ONE,
        false
    );
    place_destruct!(
        pf_moto,
        Vec3::new(-28.0, 0.03, 13.0),
        0.4,
        Vec3::ONE,
        Vec3::ONE,
        false
    );
    place_destruct!(
        pf_car,
        Vec3::new(28.0, 0.03, -2.0),
        0.15,
        Vec3::ONE,
        Vec3::new(0.45, 0.24, 0.22),
        false
    );
    place_destruct!(
        pf_covered_car,
        Vec3::new(-3.4, 0.03, 33.5),
        0.08,
        Vec3::ONE,
        Vec3::ONE,
        false
    );

    place_destruct!(
        pf_cart,
        Vec3::new(-23.2, 0.20, 2.0),
        -FRAC_PI_2,
        Vec3::ONE,
        Vec3::ONE,
        false
    );
    place_destruct!(
        pf_hydrant,
        Vec3::new(-7.8, 0.2, -19.5),
        0.0,
        Vec3::ONE,
        Vec3::ONE,
        false
    );
    place_destruct!(
        pf_hydrant,
        Vec3::new(22.6, 0.2, 18.0),
        0.0,
        Vec3::ONE,
        Vec3::ONE,
        false
    );
    place_destruct!(
        pf_barrier,
        Vec3::new(0.8, 0.02, 2.5),
        0.1,
        Vec3::ONE,
        Vec3::ONE,
        false
    );
    place_destruct!(
        pf_barrier_02,
        Vec3::new(-12.5, 0.02, 26.0),
        FRAC_PI_2 - 0.15,
        Vec3::ONE,
        Vec3::ONE,
        false
    );

    // 6. ALLEYWAY & ROAD-END PROP BARRICADES (Block every road-to-nowhere!)
    let dead_ends: &[(Vec3, f32, f32)] = &[
        (Vec3::new(0.0, 0.02, 45.2), PI, 14.0), // Central North end
        (Vec3::new(38.5, 0.02, -12.0), -FRAC_PI_2, 10.0), // South Cross East end
        (Vec3::new(-38.5, 0.02, 26.0), FRAC_PI_2, 10.0), // North Cross West end
        (Vec3::new(38.5, 0.02, 26.0), -FRAC_PI_2, 10.0), // North Cross East end
        (Vec3::new(28.0, 0.02, -34.5), 0.0, 9.0), // East Market South end
        (Vec3::new(28.0, 0.02, 34.5), PI, 9.0), // East Market North end
    ];
    for (bi, &(bpos, byaw, width)) in dead_ends.iter().enumerate() {
        let right = Vec3::new(byaw.cos(), 0.0, -byaw.sin());
        let fwd = Vec3::new(byaw.sin(), 0.0, byaw.cos());

        // Chain-link construction fencing across the dead-end width
        let segs = (width / 3.2).ceil().max(2.0) as usize;
        for si in 0..segs {
            let off = -width * 0.5 + (si as f32 + 0.5) * (width / segs as f32);
            place_static!(
                pf_fence,
                bpos + right * off - fwd * 0.7,
                byaw,
                Vec3::ONE,
                Vec3::ONE,
                Some(MaterialKind::Metal),
                false
            );
        }
        // Angled concrete barriers + warning sign + stacked crates/barrels/trash in front
        place_destruct!(
            pf_barrier_02,
            bpos - right * 1.4,
            byaw + 0.12,
            Vec3::ONE,
            Vec3::ONE,
            false
        );
        place_destruct!(
            pf_barrier,
            bpos + right * 1.5,
            byaw - 0.10,
            Vec3::ONE,
            Vec3::ONE,
            false
        );
        if bi % 2 == 0 {
            place_destruct!(
                pf_truck_purple,
                bpos + right * 2.4 - fwd * 0.1,
                byaw + 1.35,
                Vec3::ONE,
                Vec3::ONE,
                false
            );
        } else {
            place_destruct!(
                pf_crate,
                bpos + right * 2.5,
                byaw + 0.25,
                Vec3::ONE,
                Vec3::ONE,
                false
            );
            place_destruct!(
                pf_barrel,
                bpos + right * 3.4,
                byaw,
                Vec3::ONE,
                Vec3::ONE,
                false
            );
        }
        place_destruct!(
            pf_trash_can,
            bpos - right * 2.8,
            byaw + 0.5,
            Vec3::ONE,
            Vec3::ONE,
            false
        );
        place_destruct!(
            pf_trashbag,
            bpos - right * 2.2 + fwd * 0.5,
            byaw,
            Vec3::ONE,
            Vec3::ONE,
            false
        );
        batcher.push_destructible(
            &cyl_cpu,
            MaterialKind::Metal,
            mats.dark_steel,
            Mat4::from_translation(bpos + fwd * 0.5 + Vec3::Y * 1.1)
                * Mat4::from_scale(Vec3::new(0.08, 2.2, 0.08)),
            Vec3::splat(0.55),
        );
        batcher.push_destructible(
            &sign_cpu,
            MaterialKind::Metal,
            mats.street_warning,
            Mat4::from_translation(bpos + fwd * 0.5 + Vec3::Y * 2.2)
                * Mat4::from_rotation_y(byaw)
                * Mat4::from_scale(Vec3::new(1.1, 1.1, 0.08)),
            Vec3::splat(1.2),
        );

        // Solid boundary stop behind the barricade so player cannot exit the playable block
        let stop_half = right.abs() * (width * 0.55) + fwd.abs() * 0.6 + Vec3::Y * 1.8;
        physics.add_static_box(
            bpos - fwd * 1.4 + Vec3::Y * 1.8,
            stop_half,
            ColliderTag {
                kind: ColliderKind::StaticWorld,
                id: 0,
                material: MaterialKind::Concrete,
            },
        );
    }

    for &(wx, wz) in &[(-9.2f32, 14.0), (9.2, 15.0), (-22.6, 15.5)] {
        let vw = VoxelWall::new(
            physics,
            destruction.voxel_walls.len() as u32,
            Vec3::new(wx - 1.1, 0.20, wz - 0.08),
            Vec3::new(0.30, 0.30, 0.12),
            [8, 6, 1],
            AnchorMode::GroundOnly,
            MaterialKind::Wood,
            MaterialKind::Wood,
            mats.wood,
            mats.wood,
            renderer.add_mesh(GpuMesh::empty(&renderer.ctx.device, "hk_w_o")),
            renderer.add_mesh(GpuMesh::empty(&renderer.ctx.device, "hk_w_c")),
            Vec3::new(0.75, 0.55, 0.35),
            0.0,
            24.0,
            24.0,
            Some(120.0),
        );
        destruction.voxel_walls.push(vw);
    }

    for &(fx, fy, fz) in &[
        (-8.6f32, 0.72, -23.0),
        (8.8, 0.72, 4.0),
        (-22.8, 0.72, -3.2),
    ] {
        let slices = fracture_cpu_mesh(&GpuMesh::unit_box_cpu(Vec2::ONE), [2, 2, 2]);
        let piece_defs = slices
            .into_iter()
            .map(|(cpu, lc, half)| {
                let sid = renderer.add_mesh(GpuMesh::from_cpu(
                    &renderer.ctx.device,
                    "hk_crate_slice",
                    &cpu,
                ));
                (sid, lc, half, 38.0)
            })
            .collect();
        let id = destruction.fracture_props.len() as u32;
        destruction.fracture_props.push(FractureProp::new(
            physics,
            id,
            Vec3::new(fx, fy, fz),
            MaterialKind::Wood,
            mats.wood,
            Vec3::ONE,
            0.0,
            piece_defs,
        ));
    }

    // =====================================================================================
    // v0.2.1 CENTRAL EXPANSION — Des Voeux / Mid-Levels / Queen's Road -> Lan Kwai Fong.
    // Geometry lives in the map-only `v021` module; anchors are exposed from
    // `v021_anchors` for the raid/extraction systems.
    // =====================================================================================
    {
        let mut ctx = v021::DistrictCtx {
            renderer: &mut *renderer,
            physics: &mut *physics,
            destruction: &mut *destruction,
            static_boxes: &mut static_boxes,
            static_aabbs: &mut static_aabbs,
            roof_aabbs: &mut roof_aabbs,
            indoor_zones: &mut indoor_zones,
            prop_visuals: &mut prop_visuals,
            map_lamps: &mut map_lamps,
            batcher: &mut batcher,
            mats: &mats,
            box_cpu: &box_cpu,
            sign_cpu: &sign_cpu,
            bevel_cpu: &bevel_cpu,
            cyl_cpu: &cyl_cpu,
            canopy_cpu: &canopy_cpu,
        };
        v021::build_des_voeux(&mut ctx);
        v021::build_midlevels(&mut ctx);
        v021::build_queens_road_lkf(&mut ctx);
        v021::build_gta_venue_dressing(&mut ctx);
        // Phase 3b: walkable interiors + route furniture on the Phase 3a anchors.
        v022_interiors::build_gta_interiors(&mut ctx);
        v022_roads::log_road_graph();
        v021::log_anchor_catalogue();
        v021::log_gta_anchor_catalogue();
    }

    // Invisible 15°–38° curb-cut wedges at every designated crossing (visible kerbs stay square).
    let curb_cuts: &[(f32, f32, f32, f32, f32)] = &[
        (-7.2, -12.0, -1.0, 0.0, 4.0),
        (7.2, -12.0, 1.0, 0.0, 4.0),
        (-7.2, 26.0, -1.0, 0.0, 4.0),
        (7.2, 26.0, 1.0, 0.0, 4.0),
        (23.6, -12.0, -1.0, 0.0, 3.0),
        (32.4, -12.0, 1.0, 0.0, 3.0),
        (23.6, 26.0, -1.0, 0.0, 3.0),
        (32.4, 26.0, 1.0, 0.0, 3.0),
        (-7.2, -50.0, -1.0, 0.0, 3.6),
        (7.2, -50.0, 1.0, 0.0, 3.6),
        (-46.0, -7.0, 0.0, 1.0, 3.6),
        (-46.0, -17.0, 0.0, -1.0, 3.6),
        (48.0, -40.0, -1.0, 0.0, 3.0),
        (54.0, -40.0, 1.0, 0.0, 3.0),
    ];
    for &(bx, bz, dx, dz, w) in curb_cuts {
        v021_wedges::add_curb_wedge(
            physics,
            Vec3::new(bx, 0.02, bz),
            Vec3::new(dx, 0.0, dz),
            w,
            0.20,
            0.44,
            MaterialKind::Concrete,
        );
    }
    let old_area = 96.0f32 * 96.0;
    let new_area = (PLAYABLE_BOUNDS_MAX.x - PLAYABLE_BOUNDS_MIN.x)
        * (PLAYABLE_BOUNDS_MAX.z - PLAYABLE_BOUNDS_MIN.z);
    eprintln!(
        "[HK v0.2.1] Central playable envelope {:.0} m² -> {:.0} m² (+{:.0}%)",
        old_area,
        new_area,
        (new_area / old_area - 1.0) * 100.0
    );

    // Layered neon pools: cyan expressway underglow, warm market catwalks & a magenta rooftop bar.
    for &lx in &[-36.0f32, -12.0, 12.0, 36.0] {
        map_lamps.push(LocalLightGpu {
            pos_radius: [lx, 9.35, -12.0, 15.0],
            color_int: [0.24, 0.76, 1.0, 5.0],
        });
    }
    // Walkable-surface fills: warm lantern pools along the promenades and cool lamps on the deck itself.
    for &pz in &[-25.0f32, -10.0, 3.0, 16.0] {
        for &px in &[-9.5f32, 9.5] {
            map_lamps.push(LocalLightGpu {
                pos_radius: [px, 5.75, pz, 7.5],
                color_int: [1.0, 0.62, 0.32, 2.4],
            });
        }
    }
    for &lx in &[-36.0f32, -12.0, 12.0, 36.0] {
        map_lamps.push(LocalLightGpu {
            pos_radius: [lx, 12.0, -12.0, 12.0],
            color_int: [0.30, 0.82, 1.0, 3.0],
        });
    }
    for &lx in &[-28.0f32, 28.0] {
        map_lamps.push(LocalLightGpu {
            pos_radius: [lx, 5.55, 6.0, 8.0],
            color_int: [1.0, 0.60, 0.28, 2.2],
        });
    }
    for &lx in &[-28.0f32, 28.0] {
        map_lamps.push(LocalLightGpu {
            pos_radius: [lx, 4.0, 7.0, 11.0],
            color_int: [1.0, 0.56, 0.20, 4.2],
        });
    }
    map_lamps.push(LocalLightGpu {
        pos_radius: [0.0, 6.0, -12.0, 12.0],
        color_int: [0.20, 0.90, 1.0, 3.4],
    });
    map_lamps.push(LocalLightGpu {
        pos_radius: [41.2, 17.4, -24.0, 13.5],
        color_int: [1.0, 0.22, 0.76, 6.0],
    });

    // Merge spatial buckets into static visual batches + live destructible batches!
    batcher.flush(physics, destruction, renderer, &mut prop_visuals);

    indoor_zones.push(Aabb {
        min: Vec3::new(-16.0, 0.0, -45.0),
        max: Vec3::new(-10.0, 4.5, 45.0),
    });
    indoor_zones.push(Aabb {
        min: Vec3::new(10.0, 0.0, -45.0),
        max: Vec3::new(16.0, 4.5, 45.0),
    });

    // Default world hour: pre-sunset golden light with a low, sideways sun so the
    // volumetric pass throws long godrays between the facades. `--tod` overrides it.
    renderer.weather.time_of_day = 17.8;
    renderer.weather.snow_intensity = 0.0;
    renderer
        .weather
        .update_roof_map(&renderer.ctx.queue, &roof_aabbs);
    sync_dirty_voxel_meshes(renderer, destruction);

    // v0.2.1 raid loot: manifest-driven GLB props on the high-value anchors so
    // raid containers have diegetic geometry.
    add_loot_anchor_props(renderer, &mut prop_visuals);
    // GTA objective props: the same loot GLBs now mark every mission beat.
    add_mission_objective_props(renderer, &mut prop_visuals);

    // Bot patrol graph: the v0.2.1 street waypoints plus the Phase 3b interior
    // and route points, so bots can walk the new venues.
    let mut bot_waypoints: Vec<Vec3> = vec![
        Vec3::new(-2.0, 0.2, -12.0),
        Vec3::new(-34.0, 0.2, -12.0),
        Vec3::new(-28.0, 0.2, 26.0),
        Vec3::new(0.0, 0.2, 26.0),
        Vec3::new(28.0, 0.2, 26.0),
        Vec3::new(28.0, 0.2, 8.5),
        Vec3::new(34.0, 0.2, -12.0),
        Vec3::new(-27.0, 0.2, -2.0),
        Vec3::new(27.0, 0.2, -2.0),
        Vec3::new(-18.0, 0.2, -12.0),
        Vec3::new(18.0, 0.2, -12.0),
        Vec3::new(-28.0, 0.2, 6.0),
        Vec3::new(0.0, 0.2, 8.0),
        Vec3::new(0.0, 0.2, -30.0),
    ];
    bot_waypoints.extend(v022_interiors::bot_waypoints());
    eprintln!(
        "[HK v0.2.2 GTA] bot waypoints {} street + new interiors",
        bot_waypoints.len()
    );

    DeSnowMap {
        assets,
        static_boxes,
        static_aabbs,
        roof_aabbs,
        indoor_zones,
        prop_visuals,
        map_lamps,
        bomb_sites: [Vec3::new(-28.0, 0.2, 6.0), Vec3::new(28.0, 0.2, 8.5)],
        spawn_ct: Vec3::new(-0.8, 0.25, -42.0),
        spawn_t: Vec3::new(0.4, 0.25, 42.0),
        bot_waypoints,
    }
}

/// Places the CC0 v0.2.1 loot props on [`HIGH_VALUE_LOOT_ANCHORS`].
///
/// The manifest (`assets/models/loot/loot_manifest.json`) stays the asset-side
/// source of truth: geometry, material directory and normalised extent all come
/// from it, so regenerating the props only changes the JSON. A missing manifest
/// or mesh degrades to "no props" instead of failing the map build.
fn add_loot_anchor_props(renderer: &mut Renderer, prop_visuals: &mut Vec<PropMeshInstance>) {
    #[derive(serde::Deserialize)]
    struct LootManifest {
        items: Vec<LootManifestItem>,
    }
    #[derive(serde::Deserialize)]
    struct LootManifestItem {
        glb: String,
        material_dir: String,
        target_extent_m: f32,
    }

    let loot_manifest_path =
        crate::runtime_paths::asset_path("assets/models/loot/loot_manifest.json");
    let Ok(raw) = std::fs::read_to_string(&loot_manifest_path) else {
        return;
    };
    let Ok(manifest) = serde_json::from_str::<LootManifest>(&raw) else {
        return;
    };
    if manifest.items.is_empty() {
        return;
    }

    for (i, anchor) in HIGH_VALUE_LOOT_ANCHORS.iter().enumerate() {
        let item = &manifest.items[i % manifest.items.len()];
        let glb = crate::runtime_paths::asset_path(&item.glb);
        let Some(cpu) = GpuMesh::load_gltf_cpu(&glb, item.target_extent_m) else {
            continue;
        };
        let mesh_id = renderer.add_mesh(GpuMesh::from_cpu(
            &renderer.ctx.device,
            "loot_anchor_prop",
            &cpu,
        ));
        let gpu_mat = PbrMaterial::from_dir_or_solid(
            &renderer.ctx.device,
            &renderer.ctx.queue,
            &renderer.mat_layout,
            Some(&crate::runtime_paths::asset_path(&item.material_dir)),
            Vec3::splat(0.6),
            0.55,
            0.1,
        );
        let material_id = renderer.add_material(gpu_mat);
        prop_visuals.push(PropMeshInstance {
            mesh_id,
            material_id,
            model: Mat4::from_translation(anchor.pos) * Mat4::from_rotation_y(i as f32 * 0.7),
            tint: Vec3::splat(1.0),
            snow_weight: 0.0,
        });
    }
}

/// Places one objective prop at every mission beat from [`MISSION_PROPS`].
///
/// The catalogue reuses the shipped `assets/models/loot` crate / case GLBs
/// because no bespoke mission geometry exists yet (cashier cage, data-core
/// terminal, harbour manifest board). Missing manifest rows or GLBs are logged
/// as a prop gap and skipped rather than faked with engine primitives.
fn add_mission_objective_props(renderer: &mut Renderer, prop_visuals: &mut Vec<PropMeshInstance>) {
    #[derive(serde::Deserialize)]
    struct LootManifest {
        items: Vec<LootManifestItem>,
    }
    #[derive(serde::Deserialize)]
    struct LootManifestItem {
        id: String,
        glb: String,
        material_dir: String,
        target_extent_m: f32,
    }

    let loot_manifest_path =
        crate::runtime_paths::asset_path("assets/models/loot/loot_manifest.json");
    let Ok(raw) = std::fs::read_to_string(&loot_manifest_path) else {
        eprintln!("[gta] WARN loot manifest missing - mission props skipped");
        return;
    };
    let Ok(manifest) = serde_json::from_str::<LootManifest>(&raw) else {
        eprintln!("[gta] WARN loot manifest unparsable - mission props skipped");
        return;
    };

    let mut placed = 0usize;
    let mut missing: Vec<&'static str> = Vec::new();
    for site in mission_props() {
        let Some(pos) = mission_prop_position(site) else {
            eprintln!(
                "[gta] WARN mission prop anchor {} is not in the catalogue",
                site.anchor_id
            );
            continue;
        };
        let Some(item) = manifest.items.iter().find(|item| item.id == site.item) else {
            if !missing.contains(&site.item) {
                missing.push(site.item);
            }
            continue;
        };
        let glb = crate::runtime_paths::asset_path(&item.glb);
        let Some(cpu) = GpuMesh::load_gltf_cpu(&glb, item.target_extent_m * site.scale) else {
            if !missing.contains(&site.item) {
                missing.push(site.item);
            }
            continue;
        };
        let mesh_id = renderer.add_mesh(GpuMesh::from_cpu(
            &renderer.ctx.device,
            "gta_objective_prop",
            &cpu,
        ));
        let gpu_mat = PbrMaterial::from_dir_or_solid(
            &renderer.ctx.device,
            &renderer.ctx.queue,
            &renderer.mat_layout,
            Some(&crate::runtime_paths::asset_path(&item.material_dir)),
            Vec3::splat(0.6),
            0.55,
            0.1,
        );
        let material_id = renderer.add_material(gpu_mat);
        prop_visuals.push(PropMeshInstance {
            mesh_id,
            material_id,
            model: Mat4::from_translation(pos) * Mat4::from_rotation_y(site.yaw),
            tint: Vec3::splat(1.0),
            snow_weight: 0.0,
        });
        placed += 1;
    }
    println!(
        "[gta] mission objective props {placed}/{} from loot GLBs (missing: {:?})",
        mission_props().len(),
        missing
    );
}
