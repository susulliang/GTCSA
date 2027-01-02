use super::*;

/// Nearest station of one section to an XZ point, `(station, distance)`.
fn project_section(
    section: &crate::city_chunks::cq_street_contract::Section,
    x: f32,
    z: f32,
) -> Option<(f32, f32)> {
    let bases = section.stations();
    let mut best: Option<(f32, f32)> = None;
    for (index, pair) in section.xyz_m.windows(2).enumerate() {
        let (a, b) = (pair[0], pair[1]);
        let (ax, az, bx, bz) = (a[0], a[2], b[0], b[2]);
        let (dx, dz) = (bx - ax, bz - az);
        let length_sq = dx * dx + dz * dz;
        if length_sq < 1e-6 {
            continue;
        }
        let t = (((x - ax) * dx + (z - az) * dz) / length_sq).clamp(0.0, 1.0);
        let (cx, cz) = (ax + dx * t, az + dz * t);
        let distance = ((x - cx).powi(2) + (z - cz).powi(2)).sqrt();
        if best.is_none_or(|(_, best_distance)| distance < best_distance) {
            let station = bases[index] + (bases[index + 1] - bases[index]) * t;
            best = Some((station, distance));
        }
    }
    best
}

/// Every ground-level station of the compiled document must meet the
/// field: within 6 m of a pavement edge the ground is within 0.15 m of that
/// edge's height.  Elevated decks are excluded by construction (their gap is
/// closed by the deck structure, not by the ground) and so is the sunken
/// court, which has to stay a real opening.
#[test]
fn ground_meets_every_ground_section_edge() {
    use crate::city_chunks::cq_street_contract::Access;
    let document = crate::city_chunks::cq_street_document()
        .expect("packaged streets_v012.json is the ground authority");
    let tuning = crate::city_chunks::cq_roads::RoadTuning::default();
    let mut probes = 0usize;
    let mut worst = 0.0f32;
    let mut worst_at = [0.0f32; 3];
    for section in &document.sections {
        if section.layer != 0 || section.xyz_m.len() < 2 {
            continue;
        }
        if !section
            .access
            .iter()
            .any(|access| matches!(access, Access::Walk | Access::Drive))
        {
            continue;
        }
        let half = crate::city_chunks::cq_roads::corridor_half_m(section, &tuning);
        let rise = crate::city_chunks::cq_roads::pavement_edge_rise_m(section);
        let length = section.length_m();
        let steps = (length / 4.0).ceil().max(1.0) as usize;
        for step in 0..=steps {
            let station = section.station0_m + length * step as f32 / steps as f32;
            // Section ends run into a junction cap; the ground there belongs
            // to the junction, not to an exposed shoulder.
            if station - section.station0_m < 8.0 || section.station0_m + length - station < 8.0 {
                continue;
            }
            let Ok(sample) = section.sample(station) else {
                continue;
            };
            let side = Vec2::new(sample.side[0], sample.side[2]).normalize_or_zero();
            if side.length_squared() < 0.5 {
                continue;
            }
            let centre = Vec2::new(sample.xyz[0], sample.xyz[2]);
            let edge_y = sample.xyz[1] + rise;
            for sign in [1.0f32, -1.0] {
                for offset in [1.0f32, 3.0, 6.0] {
                    let point = centre + side * sign * (half + offset);
                    // The field is only defined over the slice; the document
                    // also carries the ways that run off it.
                    if !(0.0..=CQ_SIZE_X_M).contains(&point.x)
                        || !(0.0..=CQ_SIZE_Z_M).contains(&point.y)
                    {
                        continue;
                    }
                    // The court opening, and any point that a nearer road
                    // corridor already owns (a junction mouth, a stacked
                    // riverside terrace), are not exposed ground for this
                    // section.  Where two ground roads are metres apart and
                    // metres apart in height, one height field can only meet
                    // the nearer one; the owner is what the field follows.
                    if inside_pit(point.x, point.y, PIT_RIM_BLEND_M) {
                        continue;
                    }
                    let Some(grade) = road_grade_at(point.x, point.y) else {
                        continue;
                    };
                    if grade.distance <= 0.0 || grade.section != section.id {
                        continue;
                    }
                    // The probe is offset from one station, but on a bend or
                    // a switchback of the same way it can sit nearer another
                    // station.  A probe only measures a station reading when
                    // the field's own station agrees with it.
                    let Some((near_station, lateral)) = project_section(section, point.x, point.y)
                    else {
                        continue;
                    };
                    // Where the way doubles back on itself two legs are
                    // equidistant; the two readings then disagree about which
                    // one owns the point, so this probe cannot arbitrate.
                    if (grade.station - near_station).abs() > 2.0
                        || (lateral - (grade.distance + half)).abs() > 0.5
                    {
                        continue;
                    }
                    let Ok(near) = section.sample(near_station) else {
                        continue;
                    };
                    if (near.xyz[1] + rise - edge_y).abs() > 0.6 {
                        continue;
                    }
                    let ground = terrain_y(point.x, point.y);
                    probes += 1;
                    // The reading is the document's edge height at the
                    // station the field itself resolves for this point; on a
                    // bend the probe station and that station can differ by a
                    // metre, which on a stairway is already half a metre of
                    // grade.
                    let deviation = (ground - grade.edge_y).abs();
                    if deviation > worst {
                        worst = deviation;
                        worst_at = [point.x, point.y, grade.edge_y];
                    }
                }
            }
        }
    }
    assert!(probes > 1000, "only {probes} edge probes were sampled");
    assert!(
        worst <= 0.15,
        "ground is {worst:.3} m off the section edge at ({:.1}, {:.1}), edge y {:.2}",
        worst_at[0],
        worst_at[1],
        worst_at[2]
    );
}

/// The 嘉陵江 steep-alley flight is built and its treads are the topmost
/// surface along the alley.
///
/// The metamap lane climbs [412.49, 22.0, 134.27] -> [402.45, 6.26, 133.49]
/// at 156 %; the flight rebuilt from it (carried up to the deck's shoulder
/// edge at x=414) must follow that line with street kit risers, and nothing
/// in the alley corridor (inside the kerbs) may stand above the tread line.
#[test]
fn steep_alley_flight_tops_the_alley() {
    const LANE_HEAD: Vec3 = Vec3::new(412.49, 22.0, 134.27);
    const FOOT: Vec3 = Vec3::new(402.45, 6.26, 133.49);
    assert!(
        metamap().lanes.iter().any(|lane| {
            lane.class == crate::metamap::schema::RoadClass::SteepAlley
                && lane.control_points.len() >= 2
                && Vec3::from_array(lane.control_points[0]).distance(LANE_HEAD) < 0.6
                && Vec3::from_array(*lane.control_points.last().unwrap()).distance(FOOT) < 0.6
        }),
        "the authored steep-alley lane vanished from the metamap"
    );
    // The built flight runs from the deck's shoulder edge at x=414.
    let lane_dir = Vec2::new(FOOT.x - LANE_HEAD.x, FOOT.z - LANE_HEAD.z).normalize_or_zero();
    let climb = -lane_dir;
    let head = Vec3::new(
        414.0,
        LANE_HEAD.y,
        LANE_HEAD.z + (414.0 - LANE_HEAD.x) * (climb.y / climb.x),
    );
    let rise = head.y - FOOT.y;
    let count = (rise / crate::city_chunks::cq_street_contract::STAIR_RISE_M)
        .ceil()
        .max(1.0) as usize;
    let riser = rise / count as f32;
    let flat = Vec2::new(FOOT.x - head.x, FOOT.z - head.z);
    let run = flat.length();
    let fwd = flat / run;
    let props = landmark_props();
    let mut tris: Vec<(Vec3, Vec3, Vec3)> = Vec::new();
    for prop in &props {
        for tri in prop.mesh.indices.chunks_exact(3) {
            tris.push((
                Vec3::from_array(prop.mesh.verts[tri[0] as usize].pos),
                Vec3::from_array(prop.mesh.verts[tri[1] as usize].pos),
                Vec3::from_array(prop.mesh.verts[tri[2] as usize].pos),
            ));
        }
    }
    let flight_tris = tris
        .iter()
        .filter(|&&(a, b, c)| {
            [a, b, c]
                .iter()
                .any(|v| Vec3::new(v.x, 0.0, v.z).distance(Vec3::new(head.x, 0.0, head.z)) < 3.0)
        })
        .count();
    assert!(flight_tris > 300, "alley flight missing near its head");
    // Tread line: at sample stations the walkable corridor (inside the
    // kerbs) tops out on the tread itself, and the tread exists.
    let tread_run = run / count as f32;
    for t in [0.12f32, 0.3, 0.5, 0.7, 0.88] {
        let along = run * t;
        let step = (along / tread_run).floor() as i32;
        let tread_top = head.y - riser * (step + 1) as f32;
        let mut top = f32::NEG_INFINITY;
        let mut on_tread = false;
        for &(a, b, c) in &tris {
            let rel = |v: &Vec3| {
                let d = Vec2::new(v.x - head.x, v.z - head.z);
                (d.dot(fwd), d.dot(Vec2::new(fwd.y, -fwd.x)))
            };
            let (sa, la) = rel(&a);
            let (sb, lb) = rel(&b);
            let (sc, lc) = rel(&c);
            // A tread top face: level at the tread height, spanning the
            // flight width inside the kerbs.
            if (sa - along).abs() <= tread_run + 0.3
                && (sb - along).abs() <= tread_run + 0.3
                && (sc - along).abs() <= tread_run + 0.3
                && la.abs().max(lb.abs()).max(lc.abs()) <= 1.7
                && (a.y - tread_top).abs() < 0.05
                && (b.y - tread_top).abs() < 0.05
                && (c.y - tread_top).abs() < 0.05
            {
                on_tread = true;
            }
            // The walkable strip strictly inside the kerbs.
            if la.abs().max(lb.abs()).max(lc.abs()) <= 1.25
                && sa.min(sb).min(sc) >= along - 0.3
                && sa.max(sb).max(sc) <= along + tread_run + 0.3
            {
                top = top.max(a.y.max(b.y).max(c.y));
            }
        }
        assert!(
            on_tread,
            "no tread at {t:.2} of the alley (expected top {tread_top:.2})"
        );
        assert!(
            top <= tread_top + 0.06,
            "something stands {top:.2} above the tread {tread_top:.2} at {t:.2} of the alley"
        );
    }
}

/// Both hero-mall portals get a grand entrance flight that bridges the
/// ground they front to the portal threshold.
///
/// `sample_front_ground` lifts both podiums a full storey over the plaza
/// deck / street pavement they front; the interiors are done, so the fix is
/// the approach: a wide granite flight from the walking surface to the
/// portal floor, its top tread at the opening and its foot on the street
/// or deck the portal faces.
#[test]
fn portal_entrance_flights_bridge_street_to_portal() {
    let deck = PLAZA_DECK_Y;
    let props = landmark_props();
    let mut tris: Vec<(Vec3, Vec3, Vec3)> = Vec::new();
    for prop in &props {
        for tri in prop.mesh.indices.chunks_exact(3) {
            tris.push((
                Vec3::from_array(prop.mesh.verts[tri[0] as usize].pos),
                Vec3::from_array(prop.mesh.verts[tri[1] as usize].pos),
                Vec3::from_array(prop.mesh.verts[tri[2] as usize].pos),
            ));
        }
    }
    // Times Square: portal opening r 12.0..16.8 at the plinth front face.
    let ts_facing = Vec2::new(-0.550, 0.835).normalize();
    let ts_center = Vec2::new(324.5, 644.8) + ts_facing * 1.2;
    let ts_r = Vec2::new(ts_facing.y, -ts_facing.x);
    let ts_hd = 2.5f32;
    let ts_y0 = sample_front_ground(ts_center, ts_r, ts_facing, 58.0, ts_hd, deck);
    let ts_rise = ts_y0 - plaza_walk_y();
    assert!(
        ts_rise > 4.0,
        "the Times Square portal no longer floats over its ground ({ts_rise:.2} m)"
    );
    let count_in = |test: &dyn Fn(Vec3) -> bool| -> usize {
        tris.iter()
            .filter(|&&(a, b, c)| test(a) || test(b) || test(c))
            .count()
    };
    let ts_tris = count_in(&|v| {
        let rel = Vec2::new(v.x, v.z) - ts_center;
        let r = rel.dot(ts_r);
        let f = rel.dot(ts_facing);
        (9.0..=19.8).contains(&r)
            && (ts_hd + 0.1..=ts_hd + 12.6).contains(&f)
            && (plaza_walk_y() - 0.6..=ts_y0).contains(&v.y)
    });
    assert!(ts_tris > 400, "Times Square entrance flight missing");
    // Top tread meets the portal floor; foot tread meets the deck paving.
    let ts_step = ts_rise
        / (ts_rise / crate::city_chunks::cq_street_contract::STAIR_RISE_M)
            .ceil()
            .max(1.0);
    let top_tread = ts_y0 - ts_step;
    assert!(
        count_in(&|v| {
            (v.y - top_tread).abs() < 0.04 && {
                let rel = Vec2::new(v.x, v.z) - ts_center;
                let f = rel.dot(ts_facing);
                (ts_hd - 0.2..ts_hd + 0.6).contains(&f) && (11.0..21.0).contains(&rel.dot(ts_r))
            }
        }) > 0,
        "no top tread at the Times Square portal threshold"
    );
    assert!(
        count_in(&|v| {
            (v.y - (plaza_walk_y() + 0.02)).abs() < 0.05 && {
                let rel = Vec2::new(v.x, v.z) - ts_center;
                let f = rel.dot(ts_facing);
                (ts_hd + 11.0..ts_hd + 15.0).contains(&f)
            }
        }) > 0,
        "no foot landing on the deck at the Times Square flight"
    );
    // Metropolitan Plaza: portal opening r -2.3..2.3 at the front tab face.
    let monument = Vec2::new(MONUMENT_X, MONUMENT_Z);
    let dp_center = Vec2::new(262.0, 598.0);
    let dp_f = (monument - dp_center).normalize();
    let dp_r = Vec2::new(dp_f.y, -dp_f.x);
    let dp_y0 = sample_front_ground(dp_center, dp_r, dp_f, 44.0, 18.0, deck);
    let mut dp_foot_f = 19.5 + 9.0;
    let mut dp_base_y = dp_y0 - 5.2;
    for step in 1..=48 {
        let f = 19.5 + 0.25 * step as f32;
        let probe = dp_center + dp_f * f;
        if let Some(grade) = road_grade_at(probe.x, probe.y)
            && grade.distance <= 0.35
        {
            dp_foot_f = f;
            dp_base_y = grade.edge_y.max(terrain_y(probe.x, probe.y) - 0.05);
            break;
        }
    }
    let dp_rise = dp_y0 - dp_base_y;
    assert!(
        dp_rise > 3.5,
        "the Metropolitan portal no longer floats over its street ({dp_rise:.2} m)"
    );
    let dp_tris = count_in(&|v| {
        let rel = Vec2::new(v.x, v.z) - dp_center;
        let r = rel.dot(dp_r);
        let f = rel.dot(dp_f);
        r >= -6.4
            && r <= 6.4
            && (19.4..=dp_foot_f + 0.3).contains(&f)
            && (dp_base_y - 0.7..=dp_y0).contains(&v.y)
    });
    assert!(dp_tris > 400, "Metropolitan entrance flight missing");
    let dp_step = dp_rise
        / (dp_rise / crate::city_chunks::cq_street_contract::STAIR_RISE_M)
            .ceil()
            .max(1.0);
    assert!(
        count_in(&|v| {
            (v.y - (dp_y0 - dp_step)).abs() < 0.04 && {
                let rel = Vec2::new(v.x, v.z) - dp_center;
                (19.3..19.8).contains(&rel.dot(dp_f)) && (-6.5..6.5).contains(&rel.dot(dp_r))
            }
        }) > 0,
        "no top tread at the Metropolitan portal threshold"
    );
    assert!(
        count_in(&|v| {
            (v.y - dp_base_y).abs() < 0.06 && {
                let rel = Vec2::new(v.x, v.z) - dp_center;
                (dp_foot_f - 0.4..dp_foot_f + 0.1).contains(&rel.dot(dp_f))
                    && (-6.5..6.5).contains(&rel.dot(dp_r))
            }
        }) > 0,
        "no foot tread at the Metropolitan pavement edge"
    );
}

#[test]
fn slice_metamap_parses_and_covers_the_grid() {
    let map = metamap();
    assert_eq!(map.schema_version, 3);
    assert_eq!(map.chunk_size_m, CQ_CHUNK_SIZE_M);
    assert_eq!(map.chunks.len(), (CQ_CHUNKS_X * CQ_CHUNKS_Z) as usize);
    let mut seen = std::collections::HashSet::new();
    for chunk in &map.chunks {
        assert!((0..CQ_CHUNKS_X).contains(&chunk.coord.cx), "{chunk:?}");
        assert!((0..CQ_CHUNKS_Z).contains(&chunk.coord.cz), "{chunk:?}");
        assert!(
            seen.insert((chunk.coord.cx, chunk.coord.cz)),
            "duplicate chunk"
        );
        assert!(
            chunk.district.is_chongqing(),
            "chunk district {} is not a Chongqing variant",
            chunk.district.wire_id()
        );
    }
}

#[test]
fn slice_roads_carry_lane_level_bridge_and_tunnel() {
    let map = metamap();
    assert!(map.nodes.len() > 100, "{} nodes", map.nodes.len());
    assert!(map.lanes.len() > 200, "{} lanes", map.lanes.len());
    let stats = stats();
    assert!(stats.bridge_lanes > 0, "no bridge lanes in the slice");
    assert!(stats.tunnel_lanes > 0, "no tunnel lanes in the slice");
    for lane in &map.lanes {
        assert!(lane.lanes_total >= 1, "lane {} has no lanes_total", lane.id);
        assert!(lane.district.is_chongqing());
        assert!(bounds_contain(Vec3::new(
            lane.control_points[0][0],
            lane.control_points[0][1],
            lane.control_points[0][2]
        )));
    }
}

#[test]
fn slice_is_rebased_on_the_river_datum() {
    let map = metamap();
    let lowest = map
        .nodes
        .iter()
        .map(|node| node.pos[1])
        .fold(f32::INFINITY, f32::min);
    let highest = map
        .nodes
        .iter()
        .map(|node| node.pos[1])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        lowest >= -2.0,
        "a node sits below the river datum: {lowest}"
    );
    assert!(
        highest <= CQ_BOUNDS_MAX.y,
        "a node tops the slice: {highest}"
    );
    assert!(
        highest - lowest > 30.0,
        "the slice has no ridge relief: {lowest}..{highest}"
    );
}

#[test]
fn slice_lots_are_chunk_local_and_known() {
    let document = lots();
    assert_eq!(document.chunks.len(), (CQ_CHUNKS_X * CQ_CHUNKS_Z) as usize);
    let mut total = 0;
    for chunk in &document.chunks {
        assert!(!chunk.authored);
        total += chunk.lots.len();
        for row in &chunk.lots {
            assert!(
                Archetype::parse(&row.archetype).is_some(),
                "unknown archetype {}",
                row.archetype
            );
            assert!(row.size[0] > 0.0 && row.size[1] > 0.0);
            assert!(row.height_m > 0.0 && row.floors > 0);
            assert!(row.center[0] >= 0.0 && row.center[0] <= CQ_SIZE_X_M);
            assert!(row.center[1] >= 0.0 && row.center[1] <= CQ_SIZE_Z_M);
            assert_eq!(
                (
                    (row.center[0] / CQ_CHUNK_SIZE_M).floor() as i16,
                    (row.center[1] / CQ_CHUNK_SIZE_M).floor() as i16
                ),
                (chunk.cx, chunk.cz),
                "lot {} is filed under the wrong chunk",
                row.id
            );
        }
    }
    assert!(total > 100, "only {total} parcels in the slice");
}

#[test]
fn slice_landmarks_sit_inside_the_envelope() {
    for landmark in CQ_LANDMARKS {
        assert!(
            bounds_contain(Vec3::new(landmark.center.x, 0.0, landmark.center.y)),
            "{} is outside the slice",
            landmark.id
        );
    }
    assert_eq!(
        district_of(CQ_LANDMARKS[1].center.x, CQ_LANDMARKS[1].center.y),
        DistrictId::Hongyadong
    );
    assert_eq!(
        district_of(CQ_LANDMARKS[0].center.x, CQ_LANDMARKS[0].center.y),
        DistrictId::Jiefangbei
    );
}

#[test]
fn slice_compiles_through_the_c2_mesher() {
    let stats = stats();
    assert!(
        stats.planned_chunks > 10,
        "{} planned chunks",
        stats.planned_chunks
    );
    assert!(stats.high_batches > 0);
    assert!(stats.high_tris > 0);
    assert!(stats.hlod_tris > 0);
    for plan in chunk_plans() {
        assert_eq!(plan.mesh.cx, plan.cx);
        assert_eq!(plan.mesh.cz, plan.cz);
        assert!(plan.lot_count > 0);
        assert!(!plan.mesh.high_batches.is_empty());
        assert!(
            plan.mesh.degenerate_uv_faces == 0,
            "chunk ({},{}) has degenerate UVs",
            plan.cx,
            plan.cz
        );
    }
}

#[test]
fn spawn_stands_on_the_plaza_and_faces_the_monument() {
    let spawn = spawn_pose();
    let eye = spawn_eye();
    let ground = chunk_ground_y(spawn.x, spawn.z).expect("spawn chunk");
    // Feet on the pavement, eye exactly 1.7 m above them.
    assert!(
        (spawn.y - (ground + PLAZA_PAVEMENT_LIFT_M)).abs() < 1e-3,
        "spawn feet {} are not on the pavement {}",
        spawn.y,
        ground + PLAZA_PAVEMENT_LIFT_M
    );
    assert!(
        (eye.y - spawn.y - EYE_HEIGHT_M).abs() < 1e-4,
        "eye {} is not 1.7 m above feet {}",
        eye.y,
        spawn.y
    );
    // 12-15 m from the shaft, never on the plinth or a stair cheek.
    let to_monument = Vec2::new(MONUMENT_X - spawn.x, MONUMENT_Z - spawn.z);
    let distance = to_monument.length();
    assert!(
        (12.0..=15.0).contains(&distance),
        "spawn is {distance:.1} m from the monument"
    );
    assert!(
        distance > 3.30 + 0.8 + 0.45,
        "spawn {distance:.2} m is inside the plinth/stair envelope"
    );
    // Facing: the controller yaw 0 looks down -Z, so the monument's bearing
    // must be (0, -1) within a hundredth of a unit.
    let forward = Vec2::new(0.0, -1.0);
    let aim = to_monument.normalize();
    assert!(
        forward.dot(aim) > 0.999,
        "spawn does not face the monument: forward {forward:?} aim {aim:?}"
    );
    // Clear of every building collider expanded by a 0.45 m player radius.
    for collider in expansion_colliders() {
        if collider.kind != ExpansionColliderKind::Building {
            continue;
        }
        let dx = (spawn.x - collider.center.x).abs() - collider.half.x - 0.45;
        let dz = (spawn.z - collider.center.z).abs() - collider.half.z - 0.45;
        let dy = spawn.y - (collider.center.y + collider.half.y);
        assert!(
            dx > 0.0 || dz > 0.0 || dy > 0.45,
            "spawn is inside a collider at {:?}",
            collider.center
        );
    }
    assert!(
        bounds_contain(spawn),
        "spawn {spawn:?} is outside the slice"
    );
}

#[test]
fn ronan_walk_route_stays_on_the_monument_plaza() {
    let route = ronan_monument_walk_route();
    assert_eq!(route.len(), 12);
    for point in route {
        let radius = Vec2::new(point.x - MONUMENT_X, point.z - MONUMENT_Z).length();
        assert!((radius - 18.0).abs() < 1e-3);
        assert!(
            (point.y - (PLAZA_DECK_Y + PLAZA_PAVEMENT_LIFT_M)).abs() < 1e-3,
            "route point left the plaza deck: {point:?}"
        );
    }
}

#[test]
fn skyline_uses_the_verified_landmark_heights() {
    let mut tallest: Option<(f32, u64)> = None;
    for chunk in lots().chunks.iter() {
        for row in chunk.lots.iter() {
            if let Some(osm_id) = row.osm_id {
                if let Some(tower) = skyline_tower(Some(osm_id)) {
                    assert!(
                        (lot_height(row) - tower.height_m).abs() < 0.01,
                        "{} is {:.1} m, skyline says {:.1}",
                        tower.label,
                        lot_height(row),
                        tower.height_m
                    );
                    if tallest.map(|(h, _)| tower.height_m > h).unwrap_or(true) {
                        tallest = Some((tower.height_m, osm_id));
                    }
                }
            }
        }
    }
    let (height, osm_id) = tallest.expect("no skyline tower has a footprint");
    assert_eq!(
        osm_id, 1314075403,
        "WFC should be the tallest in-slice tower"
    );
    assert!(
        (height - 339.0).abs() < 0.01,
        "WFC height {height} is not the verified 339 m"
    );
    // Landmark roof tops must dominate the old uniform 38.4 m cap.
    assert!(
        highest_parcel_roof() > 400.0,
        "tallest roof {} did not clear 400 m",
        highest_parcel_roof()
    );
}

#[test]
fn slice_is_one_unit_to_one_metre() {
    // Grid and envelope: no scale factor anywhere.
    assert_eq!(CQ_CHUNK_SIZE_M, 128.0);
    assert_eq!(CQ_SIZE_X_M, f32::from(CQ_CHUNKS_X) * CQ_CHUNK_SIZE_M);
    assert_eq!(CQ_SIZE_Z_M, f32::from(CQ_CHUNKS_Z) * CQ_CHUNK_SIZE_M);
    // Verified 解放碑 square: 106 m east-west by 102 m north-south, deck at
    // 249 m ASL (81 m above the 168 m river datum).
    assert_eq!(PLAZA_SIZE_X_M, 106.0);
    assert_eq!(PLAZA_SIZE_Z_M, 102.0);
    assert!((PLAZA_DECK_Y + CQ_RIVER_DATUM_M - 249.0).abs() < 0.01);
    let ground = chunk_ground_y(MONUMENT_X, MONUMENT_Z).expect("plaza chunk");
    assert!(
        (ground - PLAZA_DECK_Y).abs() < 1e-3,
        "plaza ground {ground} is not the verified deck {PLAZA_DECK_Y}"
    );
    let deck_y = PLAZA_DECK_Y + PLAZA_PAVEMENT_LIFT_M;
    // The streets around the square now sit at the same level, so the deck
    // is measured inside its own footprint instead of by height alone.
    let (px0, px1, pz0, pz1) = plaza_rect();
    let (mut min, mut max) = (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY));
    for vertex in &ground_mesh().verts {
        if (vertex.pos[1] - deck_y).abs() < 1e-4
            && vertex.pos[0] >= px0 - 0.1
            && vertex.pos[0] <= px1 + 0.1
            && vertex.pos[2] >= pz0 - 0.1
            && vertex.pos[2] <= pz1 + 0.1
        {
            let xz = Vec2::new(vertex.pos[0], vertex.pos[2]);
            min = min.min(xz);
            max = max.max(xz);
        }
    }
    assert!(
        (max.x - min.x - 106.0).abs() < 0.01,
        "plaza deck is {:.2} m wide",
        max.x - min.x
    );
    assert!(
        (max.y - min.y - 102.0).abs() < 0.01,
        "plaza deck is {:.2} m deep",
        max.y - min.y
    );
    // Monument: 27.5 m from the deck to the weather vane, no fudge.
    let top = monument_meshes()
        .iter()
        .flat_map(|prop| prop.mesh.verts.iter())
        .map(|vertex| vertex.pos[1])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        (top - (ground + MONUMENT_HEIGHT_M)).abs() < 0.05,
        "monument top {top} is not {:.1} m above {ground}",
        MONUMENT_HEIGHT_M
    );
    // Street cross: verified carriageways, 30 degrees off the grid.
    let width = |name: &str| {
        CQ_STREETS
            .iter()
            .find(|street| street.name == name)
            .map(|street| street.width_m)
    };
    assert_eq!(width("民族路"), Some(30.0));
    assert_eq!(width("邹容路"), Some(30.0));
    assert_eq!(width("民权路"), Some(22.0));
    assert_eq!(width("八一路"), Some(22.0));
    assert_eq!(width("民生路"), Some(16.0));
    assert_eq!(width("五一路"), Some(24.0));
    assert_eq!(STREET_CROSS_ROTATION_DEG, 30.0);
    for street in CQ_STREETS {
        assert!(
            (16.0..=30.0).contains(&street.width_m),
            "{} is {} m",
            street.name,
            street.width_m
        );
        if let Some(bearing) = street.bearing_deg {
            assert!((0.0..360.0).contains(&bearing));
        }
    }
}

#[test]
fn skyline_bearings_match_the_reference_plan() {
    // (osm id, distance m, bearing deg) after the reference layout pass.
    // 新华国际 is the one row `CQ_LAYOUT_MOVES` relocates (SSE, matching the
    // reference map); every other tower keeps its measured OSM anchor.
    let expected = [
        (1314075403_u64, 215.0_f32, 22.0_f32), // WFC
        (704026256, 239.0, 229.0),             // 英利
        (64902246, 245.0, 286.0),              // WTC
        (412612144, 104.0, 357.0),             // 时代广场
        (412612147, 200.0, 78.0),              // 大都会
        (486221602, 156.0, 162.0),             // 新华国际 (reference SSE anchor)
    ];
    for (osm_id, distance, bearing) in expected {
        let row = lots()
            .chunks
            .iter()
            .flat_map(|chunk| chunk.lots.iter())
            .find(|row| row.osm_id == Some(osm_id))
            .unwrap_or_else(|| panic!("tower {osm_id} is not in the slice"));
        let dx = row.center[0] - MONUMENT_X;
        let dz = row.center[1] - MONUMENT_Z;
        let d = (dx * dx + dz * dz).sqrt();
        let b = dx.atan2(-dz).to_degrees().rem_euclid(360.0);
        let bearing_diff = ((b - bearing + 180.0).rem_euclid(360.0) - 180.0).abs();
        assert!(
            (d - distance).abs() < 30.0,
            "tower {osm_id} is {d:.0} m from the monument, expected {distance}"
        );
        assert!(
            bearing_diff < 10.0,
            "tower {osm_id} bears {b:.1} deg, expected {bearing}"
        );
        assert!(
            skyline_tower(Some(osm_id)).is_some(),
            "tower {osm_id} is not in the skyline table"
        );
    }
}

#[test]
fn estimated_parcels_are_no_longer_one_uniform_cap() {
    let mut heights = std::collections::BTreeMap::new();
    for chunk in lots().chunks.iter() {
        for row in chunk.lots.iter() {
            if row.height_source.as_deref() == Some("district_median_estimate") {
                let h = (lot_height(row) * 10.0).round() as i32;
                *heights.entry(h).or_insert(0usize) += 1;
            }
        }
    }
    assert!(
        heights.len() >= 12,
        "only {} distinct estimated heights",
        heights.len()
    );
    // The 38.4 m default must no longer dominate the estimated parcels.
    let uniform = heights
        .iter()
        .filter(|(h, _)| (**h - 384).abs() <= 1)
        .map(|(_, count)| *count)
        .sum::<usize>();
    assert!(
        uniform < 20,
        "{uniform} estimated parcels still sit on the 38.4 m default"
    );
}

#[test]
fn plaza_ring_stays_a_low_podium_band() {
    for chunk in lots().chunks.iter() {
        for row in chunk.lots.iter() {
            let d = ((row.center[0] - MONUMENT_X).powi(2) + (row.center[1] - MONUMENT_Z).powi(2))
                .sqrt();
            if d <= 95.0 {
                assert!(
                    lot_height(row) <= 32.0,
                    "lot {} at {d:.0} m is {:.0} m, not a podium",
                    row.id,
                    lot_height(row)
                );
            }
        }
    }
}

#[test]
fn landmark_towers_step_their_setbacks_inward() {
    // A three-tier 339 m tower on a 40 x 40 m footprint must step in twice:
    // the roof band is much narrower than the base band.
    let mut mesh = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    push_tower(
        &mut mesh,
        [0.0, 0.0],
        (20.0, 20.0),
        0.0,
        0.0,
        339.0,
        3,
        (12.8, 31.2),
    );
    let mut width_at: std::collections::BTreeMap<i32, f32> = std::collections::BTreeMap::new();
    let mut top = f32::NEG_INFINITY;
    for vertex in &mesh.verts {
        let level = (vertex.pos[1] * 100.0).round() as i32;
        let width = vertex.pos[0].abs();
        let entry = width_at.entry(level).or_insert(0.0);
        *entry = entry.max(width);
        top = top.max(vertex.pos[1]);
    }
    assert!((top - 339.0).abs() < 0.01, "tower top {top}");
    let base = *width_at.values().next().expect("base level");
    let crown = *width_at.values().last().expect("crown level");
    assert!(
        (base - 20.0).abs() < 0.01,
        "base half width {base} is not the parcel"
    );
    assert!(
        crown < base * 0.65,
        "crown half width {crown} does not step in from {base}"
    );
    let distinct = width_at
        .values()
        .map(|w| (w * 10.0).round() as i32)
        .collect::<std::collections::BTreeSet<_>>();
    assert!(
        distinct.len() >= 3,
        "only {} distinct tier widths",
        distinct.len()
    );
}

#[test]
fn every_facade_family_carries_geometry() {
    let mut seen = std::collections::BTreeSet::new();
    let mut podium_batches = 0;
    for plan in chunk_plans() {
        for batch in &plan.mesh.high_batches {
            if batch.material == FacadeMaterial::TerrazzoPodiumStone {
                podium_batches += 1;
                continue;
            }
            let family = family_of_tag(batch.material).unwrap_or_else(|| {
                panic!("massing tag {} is not a facade family", batch.material.id())
            });
            seen.insert(family);
        }
    }
    assert!(podium_batches > 0, "no retail podium batch");
    // Slot 7 is the podium frontage, tagged with the sentinel rather than a
    // family tag, so the tagged set is every slot except that one.
    let tagged: std::collections::BTreeSet<usize> = (0..FACADE_FAMILIES.len())
        .filter(|slot| *slot != PODIUM_FAMILY)
        .collect();
    assert_eq!(
        seen,
        tagged,
        "facade library slots without geometry: {:?}",
        tagged.difference(&seen).collect::<Vec<_>>()
    );
    for (family, (rgb, rough, metallic)) in FACADE_FALLBACKS.iter().enumerate() {
        assert!(rgb.is_finite() && (0.0..=1.0).contains(rough));
        assert!((0.0..=1.0).contains(metallic));
        assert_eq!(family_of_tag(facade_tag(family)), Some(family));
        let (u, v) = FACADE_TILE_UV_M[family];
        assert!(
            u >= 0.9 && v >= 0.9,
            "facade {family} has a {u} x {v} m tile"
        );
    }
}

#[test]
fn monument_framing_towers_use_the_reference_glass_and_faceted_podium() {
    // 时代广场 (north of the monument) and 金渝 (north-east) are the gold/
    // bronze pair; 新华 (south-west) is the blue-green one. All three are
    // classified by type and side of the axis, never by OSM id.
    let framing: Vec<(&LotRow, &str, usize)> = lots()
        .chunks
        .iter()
        .flat_map(|chunk| chunk.lots.iter())
        .filter(|row| distance_from_monument(row) <= MONUMENT_FRAMING_R_M)
        .filter(|row| (150.0..300.0).contains(&lot_height(row)))
        .map(|row| {
            let label = match building_type(row) {
                BuildingType::TealGlassTower => "teal",
                BuildingType::BronzeGlassTower => "bronze",
                other => panic!("framing parcel {} is {other:?}", row.id),
            };
            (row, label, facade_family(row))
        })
        .collect();
    assert!(
        framing.len() >= 3,
        "only {} framing towers around the monument",
        framing.len()
    );
    let bronze = framing.iter().filter(|(_, l, _)| *l == "bronze").count();
    let teal = framing.iter().filter(|(_, l, _)| *l == "teal").count();
    assert!(bronze >= 2 && teal >= 1, "teal {teal} / bronze {bronze}");
    for (row, label, family) in &framing {
        let expected = if *label == "teal" {
            "cq_glass_tower_teal"
        } else {
            "cq_glass_tower_bronze"
        };
        assert_eq!(FACADE_FAMILIES[*family], expected);
        // The same type keys the podium band: faceted glass, not stone.
        assert_eq!(podium_family(row), FACET_PODIUM_FAMILY);
        assert_eq!(FACADE_FAMILIES[podium_family(row)], "cq_podium_facets");
    }
    // The rest of the plaza ring keeps the stone shopfront band.
    let stone_podium = lots()
        .chunks
        .iter()
        .flat_map(|chunk| chunk.lots.iter())
        .filter(|row| distance_from_monument(row) <= 130.0 && lot_height(row) < 90.0)
        .all(|row| podium_family(row) == PODIUM_FAMILY);
    assert!(
        stone_podium,
        "a low plaza parcel lost its stone podium band"
    );
}

#[test]
fn facade_library_is_keyed_by_building_type_not_instance() {
    // Same height band, different OSM ids: the classifier must not special
    // case a landmark id, so a rebuilt layout keeps the same material
    // language.
    let row = |id: u32, height_m: f32, center: [f32; 2], osm: Option<u64>| LotRow {
        id,
        lot_id: None,
        name: String::new(),
        support_level_m: None,
        archetype: "glass_curtain_wall_tower".to_string(),
        center,
        size: [30.0, 30.0],
        yaw_rad: 0.0,
        floors: 20,
        height_m,
        osm_id: osm,
        height_source: Some("osm_height".to_string()),
        layout_seed: None,
    };
    let landmark = row(1, 340.0, [434.46, 495.67], Some(1314075403));
    let anonymous = row(2, 340.0, [450.0, 470.0], None);
    assert!(matches!(
        building_type(&landmark),
        BuildingType::CurtainTower | BuildingType::FinTower
    ));
    assert!(matches!(
        building_type(&anonymous),
        BuildingType::CurtainTower | BuildingType::FinTower
    ));
    // Low plaza ring parcels read as department store or panel frontage.
    let low = row(3, 22.0, [352.8, 660.0], None);
    assert!(matches!(
        building_type(&low),
        BuildingType::DepartmentStore | BuildingType::PanelMidRise
    ));
    // Every family slot is distinct, and each surface class owns a slot so
    // the fracture selector can tell glass from stone and concrete.
    let mut families = std::collections::HashSet::new();
    for slot in 0..FACADE_FAMILIES.len() {
        assert!(families.insert(facade_tag(slot)), "duplicate batch tag");
    }
    for surface in [
        FacadeSurface::Glass,
        FacadeSurface::Stone,
        FacadeSurface::Concrete,
    ] {
        assert!(
            FACADE_SURFACES.contains(&surface),
            "no facade slot for {surface:?}"
        );
    }
}

#[test]
fn destructible_shells_own_building_collision_and_keep_the_plaza_clear() {
    let colliders = expansion_colliders();
    assert!(
        colliders
            .iter()
            .all(|c| c.kind != ExpansionColliderKind::Building),
        "proxy building colliders can hide live destructible shells"
    );
    for chunk in &lots().chunks {
        for row in &chunk.lots {
            assert!(
                demolition_lot(row),
                "parcel {} is missing a destructible shell collider",
                row.id
            );
        }
    }
    for chunk in &lots().chunks {
        for row in &chunk.lots {
            let d = ((row.center[0] - MONUMENT_X).powi(2) + (row.center[1] - MONUMENT_Z).powi(2))
                .sqrt();
            assert!(
                d > MONUMENT_PLAZA_R_M,
                "lot {} at {d:.1} m swallows the monument plaza",
                row.id
            );
        }
    }
}

#[test]
fn monument_has_complete_treads_and_valid_normal_frames() {
    let parts = monument_meshes();
    for v in parts.iter().flat_map(|part| &part.mesh.verts) {
        let n = Vec3::from(v.normal);
        let t = Vec3::new(v.tangent[0], v.tangent[1], v.tangent[2]);
        assert!(t.is_normalized() && n.dot(t).abs() < 1e-4);
        assert_eq!(v.tangent[3].abs(), 1.0);
    }
    // v0.3.1 WS-P0F: the granite base is split into the legacy vertical
    // `cq_plaza_granite` walls plus the `granite_slabs` step rings and
    // `granite_pavers_herringbone` cap band; the treads live in the slab zone.
    let base = parts
        .iter()
        .filter(|part| {
            part.texture == Some("cq_plaza_granite")
                || part.texture == Some(archetypes::GROUND_GRANITE_SLABS)
                || part.texture == Some(archetypes::GROUND_GRANITE_PAVERS_HERRINGBONE)
        })
        .map(|part| &part.mesh)
        .collect::<Vec<_>>();
    assert!(
        base.iter().any(|m| !m.verts.is_empty()),
        "monument granite base missing"
    );
    let ground = chunk_ground_y(MONUMENT_X, MONUMENT_Z).unwrap_or(0.0);
    for height in [0.20, 0.40, 0.60] {
        let mut tops = 0usize;
        for mesh in &base {
            for tri in mesh.indices.chunks_exact(3) {
                let (a, b, c) = (
                    Vec3::from(mesh.verts[tri[0] as usize].pos),
                    Vec3::from(mesh.verts[tri[1] as usize].pos),
                    Vec3::from(mesh.verts[tri[2] as usize].pos),
                );
                let cross = (b - a).cross(c - a);
                // A collapsed quad still carries the +Y vertex normal the
                // frustum writes, so counting vertices alone would accept a
                // tread that draws no pixels.
                if cross.length() * 0.5 < 1e-5 {
                    continue;
                }
                let on_tread = [a, b, c]
                    .iter()
                    .all(|p| (p.y - ground - height).abs() < 1e-4);
                if !on_tread {
                    continue;
                }
                assert!(
                    cross.normalize().y > 0.999,
                    "tread at {height} is not wound upward"
                );
                tops += 1;
            }
        }
        assert!(tops >= 16, "missing octagonal tread at {height}");
    }
}

/// v0.2.10 compatibility: PR #2 refined the steps, entrance, clock and
/// stone UVs, but it must not undo v0.2.9's reproportioned silhouette.
#[test]
fn v0210_stone_pass_keeps_the_v029_monument_proportions() {
    // The slim shaft, raised head and low clock stage the v0.2.8/v0.2.9
    // passes settled on; the PR diff is detail, not a re-proportion.
    assert_eq!(SHAFT_APOTHEM, 1.86);
    assert_eq!(SHAFT_Y0, 3.10);
    assert_eq!(SHAFT_Y1, 19.30);
    assert_eq!(CLOCK_BAND_Y1, 21.10);
    assert_eq!(CLOCK_DIAL_R_M, 0.64);
    // The clock stage stays the photo's 1.7 m band, not the old gallery.
    assert!(
        (CLOCK_BAND_Y1 - SHAFT_CORNICE_Y1 - 1.68).abs() < 0.02,
        "clock stage changed height"
    );
    // Slender silhouette: shaft height is more than four times its width.
    let slenderness = (SHAFT_Y1 - SHAFT_Y0) / (2.0 * SHAFT_APOTHEM);
    assert!(
        slenderness > 4.0,
        "shaft is back to a fat post ({slenderness})"
    );

    let parts = monument_meshes();
    let ground = chunk_ground_y(MONUMENT_X, MONUMENT_Z).unwrap_or(0.0);
    let top = parts
        .iter()
        .flat_map(|part| &part.mesh.verts)
        .map(|v| v.pos[1])
        .fold(f32::MIN, f32::max);
    assert!(
        (top - ground - MONUMENT_HEIGHT_M).abs() < 1e-3,
        "spike tops out at {:.2} m, not {MONUMENT_HEIGHT_M}",
        top - ground
    );
    // The dome cap stays no wider than the clock band it grows from, so
    // the crown still tapers instead of ending on a hat.
    let dome = parts
        .iter()
        .find(|part| part.texture == Some("cq_monument_dome"))
        .expect("dome")
        .mesh
        .verts
        .iter()
        .map(|v| Vec3::new(v.pos[0] - MONUMENT_X, 0.0, v.pos[2] - MONUMENT_Z).length())
        .fold(0.0f32, f32::max);
    let band_radius = CLOCK_BAND_APOTHEM / (std::f32::consts::PI / 8.0).cos();
    assert!(
        dome <= band_radius + 1e-3,
        "dome radius {dome} is wider than the clock band ({band_radius})"
    );
}

/// CQ keeps its authored material color families and rounded parcel forms.
#[test]
fn cq_facades_keep_varied_material_colors_and_rounded_parcels() {
    assert_eq!(FACADE_FALLBACKS.len(), FACADE_FAMILIES.len());
    assert_eq!(FACADE_TILE_UV_M.len(), FACADE_FAMILIES.len());
    assert_eq!(FACADE_SURFACES.len(), FACADE_FAMILIES.len());
    let blue_glass = FACADE_FALLBACKS[0].0;
    let teal_glass = FACADE_FALLBACKS[8].0;
    let warm_stone = FACADE_FALLBACKS[3].0;
    let bronze_glass = FACADE_FALLBACKS[9].0;
    assert!(blue_glass.z > blue_glass.x, "blue glass lost its cool hue");
    assert!(teal_glass.y > teal_glass.x, "teal glass lost its green hue");
    assert!(warm_stone.x > warm_stone.z, "stone lost its warm hue");
    assert!(
        bronze_glass.x > bronze_glass.z,
        "bronze glass lost its warm hue"
    );

    // The shared corner solver still rounds a parcel footprint instead of
    // emitting four square corners.
    let half = (9.0f32, 6.5f32);
    let radius = corner_radius_m(half);
    assert!(radius > 0.0);
    let corners = [
        Vec2::new(-half.0, -half.1),
        Vec2::new(half.0, -half.1),
        Vec2::new(half.0, half.1),
        Vec2::new(-half.0, half.1),
    ];
    let ring = massing_proto::round_convex_corners(&corners, radius, corner_segments(radius));
    assert!(ring.len() > 4, "parcel footprint is no longer rounded");

    let mut mesh = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    push_parcel(
        &mut mesh,
        [0.0, 0.0],
        half,
        0.3,
        0.0,
        24.0,
        (24.0, 39.0),
        true,
    );
    assert!(!mesh.indices.is_empty());
    let vertical = mesh
        .verts
        .iter()
        .filter(|v| Vec3::from(v.normal).y.abs() < 0.2)
        .count();
    assert!(
        vertical > 16,
        "the extruded shell only has {vertical} vertical vertices, not a rounded ring"
    );
}

/// v0.2.10 compatibility: the chandelier lamps and the 2.2 x 1.4 m slab
/// paving are still emitted with the families the demolition registry knows.
#[test]
fn v0210_chandelier_lamps_and_slab_paving_survive() {
    assert_eq!(LAMP_COUNT, 8);
    assert_eq!(LAMP_BELLS_PER_POST, 5);
    let deck = PLAZA_DECK_Y + PLAZA_PAVEMENT_LIFT_M;
    let street = street_parts(deck);
    let families: Vec<_> = street.iter().filter_map(|prop| prop.texture).collect();
    assert_eq!(
        families,
        ["cq_painted_metal", "cq_lamp_enamel", "cq_plaza_granite"],
        "the street pass no longer draws post, bell shades and plinth"
    );

    assert_eq!(PAVING_SLAB_U_M, 1.05);
    assert_eq!(PAVING_SLAB_V_M, 1.05);
    assert_eq!(PAVING_JOINT_M, 0.032);
    let paving = paving_parts(deck);
    assert_eq!(paving.len(), 3, "light, course and border tones");
    for prop in &paving {
        // The slab field stays on the plain granite family: PR #2's
        // `cq_plaza_granite` carries a baked 4 x 4 tile grid that would
        // draw a second joint pattern across the 2.2 m slabs.
        assert_eq!(prop.texture, Some("cq_monument_granite"));
        assert!(!prop.cast_shadow, "a slab field must not cast 1 cm shadows");
    }
}

/// v0.2.10 compatibility: PR #2 was authored before the v0.2.9 wall and
/// gate runtime existed, so the merged tree must still carry all of it.
#[test]
fn v0210_wall_and_gates_survive_the_stone_pass() {
    use crate::city_chunks::walled_city;

    assert_eq!(
        walled_city::gates().len(),
        17,
        "gates dropped from the ring"
    );
    assert_eq!(
        walled_city::gate_doors().len(),
        8,
        "closed gates lost their breachable doors"
    );
    let runs = walled_city::wall_runs();
    assert!(!runs.is_empty());
    for run in runs {
        assert!(!run.mesh.indices.is_empty(), "{} is empty", run.name);
        assert_eq!(run.mesh.indices.len() % 3, 0);
        assert!(!run.hlod.indices.is_empty(), "{} has no HLOD", run.name);
    }
}

#[test]
fn monument_parts_are_multi_material() {
    let parts = monument_meshes();
    // 11 monument parts + 2 split granite ground zones + 6 plaza zone surfaces
    // (field, walkways, tactile pads, inner court, ring band, soil bed).
    assert_eq!(
        parts.len(),
        19,
        "monument materials, split granite zones and plaza ground zones"
    );
    for family in [
        "cq_monument_stone",
        "cq_monument_band",
        "cq_monument_dome",
        "cq_monument_spike",
        "cq_monument_granite",
        "cq_monument_marble",
        archetypes::GROUND_GRANITE_SLABS,
        archetypes::GROUND_GRANITE_PAVERS_HERRINGBONE,
        archetypes::GROUND_GRANITE_PAVERS_RUNNING_BOND,
        archetypes::GROUND_CONCRETE_PAVERS,
        archetypes::GROUND_TACTILE_YELLOW,
        archetypes::GROUND_SOIL_MULCH,
    ] {
        assert!(
            parts.iter().any(|p| p.texture == Some(family)),
            "monument/plaza lost the {family} material zone"
        );
    }
    for prop in &parts {
        assert!(!prop.mesh.verts.is_empty() && !prop.mesh.indices.is_empty());
        assert!(prop.tint.min_element() > 0.0);
        // The monument is stone, enamel and metal: nothing on it emits.
        assert!(
            prop.tint.max_element() <= 1.4,
            "{:?} would emit (tint {:?})",
            prop.texture,
            prop.tint
        );
    }
    let base = chunk_ground_y(MONUMENT_X, MONUMENT_Z).unwrap();
    let top = parts
        .iter()
        .flat_map(|prop| prop.mesh.verts.iter())
        .map(|v| v.pos[1])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        (top - (base + MONUMENT_HEIGHT_M)).abs() < 0.2,
        "monument top {top} vs base {base} + {MONUMENT_HEIGHT_M}"
    );
}

#[test]
fn monument_reads_cream_stone_with_a_copper_dome_and_slim_spike() {
    let parts = monument_meshes();
    let by_texture = |family: &str| {
        parts
            .iter()
            .find(|prop| prop.texture == Some(family))
            .unwrap_or_else(|| panic!("no monument part draws {family}"))
    };
    // Carved warm limestone shaft, toned down from the old near-white marble.
    let stone = by_texture("cq_monument_stone");
    assert!(
        stone.tint.x > stone.tint.z && stone.tint.z > 0.5 && stone.tint.max_element() < 0.85,
        "shaft tint {:?} is not carved limestone",
        stone.tint
    );
    // The clock band is dark enamel, and the red/white banding is gone.
    let band = by_texture("cq_monument_band");
    assert!(
        band.tint.max_element() <= 0.5,
        "the clock band must read dark (tint {:?})",
        band.tint
    );
    // Material breaks: grey-granite trim (cornice/string courses) and the
    // carved relief frieze are separate stone families from the shaft.
    let trim = by_texture("cq_monument_granite");
    assert!(
        trim.tint.max_element() < stone.tint.min_element(),
        "trim {:?} does not break off the limestone shaft {:?}",
        trim.tint,
        stone.tint
    );
    let relief = by_texture("cq_monument_marble");
    assert!(
        relief.mesh.indices.len() > 8 * 7 * 12,
        "the relief frieze has no carved blocks"
    );
    assert!(
        !parts.iter().any(|prop| prop.texture == Some("cq_red_band")),
        "the red/white banding is not in the reference"
    );
    // Copper dome with a real dome profile, and a slim spike on top.
    let dome = by_texture("cq_monument_dome");
    assert_eq!(dome.metallic, 0.72);
    let dome_top = dome
        .mesh
        .verts
        .iter()
        .map(|v| v.pos[1])
        .fold(f32::NEG_INFINITY, f32::max);
    let spike = by_texture("cq_monument_spike");
    let spike_top = spike
        .mesh
        .verts
        .iter()
        .map(|v| v.pos[1])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        spike_top > dome_top + 0.3,
        "the spike tops out at {spike_top:.2} m, the dome at {dome_top:.2} m"
    );
    let spike_width = spike
        .mesh
        .verts
        .iter()
        .map(|v| (v.pos[0] - MONUMENT_X).abs())
        .fold(0.0f32, f32::max);
    assert!(
        spike_width <= 0.25,
        "the spike is {:.2} m wide, not slim",
        spike_width * 2.0
    );
}

#[test]
fn monument_faces_outward_and_its_ribs_are_recessed() {
    let parts = monument_meshes();
    for prop in &parts {
        assert_eq!(
            archetypes::outward_winding_errors(&prop.mesh),
            0,
            "a {:?} monument face winds inward",
            prop.texture
        );
    }
    // The shaft carries a recessed rib slot on every face: the rib-shadow
    // mesh stays inside the shaft apothem, while the corner pilasters are the
    // only part that stands proud.
    let shadow = parts
        .iter()
        .find(|prop| prop.texture == Some("cq_monument_stone") && prop.rough > 0.6)
        .expect("no rib-shadow mesh");
    let radial = |mesh: &CpuMesh| {
        mesh.verts
            .iter()
            .map(|v| ((v.pos[0] - MONUMENT_X).powi(2) + (v.pos[2] - MONUMENT_Z).powi(2)).sqrt())
            .fold((f32::INFINITY, 0.0f32), |(lo, hi), d| {
                (lo.min(d), hi.max(d))
            })
    };
    let (shadow_min, shadow_max) = radial(&shadow.mesh);
    assert!(
        shadow_min < SHAFT_APOTHEM - 0.05,
        "the rib slot only reaches {shadow_min:.2} m: it is not recessed"
    );
    assert!(
        shadow_max <= SHAFT_APOTHEM + 0.06,
        "the rib slot reaches {shadow_max:.2} m, outside the {SHAFT_APOTHEM:.2} m face"
    );
    let stone = parts
        .iter()
        .find(|prop| prop.texture == Some("cq_monument_stone") && prop.rough < 0.6)
        .expect("no shaft mesh");
    let (_, proud) = radial(&stone.mesh);
    assert!(
        proud > SHAFT_APOTHEM + 0.15,
        "the corner pilasters reach {proud:.2} m, shaft panel is at {SHAFT_APOTHEM:.2} m"
    );
    // Four clock faces, one per cardinal elevation.
    let gold = parts
        .iter()
        .find(|prop| prop.texture == Some("cq_apple_metal") && prop.tint.x > 0.5)
        .expect("no clock bezel");
    assert!(gold.mesh.indices.len() > 4 * 3, "no clock bezel");
    let ink = parts
        .iter()
        .find(|prop| prop.texture == Some("cq_apple_metal") && prop.metallic < 0.5)
        .expect("no clock furniture");
    assert!(
        ink.mesh.indices.len() > 4 * 24 * 3,
        "clock hands/ticks missing"
    );
}

/// v0.3.1 WS-P2C: the stone pass adds chamfered cornice trim at both the
/// plinth and the crown, a carved relief frieze, and raised clock hour markers.
#[test]
fn monument_carves_cornice_bevels_relief_frieze_and_clock_markers() {
    let parts = monument_meshes();
    let ground = chunk_ground_y(MONUMENT_X, MONUMENT_Z).unwrap_or(0.0);
    let trim = parts
        .iter()
        .find(|p| p.texture == Some("cq_monument_granite"))
        .expect("no grey-granite trim part");
    let chamfer = trim
        .mesh
        .verts
        .iter()
        .filter(|v| {
            let ny = v.normal[1].abs();
            ny > 0.15 && ny < 0.95
        })
        .count();
    assert!(
        chamfer >= 16 * 8,
        "trim cornice carries only {chamfer} chamfered vertices"
    );
    let trim_y = trim
        .mesh
        .verts
        .iter()
        .map(|v| v.pos[1] - ground)
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), y| {
            (lo.min(y), hi.max(y))
        });
    assert!(
        trim_y.0 < 1.0 && trim_y.1 > 21.0,
        "trim spans {:.2}..{:.2} m: it must dress both plinth and crown",
        trim_y.0,
        trim_y.1
    );
    let relief = parts
        .iter()
        .find(|p| p.texture == Some("cq_monument_marble"))
        .expect("no relief frieze part");
    let relief_y = relief
        .mesh
        .verts
        .iter()
        .map(|v| v.pos[1] - ground)
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), y| {
            (lo.min(y), hi.max(y))
        });
    assert!(
        relief_y.0 > 3.5 && relief_y.1 < 5.5,
        "relief frieze spans {:.2}..{:.2} m, expected the shaft foot course",
        relief_y.0,
        relief_y.1
    );
    // Four clock faces with brass bezels, 12 raised hour batons and a chapter
    // ring: far more than the old 4-panel bezel-only mesh.
    let gold = parts
        .iter()
        .find(|p| p.texture == Some("cq_apple_metal") && p.tint.x > 0.5)
        .expect("no clock bezel");
    assert!(
        gold.mesh.indices.len() / 3 > 2200,
        "clock gold only has {} triangles; hour markers/chapter ring missing",
        gold.mesh.indices.len() / 3
    );
}

#[test]
fn map_label_names_the_loaded_city() {
    assert_eq!(map_label_for(None), HK_MAP_LABEL);
    assert_eq!(map_label_for(Some(DEFAULT_MAP_ID)), HK_MAP_LABEL);
    assert_eq!(map_label_for(Some(MAP_ID)), CQ_MAP_LABEL);
    assert_eq!(map_label_for(Some(" chongqing_cbd ")), CQ_MAP_LABEL);
    assert_eq!(map_label_for(Some("unknown_map")), HK_MAP_LABEL);
    assert!(HK_MAP_LABEL.contains("HONG KONG"));
    assert!(CQ_MAP_LABEL.contains("CHONGQING"));
    // The launch selector and the HUD badge share one label grammar.
    assert_eq!(
        format!("MAP · {}", crate::menu::MapChoice::HongKong.label()),
        HK_MAP_LABEL
    );
    assert_eq!(
        format!("MAP · {}", crate::menu::MapChoice::Chongqing.label()),
        CQ_MAP_LABEL
    );
}

#[test]
fn chongqing_is_the_boot_default_and_explicit_map_overrides_win() {
    let gta = vec!["--gta".to_string()];
    let mode_gta = vec!["--mode".to_string(), "gta".to_string()];
    let ordinary = vec!["--quality".to_string(), "performance".to_string()];
    let explicit_hk = vec!["--gta".to_string(), "--map=hk_downtown".to_string()];

    // The selector itself stays explicit-only: `active()` must not flip just
    // because a process was started without arguments.
    assert_eq!(requested_map_for(&[], None), None);
    assert_eq!(requested_map_for(&ordinary, None), None);

    // v0.2.13 item 1: the boot policy defaults to Chongqing, with or without
    // `--gta`, and an explicit selector still wins.
    for args in [&[][..], &ordinary[..], &gta[..], &mode_gta[..]] {
        assert_eq!(boot_map_for(args, None), MAP_ID, "{args:?}");
    }
    assert_eq!(boot_map_for(&explicit_hk, None), DEFAULT_MAP_ID);
    assert_eq!(boot_map_for(&gta, Some(DEFAULT_MAP_ID)), DEFAULT_MAP_ID);
    assert_eq!(boot_map_for(&explicit_hk, Some(MAP_ID)), DEFAULT_MAP_ID);
    assert_eq!(boot_map_for(&[], Some(" ")), MAP_ID);
    // Unknown ids pass through so `main` can reject them.
    assert_eq!(
        boot_map_for(&["--map".to_string(), "atlantis".to_string()], None),
        "atlantis"
    );
}

#[test]
fn slice_massing_has_no_inward_facing_walls() {
    let mut bad = 0usize;
    let mut tris = 0usize;
    for plan in chunk_plans() {
        for batch in &plan.mesh.high_batches {
            tris += batch.mesh.indices.len() / 3;
            bad += archetypes::outward_winding_errors(&batch.mesh);
        }
    }
    assert!(tris > 2_500, "only {tris} triangles compiled");
    assert_eq!(
        bad, 0,
        "{bad} backface-culled (inward-winding) triangles in the slice"
    );
}

#[test]
fn slice_has_a_podium_at_grade() {
    let plans = chunk_plans();
    let podiums = plans
        .iter()
        .flat_map(|p| p.mesh.high_batches.iter())
        .filter(|b| b.material == archetypes::FacadeMaterial::TerrazzoPodiumStone)
        .count();
    assert!(
        podiums > 10,
        "only {podiums} chunks carry a storefront band"
    );
}

#[test]
fn every_parcel_is_built_at_grade() {
    let (mean, worst) = parcel_coverage();
    assert!(mean >= 0.99, "mean parcel coverage {mean:.2}");
    assert!(worst >= 0.99, "a parcel is {worst:.2} built");
    let filled = chunk_plans()
        .iter()
        .flat_map(|p| p.mesh.high_batches.iter())
        .filter(|b| b.material != archetypes::FacadeMaterial::TerrazzoPodiumStone)
        .map(|b| (b.material.index(), b.mesh.verts.len()))
        .filter(|(_, verts)| *verts > 0)
        .count();
    assert!(
        filled > 20,
        "only {filled} facade batches carry parcel fill"
    );
}

#[test]
fn massing_stops_at_the_roof_cap() {
    let top = massing_top();
    let roof = highest_parcel_roof();
    assert!(
        (top - roof).abs() < 0.05,
        "massing top {top} vs tallest roof {roof}"
    );
    assert!(
        top <= CQ_BOUNDS_MAX.y,
        "massing top {top} escapes the slice envelope {}",
        CQ_BOUNDS_MAX.y
    );
    for plan in chunk_plans() {
        assert!(
            plan.mesh.high_batches.len() <= 1 + FACADE_FAMILIES.len(),
            "chunk ({},{}) has stray batches",
            plan.cx,
            plan.cz
        );
    }
}

/// Grounding invariant: the slab is at or above the highest terrain under
/// the footprint, and the foundation skirt reaches below the lowest corner.
/// The 62.7 m 洪崖洞 skirt is the real cliffside stilt-house stack: the
/// compiled street grade now cuts that slope, so the skirt is taller than
/// the old smooth field ever needed.
#[test]
fn every_building_base_meets_the_terrain() {
    for chunk in &lots().chunks {
        for row in &chunk.lots {
            let base = lot_base_y(row);
            let bottom = lot_foot_bottom(row);
            for corner in footprint_corners(row) {
                let terrain = terrain_y(corner.x, corner.y);
                assert!(
                    base >= terrain - 1e-3,
                    "lot {:?} base {base:.2} is below terrain {terrain:.2} at {corner:?}",
                    row.name
                );
                assert!(
                    bottom < terrain,
                    "lot {:?} skirt bottom {bottom:.2} does not reach terrain {terrain:.2}",
                    row.name
                );
            }
            assert!(
                base - bottom < 70.0,
                "lot {:?} needs a {:.1} m skirt",
                row.name,
                base - bottom
            );
        }
    }
}

/// The height field replaced the flat chunk plates: adjacent 8 m samples
/// must never step like the old 0-133 m plates did.
#[test]
fn terrain_field_has_no_chunk_cliffs() {
    let grid = terrain_grid();
    let mut worst = 0.0f32;
    for iz in 0..TERRAIN_NZ {
        for ix in 0..TERRAIN_NX {
            let h = grid[iz * TERRAIN_NX + ix];
            if ix + 1 < TERRAIN_NX {
                worst = worst.max((h - grid[iz * TERRAIN_NX + ix + 1]).abs());
            }
            if iz + 1 < TERRAIN_NZ {
                worst = worst.max((h - grid[(iz + 1) * TERRAIN_NX + ix]).abs());
            }
        }
    }
    // The designed 国泰 court is a 6 m opening over a 7 m rim, so ~6.6 m
    // between samples there is expected; the old chunk plates stepped by up
    // to 133 m at the same spacing.
    assert!(
        worst < 8.0,
        "terrain steps {worst:.1} m between 8 m samples"
    );
}

/// The moved landmarks land on a carriageway-free block.
#[test]
fn moved_landmarks_stand_clear_of_the_carriageway() {
    for mv in CQ_LAYOUT_MOVES {
        let row = lots()
            .chunks
            .iter()
            .flat_map(|chunk| chunk.lots.iter())
            .find(|row| row.osm_id == Some(mv.osm_id))
            .unwrap_or_else(|| panic!("{} is not in the slice", mv.label));
        for corner in footprint_corners(row) {
            for lane in &metamap().lanes {
                if lane.bridge || lane.tunnel || lane.control_points.len() < 2 {
                    continue;
                }
                let half_width =
                    (lane.width_m.max(3.2 * f32::from(lane.lanes_total))).clamp(2.5, 34.0) * 0.5;
                for pair in lane.control_points.windows(2) {
                    let a = Vec2::new(pair[0][0], pair[0][2]);
                    let b = Vec2::new(pair[1][0], pair[1][2]);
                    let ab = b - a;
                    let t = if ab.length_squared() < 1e-6 {
                        0.0
                    } else {
                        ((corner - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0)
                    };
                    let distance = (corner - (a + ab * t)).length();
                    assert!(
                        distance >= half_width - 0.05,
                        "{} corner {corner:?} is {distance:.2} m from {} (half width {half_width:.1})",
                        mv.label,
                        lane.street_name
                    );
                }
            }
        }
    }
}

/// The layout pass actually applied: moved rows sit on their anchors and the
/// Cbest / 重百 row is named.
#[test]
fn reference_layout_is_applied_to_the_document() {
    // The reference-layout pass is checked on its own output: the shipped
    // document may then be corrected again by the v0.2.13 street
    // reconciliation, which is a separate (and separately tested) pass.
    let mut authored: BuildingLotsDocument = serde_json::from_str(CQ_LOTS_JSON)
        .expect("assets/maps/chongqing_cbd/building_lots.json must stay schema-valid");
    apply_reference_layout(&mut authored);
    for mv in CQ_LAYOUT_MOVES {
        let row = authored
            .chunks
            .iter()
            .flat_map(|chunk| chunk.lots.iter())
            .find(|row| row.osm_id == Some(mv.osm_id))
            .expect("moved row");
        assert_eq!(row.center, mv.to, "{} was not moved", mv.label);
    }
    assert!(
        authored
            .chunks
            .iter()
            .flat_map(|chunk| chunk.lots.iter())
            .any(|row| row.name == CQ_CBEST_NAME),
        "Cbest / 重百大楼 is not named"
    );
    // Every reference-road name is present in the committed graph, so the
    // plan's five named streets all exist as drivable corridors.
    for street in ["民族路", "八一路", "五一路", "中华路", "五四路"] {
        assert!(
            metamap()
                .lanes
                .iter()
                .any(|lane| lane.street_name == street && !lane.bridge && !lane.tunnel),
            "reference street {street} is missing"
        );
    }
    assert!(
        street_mesh().indices.len() > 3_000,
        "street ribbons carry only {} indices",
        street_mesh().indices.len()
    );
}

#[test]
fn district_wire_ids_round_trip() {
    for district in [
        DistrictId::Jiefangbei,
        DistrictId::Hongyadong,
        DistrictId::JialingRiverside,
        DistrictId::Central,
    ] {
        assert_eq!(DistrictId::from_wire(district.wire_id()), Some(district));
        assert!(!district.label().is_empty());
    }
    assert_eq!(DistrictId::Central.is_chongqing(), false);
    assert_eq!(DistrictId::Hongyadong.is_chongqing(), true);
}

/// Design numbers from the Apple Store reference: ~15 m diameter, two
/// levels in ~10 m, on a raised platform beside 国泰广场.
#[test]
fn apple_store_cylinder_matches_the_reference_and_clears_the_spawn() {
    let deck = plaza_deck();
    let parts = apple_store(deck);
    let glass = parts
        .iter()
        .find(|p| p.texture == Some("cq_apple_glass"))
        .expect("no glass family");
    assert!(
        glass.alpha_blend,
        "the glazing must blend over the interior"
    );

    let (mut min, mut max) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
    for vertex in &glass.mesh.verts {
        let p = Vec3::from(vertex.pos);
        min = min.min(p);
        max = max.max(p);
    }
    let diameter = (max.x - min.x).max(max.z - min.z);
    assert!(
        (diameter - APPLE_RADIUS_M * 2.0).abs() < 0.6,
        "glass diameter {diameter:.2} m is not ~15 m"
    );
    assert!(
        (max.y - min.y - APPLE_GLASS_HEIGHT_M).abs() < 0.2,
        "glass is {:.2} m tall, expected {APPLE_GLASS_HEIGHT_M}",
        max.y - min.y
    );

    // Platform and steps stay inside the 106 x 102 m deck.
    let (px0, px1) = (
        MONUMENT_X - PLAZA_SIZE_X_M * 0.5,
        MONUMENT_X + PLAZA_SIZE_X_M * 0.5,
    );
    let (pz0, pz1) = (
        MONUMENT_Z - PLAZA_SIZE_Z_M * 0.5,
        MONUMENT_Z + PLAZA_SIZE_Z_M * 0.5,
    );
    assert!(APPLE_X - 13.4 > px0 && APPLE_X + 13.4 < px1);
    assert!(APPLE_Z - 13.4 > pz0 && APPLE_Z + 13.4 < pz1);

    // Spawn stays in the open: 40+ m from the store, 14 m from the monument.
    let spawn = spawn_pose();
    let to_store = ((spawn.x - APPLE_X).powi(2) + (spawn.z - APPLE_Z).powi(2)).sqrt();
    assert!(
        to_store > APPLE_PLATFORM_R_M + 5.0,
        "spawn is {to_store:.1} m from the Apple Store platform"
    );
    assert!(
        landmark_props().iter().any(|prop| {
            prop.texture == Some("cq_apple_glass") && !prop.mesh.indices.is_empty()
        }),
        "the Apple Store glass shell has no mesh collider source"
    );
}

/// v0.3.1 WS-P2C: the glass cylinder carries a structural rib frame, a visible
/// interior mezzanine silhouette and a stepped roof crown above the glazing.
#[test]
fn apple_store_glass_cylinder_has_rib_frame_mezzanine_and_crown() {
    let deck = plaza_deck();
    let parts = apple_store(deck);
    let floor = deck + APPLE_PLATFORM_RISE_M;
    let top = floor + APPLE_GLASS_HEIGHT_M;
    let metal = parts
        .iter()
        .find(|p| p.texture == Some("cq_apple_metal"))
        .expect("no stainless frame");
    let metal_top = metal
        .mesh
        .verts
        .iter()
        .map(|v| v.pos[1])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        metal_top > top + 0.2,
        "no roof crown above the glazing (metal top {metal_top:.2}, glass top {top:.2})"
    );
    let mezz_verts = parts
        .iter()
        .filter(|p| p.texture == Some("cq_monument_stone"))
        .flat_map(|p| &p.mesh.verts)
        .filter(|v| {
            let r = ((v.pos[0] - APPLE_X).powi(2) + (v.pos[2] - APPLE_Z).powi(2)).sqrt();
            r < APPLE_RADIUS_M - 0.2 && (v.pos[1] - (floor + 6.80)).abs() < 0.6
        })
        .count();
    assert!(
        mezz_verts > 100,
        "no interior mezzanine ring visible through the glass ({mezz_verts} verts)"
    );
}

/// v0.3.1 WS-P2C: the GUCCI storefront has real depth (glazing, dark bronze
/// frames, 3D sign lettering) and its interior glow reuses the WS-P0B
/// `cq_shopfronts` calibration instead of inventing brighter values.
#[test]
fn cbd_landmarks_carry_gucci_storefront_depth_and_calibrated_glow() {
    use crate::city_chunks::cq_shopfronts::{
        GLAZING_LIT_TINT, INTERIOR_PANEL_TINT, SHOP_EMISSIVE_TINT_MAX,
    };
    let deck = plaza_deck();
    let parts = cbd_four_landmarks(deck);
    let ef_center = Vec2::new(412.0, 688.0);
    let ef_facing = Vec2::new(MONUMENT_X, MONUMENT_Z) - ef_center;
    let fwd = ef_facing.normalize();
    let right = Vec2::new(fwd.y, -fwd.x);
    let ef_y0 = sample_front_ground(ef_center, right, fwd, 42.0, 11.0, deck);
    let shop_glass: Vec<_> = parts
        .iter()
        .filter(|p| p.texture == Some("cq_apple_glass") && p.alpha_blend)
        .collect();
    assert!(
        shop_glass.iter().any(|p| p.mesh.verts.iter().any(|v| {
            let r = ((v.pos[0] - ef_center.x).powi(2) + (v.pos[2] - ef_center.y).powi(2)).sqrt();
            r < 14.0 && v.pos[1] > ef_y0 && v.pos[1] < ef_y0 + 4.5
        })),
        "GUCCI storefront has no glazing on the Eagle Fortune frontage"
    );
    let lit: Vec<_> = parts
        .iter()
        .filter(|p| p.texture == Some("cq_lamp_enamel") && p.tint.max_element() > 1.4)
        .collect();
    assert!(
        lit.iter()
            .any(|p| (p.tint - GLAZING_LIT_TINT).length() < 1e-4),
        "missing calibrated glazing glow panels"
    );
    assert!(
        lit.iter()
            .any(|p| (p.tint - INTERIOR_PANEL_TINT).length() < 1e-4),
        "missing calibrated interior display panels"
    );
    for p in &lit {
        assert!(
            p.tint.max_element() <= SHOP_EMISSIVE_TINT_MAX,
            "storefront emissive {:?} exceeds the WS-P0B calibration ceiling",
            p.tint
        );
    }
    // Extruded gold GUCCI letters + sign-box rails sit on the sign box face
    // above the canopy (5.2..6.7 m above the podium floor).
    let sign_gold = parts
        .iter()
        .filter(|p| p.texture == Some("cq_apple_metal"))
        .flat_map(|p| &p.mesh.verts)
        .filter(|v| {
            let r = ((v.pos[0] - ef_center.x).powi(2) + (v.pos[2] - ef_center.y).powi(2)).sqrt();
            r > 11.0 && r < 14.5 && v.pos[1] > ef_y0 + 5.0 && v.pos[1] < ef_y0 + 6.8
        })
        .count();
    assert!(
        sign_gold > 200,
        "GUCCI sign-box lettering geometry missing ({sign_gold} gold verts)"
    );
}

/// The stack's 11 rises follow the surveyed 3.34 m perterrace, not the 5.05 m
/// the 111.5 m-west 沧白路 node produced, and the top terrace still lands on
/// 沧白路 through the cliff-top flight.
#[test]
fn hongyadong_terraces_climb_the_bank_at_the_surveyed_storey() {
    let layout = hongyadong_layout().expect("Hongyadong layout");
    assert_eq!(HONGYADONG_FLOORS, 12);
    // The upper anchor is the station on the parcel, not 沧白路's west node.
    let anchor = Vec2::new(
        layout.high.pos.x - HONGYADONG_CENTER.x,
        layout.high.pos.z - HONGYADONG_CENTER.y,
    );
    assert!(
        anchor.length() < 70.0,
        "the upper anchor is {:.1} m from the stack centre",
        anchor.length()
    );
    assert!(
        (layout.high.pos.y - layout.y_high).abs() < 10.0,
        "the upper anchor is {:.1} m above the L12 terrace",
        layout.high.pos.y - layout.y_high
    );
    // L1 sits on the 嘉陵江滨江路 frontage; each terrace is one surveyed storey.
    assert!((layout.y_low - layout.low.pos.y - 0.12).abs() < 1e-3);
    for pair in layout.bands.windows(2) {
        let storey = pair[1].y0 - pair[0].y0;
        assert!(
            (storey - HONGYADONG_STOREY_M).abs() < 1e-3,
            "storey height {storey:.3} m"
        );
    }
    let rise = layout.y_high - layout.y_low;
    assert!(
        (rise - 11.0 * HONGYADONG_STOREY_M).abs() < 1e-3 && (rise - 36.74).abs() < 0.01,
        "the terraces rise {rise:.2} m"
    );
    // The landing still meets 沧白路: whatever the climb the road renders above
    // the surveyed plane, the cliff-top flight carries it up to the pavement.
    let gap = layout.high.pos.y - 0.02 - layout.y_high;
    assert!(
        gap >= -0.1 && gap < 10.0,
        "the L12 landing is {gap:.2} m from the 沧白路 pavement"
    );
    assert!(
        layout.bands[0].y0 <= layout.bands[0].y1 - HONGYADONG_STOREY_M + 1e-3,
        "L12 has no storey of its own"
    );
}

/// Both aprons stop outside the carriageway the street document draws: the
/// walked strip ends at least a half-section plus its clear metre from the
/// centreline of *both* frontage roads, read from the document, not from
/// `depth − 6.5`.
#[test]
fn hongyadong_aprons_stop_outside_both_carriageways() {
    let layout = hongyadong_layout().expect("Hongyadong layout");
    let clearance = |name: &str, p: Vec2| -> f32 {
        hongyadong_named_road_point(name, p, f32::MAX)
            .map(|q| (Vec2::new(q.x, q.z) - p).length())
            .unwrap_or(f32::MAX)
    };
    for (name, edge, half) in [
        ("嘉陵江滨江路", layout.low_apron.1, layout.low_apron_half),
        ("沧白路", layout.high_apron.0, layout.high_apron_half),
    ] {
        assert!(half >= 12.0, "the {name} apron is only {half:.1} m wide");
        let mut worst = f32::MAX;
        for step in 0..=8 {
            let lateral = -half + 2.0 * half * step as f32 / 8.0;
            worst = worst.min(clearance(name, layout.point(lateral, edge)));
        }
        assert!(
            worst >= ROAD_HALF_SECTION_M,
            "the {name} apron reaches {worst:.2} m from its centreline, inside the {ROAD_HALF_SECTION_M:.2} m half-section"
        );
    }
    // The aprons are on the *outside* of each pavement, never over the road.
    assert!(layout.low_apron.1 < layout.low.depth - ROAD_HALF_SECTION_M);
    assert!(layout.high_apron.0 > layout.high.depth + ROAD_HALF_SECTION_M);
    assert!(
        (layout.low_apron.0 - layout.front_low).abs() < 1e-3
            && layout.low_apron.0 < layout.low_apron.1,
        "the lower apron does not join the L1 frontage"
    );
    assert!(
        (layout.high_apron.1 - layout.back_high).abs() < 1e-3
            && layout.high_apron.0 < layout.high_apron.1,
        "the upper apron does not join the L12 landing"
    );
}

/// The committed 洪崖洞 parcel is the one the stack can actually stand on, and
/// the built mass fits it with 0 m overhang on either axis.
///
/// v0.4.1 integration: the parcel used to be `200.5 x 69.6 m` at
/// `(544.84, 147.37)`, which protrudes 1.39 m into 嘉陵江滨江路's pavement and
/// stops 3.34 m short of 沧白路's.  It is `200.5 x 71.58 m` at
/// `(545.66, 149.60)` now — the clear band between the two pavement backs — so
/// both pavement backs sit inside it and the upper landing no longer borrows
/// street reserve.  The emitted document carries the bake's 0.1 m precision,
/// so the depth is asserted against the requested figure with that tolerance.
#[test]
fn hongyadong_footprint_fits_its_parcel() {
    let layout = hongyadong_layout().expect("Hongyadong layout");
    let row = lots()
        .chunks
        .iter()
        .flat_map(|chunk| chunk.lots.iter())
        .find(|row| row.osm_id == Some(939_578_294) || row.name == "洪崖洞")
        .expect("the 洪崖洞 parcel");
    assert!(
        (row.size[0] - 200.5).abs() < 0.05,
        "the parcel is {:.1} m wide",
        row.size[0]
    );
    assert!(
        row.size[1] >= 71.58 - 1e-3 && row.size[1] <= 71.58 + 0.05,
        "the parcel is {:.2} m deep, not the requested 71.58 m",
        row.size[1]
    );
    assert!(
        (row.center[0] - 545.66).abs() < 0.02 && (row.center[1] - 149.60).abs() < 0.02,
        "the parcel centre is {:?}, not (545.66, 149.60)",
        row.center
    );
    // Local `(lateral, depth)` of a world point in the parcel's own frame.
    let to_parcel = |pos: Vec3| {
        let (s, c) = (-row.yaw_rad).sin_cos();
        let dx = pos.x - row.center[0];
        let dz = pos.z - row.center[1];
        (dx * c - dz * s, dx * s + dz * c)
    };
    let mut worst_lateral: f32 = 0.0;
    let mut worst_depth: f32 = 0.0;
    for band in layout.bands {
        for (lateral, depth) in [
            (band.r0, band.front),
            (band.r1, band.front),
            (band.r0, band.back),
            (band.r1, band.back),
        ] {
            let p = layout.point(lateral, depth);
            let (lx, lz) = to_parcel(Vec3::new(p.x, 0.0, p.y));
            worst_lateral = worst_lateral.max(lx.abs() - row.size[0] * 0.5);
            worst_depth = worst_depth.max(lz.abs() - row.size[1] * 0.5);
        }
    }
    assert!(
        worst_lateral <= 1e-3 && worst_depth <= 1e-3,
        "the stack overhangs its parcel by {worst_lateral:.2} m lateral / {worst_depth:.2} m deep"
    );

    // The mesh agrees: every vertex of the drawn stack and its aprons is inside
    // the parcel.  There is no landing reserve any more, because the parcel now
    // reaches both pavement backs.
    let mut outside: f32 = 0.0;
    let mut outside_at = Vec3::ZERO;
    for part in hongyadong_complex() {
        for vertex in &part.mesh.verts {
            let pos = Vec3::from(vertex.pos);
            let (lx, lz) = to_parcel(pos);
            let over = (lx.abs() - row.size[0] * 0.5)
                .max(lz.abs() - row.size[1] * 0.5)
                .max(0.0);
            if over > outside {
                outside = over;
                outside_at = pos;
            }
        }
    }
    assert!(
        outside <= 0.02,
        "the drawn stack stands {outside:.2} m outside its parcel at {outside_at:?}"
    );

    // Both frontage roads' pavement backs are inside the parcel: that is what
    // the re-keyed lot buys, and it is why the upper landing needs no street
    // reserve.  Depths are XZ-only, so this is exact (road heights are not).
    let pavement_back_low = layout.low.depth - ROAD_HALF_SECTION_M;
    let pavement_back_high = layout.high.depth + ROAD_HALF_SECTION_M;
    assert!(
        pavement_back_low <= layout.parcel_front + 1e-3,
        "嘉陵江滨江路's pavement back ({pavement_back_low:.2}) is outside the parcel front ({:.2})",
        layout.parcel_front
    );
    assert!(
        pavement_back_high >= layout.parcel_back - 1e-3,
        "沧白路's pavement back ({pavement_back_high:.2}) is outside the parcel back ({:.2})",
        layout.parcel_back
    );
    // ... and the aprons still stop outside the carriageways themselves.
    assert!(
        layout.low_apron.1 <= pavement_back_low + 1e-3
            && layout.high_apron.0 >= pavement_back_high - 1e-3,
        "an apron reaches into a carriageway: low {:.2}/{:.2}, high {:.2}/{:.2}",
        layout.low_apron.1,
        pavement_back_low,
        layout.high_apron.0,
        pavement_back_high
    );
    println!(
        "[v041] 洪崖洞 parcel: {:.1} x {:.2} m at ({:.2}, {:.2}); mass {:.1} x {:.1} m, \
         overhang {worst_lateral:.3} / {worst_depth:.3} m, mesh outside {outside:.3} m; \
         pavement backs {pavement_back_low:.2} / {pavement_back_high:.2} in parcel \
         {:.2} / {:.2}",
        row.size[0],
        row.size[1],
        row.center[0],
        row.center[1],
        layout.bands[0].width(),
        layout.front_low - layout.back_high,
        layout.parcel_front,
        layout.parcel_back,
    );
}

/// The L12 / 沧白路 junction, pinned in whichever state the merged tree is in.
///
/// The stack stream measured the *rendered* 沧白路 at the parcel at 66.56 m
/// against the survey's 58.74 m: `smooth_drivable_network`'s Laplacian pass
/// re-grades that section (+7.82 m), so a level upper apron has nowhere to
/// stand and the stack ships a cliff-top flight of 44 risers to the pavement.
/// The routes stream re-grades the district but its own hand-off records that
/// the network-wide least-squares solve is still open, so the flight is what
/// the merged tree actually has.
///
/// This test accepts either outcome, but never silently: a level junction must
/// be level (and carry no flight colliders), and a raised junction must be a
/// real authored stair the walker can climb to the pavement.  The 7.4..8.1 m
/// band is the pin — if the re-grade lands, this fails and has to be re-pinned
/// with the level branch.
#[test]
fn hongyadong_upper_landing_meets_cangbai_road() {
    let layout = hongyadong_layout().expect("Hongyadong layout");
    let road_y = layout.high.pos.y;
    let rise = road_y - 0.02 - layout.y_high;
    let decks = super::hyd_vertical::authored_decks();
    let frame = hongyadong_frame().expect("洪崖洞 frame");
    // The flight's own numbers, as the walk colliders build them.
    let steps = (rise / 0.176).ceil() as usize;
    let lateral0 = layout.high.lateral - 1.5;
    let depth = (layout.high_apron.0 + layout.high_apron.1) * 0.5;
    let walk_support = |step: usize, ceiling: f32| -> Option<f32> {
        let lateral = lateral0 + 0.30 * step as f32;
        let p = frame.to_world(lateral, depth, 0.0);
        super::hyd_vertical::support_from(&decks, p.x, p.z, ceiling).map(|s| s.y)
    };
    if rise <= 0.05 {
        // Level junction: the apron itself must reach the pavement, and there
        // must be no flight colliders between the two.
        let apron = super::hyd_vertical::support_from(
            &decks,
            layout.point(0.0, layout.high_apron.0).x,
            layout.point(0.0, layout.high_apron.0).y,
            f32::MAX,
        )
        .expect("upper apron support");
        assert!(
            (apron.y - (road_y - 0.02)).abs() <= 0.05,
            "the upper landing is {} m below 沧白路 but ships no flight",
            road_y - 0.02 - apron.y
        );
        return;
    }
    // Raised junction: an authored stair of ≤0.176 m risers over ≥0.30 m treads.
    assert!(
        (7.4..=8.1).contains(&rise),
        "the L12 / 沧白路 gap is {rise:.2} m, outside the pinned 7.4..8.1 m band \
         (rendered 沧白路 {road_y:.2} m against the surveyed 58.74 m)"
    );
    assert!(steps >= 40, "the cliff-top flight has only {steps} risers");
    let riser = rise / steps as f32;
    assert!(
        riser <= 0.176,
        "the cliff-top flight has a {riser:.3} m riser"
    );
    // One 0.30 m tread per riser, and a grade over the foot cap: this is a stair
    // by `grade_spans`' classification, not a ramp pretending to be one.
    let grade = rise / (0.30 * steps as f32);
    assert!(
        grade > 0.35,
        "the cliff-top flight only climbs at {:.0} %",
        grade * 100.0
    );
    // Walk it: every station stands on the tread the colliders publish, and the
    // flight's head is the pavement.
    let mut missing = 0usize;
    let mut worst_step = 0.0f32;
    let mut last = layout.y_high + 0.16;
    for step in 0..=steps {
        let want = layout.y_high + rise * step as f32 / steps as f32;
        // The tread box that covers this station tops out one riser above it, so
        // the ceiling has to admit that much; nothing higher is on the flight.
        match walk_support(step.min(steps.saturating_sub(1)), want + 0.20) {
            Some(top) => {
                let delta = (top - want).abs();
                if delta > 0.20 {
                    missing += 1;
                }
                worst_step = worst_step.max(delta);
                last = top;
            }
            None => missing += 1,
        }
    }
    assert_eq!(
        missing, 0,
        "the cliff-top flight has {missing} unsupported stations (walked to {last:.2} m)"
    );
    assert!(
        worst_step <= 0.20,
        "a station of the cliff-top flight is {worst_step:.2} m off its tread"
    );
    assert!(
        (last - (road_y - 0.02)).abs() <= 0.20,
        "the cliff-top flight ends {:.2} m below the pavement",
        road_y - 0.02 - last
    );
    println!(
        "[v041] L12 / 沧白路: rendered {road_y:.2} m vs surveyed 58.74 m, cliff-top flight \
         {rise:.2} m over {steps} risers of {riser:.3} m, worst station {worst_step:.3} m, \
         head {last:.2} m"
    );
}

/// No terrace floats and none buries itself: at every station of its uphill
/// face the stack carries rock from its deck plane across the sampled ground
/// plane, and the lower three bays stand on stilts that reach the riverbank.
#[test]
fn hongyadong_every_terrace_meets_the_bank() {
    let layout = hongyadong_layout().expect("Hongyadong layout");
    let parts = hongyadong_complex();
    let rock = parts
        .iter()
        .find(|p| p.texture == Some("cq_fv_pier_stone_dark"))
        .expect("retaining stone");
    let timber = parts
        .iter()
        .find(|p| p.texture == Some("cq_painted_metal"))
        .expect("timber");
    // Stack-frame `(lateral, depth)` of a world vertex.
    let (sy, cy) = HONGYADONG_YAW.sin_cos();
    let fwd = Vec2::new(sy, -cy);
    let right = Vec2::new(-fwd.y, fwd.x);
    let frame = |v: &Vertex| {
        let o = Vec2::new(
            v.pos[0] - HONGYADONG_CENTER.x,
            v.pos[2] - HONGYADONG_CENTER.y,
        );
        (o.dot(right), o.dot(fwd))
    };
    let y_range_near = |mesh: &CpuMesh,
                        lateral: f32,
                        depth: f32,
                        half_lat: f32,
                        half_dep: f32|
     -> Option<(f32, f32)> {
        let mut lo = f32::MAX;
        let mut hi = f32::MIN;
        let mut found = false;
        for v in &mesh.verts {
            let (lat, dep) = frame(v);
            if (lat - lateral).abs() <= half_lat && (dep - depth).abs() <= half_dep {
                found = true;
                lo = lo.min(v.pos[1]);
                hi = hi.max(v.pos[1]);
            }
        }
        found.then_some((lo, hi))
    };
    for band in layout.bands {
        for step in 0..5 {
            let lateral = band.r0 + band.width() * (0.1 + 0.2 * step as f32);
            let at = layout.point(lateral, band.back - 0.9);
            let ground = terrain_y(at.x, at.y);
            let (lo, hi) = y_range_near(&rock.mesh, lateral, band.back - 0.9, band.width(), 1.4)
                .unwrap_or_else(|| {
                    panic!(
                        "no retaining mass behind L{} at ({:.1}, {:.1})",
                        band.y0, at.x, at.y
                    )
                });
            assert!(
                lo <= ground + 0.05,
                "L{} floats {:.2} m over the bank at ({:.1}, {:.1})",
                band.y0,
                lo - ground,
                at.x,
                at.y
            );
            assert!(
                hi >= band.y0 - 0.05,
                "L{} leaves the bank {:.2} m short of its deck at ({:.1}, {:.1})",
                band.y0,
                band.y0 - hi,
                at.x,
                at.y
            );
        }
    }
    // 吊脚楼: the lower bays stand on stilts, and every stilt reaches the ground.
    let mut stilts = 0usize;
    for band in layout.bands.iter().take(3) {
        let count = ((band.width() / 6.0).round() as usize).clamp(6, 34);
        for step in 0..=count {
            let lateral = band.r0 + 2.0 + (band.width() - 4.0) * step as f32 / count as f32;
            let at = layout.point(lateral, band.front + GALLERY_PROJECTION_M - 0.25);
            let ground = terrain_y(at.x, at.y);
            if ground >= band.y0 - 0.8 {
                continue;
            }
            let (lo, hi) = y_range_near(
                &timber.mesh,
                lateral,
                band.front + GALLERY_PROJECTION_M - 0.25,
                0.6,
                0.6,
            )
            .unwrap_or_else(|| panic!("no stilt under L{} at ({:.1}, {:.1})", band.y0, at.x, at.y));
            assert!(
                lo <= ground + 0.05 && hi >= band.y0 - 0.10,
                "L{} stilt at ({:.1}, {:.1}) spans [{lo:.2}, {hi:.2}] between ground {ground:.2} and deck {:.2}",
                band.y0,
                at.x,
                at.y,
                band.y0
            );
            stilts += 1;
        }
    }
    assert!(stilts >= 8, "only {stilts} stilts carry the river bays");
}

/// A rifle burst into the stack's own geometry opens the terraces, the
/// retaining walls and the shopfronts: all three register a demolition policy
/// through `cbd_demolition.rs` and the AK-47 round the ballistics system fires
/// punches a hole in each.
#[test]
fn hongyadong_terraces_open_under_rifle_fire() {
    use engine_physics::{BatchVert, DestructibleBatch, HybridPhysicsWorld};

    let props = hongyadong_complex();
    let rounds_to_open = |family: &str| -> usize {
        let prop = props
            .iter()
            .find(|prop| prop.texture == Some(family))
            .unwrap_or_else(|| panic!("the stack draws no {family}"));
        let policy = crate::city_chunks::cbd_demolition::for_prop_texture(family)
            .unwrap_or_else(|| panic!("{family} registers no demolition policy"));
        let mut world = HybridPhysicsWorld::new(1.0 / 128.0);
        let verts = prop
            .mesh
            .verts
            .iter()
            .map(|v| BatchVert {
                pos: v.pos,
                normal: v.normal,
                uv: v.uv,
                tangent: v.tangent,
            })
            .collect();
        let mut batch = DestructibleBatch::new_with_profile(
            &mut world,
            0,
            policy.profile,
            0,
            0,
            prop.tint,
            0.0,
            verts,
            prop.mesh.indices.clone(),
        );
        batch.drawn_by_map = false;
        world.step();
        let (target, normal) = prop
            .mesh
            .verts
            .iter()
            .map(|v| (Vec3::from(v.pos), Vec3::from(v.normal)))
            .find(|(p, n)| n.y.abs() < 0.45 && p.y > 30.0)
            .or_else(|| {
                prop.mesh
                    .verts
                    .iter()
                    .map(|v| (Vec3::from(v.pos), Vec3::from(v.normal)))
                    .find(|(_, n)| n.y.abs() < 0.45)
            })
            .expect("the stack surface has no face to shoot");
        for shot in 0..14usize {
            let res = batch.apply_impact(&world, target, normal, -normal, 0.065, 12.5, 2.6);
            batch.rebuild_collider(&mut world);
            world.step();
            if res.breached || batch.has_hole {
                return shot + 1;
            }
        }
        panic!("{family} never opened under a rifle burst");
    };

    // Terraces (granite paving), retaining walls / podiums (pier stone) and
    // shopfronts (render) each take a breach.
    for family in [
        "cq_fv_pier_stone_dark",
        "cq_fv_mixed_render_warm",
        archetypes::GROUND_GRANITE_PAVERS_HERRINGBONE,
    ] {
        let rounds = rounds_to_open(family);
        assert!(rounds <= 14, "{family} needed {rounds} rounds to open");
    }
    // The tiled pavilion roofs are registered too.
    assert!(
        crate::city_chunks::cbd_demolition::for_prop_texture("cq_fv_mixed_tile_cream").is_some()
    );
}

/// Ten surfaces, each with authored geometry: the count `hongyadong_complex()`
/// has returned since v0.3.1.  The two tests at `:1977`/`:2030` asserted 6 and
/// were stale; this names the ten instead of loosening them.
#[test]
fn hongyadong_draws_ten_surfaces() {
    let parts = hongyadong_complex();
    assert_eq!(parts.len(), 10);
    let mut families: Vec<&str> = parts.iter().filter_map(|p| p.texture).collect();
    families.sort_unstable();
    let mut expected = vec![
        "cq_fv_mixed_render_warm",
        "cq_fv_mixed_tile_cream",
        "cq_fv_pier_stone_dark",
        "cq_lamp_enamel",
        "cq_lamp_enamel",
        "cq_lamp_enamel",
        "cq_lamp_enamel",
        "cq_lamp_enamel",
        "cq_painted_metal",
        archetypes::GROUND_GRANITE_PAVERS_HERRINGBONE,
    ];
    expected.sort_unstable();
    assert_eq!(families, expected);
    for part in &parts {
        assert!(
            !part.mesh.indices.is_empty() && !part.mesh.verts.is_empty(),
            "{} has no authored geometry",
            part.texture.unwrap_or("-")
        );
        assert!(
            crate::city_chunks::cbd_demolition::for_prop_texture(part.texture.unwrap_or(""))
                .is_some(),
            "{} does not register a demolition policy",
            part.texture.unwrap_or("-")
        );
    }
}

#[test]
fn hongyadong_material_families_have_complete_pbr_maps() {
    let parts = hongyadong_complex();
    assert_eq!(parts.len(), 10);
    for part in parts {
        let family = part.texture.expect("Hongyadong part has a family");
        let dir = crate::runtime_paths::asset_path(archetypes::prop_texture_dir(family));
        for (kind, names) in [
            ("albedo", &["albedo.jpg", "albedo.png"][..]),
            ("normal", &["normal.jpg", "normal.png"][..]),
            ("roughness", &["rough.jpg", "rough.png"][..]),
        ] {
            assert!(
                names.iter().any(|name| dir.join(name).is_file()),
                "{family} is missing its {kind} map"
            );
        }
    }
}

/// The named CBD towers carry their own facade dressing: floor bands, stone
/// fins, a crown for WFC and the authored metal colonnades.
#[test]
fn landmark_facades_carry_bands_fins_and_crowns() {
    let props = facade_dressing();
    assert_eq!(
        props.len(),
        7,
        "bands/fins/crown/podium/maroon/shopfront/columns"
    );
    // One fin mesh must hold 英利's 3.2 m fins over a 113.9 m frontage.
    let fins = props
        .iter()
        .find(|p| p.texture == Some("cq_monument_granite"))
        .expect("no fin mesh");
    assert!(
        fins.mesh.verts.len() > 4 * 20 * 3 * 4,
        "only {} fin vertices",
        fins.mesh.verts.len()
    );
    // WFC is the only crown: its lattice reaches above the 339 m roof.
    let apex = props
        .iter()
        .filter(|p| p.texture == Some("cq_apple_metal"))
        .flat_map(|p| p.mesh.verts.iter())
        .map(|v| v.pos[1])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(apex > 340.0, "crown apex only {apex:.1} m");
    // The 重庆百货 frontage is a colonnade, not a full-height LED wall.
    let columns = props
        .iter()
        .find(|p| p.texture == Some("cq_metal_column"))
        .expect("no colonnade");
    assert!(columns.tint.max_element() <= 1.0);
    assert!(
        !props.iter().any(|p| p.texture == Some("cq_led_cyan")),
        "the tall cyan light prop is replaced by columns"
    );
}

/// The 国泰 court is a real -6 m opening: the deck is emitted as four strips
/// around it and the court props reach the pit floor.
#[test]
fn sunken_court_is_a_six_metre_opening() {
    let deck = plaza_deck();
    let pit_floor = deck - PIT_DEPTH_M;
    assert!((PIT_DEPTH_M - 6.0).abs() < 1e-6);
    let ground = ground_mesh();
    // Four deck strips + two chunk plates + the catch plate.
    assert!(ground.verts.len() >= 7 * 4);
    let props = sunken_court(deck);
    let deepest = props
        .iter()
        .flat_map(|p| p.mesh.verts.iter())
        .map(|v| v.pos[1])
        .fold(f32::INFINITY, f32::min);
    assert!(
        (deepest - pit_floor).abs() < 0.05,
        "court floor {deepest:.2} vs {pit_floor:.2}"
    );
    // The court is inside the 106 x 102 m deck and outside the spawn.
    assert!(PIT_X0 > MONUMENT_X - PLAZA_SIZE_X_M * 0.5);
    assert!(PIT_Z1 < MONUMENT_Z - PLAZA_SIZE_Z_M * 0.5 + PLAZA_SIZE_Z_M);
    let spawn = spawn_pose();
    assert!(
        spawn.z > PIT_Z1 + 5.0,
        "spawn {:.1} overlaps the court edge {PIT_Z1}",
        spawn.z
    );
    // The railing must not seal the stair opening.
    assert!(PIT_STAIR_Z0 > PIT_Z0 && PIT_STAIR_Z1 < PIT_Z1);
}

/// The paving carries the darker border course and the slab field, and the
/// granite family has a real albedo/normal/rough pack (no flat colour).
#[test]
fn paving_has_a_border_grid_and_a_pbr_family() {
    let deck = plaza_deck();
    let props = plaza_props(deck);
    let granite = props
        .iter()
        .filter(|p| p.texture == Some("cq_plaza_granite"))
        .collect::<Vec<_>>();
    assert!(
        granite.len() >= 2,
        "grid, perimeter and planter share granite"
    );
    let total: usize = granite.iter().map(|p| p.mesh.verts.len()).sum();
    assert!(total > 400, "only {total} granite prop vertices");
    let dir =
        crate::runtime_paths::asset_path("assets/maps/chongqing_cbd/textures/cq_plaza_granite");
    for name in ["albedo.jpg", "normal.jpg", "rough.jpg"] {
        assert!(dir.join(name).is_file(), "granite missing {name}");
    }
}

/// v0.3.1 WS-P0F: every non-road ground surface (monument plaza zones,
/// Apple Store platform, Hongyadong stepped plaza, art museum steps/deck,
/// GUCCI forecourt) binds a Wave-0 ground set and the plaza zones sit on the
/// deck datum without casting shadows.
#[test]
fn landmark_ground_zones_bind_the_wave0_ground_stack() {
    let props = landmark_props();
    let ground_props: Vec<_> = props
        .iter()
        .filter(|p| {
            p.texture
                .is_some_and(|f| archetypes::ground_family_set(f).is_some())
        })
        .collect();
    for family in [
        archetypes::GROUND_GRANITE_PAVERS_RUNNING_BOND,
        archetypes::GROUND_GRANITE_PAVERS_HERRINGBONE,
        archetypes::GROUND_GRANITE_SLABS,
        archetypes::GROUND_CONCRETE_PAVERS,
        archetypes::GROUND_TACTILE_YELLOW,
        archetypes::GROUND_SOIL_MULCH,
        archetypes::GROUND_TERRAZZO_INTERIOR,
        archetypes::GROUND_CURB_GRANITE,
    ] {
        assert!(
            ground_props.iter().any(|p| p.texture == Some(family)),
            "no landmark ground surface binds {family}"
        );
    }
    for prop in &ground_props {
        let family = prop.texture.unwrap();
        let set = archetypes::ground_family_set(family).unwrap();
        let dir = crate::runtime_paths::asset_path(archetypes::prop_texture_dir(family));
        for map in [
            "albedo.jpg",
            "normal.jpg",
            "rough.jpg",
            "macro.png",
            "seams.png",
            "height.png",
        ] {
            assert!(dir.join(map).is_file(), "ground set {set} is missing {map}");
        }
        let tile = archetypes::ground_family_tile_metres(family);
        assert!(
            (0.6..=2.4).contains(&tile),
            "{set} tile {tile} m is not a realistic paver scale"
        );
    }
    // Monument plaza zones: flat, shadowless and above the paving deck.
    let deck = plaza_deck();
    let monument = monument_meshes();
    let field = monument
        .iter()
        .find(|p| p.texture == Some(archetypes::GROUND_GRANITE_PAVERS_RUNNING_BOND))
        .expect("plaza field zone");
    assert!(!field.cast_shadow, "plaza field casts shadows");
    assert!(
        field.mesh.verts.len() > 1_000 * 4,
        "plaza field only carries {} verts",
        field.mesh.verts.len()
    );
    let mut plaza_zones = 0usize;
    for prop in &monument {
        let Some(family) = prop.texture else { continue };
        if archetypes::ground_family_set(family).is_none() {
            continue;
        }
        let max_y = prop
            .mesh
            .verts
            .iter()
            .map(|v| v.pos[1])
            .fold(f32::NEG_INFINITY, f32::max);
        // The monument's own split step/cap meshes rise above the deck; the
        // plaza zones are the flat surfaces lying on it.
        if max_y > deck + 0.6 {
            continue;
        }
        plaza_zones += 1;
        assert!(!prop.cast_shadow, "{family} plaza zone casts shadows");
        for v in &prop.mesh.verts {
            assert!(
                (deck..=deck + 0.5).contains(&v.pos[1]),
                "{family} vertex at y={:.3} is off the plaza deck {deck:.3}",
                v.pos[1]
            );
            assert!(
                !(PIT_X0..=PIT_X1).contains(&v.pos[0]) || !(PIT_Z0..=PIT_Z1).contains(&v.pos[2]),
                "{family} floats over the sunken court opening"
            );
        }
    }
    assert!(
        plaza_zones >= 6,
        "expected field, walkways, tactile, inner court, ring and soil zones; got {plaza_zones}"
    );
}

/// CQ is a map-only build: no vehicle, bot or NPC anchor may survive from
/// the slice document into the runtime.
#[test]
fn chongqing_is_entity_free() {
    assert!(
        metamap().parked_vehicles.is_empty(),
        "the slice still carries parked-vehicle anchors"
    );
    // The road graph stays (ground plates, minimap and terrain height read
    // it) but nothing authors an entity spawn.
    assert!(!metamap().nodes.is_empty());
    assert!(!waypoints().is_empty());
}

/// v0.3.1 WS-P3C: synthetic Times-Square-like lobby used by the interior tests
/// (far from the real landmark anchors so its light registration never
/// collides with the built landmark lobbies).
fn p3c_test_lobby() -> MallLobby {
    MallLobby {
        center: Vec2::new(900.0, 900.0),
        right: Vec2::new(0.835, 0.550),
        fwd: Vec2::new(-0.550, 0.835),
        y0: 81.06,
        r0: 2.5,
        r1: 26.5,
        f0: -18.2,
        f1: -2.5,
        door_r0: 12.0,
        door_r1: 16.8,
        door_h: 4.4,
        front_f: 4.5,
        tunnel_f1: None,
        tunnel_patch: None,
        sign_tint: Vec3::new(1.65, 1.35, 0.92),
        sign_y: 4.44,
        sign_f0: 5.2,
        line_front: false,
        skirt: 6.2,
        add_jambs: false,
        cover: None,
    }
}

fn p3c_assert_family_on_disk(family: &str) {
    let dir = crate::runtime_paths::asset_path(archetypes::prop_texture_dir(family));
    for (kind, names) in [
        ("albedo", &["albedo.jpg", "albedo.png"][..]),
        ("normal", &["normal.jpg", "normal.png"][..]),
        (
            "roughness",
            &["rough.jpg", "rough.png", "roughness.jpg"][..],
        ),
    ] {
        assert!(
            names.iter().any(|name| dir.join(name).is_file()),
            "{family} is missing its {kind} map"
        );
    }
}

#[test]
fn mall_lobby_builds_retail_set_pieces_and_resolves_materials() {
    let lobby = p3c_test_lobby();
    let mut parts = Vec::new();
    push_mall_lobby(&mut parts, &lobby);
    assert!(parts.len() >= 18, "lobby only draws {} parts", parts.len());
    for part in &parts {
        let family = part.texture.expect("lobby part has a family");
        p3c_assert_family_on_disk(family);
    }
    let family = |name: &str| {
        parts
            .iter()
            .find(|p| p.texture == Some(name))
            .unwrap_or_else(|| panic!("lobby has no {name} part"))
    };
    // Polished terrazzo floor (WS-P0F) is still the lobby floor family.
    let floor = parts
        .iter()
        .find(|p| p.texture == Some(archetypes::GROUND_TERRAZZO_INTERIOR))
        .expect("lobby floor must stay terrazzo_interior");
    assert!(!floor.mesh.indices.is_empty());
    // Escalator: proper treads at 16 distinct step heights.
    let esc = family("cq_apple_metal");
    let mut tread_levels: Vec<i32> = esc
        .mesh
        .verts
        .iter()
        .filter(|v| v.normal[1] > 0.9)
        .map(|v| (v.pos[1] * 50.0).round() as i32)
        .collect();
    tread_levels.sort_unstable();
    tread_levels.dedup();
    let mezz_y = lobby.y0 + 2.85;
    let step_levels = tread_levels
        .iter()
        .filter(|&&y| {
            let y = y as f32 / 50.0;
            y > lobby.y0 + 0.1 && y <= mezz_y + 0.05
        })
        .count();
    assert!(
        step_levels >= 12,
        "escalator needs real tread/riser steps, found {step_levels} height levels"
    );
    // Continuous glass balustrades (tall, not per-step cubes).
    let glass = family("cq_apple_glass");
    assert!(glass.alpha_blend, "escalator balustrades must blend");
    let glass_top = glass
        .mesh
        .verts
        .iter()
        .map(|v| v.pos[1])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        glass_top > mezz_y + 0.8,
        "escalator glass balustrades reach only {glass_top:.2} m"
    );
    // Sloped truss / handrail bars in the dark shell metal.
    let sloped = parts
        .iter()
        .filter(|p| p.texture == Some("cq_painted_metal"))
        .flat_map(|p| &p.mesh.verts)
        .filter(|v| {
            let ny = v.normal[1].abs();
            ny > 0.15 && ny < 0.95
        })
        .count();
    assert!(
        sloped >= 40,
        "no sloped escalator truss/handrail faces ({sloped} verts)"
    );
}

#[test]
fn mall_lobby_light_anchors_are_grounded_and_finite() {
    let lobby = p3c_test_lobby();
    let anchors = mall_lobby_light_anchors(&lobby);
    assert_eq!(anchors.len(), 3, "three anchors per lobby");
    let ceil = lobby.y0 + 5.8;
    for a in &anchors {
        assert!(a.position.is_finite(), "non-finite anchor {:?}", a.position);
        assert!(
            a.position.y > lobby.y0 && a.position.y < ceil,
            "anchor {} floats outside the room (y0 {:.2}, ceil {:.2})",
            a.position.y,
            lobby.y0,
            ceil
        );
        assert!(a.radius > 3.0 && a.radius <= 16.0);
        assert!(a.intensity > 0.5 && a.intensity <= 4.0);
        assert!(a.color.is_finite() && a.color.min_element() >= 0.0);
        // Inside the room footprint (r0..r1 x f0..f1).
        let rel = Vec2::new(a.position.x - lobby.center.x, a.position.z - lobby.center.y);
        let r = rel.dot(lobby.right);
        let f = rel.dot(lobby.fwd);
        assert!(
            r > lobby.r0 && r < lobby.r1 && f > lobby.f0 && f < lobby.f1,
            "anchor local ({r:.2}, {f:.2}) outside room"
        );
    }
    // Registry is idempotent: building the same lobby twice keeps 3 anchors.
    let mut parts = Vec::new();
    push_mall_lobby(&mut parts, &lobby);
    push_mall_lobby(&mut parts, &lobby);
    let keyed = mall_interior_light_anchors()
        .into_iter()
        .filter(|a| {
            let rel = Vec2::new(a.position.x - lobby.center.x, a.position.z - lobby.center.y);
            rel.dot(lobby.right) > lobby.r0 && rel.dot(lobby.right) < lobby.r1
        })
        .count();
    assert_eq!(keyed, 3, "duplicate lobby registration added lights");
}

#[test]
fn interior_lights_helper_is_capped_finite_and_includes_all_zones() {
    // Building the landmarks registers the four Jiefangbei lobby light sets.
    let _ = landmark_props();
    let mall_anchors = mall_interior_light_anchors();
    assert!(
        mall_anchors.len() >= 12,
        "expected 4 lobbies x 3 anchors, got {}",
        mall_anchors.len()
    );
    let lights = interior_lights();
    assert!(
        lights.len() >= 17,
        "expected mall + Apple Store + art museum lights, got {}",
        lights.len()
    );
    assert!(
        lights.len() <= INTERIOR_LIGHT_BUDGET,
        "interior lights exceed the {INTERIOR_LIGHT_BUDGET}-light budget: {}",
        lights.len()
    );
    for l in &lights {
        let p = l.pos_radius;
        let c = l.color_int;
        assert!(p.iter().all(|v| v.is_finite()), "non-finite light {p:?}");
        assert!(c.iter().all(|v| v.is_finite()), "non-finite colour {c:?}");
        assert!(p[3] > 2.0 && p[3] <= 20.0, "bad falloff radius {}", p[3]);
        assert!(c[3] > 0.5 && c[3] <= 4.0, "bad intensity {}", c[3]);
        assert!(
            p[1] > 40.0 && p[1] < 140.0,
            "light y {} not in CQ slice",
            p[1]
        );
    }
}

#[test]
fn apple_store_ceiling_light_strips_and_anchors() {
    let deck = plaza_deck();
    let floor = deck + APPLE_PLATFORM_RISE_M;
    let top = floor + APPLE_GLASS_HEIGHT_M;
    let parts = apple_store(deck);
    let glow = parts
        .iter()
        .find(|p| p.texture == Some("cq_lamp_enamel") && p.tint.max_element() > 1.4)
        .expect("Apple Store has no emissive enamel mesh");
    assert!(glow.tint.max_element() > 1.4, "interior strips must emit");
    let r = |v: &engine_render::mesh::Vertex| {
        ((v.pos[0] - APPLE_X).powi(2) + (v.pos[2] - APPLE_Z).powi(2)).sqrt()
    };
    let ceiling_strip_verts = glow
        .mesh
        .verts
        .iter()
        .filter(|v| r(v) > 3.4 && r(v) < 7.0 && v.pos[1] > top - 0.8)
        .count();
    assert!(
        ceiling_strip_verts > 200,
        "no ceiling light rings under the glass roof ({ceiling_strip_verts} verts)"
    );
    let mezz_cove_verts = glow
        .mesh
        .verts
        .iter()
        .filter(|v| r(v) > 3.4 && r(v) < 7.0 && (v.pos[1] - (floor + 6.53)).abs() < 0.2)
        .count();
    assert!(
        mezz_cove_verts > 100,
        "no under-mezzanine cove strip ({mezz_cove_verts} verts)"
    );
    let anchors = apple_store_light_anchors(deck);
    assert_eq!(anchors.len(), 3);
    for a in &anchors {
        assert!(a.position.is_finite());
        assert!(a.radius > 5.0 && a.radius <= 20.0);
        assert!(a.intensity > 0.5 && a.intensity <= 4.0);
    }
    // Main floor glow sits inside the cylinder; underground glow below deck.
    assert!((anchors[0].position.y - (floor + 4.6)).abs() < 1e-3);
    assert!(anchors[2].position.y < deck - 2.0);
}

#[test]
fn art_museum_lobby_interior_and_light_anchors() {
    let deck = plaza_deck();
    let parts = chongqing_art_museum(deck);
    let floor_part = parts
        .iter()
        .find(|p| p.texture == Some(archetypes::GROUND_TERRAZZO_INTERIOR))
        .expect("art museum lobby has no terrazzo floor");
    assert!(
        floor_part.mesh.verts.len() >= 20,
        "art museum lobby floor is empty"
    );
    let glow = parts
        .iter()
        .find(|p| p.texture == Some("cq_lamp_enamel") && p.tint.max_element() > 1.4)
        .expect("art museum has no emissive lobby light mesh");
    let (fwd, right) = art_museum_frame();
    let center = ART_MUSEUM_CENTER;
    let y0 = art_museum_base_y(deck);
    let local = |v: &engine_render::mesh::Vertex| {
        let rel = Vec2::new(v.pos[0] - center.x, v.pos[2] - center.y);
        (rel.dot(right), rel.dot(fwd), v.pos[1])
    };
    let cove_verts = glow
        .mesh
        .verts
        .iter()
        .filter(|v| {
            let (r, f, y) = local(v);
            r.abs() < 4.5 && f > 10.2 && f < 12.5 && y > y0 + 2.2 && y < y0 + 5.9
        })
        .count();
    assert!(
        cove_verts > 40,
        "art museum lobby light coves missing ({cove_verts} verts)"
    );
    for family in [
        archetypes::GROUND_TERRAZZO_INTERIOR,
        "cq_monument_granite",
        "cq_lamp_enamel",
    ] {
        p3c_assert_family_on_disk(family);
    }
    let anchors = art_museum_light_anchors(deck);
    assert_eq!(anchors.len(), 2);
    for a in &anchors {
        assert!(a.position.is_finite());
        assert!(a.position.y > y0 + 2.2 && a.position.y < y0 + 8.0);
        assert!(a.radius > 4.0 && a.intensity > 0.5);
    }
}
