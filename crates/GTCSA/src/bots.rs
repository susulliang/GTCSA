use crate::character_rig::{
    BONE_CHEST, BONE_FOOT_L, BONE_FOOT_R, BONE_FORE_ARM_L, BONE_FORE_ARM_R, BONE_HEAD, BONE_HIPS,
    BONE_SHIN_L, BONE_SHIN_R, BONE_SPINE, BONE_THIGH_L, BONE_THIGH_R, BONE_UPPER_ARM_L,
    BONE_UPPER_ARM_R, CharacterAnimState, RiggedCharacter,
};
use crate::map_de_snow::MapAssets;
use crate::weapons::WeaponKind;
use engine_core::MaterialKind;
use engine_physics::world::ColliderKind;
use engine_physics::{
    ColliderHandle, ColliderTag, DestructionSystem, HybridPhysicsWorld, cast_ray_world,
};
use engine_render::{DrawCmd, Renderer};
use glam::{Mat4, Vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Team {
    Ct,
    T,
}

/// Tactical archetype used by HUNT high-value targets and future PvE modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BotProfile {
    Assault,
    Runner,
    Juggernaut,
    Sniper,
}

impl BotProfile {
    pub const fn default_weapon(self) -> WeaponKind {
        match self {
            Self::Assault | Self::Juggernaut => WeaponKind::Ak47,
            Self::Runner => WeaponKind::Mp9,
            Self::Sniper => WeaponKind::Awp,
        }
    }

    pub const fn detect_range(self) -> f32 {
        match self {
            Self::Assault => 38.0,
            Self::Runner => 34.0,
            Self::Juggernaut => 32.0,
            Self::Sniper => 90.0,
        }
    }

    pub const fn preferred_range(self) -> f32 {
        match self {
            Self::Assault => 0.0,
            Self::Runner => 20.0,
            Self::Juggernaut => 10.0,
            Self::Sniper => 48.0,
        }
    }

    pub const fn move_speed(self) -> f32 {
        match self {
            Self::Assault => 3.2,
            Self::Runner => 4.85,
            Self::Juggernaut => 1.85,
            Self::Sniper => 2.4,
        }
    }

    pub const fn fire_interval(self) -> f32 {
        match self {
            Self::Assault => 0.38,
            Self::Runner => 0.62,
            Self::Juggernaut => 0.55,
            Self::Sniper => 2.4,
        }
    }

    pub const fn strafe_scale(self) -> f32 {
        match self {
            Self::Assault => 1.0,
            Self::Runner => 0.55,
            Self::Juggernaut => 0.7,
            Self::Sniper => 0.4,
        }
    }
}

pub struct Bot {
    pub id: u32,
    pub name: String,
    pub team: Team,
    pub profile: BotProfile,
    pub weapon: WeaponKind,
    pub pos: Vec3,
    pub yaw: f32,
    pub hp: f32,
    pub max_hp: f32,
    pub armor: f32,
    pub has_helmet: bool,
    pub alive: bool,
    pub body_scale: f32,
    pub tint: Vec3,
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
        Self::spawn_with_profile(
            world,
            id,
            name,
            team,
            pos,
            waypoint_idx,
            BotProfile::Assault,
        )
    }

    pub fn spawn_with_profile(
        world: &mut HybridPhysicsWorld,
        id: u32,
        name: String,
        team: Team,
        pos: Vec3,
        waypoint_idx: usize,
        profile: BotProfile,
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
            profile,
            weapon: profile.default_weapon(),
            pos,
            yaw: 0.0,
            hp: 100.0,
            max_hp: 100.0,
            armor: 80.0,
            has_helmet: true,
            alive: true,
            body_scale: 1.0,
            tint: Vec3::ONE,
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
        self.max_hp = 100.0;
        self.armor = 80.0;
        self.has_helmet = true;
        self.alive = true;
        self.profile = BotProfile::Assault;
        self.weapon = BotProfile::Assault.default_weapon();
        self.body_scale = 1.0;
        self.tint = Vec3::ONE;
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
                    let vel2 = impact_dir * 5.8 - out * 2.2
                        + Vec3::new(-jitter.z, jitter.y + 1.2, jitter.x);
                    destruction.spawn_robot_debris(
                        world,
                        p + Vec3::Y * 0.05,
                        *half * 0.65,
                        vel2,
                        mat_id,
                        tint * 0.85,
                        10.0,
                    );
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
                    let vel = impact_dir * (4.2 + k as f32 * 1.1)
                        + Vec3::new(s, 2.4 + k as f32 * 0.6, -s * 0.8);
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
        let off = if self.alive {
            Vec3::ZERO
        } else {
            Vec3::new(0.0, -50.0, 0.0)
        };
        world.set_collider_position(self.body_col, self.pos + Vec3::Y * 0.72 + off);
        world.set_collider_position(self.head_col, self.pos + Vec3::Y * 1.56 + off);
    }

    /// Updates bot patrol/combat and returns the optional fired shot (origin, dir).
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

        let profile = self.profile;
        let eye = self.pos + Vec3::Y * 1.54;
        let to_target = (target_pos + Vec3::Y * 1.35) - eye;
        let dist = to_target.length();
        let can_see = target_alive
            && self.team == Team::T
            && dist < profile.detect_range()
            && cast_ray_world(
                world,
                eye,
                to_target.normalize_or_zero(),
                (dist - 0.5).max(0.1),
            )
            .is_none();

        let target_aim = if can_see { 1.0 } else { 0.0 };
        self.aim_blend += (target_aim - self.aim_blend) * (dt * 8.0).min(1.0);

        let flat_to_target = Vec3::new(to_target.x, 0.0, to_target.z).normalize_or_zero();
        let mut shot_out = None;
        if can_see {
            let dir = to_target.normalize_or_zero();
            let target_yaw = (-dir.x).atan2(-dir.z);
            let dy = (target_yaw - self.yaw + std::f32::consts::PI)
                .rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI;
            self.yaw += dy * (dt * 12.0).min(1.0);
            self.blocked_timer = 0.0;

            let right = Vec3::new(self.yaw.cos(), 0.0, -self.yaw.sin());
            let strafe_sign = ((self.id as f32 + self.fire_cooldown * 3.0).sin()).signum();
            let desired = match profile {
                BotProfile::Assault => right * strafe_sign,
                BotProfile::Runner => -flat_to_target,
                BotProfile::Juggernaut => {
                    if dist > profile.preferred_range() {
                        flat_to_target
                    } else {
                        right * strafe_sign
                    }
                }
                BotProfile::Sniper => {
                    if dist < profile.preferred_range() {
                        -flat_to_target
                    } else if dist > profile.preferred_range() + 18.0 {
                        flat_to_target
                    } else {
                        right * strafe_sign
                    }
                }
            };
            let step = match profile {
                BotProfile::Assault => 1.8 * profile.strafe_scale() * dt,
                _ => profile.move_speed() * dt,
            };
            if desired.length_squared() > 0.01 {
                self.try_step(world, desired, step);
            }
            self.sync_colliders(world);

            if self.fire_cooldown <= 0.0 {
                self.fire_cooldown = profile.fire_interval() + (self.id as f32 * 0.05);
                self.recoil_kick = 1.0;
                // Lead target slightly for physical bullet travel time
                let travel_t = dist / self.weapon.spec().muzzle_speed.max(1.0);
                let aim_pt = target_pos + Vec3::Y * 1.25 + target_vel * travel_t * 0.65;
                let aim_dir = (aim_pt - eye).normalize_or_zero();
                shot_out = Some((eye + aim_dir * 0.55, aim_dir));
            }
        } else if target_alive
            && profile == BotProfile::Runner
            && dist < profile.preferred_range() + 8.0
            && flat_to_target.length_squared() > 0.01
        {
            // Keep running away even when line of sight breaks at close range.
            let flee = -flat_to_target;
            let target_yaw = (-flee.x).atan2(-flee.z);
            let dy = (target_yaw - self.yaw + std::f32::consts::PI)
                .rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI;
            self.yaw += dy * (dt * 10.0).min(1.0);
            let speed = if self.has_lost_leg() {
                1.6
            } else {
                profile.move_speed()
            };
            self.try_step(world, flee, speed * dt);
            self.sync_colliders(world);
        } else if !waypoints.is_empty() {
            let wp = waypoints[self.waypoint_idx % waypoints.len()];
            let delta = Vec3::new(wp.x - self.pos.x, 0.0, wp.z - self.pos.z);
            if delta.length() < 1.2 {
                self.waypoint_idx = (self.waypoint_idx + 1) % waypoints.len();
                self.blocked_timer = 0.0;
            } else {
                let speed = if self.has_lost_leg() {
                    1.35
                } else {
                    profile.move_speed()
                };
                if let Some(move_dir) = self.try_step(world, delta.normalize(), speed * dt) {
                    self.blocked_timer = 0.0;
                    let target_yaw = (-move_dir.x).atan2(-move_dir.z);
                    let dy = (target_yaw - self.yaw + std::f32::consts::PI)
                        .rem_euclid(std::f32::consts::TAU)
                        - std::f32::consts::PI;
                    self.yaw += dy * (dt * 9.0).min(1.0);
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

    fn try_step(&mut self, world: &mut HybridPhysicsWorld, dir: Vec3, dist: f32) -> Option<Vec3> {
        if dist <= 1e-5 || dir.length_squared() < 1e-6 {
            return None;
        }
        let dir = dir.normalize();
        let probe_o = self.pos + Vec3::Y * 0.9;
        let probe = (dist + 0.35).max(0.95);
        let clear = |d: Vec3| cast_ray_world(world, probe_o, d, probe).is_none();
        if clear(dir) {
            self.pos += dir * dist;
            return Some(dir);
        }
        for ang in [0.65f32, -0.65, 1.35, -1.35] {
            let c = ang.cos();
            let s = ang.sin();
            let alt = Vec3::new(dir.x * c - dir.z * s, 0.0, dir.x * s + dir.z * c);
            if clear(alt) {
                self.pos += alt * dist;
                return Some(alt);
            }
        }
        None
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
            aim_pitch: if self.flinch_timer > 0.0 {
                -0.20 * (self.flinch_timer / 0.18)
            } else {
                0.0
            },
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
        let (w_mesh, w_material) = bot_weapon_assets(assets, self.weapon);
        let scale = self.body_scale.max(0.1);
        if let Some(rig) = &self.rig {
            let body_yaw = self.yaw + std::f32::consts::PI;
            let char_world = Mat4::from_translation(self.pos)
                * Mat4::from_rotation_y(body_yaw)
                * Mat4::from_scale(Vec3::splat(scale));
            out.push(DrawCmd {
                mesh_id: rig.mesh_id,
                material_id: rig.material_id,
                model: char_world,
                tint: self.tint,
                snow_weight: target_snow,
                cast_shadow: true,
            });
            let w_model = rig.weapon_hand_matrix(char_world, false, false);
            out.push(DrawCmd {
                mesh_id: w_mesh,
                material_id: w_material,
                model: w_model,
                tint: self.tint,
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
            model: Mat4::from_translation(self.pos + Vec3::Y * 0.72 * scale)
                * rot
                * Mat4::from_scale(Vec3::new(0.56, 1.24, 0.42) * scale),
            tint: self.tint,
            snow_weight: 0.15,
            cast_shadow: true,
        });
        // Head (distinct helmet color)
        out.push(DrawCmd {
            mesh_id: assets.sphere_mesh,
            material_id: assets.mat_gun_dark,
            model: Mat4::from_translation(self.pos + Vec3::Y * 1.56 * scale)
                * rot
                * Mat4::from_scale(Vec3::splat(0.36 * scale)),
            tint: if self.team == Team::T {
                Vec3::new(1.1, 0.85, 0.75)
            } else {
                Vec3::new(0.75, 0.95, 1.15)
            } * self.tint,
            snow_weight: 0.1,
            cast_shadow: true,
        });
        // Held weapon
        let gun_pos = self.pos
            + Vec3::Y * 1.15 * scale
            + rot.transform_vector3(Vec3::new(0.28, 0.0, -0.35) * scale);
        out.push(DrawCmd {
            mesh_id: w_mesh,
            material_id: w_material,
            model: Mat4::from_translation(gun_pos)
                * rot
                * Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2),
            tint: self.tint,
            snow_weight: 0.0,
            cast_shadow: true,
        });
    }
}

fn bot_weapon_assets(assets: &MapAssets, weapon: WeaponKind) -> (usize, usize) {
    match weapon {
        WeaponKind::M4A4 => (assets.m4a1_mesh, assets.mat_m4a1),
        WeaponKind::Awp => (assets.sniper_mesh, assets.mat_sniper),
        WeaponKind::Mp9 => (assets.smg_mesh, assets.mat_smg),
        WeaponKind::Shotgun => (assets.shotgun_mesh, assets.mat_shotgun),
        WeaponKind::Deagle => (assets.pistol_mesh, assets.mat_pistol),
        _ => (assets.ak47_mesh, assets.mat_ak47),
    }
}
