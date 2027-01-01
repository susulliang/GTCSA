//! Part of `GameApp` (split from `main.rs` so swarm agents can work in parallel).

use super::super::*;

impl GameApp {
    /// Maps bodied gang bots that died since `before` back onto their cohort and
    /// advances the linked contract.
    pub(crate) fn step_gta_gang_casualties(&mut self, before: &[bool]) {
        let mut killed = Vec::new();
        let mut boss_killed = false;
        if let Some(boss) = self.gta_boss.as_ref().filter(|boss| !boss.defeated) {
            let was = before.get(boss.bot_index).copied().unwrap_or(false);
            let now = self.bots.get(boss.bot_index).is_some_and(|bot| bot.alive);
            boss_killed = was && !now;
        }
        for tracked in &mut self.gta_gang_bots {
            if tracked.reported {
                continue;
            }
            let was = before.get(tracked.bot_index).copied().unwrap_or(false);
            let now = self
                .bots
                .get(tracked.bot_index)
                .is_some_and(|bot| bot.alive);
            if was && !now {
                tracked.reported = true;
                killed.push((tracked.cohort_id, tracked.lieutenant, tracked.faction));
            }
        }
        if boss_killed {
            self.defeat_gta_boss();
        }
        for (cohort, lieutenant, faction) in killed {
            let events = self
                .mode_state
                .gta_mut()
                .map(|gta| gta.on_cohort_kills(cohort, 1, u8::from(lieutenant)))
                .unwrap_or_default();
            self.apply_gta_events(events);
            self.match_state.killfeed.push((
                format!(
                    "{} {} DOWN",
                    faction.label(),
                    if lieutenant { "LT" } else { "MEMBER" }
                ),
                4.0,
            ));
        }
    }

    /// One-shot Silver Fox payout: wallet/stash reward plus a crackable vault
    /// safe dropped where the boss fell.
    pub(crate) fn defeat_gta_boss(&mut self) {
        let Some(boss_index) = self.gta_boss.as_ref().map(|boss| boss.bot_index) else {
            return;
        };
        if self.gta_boss.as_ref().is_some_and(|boss| boss.defeated) {
            return;
        }
        if let Some(boss) = &mut self.gta_boss {
            boss.defeated = true;
        }
        let pos = self
            .bots
            .get(boss_index)
            .map(|bot| bot.pos)
            .unwrap_or(Vec3::ZERO);
        let loot_pos = pos + Vec3::new(0.0, 0.05, 0.9);
        if let Some(gta) = self.mode_state.gta_mut() {
            gta.cash += GtaBoss::CASH;
            gta.stash.credits += GtaBoss::STASH;
            gta.reputation += GtaBoss::REPUTATION;
        }
        self.player.money = self.mode_state.gta().map_or(0, |gta| gta.cash);
        let spec = crate::modes::RobberySpec {
            kind: RobberyPropKind::Safe,
            anchor: 0,
            anchor_id: String::from("boss_silver_fox_vault"),
            store: None,
            cash: 5_000,
            label: String::from("SILVER FOX VAULT"),
            pos: loot_pos.to_array(),
            mount_height: 0.55,
        };
        let loot_id = self.mode_state.gta_mut().and_then(|gta| {
            gta.register_specs(std::slice::from_ref(&spec))
                .into_iter()
                .next()
        });
        if let Some(id) = loot_id {
            self.gta_prop_sites.push(GtaPropSite {
                id,
                kind: spec.kind,
                anchor_id: spec.anchor_id,
                label: spec.label,
                pos: loot_pos,
                mount_height: spec.mount_height,
                cash: spec.cash,
            });
        }
        self.match_state.killfeed.push((
            format!(
                "SILVER FOX DOWN  +${} CASH  +${} STASH  +{} REP  VAULT DROPPED",
                GtaBoss::CASH,
                GtaBoss::STASH,
                GtaBoss::REPUTATION
            ),
            9.0,
        ));
        self.audio.play_2d(SoundId::HitmarkerHead, -2.0);
        self.flush_gta_profile();
        println!(
            "[gta] boss payout cohort={} cash={} stash={} rep={} vault=({:.1},{:.1},{:.1})",
            self.gta_boss.as_ref().map_or(0, |boss| boss.cohort_id),
            GtaBoss::CASH,
            GtaBoss::STASH,
            GtaBoss::REPUTATION,
            loot_pos.x,
            loot_pos.y,
            loot_pos.z
        );
    }

    /// Drops bodies and tracking for cohorts that were wiped or whose event
    /// expired, so guards do not linger after the rules forget them.
    pub(crate) fn despawn_expired_gta_gangs(&mut self) {
        let live: Vec<u32> = self
            .mode_state
            .gta()
            .map(|gta| gta.cohorts.iter().map(|cohort| cohort.id).collect())
            .unwrap_or_default();
        let stale: Vec<usize> = self
            .gta_gang_bots
            .iter()
            .filter(|tracked| !live.contains(&tracked.cohort_id))
            .map(|tracked| tracked.bot_index)
            .collect();
        for index in stale {
            if let Some(bot) = self.bots.get_mut(index) {
                if bot.alive {
                    bot.alive = false;
                    bot.sync_colliders(&mut self.physics);
                }
            }
        }
        self.gta_gang_bots
            .retain(|tracked| live.contains(&tracked.cohort_id));
        self.gta_spawned_cohorts
            .retain(|cohort| live.contains(cohort));
        self.gta_patrols
            .retain(|patrol| live.contains(&patrol.cohort_id));
    }

    /// Street anchors the wanted response force can spawn on.
    pub(crate) fn gta_response_anchors(&self) -> Vec<Vec3> {
        use crate::map_hk_cyberpunk::v022_gta_anchors as anchors;
        let mut positions: Vec<Vec3> = anchors::event_areas()
            .iter()
            .map(|e| e.anchor.pos)
            .collect();
        positions.extend(anchors::fixers().iter().map(|f| f.anchor.pos));
        positions.extend(anchors::mission_anchors().iter().map(|m| m.anchor.pos));
        // Storefront anchors are interiors; keep them as a last-resort fallback
        // so police bodies never materialise inside a shop.
        positions.extend(anchors::stores().iter().map(|s| s.anchor.pos));
        if positions.is_empty() {
            positions.push(self.player.controller.pos + Vec3::new(6.0, 0.0, 6.0));
        }
        positions
    }

    /// Reconciles the bot slots with the current wanted tier (spawn on
    /// escalation, clear on decay). Driven entirely by `HeatTier::units()`.
    pub(crate) fn sync_gta_response(&mut self) {
        let Some(tier) = self.mode_state.gta().map(|gta| gta.wanted.tier()) else {
            return;
        };
        let anchors = self.gta_response_anchors();
        let rooftop = crate::map_hk_cyberpunk::v022_gta_anchors::fixers()
            .get(2)
            .map(|fixer| fixer.anchor.pos);
        let directive = self.gta_response.sync(tier, anchors.len());
        for slot in directive.despawn {
            if let Some(bot) = self.bots.get_mut(slot) {
                bot.alive = false;
                bot.sync_colliders(&mut self.physics);
            }
        }
        for (slot, spawn) in directive.spawn {
            self.spawn_gta_response_unit(slot, spawn.unit, spawn.anchor, &anchors, rooftop);
        }
        // Phase 5: the patrol car / Bearcat answer the same tier; when they
        // cannot spawn the infantry response above stays as the fallback.
        self.sync_gta_police_vehicles(tier);
    }

    /// Maps a wanted-response unit onto an existing bot profile and anchor.
    pub(crate) fn spawn_gta_response_unit(
        &mut self,
        slot: usize,
        unit: ResponseUnit,
        anchor: usize,
        anchors: &[Vec3],
        rooftop: Option<Vec3>,
    ) {
        if slot >= self.bots.len() {
            return;
        }
        let (profile, scale, tint) = match unit {
            ResponseUnit::FootPatrol => (BotProfile::Assault, 1.0, Vec3::new(0.55, 0.70, 1.0)),
            ResponseUnit::PatrolCar => (BotProfile::Runner, 0.98, Vec3::new(0.55, 0.72, 1.0)),
            ResponseUnit::CyberSwatVan => (BotProfile::CyberSwat, 1.05, Vec3::new(0.45, 0.60, 1.0)),
            ResponseUnit::ArmoredExo => (BotProfile::Juggernaut, 1.22, Vec3::new(1.0, 0.72, 0.35)),
            ResponseUnit::RooftopSniper => (BotProfile::Sniper, 1.0, Vec3::new(0.78, 0.58, 1.0)),
            _ => (BotProfile::Assault, 1.0, Vec3::ONE),
        };
        let pos = if unit == ResponseUnit::RooftopSniper {
            rooftop.unwrap_or_else(|| anchors.get(anchor).copied().unwrap_or(Vec3::ZERO))
        } else {
            anchors.get(anchor).copied().unwrap_or(Vec3::ZERO)
        };
        let bot = &mut self.bots[slot];
        bot.respawn(&mut self.physics, pos);
        println!(
            "[gta] response slot={slot} unit={} pos=({:.1},{:.1},{:.1})",
            unit.label(),
            pos.x,
            pos.y,
            pos.z
        );
        bot.name = unit.label().to_string();
        bot.profile = profile;
        bot.weapon = profile.default_weapon();
        bot.hp = profile.max_hp();
        bot.max_hp = profile.max_hp();
        bot.armor = profile.armor();
        bot.has_helmet = profile.is_boss();
        bot.body_scale = scale;
        bot.tint = tint;
        bot.fire_cooldown = 0.9 + slot as f32 * 0.35;
        bot.sync_colliders(&mut self.physics);
    }

    /// Applies one rules event to HUD/audio/response state.
    pub(crate) fn apply_gta_events(&mut self, events: Vec<GtaEvent>) {
        for event in events {
            match event {
                GtaEvent::HeatEscalated { tier, stars } => {
                    self.match_state
                        .killfeed
                        .push((format!("WANTED {} STARS - {}", stars, tier.label()), 5.0));
                    // W4: a star change is a notification, not tinnitus. Use a
                    // dry hitmarker sting so nothing rings like a struck wall.
                    self.audio.play_2d(SoundId::HitmarkerBody, -10.0);
                }
                GtaEvent::HeatCleared => {
                    self.match_state
                        .killfeed
                        .push((String::from("WANTED CLEARED"), 4.5));
                    self.sync_gta_response();
                }
                GtaEvent::MissionStarted { id, .. } => {
                    self.match_state
                        .killfeed
                        .push((format!("CONTRACT: {}", id.title()), 5.0));
                    self.audio.play_2d(SoundId::HitmarkerHead, -8.0);
                }
                GtaEvent::MissionObjective { label, .. } => {
                    self.match_state
                        .killfeed
                        .push((format!("OBJECTIVE: {label}"), 4.5));
                    self.audio.play_2d(SoundId::HitmarkerHead, -6.0);
                }
                GtaEvent::MissionCompleted { id, payout } => {
                    self.match_state.killfeed.push((
                        format!(
                            "{} COMPLETE  +${}  +{} REP  +${} STASH",
                            id.title(),
                            payout.cash,
                            payout.reputation,
                            payout.stash
                        ),
                        6.0,
                    ));
                    self.audio.play_2d(SoundId::HitmarkerHead, -3.0);
                    self.flush_gta_profile();
                }
                GtaEvent::MissionFailed { id } => {
                    self.match_state
                        .killfeed
                        .push((format!("{} FAILED", id.title()), 5.0));
                }
                GtaEvent::StreetEventStarted { kind, .. } => {
                    self.match_state
                        .killfeed
                        .push((format!("{} LIVE", kind.label()), 5.0));
                }
                GtaEvent::StreetEventExpired { kind } => {
                    self.match_state
                        .killfeed
                        .push((format!("{} EXPIRED", kind.label()), 4.0));
                }
                GtaEvent::StreetEventClaimed { kind, reward } => {
                    self.match_state.killfeed.push((
                        format!(
                            "{} +${} +{} REP",
                            kind.label(),
                            reward.cash,
                            reward.reputation
                        ),
                        5.0,
                    ));
                    self.audio.play_2d(SoundId::HitmarkerHead, -5.0);
                }
                GtaEvent::CohortWiped { faction, .. } => {
                    self.match_state
                        .killfeed
                        .push((format!("{} WIPED", faction.label()), 4.0));
                }
                GtaEvent::TransportAmbushed { stars, escorts } => {
                    self.match_state.status_banner =
                        format!("TRANSPORT AMBUSH - ESCORTS {escorts} - WANTED +{stars}");
                    self.match_state.killfeed.push((
                        format!("ARMORED TRANSPORT AMBUSHED - {escorts} ESCORTS - WANTED +{stars}"),
                        7.0,
                    ));
                    self.audio.play_2d(SoundId::Tinnitus, -6.0);
                    self.sync_gta_response();
                }
                GtaEvent::TransportDoorsOpened { loot } => {
                    self.match_state.status_banner =
                        format!("REAR DOORS TORN OPEN - {loot} CARGO PIECES ON THE ROAD");
                    self.match_state.killfeed.push((
                        format!("TRANSPORT DOORS OPEN - {loot} CARGO DROPS - WANTED +1"),
                        6.0,
                    ));
                    self.audio.play_2d(SoundId::HitmarkerHead, -4.0);
                    let events = self
                        .mode_state
                        .gta_mut()
                        .map(|gta| gta.on_robbery_alarm())
                        .unwrap_or_default();
                    self.apply_gta_events(events);
                }
                GtaEvent::TransportLootSecured { kind, cash } => {
                    self.match_state.killfeed.push((
                        if cash > 0 {
                            format!("{} SECURED +${cash}", kind.label())
                        } else {
                            format!("{} SECURED TO STASH", kind.label())
                        },
                        4.5,
                    ));
                    self.audio.play_2d(SoundId::HitmarkerHead, -6.0);
                }
                GtaEvent::TransportHaulSecured { cash, intel } => {
                    self.match_state.status_banner =
                        format!("HAUL SECURED - ${cash} CASH + {intel} INTEL CRATES");
                    self.match_state.killfeed.push((
                        format!("ARMORED HAUL SECURED - ${cash} + {intel} INTEL"),
                        8.0,
                    ));
                    self.audio.play_2d(SoundId::HitmarkerHead, -2.0);
                }
                GtaEvent::TransportEscaped => {
                    self.match_state.status_banner =
                        String::from("TRANSPORT LOST - WANTED HEAT CLEARED");
                    self.match_state
                        .killfeed
                        .push((String::from("ARMORED TRANSPORT ESCAPED"), 5.0));
                }
            }
        }
    }

    /// One GTA fixed step: advance the rules once with the player's escape zone
    /// (never through `ModeState::tick`, which would double-tick), keep the
    /// wanted response in sync, resolve interaction prompts and autosave.
    pub(crate) fn step_gta_rules(&mut self, dt: f32) {
        if self.mode_state.gta().is_none() {
            return;
        }
        let pending = std::mem::take(&mut self.pending_gta_events);
        if !pending.is_empty() {
            self.apply_gta_events(pending);
        }
        let pos = self.player.controller.pos;
        let zone = escape_zone_at([pos.x, pos.y, pos.z]);
        let events = self
            .mode_state
            .gta_mut()
            .map(|gta| gta.tick(dt, zone))
            .unwrap_or_default();
        self.apply_gta_events(events);
        // Phase 4b: drive the armoured van along its lane route with pure
        // pursuit, arming the ambush on proximity and spawning escorts.
        let obstacle = self.gta_transport_obstacle();
        let move_dir = self.player_move_dir.to_array();
        let transport_events = self
            .mode_state
            .gta_mut()
            .map(|gta| gta.tick_transport(dt, [pos.x, pos.y, pos.z], move_dir, obstacle))
            .unwrap_or_default();
        self.apply_gta_events(transport_events);
        self.sync_gta_transport_escorts();
        // Phase 5: drive the responding police unit, park it, deploy the crew and
        // leave the hull as cover.
        self.tick_gta_police(dt);
        // W1: low-heat approach -> challenge -> arrest, stepped on the crew the
        // vehicle phase just deployed.
        self.step_police_encounter(dt);
        // Phase 4a: spawn bodied bots for cohorts the rules just registered and
        // drop bodies whose cohort was wiped or whose event expired.
        self.perf.stage_begin(Stage::Bots);
        let bots_before = self.bots.iter().filter(|bot| bot.alive).count();
        self.sync_gta_gang_spawns();
        self.despawn_expired_gta_gangs();
        // Heat decay despawns bodies without an explicit event, so reconcile
        // every step; `sync` is a no-op while the tier is unchanged.
        self.sync_gta_response();
        let bots_after = self.bots.iter().filter(|bot| bot.alive).count();
        self.perf.stage_end();
        if bots_after >= bots_before {
            self.perf
                .add(Counter::BotsSpawned, (bots_after - bots_before) as u64);
        } else {
            self.perf
                .add(Counter::BotsRemoved, (bots_before - bots_after) as u64);
        }
        self.perf.set_gauge(Gauge::BotsAlive, bots_after as u32);
        self.update_gta_prompt();
        self.step_gta_prop_hold(dt);
        if self.player.hp <= 0.0 {
            self.on_gta_player_death();
        }
        self.gta_save_accum += dt;
        if self.gta_save_accum >= 5.0 {
            self.gta_save_accum = 0.0;
            self.flush_gta_profile();
        }
    }

    /// v0.2.14: U toggles the GTA gunship drone. Entering while driving is
    /// refused (the chase camera owns the frame); everything else just flips
    /// the camera owner and leaves the body standing.
    pub(crate) fn toggle_gunship(&mut self) {
        if self.vehicles.driven.is_some() && !self.gunship.active() {
            self.match_state.status_banner = String::from("GUNSHIP UNAVAILABLE WHILE DRIVING");
            return;
        }
        let pos = self.player.controller.pos;
        let yaw = self.player.yaw;
        self.gunship.toggle(pos, yaw);
        if self.gunship.active() {
            self.match_state.status_banner =
                String::from("GUNSHIP DRONE - [A] 7.62  [S] 20MM  [D] 40MM  [H] 105MM  [U] EXIT");
            self.audio.play_2d(SoundId::SmokeHiss, -12.0);
        } else {
            self.match_state.status_banner = String::from("GUNSHIP DRONE RECALLED - NORMAL CAMERA");
        }
    }

    /// Selects with a key press and fires the selected gun while held. The
    /// rounds use the same ballistics step as every other projectile, so the
    /// live demolition, vehicle and bot damage paths all see them.
    pub(crate) fn step_gunship_weapons(
        gunship: &mut GunshipState,
        input: &InputState,
        ballistics: &mut BallisticsSystem,
        audio: &mut AudioSystem,
        bots: &mut [Bot],
        player: &mut LocalPlayer,
        police_shot: &mut bool,
        gta_mode: bool,
    ) {
        if !gunship.engaged() || !gta_mode {
            return;
        }
        const KEYS: [(KeyCode, GunshipWeapon); 4] = [
            (KeyCode::KeyA, GunshipWeapon::Rifle762),
            (KeyCode::KeyS, GunshipWeapon::Cannon20),
            (KeyCode::KeyD, GunshipWeapon::Bofors40),
            (KeyCode::KeyH, GunshipWeapon::Howitzer105),
        ];
        for (key, weapon) in KEYS {
            if input.was_key_pressed(key) || input.is_key_down(key) {
                gunship.select(weapon);
            }
        }
        let selected = gunship.selected();
        let held = KEYS.iter().any(|(key, weapon)| {
            *weapon == selected && (input.was_key_pressed(*key) || input.is_key_down(*key))
        });
        if !held || !gunship.can_fire() {
            return;
        }
        let Some(aim) = gunship.begin_fire() else {
            return;
        };
        let camera = gunship.camera();
        let dir = (aim - camera).normalize_or_zero();
        if dir.length_squared() < 0.1 {
            return;
        }
        let origin = camera + dir * 1.2;
        let tracer = camera + dir * 2.4;
        if selected == GunshipWeapon::Rifle762 {
            ballistics.spawn_bullet_mods_from_muzzle(
                origin,
                tracer,
                dir,
                WeaponKind::Ak47,
                WeaponMods::default(),
                true,
            );
            audio.play_3d(SoundId::RifleShot, camera, -5.0);
        } else {
            let (blast_radius, blast_damage) = selected.blast().unwrap_or((0.0, 0.0));
            ballistics.spawn_gunship_round(
                origin,
                tracer,
                dir,
                GunshipRound {
                    damage: blast_damage.max(selected.struct_damage()),
                    struct_damage: selected.struct_damage(),
                    carve_radius: selected.carve_radius(),
                    pen_energy: selected.pen_energy(),
                    muzzle_speed: selected.muzzle_speed(),
                    blast_radius,
                    blast_damage,
                    blast_struct_damage: selected.blast_struct_damage(),
                    smoke_secs: selected.smoke_secs(),
                    tracer_scale: selected.tracer_scale(),
                    weapon_name: selected.label(),
                },
                true,
            );
            audio.play_3d(
                if selected == GunshipWeapon::Cannon20 {
                    SoundId::SniperShot
                } else {
                    SoundId::Explosion
                },
                camera,
                -3.0,
            );
        }
        for bot in bots {
            bot.hear_noise(camera, 90.0);
        }
        player.screen_shake = (player.screen_shake + 0.18).min(0.6);
        *police_shot = true;
    }

    /// Resolves the `[E]` prompt: nearby robbery/bribe prop > fixer > active
    /// objective > street event.
    pub(crate) fn update_gta_prompt(&mut self) {
        let pos = self.player.controller.pos;
        // Phase 4b: spilled transport cargo owns `[E]` when the player is at the
        // rear doors, and the shut doors advertise the shot-to-open route.
        if let Some(gta) = self.mode_state.gta() {
            if let Some(transport) = gta.transport() {
                if matches!(
                    transport.phase,
                    TransportPhase::DoorsOpen
                        | TransportPhase::Escaped
                        | TransportPhase::HaulSecured
                ) {
                    let nearest = transport
                        .loot
                        .iter()
                        .filter(|loot| !loot.taken)
                        .map(|loot| (loot, pos.distance(Vec3::from(loot.pos))))
                        .filter(|(_, dist)| *dist <= crate::modes::GTA_TRANSPORT_LOOT_RADIUS)
                        .min_by(|a, b| a.1.total_cmp(&b.1));
                    if let Some((loot, _)) = nearest {
                        self.gta_prompt = Some(match loot.kind {
                            TransportLootKind::CashBundle => format!(
                                "[E] LOOT CASH BUNDLE +${}",
                                crate::modes::GTA_TRANSPORT_BUNDLE_CASH
                            ),
                            TransportLootKind::IntelCrate => {
                                String::from("[E] SECURE INTEL CRATE -> STASH")
                            }
                        });
                        return;
                    }
                } else if transport.phase == TransportPhase::Ambushed {
                    let rear = Vec3::from(transport.pos)
                        - Vec3::new(transport.yaw.sin(), 0.0, transport.yaw.cos()) * 3.0;
                    if pos.distance(rear) <= 4.0 {
                        self.gta_prompt = Some(format!(
                            "SHOOT REAR DOORS - ARMOR {:.0}%",
                            transport.doors_fraction() * 100.0
                        ));
                        return;
                    }
                }
            }
        }
        // Phase 3b props take priority when in reach, so a register inside a
        // fixer's radius still shows "HOLD TO CRACK" instead of "TALK TO".
        let prompt = self
            .nearest_gta_site(pos)
            .map(|site| self.gta_site_prompt(&site));
        if prompt.is_some() {
            self.gta_prompt = prompt;
            return;
        }
        let mut prompt = crate::map_hk_cyberpunk::v022_gta_anchors::fixers()
            .iter()
            .enumerate()
            .find(|(index, _)| w4_ledger::fixer_reached(*index, pos))
            .map(|(_, fixer)| format!("[E] TALK TO {}", fixer.anchor.name.to_ascii_uppercase()));
        if prompt.is_none() {
            if let Some(gta) = self.mode_state.gta() {
                if let Some(mission) = gta.active_mission() {
                    if w4_ledger::objective_reached(mission.id, mission.objective, pos) {
                        prompt = Some(format!("[E] {}", mission.objective_label()));
                    }
                }
                if prompt.is_none() {
                    for event in gta.active_events() {
                        if let Some(area) = gta_event_area(event.anchor) {
                            if pos.distance(area.anchor.pos) <= area.anchor.radius.max(4.0) {
                                let guards = gta.event_guards_alive(event.anchor);
                                prompt = Some(if guards > 0 {
                                    format!(
                                        "{} - ELIMINATE GUARDS ({} LEFT)",
                                        event.kind.label(),
                                        guards
                                    )
                                } else {
                                    format!("[E] CLAIM {}", event.kind.label())
                                });
                                break;
                            }
                        }
                    }
                }
            }
        }
        self.gta_prompt = prompt;
    }

    /// Nearest Phase 3b prop the player can act on with `[E]` or a shot.
    pub(crate) fn nearest_gta_site(&self, pos: Vec3) -> Option<GtaPropSite> {
        let gta = self.mode_state.gta()?;
        self.gta_prop_sites
            .iter()
            .filter(|site| pos.distance(site.pos) <= site.interact_radius())
            .filter(|site| match site.kind {
                RobberyPropKind::Register | RobberyPropKind::Safe => {
                    gta.prop(site.id).is_some_and(|prop| prop.can_rob())
                }
                RobberyPropKind::BribeTerminal => true,
                _ => gta.prop(site.id).is_some_and(|prop| !prop.disabled),
            })
            .min_by(|a, b| a.pos.distance(pos).total_cmp(&b.pos.distance(pos)))
            .cloned()
    }

    pub(crate) fn gta_site_prompt(&self, site: &GtaPropSite) -> String {
        let Some(gta) = self.mode_state.gta() else {
            return site.label.clone();
        };
        match site.kind {
            RobberyPropKind::Register => {
                format!("[E] HOLD TO CRACK {}  ${}", site.label, site.cash)
            }
            RobberyPropKind::Safe => {
                format!("[E] HOLD TO CRACK {}  ${}", site.label, site.cash)
            }
            RobberyPropKind::BribeTerminal => {
                let cooldown = gta.bribe_cooldown(site.id);
                if cooldown > 0.0 {
                    format!("BRIBE TERMINAL COOLING {:.0}s", cooldown)
                } else {
                    format!(
                        "[E] HOLD TO BRIBE ${}  (CASH ${})",
                        gta.bribe_cost(),
                        gta.cash
                    )
                }
            }
            RobberyPropKind::Camera | RobberyPropKind::SecurityBox | RobberyPropKind::Breaker => {
                let state = gta
                    .prop(site.id)
                    .is_some_and(|prop| prop.disabled)
                    .then_some("DISABLED")
                    .unwrap_or("SHOOT TO DISABLE");
                format!("{}  [{}]", site.label, state)
            }
        }
    }

    /// Hold `E` progress for registers (4 s), safes (8 s) and bribe terminals
    /// (1.5 s). Releasing cancels; the host applies the result locally.
    pub(crate) fn step_gta_prop_hold(&mut self, dt: f32) {
        let pos = self.player.controller.pos;
        let holding = self.input.is_key_down(KeyCode::KeyE) || self.gta_hold_demo;
        if !holding {
            self.gta_hold = None;
            return;
        }
        let Some(site) = self.nearest_gta_site(pos) else {
            self.gta_hold = None;
            return;
        };
        let Some(required) = crate::modes::hold_required_secs(site.kind) else {
            self.gta_hold = None;
            return;
        };
        let mut hold = match self.gta_hold.take() {
            Some(hold) if hold.prop_id == site.id => hold,
            _ => HoldTimer {
                prop_id: site.id,
                elapsed: 0.0,
                required,
            },
        };
        if self.gta_hold_demo && hold.elapsed <= 0.0 {
            // QA hook: start at 70% so the HUD bar is visible in a screenshot.
            hold.elapsed = required * 0.7;
        }
        let complete = hold.advance(dt);
        if self.gta_hold_demo {
            hold.elapsed = hold.elapsed.min(required * 0.7);
        }
        if complete {
            self.complete_gta_hold(&site);
        } else {
            self.gta_hold = Some(hold);
        }
    }

    pub(crate) fn complete_gta_hold(&mut self, site: &GtaPropSite) {
        self.gta_hold = None;
        if matches!(site.kind, RobberyPropKind::Register | RobberyPropKind::Safe) {
            let outcome = self
                .mode_state
                .gta_mut()
                .and_then(|gta| gta.crack_prop(site.id));
            let Some(outcome) = outcome else {
                return;
            };
            self.player.money = self.mode_state.gta().map_or(0, |gta| gta.cash);
            self.match_state
                .killfeed
                .push((format!("{} CRACKED +${}", site.label, outcome.cash), 5.0));
            if outcome.alarm == Some(AlarmKind::Silent) {
                self.match_state
                    .killfeed
                    .push((String::from("SILENT ALARM - GUARDS ALERTED"), 6.0));
                self.match_state.status_banner =
                    String::from("SILENT ALARM - CCTV LINK STILL LIVE");
                self.alert_gta_guards(site.pos, 24.0);
                self.audio.play_2d(SoundId::Tinnitus, -12.0);
            } else {
                self.match_state.status_banner = format!("QUIET JOB - {} CRACKED", site.label);
            }
            self.flush_gta_profile();
            return;
        }
        if site.kind == RobberyPropKind::BribeTerminal {
            let result = self
                .mode_state
                .gta_mut()
                .map(|gta| gta.use_bribe_terminal(site.id))
                .unwrap_or(Err(crate::modes::BribeError::UnknownProp));
            match result {
                Ok(receipt) => {
                    self.player.money = self.mode_state.gta().map_or(0, |gta| gta.cash);
                    self.match_state.killfeed.push((
                        format!(
                            "BRIBE PAID ${} - {} STARS CLEARED",
                            receipt.cost, receipt.stars_cleared
                        ),
                        7.0,
                    ));
                    self.match_state.status_banner =
                        String::from("BRIBE PAID - WANTED HEAT CLEARED");
                    self.sync_gta_response();
                    self.flush_gta_profile();
                }
                Err(err) => {
                    let cash = self.mode_state.gta().map_or(0, |gta| gta.cash);
                    self.match_state
                        .killfeed
                        .push((format!("BRIBE FAILED - {err} (CASH ${cash})"), 7.0));
                    self.match_state.status_banner = format!("BRIBE FAILED - {err} (CASH ${cash})");
                }
            }
        }
    }

    /// `[E]` on spilled transport cargo: wallet for cash, stash for intel, and a
    /// haul-secured banner when nothing is left on the road.
    pub(crate) fn collect_gta_transport_loot(&mut self) -> bool {
        let pos = self.player.controller.pos;
        let pickup = self
            .mode_state
            .gta_mut()
            .and_then(|gta| gta.pickup_transport_loot([pos.x, pos.y, pos.z]));
        let Some(pickup) = pickup else {
            return false;
        };
        self.player.money = self.mode_state.gta().map_or(0, |gta| gta.cash);
        let mut events = vec![GtaEvent::TransportLootSecured {
            kind: pickup.kind,
            cash: pickup.cash,
        }];
        if pickup.haul_secured {
            events.push(GtaEvent::TransportHaulSecured {
                cash: pickup.secured_cash,
                intel: pickup.secured_intel,
            });
        }
        self.apply_gta_events(events);
        self.flush_gta_profile();
        true
    }

    /// `[E]` on a fixer opens (and accepts) their contract, at an objective
    /// anchor advances it, inside an event area claims the event, and at the
    /// spilled transport cargo secures one piece.
    pub(crate) fn gta_interact(&mut self) {
        let pos = self.player.controller.pos;
        if self.collect_gta_transport_loot() {
            return;
        }
        // A robbery/bribe prop in reach owns `[E]`; holding is handled by the
        // fixed step, so do not also open a fixer journal or advance a mission.
        if self.nearest_gta_site(pos).is_some() {
            return;
        }
        if let Some((index, fixer)) = crate::map_hk_cyberpunk::v022_gta_anchors::fixers()
            .iter()
            .enumerate()
            .find(|(index, _)| w4_ledger::fixer_reached(*index, pos))
        {
            self.gta_journal_index = index;
            self.gta_journal_open = true;
            self.match_state.status_banner = format!(
                "FIXER {} - [ENTER] ACCEPT  [J] JOURNAL",
                fixer.anchor.name.to_ascii_uppercase()
            );
            if let Some(mission) = fixer_id_for_index(index) {
                self.gta_accept_mission(mission);
            }
            return;
        }
        let mission = self.mode_state.gta().and_then(|gta| {
            gta.active_mission()
                .map(|mission| (mission.id, mission.objective))
        });
        if let Some((id, objective)) = mission {
            if w4_ledger::objective_reached(id, objective, pos) {
                let events = self
                    .mode_state
                    .gta_mut()
                    .map(|gta| gta.advance_mission(1.0))
                    .unwrap_or_default();
                self.apply_gta_events(events);
                return;
            }
        }
        if let Some(anchor) = self.mode_state.gta().and_then(|gta| {
            gta.active_events()
                .find(|event| {
                    gta_event_area(event.anchor).is_some_and(|area| {
                        pos.distance(area.anchor.pos) <= area.anchor.radius.max(4.0)
                    })
                })
                .map(|event| event.anchor)
        }) {
            let guard_count = self
                .mode_state
                .gta()
                .map(|gta| gta.event_guards_alive(anchor))
                .unwrap_or(0);
            if guard_count > 0 {
                self.match_state.status_banner =
                    format!("LOOT LOCKED - ELIMINATE {guard_count} GANG GUARDS");
                return;
            }
            let claimed = self.mode_state.gta_mut().and_then(|gta| {
                let kind = gta
                    .active_events()
                    .find(|event| event.anchor == anchor)
                    .map(|event| event.kind);
                gta.claim_event(anchor).map(|reward| (kind, reward))
            });
            if let Some((Some(kind), reward)) = claimed {
                self.apply_gta_events(vec![GtaEvent::StreetEventClaimed { kind, reward }]);
                self.flush_gta_profile();
            }
        }
    }

    /// Accepts a contract from the journal/fixer prompt.
    pub(crate) fn gta_accept_mission(&mut self, id: MissionId) {
        let events = self
            .mode_state
            .gta_mut()
            .map(|gta| gta.accept_mission(id))
            .unwrap_or_default();
        if events.is_empty() {
            self.match_state.status_banner =
                String::from("FINISH OR ABANDON THE ACTIVE CONTRACT FIRST [X]");
            return;
        }
        self.apply_gta_events(events);
    }

    /// `[X]` abandons the active contract (no payout).
    pub(crate) fn gta_abandon_mission(&mut self) {
        let events = self
            .mode_state
            .gta_mut()
            .map(|gta| gta.fail_mission())
            .unwrap_or_default();
        if events.is_empty() {
            self.match_state.status_banner = String::from("NO ACTIVE CONTRACT TO ABANDON");
            return;
        }
        self.match_state.status_banner = String::from("CONTRACT ABANDONED");
        self.apply_gta_events(events);
    }

    /// Wasted: the contract fails, the player wakes at the Central safehouse and
    /// wanted heat carries over.
    pub(crate) fn on_gta_player_death(&mut self) {
        if self.match_state.phase == RoundPhase::RoundEnd {
            return;
        }
        let spawn = self
            .map
            .as_ref()
            .map(|map| self.gta_spawn_point(&map.spawn_ct))
            .unwrap_or(Vec3::new(-0.8, 0.25, -42.0));
        crate::modes::respawn_gta(&mut self.player, spawn);
        self.player.deaths = self.player.deaths.saturating_add(1);
        let events = self
            .mode_state
            .gta_mut()
            .map(|gta| gta.fail_mission())
            .unwrap_or_default();
        self.apply_gta_events(events);
        self.match_state.killfeed.push((
            String::from("WASTED - FIXER CONTRACT LOST, HEAT CARRIES OVER"),
            6.0,
        ));
        self.match_state.phase = RoundPhase::Live;
        self.sync_gta_response();
    }

    /// Flushes wallet, reputation and stash through the GTA store.
    pub(crate) fn flush_gta_profile(&mut self) {
        let started = Instant::now();
        let Some(gta) = self.mode_state.gta() else {
            return;
        };
        let mut profile = gta.profile();
        // The live outfit is the truth: wallet flushes must never wipe the
        // appearance the player picked in the menu / lobby.
        profile.appearance = Some(self.player_appearance.sanitized());
        if let Err(err) = self.gta_stash.save_profile(&profile) {
            eprintln!("[gta] profile save failed: {err}");
        }
        // W0: the synchronous JSON write is attributed to this event-driven path.
        self.perf.record_stage(Stage::Persist, started.elapsed());
    }
}
