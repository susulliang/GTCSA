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
            // Warm tungsten-white headlight pool for the golden-hour look.
            Self::Headlight => Vec3::new(1.0, 0.86, 0.66),
            Self::Taillight => Vec3::new(1.0, 0.10, 0.06),
            Self::BeaconRed => Vec3::new(1.0, 0.10, 0.06),
            Self::BeaconBlue => Vec3::new(0.10, 0.28, 1.0),
            Self::Aux => Vec3::new(1.0, 0.92, 0.78),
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

/// Surface class used to drive material upgrades (clearcoat, reflective glass,
/// chrome, rubber) and procedural detail placement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VehicleSurface {
    /// Glossy body paint: clearcoat opt-in via `snow_weight`.
    Paint,
    /// Tinted glazing: low roughness + high metallic for sky/skyline reflection.
    Glass,
    /// Brightwork / alloy: polished metal.
    Chrome,
    /// Rubber tyre: matte.
    Tyre,
    /// Dark plastic trim / rubber seals.
    Trim,
    /// Emissive lamp lens / light bar.
    Lamp,
    /// Cabin interior (seats, dash, wheel).
    Interior,
    /// Anything else: keep authored response.
    Other,
}

/// glTF material parameters kept for the renderer upload.
#[derive(Clone, Debug, PartialEq)]
pub struct VehicleMaterial {
    pub name: String,
    pub base_color: Vec3,
    /// Authored base-colour alpha (glTF `baseColorFactor[3]`).
    pub base_alpha: f32,
    pub roughness: f32,
    pub metallic: f32,
    pub emissive: Vec3,
    pub emissive_strength: f32,
    pub albedo_tex: Option<EmbeddedImage>,
    pub normal_tex: Option<EmbeddedImage>,
    pub orm_tex: Option<EmbeddedImage>,
    pub alpha_blend: bool,
    /// Synthesized at parse time (e.g. procedural wheels for a GLB that omits
    /// wheel meshes): upload as a solid material, never via the palette atlas.
    pub procedural: bool,
}

impl VehicleMaterial {
    /// Classifies the material from its authored name and response so the
    /// uploader can apply paint/glass/chrome presets and detail placement.
    pub fn surface(&self) -> VehicleSurface {
        let lower = self.name.to_ascii_lowercase();
        if lower.contains("glass") || lower.contains("glazing") || lower.contains("window") {
            return VehicleSurface::Glass;
        }
        if self.emissive.max_element() > 0.05
            || lower.contains("light_")
            || lower.contains("lightbar")
            || lower.contains("beacon")
            || lower.contains("lamp")
            || lower.contains("emissive")
        {
            return VehicleSurface::Lamp;
        }
        if lower.contains("tyre") || lower.contains("tire") || lower.contains("rubber") {
            return VehicleSurface::Tyre;
        }
        if lower.contains("chrome") || lower.contains("alloy") || lower.contains("brightwork") {
            return VehicleSurface::Chrome;
        }
        if lower.contains("interior") || lower.contains("seat") || lower.contains("cabin") {
            return VehicleSurface::Interior;
        }
        if lower.contains("trim") || lower.contains("armor") || lower.contains("sill") {
            return VehicleSurface::Trim;
        }
        if lower.contains("paint")
            || lower.contains("taxi_red")
            || lower.contains("taxi_silver")
            || lower.contains("minibus_cream")
            || lower.contains("minibus_red")
            || lower.contains("coupe_magenta")
            || lower.contains("coupe_cyan")
            || lower.contains("van_white")
            || (lower.contains("sedan-kit_sedan")
                && !lower.contains("plate")
                && !lower.contains("glass")
                && !lower.contains("emissive")
                && !lower.contains("vacancy"))
            || (lower.contains("micro-ev")
                && !lower.contains("glass")
                && !lower.contains("emissive")
                && !lower.contains("display"))
        {
            return VehicleSurface::Paint;
        }
        VehicleSurface::Other
    }

    /// Clearcoat weight in `0.0..=1.0` for the paint clearcoat opt-in.
    pub fn clearcoat_weight(&self) -> f32 {
        match self.surface() {
            VehicleSurface::Paint => 0.8,
            _ => 0.0,
        }
    }

    /// `DrawCmd::snow_weight` encoding: `-0.5 * clearcoat_weight` opts into the
    /// clearcoat lobe (`tint_snow.w in [-0.5, 0)`); 0.0 leaves the surface
    /// uncoated and keeps ordinary snow accumulation semantics.
    pub fn snow_weight(&self) -> f32 {
        let weight = self.clearcoat_weight();
        if weight > 0.0 { -0.5 * weight } else { 0.0 }
    }

    /// HDR tint for the draw command. Lamp slots render far brighter than paint
    /// so the light bar reads as a light source through the bloom pass, but the
    /// tint is calibrated per lamp family so headlights stay warm-white and
    /// taillights stay saturated red instead of clipping to a white blob under
    /// the sunset bloom knee.
    pub fn tint(&self) -> Vec3 {
        if self.emissive.max_element() > 0.05 {
            let raw = self.emissive * self.emissive_strength;
            let lower = self.name.to_ascii_lowercase();
            let cap = if lower.contains("lightbar") || lower.contains("beacon") {
                4.0
            } else if lower.contains("tail") || lower.contains("brake") {
                2.9
            } else if lower.contains("head") || lower.contains("aux") {
                3.1
            } else {
                2.8
            };
            raw.clamp(Vec3::ZERO, Vec3::splat(cap))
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
                // bloom above the paint (the Caiman shares one emissive atlas,
                // and the Tokyo taxi authors an emissive lens/sign without
                // KHR_materials_emissive_strength).
                let fallback_strength = if emissive.max_element() > 0.0 {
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
                    base_alpha: base_color[3],
                    roughness: pbr.roughness_factor(),
                    metallic: pbr.metallic_factor(),
                    emissive,
                    emissive_strength: mat.emissive_strength().unwrap_or(fallback_strength),
                    albedo_tex,
                    normal_tex,
                    orm_tex,
                    alpha_blend,
                    procedural: false,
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
        // A few converted kits ship wheel pivots without wheel meshes (the
        // Tokyo taxi kit authors only the empty `wheel_*` pivots). Synthesize
        // detailed wheels so the car sits on real tyres and the rig/tests see a
        // real radius.
        graph.synthesize_missing_wheels();
        Some(graph)
    }

    /// True when the model is an emergency vehicle (light bar / beacon / MRAP
    /// lamp nodes) rather than a civilian car.
    pub fn is_emergency(&self) -> bool {
        let mat_is_emergency = |idx: usize| {
            self.materials
                .get(idx)
                .map(|m| {
                    let n = m.name.to_ascii_lowercase();
                    n.contains("lightbar") || n.contains("beacon") || n.contains("caiman")
                })
                .unwrap_or(false)
        };
        self.parts.iter().any(|part| {
            let node = part.node.to_ascii_lowercase();
            node.contains("lightbar")
                || node.contains("beacon")
                || node.contains("lamp")
                || mat_is_emergency(part.material)
        })
    }

    /// Places light-bar, head and tail lamps from the model bounds. Emergency
    /// vehicles also get a roof beacon pair; civilian cars only get head and
    /// tail clusters positioned at lamp height on the nose/tail.
    fn synthesize_lamp_slots(&mut self) {
        let (min, max) = (self.bounds_min, self.bounds_max);
        if !min.is_finite() || !max.is_finite() || max.x <= min.x {
            return;
        }
        let center = (min + max) * 0.5;
        let width = max.x - min.x;
        let height = max.y - min.y;
        let roof = max.y - height * 0.06;
        let emergency = self.is_emergency();
        let lamp_y = if emergency {
            min.y + height * 0.35
        } else {
            min.y + height * 0.40
        };
        let tail_y = if emergency {
            lamp_y
        } else {
            min.y + height * 0.43
        };
        let mut slots: Vec<(LightKind, Vec3)> = Vec::new();
        if emergency {
            slots.push((
                LightKind::BeaconRed,
                Vec3::new(min.x + width * 0.22, roof, center.z),
            ));
            slots.push((
                LightKind::BeaconBlue,
                Vec3::new(max.x - width * 0.22, roof, center.z),
            ));
        }
        let lamp_off = if emergency { 0.28 } else { 0.34 };
        let tail_off = if emergency { 0.26 } else { 0.34 };
        slots.extend([
            (
                LightKind::Headlight,
                Vec3::new(min.x + width * lamp_off, lamp_y, min.z + 0.05),
            ),
            (
                LightKind::Headlight,
                Vec3::new(max.x - width * lamp_off, lamp_y, min.z + 0.05),
            ),
            (
                LightKind::Taillight,
                Vec3::new(min.x + width * tail_off, tail_y, max.z - 0.05),
            ),
            (
                LightKind::Taillight,
                Vec3::new(max.x - width * tail_off, tail_y, max.z - 0.05),
            ),
        ]);
        self.lights
            .extend(slots.into_iter().map(|(kind, local)| VehicleLightSlot {
                kind,
                local,
                color: kind.color(),
            }));
    }

    /// Appends a solid procedural material (never palette-sampled) and returns
    /// its index.
    fn ensure_procedural_material(
        &mut self,
        name: &str,
        base_color: Vec3,
        roughness: f32,
        metallic: f32,
    ) -> usize {
        if let Some(idx) = self
            .materials
            .iter()
            .position(|m| m.name == name && m.procedural)
        {
            return idx;
        }
        self.materials.push(VehicleMaterial {
            name: name.to_string(),
            base_color,
            base_alpha: 1.0,
            roughness,
            metallic,
            emissive: Vec3::ZERO,
            emissive_strength: 1.0,
            albedo_tex: None,
            normal_tex: None,
            orm_tex: None,
            alpha_blend: false,
            procedural: true,
        });
        self.materials.len() - 1
    }

    /// Builds detailed tyre + alloy rim geometry for wheel rigs whose GLB
    /// omits the wheel mesh (radius stays 0 after parsing the node tree).
    fn synthesize_missing_wheels(&mut self) {
        let missing: Vec<WheelRig> = self
            .wheels
            .iter()
            .filter(|wheel| wheel.radius <= 0.01)
            .copied()
            .collect();
        if missing.is_empty() {
            return;
        }
        let baked_hubs = self.detect_baked_wheel_hubs();
        let tyre_mat =
            self.ensure_procedural_material("proc_tyre", Vec3::new(0.045, 0.043, 0.040), 0.92, 0.0);
        let rim_mat = self.ensure_procedural_material(
            "proc_alloy_rim",
            Vec3::new(0.54, 0.57, 0.62),
            0.28,
            0.90,
        );
        for mut rig in missing {
            // If the GLB body already has grounded tyres baked into the mesh
            // (e.g. `hk_taxi.glb` ships empty `wheel_*` pivots shifted +0.225 m
            // in Z from the real wheel arches), snap the rig hub to the actual
            // contact patch centroid instead of the drifted pivot.
            if let Some(snapped) = baked_hubs[rig.corner.index()] {
                rig.hub.x = snapped.x;
                rig.hub.z = snapped.z;
            }
            let radius = rig.hub.y.max(0.12);
            let half_width = (radius * 0.30).clamp(0.075, 0.115);
            let tyre = build_tyre_geo(radius, half_width, 24);
            let rim = build_rim_geo(radius, half_width, 5, 24);
            for lod in 0..2u8 {
                let prefix = if lod == 1 { "lod1_" } else { "" };
                for (geo, material, key) in [
                    (&tyre, tyre_mat, (usize::MAX - 1, rig.corner.index())),
                    (&rim, rim_mat, (usize::MAX, rig.corner.index())),
                ] {
                    self.parts.push(VehiclePart {
                        lod,
                        node: format!("{prefix}{}_spin", rig.corner.name()),
                        phase: PartPhase::Spin,
                        wheel: Some(rig.corner),
                        rest: Mat4::from_translation(rig.hub),
                        mesh_key: key,
                        material,
                        positions: geo.pos.clone(),
                        normals: geo.nrm.clone(),
                        uvs: geo.uv.clone(),
                        indices: geo.idx.clone(),
                    });
                }
            }
            if let Some(wheel) = self
                .wheels
                .iter_mut()
                .find(|wheel| wheel.corner == rig.corner)
            {
                wheel.hub = rig.hub;
                wheel.radius = radius;
            }
        }
    }

    /// Detects baked tyres inside LOD0 `Body` parts by finding grounded
    /// contact-patch vertex clusters (`y < 0.03`) in each outer wheel quadrant.
    /// Returns the measured `(x, y, z)` hub centroid per [`WheelCorner`].
    fn detect_baked_wheel_hubs(&self) -> [Option<Vec3>; 6] {
        let mut sums = [Vec3::ZERO; 6];
        let mut counts = [0usize; 6];
        for part in self
            .parts
            .iter()
            .filter(|p| p.lod == 0 && p.phase == PartPhase::Body)
        {
            for pos in &part.positions {
                let w = part.rest.transform_point3(Vec3::from(*pos));
                if w.y > 0.03 || w.x.abs() < 0.45 || w.z.abs() < 0.50 {
                    continue;
                }
                let corner = match (w.x < 0.0, w.z < 0.0) {
                    (true, true) => WheelCorner::FrontLeft,
                    (false, true) => WheelCorner::FrontRight,
                    (true, false) => WheelCorner::RearLeft,
                    (false, false) => WheelCorner::RearRight,
                };
                let idx = corner.index();
                sums[idx] += w;
                counts[idx] += 1;
            }
        }
        let mut out = [None; 6];
        for i in 0..6 {
            if counts[i] >= 4 {
                out[i] = Some(sums[i] / counts[i] as f32);
            }
        }
        out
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
                } else if matches!(bare.as_str(), "door_fl" | "door_fr" | "door_rl" | "door_rr") {
                    let hinge_x = world.w_axis.x;
                    // Swing symmetrically outward around each door's vertical hinge:
                    // left-side (`-X`) hinges rotate by `-angle`, right-side (`+X`) by `+angle`.
                    PartPhase::DoorDriver {
                        swing_pos: hinge_x >= 0.0,
                    }
                } else {
                    PartPhase::Body
                };
                if let Some(kind) = light {
                    // A merged primitive (both headlamps or both tail lamps in
                    // one mesh) spans the car width: split it into left/right
                    // slots so each lamp casts its own light and flare anchor.
                    let width = max.x - min.x;
                    if matches!(kind, LightKind::Headlight | LightKind::Taillight) && width > 0.55 {
                        let inset = width * 0.25;
                        for x in [min.x + inset, max.x - inset] {
                            self.lights.push(VehicleLightSlot {
                                kind,
                                local: Vec3::new(x, center.y, center.z),
                                color: kind.color(),
                            });
                        }
                    } else {
                        self.lights.push(VehicleLightSlot {
                            kind,
                            local: center,
                            color: kind.color(),
                        });
                    }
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

/// Lightweight CPU geometry accumulator for the procedural detail meshes
/// (wheels, rims, interior silhouettes, lamp clusters, contact shadow).
#[derive(Clone, Debug, Default)]
struct Geo {
    pos: Vec<[f32; 3]>,
    nrm: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    idx: Vec<u32>,
}

impl Geo {
    fn push_quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3) {
        let n = (b - a).cross(d - a).normalize_or_zero();
        let base = self.pos.len() as u32;
        for p in [a, b, c, d] {
            self.pos.push(p.into());
            self.nrm.push(n.into());
            self.uv.push([0.5, 0.5]);
        }
        self.idx
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    fn push_tri(&mut self, a: Vec3, b: Vec3, c: Vec3) {
        let n = (b - a).cross(c - a).normalize_or_zero();
        let base = self.pos.len() as u32;
        for p in [a, b, c] {
            self.pos.push(p.into());
            self.nrm.push(n.into());
            self.uv.push([0.5, 0.5]);
        }
        self.idx.extend([base, base + 1, base + 2]);
    }

    fn push_box(&mut self, center: Vec3, half: Vec3) {
        let (cx, cy, cz) = (center.x, center.y, center.z);
        let (hx, hy, hz) = (half.x, half.y, half.z);
        let p000 = Vec3::new(cx - hx, cy - hy, cz - hz);
        let p100 = Vec3::new(cx + hx, cy - hy, cz - hz);
        let p110 = Vec3::new(cx + hx, cy + hy, cz - hz);
        let p010 = Vec3::new(cx - hx, cy + hy, cz - hz);
        let p001 = Vec3::new(cx - hx, cy - hy, cz + hz);
        let p101 = Vec3::new(cx + hx, cy - hy, cz + hz);
        let p111 = Vec3::new(cx + hx, cy + hy, cz + hz);
        let p011 = Vec3::new(cx - hx, cy + hy, cz + hz);
        self.push_quad(p000, p010, p110, p100);
        self.push_quad(p001, p101, p111, p011);
        self.push_quad(p000, p001, p011, p010);
        self.push_quad(p100, p110, p111, p101);
        self.push_quad(p000, p100, p101, p001);
        self.push_quad(p010, p011, p111, p110);
    }

    /// Oriented box with orthonormal axes `ex`, `ey`, `ez`.
    #[allow(clippy::too_many_arguments)]
    fn push_obb(&mut self, center: Vec3, ex: Vec3, ey: Vec3, ez: Vec3, hx: f32, hy: f32, hz: f32) {
        let corner =
            |sx: f32, sy: f32, sz: f32| center + ex * (sx * hx) + ey * (sy * hy) + ez * (sz * hz);
        let (p000, p100) = (corner(-1.0, -1.0, -1.0), corner(1.0, -1.0, -1.0));
        let (p110, p010) = (corner(1.0, 1.0, -1.0), corner(-1.0, 1.0, -1.0));
        let (p001, p101) = (corner(-1.0, -1.0, 1.0), corner(1.0, -1.0, 1.0));
        let (p111, p011) = (corner(1.0, 1.0, 1.0), corner(-1.0, 1.0, 1.0));
        self.push_quad(p000, p010, p110, p100);
        self.push_quad(p001, p101, p111, p011);
        self.push_quad(p000, p001, p011, p010);
        self.push_quad(p100, p110, p111, p101);
        self.push_quad(p000, p100, p101, p001);
        self.push_quad(p010, p011, p111, p110);
    }

    /// Cylinder along the X axis (wheel axis).
    fn push_cylinder_x(&mut self, center: Vec3, radius: f32, half_width: f32, segs: usize) {
        let segs = segs.max(3);
        let x0 = center.x - half_width;
        let x1 = center.x + half_width;
        for i in 0..segs {
            let a0 = std::f32::consts::TAU * i as f32 / segs as f32;
            let a1 = std::f32::consts::TAU * (i + 1) as f32 / segs as f32;
            let p = |x: f32, a: f32| {
                Vec3::new(x, center.y + a.cos() * radius, center.z + a.sin() * radius)
            };
            self.push_quad(p(x0, a0), p(x0, a1), p(x1, a1), p(x1, a0));
            let c0 = Vec3::new(x0, center.y, center.z);
            let c1 = Vec3::new(x1, center.y, center.z);
            self.push_tri(c0, p(x0, a1), p(x0, a0));
            self.push_tri(c1, p(x1, a0), p(x1, a1));
        }
    }

    /// Cylinder along the Z axis (lamp lens / projector).
    fn push_cylinder_z(&mut self, center: Vec3, radius: f32, half_depth: f32, segs: usize) {
        let segs = segs.max(3);
        let z0 = center.z - half_depth;
        let z1 = center.z + half_depth;
        for i in 0..segs {
            let a0 = std::f32::consts::TAU * i as f32 / segs as f32;
            let a1 = std::f32::consts::TAU * (i + 1) as f32 / segs as f32;
            let p = |z: f32, a: f32| {
                Vec3::new(center.x + a.cos() * radius, center.y + a.sin() * radius, z)
            };
            self.push_quad(p(z0, a0), p(z0, a1), p(z1, a1), p(z1, a0));
            let c0 = Vec3::new(center.x, center.y, z0);
            let c1 = Vec3::new(center.x, center.y, z1);
            self.push_tri(c0, p(z0, a0), p(z0, a1));
            self.push_tri(c1, p(z1, a1), p(z1, a0));
        }
    }

    /// Flat annulus in the XY plane facing ±Z (steering wheel ring).
    fn push_ring_z(&mut self, center: Vec3, r_in: f32, r_out: f32, segs: usize) {
        let segs = segs.max(3);
        for i in 0..segs {
            let a0 = std::f32::consts::TAU * i as f32 / segs as f32;
            let a1 = std::f32::consts::TAU * (i + 1) as f32 / segs as f32;
            let o0 = Vec3::new(
                center.x + a0.cos() * r_out,
                center.y + a0.sin() * r_out,
                center.z,
            );
            let o1 = Vec3::new(
                center.x + a1.cos() * r_out,
                center.y + a1.sin() * r_out,
                center.z,
            );
            let i0 = Vec3::new(
                center.x + a0.cos() * r_in,
                center.y + a0.sin() * r_in,
                center.z,
            );
            let i1 = Vec3::new(
                center.x + a1.cos() * r_in,
                center.y + a1.sin() * r_in,
                center.z,
            );
            self.push_quad(o0, o1, i1, i0);
            self.push_quad(i0, i1, o1, o0);
        }
    }

    fn push_quad_uv(
        &mut self,
        a: Vec3,
        b: Vec3,
        c: Vec3,
        d: Vec3,
        uva: [f32; 2],
        uvb: [f32; 2],
        uvc: [f32; 2],
        uvd: [f32; 2],
    ) {
        let n = (b - a).cross(d - a).normalize_or_zero();
        let base = self.pos.len() as u32;
        for (p, uv) in [(a, uva), (b, uvb), (c, uvc), (d, uvd)] {
            self.pos.push(p.into());
            self.nrm.push(n.into());
            self.uv.push(uv);
        }
        self.idx
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    /// Wheel-arch lip: an extruded arc band in the YZ plane around a wheel hub.
    #[allow(clippy::too_many_arguments)]
    fn push_arch_x(
        &mut self,
        x: f32,
        hub_y: f32,
        hub_z: f32,
        r_in: f32,
        r_out: f32,
        half_x: f32,
        a0: f32,
        a1: f32,
        segs: usize,
    ) {
        let segs = segs.max(2);
        let pt = |x: f32, r: f32, a: f32| Vec3::new(x, hub_y + a.cos() * r, hub_z + a.sin() * r);
        for i in 0..segs {
            let t0 = a0 + (a1 - a0) * i as f32 / segs as f32;
            let t1 = a0 + (a1 - a0) * (i + 1) as f32 / segs as f32;
            let (xl, xr) = (x - half_x, x + half_x);
            // Outer face, inner face, and the two side rims.
            self.push_quad(
                pt(xl, r_out, t0),
                pt(xl, r_out, t1),
                pt(xr, r_out, t1),
                pt(xr, r_out, t0),
            );
            self.push_quad(
                pt(xr, r_in, t0),
                pt(xr, r_in, t1),
                pt(xl, r_in, t1),
                pt(xl, r_in, t0),
            );
            self.push_quad(
                pt(xr, r_in, t0),
                pt(xr, r_out, t0),
                pt(xr, r_out, t1),
                pt(xr, r_in, t1),
            );
            self.push_quad(
                pt(xl, r_in, t1),
                pt(xl, r_out, t1),
                pt(xl, r_out, t0),
                pt(xl, r_in, t0),
            );
        }
    }

    fn triangle_count(&self) -> usize {
        self.idx.len() / 3
    }
}

/// Tyre geometry for a synthesized wheel (axis X, hub at the origin).
fn build_tyre_geo(radius: f32, half_width: f32, segs: usize) -> Geo {
    let mut g = Geo::default();
    // Tread band + slightly narrower sidewall shoulders so the tyre reads round.
    g.push_cylinder_x(Vec3::ZERO, radius, half_width * 0.82, segs);
    g.push_cylinder_x(Vec3::ZERO, radius * 0.92, half_width, segs);
    g
}

/// Alloy rim geometry: hub cap, brake disc backing, five spokes and lug nuts on
/// both outer faces (axis X, hub at the origin). Everything stays inside the
/// tyre radius so wheel-radius measurements are unchanged.
fn build_rim_geo(radius: f32, half_width: f32, spokes: usize, segs: usize) -> Geo {
    let mut g = Geo::default();
    let spokes = spokes.max(3);
    for side in [-1.0f32, 1.0] {
        let face_x = side * (half_width + 0.008);
        // Dark alloy backing disc.
        g.push_cylinder_x(Vec3::new(face_x, 0.0, 0.0), radius * 0.66, 0.006, segs);
        // Hub cap.
        g.push_cylinder_x(
            Vec3::new(side * (half_width + 0.020), 0.0, 0.0),
            radius * 0.22,
            0.014,
            16,
        );
        // Spokes radiating from the hub to the rim lip.
        for i in 0..spokes {
            let angle = std::f32::consts::TAU * i as f32 / spokes as f32 + 0.18;
            let dir = Vec3::new(0.0, angle.cos(), angle.sin());
            let tangent = Vec3::new(0.0, -angle.sin(), angle.cos());
            let center = Vec3::new(side * (half_width + 0.014), 0.0, 0.0) + dir * (radius * 0.50);
            g.push_obb(
                center,
                Vec3::X,
                dir,
                tangent,
                0.011,
                radius * 0.30,
                radius * 0.075,
            );
        }
        // Lug nuts around the hub.
        for i in 0..5 {
            let angle = std::f32::consts::TAU * i as f32 / 5.0;
            let center = Vec3::new(
                side * (half_width + 0.034),
                angle.cos() * radius * 0.14,
                angle.sin() * radius * 0.14,
            );
            g.push_cylinder_x(center, radius * 0.045, 0.008, 8);
        }
    }
    g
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
    /// Clearcoat opt-in (`-0.5 * weight`, in `[-0.5, 0)`) or 0.0.
    snow_weight: f32,
    cast_shadow: bool,
}

/// Uploads a procedural detail mesh (double-sided like the vehicle meshes).
fn upload_geo_mesh(renderer: &mut Renderer, label: &str, geo: &Geo) -> usize {
    let verts: Vec<Vertex> = (0..geo.pos.len())
        .map(|i| Vertex {
            pos: geo.pos[i],
            normal: geo.nrm[i],
            uv: geo.uv[i],
            tangent: [1.0, 0.0, 0.0, 1.0],
        })
        .collect();
    let id = renderer.add_mesh(GpuMesh::from_raw(
        &renderer.ctx.device,
        label,
        &verts,
        &geo.idx,
    ));
    renderer.meshes[id].double_sided = true;
    id
}

fn upload_solid_material(renderer: &mut Renderer, base: Vec3, rough: f32, metallic: f32) -> usize {
    let m = PbrMaterial::from_dir_or_solid(
        &renderer.ctx.device,
        &renderer.ctx.queue,
        &renderer.mat_layout,
        None,
        base,
        rough,
        metallic,
    );
    renderer.add_material(m)
}

fn upload_alpha_material(
    renderer: &mut Renderer,
    rgba: &[u8],
    size: u32,
    fallback: Vec3,
    rough: f32,
) -> usize {
    let mut m = PbrMaterial::from_rgba_images(
        &renderer.ctx.device,
        &renderer.ctx.queue,
        &renderer.mat_layout,
        Some((size, size, rgba)),
        None,
        None,
        fallback,
        rough,
        0.0,
    );
    m.alpha_blend = true;
    renderer.add_material(m)
}

/// Soft rounded-rectangle blob alpha texture for the per-vehicle contact shadow.
#[allow(dead_code)]
fn contact_shadow_rgba(size: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    let n = (size.max(2) - 1) as f32;
    for y in 0..size {
        for x in 0..size {
            let u = (x as f32 / n) * 2.0 - 1.0;
            let v = (y as f32 / n) * 2.0 - 1.0;
            // Superellipse (rounded-rectangle) falloff so the shadow follows the
            // hull footprint instead of reading as a circular blob.
            let d = (u.abs().powi(4) + v.abs().powi(4)).powf(0.25);
            let t = ((d - 0.45) / 0.55).clamp(0.0, 1.0);
            let alpha = (1.0 - t * t * (3.0 - 2.0 * t)) * 0.58;
            out.extend_from_slice(&[8, 8, 10, (alpha * 255.0).clamp(0.0, 255.0) as u8]);
        }
    }
    out
}

/// Radial glow alpha texture for the head/tail lamp flares.
fn flare_rgba(size: u32, rgb: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    let n = (size.max(2) - 1) as f32;
    for y in 0..size {
        for x in 0..size {
            let u = (x as f32 / n) * 2.0 - 1.0;
            let v = (y as f32 / n) * 2.0 - 1.0;
            let r = (u * u + v * v).sqrt().clamp(0.0, 1.0);
            let falloff = 1.0 - r;
            let alpha = falloff * falloff * 0.60;
            out.extend_from_slice(&[
                rgb[0],
                rgb[1],
                rgb[2],
                (alpha * 255.0).clamp(0.0, 255.0) as u8,
            ]);
        }
    }
    out
}

/// Uploads the shared contact-shadow quad mesh + soft alpha material. Returns
/// `(mesh_id, material_id)`; the unit quad spans `x,z in [-0.5, 0.5]` at `y=0`
/// with UVs `0..1` so callers scale/translate it to the hull footprint.
#[allow(dead_code)]
pub(crate) fn upload_contact_shadow_assets(renderer: &mut Renderer) -> (usize, usize) {
    let shadow_mat = upload_alpha_material(
        renderer,
        &contact_shadow_rgba(64),
        64,
        Vec3::new(0.01, 0.01, 0.012),
        1.0,
    );
    let mut shadow_geo = Geo::default();
    shadow_geo.push_quad_uv(
        Vec3::new(-0.5, 0.0, -0.5),
        Vec3::new(-0.5, 0.0, 0.5),
        Vec3::new(0.5, 0.0, 0.5),
        Vec3::new(0.5, 0.0, -0.5),
        [0.0, 0.0],
        [0.0, 1.0],
        [1.0, 1.0],
        [1.0, 0.0],
    );
    let mesh = upload_geo_mesh(renderer, "vehicle_contact_shadow", &shadow_geo);
    // Single-sided: the quad faces +Y only, so it never blends against itself.
    renderer.meshes[mesh].double_sided = false;
    (mesh, shadow_mat)
}

/// Bounds + layout hints used to place procedural vehicle details.
struct DetailLayout {
    min: Vec3,
    max: Vec3,
    half_w: f32,
    len: f32,
    height: f32,
    /// Front edge of the cabin (windscreen base) used to place the dashboard,
    /// seats and mirrors. Derived from the wheelbase for the sedan kit (whose
    /// merged glazing primitive spans the whole body) and from the glazing for
    /// the other kits.
    cabin_front_z: Option<f32>,
    driver_side: f32,
    primitive: bool,
    emergency: bool,
    /// True when the GLB already authors front and rear emissive lamp meshes
    /// (so procedural bezels and protruding flare billboards should be skipped).
    has_authored_lamps: bool,
    /// Outer emissive housing center `(|x|, y, z)` and inset half-size `(hx, hy)`
    /// derived from LOD0 `Lamp` vertices so procedural colour lenses sit flush.
    rear_lamp_pos: Option<(f32, f32, f32)>,
    rear_lamp_half: Option<(f32, f32)>,
}

impl DetailLayout {
    fn from_graph(graph: &VehicleGraph) -> Self {
        let min = graph.bounds_min;
        let max = graph.bounds_max;
        let half_w = (max.x - min.x) * 0.5;
        let len = max.z - min.z;
        let center_z = (min.z + max.z) * 0.5;
        let mut glass_front_z: Option<f32> = None;
        let mut front_pts: Vec<Vec3> = Vec::new();
        let mut rear_pts: Vec<Vec3> = Vec::new();
        for part in graph.parts.iter().filter(|p| p.lod == 0) {
            let mat = graph.materials.get(part.material);
            let is_glass = mat
                .map(|m| m.surface() == VehicleSurface::Glass)
                .unwrap_or(false);
            let is_body_lamp = mat
                .map(|m| {
                    let n = m.name.to_ascii_lowercase();
                    m.surface() == VehicleSurface::Lamp
                        && !n.contains("vacancy")
                        && !n.contains("andon")
                        && !n.contains("display")
                        && !n.contains("lightbar")
                        && !n.contains("beacon")
                })
                .unwrap_or(false);
            if part.positions.is_empty() || (!is_glass && !is_body_lamp) {
                continue;
            }
            let mut zmin = f32::MAX;
            for p in &part.positions {
                let w = part.rest.transform_point3(Vec3::from(*p));
                if is_glass {
                    zmin = zmin.min(w.z);
                }
                if is_body_lamp && w.x.abs() > half_w * 0.45 {
                    if w.z < center_z - len * 0.35 {
                        front_pts.push(w);
                    } else if w.z > center_z + len * 0.35 {
                        rear_pts.push(w);
                    }
                }
            }
            if is_glass && zmin < f32::MAX {
                glass_front_z = Some(glass_front_z.map_or(zmin, |z| z.min(zmin)));
            }
        }
        let measure_housing =
            |pts: &[Vec3], is_rear: bool| -> Option<((f32, f32, f32), (f32, f32))> {
                if pts.len() < 4 {
                    return None;
                }
                let mut ax_min = f32::MAX;
                let mut ax_max = f32::MIN;
                let mut y_min = f32::MAX;
                let mut y_max = f32::MIN;
                for w in pts {
                    ax_min = ax_min.min(w.x.abs());
                    ax_max = ax_max.max(w.x.abs());
                    y_min = y_min.min(w.y);
                    y_max = y_max.max(w.y);
                }
                let cx = (ax_min + ax_max) * 0.5;
                let cy = (y_min + y_max) * 0.5;
                let hx = ((ax_max - ax_min) * 0.34).clamp(0.055, 0.14);
                let hy = ((y_max - y_min) * 0.24).clamp(0.024, 0.055);
                // Measure the outer Z face specifically across the middle of the
                // housing so wrap-around corner curves never push the lens outward
                // or leave it floating behind the bumper.
                let mut face_z = if is_rear { f32::MIN } else { f32::MAX };
                let mut hit = false;
                for w in pts {
                    if (w.x.abs() - cx).abs() <= hx * 0.85 && (w.y - cy).abs() <= hy * 1.15 {
                        face_z = if is_rear {
                            face_z.max(w.z)
                        } else {
                            face_z.min(w.z)
                        };
                        hit = true;
                    }
                }
                if !hit {
                    face_z = if is_rear {
                        pts.iter().map(|w| w.z).fold(f32::MIN, f32::max)
                    } else {
                        pts.iter().map(|w| w.z).fold(f32::MAX, f32::min)
                    };
                }
                Some(((cx, cy, face_z), (hx, hy)))
            };
        let front_measured = measure_housing(&front_pts, false);
        let rear_measured = measure_housing(&rear_pts, true);
        let has_authored_lamps = front_measured.is_some() && rear_measured.is_some();
        let driver_side = graph
            .parts
            .iter()
            .find(|p| p.node == "door_fl")
            .map(|p| {
                let x = p.rest.w_axis.x;
                if x < 0.0 { -1.0 } else { 1.0 }
            })
            .unwrap_or(1.0);
        let primitive = graph
            .materials
            .iter()
            .any(|m| m.name == "rubber_trim" || m.name == "lens_head");
        let sedan_kit = graph
            .materials
            .iter()
            .any(|m| m.name.to_ascii_lowercase().contains("sedan-kit_sedan"));
        let front_hub_z = graph
            .wheels
            .iter()
            .map(|w| w.hub.z)
            .fold(f32::MAX, f32::min);
        let rear_hub_z = graph
            .wheels
            .iter()
            .map(|w| w.hub.z)
            .fold(f32::MIN, f32::max);
        let cabin_front_z = if sedan_kit && rear_hub_z > front_hub_z + 0.5 {
            Some(front_hub_z + 0.28 * (rear_hub_z - front_hub_z))
        } else {
            glass_front_z
        };
        DetailLayout {
            min,
            max,
            half_w,
            len,
            height: max.y - min.y,
            cabin_front_z,
            driver_side,
            primitive,
            emergency: graph.is_emergency(),
            has_authored_lamps,
            rear_lamp_pos: rear_measured.map(|(p, _)| p),
            rear_lamp_half: rear_measured.map(|(_, h)| h),
        }
    }

    fn lamp_y(&self) -> f32 {
        self.min.y + self.height * 0.40
    }

    fn tail_y(&self) -> f32 {
        self.min.y + self.height * 0.43
    }

    fn lamp_x(&self) -> f32 {
        self.half_w * 0.68
    }
}

impl VehicleRenderSet {
    /// Uploads the graph, deduping shared tyre geometry so four wheels cost one
    /// mesh upload but still draw four times. Civilian vehicles get clearcoat
    /// paint, reflective glass, procedural interior/lamp/wheel detail, lamp
    /// flares and a soft contact shadow quad.
    pub fn upload(renderer: &mut Renderer, graph: VehicleGraph, asset_dir: &Path) -> Self {
        let mut mesh_ids: HashMap<(usize, usize), usize> = HashMap::new();
        let mut parts = Vec::with_capacity(graph.parts.len() + 16);
        let mut triangle_count = [0usize; 2];
        let baked_hubs = graph.detect_baked_wheel_hubs();
        for part in &graph.parts {
            let mat = graph.materials.get(part.material);
            // Skip redundant procedural wheel overlays when the GLB body
            // already bakes real tyres into that wheel arch (e.g. `hk_taxi.glb`),
            // preventing bright silver/white discs from clipping through fenders.
            let is_redundant_wheel = part.phase == PartPhase::Spin
                && mat.is_some_and(|m| m.procedural)
                && part
                    .wheel
                    .is_some_and(|corner| baked_hubs[corner.index()].is_some());
            if is_redundant_wheel {
                continue;
            }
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
                tint: mat.map(|m| m.tint()).unwrap_or(Vec3::ONE),
                snow_weight: mat.map(|m| m.snow_weight()).unwrap_or(0.0),
                cast_shadow: true,
            });
        }
        let material_ids: Vec<usize> = graph
            .materials
            .iter()
            .map(|mat| {
                let surface = mat.surface();
                // Surface presets: glossy clearcoated paint, dark reflective
                // glass, polished chrome and matte rubber.
                let (rough, metallic) = match surface {
                    VehicleSurface::Paint => (
                        mat.roughness.clamp(0.14, 0.34),
                        mat.metallic.clamp(0.28, 0.55),
                    ),
                    VehicleSurface::Glass => (0.045, 0.78),
                    VehicleSurface::Chrome => (0.16, 0.95),
                    VehicleSurface::Tyre => (0.92, 0.0),
                    VehicleSurface::Trim | VehicleSurface::Interior => (
                        mat.roughness.clamp(0.45, 0.95),
                        mat.metallic.clamp(0.0, 0.35),
                    ),
                    _ => (mat.roughness.clamp(0.05, 1.0), mat.metallic.clamp(0.0, 1.0)),
                };
                let gpu = if mat.procedural {
                    PbrMaterial::from_dir_or_solid(
                        &renderer.ctx.device,
                        &renderer.ctx.queue,
                        &renderer.mat_layout,
                        None,
                        mat.base_color,
                        rough,
                        metallic,
                    )
                } else if surface == VehicleSurface::Glass {
                    // Uniform dark tinted glazing: solid RGBA albedo (alpha for
                    // blended cabins) plus a very smooth metallic response so
                    // the sky/skyline reflects in the glass.
                    let authored = mat.base_color;
                    let tint = if authored.min_element() > 0.8 {
                        Vec3::new(0.035, 0.060, 0.075)
                    } else {
                        authored.max(Vec3::splat(0.01))
                    };
                    let alpha = if mat.alpha_blend {
                        if mat.base_alpha < 0.95 {
                            mat.base_alpha.clamp(0.28, 0.62)
                        } else {
                            0.45
                        }
                    } else {
                        1.0
                    };
                    let pixel = [
                        (tint.x * 255.0).clamp(0.0, 255.0) as u8,
                        (tint.y * 255.0).clamp(0.0, 255.0) as u8,
                        (tint.z * 255.0).clamp(0.0, 255.0) as u8,
                        (alpha * 255.0).clamp(0.0, 255.0) as u8,
                    ];
                    let mut img = Vec::with_capacity(16);
                    for _ in 0..4 {
                        img.extend_from_slice(&pixel);
                    }
                    let mut m = PbrMaterial::from_rgba_images(
                        &renderer.ctx.device,
                        &renderer.ctx.queue,
                        &renderer.mat_layout,
                        Some((2, 2, img.as_slice())),
                        None,
                        None,
                        tint,
                        rough,
                        metallic,
                    );
                    m.alpha_blend = mat.alpha_blend || alpha < 0.99;
                    m
                } else {
                    // If the GLB embeds its own PBR textures (e.g. the Tokyo
                    // Taxi sedan kit / cyber EV), upload those directly. Paint
                    // drops the packed ORM so the clearcoat base stays uniformly
                    // glossy instead of inheriting noisy packed roughness.
                    let has_embedded = mat.albedo_tex.is_some()
                        || mat.normal_tex.is_some()
                        || mat.orm_tex.is_some()
                        || mat.alpha_blend;
                    if has_embedded {
                        let orm = if surface == VehicleSurface::Paint {
                            None
                        } else {
                            mat.orm_tex
                                .as_ref()
                                .map(|img| (img.width, img.height, img.rgba.as_slice()))
                        };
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
                            orm,
                            mat.base_color,
                            rough,
                            metallic,
                        );
                        m.alpha_blend = mat.alpha_blend;
                        m
                    } else {
                        // Vehicle GLBs carry one palette UV per primitive: every
                        // material samples a single cell of the `<kind>/albedo.png`
                        // atlas and reads a flat authored colour. Bind the atlas as
                        // albedo only and keep the scalar response.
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
                    }
                };
                renderer.add_material(gpu)
            })
            .collect();

        // ---- Procedural detail layer -------------------------------------
        let layout = DetailLayout::from_graph(&graph);
        let detail_civilian = !layout.emergency && layout.cabin_front_z.is_some();
        let mut extra: Vec<RenderPart> = Vec::new();
        let add_extra = |parts: &mut Vec<RenderPart>,
                         tri: &mut [usize; 2],
                         lod: u8,
                         phase: PartPhase,
                         wheel: Option<WheelCorner>,
                         rest: Mat4,
                         mesh_id: usize,
                         material_id: usize,
                         tint: Vec3,
                         snow_weight: f32,
                         cast_shadow: bool,
                         tris: usize| {
            tri[lod as usize] += tris;
            parts.push(RenderPart {
                lod,
                phase,
                wheel,
                rest,
                mesh_id,
                material_id,
                tint,
                snow_weight,
                cast_shadow,
            });
        };

        // Note: the floating `vehicle_contact_shadow` decal quad (previously at
        // y = 0.025, oversized 1.18x/1.08x) is intentionally omitted because it
        // z-fought with the lifted pavement and caught CSM shadow stripes and
        // PBR sheen beneath the tyres. Vehicles already cast real CSM shadows
        // via `cast_shadow: true`.

        // 2) Cabin interior silhouettes (seats, dashboard, steering wheel).
        if detail_civilian {
            let interior_mat =
                upload_solid_material(renderer, Vec3::new(0.052, 0.052, 0.058), 0.86, 0.0);
            let mut g = Geo::default();
            let floor = layout.min.y + layout.height * 0.33;
            let front_z = layout
                .cabin_front_z
                .unwrap_or(layout.min.z + layout.len * 0.32);
            let dash_z = front_z + 0.16;
            let seat_h = (layout.height * 0.30).clamp(0.34, 0.60);
            let seat_x = (layout.half_w * 0.42).max(0.28);
            let seat_w = (layout.half_w * 0.25).clamp(0.17, 0.28);
            // Dashboard slab + centre console.
            g.push_box(
                Vec3::new(0.0, floor + seat_h * 0.56, dash_z),
                Vec3::new(layout.half_w * 0.70, seat_h * 0.16, 0.11),
            );
            g.push_box(
                Vec3::new(0.0, floor + seat_h * 0.28, dash_z + 0.34),
                Vec3::new(0.09, seat_h * 0.22, 0.38),
            );
            // Front bucket seats + headrests.
            for sx in [-seat_x, seat_x] {
                g.push_box(
                    Vec3::new(sx, floor + seat_h * 0.24, dash_z + 0.62),
                    Vec3::new(seat_w, seat_h * 0.16, seat_w * 1.12),
                );
                g.push_box(
                    Vec3::new(sx, floor + seat_h * 0.60, dash_z + 0.62 + seat_w * 0.98),
                    Vec3::new(seat_w, seat_h * 0.34, 0.07),
                );
                g.push_box(
                    Vec3::new(sx, floor + seat_h * 1.0, dash_z + 0.62 + seat_w * 1.0),
                    Vec3::new(seat_w * 0.55, seat_h * 0.13, 0.06),
                );
            }
            // Steering wheel (ring + hub + column) on the driver's side.
            let sw_x = layout.driver_side * seat_x;
            let sw_y = floor + seat_h * 0.74;
            let sw_z = dash_z + 0.30;
            g.push_ring_z(Vec3::new(sw_x, sw_y, sw_z), 0.125, 0.16, 14);
            g.push_box(Vec3::new(sw_x, sw_y, sw_z), Vec3::new(0.045, 0.045, 0.018));
            g.push_box(
                Vec3::new(sw_x, sw_y, sw_z - 0.06),
                Vec3::new(0.024, 0.024, 0.08),
            );
            // Rear bench(es): skipped on cargo vans (tall body, mid length).
            let cargo_van = layout.height > 2.0 && layout.len < 6.0;
            if !cargo_van {
                let mut rear_z = dash_z + 0.62 + seat_w * 1.9 + 0.55;
                let bench_half = (seat_x + seat_w * 0.9).min(layout.half_w * 0.72);
                let mut rows = 0;
                while rows < 3 && rear_z < layout.max.z - 0.85 {
                    g.push_box(
                        Vec3::new(0.0, floor + seat_h * 0.24, rear_z),
                        Vec3::new(bench_half, seat_h * 0.16, seat_w * 0.92),
                    );
                    g.push_box(
                        Vec3::new(0.0, floor + seat_h * 0.60, rear_z + seat_w * 0.82),
                        Vec3::new(bench_half, seat_h * 0.32, 0.07),
                    );
                    rear_z += seat_w * 1.9 + 0.45;
                    rows += 1;
                }
            }
            let tris = g.triangle_count();
            let mesh = upload_geo_mesh(renderer, "vehicle_interior", &g);
            add_extra(
                &mut extra,
                &mut triangle_count,
                0,
                PartPhase::Body,
                None,
                Mat4::IDENTITY,
                mesh,
                interior_mat,
                Vec3::ONE,
                0.0,
                false,
                tris,
            );
        }

        // 3) Trim kit: mirrors, lamp bezels, and body detail for primitive kits.
        let trim_mat = upload_solid_material(renderer, Vec3::new(0.036, 0.037, 0.042), 0.62, 0.18);
        let mut trim_geo = Geo::default();
        let lamp_x = layout.lamp_x();
        let head_y = layout.lamp_y();
        let tail_y = layout.tail_y();
        if detail_civilian {
            // Side mirrors at the A-pillar.
            let mirror_y = layout.min.y + layout.height * 0.60;
            let mirror_z = layout
                .cabin_front_z
                .unwrap_or(layout.min.z + layout.len * 0.3)
                + 0.10;
            for side in [-1.0f32, 1.0] {
                trim_geo.push_box(
                    Vec3::new(side * (layout.half_w + 0.035), mirror_y, mirror_z),
                    Vec3::new(0.035, 0.018, 0.03),
                );
                trim_geo.push_box(
                    Vec3::new(side * (layout.half_w + 0.085), mirror_y, mirror_z - 0.01),
                    Vec3::new(0.045, 0.055, 0.024),
                );
            }
            // Lamp bezels only for kits without authored lamp housings.
            if !layout.has_authored_lamps {
                for side in [-1.0f32, 1.0] {
                    trim_geo.push_box(
                        Vec3::new(side * lamp_x, head_y, layout.min.z - 0.002),
                        Vec3::new(layout.half_w * 0.22, 0.075, 0.012),
                    );
                    trim_geo.push_box(
                        Vec3::new(side * lamp_x, tail_y, layout.max.z + 0.002),
                        Vec3::new(layout.half_w * 0.22, 0.07, 0.012),
                    );
                }
            }
        }
        if layout.primitive && !layout.emergency {
            // Door handles, side skirts and wheel-arch lips for the boxy
            // primitive kits (minibus / delivery van).
            let belt_y = layout.min.y + layout.height * 0.50;
            let handle_z = layout.min.z + layout.len * 0.46;
            for side in [-1.0f32, 1.0] {
                trim_geo.push_box(
                    Vec3::new(side * (layout.half_w + 0.012), belt_y, handle_z),
                    Vec3::new(0.016, 0.022, 0.075),
                );
                trim_geo.push_box(
                    Vec3::new(
                        side * (layout.half_w + 0.01),
                        layout.min.y + layout.height * 0.22,
                        0.0,
                    ),
                    Vec3::new(0.02, 0.055, layout.len * 0.38),
                );
            }
            let wheel_r = graph
                .wheels
                .iter()
                .map(|w| w.radius)
                .fold(0.0f32, f32::max)
                .max(0.2);
            for wheel in &graph.wheels {
                let side = if wheel.hub.x >= 0.0 { 1.0 } else { -1.0 };
                trim_geo.push_arch_x(
                    side * (layout.half_w + 0.005),
                    wheel.hub.y,
                    wheel.hub.z,
                    wheel_r + 0.02,
                    wheel_r + 0.075,
                    0.022,
                    0.20,
                    std::f32::consts::PI - 0.20,
                    8,
                );
            }
        }
        if trim_geo.triangle_count() > 0 {
            let tris = trim_geo.triangle_count();
            let mesh = upload_geo_mesh(renderer, "vehicle_trim", &trim_geo);
            add_extra(
                &mut extra,
                &mut triangle_count,
                0,
                PartPhase::Body,
                None,
                Mat4::IDENTITY,
                mesh,
                trim_mat,
                Vec3::ONE,
                0.0,
                true,
                tris,
            );
        }

        // 4) Emissive head/tail light clusters (+ flush flares on primitive kits).
        if detail_civilian {
            let tail_mat = upload_solid_material(renderer, Vec3::new(0.88, 0.04, 0.03), 0.18, 0.0);
            let mut head_geo = Geo::default();
            let mut tail_geo = Geo::default();
            let (rx, ry, rz) =
                layout
                    .rear_lamp_pos
                    .unwrap_or((lamp_x, tail_y, layout.max.z - 0.006));
            let (rhx, rhy) = layout
                .rear_lamp_half
                .unwrap_or((layout.half_w * 0.18, 0.050));
            for side in [-1.0f32, 1.0] {
                if !layout.has_authored_lamps {
                    let x = side * lamp_x;
                    let z_front = layout.min.z - 0.012;
                    // Twin projector lenses + a thin DRL strip.
                    for dx in [-0.085f32, 0.085] {
                        head_geo.push_cylinder_z(
                            Vec3::new(x + dx, head_y, z_front),
                            0.052,
                            0.012,
                            14,
                        );
                    }
                    head_geo.push_box(
                        Vec3::new(x, head_y - 0.062, z_front + 0.004),
                        Vec3::new(layout.half_w * 0.15, 0.013, 0.010),
                    );
                }
                // Flush saturated-red tail lens recessed inside the housing.
                let tx = side * rx;
                let z_rear = if layout.has_authored_lamps {
                    // Seat just flush on the measured housing face so the lens
                    // tints the sculpted lamp red without protruding past the
                    // rear bumper.
                    rz - 0.004
                } else {
                    rz
                };
                tail_geo.push_box(Vec3::new(tx, ry, z_rear), Vec3::new(rhx, rhy, 0.008));
            }
            if head_geo.triangle_count() > 0 {
                let head_mat =
                    upload_solid_material(renderer, Vec3::new(0.96, 0.93, 0.86), 0.16, 0.0);
                let head_tris = head_geo.triangle_count();
                let head_mesh = upload_geo_mesh(renderer, "vehicle_headlights", &head_geo);
                add_extra(
                    &mut extra,
                    &mut triangle_count,
                    0,
                    PartPhase::Body,
                    None,
                    Mat4::IDENTITY,
                    head_mesh,
                    head_mat,
                    Vec3::new(2.85, 2.66, 2.30),
                    0.0,
                    false,
                    head_tris,
                );
            }
            let tail_tris = tail_geo.triangle_count();
            let tail_mesh = upload_geo_mesh(renderer, "vehicle_taillights", &tail_geo);
            add_extra(
                &mut extra,
                &mut triangle_count,
                0,
                PartPhase::Body,
                None,
                Mat4::IDENTITY,
                tail_mesh,
                tail_mat,
                Vec3::new(2.65, 0.24, 0.14),
                0.0,
                false,
                tail_tris,
            );

            // Soft billboard flares only on primitive kits without sculpted lamp
            // housings, tucked close to the bumper so they never read as
            // protruding pink/red cards.
            if !layout.has_authored_lamps {
                let head_flare_mat = upload_alpha_material(
                    renderer,
                    &flare_rgba(48, [255, 236, 200]),
                    48,
                    Vec3::new(1.0, 0.93, 0.78),
                    0.5,
                );
                let tail_flare_mat = upload_alpha_material(
                    renderer,
                    &flare_rgba(48, [255, 36, 22]),
                    48,
                    Vec3::new(1.0, 0.14, 0.09),
                    0.5,
                );
                let mut head_flare = Geo::default();
                let mut tail_flare = Geo::default();
                let (fh, fw) = (0.24f32, 0.20f32);
                for side in [-1.0f32, 1.0] {
                    let x = side * lamp_x;
                    let zf = layout.min.z - 0.025;
                    head_flare.push_quad_uv(
                        Vec3::new(x - fh, head_y - fw, zf),
                        Vec3::new(x - fh, head_y + fw, zf),
                        Vec3::new(x + fh, head_y + fw, zf),
                        Vec3::new(x + fh, head_y - fw, zf),
                        [0.0, 0.0],
                        [0.0, 1.0],
                        [1.0, 1.0],
                        [1.0, 0.0],
                    );
                    let zr = layout.max.z + 0.020;
                    tail_flare.push_quad_uv(
                        Vec3::new(x + fh, tail_y - fw * 0.65, zr),
                        Vec3::new(x + fh, tail_y + fw * 0.65, zr),
                        Vec3::new(x - fh, tail_y + fw * 0.65, zr),
                        Vec3::new(x - fh, tail_y - fw * 0.65, zr),
                        [0.0, 0.0],
                        [0.0, 1.0],
                        [1.0, 1.0],
                        [1.0, 0.0],
                    );
                }
                let hf_tris = head_flare.triangle_count();
                let hf_mesh = upload_geo_mesh(renderer, "vehicle_head_flares", &head_flare);
                renderer.meshes[hf_mesh].double_sided = false;
                add_extra(
                    &mut extra,
                    &mut triangle_count,
                    0,
                    PartPhase::Body,
                    None,
                    Mat4::IDENTITY,
                    hf_mesh,
                    head_flare_mat,
                    Vec3::new(2.15, 1.95, 1.60),
                    0.0,
                    false,
                    hf_tris,
                );
                let tf_tris = tail_flare.triangle_count();
                let tf_mesh = upload_geo_mesh(renderer, "vehicle_tail_flares", &tail_flare);
                renderer.meshes[tf_mesh].double_sided = false;
                add_extra(
                    &mut extra,
                    &mut triangle_count,
                    0,
                    PartPhase::Body,
                    None,
                    Mat4::IDENTITY,
                    tf_mesh,
                    tail_flare_mat,
                    Vec3::new(2.35, 0.30, 0.18),
                    0.0,
                    false,
                    tf_tris,
                );
            }
        }

        // 5) Rim/spoke overlay for the primitive kits' plain cylinder wheels.
        if layout.primitive && !layout.emergency {
            let rim_mat = upload_solid_material(renderer, Vec3::new(0.62, 0.65, 0.70), 0.24, 0.92);
            let mut rim_mesh: Option<usize> = None;
            for wheel in &graph.wheels {
                if wheel.radius <= 0.05 {
                    continue;
                }
                let half_width = graph
                    .parts
                    .iter()
                    .filter(|p| {
                        p.lod == 0 && p.wheel == Some(wheel.corner) && p.phase == PartPhase::Spin
                    })
                    .flat_map(|p| p.positions.iter())
                    .map(|p| p[0].abs())
                    .fold(0.0f32, f32::max)
                    .max(0.06);
                let tris = build_rim_geo(wheel.radius, half_width, 5, 20).triangle_count();
                let mesh = *rim_mesh.get_or_insert_with(|| {
                    let geo = build_rim_geo(wheel.radius, half_width, 5, 20);
                    upload_geo_mesh(renderer, "vehicle_rim_detail", &geo)
                });
                add_extra(
                    &mut extra,
                    &mut triangle_count,
                    0,
                    PartPhase::Spin,
                    Some(wheel.corner),
                    Mat4::from_translation(wheel.hub),
                    mesh,
                    rim_mat,
                    Vec3::ONE,
                    0.0,
                    false,
                    tris,
                );
            }
        }

        parts.extend(extra);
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
                snow_weight: part.snow_weight,
                cast_shadow: part.cast_shadow,
            });
        }
    }

    /// Light bar, head and tail lamps as HDR local lights, placed from the
    /// authored emissive slots in vehicle model space. Headlights cast a warm
    /// pool ahead of the car; taillights a dim red spill behind.
    pub fn append_lights(&self, base: Mat4, pose: &VehiclePose, out: &mut Vec<LocalLightGpu>) {
        if pose.exploded {
            return;
        }
        let base = base * Mat4::from_rotation_y(MODEL_FORWARD_FIX);
        for slot in &self.graph.lights {
            let (intensity, radius) = match slot.kind {
                LightKind::BeaconRed => (pose.beacon[0] * 6.0, 14.0),
                LightKind::BeaconBlue => (pose.beacon[1] * 6.0, 14.0),
                LightKind::Headlight => (pose.lamps * 4.4, 16.0),
                LightKind::Aux => (pose.lamps * 3.4, 12.0),
                LightKind::Taillight => (pose.lamps * 1.5, 7.0),
            };
            if intensity <= 0.02 {
                continue;
            }
            // Headlights are offset slightly forward of the lens so the warm
            // pool lands on the pavement ahead of the bumper.
            let local = match slot.kind {
                LightKind::Headlight => slot.local + Vec3::new(0.0, 0.0, -0.22),
                LightKind::Taillight => slot.local + Vec3::new(0.0, 0.0, 0.15),
                _ => slot.local,
            };
            let world = base.transform_point3(local);
            let color = slot.color * intensity;
            out.push(LocalLightGpu {
                pos_radius: [world.x, world.y, world.z, radius],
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
    fn civilian_materials_opt_into_clearcoat_and_reflective_glass() {
        for name in ["hk_taxi", "cyber_coupe", "minibus_red", "delivery_van"] {
            let graph = parse(name);
            let paint = graph
                .materials
                .iter()
                .find(|m| m.surface() == VehicleSurface::Paint)
                .unwrap_or_else(|| panic!("{name}: paint material"));
            assert!(
                (paint.clearcoat_weight() - 0.8).abs() < 1e-6,
                "{name}: clearcoat weight {}",
                paint.clearcoat_weight()
            );
            let sw = paint.snow_weight();
            assert!(
                sw < 0.0 && sw >= -0.5,
                "{name}: clearcoat snow_weight {sw} must sit in [-0.5, 0)"
            );
            assert!(
                (sw + 0.5 * paint.clearcoat_weight()).abs() < 1e-6,
                "{name}: snow_weight encodes -0.5 * weight"
            );
            let glass = graph
                .materials
                .iter()
                .find(|m| m.surface() == VehicleSurface::Glass)
                .unwrap_or_else(|| panic!("{name}: glass material"));
            assert_eq!(glass.snow_weight(), 0.0, "{name}: glass is uncoated");
            // No lamp material may opt into the clearcoat range.
            for lamp in graph
                .materials
                .iter()
                .filter(|m| m.surface() == VehicleSurface::Lamp)
            {
                assert_eq!(lamp.snow_weight(), 0.0, "{name}: {}", lamp.name);
            }
        }
        let van = parse("delivery_van");
        assert!(
            van.materials
                .iter()
                .any(|m| m.surface() == VehicleSurface::Chrome)
        );
        assert!(
            van.materials
                .iter()
                .any(|m| m.surface() == VehicleSurface::Tyre)
        );
    }

    #[test]
    fn hk_taxi_wheels_are_synthesized_with_contact_radius() {
        let graph = parse("hk_taxi");
        assert_eq!(graph.wheels.len(), 4, "four wheel pivots");
        for wheel in &graph.wheels {
            assert!(
                wheel.radius > 0.2 && wheel.radius <= wheel.hub.y + 1e-4,
                "{}: radius {} vs hub {}",
                wheel.corner.name(),
                wheel.radius,
                wheel.hub.y
            );
            assert!(
                (wheel.hub.y - wheel.radius).abs() < 0.02,
                "{}: static contact {} != radius {}",
                wheel.corner.name(),
                wheel.hub.y,
                wheel.radius
            );
            let spin = graph
                .part_for(0, &format!("{}_spin", wheel.corner.name()))
                .unwrap_or_else(|| panic!("{}: synthesized spin part", wheel.corner.name()));
            assert_eq!(spin.phase, PartPhase::Spin);
            assert_eq!(spin.wheel, Some(wheel.corner));
            let lowest = spin
                .positions
                .iter()
                .map(|p| spin.rest.transform_point3(Vec3::from(*p)).y)
                .fold(f32::MAX, f32::min);
            assert!(
                lowest.abs() < 0.02,
                "{}: tyre lowest {lowest}",
                wheel.corner.name()
            );
            assert!(spin.indices.len() / 3 > 100, "wheel has detail geometry");
        }
        // Hub Z must snap to the baked tyre contact patches in `taxi_body`, not
        // the drifted empty GLB pivots (-1.265 / +1.495).
        let fl = graph.wheel(WheelCorner::FrontLeft).unwrap();
        let rl = graph.wheel(WheelCorner::RearLeft).unwrap();
        assert!((fl.hub.z - (-1.490)).abs() < 0.03, "FL hub z={}", fl.hub.z);
        assert!((rl.hub.z - 1.270).abs() < 0.03, "RL hub z={}", rl.hub.z);
        // Rear taillight housing must sit flush inside the bumper, not protruding.
        let layout = DetailLayout::from_graph(&graph);
        assert!(layout.has_authored_lamps, "hk_taxi authors lamp housings");
        let (_, _, rz) = layout.rear_lamp_pos.expect("rear lamp housing");
        assert!(
            rz > 2.17 && rz < graph.bounds_max.z - 0.04,
            "rear taillight face z={rz} should sit inside bumper z={}",
            graph.bounds_max.z
        );
    }

    #[test]
    fn lamp_tints_stay_calibrated_below_bloom_blowout() {
        for name in ["minibus_red", "delivery_van", "hk_taxi", "cyber_coupe"] {
            let graph = parse(name);
            let mut saw_head = false;
            let mut saw_tail = false;
            for mat in graph
                .materials
                .iter()
                .filter(|m| m.surface() == VehicleSurface::Lamp)
            {
                let tint = mat.tint();
                assert!(
                    tint.max_element() <= 4.0 + 1e-4,
                    "{name}: {} tint {tint} exceeds bloom-safe cap",
                    mat.name
                );
                let lower = mat.name.to_ascii_lowercase();
                if lower.contains("head") {
                    saw_head = true;
                    assert!(
                        tint.x >= tint.z,
                        "{name}: {} should stay warm white: {tint}",
                        mat.name
                    );
                }
                if lower.contains("tail") || lower.contains("brake") {
                    saw_tail = true;
                    assert!(
                        tint.x > tint.y * 2.0 && tint.x > tint.z * 2.0,
                        "{name}: {} should stay red: {tint}",
                        mat.name
                    );
                }
            }
            // The primitive kits author separate head/tail materials; the
            // converted kits bake lamps into one emissive material, which is
            // covered by the slot test below.
            if name == "minibus_red" || name == "delivery_van" {
                assert!(saw_head && saw_tail, "{name}: lamp material slots");
            }
            // Combined emissive lens material stays warm (never blue-white).
            if let Some(lens) = graph
                .materials
                .iter()
                .find(|m| m.surface() == VehicleSurface::Lamp && m.name.contains("emissive"))
            {
                let tint = lens.tint();
                assert!(
                    tint.max_element() <= 4.0 + 1e-4 && tint.x >= tint.z,
                    "{name}: combined lens tint {tint}"
                );
            }
        }
    }

    #[test]
    fn civilian_lamp_slots_skip_beacons_and_sit_at_lamp_height() {
        for name in ["minibus_red", "delivery_van", "hk_taxi", "cyber_coupe"] {
            let graph = parse(name);
            assert!(
                !graph.lights.iter().any(|light| matches!(
                    light.kind,
                    LightKind::BeaconRed | LightKind::BeaconBlue
                )),
                "{name}: civilian vehicle must not carry a roof beacon slot"
            );
            assert_eq!(
                graph
                    .lights
                    .iter()
                    .filter(|light| light.kind == LightKind::Headlight)
                    .count(),
                2,
                "{name}: two headlight slots"
            );
            assert_eq!(
                graph
                    .lights
                    .iter()
                    .filter(|light| light.kind == LightKind::Taillight)
                    .count(),
                2,
                "{name}: two taillight slots"
            );
            for light in &graph.lights {
                let front = light.local.z < (graph.bounds_min.z + graph.bounds_max.z) * 0.5;
                match light.kind {
                    LightKind::Headlight => assert!(front, "{name}: headlight at rear"),
                    LightKind::Taillight => assert!(!front, "{name}: taillight at front"),
                    _ => {}
                }
            }
        }
    }

    #[test]
    fn procedural_rim_stays_inside_the_tyre_radius() {
        let radius = 0.32;
        let half_width = 0.11;
        let rim = build_rim_geo(radius, half_width, 5, 20);
        assert!(rim.triangle_count() > 100, "rim has spoke/hub detail");
        let max_r = rim
            .pos
            .iter()
            .map(|p| (p[1] * p[1] + p[2] * p[2]).sqrt())
            .fold(0.0f32, f32::max);
        assert!(max_r <= radius + 1e-4, "rim {max_r} > tyre {radius}");
        let tyre = build_tyre_geo(radius, half_width, 24);
        let max_y = tyre.pos.iter().map(|p| p[1]).fold(0.0f32, f32::max);
        assert!((max_y - radius).abs() < 1e-4, "tyre radius {max_y}");
    }

    #[test]
    fn contact_shadow_and_flare_textures_have_soft_alpha_falloff() {
        let shadow = contact_shadow_rgba(32);
        assert_eq!(shadow.len(), 32 * 32 * 4);
        // Corner alpha ~0, centre alpha > 0.4.
        let corner = shadow[3];
        let center = shadow[((16 * 32) + 16) * 4 + 3];
        assert!(corner < 8, "shadow corner alpha {corner}");
        assert!(center > 100, "shadow centre alpha {center}");
        let flare = flare_rgba(32, [255, 230, 190]);
        assert_eq!(flare.len(), 32 * 32 * 4);
        let flare_corner = flare[3];
        let flare_center = flare[((16 * 32) + 16) * 4 + 3];
        assert!(flare_corner < 8);
        assert!(flare_center > 100);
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
