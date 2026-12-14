//! Versioned lobby wire protocol shared with `workers/gtcsa-sfu`.
//!
//! Protocol v2 adds an immutable room mode (`GUNRACE` / `COOP_SIEGE`, with
//! `DEATHMATCH` kept as the legacy default) and a generic `mode_state`
//! broadcast channel. The channel only transports state snapshots: all
//! gameplay rules stay in the `GTCSA` crate.
//!
//! Protocol v3 adds the 1-4 player extraction raid room (`RAID`), a
//! server-anchored 25 minute raid clock, extraction point / signal smoke
//! snapshots, teammate-recoverable death drops and a durable stash channel
//! backed by Durable Object SQLite. Everything is additive: v2 clients keep
//! the v2 surface and never see v3 frames.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Protocol version spoken by this client build.
pub const PROTOCOL_VERSION: u16 = 3;

/// Single mode enum shared by the gameplay rules, the local HUD and the SFU
/// wire protocol. The gameplay crate owns the rules; this crate owns the
/// identity so no crate has to redefine it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GameMode {
    /// Classic single-player bomb defusal.
    BombDefusal,
    /// Free-for-all deathmatch (the legacy v1 room mode, wire id `DEATHMATCH`).
    FreeForAll,
    /// Single-player PvE bounty contract.
    Hunt,
    /// Free-for-all gun progression race, 2-8 players.
    GunRace,
    /// Two-to-four player PvE siege with a shared core.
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

    /// Lowercase CLI id (`--mode`).
    pub const fn id(self) -> &'static str {
        match self {
            Self::BombDefusal => "bomb",
            Self::FreeForAll => "ffa",
            Self::Hunt => "hunt",
            Self::GunRace => "gunrace",
            Self::CoopSiege => "siege",
        }
    }

    /// Long uppercase name for menus and the status banner.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::BombDefusal => "BOMB DEFUSAL",
            Self::FreeForAll => "FREE FOR ALL",
            Self::Hunt => "HUNT",
            Self::GunRace => "GUNRACE",
            Self::CoopSiege => "COOP SIEGE",
        }
    }

    /// Short uppercase label used by the HUD.
    pub const fn label(self) -> &'static str {
        match self {
            Self::BombDefusal => "BOMB DEFUSAL",
            Self::FreeForAll => "DEATHMATCH",
            Self::Hunt => "HUNT",
            Self::GunRace => "GUN RACE",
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

    /// Uppercase room mode id used on the wire (`mode` query param / `mode.id`).
    pub fn as_wire(self) -> &'static str {
        match self {
            Self::BombDefusal => "BOMB_DEFUSAL",
            Self::FreeForAll => "DEATHMATCH",
            Self::Hunt => "HUNT",
            Self::GunRace => "GUNRACE",
            Self::CoopSiege => "COOP_SIEGE",
        }
    }

    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "DEATHMATCH" | "FFA" | "FREE_FOR_ALL" => Some(Self::FreeForAll),
            "GUNRACE" | "GUN_RACE" => Some(Self::GunRace),
            "COOP_SIEGE" | "SIEGE" => Some(Self::CoopSiege),
            "HUNT" => Some(Self::Hunt),
            "BOMB_DEFUSAL" | "BOMB" => Some(Self::BombDefusal),
            _ => None,
        }
    }

    pub const fn is_single_player(self) -> bool {
        matches!(self, Self::BombDefusal | Self::Hunt)
    }

    pub const fn is_pve(self) -> bool {
        matches!(self, Self::Hunt | Self::CoopSiege)
    }

    pub const fn min_players(self) -> usize {
        match self {
            Self::BombDefusal | Self::Hunt => 1,
            Self::FreeForAll | Self::GunRace | Self::CoopSiege => 2,
        }
    }

    pub const fn max_players(self) -> usize {
        match self {
            Self::BombDefusal | Self::FreeForAll => 16,
            Self::Hunt => 1,
            Self::GunRace => 8,
            Self::CoopSiege => 4,
        }
    }

    pub fn supports_player_count(self, players: usize) -> bool {
        (self.min_players()..=self.max_players()).contains(&players)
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
pub struct GunRacePlayerNet {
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
pub struct GunRaceNetState {
    #[serde(default)]
    pub players: BTreeMap<u32, GunRacePlayerNet>,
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
pub struct CoopSiegeNetState {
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
    GunRace(GunRaceNetState),
    CoopSiege(CoopSiegeNetState),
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
            if let Ok(state) = serde_json::from_value::<GunRaceNetState>(gunrace.clone()) {
                return Self::GunRace(state);
            }
        }
        if let Some(siege) = value.get("coop_siege") {
            if let Ok(state) = serde_json::from_value::<CoopSiegeNetState>(siege.clone()) {
                return Self::CoopSiege(state);
            }
        }
        Self::Raw(value.clone())
    }

    pub fn gunrace(&self) -> Option<&GunRaceNetState> {
        match self {
            Self::GunRace(state) => Some(state),
            _ => None,
        }
    }

    pub fn coop_siege(&self) -> Option<&CoopSiegeNetState> {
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

// ---------------------------------------------------------------------------
// Protocol 3: extraction raid room, extraction points and durable stash.
// ---------------------------------------------------------------------------

/// Wire id of the v3 extraction raid room.
///
/// `RAID` is deliberately not a [`GameMode`]: the room lifecycle, clock and
/// persistence live in the SFU, while the raid rules themselves are contributed
/// by the gameplay crate. Keeping the ids apart lets both evolve independently.
pub const RAID_MODE_ID: &str = "RAID";

/// Server-anchored raid length: 25 minutes.
pub const RAID_DURATION_SECS: u32 = 25 * 60;

/// Canonical extraction points: `(wire id, HUD label)`.
pub const RAID_EXTRACTIONS: [(&str, &str); 3] = [
    ("MID_LEVELS_HELIPAD", "MID-LEVELS HELIPAD"),
    ("STAR_FERRY_PIER_TUNNEL", "STAR FERRY PIER TUNNEL"),
    ("MTR_EMERGENCY_EXIT", "MTR EMERGENCY EXIT"),
];

/// Raid phase labels understood by the wire. Gameplay owns the transitions.
pub mod raid_phase {
    pub const PREPARING: &str = "preparing";
    pub const LIVE: &str = "live";
    pub const EXTRACTED: &str = "extracted";
    pub const FAILED: &str = "failed";
}

/// Room mode requested when connecting. v3 adds [`RoomMode::Raid`] next to the
/// protocol-2 [`GameMode`] rooms without changing the [`GameMode`] enum.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RoomMode {
    Game(GameMode),
    Raid,
}

impl RoomMode {
    /// Uppercase room id used by the `mode` query parameter.
    pub fn as_wire(self) -> &'static str {
        match self {
            Self::Game(mode) => mode.as_wire(),
            Self::Raid => RAID_MODE_ID,
        }
    }

    pub fn from_wire(raw: &str) -> Option<Self> {
        if raw.trim().eq_ignore_ascii_case(RAID_MODE_ID) {
            Some(Self::Raid)
        } else {
            GameMode::from_wire(raw).map(Self::Game)
        }
    }

    /// Gameplay mode for classic rooms; `None` for the raid room.
    pub const fn game_mode(self) -> Option<GameMode> {
        match self {
            Self::Game(mode) => Some(mode),
            Self::Raid => None,
        }
    }
}

impl From<GameMode> for RoomMode {
    fn from(mode: GameMode) -> Self {
        Self::Game(mode)
    }
}

/// Extraction point lifecycle. `Unknown` keeps newer server states readable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExtractionState {
    #[default]
    Locked,
    Open,
    Closing,
    Closed,
    Unknown,
}

impl ExtractionState {
    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::Locked => "locked",
            Self::Open => "open",
            Self::Closing => "closing",
            Self::Closed => "closed",
            Self::Unknown => "unknown",
        }
    }

    pub fn from_wire(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "locked" => Self::Locked,
            "open" => Self::Open,
            "closing" => Self::Closing,
            "closed" => Self::Closed,
            _ => Self::Unknown,
        }
    }

    /// Whether a squad can still extract through the point.
    pub const fn is_usable(self) -> bool {
        matches!(self, Self::Open | Self::Closing)
    }
}

/// One dynamic extraction point inside `raid_state.data.extractions`.
///
/// `state` stays a string on the wire so a newer Worker can add states without
/// breaking older clients; use [`Self::state_kind`] for the typed view.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ExtractionPointNet {
    /// Stable id from [`RAID_EXTRACTIONS`].
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub state: String,
    /// Seconds until this point changes state (0 when not counting down).
    #[serde(default)]
    pub countdown: f32,
    /// Signal smoke deployed at the point.
    #[serde(default)]
    pub signal_smoke: bool,
    /// Free-form smoke color label owned by gameplay (e.g. "green").
    #[serde(default)]
    pub smoke_color: String,
}

impl ExtractionPointNet {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            state: ExtractionState::Locked.as_wire().to_string(),
            countdown: 0.0,
            signal_smoke: false,
            smoke_color: String::new(),
        }
    }

    pub fn state_kind(&self) -> ExtractionState {
        ExtractionState::from_wire(&self.state)
    }

    pub fn set_state(&mut self, state: ExtractionState) {
        self.state = state.as_wire().to_string();
    }
}

/// The three canonical points with their initial locked state.
pub fn canonical_extractions() -> Vec<ExtractionPointNet> {
    RAID_EXTRACTIONS
        .iter()
        .map(|(id, label)| ExtractionPointNet::new(*id, *label))
        .collect()
}

/// A stash/raid item. `qty` defaults to 1 so gameplay payloads stay terse.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StashItemNet {
    /// Stable item id owned by gameplay / the weapon table.
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_item_qty")]
    pub qty: u32,
    #[serde(default)]
    pub value: u32,
}

const fn default_item_qty() -> u32 {
    1
}

/// A death drop left in the raid. Teammates recover it by claiming the drop;
/// the gameplay crate decides when a claim is legal, the SFU only syncs it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RaidDropNet {
    /// Room-scoped drop id.
    pub id: u32,
    /// Player that died and dropped the crate.
    pub owner_id: u32,
    #[serde(default)]
    pub owner_name: String,
    #[serde(default)]
    pub pos: [f32; 3],
    #[serde(default)]
    pub credits: u32,
    #[serde(default)]
    pub items: Vec<StashItemNet>,
    /// Set by the teammate that recovered the drop.
    #[serde(default)]
    pub claimed_by: Option<u32>,
}

/// Full raid snapshot published through the `raid_state` channel.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RaidNetState {
    /// Seconds left on the 25 minute clock (kept in sync with the session).
    #[serde(default)]
    pub time_left: f32,
    /// One of [`raid_phase`].
    #[serde(default)]
    pub phase: String,
    #[serde(default)]
    pub extractions: Vec<ExtractionPointNet>,
    #[serde(default)]
    pub drops: Vec<RaidDropNet>,
}

impl RaidNetState {
    pub fn extraction(&self, id: &str) -> Option<&ExtractionPointNet> {
        self.extractions.iter().find(|point| point.id == id)
    }

    pub fn extraction_mut(&mut self, id: &str) -> Option<&mut ExtractionPointNet> {
        self.extractions.iter_mut().find(|point| point.id == id)
    }

    /// Drops that stay lootable (nobody recovered them yet).
    pub fn recoverable_drops(&self) -> impl Iterator<Item = &RaidDropNet> {
        self.drops.iter().filter(|drop| drop.claimed_by.is_none())
    }
}

/// Latest authoritative-by-sequence `raid_state` snapshot for the room.
#[derive(Clone, Debug, PartialEq)]
pub struct RaidStateSnapshot {
    pub seq: u64,
    pub source_id: u32,
    pub source_name: String,
    /// Server timestamp in unix milliseconds.
    pub ts: u64,
    pub state: RaidNetState,
}

/// Server-anchored raid session. Clients derive the shared clock from
/// `ends_at - server_time`, so a late joiner sees the same countdown.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RaidSessionNet {
    pub raid_id: String,
    /// Unix ms when the raid started.
    pub started_at: u64,
    /// Unix ms when the raid auto-fails.
    pub ends_at: u64,
    #[serde(default)]
    pub duration_secs: u32,
    /// Server clock at the time this frame was produced.
    #[serde(default)]
    pub server_time: u64,
}

impl RaidSessionNet {
    /// Countdown in seconds, clamped at zero.
    pub fn time_left_secs(&self, now_ms: u64) -> f32 {
        self.ends_at.saturating_sub(now_ms) as f32 / 1000.0
    }

    pub fn elapsed_secs(&self, now_ms: u64) -> f32 {
        now_ms.saturating_sub(self.started_at) as f32 / 1000.0
    }

    pub fn is_expired(&self, now_ms: u64) -> bool {
        now_ms >= self.ends_at
    }
}

/// Durable player stash persisted by the Worker's SQLite-backed Durable Object.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StashNet {
    #[serde(default)]
    pub player_id: String,
    #[serde(default)]
    pub credits: u64,
    /// Optimistic-concurrency revision; bumped on every server-side write.
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub items: Vec<StashItemNet>,
    /// Equipped loadout slots (item ids), persisted with the stash.
    #[serde(default)]
    pub equipped: Vec<String>,
    /// Server timestamp of the last write.
    #[serde(default)]
    pub updated_at: u64,
}

impl StashNet {
    /// Sum of `value * qty` over all stored items.
    pub fn items_value(&self) -> u64 {
        self.items
            .iter()
            .map(|item| u64::from(item.value) * u64::from(item.qty))
            .sum()
    }

    pub fn item(&self, id: &str) -> Option<&StashItemNet> {
        self.items.iter().find(|item| item.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mode_round_trips_through_the_wire_id() {
        for mode in GameMode::ALL {
            assert_eq!(GameMode::from_wire(mode.as_wire()), Some(mode));
            assert_eq!(GameMode::from_id(mode.id()), Some(mode));
        }
        assert_eq!(
            GameMode::from_wire("DEATHMATCH"),
            Some(GameMode::FreeForAll)
        );
        assert_eq!(GameMode::from_wire("coop_siege"), Some(GameMode::CoopSiege));
        assert_eq!(GameMode::from_wire("nope"), None);
    }

    #[test]
    fn room_mode_bounds_match_the_gameplay_rules() {
        assert_eq!(GameMode::GunRace.min_players(), 2);
        assert_eq!(GameMode::GunRace.max_players(), 8);
        assert_eq!(GameMode::CoopSiege.min_players(), 2);
        assert_eq!(GameMode::CoopSiege.max_players(), 4);
        assert!(GameMode::CoopSiege.is_pve());
        assert!(!GameMode::GunRace.is_pve());
    }

    #[test]
    fn mode_config_resolves_the_game_mode() {
        let cfg = ModeConfig {
            id: "COOP_SIEGE".into(),
            label: "COOP SIEGE".into(),
            team_mode: "coop".into(),
            pve: true,
            min_players: 2,
            max_players: 4,
            player_count: 3,
        };
        assert_eq!(cfg.game_mode(), Some(GameMode::CoopSiege));
    }

    #[test]
    fn unknown_mode_payloads_survive_as_raw() {
        let raw = serde_json::json!({ "future_mode": { "score": 7 } });
        let data = ModeStateData::from_wire(&raw);
        assert!(data.gunrace().is_none());
        assert!(data.coop_siege().is_none());
        assert_eq!(data.to_wire(), raw);
    }

    #[test]
    fn gunrace_payload_round_trips() {
        let mut state = GunRaceNetState::default();
        state.players.insert(
            3,
            GunRacePlayerNet {
                tier: 4,
                kills: 6,
                finished: false,
            },
        );
        let wire = ModeStateData::GunRace(state).to_wire();
        let parsed = ModeStateData::from_wire(&wire);
        let back = parsed.gunrace().expect("gunrace payload");
        assert_eq!(back.players.get(&3).map(|p| p.tier), Some(4));
        assert_eq!(back.players.get(&3).map(|p| p.kills), Some(6));
    }

    #[test]
    fn protocol_three_keeps_raid_separate_from_game_modes() {
        assert_eq!(PROTOCOL_VERSION, 3);
        assert_eq!(RoomMode::Raid.as_wire(), "RAID");
        assert_eq!(RoomMode::from_wire("raid"), Some(RoomMode::Raid));
        assert_eq!(
            RoomMode::from_wire("COOP_SIEGE"),
            Some(RoomMode::Game(GameMode::CoopSiege))
        );
        assert_eq!(RoomMode::Raid.game_mode(), None);
        assert_eq!(
            RoomMode::from(GameMode::GunRace).game_mode(),
            Some(GameMode::GunRace)
        );
        // Every protocol-2 room mode still round-trips.
        for mode in GameMode::ALL {
            let room = RoomMode::from(mode);
            assert_eq!(RoomMode::from_wire(room.as_wire()), Some(room));
        }
    }

    #[test]
    fn canonical_extractions_cover_the_three_helipad_pier_tunnel_and_mtr_points() {
        let points = canonical_extractions();
        assert_eq!(points.len(), 3);
        let ids: Vec<&str> = points.iter().map(|point| point.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "MID_LEVELS_HELIPAD",
                "STAR_FERRY_PIER_TUNNEL",
                "MTR_EMERGENCY_EXIT"
            ]
        );
        assert!(points.iter().all(|point| !point.label.is_empty()));
        assert!(points
            .iter()
            .all(|point| point.state_kind() == ExtractionState::Locked));
    }

    #[test]
    fn extraction_states_parse_open_and_closing_as_usable() {
        assert_eq!(
            ExtractionState::from_wire("OPEN"),
            ExtractionState::Open
        );
        assert_eq!(
            ExtractionState::from_wire("closing"),
            ExtractionState::Closing
        );
        assert!(ExtractionState::Open.is_usable());
        assert!(ExtractionState::Closing.is_usable());
        assert!(!ExtractionState::Locked.is_usable());
        assert_eq!(
            ExtractionState::from_wire("future-state"),
            ExtractionState::Unknown
        );
        for state in [
            ExtractionState::Locked,
            ExtractionState::Open,
            ExtractionState::Closing,
            ExtractionState::Closed,
        ] {
            assert_eq!(ExtractionState::from_wire(state.as_wire()), state);
        }
    }

    #[test]
    fn raid_state_round_trips_with_drops_and_smoke() {
        let mut state = RaidNetState {
            time_left: 1320.5,
            phase: raid_phase::LIVE.to_string(),
            extractions: canonical_extractions(),
            drops: vec![RaidDropNet {
                id: 7,
                owner_id: 2,
                owner_name: "Alpha".into(),
                pos: [1.0, 2.0, 3.0],
                credits: 450,
                items: vec![StashItemNet {
                    id: "smg_mp5".into(),
                    name: "MP5".into(),
                    qty: 2,
                    value: 300,
                }],
                claimed_by: None,
            }],
        };
        let helipad = state.extraction_mut("MID_LEVELS_HELIPAD").unwrap();
        helipad.set_state(ExtractionState::Open);
        helipad.countdown = 45.0;
        helipad.signal_smoke = true;
        helipad.smoke_color = "green".into();

        let wire = serde_json::to_value(&state).unwrap();
        let parsed: RaidNetState = serde_json::from_value(wire).unwrap();
        assert_eq!(parsed, state);
        assert_eq!(parsed.recoverable_drops().count(), 1);
        let point = parsed.extraction("MID_LEVELS_HELIPAD").unwrap();
        assert!(point.state_kind().is_usable());
        assert!(point.signal_smoke);
        assert_eq!(point.countdown, 45.0);

        let mut claimed = parsed;
        claimed.drops[0].claimed_by = Some(3);
        assert_eq!(claimed.recoverable_drops().count(), 0);
    }

    #[test]
    fn raid_session_countdown_is_anchored_to_server_time() {
        let session = RaidSessionNet {
            raid_id: "1234-1".into(),
            started_at: 1_000_000,
            ends_at: 1_000_000 + u64::from(RAID_DURATION_SECS) * 1000,
            duration_secs: RAID_DURATION_SECS,
            server_time: 1_600_000,
        };
        assert_eq!(session.elapsed_secs(1_600_000), 600.0);
        assert_eq!(
            session.time_left_secs(1_600_000),
            (RAID_DURATION_SECS as f32) - 600.0
        );
        assert!(!session.is_expired(1_600_000));
        assert!(session.is_expired(session.ends_at));
        assert_eq!(session.time_left_secs(session.ends_at + 5_000), 0.0);
    }

    #[test]
    fn stash_defaults_missing_quantity_and_round_trips() {
        let wire = serde_json::json!({
            "player_id": "Alpha",
            "credits": 1200,
            "revision": 4,
            "items": [{ "id": "rifle_ak", "value": 900 }],
            "equipped": ["rifle_ak"]
        });
        let stash: StashNet = serde_json::from_value(wire).unwrap();
        assert_eq!(stash.items[0].qty, 1);
        assert_eq!(stash.items_value(), 900);
        assert!(stash.item("rifle_ak").is_some());
        assert_eq!(stash.equipped, vec!["rifle_ak".to_string()]);
        let back: StashNet = serde_json::from_value(serde_json::to_value(&stash).unwrap()).unwrap();
        assert_eq!(back, stash);
    }
}
