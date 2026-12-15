use std::f32::consts::TAU;
use std::path::Path;
use glam::{Mat3, Mat4, Quat, Vec2, Vec3};
use engine_render::{GpuMesh, PbrMaterial, Renderer, Vertex};
use crate::cs2_map_import::decode_gltf_image;

pub const BONE_COUNT: usize = 17;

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
    (final_thigh_x, final_knee_x, final_foot_x, idle_spread + strafe_z)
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

    let q_upper = Quat::from_mat3(&(Mat3::from_cols(ax1, b1, c1) * Mat3::from_cols(ax0, b0, c0).transpose()));
    let fore_local_dir = q_upper.conjugate() * fore_dir;
    let q_fore = Quat::from_rotation_arc(v_fore.normalize(), fore_local_dir.normalize());
    (q_upper, q_fore)
}

impl RiggedCharacter {
    pub fn load(renderer: &mut Renderer, path: &Path) -> Option<Self> {
        let (doc, buffers, images) = gltf::import(path).ok()?;
        let skin = doc.skins().next()?;
        let joint_nodes: Vec<gltf::Node<'_>> = skin.joints().collect();
        if joint_nodes.len() != BONE_COUNT {
            return None;
        }

        let mut node_to_bone = vec![None; doc.nodes().len()];
        for (bi, jn) in joint_nodes.iter().enumerate() {
            node_to_bone[jn.index()] = Some(bi);
        }

        let mut parent_idx = [None; BONE_COUNT];
        let mut rest_translations = [Vec3::ZERO; BONE_COUNT];
        for (bi, jn) in joint_nodes.iter().enumerate() {
            let (t, _, _) = jn.transform().decomposed();
            rest_translations[bi] = Vec3::from(t);
            for ch in jn.children() {
                if let Some(child_bi) = node_to_bone[ch.index()] {
                    parent_idx[child_bi] = Some(bi);
                }
            }
        }

        let mut inv_bind_mats = [Mat4::IDENTITY; BONE_COUNT];
        let sreader = skin.reader(|b| Some(&buffers[b.index()]));
        if let Some(ibms) = sreader.read_inverse_bind_matrices() {
            for (bi, m) in ibms.enumerate().take(BONE_COUNT) {
                inv_bind_mats[bi] = Mat4::from_cols_array_2d(&m);
            }
        }

        let mesh = doc.meshes().next()?;
        let prim = mesh.primitives().next()?;
        let reader = prim.reader(|b| Some(&buffers[b.index()]));
        let pos: Vec<[f32; 3]> = reader.read_positions()?.collect();
        let nrm: Vec<[f32; 3]> = reader.read_normals().map(|n| n.collect()).unwrap_or_else(|| vec![[0.0, 1.0, 0.0]; pos.len()]);
        let uv: Vec<[f32; 2]> = reader.read_tex_coords(0).map(|t| t.into_f32().collect()).unwrap_or_else(|| vec![[0.0, 0.0]; pos.len()]);
        let jnts: Vec<[u8; 4]> = reader.read_joints(0)?.into_u16().map(|j| [j[0] as u8, j[1] as u8, j[2] as u8, j[3] as u8]).collect();
        let wgts: Vec<[f32; 4]> = reader.read_weights(0)?.into_f32().collect();
        let indices: Vec<u32> = reader.read_indices()?.into_u32().collect();

        // Compute UV-aligned per-vertex tangents so normalTexture shades rotated photogrammetry UV charts cleanly
        let mut tan1 = vec![Vec3::ZERO; pos.len()];
        let mut tan2 = vec![Vec3::ZERO; pos.len()];
        for tri in indices.chunks_exact(3) {
            let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            let (v0, v1, v2) = (Vec3::from(pos[i0]), Vec3::from(pos[i1]), Vec3::from(pos[i2]));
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
                let w = if n.cross(t).dot(tan2[i]) < 0.0 { -1.0 } else { 1.0 };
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
        let mesh_id = renderer.add_mesh(GpuMesh::from_raw_dynamic(&renderer.ctx.device, "sul_player", &skinned_verts, &indices));
        renderer.meshes[mesh_id].double_sided = true;

        let mat = prim.material();
        let pbr = mat.pbr_metallic_roughness();
        let alb = pbr.base_color_texture().and_then(|t| decode_gltf_image(&images, t.texture().source().index()));
        let nrm_img = mat.normal_texture().and_then(|t| decode_gltf_image(&images, t.texture().source().index()));
        let mut arm = pbr.metallic_roughness_texture().and_then(|t| decode_gltf_image(&images, t.texture().source().index()));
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
        Self {
            mesh_id,
            material_id: self.material_id,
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
        }
    }

    pub fn update_and_skin(&mut self, renderer: &Renderer, anim: &CharacterAnimState) {
        let mut rots = [Quat::IDENTITY; BONE_COUNT];
        let mut hip_offset = Vec3::ZERO;
        let dt = anim.dt.clamp(0.0005, 0.05);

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
        let move_rate = if target_move > self.graph.move_weight { 14.0 } else { 9.5 };
        self.graph.move_weight += (target_move - self.graph.move_weight) * (1.0 - (-dt * move_rate).exp());
        self.graph.smooth_crouch += (anim.crouch_t - self.graph.smooth_crouch) * (1.0 - (-dt * 11.0).exp());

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
        let cycle_dist = raw_cycle_dist * (1.0 - self.graph.smooth_crouch) + 2.30 * self.graph.smooth_crouch;
        if anim.grounded && horiz_speed > 0.15 {
            let dir_sign = if self.graph.smooth_local_vel.y < -0.25 { -1.0 } else { 1.0 };
            self.graph.gait_cycle = (self.graph.gait_cycle + dir_sign * (horiz_speed * dt / cycle_dist)).rem_euclid(1.0);
        }

        // Turn-in-place shuffle when stationary and rotating pelvis
        let turn_active = horiz_speed < 0.6 && anim.grounded && anim.body_yaw_vel.abs() > 0.55;
        let turn_target = if turn_active { 1.0 } else { 0.0 };
        self.graph.turn_step_weight += (turn_target - self.graph.turn_step_weight) * (1.0 - (-dt * 10.0).exp());
        if self.graph.turn_step_weight > 0.02 {
            self.graph.turn_step_phase = (self.graph.turn_step_phase + dt * 2.1).rem_euclid(1.0);
        }

        let mw = self.graph.move_weight;
        let phase_l = self.graph.gait_cycle;
        let phase_r = (self.graph.gait_cycle + 0.5).rem_euclid(1.0);
        let cycle_rad = phase_l * TAU;
        let breath = (anim.time * 2.1).sin();

        // Pelvis motion: gentle walk dip vs elastic running flight bounce
        let walk_dip = -((cycle_rad * 2.0).cos() * 0.5 + 0.5) * 0.028 * walk_only * mw;
        let run_bounce = ((cycle_rad * 2.0).sin() * 0.5 + 0.25) * (0.045 * run_t + 0.03 * sprint_t) * mw;
        let crouch_drop = -0.255 * self.graph.smooth_crouch;
        let pre_jump_drop = -0.17 * anim.pre_jump_t;
        let land_drop = -0.14 * (self.graph.land_impact * std::f32::consts::PI).sin();
        hip_offset.y = crouch_drop + pre_jump_drop + walk_dip + run_bounce + land_drop;
        hip_offset.x = (cycle_rad.cos() * (0.032 - 0.012 * run_t)) * mw;

        let hip_twist = cycle_rad.cos() * (0.07 + 0.05 * run_t + 0.05 * sprint_t) * mw * (1.0 - anim.aim_blend * 0.55);
        let hip_roll = cycle_rad.sin() * (0.04 + 0.03 * run_t + 0.02 * sprint_t) * mw;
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
        let bank_roll = (self.graph.smooth_local_accel.x * 0.015 + anim.body_yaw_vel * 0.035).clamp(-0.16, 0.16);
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
        rots[BONE_CHEST] = Quat::from_rotation_y(spine_counter * 0.5 + lby_yaw * 0.52 + rifle_blade)
            * Quat::from_rotation_x(fwd_lean * 0.45 + breath * 0.016)
            * Quat::from_rotation_z(bank_roll * 0.45);

        let head_yaw = lby_yaw * 0.08 - rifle_blade * 0.85;
        let head_pitch = (-anim.aim_pitch).clamp(-0.45, 0.45) * (0.40 + anim.aim_blend * 0.55);
        let cheek_weld = if !anim.holding_knife && !anim.holding_grenade { anim.aim_blend } else { 0.0 };
        rots[BONE_NECK] = Quat::from_rotation_y(head_yaw * 0.45)
            * Quat::from_rotation_x(head_pitch * 0.35 + cheek_weld * 0.07);
        rots[BONE_HEAD] = Quat::from_rotation_y(head_yaw * 0.55)
            * Quat::from_rotation_x(head_pitch * 0.65)
            * Quat::from_rotation_z(-0.13 * cheek_weld);

        // Legs & Ankles: blend grounded gait (including pre-jump crouch) with dynamic velocity-driven aerial pose
        let strafe_norm = (self.graph.smooth_local_vel.x / horiz_speed.max(1.0)).clamp(-1.0, 1.0);
        let t_l = (self.graph.turn_step_phase * TAU).sin() * self.graph.turn_step_weight;
        let t_r = ((self.graph.turn_step_phase + 0.5) * TAU).sin() * self.graph.turn_step_weight;
        let crouch_eff = (self.graph.smooth_crouch + self.graph.land_impact * 0.38 + anim.pre_jump_t * 0.58).min(1.0);

        let (mut tl_x, mut kl_x, mut fl_x, mut tl_z) = eval_leg_gait(phase_l, mw, run_t, sprint_t, strafe_norm, crouch_eff, t_l, true);
        let (mut tr_x, mut kr_x, mut fr_x, mut tr_z) = eval_leg_gait(phase_r, mw, run_t, sprint_t, strafe_norm, crouch_eff, t_r, false);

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

        // Prevent shoes (heel/mid/toe sole points) from clipping below ground when crouching or landing
        if anim.grounded {
            let mut min_sole_y = f32::INFINITY;
            for fi in [BONE_FOOT_L, BONE_FOOT_R] {
                let m = self.global_mats[fi];
                for z in [-0.05_f32, 0.04, 0.14] {
                    min_sole_y = min_sole_y.min(m.transform_point3(Vec3::new(0.0, -0.095, z)).y);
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
        let pole_r_base = Vec3::new(-0.65, -0.75, -0.30);
        let pole_r = pole_r_base.lerp(Vec3::new(-0.88, -0.35, -0.18), anim.aim_blend);

        let sway_x = cycle_rad.sin() * (0.032 + 0.025 * sprint_t) * run_t * mw;
        let sway_y = (cycle_rad * 2.0).cos().abs() * (0.028 + 0.022 * sprint_t) * run_t * mw;
        let breath_y = breath * 0.008 * (1.0 - mw);
        let pitch_rad = anim.aim_pitch.clamp(-0.65, 0.72) + anim.recoil_kick * 0.09;

        let arm_phase_s = cycle_rad.sin() * (0.48 + 0.36 * sprint_t) * mw;
        let swing_s_l = Quat::from_rotation_z(-0.22) * Quat::from_rotation_x(arm_phase_s);
        let swing_f_l = Quat::from_rotation_x(-0.25 - (-cycle_rad.sin()).max(0.0) * (0.45 + 0.30 * sprint_t) * mw);

        let weapon_chest_mat = if anim.holding_knife || anim.holding_grenade {
            let idle_pos = Vec3::new(-0.22, -0.16 + breath_y, 0.24);
            let run_pos = Vec3::new(-0.20 + sway_x, -0.06 + sway_y, 0.26);
            let act_pos = Vec3::new(-0.14, 0.0, 0.38 - anim.recoil_kick * 0.05);
            let idle_dir = Vec3::new(0.10, -0.25, 0.96).normalize();
            let act_dir = Vec3::new(0.0, pitch_rad.sin(), pitch_rad.cos()).normalize();
            let carry_pos = idle_pos.lerp(run_pos, run_t * mw);
            let w_pos = carry_pos.lerp(act_pos, anim.aim_blend);
            let w_dir = idle_dir.lerp(act_dir, anim.aim_blend).normalize();
            let w_mat = weapon_basis(w_pos, w_dir, Vec3::Y, if anim.holding_knife { 1.05 } else { 0.92 });
            let tgt_r = w_mat.transform_point3(Vec3::new(-0.04, -0.04, 0.0));
            let (q_sr, q_fr) = solve_arm_ik(sh_r_chest, v_upper_r, v_fore_r, tgt_r, pole_r, false);
            rots[BONE_UPPER_ARM_R] = q_sr;
            rots[BONE_FORE_ARM_R] = q_fr;
            rots[BONE_UPPER_ARM_L] = swing_s_l;
            rots[BONE_FORE_ARM_L] = swing_f_l;
            w_mat
        } else if anim.holding_pistol {
            let idle_pos = Vec3::new(-0.05, -0.15 + breath_y, 0.26);
            let idle_dir = Vec3::new(0.16, -0.40, 0.90).normalize();
            let run_pos = Vec3::new(-0.12 + sway_x, -0.08 + sway_y, 0.26);
            let run_dir = Vec3::new(0.20, -0.12, 0.97).normalize();

            let sh_piv = Vec3::new(-0.06, 0.22, 0.04);
            let aim_off = Vec3::new(-0.02, 0.27, 0.48 - anim.recoil_kick * 0.04) - sh_piv;
            let aim_rot = Quat::from_rotation_x(-pitch_rad);
            let aim_pos = sh_piv + aim_rot * aim_off;
            let aim_dir = (aim_rot * Vec3::Z).normalize();

            let move_blend = run_t * mw;
            let base_pos = idle_pos.lerp(run_pos, move_blend);
            let base_dir = idle_dir.lerp(run_dir, move_blend).normalize();
            let w_pos = base_pos.lerp(aim_pos, anim.aim_blend);
            let w_dir = base_dir.lerp(aim_dir, anim.aim_blend).normalize();
            let w_mat = weapon_basis(w_pos, w_dir, Vec3::Y, 0.95);

            let tgt_r = w_mat.transform_point3(Vec3::new(-0.06, -0.04, -0.02));
            let tgt_l = w_mat.transform_point3(Vec3::new(-0.05, -0.05, 0.03));
            let (q_sr, q_fr) = solve_arm_ik(sh_r_chest, v_upper_r, v_fore_r, tgt_r, pole_r, false);
            let (q_sl, q_fl) = solve_arm_ik(sh_l_chest, v_upper_l, v_fore_l, tgt_l, pole_l, true);
            rots[BONE_UPPER_ARM_R] = q_sr;
            rots[BONE_FORE_ARM_R] = q_fr;
            let left_hold = 1.0 - sprint_t * mw * (1.0 - anim.aim_blend);
            rots[BONE_UPPER_ARM_L] = swing_s_l.slerp(q_sl, left_hold);
            rots[BONE_FORE_ARM_L] = swing_f_l.slerp(q_fl, left_hold);
            w_mat
        } else {
            // Two-handed rifle grip: Idle/Walk low-ready -> Run/Sprint chest port -> Aim shouldered
            let idle_pos = Vec3::new(-0.02, -0.15 + breath_y, 0.25);
            let idle_dir = Vec3::new(0.56, -0.28, 0.78).normalize();
            let run_pos = Vec3::new(sway_x, -0.08 + sway_y, 0.26);
            let run_dir = Vec3::new(0.68, 0.08 + sway_y * 0.5, 0.72).normalize();

            let sh_piv = Vec3::new(-0.11, 0.22, 0.04);
            let aim_off = Vec3::new(-0.065, 0.245, 0.34 - anim.recoil_kick * 0.045) - sh_piv;
            let aim_rot = Quat::from_rotation_x(-pitch_rad);
            let aim_pos = sh_piv + aim_rot * aim_off;
            let aim_dir = (aim_rot * Vec3::Z).normalize();

            let move_blend = run_t * mw;
            let base_pos = idle_pos.lerp(run_pos, move_blend);
            let base_dir = idle_dir.lerp(run_dir, move_blend).normalize();
            let w_pos = base_pos.lerp(aim_pos, anim.aim_blend);
            let w_dir = base_dir.lerp(aim_dir, anim.aim_blend).normalize();
            let w_mat = weapon_basis(w_pos, w_dir, Vec3::Y, 1.08);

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
            let local = Mat4::from_translation(self.rest_translations[bi]) * Mat4::from_quat(rots[bi]);
            let p = self.parent_idx[bi].expect("arm bone has parent");
            self.global_mats[bi] = self.global_mats[p] * local;
        }
        for bi in 0..BONE_COUNT {
            if self.severed_bones[bi] {
                let stump_bone = self.parent_idx[bi].unwrap_or(BONE_HIPS);
                let stump_pos = self.global_mats[stump_bone].w_axis.truncate();
                self.skin_mats[bi] = Mat4::from_translation(stump_pos) * Mat4::from_scale(Vec3::ZERO);
            } else {
                self.skin_mats[bi] = self.global_mats[bi] * self.inv_bind_mats[bi];
            }
        }
        self.weapon_char_mat = self.global_mats[BONE_CHEST] * weapon_chest_mat;

        // Linear-blend skinning across vertices
        for i in 0..self.base_verts.len() {
            let bv = self.base_verts[i];
            let p = Vec3::from(bv.pos);
            let n = Vec3::from(bv.normal);
            let j = self.joints[i];
            let w = self.weights[i];

            let m0 = self.skin_mats[j[0] as usize];
            let m1 = self.skin_mats[j[1] as usize];
            let m2 = self.skin_mats[j[2] as usize];
            let m3 = self.skin_mats[j[3] as usize];

            let sp = m0.transform_point3(p) * w[0]
                + m1.transform_point3(p) * w[1]
                + m2.transform_point3(p) * w[2]
                + m3.transform_point3(p) * w[3];

            let sn = (Mat3::from_mat4(m0) * n) * w[0]
                + (Mat3::from_mat4(m1) * n) * w[1]
                + (Mat3::from_mat4(m2) * n) * w[2]
                + (Mat3::from_mat4(m3) * n) * w[3];

            let t = Vec3::from_slice(&bv.tangent[0..3]);
            let st = (Mat3::from_mat4(m0) * t) * w[0]
                + (Mat3::from_mat4(m1) * t) * w[1]
                + (Mat3::from_mat4(m2) * t) * w[2]
                + (Mat3::from_mat4(m3) * t) * w[3];
            let st_n = st.normalize_or_zero();

            self.skinned_verts[i].pos = sp.to_array();
            self.skinned_verts[i].normal = sn.normalize_or_zero().to_array();
            self.skinned_verts[i].tangent = if st_n.length_squared() > 0.1 {
                [st_n.x, st_n.y, st_n.z, bv.tangent[3]]
            } else {
                bv.tangent
            };
        }
        renderer.update_mesh_vertices(self.mesh_id, &self.skinned_verts);
    }

    /// World-space transform placing the active weapon cleanly in both IK-solved hands.
    pub fn weapon_hand_matrix(&self, char_world: Mat4, _knife: bool, _pistol: bool) -> Mat4 {
        char_world * self.weapon_char_mat
    }

    pub fn reset_dismemberment(&mut self) {
        self.severed_bones = [false; BONE_COUNT];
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
    }

    pub fn bone_world_pos(&self, char_world: Mat4, bone: usize) -> Vec3 {
        (char_world * self.global_mats[bone.min(BONE_COUNT - 1)]).w_axis.truncate()
    }

    /// World-space proxies `(hips, head, foot_l, foot_r, ground_y)` for analytical local-light & foot contact shadows.
    pub fn shadow_proxies(&self, char_world: Mat4, ground_y: f32) -> (Vec3, Vec3, Vec3, Vec3, f32) {
        let hips = (char_world * self.global_mats[BONE_HIPS]).w_axis.truncate();
        let head = (char_world * self.global_mats[BONE_HEAD]).w_axis.truncate();
        let foot_l = (char_world * self.global_mats[BONE_FOOT_L]).w_axis.truncate();
        let foot_r = (char_world * self.global_mats[BONE_FOOT_R]).w_axis.truncate();
        (hips, head, foot_l, foot_r, ground_y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rigged_character_glb_is_valid_and_1_8m_tall() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/characters/sul_rigged.glb");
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
        assert!((max_y - 1.80).abs() < 0.03, "height should be ~1.80m, got {max_y}");

        for w in reader.read_weights(0).unwrap().into_f32() {
            let sum = w[0] + w[1] + w[2] + w[3];
            assert!((sum - 1.0).abs() < 1e-3, "weights must sum to 1.0, got {sum}");
        }
    }

    #[test]
    fn silver_fox_matches_cs3_17_bone_contract() {
        let expected = [
            "Hips", "Spine", "Chest", "Neck", "Head",
            "UpperArmL", "ForeArmL", "HandL", "UpperArmR", "ForeArmR", "HandR",
            "ThighL", "ShinL", "ThighR", "ShinR", "FootL", "FootR",
        ];
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/characters/silver_fox/silver_fox.glb");
        let (doc, buffers, imgs) = gltf::import(&path).expect("load silver_fox.glb");
        assert_eq!(doc.skins().count(), 1, "silver_fox: one skin");
        let skin = doc.skins().next().unwrap();
        let joints: Vec<&str> = skin.joints().map(|j| j.name().unwrap_or("")).collect();
        assert_eq!(joints, expected, "silver_fox: canonical joint order");
        for joint in skin.joints() {
            let (_, rot, scale) = joint.transform().decomposed();
            assert!(
                rot.x.abs() < 1e-6 && rot.y.abs() < 1e-6 && rot.z.abs() < 1e-6
                    && (rot.w.abs() - 1.0).abs() < 1e-6,
                "{}: rest rotation must be identity",
                joint.name().unwrap_or("")
            );
            assert!((scale - Vec3::ONE).length() < 1e-6, "{}: unit rest scale", joint.name().unwrap_or(""));
        }
        assert_eq!(doc.meshes().count(), 1, "silver_fox: one mesh");
        let mesh = doc.meshes().next().unwrap();
        assert_eq!(mesh.primitives().count(), 1, "silver_fox: one primitive / draw call");
        assert_eq!(doc.materials().count(), 1, "silver_fox: one material");
        assert_eq!(imgs.len(), 2, "silver_fox: palette albedo + metal/rough images");
        assert!(
            doc.nodes().any(|n| n.mesh().is_some() && n.skin().is_some()),
            "silver_fox: skinned mesh node"
        );

        let prim = mesh.primitives().next().unwrap();
        let reader = prim.reader(|b| Some(&buffers[b.index()]));
        let mut min_y = f32::MAX;
        let mut max_y = f32::MIN;
        for p in reader.read_positions().unwrap() {
            min_y = min_y.min(p[1]);
            max_y = max_y.max(p[1]);
        }
        assert!(min_y.abs() < 0.01, "silver_fox: feet at y=0, got {min_y}");
        assert!((max_y - 1.80).abs() < 0.01, "silver_fox: 1.80m tall, got {max_y}");
        for w in reader.read_weights(0).unwrap().into_f32() {
            let sum = w[0] + w[1] + w[2] + w[3];
            assert!((sum - 1.0).abs() < 1e-3, "silver_fox: weights sum to 1, got {sum}");
        }
        for j in reader.read_joints(0).unwrap().into_u16() {
            assert!(j.iter().all(|&b| (b as usize) < BONE_COUNT), "silver_fox: joint index in range");
        }
    }

    #[test]
    fn converted_cc0_characters_match_cs3_17_bone_contract() {
        let expected = [
            "Hips", "Spine", "Chest", "Neck", "Head",
            "UpperArmL", "ForeArmL", "HandL", "UpperArmR", "ForeArmR", "HandR",
            "ThighL", "ShinL", "ThighR", "ShinR", "FootL", "FootR",
        ];
        for name in ["swat", "scifi", "punk"] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../assets/characters/{name}_rigged.glb"));
            let (doc, buffers, imgs) = gltf::import(&path)
                .unwrap_or_else(|e| panic!("load {name}_rigged.glb: {e}"));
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
            assert!((max_y - 1.80).abs() < 0.02, "{name}: 1.80m tall, got {max_y}");
            for w in reader.read_weights(0).unwrap().into_f32() {
                let sum = w[0] + w[1] + w[2] + w[3];
                assert!((sum - 1.0).abs() < 1e-3, "{name}: weights sum to 1, got {sum}");
            }
            for j in reader.read_joints(0).unwrap().into_u16() {
                assert!(j.iter().all(|&b| (b as usize) < BONE_COUNT), "{name}: joint index in range");
            }
        }
    }
}
