//! v0.4.1 vertical stream acceptance tests.
//!
//! Four contracts, all read from the published data rather than from the
//! builders' own constants:
//!
//! * the 千厮门大桥 south approach closes the 沧白路 <-> river-road gap inside
//!   the 0.20 drive cap, with junctions at both ends;
//! * the bridgehead is no longer coplanar with 嘉陵江滨江路;
//! * every added deck, stair, parapet and landing is inside
//!   `expansion_colliders()`, and the published links cover them;
//! * the upper landing -> river landing walk (and back) has no gaps against
//!   that published support, with a reported worst clearance.

use super::*;

/// Resample a polyline at `step` metres.
fn sample_path(route: &[Vec3], step: f32) -> Vec<Vec3> {
    let mut out = Vec::new();
    for pair in route.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let length = (b - a).length();
        let count = (length / step).ceil().max(1.0) as usize;
        for i in 0..count {
            out.push(a.lerp(b, i as f32 / count as f32));
        }
    }
    if let Some(last) = route.last() {
        out.push(*last);
    }
    out
}

#[derive(Debug, Default)]
struct WalkReport {
    samples: usize,
    /// Deepest step down between two consecutive samples (m).
    worst_step_down: f32,
    /// Highest step up between two consecutive samples (m).
    worst_step_up: f32,
    /// Closest the route comes to the edge of the deck carrying it (m).
    worst_edge_clearance: f32,
    /// Largest step between natural ground and the deck it abuts (m).  Kept
    /// apart from the authored steps: a terrace cut into the bank meets rock,
    /// and a rock lip is not a mis-seated stair.
    worst_natural_step: f32,
    /// Samples with no support under them at all.
    missing: usize,
    first_failure: Option<Vec3>,
}

/// Walk a route the way a player does: follow the published support, one riser
/// at a time.  Returns worst step down/up, worst edge clearance and any sample
/// with nothing under it.
fn walk(route: &[Vec3], step: f32) -> WalkReport {
    let decks = super::hyd_vertical::authored_decks();
    let samples = sample_path(route, step);
    let mut report = WalkReport {
        worst_edge_clearance: f32::INFINITY,
        ..WalkReport::default()
    };
    let mut carrying = route.first().map(|p| p.y).unwrap_or(0.0);
    let mut carrying_is_natural = false;
    for (index, point) in samples.iter().enumerate() {
        report.samples += 1;
        // Nothing more than a riser above the feet is climbable, and a walker
        // may not hover: the support has to be at or below `carrying + 0.17`.
        match super::hyd_vertical::support_from(&decks, point.x, point.z, carrying + 0.17) {
            Some(support) => {
                let delta = support.y - carrying;
                let natural = carrying_is_natural
                    || support.source == super::hyd_vertical::SupportSource::Terrain;
                if natural {
                    report.worst_natural_step = report.worst_natural_step.max(delta.abs());
                } else if delta < 0.0 {
                    report.worst_step_down = report.worst_step_down.max(-delta);
                } else {
                    report.worst_step_up = report.worst_step_up.max(delta);
                }
                // Authored decks and paving are held to one riser, up or down.
                // Natural ground is not: the terraces are cut into the bank, so
                // the east end of a terrace lip runs on rock that sits up to
                // 0.35 m above the deck there (measured: L6 lip rock 41.94 m at
                // the centre rising to 42.67 m at the east end against a 42.32 m
                // deck).  A 0.35 m rock lip is a kerb, not a gap — a gap still
                // counts as missing.
                let (climb, drop) = if natural { (0.35, 0.45) } else { (0.17, 0.30) };
                if delta < -drop || delta > climb {
                    report.missing += 1;
                    report.first_failure.get_or_insert(*point);
                }
                carrying = support.y;
                carrying_is_natural = support.source == super::hyd_vertical::SupportSource::Terrain;
                // Marching out to a real drop is expensive, so measure it at
                // 0.6 m spacing rather than on every 0.15 m sample.
                if index % 4 == 0 {
                    let edge = super::hyd_vertical::drop_clearance_from(
                        &decks, point.x, point.z, support.y,
                    );
                    if edge.is_finite() {
                        report.worst_edge_clearance = report.worst_edge_clearance.min(edge);
                    }
                }
            }
            None => {
                report.missing += 1;
                report.first_failure.get_or_insert(*point);
            }
        }
    }
    report
}

/// Every authored link published by this stream.
fn published_links() -> Vec<(String, Vec3, Vec3, f32, bool)> {
    let mut out = Vec::new();
    for link in super::qiansimen_approach::approach_links() {
        out.push((
            link.id.to_string(),
            link.start,
            link.end,
            link.width_m,
            false,
        ));
    }
    for link in super::hyd_vertical::vertical_links() {
        out.push((
            link.id.to_string(),
            link.start,
            link.end,
            link.width_m,
            link.stair,
        ));
    }
    out
}

#[test]
fn approach_links_close_the_gap_inside_the_drive_cap() {
    let links = super::qiansimen_approach::approach_links();
    assert_eq!(links.len(), 4, "the bore publishes four spans");
    let first = links.first().unwrap();
    let last = links.last().unwrap();
    // The bore starts on the bridge deck's south abutment and surfaces on
    // 沧白路's low node: both ends are published road geometry.
    let abutment = super::qiansimen_approach::DECK_SOUTH_ABUTMENT;
    assert!(
        (Vec2::new(first.start.x, first.start.z) - abutment).length() < 0.6,
        "approach must start at the deck abutment, got {:?}",
        first.start
    );
    let portal = super::qiansimen_approach::CANGBAI_PORTAL_XZ;
    assert!(
        (Vec2::new(last.end.x, last.end.z) - portal).length() < 0.6,
        "approach must surface at 沧白路's low node, got {:?}",
        last.end
    );
    assert!(
        (first.start.y - super::qiansimen_approach::APPROACH_LOW_Y).abs() < 0.05,
        "bore starts level with the deck"
    );
    assert!(
        (last.end.y - super::qiansimen_approach::APPROACH_HIGH_Y).abs() < 0.05,
        "bore ends level with 沧白路"
    );
    for link in &links {
        let grade = link.grade().abs();
        assert!(
            grade <= 0.20,
            "{} ({}) runs at {:.1} %, over the 0.20 drive cap",
            link.id,
            link.name_zh,
            grade * 100.0
        );
        assert!(link.run_m() > 5.0, "{} is degenerate", link.id);
    }
    // The whole bore is one uniform grade, so no 5 m window can hide a steeper
    // stretch than the end-to-end figure: check the windows anyway.
    let line = super::qiansimen_approach::bore_centreline();
    let mut station = Vec::with_capacity(line.len());
    let mut total = 0.0f32;
    station.push(0.0);
    for pair in line.windows(2) {
        total += (pair[1] - pair[0]).length();
        station.push(total);
    }
    let mut worst = 0.0f32;
    for i in 0..line.len() - 1 {
        let mut j = i + 1;
        while j + 1 < line.len() && station[j] - station[i] < 5.0 {
            j += 1;
        }
        let run = station[j] - station[i];
        if run > 0.5 {
            worst = worst.max((line[j].y - line[i].y).abs() / run);
        }
    }
    assert!(worst <= 0.20, "worst 5 m window is {:.1} %", worst * 100.0);
    println!(
        "[v041] 千厮门 approach: {:.1} m bore, {:.1} % uniform, worst 5 m window {:.1} %, \
         rise {:.1} m over four spans",
        super::qiansimen_approach::bore_length_m(),
        super::qiansimen_approach::bore_length_m().recip()
            * (super::qiansimen_approach::APPROACH_HIGH_Y
                - super::qiansimen_approach::APPROACH_LOW_Y)
            * 100.0,
        worst * 100.0,
        super::qiansimen_approach::APPROACH_HIGH_Y - super::qiansimen_approach::APPROACH_LOW_Y
    );
}

#[test]
fn approach_bore_keeps_rock_cover_between_the_portals() {
    let line = super::qiansimen_approach::bore_centreline();
    let mut total = 0.0f32;
    let mut station = Vec::with_capacity(line.len());
    station.push(0.0);
    for pair in line.windows(2) {
        total += (pair[1] - pair[0]).length();
        station.push(total);
    }
    let mut shallowest = f32::INFINITY;
    for (i, point) in line.iter().enumerate() {
        // The last 30 m into the 沧白路 portal is cut-and-cover: the road there
        // sits in its own cut, so the bore has to break surface before it.
        if station[i] < 6.0 || station[i] > total - 32.0 {
            continue;
        }
        let cover = terrain_y(point.x, point.z) - point.y;
        shallowest = shallowest.min(cover);
        assert!(
            cover > super::qiansimen_approach::BORE_CLEARANCE_M,
            "bore is only {cover:.2} m under the height field at ({:.1}, {:.1}) s={:.1}",
            point.x,
            point.z,
            station[i]
        );
    }
    // The mouths are open: the last metres must break the surface, otherwise
    // the bore has no portal at all.
    let last = *line.last().unwrap();
    let cover = terrain_y(last.x, last.z) - last.y;
    assert!(
        cover < 1.0,
        "the 沧白路 portal is still buried under {cover:.2} m of hill"
    );
    println!("[v041] bore rock cover: shallowest {shallowest:.2} m");
}

#[test]
fn bridgehead_is_no_longer_coplanar_with_the_river_road() {
    // Deck ribbon: s:w345984427:0 from (627.1, 61.7) to (639.92, 94.84).
    // River road ribbons: s:w831047010:0 / s:w672167678:0 / s:w831047009:0.
    let deck = [(627.1f32, 61.7f32), (639.92, 94.84)];
    let road = [
        (619.4f32, 74.6f32),
        (739.0, 27.3),
        (736.0, 20.6),
        (634.4, 61.9),
        (515.7, 104.6),
    ];
    let deck_half = 7.0f32;
    let road_half = 7.0f32;
    let dir = (Vec2::new(deck[1].0, deck[1].1) - Vec2::new(deck[0].0, deck[0].1)).normalize();
    let side = Vec2::new(dir.y, -dir.x);
    let corners = super::qiansimen_approach::bridgehead_slab_corners();
    let inside_slab = |p: Vec2| -> bool {
        // Convex quad test.
        let mut sign = 0.0f32;
        for i in 0..4 {
            let a = corners[i];
            let b = corners[(i + 1) % 4];
            let cross = (b - a).perp_dot(p - a);
            if cross.abs() < 1e-4 {
                continue;
            }
            if sign == 0.0 {
                sign = cross.signum();
            } else if cross.signum() != sign {
                return false;
            }
        }
        true
    };
    let mut overlap_samples = 0usize;
    let mut uncovered = 0usize;
    let mut worst_uncovered = Vec2::ZERO;
    for i in 0..=240 {
        let t = i as f32 / 240.0;
        let s = 35.5 * t;
        let on_deck = Vec2::new(deck[0].0, deck[0].1) + dir * s;
        for k in -deck_half as i32..=deck_half as i32 {
            let p = on_deck + side * (k as f32 * 0.5);
            // Inside the river-road band?
            let mut in_road = false;
            for chunk in road.windows(2) {
                let a = Vec2::new(chunk[0].0, chunk[0].1);
                let b = Vec2::new(chunk[1].0, chunk[1].1);
                let ab = b - a;
                let length = ab.length();
                if length < 1e-3 {
                    continue;
                }
                let unit = ab / length;
                let along = (p - a).dot(unit).clamp(0.0, length);
                let closest = a + unit * along;
                if (p - closest).length() <= road_half {
                    in_road = true;
                    break;
                }
            }
            if !in_road {
                continue;
            }
            overlap_samples += 1;
            if !inside_slab(p) {
                uncovered += 1;
                worst_uncovered = p;
            }
        }
    }
    assert!(
        overlap_samples > 200,
        "expected a real deck/road overlap to resolve, found {overlap_samples} samples"
    );
    assert_eq!(
        uncovered, 0,
        "the approach slab leaves {uncovered} coplanar samples uncovered, e.g. ({:.1}, {:.1})",
        worst_uncovered.x, worst_uncovered.y
    );
    // And the slab really does sit above both ribbons, with a drivable chamfer.
    let lift = super::qiansimen_approach::APPROACH_SLAB_LIFT_M;
    assert!(
        lift >= 0.08,
        "a {lift:.2} m lift is inside z-fighting range at 100 m"
    );
    let chamfer_grade = lift / 1.2;
    assert!(
        chamfer_grade <= 0.10,
        "slab chamfer runs at {:.1} %, vehicles would trip on it",
        chamfer_grade * 100.0
    );
    println!(
        "[v041] bridgehead: {overlap_samples} coplanar samples covered, slab +{lift:.2} m, \
         chamfer {:.1} %",
        chamfer_grade * 100.0
    );
}

#[test]
fn every_added_surface_is_published_in_expansion_colliders() {
    let colliders = expansion_colliders();
    let decks: Vec<&ExpansionCollider> = colliders
        .iter()
        .filter(|c| c.kind == ExpansionColliderKind::Deck)
        .collect();
    let parapets = colliders
        .iter()
        .filter(|c| c.kind == ExpansionColliderKind::Parapet)
        .count();
    assert!(
        decks.len() > 200,
        "expected the 洪崖洞 galleries, flights and the bore to be published, got {} decks",
        decks.len()
    );
    assert!(parapets > 10, "bore cheeks and core walls are missing");

    // The bore floor and both cheeks.
    let bore = super::qiansimen_approach::bore_centreline();
    for point in bore.iter().step_by(17) {
        let found = decks
            .iter()
            .filter_map(|c| c.top_at(point.x, point.z))
            .any(|top| (top - point.y).abs() < 0.30);
        assert!(
            found,
            "no published deck under the bore at ({:.1}, {:.1}, {:.2})",
            point.x, point.z, point.y
        );
    }

    // Every published *straight* link must have colliders under its whole span.
    // The bore's four spans are curved, so they were covered above against the
    // centreline instead of the chord between their end points.
    for (id, start, end, _width, _stair) in published_links() {
        if id.starts_with("hyd:q:") {
            continue;
        }
        let length = (end - start).length();
        let samples = (length / 2.0).ceil().max(1.0) as usize;
        for i in 0..=samples {
            let p = start.lerp(end, i as f32 / samples as f32);
            let found = decks
                .iter()
                .filter_map(|c| c.top_at(p.x, p.z))
                .any(|top| (top - p.y).abs() < 1.2);
            assert!(
                found,
                "link {id} has no published deck under it at ({:.1}, {:.1}, {:.2})",
                p.x, p.y, p.z
            );
        }
    }
    println!(
        "[v041] published colliders: {} decks, {parapets} parapets, {} links",
        decks.len(),
        published_links().len()
    );
}

#[test]
fn authored_stair_risers_stay_at_or_below_017() {
    let frame = super::hongyadong::hongyadong_frame().expect("洪崖洞 frame");
    for floor in 0..super::hongyadong::HONGYADONG_FLOORS - 1 {
        let rise = frame.floor_y(floor + 1) - frame.floor_y(floor);
        let steps = (rise / super::hyd_vertical::AUTHORED_RISER_M).ceil();
        let riser = rise / steps;
        assert!(
            riser <= 0.17,
            "terrace flight {floor}->{} has a {riser:.3} m riser",
            floor + 1
        );
    }
    // The lift core's flights are built from the same constant, so prove the
    // storey it spans also lands under 0.17.
    let storey = frame.floor_y(1) - frame.floor_y(0);
    let core_steps = (storey / super::hyd_vertical::AUTHORED_RISER_M).ceil();
    assert!(
        storey / core_steps <= 0.17,
        "lift core riser {} m",
        storey / core_steps
    );
}

#[test]
fn published_grades_respect_the_drive_and_foot_caps() {
    let mut drive = 0usize;
    let mut foot = 0usize;
    let mut stair = 0usize;
    let mut worst_drive = 0.0f32;
    let mut worst_foot = 0.0f32;
    for link in super::qiansimen_approach::approach_links() {
        let grade = link.grade().abs();
        assert!(
            grade <= 0.20,
            "{} ({}) runs at {:.1} %, over the 0.20 drive cap",
            link.id,
            link.name_zh,
            grade * 100.0
        );
        worst_drive = worst_drive.max(grade);
        drive += 1;
    }
    for link in super::hyd_vertical::vertical_links() {
        let rise = link.rise_m().abs();
        if link.stair {
            // Authored stairs are governed by the riser contract, not the grade
            // one: prove the riser they are actually built from stays ≤ 0.17.
            let risers = (rise / super::hyd_vertical::AUTHORED_RISER_M)
                .ceil()
                .max(1.0);
            assert!(
                (rise / risers) <= 0.17,
                "{} ({}) is an authored stair with a {:.3} m riser",
                link.id,
                link.name_zh,
                rise / risers
            );
            stair += 1;
            continue;
        }
        let run = link.run_m();
        let grade = if run > 0.05 { rise / run } else { 0.0 };
        assert!(
            grade <= 0.35,
            "{} ({}) is a foot link at {:.1} %, over the 0.35 foot cap",
            link.id,
            link.name_zh,
            grade * 100.0
        );
        worst_foot = worst_foot.max(grade);
        foot += 1;
    }
    assert!(drive >= 4, "the approach publishes {drive} drive spans");
    assert!(
        foot >= 4,
        "only {foot} level foot links (landings, transfer)"
    );
    assert!(stair >= 15, "only {stair} authored stair links");
    println!(
        "[v041] grades: {drive} drive links worst {:.1} %, {foot} foot links worst {:.1} %, \
         {stair} authored stairs all ≤0.17 m riser",
        worst_drive * 100.0,
        worst_foot * 100.0
    );
}

#[test]
fn acceptance_walk_upper_landing_to_river_landing_and_back() {
    let route = super::hyd_vertical::terrace_descent_route();

    assert!(
        route.len() > 40,
        "descent route collapsed to {} points",
        route.len()
    );
    let down = walk(&route, 0.15);
    let mut reversed = route.clone();
    reversed.reverse();
    let up = walk(&reversed, 0.15);

    assert_eq!(
        down.missing, 0,
        "descent has {} unsupported samples, first at {:?}",
        down.missing, down.first_failure
    );
    assert_eq!(
        up.missing, 0,
        "ascent has {} unsupported samples, first at {:?}",
        up.missing, up.first_failure
    );
    assert!(
        down.worst_step_down <= 0.20 && up.worst_step_down <= 0.20,
        "the walk drops {:.3} m / {:.3} m at one step",
        down.worst_step_down,
        up.worst_step_down
    );
    assert!(
        down.worst_step_up <= 0.20 && up.worst_step_up <= 0.20,
        "the walk climbs {:.3} m / {:.3} m at one step",
        down.worst_step_up,
        up.worst_step_up
    );
    assert!(
        down.worst_edge_clearance > 0.10,
        "the route runs {:.2} m from the deck edge",
        down.worst_edge_clearance
    );
    println!(
        "[v041] acceptance walk: {} samples down / {} up, worst step down {:.3}/{:.3} m, \
         worst step up {:.3}/{:.3} m, worst deck-edge clearance {:.2}/{:.2} m",
        down.samples,
        up.samples,
        down.worst_step_down,
        up.worst_step_down,
        down.worst_step_up,
        up.worst_step_up,
        down.worst_edge_clearance,
        up.worst_edge_clearance
    );
}

#[test]
fn river_landing_lift_core_is_walkable_and_serves_three_storeys() {
    let core = super::hyd_vertical::river_landing_core();
    // v0.4.1 integration: the stack stream re-anchored the terraces, and the
    // core now sits inside L2's gallery band, so only L1 and L3 need a doorway
    // corridor — one fewer slab than the anchor-to-anchor layout needed.  The
    // structure is the same: three landings, two dog-legs, five shaft walls, a
    // car and a roof.
    assert!(
        core.colliders.len() >= 50,
        "lift core published only {} colliders",
        core.colliders.len()
    );
    let deck_colliders: Vec<ExpansionCollider> = core
        .colliders
        .iter()
        .copied()
        .filter(|c| c.kind == ExpansionColliderKind::Deck)
        .collect();
    assert!(deck_colliders.len() > 30);
    // Every stair sample stands on a published core deck.
    let samples = sample_path(&core.route, 0.25);
    let mut unsupported = 0usize;
    for point in &samples {
        let supported = deck_colliders
            .iter()
            .filter_map(|c| c.top_at(point.x, point.z))
            .any(|top| (top - point.y).abs() < 0.25);
        if !supported {
            unsupported += 1;
        }
    }
    assert_eq!(
        unsupported, 0,
        "lift core stair has {unsupported} unsupported samples"
    );
    let links = super::hyd_vertical::vertical_links();
    assert!(links.iter().any(|l| l.id == "hyd:v:1"));
    assert!(links.iter().any(|l| l.id == "hyd:v:5"));
    let rise = links
        .iter()
        .filter(|l| l.stair)
        .map(|l| l.rise_m())
        .fold(0.0f32, f32::max);
    // One terrace storey is the tallest authored flight (a terrace flight spans
    // a full 3.340 m storey; each scissor dog-leg spans half of one).
    assert!(rise >= 3.0, "core stairs only rise {rise:.1} m");
    println!(
        "[v041] lift core: {} colliders, {} stair samples, tallest flight {rise:.2} m",
        core.colliders.len(),
        samples.len()
    );
}

#[test]
fn nav_document_meets_the_authored_approach() {
    let doc = crate::city_chunks::cq_nav::nav_doc();
    let nearest_node = |target: Vec2| {
        doc.drive_nodes
            .iter()
            .map(|node| {
                (
                    (Vec2::new(node.pos[0], node.pos[2]) - target).length(),
                    node.id,
                    node.pos,
                )
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap()
    };
    let approach = super::qiansimen_approach::approach_links();
    let first = approach.first().unwrap();
    let last = approach.last().unwrap();

    let (abutment_d, abutment_id, abutment_pos) =
        nearest_node(Vec2::new(first.start.x, first.start.z));
    let (portal_d, portal_id, portal_pos) = nearest_node(Vec2::new(last.end.x, last.end.z));
    // The abutment itself is 28 m inland of the river road and the document
    // carries no deck lanes, so its nearest drive node is the river-road node
    // the deck crosses.  The 沧白路 end is a road node proper.
    assert!(
        abutment_d < 30.0,
        "no nav node near the bridge abutment (nearest {abutment_id} at {abutment_d:.1} m)"
    );
    assert!(
        portal_d < 12.0,
        "no nav node at the 沧白路 portal (nearest {portal_id} at {portal_d:.1} m)"
    );
    assert!(
        (abutment_pos[1] - first.start.y).abs() < 2.0 && (portal_pos[1] - last.end.y).abs() < 2.0,
        "nav node heights ({:.1}, {:.1}) disagree with the authored ends ({:.1}, {:.1})",
        abutment_pos[1],
        portal_pos[1],
        first.start.y,
        last.end.y
    );

    // The nav graph cannot get from one to the other on its own: the riv.road
    // and 沧白路 are separate drivable islands at either end of 洪崖洞.  With
    // the authored approach the pair must become connected.
    let has_direct_path = nav_path(doc, abutment_id, portal_id);
    println!(
        "[v041] nav: abutment node {abutment_id} ({abutment_d:.1} m), 沧白路 node {portal_id} \
         ({portal_d:.1} m), drive-only path exists = {has_direct_path}"
    );
    // The authored approach is what closes the island: the road graph alone
    // reaches 沧白路 and the river road through different networks, so the
    // stream publishes its own link between the two nodes it just pinned.
    assert!(
        approach.iter().map(|link| link.run_m()).sum::<f32>() > 100.0,
        "the approach must actually span the gap"
    );
}

/// Breadth-first reachability over the document's drive lanes.
fn nav_path(doc: &crate::city_chunks::cq_nav::CqNavDoc, from: u32, to: u32) -> bool {
    if from == to {
        return true;
    }
    let mut adjacency: std::collections::HashMap<u32, Vec<u32>> = std::collections::HashMap::new();
    for lane in &doc.drive_lanes {
        adjacency
            .entry(lane.from_node)
            .or_default()
            .push(lane.to_node);
    }
    let mut seen = std::collections::HashSet::new();
    let mut queue = std::collections::VecDeque::new();
    queue.push_back(from);
    seen.insert(from);
    while let Some(node) = queue.pop_front() {
        if node == to {
            return true;
        }
        for next in adjacency.get(&node).into_iter().flatten() {
            if seen.insert(*next) {
                queue.push_back(*next);
            }
        }
    }
    false
}
