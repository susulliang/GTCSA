//! `winit::ApplicationHandler` for `GameApp`.

use super::super::*;

impl ApplicationHandler for GameApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("GTCSA — Cyberpunk Third-Person Tactical Shooter (Rust + wgpu)")
            .with_window_icon(crate::icon_assets::window_icon());
        // Screenshot captures may ask for a specific physical resolution so the
        // HUD layout can be exercised at 720p/1080p/1440p/ultrawide/4K.
        let attrs = match self.screenshot_size {
            Some((width, height)) => {
                attrs.with_inner_size(winit::dpi::PhysicalSize::new(width, height))
            }
            None => attrs.with_inner_size(winit::dpi::LogicalSize::new(1280, 720)),
        };
        let win = Arc::new(event_loop.create_window(attrs).expect("create window"));
        let mut ctx = RenderContext::new(win.clone(), self.render_options);
        if let Some(dpi) = self.ui_dpi {
            ctx.dpi_scale = dpi;
        }
        let mut renderer = Renderer::new_with_quality(ctx, self.quality_preset);
        if self.retro {
            renderer.set_retro(true);
            println!("[retro] 480x270 point-sampled 256-colour path enabled (--retro)");
        }
        println!("[font] {}", renderer.hud.font_report());
        if self.no_postfx {
            renderer.post.grade_enabled = false;
            renderer.post.streak_strength = 0.0;
            renderer.post.grain_strength = 0.0;
        }
        let map = load_initial_map(
            &mut renderer,
            &mut self.physics,
            &mut self.destruction,
            &mut self.match_state,
        );
        if crate::city_chunks::geography_cq::active() {
            // v0.2.20 (W2): keep the first ~45 m crisp (combat readability), push the
            // humid river-basin mist out to a 170-420 m mid/far band, and cool the
            // street reflection card toward slate-blue so glass picks up cool sky.
            // v0.2.21: max_mix eased 0.66 -> 0.58 for clearer long sightlines.
            renderer.set_atmosphere(engine_render::AtmosphereSettings {
                band_edges_m: [45.0, 170.0, 420.0],
                max_mix: 0.58,
            });
            let cq_faces = [
                Vec3::new(0.40, 0.46, 0.53),
                Vec3::new(0.38, 0.44, 0.51),
                Vec3::new(0.62, 0.71, 0.82),
                Vec3::new(0.26, 0.25, 0.23),
                Vec3::new(0.42, 0.47, 0.53),
                Vec3::new(0.39, 0.44, 0.50),
            ];
            renderer.set_street_env_card(Some(StreetEnvCard::new(cq_faces, 0.90)));
        }
        // Map load picks its own hour (pre-sunset 17:48); the debug override wins after it.
        if let Some(tod) = self.tod_override {
            renderer.weather.time_of_day = tod;
            // apply_settings_to_scene re-syncs from settings every frame, so the
            // explicit capture --tod must update settings as well (v0.2.20 W0).
            self.settings.time_of_day = tod;
        }
        if let Some(mode) = self.weather_override {
            renderer.weather.set_mode(mode);
        }
        // Workstream I capture hooks. They are capture-only, so the shipped
        // adaptive exposure, district grade and analytic sky reflection stay
        // untouched during play, and they never reach the flat editor path.
        if self.screenshot_path.is_some() && !self.editor_requested && !self.cq_editor_requested {
            if let Some(exposure) = self.exposure_lock_debug {
                renderer.set_exposure_lock(Some(exposure));
                println!("[capture] exposure lock {exposure:.2}");
            }
            if let Some(view) = self.debug_view_debug {
                renderer.set_debug_view(view);
                println!("[capture] debug view {view:?}");
            }
            if self.neutral_grade_debug {
                renderer.set_scene_grading(false);
                println!("[capture] scene grading off (neutral shot)");
            }
            if let Some(card) = self.street_env_card_debug {
                let baked = card.card();
                renderer.set_street_env_card(baked);
                println!(
                    "[capture] street env card {}",
                    if baked.is_some() { "warm" } else { "off" }
                );
            }
        }
        let sul_path = crate::runtime_paths::asset_path(crate::character_custom::BASE_RIGS[0].glb);
        let sul_tpl = match RiggedCharacter::load(&mut renderer, &sul_path) {
            Some(rig) => Some(rig),
            None => {
                // A3: a missing Sul rig must still yield a visible body.
                let fallback_path =
                    crate::runtime_paths::asset_path(crate::character_rig::FALLBACK_RIG_PATH);
                let rig = RiggedCharacter::load(&mut renderer, &fallback_path);
                if rig.is_some() {
                    println!(
                        "[assets] FALLBACK player body <- {}",
                        fallback_path.display()
                    );
                }
                self.assets_fallback = rig.is_some();
                rig
            }
        };
        let bot_robot = RiggedCharacter::load(
            &mut renderer,
            &crate::runtime_paths::asset_path("assets/characters/ai_robot_rigged.glb"),
        );
        let bot_ninja = RiggedCharacter::load(
            &mut renderer,
            &crate::runtime_paths::asset_path("assets/characters/cyber_ninja_rigged.glb"),
        );
        let bot_swat = RiggedCharacter::load(
            &mut renderer,
            &crate::runtime_paths::asset_path("assets/characters/swat_rigged.glb"),
        );
        let bot_scifi = RiggedCharacter::load(
            &mut renderer,
            &crate::runtime_paths::asset_path("assets/characters/scifi_rigged.glb"),
        );
        let bot_punk = RiggedCharacter::load(
            &mut renderer,
            &crate::runtime_paths::asset_path("assets/characters/punk_rigged.glb"),
        );
        let bot_ronan = RiggedCharacter::load(
            &mut renderer,
            &crate::runtime_paths::asset_path("assets/characters/ronan_rigged.glb"),
        );
        if bot_ronan.is_some() {
            println!(
                "[character] Ronan <- {} (1.80 m, 17-bone AnimGraph2 rig)",
                crate::runtime_paths::asset_path("assets/characters/ronan_rigged.glb").display()
            );
        }
        let mut rng = rand::rng();
        let flip = rng.random_range(0..5usize);
        let bot_pool: Vec<&RiggedCharacter> = [
            bot_swat.as_ref(),
            bot_scifi.as_ref(),
            bot_punk.as_ref(),
            bot_robot.as_ref(),
            bot_ninja.as_ref(),
        ]
        .into_iter()
        .flatten()
        .collect();
        if !bot_pool.is_empty() {
            for (i, bot) in self.bots.iter_mut().enumerate() {
                let tpl = bot_pool[(i + flip) % bot_pool.len()];
                bot.set_rig(tpl.instantiate(&mut renderer));
            }
        }
        let templates = CharacterTemplates {
            sul: sul_tpl.map(|r| CharacterTemplate::new(r, 1.8)),
            botty: bot_robot.map(|r| CharacterTemplate::new(r, 1.8)),
            ninja: bot_ninja.map(|r| CharacterTemplate::new(r, 1.8)),
            swat: bot_swat.map(|r| CharacterTemplate::new(r, 1.8)),
            scifi: bot_scifi.map(|r| CharacterTemplate::new(r, 1.8)),
            punk: bot_punk.map(|r| CharacterTemplate::new(r, 1.8)),
            ronan: bot_ronan.map(|r| CharacterTemplate::new(r, 1.8)),
        };
        let initial_character = self.start_character.unwrap_or(CharacterChoice::Sul);
        self.character_rig = templates
            .instantiate(&mut renderer, initial_character)
            .or_else(|| templates.instantiate(&mut renderer, CharacterChoice::Sul));
        if self.character_rig.is_none() {
            eprintln!(
                "[assets] FATAL the player body could not be instantiated from {} or {}",
                sul_path.display(),
                crate::runtime_paths::asset_path(crate::character_rig::FALLBACK_RIG_PATH).display()
            );
            std::process::exit(1);
        }
        self.selected_char = Some(initial_character);
        self.char_templates = Some(templates);
        // v0.2.2 Fixer NPCs: `<id>/<id>.glb` under assets/characters, ordered
        // like FixerId::ALL. Same 17-bone / 1.80 m / single-primitive contract.
        // chongqing_cbd has no NPCs, so its entity rigs are never loaded.
        let mut fixer_templates: [Option<RiggedCharacter>; 4] = [None, None, None, None];
        if !crate::city_chunks::geography_cq::active() {
            for (index, fixer) in crate::modes::FixerId::ALL.iter().enumerate() {
                let path = crate::runtime_paths::asset_path(format!(
                    "assets/characters/{0}/{0}.glb",
                    fixer.as_wire()
                ));
                fixer_templates[index] = RiggedCharacter::load(&mut renderer, &path);
                if fixer_templates[index].is_some() {
                    println!(
                        "[gta] fixer rig {} <- {}",
                        fixer.display_name(),
                        path.display()
                    );
                } else {
                    println!("[gta] WARN missing fixer rig {}", path.display());
                }
            }
        }
        self.fixer_templates = Some(fixer_templates);
        // v0.2.2 GTA character variants: Silver Fox 1.80 m, Triads Guard 2.00 m,
        // Cyber Runner 1.80 m. NPC-only; never added to CharacterChoice.
        self.gta_character_templates = if crate::city_chunks::geography_cq::active() {
            None
        } else {
            Some(GtaCharacterTemplates::load(&mut renderer))
        };
        // v0.2.2 Phase 5 police vehicles + crew rigs. The GLBs keep their node
        // tree (wheel pivots, LOD0/LOD1, collision scene), so they go through the
        // node-aware loader instead of `GpuMesh::load_gltf_cpu`.
        self.load_police_vehicle_assets(&mut renderer);
        if crate::city_chunks::geography_cq::active() {
            self.cyber_vehicles = Some(crate::cyber_vehicles::CyberVehicleFleet::load(
                &mut renderer,
            ));
        }
        // v0.2.3 phase G: city expansion, traffic, civilian fleet, minimap and
        // character customisation all hang off the live renderer.
        self.init_v023_city(&mut renderer);
        if crate::city_chunks::geography_cq::active() {
            self.subway = Some(crate::subway_line1::SubwayLine1::load(
                &mut renderer,
                &mut self.physics,
            ));
        }
        if self.match_state.map_name == "HK CYBERPUNK" {
            self.audio.play_2d(SoundId::CityAmbience, -26.0);
        }
        win.set_title(&format!(
            "GTCSA — Cyberpunk Third-Person Tactical Shooter (Rust + wgpu | {})",
            self.match_state.map_name
        ));
        self.player.respawn(map.spawn_ct);
        let dir_to_t = map.spawn_t - map.spawn_ct;
        self.player.yaw = (-dir_to_t.x).atan2(-dir_to_t.z);
        self.player.body_yaw = dir_to_t.x.atan2(dir_to_t.z);
        self.player.pitch = -0.06;
        if !map.bot_waypoints.is_empty() {
            for (i, bot) in self.bots.iter_mut().enumerate() {
                let wp = map.bot_waypoints[i % map.bot_waypoints.len()];
                bot.respawn(&mut self.physics, wp);
            }
        }
        self.window = Some(win);
        self.renderer = Some(renderer);
        self.map = Some(map);
        self.destruction
            .set_debris_cap(self.quality_preset.settings().debris_cap as usize);
        self.setup_mode_world();
        // v0.2.4 E: `--editor` launches the flat-lit level editor instead of the
        // HDR game frame; the world above stays loaded so F1 can hand control
        // back to the game without rebuilding anything.
        if self.cq_editor_requested {
            if let Err(err) = self.open_cq_editor() {
                eprintln!("[editor-cq] FATAL cannot open CQ editor: {err}");
                std::process::exit(1);
            }
        } else if self.editor_requested {
            if let Err(err) = self.open_editor() {
                eprintln!("[editor] FATAL cannot open the editor: {err}");
                std::process::exit(1);
            }
        }
        // `--at x,y,z` teleport staging for expansion-street captures.
        if let Some(at) = self.at_debug {
            // `--at` is a GTA street capture: keep the 420/420 loadout.
            crate::modes::respawn_gta(&mut self.player, at);
            if let Some(yaw) = self.at_yaw_debug {
                self.player.yaw = yaw;
                self.player.body_yaw = yaw + std::f32::consts::PI;
            }
        }
        // `--drive` capture staging: spawn the requested body in front of the
        // player and take the wheel so the chase camera and HUD read a real car.
        if let Some(kind) = self.drive_debug {
            // Spawn close enough that the driver door is inside
            // `DRIVE_DOOR_RANGE` once the suspension settles (~1.9 m).
            let spawn = self.player.controller.pos + self.player.forward() * 0.7 + Vec3::Y * 0.45;
            let spec = crate::vehicles::VehicleSpawnSpec::debug(kind, spawn, self.player.body_yaw);
            if self
                .vehicle_registry
                .spawn(&mut self.physics, &mut self.vehicles, spec)
                .is_some()
            {
                self.physics.step();
                let entered = self
                    .vehicles
                    .enter_nearest(&self.physics, self.player.controller.pos)
                    .is_some();
                println!(
                    "[drive] kind={} spawn={:?} entered={entered}",
                    kind.label(),
                    spawn
                );
                if entered {
                    self.vehicle_input = VehicleInput::NEUTRAL;
                    self.process_vehicle_events();
                }
            }
        }
        if self.raid_auto_start {
            self.raid_auto_start = false;
            self.start_raid();
        }
        if self.lobby_debug_open {
            self.lobby_mode = GameMode::Gta;
            self.lobby_raid = false;
            self.selected_char = Some(CharacterChoice::Sul);
            self.open_multiplayer_lobby();
        }
        self.sync_settings_from_scene();
        self.toggle_cursor_lock(!self.menu.is_open());
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                self.exit_requested = true;
                self.toggle_cursor_lock(false);
                event_loop.exit();
            }
            WindowEvent::Resized(sz) => {
                if let Some(r) = &mut self.renderer {
                    r.resize(sz.width, sz.height);
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(r) = &mut self.renderer {
                    r.ctx.dpi_scale = scale_factor as f32;
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    if self.editor_is_active() {
                        if event.state == ElementState::Pressed {
                            self.handle_editor_key(code);
                        }
                        self.input.on_key(code, event.state);
                        return;
                    }
                    // F1 enters the editor only when this process was launched
                    // with `--editor`/`--editor-focus`; otherwise it stays the
                    // documented in-game sky hotkey.
                    if code == KeyCode::F1
                        && event.state == ElementState::Pressed
                        && (self.editor_requested || self.cq_editor_requested)
                    {
                        self.editor_toggle();
                        return;
                    }
                    if self.menu.is_open() {
                        if event.state == ElementState::Pressed {
                            self.handle_menu_input(event_loop, code);
                        }
                        return;
                    }
                    // Modal map/lobby layers consume their own close keys here,
                    // through the same reducer as the polled path. A text field
                    // (LobbyText) defers printable keys, so `m` reaches the name.
                    if event.state == ElementState::Pressed {
                        let action = hud_view::event_map_action(
                            self.map_focus(),
                            code,
                            event.state,
                            event.repeat,
                            false,
                            self.mode() != GameMode::Hunt,
                        );
                        if action != hud_view::MapAction::Defer {
                            self.apply_map_action(action);
                            return;
                        }
                        // v0.2.13 item 3: `[I]` / `Esc` for the inventory panel,
                        // through the same reducer the polled path uses.
                        let inventory_action = hud_view::event_inventory_action(
                            self.map_focus(),
                            code,
                            event.state,
                            event.repeat,
                            false,
                        );
                        if inventory_action != hud_view::InventoryAction::Defer {
                            self.apply_inventory_action(inventory_action);
                            return;
                        }
                    }
                    if self.lobby_open && event.state == ElementState::Pressed {
                        match code {
                            KeyCode::Tab => {
                                self.lobby_focus_code = !self.lobby_focus_code;
                                return;
                            }
                            KeyCode::Digit1
                                if !self.lobby_focus_code || self.lobby_code.len() == 4 =>
                            {
                                self.select_local_character(CharacterChoice::Sul);
                                return;
                            }
                            KeyCode::Digit2
                                if !self.lobby_focus_code || self.lobby_code.len() == 4 =>
                            {
                                self.select_local_character(CharacterChoice::Botty);
                                return;
                            }
                            KeyCode::Digit3
                                if !self.lobby_focus_code || self.lobby_code.len() == 4 =>
                            {
                                self.select_local_character(CharacterChoice::Ninja);
                                return;
                            }
                            KeyCode::Digit4
                                if !self.lobby_focus_code || self.lobby_code.len() == 4 =>
                            {
                                self.select_local_character(CharacterChoice::Swat);
                                return;
                            }
                            KeyCode::Digit5
                                if !self.lobby_focus_code || self.lobby_code.len() == 4 =>
                            {
                                self.select_local_character(CharacterChoice::SciFi);
                                return;
                            }
                            KeyCode::Digit6
                                if !self.lobby_focus_code || self.lobby_code.len() == 4 =>
                            {
                                self.select_local_character(CharacterChoice::Punk);
                                return;
                            }
                            KeyCode::Digit7
                                if !self.lobby_focus_code || self.lobby_code.len() == 4 =>
                            {
                                self.select_local_character(CharacterChoice::Ronan);
                                return;
                            }
                            KeyCode::F4 => {
                                self.lobby_raid = false;
                                self.lobby_mode = GameMode::GunRace;
                                return;
                            }
                            KeyCode::F5 => {
                                self.lobby_raid = false;
                                self.lobby_mode = GameMode::CoopSiege;
                                return;
                            }
                            KeyCode::F6 => {
                                self.lobby_raid = false;
                                self.lobby_mode = GameMode::FreeForAll;
                                return;
                            }
                            KeyCode::F7 => {
                                self.lobby_raid = true;
                                self.lobby_status =
                                    "ROOM MODE: RAID (1-4 CO-OP, 25 MIN, EXTRACT)".into();
                                return;
                            }
                            KeyCode::F8 => {
                                self.lobby_raid = false;
                                self.lobby_mode = GameMode::Gta;
                                self.lobby_status =
                                    "ROOM MODE: GTA (1-4 OPEN CITY, SANDBOX)".into();
                                return;
                            }
                            KeyCode::Enter | KeyCode::NumpadEnter => {
                                self.connect_to_lobby();
                                return;
                            }
                            KeyCode::KeyD if self.net.as_ref().is_some_and(|n| n.connected) => {
                                if let Some(mut nc) = self.net.take() {
                                    nc.disconnect();
                                }
                                self.net_mode = None;
                                self.net_mode_state = None;
                                let ids: Vec<u32> = self.remotes.keys().copied().collect();
                                for id in ids {
                                    remove_remote_player(&mut self.physics, &mut self.remotes, id);
                                }
                                self.lobby_status = "DISCONNECTED".into();
                                return;
                            }
                            KeyCode::Backspace => {
                                if self.lobby_focus_code {
                                    self.lobby_code.pop();
                                } else {
                                    self.lobby_username.pop();
                                }
                                return;
                            }
                            _ => {
                                if let Some(txt) = event.text.as_deref() {
                                    for ch in txt.chars() {
                                        if self.lobby_focus_code {
                                            if ch.is_ascii_digit() && self.lobby_code.len() < 4 {
                                                self.lobby_code.push(ch);
                                            }
                                        } else if (ch.is_ascii_alphanumeric()
                                            || ch == '_'
                                            || ch == '-')
                                            && self.lobby_username.len() < 16
                                        {
                                            self.lobby_username.push(ch);
                                        }
                                    }
                                    return;
                                }
                            }
                        }
                    }
                    self.input.on_key(code, event.state);
                }
            }
            WindowEvent::Focused(focused) => {
                self.window_focused = focused;
                if !focused {
                    self.toggle_cursor_lock(false);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                // Physical pixels; the inventory row hit test uses the same
                // `UiLayout` the panel was drawn with.
                let new_px = (position.x as f32, position.y as f32);
                if self.cq_editor.as_ref().is_some_and(|e| e.active) {
                    let dx = new_px.0 - self.cq_last_cursor_px.0;
                    let dy = new_px.1 - self.cq_last_cursor_px.1;
                    self.cq_last_cursor_px = new_px;
                    let (w, h, sx, sy) = self
                        .renderer
                        .as_ref()
                        .map(|r| {
                            let (rw, rh) = r.render_size();
                            let (sw, sh) = (r.ctx.size.0.max(1) as f32, r.ctx.size.1.max(1) as f32);
                            (rw as f32, rh as f32, rw as f32 / sw, rh as f32 / sh)
                        })
                        .unwrap_or((1280.0, 720.0, 1.0, 1.0));
                    if self.cq_editor_pan {
                        if let Some(ed) = self.cq_editor.as_mut() {
                            let right = ed.camera.right();
                            let up = Vec3::Y;
                            let pan_scale = if ed.camera.ortho {
                                ed.camera.ortho_height * 0.0025
                            } else {
                                0.25
                            };
                            ed.camera.pos -= right * dx * pan_scale;
                            ed.camera.pos += up * dy * pan_scale;
                        }
                    } else if let Some(handle) = self.cq_drag_handle {
                        if let Some(ed) = self.cq_editor.as_mut() {
                            ed.drag_gizmo(handle, dx * sx, dy * sy, w, h);
                        }
                    }
                }
                if self.minimap_full && self.map_dragging {
                    let dx = new_px.0 - self.map_last_drag_px.0;
                    let dy = new_px.1 - self.map_last_drag_px.1;
                    let full = crate::minimap_data::city_bounds();
                    let zoom = self.map_zoom.clamp(1.0, 10.0);
                    let panel_w = self
                        .renderer
                        .as_ref()
                        .map(|r| (r.ctx.size.0 as f32 * 0.72).max(200.0))
                        .unwrap_or(900.0);
                    let metres_per_px = (full.width() / zoom) / panel_w;
                    self.map_pan_offset.x -= dx * metres_per_px;
                    self.map_pan_offset.y -= dy * metres_per_px;
                }
                self.map_last_drag_px = new_px;
                self.cursor_px = new_px;
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let scroll = match delta {
                    winit::event::MouseScrollDelta::LineDelta(_, y) => y,
                    winit::event::MouseScrollDelta::PixelDelta(p) => (p.y as f32) / 36.0,
                };
                if let Some(editor) = self.cq_editor.as_mut().filter(|e| e.active) {
                    if scroll.abs() > 0.001 {
                        if editor.camera.ortho {
                            editor.camera.ortho_height = (editor.camera.ortho_height
                                * (0.88_f32).powf(scroll))
                            .clamp(12.0, 400.0);
                        } else {
                            let fwd = editor.camera.forward();
                            editor.camera.pos += fwd * scroll * 12.0;
                        }
                    }
                } else if self.minimap_full && scroll.abs() > 0.001 {
                    let factor = (1.16_f32).powf(scroll);
                    self.map_zoom = (self.map_zoom * factor).clamp(1.0, 10.0);
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if self.minimap_full {
                    if button == MouseButton::Left {
                        self.map_dragging = state == ElementState::Pressed;
                        self.map_last_drag_px = self.cursor_px;
                    }
                    self.input.on_mouse_button(button, state);
                    return;
                }
                if self.inventory.is_open() {
                    // v0.2.13 item 3: clicking a row selects and equips it.
                    if state == ElementState::Pressed && button == MouseButton::Left {
                        let rows = self.inventory.rows().len();
                        let hit = self.renderer.as_ref().and_then(|renderer| {
                            let layout = UiLayout::new(
                                renderer.ctx.size.0,
                                renderer.ctx.size.1,
                                renderer.ctx.dpi_scale,
                                self.settings.ui_scale,
                            );
                            hud_view::inventory_row_at(&layout, rows, self.cursor_px)
                        });
                        if let Some(index) = hit {
                            self.toggle_inventory_row(index);
                        }
                    }
                    self.input.on_mouse_button(button, state);
                    return;
                }
                if self.editor_is_active() {
                    if self.cq_editor.as_ref().is_some_and(|e| e.active) {
                        if button == MouseButton::Middle {
                            self.cq_editor_pan = state == ElementState::Pressed;
                            self.cq_last_cursor_px = self.cursor_px;
                            self.input.on_mouse_button(button, state);
                            return;
                        }
                        if button == MouseButton::Right {
                            self.cq_editor_rmb = state == ElementState::Pressed;
                            self.toggle_cursor_lock(self.cq_editor_rmb);
                            self.input.on_mouse_button(button, state);
                            return;
                        }
                        if button == MouseButton::Left && state == ElementState::Released {
                            self.cq_drag_handle = None;
                            self.cq_editor_pan = false;
                            self.input.on_mouse_button(button, state);
                            return;
                        }
                        if state == ElementState::Pressed && button == MouseButton::Left {
                            self.cq_last_cursor_px = self.cursor_px;
                            // Hammer/trackpad convenience: Space+LMB or Shift+LMB pans camera!
                            if self.input.is_key_down(KeyCode::Space)
                                || self.input.is_key_down(KeyCode::ShiftLeft)
                                || self.input.is_key_down(KeyCode::ShiftRight)
                            {
                                self.cq_editor_pan = true;
                                self.input.on_mouse_button(button, state);
                                return;
                            }
                            let (raw_mx, raw_my) = self.cursor_px;
                            let (w, h, dpi, sx, sy) = self
                                .renderer
                                .as_ref()
                                .map(|r| {
                                    let (rw, rh) = r.render_size();
                                    let (sw, sh) =
                                        (r.ctx.size.0.max(1) as f32, r.ctx.size.1.max(1) as f32);
                                    (
                                        rw as f32,
                                        rh as f32,
                                        r.ctx.dpi_scale,
                                        rw as f32 / sw,
                                        rh as f32 / sh,
                                    )
                                })
                                .unwrap_or((1280.0, 720.0, 1.0, 1.0, 1.0));
                            let (mx, my) = (raw_mx * sx, raw_my * sy);
                            let layout =
                                UiLayout::new(w as u32, h as u32, dpi, self.settings.ui_scale);
                            let px = |v: f32| layout.px(v);
                            let clicked_action = self.cq_editor.as_ref().and_then(|ed| {
                                ed.toolbar_buttons(w, px)
                                    .into_iter()
                                    .chain(ed.inspector_buttons(h, px))
                                    .find(|b| b.hit(mx, my))
                                    .map(|b| b.action)
                            });
                            if let Some(action) = clicked_action {
                                self.apply_cq_toolbar_action(action);
                            } else if my <= px(66.0) || my >= h - px(66.0) {
                                // Ignore clicks on the toolbar/inspector background strips.
                            } else if let Some(ed) = self.cq_editor.as_mut() {
                                // Grab RGB mover arrow or X/Y rotator ring FIRST!
                                if let Some(handle) = ed.hit_gizmo_handle((mx, my), w, h) {
                                    ed.begin_drag_undo();
                                    self.cq_drag_handle = Some(handle);
                                } else {
                                    match ed.tool {
                                        crate::editor::cq_editor::CqTool::Select => {
                                            ed.select_at_cursor((mx, my), w, h);
                                        }
                                        crate::editor::cq_editor::CqTool::Place(_) => {
                                            let hit_existing = ed.select_at_cursor((mx, my), w, h);
                                            if hit_existing.is_none() {
                                                ed.place_at_cursor((mx, my), w, h);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        self.input.on_mouse_button(button, state);
                        return;
                    }
                    if state == ElementState::Pressed && button == MouseButton::Left {
                        let aspect = self
                            .renderer
                            .as_ref()
                            .map(|renderer| {
                                let (w, h) = renderer.render_size();
                                w as f32 / h.max(1) as f32
                            })
                            .unwrap_or(1.0);
                        if let Some(editor) = self.editor.as_mut() {
                            editor.select_under_crosshair(aspect);
                        }
                    }
                    self.input.on_mouse_button(button, state);
                    return;
                }
                if state == ElementState::Pressed
                    && !self.match_state.buy_menu_open
                    && !self.lobby_open
                    && !self.pause_open
                    && !self.menu.is_open()
                {
                    if !self.input.cursor_locked {
                        self.toggle_cursor_lock(true);
                    }
                    if button == MouseButton::Left {
                        self.queued_fire_click = true;
                    }
                }
                self.input.on_mouse_button(button, state);
            }
            WindowEvent::RedrawRequested => {
                // Optional frame cap: keeps GPUs from running flat out on uncapped
                // present modes (mailbox/immediate) and gives stable frame pacing.
                if let Some(cap) = self.fps_cap {
                    let target = Duration::from_secs_f32(1.0 / cap);
                    let elapsed = self.last_frame_start.elapsed();
                    if elapsed < target {
                        std::thread::sleep(target - elapsed);
                    }
                }
                let frame_start = Instant::now();
                let frame_dt = frame_start
                    .duration_since(self.last_frame_start)
                    .as_secs_f32();
                self.last_frame_start = frame_start;
                // W0: frame boundary. Counters restart, gauges persist.
                self.perf.begin_frame(frame_dt * 1000.0);
                if self.print_stats && self.screenshot_path.is_none() {
                    self.stats_time += frame_dt;
                    self.stats_frames += 1;
                    if self.stats_frames >= 120 {
                        let ms = self.stats_time * 1000.0 / self.stats_frames as f32;
                        println!(
                            "[stats] {:.2} ms/frame ({:.1} fps) draws={} visible={} quality={}",
                            ms,
                            1000.0 / ms.max(0.001),
                            self.last_draw_counts.0,
                            self.last_draw_counts.1,
                            self.settings.quality.label(),
                        );
                        if self.diagnostics_enabled {
                            let mut report = String::with_capacity(768);
                            let _ = self.perf.write_report(&mut report);
                            print!("{report}");
                        }
                        self.stats_time = 0.0;
                        self.stats_frames = 0;
                    }
                }
                // v0.2.4 E: the editor freezes the game simulation; only the
                // flat editor frame advances while it is open.
                let editor_active = self.editor_is_active();
                if !editor_active {
                    self.handle_hotkeys();
                }
                if self.exit_requested {
                    self.toggle_cursor_lock(false);
                    event_loop.exit();
                    return;
                }
                // Yield briefly while unfocused (unless capturing a headless/scripted
                // screenshot) so pause/alt-tab never starves macOS WindowServer.
                if !self.window_focused && self.screenshot_path.is_none() {
                    std::thread::sleep(std::time::Duration::from_millis(24));
                }
                let (steps, _) = self.timestep.begin_frame();
                let dt = self.timestep.fixed_dt;
                if !editor_active {
                    self.perf.set_sim_steps(steps as u16);
                    let sim_clock = Instant::now();
                    for _ in 0..steps {
                        self.step_simulation(dt);
                    }
                    self.perf
                        .record_stage(Stage::FixedSimulation, sim_clock.elapsed());
                }
                self.input.end_frame();
                if self.draw_frame(frame_dt) {
                    self.toggle_cursor_lock(false);
                    self.perf.end_frame();
                    event_loop.exit();
                    return;
                }
                self.perf.end_frame();
                if let Some(win) = &self.window {
                    win.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: winit::event::DeviceId,
        event: DeviceEvent,
    ) {
        if let DeviceEvent::MouseMotion { delta } = event {
            self.input.on_mouse_motion(delta.0, delta.1);
        }
    }
}
