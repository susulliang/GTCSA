//! v0.2.2 GTA mode: open-city free roam with wanted heat, fixer contracts,
//! street events and the seams for Phase 3 heist props / Phase 4 gang cohorts.
//!
//! The module is UI-free and deterministic. `main.rs` owns the open-city boot,
//! HUD wiring and prop/cohort spawning; this file owns the rules. Persistence of
//! the safehouse stash sits behind [`GtaStashStore`] so the SFU can back it with
//! the Worker's `StashNet` payload without touching the rules. The future
//! `gta_state` channel serialises [`engine_core::GtaNetState`], which
//! [`GtaState::net_state`] produces and [`GtaState::apply_remote`] folds back.
#![allow(dead_code)]

use glam::Vec3;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Tuning
// ---------------------------------------------------------------------------

/// Highest wanted level the HUD can show.
pub const GTA_MAX_HEAT_STARS: u8 = 5;
/// Heat cap in points; stars are thresholds over this scale.
pub const GTA_MAX_HEAT: f32 = 100.0;
/// Heat needed for each star (index 0 => 1 star). Monotonic, so
/// [`WantedHeat::stars`] is a simple threshold scan.
pub const GTA_HEAT_STAR_THRESHOLDS: [f32; GTA_MAX_HEAT_STARS as usize] =
    [10.0, 30.0, 50.0, 72.0, 90.0];
/// Seconds after the last reported crime before heat starts decaying.
pub const GTA_HEAT_GRACE_SECS: f32 = 6.0;
/// Base decay in heat points per second while cooling down.
pub const GTA_HEAT_DECAY_PER_SEC: f32 = 2.0;
/// Bribe terminal price per wanted star.
pub const GTA_BRIBE_COST_PER_STAR: i32 = 1_500;
/// Window after a bribe where new crimes cannot raise heat.
pub const GTA_BRIBE_SUPPRESS_SECS: f32 = 60.0;
/// Per-terminal cooldown after a successful bribe.
pub const GTA_BRIBE_TERMINAL_COOLDOWN_SECS: f32 = 60.0;
/// Cash inside a store register.
pub const GTA_REGISTER_CASH: i32 = 850;
/// Cash inside a store back-room safe.
pub const GTA_SAFE_CASH: i32 = 2_400;
/// Hold `E` seconds to crack a register.
pub const GTA_REGISTER_HOLD_SECS: f32 = 4.0;
/// Hold `E` seconds to crack a safe.
pub const GTA_SAFE_HOLD_SECS: f32 = 8.0;
/// Hold `E` seconds to pay a bribe terminal.
pub const GTA_BRIBE_HOLD_SECS: f32 = 1.5;
/// How long the alarm banner stays on the HUD.
pub const GTA_ALARM_BANNER_SECS: f32 = 8.0;
/// Street events fire roughly every three minutes.
pub const GTA_STREET_EVENT_INTERVAL_SECS: f32 = 180.0;
/// A street event stays on the map for 90 seconds.
pub const GTA_STREET_EVENT_DURATION_SECS: f32 = 90.0;
/// Never leave more than two street events live at once.
pub const GTA_MAX_ACTIVE_EVENTS: usize = 2;
/// Share of contract money routed to the safehouse stash instead of the wallet.
pub const GTA_STASH_SPLIT_PERCENT: i32 = 25;
pub const GTA_STARTING_CASH: i32 = 500;
pub const GTA_STARTING_REPUTATION: i32 = 0;

// ---------------------------------------------------------------------------
// Wanted heat
// ---------------------------------------------------------------------------

/// Crimes that raise heat. The alarms are hooks the host calls when it sees the
/// matching event (gunfire, a robbed register, a witness, a downed officer).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HeatCrime {
    Gunfire,
    RobberyAlarm,
    CivilianWitness,
    PropDestroyed,
    OfficerDown,
}

impl HeatCrime {
    pub const ALL: [HeatCrime; 5] = [
        HeatCrime::Gunfire,
        HeatCrime::RobberyAlarm,
        HeatCrime::CivilianWitness,
        HeatCrime::PropDestroyed,
        HeatCrime::OfficerDown,
    ];

    pub const fn heat(self) -> f32 {
        match self {
            Self::Gunfire => 12.0,
            Self::RobberyAlarm => 30.0,
            Self::CivilianWitness => 6.0,
            Self::PropDestroyed => 10.0,
            Self::OfficerDown => 45.0,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Gunfire => "GUNFIRE",
            Self::RobberyAlarm => "ROBBERY ALARM",
            Self::CivilianWitness => "WITNESS",
            Self::PropDestroyed => "PROPERTY DAMAGE",
            Self::OfficerDown => "OFFICER DOWN",
        }
    }
}

/// Where the player is hiding. Leaving the street behind breaks police line of
/// sight and speeds up the escape (Mid-Levels alleys and the MTR tunnels are the
/// two v0.2.1 map routes the HUD already labels).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum EscapeZone {
    #[default]
    Street,
    MidLevelsAlley,
    MtrTunnel,
}

impl EscapeZone {
    pub const ALL: [EscapeZone; 3] = [
        EscapeZone::Street,
        EscapeZone::MidLevelsAlley,
        EscapeZone::MtrTunnel,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Street => "STREET",
            Self::MidLevelsAlley => "MID-LEVELS ALLEY",
            Self::MtrTunnel => "MTR TUNNEL",
        }
    }

    /// Line-of-sight broken: patrols cannot keep eyes on the player.
    pub const fn breaks_line_of_sight(self) -> bool {
        !matches!(self, Self::Street)
    }

    /// Multiplier applied to the heat decay rate.
    pub const fn concealment(self) -> f32 {
        match self {
            Self::Street => 1.0,
            // Base rate plus [`GTA_HIDDEN_DECAY_BONUS`].
            Self::MidLevelsAlley => 3.5,
            Self::MtrTunnel => 4.0,
        }
    }
}

/// World-space centre of the MTR emergency-exit tunnel on the v0.2.1 map.
pub const GTA_MTR_ZONE_CENTER: [f32; 3] = [16.0, 0.25, -79.0];
/// Radius around [`GTA_MTR_ZONE_CENTER`] that counts as the MTR tunnel.
pub const GTA_MTR_ZONE_RADIUS: f32 = 12.0;
/// Anything at or above this height is an elevated Mid-Levels deck/alley, so the
/// police lose line of sight down on the street grid.
pub const GTA_MIDLEVELS_MIN_Y: f32 = 5.5;

/// Classifies a player position into the escape zone used by
/// [`WantedHeat::tick`]. Kept as a pure scalar helper so the host can call it
/// every fixed step and tests can cover the map boundaries without a GPU.
pub fn escape_zone_at(pos: [f32; 3]) -> EscapeZone {
    let dx = pos[0] - GTA_MTR_ZONE_CENTER[0];
    let dz = pos[2] - GTA_MTR_ZONE_CENTER[2];
    if dx * dx + dz * dz <= GTA_MTR_ZONE_RADIUS * GTA_MTR_ZONE_RADIUS {
        EscapeZone::MtrTunnel
    } else if pos[1] >= GTA_MIDLEVELS_MIN_Y {
        EscapeZone::MidLevelsAlley
    } else {
        EscapeZone::Street
    }
}

/// Escalation tier. 1-2 stars send patrols to investigate, 3 stars deploys
/// Cyber-SWAT with smoke and flashbangs, 4-5 stars adds armored exos and
/// rooftop snipers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HeatTier {
    #[default]
    Clear,
    PatrolInvestigate,
    CyberSwat,
    ExoResponse,
}

impl HeatTier {
    pub const fn from_stars(stars: u8) -> Self {
        match stars {
            0 => Self::Clear,
            1 | 2 => Self::PatrolInvestigate,
            3 => Self::CyberSwat,
            _ => Self::ExoResponse,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Clear => "CLEAR",
            Self::PatrolInvestigate => "PATROL INVESTIGATING",
            Self::CyberSwat => "CYBER-SWAT",
            Self::ExoResponse => "EXO RESPONSE",
        }
    }

    /// Lowercase id used by [`engine_core::GtaNetState::tier`].
    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::Clear => "clear",
            Self::PatrolInvestigate => "patrol",
            Self::CyberSwat => "cyber_swat",
            Self::ExoResponse => "exo",
        }
    }

    /// Units the host spawns for this tier.
    pub const fn units(self) -> &'static [ResponseUnit] {
        match self {
            Self::Clear => &[],
            Self::PatrolInvestigate => &[ResponseUnit::FootPatrol, ResponseUnit::PatrolCar],
            Self::CyberSwat => &[
                ResponseUnit::CyberSwatVan,
                ResponseUnit::SmokeGrenade,
                ResponseUnit::Flashbang,
            ],
            Self::ExoResponse => &[
                ResponseUnit::ArmoredExo,
                ResponseUnit::RooftopSniper,
                ResponseUnit::CyberSwatVan,
            ],
        }
    }

    /// Armored exos on the field (4-5 stars).
    pub const fn armored_exos(self) -> u32 {
        match self {
            Self::ExoResponse => 1,
            _ => 0,
        }
    }

    /// Rooftop snipers overwatching the streets (4-5 stars).
    pub const fn rooftop_snipers(self) -> u32 {
        match self {
            Self::ExoResponse => 2,
            _ => 0,
        }
    }

    /// Smoke/flashbang entries the Cyber-SWAT tier throws before pushing.
    pub const fn uses_flashbangs(self) -> bool {
        matches!(self, Self::CyberSwat | Self::ExoResponse)
    }
}

/// Concrete police unit kinds the host maps to bots / props.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResponseUnit {
    FootPatrol,
    PatrolCar,
    CyberSwatVan,
    SmokeGrenade,
    Flashbang,
    ArmoredExo,
    RooftopSniper,
}

impl ResponseUnit {
    pub const fn label(self) -> &'static str {
        match self {
            Self::FootPatrol => "FOOT PATROL",
            Self::PatrolCar => "PATROL CAR",
            Self::CyberSwatVan => "CYBER-SWAT VAN",
            Self::SmokeGrenade => "SMOKE",
            Self::Flashbang => "FLASHBANG",
            Self::ArmoredExo => "ARMORED EXO",
            Self::RooftopSniper => "ROOFTOP SNIPER",
        }
    }

    /// Units that need a body on the street. Smoke and flashbang entries are
    /// support effects the host throws instead of spawning a bot.
    pub const fn is_combatant(self) -> bool {
        !matches!(self, Self::SmokeGrenade | Self::Flashbang)
    }
}

/// One spawned police body the host maps to a bot profile and world position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResponseSpawn {
    pub unit: ResponseUnit,
    /// Index into the host's response-anchor list.
    pub anchor: usize,
}

/// Changes the host must apply after a heat-tier change.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ResponseDirective {
    pub tier: HeatTier,
    /// `(slot, spawn)`: spawn into bot slot `slot` so despawns stay slot-stable.
    pub spawn: Vec<(usize, ResponseSpawn)>,
    /// Bot slots that must be cleared (heat dropped or tier shrank).
    pub despawn: Vec<usize>,
}

/// Minimal wanted-response force driven by [`HeatTier::units`].
///
/// The host owns actual bot slots and anchors; this only tracks how many bodies
/// each tier wants and assigns anchors round-robin, so escalation spawns and
/// cooling despawns are deterministic and unit-testable without a GPU.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GtaResponse {
    pub tier: HeatTier,
    pub force: Vec<ResponseSpawn>,
    next_anchor: usize,
}

impl GtaResponse {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reconciles the response force with `tier`. Returns the slots to spawn and
    /// despawn; repeated calls with the same tier are a no-op.
    pub fn sync(&mut self, tier: HeatTier, anchor_count: usize) -> ResponseDirective {
        let units: Vec<ResponseUnit> = tier
            .units()
            .iter()
            .copied()
            .filter(|unit| unit.is_combatant())
            .collect();
        let target = units.len();
        let mut directive = ResponseDirective {
            tier,
            ..Default::default()
        };
        // Overlapping slots swap unit kind in place (a patrol becomes Cyber-SWAT)
        // so the same bot slot is respawned instead of silently keeping the old
        // profile shape.
        let common = self.force.len().min(target);
        for slot in 0..common {
            if self.force[slot].unit != units[slot] {
                self.force[slot].unit = units[slot];
                directive.spawn.push((slot, self.force[slot]));
            }
        }
        if target < self.force.len() {
            directive.despawn = (target..self.force.len()).collect();
            self.force.truncate(target);
        } else if target > self.force.len() {
            for slot in self.force.len()..target {
                let anchor = if anchor_count > 0 {
                    self.next_anchor % anchor_count
                } else {
                    0
                };
                self.next_anchor = self.next_anchor.wrapping_add(1);
                let spawn = ResponseSpawn {
                    unit: units[slot],
                    anchor,
                };
                self.force.push(spawn);
                directive.spawn.push((slot, spawn));
            }
        }
        self.tier = tier;
        directive
    }

    /// Drops the whole force (heat cleared / sandbox restarted).
    pub fn clear(&mut self) -> Vec<usize> {
        let slots = (0..self.force.len()).collect();
        self.force.clear();
        self.tier = HeatTier::Clear;
        slots
    }

    pub fn active_units(&self) -> usize {
        self.force.len()
    }
}

/// Result of reporting a crime or ticking the heat model.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HeatChange {
    pub stars_before: u8,
    pub stars_after: u8,
    /// Heat fully decayed on this tick.
    pub escaped: bool,
}

impl HeatChange {
    pub const fn escalated(self) -> bool {
        self.stars_after > self.stars_before
    }

    pub const fn deescalated(self) -> bool {
        self.stars_after < self.stars_before
    }
}

/// Wanted heat model: 0-5 stars over a 0-100 point scale with a quiet grace
/// period, a line-of-sight escape bonus and bribe suppression.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WantedHeat {
    pub heat: f32,
    /// Seconds since the last reported crime.
    pub quiet_secs: f32,
    /// Remaining bribe suppression window.
    pub suppressed_secs: f32,
}

impl WantedHeat {
    pub fn stars(&self) -> u8 {
        GTA_HEAT_STAR_THRESHOLDS
            .iter()
            .filter(|threshold| self.heat >= **threshold)
            .count() as u8
    }

    pub fn tier(&self) -> HeatTier {
        HeatTier::from_stars(self.stars())
    }

    pub fn is_wanted(&self) -> bool {
        self.heat > 0.0
    }

    pub fn is_suppressed(&self) -> bool {
        self.suppressed_secs > 0.0
    }

    /// Snaps the model to a whole star count (used when folding a remote frame).
    pub fn set_stars(&mut self, stars: u8) {
        self.heat = match stars {
            0 => 0.0,
            s if s >= GTA_MAX_HEAT_STARS => GTA_MAX_HEAT,
            s => GTA_HEAT_STAR_THRESHOLDS[(s - 1) as usize],
        };
        self.quiet_secs = 0.0;
    }

    /// Records a crime. Suppression keeps the meter frozen but still refreshes
    /// the quiet timer, so the player cannot bank a crime through a bribe.
    pub fn report_crime(&mut self, crime: HeatCrime) -> HeatChange {
        let stars_before = self.stars();
        self.quiet_secs = 0.0;
        if !self.is_suppressed() {
            self.heat = (self.heat + crime.heat()).min(GTA_MAX_HEAT);
        }
        HeatChange {
            stars_before,
            stars_after: self.stars(),
            escaped: false,
        }
    }

    /// Advances heat decay. Heat only starts dropping after
    /// [`GTA_HEAT_GRACE_SECS`] of quiet, and hiding in an alley/MTR multiplies
    /// the decay rate.
    pub fn tick(&mut self, dt: f32, zone: EscapeZone) -> HeatChange {
        let stars_before = self.stars();
        let mut escaped = false;
        if dt > 0.0 {
            self.quiet_secs += dt;
            if self.suppressed_secs > 0.0 {
                self.suppressed_secs = (self.suppressed_secs - dt).max(0.0);
            }
            if self.quiet_secs >= GTA_HEAT_GRACE_SECS && self.is_wanted() {
                let rate = GTA_HEAT_DECAY_PER_SEC * zone.concealment();
                self.heat = (self.heat - rate * dt).max(0.0);
                if self.heat <= 0.0 {
                    escaped = true;
                }
            }
        }
        HeatChange {
            stars_before,
            stars_after: self.stars(),
            escaped,
        }
    }

    /// Bribe terminal effect: wipes the meter and opens a suppression window.
    pub fn bribe(&mut self) -> HeatChange {
        let stars_before = self.stars();
        self.heat = 0.0;
        self.quiet_secs = 0.0;
        self.suppressed_secs = GTA_BRIBE_SUPPRESS_SECS;
        HeatChange {
            stars_before,
            stars_after: 0,
            escaped: true,
        }
    }
}

// ---------------------------------------------------------------------------
// Fixers and contracts
// ---------------------------------------------------------------------------

/// Fixers that hand out open-city contracts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FixerId {
    AuntieMei,
    KieranVance,
    ZeroNine,
    BigFai,
}

impl FixerId {
    pub const ALL: [FixerId; 4] = [
        FixerId::AuntieMei,
        FixerId::KieranVance,
        FixerId::ZeroNine,
        FixerId::BigFai,
    ];

    /// Wire / save id.
    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::AuntieMei => "auntie_mei",
            Self::KieranVance => "kieran_vance",
            Self::ZeroNine => "zero_nine",
            Self::BigFai => "big_fai",
        }
    }

    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "auntie_mei" | "mei" => Some(Self::AuntieMei),
            "kieran_vance" | "kieran" | "vance" => Some(Self::KieranVance),
            "zero_nine" | "zeronine" | "09" => Some(Self::ZeroNine),
            "big_fai" | "fai" => Some(Self::BigFai),
            _ => None,
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::AuntieMei => "AUNTIE MEI",
            Self::KieranVance => "KIERAN VANCE",
            Self::ZeroNine => "ZERO-NINE",
            Self::BigFai => "BIG FAI",
        }
    }

    /// Turf the fixer works out of.
    pub const fn district(self) -> &'static str {
        match self {
            Self::AuntieMei => "TEMPLE STREET",
            Self::KieranVance => "CENTRAL",
            Self::ZeroNine => "KOWLOON WIRED",
            Self::BigFai => "KWAI TSING DOCKS",
        }
    }

    pub const fn blurb(self) -> &'static str {
        match self {
            Self::AuntieMei => "STREET TRIBUTE, NO QUESTIONS",
            Self::KieranVance => "SILK SUIT, SHARP LEDGER",
            Self::ZeroNine => "NETRUNNER WITH A GRUDGE",
            Self::BigFai => "CONTAINER KING OF THE DOCKS",
        }
    }

    /// The contract this fixer hands out (one per fixer in Phase 2).
    pub const fn mission(self) -> MissionId {
        match self {
            Self::AuntieMei => MissionId::NeonShakedown,
            Self::KieranVance => MissionId::CanalCourier,
            Self::ZeroNine => MissionId::DataCathedral,
            Self::BigFai => MissionId::HarbourHaul,
        }
    }
}

/// Money split of a completed contract: part into the wallet, part into the
/// safehouse stash. Reputation is tracked separately from cash.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissionPayout {
    pub cash: i32,
    pub reputation: i32,
    /// Credited to the safehouse stash rather than the spendable wallet.
    pub stash: i32,
}

impl MissionPayout {
    /// Splits `total` into wallet cash plus the [`GTA_STASH_SPLIT_PERCENT`]
    /// stash share; the remainder always lands in cash so the sum is exact.
    pub const fn split(total: i32, reputation: i32) -> Self {
        let stash = total * GTA_STASH_SPLIT_PERCENT / 100;
        Self {
            cash: total - stash,
            reputation,
            stash,
        }
    }

    pub const fn total(self) -> i32 {
        self.cash + self.stash
    }
}

/// The four Phase 2 example contracts, one per fixer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MissionId {
    /// Auntie Mei: shake down a Temple Street stall for the weekly tribute.
    NeonShakedown,
    /// Kieran Vance: intercept a courier carrying a Central ledger.
    CanalCourier,
    /// Zero-Nine: breach a Kowloon Wired server shrine.
    DataCathedral,
    /// Big Fai: hijack a manifest container at the Kwai Tsing docks.
    HarbourHaul,
}

impl MissionId {
    pub const ALL: [MissionId; 4] = [
        MissionId::NeonShakedown,
        MissionId::CanalCourier,
        MissionId::DataCathedral,
        MissionId::HarbourHaul,
    ];

    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::NeonShakedown => "neon_shakedown",
            Self::CanalCourier => "canal_courier",
            Self::DataCathedral => "data_cathedral",
            Self::HarbourHaul => "harbour_haul",
        }
    }

    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "neon_shakedown" | "shakedown" => Some(Self::NeonShakedown),
            "canal_courier" | "courier" => Some(Self::CanalCourier),
            "data_cathedral" | "cathedral" => Some(Self::DataCathedral),
            "harbour_haul" | "harbor_haul" => Some(Self::HarbourHaul),
            _ => None,
        }
    }

    pub const fn fixer(self) -> FixerId {
        match self {
            Self::NeonShakedown => FixerId::AuntieMei,
            Self::CanalCourier => FixerId::KieranVance,
            Self::DataCathedral => FixerId::ZeroNine,
            Self::HarbourHaul => FixerId::BigFai,
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::NeonShakedown => "NEON SHAKEDOWN",
            Self::CanalCourier => "CANAL COURIER",
            Self::DataCathedral => "DATA CATHEDRAL",
            Self::HarbourHaul => "HARBOUR HAUL",
        }
    }

    /// Ordered objectives; completing the last one pays the contract.
    pub const fn objectives(self) -> &'static [&'static str] {
        match self {
            Self::NeonShakedown => &[
                "FIND THE STALL RUNNER",
                "COLLECT THE TRIBUTE",
                "LEAVE TEMPLE STREET",
            ],
            Self::CanalCourier => &[
                "TAG THE COURIER",
                "CUT THE LEDGER VAN",
                "HAND OFF TO KIERAN",
            ],
            Self::DataCathedral => &[
                "BREACH THE SHRINE",
                "PULL THE DATA CORE",
                "WIPE THE CAMERAS",
            ],
            Self::HarbourHaul => &["OPEN THE CONTAINER", "LOAD THE CARGO", "CLEAR THE DOCKS"],
        }
    }

    pub const fn payout(self) -> MissionPayout {
        match self {
            Self::NeonShakedown => MissionPayout::split(2_400, 45),
            Self::CanalCourier => MissionPayout::split(3_200, 60),
            Self::DataCathedral => MissionPayout::split(4_600, 90),
            Self::HarbourHaul => MissionPayout::split(3_800, 75),
        }
    }

    /// Heat applied when the contract goes loud.
    pub const fn heat_on_start(self) -> f32 {
        match self {
            Self::NeonShakedown => 18.0,
            Self::CanalCourier => 24.0,
            Self::DataCathedral => 30.0,
            Self::HarbourHaul => 36.0,
        }
    }
}

/// Contract lifecycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MissionPhase {
    Offered,
    Active,
    Completed,
    Failed,
}

impl MissionPhase {
    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::Offered => "offered",
            Self::Active => "active",
            Self::Completed => "completed",
            Self::Failed => "failed",
        }
    }

    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "offered" => Some(Self::Offered),
            "active" => Some(Self::Active),
            "completed" => Some(Self::Completed),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }

    pub const fn is_finished(self) -> bool {
        matches!(self, Self::Completed | Self::Failed)
    }
}

/// A fixer contract with its current objective and progress.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mission {
    pub id: MissionId,
    pub fixer: FixerId,
    pub phase: MissionPhase,
    /// 0-based index into [`MissionId::objectives`].
    pub objective: u32,
    /// 0..1 progress inside the current objective.
    pub progress: f32,
    pub payout: MissionPayout,
}

impl Mission {
    fn new(id: MissionId, phase: MissionPhase) -> Self {
        Self {
            id,
            fixer: id.fixer(),
            phase,
            objective: 0,
            progress: 0.0,
            payout: id.payout(),
        }
    }

    pub fn objective_count(&self) -> u32 {
        self.id.objectives().len() as u32
    }

    pub fn objective_label(&self) -> &'static str {
        let objectives = self.id.objectives();
        let index = (self.objective as usize).min(objectives.len().saturating_sub(1));
        objectives
            .get(index)
            .copied()
            .unwrap_or("CONTRACT COMPLETE")
    }

    pub const fn is_active(&self) -> bool {
        matches!(self.phase, MissionPhase::Active)
    }

    pub const fn is_finished(&self) -> bool {
        self.phase.is_finished()
    }

    /// Offered -> Active. Fails on finished contracts.
    pub fn begin(&mut self) -> bool {
        if self.phase == MissionPhase::Offered {
            self.phase = MissionPhase::Active;
            return true;
        }
        false
    }

    /// Adds progress to the current objective. Returns `true` when an objective
    /// (or the whole contract) just completed.
    pub fn advance(&mut self, progress: f32) -> bool {
        if !self.is_active() || progress <= 0.0 {
            return false;
        }
        self.progress = (self.progress + progress).min(1.0);
        if self.progress < 1.0 {
            return false;
        }
        let last = self.objective + 1 >= self.objective_count();
        if last {
            self.phase = MissionPhase::Completed;
            self.progress = 1.0;
        } else {
            self.objective += 1;
            self.progress = 0.0;
        }
        true
    }
}

// ---------------------------------------------------------------------------
// Street events
// ---------------------------------------------------------------------------

/// Dynamic city events that fire roughly every three minutes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreetEventKind {
    /// A gang turf war the player can break up for cash.
    TurfWar,
    /// A VIP cash drop that draws police attention.
    VipCashDrop,
}

impl StreetEventKind {
    pub const ALL: [StreetEventKind; 2] = [StreetEventKind::TurfWar, StreetEventKind::VipCashDrop];

    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::TurfWar => "turf_war",
            Self::VipCashDrop => "vip_cash_drop",
        }
    }

    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "turf_war" | "turf" => Some(Self::TurfWar),
            "vip_cash_drop" | "cash_drop" | "vip" => Some(Self::VipCashDrop),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::TurfWar => "TURF WAR",
            Self::VipCashDrop => "VIP CASH DROP",
        }
    }

    pub const fn reward(self) -> StreetEventReward {
        match self {
            Self::TurfWar => StreetEventReward {
                cash: 2_200,
                reputation: 30,
            },
            Self::VipCashDrop => StreetEventReward {
                cash: 3_000,
                reputation: 20,
            },
        }
    }

    /// Heat added when the event turns hostile (a turf war is loud, a cash drop
    /// is quiet until the drop ship is hit).
    pub const fn heat_on_trigger(self) -> f32 {
        match self {
            Self::TurfWar => 20.0,
            Self::VipCashDrop => 12.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreetEventReward {
    pub cash: i32,
    pub reputation: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreetEventState {
    Active,
    Expired,
    Claimed,
}

impl StreetEventState {
    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Expired => "expired",
            Self::Claimed => "claimed",
        }
    }
}

/// A live street event with its map anchor and remaining time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StreetEvent {
    pub kind: StreetEventKind,
    pub state: StreetEventState,
    /// Index into the host map's street anchor list.
    pub anchor: usize,
    pub time_left: f32,
    pub reward: StreetEventReward,
}

impl StreetEvent {
    pub const fn is_active(&self) -> bool {
        matches!(self.state, StreetEventState::Active)
    }
}

/// Rolling street-event clock. Kinds alternate deterministically so a seeded
/// session can be replayed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StreetEventSchedule {
    /// Seconds until the next event spawns.
    pub next_in: f32,
    /// Total events spawned since the city booted.
    pub spawned: u32,
}

impl Default for StreetEventSchedule {
    fn default() -> Self {
        Self {
            next_in: GTA_STREET_EVENT_INTERVAL_SECS,
            spawned: 0,
        }
    }
}

impl StreetEventSchedule {
    pub const fn kind_for(&self, index: u32) -> StreetEventKind {
        if index % 2 == 0 {
            StreetEventKind::TurfWar
        } else {
            StreetEventKind::VipCashDrop
        }
    }
}

// ---------------------------------------------------------------------------
// Phase 3 / Phase 4 seams
// ---------------------------------------------------------------------------

/// Robbery props the Phase 3b heist pass places in the city.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RobberyPropKind {
    Register,
    Safe,
    Camera,
    /// Neon alarm box wired to a store's silent alarm.
    SecurityBox,
    Breaker,
    BribeTerminal,
}

impl RobberyPropKind {
    pub const ALL: [RobberyPropKind; 6] = [
        RobberyPropKind::Register,
        RobberyPropKind::Safe,
        RobberyPropKind::Camera,
        RobberyPropKind::SecurityBox,
        RobberyPropKind::Breaker,
        RobberyPropKind::BribeTerminal,
    ];

    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::Register => "register",
            Self::Safe => "safe",
            Self::Camera => "camera",
            Self::SecurityBox => "security_box",
            Self::Breaker => "breaker",
            Self::BribeTerminal => "bribe_terminal",
        }
    }

    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "register" | "till" => Some(Self::Register),
            "safe" => Some(Self::Safe),
            "camera" | "cctv" => Some(Self::Camera),
            "security_box" | "alarm_box" | "neon_box" => Some(Self::SecurityBox),
            "breaker" | "fuse" => Some(Self::Breaker),
            "bribe_terminal" | "bribe" => Some(Self::BribeTerminal),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Register => "REGISTER",
            Self::Safe => "SAFE",
            Self::Camera => "CCTV",
            Self::SecurityBox => "SECURITY BOX",
            Self::Breaker => "BREAKER",
            Self::BribeTerminal => "BRIBE TERMINAL",
        }
    }

    /// Props that pay cash when robbed.
    pub const fn is_lootable(self) -> bool {
        matches!(self, Self::Register | Self::Safe)
    }

    /// Support props the player shoots to disable.
    pub const fn is_support(self) -> bool {
        matches!(
            self,
            Self::Camera | Self::SecurityBox | Self::Breaker | Self::BribeTerminal
        )
    }

    /// Support props that can be shot to cut an alarm link.
    pub const fn is_security_device(self) -> bool {
        matches!(self, Self::Camera | Self::SecurityBox | Self::Breaker)
    }
}

/// One registered robbery prop.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RobberyProp {
    pub id: u32,
    pub kind: RobberyPropKind,
    /// Index into the host map's prop anchor list.
    pub anchor: usize,
    /// Stable catalogue anchor id (`store_*_register`, `cctv_*`, ...).
    pub anchor_id: String,
    /// Store this prop belongs to / guards, for alarm-link grouping.
    pub store: Option<String>,
    /// Cash inside registers/safes (0 for support props).
    pub cash: i32,
    /// Camera cut, alarm box killed or breaker thrown.
    pub disabled: bool,
    /// Register/safe already emptied.
    pub robbed: bool,
    /// At least one CCTV / security box on this store is still live, so
    /// cracking it trips the silent alarm.
    pub alarm_linked: bool,
}

impl RobberyProp {
    pub const fn can_rob(&self) -> bool {
        self.kind.is_lootable() && !self.robbed && self.cash > 0
    }

    pub const fn can_disable(&self) -> bool {
        self.kind.is_security_device() && !self.disabled
    }
}

/// One prop definition derived from the Phase 3a anchor catalogue.
#[derive(Clone, Debug, PartialEq)]
pub struct RobberySpec {
    pub kind: RobberyPropKind,
    pub anchor: usize,
    pub anchor_id: String,
    pub store: Option<String>,
    pub cash: i32,
    pub label: String,
    pub pos: [f32; 3],
    pub mount_height: f32,
}

/// Builds the Phase 3b prop list from the merged Phase 3a anchors: five
/// registers, five safes, six CCTV cameras, five neon security boxes, four
/// breaker boxes and three bribe terminals.
pub fn robbery_specs() -> Vec<RobberySpec> {
    use crate::map_hk_cyberpunk::v022_gta_anchors as anchors;

    let stores = anchors::stores();
    let mut specs = Vec::with_capacity(stores.len() * 2 + anchors::security_devices().len());
    for (index, store) in stores.iter().enumerate() {
        specs.push(RobberySpec {
            kind: RobberyPropKind::Register,
            anchor: index,
            anchor_id: store.register.id.to_string(),
            store: Some(store.anchor.id.to_string()),
            cash: GTA_REGISTER_CASH,
            label: format!("{} TILL", store.label().to_ascii_uppercase()),
            pos: store.register.pos.to_array(),
            mount_height: 1.0,
        });
    }
    for (index, store) in stores.iter().enumerate() {
        specs.push(RobberySpec {
            kind: RobberyPropKind::Safe,
            anchor: stores.len() + index,
            anchor_id: store.safe.id.to_string(),
            store: Some(store.anchor.id.to_string()),
            cash: GTA_SAFE_CASH,
            label: format!("{} SAFE", store.label().to_ascii_uppercase()),
            pos: store.safe.pos.to_array(),
            mount_height: 1.0,
        });
    }
    for (index, device) in anchors::security_devices().iter().enumerate() {
        let kind = match device.device {
            anchors::SecurityDeviceKind::Cctv => RobberyPropKind::Camera,
            anchors::SecurityDeviceKind::NeonSecurityBox => RobberyPropKind::SecurityBox,
            anchors::SecurityDeviceKind::BreakerBox => RobberyPropKind::Breaker,
            anchors::SecurityDeviceKind::BribeTerminal => RobberyPropKind::BribeTerminal,
        };
        // Cameras and breakers are wired to the nearest storefront circuit so
        // shooting them cuts that store's silent alarm.
        let store = device.guards_store.map(str::to_string).or_else(|| {
            (kind.is_security_device())
                .then(|| {
                    stores
                        .iter()
                        .min_by(|a, b| {
                            a.anchor
                                .pos
                                .distance_squared(device.anchor.pos)
                                .total_cmp(&b.anchor.pos.distance_squared(device.anchor.pos))
                        })
                        .map(|store| store.anchor.id.to_string())
                })
                .flatten()
        });
        specs.push(RobberySpec {
            kind,
            anchor: stores.len() * 2 + index,
            anchor_id: device.anchor.id.to_string(),
            store,
            cash: 0,
            label: device.anchor.name.to_ascii_uppercase(),
            pos: device.anchor.pos.to_array(),
            mount_height: device.mount_height,
        });
    }
    specs
}

/// Silent/loud alarm banner state shown by the HUD.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlarmKind {
    Silent,
    Loud,
}

impl AlarmKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Silent => "SILENT ALARM - GUARDS ALERTED",
            Self::Loud => "LOUD ALARM - WANTED +1",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AlarmBanner {
    pub kind: AlarmKind,
    pub secs_left: f32,
}

/// Result of emptying a register or safe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RobberyOutcome {
    pub prop_id: u32,
    pub cash: i32,
    pub alarm: Option<AlarmKind>,
}

/// Segment/sphere ray test used by the shooting interaction (locks, CCTV,
/// boxes and breakers). Returns the distance along `dir` on a hit.
pub fn ray_sphere_hit(
    origin: [f32; 3],
    dir: [f32; 3],
    center: [f32; 3],
    radius: f32,
) -> Option<f32> {
    let o = Vec3::from(origin);
    let d = Vec3::from(dir).normalize_or_zero();
    if d.length_squared() < 1e-8 {
        return None;
    }
    let oc = o - Vec3::from(center);
    let b = oc.dot(d);
    let c = oc.length_squared() - radius * radius;
    let disc = b * b - c;
    if disc < 0.0 {
        return None;
    }
    let sqrt = disc.sqrt();
    let t0 = -b - sqrt;
    let t1 = -b + sqrt;
    if t0 >= 0.0 {
        Some(t0)
    } else if t1 >= 0.0 {
        Some(t1)
    } else {
        None
    }
}

/// Gang factions the Phase 4 cohorts belong to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GangFaction {
    JadeSerpents,
    KowloonReds,
    WiredSaints,
    HarbourTongs,
}

impl GangFaction {
    pub const ALL: [GangFaction; 4] = [
        GangFaction::JadeSerpents,
        GangFaction::KowloonReds,
        GangFaction::WiredSaints,
        GangFaction::HarbourTongs,
    ];

    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::JadeSerpents => "jade_serpents",
            Self::KowloonReds => "kowloon_reds",
            Self::WiredSaints => "wired_saints",
            Self::HarbourTongs => "harbour_tongs",
        }
    }

    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "jade_serpents" | "jade" => Some(Self::JadeSerpents),
            "kowloon_reds" | "reds" => Some(Self::KowloonReds),
            "wired_saints" | "saints" => Some(Self::WiredSaints),
            "harbour_tongs" | "harbor_tongs" | "tongs" => Some(Self::HarbourTongs),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::JadeSerpents => "JADE SERPENTS",
            Self::KowloonReds => "KOWLOON REDS",
            Self::WiredSaints => "WIRED SAINTS",
            Self::HarbourTongs => "HARBOUR TONGS",
        }
    }
}

/// A Phase 4 gang cohort: the host spawns `size` bots at `anchor` and reports
/// casualties back through [`GtaState::apply_cohort_casualties`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GangCohort {
    pub id: u32,
    pub faction: GangFaction,
    pub anchor: usize,
    pub size: u8,
    pub alive: u8,
    /// Set when the cohort joins a street event or the player's heat chase.
    pub aggro: bool,
}

impl GangCohort {
    pub const fn is_wiped(&self) -> bool {
        self.alive == 0
    }
}

/// Safehouse stash contents. Phase 3 replaces the item ids with the Worker's
/// `StashNet` payload; the credits seam already matches it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GtaStash {
    pub credits: i32,
    pub items: Vec<String>,
}

/// Everything that must survive a restart: wallet, reputation and stash.
/// Persisted through [`GtaStashStore::save_profile`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GtaProfile {
    pub cash: i32,
    pub reputation: i32,
    pub stash: GtaStash,
    #[serde(default)]
    pub missions_completed: u32,
    #[serde(default)]
    pub events_claimed: u32,
}

impl Default for GtaProfile {
    fn default() -> Self {
        Self {
            cash: GTA_STARTING_CASH,
            reputation: GTA_STARTING_REPUTATION,
            stash: GtaStash::default(),
            missions_completed: 0,
            events_claimed: 0,
        }
    }
}

/// Durable safehouse seam. Mirrors the raid [`super::raid::StashStore`] so the
/// multiplayer maintainer can back both with the same SQLite vault.
///
/// `save_profile` / `load_profile` default to the stash-only pair so any
/// existing store keeps compiling; the file-backed fallback overrides them to
/// also persist wallet and reputation.
pub trait GtaStashStore {
    fn load(&self) -> GtaStash;
    fn save(&mut self, stash: &GtaStash) -> Result<(), String>;

    fn load_profile(&self) -> GtaProfile {
        GtaProfile {
            stash: self.load(),
            ..Default::default()
        }
    }

    fn save_profile(&mut self, profile: &GtaProfile) -> Result<(), String> {
        self.save(&profile.stash)
    }
}

/// Local stand-in used until the SFU vault lands.
#[derive(Clone, Debug, Default)]
pub struct MemoryGtaStash {
    stash: GtaStash,
    profile: GtaProfile,
}

impl GtaStashStore for MemoryGtaStash {
    fn load(&self) -> GtaStash {
        self.stash.clone()
    }

    fn save(&mut self, stash: &GtaStash) -> Result<(), String> {
        self.stash = stash.clone();
        self.profile.stash = stash.clone();
        Ok(())
    }

    fn load_profile(&self) -> GtaProfile {
        self.profile.clone()
    }

    fn save_profile(&mut self, profile: &GtaProfile) -> Result<(), String> {
        self.profile = profile.clone();
        self.stash = profile.stash.clone();
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// City loop
// ---------------------------------------------------------------------------

/// Outer open-city loop phase. Derived from the contract state so the two can
/// never drift apart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GtaPhase {
    #[default]
    FreeRoam,
    Contract,
}

impl GtaPhase {
    pub const fn label(self) -> &'static str {
        match self {
            Self::FreeRoam => "FREE ROAM",
            Self::Contract => "CONTRACT",
        }
    }

    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::FreeRoam => engine_core::net_protocol::gta_phase::FREE_ROAM,
            Self::Contract => engine_core::net_protocol::gta_phase::CONTRACT,
        }
    }

    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            engine_core::net_protocol::gta_phase::FREE_ROAM => Some(Self::FreeRoam),
            engine_core::net_protocol::gta_phase::CONTRACT => Some(Self::Contract),
            _ => None,
        }
    }
}

/// Receipt from a bribe terminal interaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BribeReceipt {
    pub stars_cleared: u8,
    pub cost: i32,
    pub suppress_secs: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BribeError {
    UnknownProp,
    WrongKind,
    InsufficientFunds { cost: i32 },
    Cooldown { secs: f32 },
}

impl std::fmt::Display for BribeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownProp => write!(f, "no such bribe terminal"),
            Self::WrongKind => write!(f, "that prop is not a bribe terminal"),
            Self::InsufficientFunds { cost } => write!(f, "bribe costs ${cost}"),
            Self::Cooldown { secs } => write!(f, "bribe terminal cooling for {secs:.0}s"),
        }
    }
}

impl std::error::Error for BribeError {}

/// Player-facing HUD snapshot of the open city.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GtaMissionView {
    pub id: MissionId,
    pub fixer: FixerId,
    pub phase: MissionPhase,
    pub objective: u32,
    pub objective_count: u32,
    pub objective_label: String,
    pub progress: f32,
    pub payout: MissionPayout,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GtaSnapshot {
    pub phase: GtaPhase,
    pub cash: i32,
    pub reputation: i32,
    pub stash_credits: i32,
    pub heat: f32,
    pub stars: u8,
    pub tier: HeatTier,
    pub mission: Option<GtaMissionView>,
    pub next_event_in: f32,
    pub events: Vec<StreetEvent>,
    pub cohorts_active: u32,
    pub props_remaining: u32,
}

/// Rules-side notifications for the host (audio, HUD toasts, bot spawns).
#[derive(Clone, Debug, PartialEq)]
pub enum GtaEvent {
    HeatEscalated {
        tier: HeatTier,
        stars: u8,
    },
    HeatCleared,
    MissionStarted {
        id: MissionId,
        fixer: FixerId,
    },
    MissionObjective {
        id: MissionId,
        objective: u32,
        label: &'static str,
    },
    MissionCompleted {
        id: MissionId,
        payout: MissionPayout,
    },
    MissionFailed {
        id: MissionId,
    },
    StreetEventStarted {
        kind: StreetEventKind,
        anchor: usize,
    },
    StreetEventExpired {
        kind: StreetEventKind,
    },
    StreetEventClaimed {
        kind: StreetEventKind,
        reward: StreetEventReward,
    },
    CohortWiped {
        id: u32,
        faction: GangFaction,
    },
}

/// The whole open-city rule state: wallet, reputation, stash, wanted heat, the
/// active contract, street events and the Phase 3/4 prop + cohort registries.
#[derive(Clone, Debug, PartialEq)]
pub struct GtaState {
    pub cash: i32,
    pub reputation: i32,
    pub stash: GtaStash,
    pub wanted: WantedHeat,
    pub mission: Option<Mission>,
    pub events: Vec<StreetEvent>,
    pub schedule: StreetEventSchedule,
    pub props: Vec<RobberyProp>,
    pub cohorts: Vec<GangCohort>,
    /// Latest silent/loud alarm banner (Phase 3b).
    pub alarm: Option<AlarmBanner>,
    /// Per-terminal cooldown seconds (Phase 3b).
    pub bribe_cooldowns: Vec<(u32, f32)>,
    pub missions_completed: u32,
    pub events_claimed: u32,
    pub bribes_paid: u32,
    next_prop_id: u32,
    next_cohort_id: u32,
}

impl Default for GtaState {
    fn default() -> Self {
        Self::new()
    }
}

impl GtaState {
    pub fn new() -> Self {
        Self {
            cash: GTA_STARTING_CASH,
            reputation: GTA_STARTING_REPUTATION,
            stash: GtaStash::default(),
            wanted: WantedHeat::default(),
            mission: None,
            events: Vec::new(),
            schedule: StreetEventSchedule::default(),
            props: Vec::new(),
            cohorts: Vec::new(),
            alarm: None,
            bribe_cooldowns: Vec::new(),
            missions_completed: 0,
            events_claimed: 0,
            bribes_paid: 0,
            next_prop_id: 1,
            next_cohort_id: 1,
        }
    }

    /// Free roam unless a contract is actually running.
    pub fn phase(&self) -> GtaPhase {
        match &self.mission {
            Some(mission) if mission.is_active() => GtaPhase::Contract,
            _ => GtaPhase::FreeRoam,
        }
    }

    pub fn active_mission(&self) -> Option<&Mission> {
        self.mission.as_ref().filter(|mission| mission.is_active())
    }

    pub fn bribe_cost(&self) -> i32 {
        GTA_BRIBE_COST_PER_STAR * i32::from(self.wanted.stars().max(1))
    }

    // -- crimes ------------------------------------------------------------

    fn heat_event(&self, change: HeatChange) -> Option<GtaEvent> {
        change.escalated().then(|| GtaEvent::HeatEscalated {
            tier: self.wanted.tier(),
            stars: change.stars_after,
        })
    }

    /// Gunfire hook: the host calls this for every unsuppressed shot near
    /// civilians or patrols.
    pub fn on_gunshot(&mut self) -> Vec<GtaEvent> {
        self.report_crime(HeatCrime::Gunfire)
    }

    /// Robbery alarm hook: tripped register, safe or shopfront.
    pub fn on_robbery_alarm(&mut self) -> Vec<GtaEvent> {
        self.report_crime(HeatCrime::RobberyAlarm)
    }

    pub fn report_crime(&mut self, crime: HeatCrime) -> Vec<GtaEvent> {
        let change = self.wanted.report_crime(crime);
        self.heat_event(change).into_iter().collect()
    }

    // -- contracts ---------------------------------------------------------

    /// Pitches a contract. The mission starts in [`MissionPhase::Offered`] and
    /// does not raise heat until [`Self::accept_mission`].
    pub fn offer_mission(&mut self, id: MissionId) -> Option<&Mission> {
        if self.active_mission().is_some() {
            return None;
        }
        self.mission = Some(Mission::new(id, MissionPhase::Offered));
        self.mission.as_ref()
    }

    /// Accepts an offered contract (or starts `id` directly), applying the
    /// mission's opening heat.
    pub fn accept_mission(&mut self, id: MissionId) -> Vec<GtaEvent> {
        if self.active_mission().is_some() {
            return Vec::new();
        }
        let mut mission = Mission::new(id, MissionPhase::Offered);
        mission.begin();
        self.mission = Some(mission);
        let change = self.wanted.report_crime(HeatCrime::RobberyAlarm);
        let mut events = vec![GtaEvent::MissionStarted {
            id,
            fixer: id.fixer(),
        }];
        events.extend(self.heat_event(change));
        events
    }

    /// Advances the active objective. Completing the last objective pays the
    /// contract into cash / reputation / safehouse stash.
    pub fn advance_mission(&mut self, progress: f32) -> Vec<GtaEvent> {
        let Some(mission) = self.mission.as_mut() else {
            return Vec::new();
        };
        if !mission.is_active() || !mission.advance(progress) {
            return Vec::new();
        }
        let id = mission.id;
        if mission.phase == MissionPhase::Completed {
            let payout = mission.payout;
            self.cash += payout.cash;
            self.reputation += payout.reputation;
            self.stash.credits += payout.stash;
            self.missions_completed = self.missions_completed.saturating_add(1);
            vec![GtaEvent::MissionCompleted { id, payout }]
        } else {
            vec![GtaEvent::MissionObjective {
                id,
                objective: mission.objective,
                label: mission.objective_label(),
            }]
        }
    }

    /// Fails the active contract. No payout, but the host can chain a heat spike.
    pub fn fail_mission(&mut self) -> Vec<GtaEvent> {
        let Some(mission) = self.mission.as_mut() else {
            return Vec::new();
        };
        if !mission.is_active() {
            return Vec::new();
        }
        mission.phase = MissionPhase::Failed;
        vec![GtaEvent::MissionFailed { id: mission.id }]
    }

    /// Drops an offered or finished contract so the fixer board is empty again.
    pub fn clear_mission(&mut self) {
        if self
            .mission
            .as_ref()
            .is_some_and(|mission| !mission.is_active())
        {
            self.mission = None;
        }
    }

    // -- street events -----------------------------------------------------

    pub fn active_events(&self) -> impl Iterator<Item = &StreetEvent> {
        self.events.iter().filter(|event| event.is_active())
    }

    /// Claims a live event at `anchor`, paying its cash and reputation.
    pub fn claim_event(&mut self, anchor: usize) -> Option<StreetEventReward> {
        let index = self
            .events
            .iter()
            .position(|event| event.is_active() && event.anchor == anchor)?;
        let mut event = self.events.remove(index);
        event.state = StreetEventState::Claimed;
        self.cash += event.reward.cash;
        self.reputation += event.reward.reputation;
        self.events_claimed = self.events_claimed.saturating_add(1);
        Some(event.reward)
    }

    // -- Phase 3 robbable props -------------------------------------------

    pub fn register_prop(&mut self, kind: RobberyPropKind, anchor: usize, cash: i32) -> u32 {
        self.register_prop_linked(kind, anchor, format!("anchor_{anchor}"), None, cash)
    }

    /// Registers one prop with its stable catalogue anchor id and alarm-link
    /// store. Returns the runtime prop id.
    pub fn register_prop_linked(
        &mut self,
        kind: RobberyPropKind,
        anchor: usize,
        anchor_id: String,
        store: Option<String>,
        cash: i32,
    ) -> u32 {
        let id = self.next_prop_id;
        self.next_prop_id = self.next_prop_id.saturating_add(1);
        self.props.push(RobberyProp {
            id,
            kind,
            anchor,
            anchor_id,
            store,
            cash: if kind.is_lootable() { cash.max(0) } else { 0 },
            disabled: false,
            robbed: false,
            alarm_linked: false,
        });
        id
    }

    /// Registers the whole Phase 3b catalogue. Returns ids aligned with `specs`.
    pub fn register_specs(&mut self, specs: &[RobberySpec]) -> Vec<u32> {
        let ids = specs
            .iter()
            .map(|spec| {
                self.register_prop_linked(
                    spec.kind,
                    spec.anchor,
                    spec.anchor_id.clone(),
                    spec.store.clone(),
                    spec.cash,
                )
            })
            .collect();
        self.refresh_alarm_links();
        ids
    }

    /// Drops every registered prop (sandbox restart) so ids restart at 1.
    pub fn clear_props(&mut self) {
        self.props.clear();
        self.bribe_cooldowns.clear();
        self.alarm = None;
        self.next_prop_id = 1;
    }

    pub fn prop(&self, id: u32) -> Option<&RobberyProp> {
        self.props.iter().find(|prop| prop.id == id)
    }

    /// Recomputes `alarm_linked` for every lootable prop from the still-enabled
    /// CCTV / security boxes on the same store circuit.
    pub fn refresh_alarm_links(&mut self) {
        for index in 0..self.props.len() {
            if !self.props[index].kind.is_lootable() {
                continue;
            }
            let store = self.props[index].store.clone();
            let linked = store.as_ref().is_some_and(|store| {
                self.props.iter().any(|prop| {
                    prop.store.as_deref() == Some(store.as_str())
                        && matches!(
                            prop.kind,
                            RobberyPropKind::Camera | RobberyPropKind::SecurityBox
                        )
                        && !prop.disabled
                })
            });
            self.props[index].alarm_linked = linked;
        }
    }

    /// Empties a register/safe. The host is responsible for calling
    /// [`Self::on_robbery_alarm`] on the same frame.
    pub fn rob_prop(&mut self, id: u32) -> Option<i32> {
        let prop = self.props.iter_mut().find(|prop| prop.id == id)?;
        if !prop.can_rob() {
            return None;
        }
        prop.robbed = true;
        let cash = prop.cash;
        self.cash += cash;
        Some(cash)
    }

    /// Quiet route: the hold-to-crack completion. Trips the silent alarm when
    /// CCTV / security coverage for the store is still live; otherwise clean.
    pub fn crack_prop(&mut self, id: u32) -> Option<RobberyOutcome> {
        let linked = self.prop(id)?.alarm_linked;
        let cash = self.rob_prop(id)?;
        let alarm = linked.then_some(AlarmKind::Silent);
        if let Some(kind) = alarm {
            self.raise_alarm(kind);
        }
        Some(RobberyOutcome {
            prop_id: id,
            cash,
            alarm,
        })
    }

    /// Loud route: shooting the lock empties the prop and trips the loud alarm.
    pub fn breach_prop(&mut self, id: u32) -> Option<RobberyOutcome> {
        let cash = self.rob_prop(id)?;
        self.raise_alarm(AlarmKind::Loud);
        Some(RobberyOutcome {
            prop_id: id,
            cash,
            alarm: Some(AlarmKind::Loud),
        })
    }

    fn raise_alarm(&mut self, kind: AlarmKind) {
        self.alarm = Some(AlarmBanner {
            kind,
            secs_left: GTA_ALARM_BANNER_SECS,
        });
    }

    /// Cuts a camera / alarm box or throws a breaker. A breaker also kills the
    /// CCTV and alarm boxes on its store circuit, which clears the silent-alarm
    /// link for that store.
    pub fn disable_prop(&mut self, id: u32) -> bool {
        let Some(index) = self.props.iter().position(|prop| prop.id == id) else {
            return false;
        };
        if !self.props[index].can_disable() {
            return false;
        }
        self.props[index].disabled = true;
        let kind = self.props[index].kind;
        let store = self.props[index].store.clone();
        if kind == RobberyPropKind::Breaker {
            if let Some(store) = store.as_deref() {
                for prop in &mut self.props {
                    if prop.store.as_deref() == Some(store)
                        && matches!(
                            prop.kind,
                            RobberyPropKind::Camera | RobberyPropKind::SecurityBox
                        )
                    {
                        prop.disabled = true;
                    }
                }
            }
        }
        self.refresh_alarm_links();
        true
    }

    /// Remaining cooldown on a bribe terminal, in seconds.
    pub fn bribe_cooldown(&self, prop_id: u32) -> f32 {
        self.bribe_cooldowns
            .iter()
            .find(|(id, _)| *id == prop_id)
            .map(|(_, secs)| *secs)
            .unwrap_or(0.0)
    }

    /// Pays the bribe terminal: clears wanted heat and opens the suppression
    /// window so fresh crimes do not put stars back immediately.
    pub fn use_bribe_terminal(&mut self, prop_id: u32) -> Result<BribeReceipt, BribeError> {
        let Some(prop) = self.prop(prop_id) else {
            return Err(BribeError::UnknownProp);
        };
        if prop.kind != RobberyPropKind::BribeTerminal {
            return Err(BribeError::WrongKind);
        }
        let cooldown = self.bribe_cooldown(prop_id);
        if cooldown > 0.0 {
            return Err(BribeError::Cooldown { secs: cooldown });
        }
        let cost = self.bribe_cost();
        if self.cash < cost {
            return Err(BribeError::InsufficientFunds { cost });
        }
        self.cash -= cost;
        self.bribes_paid = self.bribes_paid.saturating_add(1);
        self.bribe_cooldowns
            .push((prop_id, GTA_BRIBE_TERMINAL_COOLDOWN_SECS));
        let change = self.wanted.bribe();
        Ok(BribeReceipt {
            stars_cleared: change.stars_before,
            cost,
            suppress_secs: GTA_BRIBE_SUPPRESS_SECS as u32,
        })
    }

    // -- Phase 4 gang cohorts ---------------------------------------------

    pub fn register_cohort(&mut self, faction: GangFaction, anchor: usize, size: u8) -> u32 {
        let id = self.next_cohort_id;
        self.next_cohort_id = self.next_cohort_id.saturating_add(1);
        let size = size.max(1);
        self.cohorts.push(GangCohort {
            id,
            faction,
            anchor,
            size,
            alive: size,
            aggro: false,
        });
        id
    }

    pub fn cohort(&self, id: u32) -> Option<&GangCohort> {
        self.cohorts.iter().find(|cohort| cohort.id == id)
    }

    pub fn active_cohorts(&self) -> usize {
        self.cohorts
            .iter()
            .filter(|cohort| !cohort.is_wiped())
            .count()
    }

    /// Reports bots downed by the player. Wiped cohorts leave the registry on
    /// the next [`Self::tick`].
    pub fn apply_cohort_casualties(&mut self, id: u32, casualties: u8) -> bool {
        let Some(cohort) = self.cohorts.iter_mut().find(|cohort| cohort.id == id) else {
            return false;
        };
        cohort.alive = cohort.alive.saturating_sub(casualties);
        cohort.is_wiped()
    }

    // -- loop --------------------------------------------------------------

    /// Advances the wanted meter, the street-event clock and event lifetimes.
    /// The host feeds the player's current [`EscapeZone`] and applies the
    /// returned events (audio, HUD, bot spawns).
    pub fn tick(&mut self, dt: f32, zone: EscapeZone) -> Vec<GtaEvent> {
        let mut events = Vec::new();
        if dt <= 0.0 {
            return events;
        }
        let heat = self.wanted.tick(dt, zone);
        if heat.escaped {
            events.push(GtaEvent::HeatCleared);
        }
        // Phase 3b timers: alarm banner and per-terminal bribe cooldowns.
        let alarm_expired = if let Some(alarm) = &mut self.alarm {
            alarm.secs_left -= dt;
            alarm.secs_left <= 0.0
        } else {
            false
        };
        if alarm_expired {
            self.alarm = None;
        }
        for (_, secs) in &mut self.bribe_cooldowns {
            *secs = (*secs - dt).max(0.0);
        }
        self.bribe_cooldowns.retain(|(_, secs)| *secs > 0.0);
        // Age the live events before spawning, so an event created on this tick
        // starts with its full 90 second window.
        for event in &mut self.events {
            if !event.is_active() {
                continue;
            }
            event.time_left = (event.time_left - dt).max(0.0);
            if event.time_left <= 0.0 {
                event.state = StreetEventState::Expired;
                events.push(GtaEvent::StreetEventExpired { kind: event.kind });
            }
        }
        self.events.retain(StreetEvent::is_active);
        self.schedule.next_in -= dt;
        while self.schedule.next_in <= 0.0 {
            self.schedule.next_in += GTA_STREET_EVENT_INTERVAL_SECS;
            let live = self.events.iter().filter(|event| event.is_active()).count();
            if live >= GTA_MAX_ACTIVE_EVENTS {
                continue;
            }
            let kind = self.schedule.kind_for(self.schedule.spawned);
            let anchor = self.schedule.spawned as usize;
            self.schedule.spawned = self.schedule.spawned.saturating_add(1);
            self.events.push(StreetEvent {
                kind,
                state: StreetEventState::Active,
                anchor,
                time_left: GTA_STREET_EVENT_DURATION_SECS,
                reward: kind.reward(),
            });
            events.push(GtaEvent::StreetEventStarted { kind, anchor });
        }
        let wiped: Vec<(u32, GangFaction)> = self
            .cohorts
            .iter()
            .filter(|cohort| cohort.is_wiped())
            .map(|cohort| (cohort.id, cohort.faction))
            .collect();
        for (id, faction) in wiped {
            events.push(GtaEvent::CohortWiped { id, faction });
        }
        self.cohorts.retain(|cohort| !cohort.is_wiped());
        events
    }

    pub fn snapshot(&self) -> GtaSnapshot {
        GtaSnapshot {
            phase: self.phase(),
            cash: self.cash,
            reputation: self.reputation,
            stash_credits: self.stash.credits,
            heat: self.wanted.heat,
            stars: self.wanted.stars(),
            tier: self.wanted.tier(),
            mission: self.mission.as_ref().map(|mission| GtaMissionView {
                id: mission.id,
                fixer: mission.fixer,
                phase: mission.phase,
                objective: mission.objective,
                objective_count: mission.objective_count(),
                objective_label: mission.objective_label().to_string(),
                progress: mission.progress,
                payout: mission.payout,
            }),
            next_event_in: self.schedule.next_in.max(0.0),
            events: self.events.clone(),
            cohorts_active: self.active_cohorts() as u32,
            props_remaining: self
                .props
                .iter()
                .filter(|prop| prop.kind.is_lootable() && !prop.robbed)
                .count() as u32,
        }
    }

    pub fn status_line(&self) -> String {
        let stars: String = (0..self.wanted.stars()).map(|_| '*').collect();
        let heat = if stars.is_empty() {
            "CLEAR".to_string()
        } else {
            stars
        };
        match self.active_mission() {
            Some(mission) => format!(
                "{}  {}/{} {}  ${}  {}",
                mission.id.title(),
                mission.objective + 1,
                mission.objective_count(),
                mission.objective_label(),
                self.cash,
                heat
            ),
            None => format!("FREE ROAM  ${}  REP {}  {heat}", self.cash, self.reputation),
        }
    }

    /// Flushes the safehouse stash through the persistence seam.
    pub fn sync_stash(&self, store: &mut impl GtaStashStore) -> Result<(), String> {
        store.save(&self.stash)
    }

    /// Restorable snapshot of the durable GTA profile.
    pub fn profile(&self) -> GtaProfile {
        GtaProfile {
            cash: self.cash,
            reputation: self.reputation,
            stash: self.stash.clone(),
            missions_completed: self.missions_completed,
            events_claimed: self.events_claimed,
        }
    }

    /// Restores wallet, reputation and stash. The live wanted meter, contracts
    /// and street events stay session-local.
    pub fn restore_profile(&mut self, profile: &GtaProfile) {
        self.cash = profile.cash;
        self.reputation = profile.reputation;
        self.stash = profile.stash.clone();
        self.missions_completed = profile.missions_completed;
        self.events_claimed = profile.events_claimed;
    }

    /// Loads a saved profile through the persistence seam.
    pub fn load_profile(&mut self, store: &impl GtaStashStore) {
        self.restore_profile(&store.load_profile());
    }

    /// Flushes wallet, reputation and stash so a restart keeps progress.
    pub fn save_profile(&self, store: &mut impl GtaStashStore) -> Result<(), String> {
        store.save_profile(&self.profile())
    }

    /// Current objective anchor stage (0-based) for the host's mission anchors.
    pub fn mission_stage(&self) -> Option<u32> {
        self.active_mission().map(|mission| mission.objective)
    }

    // -- wire --------------------------------------------------------------

    /// Snapshot for the HUD and the future `gta_state` channel.
    pub fn net_state(&self) -> engine_core::GtaNetState {
        self.into()
    }

    /// Folds an inbound `gta_state` / `mode_state.data.gta` frame into the local
    /// rules. Only shared fields are adopted; the host map anchors, props and
    /// cohorts stay local until Phase 3/4 own their replication.
    pub fn apply_remote(&mut self, net: &engine_core::GtaNetState) -> bool {
        let mut changed = false;
        if net.cash != self.cash {
            self.cash = net.cash;
            changed = true;
        }
        if net.reputation != self.reputation {
            self.reputation = net.reputation;
            changed = true;
        }
        if net.stash_credits != self.stash.credits {
            self.stash.credits = net.stash_credits;
            changed = true;
        }
        let stars = net.heat_stars.min(GTA_MAX_HEAT_STARS);
        if stars != self.wanted.stars() {
            self.wanted.set_stars(stars);
            changed = true;
        }
        if let Some(mission_net) = &net.mission {
            let same = self
                .mission
                .as_ref()
                .is_some_and(|mission| mission.id.as_wire() == mission_net.id);
            if !same {
                if let Some(id) = MissionId::from_wire(&mission_net.id) {
                    let phase =
                        MissionPhase::from_wire(&mission_net.phase).unwrap_or(MissionPhase::Active);
                    let mut mission = Mission::new(id, phase);
                    mission.objective = mission_net
                        .objective
                        .min(mission.objective_count().saturating_sub(1));
                    mission.progress = mission_net.progress.clamp(0.0, 1.0);
                    self.mission = Some(mission);
                    changed = true;
                }
            }
        }
        let remote_events: Vec<StreetEvent> = net
            .events
            .iter()
            .filter_map(|event| {
                let kind = StreetEventKind::from_wire(&event.kind)?;
                Some(StreetEvent {
                    kind,
                    state: StreetEventState::Active,
                    anchor: event.anchor as usize,
                    time_left: event.time_left.max(0.0),
                    reward: if event.reward_cash > 0 {
                        StreetEventReward {
                            cash: event.reward_cash,
                            reputation: event.reward_reputation,
                        }
                    } else {
                        kind.reward()
                    },
                })
            })
            .collect();
        let events_differ = remote_events.len() != self.events.len()
            || remote_events
                .iter()
                .zip(self.events.iter())
                .any(|(remote, local)| remote.kind != local.kind || remote.anchor != local.anchor);
        if events_differ {
            self.events = remote_events;
            changed = true;
        }
        if (net.next_event_in - self.schedule.next_in).abs() > 1.0 {
            self.schedule.next_in = net.next_event_in.max(0.0);
            changed = true;
        }
        changed
    }
}

impl From<&GtaState> for engine_core::GtaNetState {
    fn from(state: &GtaState) -> Self {
        let mission = state
            .mission
            .as_ref()
            .map(|mission| engine_core::GtaMissionNet {
                id: mission.id.as_wire().to_string(),
                fixer: mission.fixer.as_wire().to_string(),
                phase: mission.phase.as_wire().to_string(),
                objective: mission.objective,
                objective_count: mission.objective_count(),
                objective_label: mission.objective_label().to_string(),
                progress: mission.progress,
                payout_cash: mission.payout.cash,
                payout_reputation: mission.payout.reputation,
                payout_stash: mission.payout.stash,
            });
        Self {
            phase: state.phase().as_wire().to_string(),
            cash: state.cash,
            reputation: state.reputation,
            stash_credits: state.stash.credits,
            heat_stars: state.wanted.stars(),
            heat: state.wanted.heat,
            tier: state.wanted.tier().as_wire().to_string(),
            mission,
            events: state
                .events
                .iter()
                .map(|event| engine_core::GtaStreetEventNet {
                    kind: event.kind.as_wire().to_string(),
                    state: event.state.as_wire().to_string(),
                    anchor: event.anchor as u32,
                    time_left: event.time_left,
                    reward_cash: event.reward.cash,
                    reward_reputation: event.reward.reputation,
                })
                .collect(),
            next_event_in: state.schedule.next_in.max(0.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heat_escalates_through_patrol_swat_and_exo_tiers() {
        let mut heat = WantedHeat::default();
        assert_eq!(heat.stars(), 0);
        assert_eq!(heat.tier(), HeatTier::Clear);
        assert!(heat.tier().units().is_empty());

        let change = heat.report_crime(HeatCrime::Gunfire);
        assert_eq!(change.stars_before, 0);
        assert_eq!(change.stars_after, 1);
        assert!(change.escalated());
        assert_eq!(heat.tier(), HeatTier::PatrolInvestigate);
        assert_eq!(
            heat.tier().units(),
            &[ResponseUnit::FootPatrol, ResponseUnit::PatrolCar]
        );

        heat.report_crime(HeatCrime::RobberyAlarm);
        assert_eq!(heat.stars(), 2);
        assert_eq!(heat.tier(), HeatTier::PatrolInvestigate);

        // A downed officer pushes the meter into the exo tier.
        let change = heat.report_crime(HeatCrime::OfficerDown);
        assert!(change.escalated());
        assert_eq!(heat.tier(), HeatTier::ExoResponse);
        assert_eq!(heat.tier().armored_exos(), 1);
        assert_eq!(heat.tier().rooftop_snipers(), 2);
        assert!(heat.tier().uses_flashbangs());
        assert!(!heat.tier().units().is_empty());

        // Cyber-SWAT sits between patrols and exos.
        assert_eq!(HeatTier::from_stars(3), HeatTier::CyberSwat);
        assert!(
            HeatTier::from_stars(3)
                .units()
                .contains(&ResponseUnit::SmokeGrenade)
        );
        assert!(
            HeatTier::from_stars(3)
                .units()
                .contains(&ResponseUnit::Flashbang)
        );
        assert!(HeatTier::from_stars(3).uses_flashbangs());

        // Heat is capped at five stars.
        heat.report_crime(HeatCrime::OfficerDown);
        assert_eq!(heat.stars(), GTA_MAX_HEAT_STARS);
        assert_eq!(heat.heat, GTA_MAX_HEAT);
        assert_eq!(heat.tier(), HeatTier::ExoResponse);
    }

    #[test]
    fn heat_decays_after_the_grace_window_and_escapes_faster_when_hidden() {
        assert_eq!(EscapeZone::default(), EscapeZone::Street);
        assert!(!EscapeZone::Street.breaks_line_of_sight());
        assert!(EscapeZone::MidLevelsAlley.breaks_line_of_sight());
        assert!(EscapeZone::MtrTunnel.breaks_line_of_sight());
        assert!(EscapeZone::MtrTunnel.concealment() > EscapeZone::MidLevelsAlley.concealment());
        assert!(EscapeZone::MidLevelsAlley.concealment() > EscapeZone::Street.concealment());

        let mut street = WantedHeat::default();
        street.report_crime(HeatCrime::RobberyAlarm);
        assert_eq!(street.stars(), 2);
        let mut alley = street.clone();

        // Heat is held for the whole grace window.
        street.tick(GTA_HEAT_GRACE_SECS - 1.0, EscapeZone::Street);
        alley.tick(GTA_HEAT_GRACE_SECS - 1.0, EscapeZone::Street);
        assert_eq!(street.heat, 30.0);
        assert_eq!(street.stars(), 2);
        assert_eq!(street, alley);

        // Both zones have cooled down; only the zone changes the rate.
        street.tick(1.0, EscapeZone::Street);
        alley.tick(1.0, EscapeZone::Street);
        assert_eq!(street, alley);
        let before = street.heat;
        street.tick(1.0, EscapeZone::Street);
        alley.tick(1.0, EscapeZone::MidLevelsAlley);
        assert!(street.heat < before);
        assert!(alley.heat < street.heat);
        assert_eq!(street.stars(), 1);
        assert_eq!(alley.stars(), 1);

        // MTR tunnels break line of sight long enough to escape completely.
        let mut mtr = alley.clone();
        let change = mtr.tick(60.0, EscapeZone::MtrTunnel);
        assert!(change.escaped);
        assert_eq!(mtr.stars(), 0);
        assert_eq!(mtr.heat, 0.0);
        assert_eq!(mtr.tier(), HeatTier::Clear);
    }

    #[test]
    fn bribe_terminal_clears_heat_and_suppresses_new_crimes() {
        let mut city = GtaState::new();
        city.cash = 20_000;
        let terminal = city.register_prop(RobberyPropKind::BribeTerminal, 2, 0);
        for _ in 0..3 {
            city.on_robbery_alarm();
        }
        let stars = city.wanted.stars();
        assert!(stars >= 2);
        let cost = city.bribe_cost();
        assert_eq!(cost, GTA_BRIBE_COST_PER_STAR * i32::from(stars));

        let cash_before = city.cash;
        let receipt = city.use_bribe_terminal(terminal).expect("bribe succeeds");
        assert_eq!(receipt.stars_cleared, stars);
        assert_eq!(receipt.cost, cost);
        assert_eq!(receipt.suppress_secs, GTA_BRIBE_SUPPRESS_SECS as u32);
        assert_eq!(city.cash, cash_before - receipt.cost);
        assert_eq!(city.wanted.stars(), 0);
        assert_eq!(city.wanted.heat, 0.0);
        assert!(city.wanted.is_suppressed());
        assert_eq!(city.bribes_paid, 1);

        // Suppression keeps fresh crimes from adding a single star.
        assert!(city.on_gunshot().is_empty());
        assert_eq!(city.wanted.stars(), 0);

        // Once the window lapses the meter responds again.
        city.tick(GTA_BRIBE_SUPPRESS_SECS + 1.0, EscapeZone::Street);
        assert!(!city.wanted.is_suppressed());
        let events = city.on_gunshot();
        assert!(matches!(
            events.first(),
            Some(GtaEvent::HeatEscalated { stars: 1, .. })
        ));
        assert_eq!(city.wanted.stars(), 1);

        // Wrong props and empty wallets are rejected without charging.
        let register = city.register_prop(RobberyPropKind::Register, 3, 900);
        assert_eq!(
            city.use_bribe_terminal(register),
            Err(BribeError::WrongKind)
        );
        assert_eq!(city.use_bribe_terminal(999), Err(BribeError::UnknownProp));
        let cash = city.cash;
        city.cash = 0;
        for _ in 0..5 {
            city.on_robbery_alarm();
        }
        assert!(matches!(
            city.use_bribe_terminal(terminal),
            Err(BribeError::InsufficientFunds { .. })
        ));
        assert_eq!(city.cash, 0);
        city.cash = cash;
        assert_eq!(
            city.use_bribe_terminal(register),
            Err(BribeError::WrongKind)
        );
    }

    #[test]
    fn mission_walks_offered_active_and_completed_phases() {
        let mut city = GtaState::new();
        let mission = city.offer_mission(MissionId::NeonShakedown).expect("offer");
        assert_eq!(mission.phase, MissionPhase::Offered);
        assert_eq!(mission.fixer, FixerId::AuntieMei);
        assert_eq!(mission.objective, 0);
        assert_eq!(mission.objective_label(), "FIND THE STALL RUNNER");
        assert_eq!(mission.objective_count(), 3);
        assert_eq!(city.phase(), GtaPhase::FreeRoam);
        // An offered contract is not live, so progress is ignored.
        assert!(city.advance_mission(1.0).is_empty());

        let events = city.accept_mission(MissionId::NeonShakedown);
        assert!(matches!(
            events.first(),
            Some(GtaEvent::MissionStarted {
                id: MissionId::NeonShakedown,
                fixer: FixerId::AuntieMei
            })
        ));
        assert_eq!(city.phase(), GtaPhase::Contract);
        assert_eq!(
            city.active_mission().map(|m| m.id),
            Some(MissionId::NeonShakedown)
        );
        assert_eq!(city.active_mission().map(|m| m.objective), Some(0));

        assert!(city.advance_mission(0.4).is_empty());
        assert_eq!(city.active_mission().map(|m| m.progress), Some(0.4));
        let events = city.advance_mission(0.6);
        assert_eq!(
            events,
            vec![GtaEvent::MissionObjective {
                id: MissionId::NeonShakedown,
                objective: 1,
                label: "COLLECT THE TRIBUTE",
            }]
        );
        assert_eq!(city.active_mission().map(|m| m.objective), Some(1));
        assert_eq!(city.active_mission().map(|m| m.progress), Some(0.0));

        assert_eq!(city.advance_mission(1.0).len(), 1);
        let events = city.advance_mission(1.0);
        assert_eq!(
            events,
            vec![GtaEvent::MissionCompleted {
                id: MissionId::NeonShakedown,
                payout: MissionId::NeonShakedown.payout(),
            }]
        );
        assert_eq!(city.phase(), GtaPhase::FreeRoam);
        assert_eq!(city.missions_completed, 1);
        assert_eq!(
            city.mission.as_ref().map(|m| m.phase),
            Some(MissionPhase::Completed)
        );

        // A finished contract can be replaced, and an offered one dropped.
        assert!(city.offer_mission(MissionId::CanalCourier).is_some());
        assert_eq!(
            city.mission.as_ref().map(|mission| mission.phase),
            Some(MissionPhase::Offered)
        );
        city.clear_mission();
        assert!(city.mission.is_none());

        city.accept_mission(MissionId::HarbourHaul);
        assert_eq!(
            city.fail_mission(),
            vec![GtaEvent::MissionFailed {
                id: MissionId::HarbourHaul
            }]
        );
        assert_eq!(city.phase(), GtaPhase::FreeRoam);
        assert!(city.advance_mission(1.0).is_empty());
    }

    #[test]
    fn mission_payout_splits_between_wallet_and_safehouse_stash() {
        let totals = [2_400, 3_200, 4_600, 3_800];
        for (mission, total) in MissionId::ALL.iter().zip(totals) {
            let payout = mission.payout();
            assert_eq!(payout.total(), total);
            assert_eq!(payout.stash, total * GTA_STASH_SPLIT_PERCENT / 100);
            assert_eq!(payout.cash, total - payout.stash);
            assert_eq!(payout.cash + payout.stash, total);
            assert!(payout.reputation > 0);
        }

        let mut city = GtaState::new();
        let wallet = city.cash;
        let stash = city.stash.credits;
        let reputation = city.reputation;
        let id = MissionId::DataCathedral;
        city.accept_mission(id);
        for _ in 0..id.objectives().len() {
            city.advance_mission(1.0);
        }
        let payout = id.payout();
        assert_eq!(city.cash, wallet + payout.cash);
        assert_eq!(city.stash.credits, stash + payout.stash);
        assert_eq!(city.reputation, reputation + payout.reputation);
        assert_eq!(city.missions_completed, 1);
        assert_eq!(city.snapshot().stash_credits, city.stash.credits);

        // The safehouse stash flushes through the persistence seam.
        let mut store = MemoryGtaStash::default();
        city.sync_stash(&mut store).expect("stash flush");
        assert_eq!(store.load().credits, city.stash.credits);
    }

    #[test]
    fn street_events_fire_every_three_minutes_and_expire_after_ninety_seconds() {
        let mut city = GtaState::new();
        assert_eq!(city.schedule.next_in, GTA_STREET_EVENT_INTERVAL_SECS);
        assert_eq!(city.schedule.kind_for(0), StreetEventKind::TurfWar);
        assert_eq!(city.schedule.kind_for(1), StreetEventKind::VipCashDrop);

        let events = city.tick(GTA_STREET_EVENT_INTERVAL_SECS - 1.0, EscapeZone::Street);
        assert!(events.is_empty());
        assert_eq!(city.active_events().count(), 0);

        let events = city.tick(1.0, EscapeZone::Street);
        assert_eq!(
            events,
            vec![GtaEvent::StreetEventStarted {
                kind: StreetEventKind::TurfWar,
                anchor: 0,
            }]
        );
        let event = city.active_events().next().expect("turf war live");
        assert_eq!(event.kind, StreetEventKind::TurfWar);
        assert_eq!(event.anchor, 0);
        assert_eq!(event.time_left, GTA_STREET_EVENT_DURATION_SECS);
        assert_eq!(event.reward, StreetEventKind::TurfWar.reward());

        let events = city.tick(GTA_STREET_EVENT_DURATION_SECS, EscapeZone::Street);
        assert_eq!(
            events,
            vec![GtaEvent::StreetEventExpired {
                kind: StreetEventKind::TurfWar
            }]
        );
        assert_eq!(city.active_events().count(), 0);
        assert_eq!(
            city.schedule.next_in,
            GTA_STREET_EVENT_INTERVAL_SECS - GTA_STREET_EVENT_DURATION_SECS
        );

        // The next event rotates to the VIP cash drop on a new anchor.
        let events = city.tick(
            GTA_STREET_EVENT_INTERVAL_SECS - GTA_STREET_EVENT_DURATION_SECS,
            EscapeZone::Street,
        );
        assert_eq!(
            events,
            vec![GtaEvent::StreetEventStarted {
                kind: StreetEventKind::VipCashDrop,
                anchor: 1,
            }]
        );

        let cash = city.cash;
        let reputation = city.reputation;
        let reward = city.claim_event(1).expect("cash drop claimed");
        assert_eq!(reward, StreetEventKind::VipCashDrop.reward());
        assert_eq!(city.cash, cash + reward.cash);
        assert_eq!(city.reputation, reputation + reward.reputation);
        assert_eq!(city.events_claimed, 1);
        assert!(city.claim_event(1).is_none());

        // The scheduler never exceeds the active event cap.
        city.tick(GTA_STREET_EVENT_INTERVAL_SECS * 4.0, EscapeZone::Street);
        assert!(city.active_events().count() <= GTA_MAX_ACTIVE_EVENTS);
    }

    #[test]
    fn robbery_props_and_gang_cohorts_expose_phase_three_and_four_hooks() {
        let mut city = GtaState::new();
        let register = city.register_prop(RobberyPropKind::Register, 4, 850);
        let safe = city.register_prop(RobberyPropKind::Safe, 5, 2_400);
        let camera = city.register_prop(RobberyPropKind::Camera, 6, 999);
        let breaker = city.register_prop(RobberyPropKind::Breaker, 7, 0);
        assert_eq!(city.snapshot().props_remaining, 2);
        // Support props never hold cash.
        assert_eq!(city.prop(camera).map(|prop| prop.cash), Some(0));

        assert_eq!(city.rob_prop(register), Some(850));
        assert_eq!(city.rob_prop(register), None);
        assert_eq!(city.cash, GTA_STARTING_CASH + 850);
        assert_eq!(city.rob_prop(camera), None);
        assert!(city.disable_prop(camera));
        assert!(!city.disable_prop(camera));
        assert!(city.disable_prop(breaker));
        assert_eq!(city.rob_prop(safe), Some(2_400));
        assert_eq!(city.snapshot().props_remaining, 0);

        let cohort = city.register_cohort(GangFaction::JadeSerpents, 2, 3);
        assert_eq!(city.active_cohorts(), 1);
        assert_eq!(city.cohort(cohort).map(|c| c.alive), Some(3));
        assert!(!city.apply_cohort_casualties(cohort, 2));
        assert_eq!(city.cohort(cohort).map(|c| c.alive), Some(1));
        let events = city.tick(0.1, EscapeZone::Street);
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, GtaEvent::CohortWiped { .. }))
        );
        assert!(city.apply_cohort_casualties(cohort, 5));
        let events = city.tick(0.1, EscapeZone::Street);
        assert!(events.contains(&GtaEvent::CohortWiped {
            id: cohort,
            faction: GangFaction::JadeSerpents,
        }));
        assert_eq!(city.active_cohorts(), 0);
        assert_eq!(city.snapshot().cohorts_active, 0);
    }

    #[test]
    fn gunfire_and_robbery_hooks_escalate_heat() {
        let mut city = GtaState::new();
        let events = city.on_gunshot();
        assert_eq!(
            events,
            vec![GtaEvent::HeatEscalated {
                tier: HeatTier::PatrolInvestigate,
                stars: 1,
            }]
        );
        // A witness statement does not cross the next threshold.
        assert!(city.report_crime(HeatCrime::CivilianWitness).is_empty());
        assert_eq!(city.wanted.stars(), 1);
        // The robbery alarm does.
        let events = city.on_robbery_alarm();
        assert!(matches!(
            events.first(),
            Some(GtaEvent::HeatEscalated { stars: 2, .. })
        ));

        // Wanted heat escapes after enough quiet time in the MTR tunnels.
        let mut escaped = false;
        for _ in 0..20 {
            escaped |= city
                .tick(1.0, EscapeZone::MtrTunnel)
                .contains(&GtaEvent::HeatCleared);
        }
        assert!(escaped);
        assert_eq!(city.wanted.stars(), 0);
    }

    #[test]
    fn gta_state_round_trips_through_the_gta_state_channel() {
        let mut city = GtaState::new();
        city.accept_mission(MissionId::DataCathedral);
        city.advance_mission(1.0);
        city.tick(GTA_STREET_EVENT_INTERVAL_SECS, EscapeZone::Street);
        for _ in 0..4 {
            city.on_robbery_alarm();
        }

        let wire = city.net_state();
        assert_eq!(wire.phase, engine_core::net_protocol::gta_phase::CONTRACT);
        assert_eq!(wire.cash, city.cash);
        assert_eq!(wire.reputation, city.reputation);
        assert_eq!(wire.heat_stars, city.wanted.stars());
        assert_eq!(wire.heat, city.wanted.heat);
        assert_eq!(wire.tier, city.wanted.tier().as_wire());
        assert_eq!(wire.next_event_in, city.schedule.next_in);
        let mission = wire.mission.as_ref().expect("mission on the wire");
        assert_eq!(mission.id, "data_cathedral");
        assert_eq!(mission.fixer, "zero_nine");
        assert_eq!(
            mission.phase,
            engine_core::net_protocol::gta_mission_phase::ACTIVE
        );
        assert_eq!(mission.objective, 1);
        assert_eq!(mission.objective_count, 3);
        assert_eq!(mission.payout_cash, MissionId::DataCathedral.payout().cash);
        assert_eq!(wire.events.len(), 1);
        assert_eq!(wire.events[0].kind, "turf_war");

        // JSON round-trip matches what the SFU will publish.
        let json = serde_json::to_value(&wire).expect("serialise");
        let decoded: engine_core::GtaNetState = serde_json::from_value(json).expect("deserialise");
        assert_eq!(decoded, wire);

        // A fresh city adopts the shared fields from the wire frame.
        let mut remote = GtaState::new();
        assert!(remote.apply_remote(&decoded));
        assert_eq!(remote.cash, city.cash);
        assert_eq!(remote.reputation, city.reputation);
        assert_eq!(remote.wanted.stars(), city.wanted.stars());
        assert_eq!(remote.phase(), GtaPhase::Contract);
        assert_eq!(
            remote.active_mission().map(|mission| mission.id),
            Some(MissionId::DataCathedral)
        );
        assert_eq!(remote.active_events().count(), 1);
        assert_eq!(
            remote.active_events().next().map(|e| e.kind),
            Some(StreetEventKind::TurfWar)
        );
        // Re-applying the same frame is a no-op.
        assert!(!remote.apply_remote(&decoded));
    }

    #[test]
    fn wire_ids_round_trip_for_every_fixer_mission_and_event() {
        for fixer in FixerId::ALL {
            assert_eq!(FixerId::from_wire(fixer.as_wire()), Some(fixer));
        }
        for mission in MissionId::ALL {
            assert_eq!(MissionId::from_wire(mission.as_wire()), Some(mission));
            assert_eq!(
                mission.fixer(),
                MissionId::from_wire(mission.as_wire()).unwrap().fixer()
            );
            assert!(!mission.objectives().is_empty());
        }
        for kind in StreetEventKind::ALL {
            assert_eq!(StreetEventKind::from_wire(kind.as_wire()), Some(kind));
        }
        for prop in RobberyPropKind::ALL {
            assert_eq!(RobberyPropKind::from_wire(prop.as_wire()), Some(prop));
        }
        for faction in GangFaction::ALL {
            assert_eq!(GangFaction::from_wire(faction.as_wire()), Some(faction));
        }
        for phase in [
            MissionPhase::Offered,
            MissionPhase::Active,
            MissionPhase::Completed,
            MissionPhase::Failed,
        ] {
            assert_eq!(MissionPhase::from_wire(phase.as_wire()), Some(phase));
        }
        for phase in [GtaPhase::FreeRoam, GtaPhase::Contract] {
            assert_eq!(GtaPhase::from_wire(phase.as_wire()), Some(phase));
        }
        for tier in [
            HeatTier::Clear,
            HeatTier::PatrolInvestigate,
            HeatTier::CyberSwat,
            HeatTier::ExoResponse,
        ] {
            assert!(!tier.as_wire().is_empty());
            assert!(!tier.label().is_empty());
        }
        assert_eq!(FixerId::from_wire("unknown"), None);
        assert_eq!(MissionId::from_wire("unknown"), None);
    }

    #[test]
    fn escape_zone_reads_tunnel_and_midlevels_from_the_world_position() {
        assert_eq!(escape_zone_at(GTA_MTR_ZONE_CENTER), EscapeZone::MtrTunnel);
        // Tunnel wins over the elevated check when the two overlap.
        assert_eq!(
            escape_zone_at([GTA_MTR_ZONE_CENTER[0], 9.0, GTA_MTR_ZONE_CENTER[2]]),
            EscapeZone::MtrTunnel
        );
        assert_eq!(
            escape_zone_at([0.0, GTA_MIDLEVELS_MIN_Y, -30.0]),
            EscapeZone::MidLevelsAlley
        );
        assert_eq!(escape_zone_at([0.0, 0.2, -30.0]), EscapeZone::Street);
        // The tunnel boundary is inclusive at the documented radius.
        assert_eq!(
            escape_zone_at([
                GTA_MTR_ZONE_CENTER[0] + GTA_MTR_ZONE_RADIUS,
                0.25,
                GTA_MTR_ZONE_CENTER[2]
            ]),
            EscapeZone::MtrTunnel
        );
        assert_eq!(
            escape_zone_at([
                GTA_MTR_ZONE_CENTER[0] + GTA_MTR_ZONE_RADIUS + 0.1,
                0.25,
                GTA_MTR_ZONE_CENTER[2]
            ]),
            EscapeZone::Street
        );
    }

    #[test]
    fn response_spawner_escalates_with_the_tier_and_despawns_when_heat_drops() {
        let mut response = GtaResponse::new();
        assert_eq!(response.active_units(), 0);

        let directive = response.sync(HeatTier::PatrolInvestigate, 4);
        assert_eq!(directive.spawn.len(), 2);
        assert!(directive.despawn.is_empty());
        assert_eq!(
            directive.spawn[0].1,
            ResponseSpawn {
                unit: ResponseUnit::FootPatrol,
                anchor: 0
            }
        );
        assert_eq!(
            directive.spawn[1].1,
            ResponseSpawn {
                unit: ResponseUnit::PatrolCar,
                anchor: 1
            }
        );
        assert!(response.force.iter().all(|s| s.unit.is_combatant()));

        // Staying at the same tier does nothing.
        let directive = response.sync(HeatTier::PatrolInvestigate, 4);
        assert!(directive.spawn.is_empty() && directive.despawn.is_empty());

        // 3 stars swaps the patrols for a smaller Cyber-SWAT force.
        let directive = response.sync(HeatTier::CyberSwat, 4);
        assert_eq!(directive.despawn, vec![1]);
        assert_eq!(
            response.force,
            vec![ResponseSpawn {
                unit: ResponseUnit::CyberSwatVan,
                anchor: 0
            }]
        );

        // 4-5 stars turns the van slot into the exo and adds the sniper + van.
        let directive = response.sync(HeatTier::ExoResponse, 4);
        assert_eq!(directive.spawn.len(), 3);
        assert_eq!(directive.spawn[0].0, 0);
        assert_eq!(directive.spawn[0].1.unit, ResponseUnit::ArmoredExo);
        assert!(
            response
                .force
                .iter()
                .any(|spawn| spawn.unit == ResponseUnit::ArmoredExo)
        );
        assert!(
            response
                .force
                .iter()
                .any(|spawn| spawn.unit == ResponseUnit::RooftopSniper)
        );
        assert_eq!(response.active_units(), 3);

        // Cooling to zero despawns every body.
        let directive = response.sync(HeatTier::Clear, 4);
        assert_eq!(directive.despawn, vec![0, 1, 2]);
        assert_eq!(response.active_units(), 0);
        assert!(response.force.is_empty());

        // Manual clear reports the slots that must be emptied.
        response.sync(HeatTier::PatrolInvestigate, 4);
        assert_eq!(response.clear(), vec![0, 1]);
        assert_eq!(response.tier, HeatTier::Clear);
    }

    #[test]
    fn profile_round_trips_wallet_reputation_and_stash_through_the_store() {
        let mut city = GtaState::new();
        city.cash = 7_200;
        city.reputation = 140;
        city.stash.credits = 2_100;
        city.missions_completed = 2;
        city.events_claimed = 1;

        let mut store = MemoryGtaStash::default();
        city.save_profile(&mut store).expect("profile save");

        let mut restored = GtaState::new();
        restored.load_profile(&store);
        assert_eq!(restored.cash, 7_200);
        assert_eq!(restored.reputation, 140);
        assert_eq!(restored.stash.credits, 2_100);
        assert_eq!(restored.missions_completed, 2);
        assert_eq!(restored.events_claimed, 1);
        // The live loop stays session-local.
        assert!(restored.mission.is_none());
        assert_eq!(restored.wanted.heat, 0.0);
        assert_eq!(restored.schedule.spawned, 0);
    }

    #[test]
    fn every_fixer_owns_one_of_the_four_missions() {
        for fixer in FixerId::ALL {
            assert_eq!(fixer.mission().fixer(), fixer);
            assert!(MissionId::ALL.contains(&fixer.mission()));
        }
        assert_eq!(FixerId::AuntieMei.mission(), MissionId::NeonShakedown);
        assert_eq!(FixerId::BigFai.mission(), MissionId::HarbourHaul);
    }

    #[test]
    fn fixer_ids_match_the_four_character_asset_folders() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/characters");
        for fixer in FixerId::ALL {
            let dir = root.join(fixer.as_wire());
            let glb = dir.join(format!("{}.glb", fixer.as_wire()));
            assert!(glb.is_file(), "missing fixer GLB {}", glb.display());
            for tex in ["albedo.png", "rough.png"] {
                assert!(
                    dir.join(tex).is_file(),
                    "missing {} for {}",
                    tex,
                    fixer.as_wire()
                );
            }
        }
        assert_eq!(
            FixerId::ALL.map(FixerId::as_wire),
            ["auntie_mei", "kieran_vance", "zero_nine", "big_fai"]
        );
    }
}
