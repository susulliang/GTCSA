use crate::character_rig::{CharacterAnimState, DEFAULT_CHARACTER_HEIGHT_M, RiggedCharacter};
use crate::map_de_snow::MapAssets;
use crate::net_client::{CharacterChoice, PlayerNetState};
use crate::weapons::WeaponKind;
use engine_core::MaterialKind;
use engine_physics::world::ColliderKind;
use engine_physics::{ColliderHandle, ColliderTag, HybridPhysicsWorld};
use engine_render::{DrawCmd, Renderer};
use glam::{Mat4, Vec3};
use std::collections::HashMap;

pub const REMOTE_COLLIDER_ID_OFFSET: u32 = 10_000;

/// Sentinel weapon slot for peaceful NPCs (fixers): no weapon mesh is drawn and
/// the rig stays in its unarmed idle pose.
pub const UNARMED_WEAPON_IDX: u8 = u8::MAX;

/// Collision and aim pivots derived from one character's authored height.
/// A 1.8 m character matches the historical capsule; the 2.0 m Triads Guard
/// raises the body/head boxes and the eye/aim pivot by ~0.2 m instead of being
/// uniformly scaled back down to 1.8 m.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterMetrics {
    pub height_m: f32,
    pub body_center: Vec3,
    pub body_half: Vec3,
    pub head_center: Vec3,
    pub head_half: Vec3,
    pub eye_y: f32,
}

impl CharacterMetrics {
    pub fn new(height_m: f32) -> Self {
        let height_m = height_m.clamp(0.6, 3.0);
        let delta = height_m - DEFAULT_CHARACTER_HEIGHT_M;
        let girth = height_m / DEFAULT_CHARACTER_HEIGHT_M;
        Self {
            height_m,
            body_center: Vec3::new(0.0, 0.72 + delta * 0.50, 0.0),
            body_half: Vec3::new(0.28 * girth, 0.62 + delta * 0.45, 0.24 * girth),
            // +0.2 m at 2.0 m, matching the requested eye/aim pivot shift.
            head_center: Vec3::new(0.0, 1.56 + delta, 0.0),
            head_half: Vec3::splat(0.18 + delta * 0.10),
            eye_y: 1.54 + delta,
        }
    }

    pub const fn height_scale(self) -> f32 {
        self.height_m / DEFAULT_CHARACTER_HEIGHT_M
    }
}

impl Default for CharacterMetrics {
    fn default() -> Self {
        Self::new(DEFAULT_CHARACTER_HEIGHT_M)
    }
}

/// One instantiable character template plus the height its gameplay metrics
/// must use. Existing CS3 characters are 1.8 m; the Triads Guard template is
/// 2.0 m and keeps the authored GLB scale.
pub struct CharacterTemplate {
    pub rig: RiggedCharacter,
    pub height_m: f32,
}

impl CharacterTemplate {
    pub fn new(rig: RiggedCharacter, height_m: f32) -> Self {
        Self {
            rig: rig.with_height_m(height_m),
            height_m,
        }
    }

    pub fn instantiate(&self, renderer: &mut Renderer) -> RiggedCharacter {
        self.rig.instantiate(renderer).with_height_m(self.height_m)
    }
}

pub struct CharacterTemplates {
    pub sul: Option<CharacterTemplate>,
    pub botty: Option<CharacterTemplate>,
    pub ninja: Option<CharacterTemplate>,
    pub swat: Option<CharacterTemplate>,
    pub scifi: Option<CharacterTemplate>,
    pub punk: Option<CharacterTemplate>,
    pub ronan: Option<CharacterTemplate>,
}

impl CharacterTemplates {
    fn template(&self, ch: CharacterChoice) -> Option<&CharacterTemplate> {
        match ch {
            CharacterChoice::Sul => self.sul.as_ref(),
            CharacterChoice::Botty => self.botty.as_ref(),
            CharacterChoice::Ninja => self.ninja.as_ref(),
            CharacterChoice::Swat => self.swat.as_ref(),
            CharacterChoice::SciFi => self.scifi.as_ref(),
            CharacterChoice::Punk => self.punk.as_ref(),
            CharacterChoice::Ronan => self.ronan.as_ref(),
        }
    }

    pub fn instantiate(
        &self,
        renderer: &mut Renderer,
        ch: CharacterChoice,
    ) -> Option<RiggedCharacter> {
        self.template(ch).map(|t| t.instantiate(renderer))
    }

    /// Height used by `RemotePlayer::build` for this network character slot.
    pub fn height(&self, ch: CharacterChoice) -> f32 {
        self.template(ch)
            .map_or(DEFAULT_CHARACTER_HEIGHT_M, |t| t.height_m)
    }
}

/// v0.2.2 GTA character templates. These are NPC-only variants (never lobby
/// playable choices) with an explicit authored height each:
/// Silver Fox 1.80 m, Triads Guard 2.00 m, Cyber Runner 1.80 m.
pub struct GtaCharacterTemplates {
    pub silver_fox: Option<CharacterTemplate>,
    pub triad_guard: Option<CharacterTemplate>,
    pub cyber_runner: Option<CharacterTemplate>,
}

impl GtaCharacterTemplates {
    pub fn load(renderer: &mut Renderer) -> Self {
        let load = |renderer: &mut Renderer, id: &str, height_m: f32| {
            let path = crate::runtime_paths::asset_path(format!("assets/characters/{id}/{id}.glb"));
            match RiggedCharacter::load(renderer, &path) {
                Some(rig) => {
                    println!(
                        "[gta] character {id} <- {} ({height_m:.2} m)",
                        path.display()
                    );
                    Some(CharacterTemplate::new(rig, height_m))
                }
                None => {
                    println!("[gta] WARN missing character rig {}", path.display());
                    None
                }
            }
        };
        Self {
            silver_fox: load(renderer, "silver_fox", 1.8),
            triad_guard: load(renderer, "triad_guard", 2.0),
            cyber_runner: load(renderer, "cyber_runner", 1.8),
        }
    }

    pub fn template(&self, variant: GtaCharacterVariant) -> Option<&CharacterTemplate> {
        match variant {
            GtaCharacterVariant::SilverFox => self.silver_fox.as_ref(),
            GtaCharacterVariant::TriadGuard => self.triad_guard.as_ref(),
            GtaCharacterVariant::CyberRunner => self.cyber_runner.as_ref(),
            GtaCharacterVariant::FactionDefault => None,
        }
    }
}

/// Which v0.2.2 character rig a GTA cohort slot should use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GtaCharacterVariant {
    FactionDefault,
    SilverFox,
    TriadGuard,
    CyberRunner,
}

pub struct RemotePlayer {
    #[allow(dead_code)]
    pub id: u32,
    pub name: String,
    pub character: CharacterChoice,
    /// v0.2.3 appearance published by the peer (default look for v0.2.2 peers).
    pub appearance: engine_core::CharacterAppearanceNet,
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
    pub height_m: f32,
    pub metrics: CharacterMetrics,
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
        let height_m = templates.height(character);
        let rig = templates.instantiate(renderer, character);
        Self::build(world, id, name, character, rig, pos, init_state, height_m)
    }

    /// Spawns a pre-rigged NPC (the four v0.2.2 Fixers) so the GLB template is
    /// instantiated directly instead of going through the net `CharacterChoice`
    /// slots. Fixers carry no weapon and face `body_yaw`.
    pub fn spawn_fixer(
        world: &mut HybridPhysicsWorld,
        rig: Option<RiggedCharacter>,
        id: u32,
        name: String,
        pos: Vec3,
        body_yaw: f32,
    ) -> Self {
        Self::spawn_character(
            world,
            rig,
            id,
            name,
            pos,
            body_yaw,
            DEFAULT_CHARACTER_HEIGHT_M,
        )
    }

    /// Spawns a pre-rigged NPC at an explicit authored height.
    pub fn spawn_character(
        world: &mut HybridPhysicsWorld,
        rig: Option<RiggedCharacter>,
        id: u32,
        name: String,
        pos: Vec3,
        body_yaw: f32,
        height_m: f32,
    ) -> Self {
        let mut rp = Self::build(
            world,
            id,
            name,
            CharacterChoice::Sul,
            rig,
            pos,
            None,
            height_m,
        );
        rp.body_yaw = body_yaw;
        rp.prev_body_yaw = body_yaw;
        rp.weapon_idx = UNARMED_WEAPON_IDX;
        rp
    }

    fn build(
        world: &mut HybridPhysicsWorld,
        id: u32,
        name: String,
        character: CharacterChoice,
        rig: Option<RiggedCharacter>,
        pos: Vec3,
        init_state: Option<PlayerNetState>,
        height_m: f32,
    ) -> Self {
        let col_id = REMOTE_COLLIDER_ID_OFFSET + id;
        let metrics = CharacterMetrics::new(height_m);
        let body_col = world.add_static_box(
            pos + metrics.body_center,
            metrics.body_half,
            ColliderTag {
                kind: ColliderKind::BotBody,
                id: col_id,
                material: MaterialKind::Flesh,
            },
        );
        let head_col = world.add_static_box(
            pos + metrics.head_center,
            metrics.head_half,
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
            appearance: engine_core::CharacterAppearanceNet::default(),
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
            rig,
            body_col,
            head_col,
            height_m: metrics.height_m,
            metrics,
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

    pub fn set_character(
        &mut self,
        renderer: &mut Renderer,
        templates: &CharacterTemplates,
        ch: CharacterChoice,
    ) {
        if self.character != ch || self.rig.is_none() {
            self.character = ch;
            self.height_m = templates.height(ch);
            self.metrics = CharacterMetrics::new(self.height_m);
            self.rig = templates.instantiate(renderer, ch);
        }
    }

    pub fn weapon_kind(&self) -> WeaponKind {
        weapon_from_idx(self.weapon_idx)
    }

    pub fn step(&mut self, world: &mut HybridPhysicsWorld, dt: f32) {
        self.pos = self.pos.lerp(self.target_pos, (dt * 16.0).min(1.0));
        self.recoil_kick = (self.recoil_kick - dt * 7.0).max(0.0);

        let alive = self.hp > 0.0;
        let off = if alive {
            Vec3::ZERO
        } else {
            Vec3::new(0.0, -50.0, 0.0)
        };
        world.set_collider_position(
            self.body_col,
            self.pos
                + Vec3::Y
                    * (self.metrics.body_center.y
                        - self.crouch_t * 0.18 * self.metrics.height_scale())
                + off,
        );
        world.set_collider_position(
            self.head_col,
            self.pos
                + Vec3::Y
                    * (self.metrics.head_center.y
                        - self.crouch_t * 0.40 * self.metrics.height_scale())
                + off,
        );

        if dt > 1e-4 {
            let dyaw = (self.body_yaw - self.prev_body_yaw + std::f32::consts::PI)
                .rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI;
            self.body_yaw_vel = dyaw / dt;
            self.prev_body_yaw = self.body_yaw;
        }
    }

    pub fn step_animation(&mut self, renderer: &Renderer, time: f32, dt: f32) {
        if self.hp <= 0.0 {
            return;
        }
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
                unarmed: self.weapon_idx == UNARMED_WEAPON_IDX,
                holding_knife: w_kind == WeaponKind::Knife,
                holding_pistol: w_kind == WeaponKind::Deagle,
                holding_grenade: w_kind.is_grenade(),
            };
            rig.update_and_skin(renderer, &anim);
        }
    }

    pub fn append_draws(&self, assets: &MapAssets, bullet_time: f32, out: &mut Vec<DrawCmd>) {
        if self.hp <= 0.0 {
            return;
        }
        let target_snow = if bullet_time > 0.01 { -2.0 } else { 0.0 };
        if let Some(rig) = &self.rig {
            let char_world =
                Mat4::from_translation(self.pos) * Mat4::from_rotation_y(self.body_yaw);
            out.push(DrawCmd {
                mesh_id: rig.mesh_id,
                material_id: rig.material_id,
                model: char_world,
                tint: Vec3::ONE,
                snow_weight: target_snow,
                cast_shadow: true,
            });
            let kind = self.weapon_kind();
            if self.weapon_idx == UNARMED_WEAPON_IDX {
                return;
            }
            let (mesh_id, material_id) = match kind {
                WeaponKind::Ak47 => (assets.ak47_mesh, assets.mat_ak47),
                WeaponKind::M4A4 => (assets.m4a1_mesh, assets.mat_m4a1),
                WeaponKind::Awp => (assets.sniper_mesh, assets.mat_sniper),
                WeaponKind::Mp9 => (assets.smg_mesh, assets.mat_smg),
                WeaponKind::Shotgun => (assets.shotgun_mesh, assets.mat_shotgun),
                WeaponKind::Deagle => (assets.pistol_mesh, assets.mat_pistol),
                WeaponKind::Knife => (assets.knife_mesh, assets.mat_gun_dark),
                WeaponKind::RocketLauncher => (assets.sniper_mesh, assets.mat_gun_dark),
                WeaponKind::HeGrenade => (assets.frag_mesh, assets.mat_frag),
                WeaponKind::SmokeGrenade => (assets.smoke_mesh, assets.mat_smoke),
                WeaponKind::Flashbang => (assets.flash_mesh, assets.mat_flash),
            };
            let w_mat = rig.weapon_hand_matrix(
                char_world,
                kind == WeaponKind::Knife,
                kind == WeaponKind::Deagle,
            );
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
        WeaponKind::RocketLauncher => 10,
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
        10 => WeaponKind::RocketLauncher,
        _ => WeaponKind::Ak47,
    }
}

pub fn remove_remote_player(
    world: &mut HybridPhysicsWorld,
    map: &mut HashMap<u32, RemotePlayer>,
    id: u32,
) {
    if let Some(rp) = map.remove(&id) {
        world.set_collider_position(rp.body_col, Vec3::new(0.0, -200.0, 0.0));
        world.set_collider_position(rp.head_col, Vec3::new(0.0, -200.0, 0.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metrics_preserve_the_1_8m_capsule() {
        let m = CharacterMetrics::new(1.8);
        assert!((m.body_center.y - 0.72).abs() < 1e-5);
        assert!((m.body_half.y - 0.62).abs() < 1e-5);
        assert!((m.head_center.y - 1.56).abs() < 1e-5);
        assert!((m.head_half.x - 0.18).abs() < 1e-5);
        assert!((m.eye_y - 1.54).abs() < 1e-5);
    }

    #[test]
    fn two_metre_guard_raises_capsule_and_aim_pivot_without_shrinking() {
        let tall = CharacterMetrics::new(2.0);
        let base = CharacterMetrics::new(1.8);
        assert!((tall.eye_y - base.eye_y - 0.2).abs() < 1e-5);
        assert!((tall.head_center.y - base.head_center.y - 0.2).abs() < 1e-5);
        assert!(tall.body_half.y > base.body_half.y);
        assert!(tall.body_half.x > base.body_half.x);
        assert!(tall.height_scale() > 1.1);
    }

    #[test]
    fn remote_player_build_honours_template_height() {
        let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
        let rp = RemotePlayer::build(
            &mut world,
            7,
            String::from("TRIAD GUARD"),
            CharacterChoice::Punk,
            None,
            Vec3::ZERO,
            None,
            2.0,
        );
        assert!((rp.height_m - 2.0).abs() < 1e-5);
        assert!((rp.metrics.eye_y - 1.74).abs() < 1e-5);
    }
}
