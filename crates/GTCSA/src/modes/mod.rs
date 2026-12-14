//! v0.2 game-mode framework.
//!
//! The three new modes are implemented as deterministic, UI-free rule engines:
//!
//! * [`HuntState`] — single-player PvE contract, driven by `GameApp` directly.
//! * [`GunRaceState`] — 2-8 player FFA ladder.
//! * [`CoopSiegeState`] — 2-4 player PvE wave defense.
//!
//! v0.2.2 adds [`GtaState`] — the single-player open-city loop (wanted heat,
//! fixer contracts, street events) with the Phase 3 prop / Phase 4 cohort seams.
//!
//! The multiplayer maintainer owns SFU room lifecycle and the wire protocol.
//! [`ModeRoomConfig`], [`ModeState`] and [`ModeSnapshot`] are the shared contract:
//! feed authoritative events into the state, call [`ModeState::tick`], and publish
//! [`ModeState::snapshot`] to clients.
#![allow(dead_code)]
#![allow(unused_imports)]

mod gta;
mod gunrace;
mod hunt;
mod raid;
mod siege;

pub use gta::{
    AlarmBanner, AlarmKind, BribeError, BribeReceipt, EscapeZone, FixerId, GTA_BRIBE_COST_PER_STAR,
    GTA_BRIBE_HOLD_SECS, GTA_BRIBE_SUPPRESS_SECS, GTA_BRIBE_TERMINAL_COOLDOWN_SECS,
    GTA_HEAT_DECAY_PER_SEC, GTA_HEAT_GRACE_SECS, GTA_HEAT_STAR_THRESHOLDS, GTA_MAX_ACTIVE_EVENTS,
    GTA_MAX_HEAT, GTA_MAX_HEAT_STARS, GTA_MIDLEVELS_MIN_Y, GTA_MTR_ZONE_CENTER,
    GTA_MTR_ZONE_RADIUS, GTA_REGISTER_CASH, GTA_REGISTER_HOLD_SECS, GTA_SAFE_CASH,
    GTA_SAFE_HOLD_SECS, GTA_STARTING_CASH, GTA_STARTING_REPUTATION, GTA_STASH_SPLIT_PERCENT,
    GTA_STREET_EVENT_DURATION_SECS, GTA_STREET_EVENT_INTERVAL_SECS, GangCohort, GangFaction,
    GtaEvent, GtaMissionView, GtaPhase, GtaProfile, GtaResponse, GtaSnapshot, GtaStash,
    GtaStashStore, GtaState, HeatChange, HeatCrime, HeatTier, MemoryGtaStash, Mission, MissionId,
    MissionPayout, MissionPhase, ResponseDirective, ResponseSpawn, ResponseUnit, RobberyOutcome,
    RobberyProp, RobberyPropKind, RobberySpec, StreetEvent, StreetEventKind, StreetEventReward,
    StreetEventSchedule, StreetEventState, WantedHeat, escape_zone_at, ray_sphere_hit,
    robbery_specs,
};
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
pub use raid::{
    ALL_LOOT, ContainerKind, LootContainer, LootItem, MemoryStash, RAID_DURATION_SECS,
    RAID_EXTRACT_OPEN_SECS, RAID_EXTRACT_SECS, RAID_EXTRACT_WINDOW_SECS, RAID_MAX_SQUAD,
    RAID_RECOVERY_SECS, RAID_SURVIVAL_BONUS, RaidExtraction, RaidFailure, RaidPhase, RaidProfile,
    RaidReward, RaidSquadMember, RaidState, StashStore,
};
pub use siege::{
    CoopSiegeState, SIEGE_BASE_BOTS, SIEGE_BLEEDOUT_SECS, SIEGE_BOTS_PER_WAVE, SIEGE_CORE_MAX_HP,
    SIEGE_MAX_PLAYERS, SIEGE_MIN_PLAYERS, SIEGE_PLAYER_BOT_SCALE, SIEGE_PLAYER_HP_SCALE,
    SIEGE_PREP_SECS, SIEGE_REPAIR_COST, SIEGE_REPAIR_HP, SIEGE_REVIVE_HP, SIEGE_REVIVE_SECS,
    SIEGE_WAVE_HP_SCALE, SIEGE_WAVES, SiegeDefeatReason, SiegeEvent, SiegePhase, SiegePlayer,
    bot_hp_multiplier, wave_bot_count,
};

use serde::{Deserialize, Serialize};

/// The mode identity lives in `engine_core` so the gameplay rules, the local
/// HUD and the SFU wire protocol all share one definition.
pub use engine_core::GameMode;

/// Wire state bridge: gameplay states produce the `engine_core` payloads that
/// `NetClient::send_mode_state` broadcasts, and inbound `mode_state` frames are
/// folded back into the local rule state.
impl From<&GunRaceState> for engine_core::GunRaceNetState {
    fn from(state: &GunRaceState) -> Self {
        let mut players = std::collections::BTreeMap::new();
        for player in &state.players {
            players.insert(
                player.id,
                engine_core::GunRacePlayerNet {
                    tier: player.tier as u32,
                    kills: player.kills,
                    finished: state.phase == GunRacePhase::Finished
                        && state.winner == Some(player.id),
                },
            );
        }
        Self { players }
    }
}

impl From<&CoopSiegeState> for engine_core::CoopSiegeNetState {
    fn from(state: &CoopSiegeState) -> Self {
        Self {
            core_hp: state.core_hp,
            core_hp_max: SIEGE_CORE_MAX_HP,
            wave: state.wave as u32,
            wave_total: SIEGE_WAVES as u32,
            phase: match state.phase {
                SiegePhase::Preparing => "preparing".to_string(),
                SiegePhase::Active => "active".to_string(),
                SiegePhase::Victory => "victory".to_string(),
                SiegePhase::Defeat => "defeat".to_string(),
            },
            downed: state
                .players
                .iter()
                .filter(|p| p.downed)
                .map(|p| engine_core::DownedPlayer {
                    id: p.id,
                    bleed_out: p.bleedout,
                    rescue_progress: p.revive_progress,
                })
                .collect(),
        }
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
    Gta(GtaState),
}

impl ModeState {
    pub fn new(mode: GameMode, player_ids: &[u32]) -> Self {
        match mode {
            GameMode::BombDefusal => Self::BombDefusal,
            GameMode::FreeForAll => Self::FreeForAll { time_left: 600.0 },
            GameMode::Hunt => Self::Hunt(HuntState::new()),
            GameMode::GunRace => Self::GunRace(GunRaceState::new(player_ids)),
            GameMode::CoopSiege => Self::CoopSiege(CoopSiegeState::new(player_ids)),
            GameMode::Gta => Self::Gta(GtaState::new()),
        }
    }

    pub fn mode(&self) -> GameMode {
        match self {
            Self::BombDefusal => GameMode::BombDefusal,
            Self::FreeForAll { .. } => GameMode::FreeForAll,
            Self::Hunt(_) => GameMode::Hunt,
            Self::GunRace(_) => GameMode::GunRace,
            Self::CoopSiege(_) => GameMode::CoopSiege,
            Self::Gta(_) => GameMode::Gta,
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

    pub fn gta(&self) -> Option<&GtaState> {
        match self {
            Self::Gta(state) => Some(state),
            _ => None,
        }
    }

    pub fn gta_mut(&mut self) -> Option<&mut GtaState> {
        match self {
            Self::Gta(state) => Some(state),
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
            // The open-city host owns the escape zone and the crime hooks; this
            // generic tick only advances the timers with the default street zone.
            Self::Gta(state) => state
                .tick(dt, EscapeZone::Street)
                .into_iter()
                .map(ModeEvent::Gta)
                .collect(),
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
            Self::Gta(state) => {
                // The open city has no match clock; HUD widgets read
                // `ModeState::gta().snapshot()` for heat, cash and contracts.
                snapshot.phase = ModePhase::Live;
                snapshot.time_left = state.schedule.next_in.max(0.0);
            }
        }
        snapshot
    }

    /// Payload broadcast through `NetClient::send_mode_state` for room modes.
    /// `None` for local-only modes (bomb defusal, deathmatch clock).
    pub fn wire_state(&self) -> Option<engine_core::ModeStateData> {
        match self {
            Self::GunRace(state) => Some(engine_core::ModeStateData::GunRace(state.into())),
            Self::CoopSiege(state) => Some(engine_core::ModeStateData::CoopSiege(state.into())),
            Self::Gta(state) => Some(engine_core::ModeStateData::Gta(state.into())),
            _ => None,
        }
    }

    /// Folds an inbound `mode_state` frame into the local rules. Unknown or
    /// mismatched payloads are ignored so newer peers cannot break an old build.
    pub fn apply_remote(&mut self, snapshot: &engine_core::ModeStateSnapshot) {
        match GameMode::from_wire(&snapshot.mode) {
            Some(GameMode::GunRace) => {
                if let engine_core::ModeStateData::GunRace(net) = &snapshot.data {
                    if !matches!(self, Self::GunRace(_)) {
                        *self = Self::GunRace(GunRaceState::new(&[]));
                    }
                    if let Self::GunRace(state) = self {
                        state.apply_net_state(net);
                    }
                }
            }
            Some(GameMode::CoopSiege) => {
                if let engine_core::ModeStateData::CoopSiege(net) = &snapshot.data {
                    if !matches!(self, Self::CoopSiege(_)) {
                        *self = Self::CoopSiege(CoopSiegeState::new(&[]));
                    }
                    if let Self::CoopSiege(state) = self {
                        state.apply_net_state(net);
                    }
                }
            }
            Some(GameMode::Gta) => {
                if let engine_core::ModeStateData::Gta(net) = &snapshot.data {
                    if !matches!(self, Self::Gta(_)) {
                        *self = Self::Gta(GtaState::new());
                    }
                    if let Self::Gta(state) = self {
                        state.apply_remote(net);
                    }
                }
            }
            _ => {}
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ModeEvent {
    Hunt(HuntEvent),
    GunRace(GunRaceEvent),
    Siege(SiegeEvent),
    Gta(GtaEvent),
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

    #[test]
    fn wire_state_publishes_only_room_modes() {
        let race = ModeState::new(GameMode::GunRace, &[1, 2]);
        let data = race.wire_state().expect("gunrace wire data");
        assert_eq!(
            data.gunrace().map(|s| s.players.len()),
            Some(GUNRACE_MIN_PLAYERS)
        );

        let siege = ModeState::new(GameMode::CoopSiege, &[1, 2]);
        let data = siege.wire_state().expect("siege wire data");
        assert_eq!(data.coop_siege().map(|s| s.wave), Some(1));

        assert!(ModeState::new(GameMode::Hunt, &[0]).wire_state().is_none());
        assert!(
            ModeState::new(GameMode::BombDefusal, &[0])
                .wire_state()
                .is_none()
        );
    }

    #[test]
    fn inbound_mode_state_folds_into_gameplay_rules() {
        let mut race = ModeState::new(GameMode::GunRace, &[1, 2]);
        let mut wire = engine_core::GunRaceNetState::default();
        wire.players.insert(
            1,
            engine_core::GunRacePlayerNet {
                tier: 5,
                kills: 9,
                finished: false,
            },
        );
        let snapshot = engine_core::ModeStateSnapshot {
            seq: 7,
            mode: "GUNRACE".to_string(),
            source_id: 1,
            source_name: "P1".to_string(),
            data: engine_core::ModeStateData::GunRace(wire),
        };
        race.apply_remote(&snapshot);
        let player = race.gunrace().unwrap().player(1).unwrap();
        assert_eq!(player.tier, 5);
        assert_eq!(player.kills, 9);
        assert_eq!(player.weapon, GUNRACE_LADDER[5]);

        let mut siege = ModeState::new(GameMode::CoopSiege, &[1, 2]);
        let snapshot = engine_core::ModeStateSnapshot {
            seq: 8,
            mode: "COOP_SIEGE".to_string(),
            source_id: 2,
            source_name: "P2".to_string(),
            data: engine_core::ModeStateData::CoopSiege(engine_core::CoopSiegeNetState {
                core_hp: 512.0,
                core_hp_max: SIEGE_CORE_MAX_HP,
                wave: 3,
                wave_total: SIEGE_WAVES,
                phase: "active".to_string(),
                downed: vec![],
            }),
        };
        siege.apply_remote(&snapshot);
        let state = siege.siege().unwrap();
        assert_eq!(state.core_hp, 512.0);
        assert_eq!(state.wave, 3);
        assert_eq!(state.phase, SiegePhase::Active);
    }

    #[test]
    fn gta_mode_state_publishes_and_folds_open_city_frames() {
        let mut city = ModeState::new(GameMode::Gta, &[0]);
        assert_eq!(city.mode(), GameMode::Gta);
        assert_eq!(city.snapshot().mode, GameMode::Gta);

        let gta = city.gta_mut().expect("gta state");
        gta.accept_mission(MissionId::CanalCourier);
        gta.on_gunshot();
        assert_eq!(gta.phase(), GtaPhase::Contract);

        let data = city.wire_state().expect("gta wire data");
        let wire = data.gta().expect("gta payload");
        assert_eq!(wire.phase, engine_core::net_protocol::gta_phase::CONTRACT);
        // Accepting the contract raises a robbery alarm (30) and the shot (12)
        // crosses the second star threshold.
        assert_eq!(wire.heat_stars, 2);

        let snapshot = engine_core::ModeStateSnapshot {
            seq: 9,
            mode: GameMode::Gta.as_wire().to_string(),
            source_id: 1,
            source_name: "P1".to_string(),
            data,
        };
        let mut remote = ModeState::new(GameMode::Gta, &[0]);
        remote.apply_remote(&snapshot);
        assert_eq!(remote.mode(), GameMode::Gta);
        assert_eq!(remote.gta().unwrap().wanted.stars(), 2);
        assert_eq!(
            remote.gta().unwrap().active_mission().map(|m| m.id),
            Some(MissionId::CanalCourier)
        );

        // Ticking the generic mode state advances the open city with the
        // default street escape zone and surfaces its events.
        let events = remote.tick(GTA_STREET_EVENT_INTERVAL_SECS);
        assert!(matches!(events.first(), Some(ModeEvent::Gta(_))));
    }
}
