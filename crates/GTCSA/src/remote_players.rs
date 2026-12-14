use std::collections::HashMap;
use glam::{Mat4, Vec3};
use engine_core::MaterialKind;
use engine_physics::{ColliderHandle, ColliderTag, HybridPhysicsWorld};
use engine_physics::world::ColliderKind;
use engine_render::{DrawCmd, Renderer};
use crate::character_rig::{CharacterAnimState, RiggedCharacter};
use crate::map_de_snow::MapAssets;
use crate::net_client::{CharacterChoice, PlayerNetState};
use crate::weapons::WeaponKind;

pub const REMOTE_COLLIDER_ID_OFFSET: u32 = 10_000;

pub struct CharacterTemplates {
    pub sul: Option<RiggedCharacter>,
    pub botty: Option<RiggedCharacter>,
    pub ninja: Option<RiggedCharacter>,
    pub swat: Option<RiggedCharacter>,
    pub scifi: Option<RiggedCharacter>,
    pub punk: Option<RiggedCharacter>,
}

impl CharacterTemplates {
    pub fn instantiate(&self, renderer: &mut Renderer, ch: CharacterChoice) -> Option<RiggedCharacter> {
        let src = match ch {
            CharacterChoice::Sul => self.sul.as_ref(),
            CharacterChoice::Botty => self.botty.as_ref(),
            CharacterChoice::Ninja => self.ninja.as_ref(),
            CharacterChoice::Swat => self.swat.as_ref(),
            CharacterChoice::SciFi => self.scifi.as_ref(),
            CharacterChoice::Punk => self.punk.as_ref(),
        };
        src.map(|r| r.instantiate(renderer))
    }
}

pub struct RemotePlayer {
    #[allow(dead_code)]
    pub id: u32,
    pub name: String,
    pub character: CharacterChoice,
    pub pos: Vec3,
    pub target_pos: Vec3,
    pub vel: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub body_yaw: f32,
    prev_body_yaw: f32,
    body_yaw_vel: f32,
    pub crouch_t: f32,
    pub pre_jump_t: f32,
    pub grounded: bool,
    pub aim_blend: f32,
    pub weapon_idx: u8,
    pub hp: f32,
    pub recoil_kick: f32,
    pub rig: Option<RiggedCharacter>,
    pub body_col: ColliderHandle,
    pub head_col: ColliderHandle,
}

impl RemotePlayer {
    pub fn spawn(
        world: &mut HybridPhysicsWorld,
        renderer: &mut Renderer,
        templates: &CharacterTemplates,
        id: u32,
        name: String,
        character: CharacterChoice,
        init_state: Option<PlayerNetState>,
    ) -> Self {
        let pos = init_state
            .as_ref()
            .map(|s| Vec3::from(s.pos))
            .unwrap_or(Vec3::new(0.0, 0.1, -20.0));
        let col_id = REMOTE_COLLIDER_ID_OFFSET + id;
        let body_col = world.add_static_box(
            pos + Vec3::Y * 0.72,
            Vec3::new(0.28, 0.62, 0.24),
            ColliderTag {
                kind: ColliderKind::BotBody,
                id: col_id,
                material: MaterialKind::Flesh,
            },
        );
        let head_col = world.add_static_box(
            pos + Vec3::Y * 1.56,
            Vec3::splat(0.18),
            ColliderTag {
                kind: ColliderKind::BotHead,
                id: col_id,
                material: MaterialKind::Flesh,
            },
        );
        let mut rp = Self {
            id,
            name,
            character,
            pos,
            target_pos: pos,
            vel: Vec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            body_yaw: std::f32::consts::PI,
            prev_body_yaw: std::f32::consts::PI,
            body_yaw_vel: 0.0,
            crouch_t: 0.0,
            pre_jump_t: 0.0,
            grounded: true,
            aim_blend: 0.0,
            weapon_idx: 0,
            hp: 100.0,
            recoil_kick: 0.0,
            rig: templates.instantiate(renderer, character),
            body_col,
            head_col,
        };
        if let Some(st) = init_state {
            rp.apply_state(&st);
        }
        rp
    }

    pub fn apply_state(&mut self, st: &PlayerNetState) {
        self.target_pos = Vec3::from(st.pos);
        if self.pos.distance(self.target_pos) > 8.0 {
            self.pos = self.target_pos;
        }
        self.vel = Vec3::from(st.vel);
        self.yaw = st.yaw;
        self.pitch = st.pitch;
        self.body_yaw = st.body_yaw;
        self.crouch_t = st.crouch_t;
        self.pre_jump_t = st.pre_jump_t;
        self.grounded = st.grounded;
        self.aim_blend = st.aim_blend;
        self.weapon_idx = st.weapon_idx;
        self.hp = st.hp;
    }

    pub fn set_character(&mut self, renderer: &mut Renderer, templates: &CharacterTemplates, ch: CharacterChoice) {
        if self.character != ch || self.rig.is_none() {
            self.character = ch;
            self.rig = templates.instantiate(renderer, ch);
        }
    }

    pub fn weapon_kind(&self) -> WeaponKind {
        weapon_from_idx(self.weapon_idx)
    }

    pub fn step(&mut self, world: &mut HybridPhysicsWorld, renderer: &Renderer, time: f32, dt: f32) {
        self.pos = self.pos.lerp(self.target_pos, (dt * 16.0).min(1.0));
        self.recoil_kick = (self.recoil_kick - dt * 7.0).max(0.0);

        let alive = self.hp > 0.0;
        let off = if alive { Vec3::ZERO } else { Vec3::new(0.0, -50.0, 0.0) };
        world.set_collider_position(self.body_col, self.pos + Vec3::Y * (0.72 - self.crouch_t * 0.18) + off);
        world.set_collider_position(self.head_col, self.pos + Vec3::Y * (1.56 - self.crouch_t * 0.40) + off);

        if dt > 1e-4 {
            let dyaw = (self.body_yaw - self.prev_body_yaw + std::f32::consts::PI)
                .rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI;
            self.body_yaw_vel = dyaw / dt;
            self.prev_body_yaw = self.body_yaw;
        }

        if alive {
            let w_kind = self.weapon_kind();
            if let Some(rig) = &mut self.rig {
                let cam_face_yaw = (-self.yaw.sin()).atan2(-self.yaw.cos());
                let aim_yaw_delta = (cam_face_yaw - self.body_yaw + std::f32::consts::PI)
                    .rem_euclid(std::f32::consts::TAU)
                    - std::f32::consts::PI;
                let anim = CharacterAnimState {
                    dt,
                    time,
                    world_vel: self.vel,
                    body_yaw: self.body_yaw,
                    body_yaw_vel: self.body_yaw_vel,
                    grounded: self.grounded,
                    crouch_t: self.crouch_t,
                    pre_jump_t: self.pre_jump_t,
                    vel_y: self.vel.y,
                    aim_blend: self.aim_blend,
                    aim_pitch: self.pitch,
                    aim_yaw_delta,
                    recoil_kick: self.recoil_kick,
                    holding_knife: w_kind == WeaponKind::Knife,
                    holding_pistol: w_kind == WeaponKind::Deagle,
                    holding_grenade: w_kind.is_grenade(),
                };
                rig.update_and_skin(renderer, &anim);
            }
        }
    }

    pub fn append_draws(&self, assets: &MapAssets, bullet_time: f32, out: &mut Vec<DrawCmd>) {
        if self.hp <= 0.0 {
            return;
        }
        let target_snow = if bullet_time > 0.01 { -2.0 } else { 0.0 };
        if let Some(rig) = &self.rig {
            let char_world = Mat4::from_translation(self.pos) * Mat4::from_rotation_y(self.body_yaw);
            out.push(DrawCmd {
                mesh_id: rig.mesh_id,
                material_id: rig.material_id,
                model: char_world,
                tint: Vec3::ONE,
                snow_weight: target_snow,
                cast_shadow: true,
            });
            let kind = self.weapon_kind();
            let (mesh_id, material_id) = match kind {
                WeaponKind::Ak47 => (assets.ak47_mesh, assets.mat_ak47),
                WeaponKind::M4A4 => (assets.m4a1_mesh, assets.mat_m4a1),
                WeaponKind::Awp => (assets.sniper_mesh, assets.mat_sniper),
                WeaponKind::Mp9 => (assets.smg_mesh, assets.mat_smg),
                WeaponKind::Shotgun => (assets.shotgun_mesh, assets.mat_shotgun),
                WeaponKind::Deagle => (assets.pistol_mesh, assets.mat_pistol),
                WeaponKind::Knife => (assets.knife_mesh, assets.mat_gun_dark),
                WeaponKind::HeGrenade => (assets.frag_mesh, assets.mat_frag),
                WeaponKind::SmokeGrenade => (assets.smoke_mesh, assets.mat_smoke),
                WeaponKind::Flashbang => (assets.flash_mesh, assets.mat_flash),
            };
            let w_mat = rig.weapon_hand_matrix(char_world, kind == WeaponKind::Knife, kind == WeaponKind::Deagle);
            out.push(DrawCmd {
                mesh_id,
                material_id,
                model: w_mat,
                tint: Vec3::ONE,
                snow_weight: target_snow,
                cast_shadow: true,
            });
        }
    }
}

pub fn weapon_to_idx(kind: WeaponKind) -> u8 {
    match kind {
        WeaponKind::Ak47 => 0,
        WeaponKind::M4A4 => 1,
        WeaponKind::Awp => 2,
        WeaponKind::Mp9 => 3,
        WeaponKind::Shotgun => 4,
        WeaponKind::Deagle => 5,
        WeaponKind::Knife => 6,
        WeaponKind::HeGrenade => 7,
        WeaponKind::SmokeGrenade => 8,
        WeaponKind::Flashbang => 9,
    }
}

pub fn weapon_from_idx(idx: u8) -> WeaponKind {
    match idx {
        1 => WeaponKind::M4A4,
        2 => WeaponKind::Awp,
        3 => WeaponKind::Mp9,
        4 => WeaponKind::Shotgun,
        5 => WeaponKind::Deagle,
        6 => WeaponKind::Knife,
        7 => WeaponKind::HeGrenade,
        8 => WeaponKind::SmokeGrenade,
        9 => WeaponKind::Flashbang,
        _ => WeaponKind::Ak47,
    }
}

pub fn remove_remote_player(world: &mut HybridPhysicsWorld, map: &mut HashMap<u32, RemotePlayer>, id: u32) {
    if let Some(rp) = map.remove(&id) {
        world.set_collider_position(rp.body_col, Vec3::new(0.0, -200.0, 0.0));
        world.set_collider_position(rp.head_col, Vec3::new(0.0, -200.0, 0.0));
    }
}
