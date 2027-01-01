//! Part of `GameApp` (split from `main.rs` so swarm agents can work in parallel).

use super::super::*;

impl GameApp {
    /// Samples the generated lane route against the live map and logs the
    /// route-validation report (drivable surface, building clearance, slope,
    /// turn radius, all six cash-route anchors).
    pub(crate) fn validate_gta_transport_route(&self) {
        let Some(route) = self
            .mode_state
            .gta()
            .and_then(|gta| gta.transport())
            .map(|transport| transport.route.clone())
        else {
            return;
        };
        use crate::lane_graph::{AuthoredRoadSource, LaneSource};
        let corridors = AuthoredRoadSource.corridors();
        let empty = Vec::new();
        let aabbs = self
            .map
            .as_ref()
            .map(|map| &map.static_aabbs)
            .unwrap_or(&empty);
        let validation = lane_graph::validate_route(&route, &corridors, &self.physics, aabbs);
        println!("[route] {}", validation.summary());
        if let Some(report) = &validation.report {
            println!(
                "[route] samples={} length={:.1}m max_slope={:.1}deg min_turn_radius={} stops={}/{} corridors={} junction_turns={}",
                report.samples,
                report.length,
                report.max_slope_deg,
                if report.min_turn_radius.is_finite() {
                    format!("{:.1}m", report.min_turn_radius)
                } else {
                    String::from("none")
                },
                report.stops_reached,
                route.stop_ids.len(),
                report.corridors_used,
                report.junction_turns
            );
        }
        for violation in validation.violations.iter().take(6) {
            eprintln!(
                "[route] FAIL segment {} sample {} at {:?}: {}",
                violation.segment, violation.sample, violation.pos, violation.reason
            );
        }
        for warning in validation.warnings.iter().take(6) {
            eprintln!(
                "[route] WARN segment {} sample {} at {:?}: {}",
                warning.segment, warning.sample, warning.pos, warning.reason
            );
        }
    }

    /// Boots the Phase 4b armoured cash van at the first `cash_route()` beat.
    pub(crate) fn spawn_gta_transport(&mut self) {
        let spawned = self
            .mode_state
            .gta_mut()
            .is_some_and(|gta| gta.spawn_transport());
        if spawned {
            println!(
                "[gta] armored transport spawned at cash_route_tram_depot_gate ({} beats)",
                crate::map_hk_cyberpunk::v022_gta_anchors::cash_route_waypoints().len()
            );
        }
    }

    /// Registers the Phase 3b register/safe/CCTV/box/breaker/bribe props from the
    /// merged Phase 3a catalogue and keeps their world anchors for prompts,
    /// holding and shot interaction.
    pub(crate) fn register_gta_robbery_props(&mut self) {
        let specs = crate::modes::robbery_specs();
        let Some(gta) = self.mode_state.gta_mut() else {
            return;
        };
        gta.clear_props();
        let ids = gta.register_specs(&specs);
        self.gta_prop_sites = specs
            .iter()
            .zip(ids)
            .map(|(spec, id)| GtaPropSite {
                id,
                kind: spec.kind,
                anchor_id: spec.anchor_id.clone(),
                label: spec.label.clone(),
                pos: Vec3::from(spec.pos),
                mount_height: spec.mount_height,
                cash: spec.cash,
            })
            .collect();
        println!(
            "[gta] robbery props {} (registers={} safes={} cctv={} boxes={} breakers={} terminals={})",
            self.gta_prop_sites.len(),
            specs
                .iter()
                .filter(|s| s.kind == RobberyPropKind::Register)
                .count(),
            specs
                .iter()
                .filter(|s| s.kind == RobberyPropKind::Safe)
                .count(),
            specs
                .iter()
                .filter(|s| s.kind == RobberyPropKind::Camera)
                .count(),
            specs
                .iter()
                .filter(|s| s.kind == RobberyPropKind::SecurityBox)
                .count(),
            specs
                .iter()
                .filter(|s| s.kind == RobberyPropKind::Breaker)
                .count(),
            specs
                .iter()
                .filter(|s| s.kind == RobberyPropKind::BribeTerminal)
                .count(),
        );
    }

    /// Applies the Phase 3b screenshot/QA hooks after registration.
    pub(crate) fn apply_gta_demo_setup(&mut self) {
        // `--gta-view` teleports to any Phase 3a anchor (gang/event captures).
        if let Some(anchor_id) = self.gta_view_debug.clone() {
            if let Some(anchor) =
                crate::map_hk_cyberpunk::v022_gta_anchors::anchor_by_id(&anchor_id)
            {
                let stand = anchor.pos + gta_view_offset(&anchor_id);
                self.player.respawn(stand);
                let to = anchor.pos - stand;
                self.player.yaw = (-to.x).atan2(-to.z);
                self.player.body_yaw = to.x.atan2(to.z);
            }
        }
        if let Some(anchor_id) = self.gta_prop_debug.clone() {
            if let Some(site) = self
                .gta_prop_sites
                .iter()
                .find(|site| site.anchor_id == anchor_id)
                .cloned()
            {
                let stand = site.pos + Vec3::new(1.1, 0.05, 1.1);
                self.player.respawn(stand);
                let to = site.pos - stand;
                self.player.yaw = (-to.x).atan2(-to.z);
                self.player.body_yaw = to.x.atan2(to.z);
            }
        }
        if self.gta_disable_demo {
            let target = self
                .gta_prop_sites
                .iter()
                .find(|site| site.anchor_id == self.gta_prop_debug.clone().unwrap_or_default())
                .or_else(|| {
                    self.gta_prop_sites
                        .iter()
                        .find(|site| site.kind.is_security_device())
                })
                .cloned();
            if let Some(site) = target {
                let disabled = self
                    .mode_state
                    .gta_mut()
                    .map(|gta| gta.disable_prop(site.id))
                    .unwrap_or(false);
                if disabled {
                    self.match_state
                        .killfeed
                        .push((format!("{} DISABLED - ALARM LINK CUT", site.label), 6.0));
                }
            }
        }
        if self.gta_alarm_demo {
            let target = self
                .gta_prop_sites
                .iter()
                .find(|site| site.anchor_id == self.gta_prop_debug.clone().unwrap_or_default())
                .or_else(|| {
                    self.gta_prop_sites
                        .iter()
                        .find(|site| site.kind == RobberyPropKind::Register)
                })
                .cloned();
            if let Some(site) = target {
                let outcome = self
                    .mode_state
                    .gta_mut()
                    .and_then(|gta| gta.breach_prop(site.id));
                if let Some(outcome) = outcome {
                    // The lock shot itself is a gunshot: +1 wanted star.
                    let events = self
                        .mode_state
                        .gta_mut()
                        .map(|gta| gta.on_gunshot())
                        .unwrap_or_default();
                    self.apply_gta_events(events);
                    self.match_state.killfeed.push((
                        format!(
                            "LOUD ALARM - {} CRACKED +${} - WANTED +1",
                            site.label, outcome.cash
                        ),
                        7.0,
                    ));
                    self.alert_gta_guards(site.pos, 26.0);
                    self.flush_gta_profile();
                }
            }
        }
        if let Some(demo) = self.gta_transport_demo {
            self.stage_gta_transport_demo(demo);
        }
        if let Some(demo) = self.gta_police_demo {
            self.stage_gta_police_demo(demo);
        }
    }

    /// `--gta-transport-demo`: parks the van on a Des Voeux beat and optionally
    /// springs the ambush / tears the doors open for the screenshot harness.
    pub(crate) fn stage_gta_transport_demo(&mut self, demo: GtaTransportDemo) {
        use crate::map_hk_cyberpunk::v022_gta_anchors::cash_route_waypoints;
        let route = cash_route_waypoints();
        let route_index = 2usize;
        let Some(route_waypoint) = route.get(route_index).map(|w| w.anchor.pos) else {
            return;
        };
        // `enroute` poses the van part-way down the planned lane route so the
        // capture shows it on a real road surface, not on a scripted anchor.
        let (waypoint, yaw, beat) = match demo {
            GtaTransportDemo::EnRoute => {
                let transport = self.mode_state.gta().and_then(|gta| gta.transport());
                let points = transport
                    .map(|t| t.route.points.clone())
                    .unwrap_or_default();
                // Pick the longest straight leg so the capture shows the van
                // driving down a carriageway rather than mid-hairpin.
                let mut best = (0.0f32, 0usize);
                for i in 0..points.len().saturating_sub(1) {
                    let dx = (points[i + 1][0] - points[i][0]).abs();
                    if dx > best.0 {
                        best = (dx, i);
                    }
                }
                let index = best.1.min(points.len().saturating_sub(2));
                let a = points
                    .get(index)
                    .map(|p| Vec3::from(*p))
                    .unwrap_or(route_waypoint);
                let b = points
                    .get(index + 1)
                    .map(|p| Vec3::from(*p))
                    .unwrap_or(a + Vec3::X * 4.0);
                let delta = b - a;
                let beat = transport
                    .map(|t| t.route.stops.iter().filter(|stop| **stop <= index).count())
                    .unwrap_or(0);
                (a, delta.x.atan2(delta.z), beat)
            }
            _ => (route_waypoint, std::f32::consts::PI, route_index + 1),
        };
        if let Some(gta) = self.mode_state.gta_mut() {
            if let Some(transport) = gta.transport_mut() {
                transport.pos = waypoint.to_array();
                transport.yaw = yaw;
                transport.beat = beat.min(route.len().saturating_sub(1));
                // Hold the van still for the capture frames.
                transport.wait_secs = 120.0;
                transport.demo_hold = true;
            }
            match demo {
                GtaTransportDemo::EnRoute => {}
                GtaTransportDemo::Escort => {
                    gta.ambush_transport();
                }
                GtaTransportDemo::Doors => {
                    gta.ambush_transport();
                    gta.damage_transport_doors(9_999.0);
                }
            }
        }
        self.sync_gta_transport_escorts();
        println!(
            "[gta] transport demo {:?} at ({:.1},{:.1}) yaw {:.2} beat {}",
            demo, waypoint.x, waypoint.z, yaw, beat
        );
        let forward = Vec3::new(yaw.sin(), 0.0, yaw.cos());
        let right = Vec3::new(forward.z, 0.0, -forward.x);
        // The doors capture needs a clear view of the cargo, so the escort
        // detail is staged at the front of the cab instead of on the spill.
        if demo == GtaTransportDemo::Doors {
            let escort_ids: Vec<u32> = self
                .mode_state
                .gta()
                .and_then(|gta| gta.transport().map(|t| t.escorts.clone()))
                .unwrap_or_default();
            let placements: Vec<(usize, Vec3)> = self
                .gta_gang_bots
                .iter()
                .filter(|tracked| escort_ids.contains(&tracked.cohort_id))
                .enumerate()
                .map(|(n, tracked)| {
                    (
                        tracked.bot_index,
                        waypoint + forward * 6.0 + right * (n as f32 * 1.5 - 2.0),
                    )
                })
                .collect();
            for (index, pos) in placements {
                if let Some(bot) = self.bots.get_mut(index) {
                    bot.pos = pos;
                    bot.vel = Vec3::ZERO;
                    bot.alive = true;
                    bot.sync_colliders(&mut self.physics);
                }
            }
        }
        // Park the player out of frame; the capture uses the free camera.
        let stand = waypoint + right * 26.0;
        self.player.respawn(stand + Vec3::Y * 0.05);
        let (camera, target) = match demo {
            GtaTransportDemo::EnRoute => (
                // Stand on the carriageway behind the van so the captured
                // frame shows it on the tramway rather than behind the
                // north-side shopfronts and lamp posts.
                waypoint + forward * 9.0 + right * 3.0 + Vec3::Y * 2.8,
                waypoint + Vec3::Y * 1.3,
            ),
            GtaTransportDemo::Doors => (
                waypoint - forward * 4.5 - right * 6.0 + Vec3::Y * 3.4,
                waypoint - forward * 0.5 + Vec3::Y * 1.0,
            ),
            GtaTransportDemo::Escort => (
                waypoint - right * 8.5 + Vec3::Y * 3.2,
                waypoint - forward * 3.8 - right * 1.5 + Vec3::Y * 1.1,
            ),
        };
        let (cam_yaw, cam_pitch) = look_at_ypr(camera, target);
        if self.cam_override.is_none() {
            self.cam_override = Some((camera, cam_yaw, cam_pitch));
        }
        self.alert_gta_guards(waypoint, 30.0);
    }

    /// Silent-alarm response: nearby guards go to combat on the robbery site.
    pub(crate) fn alert_gta_guards(&mut self, pos: Vec3, radius: f32) {
        alert_bots(&mut self.bots, pos, radius);
    }

    /// World-space barrel tip of the locally held weapon. First person uses the
    /// viewmodel transform, third person the rigged hand/weapon matrix; both are
    /// the actual gun model, never the camera.
    pub(crate) fn player_muzzle_tip(
        player: &LocalPlayer,
        rig: Option<&RiggedCharacter>,
        kind: WeaponKind,
    ) -> Option<Vec3> {
        let local = kind.muzzle_tip();
        if player.camera_mode == CameraMode::FirstPerson {
            let model = viewmodel_matrix(
                player.controller.eye_pos(),
                player.yaw + player.recoil_yaw,
                player.pitch + player.recoil_pitch,
                player.viewmodel_kick,
                player.walk_phase,
                kind,
            );
            return Some(model.transform_point3(local));
        }
        let rig = rig?;
        let char_world = Mat4::from_translation(player.controller.visual_feet_pos())
            * Mat4::from_rotation_y(player.body_yaw);
        let weapon = rig.weapon_hand_matrix(
            char_world,
            kind == WeaponKind::Knife,
            kind == WeaponKind::Deagle,
        );
        Some(weapon.transform_point3(local))
    }

    /// GTA sandbox spawn: the Des Voeux storefront pavement on the HK map, so a
    /// wasted player wakes inside the open city instead of the v0.2.0 CT plaza.
    /// Imported levels keep their own CT spawn.
    pub(crate) fn gta_spawn_point(&self, fallback: &Vec3) -> Vec3 {
        if self.match_state.map_name == "HK CYBERPUNK" {
            if let Some(spawn) = crate::map_hk_cyberpunk::gta_spawn_point() {
                return spawn;
            }
        }
        *fallback
    }

    /// Places the four Fixers at their catalogue anchors with the v0.2.2
    /// `assets/characters/<id>/<id>.glb` rigs (17 bones, 1.80 m, one draw call).
    /// Falls back to the older character templates only if a GLB is missing.
    pub(crate) fn spawn_gta_fixers(&mut self) {
        use crate::map_hk_cyberpunk::v022_gta_anchors as anchors;
        use crate::modes::FixerId;
        const FIXER_ID_BASE: u32 = 9_001;
        for index in 0..anchors::fixers().len() {
            remove_remote_player(
                &mut self.physics,
                &mut self.remotes,
                FIXER_ID_BASE + index as u32,
            );
        }
        let street = self.gta_spawn_point(&self.player.controller.pos);
        let fallback_choices = [
            CharacterChoice::Punk,
            CharacterChoice::Swat,
            CharacterChoice::SciFi,
            CharacterChoice::Botty,
        ];
        let (Some(renderer), Some(templates)) =
            (self.renderer.as_mut(), self.fixer_templates.as_ref())
        else {
            return;
        };
        let mut spawned = Vec::new();
        for (index, fixer) in anchors::fixers()
            .iter()
            .take(FixerId::ALL.len())
            .enumerate()
        {
            let pos = fixer.anchor.pos;
            let facing = street - pos;
            let body_yaw = facing.x.atan2(facing.z);
            let rig = match templates.get(index).and_then(|t| t.as_ref()) {
                Some(template) => Some(template.instantiate(renderer)),
                None => self
                    .char_templates
                    .as_ref()
                    .and_then(|t| t.instantiate(renderer, fallback_choices[index])),
            };
            let id = FIXER_ID_BASE + index as u32;
            let remote = RemotePlayer::spawn_fixer(
                &mut self.physics,
                rig,
                id,
                FixerId::ALL[index].display_name().to_string(),
                pos,
                body_yaw,
            );
            spawned.push((id, remote));
        }
        for (id, remote) in spawned {
            self.remotes.insert(id, remote);
        }
    }

    /// v0.2.2 screenshot harness: stages the three new characters with a fixed
    /// camera so height, silhouette and boss HUD can be compared in-engine.
    pub(crate) fn stage_character_demo(&mut self) {
        use crate::map_hk_cyberpunk::v022_gta_anchors as anchors;
        let Some(demo) = self.character_demo else {
            return;
        };
        let anchor_id = match demo {
            CharacterDemo::SilverFox | CharacterDemo::Aim => "mission_inspection_rooftop",
            CharacterDemo::Height | CharacterDemo::Runner => "event_turf_war_des_voeux_tramway",
        };
        let Some(anchor) = anchors::anchor_by_id(anchor_id) else {
            return;
        };
        for bot in &mut self.bots {
            bot.alive = false;
            bot.sync_colliders(&mut self.physics);
        }
        self.gta_boss = None;
        let base = anchor.pos;
        let (camera, target) = match demo {
            CharacterDemo::SilverFox => {
                let boss = self.spawn_demo_bot(
                    "SILVER FOX",
                    BotProfile::SilverFox,
                    GtaCharacterVariant::SilverFox,
                    CharacterChoice::Swat,
                    base,
                    std::f32::consts::PI,
                    1.8,
                );
                self.gta_boss = Some(GtaBoss {
                    bot_index: boss,
                    cohort_id: 0,
                    defeated: false,
                });
                for x in [-2.2f32, 0.0, 2.2] {
                    self.spawn_demo_bot(
                        "LOTUS BODYGUARD",
                        BotProfile::BlackLotus,
                        GtaCharacterVariant::FactionDefault,
                        CharacterChoice::Swat,
                        base + Vec3::new(x, 0.05, 1.6),
                        std::f32::consts::PI,
                        1.8,
                    );
                }
                (base + Vec3::new(0.0, 2.4, 6.4), base + Vec3::Y * 1.15)
            }
            CharacterDemo::Height => {
                self.spawn_demo_bot(
                    "TRIAD GUARD",
                    BotProfile::TriadGuard,
                    GtaCharacterVariant::TriadGuard,
                    CharacterChoice::Punk,
                    base + Vec3::new(-0.9, 0.05, 0.0),
                    std::f32::consts::PI,
                    2.0,
                );
                self.spawn_demo_bot(
                    "DRAGON LT",
                    BotProfile::NeonDragon,
                    GtaCharacterVariant::FactionDefault,
                    CharacterChoice::Punk,
                    base + Vec3::new(0.9, 0.05, 0.0),
                    std::f32::consts::PI,
                    1.8,
                );
                (base + Vec3::new(0.0, 1.30, 3.9), base + Vec3::Y * 1.0)
            }
            CharacterDemo::Runner => {
                let runner = self.spawn_demo_bot(
                    "CYBER RUNNER",
                    BotProfile::CyberRunner,
                    GtaCharacterVariant::CyberRunner,
                    CharacterChoice::Punk,
                    base + Vec3::new(2.0, 0.05, 0.0),
                    std::f32::consts::FRAC_PI_2,
                    1.8,
                );
                if let Some(bot) = self.bots.get_mut(runner) {
                    bot.alert = crate::bots::AlertState::Combat;
                    bot.last_seen = Some(base + Vec3::new(-14.0, 0.0, 0.0));
                    bot.investigate_timer = 12.0;
                }
                (base + Vec3::new(0.0, 1.45, 5.2), base + Vec3::Y * 1.0)
            }
            CharacterDemo::Aim => {
                let boss = self.spawn_demo_bot(
                    "SILVER FOX",
                    BotProfile::SilverFox,
                    GtaCharacterVariant::SilverFox,
                    CharacterChoice::Swat,
                    base,
                    std::f32::consts::PI,
                    1.8,
                );
                if let Some(bot) = self.bots.get_mut(boss) {
                    // Show the damage state the boss bar reads after two bursts.
                    bot.hp = 540.0;
                }
                self.gta_boss = Some(GtaBoss {
                    bot_index: boss,
                    cohort_id: 0,
                    defeated: false,
                });
                let camera = base + Vec3::new(0.0, 1.62, 5.0);
                let head = self
                    .bots
                    .get(boss)
                    .map(|bot| bot.pos + Vec3::Y * bot.metrics.head_center.y)
                    .unwrap_or(base + Vec3::Y * 1.76);
                (camera, head)
            }
        };
        // Keep the local player out of the staged frame; the demo camera owns
        // the composition and the third-person avatar would occlude the group.
        let player_stand = base + Vec3::new(0.0, -30.0, 0.0);
        self.player.respawn(player_stand);
        let (yaw, pitch) = look_at_ypr(camera, target);
        self.player.yaw = yaw;
        self.player.pitch = pitch;
        self.player.body_yaw = yaw + std::f32::consts::PI;
        if self.cam_override.is_none() {
            self.cam_override = Some((camera, yaw, pitch));
        }
        println!(
            "[gta] character demo {:?} at {} camera=({:.1},{:.1},{:.1})",
            demo, anchor_id, camera.x, camera.y, camera.z
        );
    }

    pub(crate) fn spawn_demo_bot(
        &mut self,
        name: &str,
        profile: BotProfile,
        variant: GtaCharacterVariant,
        choice: CharacterChoice,
        pos: Vec3,
        yaw: f32,
        height_m: f32,
    ) -> usize {
        let index = self.bots.len();
        let mut bot = Bot::spawn(
            &mut self.physics,
            index as u32,
            name.to_string(),
            Team::T,
            pos,
            0,
        );
        bot.profile = profile;
        bot.weapon = profile.default_weapon();
        bot.hp = profile.max_hp();
        bot.max_hp = profile.max_hp();
        bot.armor = profile.armor();
        bot.has_helmet = true;
        bot.set_height_m(height_m);
        bot.yaw = yaw;
        bot.body_scale = 1.0;
        bot.tint = Vec3::ONE;
        bot.sync_colliders(&mut self.physics);
        self.bots.push(bot);
        let char_templates = self.char_templates.as_ref();
        let gta_templates = self.gta_character_templates.as_ref();
        if let Some(renderer) = self.renderer.as_mut() {
            let rig = match variant {
                GtaCharacterVariant::FactionDefault => {
                    char_templates.and_then(|t| t.instantiate(renderer, choice))
                }
                _ => gta_templates
                    .and_then(|t| t.template(variant))
                    .map(|t| t.instantiate(renderer)),
            };
            if let Some(rig) = rig {
                self.bots[index].set_rig(rig);
            }
        }
        index
    }

    /// Queues the catalogue patrols. `sync_gta_gang_spawns` activates one when
    /// the player approaches its anchor, immediately when it guards the active
    /// contract, and replaces the farthest nearby patrol if the body cap is full.
    pub(crate) fn spawn_gta_gang_patrols(&mut self) {
        let specs = gang_cohort_specs();
        self.pending_gta_patrols = specs.clone();
        if !specs.is_empty() {
            println!(
                "[gta] queued {} patrol cohorts (dragons={} chrome={} lotus={}); activation radius {:.0} m, nearby cap {}",
                specs.len(),
                specs
                    .iter()
                    .filter(|spec| spec.faction == GangFaction::NeonDragons)
                    .count(),
                specs
                    .iter()
                    .filter(|spec| spec.faction == GangFaction::KowloonChrome)
                    .count(),
                specs
                    .iter()
                    .filter(|spec| spec.faction == GangFaction::BlackLotus)
                    .count(),
                GTA_PATROL_SPAWN_RADIUS,
                GTA_PATROL_NEARBY_BOT_CAP,
            );
        }
    }

    /// `--gta-event` forces the next scheduled event to the requested kind on
    /// the first fixed step, using the real schedule path.
    pub(crate) fn force_gta_event_debug(&mut self) {
        let Some(kind) = self.gta_event_debug else {
            return;
        };
        if let Some(gta) = self.mode_state.gta_mut() {
            gta.schedule.next_in = 0.0;
            gta.schedule.spawned = match kind {
                StreetEventKind::TurfWar => 0,
                StreetEventKind::VipCashDrop => 1,
            };
        }
    }

    /// Spawns bodied bots for one rules cohort. Returns the number spawned.
    pub(crate) fn spawn_gta_cohort_bots(
        &mut self,
        cohort_id: u32,
        faction: GangFaction,
        size: u8,
        lieutenants: u8,
        base: Vec3,
        side: f32,
        anchor_id: Option<&str>,
    ) -> usize {
        let (default_profile, choice, default_tint, default_scale) = gang_bot_setup(faction);
        let default_role = match faction {
            GangFaction::NeonDragons => SquadRole::Flanker,
            GangFaction::KowloonChrome => SquadRole::Suppressor,
            GangFaction::BlackLotus => SquadRole::Leader,
        };
        let short = match faction {
            GangFaction::NeonDragons => "DRAGON",
            GangFaction::KowloonChrome => "CHROME",
            GangFaction::BlackLotus => "LOTUS",
        };
        let mut spawned: Vec<(usize, GtaCharacterVariant, String)> = Vec::new();
        for n in 0..size {
            let index = self.bots.len();
            let offset = cohort_offset(n, side);
            let variant = gta_character_variant(faction, n, size, anchor_id);
            let (profile, tint, scale, height, name, role, helmet) = match variant {
                GtaCharacterVariant::SilverFox => (
                    BotProfile::SilverFox,
                    Vec3::new(0.86, 0.90, 1.0),
                    1.0,
                    1.8,
                    String::from("SILVER FOX"),
                    SquadRole::Leader,
                    true,
                ),
                GtaCharacterVariant::TriadGuard => (
                    BotProfile::TriadGuard,
                    Vec3::new(1.0, 0.58, 0.32),
                    1.0,
                    2.0,
                    String::from("TRIAD GUARD"),
                    SquadRole::Suppressor,
                    true,
                ),
                GtaCharacterVariant::CyberRunner => (
                    BotProfile::CyberRunner,
                    Vec3::new(0.30, 1.0, 0.86),
                    1.0,
                    1.8,
                    String::from("CYBER RUNNER"),
                    SquadRole::Flanker,
                    false,
                ),
                GtaCharacterVariant::FactionDefault => {
                    let name = if n < lieutenants {
                        format!("{short} LT")
                    } else {
                        format!("{short} {}", index)
                    };
                    (
                        default_profile,
                        default_tint,
                        default_scale,
                        1.8,
                        name,
                        if n == 0 {
                            SquadRole::Leader
                        } else {
                            default_role
                        },
                        n < lieutenants || faction == GangFaction::BlackLotus,
                    )
                }
            };
            let mut bot = Bot::spawn(
                &mut self.physics,
                index as u32,
                name.clone(),
                Team::T,
                base + offset,
                0,
            );
            bot.neutral_until_attacked = true;
            bot.profile = profile;
            bot.weapon = profile.default_weapon();
            bot.hp = profile.max_hp();
            bot.max_hp = profile.max_hp();
            bot.armor = profile.armor();
            bot.has_helmet = helmet;
            bot.body_scale = scale;
            bot.set_height_m(height);
            bot.tint = tint;
            bot.role = role;
            bot.suppressed = faction.profile().suppressed;
            bot.fire_cooldown = 1.1 + index as f32 * 0.15;
            bot.sync_colliders(&mut self.physics);
            self.bots.push(bot);
            if variant == GtaCharacterVariant::SilverFox {
                self.gta_boss = Some(GtaBoss {
                    bot_index: index,
                    cohort_id,
                    defeated: false,
                });
                println!(
                    "[gta] boss SILVER FOX spawned at ({:.1},{:.1},{:.1}) hp={} armor={} bodyguards={}",
                    base.x,
                    base.y,
                    base.z,
                    profile.max_hp(),
                    profile.armor(),
                    size.saturating_sub(1)
                );
            }
            self.gta_gang_bots.push(GtaGangBot {
                cohort_id,
                bot_index: index,
                faction,
                lieutenant: n < lieutenants || variant == GtaCharacterVariant::SilverFox,
                reported: false,
            });
            spawned.push((index, variant, name));
        }
        let char_templates = self.char_templates.as_ref();
        let gta_templates = self.gta_character_templates.as_ref();
        if let Some(renderer) = self.renderer.as_mut() {
            for (index, variant, name) in &spawned {
                let rig = match variant {
                    GtaCharacterVariant::FactionDefault => {
                        char_templates.and_then(|templates| templates.instantiate(renderer, choice))
                    }
                    _ => gta_templates
                        .and_then(|templates| templates.template(*variant))
                        .map(|template| template.instantiate(renderer)),
                };
                match rig {
                    Some(rig) => {
                        println!(
                            "[gta] rig {name} variant={variant:?} height={:.2} m draw_calls=1",
                            rig.height_m
                        );
                        self.bots[*index].set_rig(rig);
                    }
                    None => println!("[gta] WARN missing rig for {name} ({variant:?})"),
                }
            }
        }
        spawned.len()
    }

    /// Spawns bodied bots for cohort ids that the rules registered on the last
    /// tick (street-event sides and guard details).
    pub(crate) fn sync_gta_gang_spawns(&mut self) {
        use crate::map_hk_cyberpunk::v022_gta_anchors as anchors;
        let player_pos = self.player.controller.pos;
        let contract = self
            .mode_state
            .gta()
            .and_then(|gta| gta.active_mission().map(|mission| mission.id));
        let active: Vec<(u32, CohortSpec, usize, Vec3)> = self
            .gta_patrols
            .iter()
            .map(|patrol| {
                let bots = self
                    .gta_gang_bots
                    .iter()
                    .filter(|tracked| tracked.cohort_id == patrol.cohort_id)
                    .filter_map(|tracked| self.bots.get(tracked.bot_index))
                    .filter(|bot| bot.alive)
                    .count();
                (
                    patrol.cohort_id,
                    patrol.spec.clone(),
                    bots,
                    Vec3::from(patrol.spec.pos),
                )
            })
            .collect();
        let plan = plan_gta_patrols(&self.pending_gta_patrols, &active, player_pos, contract);

        // Retire the patrols the plan replaces; their spec goes back to the tail
        // of the queue so the venue can reactivate when the player returns.
        for cohort_id in &plan.dismiss {
            if let Some(index) = self
                .gta_patrols
                .iter()
                .position(|patrol| patrol.cohort_id == *cohort_id)
            {
                let patrol = self.gta_patrols.remove(index);
                self.pending_gta_patrols.push(patrol.spec);
            }
            if let Some(gta) = self.mode_state.gta_mut() {
                gta.retire_cohort(*cohort_id);
            }
            let bodies: Vec<usize> = self
                .gta_gang_bots
                .iter()
                .filter(|tracked| tracked.cohort_id == *cohort_id)
                .map(|tracked| tracked.bot_index)
                .collect();
            for index in bodies {
                if let Some(bot) = self.bots.get_mut(index) {
                    if bot.alive {
                        bot.alive = false;
                        bot.sync_colliders(&mut self.physics);
                    }
                }
            }
            println!("[gta] patrol cohort {cohort_id} retired for a nearer venue");
        }

        // Resolve the specs before the queue shifts, then drop the queued rows
        // from the back so the earlier indices stay valid.
        let specs: Vec<CohortSpec> = plan
            .spawn
            .iter()
            .filter_map(|index| self.pending_gta_patrols.get(*index).cloned())
            .collect();
        let mut queued = plan.spawn.clone();
        queued.sort_unstable();
        queued.dedup();
        for index in queued.into_iter().rev() {
            self.pending_gta_patrols.remove(index);
        }
        for spec in specs {
            let base = Vec3::from(spec.pos) + Vec3::new(0.0, 0.0, 1.8);
            let Some(cohort_id) = self
                .mode_state
                .gta_mut()
                .map(|gta| gta.register_cohort_spec(&spec))
            else {
                break;
            };
            let spawned = self.spawn_gta_cohort_bots(
                cohort_id,
                spec.faction,
                spec.size,
                spec.lieutenants,
                base,
                0.0,
                Some(spec.anchor_id),
            );
            self.gta_spawned_cohorts.push(cohort_id);
            println!(
                "[gta] patrol {} spawned {} bots at {:.1} m{}",
                spec.label,
                spawned,
                base.distance(player_pos),
                if contract.is_some() && spec.mission == contract {
                    " (contract guard)"
                } else {
                    ""
                }
            );
            self.gta_patrols.push(GtaActivePatrol { cohort_id, spec });
        }

        let mut requests: Vec<(u32, GangFaction, u8, usize, f32)> = Vec::new();
        if let Some(gta) = self.mode_state.gta() {
            for event in gta.active_events() {
                for id in &event.cohorts {
                    if self.gta_spawned_cohorts.contains(id) {
                        continue;
                    }
                    if let Some(cohort) = gta.cohort(*id) {
                        // Turf-war sides start on opposite pavements; VIP guards
                        // ring the drop.
                        let side = match cohort.faction {
                            GangFaction::NeonDragons => 5.0,
                            GangFaction::KowloonChrome => -5.0,
                            GangFaction::BlackLotus => 0.0,
                        };
                        requests.push((
                            cohort.id,
                            cohort.faction,
                            cohort.alive,
                            cohort.anchor,
                            side,
                        ));
                    }
                }
            }
        }
        for (id, faction, size, anchor, side) in requests {
            let Some(area) = anchors::event_areas().get(anchor) else {
                continue;
            };
            self.spawn_gta_cohort_bots(id, faction, size, 0, area.anchor.pos, side, None);
            self.gta_spawned_cohorts.push(id);
            println!(
                "[gta] event cohort {} {} {} bots anchored {}",
                id,
                faction.as_wire(),
                size,
                area.anchor.id
            );
        }
    }

    /// Forward probe used by the pure-pursuit controller to slow for obstacles.
    pub(crate) fn gta_transport_obstacle(&self) -> Option<f32> {
        let transport = self.mode_state.gta()?.transport()?;
        let forward = Vec3::new(transport.yaw.sin(), 0.0, transport.yaw.cos());
        engine_physics::cast_ray(
            &self.physics,
            Vec3::from(transport.pos) + Vec3::Y * 1.1,
            forward,
            10.0,
            true,
        )
        .map(|hit| hit.distance)
    }

    /// Spawns the Phase 4b escort detail around the halted van. Wave one is the
    /// Kowloon Chrome ambush crew; the open doors call a Black-Lotus wave.
    pub(crate) fn sync_gta_transport_escorts(&mut self) {
        let mut requests: Vec<(u32, GangFaction, u8, Vec3, f32, Vec3)> = Vec::new();
        if let Some(gta) = self.mode_state.gta() {
            if let Some(transport) = gta.transport() {
                let pos = Vec3::from(transport.pos);
                let forward = Vec3::new(transport.yaw.sin(), 0.0, transport.yaw.cos());
                let right = Vec3::new(forward.z, 0.0, -forward.x);
                for id in &transport.escorts {
                    if self.gta_spawned_cohorts.contains(id) {
                        continue;
                    }
                    let Some(cohort) = gta.cohort(*id) else {
                        continue;
                    };
                    let side = match cohort.faction {
                        GangFaction::KowloonChrome => -1.0,
                        GangFaction::BlackLotus => 1.0,
                        _ => 0.0,
                    };
                    let base = pos + right * (side * 2.8) - forward * 4.6;
                    requests.push((*id, cohort.faction, cohort.alive, base, side, pos));
                }
            }
        }
        for (id, faction, size, base, side, van) in requests {
            let before = self.bots.len();
            self.spawn_gta_cohort_bots(id, faction, size, 0, base, side * 1.4, None);
            for bot in self.bots.iter_mut().skip(before) {
                bot.hear_noise(van, 60.0);
            }
            self.gta_spawned_cohorts.push(id);
            println!(
                "[gta] transport escort {} {} {} bots at van",
                id,
                faction.as_wire(),
                size
            );
        }
    }

    // -- Phase 5 police vehicles -------------------------------------------

    /// Loads the two police vehicle GLBs through the node-aware loader and the
    /// two officer rigs used by the dismounting crew.
    pub(crate) fn load_police_vehicle_assets(&mut self, renderer: &mut Renderer) {
        use crate::police_response::PoliceVehicleKind;
        for (index, kind) in [
            PoliceVehicleKind::PatrolCar,
            PoliceVehicleKind::Caiman,
            PoliceVehicleKind::Bearcat,
        ]
        .into_iter()
        .enumerate()
        {
            let dir = crate::runtime_paths::asset_path(format!("assets/vehicles/{}", kind.asset()));
            let path = dir.join(format!("{}.glb", kind.asset()));
            match crate::vehicle_glb::VehicleGraph::parse(&path) {
                Some(graph) => {
                    let wheels = graph.wheels.len();
                    let draws = graph.draw_calls(0);
                    let collision = graph.collision_size();
                    let set = crate::vehicle_glb::VehicleRenderSet::upload(renderer, graph, &dir);
                    println!(
                        "[gta] police vehicle {} <- {} ({} wheel pivots, {} LOD0 draws / {} tris, {} LOD1 draws / {} tris, collision {:.2}x{:.2}x{:.2} m)",
                        kind.label(),
                        path.display(),
                        wheels,
                        draws,
                        set.triangles(0),
                        set.draw_calls(1),
                        set.triangles(1),
                        collision.x,
                        collision.y,
                        collision.z
                    );
                    self.police_vehicle_assets[index] = Some(set);
                }
                None => println!(
                    "[gta] WARN missing police vehicle {} - infantry response only",
                    path.display()
                ),
            }
            let rig_path = crate::runtime_paths::asset_path(format!(
                "assets/characters/{0}/{0}.glb",
                kind.officer_asset()
            ));
            self.police_officer_templates[index] = RiggedCharacter::load(renderer, &rig_path);
            if self.police_officer_templates[index].is_some() {
                println!(
                    "[gta] police rig {} <- {}",
                    kind.officer_asset(),
                    rig_path.display()
                );
            } else {
                println!(
                    "[gta] WARN missing police rig {} - officers use a fallback body",
                    rig_path.display()
                );
            }
        }
    }
}
