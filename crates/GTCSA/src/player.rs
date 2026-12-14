use glam::{Mat4, Vec3};
use engine_physics::{CsPlayerController, HybridPhysicsWorld, cast_ray};
use crate::weapons::{WeaponInstance, WeaponKind};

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
    pub armor: f32,
    #[allow(dead_code)]
    pub has_helmet: bool,
    pub money: i32,
    pub kills: u32,
    pub deaths: u32,
    pub slots: [Option<WeaponInstance>; 4], // 0: Primary, 1: Pistol, 2: Knife, 3: Utility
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
            armor: 100.0,
            has_helmet: true,
            money: 4500,
            kills: 0,
            deaths: 0,
            slots: [
                Some(WeaponInstance::new(WeaponKind::Ak47)),
                Some(WeaponInstance::new(WeaponKind::Deagle)),
                Some(WeaponInstance::new(WeaponKind::Knife)),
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
        }
    }

    pub fn respawn(&mut self, spawn: Vec3) {
        self.controller = CsPlayerController::new(spawn);
        self.hp = 100.0;
        self.armor = 100.0;
        self.has_helmet = true;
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
            let s = w.kind.spec();
            w.ammo_in_mag = s.mag_size;
            w.reserve = s.mag_size * 3;
            w.reload_timer = 0.0;
        }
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
        self.take_damage_hit(dmg, source_pos, false);
    }

    pub fn take_damage_hit(&mut self, dmg: f32, source_pos: Vec3, headshot: bool) {
        if self.hp <= 0.0 {
            return;
        }
        let reduction = if self.armor > 0.0 {
            if headshot {
                if self.has_helmet { 0.30 } else { 0.0 }
            } else {
                0.50
            }
        } else {
            0.0
        };
        let absorbed = dmg * reduction;
        self.armor = (self.armor - absorbed * 0.5).max(0.0);
        self.hp = (self.hp - (dmg - absorbed)).max(0.0);
        self.damage_vignette = (self.damage_vignette + 0.65).min(1.0);
        self.screen_shake = (self.screen_shake + 0.35).min(1.0);
        self.damage_arcs.push(DamageIndicator {
            source_pos,
            timer: 1.4,
        });
    }
}
