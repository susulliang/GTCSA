//! Part of `GameApp` (split from `main.rs` so swarm agents can work in parallel).

use super::super::*;

impl GameApp {
    /// `F` while driving exits, `F` next to a drivable car enters. Returns
    /// `true` when the key was consumed so the flashlight toggle is skipped.
    pub(crate) fn try_vehicle_toggle(&mut self) -> bool {
        if self.mode_state.mode() != GameMode::Gta {
            return false;
        }
        // The drone never drives: handing control to a car puts it down first.
        if self.gunship.engaged() {
            self.gunship.disengage();
        }
        if self.vehicles.driven.is_some() {
            let driven = self.vehicles.driven;
            if let Some(exit) = self
                .vehicles
                .exit_driven(&self.physics, self.player.controller.pos)
            {
                if let (Some(net), Some(id)) = (&self.net, driven)
                    && net.connected
                {
                    net.send_vehicle_release(id);
                }
                self.player.controller.pos = exit.position;
                self.player.controller.vel = Vec3::ZERO;
                if exit.scrape_damage > 0.0 {
                    self.player.take_damage(exit.scrape_damage, exit.position);
                }
                self.chase_camera = None;
                self.vehicle_input = VehicleInput::NEUTRAL;
                self.process_vehicle_events();
                return true;
            }
            return false;
        }
        // V: a visible car that had not streamed in yet must exist before the
        // key is resolved, otherwise the ambient fallback wins the interaction
        // for a car the player is looking at. `stream_nearby` is idempotent and
        // bounded, so calling it on the keypress as well as per frame is cheap.
        self.vehicle_registry.stream_nearby(
            &mut self.physics,
            &mut self.vehicles,
            self.player.controller.pos,
            crate::vehicles::PARKED_ACTIVE_BUDGET,
        );
        let mut entered = self
            .vehicles
            .enter_nearest(&self.physics, self.player.controller.pos);
        if entered.is_none() {
            // V carjack: with no physical hull in reach, promote the ambient car
            // whose door socket the player is standing at (same deck, reachable
            // socket) and enter that instead. The reachability rules live in
            // `vehicles::VehicleManager::ambient_drive_candidate`, so the
            // fallback can never reach a car through a wall or from a deck above.
            if self.adopt_ambient_for_carjack().is_some() {
                entered = self
                    .vehicles
                    .enter_nearest(&self.physics, self.player.controller.pos);
            }
        }
        if entered.is_some() {
            self.vehicle_input = VehicleInput::NEUTRAL;
            if let Some(id) = self.vehicles.driven {
                if let Some(net) = &self.net
                    && net.connected
                {
                    net.send_vehicle_claim(id);
                }
            }
            self.process_vehicle_events();
            return true;
        }
        false
    }

    /// W2/V: adopts the ambient traffic car whose door socket the player is
    /// standing at as a physical hull, so the player can carjack it. Returns the
    /// new vehicle id.
    pub(crate) fn adopt_ambient_for_carjack(&mut self) -> Option<u32> {
        let pos = self.player.controller.pos;
        let ambient_id = {
            let net = self.lane_network.as_ref()?;
            let pool = self.ambient_traffic.as_ref()?;
            self.vehicles
                .ambient_drive_candidate(&self.physics, net, pool, pos)?
                .ambient_id
        };
        let archetype = self
            .ambient_traffic
            .as_ref()?
            .ambient_archetype(ambient_id)?;
        let kind = VehicleKind::from_asset(archetype.asset())?;
        let rig = crate::vehicles::load_vehicle_rig(kind)?;
        let net = self.lane_network.as_ref()?;
        let pool = self.ambient_traffic.as_mut()?;
        let id = self
            .vehicles
            .adopt_ambient(&mut self.physics, net, pool, ambient_id, rig)?;
        println!(
            "[traffic] carjack adopted ambient {} -> vehicle {id}",
            kind.label()
        );
        Some(id)
    }

    /// Checks walking/running shoulder bumps between the player and nearby NPCs
    /// so both parties stumble slightly and rebalance like in GTA.
    pub(crate) fn step_player_npc_bumps(&mut self, dt: f32) {
        self.player.bump_timer = (self.player.bump_timer - dt).max(0.0);
        if self.vehicles.driven.is_some() || self.player.hp <= 0.0 {
            return;
        }
        let p_pos = self.player.controller.pos;
        let p_vel = Vec3::new(
            self.player.controller.vel.x,
            0.0,
            self.player.controller.vel.z,
        );
        let speed = p_vel.length();
        for bot in &mut self.bots {
            if !bot.alive
                || bot.knockdown_timer > 0.0
                || bot.standup_timer > 0.0
                || bot.bump_cooldown > 0.0
            {
                continue;
            }
            let delta = bot.pos - p_pos;
            if delta.y.abs() > 1.6 {
                continue;
            }
            let horiz = Vec3::new(delta.x, 0.0, delta.z);
            let dist = horiz.length();
            if dist < 0.72 && (speed > 0.65 || bot.vel.length() > 0.5) {
                let away_to_bot = if dist > 1e-3 {
                    horiz / dist
                } else {
                    Vec3::new(self.player.body_yaw.sin(), 0.0, self.player.body_yaw.cos())
                };
                let strength = (speed / 5.5).clamp(0.45, 1.0);
                bot.apply_walk_bump(away_to_bot, strength);
                // Rebalance player too: gentle push back + stumble tilt.
                self.player.bump_dir = -away_to_bot;
                self.player.bump_strength = (strength * 0.85).clamp(0.35, 0.9);
                self.player.bump_timer = 0.42;
                self.player.controller.pos -= away_to_bot * (0.10 * strength);
                self.player.screen_shake = (self.player.screen_shake + 0.08 * strength).min(0.6);
                self.audio.play_3d(SoundId::SurfaceImpact, bot.pos, -8.0);
                break;
            }
        }
    }

    /// Probes driven-vehicle bumper contact against destructible buildings/structures
    /// and overlapping NPCs right after `physics.step()` resolves collisions.
    pub(crate) fn step_vehicle_impacts(&mut self, dt: f32) {
        self.car_impact_cooldown = (self.car_impact_cooldown - dt).max(0.0);
        let Some(id) = self.vehicles.driven else {
            return;
        };
        let Some((rig, mass_kg, kin, speed, travel_dir, right_dir)) =
            self.vehicles.actor(id).and_then(|actor| {
                let kin = actor.body_kinematics(&self.physics)?;
                let horiz_vel = Vec3::new(kin.linvel.x, 0.0, kin.linvel.z);
                let speed = horiz_vel.length().max(actor.last_speed.abs());
                let travel_dir = if horiz_vel.length_squared() > 0.25 {
                    horiz_vel.normalize()
                } else {
                    let sign = if actor.last_speed >= 0.0 { 1.0 } else { -1.0 };
                    let f = kin.forward() * sign;
                    Vec3::new(f.x, 0.0, f.z).normalize_or_zero()
                };
                let right_dir = Vec3::new(kin.right().x, 0.0, kin.right().z).normalize_or_zero();
                Some((
                    actor.rig,
                    actor.spec.mass_kg,
                    kin,
                    speed,
                    travel_dir,
                    right_dir,
                ))
            })
        else {
            return;
        };

        // 1. GTA-style NPC ragdoll knockback (checked every tick while moving).
        if speed >= 1.8 {
            let hw = rig.collision_half.x + 0.55;
            let hl = rig.collision_half.z + 0.65;
            let inv_rot = kin.rot.inverse();
            let mut hit_any_npc = false;
            for bot in &mut self.bots {
                if !bot.alive {
                    continue;
                }
                if bot.knockdown_timer > 1.2 && !bot.knockdown_grounded {
                    continue;
                }
                let delta = bot.pos - kin.pos;
                if delta.y.abs() > 2.2 {
                    continue;
                }
                let local = inv_rot * delta;
                if local.x.abs() <= hw && local.z.abs() <= hl {
                    let outward = Vec3::new(delta.x, 0.0, delta.z).normalize_or_zero();
                    let push_dir = (travel_dir * 0.72 + outward * 0.55).normalize_or_zero();
                    bot.apply_vehicle_knockdown(push_dir, speed, mass_kg);
                    self.vehicles.hit_npc(id, speed, 80.0, push_dir);
                    self.audio.play_3d(SoundId::SurfaceImpact, bot.pos, -1.0);
                    hit_any_npc = true;
                }
            }
            if hit_any_npc && let Some(cam) = self.chase_camera.as_mut() {
                cam.add_shake((speed * 0.025).clamp(0.12, 0.45));
            }
        }

        // 2. Building / structure / facade destruction right on bumper contact.
        // Uses 3 rays starting from inside the hull via `cast_ray_skip_vehicles`
        // so flush wall contact never starts inside a collider and misses.
        if speed < 2.2 || self.car_impact_cooldown > 0.0 || travel_dir.length_squared() < 0.25 {
            return;
        }
        let max_dist = rig.collision_half.z + 0.85;
        let speed_scale = (speed / 10.0).clamp(0.45, 2.8);
        let carve_radius = 1.15 * speed_scale;
        let struct_damage = 140.0 * speed_scale;
        let pen_energy = 160.0 * speed_scale;
        let mut broke_something = false;
        let mut impact_pos = kin.pos + travel_dir * rig.collision_half.z;
        for lat in [-0.68f32, 0.0, 0.68] {
            let origin = kin.pos + Vec3::Y * 0.15 + right_dir * lat;
            let Some(hit) =
                engine_physics::cast_ray_skip_vehicles(&self.physics, origin, travel_dir, max_dist)
            else {
                continue;
            };
            if hit.normal.y.abs() > 0.82 {
                continue;
            }
            match hit.tag.kind {
                engine_physics::world::ColliderKind::DestructibleWorldBatch => {
                    if let Some(res) = self.destruction.damage_mesh_batch(
                        &mut self.physics,
                        hit.tag.id,
                        hit.pos,
                        hit.normal,
                        carve_radius,
                        struct_damage,
                        pen_energy,
                        travel_dir,
                    ) {
                        impact_pos = hit.pos;
                        broke_something = true;
                        let sound = match res.material {
                            engine_core::MaterialKind::Glass
                            | engine_core::MaterialKind::LedScreen => SoundId::GlassBreak,
                            engine_core::MaterialKind::Metal => SoundId::SurfaceImpact,
                            _ => SoundId::WoodBreak,
                        };
                        self.audio.play_3d(sound, hit.pos, -1.0);
                        break;
                    }
                }
                engine_physics::world::ColliderKind::DestructibleCell
                | engine_physics::world::ColliderKind::DestructibleProp => {
                    if let Some((pos, broke_mat)) = self.destruction.damage_collider(
                        &mut self.physics,
                        hit.tag,
                        struct_damage,
                        travel_dir,
                    ) {
                        impact_pos = pos;
                        broke_something = true;
                        let sound = if broke_mat == engine_core::MaterialKind::Glass {
                            SoundId::GlassBreak
                        } else {
                            SoundId::WoodBreak
                        };
                        self.audio.play_3d(sound, pos, -1.0);
                        break;
                    }
                }
                engine_physics::world::ColliderKind::VoxelWall => {
                    self.destruction.damage_voxel_wall(
                        &mut self.physics,
                        hit.tag.id,
                        hit.pos,
                        hit.normal,
                        carve_radius,
                        struct_damage,
                        false,
                        travel_dir,
                    );
                    impact_pos = hit.pos;
                    broke_something = true;
                    break;
                }
                engine_physics::world::ColliderKind::FracturePiece => {
                    self.destruction.damage_fracture_piece(
                        &mut self.physics,
                        hit.tag.id,
                        hit.pos,
                        hit.normal,
                        struct_damage,
                        travel_dir,
                    );
                    impact_pos = hit.pos;
                    broke_something = true;
                    break;
                }
                _ => {}
            }
        }
        if broke_something {
            self.car_impact_cooldown = 0.22;
            if let Some(driven_id) = self.vehicles.driven {
                let deform_strength = (0.28 + speed * 0.055).clamp(0.32, 0.95);
                self.pending_vehicle_impacts.push((
                    driven_id,
                    impact_pos,
                    -travel_dir,
                    deform_strength,
                    1.85,
                ));
            }
            self.ballistics
                .spawn_sparks(impact_pos, Vec3::new(1.1, 0.9, 0.6), 10);
            self.perf.add(Counter::ParticlesCreated, 10);
            if let Some(cam) = self.chase_camera.as_mut() {
                cam.add_shake((0.18 * speed_scale).clamp(0.15, 0.55));
            }
        }
    }

    /// Drains the drivable-fleet event queue into audio, camera shake, damage
    /// and the open-city wanted system.
    pub(crate) fn process_vehicle_events(&mut self) {
        use crate::vehicles::VehicleEvent;
        let events = self.vehicles.take_events();
        for event in events {
            match event {
                VehicleEvent::Entered { id, kind } => {
                    // Carry parked "taken" state by slot id, not by index.
                    self.vehicle_registry.mark_taken(id);
                    if let Some(kin) = self
                        .vehicles
                        .actor(id)
                        .and_then(|actor| actor.body_kinematics(&self.physics))
                    {
                        let yaw = kin.rot.to_euler(glam::EulerRot::YXZ).0;
                        self.chase_camera = Some(ChaseCamera::new(kin.pos, yaw));
                        let start_pos = self
                            .vehicles
                            .enter_stand_world_pose(&self.physics, id)
                            .unwrap_or(self.player.controller.pos);
                        let seat_pos = self
                            .vehicles
                            .seat_world_pose(&self.physics, id)
                            .map(|(p, _)| p)
                            .unwrap_or(kin.pos);
                        self.vehicle_door_anim = Some((id, 0.0, 0.72, false, start_pos, seat_pos));
                    }
                    self.match_state
                        .killfeed
                        .push((format!("DRIVING {}", kind.label()), 3.0));
                }
                VehicleEvent::Exited(placement) => {
                    let prev_id = self.vehicle_door_anim.as_ref().map(|a| a.0).or_else(|| {
                        self.vehicles
                            .actors
                            .iter()
                            .min_by(|a, b| {
                                let da = a
                                    .body_kinematics(&self.physics)
                                    .map(|k| k.pos.distance_squared(placement.position))
                                    .unwrap_or(f32::MAX);
                                let db = b
                                    .body_kinematics(&self.physics)
                                    .map(|k| k.pos.distance_squared(placement.position))
                                    .unwrap_or(f32::MAX);
                                da.total_cmp(&db)
                            })
                            .map(|a| a.id)
                    });
                    let mut exit_pos = placement.position;
                    if let Some(vid) = prev_id {
                        let start_pos = self
                            .vehicles
                            .seat_world_pose(&self.physics, vid)
                            .map(|(p, _)| p)
                            .unwrap_or(self.player.controller.pos);
                        exit_pos = self
                            .vehicles
                            .exit_stand_world_pose(&self.physics, vid)
                            .unwrap_or(placement.position);
                        self.vehicle_door_anim = Some((vid, 0.0, 0.68, true, start_pos, exit_pos));
                    }
                    self.chase_camera = None;
                    self.match_state
                        .killfeed
                        .push(("VEHICLE EXIT".to_string(), 2.0));
                    self.player.controller.pos = exit_pos;
                }
                VehicleEvent::Exploded {
                    id,
                    kind,
                    position,
                    radius,
                    damage,
                } => {
                    self.audio.play_3d(SoundId::Explosion, position, 2.0);
                    self.ballistics.spawn_sparks(
                        position + Vec3::Y * 0.4,
                        Vec3::new(3.0, 1.45, 0.42),
                        36,
                    );
                    self.perf.add(Counter::ParticlesCreated, 36);
                    if self.ballistics.blast_lights.len() < 8 {
                        self.ballistics.blast_lights.push((
                            position + Vec3::Y * 0.9,
                            0.45,
                            radius.max(8.0),
                        ));
                    }
                    // Physical destruction: jolt the vehicle hull, scatter rigid-body
                    // wreckage debris, and seed a rising volumetric blast cloud.
                    if let Some(actor) = self.vehicles.actor(id) {
                        self.physics
                            .apply_body_impulse(actor.body, Vec3::new(1800.0, 9200.0, -1400.0));
                    }
                    self.destruction
                        .spawn_vehicle_debris(&mut self.physics, position, radius);
                    if let Some(renderer) = self.renderer.as_mut() {
                        renderer.volumetrics.deploy_blast_cloud(
                            position + Vec3::Y * 0.6,
                            radius.max(5.5),
                            8.0,
                            &[],
                        );
                    }
                    if let Some(cam) = self.chase_camera.as_mut() {
                        cam.add_shake(0.85);
                    }
                    let player_pos = self.player.controller.pos;
                    let dist = player_pos.distance(position);
                    if dist < radius && self.player.hp > 0.0 {
                        let falloff = (1.0 - dist / radius).clamp(0.0, 1.0);
                        self.player.take_damage(damage * falloff * 0.6, position);
                    }
                    for bot in &mut self.bots {
                        if !bot.alive {
                            continue;
                        }
                        let dist = bot.pos.distance(position);
                        if dist >= radius {
                            continue;
                        }
                        let falloff = (1.0 - dist / radius).clamp(0.0, 1.0);
                        bot.hp -= damage * falloff * 0.6;
                        if bot.hp <= 0.0 {
                            bot.alive = false;
                        }
                    }
                    self.match_state
                        .killfeed
                        .push((format!("{} EXPLODED", kind.label()), 4.0));
                }
                VehicleEvent::EngineFire { position, .. } => {
                    self.ballistics
                        .spawn_sparks(position, Vec3::new(1.4, 0.45, 0.12), 10);
                    self.perf.add(Counter::ParticlesCreated, 10);
                }
                VehicleEvent::Dent {
                    id,
                    position,
                    severity,
                    damage,
                    ..
                } => {
                    self.ballistics
                        .spawn_sparks(position, Vec3::new(0.9, 0.8, 0.5), 6);
                    self.perf.add(Counter::ParticlesCreated, 6);
                    if let Some(cam) = self.chase_camera.as_mut() {
                        cam.add_shake(severity * 0.35);
                    }
                    // Route vehicle impacts into the same destruction system
                    // bullets use so slamming walls, facades, glass or props
                    // breaks and spalls them with physical debris.
                    if let Some(actor) = self.vehicles.actor(id)
                        && let Some(kin) = actor.body_kinematics(&self.physics)
                    {
                        let raw_dir = (position - kin.pos).normalize_or_zero();
                        let dir = if raw_dir.length_squared() > 0.25 {
                            raw_dir
                        } else {
                            kin.forward()
                        };
                        let probe_start = position + dir * 0.08;
                        if let Some(hit) =
                            engine_physics::cast_ray(&self.physics, probe_start, dir, 2.2, true)
                        {
                            let carve_radius = 1.0 + severity * 1.45;
                            let struct_damage = (damage * 2.2).max(28.0);
                            let pen_energy = 110.0 + severity * 260.0;
                            match hit.tag.kind {
                                engine_physics::world::ColliderKind::DestructibleWorldBatch => {
                                    if let Some(res) = self.destruction.damage_mesh_batch(
                                        &mut self.physics,
                                        hit.tag.id,
                                        hit.pos,
                                        hit.normal,
                                        carve_radius,
                                        struct_damage,
                                        pen_energy,
                                        dir,
                                    ) && res.smashed
                                    {
                                        let sound = match res.material {
                                            engine_core::MaterialKind::Glass
                                            | engine_core::MaterialKind::LedScreen => {
                                                SoundId::GlassBreak
                                            }
                                            engine_core::MaterialKind::Metal => {
                                                SoundId::SurfaceImpact
                                            }
                                            _ => SoundId::WoodBreak,
                                        };
                                        self.audio.play_3d(sound, hit.pos, -1.0);
                                    }
                                }
                                engine_physics::world::ColliderKind::DestructibleCell
                                | engine_physics::world::ColliderKind::DestructibleProp => {
                                    if let Some((pos, broke_mat)) =
                                        self.destruction.damage_collider(
                                            &mut self.physics,
                                            hit.tag,
                                            struct_damage,
                                            dir,
                                        )
                                    {
                                        let sound = if broke_mat == engine_core::MaterialKind::Glass
                                        {
                                            SoundId::GlassBreak
                                        } else {
                                            SoundId::WoodBreak
                                        };
                                        self.audio.play_3d(sound, pos, -1.0);
                                    }
                                }
                                engine_physics::world::ColliderKind::VoxelWall => {
                                    self.destruction.damage_voxel_wall(
                                        &mut self.physics,
                                        hit.tag.id,
                                        hit.pos,
                                        hit.normal,
                                        carve_radius,
                                        struct_damage,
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
                                        struct_damage,
                                        dir,
                                    );
                                }
                                _ => {}
                            }
                        }
                    }
                }
                VehicleEvent::SmashedProp(smash) => {
                    let color = if smash.sparks {
                        Vec3::new(1.5, 1.15, 0.45)
                    } else {
                        Vec3::new(0.85, 0.78, 0.62)
                    };
                    self.ballistics
                        .spawn_sparks(smash.position, color, smash.shards as usize * 2);
                    self.perf
                        .add(Counter::ParticlesCreated, smash.shards as u64 * 2);
                    // W4: the impact kind owns its cue; a metal crunch is a dry
                    // surface transient, never the ringing casing ping.
                    let sound = smash.sound.sound_id();
                    self.audio.play_3d(sound, smash.position, -2.0);
                }
                VehicleEvent::CivilianEjected { .. } => {
                    if let Some(gta) = self.mode_state.gta_mut() {
                        gta.wanted.escalate_stars(1);
                    }
                }
                VehicleEvent::HitNpc { .. } => {}
                VehicleEvent::Horn { id } => {
                    if let Some(kin) = self
                        .vehicles
                        .actor(id)
                        .and_then(|actor| actor.body_kinematics(&self.physics))
                    {
                        self.audio.play_3d(SoundId::NeonBuzz, kin.pos, -4.0);
                    }
                }
            }
        }
    }

    /// Advances the ambient traffic pool and refreshes the lane blockage grid.
    pub(crate) fn step_ambient_traffic(&mut self, dt: f32) {
        if self.mode_state.mode() != GameMode::Gta {
            return;
        }
        // v0.3.1 WS-P3B: the CQ slice boots entity-free (no lane graph or pool
        // from `init_v023_city`), so build them lazily on the first GTA tick.
        if crate::city_chunks::geography_cq::active() {
            self.ensure_cq_ambient_traffic();
        }
        let player = self.player.controller.pos;
        // V: the parked budget follows the player. Activation happens on
        // approach, before the interaction key is pressed, so `enter_nearest`
        // can never lose to the ambient fallback for a car that exists but had
        // not streamed in yet.
        self.vehicle_registry.stream_nearby(
            &mut self.physics,
            &mut self.vehicles,
            player,
            crate::vehicles::PARKED_ACTIVE_BUDGET,
        );
        let forward = self.player.forward();
        let now = self.timestep.total_sim_time;
        let obstacles = self.lane_obstacles();
        let blocked = if let Some(index) = self.lane_index.as_mut() {
            index.update_dynamic_blockages(&obstacles, now);
            index.blocked_lanes(now)
        } else {
            Vec::new()
        };
        if let (Some(net), Some(pool)) = (self.lane_network.as_ref(), self.ambient_traffic.as_mut())
        {
            self.perf.stage_begin(Stage::Traffic);
            // W2: every live physical hull reserves its lane slot before the
            // ambient pool proposes movement, so no car shares a stopped body.
            self.vehicles.publish_traffic(&self.physics, net, pool);
            let update = pool.update(net, AmbientContext::new(player, forward, now, dt), &blocked);
            self.perf
                .add(Counter::TrafficSpawned, update.spawned.len() as u64);
            self.perf
                .add(Counter::TrafficRecycled, update.removed.len() as u64);
            self.perf
                .set_gauge(Gauge::TrafficVehicles, pool.vehicles().len() as u32);
            self.perf.stage_end();
            // W2: bounded low-speed separation for hulls that could not yield.
            self.vehicles
                .resolve_traffic_contacts(&mut self.physics, pool);
            // V: an ambient car is drawn from its lane sample and never
            // simulated. Give every car the player can reach one fixed box so
            // the capsule cannot walk through a taxi it can see; the box is
            // handed to the physical hull on carjack and released on stream-out.
            self.vehicles
                .sync_ambient_proxies(&mut self.physics, net, pool, player);
        }
    }

    /// Builds the CQ lane graph and bounded ambient traffic pool once. The
    /// pool only spawns / transitions on lanes that pass the vehicle-capability
    /// grade filter (urban_main / side_street roads; never stair alleys).
    fn ensure_cq_ambient_traffic(&mut self) {
        if self.lane_network.is_some() && self.ambient_traffic.is_some() {
            return;
        }
        let meta = crate::city_chunks::active_metamap();
        self.lane_index = Some(LaneSpatialIndex::build(meta));
        // Only urban_main / side_street lanes are car-eligible on the CQ map;
        // the grade filter inside the network also rejects steep lanes.
        let network = LaneNetwork::from_metamap_for_road_classes(
            meta,
            &[
                crate::metamap::schema::RoadClass::UrbanMain,
                crate::metamap::schema::RoadClass::SideStreet,
            ],
        );
        let eligible = network.car_eligible_lane_count();
        let quality = match self.quality_preset {
            QualityPreset::Performance => TrafficQuality::Performance,
            QualityPreset::Standard => TrafficQuality::Standard,
            QualityPreset::Ultra => TrafficQuality::Ultra,
        };
        let cap = cq_ambient_traffic_cap(self.quality_preset);
        let mut pool = AmbientTrafficPool::new(quality, 0xC0_5EED_2023);
        pool.set_capacity_cap(cap);
        self.lane_network = Some(network);
        self.ambient_traffic = Some(pool);
        println!(
            "[traffic] CQ lanes={} car_eligible={} pool={} quality={} grade_filter={:.0}%",
            meta.lanes.len(),
            eligible,
            cap,
            quality.label(),
            crate::metamap::traffic_ai::CAR_MAX_GRADE * 100.0
        );
    }
}

/// Conservative CQ ambient traffic budget for the 16 GB target: 8 / 12 / 16
/// vehicles on Performance / Standard / Ultra (below the HK 8 / 16 / 24 pool).
pub(crate) fn cq_ambient_traffic_cap(preset: QualityPreset) -> usize {
    match preset {
        QualityPreset::Performance => 8,
        QualityPreset::Standard => 12,
        QualityPreset::Ultra => 16,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cq_traffic_caps_are_conservative_per_preset() {
        assert_eq!(cq_ambient_traffic_cap(QualityPreset::Performance), 8);
        assert_eq!(cq_ambient_traffic_cap(QualityPreset::Standard), 12);
        assert_eq!(cq_ambient_traffic_cap(QualityPreset::Ultra), 16);
        for (preset, quality) in [
            (QualityPreset::Performance, TrafficQuality::Performance),
            (QualityPreset::Standard, TrafficQuality::Standard),
            (QualityPreset::Ultra, TrafficQuality::Ultra),
        ] {
            let cap = cq_ambient_traffic_cap(preset);
            assert!(cap <= quality.pool_size());
            let pool = AmbientTrafficPool::new(quality, 7).with_capacity_cap(cap);
            assert_eq!(pool.capacity(), cap);
        }
    }
}
