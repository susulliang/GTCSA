//! Static decorative cyberpunk vehicles loaded from split standalone GLBs in
//! `assets/vehicles/cyber_*.glb` (embedded PBR BaseColor, Normal, ORM, and
//! emissive textures).
//!
//! Each GLB's ~100–150 sub-nodes are flattened into one mesh per material
//! (4 draw calls per vehicle instance instead of 100+) while preserving the
//! authored node transforms, normals, UVs, and embedded PBR textures.

use std::collections::HashMap;
use std::path::Path;

use engine_render::{DrawCmd, GpuMesh, PbrMaterial, Renderer, Vertex};
use glam::{Mat4, Vec2, Vec3};

use crate::city_chunks::geography_cq::{PLAZA_DECK_Y, PLAZA_PAVEMENT_LIFT_M, chunk_ground_y};

/// Which of the 4 cyber vehicle kit models or 3 street furniture GLBs to place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CyberVehicleKind {
    MicroEv,
    DeliveryTrike,
    Motorcycle,
    HoverBike,
    PedestrianSignal,
    StreetlightDouble,
    StreetlightSingle,
}

impl CyberVehicleKind {
    pub const ALL: [Self; 7] = [
        Self::MicroEv,
        Self::DeliveryTrike,
        Self::Motorcycle,
        Self::HoverBike,
        Self::PedestrianSignal,
        Self::StreetlightDouble,
        Self::StreetlightSingle,
    ];

    pub const fn index(self) -> usize {
        match self {
            Self::MicroEv => 0,
            Self::DeliveryTrike => 1,
            Self::Motorcycle => 2,
            Self::HoverBike => 3,
            Self::PedestrianSignal => 4,
            Self::StreetlightDouble => 5,
            Self::StreetlightSingle => 6,
        }
    }

    pub const fn filename(self) -> &'static str {
        match self {
            Self::MicroEv => "assets/vehicles/cyber_micro_ev.glb",
            Self::DeliveryTrike => "assets/vehicles/cyber_delivery_trike.glb",
            Self::Motorcycle => "assets/vehicles/cyber_motorcycle.glb",
            Self::HoverBike => "assets/vehicles/cyber_hover_bike.glb",
            Self::PedestrianSignal => "assets/props/street_furniture/pedestrian_signal.glb",
            Self::StreetlightDouble => "assets/props/street_furniture/streetlight_double.glb",
            Self::StreetlightSingle => "assets/props/street_furniture/streetlight_single.glb",
        }
    }
}

/// One placed decorative vehicle in world space.
#[derive(Clone, Copy, Debug)]
pub struct CyberVehiclePlacement {
    pub kind: CyberVehicleKind,
    pub pos: Vec3,
    pub yaw: f32,
    pub scale: f32,
}

/// Curated curb-parked vehicles along Minquan Rd and Zourong Rd, clear of the
/// Monument plaza ring, Apple Store, GuoTai Mall entrance, and tree rows.
pub fn cbd_placements() -> Vec<CyberVehiclePlacement> {
    let mq_nw = (Vec2::new(325.9, 682.8), Vec2::new(242.0, 638.0));
    let mq_se = (Vec2::new(380.8, 710.2), Vec2::new(456.0, 756.0));
    let zr_ne = (Vec2::new(371.0, 671.7), Vec2::new(412.0, 614.0));
    let zr_sw = (Vec2::new(337.3, 721.2), Vec2::new(282.0, 811.0));

    let curb_point = |arm: (Vec2, Vec2), t: f32, side: f32, off: f32| -> (Vec3, f32) {
        let d = (arm.1 - arm.0).normalize_or_zero();
        let n = Vec2::new(-d.y, d.x);
        let p = arm.0 + d * t + n * (off * side);
        let y = chunk_ground_y(p.x, p.y).unwrap_or(PLAZA_DECK_Y) + PLAZA_PAVEMENT_LIFT_M;
        let yaw = d.x.atan2(d.y);
        (Vec3::new(p.x, y, p.y), yaw)
    };

    let mut out = Vec::with_capacity(20);

    // Pedestrian crossing signals framing the 4 street entries into the Monument plaza
    for arm in [mq_nw, mq_se, zr_ne, zr_sw] {
        for side in [-1.0f32, 1.0] {
            let (p, yaw) = curb_point(arm, 5.5, side, 7.6);
            out.push(CyberVehiclePlacement {
                kind: CyberVehicleKind::PedestrianSignal,
                pos: p,
                yaw: yaw + side * std::f32::consts::FRAC_PI_2,
                scale: 1.0,
            });
        }
    }

    // Single-arm sidewalk streetlights near the level plaza aprons
    for arm in [mq_nw, mq_se, zr_ne, zr_sw] {
        for side in [-1.0f32, 1.0] {
            let (p, yaw) = curb_point(arm, 15.0, side, 8.2);
            out.push(CyberVehiclePlacement {
                kind: CyberVehicleKind::StreetlightSingle,
                pos: p,
                yaw: yaw
                    + if side > 0.0 {
                        std::f32::consts::FRAC_PI_2
                    } else {
                        -std::f32::consts::FRAC_PI_2
                    },
                scale: 1.0,
            });
        }
    }

    // Tall double-arm boulevard streetlights further down each avenue
    for arm in [mq_nw, mq_se, zr_ne, zr_sw] {
        let (p, yaw) = curb_point(arm, 28.0, 1.0, 8.8);
        out.push(CyberVehiclePlacement {
            kind: CyberVehicleKind::StreetlightDouble,
            pos: p,
            yaw,
            scale: 1.0,
        });
    }

    out
}

pub(crate) struct MergedBatch {
    pub(crate) mesh_id: usize,
    pub(crate) material_id: usize,
    pub(crate) tint: Vec3,
    /// Clearcoat opt-in (`-0.5 * weight`) for the baked body paint, else 0.0.
    pub(crate) snow_weight: f32,
    pub(crate) emissive_lamp: bool,
}

pub(crate) struct UploadedModel {
    pub(crate) batches: Vec<MergedBatch>,
    pub(crate) min_y: f32,
}

/// Smooth 0..1 dimmer factor that switches streetlights on at dusk (16:30–18:00),
/// keeps them lit overnight (18:00–05:30), and fades them off at dawn (05:30–07:00).
pub fn street_lamp_night_factor(time_of_day: f32) -> f32 {
    let h = time_of_day.rem_euclid(24.0);
    if h >= 18.0 || h <= 5.5 {
        1.0
    } else if h > 16.5 {
        ((h - 16.5) / 1.5).clamp(0.0, 1.0)
    } else if h < 7.0 {
        ((7.0 - h) / 1.5).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Holds the 4 uploaded standalone cyber vehicle models, 3 street furniture
/// models, and their CBD placements.
pub struct CyberVehicleFleet {
    models: [Option<UploadedModel>; 7],
    placements: Vec<CyberVehiclePlacement>,
}

impl CyberVehicleFleet {
    pub fn load(renderer: &mut Renderer) -> Self {
        let mut models: [Option<UploadedModel>; 7] = [None, None, None, None, None, None, None];
        for kind in CyberVehicleKind::ALL {
            let path = crate::runtime_paths::asset_path(kind.filename());
            match load_and_upload_model(renderer, &path, kind.filename()) {
                Some(model) => {
                    println!(
                        "[gta] cbd prop {} <- {} ({} batched draws, min_y={:.3})",
                        kind.filename(),
                        path.display(),
                        model.batches.len(),
                        model.min_y
                    );
                    models[kind.index()] = Some(model);
                }
                None => println!("[gta] WARN missing or failed cbd prop {}", path.display()),
            }
        }
        let mut placements = cbd_placements();
        if let Some(doc) = crate::city_chunks::cq_street_document() {
            let solved = crate::city_chunks::cq_road_solver::solve_road_props(doc);
            let mut sigs = 0usize;
            let mut lights = 0usize;
            for prop in solved {
                let kind = match prop.kind {
                    crate::city_chunks::cq_road_solver::RoadPropKind::TrafficSignal => {
                        sigs += 1;
                        CyberVehicleKind::PedestrianSignal
                    }
                    crate::city_chunks::cq_road_solver::RoadPropKind::StreetlightDouble => {
                        lights += 1;
                        CyberVehicleKind::StreetlightDouble
                    }
                    crate::city_chunks::cq_road_solver::RoadPropKind::StreetlightSingle => {
                        lights += 1;
                        CyberVehicleKind::StreetlightSingle
                    }
                };
                placements.push(CyberVehiclePlacement {
                    kind,
                    pos: prop.pos,
                    yaw: prop.yaw,
                    scale: 1.0,
                });
            }
            println!(
                "[cq-road-solver] walled-city street props placed: signals={sigs} streetlights={lights} total={}",
                placements.len()
            );
        }
        Self { models, placements }
    }

    pub fn append_draws(&self, cam_pos: Vec3, night_factor: f32, out: &mut Vec<DrawCmd>) {
        let nf = night_factor.clamp(0.0, 1.0);
        for p in &self.placements {
            if p.pos.distance_squared(cam_pos) > 155.0 * 155.0 {
                continue;
            }
            let Some(model) = self.models[p.kind.index()].as_ref() else {
                continue;
            };
            let is_lamp = matches!(
                p.kind,
                CyberVehicleKind::StreetlightSingle | CyberVehicleKind::StreetlightDouble
            );
            let is_signal = p.kind == CyberVehicleKind::PedestrianSignal;
            let ground_shift = -model.min_y * p.scale;
            let base = Mat4::from_translation(Vec3::new(p.pos.x, p.pos.y + ground_shift, p.pos.z))
                * Mat4::from_rotation_y(p.yaw)
                * Mat4::from_scale(Vec3::splat(p.scale));
            // Note: the floating contact-shadow decal quad previously drawn at
            // `p.pos.y + 0.022` (oversized 2.25x/2.12x) is intentionally omitted
            // because it z-fought with the lifted pavement and caught CSM stripes;
            // all cyber vehicles cast real shadows via `cast_shadow: true`.
            for batch in &model.batches {
                // Boost streetlight LED heads dynamically at dusk/night and push
                // pedestrian signal red/green/amber lenses well above pbr.wgsl's
                // 1.4 emissive threshold so crossings visibly glow.
                let tint = if is_lamp && batch.emissive_lamp {
                    if nf > 0.01 {
                        (batch.tint * (0.35 + 2.8 * nf)).clamp(Vec3::ZERO, Vec3::splat(8.0))
                    } else {
                        batch.tint * 0.25
                    }
                } else if is_signal && batch.emissive_lamp {
                    (batch.tint * (2.6 + 2.8 * nf)).clamp(Vec3::ZERO, Vec3::splat(7.0))
                } else {
                    batch.tint
                };
                let cast_shadow =
                    !batch.emissive_lamp && p.pos.distance_squared(cam_pos) <= 75.0 * 75.0;
                out.push(DrawCmd {
                    model: base,
                    mesh_id: batch.mesh_id,
                    material_id: batch.material_id,
                    tint,
                    snow_weight: batch.snow_weight,
                    cast_shadow,
                });
            }
        }
    }

    /// Emits warm sodium/LED street-lamp pools for the nearest streetlights
    /// around `cam_pos`, scaled by [`street_lamp_night_factor`]. Capped to the
    /// nearest 28 lamps so the 1 km road network stays well inside the frame budget.
    pub fn append_lights(
        &self,
        cam_pos: Vec3,
        night_factor: f32,
        out: &mut Vec<engine_render::LocalLightGpu>,
    ) {
        let nf = night_factor.clamp(0.0, 1.0);
        if nf <= 0.01 {
            return;
        }
        const MAX_DIST_SQ: f32 = 130.0 * 130.0;
        const MAX_LAMPS: usize = 28;
        let mut nearby: Vec<(f32, &CyberVehiclePlacement)> = Vec::new();
        for p in &self.placements {
            if !matches!(
                p.kind,
                CyberVehicleKind::StreetlightSingle | CyberVehicleKind::StreetlightDouble
            ) {
                continue;
            }
            let d2 = p.pos.distance_squared(cam_pos);
            if d2 <= MAX_DIST_SQ {
                nearby.push((d2, p));
            }
        }
        nearby.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut emitted = 0usize;
        for (_, p) in nearby {
            if emitted >= MAX_LAMPS {
                break;
            }
            let rot = glam::Quat::from_rotation_y(p.yaw);
            match p.kind {
                CyberVehicleKind::StreetlightSingle => {
                    let head = p.pos + rot * (Vec3::new(0.0, 4.45, 0.95) * p.scale);
                    out.push(engine_render::LocalLightGpu {
                        pos_radius: [head.x, head.y, head.z, 26.0],
                        color_int: [1.0, 0.82, 0.56, 6.2 * nf],
                    });
                    emitted += 1;
                }
                CyberVehicleKind::StreetlightDouble => {
                    for z_off in [-1.70f32, 1.70] {
                        if emitted >= MAX_LAMPS {
                            break;
                        }
                        let head = p.pos + rot * (Vec3::new(0.0, 7.85, z_off) * p.scale);
                        out.push(engine_render::LocalLightGpu {
                            pos_radius: [head.x, head.y, head.z, 32.0],
                            color_int: [1.0, 0.80, 0.54, 7.5 * nf],
                        });
                        emitted += 1;
                    }
                }
                _ => {}
            }
        }
        // Subtle red/green pedestrian crossing glow from the nearest 8 signals.
        const MAX_SIG_DIST_SQ: f32 = 65.0 * 65.0;
        const MAX_SIGNALS: usize = 8;
        let mut nearby_sigs: Vec<(f32, &CyberVehiclePlacement)> = Vec::new();
        for p in &self.placements {
            if p.kind != CyberVehicleKind::PedestrianSignal {
                continue;
            }
            let d2 = p.pos.distance_squared(cam_pos);
            if d2 <= MAX_SIG_DIST_SQ {
                nearby_sigs.push((d2, p));
            }
        }
        nearby_sigs.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (idx, (_, p)) in nearby_sigs.into_iter().take(MAX_SIGNALS).enumerate() {
            let head = p.pos + Vec3::Y * (3.15 * p.scale);
            // Alternate red stop and teal-green walk hues per signal pole.
            let walk_green =
                ((p.pos.x.round() as i32 + p.pos.z.round() as i32 + idx as i32) & 1) == 0;
            let col = if walk_green {
                [0.12, 1.0, 0.72, 2.2 * nf]
            } else {
                [1.0, 0.18, 0.12, 2.2 * nf]
            };
            out.push(engine_render::LocalLightGpu {
                pos_radius: [head.x, head.y, head.z, 9.0],
                color_int: col,
            });
        }
    }
}

struct CpuBatch {
    verts: Vec<Vertex>,
    indices: Vec<u32>,
}

fn collect_node(
    node: &gltf::Node,
    parent: Mat4,
    buffers: &[gltf::buffer::Data],
    by_mat: &mut HashMap<usize, CpuBatch>,
    min_y: &mut f32,
) {
    let local = Mat4::from_cols_array_2d(&node.transform().matrix());
    let world = parent * local;
    let normal_mat = world.inverse().transpose();
    if let Some(mesh) = node.mesh() {
        for prim in mesh.primitives() {
            if prim.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let mat_idx = prim.material().index().unwrap_or(0);
            let reader = prim.reader(|b| Some(&buffers[b.index()]));
            let Some(positions) = reader.read_positions() else {
                continue;
            };
            let positions: Vec<[f32; 3]> = positions.collect();
            let normals: Vec<[f32; 3]> = reader
                .read_normals()
                .map(|n| n.collect())
                .unwrap_or_else(|| vec![[0.0, 1.0, 0.0]; positions.len()]);
            let uvs: Vec<[f32; 2]> = reader
                .read_tex_coords(0)
                .map(|tc| tc.into_f32().collect())
                .unwrap_or_else(|| vec![[0.0, 0.0]; positions.len()]);
            let indices: Vec<u32> = reader
                .read_indices()
                .map(|idx| idx.into_u32().collect())
                .unwrap_or_else(|| (0..positions.len() as u32).collect());

            let batch = by_mat.entry(mat_idx).or_insert_with(|| CpuBatch {
                verts: Vec::new(),
                indices: Vec::new(),
            });
            let base_v = batch.verts.len() as u32;
            for (i, pos) in positions.iter().enumerate() {
                let wp = world.transform_point3(Vec3::from(*pos));
                *min_y = min_y.min(wp.y);
                let wn = normal_mat
                    .transform_vector3(Vec3::from(normals[i]))
                    .normalize_or_zero();
                batch.verts.push(Vertex {
                    pos: wp.into(),
                    normal: if wn.length_squared() > 0.0 {
                        wn.into()
                    } else {
                        [0.0, 1.0, 0.0]
                    },
                    uv: uvs[i],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                });
            }
            for idx in indices {
                batch.indices.push(base_v + idx);
            }
        }
    }
    for child in node.children() {
        collect_node(&child, world, buffers, by_mat, min_y);
    }
}

fn decode_image_rgba(data: &gltf::image::Data) -> (u32, u32, Vec<u8>) {
    let rgba = match data.format {
        gltf::image::Format::R8G8B8A8 => data.pixels.clone(),
        gltf::image::Format::R8G8B8 => {
            let mut out = Vec::with_capacity((data.width * data.height * 4) as usize);
            for chunk in data.pixels.chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        gltf::image::Format::R8G8 => {
            let mut out = Vec::with_capacity((data.width * data.height * 4) as usize);
            for chunk in data.pixels.chunks_exact(2) {
                out.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            out
        }
        gltf::image::Format::R8 => {
            let mut out = Vec::with_capacity((data.width * data.height * 4) as usize);
            for &g in &data.pixels {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        _ => {
            let mut out = Vec::with_capacity((data.width * data.height * 4) as usize);
            for _ in 0..(data.width * data.height) {
                out.extend_from_slice(&[200, 200, 200, 255]);
            }
            out
        }
    };
    (data.width, data.height, rgba)
}

pub(crate) fn load_and_upload_model(
    renderer: &mut Renderer,
    path: &Path,
    label: &str,
) -> Option<UploadedModel> {
    let (doc, buffers, images) = gltf::import(path).ok()?;
    let scene = doc.default_scene().or_else(|| doc.scenes().next())?;
    let mut by_mat: HashMap<usize, CpuBatch> = HashMap::new();
    let mut min_y = f32::MAX;
    for root in scene.nodes() {
        collect_node(&root, Mat4::IDENTITY, &buffers, &mut by_mat, &mut min_y);
    }
    if by_mat.is_empty() {
        return None;
    }
    if !min_y.is_finite() {
        min_y = 0.0;
    }

    let mut mat_keys: Vec<usize> = by_mat.keys().copied().collect();
    mat_keys.sort_unstable();

    // Only decode embedded images referenced by non-glass materials so unused
    // or glass-only GLB textures never consume RAM during startup.
    let mut decoded_images: HashMap<usize, (u32, u32, Vec<u8>)> = HashMap::new();
    for &mat_idx in &mat_keys {
        let Some(m) = doc.materials().nth(mat_idx) else {
            continue;
        };
        let lower = m.name().unwrap_or("mat").to_ascii_lowercase();
        let is_glass =
            lower.contains("glass") || m.alpha_mode() == gltf::material::AlphaMode::Blend;
        if is_glass {
            continue;
        }
        let pbr = m.pbr_metallic_roughness();
        for img_idx in [
            pbr.base_color_texture()
                .map(|t| t.texture().source().index()),
            m.normal_texture().map(|t| t.texture().source().index()),
            pbr.metallic_roughness_texture()
                .map(|t| t.texture().source().index()),
        ]
        .into_iter()
        .flatten()
        {
            if !decoded_images.contains_key(&img_idx) {
                if let Some(img) = images.get(img_idx) {
                    decoded_images.insert(img_idx, decode_image_rgba(img));
                }
            }
        }
    }

    let mut batches = Vec::with_capacity(mat_keys.len());
    for mat_idx in mat_keys {
        let Some(cpu) = by_mat.remove(&mat_idx) else {
            continue;
        };
        if cpu.indices.is_empty() {
            continue;
        }
        let gltf_mat = doc.materials().nth(mat_idx);
        let (mat_name, albedo_idx, normal_idx, orm_idx, base_col, rough, metal, emissive, is_glass) =
            if let Some(m) = gltf_mat {
                let pbr = m.pbr_metallic_roughness();
                let name = m.name().unwrap_or("mat").to_string();
                let lower = name.to_ascii_lowercase();
                let bc = pbr.base_color_factor();
                let em = Vec3::from(m.emissive_factor()) * m.emissive_strength().unwrap_or(1.0);
                let glass =
                    lower.contains("glass") || m.alpha_mode() == gltf::material::AlphaMode::Blend;
                (
                    name,
                    pbr.base_color_texture()
                        .map(|t| t.texture().source().index()),
                    m.normal_texture().map(|t| t.texture().source().index()),
                    pbr.metallic_roughness_texture()
                        .map(|t| t.texture().source().index()),
                    Vec3::new(bc[0], bc[1], bc[2]),
                    pbr.roughness_factor(),
                    pbr.metallic_factor(),
                    em,
                    glass,
                )
            } else {
                (
                    "default".to_string(),
                    None,
                    None,
                    None,
                    Vec3::splat(0.6),
                    0.5,
                    0.2,
                    Vec3::ZERO,
                    false,
                )
            };

        let mesh_id = renderer.add_mesh(GpuMesh::from_raw(
            &renderer.ctx.device,
            &format!("{label}_{mat_name}"),
            &cpu.verts,
            &cpu.indices,
        ));
        renderer.meshes[mesh_id].double_sided = true;

        let albedo = albedo_idx
            .and_then(|i| decoded_images.get(&i))
            .map(|(w, h, d)| (*w, *h, d.as_slice()));
        let normal = normal_idx
            .and_then(|i| decoded_images.get(&i))
            .map(|(w, h, d)| (*w, *h, d.as_slice()));
        let orm = orm_idx
            .and_then(|i| decoded_images.get(&i))
            .map(|(w, h, d)| (*w, *h, d.as_slice()));

        let lower_name = mat_name.to_ascii_lowercase();
        let is_ped_signal = label.contains("pedestrian_signal");
        let is_emissive_named = lower_name.contains("emissive") || lower_name.contains("-led");
        // For pedestrian signals, only actual `*-Emissive` lens materials may glow;
        // the metallic pole body (`mat 0`) stays muted matte metal.
        let emissive_lamp = if is_ped_signal {
            is_emissive_named && emissive.max_element() > 0.05 && !is_glass
        } else {
            emissive.max_element() > 0.05 && !is_glass
        };
        let is_signal_body = is_ped_signal && !emissive_lamp && !is_glass;
        let mat_rough = if is_signal_body {
            rough.max(0.62)
        } else {
            rough.clamp(0.06, 1.0)
        };
        let mat_metal = if is_signal_body {
            metal.min(0.35)
        } else {
            metal.clamp(0.0, 1.0)
        };

        let mut gpu_mat = if is_glass {
            // Dark tinted, smooth metallic glazing: reflects the sky/skyline.
            PbrMaterial::from_rgba_images(
                &renderer.ctx.device,
                &renderer.ctx.queue,
                &renderer.mat_layout,
                None,
                None,
                None,
                Vec3::new(0.035, 0.070, 0.088),
                0.045,
                0.78,
            )
        } else {
            PbrMaterial::from_rgba_images(
                &renderer.ctx.device,
                &renderer.ctx.queue,
                &renderer.mat_layout,
                albedo,
                normal,
                orm,
                base_col,
                mat_rough,
                mat_metal,
            )
        };
        if is_glass {
            gpu_mat.alpha_blend = true;
        }
        let material_id = renderer.add_material(gpu_mat);

        // Calibrated HDR lift on emissive strips / instrument displays so they
        // glow crisply at sunset without blowing out under the bloom knee.
        let tint = if emissive_lamp {
            emissive.clamp(Vec3::ZERO, Vec3::splat(2.8))
        } else if is_signal_body {
            Vec3::splat(0.32)
        } else {
            Vec3::ONE
        };
        // Baked body paint opts into the clearcoat lobe; glass/emissive/signal poles stay out.
        let snow_weight = if is_glass || emissive_lamp || is_signal_body {
            0.0
        } else {
            -0.35
        };

        batches.push(MergedBatch {
            mesh_id,
            material_id,
            tint,
            snow_weight,
            emissive_lamp,
        });
    }

    Some(UploadedModel { batches, min_y })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cyber_vehicle_glbs_parse_and_ground() {
        for kind in CyberVehicleKind::ALL {
            let path = crate::runtime_paths::asset_path(kind.filename());
            assert!(path.is_file(), "missing {}", path.display());
            let (doc, buffers, images) = gltf::import(&path).expect("import glb");
            let scene = doc.default_scene().or_else(|| doc.scenes().next()).unwrap();
            let mut by_mat = HashMap::new();
            let mut min_y = f32::MAX;
            for root in scene.nodes() {
                collect_node(&root, Mat4::IDENTITY, &buffers, &mut by_mat, &mut min_y);
            }
            assert!(!by_mat.is_empty(), "{} has no geometry", kind.filename());
            assert!(
                images.len() >= 2,
                "{} should embed PBR images",
                kind.filename()
            );
            assert!(
                min_y.abs() < 0.05,
                "{} min_y={min_y} not grounded",
                kind.filename()
            );
        }
        assert_eq!(cbd_placements().len(), 20);
    }

    #[test]
    fn street_lamp_night_factor_ramps_smoothly() {
        assert_eq!(street_lamp_night_factor(12.0), 0.0);
        assert_eq!(street_lamp_night_factor(16.5), 0.0);
        assert!((street_lamp_night_factor(17.25) - 0.5).abs() < 1e-4);
        assert_eq!(street_lamp_night_factor(18.0), 1.0);
        assert_eq!(street_lamp_night_factor(22.0), 1.0);
        assert_eq!(street_lamp_night_factor(2.0), 1.0);
        assert_eq!(street_lamp_night_factor(5.5), 1.0);
        assert!((street_lamp_night_factor(6.25) - 0.5).abs() < 1e-4);
        assert_eq!(street_lamp_night_factor(7.0), 0.0);
    }
}
