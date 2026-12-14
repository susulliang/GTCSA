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
    HeGrenade,
    SmokeGrenade,
    Flashbang,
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
    pub muzzle_speed: f32,  // physical bullet speed in m/s
    pub penetration_power: f32,
    pub mag_size: u32,
    pub reload_time: f32,
    pub base_spread: f32,
    pub recoil_pitch: f32,
    pub recoil_yaw: f32,
    pub automatic: bool,
    pub scoped_fov: Option<f32>,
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
                struct_damage: 36.0,
                carve_radius: 0.28,
                armor_pen: 0.80,
                muzzle_speed: 85.0,
                penetration_power: 2.6,
                mag_size: 60,
                reload_time: 1.8,
                base_spread: 0.004,
                recoil_pitch: 0.020,
                recoil_yaw: 0.008,
                automatic: true,
                scoped_fov: None,
            },
            Self::M4A4 => WeaponSpec {
                kind: self,
                name: "M4A4",
                cost: 3100,
                fire_interval: 0.09,
                damage: 32.0,
                struct_damage: 22.0,
                carve_radius: 0.22,
                armor_pen: 0.72,
                muzzle_speed: 92.0,
                penetration_power: 1.6,
                mag_size: 60,
                reload_time: 1.7,
                base_spread: 0.0025,
                recoil_pitch: 0.015,
                recoil_yaw: 0.006,
                automatic: true,
                scoped_fov: None,
            },
            Self::Mp9 => WeaponSpec {
                kind: self,
                name: "MP9 SMG",
                cost: 1250,
                fire_interval: 0.068,
                damage: 21.0,
                struct_damage: 14.0,
                carve_radius: 0.17,
                armor_pen: 0.56,
                muzzle_speed: 72.0,
                penetration_power: 0.9,
                mag_size: 64,
                reload_time: 1.4,
                base_spread: 0.0055,
                recoil_pitch: 0.010,
                recoil_yaw: 0.006,
                automatic: true,
                scoped_fov: None,
            },
            Self::Shotgun => WeaponSpec {
                kind: self,
                name: "SHOTGUN",
                cost: 1850,
                fire_interval: 0.72,
                damage: 24.0, // x6 pellets
                struct_damage: 22.0,
                carve_radius: 0.24,
                armor_pen: 0.65,
                muzzle_speed: 74.0,
                penetration_power: 1.4,
                mag_size: 8,
                reload_time: 2.2,
                base_spread: 0.028,
                recoil_pitch: 0.045,
                recoil_yaw: 0.014,
                automatic: false,
                scoped_fov: None,
            },
            Self::Awp => WeaponSpec {
                kind: self,
                name: "AWP",
                cost: 4750,
                fire_interval: 1.15,
                damage: 130.0,
                struct_damage: 125.0,
                carve_radius: 0.46,
                armor_pen: 0.98,
                muzzle_speed: 145.0,
                penetration_power: 6.5,
                mag_size: 12,
                reload_time: 2.4,
                base_spread: 0.0004,
                recoil_pitch: 0.055,
                recoil_yaw: 0.012,
                automatic: false,
                scoped_fov: Some(32.0),
            },
            Self::Deagle => WeaponSpec {
                kind: self,
                name: "DEAGLE",
                cost: 700,
                fire_interval: 0.22,
                damage: 58.0,
                struct_damage: 46.0,
                carve_radius: 0.32,
                armor_pen: 0.93,
                muzzle_speed: 78.0,
                penetration_power: 2.8,
                mag_size: 16,
                reload_time: 1.5,
                base_spread: 0.003,
                recoil_pitch: 0.032,
                recoil_yaw: 0.010,
                automatic: false,
                scoped_fov: None,
            },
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
            },
            Self::HeGrenade => grenade_spec(self, "HE GRENADE", 300),
            Self::SmokeGrenade => grenade_spec(self, "SMOKE", 300),
            Self::Flashbang => grenade_spec(self, "FLASHBANG", 200),
        }
    }

    pub fn is_grenade(self) -> bool {
        matches!(self, Self::HeGrenade | Self::SmokeGrenade | Self::Flashbang)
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
    }
}

pub struct WeaponInstance {
    pub kind: WeaponKind,
    pub ammo_in_mag: u32,
    pub reserve: u32,
    pub cooldown: f32,
    pub reload_timer: f32,
}

impl WeaponInstance {
    pub fn new(kind: WeaponKind) -> Self {
        let s = kind.spec();
        Self {
            kind,
            ammo_in_mag: s.mag_size,
            reserve: s.mag_size * 7,
            cooldown: 0.0,
            reload_timer: 0.0,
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
