//! Part of `GameApp` (split from `main.rs` so swarm agents can work in parallel).

use super::super::*;

impl GameApp {
    /// Single-player HUNT entry: one life, three sequential high-value targets,
    /// eight-minute contract clock.
    pub(crate) fn start_hunt_run(&mut self) {
        let Some(map) = self.map.as_ref() else { return };
        let spawn = map.spawn_ct;
        let waypoints = map.bot_waypoints.clone();
        self.mode_state = crate::modes::ModeState::Hunt(HuntState::new());
        self.player.respawn(spawn);
        self.player.money = HUNT_STARTING_BOUNTY;
        self.player.slots = [
            None,
            Some(WeaponInstance::new(WeaponKind::Deagle)),
            Some(WeaponInstance::new(WeaponKind::RocketLauncher)),
            None,
        ];
        self.player.active_slot = 1;
        self.player.scoped = false;
        self.player.kills = 0;
        self.player.deaths = 0;
        self.match_state.buy_menu_open = false;
        for bot in &mut self.bots {
            bot.alive = false;
            bot.sync_colliders(&mut self.physics);
        }
        self.match_state.phase = RoundPhase::Live;
        self.match_state.timer = crate::modes::HUNT_DURATION_SECS;
        self.match_state.killfeed.clear();
        self.match_state.status_banner = String::from("HUNT: ELIMINATE THE RUNNER");
        self.spawn_hunt_target(0, HuntTargetKind::ORDER[0], &waypoints);
    }

    pub(crate) fn restart_hunt(&mut self) {
        if self.mode() == GameMode::Hunt {
            self.ballistics.bullets.clear();
            self.explosives.planted_c4 = None;
            self.start_hunt_run();
        }
    }

    /// v0.2.1 local raid: 25-minute clock, 1-4 operator squad, loot containers,
    /// rotating extraction with signal smoke and keep-or-lose gear.
    pub(crate) fn start_raid(&mut self) {
        let Some(map) = self.map.as_ref() else { return };
        let spawn = map.spawn_ct;
        // On the HK map the level owns the loot/extraction placement; imported
        // maps fall back to generic waypoints.
        let lo = crate::map_hk_cyberpunk::PLAYABLE_BOUNDS_MIN;
        let hi = crate::map_hk_cyberpunk::PLAYABLE_BOUNDS_MAX;
        let in_bounds = |p: Vec3| {
            p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y && p.z >= lo.z && p.z <= hi.z
        };
        let (anchors, extract_positions) = if in_bounds(spawn) {
            let ex = crate::map_hk_cyberpunk::extraction_anchors();
            (
                crate::map_hk_cyberpunk::high_value_loot_anchors()
                    .iter()
                    .map(|a| a.pos)
                    .collect::<Vec<_>>(),
                [ex[0].pos, ex[1].pos, ex[2].pos],
            )
        } else {
            let mut a = map.bot_waypoints.clone();
            a.push(map.bomb_sites[0]);
            a.push(map.bomb_sites[1]);
            a.push(map.spawn_t);
            (a, [map.spawn_t, map.bomb_sites[0], map.bomb_sites[1]])
        };

        self.raid_container_anchors = anchors.clone();
        self.raid_extract_positions = extract_positions;
        let mut raid = RaidState::new(self.raid_squad_size, self.raid_seed, anchors.len());
        raid.place_squad(spawn);
        if self.raid_debug_open {
            raid.extraction.time_left = crate::modes::RAID_EXTRACT_OPEN_SECS - 10.0;
        }

        self.player.respawn(spawn);
        self.player.money = 0;
        self.player.slots = [
            Some(WeaponInstance::new(WeaponKind::Ak47)),
            Some(WeaponInstance::new(WeaponKind::Deagle)),
            Some(WeaponInstance::new(WeaponKind::RocketLauncher)),
            Some(WeaponInstance::new(WeaponKind::HeGrenade)),
        ];
        self.player.active_slot = 0;
        self.player.scoped = false;
        self.player.kills = 0;
        self.player.deaths = 0;
        raid.gear_value = self
            .player
            .slots
            .iter()
            .flatten()
            .map(|w| w.kind.spec().cost)
            .sum::<i32>()
            + 1650;
        self.match_state.buy_menu_open = false;
        self.match_state.phase = RoundPhase::Live;
        self.match_state.killfeed.clear();
        self.match_state.timer = raid.time_left;
        self.match_state.status_banner = String::from("RAID LIVE - LOOT AND REACH EXTRACTION");
        self.raid = Some(raid);
        self.raid_settled = false;
        self.raid_smoke_accum = 0.0;
        self.raid_stash_credits = self.raid_stash.load().credits;
        self.ballistics.bullets.clear();
        self.explosives.planted_c4 = None;
        self.spawn_raid_bots();
    }

    /// Places the four raid hostiles: two grunts plus a Cyber-SWAT and a Triad
    /// Enforcer boss squad, each with a distinct tactical role.
    pub(crate) fn spawn_raid_bots(&mut self) {
        let Some(map) = self.map.as_ref() else { return };
        let player_pos = self.player.controller.pos;
        let mut spots: Vec<Vec3> = map.bot_waypoints.clone();
        spots.sort_by(|a, b| {
            b.distance_squared(player_pos)
                .total_cmp(&a.distance_squared(player_pos))
        });
        let squad = [
            (
                "CYBER GRUNT",
                BotProfile::Assault,
                Team::T,
                SquadRole::Leader,
                Vec3::new(0.85, 0.95, 1.1),
                1.0,
            ),
            (
                "TRIAD RUNNER",
                BotProfile::Runner,
                Team::T,
                SquadRole::Flanker,
                Vec3::new(0.55, 1.0, 0.65),
                0.93,
            ),
            (
                "CYBER-SWAT",
                BotProfile::CyberSwat,
                Team::T,
                SquadRole::Leader,
                Vec3::new(0.35, 0.75, 1.35),
                1.1,
            ),
            (
                "TRIAD ENFORCER",
                BotProfile::TriadEnforcer,
                Team::T,
                SquadRole::Suppressor,
                Vec3::new(1.25, 0.55, 0.35),
                1.15,
            ),
        ];
        for (i, (name, profile, team, role, tint, scale)) in squad.iter().enumerate() {
            let pos = spots
                .get(i % spots.len().max(1))
                .copied()
                .unwrap_or(player_pos + Vec3::new(12.0, 0.0, 12.0));
            if let Some(bot) = self.bots.get_mut(i) {
                bot.respawn(&mut self.physics, pos);
                bot.name = (*name).to_string();
                bot.team = *team;
                bot.profile = *profile;
                bot.weapon = profile.default_weapon();
                bot.role = *role;
                bot.hp = profile.max_hp();
                bot.max_hp = profile.max_hp();
                bot.armor = profile.armor();
                bot.has_helmet = true;
                bot.body_scale = *scale;
                bot.tint = *tint;
                bot.fire_cooldown = 1.2 + i as f32 * 0.35;
                bot.alert = crate::bots::AlertState::Patrol;
                bot.sync_colliders(&mut self.physics);
            }
        }
    }

    pub(crate) fn restart_raid(&mut self) {
        let seed = self.raid_seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        self.raid_seed = seed;
        self.start_raid();
    }

    /// [E] searches the closest unsearched raid container within 3 m.
    pub(crate) fn search_raid_container(&mut self) {
        let pos = self.player.controller.pos;
        let Some(raid) = self.raid.as_mut() else {
            return;
        };
        let Some(id) = raid.nearest_unsearched(pos, &self.raid_container_anchors) else {
            return;
        };
        let found = raid.search_container(id);
        if found.is_empty() {
            return;
        }
        let names: Vec<&str> = found.iter().map(|i| i.label()).collect();
        for item in &found {
            if let Some(mod_kind) = item.mod_kind() {
                if let Some(w) = self.player.slots[0].as_mut() {
                    w.install_mod(mod_kind);
                }
            }
        }
        self.match_state
            .killfeed
            .push((format!("LOOT: {}", names.join(", ")), 4.0));
        self.match_state.status_banner = format!("SEARCHED - {} ITEMS", found.len());
        self.audio.play_2d(SoundId::CasingBounce, -8.0);
    }

    pub(crate) fn spawn_hunt_target(
        &mut self,
        index: usize,
        kind: HuntTargetKind,
        waypoints: &[Vec3],
    ) {
        let player_pos = self.player.controller.pos;
        let pos = waypoints
            .iter()
            .copied()
            .max_by(|a, b| {
                a.distance_squared(player_pos)
                    .total_cmp(&b.distance_squared(player_pos))
            })
            .unwrap_or(player_pos + Vec3::new(14.0, 0.0, 14.0));
        let spec = kind.spec();
        let (profile, scale, tint) = match kind {
            HuntTargetKind::Runner => (BotProfile::Runner, 0.92, Vec3::new(0.55, 1.0, 0.65)),
            HuntTargetKind::Juggernaut => {
                (BotProfile::Juggernaut, 1.18, Vec3::new(1.0, 0.62, 0.35))
            }
            HuntTargetKind::Sniper => (BotProfile::Sniper, 1.0, Vec3::new(0.78, 0.58, 1.0)),
        };
        if let Some(bot) = self.bots.get_mut(index) {
            bot.respawn(&mut self.physics, pos);
            bot.name = kind.display_name().to_string();
            bot.profile = profile;
            bot.weapon = spec.weapon;
            bot.hp = spec.hp;
            bot.max_hp = spec.hp;
            bot.armor = spec.armor;
            bot.has_helmet = spec.helmet;
            bot.body_scale = scale;
            bot.tint = tint;
            bot.fire_cooldown = 0.9;
            bot.aim_blend = 0.0;
            if !waypoints.is_empty() {
                bot.waypoint_idx = (index * 3) % waypoints.len();
            }
            bot.sync_colliders(&mut self.physics);
        }
    }

    pub(crate) fn apply_hunt_event(&mut self, event: HuntEvent) {
        match event {
            HuntEvent::TargetSpawned { stage, kind } => {
                let waypoints = self
                    .map
                    .as_ref()
                    .map(|m| m.bot_waypoints.clone())
                    .unwrap_or_default();
                self.spawn_hunt_target(stage, kind, &waypoints);
                self.match_state.killfeed.push((
                    format!("TARGET {}: {}", stage + 1, kind.display_name()),
                    4.0,
                ));
                self.match_state.status_banner =
                    format!("TARGET {}/3: {}", stage + 1, kind.display_name());
            }
            HuntEvent::TargetKilled {
                kind,
                bounty,
                heal,
                next,
                ..
            } => {
                self.player.money = (self.player.money + bounty).min(16000);
                self.player.heal(heal);
                self.match_state
                    .killfeed
                    .push((format!("{} DOWN  +${bounty}", kind.display_name()), 5.0));
                if next.is_some() {
                    self.match_state.status_banner = format!(
                        "{} DOWN - NEXT TARGET IN {:.0}s",
                        kind.display_name(),
                        HUNT_STAGE_BREAK_SECS
                    );
                } else {
                    self.match_state.phase = RoundPhase::RoundEnd;
                    self.match_state.status_banner =
                        String::from("HUNT COMPLETE - ALL TARGETS ELIMINATED [F5] RETRY");
                }
            }
            HuntEvent::Defeat { reason } => {
                self.match_state.phase = RoundPhase::RoundEnd;
                if reason == crate::modes::HuntDefeatReason::PlayerDied {
                    self.player.deaths = self.player.deaths.saturating_add(1);
                }
                self.match_state.status_banner = match reason {
                    crate::modes::HuntDefeatReason::PlayerDied => {
                        String::from("HUNT FAILED - YOU DIED [F5] RETRY")
                    }
                    crate::modes::HuntDefeatReason::TimeExpired => {
                        String::from("HUNT FAILED - CONTRACT CLOCK EXPIRED [F5] RETRY")
                    }
                };
            }
        }
    }

    /// Advances HUNT kill attribution, one-life rules, intermissions, and the clock.
    pub(crate) fn step_hunt_rules(&mut self, dt: f32, bots_alive_before: &[bool]) {
        let mut target_killed = false;
        if let Some(hunt) = self.mode_state.hunt() {
            if hunt.phase == HuntPhase::Hunting {
                let idx = hunt.stage;
                let was_alive = bots_alive_before.get(idx).copied().unwrap_or(false);
                let now_alive = self.bots.get(idx).is_some_and(|b| b.alive);
                target_killed = was_alive && !now_alive;
            }
        }
        if target_killed {
            if let Some(event) = self
                .mode_state
                .hunt_mut()
                .and_then(|h| h.on_target_killed())
            {
                self.apply_hunt_event(event);
            }
        }
        if self.player.hp <= 0.0 {
            if let Some(event) = self
                .mode_state
                .hunt_mut()
                .and_then(|h| h.on_player_killed())
            {
                self.apply_hunt_event(event);
            }
        }
        let mode_events = self.mode_state.tick(dt);
        for event in mode_events {
            if let crate::modes::ModeEvent::Hunt(event) = event {
                self.apply_hunt_event(event);
            }
        }
        if let Some(hunt) = self.mode_state.hunt_mut() {
            if hunt.phase == HuntPhase::Hunting {
                if let Some(bot) = self.bots.get(hunt.stage) {
                    hunt.record_target_hp(bot.hp);
                }
            }
            self.match_state.timer = hunt.time_left;
            if hunt.phase.is_terminal() {
                self.match_state.phase = RoundPhase::RoundEnd;
            }
        }
    }

    pub(crate) fn connect_to_lobby(&mut self) {
        let name = self.lobby_username.trim().to_string();
        if self.lobby_code.trim().is_empty() {
            let mut rng = rand::rng();
            self.lobby_code = format!("{:04}", rng.random_range(1000..=9999u32));
        }
        let code = self.lobby_code.trim().to_string();
        if name.is_empty() {
            self.lobby_status = "ERROR: USERNAME IS REQUIRED".into();
            return;
        }
        if code.len() != 4 || !code.chars().all(|c| c.is_ascii_digit()) {
            self.lobby_status = "ERROR: LOBBY ID MUST BE 4 DIGITS".into();
            return;
        }
        let Some(ch) = self.selected_char else {
            self.lobby_status = "ERROR: CHOOSE A CHARACTER [1]-[7]".into();
            return;
        };
        if let Some(mut old) = self.net.take() {
            old.disconnect();
        }
        self.net_mode = None;
        self.net_mode_state = None;
        let ids: Vec<u32> = self.remotes.keys().copied().collect();
        for id in ids {
            remove_remote_player(&mut self.physics, &mut self.remotes, id);
        }
        self.lobby_status = format!("CONNECTING TO LOBBY #{code}...");
        self.net = Some(if self.lobby_raid {
            NetClient::connect_raid(&self.sfu_url, &code, &name, ch)
        } else {
            NetClient::connect(&self.sfu_url, &code, &name, ch, self.lobby_mode)
        });
    }

    /// One focus value for the event and polled M/Z paths.
    ///
    /// A modal that is not the map or the lobby (pause, journal, buy menu,
    /// editor, main menu) defers the press, so `M`/`Z` can never fire behind an
    /// overlay.
    pub(crate) fn map_focus(&self) -> hud_view::MapFocus {
        if self.minimap_full {
            hud_view::MapFocus::Map
        } else if self.lobby_open {
            // Both fields are text editors (the room code, then the name after
            // Tab), so `z` and `m` belong to whichever one is focused; only
            // Escape leaves the layer.  The name field used to map to `Lobby`,
            // whose `z` closed the lobby mid-name.
            hud_view::lobby_focus(if self.lobby_focus_code {
                hud_view::LobbyField::Code
            } else {
                hud_view::LobbyField::Name
            })
        } else if self.menu.is_open() {
            hud_view::MapFocus::Menu
        } else if self.inventory.is_open() {
            // v0.2.13 item 3: the inventory panel owns the keyboard; `M`/`Z` and
            // the lobby text reducers all defer behind it.
            hud_view::MapFocus::Inventory
        } else if self.pause_open {
            hud_view::MapFocus::Pause
        } else if self.gta_journal_open {
            hud_view::MapFocus::Journal
        } else if self.match_state.buy_menu_open {
            hud_view::MapFocus::BuyMenu
        } else if self.editor_is_active() {
            hud_view::MapFocus::Editor
        } else {
            hud_view::MapFocus::Play
        }
    }

    /// Applies one reducer action. The event and polled paths share it, so a
    /// physical press produces at most one transition.
    pub(crate) fn apply_map_action(&mut self, action: hud_view::MapAction) {
        match action {
            hud_view::MapAction::OpenMap => {
                self.minimap_full = true;
                self.map_pan_offset = glam::Vec2::ZERO;
                self.map_dragging = false;
                self.lobby_open = false;
                self.match_state.buy_menu_open = false;
                self.gta_journal_open = false;
                self.pause_open = false;
                self.toggle_cursor_lock(false);
            }
            hud_view::MapAction::CloseMap => {
                self.minimap_full = false;
                self.map_dragging = false;
                self.toggle_cursor_lock(true);
            }
            hud_view::MapAction::OpenLobby => {
                self.lobby_open = true;
                self.minimap_full = false;
                self.match_state.buy_menu_open = false;
                self.toggle_cursor_lock(false);
            }
            hud_view::MapAction::CloseLobby => {
                self.lobby_open = false;
                self.toggle_cursor_lock(true);
            }
            hud_view::MapAction::Defer => {}
        }
    }

    /// Opens/closes the wearable inventory panel (v0.2.13 item 3).
    ///
    /// It is a modal layer like the pause overlay: the simulation freezes and the
    /// cursor is released so the rows can be clicked. Opening it closes every
    /// other overlay, so two modals can never fight over the keyboard.
    pub(crate) fn apply_inventory_action(&mut self, action: hud_view::InventoryAction) {
        match action {
            hud_view::InventoryAction::Open => {
                self.inventory.open();
                self.minimap_full = false;
                self.lobby_open = false;
                self.pause_open = false;
                self.gta_journal_open = false;
                self.match_state.buy_menu_open = false;
                self.toggle_cursor_lock(false);
                println!(
                    "[inventory] open head={} back={}",
                    self.inventory.equipped_head().label(),
                    self.inventory.equipped_back().label()
                );
            }
            hud_view::InventoryAction::Close => {
                self.inventory.close();
                self.toggle_cursor_lock(true);
            }
            hud_view::InventoryAction::Defer => {}
        }
    }

    /// Equips/unequips the row under the cursor (or `index`) and re-dresses the
    /// character through the normal appearance commit, so the attachment meshes,
    /// the peers and the profile all follow the panel.
    pub(crate) fn toggle_inventory_row(&mut self, index: usize) {
        if !self.inventory.toggle_at(index) {
            return;
        }
        self.inventory.apply(&mut self.player_appearance);
        self.commit_player_appearance("inventory");
    }

    pub(crate) fn toggle_building_labels(&mut self) {
        self.building_labels_on = !self.building_labels_on;
        if self.building_labels_on {
            self.building_labels.get_or_insert_with(|| {
                let labels = crate::city_chunks::building_labels::collect_active();
                crate::city_chunks::building_labels::log_list(&labels);
                labels
            });
        }
    }

    /// True while a text field owns the keyboard (lobby room code / name,
    /// splash menu) or a modal that must not leak input is open. `N` must not
    /// toggle the layer from any of them.
    pub(crate) fn label_text_focus(&self) -> bool {
        self.lobby_open
            || self.menu.is_open()
            || self.gta_journal_open
            || self.match_state.buy_menu_open
            || self.editor_is_active()
    }
}
