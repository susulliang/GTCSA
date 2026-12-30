use crate::weapons::{WeaponInstance, WeaponKind};
use engine_physics::{CsPlayerController, HybridPhysicsWorld, cast_ray};
use glam::{Mat4, Vec3};

/// Hit regions used by the v0.2.1 damage model. Arms and legs are tracked
/// separately so a single broken limb can slow the player without killing them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyPart {
    Head,
    Thorax,
    Stomach,
    LeftArm,
    RightArm,
    LeftLeg,
    RightLeg,
}

impl BodyPart {
    pub const ALL: [BodyPart; 7] = [
        Self::Head,
        Self::Thorax,
        Self::Stomach,
        Self::LeftArm,
        Self::RightArm,
        Self::LeftLeg,
        Self::RightLeg,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Head => "HEAD",
            Self::Thorax => "THORAX",
            Self::Stomach => "STOMACH",
            Self::LeftArm => "L.ARM",
            Self::RightArm => "R.ARM",
            Self::LeftLeg => "L.LEG",
            Self::RightLeg => "R.LEG",
        }
    }

    pub const fn is_leg(self) -> bool {
        matches!(self, Self::LeftLeg | Self::RightLeg)
    }

    pub const fn is_limb(self) -> bool {
        matches!(
            self,
            Self::LeftArm | Self::RightArm | Self::LeftLeg | Self::RightLeg
        )
    }

    pub const fn is_vital(self) -> bool {
        matches!(self, Self::Head | Self::Thorax | Self::Stomach)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PartHealth {
    pub hp: f32,
    pub max: f32,
}

impl PartHealth {
    pub fn new(max: f32) -> Self {
        Self { hp: max, max }
    }

    pub fn frac(&self) -> f32 {
        if self.max <= 0.0 {
            0.0
        } else {
            (self.hp / self.max).clamp(0.0, 1.0)
        }
    }

    pub fn damage(&mut self, amount: f32) -> f32 {
        let before = self.hp;
        self.hp = (self.hp - amount.max(0.0)).max(0.0);
        before - self.hp
    }
}

/// Seven-part health pool. Vital parts (head/thorax/stomach) drive the 0-100
/// HP readout; limbs only maim, bleed and slow the player.
pub struct BodyHealth {
    parts: [PartHealth; 7],
}

impl Default for BodyHealth {
    fn default() -> Self {
        Self::new()
    }
}

impl BodyHealth {
    pub fn new() -> Self {
        Self::new_scaled(1.0)
    }

    fn new_scaled(scale: f32) -> Self {
        let scale = scale.max(1.0);
        Self {
            parts: [
                PartHealth::new(35.0 * scale), // head
                PartHealth::new(85.0 * scale), // thorax
                PartHealth::new(55.0 * scale), // stomach
                PartHealth::new(30.0 * scale), // left arm
                PartHealth::new(30.0 * scale), // right arm
                PartHealth::new(40.0 * scale), // left leg
                PartHealth::new(40.0 * scale), // right leg
            ],
        }
    }

    fn index(part: BodyPart) -> usize {
        part as usize
    }

    pub fn get(&self, part: BodyPart) -> PartHealth {
        self.parts[Self::index(part)]
    }

    pub fn get_mut(&mut self, part: BodyPart) -> &mut PartHealth {
        &mut self.parts[Self::index(part)]
    }

    pub fn vital_frac(&self) -> f32 {
        0.55 * self.get(BodyPart::Thorax).frac()
            + 0.30 * self.get(BodyPart::Head).frac()
            + 0.15 * self.get(BodyPart::Stomach).frac()
    }

    pub fn critical(&self) -> bool {
        self.get(BodyPart::Head).hp <= 0.0 || self.get(BodyPart::Thorax).hp <= 0.0
    }

    /// Average integrity of the two legs, used for the limp multiplier.
    pub fn leg_frac(&self) -> f32 {
        (self.get(BodyPart::LeftLeg).frac() + self.get(BodyPart::RightLeg).frac()) * 0.5
    }

    /// Arm integrity steadies (or destabilises) recoil and spread.
    pub fn arm_frac(&self) -> f32 {
        (self.get(BodyPart::LeftArm).frac() + self.get(BodyPart::RightArm).frac()) * 0.5
    }

    /// Sums the HUD rows (arms and legs are paired) and returns 0..1 fill.
    pub fn hud_rows(&self) -> [f32; 5] {
        let arms = (self.get(BodyPart::LeftArm).frac() + self.get(BodyPart::RightArm).frac()) * 0.5;
        let legs = self.leg_frac();
        [
            self.get(BodyPart::Head).frac(),
            self.get(BodyPart::Thorax).frac(),
            self.get(BodyPart::Stomach).frac(),
            arms,
            legs,
        ]
    }

    pub fn heal(&mut self, amount: f32) {
        let mut left = amount.max(0.0);
        for part in BodyPart::ALL {
            if left <= 0.0 {
                break;
            }
            let p = self.get_mut(part);
            let missing = (p.max - p.hp).max(0.0);
            let add = missing.min(left);
            p.hp += add;
            left -= add;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MedResult {
    Bandaged,
    Splinted,
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraMode {
    ThirdPersonMed,
    ThirdPersonClose,
    ThirdPersonFar,
    FirstPerson,
}

impl CameraMode {
    pub fn next(self) -> Self {
        match self {
            Self::ThirdPersonMed => Self::ThirdPersonClose,
            Self::ThirdPersonClose => Self::ThirdPersonFar,
            Self::ThirdPersonFar => Self::FirstPerson,
            Self::FirstPerson => Self::ThirdPersonMed,
        }
    }

    pub fn base_distance(self) -> f32 {
        match self {
            Self::ThirdPersonClose => 1.55,
            Self::ThirdPersonMed => 2.10,
            Self::ThirdPersonFar => 2.95,
            Self::FirstPerson => 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct HitmarkerState {
    pub timer: f32,
    pub headshot: bool,
    pub armored: bool,
    pub killed: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct DamageIndicator {
    pub source_pos: Vec3,
    pub timer: f32,
}

pub struct LocalPlayer {
    pub controller: CsPlayerController,
    pub yaw: f32,
    pub pitch: f32,
    pub body_yaw: f32,
    pub camera_mode: CameraMode,
    pub aiming: bool,
    pub aim_blend: f32,
    pub bullet_time_blend: f32,
    pub combat_timer: f32,
    pub cam_dist_smooth: f32,
    pub last_hand_pos: Vec3,
    pub hp: f32,
    pub max_hp: f32,
    pub armor: f32,
    /// Armour ceiling for the current mode (100 in every mode except GTA).
    pub max_armor: f32,
    pub has_helmet: bool,
    pub money: i32,
    pub kills: u32,
    pub deaths: u32,
    pub slots: [Option<WeaponInstance>; 4], // 0: Primary, 1: Pistol, 2: RPG-7, 3: Utility
    pub active_slot: usize,
    pub recoil_pitch: f32,
    pub recoil_yaw: f32,
    pub viewmodel_kick: f32,
    pub walk_phase: f32,
    pub scoped: bool,
    pub flash_alpha: f32,
    pub damage_vignette: f32,
    pub screen_shake: f32,
    pub hitmarker: Option<HitmarkerState>,
    pub damage_arcs: Vec<DamageIndicator>,
    /// v0.2.1 localized health model.
    pub body: BodyHealth,
    pub bleed_stacks: u8,
    pub bleed_timer: f32,
    pub leg_fractured: bool,
    pub painkiller_timer: f32,
    pub bandages: u8,
    pub splints: u8,
    pub armor_durability: f32,
    pub helmet_integrity: f32,
    pub tinnitus_timer: f32,
    pub last_hit_part: Option<BodyPart>,
    pub med_timer: f32,
    /// GTA-style shoulder-bump stagger/rebalance state when colliding with an NPC.
    pub bump_timer: f32,
    pub bump_dir: Vec3,
    pub bump_strength: f32,
    hit_seq: u32,
}

impl LocalPlayer {
    pub fn new(spawn: Vec3) -> Self {
        Self {
            controller: CsPlayerController::new(spawn),
            yaw: 0.0,
            pitch: 0.0,
            body_yaw: std::f32::consts::PI,
            camera_mode: CameraMode::ThirdPersonMed,
            aiming: false,
            aim_blend: 0.0,
            bullet_time_blend: 0.0,
            combat_timer: 0.0,
            cam_dist_smooth: CameraMode::ThirdPersonMed.base_distance(),
            last_hand_pos: spawn + Vec3::Y * 1.35,
            hp: 100.0,
            max_hp: 100.0,
            armor: 100.0,
            max_armor: 100.0,
            has_helmet: true,
            money: 4500,
            kills: 0,
            deaths: 0,
            slots: [
                Some(WeaponInstance::new(WeaponKind::Ak47)),
                Some(WeaponInstance::new(WeaponKind::Deagle)),
                Some(WeaponInstance::new(WeaponKind::RocketLauncher)),
                Some(WeaponInstance::new(WeaponKind::HeGrenade)),
            ],
            active_slot: 0,
            recoil_pitch: 0.0,
            recoil_yaw: 0.0,
            viewmodel_kick: 0.0,
            walk_phase: 0.0,
            scoped: false,
            flash_alpha: 0.0,
            damage_vignette: 0.0,
            screen_shake: 0.0,
            hitmarker: None,
            damage_arcs: Vec::new(),
            body: BodyHealth::new(),
            bleed_stacks: 0,
            bleed_timer: 0.0,
            leg_fractured: false,
            painkiller_timer: 0.0,
            bandages: 2,
            splints: 1,
            armor_durability: 1.0,
            helmet_integrity: 1.0,
            tinnitus_timer: 0.0,
            last_hit_part: None,
            med_timer: 0.0,
            bump_timer: 0.0,
            bump_dir: Vec3::ZERO,
            bump_strength: 0.0,
            hit_seq: 0,
        }
    }

    pub fn respawn(&mut self, spawn: Vec3) {
        self.controller = CsPlayerController::new(spawn);
        self.body = BodyHealth::new_scaled(self.max_hp / 100.0);
        self.hp = self.max_hp;
        self.armor = self.max_armor;
        self.has_helmet = true;
        self.armor_durability = 1.0;
        self.helmet_integrity = 1.0;
        self.bleed_stacks = 0;
        self.bleed_timer = 0.0;
        self.leg_fractured = false;
        self.painkiller_timer = 0.0;
        self.bandages = 2;
        self.splints = 1;
        self.tinnitus_timer = 0.0;
        self.med_timer = 0.0;
        self.last_hit_part = None;
        self.recoil_pitch = 0.0;
        self.recoil_yaw = 0.0;
        self.flash_alpha = 0.0;
        self.damage_vignette = 0.0;
        self.scoped = false;
        self.aiming = false;
        self.aim_blend = 0.0;
        self.combat_timer = 0.0;
        self.last_hand_pos = spawn + Vec3::Y * 1.35;
        for w in self.slots.iter_mut().flatten() {
            let mag = w.effective_mag_size();
            w.ammo_in_mag = mag;
            w.reserve = mag * 3;
            w.reload_timer = 0.0;
            w.cooldown = 0.0;
            w.heat = 0.0;
            w.jammed = false;
            w.jam_timer = 0.0;
            w.burst_left = 0;
            w.reload_stage = 0;
            w.mag_inspect = 0.0;
        }
    }

    pub fn set_max_hp(&mut self, max_hp: f32) {
        self.max_hp = max_hp.max(100.0);
        self.body = BodyHealth::new_scaled(self.max_hp / 100.0);
        self.sync_hp();
    }

    /// Sets the armour ceiling, mirroring [`LocalPlayer::set_max_hp`]: the
    /// floor is the 100 baseline and the plate refills to the new ceiling.
    pub fn set_max_armor(&mut self, max_armor: f32) {
        self.max_armor = max_armor.max(100.0);
        self.armor = self.max_armor;
    }

    /// Fraction of the live HP ceiling (mode-aware HUD bar).
    pub fn hp_frac(&self) -> f32 {
        (self.hp / self.max_hp.max(1.0)).clamp(0.0, 1.0)
    }

    /// Fraction of the live armour ceiling (mode-aware HUD bar).
    pub fn armor_frac(&self) -> f32 {
        (self.armor / self.max_armor.max(1.0)).clamp(0.0, 1.0)
    }

    pub fn active_weapon(&self) -> Option<&WeaponInstance> {
        self.slots.get(self.active_slot)?.as_ref()
    }

    pub fn active_weapon_mut(&mut self) -> Option<&mut WeaponInstance> {
        self.slots.get_mut(self.active_slot)?.as_mut()
    }

    pub fn forward(&self) -> Vec3 {
        let p = self.pitch + self.recoil_pitch;
        let y = self.yaw + self.recoil_yaw;
        Vec3::new(-y.sin() * p.cos(), p.sin(), -y.cos() * p.cos()).normalize()
    }

    pub fn right(&self) -> Vec3 {
        let y = self.yaw + self.recoil_yaw;
        Vec3::new(y.cos(), 0.0, -y.sin()).normalize()
    }

    /// Computes collision-checked over-the-shoulder GTA 3rd-person camera `(pos, view_matrix, cam_fwd)`.
    pub fn third_person_camera(&self, physics: &HybridPhysicsWorld) -> (Vec3, Mat4, Vec3) {
        let shake = if self.screen_shake > 0.001 {
            Vec3::new(
                (self.walk_phase * 31.0).sin(),
                (self.walk_phase * 47.0).cos(),
                0.0,
            ) * (self.screen_shake * 0.08)
        } else {
            Vec3::ZERO
        };
        let cam_fwd = self.forward();
        let cam_right = self.right();
        let shoulder_x = 0.40 + self.aim_blend * 0.10;
        let pivot_y = 1.56 - self.controller.crouch_t * 0.34;
        let pivot = self.controller.pos + Vec3::Y * pivot_y + cam_right * shoulder_x + shake;

        let to_cam = -cam_fwd;
        let max_dist = self.cam_dist_smooth.max(0.6);
        let safe_dist = if let Some(hit) = cast_ray(physics, pivot, to_cam, max_dist, true) {
            (hit.distance - 0.22).clamp(0.45, max_dist)
        } else {
            max_dist
        };
        let cam_pos = pivot + to_cam * safe_dist;
        let view = glam::camera::rh::view::look_at_mat4(cam_pos, cam_pos + cam_fwd, Vec3::Y);
        (cam_pos, view, cam_fwd)
    }

    pub fn view_matrix(&self) -> Mat4 {
        let shake = if self.screen_shake > 0.001 {
            Vec3::new(
                (self.walk_phase * 31.0).sin(),
                (self.walk_phase * 47.0).cos(),
                0.0,
            ) * (self.screen_shake * 0.08)
        } else {
            Vec3::ZERO
        };
        let eye = self.controller.eye_pos() + shake;
        glam::camera::rh::view::look_at_mat4(eye, eye + self.forward(), Vec3::Y)
    }

    pub fn take_damage(&mut self, dmg: f32, source_pos: Vec3) {
        // Explosions wash over the stomach and legs; heavy blasts can break a leg.
        self.apply_hit(dmg, source_pos, BodyPart::Stomach, 0.6);
        if dmg > 35.0 {
            let leg = if dmg > 60.0 {
                BodyPart::LeftLeg
            } else {
                BodyPart::RightLeg
            };
            self.body.get_mut(leg).damage(dmg * 0.35);
            if self.body.get(leg).frac() < 0.35 {
                self.leg_fractured = true;
            }
            self.sync_hp();
        }
    }

    pub fn take_damage_hit(&mut self, dmg: f32, source_pos: Vec3, headshot: bool) {
        let part = if headshot {
            BodyPart::Head
        } else {
            BodyPart::Thorax
        };
        self.apply_hit(dmg, source_pos, part, 0.5);
    }

    /// Localized bullet/explosion damage. `armor_pen` 0..1 scales how much of
    /// the plate is bypassed and how quickly its durability wears down.
    pub fn apply_hit(
        &mut self,
        dmg: f32,
        source_pos: Vec3,
        part: BodyPart,
        armor_pen: f32,
    ) -> bool {
        if self.hp <= 0.0 || dmg <= 0.0 {
            return self.hp <= 0.0;
        }
        let head = part == BodyPart::Head;
        let armored = if head {
            self.has_helmet && self.helmet_integrity > 0.0
        } else if part.is_vital() {
            self.armor > 0.0 && self.armor_durability > 0.0
        } else {
            self.armor > 0.0 && self.armor_durability > 0.10
        };
        let base_red = if head {
            0.35
        } else if part.is_vital() {
            0.50
        } else {
            0.18
        };
        let pen = armor_pen.clamp(0.0, 1.0);
        let reduction = if armored {
            base_red * (1.0 - pen * 0.75)
        } else {
            0.0
        };
        let absorbed = dmg * reduction;
        if armored {
            // Penetrating rounds chew through plates much faster than ball ammo.
            let wear = (dmg / 60.0) * (0.5 + pen * 1.8);
            if head {
                self.helmet_integrity = (self.helmet_integrity - wear * 1.4).max(0.0);
                if self.helmet_integrity <= 0.0 {
                    self.has_helmet = false;
                }
            } else {
                self.armor_durability = (self.armor_durability - wear).max(0.0);
                self.armor = (self.armor - absorbed * 0.45).max(0.0);
            }
        }
        let applied = (dmg - absorbed).max(0.0);
        let part_damage = if part.is_limb() {
            applied * 0.85
        } else {
            applied
        };
        self.body.get_mut(part).damage(part_damage);
        if (part.is_limb() || part == BodyPart::Stomach) && part_damage > 4.0 {
            self.bleed_stacks = (self.bleed_stacks + 1).min(3);
        }
        if part.is_leg() && self.body.get(part).frac() < 0.35 {
            self.leg_fractured = true;
        }
        self.sync_hp();
        self.damage_vignette = (self.damage_vignette + 0.65).min(1.0);
        self.screen_shake = (self.screen_shake + 0.35).min(1.0);
        self.last_hit_part = Some(part);
        self.damage_arcs.push(DamageIndicator {
            source_pos,
            timer: 1.4,
        });
        self.hp <= 0.0
    }

    /// Deterministic helmet ricochet: every fourth qualifying head hit glances
    /// off the helmet with no health damage, but leaves ringing ears.
    pub fn try_helmet_ricochet(&mut self, armor_pen: f32) -> bool {
        if !self.has_helmet || self.helmet_integrity <= 0.15 || armor_pen >= 0.9 {
            return false;
        }
        self.hit_seq = self.hit_seq.wrapping_add(1);
        if self.hit_seq % 4 == 0 {
            self.helmet_integrity = (self.helmet_integrity - 0.12).max(0.0);
            self.tinnitus_timer = self.tinnitus_timer.max(3.0);
            if self.helmet_integrity <= 0.0 {
                self.has_helmet = false;
            }
            return true;
        }
        false
    }

    pub fn heal(&mut self, amount: f32) {
        self.body.heal(amount);
        self.sync_hp();
    }

    pub fn sync_hp(&mut self) {
        self.hp = (self.max_hp * self.body.vital_frac()).max(0.0);
        if self.body.critical() {
            self.hp = 0.0;
        }
    }

    /// Movement multiplier handed to the physics controller: a fractured leg
    /// limps, painkillers partially mask it.
    pub fn injury_scale(&self) -> f32 {
        let mut scale = 0.55 + 0.45 * self.body.leg_frac();
        if self.leg_fractured {
            scale *= 0.80;
        }
        if self.painkiller_timer > 0.0 {
            scale = scale.max(0.82);
        }
        scale.clamp(0.35, 1.0)
    }

    pub fn arm_recoil_scale(&self) -> f32 {
        1.0 + (1.0 - self.body.arm_frac()) * 0.6
    }

    pub fn arm_spread_scale(&self) -> f32 {
        1.0 + (1.0 - self.body.arm_frac()) * 0.8
    }

    pub fn is_bleeding(&self) -> bool {
        self.bleed_stacks > 0
    }

    /// [5] quick medical: bandage the worst bleed.
    pub fn use_bandage(&mut self) -> MedResult {
        if self.bleed_stacks == 0 || self.bandages == 0 || self.med_timer > 0.0 {
            return MedResult::Nothing;
        }
        self.bandages -= 1;
        self.bleed_stacks = 0;
        self.bleed_timer = 0.0;
        self.med_timer = 0.8;
        MedResult::Bandaged
    }

    /// [6] quick medical: splint a broken leg for painkillers for a while.
    pub fn use_splint(&mut self) -> MedResult {
        if self.splints == 0 || self.med_timer > 0.0 {
            return MedResult::Nothing;
        }
        if !self.leg_fractured {
            return MedResult::Nothing;
        }
        self.splints -= 1;
        self.leg_fractured = false;
        self.painkiller_timer = self.painkiller_timer.max(25.0);
        self.body.get_mut(BodyPart::LeftLeg).hp =
            (self.body.get(BodyPart::LeftLeg).hp + 12.0).min(40.0);
        self.body.get_mut(BodyPart::RightLeg).hp =
            (self.body.get(BodyPart::RightLeg).hp + 12.0).min(40.0);
        self.med_timer = 1.4;
        self.sync_hp();
        MedResult::Splinted
    }

    /// Bleed drain, painkiller/medical/tinnitus timers. Called once per sim step.
    pub fn tick_medical(&mut self, dt: f32) {
        self.med_timer = (self.med_timer - dt).max(0.0);
        self.tinnitus_timer = (self.tinnitus_timer - dt).max(0.0);
        self.painkiller_timer = (self.painkiller_timer - dt).max(0.0);
        if self.bleed_stacks > 0 && self.hp > 0.0 {
            self.bleed_timer += dt;
            if self.bleed_timer >= 1.0 {
                self.bleed_timer -= 1.0;
                let dmg = 0.55 * self.bleed_stacks as f32;
                self.body.get_mut(BodyPart::Stomach).damage(dmg * 0.5);
                self.body.get_mut(BodyPart::Thorax).damage(dmg * 0.5);
                self.sync_hp();
                self.damage_vignette = (self.damage_vignette + 0.10).min(1.0);
            }
        }
    }
}

/// Approximate segment-vs-body-part test for incoming bullets. Parts are
/// ordered most lethal first so a head hit is never stolen by the thorax shell.
pub fn local_hit_part(prev: Vec3, next: Vec3, feet: Vec3, crouch_t: f32) -> Option<BodyPart> {
    let crouch = crouch_t.clamp(0.0, 1.0);
    let candidates = [
        (
            BodyPart::Head,
            feet + Vec3::Y * (1.56 - crouch * 0.40),
            0.20,
        ),
        (
            BodyPart::Thorax,
            feet + Vec3::Y * (1.22 - crouch * 0.30),
            0.30,
        ),
        (
            BodyPart::Stomach,
            feet + Vec3::Y * (0.95 - crouch * 0.22),
            0.28,
        ),
        (
            BodyPart::LeftArm,
            feet + Vec3::new(-0.33, 1.15 - crouch * 0.28, 0.0),
            0.15,
        ),
        (
            BodyPart::RightArm,
            feet + Vec3::new(0.33, 1.15 - crouch * 0.28, 0.0),
            0.15,
        ),
        (
            BodyPart::LeftLeg,
            feet + Vec3::new(-0.15, 0.58 - crouch * 0.10, 0.0),
            0.20,
        ),
        (
            BodyPart::RightLeg,
            feet + Vec3::new(0.15, 0.58 - crouch * 0.10, 0.0),
            0.20,
        ),
    ];
    candidates.into_iter().find_map(|(part, center, radius)| {
        segment_hits_sphere(prev, next, center, radius).then_some(part)
    })
}

fn segment_hits_sphere(a: Vec3, b: Vec3, center: Vec3, radius: f32) -> bool {
    let ab = b - a;
    let len2 = ab.length_squared().max(1e-6);
    let t = ((center - a).dot(ab) / len2).clamp(0.0, 1.0);
    (a + ab * t).distance_squared(center) <= radius * radius
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_player() -> LocalPlayer {
        LocalPlayer::new(Vec3::ZERO)
    }

    #[test]
    fn part_selection_orders_head_before_body() {
        let feet = Vec3::ZERO;
        assert_eq!(
            local_hit_part(
                Vec3::new(0.0, 1.56, -5.0),
                Vec3::new(0.0, 1.56, 5.0),
                feet,
                0.0
            ),
            Some(BodyPart::Head)
        );
        assert_eq!(
            local_hit_part(
                Vec3::new(0.0, 1.22, -5.0),
                Vec3::new(0.0, 1.22, 5.0),
                feet,
                0.0
            ),
            Some(BodyPart::Thorax)
        );
        assert_eq!(
            local_hit_part(
                Vec3::new(0.0, 0.6, -3.0),
                Vec3::new(0.0, 0.6, 3.0),
                feet,
                0.0
            ),
            Some(BodyPart::LeftLeg)
        );
    }

    #[test]
    fn legs_and_arms_have_localized_health() {
        let mut p = test_player();
        p.apply_hit(45.0, Vec3::X, BodyPart::LeftLeg, 0.2);
        assert!(p.body.get(BodyPart::LeftLeg).frac() < 0.5);
        assert!(p.body.get(BodyPart::Head).frac() > 0.99);
        assert!((p.hp - 100.0).abs() < 1e-3);
        assert!(p.leg_fractured);
        assert!(p.injury_scale() < 0.8);
    }

    #[test]
    fn splint_clears_fracture_and_masks_with_painkillers() {
        let mut p = test_player();
        p.body.get_mut(BodyPart::LeftLeg).damage(34.0);
        p.leg_fractured = true;
        assert_eq!(p.use_splint(), MedResult::Splinted);
        assert!(!p.leg_fractured);
        assert!(p.painkiller_timer > 0.0);
        assert!(p.injury_scale() > 0.75);
        assert_eq!(p.use_splint(), MedResult::Nothing);
    }

    #[test]
    fn bleeding_drains_vitals_and_bandage_stops_it() {
        let mut p = test_player();
        p.apply_hit(18.0, Vec3::X, BodyPart::Stomach, 0.1);
        assert!(p.is_bleeding());
        let hp_before = p.hp;
        for _ in 0..120 {
            p.tick_medical(1.0 / 60.0);
        }
        assert!(p.hp < hp_before);
        assert_eq!(p.use_bandage(), MedResult::Bandaged);
        assert!(!p.is_bleeding());
        assert_eq!(p.use_bandage(), MedResult::Nothing);
    }

    #[test]
    fn head_or_thorax_destruction_is_lethal() {
        let mut p = test_player();
        p.apply_hit(200.0, Vec3::X, BodyPart::Head, 1.0);
        assert_eq!(p.hp, 0.0);
        let mut q = test_player();
        q.apply_hit(200.0, Vec3::X, BodyPart::Thorax, 1.0);
        assert_eq!(q.hp, 0.0);
    }

    #[test]
    fn ap_rounds_wear_armor_faster_than_ball() {
        let mut ball = test_player();
        let mut ap = test_player();
        ball.apply_hit(40.0, Vec3::X, BodyPart::Thorax, 0.2);
        ap.apply_hit(40.0, Vec3::X, BodyPart::Thorax, 0.95);
        assert!(ap.armor_durability < ball.armor_durability);
        assert!(ap.hp < ball.hp);
    }

    #[test]
    fn helmet_ricochet_spares_health_and_rings_ears() {
        let mut p = test_player();
        let mut ricochets = 0;
        for _ in 0..4 {
            if p.try_helmet_ricochet(0.4) {
                ricochets += 1;
                assert_eq!(p.hp, 100.0);
                assert!(p.tinnitus_timer > 0.0);
            }
        }
        assert_eq!(ricochets, 1);
    }

    #[test]
    fn heal_restores_damaged_parts() {
        let mut p = test_player();
        p.apply_hit(40.0, Vec3::X, BodyPart::Thorax, 0.0);
        let hurt = p.hp;
        p.heal(30.0);
        assert!(p.hp > hurt);
        assert!(p.hp <= 100.0);
    }

    #[test]
    fn test_health_override_scales_body_and_survives_respawn() {
        let mut player = test_player();
        player.set_max_hp(10_000.0);
        assert_eq!(player.hp, 10_000.0);
        assert_eq!(player.body.get(BodyPart::Thorax).max, 8_500.0);

        player.apply_hit(1_000.0, Vec3::X, BodyPart::Thorax, 1.0);
        assert!(player.hp < 10_000.0 && player.hp > 0.0);
        player.respawn(Vec3::new(1.0, 0.0, 2.0));
        assert_eq!(player.hp, 10_000.0);
        assert_eq!(player.max_hp, 10_000.0);
    }
}
