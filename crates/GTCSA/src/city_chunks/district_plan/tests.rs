use super::*;

use super::*;
use crate::city_chunks::street_net::COLLIDER_HEIGHT_EPS_M;
use crate::city_chunks::{content_palette, ground_height_at, ground_height_on_layer};

/// Regenerates the committed fixture instead of asserting it.
fn regen_requested() -> bool {
    std::env::var("GTCSA_REGEN_WORLD_FIXTURE").is_ok_and(|value| value == "1")
}

fn fixture_path() -> std::path::PathBuf {
    crate::runtime_paths::asset_path(FIXTURE_PATH)
}

#[test]
fn three_alignments_are_scored_and_the_feasible_market_bow_wins() {
    let world = compile();
    assert_eq!(world.alternatives.len(), 3);
    let mut best = usize::MAX;
    for (index, score) in world.alternatives.iter().enumerate() {
        assert!(score.sightline_clear >= 0.0 && score.sightline_clear <= 1.0);
        assert!(score.turn_radius_m > MIN_TURN_RADIUS_M);
        if !score.feasible {
            continue;
        }
        if best == usize::MAX || score.total > world.alternatives[best].total {
            best = index;
        }
    }
    assert_ne!(best, usize::MAX, "no feasible alignment");
    assert_eq!(world.alignment.id, world.alternatives[best].id);
    assert_eq!(
        world.alignment.id,
        "market_terrace_bow",
        "scores: {:?}",
        world
            .alternatives
            .iter()
            .map(|score| (
                score.id,
                score.total,
                score.feasible,
                score.sightline_clear,
                score.sightline_clearance_m,
                score.turn_radius_m,
                score.tangent_step_deg,
                score.footpath_continuous,
                score.frontage_m,
                score.reconfigured_parcels,
                score.lots_kept
            ))
            .collect::<Vec<_>>()
    );
    // A is the most open road, but it buries the corridor in the waterfront
    // warehouse: the parcel is consumed, so it re-cuts nothing and fails the
    // D1 "re-cut a parcel edge" gate.
    let straight = world
        .alternatives
        .iter()
        .find(|score| score.id == "legacy_straight")
        .expect("straight score");
    assert!(!straight.feasible);
    assert_eq!(straight.reconfigured_parcels, 0);
    assert!(straight.sightline_clearance_m > world.alignment.sightline_clearance_m);
    assert!(straight.sightline_clear > world.alignment.sightline_clear);
    // B has the widest view of all three, but bowing north leaves only a
    // 4 m sliver of the warehouse: below the 5 m minimum depth, so the
    // parcel retires and the option serves no frontage.
    let north = world
        .alternatives
        .iter()
        .find(|score| score.id == "quay_bow_north")
        .expect("north score");
    assert!(!north.feasible);
    assert_eq!(north.reconfigured_parcels, 0);
    assert!(north.sightline_clear > world.alignment.sightline_clear);
    assert!(world.alignment.frontage_m > north.frontage_m);
    // The chosen option re-cuts two parcels and turns a compliant radius.
    assert_eq!(world.alignment.reconfigured_parcels, 2);
    assert!(world.alignment.turn_radius_m > MIN_TURN_RADIUS_M);
    assert!(world.alignment.footpath_continuous > 0.5);
    assert!(world.alignment.frontage_m > 15.0);
    // The losing options are still published with their measurements.
    let ids: Vec<_> = world.alternatives.iter().map(|score| score.id).collect();
    assert_eq!(
        ids,
        vec!["legacy_straight", "quay_bow_north", "market_terrace_bow"]
    );
}

#[test]
fn content_parcels_do_not_overlap_kept_parcels_or_the_walk() {
    let world = compile();
    let street = &world.street;
    let buildings: Vec<_> = world
        .seam_lots
        .iter()
        .filter(|lot| lot.is_building())
        .collect();
    for content in &world.content {
        if content.kind == PlanLotKind::Content(ContentKind::TramStop) {
            continue; // the tram platform is intentionally on the median
        }
        for building in &buildings {
            assert!(
                !polygons_overlap(&content.corners(), &building.corners()),
                "{} overlaps {}",
                content.stable_id,
                building.stable_id
            );
        }
        for corner in content.corners() {
            let (station, lateral) = street.project(corner);
            if station >= street.start_station_m() && station <= street.end_station_m() {
                assert!(
                    lateral.abs() > street.corridor_half_m() + 0.1,
                    "{} intrudes into the walk at {lateral:.2} m",
                    content.stable_id
                );
            }
        }
    }
    // Content parcels never overlap each other.
    for (index, first) in world.content.iter().enumerate() {
        for second in world.content.iter().skip(index + 1) {
            assert!(
                !polygons_overlap(&first.corners(), &second.corners()),
                "{} overlaps {}",
                first.stable_id,
                second.stable_id
            );
        }
    }
}

fn polygons_overlap(a: &[Vec2], b: &[Vec2]) -> bool {
    if a.iter().any(|point| point_in_polygon(*point, b))
        || b.iter().any(|point| point_in_polygon(*point, a))
    {
        return true;
    }
    for i in 0..a.len() {
        for j in 0..b.len() {
            if segments_cross(a[i], a[(i + 1) % a.len()], b[j], b[(j + 1) % b.len()]) {
                return true;
            }
        }
    }
    false
}

fn segments_cross(p: Vec2, q: Vec2, r: Vec2, s: Vec2) -> bool {
    let orient = |a: Vec2, b: Vec2, c: Vec2| (b - a).perp_dot(c - a);
    let o1 = orient(p, q, r);
    let o2 = orient(p, q, s);
    let o3 = orient(r, s, p);
    let o4 = orient(r, s, q);
    (o1 * o2 < 0.0) && (o3 * o4 < 0.0)
}

#[test]
fn seam_reconfiguration_frees_the_corridor_and_keeps_a_continuous_walk() {
    let world = compile();
    let street = &world.street;
    assert_eq!(
        world.reconfigured,
        vec![0, 1],
        "the warehouse and the alley shophouse both face the revised frontage"
    );
    assert!(
        world.retired.is_empty(),
        "the re-cut keeps the market annex: {:?}",
        world.retired
    );
    // The re-cut is subdivided into frontage bays so the street edge follows
    // the curve; the original id stays with the first bay.
    let annex: Vec<_> = world
        .seam_lots
        .iter()
        .filter(|lot| lot.id == 0 || lot.stable_id.starts_with("v024/lot/recut/"))
        .collect();
    assert!(annex.len() >= 2, "annex was not bayed: {}", annex.len());
    let kept_id = annex
        .iter()
        .find(|lot| lot.id == 0)
        .expect("annex keeps lot 0");
    assert_eq!(kept_id.source, LotSource::Reconfigured);
    for bay in &annex {
        assert!(
            bay.size.y >= MIN_PARCEL_DEPTH_M && bay.size.x <= FRONTAGE_BAY_LENGTH_M + 0.01,
            "bay is {:.1} x {:.1} m",
            bay.size.x,
            bay.size.y
        );
    }
    for lot in world.seam_lots.iter().filter(|lot| lot.is_building()) {
        for corner in lot.corners() {
            let (station, lateral) = street.project(corner);
            if station >= street.start_station_m() && station <= street.end_station_m() {
                assert!(
                    lateral.abs() > street.corridor_half_m() + 0.15,
                    "{} intrudes {:.2} m into the walk",
                    lot.stable_id,
                    lateral.abs()
                );
            }
        }
    }
    // Extra bays are published as created parcels with their own ids.
    let created: Vec<_> = world
        .seam_lots
        .iter()
        .filter(|lot| lot.source == LotSource::Created)
        .collect();
    assert!(!created.is_empty());
    for lot in &created {
        assert!(lot.stable_id.starts_with("v024/lot/recut/"));
        let station = lot.frontage_station_m.expect("frontage station");
        assert!(station > street.start_station_m() && station < street.end_station_m());
    }
}

#[test]
fn ground_query_and_collider_tops_agree_across_the_reworked_seam() {
    let world = compile();
    let street = &world.street;
    let mut station = street.start_station_m();
    let mut previous: Option<(Vec3, f32)> = None;
    while station <= street.end_station_m() {
        let frame = street.sample(station);
        for lateral in [-4.0_f32, 0.0, 4.0, 6.0, 8.0] {
            let x = frame.pos.x + frame.normal.x * lateral;
            let z = frame.pos.y + frame.normal.y * lateral;
            let query = ground_height_at(x, z).expect("street ground query");
            assert!(query.is_finite());
            // Every ground collider that contains the point agrees with the
            // query, which is what keeps tyres and feet on one surface.
            let mut covered = false;
            for collider in crate::city_chunks::expansion_colliders()
                .iter()
                .filter(|c| c.kind == crate::city_chunks::ExpansionColliderKind::Ground)
            {
                let inside_x = (x - collider.center.x).abs() <= collider.half.x;
                let inside_z = (z - collider.center.z).abs() <= collider.half.z;
                if inside_x && inside_z && collider.center.y + collider.half.y <= 1.0 {
                    let top = collider.center.y + collider.half.y;
                    if (top - query).abs() <= 0.06 || top < query - 0.2 {
                        covered = true;
                    }
                }
            }
            assert!(
                covered,
                "no graded collider under ({x:.1}, {z:.1}) query {query:?} station {station:.1} lateral {lateral}"
            );
            // No step in the shared profile bigger than 5 cm per 0.5 m.
            if let Some((previous_pos, previous_height)) = previous {
                if previous_pos.distance(Vec3::new(x, 0.0, z)) < 0.6 {
                    assert!(
                        (query - previous_height).abs() <= 0.05,
                        "step of {:.3} m at ({x:.1}, {z:.1})",
                        (query - previous_height).abs()
                    );
                }
            }
            previous = Some((Vec3::new(x, 0.0, z), query));
        }
        station += 0.5;
    }
    // The hero seam and the west junction both return to street level.
    assert_eq!(
        ground_height_at(street.sample(street.end_station_m()).pos.x, -12.0),
        Some(0.0)
    );
}

#[test]
fn bridge_over_road_keeps_two_layers() {
    let world = compile();
    let deck = world.street.bridges().first().expect("bridge deck");
    let x = deck.center.x;
    let z = deck.center.z;
    let street_height = ground_height_on_layer(x, z, StreetLayer::Street).expect("road");
    let bridge_height = ground_height_on_layer(x, z, StreetLayer::Bridge).expect("deck");
    assert!(bridge_height - street_height > 5.0);
    // The ground query prefers the street layer, so traffic never pops onto
    // the deck.
    assert_eq!(ground_height_at(x, z), Some(street_height));
    // Piers land on the street and the deck sits above the lanes.
    let deck_colliders: Vec<_> = world
        .colliders
        .iter()
        .filter(|collider| collider.layer == "bridge")
        .collect();
    assert!(deck_colliders.iter().any(|c| c.kind == "bridge_deck"));
    for pier in deck_colliders.iter().filter(|c| c.kind == "bridge_pier") {
        assert!((pier.center.y - pier.half.y).abs() < 0.01);
    }
}

#[test]
fn published_routes_reach_both_junctions() {
    let world = compile();
    let street = &world.street;
    for lane in &world.lanes {
        assert!(lane.from_station_m < lane.to_station_m);
        let (ax, az) = (lane.start.x, lane.start.z);
        let (bx, bz) = (lane.end.x, lane.end.z);
        assert!(ground_height_at(ax, az).is_some());
        assert!(ground_height_at(bx, bz).is_some());
        assert!((street.project(Vec2::new(ax, az)).1 - lane.lateral_m).abs() < 0.5);
        assert!((street.project(Vec2::new(bx, bz)).1 - lane.lateral_m).abs() < 0.5);
    }
    // Walk graph: two footpaths, stations every 2 m, crossing links where the
    // curb is dropped.
    let steps = ((street.kept_length_m() / 2.0).ceil() as usize) + 1;
    let node = |index: usize, side: usize| index * 2 + side;
    let mut adjacency = vec![Vec::new(); steps * 2];
    for index in 0..steps {
        for side in 0..2 {
            if index + 1 < steps {
                adjacency[node(index, side)].push(node(index + 1, side));
                adjacency[node(index + 1, side)].push(node(index, side));
            }
        }
        let station = street.start_station_m() + index as f32 * 2.0;
        if street.is_dropped_crossing(station) {
            adjacency[node(index, 0)].push(node(index, 1));
            adjacency[node(index, 1)].push(node(index, 0));
        }
    }
    let mut seen = vec![false; adjacency.len()];
    let mut queue = std::collections::VecDeque::from([node(0, 0)]);
    seen[node(0, 0)] = true;
    while let Some(current) = queue.pop_front() {
        for next in &adjacency[current] {
            if !seen[*next] {
                seen[*next] = true;
                queue.push_back(*next);
            }
        }
    }
    assert!(seen[node(steps - 1, 0)], "west footpath is unreachable");
    assert!(seen[node(steps - 1, 1)], "east footpath is unreachable");
    // Every socket sits on the street layer and inside the section.
    for socket in &world.sockets {
        assert!(ground_height_at(socket.pos.x, socket.pos.z).is_some());
        let (_, lateral) = street.project(Vec2::new(socket.pos.x, socket.pos.z));
        assert!(
            lateral.abs() <= street.outer_half_m() + 1.0,
            "{} is {lateral:.1} m off the section",
            socket.id
        );
    }
}

/// Corner set of an oriented rectangle, for footprint audits.
fn rect_corners(center: Vec2, half: Vec2, yaw: f32) -> [Vec2; 4] {
    let (sin, cos) = yaw.sin_cos();
    [
        [-half.x, -half.y],
        [half.x, -half.y],
        [half.x, half.y],
        [-half.x, half.y],
    ]
    .map(|[x, z]| Vec2::new(center.x + x * cos - z * sin, center.y + x * sin + z * cos))
}

#[test]
fn parking_bays_clear_parcels_and_stand_on_the_carriageway() {
    let world = compile();
    let street = &world.street;
    assert_eq!(world.parking.len(), PARKING_BAY_SPECS.len());
    for slot in &world.parking {
        let center = Vec2::new(slot.pos.x, slot.pos.z);
        let (station, lateral) = street.project(center);
        assert!(
            station > street.start_station_m() && station < street.end_station_m(),
            "{} is outside the owned ribbon",
            slot.id
        );
        // A bay may touch the curb but never overhang the footpath.
        assert!(
            lateral.abs() + slot.width_m * 0.5 <= street.corridor_half_m() + 0.01,
            "{} overhangs the walk at {lateral:.2} m",
            slot.id
        );
        // A parked car stands on the road, not 12 cm up on the curb.
        let query = ground_height_at(slot.pos.x, slot.pos.z).expect("street ground");
        assert!(
            (query - slot.pos.y).abs() <= COLLIDER_HEIGHT_EPS_M,
            "{} sits {:.3} m off the street surface",
            slot.id,
            query - slot.pos.y
        );
        let corners = rect_corners(
            center,
            Vec2::new(slot.length_m, slot.width_m) * 0.5,
            slot.yaw_rad,
        );
        for lot in world
            .seam_lots
            .iter()
            .chain(world.content.iter())
            .filter(|lot| lot.is_building())
        {
            assert!(
                !polygons_overlap(&corners, &lot.corners()),
                "{} overlaps {}",
                slot.id,
                lot.stable_id
            );
        }
    }
    // The retired slot is not published under its old coordinates.
    assert!(
        world
            .ledger
            .iter()
            .any(|row| row.class == "parking" && row.status == MigrationStatus::Retired)
    );
}

#[test]
fn mission_stops_follow_the_published_sequence_on_the_road_layer() {
    let world = compile();
    let street = &world.street;
    assert!(world.stops.len() >= 2);
    let mut ordered: Vec<&PlanStop> = world.stops.iter().collect();
    ordered.sort_by(|a, b| a.station_m.partial_cmp(&b.station_m).expect("stops"));
    let mut last = f32::MIN;
    for stop in &ordered {
        assert!(stop.station_m > last, "{} is out of sequence", stop.id);
        last = stop.station_m;
        // On the road layer, at the road grade, inside the carriageway.
        assert!(stop.lateral_m.abs() < street.corridor_half_m());
        let query = ground_height_on_layer(stop.pos.x, stop.pos.z, StreetLayer::Street)
            .expect("stop on the street layer");
        assert!((query - stop.pos.y).abs() <= COLLIDER_HEIGHT_EPS_M);
        // Each stop belongs to a published lane that covers its station.
        let lane = world
            .lanes
            .iter()
            .find(|lane| lane.id == stop.lane_id)
            .unwrap_or_else(|| panic!("{} has no lane", stop.id));
        assert!((lane.lateral_m - stop.lateral_m).abs() < 0.5);
        assert!(stop.station_m >= lane.from_station_m && stop.station_m <= lane.to_station_m);
    }
    // Both stops are reachable along the carriageway from the west junction:
    // the driven route is continuous over the whole kept ribbon.
    let mut station = street.start_station_m();
    while station <= street.end_station_m() {
        let frame = street.sample(station);
        assert!(ground_height_at(frame.pos.x, frame.pos.y).is_some());
        station += 1.0;
    }
    // The tram platform is the physical stop the tram lanes serve.
    let platform = world
        .content
        .iter()
        .find(|lot| lot.kind == PlanLotKind::Content(ContentKind::TramStop))
        .expect("tram platform");
    let (platform_station, platform_lateral) =
        street.project(Vec2::new(platform.center.x, platform.center.y));
    assert!(platform_lateral.abs() < 1.0, "platform is off the median");
    assert!(world.stops.iter().any(|stop| {
        stop.lane_id.starts_with("v024/lane/tram")
            && (stop.station_m - platform_station).abs() <= platform.size.x
    }));
}

#[test]
fn minimap_lots_route_through_the_compiled_world() {
    let world = compile();
    // The minimap adapter reads `building_lot_aabbs`, which is compiled from
    // the resolved layout, so the overlay cannot drift from the fixture.
    let aabbs = crate::city_chunks::building_lot_aabbs();
    let compiled: usize = crate::city_chunks::building_lots()
        .generated_chunks()
        .map(|chunk| world.buildings_of((chunk.cx, chunk.cz)).len())
        .sum();
    // W2 replaces the buildable blocks' legacy lots with the frontage-record
    // owners, so the overlay is counted through the same compiled build the
    // minimap adapter now uses.
    let slice = crate::city_chunks::slice_build::compile_city();
    assert_eq!(
        aabbs.len(),
        compiled - slice.legacy_stable_ids.len() + slice.owners.len()
    );
    // Every building the fixture publishes is present in the overlay.
    for envelope in world
        .colliders
        .iter()
        .filter(|collider| collider.kind == "building_envelope")
    {
        assert!(
            aabbs.iter().any(|aabb| {
                (aabb.center().x - envelope.center.x).abs() < 1e-3
                    && (aabb.center().z - envelope.center.z).abs() < 1e-3
                    && aabb.min.y.abs() < 1e-3
            }),
            "minimap overlay is missing the envelope at {:?}",
            envelope.center
        );
    }
    // The density table counts the same reworked parcels.
    let seam = world
        .density
        .iter()
        .find(|row| row.chunk == SEAM_CHUNK)
        .expect("seam density row");
    assert_eq!(seam.lots, world.buildings_of(SEAM_CHUNK).len());
}

#[test]
fn legacy_lot_ids_resolve_by_alias_or_retirement() {
    let world = compile();
    // A re-cut parcel keeps its v0.2.3 id and resolves to the moved position.
    let moved_id = legacy_lot_id(SEAM_CHUNK, 0);
    let row = world.ledger_row(&moved_id).expect("moved lot row");
    assert_eq!(row.status, MigrationStatus::Moved);
    let annex = world
        .seam_lots
        .iter()
        .find(|lot| lot.id == 0)
        .expect("annex");
    let resolved = resolve_world_anchor(&moved_id).expect("moved resolves");
    assert_eq!(resolved.status, MigrationStatus::Moved);
    assert!((resolved.pos.x - annex.center.x).abs() < 1e-3);
    assert!((resolved.pos.z - annex.center.y).abs() < 1e-3);
    // The market stop is remapped by alias, never by old coordinates.
    let stop = world
        .ledger_row("city_sheung_wan_market")
        .expect("stop ledger row");
    assert_eq!(stop.status, MigrationStatus::Alias);
    let target = stop.target.as_deref().expect("stop alias target");
    assert!(world.stops.iter().any(|candidate| candidate.id == target));
    assert!(resolve_world_anchor(target).is_some());
    // Every v0.2.3 base lot id is accounted for exactly once.  D6 infill
    // lots are new content with `v024/lot/fill/...` ids, so they are not
    // legacy migration rows.
    let mut seen = std::collections::BTreeSet::new();
    for chunk in crate::city_chunks::building_lots().generated_chunks() {
        for lot in &chunk.lots {
            if lot.id >= chunk.fill_from {
                continue;
            }
            let id = legacy_lot_id((chunk.cx, chunk.cz), lot.id);
            assert!(world.ledger_row(&id).is_some(), "{id} missing from ledger");
            assert!(seen.insert(id));
        }
    }
    assert_eq!(world.ledger_class("lot").count(), seen.len());
    // Retirement is explicit and carries a reason plus a replacement target.
    for row in world
        .ledger
        .iter()
        .filter(|row| row.status == MigrationStatus::Retired)
    {
        assert!(row.reason.is_some(), "{} retired without a reason", row.id);
        assert!(row.target.is_some(), "{} retired without a target", row.id);
        assert!(resolve_world_anchor(&row.id).is_none());
    }
    // Generated ids never encode coordinates; base lots keep the frozen
    // v0.2.3 chunk address (`v023/lot/<cx>,<cz>/<n>`) that saved references
    // were migrated from.
    for lot in world
        .seam_lots
        .iter()
        .chain(world.content.iter())
        .filter(|lot| matches!(lot.source, LotSource::Created | LotSource::Content))
    {
        assert!(lot.stable_id.starts_with("v024/"));
        assert!(!lot.stable_id.contains(",-"));
        assert!(!lot.stable_id.contains(".0"));
    }
}

#[test]
fn authored_anchor_lookups_route_through_the_resolved_table() {
    let world = compile();
    for anchor in crate::map_hk_cyberpunk::v022_gta_anchors::all_anchors_raw() {
        let row = world.ledger_row(anchor.id).expect("anchor ledger row");
        assert_eq!(row.status, MigrationStatus::Direct);
        assert_eq!(
            crate::map_hk_cyberpunk::anchor_by_id(anchor.id)
                .expect("lookup")
                .pos,
            anchor.pos
        );
    }
    for waypoint in crate::map_hk_cyberpunk::cash_route_waypoints() {
        assert_eq!(
            world.ledger_row(waypoint.anchor.id).map(|row| row.status),
            Some(MigrationStatus::Direct)
        );
    }
    for anchor in crate::map_hk_cyberpunk::EXTRACTION_ANCHORS
        .iter()
        .chain(crate::map_hk_cyberpunk::HIGH_VALUE_LOOT_ANCHORS.iter())
    {
        assert_eq!(
            world.ledger_row(anchor.id).map(|row| row.status),
            Some(MigrationStatus::Direct)
        );
    }
}

#[test]
fn two_clean_compiles_produce_identical_bytes_and_digests() {
    let first = build_world();
    let second = build_world();
    assert_eq!(first.fixture_json(), second.fixture_json());
    assert_eq!(first.digest(), second.digest());
    let digest = crate::city_chunks::world_digest();
    assert_eq!(digest, first.digest());
    assert_eq!(digest.len(), 16);
    // Two isolated "build directories" hold byte-identical fixtures.
    let base = std::env::temp_dir().join(format!("gtcsa-v024-{}", std::process::id()));
    let a = base.join("a");
    let b = base.join("b");
    std::fs::create_dir_all(&a).expect("temp a");
    std::fs::create_dir_all(&b).expect("temp b");
    std::fs::write(a.join("fixture.json"), first.fixture_json()).expect("write a");
    std::fs::write(b.join("fixture.json"), second.fixture_json()).expect("write b");
    let bytes_a = std::fs::read(a.join("fixture.json")).expect("read a");
    let bytes_b = std::fs::read(b.join("fixture.json")).expect("read b");
    assert_eq!(bytes_a, bytes_b);
    assert_eq!(fnv1a64(&bytes_a), fnv1a64(&bytes_b));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn committed_fixture_matches_the_compiler_output() {
    let world = compile();
    let path = fixture_path();
    if regen_requested() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("fixture dir");
        }
        std::fs::write(&path, world.fixture_json()).expect("write fixture");
        return;
    }
    let committed = std::fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!(
                "{} is missing ({error}); regenerate with GTCSA_REGEN_WORLD_FIXTURE=1 cargo test regenerate",
                path.display()
            )
        });
    assert!(
        committed == world.fixture_json(),
        "{} is stale ({} committed vs {} compiled bytes, digest {} vs {}); \
             regenerate with GTCSA_REGEN_WORLD_FIXTURE=1",
        path.display(),
        committed.len(),
        world.fixture_json().len(),
        fnv1a64(committed.as_bytes()),
        world.digest
    );
}

#[test]
fn density_table_covers_every_generated_chunk() {
    let world = compile();
    assert_eq!(
        world.density.len(),
        crate::city_chunks::building_lots()
            .generated_chunks()
            .count()
    );
    let seam = world
        .density
        .iter()
        .find(|row| row.chunk == SEAM_CHUNK)
        .expect("seam density row");
    assert!(seam.buildable_m2 > 0.0);
    assert!(seam.building_m2 > 0.0);
    assert!(seam.lots >= 8);
    assert!(
        seam.exceptions
            .iter()
            .any(|exception| exception.contains("corridor keep-out"))
    );
    // Waterfront chunks report their own exception instead of a fake 0%.
    assert!(
        world
            .density
            .iter()
            .any(|row| row.exceptions.iter().any(|e| e.starts_with("waterfront")))
    );
}

#[test]
fn palette_exposes_the_eight_non_building_content_types() {
    let palette = content_palette();
    assert!(
        palette.len() >= 8,
        "D6 publishes one facility per generated chunk, got {}",
        palette.len()
    );
    for row in &palette {
        assert_eq!(row["kind"], "facility");
        assert!(row["content"].is_string());
        assert!(!row["district"].as_str().unwrap_or_default().is_empty());
    }
    let ids: std::collections::BTreeSet<_> = palette
        .iter()
        .filter_map(|row| row["content"].as_str())
        .collect();
    assert_eq!(ids.len(), 8);
    let world = compile();
    assert_eq!(world.content_kinds_present().len(), 8);
}

#[test]
fn audit_covers_the_seam_and_one_unrelated_block() {
    let world = compile();
    assert_eq!(world.block_audits.len(), 2);
    let seam = world
        .block_audits
        .iter()
        .find(|row| row.chunk == SEAM_CHUNK)
        .expect("seam audit");
    assert!(seam.corridor_clear);
    assert_eq!(seam.corridor_conflicts, 0);
    let trial = world
        .block_audits
        .iter()
        .find(|row| row.chunk == TRIAL_CHUNK)
        .expect("trial audit");
    assert!(
        trial.corridor_clear,
        "trial block must not touch the corridor"
    );
    // The pre-existing lane conflicts are inventoried, not hidden.
    assert!(!world.lane_conflicts.is_empty());
    assert!(
        world
            .exceptions
            .iter()
            .any(|exception| exception.contains("lane conflicts citywide"))
    );
}

#[test]
fn d6_density_table_meets_the_plan_targets_or_publishes_a_reason() {
    let world = compile();
    assert_eq!(world.density.len(), 56);
    let mut checked = 0usize;
    for row in &world.density {
        let chunk = crate::city_chunks::building_lots()
            .chunk(row.chunk.0, row.chunk.1)
            .expect("density row has a lot chunk");
        if chunk.building_lots == 0 {
            assert_eq!(row.buildable_m2, 0.0, "{:?}", row.chunk);
            assert_eq!(row.required_lots, 0);
            assert!(
                row.exceptions
                    .iter()
                    .any(|exception| exception.starts_with("waterfront")),
                "{:?} is exempt without a waterfront reason",
                row.chunk
            );
            continue;
        }
        checked += 1;
        assert!(row.buildable_m2 > 0.0, "{:?}", row.chunk);
        assert_eq!(
            row.required_lots,
            required_lots(&row.district),
            "{:?} floor",
            row.chunk
        );
        assert!(
            row.lots >= row.required_lots,
            "{:?} has {} occupied lots, below the {} floor",
            row.chunk,
            row.lots,
            row.required_lots
        );
        let legacy_only = chunk.lots.iter().all(|lot| lot.id < chunk.fill_from);
        if row.footprint_pct > 45.0 {
            // The only allowed overshoot: the signed v0.2.3 parcels already
            // cover more than the ceiling, so D6 adds no mass there.
            assert!(
                legacy_only,
                "{:?} overshoots 45% with D6 parcels",
                row.chunk
            );
            assert!(
                row.exceptions
                    .iter()
                    .any(|exception| exception.contains("v0.2.3 parcels already cover")),
                "{:?} overshoots without a reason",
                row.chunk
            );
        } else {
            assert!(
                (20.0..=45.0).contains(&row.footprint_pct),
                "{:?} footprint {:.1}% is outside 20-45%",
                row.chunk,
                row.footprint_pct
            );
            assert!(
                !row.exceptions
                    .iter()
                    .any(|exception| exception.contains("below the 20%")
                        || exception.contains("v0.2.3 parcels already cover")),
                "{:?} still misses its target: {:?}",
                row.chunk,
                row.exceptions
            );
        }
        assert!((row.road_m2 + row.buildable_m2 - 16_384.0).abs() < 0.5);
        // The C2/D6 document and the compiler agree on buildable land,
        // except for the seam where the compiler also subtracts the revised
        // corridor keep-out.
        if row.chunk != SEAM_CHUNK {
            assert!(
                (row.buildable_m2 - chunk.buildable_m2).abs() <= 64.0,
                "{:?} buildable {} vs document {}",
                row.chunk,
                row.buildable_m2,
                chunk.buildable_m2
            );
        }
    }
    assert_eq!(checked, 49, "49 buildable generated chunks measured");
}

#[test]
fn d6_every_generated_chunk_is_populated_and_none_has_zero_lots() {
    let world = compile();
    for chunk in crate::city_chunks::building_lots().generated_chunks() {
        let coord = (chunk.cx, chunk.cz);
        let lots = world.lots_of(coord);
        assert!(
            !lots.is_empty(),
            "generated chunk {coord:?} is still an empty block"
        );
        if chunk.building_lots == 0 {
            assert!(
                world.buildings_of(coord).is_empty(),
                "waterfront chunk {coord:?} must stay building-free"
            );
            assert!(
                !world.content_of(coord).is_empty(),
                "waterfront chunk {coord:?} has no pier/park facility"
            );
        } else {
            assert!(
                world.buildings_of(coord).len() >= required_lots(&chunk.district),
                "chunk {coord:?} is under-populated"
            );
        }
        // D6 facilities are `kind = "facility"`, never counted as buildings.
        for lot in world.content_of(coord) {
            assert!(!lot.is_building());
        }
    }
    // The four authored hero chunks own no generated content at all.
    for chunk in crate::city_chunks::building_lots().authored_chunks() {
        let coord = (chunk.cx, chunk.cz);
        assert!(world.lots_of(coord).is_empty(), "hero {coord:?} has lots");
        assert!(
            world.content_of(coord).is_empty(),
            "hero {coord:?} has facilities"
        );
    }
}

#[test]
fn d6_parks_and_civic_facilities_cover_every_district_and_the_palette() {
    let world = compile();
    let mut by_district: std::collections::BTreeMap<
        String,
        std::collections::BTreeSet<&'static str>,
    > = std::collections::BTreeMap::new();
    for lot in &world.content {
        let PlanLotKind::Content(kind) = lot.kind else {
            continue;
        };
        by_district
            .entry(district_label(lot.chunk))
            .or_default()
            .insert(kind.id());
    }
    for district in [
        "Central",
        "Sheung Wan",
        "Admiralty",
        "Wan Chai",
        "Mid-Levels",
    ] {
        let kinds = by_district
            .get(district)
            .unwrap_or_else(|| panic!("{district} has no facilities"));
        assert!(
            kinds
                .iter()
                .any(|kind| matches!(*kind, "pocket_park" | "plaza")),
            "{district} has no park or plaza"
        );
        assert!(
            kinds.iter().any(|kind| {
                matches!(
                    *kind,
                    "police_station" | "fire_station" | "clinic" | "public_toilet"
                )
            }),
            "{district} has no accessible civic facility"
        );
    }
    assert_eq!(world.content_kinds_present().len(), 8);
    // The editor palette carries every kind with its facility tag.
    let palette = world.palette();
    for kind in ContentKind::ALL {
        let row = palette
            .iter()
            .find(|row| row["content"] == kind.id())
            .unwrap_or_else(|| panic!("{} missing from the palette", kind.id()));
        assert_eq!(row["kind"], "facility");
        assert!(row["archetype"].is_null());
        assert!(row["pos"].is_array());
        // Every facility samples an existing facade-atlas tile.
        assert!((kind.atlas_tile() as usize) < 16);
        assert_eq!(kind.atlas_tile(), kind.primary_material().atlas_tile());
    }
}

#[test]
fn d6_fill_lots_clear_the_corridor_parcels_and_roads() {
    let world = compile();
    let street = &world.street;
    // The two compiler-owned seam fill parcels never touch the signed slice.
    assert_eq!(world.fill.len(), SEAM_FILL_PARCELS.len());
    for fill in &world.fill {
        assert!(!fill.stable_id.contains(",-"), "{}", fill.stable_id);
        assert_eq!(fill.chunk, SEAM_CHUNK);
        assert!(fill.is_building());
        for other in world.seam_lots.iter().chain(world.content.iter()) {
            assert!(
                !polygons_overlap(&fill.corners(), &other.corners()),
                "{} overlaps {}",
                fill.stable_id,
                other.stable_id
            );
        }
        for corner in fill.corners() {
            let (station, lateral) = street.project(corner);
            if station >= street.start_station_m() && station <= street.end_station_m() {
                assert!(
                    lateral.abs() > street.keep_out_half_m() + 0.1,
                    "{} intrudes into the corridor at {lateral:.2} m",
                    fill.stable_id
                );
            }
            assert!(
                ground_height_at(corner.x, corner.y).is_some(),
                "{} stands off the ground plate",
                fill.stable_id
            );
        }
    }

    // Document-fed D6 parcels: no overlap with any parcel or facility, and
    // no carriageway under their footprint.
    let map = city_metamap();
    let mut lanes: Vec<(Vec2, Vec2, f32)> = Vec::new();
    for lane in &map.lanes {
        let Some((a, b)) = map.lane_ends(lane.id) else {
            continue;
        };
        lanes.push((Vec2::new(a.x, a.z), Vec2::new(b.x, b.z), lane.width_m * 0.5));
    }
    for chunk in crate::city_chunks::building_lots().generated_chunks() {
        let coord = (chunk.cx, chunk.cz);
        let all = world.lots_of(coord);
        for lot in &all {
            // D6-added fill parcels only: the D5 re-cut bays intentionally
            // share their parent's footprint, and authored content follows
            // the signed street frame.
            let parsed_id = lot
                .stable_id
                .rsplit('/')
                .next()
                .and_then(|tail| tail.parse::<u32>().ok());
            let is_fill = lot.stable_id.starts_with("v024/lot/fill/")
                || matches!(parsed_id, Some(id) if id >= chunk.fill_from);
            if !is_fill {
                continue;
            }
            for other in &all {
                if std::ptr::eq(lot, other) || lot.stable_id == other.stable_id {
                    continue;
                }
                assert!(
                    !polygons_overlap(&lot.corners(), &other.corners()),
                    "{} overlaps {}",
                    lot.stable_id,
                    other.stable_id
                );
            }
            if !lot.is_building() {
                continue;
            }
            let corners = lot.corners();
            for i in 0..5 {
                for j in 0..5 {
                    let point = corners[0]
                        + (corners[1] - corners[0]) * ((i as f32 + 0.5) / 5.0)
                        + (corners[3] - corners[0]) * ((j as f32 + 0.5) / 5.0);
                    for (a, b, half) in &lanes {
                        assert!(
                            distance_to_segment(point, *a, *b) >= *half,
                            "{} covers a carriageway",
                            lot.stable_id
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn d6_hero_chunks_and_every_authored_anchor_are_preserved() {
    let world = compile();
    for hero in [(-1, -1), (0, -1), (-1, 0), (0, 0)] {
        let chunk = crate::city_chunks::building_lots()
            .chunk(hero.0, hero.1)
            .expect("hero chunk document");
        assert!(chunk.authored);
        assert_eq!(chunk.building_lots, 0);
        assert!(chunk.lots.is_empty());
        assert!(chunk.facilities.is_empty());
        assert!(crate::city_chunks::archetypes::is_hero_chunk(
            hero.0, hero.1
        ));
        assert!(world.lots_of(hero).is_empty());
        assert!(world.content_of(hero).is_empty());
    }
    // Every authored anchor resolves by id to the exact shipped pose.
    for anchor in crate::map_hk_cyberpunk::EXTRACTION_ANCHORS
        .iter()
        .chain(crate::map_hk_cyberpunk::HIGH_VALUE_LOOT_ANCHORS.iter())
    {
        let resolved = resolve_world_anchor(anchor.id).expect("anchor resolves");
        assert_eq!(resolved.pos, anchor.pos, "{} moved", anchor.id);
        assert_eq!(
            world.ledger_row(anchor.id).map(|row| row.status),
            Some(MigrationStatus::Direct)
        );
    }
    for anchor in crate::map_hk_cyberpunk::v022_gta_anchors::all_anchors_raw() {
        let resolved = resolve_world_anchor(anchor.id).expect("GTA anchor resolves");
        assert_eq!(resolved.pos, anchor.pos, "{} moved", anchor.id);
    }
    // The new D6 lots never alias or retire an authored anchor id.
    for lot in &world.fill {
        assert!(resolve_world_anchor(&lot.stable_id).is_some());
    }
}

#[test]
fn d6_regeneration_is_deterministic_and_document_ids_are_stable() {
    // Two independent compiles produce the same fixture and digest (the
    // canonical regeneration contract).
    let first = build_world();
    let second = build_world();
    assert_eq!(first.fixture_json(), second.fixture_json());
    assert_eq!(first.digest(), second.digest());
    // The committed lot document is what both compiles consumed, and every
    // D6 lot and facility id is unique across the city.
    let mut ids = std::collections::BTreeSet::new();
    for chunk in crate::city_chunks::building_lots().generated_chunks() {
        for lot in &chunk.lots {
            assert!(ids.insert(legacy_lot_id((chunk.cx, chunk.cz), lot.id)));
        }
        for facility in &chunk.facilities {
            assert!(ids.insert(format!(
                "v024/facility/{}/{}_{}_{}",
                facility.kind, chunk.cx, chunk.cz, facility.id
            )));
        }
    }
    let world = compile();
    let mut compiled_ids = std::collections::BTreeSet::new();
    for lot in world
        .seam_lots
        .iter()
        .chain(world.fill.iter())
        .chain(world.content.iter())
    {
        assert!(
            compiled_ids.insert(lot.stable_id.clone()),
            "duplicate compiled id {}",
            lot.stable_id
        );
    }
    let document = crate::city_chunks::building_lots();
    let expected: usize = document
        .generated_chunks()
        .map(|chunk| chunk.lots.len() + chunk.facilities.len())
        .sum();
    assert_eq!(ids.len(), expected);
}

fn route_samples(route: &PublishedRoute) -> Vec<Vec2> {
    let mut out = Vec::new();
    for pair in route.points.windows(2) {
        let a = Vec2::new(pair[0].0, pair[0].1);
        let b = Vec2::new(pair[1].0, pair[1].1);
        let steps = ((a.distance(b) / 2.0).ceil() as usize).max(1);
        for index in 0..=steps {
            out.push(a.lerp(b, index as f32 / steps as f32));
        }
    }
    out
}

fn chunk_of_point(point: Vec2) -> (i16, i16) {
    (
        (point.x / CITY_CHUNK_SIZE_M).floor() as i16,
        (point.y / CITY_CHUNK_SIZE_M).floor() as i16,
    )
}

#[test]
fn w3_frontage_audit_measures_the_seam_and_the_trial_block() {
    let world = compile();
    let seam = world
        .frontage
        .iter()
        .find(|row| row.chunk == SEAM_CHUNK)
        .expect("seam frontage row");
    let trial = world
        .frontage
        .iter()
        .find(|row| row.chunk == TRIAL_CHUNK)
        .expect("trial frontage row");
    for row in [seam, trial] {
        assert!(
            row.eligible_m2 > 0.0,
            "{:?} has no buildable land",
            row.chunk
        );
        assert!(row.excluded_m2 > 0.0);
        assert!(!row.excluded_reasons.is_empty());
        assert!(
            row.buildable_frontage_m > 100.0,
            "{:?} frontage {:.1} m",
            row.chunk,
            row.buildable_frontage_m
        );
        // Every generated chunk still shows lanes the minimap draws but no
        // ribbon mesh covers: the honest "unreadable on foot" measurement.
        assert!(row.minimap_only_road_m > 0.0);
        assert!(!row.minimap_only_lanes.is_empty());
    }
    // The signed D5 seam is deliberately left alone.
    assert_eq!(seam.massing_lots, 0);
    assert!(
        seam.excluded_reasons
            .iter()
            .any(|reason| reason.contains("keep-out"))
    );
    assert!(
        seam.blank_runs > 0,
        "the seam must record its open frontage honestly"
    );
    // The trial block is extended with contiguous frontage.
    assert!(
        trial.massing_lots >= 2,
        "trial block gained {} parcels",
        trial.massing_lots
    );
    assert!(trial.covered_frontage_m > trial.base_covered_frontage_m);
    assert!(trial.entrances > trial.base_entrances);
    // Citywide the pass raises coverage on the same buildable land.
    let base: f32 = world
        .frontage
        .iter()
        .map(|row| row.base_covered_frontage_m)
        .sum();
    let now: f32 = world
        .frontage
        .iter()
        .map(|row| row.covered_frontage_m)
        .sum();
    let total: f32 = world
        .frontage
        .iter()
        .map(|row| row.buildable_frontage_m)
        .sum();
    assert!(
        now > base * 1.5,
        "frontage coverage {base:.0} -> {now:.0} m"
    );
    assert!(
        now / total >= 0.15,
        "citywide covered frontage is only {:.1}%",
        now / total * 100.0
    );
    // No massing on the waterfront or the signed seam slice.
    for row in &world.frontage {
        let waterfront = crate::city_chunks::building_lots()
            .chunk(row.chunk.0, row.chunk.1)
            .is_some_and(|entry| entry.building_lots == 0);
        if waterfront || row.chunk == SEAM_CHUNK {
            assert_eq!(row.massing_lots, 0, "{:?}", row.chunk);
        }
    }
}

#[test]
fn w3_massing_parcels_extend_blocks_and_stay_clear() {
    let world = compile();
    assert!(
        world.massing.len() >= 100,
        "only {} massing parcels",
        world.massing.len()
    );
    let lanes = city_lane_segments();
    let anchors = anchor_points();
    let mut ids = std::collections::BTreeSet::new();
    for lot in &world.massing {
        assert!(
            ids.insert(lot.stable_id.clone()),
            "duplicate massing id {}",
            lot.stable_id
        );
        assert_eq!(lot.source, LotSource::Massing);
        let is_landmark = lot.stable_id.starts_with("v025/landmark/");
        let poly = lot.corners();
        assert!(
            rect_inside_chunk(&poly, lot.chunk, W3_CHUNK_MARGIN_M - 0.01),
            "{} escapes its chunk",
            lot.stable_id
        );
        assert!(
            !contains_any(&poly, &anchors),
            "{} swallows an authored anchor",
            lot.stable_id
        );
        for lane in lanes
            .iter()
            .filter(|lane| lane_near_chunk(lane, lot.chunk, 40.0))
        {
            for u in [0.1_f32, 0.5, 0.9] {
                for v in [0.1_f32, 0.5, 0.9] {
                    let point = poly[0] + (poly[1] - poly[0]) * u + (poly[3] - poly[0]) * v;
                    assert!(
                        distance_to_segment(point, lane.a, lane.b) >= lane.half_width_m + 5.5,
                        "{} enters lane {}",
                        lot.stable_id,
                        lane.id
                    );
                }
            }
        }
        // No neighbouring parcel may share footprint area with it.
        let others = world.lots_of(lot.chunk);
        for other in &others {
            if other.stable_id == lot.stable_id {
                continue;
            }
            assert!(
                polygon_distance(&poly, &other.corners()) > 0.05,
                "{} overlaps {}",
                lot.stable_id,
                other.stable_id
            );
        }
        // Every street-frontage parcel touches a block instead of dotting
        // land; landmarks are deliberately standalone towers.
        if !is_landmark {
            let touching = others.iter().any(|other| {
                other.stable_id != lot.stable_id
                    && polygon_distance(&poly, &other.corners()) <= W3_CONTIGUITY_M + 0.01
            });
            assert!(touching, "{} is an isolated filler box", lot.stable_id);
        }
    }
}

#[test]
fn w3_landmarks_anchor_five_district_skylines() {
    let world = compile();
    assert_eq!(world.landmarks.len(), 5);
    let districts: std::collections::BTreeSet<&str> = world
        .landmarks
        .iter()
        .map(|landmark| landmark.district)
        .collect();
    assert_eq!(districts.len(), 5);
    for landmark in &world.landmarks {
        assert!(
            landmark.height_m >= W3_LANDMARK_HEIGHT_M,
            "{} is only {:.0} m",
            landmark.id,
            landmark.height_m
        );
        let resolved = resolve_world_anchor(landmark.id).expect("landmark id resolves");
        assert!((resolved.pos.x - landmark.center.x).abs() < 0.01);
        assert!((resolved.pos.z - landmark.center.y).abs() < 0.01);
        let tall_in_chunk = world
            .buildings_of(landmark.chunk)
            .iter()
            .filter(|lot| lot.height_m >= W3_LANDMARK_HEIGHT_M)
            .count();
        assert!(
            tall_in_chunk >= 1,
            "{} left {:?} without a skyline anchor",
            landmark.id,
            landmark.chunk
        );
    }
}

#[test]
fn w3_walk_and_taxi_routes_cross_the_hero_boundary() {
    let world = compile();
    assert_eq!(ROUTES.len(), 2);
    for route in ROUTES {
        assert!(route.points.len() >= 2);
        let start = Vec2::new(route.points[0].0, route.points[0].1);
        let end = Vec2::new(
            route.points.last().unwrap().0,
            route.points.last().unwrap().1,
        );
        assert!(
            start.x >= HERO_ENVELOPE_MIN.x
                && start.x <= HERO_ENVELOPE_MAX.x
                && start.y >= HERO_ENVELOPE_MIN.z
                && start.y <= HERO_ENVELOPE_MAX.z,
            "{} does not start in the hero block",
            route.id
        );
        assert!(
            end.x < HERO_ENVELOPE_MIN.x || end.y < HERO_ENVELOPE_MIN.z,
            "{} never leaves the hero block",
            route.id
        );
        assert!(route.crosses.contains(&"seam_chunk"));
    }
    // The walk route threads the sidewalk band without entering a building.
    for point in route_samples(&WALK_ROUTE) {
        let chunk = chunk_of_point(point);
        for lot in world.buildings_of(chunk) {
            assert!(
                !point_in_polygon(point, lot.corners().as_slice()),
                "walk route enters {} at {point:?}",
                lot.stable_id
            );
        }
    }
    // The taxi route stays inside a published lane corridor.
    let lanes = city_lane_segments();
    for point in route_samples(&TAXI_ROUTE) {
        let clearance = lanes
            .iter()
            .filter(|lane| lane_near_chunk(lane, chunk_of_point(point), 40.0))
            .map(|lane| distance_to_segment(point, lane.a, lane.b) - lane.half_width_m)
            .fold(f32::MAX, f32::min);
        assert!(
            clearance <= 4.0,
            "taxi route leaves the lane network at {point:?} ({clearance:.1} m)"
        );
    }
}

#[test]
fn w3_density_rows_publish_massing_and_exclusions() {
    let world = compile();
    for row in &world.density {
        let count = world
            .massing
            .iter()
            .filter(|lot| lot.chunk == row.chunk)
            .count();
        assert_eq!(row.massing_lots, count, "{:?}", row.chunk);
        if row.massing_lots > 0 {
            assert!(
                row.footprint_pct <= W3_FOOTPRINT_CAP_PCT + 0.6,
                "{:?} massing pushes footprint to {:.1}%",
                row.chunk,
                row.footprint_pct
            );
            assert!(
                row.exceptions
                    .iter()
                    .any(|exception| exception.contains("W3 massing adds")),
                "{:?} omits its massing exception",
                row.chunk
            );
        }
        if row.buildable_m2 > 0.0 && row.massing_lots == 0 {
            assert!(
                row.exceptions.iter().any(|exception| {
                    exception.contains("no W3 massing")
                        || exception.contains("waterfront")
                        || exception.contains("corridor")
                }),
                "{:?} gained no massing without a published reason: {:?}",
                row.chunk,
                row.exceptions
            );
        }
    }
}

#[test]
fn w3_regeneration_is_deterministic_for_massing_and_frontage() {
    let first = build_world();
    let second = build_world();
    assert_eq!(first.digest(), second.digest());
    assert_eq!(first.fixture_json(), second.fixture_json());
    let ids = |world: &CompiledWorld| -> Vec<String> {
        world
            .massing
            .iter()
            .map(|lot| lot.stable_id.clone())
            .collect()
    };
    assert_eq!(ids(&first), ids(&second));
    assert_eq!(first.massing.len(), second.massing.len());
    let audit = |world: &CompiledWorld| -> Vec<(i16, i16, f32, f32)> {
        world
            .frontage
            .iter()
            .map(|row| {
                (
                    row.chunk.0,
                    row.chunk.1,
                    row.covered_frontage_m,
                    row.longest_blank_m,
                )
            })
            .collect()
    };
    assert_eq!(audit(&first), audit(&second));
}

#[test]
fn accepted_districts_compile_all_sixty_chunk_dispositions() {
    let world = compile();
    let districts = &world.districts;
    assert_eq!(
        districts.accepted,
        vec![
            "sheung_wan".to_string(),
            "central".to_string(),
            "admiralty".to_string(),
            "wan_chai".to_string(),
            "mid_levels".to_string()
        ]
    );
    for (district, count) in ACCEPTED_DISTRICT_CHUNKS {
        assert_eq!(districts.chunk_count(district), count, "{district}");
    }
    assert_eq!(districts.chunks.len(), 60);
    let coords: BTreeSet<(i16, i16)> = districts.chunks.iter().map(|row| row.coord).collect();
    assert_eq!(coords.len(), 60, "no chunk may be claimed twice");
    for (disposition, count) in [
        ("reworked", 44_usize),
        ("excluded", 7),
        ("retained", 5),
        ("public_open_space", 4),
    ] {
        assert_eq!(
            districts.disposition_counts.get(disposition).copied(),
            Some(count),
            "{disposition} rows"
        );
    }
    assert_eq!(districts.parcels.len(), 39);
    assert_eq!(districts.entrances.len(), 81);
    assert_eq!(districts.voids.len(), 39);
    for row in &districts.chunks {
        assert!(!row.disposition.is_empty());
        if row.disposition == "reworked" {
            assert!(
                !row.recipes.is_empty(),
                "reworked chunk {:?} publishes no recipe",
                row.coord
            );
        }
    }
    let document: Value = serde_json::from_str(world.fixture_json()).expect("fixture json");
    assert_eq!(
        document["districts"]["chunks"].as_array().unwrap().len(),
        60
    );
    assert_eq!(document["districts"]["chunk_counts"]["wan_chai"], 20);
    assert_eq!(document["districts"]["chunk_counts"]["mid_levels"], 16);
    assert_eq!(
        document["districts"]["disposition_counts"]["public_open_space"],
        4
    );
}

#[test]
fn d5_leg_b_wall_is_reserved_without_an_intruding_lane_route_or_building() {
    let world = compile();
    let wall = world
        .districts
        .structures
        .iter()
        .find(|row| row.id == D5_WALL_ID)
        .expect("the D5 leg-B wall must stay compiled");
    assert_eq!(wall.owner, "d5");
    assert_eq!(wall.status, "proposed");
    assert_eq!(wall.openings, 0);
    assert_eq!(wall.ports, 0);
    assert!((wall.base_y_m - 0.1).abs() < 1e-4);
    assert!((wall.top_y_m - 6.0).abs() < 1e-4);
    assert!((wall.thickness_m - 1.2).abs() < 1e-4);
    assert!((wall.half.x - 0.6).abs() < 1e-4);
    assert!((wall.half.z - 64.0).abs() < 1e-4);
    // The compiler runs this assert while building; running it again here
    // keeps the evidence explicit and fails on a future input drift.
    assert_reserved_structures_clear(world);
    let min = Vec2::new(D5_WALL_MIN.0, D5_WALL_MIN.1) + Vec2::splat(1e-3);
    let max = Vec2::new(D5_WALL_MAX.0, D5_WALL_MAX.1) - Vec2::splat(1e-3);
    for parcel in &world.districts.parcels {
        assert!(
            !polygon_hits_aabb(&parcel.polygon, min, max),
            "district parcel {} intrudes the reserved wall",
            parcel.id
        );
    }
    for route in &world.districts.routes {
        for pair in route.points.windows(2) {
            assert!(
                !segment_hits_aabb(pair[0], pair[1], min, max),
                "district route {} intrudes the reserved wall",
                route.id
            );
        }
    }
    for lane in &world.road_lanes {
        for pair in lane.points.windows(2) {
            assert!(
                !segment_hits_aabb(
                    Vec2::new(pair[0].x, pair[0].z),
                    Vec2::new(pair[1].x, pair[1].z),
                    min,
                    max
                ),
                "meshed lane {} intrudes the reserved wall",
                lane.id
            );
        }
    }
}

#[test]
fn one_sampled_station_table_resolves_every_signed_port() {
    let world = compile();
    let table = world.districts.stations;
    assert_eq!(table.step_m, crate::metamap::schema::STATION_SAMPLE_M);
    assert!(table.rows.len() > 2_000, "table rows {}", table.rows.len());
    assert_eq!(world.districts.ports_resolved, 20);
    let spines = crate::metamap::schema::plan_spines();
    let sampled_edges: BTreeSet<&str> = table.rows.iter().map(|row| row.edge_id.as_str()).collect();
    assert_eq!(sampled_edges.len(), spines.edges.len());
    for edge in &spines.edges {
        let stations: Vec<f32> = table.rows_for(&edge.id).map(|row| row.station_m).collect();
        assert!(stations.len() >= 2, "{} has no sample", edge.id);
        assert!(
            stations.windows(2).all(|pair| pair[0] <= pair[1]),
            "{} samples are not sorted",
            edge.id
        );
        let residual = table
            .position_at(&edge.id, edge.length_m)
            .expect("edge end samples");
        assert!(
            Vec3::from(residual).distance(Vec3::new(
                edge.controls_x_y_z_m.last().unwrap()[0],
                edge.controls_x_y_z_m.last().unwrap()[1],
                edge.controls_x_y_z_m.last().unwrap()[2]
            )) < 0.01,
            "{} end sample drifted",
            edge.id
        );
    }
    let document: Value = serde_json::from_str(world.fixture_json()).expect("fixture json");
    assert_eq!(
        document["sampled_stations"]["columns"],
        serde_json::to_value(SAMPLED_STATION_COLUMNS).unwrap()
    );
    assert_eq!(document["sampled_stations"]["row_count"], table.rows.len());
}

#[test]
fn district_compilation_preserves_the_v025_world_budgets() {
    let world = compile();
    assert_eq!(world.road_lanes.len(), 778, "meshed lane runs");
    assert_eq!(world.massing.len(), 142, "district parcels");
    assert_eq!(
        world
            .frontage
            .iter()
            .map(|row| row.entrances)
            .sum::<usize>(),
        339,
        "frontage entrances"
    );
    let document: Value = serde_json::from_str(world.fixture_json()).expect("fixture json");
    assert_eq!(document["lots"].as_array().unwrap().len(), 219);
    assert_eq!(world.districts.chunks.len(), 60);
    // The district rows add compiled ids; they do not replace a lot, so the
    // citywide detail budget is untouched.
    assert_eq!(
        document["massing"]["parcels"].as_array().unwrap().len(),
        142
    );
}
// `cargo test` build so the test-only W3 pilot is active in both runs.
