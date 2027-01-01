//! Pure helpers used across `app/*` modules.

use super::super::*;

/// Map id requested on the command line / environment.
///
/// The v0.2.2 branch ships the HK cyberpunk map only; any other id is reported
/// and the HK map is loaded instead of falling back to a deleted asset.
pub(crate) fn requested_map() -> Option<String> {
    let mut map = std::env::var("CS3_MAP").ok();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--map" {
            map = args.next();
        } else if !arg.starts_with('-') && (arg.ends_with(".glb") || arg.ends_with(".gltf")) {
            map = Some(arg);
        }
    }
    map
}

pub(crate) fn load_initial_map(
    renderer: &mut Renderer,
    physics: &mut HybridPhysicsWorld,
    destruction: &mut DestructionSystem,
    match_state: &mut MatchState,
) -> DeSnowMap {
    if crate::city_chunks::geography_cq::active() {
        // Second city: the authored HK level is not loaded at all. Ground and
        // buildings come from `city_chunks::expansion_colliders`; the map struct
        // only carries the shared assets and the slice spawn.
        let spawn = crate::city_chunks::geography_cq::spawn_pose();
        let assets = crate::map_de_snow::load_map_assets_pub(renderer);
        return DeSnowMap {
            assets,
            static_boxes: Vec::new(),
            static_aabbs: Vec::new(),
            roof_aabbs: Vec::new(),
            indoor_zones: Vec::new(),
            prop_visuals: Vec::new(),
            map_lamps: Vec::new(),
            bomb_sites: [spawn, spawn + Vec3::new(60.0, 0.0, 0.0)],
            spawn_ct: spawn,
            // `spawn_t` is what the load path turns into the opening yaw
            // (`atan2` of the CT->T direction). Pointing it at the monument makes
            // the first frame face 解放碑; leaving it equal to `spawn_ct` yields
            // `atan2(-0.0, -0.0)` = -PI, i.e. the old spawn faced away.
            spawn_t: Vec3::new(
                spawn.x,
                spawn.y,
                crate::city_chunks::geography_cq::MONUMENT_Z,
            ),
            bot_waypoints: crate::city_chunks::geography_cq::waypoints(),
        };
    }
    if let Some(requested) = requested_map() {
        let id = requested.trim().to_ascii_lowercase();
        if !matches!(id.as_str(), "hk_cyberpunk" | "hk") {
            eprintln!(
                "[map] unknown map '{requested}': this build ships only the HK cyberpunk map - loading hk_cyberpunk"
            );
        }
    }
    match_state.map_name = "HK CYBERPUNK".to_string();
    match_state.auto_daylight = false;
    map_hk_cyberpunk::build_hk_cyberpunk_map(renderer, physics, destruction)
}

/// Capture harness for the CBD: fires an AK burst into the facade the capture
/// camera framed and reports what the destruction system did with it.
///
/// No parcel or building id is named here. The probe ray resolves whatever live
/// facade batch is in front of the camera, then the burst concentrates on one
/// 18 cm accumulation spot (the engine stacks nothing wider) so a concrete or
/// stone family actually opens, plus a ring of short bursts to leave spall
/// craters around the hole.
pub(crate) fn cq_capture_burst(
    physics: &mut HybridPhysicsWorld,
    destruction: &mut DestructionSystem,
    renderer: &mut Renderer,
    cam_pos: Vec3,
    cam_fwd: Vec3,
) {
    let dir = cam_fwd.normalize_or_zero();
    let spec = crate::weapons::WeaponKind::Ak47.spec();
    let Some(hit) = engine_physics::cast_ray(physics, cam_pos, dir, 260.0, true) else {
        println!("[cq-capture] capture ray found no world geometry");
        return;
    };
    if hit.tag.kind != engine_physics::world::ColliderKind::DestructibleWorldBatch {
        println!(
            "[cq-capture] capture ray hit {:?} at {:?}, not a facade batch",
            hit.tag.kind, hit.pos
        );
        return;
    }
    let right = {
        let r = dir.cross(Vec3::Y).normalize_or_zero();
        if r.length_squared() < 0.5 { Vec3::X } else { r }
    };
    let up = right.cross(dir).normalize_or_zero();
    let mut spots: Vec<(Vec3, usize)> = vec![(hit.pos, 18)];
    for (dx, dy) in [(0.9f32, 0.0f32), (-0.9, 0.25), (0.0, 0.9), (0.0, -0.9)] {
        spots.push((hit.pos + right * dx + up * dy, 2));
    }
    let before_tris = destruction
        .mesh_batches
        .get(hit.tag.id as usize)
        .map_or(0, |b| b.indices.len() / 3);
    let mut rounds = 0usize;
    let mut breached = 0usize;
    let mut smashed = 0usize;
    for (at, count) in spots {
        for _ in 0..count {
            let Some(res) = destruction.damage_mesh_batch(
                physics,
                hit.tag.id,
                at,
                hit.normal,
                spec.carve_radius,
                spec.struct_damage,
                spec.penetration_power,
                dir,
            ) else {
                break;
            };
            rounds += 1;
            breached += usize::from(res.breached);
            smashed += usize::from(res.smashed);
        }
    }
    while destruction.mesh_batches.iter().any(|b| b.dirty_mesh) {
        map_de_snow::sync_dirty_voxel_meshes(renderer, destruction);
    }
    println!(
        "[cq-capture] burst batch={} pos={:?} rounds={rounds} breached={breached} smashed={smashed} debris={}",
        hit.tag.id,
        hit.pos,
        destruction.debris.len()
    );
    if let Some(batch) = destruction.mesh_batches.get(hit.tag.id as usize) {
        let far = batch
            .verts
            .iter()
            .map(|v| Vec3::from(v.pos).distance(hit.pos))
            .fold(0.0f32, f32::max);
        println!(
            "[cq-capture] batch={} material={:?} style={:?} tris={before_tris}->{} hole={} bbox={:?}..{:?} drawn_by_map={} far_vert={far:.2}",
            batch.id,
            batch.material,
            batch.profile.props.style,
            batch.indices.len() / 3,
            batch.has_hole,
            batch.bmin,
            batch.bmax,
            batch.drawn_by_map
        );
    }
}

/// Slot of a police vehicle kind in [`GameApp::police_vehicle_assets`]
/// (`0` = patrol car, `1` = Bearcat).
pub(crate) fn police_kind_index(kind: crate::police_response::PoliceVehicleKind) -> usize {
    match kind {
        crate::police_response::PoliceVehicleKind::PatrolCar => 0,
        crate::police_response::PoliceVehicleKind::Caiman => 1,
        crate::police_response::PoliceVehicleKind::Bearcat => 2,
    }
}

/// Floor height under a fleet spawn, borrowing only the physics world so the
/// registry can own the activation loop. Expansion plates report `0.0`; inside
/// the hero block the authored street slab is `3.6 cm` above the datum.
pub(crate) fn fleet_ground_y_in(
    physics: &engine_physics::HybridPhysicsWorld,
    x: f32,
    z: f32,
) -> f32 {
    if let Some(hit) =
        engine_physics::cast_ray_world(physics, Vec3::new(x, 12.0, z), Vec3::NEG_Y, 24.0)
    {
        return hit.pos.y;
    }
    let (lo, hi) = crate::city_chunks::active_bounds_xz();
    let (lo, hi) = (Vec3::new(lo.x, -8.0, lo.y), Vec3::new(hi.x, 320.0, hi.y));
    if x >= lo.x && x <= hi.x && z >= lo.z && z <= hi.z {
        0.036
    } else {
        0.0
    }
}

/// Deterministic appearance for AI characters. Base rigs stay on the 1.80 m
/// bodies and `build_preset` stays 0 so the 17-bone sockets and capsule heights
/// never drift.
pub(crate) fn appearance_for_seed(seed: u32) -> CharacterAppearance {
    CharacterAppearance {
        base_rig_id: (seed % 7) as u8,
        skin_tone_idx: (seed % 8) as u8,
        hair_color_idx: ((seed >> 3) % 6) as u8,
        top_palette_idx: ((seed >> 5) % 17) as u8,
        bottom_palette_idx: ((seed >> 9) % 13) as u8,
        accent_idx: ((seed >> 12) % 9) as u8,
        headwear_id: ((seed >> 15) % 6) as u8,
        back_gear_id: ((seed >> 18) % 4) as u8,
        build_preset: 0,
    }
    .sanitized()
}

/// NetVehicleState snapshot of the locally driven car (`None` on foot).
pub(crate) fn net_vehicle_state(
    manager: &VehicleManager,
    physics: &HybridPhysicsWorld,
) -> Option<engine_core::NetVehicleState> {
    let id = manager.driven?;
    let actor = manager.actor(id)?;
    let kin = actor.body_kinematics(physics)?;
    let mut flags = engine_core::vehicle_flags::OCCUPIED;
    if actor.lights_on {
        flags |= engine_core::vehicle_flags::ENGINE_ON;
    }
    if actor.siren_on {
        flags |= engine_core::vehicle_flags::SIREN_ON;
    }
    if actor.destroyed {
        flags |= engine_core::vehicle_flags::WRECKED;
    }
    Some(engine_core::NetVehicleState {
        id,
        kind: actor.kind.asset().to_string(),
        position: kin.pos.to_array(),
        yaw: kin.rot.to_euler(glam::EulerRot::YXZ).0,
        velocity: kin.linvel.to_array(),
        hp: actor.hp,
        flags,
    })
}

/// Ambient lane archetype to the uploaded civilian render set.
pub(crate) fn ambient_vehicle_kind(archetype: AmbientArchetype) -> VehicleKind {
    match archetype {
        AmbientArchetype::Taxi => VehicleKind::HkTaxi,
        AmbientArchetype::MinibusRed => VehicleKind::MinibusRed,
        AmbientArchetype::CyberCoupe => VehicleKind::CyberCoupe,
        AmbientArchetype::DeliveryVan => VehicleKind::DeliveryVan,
    }
}

/// WASD / Space mapped onto the raycast vehicle solver.
pub(crate) fn vehicle_input_from_input(input: &InputState, driving: bool) -> VehicleInput {
    if !driving {
        return VehicleInput::NEUTRAL;
    }
    let mut throttle = 0.0;
    let mut steer = 0.0;
    let mut brake = false;
    if input.cursor_locked {
        if input.is_key_down(KeyCode::KeyW) {
            throttle += 1.0;
        }
        if input.is_key_down(KeyCode::KeyS) {
            throttle -= 1.0;
            brake = true;
        }
        if input.is_key_down(KeyCode::KeyA) {
            steer += 1.0;
        }
        if input.is_key_down(KeyCode::KeyD) {
            steer -= 1.0;
        }
    }
    VehicleInput {
        throttle,
        steer,
        brake,
        handbrake: input.cursor_locked && input.is_key_down(KeyCode::Space),
    }
    .sanitized()
}

pub(crate) fn weapon_mesh_and_mat(
    assets: &crate::map_de_snow::MapAssets,
    kind: WeaponKind,
) -> (usize, usize) {
    match kind {
        WeaponKind::Ak47 => (assets.ak47_mesh, assets.mat_ak47),
        WeaponKind::M4A4 => (assets.m4a1_mesh, assets.mat_m4a1),
        WeaponKind::Awp => (assets.sniper_mesh, assets.mat_sniper),
        WeaponKind::Mp9 => (assets.smg_mesh, assets.mat_smg),
        WeaponKind::Shotgun => (assets.shotgun_mesh, assets.mat_shotgun),
        WeaponKind::Deagle => (assets.pistol_mesh, assets.mat_pistol),
        WeaponKind::Knife => (assets.knife_mesh, assets.mat_gun_dark),
        WeaponKind::RocketLauncher => (assets.sniper_mesh, assets.mat_gun_dark),
        WeaponKind::HeGrenade => (assets.frag_mesh, assets.mat_frag),
        WeaponKind::SmokeGrenade => (assets.smoke_mesh, assets.mat_smoke),
        WeaponKind::Flashbang => (assets.flash_mesh, assets.mat_flash),
    }
}

/// Resolves a street-event anchor id to its catalogue area. The rule state uses
/// a monotonic spawn counter, so the two catalogue volumes are reused modulo
/// their count after the first two events.
/// Phase 3b runtime prop: catalogue spec plus the runtime id GtaState assigned.
#[derive(Clone, Debug)]
pub(crate) struct GtaPropSite {
    pub(crate) id: u32,
    pub(crate) kind: RobberyPropKind,
    pub(crate) anchor_id: String,
    pub(crate) label: String,
    pub(crate) pos: Vec3,
    pub(crate) mount_height: f32,
    pub(crate) cash: i32,
}

/// One bodied Phase 4a bot and the rules cohort it belongs to.
pub(crate) struct GtaGangBot {
    pub(crate) cohort_id: u32,
    pub(crate) bot_index: usize,
    pub(crate) faction: crate::modes::GangFaction,
    pub(crate) lieutenant: bool,
    pub(crate) reported: bool,
}

/// One live Silver Fox boss slot. The health bar reads the bot, and the
/// one-shot payout/loot drop fires when this slot dies.
pub(crate) struct GtaBoss {
    pub(crate) bot_index: usize,
    pub(crate) cohort_id: u32,
    pub(crate) defeated: bool,
}

impl GtaBoss {
    pub(crate) const CASH: i32 = 8_500;
    pub(crate) const STASH: i32 = 4_000;
    pub(crate) const REPUTATION: i32 = 150;
}

/// One live catalogue patrol and the spec it spawned from, so a retired patrol
/// can be re-queued without rebuilding the catalogue.
#[derive(Clone, Debug)]
pub(crate) struct GtaActivePatrol {
    pub(crate) cohort_id: u32,
    pub(crate) spec: CohortSpec,
}

/// What [`plan_gta_patrols`] decides for one tick.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct GtaPatrolPlan {
    /// Cohorts the host retires to free room under the nearby body cap.
    pub(crate) dismiss: Vec<u32>,
    /// Indices into the pending queue, in activation order.
    pub(crate) spawn: Vec<usize>,
}

/// Deterministic patrol activation.
///
/// Rules, in order:
/// 1. The active contract's linked patrol always activates, even when the player
///    is farther than [`GTA_PATROL_SPAWN_RADIUS`]; an empty venue could never pay
///    the wipe. Contract guards are also never dismissed.
/// 2. Other patrols activate once the player is within the activation radius and
///    the nearby body budget allows them.
/// 3. When the budget is full, a queued patrol whose venue is at least 1 m
///    nearer than the farthest active patrol retires that patrol and takes its
///    place. Because a replacement must be nearer than its victim, the queue
///    cannot ping-pong on the same tick and a nearby venue cannot be starved.
pub(crate) fn plan_gta_patrols(
    pending: &[CohortSpec],
    active: &[(u32, CohortSpec, usize, Vec3)],
    player_pos: Vec3,
    contract: Option<MissionId>,
) -> GtaPatrolPlan {
    let mut plan = GtaPatrolPlan::default();
    let mut nearby_bots: usize = active
        .iter()
        .filter(|(_, _, bots, pos)| {
            *bots > 0 && pos.distance(player_pos) <= GTA_PATROL_NEARBY_RADIUS
        })
        .map(|(_, _, bots, _)| *bots)
        .sum();
    for (index, spec) in pending.iter().enumerate() {
        let base = Vec3::from(spec.pos) + Vec3::new(0.0, 0.0, 1.8);
        let distance = base.distance(player_pos);
        let required = contract.is_some() && spec.mission == contract;
        if !required && distance > GTA_PATROL_SPAWN_RADIUS {
            continue;
        }
        let size = spec.size.max(1) as usize;
        if nearby_bots + size <= GTA_PATROL_NEARBY_BOT_CAP {
            plan.spawn.push(index);
            if distance <= GTA_PATROL_NEARBY_RADIUS {
                nearby_bots += size;
            }
            continue;
        }
        let mut victim: Option<(usize, f32)> = None;
        for (slot, (cohort_id, active_spec, bots, pos)) in active.iter().enumerate() {
            if plan.dismiss.contains(cohort_id) || *bots == 0 {
                continue;
            }
            if contract.is_some() && active_spec.mission == contract {
                continue;
            }
            let active_distance = pos.distance(player_pos);
            if active_distance > GTA_PATROL_NEARBY_RADIUS {
                continue; // its bodies are outside the nearby budget
            }
            if active_distance < distance + 1.0 {
                continue;
            }
            if *bots + GTA_PATROL_NEARBY_BOT_CAP < nearby_bots + size {
                continue;
            }
            if victim.is_none_or(|(_, farthest)| active_distance > farthest) {
                victim = Some((slot, active_distance));
            }
        }
        match victim {
            Some((slot, _)) => {
                let (cohort_id, _, bots, pos) = &active[slot];
                plan.dismiss.push(*cohort_id);
                if pos.distance(player_pos) <= GTA_PATROL_NEARBY_RADIUS {
                    nearby_bots = nearby_bots.saturating_sub(*bots);
                }
                plan.spawn.push(index);
                if distance <= GTA_PATROL_NEARBY_RADIUS {
                    nearby_bots += size;
                }
            }
            // Mandatory contract guard: the venue may never stay empty.
            None if required => {
                plan.spawn.push(index);
                nearby_bots += size;
            }
            None => {}
        }
    }
    plan
}

impl GtaPropSite {
    /// Shot target: floor anchor raised to the physical mount.
    fn shot_center(&self) -> Vec3 {
        self.pos + Vec3::Y * self.mount_height.max(0.9)
    }

    pub(crate) fn interact_radius(&self) -> f32 {
        match self.kind {
            RobberyPropKind::Register | RobberyPropKind::Safe => 2.4,
            _ => 2.2,
        }
    }
}

/// Faction -> bot profile, rig and tint used by the Phase 4a cohort spawner.
pub(crate) fn gang_bot_setup(faction: GangFaction) -> (BotProfile, CharacterChoice, Vec3, f32) {
    match faction {
        GangFaction::NeonDragons => (
            BotProfile::NeonDragon,
            CharacterChoice::Punk,
            Vec3::new(1.0, 0.30, 0.55),
            1.0,
        ),
        GangFaction::KowloonChrome => (
            BotProfile::KowloonChrome,
            CharacterChoice::SciFi,
            Vec3::new(0.45, 0.72, 1.0),
            1.06,
        ),
        GangFaction::BlackLotus => (
            BotProfile::BlackLotus,
            CharacterChoice::Swat,
            Vec3::new(0.55, 0.35, 0.95),
            1.0,
        ),
    }
}

/// Deterministic per-member offset inside a cohort formation.
pub(crate) fn cohort_offset(index: u8, side: f32) -> Vec3 {
    const RING: [[f32; 2]; 4] = [[1.6, 0.4], [-1.4, 1.2], [0.4, -1.6], [-0.8, -1.2]];
    let [x, z] = RING[index as usize % RING.len()];
    Vec3::new(x + side, 0.05, z)
}

/// Selects the v0.2.2 character variants from the existing cohort slots:
/// the rooftop Black-Lotus watch gets Silver Fox plus bodyguards, while the
/// Neon Dragons pool fields a 2.0 m guard and a Cyber Runner courier.
pub(crate) fn gta_character_variant(
    faction: GangFaction,
    member: u8,
    size: u8,
    anchor_id: Option<&str>,
) -> GtaCharacterVariant {
    if faction == GangFaction::BlackLotus
        && anchor_id == Some("mission_inspection_rooftop")
        && member == 0
    {
        return GtaCharacterVariant::SilverFox;
    }
    if faction == GangFaction::NeonDragons {
        if member == 1 {
            return GtaCharacterVariant::TriadGuard;
        }
        if member == 2 && size >= 3 {
            return GtaCharacterVariant::CyberRunner;
        }
    }
    GtaCharacterVariant::FactionDefault
}

/// Stand-off used by `--gta-view` for the gang/event screenshot anchors.
pub(crate) fn gta_view_offset(anchor_id: &str) -> Vec3 {
    use crate::map_hk_cyberpunk::v022_gta_anchors as anchors;
    match anchor_id {
        "mission_inspection_l2_skybridge" | "event_vip_cash_drop_midlevels_plaza" => {
            Vec3::new(-7.0, 0.05, 0.0)
        }
        "mission_inspection_rooftop" => Vec3::new(-6.0, 0.05, 0.0),
        "event_turf_war_des_voeux_tramway" => Vec3::new(0.0, 0.05, 6.0),
        _ => {
            // Ground anchors: stand on the pavement behind the player-facing side.
            if anchors::anchor_by_id(anchor_id).is_some() {
                Vec3::new(0.0, 0.05, 5.0)
            } else {
                Vec3::ZERO
            }
        }
    }
}

pub(crate) fn alert_bots(bots: &mut [Bot], pos: Vec3, radius: f32) {
    for bot in bots {
        if bot.alive && bot.pos.distance(pos) <= radius {
            bot.alert_from_report(pos);
        }
    }
}

/// Shot interaction: a hit on a register/safe lock cracks it loudly; a hit on
/// CCTV, a security box or a breaker cuts that store's alarm link. Free function
/// so the fire path can call it while the renderer is borrowed.
pub(crate) fn apply_gta_prop_shot(
    gta: &mut GtaState,
    sites: &[GtaPropSite],
    bots: &mut [Bot],
    match_state: &mut MatchState,
    origin: Vec3,
    dir: Vec3,
) -> bool {
    let mut best: Option<(f32, &GtaPropSite)> = None;
    for site in sites {
        let radius = match site.kind {
            RobberyPropKind::Register | RobberyPropKind::Safe => 0.55,
            RobberyPropKind::Camera => 0.7,
            RobberyPropKind::SecurityBox => 0.55,
            RobberyPropKind::Breaker => 0.6,
            RobberyPropKind::BribeTerminal => 0.0,
        };
        if radius <= 0.0 {
            continue;
        }
        let hit = crate::modes::ray_sphere_hit(
            origin.to_array(),
            dir.to_array(),
            site.shot_center().to_array(),
            radius,
        );
        if let Some(t) = hit {
            if t <= 45.0 && best.as_ref().is_none_or(|(best_t, _)| t < *best_t) {
                best = Some((t, site));
            }
        }
    }
    let Some((_, site)) = best else {
        return false;
    };
    if site.kind.is_lootable() {
        let Some(outcome) = gta.breach_prop(site.id) else {
            return false;
        };
        match_state.killfeed.push((
            format!(
                "LOUD ALARM - {} CRACKED +${} - WANTED +1",
                site.label, outcome.cash
            ),
            6.0,
        ));
        match_state.status_banner = format!("LOUD ALARM - {} LOCK SHOT", site.label);
        alert_bots(bots, site.pos, 30.0);
        return true;
    }
    if !site.kind.is_security_device() || !gta.disable_prop(site.id) {
        return false;
    }
    let detail = if site.kind == RobberyPropKind::Breaker {
        "POWER CUT - CCTV LINK CUT"
    } else {
        "ALARM LINK CUT"
    };
    match_state
        .killfeed
        .push((format!("{} - {}", site.label, detail), 6.0));
    match_state.status_banner = format!("{} DISABLED - {detail}", site.label);
    true
}

/// Phase 4b: player bullets that hit the van trip the ambush and, when they
/// land on the rear half, chew through the door health.
pub(crate) fn apply_gta_transport_shot(
    gta: &mut GtaState,
    bots: &mut [Bot],
    match_state: &mut MatchState,
    origin: Vec3,
    dir: Vec3,
) -> Vec<GtaEvent> {
    let Some(transport) = gta.transport() else {
        return Vec::new();
    };
    if matches!(
        transport.phase,
        TransportPhase::HaulSecured | TransportPhase::Escaped
    ) {
        return Vec::new();
    }
    let center = Vec3::from(transport.pos) + Vec3::Y * 1.35;
    let Some(dist) =
        crate::modes::ray_sphere_hit(origin.to_array(), dir.to_array(), center.to_array(), 2.6)
    else {
        return Vec::new();
    };
    if dist > 60.0 {
        return Vec::new();
    }
    let forward = Vec3::new(transport.yaw.sin(), 0.0, transport.yaw.cos());
    let hit = origin + dir * dist;
    let local_forward = (hit - center).dot(forward);
    let was_en_route = transport.phase == TransportPhase::EnRoute;
    let van_pos = Vec3::from(transport.pos);
    let mut events = Vec::new();
    if local_forward <= 0.25 {
        events.extend(gta.damage_transport_doors(crate::modes::GTA_TRANSPORT_DOOR_SHOT_DAMAGE));
        if let Some(transport) = gta.transport() {
            match transport.phase {
                TransportPhase::DoorsOpen | TransportPhase::HaulSecured => {
                    match_state
                        .killfeed
                        .push((String::from("REAR DOORS TORN OPEN - CARGO SPILLED"), 6.0));
                }
                _ => {
                    match_state.killfeed.push((
                        format!(
                            "REAR DOORS HIT - ARMOR {:.0}%",
                            transport.doors_fraction() * 100.0
                        ),
                        3.0,
                    ));
                }
            }
        }
    } else {
        // Body/front hits only arm the ambush.
        events.extend(gta.damage_transport_doors(0.1));
    }
    if was_en_route
        && gta
            .transport()
            .is_some_and(|t| t.phase != TransportPhase::EnRoute)
    {
        alert_bots(bots, van_pos, 40.0);
        match_state.status_banner = String::from("ARMORED VAN HIT - ESCORTS DEPLOYING - WANTED UP");
    }
    events
}

/// Phase 4b armoured van actor. Composed from the shared unit box/sphere meshes
/// so it needs no new art: armoured cargo body, cab, four wheels, glass and two
/// rear doors that swing open once the door health hits zero.
pub(crate) fn append_transport_draws(
    assets: &MapAssets,
    transport: &ArmoredTransport,
    out: &mut Vec<DrawCmd>,
) {
    let base =
        Mat4::from_translation(Vec3::from(transport.pos)) * Mat4::from_rotation_y(transport.yaw);
    let mut push = |local: Vec3, size: Vec3, mesh: usize, mat: usize, tint: Vec3, shadow: bool| {
        out.push(DrawCmd {
            mesh_id: mesh,
            material_id: mat,
            model: base * Mat4::from_translation(local) * Mat4::from_scale(size),
            tint,
            snow_weight: 0.0,
            cast_shadow: shadow,
        });
    };
    let body = Vec3::new(0.50, 0.57, 0.66);
    let cab = Vec3::new(0.38, 0.45, 0.56);
    // Armoured cargo box + cab + roof lip + bumper.
    push(
        Vec3::new(0.0, 1.45, -0.55),
        Vec3::new(2.20, 1.90, 3.50),
        assets.box_mesh,
        assets.mat_metal,
        body,
        true,
    );
    push(
        Vec3::new(0.0, 1.25, 1.85),
        Vec3::new(2.05, 1.35, 1.55),
        assets.box_mesh,
        assets.mat_metal,
        cab,
        true,
    );
    push(
        Vec3::new(0.0, 2.38, 1.45),
        Vec3::new(1.90, 0.18, 1.90),
        assets.box_mesh,
        assets.mat_metal,
        body * 0.8,
        true,
    );
    push(
        Vec3::new(0.0, 0.62, 2.68),
        Vec3::new(2.10, 0.36, 0.32),
        assets.box_mesh,
        assets.mat_gun_dark,
        Vec3::new(0.10, 0.11, 0.12),
        true,
    );
    // Windshield.
    push(
        Vec3::new(0.0, 1.78, 2.60),
        Vec3::new(1.72, 0.52, 0.10),
        assets.box_mesh,
        assets.mat_glass,
        Vec3::new(0.16, 0.30, 0.40),
        false,
    );
    // Four wheels.
    for &x in &[-1.02f32, 1.02] {
        for &z in &[-1.55f32, 1.55] {
            push(
                Vec3::new(x, 0.36, z),
                Vec3::new(0.20, 0.40, 0.40),
                assets.sphere_mesh,
                assets.mat_gun_dark,
                Vec3::new(0.07, 0.07, 0.08),
                true,
            );
        }
    }
    // Tail lights.
    for &x in &[-0.78f32, 0.78] {
        push(
            Vec3::new(x, 2.10, -2.34),
            Vec3::new(0.28, 0.18, 0.10),
            assets.box_mesh,
            assets.mat_spark_dot,
            Vec3::new(1.8, 0.15, 0.10),
            false,
        );
    }
    // Amber hazard strobe while the ambush is live.
    if matches!(
        transport.phase,
        TransportPhase::Ambushed | TransportPhase::DoorsOpen
    ) {
        push(
            Vec3::new(0.0, 2.75, 0.55),
            Vec3::new(0.22, 0.22, 0.22),
            assets.sphere_mesh,
            assets.mat_spark_dot,
            Vec3::new(2.0, 0.75, 0.10),
            false,
        );
    }
    drop(push);
    // Recessed cargo bay face: reads as the open hold once the doors swing.
    out.push(DrawCmd {
        mesh_id: assets.box_mesh,
        material_id: assets.mat_spark_dot,
        model: base
            * Mat4::from_translation(Vec3::new(0.0, 1.42, -2.42))
            * Mat4::from_scale(Vec3::new(1.90, 1.68, 0.08)),
        tint: Vec3::new(0.85, 0.55, 0.20),
        snow_weight: 0.0,
        cast_shadow: false,
    });
    // Cash stacks visible inside the hold while it is open.
    if matches!(
        transport.phase,
        TransportPhase::DoorsOpen | TransportPhase::HaulSecured
    ) || (transport.phase == TransportPhase::Escaped && !transport.loot.is_empty())
    {
        for index in 0..4 {
            out.push(DrawCmd {
                mesh_id: assets.box_mesh,
                material_id: assets.mat_spark_dot,
                model: base
                    * Mat4::from_translation(Vec3::new(index as f32 * 0.42 - 0.63, 0.92, -2.40))
                    * Mat4::from_scale(Vec3::new(0.30, 0.24, 0.18)),
                tint: Vec3::new(2.0, 1.55, 0.45),
                snow_weight: -1.0,
                cast_shadow: false,
            });
        }
    }
    // Rear doors: two hinged panels, swung outward once the cargo spills.
    let doors_open = matches!(
        transport.phase,
        TransportPhase::DoorsOpen | TransportPhase::HaulSecured
    ) || (transport.phase == TransportPhase::Escaped
        && !transport.loot.is_empty());
    for &hinge_x in &[-0.98f32, 0.98] {
        let direction = if hinge_x < 0.0 { 1.0 } else { -1.0 };
        let swing = if doors_open { direction * 2.35 } else { 0.0 };
        let hinge =
            Mat4::from_translation(Vec3::new(hinge_x, 1.42, -2.34)) * Mat4::from_rotation_y(swing);
        let panel = hinge
            * Mat4::from_translation(Vec3::new(-hinge_x * 0.5, 0.0, 0.0))
            * Mat4::from_scale(Vec3::new(0.94, 1.85, 0.14));
        out.push(DrawCmd {
            mesh_id: assets.box_mesh,
            material_id: if doors_open {
                assets.mat_spark_dot
            } else {
                assets.mat_metal
            },
            model: base * panel,
            tint: if doors_open {
                Vec3::new(1.15, 0.62, 0.24)
            } else {
                body * 0.9
            },
            snow_weight: 0.0,
            cast_shadow: true,
        });
    }
    // Spilled cargo: glowing cash bundles and intel crates on the road.
    for loot in transport.loot.iter().filter(|loot| !loot.taken) {
        let (size, tint) = match loot.kind {
            TransportLootKind::CashBundle => {
                (Vec3::new(0.62, 0.30, 0.44), Vec3::new(2.2, 1.75, 0.55))
            }
            TransportLootKind::IntelCrate => {
                (Vec3::new(0.72, 0.56, 0.64), Vec3::new(0.45, 1.7, 2.2))
            }
        };
        out.push(DrawCmd {
            mesh_id: assets.box_mesh,
            material_id: assets.mat_spark_dot,
            model: Mat4::from_translation(Vec3::from(loot.pos))
                * Mat4::from_rotation_y(transport.yaw)
                * Mat4::from_scale(size),
            tint,
            snow_weight: -1.0,
            cast_shadow: false,
        });
    }
}

/// Camera yaw/pitch that looks from `camera` at `target`, matching the
/// `--cam-yaw` / `--cam-pitch` free-camera convention.
pub(crate) fn look_at_ypr(camera: Vec3, target: Vec3) -> (f32, f32) {
    let dir = (target - camera).normalize_or_zero();
    let yaw = (-dir.x).atan2(-dir.z);
    let pitch = dir.y.clamp(-1.0, 1.0).asin();
    (yaw, pitch)
}

pub(crate) fn gta_event_area(
    anchor: usize,
) -> Option<&'static crate::map_hk_cyberpunk::v022_gta_anchors::EventArea> {
    let areas = crate::map_hk_cyberpunk::v022_gta_anchors::event_areas();
    if areas.is_empty() {
        None
    } else {
        areas.get(anchor % areas.len())
    }
}

/// Journal rows follow [`crate::modes::FixerId::ALL`] order.
///
/// The ledger owns the mapping; an index past the table is `None` instead of
/// silently falling back to the first fixer.
pub(crate) fn fixer_id_for_index(index: usize) -> Option<MissionId> {
    w4_ledger::fixer_contract(index)
}

/// Anchor id a contract objective resolves to.
///
/// The W4 ledger v2 (`w4_ledger::MISSION_STAGES`) is the only table now: it
/// carries the anchor id, the deck the marker sits on and the interaction gate,
/// so a moved district rebinds one row instead of editing a second list.
pub(crate) fn gta_objective_anchor_id(mission: MissionId, stage: u32) -> Option<&'static str> {
    w4_ledger::stage_anchor_id(mission, stage)
}

/// Maps a Phase 2 contract objective onto a Phase 3a mission anchor (the four
/// catalogue missions stand in for the Fixer GLB vignettes until Phase 3).
pub(crate) fn gta_objective_anchor(mission: MissionId, stage: u32) -> Option<Vec3> {
    let id = gta_objective_anchor_id(mission, stage)?;
    crate::map_hk_cyberpunk::v022_gta_anchors::anchor_by_id(id).map(|anchor| anchor.pos)
}
