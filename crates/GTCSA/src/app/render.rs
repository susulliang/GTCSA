//! Part of `GameApp` (split from `main.rs` so swarm agents can work in parallel).

use super::super::*;

/// Cached CQ interior light pools (mall lobbies + Apple Store + art museum),
/// built once on the first CQ frame to avoid a per-frame allocation/rebuild.
fn cq_interior_lights() -> &'static [LocalLightGpu] {
    static CACHE: std::sync::OnceLock<Vec<LocalLightGpu>> = std::sync::OnceLock::new();
    CACHE.get_or_init(crate::city_chunks::geography_cq::interior_lights)
}

impl GameApp {
    pub(crate) fn draw_frame(&mut self, frame_dt: f32) -> bool {
        // v0.2.4 E: the editor owns its frame and the flat path replaces the HDR
        // frame entirely, so the game draw list is never even built with the
        // editor open (and adding zero draws when it is closed).
        if self.editor_is_active() {
            return self.draw_editor_frame(frame_dt);
        }
        let (Some(map), Some(renderer)) = (&self.map, &mut self.renderer) else {
            return false;
        };

        // v0.3.1 I2: upload the CQ ground decals once and aim planar reflections
        // at the authored plaza deck height (0.0 for other maps).
        if crate::city_chunks::geography_cq::active() {
            if !renderer.decals_uploaded {
                let decals = crate::city_chunks::cq_decals();
                let written = renderer.set_decals(&decals);
                println!(
                    "[decals] uploaded {written}/{} CQ decal instances (capacity {})",
                    decals.len(),
                    renderer.decal.capacity()
                );
            }
            renderer.planar_plane_y = crate::city_chunks::geography_cq::plaza_walk_y();
        } else {
            renderer.planar_plane_y = 0.0;
        }

        // Slice captures hide the player body unless `--show-player` asks for
        // it: the CQ spawn camera sits at the player's eye and the third-person
        // body would otherwise fill the frame from the inside. Hong Kong capture
        // behaviour is unchanged.
        let cq_capture =
            self.screenshot_path.is_some() && crate::city_chunks::geography_cq::active();
        let third_person = if cq_capture {
            self.show_player_in_screenshot
        } else {
            self.player.camera_mode != CameraMode::FirstPerson || self.show_player_in_screenshot
        };
        // v0.2.3 chase camera while driving: spring-damped, aligns behind the
        // velocity vector after 1.1 s and widens the FOV with speed.
        let mut chase_fov: Option<f32> = None;
        let mut chase_shot = None;
        if let Some(id) = self.vehicles.driven
            && let Some(actor) = self.vehicles.actor(id)
            && let Some(kin) = actor.body_kinematics(&self.physics)
        {
            let yaw = kin.rot.to_euler(glam::EulerRot::YXZ).0;
            let length = actor.rig.collision_half.z * 2.0;
            let max_speed = actor.spec.max_speed_mps;
            let cam = self
                .chase_camera
                .get_or_insert_with(|| ChaseCamera::new(kin.pos, yaw));
            cam.pierce_vehicle = Some(id);
            let shot = cam.update(
                &self.physics,
                kin.pos,
                kin.linvel,
                yaw,
                length,
                74.0,
                max_speed,
                ChaseCameraInput {
                    mouse_dx: self.input.mouse_delta.0 * 0.0024,
                    mouse_dy: self.input.mouse_delta.1 * 0.0024,
                    dt: frame_dt,
                },
            );
            chase_fov = Some(shot.fov_deg);
            chase_shot = Some(shot);
        }
        // Projection matches the internal render resolution so a scaled preset
        // keeps the same aspect ratio as the swapchain image.
        let (w, h) = renderer.render_size();
        let fov = if let Some(chase) = chase_fov {
            chase
        } else if self.player.scoped && !third_person {
            32.0f32
        } else if third_person {
            let base_fov = if self.player.aiming { 54.0f32 } else { 76.0f32 };
            base_fov + (44.0 - base_fov) * self.player.bullet_time_blend
        } else {
            76.0f32 + (54.0 - 76.0f32) * self.player.bullet_time_blend
        }
        .to_radians();
        let proj = glam::camera::rh::proj::directx::perspective(
            fov,
            w as f32 / h.max(1) as f32,
            engine_render::renderer::CAMERA_NEAR,
            engine_render::renderer::CAMERA_FAR,
        );
        // v0.3.1 P1B: sub-pixel Halton jitter when TAA is enabled (the renderer
        // resolves the history and disables FXAA while TAA is on).
        let proj = if renderer.quality.taa_enabled {
            engine_render::taa::TaaPass::jitter_projection(
                proj,
                renderer.taa_frame_index,
                w as f32,
                h.max(1) as f32,
            )
        } else {
            proj
        };
        let (mut cam_pos, mut cam_view) = if let Some((cpos, cyaw, cpitch)) = self.cam_override {
            let fwd = Vec3::new(
                -cyaw.sin() * cpitch.cos(),
                cpitch.sin(),
                -cyaw.cos() * cpitch.cos(),
            )
            .normalize();
            (
                cpos,
                glam::camera::rh::view::look_at_mat4(cpos, cpos + fwd, Vec3::Y),
            )
        } else if let Some(shot) = chase_shot {
            (
                shot.position,
                glam::camera::rh::view::look_at_mat4(shot.position, shot.target, Vec3::Y),
            )
        } else if self.player.camera_mode == CameraMode::FirstPerson {
            (self.player.controller.eye_pos(), self.player.view_matrix())
        } else {
            let (p, v, _) = self.player.third_person_camera(&self.physics);
            (p, v)
        };

        // v0.2.14 gunship blend: lerp position and look direction from the
        // normal camera to the drone, so U entry and exit are one smooth move.
        if self.gunship.engaged() {
            let t = self.gunship.blend_smooth();
            let normal_inv = cam_view.inverse();
            let normal_fwd = normal_inv.transform_vector3(Vec3::NEG_Z).normalize();
            let drone_fwd = self.gunship.forward();
            let fwd = normal_fwd.lerp(drone_fwd, t).normalize_or_zero();
            cam_pos = cam_pos.lerp(self.gunship.camera(), t);
            if fwd.length_squared() > 0.5 {
                cam_view = glam::camera::rh::view::look_at_mat4(cam_pos, cam_pos + fwd, Vec3::Y);
            }
        }

        if let Some((_, elapsed, duration, _, _, _)) = self.vehicle_door_anim.as_mut() {
            *elapsed += frame_dt;
            if *elapsed >= *duration {
                self.vehicle_door_anim = None;
            }
        }
        let anim_dt = frame_dt.clamp(0.0005, 0.05);
        // Crowd animation LOD (v0.2.3): 0-32 m skins every frame, 32-75 m every
        // third frame staggered by NPC id, 75-135 m reuses the last skinned pose
        // (no CPU skinning) and beyond 135 m the character is not drawn.
        let anim_frame = (self.timestep.total_sim_time * 60.0) as u64;
        for (index, bot) in self.bots.iter_mut().enumerate() {
            let band = crate::character_rig::anim_lod_band(bot.pos.distance(cam_pos));
            if crate::character_rig::anim_lod_due(band, index as u32, anim_frame) {
                bot.step_animation(renderer, self.timestep.total_sim_time, anim_dt);
            }
        }
        for (id, remote) in self.remotes.iter_mut() {
            let band = crate::character_rig::anim_lod_band(remote.pos.distance(cam_pos));
            if crate::character_rig::anim_lod_due(band, *id, anim_frame) {
                remote.step_animation(renderer, self.timestep.total_sim_time, anim_dt);
            }
        }

        let mut world_draws = Vec::with_capacity(512);
        self.perf.stage_begin(Stage::CityChunks);
        map.append_world_draws(&self.destruction, &self.physics, &mut world_draws);
        let hero_draws = world_draws.len();
        // v0.2.3 C2 expansion city: 56 generated chunks (LOD0/LOD1 inside
        // 130 m, one HLOD draw per chunk beyond it). The four authored hero
        // chunks stay in `map` untouched.
        if let Some(city) = &self.city_map {
            city.append_world_draws(&mut world_draws);
        }
        // v0.2.7 W1 group toggles: draw-submission level, only when a group was
        // explicitly hidden on the command line.
        if let Some(overlay) = self.v027.as_ref()
            && !overlay.hide.is_empty()
            && let Some(city) = self.city_map.as_ref()
        {
            let dropped = crate::v027_overlay::filter_draws(&mut world_draws, city, overlay.hide);
            if self.warmup_frames <= 1 {
                println!(
                    "[v027-overlay] hid {dropped} city submissions for groups={}",
                    overlay
                        .hide
                        .hidden()
                        .iter()
                        .map(|group| group.id())
                        .collect::<Vec<_>>()
                        .join("+")
                );
            }
        }
        self.perf.stage_end();
        self.perf.set_gauge(
            Gauge::ChunksResident,
            self.city_map
                .as_ref()
                .map_or(0, |city| city.chunks.len() as u32),
        );
        let city_draws = world_draws.len() - hero_draws;
        // v0.2.3 drivable fleet + ambient traffic, culled to 180 m so the
        // expanded map keeps `visible_draws <= 650` from street level.
        let vehicle_light_budget = 8usize;
        let mut vehicle_lights: Vec<LocalLightGpu> = Vec::new();
        // The patrol car is uploaded through the police-asset path, not the
        // civilian `vehicle_sets` map; fall back to that set so the v0.2.14
        // gunship targets (and any spawned police hull) draw.
        // Flush queued soft-body vehicle deformation impacts (structure, car-vs-car,
        // gunfire/rockets) and upload only dirty dynamic vertex buffers.
        if !self.pending_vehicle_impacts.is_empty() {
            let pending = std::mem::take(&mut self.pending_vehicle_impacts);
            let police_patrol_set = self.police_vehicle_assets[0].as_ref();
            for (veh_id, hit_pos, push_dir, strength, radius) in pending {
                let Some(actor) = self.vehicles.actors.iter().find(|a| a.id == veh_id) else {
                    continue;
                };
                let Some(set) = self.vehicle_sets.get(&actor.kind).or(
                    if actor.kind == VehicleKind::PatrolCar {
                        police_patrol_set
                    } else {
                        None
                    },
                ) else {
                    continue;
                };
                let Some(kin) = actor.body_kinematics(&self.physics) else {
                    continue;
                };
                let model_pos = kin.pos - kin.up() * set.collision_center().y;
                self.vehicle_deform.apply_world_impact(
                    renderer,
                    veh_id,
                    set.graph(),
                    model_pos,
                    kin.rot,
                    hit_pos,
                    push_dir,
                    strength,
                    radius,
                );
            }
            self.vehicle_deform.flush_dirty(renderer);
        }
        let police_patrol_set = self.police_vehicle_assets[0].as_ref();
        for actor in &self.vehicles.actors {
            let set =
                self.vehicle_sets
                    .get(&actor.kind)
                    .or(if actor.kind == VehicleKind::PatrolCar {
                        police_patrol_set
                    } else {
                        None
                    });
            let Some(set) = set else {
                continue;
            };
            let Some(kin) = actor.body_kinematics(&self.physics) else {
                continue;
            };
            if kin.pos.distance(cam_pos) > 180.0 {
                continue;
            }
            // `kin.pos` is the collider centre while the GLB origin is the tyre
            // contact patch, so drop the model by the collider's model-space
            // height instead of adding the ride height twice.
            // `BodyKinematics` and the GLB assets both treat `-Z` as forward,
            // while `VehicleRenderSet` bakes a `PI` Y-flip for `+Z`-forward
            // lane/rules callers. Cancel that flip here so W drives forward,
            // headlights face the travel direction, and A/D match the front axle.
            let base = Mat4::from_translation(kin.pos - kin.up() * set.collision_center().y)
                * Mat4::from_quat(kin.rot)
                * Mat4::from_rotation_y(std::f32::consts::PI);
            let (door_open, body_rock) = if let Some((vid, elapsed, duration, is_exit, _, _)) =
                self.vehicle_door_anim
                && vid == actor.id
            {
                let u = (elapsed / duration.max(0.01)).clamp(0.0, 1.0);
                // Smooth GTA door choreography: open (0..0.28), hold (0.28..0.55), shut (0.55..1.0)
                let open = if u < 0.28 {
                    let t = u / 0.28;
                    t * t * (3.0 - 2.0 * t)
                } else if u < 0.55 {
                    1.0
                } else {
                    let t = (u - 0.55) / 0.45;
                    1.0 - t * t * (3.0 - 2.0 * t)
                };
                // Subtle weight-shift roll & dip as the player steps in/out (applies to all vehicles).
                let wave = (u * std::f32::consts::PI).sin();
                let rock = wave * if is_exit { -0.022 } else { 0.028 };
                (open, rock)
            } else if actor.occupant == Occupant::Empty && !actor.exploded {
                let dist = self.player.controller.pos.distance(kin.pos);
                // Slight ajar anticipation when standing right at the driver door.
                (((1.0 - (dist - 1.5) / 1.4).clamp(0.0, 1.0)) * 0.18, 0.0)
            } else {
                (0.0, 0.0)
            };
            let base = if body_rock.abs() > 1e-4 {
                base * Mat4::from_translation(Vec3::new(0.0, -body_rock.abs() * 1.4, 0.0))
                    * Mat4::from_rotation_z(body_rock)
            } else {
                base
            };
            let pose = crate::vehicle_glb::VehiclePose {
                steer: actor.wheels.steer,
                spin: actor.wheels.spin_angle[crate::vehicle_glb::WheelCorner::FrontLeft.index()],
                lod: u8::from(kin.pos.distance(cam_pos) > 80.0),
                beacon: if actor.siren_on && !actor.exploded {
                    crate::vehicles::VehicleActor::siren_beacon(self.vehicles.siren_clock)
                } else {
                    [0.0, 0.0]
                },
                lamps: if actor.lights_on && !actor.exploded {
                    1.0
                } else {
                    0.0
                },
                damage: (1.0 - actor.hp / actor.max_hp().max(1.0)).clamp(0.0, 1.0),
                exploded: actor.exploded,
                door_open,
            };
            set.append_draws_deformed(
                base,
                &pose,
                &actor.wheels.travel,
                self.vehicle_deform.mesh_overrides(actor.id),
                &mut world_draws,
            );
            if vehicle_lights.len() < vehicle_light_budget {
                set.append_lights(base, &pose, &mut vehicle_lights);
            }
        }
        if let (Some(net), Some(pool)) = (self.lane_network.as_ref(), self.ambient_traffic.as_ref())
        {
            for car in pool.vehicles() {
                let Some(set) = self.vehicle_sets.get(&ambient_vehicle_kind(car.archetype)) else {
                    continue;
                };
                let Some(mut position) = pool.vehicle_position(net, car) else {
                    continue;
                };
                if position.distance(cam_pos) > 180.0 {
                    continue;
                }
                position.y = crate::vehicles::ground_ambient_car_y(
                    &self.physics,
                    position.x,
                    position.y,
                    position.z,
                );
                let distance = position.distance(cam_pos);
                let Some(lane) = net.lane(car.lane) else {
                    continue;
                };
                let tangent = (lane.end - lane.start).normalize_or_zero();
                let yaw = tangent.x.atan2(tangent.z);
                // Lane samples are already at ground level, matching the GLB's
                // contact-patch origin, so no collider-centre offset applies.
                let base = Mat4::from_translation(position) * Mat4::from_rotation_y(yaw);
                let pose = crate::vehicle_glb::VehiclePose {
                    steer: 0.0,
                    spin: (self.timestep.total_sim_time * car.speed_mps
                        / car.archetype.length_m().max(1.0))
                    .rem_euclid(std::f32::consts::TAU),
                    lod: u8::from(distance > 80.0),
                    beacon: [0.0, 0.0],
                    lamps: 1.0,
                    damage: 0.0,
                    exploded: false,
                    door_open: 0.0,
                };
                set.append_draws(base, &pose, &mut world_draws);
                // v0.3.1 P3B/D: near ambient cars contribute headlight/taillight
                // pools within the shared vehicle light budget.
                if distance <= 120.0 && vehicle_lights.len() < vehicle_light_budget {
                    set.append_lights(base, &pose, &mut vehicle_lights);
                }
            }
        }
        let night_factor =
            crate::cyber_vehicles::street_lamp_night_factor(self.settings.time_of_day);
        if let Some(cyber) = self.cyber_vehicles.as_ref() {
            cyber.append_draws(cam_pos, night_factor, &mut world_draws);
        }
        if let Some(subway) = self.subway.as_ref() {
            subway.append_draws(&mut world_draws);
        }
        let vehicle_draws = world_draws.len() - hero_draws - city_draws;
        // Phase 4b armoured van actor: body, cab, wheels and rear doors.
        if let Some(transport) = self.mode_state.gta().and_then(|gta| gta.transport()) {
            append_transport_draws(&map.assets, transport, &mut world_draws);
        }
        // Phase 5 police vehicles: node-aware GLB draws (wheel pivots, LOD0/LOD1)
        // plus the light bar / head lamp local lights.
        let mut police_lights: Vec<LocalLightGpu> = Vec::new();
        for actor in &self.police_vehicles {
            // V: while the dispatch owns a physical hull the registry actor
            // draws the only mesh. Drawing the rules pose as well puts two cars
            // in one place (one id, one mesh, one hull); keep only its lights.
            if actor
                .vehicle_id
                .is_some_and(|id| self.vehicles.actor(id).is_some())
            {
                if let Some(set) =
                    self.police_vehicle_assets[police_kind_index(actor.rules.kind)].as_ref()
                {
                    let base = Mat4::from_translation(Vec3::from(actor.rules.pos))
                        * Mat4::from_rotation_y(actor.rules.yaw);
                    let pose = crate::vehicle_glb::VehiclePose {
                        steer: actor.rules.steer,
                        spin: actor.rules.wheel_spin,
                        lod: 1,
                        beacon: actor.rules.beacon(),
                        lamps: if actor.rules.headlights { 1.0 } else { 0.0 },
                        damage: 0.0,
                        exploded: false,
                        door_open: 0.0,
                    };
                    set.append_lights(base, &pose, &mut police_lights);
                }
                continue;
            }
            let slot = police_kind_index(actor.rules.kind);
            let Some(set) = self.police_vehicle_assets[slot].as_ref() else {
                continue;
            };
            let position = Vec3::from(actor.rules.pos);
            let base = Mat4::from_translation(position) * Mat4::from_rotation_y(actor.rules.yaw);
            let pose = crate::vehicle_glb::VehiclePose {
                steer: actor.rules.steer,
                spin: actor.rules.wheel_spin,
                lod: u8::from(
                    cam_pos.distance(position) > crate::police_response::GTA_POLICE_LOD_DISTANCE,
                ),
                beacon: actor.rules.beacon(),
                lamps: if actor.rules.headlights { 1.0 } else { 0.0 },
                damage: 0.0,
                exploded: false,
                door_open: 0.0,
            };
            set.append_draws(base, &pose, &mut world_draws);
            set.append_lights(base, &pose, &mut police_lights);
        }
        let mut raid_lights: Vec<LocalLightGpu> = Vec::new();
        if let Some(raid) = &self.raid {
            for container in &raid.containers {
                let Some(anchor) = self.raid_container_anchors.get(container.anchor) else {
                    continue;
                };
                let (mat, tint) = match container.kind {
                    crate::modes::ContainerKind::TechCrate => {
                        (map.assets.mat_c4, Vec3::new(0.4, 0.95, 1.35))
                    }
                    crate::modes::ContainerKind::IntelBox => {
                        (map.assets.mat_flash, Vec3::new(1.3, 0.95, 0.45))
                    }
                    crate::modes::ContainerKind::FieldCache => {
                        (map.assets.mat_metal, Vec3::new(0.8, 0.85, 0.9))
                    }
                };
                let tint = if container.searched {
                    tint * 0.35
                } else {
                    tint
                };
                world_draws.push(DrawCmd {
                    mesh_id: map.assets.box_mesh,
                    material_id: mat,
                    model: Mat4::from_translation(*anchor + Vec3::Y * 0.28)
                        * Mat4::from_scale(Vec3::new(0.52, 0.52, 0.52)),
                    tint,
                    snow_weight: 0.0,
                    cast_shadow: true,
                });
            }
            let ex = &raid.extraction;
            let beacon = self.raid_extract_positions[ex.active];
            let open = ex.is_open();
            let beacon_tint = if open {
                Vec3::new(0.35, 1.7, 0.75)
            } else {
                Vec3::new(1.5, 0.85, 0.25)
            };
            world_draws.push(DrawCmd {
                mesh_id: map.assets.box_mesh,
                material_id: map.assets.mat_spark_dot,
                model: Mat4::from_translation(beacon + Vec3::Y * 1.5)
                    * Mat4::from_scale(Vec3::new(0.20, 3.0, 0.20)),
                tint: beacon_tint,
                snow_weight: -2.0,
                cast_shadow: false,
            });
            raid_lights.push(LocalLightGpu {
                pos_radius: [beacon.x, beacon.y + 1.4, beacon.z, 9.0],
                color_int: if open {
                    [0.25, 1.4, 0.55, 5.0]
                } else {
                    [1.2, 0.6, 0.15, 2.0]
                },
            });
        }
        if !self.net.as_ref().is_some_and(|n| n.connected) {
            for bot in &self.bots {
                if crate::character_rig::anim_lod_band(bot.pos.distance(cam_pos))
                    == crate::character_rig::AnimLodBand::Culled
                {
                    continue;
                }
                if self.screenshot_path.is_none()
                    || self.test_bullet_time
                    || self.raid.is_some()
                    || self.mode_state.mode() == GameMode::Gta
                {
                    bot.append_draws(&map.assets, self.player.bullet_time_blend, &mut world_draws);
                }
            }
        }
        for rp in self.remotes.values() {
            if crate::character_rig::anim_lod_band(rp.pos.distance(cam_pos))
                == crate::character_rig::AnimLodBand::Culled
            {
                continue;
            }
            rp.append_draws(&map.assets, self.player.bullet_time_blend, &mut world_draws);
        }
        self.ballistics
            .append_draws(&map.assets, cam_pos, &mut world_draws);
        self.explosives
            .append_draws(&map.assets, &self.physics, &mut world_draws);

        // v0.2.3 appearance: only palette-UV procedural rigs take the cached
        // palette material. Scanned GLB characters (the player roster, the GTA
        // NPCs) keep their authored base colour / normal / ORM set - the palette
        // atlas has a different UV layout and would scramble their texture.
        {
            let mut uploader =
                crate::character_custom::palette_baker::RendererTextureUploader::new(renderer);
            let app = self.player_appearance.sanitized();
            if let Some(rig) = self.character_rig.as_mut()
                && rig.uses_palette_uvs
            {
                rig.material_id = self.appearance_cache.material_for(&app, &mut uploader);
            }
            for bot in &mut self.bots {
                let app = appearance_for_seed(bot.id);
                if let Some(rig) = bot.rig.as_mut()
                    && rig.uses_palette_uvs
                {
                    rig.material_id = self.appearance_cache.material_for(&app, &mut uploader);
                }
            }
            for rp in self.remotes.values_mut() {
                let app = CharacterAppearance::from_net(rp.appearance.to_bytes()).sanitized();
                if let Some(rig) = rp.rig.as_mut()
                    && rig.uses_palette_uvs
                {
                    rig.material_id = self.appearance_cache.material_for(&app, &mut uploader);
                }
            }
        }
        if let Some(library) = &self.attachments {
            for bot in &self.bots {
                if !bot.alive {
                    continue;
                }
                let Some(rig) = &bot.rig else {
                    continue;
                };
                let app = appearance_for_seed(bot.id);
                let world = Mat4::from_translation(bot.pos)
                    * Mat4::from_rotation_y(bot.yaw + std::f32::consts::PI)
                    * Mat4::from_scale(Vec3::splat(bot.body_scale.max(0.1)));
                for attachment in library.draws(&app, rig, world).iter() {
                    world_draws.push(DrawCmd {
                        mesh_id: attachment.mesh_id,
                        material_id: attachment.material_id,
                        model: attachment.transform,
                        tint: bot.tint,
                        snow_weight: 0.0,
                        cast_shadow: true,
                    });
                }
            }
            for rp in self.remotes.values() {
                if rp.hp <= 0.0 {
                    continue;
                }
                let Some(rig) = &rp.rig else {
                    continue;
                };
                let app = CharacterAppearance::from_net(rp.appearance.to_bytes()).sanitized();
                let world = Mat4::from_translation(rp.pos) * Mat4::from_rotation_y(rp.body_yaw);
                for attachment in library.draws(&app, rig, world).iter() {
                    world_draws.push(DrawCmd {
                        mesh_id: attachment.mesh_id,
                        material_id: attachment.material_id,
                        model: attachment.transform,
                        tint: Vec3::ONE,
                        snow_weight: 0.0,
                        cast_shadow: true,
                    });
                }
            }
        }

        let mut player_shadow = None;
        // While driving the chassis is the avatar, except during the active
        // get-in / get-out door animation where the character ducks, steps,
        // and slides through the open doorway.
        let door_anim_active = self
            .vehicle_door_anim
            .filter(|(_, e, d, _, _, _)| *e < *d * 0.86);
        if third_person
            && self.player.hp > 0.0
            && (self.vehicles.driven.is_none() || door_anim_active.is_some())
        {
            if let Some(rig) = &mut self.character_rig {
                let w_kind = self.player.active_weapon().map(|w| w.kind);
                let cam_face_yaw = (-self.player.yaw.sin()).atan2(-self.player.yaw.cos());
                let aim_yaw_delta = (cam_face_yaw - self.player.body_yaw + std::f32::consts::PI)
                    .rem_euclid(std::f32::consts::TAU)
                    - std::f32::consts::PI;
                let mut crouch_t = if self.screenshot_pose == Some(ScreenshotPose::Crouch) {
                    1.0
                } else {
                    self.player.controller.crouch_t
                };
                let body_fwd =
                    Vec3::new(self.player.body_yaw.sin(), 0.0, self.player.body_yaw.cos());
                let (mut pose_vel, mut pose_aim) = match self.screenshot_pose {
                    Some(ScreenshotPose::Idle) | Some(ScreenshotPose::Crouch) => (Vec3::ZERO, 0.0),
                    Some(ScreenshotPose::Aim) => (Vec3::ZERO, 1.0),
                    Some(ScreenshotPose::Run) => (body_fwd * 4.8, 0.0),
                    Some(ScreenshotPose::Sprint) => (body_fwd * 7.6, 0.0),
                    None if self.vehicles.driven.is_some() => (Vec3::ZERO, 0.0),
                    None => (self.player.controller.vel, self.player.aim_blend),
                };
                let mut char_pos = self.player.controller.pos;
                let mut char_yaw = self.player.body_yaw;
                let mut door_lean = 0.0f32;
                let mut door_unarmed = false;
                if let Some((_, elapsed, duration, is_exit, start_pos, target_pos)) =
                    door_anim_active
                {
                    let u = (elapsed / duration.max(0.01)).clamp(0.0, 1.0);
                    let step_t = if is_exit {
                        ((u - 0.14) / 0.68).clamp(0.0, 1.0)
                    } else {
                        ((u - 0.08) / 0.72).clamp(0.0, 1.0)
                    };
                    let smooth = step_t * step_t * (3.0 - 2.0 * step_t);
                    char_pos = start_pos.lerp(target_pos, smooth);
                    let delta = target_pos - start_pos;
                    if delta.length_squared() > 0.01 {
                        char_yaw = delta.x.atan2(delta.z);
                        let ease = if is_exit {
                            1.0 - smooth
                        } else {
                            (1.0 - smooth) * (1.0 - ((step_t - 0.65) / 0.35).clamp(0.0, 1.0))
                        };
                        pose_vel = delta.normalize() * (2.4 * ease);
                    }
                    // Duck into the doorway when entering; stand up smoothly when exiting.
                    crouch_t = if is_exit {
                        (1.0 - u * 1.35).clamp(0.0, 1.0)
                    } else {
                        (u * 1.45).clamp(0.0, 1.0)
                    };
                    door_lean =
                        (u * std::f32::consts::PI).sin() * if is_exit { 0.16 } else { 0.22 };
                    pose_aim = 0.0;
                    door_unarmed = true;
                }
                let anim = CharacterAnimState {
                    dt: (1.0 / 60.0) * (1.0 - 0.90 * self.player.bullet_time_blend),
                    time: self.sim_anim_time,
                    world_vel: pose_vel,
                    body_yaw: char_yaw,
                    body_yaw_vel: self.body_yaw_vel,
                    grounded: self.player.controller.grounded,
                    crouch_t,
                    pre_jump_t: self.player.controller.pre_jump_t,
                    vel_y: self.player.controller.vel.y,
                    aim_blend: pose_aim,
                    aim_pitch: self.player.pitch + self.player.recoil_pitch,
                    aim_yaw_delta,
                    recoil_kick: self.player.viewmodel_kick,
                    unarmed: w_kind.is_none() || door_unarmed,
                    holding_knife: matches!(w_kind, Some(WeaponKind::Knife)) && !door_unarmed,
                    holding_pistol: matches!(w_kind, Some(WeaponKind::Deagle)) && !door_unarmed,
                    holding_grenade: w_kind.is_some_and(|k| k.is_grenade()) && !door_unarmed,
                };
                rig.update_and_skin(renderer, &anim);

                let char_world = if door_lean.abs() > 1e-4 {
                    Mat4::from_translation(char_pos)
                        * Mat4::from_rotation_y(char_yaw)
                        * Mat4::from_rotation_x(door_lean)
                } else if self.player.bump_timer > 0.0 {
                    let t = (1.0 - self.player.bump_timer / 0.42).clamp(0.0, 1.0);
                    let wave = (t * std::f32::consts::PI).sin()
                        * (1.0 - t * 0.4)
                        * self.player.bump_strength;
                    let lean = 0.22 * wave;
                    Mat4::from_translation(self.player.controller.pos)
                        * Mat4::from_rotation_y(self.player.body_yaw)
                        * Mat4::from_rotation_x(lean * 0.7)
                        * Mat4::from_rotation_z(
                            lean * 0.9
                                * if self.player.bump_dir.x >= 0.0 {
                                    -1.0
                                } else {
                                    1.0
                                },
                        )
                } else {
                    Mat4::from_translation(self.player.controller.pos)
                        * Mat4::from_rotation_y(self.player.body_yaw)
                };
                player_shadow = Some(rig.shadow_proxies(char_world, char_pos.y));
                world_draws.push(DrawCmd {
                    mesh_id: rig.mesh_id,
                    material_id: rig.material_id,
                    model: char_world,
                    tint: Vec3::ONE,
                    snow_weight: 0.0,
                    cast_shadow: true,
                });

                // v0.2.3 headwear / back-gear sockets ride the skinned bones.
                if let Some(library) = &self.attachments {
                    for attachment in library
                        .draws(&self.player_appearance, rig, char_world)
                        .iter()
                    {
                        world_draws.push(DrawCmd {
                            mesh_id: attachment.mesh_id,
                            material_id: attachment.material_id,
                            model: attachment.transform,
                            tint: Vec3::ONE,
                            snow_weight: 0.0,
                            cast_shadow: true,
                        });
                    }
                }

                if let Some(kind) = w_kind {
                    let (mesh_id, material_id) = weapon_mesh_and_mat(&map.assets, kind);
                    let w_mat = rig.weapon_hand_matrix(
                        char_world,
                        kind == WeaponKind::Knife,
                        kind == WeaponKind::Deagle,
                    );
                    self.player.last_hand_pos =
                        (w_mat * glam::Vec4::new(0.42, 0.0, 0.0, 1.0)).truncate();
                    world_draws.push(DrawCmd {
                        mesh_id,
                        material_id,
                        model: w_mat,
                        tint: Vec3::ONE,
                        snow_weight: 0.0,
                        cast_shadow: true,
                    });
                }
            }
        }

        let mut vm_draws = Vec::new();
        if !third_person && !self.no_hud && self.screenshot_path.is_none() {
            if let Some(w) = self.player.active_weapon() {
                if !self.player.scoped {
                    let (mesh_id, material_id) = weapon_mesh_and_mat(&map.assets, w.kind);
                    let model = viewmodel_matrix(
                        self.player.controller.eye_pos(),
                        self.player.yaw + self.player.recoil_yaw,
                        self.player.pitch + self.player.recoil_pitch,
                        self.player.viewmodel_kick,
                        self.player.walk_phase,
                        w.kind,
                    );
                    vm_draws.push(DrawCmd {
                        mesh_id,
                        material_id,
                        model,
                        tint: Vec3::ONE,
                        snow_weight: 0.0,
                        cast_shadow: false,
                    });
                }
            }
        }

        let mut lights: Vec<LocalLightGpu> = map.map_lamps.clone();
        // Apple Store Jiefangbei indoor LED lighting + GuoTai Mall entrance glow.
        if crate::city_chunks::geography_cq::active() {
            let ax = crate::city_chunks::geography_cq::APPLE_X;
            let az = crate::city_chunks::geography_cq::APPLE_Z;
            let deck = crate::city_chunks::geography_cq::chunk_ground_y(ax, az)
                .unwrap_or(crate::city_chunks::geography_cq::PLAZA_DECK_Y);
            let floor = deck + crate::city_chunks::geography_cq::APPLE_PLATFORM_RISE_M;
            let under_ceil = deck - 0.90;
            for &(ox, oz) in &[
                (-8.5f32, -5.0f32),
                (0.0, -5.0),
                (8.5, -5.0),
                (-8.5, 5.0),
                (0.0, 5.0),
                (8.5, 5.0),
            ] {
                lights.push(LocalLightGpu {
                    pos_radius: [ax + ox, under_ceil, az + oz, 16.0],
                    color_int: [0.96, 0.98, 1.0, 2.8],
                });
            }
            for k in 0..4 {
                let a = std::f32::consts::FRAC_PI_2 * k as f32;
                lights.push(LocalLightGpu {
                    pos_radius: [ax + a.cos() * 4.8, floor + 0.65, az + a.sin() * 4.8, 12.0],
                    color_int: [1.0, 0.95, 0.88, 2.1],
                });
            }
            // GuoTai Mall warm amber-gold entrance glow (Photo 2).
            lights.push(LocalLightGpu {
                pos_radius: [341.0, deck + 2.6, 672.5, 18.0],
                color_int: [1.0, 0.72, 0.24, 3.2],
            });
            lights.push(LocalLightGpu {
                pos_radius: [341.0, deck - 3.0, 667.0, 14.0],
                color_int: [1.0, 0.62, 0.20, 2.4],
            });
            // v0.3.1 P3C: mall lobby, Apple Store and art museum interior pools
            // (capped at 24 lights; cached across frames).
            lights.extend_from_slice(cq_interior_lights());
            // Bright Jiefangbei plaza chandelier and perimeter road lamp pools.
            let plaza_lamp_scale = night_factor.max(0.45);
            for mut lamp in crate::city_chunks::geography_cq::plaza_lamp_local_lights() {
                lamp.color_int[3] *= plaza_lamp_scale;
                lights.push(lamp);
            }
            // 4 external ground-mounted side spotlights placed around the
            // Jiefangbei Monument ring rim (r = 12.2 m) aiming inward onto the
            // tower shaft and clock crown so the monument reads as side-lit
            // rather than glowing from within.
            let mx = crate::city_chunks::geography_cq::MONUMENT_X;
            let mz = crate::city_chunks::geography_cq::MONUMENT_Z;
            let mg = crate::city_chunks::geography_cq::chunk_ground_y(mx, mz)
                .unwrap_or(crate::city_chunks::geography_cq::PLAZA_DECK_Y);
            for k in 0..4 {
                let a = std::f32::consts::FRAC_PI_4 + std::f32::consts::FRAC_PI_2 * k as f32;
                let (sa, ca) = a.sin_cos();
                // Visible warm fixture pool at the outer rim housing.
                lights.push(LocalLightGpu {
                    pos_radius: [mx + ca * 12.2, mg + 0.9, mz + sa * 12.2, 11.0],
                    color_int: [1.0, 0.84, 0.56, 3.8 * plaza_lamp_scale],
                });
                // Inward side-grazing beam hitting the shaft & clock face.
                lights.push(LocalLightGpu {
                    pos_radius: [mx + ca * 8.2, mg + 12.5, mz + sa * 8.2, 24.0],
                    color_int: [1.0, 0.82, 0.52, 6.2 * plaza_lamp_scale],
                });
            }
            // 6 warm exterior uplights around Chongqing Art Museum
            // (ART_MUSEUM_CENTER = (307.0, 539.3962)) framing the cantilevered
            // red cubes and crisscrossed chopstick roof.
            let am_center = glam::Vec2::new(307.0, 539.3962);
            let (am_sy, am_cy) = (-1.768359f32).sin_cos();
            let am_fwd = glam::Vec2::new(am_sy, am_cy);
            let am_right = glam::Vec2::new(am_fwd.y, -am_fwd.x);
            let am_y0 = crate::city_chunks::geography_cq::chunk_ground_y(am_center.x, am_center.y)
                .unwrap_or_else(|| {
                    crate::city_chunks::geography_cq::terrain_y(am_center.x, am_center.y)
                });
            for &(r, f, dy, radius, intensity) in &[
                (-15.5f32, 16.5f32, 5.5f32, 26.0f32, 8.5f32),
                (15.5, 16.5, 5.5, 26.0, 8.5),
                (0.0, 19.0, 6.5, 28.0, 9.0),
                (-18.5, -2.0, 7.5, 28.0, 8.5),
                (18.5, -2.0, 7.5, 28.0, 8.5),
                (0.0, -18.0, 8.5, 30.0, 9.0),
            ] {
                let wx = am_center.x + am_right.x * r + am_fwd.x * f;
                let wz = am_center.y + am_right.y * r + am_fwd.y * f;
                lights.push(LocalLightGpu {
                    pos_radius: [wx, am_y0 + dy, wz, radius],
                    color_int: [1.0, 0.78, 0.48, intensity * plaza_lamp_scale],
                });
            }
        }
        lights.extend(raid_lights);
        lights.extend(police_lights);
        lights.extend(vehicle_lights);
        if let Some(cyber) = self.cyber_vehicles.as_ref() {
            cyber.append_lights(cam_pos, night_factor, &mut lights);
        }
        if let Some(subway) = self.subway.as_ref() {
            subway.append_lights(cam_pos, &mut lights);
        }
        self.ballistics.append_lights(&mut lights);
        self.explosives.append_lights(&mut lights);

        // `pbr.wgsl` evaluates local lights in a forward loop per fragment;
        // cull out-of-range lights and cap to the most influential nearest
        // lights per quality preset so Standard stays fast at night.
        let max_forward_lights = match self.quality_preset {
            QualityPreset::Performance => 20usize,
            QualityPreset::Standard => 32usize,
            QualityPreset::Ultra => 52usize,
        };
        lights.retain(|l| {
            let p = Vec3::new(l.pos_radius[0], l.pos_radius[1], l.pos_radius[2]);
            let r = l.pos_radius[3].max(0.5);
            l.color_int[3] > 0.02 && p.distance_squared(cam_pos) <= (r + 95.0) * (r + 95.0)
        });
        if lights.len() > max_forward_lights {
            lights.sort_by(|a, b| {
                let da = Vec3::new(a.pos_radius[0], a.pos_radius[1], a.pos_radius[2])
                    .distance(cam_pos)
                    - a.pos_radius[3];
                let db = Vec3::new(b.pos_radius[0], b.pos_radius[1], b.pos_radius[2])
                    .distance(cam_pos)
                    - b.pos_radius[3];
                da.total_cmp(&db)
            });
            lights.truncate(max_forward_lights);
        }

        self.occluders_scratch.clear();
        self.occluders_scratch.extend_from_slice(&map.static_aabbs);
        self.destruction
            .append_active_aabbs(&mut self.occluders_scratch);

        let cam = CameraParams {
            pos: cam_pos,
            view: cam_view,
            proj,
        };
        // v0.3.1 P3C: re-anchor the GI probe grid inside covered interiors and
        // restore the outdoor CQ slice volume when outside every zone.
        if crate::city_chunks::geography_cq::active() {
            if renderer.gi.select_interior_volume(cam.pos).is_none() {
                renderer.gi.set_volume(Vec3::new(292.0, 74.0, 650.0), 7.5);
            }
        }
        let indoor = map.is_indoor(cam.pos);
        // Tactical FX: the flashlight rides the camera; the laser endpoint comes from
        // the existing physics ray cast so the beam terminates on real geometry.
        let view_inv = cam_view.inverse();
        let cam_fwd = view_inv.transform_vector3(Vec3::NEG_Z).normalize();
        let cam_right = view_inv.transform_vector3(Vec3::X).normalize();
        let cam_up = view_inv.transform_vector3(Vec3::Y).normalize();
        // v0.2.7 W1 live reticle read-out. Development only: the overlay is opt-in,
        // and the read-out is rate-limited so a recording run stays readable.
        if let Some(overlay) = self.v027.as_ref()
            && overlay.pick
            && self.timestep.total_sim_time - self.v027_last_pick_s >= 1.0
        {
            self.v027_last_pick_s = self.timestep.total_sim_time;
            let fov_deg = 2.0 * (1.0 / proj.y_axis.y).atan().to_degrees();
            let yaw = (-cam_fwd.x).atan2(-cam_fwd.z);
            let pitch = cam_fwd.y.clamp(-1.0, 1.0).asin();
            crate::v027_overlay::tick(
                overlay,
                &mut self.v027_runtime,
                cam.pos,
                yaw,
                pitch,
                fov_deg,
            );
        }
        let spot = if self.flashlight_on {
            Some(SpotLight {
                pos: cam_pos - Vec3::Y * 0.10,
                dir: cam_fwd,
                color: Vec3::new(1.0, 0.93, 0.82),
                intensity: 7.5,
                range: 26.0,
                outer_cos: 0.86,
            })
        } else {
            None
        };
        let laser = match self.laser_mode {
            0 => None,
            mode => {
                let ir = mode == 2;
                // IR sights stay invisible unless the NVG overlay is active.
                let visible = !ir || self.view_mode == ViewMode::Nvg;
                // Ray goes down the crosshair from the eye; the emitter itself sits at a
                // gun-barrel offset and converges on the aim point, so the beam reads as
                // a slight diagonal from the camera instead of a single pixel.
                let len = engine_physics::cast_ray(&self.physics, cam_pos, cam_fwd, 90.0, true)
                    .map_or(90.0, |hit| (hit.pos - cam_pos).length());
                let start = cam_pos + cam_fwd * 0.45 + cam_right * 0.17 - cam_up * 0.13;
                Some(LaserSight {
                    start,
                    end: cam_pos + cam_fwd * len,
                    intensity: if visible { 1.0 } else { 0.0 },
                    ir,
                })
            }
        };
        let frame = FrameParams {
            time: self.timestep.total_sim_time,
            dt: 1.0 / 60.0,
            flash_alpha: self.player.flash_alpha,
            damage_vignette: self.player.damage_vignette,
            indoor_factor: indoor,
            bullet_time: self.player.bullet_time_blend,
            player_shadow,
            fx: FrameFx {
                spot,
                laser,
                view_mode: self.view_mode,
            },
        };

        let prop_markers: Vec<(Vec3, String, bool)> = self
            .mode_state
            .gta()
            .map(|gta| {
                self.gta_prop_sites
                    .iter()
                    .filter(|site| self.player.controller.pos.distance(site.pos) <= 22.0)
                    .map(|site| {
                        let prop = gta.prop(site.id);
                        let status = match prop {
                            Some(prop) if prop.disabled => "DISABLED",
                            Some(prop) if prop.robbed => "EMPTY",
                            _ if site.kind.is_lootable() => "LOOT",
                            _ if site.kind == RobberyPropKind::BribeTerminal => "BRIBE",
                            _ => "LIVE",
                        };
                        (
                            site.pos + Vec3::Y * (site.mount_height + 0.6),
                            format!("{} {}", site.kind.label(), status),
                            prop.is_some_and(|prop| prop.disabled),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let gang_markers: Vec<(Vec3, String, bool)> = self
            .mode_state
            .gta()
            .map(|gta| {
                let mut seen = Vec::new();
                let mut markers = Vec::new();
                for tracked in &self.gta_gang_bots {
                    if seen.contains(&tracked.cohort_id) {
                        continue;
                    }
                    let Some(cohort) = gta.cohort(tracked.cohort_id) else {
                        continue;
                    };
                    let Some(bot) = self.bots.get(tracked.bot_index) else {
                        continue;
                    };
                    if !bot.alive || self.player.controller.pos.distance(bot.pos) > 20.0 {
                        continue;
                    }
                    seen.push(tracked.cohort_id);
                    markers.push((
                        bot.pos + Vec3::Y * 2.15,
                        format!(
                            "{}  {}/{}",
                            tracked.faction.label(),
                            cohort.alive,
                            cohort.size
                        ),
                        cohort.aggro,
                    ));
                }
                markers
            })
            .unwrap_or_default();
        let hold_progress = self.gta_hold.as_ref().map(HoldTimer::progress);
        let radio_track = self.audio.radio_track_title().map(str::to_owned);
        let gta_hud = self.mode_state.gta().map(|gta| hud_view::GtaHudState {
            state: gta,
            journal_open: self.gta_journal_open,
            journal_index: self.gta_journal_index,
            prompt: self.gta_prompt.clone(),
            hold_progress,
            mission_target: gta
                .active_mission()
                .and_then(|mission| gta_objective_anchor(mission.id, mission.objective)),
            pulse_time: self.sim_anim_time,
            radio_track: radio_track.as_deref(),
            radio_paused: self.audio.radio_paused(),
            prop_markers: &prop_markers,
            gang_markers: &gang_markers,
            view_proj: proj * cam_view,
            player_pos: self.player.controller.pos,
        });
        let mode_hud = hud_view::ModeHudState {
            mode: self.mode_state.mode(),
            hunt: self.mode_state.hunt(),
            gunrace: self.mode_state.gunrace(),
            siege: self.mode_state.siege(),
            gta: gta_hud,
        };

        // Reference-space UI layout: physical pixels / DPI, scaled from the
        // 1920x1080 design and clamped 0.6..2.0. `auto` follows the window.
        let layout = UiLayout::new(
            renderer.ctx.size.0,
            renderer.ctx.size.1,
            renderer.ctx.dpi_scale,
            self.settings.ui_scale,
        );

        // v0.2.3 minimap icons: player, police, objective, extraction, fixers
        // and every nearby vehicle.
        let mut minimap_icons: Vec<engine_render::MinimapIcon> = Vec::with_capacity(32);
        let mut push_icon = |kind: engine_render::MinimapIconKind, pos: Vec3, yaw: f32| {
            minimap_icons.push(engine_render::MinimapIcon {
                kind,
                pos: glam::Vec2::new(pos.x, pos.z),
                yaw,
            });
        };
        push_icon(
            engine_render::MinimapIconKind::Player,
            self.player.controller.pos,
            self.player.body_yaw,
        );
        for actor in &self.police_vehicles {
            push_icon(
                engine_render::MinimapIconKind::Police,
                Vec3::from(actor.rules.pos),
                actor.rules.yaw,
            );
        }
        for actor in &self.vehicles.actors {
            if let Some(kin) = actor.body_kinematics(&self.physics) {
                push_icon(
                    engine_render::MinimapIconKind::Vehicle,
                    kin.pos,
                    kin.rot.to_euler(glam::EulerRot::YXZ).0,
                );
            }
        }
        if let Some(gta) = self.mode_state.gta() {
            if let Some(target) = gta
                .active_mission()
                .and_then(|mission| gta_objective_anchor(mission.id, mission.objective))
            {
                push_icon(engine_render::MinimapIconKind::Objective, target, 0.0);
            }
        }
        for fixer in crate::map_hk_cyberpunk::v022_gta_anchors::fixers() {
            push_icon(engine_render::MinimapIconKind::Fixer, fixer.anchor.pos, 0.0);
        }
        if let Some(extraction) = crate::map_hk_cyberpunk::extraction_anchors()
            .get(self.raid.as_ref().map_or(0, |raid| raid.extraction.active))
        {
            push_icon(
                engine_render::MinimapIconKind::Extraction,
                extraction.pos,
                0.0,
            );
        }
        let minimap_pose = engine_render::MinimapPose {
            position: glam::Vec2::new(self.player.controller.pos.x, self.player.controller.pos.z),
            yaw: self.player.body_yaw,
        };
        let minimap_view = if self.minimap_full {
            let full = crate::minimap_data::city_bounds();
            let zoom = self.map_zoom.clamp(1.0, 10.0);
            let half = glam::Vec2::new(full.width(), full.height()) * (0.5 / zoom);
            let player_xz =
                glam::Vec2::new(self.player.controller.pos.x, self.player.controller.pos.z);
            let mut center = player_xz + self.map_pan_offset;
            let min_c = full.min + half;
            let max_c = full.max - half;
            if min_c.x <= max_c.x {
                center.x = center.x.clamp(min_c.x, max_c.x);
            } else {
                center.x = (full.min.x + full.max.x) * 0.5;
            }
            if min_c.y <= max_c.y {
                center.y = center.y.clamp(min_c.y, max_c.y);
            } else {
                center.y = (full.min.y + full.max.y) * 0.5;
            }
            engine_render::MinimapView::Fixed(engine_render::MinimapBounds::new(
                center - half,
                center + half,
            ))
        } else {
            engine_render::MinimapView::Follow
        };
        // Vehicle readout: speed / hull while driving, `[F] DRIVE` while on foot.
        let drive_prompt =
            if self.mode_state.mode() == GameMode::Gta && self.vehicles.driven.is_none() {
                self.vehicles
                    .drive_prompt(&self.physics, self.player.controller.pos)
            } else {
                None
            };
        let driven_vehicle = self.vehicles.driven.and_then(|id| {
            self.vehicles.actor(id).map(|actor| {
                let speed = actor.last_speed.abs() * 3.6;
                (actor.kind.label(), speed, actor.hp, actor.max_hp())
            })
        });
        let vehicle_hud = driven_vehicle.map(|(name, speed, hp, max_hp)| hud_view::VehicleHud {
            driving: true,
            name,
            speed_kmh: speed,
            hp,
            max_hp,
            prompt: None,
        });
        let vehicle_hud = vehicle_hud.or_else(|| {
            drive_prompt.as_ref().map(|prompt| hud_view::VehicleHud {
                driving: false,
                name: prompt.kind.label(),
                speed_kmh: 0.0,
                hp: 0.0,
                max_hp: 0.0,
                prompt: Some(prompt.prompt.as_str()),
            })
        });

        if self.no_hud || (self.screenshot_path.is_some() && !self.screenshot_hud) {
            renderer.hud.clear();
        } else if self.pause_open {
            hud_view::build_pause_menu(
                &mut renderer.hud,
                &layout,
                &self.pause_menu,
                &self.settings,
            );
        } else if self.menu.is_open() {
            hud_view::build_splash_menu(
                &mut renderer.hud,
                &layout,
                &self.menu,
                &self.settings,
                Some(&self.player_appearance),
            );
        } else if self.inventory.is_open() {
            // v0.2.13 item 3: the wearable panel replaces the combat HUD while it
            // is open, drawn with the same HUD primitives as the pause overlay.
            hud_view::build_inventory(&mut renderer.hud, &layout, &self.inventory);
        } else {
            // Host hook (v0.2.12 §8.1): deck height let the current-street
            // tracker separate a stacked crossing.
            self.minimap_renderer
                .set_player_height(Some(self.player.controller.pos.y));
            let minimap_hud = hud_view::MinimapHud {
                renderer: &mut self.minimap_renderer,
                data: if self.minimap_full {
                    &self.minimap_overview
                } else {
                    &self.minimap_data
                },
                pose: minimap_pose,
                view: minimap_view,
                icons: &minimap_icons,
                current_district: crate::minimap_data::current_district_label(
                    self.player.controller.pos,
                ),
            };
            hud_view::build_hud(
                &mut renderer.hud,
                &layout,
                &self.player,
                &self.bots,
                &self.match_state,
                &self.explosives,
                renderer.weather.time_of_day,
                renderer.weather.snow_intensity,
                renderer.post.fxaa_enabled,
                renderer.post.retro_enabled(),
                self.input.cursor_locked || self.screenshot_path.is_some(),
                &mode_hud,
                &hud_view::LobbyHudState {
                    open: self.lobby_open,
                    focus_code: self.lobby_focus_code,
                    username: &self.lobby_username,
                    lobby_code: &self.lobby_code,
                    selected_char: self.selected_char,
                    connected: self.net.as_ref().is_some_and(|n| n.connected),
                    status: &self.lobby_status,
                    remotes: &self.remotes,
                    view_proj: proj * cam_view,
                    lobby_mode: self.lobby_mode,
                    lobby_raid: self.lobby_raid,
                    mode: self.net_mode.as_ref(),
                    mode_state: self.net_mode_state.as_ref(),
                    my_id: self.net.as_ref().map_or(0, |n| n.my_id),
                    appearance: Some(&self.player_appearance),
                },
                self.raid.as_ref(),
                self.raid_stash_credits,
                self.audio.acoustic_zone().label(),
                hud_view::HudExtras {
                    minimap: Some(minimap_hud),
                    vehicle: vehicle_hud,
                    appearance: Some(&self.player_appearance),
                    assets_fallback: self.assets_fallback,
                    gunship: self.gunship.engaged(),
                },
            );
            // v0.2.14 gunship overlay: only drawn when Play owns the frame
            // (never leaks over lobby, full map, pause, splash, or inventory).
            let owner = ui::presentation::HudOwner::resolve(
                self.pause_open,
                self.menu.is_open(),
                self.inventory.is_open(),
                self.lobby_open,
                self.minimap_full,
            );
            if owner.allows_world_overlays() {
                crate::gunship::draw_hud(
                    &mut renderer.hud,
                    &layout,
                    &self.gunship,
                    proj * cam_view,
                );
            }

            // v0.2.13 W7: debug building-number layer. It rides the same HUD
            // batch and text path as the markers above; the list is built on
            // the first enabled frame, so the off state allocates nothing.
            if self.building_labels_on {
                let labels = self.building_labels.get_or_insert_with(|| {
                    let labels = crate::city_chunks::building_labels::collect_active();
                    crate::city_chunks::building_labels::log_list(&labels);
                    labels
                });
                let camera = crate::city_chunks::building_labels::LabelCamera {
                    eye: cam_pos,
                    forward: cam_fwd,
                    view_proj: proj * cam_view,
                };
                crate::city_chunks::building_labels::draw(
                    &mut renderer.hud,
                    &layout,
                    labels,
                    &camera,
                    true,
                );
            }
        }

        if self.font_diag {
            let cjk = renderer.hud.font_has_cjk();
            let missing = renderer.hud.font_missing_count();
            hud_view::build_font_diag(&mut renderer.hud, &layout, cjk, missing);
        }

        if let Some(ref out_path) = self.screenshot_path {
            self.warmup_frames += 1;
            if self.test_tracer {
                // Hold the trigger so the captured frame always has a round in
                // flight with its trail.
                self.queued_fire_click = true;
            }
            if self.test_shatter && self.warmup_frames == 2 {
                // Fire direct bursts + an HE blast against hero car rear/window/roof, asphalt & road barrier
                self.physics.step();
                let shots = [
                    (
                        Vec3::new(-1.0, 1.4, -12.0),
                        Vec3::new(0.45, -0.10, 0.88),
                        95.0,
                        0.45,
                    ),
                    (
                        Vec3::new(0.8, 1.3, -12.0),
                        Vec3::new(0.08, -0.14, 0.98),
                        80.0,
                        0.45,
                    ),
                    (
                        Vec3::new(3.8, 1.2, -10.5),
                        Vec3::new(-0.85, -0.10, 0.52),
                        110.0,
                        0.50,
                    ),
                    (
                        Vec3::new(0.0, 2.0, -2.0),
                        Vec3::new(0.18, -0.35, 0.92),
                        120.0,
                        0.55,
                    ),
                    (
                        Vec3::new(-4.0, 1.4, -13.0),
                        Vec3::new(-0.98, 0.05, 0.15),
                        110.0,
                        0.55,
                    ),
                ];
                for (orig, dir, dmg, rad) in shots {
                    let d = dir.normalize();
                    if let Some(hit) = engine_physics::cast_ray(&self.physics, orig, d, 25.0, true)
                    {
                        if hit.tag.kind
                            == engine_physics::world::ColliderKind::DestructibleWorldBatch
                        {
                            self.destruction.damage_mesh_batch(
                                &mut self.physics,
                                hit.tag.id,
                                hit.pos,
                                hit.normal,
                                rad,
                                dmg,
                                4.0,
                                d,
                            );
                        }
                    }
                }
                self.destruction.apply_explosion(
                    &mut self.physics,
                    Vec3::new(1.2, 0.55, -8.2),
                    3.6,
                    135.0,
                );
                while self.destruction.mesh_batches.iter().any(|b| b.dirty_mesh) {
                    map_de_snow::sync_dirty_voxel_meshes(renderer, &mut self.destruction);
                }
            }
            if self.test_shatter
                && self.warmup_frames == 2
                && crate::city_chunks::geography_cq::active()
            {
                // Second city: the CBD has no authored target coordinates, so the
                // burst follows whatever facade the capture camera framed.
                cq_capture_burst(
                    &mut self.physics,
                    &mut self.destruction,
                    renderer,
                    cam_pos,
                    cam_fwd,
                );
            }
            if self.test_shatter && self.warmup_frames == 14 {
                // Spawn light pistol/rifle hits for fake-3D parallax bullet holes + active glow-dot sparks
                for &(pos, nrm, mat) in &[
                    (
                        Vec3::new(-0.2, 0.04, -10.4),
                        Vec3::Y,
                        engine_core::MaterialKind::Concrete,
                    ),
                    (
                        Vec3::new(0.15, 0.04, -10.1),
                        Vec3::Y,
                        engine_core::MaterialKind::Concrete,
                    ),
                    (
                        Vec3::new(-0.45, 0.04, -10.7),
                        Vec3::Y,
                        engine_core::MaterialKind::Concrete,
                    ),
                    (
                        Vec3::new(0.60, 0.62, -9.9),
                        Vec3::new(0.0, 0.25, -0.97),
                        engine_core::MaterialKind::Metal,
                    ),
                ] {
                    self.ballistics.spawn_bullet_hole(pos, nrm, mat, 0.14);
                    self.ballistics
                        .spawn_sparks(pos + nrm * 0.04, Vec3::new(2.0, 1.5, 0.55), 10);
                }
            }
            if self.test_bullet_time && self.warmup_frames == 2 {
                if let Some(b0) = self.bots.get_mut(0) {
                    b0.pos = Vec3::new(-1.5, 0.2, -33.5);
                    b0.yaw = 0.25;
                    b0.sync_colliders(&mut self.physics);
                }
                if let Some(b1) = self.bots.get_mut(1) {
                    b1.pos = Vec3::new(2.0, 0.2, -32.0);
                    b1.yaw = -0.3;
                    b1.sync_colliders(&mut self.physics);
                }
            }
            if self.test_bullet_time && self.warmup_frames == 6 {
                self.ballistics.spawn_bullet(
                    Vec3::new(-0.3, 1.48, -40.5),
                    Vec3::new(-0.15, -0.01, 1.0).normalize(),
                    WeaponKind::Ak47,
                    true,
                );
                self.ballistics.spawn_bullet(
                    Vec3::new(0.4, 1.42, -39.5),
                    Vec3::new(0.18, 0.0, 1.0).normalize(),
                    WeaponKind::Ak47,
                    true,
                );
            }
            let needed = if let Some(override_frames) = self.warmup_override {
                override_frames
            } else if self.screenshot_pose.is_some()
                || self.test_shatter
                || self.test_bullet_time
                || self.test_tracer
            {
                18
            } else {
                4
            };
            if self.warmup_frames >= needed {
                renderer.capture_frame_png(
                    &cam,
                    &frame,
                    &self.occluders_scratch,
                    &lights,
                    &world_draws,
                    &vm_draws,
                    std::path::Path::new(out_path),
                );
                // v0.2.7 W1: write the matched owner/albedo/edge passes and the
                // capture manifest for this exact frame. The engine PNG above is
                // the beauty slot; all passes share this pose.
                if let Some(overlay) = self.v027.as_ref()
                    && let Some(capture_dir) = overlay.capture_dir.as_ref()
                {
                    let fov_deg = 2.0 * (1.0 / proj.y_axis.y).atan().to_degrees();
                    let yaw = (-cam_fwd.x).atan2(-cam_fwd.z);
                    let pitch = cam_fwd.y.clamp(-1.0, 1.0).asin();
                    if let Err(err) = crate::v027_overlay::gpu_capture(
                        overlay,
                        &mut self.v027_runtime,
                        cam_pos,
                        yaw,
                        pitch,
                        fov_deg,
                        Some(std::path::Path::new(out_path)),
                        capture_dir,
                    ) {
                        eprintln!("[v027-overlay] {err}");
                    }
                }
                // Draw-call proxy for automated quality captures.
                println!("[font] {}", renderer.hud.font_report());
                println!(
                    "[capture-look] tod={:.2} grade={} saturation={:.2} fog={:?} sun_dir={:?}",
                    renderer.weather.time_of_day,
                    engine_render::grade_preset_label(renderer.weather.time_of_day),
                    engine_render::GRADE_SATURATION,
                    renderer.weather.evaluate_fog(),
                    renderer.weather.evaluate_daylight().0,
                );
                println!(
                    "[capture-stats] quality={} hud_verts={}/{} font_missing={} world_draws={} visible_draws={} shadow_draws={} viewmodel_draws={} ambient={} fleet={}",
                    self.settings.quality.label(),
                    renderer.hud.vertex_count(),
                    renderer.hud.max_verts(),
                    renderer.hud.font_missing_count(),
                    renderer.stats.world_draws,
                    renderer.stats.visible_draws,
                    renderer.stats.shadow_draws,
                    renderer.stats.viewmodel_draws,
                    self.ambient_traffic
                        .as_ref()
                        .map_or(0, |pool| pool.vehicles().len()),
                    self.vehicles.actors.len(),
                );
                // Per-frame cost evidence for the performance pass: LOD-resolved
                // triangles, instanced draw calls and the CPU draw-list build time.
                println!(
                    "[capture-perf] frame_tris={} shadow_tris={} draw_batches={} shadow_batches={} cull_ms={:.3}",
                    renderer.stats.frame_tris,
                    renderer.stats.shadow_tris,
                    renderer.stats.draw_batches,
                    renderer.stats.shadow_batches,
                    renderer.stats.cull_ms,
                );
                println!(
                    "[capture-budget] hero_draws={hero_draws} city_draws={city_draws} fleet_traffic_draws={vehicle_draws} world_draws={} visible_draws={}",
                    renderer.stats.world_draws, renderer.stats.visible_draws
                );
                println!(
                    "[capture-hero] static_boxes={} prop_visuals={} voxel_walls={} fracture_props={} mesh_batches={}",
                    map.static_boxes.len(),
                    map.prop_visuals.len(),
                    self.destruction.voxel_walls.len(),
                    self.destruction.fracture_props.len(),
                    self.destruction.mesh_batches.len(),
                );
                println!(
                    "[capture-cam] cam={:?} player={:?} driven={:?} car={:?}",
                    cam_pos,
                    self.player.controller.pos,
                    self.vehicles.driven,
                    self.vehicles
                        .driven
                        .and_then(|id| self.vehicles.actor(id))
                        .and_then(|actor| actor.body_kinematics(&self.physics))
                        .map(|kin| kin.pos),
                );
                return true;
            }
        }
        self.perf.stage_begin(Stage::RenderSubmit);
        renderer.render_frame(
            &cam,
            &frame,
            &self.occluders_scratch,
            &lights,
            &world_draws,
            &vm_draws,
        );
        self.perf.stage_end();
        self.last_draw_counts = (renderer.stats.world_draws, renderer.stats.visible_draws);
        self.perf
            .set_gauge(Gauge::WorldDraws, renderer.stats.world_draws as u32);
        self.perf
            .set_gauge(Gauge::VisibleDraws, renderer.stats.visible_draws as u32);
        self.perf.set_gauge(
            Gauge::ParticlesAlive,
            renderer.weather.active_particles() as u32,
        );
        // Streaming/upload work is the difference since the previous frame.
        let uploads = renderer.residency.uploads_total;
        let evictions = renderer.residency.evictions_total;
        self.perf.add(
            Counter::ResidencyUploads,
            uploads.saturating_sub(self.last_residency_uploads) as u64,
        );
        self.perf.add(
            Counter::ResidencyEvictions,
            evictions.saturating_sub(self.last_residency_evictions) as u64,
        );
        self.last_residency_uploads = uploads;
        self.last_residency_evictions = evictions;
        false
    }

    // ------------------------------------------------------------------
    // v0.2.4 E: in-game Hammer-style editor
    // ------------------------------------------------------------------
}
