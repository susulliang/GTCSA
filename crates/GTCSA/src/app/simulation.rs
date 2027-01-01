//! Part of `GameApp` (split from `main.rs` so swarm agents can work in parallel).

use super::super::*;

impl GameApp {
    pub(crate) fn step_simulation(&mut self, dt: f32) {
        // The splash menu is modal: freeze gameplay/network simulation (the
        // world is still rendered behind it) until a mode is chosen.
        if self.menu.is_open() {
            self.input.mouse_delta = (0.0, 0.0);
            self.queued_fire_click = false;
            return;
        }
        let (Some(_map), Some(renderer)) = (&self.map, &mut self.renderer) else {
            return;
        };

        // Always poll SFU network even while M menu is open so Enter -> Connected closes the menu immediately
        let mut lock_cursor_on_join = false;
        let mut join_gta_room = false;
        let gta_room = self.mode_state.mode() == GameMode::Gta;
        let my_net_id = self.net.as_ref().map_or(0, |net| net.my_id);
        if let Some(nc) = &mut self.net {
            let events = nc.poll();
            for ev in events {
                match ev {
                    NetInbound::Connected {
                        my_id,
                        lobby,
                        peers,
                        protocol,
                        mode,
                        mode_state,
                        raid_session,
                        stash,
                        server_time,
                        ..
                    } => {
                        self.net_mode = mode;
                        self.net_mode_state = mode_state;
                        // Sequence numbers restart per room, so drop the old
                        // watermark before applying this room's gta_state.
                        self.net_gta_seq = 0;
                        self.lobby_status = match &self.net_mode {
                            Some(cfg) => format!(
                                "JOINED LOBBY #{lobby} (ID {my_id}) {} v{protocol} {}/{}",
                                cfg.label, cfg.player_count, cfg.max_players
                            ),
                            None => format!("JOINED LOBBY #{lobby} (ID {my_id}) v{protocol}"),
                        };
                        self.lobby_open = false;
                        lock_cursor_on_join = true;
                        // Adopt the room mode as the local rule state so the same
                        // rules that publish mode_state also run locally.
                        if let Some(gm) = self.net_mode.as_ref().and_then(|cfg| cfg.game_mode()) {
                            if matches!(gm, GameMode::GunRace | GameMode::CoopSiege) {
                                let mut ids = vec![my_id];
                                ids.extend(peers.iter().map(|p| p.id));
                                self.mode_state = ModeState::new(gm, &ids);
                            } else if gm == GameMode::Gta {
                                // Joining a GTA room boots the open-city sandbox,
                                // never a raid or a deathmatch clock.
                                join_gta_room = true;
                                self.raid = None;
                            }
                        }
                        self.match_state.phase = RoundPhase::Live;
                        self.match_state.timer = 600.0;
                        // RAID rooms: seed the shared 25 min clock from the
                        // server-anchored session so late joiners line up.
                        if let Some(session) = &raid_session {
                            let now = server_time.max(session.server_time);
                            let left = session.time_left_secs(now);
                            self.match_state.timer = left;
                            self.lobby_status = format!(
                                "JOINED RAID #{lobby} (ID {my_id}) v{protocol} EXTRACT IN {:02}:{:02}",
                                (left as u32) / 60,
                                (left as u32) % 60
                            );
                        }
                        if let Some(stash) = &stash {
                            self.lobby_status =
                                format!("{} | STASH {} CR", self.lobby_status, stash.credits);
                        }
                        self.mp_respawn_timer = 0.0;
                        self.player.kills = 0;
                        self.player.deaths = 0;
                        for bot in &mut self.bots {
                            bot.alive = false;
                            bot.sync_colliders(&mut self.physics);
                        }
                        if let Some(tpls) = &self.char_templates {
                            for p in peers {
                                let ch = CharacterChoice::from_str(&p.character);
                                let rp = RemotePlayer::spawn(
                                    &mut self.physics,
                                    renderer,
                                    tpls,
                                    p.id,
                                    p.name,
                                    ch,
                                    p.state,
                                );
                                self.remotes.insert(p.id, rp);
                            }
                        }
                    }
                    NetInbound::PeerJoin {
                        id,
                        name,
                        character,
                        appearance,
                    } => {
                        self.match_state.killfeed.push((
                            format!("{} JOINED ({})", name, character.display_name()),
                            4.0,
                        ));
                        if let Some(tpls) = &self.char_templates {
                            let mut rp = RemotePlayer::spawn(
                                &mut self.physics,
                                renderer,
                                tpls,
                                id,
                                name,
                                character,
                                None,
                            );
                            rp.appearance = appearance;
                            self.remotes.insert(id, rp);
                        }
                    }
                    NetInbound::PeerLeave { id } => {
                        if let Some(rp) = self.remotes.get(&id) {
                            self.match_state
                                .killfeed
                                .push((format!("{} LEFT", rp.name), 4.0));
                        }
                        remove_remote_player(&mut self.physics, &mut self.remotes, id);
                    }
                    NetInbound::CharSelect {
                        id,
                        character,
                        appearance,
                    } => {
                        if let (Some(rp), Some(tpls)) =
                            (self.remotes.get_mut(&id), &self.char_templates)
                        {
                            rp.set_character(renderer, tpls, character);
                            rp.appearance = appearance;
                        }
                    }
                    NetInbound::State {
                        id,
                        name,
                        character,
                        state,
                    } => {
                        if let Some(rp) = self.remotes.get_mut(&id) {
                            rp.apply_state(&state);
                            if let Some(tpls) = &self.char_templates {
                                rp.set_character(renderer, tpls, character);
                            }
                        } else if let Some(tpls) = &self.char_templates {
                            let rp = RemotePlayer::spawn(
                                &mut self.physics,
                                renderer,
                                tpls,
                                id,
                                name,
                                character,
                                Some(state),
                            );
                            self.remotes.insert(id, rp);
                        }
                    }
                    NetInbound::Fire {
                        id,
                        origin,
                        dir,
                        weapon_idx,
                    } => {
                        let o = Vec3::from(origin);
                        let d = Vec3::from(dir).normalize_or_zero();
                        let wk = weapon_from_idx(weapon_idx);
                        self.ballistics.spawn_bullet(o, d, wk, false);
                        let listener = self.player.controller.eye_pos();
                        let distance = (o - listener).length();
                        let occlusion = acoustics::source_occlusion(&self.physics, listener, o);
                        self.audio.play_gunshot(
                            wk.shot_sound(),
                            o,
                            -4.0,
                            false,
                            distance,
                            occlusion,
                        );
                        if let Some(rp) = self.remotes.get_mut(&id) {
                            rp.recoil_kick = 1.0;
                        }
                    }
                    NetInbound::Hit {
                        from_id,
                        from_name,
                        target_id,
                        damage,
                        headshot,
                        killed,
                    } => {
                        if target_id == nc.my_id && self.player.hp > 0.0 {
                            let src = self
                                .remotes
                                .get(&from_id)
                                .map(|r| r.pos)
                                .unwrap_or(self.player.controller.pos);
                            self.player.take_damage_hit(damage, src, headshot);
                            if self.player.hp <= 0.0 || killed {
                                self.player.deaths += 1;
                                self.match_state
                                    .killfeed
                                    .push((format!("{from_name} KILLED YOU"), 5.0));
                            }
                        } else if let Some(rp) = self.remotes.get_mut(&target_id) {
                            rp.hp = (rp.hp - damage).max(0.0);
                            if killed {
                                self.match_state
                                    .killfeed
                                    .push((format!("{from_name} KILLED {}", rp.name), 5.0));
                            }
                        }
                    }
                    NetInbound::Respawn { id } => {
                        if let Some(rp) = self.remotes.get_mut(&id) {
                            rp.hp = 100.0;
                        }
                    }
                    NetInbound::ModeState { snapshot } => {
                        let is_newer = self
                            .net_mode_state
                            .as_ref()
                            .is_none_or(|cur| snapshot.seq > cur.seq);
                        if is_newer {
                            // Inbound mode_state frames are authoritative for the
                            // room: fold them into the local gameplay rules.
                            self.mode_state.apply_remote(&snapshot);
                            self.net_mode_state = Some(snapshot);
                        }
                    }
                    NetInbound::RaidState { snapshot } => {
                        // Bridge the synced raid clock into the round timer HUD
                        // and fold it into the local raid rules so extraction
                        // windows stay aligned across the room.
                        self.match_state.timer = snapshot.state.time_left.max(0.0);
                        if let Some(raid) = self.raid.as_mut() {
                            raid.apply_remote(&snapshot.state);
                        }
                    }
                    NetInbound::GtaState { snapshot } => {
                        // gta_state is authoritative-by-sequence: drop stale
                        // frames and fold the newest city snapshot into the rules.
                        if snapshot.seq > self.net_gta_seq {
                            self.net_gta_seq = snapshot.seq;
                            if let Some(gta) = self.mode_state.gta_mut() {
                                gta.apply_remote(&snapshot.state);
                            }
                        }
                    }
                    NetInbound::Stash { stash } => {
                        self.lobby_status = format!(
                            "STASH {} CR  {} ITEMS  REV {}",
                            stash.credits,
                            stash.items.len(),
                            stash.revision
                        );
                    }
                    NetInbound::StashConflict { stash } => {
                        self.lobby_status =
                            format!("STASH CONFLICT: SERVER REV {}", stash.revision);
                    }
                    NetInbound::PeerExtracted {
                        name,
                        extraction,
                        duplicate,
                        ..
                    } => {
                        let label = extraction.replace('_', " ");
                        let suffix = if duplicate { " (DUPLICATE)" } else { "" };
                        self.match_state
                            .killfeed
                            .push((format!("{name} EXTRACTED AT {label}{suffix}"), 5.0));
                    }
                    NetInbound::VehicleLock {
                        vehicle_id,
                        holder,
                        name,
                    } => {
                        self.vehicle_locks.insert(vehicle_id, holder);
                        if holder != my_net_id {
                            self.match_state
                                .killfeed
                                .push((format!("{name} TOOK VEHICLE {vehicle_id}"), 3.0));
                        }
                    }
                    NetInbound::VehicleClaimResult {
                        vehicle_id,
                        ok,
                        holder,
                    } => {
                        if ok {
                            if my_net_id != 0 {
                                self.vehicle_locks.insert(vehicle_id, my_net_id);
                            }
                        } else {
                            if let Some(holder) = holder {
                                self.vehicle_locks.insert(vehicle_id, holder);
                            }
                            self.lobby_status = format!("VEHICLE {vehicle_id} LOCKED");
                        }
                    }
                    NetInbound::VehicleRelease { vehicle_id, holder } => {
                        // Only the holder can release a claim; a stale release
                        // from another peer must not unlock the seat.
                        if self
                            .vehicle_locks
                            .get(&vehicle_id)
                            .is_none_or(|locked| *locked == holder)
                        {
                            self.vehicle_locks.remove(&vehicle_id);
                        }
                    }
                    NetInbound::Rejected { code, message } => {
                        self.lobby_status = format!("SERVER {code}: {message}");
                    }
                    NetInbound::Error(e) | NetInbound::Disconnected(e) => {
                        self.lobby_status = e;
                        self.net_mode = None;
                        self.net_mode_state = None;
                    }
                }
            }
        }
        if lock_cursor_on_join {
            self.toggle_cursor_lock(true);
            return;
        }
        if join_gta_room {
            self.start_gta_sandbox();
            // Welcome snapshots: `mode_state.data.gta` and the dedicated
            // `gta_state` frame both fold into the fresh sandbox.
            if let Some(snapshot) = self.net_mode_state.clone() {
                self.mode_state.apply_remote(&snapshot);
            }
            if let Some(snapshot) = self.net.as_ref().and_then(|net| net.gta_state.clone()) {
                if let Some(gta) = self.mode_state.gta_mut() {
                    gta.apply_remote(&snapshot.state);
                }
                self.net_gta_seq = snapshot.seq;
            }
            self.match_state.phase = RoundPhase::Live;
            self.match_state.status_banner = String::from("GTA ROOM - OPEN CITY SANDBOX ONLINE");
        }
        // The centered city map is a modal layer: freeze the simulation while
        // it is open, the same way the lobby and pause menus do.
        if self.minimap_full {
            self.input.mouse_delta = (0.0, 0.0);
            self.queued_fire_click = false;
            return;
        }
        // Pause game simulation while Multiplayer Lobby [Z] menu is open
        if self.lobby_open {
            self.input.mouse_delta = (0.0, 0.0);
            self.queued_fire_click = false;
            return;
        }
        // The Esc pause overlay freezes local simulation (network polling above
        // still runs) so quality changes can be inspected on a still frame.
        if self.pause_open {
            self.input.mouse_delta = (0.0, 0.0);
            self.queued_fire_click = false;
            return;
        }
        // v0.2.13 item 3: the inventory panel is a modal layer too, so combat
        // holds still while the player equips something.
        if self.inventory.is_open() {
            self.input.mouse_delta = (0.0, 0.0);
            self.queued_fire_click = false;
            return;
        }
        // The Fixer journal is a modal overlay: freeze the open city while it is
        // open, the same way the lobby and pause menus do.
        if self.gta_journal_open {
            self.input.mouse_delta = (0.0, 0.0);
            self.queued_fire_click = false;
            return;
        }

        // v0.2.3 vehicle events + ambient traffic run before the renderer
        // borrow so they can touch the whole `GameApp` (audio, killfeed, bots).
        self.step_vehicle_impacts(dt);
        self.step_player_npc_bumps(dt);
        self.process_vehicle_events();
        self.step_ambient_traffic(dt);

        let (Some(map), Some(renderer)) = (&self.map, &mut self.renderer) else {
            return;
        };

        if self.match_state.auto_daylight {
            renderer.weather.time_of_day =
                (renderer.weather.time_of_day + dt * 0.004).rem_euclid(24.0);
        }

        // Bullet Time (Hold Tab -> 10x time slowdown, extra zoom, target glow & 50% env desaturation)
        let is_multiplayer = self.net.as_ref().is_some_and(|n| n.connected);
        let bullet_time_now = !is_multiplayer
            && (self.test_bullet_time
                || ((self.input.cursor_locked || self.window_focused)
                    && !self.match_state.buy_menu_open
                    && self.player.hp > 0.0
                    && self.input.is_key_down(KeyCode::Tab)));
        let bt_target = if bullet_time_now { 1.0 } else { 0.0 };
        self.player.bullet_time_blend +=
            (bt_target - self.player.bullet_time_blend) * (1.0 - (-dt * 12.0).exp());
        let time_scale = 1.0 - 0.90 * self.player.bullet_time_blend;
        let sim_dt = dt * time_scale;
        self.sim_anim_time += sim_dt;
        self.physics.inner.integration_parameters.dt = sim_dt.max(1e-4);

        // Apply mouse look (stays crisp during bullet time). While the v0.2.14
        // gunship drone owns the frame, the same delta flies the drone and the
        // standing body keeps the yaw it had when U was pressed.
        let sens = if self.player.scoped {
            0.0011
        } else if bullet_time_now {
            0.0014
        } else {
            0.0024
        };
        let gta_mode_now = self.mode_state.mode() == GameMode::Gta;
        if crate::gunship::owns_input(self.gunship.engaged(), gta_mode_now) {
            self.gunship.apply_look(
                self.input.mouse_delta.0,
                self.input.mouse_delta.1,
                crate::gunship::DRONE_LOOK_SENSITIVITY,
            );
        } else {
            self.player.yaw -= self.input.mouse_delta.0 * sens;
            self.player.pitch =
                (self.player.pitch - self.input.mouse_delta.1 * sens).clamp(-1.45, 1.45);
        }
        self.input.mouse_delta = (0.0, 0.0);
        self.gunship.step(
            sim_dt,
            &self.physics,
            self.player.controller.pos,
            self.player.hp,
            gta_mode_now,
        );
        Self::step_gunship_weapons(
            &mut self.gunship,
            &self.input,
            &mut self.ballistics,
            &mut self.audio,
            &mut self.bots,
            &mut self.player,
            &mut self.police_contact_shot,
            gta_mode_now,
        );

        // Recoil recovery & feedback decay
        self.player.recoil_pitch = (self.player.recoil_pitch - sim_dt * 0.25).max(0.0);
        self.player.recoil_yaw *= (1.0 - sim_dt * 10.0).max(0.0);
        self.player.viewmodel_kick = (self.player.viewmodel_kick - sim_dt * 7.0).max(0.0);
        self.player.flash_alpha = (self.player.flash_alpha - sim_dt * 0.55).max(0.0);
        self.player.damage_vignette = (self.player.damage_vignette - dt * 1.4).max(0.0);
        self.player.screen_shake = (self.player.screen_shake - dt * 2.5).max(0.0);
        if let Some(hm) = &mut self.player.hitmarker {
            hm.timer -= dt;
            if hm.timer <= 0.0 {
                self.player.hitmarker = None;
            }
        }
        for arc in &mut self.player.damage_arcs {
            arc.timer -= dt;
        }
        self.player.damage_arcs.retain(|a| a.timer > 0.0);

        // Movement wish direction & GTA locomotion inputs
        let aiming_now = ((self.input.cursor_locked || self.window_focused)
            && !self.match_state.buy_menu_open
            && !self.gunship.engaged()
            && self.player.hp > 0.0
            && self.input.is_mouse_down(MouseButton::Right))
            || bullet_time_now;
        self.player.aiming = aiming_now;
        self.player.combat_timer = (self.player.combat_timer - sim_dt).max(0.0);
        let target_aim = if aiming_now {
            1.0
        } else if self.player.combat_timer > 0.0 {
            0.78
        } else {
            0.0
        };
        let aim_rate = if target_aim > self.player.aim_blend {
            14.0
        } else {
            8.5
        };
        self.player.aim_blend +=
            (target_aim - self.player.aim_blend) * (1.0 - (-dt * aim_rate).exp());

        let fwd_flat = Vec3::new(-self.player.yaw.sin(), 0.0, -self.player.yaw.cos());
        let right_flat = Vec3::new(self.player.yaw.cos(), 0.0, -self.player.yaw.sin());
        let mut wish = Vec3::ZERO;
        let driving_tick = self.vehicles.driven.is_some();
        // The drone owns the four weapon keys, so WASD locomotion is suspended
        // while it is up; the body keeps standing exactly where it was.
        if !driving_tick
            && !self.gunship.engaged()
            && self.input.cursor_locked
            && self.player.hp > 0.0
        {
            if self.input.is_key_down(KeyCode::KeyW) {
                wish += fwd_flat;
            }
            if self.input.is_key_down(KeyCode::KeyS) {
                wish -= fwd_flat;
            }
            if self.input.is_key_down(KeyCode::KeyD) {
                wish += right_flat;
            }
            if self.input.is_key_down(KeyCode::KeyA) {
                wish -= right_flat;
            }
        }
        let move_in = CsMovementInput {
            wish_dir: wish,
            jump: !driving_tick
                && self.input.cursor_locked
                && self.input.is_key_down(KeyCode::Space),
            crouch: !driving_tick
                && self.input.cursor_locked
                && self.input.is_key_down(KeyCode::ControlLeft),
            walk: !driving_tick
                && self.input.cursor_locked
                && self.input.is_key_down(KeyCode::AltLeft),
            sprint: !driving_tick
                && self.input.cursor_locked
                && self.input.is_key_down(KeyCode::ShiftLeft)
                && !aiming_now,
        };
        // V: the capsule ignores exactly one car — the one the player is
        // sitting in. `CsPlayerController::occupied_vehicle` is the only
        // exception in the move_shape filter and the hull pass.
        self.player.controller.occupied_vehicle = self.vehicles.driven;
        let riding_subway = self
            .subway
            .as_ref()
            .is_some_and(|s| s.riding_train.is_some());
        let stepped = if riding_subway {
            false
        } else {
            self.player.controller.step(&self.physics, move_in, sim_dt)
        };
        // Record the direction the player is steering with input for the GTA
        // transport ambush: the van driving past a player who is standing still
        // (or being shoved) must not raise their wanted heat.
        self.player_move_dir = wish;
        if self.player.controller.pos.y < -15.0 {
            self.player.controller.pos = map.spawn_ct;
            self.player.controller.vel = Vec3::ZERO;
        }
        let indoor = map.is_indoor(self.player.controller.eye_pos());
        self.perf.stage_begin(Stage::Audio);
        self.audio.update_listener(
            self.player.controller.eye_pos(),
            self.player.right(),
            indoor,
        );
        self.audio
            .set_acoustic_zone(acoustics::classify(self.player.controller.pos, indoor));
        self.audio.update(sim_dt);
        self.perf.stage_end();
        self.police_contact_shot = false;
        self.player.tick_medical(sim_dt);
        self.player
            .controller
            .set_injury_scale(self.player.injury_scale());
        if stepped {
            self.audio.play_2d(
                if indoor > 0.5 {
                    SoundId::FootstepConcrete
                } else {
                    SoundId::FootstepSnow
                },
                -9.0,
            );
            for bot in &mut self.bots {
                bot.hear_noise(self.player.controller.pos, 7.5);
            }
        }
        let horiz_speed = Vec3::new(
            self.player.controller.vel.x,
            0.0,
            self.player.controller.vel.z,
        )
        .length();
        if self.player.controller.grounded && horiz_speed > 0.4 {
            self.player.walk_phase += horiz_speed * sim_dt * 1.9;
        }

        // GTA + CS2 AnimGraph2 LBY character body orientation & smooth camera aim/zoom blending
        let old_body_yaw = self.player.body_yaw;
        let desired_face = if aiming_now || self.player.combat_timer > 0.0 {
            Some((fwd_flat, true))
        } else if wish.length_squared() > 0.01 {
            Some((wish.normalize(), false))
        } else {
            None
        };
        if let Some((dir_face, combat_lby)) = desired_face {
            let target_yaw = dir_face.x.atan2(dir_face.z);
            let diff = (target_yaw - self.player.body_yaw + std::f32::consts::PI)
                .rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI;
            if combat_lby {
                if horiz_speed > 0.45 {
                    let max_twist = 0.35;
                    if diff.abs() > max_twist {
                        let excess = diff - diff.signum() * max_twist;
                        self.player.body_yaw += excess * (dt * 14.0).min(1.0);
                    } else {
                        self.player.body_yaw += diff * (dt * 10.0).min(1.0);
                    }
                } else {
                    let lby_limit = 0.68;
                    if diff.abs() > lby_limit {
                        let excess = diff - diff.signum() * lby_limit;
                        self.player.body_yaw += excess * (dt * 13.0).min(1.0);
                    }
                }
            } else {
                self.player.body_yaw += diff * (dt * 10.5).min(1.0);
            }
        }
        let body_delta = (self.player.body_yaw - old_body_yaw + std::f32::consts::PI)
            .rem_euclid(std::f32::consts::TAU)
            - std::f32::consts::PI;
        self.body_yaw_vel = if dt > 1e-5 { body_delta / dt } else { 0.0 };
        let target_cam_dist = if bullet_time_now {
            self.player.camera_mode.base_distance().min(0.95)
        } else if aiming_now {
            self.player.camera_mode.base_distance().min(1.18)
        } else {
            self.player.camera_mode.base_distance()
        };
        self.player.cam_dist_smooth +=
            (target_cam_dist - self.player.cam_dist_smooth) * (dt * 10.0).min(1.0);

        // Weapon timers & firing (player shoots responsively in bullet time while bullets fly 10x slower)
        let weap_dt = dt * (0.45 + 0.55 * time_scale);
        let click_now = self.queued_fire_click;
        self.queued_fire_click = false;
        let can_shoot = (self.input.cursor_locked || self.window_focused || self.test_tracer)
            && !self.match_state.buy_menu_open
            && !self.gunship.engaged()
            && self.player.hp > 0.0;
        let fire_down = can_shoot && self.input.is_mouse_down(MouseButton::Left);
        let fire_just_pressed = (fire_down && !self.prev_fire_down) || (can_shoot && click_now);
        self.prev_fire_down = fire_down;

        let mut fired_kind: Option<WeaponKind> = None;
        let mut fired_mods = WeaponMods::default();
        let mut fired_suppressed = false;
        let mut dry_fire = false;
        let mut jammed_now = false;
        let mut weapon_sounds: Vec<SoundId> = Vec::new();
        let jamming_enabled = self.mode_state.mode() != GameMode::Gta;
        if let Some(w) = self.player.active_weapon_mut() {
            let weapon_events = if jamming_enabled {
                w.tick(weap_dt)
            } else {
                w.tick_with_jamming(weap_dt, false)
            };
            for event in weapon_events {
                match event {
                    WeaponEvent::ReloadStage(0) => weapon_sounds.push(SoundId::MagRelease),
                    WeaponEvent::ReloadStage(1) => weapon_sounds.push(SoundId::MagDraw),
                    WeaponEvent::ReloadStage(2) => weapon_sounds.push(SoundId::MagInsert),
                    WeaponEvent::ReloadStage(_) => weapon_sounds.push(SoundId::BoltRack),
                    WeaponEvent::ReloadComplete => weapon_sounds.push(SoundId::BoltRack),
                    WeaponEvent::JamCleared => {}
                }
            }
            let fire_result = if jamming_enabled {
                w.try_fire(fire_down || click_now, fire_just_pressed)
            } else {
                w.try_fire_with_jamming(fire_down || click_now, fire_just_pressed, false)
            };
            match fire_result {
                FireResult::Fired => {
                    fired_kind = Some(w.kind);
                    fired_mods = w.mods;
                    fired_suppressed = w.mods.suppressor;
                }
                FireResult::Empty => {
                    dry_fire = true;
                    if w.start_reload() {
                        weapon_sounds.push(SoundId::MagRelease);
                    }
                }
                FireResult::Jammed => jammed_now = true,
                FireResult::Cooling | FireResult::Blocked => {}
            }
            if fired_kind.is_some() && w.ammo_in_mag == 0 && w.start_reload() {
                weapon_sounds.push(SoundId::MagRelease);
            }
        }
        for sfx in weapon_sounds {
            self.audio.play_2d(sfx, -6.0);
        }
        if dry_fire {
            self.audio.play_2d(SoundId::DryFire, -3.0);
        }
        if jammed_now {
            self.match_state.status_banner = String::from("WEAPON JAMMED - PRESS [R] TO CLEAR");
        }

        if let Some(kind) = fired_kind {
            // W1: a discharge this step is what the encounter sees; the aim cone
            // decides whether it counts as firing *at* the officer.
            self.police_contact_shot = true;
            self.player.combat_timer = 1.6;
            self.player.aim_blend = self.player.aim_blend.max(0.85);
            let s = kind.spec();
            let eye = self.player.controller.eye_pos();
            let (cam_pos, _, cam_dir) = if self.player.camera_mode == CameraMode::FirstPerson {
                (eye, Mat4::IDENTITY, self.player.forward())
            } else {
                self.player.third_person_camera(&self.physics)
            };
            let dir = if self.player.camera_mode == CameraMode::FirstPerson {
                cam_dir
            } else {
                let min_dist = (eye - cam_pos).length() + 0.5;
                let hit_dist =
                    engine_physics::cast_ray(&self.physics, cam_pos, cam_dir, 140.0, true)
                        .map(|h| h.distance.max(min_dist))
                        .unwrap_or(140.0);
                let aim_point = cam_pos + cam_dir * hit_dist;
                let to_aim = (aim_point - self.player.last_hand_pos).normalize_or_zero();
                if to_aim.length_squared() > 0.1 {
                    to_aim
                } else {
                    cam_dir
                }
            };
            let muzzle = if self.player.camera_mode == CameraMode::FirstPerson {
                eye + dir * 0.08
            } else {
                self.player.last_hand_pos + dir * 0.25
            };
            // The tracer is drawn from the barrel tip of the held weapon model.
            // Only the visual start moves: the shot rays below stay on the
            // crosshair/eye path, so hitscan and aim are unchanged.
            let tracer_from =
                Self::player_muzzle_tip(&self.player, self.character_rig.as_ref(), kind)
                    .unwrap_or(muzzle);
            if kind.is_grenade() {
                let gkind = match kind {
                    WeaponKind::HeGrenade => GrenadeKind::He,
                    WeaponKind::SmokeGrenade => GrenadeKind::Smoke,
                    _ => GrenadeKind::Flash,
                };
                self.explosives.throw(&mut self.physics, gkind, muzzle, dir);
            } else if kind == WeaponKind::RocketLauncher {
                // Unlimited-ammo RPG-7: massive explosive crater, structural demolition,
                // vehicle blast impulse, volumetric plume, and flying debris shower.
                let rocket = crate::ballistics::GunshipRound {
                    weapon_name: "RPG-7",
                    muzzle_speed: s.muzzle_speed,
                    damage: s.damage,
                    struct_damage: s.struct_damage,
                    carve_radius: s.carve_radius,
                    pen_energy: s.penetration_power,
                    blast_radius: 12.0,
                    blast_damage: 650.0,
                    blast_struct_damage: 1200.0,
                    smoke_secs: 8.0,
                    tracer_scale: 4.5,
                };
                self.ballistics
                    .spawn_gunship_round(muzzle, tracer_from, dir, rocket, true);
                self.player.recoil_pitch = (self.player.recoil_pitch + s.recoil_pitch).min(0.32);
                self.player.viewmodel_kick = 1.0;
                self.player.screen_shake = (self.player.screen_shake + 0.55).min(1.0);
                self.audio.play_3d(SoundId::Explosion, muzzle, -1.0);
            } else if kind == WeaponKind::Knife {
                if let Some(hit) = engine_physics::cast_ray(&self.physics, eye, cam_dir, 2.2, true)
                {
                    match hit.tag.kind {
                        engine_physics::world::ColliderKind::VoxelWall => {
                            self.destruction.damage_voxel_wall(
                                &mut self.physics,
                                hit.tag.id,
                                hit.pos,
                                hit.normal,
                                0.24,
                                s.struct_damage,
                                false,
                                dir,
                            );
                        }
                        engine_physics::world::ColliderKind::FracturePiece => {
                            self.destruction.damage_fracture_piece(
                                &mut self.physics,
                                hit.tag.id,
                                hit.pos,
                                hit.normal,
                                s.struct_damage,
                                dir,
                            );
                        }
                        // Knife policy (v0.2.3 ballistics recalibration): melee keeps its
                        // full strength against voxel boards, fracture pieces, props and
                        // characters, but a blade never carves structural world geometry.
                        // Structural damage is reserved for firearms and explosives.
                        engine_physics::world::ColliderKind::DestructibleWorldBatch => {}
                        _ => {
                            self.destruction.damage_collider(
                                &mut self.physics,
                                hit.tag,
                                s.damage,
                                dir,
                            );
                        }
                    }
                }
            } else {
                let mut rng = rand::rng();
                let precise_aim =
                    self.player.bullet_time_blend > 0.2 || self.player.controller.crouch_t > 0.5;
                let move_spread = if precise_aim {
                    0.0
                } else {
                    horiz_speed * 0.004
                };
                let mut spread = (s.base_spread + move_spread) * self.player.arm_spread_scale();
                if precise_aim {
                    spread *= 0.20;
                } else if self.player.aiming {
                    spread *= 0.55;
                }
                let pellets = if kind == WeaponKind::Shotgun { 6 } else { 1 };
                let w_idx = weapon_to_idx(kind);
                for _ in 0..pellets {
                    let jitter = Vec3::new(
                        rng.random_range(-spread..spread),
                        rng.random_range(-spread..spread),
                        rng.random_range(-spread..spread),
                    );
                    let shot_dir = (dir + jitter).normalize();
                    self.ballistics.spawn_bullet_mods_from_muzzle(
                        muzzle,
                        tracer_from,
                        shot_dir,
                        kind,
                        fired_mods,
                        true,
                    );
                    if let Some(nc) = &self.net {
                        if nc.connected {
                            nc.send_fire(muzzle.to_array(), shot_dir.to_array(), w_idx);
                        }
                    }
                }
                let recoil_scale = if self.player.aiming {
                    s.ads_recoil_scale
                } else {
                    1.0
                } * self.player.arm_recoil_scale();
                self.player.recoil_pitch =
                    (self.player.recoil_pitch + s.recoil_pitch * recoil_scale).min(0.30);
                self.player.recoil_yaw +=
                    rng.random_range(-s.recoil_yaw..s.recoil_yaw) * recoil_scale;
                self.player.viewmodel_kick = 1.0;
                // Suppressed weapons report much quieter and do not carry.
                let report_db = if fired_suppressed { -12.0 } else { -3.0 };
                self.audio
                    .play_3d_occluded(kind.shot_sound(), muzzle, report_db, 0.0);
                self.audio.play_3d(
                    SoundId::CasingBounce,
                    self.player.controller.eye_pos(),
                    -14.0,
                );
                let noise = if fired_suppressed {
                    SoundId::SuppressedShot.noise_radius()
                } else {
                    kind.shot_sound().noise_radius()
                };
                for bot in &mut self.bots {
                    bot.hear_noise(muzzle, noise);
                }
                // Open-city crime hook: every gunshot raises wanted heat. The
                // full rules tick (and response spawn) runs at the end of the
                // step, after the map/renderer borrows are released.
                if self.mode_state.mode() == GameMode::Gta {
                    let mut transport_events = Vec::new();
                    if let Some(gta) = self.mode_state.gta_mut() {
                        apply_gta_prop_shot(
                            gta,
                            &self.gta_prop_sites,
                            &mut self.bots,
                            &mut self.match_state,
                            muzzle,
                            dir,
                        );
                        transport_events = apply_gta_transport_shot(
                            gta,
                            &mut self.bots,
                            &mut self.match_state,
                            muzzle,
                            dir,
                        );
                    }
                    self.pending_gta_events.extend(transport_events);
                    // QA: a suppressed discharge is not a public report. It only
                    // lowers the cue volume and the AI hearing radius, so heat
                    // must use the unobserved path (`on_gunshot_observed(false,
                    // ..)`) and stay untouched. Unsuppressed fire keeps the
                    // witness-aware report.
                    let events = self
                        .mode_state
                        .gta_mut()
                        .map(|gta| {
                            if fired_suppressed {
                                gta.on_gunshot_observed(false, 1)
                            } else {
                                gta.on_gunshot()
                            }
                        })
                        .unwrap_or_default();
                    for event in events {
                        if let GtaEvent::HeatEscalated { tier, stars } = event {
                            self.match_state
                                .killfeed
                                .push((format!("WANTED {} STARS - {}", stars, tier.label()), 5.0));
                            // W4: same dry sting as the queued path, never tinnitus.
                            self.audio.play_2d(SoundId::HitmarkerBody, -10.0);
                        }
                    }
                }
            }
        }

        // Subtle background Hong Kong street soundscape
        if self.match_state.map_name == "HK CYBERPUNK" {
            self.ambient_neon_timer -= dt;
            if self.ambient_neon_timer <= 0.0 {
                self.ambient_neon_timer = 16.0;
                let sign_x = if self.player.controller.pos.x < 0.0 {
                    -13.6
                } else {
                    13.6
                };
                let sign_pos = Vec3::new(sign_x, 6.2, self.player.controller.pos.z);
                self.audio.play_3d(SoundId::NeonBuzz, sign_pos, -26.0);
            }
            self.ambient_skytrain_timer -= dt;
            if self.ambient_skytrain_timer <= 0.0 {
                self.ambient_skytrain_timer = 28.0;
                self.audio
                    .play_3d(SoundId::SkytrainWhoosh, Vec3::new(0.0, 17.5, 14.0), -22.0);
            }
        }

        // Bots AI (disabled in multiplayer)
        if !is_multiplayer {
            let p_pos = self.player.controller.pos;
            let p_vel = self.player.controller.vel;
            let p_alive = self.player.hp > 0.0;
            let listener = self.player.controller.eye_pos();
            let mut reports: Vec<(String, Vec3)> = Vec::new();
            let mut flashes: Vec<(Vec3, Vec3)> = Vec::new();
            let mut frags: Vec<(Vec3, Vec3)> = Vec::new();
            let runner_demo = self.character_demo == Some(CharacterDemo::Runner);
            let demo_freeze = self.character_demo.is_some();
            if !demo_freeze {
                bots::apply_ambient_crowd_separation(&mut self.bots, 1.4);
            }
            for bot in &mut self.bots {
                let shot = if demo_freeze {
                    None
                } else {
                    bot.update(
                        &mut self.physics,
                        &map.bot_waypoints,
                        p_pos,
                        p_vel,
                        p_alive,
                        sim_dt,
                    )
                };
                if let Some((origin, dir)) = shot {
                    self.ballistics.spawn_bullet_scaled(
                        origin,
                        dir,
                        bot.weapon,
                        bot.profile.damage_scale(),
                        false,
                    );

                    let distance = (origin - listener).length();
                    let occlusion = acoustics::source_occlusion(&self.physics, listener, origin);
                    self.audio.play_gunshot(
                        bot.weapon.shot_sound(),
                        origin,
                        -4.0,
                        bot.suppressed,
                        distance,
                        occlusion,
                    );
                }
                if let Some(report) = bot.take_report() {
                    reports.push((report, bot.last_seen.unwrap_or(bot.pos)));
                }
                if bot.take_flash() {
                    let origin = bot.pos + Vec3::Y * 1.5;
                    let dir = (p_pos + Vec3::Y * 1.2 - origin).normalize_or_zero();
                    flashes.push((origin, dir));
                }
                if bot.take_frag() {
                    let origin = bot.pos + Vec3::Y * 1.5;
                    let dir = (p_pos + Vec3::Y * 1.0 - origin).normalize_or_zero();
                    frags.push((origin, dir));
                }
                if runner_demo && bot.profile == BotProfile::CyberRunner {
                    // Fixed-step frames are too few to spool the gait naturally;
                    // force the authored sprint velocity for the capture.
                    bot.vel = Vec3::new(-6.1, 0.0, 0.0);
                }
            }
            for (report, alert_pos) in reports {
                self.match_state.killfeed.push((report, 4.0));
                for ally in &mut self.bots {
                    if ally.alive {
                        ally.alert_from_report(alert_pos);
                    }
                }
            }
            for (origin, dir) in flashes {
                self.explosives
                    .throw(&mut self.physics, GrenadeKind::Flash, origin, dir);
            }
            for (origin, dir) in frags {
                self.explosives
                    .throw(&mut self.physics, GrenadeKind::He, origin, dir);
            }
        }

        // Multiplayer SFU 30Hz state broadcast & remote interpolation
        if let Some(nc) = &mut self.net {
            if nc.connected {
                self.net_send_accum += dt;
                if self.net_send_accum >= (1.0 / 30.0) {
                    self.net_send_accum = 0.0;
                    let w_idx = self
                        .player
                        .active_weapon()
                        .map(|w| weapon_to_idx(w.kind))
                        .unwrap_or(0);
                    nc.send_state(PlayerNetState {
                        pos: self.player.controller.pos.to_array(),
                        vel: self.player.controller.vel.to_array(),
                        yaw: self.player.yaw,
                        pitch: self.player.pitch,
                        body_yaw: self.player.body_yaw,
                        crouch_t: self.player.controller.crouch_t,
                        pre_jump_t: self.player.controller.pre_jump_t,
                        grounded: self.player.controller.grounded,
                        aim_blend: self.player.aim_blend,
                        weapon_idx: w_idx,
                        hp: self.player.hp,
                        appearance: engine_core::CharacterAppearanceNet::from_bytes(
                            self.player_appearance.to_net(),
                        ),
                        vehicle: net_vehicle_state(&self.vehicles, &self.physics),
                    });
                }
                // Publish the GUNRACE / COOP_SIEGE rule snapshot at 10 Hz; the
                // Worker sequences it and relays it to the rest of the room.
                // GTA rooms publish the dedicated `gta_state` channel instead.
                self.mode_state_send_accum += dt;
                if self.mode_state_send_accum >= 0.1 {
                    self.mode_state_send_accum = 0.0;
                    if gta_room {
                        if let Some(gta) = self.mode_state.gta() {
                            nc.send_gta_state(&gta.net_state());
                        }
                    } else if let Some(data) = self.mode_state.wire_state() {
                        nc.send_mode_state(&data);
                    }
                    // RAID rooms publish the extraction clock and window through
                    // `raid_state`; the gameplay raid state owns the values.
                    if let Some(raid) = &self.raid {
                        if raid.phase == RaidPhase::Infil {
                            nc.send_raid_state(&raid.net_state());
                        }
                    }
                }
            }
        }
        for rp in self.remotes.values_mut() {
            rp.step(&mut self.physics, sim_dt);
        }

        // v0.2.3 vehicles + traffic. The suspension/tyre solver runs every
        // 128 Hz tick before `physics.step()`, then the driven hull sweeps the
        // breakable street furniture. Ambient traffic runs on the lane network
        // with the parked / wrecked fleet feeding the lane blockages.
        self.vehicle_input = vehicle_input_from_input(&self.input, self.vehicles.driven.is_some());
        if let Some(driven_id) = self.vehicles.driven {
            let stats = self.vehicle_deform.stats(driven_id);
            if stats.disabled {
                self.vehicle_input.throttle = 0.0;
            } else {
                self.vehicle_input.throttle *= 0.25 + 0.75 * stats.engine_health;
                self.vehicle_input.steer = (self.vehicle_input.steer * stats.steer_health
                    + stats.steer_pull)
                    .clamp(-1.0, 1.0);
            }
        }
        self.perf.stage_begin(Stage::Vehicles);
        self.vehicles
            .step(&mut self.physics, sim_dt, self.vehicle_input);
        // Car-vs-car soft-body collision detection (equal & opposite deformation).
        if self.car_impact_cooldown <= 0.0 {
            let snapshots: Vec<(u32, Vec3, Vec3)> = self
                .vehicles
                .actors
                .iter()
                .filter_map(|actor| {
                    let kin = actor.body_kinematics(&self.physics)?;
                    Some((actor.id, kin.pos, kin.linvel))
                })
                .collect();
            for i in 0..snapshots.len() {
                for j in (i + 1)..snapshots.len() {
                    let (id_a, pos_a, vel_a) = snapshots[i];
                    let (id_b, pos_b, vel_b) = snapshots[j];
                    let delta = pos_b - pos_a;
                    let dist = delta.length();
                    if dist > 0.01 && dist < 3.4 {
                        let normal = delta / dist;
                        let closing = (vel_a - vel_b).dot(normal);
                        if closing > 1.8 {
                            let mid = (pos_a + pos_b) * 0.5;
                            let strength = (closing * 0.065).clamp(0.28, 0.90);
                            self.pending_vehicle_impacts
                                .push((id_a, mid, -normal, strength, 1.85));
                            self.pending_vehicle_impacts
                                .push((id_b, mid, normal, strength, 1.85));
                            self.car_impact_cooldown = 0.24;
                        }
                    }
                }
            }
        }
        if self.vehicles.driven.is_some() {
            self.vehicles
                .sweep_street_props(&mut self.physics, &mut self.street_props);
        }
        self.perf.stage_end();

        // Physics, Destruction, Ballistics, Explosives (scaled by 10x bullet-time slowdown)
        self.physics.step();
        // Seat the on-foot player in the driven cabin so the camera, HUD and
        // objective beacon all read the real vehicle position.
        if let Some(id) = self.vehicles.driven
            && let Some(kin) = self
                .vehicles
                .actor(id)
                .and_then(|actor| actor.body_kinematics(&self.physics))
        {
            self.player.controller.pos = kin.pos + Vec3::Y * 0.85;
            // Keep the on-foot controller at rest: the chassis carries the
            // motion, and feeding its velocity into the walk anim would stretch
            // the seated character's bones.
            self.player.controller.vel = Vec3::ZERO;
            self.player.body_yaw = kin.rot.to_euler(glam::EulerRot::YXZ).0;
        }
        self.destruction.step_debris(&mut self.physics, sim_dt);

        self.occluders_scratch.clear();
        self.occluders_scratch.extend_from_slice(&map.static_aabbs);
        self.destruction
            .append_active_aabbs(&mut self.occluders_scratch);

        let bots_alive_before: Vec<bool> = self.bots.iter().map(|b| b.alive).collect();

        self.ballistics.step(
            &mut self.physics,
            &mut self.destruction,
            &mut renderer.volumetrics,
            &mut renderer.gi,
            &mut self.audio,
            &mut self.player,
            &mut self.bots,
            &mut self.remotes,
            self.net.as_ref(),
            &mut self.match_state.killfeed,
            &self.occluders_scratch,
            sim_dt,
            Some(&mut self.vehicles),
        );

        let c4_boom = self.explosives.step(
            &mut self.physics,
            &mut self.destruction,
            &mut renderer.volumetrics,
            &mut renderer.gi,
            &mut self.ballistics,
            &mut self.audio,
            &mut self.player,
            &mut self.bots,
            &self.occluders_scratch,
            &mut self.match_state.killfeed,
            sim_dt,
            Some(&mut self.vehicles),
        );

        if self.destruction.structure_changed {
            self.destruction.structure_changed = false;
            // Remove bullet hole decals whose wall/prop/monument just broke or toppled away.
            self.ballistics.prune_floating_decals(&self.physics);
            self.occluders_scratch.clear();
            self.occluders_scratch.extend_from_slice(&map.static_aabbs);
            self.destruction
                .append_active_aabbs(&mut self.occluders_scratch);
            renderer
                .volumetrics
                .refresh_solid_mask(&self.occluders_scratch);
            map_de_snow::sync_dirty_voxel_meshes(renderer, &mut self.destruction);
        } else if self.destruction.mesh_batches.iter().any(|b| b.dirty_mesh) {
            map_de_snow::sync_dirty_voxel_meshes(renderer, &mut self.destruction);
        }

        // v0.2.1 local raid rules replace the round loop entirely.
        if self.raid.is_some() {
            let player_pos = self.player.controller.pos;
            let player_dead = self.player.hp <= 0.0;
            let mut smoke_pos: Option<Vec3> = None;
            let extracted_now;
            {
                let raid = self.raid.as_mut().expect("raid present");
                if player_dead && raid.phase == RaidPhase::Infil {
                    raid.on_player_death(player_pos);
                }
                let extract_pos = self.raid_extract_positions[raid.extraction.active];
                let in_zone = player_pos.distance(extract_pos) < 4.0;
                extracted_now = raid.tick(sim_dt, player_pos, in_zone && !player_dead);
                if raid.phase == RaidPhase::Infil && raid.extraction.signal_smoke() {
                    smoke_pos = Some(extract_pos);
                }
                self.match_state.timer = raid.time_left;
            }
            if let Some(pos) = smoke_pos {
                self.raid_smoke_accum -= sim_dt;
                if self.raid_smoke_accum <= 0.0 {
                    self.raid_smoke_accum = 1.8;
                    renderer.volumetrics.deploy_smoke(
                        pos + Vec3::Y * 1.4,
                        12.0,
                        &self.occluders_scratch,
                    );
                    self.audio.play_3d(SoundId::SmokeHiss, pos, -8.0);
                }
            }
            if extracted_now {
                self.audio.play_2d(SoundId::HitmarkerHead, -2.0);
            }
            let terminal = self.raid.as_ref().is_some_and(|r| r.phase.is_terminal());
            if terminal {
                for bot in &mut self.bots {
                    bot.alive = false;
                    bot.sync_colliders(&mut self.physics);
                }
            }
            if terminal && !self.raid_settled {
                self.raid_settled = true;
                let mut profile = self.raid_stash.load();
                let reward = self.raid.as_ref().unwrap().settle(&mut profile);
                let _ = self.raid_stash.save(&profile);
                self.raid_stash_credits = profile.credits;
                let mut installed: Vec<&'static str> = Vec::new();
                for item in &reward.items {
                    if let Some(mod_kind) = item.mod_kind() {
                        if let Some(w) = self.player.slots[0].as_mut() {
                            w.install_mod(mod_kind);
                            installed.push(mod_kind.label());
                        }
                    }
                }
                self.match_state.killfeed.push((
                    format!("STASH ${}  +{} ITEMS", profile.credits, reward.items.len()),
                    6.0,
                ));
                if !installed.is_empty() {
                    self.match_state
                        .killfeed
                        .push((format!("INSTALLED {}", installed.join(", ")), 6.0));
                }
                self.match_state.status_banner = if reward.survived {
                    format!("EXTRACTED +${} - [F6] NEW RAID", reward.credits)
                } else if reward.recovered {
                    format!(
                        "KIA - LOOT RECOVERED, GEAR LOST ${} [F6]",
                        reward.lost_gear_value
                    )
                } else {
                    format!("RAID FAILED - GEAR LOST ${} [F6]", reward.lost_gear_value)
                };
            }
            self.match_state.phase = if terminal {
                RoundPhase::RoundEnd
            } else {
                RoundPhase::Live
            };
            self.match_state.step_timers(dt);
            return;
        }

        // Non-HUNT modes advance their own timers here so the SFU integration can
        // publish ModeSnapshot. HUNT advances after round progression below, and
        // GTA ticks its own rules with the real escape zone at the end of the
        // step (never through `ModeState::tick`, which would double-tick).
        if self.mode_state.mode() != GameMode::Hunt && self.mode_state.mode() != GameMode::Gta {
            let _ = self.mode_state.tick(dt);
        }

        // Round Progression
        self.match_state.step_timers(dt);
        // chongqing_cbd runs no round/deathmatch/GTA rules: there are no bots,
        // NPCs or vehicles to score against, so the map stays in free roam.
        if !crate::city_chunks::geography_cq::active() {
            // Match / Deathmatch Rules
            if self.mode_state.mode() == GameMode::Hunt {
                // HUNT rules advance at the end of this function.
            } else if is_multiplayer {
                self.match_state.phase = RoundPhase::Live;
                if self.player.hp <= 0.0 {
                    if self.mp_respawn_timer <= 0.0 {
                        self.mp_respawn_timer = 5.0;
                    } else {
                        self.mp_respawn_timer -= dt;
                    }
                    self.match_state.status_banner =
                        format!("RESPAWNING IN {:.1}s...", self.mp_respawn_timer.max(0.0));
                    if self.mp_respawn_timer <= 0.0 {
                        self.mp_respawn_timer = 0.0;
                        self.match_state.status_banner.clear();
                        let cur = self.player.controller.pos;
                        let mut rng = rand::rng();
                        let mut spawn = map.spawn_ct;
                        if !map.bot_waypoints.is_empty() {
                            for _ in 0..8 {
                                let cand =
                                    map.bot_waypoints[rng.random_range(0..map.bot_waypoints.len())];
                                if cand.distance(cur) > 8.0 {
                                    spawn = cand;
                                    break;
                                }
                                spawn = cand;
                            }
                        }
                        self.player.respawn(spawn);
                        if let Some(nc) = &self.net {
                            if nc.connected {
                                nc.send_respawn();
                            }
                        }
                    }
                } else {
                    self.mp_respawn_timer = 0.0;
                    self.match_state.status_banner.clear();
                }

                if self.match_state.timer <= 0.0 {
                    // Next 10-minute Deathmatch segment
                    self.match_state.timer = 600.0;
                    self.player.kills = 0;
                    self.player.deaths = 0;
                    self.player.respawn(map.spawn_ct);
                    if let Some(nc) = &self.net {
                        if nc.connected {
                            nc.send_respawn();
                        }
                    }
                }
            } else if self.mode_state.mode() == GameMode::BombDefusal
                && self.match_state.phase == RoundPhase::Live
            {
                let bots_alive = self.bots.iter().filter(|b| b.alive).count();
                if c4_boom {
                    self.match_state.t_score += 1;
                    self.match_state.phase = RoundPhase::RoundEnd;
                    self.match_state.timer = 4.0;
                    self.match_state.status_banner = String::from("C4 DETONATED - TERRORISTS WIN");
                } else if bots_alive == 0 {
                    self.match_state.ct_score += 1;
                    self.player.money = (self.player.money + 3250).min(16000);
                    self.match_state.phase = RoundPhase::RoundEnd;
                    self.match_state.timer = 4.0;
                    self.match_state.status_banner = String::from("COUNTER-TERRORISTS WIN!");
                } else if self.player.hp <= 0.0 || self.match_state.timer <= 0.0 {
                    self.match_state.t_score += 1;
                    self.player.deaths += 1;
                    self.match_state.phase = RoundPhase::RoundEnd;
                    self.match_state.timer = 4.0;
                    self.match_state.status_banner = String::from("ROUND OVER - RESPAWNING...");
                }
            } else if self.mode_state.mode() == GameMode::BombDefusal
                && self.match_state.timer <= 0.0
            {
                self.match_state.round += 1;
                self.match_state.phase = RoundPhase::Live;
                self.match_state.timer = 115.0;
                self.player.respawn(map.spawn_ct);
                if let Some(nc) = &self.net {
                    if nc.connected {
                        nc.send_respawn();
                    }
                }
                let dir_to_t = map.spawn_t - map.spawn_ct;
                self.player.yaw = (-dir_to_t.x).atan2(-dir_to_t.z);
                self.player.body_yaw = dir_to_t.x.atan2(dir_to_t.z);
                self.player.pitch = -0.06;
                for (i, bot) in self.bots.iter_mut().enumerate() {
                    let wp = map.bot_waypoints[i % map.bot_waypoints.len()];
                    bot.respawn(&mut self.physics, wp);
                }
            }

            if self.mode_state.mode() == GameMode::Hunt {
                self.step_hunt_rules(dt, &bots_alive_before);
            }
            // Open-city rules run once per fixed step, after the map/renderer
            // borrows above are released. This is the only GTA tick; the generic
            // `ModeState::tick` skips GTA so heat, events and the response force
            // never advance twice per frame.
            if self.mode_state.mode() == GameMode::Gta {
                self.step_gta_gang_casualties(&bots_alive_before);
                self.step_gta_rules(dt);
            }
        }
        self.step_cq_crowd_streaming(dt);
        if let Some(subway) = self.subway.as_mut() {
            let outcome = subway.step(dt, self.player.controller.pos);
            if let Some(ride_pos) = outcome.ride_player_pos {
                self.player.controller.pos = ride_pos;
                self.player.controller.vel = Vec3::ZERO;
                self.player.controller.grounded = true;
            } else if let Some(floor_y) = outcome.car_floor_support_y
                && self.player.controller.pos.y <= floor_y + 0.08
            {
                self.player.controller.pos.y = floor_y;
                if self.player.controller.vel.y < 0.0 {
                    self.player.controller.vel.y = 0.0;
                }
                self.player.controller.grounded = true;
            }
            if let Some(exit_pos) = outcome.forced_exit_pos {
                self.player.controller.pos = exit_pos;
                self.player.controller.vel = Vec3::ZERO;
                self.player.controller.grounded = true;
            }
            if let Some(prompt) = outcome.prompt {
                self.gta_prompt = Some(prompt);
            }
            if let Some(toast) = outcome.toast {
                println!("[subway-line1] {toast}");
            }
        }
    }
}
