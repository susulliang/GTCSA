//! v0.2 game-mode framework.
//!
//! The three new modes are implemented as deterministic, UI-free rule engines:
//!
//! * [`HuntState`] — single-player PvE contract, driven by `GameApp` directly.
//! * [`GunRaceState`] — 2-8 player FFA ladder.
//! * [`CoopSiegeState`] — 2-4 player PvE wave defense.
//!
//! The multiplayer maintainer owns SFU room lifecycle and the wire protocol.
//! [`ModeRoomConfig`], [`ModeState`] and [`ModeSnapshot`] are the shared contract:
//! feed authoritative events into the state, call [`ModeState::tick`], and publish
//! [`ModeState::snapshot`] to clients.
#![allow(dead_code)]
#![allow(unused_imports)]

mod gunrace;
mod hunt;
mod siege;

pub use gunrace::{
    GUNRACE_DURATION_SECS, GUNRACE_KNIFE_TIER, GUNRACE_LADDER, GUNRACE_MAX_PLAYERS,
    GUNRACE_MIN_PLAYERS, GUNRACE_TIER_COUNT, GunRaceEvent, GunRaceFinishReason, GunRacePhase,
    GunRacePlayer, GunRaceState,
};
pub use hunt::{
    HUNT_DURATION_SECS, HUNT_KILL_HEAL, HUNT_STAGE_BREAK_SECS, HUNT_STARTING_BOUNTY,
    HUNT_TARGET_COUNT, HuntDefeatReason, HuntEvent, HuntPhase, HuntState, HuntTargetKind,
    HuntTargetSpec,
};
pub use siege::{
    CoopSiegeState, SIEGE_BASE_BOTS, SIEGE_BLEEDOUT_SECS, SIEGE_BOTS_PER_WAVE, SIEGE_CORE_MAX_HP,
    SIEGE_MAX_PLAYERS, SIEGE_MIN_PLAYERS, SIEGE_PLAYER_BOT_SCALE, SIEGE_PLAYER_HP_SCALE,
    SIEGE_PREP_SECS, SIEGE_REPAIR_COST, SIEGE_REPAIR_HP, SIEGE_REVIVE_HP, SIEGE_REVIVE_SECS,
    SIEGE_WAVE_HP_SCALE, SIEGE_WAVES, SiegeDefeatReason, SiegeEvent, SiegePhase, SiegePlayer,
    bot_hp_multiplier, wave_bot_count,
};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GameMode {
    BombDefusal,
    FreeForAll,
    Hunt,
    GunRace,
    CoopSiege,
}

impl GameMode {
    pub const ALL: [GameMode; 5] = [
        GameMode::BombDefusal,
        GameMode::FreeForAll,
        GameMode::Hunt,
        GameMode::GunRace,
        GameMode::CoopSiege,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::BombDefusal => "bomb",
            Self::FreeForAll => "ffa",
            Self::Hunt => "hunt",
            Self::GunRace => "gunrace",
            Self::CoopSiege => "siege",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::BombDefusal => "BOMB DEFUSAL",
            Self::FreeForAll => "FREE FOR ALL",
            Self::Hunt => "HUNT",
            Self::GunRace => "GUNRACE",
            Self::CoopSiege => "COOP SIEGE",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "bomb" | "bomb_defusal" | "defusal" | "classic" => Some(Self::BombDefusal),
            "ffa" | "free_for_all" | "dm" | "deathmatch" => Some(Self::FreeForAll),
            "hunt" | "pve" => Some(Self::Hunt),
            "gunrace" | "gun_race" | "gg" | "gungame" => Some(Self::GunRace),
            "siege" | "coop_siege" | "coop" => Some(Self::CoopSiege),
            _ => None,
        }
    }

    pub const fn is_single_player(self) -> bool {
        matches!(self, Self::BombDefusal | Self::Hunt)
    }

    pub const fn min_players(self) -> usize {
        match self {
            Self::BombDefusal => 1,
            Self::FreeForAll => 2,
            Self::Hunt => 1,
            Self::GunRace => GUNRACE_MIN_PLAYERS,
            Self::CoopSiege => SIEGE_MIN_PLAYERS,
        }
    }

    pub const fn max_players(self) -> usize {
        match self {
            Self::BombDefusal => 16,
            Self::FreeForAll => 16,
            Self::Hunt => 1,
            Self::GunRace => GUNRACE_MAX_PLAYERS,
            Self::CoopSiege => SIEGE_MAX_PLAYERS,
        }
    }

    pub fn supports_player_count(self, players: usize) -> bool {
        (self.min_players()..=self.max_players()).contains(&players)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModeRoomConfig {
    pub mode: GameMode,
    pub player_count: u8,
    pub map_name: String,
}

impl ModeRoomConfig {
    pub fn new(mode: GameMode, player_count: u8, map_name: impl Into<String>) -> Self {
        Self {
            mode,
            player_count,
            map_name: map_name.into(),
        }
    }

    pub fn validate(&self) -> Result<(), ModeConfigError> {
        if self.map_name.trim().is_empty() {
            return Err(ModeConfigError::EmptyMap);
        }
        let count = self.player_count as usize;
        if !self.mode.supports_player_count(count) {
            return Err(ModeConfigError::PlayerCount {
                mode: self.mode,
                min: self.mode.min_players(),
                max: self.mode.max_players(),
                got: count,
            });
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeConfigError {
    PlayerCount {
        mode: GameMode,
        min: usize,
        max: usize,
        got: usize,
    },
    EmptyMap,
}

impl std::fmt::Display for ModeConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PlayerCount {
                mode,
                min,
                max,
                got,
            } => write!(
                f,
                "{} requires {min}-{max} players, got {got}",
                mode.display_name()
            ),
            Self::EmptyMap => write!(f, "room map name must not be empty"),
        }
    }
}

impl std::error::Error for ModeConfigError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModePhase {
    Waiting,
    Live,
    Intermission,
    Finished,
}

/// Serializable, client-facing state contract for the SFU room.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModeSnapshot {
    pub mode: GameMode,
    pub phase: ModePhase,
    pub time_left: f32,
    pub player_count: u8,
    pub hunt_stage: Option<u8>,
    pub hunt_target: Option<HuntTargetKind>,
    pub hunt_target_hp: Option<f32>,
    pub gunrace_leader: Option<u32>,
    pub siege_wave: Option<u32>,
    pub siege_core_hp: Option<f32>,
    pub siege_bots_remaining: Option<u32>,
}

/// Host-side runtime state for any mode. HUNT uses the same enum in the
/// single-player loop so rules are identical if it is later hosted by the SFU.
#[derive(Clone, Debug)]
pub enum ModeState {
    BombDefusal,
    FreeForAll { time_left: f32 },
    Hunt(HuntState),
    GunRace(GunRaceState),
    CoopSiege(CoopSiegeState),
}

impl ModeState {
    pub fn new(mode: GameMode, player_ids: &[u32]) -> Self {
        match mode {
            GameMode::BombDefusal => Self::BombDefusal,
            GameMode::FreeForAll => Self::FreeForAll { time_left: 600.0 },
            GameMode::Hunt => Self::Hunt(HuntState::new()),
            GameMode::GunRace => Self::GunRace(GunRaceState::new(player_ids)),
            GameMode::CoopSiege => Self::CoopSiege(CoopSiegeState::new(player_ids)),
        }
    }

    pub fn mode(&self) -> GameMode {
        match self {
            Self::BombDefusal => GameMode::BombDefusal,
            Self::FreeForAll { .. } => GameMode::FreeForAll,
            Self::Hunt(_) => GameMode::Hunt,
            Self::GunRace(_) => GameMode::GunRace,
            Self::CoopSiege(_) => GameMode::CoopSiege,
        }
    }

    pub fn hunt(&self) -> Option<&HuntState> {
        match self {
            Self::Hunt(state) => Some(state),
            _ => None,
        }
    }

    pub fn hunt_mut(&mut self) -> Option<&mut HuntState> {
        match self {
            Self::Hunt(state) => Some(state),
            _ => None,
        }
    }

    pub fn gunrace(&self) -> Option<&GunRaceState> {
        match self {
            Self::GunRace(state) => Some(state),
            _ => None,
        }
    }

    pub fn gunrace_mut(&mut self) -> Option<&mut GunRaceState> {
        match self {
            Self::GunRace(state) => Some(state),
            _ => None,
        }
    }

    pub fn siege(&self) -> Option<&CoopSiegeState> {
        match self {
            Self::CoopSiege(state) => Some(state),
            _ => None,
        }
    }

    pub fn siege_mut(&mut self) -> Option<&mut CoopSiegeState> {
        match self {
            Self::CoopSiege(state) => Some(state),
            _ => None,
        }
    }

    /// Drives timers/intermissions for all modes. Authoritative combat events
    /// (kills, deaths, core damage, revives) are applied directly to the concrete
    /// state before calling this.
    pub fn tick(&mut self, dt: f32) -> Vec<ModeEvent> {
        match self {
            Self::BombDefusal => Vec::new(),
            Self::FreeForAll { time_left } => {
                *time_left = (*time_left - dt).max(0.0);
                Vec::new()
            }
            Self::Hunt(state) => state.tick(dt).map(ModeEvent::Hunt).into_iter().collect(),
            Self::GunRace(state) => state.tick(dt).map(ModeEvent::GunRace).into_iter().collect(),
            Self::CoopSiege(state) => state.tick(dt).into_iter().map(ModeEvent::Siege).collect(),
        }
    }

    pub fn snapshot(&self) -> ModeSnapshot {
        let mut snapshot = ModeSnapshot {
            mode: self.mode(),
            phase: ModePhase::Live,
            time_left: 0.0,
            player_count: 1,
            hunt_stage: None,
            hunt_target: None,
            hunt_target_hp: None,
            gunrace_leader: None,
            siege_wave: None,
            siege_core_hp: None,
            siege_bots_remaining: None,
        };
        match self {
            Self::BombDefusal => {}
            Self::FreeForAll { time_left } => snapshot.time_left = *time_left,
            Self::Hunt(state) => {
                snapshot.phase = match state.phase {
                    HuntPhase::Hunting => ModePhase::Live,
                    HuntPhase::TargetDown => ModePhase::Intermission,
                    HuntPhase::Victory | HuntPhase::Defeat => ModePhase::Finished,
                };
                snapshot.time_left = state.time_left;
                snapshot.hunt_stage = Some(state.stage_number() as u8);
                snapshot.hunt_target = state.current_target();
                snapshot.hunt_target_hp = Some(state.target_hp);
            }
            Self::GunRace(state) => {
                snapshot.phase = match state.phase {
                    GunRacePhase::Racing => ModePhase::Live,
                    GunRacePhase::Finished => ModePhase::Finished,
                };
                snapshot.time_left = state.time_left;
                snapshot.player_count = state.player_count().min(u8::MAX as usize) as u8;
                snapshot.gunrace_leader = state.leader();
            }
            Self::CoopSiege(state) => {
                snapshot.phase = match state.phase {
                    SiegePhase::Preparing => ModePhase::Intermission,
                    SiegePhase::Active => ModePhase::Live,
                    SiegePhase::Victory | SiegePhase::Defeat => ModePhase::Finished,
                };
                snapshot.time_left = if state.phase == SiegePhase::Preparing {
                    state.phase_timer
                } else {
                    0.0
                };
                snapshot.player_count = state.player_count().min(u8::MAX as usize) as u8;
                snapshot.siege_wave = Some(state.wave);
                snapshot.siege_core_hp = Some(state.core_hp);
                snapshot.siege_bots_remaining = Some(state.bots_remaining);
            }
        }
        snapshot
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ModeEvent {
    Hunt(HuntEvent),
    GunRace(GunRaceEvent),
    Siege(SiegeEvent),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_ids_round_trip() {
        for mode in GameMode::ALL {
            assert_eq!(GameMode::from_id(mode.id()), Some(mode));
        }
        assert_eq!(GameMode::from_id("GUN-RACE"), Some(GameMode::GunRace));
        assert_eq!(GameMode::from_id("unknown"), None);
    }

    #[test]
    fn room_config_enforces_player_bounds() {
        assert!(
            ModeRoomConfig::new(GameMode::Hunt, 1, "HK CYBERPUNK")
                .validate()
                .is_ok()
        );
        assert!(
            ModeRoomConfig::new(GameMode::GunRace, 8, "HK CYBERPUNK")
                .validate()
                .is_ok()
        );
        assert!(
            ModeRoomConfig::new(GameMode::GunRace, 9, "HK CYBERPUNK")
                .validate()
                .is_err()
        );
        assert!(
            ModeRoomConfig::new(GameMode::CoopSiege, 1, "HK CYBERPUNK")
                .validate()
                .is_err()
        );
        assert!(
            ModeRoomConfig::new(GameMode::CoopSiege, 5, "HK CYBERPUNK")
                .validate()
                .is_err()
        );
        assert!(
            ModeRoomConfig::new(GameMode::Hunt, 1, " ")
                .validate()
                .is_err()
        );
    }

    #[test]
    fn mode_state_builds_and_snapshots_each_mode() {
        let hunt = ModeState::new(GameMode::Hunt, &[0]);
        assert_eq!(hunt.snapshot().mode, GameMode::Hunt);
        assert_eq!(hunt.snapshot().hunt_stage, Some(1));

        let race = ModeState::new(GameMode::GunRace, &[1, 2, 3, 4]);
        let snap = race.snapshot();
        assert_eq!(snap.player_count, 4);
        assert_eq!(snap.gunrace_leader, Some(1));

        let siege = ModeState::new(GameMode::CoopSiege, &[1, 2]);
        let snap = siege.snapshot();
        assert_eq!(snap.siege_wave, Some(1));
        assert_eq!(snap.siege_core_hp, Some(SIEGE_CORE_MAX_HP));
        assert_eq!(snap.phase, ModePhase::Intermission);
    }

    #[test]
    fn hunt_events_surface_through_mode_state() {
        let mut state = ModeState::new(GameMode::Hunt, &[0]);
        let events = state.tick(HUNT_DURATION_SECS + 1.0);
        assert_eq!(
            events,
            vec![ModeEvent::Hunt(HuntEvent::Defeat {
                reason: HuntDefeatReason::TimeExpired
            })]
        );
        assert_eq!(state.snapshot().phase, ModePhase::Finished);
    }
}
