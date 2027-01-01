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

use crate::character_custom::{BackGearId, CharacterAppearance, HeadwearId};
use crate::lane_graph::{AuthoredRoadSource, LaneGraph, LaneRoute, PurePursuit, plan_lane_route};
use crate::player::LocalPlayer;
use engine_core::GameMode;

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
/// Heat one *witnessed* public discharge adds (W1 tuning).
///
/// Deliberately far below the first star threshold (10): a single shot, a whole
/// shotgun pellet spread or a burst of witnesses is one low-impact report, not a
/// star. Trial pacing with the 10/30 thresholds: one star at ~4 s and two stars
/// at ~14 s of continuous public fire.
pub const GTA_GUNFIRE_HEAT: f32 = 2.0;
/// Minimum simulation seconds between two credited discharges. Sustained fire
/// therefore reports at 1 Hz in simulation time regardless of render rate.
pub const GTA_GUNFIRE_REPORT_INTERVAL_SECS: f32 = 1.0;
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

// ---------------------------------------------------------------------------
// Player loadout (v0.2.4 Workstream C)
// ---------------------------------------------------------------------------

/// GTA sandbox HP ceiling: the open-city protagonist survives a firefight.
pub const GTA_SANDBOX_MAX_HP: f32 = 420.0;
/// GTA sandbox armour ceiling, matching the HP ceiling.
pub const GTA_SANDBOX_MAX_ARMOR: f32 = 420.0;
/// Every other mode keeps the v0.2.3 100 HP baseline.
pub const DEFAULT_MAX_HP: f32 = 100.0;
/// Every other mode keeps the v0.2.3 100 armour baseline.
pub const DEFAULT_MAX_ARMOR: f32 = 100.0;

/// Mode-owned HP/armour ceilings.
///
/// These are run state, never persisted: [`GtaProfile`] stores appearance,
/// wallet, reputation and stash only, so a saved profile can never pin a
/// player's HP or armour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GtaSandboxStats {
    pub max_hp: f32,
    pub max_armor: f32,
}

impl GtaSandboxStats {
    /// The 420/420 open-city loadout.
    pub const SANDBOX: Self = Self {
        max_hp: GTA_SANDBOX_MAX_HP,
        max_armor: GTA_SANDBOX_MAX_ARMOR,
    };
    /// The 100/100 baseline every other mode keeps.
    pub const DEFAULT: Self = Self {
        max_hp: DEFAULT_MAX_HP,
        max_armor: DEFAULT_MAX_ARMOR,
    };

    /// Selects the loadout for a mode without mutating anything.
    pub const fn for_mode(mode: GameMode) -> Self {
        if matches!(mode, GameMode::Gta) {
            Self::SANDBOX
        } else {
            Self::DEFAULT
        }
    }

    /// Applies both ceilings to the player. `set_max_hp`/`set_max_armor` refill
    /// the current pools, matching the v0.2.3 `body` rescale contract.
    pub fn apply(self, player: &mut LocalPlayer) {
        player.set_max_hp(self.max_hp);
        player.set_max_armor(self.max_armor);
    }
}

/// Applies the mode's ceilings. Called on mode entry and whenever a mode switch
/// happens, so a previous GTA run can never leak 420 maxima into another mode.
pub fn apply_mode_loadout(player: &mut LocalPlayer, mode: GameMode) {
    GtaSandboxStats::for_mode(mode).apply(player);
}

/// GTA respawn (wasted, mode entry or a debug spawn): the sandbox ceilings are
/// applied before the respawn so the new body starts at 420 HP / 420 armour.
pub fn respawn_gta(player: &mut LocalPlayer, spawn: Vec3) {
    GtaSandboxStats::SANDBOX.apply(player);
    player.respawn(spawn);
}

// ---------------------------------------------------------------------------
// Phase 4b armoured cash transport
// ---------------------------------------------------------------------------

/// Cruise speed of the armoured van in metres per second (~20 km/h, believable
/// for a loaded van threading the tramway).
pub const GTA_TRANSPORT_SPEED: f32 = 5.6;
/// Rear-door health. Shots chip it; crossing zero tears the doors open.
pub const GTA_TRANSPORT_DOOR_HP: f32 = 240.0;
/// Damage one player bullet applies to the doors.
pub const GTA_TRANSPORT_DOOR_SHOT_DAMAGE: f32 = 45.0;
/// The ambush arms when the player is this close to the van (or damages it).
pub const GTA_TRANSPORT_AMBUSH_RADIUS: f32 = 18.0;
/// Pickup radius for spilled cash bundles / intel crates.
pub const GTA_TRANSPORT_LOOT_RADIUS: f32 = 3.2;
/// Cash bundles spilled by the open doors.
pub const GTA_TRANSPORT_CASH_BUNDLES: u8 = 4;
/// Cash inside one spilled bundle.
pub const GTA_TRANSPORT_BUNDLE_CASH: i32 = 1_400;
/// Intel crates spilled by the open doors.
pub const GTA_TRANSPORT_INTEL_CRATES: u8 = 2;
/// Stash credits one intel crate is worth.
pub const GTA_TRANSPORT_INTEL_STASH: i32 = 750;
/// Escort detail spawned by the ambush (wave one) and by the open doors.
pub const GTA_TRANSPORT_ESCORT_SIZE: u8 = 3;
/// Wanted stars added when the ambush trips.
pub const GTA_TRANSPORT_AMBUSH_STARS: u8 = 2;
/// Van pauses at the pickup and drop-off beats.
pub const GTA_TRANSPORT_BEAT_WAIT_SECS: f32 = 2.0;
/// Tightest radius the van's controller may use. Cruising corners are filleted
/// to 5.5 m from the authored lane graph; the lower limit only unlocks the
/// authored junction hairpins (the Des Voeux east switch is a 5.9 m carriageway
/// U-turn) and the Mid-Levels dock apron loop.
pub const GTA_TRANSPORT_TURN_RADIUS: f32 = 3.0;
/// Street events fire roughly every eight minutes.
pub const GTA_STREET_EVENT_INTERVAL_SECS: f32 = 480.0;
/// A street event stays on the map for 90 seconds.
pub const GTA_STREET_EVENT_DURATION_SECS: f32 = 90.0;
/// Never leave more than one street event live at once.
pub const GTA_MAX_ACTIVE_EVENTS: usize = 1;
/// Share of contract money routed to the safehouse stash instead of the wallet.
pub const GTA_STASH_SPLIT_PERCENT: i32 = 25;
pub const GTA_STARTING_CASH: i32 = 500;
pub const GTA_STARTING_REPUTATION: i32 = 0;

// ---------------------------------------------------------------------------
// Wanted heat
// ---------------------------------------------------------------------------

/// Crimes that raise heat. The alarms are hooks the host calls when it sees the
/// matching event (gunfire, a robbed register, a witness, a downed officer).
///
/// Only [`HeatCrime::Gunfire`] is downgraded to a witness-aware, rate-limited
/// low-impact crime (W1). Officer-down, robbery alarm, property damage and a
/// witness statement keep their full weight so a quieter gunfire rule can never
/// make an explicit alarm inert.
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
            Self::Gunfire => GTA_GUNFIRE_HEAT,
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

/// Witness fallback for ordinary gunfire.
///
/// The host has no per-location witness actor yet, so the rules use the same
/// line-of-sight zones as the escape model: the open street is overlooked and
/// reports a discharge, while the Mid-Levels alleys and the MTR tunnels break
/// line of sight and do not. This is a documented fallback, not a silent
/// "everything is witnessed" default; a future witness system can replace it
/// through [`GtaState::on_gunshot_observed`].
pub const fn witnesses_at(zone: EscapeZone) -> bool {
    matches!(zone, EscapeZone::Street)
}

/// Heat credited by one witnessed discharge: at most [`GTA_GUNFIRE_HEAT`].
/// Pellet count is accepted so a shotgun spread is provably one report.
pub fn heat_from_one_discharge(pellets: u32) -> f32 {
    if pellets == 0 { 0.0 } else { GTA_GUNFIRE_HEAT }
}

/// Replays public discharges fired at `times` (simulation seconds, ascending)
/// through the real heat model, including the street witness fallback, decay
/// and the once-per-second report gate. Returns the final star count.
pub fn stars_after_public_shots(times: &[f32]) -> u8 {
    heat_after_public_shots(times).1
}

/// Same replay as [`stars_after_public_shots`]; returns `(heat, stars)` so the
/// heat-versus-time table can be asserted directly.
pub fn heat_after_public_shots(times: &[f32]) -> (f32, u8) {
    let mut heat = WantedHeat::default();
    let mut now = 0.0f32;
    for &at in times {
        let at = if at > now { at } else { now };
        heat.tick(at - now, EscapeZone::Street);
        now = at;
        heat.report_discharge(true);
    }
    (heat.heat, heat.stars())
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

/// Outcome of one discharge passed through the witness-aware gunfire rule.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DischargeReport {
    /// A zone/observer had eyes on the shot.
    pub witnessed: bool,
    /// Heat was actually credited (witnessed, unsuppressed and past the gate).
    pub credited: bool,
    pub heat_added: f32,
    pub change: HeatChange,
}

/// Wanted heat model: 0-5 stars over a 0-100 point scale with a quiet grace
/// period, a line-of-sight escape bonus and bribe suppression.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WantedHeat {
    pub heat: f32,
    /// Seconds since the last reported crime.
    pub quiet_secs: f32,
    /// Remaining bribe suppression window.
    pub suppressed_secs: f32,
    /// Simulation clock advanced by [`Self::tick`]. Drives the gunfire gate
    /// without depending on render rate or wall time.
    pub clock_secs: f32,
    /// Host-pinned decay floor (v0.2.5 W1 host wiring). While a low-heat
    /// encounter is challenging a compliant player the host pins the star tier
    /// that opened the contact, so the meter cannot decay underneath the 4 s
    /// window and stand the response down mid-challenge. `None` keeps the
    /// documented decay, which is what a distant patrol or a fleeing suspect
    /// gets.
    pub held_floor: Option<f32>,
    /// Simulation time of the last credited discharge (`None` before the first).
    last_gunfire_secs: Option<f32>,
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

    /// Raises the meter by whole stars without banking heat over the next
    /// threshold. Used by the Phase 4b transport ambush.
    pub fn escalate_stars(&mut self, stars: u8) -> HeatChange {
        let stars_before = self.stars();
        let target = stars_before.saturating_add(stars).min(GTA_MAX_HEAT_STARS);
        self.set_stars(target);
        HeatChange {
            stars_before,
            stars_after: self.stars(),
            escaped: false,
        }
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

    /// One ordinary discharge (W1 rule).
    ///
    /// * an unwitnessed shot is never reported,
    /// * a witnessed shot is worth [`GTA_GUNFIRE_HEAT`] once per
    ///   [`GTA_GUNFIRE_REPORT_INTERVAL_SECS`] of *simulation* time, whatever
    ///   the pellet count or witness count,
    /// * bribe suppression freezes the meter and does not bank reports,
    /// * a witnessed shot still refreshes the quiet timer (the street heard it).
    pub fn report_discharge(&mut self, witnessed: bool) -> DischargeReport {
        let stars_before = self.stars();
        let mut report = DischargeReport {
            witnessed,
            change: HeatChange {
                stars_before,
                stars_after: stars_before,
                escaped: false,
            },
            ..Default::default()
        };
        if !witnessed {
            return report;
        }
        self.quiet_secs = 0.0;
        let due = self
            .last_gunfire_secs
            .is_none_or(|last| self.clock_secs - last >= GTA_GUNFIRE_REPORT_INTERVAL_SECS - 1e-4);
        if !self.is_suppressed() && due {
            self.last_gunfire_secs = Some(self.clock_secs);
            self.heat = (self.heat + GTA_GUNFIRE_HEAT).min(GTA_MAX_HEAT);
            report.credited = true;
            report.heat_added = GTA_GUNFIRE_HEAT;
        }
        report.change.stars_after = self.stars();
        report
    }

    /// Advances heat decay. Heat only starts dropping after
    /// [`GTA_HEAT_GRACE_SECS`] of quiet, and hiding in an alley/MTR multiplies
    /// the decay rate.
    pub fn tick(&mut self, dt: f32, zone: EscapeZone) -> HeatChange {
        let stars_before = self.stars();
        let mut escaped = false;
        if dt > 0.0 {
            self.clock_secs += dt;
            self.quiet_secs += dt;
            if self.suppressed_secs > 0.0 {
                self.suppressed_secs = (self.suppressed_secs - dt).max(0.0);
            }
            if self.quiet_secs >= GTA_HEAT_GRACE_SECS && self.is_wanted() {
                let rate = GTA_HEAT_DECAY_PER_SEC * zone.concealment();
                self.heat = (self.heat - rate * dt).max(0.0);
                if let Some(floor) = self.held_floor {
                    // The host is holding an arrest window open: stall the
                    // decay at the pinned tier instead of clearing the star and
                    // standing the contact down underneath the challenge.
                    self.heat = self.heat.max(floor.clamp(0.0, GTA_MAX_HEAT));
                }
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

    /// Non-lethal arrest: clears the meter without the bribe suppression window
    /// and re-arms the gunfire gate for the next wanted streak.
    pub fn clear_heat(&mut self) -> HeatChange {
        let stars_before = self.stars();
        self.heat = 0.0;
        self.quiet_secs = 0.0;
        self.held_floor = None;
        self.last_gunfire_secs = None;
        HeatChange {
            stars_before,
            stars_after: 0,
            escaped: stars_before > 0,
        }
    }

    /// Bribe terminal effect: wipes the meter and opens a suppression window.
    pub fn bribe(&mut self) -> HeatChange {
        let stars_before = self.stars();
        self.heat = 0.0;
        self.quiet_secs = 0.0;
        self.held_floor = None;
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
    /// Gang cohorts guarding the event. Loot is claimable only once every
    /// linked cohort is wiped (turf war: both sides; VIP drop: the guards).
    #[serde(default)]
    pub cohorts: Vec<u32>,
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

/// Index of a Phase 3a anchor id inside the shared `all_anchors()` order.
fn catalogue_anchor_index(id: &str) -> usize {
    use crate::map_hk_cyberpunk::v022_gta_anchors as anchors;
    anchors::all_anchors()
        .position(|anchor| anchor.id == id)
        .unwrap_or(0)
}

/// Static Phase 4a patrols built from the Phase 3a gang/mission anchors:
/// Neon Dragon den, Des Voeux contraband crates, Mid-Levels L2 skybridge,
/// rooftop relay and the tramway turf-war patch.
pub fn gang_cohort_specs() -> Vec<CohortSpec> {
    use crate::map_hk_cyberpunk::v022_gta_anchors as anchors;

    let spec = |faction: GangFaction,
                id: &'static str,
                label: &'static str,
                size: u8,
                lieutenants: u8,
                mission: Option<MissionId>| {
        let anchor = anchors::anchor_by_id(id).unwrap_or_else(|| {
            unreachable!("Phase 3a anchor {id} must exist for gang cohort specs")
        });
        CohortSpec {
            faction,
            anchor: catalogue_anchor_index(id),
            anchor_id: id,
            label,
            pos: anchor.pos.to_array(),
            size,
            lieutenants,
            mission,
        }
    };

    vec![
        spec(
            GangFaction::NeonDragons,
            "mission_neon_dragon_entry",
            "NEON DRAGON DEN",
            2,
            1,
            Some(MissionId::NeonShakedown),
        ),
        spec(
            GangFaction::KowloonChrome,
            "mission_warehouse_contraband_crates",
            "DES VOEUX CONTRABAND",
            2,
            1,
            Some(MissionId::HarbourHaul),
        ),
        spec(
            GangFaction::BlackLotus,
            "mission_inspection_l2_skybridge",
            "L2 SKYBRIDGE WATCH",
            1,
            1,
            Some(MissionId::DataCathedral),
        ),
        spec(
            GangFaction::BlackLotus,
            "mission_inspection_rooftop",
            "ROOFTOP RELAY WATCH",
            2,
            1,
            Some(MissionId::DataCathedral),
        ),
        // Kieran's ledger van: the courier's only street-level guard detail,
        // parked at the final drop so the contract always has a linked cohort
        // to wipe even when it is accepted from the Central storefront spawn.
        spec(
            GangFaction::KowloonChrome,
            "cash_route_final_drop",
            "LEDGER VAN CREW",
            2,
            1,
            Some(MissionId::CanalCourier),
        ),
        spec(
            GangFaction::NeonDragons,
            "event_turf_war_des_voeux_tramway",
            "TRAMWAY PATROL",
            1,
            0,
            None,
        ),
    ]
}

/// Number of bots a gang event spawns per side.
pub const GTA_EVENT_COHORT_SIZE: u8 = 2;

// ---------------------------------------------------------------------------
// Phase 4b armoured cash transport
// ---------------------------------------------------------------------------

/// Where the van is in its run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransportPhase {
    /// Driving the six Des Voeux beats, doors locked.
    EnRoute,
    /// Player got close or hit the van: escorts out, heat up, van halted.
    Ambushed,
    /// Rear doors torn open; cash and intel are on the road.
    DoorsOpen,
    /// Every spilled bundle and crate picked up.
    HaulSecured,
    /// Route finished or the player shook the heat; escorts are gone.
    Escaped,
}

impl TransportPhase {
    pub const fn label(self) -> &'static str {
        match self {
            Self::EnRoute => "EN ROUTE",
            Self::Ambushed => "AMBUSHED",
            Self::DoorsOpen => "DOORS OPEN",
            Self::HaulSecured => "HAUL SECURED",
            Self::Escaped => "ESCAPED",
        }
    }
}

/// Spilled cargo kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportLootKind {
    CashBundle,
    IntelCrate,
}

impl TransportLootKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::CashBundle => "CASH BUNDLE",
            Self::IntelCrate => "INTEL CRATE",
        }
    }
}

/// One piece of spilled cargo lying on the road.
#[derive(Clone, Debug, PartialEq)]
pub struct TransportLoot {
    pub id: u32,
    pub kind: TransportLootKind,
    pub pos: [f32; 3],
    pub taken: bool,
}

/// Result of one `[E]` pickup at the van.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransportPickup {
    pub kind: TransportLootKind,
    pub cash: i32,
    pub stash: i32,
    pub haul_secured: bool,
    /// Totals secured so far, for the haul-secured banner.
    pub secured_cash: i32,
    pub secured_intel: u32,
}

/// The armoured cash van. Movement is a simple waypoint follow; the host owns
/// the visual actor and reads this for the marker, doors and escort count.
#[derive(Clone, Debug, PartialEq)]
pub struct ArmoredTransport {
    pub pos: [f32; 3],
    pub yaw: f32,
    /// Next route waypoint index (`1..CASH_ROUTE_WAYPOINTS.len()`).
    pub beat: usize,
    pub wait_secs: f32,
    pub doors_hp: f32,
    pub phase: TransportPhase,
    pub loot: Vec<TransportLoot>,
    /// Cohort ids of the live escort detail.
    pub escorts: Vec<u32>,
    /// 1 = ambush detail, 2 = second wave when the doors open.
    pub waves: u8,
    pub stars_added: u8,
    pub secured_cash: i32,
    pub secured_intel: u32,
    pub since_ambush: f32,
    /// QA/screenshot hold: keeps the van parked without tripping the ambush.
    pub demo_hold: bool,
    /// The player has been outside the ambush radius since the van spawned, so
    /// walking in trips it. A player who spawns inside the radius (the Des
    /// Voeux storefront is 6 m from the depot beat) has to leave and come back
    /// instead of starting every session ambushed.
    pub ambush_armed: bool,
    /// Lane-graph route produced by A*; the van follows it with pure pursuit.
    pub route: LaneRoute,
    /// Lookahead cursor into `route.points`.
    pub cursor: usize,
    /// Next unvisited `route.stops` entry.
    pub next_stop: usize,
    pub speed: f32,
}

impl ArmoredTransport {
    pub fn doors_fraction(&self) -> f32 {
        (self.doors_hp / GTA_TRANSPORT_DOOR_HP).clamp(0.0, 1.0)
    }

    pub fn loot_remaining(&self) -> u32 {
        self.loot.iter().filter(|loot| !loot.taken).count() as u32
    }

    pub fn is_live(&self) -> bool {
        matches!(
            self.phase,
            TransportPhase::EnRoute | TransportPhase::Ambushed | TransportPhase::DoorsOpen
        )
    }
}

/// HUD view of the transport, snapshotted with the rest of the GTA state.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TransportView {
    pub pos: [f32; 3],
    pub yaw: f32,
    pub beat: usize,
    pub beat_count: usize,
    pub phase: TransportPhase,
    pub doors_hp: f32,
    pub doors_max: f32,
    pub loot_remaining: u32,
    pub escorts_alive: u32,
    pub stars_added: u8,
}

/// How long `E` must be held for each interactive prop kind.
pub const fn hold_required_secs(kind: RobberyPropKind) -> Option<f32> {
    match kind {
        RobberyPropKind::Register => Some(GTA_REGISTER_HOLD_SECS),
        RobberyPropKind::Safe => Some(GTA_SAFE_HOLD_SECS),
        RobberyPropKind::BribeTerminal => Some(GTA_BRIBE_HOLD_SECS),
        _ => None,
    }
}

/// Hold-to-crack progress. Dropping a [`HoldTimer`] is the cancel path: the
/// next hold starts from zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HoldTimer {
    pub prop_id: u32,
    pub elapsed: f32,
    pub required: f32,
}

impl HoldTimer {
    pub fn new(prop_id: u32, kind: RobberyPropKind) -> Option<Self> {
        hold_required_secs(kind).map(|required| Self {
            prop_id,
            elapsed: 0.0,
            required,
        })
    }

    /// Advances the hold; returns true on completion.
    pub fn advance(&mut self, dt: f32) -> bool {
        self.elapsed += dt.max(0.0);
        self.elapsed >= self.required
    }

    pub fn progress(&self) -> f32 {
        if self.required <= 0.0 {
            1.0
        } else {
            (self.elapsed / self.required).clamp(0.0, 1.0)
        }
    }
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

/// Wraps a yaw angle into `(-PI, PI]`.
pub fn wrap_yaw(yaw: f32) -> f32 {
    (yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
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

/// Gang factions the Phase 4a cohorts belong to. They reuse the existing
/// punk/ninja, botty/scifi and swat/ninja rigs respectively.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GangFaction {
    /// LKF alley flankers: SMG/shotgun, molotovs, fast and aggressive.
    NeonDragons,
    /// Des Voeux depot guards: AK-47, armour plates, suppressive mid-range.
    KowloonChrome,
    /// Mid-Levels walkway/rooftop marksmen: suppressed M4/sniper, flashbangs.
    BlackLotus,
}

impl GangFaction {
    pub const ALL: [GangFaction; 3] = [
        GangFaction::NeonDragons,
        GangFaction::KowloonChrome,
        GangFaction::BlackLotus,
    ];

    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::NeonDragons => "neon_dragons",
            Self::KowloonChrome => "kowloon_chrome",
            Self::BlackLotus => "black_lotus",
        }
    }

    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "neon_dragons" | "dragons" => Some(Self::NeonDragons),
            "kowloon_chrome" | "chrome" => Some(Self::KowloonChrome),
            "black_lotus" | "black_lotus_triad" | "lotus" => Some(Self::BlackLotus),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::NeonDragons => "NEON DRAGONS",
            Self::KowloonChrome => "KOWLOON CHROME",
            Self::BlackLotus => "BLACK-LOTUS",
        }
    }

    /// Faction combat profile shared by the bot spawner and the rules tests.
    pub const fn profile(self) -> GangProfile {
        match self {
            Self::NeonDragons => GangProfile {
                primary_weapon: "MP9",
                secondary_weapon: "SHOTGUN",
                grenade: "MOLOTOV",
                armor: 60.0,
                accuracy: 0.72,
                aggression: 1.20,
                preferred_range: 10.0,
                flank_bias: 1.0,
                callout_secs: 6.0,
                retreat_at: 0.45,
                laser_sight: false,
                suppressed: false,
                throws_flash: false,
                throws_frag: true,
            },
            Self::KowloonChrome => GangProfile {
                primary_weapon: "AK-47",
                secondary_weapon: "ARMOR PLATE",
                grenade: "FRAG",
                armor: 140.0,
                accuracy: 0.82,
                aggression: 0.95,
                preferred_range: 24.0,
                flank_bias: 0.35,
                callout_secs: 8.0,
                retreat_at: 0.15,
                laser_sight: false,
                suppressed: false,
                throws_flash: false,
                throws_frag: true,
            },
            Self::BlackLotus => GangProfile {
                primary_weapon: "M4A1-S",
                secondary_weapon: "AWP",
                grenade: "FLASHBANG",
                armor: 100.0,
                accuracy: 0.93,
                aggression: 0.80,
                preferred_range: 38.0,
                flank_bias: 0.60,
                callout_secs: 10.0,
                retreat_at: 0.30,
                laser_sight: true,
                suppressed: true,
                throws_flash: true,
                throws_frag: false,
            },
        }
    }
}

/// Faction-specific AI knobs. The bot layer mirrors these numbers into
/// [`crate::bots::BotProfile`]; keeping them as data makes them testable without
/// a physics world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GangProfile {
    pub primary_weapon: &'static str,
    pub secondary_weapon: &'static str,
    /// Grenade family label (`MOLOTOV`, `FRAG`, `FLASHBANG`).
    pub grenade: &'static str,
    pub armor: f32,
    /// 0..1 hit accuracy / damage scalar.
    pub accuracy: f32,
    /// 0..~1.2 aggression multiplier for chase and flanking.
    pub aggression: f32,
    /// Preferred engagement distance in metres.
    pub preferred_range: f32,
    /// 0..1 tendency to swing wide instead of holding the lane.
    pub flank_bias: f32,
    /// Seconds between contact callouts.
    pub callout_secs: f32,
    /// Retreat below this fraction of max HP (0 = never).
    pub retreat_at: f32,
    pub laser_sight: bool,
    pub suppressed: bool,
    pub throws_flash: bool,
    pub throws_frag: bool,
}

/// A Phase 4a gang cohort: the host spawns `size` bots at `anchor` and reports
/// casualties back through [`GtaState::apply_cohort_casualties`] /
/// [`GtaState::on_cohort_kills`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GangCohort {
    pub id: u32,
    pub faction: GangFaction,
    pub anchor: usize,
    pub size: u8,
    pub alive: u8,
    /// Lieutenants inside the cohort; their kills weigh double.
    #[serde(default)]
    pub lieutenants: u8,
    /// Fixer contract this cohort feeds when its members die.
    #[serde(default)]
    pub mission: Option<MissionId>,
    /// Set when the cohort joins a street event or the player's heat chase.
    pub aggro: bool,
}

impl GangCohort {
    pub const fn is_wiped(&self) -> bool {
        self.alive == 0
    }

    /// Fraction of the current mission objective one casualty is worth.
    pub fn kill_progress(&self, lieutenant: bool) -> f32 {
        let unit = 1.0 / (self.size.max(1) as f32 * 2.0);
        if lieutenant { unit * 2.0 } else { unit }
    }
}

/// Static spawn definition derived from the Phase 3a gang/mission anchors.
#[derive(Clone, Debug, PartialEq)]
pub struct CohortSpec {
    pub faction: GangFaction,
    pub anchor: usize,
    pub anchor_id: &'static str,
    pub label: &'static str,
    pub pos: [f32; 3],
    pub size: u8,
    pub lieutenants: u8,
    pub mission: Option<MissionId>,
}

/// Safehouse stash contents. Phase 3 replaces the item ids with the Worker's
/// `StashNet` payload; the credits seam already matches it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GtaStash {
    pub credits: i32,
    pub items: Vec<String>,
}

/// Everything that must survive a restart: wallet, reputation, stash and the
/// player's outfit. Persisted through [`GtaStashStore::save_profile`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GtaProfile {
    pub cash: i32,
    pub reputation: i32,
    pub stash: GtaStash,
    #[serde(default)]
    pub missions_completed: u32,
    #[serde(default)]
    pub events_claimed: u32,
    /// `None` for profiles written before v0.2.3, so the boot path can fall back
    /// to [`CharacterAppearance::player_default`] (the bare v0.2.13 look, no
    /// wearable equipped) instead of the all-zero wire appearance.
    #[serde(default)]
    pub appearance: Option<CharacterAppearance>,
    /// v0.2.13 marker: `true` once the "wearables are opt-in" migration has run
    /// on this profile (or once this build has written it). Profiles from
    /// earlier builds lack the key, so `serde` reads `false` and
    /// [`GtaProfile::migrate_legacy_wearables`] clears the old cap + backpack
    /// default exactly once.
    #[serde(default)]
    pub wearables_migrated: bool,
}

impl Default for GtaProfile {
    fn default() -> Self {
        Self {
            cash: GTA_STARTING_CASH,
            reputation: GTA_STARTING_REPUTATION,
            stash: GtaStash::default(),
            missions_completed: 0,
            events_claimed: 0,
            appearance: None,
            wearables_migrated: false,
        }
    }
}

impl GtaProfile {
    /// One-time v0.2.13 migration: earlier builds stored the baseball cap and the
    /// courier backpack as equipped, so a returning player would still boot
    /// dressed after the defaults changed.
    ///
    /// The first load of a pre-marker profile clears both wearable sockets and
    /// sets [`Self::wearables_migrated`], which the store persists. Every later
    /// deliberate choice (re-equipping from the `[I]` panel) is written with the
    /// marker already set, so it is never cleared again. Returns `true` when the
    /// profile was changed and needs writing back.
    pub fn migrate_legacy_wearables(&mut self) -> bool {
        if self.wearables_migrated {
            return false;
        }
        if let Some(appearance) = self.appearance.as_mut() {
            *appearance = appearance
                .with_equipment(HeadwearId::None, BackGearId::None)
                .sanitized();
        }
        self.wearables_migrated = true;
        true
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

#[derive(Clone, Copy, Debug, PartialEq)]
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
    pub transport: Option<TransportView>,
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
    TransportAmbushed {
        stars: u8,
        escorts: u32,
    },
    TransportDoorsOpened {
        loot: u32,
    },
    TransportLootSecured {
        kind: TransportLootKind,
        cash: i32,
    },
    TransportHaulSecured {
        cash: i32,
        intel: u32,
    },
    TransportEscaped,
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
    /// Phase 4b armoured cash transport, present while the sandbox is live.
    pub transport: Option<ArmoredTransport>,
    /// Latest silent/loud alarm banner (Phase 3b).
    pub alarm: Option<AlarmBanner>,
    /// Per-terminal cooldown seconds (Phase 3b).
    pub bribe_cooldowns: Vec<(u32, f32)>,
    pub missions_completed: u32,
    pub events_claimed: u32,
    pub bribes_paid: u32,
    /// Last zone the host reported through [`GtaState::tick`]; supplies the
    /// documented witness fallback for ordinary gunfire.
    pub last_zone: EscapeZone,
    /// Rules-side events produced by a synchronous hook (for example the loud
    /// lock shot inside [`GtaState::breach_prop`]) and drained by the next
    /// public rules call, so a hook that returns no events still reaches the
    /// host HUD on the same frame.
    pending_events: Vec<GtaEvent>,
    next_prop_id: u32,
    next_cohort_id: u32,
    next_loot_id: u32,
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
            transport: None,
            alarm: None,
            bribe_cooldowns: Vec::new(),
            missions_completed: 0,
            events_claimed: 0,
            bribes_paid: 0,
            last_zone: EscapeZone::Street,
            pending_events: Vec::new(),
            next_prop_id: 1,
            next_cohort_id: 1,
            next_loot_id: 1,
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

    /// Takes the events queued by a synchronous hook.
    fn drain_pending(&mut self) -> Vec<GtaEvent> {
        std::mem::take(&mut self.pending_events)
    }

    /// Gunfire hook: the host calls this for every GTA shot.
    ///
    /// Ordinary gunfire is now a low-impact, witness-aware crime (W1): one
    /// credited report per [`GTA_GUNFIRE_REPORT_INTERVAL_SECS`] of simulation
    /// time, worth [`GTA_GUNFIRE_HEAT`], never per pellet or per witness. The
    /// witness signal comes from the documented [`witnesses_at`] fallback on the
    /// zone the last [`Self::tick`] reported.
    pub fn on_gunshot(&mut self) -> Vec<GtaEvent> {
        let witnessed = witnesses_at(self.last_zone);
        self.on_gunshot_observed(witnessed, 1)
    }

    /// Witness- and pellet-aware discharge entry point for a future witness
    /// system. `pellets` is accepted so a shotgun spread is provably one report.
    pub fn on_gunshot_observed(&mut self, witnessed: bool, pellets: u32) -> Vec<GtaEvent> {
        let mut events = self.drain_pending();
        if pellets == 0 {
            return events;
        }
        let report = self.wanted.report_discharge(witnessed);
        events.extend(self.heat_event(report.change));
        events
    }

    /// Loud lock shot at a store: a robbery in progress, not ordinary gunfire.
    /// Keeps the high-severity alarm as its own source (W1).
    pub fn on_lock_shot(&mut self) -> Vec<GtaEvent> {
        self.report_crime(HeatCrime::RobberyAlarm)
    }

    /// Officer-down alarm hook (high severity). The plan keeps this distinct
    /// from gunfire so a quieter discharge rule cannot make it inert.
    pub fn on_officer_down(&mut self) -> Vec<GtaEvent> {
        self.report_crime(HeatCrime::OfficerDown)
    }

    /// Robbery alarm hook: tripped register, safe or shopfront.
    pub fn on_robbery_alarm(&mut self) -> Vec<GtaEvent> {
        self.report_crime(HeatCrime::RobberyAlarm)
    }

    /// Non-lethal arrest (W1): clears wanted heat with no cash penalty and no
    /// death state. The host shows `ARRESTED`, withdraws the response through
    /// the existing [`GtaEvent::HeatCleared`] handling and routes the player
    /// through the existing GTA safe respawn exactly once.
    ///
    /// Idempotent: a second call on an already-clear meter returns no events.
    pub fn on_arrest(&mut self) -> Vec<GtaEvent> {
        let change = self.wanted.clear_heat();
        let mut events = self.drain_pending();
        if change.stars_before > 0 {
            events.push(GtaEvent::HeatCleared);
        }
        events
    }

    pub fn report_crime(&mut self, crime: HeatCrime) -> Vec<GtaEvent> {
        let change = self.wanted.report_crime(crime);
        let mut events = self.drain_pending();
        events.extend(self.heat_event(change));
        events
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

    /// Claims a live event at `anchor`, paying its cash and reputation once its
    /// linked gang cohorts are wiped.
    pub fn claim_event(&mut self, anchor: usize) -> Option<StreetEventReward> {
        let index = self
            .events
            .iter()
            .position(|event| event.is_active() && event.anchor == anchor)?;
        if self.event_guards_alive(anchor) > 0 {
            return None;
        }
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
    ///
    /// W1: the lock shot reports the robbery alarm itself instead of relying on
    /// ordinary gunfire, so the quieter discharge rule cannot make it inert.
    /// The escalation event is queued for the next public rules call (the host
    /// reports the shot immediately after this in both loud-lock call sites).
    pub fn breach_prop(&mut self, id: u32) -> Option<RobberyOutcome> {
        let cash = self.rob_prop(id)?;
        self.raise_alarm(AlarmKind::Loud);
        let change = self.wanted.report_crime(HeatCrime::RobberyAlarm);
        if let Some(event) = self.heat_event(change) {
            self.pending_events.push(event);
        }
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
        self.register_cohort_entry(faction, anchor, size, 0, None, false)
    }

    /// Registers a Phase 4a patrol spec (anchor, size, lieutenants, contract).
    pub fn register_cohort_spec(&mut self, spec: &CohortSpec) -> u32 {
        self.register_cohort_entry(
            spec.faction,
            spec.anchor,
            spec.size,
            spec.lieutenants,
            spec.mission,
            false,
        )
    }

    /// Registers a street-event cohort (turret war side or VIP guard detail).
    pub fn register_event_cohort(&mut self, faction: GangFaction, anchor: usize, size: u8) -> u32 {
        self.register_cohort_entry(faction, anchor, size, 0, None, true)
    }

    fn register_cohort_entry(
        &mut self,
        faction: GangFaction,
        anchor: usize,
        size: u8,
        lieutenants: u8,
        mission: Option<MissionId>,
        aggro: bool,
    ) -> u32 {
        let id = self.next_cohort_id;
        self.next_cohort_id = self.next_cohort_id.saturating_add(1);
        let size = size.max(1);
        self.cohorts.push(GangCohort {
            id,
            faction,
            anchor,
            size,
            alive: size,
            lieutenants: lieutenants.min(size),
            mission,
            aggro,
        });
        id
    }

    pub fn cohort(&self, id: u32) -> Option<&GangCohort> {
        self.cohorts.iter().find(|cohort| cohort.id == id)
    }

    /// Drops a cohort from the registry. The host retires an active patrol when
    /// the nearby-body cap forces a nearer venue to take its place; its bodies
    /// leave in the host's next despawn pass.
    pub fn retire_cohort(&mut self, id: u32) -> bool {
        let before = self.cohorts.len();
        self.cohorts.retain(|cohort| cohort.id != id);
        self.cohorts.len() != before
    }

    pub fn active_cohorts(&self) -> usize {
        self.cohorts
            .iter()
            .filter(|cohort| !cohort.is_wiped())
            .count()
    }

    /// Reports bots downed by the player without mission progress. Wiped
    /// cohorts leave the registry on the next [`Self::tick`].
    pub fn apply_cohort_casualties(&mut self, id: u32, casualties: u8) -> bool {
        let Some(cohort) = self.cohorts.iter_mut().find(|cohort| cohort.id == id) else {
            return false;
        };
        cohort.alive = cohort.alive.saturating_sub(casualties);
        cohort.is_wiped()
    }

    /// Player-kill hook: counts the casualties, advances the linked contract
    /// objective and marks the cohort aggro. Wipe payout happens in [`Self::tick`].
    pub fn on_cohort_kills(&mut self, id: u32, casualties: u8, lieutenants: u8) -> Vec<GtaEvent> {
        let Some(cohort) = self.cohorts.iter_mut().find(|cohort| cohort.id == id) else {
            return Vec::new();
        };
        if casualties == 0 || cohort.is_wiped() {
            return Vec::new();
        }
        let progress = cohort.kill_progress(false) * casualties as f32
            + cohort.kill_progress(true) * lieutenants.min(casualties) as f32;
        cohort.alive = cohort.alive.saturating_sub(casualties);
        cohort.aggro = true;
        let mission = cohort.mission;
        if mission.is_none() {
            return Vec::new();
        }
        let active = self
            .active_mission()
            .is_some_and(|active| Some(active.id) == mission);
        if active {
            self.advance_mission(progress)
        } else {
            Vec::new()
        }
    }

    /// Live guards attached to a street event at `anchor`.
    pub fn event_guards_alive(&self, anchor: usize) -> u32 {
        let Some(event) = self
            .events
            .iter()
            .find(|event| event.is_active() && event.anchor == anchor)
        else {
            return 0;
        };
        event
            .cohorts
            .iter()
            .filter_map(|id| self.cohorts.iter().find(|cohort| cohort.id == *id))
            .map(|cohort| u32::from(cohort.alive))
            .sum()
    }

    // -- Phase 4b armoured cash transport ---------------------------------

    /// Plans the lane-graph route with A* and spawns the van at its start.
    pub fn spawn_transport(&mut self) -> bool {
        use crate::map_hk_cyberpunk::v022_gta_anchors::cash_route_waypoints;
        let stops: Vec<(&'static str, Vec3)> = cash_route_waypoints()
            .iter()
            .map(|waypoint| (waypoint.anchor.id, waypoint.anchor.pos))
            .collect();
        let graph = LaneGraph::from_source(&AuthoredRoadSource);
        let Some(start) = stops.first().map(|(_, pos)| *pos) else {
            return false;
        };
        let Some(route) = plan_lane_route(&graph, start, &stops) else {
            return false;
        };
        self.spawn_transport_on_route(route)
    }

    /// Spawns the van on a pre-planned route. The host uses this after
    /// validating a freshly built graph.
    pub fn spawn_transport_on_route(&mut self, route: LaneRoute) -> bool {
        let Some(start) = route.points.first().copied() else {
            return false;
        };
        let next = route.points.get(1).copied().unwrap_or(start);
        let yaw = (next[0] - start[0]).atan2(next[2] - start[2]);
        // The authored route starts on the first cash beat, so that stop is
        // already served when the van spawns.
        let (cursor, next_stop, beat) = if route.stops.first() == Some(&0) {
            (1, 1, 1)
        } else {
            (0, 0, 0)
        };
        self.transport = Some(ArmoredTransport {
            pos: start,
            yaw,
            beat,
            wait_secs: 3.0,
            doors_hp: GTA_TRANSPORT_DOOR_HP,
            phase: TransportPhase::EnRoute,
            loot: Vec::new(),
            escorts: Vec::new(),
            waves: 0,
            stars_added: 0,
            secured_cash: 0,
            secured_intel: 0,
            since_ambush: 0.0,
            demo_hold: false,
            ambush_armed: false,
            route,
            cursor,
            next_stop,
            speed: 0.0,
        });
        let _ = beat;
        self.next_loot_id = 1;
        true
    }

    pub fn transport(&self) -> Option<&ArmoredTransport> {
        self.transport.as_ref()
    }

    pub fn transport_mut(&mut self) -> Option<&mut ArmoredTransport> {
        self.transport.as_mut()
    }

    /// Live escorts still tracked by both the transport and the cohort registry.
    pub fn transport_escorts_alive(&self) -> u32 {
        self.transport.as_ref().map_or(0, |transport| {
            transport
                .escorts
                .iter()
                .filter_map(|id| self.cohort(*id))
                .map(|cohort| u32::from(cohort.alive))
                .sum()
        })
    }

    pub fn transport_view(&self) -> Option<TransportView> {
        self.transport.as_ref().map(|transport| TransportView {
            pos: transport.pos,
            yaw: transport.yaw,
            beat: transport.beat,
            beat_count: crate::map_hk_cyberpunk::v022_gta_anchors::cash_route_waypoints().len(),
            phase: transport.phase,
            doors_hp: transport.doors_hp,
            doors_max: GTA_TRANSPORT_DOOR_HP,
            loot_remaining: transport.loot_remaining(),
            escorts_alive: self.transport_escorts_alive(),
            stars_added: transport.stars_added,
        })
    }

    /// Trips the ambush: +2 stars, wave one of escorts, van halted.
    pub fn ambush_transport(&mut self) -> Vec<GtaEvent> {
        let Some(transport) = self.transport.as_ref() else {
            return Vec::new();
        };
        if transport.phase != TransportPhase::EnRoute {
            return Vec::new();
        }
        let change = self.wanted.escalate_stars(GTA_TRANSPORT_AMBUSH_STARS);
        let mut events = Vec::new();
        if change.escalated() {
            events.push(GtaEvent::HeatEscalated {
                tier: self.wanted.tier(),
                stars: change.stars_after,
            });
        }
        let escort =
            self.register_event_cohort(GangFaction::KowloonChrome, 0, GTA_TRANSPORT_ESCORT_SIZE);
        let stars_added = change.stars_after.saturating_sub(change.stars_before);
        if let Some(transport) = self.transport.as_mut() {
            transport.phase = TransportPhase::Ambushed;
            transport.since_ambush = 0.0;
            transport.waves = 1;
            transport.stars_added = stars_added;
            transport.escorts.push(escort);
        }
        events.push(GtaEvent::TransportAmbushed {
            stars: stars_added,
            escorts: u32::from(GTA_TRANSPORT_ESCORT_SIZE),
        });
        events
    }

    /// Applies bullet damage to the rear doors. Any hit also trips the ambush;
    /// crossing zero spills the cargo and calls wave two.
    pub fn damage_transport_doors(&mut self, amount: f32) -> Vec<GtaEvent> {
        if amount <= 0.0 {
            return Vec::new();
        }
        let Some(transport) = self.transport.as_ref() else {
            return Vec::new();
        };
        if matches!(
            transport.phase,
            TransportPhase::HaulSecured | TransportPhase::Escaped
        ) {
            return Vec::new();
        }
        let mut events = Vec::new();
        if transport.phase == TransportPhase::EnRoute {
            events.extend(self.ambush_transport());
        }
        let Some(transport) = self.transport.as_mut() else {
            return events;
        };
        transport.doors_hp = (transport.doors_hp - amount).max(0.0);
        if transport.doors_hp <= 0.0 && transport.phase == TransportPhase::Ambushed {
            events.extend(self.open_transport_doors());
        }
        events
    }

    /// Forces the doors open: spills cash bundles + intel crates behind the van
    /// and spawns the Black-Lotus second wave.
    pub fn open_transport_doors(&mut self) -> Vec<GtaEvent> {
        let Some(transport) = self.transport.as_ref() else {
            return Vec::new();
        };
        if matches!(
            transport.phase,
            TransportPhase::DoorsOpen | TransportPhase::HaulSecured | TransportPhase::Escaped
        ) {
            return Vec::new();
        }
        let pos = Vec3::from(transport.pos);
        let yaw = transport.yaw;
        let forward = Vec3::new(yaw.sin(), 0.0, yaw.cos());
        let right = Vec3::new(forward.z, 0.0, -forward.x);
        let rear = pos - forward * 3.0;
        let ground = |p: Vec3| [p.x, rear.y.max(0.1) + 0.14, p.z];
        let mut loot = Vec::new();
        let bundle_count = GTA_TRANSPORT_CASH_BUNDLES;
        for index in 0..bundle_count {
            let spread = (index as f32 - (bundle_count as f32 - 1.0) * 0.5) * 0.95;
            let depth = if index % 2 == 0 { -0.7 } else { 0.5 };
            let p = rear + right * spread + forward * depth;
            loot.push(TransportLoot {
                id: self.next_loot_id,
                kind: TransportLootKind::CashBundle,
                pos: ground(p),
                taken: false,
            });
            self.next_loot_id = self.next_loot_id.saturating_add(1);
        }
        for index in 0..GTA_TRANSPORT_INTEL_CRATES {
            let p = rear - forward * 1.7 + right * (index as f32 * 1.15 - 0.55);
            loot.push(TransportLoot {
                id: self.next_loot_id,
                kind: TransportLootKind::IntelCrate,
                pos: ground(p),
                taken: false,
            });
            self.next_loot_id = self.next_loot_id.saturating_add(1);
        }
        let loot_count = loot.len() as u32;
        let escort =
            self.register_event_cohort(GangFaction::BlackLotus, 0, GTA_TRANSPORT_ESCORT_SIZE);
        if let Some(transport) = self.transport.as_mut() {
            transport.doors_hp = 0.0;
            transport.phase = TransportPhase::DoorsOpen;
            transport.loot = loot;
            transport.waves = 2;
            transport.escorts.push(escort);
        }
        vec![GtaEvent::TransportDoorsOpened { loot: loot_count }]
    }

    /// Picks up the nearest spilled bundle/crate. Cash goes to the wallet, intel
    /// to the safehouse stash; clearing every piece marks the haul secured.
    pub fn pickup_transport_loot(&mut self, player_pos: [f32; 3]) -> Option<TransportPickup> {
        let player = Vec3::from(player_pos);
        let (index, id, kind) = {
            let transport = self.transport.as_ref()?;
            if !matches!(
                transport.phase,
                TransportPhase::DoorsOpen | TransportPhase::Escaped | TransportPhase::HaulSecured
            ) {
                return None;
            }
            let mut best: Option<(usize, f32)> = None;
            for (index, loot) in transport.loot.iter().enumerate() {
                if loot.taken {
                    continue;
                }
                let dist = player.distance(Vec3::from(loot.pos));
                if dist <= GTA_TRANSPORT_LOOT_RADIUS && best.is_none_or(|(_, bd)| dist < bd) {
                    best = Some((index, dist));
                }
            }
            let (index, _) = best?;
            let loot = &transport.loot[index];
            (index, loot.id, loot.kind)
        };
        let (cash, stash) = match kind {
            TransportLootKind::CashBundle => (GTA_TRANSPORT_BUNDLE_CASH, 0),
            TransportLootKind::IntelCrate => (0, GTA_TRANSPORT_INTEL_STASH),
        };
        self.cash += cash;
        self.stash.credits += stash;
        if kind == TransportLootKind::IntelCrate {
            self.stash
                .items
                .push(format!("ARMORED TRANSPORT INTEL #{id}"));
        }
        let transport = self.transport.as_mut()?;
        if let Some(loot) = transport.loot.get_mut(index) {
            loot.taken = true;
        }
        transport.secured_cash += cash;
        if kind == TransportLootKind::IntelCrate {
            transport.secured_intel += 1;
        }
        let haul_secured = transport.loot_remaining() == 0 && !transport.loot.is_empty();
        if haul_secured {
            transport.phase = TransportPhase::HaulSecured;
        }
        Some(TransportPickup {
            kind,
            cash,
            stash,
            haul_secured,
            secured_cash: transport.secured_cash,
            secured_intel: transport.secured_intel,
        })
    }

    /// Ends the chase: escorts leave the registry so the host can despawn them.
    fn escape_transport(&mut self) -> Vec<GtaEvent> {
        let escorts = {
            let Some(transport) = self.transport.as_mut() else {
                return Vec::new();
            };
            if transport.phase == TransportPhase::Escaped {
                return Vec::new();
            }
            transport.phase = TransportPhase::Escaped;
            std::mem::take(&mut transport.escorts)
        };
        self.cohorts.retain(|cohort| !escorts.contains(&cohort.id));
        vec![GtaEvent::TransportEscaped]
    }

    /// One fixed step of the van: waypoint follow, paused beats, proximity
    /// ambush, heat-clear escape and escort pruning.
    ///
    /// `player_move` is the world-space direction the player is steering with
    /// input this step (zero when idle). The proximity ambush only trips when
    /// the player deliberately walks at the van, so a van driving its own route
    /// past a player who is standing still — or being shoved around — never
    /// raises their wanted heat.
    pub fn tick_transport(
        &mut self,
        dt: f32,
        player_pos: [f32; 3],
        player_move: [f32; 3],
        obstacle: Option<f32>,
    ) -> Vec<GtaEvent> {
        let mut events = Vec::new();
        if dt <= 0.0 {
            return events;
        }
        // Cohorts the host removed (wiped) drop out of the escort roster.
        let live_cohorts: Vec<u32> = self.cohorts.iter().map(|cohort| cohort.id).collect();
        if let Some(transport) = self.transport.as_mut() {
            transport.escorts.retain(|id| live_cohorts.contains(id));
        }
        let Some(transport) = self.transport.as_ref() else {
            return events;
        };
        if transport.phase == TransportPhase::EnRoute && !transport.demo_hold {
            let player = Vec3::from(player_pos);
            let van = Vec3::from(transport.pos);
            let distance = player.distance(van);
            // The ambush is a player crime, so it only trips when the player
            // *deliberately* walks at the van. We gate on the movement the player
            // is actually driving with input (`player_move`), never on raw
            // position change: a player standing still jitters a few millimetres
            // per step and gets shoved by crowds and the van itself, and the van
            // driving its own route past them must hand out no wanted level.
            let move_dir = Vec3::from(player_move);
            let to_van = van - player;
            let approaching = move_dir.length_squared() > 1e-6
                && to_van.length_squared() > 1e-6
                && move_dir.normalize().dot(to_van.normalize()) > 0.25;
            let armed = distance > GTA_TRANSPORT_AMBUSH_RADIUS + 1.0 || transport.ambush_armed;
            if let Some(transport) = self.transport.as_mut() {
                transport.ambush_armed = armed;
            }
            if armed && distance <= GTA_TRANSPORT_AMBUSH_RADIUS && approaching {
                events.extend(self.ambush_transport());
            }
        }
        let stars = self.wanted.stars();
        let controller = PurePursuit {
            min_turn_radius: GTA_TRANSPORT_TURN_RADIUS,
            ..PurePursuit::default()
        };
        let mut reached_drop = false;
        let mut want_escape = false;
        if let Some(transport) = self.transport.as_mut() {
            match transport.phase {
                TransportPhase::EnRoute => {
                    if transport.wait_secs > 0.0 {
                        transport.wait_secs = (transport.wait_secs - dt).max(0.0);
                    } else {
                        let path: Vec<Vec3> = transport
                            .route
                            .points
                            .iter()
                            .map(|point| Vec3::from(*point))
                            .collect();
                        if path.len() < 2 || transport.cursor >= path.len() {
                            reached_drop = transport.next_stop >= transport.route.stops.len();
                        } else {
                            // Consume lane points already reached or passed.
                            // Stops dwell for the beat; plain lane points are
                            // skipped so the controller never turns back.
                            let pos = Vec3::from(transport.pos);
                            let forward = Vec3::new(transport.yaw.sin(), 0.0, transport.yaw.cos());
                            while transport.cursor < path.len() {
                                let target = path[transport.cursor];
                                let offset = target - pos;
                                let flat = Vec3::new(offset.x, 0.0, offset.z);
                                let is_stop = transport.next_stop < transport.route.stops.len()
                                    && transport.cursor
                                        == transport.route.stops[transport.next_stop];
                                let arrival = if is_stop { 4.5 } else { 2.2 };
                                let close = flat.length() <= arrival;
                                let passed = flat.dot(forward) < 0.0 && flat.length() > arrival;
                                if !(close || passed) {
                                    break;
                                }
                                if is_stop {
                                    transport.beat = transport.next_stop + 1;
                                    transport.next_stop += 1;
                                    transport.speed = 0.0;
                                    transport.wait_secs = GTA_TRANSPORT_BEAT_WAIT_SECS;
                                    transport.cursor += 1;
                                    break;
                                }
                                transport.cursor += 1;
                            }
                            if transport.cursor >= path.len() {
                                reached_drop = transport.next_stop >= transport.route.stops.len();
                            } else if transport.wait_secs <= 0.0 {
                                let pos = Vec3::from(transport.pos);
                                // Slow into the next cash beat so the van eases
                                // to the stop instead of overshooting it.
                                // Cruise at the authored ceiling or the van's
                                // believable speed, whichever is lower.
                                let mut limit =
                                    transport.route.speed_limit.min(GTA_TRANSPORT_SPEED);
                                if let Some(stop) = transport.route.stops.get(transport.next_stop) {
                                    if let Some(stop_pos) = path.get(*stop) {
                                        let distance = pos.distance(*stop_pos);
                                        limit = limit.min(2.0 + distance * 0.35);
                                    }
                                }
                                let command = controller.steer(
                                    pos,
                                    transport.yaw,
                                    &path,
                                    transport.cursor,
                                    limit,
                                    obstacle,
                                    transport.speed,
                                    dt,
                                );
                                transport.yaw = wrap_yaw(transport.yaw + command.yaw_rate * dt);
                                transport.speed = command.speed;
                                let forward =
                                    Vec3::new(transport.yaw.sin(), 0.0, transport.yaw.cos());
                                let moved = pos + forward * transport.speed * dt;
                                // Keep the chassis on the lane's road height.
                                transport.pos = [moved.x, path[transport.cursor].y, moved.z];
                            }
                        }
                    }
                }
                TransportPhase::Ambushed | TransportPhase::DoorsOpen => {
                    transport.since_ambush += dt;
                    if stars == 0 && transport.since_ambush > 1.0 {
                        want_escape = true;
                    }
                }
                _ => {}
            }
        }
        if reached_drop || want_escape {
            events.extend(self.escape_transport());
        }
        events
    }

    // -- loop --------------------------------------------------------------

    /// Advances the wanted meter, the street-event clock and event lifetimes.
    /// The host feeds the player's current [`EscapeZone`] and applies the
    /// returned events (audio, HUD, bot spawns).
    pub fn tick(&mut self, dt: f32, zone: EscapeZone) -> Vec<GtaEvent> {
        let mut events = self.drain_pending();
        if dt <= 0.0 {
            return events;
        }
        self.last_zone = zone;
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
        let mut expired_cohorts = Vec::new();
        for event in &mut self.events {
            if !event.is_active() {
                continue;
            }
            event.time_left = (event.time_left - dt).max(0.0);
            if event.time_left <= 0.0 {
                event.state = StreetEventState::Expired;
                events.push(GtaEvent::StreetEventExpired { kind: event.kind });
                expired_cohorts.extend(event.cohorts.iter().copied());
            }
        }
        self.events.retain(StreetEvent::is_active);
        // Expired events take their guards with them instead of leaving a
        // standing gang patrol behind.
        self.cohorts
            .retain(|cohort| !expired_cohorts.contains(&cohort.id));
        self.schedule.next_in -= dt;
        while self.schedule.next_in <= 0.0 {
            self.schedule.next_in += GTA_STREET_EVENT_INTERVAL_SECS;
            let live = self.events.iter().filter(|event| event.is_active()).count();
            if live >= GTA_MAX_ACTIVE_EVENTS {
                continue;
            }
            let kind = self.schedule.kind_for(self.schedule.spawned);
            let anchor = crate::map_hk_cyberpunk::v022_gta_anchors::event_area_index(match kind {
                StreetEventKind::TurfWar => {
                    crate::map_hk_cyberpunk::v022_gta_anchors::EventKind::TurfWar
                }
                StreetEventKind::VipCashDrop => {
                    crate::map_hk_cyberpunk::v022_gta_anchors::EventKind::VipCashDrop
                }
            })
            .unwrap_or(0);
            self.schedule.spawned = self.schedule.spawned.saturating_add(1);
            // Phase 4a: the event owns its gang cohorts, so claiming is gated
            // on wiping them (turf war: both sides, VIP drop: the guards).
            let mut cohorts = Vec::new();
            match kind {
                StreetEventKind::TurfWar => {
                    cohorts.push(self.register_event_cohort(
                        GangFaction::NeonDragons,
                        anchor,
                        GTA_EVENT_COHORT_SIZE,
                    ));
                    cohorts.push(self.register_event_cohort(
                        GangFaction::KowloonChrome,
                        anchor,
                        GTA_EVENT_COHORT_SIZE,
                    ));
                }
                StreetEventKind::VipCashDrop => {
                    cohorts.push(self.register_event_cohort(
                        GangFaction::BlackLotus,
                        anchor,
                        GTA_EVENT_COHORT_SIZE,
                    ));
                }
            }
            self.events.push(StreetEvent {
                kind,
                state: StreetEventState::Active,
                anchor,
                time_left: GTA_STREET_EVENT_DURATION_SECS,
                reward: kind.reward(),
                cohorts,
            });
            events.push(GtaEvent::StreetEventStarted { kind, anchor });
        }
        let wiped: Vec<(u32, GangFaction, Option<MissionId>)> = self
            .cohorts
            .iter()
            .filter(|cohort| cohort.is_wiped())
            .map(|cohort| (cohort.id, cohort.faction, cohort.mission))
            .collect();
        for (id, faction, mission) in wiped {
            events.push(GtaEvent::CohortWiped { id, faction });
            // A wiped contract cohort pays the current mission stage.
            let pays_stage = mission.is_some_and(|mission| {
                self.active_mission()
                    .is_some_and(|active| active.id == mission)
            });
            if pays_stage {
                events.extend(self.advance_mission(1.0));
            }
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
            transport: self.transport_view(),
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
            appearance: None,
            // A save written by this build is already post-migration.
            wearables_migrated: true,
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
                    cohorts: Vec::new(),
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
mod tests;
