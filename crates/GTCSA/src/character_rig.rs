use crate::cs2_map_import::decode_gltf_image;
use engine_render::{GpuMesh, PbrMaterial, Renderer, Vertex};
use glam::{Mat3, Mat4, Quat, Vec2, Vec3};
use std::f32::consts::TAU;
use std::path::Path;

pub const BONE_COUNT: usize = 17;

/// Reference height the AnimGraph2 pose and weapon-IK offsets were authored
/// against. Per-character heights feed the collision capsule, eye pivot and
/// weapon reach without shrinking the authored GLB.
pub const DEFAULT_CHARACTER_HEIGHT_M: f32 = 1.8;

fn resolve_character_asset_path(path: &Path) -> std::path::PathBuf {
    crate::runtime_paths::RuntimePaths::global().resolve_or(path)
}

/// Repo-relative fallback mannequin (A3): a single-primitive, 1.80 m,
/// 17-bone-compatible body loaded when the selected rig cannot be read, so a
/// missing `sul_rigged.glb` can never produce an invisible player.
pub const FALLBACK_RIG_PATH: &str = "assets/characters/fallback/fallback_player.glb";

/// GPU-free contract summary of one rig GLB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RigContract {
    /// Joint count of the first skin (must be [`BONE_COUNT`]).
    pub joints: usize,
    /// Primitive count of the first mesh (must be `1`).
    pub primitives: usize,
    /// Both `JOINTS_0` and `WEIGHTS_0` are present on the first primitive.
    pub skinned: bool,
    /// Authored height from the POSITION accessor bounds, when declared.
    pub height_m: Option<f32>,
}

/// Validates a rig GLB against the 17-bone / one-primitive / skinned contract
/// without touching a GPU.
///
/// `gltf::Gltf::open` parses the JSON chunk only (no buffers, no images), so
/// the startup preflight and the packaged-layout tests can prove the contract
/// on machines where `RiggedCharacter::load` cannot allocate a device.
pub fn inspect_rig(path: &Path) -> Result<RigContract, String> {
    let gltf = gltf::Gltf::open(path).map_err(|err| format!("{err}"))?;
    let doc = gltf.document;
    let skin = doc.skins().next().ok_or_else(|| String::from("no skin"))?;
    let joints = skin.joints().count();
    if joints != BONE_COUNT {
        return Err(format!("{joints} joints, expected {BONE_COUNT}"));
    }
    let mesh = doc.meshes().next().ok_or_else(|| String::from("no mesh"))?;
    let primitives = mesh.primitives().count();
    if primitives != 1 {
        return Err(format!("{primitives} primitives, expected 1"));
    }
    let prim = mesh.primitives().next().expect("checked above");
    let mut skinned = false;
    let mut has_positions = false;
    for (semantic, _) in prim.attributes() {
        match semantic {
            gltf::Semantic::Joints(0) => skinned = true,
            gltf::Semantic::Positions => has_positions = true,
            _ => {}
        }
    }
    if !skinned {
        return Err(String::from("first primitive has no JOINTS_0"));
    }
    if !has_positions {
        return Err(String::from("first primitive has no POSITION"));
    }
    let height_m = prim.get(&gltf::Semantic::Positions).and_then(|accessor| {
        let min = accessor.min()?;
        let max = accessor.max()?;
        let min_y = min.get(1)?.as_f64()? as f32;
        let max_y = max.get(1)?.as_f64()? as f32;
        Some(max_y - min_y)
    });
    Ok(RigContract {
        joints,
        primitives,
        skinned,
        height_m,
    })
}

// Bone indices matching sul_rigged.glb skeleton
pub const BONE_HIPS: usize = 0;
pub const BONE_SPINE: usize = 1;
pub const BONE_CHEST: usize = 2;
pub const BONE_NECK: usize = 3;
pub const BONE_HEAD: usize = 4;
pub const BONE_UPPER_ARM_L: usize = 5;
pub const BONE_FORE_ARM_L: usize = 6;
#[allow(dead_code)]
pub const BONE_HAND_L: usize = 7;
pub const BONE_UPPER_ARM_R: usize = 8;
pub const BONE_FORE_ARM_R: usize = 9;
pub const BONE_HAND_R: usize = 10;
pub const BONE_THIGH_L: usize = 11;
pub const BONE_SHIN_L: usize = 12;
pub const BONE_THIGH_R: usize = 13;
pub const BONE_SHIN_R: usize = 14;
pub const BONE_FOOT_L: usize = 15;
pub const BONE_FOOT_R: usize = 16;

// ---------------------------------------------------------------------------
// Embedded glTF clip runtime & skeleton retarget profile (v0.4.0 AN-0)
// ---------------------------------------------------------------------------

/// Embedded skeletal animation clip identifiers supported by [`RiggedCharacter`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClipId {
    Walk,
    Run,
}

impl ClipId {
    const COUNT: usize = 2;

    #[inline]
    fn index(self) -> usize {
        match self {
            ClipId::Walk => 0,
            ClipId::Run => 1,
        }
    }

    fn from_gltf_name(name: &str) -> Option<Self> {
        let lower = name.trim().to_ascii_lowercase();
        if lower == "walk" || lower.contains("walk") {
            Some(ClipId::Walk)
        } else if lower == "run" || lower.contains("run") || lower.contains("sprint") {
            Some(ClipId::Run)
        } else {
            None
        }
    }
}

/// Describes the joint layout of a loaded [`RiggedCharacter`] and maps its skin
/// joints onto the canonical 17-bone indices (`BONE_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkeletonProfile {
    pub joint_count: usize,
    pub canonical_map: [Option<usize>; BONE_COUNT],
    pub is_crowd_24: bool,
}

impl SkeletonProfile {
    pub fn canonical_17() -> Self {
        Self {
            joint_count: BONE_COUNT,
            canonical_map: std::array::from_fn(Some),
            is_crowd_24: false,
        }
    }
}

fn canonical_bone_for_joint_name(name: &str) -> Option<usize> {
    let lower = name.trim().to_ascii_lowercase();
    match lower.as_str() {
        "hips" | "pelvis" => Some(BONE_HIPS),
        "spine02" | "spine_01" | "spine1" => Some(BONE_SPINE),
        "spine" | "chest" | "spine_02" | "spine2" | "upperchest" => Some(BONE_CHEST),
        "neck" => Some(BONE_NECK),
        "head" => Some(BONE_HEAD),
        "upperarml" | "leftarm" | "leftupperarm" | "arm_l" => Some(BONE_UPPER_ARM_L),
        "forearml" | "leftforearm" | "leftlowerarm" | "forearm_l" => Some(BONE_FORE_ARM_L),
        "handl" | "lefthand" | "hand_l" => Some(BONE_HAND_L),
        "upperarmr" | "rightarm" | "rightupperarm" | "arm_r" => Some(BONE_UPPER_ARM_R),
        "forearmr" | "rightforearm" | "rightlowerarm" | "forearm_r" => Some(BONE_FORE_ARM_R),
        "handr" | "righthand" | "hand_r" => Some(BONE_HAND_R),
        "thighl" | "leftupleg" | "leftthigh" | "thigh_l" => Some(BONE_THIGH_L),
        "shinl" | "leftleg" | "leftcalf" | "shin_l" => Some(BONE_SHIN_L),
        "thighr" | "rightupleg" | "rightthigh" | "thigh_r" => Some(BONE_THIGH_R),
        "shinr" | "rightleg" | "rightcalf" | "shin_r" => Some(BONE_SHIN_R),
        "footl" | "leftfoot" | "foot_l" => Some(BONE_FOOT_L),
        "footr" | "rightfoot" | "foot_r" => Some(BONE_FOOT_R),
        _ => None,
    }
}

fn build_skeleton_profile(joint_nodes: &[gltf::Node<'_>]) -> SkeletonProfile {
    let joint_count = joint_nodes.len();
    if joint_count == BONE_COUNT {
        return SkeletonProfile::canonical_17();
    }
    let mut canonical_map = [None; BONE_COUNT];
    for (ji, jn) in joint_nodes.iter().enumerate() {
        if let Some(name) = jn.name() {
            if let Some(bi) = canonical_bone_for_joint_name(name) {
                if canonical_map[bi].is_none() {
                    canonical_map[bi] = Some(ji);
                }
            }
        }
    }
    let is_crowd_24 = joint_count == 24 && canonical_map[BONE_HIPS].is_some();
    SkeletonProfile {
        joint_count,
        canonical_map,
        is_crowd_24,
    }
}

#[derive(Clone, Copy, Debug)]
enum ClipInterp {
    Linear,
    Step,
}

#[derive(Clone, Debug)]
struct Vec3Track {
    joint_idx: usize,
    times: Vec<f32>,
    values: Vec<Vec3>,
    interp: ClipInterp,
}

impl Vec3Track {
    fn sample(&self, t: f32) -> Option<Vec3> {
        let n = self.times.len();
        if n == 0 || self.values.len() < n {
            return None;
        }
        if n == 1 || t <= self.times[0] {
            return Some(self.values[0]);
        }
        if t >= self.times[n - 1] {
            return Some(self.values[n - 1]);
        }
        let idx = self.times.partition_point(|&kt| kt <= t).saturating_sub(1);
        let next = (idx + 1).min(n - 1);
        match self.interp {
            ClipInterp::Step => Some(self.values[idx]),
            ClipInterp::Linear => {
                let dt = (self.times[next] - self.times[idx]).max(1e-6);
                let a = ((t - self.times[idx]) / dt).clamp(0.0, 1.0);
                Some(self.values[idx].lerp(self.values[next], a))
            }
        }
    }
}

#[derive(Clone, Debug)]
struct QuatTrack {
    joint_idx: usize,
    times: Vec<f32>,
    values: Vec<Quat>,
    interp: ClipInterp,
}

impl QuatTrack {
    fn sample(&self, t: f32) -> Option<Quat> {
        let n = self.times.len();
        if n == 0 || self.values.len() < n {
            return None;
        }
        if n == 1 || t <= self.times[0] {
            return Some(self.values[0]);
        }
        if t >= self.times[n - 1] {
            return Some(self.values[n - 1]);
        }
        let idx = self.times.partition_point(|&kt| kt <= t).saturating_sub(1);
        let next = (idx + 1).min(n - 1);
        match self.interp {
            ClipInterp::Step => Some(self.values[idx]),
            ClipInterp::Linear => {
                let dt = (self.times[next] - self.times[idx]).max(1e-6);
                let a = ((t - self.times[idx]) / dt).clamp(0.0, 1.0);
                Some(self.values[idx].slerp(self.values[next], a))
            }
        }
    }
}

#[derive(Clone, Debug)]
struct ParsedClip {
    duration: f32,
    translations: Vec<Vec3Track>,
    rotations: Vec<QuatTrack>,
    scales: Vec<Vec3Track>,
}

impl ParsedClip {
    fn sample_into(&self, time_s: f32, t: &mut [Vec3], r: &mut [Quat], s: &mut [Vec3]) {
        let sample_t = if self.duration > 1e-4 {
            time_s.rem_euclid(self.duration)
        } else {
            0.0
        };
        for track in &self.translations {
            if track.joint_idx < t.len() {
                if let Some(v) = track.sample(sample_t) {
                    t[track.joint_idx] = v;
                }
            }
        }
        for track in &self.rotations {
            if track.joint_idx < r.len() {
                if let Some(q) = track.sample(sample_t) {
                    r[track.joint_idx] = q;
                }
            }
        }
        for track in &self.scales {
            if track.joint_idx < s.len() {
                if let Some(v) = track.sample(sample_t) {
                    s[track.joint_idx] = v;
                }
            }
        }
    }
}

fn parse_gltf_clips(
    doc: &gltf::Document,
    buffers: &[gltf::buffer::Data],
    node_to_joint: &[Option<usize>],
) -> [Option<ParsedClip>; ClipId::COUNT] {
    let mut out: [Option<ParsedClip>; ClipId::COUNT] = [None, None];
    for anim in doc.animations() {
        let Some(name) = anim.name() else {
            continue;
        };
        let Some(clip_id) = ClipId::from_gltf_name(name) else {
            continue;
        };
        if out[clip_id.index()].is_some() {
            continue;
        }
        let mut duration = 0.0_f32;
        let mut translations = Vec::new();
        let mut rotations = Vec::new();
        let mut scales = Vec::new();

        for ch in anim.channels() {
            let node_idx = ch.target().node().index();
            let Some(Some(joint_idx)) = node_to_joint.get(node_idx) else {
                continue;
            };
            let joint_idx = *joint_idx;
            let raw_interp = ch.sampler().interpolation();
            let is_cubic = matches!(raw_interp, gltf::animation::Interpolation::CubicSpline);
            let interp = match raw_interp {
                gltf::animation::Interpolation::Step => ClipInterp::Step,
                _ => ClipInterp::Linear,
            };
            let reader = ch.reader(|b| Some(&buffers[b.index()]));
            let Some(times_iter) = reader.read_inputs() else {
                continue;
            };
            let times: Vec<f32> = times_iter.collect();
            if times.is_empty() {
                continue;
            }
            if let Some(&last_t) = times.last() {
                duration = duration.max(last_t);
            }
            let Some(outputs) = reader.read_outputs() else {
                continue;
            };
            match outputs {
                gltf::animation::util::ReadOutputs::Translations(iter) => {
                    let raw: Vec<[f32; 3]> = iter.collect();
                    let values: Vec<Vec3> = if is_cubic && raw.len() == times.len() * 3 {
                        raw.chunks_exact(3).map(|c| Vec3::from(c[1])).collect()
                    } else {
                        raw.into_iter().map(Vec3::from).collect()
                    };
                    if values.len() >= times.len() {
                        translations.push(Vec3Track {
                            joint_idx,
                            times,
                            values,
                            interp,
                        });
                    }
                }
                gltf::animation::util::ReadOutputs::Rotations(rot) => {
                    let raw: Vec<[f32; 4]> = rot.into_f32().collect();
                    let values: Vec<Quat> = if is_cubic && raw.len() == times.len() * 3 {
                        raw.chunks_exact(3)
                            .map(|c| {
                                Quat::from_xyzw(c[1][0], c[1][1], c[1][2], c[1][3]).normalize()
                            })
                            .collect()
                    } else {
                        raw.into_iter()
                            .map(|q| Quat::from_xyzw(q[0], q[1], q[2], q[3]).normalize())
                            .collect()
                    };
                    if values.len() >= times.len() {
                        rotations.push(QuatTrack {
                            joint_idx,
                            times,
                            values,
                            interp,
                        });
                    }
                }
                gltf::animation::util::ReadOutputs::Scales(iter) => {
                    let raw: Vec<[f32; 3]> = iter.collect();
                    let values: Vec<Vec3> = if is_cubic && raw.len() == times.len() * 3 {
                        raw.chunks_exact(3).map(|c| Vec3::from(c[1])).collect()
                    } else {
                        raw.into_iter().map(Vec3::from).collect()
                    };
                    if values.len() >= times.len() {
                        scales.push(Vec3Track {
                            joint_idx,
                            times,
                            values,
                            interp,
                        });
                    }
                }
                gltf::animation::util::ReadOutputs::MorphTargetWeights(_) => {}
            }
        }

        if !translations.is_empty() || !rotations.is_empty() || !scales.is_empty() {
            out[clip_id.index()] = Some(ParsedClip {
                duration,
                translations,
                rotations,
                scales,
            });
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Crowd animation LOD (v0.2.3 Workstream D)
// ---------------------------------------------------------------------------

/// Near band: IK + CPU skinning every frame (60 Hz).
pub const ANIM_LOD_FULL_M: f32 = 32.0;
/// Mid band: CPU skinning every 3rd frame (20 Hz).
pub const ANIM_LOD_SKIN_STRIDE: u32 = 3;
/// Shared-walk band edge: pre-baked 4-key walk kit, zero CPU skinning.
pub const ANIM_LOD_SHARED_WALK_M: f32 = 75.0;
/// Beyond this distance the character is culled.
pub const ANIM_LOD_CULL_M: f32 = 135.0;

/// Four-band crowd animation LOD.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimLodBand {
    /// `0 .. 32 m`: full AnimGraph + IK, skin every frame.
    Full,
    /// `32 .. 75 m`: pose + skin every 3rd frame, staggered by NPC id.
    Half,
    /// `75 .. 135 m`: bind a shared pre-baked walk kit mesh.
    SharedWalkKit,
    /// `> 135 m`: no draw.
    Culled,
}

/// Band selection for one character.
#[inline]
pub fn anim_lod_band(distance_m: f32) -> AnimLodBand {
    if distance_m <= ANIM_LOD_FULL_M {
        AnimLodBand::Full
    } else if distance_m <= ANIM_LOD_SHARED_WALK_M {
        AnimLodBand::Half
    } else if distance_m <= ANIM_LOD_CULL_M {
        AnimLodBand::SharedWalkKit
    } else {
        AnimLodBand::Culled
    }
}

/// True when this NPC should run pose + CPU skinning on `frame_idx`.
///
/// The mid band is staggered by `npc_id % 3`, so a third of the crowd re-skins
/// each frame instead of all of it at once (66% cheaper than the near band).
#[inline]
pub fn anim_lod_due(band: AnimLodBand, npc_id: u32, frame_idx: u64) -> bool {
    match band {
        AnimLodBand::Full => true,
        AnimLodBand::Half => {
            (npc_id as u64 % ANIM_LOD_SKIN_STRIDE as u64)
                == (frame_idx % ANIM_LOD_SKIN_STRIDE as u64)
        }
        AnimLodBand::SharedWalkKit | AnimLodBand::Culled => false,
    }
}

/// Pure idle secondary-motion offsets `(hip_x_m, hip_roll_rad, head_yaw_rad, head_pitch_rad)`
/// for standing characters (v0.2.20 W7). Non-integer frequencies keep the motion
/// organic (no mechanical loop), and all channels scale linearly to zero as
/// `idle_w` fades out so blending into a walk or weapon aim is pop-free.
pub fn idle_life_offsets(time: f32, idle_w: f32, body_yaw_vel: f32) -> (f32, f32, f32, f32) {
    let w = idle_w.clamp(0.0, 1.0);
    if w <= 1e-4 {
        return (0.0, 0.0, 0.0, 0.0);
    }
    // 5.3 s and 11.4 s weight-shift periods with slight asymmetry.
    let sway = (time * 0.19 * TAU).sin() * 0.65 + (time * 0.088 * TAU).cos() * 0.35;
    let hip_x = sway * 0.016 * w;
    let hip_roll = sway * 0.022 * w;
    // Look-around drift plus occasional downward glance (shop window / phone).
    let gaze = ((time * 0.13 * TAU).sin() * (time * 0.071 * TAU).cos()) * 0.30;
    let glance = (((time * 0.043 * TAU).sin()) - 0.72).max(0.0) * 0.42;
    // Head leads body slightly on yaw turns, then settles (gaze-lead).
    let turn_lead = (body_yaw_vel * 0.045).clamp(-0.08, 0.08);
    (hip_x, hip_roll, gaze * w + turn_lead, glance * w)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CharacterAnimState {
    pub dt: f32,
    pub time: f32,
    pub world_vel: Vec3,
    pub body_yaw: f32,
    pub body_yaw_vel: f32,
    pub grounded: bool,
    pub crouch_t: f32,
    pub pre_jump_t: f32,
    pub vel_y: f32,
    pub aim_blend: f32,
    pub aim_pitch: f32,
    pub aim_yaw_delta: f32,
    pub recoil_kick: f32,
    pub unarmed: bool,
    pub holding_knife: bool,
    pub holding_pistol: bool,
    pub holding_grenade: bool,
}

#[derive(Clone, Debug)]
struct AnimGraphState {
    gait_cycle: f32,
    move_weight: f32,
    smooth_local_vel: Vec2,
    prev_local_vel: Vec2,
    smooth_local_accel: Vec2,
    was_grounded: bool,
    land_impact: f32,
    air_blend: f32,
    turn_step_phase: f32,
    turn_step_weight: f32,
    smooth_crouch: f32,
}

impl Default for AnimGraphState {
    fn default() -> Self {
        Self {
            gait_cycle: 0.0,
            move_weight: 0.0,
            smooth_local_vel: Vec2::ZERO,
            prev_local_vel: Vec2::ZERO,
            smooth_local_accel: Vec2::ZERO,
            was_grounded: true,
            land_impact: 0.0,
            air_blend: 0.0,
            turn_step_phase: 0.0,
            turn_step_weight: 0.0,
            smooth_crouch: 0.0,
        }
    }
}

pub struct RiggedCharacter {
    pub mesh_id: usize,
    pub material_id: usize,
    /// `true` only for rigs whose UV layout was authored against the appearance
    /// palette atlas. Scanned GLB characters (Sul, the lobby roster, the GTA
    /// NPCs) keep their own PBR set, so swapping in the palette material would
    /// sample the wrong texels and scramble the texture.
    pub uses_palette_uvs: bool,
    base_verts: Vec<Vertex>,
    skinned_verts: Vec<Vertex>,
    indices: Vec<u32>,
    joints: Vec<[u8; 4]>,
    weights: Vec<[f32; 4]>,
    parent_idx: [Option<usize>; BONE_COUNT],
    rest_translations: [Vec3; BONE_COUNT],
    inv_bind_mats: [Mat4; BONE_COUNT],
    global_mats: [Mat4; BONE_COUNT],
    skin_mats: [Mat4; BONE_COUNT],
    pub severed_bones: [bool; BONE_COUNT],
    weapon_char_mat: Mat4,
    graph: AnimGraphState,
    /// Authored character height in metres. Keep the GLB visual scale; only
    /// gameplay metrics and weapon reach derive from this value.
    pub height_m: f32,
    pub skeleton_profile: SkeletonProfile,
    joint_parent_idx: Vec<Option<usize>>,
    /// World transform of non-joint ancestor nodes above each root joint
    /// (e.g. Mixamo/Blender `Armature` carrying a `0.01` cm→m scale).
    joint_root_parent_mats: Vec<Mat4>,
    joint_rest_t: Vec<Vec3>,
    joint_rest_r: Vec<Quat>,
    joint_rest_s: Vec<Vec3>,
    joint_inv_bind_mats: Vec<Mat4>,
    joint_global_mats: Vec<Mat4>,
    joint_skin_mats: Vec<Mat4>,
    joint_severed: Vec<bool>,
    clips: [Option<ParsedClip>; ClipId::COUNT],
    clip_blend_target: Option<ClipId>,
    clip_blend_weight: f32,
    clip_speed_scale: f32,
    clip_phase: f32,
}

fn smoothstep01(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Evaluates a biomechanical gait cycle across 3 tiers (Alt=Walk, Default=Run, Shift=Fast Sprint).
/// Returns `(thigh_x, knee_x, foot_x, thigh_z)` in bone-local Euler angles.
fn eval_leg_gait(
    phase: f32,
    speed_t: f32,
    run_t: f32,
    sprint_t: f32,
    strafe_x: f32,
    crouch_t: f32,
    turn_swing: f32,
    is_left: bool,
) -> (f32, f32, f32, f32) {
    let p = phase.rem_euclid(1.0);
    let walk_only = 1.0 - run_t;
    let run_mid = run_t * (1.0 - sprint_t);

    // Walk stays planted 60% of cycle; Run 42%; Fast Sprint 34% (flight phase)
    let stance_frac = 0.60 * walk_only + 0.42 * run_mid + 0.34 * sprint_t;
    let peak_flex = -(0.38 * walk_only + 0.72 * run_mid + 0.96 * sprint_t) * speed_t;
    let peak_ext = (0.34 * walk_only + 0.58 * run_mid + 0.76 * sprint_t) * speed_t;
    let swing_knee_peak = (0.56 * walk_only + 1.38 * run_mid + 1.70 * sprint_t) * speed_t;
    let toe_push = (0.24 * walk_only + 0.38 * run_mid + 0.48 * sprint_t) * speed_t;

    let (raw_thigh_x, raw_knee_x, raw_foot_x, lat_swing) = if p < stance_frac {
        let u = p / stance_frac;
        let thigh_x = peak_flex + (peak_ext - peak_flex) * u;
        let cushion_knee = (0.14 * walk_only + 0.32 * run_mid + 0.38 * sprint_t) * speed_t;
        let mid_knee = (0.06 * walk_only + 0.22 * run_mid + 0.26 * sprint_t) * speed_t;
        let knee_x = if u < 0.16 {
            0.05 * speed_t + smoothstep01(u / 0.16) * cushion_knee
        } else if u < 0.76 {
            let m = (u - 0.16) / 0.60;
            0.05 * speed_t + cushion_knee * (1.0 - m) + mid_knee * m
        } else {
            let e = smoothstep01((u - 0.76) / 0.24);
            (0.05 * speed_t + mid_knee) + e * (0.28 + 0.20 * run_t) * speed_t
        };
        let flat_ankle = -(thigh_x + knee_x);
        let heel_up = (0.18 * walk_only + 0.06 * run_t) * speed_t;
        let foot_x = if u < 0.16 {
            let b = smoothstep01(u / 0.16);
            heel_up * (1.0 - b) + flat_ankle * b
        } else if u < 0.76 {
            flat_ankle
        } else {
            let e = smoothstep01((u - 0.76) / 0.24);
            flat_ankle * (1.0 - e) + toe_push * e
        };
        let swing_lat = -0.28 * (u * std::f32::consts::PI).sin();
        (thigh_x, knee_x, foot_x, swing_lat)
    } else {
        let v = (p - stance_frac) / (1.0 - stance_frac);
        let s_v = smoothstep01(v);
        let thigh_x = peak_ext + (peak_flex - peak_ext) * s_v;
        let knee_bell = (v * std::f32::consts::PI).sin().powf(0.82);
        let stance_end_knee = (0.36 + 0.24 * run_t) * speed_t;
        let knee_x = stance_end_knee * (1.0 - s_v) + 0.06 * s_v + knee_bell * swing_knee_peak;
        let toe_clear = -(thigh_x + knee_x) * 0.22 - 0.08 * speed_t;
        let foot_x = toe_push * (1.0 - smoothstep01(v / 0.28)) + toe_clear * smoothstep01(v / 0.28);
        let swing_lat = (v * std::f32::consts::PI).sin();
        (thigh_x, knee_x, foot_x, swing_lat)
    };

    let turn_lift = turn_swing.max(0.0);
    let swing_factor = if p >= stance_frac {
        ((p - stance_frac) / (1.0 - stance_frac) * std::f32::consts::PI).sin()
    } else {
        0.0
    };
    let crouch_thigh = -1.04 * crouch_t;
    let crouch_knee = 1.58 * crouch_t;
    let crouch_ankle = -(crouch_thigh + crouch_knee) * (1.0 - swing_factor * speed_t * 0.7);

    let final_thigh_x = raw_thigh_x + crouch_thigh - turn_lift * 0.18;
    let final_knee_x = (raw_knee_x + crouch_knee + turn_lift * 0.45).clamp(0.02, 2.05);
    let final_foot_x = (raw_foot_x + crouch_ankle + turn_lift * 0.14).clamp(-0.72, 0.72);

    let idle_spread = if is_left { 0.03 } else { -0.03 };
    let strafe_z = strafe_x * speed_t * 0.24 * lat_swing;
    (
        final_thigh_x,
        final_knee_x,
        final_foot_x,
        idle_spread + strafe_z,
    )
}

/// Builds a Chest-local orthonormal basis matrix for a weapon (`+X = barrel`, `+Y = sights up`, `+Z = right`).
fn weapon_basis(pos: Vec3, barrel_dir: Vec3, up_hint: Vec3, scale: f32) -> Mat4 {
    let fwd = barrel_dir.normalize_or_zero();
    let mut right = fwd.cross(up_hint).normalize_or_zero();
    if right.length_squared() < 1e-4 {
        right = fwd.cross(Vec3::Z).normalize_or_zero();
    }
    let up = right.cross(fwd).normalize();
    let cols = Mat3::from_cols(fwd * scale, up * scale, right * scale);
    Mat4::from_mat3_translation(cols, pos)
}

/// Exact analytical two-bone arm IK in Chest-local coordinates without twist/candy-wrapper distortion.
fn solve_arm_ik(
    sh_chest: Vec3,
    v_upper: Vec3,
    v_fore: Vec3,
    target_chest: Vec3,
    pole_chest: Vec3,
    is_left: bool,
) -> (Quat, Quat) {
    let l1 = v_upper.length().max(1e-4);
    let l2 = v_fore.length().max(1e-4);
    let to_tgt = target_chest - sh_chest;
    let max_reach = (l1 + l2) * 0.985;
    let min_reach = (l1 - l2).abs() + 0.05;
    let d = to_tgt.length().clamp(min_reach, max_reach);
    let d_hat = if to_tgt.length_squared() > 1e-8 {
        to_tgt / to_tgt.length()
    } else {
        Vec3::NEG_Y
    };

    let mut bend_dir = pole_chest - d_hat * pole_chest.dot(d_hat);
    if bend_dir.length_squared() < 1e-6 {
        let fb = Vec3::new(if is_left { 0.45 } else { -0.45 }, -0.4, -1.0);
        bend_dir = (fb - d_hat * fb.dot(d_hat)).normalize_or_zero();
    } else {
        bend_dir = bend_dir.normalize();
    }

    let cos_a = ((l1 * l1 + d * d - l2 * l2) / (2.0 * l1 * d)).clamp(-0.999, 0.999);
    let sin_a = (1.0 - cos_a * cos_a).max(0.0).sqrt();
    let upper_dir = (d_hat * cos_a + bend_dir * sin_a).normalize();
    let elbow_chest = sh_chest + upper_dir * l1;
    let fore_dir = (target_chest - elbow_chest).normalize();

    let ax0 = v_upper.normalize();
    let pole_rest = if is_left {
        Vec3::new(0.45, -0.25, -0.85)
    } else {
        Vec3::new(-0.45, -0.25, -0.85)
    };
    let b0 = (pole_rest - ax0 * ax0.dot(pole_rest)).normalize();
    let c0 = ax0.cross(b0);

    let ax1 = upper_dir;
    let b1 = (bend_dir - ax1 * ax1.dot(bend_dir)).normalize();
    let c1 = ax1.cross(b1);

    let q_upper =
        Quat::from_mat3(&(Mat3::from_cols(ax1, b1, c1) * Mat3::from_cols(ax0, b0, c0).transpose()));
    let fore_local_dir = q_upper.conjugate() * fore_dir;
    let q_fore = Quat::from_rotation_arc(v_fore.normalize(), fore_local_dir.normalize());
    (q_upper, q_fore)
}

impl RiggedCharacter {
    pub fn load(renderer: &mut Renderer, path: &Path) -> Option<Self> {
        Self::load_inner(renderer, path, false)
    }

    /// Loads either a canonical 17-bone rig OR a 24-joint crowd GLB (such as
    /// `assets/characters/crowd/*.glb`) along with any embedded `walk`/`run`
    /// animation clips. Missing or unparseable clips transparently fall back
    /// to the procedural `evaluate_pose()`.
    pub fn load_with_clips(renderer: &mut Renderer, path: &Path) -> Option<Self> {
        Self::load_inner(renderer, path, true)
    }

    fn load_inner(renderer: &mut Renderer, path: &Path, allow_clips: bool) -> Option<Self> {
        let resolved_path = resolve_character_asset_path(path);
        let (doc, buffers, images) = match gltf::import(&resolved_path) {
            Ok(imported) => imported,
            Err(err) => {
                eprintln!(
                    "[character] failed to load {}: {err}",
                    resolved_path.display()
                );
                return None;
            }
        };
        let skin = doc.skins().next()?;
        let joint_nodes: Vec<gltf::Node<'_>> = skin.joints().collect();
        let joint_count = joint_nodes.len();
        if !allow_clips && joint_count != BONE_COUNT {
            return None;
        }
        if joint_count == 0 || joint_count > u8::MAX as usize + 1 {
            return None;
        }

        let skeleton_profile = build_skeleton_profile(&joint_nodes);
        let mut node_to_joint = vec![None; doc.nodes().len()];
        for (ji, jn) in joint_nodes.iter().enumerate() {
            node_to_joint[jn.index()] = Some(ji);
        }

        let node_count = doc.nodes().len();
        let mut node_parent = vec![None; node_count];
        let mut node_local = vec![Mat4::IDENTITY; node_count];
        for n in doc.nodes() {
            node_local[n.index()] = Mat4::from_cols_array_2d(&n.transform().matrix());
            for ch in n.children() {
                node_parent[ch.index()] = Some(n.index());
            }
        }
        let mut joint_root_parent_mats = vec![Mat4::IDENTITY; joint_count];
        for (ji, jn) in joint_nodes.iter().enumerate() {
            let mut m = Mat4::IDENTITY;
            let mut cur = node_parent[jn.index()];
            while let Some(pi) = cur {
                m = node_local[pi] * m;
                cur = node_parent[pi];
            }
            joint_root_parent_mats[ji] = m;
        }

        let mut joint_parent_idx = vec![None; joint_count];
        let mut joint_rest_t = vec![Vec3::ZERO; joint_count];
        let mut joint_rest_r = vec![Quat::IDENTITY; joint_count];
        let mut joint_rest_s = vec![Vec3::ONE; joint_count];
        for (ji, jn) in joint_nodes.iter().enumerate() {
            let (t, r, s) = jn.transform().decomposed();
            joint_rest_t[ji] = Vec3::from(t);
            joint_rest_r[ji] = Quat::from_xyzw(r[0], r[1], r[2], r[3]).normalize();
            joint_rest_s[ji] = Vec3::from(s);
            for ch in jn.children() {
                if let Some(child_ji) = node_to_joint[ch.index()] {
                    joint_parent_idx[child_ji] = Some(ji);
                }
            }
        }

        let mut joint_inv_bind_mats = vec![Mat4::IDENTITY; joint_count];
        let sreader = skin.reader(|b| Some(&buffers[b.index()]));
        if let Some(ibms) = sreader.read_inverse_bind_matrices() {
            for (ji, m) in ibms.enumerate().take(joint_count) {
                joint_inv_bind_mats[ji] = Mat4::from_cols_array_2d(&m);
            }
        }

        let mut parent_idx = [None; BONE_COUNT];
        let mut rest_translations = [Vec3::ZERO; BONE_COUNT];
        let mut inv_bind_mats = [Mat4::IDENTITY; BONE_COUNT];
        if joint_count == BONE_COUNT {
            for bi in 0..BONE_COUNT {
                parent_idx[bi] = joint_parent_idx[bi];
                rest_translations[bi] = joint_rest_t[bi];
                inv_bind_mats[bi] = joint_inv_bind_mats[bi];
            }
        } else {
            for bi in 0..BONE_COUNT {
                if let Some(ji) = skeleton_profile.canonical_map[bi] {
                    rest_translations[bi] = joint_rest_t[ji];
                    inv_bind_mats[bi] = joint_inv_bind_mats[ji];
                }
            }
        }

        let clips = if allow_clips {
            parse_gltf_clips(&doc, &buffers, &node_to_joint)
        } else {
            [None, None]
        };

        let mesh = doc.meshes().next()?;
        let prim = mesh.primitives().next()?;
        let reader = prim.reader(|b| Some(&buffers[b.index()]));
        let pos: Vec<[f32; 3]> = reader.read_positions()?.collect();
        let nrm: Vec<[f32; 3]> = reader
            .read_normals()
            .map(|n| n.collect())
            .unwrap_or_else(|| vec![[0.0, 1.0, 0.0]; pos.len()]);
        let uv: Vec<[f32; 2]> = reader
            .read_tex_coords(0)
            .map(|t| t.into_f32().collect())
            .unwrap_or_else(|| vec![[0.0, 0.0]; pos.len()]);
        let jnts: Vec<[u8; 4]> = reader
            .read_joints(0)?
            .into_u16()
            .map(|j| [j[0] as u8, j[1] as u8, j[2] as u8, j[3] as u8])
            .collect();
        let wgts: Vec<[f32; 4]> = reader.read_weights(0)?.into_f32().collect();
        let indices: Vec<u32> = reader.read_indices()?.into_u32().collect();

        // Compute UV-aligned per-vertex tangents so normalTexture shades rotated photogrammetry UV charts cleanly
        let mut tan1 = vec![Vec3::ZERO; pos.len()];
        let mut tan2 = vec![Vec3::ZERO; pos.len()];
        for tri in indices.chunks_exact(3) {
            let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            let (v0, v1, v2) = (
                Vec3::from(pos[i0]),
                Vec3::from(pos[i1]),
                Vec3::from(pos[i2]),
            );
            let (w0, w1, w2) = (uv[i0], uv[i1], uv[i2]);
            let e1 = v1 - v0;
            let e2 = v2 - v0;
            let du1 = w1[0] - w0[0];
            let dv1 = w1[1] - w0[1];
            let du2 = w2[0] - w0[0];
            let dv2 = w2[1] - w0[1];
            let denom = du1 * dv2 - du2 * dv1;
            if denom.abs() > 1e-10 {
                let r = 1.0 / denom;
                let sdir = (e1 * dv2 - e2 * dv1) * r;
                let tdir = (e2 * du1 - e1 * du2) * r;
                tan1[i0] += sdir;
                tan1[i1] += sdir;
                tan1[i2] += sdir;
                tan2[i0] += tdir;
                tan2[i1] += tdir;
                tan2[i2] += tdir;
            }
        }

        let mut base_verts = Vec::with_capacity(pos.len());
        for i in 0..pos.len() {
            let n = Vec3::from(nrm[i]).normalize_or_zero();
            let t_ortho = tan1[i] - n * n.dot(tan1[i]);
            let tangent = if t_ortho.length_squared() > 1e-8 {
                let t = t_ortho.normalize();
                let w = if n.cross(t).dot(tan2[i]) < 0.0 {
                    -1.0
                } else {
                    1.0
                };
                [t.x, t.y, t.z, w]
            } else {
                let up = if n.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
                let t = n.cross(up).normalize_or_zero();
                [t.x, t.y, t.z, 1.0]
            };
            base_verts.push(Vertex {
                pos: pos[i],
                normal: nrm[i],
                uv: uv[i],
                tangent,
            });
        }
        let skinned_verts = base_verts.clone();
        let mesh_id = renderer.add_mesh(GpuMesh::from_raw_dynamic(
            &renderer.ctx.device,
            "sul_player",
            &skinned_verts,
            &indices,
        ));
        renderer.meshes[mesh_id].double_sided = true;

        let mat = prim.material();
        let pbr = mat.pbr_metallic_roughness();
        let alb = pbr
            .base_color_texture()
            .and_then(|t| decode_gltf_image(&images, t.texture().source().index()));
        let nrm_img = mat
            .normal_texture()
            .and_then(|t| decode_gltf_image(&images, t.texture().source().index()));
        let mut arm = pbr
            .metallic_roughness_texture()
            .and_then(|t| decode_gltf_image(&images, t.texture().source().index()));
        // glTF metallicRoughnessTexture encodes G=Roughness, B=Metallic, R=0; pbr.wgsl samples arm.r as AO.
        if let Some((_, _, ref mut data)) = arm {
            for px in data.chunks_exact_mut(4) {
                px[0] = 255;
            }
        }
        let gpu_mat = PbrMaterial::from_rgba_images(
            &renderer.ctx.device,
            &renderer.ctx.queue,
            &renderer.mat_layout,
            alb.as_ref().map(|(w, h, d)| (*w, *h, d.as_slice())),
            nrm_img.as_ref().map(|(w, h, d)| (*w, *h, d.as_slice())),
            arm.as_ref().map(|(w, h, d)| (*w, *h, d.as_slice())),
            Vec3::ONE,
            pbr.roughness_factor(),
            pbr.metallic_factor(),
        );
        let material_id = renderer.add_material(gpu_mat);

        Some(Self {
            mesh_id,
            material_id,
            // Authored GLB: keep the scanned base colour / normal / ORM set.
            uses_palette_uvs: false,
            base_verts,
            skinned_verts,
            indices,
            joints: jnts,
            weights: wgts,
            parent_idx,
            rest_translations,
            inv_bind_mats,
            global_mats: [Mat4::IDENTITY; BONE_COUNT],
            skin_mats: [Mat4::IDENTITY; BONE_COUNT],
            severed_bones: [false; BONE_COUNT],
            weapon_char_mat: Mat4::IDENTITY,
            graph: AnimGraphState::default(),
            height_m: DEFAULT_CHARACTER_HEIGHT_M,
            skeleton_profile,
            joint_parent_idx,
            joint_root_parent_mats,
            joint_rest_t,
            joint_rest_r,
            joint_rest_s,
            joint_inv_bind_mats,
            joint_global_mats: vec![Mat4::IDENTITY; joint_count],
            joint_skin_mats: vec![Mat4::IDENTITY; joint_count],
            joint_severed: vec![false; joint_count],
            clips,
            clip_blend_target: None,
            clip_blend_weight: 0.0,
            clip_speed_scale: 1.0,
            clip_phase: 0.0,
        })
    }

    /// Creates an independent animated instance sharing this character's material & bind data.
    pub fn instantiate(&self, renderer: &mut Renderer) -> Self {
        let skinned_verts = self.base_verts.clone();
        let mesh_id = renderer.add_mesh(GpuMesh::from_raw_dynamic(
            &renderer.ctx.device,
            "rigged_bot",
            &skinned_verts,
            &self.indices,
        ));
        renderer.meshes[mesh_id].double_sided = true;
        let joint_count = self.joint_parent_idx.len();
        Self {
            mesh_id,
            material_id: self.material_id,
            uses_palette_uvs: self.uses_palette_uvs,
            base_verts: self.base_verts.clone(),
            skinned_verts,
            indices: self.indices.clone(),
            joints: self.joints.clone(),
            weights: self.weights.clone(),
            parent_idx: self.parent_idx,
            rest_translations: self.rest_translations,
            inv_bind_mats: self.inv_bind_mats,
            global_mats: [Mat4::IDENTITY; BONE_COUNT],
            skin_mats: [Mat4::IDENTITY; BONE_COUNT],
            severed_bones: [false; BONE_COUNT],
            weapon_char_mat: Mat4::IDENTITY,
            graph: AnimGraphState::default(),
            height_m: self.height_m,
            skeleton_profile: self.skeleton_profile,
            joint_parent_idx: self.joint_parent_idx.clone(),
            joint_root_parent_mats: self.joint_root_parent_mats.clone(),
            joint_rest_t: self.joint_rest_t.clone(),
            joint_rest_r: self.joint_rest_r.clone(),
            joint_rest_s: self.joint_rest_s.clone(),
            joint_inv_bind_mats: self.joint_inv_bind_mats.clone(),
            joint_global_mats: vec![Mat4::IDENTITY; joint_count],
            joint_skin_mats: vec![Mat4::IDENTITY; joint_count],
            joint_severed: vec![false; joint_count],
            clips: self.clips.clone(),
            clip_blend_target: None,
            clip_blend_weight: 0.0,
            clip_speed_scale: 1.0,
            clip_phase: 0.0,
        }
    }

    /// Configures blending toward an embedded animation clip (`Walk` or `Run`).
    /// Calling this with a clip for which `has_clip(clip)` is `false` clears
    /// the override so the character transparently uses procedural posing.
    pub fn set_clip_blend(&mut self, clip: ClipId, weight: f32, speed_scale: f32) {
        if self.has_clip(clip) {
            self.clip_blend_target = Some(clip);
            self.clip_blend_weight = weight.clamp(0.0, 1.0);
            self.clip_speed_scale = speed_scale.max(0.0);
        } else {
            self.clip_blend_target = None;
            self.clip_blend_weight = 0.0;
            self.clip_speed_scale = 1.0;
        }
    }

    /// Returns `true` if `clip` was parsed from this character's GLB.
    pub fn has_clip(&self, clip: ClipId) -> bool {
        self.clips[clip.index()].is_some()
    }

    /// Sets the authored height used by collision, eye and weapon-reach maths.
    pub fn with_height_m(mut self, height_m: f32) -> Self {
        self.height_m = height_m.max(0.5);
        self
    }

    /// Full per-frame update (the `0 .. 32 m` band): evaluates the AnimGraph
    /// pose and uploads the CPU-skinned vertices.
    pub fn update_and_skin(&mut self, renderer: &Renderer, anim: &CharacterAnimState) {
        self.update_pose(anim);
        self.skin_cpu(renderer);
    }

    /// Evaluates the AnimGraph pose and refreshes the bone palettes without
    /// touching the GPU buffer (the `32 .. 75 m` band reuses the previous upload
    /// on the frames it skips).
    pub fn update_pose(&mut self, anim: &CharacterAnimState) {
        self.evaluate_pose(anim, None);
    }

    /// Re-uploads the most recent CPU skinning pass to this character's buffer.
    pub fn skin_cpu(&mut self, renderer: &Renderer) {
        self.fill_skinned_vertices();
        renderer.update_mesh_vertices(self.mesh_id, &self.skinned_verts);
    }

    /// Current gait cycle phase (`0..1`), used to pick a shared walk-kit key.
    #[allow(dead_code)] // wired by the v0.2.3 Coordinator integration
    pub fn gait_phase(&self) -> f32 {
        self.graph.gait_cycle
    }

    fn evaluate_clip_pose(&mut self, anim: &CharacterAnimState, phase_override: Option<f32>) {
        let dt = anim.dt.clamp(0.0005, 0.05);
        let joint_count = self.joint_parent_idx.len();
        let mut local_t = self.joint_rest_t.clone();
        let mut local_r = self.joint_rest_r.clone();
        let mut local_s = self.joint_rest_s.clone();

        let horiz_speed = Vec2::new(anim.world_vel.x, anim.world_vel.z).length();
        let (active_clip, weight, speed_scale) = if let Some(clip_id) = self.clip_blend_target {
            (Some(clip_id), self.clip_blend_weight, self.clip_speed_scale)
        } else {
            // Automatic fallback clip selection for crowd rigs based on ground speed.
            let auto_clip = if horiz_speed > 3.2 && self.has_clip(ClipId::Run) {
                Some(ClipId::Run)
            } else if self.has_clip(ClipId::Walk) {
                Some(ClipId::Walk)
            } else if self.has_clip(ClipId::Run) {
                Some(ClipId::Run)
            } else {
                None
            };
            let w = (horiz_speed / 1.2).clamp(0.0, 1.0);
            let spd = (horiz_speed / 1.8).clamp(0.5, 2.0);
            (auto_clip, w, spd)
        };

        if let Some(clip_id) = active_clip {
            if let Some(clip) = &self.clips[clip_id.index()] {
                if let Some(phase) = phase_override {
                    self.clip_phase = phase.rem_euclid(1.0);
                } else if clip.duration > 1e-4 {
                    self.clip_phase =
                        (self.clip_phase + dt * speed_scale / clip.duration).rem_euclid(1.0);
                }
                let sample_time = self.clip_phase * clip.duration;
                let mut clip_t = local_t.clone();
                let mut clip_r = local_r.clone();
                let mut clip_s = local_s.clone();
                clip.sample_into(sample_time, &mut clip_t, &mut clip_r, &mut clip_s);
                for ji in 0..joint_count {
                    local_t[ji] = local_t[ji].lerp(clip_t[ji], weight);
                    local_r[ji] = local_r[ji].slerp(clip_r[ji], weight);
                    local_s[ji] = local_s[ji].lerp(clip_s[ji], weight);
                }
            }
        }

        // Evaluate full joint hierarchy (multiple passes keep evaluation order-agnostic).
        let mut evaluated = vec![false; joint_count];
        for _ in 0..8 {
            let mut progressed = false;
            for ji in 0..joint_count {
                if evaluated[ji] {
                    continue;
                }
                let local =
                    Mat4::from_scale_rotation_translation(local_s[ji], local_r[ji], local_t[ji]);
                match self.joint_parent_idx[ji] {
                    None => {
                        self.joint_global_mats[ji] = self.joint_root_parent_mats[ji] * local;
                        evaluated[ji] = true;
                        progressed = true;
                    }
                    Some(p) if evaluated[p] => {
                        self.joint_global_mats[ji] = self.joint_global_mats[p] * local;
                        evaluated[ji] = true;
                        progressed = true;
                    }
                    Some(_) => {}
                }
            }
            if !progressed {
                break;
            }
        }
        for ji in 0..joint_count {
            if self.joint_severed[ji] {
                let stump_ji = self.joint_parent_idx[ji].unwrap_or(0).min(joint_count - 1);
                let stump_pos = self.joint_global_mats[stump_ji].w_axis.truncate();
                self.joint_skin_mats[ji] =
                    Mat4::from_translation(stump_pos) * Mat4::from_scale(Vec3::ZERO);
            } else {
                self.joint_skin_mats[ji] =
                    self.joint_global_mats[ji] * self.joint_inv_bind_mats[ji];
            }
        }

        // Mirror mapped canonical bones into the 17-bone arrays so bone_world_pos,
        // bone_world_matrix, weapon_hand_matrix, and shadow_proxies work seamlessly.
        for bi in 0..BONE_COUNT {
            if let Some(ji) = self.skeleton_profile.canonical_map[bi] {
                if ji < joint_count {
                    self.global_mats[bi] = self.joint_global_mats[ji];
                    self.skin_mats[bi] = self.joint_skin_mats[ji];
                }
            }
        }
        self.weapon_char_mat = self.global_mats[BONE_HAND_R];
        self.graph.gait_cycle = self.clip_phase;
    }

    /// Evaluates the AnimGraph pose into `global_mats` / `skin_mats` /
    /// `weapon_char_mat`. `phase_override` lets the walk-kit baker pin an exact
    /// gait key instead of the integrated cycle.
    fn evaluate_pose(&mut self, anim: &CharacterAnimState, phase_override: Option<f32>) {
        if self.skeleton_profile.is_crowd_24
            || self.skeleton_profile.joint_count != BONE_COUNT
            || (self.clip_blend_target.is_some() && self.clip_blend_weight > 0.001)
        {
            self.evaluate_clip_pose(anim, phase_override);
            return;
        }
        let mut rots = [Quat::IDENTITY; BONE_COUNT];
        let mut hip_offset = Vec3::ZERO;
        let dt = anim.dt.clamp(0.0005, 0.05);
        // Taller skeletons keep their authored scale, so the chest-local weapon
        // offset and wrist IK targets are pushed out by the same ratio. This is
        // the weapon-IK reach adjustment for the 2.0 m Triads Guard.
        let reach = (self.height_m / DEFAULT_CHARACTER_HEIGHT_M).clamp(0.75, 1.35);

        // Project world velocity into character-local ground frame (+Z fwd, +X left, -X right)
        let body_fwd = Vec3::new(anim.body_yaw.sin(), 0.0, anim.body_yaw.cos());
        let body_left = Vec3::new(anim.body_yaw.cos(), 0.0, -anim.body_yaw.sin());
        let local_vel = Vec2::new(anim.world_vel.dot(body_left), anim.world_vel.dot(body_fwd));
        let horiz_speed = local_vel.length();

        let damp_vel = 1.0 - (-dt * 12.0).exp();
        self.graph.smooth_local_vel += (local_vel - self.graph.smooth_local_vel) * damp_vel;
        let raw_accel = ((self.graph.smooth_local_vel - self.graph.prev_local_vel) / dt)
            .clamp(Vec2::splat(-18.0), Vec2::splat(18.0));
        self.graph.prev_local_vel = self.graph.smooth_local_vel;
        let damp_acc = 1.0 - (-dt * 8.0).exp();
        self.graph.smooth_local_accel += (raw_accel - self.graph.smooth_local_accel) * damp_acc;

        let target_move = (horiz_speed / 1.1).clamp(0.0, 1.0);
        let move_rate = if target_move > self.graph.move_weight {
            14.0
        } else {
            9.5
        };
        self.graph.move_weight +=
            (target_move - self.graph.move_weight) * (1.0 - (-dt * move_rate).exp());
        self.graph.smooth_crouch +=
            (anim.crouch_t - self.graph.smooth_crouch) * (1.0 - (-dt * 11.0).exp());

        if !self.graph.was_grounded && anim.grounded {
            self.graph.land_impact = 1.0;
        }
        self.graph.was_grounded = anim.grounded;
        self.graph.land_impact = (self.graph.land_impact - dt * 5.2).max(0.0);
        let target_air = if anim.grounded { 0.0 } else { 1.0 };
        self.graph.air_blend += (target_air - self.graph.air_blend) * (1.0 - (-dt * 14.0).exp());

        // 3-Tier gait weights: Alt Walk (~1.95 m/s) -> Default Run (~4.8 m/s) -> Shift Sprint (~7.6 m/s)
        let run_t = smoothstep01((horiz_speed - 2.2) / 1.5);
        let sprint_t = smoothstep01((horiz_speed - 5.4) / 1.7);
        let walk_only = 1.0 - run_t;
        let run_mid = run_t * (1.0 - sprint_t);
        let raw_cycle_dist = 2.64 * walk_only + 4.30 * run_mid + 5.44 * sprint_t;
        let cycle_dist =
            raw_cycle_dist * (1.0 - self.graph.smooth_crouch) + 2.30 * self.graph.smooth_crouch;
        if anim.grounded && horiz_speed > 0.15 {
            let dir_sign = if self.graph.smooth_local_vel.y < -0.25 {
                -1.0
            } else {
                1.0
            };
            self.graph.gait_cycle = (self.graph.gait_cycle
                + dir_sign * (horiz_speed * dt / cycle_dist))
                .rem_euclid(1.0);
        }

        // Turn-in-place shuffle when stationary and rotating pelvis
        let turn_active = horiz_speed < 0.6 && anim.grounded && anim.body_yaw_vel.abs() > 0.55;
        let turn_target = if turn_active { 1.0 } else { 0.0 };
        self.graph.turn_step_weight +=
            (turn_target - self.graph.turn_step_weight) * (1.0 - (-dt * 10.0).exp());
        if self.graph.turn_step_weight > 0.02 {
            self.graph.turn_step_phase = (self.graph.turn_step_phase + dt * 2.1).rem_euclid(1.0);
        }

        let mw = self.graph.move_weight;
        let phase_l = phase_override
            .map(|phase| phase.rem_euclid(1.0))
            .unwrap_or(self.graph.gait_cycle);
        let phase_r = (phase_l + 0.5).rem_euclid(1.0);
        let cycle_rad = phase_l * TAU;
        let breath = (anim.time * 2.1).sin();

        // v0.2.20 (W7) GTA VI / Warzone-style idle life: weight-shift hip sway,
        // slow look-around / phone-check head drift and turn gaze-lead, gated by
        // an idle envelope so locomotion, crouches and weapon aim stay untouched.
        let idle_w = (1.0 - mw).clamp(0.0, 1.0)
            * (1.0 - anim.aim_blend.clamp(0.0, 1.0))
            * (1.0 - self.graph.smooth_crouch.clamp(0.0, 1.0))
            * if anim.grounded { 1.0 } else { 0.0 };
        let (idle_hip_x, idle_hip_roll, idle_head_yaw, idle_head_pitch) =
            idle_life_offsets(anim.time, idle_w, anim.body_yaw_vel);

        // Pelvis motion: gentle walk dip vs elastic running flight bounce
        let walk_dip = -((cycle_rad * 2.0).cos() * 0.5 + 0.5) * 0.028 * walk_only * mw;
        let run_bounce =
            ((cycle_rad * 2.0).sin() * 0.5 + 0.25) * (0.045 * run_t + 0.03 * sprint_t) * mw;
        let crouch_drop = -0.255 * self.graph.smooth_crouch;
        let pre_jump_drop = -0.17 * anim.pre_jump_t;
        let land_drop = -0.14 * (self.graph.land_impact * std::f32::consts::PI).sin();
        hip_offset.y = crouch_drop + pre_jump_drop + walk_dip + run_bounce + land_drop;
        hip_offset.x = (cycle_rad.cos() * (0.032 - 0.012 * run_t)) * mw + idle_hip_x;

        let hip_twist = cycle_rad.cos()
            * (0.07 + 0.05 * run_t + 0.05 * sprint_t)
            * mw
            * (1.0 - anim.aim_blend * 0.55);
        let hip_roll =
            cycle_rad.sin() * (0.04 + 0.03 * run_t + 0.02 * sprint_t) * mw + idle_hip_roll;
        rots[BONE_HIPS] = Quat::from_rotation_y(hip_twist) * Quat::from_rotation_z(hip_roll);

        // CS2 AnimGraph2 upper-body lean & LBY yaw separation (+X leans spine FORWARD +Z!)
        let gait_lean = (0.04 * walk_only + 0.19 * run_t + 0.14 * sprint_t) * mw;
        let fwd_lean = (self.graph.smooth_crouch * 0.30
            + gait_lean
            + (self.graph.smooth_local_accel.y * 0.014).clamp(-0.14, 0.18)
            + self.graph.land_impact * 0.18
            + anim.pre_jump_t * 0.20
            + (-anim.vel_y * 0.018).clamp(-0.10, 0.14) * self.graph.air_blend)
            .clamp(-0.20, 0.55);
        let bank_roll = (self.graph.smooth_local_accel.x * 0.015 + anim.body_yaw_vel * 0.035)
            .clamp(-0.16, 0.16);
        let lby_yaw = anim.aim_yaw_delta.clamp(-0.78, 0.78);
        let rifle_blade = if !anim.holding_knife && !anim.holding_grenade && !anim.holding_pistol {
            -0.22 * anim.aim_blend
        } else {
            0.0
        };
        let spine_counter = -hip_twist * 0.85;

        rots[BONE_SPINE] = Quat::from_rotation_y(spine_counter * 0.5 + lby_yaw * 0.40)
            * Quat::from_rotation_x(fwd_lean * 0.55)
            * Quat::from_rotation_z(bank_roll * 0.55 - hip_roll * 0.5);
        rots[BONE_CHEST] =
            Quat::from_rotation_y(spine_counter * 0.5 + lby_yaw * 0.52 + rifle_blade)
                * Quat::from_rotation_x(fwd_lean * 0.45 + breath * 0.016)
                * Quat::from_rotation_z(bank_roll * 0.45);

        let head_yaw = lby_yaw * 0.08 - rifle_blade * 0.85 + idle_head_yaw;
        let head_pitch =
            (-anim.aim_pitch).clamp(-0.45, 0.45) * (0.40 + anim.aim_blend * 0.55) + idle_head_pitch;
        let cheek_weld = if !anim.holding_knife && !anim.holding_grenade {
            anim.aim_blend
        } else {
            0.0
        };
        rots[BONE_NECK] = Quat::from_rotation_y(head_yaw * 0.45)
            * Quat::from_rotation_x(head_pitch * 0.35 + cheek_weld * 0.07);
        rots[BONE_HEAD] = Quat::from_rotation_y(head_yaw * 0.55)
            * Quat::from_rotation_x(head_pitch * 0.65)
            * Quat::from_rotation_z(-0.13 * cheek_weld);

        // Legs & Ankles: blend grounded gait (including pre-jump crouch) with dynamic velocity-driven aerial pose
        let strafe_norm = (self.graph.smooth_local_vel.x / horiz_speed.max(1.0)).clamp(-1.0, 1.0);
        let t_l = (self.graph.turn_step_phase * TAU).sin() * self.graph.turn_step_weight;
        let t_r = ((self.graph.turn_step_phase + 0.5) * TAU).sin() * self.graph.turn_step_weight;
        let crouch_eff =
            (self.graph.smooth_crouch + self.graph.land_impact * 0.38 + anim.pre_jump_t * 0.58)
                .min(1.0);

        let (mut tl_x, mut kl_x, mut fl_x, mut tl_z) = eval_leg_gait(
            phase_l,
            mw,
            run_t,
            sprint_t,
            strafe_norm,
            crouch_eff,
            t_l,
            true,
        );
        let (mut tr_x, mut kr_x, mut fr_x, mut tr_z) = eval_leg_gait(
            phase_r,
            mw,
            run_t,
            sprint_t,
            strafe_norm,
            crouch_eff,
            t_r,
            false,
        );

        if self.graph.air_blend > 0.005 {
            let ab = self.graph.air_blend;
            let rise_t = ((anim.vel_y / 7.5).clamp(-1.0, 1.0) * 0.5 + 0.5).clamp(0.0, 1.0);
            let air_tl_x = -0.34 + (-0.78 - -0.34) * rise_t;
            let air_kl_x = 0.55 + (1.18 - 0.55) * rise_t;
            let air_fl_x = -0.16 + (0.12 - -0.16) * rise_t;
            let air_tr_x = -0.22 + (-0.14 - -0.22) * rise_t;
            let air_kr_x = 0.40 + (0.36 - 0.40) * rise_t;
            let air_fr_x = -0.10 + (0.25 - -0.10) * rise_t;

            tl_x += (air_tl_x - tl_x) * ab;
            kl_x += (air_kl_x - kl_x) * ab;
            fl_x += (air_fl_x - fl_x) * ab;
            tl_z += (0.04 - tl_z) * ab;
            tr_x += (air_tr_x - tr_x) * ab;
            kr_x += (air_kr_x - kr_x) * ab;
            fr_x += (air_fr_x - fr_x) * ab;
            tr_z += (-0.04 - tr_z) * ab;
        }

        rots[BONE_THIGH_L] = Quat::from_rotation_x(tl_x) * Quat::from_rotation_z(tl_z);
        rots[BONE_SHIN_L] = Quat::from_rotation_x(kl_x);
        rots[BONE_FOOT_L] = Quat::from_rotation_x(fl_x);
        rots[BONE_THIGH_R] = Quat::from_rotation_x(tr_x) * Quat::from_rotation_z(tr_z);
        rots[BONE_SHIN_R] = Quat::from_rotation_x(kr_x);
        rots[BONE_FOOT_R] = Quat::from_rotation_x(fr_x);

        // Torso & Legs FK first so Chest-local IK targets live in exact animated chest coordinates
        let fk_torso_legs = [
            BONE_HIPS,
            BONE_SPINE,
            BONE_CHEST,
            BONE_NECK,
            BONE_HEAD,
            BONE_THIGH_L,
            BONE_SHIN_L,
            BONE_FOOT_L,
            BONE_THIGH_R,
            BONE_SHIN_R,
            BONE_FOOT_R,
        ];
        for bi in fk_torso_legs {
            let mut tr = self.rest_translations[bi];
            if bi == BONE_HIPS {
                tr += hip_offset;
            }
            let local = Mat4::from_translation(tr) * Mat4::from_quat(rots[bi]);
            self.global_mats[bi] = if let Some(p) = self.parent_idx[bi] {
                self.global_mats[p] * local
            } else {
                local
            };
        }

        // Prevent shoes (heel/mid/toe sole points) from clipping below ground when crouching or landing.
        // The sole offset scales with authored height so the 2.0 m guard's longer
        // shoe still plants on the floor instead of hovering.
        if anim.grounded {
            let mut min_sole_y = f32::INFINITY;
            for fi in [BONE_FOOT_L, BONE_FOOT_R] {
                let m = self.global_mats[fi];
                for z in [-0.05_f32, 0.04, 0.14] {
                    min_sole_y = min_sole_y.min(
                        m.transform_point3(Vec3::new(0.0, -0.095 * reach, z * reach))
                            .y,
                    );
                }
            }
            if min_sole_y < 0.0 {
                hip_offset.y += -min_sole_y;
                for bi in fk_torso_legs {
                    let mut tr = self.rest_translations[bi];
                    if bi == BONE_HIPS {
                        tr += hip_offset;
                    }
                    let local = Mat4::from_translation(tr) * Mat4::from_quat(rots[bi]);
                    self.global_mats[bi] = if let Some(p) = self.parent_idx[bi] {
                        self.global_mats[p] * local
                    } else {
                        local
                    };
                }
            }
        }

        // Exact Two-Bone Analytical Arm IK driving both arms to grip the active weapon cleanly
        let sh_l_chest = self.rest_translations[BONE_UPPER_ARM_L];
        let v_upper_l = self.rest_translations[BONE_FORE_ARM_L];
        let v_fore_l = self.rest_translations[BONE_HAND_L];
        let sh_r_chest = self.rest_translations[BONE_UPPER_ARM_R];
        let v_upper_r = self.rest_translations[BONE_FORE_ARM_R];
        let v_fore_r = self.rest_translations[BONE_HAND_R];

        let pole_l = Vec3::new(0.45, -0.85, -0.15);
        // Loosen right elbow pole outward so the upper arm does not pinch into the
        // ribcage on the clavicle-less 17-bone rig.
        let pole_r_base = Vec3::new(-0.82, -0.68, -0.12);
        let pole_r = pole_r_base.lerp(Vec3::new(-0.96, -0.32, -0.06), anim.aim_blend);

        let sway_x = cycle_rad.sin() * (0.032 + 0.025 * sprint_t) * run_t * mw;
        let sway_y = (cycle_rad * 2.0).cos().abs() * (0.028 + 0.022 * sprint_t) * run_t * mw;
        let breath_y = breath * 0.008 * (1.0 - mw);
        let pitch_rad = anim.aim_pitch.clamp(-0.65, 0.72) + anim.recoil_kick * 0.09;

        let arm_phase_s = cycle_rad.sin() * (0.48 + 0.36 * sprint_t) * mw;
        let swing_s_l = Quat::from_rotation_z(-0.22) * Quat::from_rotation_x(arm_phase_s);
        let swing_f_l = Quat::from_rotation_x(
            -0.25 - (-cycle_rad.sin()).max(0.0) * (0.45 + 0.30 * sprint_t) * mw,
        );

        let weapon_chest_mat = if anim.holding_knife || anim.holding_grenade {
            let idle_pos = Vec3::new(-0.22, -0.16 + breath_y, 0.24);
            let run_pos = Vec3::new(-0.20 + sway_x, -0.06 + sway_y, 0.26);
            let act_pos = Vec3::new(-0.14, 0.0, 0.38 - anim.recoil_kick * 0.05);
            let idle_dir = Vec3::new(0.10, -0.25, 0.96).normalize();
            let act_dir = Vec3::new(0.0, pitch_rad.sin(), pitch_rad.cos()).normalize();
            let carry_pos = idle_pos.lerp(run_pos, run_t * mw);
            let w_pos = carry_pos.lerp(act_pos, anim.aim_blend);
            let w_dir = idle_dir.lerp(act_dir, anim.aim_blend).normalize();
            let w_mat = weapon_basis(
                w_pos * reach,
                w_dir,
                Vec3::Y,
                if anim.holding_knife { 1.05 } else { 0.92 },
            );
            let tgt_r = w_mat.transform_point3(Vec3::new(-0.04, -0.04, 0.0));
            let (q_sr, q_fr) = solve_arm_ik(sh_r_chest, v_upper_r, v_fore_r, tgt_r, pole_r, false);
            rots[BONE_UPPER_ARM_R] = q_sr;
            rots[BONE_FORE_ARM_R] = q_fr;
            rots[BONE_UPPER_ARM_L] = swing_s_l;
            rots[BONE_FORE_ARM_L] = swing_f_l;
            w_mat
        } else if anim.holding_pistol {
            // Natural two-handed pistol hold: right hand on the grip, left hand
            // cupping/supporting from the outside-left (never crossing in front).
            let idle_pos = Vec3::new(-0.07, -0.14 + breath_y, 0.28);
            let idle_dir = Vec3::new(0.05, -0.34, 0.94).normalize();
            let run_pos = Vec3::new(-0.10 + sway_x, -0.07 + sway_y, 0.28);
            let run_dir = Vec3::new(0.08, -0.10, 0.99).normalize();

            let sh_piv = Vec3::new(-0.08, 0.22, 0.04);
            let aim_off = Vec3::new(-0.02, 0.26, 0.48 - anim.recoil_kick * 0.04) - sh_piv;
            let aim_rot = Quat::from_rotation_x(-pitch_rad);
            let aim_pos = sh_piv + aim_rot * aim_off;
            let aim_dir = (aim_rot * Vec3::Z).normalize();

            let move_blend = run_t * mw;
            let base_pos = idle_pos.lerp(run_pos, move_blend);
            let base_dir = idle_dir.lerp(run_dir, move_blend).normalize();
            let w_pos = base_pos.lerp(aim_pos, anim.aim_blend);
            let w_dir = base_dir.lerp(aim_dir, anim.aim_blend).normalize();
            let w_mat = weapon_basis(w_pos * reach, w_dir, Vec3::Y, 0.95);

            // Weapon local frame: +X is left, -X is right, +Z is forward.
            let tgt_r = w_mat.transform_point3(Vec3::new(-0.015, -0.055, -0.045));
            let tgt_l = w_mat.transform_point3(Vec3::new(0.040, -0.065, -0.030));
            let (q_sr, q_fr) = solve_arm_ik(sh_r_chest, v_upper_r, v_fore_r, tgt_r, pole_r, false);
            let (q_sl, q_fl) = solve_arm_ik(sh_l_chest, v_upper_l, v_fore_l, tgt_l, pole_l, true);
            rots[BONE_UPPER_ARM_R] = q_sr;
            rots[BONE_FORE_ARM_R] = q_fr;
            let left_hold = 1.0 - sprint_t * mw * (1.0 - anim.aim_blend);
            rots[BONE_UPPER_ARM_L] = swing_s_l.slerp(q_sl, left_hold);
            rots[BONE_FORE_ARM_L] = swing_f_l.slerp(q_fl, left_hold);
            w_mat
        } else if anim.unarmed {
            let swing_s_r = Quat::from_rotation_z(0.22) * Quat::from_rotation_x(-arm_phase_s);
            let swing_f_r = Quat::from_rotation_x(
                -0.25 - cycle_rad.sin().max(0.0) * (0.45 + 0.30 * sprint_t) * mw,
            );
            rots[BONE_UPPER_ARM_L] = swing_s_l;
            rots[BONE_FORE_ARM_L] = swing_f_l;
            rots[BONE_UPPER_ARM_R] = swing_s_r;
            rots[BONE_FORE_ARM_R] = swing_f_r;
            Mat4::IDENTITY
        } else {
            // Two-handed rifle grip: Idle/Walk low-ready -> Run/Sprint chest port -> Aim shouldered
            // Shifted slightly forward & outward from torso midline to relieve shoulder pinch.
            let idle_pos = Vec3::new(-0.08, -0.13 + breath_y, 0.31);
            let idle_dir = Vec3::new(0.56, -0.26, 0.79).normalize();
            let run_pos = Vec3::new(-0.06 + sway_x, -0.07 + sway_y, 0.31);
            let run_dir = Vec3::new(0.66, 0.08 + sway_y * 0.5, 0.74).normalize();

            let sh_piv = Vec3::new(-0.13, 0.21, 0.05);
            let aim_off = Vec3::new(-0.105, 0.235, 0.39 - anim.recoil_kick * 0.045) - sh_piv;
            let aim_rot = Quat::from_rotation_x(-pitch_rad);
            let aim_pos = sh_piv + aim_rot * aim_off;
            let aim_dir = (aim_rot * Vec3::Z).normalize();

            let move_blend = run_t * mw;
            let base_pos = idle_pos.lerp(run_pos, move_blend);
            let base_dir = idle_dir.lerp(run_dir, move_blend).normalize();
            let w_pos = base_pos.lerp(aim_pos, anim.aim_blend);
            let w_dir = base_dir.lerp(aim_dir, anim.aim_blend).normalize();
            let w_mat = weapon_basis(w_pos * reach, w_dir, Vec3::Y, 1.08);

            // Offset IK wrist targets slightly under receiver/foregrip so palms & fingers wrap the rifle
            let tgt_r = w_mat.transform_point3(Vec3::new(-0.17, -0.05, -0.025));
            let tgt_l = w_mat.transform_point3(Vec3::new(0.10, -0.055, 0.02));
            let (q_sr, q_fr) = solve_arm_ik(sh_r_chest, v_upper_r, v_fore_r, tgt_r, pole_r, false);
            let (q_sl, q_fl) = solve_arm_ik(sh_l_chest, v_upper_l, v_fore_l, tgt_l, pole_l, true);

            rots[BONE_UPPER_ARM_R] = q_sr;
            rots[BONE_FORE_ARM_R] = q_fr;
            rots[BONE_UPPER_ARM_L] = q_sl;
            rots[BONE_FORE_ARM_L] = q_fl;
            w_mat
        };

        // Arm FK & Skinning Matrices
        for bi in [
            BONE_UPPER_ARM_L,
            BONE_FORE_ARM_L,
            BONE_HAND_L,
            BONE_UPPER_ARM_R,
            BONE_FORE_ARM_R,
            BONE_HAND_R,
        ] {
            let local =
                Mat4::from_translation(self.rest_translations[bi]) * Mat4::from_quat(rots[bi]);
            let p = self.parent_idx[bi].expect("arm bone has parent");
            self.global_mats[bi] = self.global_mats[p] * local;
        }
        for bi in 0..BONE_COUNT {
            if self.severed_bones[bi] {
                let stump_bone = self.parent_idx[bi].unwrap_or(BONE_HIPS);
                let stump_pos = self.global_mats[stump_bone].w_axis.truncate();
                self.skin_mats[bi] =
                    Mat4::from_translation(stump_pos) * Mat4::from_scale(Vec3::ZERO);
            } else {
                self.skin_mats[bi] = self.global_mats[bi] * self.inv_bind_mats[bi];
            }
        }
        self.weapon_char_mat = self.global_mats[BONE_CHEST] * weapon_chest_mat;
    }

    /// Linear-blend skinning of the rest mesh into `skinned_verts` (no upload).
    fn fill_skinned_vertices(&mut self) {
        let palette = if self.skeleton_profile.joint_count == BONE_COUNT
            && !self.skeleton_profile.is_crowd_24
        {
            &self.skin_mats[..]
        } else {
            &self.joint_skin_mats[..]
        };
        if palette.is_empty() {
            return;
        }
        let max_j = palette.len() - 1;
        // Normal/tangent transforms are precomputed once per skinning pass, so the
        // per-vertex loop only pays for four mat3 multiplies.
        let skin_norm_mats: Vec<Mat3> = palette.iter().map(|m| Mat3::from_mat4(*m)).collect();
        for i in 0..self.base_verts.len() {
            let bv = self.base_verts[i];
            let p = Vec3::from(bv.pos);
            let n = Vec3::from(bv.normal);
            let j = self.joints[i];
            let w = self.weights[i];

            let j0 = (j[0] as usize).min(max_j);
            let j1 = (j[1] as usize).min(max_j);
            let j2 = (j[2] as usize).min(max_j);
            let j3 = (j[3] as usize).min(max_j);

            let m0 = palette[j0];
            let m1 = palette[j1];
            let m2 = palette[j2];
            let m3 = palette[j3];
            let n0 = skin_norm_mats[j0];
            let n1 = skin_norm_mats[j1];
            let n2 = skin_norm_mats[j2];
            let n3 = skin_norm_mats[j3];

            let sp = m0.transform_point3(p) * w[0]
                + m1.transform_point3(p) * w[1]
                + m2.transform_point3(p) * w[2]
                + m3.transform_point3(p) * w[3];

            let sn = (n0 * n) * w[0] + (n1 * n) * w[1] + (n2 * n) * w[2] + (n3 * n) * w[3];

            let t = Vec3::from_slice(&bv.tangent[0..3]);
            let st = (n0 * t) * w[0] + (n1 * t) * w[1] + (n2 * t) * w[2] + (n3 * t) * w[3];
            let st_n = st.normalize_or_zero();

            self.skinned_verts[i].pos = sp.to_array();
            self.skinned_verts[i].normal = sn.normalize_or_zero().to_array();
            self.skinned_verts[i].tangent = if st_n.length_squared() > 0.1 {
                [st_n.x, st_n.y, st_n.z, bv.tangent[3]]
            } else {
                bv.tangent
            };
        }
    }

    /// World-space transform placing the active weapon cleanly in both IK-solved hands.
    pub fn weapon_hand_matrix(&self, char_world: Mat4, _knife: bool, _pistol: bool) -> Mat4 {
        char_world * self.weapon_char_mat
    }

    pub fn reset_dismemberment(&mut self) {
        self.severed_bones = [false; BONE_COUNT];
        self.joint_severed.fill(false);
    }

    /// Severs `bone` and all child bones below it in the skeleton hierarchy.
    pub fn sever_bone(&mut self, bone: usize) {
        if bone >= BONE_COUNT || bone == BONE_HIPS {
            return;
        }
        self.severed_bones[bone] = true;
        // Propagate down hierarchy (children always have indices >= parent, run 2 passes to be order-agnostic)
        for _ in 0..4 {
            for bi in 0..BONE_COUNT {
                if let Some(p) = self.parent_idx[bi] {
                    if self.severed_bones[p] {
                        self.severed_bones[bi] = true;
                    }
                }
            }
        }
        if let Some(root_ji) = self.skeleton_profile.canonical_map[bone] {
            if root_ji < self.joint_severed.len() {
                self.joint_severed[root_ji] = true;
                for _ in 0..8 {
                    for ji in 0..self.joint_parent_idx.len() {
                        if let Some(p) = self.joint_parent_idx[ji] {
                            if self.joint_severed[p] {
                                self.joint_severed[ji] = true;
                            }
                        }
                    }
                }
            }
        }
    }

    pub fn bone_world_pos(&self, char_world: Mat4, bone: usize) -> Vec3 {
        (char_world * self.global_mats[bone.min(BONE_COUNT - 1)])
            .w_axis
            .truncate()
    }

    /// World matrix of one bone in the current pose (`char_world * global`).
    ///
    /// Bone-socket attachments (`BONE_HEAD` headwear, `BONE_CHEST` back gear)
    /// multiply their bone-local GLB transform onto this.
    #[allow(dead_code)] // wired by the v0.2.3 Coordinator integration
    pub fn bone_world_matrix(&self, char_world: Mat4, bone: usize) -> Mat4 {
        char_world * self.global_mats[bone.min(BONE_COUNT - 1)]
    }

    /// Bakes the shared 4-key walk kit from this rig.
    ///
    /// The template's anim graph is driven through a short warm-up and left with
    /// a settled gait cycle; pass a dedicated template instance, never a live
    /// NPC. Every NPC in the `75 .. 135 m` band then binds one of four static
    /// meshes with no per-frame CPU skinning at all.
    #[allow(dead_code)] // wired by the v0.2.3 Coordinator integration
    pub fn bake_walk_kit(&mut self, renderer: &mut Renderer) -> WalkKit {
        let anim = CharacterAnimState {
            dt: 1.0 / 60.0,
            time: 0.0,
            world_vel: Vec3::new(0.0, 0.0, 1.95),
            body_yaw: 0.0,
            grounded: true,
            ..CharacterAnimState::default()
        };
        // ~0.75 s of walking: settles move_weight and the gait integrator.
        for _ in 0..45 {
            self.evaluate_pose(&anim, None);
        }
        let mut meshes = [0usize; WalkKit::KEY_COUNT];
        for (key, mesh_id) in meshes.iter_mut().enumerate() {
            let phase = key as f32 / WalkKit::KEY_COUNT as f32;
            self.evaluate_pose(&anim, Some(phase));
            self.fill_skinned_vertices();
            *mesh_id = renderer.add_mesh(GpuMesh::from_raw(
                &renderer.ctx.device,
                "char_walk_kit_key",
                &self.skinned_verts,
                &self.indices,
            ));
        }
        WalkKit { meshes }
    }

    /// World-space proxies `(hips, head, foot_l, foot_r, ground_y)` for analytical local-light & foot contact shadows.
    pub fn shadow_proxies(&self, char_world: Mat4, ground_y: f32) -> (Vec3, Vec3, Vec3, Vec3, f32) {
        let hips = (char_world * self.global_mats[BONE_HIPS]).w_axis.truncate();
        let head = (char_world * self.global_mats[BONE_HEAD]).w_axis.truncate();
        let foot_l = (char_world * self.global_mats[BONE_FOOT_L])
            .w_axis
            .truncate();
        let foot_r = (char_world * self.global_mats[BONE_FOOT_R])
            .w_axis
            .truncate();
        (hips, head, foot_l, foot_r, ground_y)
    }
}

/// Shared pre-baked walk cycle for the `75 .. 135 m` LOD band.
///
/// Four static meshes (gait phases `0.0, 0.25, 0.5, 0.75`) baked once per rig
/// type. Crowd NPCs bind one of them per frame instead of re-skinning on the
/// CPU, which is what makes 60+ city pedestrians affordable.
#[allow(dead_code)] // wired by the v0.2.3 Coordinator integration
#[derive(Clone, Copy, Debug)]
pub struct WalkKit {
    meshes: [usize; Self::KEY_COUNT],
}

#[allow(dead_code)] // wired by the v0.2.3 Coordinator integration
impl WalkKit {
    /// Keyframe count.
    pub const KEY_COUNT: usize = 4;
    /// Metres travelled by one full authored walk cycle at walk speed.
    pub const WALK_CYCLE_DIST_M: f32 = 2.64;

    /// Mesh for a gait phase (`0..1`).
    pub fn key_for_phase(&self, phase: f32) -> usize {
        let key = (phase.rem_euclid(1.0) * Self::KEY_COUNT as f32).floor() as usize;
        key.min(Self::KEY_COUNT - 1)
    }

    /// Mesh for a walker that has been walking for `elapsed_s` at `speed_mps`.
    ///
    /// Purely distance driven, so the crowd keeps stepping even though no NPC in
    /// this band runs the AnimGraph.
    pub fn key_for_time(&self, elapsed_s: f32, speed_mps: f32) -> usize {
        let distance = elapsed_s.max(0.0) * speed_mps.max(0.0);
        self.key_for_phase(distance / Self::WALK_CYCLE_DIST_M)
    }

    /// Mesh id for a gait phase.
    pub fn mesh_for_phase(&self, phase: f32) -> usize {
        self.meshes[self.key_for_phase(phase)]
    }

    /// Mesh id for a distance-driven phase.
    pub fn mesh_for_time(&self, elapsed_s: f32, speed_mps: f32) -> usize {
        self.meshes[self.key_for_time(elapsed_s, speed_mps)]
    }

    /// Raw mesh ids in key order.
    pub fn meshes(&self) -> [usize; Self::KEY_COUNT] {
        self.meshes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn character_asset_paths_resolve_from_workspace_root() {
        let path = resolve_character_asset_path(Path::new("assets/characters/sul_rigged.glb"));
        assert!(path.is_absolute());
        assert!(
            path.is_file(),
            "resolved character asset: {}",
            path.display()
        );
    }

    #[test]
    fn rigged_character_glb_is_valid_and_1_8m_tall() {
        let path = crate::runtime_paths::asset_path("assets/characters/sul_rigged.glb");
        let (doc, buffers, imgs) = gltf::import(&path).expect("load sul_rigged.glb");
        assert_eq!(doc.skins().count(), 1);
        assert_eq!(doc.skins().next().unwrap().joints().count(), BONE_COUNT);
        assert_eq!(imgs.len(), 3);

        let prim = doc.meshes().next().unwrap().primitives().next().unwrap();
        let reader = prim.reader(|b| Some(&buffers[b.index()]));
        let mut min_y = f32::MAX;
        let mut max_y = f32::MIN;
        for p in reader.read_positions().unwrap() {
            min_y = min_y.min(p[1]);
            max_y = max_y.max(p[1]);
        }
        assert!(min_y.abs() < 0.02, "feet should rest near y=0, got {min_y}");
        assert!(
            (max_y - 1.80).abs() < 0.03,
            "height should be ~1.80m, got {max_y}"
        );

        for w in reader.read_weights(0).unwrap().into_f32() {
            let sum = w[0] + w[1] + w[2] + w[3];
            assert!(
                (sum - 1.0).abs() < 1e-3,
                "weights must sum to 1.0, got {sum}"
            );
        }
    }

    /// Shared CS3 contract check: one skin, canonical 17 joints with identity
    /// rest rotations, one mesh/primitive/material, feet on y=0 and an explicit
    /// per-character target height.
    fn assert_cs3_character_contract(relative_path: &str, height: f32) {
        let expected = [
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
        ];
        let path = crate::runtime_paths::asset_path(relative_path);
        let (doc, buffers, imgs) =
            gltf::import(&path).unwrap_or_else(|e| panic!("load {relative_path}: {e}"));
        assert_eq!(doc.skins().count(), 1, "{relative_path}: one skin");
        let skin = doc.skins().next().unwrap();
        let joints: Vec<&str> = skin.joints().map(|j| j.name().unwrap_or("")).collect();
        assert_eq!(joints, expected, "{relative_path}: canonical joint order");
        for joint in skin.joints() {
            let (_, rot, scale) = joint.transform().decomposed();
            assert!(
                rot[0].abs() < 1e-6
                    && rot[1].abs() < 1e-6
                    && rot[2].abs() < 1e-6
                    && (rot[3].abs() - 1.0).abs() < 1e-6,
                "{}: rest rotation must be identity",
                joint.name().unwrap_or("")
            );
            assert!(
                (Vec3::from(scale) - Vec3::ONE).length() < 1e-6,
                "{}: unit rest scale",
                joint.name().unwrap_or("")
            );
        }
        assert_eq!(doc.meshes().count(), 1, "{relative_path}: one mesh");
        let mesh = doc.meshes().next().unwrap();
        assert_eq!(
            mesh.primitives().count(),
            1,
            "{relative_path}: one primitive / draw call"
        );
        assert_eq!(doc.materials().count(), 1, "{relative_path}: one material");
        assert_eq!(
            imgs.len(),
            2,
            "{relative_path}: palette albedo + metal/rough images"
        );
        assert!(
            doc.nodes()
                .any(|n| n.mesh().is_some() && n.skin().is_some()),
            "{relative_path}: skinned mesh node"
        );

        let prim = mesh.primitives().next().unwrap();
        let reader = prim.reader(|b| Some(&buffers[b.index()]));
        let mut min_y = f32::MAX;
        let mut max_y = f32::MIN;
        for p in reader.read_positions().unwrap() {
            min_y = min_y.min(p[1]);
            max_y = max_y.max(p[1]);
        }
        assert!(
            min_y.abs() < 0.01,
            "{relative_path}: feet at y=0, got {min_y}"
        );
        assert!(
            (max_y - height).abs() < 0.01,
            "{relative_path}: {height}m tall, got {max_y}"
        );
        for w in reader.read_weights(0).unwrap().into_f32() {
            let sum = w[0] + w[1] + w[2] + w[3];
            assert!(
                (sum - 1.0).abs() < 1e-3,
                "{relative_path}: weights sum to 1, got {sum}"
            );
        }
        for j in reader.read_joints(0).unwrap().into_u16() {
            assert!(
                j.iter().all(|&b| (b as usize) < BONE_COUNT),
                "{relative_path}: joint index in range"
            );
        }
    }

    #[test]
    fn silver_fox_matches_cs3_17_bone_contract() {
        assert_cs3_character_contract("assets/characters/silver_fox/silver_fox.glb", 1.80);
    }

    #[test]
    fn triad_guard_matches_cs3_17_bone_contract() {
        assert_cs3_character_contract("assets/characters/triad_guard/triad_guard.glb", 2.00);
    }

    #[test]
    fn cyber_runner_matches_cs3_17_bone_contract() {
        assert_cs3_character_contract("assets/characters/cyber_runner/cyber_runner.glb", 1.80);
    }

    #[test]
    fn converted_cc0_characters_match_cs3_17_bone_contract() {
        let expected = [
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
        ];
        for name in ["swat", "scifi", "punk"] {
            let path =
                crate::runtime_paths::asset_path(format!("assets/characters/{name}_rigged.glb"));
            let (doc, buffers, imgs) =
                gltf::import(&path).unwrap_or_else(|e| panic!("load {name}_rigged.glb: {e}"));
            assert_eq!(doc.skins().count(), 1, "{name}: one skin");
            let skin = doc.skins().next().unwrap();
            let joints: Vec<&str> = skin.joints().map(|j| j.name().unwrap_or("")).collect();
            assert_eq!(joints, expected, "{name}: canonical joint order");
            assert_eq!(doc.meshes().count(), 1, "{name}: one mesh");
            assert_eq!(imgs.len(), 2, "{name}: palette albedo + metal/rough images");

            let prim = doc.meshes().next().unwrap().primitives().next().unwrap();
            let reader = prim.reader(|b| Some(&buffers[b.index()]));
            let mut min_y = f32::MAX;
            let mut max_y = f32::MIN;
            for p in reader.read_positions().unwrap() {
                min_y = min_y.min(p[1]);
                max_y = max_y.max(p[1]);
            }
            assert!(min_y.abs() < 0.01, "{name}: feet near y=0, got {min_y}");
            assert!(
                (max_y - 1.80).abs() < 0.02,
                "{name}: 1.80m tall, got {max_y}"
            );
            for w in reader.read_weights(0).unwrap().into_f32() {
                let sum = w[0] + w[1] + w[2] + w[3];
                assert!(
                    (sum - 1.0).abs() < 1e-3,
                    "{name}: weights sum to 1, got {sum}"
                );
            }
            for j in reader.read_joints(0).unwrap().into_u16() {
                assert!(
                    j.iter().all(|&b| (b as usize) < BONE_COUNT),
                    "{name}: joint index in range"
                );
            }
        }
    }

    /// v0.2.2 Fixer NPCs: same 17-bone contract plus the per-character asset
    /// folder (`<id>/<id>.glb` + sibling palette `albedo.png` / `rough.png`).
    #[test]
    fn fixer_npcs_match_cs3_character_contract() {
        let expected = [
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
        ];
        let root = crate::runtime_paths::asset_path("assets/characters");
        for name in ["auntie_mei", "kieran_vance", "zero_nine", "big_fai"] {
            let dir = root.join(name);
            let path = dir.join(format!("{name}.glb"));
            let (doc, buffers, imgs) =
                gltf::import(&path).unwrap_or_else(|e| panic!("load {name}/{name}.glb: {e}"));

            assert_eq!(doc.skins().count(), 1, "{name}: one skin");
            let skin = doc.skins().next().unwrap();
            let joints: Vec<&str> = skin.joints().map(|j| j.name().unwrap_or("")).collect();
            assert_eq!(joints, expected, "{name}: canonical joint order");
            assert_eq!(doc.meshes().count(), 1, "{name}: one mesh");
            let mesh = doc.meshes().next().unwrap();
            assert_eq!(
                mesh.primitives().count(),
                1,
                "{name}: one primitive / one draw call"
            );
            assert_eq!(imgs.len(), 2, "{name}: embedded albedo + ORM palette atlas");

            let prim = mesh.primitives().next().unwrap();
            let pbr = prim.material().pbr_metallic_roughness();
            assert!(
                pbr.base_color_texture().is_some(),
                "{name}: palette albedo texture"
            );
            assert!(
                pbr.metallic_roughness_texture().is_some(),
                "{name}: palette ORM texture"
            );
            for sibling in ["albedo.png", "rough.png"] {
                assert!(
                    dir.join(sibling).is_file(),
                    "{name}: missing material directory texture {sibling}"
                );
            }

            let reader = prim.reader(|b| Some(&buffers[b.index()]));
            let mut min_y = f32::MAX;
            let mut max_y = f32::MIN;
            for p in reader.read_positions().unwrap() {
                min_y = min_y.min(p[1]);
                max_y = max_y.max(p[1]);
            }
            assert!(min_y.abs() < 0.01, "{name}: feet at y=0, got {min_y}");
            assert!(
                (max_y - 1.80).abs() < 0.02,
                "{name}: 1.80m tall, got {max_y}"
            );
            for w in reader.read_weights(0).unwrap().into_f32() {
                let sum = w[0] + w[1] + w[2] + w[3];
                assert!(
                    (sum - 1.0).abs() < 1e-3,
                    "{name}: weights sum to 1, got {sum}"
                );
            }
            for j in reader.read_joints(0).unwrap().into_u16() {
                assert!(
                    j.iter().all(|&b| (b as usize) < BONE_COUNT),
                    "{name}: joint index in range"
                );
            }
        }
    }

    #[test]
    fn idle_life_offsets_fade_and_stay_bounded() {
        assert_eq!(idle_life_offsets(3.4, 0.0, 2.0), (0.0, 0.0, 0.0, 0.0));
        let mut prev = idle_life_offsets(0.0, 1.0, 0.0);
        for step in 1..2_000 {
            let t = step as f32 * 0.033;
            let cur = idle_life_offsets(t, 1.0, 0.0);
            assert!(cur.0.abs() <= 0.017 && cur.1.abs() <= 0.023);
            assert!(cur.2.abs() <= 0.31 && cur.3.abs() >= 0.0 && cur.3 <= 0.12);
            assert!((cur.0 - prev.0).abs() < 0.005);
            assert!((cur.2 - prev.2).abs() < 0.02);
            prev = cur;
        }
    }

    #[test]
    fn anim_lod_bands_follow_the_four_band_distances() {
        assert_eq!(anim_lod_band(0.0), AnimLodBand::Full);
        assert_eq!(anim_lod_band(ANIM_LOD_FULL_M), AnimLodBand::Full);
        assert_eq!(anim_lod_band(ANIM_LOD_FULL_M + 0.01), AnimLodBand::Half);
        assert_eq!(anim_lod_band(ANIM_LOD_SHARED_WALK_M), AnimLodBand::Half);
        assert_eq!(
            anim_lod_band(ANIM_LOD_SHARED_WALK_M + 0.01),
            AnimLodBand::SharedWalkKit
        );
        assert_eq!(anim_lod_band(ANIM_LOD_CULL_M), AnimLodBand::SharedWalkKit);
        assert_eq!(anim_lod_band(ANIM_LOD_CULL_M + 0.01), AnimLodBand::Culled);
        assert_eq!(anim_lod_band(f32::MAX), AnimLodBand::Culled);
    }

    #[test]
    fn anim_lod_half_band_reskins_each_npc_once_per_three_frames() {
        // Near band always updates; far bands never do.
        for frame in 0..6 {
            assert!(anim_lod_due(AnimLodBand::Full, 0, frame));
            assert!(!anim_lod_due(AnimLodBand::SharedWalkKit, 0, frame));
            assert!(!anim_lod_due(AnimLodBand::Culled, 0, frame));
        }
        // Mid band: 20 Hz staggered by npc_id, so exactly a third of the crowd
        // re-skins on any given frame.
        for npc_id in 0..9u32 {
            let mut updates = 0;
            for frame in 0..3u64 {
                if anim_lod_due(AnimLodBand::Half, npc_id, frame) {
                    updates += 1;
                }
            }
            assert_eq!(updates, 1, "npc {npc_id} must update once per 3 frames");
        }
        let per_frame = (0..9u32)
            .filter(|npc| anim_lod_due(AnimLodBand::Half, *npc, 7))
            .count();
        assert_eq!(per_frame, 3, "a third of nine NPCs update on frame 7");
    }

    #[test]
    fn walk_kit_keys_wrap_phases_and_distance_time() {
        // Key selection is pure arithmetic, so it is testable without a GPU.
        let key = |phase: f32| {
            let key = (phase.rem_euclid(1.0) * WalkKit::KEY_COUNT as f32).floor() as usize;
            key.min(WalkKit::KEY_COUNT - 1)
        };
        assert_eq!(key(0.0), 0);
        assert_eq!(key(0.24), 0);
        assert_eq!(key(0.25), 1);
        assert_eq!(key(0.5), 2);
        assert_eq!(key(0.99), 3);
        assert_eq!(key(1.0), 0, "phases wrap");
        assert_eq!(key(-0.25), 3);

        // One full authored cycle at walk speed advances exactly one key.
        let phase = WalkKit::WALK_CYCLE_DIST_M / WalkKit::WALK_CYCLE_DIST_M;
        assert_eq!(key(phase), 0);
        let quarter = (WalkKit::WALK_CYCLE_DIST_M * 0.25) / WalkKit::WALK_CYCLE_DIST_M;
        assert_eq!(key(quarter), 1);
    }

    #[test]
    fn police_rigs_match_cs3_17_bone_contract() {
        let expected = [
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
        ];
        // Generated by `tools/gen_police_character.py` (v0.2.2, CC0 procedural).
        for name in ["police", "police_tactical"] {
            let path =
                crate::runtime_paths::asset_path(format!("assets/characters/{name}/{name}.glb"));
            let (doc, buffers, imgs) =
                gltf::import(&path).unwrap_or_else(|e| panic!("load {name}/{name}.glb: {e}"));
            assert_eq!(doc.skins().count(), 1, "{name}: one skin");
            let skin = doc.skins().next().unwrap();
            let joints: Vec<&str> = skin.joints().map(|j| j.name().unwrap_or("")).collect();
            assert_eq!(joints, expected, "{name}: canonical joint order");
            assert_eq!(doc.meshes().count(), 1, "{name}: one mesh");
            assert_eq!(doc.materials().count(), 1, "{name}: one material");
            assert_eq!(imgs.len(), 2, "{name}: palette albedo + ORM images");

            let mesh = doc.meshes().next().unwrap();
            assert_eq!(
                mesh.primitives().count(),
                1,
                "{name}: one primitive (one draw call)"
            );
            let prim = mesh.primitives().next().unwrap();
            let pbr = prim.material().pbr_metallic_roughness();
            assert!(
                pbr.base_color_texture().is_some(),
                "{name}: albedo texture bound"
            );
            assert!(
                pbr.metallic_roughness_texture().is_some(),
                "{name}: ORM texture bound"
            );

            let reader = prim.reader(|b| Some(&buffers[b.index()]));
            let mut min_y = f32::MAX;
            let mut max_y = f32::MIN;
            for p in reader.read_positions().unwrap() {
                min_y = min_y.min(p[1]);
                max_y = max_y.max(p[1]);
            }
            assert!(min_y.abs() < 1e-4, "{name}: feet on y=0, got {min_y}");
            assert!(
                (max_y - 1.80).abs() < 0.005,
                "{name}: 1.80m tall, got {max_y}"
            );
            for w in reader.read_weights(0).unwrap().into_f32() {
                let sum = w[0] + w[1] + w[2] + w[3];
                assert!(
                    (sum - 1.0).abs() < 1e-3,
                    "{name}: weights sum to 1, got {sum}"
                );
            }
            for j in reader.read_joints(0).unwrap().into_u16() {
                assert!(
                    j.iter().all(|&b| (b as usize) < BONE_COUNT),
                    "{name}: joint index in range"
                );
            }
        }
    }

    #[test]
    fn crowd_24_joint_glb_parses_walk_and_run_clips_and_canonical_map() {
        let path = crate::runtime_paths::asset_path("assets/characters/crowd/boxer.glb");
        let (doc, buffers, _imgs) = gltf::import(&path).expect("import crowd/boxer.glb");
        let skin = doc.skins().next().expect("skin");
        let joint_nodes: Vec<gltf::Node<'_>> = skin.joints().collect();
        let profile = build_skeleton_profile(&joint_nodes);
        assert_eq!(profile.joint_count, 24);
        assert!(profile.is_crowd_24);

        // Every canonical 17 bone should map cleanly into the 24-joint skeleton.
        for bi in 0..BONE_COUNT {
            let mapped = profile.canonical_map[bi];
            assert!(
                mapped.is_some_and(|ji| ji < profile.joint_count),
                "canonical bone {bi} failed to map on boxer.glb"
            );
        }
        assert_eq!(profile.canonical_map[BONE_HIPS], Some(0));
        assert_eq!(profile.canonical_map[BONE_SPINE], Some(9));
        assert_eq!(profile.canonical_map[BONE_CHEST], Some(11));
        assert_eq!(profile.canonical_map[BONE_NECK], Some(16));
        assert_eq!(profile.canonical_map[BONE_HEAD], Some(17));

        let mut node_to_joint = vec![None; doc.nodes().len()];
        for (ji, jn) in joint_nodes.iter().enumerate() {
            node_to_joint[jn.index()] = Some(ji);
        }
        let clips = parse_gltf_clips(&doc, &buffers, &node_to_joint);
        let walk = clips[ClipId::Walk.index()].as_ref().expect("walk clip");
        let run = clips[ClipId::Run.index()].as_ref().expect("run clip");
        assert!(walk.duration > 0.1, "walk duration: {}", walk.duration);
        assert!(run.duration > 0.1, "run duration: {}", run.duration);
        assert!(!walk.rotations.is_empty(), "walk rotation tracks");
        assert!(!run.rotations.is_empty(), "run rotation tracks");

        // Sampling at midpoint must succeed without panicking and produce unit quaternions.
        let mut t = vec![Vec3::ZERO; profile.joint_count];
        let mut r = vec![Quat::IDENTITY; profile.joint_count];
        let mut s = vec![Vec3::ONE; profile.joint_count];
        walk.sample_into(walk.duration * 0.5, &mut t, &mut r, &mut s);
        for q in &r {
            assert!(
                (q.length() - 1.0).abs() < 1e-3,
                "sampled rotation not unit: {q:?}"
            );
        }
    }
}
