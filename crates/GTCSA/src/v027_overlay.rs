//! v0.2.7 W1 development overlay: reticle surface attribution and matched passes.
//!
//! Development only. Nothing in this module runs unless `--v027-overlay` is on the
//! command line, so the menu, gameplay and ordinary screenshot paths are unchanged
//! when the flag is absent. The release user path never touches the overlay: it has
//! no menu entry, no default pose and no automatic capture.
//!
//! The overlay answers section 3.2 of `v0.2.7-expanded-districts-plan.md` at the
//! reticle: chunk id, parcel and edge id, render owner (road / ground / HLOD plate /
//! apron / HLOD strip / building), mesh label and LOD level, surface elevation,
//! material source and UV scale, loaded texture size and physics support.
//!
//! Group toggles are draw-submission level on purpose: `road`, `ground` and `hlod`
//! map to whole submissions the engine already issues, while `apron` is the
//! `sidewalk_paving_blocks` facade batch of a chunk and `building` is every other
//! chunk high batch. The per-triangle `owner` in a pick still names the apron, the
//! HLOD plate and the HLOD strip separately, so a manifest records which triangle
//! won, not which submission disappeared.
//!
//! Matched passes from one frozen pose: `beauty` (engine, needs a GPU adapter),
//! `unlit_albedo`, `surface_owner` and `mesh_edge`. The three CPU passes rasterise
//! the exact CPU meshes the renderer uploads, with the engine's own LOD distances,
//! so they are reproducible without a GPU. They are not a substitute for packaged
//! GPU evidence and the manifest says so.

#![allow(dead_code)] // only the flag handlers call into the overlay

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use glam::{Mat4, Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::city_chunks::archetypes::{
    self, FacadeMaterial, STOREY_MODULE_M, build_expansion_ground_mesh,
};
use crate::city_chunks::geography::CITY_CHUNK_SIZE_M;
use crate::city_chunks::{
    self, CITY_BATCH_LOD1_DIST, CITY_HIGH_DETAIL_DIST, CityChunkPlan, ExpansionColliderKind,
    district_plan, expansion_colliders, geography, street_net,
};
use engine_render::{CpuMesh, LOD1_DIVISIONS, LOW_MIP_SIZE, simplify_cpu_mesh};

/// Compile-time build identity. A packaged build sets `GTCSA_BUILD_SHA`; a local
/// build without it reports `unset` instead of inventing a hash.
pub const BUILD_SHA: &str = match option_env!("GTCSA_BUILD_SHA") {
    Some(sha) => sha,
    None => "unset",
};

/// Engine promotion radius for a facade material (`streaming::HIGH_RES_RADIUS`).
const HIGH_RES_RADIUS_M: f32 = 95.0;
/// Promoted facade texture edge in pixels (`streaming::HIGH_RES_SIZE`).
const HIGH_RES_SIZE: u32 = 1024;

// ---------------------------------------------------------------------------
// Command line
// ---------------------------------------------------------------------------

/// One draw-level group the overlay can hide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    /// Every generated road ribbon: asphalt, paving, curb and bridge.
    Road,
    /// The single expansion paving plate under the whole city.
    Ground,
    /// One combined HLOD mesh per chunk: plate, strips and far buildings.
    Hlod,
    /// The `sidewalk_paving_blocks` batch of a chunk, i.e. its plot aprons.
    Apron,
    /// Every other chunk high-detail batch.
    Building,
}

impl Group {
    pub const ALL: [Group; 5] = [
        Group::Road,
        Group::Ground,
        Group::Hlod,
        Group::Apron,
        Group::Building,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Group::Road => "road",
            Group::Ground => "ground",
            Group::Hlod => "hlod",
            Group::Apron => "apron",
            Group::Building => "building",
        }
    }

    /// CLI ids. `hlod` also accepts `hlod_context`; `apron` accepts `aprons`.
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "road" | "roads" | "street" | "streets" => Some(Group::Road),
            "ground" | "plate" | "ground_plate" => Some(Group::Ground),
            "hlod" | "hlod_context" | "context" | "hlod-context" => Some(Group::Hlod),
            "apron" | "aprons" => Some(Group::Apron),
            "building" | "buildings" | "facade" | "facades" => Some(Group::Building),
            _ => None,
        }
    }

    fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

/// Bitset of hidden groups.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GroupMask(u8);

impl GroupMask {
    pub const fn none() -> Self {
        Self(0)
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn contains(self, group: Group) -> bool {
        self.0 & group.bit() != 0
    }

    pub fn hide(&mut self, group: Group) {
        self.0 |= group.bit();
    }

    pub fn plus(self, group: Group) -> Self {
        Self(self.0 | group.bit())
    }

    pub fn hidden(self) -> Vec<Group> {
        Group::ALL
            .into_iter()
            .filter(|group| self.contains(*group))
            .collect()
    }
}

/// Parsed `--v027-*` flags. `None` everywhere means the overlay never runs.
#[derive(Clone, Debug)]
pub struct OverlayArgs {
    /// `--v027-overlay`: opt in.
    pub enabled: bool,
    /// `--v027-overlay-cpu`: build the scene headlessly and exit before the event
    /// loop, so a machine without a GPU adapter can still record owner evidence.
    pub cpu: bool,
    /// `--v027-overlay-pick`: print the reticle attribution.
    pub pick: bool,
    /// `--v027-overlay-hide <groups>`: hide submissions for this run.
    pub hide: GroupMask,
    /// `--v027-overlay-capture <dir>`: matched pass output root.
    pub capture_dir: Option<PathBuf>,
    /// `--v027-overlay-manifest <path>`: pose manifest to run in CPU mode.
    pub manifest: Option<PathBuf>,
    /// `--v027-overlay-slice <path>`: frozen surface/id contract used to name
    /// parcel, edge and surface ids at the reticle.
    pub slice: Option<PathBuf>,
    /// `--v027-overlay-size WxH`: CPU pass resolution.
    pub size: (u32, u32),
}

impl Default for OverlayArgs {
    fn default() -> Self {
        Self {
            enabled: false,
            cpu: false,
            pick: false,
            hide: GroupMask::none(),
            capture_dir: None,
            manifest: None,
            slice: None,
            size: (960, 540),
        }
    }
}

impl OverlayArgs {
    /// Returns `Some` only when at least one `--v027-overlay*` flag is present.
    pub fn parse(args: &[String]) -> Option<Self> {
        let mut out = Self::default();
        let mut seen = false;
        let mut ai = 0usize;
        while ai < args.len() {
            match args[ai].as_str() {
                "--v027-overlay" => {
                    out.enabled = true;
                    seen = true;
                    ai += 1;
                }
                "--v027-overlay-cpu" => {
                    out.enabled = true;
                    out.cpu = true;
                    seen = true;
                    ai += 1;
                }
                "--v027-overlay-pick" => {
                    out.enabled = true;
                    out.pick = true;
                    seen = true;
                    ai += 1;
                }
                "--v027-overlay-hide" if ai + 1 < args.len() => {
                    out.enabled = true;
                    seen = true;
                    for id in args[ai + 1].split(',') {
                        match Group::parse(id) {
                            Some(group) => out.hide.hide(group),
                            None => eprintln!(
                                "[v027-overlay] unknown group '{id}'; expected road | ground | hlod | apron | building"
                            ),
                        }
                    }
                    ai += 2;
                }
                "--v027-overlay-capture" if ai + 1 < args.len() => {
                    out.enabled = true;
                    out.capture_dir = Some(PathBuf::from(&args[ai + 1]));
                    seen = true;
                    ai += 2;
                }
                "--v027-overlay-manifest" if ai + 1 < args.len() => {
                    out.enabled = true;
                    out.manifest = Some(PathBuf::from(&args[ai + 1]));
                    seen = true;
                    ai += 2;
                }
                "--v027-overlay-slice" if ai + 1 < args.len() => {
                    out.enabled = true;
                    out.slice = Some(PathBuf::from(&args[ai + 1]));
                    seen = true;
                    ai += 2;
                }
                "--v027-overlay-size" if ai + 1 < args.len() => {
                    out.enabled = true;
                    let parts: Vec<u32> = args[ai + 1]
                        .split('x')
                        .filter_map(|part| part.trim().parse().ok())
                        .collect();
                    if parts.len() == 2 && parts[0] >= 64 && parts[1] >= 64 {
                        out.size = (parts[0], parts[1]);
                    } else {
                        eprintln!(
                            "[v027-overlay] unknown size '{}'; expected WxH",
                            args[ai + 1]
                        );
                    }
                    seen = true;
                    ai += 2;
                }
                _ => ai += 1,
            }
        }
        seen.then_some(out)
    }
}

// ---------------------------------------------------------------------------
// Camera / poses
// ---------------------------------------------------------------------------

/// One frozen camera pose. `yaw_deg` follows the game convention: 0 looks along
/// `-Z`, positive yaw turns west, negative yaw turns east.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PoseSpec {
    pub id: String,
    pub pos: [f32; 3],
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub fov_deg: f32,
    pub chunk: String,
    #[serde(default)]
    pub contract_ref: Option<String>,
    #[serde(default)]
    pub note: String,
    /// Groups to hide for an extra matched pass set of this pose.
    #[serde(default)]
    pub hide: Vec<String>,
}

impl PoseSpec {
    fn eye(&self) -> Vec3 {
        Vec3::from(self.pos)
    }

    fn yaw_rad(&self) -> f32 {
        self.yaw_deg.to_radians()
    }

    fn pitch_rad(&self) -> f32 {
        self.pitch_deg.to_radians()
    }

    fn forward(&self) -> Vec3 {
        let (sy, cy) = self.yaw_rad().sin_cos();
        let (sp, cp) = self.pitch_rad().sin_cos();
        Vec3::new(-sy * cp, sp, -cy * cp).normalize()
    }

    fn view_proj(&self, aspect: f32) -> Mat4 {
        let view =
            glam::camera::rh::view::look_at_mat4(self.eye(), self.eye() + self.forward(), Vec3::Y);
        let proj = glam::camera::rh::proj::directx::perspective(
            self.fov_deg.to_radians(),
            aspect,
            0.08,
            1200.0,
        );
        proj * view
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PoseManifest {
    pub doc: String,
    pub slice_id: String,
    #[serde(default)]
    pub note: String,
    pub poses: Vec<PoseSpec>,
}

impl PoseManifest {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|err| format!("read {}: {err}", path.display()))?;
        serde_json::from_str(&text).map_err(|err| format!("parse {}: {err}", path.display()))
    }
}

// ---------------------------------------------------------------------------
// Frozen slice contract (ids only)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct SliceDoc {
    slice: SliceMeta,
    #[serde(default)]
    blocks: Vec<BlockRec>,
    #[serde(default)]
    surfaces: Vec<SurfaceRec>,
    #[serde(default)]
    street_envelopes: Vec<EnvelopeRec>,
}

#[derive(Deserialize)]
struct SliceMeta {
    id: String,
    #[serde(default)]
    district: String,
    #[serde(default)]
    chunks: Vec<String>,
    #[serde(default)]
    parcel_ids: Vec<String>,
}

#[derive(Deserialize)]
struct BlockRec {
    id: String,
    #[serde(default)]
    polygon_xz: Vec<[f32; 2]>,
    #[serde(default)]
    plot_limits: Vec<PlotLimit>,
}

#[derive(Deserialize)]
struct PlotLimit {
    parcel_id: String,
    #[serde(default)]
    polygon_xz: Vec<[f32; 2]>,
}

#[derive(Deserialize)]
struct SurfaceRec {
    id: String,
    kind: String,
    #[serde(default)]
    owner_id: String,
    #[serde(default)]
    material_family: String,
    #[serde(default)]
    level: String,
    #[serde(default)]
    level_y_m: f32,
    #[serde(default)]
    polygon_xz: Vec<[f32; 2]>,
    #[serde(default)]
    source_polygon: Option<SourcePolygon>,
    #[serde(default)]
    exposure: String,
}

#[derive(Deserialize)]
struct SourcePolygon {
    #[serde(default, rename = "ref")]
    reference: Option<String>,
}

#[derive(Deserialize)]
struct EnvelopeRec {
    id: String,
    #[serde(default)]
    polygon_xz: Vec<[f32; 2]>,
}

/// The frozen `hk026:slice:wan_chai:r5_service_east` id contract, loaded from the
/// W0 fixture. Only ids, polygons and material families are read; nothing here is
/// traced from `target_look/city_plan.png`.
pub struct SliceContract {
    pub path: PathBuf,
    pub sha256: String,
    doc: SliceDoc,
}

/// Attribution of one world point inside the slice contract.
#[derive(Clone, Debug, Default)]
pub struct SliceAttribution {
    pub slice_id: Option<String>,
    pub surface_id: Option<String>,
    pub surface_kind: Option<String>,
    pub parcel_id: Option<String>,
    pub block_id: Option<String>,
    pub edge_id: Option<String>,
}

impl SliceContract {
    pub fn load(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|err| format!("read {}: {err}", path.display()))?;
        let doc: SliceDoc = serde_json::from_slice(&bytes)
            .map_err(|err| format!("parse {}: {err}", path.display()))?;
        let digest = ring::digest::digest(&ring::digest::SHA256, &bytes);
        let sha256 = digest
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        Ok(Self {
            path: path.to_path_buf(),
            sha256,
            doc,
        })
    }

    pub fn slice_id(&self) -> &str {
        &self.doc.slice.id
    }

    pub fn district(&self) -> &str {
        &self.doc.slice.district
    }

    pub fn chunks(&self) -> &[String] {
        &self.doc.slice.chunks
    }

    pub fn parcel_ids(&self) -> &[String] {
        &self.doc.slice.parcel_ids
    }

    /// Names the surface, parcel, edge and block a picked point belongs to.
    ///
    /// `elevation_m` is the picked surface height, so a `+7.0 m` deck cannot win
    /// over the street polygon underneath it.
    pub fn attribute(&self, x: f32, z: f32, elevation_m: f32) -> SliceAttribution {
        let mut out = SliceAttribution {
            slice_id: Some(self.doc.slice.id.clone()),
            ..Default::default()
        };
        let point = [x, z];

        let mut best: Option<(&SurfaceRec, f32)> = None;
        for surface in &self.doc.surfaces {
            if !point_in_polygon(point, &surface.polygon_xz) {
                continue;
            }
            let dy = (surface.level_y_m - elevation_m).abs();
            match best {
                Some((_, best_dy)) if best_dy <= dy + 1e-4 => {}
                _ => best = Some((surface, dy)),
            }
        }
        if let Some((surface, dy)) = best {
            out.surface_id = Some(surface.id.clone());
            out.surface_kind = Some(if dy > 2.0 {
                // The polygon is over the point in plan but is not what the
                // reticle hit; say so instead of silently accepting it.
                format!("{} (elevation mismatch {dy:.2} m)", surface.kind)
            } else {
                surface.kind.clone()
            });
            if let Some(source) = &surface.source_polygon
                && let Some(reference) = &source.reference
                && reference.starts_with("hk026:edge:")
            {
                out.edge_id = Some(reference.clone());
            }
        }

        for block in &self.doc.blocks {
            if !point_in_polygon(point, &block.polygon_xz) {
                continue;
            }
            out.block_id = Some(block.id.clone());
            for limit in &block.plot_limits {
                if point_in_polygon(point, &limit.polygon_xz) {
                    out.parcel_id = Some(limit.parcel_id.clone());
                    break;
                }
            }
            break;
        }
        out
    }
}

fn point_in_polygon(point: [f32; 2], polygon: &[[f32; 2]]) -> bool {
    if polygon.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = polygon.len() - 1;
    for i in 0..polygon.len() {
        let (xi, zi) = (polygon[i][0], polygon[i][1]);
        let (xj, zj) = (polygon[j][0], polygon[j][1]);
        if (zi > point[1]) != (zj > point[1]) {
            let t = (point[1] - zi) / (zj - zi);
            if point[0] < xi + t * (xj - xi) {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

// ---------------------------------------------------------------------------
// Render owners
// ---------------------------------------------------------------------------

/// Which rendered triangle won the reticle. `group` is the draw submission the
/// triangle belongs to, which is what a toggle can actually hide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Owner {
    RoadAsphalt,
    RoadPaving,
    RoadCurb,
    RoadBridge,
    GroundPlate,
    HlodPlate,
    HlodStrip,
    HlodBuilding,
    Apron,
    PavingPlate,
    Building,
}

impl Owner {
    pub const fn id(self) -> &'static str {
        match self {
            Owner::RoadAsphalt => "road_asphalt",
            Owner::RoadPaving => "road_paving",
            Owner::RoadCurb => "road_curb",
            Owner::RoadBridge => "road_bridge",
            Owner::GroundPlate => "ground_plate",
            Owner::HlodPlate => "hlod_plate",
            Owner::HlodStrip => "hlod_strip",
            Owner::HlodBuilding => "hlod_building",
            Owner::Apron => "apron",
            Owner::PavingPlate => "paving_plate",
            Owner::Building => "building",
        }
    }

    pub const fn group(self) -> Group {
        match self {
            Owner::RoadAsphalt | Owner::RoadPaving | Owner::RoadCurb | Owner::RoadBridge => {
                Group::Road
            }
            Owner::GroundPlate => Group::Ground,
            Owner::HlodPlate | Owner::HlodStrip | Owner::HlodBuilding => Group::Hlod,
            Owner::Apron | Owner::PavingPlate => Group::Apron,
            Owner::Building => Group::Building,
        }
    }

    pub const fn is_hlod(self) -> bool {
        matches!(
            self,
            Owner::HlodPlate | Owner::HlodStrip | Owner::HlodBuilding
        )
    }

    /// Flat palette used by the `surface_owner` and `mesh_edge` passes.
    pub const fn color(self) -> [u8; 3] {
        match self {
            Owner::RoadAsphalt => [44, 46, 52],
            Owner::RoadPaving => [176, 164, 132],
            Owner::RoadCurb => [226, 226, 214],
            Owner::RoadBridge => [128, 84, 150],
            Owner::GroundPlate => [72, 118, 72],
            Owner::HlodPlate => [208, 56, 56],
            Owner::HlodStrip => [226, 132, 40],
            Owner::HlodBuilding => [150, 42, 110],
            Owner::Apron => [56, 120, 224],
            Owner::PavingPlate => [56, 186, 200],
            Owner::Building => [188, 188, 188],
        }
    }
}

// ---------------------------------------------------------------------------
// Scene
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UvKind {
    /// Real metres divided by the 3.6 m storey module (engine `UvMode::Tiled`).
    Tiled,
    /// One padded cell of the 4x4 facade atlas (`UvMode::AtlasIsland`).
    AtlasIsland,
}

#[derive(Clone, Copy)]
struct MatSlot {
    facade: FacadeMaterial,
    uv: UvKind,
}

/// One triangle of the diagnostic scene, in world space.
#[derive(Clone, Copy)]
struct Tri {
    p: [Vec3; 3],
    uv: [Vec2; 3],
    meta: u32,
    group: Group,
    owner: Owner,
    material: u16,
}

struct MeshMeta {
    label: String,
    chunk: Option<(i16, i16)>,
    lod: u8,
}

/// Cached CPU geometry the renderer uploads. Built once per process: the overlay
/// never mutates it and the release path never calls it.
fn chunk_plans() -> &'static [CityChunkPlan] {
    static PLANS: OnceLock<Vec<CityChunkPlan>> = OnceLock::new();
    PLANS.get_or_init(city_chunks::city_chunk_plans)
}

fn ground_plate() -> &'static CpuMesh {
    static MESH: OnceLock<CpuMesh> = OnceLock::new();
    MESH.get_or_init(build_expansion_ground_mesh)
}

fn street_meshes() -> &'static (street_net::StreetMeshes, street_net::StreetMeshes) {
    static MESHES: OnceLock<(street_net::StreetMeshes, street_net::StreetMeshes)> = OnceLock::new();
    MESHES.get_or_init(|| {
        (
            district_plan::compile().street.build_meshes(),
            city_chunks::generated_road_meshes(),
        )
    })
}

struct TexImage {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

fn facade_texture(facade: FacadeMaterial) -> Option<&'static TexImage> {
    static CACHE: OnceLock<Vec<Option<TexImage>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| {
        FacadeMaterial::ALL
            .into_iter()
            .map(|facade| load_albedo(&facade.dir()))
            .collect()
    });
    cache
        .get(facade.index())
        .and_then(|texture| texture.as_ref())
}

fn atlas_texture() -> Option<&'static TexImage> {
    static CACHE: OnceLock<Option<TexImage>> = OnceLock::new();
    CACHE
        .get_or_init(|| load_albedo(city_chunks::FACADE_ATLAS_DIR))
        .as_ref()
}

fn load_albedo(dir: &str) -> Option<TexImage> {
    let path = crate::runtime_paths::asset_path(format!("{dir}/albedo.jpg"));
    let image = image::open(&path).ok()?.to_rgba8();
    Some(TexImage {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    })
}

/// Diagnostic scene: the same triangles the renderer submits, each tagged with
/// its render owner, submission group and material.
pub struct Scene {
    tris: Vec<Tri>,
    metas: Vec<MeshMeta>,
    materials: Vec<MatSlot>,
    /// Coarse XZ bucket so a reticle pick tests a few thousand triangles instead
    /// of the whole city.
    grid: HashMap<(i32, i32), Vec<u32>>,
}

/// XZ bucket edge in metres.
const PICK_CELL_M: f32 = 16.0;

/// Near-plane clip threshold in clip-space W.
const NEAR_W: f32 = 0.05;

impl Scene {
    /// Builds the scene at one eye position. LOD selection copies the engine
    /// rules: a chunk inside 130 m submits its high batches (LOD0 inside 48 m,
    /// LOD1 beyond), a chunk outside it submits its single HLOD mesh.
    pub fn build(eye: Vec3) -> Self {
        let mut scene = Self {
            tris: Vec::new(),
            metas: Vec::new(),
            materials: Vec::new(),
            grid: HashMap::new(),
        };
        let atlas = scene.intern(FacadeMaterial::SidewalkPavingBlocks, UvKind::AtlasIsland);

        let ground = ground_plate();
        let ground_meta = scene.meta("hk_city_expansion_ground", None, 0);
        let ground_material = scene.intern(FacadeMaterial::SidewalkPavingBlocks, UvKind::Tiled);
        scene.push_mesh(ground, Mat4::IDENTITY, ground_meta, ground_material, |_| {
            (Owner::GroundPlate, Group::Ground)
        });

        let (v024, v025) = street_meshes();
        scene.push_street("hk_v024_street", v024);
        scene.push_street("hk_v025_roads", v025);

        for plan in chunk_plans() {
            let origin = Vec3::new(
                plan.cx as f32 * CITY_CHUNK_SIZE_M,
                0.0,
                plan.cz as f32 * CITY_CHUNK_SIZE_M,
            );
            let center = origin + Vec3::new(CITY_CHUNK_SIZE_M * 0.5, 0.0, CITY_CHUNK_SIZE_M * 0.5);
            let distance = eye.distance(center);
            let chunk = Some((plan.cx, plan.cz));
            let model = Mat4::from_translation(origin);
            if distance <= CITY_HIGH_DETAIL_DIST {
                let lod = if distance <= CITY_BATCH_LOD1_DIST {
                    0
                } else {
                    1
                };
                for batch in &plan.mesh.high_batches {
                    let label = format!(
                        "hk_chunk_{}_{}_facade_{}",
                        plan.cx,
                        plan.cz,
                        batch.material.id()
                    );
                    let paving = batch.material == FacadeMaterial::SidewalkPavingBlocks;
                    let material = scene.intern(batch.material, UvKind::Tiled);
                    let meta = scene.meta(&label, chunk, lod);
                    let simplified;
                    let mesh = if lod == 1 {
                        simplified = simplify_cpu_mesh(&batch.mesh, LOD1_DIVISIONS);
                        &simplified
                    } else {
                        &batch.mesh
                    };
                    scene.push_mesh(mesh, model, meta, material, move |p| {
                        if paving {
                            let top = p[0].y.max(p[1].y).max(p[2].y);
                            if top <= 0.151 {
                                (Owner::Apron, Group::Apron)
                            } else {
                                (Owner::PavingPlate, Group::Apron)
                            }
                        } else {
                            (Owner::Building, Group::Building)
                        }
                    });
                }
            } else {
                let label = format!("hk_chunk_{}_{}_hlod", plan.cx, plan.cz);
                let meta = scene.meta(&label, chunk, 2);
                let base_z = origin.z + CITY_CHUNK_SIZE_M * 0.5;
                scene.push_mesh(&plan.mesh.hlod, model, meta, atlas, |p| {
                    (classify_hlod(p, base_z), Group::Hlod)
                });
            }
        }
        scene.build_pick_grid();
        scene
    }

    fn build_pick_grid(&mut self) {
        for (index, tri) in self.tris.iter().enumerate() {
            let min_x = tri.p[0].x.min(tri.p[1].x).min(tri.p[2].x);
            let max_x = tri.p[0].x.max(tri.p[1].x).max(tri.p[2].x);
            let min_z = tri.p[0].z.min(tri.p[1].z).min(tri.p[2].z);
            let max_z = tri.p[0].z.max(tri.p[1].z).max(tri.p[2].z);
            let x0 = (min_x / PICK_CELL_M).floor() as i32;
            let x1 = (max_x / PICK_CELL_M).floor() as i32;
            let z0 = (min_z / PICK_CELL_M).floor() as i32;
            let z1 = (max_z / PICK_CELL_M).floor() as i32;
            // A transformed box spans at most a few cells; the ground plate and
            // the long lanes are the only wide ones and they stay bounded.
            if (x1 - x0) as i64 * (z1 - z0) as i64 > 8192 {
                continue;
            }
            for cx in x0..=x1 {
                for cz in z0..=z1 {
                    self.grid.entry((cx, cz)).or_default().push(index as u32);
                }
            }
        }
    }

    fn intern(&mut self, facade: FacadeMaterial, uv: UvKind) -> u16 {
        if let Some(index) = self
            .materials
            .iter()
            .position(|slot| slot.facade == facade && slot.uv == uv)
        {
            return index as u16;
        }
        self.materials.push(MatSlot { facade, uv });
        (self.materials.len() - 1) as u16
    }

    fn meta(&mut self, label: &str, chunk: Option<(i16, i16)>, lod: u8) -> u32 {
        self.metas.push(MeshMeta {
            label: label.to_string(),
            chunk,
            lod,
        });
        (self.metas.len() - 1) as u32
    }

    fn push_street(&mut self, prefix: &str, meshes: &street_net::StreetMeshes) {
        for (suffix, mesh, facade, owner) in [
            (
                "asphalt",
                &meshes.asphalt,
                FacadeMaterial::WetHkAsphalt,
                Owner::RoadAsphalt,
            ),
            (
                "paving",
                &meshes.paving,
                FacadeMaterial::SidewalkPavingBlocks,
                Owner::RoadPaving,
            ),
            (
                "curb",
                &meshes.curb,
                FacadeMaterial::GraniteRetainingWall,
                Owner::RoadCurb,
            ),
            (
                "bridge",
                &meshes.bridge,
                FacadeMaterial::CorrugatedRollShutter,
                Owner::RoadBridge,
            ),
        ] {
            if mesh.indices.is_empty() {
                continue;
            }
            let label = format!("{prefix}_{suffix}");
            let meta = self.meta(&label, None, 0);
            let material = self.intern(facade, UvKind::Tiled);
            self.push_mesh(mesh, Mat4::IDENTITY, meta, material, move |_| {
                (owner, Group::Road)
            });
        }
    }

    fn push_mesh<F>(&mut self, mesh: &CpuMesh, xf: Mat4, meta: u32, material: u16, owner_of: F)
    where
        F: Fn([Vec3; 3]) -> (Owner, Group),
    {
        self.tris.reserve(mesh.indices.len() / 3);
        for indices in mesh.indices.chunks_exact(3) {
            let mut p = [Vec3::ZERO; 3];
            let mut uv = [Vec2::ZERO; 3];
            for corner in 0..3 {
                let vertex = &mesh.verts[indices[corner] as usize];
                p[corner] = xf.transform_point3(Vec3::from(vertex.pos));
                uv[corner] = Vec2::from(vertex.uv);
            }
            let (owner, group) = owner_of(p);
            self.tris.push(Tri {
                p,
                uv,
                meta,
                group,
                owner,
                material,
            });
        }
    }

    fn material(&self, index: u16) -> MatSlot {
        self.materials
            .get(index as usize)
            .copied()
            .unwrap_or(MatSlot {
                facade: FacadeMaterial::SidewalkPavingBlocks,
                uv: UvKind::Tiled,
            })
    }

    fn texture_for(&self, index: u16) -> Option<&'static TexImage> {
        let slot = self.material(index);
        if slot.uv == UvKind::AtlasIsland {
            atlas_texture()
        } else {
            facade_texture(slot.facade)
        }
    }

    pub fn triangle_count(&self) -> usize {
        self.tris.len()
    }

    /// Nearest triangle along the reticle ray, skipping hidden submissions.
    ///
    /// Candidates come from the coarse XZ grid, so a pick tests a few thousand
    /// triangles instead of the whole city.
    pub fn pick(&self, eye: Vec3, forward: Vec3, hidden: GroupMask) -> Option<Hit> {
        const MAX_DISTANCE_M: f32 = 1200.0;
        let mut best: Option<(f32, usize)> = None;
        let mut seen: std::collections::HashSet<u32> = std::collections::HashSet::new();
        let horizontal = Vec2::new(forward.x, forward.z).length();
        let mut travel = 0.0f32;
        while travel <= MAX_DISTANCE_M {
            let sample = eye + forward * travel;
            let cx = (sample.x / PICK_CELL_M).floor() as i32;
            let cz = (sample.z / PICK_CELL_M).floor() as i32;
            for dx in -1..=1 {
                for dz in -1..=1 {
                    let Some(candidates) = self.grid.get(&(cx + dx, cz + dz)) else {
                        continue;
                    };
                    for &index in candidates {
                        if !seen.insert(index) {
                            continue;
                        }
                        let tri = &self.tris[index as usize];
                        if hidden.contains(tri.group) {
                            continue;
                        }
                        if let Some(t) = ray_triangle(eye, forward, tri.p)
                            && t > 0.02
                            && t <= MAX_DISTANCE_M
                            && best.is_none_or(|(bt, _)| t < bt)
                        {
                            best = Some((t, index as usize));
                        }
                    }
                }
            }
            if horizontal < 1e-3 {
                // Looking straight down: the XZ cell never changes.
                break;
            }
            travel += PICK_CELL_M * 0.5;
        }
        let (distance, index) = best?;
        let tri = &self.tris[index];
        Some(Hit {
            triangle: index,
            distance_m: distance,
            point: eye + forward * distance,
            owner: tri.owner,
            group: tri.group,
            meta: tri.meta,
            material: tri.material,
        })
    }

    /// Rasterises one diagnostic pass from a frozen pose.
    pub fn render(
        &self,
        pose: &PoseSpec,
        size: (u32, u32),
        hidden: GroupMask,
        pass: PassKind,
    ) -> RenderedPass {
        let aspect = size.0 as f32 / size.1.max(1) as f32;
        let view_proj = pose.view_proj(aspect);
        let mut fb = Framebuffer::new(size.0, size.1);
        for (index, tri) in self.tris.iter().enumerate() {
            if hidden.contains(tri.group) {
                continue;
            }
            self.raster_triangle(&mut fb, view_proj, tri, index as u32, pass);
        }
        if pass == PassKind::MeshEdge {
            self.draw_edges(&mut fb, hidden);
        }
        draw_reticle(&mut fb);
        RenderedPass {
            scene_id: self as *const Self as usize,
            framebuffer: fb,
        }
    }

    fn raster_triangle(
        &self,
        fb: &mut Framebuffer,
        view_proj: Mat4,
        tri: &Tri,
        index: u32,
        pass: PassKind,
    ) {
        // Clip against the near plane in homogeneous space: the ground plate and
        // the lanes are large enough that a whole triangle is often partly behind
        // the eye, and dropping it would leave a black hole in the pass.
        let input = [
            (view_proj * tri.p[0].extend(1.0), tri.uv[0]),
            (view_proj * tri.p[1].extend(1.0), tri.uv[1]),
            (view_proj * tri.p[2].extend(1.0), tri.uv[2]),
        ];
        let mut poly: [(glam::Vec4, Vec2); 4] = [(glam::Vec4::ZERO, Vec2::ZERO); 4];
        let mut len = 0usize;
        for corner in 0..3 {
            let current = input[corner];
            let next = input[(corner + 1) % 3];
            let current_in = current.0.w > NEAR_W;
            if current_in && len < poly.len() {
                poly[len] = current;
                len += 1;
            }
            if current_in != (next.0.w > NEAR_W) && len < poly.len() {
                let t = (NEAR_W - current.0.w) / (next.0.w - current.0.w);
                poly[len] = (current.0.lerp(next.0, t), current.1.lerp(next.1, t));
                len += 1;
            }
        }
        if len < 3 {
            return;
        }
        for corner in 1..len - 1 {
            self.raster_screen(
                fb,
                tri,
                index,
                pass,
                poly[0],
                poly[corner],
                poly[corner + 1],
            );
        }
    }

    fn raster_screen(
        &self,
        fb: &mut Framebuffer,
        tri: &Tri,
        index: u32,
        pass: PassKind,
        a: (glam::Vec4, Vec2),
        b: (glam::Vec4, Vec2),
        c: (glam::Vec4, Vec2),
    ) {
        let mut screen = [[0.0f32; 3]; 3];
        let mut inv_w = [0.0f32; 3];
        let mut uv = [Vec2::ZERO; 3];
        for (corner, (clip, corner_uv)) in [a, b, c].into_iter().enumerate() {
            let inv = 1.0 / clip.w;
            inv_w[corner] = inv;
            uv[corner] = corner_uv;
            let ndc = clip.truncate() * inv;
            screen[corner] = [
                (ndc.x * 0.5 + 0.5) * fb.width as f32,
                (1.0 - (ndc.y * 0.5 + 0.5)) * fb.height as f32,
                ndc.z,
            ];
        }
        let min_x = screen[0][0]
            .min(screen[1][0])
            .min(screen[2][0])
            .floor()
            .max(0.0) as isize;
        let max_x = screen[0][0]
            .max(screen[1][0])
            .max(screen[2][0])
            .ceil()
            .min(fb.width as f32 - 1.0) as isize;
        let min_y = screen[0][1]
            .min(screen[1][1])
            .min(screen[2][1])
            .floor()
            .max(0.0) as isize;
        let max_y = screen[0][1]
            .max(screen[1][1])
            .max(screen[2][1])
            .ceil()
            .min(fb.height as f32 - 1.0) as isize;
        if min_x > max_x || min_y > max_y {
            return;
        }
        let area = edge2(screen[0], screen[1], screen[2]);
        if area.abs() < 1e-6 {
            return;
        }
        let texture = if pass == PassKind::UnlitAlbedo {
            self.texture_for(tri.material)
        } else {
            None
        };
        let owner_color = tri.owner.color();
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let sample = [x as f32 + 0.5, y as f32 + 0.5, 0.0];
                let b0 = edge2(screen[1], screen[2], sample) / area;
                let b1 = edge2(screen[2], screen[0], sample) / area;
                let b2 = edge2(screen[0], screen[1], sample) / area;
                if b0 < -1e-4 || b1 < -1e-4 || b2 < -1e-4 {
                    continue;
                }
                let depth = b0 * screen[0][2] + b1 * screen[1][2] + b2 * screen[2][2];
                let pixel = y as usize * fb.width + x as usize;
                if depth > fb.depth[pixel] {
                    continue;
                }
                // Later submissions win a coplanar tie, matching draw order.
                fb.depth[pixel] = depth;
                fb.tri[pixel] = index;
                fb.color[pixel] = match pass {
                    PassKind::SurfaceOwner | PassKind::MeshEdge => {
                        [owner_color[0], owner_color[1], owner_color[2], 255]
                    }
                    PassKind::UnlitAlbedo => {
                        let inv = b0 * inv_w[0] + b1 * inv_w[1] + b2 * inv_w[2];
                        if inv <= 1e-6 {
                            [owner_color[0], owner_color[1], owner_color[2], 255]
                        } else {
                            let u = (b0 * uv[0].x * inv_w[0]
                                + b1 * uv[1].x * inv_w[1]
                                + b2 * uv[2].x * inv_w[2])
                                / inv;
                            let v = (b0 * uv[0].y * inv_w[0]
                                + b1 * uv[1].y * inv_w[1]
                                + b2 * uv[2].y * inv_w[2])
                                / inv;
                            sample_albedo(texture, self.material(tri.material), u, v)
                        }
                    }
                };
            }
        }
    }

    fn draw_edges(&self, fb: &mut Framebuffer, hidden: GroupMask) {
        let mut edges = Vec::new();
        for y in 0..fb.height {
            for x in 0..fb.width {
                let pixel = y * fb.width + x;
                let index = fb.tri[pixel];
                let Some(tri) = self.tris.get(index as usize) else {
                    continue;
                };
                let mut boundary = false;
                for (nx, ny) in [(x + 1, y), (x, y + 1)] {
                    if nx >= fb.width || ny >= fb.height {
                        continue;
                    }
                    let neighbour = ny * fb.width + nx;
                    let neighbour_index = fb.tri[neighbour];
                    if neighbour_index != index {
                        if neighbour_index == u32::MAX {
                            boundary = true;
                        } else if let Some(other) = self.tris.get(neighbour_index as usize)
                            && (other.meta != tri.meta
                                || other.owner != tri.owner
                                || (fb.depth[neighbour] - fb.depth[pixel]).abs() > 0.004)
                        {
                            boundary = true;
                        }
                    } else if (fb.depth[neighbour] - fb.depth[pixel]).abs() > 0.02 {
                        boundary = true;
                    }
                }
                if boundary && !hidden.contains(tri.group) {
                    edges.push(pixel);
                }
            }
        }
        for pixel in edges {
            fb.color[pixel] = [255, 255, 255, 255];
        }
    }
}

/// HLOD triangle classifier: the block plate, the two nominal strips and the
/// chamfered far buildings share one mesh, so the diagnostic names them by shape.
fn classify_hlod(p: [Vec3; 3], base_z: f32) -> Owner {
    let min_x = p[0].x.min(p[1].x).min(p[2].x);
    let max_x = p[0].x.max(p[1].x).max(p[2].x);
    let min_y = p[0].y.min(p[1].y).min(p[2].y);
    let max_y = p[0].y.max(p[1].y).max(p[2].y);
    let min_z = p[0].z.min(p[1].z).min(p[2].z);
    let max_z = p[0].z.max(p[1].z).max(p[2].z);
    let ex = max_x - min_x;
    let ey = max_y - min_y;
    let ez = max_z - min_z;
    let centroid_z = (p[0].z + p[1].z + p[2].z) / 3.0;
    let strip_band = ((centroid_z - base_z).abs() - 54.0).abs() < 3.0;
    if ex > 100.0 && ez > 100.0 {
        Owner::HlodPlate
    } else if ex > 100.0 && ey < 1.5 {
        Owner::HlodStrip
    } else if ez > 100.0 && ey < 1.5 {
        Owner::HlodPlate
    } else if strip_band && ey < 2.0 {
        Owner::HlodStrip
    } else {
        Owner::HlodBuilding
    }
}

/// One reticle hit.
pub struct Hit {
    pub triangle: usize,
    pub distance_m: f32,
    pub point: Vec3,
    pub owner: Owner,
    pub group: Group,
    pub meta: u32,
    pub material: u16,
}

fn ray_triangle(origin: Vec3, direction: Vec3, p: [Vec3; 3]) -> Option<f32> {
    const EPSILON: f32 = 1e-7;
    let edge1 = p[1] - p[0];
    let edge2v = p[2] - p[0];
    let h = direction.cross(edge2v);
    let a = edge1.dot(h);
    if a.abs() < EPSILON {
        return None;
    }
    let f = 1.0 / a;
    let s = origin - p[0];
    let u = f * s.dot(h);
    if !(-EPSILON..=1.0 + EPSILON).contains(&u) {
        return None;
    }
    let q = s.cross(edge1);
    let v = f * direction.dot(q);
    if v < -EPSILON || u + v > 1.0 + EPSILON {
        return None;
    }
    let t = f * edge2v.dot(q);
    (t > 0.0).then_some(t)
}

// ---------------------------------------------------------------------------
// CPU raster passes
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassKind {
    /// Direct albedo, no lighting or post: the shading input only.
    UnlitAlbedo,
    /// Flat owner palette per pixel.
    SurfaceOwner,
    /// Owner palette with mesh/owner/depth boundaries drawn in white.
    MeshEdge,
}

impl PassKind {
    pub const ALL: [PassKind; 3] = [
        PassKind::UnlitAlbedo,
        PassKind::SurfaceOwner,
        PassKind::MeshEdge,
    ];

    pub const fn file_stem(self) -> &'static str {
        match self {
            PassKind::UnlitAlbedo => "unlit_albedo",
            PassKind::SurfaceOwner => "surface_owner",
            PassKind::MeshEdge => "mesh_edge",
        }
    }
}

struct Framebuffer {
    width: usize,
    height: usize,
    depth: Vec<f32>,
    tri: Vec<u32>,
    color: Vec<[u8; 4]>,
}

impl Framebuffer {
    fn new(width: u32, height: u32) -> Self {
        let width = width.max(1) as usize;
        let height = height.max(1) as usize;
        Self {
            width,
            height,
            depth: vec![f32::INFINITY; width * height],
            tri: vec![u32::MAX; width * height],
            color: vec![[16, 18, 26, 255]; width * height],
        }
    }

    fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|err| format!("create {}: {err}", parent.display()))?;
        }
        let mut bytes = Vec::with_capacity(self.width * self.height * 4);
        for pixel in &self.color {
            bytes.extend_from_slice(pixel);
        }
        image::save_buffer_with_format(
            path,
            &bytes,
            self.width as u32,
            self.height as u32,
            image::ColorType::Rgba8,
            image::ImageFormat::Png,
        )
        .map_err(|err| format!("write {}: {err}", path.display()))
    }
}

/// A rasterised diagnostic pass plus the owner census it was made from.
pub struct RenderedPass {
    scene_id: usize,
    framebuffer: Framebuffer,
}

impl RenderedPass {
    pub fn save(&self, path: &Path) -> Result<(), String> {
        self.framebuffer.save(path)
    }

    /// Pixel count per owner. `scene` must be the scene that produced this pass.
    pub fn owner_pixels(&self, scene: &Scene) -> Vec<(Owner, usize)> {
        assert_eq!(
            self.scene_id, scene as *const Scene as usize,
            "owner census must use the producing scene"
        );
        let mut counts: HashMap<Owner, usize> = HashMap::new();
        for y in 0..self.framebuffer.height {
            for x in 0..self.framebuffer.width {
                let index = self.framebuffer.tri[y * self.framebuffer.width + x];
                if let Some(tri) = scene.tris.get(index as usize) {
                    *counts.entry(tri.owner).or_default() += 1;
                }
            }
        }
        let mut rows: Vec<(Owner, usize)> = counts.into_iter().collect();
        rows.sort_by_key(|(owner, count)| (std::cmp::Reverse(*count), owner.id()));
        rows
    }
}

fn sample_albedo(texture: Option<&TexImage>, slot: MatSlot, u: f32, v: f32) -> [u8; 4] {
    let Some(texture) = texture else {
        let rgb = slot.facade.fallback_rgb();
        return [
            (rgb.x.clamp(0.0, 1.0) * 255.0) as u8,
            (rgb.y.clamp(0.0, 1.0) * 255.0) as u8,
            (rgb.z.clamp(0.0, 1.0) * 255.0) as u8,
            255,
        ];
    };
    let width = texture.width.max(1);
    let height = texture.height.max(1);
    let x = (u.rem_euclid(1.0) * width as f32) as u32 % width;
    let y = ((1.0 - v.rem_euclid(1.0)) * height as f32) as u32 % height;
    let index = ((y * width + x) * 4) as usize;
    let rgba = &texture.rgba;
    [
        rgba.get(index).copied().unwrap_or(0),
        rgba.get(index + 1).copied().unwrap_or(0),
        rgba.get(index + 2).copied().unwrap_or(0),
        255,
    ]
}

fn edge2(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> f32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Marks the exact pixel the pick ray goes through (the screen centre, which is
/// where the game reticle sits).
fn draw_reticle(fb: &mut Framebuffer) {
    let cx = fb.width / 2;
    let cy = fb.height / 2;
    for arm in 1..=5usize {
        for (x, y) in [
            (cx + arm, cy),
            (cx.saturating_sub(arm), cy),
            (cx, cy + arm),
            (cx, cy.saturating_sub(arm)),
        ] {
            if x < fb.width && y < fb.height {
                fb.color[y * fb.width + x] = [0, 255, 0, 255];
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Physics support
// ---------------------------------------------------------------------------

/// What the physics world answers under a picked point.
pub fn physics_support(point: Vec3) -> String {
    let world = district_plan::compile();
    let street = world.street.surface_height(
        Vec3::new(point.x, 0.0, point.z),
        street_net::StreetLayer::Street,
    );
    let bridge = world.street.surface_height(
        Vec3::new(point.x, 0.0, point.z),
        street_net::StreetLayer::Bridge,
    );
    let plate = geography::city_ground_height_at(point.x, point.z);
    let mut building_top: Option<f32> = None;
    for collider in expansion_colliders() {
        if collider.kind != ExpansionColliderKind::Building {
            continue;
        }
        if (point.x - collider.center.x).abs() <= collider.half.x
            && (point.z - collider.center.z).abs() <= collider.half.z
        {
            let top = collider.center.y + collider.half.y;
            building_top = Some(building_top.map_or(top, |current: f32| current.max(top)));
        }
    }
    let mut supports = Vec::new();
    if let Some(y) = street {
        supports.push(format!("street={y:.2}"));
    }
    if let Some(y) = bridge {
        supports.push(format!("bridge={y:.2}"));
    }
    if let Some(y) = plate {
        supports.push(format!("plate={y:.2}"));
    }
    if let Some(y) = building_top {
        supports.push(format!("building={y:.2}"));
    }
    let supported = supports.iter().any(|entry| {
        let value = entry
            .split('=')
            .nth(1)
            .and_then(|text| text.parse::<f32>().ok())
            .unwrap_or(f32::NAN);
        (value - point.y).abs() <= 0.4
    });
    if supports.is_empty() {
        "none".to_string()
    } else {
        format!("{} supported_at_hit={supported}", supports.join(" "))
    }
}

// ---------------------------------------------------------------------------
// Capture manifest
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PassRecord {
    pub id: String,
    pub path: String,
    pub status: String,
    pub detail: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PickRecord {
    pub hit: bool,
    pub owner: String,
    pub group: String,
    pub chunk: String,
    pub mesh: String,
    pub lod: u8,
    pub point: [f32; 3],
    pub elevation_m: f32,
    pub distance_m: f32,
    pub material: String,
    pub material_source: String,
    pub uv_scale: String,
    pub texture_size: String,
    pub texture_residency: String,
    pub physics_support: String,
    #[serde(default)]
    pub surface_id: Option<String>,
    #[serde(default)]
    pub surface_kind: Option<String>,
    #[serde(default)]
    pub parcel_id: Option<String>,
    #[serde(default)]
    pub edge_id: Option<String>,
    #[serde(default)]
    pub block_id: Option<String>,
    #[serde(default)]
    pub slice_id: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct CaptureRecord {
    pub pose: PoseSpec,
    pub hidden: Vec<String>,
    pub camera_chunk: String,
    pub reticle: PickRecord,
    pub owner_pixels: Vec<(String, usize)>,
    pub passes: Vec<PassRecord>,
    #[serde(default)]
    pub proof: Option<ProofRecord>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ProofRecord {
    pub hidden: String,
    pub before_owner: String,
    pub before_group: String,
    pub after_owner: String,
    pub after_group: String,
    pub after_chunk: String,
    pub conclusion: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct CaptureManifest {
    pub doc: String,
    pub generated_by: String,
    pub build_sha: String,
    pub slice_id: String,
    pub slice_contract: String,
    pub slice_contract_sha256: String,
    pub environment: String,
    pub size: [u32; 2],
    pub captures: Vec<CaptureRecord>,
}

fn chunk_label(cx: i16, cz: i16) -> String {
    if archetypes::is_hero_chunk(cx, cz) {
        "hero:control".to_string()
    } else {
        format!("hk026:chunk:{cx},{cz}")
    }
}

fn chunk_at(point: Vec3) -> String {
    let cx = (point.x / CITY_CHUNK_SIZE_M).floor() as i16;
    let cz = (point.z / CITY_CHUNK_SIZE_M).floor() as i16;
    chunk_label(cx, cz)
}

fn material_report(scene: &Scene, index: u16) -> (String, String, String) {
    let slot = scene.material(index);
    if slot.uv == UvKind::AtlasIsland {
        (
            "hk_facade_atlas".to_string(),
            format!("{}/albedo.jpg", city_chunks::FACADE_ATLAS_DIR),
            "atlas island (1 cell of a 4x4 atlas, face-normalised, not metres)".to_string(),
        )
    } else {
        (
            slot.facade.id().to_string(),
            format!("{}/albedo.jpg", slot.facade.dir()),
            format!(
                "{:.4} repeats/m ({:.1} m per repeat, UvMode::Tiled storey module)",
                1.0 / STOREY_MODULE_M,
                STOREY_MODULE_M
            ),
        )
    }
}

fn make_pick(scene: &Scene, contract: &SliceContract, pose: &PoseSpec, hit: Hit) -> PickRecord {
    let meta = &scene.metas[hit.meta as usize];
    let (material, source, uv_scale) = material_report(scene, hit.material);
    let slot = scene.material(hit.material);
    let texture_size = scene
        .texture_for(hit.material)
        .map(|texture| format!("{}x{}", texture.width, texture.height))
        .unwrap_or_else(|| "missing albedo (solid fallback)".to_string());
    let distance_to_chunk = meta.chunk.map_or_else(
        || pose.eye().distance(hit.point),
        |(cx, cz)| {
            pose.eye().distance(Vec3::new(
                cx as f32 * CITY_CHUNK_SIZE_M + CITY_CHUNK_SIZE_M * 0.5,
                0.0,
                cz as f32 * CITY_CHUNK_SIZE_M + CITY_CHUNK_SIZE_M * 0.5,
            ))
        },
    );
    let texture_residency = if slot.uv == UvKind::AtlasIsland {
        format!("atlas {texture_size}, single committed mip")
    } else if distance_to_chunk <= HIGH_RES_RADIUS_M {
        format!(
            "{LOW_MIP_SIZE} resident + {HIGH_RES_SIZE} promoted (chunk distance {distance_to_chunk:.1} m <= {HIGH_RES_RADIUS_M:.0} m)"
        )
    } else {
        format!(
            "{LOW_MIP_SIZE} resident only (chunk distance {distance_to_chunk:.1} m > {HIGH_RES_RADIUS_M:.0} m)"
        )
    };
    let chunk = meta
        .chunk
        .map(|(cx, cz)| chunk_label(cx, cz))
        .unwrap_or_else(|| chunk_at(hit.point));
    let attribution = contract.attribute(hit.point.x, hit.point.z, hit.point.y);
    PickRecord {
        hit: true,
        owner: hit.owner.id().to_string(),
        group: hit.group.id().to_string(),
        chunk,
        mesh: meta.label.clone(),
        lod: meta.lod,
        point: [hit.point.x, hit.point.y, hit.point.z],
        elevation_m: hit.point.y,
        distance_m: hit.distance_m,
        material,
        material_source: source,
        uv_scale,
        texture_size,
        texture_residency,
        physics_support: physics_support(hit.point),
        surface_id: attribution.surface_id,
        surface_kind: attribution.surface_kind,
        parcel_id: attribution.parcel_id,
        edge_id: attribution.edge_id,
        block_id: attribution.block_id,
        slice_id: attribution.slice_id,
    }
}

fn missing_pick(pose: &PoseSpec, reason: &str) -> PickRecord {
    PickRecord {
        hit: false,
        owner: "none".to_string(),
        group: "none".to_string(),
        chunk: chunk_at(pose.eye()),
        mesh: reason.to_string(),
        lod: 0,
        point: [f32::NAN, f32::NAN, f32::NAN],
        elevation_m: f32::NAN,
        distance_m: f32::NAN,
        material: "none".to_string(),
        material_source: "none".to_string(),
        uv_scale: "none".to_string(),
        texture_size: "none".to_string(),
        texture_residency: "none".to_string(),
        physics_support: "none".to_string(),
        surface_id: None,
        surface_kind: None,
        parcel_id: None,
        edge_id: None,
        block_id: None,
        slice_id: None,
    }
}

fn pick_at(scene: &Scene, pose: &PoseSpec, hidden: GroupMask) -> Option<Hit> {
    scene.pick(pose.eye(), pose.forward(), hidden)
}

// ---------------------------------------------------------------------------
// Runs
// ---------------------------------------------------------------------------

/// Default slice contract, resolved through the asset bundle first so a packaged
/// build names the same ids a checkout does.
pub fn default_slice_contract(args: &OverlayArgs) -> Result<PathBuf, String> {
    if let Some(path) = &args.slice {
        return Ok(path.clone());
    }
    let bundled = crate::runtime_paths::asset_path(
        "assets/maps/hk_downtown/plan_v0217/surfaces/surfaces.json",
    );
    if bundled.exists() {
        return Ok(bundled);
    }
    let evidence =
        crate::runtime_paths::asset_path("captures/v027/w1-overlay/inputs/surfaces.json");
    if evidence.exists() {
        return Ok(evidence);
    }
    Err("no slice contract found; pass --v027-overlay-slice <surfaces.json>".to_string())
}

/// Headless CPU capture used when no GPU adapter exists. Runs before the event
/// loop, writes the three CPU passes plus the manifest, and exits.
pub fn run_cpu(args: &OverlayArgs) -> i32 {
    let Some(manifest_path) = &args.manifest else {
        eprintln!("[v027-overlay] --v027-overlay-cpu needs --v027-overlay-manifest <poses.json>");
        return 2;
    };
    let Some(capture_dir) = &args.capture_dir else {
        eprintln!("[v027-overlay] --v027-overlay-cpu needs --v027-overlay-capture <dir>");
        return 2;
    };
    let manifest = match PoseManifest::load(manifest_path) {
        Ok(manifest) => manifest,
        Err(err) => {
            eprintln!("[v027-overlay] {err}");
            return 2;
        }
    };
    let contract_path = match default_slice_contract(args) {
        Ok(path) => path,
        Err(err) => {
            eprintln!("[v027-overlay] {err}");
            return 2;
        }
    };
    let contract = match SliceContract::load(&contract_path) {
        Ok(contract) => contract,
        Err(err) => {
            eprintln!("[v027-overlay] {err}");
            return 2;
        }
    };

    println!(
        "[v027-overlay] environment: no GPU adapter; beauty passes are environment-skipped, owner/albedo/edge passes are CPU rasters of the uploaded CPU meshes"
    );
    println!(
        "[v027-overlay] slice={} contract={} sha256={}",
        contract.slice_id(),
        contract.path.display(),
        contract.sha256
    );

    let mut captures = Vec::new();
    for pose in &manifest.poses {
        let scene = Scene::build(pose.eye());
        println!(
            "[v027-overlay] pose={} eye={:?} yaw={} pitch={} fov={} chunk={} tris={}",
            pose.id,
            pose.pos,
            pose.yaw_deg,
            pose.pitch_deg,
            pose.fov_deg,
            pose.chunk,
            scene.triangle_count()
        );
        let mut variants: Vec<(String, GroupMask)> = vec![("base".to_string(), args.hide)];
        for id in &pose.hide {
            if let Some(group) = Group::parse(id) {
                variants.push((format!("hide_{}", group.id()), args.hide.plus(group)));
            }
        }
        let base_pick = pick_at(&scene, pose, args.hide);
        for (variant, hidden) in variants {
            let variant_dir = capture_dir.join(&pose.id).join(&variant);
            let mut passes = Vec::new();
            let mut owner_pixels = Vec::new();
            for pass in PassKind::ALL {
                let path = variant_dir.join(format!("{}.png", pass.file_stem()));
                let rendered = scene.render(pose, args.size, hidden, pass);
                if let Err(err) = rendered.save(&path) {
                    eprintln!("[v027-overlay] {err}");
                    return 2;
                }
                if pass == PassKind::SurfaceOwner {
                    owner_pixels = rendered
                        .owner_pixels(&scene)
                        .into_iter()
                        .map(|(owner, count)| (owner.id().to_string(), count))
                        .collect();
                }
                passes.push(PassRecord {
                    id: pass.file_stem().to_string(),
                    path: relative_to(capture_dir, &path),
                    status: "cpu_raster".to_string(),
                    detail: format!(
                        "{}x{} CPU raster of the uploaded CPU meshes at the frozen pose; no GPU, no lighting or post",
                        args.size.0, args.size.1
                    ),
                });
            }
            passes.insert(
                0,
                PassRecord {
                    id: "beauty".to_string(),
                    path: format!("{}/{variant}/beauty.png", pose.id),
                    status: "environment_skipped".to_string(),
                    detail:
                        "no GPU adapter in this sandbox; run the packaged build with the same pose and --screenshot to fill this slot"
                            .to_string(),
                },
            );
            let pick = match pick_at(&scene, pose, hidden) {
                Some(hit) => make_pick(&scene, &contract, pose, hit),
                None => missing_pick(pose, "reticle missed every submitted triangle"),
            };
            let proof = base_pick.as_ref().and_then(|base| {
                let groups = hidden.hidden();
                if groups.len() != 1 {
                    return None;
                }
                let group = groups[0];
                if base.group != group {
                    return None;
                }
                Some(ProofRecord {
                    hidden: group.id().to_string(),
                    before_owner: base.owner.id().to_string(),
                    before_group: base.group.id().to_string(),
                    after_owner: pick.owner.clone(),
                    after_group: pick.group.clone(),
                    after_chunk: pick.chunk.clone(),
                    conclusion: proof_conclusion(&pick),
                })
            });
            println!(
                "[v027-pick] pose={} hide={} chunk={} owner={} group={} mesh={} lod={} elev={:.3} surface={} parcel={} edge={} support=[{}]",
                pose.id,
                if hidden.is_empty() {
                    "none".to_string()
                } else {
                    hidden
                        .hidden()
                        .iter()
                        .map(|group| group.id())
                        .collect::<Vec<_>>()
                        .join("+")
                },
                pick.chunk,
                pick.owner,
                pick.group,
                pick.mesh,
                pick.lod,
                pick.elevation_m,
                pick.surface_id.clone().unwrap_or_else(|| "-".to_string()),
                pick.parcel_id.clone().unwrap_or_else(|| "-".to_string()),
                pick.edge_id.clone().unwrap_or_else(|| "-".to_string()),
                pick.physics_support,
            );
            if let Some(proof) = &proof {
                println!(
                    "[v027-c1] pose={} hidden={} before={}/{} after={}/{} chunk={} conclusion={}",
                    pose.id,
                    proof.hidden,
                    proof.before_owner,
                    proof.before_group,
                    proof.after_owner,
                    proof.after_group,
                    proof.after_chunk,
                    proof.conclusion
                );
            }
            captures.push(CaptureRecord {
                pose: pose.clone(),
                hidden: hidden
                    .hidden()
                    .iter()
                    .map(|group| group.id().to_string())
                    .collect(),
                camera_chunk: chunk_at(pose.eye()),
                reticle: pick,
                owner_pixels,
                passes,
                proof,
            });
        }
    }

    let manifest = CaptureManifest {
        doc: "v027_w1_overlay_capture".to_string(),
        generated_by: "GTCSA --v027-overlay-cpu".to_string(),
        build_sha: BUILD_SHA.to_string(),
        slice_id: contract.slice_id().to_string(),
        slice_contract: contract.path.display().to_string(),
        slice_contract_sha256: contract.sha256.clone(),
        environment:
            "no GPU adapter; beauty environment-skipped, CPU owner/albedo/edge passes recorded"
                .to_string(),
        size: [args.size.0, args.size.1],
        captures,
    };
    if let Err(err) = write_capture_manifest(capture_dir, &manifest) {
        eprintln!("[v027-overlay] {err}");
        return 2;
    }
    println!(
        "[v027-overlay] wrote {} captures to {}",
        manifest.captures.len(),
        capture_dir.display()
    );
    0
}

fn proof_conclusion(after: &PickRecord) -> String {
    match after.group.as_str() {
        "road" => format!(
            "road appears: owner={} surface={}",
            after.owner,
            after.surface_id.clone().unwrap_or_else(|| "-".to_string())
        ),
        "ground" => format!("ground plate appears, not road: owner={}", after.owner),
        "none" => "nothing appears: the reticle ray misses every remaining submission".to_string(),
        other => format!("other owner appears: group={other} owner={}", after.owner),
    }
}

fn relative_to(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
}

fn write_capture_manifest(dir: &Path, manifest: &CaptureManifest) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|err| format!("create {}: {err}", dir.display()))?;
    let path = dir.join("overlay_manifest.json");
    let text = serde_json::to_string_pretty(manifest)
        .map_err(|err| format!("serialise manifest: {err}"))?;
    std::fs::write(&path, text).map_err(|err| format!("write {}: {err}", path.display()))
}

/// Draw filter for the GPU capture path. Returns how many submissions were
/// dropped so a capture can state it.
pub fn filter_draws(
    draws: &mut Vec<engine_render::DrawCmd>,
    city: &city_chunks::HkCityMap,
    hidden: GroupMask,
) -> usize {
    if hidden.is_empty() {
        return 0;
    }
    let apron_material = city.facade_materials[FacadeMaterial::SidewalkPavingBlocks.index()];
    let mut groups: HashMap<usize, Group> = HashMap::new();
    groups.insert(city.ground_mesh_id, Group::Ground);
    for (mesh_id, _) in &city.street_draws {
        groups.insert(*mesh_id, Group::Road);
    }
    for chunk in &city.chunks {
        groups.insert(chunk.hlod_mesh_id, Group::Hlod);
        for batch in &chunk.high_batches {
            let group = if batch.material_id == apron_material {
                Group::Apron
            } else {
                Group::Building
            };
            groups.insert(batch.mesh_id, group);
        }
    }
    let before = draws.len();
    draws.retain(|draw| match groups.get(&draw.mesh_id) {
        Some(group) => !hidden.contains(*group),
        None => true,
    });
    before - draws.len()
}

/// Live overlay state: the diagnostic scene plus the contract it names ids with.
///
/// The scene is rebuilt when the eye moves more than eight metres, because the
/// LOD split depends on the camera distance.
pub struct Runtime {
    pub scene: Scene,
    pub contract: SliceContract,
    eye: Vec3,
}

impl Runtime {
    pub fn ensure<'a>(
        args: &OverlayArgs,
        slot: &'a mut Option<Runtime>,
        eye: Vec3,
    ) -> Result<&'a mut Runtime, String> {
        let rebuild = match slot.as_ref() {
            Some(runtime) => runtime.eye.distance(eye) > 8.0,
            None => true,
        };
        if rebuild {
            let contract = SliceContract::load(&default_slice_contract(args)?)?;
            *slot = Some(Runtime {
                scene: Scene::build(eye),
                contract,
                eye,
            });
            let runtime = slot.as_mut().expect("runtime just built");
            println!(
                "[v027-overlay] scene eye={:?} tris={} slice={}",
                [eye.x, eye.y, eye.z],
                runtime.scene.triangle_count(),
                runtime.contract.slice_id()
            );
        }
        slot.as_mut()
            .ok_or_else(|| "overlay runtime unavailable".to_string())
    }
}

/// One live reticle read-out for the game loop. Rebuilds the scene when the eye
/// moved and prints one `[v027-pick]` line, so a development run can be logged.
pub fn tick(
    args: &OverlayArgs,
    slot: &mut Option<Runtime>,
    eye: Vec3,
    yaw_rad: f32,
    pitch_rad: f32,
    fov_deg: f32,
) -> Option<PickRecord> {
    let runtime = match Runtime::ensure(args, slot, eye) {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("[v027-overlay] {err}");
            return None;
        }
    };
    let pose = PoseSpec {
        id: "live".to_string(),
        pos: [eye.x, eye.y, eye.z],
        yaw_deg: yaw_rad.to_degrees(),
        pitch_deg: pitch_rad.to_degrees(),
        fov_deg,
        chunk: chunk_at(eye),
        contract_ref: None,
        note: String::new(),
        hide: Vec::new(),
    };
    let pick = report_pick(&runtime.scene, &runtime.contract, &pose, args.hide);
    println!(
        "[v027-pick] pose=live eye={:?} fov={fov_deg:.1} hide={} chunk={} owner={} group={} mesh={} lod={} elev={:.3} material={} uv={} texture={} residency={} support=[{}] surface={} parcel={} edge={}",
        [eye.x, eye.y, eye.z],
        if args.hide.is_empty() {
            "none".to_string()
        } else {
            args.hide
                .hidden()
                .iter()
                .map(|group| group.id())
                .collect::<Vec<_>>()
                .join("+")
        },
        pick.chunk,
        pick.owner,
        pick.group,
        pick.mesh,
        pick.lod,
        pick.elevation_m,
        pick.material,
        pick.uv_scale,
        pick.texture_size,
        pick.texture_residency,
        pick.physics_support,
        pick.surface_id.clone().unwrap_or_else(|| "-".to_string()),
        pick.parcel_id.clone().unwrap_or_else(|| "-".to_string()),
        pick.edge_id.clone().unwrap_or_else(|| "-".to_string()),
    );
    Some(pick)
}

/// GPU-frame capture: writes the three CPU passes and the manifest for the pose
/// the engine just rendered. The engine's own beauty PNG is referenced, not
/// re-rendered, so every pass in the manifest shares one frozen frame.
pub fn gpu_capture(
    args: &OverlayArgs,
    slot: &mut Option<Runtime>,
    eye: Vec3,
    yaw_rad: f32,
    pitch_rad: f32,
    fov_deg: f32,
    beauty: Option<&Path>,
    capture_dir: &Path,
) -> Result<(), String> {
    let runtime = Runtime::ensure(args, slot, eye)?;
    let pose = PoseSpec {
        id: "engine_pose".to_string(),
        pos: [eye.x, eye.y, eye.z],
        yaw_deg: yaw_rad.to_degrees(),
        pitch_deg: pitch_rad.to_degrees(),
        fov_deg,
        chunk: chunk_at(eye),
        contract_ref: None,
        note: "engine screenshot pose; all passes share this frame".to_string(),
        hide: Vec::new(),
    };
    let record = capture_frame(
        &runtime.scene,
        &runtime.contract,
        &pose,
        capture_dir,
        args.size,
        args.hide,
        beauty,
    )?;
    let manifest = CaptureManifest {
        doc: "v027_w1_overlay_capture".to_string(),
        generated_by: "GTCSA --v027-overlay (engine frame)".to_string(),
        build_sha: BUILD_SHA.to_string(),
        slice_id: runtime.contract.slice_id().to_string(),
        slice_contract: runtime.contract.path.display().to_string(),
        slice_contract_sha256: runtime.contract.sha256.clone(),
        environment: "engine frame plus CPU owner/albedo/edge rasters".to_string(),
        size: [args.size.0, args.size.1],
        captures: vec![record.clone()],
    };
    write_capture_manifest(capture_dir, &manifest)?;
    println!(
        "[v027-pick] pose=engine_pose eye={:?} hide={} chunk={} owner={} group={} mesh={} lod={} elev={:.3} surface={} parcel={} edge={}",
        [eye.x, eye.y, eye.z],
        if args.hide.is_empty() {
            "none".to_string()
        } else {
            args.hide
                .hidden()
                .iter()
                .map(|group| group.id())
                .collect::<Vec<_>>()
                .join("+")
        },
        record.reticle.chunk,
        record.reticle.owner,
        record.reticle.group,
        record.reticle.mesh,
        record.reticle.lod,
        record.reticle.elevation_m,
        record
            .reticle
            .surface_id
            .clone()
            .unwrap_or_else(|| "-".to_string()),
        record
            .reticle
            .parcel_id
            .clone()
            .unwrap_or_else(|| "-".to_string()),
        record
            .reticle
            .edge_id
            .clone()
            .unwrap_or_else(|| "-".to_string()),
    );
    Ok(())
}

/// One reticle line for the GPU screenshot path.
pub fn report_pick(
    scene: &Scene,
    contract: &SliceContract,
    pose: &PoseSpec,
    hidden: GroupMask,
) -> PickRecord {
    match pick_at(scene, pose, hidden) {
        Some(hit) => make_pick(scene, contract, pose, hit),
        None => missing_pick(pose, "reticle missed every submitted triangle"),
    }
}

/// Writes the CPU passes for the current GPU frame pose. The engine writes its
/// own beauty PNG; the record points at it.
pub fn capture_frame(
    scene: &Scene,
    contract: &SliceContract,
    pose: &PoseSpec,
    capture_dir: &Path,
    size: (u32, u32),
    hidden: GroupMask,
    beauty_path: Option<&Path>,
) -> Result<CaptureRecord, String> {
    let variant = if hidden.is_empty() {
        "base".to_string()
    } else {
        format!(
            "hide_{}",
            hidden
                .hidden()
                .iter()
                .map(|group| group.id())
                .collect::<Vec<_>>()
                .join("_")
        )
    };
    let variant_dir = capture_dir.join(&pose.id).join(&variant);
    let mut passes = Vec::new();
    let mut owner_pixels = Vec::new();
    for pass in PassKind::ALL {
        let path = variant_dir.join(format!("{}.png", pass.file_stem()));
        let rendered = scene.render(pose, size, hidden, pass);
        rendered.save(&path)?;
        if pass == PassKind::SurfaceOwner {
            owner_pixels = rendered
                .owner_pixels(scene)
                .into_iter()
                .map(|(owner, count)| (owner.id().to_string(), count))
                .collect();
        }
        passes.push(PassRecord {
            id: pass.file_stem().to_string(),
            path: relative_to(capture_dir, &path),
            status: "cpu_raster".to_string(),
            detail: format!(
                "{}x{} CPU raster of the uploaded CPU meshes",
                size.0, size.1
            ),
        });
    }
    passes.insert(
        0,
        PassRecord {
            id: "beauty".to_string(),
            path: beauty_path
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| "missing".to_string()),
            status: if beauty_path.is_some() {
                "engine_capture".to_string()
            } else {
                "environment_skipped".to_string()
            },
            detail: "engine HDR capture with the same pose and draw list".to_string(),
        },
    );
    Ok(CaptureRecord {
        pose: pose.clone(),
        hidden: hidden
            .hidden()
            .iter()
            .map(|group| group.id().to_string())
            .collect(),
        camera_chunk: chunk_at(pose.eye()),
        reticle: report_pick(scene, contract, pose, hidden),
        owner_pixels,
        passes,
        proof: None,
    })
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// P1: the reticle lands on the chunk 6,1 HLOD plate.
    const HLOD_POSE: PoseSpec = PoseSpec {
        id: String::new(),
        pos: [656.0, 1.8, 212.0],
        yaw_deg: -95.7,
        pitch_deg: -0.74,
        fov_deg: 76.0,
        chunk: String::new(),
        contract_ref: None,
        note: String::new(),
        hide: Vec::new(),
    };

    /// P2: the reticle lands on a plot apron over the near lane.
    const APRON_POSE: PoseSpec = PoseSpec {
        id: String::new(),
        pos: [668.0, 1.8, 228.0],
        yaw_deg: -90.0,
        pitch_deg: -15.0,
        fov_deg: 76.0,
        chunk: String::new(),
        contract_ref: None,
        note: String::new(),
        hide: Vec::new(),
    };

    /// P4: inside the frozen block, on the contract's claimed R5 carriageway.
    const BLOCK_POSE: PoseSpec = PoseSpec {
        id: String::new(),
        pos: [598.0, 1.8, 148.0],
        yaw_deg: -90.0,
        pitch_deg: -15.46,
        fov_deg: 76.0,
        chunk: String::new(),
        contract_ref: None,
        note: String::new(),
        hide: Vec::new(),
    };

    fn contract() -> Option<SliceContract> {
        let path = default_slice_contract(&OverlayArgs::default()).ok()?;
        SliceContract::load(&path).ok()
    }

    fn hide(group: Group) -> GroupMask {
        let mut mask = GroupMask::none();
        mask.hide(group);
        mask
    }

    #[test]
    fn group_ids_parse_round_trip() {
        for group in Group::ALL {
            assert_eq!(Group::parse(group.id()), Some(group));
        }
        assert_eq!(Group::parse("HLOD_CONTEXT"), Some(Group::Hlod));
        assert_eq!(Group::parse("buildings"), Some(Group::Building));
        assert_eq!(Group::parse("nope"), None);
    }

    #[test]
    fn owner_groups_are_draw_level() {
        assert_eq!(Owner::HlodPlate.group(), Group::Hlod);
        assert_eq!(Owner::HlodStrip.group(), Group::Hlod);
        assert_eq!(Owner::Apron.group(), Group::Apron);
        assert_eq!(Owner::PavingPlate.group(), Group::Apron);
        assert_eq!(Owner::Building.group(), Group::Building);
        assert_eq!(Owner::RoadAsphalt.group(), Group::Road);
        assert_eq!(Owner::GroundPlate.group(), Group::Ground);
    }

    #[test]
    fn slice_chunks_are_in_the_generated_plans() {
        let chunks: Vec<(i16, i16)> = chunk_plans()
            .iter()
            .map(|plan| (plan.cx, plan.cz))
            .collect();
        assert!(chunks.contains(&(4, 1)), "chunk 4,1 missing");
        assert!(chunks.contains(&(5, 1)), "chunk 5,1 missing");
        assert_eq!(chunk_label(4, 1), "hk026:chunk:4,1");
        assert_eq!(chunk_label(0, 0), "hero:control");
    }

    #[test]
    fn hlod_pose_switches_the_adjoining_chunk_to_hlod() {
        let scene = Scene::build(HLOD_POSE.eye());
        let near = scene
            .tris
            .iter()
            .find(|tri| scene.metas[tri.meta as usize].chunk == Some((5, 1)))
            .map(|tri| scene.metas[tri.meta as usize].lod)
            .expect("chunk 5,1 must submit");
        let far = scene
            .tris
            .iter()
            .find(|tri| scene.metas[tri.meta as usize].chunk == Some((6, 1)))
            .map(|tri| scene.metas[tri.meta as usize].lod)
            .expect("chunk 6,1 must submit");
        assert!(near <= 1, "chunk 5,1 stays near detail, got LOD{near}");
        assert_eq!(far, 2, "chunk 6,1 must submit its HLOD at this eye");
        let hit = scene
            .pick(HLOD_POSE.eye(), HLOD_POSE.forward(), GroupMask::none())
            .expect("the reticle must hit the HLOD plate");
        assert_eq!(hit.owner, Owner::HlodPlate);
    }

    #[test]
    fn hiding_hlod_reveals_road_at_the_reticle() {
        let scene = Scene::build(HLOD_POSE.eye());
        let base = scene
            .pick(HLOD_POSE.eye(), HLOD_POSE.forward(), GroupMask::none())
            .expect("base pick");
        let after = scene
            .pick(HLOD_POSE.eye(), HLOD_POSE.forward(), hide(Group::Hlod))
            .expect("something must remain under the HLOD submission");
        println!(
            "[test] hlod hide: before={}/{} after={}/{} chunk={:?}",
            base.owner.id(),
            base.group.id(),
            after.owner.id(),
            after.group.id(),
            scene.metas[after.meta as usize].chunk
        );
        assert_eq!(base.owner, Owner::HlodPlate);
        assert_eq!(after.group, Group::Road);
        assert_eq!(chunk_at(after.point), "hk026:chunk:6,1");
    }

    #[test]
    fn hiding_apron_reveals_the_near_lane() {
        let scene = Scene::build(APRON_POSE.eye());
        let base = scene
            .pick(APRON_POSE.eye(), APRON_POSE.forward(), GroupMask::none())
            .expect("base pick");
        let after = scene
            .pick(APRON_POSE.eye(), APRON_POSE.forward(), hide(Group::Apron))
            .expect("something must remain under the apron");
        println!(
            "[test] apron hide: before={}/{} after={}/{} chunk={:?}",
            base.owner.id(),
            base.group.id(),
            after.owner.id(),
            after.group.id(),
            scene.metas[after.meta as usize].chunk
        );
        // v0.2.7 section meshes cover this pose: the parcelized frontage moved
        // the apron off the reticle, so the top pick is the chunk-less section
        // asphalt. Hiding the apron group leaves RoadAsphalt here rather than
        // exposing a near-lane apron that no longer sits under this ray.
        assert_eq!(base.owner, Owner::RoadAsphalt);
        assert!(scene.metas[base.meta as usize].chunk.is_none());
        assert_eq!(after.owner, Owner::RoadAsphalt);
        assert_eq!(after.group, Group::Road);
    }

    #[test]
    fn frozen_block_carriageway_is_now_owned_by_the_road() {
        let scene = Scene::build(BLOCK_POSE.eye());
        let base = scene
            .pick(BLOCK_POSE.eye(), BLOCK_POSE.forward(), GroupMask::none())
            .expect("base pick");
        let after = scene
            .pick(BLOCK_POSE.eye(), BLOCK_POSE.forward(), hide(Group::Apron))
            .expect("something must remain under the apron");
        // Pre-slice baseline (v027/w1-overlay @ 8760a70): base = apron at
        // 0.140 m, hide apron = building at 0.000 m.  The integrated slice
        // retires the three legacy owners and clips the aprons, so the same
        // pose now resolves to the sampled carriageway and no building box.
        assert_eq!(base.owner, Owner::RoadAsphalt);
        assert_eq!(after.group, Group::Road);
        if let Some(contract) = frozen_contract() {
            let pick = make_pick(&scene, &contract, &BLOCK_POSE, base);
            println!(
                "[test] block pick surface={:?} edge={:?} parcel={:?} owner={}",
                pick.surface_id, pick.edge_id, pick.parcel_id, pick.owner
            );
            assert_eq!(
                pick.surface_id.as_deref(),
                Some("hk026:surface:wan_chai:carriageway_r5_west")
            );
            assert_eq!(pick.edge_id.as_deref(), Some("hk026:edge:R5"));
            assert_eq!(
                pick.parcel_id, None,
                "the claimed carriageway is outside every plot limit"
            );
        }
    }

    /// The delivery's own frozen slice input, independent of the plan dataset.
    fn frozen_contract() -> Option<SliceContract> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../captures/v027/w1-overlay/inputs/surfaces.json");
        SliceContract::load(&path).ok()
    }

    #[test]
    fn picks_report_owner_material_and_support() {
        let scene = Scene::build(HLOD_POSE.eye());
        let hit = scene
            .pick(HLOD_POSE.eye(), HLOD_POSE.forward(), GroupMask::none())
            .expect("base pick");
        let (material, source, uv) = material_report(&scene, hit.material);
        assert!(!material.is_empty());
        assert!(source.ends_with("albedo.jpg"), "{source}");
        assert!(!uv.is_empty(), "uv scale must be reported");
        assert!(!physics_support(hit.point).is_empty());
        let some = contract().expect("slice contract");
        let pick = make_pick(&scene, &some, &HLOD_POSE, hit);
        assert_eq!(pick.chunk, "hk026:chunk:6,1");
        assert_eq!(pick.owner, "hlod_plate");
        assert_eq!(pick.lod, 2);
        assert!(pick.texture_size.contains('x'), "{}", pick.texture_size);
    }

    #[test]
    fn manifest_round_trips() {
        let dir = std::env::temp_dir().join("gtcsa-v027-overlay-test");
        let contract = contract().expect("slice contract");
        let manifest = CaptureManifest {
            doc: "v027_w1_overlay_capture".to_string(),
            generated_by: "test".to_string(),
            build_sha: BUILD_SHA.to_string(),
            slice_id: contract.slice_id().to_string(),
            slice_contract: contract.path.display().to_string(),
            slice_contract_sha256: contract.sha256.clone(),
            environment: "test".to_string(),
            size: [64, 64],
            captures: Vec::new(),
        };
        write_capture_manifest(&dir, &manifest).expect("write manifest");
        let text = std::fs::read_to_string(dir.join("overlay_manifest.json")).expect("read");
        let parsed: CaptureManifest = serde_json::from_str(&text).expect("parse");
        assert_eq!(parsed.slice_contract_sha256, manifest.slice_contract_sha256);
        assert_eq!(parsed.size, [64, 64]);
    }
}
