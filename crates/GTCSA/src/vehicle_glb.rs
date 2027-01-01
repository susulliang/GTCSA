//! Node-aware GLB loader for the v0.2.2 police vehicles.
//!
//! [`GpuMesh::load_gltf_cpu`] flattens every scene in a document, which throws
//! away exactly what a vehicle needs: the `wheel_fl|fr|ml|mr|rl|rr` steer pivots
//! with their `*_spin` children, the LOD0/LOD1 scene split and the collision
//! proxy in scene 2. This module keeps the node tree instead:
//!
//! * scene 0 → LOD0 body / lightbar / wheel geometry,
//! * scene 1 → LOD1 geometry (same node names, `lod1_` prefixed),
//! * scene 2 → one collision box that the host turns into a static physics
//!   collider so a stopped police vehicle works as cover.
//!
//! The parse is pure CPU ([`VehicleGraph::parse`]) so `cargo test` can assert the
//! node contract of both committed GLBs without a GPU. [`VehicleRenderSet`] adds
//! the renderer upload and per-frame pose (steer / spin / light bar blink).

use std::collections::HashMap;
use std::path::Path;

use engine_render::{DrawCmd, GpuMesh, LocalLightGpu, PbrMaterial, Renderer, Vertex};
use glam::{Mat4, Vec3};

/// Which corner of the chassis a wheel rig drives. 4-wheel rigs use the front
/// and rear pairs; the 6x6 Caiman adds the `ml`/`mr` middle axle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelCorner {
    FrontLeft,
    FrontRight,
    MidLeft,
    MidRight,
    RearLeft,
    RearRight,
}

impl WheelCorner {
    pub const ALL: [Self; 6] = [
        Self::FrontLeft,
        Self::FrontRight,
        Self::MidLeft,
        Self::MidRight,
        Self::RearLeft,
        Self::RearRight,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::FrontLeft => "wheel_fl",
            Self::FrontRight => "wheel_fr",
            Self::MidLeft => "wheel_ml",
            Self::MidRight => "wheel_mr",
            Self::RearLeft => "wheel_rl",
            Self::RearRight => "wheel_rr",
        }
    }

    /// Resolves `wheel_fl|fr|ml|mr|rl|rr` (and the `lod1_` / `_spin` variants) to
    /// a corner. A 4-wheel GLB simply never uses the middle axle.
    pub fn from_node_name(name: &str) -> Option<Self> {
        let bare = name.strip_prefix("lod1_").unwrap_or(name);
        let bare = bare.strip_suffix("_spin").unwrap_or(bare);
        Self::ALL.into_iter().find(|corner| corner.name() == bare)
    }

    /// Only the front axle steers, on both the 4- and 6-wheel rigs.
    pub const fn steers(self) -> bool {
        matches!(self, Self::FrontLeft | Self::FrontRight)
    }

    /// Index into the per-corner wheel arrays (`0..6`, matching [`Self::ALL`]).
    pub const fn index(self) -> usize {
        match self {
            Self::FrontLeft => 0,
            Self::FrontRight => 1,
            Self::MidLeft => 2,
            Self::MidRight => 3,
            Self::RearLeft => 4,
            Self::RearRight => 5,
        }
    }
}

/// Emissive slots the vehicles author on their lamp materials.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightKind {
    Headlight,
    Taillight,
    BeaconRed,
    BeaconBlue,
    Aux,
}

impl LightKind {
    fn from_material(name: &str) -> Option<Self> {
        let name = name.to_ascii_lowercase();
        if name.contains("lightbar_red") || name.contains("beacon_red") {
            Some(Self::BeaconRed)
        } else if name.contains("lightbar_blue") || name.contains("beacon_blue") {
            Some(Self::BeaconBlue)
        } else if name.contains("headlight") {
            Some(Self::Headlight)
        } else if name.contains("taillight") || name.contains("brakelight") {
            Some(Self::Taillight)
        } else if name.starts_with("light_") || name.contains("_aux") {
            Some(Self::Aux)
        } else {
            None
        }
    }

    /// The Caiman authors one shared `caiman_lamp_emissive` material for all
    /// seven lamp nodes, so the slot is identified by node name first and falls
    /// back to the material name used by the police car / Bearcat.
    fn from_node_or_material(node: &str, material: &str) -> Option<Self> {
        let node = node.to_ascii_lowercase();
        if node.contains("lightbar") || node.contains("lamp") || node.contains("beacon") {
            if node.contains("head") {
                return Some(Self::Headlight);
            }
            if node.contains("tail") || node.contains("brake") {
                return Some(Self::Taillight);
            }
            if node.contains("left") || node.contains("red") {
                return Some(Self::BeaconRed);
            }
            if node.contains("right") || node.contains("blue") {
                return Some(Self::BeaconBlue);
            }
            if node.contains("center") || node.contains("centre") {
                return Some(Self::Aux);
            }
        }
        Self::from_material(material)
    }

    /// Lamp colour used for the emitted local light. The light bar alternates
    /// red/blue regardless of the shared white emissive material.
    pub const fn color(self) -> Vec3 {
        match self {
            Self::Headlight => Vec3::new(1.0, 0.94, 0.82),
            Self::Taillight => Vec3::new(1.0, 0.10, 0.06),
            Self::BeaconRed => Vec3::new(1.0, 0.10, 0.06),
            Self::BeaconBlue => Vec3::new(0.10, 0.28, 1.0),
            Self::Aux => Vec3::new(1.0, 0.95, 0.88),
        }
    }
}

/// One emissive slot in vehicle model space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VehicleLightSlot {
    pub kind: LightKind,
    pub local: Vec3,
    pub color: Vec3,
}

/// Steer pivot + tyre radius for one wheel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WheelRig {
    pub corner: WheelCorner,
    /// Hub translation in vehicle model space (metres, y = 0 at the tyre patch).
    pub hub: Vec3,
    /// Tyre radius derived from the wheel mesh bounds.
    pub radius: f32,
}

/// How a part reacts to the per-frame pose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartPhase {
    /// Static bodywork: only the vehicle transform applies.
    Body,
    /// Steer pivot geometry (rotate +Y by the steer angle).
    Steer,
    /// Tyre geometry: rotate +Y by steer (front) then +X by the spin angle.
    Spin,
    /// Hinged front driver door (rotates outward around its local Y hinge).
    DoorDriver { swing_pos: bool },
}

/// One glTF primitive, already in vehicle model space.
#[derive(Clone, Debug)]
pub struct VehiclePart {
    pub lod: u8,
    pub node: String,
    pub phase: PartPhase,
    pub wheel: Option<WheelCorner>,
    /// Model-space transform of the geometry node before steer/spin.
    pub rest: Mat4,
    /// `(mesh, primitive)` source key so shared tyre meshes upload once.
    pub mesh_key: (usize, usize),
    pub material: usize,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

impl VehiclePart {
    /// Converts to the renderer's interleaved vertex layout.
    pub fn cpu_mesh(&self) -> engine_render::CpuMesh {
        let verts = self
            .positions
            .iter()
            .enumerate()
            .map(|(i, pos)| Vertex {
                pos: *pos,
                normal: self.normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]),
                uv: self.uvs.get(i).copied().unwrap_or([0.0, 0.0]),
                tangent: [1.0, 0.0, 0.0, 1.0],
            })
            .collect();
        engine_render::CpuMesh {
            verts,
            indices: self.indices.clone(),
        }
    }
}

/// Decoded RGBA8 embedded texture stored on a [`VehicleMaterial`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmbeddedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

fn decode_gltf_image(data: &gltf::image::Data) -> EmbeddedImage {
    let rgba = match data.format {
        gltf::image::Format::R8G8B8A8 => data.pixels.clone(),
        gltf::image::Format::R8G8B8 => {
            let mut out = Vec::with_capacity((data.width * data.height * 4) as usize);
            for c in data.pixels.chunks_exact(3) {
                out.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
            out
        }
        gltf::image::Format::R8G8 => {
            let mut out = Vec::with_capacity((data.width * data.height * 4) as usize);
            for c in data.pixels.chunks_exact(2) {
                out.extend_from_slice(&[c[0], c[0], c[0], c[1]]);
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
        _ => vec![200u8; (data.width * data.height * 4) as usize],
    };
    EmbeddedImage {
        width: data.width,
        height: data.height,
        rgba,
    }
}

/// glTF material parameters kept for the renderer upload.
#[derive(Clone, Debug, PartialEq)]
pub struct VehicleMaterial {
    pub name: String,
    pub base_color: Vec3,
    pub roughness: f32,
    pub metallic: f32,
    pub emissive: Vec3,
    pub emissive_strength: f32,
    pub albedo_tex: Option<EmbeddedImage>,
    pub normal_tex: Option<EmbeddedImage>,
    pub orm_tex: Option<EmbeddedImage>,
    pub alpha_blend: bool,
}

impl VehicleMaterial {
    /// HDR tint for the draw command. Lamp slots render far brighter than paint
    /// so the light bar reads as a light source through the bloom pass.
    pub fn tint(&self) -> Vec3 {
        if self.emissive.max_element() > 0.05 {
            (self.emissive * self.emissive_strength).clamp(Vec3::ZERO, Vec3::splat(12.0))
        } else {
            Vec3::ONE
        }
    }
}

/// CPU-side vehicle model: everything `cargo test` can check without a GPU.
#[derive(Clone, Debug, Default)]
pub struct VehicleGraph {
    pub parts: Vec<VehiclePart>,
    pub materials: Vec<VehicleMaterial>,
    pub wheels: Vec<WheelRig>,
    pub lights: Vec<VehicleLightSlot>,
    pub collision_min: Vec3,
    pub collision_max: Vec3,
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
}

impl VehicleGraph {
    /// Parses a GLB keeping the node tree, the wheel pivots, both LOD scenes and
    /// the collision proxy.
    pub fn parse(path: &Path) -> Option<Self> {
        let gltf = gltf::Gltf::open(path).ok()?;
        let base = path.parent();
        let buffers = gltf::import_buffers(&gltf.document, base, gltf.blob).ok()?;
        let doc = &gltf.document;
        let embedded_images: Vec<EmbeddedImage> = if doc.images().next().is_some() {
            gltf::import_images(doc, base, &buffers)
                .map(|imgs| imgs.iter().map(decode_gltf_image).collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        let materials: Vec<VehicleMaterial> = doc
            .materials()
            .map(|mat| {
                let pbr = mat.pbr_metallic_roughness();
                let base_color = pbr.base_color_factor();
                let name = mat.name().unwrap_or("material").to_string();
                let emissive = Vec3::from(mat.emissive_factor());
                // Lamp materials without an explicit strength still need to
                // bloom above the paint (the Caiman shares one emissive atlas).
                let lampish = name.to_ascii_lowercase().contains("lamp")
                    || name.to_ascii_lowercase().contains("light")
                    || name.to_ascii_lowercase().contains("emissive");
                let fallback_strength = if lampish && emissive.max_element() > 0.0 {
                    2.5
                } else {
                    1.0
                };
                let albedo_tex = pbr
                    .base_color_texture()
                    .and_then(|t| embedded_images.get(t.texture().source().index()).cloned());
                let normal_tex = mat
                    .normal_texture()
                    .and_then(|t| embedded_images.get(t.texture().source().index()).cloned());
                let orm_tex = pbr
                    .metallic_roughness_texture()
                    .and_then(|t| embedded_images.get(t.texture().source().index()).cloned());
                let alpha_blend = mat.alpha_mode() == gltf::material::AlphaMode::Blend;
                VehicleMaterial {
                    name,
                    base_color: Vec3::new(base_color[0], base_color[1], base_color[2]),
                    roughness: pbr.roughness_factor(),
                    metallic: pbr.metallic_factor(),
                    emissive,
                    emissive_strength: mat.emissive_strength().unwrap_or(fallback_strength),
                    albedo_tex,
                    normal_tex,
                    orm_tex,
                    alpha_blend,
                }
            })
            .collect();

        let scenes: Vec<gltf::Scene> = doc.scenes().collect();
        if scenes.is_empty() {
            return None;
        }
        let mut graph = VehicleGraph {
            materials,
            collision_min: Vec3::splat(f32::MAX),
            collision_max: Vec3::splat(f32::MIN),
            bounds_min: Vec3::splat(f32::MAX),
            bounds_max: Vec3::splat(f32::MIN),
            ..Default::default()
        };
        let mut sides = [Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)];
        for lod in 0..2u8 {
            let Some(scene) = scenes.get(lod as usize) else {
                continue;
            };
            for root in scene.nodes() {
                let mut side = [sides[0], sides[1]];
                graph.collect_node(&root, Mat4::IDENTITY, lod, None, &buffers, &mut side);
                sides = side;
            }
        }
        graph.bounds_min = sides[0];
        graph.bounds_max = sides[1];

        // Collision proxy: scene 2 is an axis-aligned box. Fall back to the LOD0
        // bounds so a document without a proxy still yields usable cover.
        if let Some(scene) = scenes.get(2) {
            let mut min = Vec3::splat(f32::MAX);
            let mut max = Vec3::splat(f32::MIN);
            for root in scene.nodes() {
                collect_bounds(&root, Mat4::IDENTITY, &buffers, &mut min, &mut max);
            }
            if max.x > min.x {
                graph.collision_min = min;
                graph.collision_max = max;
            }
        }
        if graph.collision_max.x <= graph.collision_min.x {
            graph.collision_min = graph.bounds_min;
            graph.collision_max = graph.bounds_max;
        }
        // The Caiman bakes all seven lenses into one merged `lamps` primitive, so
        // no node or material carries the slot identity. Derive the slots from
        // the body bounds in that case; documents with authored per-lamp nodes or
        // lamp materials keep theirs.
        if graph.lights.is_empty() {
            graph.synthesize_lamp_slots();
        }
        Some(graph)
    }

    /// Places light-bar, head and tail lamps from the model bounds: the bar on
    /// the roof centreline, the heads at the front corners, the tails at the
    /// rear. Only used when the GLB does not author per-lamp slots.
    fn synthesize_lamp_slots(&mut self) {
        let (min, max) = (self.bounds_min, self.bounds_max);
        if !min.is_finite() || !max.is_finite() || max.x <= min.x {
            return;
        }
        let center = (min + max) * 0.5;
        let width = max.x - min.x;
        let roof = max.y - (max.y - min.y) * 0.06;
        let lamp_y = min.y + (max.y - min.y) * 0.35;
        let slots = [
            (
                LightKind::BeaconRed,
                Vec3::new(min.x + width * 0.22, roof, center.z),
            ),
            (
                LightKind::BeaconBlue,
                Vec3::new(max.x - width * 0.22, roof, center.z),
            ),
            (
                LightKind::Headlight,
                Vec3::new(min.x + width * 0.28, lamp_y, min.z + 0.05),
            ),
            (
                LightKind::Headlight,
                Vec3::new(max.x - width * 0.28, lamp_y, min.z + 0.05),
            ),
            (
                LightKind::Taillight,
                Vec3::new(min.x + width * 0.24, lamp_y, max.z - 0.05),
            ),
            (
                LightKind::Taillight,
                Vec3::new(max.x - width * 0.24, lamp_y, max.z - 0.05),
            ),
        ];
        self.lights
            .extend(slots.into_iter().map(|(kind, local)| VehicleLightSlot {
                kind,
                local,
                color: kind.color(),
            }));
    }

    fn collect_node(
        &mut self,
        node: &gltf::Node,
        parent: Mat4,
        lod: u8,
        wheel: Option<WheelCorner>,
        buffers: &[gltf::buffer::Data],
        bounds: &mut [Vec3; 2],
    ) {
        let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        let name = node.name().unwrap_or("").to_string();
        let bare = name.strip_prefix("lod1_").unwrap_or(&name).to_string();
        let corner = WheelCorner::from_node_name(&bare);
        let wheel = corner.or(wheel);
        let spin = bare.ends_with("_spin");
        let steer = corner.is_some();
        if corner.is_some() {
            // Steer pivot: record the hub and let the wheel mesh define radius.
            let hub = world.transform_point3(Vec3::ZERO);
            if !self.wheels.iter().any(|w| w.corner == corner.unwrap()) {
                self.wheels.push(WheelRig {
                    corner: corner.unwrap(),
                    hub,
                    radius: 0.0,
                });
            }
        }
        if let Some(mesh) = node.mesh() {
            for (prim_index, prim) in mesh.primitives().enumerate() {
                let reader = prim.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
                let Some(pos_iter) = reader.read_positions() else {
                    continue;
                };
                let positions: Vec<[f32; 3]> = pos_iter.collect();
                if positions.is_empty() {
                    continue;
                }
                let mut min = Vec3::splat(f32::MAX);
                let mut max = Vec3::splat(f32::MIN);
                let mut local_min = Vec3::splat(f32::MAX);
                let mut local_max = Vec3::splat(f32::MIN);
                for p in &positions {
                    let local = Vec3::from(*p);
                    local_min = local_min.min(local);
                    local_max = local_max.max(local);
                    let world_pos = world.transform_point3(local);
                    min = min.min(world_pos);
                    max = max.max(world_pos);
                }
                let normals: Vec<[f32; 3]> = reader
                    .read_normals()
                    .map(|n| n.map(|v| v).collect())
                    .unwrap_or_else(|| vec![[0.0, 1.0, 0.0]; positions.len()]);
                let uvs: Vec<[f32; 2]> = reader
                    .read_tex_coords(0)
                    .map(|t| t.into_f32().collect())
                    .unwrap_or_else(|| vec![[0.0, 0.0]; positions.len()]);
                let indices: Vec<u32> = reader
                    .read_indices()
                    .map(|i| i.into_u32().collect())
                    .unwrap_or_else(|| (0..positions.len() as u32).collect());
                let material = prim.material().index().unwrap_or(0);
                let center = (min + max) * 0.5;
                let light = if lod == 0 {
                    self.materials
                        .get(material)
                        .and_then(|m| LightKind::from_node_or_material(&bare, &m.name))
                } else {
                    None
                };
                let phase = if spin {
                    PartPhase::Spin
                } else if steer {
                    PartPhase::Steer
                } else if bare == "door_fl" || bare == "door_fr" {
                    let hinge_x = world.w_axis.x;
                    // Driver door on `-X` swings outward with negative Y rot? Keep sign based on side.
                    if hinge_x < 0.0 {
                        PartPhase::DoorDriver { swing_pos: false }
                    } else {
                        PartPhase::Body
                    }
                } else {
                    PartPhase::Body
                };
                if let Some(kind) = light {
                    self.lights.push(VehicleLightSlot {
                        kind,
                        local: center,
                        color: kind.color(),
                    });
                }
                if lod == 0 {
                    bounds[0] = bounds[0].min(min);
                    bounds[1] = bounds[1].max(max);
                }
                if spin {
                    if let Some(rig) = self.wheels.iter_mut().find(|w| Some(w.corner) == wheel) {
                        let radius = ((local_max - local_min) * 0.5).max_element();
                        if radius > rig.radius {
                            rig.radius = radius;
                        }
                    }
                }
                self.parts.push(VehiclePart {
                    lod,
                    node: name.clone(),
                    phase,
                    wheel,
                    rest: world,
                    mesh_key: (mesh.index(), prim_index),
                    material,
                    // Node-local geometry: `rest` re-applies the node transform at
                    // draw time, so baking it here would transform wheels twice.
                    positions,
                    normals,
                    uvs,
                    indices,
                });
            }
        }
        for child in node.children() {
            self.collect_node(&child, world, lod, wheel, buffers, bounds);
        }
    }

    /// Primitives in one LOD scene (what the GPU binds per frame).
    pub fn draw_calls(&self, lod: u8) -> usize {
        self.parts.iter().filter(|part| part.lod == lod).count()
    }

    #[cfg(test)]
    pub fn part_for(&self, lod: u8, node: &str) -> Option<&VehiclePart> {
        self.parts
            .iter()
            .find(|part| part.lod == lod && part.node == node)
    }

    #[cfg(test)]
    pub fn wheel(&self, corner: WheelCorner) -> Option<&WheelRig> {
        self.wheels.iter().find(|wheel| wheel.corner == corner)
    }

    pub fn collision_size(&self) -> Vec3 {
        self.collision_max - self.collision_min
    }

    pub fn collision_half(&self) -> Vec3 {
        self.collision_size() * 0.5
    }
}

fn collect_bounds(
    node: &gltf::Node,
    parent: Mat4,
    buffers: &[gltf::buffer::Data],
    min: &mut Vec3,
    max: &mut Vec3,
) {
    let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
    if let Some(mesh) = node.mesh() {
        for prim in mesh.primitives() {
            let reader = prim.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
            if let Some(positions) = reader.read_positions() {
                for p in positions {
                    let w = world.transform_point3(Vec3::from(p));
                    *min = min.min(w);
                    *max = max.max(w);
                }
            }
        }
    }
    for child in node.children() {
        collect_bounds(&child, world, buffers, min, max);
    }
}

/// Per-frame wheel / lamp pose handed to the draw and light passes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VehiclePose {
    /// Front wheel steer angle in radians (positive = right).
    pub steer: f32,
    /// Wheel roll angle in radians (positive = forward roll).
    pub spin: f32,
    /// 0 = LOD0, 1 = LOD1.
    pub lod: u8,
    /// Red / blue beacon intensity (0..1), driven by the siren blink phase.
    pub beacon: [f32; 2],
    /// Head/tail lamp intensity (1 when the lights are on).
    pub lamps: f32,
    /// Normalized hull damage in `0.0..=1.0` (0 = pristine, 1 = destroyed).
    pub damage: f32,
    /// True after the hull has detonated; chars the body and sags the wheels.
    pub exploded: bool,
    /// Driver door open fraction in `0.0..=1.0` (0 = closed, 1 = wide open).
    pub door_open: f32,
}

impl Default for VehiclePose {
    fn default() -> Self {
        Self {
            steer: 0.0,
            spin: 0.0,
            lod: 0,
            beacon: [0.0, 0.0],
            lamps: 1.0,
            damage: 0.0,
            exploded: false,
            door_open: 0.0,
        }
    }
}

/// The converted vehicles model `-Z` as forward (see
/// `assets/vehicles/vehicles_manifest.json`); the engine drives toward `+Z` at
/// yaw 0. The flip is baked into every draw and light so callers only pass the
/// world transform.
const MODEL_FORWARD_FIX: f32 = std::f32::consts::PI;

/// Renderer-side vehicle: uploaded meshes/materials plus the per-frame draws.
pub struct VehicleRenderSet {
    graph: VehicleGraph,
    parts: Vec<RenderPart>,
    material_ids: Vec<usize>,
    pub triangle_count: [usize; 2],
}

struct RenderPart {
    lod: u8,
    phase: PartPhase,
    wheel: Option<WheelCorner>,
    rest: Mat4,
    mesh_id: usize,
    material_id: usize,
    tint: Vec3,
}

impl VehicleRenderSet {
    /// Uploads the graph, deduping shared tyre geometry so four wheels cost one
    /// mesh upload but still draw four times.
    pub fn upload(renderer: &mut Renderer, graph: VehicleGraph, asset_dir: &Path) -> Self {
        let mut mesh_ids: HashMap<(usize, usize), usize> = HashMap::new();
        let mut parts = Vec::with_capacity(graph.parts.len());
        let mut triangle_count = [0usize; 2];
        for part in &graph.parts {
            let mesh_id = *mesh_ids.entry(part.mesh_key).or_insert_with(|| {
                let cpu = part.cpu_mesh();
                let label = format!("vehicle_{}", part.node);
                let id = renderer.add_mesh(GpuMesh::from_raw(
                    &renderer.ctx.device,
                    &label,
                    &cpu.verts,
                    &cpu.indices,
                ));
                // Vehicle glass is single-sided in the GLB; draw both faces so
                // the cabin reads through the windscreen.
                renderer.meshes[id].double_sided = true;
                id
            });
            triangle_count[part.lod as usize] += part.indices.len() / 3;
            parts.push(RenderPart {
                lod: part.lod,
                phase: part.phase,
                wheel: part.wheel,
                rest: part.rest,
                mesh_id,
                material_id: part.material,
                tint: graph
                    .materials
                    .get(part.material)
                    .map(|m| m.tint())
                    .unwrap_or(Vec3::ONE),
            });
        }
        let material_ids = graph
            .materials
            .iter()
            .map(|mat| {
                let rough = mat.roughness.clamp(0.05, 1.0);
                let metallic = mat.metallic.clamp(0.0, 1.0);
                // If the GLB embeds its own PBR textures (e.g. the Tokyo Taxi
                // sedan kit), upload those directly instead of falling back to
                // the legacy palette atlas.
                let has_embedded = mat.albedo_tex.is_some()
                    || mat.normal_tex.is_some()
                    || mat.orm_tex.is_some()
                    || mat.alpha_blend;
                let gpu = if has_embedded {
                    let mut m = PbrMaterial::from_rgba_images(
                        &renderer.ctx.device,
                        &renderer.ctx.queue,
                        &renderer.mat_layout,
                        mat.albedo_tex
                            .as_ref()
                            .map(|img| (img.width, img.height, img.rgba.as_slice())),
                        mat.normal_tex
                            .as_ref()
                            .map(|img| (img.width, img.height, img.rgba.as_slice())),
                        mat.orm_tex
                            .as_ref()
                            .map(|img| (img.width, img.height, img.rgba.as_slice())),
                        mat.base_color,
                        rough,
                        metallic,
                    );
                    m.alpha_blend = mat.alpha_blend;
                    m
                } else {
                    // Vehicle GLBs carry one palette UV per primitive: every material
                    // samples a single cell of the `<kind>/albedo.png` atlas and reads
                    // a flat authored colour.  The `rough.png` beside it is the same
                    // palette, not an ARM map, so binding the whole directory feeds
                    // palette colours into metal/roughness and renders the paint as
                    // the debug rainbow.  Bind the atlas as albedo only and keep the
                    // material's scalar response.
                    let palette = asset_dir.join("albedo.png");
                    if palette.is_file() {
                        PbrMaterial::from_image_files(
                            &renderer.ctx.device,
                            &renderer.ctx.queue,
                            &renderer.mat_layout,
                            &palette,
                            None,
                            rough,
                            metallic,
                        )
                        .unwrap_or_else(|| {
                            PbrMaterial::from_dir_or_solid(
                                &renderer.ctx.device,
                                &renderer.ctx.queue,
                                &renderer.mat_layout,
                                None,
                                mat.base_color,
                                rough,
                                metallic,
                            )
                        })
                    } else {
                        PbrMaterial::from_dir_or_solid(
                            &renderer.ctx.device,
                            &renderer.ctx.queue,
                            &renderer.mat_layout,
                            None,
                            mat.base_color,
                            rough,
                            metallic,
                        )
                    }
                };
                renderer.add_material(gpu)
            })
            .collect();
        Self {
            graph,
            parts,
            material_ids,
            triangle_count,
        }
    }

    pub fn graph(&self) -> &VehicleGraph {
        &self.graph
    }

    pub fn draw_calls(&self, lod: u8) -> usize {
        self.parts.iter().filter(|part| part.lod == lod).count()
    }

    pub fn triangles(&self, lod: u8) -> usize {
        self.triangle_count.get(lod as usize).copied().unwrap_or(0)
    }

    /// Emits one draw per primitive, composing the wheel pose into the model
    /// matrix. `base` is the vehicle's world transform (position + yaw).
    pub fn append_draws(&self, base: Mat4, pose: &VehiclePose, out: &mut Vec<DrawCmd>) {
        self.append_draws_with_suspension(base, pose, &[0.0; 6], out);
    }

    /// Same as [`Self::append_draws`] but lifts each tyre along the chassis up
    /// axis by the per-corner suspension travel (indexed by
    /// [`WheelCorner::index`]). Zero travel keeps the authored wheel pivot, which
    /// is what the static / full-bump / full-rebound tests assert.
    #[allow(dead_code)] // Workstream G wires the drivable fleet's draws.
    pub fn append_draws_with_suspension(
        &self,
        base: Mat4,
        pose: &VehiclePose,
        wheel_travel: &[f32; 6],
        out: &mut Vec<DrawCmd>,
    ) {
        self.append_draws_deformed(base, pose, wheel_travel, None, out);
    }

    /// Same as [`Self::append_draws_with_suspension`] plus optional per-vehicle
    /// soft-body deformed dynamic mesh overrides parallel to LOD0 parts.
    pub fn append_draws_deformed(
        &self,
        base: Mat4,
        pose: &VehiclePose,
        wheel_travel: &[f32; 6],
        mesh_overrides: Option<&[Option<usize>]>,
        out: &mut Vec<DrawCmd>,
    ) {
        let lod = pose.lod.min(1);
        let dmg = pose.damage.clamp(0.0, 1.0);
        let base = base * Mat4::from_rotation_y(MODEL_FORWARD_FIX);
        for (lod_idx, part) in self.parts.iter().filter(|part| part.lod == lod).enumerate() {
            let mut model = base * part.rest;
            let travel = part
                .wheel
                .map(|wheel| wheel_travel[wheel.index()].clamp(-1.0, 1.0))
                .unwrap_or(0.0);
            if travel.abs() > 1e-6 {
                model *= Mat4::from_translation(Vec3::Y * travel);
            }
            match part.phase {
                PartPhase::Body => {
                    if pose.exploded {
                        model = Mat4::from_translation(Vec3::new(0.0, -0.09, 0.0))
                            * model
                            * Mat4::from_rotation_z(0.04);
                    } else if dmg > 0.05 {
                        model = Mat4::from_translation(Vec3::new(0.0, -0.045 * dmg, 0.0))
                            * model
                            * Mat4::from_rotation_z(0.025 * dmg);
                    }
                }
                PartPhase::DoorDriver { swing_pos } => {
                    let sign = if swing_pos { 1.0 } else { -1.0 };
                    let angle = sign * pose.door_open.clamp(0.0, 1.0) * 1.05;
                    if angle.abs() > 1e-4 {
                        model *= Mat4::from_rotation_y(angle);
                    }
                    if pose.exploded {
                        model = Mat4::from_translation(Vec3::new(0.0, -0.09, 0.0))
                            * model
                            * Mat4::from_rotation_z(0.04);
                    } else if dmg > 0.05 {
                        model = Mat4::from_translation(Vec3::new(0.0, -0.045 * dmg, 0.0))
                            * model
                            * Mat4::from_rotation_z(0.025 * dmg);
                    }
                }
                PartPhase::Steer => model *= Mat4::from_rotation_y(pose.steer),
                PartPhase::Spin => {
                    if part.wheel.is_none_or(|wheel| wheel.steers()) {
                        model *= Mat4::from_rotation_y(pose.steer);
                    }
                    // The model flip inverts the spin axis, so roll forward for
                    // a positive angle.
                    model *= Mat4::from_rotation_x(-pose.spin);
                    if pose.exploded {
                        // Blown-out tyres sag and cant outward slightly.
                        model *= Mat4::from_rotation_z(0.22);
                    } else if dmg > 0.15 {
                        model *= Mat4::from_rotation_z(0.14 * dmg);
                    }
                }
            }
            let tint = if pose.exploded {
                part.tint * Vec3::new(0.16, 0.14, 0.13)
            } else if dmg > 0.02 {
                part.tint * Vec3::ONE.lerp(Vec3::new(0.28, 0.25, 0.24), dmg * 0.85)
            } else {
                part.tint
            };
            let mesh_id = if lod == 0 {
                mesh_overrides
                    .and_then(|ov| ov.get(lod_idx))
                    .and_then(|o| *o)
                    .unwrap_or(part.mesh_id)
            } else {
                part.mesh_id
            };
            out.push(DrawCmd {
                mesh_id,
                material_id: *self
                    .material_ids
                    .get(part.material_id)
                    .unwrap_or(&self.material_ids[0]),
                model,
                tint,
                snow_weight: 0.0,
                cast_shadow: true,
            });
        }
    }

    /// Light bar, head and tail lamps as HDR local lights, placed from the
    /// authored emissive slots in vehicle model space.
    pub fn append_lights(&self, base: Mat4, pose: &VehiclePose, out: &mut Vec<LocalLightGpu>) {
        if pose.exploded {
            return;
        }
        let base = base * Mat4::from_rotation_y(MODEL_FORWARD_FIX);
        for slot in &self.graph.lights {
            let intensity = match slot.kind {
                LightKind::BeaconRed => pose.beacon[0] * 6.0,
                LightKind::BeaconBlue => pose.beacon[1] * 6.0,
                LightKind::Headlight | LightKind::Aux => pose.lamps * 3.2,
                LightKind::Taillight => pose.lamps * 1.2,
            };
            if intensity <= 0.02 {
                continue;
            }
            let world = base.transform_point3(slot.local);
            let color = slot.color * intensity;
            out.push(LocalLightGpu {
                pos_radius: [world.x, world.y, world.z, 12.0],
                color_int: [color.x, color.y, color.z, intensity * 0.8],
            });
        }
    }

    /// Collision proxy centre/size in vehicle model space.
    pub fn collision_box(&self) -> (Vec3, Vec3) {
        let center = (self.graph.collision_min + self.graph.collision_max) * 0.5;
        (center, self.graph.collision_half())
    }

    /// Model-space collider centre. The GLB origin is the tyre contact patch, so
    /// draws lift the model down by `center.y` from the collider centre.
    pub fn collision_center(&self) -> Vec3 {
        self.collision_box().0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn asset(name: &str) -> PathBuf {
        crate::runtime_paths::asset_path(format!("assets/vehicles/{name}/{name}.glb"))
    }

    fn parse(name: &str) -> VehicleGraph {
        let path = asset(name);
        VehicleGraph::parse(&path).unwrap_or_else(|| panic!("parse {}", path.display()))
    }

    #[test]
    fn wheel_pivots_and_spin_children_survive_the_node_tree() {
        // 4-wheel rigs (patrol car, Bearcat) and the 6x6 Caiman share the same
        // node contract: one steer pivot per wheel with a `*_spin` child.
        for (name, expected_wheels) in [("police_car", 4), ("bearcat", 4), ("caiman", 6)] {
            let graph = parse(name);
            assert_eq!(
                graph.wheels.len(),
                expected_wheels,
                "{name}: wheel rig count"
            );
            assert_eq!(
                WheelCorner::ALL
                    .iter()
                    .filter(|corner| graph.wheel(**corner).is_some())
                    .count(),
                expected_wheels,
                "{name}: every rig maps to a named corner"
            );
            let steering = graph
                .wheels
                .iter()
                .filter(|wheel| wheel.corner.steers())
                .count();
            assert_eq!(steering, 2, "{name}: exactly the front axle steers");
            for wheel in &graph.wheels {
                let corner = wheel.corner;
                assert!(
                    wheel.radius > 0.15 && wheel.radius < 0.9,
                    "{name}: {} radius {}",
                    corner.name(),
                    wheel.radius
                );
                // Spin geometry is a child of the steer pivot, so it shares the
                // hub and is the part that rolls.
                let spin_node = format!("{}_spin", corner.name());
                let spin = graph
                    .part_for(0, &spin_node)
                    .unwrap_or_else(|| panic!("{name}: missing {spin_node}"));
                assert_eq!(spin.phase, PartPhase::Spin, "{name}: {spin_node} spins");
                assert_eq!(spin.wheel, Some(corner));
                let pivot = Vec3::from(spin.rest.w_axis.truncate());
                assert!(
                    (pivot - wheel.hub).length() < 1e-4,
                    "{name}: {spin_node} rides the {} hub",
                    corner.name()
                );
                assert_eq!(
                    corner.steers(),
                    matches!(corner, WheelCorner::FrontLeft | WheelCorner::FrontRight),
                    "{name}: only the front axle steers"
                );
            }
            // Bodywork is not posed by the wheel controller.
            let body = graph.part_for(0, "body").expect("body");
            assert_eq!(body.phase, PartPhase::Body);
        }
    }

    #[test]
    fn six_wheel_rig_uses_the_middle_axle() {
        let graph = parse("caiman");
        for corner in [WheelCorner::MidLeft, WheelCorner::MidRight] {
            let wheel = graph.wheel(corner).expect("middle axle wheel");
            assert!(!wheel.corner.steers(), "middle axle must not steer");
        }
        let hubs: Vec<f32> = [
            WheelCorner::FrontLeft,
            WheelCorner::MidLeft,
            WheelCorner::RearLeft,
        ]
        .iter()
        .map(|corner| graph.wheel(*corner).unwrap().hub.z)
        .collect();
        assert!(
            hubs.windows(2).all(|pair| pair[0] < pair[1]),
            "front / mid / rear hubs run back along +Z: {hubs:?}"
        );
    }

    #[test]
    fn lod0_lod1_and_collision_scenes_are_separate() {
        for (name, lod0_draws, lod1_draws, collision) in [
            ("police_car", 14, 14, Vec3::new(1.6831, 1.2885, 4.5159)),
            ("bearcat", 14, 14, Vec3::new(2.0866, 2.5817, 5.837)),
            ("caiman", 8, 1, Vec3::new(2.402, 2.51, 6.651)),
        ] {
            let graph = parse(name);
            assert_eq!(graph.draw_calls(0), lod0_draws, "{name}: LOD0 draw calls");
            assert_eq!(graph.draw_calls(1), lod1_draws, "{name}: LOD1 draw calls");
            // LOD1 is strictly lighter than LOD0.
            let lod0: usize = graph
                .parts
                .iter()
                .filter(|p| p.lod == 0)
                .map(|p| p.indices.len() / 3)
                .sum();
            let lod1: usize = graph
                .parts
                .iter()
                .filter(|p| p.lod == 1)
                .map(|p| p.indices.len() / 3)
                .sum();
            assert!(lod1 < lod0, "{name}: LOD1 {lod1} tris < LOD0 {lod0}");
            assert!(
                !graph.parts.iter().any(|p| p.node.contains("collision")),
                "{name}: collision proxy is never a render part"
            );
            let size = graph.collision_size();
            assert!(
                (size - collision).length() < 0.02,
                "{name}: collision size {size:?} vs manifest {collision:?}"
            );
            assert!(
                graph.collision_min.y.abs() < 1e-3,
                "{name}: collision sits on the ground"
            );
        }
    }

    #[test]
    fn lamp_slots_are_authored_for_the_light_bar_and_headlights() {
        for name in ["police_car", "bearcat", "caiman"] {
            let graph = parse(name);
            for kind in [
                LightKind::Headlight,
                LightKind::Taillight,
                LightKind::BeaconRed,
                LightKind::BeaconBlue,
            ] {
                assert!(
                    graph.lights.iter().any(|light| light.kind == kind),
                    "{name}: missing {kind:?} slot"
                );
            }
            let beacon = graph
                .lights
                .iter()
                .find(|light| light.kind == LightKind::BeaconRed)
                .unwrap();
            // The bar sits on the roof, above the tallest wheel arch.
            let roof = graph.wheel(WheelCorner::FrontLeft).unwrap().hub.y * 1.5;
            assert!(
                beacon.local.y > roof,
                "{name}: beacon at y {:.2} should be on the roof",
                beacon.local.y
            );
            let bar = graph
                .materials
                .iter()
                .find(|m| m.name.contains("lightbar") || m.name.contains("lamp"))
                .expect("light bar material");
            assert!(
                bar.tint().max_element() > 1.0,
                "{name}: light bar renders above 1.0 (HDR)"
            );
        }
    }

    #[test]
    fn wheel_corner_names_resolve() {
        assert_eq!(
            WheelCorner::from_node_name("wheel_fl"),
            Some(WheelCorner::FrontLeft)
        );
        assert_eq!(
            WheelCorner::from_node_name("lod1_wheel_rr_spin"),
            Some(WheelCorner::RearRight)
        );
        assert_eq!(
            WheelCorner::from_node_name("wheel_ml_spin"),
            Some(WheelCorner::MidLeft)
        );
        assert_eq!(
            WheelCorner::from_node_name("wheel_mr"),
            Some(WheelCorner::MidRight)
        );
        assert_eq!(WheelCorner::from_node_name("body"), None);
        assert!(WheelCorner::FrontRight.steers());
        assert!(!WheelCorner::MidLeft.steers());
        assert!(!WheelCorner::RearRight.steers());
    }
}
