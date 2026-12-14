//! v0.2.1 raid loop: a 25-minute, 1-4 player local extraction contract.
//!
//! The module is UI-free and deterministic (seeded loot) so the same rules can
//! later be hosted by the SFU. The persistent stash is intentionally behind
//! [`StashStore`]: the multiplayer maintainer can swap the in-memory store for a
//! server-backed one without touching the raid rules.
#![allow(dead_code)]

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::weapons::WeaponModKind;

pub const RAID_DURATION_SECS: f32 = 25.0 * 60.0;
pub const RAID_MAX_SQUAD: usize = 4;
pub const RAID_EXTRACT_SECS: f32 = 5.0;
pub const RAID_EXTRACT_WINDOW_SECS: f32 = 180.0;
pub const RAID_EXTRACT_OPEN_SECS: f32 = 120.0;
pub const RAID_TEAMMATE_SPEED: f32 = 3.8;
pub const RAID_RECOVERY_SECS: f32 = 6.0;
pub const RAID_SURVIVAL_BONUS: i32 = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LootItem {
    Tech,
    Intel,
    DogTags,
    WeaponMod(WeaponModKind),
}

impl LootItem {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Tech => "TECH",
            Self::Intel => "INTEL",
            Self::DogTags => "DOG TAGS",
            Self::WeaponMod(WeaponModKind::Suppressor) => "SUPPRESSOR",
            Self::WeaponMod(WeaponModKind::ExtendedMag) => "EXTENDED MAG",
            Self::WeaponMod(WeaponModKind::ApRounds) => "AP ROUNDS",
        }
    }

    pub const fn value(self) -> i32 {
        match self {
            Self::Tech => 1200,
            Self::Intel => 1800,
            Self::DogTags => 700,
            Self::WeaponMod(_) => 900,
        }
    }

    pub const fn is_weapon_mod(self) -> bool {
        matches!(self, Self::WeaponMod(_))
    }

    pub const fn mod_kind(self) -> Option<WeaponModKind> {
        match self {
            Self::WeaponMod(k) => Some(k),
            _ => None,
        }
    }
}

pub const ALL_LOOT: [LootItem; 6] = [
    LootItem::Tech,
    LootItem::Intel,
    LootItem::DogTags,
    LootItem::WeaponMod(WeaponModKind::Suppressor),
    LootItem::WeaponMod(WeaponModKind::ExtendedMag),
    LootItem::WeaponMod(WeaponModKind::ApRounds),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerKind {
    TechCrate,
    IntelBox,
    FieldCache,
}

impl ContainerKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::TechCrate => "TECH CRATE",
            Self::IntelBox => "INTEL BOX",
            Self::FieldCache => "FIELD CACHE",
        }
    }

    /// Number of loot rolls for this container type.
    pub const fn rolls(self) -> usize {
        match self {
            Self::TechCrate => 2,
            Self::IntelBox => 3,
            Self::FieldCache => 1,
        }
    }
}

fn lcg(state: &mut u64) -> u32 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    (*state >> 33) as u32
}

fn roll_loot(state: &mut u64, kind: ContainerKind) -> LootItem {
    let roll = lcg(state) % 100;
    let mod_pick = match lcg(state) % 3 {
        0 => WeaponModKind::Suppressor,
        1 => WeaponModKind::ExtendedMag,
        _ => WeaponModKind::ApRounds,
    };
    match kind {
        ContainerKind::TechCrate => match roll {
            0..=54 => LootItem::Tech,
            55..=89 => LootItem::WeaponMod(mod_pick),
            _ => LootItem::Intel,
        },
        ContainerKind::IntelBox => match roll {
            0..=59 => LootItem::Intel,
            60..=84 => LootItem::DogTags,
            _ => LootItem::WeaponMod(mod_pick),
        },
        ContainerKind::FieldCache => match roll {
            0..=49 => LootItem::DogTags,
            50..=79 => LootItem::Tech,
            _ => LootItem::Intel,
        },
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LootContainer {
    pub id: usize,
    pub kind: ContainerKind,
    /// Index into the host map's container anchor list (waypoints).
    pub anchor: usize,
    pub searched: bool,
    pub loot: Vec<LootItem>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RaidPhase {
    Infil,
    Extracted,
    Lost,
}

impl RaidPhase {
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Extracted | Self::Lost)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RaidFailure {
    TimeExpired,
    PlayerKilled,
    SquadWiped,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RaidSquadMember {
    pub name: &'static str,
    pub alive: bool,
    pub hp: f32,
    pub pos: Vec3,
    /// Loot value this teammate is personally carrying (recovered on revive).
    pub gear_value: i32,
}

impl RaidSquadMember {
    fn new(name: &'static str, pos: Vec3) -> Self {
        Self {
            name,
            alive: true,
            hp: 100.0,
            pos,
            gear_value: 0,
        }
    }
}

/// Rotating extraction points with a countdown, an open window and the signal
/// smoke flag the host uses to spawn the smoke column + hiss.
#[derive(Clone, Debug, PartialEq)]
pub struct RaidExtraction {
    pub active: usize,
    pub point_count: usize,
    pub time_left: f32,
    pub progress: f32,
    pub cycles: u32,
}

impl RaidExtraction {
    fn new(point_count: usize) -> Self {
        Self {
            active: 0,
            point_count: point_count.max(1),
            time_left: RAID_EXTRACT_WINDOW_SECS,
            progress: 0.0,
            cycles: 0,
        }
    }

    pub fn is_open(&self) -> bool {
        self.time_left <= RAID_EXTRACT_OPEN_SECS
    }

    /// Seconds until the current point opens (0 while open).
    pub fn opens_in(&self) -> f32 {
        if self.is_open() {
            0.0
        } else {
            (self.time_left - RAID_EXTRACT_OPEN_SECS).max(0.0)
        }
    }

    /// Signal smoke burns while the point is open.
    pub fn signal_smoke(&self) -> bool {
        self.is_open()
    }

    pub fn tick(&mut self, dt: f32) {
        self.time_left -= dt;
        while self.time_left <= 0.0 {
            self.time_left += RAID_EXTRACT_WINDOW_SECS;
            self.active = (self.active + 1) % self.point_count.max(1);
            self.cycles = self.cycles.saturating_add(1);
            self.progress = 0.0;
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RaidProfile {
    pub credits: i32,
    pub stash: Vec<LootItem>,
    pub raids: u32,
    pub extracts: u32,
    pub deaths: u32,
}

impl RaidProfile {
    pub fn stash_value(&self) -> i32 {
        self.stash.iter().map(|i| i.value()).sum()
    }
}

/// Persistence seam left for the multiplayer maintainer. The local build uses
/// [`MemoryStash`]; a server-backed implementation can serialize [`RaidProfile`]
/// to the SFU without changing raid rules.
pub trait StashStore {
    fn load(&self) -> RaidProfile;
    fn save(&mut self, profile: &RaidProfile) -> Result<(), String>;
}

#[derive(Clone, Debug, Default)]
pub struct MemoryStash {
    profile: RaidProfile,
}

impl StashStore for MemoryStash {
    fn load(&self) -> RaidProfile {
        self.profile.clone()
    }

    fn save(&mut self, profile: &RaidProfile) -> Result<(), String> {
        self.profile = profile.clone();
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RaidReward {
    pub survived: bool,
    pub credits: i32,
    pub items: Vec<LootItem>,
    pub gear_kept: bool,
    pub recovered: bool,
    /// Value of bought loadout permanently lost on death.
    pub lost_gear_value: i32,
}

impl RaidReward {
    pub fn value(&self) -> i32 {
        self.items.iter().map(|i| i.value()).sum::<i32>() + self.credits
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RaidState {
    pub phase: RaidPhase,
    pub time_left: f32,
    pub squad: Vec<RaidSquadMember>,
    pub containers: Vec<LootContainer>,
    pub carried: Vec<LootItem>,
    pub extraction: RaidExtraction,
    pub kills: u32,
    pub death_pos: Option<Vec3>,
    pub recovery_timer: f32,
    pub recovered: bool,
    pub failure: Option<RaidFailure>,
    pub reward: Option<RaidReward>,
    pub gear_value: i32,
    seed: u64,
}

impl RaidState {
    /// `squad_size` includes the player and is clamped to 1..=4. `anchors` is
    /// how many map anchors are available for containers/extraction points.
    pub fn new(squad_size: usize, seed: u64, anchors: usize) -> Self {
        let squad_size = squad_size.clamp(1, RAID_MAX_SQUAD);
        let mut rng = seed | 1;
        let mut containers = Vec::new();
        let count = anchors.max(1).min(14);
        for i in 0..count {
            let kind = match i % 3 {
                0 => ContainerKind::TechCrate,
                1 => ContainerKind::IntelBox,
                _ => ContainerKind::FieldCache,
            };
            let mut loot = Vec::new();
            for _ in 0..kind.rolls() {
                loot.push(roll_loot(&mut rng, kind));
            }
            containers.push(LootContainer {
                id: i,
                kind,
                anchor: i,
                searched: false,
                loot,
            });
        }
        let teammates = ["MOTH", "SPARROW", "KESTREL"];
        let squad = teammates
            .iter()
            .take(squad_size.saturating_sub(1))
            .enumerate()
            .map(|(i, name)| {
                RaidSquadMember::new(
                    name,
                    Vec3::new(i as f32 * 1.2 - 0.6, 0.1, 1.4 + i as f32 * 0.8),
                )
            })
            .collect();
        Self {
            phase: RaidPhase::Infil,
            time_left: RAID_DURATION_SECS,
            squad,
            containers,
            carried: Vec::new(),
            extraction: RaidExtraction::new(3),
            kills: 0,
            death_pos: None,
            recovery_timer: 0.0,
            recovered: false,
            failure: None,
            reward: None,
            gear_value: 0,
            seed,
        }
    }

    pub fn squad_size(&self) -> usize {
        self.squad.len() + 1
    }

    pub fn alive_teammates(&self) -> usize {
        self.squad.iter().filter(|m| m.alive).count()
    }

    pub fn carried_value(&self) -> i32 {
        self.carried.iter().map(|i| i.value()).sum()
    }

    pub fn carried_mods(&self) -> Vec<WeaponModKind> {
        self.carried.iter().filter_map(|i| i.mod_kind()).collect()
    }

    /// Teleports teammates into a loose formation around the player spawn.
    pub fn place_squad(&mut self, player_pos: Vec3) {
        for (i, m) in self.squad.iter_mut().enumerate() {
            let angle = (i as f32 + 1.0) * 1.7;
            m.pos = player_pos + Vec3::new(angle.cos() * 2.2, 0.0, angle.sin() * 2.2);
        }
    }

    /// Searches the Nth container. Returns the loot found, or an empty list if
    /// it was already emptied.
    pub fn search_container(&mut self, id: usize) -> Vec<LootItem> {
        let Some(container) = self.containers.get_mut(id) else {
            return Vec::new();
        };
        if container.searched {
            return Vec::new();
        }
        container.searched = true;
        let loot = std::mem::take(&mut container.loot);
        self.carried.extend(loot.iter().copied());
        loot
    }

    pub fn nearest_unsearched(&self, player_pos: Vec3, anchors: &[Vec3]) -> Option<usize> {
        self.containers
            .iter()
            .filter(|c| !c.searched)
            .filter_map(|c| {
                let p = anchors.get(c.anchor)?;
                Some((c.id, p.distance_squared(player_pos)))
            })
            .filter(|(_, d2)| *d2 <= 3.0 * 3.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
    }

    pub fn container_prompt(&self, id: usize) -> String {
        match self.containers.get(id) {
            Some(c) if !c.searched => format!("[E] SEARCH {}", c.kind.label()),
            Some(_) => "EMPTY".to_string(),
            None => String::new(),
        }
    }

    pub fn damage_teammate(&mut self, index: usize, dmg: f32) {
        if let Some(m) = self.squad.get_mut(index) {
            if !m.alive {
                return;
            }
            m.hp = (m.hp - dmg).max(0.0);
            if m.hp <= 0.0 {
                m.alive = false;
            }
        }
        if self.alive_teammates() == 0 {
            self.fail(RaidFailure::SquadWiped);
        }
    }

    /// Player death: gear drops on the floor and the nearest living teammate
    /// starts a recovery timer. A recovered drop is still returned to stash.
    pub fn on_player_death(&mut self, player_pos: Vec3) {
        if self.phase != RaidPhase::Infil {
            return;
        }
        self.death_pos = Some(player_pos);
        self.phase = RaidPhase::Lost;
        self.failure = Some(RaidFailure::PlayerKilled);
        if self.alive_teammates() > 0 {
            self.recovery_timer = RAID_RECOVERY_SECS;
        }
    }

    pub fn on_player_killed(&mut self, player_pos: Vec3) {
        self.on_player_death(player_pos);
    }

    fn fail(&mut self, reason: RaidFailure) {
        if self.phase == RaidPhase::Infil {
            self.phase = RaidPhase::Lost;
            self.failure = Some(reason);
        }
    }

    /// Stand-in for local squad AI: teammates trail the player in formation.
    pub fn follow_player(&mut self, player_pos: Vec3, dt: f32) {
        for (i, m) in self.squad.iter_mut().enumerate() {
            if !m.alive {
                continue;
            }
            let angle = (i as f32 + 1.0) * 1.7;
            let target = player_pos + Vec3::new(angle.cos() * 2.0, 0.0, angle.sin() * 2.0);
            let to = target - m.pos;
            let dist = to.length();
            if dist > 0.5 {
                let step = (RAID_TEAMMATE_SPEED * dt).min(dist);
                m.pos += to.normalize_or_zero() * step;
            }
        }
    }

    /// Advances the raid clock, extraction rotation, teammate recovery and the
    /// extraction hold. Returns true on the frame the squad extracts.
    pub fn tick(&mut self, dt: f32, player_pos: Vec3, player_in_zone: bool) -> bool {
        if self.phase == RaidPhase::Extracted || dt <= 0.0 {
            return false;
        }
        // A dead operator's raid is over, but living teammates can still walk
        // to the drop and recover carried loot during the timer.
        if self.phase == RaidPhase::Lost {
            if self.recovery_timer > 0.0 {
                self.recovery_timer = (self.recovery_timer - dt).max(0.0);
                if self.recovery_timer <= 0.0 && self.alive_teammates() > 0 {
                    self.recovered = true;
                }
            }
            return false;
        }
        self.time_left = (self.time_left - dt).max(0.0);
        self.follow_player(player_pos, dt);
        self.extraction.tick(dt);
        if player_in_zone && self.extraction.is_open() {
            self.extraction.progress = (self.extraction.progress + dt / RAID_EXTRACT_SECS).min(1.0);
            if self.extraction.progress >= 1.0 {
                self.phase = RaidPhase::Extracted;
                return true;
            }
        } else {
            self.extraction.progress = (self.extraction.progress - dt * 2.0).max(0.0);
        }
        if self.time_left <= 0.0 {
            self.fail(RaidFailure::TimeExpired);
        }
        false
    }

    /// Converts the outcome into credits + stash items. Extracted raids keep
    /// their gear; deaths lose bought gear unless a teammate recovered the drop.
    pub fn settle(&self, profile: &mut RaidProfile) -> RaidReward {
        if let Some(r) = &self.reward {
            return r.clone();
        }
        let mut reward = match self.phase {
            RaidPhase::Extracted => RaidReward {
                survived: true,
                credits: self.carried_value() + RAID_SURVIVAL_BONUS,
                items: self.carried.clone(),
                gear_kept: true,
                recovered: false,
                lost_gear_value: 0,
            },
            RaidPhase::Lost => RaidReward {
                survived: false,
                credits: if self.recovered {
                    self.carried_value()
                } else {
                    0
                },
                items: if self.recovered {
                    self.carried.clone()
                } else {
                    Vec::new()
                },
                gear_kept: false,
                recovered: self.recovered,
                lost_gear_value: self.gear_value,
            },
            RaidPhase::Infil => RaidReward {
                survived: false,
                credits: 0,
                items: Vec::new(),
                gear_kept: true,
                recovered: false,
                lost_gear_value: 0,
            },
        };
        if !reward.survived && reward.recovered {
            // Recovered drops are returned even though the operator died.
            reward.credits = self.carried_value();
        }
        profile.credits += reward.credits;
        profile.stash.extend(reward.items.iter().copied());
        profile.raids = profile.raids.saturating_add(1);
        if reward.survived {
            profile.extracts = profile.extracts.saturating_add(1);
        } else {
            profile.deaths = profile.deaths.saturating_add(1);
        }
        reward
    }

    pub fn status_line(&self) -> String {
        let secs = self.time_left.max(0.0) as u32;
        match self.phase {
            RaidPhase::Infil => {
                let ex = &self.extraction;
                if ex.is_open() {
                    format!(
                        "RAID {:02}:{:02}  EXTRACT {} OPEN",
                        secs / 60,
                        secs % 60,
                        ex.active + 1
                    )
                } else {
                    format!(
                        "RAID {:02}:{:02}  EXTRACT {} IN {:.0}s",
                        secs / 60,
                        secs % 60,
                        ex.active + 1,
                        ex.opens_in()
                    )
                }
            }
            RaidPhase::Extracted => format!(
                "EXTRACTED  ${}  {} ITEMS",
                self.carried_value() + RAID_SURVIVAL_BONUS,
                self.carried.len()
            ),
            RaidPhase::Lost => match (self.failure, self.recovered) {
                (_, true) => "KIA - TEAMMATE RECOVERED YOUR DROP".to_string(),
                (Some(RaidFailure::TimeExpired), _) => "RAID FAILED - CLOCK EXPIRED".to_string(),
                (Some(RaidFailure::SquadWiped), _) => "RAID FAILED - SQUAD WIPED".to_string(),
                _ => "RAID FAILED - OPERATOR KILLED".to_string(),
            },
        }
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// Wire snapshot published through the `raid_state` channel.
    ///
    /// The gameplay rules stay the single source of truth: the wire only carries
    /// the shared clock, the phase label and the rotating extraction window so
    /// late joiners line up with the host.
    pub fn net_state(&self) -> engine_core::RaidNetState {
        use engine_core::ExtractionState;
        use engine_core::net_protocol::{canonical_extractions, raid_phase};

        let mut extractions = canonical_extractions();
        let open = self.phase == RaidPhase::Infil && self.extraction.is_open();
        let active_idx = self.extraction.active % extractions.len().max(1);
        if let Some(point) = extractions.get_mut(active_idx) {
            point.set_state(if open {
                ExtractionState::Open
            } else {
                ExtractionState::Locked
            });
            point.countdown = if open {
                0.0
            } else {
                self.extraction.opens_in()
            };
            point.signal_smoke = open;
            point.smoke_color = if open {
                "green".to_string()
            } else {
                String::new()
            };
        }
        let phase = match self.phase {
            RaidPhase::Infil => raid_phase::LIVE,
            RaidPhase::Extracted => raid_phase::EXTRACTED,
            RaidPhase::Lost => raid_phase::FAILED,
        };
        engine_core::RaidNetState {
            time_left: self.time_left.max(0.0),
            phase: phase.to_string(),
            extractions,
            drops: Vec::new(),
        }
    }

    /// Fold an inbound `raid_state` snapshot into the local rules.
    ///
    /// Returns `true` when the local raid changed. The shared clock only snaps
    /// when it drifts more than a second, so local ticking is not fought by every
    /// 10 Hz frame, and terminal raids are never resurrected by a stale frame.
    pub fn apply_remote(&mut self, net: &engine_core::RaidNetState) -> bool {
        if self.phase != RaidPhase::Infil {
            return false;
        }
        let mut changed = false;
        let left = net.time_left.max(0.0);
        if (self.time_left - left).abs() > 1.0 {
            self.time_left = left;
            changed = true;
        }
        if let Some(idx) = net
            .extractions
            .iter()
            .position(|point| point.state_kind() == engine_core::ExtractionState::Open)
        {
            if idx < self.extraction.point_count && self.extraction.active != idx {
                self.extraction.active = idx;
                self.extraction.time_left = RAID_EXTRACT_WINDOW_SECS;
                changed = true;
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squad_size_is_clamped_and_player_included() {
        let raid = RaidState::new(9, 7, 6);
        assert_eq!(raid.squad_size(), RAID_MAX_SQUAD);
        assert_eq!(raid.squad.len(), RAID_MAX_SQUAD - 1);
        assert_eq!(RaidState::new(0, 7, 6).squad_size(), 1);
        assert!(RaidState::new(1, 7, 6).squad.is_empty());
    }

    #[test]
    fn loot_is_deterministic_per_seed_and_container_type() {
        let a = RaidState::new(2, 0xABCD, 6);
        let b = RaidState::new(2, 0xABCD, 6);
        assert_eq!(a.containers, b.containers);
        let c = RaidState::new(2, 0xABCE, 6);
        assert_ne!(a.containers, c.containers);
        assert!(a.containers.iter().all(|c| !c.loot.is_empty()));
        assert_eq!(a.containers[0].kind, ContainerKind::TechCrate);
        assert_eq!(a.containers[1].kind, ContainerKind::IntelBox);
    }

    #[test]
    fn searching_a_container_moves_loot_into_carried_once() {
        let mut raid = RaidState::new(1, 42, 3);
        let expected: i32 = raid.containers[0].loot.iter().map(|i| i.value()).sum();
        let found = raid.search_container(0);
        assert!(!found.is_empty());
        assert_eq!(raid.carried_value(), expected);
        assert!(raid.search_container(0).is_empty());
        assert_eq!(raid.carried_value(), expected);
    }

    #[test]
    fn extraction_rotates_and_opens_on_a_countdown() {
        let mut raid = RaidState::new(1, 1, 3);
        assert!(!raid.extraction.is_open());
        assert!(raid.extraction.opens_in() > 0.0);
        raid.extraction.tick(RAID_EXTRACT_OPEN_SECS + 1.0);
        assert!(raid.extraction.is_open());
        assert!(raid.extraction.signal_smoke());
        let first = raid.extraction.active;
        raid.extraction.tick(RAID_EXTRACT_OPEN_SECS + 1.0);
        assert_ne!(raid.extraction.active, first);
        assert_eq!(raid.extraction.cycles, 1);
    }

    #[test]
    fn extraction_requires_a_full_hold_and_completes() {
        let mut raid = RaidState::new(1, 1, 3);
        raid.extraction.time_left = RAID_EXTRACT_OPEN_SECS - 1.0;
        let pos = Vec3::ZERO;
        let mut done = false;
        for _ in 0..60 {
            done |= raid.tick(0.1, pos, true);
        }
        assert!(done);
        assert_eq!(raid.phase, RaidPhase::Extracted);
        let mut profile = RaidProfile::default();
        let reward = raid.settle(&mut profile);
        assert!(reward.survived);
        assert!(profile.credits >= RAID_SURVIVAL_BONUS);
    }

    #[test]
    fn leaving_the_zone_drains_progress() {
        let mut raid = RaidState::new(1, 1, 3);
        raid.extraction.time_left = RAID_EXTRACT_OPEN_SECS - 1.0;
        raid.tick(1.0, Vec3::ZERO, true);
        let progress = raid.extraction.progress;
        assert!(progress > 0.0);
        raid.tick(0.2, Vec3::ZERO, false);
        assert!(raid.extraction.progress < progress);
    }

    #[test]
    fn death_drop_is_recovered_by_a_living_teammate() {
        let mut raid = RaidState::new(2, 9, 3);
        raid.carried.push(LootItem::Intel);
        raid.on_player_death(Vec3::ZERO);
        assert_eq!(raid.phase, RaidPhase::Lost);
        assert!(raid.recovery_timer > 0.0);
        for _ in 0..((RAID_RECOVERY_SECS + 0.5) / 0.1) as usize {
            raid.tick(0.1, Vec3::ZERO, false);
        }
        assert!(raid.recovered);
        let mut profile = RaidProfile::default();
        let reward = raid.settle(&mut profile);
        assert!(!reward.survived);
        assert!(reward.recovered);
        assert_eq!(reward.items, vec![LootItem::Intel]);
        assert_eq!(profile.credits, LootItem::Intel.value());
    }

    #[test]
    fn solo_death_loses_loot_and_gear() {
        let mut raid = RaidState::new(1, 9, 3);
        raid.carried.push(LootItem::Tech);
        raid.gear_value = 4000;
        raid.on_player_death(Vec3::ZERO);
        assert_eq!(raid.phase, RaidPhase::Lost);
        let mut profile = RaidProfile::default();
        let reward = raid.settle(&mut profile);
        assert!(!reward.survived);
        assert!(!reward.gear_kept);
        assert_eq!(reward.lost_gear_value, 4000);
        assert_eq!(reward.credits, 0);
        assert!(profile.stash.is_empty());
        assert_eq!(profile.deaths, 1);
    }

    #[test]
    fn raid_clock_expires_into_failure() {
        let mut raid = RaidState::new(2, 3, 2);
        for _ in 0..((RAID_DURATION_SECS + 1.0) / 1.0) as usize {
            raid.tick(1.0, Vec3::ZERO, false);
        }
        assert_eq!(raid.phase, RaidPhase::Lost);
        assert_eq!(raid.failure, Some(RaidFailure::TimeExpired));
    }

    #[test]
    fn stash_store_round_trips_profile() {
        let mut store = MemoryStash::default();
        let profile = RaidProfile {
            credits: 1234,
            stash: vec![
                LootItem::DogTags,
                LootItem::WeaponMod(WeaponModKind::Suppressor),
            ],
            raids: 3,
            extracts: 2,
            deaths: 1,
        };
        store.save(&profile).unwrap();
        assert_eq!(store.load(), profile);
        assert_eq!(store.load().stash_value(), 1600);
    }

    #[test]
    fn extracted_loot_can_install_weapon_mods() {
        let mut raid = RaidState::new(1, 5, 1);
        raid.carried
            .push(LootItem::WeaponMod(WeaponModKind::ExtendedMag));
        assert_eq!(raid.carried_mods(), vec![WeaponModKind::ExtendedMag]);
        assert!(raid.carried[0].is_weapon_mod());
    }

    #[test]
    fn net_state_publishes_clock_phase_and_open_extraction() {
        let mut raid = RaidState::new(2, 9, 3);
        raid.time_left = 1234.5;
        // Drop inside the open window so the active point is published as open.
        raid.extraction.time_left = 30.0;
        let open = raid.net_state();
        assert_eq!(open.phase, engine_core::net_protocol::raid_phase::LIVE);
        assert!((open.time_left - 1234.5).abs() < 0.01);
        assert_eq!(open.extractions.len(), engine_core::RAID_EXTRACTIONS.len());
        // Only the active point is open; the rest stay locked.
        let active = raid.extraction.active;
        assert_eq!(
            open.extractions[active].state_kind(),
            engine_core::ExtractionState::Open
        );
        assert!(open.extractions[active].signal_smoke);
        assert_eq!(
            open.extractions
                .iter()
                .filter(|p| p.state_kind() == engine_core::ExtractionState::Open)
                .count(),
            1
        );

        raid.phase = RaidPhase::Extracted;
        let done = raid.net_state();
        assert_eq!(done.phase, engine_core::net_protocol::raid_phase::EXTRACTED);
        assert!(
            done.extractions
                .iter()
                .all(|p| p.state_kind() != engine_core::ExtractionState::Open)
        );
    }

    #[test]
    fn apply_remote_snaps_clock_and_rotates_extraction() {
        let mut raid = RaidState::new(1, 11, 3);
        let before = raid.extraction.active;
        let mut net = raid.net_state();
        net.time_left = raid.time_left - 30.0;
        net.extractions[before].set_state(engine_core::ExtractionState::Locked);
        net.extractions[before].signal_smoke = false;
        let next = (before + 1) % net.extractions.len();
        net.extractions[next].set_state(engine_core::ExtractionState::Open);

        assert!(raid.apply_remote(&net));
        assert!((raid.time_left - net.time_left).abs() < 0.01);
        assert_eq!(raid.extraction.active, next);

        // Small drift is ignored so local ticking is not fought every frame.
        let mut net = raid.net_state();
        net.time_left = raid.time_left - 0.2;
        assert!(!raid.apply_remote(&net));

        // Terminal raids are never resurrected by a stale frame.
        raid.phase = RaidPhase::Lost;
        let frozen = raid.time_left;
        let mut net = raid.net_state();
        net.time_left = 900.0;
        assert!(!raid.apply_remote(&net));
        assert_eq!(raid.time_left, frozen);
    }
}
