use glam::{Mat4, Vec3};
use engine_core::MaterialKind;
use engine_physics::{ColliderHandle, ColliderTag, DestructionSystem, HybridPhysicsWorld, cast_ray_world};
use engine_physics::world::ColliderKind;
use engine_render::{DrawCmd, Renderer};
use crate::character_rig::{
    BONE_CHEST, BONE_FOOT_L, BONE_FOOT_R, BONE_FORE_ARM_L, BONE_FORE_ARM_R, BONE_HEAD, BONE_HIPS,
    BONE_SHIN_L, BONE_SHIN_R, BONE_SPINE, BONE_THIGH_L, BONE_THIGH_R, BONE_UPPER_ARM_L,
    BONE_UPPER_ARM_R, CharacterAnimState, RiggedCharacter,
};
use crate::map_de_snow::MapAssets;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Team {
    Ct,
    T,
}

pub struct Bot {
    pub id: u32,
    pub name: String,
    pub team: Team,
    pub pos: Vec3,
    pub yaw: f32,
    pub hp: f32,
    pub armor: f32,
    pub has_helmet: bool,
    pub alive: bool,
    pub flinch_timer: f32,
    pub fire_cooldown: f32,
    pub waypoint_idx: usize,
    pub body_col: ColliderHandle,
    pub head_col: ColliderHandle,
    pub vel: Vec3,
    pub aim_blend: f32,
    pub recoil_kick: f32,
    pub rig: Option<RiggedCharacter>,
    prev_pos: Vec3,
    prev_body_yaw: f32,
    body_yaw_vel: f32,
    blocked_timer: f32,
}

impl Bot {
    pub fn spawn(
        world: &mut HybridPhysicsWorld,
        id: u32,
        name: String,
        team: Team,
        pos: Vec3,
        waypoint_idx: usize,
    ) -> Self {
        let body_col = world.add_static_box(
            pos + Vec3::Y * 0.72,
            Vec3::new(0.28, 0.62, 0.24),
            ColliderTag {
                kind: ColliderKind::BotBody,
                id,
                material: MaterialKind::Flesh,
            },
        );
        let head_col = world.add_static_box(
            pos + Vec3::Y * 1.56,
            Vec3::splat(0.18),
            ColliderTag {
                kind: ColliderKind::BotHead,
                id,
                material: MaterialKind::Flesh,
            },
        );
        Self {
            id,
            name,
            team,
            pos,
            yaw: 0.0,
            hp: 100.0,
            armor: 80.0,
            has_helmet: true,
            alive: true,
            flinch_timer: 0.0,
            fire_cooldown: 0.8 + (id as f32 * 0.35),
            waypoint_idx,
            body_col,
            head_col,
            vel: Vec3::ZERO,
            aim_blend: 0.0,
            recoil_kick: 0.0,
            rig: None,
            prev_pos: pos,
            prev_body_yaw: std::f32::consts::PI,
            body_yaw_vel: 0.0,
            blocked_timer: 0.0,
        }
    }

    pub fn set_rig(&mut self, rig: RiggedCharacter) {
        self.rig = Some(rig);
    }

    pub fn respawn(&mut self, world: &mut HybridPhysicsWorld, spawn_pos: Vec3) {
        self.pos = spawn_pos;
        self.hp = 100.0;
        self.armor = 80.0;
        self.has_helmet = true;
        self.alive = true;
        self.flinch_timer = 0.0;
        if let Some(rig) = &mut self.rig {
            rig.reset_dismemberment();
        }
        self.sync_colliders(world);
    }

    pub fn has_lost_leg(&self) -> bool {
        self.rig.as_ref().is_some_and(|r| {
            r.severed_bones[BONE_THIGH_L]
                || r.severed_bones[BONE_SHIN_L]
                || r.severed_bones[BONE_THIGH_R]
                || r.severed_bones[BONE_SHIN_R]
        })
    }

    /// Dismembers a hit limb on non-lethal hits, or completely shatters the robot into 10s-fading debris on death.
    pub fn apply_hit_dismemberment(
        &mut self,
        world: &mut HybridPhysicsWorld,
        destruction: &mut DestructionSystem,
        hit_pos: Vec3,
        shot_dir: Vec3,
        headshot: bool,
        killed: bool,
    ) {
        let Some(rig) = &mut self.rig else { return };
        let body_yaw = self.yaw + std::f32::consts::PI;
        let char_world = Mat4::from_translation(self.pos) * Mat4::from_rotation_y(body_yaw);
        let mat_id = rig.material_id;
        let tint = Vec3::new(0.88, 0.90, 0.94);
        let impact_dir = shot_dir.normalize_or_zero();

        if killed {
            let parts = [
                (BONE_HEAD, Vec3::splat(0.11)),
                (BONE_CHEST, Vec3::new(0.18, 0.16, 0.13)),
                (BONE_SPINE, Vec3::new(0.15, 0.13, 0.12)),
                (BONE_HIPS, Vec3::new(0.16, 0.12, 0.13)),
                (BONE_UPPER_ARM_L, Vec3::new(0.07, 0.12, 0.07)),
                (BONE_FORE_ARM_L, Vec3::new(0.06, 0.11, 0.06)),
                (BONE_UPPER_ARM_R, Vec3::new(0.07, 0.12, 0.07)),
                (BONE_FORE_ARM_R, Vec3::new(0.06, 0.11, 0.06)),
                (BONE_THIGH_L, Vec3::new(0.08, 0.15, 0.08)),
                (BONE_SHIN_L, Vec3::new(0.06, 0.15, 0.06)),
                (BONE_FOOT_L, Vec3::new(0.06, 0.05, 0.10)),
                (BONE_THIGH_R, Vec3::new(0.08, 0.15, 0.08)),
                (BONE_SHIN_R, Vec3::new(0.06, 0.15, 0.06)),
                (BONE_FOOT_R, Vec3::new(0.06, 0.05, 0.10)),
            ];
            let center = self.pos + Vec3::Y * 0.95;
            for (idx, (bone, half)) in parts.iter().enumerate() {
                if rig.severed_bones[*bone] {
                    continue;
                }
                let p = rig.bone_world_pos(char_world, *bone);
                let out = (p - center).normalize_or_zero();
                let jitter = Vec3::new(
                    ((idx as f32 * 1.73).sin()) * 1.6,
                    1.8 + ((idx as f32 * 2.41).cos().abs()) * 2.8,
                    ((idx as f32 * 3.17).cos()) * 1.6,
                );
                let vel = impact_dir * 4.5 + out * 3.4 + jitter;
                destruction.spawn_robot_debris(world, p, *half, vel, mat_id, tint, 10.0);
                // Extra smaller armor/chassis fragments for torso & head
                if matches!(*bone, BONE_CHEST | BONE_HIPS | BONE_HEAD) {
                    let vel2 = impact_dir * 5.8 - out * 2.2 + Vec3::new(-jitter.z, jitter.y + 1.2, jitter.x);
                    destruction.spawn_robot_debris(world, p + Vec3::Y * 0.05, *half * 0.65, vel2, mat_id, tint * 0.85, 10.0);
                }
            }
            for (bone, _) in parts {
                rig.sever_bone(bone);
            }
        } else {
            let candidates = [
                BONE_FORE_ARM_L,
                BONE_FORE_ARM_R,
                BONE_SHIN_L,
                BONE_SHIN_R,
                BONE_UPPER_ARM_L,
                BONE_UPPER_ARM_R,
                BONE_THIGH_L,
                BONE_THIGH_R,
            ];
            let chosen = if headshot && !rig.severed_bones[BONE_HEAD] {
                Some(BONE_HEAD)
            } else {
                candidates
                    .iter()
                    .copied()
                    .filter(|b| !rig.severed_bones[*b])
                    .min_by(|a, b| {
                        let da = rig.bone_world_pos(char_world, *a).distance_squared(hit_pos);
                        let db = rig.bone_world_pos(char_world, *b).distance_squared(hit_pos);
                        da.total_cmp(&db)
                    })
            };
            if let Some(bone) = chosen {
                let p = rig.bone_world_pos(char_world, bone);
                rig.sever_bone(bone);
                let half = if bone == BONE_HEAD {
                    Vec3::splat(0.11)
                } else {
                    Vec3::new(0.07, 0.14, 0.07)
                };
                for k in 0..3 {
                    let s = (k as f32 - 1.0) * 1.4;
                    let vel = impact_dir * (4.2 + k as f32 * 1.1) + Vec3::new(s, 2.4 + k as f32 * 0.6, -s * 0.8);
                    destruction.spawn_robot_debris(
                        world,
                        p + Vec3::Y * (k as f32 * 0.04),
                        half * (1.0 - k as f32 * 0.2),
                        vel,
                        mat_id,
                        tint,
                        10.0,
                    );
                }
            }
        }
    }

    pub fn sync_colliders(&self, world: &mut HybridPhysicsWorld) {
        let off = if self.alive { Vec3::ZERO } else { Vec3::new(0.0, -50.0, 0.0) };
        world.set_collider_position(self.body_col, self.pos + Vec3::Y * 0.72 + off);
        world.set_collider_position(self.head_col, self.pos + Vec3::Y * 1.56 + off);
    }

    /// Updates bot patrol, LOS check, and returns optional fired shot (origin, dir).
    pub fn update(
        &mut self,
        world: &mut HybridPhysicsWorld,
        waypoints: &[Vec3],
        target_pos: Vec3,
        target_vel: Vec3,
        target_alive: bool,
        dt: f32,
    ) -> Option<(Vec3, Vec3)> {
        if !self.alive {
            return None;
        }
        self.flinch_timer = (self.flinch_timer - dt).max(0.0);
        self.fire_cooldown = (self.fire_cooldown - dt).max(0.0);
        self.recoil_kick = (self.recoil_kick - dt * 6.5).max(0.0);

        let eye = self.pos + Vec3::Y * 1.54;
        let to_target = (target_pos + Vec3::Y * 1.35) - eye;
        let dist = to_target.length();
        let can_see = target_alive
            && self.team == Team::T
            && dist < 38.0
            && cast_ray_world(world, eye, to_target.normalize_or_zero(), (dist - 0.5).max(0.1)).is_none();

        let target_aim = if can_see { 1.0 } else { 0.0 };
        self.aim_blend += (target_aim - self.aim_blend) * (dt * 8.0).min(1.0);

        let mut shot_out = None;
        if can_see {
            let dir = to_target.normalize_or_zero();
            let target_yaw = (-dir.x).atan2(-dir.z);
            let dy = (target_yaw - self.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
            self.yaw += dy * (dt * 12.0).min(1.0);
            self.blocked_timer = 0.0;
            // Strafe slightly during firefights
            let right = Vec3::new(self.yaw.cos(), 0.0, -self.yaw.sin());
            let strafe = ((self.id as f32 + self.fire_cooldown * 3.0).sin()) * 1.8 * dt;
            let cand = self.pos + right * strafe;
            if cast_ray_world(world, self.pos + Vec3::Y * 0.8, right * strafe.signum(), 0.8).is_none() {
                self.pos = cand;
            }
            self.sync_colliders(world);

            if self.fire_cooldown <= 0.0 {
                self.fire_cooldown = 0.38 + (self.id as f32 * 0.09);
                self.recoil_kick = 1.0;
                // Lead target slightly for physical bullet travel time
                let travel_t = dist / 85.0;
                let aim_pt = target_pos + Vec3::Y * 1.25 + target_vel * travel_t * 0.65;
                let aim_dir = (aim_pt - eye).normalize_or_zero();
                shot_out = Some((eye + aim_dir * 0.55, aim_dir));
            }
        } else if !waypoints.is_empty() {
            let wp = waypoints[self.waypoint_idx % waypoints.len()];
            let delta = Vec3::new(wp.x - self.pos.x, 0.0, wp.z - self.pos.z);
            if delta.length() < 1.2 {
                self.waypoint_idx = (self.waypoint_idx + 1) % waypoints.len();
                self.blocked_timer = 0.0;
            } else {
                let dir = delta.normalize();
                let mut move_dir = None;
                let probe_o = self.pos + Vec3::Y * 0.9;
                if cast_ray_world(world, probe_o, dir, 0.95).is_none() {
                    move_dir = Some(dir);
                } else {
                    for ang in [0.65f32, -0.65, 1.35, -1.35] {
                        let c = ang.cos();
                        let s = ang.sin();
                        let alt = Vec3::new(dir.x * c - dir.z * s, 0.0, dir.x * s + dir.z * c);
                        if cast_ray_world(world, probe_o, alt, 0.95).is_none() {
                            move_dir = Some(alt);
                            break;
                        }
                    }
                }
                if let Some(md) = move_dir {
                    self.blocked_timer = 0.0;
                    let target_yaw = (-md.x).atan2(-md.z);
                    let dy = (target_yaw - self.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
                    self.yaw += dy * (dt * 9.0).min(1.0);
                    let speed = if self.has_lost_leg() { 1.35 } else { 3.2 };
                    self.pos += md * (speed * dt);
                } else {
                    self.blocked_timer += dt;
                    if self.blocked_timer > 0.35 {
                        self.blocked_timer = 0.0;
                        self.waypoint_idx = (self.waypoint_idx + 1) % waypoints.len();
                    }
                }
                self.sync_colliders(world);
            }
        }
        if dt > 1e-4 {
            let inst_vel = (self.pos - self.prev_pos) / dt;
            self.vel = self.vel.lerp(inst_vel, (dt * 12.0).min(1.0));
            let body_yaw = self.yaw + std::f32::consts::PI;
            let dyaw = (body_yaw - self.prev_body_yaw + std::f32::consts::PI)
                .rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI;
            self.body_yaw_vel = dyaw / dt;
            self.prev_body_yaw = body_yaw;
        }
        self.prev_pos = self.pos;
        shot_out
    }

    pub fn step_animation(&mut self, renderer: &Renderer, time: f32, dt: f32) {
        if !self.alive {
            return;
        }
        let Some(rig) = &mut self.rig else { return };
        let body_yaw = self.yaw + std::f32::consts::PI;
        let anim = CharacterAnimState {
            dt,
            time,
            world_vel: self.vel,
            body_yaw,
            body_yaw_vel: self.body_yaw_vel,
            grounded: true,
            crouch_t: 0.0,
            pre_jump_t: 0.0,
            vel_y: 0.0,
            aim_blend: self.aim_blend,
            aim_pitch: if self.flinch_timer > 0.0 { -0.20 * (self.flinch_timer / 0.18) } else { 0.0 },
            aim_yaw_delta: 0.0,
            recoil_kick: self.recoil_kick,
            holding_knife: false,
            holding_pistol: false,
            holding_grenade: false,
        };
        rig.update_and_skin(renderer, &anim);
    }

    pub fn append_draws(&self, assets: &MapAssets, bullet_time: f32, out: &mut Vec<DrawCmd>) {
        if !self.alive {
            return;
        }
        let target_snow = if bullet_time > 0.01 { -2.0 } else { 0.0 };
        if let Some(rig) = &self.rig {
            let body_yaw = self.yaw + std::f32::consts::PI;
            let char_world = Mat4::from_translation(self.pos) * Mat4::from_rotation_y(body_yaw);
            out.push(DrawCmd {
                mesh_id: rig.mesh_id,
                material_id: rig.material_id,
                model: char_world,
                tint: Vec3::ONE,
                snow_weight: target_snow,
                cast_shadow: true,
            });
            let w_mat = rig.weapon_hand_matrix(char_world, false, false);
            out.push(DrawCmd {
                mesh_id: assets.ak47_mesh,
                material_id: assets.mat_ak47,
                model: w_mat,
                tint: Vec3::ONE,
                snow_weight: target_snow,
                cast_shadow: true,
            });
            return;
        }
        let mat = match self.team {
            Team::T => assets.mat_bot_t,
            Team::Ct => assets.mat_bot_ct,
        };
        let flinch = if self.flinch_timer > 0.0 {
            Mat4::from_rotation_x(-0.22 * (self.flinch_timer / 0.18))
        } else {
            Mat4::IDENTITY
        };
        let rot = Mat4::from_rotation_y(self.yaw) * flinch;
        // Torso
        out.push(DrawCmd {
            mesh_id: assets.box_mesh,
            material_id: mat,
            model: Mat4::from_translation(self.pos + Vec3::Y * 0.72) * rot * Mat4::from_scale(Vec3::new(0.56, 1.24, 0.42)),
            tint: Vec3::ONE,
            snow_weight: 0.15,
            cast_shadow: true,
        });
        // Head (distinct helmet color)
        out.push(DrawCmd {
            mesh_id: assets.sphere_mesh,
            material_id: assets.mat_gun_dark,
            model: Mat4::from_translation(self.pos + Vec3::Y * 1.56) * rot * Mat4::from_scale(Vec3::splat(0.36)),
            tint: if self.team == Team::T { Vec3::new(1.1, 0.85, 0.75) } else { Vec3::new(0.75, 0.95, 1.15) },
            snow_weight: 0.1,
            cast_shadow: true,
        });
        // Held Rifle
        let gun_pos = self.pos + Vec3::Y * 1.15 + rot.transform_vector3(Vec3::new(0.28, 0.0, -0.35));
        out.push(DrawCmd {
            mesh_id: assets.ak47_mesh,
            material_id: assets.mat_ak47,
            model: Mat4::from_translation(gun_pos) * rot * Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2),
            tint: Vec3::ONE,
            snow_weight: 0.0,
            cast_shadow: true,
        });
    }
}
