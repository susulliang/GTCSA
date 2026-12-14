use serde::{Deserialize, Serialize};

use crate::weapons::WeaponKind;

/// GUNRACE is a multiplayer free-for-all ladder: 2-8 players, 7 weapon tiers,
/// promotion on kill, demotion on death, knife kill to win, 12 minute cap.
pub const GUNRACE_MIN_PLAYERS: usize = 2;
pub const GUNRACE_MAX_PLAYERS: usize = 8;
pub const GUNRACE_DURATION_SECS: f32 = 12.0 * 60.0;
pub const GUNRACE_TIER_COUNT: usize = 7;

/// Tier 0 starts on the pistol and tier 6 hands the player the knife.
pub const GUNRACE_LADDER: [WeaponKind; GUNRACE_TIER_COUNT] = [
    WeaponKind::Deagle,
    WeaponKind::Mp9,
    WeaponKind::Shotgun,
    WeaponKind::M4A4,
    WeaponKind::Ak47,
    WeaponKind::Awp,
    WeaponKind::Knife,
];

pub const GUNRACE_KNIFE_TIER: u8 = (GUNRACE_TIER_COUNT - 1) as u8;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GunRacePlayer {
    pub id: u32,
    /// 0-based ladder index.
    pub tier: u8,
    pub kills: u32,
    pub deaths: u32,
    pub weapon: WeaponKind,
}

impl GunRacePlayer {
    pub fn new(id: u32) -> Self {
        Self {
            id,
            tier: 0,
            kills: 0,
            deaths: 0,
            weapon: GUNRACE_LADDER[0],
        }
    }

    pub fn tier_weapon(&self) -> WeaponKind {
        GUNRACE_LADDER[(self.tier as usize).min(GUNRACE_TIER_COUNT - 1)]
    }

    pub fn tier_label(&self) -> &'static str {
        self.tier_weapon().spec().name
    }

    pub fn is_on_knife(&self) -> bool {
        self.tier >= GUNRACE_KNIFE_TIER
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GunRacePhase {
    Racing,
    Finished,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GunRaceFinishReason {
    KnifeKill,
    TimeExpired,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GunRaceState {
    pub players: Vec<GunRacePlayer>,
    pub time_left: f32,
    pub phase: GunRacePhase,
    pub winner: Option<u32>,
    pub finish_reason: Option<GunRaceFinishReason>,
}

impl GunRaceState {
    /// Creates a race for the supplied identities. Duplicates are collapsed and the
    /// roster is capped at [`GUNRACE_MAX_PLAYERS`].
    pub fn new(player_ids: &[u32]) -> Self {
        let mut players = Vec::with_capacity(player_ids.len().min(GUNRACE_MAX_PLAYERS));
        for id in player_ids {
            if players.len() >= GUNRACE_MAX_PLAYERS {
                break;
            }
            if players.iter().any(|p: &GunRacePlayer| p.id == *id) {
                continue;
            }
            players.push(GunRacePlayer::new(*id));
        }
        Self {
            players,
            time_left: GUNRACE_DURATION_SECS,
            phase: GunRacePhase::Racing,
            winner: None,
            finish_reason: None,
        }
    }

    pub fn player_count(&self) -> usize {
        self.players.len()
    }

    pub fn add_player(&mut self, id: u32) -> bool {
        if self.phase != GunRacePhase::Racing
            || self.players.len() >= GUNRACE_MAX_PLAYERS
            || self.players.iter().any(|p| p.id == id)
        {
            return false;
        }
        self.players.push(GunRacePlayer::new(id));
        true
    }

    pub fn remove_player(&mut self, id: u32) -> bool {
        let before = self.players.len();
        self.players.retain(|p| p.id != id);
        self.players.len() != before
    }

    pub fn player(&self, id: u32) -> Option<&GunRacePlayer> {
        self.players.iter().find(|p| p.id == id)
    }

    pub fn player_mut(&mut self, id: u32) -> Option<&mut GunRacePlayer> {
        self.players.iter_mut().find(|p| p.id == id)
    }

    pub fn weapon_for(&self, id: u32) -> Option<WeaponKind> {
        self.player(id).map(GunRacePlayer::tier_weapon)
    }

    /// Applies one authoritative kill. Returns demotion (victim) and promotion
    /// (killer) events in that order, or a knife-win event.
    pub fn on_kill(&mut self, killer_id: u32, victim_id: u32) -> Vec<GunRaceEvent> {
        if self.phase != GunRacePhase::Racing {
            return Vec::new();
        }
        if killer_id == victim_id {
            return self
                .on_death(victim_id)
                .into_iter()
                .collect::<Vec<GunRaceEvent>>();
        }
        let Some(killer_index) = self.players.iter().position(|p| p.id == killer_id) else {
            return Vec::new();
        };
        let killer_tier = self.players[killer_index].tier;
        let mut events = Vec::with_capacity(2);

        if let Some(victim_index) = self.players.iter().position(|p| p.id == victim_id) {
            let victim = &mut self.players[victim_index];
            victim.deaths = victim.deaths.saturating_add(1);
            victim.tier = victim.tier.saturating_sub(1);
            victim.weapon = victim.tier_weapon();
            events.push(GunRaceEvent::Demoted {
                player: victim_id,
                tier: victim.tier,
                weapon: victim.weapon,
            });
        }

        let killer = &mut self.players[killer_index];
        killer.kills = killer.kills.saturating_add(1);
        if killer_tier >= GUNRACE_KNIFE_TIER {
            killer.weapon = WeaponKind::Knife;
            self.phase = GunRacePhase::Finished;
            self.winner = Some(killer_id);
            self.finish_reason = Some(GunRaceFinishReason::KnifeKill);
            events.push(GunRaceEvent::KnifeWin { winner: killer_id });
            return events;
        }

        killer.tier = (killer_tier + 1).min(GUNRACE_KNIFE_TIER);
        killer.weapon = killer.tier_weapon();
        events.push(GunRaceEvent::Promoted {
            player: killer_id,
            tier: killer.tier,
            weapon: killer.weapon,
        });
        events
    }

    /// Applies a death without a credited killer (suicide, world damage, etc).
    pub fn on_death(&mut self, player_id: u32) -> Option<GunRaceEvent> {
        if self.phase != GunRacePhase::Racing {
            return None;
        }
        let player = self.player_mut(player_id)?;
        player.deaths = player.deaths.saturating_add(1);
        player.tier = player.tier.saturating_sub(1);
        player.weapon = player.tier_weapon();
        Some(GunRaceEvent::Demoted {
            player: player_id,
            tier: player.tier,
            weapon: player.weapon,
        })
    }

    /// Highest tier wins; ties break on kills, then fewer deaths, then lowest id.
    pub fn leader(&self) -> Option<u32> {
        self.players
            .iter()
            .max_by(|a, b| {
                a.tier
                    .cmp(&b.tier)
                    .then_with(|| a.kills.cmp(&b.kills))
                    .then_with(|| b.deaths.cmp(&a.deaths))
                    .then_with(|| b.id.cmp(&a.id))
            })
            .map(|p| p.id)
    }

    /// Advances the twelve minute cap. Returns the time-up result once.
    pub fn tick(&mut self, dt: f32) -> Option<GunRaceEvent> {
        if self.phase != GunRacePhase::Racing || dt <= 0.0 {
            return None;
        }
        self.time_left = (self.time_left - dt).max(0.0);
        if self.time_left > 0.0 {
            return None;
        }
        self.phase = GunRacePhase::Finished;
        self.winner = self.leader();
        self.finish_reason = Some(GunRaceFinishReason::TimeExpired);
        self.winner.map(|winner| GunRaceEvent::TimeUp { winner })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GunRaceEvent {
    Promoted {
        player: u32,
        tier: u8,
        weapon: WeaponKind,
    },
    Demoted {
        player: u32,
        tier: u8,
        weapon: WeaponKind,
    },
    KnifeWin {
        winner: u32,
    },
    TimeUp {
        winner: u32,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ladder_has_seven_tiers_and_ends_on_knife() {
        assert_eq!(GUNRACE_LADDER.len(), GUNRACE_TIER_COUNT);
        assert_eq!(GUNRACE_LADDER[0], WeaponKind::Deagle);
        assert_eq!(GUNRACE_LADDER[GUNRACE_TIER_COUNT - 1], WeaponKind::Knife);
        let p = GunRacePlayer::new(7);
        assert_eq!(p.tier, 0);
        assert_eq!(p.tier_weapon(), WeaponKind::Deagle);
    }

    #[test]
    fn kill_promotes_killer_and_demotes_victim() {
        let mut race = GunRaceState::new(&[1, 2]);
        race.player_mut(2).unwrap().tier = 3;
        let events = race.on_kill(1, 2);
        assert_eq!(
            events,
            vec![
                GunRaceEvent::Demoted {
                    player: 2,
                    tier: 2,
                    weapon: WeaponKind::Shotgun,
                },
                GunRaceEvent::Promoted {
                    player: 1,
                    tier: 1,
                    weapon: WeaponKind::Mp9,
                },
            ]
        );
        assert_eq!(race.player(1).unwrap().kills, 1);
        assert_eq!(race.player(2).unwrap().deaths, 1);
    }

    #[test]
    fn death_at_tier_zero_never_underflows() {
        let mut race = GunRaceState::new(&[1, 2]);
        let event = race.on_death(1).expect("demotion event");
        assert_eq!(
            event,
            GunRaceEvent::Demoted {
                player: 1,
                tier: 0,
                weapon: WeaponKind::Deagle,
            }
        );
    }

    #[test]
    fn knife_kill_finishes_the_race() {
        let mut race = GunRaceState::new(&[1, 2]);
        race.player_mut(1).unwrap().tier = GUNRACE_KNIFE_TIER;
        race.player_mut(1).unwrap().weapon = WeaponKind::Knife;
        let events = race.on_kill(1, 2);
        assert!(events.contains(&GunRaceEvent::KnifeWin { winner: 1 }));
        assert_eq!(race.phase, GunRacePhase::Finished);
        assert_eq!(race.winner, Some(1));
        assert_eq!(race.finish_reason, Some(GunRaceFinishReason::KnifeKill));
        assert!(race.on_kill(2, 1).is_empty());
    }

    #[test]
    fn time_cap_awards_the_highest_tier() {
        let mut race = GunRaceState::new(&[1, 2, 3]);
        race.player_mut(2).unwrap().tier = 5;
        race.player_mut(3).unwrap().tier = 5;
        race.player_mut(3).unwrap().kills = 9;
        let event = race.tick(GUNRACE_DURATION_SECS + 0.5).expect("time up");
        assert_eq!(event, GunRaceEvent::TimeUp { winner: 3 });
        assert_eq!(race.phase, GunRacePhase::Finished);
        assert_eq!(race.finish_reason, Some(GunRaceFinishReason::TimeExpired));
    }

    #[test]
    fn roster_is_capped_at_eight_players() {
        let mut race = GunRaceState::new(&[1, 2, 3, 4, 5, 6, 7, 8, 9]);
        assert_eq!(race.player_count(), GUNRACE_MAX_PLAYERS);
        assert!(!race.add_player(99));
        assert!(race.remove_player(4));
        assert!(race.add_player(99));
        assert!(!race.add_player(99));
    }
}
