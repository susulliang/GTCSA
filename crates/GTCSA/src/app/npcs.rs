//! Part of `GameApp` (split from `main.rs` so swarm agents can work in parallel).

use super::super::*;

impl GameApp {
    pub(crate) fn setup_mode_world(&mut self) {
        // CQ has no ambient traffic or authored actors outside GTA. Its GTA
        // sandbox adds the lone neutral Ronan civilian around the monument.
        if crate::city_chunks::geography_cq::active() {
            if self.mode() == GameMode::Gta {
                self.start_gta_sandbox();
                return;
            }
            for bot in &mut self.bots {
                bot.alive = false;
                bot.sync_colliders(&mut self.physics);
            }
            self.match_state.phase = RoundPhase::Live;
            self.match_state.timer = 0.0;
            self.match_state.killfeed.clear();
            self.match_state.status_banner = String::from("CHONGQING - JIEFANGBEI CBD - FREE ROAM");
            self.player.slots = [
                Some(WeaponInstance::new(WeaponKind::Ak47)),
                Some(WeaponInstance::new(WeaponKind::Deagle)),
                Some(WeaponInstance::new(WeaponKind::RocketLauncher)),
                Some(WeaponInstance::new(WeaponKind::HeGrenade)),
            ];
            self.player.active_slot = 0;
            self.player.scoped = false;
            return;
        }
        // v0.2.4 C2: the mode owns the HP/armour ceilings, so switching into or
        // out of GTA can never leak 420 maxima into another mode.
        let mode = self.mode();
        crate::modes::apply_mode_loadout(&mut self.player, mode);
        match self.mode() {
            GameMode::Hunt => self.start_hunt_run(),
            GameMode::GunRace | GameMode::CoopSiege => {
                for bot in &mut self.bots {
                    bot.alive = false;
                    bot.sync_colliders(&mut self.physics);
                }
                // Keep the round live so the mode HUD (tier/leader or core
                // waves) is visible; the banner asks for a room instead.
                self.match_state.phase = RoundPhase::Live;
                self.match_state.status_banner = format!(
                    "{} - MULTIPLAYER ROOM REQUIRED [Z]",
                    self.mode().display_name()
                );
            }
            // v0.2.2 open city: Central spawn, GTA rules, wanted response.
            GameMode::Gta => self.start_gta_sandbox(),
            _ => {}
        }
    }

    /// Boots the v0.2.2 GTA sandbox: Central spawn, persisted wallet/rep/stash,
    /// an empty wanted meter, street events and the response spawner. Used by
    /// the splash select, `--mode gta` / `--gta` and a GTA SFU room join.
    pub(crate) fn start_gta_sandbox(&mut self) {
        let Some(map) = self.map.as_ref() else { return };
        let spawn = self.gta_spawn_point(&map.spawn_ct);
        self.raid = None;
        self.raid_settled = false;
        self.mode_state = crate::modes::ModeState::Gta(GtaState::new());
        if let Some(gta) = self.mode_state.gta_mut() {
            gta.load_profile(&self.gta_stash);
            if let Some(stars) = self.gta_heat_debug {
                gta.wanted.set_stars(stars);
            }
        }
        crate::modes::respawn_gta(&mut self.player, spawn);
        if !self.cq_editor_requested {
            self.audio.radio_start();
        }
        // Start GTA mode at golden-hour sunset by default (an explicit --tod wins).
        let start_tod = self.tod_override.unwrap_or(17.8);
        self.settings.time_of_day = start_tod;
        if let Some(r) = &mut self.renderer {
            r.weather.time_of_day = start_tod;
        }
        self.player.money = self.mode_state.gta().map_or(0, |gta| gta.cash);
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
        self.match_state.buy_menu_open = false;
        for bot in &mut self.bots {
            bot.alive = false;
            bot.sync_colliders(&mut self.physics);
        }
        // Re-entering GTA must not accumulate the previous run's gang bodies:
        // keep the four base slots, drop the extra cohort slots.
        self.bots.truncate(4);
        self.gta_response.clear();
        // W5 mode-exit hard reset: a fresh sandbox retires every dispatch and
        // hands its hull back to the registry, so abandoned police cars from a
        // previous run cannot survive into the new session.
        for index in (0..self.police_vehicles.len()).rev() {
            self.withdraw_police_vehicle(index, "mode restart");
        }
        self.police_encounter = None;
        self.gta_journal_open = self.gta_journal_debug;
        self.gta_journal_index = 0;
        self.gta_prompt = None;
        self.gta_hold = None;
        self.gta_gang_bots.clear();
        self.pending_gta_patrols.clear();
        self.gta_patrols.clear();
        self.gta_spawned_cohorts.clear();
        self.gta_boss = None;
        self.gta_save_accum = 0.0;
        self.match_state.phase = RoundPhase::Live;
        self.match_state.timer = 0.0;
        self.match_state.killfeed.clear();
        self.match_state.status_banner =
            String::from("GTA: OPEN CITY - [J] FIXER JOURNAL  [E] INTERACT  [F8] GTA");
        println!("[gta] profile store {}", self.gta_stash.path().display());
        if crate::city_chunks::geography_cq::active() {
            self.match_state.status_banner =
                String::from("GTA: CQ FREE ROAM - RONAN CIVILIAN - RADIO [P] [F9/F10]");
            self.spawn_cq_ronan_civilian();
            self.spawn_cq_ambient_npcs();
            self.spawn_gunship_police_targets();
            println!(
                "[gta] CQ sandbox active; HK-only contacts, robbery props and faction patrols skipped"
            );
            return;
        }
        self.register_gta_robbery_props();
        self.spawn_gta_fixers();
        self.spawn_gta_gang_patrols();
        self.spawn_gta_transport();
        self.validate_gta_transport_route();
        self.force_gta_event_debug();
        self.sync_gta_response();
        self.apply_gta_demo_setup();
        self.stage_character_demo();
    }

    /// v0.2.14: a handful of stationary police cars around 解放碑 square and
    /// along the Zourong gold-route leg, using the existing patrol-car GLB and
    /// the normal vehicle hull path so they dent, catch fire and explode like
    /// every other car.
    pub(crate) fn spawn_gunship_police_targets(&mut self) {
        use crate::city_chunks::geography_cq as cq;
        if !cq::active() {
            return;
        }
        for id in self.gunship_target_ids.drain(..) {
            self.vehicles.despawn(&mut self.physics, id);
        }
        // (x, z, yaw). Four ring the 106 x 102 m square outside the 22 m
        // monument clear zone; two sit on the Zourong section the gold route
        // starts on. Ground height is ray-cast from above the CQ ridge so the
        // 80-100 m datum and the sloped Zourong leg both land on the deck.
        const SLOTS: [(f32, f32, f32); 6] = [
            (cq::MONUMENT_X + 34.0, cq::MONUMENT_Z + 4.0, 1.45),
            (cq::MONUMENT_X - 30.0, cq::MONUMENT_Z - 12.0, -1.55),
            (cq::MONUMENT_X + 2.0, cq::MONUMENT_Z - 36.0, 0.05),
            (cq::MONUMENT_X - 8.0, cq::MONUMENT_Z + 33.0, 3.10),
            (430.0, 737.5, -2.10),
            (405.0, 722.5, -2.10),
        ];
        let mut spawned = 0usize;
        for (x, z, yaw) in SLOTS {
            let Some(rig) = self.vehicles.rig_for(VehicleKind::PatrolCar) else {
                println!("[gunship] WARN patrol car rig unavailable; no targets spawned");
                break;
            };
            // CQ sits 80-100 m above the river datum, so the HK fleet probe
            // (a 12 m ray) would miss and report 0. Cast from above the ridge.
            let ground = engine_physics::cast_ray_world(
                &self.physics,
                Vec3::new(x, 480.0, z),
                Vec3::NEG_Y,
                600.0,
            )
            .map(|hit| hit.pos.y)
            .unwrap_or_else(|| {
                crate::city_chunks::geography_cq::chunk_ground_y(x, z).unwrap_or(0.0)
            });
            let id = self.vehicles.spawn(
                &mut self.physics,
                VehicleKind::PatrolCar,
                rig,
                Vec3::new(x, ground, z),
                yaw,
                Occupant::Empty,
            );
            if let Some(actor) = self.vehicles.actor_mut(id) {
                actor.siren_on = false;
                actor.lights_on = false;
            }
            self.gunship_target_ids.push(id);
            spawned += 1;
        }
        println!(
            "[gunship] police targets spawned={spawned} square=4 gold_route=2 ground_probe=ray_down"
        );
        for id in self.cbd_taxi_ids.drain(..) {
            self.vehicles.despawn(&mut self.physics, id);
        }
        // Parked drivable & destructible Tokyo taxis along the CBD streets.
        const TAXI_SLOTS: [(f32, f32, f32); 4] = [
            (378.5, 676.0, 0.62),  // Zourong Rd NE (near Times Square / GUCCI)
            (333.5, 725.0, -2.52), // Zourong Rd SW (near Chongbai / SE Corner)
            (387.5, 712.5, -1.04), // Minquan Rd SE apron
            (319.0, 681.5, 2.08),  // Minquan Rd NW (near Apple Store)
        ];
        let mut taxis_spawned = 0usize;
        for (x, z, yaw) in TAXI_SLOTS {
            let Some(rig) = self.vehicles.rig_for(VehicleKind::HkTaxi) else {
                println!("[taxi] WARN hk_taxi rig unavailable; no CBD taxis spawned");
                break;
            };
            let ground = engine_physics::cast_ray_world(
                &self.physics,
                Vec3::new(x, 480.0, z),
                Vec3::NEG_Y,
                600.0,
            )
            .map(|hit| hit.pos.y)
            .unwrap_or_else(|| {
                crate::city_chunks::geography_cq::chunk_ground_y(x, z).unwrap_or(0.0)
            });
            let id = self.vehicles.spawn(
                &mut self.physics,
                VehicleKind::HkTaxi,
                rig,
                Vec3::new(x, ground, z),
                yaw,
                Occupant::Empty,
            );
            if let Some(actor) = self.vehicles.actor_mut(id) {
                actor.lights_on = true;
            }
            self.cbd_taxi_ids.push(id);
            taxis_spawned += 1;
        }
        println!("[taxi] CBD Tokyo taxis spawned={taxis_spawned} (drivable & destructible)");
        // Parked drivable & destructible large white cyber sedans (`cyber_coupe`).
        const SEDAN_SLOTS: [(f32, f32, f32); 3] = [
            (389.7, 722.4, -1.04), // Minquan Rd SE curb
            (385.0, 662.0, 0.62),  // Zourong Rd NE curb
            (323.2, 733.6, -2.52), // Zourong Rd SW curb
        ];
        let mut sedans_spawned = 0usize;
        for (x, z, yaw) in SEDAN_SLOTS {
            let Some(rig) = self.vehicles.rig_for(VehicleKind::CyberCoupe) else {
                println!("[sedan] WARN cyber_coupe rig unavailable; no CBD sedans spawned");
                break;
            };
            let ground = engine_physics::cast_ray_world(
                &self.physics,
                Vec3::new(x, 480.0, z),
                Vec3::NEG_Y,
                600.0,
            )
            .map(|hit| hit.pos.y)
            .unwrap_or_else(|| {
                crate::city_chunks::geography_cq::chunk_ground_y(x, z).unwrap_or(0.0)
            });
            let id = self.vehicles.spawn(
                &mut self.physics,
                VehicleKind::CyberCoupe,
                rig,
                Vec3::new(x, ground, z),
                yaw,
                Occupant::Empty,
            );
            if let Some(actor) = self.vehicles.actor_mut(id) {
                actor.lights_on = true;
            }
            self.cbd_taxi_ids.push(id);
            sedans_spawned += 1;
        }
        println!(
            "[sedan] CBD white cyber sedans spawned={sedans_spawned} (drivable & destructible)"
        );
    }

    pub(crate) fn spawn_cq_ronan_civilian(&mut self) {
        use crate::city_chunks::geography_cq as cq;
        let mut route = cq::ronan_monument_walk_route();
        for p in &mut route {
            let hint_y = cq::terrain_y(p.x, p.z);
            p.y = Bot::resolve_spawn_ground_y(&self.physics, p.x, p.z, hint_y);
        }
        let spawn = route[0];
        let index = if let Some(index) = self.bots.iter().position(|bot| bot.name == "RONAN") {
            self.bots[index].respawn(&mut self.physics, spawn);
            index
        } else {
            let index = self.bots.len();
            self.bots.push(Bot::spawn_with_profile(
                &mut self.physics,
                index as u32,
                String::from("RONAN"),
                Team::T,
                spawn,
                1,
                BotProfile::CyberRunner,
            ));
            index
        };

        let bot = &mut self.bots[index];
        bot.profile = BotProfile::CyberRunner;
        bot.weapon = WeaponKind::Deagle;
        bot.hp = 100.0;
        bot.max_hp = 100.0;
        bot.armor = 0.0;
        bot.has_helmet = false;
        bot.neutral_until_attacked = true;
        bot.hide_weapon_until_attacked = true;
        bot.patrol_route = route.into();
        bot.patrol_speed_scale = 0.42;
        bot.waypoint_idx = 1;
        bot.tint = Vec3::ONE;
        bot.sync_colliders(&mut self.physics);

        if bot.rig.is_none() {
            let rig = match (self.renderer.as_mut(), self.char_templates.as_ref()) {
                (Some(renderer), Some(templates)) => {
                    templates.instantiate(renderer, CharacterChoice::Ronan)
                }
                _ => None,
            };
            if let Some(rig) = rig {
                bot.set_rig(rig);
                bot.sync_colliders(&mut self.physics);
            } else {
                eprintln!("[gta] WARN Ronan civilian rig could not be instantiated");
            }
        }
        println!(
            "[gta] neutral civilian RONAN strolling around Jiefangbei; pistol draws when provoked"
        );
    }

    /// Spawns 3-5 varied, animated ambient NPCs around the Jiefangbei CBD
    /// plaza using our 17-bone roster (`silver_fox`, `cyber_runner`,
    /// `auntie_mei`, `kieran_vance`, `zero_nine`, `big_fai`): a talking pair,
    /// GTA-style ambient crowd for Chongqing CBD: spawns our 5 newly imported
    /// rigged characters (boxer, business woman, hiker, man in t-shirt, ninja)
    /// alongside the existing CBD characters, assigning walking, standing,
    /// talking-pair, and crouched/seated-rest behaviors.
    pub(crate) fn spawn_cq_ambient_npcs(&mut self) {
        use crate::city_chunks::geography_cq as cq;
        use rand::seq::SliceRandom;
        let mut roster = [
            ("assets/characters/crowd/boxer.glb", BotProfile::CyberRunner),
            (
                "assets/characters/crowd/business_woman.glb",
                BotProfile::SilverFox,
            ),
            ("assets/characters/crowd/hiker.glb", BotProfile::CyberRunner),
            (
                "assets/characters/crowd/man_tshirt.glb",
                BotProfile::CyberRunner,
            ),
            ("assets/characters/crowd/ninja.glb", BotProfile::CyberRunner),
            (
                "assets/characters/silver_fox/silver_fox.glb",
                BotProfile::SilverFox,
            ),
            (
                "assets/characters/cyber_runner/cyber_runner.glb",
                BotProfile::CyberRunner,
            ),
            (
                "assets/characters/auntie_mei/auntie_mei.glb",
                BotProfile::CyberRunner,
            ),
            (
                "assets/characters/kieran_vance/kieran_vance.glb",
                BotProfile::CyberRunner,
            ),
            (
                "assets/characters/zero_nine/zero_nine.glb",
                BotProfile::CyberRunner,
            ),
            (
                "assets/characters/big_fai/big_fai.glb",
                BotProfile::CyberRunner,
            ),
        ];
        let mut rng = rand::rng();
        roster.shuffle(&mut rng);

        // Load each GLB once so we never duplicate texture VRAM on 16 GB machines;
        // extra corridor NPCs instantiate lightweight dynamic vertex buffers.
        let mut templates: Vec<Option<RiggedCharacter>> = Vec::with_capacity(roster.len());
        if let Some(renderer) = self.renderer.as_mut() {
            for &(glb_path, _) in &roster {
                templates.push(RiggedCharacter::load(
                    renderer,
                    std::path::Path::new(glb_path),
                ));
            }
        } else {
            templates.resize_with(roster.len(), || None);
        }

        let mut ring = cq::ronan_monument_walk_route();
        for p in &mut ring {
            let hint_y = cq::terrain_y(p.x, p.z);
            p.y = Bot::resolve_spawn_ground_y(&self.physics, p.x, p.z, hint_y);
        }
        let center_y = ring[0].y;
        let plaza_center = Vec3::new(
            ring.iter().map(|p| p.x).sum::<f32>() / ring.len() as f32,
            center_y,
            ring.iter().map(|p| p.z).sum::<f32>() / ring.len() as f32,
        );
        let lots = cq::lot_aabbs();
        let (bmin, bmax) = cq::playable_bounds();
        let is_blocked_xz = |x: f32, z: f32| -> bool {
            if x < bmin.x + 12.0 || x > bmax.x - 12.0 || z < bmin.z + 12.0 || z > bmax.z - 12.0 {
                return true;
            }
            lots.iter().any(|a| {
                x >= a.min.x - 1.5 && x <= a.max.x + 1.5 && z >= a.min.z - 1.5 && z <= a.max.z + 1.5
            })
        };
        let ground_point = |physics: &engine_physics::HybridPhysicsWorld, x: f32, z: f32| -> Vec3 {
            let hint_y = cq::terrain_y(x, z);
            let y = Bot::resolve_spawn_ground_y(physics, x, z, hint_y);
            Vec3::new(x, y, z)
        };

        let talk_a = ring[2];
        let talk_dir = (plaza_center - talk_a).normalize_or_zero();
        let talk_side = Vec3::new(-talk_dir.z, 0.0, talk_dir.x);
        let talk_b = ground_point(
            &self.physics,
            talk_a.x + talk_side.x * 1.45,
            talk_a.z + talk_side.z * 1.45,
        );

        // 5 plaza residents + 16 corridor NPCs north of Jiefangbei -> Hongyadong.
        const PLAZA_SLOTS: usize = 5;
        const CORRIDOR_SLOTS: usize = 16;
        let total_slots = PLAZA_SLOTS + CORRIDOR_SLOTS;
        let mut spawned = 0usize;
        for slot in 0..total_slots {
            let roster_idx = slot % roster.len();
            let profile = roster[roster_idx].1;
            let name = format!("CROWD_{slot:02}");

            let (spawn, route, speed_scale, yaw) = if slot < PLAZA_SLOTS {
                match slot {
                    0 => {
                        let d = talk_b - talk_a;
                        (talk_a, vec![talk_a], 0.0, (-d.x).atan2(-d.z))
                    }
                    1 => {
                        let d = talk_a - talk_b;
                        (talk_b, vec![talk_b], 0.0, (-d.x).atan2(-d.z))
                    }
                    2 => {
                        let mut loop_pts: Vec<Vec3> = ring.iter().rev().copied().collect();
                        loop_pts.rotate_left(3);
                        (loop_pts[0], loop_pts, 0.36, 0.0)
                    }
                    3 => {
                        let mut loop_pts: Vec<Vec3> = ring.to_vec();
                        loop_pts.rotate_left(7);
                        (loop_pts[0], loop_pts, 0.44, 0.0)
                    }
                    _ => {
                        let pos = ring[9 % ring.len()];
                        let d = plaza_center - pos;
                        (pos, vec![pos], 0.0, (-d.x).atan2(-d.z))
                    }
                }
            } else {
                let seed = ((slot - PLAZA_SLOTS) as u32)
                    .wrapping_mul(37)
                    .wrapping_add(13);
                if let Some((raw_spawn, raw_route, spd, face_yaw, _zone)) =
                    bots::sample_cq_corridor_spawn(seed, is_blocked_xz)
                {
                    let grounded_spawn = ground_point(&self.physics, raw_spawn.x, raw_spawn.z);
                    let grounded_route: Vec<Vec3> = raw_route
                        .into_iter()
                        .map(|p| ground_point(&self.physics, p.x, p.z))
                        .collect();
                    (grounded_spawn, grounded_route, spd, face_yaw)
                } else {
                    let pos = ring[(slot * 2 + 1) % ring.len()];
                    let d = plaza_center - pos;
                    (pos, vec![pos], 0.0, (-d.x).atan2(-d.z))
                }
            };

            let index = if let Some(idx) = self.bots.iter().position(|b| b.name == name) {
                self.bots[idx].respawn(&mut self.physics, spawn);
                idx
            } else {
                let idx = self.bots.len();
                self.bots.push(Bot::spawn_with_profile(
                    &mut self.physics,
                    idx as u32,
                    name,
                    Team::T,
                    spawn,
                    1,
                    profile,
                ));
                idx
            };

            let bot = &mut self.bots[index];
            bot.profile = profile;
            bot.weapon = WeaponKind::Deagle;
            bot.hp = 100.0;
            bot.max_hp = 100.0;
            bot.armor = 0.0;
            bot.has_helmet = false;
            bot.neutral_until_attacked = true;
            bot.hide_weapon_until_attacked = true;
            bot.yaw = yaw;
            bot.patrol_route = route;
            bot.patrol_speed_scale = speed_scale;
            bot.waypoint_idx = 1 % bot.patrol_route.len().max(1);
            bot.tint = Vec3::ONE;
            bot.sync_colliders(&mut self.physics);

            if bot.rig.is_none()
                && let Some(renderer) = self.renderer.as_mut()
                && let Some(tpl) = templates[roster_idx].as_ref()
            {
                bot.set_rig(tpl.instantiate(renderer));
                bot.sync_colliders(&mut self.physics);
            }
            spawned += 1;
        }
        println!(
            "[gta] spawned {spawned} CQ crowd NPCs ({PLAZA_SLOTS} plaza + {CORRIDOR_SLOTS} Jiefangbei->Hongyadong corridor, shared 11 GLB materials)"
        );
    }

    /// GTA-style proximity crowd streaming: every 0.75 s, any `CROWD_*` NPC that
    /// falls more than `95 m` behind the player (or dies and lies far away) is
    /// seamlessly recycled onto a nearby corridor spawn zone (preferring
    /// `bots::sample_cq_corridor_spawn` within `22..90 m`) or clear sidewalk
    /// ground `22..56 m` around the player, grounded via physics raycast.
    pub(crate) fn step_cq_crowd_streaming(&mut self, dt: f32) {
        use crate::city_chunks::geography_cq as cq;
        if !cq::active() {
            return;
        }
        self.cq_crowd_timer += dt;
        if self.cq_crowd_timer < 0.75 {
            return;
        }
        self.cq_crowd_timer = 0.0;

        let player_pos = self.player.controller.pos;
        let lots = cq::lot_aabbs();
        let (bmin, bmax) = cq::playable_bounds();
        let mut rng = rand::rng();

        let is_blocked_xz = |x: f32, z: f32| -> bool {
            if x < bmin.x + 12.0 || x > bmax.x - 12.0 || z < bmin.z + 12.0 || z > bmax.z - 12.0 {
                return true;
            }
            lots.iter().any(|a| {
                x >= a.min.x - 1.5 && x <= a.max.x + 1.5 && z >= a.min.z - 1.5 && z <= a.max.z + 1.5
            })
        };
        let ground_point = |physics: &engine_physics::HybridPhysicsWorld, x: f32, z: f32| -> Vec3 {
            let hint_y = cq::terrain_y(x, z);
            let y = Bot::resolve_spawn_ground_y(physics, x, z, hint_y);
            Vec3::new(x, y, z)
        };

        let pick_corridor_near_player = |seed_base: u32| -> Option<(Vec3, Vec<Vec3>, f32, f32)> {
            for attempt in 0..10u32 {
                let seed = seed_base.wrapping_add(attempt.wrapping_mul(19));
                let Some((raw_pos, raw_route, spd, yaw, _zone)) =
                    bots::sample_cq_corridor_spawn(seed, is_blocked_xz)
                else {
                    continue;
                };
                let d_xz = ((raw_pos.x - player_pos.x).powi(2)
                    + (raw_pos.z - player_pos.z).powi(2))
                .sqrt();
                if (22.0..=90.0).contains(&d_xz) {
                    return Some((raw_pos, raw_route, spd, yaw));
                }
            }
            None
        };

        let pick_clear_ground = |rng: &mut rand::rngs::ThreadRng| -> Option<(f32, f32)> {
            for _ in 0..12 {
                let angle = rng.random_range(0.0..std::f32::consts::TAU);
                let dist = rng.random_range(22.0..56.0);
                let x = (player_pos.x + angle.cos() * dist).clamp(bmin.x + 12.0, bmax.x - 12.0);
                let z = (player_pos.z + angle.sin() * dist).clamp(bmin.z + 12.0, bmax.z - 12.0);
                if !is_blocked_xz(x, z) {
                    return Some((x, z));
                }
            }
            None
        };

        let mut recycled = 0usize;
        for i in 0..self.bots.len() {
            if !self.bots[i].name.starts_with("CROWD_") {
                continue;
            }
            let dist_xz = Vec3::new(
                self.bots[i].pos.x - player_pos.x,
                0.0,
                self.bots[i].pos.z - player_pos.z,
            )
            .length();
            if dist_xz <= 95.0 && self.bots[i].alive {
                continue;
            }
            let seed = rng.random_range(0u32..100_000).wrapping_add(i as u32 * 13);
            let (new_pos, route, speed_scale, yaw) = if let Some((
                raw_pos,
                raw_route,
                spd,
                face_yaw,
            )) = pick_corridor_near_player(seed)
            {
                let pos = ground_point(&self.physics, raw_pos.x, raw_pos.z);
                let pts: Vec<Vec3> = raw_route
                    .into_iter()
                    .map(|p| ground_point(&self.physics, p.x, p.z))
                    .collect();
                (pos, pts, spd, face_yaw)
            } else {
                let Some((sx, sz)) = pick_clear_ground(&mut rng) else {
                    continue;
                };
                let pos = ground_point(&self.physics, sx, sz);
                let behavior = rng.random_range(0u8..4);
                let (pts, spd) = match behavior {
                    0 | 1 => {
                        let dir_a = rng.random_range(0.0..std::f32::consts::TAU);
                        let r = rng.random_range(10.0..18.0);
                        let mut pts = Vec::with_capacity(4);
                        for k in 0..4 {
                            let a = dir_a + k as f32 * std::f32::consts::FRAC_PI_2;
                            let px = (pos.x + a.cos() * r).clamp(bmin.x + 12.0, bmax.x - 12.0);
                            let pz = (pos.z + a.sin() * r).clamp(bmin.z + 12.0, bmax.z - 12.0);
                            if !is_blocked_xz(px, pz) {
                                pts.push(ground_point(&self.physics, px, pz));
                            }
                        }
                        if pts.is_empty() {
                            pts.push(pos);
                        }
                        (pts, rng.random_range(0.32..0.52))
                    }
                    _ => (vec![pos], 0.0),
                };
                (pos, pts, spd, rng.random_range(0.0..std::f32::consts::TAU))
            };

            let bot = &mut self.bots[i];
            bot.respawn(&mut self.physics, new_pos);
            bot.hp = 100.0;
            bot.max_hp = 100.0;
            bot.neutral_until_attacked = true;
            bot.hide_weapon_until_attacked = true;
            bot.yaw = yaw;
            bot.patrol_route = route;
            bot.patrol_speed_scale = speed_scale;
            bot.waypoint_idx = 1 % bot.patrol_route.len().max(1);
            bot.sync_colliders(&mut self.physics);
            recycled += 1;
        }
        if recycled > 0 {
            println!(
                "[crowd] recycled {recycled} distant NPC(s) into player radius (corridor/22-56 m)"
            );
        }
    }
}
