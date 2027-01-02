use super::*;

use super::*;

fn fixture() -> StreetDocument {
    StreetDocument::fixture().expect("the v0.2.12 contract fixture must validate")
}

fn expect_code(result: ContractResult<()>, code: ContractErrorCode) -> ContractError {
    match result {
        Ok(()) => panic!("expected {code:?}, but the document validated"),
        Err(error) => {
            assert_eq!(error.code, code, "wrong rejection: {error}");
            error
        }
    }
}

/// Do two centreline polylines cross in XZ?  A crossing without a shared
/// node is exactly what must *not* become a turn.
fn xz_crossing(a: &Section, b: &Section) -> bool {
    let segments = |section: &Section| {
        section
            .xyz_m
            .windows(2)
            .map(|pair| ([pair[0][0], pair[0][2]], [pair[1][0], pair[1][2]]))
            .collect::<Vec<_>>()
    };
    let cross = |p: [f32; 2], q: [f32; 2], r: [f32; 2]| {
        (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
    };
    segments(a).iter().any(|(p, q)| {
        segments(b).iter().any(|(r, s)| {
            cross(*r, *s, *p) * cross(*r, *s, *q) < 0.0
                && cross(*p, *q, *r) * cross(*p, *q, *s) < 0.0
        })
    })
}

#[test]
fn fixture_is_schema_v1_and_covers_every_acceptance_case() {
    let document = fixture();
    assert_eq!(document.schema, CQ_STREET_SCHEMA_VERSION);
    assert_eq!(document.frame, CQ_STREET_FRAME);
    // Curved road across a 128 m chunk seam: one parent, station continues.
    let seam = document
        .sections
        .iter()
        .filter(|section| section.parent == "cz:w:minzu")
        .collect::<Vec<_>>();
    assert_eq!(seam.len(), 2, "the curved road is clipped at the seam");
    assert!(
        seam.iter()
            .any(|section| section.xyz_m.iter().any(|point| point[0] == 384.0))
    );
    let mut ordered = seam.clone();
    ordered.sort_by(|a, b| a.station0_m.total_cmp(&b.station0_m));
    assert!(
        (ordered[1].station0_m - (ordered[0].station0_m + ordered[0].length_m())).abs()
            <= STATION_EPS_M,
        "station must resume across the seam"
    );
    // T-junction on a grade.
    let junction = document
        .junctions
        .iter()
        .find(|junction| junction.id == "cz:j:zhonghua")
        .expect("T-junction");
    assert_eq!(junction.approaches.len(), 3);
    assert!(
        junction
            .approaches
            .iter()
            .any(|approach| approach.stop_station_m.is_some())
    );
    // Parallel carriageway: two runs, one name.
    let divided = document
        .name_runs
        .iter()
        .filter(|run| run.name_id == "n:zourong")
        .count();
    assert_eq!(divided, 2, "a divided road is two runs of one name");
    // Pedestrian-only plaza edge and its plaza envelope.
    let plaza_edge = document.section("cz:plaza:edge").expect("plaza edge");
    assert_eq!(plaza_edge.access, vec![Access::Walk]);
    assert_eq!(plaza_edge.forward_lanes + plaza_edge.backward_lanes, 0);
    assert!(
        document
            .envelopes
            .iter()
            .any(|envelope| envelope.purpose == EnvelopePurpose::Plaza)
    );
    // Overpass above a differently named street, no junction between them.
    let deck = document.section("cz:cangbai:deck").expect("overpass deck");
    assert_eq!(deck.layer, 3);
    assert_ne!(
        deck.name_id,
        document.section("cz:minzu:seg2").unwrap().name_id
    );
    let under = document
        .section("cz:minzu:seg2")
        .expect("street under the deck");
    assert!(
        xz_crossing(deck, under),
        "the fixture must actually stack the deck over the street"
    );
    let clearance = (deck.xyz_m[1][1] - under.xyz_m[1][1]).abs();
    assert!(
        clearance > 5.0,
        "deck clearance {clearance} m is not a real overpass"
    );
    for junction in &document.junctions {
        let touches_deck = junction
            .approaches
            .iter()
            .any(|approach| approach.section_id == deck.id);
        assert!(
            !touches_deck,
            "the overpass must not be joined to the surface street"
        );
    }
    // Unnamed alley is valid and inherits nothing.
    let alley = document.section("cz:alley:unnamed").expect("alley");
    assert!(alley.name_id.is_none());
    assert!(alley.width_m.is_none(), "a missing width is not 0 m");
    // Bilingual storefront.
    let fronts = document
        .frontages
        .iter()
        .filter(|frontage| frontage.sign_name_id.is_some())
        .collect::<Vec<_>>();
    assert_eq!(fronts.len(), 1);
    let sign = document
        .name(fronts[0].sign_name_id.as_deref().unwrap())
        .unwrap();
    assert_eq!(sign.kind, NameKind::Shop);
    assert!(sign.zh.chars().any(|c| c as u32 > 0x2e80));
    assert!(sign.en.as_deref().unwrap().contains(' '));
}

#[test]
fn fixture_round_trips_through_the_canonical_bake() {
    let document = fixture();
    let baked = document.bake();
    let reparsed = StreetDocument::parse_validated(&baked).expect("bake is schema v1");
    assert_eq!(baked, reparsed.bake(), "bake must be a fixed point");
    let raw = StreetDocument::parse(CQ_STREET_FIXTURE).unwrap();
    assert_eq!(raw.bake(), baked, "raw fixture and baked form agree");
    // Round-trip through serde JSON, not just our parser.
    let value: serde_json::Value = serde_json::from_str(&baked).unwrap();
    let again: StreetDocument = serde_json::from_value(value).unwrap();
    assert_eq!(again.bake(), baked);
}

#[test]
fn bake_is_byte_identical_under_permuted_input_order() {
    let document = fixture();
    let baseline = document.bake();
    let mut permuted = document.clone();
    permuted.names.reverse();
    permuted.sections.reverse();
    permuted.junctions.reverse();
    permuted.frontages.reverse();
    permuted.name_runs.reverse();
    permuted.envelopes.reverse();
    permuted.coverage.crossing_ways.reverse();
    for section in &mut permuted.sections {
        section.access.reverse();
    }
    for junction in &mut permuted.junctions {
        junction.approaches.reverse();
        junction.allowed_turns.reverse();
    }
    for run in &mut permuted.name_runs {
        run.section_ids.reverse();
        run.levels.reverse();
    }
    // A producer may also start a coverage ring at a different vertex.
    if let Some((first, rest)) = permuted.coverage.polygon_xz.split_first() {
        let mut rotated = rest.to_vec();
        rotated.push(*first);
        permuted.coverage.polygon_xz = rotated;
    }
    permuted
        .validate()
        .expect("permutation is still a valid document");
    assert_eq!(permuted.bake(), baseline, "bake is order independent");
    // And it is stable across repeated bakes.
    assert_eq!(document.bake(), baseline);
}

#[test]
fn swapped_lat_lon_is_rejected() {
    let document = fixture();
    let mut swapped = document.clone();
    let section = swapped
        .sections
        .iter_mut()
        .find(|section| section.id == "cz:zh:side")
        .unwrap();
    for point in &mut section.xyz_m {
        // A projection bug that swaps axes puts latitude in x and longitude in z.
        *point = [29.559, point[1], 106.577];
    }
    let error = expect_code(swapped.validate(), ContractErrorCode::LooksLikeDegrees);
    assert!(error.detail.contains("degrees"), "{error}");

    // Longitude in x, latitude in z: still degrees, still rejected.
    let mut unprojected = document.clone();
    let section = unprojected
        .sections
        .iter_mut()
        .find(|section| section.id == "cz:alley:unnamed")
        .unwrap();
    for point in &mut section.xyz_m {
        *point = [106.577, point[1], 29.559];
    }
    let error = expect_code(unprojected.validate(), ContractErrorCode::LooksLikeDegrees);
    assert!(error.detail.contains("swapped lat/lon"), "{error}");

    // A metre value outside the authored world is not a coordinate either.
    let mut faraway = document.clone();
    faraway.sections[0].xyz_m[0] = [10_000.0, 210.0, 300.0];
    expect_code(faraway.validate(), ContractErrorCode::CoordinateOutOfWorld);
}

#[test]
fn overpass_joined_at_xz_is_rejected() {
    let document = fixture();
    let deck = document.section("cz:cangbai:deck").unwrap().clone();
    let street = document.section("cz:zh:main-n").unwrap().clone();
    assert_ne!(deck.layer, street.layer, "the fixture separates the decks");
    let mut joined = document.clone();
    let junction = joined
        .junctions
        .iter_mut()
        .find(|junction| junction.id == "cz:j:zhonghua")
        .unwrap();
    junction.approaches.push(Approach {
        id: "a:cangbai-deck".into(),
        section_id: deck.id.clone(),
        end: SectionEnd::End,
        movement_group: "upper-deck".into(),
        stop_station_m: None,
    });
    let error = expect_code(joined.validate(), ContractErrorCode::JunctionLevelMismatch);
    assert!(
        error.detail.contains("XZ crossing is not a turn"),
        "{error}"
    );
}

#[test]
fn negative_oneway_reversal_is_rejected() {
    let document = fixture();
    // A correct `oneway=-1` run travels to -> from and paints accordingly.
    let through = document.section("cz:jialing:through").unwrap();
    assert_eq!(through.oneway, Oneway::Backward);
    let (start, end) = through.travel_ends();
    assert_eq!(start, *through.xyz_m.last().unwrap());
    assert_eq!(end, through.xyz_m[0]);

    // A bake that reverses the point order to "normalize" `oneway=-1` and
    // re-tags the section forward without swapping the lane counts would
    // route traffic against the tag; it is rejected instead.
    let mut reversed = document.clone();
    let section = reversed
        .sections
        .iter_mut()
        .find(|section| section.id == "cz:jialing:through")
        .unwrap();
    section.xyz_m.reverse();
    section.oneway = Oneway::Forward;
    let error = expect_code(reversed.validate(), ContractErrorCode::OnewayLaneMismatch);
    assert!(error.detail.contains("backward lane"), "{error}");

    // Nor may a two-way street be silently narrowed by the same mistake.
    let mut narrowed = document.clone();
    let section = narrowed
        .sections
        .iter_mut()
        .find(|section| section.id == "cz:zh:main-s")
        .unwrap();
    section.oneway = Oneway::Backward;
    let error = expect_code(narrowed.validate(), ContractErrorCode::OnewayLaneMismatch);
    assert!(error.detail.contains("oneway=-1"), "{error}");
}

#[test]
fn through_way_lost_by_endpoint_filtering_is_rejected() {
    let document = fixture();
    let through = document.section("cz:jialing:through").unwrap();
    assert!(through.clipped);
    assert!(
        through
            .from
            .as_deref()
            .unwrap()
            .starts_with(BOUNDARY_PORT_PREFIX)
    );

    // Endpoint filtering keeps the way but labels its outdoor ends as nodes.
    let mut node_ports = document.clone();
    let section = node_ports
        .sections
        .iter_mut()
        .find(|section| section.id == "cz:jialing:through")
        .unwrap();
    section.from = Some("n:jialing:west".into());
    section.to = Some("n:jialing:east".into());
    expect_code(
        node_ports.validate(),
        ContractErrorCode::PortOutsideCoverage,
    );

    // The whole section dropped by the filter: the inventory still lists it.
    let mut dropped = document.clone();
    dropped
        .sections
        .retain(|section| section.id != "cz:jialing:through");
    dropped.name_runs.retain(|run| run.name_id != "n:jialing");
    let error = expect_code(
        dropped.validate(),
        ContractErrorCode::ThroughWayLostByEndpointFilter,
    );
    assert!(error.path.contains("cz:w:jialing"), "{error}");

    // And a kept crossing that forgets it was split at the polygon.
    let mut unflagged = document.clone();
    let section = unflagged
        .sections
        .iter_mut()
        .find(|section| section.id == "cz:jialing:through")
        .unwrap();
    section.clipped = false;
    expect_code(
        unflagged.validate(),
        ContractErrorCode::ThroughWayLostByEndpointFilter,
    );

    // Conversely, an interior run may not claim a boundary port it never had.
    let mut interior = document.clone();
    let section = interior
        .sections
        .iter_mut()
        .find(|section| section.id == "cz:minzu:seg1")
        .unwrap();
    section.clipped = true;
    expect_code(
        interior.validate(),
        ContractErrorCode::ClippedFlagWithoutBoundary,
    );
}

#[test]
fn consumer_invariants_hold_on_the_fixture() {
    let document = fixture();
    // Monotone stations and non-zero tangents on every section.
    for section in &document.sections {
        let stations = section.stations();
        for pair in stations.windows(2) {
            assert!(pair[1] > pair[0], "{} stations must increase", section.id);
            assert!(
                pair[1] - pair[0] >= MIN_SEGMENT_M,
                "{} has a zero-length segment",
                section.id
            );
        }
        let sample = section
            .sample(section.port_station(SectionEnd::End))
            .unwrap();
        assert!((length3(sample.tangent) - 1.0).abs() < 1e-4);
        assert!(length3(sample.side) > 0.5);
        assert!(length3(sample.normal) > 0.5);
        assert!(sample.xyz.iter().all(|value| value.is_finite()));
    }
    // Stop lines are upstream of their junction port.
    for junction in &document.junctions {
        for approach in &junction.approaches {
            let Some(stop) = approach.stop_station_m else {
                continue;
            };
            let section = document.section(&approach.section_id).unwrap();
            let port = section.port_station(approach.end);
            let upstream = match approach.end {
                SectionEnd::End => port - stop,
                SectionEnd::Start => stop - port,
            };
            assert!(upstream >= STOP_LINE_MIN_UPSTREAM_M, "{}", approach.id);
        }
    }
    // An empty frontage interval is a legal "no shop here".
    let empty = document
        .frontages
        .iter()
        .find(|frontage| frontage.is_empty())
        .expect("the fixture keeps an empty interval");
    assert_eq!(empty.s0_m, empty.s1_m);

    // Finite widths: NaN and 0 m are rejected, a missing width is accepted.
    let mut zero = document.clone();
    zero.sections
        .iter_mut()
        .find(|section| section.id == "cz:alley:unnamed")
        .unwrap()
        .width_m = Some(0.0);
    expect_code(zero.validate(), ContractErrorCode::WidthNotPositive);
    let mut nan = document.clone();
    nan.sections[0].width_m = Some(f32::NAN);
    expect_code(nan.validate(), ContractErrorCode::WidthNotFinite);

    // Same spelling on two disconnected streets is two runs, not one.
    let mut merged = document.clone();
    let nb = merged
        .name_runs
        .iter()
        .position(|run| run.name_id == "n:zourong")
        .unwrap();
    let mut merged_run = merged.name_runs[nb].clone();
    let other = merged
        .name_runs
        .iter()
        .filter(|run| run.name_id == "n:zourong")
        .find(|run| run.section_ids[0] != merged_run.section_ids[0])
        .unwrap()
        .clone();
    merged_run.section_ids.extend(other.section_ids);
    merged.name_runs.retain(|run| run.name_id != "n:zourong");
    merged.name_runs.push(merged_run.clone());
    expect_code(merged.validate(), ContractErrorCode::NameRunNotConnected);

    // An unnamed alley may not be swallowed by a neighbouring name run.
    let mut inherited = document.clone();
    inherited.name_runs[0]
        .section_ids
        .push("cz:alley:unnamed".into());
    expect_code(
        inherited.validate(),
        ContractErrorCode::NameRunUnnamedSection,
    );

    // A stop line downstream of the crossing is rejected.
    let mut late = document.clone();
    let junction = late
        .junctions
        .iter_mut()
        .find(|junction| junction.id == "cz:j:zhonghua")
        .unwrap();
    let approach = junction
        .approaches
        .iter_mut()
        .find(|approach| approach.stop_station_m.is_some())
        .unwrap();
    approach.stop_station_m = Some(approach.stop_station_m.unwrap() + 20.0);
    expect_code(late.validate(), ContractErrorCode::StopLineNotUpstream);
}

#[test]
fn schema_digest_matches_the_serialized_field_inventory() {
    let document = fixture();
    let sample = document
        .section("cz:minzu:seg1")
        .unwrap()
        .sample(0.0)
        .unwrap();
    let values: Vec<(&str, serde_json::Value)> = vec![
        ("StreetDocument", serde_json::to_value(&document).unwrap()),
        (
            "Coverage",
            serde_json::to_value(&document.coverage).unwrap(),
        ),
        (
            "NameEntry",
            serde_json::to_value(&document.names[0]).unwrap(),
        ),
        (
            "Section",
            serde_json::to_value(&document.sections[0]).unwrap(),
        ),
        ("SectionSample", serde_json::to_value(&sample).unwrap()),
        (
            "Junction",
            serde_json::to_value(&document.junctions[0]).unwrap(),
        ),
        (
            "Approach",
            serde_json::to_value(&document.junctions[0].approaches[0]).unwrap(),
        ),
        (
            "Turn",
            serde_json::to_value(&document.junctions[0].allowed_turns[0]).unwrap(),
        ),
        (
            "Frontage",
            serde_json::to_value(&document.frontages[0]).unwrap(),
        ),
        (
            "NameRun",
            serde_json::to_value(&document.name_runs[0]).unwrap(),
        ),
        (
            "WorldEnvelope",
            serde_json::to_value(&document.envelopes[0]).unwrap(),
        ),
        (
            "Crossing",
            serde_json::to_value(Crossing {
                node_id: "n1".to_string(),
                x_m: 0.0,
                z_m: 0.0,
                section_id: document.sections[0].id.clone(),
                station_m: 0.0,
                kind: "zebra".to_string(),
                way_id: "w1".to_string(),
            })
            .unwrap(),
        ),
        (
            "DataGap",
            serde_json::to_value(DataGap {
                id: "osm_crossing_nodes".to_string(),
                status: "absent".to_string(),
                detail: "no node elements".to_string(),
            })
            .unwrap(),
        ),
    ];
    for (type_name, value) in values {
        let mut actual = value
            .as_object()
            .expect("schema types serialize as objects")
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        actual.sort();
        let declared = SCHEMA_V1_FIELDS
            .iter()
            .find(|(name, _)| *name == type_name)
            .map(|(_, fields)| {
                let mut fields = fields
                    .iter()
                    .map(|field| field.to_string())
                    .collect::<Vec<_>>();
                fields.sort();
                fields
            })
            .unwrap_or_else(|| panic!("{type_name} is missing from SCHEMA_V1_FIELDS"));
        assert_eq!(actual, declared, "{type_name} field inventory drifted");
    }
    assert_eq!(schema_digest().len(), 16);
    assert_eq!(
        schema_digest(),
        "d8a6be0c6cdd0f43",
        "schema v1 field inventory changed: the crossing and data-gap fields are additive \
             (serde defaults), so a v1 document without them still parses; bump the schema \
             version before changing a required field"
    );
    assert_eq!(
        StreetDocument::fixture_sha256(),
        "73ce92f334c15c7984edcb81fd1e6fd38ef5f1db28fde9161b6779e0bbfddcb3",
        "the shared fixture changed: version it, notify wave-1 branches and regenerate once"
    );
    assert_eq!(StreetDocument::fixture_sha256().len(), 64);
}

/// P0E: the contract keeps its authored material names and resolves them to
/// the Wave-0 ground sets (and their manifest tile metres).
#[test]
fn ground_materials_resolve_to_wave0_sets() {
    assert_eq!(ground_family_for_material("asphalt"), Some("asphalt_fine"));
    assert_eq!(
        ground_family_for_material("foot"),
        Some("granite_pavers_running_bond")
    );
    assert_eq!(
        ground_family_for_material("stairs"),
        Some("granite_pavers_running_bond")
    );
    assert_eq!(ground_family_for_material("patch"), Some("asphalt_coarse"));
    assert_eq!(ground_family_for_material("curb"), Some("curb_granite"));
    assert_eq!(
        ground_family_for_material("granite_slabs"),
        Some("granite_slabs")
    );
    assert_eq!(ground_family_for_material("nonsense"), None);
    assert_eq!(ground_family_tile_m("asphalt_fine"), Some(2.4));
    assert_eq!(
        ground_family_tile_m("granite_pavers_running_bond"),
        Some(2.4)
    );
    assert_eq!(ground_family_tile_m("curb_granite"), Some(2.0));
    assert_eq!(ground_family_tile_m("tactile_yellow"), Some(0.6));
    assert_eq!(ground_family_tile_m("nonsense"), None);
    assert_eq!(
        ground_family_dir("granite_slabs"),
        "assets/textures/ground/granite_slabs"
    );
    let document = fixture();
    for section in &document.sections {
        let family = section.ground_material_family();
        assert!(
            ground_family_tile_m(family).is_some(),
            "{} resolves to an unregistered ground set {family}",
            section.id
        );
        assert!((section.ground_tile_m() - ground_family_tile_m(family).unwrap()).abs() < 1e-6);
    }
    // Every ground set the contract names exists in the checked-in bake.
    for family in [
        GROUND_ASPHALT_FAMILY,
        GROUND_PATCH_FAMILY,
        GROUND_PAVING_FAMILY,
        GROUND_CURB_FAMILY,
        "granite_pavers_herringbone",
        "granite_slabs",
        "concrete_pavers",
        "brick_herringbone",
        "tactile_yellow",
        "terrazzo_interior",
        "soil_mulch",
        "roof_gravel",
    ] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../")
            .join(ground_family_dir(family))
            .join("albedo.jpg");
        assert!(path.exists(), "ground set {family} missing at {path:?}");
    }
}
