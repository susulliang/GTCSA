use super::*;

use super::*;
use crate::city_chunks::cq_street_contract::{Coverage, NameEntry, NameKind, Oneway, WidthSource};

pub(crate) fn section(
    id: &str,
    from: Option<&str>,
    to: Option<&str>,
    layer: i32,
    xyz: Vec<[f32; 3]>,
    width: Option<f32>,
) -> Section {
    Section {
        id: id.to_string(),
        parent: format!("w:{id}"),
        from: from.map(str::to_string),
        to: to.map(str::to_string),
        surface_id: format!("ground:{id}"),
        layer,
        access: vec![Access::Walk, Access::Drive],
        xyz_m: xyz,
        station0_m: 0.0,
        width_m: width,
        width_source: WidthSource::Authored,
        material: "asphalt".to_string(),
        forward_lanes: 1,
        backward_lanes: 1,
        oneway: Oneway::TwoWay,
        name_id: None,
        clipped: false,
    }
}

pub(crate) fn walk_section(id: &str, xyz: Vec<[f32; 3]>, width: Option<f32>) -> Section {
    let mut section = section(id, None, None, 0, xyz, width);
    section.access = vec![Access::Walk];
    section.forward_lanes = 0;
    section.backward_lanes = 0;
    section
}

pub(crate) fn frontage(
    lot: &str,
    section: &str,
    side: Side,
    s0: f32,
    s1: f32,
    door_y: f32,
) -> Frontage {
    Frontage {
        lot_id: lot.to_string(),
        section_id: section.to_string(),
        side,
        s0_m: s0,
        s1_m: s1,
        door_y_m: door_y,
        clear_zone_m: CLEAR_PATH_MIN_M,
        sign_name_id: None,
    }
}

pub(crate) fn document(
    sections: Vec<Section>,
    frontages: Vec<Frontage>,
    envelopes: Vec<WorldEnvelope>,
) -> StreetDocument {
    StreetDocument {
        schema: 1,
        doc: "cq_shopfronts_test".to_string(),
        frame: "cq_slice_xz_m".to_string(),
        source_manifest: "test".to_string(),
        note: None,
        coverage: Coverage {
            polygon_xz: vec![
                [-880.0, -370.0],
                [1520.0, -370.0],
                [1520.0, 1650.0],
                [-880.0, 1650.0],
            ],
            crossing_ways: Vec::new(),
        },
        names: vec![NameEntry {
            id: "n:test".to_string(),
            zh: "测试路".to_string(),
            en: Some("Test Rd".to_string()),
            source: "authored".to_string(),
            kind: NameKind::Street,
        }],
        sections,
        junctions: Vec::new(),
        frontages,
        name_runs: Vec::new(),
        envelopes,
        crossings: Vec::new(),
        data_gaps: Vec::new(),
    }
}

#[test]
fn atlas_manifest_matches_the_kit_contract() {
    use std::collections::BTreeSet;
    use std::path::Path;

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let manifest_path = root.join("assets/textures/cq_shops/atlas_manifest.json");
    let raw = std::fs::read_to_string(&manifest_path)
        .expect("atlas manifest missing; run tools/build_cq_shop_atlas.py");
    let value: serde_json::Value = serde_json::from_str(&raw).expect("manifest json");

    let tiles = value["tiles"].as_array().expect("tiles");
    assert_eq!(tiles.len(), ShopSurface::ALL.len(), "tile count drifted");
    for (index, tile) in tiles.iter().enumerate() {
        assert_eq!(tile["index"].as_u64().expect("index") as usize, index);
        assert_eq!(
            tile["id"].as_str().expect("id"),
            ShopSurface(index as u8).id(),
            "atlas tile {index} was renamed without the kit"
        );
    }

    let tenants = value["tenants"].as_array().expect("tenants");
    assert_eq!(tenants.len(), SHOP_TENANTS.len());
    for (index, tenant) in tenants.iter().enumerate() {
        assert_eq!(tenant["id"].as_str().expect("id"), SHOP_TENANTS[index].id);
        assert_eq!(tenant["zh"].as_str().expect("zh"), SHOP_TENANTS[index].zh);
        assert_eq!(
            tenant["provenance"].as_str().expect("provenance"),
            "authored_fictional",
            "a real tenant must never be shipped as fiction"
        );
    }

    let reviewed: BTreeSet<String> = value["glyphs"]["inventory"]
        .as_array()
        .expect("glyph inventory")
        .iter()
        .filter(|entry| entry["present"].as_bool().unwrap_or(false))
        .map(|entry| entry["char"].as_str().expect("char").to_string())
        .collect();
    for tenant in SHOP_TENANTS {
        for character in tenant.zh.chars() {
            assert!(
                reviewed.contains(&character.to_string()),
                "glyph {character} in {} was never reviewed",
                tenant.id
            );
        }
    }

    let atlas_path = root.join("assets/textures/cq_shops/atlas.png");
    let bytes = std::fs::read(&atlas_path).expect("atlas png missing");
    let digest = ring::digest::digest(&ring::digest::SHA256, &bytes);
    let hex: String = digest
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(
        value["image_sha256"].as_str().expect("image sha"),
        hex,
        "the shipped atlas does not match its manifest"
    );
}

#[test]
fn apple_landmark_approach_is_reserved() {
    // A plaza-edge frontage that runs through the landmark platform.
    let doc = document(
        vec![walk_section(
            "s:apple",
            vec![
                [APPLE_X, 219.0, APPLE_Z - 12.0],
                [APPLE_X, 219.0, APPLE_Z + 12.0],
            ],
            Some(6.0),
        )],
        vec![frontage(
            "lot:apple-approach",
            "s:apple",
            Side::Right,
            2.0,
            20.0,
            219.02,
        )],
        Vec::new(),
    );
    let plan = plan_shopfronts(&doc, &ShopOptions::default());
    assert!(plan.bays.is_empty(), "the Apple platform must stay clear");
    assert_eq!(plan.skip_count(SkipReason::ReservedLandmark), 1);

    // With the reservation switched off the same frontage plans normally, so
    // the skip is the landmark and not an accident of the geometry.
    let open = plan_shopfronts(
        &doc,
        &ShopOptions {
            apple_reservation: false,
            ..ShopOptions::default()
        },
    );
    assert!(!open.bays.is_empty());
}

#[test]
fn fixture_frontages_fit_the_contract_interval() {
    let document = StreetDocument::fixture().expect("fixture validates");
    let plan = plan_shopfronts(&document, &ShopOptions::default());
    assert!(
        !plan.bays.is_empty(),
        "the fixture has one tenanted frontage"
    );

    let lot = "lot:cq:zhonghua-1207";
    let bays: Vec<&ShopBay> = plan.bays.iter().filter(|bay| bay.lot_id == lot).collect();
    assert!(
        bays.len() >= 2,
        "a 12 m frontage splits into at least two bays"
    );
    let mut cursor = 18.0;
    for bay in &bays {
        assert!(
            bay.s0_m >= 17.99 && bay.s1_m <= 30.01,
            "{:?}",
            (bay.s0_m, bay.s1_m)
        );
        assert!(
            (bay.width_m - (bay.s1_m - bay.s0_m)).abs() < 1e-4,
            "width must be the measured interval"
        );
        assert!(
            (BAY_MIN_M..=BAY_MAX_M).contains(&bay.width_m),
            "bay width {} is outside {BAY_MIN_M}..={BAY_MAX_M}",
            bay.width_m
        );
        assert!(
            (bay.s0_m - cursor).abs() < 0.01,
            "bays must tile the interval"
        );
        cursor = bay.s1_m;
        assert_eq!(bay.tenant, 7, "the contract's 渝都书局 board must be used");
        assert_eq!(bay.section_id, "cz:zh:main-s");
    }
    assert!((cursor - 30.0).abs() < 0.01);
    assert_eq!(
        bays.iter().filter(|bay| bay.door).count(),
        1,
        "one tenancy opens one door"
    );
    assert_eq!(
        plan.doorways
            .iter()
            .filter(|door| door.lot_id == lot)
            .count(),
        1
    );
    assert_eq!(
        plan.bays
            .iter()
            .filter(|bay| bay.section_id == "cz:zh:main-s")
            .count(),
        bays.len()
    );
    assert!(plan.total_tris() > 200, "the kit emits real geometry");
    assert!(
        plan.batches
            .iter()
            .all(|batch| !batch.mesh.verts.is_empty()),
        "no empty batch is published"
    );
    // Every sign is a socket, never a collider.
    for sign in &plan.signs {
        assert!(sign.no_collision);
        assert!(
            !sign.surface.policy().collides,
            "{} collides",
            sign.surface.id()
        );
    }
}

#[test]
fn uphill_thresholds_step_with_the_pavement() {
    // 12 m at 5.8%: enough that a flat sill would bury the uphill bays.
    let mut doc = document(
        vec![section(
            "s:slope",
            None,
            None,
            0,
            vec![
                [600.0, 240.0, 0.0],
                [600.0, 240.35, 6.0],
                [600.0, 240.7, 12.0],
            ],
            Some(7.0),
        )],
        vec![frontage(
            "lot:slope",
            "s:slope",
            Side::Right,
            0.0,
            12.0,
            240.40,
        )],
        Vec::new(),
    );
    doc.frontages[0].clear_zone_m = 1.8;
    let plan = plan_shopfronts(&doc, &ShopOptions::default());
    assert!(plan.bays.len() >= 2, "expected a split row");
    let mut previous_sill = f32::MIN;
    for bay in &plan.bays {
        assert!(bay.slope > 0.0, "the row climbs");
        assert!(
            bay.sill_y_m >= bay.deck_high_m + PLINTH_STEP_MIN_M - 1e-3,
            "sill {} below the highest pavement {} in the bay",
            bay.sill_y_m,
            bay.deck_high_m
        );
        assert!(
            bay.plinth_high_m <= PLINTH_STEP_MAX_M + 1e-3,
            "a {} m plinth is a wall, not a step",
            bay.plinth_high_m
        );
        assert!(
            bay.sill_y_m >= previous_sill - 1e-3,
            "sills must not step downhill in an uphill row"
        );
        previous_sill = bay.sill_y_m;
    }
    let door = plan.doorways.first().expect("the lot has a door");
    assert!(
        door.step_m >= 0.0 && door.step_m <= DOOR_STEP_MAX_M,
        "{:?}",
        door
    );
    assert_eq!(door.contract_door_y_m, 240.40);
}

#[test]
fn plan_is_byte_stable_across_reload_and_frontage_order() {
    let document = StreetDocument::fixture().expect("fixture validates");
    let first = plan_shopfronts(&document, &ShopOptions::default());
    let second = plan_shopfronts(&document, &ShopOptions::default());
    assert_eq!(first.digest_sha256(), second.digest_sha256());

    let mut shuffled = document.clone();
    shuffled.frontages.reverse();
    shuffled.sections.reverse();
    let third = plan_shopfronts(&shuffled, &ShopOptions::default());
    assert_eq!(
        first.digest_sha256(),
        third.digest_sha256(),
        "a reload that reorders the document must rebuild the same row"
    );
    assert_eq!(first.bays.len(), third.bays.len());
}

#[test]
fn no_shop_under_an_elevated_deck() {
    // The fixture's 沧白路 deck at layer 3 sits above y = 219.4 m.
    let deck = WorldEnvelope {
        surface_id: "deck:cangbai-3".to_string(),
        polygon_xz: vec![
            [380.0, 368.0],
            [470.0, 358.0],
            [469.0, 345.0],
            [379.0, 355.0],
        ],
        y_min_m: 219.4,
        y_max_m: 221.4,
        purpose: EnvelopePurpose::Road,
    };
    let doc = document(
        vec![section(
            "s:under",
            None,
            None,
            0,
            vec![[385.0, 219.0, 368.0], [465.0, 219.0, 352.0]],
            Some(8.0),
        )],
        vec![frontage(
            "lot:under",
            "s:under",
            Side::Right,
            2.0,
            18.0,
            219.05,
        )],
        vec![deck],
    );
    let plan = plan_shopfronts(&doc, &ShopOptions::default());
    assert!(plan.bays.is_empty(), "no bay may sit under the deck");
    assert_eq!(
        plan.skip_count(SkipReason::UnderElevatedDeck),
        1,
        "{:?}",
        plan.skips
    );
    assert!(
        plan.skips
            .iter()
            .any(|skip| skip.detail.contains("headroom"))
    );
}

#[test]
fn bays_follow_their_frontage_station_not_the_nearest_xz() {
    // A decoy deck 1 m away and 4 m higher must not capture the bays.
    let decoy = section(
        "s:decoy",
        None,
        None,
        2,
        vec![[601.0, 244.0, 0.0], [601.0, 244.0, 20.0]],
        Some(7.0),
    );
    let doc = document(
        vec![
            section(
                "s:real",
                None,
                None,
                0,
                vec![[600.0, 240.0, 0.0], [600.0, 240.2, 20.0]],
                Some(7.0),
            ),
            decoy,
        ],
        vec![frontage(
            "lot:real",
            "s:real",
            Side::Right,
            1.0,
            19.0,
            240.1,
        )],
        Vec::new(),
    );
    let plan = plan_shopfronts(&doc, &ShopOptions::default());
    assert!(!plan.bays.is_empty());
    for bay in &plan.bays {
        assert_eq!(bay.section_id, "s:real");
        assert!(
            (240.0..=240.4).contains(&bay.sill_y_m),
            "sill {} came from another deck",
            bay.sill_y_m
        );
        let section = doc.section("s:real").unwrap();
        let point = front_point(
            section,
            bay.side,
            section.station0_m + (bay.s0_m + bay.s1_m) * 0.5,
        )
        .unwrap();
        assert!(
            (point.x - 603.44).abs() < 0.2,
            "front plane {} is not on its own section",
            point.x
        );
    }
    assert!(plan.bays.iter().all(|bay| bay.section_id != "s:decoy"));
}

#[test]
fn corner_lots_turn_instead_of_fighting() {
    let doc = document(
        vec![
            section(
                "s:a",
                None,
                Some("n:corner"),
                0,
                vec![[700.0, 240.0, 0.0], [700.0, 240.0, 10.0]],
                Some(7.0),
            ),
            section(
                "s:b",
                Some("n:corner"),
                None,
                0,
                vec![[700.0, 240.0, 10.0], [710.0, 240.0, 10.0]],
                Some(7.0),
            ),
        ],
        vec![
            frontage("lot:a-corner", "s:a", Side::Right, 2.0, 10.0, 240.02),
            frontage("lot:b-corner", "s:b", Side::Right, 0.0, 8.0, 240.02),
        ],
        Vec::new(),
    );
    let plan = plan_shopfronts(&doc, &ShopOptions::default());
    assert_eq!(plan.corners.len(), 1, "{:?}", plan.corners);
    let joint = &plan.corners[0];
    assert_eq!(joint.owner_lot, "lot:a-corner");
    assert_eq!(joint.neighbour_lot, "lot:b-corner");
    assert!(joint.turn_rad > 1.4, "the corner turns about 90 degrees");
    let owners = plan
        .bays
        .iter()
        .filter(|bay| bay.corner == CornerRole::Owner)
        .count();
    let neighbours = plan
        .bays
        .iter()
        .filter(|bay| bay.corner == CornerRole::Neighbour)
        .count();
    assert_eq!(owners, 1, "one lot owns the corner return");
    assert_eq!(neighbours, 1, "the neighbour stops short of it");
    assert!(plan.total_tris() > 0);
}

#[test]
fn four_recipes_appear_on_a_full_row() {
    let mut doc = document(
        vec![section(
            "s:row",
            None,
            None,
            0,
            vec![[800.0, 250.0, 0.0], [800.0, 250.0, 30.0]],
            Some(8.0),
        )],
        vec![frontage("lot:row", "s:row", Side::Right, 0.0, 30.0, 250.02)],
        Vec::new(),
    );
    doc.frontages[0].clear_zone_m = 1.8;
    let plan = plan_shopfronts(&doc, &ShopOptions::default());
    assert!(plan.bays.len() >= 5, "{:?}", plan.bays.len());
    assert!(
        plan.recipes().len() >= 4,
        "a 30 m row must show all four recipes, saw {:?}",
        plan.recipes()
    );
}

#[test]
fn inaccessible_frontages_are_skipped_with_a_reason() {
    let doc = document(
        vec![
            section(
                "s:narrow",
                None,
                None,
                0,
                vec![[900.0, 240.0, 0.0], [900.0, 240.0, 12.0]],
                Some(2.0),
            ),
            walk_section(
                "s:unmeasured",
                vec![[920.0, 240.0, 0.0], [920.0, 240.0, 12.0]],
                None,
            ),
            section(
                "s:lane",
                None,
                None,
                0,
                vec![[940.0, 240.0, 0.0], [940.0, 240.0, 12.0]],
                Some(8.0),
            ),
        ],
        vec![
            frontage("lot:narrow", "s:narrow", Side::Right, 1.0, 11.0, 240.02),
            frontage(
                "lot:unmeasured",
                "s:unmeasured",
                Side::Right,
                1.0,
                11.0,
                240.02,
            ),
            frontage("lot:empty", "s:lane", Side::Right, 5.0, 5.0, 240.02),
        ],
        Vec::new(),
    );
    let mut doc = doc;
    doc.sections[2].access = vec![Access::Drive];
    doc.sections[2].forward_lanes = 1;
    doc.sections[2].backward_lanes = 1;
    let plan = plan_shopfronts(&doc, &ShopOptions::default());
    assert_eq!(
        plan.skip_count(SkipReason::NoClearPath),
        1,
        "{:?}",
        plan.skips
    );
    assert_eq!(plan.skip_count(SkipReason::UnmeasuredWidth), 1);
    assert_eq!(plan.skip_count(SkipReason::EmptyInterval), 1);
    assert!(plan.bays.is_empty());
}

#[test]
fn pedestrian_band_and_sign_clearance_are_kept() {
    let document = StreetDocument::fixture().expect("fixture validates");
    let plan = plan_shopfronts(&document, &ShopOptions::default());
    for reservation in &plan.clear_paths {
        assert!(
            reservation.depth_m >= CLEAR_PATH_MIN_M - 1e-4,
            "{:?} is shallower than the plan asks",
            reservation
        );
        assert_eq!(reservation.polygon_xz.len(), 4);
    }
    for sign in &plan.signs {
        assert!(
            sign.min_clearance_m >= 2.4,
            "a board at {} m is a collision risk",
            sign.min_clearance_m
        );
        let half = sign.half_m;
        if sign.kind == SignKind::Blade {
            assert!(
                half[2] * 2.0 <= CLEAR_PATH_MIN_M,
                "blade projects into the path"
            );
        }
    }
    for bay in &plan.bays {
        assert!(
            bay.plinth_high_m <= PLINTH_STEP_MAX_M + 1e-3,
            "kick plate {} m high",
            bay.plinth_high_m
        );
    }
}

#[test]
fn obstacles_split_the_row_and_narrow_gaps_are_absorbed() {
    let features = vec![
        SiteFeature {
            kind: SiteFeatureKind::Entry,
            section_id: "s:split",
            side: Side::Right,
            s0_m: 9.0,
            s1_m: 10.2,
        },
        SiteFeature {
            kind: SiteFeatureKind::Pole,
            section_id: "s:split",
            side: Side::Right,
            s0_m: 3.0,
            s1_m: 3.3,
        },
    ];
    let doc = document(
        vec![section(
            "s:split",
            None,
            None,
            0,
            vec![[960.0, 240.0, 0.0], [960.0, 240.0, 24.0]],
            Some(8.0),
        )],
        vec![frontage(
            "lot:split",
            "s:split",
            Side::Right,
            0.0,
            24.0,
            240.02,
        )],
        Vec::new(),
    );
    let options = ShopOptions {
        features,
        ..ShopOptions::default()
    };
    let plan = plan_shopfronts(&doc, &options);
    assert!(!plan.bays.is_empty());
    for bay in &plan.bays {
        assert!(
            bay.s1_m <= 8.9 || bay.s0_m >= 10.3,
            "bay {:?} spans the building entry at 9.0..10.2",
            (bay.s0_m, bay.s1_m)
        );
    }
    // The 0.3 m pole does not delete a bay: it becomes a pier inside a run.
    assert!(
        plan.bays.iter().any(|bay| bay.s0_m < 3.0 && bay.s1_m > 3.3),
        "a narrow pole must be absorbed, not turn into a gap"
    );
}

#[test]
fn shopfront_plinths_ground_below_deck_and_signs_attach_flush() {
    let doc = document(
        vec![section(
            "s:slope-ground",
            None,
            None,
            0,
            vec![
                [600.0, 240.0, 0.0],
                [600.0, 240.6, 12.0],
                [600.0, 241.2, 24.0],
            ],
            Some(7.0),
        )],
        vec![frontage(
            "lot:slope-ground",
            "s:slope-ground",
            Side::Right,
            0.0,
            24.0,
            240.65,
        )],
        Vec::new(),
    );
    let plan = plan_shopfronts(&doc, &ShopOptions::default());
    assert!(!plan.bays.is_empty(), "sloped frontage must produce bays");
    let sec = doc.section("s:slope-ground").expect("section");

    // (a) Every bay's kick plate and piers reach at or below deck_low_m + 0.02
    // (and with PLINTH_SKIRT_DROP_M well below the lowest pavement edge).
    let kick_min_y = plan
        .batches
        .iter()
        .filter(|b| b.surface == ShopSurface::KICK_PLATE)
        .flat_map(|b| b.mesh.verts.iter().map(|v| v.pos[1]))
        .fold(f32::INFINITY, f32::min);
    let pier_min_y = plan
        .batches
        .iter()
        .filter(|b| b.surface == ShopSurface::PIER_STONE)
        .flat_map(|b| b.mesh.verts.iter().map(|v| v.pos[1]))
        .fold(f32::INFINITY, f32::min);
    let min_deck = plan
        .bays
        .iter()
        .map(|bay| bay.deck_low_m)
        .fold(f32::INFINITY, f32::min);
    assert!(
        kick_min_y <= min_deck - PLINTH_SKIRT_DROP_M + 0.02,
        "kick plate min_y {kick_min_y:.3} did not extend below deck {min_deck:.3}"
    );
    assert!(
        pier_min_y <= min_deck - PLINTH_SKIRT_DROP_M + 0.02,
        "pier min_y {pier_min_y:.3} did not extend below deck {min_deck:.3}"
    );

    // (b) Every sign band cabinet and blade-sign bracket reaches back
    // into or past the pier/wall plane (signed offset <= 0.02 m).
    let origin = front_point(sec, Side::Right, 0.0).expect("origin");
    let normal = outward_normal(sec, Side::Right, 0.0).expect("normal");
    let edge_min_z = plan
        .batches
        .iter()
        .filter(|b| b.surface == ShopSurface::SIGN_EDGE)
        .flat_map(|b| b.mesh.verts.iter())
        .map(|v| (Vec3::from(v.pos) - origin).dot(normal))
        .fold(f32::INFINITY, f32::min);
    assert!(
        edge_min_z <= 0.02,
        "sign cabinet rear {edge_min_z:.3} floats off the wall plane"
    );
    let bracket_min_z = plan
        .batches
        .iter()
        .filter(|b| b.surface == ShopSurface::MULLION)
        .flat_map(|b| b.mesh.verts.iter())
        .map(|v| (Vec3::from(v.pos) - origin).dot(normal))
        .fold(f32::INFINITY, f32::min);
    assert!(
        bracket_min_z <= 0.02,
        "mullion/bracket rear {bracket_min_z:.3} floats off the pier wall plane"
    );
    assert!(
        !plan.signs.is_empty(),
        "expected sign sockets to be emitted"
    );
    for sign in &plan.signs {
        assert!(sign.no_collision, "signs must never collide");
    }
}
