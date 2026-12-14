use serde::{Deserialize, Serialize};

/// COOP_SIEGE is a 2-4 player PvE defense: protect a shared 2000 HP core across
/// eight Bot waves, buying/repairing between waves and reviving downed teammates.
pub const SIEGE_MIN_PLAYERS: usize = 2;
pub const SIEGE_MAX_PLAYERS: usize = 4;
pub const SIEGE_CORE_MAX_HP: f32 = 2000.0;
pub const SIEGE_WAVES: u32 = 8;
pub const SIEGE_PREP_SECS: f32 = 20.0;
pub const SIEGE_BASE_BOTS: u32 = 6;
pub const SIEGE_BOTS_PER_WAVE: u32 = 2;
pub const SIEGE_PLAYER_BOT_SCALE: f32 = 0.30;
pub const SIEGE_PLAYER_HP_SCALE: f32 = 0.15;
pub const SIEGE_WAVE_HP_SCALE: f32 = 0.10;
pub const SIEGE_REPAIR_HP: f32 = 250.0;
pub const SIEGE_REPAIR_COST: i32 = 400;
pub const SIEGE_REVIVE_SECS: f32 = 5.0;
pub const SIEGE_BLEEDOUT_SECS: f32 = 30.0;
pub const SIEGE_REVIVE_HP: f32 = 40.0;

/// Wave size scales with both the wave index and the player count so a four-player
/// squad faces roughly twice the pressure of a solo defender.
pub fn wave_bot_count(wave: u32, players: usize) -> u32 {
    let wave = wave.clamp(1, SIEGE_WAVES);
    let players = players.clamp(1, SIEGE_MAX_PLAYERS) as f32;
    let base = SIEGE_BASE_BOTS + (wave - 1) * SIEGE_BOTS_PER_WAVE;
    let scaled = (base as f32 * (1.0 + SIEGE_PLAYER_BOT_SCALE * (players - 1.0))).round() as u32;
    scaled.max(base)
}

/// Bot durability scales by wave and squad size.
pub fn bot_hp_multiplier(wave: u32, players: usize) -> f32 {
    let wave = wave.clamp(1, SIEGE_WAVES) as f32;
    let players = players.clamp(1, SIEGE_MAX_PLAYERS) as f32;
    1.0 + SIEGE_WAVE_HP_SCALE * (wave - 1.0) + SIEGE_PLAYER_HP_SCALE * (players - 1.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SiegePhase {
    /// Between waves: buying weapons and repairing the core is allowed.
    Preparing,
    Active,
    Victory,
    Defeat,
}

impl SiegePhase {
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Victory | Self::Defeat)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SiegeDefeatReason {
    CoreDestroyed,
    TeamWiped,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SiegePlayer {
    pub id: u32,
    pub hp: f32,
    /// Downed players can be revived by a teammate; downed is not dead.
    pub downed: bool,
    pub dead: bool,
    pub revive_progress: f32,
    pub bleedout: f32,
}

impl SiegePlayer {
    pub fn new(id: u32) -> Self {
        Self {
            id,
            hp: 100.0,
            downed: false,
            dead: false,
            revive_progress: 0.0,
            bleedout: 0.0,
        }
    }

    pub fn is_active(&self) -> bool {
        !self.downed && !self.dead && self.hp > 0.0
    }

    pub fn needs_revive(&self) -> bool {
        self.downed && !self.dead
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CoopSiegeState {
    pub core_hp: f32,
    /// 1-based wave index. Reaches [`SIEGE_WAVES`] on the final wave.
    pub wave: u32,
    pub phase: SiegePhase,
    /// Countdown to the next wave while [`SiegePhase::Preparing`].
    pub phase_timer: f32,
    pub players: Vec<SiegePlayer>,
    pub bots_total: u32,
    pub bots_remaining: u32,
    pub defeat_reason: Option<SiegeDefeatReason>,
}

impl CoopSiegeState {
    pub fn new(player_ids: &[u32]) -> Self {
        let mut players = Vec::with_capacity(player_ids.len().min(SIEGE_MAX_PLAYERS));
        for id in player_ids {
            if players.len() >= SIEGE_MAX_PLAYERS {
                break;
            }
            if players.iter().any(|p: &SiegePlayer| p.id == *id) {
                continue;
            }
            players.push(SiegePlayer::new(*id));
        }
        let squad = players.len().max(1);
        let upcoming = wave_bot_count(1, squad);
        Self {
            core_hp: SIEGE_CORE_MAX_HP,
            wave: 1,
            phase: SiegePhase::Preparing,
            phase_timer: SIEGE_PREP_SECS,
            players,
            bots_total: upcoming,
            bots_remaining: upcoming,
            defeat_reason: None,
        }
    }

    pub fn player_count(&self) -> usize {
        self.players.len()
    }

    fn scaled_player_count(&self) -> usize {
        self.players.len().max(1)
    }

    pub fn alive_count(&self) -> usize {
        self.players.iter().filter(|p| p.is_active()).count()
    }

    pub fn downed_count(&self) -> usize {
        self.players.iter().filter(|p| p.needs_revive()).count()
    }

    pub fn player(&self, id: u32) -> Option<&SiegePlayer> {
        self.players.iter().find(|p| p.id == id)
    }

    pub fn player_mut(&mut self, id: u32) -> Option<&mut SiegePlayer> {
        self.players.iter_mut().find(|p| p.id == id)
    }

    /// Buying is restricted to the between-wave preparation window.
    pub fn can_buy(&self) -> bool {
        self.phase == SiegePhase::Preparing
    }

    pub fn can_repair(&self) -> bool {
        self.phase == SiegePhase::Preparing && self.core_hp < SIEGE_CORE_MAX_HP
    }

    pub fn next_wave_bot_count(&self) -> u32 {
        wave_bot_count(self.wave, self.scaled_player_count())
    }

    pub fn scaled_bot_hp_multiplier(&self) -> f32 {
        bot_hp_multiplier(self.wave, self.scaled_player_count())
    }

    /// Leaves preparation and spawns the current wave's Bot budget.
    pub fn begin_wave(&mut self) -> Vec<SiegeEvent> {
        if self.phase != SiegePhase::Preparing {
            return Vec::new();
        }
        self.phase = SiegePhase::Active;
        self.phase_timer = 0.0;
        self.bots_total = self.next_wave_bot_count();
        self.bots_remaining = self.bots_total;
        vec![SiegeEvent::WaveStarted {
            wave: self.wave,
            bots: self.bots_total,
        }]
    }

    /// Damages the shared core (only while a wave is active). Core reaching zero is
    /// an immediate defeat.
    pub fn damage_core(&mut self, damage: f32) -> Vec<SiegeEvent> {
        if self.phase != SiegePhase::Active || damage <= 0.0 {
            return Vec::new();
        }
        self.core_hp = (self.core_hp - damage).max(0.0);
        let mut events = vec![SiegeEvent::CoreDamaged { hp: self.core_hp }];
        if self.core_hp <= 0.0 {
            self.phase = SiegePhase::Defeat;
            self.defeat_reason = Some(SiegeDefeatReason::CoreDestroyed);
            events.push(SiegeEvent::Defeat {
                reason: SiegeDefeatReason::CoreDestroyed,
            });
        }
        events
    }

    /// Repairs up to `amount` core HP during preparation. The caller owns currency
    /// and should charge [`SIEGE_REPAIR_COST`] for [`SIEGE_REPAIR_HP`].
    pub fn repair_core(&mut self, amount: f32) -> f32 {
        if self.phase != SiegePhase::Preparing || amount <= 0.0 {
            return 0.0;
        }
        let applied = amount.min((SIEGE_CORE_MAX_HP - self.core_hp).max(0.0));
        self.core_hp += applied;
        applied
    }

    /// Applies damage to a standing player and converts a lethal hit into a downed
    /// state (teammates get a revive window instead of instant death).
    pub fn damage_player(&mut self, player_id: u32, damage: f32) -> Vec<SiegeEvent> {
        if damage <= 0.0 || self.phase.is_terminal() {
            return Vec::new();
        }
        let lethal = {
            let Some(player) = self.player_mut(player_id) else {
                return Vec::new();
            };
            if player.dead || player.downed {
                return Vec::new();
            }
            player.hp = (player.hp - damage).max(0.0);
            player.hp <= 0.0
        };
        if lethal {
            self.down_player(player_id)
        } else {
            Vec::new()
        }
    }

    /// Marks a player downed instead of dead. If nobody is left standing the squad
    /// is wiped.
    pub fn down_player(&mut self, player_id: u32) -> Vec<SiegeEvent> {
        if self.phase.is_terminal() {
            return Vec::new();
        }
        let mut events = Vec::new();
        if let Some(player) = self.player_mut(player_id) {
            if player.downed || player.dead {
                return events;
            }
            player.hp = 0.0;
            player.downed = true;
            player.revive_progress = 0.0;
            player.bleedout = SIEGE_BLEEDOUT_SECS;
            events.push(SiegeEvent::PlayerDowned { id: player_id });
        } else {
            return events;
        }
        if let Some(defeat) = self.check_team_wipe() {
            events.push(defeat);
        }
        events
    }

    /// Channels a revive. The caller gates proximity and input; this method only
    /// tracks deterministic progress.
    pub fn revive_player(&mut self, player_id: u32, dt: f32) -> Option<SiegeEvent> {
        if dt <= 0.0 || self.phase.is_terminal() {
            return None;
        }
        let player = self.player_mut(player_id)?;
        if !player.needs_revive() {
            return None;
        }
        player.revive_progress = (player.revive_progress + dt).min(SIEGE_REVIVE_SECS);
        if player.revive_progress < SIEGE_REVIVE_SECS {
            return None;
        }
        player.downed = false;
        player.hp = SIEGE_REVIVE_HP;
        player.bleedout = 0.0;
        player.revive_progress = 0.0;
        Some(SiegeEvent::PlayerRevived { id: player_id })
    }

    /// Authoritative Bot death. Clearing the last Bot advances to the next wave, or
    /// wins the match after wave eight.
    pub fn on_bot_killed(&mut self) -> Vec<SiegeEvent> {
        if self.phase != SiegePhase::Active || self.bots_remaining == 0 {
            return Vec::new();
        }
        self.bots_remaining -= 1;
        if self.bots_remaining > 0 {
            return Vec::new();
        }
        let cleared = self.wave;
        if cleared >= SIEGE_WAVES {
            self.phase = SiegePhase::Victory;
            return vec![SiegeEvent::Victory];
        }
        self.wave = cleared + 1;
        self.phase = SiegePhase::Preparing;
        self.phase_timer = SIEGE_PREP_SECS;
        self.bots_total = self.next_wave_bot_count();
        self.bots_remaining = self.bots_total;
        vec![SiegeEvent::WaveCleared {
            wave: cleared,
            next_wave: Some(self.wave),
        }]
    }

    /// Advances preparation, downed bleed-outs, and automatic wave starts.
    pub fn tick(&mut self, dt: f32) -> Vec<SiegeEvent> {
        let mut events = Vec::new();
        if self.phase.is_terminal() || dt <= 0.0 {
            return events;
        }

        for player in &mut self.players {
            if !player.needs_revive() {
                continue;
            }
            player.bleedout = (player.bleedout - dt).max(0.0);
            if player.bleedout <= 0.0 {
                player.downed = false;
                player.dead = true;
                player.revive_progress = 0.0;
                events.push(SiegeEvent::PlayerBledOut { id: player.id });
            }
        }
        if let Some(defeat) = self.check_team_wipe() {
            events.push(defeat);
            return events;
        }

        if self.phase == SiegePhase::Preparing {
            self.phase_timer = (self.phase_timer - dt).max(0.0);
            if self.phase_timer <= 0.0 {
                events.extend(self.begin_wave());
            }
        }
        events
    }

    fn check_team_wipe(&mut self) -> Option<SiegeEvent> {
        if self.phase.is_terminal() || self.players.is_empty() {
            return None;
        }
        if self.players.iter().all(|p| p.downed || p.dead) {
            self.phase = SiegePhase::Defeat;
            self.defeat_reason = Some(SiegeDefeatReason::TeamWiped);
            return Some(SiegeEvent::Defeat {
                reason: SiegeDefeatReason::TeamWiped,
            });
        }
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SiegeEvent {
    WaveStarted { wave: u32, bots: u32 },
    WaveCleared { wave: u32, next_wave: Option<u32> },
    Victory,
    CoreDamaged { hp: f32 },
    PlayerDowned { id: u32 },
    PlayerRevived { id: u32 },
    PlayerBledOut { id: u32 },
    Defeat { reason: SiegeDefeatReason },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clear_active_wave(state: &mut CoopSiegeState) -> Vec<SiegeEvent> {
        let mut events = Vec::new();
        let remaining = state.bots_remaining;
        for _ in 0..remaining {
            events.extend(state.on_bot_killed());
        }
        events
    }

    #[test]
    fn wave_size_scales_with_wave_and_squad() {
        assert_eq!(wave_bot_count(1, 1), SIEGE_BASE_BOTS);
        assert!(wave_bot_count(1, 4) > wave_bot_count(1, 2));
        assert!(wave_bot_count(8, 1) > wave_bot_count(1, 1));
        assert!(wave_bot_count(8, 4) > wave_bot_count(8, 1));
        assert!(bot_hp_multiplier(8, 4) > bot_hp_multiplier(1, 2));
    }

    #[test]
    fn eight_waves_end_in_victory() {
        let mut state = CoopSiegeState::new(&[1, 2]);
        assert_eq!(state.phase, SiegePhase::Preparing);
        let started = state.begin_wave();
        assert_eq!(
            started,
            vec![SiegeEvent::WaveStarted {
                wave: 1,
                bots: state.bots_total,
            }]
        );

        let mut cleared_waves = 0;
        while state.phase == SiegePhase::Active {
            let events = clear_active_wave(&mut state);
            if state.phase == SiegePhase::Victory {
                assert_eq!(events, vec![SiegeEvent::Victory]);
                break;
            }
            assert!(matches!(
                events.last(),
                Some(SiegeEvent::WaveCleared { .. })
            ));
            cleared_waves += 1;
            state.begin_wave();
        }
        assert_eq!(state.phase, SiegePhase::Victory);
        assert_eq!(state.wave, SIEGE_WAVES);
        assert_eq!(cleared_waves, SIEGE_WAVES as usize - 1);
    }

    #[test]
    fn core_destruction_is_defeat() {
        let mut state = CoopSiegeState::new(&[1, 2]);
        state.begin_wave();
        let events = state.damage_core(SIEGE_CORE_MAX_HP + 10.0);
        assert_eq!(state.core_hp, 0.0);
        assert_eq!(state.phase, SiegePhase::Defeat);
        assert_eq!(state.defeat_reason, Some(SiegeDefeatReason::CoreDestroyed));
        assert_eq!(
            events.last(),
            Some(&SiegeEvent::Defeat {
                reason: SiegeDefeatReason::CoreDestroyed
            })
        );
    }

    #[test]
    fn repair_only_works_between_waves_and_clamps() {
        let mut state = CoopSiegeState::new(&[1, 2]);
        state.begin_wave();
        assert_eq!(state.repair_core(SIEGE_REPAIR_HP), 0.0);
        state.damage_core(600.0);
        state.players.clear();
        state.players.push(SiegePlayer::new(1));
        state.phase = SiegePhase::Preparing;
        let applied = state.repair_core(SIEGE_REPAIR_HP);
        assert_eq!(applied, SIEGE_REPAIR_HP);
        let capped = state.repair_core(SIEGE_CORE_MAX_HP * 2.0);
        assert_eq!(state.core_hp, SIEGE_CORE_MAX_HP);
        assert!(capped > 0.0);
    }

    #[test]
    fn lethal_damage_downs_a_standing_player() {
        let mut state = CoopSiegeState::new(&[1, 2]);
        state.begin_wave();
        assert!(state.damage_player(1, 40.0).is_empty());
        assert_eq!(state.player(1).unwrap().hp, 60.0);
        assert_eq!(
            state.damage_player(1, 100.0),
            vec![SiegeEvent::PlayerDowned { id: 1 }]
        );
        assert!(state.player(1).unwrap().downed);
    }

    #[test]
    fn downed_player_can_be_revived() {
        let mut state = CoopSiegeState::new(&[1, 2]);
        state.begin_wave();
        let downed = state.down_player(1);
        assert_eq!(downed, vec![SiegeEvent::PlayerDowned { id: 1 }]);
        assert_eq!(state.downed_count(), 1);
        assert!(state.player(1).unwrap().needs_revive());
        assert!(state.revive_player(1, SIEGE_REVIVE_SECS - 0.1).is_none());
        assert_eq!(
            state.revive_player(1, 0.2),
            Some(SiegeEvent::PlayerRevived { id: 1 })
        );
        let revived = state.player(1).unwrap();
        assert!(!revived.downed);
        assert_eq!(revived.hp, SIEGE_REVIVE_HP);
    }

    #[test]
    fn bleedout_kills_the_down_but_not_the_team() {
        let mut state = CoopSiegeState::new(&[1, 2]);
        state.begin_wave();
        state.down_player(1);
        let events = state.tick(SIEGE_BLEEDOUT_SECS + 0.5);
        assert!(events.contains(&SiegeEvent::PlayerBledOut { id: 1 }));
        assert!(state.player(1).unwrap().dead);
        assert_eq!(state.phase, SiegePhase::Active);
    }

    #[test]
    fn last_standing_going_down_wipes_the_team() {
        let mut state = CoopSiegeState::new(&[1, 2]);
        state.begin_wave();
        state.down_player(1);
        let events = state.down_player(2);
        assert_eq!(
            events.last(),
            Some(&SiegeEvent::Defeat {
                reason: SiegeDefeatReason::TeamWiped
            })
        );
        assert_eq!(state.phase, SiegePhase::Defeat);
    }

    #[test]
    fn preparation_timer_starts_the_next_wave() {
        let mut state = CoopSiegeState::new(&[1, 2]);
        let events = state.tick(SIEGE_PREP_SECS + 0.1);
        assert!(matches!(
            events.as_slice(),
            [SiegeEvent::WaveStarted { wave: 1, .. }]
        ));
        assert_eq!(state.phase, SiegePhase::Active);
    }
}
