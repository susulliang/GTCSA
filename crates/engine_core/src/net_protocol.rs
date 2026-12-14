//! Versioned lobby wire protocol shared with `workers/gtcsa-sfu`.
//!
//! Protocol v2 adds an immutable room mode (`GUNRACE` / `COOP_SIEGE`, with
//! `DEATHMATCH` kept as the legacy default) and a generic `mode_state`
//! broadcast channel. The channel only transports state snapshots: all
//! gameplay rules stay in the `GTCSA` crate.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Protocol version spoken by this client build.
pub const PROTOCOL_VERSION: u16 = 2;

/// Multiplayer mode carried by a lobby room.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GameMode {
    /// Legacy free-for-all state-sync lobby (v1 compatible).
    Deathmatch,
    /// Free-for-all gun progression race, 2-8 players.
    GunRace,
    /// Two-to-four player PvE siege with a shared core.
    CoopSiege,
}

impl GameMode {
    pub const ALL: [GameMode; 3] = [GameMode::Deathmatch, GameMode::GunRace, GameMode::CoopSiege];

    /// Uppercase room mode id used on the wire (`mode` query param / `mode.id`).
    pub fn as_wire(self) -> &'static str {
        match self {
            Self::Deathmatch => "DEATHMATCH",
            Self::GunRace => "GUNRACE",
            Self::CoopSiege => "COOP_SIEGE",
        }
    }

    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "DEATHMATCH" => Some(Self::Deathmatch),
            "GUNRACE" => Some(Self::GunRace),
            "COOP_SIEGE" => Some(Self::CoopSiege),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Deathmatch => "DEATHMATCH",
            Self::GunRace => "GUN RACE",
            Self::CoopSiege => "COOP SIEGE",
        }
    }

    pub fn min_players(self) -> u32 {
        match self {
            Self::Deathmatch => 1,
            Self::GunRace | Self::CoopSiege => 2,
        }
    }

    pub fn max_players(self) -> u32 {
        match self {
            Self::Deathmatch | Self::GunRace => 8,
            Self::CoopSiege => 4,
        }
    }

    pub fn is_pve(self) -> bool {
        matches!(self, Self::CoopSiege)
    }
}

/// Room mode descriptor broadcast in `welcome.mode` (protocol >= 2).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModeConfig {
    pub id: String,
    pub label: String,
    pub team_mode: String,
    pub pve: bool,
    pub min_players: u32,
    pub max_players: u32,
    #[serde(default)]
    pub player_count: u32,
}

impl ModeConfig {
    pub fn game_mode(&self) -> Option<GameMode> {
        GameMode::from_wire(&self.id)
    }
}

/// Per-player GUNRACE progression carried inside `mode_state.data.gunrace`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GunRacePlayerProgress {
    /// Current weapon tier index (0-based; rules live in the gameplay crate).
    pub tier: u32,
    #[serde(default)]
    pub kills: u32,
    /// Set once this player cleared the last tier.
    #[serde(default)]
    pub finished: bool,
}

/// GUNRACE mode snapshot: weapon tier + kill progress keyed by network id.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GunRaceState {
    #[serde(default)]
    pub players: BTreeMap<u32, GunRacePlayerProgress>,
}

/// A player waiting for a revive inside `mode_state.data.coop_siege`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DownedPlayer {
    pub id: u32,
    #[serde(default)]
    pub bleed_out: f32,
    #[serde(default)]
    pub rescue_progress: f32,
}

/// COOP_SIEGE mode snapshot: shared core, wave progress and downed players.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CoopSiegeState {
    pub core_hp: f32,
    #[serde(default)]
    pub core_hp_max: f32,
    #[serde(default)]
    pub wave: u32,
    #[serde(default)]
    pub wave_total: u32,
    /// Free-form wave phase label owned by the gameplay crate (e.g. "combat").
    #[serde(default)]
    pub phase: String,
    #[serde(default)]
    pub downed: Vec<DownedPlayer>,
}

/// Opaque mode payload. Unknown namespaces round-trip through [`ModeStateData::Raw`]
/// so newer gameplay payloads do not break older clients.
#[derive(Clone, Debug)]
pub enum ModeStateData {
    GunRace(GunRaceState),
    CoopSiege(CoopSiegeState),
    Raw(serde_json::Value),
}

impl ModeStateData {
    /// Namespaced payload object placed in `mode_state.data`.
    pub fn to_wire(&self) -> serde_json::Value {
        match self {
            Self::GunRace(state) => serde_json::json!({ "gunrace": state }),
            Self::CoopSiege(state) => serde_json::json!({ "coop_siege": state }),
            Self::Raw(value) => value.clone(),
        }
    }

    /// Parse a `mode_state.data` object, keeping unknown payloads as [`Self::Raw`].
    pub fn from_wire(value: &serde_json::Value) -> Self {
        if let Some(gunrace) = value.get("gunrace") {
            if let Ok(state) = serde_json::from_value::<GunRaceState>(gunrace.clone()) {
                return Self::GunRace(state);
            }
        }
        if let Some(siege) = value.get("coop_siege") {
            if let Ok(state) = serde_json::from_value::<CoopSiegeState>(siege.clone()) {
                return Self::CoopSiege(state);
            }
        }
        Self::Raw(value.clone())
    }

    pub fn gunrace(&self) -> Option<&GunRaceState> {
        match self {
            Self::GunRace(state) => Some(state),
            _ => None,
        }
    }

    pub fn coop_siege(&self) -> Option<&CoopSiegeState> {
        match self {
            Self::CoopSiege(state) => Some(state),
            _ => None,
        }
    }
}

/// Latest authoritative-by-sequence `mode_state` snapshot for the room.
#[derive(Clone, Debug)]
pub struct ModeStateSnapshot {
    /// Monotonic per-room sequence assigned by the Worker.
    pub seq: u64,
    pub mode: String,
    pub source_id: u32,
    pub source_name: String,
    pub data: ModeStateData,
}
