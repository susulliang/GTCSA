use crate::character_rig::{
    BONE_CHEST, BONE_FOOT_L, BONE_FOOT_R, BONE_FORE_ARM_L, BONE_FORE_ARM_R, BONE_HEAD, BONE_HIPS,
    BONE_SHIN_L, BONE_SHIN_R, BONE_SPINE, BONE_THIGH_L, BONE_THIGH_R, BONE_UPPER_ARM_L,
    BONE_UPPER_ARM_R, CharacterAnimState, DEFAULT_CHARACTER_HEIGHT_M, RiggedCharacter,
};
use crate::map_de_snow::MapAssets;
use crate::remote_players::CharacterMetrics;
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
    /// Phase 4a Neon Dragons: fast SMG/shotgun flanker, frags, breaks early.
    NeonDragon,
    /// Phase 4a Kowloon Chrome: armoured AK-47 suppressor that holds mid-range.
    KowloonChrome,
    /// Phase 4a Black-Lotus: suppressed M4/AWP marksman with laser and flashes.
    BlackLotus,
    /// v0.2.2 boss: Black-Lotus Gang Master, heavy armour, laser and flashbang.
    SilverFox,
    /// v0.2.2 Neon Dragons 2.0 m elite guard variant.
    TriadGuard,
    /// v0.2.2 fast, low-armour courier/runner scout.
    CyberRunner,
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
            Self::NeonDragon => WeaponKind::Mp9,
            Self::KowloonChrome => WeaponKind::Ak47,
            Self::BlackLotus => WeaponKind::M4A4,
            Self::SilverFox => WeaponKind::M4A4,
            Self::TriadGuard => WeaponKind::M4A4,
            Self::CyberRunner => WeaponKind::Mp9,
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
            Self::NeonDragon => 24.0,
            Self::KowloonChrome => 32.0,
            Self::BlackLotus => 38.0,
            Self::SilverFox => 42.0,
            Self::TriadGuard => 30.0,
            Self::CyberRunner => 28.0,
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
            Self::NeonDragon => 9.0,
            Self::KowloonChrome => 24.0,
            Self::BlackLotus => 38.0,
            Self::SilverFox => 26.0,
            Self::TriadGuard => 16.0,
            Self::CyberRunner => 11.0,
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
            Self::NeonDragon => 2.2,
            Self::KowloonChrome => 1.45,
            Self::BlackLotus => 1.55,
            Self::SilverFox => 1.65,
            Self::TriadGuard => 1.3,
            Self::CyberRunner => 3.05,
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
            Self::NeonDragon => 0.38,
            Self::KowloonChrome => 0.28,
            Self::BlackLotus => 0.42,
            Self::SilverFox => 0.24,
            Self::TriadGuard => 0.36,
            Self::CyberRunner => 0.55,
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
            Self::NeonDragon => 1.15,
            Self::KowloonChrome => 0.85,
            Self::BlackLotus => 0.45,
            Self::SilverFox => 0.35,
            Self::TriadGuard => 0.65,
            Self::CyberRunner => 1.35,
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
            Self::NeonDragon => 95.0,
            Self::KowloonChrome => 135.0,
            Self::BlackLotus => 115.0,
            Self::SilverFox => 900.0,
            Self::TriadGuard => 260.0,
            Self::CyberRunner => 70.0,
        }
    }

    pub const fn armor(self) -> f32 {
        match self {
            Self::Juggernaut => 160.0,
            Self::Sniper => 40.0,
            Self::CyberSwat => 140.0,
            Self::TriadEnforcer => 120.0,
            Self::NeonDragon => 50.0,
            Self::KowloonChrome => 140.0,
            Self::BlackLotus => 100.0,
            Self::SilverFox => 350.0,
            Self::TriadGuard => 130.0,
            Self::CyberRunner => 20.0,
            _ => 80.0,
        }
    }

    pub const fn is_boss(self) -> bool {
        matches!(
            self,
            Self::CyberSwat | Self::TriadEnforcer | Self::SilverFox
        )
    }

    pub const fn is_silver_fox(self) -> bool {
        matches!(self, Self::SilverFox)
    }

    /// Gang archetypes the Phase 4a cohorts spawn.
    #[allow(dead_code)]
    pub const fn is_gang(self) -> bool {
        matches!(
            self,
            Self::NeonDragon | Self::KowloonChrome | Self::BlackLotus
        )
    }

    /// Retreat below this fraction of max HP (0 = never breaks).
    pub const fn retreat_at(self) -> f32 {
        match self {
            Self::NeonDragon => 0.45,
            Self::KowloonChrome => 0.15,
            Self::BlackLotus => 0.30,
            Self::SilverFox => 0.12,
            Self::TriadGuard => 0.22,
            Self::CyberRunner => 0.55,
            _ => 0.40,
        }
    }

    /// Seconds between callouts while holding contact.
    pub const fn callout_secs(self) -> f32 {
        match self {
            Self::BlackLotus => 10.0,
            Self::KowloonChrome => 8.0,
            Self::NeonDragon => 6.0,
            Self::SilverFox => 12.0,
            _ => 8.0,
        }
    }

    pub const fn uses_laser(self) -> bool {
        matches!(
            self,
            Self::CyberSwat | Self::TriadEnforcer | Self::BlackLotus | Self::SilverFox
        )
    }

    pub const fn throws_flash(self) -> bool {
        matches!(self, Self::CyberSwat | Self::BlackLotus | Self::SilverFox)
    }

    pub const fn throws_frag(self) -> bool {
        matches!(self, Self::NeonDragon | Self::KowloonChrome)
    }

    /// Damage multiplier applied to the bot's physical bullets.
    pub const fn damage_scale(self) -> f32 {
        match self {
            Self::CyberSwat => 1.15,
            Self::TriadEnforcer => 1.05,
            Self::BlackLotus => 1.10,
            Self::KowloonChrome => 1.05,
            Self::NeonDragon => 0.90,
            Self::SilverFox => 1.30,
            Self::TriadGuard => 1.10,
            Self::CyberRunner => 0.85,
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

/// Fire discipline for a bot.
///
/// A low-heat police encounter needs officers that walk up, aim and call out
/// contact without turning the approach or a pursuit into a firefight. W1 owns
/// the rules; this flag is how the host applies them to every responder,
/// including reinforcements and the fallback infantry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RulesOfEngagement {
    /// Default: the bot engages like the rest of the wanted response.
    #[default]
    Lethal,
    /// Track, turn, move and report, but never release a shot (no frags, no
    /// flashbangs either). Used for approach, challenge and flight pursuit.
    HoldFire,
}

impl RulesOfEngagement {
    pub const fn may_fire(self) -> bool {
        matches!(self, Self::Lethal)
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
    pub neutral_until_attacked: bool,
    pub body_scale: f32,
    /// Authored character height; drives the collision capsule and aim pivot.
    pub height_m: f32,
    pub metrics: CharacterMetrics,
    pub tint: Vec3,
    pub flinch_timer: f32,
    pub fire_cooldown: f32,
    pub waypoint_idx: usize,
    /// Optional character-specific patrol loop; empty uses the map's waypoints.
    pub patrol_route: Vec<Vec3>,
    /// Scales patrol gait without changing combat movement speed.
    pub patrol_speed_scale: f32,
    /// Hides a carried weapon until this neutral character is provoked.
    pub hide_weapon_until_attacked: bool,
    /// Seconds remaining while a strolling neutral NPC pauses to look around.
    pub ambient_dwell_timer: f32,
    /// Target yaw faced smoothly during an ambient dwell pause.
    pub ambient_look_yaw: f32,
    /// Deterministic per-NPC multiplier on ambient patrol speed (`0.84..=1.16`).
    ambient_speed_jitter: f32,
    /// Deterministic per-NPC phase offset for idle/gaze/conversation motion.
    ambient_phase: f32,
    /// Count of patrol waypoints reached, used for deterministic dwell cadence.
    ambient_stop_count: u32,
    /// Smoothed ambient head-turn yaw offset passed to the character rig.
    ambient_gaze_offset: f32,
    /// Smoothed ambient head pitch offset passed to the character rig.
    ambient_pitch_offset: f32,
    /// Soft lateral separation impulse applied by `apply_ambient_crowd_separation`.
    ambient_lateral_nudge: Vec3,
    pub body_col: ColliderHandle,
    pub head_col: ColliderHandle,
    pub vel: Vec3,
    vertical_velocity: f32,
    pub knockdown_timer: f32,
    pub knockdown_vel: Vec3,
    pub knockdown_rot: Vec3,
    pub knockdown_spin: Vec3,
    pub knockdown_grounded: bool,
    pub standup_timer: f32,
    /// GTA-style walking/running bump stagger/rebalance state.
    pub bump_timer: f32,
    pub bump_dir: Vec3,
    pub bump_strength: f32,
    pub bump_cooldown: f32,
    pub aim_blend: f32,
    pub recoil_kick: f32,
    pub rig: Option<RiggedCharacter>,
    pub role: SquadRole,
    pub alert: AlertState,
    /// W1 fire discipline; `HoldFire` keeps a low-heat officer from shooting.
    pub engagement: RulesOfEngagement,
    pub last_seen: Option<Vec3>,
    pub heard_pos: Option<Vec3>,
    pub investigate_timer: f32,
    pub report_pending: Option<String>,
    pub report_timer: f32,
    pub flash_pending: bool,
    pub flash_cooldown: f32,
    /// Gang frag throw queued for the host's explosives system.
    pub frag_pending: bool,
    pub frag_cooldown: f32,
    pub suppression_timer: f32,
    pub laser_on: bool,
    pub suppressed: bool,
    prev_pos: Vec3,
    prev_body_yaw: f32,
    body_yaw_vel: f32,
    blocked_timer: f32,
    /// Seconds left in the planted firing hold; set on every shot.
    fire_hold_t: f32,
    /// Smoothed locomotion multiplier for the fire / reposition cycle.
    fire_move_scale: f32,
}

/// Hard cap on locomotion while the bot is shooting: 20% of its walk speed.
const FIRE_HOLD_MOVE_CAP: f32 = 0.2;
/// Reposition speed between bursts, as a fraction of the walk speed.
const FIRE_REPOSITION_SCALE: f32 = 0.6;
/// Share of the burst interval spent planted on the trigger.
const FIRE_HOLD_INTERVAL_FRACTION: f32 = 0.55;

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
        let metrics = CharacterMetrics::new(DEFAULT_CHARACTER_HEIGHT_M);
        let body_col = world.add_static_box(
            pos + metrics.body_center,
            metrics.body_half,
            ColliderTag {
                kind: ColliderKind::BotBody,
                id,
                material: MaterialKind::Flesh,
            },
        );
        let head_col = world.add_static_box(
            pos + metrics.head_center,
            metrics.head_half,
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
            neutral_until_attacked: false,
            body_scale: 1.0,
            height_m: metrics.height_m,
            metrics,
            tint: Vec3::ONE,
            flinch_timer: 0.0,
            fire_cooldown: 0.8 + (id as f32 * 0.35),
            waypoint_idx,
            patrol_route: Vec::new(),
            patrol_speed_scale: 1.0,
            hide_weapon_until_attacked: false,
            ambient_dwell_timer: 0.0,
            ambient_look_yaw: 0.0,
            ambient_speed_jitter: ambient_speed_jitter_for_id(id),
            ambient_phase: ambient_phase_for_id(id),
            ambient_stop_count: 0,
            ambient_gaze_offset: 0.0,
            ambient_pitch_offset: 0.0,
            ambient_lateral_nudge: Vec3::ZERO,
            body_col,
            head_col,
            vel: Vec3::ZERO,
            vertical_velocity: 0.0,
            knockdown_timer: 0.0,
            knockdown_vel: Vec3::ZERO,
            knockdown_rot: Vec3::ZERO,
            knockdown_spin: Vec3::ZERO,
            knockdown_grounded: false,
            standup_timer: 0.0,
            bump_timer: 0.0,
            bump_dir: Vec3::ZERO,
            bump_strength: 0.0,
            bump_cooldown: 0.0,
            aim_blend: 0.0,
            recoil_kick: 0.0,
            rig: None,
            role: SquadRole::Leader,
            alert: AlertState::Patrol,
            engagement: RulesOfEngagement::Lethal,
            last_seen: None,
            heard_pos: None,
            investigate_timer: 0.0,
            report_pending: None,
            report_timer: 0.0,
            flash_pending: false,
            flash_cooldown: 0.0,
            frag_pending: false,
            frag_cooldown: 0.0,
            suppression_timer: 0.0,
            laser_on: false,
            suppressed: false,
            prev_pos: pos,
            prev_body_yaw: std::f32::consts::PI,
            body_yaw_vel: 0.0,
            blocked_timer: 0.0,
            fire_hold_t: 0.0,
            fire_move_scale: 1.0,
        }
    }

    pub fn set_rig(&mut self, rig: RiggedCharacter) {
        self.height_m = rig.height_m;
        self.metrics = CharacterMetrics::new(self.height_m);
        self.rig = Some(rig);
    }

    pub fn weapon_visible(&self) -> bool {
        !self.hide_weapon_until_attacked || !self.neutral_until_attacked
    }

    /// Applies a per-character authored height before colliders are synced.
    pub fn set_height_m(&mut self, height_m: f32) {
        self.height_m = height_m.max(0.6);
        self.metrics = CharacterMetrics::new(self.height_m);
        if let Some(rig) = &mut self.rig {
            rig.height_m = self.height_m;
        }
    }

    pub fn respawn(&mut self, world: &mut HybridPhysicsWorld, spawn_pos: Vec3) {
        self.pos = spawn_pos;
        self.prev_pos = spawn_pos;
        self.vel = Vec3::ZERO;
        self.blocked_timer = 0.0;
        self.vertical_velocity = 0.0;
        self.knockdown_timer = 0.0;
        self.knockdown_vel = Vec3::ZERO;
        self.knockdown_rot = Vec3::ZERO;
        self.knockdown_spin = Vec3::ZERO;
        self.knockdown_grounded = false;
        self.standup_timer = 0.0;
        self.bump_timer = 0.0;
        self.bump_dir = Vec3::ZERO;
        self.bump_strength = 0.0;
        self.bump_cooldown = 0.0;
        self.hp = 100.0;
        self.max_hp = 100.0;
        self.armor = 80.0;
        self.has_helmet = true;
        self.alive = true;
        self.neutral_until_attacked = false;
        self.profile = BotProfile::Assault;
        self.weapon = BotProfile::Assault.default_weapon();
        self.body_scale = 1.0;
        let height_m = self
            .rig
            .as_ref()
            .map_or(DEFAULT_CHARACTER_HEIGHT_M, |r| r.height_m);
        self.height_m = height_m;
        self.metrics = CharacterMetrics::new(height_m);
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
        self.frag_pending = false;
        self.frag_cooldown = 0.0;
        self.suppression_timer = 0.0;
        self.laser_on = false;
        self.patrol_route.clear();
        self.patrol_speed_scale = 1.0;
        self.hide_weapon_until_attacked = false;
        self.ambient_dwell_timer = 0.0;
        self.ambient_look_yaw = 0.0;
        self.ambient_speed_jitter = ambient_speed_jitter_for_id(self.id);
        self.ambient_phase = ambient_phase_for_id(self.id);
        self.ambient_stop_count = 0;
        self.ambient_gaze_offset = 0.0;
        self.ambient_pitch_offset = 0.0;
        self.ambient_lateral_nudge = Vec3::ZERO;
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
        world.set_collider_position(self.body_col, self.pos + self.metrics.body_center + off);
        world.set_collider_position(self.head_col, self.pos + self.metrics.head_center + off);
    }

    /// Updates perception, squad tactics and combat. Returns the optional fired
    /// shot (origin, dir); flashes and callouts are exposed through
    /// [`Self::take_flash`] / [`Self::take_report`].
    /// Launches the NPC into a GTA-style tumbling knockdown from a vehicle hit.
    /// After `knockdown_timer` finishes on the ground, the NPC smoothly stands
    /// back up and resumes normal AI.
    pub fn apply_vehicle_knockdown(&mut self, push_dir: Vec3, speed_mps: f32, _mass_kg: f32) {
        if !self.alive {
            return;
        }
        let dir = Vec3::new(push_dir.x, 0.0, push_dir.z).normalize_or_zero();
        let dir = if dir.length_squared() > 0.25 {
            dir
        } else {
            Vec3::new(self.yaw.sin(), 0.0, self.yaw.cos())
        };
        let spd = speed_mps.clamp(2.0, 35.0);
        let horiz = (spd * 1.15 + 3.8).min(26.0);
        let lift = (4.2 + spd * 0.45).clamp(4.5, 11.5);
        self.knockdown_vel = dir * horiz + Vec3::Y * lift;
        let sign = if self.id % 2 == 0 { 1.0 } else { -1.0 };
        let spin_scale = (0.75 + spd * 0.09).clamp(0.75, 2.8);
        self.knockdown_spin = Vec3::new(
            6.2 * spin_scale * sign,
            2.4 * spin_scale * (-sign),
            3.8 * spin_scale * sign,
        );
        self.knockdown_timer = (2.0 + spd * 0.14).clamp(2.0, 4.0);
        self.knockdown_grounded = false;
        self.standup_timer = 0.0;
        self.bump_timer = 0.0;
        self.bump_dir = Vec3::ZERO;
        self.bump_strength = 0.0;
        self.bump_cooldown = 0.0;
        self.aim_blend = 0.0;
        self.flinch_timer = 0.35;
        self.vel = Vec3::ZERO;
        // Light/medium hits toss the NPC around non-lethally so they get back up;
        // extreme high-speed slams can kill.
        let dmg = ((spd - 6.0).max(0.0) * 3.8).clamp(8.0, 95.0);
        self.hp -= dmg;
        if self.hp <= 0.0 {
            self.alive = false;
        }
    }

    /// Triggers a brief GTA-style shoulder bump stagger when walked/run into.
    pub fn apply_walk_bump(&mut self, push_dir: Vec3, strength: f32) {
        if !self.alive || self.knockdown_timer > 0.0 || self.standup_timer > 0.0 {
            return;
        }
        let d = Vec3::new(push_dir.x, 0.0, push_dir.z).normalize_or_zero();
        self.bump_dir = if d.length_squared() > 0.1 { d } else { Vec3::X };
        self.bump_strength = strength.clamp(0.35, 1.0);
        self.bump_timer = 0.48;
        self.bump_cooldown = 0.55;
        self.flinch_timer = self.flinch_timer.max(0.22);
        self.pos += self.bump_dir * (0.14 * self.bump_strength);
    }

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
        // GTA-style ragdoll tumble while airborne/knocked down, then smooth stand-up.
        if self.knockdown_timer > 0.0 || self.standup_timer > 0.0 {
            self.flinch_timer = (self.flinch_timer - dt).max(0.0);
            self.bump_timer = (self.bump_timer - dt).max(0.0);
            self.bump_cooldown = (self.bump_cooldown - dt).max(0.0);
            self.aim_blend = 0.0;
            if self.knockdown_timer > 0.0 {
                self.knockdown_timer = (self.knockdown_timer - dt).max(0.0);
                // Gravity + horizontal displacement with wall bounce.
                self.knockdown_vel.y = (self.knockdown_vel.y - 19.0 * dt).max(-38.0);
                let horiz = Vec3::new(self.knockdown_vel.x, 0.0, self.knockdown_vel.z);
                let h_len = horiz.length();
                if h_len > 0.05 {
                    let h_dir = horiz / h_len;
                    if let Some(wall) =
                        cast_ray_world(world, self.pos + Vec3::Y * 0.9, h_dir, h_len * dt + 0.45)
                        && wall.normal.y.abs() < 0.55
                    {
                        let reflected = horiz - 2.0 * horiz.dot(wall.normal) * wall.normal;
                        self.knockdown_vel.x = reflected.x * 0.45;
                        self.knockdown_vel.z = reflected.z * 0.45;
                        self.knockdown_spin *= 0.7;
                    }
                }
                self.pos += self.knockdown_vel * dt;
                // Ground probe: bounce once softly, then slide to a rest.
                let probe_origin = self.pos + Vec3::Y * 1.4;
                if let Some(ground) = cast_ray_world(world, probe_origin, -Vec3::Y, 3.0)
                    && ground.normal.y > 0.4
                    && self.pos.y <= ground.pos.y + 0.04
                    && self.knockdown_vel.y <= 0.0
                {
                    self.pos.y = ground.pos.y;
                    if self.knockdown_vel.y < -3.2 {
                        self.knockdown_vel.y = -self.knockdown_vel.y * 0.28;
                        self.knockdown_spin *= 0.65;
                    } else {
                        self.knockdown_vel.y = 0.0;
                        self.knockdown_grounded = true;
                        let drag = (1.0 - dt * 6.5).max(0.0);
                        self.knockdown_vel.x *= drag;
                        self.knockdown_vel.z *= drag;
                        self.knockdown_spin *= (1.0 - dt * 5.0).max(0.0);
                    }
                } else {
                    self.knockdown_grounded = false;
                }
                self.knockdown_rot += self.knockdown_spin * dt;
                // Settle onto a flat lying pose when grounded and nearly stopped.
                if self.knockdown_grounded && self.knockdown_spin.length() < 0.9 {
                    let target_pitch = std::f32::consts::FRAC_PI_2
                        * if self.knockdown_rot.x >= 0.0 {
                            1.0
                        } else {
                            -1.0
                        };
                    self.knockdown_rot.x +=
                        (target_pitch - self.knockdown_rot.x) * (dt * 7.0).min(1.0);
                    self.knockdown_rot.z *= (1.0 - dt * 6.0).max(0.0);
                }
                if self.knockdown_timer <= 0.0 {
                    self.standup_timer = 0.55;
                    self.knockdown_vel = Vec3::ZERO;
                    self.knockdown_spin = Vec3::ZERO;
                }
            } else {
                // Smoothly un-tilt back upright over 0.55 s.
                self.standup_timer = (self.standup_timer - dt).max(0.0);
                let rate = (dt * 8.5).min(1.0);
                self.knockdown_rot *= 1.0 - rate;
                if self.standup_timer <= 0.0 {
                    self.knockdown_rot = Vec3::ZERO;
                }
            }
            self.vel = Vec3::ZERO;
            self.sync_colliders(world);
            return None;
        }
        self.flinch_timer = (self.flinch_timer - dt).max(0.0);
        self.bump_timer = (self.bump_timer - dt).max(0.0);
        self.bump_cooldown = (self.bump_cooldown - dt).max(0.0);
        self.fire_cooldown = (self.fire_cooldown - dt).max(0.0);
        self.flash_cooldown = (self.flash_cooldown - dt).max(0.0);
        self.frag_cooldown = (self.frag_cooldown - dt).max(0.0);
        self.report_timer = (self.report_timer - dt).max(0.0);
        self.recoil_kick = (self.recoil_kick - dt * 6.5).max(0.0);
        self.fire_hold_t = (self.fire_hold_t - dt).max(0.0);

        let profile = self.profile;
        let role = self.role;
        let eye = self.pos + Vec3::Y * self.metrics.eye_y;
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
        let can_see = !self.neutral_until_attacked
            && self.team == Team::T
            && visual_detect(eye, self.yaw, target_chest, profile.detect_range(), los);

        // Perception state machine: sight promotes to Combat, losing sight keeps
        // a short memory of the last position before falling back to Search.
        if can_see {
            if self.alert != AlertState::Combat {
                self.report_pending = Some(format!("{}: CONTACT", self.name));
                self.report_timer = 0.0;
            } else if self.report_timer <= 0.0 {
                self.report_pending = Some(format!("{}: HOLDING CONTACT", self.name));
                self.report_timer = profile.callout_secs();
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
        self.laser_on = profile.uses_laser() && can_see && self.aim_blend > 0.45;

        let flat_to_target = Vec3::new(to_target.x, 0.0, to_target.z).normalize_or_zero();
        let flat_to_memory = Vec3::new(memory_pos.x - self.pos.x, 0.0, memory_pos.z - self.pos.z)
            .normalize_or_zero();
        let mut shot_out = None;

        if !can_see && self.alert != AlertState::Combat {
            // Out of the fight: ease back to full locomotion instead of snapping.
            self.fire_move_scale += (1.0 - self.fire_move_scale) * (3.0 * dt).min(1.0);
        }

        if can_see {
            let dir = to_target.normalize_or_zero();
            let target_yaw = (-dir.x).atan2(-dir.z);
            self.turn_to_yaw(target_yaw, dt, 12.0);
            self.blocked_timer = 0.0;

            // Firing state: the bot plants its feet on the trigger (at most 20%
            // walk speed) and repositions between bursts. The multiplier eases
            // in hard and out softly so the gait never snaps or jitters.
            let target_scale = if self.fire_hold_t > 0.0 {
                0.0
            } else {
                FIRE_REPOSITION_SCALE
            };
            let rate = if target_scale < self.fire_move_scale {
                18.0
            } else {
                4.0
            };
            self.fire_move_scale += (target_scale - self.fire_move_scale) * (rate * dt).min(1.0);
            let move_scale = if self.fire_hold_t > 0.0 {
                self.fire_move_scale.min(FIRE_HOLD_MOVE_CAP)
            } else {
                self.fire_move_scale
            };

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
                // Neon Dragons close hard while swinging wide.
                (_, BotProfile::NeonDragon) => {
                    (flat_to_target + right * strafe_sign * 1.15).normalize_or_zero()
                }
                // Kowloon Chrome holds the lane and suppresses at mid-range.
                (_, BotProfile::KowloonChrome) => {
                    if dist > profile.preferred_range() + 6.0 {
                        flat_to_target
                    } else if dist < profile.preferred_range() - 5.0 {
                        -flat_to_target
                    } else {
                        right * strafe_sign * 0.45
                    }
                }
                // Black-Lotus keeps the walkway/rooftop lane at marksman range.
                (_, BotProfile::BlackLotus) => {
                    if dist < profile.preferred_range() - 8.0 {
                        -flat_to_target
                    } else if dist > profile.preferred_range() + 16.0 {
                        flat_to_target
                    } else {
                        right * strafe_sign * 0.4
                    }
                }
                // Silver Fox pushes the vault/rooftop while keeping a marksman lane.
                (_, BotProfile::SilverFox) => {
                    if dist > profile.preferred_range() + 5.0 {
                        flat_to_target
                    } else if dist < profile.preferred_range() - 6.0 {
                        -flat_to_target
                    } else {
                        right * strafe_sign * 0.55
                    }
                }
                // The 2.0 m guard holds the doorway and body-blocks the lane.
                (_, BotProfile::TriadGuard) => {
                    if dist > profile.preferred_range() + 4.0 {
                        flat_to_target
                    } else {
                        right * strafe_sign * 0.5
                    }
                }
                // Cyber Runner is a hit-and-run flanker: swing wide, never hold.
                (_, BotProfile::CyberRunner) => {
                    (flat_to_target + right * strafe_sign * 1.35).normalize_or_zero()
                }
            };
            // Wounded bots break line of sight and look for cover. Faction
            // retreat thresholds differ (Chrome barely breaks, Dragons flee early).
            if profile.retreat_at() > 0.0 && self.hp < profile.max_hp() * profile.retreat_at() {
                desired = -flat_to_target;
            }
            let step = if role == SquadRole::Flanker {
                profile.move_speed() * 1.15 * dt
            } else if profile == BotProfile::Assault {
                1.8 * profile.strafe_scale() * dt
            } else {
                profile.move_speed() * dt
            } * move_scale;
            if desired.length_squared() > 0.01 {
                self.try_step(world, desired, step);
            }
            self.sync_colliders(world);

            // Cyber-SWAT and Black-Lotus push a flashbang before closing.
            if self.engagement.may_fire()
                && profile.throws_flash()
                && self.flash_cooldown <= 0.0
                && (6.0..26.0).contains(&dist)
            {
                self.flash_cooldown = 14.0;
                self.flash_pending = true;
            }
            // Dragons and Chrome lob a frag when the player holds cover.
            if self.engagement.may_fire()
                && profile.throws_frag()
                && self.frag_cooldown <= 0.0
                && (8.0..30.0).contains(&dist)
            {
                self.frag_cooldown = 16.0;
                self.frag_pending = true;
            }

            if self.fire_cooldown <= 0.0 && self.engagement.may_fire() {
                let interval = if role == SquadRole::Suppressor {
                    profile.fire_interval() * 0.72
                } else {
                    profile.fire_interval()
                };
                self.fire_cooldown = interval + (self.id as f32 * 0.05);
                // Plant for most of the burst interval, then reposition.
                self.fire_hold_t = (interval * FIRE_HOLD_INTERVAL_FRACTION).clamp(0.2, 0.65);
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
                        profile.move_speed() * 1.2 * dt * self.fire_move_scale,
                    );
                }
            } else if flat_to_memory.length_squared() > 0.01 && dist > 4.0 {
                self.try_step(
                    world,
                    flat_to_memory,
                    profile.move_speed() * dt * self.fire_move_scale,
                );
            }
            // No line of sight: release the trigger hold and ease back to full
            // speed so the bot repositions for the next burst.
            self.fire_hold_t = 0.0;
            self.fire_move_scale += (1.0 - self.fire_move_scale) * (3.0 * dt).min(1.0);
            self.turn_to_yaw((-flat_to_memory.x).atan2(-flat_to_memory.z), dt, 8.0);
            self.sync_colliders(world);
            if profile.is_boss() && self.fire_cooldown <= 0.0 && self.engagement.may_fire() {
                self.fire_cooldown = profile.fire_interval() * 1.4;
                self.fire_hold_t = (profile.fire_interval() * 1.4 * 0.5).clamp(0.2, 0.7);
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
        } else if !self.patrol_route.is_empty() || !waypoints.is_empty() {
            let route_len = if self.patrol_route.is_empty() {
                waypoints.len()
            } else {
                self.patrol_route.len()
            };
            let route_index = self.waypoint_idx % route_len;
            let wp = if self.patrol_route.is_empty() {
                waypoints[route_index]
            } else {
                self.patrol_route[route_index]
            };
            let delta = Vec3::new(wp.x - self.pos.x, 0.0, wp.z - self.pos.z);
            if self.neutral_until_attacked && self.ambient_dwell_timer > 0.0 {
                // Organic pause: stand, gently turn toward storefront/landmark/view,
                // and let step_animation drive subtle browsing/look-around motion.
                self.ambient_dwell_timer = (self.ambient_dwell_timer - dt).max(0.0);
                self.turn_to_yaw(self.ambient_look_yaw, dt, 2.4);
                self.ambient_lateral_nudge *= (1.0 - dt * 6.0).max(0.0);
                self.sync_colliders(world);
            } else if delta.length() < 1.2 {
                let prev_dir = delta.normalize_or_zero();
                self.waypoint_idx = (self.waypoint_idx + 1) % route_len;
                self.blocked_timer = 0.0;
                if self.neutral_until_attacked && route_len > 1 && self.patrol_speed_scale > 0.01 {
                    self.ambient_stop_count = self.ambient_stop_count.wrapping_add(1);
                    let h = hash_u32(
                        self.id
                            .wrapping_mul(0x9E37_79B9)
                            .wrapping_add(self.ambient_stop_count.wrapping_mul(0x85EB_CA6B)),
                    );
                    // Roughly 45% of reached waypoints trigger a brief 2.0..5.8 s look/browse pause.
                    if (h & 0xFF) < 115 {
                        let frac = ((h >> 8) & 0xFFFF) as f32 / 65535.0;
                        self.ambient_dwell_timer = 2.0 + frac * 3.8;
                        let side = if (h & 0x1_0000) == 0 { 1.0 } else { -1.0 };
                        let glance_ang = 0.95 + (((h >> 17) & 0xFF) as f32 / 255.0) * 1.05;
                        let base_yaw = if prev_dir.length_squared() > 0.05 {
                            (-prev_dir.x).atan2(-prev_dir.z)
                        } else {
                            self.yaw
                        };
                        self.ambient_look_yaw = base_yaw + side * glance_ang;
                    }
                }
            } else {
                let base_speed = if self.has_lost_leg() {
                    1.35
                } else {
                    profile.move_speed() * self.patrol_speed_scale
                };
                let speed = if self.neutral_until_attacked && self.patrol_speed_scale > 0.01 {
                    base_speed * self.ambient_speed_jitter
                } else {
                    base_speed
                };
                let mut desired_dir = delta.normalize();
                if self.neutral_until_attacked && self.ambient_lateral_nudge.length_squared() > 1e-4
                {
                    let blended = desired_dir + self.ambient_lateral_nudge * 0.85;
                    if blended.length_squared() > 0.01 {
                        desired_dir = blended.normalize();
                    }
                    self.ambient_lateral_nudge *= (1.0 - dt * 5.0).max(0.0);
                }
                let turn_rate = if self.neutral_until_attacked {
                    4.2
                } else {
                    9.0
                };
                let stepped = if self.neutral_until_attacked {
                    self.try_step_ambient(world, desired_dir, speed * dt)
                } else {
                    self.try_step(world, desired_dir, speed * dt)
                };
                if let Some(move_dir) = stepped {
                    self.blocked_timer = 0.0;
                    self.turn_to_yaw((-move_dir.x).atan2(-move_dir.z), dt, turn_rate);
                } else {
                    self.blocked_timer += dt;
                    if self.blocked_timer > 0.35 {
                        self.blocked_timer = 0.0;
                        self.waypoint_idx = (self.waypoint_idx + 1) % route_len;
                    }
                }
                self.sync_colliders(world);
            }
        }
        self.apply_gravity_and_ground(world, dt);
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

    /// Minimum surface normal Y accepted as walkable ground (rejects walls/curb sides).
    pub const WALKABLE_NORMAL_MIN_Y: f32 = 0.45;
    /// Highest ledge/stair/ramp rise a walking bot steps up onto in one tick.
    pub const STEP_UP_M: f32 = 0.45;
    /// Largest drop a grounded bot snaps down onto to hug stairs/downward slopes.
    pub const STEP_DOWN_M: f32 = 0.65;

    /// Pure foot-grounding helper shared by walking physics and unit tests.
    ///
    /// Returns `Some((snapped_y, new_vertical_velocity))` when a ray hit is a
    /// valid walkable surface within `[candidate_y - step_down_m, previous_y + step_up_m]`,
    /// rejecting overhead roofs/awnings and near-vertical wall hits.
    pub fn snap_foot_to_surface(
        previous_y: f32,
        candidate_y: f32,
        vertical_velocity: f32,
        hit_y: f32,
        hit_normal_y: f32,
        step_up_m: f32,
        step_down_m: f32,
    ) -> Option<(f32, f32)> {
        if vertical_velocity > 0.0 {
            return None;
        }
        if hit_normal_y < Self::WALKABLE_NORMAL_MIN_Y {
            return None;
        }
        if hit_y > previous_y + step_up_m {
            return None;
        }
        if hit_y < candidate_y - step_down_m {
            return None;
        }
        Some((hit_y, 0.0))
    }

    /// Resolves a flush spawn/waypoint ground elevation from `(x, z)` and a
    /// terrain height hint.
    ///
    /// Probes downward from `hint_y + 2.0 m` (safely beneath 2.6–3.5 m awnings,
    /// bridges, and roofs) and accepts only walkable surfaces within
    /// `[hint_y - 3.5, hint_y + 1.2]`, falling back to `hint_y` with no floating
    /// lift when no physics slab is hit.
    pub fn resolve_spawn_ground_y(world: &HybridPhysicsWorld, x: f32, z: f32, hint_y: f32) -> f32 {
        let probe_origin = Vec3::new(x, hint_y + 2.0, z);
        if let Some(hit) = cast_ray_world(world, probe_origin, -Vec3::Y, 5.5)
            && hit.normal.y >= Self::WALKABLE_NORMAL_MIN_Y
            && hit.pos.y >= hint_y - 3.5
            && hit.pos.y <= hint_y + 1.2
        {
            hit.pos.y
        } else {
            hint_y
        }
    }

    fn apply_gravity_and_ground(&mut self, world: &mut HybridPhysicsWorld, dt: f32) {
        let previous_y = self.pos.y;
        self.vertical_velocity = (self.vertical_velocity - 18.5 * dt).max(-40.0);
        self.pos.y += self.vertical_velocity * dt;

        let fall_distance = (previous_y - self.pos.y).max(0.0);
        let probe_top = previous_y.max(self.pos.y) + 0.85;
        let probe_origin = Vec3::new(self.pos.x, probe_top, self.pos.z);
        let probe_distance = 0.85 + fall_distance + Self::STEP_DOWN_M + 0.15;
        if let Some(hit) = cast_ray_world(world, probe_origin, -Vec3::Y, probe_distance)
            && let Some((snapped_y, new_vy)) = Self::snap_foot_to_surface(
                previous_y,
                self.pos.y,
                self.vertical_velocity,
                hit.pos.y,
                hit.normal.y,
                Self::STEP_UP_M,
                Self::STEP_DOWN_M,
            )
        {
            self.pos.y = snapped_y;
            self.vertical_velocity = new_vy;
        }
        self.sync_colliders(world);
    }

    fn turn_to_yaw(&mut self, target_yaw: f32, dt: f32, rate: f32) {
        let dy = (target_yaw - self.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
            - std::f32::consts::PI;
        self.yaw += dy * (dt * rate).min(1.0);
    }

    /// Applies a gunshot/explosion/footstep stimulus. Returns true when the
    /// stimulus changed the bot's alert state.
    pub fn hear_noise(&mut self, pos: Vec3, radius: f32) -> bool {
        if !self.alive || self.neutral_until_attacked || self.alert == AlertState::Combat {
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

    /// Makes a neutral GTA gang member hostile after the player damages it.
    pub fn provoke(&mut self, attacker_pos: Vec3) {
        if !self.alive {
            return;
        }
        self.neutral_until_attacked = false;
        self.ambient_dwell_timer = 0.0;
        self.ambient_gaze_offset = 0.0;
        self.ambient_pitch_offset = 0.0;
        self.ambient_lateral_nudge = Vec3::ZERO;
        self.alert = AlertState::Combat;
        self.last_seen = Some(attacker_pos);
        self.heard_pos = None;
        self.investigate_timer = 4.5;
    }

    /// A squad mate's callout promotes this bot to Combat on the reported
    /// position without granting perfect tracking.
    pub fn alert_from_report(&mut self, pos: Vec3) {
        if !self.alive || self.neutral_until_attacked || self.alert == AlertState::Combat {
            return;
        }
        self.alert = AlertState::Combat;
        self.last_seen = Some(pos);
        self.investigate_timer = 4.0;
        self.report_timer = 8.0;
    }

    /// Applies W1 fire discipline. Holding fire also drops any queued offensive
    /// throw and releases a planted firing hold, so an officer that was already
    /// mid-burst stops shooting instead of finishing it.
    pub fn set_engagement(&mut self, engagement: RulesOfEngagement) {
        self.engagement = engagement;
        if !engagement.may_fire() {
            self.flash_pending = false;
            self.frag_pending = false;
            self.fire_hold_t = 0.0;
        }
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

    /// Consumes a queued gang frag throw (Neon Dragons / Kowloon Chrome).
    pub fn take_frag(&mut self) -> bool {
        let pending = self.frag_pending;
        self.frag_pending = false;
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

    /// Ambient obstacle + cliff-drop avoidance used by neutral pedestrians on
    /// narrow sidewalks and cliffside promenades (Daijiaxiang / Cangbai Rd).
    fn try_step_ambient(
        &mut self,
        world: &mut HybridPhysicsWorld,
        dir: Vec3,
        dist: f32,
    ) -> Option<Vec3> {
        if dist <= 1e-5 || dir.length_squared() < 1e-6 {
            return None;
        }
        let dir = dir.normalize();
        let probe_o = self.pos + Vec3::Y * 0.9;
        let probe = (dist + 0.35).max(0.95);
        let drop_probe = (dist + 0.55).max(0.85);
        let safe = |d: Vec3| {
            cast_ray_world(world, probe_o, d, probe).is_none()
                && is_safe_from_cliff_drop(world, self.pos, d, drop_probe, 1.2)
        };
        if safe(dir) {
            self.pos += dir * dist;
            return Some(dir);
        }
        for ang in [0.65f32, -0.65, 1.35, -1.35] {
            let c = ang.cos();
            let s = ang.sin();
            let alt = Vec3::new(dir.x * c - dir.z * s, 0.0, dir.x * s + dir.z * c);
            if safe(alt) {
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
        let holding_pistol = self.weapon == WeaponKind::Deagle && self.weapon_visible();
        let Some(rig) = &mut self.rig else { return };
        let body_yaw = self.yaw + std::f32::consts::PI;
        let talking_idle = self.patrol_speed_scale <= 0.01 && self.neutral_until_attacked;
        let dwelling = self.neutral_until_attacked && self.ambient_dwell_timer > 0.0;
        let walking_casual = self.neutral_until_attacked
            && !talking_idle
            && !dwelling
            && self.vel.length_squared() > 0.08;
        let cadence = 0.85 + ((self.id % 7) as f32) * 0.055;
        let idle_phase = time * 1.28 * cadence + self.ambient_phase;
        let (target_pitch, target_yaw) = if talking_idle {
            (
                idle_phase.sin() * 0.055 + (idle_phase * 2.1).cos() * 0.025,
                (idle_phase * 0.62).sin() * 0.16 + (idle_phase * 1.37).cos() * 0.05,
            )
        } else if dwelling {
            (
                0.035 + (idle_phase * 0.55).sin() * 0.04,
                (idle_phase * 0.45).sin() * 0.28,
            )
        } else if walking_casual {
            (
                (idle_phase * 0.4).sin() * 0.02,
                (idle_phase * 0.38).sin() * 0.09,
            )
        } else {
            (0.0, 0.0)
        };
        let smooth = (dt * 4.5).min(1.0);
        self.ambient_pitch_offset += (target_pitch - self.ambient_pitch_offset) * smooth;
        self.ambient_gaze_offset += (target_yaw - self.ambient_gaze_offset) * smooth;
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
                self.ambient_pitch_offset
            },
            aim_yaw_delta: self.ambient_gaze_offset,
            recoil_kick: self.recoil_kick,
            unarmed: self.hide_weapon_until_attacked && self.neutral_until_attacked,
            holding_knife: false,
            holding_pistol,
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
            let ragdoll_active = self.knockdown_timer > 0.0 || self.standup_timer > 0.0;
            let char_world = if ragdoll_active {
                let tilt = self
                    .knockdown_rot
                    .x
                    .sin()
                    .abs()
                    .max(self.knockdown_rot.z.sin().abs());
                Mat4::from_translation(self.pos + Vec3::Y * (0.36 * tilt))
                    * Mat4::from_rotation_y(body_yaw + self.knockdown_rot.y)
                    * Mat4::from_rotation_x(self.knockdown_rot.x)
                    * Mat4::from_rotation_z(self.knockdown_rot.z)
                    * Mat4::from_scale(Vec3::splat(scale))
            } else if self.bump_timer > 0.0 {
                // Damped GTA-style stumble lean away from shoulder bump, then rebalance.
                let t = (1.0 - self.bump_timer / 0.48).clamp(0.0, 1.0);
                let wave = (t * std::f32::consts::PI).sin() * (1.0 - t * 0.4) * self.bump_strength;
                let lean = 0.24 * wave;
                Mat4::from_translation(self.pos)
                    * Mat4::from_rotation_y(body_yaw)
                    * Mat4::from_rotation_x(lean * 0.7)
                    * Mat4::from_rotation_z(
                        lean * 0.9 * if self.bump_dir.x >= 0.0 { -1.0 } else { 1.0 },
                    )
                    * Mat4::from_scale(Vec3::splat(scale))
            } else {
                Mat4::from_translation(self.pos)
                    * Mat4::from_rotation_y(body_yaw)
                    * Mat4::from_scale(Vec3::splat(scale))
            };
            out.push(DrawCmd {
                mesh_id: rig.mesh_id,
                material_id: rig.material_id,
                model: char_world,
                tint: self.tint,
                snow_weight: target_snow,
                cast_shadow: true,
            });
            if self.weapon_visible() {
                let w_model =
                    rig.weapon_hand_matrix(char_world, false, self.weapon == WeaponKind::Deagle);
                out.push(DrawCmd {
                    mesh_id: w_mesh,
                    material_id: w_material,
                    model: w_model,
                    tint: self.tint,
                    snow_weight: target_snow,
                    cast_shadow: true,
                });
            }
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
        if self.weapon_visible() {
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

/// Deterministic Murmur-style hash used for ambient dwell/phase/spawn variation.
const fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    x
}

/// Deterministic per-NPC patrol speed multiplier (`0.84..=1.16`).
fn ambient_speed_jitter_for_id(id: u32) -> f32 {
    let h = hash_u32(id.wrapping_mul(0x45D9_F3B) ^ 0x1B87_3593);
    0.84 + ((h & 0xFFFF) as f32 / 65535.0) * 0.32
}

/// Deterministic per-NPC idle/gaze phase offset (`0..TAU`).
fn ambient_phase_for_id(id: u32) -> f32 {
    let h = hash_u32(id.wrapping_mul(0x27D4_EB2D) ^ 0xC2B2_AE35);
    ((h & 0xFFFF) as f32 / 65535.0) * std::f32::consts::TAU
}

/// Checks whether stepping `probe_ahead` metres along `dir` stays on walkable
/// ground instead of dropping off a cliff edge (used on Daijiaxiang / Cangbai).
///
/// Returns `true` when there is no ground directly under the bot yet (e.g.
/// airborne/unbaked probe contexts) so normal unit tests and respawns never stall.
pub fn is_safe_from_cliff_drop(
    world: &HybridPhysicsWorld,
    from_pos: Vec3,
    dir: Vec3,
    probe_ahead: f32,
    max_drop: f32,
) -> bool {
    let flat = Vec3::new(dir.x, 0.0, dir.z).normalize_or_zero();
    if flat.length_squared() < 1e-4 {
        return true;
    }
    let Some(here) = cast_ray_world(world, from_pos + Vec3::Y * 0.6, -Vec3::Y, 1.8) else {
        return true;
    };
    let ahead_origin = from_pos + flat * probe_ahead + Vec3::Y * 0.6;
    match cast_ray_world(world, ahead_origin, -Vec3::Y, max_drop + 0.9) {
        Some(ahead) => (here.pos.y - ahead.pos.y) <= max_drop,
        None => false,
    }
}

/// Applies soft lateral separation between nearby patrolling neutral NPCs so
/// narrow sidewalks (Linjiang Branch Rd, Cangbai Rd) do not stack actors.
///
/// O(n^2) with zero allocations; intended for small ambient crowds (~10–40 bots).
pub fn apply_ambient_crowd_separation(bots: &mut [Bot], min_dist: f32) {
    let min_dist = min_dist.max(0.4);
    let min_sq = min_dist * min_dist;
    let n = bots.len();
    for i in 0..n {
        if !bots[i].alive || !bots[i].neutral_until_attacked || bots[i].alert != AlertState::Patrol
        {
            continue;
        }
        let pi = bots[i].pos;
        let mut push = Vec3::ZERO;
        for (j, other) in bots.iter().enumerate() {
            if i == j || !other.alive {
                continue;
            }
            let d = Vec3::new(pi.x - other.pos.x, 0.0, pi.z - other.pos.z);
            let d_sq = d.length_squared();
            if d_sq >= min_sq {
                continue;
            }
            let (dir, weight) = if d_sq > 1e-4 {
                let len = d_sq.sqrt();
                (d / len, (min_dist - len) / min_dist)
            } else {
                // Deterministic tie-breaker when two NPCs start on the same pixel.
                let a = ambient_phase_for_id(bots[i].id);
                (Vec3::new(a.cos(), 0.0, a.sin()), 1.0)
            };
            push += dir * weight;
        }
        if push.length_squared() > 1e-4 {
            bots[i].ambient_lateral_nudge = push.clamp_length_max(1.0);
        }
    }
}

/// Role archetype for ambient NPCs along the North-of-Jiefangbei -> Hongyadong corridor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum CorridorNpcRole {
    /// Wide-sidewalk commuters along Zone 1 Minzu Rd.
    Commuter,
    /// Photo / architecture observers on the Art Museum forecourt.
    PhotoObserver,
    /// Browsers and short queues near Zone 2 Linjiang food stalls.
    StallBrowser,
    /// Cafe patio pairs and cliffside lookouts along Zone 3 Daijiaxiang.
    CafePair,
    /// Night-market browsers and Bayu gate funnel crowds on Zone 4 Cangbai Rd.
    MarketCrowd,
    /// Scenic walkers overlooking Qiansimen bridge and Jialing riverside.
    OverlookWalker,
}

/// Safe sidewalk/plaza anchor zone aligned with the corridor coordinates
/// (river datum, `+z` south, strictly clear of road centerlines and cliff drops).
#[derive(Clone, Copy, Debug)]
#[allow(dead_code)]
pub struct CorridorSpawnZone {
    pub id: &'static str,
    pub role: CorridorNpcRole,
    pub center_xz: (f32, f32),
    /// Unit direction along the sidewalk or promenade edge.
    pub axis_xz: (f32, f32),
    /// Safe perpendicular offset from the road centerline onto the sidewalk.
    pub lateral_offset_m: f32,
    pub half_length_m: f32,
    pub half_width_m: f32,
    /// Landmark, storefront, or scenic view to face when dwelling or idle.
    pub look_target_xz: (f32, f32),
    pub weight: f32,
    pub recommended_speed_range: (f32, f32),
}

const CQ_CORRIDOR_SPAWN_ZONES: &[CorridorSpawnZone] = &[
    // Zone 1 — Minzu Rd CBD (half_w = 15.0 m): west/east wide sidewalks.
    CorridorSpawnZone {
        id: "minzu_west_sidewalk",
        role: CorridorNpcRole::Commuter,
        center_xz: (412.0, 610.0),
        axis_xz: (0.58, -0.81),
        lateral_offset_m: -17.2,
        half_length_m: 26.0,
        half_width_m: 1.4,
        look_target_xz: (307.0, 539.4),
        weight: 1.4,
        recommended_speed_range: (0.38, 0.58),
    },
    CorridorSpawnZone {
        id: "minzu_east_sidewalk",
        role: CorridorNpcRole::Commuter,
        center_xz: (468.0, 533.0),
        axis_xz: (0.60, -0.80),
        lateral_offset_m: 17.2,
        half_length_m: 28.0,
        half_width_m: 1.4,
        look_target_xz: (499.9, 492.4),
        weight: 1.3,
        recommended_speed_range: (0.36, 0.56),
    },
    // Art Museum forecourt east of cq_hero:chongqing_art_museum (307.0, 539.4).
    CorridorSpawnZone {
        id: "art_museum_forecourt",
        role: CorridorNpcRole::PhotoObserver,
        center_xz: (336.0, 539.4),
        axis_xz: (0.0, 1.0),
        lateral_offset_m: 0.0,
        half_length_m: 12.0,
        half_width_m: 4.0,
        look_target_xz: (307.0, 539.4),
        weight: 1.5,
        recommended_speed_range: (0.0, 0.30),
    },
    // Zone 2 — Linjiang Branch Rd / Diwang Plaza (half_w = 5.0..7.0 m).
    CorridorSpawnZone {
        id: "linjiang_food_stalls",
        role: CorridorNpcRole::StallBrowser,
        center_xz: (556.0, 366.0),
        axis_xz: (-0.49, -0.87),
        lateral_offset_m: -7.4,
        half_length_m: 16.0,
        half_width_m: 1.0,
        look_target_xz: (542.0, 360.0),
        weight: 1.4,
        recommended_speed_range: (0.28, 0.42),
    },
    CorridorSpawnZone {
        id: "diwang_plaza_corner",
        role: CorridorNpcRole::StallBrowser,
        center_xz: (484.0, 304.0),
        axis_xz: (-0.97, -0.23),
        lateral_offset_m: 8.2,
        half_length_m: 14.0,
        half_width_m: 1.2,
        look_target_xz: (467.4, 297.7),
        weight: 1.1,
        recommended_speed_range: (0.26, 0.40),
    },
    // Zone 3 — Cangbai Rd West / Daijiaxiang (half_w = 7.0 m, south/cafe side away from cliff).
    CorridorSpawnZone {
        id: "daijiaxiang_cafe_lookout",
        role: CorridorNpcRole::CafePair,
        center_xz: (452.0, 252.0),
        axis_xz: (0.76, -0.65),
        lateral_offset_m: 8.8,
        half_length_m: 16.0,
        half_width_m: 1.1,
        look_target_xz: (452.0, 120.0),
        weight: 1.2,
        recommended_speed_range: (0.0, 0.34),
    },
    // Zone 4 — Cangbai Rd -> Hongyadong 11F (south shopfront side + Bayu gate funnel).
    CorridorSpawnZone {
        id: "cangbai_night_market",
        role: CorridorNpcRole::MarketCrowd,
        center_xz: (526.0, 206.0),
        axis_xz: (0.92, -0.39),
        lateral_offset_m: 8.8,
        half_length_m: 14.0,
        half_width_m: 1.2,
        look_target_xz: (544.8, 190.5),
        weight: 1.6,
        recommended_speed_range: (0.28, 0.44),
    },
    CorridorSpawnZone {
        id: "bayu_gate_funnel",
        role: CorridorNpcRole::MarketCrowd,
        center_xz: (544.8, 199.5),
        axis_xz: (0.94, -0.34),
        lateral_offset_m: 0.0,
        half_length_m: 9.0,
        half_width_m: 2.5,
        look_target_xz: (544.84, 147.37),
        weight: 1.7,
        recommended_speed_range: (0.0, 0.38),
    },
    // Overlooks — Qiansimen bridge approach & Jialing riverside.
    CorridorSpawnZone {
        id: "qiansimen_overlook",
        role: CorridorNpcRole::OverlookWalker,
        center_xz: (616.0, 174.0),
        axis_xz: (0.94, -0.34),
        lateral_offset_m: 8.6,
        half_length_m: 12.0,
        half_width_m: 1.1,
        look_target_xz: (645.5, 111.2),
        weight: 0.9,
        recommended_speed_range: (0.30, 0.46),
    },
    CorridorSpawnZone {
        id: "jiabin_riverside_promenade",
        role: CorridorNpcRole::OverlookWalker,
        center_xz: (132.0, 62.0),
        axis_xz: (1.0, 0.0),
        lateral_offset_m: 0.0,
        half_length_m: 18.0,
        half_width_m: 2.0,
        look_target_xz: (120.0, 20.0),
        weight: 0.8,
        recommended_speed_range: (0.30, 0.48),
    },
];

/// Authored safe NPC spawn zones along the Jiefangbei -> Hongyadong corridor.
#[allow(dead_code)]
pub fn cq_corridor_spawn_zones() -> &'static [CorridorSpawnZone] {
    CQ_CORRIDOR_SPAWN_ZONES
}

/// Deterministically samples a clear sidewalk/plaza spawn point, local stroll
/// route, recommended speed scale, and initial facing yaw from
/// [`cq_corridor_spawn_zones`].
///
/// The caller supplies `is_blocked_xz` (e.g. building AABB check) and lifts `y`
/// onto `geography_cq::terrain_y(x, z)`.
#[allow(dead_code)]
pub fn sample_cq_corridor_spawn(
    seed: u32,
    is_blocked_xz: impl Fn(f32, f32) -> bool,
) -> Option<(Vec3, Vec<Vec3>, f32, f32, &'static CorridorSpawnZone)> {
    let zones = cq_corridor_spawn_zones();
    let total_weight: f32 = zones.iter().map(|z| z.weight).sum();
    if zones.is_empty() || total_weight <= 0.0 {
        return None;
    }

    for attempt in 0..16u32 {
        let h = hash_u32(
            seed.wrapping_mul(0x9E37_79B9)
                .wrapping_add(attempt.wrapping_mul(0x85EB_CA6B)),
        );
        let pick = ((h & 0xFFFF) as f32 / 65535.0) * total_weight;
        let mut acc = 0.0;
        let mut zone = &zones[0];
        for z in zones {
            acc += z.weight;
            if pick <= acc {
                zone = z;
                break;
            }
        }

        let axis = glam::Vec2::new(zone.axis_xz.0, zone.axis_xz.1).normalize_or(glam::Vec2::X);
        let right = glam::Vec2::new(-axis.y, axis.x);
        let h2 = hash_u32(h ^ 0xA5A5_5A5A);
        let along = (((h2 & 0xFFFF) as f32 / 65535.0) * 2.0 - 1.0) * zone.half_length_m;
        let across = ((((h2 >> 16) & 0xFFFF) as f32 / 65535.0) * 2.0 - 1.0) * zone.half_width_m;
        let p = glam::Vec2::new(zone.center_xz.0, zone.center_xz.1)
            + axis * along
            + right * (zone.lateral_offset_m + across);

        if is_blocked_xz(p.x, p.y) {
            continue;
        }

        let spawn = Vec3::new(p.x, 0.0, p.y);
        let look = glam::Vec2::new(zone.look_target_xz.0, zone.look_target_xz.1) - p;
        let yaw = if look.length_squared() > 1e-3 {
            (-look.x).atan2(-look.y)
        } else {
            (-axis.x).atan2(-axis.y)
        };

        let (lo, hi) = zone.recommended_speed_range;
        let speed_frac =
            ((hash_u32(h2.wrapping_add(17)) & 0xFFFF) as f32 / 65535.0).clamp(0.0, 1.0);
        let speed_scale = if hi <= 0.01 {
            0.0
        } else {
            lo + (hi - lo) * speed_frac
        };

        let route = if speed_scale <= 0.01 {
            vec![spawn]
        } else {
            let mut pts = Vec::with_capacity(4);
            let span = (zone.half_length_m * 0.75).clamp(4.0, 14.0);
            let q1 = p + axis * span;
            let q2 = p + axis * span + right * zone.half_width_m.min(1.0);
            let q3 = p - axis * span;
            for cand in [p, q1, q2, q3] {
                if !is_blocked_xz(cand.x, cand.y) {
                    pts.push(Vec3::new(cand.x, 0.0, cand.y));
                }
            }
            if pts.is_empty() {
                pts.push(spawn);
            }
            pts
        };

        return Some((spawn, route, speed_scale, yaw, zone));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> HybridPhysicsWorld {
        HybridPhysicsWorld::new(1.0 / 128.0)
    }

    #[test]
    fn airborne_bot_falls_and_lands_on_world_geometry() {
        let mut world = world();
        world.add_static_box(
            Vec3::new(0.0, -0.25, 0.0),
            Vec3::new(10.0, 0.25, 10.0),
            ColliderTag {
                kind: ColliderKind::StaticWorld,
                id: 0,
                material: MaterialKind::Concrete,
            },
        );
        world.step();
        let mut bot = Bot::spawn(
            &mut world,
            1,
            String::from("AIRBORNE"),
            Team::T,
            Vec3::new(0.0, 5.0, 0.0),
            0,
        );

        for _ in 0..120 {
            bot.update(&mut world, &[], Vec3::ZERO, Vec3::ZERO, false, 1.0 / 128.0);
        }

        assert!(
            bot.pos.y.abs() < 0.01,
            "bot should land at floor level: {}",
            bot.pos.y
        );
        assert_eq!(bot.vertical_velocity, 0.0);
    }

    #[test]
    fn walking_bot_steps_onto_a_kerb_instead_of_sinking_through_the_street() {
        // The Des Voeux carriageway has a 0.2 m kerb between the roadway and the
        // sidewalk the responding crew crosses to reach the player. Before the
        // step-up allowance the ground probe rejected that ledge and the officer
        // sank ~23 m, which also broke the W1 police encounter at runtime.
        let mut world = world();
        world.add_static_box(
            Vec3::new(0.0, -0.25, 0.0),
            Vec3::new(20.0, 0.25, 20.0),
            ColliderTag {
                kind: ColliderKind::StaticWorld,
                id: 0,
                material: MaterialKind::Concrete,
            },
        );
        world.add_static_box(
            Vec3::new(0.0, 0.1, 5.0),
            Vec3::new(6.0, 0.1, 2.0),
            ColliderTag {
                kind: ColliderKind::StaticWorld,
                id: 1,
                material: MaterialKind::Concrete,
            },
        );
        world.step();
        let mut bot = Bot::spawn(
            &mut world,
            4,
            String::from("KERB"),
            Team::T,
            Vec3::new(0.0, 0.0, 0.0),
            0,
        );
        let dt = 1.0 / 128.0;
        for _ in 0..(128 * 2) {
            bot.try_step(&mut world, Vec3::Z, 2.0 * dt);
            bot.apply_gravity_and_ground(&mut world, dt);
        }
        assert!(
            bot.pos.z > 3.0 && bot.pos.z < 7.0,
            "the bot should be standing on the slab: z={}",
            bot.pos.z
        );
        assert!(
            (bot.pos.y - 0.2).abs() < 0.05,
            "the bot should step onto the 0.2 m kerb, not sink through it: y={}",
            bot.pos.y
        );
        assert_eq!(bot.vertical_velocity, 0.0);
    }

    #[test]
    fn firing_bot_plants_and_repositions_between_bursts() {
        let mut world = world();
        world.add_static_box(
            Vec3::new(0.0, -0.25, 0.0),
            Vec3::new(40.0, 0.25, 40.0),
            ColliderTag {
                kind: ColliderKind::StaticWorld,
                id: 0,
                material: MaterialKind::Concrete,
            },
        );
        world.step();
        let mut bot = Bot::spawn_with_profile(
            &mut world,
            2,
            String::from("TRIGGER"),
            Team::T,
            Vec3::new(0.0, 0.0, 0.0),
            0,
            BotProfile::Assault,
        );
        let walk = bot.profile.move_speed();
        let target = Vec3::new(0.0, 0.0, -9.0);
        let dt = 1.0 / 128.0;

        // Run until the first shot comes out.
        let mut fired = false;
        for _ in 0..512 {
            if bot
                .update(&mut world, &[], target, Vec3::ZERO, true, dt)
                .is_some()
            {
                fired = true;
                break;
            }
        }
        assert!(fired, "bot never fired at a visible target");
        assert!(bot.fire_hold_t > 0.0, "the shot must open a firing hold");

        // While firing, displacement must stay under 20% of walk speed.
        let start = bot.pos;
        for _ in 0..16 {
            bot.update(&mut world, &[], target, Vec3::ZERO, true, dt);
        }
        let seconds = 16.0 * dt;
        let moved = Vec3::new(bot.pos.x - start.x, 0.0, bot.pos.z - start.z).length() / seconds;
        assert!(
            moved <= walk * FIRE_HOLD_MOVE_CAP + 0.05,
            "moved {moved} m/s while firing (walk {walk})"
        );

        // After the hold expires the bot repositions between bursts.
        for _ in 0..96 {
            bot.update(&mut world, &[], target, Vec3::ZERO, true, dt);
        }
        let reposition_start = bot.pos;
        for _ in 0..32 {
            bot.update(&mut world, &[], target, Vec3::ZERO, true, dt);
        }
        let reposition = Vec3::new(
            bot.pos.x - reposition_start.x,
            0.0,
            bot.pos.z - reposition_start.z,
        )
        .length();
        assert!(
            reposition > 0.02,
            "bot never repositioned between bursts ({reposition} m)"
        );
    }

    #[test]
    fn hold_fire_officers_track_but_never_shoot() {
        let mut world = world();
        world.add_static_box(
            Vec3::new(0.0, -0.25, 0.0),
            Vec3::new(40.0, 0.25, 40.0),
            ColliderTag {
                kind: ColliderKind::StaticWorld,
                id: 0,
                material: MaterialKind::Concrete,
            },
        );
        world.step();
        let mut bot = Bot::spawn_with_profile(
            &mut world,
            7,
            String::from("CHALLENGE"),
            Team::T,
            Vec3::new(0.0, 0.0, 0.0),
            0,
            BotProfile::CyberSwat,
        );
        bot.set_engagement(RulesOfEngagement::HoldFire);
        let target = Vec3::new(0.0, 0.0, -9.0);
        let dt = 1.0 / 128.0;
        // Long enough for the profile's flash/frag/burst cooldowns to expire.
        for _ in 0..768 {
            assert!(
                bot.update(&mut world, &[], target, Vec3::ZERO, true, dt)
                    .is_none(),
                "a HoldFire officer released a shot"
            );
        }
        assert!(!bot.flash_pending, "a HoldFire officer queued a flashbang");
        assert!(!bot.frag_pending, "a HoldFire officer queued a frag");
        assert_eq!(bot.alert, AlertState::Combat, "the officer still tracks");
        // Switching to lethal restores the existing hostile response.
        bot.set_engagement(RulesOfEngagement::Lethal);
        let mut fired = false;
        for _ in 0..512 {
            if bot
                .update(&mut world, &[], target, Vec3::ZERO, true, dt)
                .is_some()
            {
                fired = true;
                break;
            }
        }
        assert!(fired, "the same officer never fires once lethal");
    }

    #[test]
    fn v022_character_profiles_match_their_roles() {
        let fox = BotProfile::SilverFox;
        assert!(fox.is_boss() && fox.is_silver_fox());
        assert!(fox.max_hp() >= 900.0 && fox.armor() >= 350.0);
        assert!(fox.uses_laser() && fox.throws_flash());

        let guard = BotProfile::TriadGuard;
        assert!(!guard.is_boss());
        assert!(guard.max_hp() > BotProfile::NeonDragon.max_hp());
        assert!(guard.armor() > BotProfile::NeonDragon.armor());
        assert!(guard.move_speed() < BotProfile::NeonDragon.move_speed());

        let runner = BotProfile::CyberRunner;
        assert!(runner.move_speed() > BotProfile::NeonDragon.move_speed());
        assert!(runner.armor() < BotProfile::NeonDragon.armor());
        assert!(runner.max_hp() < BotProfile::NeonDragon.max_hp());
        assert!(runner.retreat_at() > BotProfile::NeonDragon.retreat_at());
    }

    #[test]
    fn bot_height_drives_collider_and_eye_metrics() {
        let mut world = world();
        let mut bot = Bot::spawn_with_profile(
            &mut world,
            1,
            String::from("TRIAD GUARD"),
            Team::T,
            Vec3::ZERO,
            0,
            BotProfile::TriadGuard,
        );
        bot.set_height_m(2.0);
        assert!((bot.height_m - 2.0).abs() < 1e-5);
        assert!((bot.metrics.eye_y - 1.74).abs() < 1e-5);
        assert!((bot.metrics.head_center.y - 1.76).abs() < 1e-5);
        assert!(bot.metrics.body_half.y > CharacterMetrics::new(1.8).body_half.y);
        bot.sync_colliders(&mut world);
    }

    #[test]
    fn v022_character_heights_are_authored_per_variant() {
        assert!((CharacterMetrics::new(1.8).height_m - 1.8).abs() < 1e-5);
        assert!((CharacterMetrics::new(2.0).height_m - 2.0).abs() < 1e-5);
        assert!((CharacterMetrics::new(2.0).eye_y - 1.74).abs() < 1e-5);
    }

    #[test]
    fn two_metre_guard_head_box_is_hittable_at_the_raised_pivot() {
        let mut world = world();
        let mut bot = Bot::spawn_with_profile(
            &mut world,
            2,
            String::from("TRIAD GUARD"),
            Team::T,
            Vec3::ZERO,
            0,
            BotProfile::TriadGuard,
        );
        bot.set_height_m(2.0);
        bot.sync_colliders(&mut world);
        world.step();
        let origin = Vec3::new(0.0, 1.76, 6.0);
        let hit = engine_physics::cast_ray(&world, origin, Vec3::new(0.0, 0.0, -1.0), 12.0, true)
            .expect("head ray should hit the 2.0 m guard");
        assert_eq!(hit.tag.kind, ColliderKind::BotHead);
        assert!(
            (hit.pos.y - 1.76).abs() < 0.25,
            "head hit at {:.2} m, expected ~1.76 m",
            hit.pos.y
        );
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
    fn phase4a_gang_profiles_cover_their_loadouts_and_quirks() {
        let dragons = BotProfile::NeonDragon;
        let chrome = BotProfile::KowloonChrome;
        let lotus = BotProfile::BlackLotus;
        assert!(dragons.is_gang() && chrome.is_gang() && lotus.is_gang());
        assert!(!BotProfile::Assault.is_gang());
        assert_eq!(dragons.default_weapon(), WeaponKind::Mp9);
        assert_eq!(chrome.default_weapon(), WeaponKind::Ak47);
        assert_eq!(lotus.default_weapon(), WeaponKind::M4A4);

        assert!(chrome.armor() > lotus.armor() && lotus.armor() > dragons.armor());
        assert_eq!(dragons.move_speed(), 2.2);
        assert_eq!(chrome.move_speed(), 1.45);
        assert_eq!(lotus.move_speed(), 1.55);
        assert!(lotus.detect_range() > chrome.detect_range());
        assert!(dragons.move_speed() > lotus.move_speed());
        assert!(dragons.retreat_at() > chrome.retreat_at());
        assert!(dragons.throws_frag() && !dragons.throws_flash());
        assert!(lotus.throws_flash() && !lotus.throws_frag());
        assert!(lotus.uses_laser() && !chrome.uses_laser());
    }

    #[test]
    fn gang_frag_throw_is_queued_once() {
        let mut w = world();
        let mut bot = Bot::spawn(&mut w, 0, "DRAGON".to_string(), Team::T, Vec3::ZERO, 0);
        bot.profile = BotProfile::NeonDragon;
        bot.frag_pending = true;
        assert!(bot.take_frag());
        assert!(!bot.take_frag());
    }

    #[test]
    fn neutral_ronan_strolls_with_hidden_pistol_then_returns_fire_when_attacked() {
        let mut world = world();
        world.add_static_box(
            Vec3::new(0.0, -0.25, 0.0),
            Vec3::new(20.0, 0.25, 20.0),
            ColliderTag {
                kind: ColliderKind::StaticWorld,
                id: 0,
                material: MaterialKind::Concrete,
            },
        );
        world.step();
        let mut bot = Bot::spawn_with_profile(
            &mut world,
            0,
            String::from("RONAN"),
            Team::T,
            Vec3::ZERO,
            1,
            BotProfile::CyberRunner,
        );
        bot.weapon = WeaponKind::Deagle;
        bot.neutral_until_attacked = true;
        bot.hide_weapon_until_attacked = true;
        bot.patrol_speed_scale = 0.35;
        bot.patrol_route = vec![Vec3::ZERO, Vec3::new(0.0, 0.0, -10.0)];
        bot.fire_cooldown = 0.0;

        assert!(!bot.weapon_visible());
        let start = bot.pos;
        for _ in 0..64 {
            assert!(
                bot.update(
                    &mut world,
                    &[],
                    Vec3::new(0.0, 0.0, -6.0),
                    Vec3::ZERO,
                    true,
                    1.0 / 128.0,
                )
                .is_none(),
                "neutral civilian must not fire"
            );
        }
        let stroll_distance = bot.pos.distance(start);
        assert!(
            stroll_distance > 0.25 && stroll_distance < 1.25,
            "neutral stroll should be slow and continuous, moved {stroll_distance:.2} m"
        );
        assert!(bot.neutral_until_attacked);

        bot.provoke(Vec3::new(0.0, 0.0, -6.0));
        bot.fire_cooldown = 0.0;
        assert!(bot.weapon_visible());
        let shot = bot.update(
            &mut world,
            &[],
            Vec3::new(0.0, 0.0, -6.0),
            Vec3::ZERO,
            true,
            1.0 / 128.0,
        );
        assert!(shot.is_some(), "provoked Ronan should return pistol fire");
        assert_eq!(bot.weapon, WeaponKind::Deagle);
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
    fn neutral_gang_stays_passive_until_damaged() {
        let mut w = world();
        let mut bot = Bot::spawn_with_profile(
            &mut w,
            4,
            String::from("DRAGON"),
            Team::T,
            Vec3::ZERO,
            0,
            BotProfile::NeonDragon,
        );
        bot.neutral_until_attacked = true;

        assert!(!bot.hear_noise(Vec3::new(0.0, 0.0, -8.0), 40.0));
        bot.alert_from_report(Vec3::new(0.0, 0.0, -8.0));
        bot.update(
            &mut w,
            &[],
            Vec3::new(0.0, 0.0, -12.0),
            Vec3::ZERO,
            true,
            1.0 / 60.0,
        );
        assert_eq!(bot.alert, AlertState::Patrol);
        assert_eq!(bot.last_seen, None);
        assert_eq!(bot.take_report(), None);

        bot.provoke(Vec3::new(0.0, 0.0, -12.0));
        assert!(!bot.neutral_until_attacked);
        assert_eq!(bot.alert, AlertState::Combat);
        assert_eq!(bot.last_seen, Some(Vec3::new(0.0, 0.0, -12.0)));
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

    #[test]
    fn ambient_speed_jitter_is_deterministic_and_bounded() {
        let j0 = ambient_speed_jitter_for_id(0);
        assert_eq!(j0, ambient_speed_jitter_for_id(0));
        let mut saw_diff = false;
        for id in 0..32u32 {
            let j = ambient_speed_jitter_for_id(id);
            assert!(
                (0.84..=1.16).contains(&j),
                "id {id} speed jitter out of bounds: {j}"
            );
            if (j - j0).abs() > 0.01 {
                saw_diff = true;
            }
        }
        assert!(saw_diff, "speed jitter should vary across NPC IDs");
    }

    #[test]
    fn ambient_dwell_pauses_and_resumes_walking_with_smooth_yaw() {
        let mut world = world();
        world.add_static_box(
            Vec3::new(0.0, -0.25, 0.0),
            Vec3::new(30.0, 0.25, 30.0),
            ColliderTag {
                kind: ColliderKind::StaticWorld,
                id: 0,
                material: MaterialKind::Concrete,
            },
        );
        world.step();
        let mut bot = Bot::spawn_with_profile(
            &mut world,
            11,
            String::from("CROWD_DWELL"),
            Team::T,
            Vec3::ZERO,
            0,
            BotProfile::CyberRunner,
        );
        bot.neutral_until_attacked = true;
        bot.hide_weapon_until_attacked = true;
        bot.patrol_speed_scale = 0.4;
        bot.patrol_route = vec![Vec3::new(0.0, 0.0, -8.0), Vec3::new(6.0, 0.0, -8.0)];
        bot.ambient_dwell_timer = 1.0;
        bot.ambient_look_yaw = 1.2;

        let start = bot.pos;
        let start_yaw = bot.yaw;
        let dt = 1.0 / 64.0;
        for _ in 0..32 {
            bot.update(
                &mut world,
                &[],
                Vec3::new(0.0, 0.0, 10.0),
                Vec3::ZERO,
                true,
                dt,
            );
        }
        assert!(
            bot.pos.distance(start) < 0.02,
            "dwelling NPC should stay paused"
        );
        assert!(
            (bot.yaw - start_yaw).abs() > 0.2,
            "dwelling NPC should smoothly turn toward look yaw"
        );

        // Once dwell ends, the NPC resumes strolling toward the waypoint.
        for _ in 0..96 {
            bot.update(
                &mut world,
                &[],
                Vec3::new(0.0, 0.0, 10.0),
                Vec3::ZERO,
                true,
                dt,
            );
        }
        assert!(
            bot.pos.distance(start) > 0.35,
            "NPC should resume walking after dwell finishes, moved {:.2} m",
            bot.pos.distance(start)
        );
    }

    #[test]
    fn cliff_edge_guard_steers_neutral_bot_away_from_drop() {
        let mut world = world();
        // Elevated walkway from z = -2..20, sheer drop past z = -2.
        world.add_static_box(
            Vec3::new(0.0, 9.75, 9.0),
            Vec3::new(6.0, 0.25, 11.0),
            ColliderTag {
                kind: ColliderKind::StaticWorld,
                id: 0,
                material: MaterialKind::Concrete,
            },
        );
        world.step();

        let edge_pos = Vec3::new(0.0, 10.0, -1.6);
        assert!(!is_safe_from_cliff_drop(
            &world,
            edge_pos,
            -Vec3::Z,
            0.9,
            1.2
        ));
        assert!(is_safe_from_cliff_drop(&world, edge_pos, Vec3::Z, 0.9, 1.2));

        let mut bot = Bot::spawn(
            &mut world,
            19,
            String::from("CROWD_CLIFF"),
            Team::T,
            edge_pos,
            0,
        );
        bot.neutral_until_attacked = true;
        let stepped = bot.try_step_ambient(&mut world, -Vec3::Z, 0.4);
        if let Some(d) = stepped {
            assert!(
                d.z > -0.9,
                "cliff guard should deflect away from sheer drop, got {d:?}"
            );
        }
        assert!(
            bot.pos.z > -2.0,
            "bot stepped past cliff edge: {}",
            bot.pos.z
        );
    }

    #[test]
    fn crowd_separation_nudges_overlapping_neutral_bots_apart() {
        let mut world = world();
        let mut a = Bot::spawn(
            &mut world,
            1,
            String::from("CROWD_A"),
            Team::T,
            Vec3::ZERO,
            0,
        );
        let mut b = Bot::spawn(
            &mut world,
            2,
            String::from("CROWD_B"),
            Team::T,
            Vec3::new(0.4, 0.0, 0.0),
            0,
        );
        let mut hostile = Bot::spawn(
            &mut world,
            3,
            String::from("HOSTILE"),
            Team::T,
            Vec3::new(0.2, 0.0, 0.0),
            0,
        );
        a.neutral_until_attacked = true;
        b.neutral_until_attacked = true;
        hostile.neutral_until_attacked = false;

        let mut crowd = vec![a, b, hostile];
        apply_ambient_crowd_separation(&mut crowd, 1.4);
        assert!(crowd[0].ambient_lateral_nudge.length_squared() > 0.01);
        assert!(crowd[1].ambient_lateral_nudge.length_squared() > 0.01);
        assert_eq!(crowd[2].ambient_lateral_nudge, Vec3::ZERO);
    }

    #[test]
    fn cq_corridor_spawn_zones_cover_anchors_and_avoid_blocks() {
        let zones = cq_corridor_spawn_zones();
        assert!(zones.len() >= 8);
        for z in zones {
            assert!(
                (100.0..=660.0).contains(&z.center_xz.0) && (40.0..=690.0).contains(&z.center_xz.1),
                "zone {} outside corridor bounds: {:?}",
                z.id,
                z.center_xz
            );
            assert!(z.weight > 0.0);
        }
        // Deterministically returns a valid clear spawn point.
        let s1 = sample_cq_corridor_spawn(42, |_x, _z| false).expect("spawn expected");
        let s2 = sample_cq_corridor_spawn(42, |_x, _z| false).expect("spawn expected");
        assert_eq!(s1.0, s2.0);
        assert_eq!(s1.4.id, s2.4.id);

        // Verify returned yaw follows Bot's (-x).atan2(-z) forward convention.
        let forward = glam::Vec2::new(-s1.3.sin(), -s1.3.cos());
        let to_target = (glam::Vec2::new(s1.4.look_target_xz.0, s1.4.look_target_xz.1)
            - glam::Vec2::new(s1.0.x, s1.0.z))
        .normalize_or_zero();
        if to_target.length_squared() > 0.5 {
            assert!(
                forward.dot(to_target) > 0.99,
                "spawn yaw should face look_target_xz (dot={:.3})",
                forward.dot(to_target)
            );
        }

        // When everything is blocked, gracefully returns None.
        assert!(sample_cq_corridor_spawn(7, |_x, _z| true).is_none());
    }

    #[test]
    fn foot_grounding_tracks_flat_sloped_and_stair_surfaces_within_8cm() {
        let mut world = world();
        let tag = |id| ColliderTag {
            kind: ColliderKind::StaticWorld,
            id,
            material: MaterialKind::Concrete,
        };
        // Flat plaza segment (x = -4..4, y = 0.0)
        world.add_static_box(
            Vec3::new(0.0, -0.25, 0.0),
            Vec3::new(4.0, 0.25, 6.0),
            tag(1),
        );
        // Upward stair flight (x = 4..10, 0.18 m risers every 1.0 m)
        for step in 0..6 {
            let sy = (step + 1) as f32 * 0.18;
            let sx = 4.5 + step as f32;
            world.add_static_box(
                Vec3::new(sx, sy - 0.25, 0.0),
                Vec3::new(0.5, 0.25, 6.0),
                tag(10 + step),
            );
        }
        // Downward stair flight (x = 10..16, 0.18 m drops every 1.0 m)
        for step in 0..6 {
            let sy = (5 - step) as f32 * 0.18;
            let sx = 10.5 + step as f32;
            world.add_static_box(
                Vec3::new(sx, sy - 0.25, 0.0),
                Vec3::new(0.5, 0.25, 6.0),
                tag(20 + step),
            );
        }
        world.step();

        let expected_y = |x: f32| -> f32 {
            if x < 4.0 {
                0.0
            } else if x < 10.0 {
                let step = (x - 4.0).floor().clamp(0.0, 5.0);
                (step + 1.0) * 0.18
            } else {
                let step = (x - 10.0).floor().clamp(0.0, 5.0);
                (5.0 - step) * 0.18
            }
        };

        // 1. Spawn grounding across flat and stair-stepped samples
        for i in 0..15 {
            let x = i as f32 + 0.5;
            let surf = expected_y(x);
            let resolved = Bot::resolve_spawn_ground_y(&world, x, 0.0, surf - 0.12);
            assert!(
                (resolved - surf).abs() <= 0.08,
                "spawn at x={x} resolved={resolved:.3} expected={surf:.3}"
            );
        }

        // 2. Walking bot stays within 0.08 m of flat, ascending, and descending stairs
        let mut bot = Bot::spawn(
            &mut world,
            77,
            String::from("STAIRS"),
            Team::T,
            Vec3::new(1.0, 0.0, 0.0),
            0,
        );
        let dt = 1.0 / 60.0;
        let speed = 1.8;
        for _ in 0..480 {
            bot.pos.x += speed * dt;
            bot.apply_gravity_and_ground(&mut world, dt);
            let surf = expected_y(bot.pos.x);
            let err = (bot.pos.y - surf).abs();
            assert!(
                err <= 0.08,
                "foot error too large at x={:.2}: foot_y={:.3} surf_y={:.3} err={:.3}",
                bot.pos.x,
                bot.pos.y,
                surf,
                err
            );
            if bot.pos.x >= 15.2 {
                break;
            }
        }

        // 3. Sloped ground samples via pure snap_foot_to_surface helper
        let mut prev_y = 10.0;
        for i in 1..=20 {
            let surf = 10.0 + i as f32 * 0.08; // ~16% uphill Chongqing grade
            let (y, vy) = Bot::snap_foot_to_surface(
                prev_y,
                prev_y,
                0.0,
                surf,
                0.92,
                Bot::STEP_UP_M,
                Bot::STEP_DOWN_M,
            )
            .expect("uphill slope should snap");
            assert!((y - surf).abs() <= 0.08 && vy == 0.0);
            prev_y = y;
        }
        for i in 1..=20 {
            let surf = prev_y - 0.10; // ~20% downhill grade
            let (y, vy) = Bot::snap_foot_to_surface(
                prev_y,
                prev_y,
                -0.3,
                surf,
                0.90,
                Bot::STEP_UP_M,
                Bot::STEP_DOWN_M,
            )
            .expect("downhill slope should snap");
            assert!((y - surf).abs() <= 0.08 && vy == 0.0);
            prev_y = y;
        }
    }

    #[test]
    fn foot_grounding_rejects_overhead_awnings_and_steep_walls() {
        let mut world = world();
        let tag = |id| ColliderTag {
            kind: ColliderKind::StaticWorld,
            id,
            material: MaterialKind::Concrete,
        };
        // Sidewalk floor at y = 2.0
        world.add_static_box(Vec3::new(0.0, 1.75, 0.0), Vec3::new(6.0, 0.25, 6.0), tag(1));
        // Overhead awning at y = 4.6 (2.6 m above sidewalk)
        world.add_static_box(Vec3::new(0.0, 4.70, 0.0), Vec3::new(3.0, 0.10, 3.0), tag(2));
        world.step();

        let y = Bot::resolve_spawn_ground_y(&world, 0.0, 0.0, 2.0);
        assert!(
            (y - 2.0).abs() <= 0.02,
            "should land on sidewalk below awning, got {y:.3}"
        );

        // Pure helper rejects overhead hits & near-vertical walls
        assert!(
            Bot::snap_foot_to_surface(2.0, 2.0, -0.1, 4.6, 1.0, Bot::STEP_UP_M, Bot::STEP_DOWN_M)
                .is_none()
        );
        assert!(
            Bot::snap_foot_to_surface(2.0, 2.0, -0.1, 2.0, 0.1, Bot::STEP_UP_M, Bot::STEP_DOWN_M)
                .is_none()
        );
        assert!(
            Bot::snap_foot_to_surface(2.0, 2.0, 2.5, 2.0, 1.0, Bot::STEP_UP_M, Bot::STEP_DOWN_M)
                .is_none()
        );
    }

    #[test]
    fn respawn_resets_velocity_and_prev_pos_without_spike() {
        let mut world = world();
        world.add_static_box(
            Vec3::new(100.0, 11.75, 100.0),
            Vec3::new(8.0, 0.25, 8.0),
            ColliderTag {
                kind: ColliderKind::StaticWorld,
                id: 1,
                material: MaterialKind::Concrete,
            },
        );
        world.step();
        let mut bot = Bot::spawn(
            &mut world,
            88,
            String::from("RECYCLE"),
            Team::T,
            Vec3::ZERO,
            0,
        );
        bot.vel = Vec3::new(5.0, 0.0, -3.0);
        bot.respawn(&mut world, Vec3::new(100.0, 12.0, 100.0));
        assert_eq!(bot.vel, Vec3::ZERO);
        bot.update(&mut world, &[], Vec3::ZERO, Vec3::ZERO, false, 1.0 / 60.0);
        assert!(
            bot.vel.length() < 5.0,
            "respawn must not spike velocity from stale prev_pos: vel={:?}",
            bot.vel
        );
    }

    #[test]
    fn corridor_spawn_samples_populate_north_of_jiefangbei() {
        let mut north_hits = 0usize;
        let mut unique_zones = std::collections::HashSet::new();
        for seed in 0..48u32 {
            let (pos, route, _spd, _yaw, zone) = sample_cq_corridor_spawn(seed * 31 + 7, |x, z| {
                // Reject a synthetic building block in Minzu Rd
                (400.0..=408.0).contains(&x) && (600.0..=608.0).contains(&z)
            })
            .expect("should find clear corridor spawn");
            assert!(!route.is_empty());
            assert!(!((400.0..=408.0).contains(&pos.x) && (600.0..=608.0).contains(&pos.z)));
            if pos.z < 640.0 {
                north_hits += 1;
            }
            unique_zones.insert(zone.id);
        }
        assert!(
            north_hits >= 40,
            "expected dense spawns north of Jiefangbei, got {north_hits}/48"
        );
        assert!(
            unique_zones.len() >= 6,
            "expected diverse corridor zones, got {}",
            unique_zones.len()
        );
    }
}
