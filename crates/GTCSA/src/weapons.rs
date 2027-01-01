use engine_audio::SoundId;
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WeaponKind {
    Ak47,
    M4A4,
    Awp,
    Mp9,
    Shotgun,
    Deagle,
    Knife,
    RocketLauncher,
    HeGrenade,
    SmokeGrenade,
    Flashbang,
}

/// Selectable trigger mode. Automatic weapons can be toggled to semi, the M4A4
/// also supports a three-round burst; everything else is semi-only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FireMode {
    Auto,
    Semi,
    Burst,
}

impl FireMode {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "AUTO",
            Self::Semi => "SEMI",
            Self::Burst => "BURST",
        }
    }
}

/// Weapon attachments that can be found as raid loot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WeaponModKind {
    Suppressor,
    ExtendedMag,
    ApRounds,
}

impl WeaponModKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Suppressor => "SUPPRESSOR",
            Self::ExtendedMag => "EXTENDED MAG",
            Self::ApRounds => "AP ROUNDS",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeaponMods {
    pub suppressor: bool,
    pub extended_mag: bool,
    pub ap_rounds: bool,
}

impl WeaponMods {
    pub fn install(&mut self, kind: WeaponModKind) {
        match kind {
            WeaponModKind::Suppressor => self.suppressor = true,
            WeaponModKind::ExtendedMag => self.extended_mag = true,
            WeaponModKind::ApRounds => self.ap_rounds = true,
        }
    }
}

#[derive(Clone, Copy, Debug)]
#[allow(dead_code)]
pub struct WeaponSpec {
    pub kind: WeaponKind,
    pub name: &'static str,
    pub cost: i32,
    pub fire_interval: f32,
    pub damage: f32,
    pub struct_damage: f32, // damage to walls, props, and surface armor
    pub carve_radius: f32,  // destruction crater radius (m)
    pub armor_pen: f32,
    /// Physical bullet travel speed in m/s. v0.2.3-base3 doubled every ballistic
    /// value (damage, penetration, fire rate and recoil are unchanged) so tracers
    /// cross the Central blocks in roughly half the time.
    pub muzzle_speed: f32,
    pub penetration_power: f32,
    pub mag_size: u32,
    pub reload_time: f32,
    pub base_spread: f32,
    pub recoil_pitch: f32,
    pub recoil_yaw: f32,
    pub automatic: bool,
    pub scoped_fov: Option<f32>,
    /// Heat added per shot (1.0 = jam threshold).
    pub heat_per_shot: f32,
    /// Heat shed per second while not firing.
    pub heat_dissipation: f32,
    /// Recoil multiplier while aiming down sights / scoped.
    pub ads_recoil_scale: f32,
}

impl WeaponKind {
    pub fn spec(self) -> WeaponSpec {
        match self {
            Self::Ak47 => WeaponSpec {
                kind: self,
                name: "AK-47",
                cost: 2700,
                fire_interval: 0.10,
                damage: 42.0,
                // 7.62x39 spall chip: ~6.5 cm hole, ~15+ concentrated rounds in one spot to breach.
                struct_damage: 12.5,
                carve_radius: 0.065,
                armor_pen: 0.80,
                muzzle_speed: 170.0,
                penetration_power: 2.6,
                mag_size: 60,
                reload_time: 1.8,
                base_spread: 0.004,
                recoil_pitch: 0.020,
                recoil_yaw: 0.008,
                automatic: true,
                scoped_fov: None,
                heat_per_shot: 0.16,
                heat_dissipation: 0.45,
                ads_recoil_scale: 0.55,
            },
            Self::M4A4 => WeaponSpec {
                kind: self,
                name: "M4A4",
                cost: 3100,
                fire_interval: 0.09,
                damage: 32.0,
                // 5.56x45 spall chip: crisp 5 cm hole, ~22 concentrated rounds to breach.
                struct_damage: 8.5,
                carve_radius: 0.050,
                armor_pen: 0.72,
                muzzle_speed: 184.0,
                penetration_power: 1.6,
                mag_size: 60,
                reload_time: 1.7,
                base_spread: 0.0025,
                recoil_pitch: 0.015,
                recoil_yaw: 0.006,
                automatic: true,
                scoped_fov: None,
                heat_per_shot: 0.14,
                heat_dissipation: 0.50,
                ads_recoil_scale: 0.50,
            },
            Self::Mp9 => WeaponSpec {
                kind: self,
                name: "MP9 SMG",
                cost: 1250,
                fire_interval: 0.068,
                damage: 21.0,
                // 9mm: bullet-hole decal + dust puff, no structural carve on its own.
                struct_damage: 4.5,
                carve_radius: 0.035,
                armor_pen: 0.56,
                muzzle_speed: 144.0,
                penetration_power: 0.9,
                mag_size: 64,
                reload_time: 1.4,
                base_spread: 0.0055,
                recoil_pitch: 0.010,
                recoil_yaw: 0.006,
                automatic: true,
                scoped_fov: None,
                heat_per_shot: 0.10,
                heat_dissipation: 0.70,
                ads_recoil_scale: 0.50,
            },
            Self::Shotgun => WeaponSpec {
                kind: self,
                name: "SHOTGUN",
                cost: 1850,
                fire_interval: 0.72,
                damage: 24.0, // x6 pellets
                // Per pellet: tight 4.5 cm pockmarks; a point-blank blast shreds doors/glass.
                struct_damage: 7.5,
                carve_radius: 0.045,
                armor_pen: 0.65,
                muzzle_speed: 148.0,
                penetration_power: 1.4,
                mag_size: 8,
                reload_time: 2.2,
                base_spread: 0.028,
                recoil_pitch: 0.045,
                recoil_yaw: 0.014,
                automatic: false,
                scoped_fov: None,
                heat_per_shot: 0.50,
                heat_dissipation: 0.30,
                ads_recoil_scale: 0.70,
            },
            Self::Awp => WeaponSpec {
                kind: self,
                name: "AWP",
                cost: 4750,
                fire_interval: 1.15,
                damage: 130.0,
                // .338 anti-materiel: 14 cm spall crater, 3-4 shots breach thin cover.
                struct_damage: 55.0,
                carve_radius: 0.140,
                armor_pen: 0.98,
                muzzle_speed: 290.0,
                penetration_power: 6.5,
                mag_size: 12,
                reload_time: 2.4,
                base_spread: 0.0004,
                recoil_pitch: 0.055,
                recoil_yaw: 0.012,
                automatic: false,
                scoped_fov: Some(32.0),
                heat_per_shot: 0.80,
                heat_dissipation: 0.25,
                ads_recoil_scale: 0.45,
            },
            Self::Deagle => WeaponSpec {
                kind: self,
                name: "SILENCED PISTOL",
                cost: 700,
                fire_interval: 0.22,
                damage: 58.0,
                // .50 AE: punchy 6 cm spall chip, shatters glass in one shot.
                struct_damage: 14.0,
                carve_radius: 0.060,
                armor_pen: 0.93,
                muzzle_speed: 156.0,
                penetration_power: 2.8,
                mag_size: 18,
                reload_time: 1.4,
                base_spread: 0.003,
                recoil_pitch: 0.032,
                recoil_yaw: 0.010,
                automatic: false,
                scoped_fov: None,
                heat_per_shot: 0.40,
                heat_dissipation: 0.35,
                ads_recoil_scale: 0.50,
            },
            // Knife policy: melee keeps its current lethality against voxel boards,
            // fracture pieces, props and characters, but blades never carve
            // structural world batches (see the knife branch in `main.rs`).
            Self::Knife => WeaponSpec {
                kind: self,
                name: "KNIFE",
                cost: 0,
                fire_interval: 0.45,
                damage: 55.0,
                struct_damage: 25.0,
                carve_radius: 0.22,
                armor_pen: 0.85,
                muzzle_speed: 0.0,
                penetration_power: 0.0,
                mag_size: 0,
                reload_time: 0.0,
                base_spread: 0.0,
                recoil_pitch: 0.01,
                recoil_yaw: 0.0,
                automatic: false,
                scoped_fov: None,
                heat_per_shot: 0.0,
                heat_dissipation: 1.0,
                ads_recoil_scale: 1.0,
            },
            // Unlimited-ammo shoulder-fired rocket launcher with extreme blast &
            // structural demolition power.
            Self::RocketLauncher => WeaponSpec {
                kind: self,
                name: "RPG-7",
                cost: 0,
                fire_interval: 0.75,
                damage: 950.0,
                struct_damage: 1400.0,
                carve_radius: 4.5,
                armor_pen: 1.0,
                muzzle_speed: 88.0,
                penetration_power: 900.0,
                mag_size: 0,
                reload_time: 0.0,
                base_spread: 0.002,
                recoil_pitch: 0.085,
                recoil_yaw: 0.015,
                automatic: false,
                scoped_fov: None,
                heat_per_shot: 0.0,
                heat_dissipation: 1.0,
                ads_recoil_scale: 0.65,
            },
            Self::HeGrenade => grenade_spec(self, "HE GRENADE", 300),
            Self::SmokeGrenade => grenade_spec(self, "SMOKE", 300),
            Self::Flashbang => grenade_spec(self, "FLASHBANG", 200),
        }
    }

    pub fn is_grenade(self) -> bool {
        matches!(self, Self::HeGrenade | Self::SmokeGrenade | Self::Flashbang)
    }

    /// Authored model length in metres. These are the `load_gltf_normalized_rot`
    /// target extents in `map_de_snow`, so the muzzle tip sits at `+X / 2` in
    /// weapon-model space (the barrel end, opposite the stock/grip cluster).
    pub fn model_length_m(self) -> f32 {
        match self {
            Self::Ak47 => 0.88,
            Self::M4A4 => 0.84,
            Self::Awp => 1.08,
            Self::Mp9 => 0.72,
            Self::Shotgun => 0.86,
            Self::Deagle => 0.28,
            Self::Knife => 0.32,
            Self::RocketLauncher => 1.05,
            Self::HeGrenade => 0.16,
            Self::SmokeGrenade | Self::Flashbang => 0.18,
        }
    }

    /// Barrel tip in held-weapon model space, used to place the visual tracer
    /// at the muzzle instead of at the camera/eye.
    pub fn muzzle_tip(self) -> Vec3 {
        Vec3::new(self.model_length_m() * 0.5, 0.0, 0.0)
    }
}

fn grenade_spec(kind: WeaponKind, name: &'static str, cost: i32) -> WeaponSpec {
    WeaponSpec {
        kind,
        name,
        cost,
        fire_interval: 0.55,
        damage: 0.0,
        struct_damage: 0.0,
        carve_radius: 0.0,
        armor_pen: 0.0,
        muzzle_speed: 0.0,
        penetration_power: 0.0,
        mag_size: 1,
        reload_time: 0.35,
        base_spread: 0.0,
        recoil_pitch: 0.0,
        recoil_yaw: 0.0,
        automatic: false,
        scoped_fov: None,
        heat_per_shot: 0.0,
        heat_dissipation: 1.0,
        ads_recoil_scale: 1.0,
    }
}

/// Deterministic per-step weapon events consumed by the audio layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeaponEvent {
    ReloadStage(u8),
    ReloadComplete,
    JamCleared,
}

/// Result of a trigger pull, so `main` can route audio and HUD feedback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FireResult {
    Fired,
    Empty,
    Jammed,
    Cooling,
    Blocked,
}

/// Reload choreography: release -> draw -> insert -> bolt. Fractions always
/// sum to 1.0 and are used both for audio cues and the HUD progress bar.
pub const RELOAD_STAGE_FRACTIONS: [f32; 4] = [0.12, 0.22, 0.36, 0.30];
pub const RELOAD_STAGE_LABELS: [&str; 4] = ["RELEASE", "DRAW", "INSERT", "BOLT"];

fn reload_stage_at(progress: f32) -> u8 {
    let p = progress.clamp(0.0, 1.0);
    let mut acc = 0.0;
    for (i, frac) in RELOAD_STAGE_FRACTIONS.iter().enumerate() {
        acc += *frac;
        if p < acc {
            return i as u8;
        }
    }
    3
}

pub struct WeaponInstance {
    pub kind: WeaponKind,
    pub ammo_in_mag: u32,
    pub reserve: u32,
    pub cooldown: f32,
    pub reload_timer: f32,
    pub fire_mode: FireMode,
    pub mods: WeaponMods,
    /// 0..1 heat. Reaching 1.0 jams the weapon until `R` clears it.
    pub heat: f32,
    pub jammed: bool,
    pub jam_timer: f32,
    pub burst_left: u8,
    pub reload_stage: u8,
    /// Remaining time the Alt+T magazine inspection readout stays up.
    pub mag_inspect: f32,
    pub rounds_fired: u32,
}

impl WeaponInstance {
    pub fn new(kind: WeaponKind) -> Self {
        Self::with_mods(kind, WeaponMods::default())
    }

    pub fn with_mods(kind: WeaponKind, mods: WeaponMods) -> Self {
        let s = kind.spec();
        let mag = if mods.extended_mag && s.mag_size > 0 {
            (s.mag_size * 3 / 2).max(s.mag_size + 1)
        } else {
            s.mag_size
        };
        Self {
            kind,
            ammo_in_mag: mag,
            reserve: mag * 7,
            cooldown: 0.0,
            reload_timer: 0.0,
            fire_mode: if s.automatic {
                FireMode::Auto
            } else {
                FireMode::Semi
            },
            mods,
            heat: 0.0,
            jammed: false,
            jam_timer: 0.0,
            burst_left: 0,
            reload_stage: 0,
            mag_inspect: 0.0,
            rounds_fired: 0,
        }
    }

    pub fn effective_mag_size(&self) -> u32 {
        let s = self.kind.spec();
        if self.mods.extended_mag && s.mag_size > 0 {
            (s.mag_size * 3 / 2).max(s.mag_size + 1)
        } else {
            s.mag_size
        }
    }

    pub fn available_fire_modes(&self) -> &'static [FireMode] {
        match self.kind {
            WeaponKind::M4A4 => &[FireMode::Auto, FireMode::Semi, FireMode::Burst],
            WeaponKind::Ak47 | WeaponKind::Mp9 => &[FireMode::Auto, FireMode::Semi],
            _ => &[FireMode::Semi],
        }
    }

    pub fn cycle_fire_mode(&mut self) {
        let modes = self.available_fire_modes();
        let idx = modes.iter().position(|m| *m == self.fire_mode).unwrap_or(0);
        self.fire_mode = modes[(idx + 1) % modes.len()];
        self.burst_left = 0;
    }

    pub fn install_mod(&mut self, kind: WeaponModKind) {
        self.mods.install(kind);
        if kind == WeaponModKind::ExtendedMag {
            let extra = self.effective_mag_size().saturating_sub(self.ammo_in_mag);
            self.ammo_in_mag += extra;
            self.reserve = self.reserve.saturating_sub(extra);
        }
    }

    pub fn is_reloading(&self) -> bool {
        self.reload_timer > 0.0
    }

    pub fn reload_progress(&self) -> f32 {
        let total = self.kind.spec().reload_time;
        if total <= 0.0 || self.reload_timer <= 0.0 {
            return if self.reload_timer <= 0.0 { 1.0 } else { 0.0 };
        }
        (1.0 - self.reload_timer / total).clamp(0.0, 1.0)
    }

    pub fn reload_stage_label(&self) -> &'static str {
        RELOAD_STAGE_LABELS[(self.reload_stage as usize).min(3)]
    }

    pub fn can_reload(&self) -> bool {
        let s = self.kind.spec();
        let has_reserve = self.kind == WeaponKind::Deagle || self.reserve > 0;
        s.mag_size > 0
            && self.ammo_in_mag < self.effective_mag_size()
            && has_reserve
            && self.reload_timer <= 0.0
            && !self.jammed
    }

    pub fn start_reload(&mut self) -> bool {
        if !self.can_reload() {
            return false;
        }
        self.reload_timer = self.kind.spec().reload_time;
        self.reload_stage = 0;
        self.burst_left = 0;
        true
    }

    pub fn start_jam_clear(&mut self) -> bool {
        if self.jammed && self.jam_timer <= 0.0 {
            self.jam_timer = 0.9;
            true
        } else {
            false
        }
    }

    pub fn inspect_mag(&mut self) {
        self.mag_inspect = 2.5;
    }

    pub fn heat_ratio(&self) -> f32 {
        self.heat.clamp(0.0, 1.0)
    }

    /// Advances cooldown, heat, jam-clear and reload choreography.
    pub fn tick(&mut self, dt: f32) -> Vec<WeaponEvent> {
        self.tick_with_jamming(dt, true)
    }

    pub fn tick_with_jamming(&mut self, dt: f32, jamming_enabled: bool) -> Vec<WeaponEvent> {
        let mut events = Vec::new();
        let s = self.kind.spec();
        self.cooldown = (self.cooldown - dt).max(0.0);
        self.mag_inspect = (self.mag_inspect - dt).max(0.0);
        if !jamming_enabled {
            self.jam_timer = 0.0;
            self.jammed = false;
            self.heat = 0.0;
        } else if self.jam_timer > 0.0 {
            self.jam_timer = (self.jam_timer - dt).max(0.0);
            if self.jam_timer <= 0.0 {
                self.jammed = false;
                self.heat = 0.25;
                events.push(WeaponEvent::JamCleared);
            }
        } else if !self.jammed {
            self.heat = (self.heat - s.heat_dissipation * dt).max(0.0);
        }
        if self.reload_timer > 0.0 {
            let before = self.reload_stage;
            self.reload_timer = (self.reload_timer - dt).max(0.0);
            let stage = reload_stage_at(self.reload_progress());
            if stage != before {
                self.reload_stage = stage;
                events.push(WeaponEvent::ReloadStage(stage));
            }
            if self.reload_timer <= 0.0 {
                if self.kind == WeaponKind::Deagle {
                    // Unlimited ammo with 18-round magazines.
                    self.ammo_in_mag = self.effective_mag_size();
                } else {
                    let need = self
                        .effective_mag_size()
                        .saturating_sub(self.ammo_in_mag)
                        .min(self.reserve);
                    self.ammo_in_mag += need;
                    self.reserve -= need;
                }
                self.reload_stage = 0;
                events.push(WeaponEvent::ReloadComplete);
            }
        }
        events
    }

    /// Consumes a trigger pull. `fresh_press` is true on the frame the mouse
    /// button went down; semi/burst modes ignore held fire.
    pub fn try_fire(&mut self, fire_down: bool, fresh_press: bool) -> FireResult {
        self.try_fire_with_jamming(fire_down, fresh_press, true)
    }

    pub fn try_fire_with_jamming(
        &mut self,
        fire_down: bool,
        fresh_press: bool,
        jamming_enabled: bool,
    ) -> FireResult {
        if jamming_enabled && self.jammed {
            return FireResult::Jammed;
        }
        if self.reload_timer > 0.0 {
            return FireResult::Blocked;
        }
        if self.cooldown > 0.0 {
            return FireResult::Cooling;
        }
        let trigger = match self.fire_mode {
            FireMode::Auto => fire_down,
            FireMode::Semi => fresh_press,
            FireMode::Burst => {
                if fresh_press {
                    self.burst_left = 3;
                }
                self.burst_left > 0
            }
        };
        if !trigger {
            return FireResult::Blocked;
        }
        let s = self.kind.spec();
        if s.mag_size > 0 && self.ammo_in_mag == 0 {
            return FireResult::Empty;
        }
        if s.mag_size > 0 {
            self.ammo_in_mag -= 1;
        }
        self.cooldown = s.fire_interval;
        self.rounds_fired = self.rounds_fired.saturating_add(1);
        if self.fire_mode == FireMode::Burst {
            self.burst_left = self.burst_left.saturating_sub(1);
        }
        if jamming_enabled {
            self.heat = (self.heat + s.heat_per_shot).min(1.0);
            if self.heat >= 1.0 && s.heat_per_shot > 0.0 {
                self.jammed = true;
                self.burst_left = 0;
            }
        } else {
            self.heat = 0.0;
            self.jammed = false;
            self.jam_timer = 0.0;
        }
        FireResult::Fired
    }
}

impl WeaponKind {
    /// Per-weapon dry report used by the spatial audio system.
    pub const fn shot_sound(self) -> SoundId {
        match self {
            Self::Awp => SoundId::SniperShot,
            Self::Deagle => SoundId::SuppressedShot,
            Self::Mp9 => SoundId::SmgShot,
            Self::Shotgun => SoundId::ShotgunShot,
            Self::RocketLauncher => SoundId::Explosion,
            _ => SoundId::RifleShot,
        }
    }
}

/// Computes first-person viewmodel world matrix with recoil kick and walk bob.
pub fn viewmodel_matrix(
    cam_pos: Vec3,
    yaw: f32,
    pitch: f32,
    recoil_kick: f32,
    walk_phase: f32,
    kind: WeaponKind,
) -> Mat4 {
    let rot = Mat4::from_rotation_y(yaw) * Mat4::from_rotation_x(pitch);
    let bob_x = walk_phase.sin() * 0.012;
    let bob_y = (walk_phase * 2.0).cos() * 0.008;
    let (local_offset, vm_scale) = match kind {
        WeaponKind::Knife
        | WeaponKind::HeGrenade
        | WeaponKind::SmokeGrenade
        | WeaponKind::Flashbang => (
            Vec3::new(0.17 + bob_x, -0.17 + bob_y, -0.27 + recoil_kick * 0.06),
            1.28,
        ),
        WeaponKind::Deagle => (
            Vec3::new(0.18 + bob_x, -0.16 + bob_y, -0.30 + recoil_kick * 0.06),
            1.34,
        ),
        _ => (
            Vec3::new(0.19 + bob_x, -0.17 + bob_y, -0.33 + recoil_kick * 0.08),
            1.38,
        ),
    };
    let align_rot = match kind {
        WeaponKind::Knife => Mat4::from_rotation_x(-1.1) * Mat4::from_rotation_y(0.2),
        _ => Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2),
    };
    Mat4::from_translation(cam_pos)
        * rot
        * Mat4::from_translation(local_offset)
        * align_rot
        * Mat4::from_scale(Vec3::splat(vm_scale))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fire_modes_follow_weapon_support() {
        let mut m4 = WeaponInstance::new(WeaponKind::M4A4);
        assert_eq!(m4.fire_mode, FireMode::Auto);
        m4.cycle_fire_mode();
        assert_eq!(m4.fire_mode, FireMode::Semi);
        m4.cycle_fire_mode();
        assert_eq!(m4.fire_mode, FireMode::Burst);
        m4.cycle_fire_mode();
        assert_eq!(m4.fire_mode, FireMode::Auto);

        let mut awp = WeaponInstance::new(WeaponKind::Awp);
        awp.cycle_fire_mode();
        assert_eq!(awp.fire_mode, FireMode::Semi);
    }

    #[test]
    fn semi_auto_requires_a_fresh_press() {
        let mut deagle = WeaponInstance::new(WeaponKind::Deagle);
        deagle.tick(1.0);
        assert_eq!(deagle.try_fire(true, false), FireResult::Blocked);
        assert_eq!(deagle.try_fire(true, true), FireResult::Fired);
        deagle.tick(1.0);
        assert_eq!(deagle.try_fire(true, false), FireResult::Blocked);
    }

    #[test]
    fn burst_mode_fires_three_rounds_from_one_press() {
        let mut m4 = WeaponInstance::new(WeaponKind::M4A4);
        m4.fire_mode = FireMode::Burst;
        assert_eq!(m4.try_fire(false, true), FireResult::Fired);
        assert_eq!(m4.burst_left, 2);
        m4.tick(0.2);
        assert_eq!(m4.try_fire(false, false), FireResult::Fired);
        m4.tick(0.2);
        assert_eq!(m4.try_fire(false, false), FireResult::Fired);
        m4.tick(0.2);
        assert_eq!(m4.try_fire(false, false), FireResult::Blocked);
    }

    #[test]
    fn reload_emits_every_stage_then_refills() {
        let mut ak = WeaponInstance::new(WeaponKind::Ak47);
        ak.ammo_in_mag = 0;
        assert!(ak.start_reload());
        let mut stages = Vec::new();
        let mut completed = false;
        for _ in 0..400 {
            for event in ak.tick(0.01) {
                match event {
                    WeaponEvent::ReloadStage(s) => stages.push(s),
                    WeaponEvent::ReloadComplete => completed = true,
                    _ => {}
                }
            }
        }
        assert_eq!(stages, vec![1, 2, 3]);
        assert!(completed);
        assert_eq!(ak.ammo_in_mag, ak.effective_mag_size());
        assert!(!ak.is_reloading());
    }

    #[test]
    fn heat_jams_and_r_clears() {
        let mut ak = WeaponInstance::new(WeaponKind::Ak47);
        let mut jams = 0;
        for _ in 0..12 {
            ak.tick(0.12);
            if ak.try_fire(true, true) == FireResult::Fired && ak.jammed {
                jams += 1;
            }
        }
        assert_eq!(jams, 1);
        assert_eq!(ak.try_fire(true, true), FireResult::Jammed);
        assert!(ak.start_jam_clear());
        ak.tick(1.0);
        assert!(!ak.jammed);
        assert!(ak.heat < 0.5);
    }

    #[test]
    fn jamming_can_be_disabled_without_removing_fire_rate_limits() {
        let mut ak = WeaponInstance::new(WeaponKind::Ak47);
        ak.jammed = true;
        ak.jam_timer = 0.8;
        assert!(ak.tick_with_jamming(0.1, false).is_empty());
        assert!(!ak.jammed);

        for _ in 0..40 {
            ak.tick_with_jamming(0.5, false);
            assert_eq!(
                ak.try_fire_with_jamming(true, true, false),
                FireResult::Fired
            );
            assert_eq!(ak.heat, 0.0);
            assert!(!ak.jammed);
        }

        assert_eq!(
            ak.try_fire_with_jamming(true, true, false),
            FireResult::Cooling
        );
    }

    #[test]
    fn extended_mag_expands_capacity() {
        let mut mp9 = WeaponInstance::new(WeaponKind::Mp9);
        let base = mp9.effective_mag_size();
        mp9.install_mod(WeaponModKind::ExtendedMag);
        assert!(mp9.effective_mag_size() > base);
        assert_eq!(mp9.ammo_in_mag, mp9.effective_mag_size());
    }

    #[test]
    fn suppressor_and_ap_rounds_are_recorded() {
        let mut mods = WeaponMods::default();
        mods.install(WeaponModKind::Suppressor);
        mods.install(WeaponModKind::ApRounds);
        let w = WeaponInstance::with_mods(WeaponKind::M4A4, mods);
        assert!(w.mods.suppressor);
        assert!(w.mods.ap_rounds);
        assert_eq!(WeaponKind::Awp.shot_sound(), SoundId::SniperShot);
        assert_eq!(WeaponKind::Deagle.shot_sound(), SoundId::SuppressedShot);
        assert_eq!(WeaponKind::Ak47.shot_sound(), SoundId::RifleShot);
    }

    #[test]
    fn reload_progress_reports_monotonic_fraction() {
        let mut awp = WeaponInstance::new(WeaponKind::Awp);
        awp.ammo_in_mag = 1;
        assert!(awp.start_reload());
        let mut last = 0.0;
        for _ in 0..200 {
            awp.tick(0.01);
            let p = awp.reload_progress();
            assert!(p + 1e-5 >= last);
            last = p;
        }
    }

    /// v0.2.3-base3 fix 1: every ballistic round now travels twice as fast while
    /// the per-weapon speed ratios, damage, penetration and fire rate stay put.
    #[test]
    fn ballistic_bullet_speeds_double_and_keep_their_ratios() {
        // (weapon, shipped v0.2.3-base2 speed, new speed)
        const SPEEDS: [(WeaponKind, f32, f32); 6] = [
            (WeaponKind::Mp9, 72.0, 144.0),
            (WeaponKind::Shotgun, 74.0, 148.0),
            (WeaponKind::Deagle, 78.0, 156.0),
            (WeaponKind::Ak47, 85.0, 170.0),
            (WeaponKind::M4A4, 92.0, 184.0),
            (WeaponKind::Awp, 145.0, 290.0),
        ];
        for (kind, old, new) in SPEEDS {
            let spec = kind.spec();
            assert_eq!(
                spec.muzzle_speed, new,
                "{} should fly at {new} m/s",
                spec.name
            );
            assert!(
                (spec.muzzle_speed - old * 2.0).abs() < 1e-3,
                "{} lost its 2x calibration: {old} -> {}",
                spec.name,
                spec.muzzle_speed
            );
        }

        // The relative ordering and ratios inside the arsenal are unchanged.
        let awp = WeaponKind::Awp.spec().muzzle_speed;
        let m4 = WeaponKind::M4A4.spec().muzzle_speed;
        let ak = WeaponKind::Ak47.spec().muzzle_speed;
        let deagle = WeaponKind::Deagle.spec().muzzle_speed;
        let shotgun = WeaponKind::Shotgun.spec().muzzle_speed;
        let mp9 = WeaponKind::Mp9.spec().muzzle_speed;
        assert!(awp > m4 && m4 > ak && ak > deagle && deagle > shotgun && shotgun > mp9);
        assert!((awp / ak - 145.0 / 85.0).abs() < 1e-4);
        assert!((m4 / ak - 92.0 / 85.0).abs() < 1e-4);
        assert!((shotgun / mp9 - 74.0 / 72.0).abs() < 1e-4);
        assert!((ak / deagle - 85.0 / 78.0).abs() < 1e-4);
        assert!((deagle / shotgun - 78.0 / 74.0).abs() < 1e-4);

        // Only travel speed moved: damage, structure damage, penetration and
        // cadence keep their shipped values.
        let ak_spec = WeaponKind::Ak47.spec();
        assert_eq!(ak_spec.damage, 42.0);
        assert_eq!(ak_spec.struct_damage, 12.5);
        assert_eq!(ak_spec.penetration_power, 2.6);
        assert_eq!(ak_spec.fire_interval, 0.10);
        assert_eq!(ak_spec.recoil_pitch, 0.020);

        // Melee and thrown grenades are not ballistic rounds.
        assert_eq!(WeaponKind::Knife.spec().muzzle_speed, 0.0);
        for grenade in [
            WeaponKind::HeGrenade,
            WeaponKind::SmokeGrenade,
            WeaponKind::Flashbang,
        ] {
            assert_eq!(grenade.spec().muzzle_speed, 0.0);
        }
    }
}
