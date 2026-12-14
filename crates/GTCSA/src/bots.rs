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
    /// Cyber-SWAT boss: helmeted laser sight, flashbang pushes, accurate bursts.
    CyberSwat,
    /// Triad Enforcer boss: heavy suppression and sustained fire.
    TriadEnforcer,
}

/// Squad job assigned by the spawner. Flankers swing wide, suppressors hold
/// lanes, leaders keep pressure and call out contacts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SquadRole {
    Leader,
    Flanker,
    Suppressor,
}

/// Perception state machine. Bots now need a sight or sound stimulus before
/// they can shoot, instead of magically tracking the player through walls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertState {
    Patrol,
    Suspicious,
    Combat,
    Searching,
}

impl BotProfile {
    pub const fn default_weapon(self) -> WeaponKind {
        match self {
            Self::Assault | Self::Juggernaut | Self::CyberSwat => WeaponKind::Ak47,
            Self::Runner => WeaponKind::Mp9,
            Self::Sniper => WeaponKind::Awp,
            Self::TriadEnforcer => WeaponKind::M4A4,
        }
    }

    pub const fn detect_range(self) -> f32 {
        match self {
            Self::Assault => 38.0,
            Self::Runner => 34.0,
            Self::Juggernaut => 32.0,
            Self::Sniper => 90.0,
            Self::CyberSwat => 52.0,
            Self::TriadEnforcer => 44.0,
        }
    }

    pub const fn preferred_range(self) -> f32 {
        match self {
            Self::Assault => 0.0,
            Self::Runner => 20.0,
            Self::Juggernaut => 10.0,
            Self::Sniper => 48.0,
            Self::CyberSwat => 14.0,
            Self::TriadEnforcer => 18.0,
        }
    }

    pub const fn move_speed(self) -> f32 {
        match self {
            Self::Assault => 3.2,
            Self::Runner => 4.85,
            Self::Juggernaut => 1.85,
            Self::Sniper => 2.4,
            Self::CyberSwat => 3.0,
            Self::TriadEnforcer => 2.7,
        }
    }

    pub const fn fire_interval(self) -> f32 {
        match self {
            Self::Assault => 0.38,
            Self::Runner => 0.62,
            Self::Juggernaut => 0.55,
            Self::Sniper => 2.4,
            Self::CyberSwat => 0.30,
            Self::TriadEnforcer => 0.22,
        }
    }

    pub const fn strafe_scale(self) -> f32 {
        match self {
            Self::Assault => 1.0,
            Self::Runner => 0.55,
            Self::Juggernaut => 0.7,
            Self::Sniper => 0.4,
            Self::CyberSwat => 0.9,
            Self::TriadEnforcer => 0.8,
        }
    }

    pub const fn max_hp(self) -> f32 {
        match self {
            Self::Runner => 120.0,
            Self::Juggernaut => 320.0,
            Self::Sniper => 110.0,
            Self::CyberSwat => 260.0,
            Self::TriadEnforcer => 300.0,
            Self::Assault => 100.0,
        }
    }

    pub const fn armor(self) -> f32 {
        match self {
            Self::Juggernaut => 160.0,
            Self::Sniper => 40.0,
            Self::CyberSwat => 140.0,
            Self::TriadEnforcer => 120.0,
            _ => 80.0,
        }
    }

    pub const fn is_boss(self) -> bool {
        matches!(self, Self::CyberSwat | Self::TriadEnforcer)
    }

    /// Damage multiplier applied to the bot's physical bullets.
    pub const fn damage_scale(self) -> f32 {
        match self {
            Self::CyberSwat => 1.15,
            Self::TriadEnforcer => 1.05,
            _ => 1.0,
        }
    }
}

/// 110-degree vision cone plus a 3 m "feel" radius, gated on line of sight.
pub fn visual_detect(eye: Vec3, yaw: f32, target: Vec3, detect_range: f32, has_los: bool) -> bool {
    if !has_los {
        return false;
    }
    let to = target - eye;
    let dist = to.length();
    if dist > detect_range {
        return false;
    }
    if dist < 3.0 {
        return true;
    }
    let forward = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
    let flat = Vec3::new(to.x, 0.0, to.z).normalize_or_zero();
    forward.dot(flat) > 0.57 // ~55 degrees half-angle
}

/// Hearing check for gunshots, footsteps and explosions.
pub fn noise_reaches(listener: Vec3, noise_pos: Vec3, radius: f32) -> bool {
    radius > 0.0 && listener.distance(noise_pos) <= radius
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
    pub role: SquadRole,
    pub alert: AlertState,
    pub last_seen: Option<Vec3>,
    pub heard_pos: Option<Vec3>,
    pub investigate_timer: f32,
    pub report_pending: Option<String>,
    pub report_timer: f32,
    pub flash_pending: bool,
    pub flash_cooldown: f32,
    pub suppression_timer: f32,
    pub laser_on: bool,
    pub suppressed: bool,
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
            role: SquadRole::Leader,
            alert: AlertState::Patrol,
            last_seen: None,
            heard_pos: None,
            investigate_timer: 0.0,
            report_pending: None,
            report_timer: 0.0,
            flash_pending: false,
            flash_cooldown: 0.0,
            suppression_timer: 0.0,
            laser_on: false,
            suppressed: false,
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
        self.alert = AlertState::Patrol;
        self.last_seen = None;
        self.heard_pos = None;
        self.investigate_timer = 0.0;
        self.report_pending = None;
        self.report_timer = 0.0;
        self.flash_pending = false;
        self.flash_cooldown = 0.0;
        self.suppression_timer = 0.0;
        self.laser_on = false;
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

    /// Updates perception, squad tactics and combat. Returns the optional fired
    /// shot (origin, dir); flashes and callouts are exposed through
    /// [`Self::take_flash`] / [`Self::take_report`].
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
        self.flash_cooldown = (self.flash_cooldown - dt).max(0.0);
        self.report_timer = (self.report_timer - dt).max(0.0);
        self.recoil_kick = (self.recoil_kick - dt * 6.5).max(0.0);

        let profile = self.profile;
        let role = self.role;
        let eye = self.pos + Vec3::Y * 1.54;
        let target_chest = target_pos + Vec3::Y * 1.35;
        let to_target = target_chest - eye;
        let dist = to_target.length();
        let los = target_alive
            && cast_ray_world(
                world,
                eye,
                to_target.normalize_or_zero(),
                (dist - 0.5).max(0.1),
            )
            .is_none();
        let can_see = self.team == Team::T
            && visual_detect(eye, self.yaw, target_chest, profile.detect_range(), los);

        // Perception state machine: sight promotes to Combat, losing sight keeps
        // a short memory of the last position before falling back to Search.
        if can_see {
            if self.alert != AlertState::Combat {
                self.report_pending = Some(format!("{}: CONTACT", self.name));
                self.report_timer = 0.0;
            } else if self.report_timer <= 0.0 {
                self.report_pending = Some(format!("{}: HOLDING CONTACT", self.name));
                self.report_timer = 8.0;
            }
            self.alert = AlertState::Combat;
            self.last_seen = Some(target_pos);
            self.investigate_timer = 4.5;
        } else if self.alert == AlertState::Combat {
            self.investigate_timer = (self.investigate_timer - dt).max(0.0);
            if self.investigate_timer <= 0.0 {
                self.alert = AlertState::Searching;
                self.last_seen = None;
            }
        }
        let memory_pos = self.last_seen.or(self.heard_pos).unwrap_or(target_pos);
        let target_aim = if can_see {
            1.0
        } else if self.alert == AlertState::Combat {
            0.55
        } else {
            0.0
        };
        self.aim_blend += (target_aim - self.aim_blend) * (dt * 8.0).min(1.0);
        self.laser_on = profile.is_boss() && can_see && self.aim_blend > 0.45;

        let flat_to_target = Vec3::new(to_target.x, 0.0, to_target.z).normalize_or_zero();
        let flat_to_memory = Vec3::new(memory_pos.x - self.pos.x, 0.0, memory_pos.z - self.pos.z)
            .normalize_or_zero();
        let mut shot_out = None;

        if can_see {
            let dir = to_target.normalize_or_zero();
            let target_yaw = (-dir.x).atan2(-dir.z);
            self.turn_to_yaw(target_yaw, dt, 12.0);
            self.blocked_timer = 0.0;

            let right = Vec3::new(self.yaw.cos(), 0.0, -self.yaw.sin());
            let strafe_sign = ((self.id as f32 + self.fire_cooldown * 3.0).sin()).signum();
            let mut desired = match (role, profile) {
                (SquadRole::Flanker, _) => {
                    (right * strafe_sign + flat_to_target * 0.75).normalize_or_zero()
                }
                (SquadRole::Suppressor, _) => {
                    if dist > profile.preferred_range() + 7.0 {
                        flat_to_target
                    } else if dist < profile.preferred_range() - 4.0 {
                        -flat_to_target
                    } else {
                        right * strafe_sign * 0.35
                    }
                }
                (_, BotProfile::Assault) => right * strafe_sign,
                (_, BotProfile::Runner) => -flat_to_target,
                (_, BotProfile::Juggernaut) => {
                    if dist > profile.preferred_range() {
                        flat_to_target
                    } else {
                        right * strafe_sign
                    }
                }
                (_, BotProfile::Sniper) => {
                    if dist < profile.preferred_range() {
                        -flat_to_target
                    } else if dist > profile.preferred_range() + 18.0 {
                        flat_to_target
                    } else {
                        right * strafe_sign
                    }
                }
                (_, BotProfile::CyberSwat) => {
                    if dist > profile.preferred_range() + 4.0 {
                        flat_to_target
                    } else if dist < profile.preferred_range() - 4.0 {
                        -flat_to_target
                    } else {
                        right * strafe_sign
                    }
                }
                (_, BotProfile::TriadEnforcer) => {
                    if dist > profile.preferred_range() {
                        flat_to_target
                    } else {
                        right * strafe_sign * 0.6
                    }
                }
            };
            // Wounded bots break line of sight and look for cover.
            if self.hp < profile.max_hp() * 0.4 {
                desired = -flat_to_target;
            }
            let step = if role == SquadRole::Flanker {
                profile.move_speed() * 1.15 * dt
            } else if profile == BotProfile::Assault {
                1.8 * profile.strafe_scale() * dt
            } else {
                profile.move_speed() * dt
            };
            if desired.length_squared() > 0.01 {
                self.try_step(world, desired, step);
            }
            self.sync_colliders(world);

            // Cyber-SWAT pushes a flashbang before closing the angle.
            if profile == BotProfile::CyberSwat
                && self.flash_cooldown <= 0.0
                && (6.0..26.0).contains(&dist)
            {
                self.flash_cooldown = 14.0;
                self.flash_pending = true;
            }

            if self.fire_cooldown <= 0.0 {
                let interval = if role == SquadRole::Suppressor {
                    profile.fire_interval() * 0.72
                } else {
                    profile.fire_interval()
                };
                self.fire_cooldown = interval + (self.id as f32 * 0.05);
                self.recoil_kick = 1.0;
                let travel_t = dist / self.weapon.spec().muzzle_speed.max(1.0);
                let aim_pt = target_pos + Vec3::Y * 1.25 + target_vel * travel_t * 0.65;
                let aim_dir = (aim_pt - eye).normalize_or_zero();
                shot_out = Some((eye + aim_dir * 0.55, aim_dir));
            }
        } else if self.alert == AlertState::Combat {
            // Suppression into the last known position keeps the player pinned
            // while the flanker swings wide.
            if role == SquadRole::Flanker {
                let flank = Vec3::new(flat_to_target.z, 0.0, -flat_to_target.x);
                if flat_to_memory.length_squared() > 0.01 {
                    let target = memory_pos + flank * 6.0;
                    let delta = Vec3::new(target.x - self.pos.x, 0.0, target.z - self.pos.z);
                    self.try_step(
                        world,
                        delta.normalize_or_zero(),
                        profile.move_speed() * 1.2 * dt,
                    );
                }
            } else if flat_to_memory.length_squared() > 0.01 && dist > 4.0 {
                self.try_step(world, flat_to_memory, profile.move_speed() * dt);
            }
            self.turn_to_yaw((-flat_to_memory.x).atan2(-flat_to_memory.z), dt, 8.0);
            self.sync_colliders(world);
            if profile.is_boss() && self.fire_cooldown <= 0.0 {
                self.fire_cooldown = profile.fire_interval() * 1.4;
                self.recoil_kick = 1.0;
                let spread = Vec3::new(
                    ((self.id as f32 * 2.1) % 1.0 - 0.5) * 0.10,
                    0.02,
                    ((self.id as f32 * 3.7) % 1.0 - 0.5) * 0.10,
                );
                let aim = ((memory_pos + Vec3::Y * 1.2 - eye).normalize_or_zero() + spread)
                    .normalize_or_zero();
                shot_out = Some((eye + aim * 0.55, aim));
            }
        } else if self.alert == AlertState::Suspicious {
            if flat_to_memory.length_squared() > 0.01 {
                self.try_step(world, flat_to_memory, profile.move_speed() * 0.8 * dt);
                self.turn_to_yaw((-flat_to_memory.x).atan2(-flat_to_memory.z), dt, 7.0);
                if self.pos.distance(memory_pos) < 2.0 {
                    self.alert = AlertState::Searching;
                    self.heard_pos = None;
                }
            } else {
                self.alert = AlertState::Patrol;
            }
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
                    self.turn_to_yaw((-move_dir.x).atan2(-move_dir.z), dt, 9.0);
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

    fn turn_to_yaw(&mut self, target_yaw: f32, dt: f32, rate: f32) {
        let dy = (target_yaw - self.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
            - std::f32::consts::PI;
        self.yaw += dy * (dt * rate).min(1.0);
    }

    /// Applies a gunshot/explosion/footstep stimulus. Returns true when the
    /// stimulus changed the bot's alert state.
    pub fn hear_noise(&mut self, pos: Vec3, radius: f32) -> bool {
        if !self.alive || self.alert == AlertState::Combat {
            return false;
        }
        if !noise_reaches(self.pos, pos, radius) {
            return false;
        }
        self.heard_pos = Some(pos);
        if self.alert == AlertState::Suspicious {
            return false;
        }
        self.alert = AlertState::Suspicious;
        self.report_pending = Some(format!("{}: HEARD SOMETHING", self.name));
        true
    }

    /// A squad mate's callout promotes this bot to Combat on the reported
    /// position without granting perfect tracking.
    pub fn alert_from_report(&mut self, pos: Vec3) {
        if !self.alive || self.alert == AlertState::Combat {
            return;
        }
        self.alert = AlertState::Combat;
        self.last_seen = Some(pos);
        self.investigate_timer = 4.0;
        self.report_timer = 8.0;
    }

    pub fn take_report(&mut self) -> Option<String> {
        self.report_pending.take()
    }

    /// Consumes a queued boss flashbang throw.
    pub fn take_flash(&mut self) -> bool {
        let pending = self.flash_pending;
        self.flash_pending = false;
        pending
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
            if self.laser_on {
                append_laser_draw(assets, self, &mut *out);
            }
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

/// Thin additive beam used by Cyber-SWAT boss laser sights.
fn append_laser_draw(assets: &MapAssets, bot: &Bot, out: &mut Vec<DrawCmd>) {
    let dir = Vec3::new(-bot.yaw.sin(), 0.0, -bot.yaw.cos());
    let start = bot.pos + Vec3::Y * 1.18 + dir * 0.35;
    let len = 16.0;
    let rot = glam::Quat::from_rotation_arc(Vec3::Z, dir);
    out.push(DrawCmd {
        mesh_id: assets.box_mesh,
        material_id: assets.mat_spark_dot,
        model: Mat4::from_translation(start + dir * (len * 0.5))
            * Mat4::from_quat(rot)
            * Mat4::from_scale(Vec3::new(0.012, 0.012, len)),
        tint: Vec3::new(6.0, 0.25, 0.15),
        snow_weight: -2.0,
        cast_shadow: false,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> HybridPhysicsWorld {
        HybridPhysicsWorld::new(1.0 / 128.0)
    }

    #[test]
    fn vision_cone_requires_los_and_facing() {
        let eye = Vec3::ZERO;
        let front = Vec3::new(0.0, 0.0, -10.0);
        let behind = Vec3::new(0.0, 0.0, 10.0);
        assert!(visual_detect(eye, 0.0, front, 40.0, true));
        assert!(!visual_detect(eye, 0.0, front, 40.0, false));
        assert!(!visual_detect(eye, 0.0, behind, 40.0, true));
        assert!(!visual_detect(
            eye,
            0.0,
            Vec3::new(0.0, 0.0, -50.0),
            40.0,
            true
        ));
        // Very close targets are felt even outside the cone.
        assert!(visual_detect(
            eye,
            0.0,
            Vec3::new(0.0, 0.0, 1.5),
            40.0,
            true
        ));
    }

    #[test]
    fn hearing_uses_weapon_noise_radius() {
        assert!(noise_reaches(Vec3::ZERO, Vec3::new(0.0, 0.0, 30.0), 46.0));
        assert!(!noise_reaches(Vec3::ZERO, Vec3::new(0.0, 0.0, 30.0), 9.0));
        assert!(!noise_reaches(Vec3::ZERO, Vec3::ZERO, 0.0));
    }

    #[test]
    fn boss_profiles_are_tougher_and_armed() {
        assert!(BotProfile::CyberSwat.is_boss());
        assert!(BotProfile::TriadEnforcer.is_boss());
        assert!(!BotProfile::Assault.is_boss());
        assert!(BotProfile::CyberSwat.max_hp() > BotProfile::Assault.max_hp());
        assert!(BotProfile::TriadEnforcer.armor() > BotProfile::Assault.armor());
        assert!(BotProfile::CyberSwat.detect_range() > BotProfile::Assault.detect_range());
    }

    #[test]
    fn noise_promotes_patrol_to_suspicious_once() {
        let mut w = world();
        let mut bot = Bot::spawn(&mut w, 0, "SWAT".to_string(), Team::T, Vec3::ZERO, 0);
        assert_eq!(bot.alert, AlertState::Patrol);
        assert!(bot.hear_noise(Vec3::new(0.0, 0.0, 20.0), 40.0));
        assert_eq!(bot.alert, AlertState::Suspicious);
        assert!(bot.take_report().is_some());
        assert!(!bot.hear_noise(Vec3::new(0.0, 0.0, 20.0), 40.0));
    }

    #[test]
    fn report_promotes_allies_without_tracking() {
        let mut w = world();
        let mut bot = Bot::spawn(&mut w, 1, "TRIAD".to_string(), Team::T, Vec3::ZERO, 0);
        bot.alert_from_report(Vec3::new(4.0, 0.0, 4.0));
        assert_eq!(bot.alert, AlertState::Combat);
        assert_eq!(bot.last_seen, Some(Vec3::new(4.0, 0.0, 4.0)));
        assert!(bot.investigate_timer > 0.0);
    }

    #[test]
    fn boss_flash_queue_is_consumed() {
        let mut w = world();
        let mut bot = Bot::spawn_with_profile(
            &mut w,
            2,
            "CYBER-SWAT".to_string(),
            Team::T,
            Vec3::ZERO,
            0,
            BotProfile::CyberSwat,
        );
        bot.flash_pending = true;
        assert!(bot.take_flash());
        assert!(!bot.take_flash());
    }
}
