//! Part of `GameApp` (split from `main.rs` so swarm agents can work in parallel).

use super::super::*;

impl GameApp {
    pub(crate) fn handle_hotkeys(&mut self) {
        if self.menu.is_open() {
            return;
        }
        // v0.2.12: [M] opens the centered city map, [Z] the multiplayer lobby.
        // The event path and this polled path call the same reducer, so one
        // physical press produces at most one transition.
        let map_focus = self.map_focus();
        let map_action =
            hud_view::poll_map_hotkeys(&self.input, map_focus, self.mode() != GameMode::Hunt);
        if map_action != hud_view::MapAction::Defer {
            self.apply_map_action(map_action);
            return;
        }
        // v0.2.13 item 3: `[I]` opens/closes the wearable inventory panel. The
        // reducer only acts in Play / Inventory focus, so it never shadows the
        // map, the lobby or the text fields.
        let inventory_action = hud_view::poll_inventory_hotkey(&self.input, map_focus);
        if inventory_action != hud_view::InventoryAction::Defer {
            self.apply_inventory_action(inventory_action);
            return;
        }
        if self.inventory.is_open() {
            // Panel keys: arrows move, Enter/Space toggles the row.
            if self.input.was_key_pressed(KeyCode::ArrowUp) {
                self.inventory.move_cursor(-1);
            } else if self.input.was_key_pressed(KeyCode::ArrowDown) {
                self.inventory.move_cursor(1);
            } else if self.input.was_key_pressed(KeyCode::Enter)
                || self.input.was_key_pressed(KeyCode::NumpadEnter)
                || self.input.was_key_pressed(KeyCode::Space)
            {
                let cursor = self.inventory.cursor();
                self.toggle_inventory_row(cursor);
            }
            return;
        }
        if self.minimap_full {
            let pan_step = 75.0 / self.map_zoom.max(1.0);
            if self.input.was_key_pressed(KeyCode::Equal)
                || self.input.was_key_pressed(KeyCode::NumpadAdd)
            {
                self.map_zoom = (self.map_zoom * 1.25).clamp(1.0, 10.0);
            }
            if self.input.was_key_pressed(KeyCode::Minus)
                || self.input.was_key_pressed(KeyCode::NumpadSubtract)
            {
                self.map_zoom = (self.map_zoom / 1.25).clamp(1.0, 10.0);
            }
            if self.input.was_key_pressed(KeyCode::KeyC)
                || self.input.was_key_pressed(KeyCode::Space)
            {
                self.map_pan_offset = glam::Vec2::ZERO;
            }
            if self.input.was_key_pressed(KeyCode::KeyW)
                || self.input.was_key_pressed(KeyCode::ArrowUp)
            {
                self.map_pan_offset.y -= pan_step;
            }
            if self.input.was_key_pressed(KeyCode::KeyS)
                || self.input.was_key_pressed(KeyCode::ArrowDown)
            {
                self.map_pan_offset.y += pan_step;
            }
            if self.input.was_key_pressed(KeyCode::KeyA)
                || self.input.was_key_pressed(KeyCode::ArrowLeft)
            {
                self.map_pan_offset.x -= pan_step;
            }
            if self.input.was_key_pressed(KeyCode::KeyD)
                || self.input.was_key_pressed(KeyCode::ArrowRight)
            {
                self.map_pan_offset.x += pan_step;
            }
            return;
        }
        if self.lobby_open {
            // Lobby outfit editing (the row under the character cards prints the
            // same keys): `[C]` colourway, `[H]` headwear, `[B]` back gear.
            if self.input.was_key_pressed(KeyCode::KeyC) {
                self.cycle_player_outfit();
            }
            if self.input.was_key_pressed(KeyCode::KeyH) {
                self.cycle_player_headwear();
            }
            if self.input.was_key_pressed(KeyCode::KeyB) {
                self.cycle_player_back_gear();
            }
            return;
        }
        // v0.2.13 W7: `[N]` toggles the debug building-number layer. It sits
        // before the pause branch so it survives that overlay (the state is
        // kept, not reset), and the focus gate keeps it from firing while a
        // text field or a non-pause modal owns the keyboard.
        if crate::city_chunks::building_labels::toggle_pressed(
            self.input.was_key_pressed(KeyCode::KeyN),
            self.label_text_focus(),
        ) {
            self.toggle_building_labels();
        }
        // Esc opens the pause overlay; it is the only in-game modal besides the
        // lobby and it owns the quality row. F4 is left to the lobby below.
        if self.input.was_key_pressed(KeyCode::Escape) {
            if self.gta_journal_open {
                // Esc closes the journal before it reaches the pause menu.
                self.gta_journal_open = false;
                return;
            }
            if self.match_state.buy_menu_open {
                // Preserve the old buy-menu cursor toggle.
                self.toggle_cursor_lock(!self.input.cursor_locked);
            } else {
                self.pause_open = !self.pause_open;
                self.pause_menu.reset();
                self.toggle_cursor_lock(!self.pause_open);
            }
            return;
        }
        if self.pause_open {
            let nav = if self.input.was_key_pressed(KeyCode::ArrowUp) {
                Some(MenuNav::Up)
            } else if self.input.was_key_pressed(KeyCode::ArrowDown) {
                Some(MenuNav::Down)
            } else if self.input.was_key_pressed(KeyCode::ArrowLeft) {
                Some(MenuNav::Left)
            } else if self.input.was_key_pressed(KeyCode::ArrowRight) {
                Some(MenuNav::Right)
            } else if self.input.was_key_pressed(KeyCode::Enter)
                || self.input.was_key_pressed(KeyCode::NumpadEnter)
            {
                Some(MenuNav::Confirm)
            } else if self.input.was_key_pressed(KeyCode::KeyQ) {
                Some(MenuNav::Back)
            } else if self.input.was_key_pressed(KeyCode::F4) {
                self.settings.quality = self.settings.quality.next();
                self.settings.fxaa_enabled = self.settings.quality.settings().fxaa;
                self.apply_quality_from_settings();
                None
            } else {
                None
            };
            if let Some(nav) = nav {
                let before = self.settings.quality;
                let action = self.pause_menu.handle(nav, &mut self.settings);
                if self.settings.quality != before {
                    self.apply_quality_from_settings();
                }
                match action {
                    PauseAction::Resume => {
                        self.pause_open = false;
                        self.toggle_cursor_lock(true);
                    }
                    PauseAction::MainMenu => {
                        self.flush_gta_profile();
                        if let Some(mut net) = self.net.take() {
                            net.disconnect();
                        }
                        self.net_mode = None;
                        self.net_mode_state = None;
                        let remote_ids: Vec<u32> = self.remotes.keys().copied().collect();
                        for id in remote_ids {
                            remove_remote_player(&mut self.physics, &mut self.remotes, id);
                        }
                        self.pause_open = false;
                        self.minimap_full = false;
                        self.lobby_open = false;
                        self.inventory.close();
                        self.gta_journal_open = false;
                        self.match_state.buy_menu_open = false;
                        self.gunship.disengage();
                        self.fresh_start_after_menu = true;
                        self.menu.open_at(SplashScreen::Main);
                        self.toggle_cursor_lock(false);
                    }
                    PauseAction::Quit => {
                        self.flush_gta_profile();
                        self.exit_requested = true;
                        self.toggle_cursor_lock(false);
                    }
                    PauseAction::None => {}
                }
            }
            return;
        }
        if self.mode_state.mode() == GameMode::Gta {
            if self.input.was_key_pressed(KeyCode::KeyP) {
                self.audio.radio_toggle_pause();
                return;
            }
            if self.input.was_key_pressed(KeyCode::F9) {
                self.audio.radio_previous();
                return;
            }
            if self.input.was_key_pressed(KeyCode::F10) {
                self.audio.radio_next();
                return;
            }
            // v0.2.14: U lifts the gunship drone over the street ahead. The
            // body stays standing; movement input is suspended while it flies.
            if self.input.was_key_pressed(KeyCode::KeyU) && self.input.cursor_locked {
                self.toggle_gunship();
                return;
            }
            // Fixer journal overlay [J] / Esc-close, plus the journal's own
            // accept and abandon keys. Kept ahead of the combat hotkeys so the
            // modal never leaks input into the world.
            if self.input.was_key_pressed(KeyCode::KeyJ) {
                self.gta_journal_open = !self.gta_journal_open;
                if !self.gta_journal_open {
                    self.gta_prompt = None;
                }
                return;
            }
            if self.gta_journal_open {
                if self.input.was_key_pressed(KeyCode::ArrowUp)
                    || self.input.was_key_pressed(KeyCode::KeyW)
                {
                    self.gta_journal_index = (self.gta_journal_index + 3) % 4;
                } else if self.input.was_key_pressed(KeyCode::ArrowDown)
                    || self.input.was_key_pressed(KeyCode::KeyS)
                {
                    self.gta_journal_index = (self.gta_journal_index + 1) % 4;
                } else if self.input.was_key_pressed(KeyCode::Enter)
                    || self.input.was_key_pressed(KeyCode::NumpadEnter)
                {
                    if let Some(mission) = fixer_id_for_index(self.gta_journal_index) {
                        self.gta_accept_mission(mission);
                    }
                } else if self.input.was_key_pressed(KeyCode::KeyX) {
                    self.gta_abandon_mission();
                }
                return;
            }
            if self.input.was_key_pressed(KeyCode::KeyE) {
                // Board or exit a stopped Line 1 subway train when on a platform / riding.
                if let Some(subway) = self.subway.as_mut()
                    && let Some((new_pos, msg)) = subway.try_toggle_ride(self.player.controller.pos)
                {
                    self.player.controller.pos = new_pos;
                    self.player.controller.vel = Vec3::ZERO;
                    self.player.controller.grounded = true;
                    println!("[subway-line1] {msg}");
                    return;
                }
                // E is the interact key, but a car within reach wins so the
                // GTA prompt never swallows the drive action. F stays an alias.
                if self.try_vehicle_toggle() {
                    return;
                }
                self.gta_interact();
                return;
            }
            if self.input.was_key_pressed(KeyCode::KeyX) {
                self.gta_abandon_mission();
                return;
            }
        }
        if self.input.was_key_pressed(KeyCode::F5) && self.mode() == GameMode::Hunt {
            self.match_state.buy_menu_open = false;
            self.restart_hunt();
            return;
        }
        if self.input.was_key_pressed(KeyCode::F6) {
            self.match_state.buy_menu_open = false;
            self.restart_raid();
            return;
        }
        if self.input.was_key_pressed(KeyCode::KeyB) {
            if self.raid.is_some() {
                if let Some(w) = self.player.active_weapon_mut() {
                    w.cycle_fire_mode();
                }
            } else {
                self.match_state.buy_menu_open = !self.match_state.buy_menu_open;
                self.toggle_cursor_lock(!self.match_state.buy_menu_open);
            }
        }
        if self.input.is_key_down(KeyCode::AltLeft) && self.input.was_key_pressed(KeyCode::KeyT) {
            if let Some(w) = self.player.active_weapon_mut() {
                w.inspect_mag();
            }
        }
        if self.input.was_key_pressed(KeyCode::Digit5) {
            if self.player.use_bandage() == crate::player::MedResult::Bandaged {
                self.player.combat_timer = 1.0;
                self.audio.play_2d(SoundId::MedWrap, -5.0);
            }
        }
        if self.input.was_key_pressed(KeyCode::Digit6) {
            if self.player.use_splint() == crate::player::MedResult::Splinted {
                self.player.combat_timer = 1.0;
                self.audio.play_2d(SoundId::Splint, -4.0);
            }
        }
        if self.input.was_key_pressed(KeyCode::KeyE) && self.raid.is_some() {
            self.search_raid_container();
        }
        // F4 cycles the live quality preset in-game. The lobby keeps F4 for its
        // room-mode selector (handled before input reaches this function).
        if self.input.was_key_pressed(KeyCode::F4) {
            self.settings.quality = self.settings.quality.next();
            self.settings.fxaa_enabled = self.settings.quality.settings().fxaa;
            self.apply_quality_from_settings();
        }
        // v0.2.3 F: enter the nearest drivable car / exit the driven one. When
        // neither applies, F stays the flashlight toggle below.
        let vehicle_key = self.input.was_key_pressed(KeyCode::KeyF) && self.try_vehicle_toggle();
        if let Some(r) = &mut self.renderer {
            if self.input.was_key_pressed(KeyCode::F1) {
                self.match_state.auto_daylight = false;
                r.weather.time_of_day = (r.weather.time_of_day + 3.0).rem_euclid(24.0);
            }
            // F2 cycles the weather regime: snow -> HK monsoon rain -> clear.
            if self.input.was_key_pressed(KeyCode::F2) {
                r.weather.cycle_mode();
            }
            if self.input.was_key_pressed(KeyCode::F3) {
                r.post.fxaa_enabled = !r.post.fxaa_enabled;
            }
            // F7 toggles the 90s arcade pixel path on either map.
            if self.input.was_key_pressed(KeyCode::F7) {
                self.retro = !self.retro;
                r.set_retro(self.retro);
                self.match_state.status_banner = if self.retro {
                    String::from("RETRO MODE ON - 480x270 256 COLOURS")
                } else {
                    String::from("RETRO MODE OFF")
                };
            }
            // L cycles the tactical laser (off -> visible -> IR), F toggles the
            // flashlight, K cycles the night-ops overlay (normal -> NVG -> thermal).
            // N is the v0.2.13 building-number debug layer instead.
            if self.input.was_key_pressed(KeyCode::KeyL) {
                self.laser_mode = (self.laser_mode + 1) % 3;
            }
            if !vehicle_key && self.input.was_key_pressed(KeyCode::KeyF) {
                self.flashlight_on = !self.flashlight_on;
            }
            if self.input.was_key_pressed(KeyCode::KeyK) {
                self.view_mode = self.view_mode.next();
            }
        }

        if self.match_state.buy_menu_open {
            let purchases = [
                (KeyCode::Digit1, WeaponKind::Ak47, 0),
                (KeyCode::Digit2, WeaponKind::M4A4, 0),
                (KeyCode::Digit3, WeaponKind::Awp, 0),
                (KeyCode::Digit4, WeaponKind::Deagle, 1),
                (KeyCode::Digit5, WeaponKind::HeGrenade, 3),
                (KeyCode::Digit6, WeaponKind::SmokeGrenade, 3),
                (KeyCode::Digit7, WeaponKind::Flashbang, 3),
                (KeyCode::Digit8, WeaponKind::Mp9, 0),
                (KeyCode::Digit9, WeaponKind::Shotgun, 0),
            ];
            for (key, kind, slot) in purchases {
                if self.input.was_key_pressed(key) {
                    let cost = kind.spec().cost;
                    if self.player.money >= cost {
                        self.player.money -= cost;
                        self.player.slots[slot] = Some(WeaponInstance::new(kind));
                        self.player.active_slot = slot;
                        self.match_state.buy_menu_open = false;
                        self.toggle_cursor_lock(true);
                    }
                }
            }
            return;
        }

        let pressed_slot = if self.input.was_key_pressed(KeyCode::Digit1) {
            Some(0)
        } else if self.input.was_key_pressed(KeyCode::Digit2) {
            Some(1)
        } else if self.input.was_key_pressed(KeyCode::Digit3) {
            Some(2)
        } else if self.input.was_key_pressed(KeyCode::Digit4) {
            Some(3)
        } else {
            None
        };
        if let Some(slot) = pressed_slot {
            // Pressing the already-equipped slot unequips it into bare-hands walk mode.
            if self.player.active_slot == slot {
                self.player.active_slot = usize::MAX;
                self.player.aiming = false;
            } else {
                self.player.active_slot = slot;
            }
            self.player.scoped = false;
        }
        if self.input.was_key_pressed(KeyCode::KeyG)
            && (self.mode_state.mode() != GameMode::Hunt || self.player.slots[3].is_some())
        {
            let next = match self.player.slots[3].as_ref().map(|w| w.kind) {
                Some(WeaponKind::HeGrenade) => WeaponKind::SmokeGrenade,
                Some(WeaponKind::SmokeGrenade) => WeaponKind::Flashbang,
                _ => WeaponKind::HeGrenade,
            };
            self.player.slots[3] = Some(WeaponInstance::new(next));
            self.player.active_slot = 3;
        }
        if self.input.was_key_pressed(KeyCode::KeyE)
            && self.mode_state.mode() == GameMode::BombDefusal
        {
            if let Some(map) = &self.map {
                let p = self.player.controller.pos;
                if map.bomb_sites.iter().any(|s| s.distance(p) < 5.5) {
                    self.explosives.plant_c4(p);
                }
            }
        }
        if self.input.was_key_pressed(KeyCode::KeyR) {
            if let Some(w) = self.player.active_weapon_mut() {
                if w.jammed {
                    w.start_jam_clear();
                    self.audio.play_2d(SoundId::DryFire, -4.0);
                } else {
                    if w.start_reload() {
                        self.audio.play_2d(SoundId::MagRelease, -6.0);
                    }
                }
            }
        }
        if self.input.was_key_pressed(KeyCode::KeyV) {
            self.player.camera_mode = self.player.camera_mode.next();
            if self.player.camera_mode != CameraMode::FirstPerson {
                self.player.scoped = false;
            }
        }
        if self.input.was_mouse_pressed(MouseButton::Right)
            && self.player.camera_mode == CameraMode::FirstPerson
        {
            if let Some(w) = self.player.active_weapon() {
                if w.kind.spec().scoped_fov.is_some() {
                    self.player.scoped = !self.player.scoped;
                }
            }
        }
    }
}
