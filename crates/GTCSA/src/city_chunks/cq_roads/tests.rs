use super::*;

use super::super::cq_street_contract::WidthSource;
use super::*;

fn fixture() -> StreetDocument {
    StreetDocument::fixture().expect("the v0.2.12 contract fixture must validate")
}

fn network_of(document: &StreetDocument) -> RoadNetwork {
    build_network(document, &RoadTuning::default()).expect("the fixture must mesh")
}

fn index_of(meshes: &[&CpuMesh]) -> SurfaceIndex {
    let mut vertices: Vec<Vec3> = Vec::new();
    let mut triangles: Vec<[usize; 3]> = Vec::new();
    for mesh in meshes {
        let base = vertices.len();
        for vertex in &mesh.verts {
            vertices.push(Vec3::from_array(vertex.pos));
        }
        for chunk in mesh.indices.chunks_exact(3) {
            triangles.push([
                base + chunk[0] as usize,
                base + chunk[1] as usize,
                base + chunk[2] as usize,
            ]);
        }
    }
    SurfaceIndex::new(&vertices, &triangles)
}

fn support_index(network: &RoadNetwork) -> SurfaceIndex {
    let mut vertices = Vec::new();
    for vertex in &network.support.vertices {
        vertices.push(Vec3::from_array(*vertex));
    }
    let triangles: Vec<[usize; 3]> = network
        .support
        .triangles
        .iter()
        .map(|tri| [tri[0] as usize, tri[1] as usize, tri[2] as usize])
        .collect();
    SurfaceIndex::new(&vertices, &triangles)
}

fn drivable_sections(document: &StreetDocument) -> Vec<&Section> {
    document
        .sections
        .iter()
        .filter(|section| section.access.contains(&Access::Drive))
        .collect()
}

#[test]
fn station_plan_keeps_the_step_and_chord_bounds() {
    let document = fixture();
    let tuning = RoadTuning::default();
    for section in &document.sections {
        let plan = plan_stations(section, &tuning).expect("fixture sections plan");
        assert!(
            plan.max_step_m <= tuning.max_step_m + 1e-3,
            "{} uses a {:.3} m step",
            section.id,
            plan.max_step_m
        );
        // Every authored shape point survives as a station.
        for vertex in section.stations() {
            assert!(
                plan.stations
                    .iter()
                    .any(|station| (station - vertex).abs() <= 1e-3),
                "{} dropped the shape point at station {vertex:.3}",
                section.id
            );
        }
        for span in 0..plan.stations.len() - 1 {
            let (s0, s1) = (plan.stations[span], plan.stations[span + 1]);
            let a = section.sample(s0).expect("in range");
            let b = section.sample(s1).expect("in range");
            let mid = section.sample((s0 + s1) * 0.5).expect("in range");
            let chord = (Vec3::from_array(a.xyz) + Vec3::from_array(b.xyz)) * 0.5;
            let error = Vec3::from_array(mid.xyz).distance(chord);
            assert!(
                error <= tuning.chord_error_m + 1e-3,
                "{} chord error {error:.3} m at station {s0:.2}",
                section.id
            );
        }
    }
}

#[test]
fn chunk_seams_share_one_vertex_and_agree_within_two_centimetres() {
    let document = fixture();
    let network = network_of(&document);
    // Consecutive ownership runs of one section must touch, not overlap.
    for section in &document.sections {
        let mut runs: Vec<&ChunkPiece> = network
            .ownership
            .iter()
            .filter(|piece| piece.section_id == section.id)
            .collect();
        runs.sort_by(|a, b| a.station_span_m.0.total_cmp(&b.station_span_m.0));
        for pair in runs.windows(2) {
            assert!(
                (pair[0].station_span_m.1 - pair[1].station_span_m.0).abs() <= 1e-3,
                "{} chunk {} ends at {:.3} but {} starts at {:.3}",
                section.id,
                format_args!("{:?}", pair[0].chunk),
                pair[0].station_span_m.1,
                format_args!("{:?}", pair[1].chunk),
                pair[1].station_span_m.0
            );
        }
    }
    // 民族路 crosses the x = 384 m seam (chunk 2 -> chunk 3).
    let minzu: Vec<&ChunkPiece> = network
        .ownership
        .iter()
        .filter(|piece| piece.parent == "cz:w:minzu")
        .collect();
    assert!(minzu.len() >= 2, "民族路 must own spans in two chunks");
    let chunks: Vec<i32> = minzu.iter().map(|piece| piece.chunk.0).collect();
    assert!(
        chunks.contains(&2) && chunks.contains(&3),
        "expected chunks 2 and 3, got {chunks:?}"
    );
    let asphalt = index_of(&[&network.asphalt]);
    let west = asphalt.height_at(383.7, 336.0).expect("west of the seam");
    let east = asphalt.height_at(384.3, 336.0).expect("east of the seam");
    assert!(
        (west - east).abs() <= SEAM_TOLERANCE_M,
        "seam step {:.4} m exceeds {SEAM_TOLERANCE_M} m",
        (west - east).abs()
    );
}

#[test]
fn wheel_and_foot_contact_stays_within_five_centimetres() {
    let document = fixture();
    let network = network_of(&document);
    let render = index_of(&[
        &network.asphalt,
        &network.gutters,
        &network.pavement,
        &network.caps,
    ]);
    let support = support_index(&network);
    let mut probes = 0usize;
    for section in drivable_sections(&document) {
        let half = carriageway_width(section) * 0.5;
        let gutter = GUTTER_WIDTH_M.min((half * 0.35).max(0.1));
        let usable = (half - gutter).max(0.2);
        let walk = RoadTuning::default().walk_width_m;
        let sidewalks = [
            half + CURB_WIDTH_M + walk * 0.5,
            -(half + CURB_WIDTH_M + walk * 0.5),
        ];
        let plan = plan_stations(section, &RoadTuning::default()).expect("plans");
        // Stations swallowed by a junction cap are owned by the cap, so the
        // ribbon is not expected there (that is the trim working).
        let trimmed: Vec<f32> = document
            .junctions
            .iter()
            .flat_map(|junction| junction.approaches.iter())
            .filter(|approach| approach.section_id == section.id)
            .map(|approach| section.port_station(approach.end))
            .collect();
        for station in &plan.stations {
            let near_trim = trimmed.iter().any(|port| (port - station).abs() < 12.0);
            let sample = section.sample(*station).expect("in range");
            let base = Vec3::from_array(sample.xyz);
            let side = Vec3::from_array(sample.side);
            for lateral in [0.0, usable * 0.5, -usable * 0.5, sidewalks[0], sidewalks[1]] {
                let point = base + side * lateral;
                let render_y = render
                    .height_near(point.x, point.z, base.y + 0.2)
                    .unwrap_or_else(|| panic!("{} has a hole at {point:?}", section.id));
                let support_y = support
                    .height_near(point.x, point.z, base.y + 0.2)
                    .unwrap_or_else(|| panic!("{} has no support at {point:?}", section.id));
                // The deck is the sampled grade plus the crown: nothing is
                // lifted off the samples (no legacy 10 cm float).
                if lateral.abs() <= usable + 1e-3 && !near_trim {
                    let expected = base.y + crown_rise(lateral, usable);
                    assert!(
                        (render_y - expected).abs() <= 0.03,
                        "{} deck floats {:.3} m off the sample at station {station:.2}",
                        section.id,
                        render_y - expected
                    );
                }
                assert!(
                    (render_y - support_y).abs() <= CONTACT_TOLERANCE_M,
                    "{} contact gap {:.3} m at station {station:.2}, lateral {lateral:.2}",
                    section.id,
                    (render_y - support_y).abs()
                );
                probes += 1;
            }
        }
    }
    assert!(probes > 100, "the contact sweep must actually probe");
    assert!(
        !network.stats.support_exact || network.stats.support_deviation_m == 0.0,
        "an exact support reports no deviation"
    );
}

#[test]
fn carriageways_stay_out_of_the_pedestrian_plaza() {
    let document = fixture();
    let network = network_of(&document);
    assert!(
        network.exclusions.is_empty(),
        "the fixture keeps its plaza clear: {:?}",
        network.exclusions
    );
    // A synthetic drive way straight through the plaza must be dropped.
    let mut modified = fixture();
    modified.sections.push(Section {
        id: "test:plaza-crossing".to_string(),
        parent: "test:w:plaza-crossing".to_string(),
        from: None,
        to: None,
        surface_id: "ground:test:plaza".to_string(),
        layer: 0,
        access: vec![Access::Walk, Access::Drive],
        xyz_m: vec![
            [280.0, 249.2, 700.0],
            [350.0, 249.2, 700.0],
            [430.0, 249.2, 700.0],
        ],
        station0_m: 0.0,
        width_m: Some(7.0),
        width_source: WidthSource::Tagged,
        material: "asphalt".to_string(),
        forward_lanes: 1,
        backward_lanes: 1,
        oneway: Oneway::TwoWay,
        name_id: None,
        clipped: false,
    });
    let crossed = network_of(&modified);
    assert!(
        !crossed.exclusions.is_empty(),
        "a carriageway through the plaza must be excluded"
    );
    assert!(
        crossed
            .exclusions
            .iter()
            .all(|exclusion| exclusion.section_id == "test:plaza-crossing")
    );
    let asphalt = index_of(&[&crossed.asphalt, &crossed.gutters]);
    assert!(
        asphalt.height_at(350.0, 700.0).is_none(),
        "the plaza centre must stay free of carriageway"
    );
}

#[test]
fn junction_caps_close_once_without_self_intersection() {
    let document = fixture();
    let network = network_of(&document);
    assert!(!network.junctions.is_empty(), "the fixture has a junction");
    let asphalt = index_of(&[&network.asphalt, &network.gutters]);
    for cap in &network.junctions {
        assert!(cap.closed, "{} has an open mouth", cap.junction_id);
        assert_eq!(
            cap.mouths.len(),
            3,
            "{} has three approaches",
            cap.junction_id
        );
        assert!(
            cap.curb_return_quads > 0,
            "{} must carry the sidewalk around its corners",
            cap.junction_id
        );
        assert!(cap.area_m2 > 1.0, "{} is degenerate", cap.junction_id);
        let ring: Vec<Vec2> = cap.ring_xz.iter().copied().map(Vec2::from_array).collect();
        assert!(ring.len() >= 3);
        // Convex: every consecutive turn has the same sign.
        let mut sign = 0.0f32;
        for index in 0..ring.len() {
            let a = ring[index];
            let b = ring[(index + 1) % ring.len()];
            let c = ring[(index + 2) % ring.len()];
            let cross = (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x);
            if cross.abs() > 1e-4 {
                if sign == 0.0 {
                    sign = cross.signum();
                } else {
                    assert_eq!(
                        sign,
                        cross.signum(),
                        "{} ring is not convex at {index}",
                        cap.junction_id
                    );
                }
            }
        }
        for mouth in &cap.mouths {
            for point in [mouth.left, mouth.right] {
                let target = Vec2::new(point[0], point[2]);
                assert!(
                    ring.iter().any(|vertex| vertex.distance(target) <= 1e-3),
                    "{} mouth {} is not a ring vertex",
                    cap.junction_id,
                    mouth.approach_id
                );
            }
        }
        let centre = ring.iter().fold(Vec2::ZERO, |sum, point| sum + *point) / ring.len() as f32;
        if !cap.graded {
            assert!(
                asphalt.height_at(centre.x, centre.y).is_none(),
                "{} is covered by a ribbon as well as a cap",
                cap.junction_id
            );
        }
    }
}

#[test]
fn oneway_is_never_violated_and_turns_are_permitted_only() {
    let document = fixture();
    let network = network_of(&document);
    for lane in &network.lanes {
        assert_eq!(
            oneway_violation(&document, lane),
            None,
            "illegal lane direction"
        );
    }
    for section in drivable_sections(&document) {
        let forward = network
            .lanes
            .iter()
            .filter(|lane| {
                lane.section_id == section.id && lane.direction == LaneDirection::Forward
            })
            .count();
        let backward = network
            .lanes
            .iter()
            .filter(|lane| {
                lane.section_id == section.id && lane.direction == LaneDirection::Backward
            })
            .count();
        assert_eq!(
            forward,
            usize::from(section.forward_lanes),
            "{}",
            section.id
        );
        assert_eq!(
            backward,
            usize::from(section.backward_lanes),
            "{}",
            section.id
        );
    }
    // oneway=-1: 嘉陵江滨江路 keeps a single lane running to -> from.
    let jialing: Vec<&DirectedLane> = network
        .lanes
        .iter()
        .filter(|lane| lane.section_id == "cz:jialing:through")
        .collect();
    assert_eq!(jialing.len(), 1, "oneway=-1 has one lane");
    assert_eq!(jialing[0].direction, LaneDirection::Backward);
    let start = Vec3::from_array(jialing[0].points[0]);
    assert!(
        start.z > 560.0,
        "a -1 way must start at its `to` end, got {start:?}"
    );
    // Every link is backed by a permitted turn on one level.
    for link in &network.lane_links {
        let junction = document
            .junctions
            .iter()
            .find(|junction| junction.id == link.junction_id)
            .expect("link names a junction");
        assert!(
            junction
                .allowed_turns
                .iter()
                .any(|turn| turn.from == link.from_approach && turn.to == link.to_approach),
            "{:?} is not a permitted turn",
            link
        );
        let from = network
            .lanes
            .iter()
            .find(|lane| lane.id == link.from_lane)
            .expect("from lane");
        let to = network
            .lanes
            .iter()
            .find(|lane| lane.id == link.to_lane)
            .expect("to lane");
        assert_eq!(from.layer, junction.layer);
        assert_eq!(to.layer, junction.layer);
    }
    // No movement exists across the overpass: no link touches the deck.
    assert!(
        network
            .lane_links
            .iter()
            .all(|link| !link.from_lane.contains("cangbai") && !link.to_lane.contains("cangbai")),
        "a deck must not be joined to a ground junction"
    );
}

#[test]
fn negative_coordinates_own_their_own_chunk() {
    assert_eq!(chunk_of(0.0, 0.0), (0, 0));
    assert_eq!(chunk_of(127.999, 0.0), (0, 0));
    assert_eq!(chunk_of(128.0, 0.0), (1, 0));
    assert_eq!(chunk_of(-0.001, -0.001), (-1, -1));
    assert_eq!(chunk_of(-128.0, -200.0), (-1, -2));
    let section = Section {
        id: "test:negative".to_string(),
        parent: "test:w:negative".to_string(),
        from: None,
        to: None,
        surface_id: "ground:test:negative".to_string(),
        layer: 0,
        access: vec![Access::Walk, Access::Drive],
        xyz_m: vec![
            [-200.0, 200.0, -150.0],
            [-64.0, 200.4, -140.0],
            [20.0, 200.8, -130.0],
        ],
        station0_m: 0.0,
        width_m: Some(7.0),
        width_source: WidthSource::Tagged,
        material: "asphalt".to_string(),
        forward_lanes: 1,
        backward_lanes: 1,
        oneway: Oneway::TwoWay,
        name_id: None,
        clipped: false,
    };
    let surfaces = build_section(&section, &RoadTuning::default()).expect("meshes");
    assert!(
        surfaces
            .span_chunks
            .iter()
            .all(|chunk| chunk.0 < 0 || chunk.1 < 0)
    );
    // Every chunk crossing is a real station, so no span straddles a seam.
    for span in 0..surfaces.plan.stations.len() - 1 {
        let (s0, s1) = (
            surfaces.plan.stations[span],
            surfaces.plan.stations[span + 1],
        );
        let quarter = section.sample(s0 + (s1 - s0) * 0.25).expect("in range");
        let three_quarters = section.sample(s0 + (s1 - s0) * 0.75).expect("in range");
        assert_eq!(
            chunk_of(quarter.xyz[0], quarter.xyz[2]),
            chunk_of(three_quarters.xyz[0], three_quarters.xyz[2]),
            "span {span} straddles a chunk seam",
        );
    }
}

#[test]
fn asphalt_is_a_material_with_patches_and_gutters() {
    assert!(
        !ASPHALT.lane_lines_in_albedo,
        "lane lines must follow the lane geometry, not the albedo"
    );
    assert!(
        (ASPHALT.tile_m - 2.4).abs() < 1e-6,
        "asphalt_fine tiles every 2.4 m (manifest tile_metres)"
    );
    assert!(ASPHALT.tile_m <= 2.5, "aggregate must read at metre scale");
    assert!(ASPHALT.aggregate_m < ASPHALT.tile_m);
    let document = fixture();
    let network = network_of(&document);
    assert!(network.stats.patch_tris > 0, "worn asphalt carries patches");
    assert!(network.stats.gutter_tris > 0, "kerbs need gutters");
    assert!(network.stats.curb_tris > 0);
    // Every patch rides on its own deck, not on whatever triangle happens to
    // be below it: the check is per section, so a deck above a street cannot
    // donate its height.
    let mut patch_pieces = 0usize;
    for section in &document.sections {
        let surfaces = build_section(section, &RoadTuning::default()).expect("meshes");
        let asphalt: Vec<SurfacePiece> = surfaces
            .pieces
            .iter()
            .filter(|piece| piece.class == SurfaceClass::Asphalt)
            .cloned()
            .collect();
        let patches: Vec<SurfacePiece> = surfaces
            .pieces
            .iter()
            .filter(|piece| piece.class == SurfaceClass::Patch)
            .cloned()
            .collect();
        if patches.is_empty() || asphalt.is_empty() {
            continue;
        }
        patch_pieces += patches.len();
        let deck = SurfaceIndex::from_pieces(&asphalt);
        for patch in &patches {
            for vertex in &patch.verts {
                let point = Vec3::from_array(vertex.pos);
                let surface = deck
                    .height_at(point.x, point.z)
                    .expect("a patch sits on its own deck");
                let lift = point.y - surface;
                assert!(
                    (-0.003..=0.012).contains(&lift),
                    "{} patch lift {lift:.4} m is not a millimetre-scale repair",
                    section.id
                );
            }
        }
    }
    assert!(patch_pieces > 0, "the fixture must carry repair patches");
    // The crown is real geometry: the centre is above the lane edge.
    let centre = document.section("cz:zh:main-s").expect("main-s");
    let sample = centre.sample(30.0).expect("in range");
    let plan = plan_stations(centre, &RoadTuning::default()).expect("plans");
    let half = carriageway_width(centre) * 0.5;
    let gutter = GUTTER_WIDTH_M.min((half * 0.35).max(0.1));
    let edge = half - gutter;
    let left = sample.xyz[1] + crown_rise(-edge, edge);
    let middle = sample.xyz[1] + crown_rise(0.0, edge);
    assert!(middle > left + 0.03, "the dry crown must be visible");
    assert!(plan.max_step_m > 0.0);
}

#[test]
fn network_is_deterministic() {
    let document = fixture();
    let first = network_of(&document);
    let second = network_of(&document);
    for (a, b) in [
        (&first.asphalt, &second.asphalt),
        (&first.gutters, &second.gutters),
        (&first.pavement, &second.pavement),
        (&first.curb, &second.curb),
        (&first.patches, &second.patches),
        (&first.caps, &second.caps),
    ] {
        assert_eq!(a.indices, b.indices);
        assert_eq!(a.verts.len(), b.verts.len());
        for (va, vb) in a.verts.iter().zip(&b.verts) {
            assert_eq!(va.pos, vb.pos);
            assert_eq!(va.uv, vb.uv);
        }
    }
    assert_eq!(first.ownership.len(), second.ownership.len());
    assert_eq!(first.lanes.len(), second.lanes.len());
    assert_eq!(first.lane_links.len(), second.lane_links.len());
}

#[test]
fn tight_turns_bevel_instead_of_spiking() {
    let section = Section {
        id: "test:elbow".to_string(),
        parent: "test:w:elbow".to_string(),
        from: None,
        to: None,
        surface_id: "ground:test:elbow".to_string(),
        layer: 0,
        access: vec![Access::Walk, Access::Drive],
        // A switchback: 171 degrees of turn, far past the miter limit.
        xyz_m: vec![[0.0, 200.0, 0.0], [0.0, 200.0, 40.0], [8.0, 200.0, 4.0]],
        station0_m: 0.0,
        width_m: Some(7.0),
        width_source: WidthSource::Tagged,
        material: "asphalt".to_string(),
        forward_lanes: 1,
        backward_lanes: 1,
        oneway: Oneway::TwoWay,
        name_id: None,
        clipped: false,
    };
    let surfaces = build_section(&section, &RoadTuning::default()).expect("meshes");
    assert!(
        surfaces.bevels > 0,
        "a switchback must bevel rather than spike"
    );
    let half = 3.5;
    let reach = half + CURB_WIDTH_M + WALK_WIDTH_M + 0.05;
    let polyline = [
        Vec2::new(0.0, 0.0),
        Vec2::new(0.0, 40.0),
        Vec2::new(8.0, 4.0),
    ];
    for piece in &surfaces.pieces {
        for vertex in &piece.verts {
            let point = Vec2::new(vertex.pos[0], vertex.pos[2]);
            let distance = polyline
                .windows(2)
                .map(|pair| {
                    let a = Vec3::new(pair[0].x, 0.0, pair[0].y);
                    let b = Vec3::new(pair[1].x, 0.0, pair[1].y);
                    point_segment_distance(Vec3::new(point.x, 0.0, point.y), a, b)
                })
                .fold(f32::INFINITY, f32::min);
            assert!(
                distance <= reach,
                "{} spikes {distance:.2} m from the centreline (limit {reach:.2} m)",
                section.id
            );
        }
    }
}

#[test]
fn support_simplification_is_accepted_only_when_verified() {
    let straight = Section {
        id: "test:straight".to_string(),
        parent: "test:w:straight".to_string(),
        from: None,
        to: None,
        surface_id: "ground:test:straight".to_string(),
        layer: 0,
        access: vec![Access::Walk, Access::Drive],
        xyz_m: vec![[0.0, 200.0, 0.0], [120.0, 200.0, 0.0]],
        station0_m: 0.0,
        width_m: Some(7.0),
        width_source: WidthSource::Tagged,
        material: "asphalt".to_string(),
        forward_lanes: 1,
        backward_lanes: 1,
        oneway: Oneway::TwoWay,
        name_id: None,
        clipped: false,
    };
    let tuning = RoadTuning::default();
    let exact = build_section(&straight, &tuning).expect("meshes");
    let simplified = build_section(
        &straight,
        &RoadTuning {
            decimate_chord_m: PHYSICS_TOLERANCE_M * 0.5,
            ..tuning
        },
    )
    .expect("meshes");
    assert!(
        simplified.plan.stations.len() < exact.plan.stations.len(),
        "a straight run must lose stations"
    );
    // Both ends survive, so the simplified support still meets the ribbon.
    assert_eq!(
        simplified.plan.stations.first(),
        exact.plan.stations.first()
    );
    assert_eq!(simplified.plan.stations.last(), exact.plan.stations.last());
    let render = SurfaceIndex::from_pieces(&exact.pieces);
    let coarse = SurfaceIndex::from_pieces(&simplified.pieces);
    let probes: Vec<[f32; 3]> = exact
        .pieces
        .iter()
        .flat_map(|piece| piece.verts.iter().map(|vertex| vertex.pos))
        .collect();
    let (deviation, uncovered) = render.deviation(&coarse, &probes);
    assert_eq!(uncovered, 0, "a simplified support may not leave holes");
    assert!(
        deviation <= PHYSICS_TOLERANCE_M,
        "deviation {deviation:.4} m exceeds the physics tolerance"
    );
    // A bend is never simplified away: its authored vertex is preserved.
    let bend = Section {
        id: "test:bend".to_string(),
        parent: "test:w:bend".to_string(),
        xyz_m: vec![[0.0, 200.0, 0.0], [60.0, 200.0, 0.0], [60.0, 200.0, 60.0]],
        ..straight.clone()
    };
    let render_bend = build_section(&bend, &tuning).expect("meshes");
    let coarse_bend = build_section(
        &bend,
        &RoadTuning {
            decimate_chord_m: PHYSICS_TOLERANCE_M * 0.5,
            ..tuning
        },
    )
    .expect("meshes");
    let authored = bend.stations();
    for station in authored {
        assert!(
            coarse_bend
                .plan
                .stations
                .iter()
                .any(|candidate| (candidate - station).abs() <= 1e-3),
            "the bend at station {station:.2} was simplified away"
        );
    }
    assert!(coarse_bend.plan.stations.len() < render_bend.plan.stations.len());
}

// -----------------------------------------------------------------
// Matched evidence captures (driver / pedestrian eye height).
// `cargo test -p GTCSA capture_roads_evidence -- --ignored --nocapture`
// -----------------------------------------------------------------

struct Camera {
    eye: Vec3,
    target: Vec3,
    width: usize,
    height: usize,
}

fn rasterize(triangles: &[(Vec3, Vec3, Vec3, [f32; 3])], camera: &Camera, path: &std::path::Path) {
    let forward = (camera.target - camera.eye).normalize_or_zero();
    let right = forward.cross(Vec3::Y).normalize_or_zero();
    let up = right.cross(forward);
    let focal = camera.height as f32 * 1.15;
    let mut colour = vec![0.0f32; camera.width * camera.height * 3];
    let mut depth = vec![f32::INFINITY; camera.width * camera.height];
    // Sky gradient.
    for y in 0..camera.height {
        let t = y as f32 / camera.height as f32;
        for x in 0..camera.width {
            let index = (y * camera.width + x) * 3;
            colour[index] = 0.72 - 0.18 * t;
            colour[index + 1] = 0.78 - 0.14 * t;
            colour[index + 2] = 0.86 - 0.10 * t;
        }
    }
    let light = Vec3::new(0.4, 0.8, 0.3).normalize();
    let project = |point: Vec3| -> Option<(f32, f32, f32)> {
        let relative = point - camera.eye;
        let z = relative.dot(forward);
        if z <= 0.05 {
            return None;
        }
        let x = relative.dot(right) / z * focal + camera.width as f32 * 0.5;
        let y = camera.height as f32 * 0.5 - relative.dot(up) / z * focal;
        Some((x, y, z))
    };
    for (a, b, c, albedo) in triangles {
        let (Some(pa), Some(pb), Some(pc)) = (project(*a), project(*b), project(*c)) else {
            continue;
        };
        let normal = (*b - *a).cross(*c - *a).normalize_or_zero();
        let shade = 0.32 + 0.68 * normal.dot(light).abs().min(1.0);
        let rgb = [albedo[0] * shade, albedo[1] * shade, albedo[2] * shade];
        let min_x = pa.0.min(pb.0).min(pc.0).floor().max(0.0) as usize;
        let max_x = (pa.0.max(pb.0).max(pc.0).ceil() as usize).min(camera.width - 1);
        let min_y = pa.1.min(pb.1).min(pc.1).floor().max(0.0) as usize;
        let max_y = (pa.1.max(pb.1).max(pc.1).ceil() as usize).min(camera.height - 1);
        let area = (pb.0 - pa.0) * (pc.1 - pa.1) - (pc.0 - pa.0) * (pb.1 - pa.1);
        if area.abs() < 1e-6 {
            continue;
        }
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let w0 = ((pb.0 - pa.0) * (py - pa.1) - (px - pa.0) * (pb.1 - pa.1)) / area;
                let w1 = ((px - pa.0) * (pc.1 - pa.1) - (pc.0 - pa.0) * (py - pa.1)) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                    continue;
                }
                let z = pa.2 * w2 + pb.2 * w1 + pc.2 * w0;
                let index = y * camera.width + x;
                if z < depth[index] {
                    depth[index] = z;
                    let out = index * 3;
                    colour[out] = rgb[0];
                    colour[out + 1] = rgb[1];
                    colour[out + 2] = rgb[2];
                }
            }
        }
    }
    let bytes: Vec<u8> = colour
        .iter()
        .map(|value| (value.clamp(0.0, 1.0) * 255.0) as u8)
        .collect();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    image::save_buffer(
        path,
        &bytes,
        camera.width as u32,
        camera.height as u32,
        image::ColorType::Rgb8,
    )
    .expect("write the capture");
}

fn mesh_triangles(mesh: &CpuMesh, albedo: [f32; 3]) -> Vec<(Vec3, Vec3, Vec3, [f32; 3])> {
    mesh.indices
        .chunks_exact(3)
        .map(|tri| {
            (
                Vec3::from_array(mesh.verts[tri[0] as usize].pos),
                Vec3::from_array(mesh.verts[tri[1] as usize].pos),
                Vec3::from_array(mesh.verts[tri[2] as usize].pos),
                albedo,
            )
        })
        .collect()
}

/// The 嘉陵江滨江路 steep-alley head must not be buried under the elevated
/// deck's end corner.
///
/// The deck `s:w831047009:0` ends at [412.39, 140.58] with its full
/// corridor width, and its last metres of y≈22 asphalt lie flat across the
/// steep-alley stair head at [412.49, 134.27] — the QA stair pose camera at
/// [414.3, 23.7, 136.1] saw nothing but that slab. The deck is trimmed back
/// to the stair-head line: west of the line (where the 156 % flight
/// descends) no deck surface may remain, east of it the deck keeps its
/// grade into the stair head.
#[test]
fn alley_stair_head_keeps_the_deck_off_the_flight() {
    let document = super::super::cq_street_document().expect("packaged streets_v012.json");
    let network = build_network(document, &RoadTuning::default()).expect("road network");
    // Down-stair of the head line: no y≈22 road surface at all.
    let mut covering = 0usize;
    for (a, b, c, _) in mesh_triangles(&network.asphalt, [0.5, 0.5, 0.5]) {
        for p in [a, b, c] {
            if p.y > 21.5
                && p.y < 22.5
                && (395.0..412.45).contains(&p.x)
                && (130.0..=137.0).contains(&p.z)
            {
                covering += 1;
            }
        }
    }
    assert_eq!(
        covering, 0,
        "deck asphalt still covers the steep-alley stair head"
    );
    // Up-stair of the line the deck keeps its grade to the head, so the
    // flight lands on a road edge instead of a void.
    let mut kept = 0usize;
    for (a, b, c, _) in mesh_triangles(&network.asphalt, [0.5, 0.5, 0.5]) {
        for p in [a, b, c] {
            if p.y > 21.5
                && p.y < 22.5
                && (413.5..424.0).contains(&p.x)
                && (132.0..=142.0).contains(&p.z)
            {
                kept += 1;
            }
        }
    }
    assert!(kept > 0, "the trim removed the deck east of the stair head");
    // From the QA pose the sightline down the flight must clear the slab:
    // any deck-level asphalt it meets has to sit clear of the stair mouth
    // (a grazing touch at the abutment edge is the deck ending at the
    // head, not a slab over the flight).
    let eye = Vec3::new(414.3, 23.7, 136.1);
    let head = Vec2::new(412.49, 134.27);
    let forward = (Vec3::new(402.4, 7.3, 133.5) - eye).normalize_or_zero();
    for (label, dir) in [
        ("centre", forward),
        (
            "down-left",
            (forward + Vec3::new(0.0, -0.2, 0.1)).normalize_or_zero(),
        ),
        (
            "down-right",
            (forward + Vec3::new(0.0, -0.2, -0.1)).normalize_or_zero(),
        ),
    ] {
        let mut nearest: Option<(f32, Vec3)> = None;
        for tri in network.asphalt.indices.chunks_exact(3) {
            let a = Vec3::from_array(network.asphalt.verts[tri[0] as usize].pos);
            let b = Vec3::from_array(network.asphalt.verts[tri[1] as usize].pos);
            let c = Vec3::from_array(network.asphalt.verts[tri[2] as usize].pos);
            let Some(hit) = ray_triangle(eye, dir, a, b, c) else {
                continue;
            };
            if hit.1.y > 21.5 && nearest.is_none_or(|(best, _)| hit.0 < best) {
                nearest = Some(hit);
            }
        }
        let clear = nearest
            .is_none_or(|(_, point)| Vec2::new(point.x - head.x, point.z - head.y).length() > 0.9);
        assert!(
            clear,
            "ray {label} hits deck-level asphalt across the stair mouth at {nearest:?}"
        );
    }
}

/// Möller-Trumbore ray-triangle hit, `(distance, point)`.
fn ray_triangle(origin: Vec3, dir: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<(f32, Vec3)> {
    let e1 = b - a;
    let e2 = c - a;
    let p = dir.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-9 {
        return None;
    }
    let inv = 1.0 / det;
    let t = origin - a;
    let u = t.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = t.cross(e1);
    let v = dir.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let distance = e2.dot(q) * inv;
    (distance > 0.01).then(|| (distance, origin + dir * distance))
}

fn near(triangles: &mut Vec<(Vec3, Vec3, Vec3, [f32; 3])>, eye: Vec3, radius: f32) {
    triangles.retain(|(a, b, c, _)| {
        (a.distance(eye) < radius) || (b.distance(eye) < radius) || (c.distance(eye) < radius)
    });
}

/// Renders the fixture's before/after road evidence when a capture script
/// asks for it.
///
/// This used to be `#[ignore]`d, which hid a real rendering check behind a
/// manual flag.  It now runs whenever `GTCSA_CAPTURE_ROADS` names an output
/// directory and returns immediately otherwise, so a plain `cargo test`
/// writes nothing into the tree while
/// `GTCSA_CAPTURE_ROADS=captures/v0212-roads cargo test capture_roads_evidence`
/// produces the frames.
#[test]
fn capture_roads_evidence() {
    let Ok(directory) = std::env::var("GTCSA_CAPTURE_ROADS") else {
        eprintln!("[v0212-roads] GTCSA_CAPTURE_ROADS unset; no evidence written");
        return;
    };
    let out = std::path::PathBuf::from(directory);
    let document = fixture();
    let network = network_of(&document);
    let section = document.section("cz:minzu:seg1").expect("minzu");
    let plan = plan_stations(section, &RoadTuning::default()).expect("plans");
    let ahead = plan.stations[plan.stations.len() - 1].min(80.0);
    let near_sample = section.sample(12.0).expect("in range");
    let far_sample = section.sample(ahead).expect("in range");
    let half = carriageway_width(section) * 0.5;
    let mut poses = Vec::new();
    for (name, lateral, eye_height) in [
        ("driver", 0.0, 1.2),
        ("pedestrian", half + CURB_WIDTH_M + 1.2, 1.7),
    ] {
        let eye = Vec3::from_array(near_sample.xyz)
            + Vec3::from_array(near_sample.side) * lateral
            + Vec3::Y * eye_height;
        // Look straight down the street from the same lateral offset, slightly
        // towards the horizon, so both eye heights frame the same corridor.
        let target = Vec3::from_array(far_sample.xyz)
            + Vec3::from_array(far_sample.side) * lateral * 0.5
            + Vec3::Y * (eye_height * 0.25);
        poses.push((name, eye, target));
    }
    // "Before" is the legacy *flat polygon* this workstream replaces: one
    // quad strip per span, a single lift, no kerb, no crown, no gutter.  The
    // fixture is synthetic and sits above the shipped terrain, so the legacy
    // terrain is not part of the comparison.
    let mut flat = Vec::new();
    {
        let plan = plan_stations(section, &RoadTuning::default()).expect("plans");
        let half = carriageway_width(section) * 0.5;
        for span in 0..plan.stations.len() - 1 {
            let mut quad = Vec::new();
            for station in [plan.stations[span], plan.stations[span + 1]] {
                let sample = section.sample(station).expect("in range");
                let base = Vec3::from_array(sample.xyz);
                let side = Vec3::from_array(sample.side);
                let lift = Vec3::Y * 0.10;
                quad.push(base + side * -half + lift);
                quad.push(base + side * half + lift);
            }
            flat.push((quad[0], quad[1], quad[3], [0.24, 0.24, 0.23]));
            flat.push((quad[0], quad[3], quad[2], [0.24, 0.24, 0.23]));
        }
    }
    for (name, eye, target) in poses {
        let camera = Camera {
            eye,
            target,
            width: 960,
            height: 540,
        };
        rasterize(
            &flat,
            &camera,
            &out.join(format!("fixture-{name}-before.png")),
        );
        let mut after: Vec<(Vec3, Vec3, Vec3, [f32; 3])> = Vec::new();
        after.extend(mesh_triangles(&network.asphalt, [0.30, 0.30, 0.29]));
        after.extend(mesh_triangles(&network.caps, [0.31, 0.31, 0.30]));
        after.extend(mesh_triangles(&network.gutters, [0.27, 0.27, 0.26]));
        after.extend(mesh_triangles(&network.pavement, [0.62, 0.61, 0.58]));
        after.extend(mesh_triangles(&network.curb, [0.55, 0.54, 0.52]));
        after.extend(mesh_triangles(&network.patches, [0.22, 0.22, 0.21]));
        near(&mut after, eye, 220.0);
        rasterize(
            &after,
            &camera,
            &out.join(format!("fixture-{name}-after.png")),
        );
        println!(
            "[v0212-roads] {name} eye=({:.2}, {:.2}, {:.2}) look=({:.2}, {:.2}, {:.2})",
            eye.x, eye.y, eye.z, target.x, target.y, target.z
        );
    }
    println!("[v0212-roads] stats {:?}", network.stats);
}

/// QA gate frames 02 and 04, drawn from the shipped slice's own geometry.
///
/// QA shoots these two frames with the packaged build on a GPU host.  This
/// host has no Vulkan X11 surface (the software ICD only exposes a headless
/// device), so the frame is rasterized on the CPU from the same meshes the
/// renderer uploads — road, kerbs, risers and the shop row — which is
/// enough to answer what the frame shows: which geometry covers the 邹容路
/// shop frontage, and whether the 八一路 climb is a slope or steps.
///
/// What the two regressions turned out to be:
///
/// * 02 — the old pose stood on the carriageway under the `layer = -4`
///   viaduct (`s:w1206032653:1/2`), whose deck sits at y ≈ 100 m over a
///   street at y ≈ 87 m: its pier row and soffit crossed the whole frame and
///   hid the row.  The pose below stands in front of the row instead.
/// * 04 — the black ramp is the retaining wall
///   ([`build_ground_retaining`]) built under the 八一路 bank, where the
///   street stands 9 m above the field.  The climb itself is steps now.
///
/// The poses are the ones `v0212_qa_gate_frame_poses` prints; both frames
/// are written when `GTCSA_CAPTURE_ROADS` is set.
#[test]
fn capture_qa_gate_frames() {
    let Ok(directory) = std::env::var("GTCSA_CAPTURE_ROADS") else {
        eprintln!("[v0212-roads] GTCSA_CAPTURE_ROADS unset; no gate frames written");
        return;
    };
    let out = std::path::PathBuf::from(directory);
    let document = super::super::cq_street_document().expect("packaged streets_v012.json");
    let network = build_network(document, &RoadTuning::default()).expect("road network");
    let shops = super::super::cq_shopfronts::plan_shopfronts(
        document,
        &super::super::cq_shopfronts::ShopOptions::default(),
    );
    let zourong = document
        .section("s:w589450449:0")
        .expect("the Zourong gold-route section");
    let baiyi = document
        .section("s:w59146720:0")
        .expect("the 八一路 flight");
    // Pose 04 is derived from the flight itself: its first stair span, with
    // the eye seven metres above the foot and 14 m to the side, aimed down
    // the run.  A flight that climbs 8.4 m in 9 m cannot be read from on top
    // of itself (the treads foreshorten to a serrated horizon), so this is a
    // raised side view that resolves every tread and riser as its own band.
    // The stations are offsets from the flight, so a re-graded document moves
    // the camera with the steps instead of leaving it inside a wall.
    let flight_span = baiyi
        .stair_spans()
        .into_iter()
        .next()
        .expect("八一路 climbs");
    let (flight_start, flight_end) = (flight_span.start_m, flight_span.end_m);
    // Pose 02 is the same station/lateral pair the gate test prints, measured
    // off the section: eye 18 m into 邹容路 on the west pavement, looking
    // across and up the road at the shop row on the east side.
    let poses = [
        ("02", zourong, 18.0, -7.0, 1.70, 30.0, -10.4, 1.9),
        (
            "04",
            baiyi,
            flight_start + 2.0,
            14.0,
            7.00,
            flight_end - 4.0,
            2.0,
            2.0,
        ),
    ];
    // The flight is steps, not a ribbon: assert it before drawing it, so a
    // frame that shows no tread is a camera problem and never a mesh one.
    let flight = build_section(baiyi, &RoadTuning::default()).expect("the flight plans");
    let treads = flight
        .pieces
        .iter()
        .filter(|piece| piece.class == SurfaceClass::Pavement)
        .count();
    assert!(
        flight.stairs > 0 && treads >= flight.stairs,
        "the 八一路 flight has no treads to draw ({} steps, {treads} treads)",
        flight.stairs
    );
    for (label, section, eye_s, eye_l, eye_h, target_s, target_l, target_h) in poses {
        let at = |station: f32, lateral: f32, height: f32| {
            let sample = section.sample(station).expect("station in range");
            Vec3::from_array(sample.xyz)
                + Vec3::from_array(sample.side) * lateral
                + Vec3::Y * height
        };
        let camera = Camera {
            eye: at(eye_s, eye_l, eye_h),
            target: at(target_s, target_l, target_h),
            width: 960,
            height: 540,
        };
        let mut triangles: Vec<(Vec3, Vec3, Vec3, [f32; 3])> = Vec::new();
        triangles.extend(mesh_triangles(&network.asphalt, [0.16, 0.16, 0.15]));
        triangles.extend(mesh_triangles(&network.gutters, [0.13, 0.13, 0.12]));
        // Treads are pavements and risers are kerbs: the stair street reads
        // here as a ribbed band, which is exactly what the frame has to show.
        triangles.extend(mesh_triangles(&network.pavement, [0.58, 0.57, 0.53]));
        triangles.extend(mesh_triangles(&network.curb, [0.36, 0.35, 0.33]));
        triangles.extend(mesh_triangles(&network.structure, [0.30, 0.30, 0.33]));
        for batch in &shops.batches {
            triangles.extend(mesh_triangles(&batch.mesh, [0.66, 0.44, 0.38]));
        }
        near(&mut triangles, camera.eye, 160.0);
        let path = out.join(format!("qa-{label}-roads.png"));
        rasterize(&triangles, &camera, &path);
        println!(
            "[v0212-roads] gate {label} {} eye={:.2},{:.2},{:.2} look={:.2},{:.2},{:.2} tris={} -> {}",
            section.id,
            camera.eye.x,
            camera.eye.y,
            camera.eye.z,
            camera.target.x,
            camera.target.y,
            camera.target.z,
            triangles.len(),
            path.display()
        );
    }
}

/// The v0.2.12 gold route, driven and then walked end to end.
///
/// The route is the one `tools/cq_streets/route.py` names: 解放碑 ring →
/// 邹容路 → 青年路 → 八一路 → 中华路 → 民权路 → 新华路.  QA's walkthrough could
/// only prove 21.5 m of it, so this drives the chain at 8 m/s until the
/// first span a vehicle may not use, then walks it at 1.4 m/s to the end,
/// querying the collision support under the path every second and logging
/// the contact offset.  A missing surface, or a step between seconds that
/// no foot or tyre could make, stops the run and names the metre it stopped
/// at instead of quietly shortening the route.
#[test]
fn v0212_gold_route_runs_end_to_end() {
    // The route `tools/cq_streets/route.py` walks: the 解放碑 ring, 邹容路,
    // 青年路 and 八一路.  The other ids in that file (中华路, 正阳街, the
    // layer -4 service road) are references the route passes, not legs of it.
    const WAYS: [&str; 4] = ["w1358370847", "w589450449", "w1413835647", "w59146720"];
    const DRIVE_SPEED: f32 = 8.0;
    const WALK_SPEED: f32 = 1.4;
    use super::super::cq_street_contract::MAX_DRIVE_GRADE;
    let document = super::super::cq_street_document().expect("packaged streets_v012.json");
    let tuning = RoadTuning::default();
    // The collision surface the build publishes, not the pieces it was tuned
    // on: a tyre and a foot stand on the support.
    let network = build_network(document, &tuning).expect("road network");
    let support = SupportProbe::new(&network.support);
    println!("[v0212-route] support {} triangles", support.len());

    // One directed polyline: each way enters nearest the previous exit.
    let mut points: Vec<(Vec3, String, f32, GradeClass)> = Vec::new();
    let mut cursor: Option<Vec3> = None;
    for way in WAYS {
        let mut parts: Vec<&Section> = document
            .sections
            .iter()
            .filter(|section| section.parent == way)
            .collect();
        parts.sort_by(|a, b| a.station0_m.total_cmp(&b.station0_m));
        if parts.is_empty() {
            continue;
        }
        let forward_start = parts[0].sample(parts[0].stations()[0]).ok();
        let backward_start = parts[parts.len() - 1]
            .sample(*parts[parts.len() - 1].stations().last().unwrap())
            .ok();
        // Enter the way at the end nearest where the last one left off.
        let forward = match cursor {
            None => true,
            Some(cursor) => {
                let forward_distance = forward_start
                    .map(|sample| Vec3::from_array(sample.xyz).distance(cursor))
                    .unwrap_or(f32::MAX);
                let backward_distance = backward_start
                    .map(|sample| Vec3::from_array(sample.xyz).distance(cursor))
                    .unwrap_or(f32::MAX);
                forward_distance <= backward_distance
            }
        };
        let ordered: Vec<&Section> = if forward {
            parts.clone()
        } else {
            parts.iter().rev().copied().collect()
        };
        for section in ordered {
            let stations = section.stations();
            let spans = section.grade_spans();
            let step = 2.0;
            let (from, to) = if forward {
                (stations[0], *stations.last().unwrap())
            } else {
                (*stations.last().unwrap(), stations[0])
            };
            let mut station = from;
            loop {
                let Ok(sample) = section.sample(station) else {
                    break;
                };
                let class = class_at(&spans, station);
                points.push((
                    Vec3::from_array(sample.xyz),
                    section.id.clone(),
                    station,
                    class,
                ));
                if (station - to).abs() <= 1e-3 {
                    break;
                }
                let next = station + (to - station).signum() * step;
                station = if (next - to) * (to - from).signum() > 0.0 {
                    to
                } else {
                    next
                };
            }
            cursor = points.last().map(|(point, _, _, _)| *point);
        }
        if let Some(entry) = points.last() {
            println!(
                "[v0212-route] way {way}: {} end at ({:.0},{:.0},{:.0})",
                if forward { "forward" } else { "reverse" },
                entry.0.x,
                entry.0.y,
                entry.0.z
            );
        }
    }
    assert!(
        points.len() > 100,
        "the route resolved to {} points",
        points.len()
    );
    let total: f32 = points
        .windows(2)
        .map(|pair| pair[0].0.distance(pair[1].0))
        .sum();
    // Leg change: the first point a vehicle may not use.
    let split = points
        .iter()
        .position(|(_, _, _, class)| *class != GradeClass::Drive)
        .unwrap_or(points.len() - 1);
    let drive_len: f32 = points[..split.max(1)]
        .windows(2)
        .map(|pair| pair[0].0.distance(pair[1].0))
        .sum();
    println!(
        "[v0212-route] {} points, {total:.0} m; drive leg {drive_len:.0} m to station {} on {}",
        points.len(),
        points[split].2,
        points[split].1
    );

    // Walk the polyline at one sample per second.
    let mut distance = 0.0f32;
    let mut second = 0usize;
    let mut contact_failures = 0usize;
    let mut worst = 0.0f32;
    let mut previous: Option<(Vec3, f32)> = None;
    let mut stopped: Option<String> = None;
    let mut defects: Vec<String> = Vec::new();
    let mut travelled = 0.0f32;
    loop {
        let walking = distance >= drive_len;
        let speed = if walking { WALK_SPEED } else { DRIVE_SPEED };
        let (position, section_id, station, class) = interpolate_route(&points, distance);
        // The support under the path, nearest the height the way says.
        let surface = support.height_near(position.x, position.z, position.y);
        let offset = surface.map(|height| height - position.y);
        // A tyre is on the pavement profile, within a suspension travel: a
        // junction cap is one fan across the whole footprint and can sit up
        // to 0.5 m off a climbing approach's own profile.  A foot is on the
        // treads, which bow up to 0.8 m under the smooth centreline where a
        // flight shortens a style of the way, so the pedestrian's contact is
        // the surface itself being there and being within a flight's depth.
        let contact = match (walking, offset) {
            (false, Some(offset)) => offset.abs() <= 0.60,
            (true, Some(offset)) => offset.abs() <= 1.20,
            (_, None) => false,
        };
        if !contact {
            contact_failures += 1;
        }
        if let Some(offset) = offset {
            worst = worst.max(offset.abs());
        }
        // Grade between two samples: any rise is fine up to the steepest
        // flight the builder may produce (170 %), so this catches a hole or
        // a wall rather than a slope.
        let grade = match (previous, surface) {
            (Some((last_position, last_surface)), Some(height)) => {
                let run = Vec2::new(position.x - last_position.x, position.z - last_position.z)
                    .length()
                    .max(0.01);
                (height - last_surface).abs() / run
            }
            _ => 0.0,
        };
        println!(
            "[v0212-route] t={second:>3}s {} {section_id} s={station:>6.1} class={} ({:.1},{:.1},{:.1}) surface={} offset={} grade={:.0}%",
            if walking { "walk" } else { "drive" },
            class.as_str(),
            position.x,
            position.y,
            position.z,
            surface.map_or("none".to_string(), |height| format!("{height:.2}")),
            offset.map_or("none".to_string(), |offset| format!("{offset:+.2}")),
            grade * 100.0,
        );
        if !contact || grade > 2.0 {
            // A missing surface is a hole and ends the run; a step or a cap
            // hump is recorded and the run continues, so the log says how
            // far the route really goes.
            if surface.is_none() {
                stopped = Some(format!(
                    "{:.1} m into the route at {section_id} station {station:.1} has no surface",
                    distance
                ));
                break;
            }
            defects.push(format!(
                "{:.1} m at {section_id} station {station:.1}: offset {:+.2} m, grade {:.0}%",
                distance,
                offset.unwrap_or(0.0),
                grade * 100.0
            ));
        }
        travelled = (distance + speed).min(total);
        if let Some(height) = surface {
            previous = Some((position, height));
        }
        distance += speed;
        second += 1;
        if distance >= total || second > 2000 {
            break;
        }
    }
    println!(
        "[v0212-route] covered {travelled:.0} m of {total:.0} m in {second} s, {contact_failures} contact failure(s), worst offset {worst:.2} m, {} step(s)",
        defects.len()
    );
    // Dense sweep, one probe per metre: the way QA measured the route, and
    // the only place a hole shorter than one second of travel can show.
    let describe = |worst: f32| {
        if worst.is_infinite() {
            "no support".to_string()
        } else {
            format!("worst offset {worst:.2} m")
        }
    };
    let mut gaps: Vec<String> = Vec::new();
    let mut open: Option<(f32, f32, String, f32, f32)> = None;
    let mut uncovered = 0usize;
    let mut far = 0usize;
    let mut worst_sweep = 0.0f32;
    let mut probes = 0usize;
    let mut metre = 0.0f32;
    while metre <= total {
        let (position, section_id, station, _) = interpolate_route(&points, metre);
        let surface = support.height_near(position.x, position.z, position.y);
        let tolerance = if metre >= drive_len { 1.20 } else { 0.60 };
        let miss = match surface.map(|height| height - position.y) {
            None => {
                uncovered += 1;
                Some(f32::INFINITY)
            }
            Some(offset) => {
                worst_sweep = worst_sweep.max(offset.abs());
                if offset.abs() > tolerance {
                    far += 1;
                    Some(offset.abs())
                } else {
                    None
                }
            }
        };
        probes += 1;
        match (miss, open.take()) {
            (None, Some((from, to, id, station, worst))) => {
                gaps.push(format!(
                    "{from:.1}-{to:.1} m ({:.1} m) on {id} station {station:.1}, {}",
                    to - from + 1.0,
                    describe(worst)
                ));
            }
            (Some(worst), Some((from, _, id, station, current))) => {
                open = Some((from, metre, id, station, current.max(worst)));
            }
            (Some(worst), None) => open = Some((metre, metre, section_id, station, worst)),
            (None, None) => {}
        }
        metre += 1.0;
    }
    if let Some((from, to, id, station, worst)) = open {
        gaps.push(format!(
            "{from:.1}-{to:.1} m ({:.1} m) on {id} station {station:.1}, {}",
            to - from + 1.0,
            describe(worst)
        ));
    }
    println!(
        "[v0212-route] sweep {probes} metres: {uncovered} uncovered, {far} out of tolerance, worst offset {worst_sweep:.2} m, {} gap(s)",
        gaps.len()
    );
    for gap in &gaps {
        println!("[v0212-route] gap {gap}");
    }
    for defect in &defects {
        println!("[v0212-route] step {defect}");
    }
    if let Some(stop) = stopped {
        panic!("the gold route stopped {stop}");
    }
    assert!(
        (travelled - total).abs() < 10.0,
        "the gold route covered only {travelled:.0} m of {total:.0} m"
    );
    assert!(
        defects.is_empty(),
        "the gold route stepped off the surface: {}",
        defects.join("; ")
    );
    assert!(
        total - drive_len > 5.0,
        "the pedestrian leg is only {:.1} m",
        total - drive_len
    );
    assert!(
        gaps.is_empty(),
        "the gold route crosses {} gap(s) in the collision support: {}",
        gaps.len(),
        gaps.join("; ")
    );
}

/// The published collision surface, queried by brute force.
///
/// The route must not be graded with [`SurfaceIndex`]: the surface was tuned
/// against that index, so asking it again only proves the builder agrees
/// with itself.  QA ran its own query over the collision mesh and got a
/// different answer — an 11.4 m hole the indexed probe did not report — so
/// this walks every published support triangle with a bounding-box reject
/// and no spatial index at all.
struct SupportProbe {
    triangles: Vec<[Vec3; 3]>,
}

impl SupportProbe {
    fn new(support: &SupportMesh) -> Self {
        let triangles = support
            .triangles
            .iter()
            .map(|triangle| {
                [
                    Vec3::from_array(support.vertices[triangle[0] as usize]),
                    Vec3::from_array(support.vertices[triangle[1] as usize]),
                    Vec3::from_array(support.vertices[triangle[2] as usize]),
                ]
            })
            .collect();
        Self { triangles }
    }

    fn len(&self) -> usize {
        self.triangles.len()
    }

    /// Height of the support nearest `reference` under `(x, z)`, if any.
    fn height_near(&self, x: f32, z: f32, reference: f32) -> Option<f32> {
        let point = Vec2::new(x, z);
        let mut best: Option<f32> = None;
        for triangle in &self.triangles {
            let inside = triangle.iter().fold(
                (
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                ),
                |(min_x, max_x, min_z, max_z), vertex| {
                    (
                        min_x.min(vertex.x),
                        max_x.max(vertex.x),
                        min_z.min(vertex.z),
                        max_z.max(vertex.z),
                    )
                },
            );
            if x < inside.0 || x > inside.1 || z < inside.2 || z > inside.3 {
                continue;
            }
            let Some(height) = triangle_height(triangle, point) else {
                continue;
            };
            best = Some(match best {
                Some(current) if (current - reference).abs() <= (height - reference).abs() => {
                    current
                }
                _ => height,
            });
        }
        best
    }
}

/// Position and class `distance` metres along a route polyline.
fn interpolate_route(
    points: &[(Vec3, String, f32, GradeClass)],
    distance: f32,
) -> (Vec3, String, f32, GradeClass) {
    let mut remaining = distance.max(0.0);
    for pair in points.windows(2) {
        let length = pair[0].0.distance(pair[1].0);
        // Two ways meeting at a junction share a point: a zero-length pair
        // must not swallow the distance and report the same metre every
        // second.
        if length <= 1e-4 {
            continue;
        }
        if remaining <= length {
            let t = (remaining / length).clamp(0.0, 1.0);
            let position = pair[0].0.lerp(pair[1].0, t);
            let station = pair[0].2 + (pair[1].2 - pair[0].2) * t;
            return (position, pair[0].1.clone(), station, pair[0].3);
        }
        remaining -= length;
    }
    let last = points.last().expect("a route with points").clone();
    (last.0, last.1, last.2, last.3)
}

/// One visible span that stands above the ground field.
struct DeckSpan {
    section: String,
    layer: i32,
    station: f32,
    clearance: f32,
    /// A lower visible road corridor the span passes over.
    under: Option<String>,
}

fn accessible(section: &Section) -> bool {
    section
        .access
        .iter()
        .any(|access| matches!(access, Access::Walk | Access::Drive))
}

/// Every station of every visible section, measured against the ground
/// field, with the lower road beneath it when there is one.
fn deck_inventory(document: &StreetDocument) -> Vec<DeckSpan> {
    let tuning = RoadTuning::default();
    let (x0, x1, z0, z1) = super::super::cbd_aoi_m();
    let mut out = Vec::new();
    for section in &document.sections {
        if section.xyz_m.len() < 2 || !accessible(section) {
            continue;
        }
        let rise = pavement_edge_rise_m(section);
        let length = section.length_m();
        let steps = (length / 4.0).ceil().max(1.0) as usize;
        for step in 0..=steps {
            let station = section.station0_m + length * step as f32 / steps as f32;
            let Ok(sample) = section.sample(station) else {
                continue;
            };
            let (x, y, z) = (sample.xyz[0], sample.xyz[1] + rise, sample.xyz[2]);
            if x < x0 || x > x1 || z < z0 || z > z1 {
                continue;
            }
            let clearance = y - super::super::geography_cq::terrain_y(x, z);
            if clearance <= 1.0 {
                continue;
            }
            let mut under = None;
            for other in &document.sections {
                if other.id == section.id || !accessible(other) {
                    continue;
                }
                let other_half = corridor_half_m(other, &tuning);
                for pair in other.xyz_m.windows(2) {
                    let (a, b) = (pair[0], pair[1]);
                    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
                    let length_sq = dx * dx + dz * dz;
                    if length_sq < 1e-6 {
                        continue;
                    }
                    let t = (((x - a[0]) * dx + (z - a[2]) * dz) / length_sq).clamp(0.0, 1.0);
                    let (px, pz) = (a[0] + dx * t, a[2] + dz * t);
                    if ((x - px).powi(2) + (z - pz).powi(2)).sqrt() > other_half {
                        continue;
                    }
                    let other_y = a[1] + (b[1] - a[1]) * t;
                    if other_y < y - 0.5 {
                        under = Some(other.id.clone());
                        break;
                    }
                }
                if under.is_some() {
                    break;
                }
            }
            out.push(DeckSpan {
                section: section.id.clone(),
                layer: section.layer,
                station,
                clearance,
                under,
            });
        }
    }
    out
}

/// No non-crossing deck stands above the ground field in the CBD AOI.
///
/// v0.2.13 inventory first, then the rule: a span more than 1 m above the
/// field is only allowed when a lower visible carriageway runs under it (a
/// genuine crossing). The floating 解放碑 ring road, the 石灰市/临江门/
/// 洪崖洞 tunnels and the dangling 新华路 footway end all violated this and
/// are gone from the network now.
#[test]
fn v0213_no_floating_deck_in_the_cbd() {
    let document = super::super::cq_street_document().expect("packaged streets_v012.json");
    let inventory = deck_inventory(document);
    println!(
        "[v0213] deck spans above 1 m in the CBD AOI: {} ({} crossings)",
        inventory.len(),
        inventory.iter().filter(|span| span.under.is_some()).count()
    );
    for span in &inventory {
        println!(
            "[v0213] layer {:>2} {:32} s={:6.1} clearance={:5.2} m under={}",
            span.layer,
            span.section,
            span.station,
            span.clearance,
            span.under.as_deref().unwrap_or("-")
        );
    }
    let floating: Vec<&DeckSpan> = inventory
        .iter()
        .filter(|span| span.under.is_none())
        .collect();
    assert!(
        floating.is_empty(),
        "{} non-crossing deck span(s) float in the CBD AOI: {:?}",
        floating.len(),
        floating
            .iter()
            .map(|span| format!(
                "{} layer {} at station {:.1} (+{:.2} m)",
                span.section, span.layer, span.station, span.clearance
            ))
            .collect::<Vec<_>>()
    );
    let report = super::super::cbd_grounding_report().expect("the CBD ground pass ran");
    println!(
        "[v0213] grounded {:?}; withdrawn underground {:?}",
        report.grounded, report.underground_ids
    );
    assert!(
        report.grounded_sections > 0 && report.underground_sections > 0,
        "the v0.2.13 pass must have both grounded and hidden ways: {report:?}"
    );
}

/// Segment against a rotated parcel footprint: `true` when they overlap.
fn segment_crosses_footprint(
    center: [f32; 2],
    yaw: f32,
    size: [f32; 2],
    a: [f32; 2],
    b: [f32; 2],
) -> bool {
    let (sin, cos) = (-yaw).sin_cos();
    let local = |point: [f32; 2]| {
        let (dx, dz) = (point[0] - center[0], point[1] - center[1]);
        (dx * cos - dz * sin, dx * sin + dz * cos)
    };
    let (ax, az) = local(a);
    let (bx, bz) = local(b);
    let (hx, hz) = (size[0] * 0.5, size[1] * 0.5);
    let (dx, dz) = (bx - ax, bz - az);
    let (mut t0, mut t1) = (0.0_f32, 1.0_f32);
    for (p, q) in [(-dx, ax + hx), (dx, hx - ax), (-dz, az + hz), (dz, hz - az)] {
        if p.abs() < 1e-9 {
            if q < 0.0 {
                return false;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
            if t0 > t1 {
                return false;
            }
        }
    }
    true
}

/// A reference-anchored landmark keeps its authored footprint.
///
/// 新华国际 is the one row `CQ_LAYOUT_MOVES` and the reference plan draw by
/// hand, and 八一路 crosses the authored footprint diagonally. Resizing it
/// the ordinary way left a 239 m tower 11.3 m deep (half its measured
/// depth), so the pass gives a reference-anchored landmark the whole
/// footprint and translates it clear of the carriageway instead. The
/// footprint must stay the authored one and the street must not cross it.
#[test]
fn v0213_reference_landmark_keeps_its_authored_footprint() {
    let lots = super::super::geography_cq::lots();
    let fixed = super::super::geography_cq::footprint_fix_report()
        .iter()
        .find(|fix| fix.osm_id == Some(486221602))
        .expect("新华国际 is corrected by the reconciliation");
    assert_eq!(
        fixed.before_size, fixed.after_size,
        "the landmark's footprint must not be resized"
    );
    let document = super::super::cq_street_document().expect("packaged streets_v012.json");
    let row = lots
        .chunks
        .iter()
        .flat_map(|chunk| chunk.lots.iter())
        .find(|row| row.osm_id == Some(486221602))
        .expect("published 新华国际 row");
    for section in &document.sections {
        if section.layer != 0 || !section.access.contains(&Access::Drive) {
            continue;
        }
        for pair in section.xyz_m.windows(2) {
            let a = [pair[0][0], pair[0][2]];
            let b = [pair[1][0], pair[1][2]];
            assert!(
                !segment_crosses_footprint(row.center, row.yaw_rad, row.size, a, b),
                "{} crosses the landmark footprint",
                section.id
            );
        }
    }
    let shift = ((row.center[0] - 400.0).powi(2) + (row.center[1] - 845.0).powi(2)).sqrt();
    println!(
        "[v0213] 新华国际 keeps ({:.1} x {:.1}) m at ({:.1},{:.1}); {:.1} m off its reference anchor",
        row.size[0], row.size[1], row.center[0], row.center[1], shift
    );
    assert!(
        shift <= super::super::geography_cq::FOOTPRINT_LANDMARK_MAX_MOVE_M,
        "the landmark left its block ({shift:.1} m)"
    );
}

/// No carriageway centreline passes through a parcel footprint.
///
/// The street document is the road authority and the parcels are procedural
/// blocks, so the v0.2.13 pass moves or resizes the block. This test reads
/// the published parcels, not the committed JSON, so a regression in the
/// reconciliation fails here instead of in a render.
#[test]
fn v0213_carriageways_clear_the_building_footprints() {
    let document = super::super::cq_street_document().expect("packaged streets_v012.json");
    let lots = super::super::geography_cq::lots();
    let mut violations = Vec::new();
    let mut probes = 0usize;
    for section in &document.sections {
        if section.layer != 0 || !section.access.contains(&Access::Drive) {
            continue;
        }
        for pair in section.xyz_m.windows(2) {
            let a = [pair[0][0], pair[0][2]];
            let b = [pair[1][0], pair[1][2]];
            for chunk in &lots.chunks {
                for row in &chunk.lots {
                    probes += 1;
                    if segment_crosses_footprint(row.center, row.yaw_rad, row.size, a, b) {
                        violations.push(format!(
                            "{} crosses parcel {} ({} at {:.1},{:.1})",
                            section.id, row.id, row.archetype, row.center[0], row.center[1]
                        ));
                    }
                }
            }
        }
    }
    let fixes = super::super::geography_cq::footprint_fix_report();
    println!(
        "[v0213] footprint reconciliation: {} parcel(s) corrected, {} segment/parcel probes, {} violation(s)",
        fixes.len(),
        probes,
        violations.len()
    );
    for fix in fixes {
        println!(
            "[v0213] {} parcel {} chunk {:?}: centre ({:.1},{:.1}) -> ({:.1},{:.1}), size ({:.1},{:.1}) -> ({:.1},{:.1}), roads={:?}",
            fix.kind,
            fix.id,
            fix.chunk,
            fix.before_center[0],
            fix.before_center[1],
            fix.after_center[0],
            fix.after_center[1],
            fix.before_size[0],
            fix.before_size[1],
            fix.after_size[0],
            fix.after_size[1],
            fix.roads
        );
    }
    assert!(
        violations.is_empty(),
        "{} carriageway/footprint violation(s): {:?}",
        violations.len(),
        violations
    );
    assert!(
        !fixes.is_empty(),
        "the reconciliation must have corrected parcels"
    );
}

/// Headless before/after evidence for the two v0.2.13 defects.
///
/// Writes four frames when `GTCSA_CAPTURE_ROADS` is set and does nothing
/// otherwise. "Before" is the committed document with only the rebase and
/// the plaza bend applied (the shipped v0.2.12 state); "after" is the live
/// document with the ground pass, the underground suppression and the
/// parcel reconciliation. Both use the same camera and the same terrain, so
/// the only difference in the frame is the work item.
#[test]
fn capture_v0213_evidence() {
    let Ok(directory) = std::env::var("GTCSA_CAPTURE_ROADS") else {
        eprintln!("[v0213] GTCSA_CAPTURE_ROADS unset; no evidence written");
        return;
    };
    let out = std::path::PathBuf::from(directory);
    let path = crate::runtime_paths::asset_path(super::super::CQ_STREETS_V012_PATH);
    let text = std::fs::read_to_string(&path).expect("packaged streets_v012.json");
    let mut before_document =
        super::super::cq_street_contract::StreetDocument::parse_validated(&text)
            .expect("valid street document");
    super::super::rebase_cq_street_document(&mut before_document);
    let _ = super::super::reconcile_cq_plaza_datum(&mut before_document);
    let after_document = super::super::cq_street_document().expect("live document");
    let tuning = RoadTuning::default();
    let before_network = build_network(&before_document, &tuning).expect("before network");
    let after_network = build_network(after_document, &tuning).expect("after network");
    let terrain = mesh_triangles(
        &super::super::geography_cq::terrain_mesh(),
        [0.33, 0.34, 0.31],
    );

    // Parcels: the live set, and the same set rewound through the report so
    // the "before" frame shows the footprints the reconciliation corrected.
    let mut before_lots = super::super::geography_cq::lots().clone();
    for fix in super::super::geography_cq::footprint_fix_report() {
        for chunk in &mut before_lots.chunks {
            if (chunk.cx, chunk.cz) != fix.chunk {
                continue;
            }
            for row in &mut chunk.lots {
                if row.id == fix.id {
                    row.center = fix.before_center;
                    row.size = fix.before_size;
                }
            }
        }
    }
    let after_lots = super::super::geography_cq::lots().clone();
    let boxes = |lots: &crate::city_chunks::BuildingLotsDocument| {
        let mut triangles = Vec::new();
        for chunk in &lots.chunks {
            for row in &chunk.lots {
                let base = row.support_level_m.unwrap_or(0.0);
                let top = base + row.height_m;
                let corners = super::super::geography_cq::footprint_corners(row);
                let shade = 0.52 + ((row.id % 5) as f32) * 0.025;
                let tint = [shade, shade * 0.96, shade * 0.90];
                let p: Vec<Vec3> = corners
                    .iter()
                    .map(|corner| Vec3::new(corner.x, base, corner.y))
                    .collect();
                let q: Vec<Vec3> = corners
                    .iter()
                    .map(|corner| Vec3::new(corner.x, top, corner.y))
                    .collect();
                for i in 0..4 {
                    let j = (i + 1) % 4;
                    triangles.push((p[i], p[j], q[j], tint));
                    triangles.push((p[i], q[j], q[i], tint));
                }
                triangles.push((q[0], q[1], q[2], tint));
                triangles.push((q[0], q[2], q[3], tint));
            }
        }
        triangles
    };
    let before_boxes = boxes(&before_lots);
    let after_boxes = boxes(&after_lots);
    let road = |network: &RoadNetwork| {
        let mut triangles = Vec::new();
        triangles.extend(mesh_triangles(&network.asphalt, [0.11, 0.11, 0.12]));
        triangles.extend(mesh_triangles(&network.caps, [0.13, 0.13, 0.14]));
        triangles.extend(mesh_triangles(&network.pavement, [0.55, 0.54, 0.50]));
        triangles.extend(mesh_triangles(&network.curb, [0.48, 0.47, 0.44]));
        triangles.extend(mesh_triangles(&network.structure, [0.30, 0.29, 0.28]));
        triangles
    };
    let before_road = road(&before_network);
    let after_road = road(&after_network);

    // (label, eye, target): the ring-road deck over the square, then the
    // 中华路 megablock that carried four carriageways through its footprint.
    let poses = [
        (
            "floating-ringroad",
            Vec3::new(396.0, 83.4, 738.0),
            Vec3::new(441.0, 99.0, 780.0),
        ),
        (
            "road-through-building",
            Vec3::new(282.0, 196.0, 556.0),
            Vec3::new(300.0, 55.0, 486.0),
        ),
    ];
    for (label, eye, target) in poses {
        let camera = Camera {
            eye,
            target,
            width: 1280,
            height: 720,
        };
        let mut frame = terrain.clone();
        frame.extend(before_boxes.iter().copied());
        frame.extend(before_road.iter().copied());
        near(&mut frame, eye, 900.0);
        rasterize(
            &frame,
            &camera,
            &out.join(format!("v0213-{label}-before.png")),
        );
        let mut frame = terrain.clone();
        frame.extend(after_boxes.iter().copied());
        frame.extend(after_road.iter().copied());
        near(&mut frame, eye, 900.0);
        rasterize(
            &frame,
            &camera,
            &out.join(format!("v0213-{label}-after.png")),
        );
        println!(
            "[v0213] {label} eye=({:.1},{:.1},{:.1}) look=({:.1},{:.1},{:.1})",
            eye.x, eye.y, eye.z, target.x, target.y, target.z
        );
    }
    println!("[v0213] before stats {:?}", before_network.stats);
    println!("[v0213] after stats {:?}", after_network.stats);
}
