use super::*;

fn mock_subway() -> SubwayLine1 {
    let mut stations = [StationRuntime {
        spec: STATIONS[0],
        surface_y: 80.0,
        platform_y: 60.0,
        fwd_xz: Vec2::X,
        right_xz: Vec2::Y,
        platform_center_xz: Vec2::ZERO,
        spine_s: 0.0,
    }; STATION_COUNT];
    for i in 0..STATION_COUNT {
        let fwd = station_forward_xz(i);
        let right = Vec2::new(-fwd.y, fwd.x);
        let pc = Vec2::from_array(STATIONS[i].entrance_xz) + fwd * PLATFORM_OFFSET_ALONG;
        stations[i] = StationRuntime {
            spec: STATIONS[i],
            surface_y: 80.0,
            platform_y: 60.0,
            fwd_xz: fwd,
            right_xz: right,
            platform_center_xz: pc,
            spine_s: 0.0,
        };
    }
    let spine = LineSpine::build(&stations);
    for i in 0..STATION_COUNT {
        stations[i].spine_s = spine.station_s[i];
    }
    let trains = [
        SubwayTrain::new(1, stations[1].spine_s - 20.0, 1),
        SubwayTrain::new(-1, stations[2].spine_s + 20.0, 2),
    ];
    SubwayLine1 {
        stations,
        spine,
        static_batches: Vec::new(),
        station_lights: Vec::new(),
        lead_car: None,
        mid_car: None,
        trains,
        riding_train: None,
        waiting_station: None,
        platform_wait_timer: 0.0,
    }
}

#[test]
fn line1_trains_stop_support_floor_board_and_force_terminal_exit() {
    let mut sub = mock_subway();
    let jfb_platform = sub.stations[1].platform_pt(0.0, 1.5, 0.1);

    // 1. Step until Eastbound train arrives & stops at 解放碑 (station 1)
    let mut arrived = false;
    for _ in 0..300 {
        sub.step(0.05, jfb_platform);
        if matches!(sub.trains[0].phase, TrainPhase::Boarding { station: 1 }) {
            arrived = true;
            break;
        }
    }
    assert!(arrived, "Eastbound train should arrive and stop at 解放碑");

    // 2. Stepping into the stopped train car provides solid floor support
    let (tpos, _, _) = sub.spine.sample(sub.trains[0].s, sub.trains[0].track_lat());
    let inside_car = tpos + Vec3::Y * TRAIN_FLOOR_ABOVE_TRACK_M;
    let out = sub.step(0.05, inside_car);
    assert!(
        out.car_floor_support_y.is_some(),
        "Stopped train car must support player feet"
    );

    // 3. Pressing E boards the stopped train
    let boarded = sub.try_toggle_ride(jfb_platform);
    assert!(boarded.is_some(), "Pressing E at stopped train must board");
    assert_eq!(sub.riding_train, Some(0));

    // 4. Ride all the way to 朝天门 (station 3 terminus) and verify forced exit
    let mut forced_exit = None;
    for _ in 0..3000 {
        let step_out = sub.step(0.05, jfb_platform);
        if let Some(exit_pos) = step_out.forced_exit_pos {
            forced_exit = Some(exit_pos);
            break;
        }
    }
    assert!(
        forced_exit.is_some(),
        "Player must be forced onto platform upon reaching 朝天门 terminus"
    );
    assert_eq!(sub.riding_train, None);
}

#[test]
fn chaotianmen_sits_under_raffles_city_with_wider_entrance_well() {
    let ctm = STATIONS[3];
    assert_eq!(ctm.zh, "朝天门");
    assert!(
        ctm.entrance_xz[0] > 1150.0 && ctm.entrance_xz[1] < -100.0,
        "Chaotianmen must sit at the Raffles City peninsula tip, got {:?}",
        ctm.entrance_xz
    );
    let fwd = station_forward_xz(3);
    let right = Vec2::new(-fwd.y, fwd.x);
    let c = Vec2::from_array(ctm.entrance_xz);
    // Inside the wider 5.6 m × 14 m Raffles City well
    let wide_pt = c + fwd * 13.0 + right * 2.4;
    assert!(
        inside_entrance_well(wide_pt.x, wide_pt.y, 0.0),
        "wider Raffles City well must include (along=13, lat=2.4)"
    );
    // Old Chaotianmen spot must no longer carve a hole
    assert!(
        !inside_entrance_well(692.0, 352.0, 0.0),
        "old Chaotianmen coordinates must be released"
    );
}

/// v0.3.1 WS-P3C: platform ceiling light anchors, backlit station name boards
/// and the mid-platform ticket-gate bank are grounded and finite.
#[test]
fn platform_lights_boards_and_gates_are_grounded_and_finite() {
    let sub = mock_subway();
    for st in &sub.stations {
        // Five ceiling light anchors alternating cool/warm, inside the station.
        let lights = platform_light_anchors(st);
        assert_eq!(lights.len(), 5, "station {} light count", st.spec.index);
        for (i, l) in lights.iter().enumerate() {
            assert!(l.position.is_finite());
            assert!(
                l.position.y > st.platform_y + 2.0 && l.position.y < st.platform_y + CEIL_HEIGHT_M,
                "light {} at y {:.2} outside platform headroom",
                i,
                l.position.y
            );
            assert!(l.radius > 5.0 && l.radius <= 24.0);
            assert!(l.intensity > 0.5 && l.intensity <= 6.0);
            assert!(l.color.iter().all(|c| c.is_finite() && *c > 0.0));
            // Horizontally within the island platform footprint.
            let rel = Vec2::new(
                l.position.x - st.platform_center_xz.x,
                l.position.z - st.platform_center_xz.y,
            );
            let along = rel.dot(st.fwd_xz);
            let lat = rel.dot(st.right_xz);
            assert!(
                along.abs() <= PLATFORM_HALF_LEN && lat.abs() <= PLATFORM_HALF_W,
                "light {i} outside platform (along {along:.1}, lat {lat:.1})"
            );
        }
        // Six station name boards, three per wall, above the red stripe.
        let boards = station_name_board_centers(st);
        assert_eq!(boards.len(), 6);
        for b in &boards {
            assert!(b.is_finite());
            assert!(
                b.y > st.platform_y + 2.0 && b.y < st.platform_y + CEIL_HEIGHT_M,
                "name board at y {:.2} outside headroom",
                b.y
            );
            let rel = Vec2::new(b.x - st.platform_center_xz.x, b.z - st.platform_center_xz.y);
            let along = rel.dot(st.fwd_xz);
            let lat = rel.dot(st.right_xz);
            assert!(
                along.abs() < PLATFORM_HALF_LEN && lat.abs() > 6.0 && lat.abs() < OUTER_WALL_LAT_M,
                "name board not on an outer wall (along {along:.1}, lat {lat:.1})"
            );
        }
        // Six ticket-gate pods in two groups leaving a clear centre aisle.
        let gates = ticket_gate_pod_centers(st);
        assert_eq!(gates.len(), 6);
        for g in &gates {
            assert!(g.is_finite());
            assert!(
                (g.y - (st.platform_y + 0.52)).abs() < 1e-3,
                "gate pod must stand on the platform deck"
            );
            let rel = Vec2::new(g.x - st.platform_center_xz.x, g.z - st.platform_center_xz.y);
            let lat = rel.dot(st.right_xz);
            assert!(
                lat.abs() >= 1.0 && lat.abs() < PLATFORM_HALF_W,
                "gate pod {lat:.2} blocks the centre aisle or leaves the platform"
            );
        }
    }
}
