//! Part of `GameApp` (split from `main.rs` so swarm agents can work in parallel).

use super::super::*;

impl GameApp {
    /// Builds the v0.2.3 city expansion, lane graph, ambient traffic pool,
    /// civilian fleet, breakable street furniture, minimap document and
    /// attachment library. Called once per renderer, after the map exists.
    pub(crate) fn init_v023_city(&mut self, renderer: &mut Renderer) {
        let city = crate::city_chunks::build_hk_city_map(renderer);
        // v0.3.1 WS-P1E: the CQ slice's dry afternoon default clears
        // `snow_intensity` inside `build_hk_city_map`, which also wiped the
        // precipitation that `--weather rain` installed earlier. Re-apply the
        // CLI regime here so Monsoon reaches the CQ map with wet ground; the
        // default (no override) path is untouched.
        if crate::city_chunks::geography_cq::active() {
            let wiring = cq_weather_wiring(self.weather_override);
            if let Some(mode) = wiring.mode {
                renderer.weather.set_mode(mode);
            }
            if wiring.steam_vents {
                renderer.set_steam_vents(&cq_steam_vents());
            }
        }
        println!("[city] {}", city.stats.summary());
        // The facade batches register against the physics world below; take them
        // out before the map is stored so `city` stays a plain draw bundle here.
        let demolition_batches = city.demolition_batches.clone();
        // The compiled street document owns the walking surface too: one
        // trimesh beside the terrain collider, so a new asphalt deck never sits
        // on the old height field alone. `None` keeps the legacy surface.
        let road_support = city.road_support.clone();
        self.city_map = Some(city);

        // Expansion collision (G2): the C2 chunks are visual-only, so without
        // these boxes the player and vehicles fall out of the world outside the
        // hero block. Four ground plates (top face at y = 0) plus one envelope
        // box per generated building lot; the hero set stays untouched.
        let colliders = crate::city_chunks::expansion_colliders();
        let mut ground_colliders = 0usize;
        let mut building_colliders = 0usize;
        let mut backstop_colliders = 0usize;
        let mut deck_colliders = 0usize;
        let mut parapet_colliders = 0usize;
        for collider in &colliders {
            let tag = engine_physics::ColliderTag {
                kind: engine_physics::ColliderKind::StaticWorld,
                id: 0,
                material: engine_core::MaterialKind::Concrete,
            };
            if collider.yaw_rad == 0.0 && collider.pitch_rad == 0.0 {
                let _ = self
                    .physics
                    .add_static_box(collider.center, collider.half, tag);
            } else {
                let _ = self.physics.add_static_box_tilted(
                    collider.center,
                    collider.half,
                    collider.yaw_rad,
                    collider.pitch_rad,
                    tag,
                );
            }
            match collider.kind {
                crate::city_chunks::ExpansionColliderKind::Ground => ground_colliders += 1,
                crate::city_chunks::ExpansionColliderKind::Building => building_colliders += 1,
                crate::city_chunks::ExpansionColliderKind::Backstop => backstop_colliders += 1,
                crate::city_chunks::ExpansionColliderKind::Deck => deck_colliders += 1,
                crate::city_chunks::ExpansionColliderKind::Parapet => parapet_colliders += 1,
            }
        }
        println!(
            "[city] expansion colliders ground={ground_colliders} backstop={backstop_colliders} \
             buildings={building_colliders} decks={deck_colliders} parapets={parapet_colliders} \
             total={}",
            colliders.len()
        );

        // The Chongqing slice walks on a continuous height field instead of the
        // per-chunk plates, so its walking surface is one terrain trimesh (the
        // box list above only carries the building envelopes).
        if crate::city_chunks::geography_cq::active() {
            let (vertices, triangles) = crate::city_chunks::geography_cq::terrain_trimesh();
            let collider = self.physics.add_static_trimesh(
                vertices,
                triangles,
                engine_physics::ColliderTag {
                    kind: engine_physics::ColliderKind::StaticWorld,
                    id: 0,
                    material: engine_core::MaterialKind::Concrete,
                },
            );
            println!(
                "[city] cq terrain trimesh collider installed={}",
                collider.is_some()
            );
            // The 洪崖洞 walk/stair boxes used to be installed here through a
            // second, private list.  They are published by
            // `expansion_colliders()` now (kind `Deck`), so the loop above is
            // their only install path and the decks/parapets counters below
            // account for them.

            // v0.2.12: the compiled document's asphalt, gutters, pavements and
            // junction caps are the surface the player and tyres stand on. It is
            // installed only when that bundle owns the roads, so a legacy street
            // mesh never gets a second collider from the new document.
            if let Some(support) = &road_support {
                let vertices = support
                    .vertices
                    .iter()
                    .map(|point| Vec3::from_array(*point))
                    .collect::<Vec<_>>();
                let installed = self
                    .physics
                    .add_static_trimesh(
                        vertices,
                        support.triangles.clone(),
                        engine_physics::ColliderTag {
                            kind: engine_physics::ColliderKind::StaticWorld,
                            id: 0,
                            material: engine_core::MaterialKind::Concrete,
                        },
                    )
                    .is_some();
                println!(
                    "[city] cq road support trimesh installed={} tris={}",
                    installed,
                    support.triangles_len()
                );
            }

            // v0.2.9: the 141 extension cells need their own ground under the
            // player; the slice trimesh above only covers the old 768 x 896 m
            // window.
            let (ground_verts, ground_tris) = crate::city_chunks::walled_city::ground_trimesh();
            if !ground_tris.is_empty() {
                let ground = self.physics.add_static_trimesh(
                    ground_verts,
                    ground_tris,
                    engine_physics::ColliderTag {
                        kind: engine_physics::ColliderKind::StaticWorld,
                        id: 0,
                        material: engine_core::MaterialKind::Concrete,
                    },
                );
                println!(
                    "[cq-wall] extension ground trimesh installed={}",
                    ground.is_some()
                );
            }

            // v0.2.9: the walled city's 6.5 km circuit is solid. Each 8 m chord
            // is an oriented box, so a diagonal wall stops the player without an
            // axis-aligned box cutting the street behind it. The gate openings
            // were already cut out of the collider list, so an open gate is a
            // passage; a closed gate's timber door collides through its
            // destructible batch and stops being solid once it is breached.
            let walls = crate::city_chunks::walled_city::wall_colliders();
            for wall in walls {
                let _ = self.physics.add_static_box_oriented(
                    wall.center,
                    wall.half,
                    wall.yaw,
                    engine_physics::ColliderTag {
                        kind: engine_physics::ColliderKind::StaticWorld,
                        id: 0,
                        material: engine_core::MaterialKind::Stone,
                    },
                );
            }
            println!(
                "[cq-wall] colliders oriented={} (wall chords + gate towers; gate doors collide through their breachable batch)",
                walls.len()
            );
        }

        // CQ facades and textured landmark models join destruction by material
        // family; their batch colliders are the only building/prop collision
        // surfaces so shots cannot be swallowed by overlapping proxy boxes.
        if !demolition_batches.is_empty() {
            let mut by_material: std::collections::BTreeMap<&'static str, usize> =
                std::collections::BTreeMap::new();
            let mut shells = 0usize;
            for spec in &demolition_batches {
                let id = self.destruction.mesh_batches.len() as u32;
                let mut batch = engine_physics::DestructibleBatch::new_with_profile(
                    &mut self.physics,
                    id,
                    spec.profile,
                    spec.material_id,
                    spec.mesh_id,
                    spec.tint,
                    0.0,
                    spec.verts.clone(),
                    spec.indices.clone(),
                );
                // Chunk batches are already submitted by their LOD ladder.
                batch.drawn_by_map = spec.drawn_by_map;
                if spec.drawn_by_map {
                    shells += 1;
                }
                self.destruction.mesh_batches.push(batch);
                *by_material.entry(spec.label).or_insert(0) += 1;
            }
            println!(
                "[cq-destruction] live CQ batches={} building_shells={} landmark_models={} by material: {}",
                demolition_batches.len(),
                shells,
                demolition_batches.len() - shells,
                by_material
                    .iter()
                    .map(|(label, count)| format!("{label}={count}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            );
        }

        let meta = crate::city_chunks::active_metamap();
        // chongqing_cbd is entity-free: no lane graph, no ambient traffic pool,
        // no parked fleet and no breakable street furniture is built for it.
        if !crate::city_chunks::geography_cq::active() {
            self.lane_index = Some(LaneSpatialIndex::build(meta));
            self.lane_network = Some(LaneNetwork::from_metamap(meta));
            let quality = match self.quality_preset {
                QualityPreset::Performance => TrafficQuality::Performance,
                QualityPreset::Standard => TrafficQuality::Standard,
                QualityPreset::Ultra => TrafficQuality::Ultra,
            };
            self.ambient_traffic = Some(AmbientTrafficPool::new(quality, 0x5EED_2023));
            println!(
                "[traffic] lanes={} junctions={} pool={} quality={}",
                meta.lanes.len(),
                meta.intersections.len(),
                quality.pool_size(),
                quality.label()
            );
        } else {
            println!("[city] chongqing_cbd entity-free: no traffic, fleet, bots or NPCs");
        }

        // Minimap document: W1's compiled district rows and ledger ids, filtered
        // by the manifest owner selector. No marker position is read from a raw
        // anchor array, and no district polygon is recomputed from a constant.
        match crate::w4_manifest::preflight_map_inputs() {
            Ok(inputs) => println!(
                "[w4] packaged inputs fixture={} digest={} chunks={} parcels={} entrances={} matches={}/{}/{}",
                inputs.fixture.display(),
                inputs.digest,
                inputs.chunks,
                inputs.parcels,
                inputs.entrances,
                inputs.chunks_match,
                inputs.parcels_match,
                inputs.entrances_match
            ),
            Err(err) => {
                println!("[w4] FATAL packaged map inputs: {err}");
                std::process::exit(1);
            }
        }
        let (minimap_data, minimap_index) = crate::minimap_data::build_compiled_minimap(
            &self.district_selector,
            meta,
            &crate::city_chunks::building_lot_aabbs(),
        )
        .unwrap_or_else(|err| {
            println!("[w4] FATAL compiled minimap ids: {err}");
            std::process::exit(1);
        });
        self.minimap_data = minimap_data;
        // The `Fixed` full map draws a coarse document so the 136 px panel stays
        // inside the renderer's vertex budget instead of clipping.
        self.minimap_overview = crate::minimap_data::build_minimap_overview(&self.minimap_data);
        self.minimap_renderer =
            engine_render::MinimapRenderer::new(engine_render::MinimapStyle::default());
        println!(
            "[w4] compiled ids minimap chunks={} lanes={} markers={} districts={} off={:?}",
            minimap_index.chunk_ids.len(),
            minimap_index.lane_ids.len(),
            minimap_index.marker_ids.len(),
            crate::w4_manifest::DISTRICTS
                .iter()
                .filter(|district| self.district_selector.permits(district))
                .count(),
            minimap_index.rejected_districts
        );
        println!(
            "[minimap] roads={} buildings={} districts={} markers={} overview_roads={}",
            self.minimap_data.roads.len(),
            self.minimap_data.buildings.len(),
            self.minimap_data.districts.len(),
            self.minimap_data.markers.len(),
            self.minimap_overview.roads.len()
        );

        // Civilian GLBs (the police fleet keeps its own v0.2.2 upload path).
        //
        // The sets are uploaded on every map: `--drive` spawns a real hull in
        // Chongqing too, and a hull without a render set draws nothing.  Only the
        // ambient fleet and the breakable street furniture stay HK-only.
        for kind in VehicleKind::CIVILIAN {
            let dir = crate::runtime_paths::asset_path(format!("assets/vehicles/{}", kind.asset()));
            let path = dir.join(format!("{}.glb", kind.asset()));
            if let Some(graph) = crate::vehicle_glb::VehicleGraph::parse(&path) {
                let set = crate::vehicle_glb::VehicleRenderSet::upload(renderer, graph, &dir);
                self.vehicle_sets.insert(kind, set);
            } else {
                println!("[vehicle] WARN missing {}", path.display());
            }
        }
        if !crate::city_chunks::geography_cq::active() {
            self.spawn_civilian_fleet();

            // Breakable street furniture along the hero-block carriageways so the
            // driven car has something to plow through.
            let focus = self.player.controller.pos;
            self.build_street_props(focus);
        }

        // 8 headwear / back-gear GLBs share one palette material.
        let dir = crate::character_custom::attachments::attachment_root();
        self.attachments = AttachmentLibrary::load(renderer, &dir);
        println!(
            "[appearance] attachments={} cache_cap={}",
            self.attachments.is_some(),
            self.appearance_cache.capacity()
        );
        self.apply_player_appearance(renderer);

        // W4/W1 hook: the ledger's city ids must still resolve in the imported
        // chain before any district geometry is replaced. The check reports
        // instead of guessing: an unresolved id is printed, never patched over.
        let hook = w4_ledger::compiled_hook();
        println!(
            "[w4] compiled ids stages_ok={} patrol={}/{} mission={} editor={} catalogue_only={} layout={} unresolved={}",
            hook.stages_ok,
            hook.patrol_resolved,
            w4_ledger::PATROL_WAYPOINTS.len(),
            hook.mission_resolved,
            hook.editor_resolved,
            hook.catalogue_only,
            hook.layout_revision,
            hook.unresolved.len()
        );
        if !hook.ok() {
            println!("[w4] compiled-id hook FAILED: {:?}", hook.unresolved);
        }
    }

    /// Spawns the parked civilian fleet through the one vehicle registry.
    ///
    /// Every authored parking slot is registered (87 today); only the nearby,
    /// highest-priority slots inside `PARKED_ACTIVE_BUDGET` get a rapier body,
    /// so the street supercars are enterable without building 87 hulls.
    /// Anchors inside a building footprint are registered as blocked.
    pub(crate) fn spawn_civilian_fleet(&mut self) {
        let meta = crate::city_chunks::active_metamap();
        let focus = crate::map_hk_cyberpunk::gta_spawn_point()
            .unwrap_or_else(|| self.player.controller.pos);
        self.vehicle_registry.clear();
        let registered = self.vehicle_registry.register_parked(&meta.parked_vehicles);
        let lots = crate::city_chunks::building_lot_aabbs();
        let mut blocked = 0usize;
        let mut blocked_slots = Vec::new();
        let mut grounds = Vec::with_capacity(registered);
        for index in 0..registered {
            let Some(slot) = self.vehicle_registry.slot(index as u32) else {
                continue;
            };
            let pos = slot.spec.pos;
            grounds.push(fleet_ground_y_in(&self.physics, pos.x, pos.z));
            if lots
                .iter()
                .any(|lot| lot.contains_point(Vec3::new(pos.x, 0.6, pos.z)))
                && self.vehicle_registry.block_slot(index as u32)
            {
                blocked += 1;
                blocked_slots.push(index as u32);
            }
        }
        let spawned = self.vehicle_registry.activate_nearby(
            &mut self.physics,
            &mut self.vehicles,
            focus,
            crate::vehicles::PARKED_ACTIVE_BUDGET,
            &grounds,
        );
        // V: remember the support each slot booted with, so a later streaming
        // pass needs no re-raycast.
        self.vehicle_registry.set_grounds(&grounds);
        println!(
            "[vehicle] parked registered={registered} active={spawned} budget={} blocked_anchors={blocked} blocked_slots={blocked_slots:?}",
            crate::vehicles::PARKED_ACTIVE_BUDGET
        );
    }

    /// Places breakable bollards / bins / carts along the closest hero lanes.
    pub(crate) fn build_street_props(&mut self, focus: Vec3) {
        use crate::vehicles::{BreakableStreetProp, StreetPropKind};
        const KINDS: [StreetPropKind; 8] = [
            StreetPropKind::Bollard,
            StreetPropKind::TrashBin,
            StreetPropKind::FoodCart,
            StreetPropKind::Streetlamp,
            StreetPropKind::CardboardStack,
            StreetPropKind::UmbrellaTable,
            StreetPropKind::FenceRailing,
            StreetPropKind::TrafficLightPole,
        ];
        let meta = crate::city_chunks::active_metamap();
        let mut id = 0u32;
        for lane in &meta.lanes {
            if lane.lane_kind == crate::metamap::schema::LaneKindTag::Junction {
                continue;
            }
            let Some((start, end)) = meta.lane_ends(lane.id) else {
                continue;
            };
            let mid = (start + end) * 0.5;
            if mid.distance(focus) > 90.0 {
                continue;
            }
            let dir = (end - start).normalize_or_zero();
            let side = dir.cross(Vec3::Y).normalize_or_zero();
            if side.length_squared() < 0.5 {
                continue;
            }
            let pos = mid + side * (lane.width_m * 0.5 + 0.9) + Vec3::Y * 0.45;
            let kind = KINDS[id as usize % KINDS.len()];
            self.street_props.push(BreakableStreetProp::new(
                id,
                kind,
                pos,
                Vec3::new(0.32, 0.45, 0.32),
            ));
            id += 1;
            if id >= 64 {
                break;
            }
        }
        println!(
            "[vehicle] breakable street props={}",
            self.street_props.len()
        );
    }

    /// Lane blockages refreshed every fixed tick from parked / stopped / wrecked
    /// vehicles, so A* traffic routes around them.
    pub(crate) fn lane_obstacles(&self) -> Vec<LaneObstacle> {
        let mut out = Vec::new();
        for actor in &self.vehicles.actors {
            let Some(kin) = actor.body_kinematics(&self.physics) else {
                continue;
            };
            if actor.destroyed {
                out.push(LaneObstacle::wreck(kin.pos));
            } else if kin.linvel.length() < 0.6 {
                out.push(LaneObstacle::parked(kin.pos));
            } else if kin.linvel.length() < 3.0 {
                out.push(LaneObstacle::stopped(kin.pos));
            }
        }
        out
    }

    /// Applies the local appearance to the player rig through the capped cache.
    ///
    /// Palette-UV rigs get the baked outfit material; authored GLB rigs keep
    /// their scanned PBR set (see [`crate::character_rig::RiggedCharacter::uses_palette_uvs`]).
    pub(crate) fn apply_player_appearance(&mut self, renderer: &mut Renderer) {
        let appearance = self.player_appearance.sanitized();
        if let Some(rig) = self.character_rig.as_mut()
            && rig.uses_palette_uvs
        {
            let mut uploader =
                crate::character_custom::palette_baker::RendererTextureUploader::new(renderer);
            rig.material_id = self
                .appearance_cache
                .material_for(&appearance, &mut uploader);
        }
        // Publish the sanitised 10-byte appearance so peers render the same
        // outfit (the worker sanitises it again and keeps old peers working).
        if let Some(net) = self.net.as_mut()
            && net.connected
        {
            net.send_appearance(engine_core::CharacterAppearanceNet::from_bytes(
                appearance.to_net(),
            ));
        }
    }

    /// `C` in the menu / lobby: next jacket + trouser colourway as one outfit.
    pub(crate) fn cycle_player_outfit(&mut self) {
        let top = crate::character_custom::TOP_PALETTE_COUNT.max(1);
        let bottom = crate::character_custom::BOTTOM_PALETTE_COUNT.max(1);
        self.player_appearance.top_palette_idx = (self.player_appearance.top_palette_idx + 1) % top;
        self.player_appearance.bottom_palette_idx =
            (self.player_appearance.bottom_palette_idx + 1) % bottom;
        self.commit_player_appearance("outfit");
    }

    /// `H` in the menu / lobby: next headwear attachment.
    pub(crate) fn cycle_player_headwear(&mut self) {
        let count = crate::character_custom::attachments::HEADWEAR_COUNT.max(1);
        self.player_appearance.headwear_id = (self.player_appearance.headwear_id + 1) % count;
        self.commit_player_appearance("headwear");
    }

    /// `B` in the menu / lobby: next back-gear attachment.
    pub(crate) fn cycle_player_back_gear(&mut self) {
        let count = crate::character_custom::attachments::BACK_GEAR_COUNT.max(1);
        self.player_appearance.back_gear_id = (self.player_appearance.back_gear_id + 1) % count;
        self.commit_player_appearance("back gear");
    }

    /// Applies the edited outfit to the rig, publishes it to peers and writes it
    /// back into the player profile so a restart keeps it.
    pub(crate) fn commit_player_appearance(&mut self, reason: &str) {
        self.player_appearance = self.player_appearance.sanitized();
        if let Some(mut renderer) = self.renderer.take() {
            self.apply_player_appearance(&mut renderer);
            self.renderer = Some(renderer);
        }
        let mut profile = self.gta_stash.load_profile();
        profile.appearance = Some(self.player_appearance);
        if let Err(err) = self.gta_stash.save_profile(&profile) {
            eprintln!("[appearance] profile save failed: {err}");
        }
        println!(
            "[appearance] {reason} -> outfit={}/{} headwear={} back_gear={}",
            self.player_appearance.top_palette_idx,
            self.player_appearance.bottom_palette_idx,
            self.player_appearance.headwear().label(),
            self.player_appearance.back_gear().label(),
        );
    }
}

/// Weather actions the CQ map build must perform after `build_hk_city_map`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CqWeatherWiring {
    /// Regime to re-apply after the build (`None` keeps the dry sunset default).
    pub mode: Option<WeatherMode>,
    /// Whether the CQ plaza steam vents should be uploaded for this regime.
    pub steam_vents: bool,
}

/// Chongqing weather wiring. The shipped default (no `--weather` override) stays
/// Clear/sunset; `--weather rain` re-applies Monsoon after the build and adds
/// the fixed plaza steam vents.
pub(crate) fn cq_weather_wiring(override_mode: Option<WeatherMode>) -> CqWeatherWiring {
    CqWeatherWiring {
        mode: override_mode,
        steam_vents: override_mode == Some(WeatherMode::Monsoon),
    }
}

/// Fixed steam-vent anchors on the Jiefangbei plaza, grounded on the deck.
///
/// Hong Kong uploads its own vents in `build_hk_cyberpunk_map`; the CQ slice
/// never did, so rain had no rising steam there. Anchors sit around the
/// monument and the spawn view line (z south of the monument is +z).
pub(crate) fn cq_steam_vents() -> Vec<Vec3> {
    let deck = crate::city_chunks::geography_cq::PLAZA_DECK_Y;
    [
        (346.0f32, 707.5f32),
        (360.0, 708.5),
        (341.5, 699.0),
        (364.5, 697.5),
        (352.8, 716.5),
        (337.0, 711.0),
        (369.0, 710.0),
        (347.5, 690.5),
    ]
    .into_iter()
    .map(|(x, z)| {
        let y = crate::city_chunks::geography_cq::chunk_ground_y(x, z).unwrap_or(deck);
        Vec3::new(x, y + 0.04, z)
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_render::weather::{
        default_precipitation, default_wind, precipitation_for, wetness_for,
    };

    #[test]
    fn cq_default_wiring_keeps_the_dry_sunset_look() {
        let wiring = cq_weather_wiring(None);
        assert_eq!(wiring.mode, None, "default map must not switch weather");
        assert!(!wiring.steam_vents, "default sunset keeps no rain vents");
    }

    #[test]
    fn cq_rain_override_reaches_the_map_with_wet_ground() {
        let wiring = cq_weather_wiring(Some(WeatherMode::Monsoon));
        assert_eq!(wiring.mode, Some(WeatherMode::Monsoon));
        assert!(wiring.steam_vents);
        let mode = wiring.mode.expect("rain override re-applies the regime");
        let intensity = default_precipitation(mode);
        assert!(mode.is_rain());
        assert!(
            precipitation_for(mode, intensity) > 0.5,
            "rain particles must stay enabled after the CQ build"
        );
        assert!(
            wetness_for(mode, intensity) > 0.8,
            "CQ ground must receive full wetness/puddles"
        );
        assert!(
            default_wind(mode).x > 3.0,
            "rain streaks need a lateral slant"
        );
    }

    #[test]
    fn cq_steam_vents_sit_on_the_plaza_deck() {
        let vents = cq_steam_vents();
        assert_eq!(vents.len(), 8);
        for v in &vents {
            let ground = crate::city_chunks::geography_cq::chunk_ground_y(v.x, v.z)
                .unwrap_or(crate::city_chunks::geography_cq::PLAZA_DECK_Y);
            assert!(
                (v.y - (ground + 0.04)).abs() < 1e-4,
                "vent {v:?} must sit just above the deck ({ground})"
            );
        }
    }
}
