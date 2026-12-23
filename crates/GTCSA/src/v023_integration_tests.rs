//! Workstream G (integration) contract tests.
//!
//! These pin the seams between the C2 city expansion and the traffic / vehicle /
//! minimap / appearance workstreams, and freeze the v0.2.1 / v0.2.2 anchors the
//! roadmap says must never move.

use crate::character_custom::{BackGearId, CharacterAppearance, HeadwearId};
use crate::city_chunks::geography::{CITY_BOUNDS_MAX, CITY_BOUNDS_MIN, city_metamap};
use crate::map_hk_cyberpunk::{
    EXTRACTION_ANCHORS, HIGH_VALUE_LOOT_ANCHORS, PLAYABLE_BOUNDS_MAX, PLAYABLE_BOUNDS_MIN, fixers,
};
use crate::metamap::schema::LaneKindTag;
use crate::metamap::traffic_ai::{
    AMBIENT_SPAWN_MAX_M, AMBIENT_SPAWN_MIN_M, AmbientArchetype, TrafficQuality,
};
use crate::net_client::PlayerNetState;
use crate::vehicles::VehicleKind;
use glam::Vec3;

#[test]
fn city_bounds_expand_the_frozen_playable_bounds() {
    assert!(CITY_BOUNDS_MIN.x <= PLAYABLE_BOUNDS_MIN.x);
    assert!(CITY_BOUNDS_MIN.z <= PLAYABLE_BOUNDS_MIN.z);
    assert!(CITY_BOUNDS_MAX.x >= PLAYABLE_BOUNDS_MAX.x);
    assert!(CITY_BOUNDS_MAX.z >= PLAYABLE_BOUNDS_MAX.z);
    // The expansion is real estate, not a rename: the city is several times the
    // v0.2.1 hero block on both axes.
    let hero = (PLAYABLE_BOUNDS_MAX.x - PLAYABLE_BOUNDS_MIN.x)
        * (PLAYABLE_BOUNDS_MAX.z - PLAYABLE_BOUNDS_MIN.z);
    let city = (CITY_BOUNDS_MAX.x - CITY_BOUNDS_MIN.x) * (CITY_BOUNDS_MAX.z - CITY_BOUNDS_MIN.z);
    assert!(city > hero * 20.0);
}

#[test]
fn v021_extraction_anchors_are_untouched() {
    assert_eq!(EXTRACTION_ANCHORS.len(), 3);
    let expected = [
        ("exfil_midlevels_helipad", Vec3::new(62.0, 18.30, -24.0)),
        ("exfil_star_ferry_tunnel", Vec3::new(-88.0, 0.25, -12.0)),
        ("exfil_mtr_emergency_exit", Vec3::new(16.0, 0.25, -79.0)),
    ];
    for (anchor, (id, pos)) in EXTRACTION_ANCHORS.iter().zip(expected) {
        assert_eq!(anchor.id, id);
        assert_eq!(anchor.pos, pos);
    }
}

#[test]
fn v021_loot_and_v022_fixer_anchors_are_untouched() {
    assert_eq!(HIGH_VALUE_LOOT_ANCHORS.len(), 8);
    assert_eq!(HIGH_VALUE_LOOT_ANCHORS[0].id, "loot_colonial_bank_vault");
    assert_eq!(
        HIGH_VALUE_LOOT_ANCHORS[0].pos,
        Vec3::new(-62.0, 0.35, -18.9)
    );
    assert_eq!(fixers().len(), 4);
    assert_eq!(fixers()[0].anchor.id, "fixer_auntie_mei");
    assert_eq!(fixers()[0].anchor.pos, Vec3::new(23.4, 0.20, -80.40));
}

#[test]
fn four_authored_hero_chunks_survive_the_expansion() {
    let lots = crate::city_chunks::building_lots();
    assert_eq!(lots.authored_chunks().count(), 4);
    assert!(lots.generated_chunks().count() >= 50);
    assert_eq!(
        lots.chunks.len(),
        lots.authored_chunks().count() + lots.generated_chunks().count()
    );
}

#[test]
fn metamap_matches_the_committed_document() {
    let map = city_metamap();
    assert_eq!(map.lanes.len(), 783);
    assert_eq!(map.chunks.len(), 60);
    assert_eq!(map.parked_vehicles.len(), 87);
    let carriageways = map
        .lanes
        .iter()
        .filter(|lane| lane.lane_kind != LaneKindTag::Junction)
        .count();
    assert_eq!(carriageways, 421);
}

#[test]
fn traffic_annulus_and_pool_sizes_match_the_roadmap() {
    assert_eq!(AMBIENT_SPAWN_MIN_M, 80.0);
    assert_eq!(AMBIENT_SPAWN_MAX_M, 220.0);
    assert_eq!(TrafficQuality::Performance.pool_size(), 8);
    assert_eq!(TrafficQuality::Standard.pool_size(), 16);
    assert_eq!(TrafficQuality::Ultra.pool_size(), 24);
}

#[test]
fn ambient_archetypes_cover_the_four_civilian_bodies() {
    assert_eq!(AmbientArchetype::ALL.len(), 4);
    for archetype in AmbientArchetype::ALL {
        assert!(archetype.length_m() >= 4.0, "{archetype:?}");
        assert!(VehicleKind::from_asset(archetype.asset()).is_some());
    }
}

#[test]
fn drivable_kinds_keep_the_police_fleet() {
    assert_eq!(VehicleKind::ALL.len(), 7);
    assert_eq!(VehicleKind::CIVILIAN.len(), 4);
    for kind in VehicleKind::ALL {
        assert_eq!(VehicleKind::from_asset(kind.asset()), Some(kind));
        assert!(!kind.label().is_empty());
        assert!(kind.max_hp() > 0.0);
    }
    assert!(VehicleKind::ALL.len() > VehicleKind::CIVILIAN.len());
}

#[test]
fn appearance_wire_round_trips_through_ten_bytes() {
    for seed in 0u32..64 {
        let appearance = crate::appearance_for_seed(seed);
        let wire = appearance.to_net();
        assert_eq!(wire.len(), 10);
        let net = engine_core::CharacterAppearanceNet::from_bytes(wire);
        assert_eq!(net.to_bytes(), wire);
        let back = CharacterAppearance::from_net(net.to_bytes());
        assert_eq!(back, appearance.sanitized());
    }
}

#[test]
fn bot_appearances_stay_on_the_1_80_m_rig() {
    for seed in 0u32..256 {
        let appearance = crate::appearance_for_seed(seed);
        assert_eq!(appearance.build_preset, 0);
        assert!(appearance.base_rig_id < 7);
        assert_eq!(appearance.base_rig().height_m, 1.80);
    }
    assert_eq!(CharacterAppearance::DEFAULT.base_rig().height_m, 1.80);
}

#[test]
fn player_net_state_accepts_v022peers_without_appearance_or_vehicle() {
    let legacy = r#"{
        "pos": [1.0, 2.0, 3.0],
        "vel": [0.0, 0.0, 0.0],
        "yaw": 0.5,
        "pitch": -0.1,
        "body_yaw": 0.5,
        "crouch_t": 0.0,
        "pre_jump_t": 0.0,
        "grounded": true,
        "aim_blend": 0.0,
        "weapon_idx": 0,
        "hp": 100.0
    }"#;
    let state: PlayerNetState = serde_json::from_str(legacy).expect("legacy frame parses");
    assert_eq!(
        state.appearance.to_bytes(),
        CharacterAppearance::DEFAULT.to_net()
    );
    assert!(state.vehicle.is_none());
}

#[test]
fn player_net_state_carries_appearance_and_vehicle_additively() {
    let mut state = PlayerNetState::default();
    state.appearance = engine_core::CharacterAppearanceNet::from_bytes(
        CharacterAppearance {
            top_palette_idx: 5,
            headwear_id: 2,
            back_gear_id: 3,
            ..CharacterAppearance::DEFAULT
        }
        .to_net(),
    );
    state.vehicle = Some(engine_core::NetVehicleState {
        id: 7,
        kind: "hk_taxi".to_string(),
        position: [1.0, 0.5, 2.0],
        yaw: 0.25,
        velocity: [3.0, 0.0, 0.0],
        hp: 420.0,
        flags: engine_core::vehicle_flags::OCCUPIED,
    });
    let json = serde_json::to_value(&state).expect("state serialises");
    assert_eq!(json["appearance"].as_array().map(Vec::len), Some(10));
    assert_eq!(json["vehicle"]["kind"], "hk_taxi");
    // On foot the vehicle key is dropped entirely so v0.2.2 peers see no change.
    state.vehicle = None;
    let foot = serde_json::to_value(&state).expect("state serialises");
    assert!(foot.get("vehicle").is_none());
}

#[test]
fn minimap_document_is_bounded() {
    let map = city_metamap();
    let districts = crate::minimap_data::city_district_polygons(map);
    let lots = crate::city_chunks::building_lot_aabbs();
    let data = crate::minimap_data::build_minimap_data(map, &lots, &districts, &[]);
    assert!(!data.roads.is_empty());
    assert!(data.roads.len() <= map.lanes.len());
    assert_eq!(data.buildings.len(), lots.len());
    assert_eq!(data.districts.len(), map.chunks.len());
    assert_eq!(data.roads.len(), 421);
    // The renderer clamps any single frame to this budget and reports
    // `budget_hit`, so the HUD pool can never overflow.
    assert_eq!(engine_render::MINIMAP_VERTEX_BUDGET, 4096);
}

// ---------------------------------------------------------------------------
// G2: expansion collision, draw budget and player outfit
// ---------------------------------------------------------------------------

/// A carriageway midpoint near `x` inside the expansion (away from the hero).
fn expansion_road_point(around_x: f32) -> Vec3 {
    let map = city_metamap();
    let mut best: Option<(f32, Vec3)> = None;
    for lane in &map.lanes {
        if lane.lane_kind == LaneKindTag::Junction {
            continue;
        }
        let Some((start, end)) = map.lane_ends(lane.id) else {
            continue;
        };
        let mid = (start + end) * 0.5;
        if crate::city_chunks::geography::hero_envelope_contains(mid) {
            continue;
        }
        let score = (mid.x - around_x).abs();
        if best.is_none_or(|(best_score, _)| score < best_score) {
            best = Some((score, mid));
        }
    }
    best.map(|(_, mid)| mid).expect("expansion lane")
}

#[test]
fn expansion_colliders_cover_ground_and_buildings_without_touching_hero() {
    use crate::city_chunks::{ExpansionColliderKind, hk_expansion_colliders};
    // v0.2.13: the boot city is Chongqing, so this v0.2.3 contract asks for the
    // Hong Kong expansion set by name instead of the ambient active city.
    let colliders = hk_expansion_colliders();
    let count = |kind| colliders.iter().filter(|c| c.kind == kind).count();
    // v0.2.4 D adds the corridor's carriageway/walk boxes and the raised-market
    // table to the four G2 stitch plates.
    assert!(
        count(ExpansionColliderKind::Ground) >= 4,
        "stitched plates plus the street ribbon"
    );
    assert_eq!(
        count(ExpansionColliderKind::Backstop),
        1,
        "one catch floor under the city"
    );
    assert!(
        count(ExpansionColliderKind::Building) >= 241,
        "one envelope box per generated lot plus civic facilities and the footbridge"
    );
    assert!(colliders.len() > 246);

    // The first four ground colliders are the flat stitch plates.
    for collider in colliders
        .iter()
        .filter(|c| c.kind == ExpansionColliderKind::Ground)
        .take(4)
    {
        let top = collider.center.y + collider.half.y;
        assert!(top.abs() < 1e-3, "stitch plate top must be street level");
    }
    // Every other ground collider agrees with the shared ground query, so a tyre
    // and a foot never disagree on the corridor.
    for collider in &colliders {
        if collider.kind != ExpansionColliderKind::Ground {
            continue;
        }
        if collider.center.y + collider.half.y <= 1e-3 {
            continue;
        }
        let query = crate::city_chunks::ground_height_at(collider.center.x, collider.center.z)
            .expect("street ground query");
        assert!(
            (collider.center.y + collider.half.y - query).abs() <= 0.01,
            "ground collider top {:.3} disagreeing with the query {query:.3} at {:?}",
            collider.center.y + collider.half.y,
            collider.center
        );
    }
    // Envelope boxes either stand on the street or hang above it (bridge deck).
    let mut graded = 0usize;
    for collider in &colliders {
        if collider.kind != ExpansionColliderKind::Building {
            continue;
        }
        let min = collider.center - collider.half;
        assert!(
            min.y.abs() < 1e-3 || min.y > 1.0,
            "building box starts at y = 0 or hangs over the road"
        );
    }
    for collider in &colliders {
        if collider.kind == ExpansionColliderKind::Ground {
            let top = collider.center.y + collider.half.y;
            if top > 0.2 {
                graded += 1;
            }
        }
    }
    assert!(graded > 0, "the raised market table is missing");
}

#[test]
fn ground_is_continuous_across_every_hero_boundary() {
    // The old G2 plates stopped at +/-128 and left a moat between the authored
    // playable block and the expansion. Sample points inside that moat, on the
    // hero envelope corners and out in the generated city: all must be covered
    // by a street-level collider.
    let stitch = crate::city_chunks::geography::GROUND_STITCH_OVERLAP_M;
    let samples = [
        // East / west / north / south moat bands.
        (PLAYABLE_BOUNDS_MAX.x + 8.0, 0.0),
        (PLAYABLE_BOUNDS_MIN.x - 8.0, -20.0),
        (0.0, PLAYABLE_BOUNDS_MAX.z + 16.0),
        (-20.0, PLAYABLE_BOUNDS_MIN.z - 6.0),
        // Hero envelope corners, previously ground-free.
        (120.0, 120.0),
        (-120.0, 120.0),
        (120.0, -120.0),
        (-120.0, -120.0),
        // Deep expansion.
        (400.0, 40.0),
        (-300.0, 200.0),
        (880.0, 500.0),
        // The seam itself, two metres outside the authored block.
        (PLAYABLE_BOUNDS_MAX.x + 0.5, 10.0),
        (PLAYABLE_BOUNDS_MIN.x - 0.5, 10.0),
        (10.0, PLAYABLE_BOUNDS_MAX.z + 0.5),
        (10.0, PLAYABLE_BOUNDS_MIN.z - 0.5),
    ];
    for (x, z) in samples {
        let height = crate::city_chunks::ground_height_at(x, z)
            .unwrap_or_else(|| panic!("no ground collider at ({x}, {z})"));
        assert!(height.abs() < 1e-3, "ground at ({x}, {z}) is y = {height}");
    }
    // The plates are allowed to bite `stitch` metres into the authored block so
    // the seam cannot crack, but no further.
    let inside = PLAYABLE_BOUNDS_MAX.x - stitch - 1.0;
    assert!(
        crate::city_chunks::ground_height_at(inside, 0.0).is_none(),
        "the authored Central block keeps its own ground"
    );
    assert!(
        crate::city_chunks::ground_height_at(PLAYABLE_BOUNDS_MAX.x - stitch + 0.5, 0.0).is_some(),
        "the stitch skirt must cover the seam"
    );
}

#[test]
fn walking_across_the_hero_boundary_never_drops_below_street_level() {
    use engine_physics::{ColliderKind, ColliderTag, CsMovementInput, CsPlayerController};
    let mut world = engine_physics::HybridPhysicsWorld::new(1.0 / 128.0);
    // Stand-in for the authored Central ground: the real map owns this slab, the
    // expansion plates are not allowed to replace it.
    world.add_static_box(
        Vec3::new(
            (PLAYABLE_BOUNDS_MIN.x + PLAYABLE_BOUNDS_MAX.x) * 0.5,
            -0.5,
            (PLAYABLE_BOUNDS_MIN.z + PLAYABLE_BOUNDS_MAX.z) * 0.5,
        ),
        Vec3::new(
            (PLAYABLE_BOUNDS_MAX.x - PLAYABLE_BOUNDS_MIN.x) * 0.5,
            0.5,
            (PLAYABLE_BOUNDS_MAX.z - PLAYABLE_BOUNDS_MIN.z) * 0.5,
        ),
        ColliderTag {
            kind: ColliderKind::StaticWorld,
            id: 1,
            material: engine_core::MaterialKind::Concrete,
        },
    );
    for collider in crate::city_chunks::hk_expansion_colliders() {
        world.add_static_box(
            collider.center,
            collider.half,
            ColliderTag {
                kind: ColliderKind::StaticWorld,
                id: 0,
                material: engine_core::MaterialKind::Concrete,
            },
        );
    }
    for (start, wish) in [
        // Walk west from the eastern moat into Central.
        (
            Vec3::new(PLAYABLE_BOUNDS_MAX.x + 6.0, 0.3, 0.0),
            Vec3::new(-1.0, 0.0, 0.0),
        ),
        // Walk south from the northern moat into Central.
        (
            Vec3::new(0.0, 0.3, PLAYABLE_BOUNDS_MAX.z + 6.0),
            Vec3::new(0.0, 0.0, -1.0),
        ),
    ] {
        let mut player = CsPlayerController::new(start);
        let input = CsMovementInput {
            wish_dir: wish,
            jump: false,
            crouch: false,
            walk: false,
            sprint: false,
        };
        let mut lowest = f32::MAX;
        for _ in 0..256 {
            player.step(&world, input, 1.0 / 128.0);
            world.step();
            lowest = lowest.min(player.pos.y);
        }
        assert!(
            lowest > -0.3,
            "walking across the seam dropped to y = {lowest}"
        );
        assert!(
            player.pos.y > -0.25 && player.pos.y < 0.6,
            "ended at y = {} from {start:?}",
            player.pos.y
        );
    }
}

#[test]
fn expansion_walk_and_drive_do_not_fall_at_x400() {
    use engine_physics::{ColliderKind, ColliderTag, CsMovementInput, CsPlayerController};
    let mut world = engine_physics::HybridPhysicsWorld::new(1.0 / 128.0);
    for collider in crate::city_chunks::hk_expansion_colliders() {
        world.add_static_box(
            collider.center,
            collider.half,
            ColliderTag {
                kind: ColliderKind::StaticWorld,
                id: 0,
                material: engine_core::MaterialKind::Concrete,
            },
        );
    }

    let road = expansion_road_point(400.0);
    assert!(road.x > 300.0, "probe must be well outside the hero block");

    // Walking: a standing controller must settle on the paving, not fall.
    let mut player = CsPlayerController::new(road + Vec3::Y * 2.0);
    let idle = CsMovementInput {
        wish_dir: Vec3::ZERO,
        jump: false,
        crouch: false,
        walk: false,
        sprint: false,
    };
    for _ in 0..512 {
        player.step(&world, idle, 1.0 / 128.0);
        world.step();
    }
    assert!(
        player.pos.y > -0.25 && player.pos.y < 0.6,
        "player fell to y = {} at x = {}",
        player.pos.y,
        player.pos.x
    );
    assert!(player.grounded, "player never grounded in the expansion");

    // Driving: a car-sized dynamic body dropped over the road must rest on it.
    let (body, _collider) = world.add_dynamic_box(
        road + Vec3::Y * 1.5,
        Vec3::new(0.9, 0.45, 2.2),
        Vec3::ZERO,
        0.05,
        ColliderTag {
            kind: ColliderKind::Vehicle,
            id: 1,
            material: engine_core::MaterialKind::Metal,
        },
    );
    for _ in 0..512 {
        world.step();
    }
    let car = world.body_kinematics(body).expect("car body");
    assert!(
        car.pos.y > 0.1 && car.pos.y < 1.2,
        "car chassis settled at y = {} (fell out of the world?)",
        car.pos.y
    );
}

#[test]
fn expansion_high_detail_switches_before_the_street_budget_breaks() {
    use crate::city_chunks::{
        CITY_BATCH_LOD1_DIST, CITY_HIGH_DETAIL_DIST, city_chunk_plans, high_batch_lod_group,
        hlod_lod_group,
    };
    // The expansion collapses to one HLOD draw well before the engine's 220 m
    // chunk switch, and the LOD0 tier is narrower still.
    assert_eq!(CITY_HIGH_DETAIL_DIST, 130.0);
    assert_eq!(CITY_BATCH_LOD1_DIST, 48.0);
    assert!(CITY_HIGH_DETAIL_DIST < engine_render::CHUNK_HLOD_DIST);
    assert!(CITY_BATCH_LOD1_DIST < CITY_HIGH_DETAIL_DIST);

    let plans = city_chunk_plans();
    let aabb = engine_core::Aabb::from_center_half(Vec3::ZERO, Vec3::splat(8.0));
    let batch = high_batch_lod_group(1, 2, aabb);
    assert_eq!(batch.max_dist, CITY_HIGH_DETAIL_DIST);
    assert_eq!(batch.d1, CITY_BATCH_LOD1_DIST);
    let hlod = hlod_lod_group(3, 4, aabb);
    assert_eq!(hlod.d1, CITY_HIGH_DETAIL_DIST);
    assert_eq!(hlod.max_dist, engine_render::BUILDING_MAX_DIST);

    // Worst case over every chunk centre: facade batches still submitted inside
    // a radius. The early switch must keep the expansion bounded, and it must
    // be at least twice as cheap as the engine's 220 m chunk switch.
    let worst_at = |radius: f32| {
        let mut worst = 0usize;
        for probe in &plans {
            let center = Vec3::new(
                probe.cx as f32 * 128.0 + 64.0,
                0.0,
                probe.cz as f32 * 128.0 + 64.0,
            );
            let mut submitted = 0usize;
            for other in &plans {
                let min = Vec3::new(other.cx as f32 * 128.0, 0.0, other.cz as f32 * 128.0);
                let max = min + Vec3::new(128.0, 40.0, 128.0);
                if center.clamp(min, max).distance(center) <= radius {
                    submitted += other.mesh.high_batches.len();
                }
            }
            worst = worst.max(submitted);
        }
        worst
    };
    let worst = worst_at(CITY_HIGH_DETAIL_DIST);
    let legacy = worst_at(engine_render::CHUNK_HLOD_DIST);
    println!(
        "[draw-budget] worst high-batch submissions: {CITY_HIGH_DETAIL_DIST} m = {worst}, 220 m = {legacy}"
    );
    assert!(
        worst <= 64,
        "worst-case high-batch submissions inside the radius = {worst}"
    );
    assert!(
        legacy >= worst * 2,
        "the early HLOD switch must at least halve the street batches ({legacy} -> {worst})"
    );
}

#[test]
fn player_default_boots_bare_and_sockets_fill_only_when_equipped() {
    // v0.2.13 item 2: no cap or backpack is assumed on the boot look.
    let appearance = CharacterAppearance::player_default();
    assert_eq!(appearance, CharacterAppearance::DEFAULT);
    assert_eq!(appearance.headwear(), HeadwearId::None);
    assert_eq!(appearance.back_gear(), BackGearId::None);
    assert_eq!(appearance.headwear().label(), "None");
    assert_eq!(appearance.back_gear().label(), "None");
    assert_eq!(appearance.sanitized(), appearance);
    let bare = crate::character_custom::populated_sockets(&appearance);
    assert!(bare[0].is_none() && bare[1].is_none(), "bare character");

    // Equipping both sockets fills them, and clearing them empties the sockets
    // again — the same write path the inventory panel uses.
    let dressed = appearance.with_equipment(HeadwearId::BaseballCap, BackGearId::CourierBackpack);
    assert_ne!(dressed, appearance);
    let filled = crate::character_custom::populated_sockets(&dressed);
    assert_eq!(filled[0].map(|spec| spec.key), Some("baseball_cap"));
    assert_eq!(filled[1].map(|spec| spec.key), Some("courier_backpack"));
    let undressed = dressed.with_equipment(HeadwearId::None, BackGearId::None);
    assert_eq!(undressed, appearance);

    // The legacy all-zero look still round-trips for old peers / saves.
    assert_eq!(CharacterAppearance::DEFAULT.to_net()[7], 0);
    assert_eq!(CharacterAppearance::DEFAULT.to_net()[8], 0);
}

#[test]
fn outfit_selection_persists_through_the_player_profile() {
    use crate::modes::GtaStashStore;
    let mut path = std::env::temp_dir();
    path.push(format!(
        "gtcsa-outfit-{}-{}.json",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let chosen = CharacterAppearance {
        headwear_id: 4,
        back_gear_id: 2,
        top_palette_idx: 6,
        ..CharacterAppearance::player_default()
    };
    {
        let mut store = crate::gta_persist::FileGtaStash::at(&path);
        let mut profile = store.load_profile();
        assert!(profile.appearance.is_none(), "fresh profiles store nothing");
        profile.appearance = Some(chosen);
        store.save_profile(&profile).expect("save outfit");
    }
    let reopened = crate::gta_persist::FileGtaStash::at(&path);
    let profile = reopened.load_profile();
    let restored = profile
        .appearance
        .unwrap_or_else(CharacterAppearance::player_default);
    assert_eq!(restored, chosen);
    assert_eq!(restored.headwear_id, 4);
    assert_eq!(restored.back_gear_id, 2);
    let _ = std::fs::remove_file(&path);
}
