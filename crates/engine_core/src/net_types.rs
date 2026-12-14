use glam::Vec3;

pub type TickId = u64;

/// Decoupled input command per tick — clean seam for future client-server multiplayer.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlayerInputCmd {
    pub tick: TickId,
    pub move_forward: f32,
    pub move_right: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub jump: bool,
    pub crouch: bool,
    pub walk: bool,
    pub fire_primary: bool,
    pub fire_secondary: bool,
    pub reload: bool,
    pub weapon_slot: Option<u8>,
    pub use_action: bool,
}

/// High-level simulation events emitted by game logic for audio/VFX/net replication.
#[derive(Clone, Debug)]
pub enum SimEvent {
    WeaponFired {
        shooter_id: u32,
        origin: Vec3,
        weapon_id: u8,
    },
    HitConfirmed {
        attacker_id: u32,
        victim_id: u32,
        headshot: bool,
        armored: bool,
        killed: bool,
        damage: f32,
        pos: Vec3,
    },
    Explosion {
        pos: Vec3,
        radius: f32,
        kind: u8,
    },
}
