//! Rigid bone-socket attachments: headwear on `BONE_HEAD`, back gear on
//! `BONE_CHEST`.
//!
//! Each attachment is a static `< 250` triangle GLB authored **in bone-local
//! space** (`assets/characters/attachments/*.glb`): metres, +Y up, character
//! front +Z, origin at the socket bone. All eight meshes sample one shared
//! `256x256` palette atlas, so a customised character costs at most two extra
//! draw calls and one extra material for the whole crowd.
#![allow(dead_code)] // consumers land with the Coordinator integration merge

use crate::character_custom::CharacterAppearance;
use crate::character_rig::{BONE_CHEST, BONE_HEAD, RiggedCharacter};
use engine_render::{GpuMesh, PbrMaterial, Renderer, Vertex};
use glam::{Mat4, Vec3};
use std::path::{Path, PathBuf};

/// Repo-relative directory holding the attachment GLBs and the shared atlas.
pub const ATTACHMENT_DIR: &str = "assets/characters/attachments";
/// Hard cap on additional per-character draw calls (head + back).
pub const MAX_ATTACHMENT_DRAWS: usize = 2;
/// Headwear selector width (`0=None .. 5=Beanie`).
pub const HEADWEAR_COUNT: u8 = 6;
/// Back gear selector width (`0=None .. 3=ShoulderHolster`).
pub const BACK_GEAR_COUNT: u8 = 4;
/// Triangle budget per attachment GLB.
pub const ATTACHMENT_TRI_BUDGET: u32 = 250;
/// Vertex budget per attachment GLB.
pub const ATTACHMENT_VERT_BUDGET: u32 = 400;

/// Absolute path of the attachment directory relative to the chosen bundle root.
pub fn attachment_root() -> PathBuf {
    crate::runtime_paths::asset_path(ATTACHMENT_DIR)
}

/// Headwear selector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum HeadwearId {
    /// No headwear.
    #[default]
    None,
    /// Cloth cap with a forward brim.
    BaseballCap,
    /// Full-face rider helmet.
    MotorcycleHelmet,
    /// Police tactical dome with a face shield.
    RiotHelmet,
    /// Neon bar visor.
    CyberVisor,
    /// Knit beanie with a folded cuff.
    Beanie,
}

impl HeadwearId {
    /// Every selector value, in wire order.
    pub const ALL: [HeadwearId; HEADWEAR_COUNT as usize] = [
        HeadwearId::None,
        HeadwearId::BaseballCap,
        HeadwearId::MotorcycleHelmet,
        HeadwearId::RiotHelmet,
        HeadwearId::CyberVisor,
        HeadwearId::Beanie,
    ];

    /// Maps a wire selector; unknown values fall back to [`HeadwearId::None`].
    pub fn from_id(id: u8) -> Self {
        Self::ALL.get(id as usize).copied().unwrap_or(Self::None)
    }

    /// Wire selector value.
    pub fn id(self) -> u8 {
        Self::ALL.iter().position(|id| *id == self).unwrap_or(0) as u8
    }

    /// Stable lowercase key.
    pub fn key(self) -> &'static str {
        headwear_spec(self).map_or("none", |spec| spec.key)
    }

    /// HUD label.
    pub fn label(self) -> &'static str {
        headwear_spec(self).map_or("None", |spec| spec.label)
    }
}

/// Back gear selector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BackGearId {
    /// Nothing on the back.
    #[default]
    None,
    /// Boxy canvas courier pack.
    CourierBackpack,
    /// Cross-chest magazine sling.
    TacticalSling,
    /// Under-arm shoulder holster.
    ShoulderHolster,
}

impl BackGearId {
    /// Every selector value, in wire order.
    pub const ALL: [BackGearId; BACK_GEAR_COUNT as usize] = [
        BackGearId::None,
        BackGearId::CourierBackpack,
        BackGearId::TacticalSling,
        BackGearId::ShoulderHolster,
    ];

    /// Maps a wire selector; unknown values fall back to [`BackGearId::None`].
    pub fn from_id(id: u8) -> Self {
        Self::ALL.get(id as usize).copied().unwrap_or(Self::None)
    }

    /// Wire selector value.
    pub fn id(self) -> u8 {
        Self::ALL.iter().position(|id| *id == self).unwrap_or(0) as u8
    }

    /// Stable lowercase key.
    pub fn key(self) -> &'static str {
        back_gear_spec(self).map_or("none", |spec| spec.key)
    }

    /// HUD label.
    pub fn label(self) -> &'static str {
        back_gear_spec(self).map_or("None", |spec| spec.label)
    }
}

/// One attachment GLB and the bone it rides.
#[derive(Clone, Copy, Debug)]
pub struct AttachmentSpec {
    /// Wire selector value.
    pub id: u8,
    /// Stable lowercase key (also the GLB stem).
    pub key: &'static str,
    /// HUD label.
    pub label: &'static str,
    /// Repo-relative GLB path.
    pub glb: &'static str,
    /// Socket bone index in the CS3 17-bone rig.
    pub socket_bone: usize,
}

/// Headwear table (index = selector value, `None` slot has no mesh).
pub const HEADWEAR_SPECS: [Option<AttachmentSpec>; HEADWEAR_COUNT as usize] = [
    None,
    Some(AttachmentSpec {
        id: 1,
        key: "baseball_cap",
        label: "Baseball Cap",
        glb: "assets/characters/attachments/baseball_cap.glb",
        socket_bone: BONE_HEAD,
    }),
    Some(AttachmentSpec {
        id: 2,
        key: "motorcycle_helmet",
        label: "Motorcycle Helmet",
        glb: "assets/characters/attachments/motorcycle_helmet.glb",
        socket_bone: BONE_HEAD,
    }),
    Some(AttachmentSpec {
        id: 3,
        key: "riot_helmet",
        label: "Riot Helmet",
        glb: "assets/characters/attachments/riot_helmet.glb",
        socket_bone: BONE_HEAD,
    }),
    Some(AttachmentSpec {
        id: 4,
        key: "cyber_visor",
        label: "Cyber Visor",
        glb: "assets/characters/attachments/cyber_visor.glb",
        socket_bone: BONE_HEAD,
    }),
    Some(AttachmentSpec {
        id: 5,
        key: "beanie",
        label: "Beanie",
        glb: "assets/characters/attachments/beanie.glb",
        socket_bone: BONE_HEAD,
    }),
];

/// Back gear table (index = selector value, `None` slot has no mesh).
pub const BACK_GEAR_SPECS: [Option<AttachmentSpec>; BACK_GEAR_COUNT as usize] = [
    None,
    Some(AttachmentSpec {
        id: 1,
        key: "courier_backpack",
        label: "Courier Backpack",
        glb: "assets/characters/attachments/courier_backpack.glb",
        socket_bone: BONE_CHEST,
    }),
    Some(AttachmentSpec {
        id: 2,
        key: "tactical_sling",
        label: "Tactical Sling",
        glb: "assets/characters/attachments/tactical_sling.glb",
        socket_bone: BONE_CHEST,
    }),
    Some(AttachmentSpec {
        id: 3,
        key: "shoulder_holster",
        label: "Shoulder Holster",
        glb: "assets/characters/attachments/shoulder_holster.glb",
        socket_bone: BONE_CHEST,
    }),
];

/// Headwear spec lookup (`None` for "no headwear").
pub fn headwear_spec(id: HeadwearId) -> Option<&'static AttachmentSpec> {
    HEADWEAR_SPECS
        .get(id.id() as usize)
        .and_then(|spec| spec.as_ref())
}

/// Back gear spec lookup (`None` for "nothing on the back").
pub fn back_gear_spec(id: BackGearId) -> Option<&'static AttachmentSpec> {
    BACK_GEAR_SPECS
        .get(id.id() as usize)
        .and_then(|spec| spec.as_ref())
}

/// Sockets an appearance actually fills, in draw order: `(head, back)`.
///
/// This is the explicit "what is equipped" decision. A fresh character has
/// [`HeadwearId::None`] / [`BackGearId::None`], so both entries are `None` and
/// [`AttachmentLibrary::draws`] adds no meshes at all until the inventory
/// equips something. Pure, so the socket contract is testable without a rig or
/// a GPU.
pub fn populated_sockets(
    appearance: &CharacterAppearance,
) -> [Option<&'static AttachmentSpec>; MAX_ATTACHMENT_DRAWS] {
    [
        headwear_spec(appearance.headwear()),
        back_gear_spec(appearance.back_gear()),
    ]
}

/// Socket transform: `bone_world` scaled about the socket origin.
///
/// `socket_scale` is `CharacterAppearance::socket_scale()`, i.e. the rig height
/// over the 1.80 m authoring reference, so the same beanie fits the 2.00 m
/// Triads Guard.
pub fn socket_transform(bone_world: Mat4, socket_scale: f32) -> Mat4 {
    bone_world * Mat4::from_scale(Vec3::splat(socket_scale.max(0.01)))
}

/// One attachment draw command.
#[derive(Clone, Copy, Debug)]
pub struct AttachmentDraw {
    /// Mesh registered in the renderer.
    pub mesh_id: usize,
    /// Shared attachment palette material.
    pub material_id: usize,
    /// World transform for this socket.
    pub transform: Mat4,
}

/// At most two attachment draws per character, allocation free.
#[derive(Clone, Copy, Debug, Default)]
pub struct AttachmentDraws {
    entries: [Option<AttachmentDraw>; MAX_ATTACHMENT_DRAWS],
    len: usize,
}

impl AttachmentDraws {
    /// Empty draw list.
    pub const fn new() -> Self {
        Self {
            entries: [None; MAX_ATTACHMENT_DRAWS],
            len: 0,
        }
    }

    fn push(&mut self, draw: AttachmentDraw) {
        if self.len < MAX_ATTACHMENT_DRAWS {
            self.entries[self.len] = Some(draw);
            self.len += 1;
        }
    }

    /// Number of draws.
    pub fn len(&self) -> usize {
        self.len
    }

    /// True when the appearance has neither headwear nor back gear.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Draw by index.
    pub fn get(&self, index: usize) -> Option<&AttachmentDraw> {
        self.entries.get(index).and_then(|entry| entry.as_ref())
    }

    /// Iterates the live draws.
    pub fn iter(&self) -> impl Iterator<Item = &AttachmentDraw> {
        self.entries
            .iter()
            .take(self.len)
            .filter_map(|e| e.as_ref())
    }
}

/// Loaded attachment meshes plus their shared palette material.
///
/// Load once at startup and keep it alive; every customised character then only
/// needs [`AttachmentLibrary::draws`].
pub struct AttachmentLibrary {
    material_id: usize,
    headwear_meshes: [Option<usize>; HEADWEAR_COUNT as usize],
    back_gear_meshes: [Option<usize>; BACK_GEAR_COUNT as usize],
}

impl AttachmentLibrary {
    /// Loads the shared palette material and every attachment GLB.
    ///
    /// Missing files are skipped (the selector simply renders nothing), so a
    /// trimmed asset pack never blocks startup.
    pub fn load(renderer: &mut Renderer, dir: &Path) -> Option<Self> {
        let albedo = image::open(dir.join("albedo.png")).ok()?.to_rgba8();
        let orm = image::open(dir.join("rough.png")).ok()?.to_rgba8();
        let material = PbrMaterial::from_rgba_images(
            &renderer.ctx.device,
            &renderer.ctx.queue,
            &renderer.mat_layout,
            Some((albedo.width(), albedo.height(), albedo.as_raw().as_slice())),
            None,
            Some((orm.width(), orm.height(), orm.as_raw().as_slice())),
            Vec3::ONE,
            1.0,
            0.0,
        );
        let material_id = renderer.add_material(material);

        let mut headwear_meshes = [None; HEADWEAR_COUNT as usize];
        for (slot, spec) in HEADWEAR_SPECS.iter().enumerate() {
            if let Some(spec) = spec {
                headwear_meshes[slot] = load_attachment_mesh(renderer, dir, spec);
            }
        }
        let mut back_gear_meshes = [None; BACK_GEAR_COUNT as usize];
        for (slot, spec) in BACK_GEAR_SPECS.iter().enumerate() {
            if let Some(spec) = spec {
                back_gear_meshes[slot] = load_attachment_mesh(renderer, dir, spec);
            }
        }

        Some(Self {
            material_id,
            headwear_meshes,
            back_gear_meshes,
        })
    }

    /// Shared attachment palette material id.
    pub fn material_id(&self) -> usize {
        self.material_id
    }

    /// Mesh id for one headwear selector.
    pub fn headwear_mesh(&self, id: HeadwearId) -> Option<usize> {
        self.headwear_meshes
            .get(id.id() as usize)
            .copied()
            .flatten()
    }

    /// Mesh id for one back gear selector.
    pub fn back_gear_mesh(&self, id: BackGearId) -> Option<usize> {
        self.back_gear_meshes
            .get(id.id() as usize)
            .copied()
            .flatten()
    }

    /// Socket draws for one character.
    ///
    /// `char_world` is the same world matrix the skinned body is drawn with
    /// (including the build-preset scale), so the sockets stay welded to the
    /// shoulders and head under every preset.
    pub fn draws(
        &self,
        appearance: &CharacterAppearance,
        rig: &RiggedCharacter,
        char_world: Mat4,
    ) -> AttachmentDraws {
        let app = appearance.sanitized();
        let scale = app.socket_scale();
        let mut draws = AttachmentDraws::new();

        let [head, back] = populated_sockets(&app);
        for (spec, mesh_id) in [
            (head, self.headwear_mesh(app.headwear())),
            (back, self.back_gear_mesh(app.back_gear())),
        ] {
            let (Some(spec), Some(mesh_id)) = (spec, mesh_id) else {
                continue;
            };
            draws.push(AttachmentDraw {
                mesh_id,
                material_id: self.material_id,
                transform: socket_transform(
                    rig.bone_world_matrix(char_world, spec.socket_bone),
                    scale,
                ),
            });
        }
        draws
    }
}

/// Loads one static attachment GLB into a renderer mesh.
fn load_attachment_mesh(
    renderer: &mut Renderer,
    dir: &Path,
    spec: &AttachmentSpec,
) -> Option<usize> {
    let file = dir.join(format!("{}.glb", spec.key));
    let (doc, buffers, _images) = gltf::import(&file).ok()?;
    let mut verts: Vec<Vertex> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    for mesh in doc.meshes() {
        for prim in mesh.primitives() {
            let reader = prim.reader(|b| Some(&buffers[b.index()]));
            let positions: Vec<[f32; 3]> = reader.read_positions()?.collect();
            let normals: Vec<[f32; 3]> = reader
                .read_normals()
                .map(|n| n.collect())
                .unwrap_or_else(|| vec![[0.0, 1.0, 0.0]; positions.len()]);
            let uvs: Vec<[f32; 2]> = reader
                .read_tex_coords(0)
                .map(|t| t.into_f32().collect())
                .unwrap_or_else(|| vec![[0.0, 0.0]; positions.len()]);
            let base = verts.len() as u32;
            for index in 0..positions.len() {
                verts.push(Vertex {
                    pos: positions[index],
                    normal: normals[index],
                    uv: uvs[index],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                });
            }
            let prim_indices = reader.read_indices()?.into_u32();
            indices.extend(prim_indices.map(|i| base + i));
        }
    }
    if verts.is_empty() || indices.is_empty() {
        return None;
    }
    let mesh_id = renderer.add_mesh(GpuMesh::from_raw_dynamic(
        &renderer.ctx.device,
        spec.key,
        &verts,
        &indices,
    ));
    Some(mesh_id)
}

/// Triangle / vertex / bbox stats for one attachment GLB (CPU only, no GPU).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AttachmentStats {
    /// Triangle count.
    pub triangles: u32,
    /// Vertex count.
    pub vertices: u32,
    /// Draw call count (primitives with a material).
    pub primitives: u32,
    /// Local-space bounding box.
    pub bbox_min: [f32; 3],
    /// Local-space bounding box.
    pub bbox_max: [f32; 3],
}

/// Reads an attachment GLB without touching the GPU (tests and tooling).
pub fn read_attachment_stats(path: &Path) -> Option<AttachmentStats> {
    let (doc, buffers, _images) = gltf::import(path).ok()?;
    let mut stats = AttachmentStats {
        bbox_min: [f32::MAX; 3],
        bbox_max: [f32::MIN; 3],
        ..AttachmentStats::default()
    };
    for mesh in doc.meshes() {
        for prim in mesh.primitives() {
            let reader = prim.reader(|b| Some(&buffers[b.index()]));
            let positions: Vec<[f32; 3]> = reader.read_positions()?.collect();
            stats.vertices += positions.len() as u32;
            stats.primitives += 1;
            stats.triangles += reader.read_indices()?.into_u32().count() as u32 / 3;
            for position in positions {
                for axis in 0..3 {
                    stats.bbox_min[axis] = stats.bbox_min[axis].min(position[axis]);
                    stats.bbox_max[axis] = stats.bbox_max[axis].max(position[axis]);
                }
            }
        }
    }
    Some(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character_rig::BONE_COUNT;
    use std::fs;

    #[test]
    fn selector_tables_round_trip_and_cover_every_id() {
        for (index, id) in HeadwearId::ALL.iter().enumerate() {
            assert_eq!(id.id() as usize, index);
            assert_eq!(HeadwearId::from_id(index as u8), *id);
            if index > 0 {
                let spec = headwear_spec(*id).expect("non-empty headwear has a spec");
                assert_eq!(spec.id as usize, index);
                assert_eq!(spec.socket_bone, BONE_HEAD);
                assert_eq!(spec.socket_bone, 4);
            } else {
                assert!(headwear_spec(*id).is_none());
                assert_eq!(id.key(), "none");
            }
        }
        for (index, id) in BackGearId::ALL.iter().enumerate() {
            assert_eq!(id.id() as usize, index);
            assert_eq!(BackGearId::from_id(index as u8), *id);
            if index > 0 {
                let spec = back_gear_spec(*id).expect("non-empty back gear has a spec");
                assert_eq!(spec.id as usize, index);
                assert_eq!(spec.socket_bone, BONE_CHEST);
                assert_eq!(spec.socket_bone, 2);
            } else {
                assert!(back_gear_spec(*id).is_none());
            }
        }
        // Unknown selectors never panic.
        assert_eq!(HeadwearId::from_id(99), HeadwearId::None);
        assert_eq!(BackGearId::from_id(99), BackGearId::None);
    }

    #[test]
    fn every_attachment_glb_is_within_budget() {
        let root = attachment_root();
        let mut total_tris = 0;
        let mut total_bytes = 0;
        for spec in HEADWEAR_SPECS
            .iter()
            .chain(BACK_GEAR_SPECS.iter())
            .flatten()
        {
            let path = root.join(format!("{}.glb", spec.key));
            assert!(path.is_file(), "{} is missing", path.display());
            let stats = read_attachment_stats(&path).expect("attachment GLB parses");
            assert_eq!(stats.primitives, 1, "{}: one primitive", spec.key);
            assert!(
                stats.triangles <= ATTACHMENT_TRI_BUDGET,
                "{}: {} tris > budget {ATTACHMENT_TRI_BUDGET}",
                spec.key,
                stats.triangles
            );
            assert!(
                stats.vertices <= ATTACHMENT_VERT_BUDGET,
                "{}: {} verts > budget {ATTACHMENT_VERT_BUDGET}",
                spec.key,
                stats.vertices
            );
            assert_eq!(
                spec.glb,
                format!("{ATTACHMENT_DIR}/{}.glb", spec.key),
                "{}: GLB path follows the stem",
                spec.key
            );
            total_tris += stats.triangles;
            total_bytes += fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        }
        // 8 attachments, <= 250 tris each, all inside the shared palette budget.
        assert!(total_tris > 0);
        assert!(total_tris <= 8 * ATTACHMENT_TRI_BUDGET);
        assert!(
            total_bytes < 1_000_000,
            "attachments total {total_bytes} bytes"
        );
    }

    #[test]
    fn head_attachments_sit_around_the_skull_and_back_gear_behind_the_chest() {
        let root = attachment_root();
        for spec in HEADWEAR_SPECS.iter().flatten() {
            let stats = read_attachment_stats(&root.join(format!("{}.glb", spec.key))).unwrap();
            // The head bone origin is at the neck (y=1.62 m); the skull mesh
            // spans roughly +0.02 .. +0.18 m in bone-local space.
            assert!(
                stats.bbox_max[1] <= 0.30 && stats.bbox_min[1] >= -0.10,
                "{}: headwear bbox y {}..{}",
                spec.key,
                stats.bbox_min[1],
                stats.bbox_max[1]
            );
            assert!(
                stats.bbox_max[0] - stats.bbox_min[0] <= 0.40,
                "{}: headwear is too wide",
                spec.key
            );
        }
        for spec in BACK_GEAR_SPECS.iter().flatten() {
            let stats = read_attachment_stats(&root.join(format!("{}.glb", spec.key))).unwrap();
            // Chest bone origin is y=1.30 m; back gear hangs between the
            // shoulder blades and the lower back, behind the torso (-Z).
            assert!(
                stats.bbox_min[1] >= -0.35 && stats.bbox_max[1] <= 0.30,
                "{}: back gear bbox y {}..{}",
                spec.key,
                stats.bbox_min[1],
                stats.bbox_max[1]
            );
            assert!(
                stats.bbox_min[2] <= -0.02,
                "{}: back gear must sit behind the torso",
                spec.key
            );
        }
    }

    #[test]
    fn attachment_manifest_matches_the_generated_files() {
        let root = attachment_root();
        let manifest_path = root.join("attachments_manifest.json");
        let text = fs::read_to_string(&manifest_path).expect("attachments manifest");
        let manifest: serde_json::Value = serde_json::from_str(&text).expect("manifest JSON");
        let items = manifest["items"].as_array().expect("items array");
        assert_eq!(items.len(), 8, "five headwear + three back gear");
        for item in items {
            let key = item["id"].as_str().unwrap();
            let stats = read_attachment_stats(&root.join(format!("{key}.glb"))).unwrap();
            assert_eq!(item["triangles"].as_u64().unwrap() as u32, stats.triangles);
            assert_eq!(item["vertices"].as_u64().unwrap() as u32, stats.vertices);
            assert_eq!(item["draw_calls"].as_u64().unwrap(), 1);
            assert!(item["triangles"].as_u64().unwrap() <= 250);
            let socket = item["socket_bone"].as_u64().unwrap() as usize;
            assert!(socket == BONE_HEAD || socket == BONE_CHEST);
        }
        assert!(root.join("albedo.png").is_file());
        assert!(root.join("rough.png").is_file());
    }

    #[test]
    fn socket_transform_scales_about_the_bone_origin() {
        let identity = socket_transform(Mat4::IDENTITY, 1.0);
        assert_eq!(identity, Mat4::IDENTITY);

        let bone = Mat4::from_translation(Vec3::new(0.0, 1.62, 0.01));
        let scaled = socket_transform(bone, 2.0 / 1.8);
        let origin = scaled.transform_point3(Vec3::ZERO);
        assert!((origin - Vec3::new(0.0, 1.62, 0.01)).length() < 1e-6);
        // A 0.20 m local offset becomes 0.20 * (2.0 / 1.8) in world space.
        let top = scaled.transform_point3(Vec3::new(0.0, 0.20, 0.0));
        assert!((top.y - (1.62 + 0.20 * 2.0 / 1.8)).abs() < 1e-6);

        // Degenerate scales are clamped instead of flipping the mesh.
        let degenerate = socket_transform(Mat4::IDENTITY, 0.0);
        assert!(degenerate.to_cols_array()[0] > 0.0);
    }

    #[test]
    fn socket_bones_are_the_documented_rig_indices() {
        assert_eq!(BONE_HEAD, 4);
        assert_eq!(BONE_CHEST, 2);
        assert!(BONE_HEAD < BONE_COUNT && BONE_CHEST < BONE_COUNT);
    }

    /// World-space box of one attachment on the reference skeleton: the socket
    /// origin at the documented chest / head height, scaled by
    /// `CharacterAppearance::socket_scale()` exactly like the renderer does.
    fn world_bbox(spec: &AttachmentSpec, bone_y: f32, scale: f32) -> (Vec3, Vec3) {
        let stats = read_attachment_stats(&attachment_root().join(format!("{}.glb", spec.key)))
            .expect("attachment GLB parses");
        let socket = socket_transform(Mat4::from_translation(Vec3::new(0.0, bone_y, 0.0)), scale);
        let mut min = Vec3::splat(f32::MAX);
        let mut max = Vec3::splat(f32::MIN);
        for corner in 0..8 {
            let point = Vec3::new(
                if corner & 1 == 0 {
                    stats.bbox_min[0]
                } else {
                    stats.bbox_max[0]
                },
                if corner & 2 == 0 {
                    stats.bbox_min[1]
                } else {
                    stats.bbox_max[1]
                },
                if corner & 4 == 0 {
                    stats.bbox_min[2]
                } else {
                    stats.bbox_max[2]
                },
            );
            let world = socket.transform_point3(point);
            min = min.min(world);
            max = max.max(world);
        }
        (min, max)
    }

    #[test]
    fn attachment_world_boxes_stay_human_scale_on_the_reference_rig() {
        let scale = CharacterAppearance::DEFAULT.socket_scale();
        assert!((scale - 1.0).abs() < 1e-6, "1.80 m rig scale {scale}");

        // v0.2.13 item 2: the boot look is bare, so neither socket is filled
        // until the inventory equips something.
        let default = CharacterAppearance::player_default();
        assert_eq!(default.equipment(), (HeadwearId::None, BackGearId::None));
        let sockets = populated_sockets(&default);
        assert!(
            sockets[0].is_none() && sockets[1].is_none(),
            "a fresh character must not spawn a cap or a backpack"
        );

        // Back gear: a real backpack silhouette (0.35-0.45 w, 0.45-0.55 h,
        // 0.15-0.25 d) that hangs behind the spine and stays on the torso band.
        for spec in BACK_GEAR_SPECS.iter().flatten() {
            let (min, max) = world_bbox(spec, 1.30, scale);
            let size = max - min;
            assert!(
                size.x <= 0.45 && size.y <= 0.55 && size.z <= 0.25,
                "{}: world box {:.3} x {:.3} x {:.3} m",
                spec.key,
                size.x,
                size.y,
                size.z
            );
            assert!(
                min.y >= 0.85 && max.y <= 1.60,
                "{}: back gear y {:.3}..{:.3}",
                spec.key,
                min.y,
                max.y
            );
            assert!(
                min.z >= -0.40 && max.z <= 0.06,
                "{}: back gear z {:.3}..{:.3}",
                spec.key,
                min.z,
                max.z
            );
        }

        // The courier pack is the backpack the inventory offers: flush against
        // the upper back (front face just behind the torso surface) and inside
        // the shoulder width, never a socket-scaled slab.
        let spec = back_gear_spec(BackGearId::CourierBackpack).unwrap();
        let (min, max) = world_bbox(spec, 1.30, scale);
        let size = max - min;
        assert!(
            (0.35..=0.45).contains(&size.x)
                && (0.45..=0.55).contains(&size.y)
                && (0.15..=0.20).contains(&size.z),
            "courier backpack {:.3} x {:.3} x {:.3} m",
            size.x,
            size.y,
            size.z
        );
        assert!(
            max.z <= -0.08,
            "courier backpack front face {:.3} m is inside the torso",
            max.z
        );

        // Headwear: sits on the skull without a socket-scale blowup.
        for spec in HEADWEAR_SPECS.iter().flatten() {
            let (min, max) = world_bbox(spec, 1.62, scale);
            let size = max - min;
            assert!(
                size.x <= 0.40 && size.y <= 0.34 && size.z <= 0.40,
                "{}: headwear world box {:.3} x {:.3} x {:.3} m",
                spec.key,
                size.x,
                size.y,
                size.z
            );
            assert!(
                min.y >= 1.50 && max.y <= 1.90,
                "{}: headwear y {:.3}..{:.3}",
                spec.key,
                min.y,
                max.y
            );
        }
    }
}
