use serde::{Deserialize, Serialize};

use crate::weapons::WeaponKind;

/// HUNT is a single-player PvE contract: eliminate three high-value targets in order
/// before the eight-minute clock expires. The player has one life.
pub const HUNT_DURATION_SECS: f32 = 8.0 * 60.0;
pub const HUNT_TARGET_COUNT: usize = 3;
pub const HUNT_KILL_HEAL: f32 = 35.0;
pub const HUNT_STAGE_BREAK_SECS: f32 = 3.0;
pub const HUNT_STARTING_BOUNTY: i32 = 750;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HuntTargetKind {
    Runner,
    Juggernaut,
    Sniper,
}

impl HuntTargetKind {
    /// Contract order: the fleeing courier, the armored wall, then the marksman.
    pub const ORDER: [HuntTargetKind; HUNT_TARGET_COUNT] = [
        HuntTargetKind::Runner,
        HuntTargetKind::Juggernaut,
        HuntTargetKind::Sniper,
    ];

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Runner => "RUNNER",
            Self::Juggernaut => "JUGGERNAUT",
            Self::Sniper => "SNIPER",
        }
    }

    pub const fn brief(self) -> &'static str {
        match self {
            Self::Runner => "FAST, FLEES WHEN PRESSURED, LIGHT ARMOR",
            Self::Juggernaut => "HEAVY ARMOR, SLOW, SUSTAINED FIRE",
            Self::Sniper => "LONG-RANGE AWP, KEEPS DISTANCE",
        }
    }

    pub const fn index(self) -> u8 {
        match self {
            Self::Runner => 0,
            Self::Juggernaut => 1,
            Self::Sniper => 2,
        }
    }

    pub fn spec(self) -> HuntTargetSpec {
        match self {
            Self::Runner => HuntTargetSpec {
                kind: self,
                hp: 120.0,
                armor: 0.0,
                helmet: false,
                move_speed: 4.85,
                fire_interval: 0.62,
                detect_range: 34.0,
                preferred_range: 20.0,
                weapon: WeaponKind::Mp9,
                bounty: 900,
            },
            Self::Juggernaut => HuntTargetSpec {
                kind: self,
                hp: 320.0,
                armor: 160.0,
                helmet: true,
                move_speed: 1.85,
                fire_interval: 0.55,
                detect_range: 32.0,
                preferred_range: 10.0,
                weapon: WeaponKind::Ak47,
                bounty: 1400,
            },
            Self::Sniper => HuntTargetSpec {
                kind: self,
                hp: 110.0,
                armor: 40.0,
                helmet: true,
                move_speed: 2.4,
                fire_interval: 2.4,
                detect_range: 90.0,
                preferred_range: 48.0,
                weapon: WeaponKind::Awp,
                bounty: 1200,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HuntTargetSpec {
    pub kind: HuntTargetKind,
    pub hp: f32,
    pub armor: f32,
    pub helmet: bool,
    pub move_speed: f32,
    pub fire_interval: f32,
    pub detect_range: f32,
    pub preferred_range: f32,
    pub weapon: WeaponKind,
    pub bounty: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HuntPhase {
    Hunting,
    /// Target is down; the next contract target is inbound after a short break.
    TargetDown,
    Victory,
    Defeat,
}

impl HuntPhase {
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Victory | Self::Defeat)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HuntDefeatReason {
    PlayerDied,
    TimeExpired,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HuntState {
    pub phase: HuntPhase,
    /// Index into [`HuntTargetKind::ORDER`] of the current (or last killed) target.
    pub stage: usize,
    pub time_left: f32,
    pub stage_break: f32,
    pub kills: u32,
    pub bounty_earned: i32,
    pub target_hp: f32,
    pub target_max_hp: f32,
    pub defeat_reason: Option<HuntDefeatReason>,
}

impl Default for HuntState {
    fn default() -> Self {
        Self::new()
    }
}

impl HuntState {
    pub fn new() -> Self {
        let first = HuntTargetKind::ORDER[0].spec();
        Self {
            phase: HuntPhase::Hunting,
            stage: 0,
            time_left: HUNT_DURATION_SECS,
            stage_break: 0.0,
            kills: 0,
            bounty_earned: 0,
            target_hp: first.hp,
            target_max_hp: first.hp,
            defeat_reason: None,
        }
    }

    pub fn current_target(&self) -> Option<HuntTargetKind> {
        if self.phase == HuntPhase::Hunting {
            HuntTargetKind::ORDER.get(self.stage).copied()
        } else {
            None
        }
    }

    pub fn current_spec(&self) -> Option<HuntTargetSpec> {
        self.current_target().map(HuntTargetKind::spec)
    }

    /// 1-based display index of the current target (clamped for terminal states).
    pub fn stage_number(&self) -> u32 {
        (self.stage as u32 + 1).min(HUNT_TARGET_COUNT as u32)
    }

    pub fn total_bounty(&self) -> i32 {
        HuntTargetKind::ORDER
            .iter()
            .take(self.stage)
            .map(|t| t.spec().bounty)
            .sum()
    }

    pub fn record_target_hp(&mut self, hp: f32) {
        if self.phase == HuntPhase::Hunting {
            self.target_hp = hp.max(0.0);
        }
    }

    /// Called by the host when the active target's collider dies.
    pub fn on_target_killed(&mut self) -> Option<HuntEvent> {
        if self.phase != HuntPhase::Hunting || self.stage >= HUNT_TARGET_COUNT {
            return None;
        }
        let stage = self.stage;
        let kind = HuntTargetKind::ORDER[stage];
        let spec = kind.spec();
        self.kills += 1;
        self.bounty_earned += spec.bounty;
        self.stage = stage + 1;
        self.target_hp = 0.0;

        if self.stage >= HUNT_TARGET_COUNT {
            self.phase = HuntPhase::Victory;
            Some(HuntEvent::TargetKilled {
                stage,
                kind,
                bounty: spec.bounty,
                heal: HUNT_KILL_HEAL,
                next: None,
            })
        } else {
            self.phase = HuntPhase::TargetDown;
            self.stage_break = HUNT_STAGE_BREAK_SECS;
            Some(HuntEvent::TargetKilled {
                stage,
                kind,
                bounty: spec.bounty,
                heal: HUNT_KILL_HEAL,
                next: Some(HuntTargetKind::ORDER[self.stage]),
            })
        }
    }

    pub fn on_player_killed(&mut self) -> Option<HuntEvent> {
        if self.phase.is_terminal() {
            return None;
        }
        self.phase = HuntPhase::Defeat;
        self.defeat_reason = Some(HuntDefeatReason::PlayerDied);
        Some(HuntEvent::Defeat {
            reason: HuntDefeatReason::PlayerDied,
        })
    }

    /// Advances the contract clock and the short break between targets.
    pub fn tick(&mut self, dt: f32) -> Option<HuntEvent> {
        if self.phase.is_terminal() || dt <= 0.0 {
            return None;
        }
        self.time_left = (self.time_left - dt).max(0.0);
        if self.time_left <= 0.0 {
            self.phase = HuntPhase::Defeat;
            self.defeat_reason = Some(HuntDefeatReason::TimeExpired);
            return Some(HuntEvent::Defeat {
                reason: HuntDefeatReason::TimeExpired,
            });
        }
        if self.phase == HuntPhase::TargetDown {
            self.stage_break = (self.stage_break - dt).max(0.0);
            if self.stage_break <= 0.0 {
                self.phase = HuntPhase::Hunting;
                let kind = HuntTargetKind::ORDER[self.stage];
                let spec = kind.spec();
                self.target_hp = spec.hp;
                self.target_max_hp = spec.hp;
                return Some(HuntEvent::TargetSpawned {
                    stage: self.stage,
                    kind,
                });
            }
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum HuntEvent {
    TargetSpawned {
        stage: usize,
        kind: HuntTargetKind,
    },
    TargetKilled {
        stage: usize,
        kind: HuntTargetKind,
        bounty: i32,
        heal: f32,
        next: Option<HuntTargetKind>,
    },
    Defeat {
        reason: HuntDefeatReason,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contract_runs_three_targets_in_order_then_wins() {
        let mut hunt = HuntState::new();
        assert_eq!(hunt.current_target(), Some(HuntTargetKind::Runner));

        let event = hunt.on_target_killed().expect("runner kill");
        assert!(matches!(
            event,
            HuntEvent::TargetKilled {
                stage: 0,
                kind: HuntTargetKind::Runner,
                bounty: 900,
                heal: HUNT_KILL_HEAL,
                next: Some(HuntTargetKind::Juggernaut),
            }
        ));
        assert_eq!(hunt.phase, HuntPhase::TargetDown);
        assert_eq!(hunt.stage_number(), 2);

        assert!(hunt.tick(HUNT_STAGE_BREAK_SECS - 0.1).is_none());
        let spawned = hunt.tick(0.2).expect("juggernaut spawn");
        assert_eq!(
            spawned,
            HuntEvent::TargetSpawned {
                stage: 1,
                kind: HuntTargetKind::Juggernaut
            }
        );
        assert_eq!(hunt.current_target(), Some(HuntTargetKind::Juggernaut));

        hunt.on_target_killed().expect("juggernaut kill");
        hunt.tick(HUNT_STAGE_BREAK_SECS + 0.1)
            .expect("sniper spawn");
        assert_eq!(hunt.current_target(), Some(HuntTargetKind::Sniper));

        let final_kill = hunt.on_target_killed().expect("sniper kill");
        assert!(matches!(
            final_kill,
            HuntEvent::TargetKilled {
                stage: 2,
                next: None,
                ..
            }
        ));
        assert_eq!(hunt.phase, HuntPhase::Victory);
        assert_eq!(hunt.kills, 3);
        assert_eq!(hunt.bounty_earned, 900 + 1400 + 1200);
        assert_eq!(hunt.total_bounty(), 3500);
        assert!(hunt.on_target_killed().is_none());
    }

    #[test]
    fn eight_minute_clock_expires_into_defeat() {
        let mut hunt = HuntState::new();
        assert!(hunt.tick(HUNT_DURATION_SECS - 1.0).is_none());
        let event = hunt.tick(1.5).expect("timeout");
        assert_eq!(
            event,
            HuntEvent::Defeat {
                reason: HuntDefeatReason::TimeExpired
            }
        );
        assert_eq!(hunt.time_left, 0.0);
        assert_eq!(hunt.phase, HuntPhase::Defeat);
        assert!(hunt.tick(1.0).is_none());
    }

    #[test]
    fn player_death_ends_the_one_life_run() {
        let mut hunt = HuntState::new();
        let event = hunt.on_player_killed().expect("defeat");
        assert_eq!(
            event,
            HuntEvent::Defeat {
                reason: HuntDefeatReason::PlayerDied
            }
        );
        assert_eq!(hunt.phase, HuntPhase::Defeat);
        assert!(hunt.on_target_killed().is_none());
    }

    #[test]
    fn stage_break_does_not_pause_the_contract_clock() {
        let mut hunt = HuntState::new();
        hunt.on_target_killed().expect("runner kill");
        let before = hunt.time_left;
        hunt.tick(1.0);
        assert!((before - hunt.time_left - 1.0).abs() < 1e-4);
    }
}
