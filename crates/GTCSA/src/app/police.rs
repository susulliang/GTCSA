//! Part of `GameApp` (split from `main.rs` so swarm agents can work in parallel).

use super::super::*;

impl GameApp {
    pub(crate) fn sync_gta_police_vehicles(&mut self, tier: crate::modes::HeatTier) {
        use crate::police_response::PoliceVehicleKind;
        let wanted = self
            .police_demo_force
            .or_else(|| PoliceVehicleKind::from_tier(tier));
        // Resolve the GLB first: the Caiman answers 3-star calls, the Bearcat
        // only steps in when the Caiman asset is missing from this build.
        let mut fell_back_from = None;
        let target = wanted.and_then(|wanted| {
            if self.police_vehicle_assets[police_kind_index(wanted)].is_some() {
                Some(wanted)
            } else {
                let fallback = wanted
                    .fallback()
                    .filter(|kind| self.police_vehicle_assets[police_kind_index(*kind)].is_some());
                if fallback.is_some() {
                    fell_back_from = Some(wanted);
                }
                fallback
            }
        });
        // W5: a tier change ends the *dispatch*, not the hull. `end_dispatch`
        // leaves the body where it parked and makes it enterable, so a car the
        // player has not entered never disappears in front of them. Collection
        // is the separate, distance-based policy in `collect_police_hulls`.
        let stars = self.mode_state.gta().map_or(0, |gta| gta.wanted.stars());
        let reason = format!("wanted {stars} stars");
        let stale: Vec<usize> = self
            .police_vehicles
            .iter()
            .enumerate()
            .filter(|(_, actor)| {
                // Never despawn a hull the player is driving.
                let driving =
                    actor.vehicle_id.is_some() && self.vehicles.driven == actor.vehicle_id;
                !driving && actor.rules.is_live() && Some(actor.rules.kind) != target
            })
            .map(|(index, _)| index)
            .collect();
        for index in stale.into_iter().rev() {
            self.end_police_dispatch(index, &reason);
        }
        let Some(kind) = target else {
            return;
        };
        if self
            .police_vehicles
            .iter()
            .any(|actor| actor.rules.kind == kind && actor.rules.is_live())
        {
            return;
        }
        if let Some(missing) = fell_back_from {
            println!(
                "[gta] police {} GLB missing - falling back to {}",
                missing.label(),
                kind.label()
            );
        }
        let player = self.player.controller.pos.to_array();
        let Some(rules) = crate::police_response::PoliceVehicle::spawn(kind, player) else {
            println!(
                "[gta] police {} has no legal lane route - keeping the infantry response",
                kind.label()
            );
            return;
        };
        println!(
            "[gta] police {} dispatched from {} (route {:.1} m, {} officers)",
            kind.label(),
            rules.entry,
            rules.route.length,
            rules.officers
        );
        self.match_state
            .killfeed
            .push((format!("{} RESPONDING", kind.label()), 4.0));
        // B2: the route planner owns the pose, the registry owns the hull. One
        // manager body per unit, occupied by `Ai(unit)` until the crew dismounts.
        let unit_id = self.police_unit_seq;
        self.police_unit_seq = self.police_unit_seq.wrapping_add(1);
        let vehicle_id = self.vehicle_registry.ensure_police(
            &mut self.physics,
            &mut self.vehicles,
            unit_id,
            kind.drive_kind(),
            Vec3::from(rules.pos),
            rules.yaw,
            rules.pos[1],
        );
        if vehicle_id.is_none() {
            println!(
                "[gta] WARN police {} has no registry budget for a hull",
                kind.label()
            );
        } else {
            self.perf.add(Counter::VehicleActivations, 1);
        }
        self.police_vehicles.push(PoliceVehicleActor {
            rules,
            unit_id,
            vehicle_id,
            officers: Vec::new(),
        });
    }

    /// Ends one dispatch without touching its hull (W5).
    ///
    /// The crew stands down, the route planner retires and the registry leaves
    /// the parked body enterable. The actor stays in the list so its abandoned
    /// hull can be reclaimed later by [`Self::collect_police_hulls`].
    pub(crate) fn end_police_dispatch(&mut self, index: usize, reason: &str) {
        let Some(actor) = self.police_vehicles.get(index) else {
            return;
        };
        let unit_id = actor.unit_id;
        let kind = actor.rules.kind;
        let vehicle = actor.vehicle_id;
        let officers = actor.officers.clone();
        self.vehicle_registry
            .end_dispatch(&mut self.vehicles, unit_id);
        if let Some(actor) = self.police_vehicles.get_mut(index) {
            actor.rules.retire();
            actor.officers.clear();
        }
        for bot_index in officers {
            if let Some(bot) = self.bots.get_mut(bot_index) {
                bot.alive = false;
                bot.sync_colliders(&mut self.physics);
            }
        }
        println!(
            "[gta] police {} dispatch ended ({reason}) unit={unit_id} hull={:?} stays enterable",
            kind.label(),
            vehicle
        );
    }

    /// Reclaims abandoned police hulls one at a time (W5).
    ///
    /// The registry owns the whole policy (`!occupied`, not player-driven, no
    /// pending interaction, outside the retire radius, past the grace period),
    /// so this loop only asks and removes the actor when the hull is really
    /// gone. The visual/body is never removed while `collect_police` is false.
    pub(crate) fn collect_police_hulls(&mut self, dt: f32) {
        let player_pos = self.player.controller.pos;
        let pending = self.vehicles.drive_prompt(&self.physics, player_pos);
        let abandoned: Vec<(usize, u32, Option<u32>)> = self
            .police_vehicles
            .iter()
            .enumerate()
            .filter(|(_, actor)| !actor.rules.is_live())
            .map(|(index, actor)| (index, actor.unit_id, actor.vehicle_id))
            .collect();
        let mut collected = Vec::new();
        for (index, unit_id, vehicle) in abandoned {
            let driven = vehicle.is_some() && self.vehicles.driven == vehicle;
            let interacting =
                vehicle.is_some_and(|id| pending.as_ref().is_some_and(|p| p.vehicle_id == id));
            let ctx = crate::vehicles::registry::PoliceCollectContext::new(player_pos, dt)
                .with_driver(driven)
                .with_interaction(interacting);
            if self.vehicle_registry.collect_police(
                &mut self.physics,
                &mut self.vehicles,
                unit_id,
                ctx,
            ) {
                collected.push((index, vehicle));
            }
        }
        for (index, vehicle) in collected.into_iter().rev() {
            // W2: the body is gone, so hand its lane slot back to the pool.
            if let (Some(id), Some(pool)) = (vehicle, self.ambient_traffic.as_mut()) {
                self.vehicles.release_traffic(pool, id);
            }
            let actor = self.police_vehicles.remove(index);
            println!(
                "[gta] police {} hull collected unit={} (out of range and unoccupied)",
                actor.rules.kind.label(),
                actor.unit_id
            );
        }
    }

    /// W1: lead officer of the first deployed patrol crew.
    pub(crate) fn police_lead_candidate(&self) -> Option<(u32, usize)> {
        use crate::police_response::PolicePhase;
        self.police_vehicles
            .iter()
            .filter(|actor| actor.rules.is_live() && actor.rules.phase == PolicePhase::Dismounted)
            .find_map(|actor| {
                actor
                    .officers
                    .iter()
                    .copied()
                    .find(|slot| self.bots.get(*slot).is_some_and(|bot| bot.alive))
                    .map(|slot| (actor.unit_id, slot))
            })
    }

    /// Sets every officer of one unit to `HoldFire` or `Lethal` (W1).
    pub(crate) fn set_officer_engagement(&mut self, unit_id: u32, lethal: bool) {
        use crate::bots::RulesOfEngagement;
        let mode = if lethal {
            RulesOfEngagement::Lethal
        } else {
            RulesOfEngagement::HoldFire
        };
        for actor in &self.police_vehicles {
            if actor.unit_id != unit_id {
                continue;
            }
            for slot in &actor.officers {
                if let Some(bot) = self.bots.get_mut(*slot)
                    && bot.engagement != mode
                {
                    bot.set_engagement(mode);
                }
            }
        }
    }

    /// True when the player's view direction points at `target` inside `range`.
    pub(crate) fn aim_within(&self, target: Vec3, range: f32, cos_half_angle: f32) -> bool {
        let to = target + Vec3::Y * 1.2 - self.player.controller.eye_pos();
        if to.length() > range || to.length_squared() < 0.01 {
            return false;
        }
        let forward = self.player.forward();
        forward.normalize_or_zero().dot(to.normalize_or_zero()) >= cos_half_angle
    }

    /// The existing GTA safe respawn, reused by the W1 arrest outcome.
    pub(crate) fn gta_safe_respawn(&mut self) {
        let spawn = self
            .map
            .as_ref()
            .map(|map| self.gta_spawn_point(&map.spawn_ct))
            .unwrap_or(Vec3::new(-0.8, 0.25, -42.0));
        crate::modes::respawn_gta(&mut self.player, spawn);
    }

    /// W1: one fixed step of the low-heat police encounter.
    ///
    /// The host gathers what the rules cannot see (lead officer, line of sight,
    /// aim/fire, arrival) and applies the single event they return. The state is
    /// host-local: no wire field in `GtaNetState` changes.
    pub(crate) fn step_police_encounter(&mut self, dt: f32) {
        use crate::police_response::{
            GTA_POLICE_CHALLENGE_RANGE_M, GTA_POLICE_SAME_LEVEL_M, PoliceContactEvent,
            PoliceContactInput, PoliceContactPhase, PoliceEncounter,
        };
        // The pinned heat floor only lives while a challenge is being enforced,
        // so every early return below drops it before it can outlive contact.
        if let Some(gta) = self.mode_state.gta_mut() {
            gta.wanted.held_floor = None;
        }
        let Some((tier, stars)) = self
            .mode_state
            .gta()
            .map(|gta| (gta.wanted.tier(), gta.wanted.stars()))
        else {
            self.police_encounter = None;
            return;
        };
        // Keep one encounter per dispatch: re-target only when the unit ends.
        // A new encounter only starts on the low-heat investigate tier while the
        // meter is actually wanted; anything hotter goes straight to the
        // existing hostile response.
        if self.police_encounter.is_none()
            && (stars == 0 || tier != crate::modes::HeatTier::PatrolInvestigate)
        {
            return;
        }
        let lead = match self.police_encounter.as_ref() {
            Some(encounter) => Some((encounter.unit_id, encounter.officer)),
            None => self.police_lead_candidate(),
        };
        let Some((unit_id, officer)) = lead else {
            if let Some(old) = self.police_encounter.take() {
                self.set_officer_engagement(old.unit_id, true);
            }
            return;
        };
        if self
            .police_encounter
            .as_ref()
            .is_none_or(|encounter| encounter.unit_id != unit_id)
        {
            if let Some(old) = self.police_encounter.take() {
                self.set_officer_engagement(old.unit_id, true);
            }
            self.police_encounter = Some(PoliceEncounter::new(unit_id, officer));
            println!("[gta] POLICE encounter opened unit={unit_id} officer={officer}");
        }
        let player_pos = self.player.controller.pos;
        let Some(officer_pos) = self.bots.get(officer).map(|bot| bot.pos) else {
            self.police_encounter = None;
            return;
        };
        let eye = officer_pos + Vec3::Y * 1.5;
        let chest = player_pos + Vec3::Y * 1.2;
        let to_player = chest - eye;
        let line_of_sight = engine_physics::cast_ray_world(
            &self.physics,
            eye,
            to_player,
            to_player.length().max(0.05),
        )
        .is_none();
        let aiming_at_officer = self.player.aiming && self.aim_within(officer_pos, 25.0, 0.5);
        let fired_at_officer = self.police_contact_shot && self.aim_within(officer_pos, 40.0, 0.75);
        let input = PoliceContactInput {
            dt,
            player_pos: player_pos.to_array(),
            officer_pos: officer_pos.to_array(),
            line_of_sight,
            aiming_at_officer,
            fired_at_officer,
            tier,
            stars,
            // Only a deployed crew reaches this loop, so the unit has arrived.
            arrived: true,
        };
        let step = match self.police_encounter.as_mut() {
            Some(encounter) => encounter.step(&input),
            None => return,
        };
        // Approach, challenge and pursuit stay non-lethal; only the hostile
        // hand-over restores the officers' standing rules of engagement.
        self.set_officer_engagement(unit_id, step.phase == PoliceContactPhase::Hostile);
        if let Some(text) = step.challenge {
            self.match_state.killfeed.push((text.to_string(), 5.0));
            self.match_state.status_banner = text.to_string();
            self.audio.play_2d(SoundId::HitmarkerBody, -8.0);
            println!(
                "[gta] POLICE challenge unit={unit_id} window={:.1}s",
                step.window_left
            );
        }
        match step.event {
            Some(PoliceContactEvent::Arrested { unit_id: arrested }) => {
                // Rules clear the heat, the existing HeatCleared handler
                // withdraws the response, and the safe respawn runs exactly once
                // because the encounter is cleared right here.
                let events = self
                    .mode_state
                    .gta_mut()
                    .map(|gta| gta.on_arrest())
                    .unwrap_or_default();
                self.apply_gta_events(events);
                self.match_state
                    .killfeed
                    .push((String::from("ARRESTED"), 6.0));
                self.match_state.status_banner = String::from("ARRESTED - WANTED HEAT CLEARED");
                self.gta_safe_respawn();
                self.police_encounter = None;
                println!("[gta] POLICE arrested unit={arrested} heat cleared - one safe respawn");
            }
            Some(PoliceContactEvent::Cancelled(reason)) => {
                self.match_state
                    .killfeed
                    .push((format!("POLICE {}", reason.label()), 3.5));
                println!(
                    "[gta] POLICE encounter cancelled ({}) unit={unit_id}",
                    reason.label()
                );
            }
            Some(PoliceContactEvent::StoodDown) => {
                self.set_officer_engagement(unit_id, true);
                self.police_encounter = None;
                println!("[gta] POLICE stood down (heat cleared) unit={unit_id}");
            }
            Some(PoliceContactEvent::Challenged) | None => {}
        }
        // Pin the tier that opened the contact while the player is still
        // compliant, in range, on the same deck and in sight: otherwise decay
        // clears the star inside the 4 s window and the response stands down
        // before it can arrest. Flight, aim, fire and the hostile hand-over all
        // resolve to `None`, which hands the meter back to normal decay.
        let stars_now = self
            .mode_state
            .gta()
            .map(|gta| gta.wanted.stars())
            .unwrap_or(0);
        let held = police_heat_floor(
            step.phase,
            !aiming_at_officer && !fired_at_officer,
            officer_pos.distance(player_pos) <= GTA_POLICE_CHALLENGE_RANGE_M,
            (player_pos.y - officer_pos.y).abs() <= GTA_POLICE_SAME_LEVEL_M,
            line_of_sight,
            stars_now,
        );
        if let Some(gta) = self.mode_state.gta_mut() {
            gta.wanted.held_floor = held;
        }
    }

    /// Despawns one unit: hands its hull back to the registry and drops the crew.
    ///
    /// W5 keeps this only for the mode-exit hard reset; a wanted **tier change**
    /// goes through [`Self::end_police_dispatch`] so the car stays parked.
    pub(crate) fn withdraw_police_vehicle(&mut self, index: usize, reason: &str) {
        if index >= self.police_vehicles.len() {
            return;
        }
        let mut actor = self.police_vehicles.remove(index);
        actor.rules.retire();
        self.vehicle_registry
            .release_police(&mut self.physics, &mut self.vehicles, actor.unit_id);
        for bot_index in actor.officers.drain(..) {
            if let Some(bot) = self.bots.get_mut(bot_index) {
                bot.alive = false;
                bot.sync_colliders(&mut self.physics);
            }
        }
        println!(
            "[gta] police {} withdrawn ({reason})",
            actor.rules.kind.label()
        );
    }

    /// One fixed step of the response fleet: drive, park, deploy, stay as cover.
    ///
    /// `police_response::PoliceVehicle` stays the route planner; its pose is
    /// handed to the registry's manager-owned rapier body every step, so the
    /// hull is a single collider the player can enter after the crew dismounts.
    pub(crate) fn tick_gta_police(&mut self, dt: f32) {
        if self.police_vehicles.is_empty() {
            return;
        }
        let player = self.player.controller.pos.to_array();
        let mut dismounts: Vec<(usize, Vec<Vec3>)> = Vec::new();
        for (index, actor) in self.police_vehicles.iter_mut().enumerate() {
            // W5: an ended dispatch keeps its hull parked; nothing drives it.
            if !actor.rules.is_live() {
                continue;
            }
            // A player who entered the hull owns its pose now.
            if actor.vehicle_id.is_some() && self.vehicles.driven == actor.vehicle_id {
                continue;
            }
            for event in actor.rules.tick(dt, player, None) {
                if let crate::police_response::PoliceEvent::Dismount { count, positions } = event {
                    dismounts.push((
                        index,
                        positions
                            .iter()
                            .take(count as usize)
                            .map(|pos| Vec3::from(*pos))
                            .collect(),
                    ));
                }
            }
        }
        for index in 0..self.police_vehicles.len() {
            let actor = &self.police_vehicles[index];
            if !actor.rules.is_live() {
                continue;
            }
            if actor.vehicle_id.is_some() && self.vehicles.driven == actor.vehicle_id {
                continue;
            }
            let pos = Vec3::from(actor.rules.pos);
            let yaw = actor.rules.yaw;
            self.vehicle_registry.sync_police_pose(
                &mut self.physics,
                &self.vehicles,
                actor.unit_id,
                pos,
                yaw,
            );
        }
        for (index, positions) in dismounts {
            let Some(kind) = self.police_vehicles.get(index).map(|a| a.rules.kind) else {
                continue;
            };
            self.hand_over_police_hull(index);
            self.deploy_police_officers(index, kind, &positions);
            self.match_state.killfeed.push((
                format!("{} - {} OFFICERS DEPLOYED", kind.label(), positions.len()),
                4.5,
            ));
            self.alert_gta_guards(self.player.controller.pos, 24.0);
        }
        // W5: reclaim abandoned hulls that are far, unoccupied and unseen.
        self.collect_police_hulls(dt);
    }

    /// Hands the parked hull from the route planner to the player: the body
    /// stays exactly where it stopped and the occupant becomes `Empty`, so the
    /// PatrolCar / Caiman / Bearcat is enterable through the normal `[E]` path.
    pub(crate) fn hand_over_police_hull(&mut self, index: usize) {
        let Some(actor) = self.police_vehicles.get(index) else {
            return;
        };
        let pos = Vec3::from(actor.rules.pos);
        let yaw = actor.rules.yaw;
        let unit_id = actor.unit_id;
        self.vehicle_registry.sync_police_pose(
            &mut self.physics,
            &self.vehicles,
            unit_id,
            pos,
            yaw,
        );
        let Some(vehicle_id) = actor.vehicle_id else {
            return;
        };
        self.vehicle_registry
            .set_occupant(&mut self.vehicles, vehicle_id, Occupant::Empty);
        println!(
            "[gta] police {} handed over (vehicle {} enterable)",
            actor.rules.kind.label(),
            vehicle_id
        );
    }

    /// Spawns the crew as hostile bots with the `police` / `police_tactical` rig.
    pub(crate) fn deploy_police_officers(
        &mut self,
        index: usize,
        kind: crate::police_response::PoliceVehicleKind,
        positions: &[Vec3],
    ) {
        use crate::police_response::PoliceVehicleKind;
        let (profile, tint) = match kind {
            PoliceVehicleKind::PatrolCar => (BotProfile::Assault, Vec3::new(0.36, 0.42, 0.62)),
            PoliceVehicleKind::Caiman | PoliceVehicleKind::Bearcat => {
                (BotProfile::CyberSwat, Vec3::new(0.24, 0.27, 0.34))
            }
        };
        let mut slots = Vec::new();
        for (n, pos) in positions.iter().enumerate() {
            let slot = self.bots.len();
            let mut bot = Bot::spawn(
                &mut self.physics,
                slot as u32,
                format!("{} {}", kind.officer_asset().to_uppercase(), n + 1),
                Team::T,
                *pos + Vec3::Y * 0.05,
                0,
            );
            bot.profile = profile;
            bot.weapon = profile.default_weapon();
            bot.hp = profile.max_hp();
            bot.max_hp = profile.max_hp();
            bot.armor = profile.armor();
            bot.has_helmet = !matches!(kind, PoliceVehicleKind::PatrolCar);
            bot.body_scale = 1.0;
            bot.tint = tint;
            bot.role = match kind {
                PoliceVehicleKind::PatrolCar => SquadRole::Flanker,
                PoliceVehicleKind::Caiman | PoliceVehicleKind::Bearcat => SquadRole::Suppressor,
            };
            bot.fire_cooldown = 0.8 + n as f32 * 0.25;
            bot.sync_colliders(&mut self.physics);
            self.bots.push(bot);
            slots.push(slot);
        }
        if let (Some(renderer), Some(template)) = (
            self.renderer.as_mut(),
            self.police_officer_templates[police_kind_index(kind)].as_ref(),
        ) {
            for slot in &slots {
                let rig = template.instantiate(renderer);
                self.bots[*slot].set_rig(rig);
            }
        }
        if let Some(actor) = self.police_vehicles.get_mut(index) {
            actor.officers.extend(slots);
        }
        println!(
            "[gta] police {} deployed {} {} officers",
            kind.label(),
            positions.len(),
            kind.officer_asset()
        );
    }

    /// `--gta-police-demo`: parks a responding unit on the Des Voeux tram stop
    /// and deploys the crew for the Phase 5 captures.
    pub(crate) fn stage_gta_police_demo(&mut self, demo: GtaPoliceDemo) {
        use crate::police_response::{PolicePhase, PoliceVehicleKind};
        // Clear the ambient gang patrols so the capture shows the police unit and
        // its crew instead of a firefight in the background.
        let bystanders: Vec<usize> = self
            .gta_gang_bots
            .iter()
            .map(|tracked| tracked.bot_index)
            .collect();
        for index in bystanders {
            if let Some(bot) = self.bots.get_mut(index) {
                bot.alive = false;
                bot.sync_colliders(&mut self.physics);
            }
        }
        let kind = match demo {
            GtaPoliceDemo::Patrol => PoliceVehicleKind::PatrolCar,
            GtaPoliceDemo::Caiman => PoliceVehicleKind::Caiman,
            GtaPoliceDemo::Bearcat => PoliceVehicleKind::Bearcat,
        };
        let stars = match kind {
            PoliceVehicleKind::PatrolCar => 2,
            _ => 3,
        };
        // Pin the demo to this vehicle even though the live tier would pick the
        // Caiman, so the Bearcat fallback path stays capturable.
        self.police_demo_force = Some(kind);
        if let Some(gta) = self.mode_state.gta_mut() {
            gta.wanted.escalate_stars(stars);
        }
        let tier = self
            .mode_state
            .gta()
            .map(|gta| gta.wanted.tier())
            .unwrap_or_default();
        self.sync_gta_police_vehicles(tier);
        let slot = match self
            .police_vehicles
            .iter()
            .position(|actor| actor.rules.kind == kind)
            .or_else(|| {
                self.police_vehicles
                    .iter()
                    .position(|actor| actor.rules.is_live())
            }) {
            Some(slot) => slot,
            None => {
                println!("[gta] WARN police demo could not dispatch {}", kind.label());
                return;
            }
        };
        // The staged unit may be the fallback vehicle when the requested GLB is
        // missing; use its actual kind for the crew, cover box and log.
        let kind = self.police_vehicles[slot].rules.kind;
        let waypoints = crate::map_hk_cyberpunk::v022_gta_anchors::cash_route_waypoints();
        // Park between the tram-stop and market beats, clear of the shelter so
        // the capture shows the hull, its wheels and the deployed crew.
        let spot = waypoints
            .get(3)
            .map(|waypoint| waypoint.anchor.pos)
            .unwrap_or(Vec3::new(-50.0, 0.1, -14.95));
        let yaw = std::f32::consts::FRAC_PI_2;
        {
            let actor = &mut self.police_vehicles[slot];
            actor.rules.pos = [spot.x - 5.0, spot.y + 0.02, spot.z];
            actor.rules.yaw = yaw;
            actor.rules.speed = 0.0;
            actor.rules.wheel_spin = 0.35;
            actor.rules.steer = 0.0;
            actor.rules.phase = PolicePhase::Dismounted;
        }
        // Capture staging: the real dismount uses both flanks, but that hides one
        // officer behind the hull from this camera, so the demo steps the crew out
        // along the near flank in a staggered line.
        let base = Vec3::from(self.police_vehicles[slot].rules.pos);
        let forward = Vec3::new(yaw.sin(), 0.0, yaw.cos());
        let right = Vec3::new(forward.z, 0.0, -forward.x);
        let positions: Vec<Vec3> = {
            let count = self.police_vehicles[slot].rules.officers as usize;
            (0..count)
                .map(|index| {
                    let row = (index / 2) as f32;
                    base - forward * (0.8 + row * 1.5) - right * (2.0 + (index % 2) as f32 * 1.2)
                })
                .collect()
        };
        // Move the registry-owned hull to the staged pose and hand it over, so
        // the demo capture shows the same enterable body a live dismount leaves.
        {
            let pos = Vec3::from(self.police_vehicles[slot].rules.pos);
            let unit_id = self.police_vehicles[slot].unit_id;
            self.vehicle_registry.sync_police_pose(
                &mut self.physics,
                &self.vehicles,
                unit_id,
                pos,
                yaw,
            );
        }
        self.hand_over_police_hull(slot);
        self.deploy_police_officers(slot, kind, &positions);
        self.player.respawn(base + right * 40.0 + Vec3::Y * 0.05);
        // Rear three-quarter view: the crew dismounts behind the hull, so this is
        // where the officers and the light bar both read.
        let camera = base - forward * 7.5 - right * 5.0 + Vec3::Y * 2.9;
        let target = base + Vec3::Y * 1.1;
        let (cam_yaw, cam_pitch) = look_at_ypr(camera, target);
        if self.cam_override.is_none() {
            self.cam_override = Some((camera, cam_yaw, cam_pitch));
        }
        println!(
            "[gta] police demo {} {} at ({:.1},{:.1}) with {} officers",
            kind.label(),
            self.police_vehicles[slot].rules.phase.label(),
            base.x,
            base.z,
            positions.len()
        );
    }
}
