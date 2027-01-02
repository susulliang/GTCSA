//! Four Jiefangbei CBD hero landmarks.

use super::*;

pub(super) fn cbd_four_landmarks(deck: f32) -> Vec<PropMesh> {
    let mut out = Vec::new();
    let monument = Vec2::new(MONUMENT_X, MONUMENT_Z);

    // ------------------------------------------------------------------
    // 1. 重庆时代广场 (Times Square) — MERGED onto lower SW face of tower
    //    412612144: corner (292.1, 623.4) -> (351.3, 662.4).
    //    Nothing extends past x=351.3 into Minquan Rd towards Chaotianmen!
    // ------------------------------------------------------------------
    let ts_width = 58.0;
    let ts_depth = 5.0;
    let ts_height = 21.5;
    let ts_facing = Vec2::new(-0.550, 0.835).normalize();
    let ts_center = Vec2::new(324.5, 644.8) + ts_facing * 1.2;
    let (ts_r, ts_f, ts_y0, ts_y1, ts_hd) = push_hero_cbd_base(
        &mut out,
        ts_center,
        ts_facing,
        ts_width,
        ts_depth,
        ts_height,
        deck,
        "cq_hero_times_square",
        "cq_plaza_granite",
        Vec3::new(0.48, 0.50, 0.52),
        // Walk-in mall entrance between the existing relief portal jambs.
        Some(HeroEntrance {
            r0: 12.0,
            r1: 16.8,
            clear_h: 4.4,
        }),
        0.0,
    );
    let mut ts_trim = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut ts_silver = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    // Roof cornice & ground-floor luxury storefront canopy
    push_local_box(
        &mut ts_trim,
        ts_center,
        ts_r,
        ts_f,
        -29.4,
        29.4,
        ts_hd,
        ts_hd + 1.0,
        ts_y1 - 0.6,
        ts_y1 + 0.2,
        3.0,
    );
    push_local_box(
        &mut ts_trim,
        ts_center,
        ts_r,
        ts_f,
        -29.3,
        29.3,
        ts_hd,
        ts_hd + 1.45,
        ts_y0 + 7.4,
        ts_y0 + 7.9,
        3.0,
    );
    // 3D projecting vertical directory pylon frame & Cartier frame
    push_local_box(
        &mut ts_trim,
        ts_center,
        ts_r,
        ts_f,
        -14.2,
        -13.6,
        ts_hd,
        ts_hd + 0.75,
        ts_y0 + 8.0,
        ts_y1 - 0.6,
        2.0,
    );
    push_local_box(
        &mut ts_trim,
        ts_center,
        ts_r,
        ts_f,
        -28.8,
        -14.4,
        ts_hd,
        ts_hd + 0.55,
        ts_y0 + 8.0,
        ts_y0 + 8.5,
        2.0,
    );
    // 4 staggered projecting 3D camellia mullion fin dividers + 4 fanned/tilted
    // rose-lattice sail panels (Photo 3!) plus 45° street-parallel flanking wings.
    for i in 0..5 {
        let rx = -7.6 + i as f32 * 9.0;
        let depth_p = if i % 2 == 0 { 0.85 } else { 0.45 };
        push_local_box(
            &mut ts_silver,
            ts_center,
            ts_r,
            ts_f,
            rx - 0.22,
            rx + 0.22,
            ts_hd,
            ts_hd + depth_p,
            ts_y0 + 8.1,
            ts_y1 - 0.6,
            2.0,
        );
    }
    let ts_spec = super::super::hero_building::ChamferedCornerSpec {
        center: ts_center + ts_f * ts_hd,
        face_dir: ts_f,
        front_w: 36.0,
        left_len: 18.0,
        right_len: 18.0,
        wing_angle_rad: std::f32::consts::FRAC_PI_4,
    };
    let (ts_front, ts_left, ts_right) = ts_spec.frames();
    // 4 overlapping angled brushed-silver perimeter frames over the rose-lattice
    // panels (open frames so the camellia pattern shines clearly through while
    // catching crisp 3D fanned-sail depth from the side!).
    for k in 0..4 {
        let u = -4.0 + k as f32 * 7.8;
        let yaw: f32 = if k % 2 == 0 { 0.14 } else { -0.10 };
        let (s, c) = yaw.sin_cos();
        let sub_fwd = (ts_front.forward * c + ts_front.right * s).normalize();
        let sub = super::super::hero_building::WingFrame::from_forward(
            ts_front.origin + ts_front.right * u + ts_front.forward * 0.72,
            sub_fwd,
        );
        super::super::hero_building::push_framed_billboard(
            &mut ts_silver,
            sub,
            -3.6,
            3.6,
            -0.14,
            0.14,
            ts_y0 + 8.4,
            ts_y1 - 0.9,
            0.22,
            2.0,
        );
    }
    // Street-parallel left (Cartier/Zourong) & right (Minquan) chamfered wings.
    super::super::hero_building::push_wing_box(
        &mut ts_trim,
        ts_left,
        -9.0,
        9.0,
        -14.0,
        0.0,
        ts_y0,
        ts_y1,
        3.0,
    );
    super::super::hero_building::push_wing_box(
        &mut ts_trim,
        ts_right,
        -9.0,
        9.0,
        -14.0,
        0.0,
        ts_y0,
        ts_y1,
        3.0,
    );
    super::super::hero_building::push_framed_billboard(
        &mut ts_silver,
        ts_left,
        -7.2,
        2.2,
        0.0,
        0.55,
        ts_y0 + 9.0,
        ts_y1 - 1.2,
        0.25,
        2.0,
    );
    // v0.2.20 (W5): projecting bronze mullion fins, a deep shadowed entrance
    // portal surround and a projecting cornice ledge on the Times Square podium
    // face (offsets sit strictly in front of the existing 0.55 m trim plane).
    let mut ts_relief = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    for r_fin in [5.2f32, 7.8, 10.2, 19.0, 21.6, 24.2] {
        push_local_box(
            &mut ts_relief,
            ts_center,
            ts_r,
            ts_f,
            r_fin - 0.09,
            r_fin + 0.09,
            ts_hd + 0.56,
            ts_hd + 1.05,
            ts_y0 + 0.2,
            ts_y0 + 7.4,
            1.2,
        );
    }
    // Portal jambs and lintel flanking a recessed glazed shop entrance at r=11.4..17.5.
    for (r0, r1) in [(11.3f32, 12.0f32), (16.8, 17.5)] {
        push_local_box(
            &mut ts_relief,
            ts_center,
            ts_r,
            ts_f,
            r0,
            r1,
            ts_hd + 0.55,
            ts_hd + 1.38,
            ts_y0,
            ts_y0 + 4.4,
            1.4,
        );
    }
    push_local_box(
        &mut ts_relief,
        ts_center,
        ts_r,
        ts_f,
        11.3,
        17.5,
        ts_hd + 0.55,
        ts_hd + 1.38,
        ts_y0 + 4.4,
        ts_y0 + 4.95,
        1.4,
    );
    // Projecting cornice ledge casting a crisp horizontal shadow band.
    push_local_box(
        &mut ts_relief,
        ts_center,
        ts_r,
        ts_f,
        4.4,
        25.0,
        ts_hd + 0.55,
        ts_hd + 1.28,
        ts_y0 + 7.42,
        ts_y0 + 7.82,
        1.6,
    );
    // v0.3.1 WS-P2C: secondary dark-bronze mullions between the silver sails,
    // podium/shaft belt courses and a warm crown lighting band, so the Times
    // Square shaft reads as podium -> glazed shaft -> lit crown.
    for r_fin in [-25.0f32, -20.0, -15.0, -10.0, -2.5, 6.0, 14.5, 23.5] {
        push_local_box(
            &mut ts_relief,
            ts_center,
            ts_r,
            ts_f,
            r_fin - 0.09,
            r_fin + 0.09,
            ts_hd + 0.56,
            ts_hd + 0.84,
            ts_y0 + 8.1,
            ts_y1 - 0.7,
            1.2,
        );
    }
    for (by0, by1) in [
        (ts_y0 + 7.92f32, ts_y0 + 8.10f32),
        (ts_y1 - 1.02, ts_y1 - 0.60),
    ] {
        push_local_box(
            &mut ts_relief,
            ts_center,
            ts_r,
            ts_f,
            -28.6,
            28.6,
            ts_hd + 0.56,
            ts_hd + 0.74,
            by0,
            by1,
            1.6,
        );
    }
    let mut ts_crown = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    push_local_box(
        &mut ts_crown,
        ts_center,
        ts_r,
        ts_f,
        -29.4,
        29.4,
        ts_hd + 1.0,
        ts_hd + 1.10,
        ts_y1 - 0.58,
        ts_y1 - 0.24,
        2.0,
    );
    out.push(PropMesh::textured(
        ts_crown,
        "cq_lamp_enamel",
        0.30,
        0.0,
        crate::city_chunks::cq_shopfronts::INTERIOR_PANEL_TINT,
        false,
    ));
    out.push(PropMesh::textured(
        ts_relief,
        "cq_metal_column",
        0.34,
        0.80,
        Vec3::new(0.62, 0.52, 0.38),
        false,
    ));
    out.push(PropMesh::textured(
        ts_trim,
        "cq_painted_metal",
        0.40,
        0.65,
        Vec3::new(0.24, 0.25, 0.27),
        false,
    ));
    out.push(PropMesh::textured(
        ts_silver,
        "cq_apple_metal",
        0.30,
        0.85,
        Vec3::new(0.76, 0.78, 0.80),
        false,
    ));
    // Times Square ground-floor lobby behind the portal: the free wedge between
    // the podium back face and the reconciled tower footprint (terrain stays at
    // or below the podium floor across the whole wedge).
    push_mall_lobby(
        &mut out,
        &MallLobby {
            center: ts_center,
            right: ts_r,
            fwd: ts_f,
            y0: ts_y0,
            r0: 2.5,
            r1: 26.5,
            f0: -18.2,
            f1: -2.5,
            door_r0: 12.0,
            door_r1: 16.8,
            door_h: 4.4,
            front_f: ts_hd,
            tunnel_f1: Some(ts_hd),
            tunnel_patch: None,
            sign_tint: Vec3::new(1.65, 1.35, 0.92),
            sign_y: 4.44,
            sign_f0: ts_hd + 1.18,
            line_front: false,
            skirt: 6.2,
            add_jambs: false,
            cover: None,
        },
    );
    // Grand entrance flight, plaza deck to portal. `sample_front_ground` lifts
    // the podium one facade-corner sample north of the rim, so the walk-in
    // opening floats a full storey over the deck it fronts; the approach is a
    // wide granite flight with stone cheek balustrades instead of that blank
    // 5.5 m plinth face. The foot stands on the deck paving, the head on the
    // plinth face at the opening.
    {
        let ts_steps = ((ts_y0 - plaza_walk_y())
            / crate::city_chunks::cq_street_contract::STAIR_RISE_M)
            .ceil()
            .max(1.0) as usize;
        let ts_f_head = ts_hd + 0.18;
        push_entrance_flight(
            &mut out,
            ts_center,
            ts_r,
            ts_f,
            9.6,
            19.2,
            ts_f_head,
            ts_f_head + ts_steps as f32 * 0.36,
            ts_y0,
            plaza_walk_y(),
            plaza_walk_y() - 0.5,
            0.6,
            2.2,
        );
    }

    // ------------------------------------------------------------------
    // 2. 金鹰财富中心 (Eagle Fortune Shopping Mall) — East quadrant
    // ------------------------------------------------------------------
    let ef_center = Vec2::new(412.0, 688.0);
    let (ef_r, ef_f, ef_y0, ef_y1, ef_hd) = push_hero_cbd_base(
        &mut out,
        ef_center,
        monument - ef_center,
        42.0,
        22.0,
        25.0,
        deck,
        "cq_hero_eagle_fortune",
        "cq_painted_metal",
        Vec3::new(0.22, 0.23, 0.26),
        None,
        2.4,
    );
    let mut ef_dark = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut ef_gold = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    // Roof crown & deep cantilevered mid-level canopy above GUCCI podium
    push_local_box(
        &mut ef_dark,
        ef_center,
        ef_r,
        ef_f,
        -21.5,
        21.5,
        ef_hd,
        ef_hd + 0.95,
        ef_y1 - 0.7,
        ef_y1 + 0.25,
        3.0,
    );
    push_local_box(
        &mut ef_dark,
        ef_center,
        ef_r,
        ef_f,
        -21.6,
        21.6,
        ef_hd,
        ef_hd + 2.35,
        ef_y0 + 13.6,
        ef_y0 + 14.3,
        3.0,
    );
    // 16 solid 3D vertical gold fluted fins along the GUCCI double-height podium
    for k in 0..16 {
        let rx = -19.5 + k as f32 * 2.6;
        push_local_box(
            &mut ef_gold,
            ef_center,
            ef_r,
            ef_f,
            rx - 0.10,
            rx + 0.10,
            ef_hd + 0.14,
            ef_hd + 0.48,
            ef_y0 + 0.1,
            ef_y0 + 13.6,
            1.5,
        );
    }
    // Extension wing attached to the LEFT side of GUCCI when viewed from the
    // monument (`ef_right` in WingFrame coords!), rotated a full 45° so GUCCI
    // faces the monument and the ICBC extension faces toward Times Square.
    let ef_spec = super::super::hero_building::ChamferedCornerSpec {
        center: ef_center + ef_f * ef_hd,
        face_dir: ef_f,
        front_w: 42.0,
        left_len: 12.0,
        right_len: 22.0,
        wing_angle_rad: std::f32::consts::FRAC_PI_4,
    };
    let (_ef_front, _ef_left, ef_wing) = ef_spec.frames();
    let mut ef_stone = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut ef_cream_trim = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut ef_icbc_glass = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut ef_icbc_sign = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    // Hollow shell framing the carved 3-storey atrium (`u = -6.0..6.0`, `y = 0..11.8`, `v = -3.6..0.0`)
    // so the ICBC entrance is genuinely recessed and NEVER blocked by a solid wall!
    super::super::hero_building::push_wing_box(
        &mut ef_stone,
        ef_wing,
        -11.0,
        -6.0,
        -14.0,
        0.0,
        ef_y0,
        ef_y0 + 19.5,
        3.0,
    );
    super::super::hero_building::push_wing_box(
        &mut ef_stone,
        ef_wing,
        6.0,
        11.0,
        -14.0,
        0.0,
        ef_y0,
        ef_y0 + 19.5,
        3.0,
    );
    super::super::hero_building::push_wing_box(
        &mut ef_stone,
        ef_wing,
        -6.0,
        6.0,
        -14.0,
        0.0,
        ef_y0 + 11.8,
        ef_y0 + 19.5,
        3.0,
    );
    super::super::hero_building::push_wing_box(
        &mut ef_stone,
        ef_wing,
        -6.0,
        6.0,
        -14.0,
        -3.6,
        ef_y0,
        ef_y0 + 11.8,
        3.0,
    );
    // Cream-limestone surround frame + 2 horizontal upper belt courses (telephoto!).
    super::super::hero_building::push_recessed_portal(
        &mut ef_cream_trim,
        &mut ef_icbc_glass,
        ef_wing,
        -5.8,
        5.8,
        0.05,
        3.4,
        ef_y0 + 0.05,
        ef_y0 + 11.6,
        0.48,
        2.0,
    );
    super::super::hero_building::push_wing_box(
        &mut ef_cream_trim,
        ef_wing,
        -11.05,
        11.05,
        0.0,
        0.25,
        ef_y0 + 12.6,
        ef_y0 + 13.15,
        2.0,
    );
    super::super::hero_building::push_wing_box(
        &mut ef_cream_trim,
        ef_wing,
        -11.05,
        11.05,
        0.0,
        0.25,
        ef_y0 + 17.8,
        ef_y0 + 18.35,
        2.0,
    );
    // Single tall cream-limestone pillar standing inside the viewer-LEFT side
    // of the atrium (high `u`), leaving the center/right glass bay open for ICBC.
    super::super::hero_building::push_wing_box(
        &mut ef_cream_trim,
        ef_wing,
        3.2,
        4.4,
        -2.6,
        -1.2,
        ef_y0 + 0.05,
        ef_y0 + 11.6,
        2.0,
    );
    // 5 tall dark slit windows across the upper taupe stone frieze.
    super::super::hero_building::push_louver_fins(
        &mut ef_dark,
        ef_wing,
        -8.2,
        8.2,
        5,
        -0.02,
        0.14,
        ef_y0 + 13.8,
        ef_y0 + 17.2,
        0.18,
        1.5,
    );
    // Flanking dark-framed LED square billboard beside the right jamb.
    super::super::hero_building::push_framed_billboard(
        &mut ef_dark,
        ef_wing,
        -10.2,
        -6.8,
        0.0,
        0.42,
        ef_y0 + 2.8,
        ef_y0 + 7.2,
        0.20,
        2.0,
    );
    // Bold glowing white `ICBC` letters + red circular `工` emblem positioned
    // cleanly to the RIGHT of the interior pillar (viewer-left `+u` -> right `-u`).
    let icbc_n = ef_wing.dir(0.0, 1.0);
    let icbc_y = ef_y0 + 8.9;
    let icbc_v = -1.65f32;
    let emblem_u = -1.45f32;
    let icbc_mid = ef_wing.point(emblem_u, icbc_v, icbc_y);
    for k in 0..16 {
        let a0 = std::f32::consts::TAU * k as f32 / 16.0;
        let a1 = std::f32::consts::TAU * (k + 1) as f32 / 16.0;
        let r_e = 0.68f32;
        let p0 = icbc_mid + ef_wing.dir(a0.cos(), 0.0) * r_e + Vec3::Y * (a0.sin() * r_e);
        let p1 = icbc_mid + ef_wing.dir(a1.cos(), 0.0) * r_e + Vec3::Y * (a1.sin() * r_e);
        prop_bar(&mut ef_icbc_sign, p0, p1, 0.095, icbc_n);
    }
    // Red `工` glyph inside the circular emblem.
    prop_bar(
        &mut ef_icbc_sign,
        ef_wing.point(emblem_u - 0.34, icbc_v, icbc_y + 0.30),
        ef_wing.point(emblem_u + 0.34, icbc_v, icbc_y + 0.30),
        0.075,
        icbc_n,
    );
    prop_bar(
        &mut ef_icbc_sign,
        ef_wing.point(emblem_u - 0.34, icbc_v, icbc_y - 0.30),
        ef_wing.point(emblem_u + 0.34, icbc_v, icbc_y - 0.30),
        0.075,
        icbc_n,
    );
    prop_bar(
        &mut ef_icbc_sign,
        ef_wing.point(emblem_u, icbc_v, icbc_y - 0.30),
        ef_wing.point(emblem_u, icbc_v, icbc_y + 0.30),
        0.075,
        icbc_n,
    );
    // Crisp glowing white `ICBC` wordmark tubes strictly right of the pillar.
    let mut ef_icbc_white = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let ls = |m: &mut CpuMesh, u0: f32, y0: f32, u1: f32, y1: f32| {
        prop_bar(
            m,
            ef_wing.point(u0, icbc_v + 0.06, y0),
            ef_wing.point(u1, icbc_v + 0.06, y1),
            0.075,
            icbc_n,
        );
    };
    // `I`
    ls(&mut ef_icbc_white, 2.25, icbc_y - 0.52, 2.25, icbc_y + 0.52);
    // `C`
    ls(&mut ef_icbc_white, 1.75, icbc_y + 0.50, 1.15, icbc_y + 0.50);
    ls(&mut ef_icbc_white, 1.75, icbc_y - 0.50, 1.15, icbc_y - 0.50);
    ls(&mut ef_icbc_white, 1.75, icbc_y - 0.50, 1.75, icbc_y + 0.50);
    // `B`
    ls(&mut ef_icbc_white, 0.85, icbc_y - 0.50, 0.85, icbc_y + 0.50);
    ls(&mut ef_icbc_white, 0.85, icbc_y + 0.50, 0.30, icbc_y + 0.50);
    ls(&mut ef_icbc_white, 0.85, icbc_y, 0.30, icbc_y);
    ls(&mut ef_icbc_white, 0.85, icbc_y - 0.50, 0.30, icbc_y - 0.50);
    ls(&mut ef_icbc_white, 0.30, icbc_y - 0.50, 0.30, icbc_y + 0.50);
    // `C`
    ls(
        &mut ef_icbc_white,
        0.00,
        icbc_y + 0.50,
        -0.52,
        icbc_y + 0.50,
    );
    ls(
        &mut ef_icbc_white,
        0.00,
        icbc_y - 0.50,
        -0.52,
        icbc_y - 0.50,
    );
    ls(&mut ef_icbc_white, 0.00, icbc_y - 0.50, 0.00, icbc_y + 0.50);
    // Right side `中国工商银行` glowing red accent bar.
    super::super::hero_building::push_wing_box(
        &mut ef_icbc_sign,
        ef_wing,
        -5.2,
        -2.5,
        icbc_v - 0.05,
        icbc_v + 0.08,
        icbc_y - 0.22,
        icbc_y + 0.22,
        1.5,
    );
    // v0.3.1 WS-P2C: GUCCI flagship storefront on the Eagle Fortune podium.
    // The flat painted base is carved into a real shopfront: stone portal
    // pilasters + lintel, recessed glass display windows with dark bronze
    // mullions and door leaves, calibrated warm interior glow panels behind
    // the glass, display plinths, a projecting bronze awning with a gold edge
    // and a 3D sign box carrying extruded gold GUCCI letters.
    let mut ef_store_glass = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut ef_store_glow = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut ef_store_display = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    {
        let f0 = ef_hd;
        let y0 = ef_y0;
        // --- Stone portal surround (cream limestone trim) ---
        for side in [-1.0f32, 1.0] {
            let (r0, r1) = if side < 0.0 {
                (-9.05, -8.05)
            } else {
                (8.05, 9.05)
            };
            push_local_box(
                &mut ef_cream_trim,
                ef_center,
                ef_r,
                ef_f,
                r0,
                r1,
                f0,
                f0 + 1.05,
                y0,
                y0 + 5.05,
                2.0,
            );
            // Chamfered plinth shoe under each pilaster.
            let (sh0, sh1) = (r0 - side * 0.10, r1 + side * 0.10);
            push_local_box(
                &mut ef_cream_trim,
                ef_center,
                ef_r,
                ef_f,
                sh0.min(sh1),
                sh0.max(sh1),
                f0,
                f0 + 1.18,
                y0,
                y0 + 0.55,
                2.0,
            );
        }
        // Lintel + cornice cap over the whole storefront bay.
        push_local_box(
            &mut ef_cream_trim,
            ef_center,
            ef_r,
            ef_f,
            -9.15,
            9.15,
            f0,
            f0 + 1.20,
            y0 + 4.45,
            y0 + 5.10,
            2.0,
        );
        push_local_box(
            &mut ef_cream_trim,
            ef_center,
            ef_r,
            ef_f,
            -9.30,
            9.30,
            f0,
            f0 + 1.32,
            y0 + 5.10,
            y0 + 5.26,
            2.0,
        );
        // Gold inlay line on the lintel face.
        push_local_box(
            &mut ef_gold,
            ef_center,
            ef_r,
            ef_f,
            -8.7,
            8.7,
            f0 + 1.20,
            f0 + 1.25,
            y0 + 4.68,
            y0 + 4.78,
            1.0,
        );
        // Stone stall risers under the two display windows + gold sill strips.
        for (r0, r1) in [(-8.05f32, -1.67f32), (1.67, 8.05)] {
            push_local_box(
                &mut ef_cream_trim,
                ef_center,
                ef_r,
                ef_f,
                r0,
                r1,
                f0,
                f0 + 0.36,
                y0,
                y0 + 0.78,
                2.0,
            );
            push_local_box(
                &mut ef_gold,
                ef_center,
                ef_r,
                ef_f,
                r0 + 0.05,
                r1 - 0.05,
                f0 + 0.34,
                f0 + 0.42,
                y0 + 0.78,
                y0 + 0.83,
                1.0,
            );
        }
        // --- Recessed glazing plane (0.24..0.31 m in front of the wall) ---
        let glass_f0 = f0 + 0.24;
        let glass_f1 = f0 + 0.31;
        for (r0, r1, gy0, gy1) in [
            (-8.05f32, -1.67f32, y0 + 0.83f32, y0 + 4.28f32),
            (1.67, 8.05, y0 + 0.83, y0 + 4.28),
            (-1.55, 1.55, y0 + 3.70, y0 + 4.28),
            (-1.48, -0.06, y0 + 0.08, y0 + 3.62),
            (0.06, 1.48, y0 + 0.08, y0 + 3.62),
        ] {
            push_local_box(
                &mut ef_store_glass,
                ef_center,
                ef_r,
                ef_f,
                r0,
                r1,
                glass_f0,
                glass_f1,
                gy0,
                gy1,
                1.2,
            );
        }
        // --- Dark bronze mullions, transoms and door frames ---
        for r_m in [-8.05f32, -5.85, -3.65, -1.67, 1.45, 3.53, 5.73, 7.95] {
            push_local_box(
                &mut ef_dark,
                ef_center,
                ef_r,
                ef_f,
                r_m,
                r_m + 0.12,
                f0 + 0.12,
                f0 + 0.40,
                y0,
                y0 + 4.45,
                1.2,
            );
        }
        // Head transom + display-window transoms.
        for (r0, r1, ty0, ty1) in [
            (-8.05f32, 8.05f32, y0 + 4.28f32, y0 + 4.45f32),
            (-8.05, -1.67, y0 + 3.50, y0 + 3.60),
            (1.67, 8.05, y0 + 3.50, y0 + 3.60),
            (-1.55, 1.55, y0 + 3.55, y0 + 3.70),
        ] {
            push_local_box(
                &mut ef_dark,
                ef_center,
                ef_r,
                ef_f,
                r0,
                r1,
                f0 + 0.12,
                f0 + 0.40,
                ty0,
                ty1,
                1.2,
            );
        }
        // Door stiles / rails + paired gold pull handles.
        push_local_box(
            &mut ef_dark,
            ef_center,
            ef_r,
            ef_f,
            -0.06,
            0.06,
            f0 + 0.18,
            f0 + 0.38,
            y0,
            y0 + 3.62,
            1.2,
        );
        for (r0, r1) in [(-1.48f32, -0.06f32), (0.06, 1.48)] {
            push_local_box(
                &mut ef_dark,
                ef_center,
                ef_r,
                ef_f,
                r0,
                r1,
                f0 + 0.18,
                f0 + 0.38,
                y0,
                y0 + 0.14,
                1.2,
            );
        }
        for side in [-1.0f32, 1.0] {
            push_local_box(
                &mut ef_gold,
                ef_center,
                ef_r,
                ef_f,
                side * 0.17 - 0.025,
                side * 0.17 + 0.025,
                f0 + 0.40,
                f0 + 0.46,
                y0 + 1.05,
                y0 + 2.25,
                0.5,
            );
        }
        // --- Interior glow behind the glass (calibrated shopfront tints) ---
        let glow_f0 = f0 + 0.05;
        let glow_f1 = f0 + 0.11;
        for (r0, r1, gy0, gy1) in [
            (-7.9f32, -1.72f32, y0 + 0.90f32, y0 + 4.15f32),
            (1.72, 7.9, y0 + 0.90, y0 + 4.15),
            (-1.42, 1.42, y0 + 3.72, y0 + 4.20),
            (-1.40, 1.40, y0 + 0.25, y0 + 3.50),
        ] {
            push_local_box(
                &mut ef_store_glow,
                ef_center,
                ef_r,
                ef_f,
                r0,
                r1,
                glow_f0,
                glow_f1,
                gy0,
                gy1,
                2.0,
            );
        }
        // Brighter backlit display niches centred in each window sub-bay.
        for (r0, r1) in [
            (-7.35f32, -6.05f32),
            (-5.15, -3.85),
            (-2.95, -1.85),
            (1.85, 2.95),
            (3.85, 5.15),
            (6.05, 7.35),
        ] {
            push_local_box(
                &mut ef_store_display,
                ef_center,
                ef_r,
                ef_f,
                r0,
                r1,
                f0 + 0.11,
                f0 + 0.15,
                y0 + 1.15,
                y0 + 3.25,
                1.0,
            );
        }
        push_local_box(
            &mut ef_store_display,
            ef_center,
            ef_r,
            ef_f,
            -1.20,
            1.20,
            f0 + 0.11,
            f0 + 0.15,
            y0 + 2.95,
            y0 + 3.35,
            1.0,
        );
        // Dark display plinths + small gilded product blocks in front of the
        // niches so the shop reads as stocked depth, not a lit wall.
        for (r0, r1) in [
            (-7.10f32, -6.60f32),
            (-6.50, -6.00),
            (-4.90, -4.40),
            (-4.30, -3.80),
            (-2.75, -2.45),
            (-2.35, -2.05),
            (2.05, 2.35),
            (2.45, 2.75),
            (3.80, 4.30),
            (4.40, 4.90),
            (6.00, 6.50),
            (6.60, 7.10),
        ] {
            push_local_box(
                &mut ef_dark,
                ef_center,
                ef_r,
                ef_f,
                r0,
                r1,
                f0 + 0.15,
                f0 + 0.22,
                y0 + 0.83,
                y0 + 1.42,
                1.0,
            );
            push_local_box(
                &mut ef_gold,
                ef_center,
                ef_r,
                ef_f,
                r0 + 0.08,
                r1 - 0.08,
                f0 + 0.16,
                f0 + 0.21,
                y0 + 1.42,
                y0 + 1.72,
                0.5,
            );
        }
        // --- Projecting bronze awning with gold front edge ---
        push_local_box(
            &mut ef_dark,
            ef_center,
            ef_r,
            ef_f,
            -9.0,
            9.0,
            f0 + 1.02,
            f0 + 2.55,
            y0 + 4.44,
            y0 + 4.60,
            2.0,
        );
        push_local_box(
            &mut ef_gold,
            ef_center,
            ef_r,
            ef_f,
            -9.0,
            9.0,
            f0 + 2.49,
            f0 + 2.62,
            y0 + 4.38,
            y0 + 4.62,
            1.0,
        );
        // --- 3D sign box + extruded gold GUCCI lettering ---
        push_local_box(
            &mut ef_dark,
            ef_center,
            ef_r,
            ef_f,
            -2.35,
            2.35,
            f0 + 1.20,
            f0 + 1.52,
            y0 + 5.30,
            y0 + 6.55,
            1.2,
        );
        // Gold frame rails around the sign box face.
        for (r0, r1, sy0, sy1) in [
            (-2.42f32, 2.42f32, y0 + 6.55f32, y0 + 6.66f32),
            (-2.42, 2.42, y0 + 5.19, y0 + 5.30),
            (-2.47, -2.35, y0 + 5.19, y0 + 6.66),
            (2.35, 2.47, y0 + 5.19, y0 + 6.66),
        ] {
            push_local_box(
                &mut ef_gold,
                ef_center,
                ef_r,
                ef_f,
                r0,
                r1,
                f0 + 1.20,
                f0 + 1.58,
                sy0,
                sy1,
                1.0,
            );
        }
        // Viewer-left is +r on this facade, so the letters run G,U,C,C,I from
        // high r down to low r.
        let (sy0, sy1, lw, st, gap) = (y0 + 5.56, y0 + 6.30, 0.56f32, 0.09f32, 0.20f32);
        let mut letter = |r0: f32, r1: f32, ly0: f32, ly1: f32| {
            push_local_box(
                &mut ef_gold,
                ef_center,
                ef_r,
                ef_f,
                r0.min(r1),
                r0.max(r1),
                f0 + 1.52,
                f0 + 1.62,
                ly0,
                ly1,
                0.5,
            );
        };
        let step = lw + gap;
        // G
        {
            let x_hi = 1.80f32;
            let x_lo = x_hi - lw;
            letter(x_lo, x_hi, sy1 - st, sy1);
            letter(x_lo, x_lo + st, sy0, sy1);
            letter(x_lo, x_hi, sy0, sy0 + st);
            letter(x_hi - st, x_hi, sy0, sy0 + 0.38 + st);
            letter(x_lo + 0.38, x_hi, sy0 + 0.38, sy0 + 0.38 + st);
        }
        // U
        {
            let x_hi = 1.80 - step;
            let x_lo = x_hi - lw;
            letter(x_lo, x_lo + st, sy0, sy1);
            letter(x_hi - st, x_hi, sy0, sy1);
            letter(x_lo, x_hi, sy0, sy0 + st);
        }
        // C
        for idx in [2usize, 3] {
            let x_hi = 1.80 - idx as f32 * step;
            let x_lo = x_hi - lw;
            letter(x_lo, x_hi, sy1 - st, sy1);
            letter(x_lo, x_lo + st, sy0, sy1);
            letter(x_lo, x_hi, sy0, sy0 + st);
        }
        // I (serifed vertical)
        {
            let x_hi = 1.80 - 4.0 * step;
            let x_lo = x_hi - lw;
            let xc = (x_lo + x_hi) * 0.5;
            letter(xc - st * 0.5, xc + st * 0.5, sy0, sy1);
            letter(xc - 0.18, xc + 0.18, sy1 - st, sy1);
            letter(xc - 0.18, xc + 0.18, sy0, sy0 + st);
        }
        drop(letter);
    }
    out.push(PropMesh::textured(
        ef_icbc_white,
        "cq_lamp_enamel",
        0.22,
        0.0,
        Vec3::splat(2.15),
        false,
    ));
    out.push(PropMesh::textured(
        ef_cream_trim,
        "cq_monument_granite",
        0.54,
        0.0,
        Vec3::new(0.76, 0.73, 0.67),
        false,
    ));
    out.push(PropMesh::textured(
        ef_stone,
        "cq_monument_granite",
        0.62,
        0.0,
        Vec3::new(0.56, 0.50, 0.44),
        false,
    ));
    out.push(PropMesh::textured(
        ef_icbc_glass,
        "cq_apple_glass",
        0.08,
        0.15,
        Vec3::new(0.28, 0.34, 0.40),
        true,
    ));
    out.push(PropMesh::textured(
        ef_icbc_sign,
        "cq_lamp_enamel",
        0.25,
        0.0,
        Vec3::new(1.85, 0.22, 0.18),
        false,
    ));
    // Gold front trim strip along canopy edge
    push_local_box(
        &mut ef_gold,
        ef_center,
        ef_r,
        ef_f,
        -21.6,
        21.6,
        ef_hd + 2.25,
        ef_hd + 2.42,
        ef_y0 + 13.6,
        ef_y0 + 13.78,
        2.0,
    );
    out.push(PropMesh::textured(
        ef_dark,
        "cq_painted_metal",
        0.38,
        0.70,
        Vec3::new(0.20, 0.21, 0.24),
        false,
    ));
    out.push(PropMesh::textured(
        ef_gold,
        "cq_apple_metal",
        0.28,
        0.90,
        Vec3::new(0.84, 0.70, 0.36),
        false,
    ));
    // v0.3.1 WS-P2C: GUCCI shopfront glazing, calibrated interior glow and
    // backlit display niches (reuses the WS-P0B `cq_shopfronts` emissive
    // calibration instead of inventing brighter values).
    out.push(PropMesh::textured(
        ef_store_glass,
        "cq_apple_glass",
        0.08,
        0.15,
        Vec3::new(0.30, 0.34, 0.38),
        true,
    ));
    out.push(PropMesh::textured(
        ef_store_glow,
        "cq_lamp_enamel",
        0.32,
        0.0,
        crate::city_chunks::cq_shopfronts::GLAZING_LIT_TINT,
        false,
    ));
    out.push(PropMesh::textured(
        ef_store_display,
        "cq_lamp_enamel",
        0.30,
        0.0,
        crate::city_chunks::cq_shopfronts::INTERIOR_PANEL_TINT,
        false,
    ));

    // v0.3.1 WS-P0F: GUCCI forecourt paving. A honed `granite_slabs` apron
    // laid on the street grade in front of the podium, with a `curb_granite`
    // threshold strip along the storefront base and a kerb course at the
    // apron's street edge. World-space ground projection supplies the tile
    // scale (2.4 m / 2.0 m manifest tiles), so no giant UV repeat remains.
    {
        let mut ef_forecourt = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        let mut ef_threshold = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        let mut ef_kerb = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        let apron_depth = 4.6f32;
        push_local_box(
            &mut ef_forecourt,
            ef_center,
            ef_r,
            ef_f,
            -16.0,
            16.0,
            ef_hd,
            ef_hd + apron_depth,
            ef_y0 - 0.22,
            ef_y0 + 0.012,
            2.4,
        );
        push_local_box(
            &mut ef_threshold,
            ef_center,
            ef_r,
            ef_f,
            -16.0,
            16.0,
            ef_hd,
            ef_hd + 0.35,
            ef_y0 + 0.012,
            ef_y0 + 0.034,
            2.0,
        );
        push_local_box(
            &mut ef_kerb,
            ef_center,
            ef_r,
            ef_f,
            -16.0,
            16.0,
            ef_hd + apron_depth - 0.20,
            ef_hd + apron_depth,
            ef_y0 - 0.24,
            ef_y0 + 0.06,
            2.0,
        );
        for (part, tile) in [
            (&mut ef_forecourt, 2.4f32),
            (&mut ef_threshold, 2.0),
            (&mut ef_kerb, 2.0),
        ] {
            repair_winding(part);
            reproject_uvs(part, tile);
        }
        out.push(PropMesh::textured(
            ef_forecourt,
            archetypes::GROUND_GRANITE_SLABS,
            0.64,
            0.0,
            Vec3::new(0.56, 0.54, 0.51),
            false,
        ));
        out.push(PropMesh::textured(
            ef_threshold,
            archetypes::GROUND_CURB_GRANITE,
            0.62,
            0.0,
            Vec3::new(0.50, 0.49, 0.47),
            false,
        ));
        out.push(PropMesh::textured(
            ef_kerb,
            archetypes::GROUND_CURB_GRANITE,
            0.66,
            0.0,
            Vec3::new(0.46, 0.45, 0.43),
            false,
        ));
    }

    // ------------------------------------------------------------------
    // 3. SE Corner Mall (Colorful Glass + Corner LED + ROLEX + ABC Bank)
    // ------------------------------------------------------------------
    let rm_center = Vec2::new(368.0, 758.0);
    let (rm_r, rm_f, rm_y0, rm_y1, rm_hd) = push_hero_cbd_base(
        &mut out,
        rm_center,
        monument - rm_center,
        46.0,
        22.0,
        22.0,
        deck,
        "cq_hero_rolex_mall",
        "cq_painted_metal",
        Vec3::new(0.20, 0.21, 0.23),
        // Clean mall lobby entrance in the blank stone pier between CRD
        // (-22..-14) and the projecting blue Pepsi LED cabinet (-9.8..2.4),
        // keeping CRD, ROLEX and ABC Bank signage 100% intact!
        Some(HeroEntrance {
            r0: -13.6,
            r1: -10.0,
            clear_h: 3.8,
        }),
        2.4,
    );
    let mut rm_trim = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut rm_cream = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    // Cantilevered grey roof cornice + 12 solid 3D soffit brackets
    push_local_box(
        &mut rm_trim,
        rm_center,
        rm_r,
        rm_f,
        -23.6,
        23.6,
        rm_hd,
        rm_hd + 1.9,
        rm_y1 - 0.8,
        rm_y1 + 0.15,
        3.0,
    );
    for k in 0..12 {
        let rx = -21.0 + k as f32 * 3.82;
        push_local_box(
            &mut rm_trim,
            rm_center,
            rm_r,
            rm_f,
            rx - 0.18,
            rx + 0.18,
            rm_hd,
            rm_hd + 1.55,
            rm_y1 - 2.1,
            rm_y1 - 0.8,
            1.5,
        );
    }
    // 3D side framing rails around the projecting corner LED cabinet
    push_local_box(
        &mut rm_trim,
        rm_center,
        rm_r,
        rm_f,
        -9.8,
        -9.2,
        rm_hd,
        rm_hd + 1.15,
        rm_y0 + 0.1,
        rm_y1 - 0.8,
        2.0,
    );
    push_local_box(
        &mut rm_trim,
        rm_center,
        rm_r,
        rm_f,
        1.8,
        2.4,
        rm_hd,
        rm_hd + 1.15,
        rm_y0 + 0.1,
        rm_y1 - 0.8,
        2.0,
    );
    // 3D cream-limestone Rolex portal canopy, piers, threshold sill, door
    // frame, and warm-lit recessed display band so doors vs displays vs ads
    // read clearly without text.
    let mut rm_glow = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    // Unlit cabinet top & bottom headers framing the projecting blue billboard.
    push_local_box(
        &mut rm_trim,
        rm_center,
        rm_r,
        rm_f,
        -9.8,
        2.4,
        rm_hd,
        rm_hd + 1.25,
        rm_y1 - 1.15,
        rm_y1 - 0.75,
        2.0,
    );
    push_local_box(
        &mut rm_trim,
        rm_center,
        rm_r,
        rm_f,
        -9.8,
        2.4,
        rm_hd,
        rm_hd + 1.25,
        rm_y0 + 0.05,
        rm_y0 + 0.45,
        2.0,
    );
    push_local_box(
        &mut rm_cream,
        rm_center,
        rm_r,
        rm_f,
        2.8,
        13.0,
        rm_hd,
        rm_hd + 0.85,
        rm_y0 + 7.3,
        rm_y0 + 7.8,
        2.0,
    );
    push_local_box(
        &mut rm_cream,
        rm_center,
        rm_r,
        rm_f,
        2.7,
        3.2,
        rm_hd,
        rm_hd + 0.55,
        rm_y0,
        rm_y0 + 7.8,
        2.0,
    );
    push_local_box(
        &mut rm_cream,
        rm_center,
        rm_r,
        rm_f,
        12.6,
        13.1,
        rm_hd,
        rm_hd + 0.55,
        rm_y0,
        rm_y0 + 7.8,
        2.0,
    );
    // Note: removed the dark mullion frame that previously overlapped the
    // `ROLEX` lettering; the real mall lobby entrance now lives cleanly on
    // the left wing (`r = -13.6..-10.0`).
    push_local_box(
        &mut rm_cream,
        rm_center,
        rm_r,
        rm_f,
        3.1,
        12.7,
        rm_hd,
        rm_hd + 0.95,
        rm_y0,
        rm_y0 + 0.16,
        2.0,
    );
    push_local_box(
        &mut rm_glow,
        rm_center,
        rm_r,
        rm_f,
        3.3,
        6.1,
        rm_hd + 0.02,
        rm_hd + 0.14,
        rm_y0 + 5.95,
        rm_y0 + 6.12,
        1.5,
    );
    push_local_box(
        &mut rm_glow,
        rm_center,
        rm_r,
        rm_f,
        9.7,
        12.5,
        rm_hd + 0.02,
        rm_hd + 0.14,
        rm_y0 + 5.95,
        rm_y0 + 6.12,
        1.5,
    );
    // ABC Bank bay recessed threshold frame & lit interior lintel (`x = 13.8..21.2`).
    push_local_box(
        &mut rm_trim,
        rm_center,
        rm_r,
        rm_f,
        13.8,
        21.2,
        rm_hd,
        rm_hd + 0.62,
        rm_y0 + 6.75,
        rm_y0 + 7.05,
        2.0,
    );
    push_local_box(
        &mut rm_trim,
        rm_center,
        rm_r,
        rm_f,
        13.8,
        14.15,
        rm_hd,
        rm_hd + 0.50,
        rm_y0,
        rm_y0 + 6.9,
        2.0,
    );
    push_local_box(
        &mut rm_trim,
        rm_center,
        rm_r,
        rm_f,
        20.85,
        21.2,
        rm_hd,
        rm_hd + 0.50,
        rm_y0,
        rm_y0 + 6.9,
        2.0,
    );
    push_local_box(
        &mut rm_glow,
        rm_center,
        rm_r,
        rm_f,
        14.3,
        20.7,
        rm_hd + 0.04,
        rm_hd + 0.18,
        rm_y0 + 5.80,
        rm_y0 + 5.98,
        1.5,
    );
    push_local_box(
        &mut rm_cream,
        rm_center,
        rm_r,
        rm_f,
        13.9,
        21.1,
        rm_hd,
        rm_hd + 0.72,
        rm_y0,
        rm_y0 + 0.14,
        2.0,
    );
    out.push(PropMesh::textured(
        rm_trim,
        "cq_painted_metal",
        0.42,
        0.60,
        Vec3::new(0.28, 0.29, 0.31),
        false,
    ));
    out.push(PropMesh::textured(
        rm_cream,
        "cq_monument_granite",
        0.58,
        0.0,
        Vec3::new(0.82, 0.79, 0.72),
        false,
    ));
    out.push(PropMesh::textured(
        rm_glow,
        "cq_lamp_enamel",
        0.24,
        0.0,
        Vec3::new(1.85, 1.62, 1.24),
        false,
    ));
    // Rolex/Gucci mall ground-floor lobby inside the podium shell.
    push_mall_lobby(
        &mut out,
        &MallLobby {
            center: rm_center,
            right: rm_r,
            fwd: rm_f,
            y0: rm_y0,
            r0: -21.0,
            r1: 21.0,
            f0: -7.3,
            f1: 10.7,
            door_r0: -13.6,
            door_r1: -10.0,
            door_h: 3.8,
            front_f: rm_hd,
            tunnel_f1: None,
            tunnel_patch: None,
            sign_tint: Vec3::new(1.85, 1.45, 0.55),
            sign_y: 3.92,
            sign_f0: rm_hd + 0.16,
            line_front: true,
            skirt: 3.0,
            add_jambs: true,
            // Raised display stage burying the gentle terrain rise at the
            // back-east corner of the podium footprint.
            cover: Some([12.0, 21.3, -7.4, -3.6, 0.8]),
        },
    );

    // ------------------------------------------------------------------
    // 4. 重百大楼 (Chongqing Department Store) — West / SW quadrant
    // ------------------------------------------------------------------
    let cb_center = Vec2::new(298.0, 712.0);
    let (cb_r, cb_f, cb_y0, cb_y1, cb_hd) = push_hero_cbd_base(
        &mut out,
        cb_center,
        monument - cb_center,
        44.0,
        22.0,
        26.0,
        deck,
        "cq_hero_chongbai",
        "cq_monument_granite",
        Vec3::new(0.60, 0.53, 0.42),
        // Walk-in mall entrance under the curved-J canopy (east bay).
        Some(HeroEntrance {
            r0: -7.6,
            r1: -3.0,
            clear_h: 3.4,
        }),
        0.0,
    );
    let mut cb_stone = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut cb_dark = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    // 3-tier ziggurat stepped rooftop crown + 45° chamfered Minquan/Zourong wings (Photo 1!)
    let cb_spec = super::super::hero_building::ChamferedCornerSpec {
        center: cb_center + cb_f * cb_hd,
        face_dir: cb_f,
        front_w: 36.0,
        left_len: 18.0,
        right_len: 18.0,
        wing_angle_rad: std::f32::consts::FRAC_PI_4,
    };
    let (cb_front, cb_left, cb_right) = cb_spec.frames();
    super::super::hero_building::push_stepped_crown(
        &mut cb_stone,
        cb_front,
        18.0,
        -cb_hd + 2.0,
        0.0,
        cb_y1,
        3,
        2.1,
        2.2,
        3.5,
    );
    // Street-parallel Minquan & Zourong flanking wings with fluted tan pilasters.
    super::super::hero_building::push_wing_box(
        &mut cb_stone,
        cb_left,
        -9.0,
        9.0,
        -14.0,
        0.0,
        cb_y0,
        cb_y1 + 0.4,
        3.0,
    );
    super::super::hero_building::push_wing_box(
        &mut cb_stone,
        cb_right,
        -9.0,
        9.0,
        -14.0,
        0.0,
        cb_y0,
        cb_y1 + 0.4,
        3.0,
    );
    super::super::hero_building::push_louver_fins(
        &mut cb_dark,
        cb_left,
        -7.5,
        7.5,
        5,
        -0.05,
        0.35,
        cb_y0 + 0.4,
        cb_y1 - 0.5,
        0.18,
        2.0,
    );
    super::super::hero_building::push_louver_fins(
        &mut cb_dark,
        cb_right,
        -7.5,
        7.5,
        5,
        -0.05,
        0.35,
        cb_y0 + 0.4,
        cb_y1 - 0.5,
        0.18,
        2.0,
    );

    // ------------------------------------------------------------------
    // Reversed-J curved green-tinted glass signage canopy (Photo 2!)
    // + Green-tinted glass escalator wing facing Times Square
    // + Extended right 浦发银行 SPD BANK carved portal w/ 2 beige pillars!
    // ------------------------------------------------------------------
    let mut cb_green_glass = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut cb_teal_sign = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut cb_spd_navy = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut cb_spd_beige = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut cb_orange_sign = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    // 1. Reversed-J curved glass canopy + 6 dark-steel curved ribs centered
    //    above the main entrance on cb_front, holding 4 glowing blue-green/teal
    //    3D CJK signage plates (`重 百 大 楼`).
    let j_u0 = -1.5f32;
    let j_u1 = 8.5f32;
    let j_y_bot = cb_y0 + 6.2;
    let j_y_top = cb_y0 + 11.6;
    for rib in 0..6 {
        let u = j_u0 + (j_u1 - j_u0) * (rib as f32 / 5.0);
        // Curve backward -> down -> forward -> up (reversed J profile).
        let pts = [
            cb_front.point(u, 0.25, j_y_bot + 1.1),
            cb_front.point(u, 1.35, j_y_bot + 0.25),
            cb_front.point(u, 2.15, j_y_bot + 0.45),
            cb_front.point(u, 2.55, j_y_bot + 1.40),
            cb_front.point(u, 2.65, j_y_top),
        ];
        let out_n = cb_front.dir(0.0, 1.0);
        for seg in pts.windows(2) {
            prop_bar(&mut cb_dark, seg[0], seg[1], 0.11, out_n);
        }
    }
    // Monument-facing glass curtain wall split around Chongbai's walk-in
    // entrance notch (`cb_r = -7.6..-3.0` -> `cb_front.u = +3.0..+7.6`) so
    // no glass or mullion blocks entry under the reversed-J canopy!
    super::super::hero_building::push_wing_box(
        &mut cb_green_glass,
        cb_front,
        -17.6,
        3.0,
        0.18,
        0.36,
        cb_y0 + 0.8,
        cb_y1 - 0.5,
        3.0,
    );
    super::super::hero_building::push_wing_box(
        &mut cb_green_glass,
        cb_front,
        7.6,
        17.6,
        0.18,
        0.36,
        cb_y0 + 0.8,
        cb_y1 - 0.5,
        3.0,
    );
    super::super::hero_building::push_wing_box(
        &mut cb_green_glass,
        cb_front,
        3.0,
        7.6,
        0.18,
        0.36,
        cb_y0 + 3.6,
        cb_y1 - 0.5,
        3.0,
    );
    super::super::hero_building::push_louver_fins(
        &mut cb_dark,
        cb_front,
        -17.2,
        17.2,
        10,
        0.16,
        0.42,
        cb_y0 + 3.6,
        cb_y1 - 0.4,
        0.08,
        2.0,
    );
    super::super::hero_building::push_louver_fins(
        &mut cb_dark,
        cb_front,
        -17.2,
        2.6,
        6,
        0.16,
        0.42,
        cb_y0 + 0.8,
        cb_y0 + 3.6,
        0.08,
        2.0,
    );
    super::super::hero_building::push_louver_fins(
        &mut cb_dark,
        cb_front,
        8.0,
        17.2,
        3,
        0.16,
        0.42,
        cb_y0 + 0.8,
        cb_y0 + 3.6,
        0.08,
        2.0,
    );
    for row_i in 1..6 {
        let ry = cb_y0 + 0.8 + (cb_y1 - cb_y0 - 1.4) * (row_i as f32 / 6.0);
        super::super::hero_building::push_wing_box(
            &mut cb_dark,
            cb_front,
            -17.6,
            17.6,
            0.16,
            0.42,
            ry - 0.08,
            ry + 0.08,
            2.0,
        );
    }
    // Vertical & curved green-tinted glass screen across the reversed-J ribs,
    // with a slim dark backing strip behind the lettering for sharp contrast.
    super::super::hero_building::push_wing_box(
        &mut cb_green_glass,
        cb_front,
        j_u0,
        j_u1,
        2.50,
        2.64,
        j_y_bot + 1.2,
        j_y_top - 0.1,
        2.0,
    );
    super::super::hero_building::push_wing_box(
        &mut cb_green_glass,
        cb_front,
        j_u0,
        j_u1,
        0.30,
        2.55,
        j_y_bot + 0.25,
        j_y_bot + 0.40,
        2.0,
    );
    super::super::hero_building::push_wing_box(
        &mut cb_dark,
        cb_front,
        j_u0,
        j_u1,
        2.66,
        2.74,
        j_y_bot + 2.4,
        j_y_bot + 5.0,
        1.5,
    );
    // Bold glowing teal neon-tube CJK strokes (`重 百 大 楼`) mounted cleanly in
    // front of the dark backing strip so all 4 characters are unmistakably crisp!
    let cb_n = cb_front.dir(0.0, 1.0);
    let cb_s = |m: &mut CpuMesh, u0: f32, y0: f32, u1: f32, y1: f32| {
        let (min_u, max_u) = (u0.min(u1), u0.max(u1));
        let (min_y, max_y) = (y0.min(y1), y0.max(y1));
        if (y1 - y0).abs() < 0.08 {
            super::super::hero_building::push_wing_box(
                m,
                cb_front,
                min_u - 0.07,
                max_u + 0.07,
                2.82,
                3.00,
                y0 - 0.08,
                y0 + 0.08,
                1.0,
            );
        } else if (u1 - u0).abs() < 0.08 {
            super::super::hero_building::push_wing_box(
                m,
                cb_front,
                u0 - 0.08,
                u0 + 0.08,
                2.82,
                3.00,
                min_y - 0.07,
                max_y + 0.07,
                1.0,
            );
        } else {
            // Solid outward-wound 3D diagonal stroke prism (`v = 2.82..3.00`).
            let p0 = cb_front.point(u0, 2.91, y0);
            let p1 = cb_front.point(u1, 2.91, y1);
            let axis = (p1 - p0).normalize_or_zero();
            let side = axis.cross(cb_n).normalize_or_zero() * 0.085;
            let depth = cb_n * 0.09;
            // Front (+cb_n), back (-cb_n), and two side faces with outward normals.
            let f0 = p0 - side + depth;
            let f1 = p1 - side + depth;
            let f2 = p1 + side + depth;
            let f3 = p0 + side + depth;
            let b0 = p0 - side - depth;
            let b1 = p1 - side - depth;
            let b2 = p1 + side - depth;
            let b3 = p0 + side - depth;
            prop_quad(m, [f0, f3, f2, f1], cb_n);
            prop_quad(m, [b0, b1, b2, b3], -cb_n);
            prop_quad(m, [b0, f0, f1, b1], -side);
            prop_quad(m, [f3, b3, b2, f2], side);
            prop_quad(m, [b0, b3, f3, f0], -axis);
            prop_quad(m, [f1, f2, b2, b1], axis);
        }
    };
    let cy = j_y_bot + 3.7;
    // Note: in `cb_front` coords, `+u` is viewer-LEFT, so characters run
    // left-to-right from high `u` down to low `u`: `重`, `百`, `大`, `楼`.
    // `重`
    let u0 = j_u1 - 1.35;
    cb_s(
        &mut cb_teal_sign,
        u0 - 0.54,
        cy + 0.72,
        u0 + 0.54,
        cy + 0.72,
    );
    cb_s(
        &mut cb_teal_sign,
        u0 - 0.70,
        cy + 0.44,
        u0 + 0.70,
        cy + 0.44,
    );
    cb_s(
        &mut cb_teal_sign,
        u0 - 0.52,
        cy + 0.16,
        u0 + 0.52,
        cy + 0.16,
    );
    cb_s(
        &mut cb_teal_sign,
        u0 - 0.52,
        cy - 0.16,
        u0 + 0.52,
        cy - 0.16,
    );
    cb_s(
        &mut cb_teal_sign,
        u0 - 0.52,
        cy - 0.16,
        u0 - 0.52,
        cy + 0.16,
    );
    cb_s(
        &mut cb_teal_sign,
        u0 + 0.52,
        cy - 0.16,
        u0 + 0.52,
        cy + 0.16,
    );
    cb_s(
        &mut cb_teal_sign,
        u0 - 0.54,
        cy - 0.44,
        u0 + 0.54,
        cy - 0.44,
    );
    cb_s(
        &mut cb_teal_sign,
        u0 - 0.70,
        cy - 0.72,
        u0 + 0.70,
        cy - 0.72,
    );
    cb_s(&mut cb_teal_sign, u0, cy - 0.72, u0, cy + 0.72);
    // `百`
    let u1 = j_u1 - 3.75;
    cb_s(
        &mut cb_teal_sign,
        u1 - 0.70,
        cy + 0.70,
        u1 + 0.70,
        cy + 0.70,
    );
    cb_s(
        &mut cb_teal_sign,
        u1 + 0.04,
        cy + 0.70,
        u1 + 0.14,
        cy + 0.34,
    );
    cb_s(
        &mut cb_teal_sign,
        u1 - 0.50,
        cy + 0.32,
        u1 + 0.50,
        cy + 0.32,
    );
    cb_s(
        &mut cb_teal_sign,
        u1 - 0.50,
        cy - 0.18,
        u1 + 0.50,
        cy - 0.18,
    );
    cb_s(
        &mut cb_teal_sign,
        u1 - 0.50,
        cy - 0.68,
        u1 + 0.50,
        cy - 0.68,
    );
    cb_s(
        &mut cb_teal_sign,
        u1 - 0.50,
        cy - 0.68,
        u1 - 0.50,
        cy + 0.32,
    );
    cb_s(
        &mut cb_teal_sign,
        u1 + 0.50,
        cy - 0.68,
        u1 + 0.50,
        cy + 0.32,
    );
    // `大`
    let u2 = j_u1 - 6.15;
    cb_s(
        &mut cb_teal_sign,
        u2 - 0.70,
        cy + 0.22,
        u2 + 0.70,
        cy + 0.22,
    );
    cb_s(&mut cb_teal_sign, u2, cy + 0.72, u2 + 0.66, cy - 0.70);
    cb_s(&mut cb_teal_sign, u2, cy + 0.12, u2 - 0.66, cy - 0.70);
    // `楼` (clean 木 radical on left + 米/女 right side)
    let u3 = j_u1 - 8.55;
    cb_s(
        &mut cb_teal_sign,
        u3 + 0.20,
        cy + 0.32,
        u3 + 0.70,
        cy + 0.32,
    );
    cb_s(
        &mut cb_teal_sign,
        u3 + 0.46,
        cy + 0.72,
        u3 + 0.46,
        cy - 0.72,
    );
    cb_s(
        &mut cb_teal_sign,
        u3 + 0.46,
        cy + 0.20,
        u3 + 0.70,
        cy - 0.30,
    );
    cb_s(
        &mut cb_teal_sign,
        u3 - 0.68,
        cy + 0.38,
        u3 + 0.04,
        cy + 0.38,
    );
    cb_s(
        &mut cb_teal_sign,
        u3 - 0.32,
        cy + 0.72,
        u3 - 0.32,
        cy + 0.02,
    );
    cb_s(
        &mut cb_teal_sign,
        u3 - 0.56,
        cy + 0.66,
        u3 - 0.40,
        cy + 0.46,
    );
    cb_s(
        &mut cb_teal_sign,
        u3 - 0.08,
        cy + 0.66,
        u3 - 0.22,
        cy + 0.46,
    );
    cb_s(
        &mut cb_teal_sign,
        u3 - 0.70,
        cy - 0.08,
        u3 + 0.04,
        cy - 0.08,
    );
    cb_s(
        &mut cb_teal_sign,
        u3 - 0.14,
        cy - 0.08,
        u3 - 0.58,
        cy - 0.68,
    );
    cb_s(
        &mut cb_teal_sign,
        u3 - 0.52,
        cy - 0.08,
        u3 - 0.06,
        cy - 0.68,
    );
    cb_s(
        &mut cb_teal_sign,
        u3 - 0.70,
        cy - 0.50,
        u3 + 0.04,
        cy - 0.50,
    );

    // 2. Green-tinted glass facade facing Times Square (`cb_left` = right side
    //    when looking at Chongbai from the monument!) with 5 visible
    //    floor-to-floor zig-zagging escalator/elevator trusses inside.
    let ts_side = cb_left;
    super::super::hero_building::push_wing_box(
        &mut cb_green_glass,
        ts_side,
        -8.6,
        8.6,
        0.08,
        0.28,
        cb_y0 + 0.6,
        cb_y1 - 0.6,
        3.0,
    );
    for floor_i in 0..5 {
        let fy0 = cb_y0 + 2.2 + floor_i as f32 * 3.6;
        let fy1 = fy0 + 3.2;
        let (ua, ub) = if floor_i % 2 == 0 {
            (-7.2, 7.2)
        } else {
            (7.2, -7.2)
        };
        let p0 = ts_side.point(ua, -0.35, fy0);
        let p1 = ts_side.point(ub, -0.35, fy1);
        prop_bar(&mut cb_spd_beige, p0, p1, 0.26, ts_side.dir(0.0, 1.0));
    }

    // 3. Extended wing: 浦发银行 SPD BANK carved portal w/ 2 beige pillars —
    //    kept compact (`-18.5..-9.0`) so Zourong Rd between Chongbai and Times
    //    Square stays 100% open and unblocked!
    super::super::hero_building::push_wing_box(
        &mut cb_stone,
        ts_side,
        -18.5,
        -9.0,
        -14.0,
        0.0,
        cb_y0,
        cb_y1 + 0.4,
        3.0,
    );
    super::super::hero_building::push_recessed_portal(
        &mut cb_spd_beige,
        &mut cb_green_glass,
        ts_side,
        -17.2,
        -10.2,
        0.10,
        3.2,
        cb_y0 + 0.05,
        cb_y0 + 6.8,
        0.50,
        2.0,
    );
    // Two proud cream-beige structural pillars inside the carved SPD BANK portal.
    for px in [-15.2f32, -12.2] {
        super::super::hero_building::push_wing_box(
            &mut cb_spd_beige,
            ts_side,
            px - 0.38,
            px + 0.38,
            -1.45,
            -0.55,
            cb_y0 + 0.05,
            cb_y0 + 6.8,
            2.0,
        );
    }
    // Deep navy-blue SPD BANK fascia header bar + orange 重百超市 accent wing.
    super::super::hero_building::push_wing_box(
        &mut cb_spd_navy,
        ts_side,
        -17.6,
        -9.8,
        0.15,
        0.72,
        cb_y0 + 6.8,
        cb_y0 + 8.6,
        2.0,
    );
    super::super::hero_building::push_wing_box(
        &mut cb_teal_sign,
        ts_side,
        -16.6,
        -10.8,
        0.72,
        0.80,
        cb_y0 + 7.4,
        cb_y0 + 8.0,
        1.5,
    );
    super::super::hero_building::push_wing_box(
        &mut cb_orange_sign,
        ts_side,
        -18.5,
        -17.7,
        0.15,
        0.65,
        cb_y0 + 6.8,
        cb_y0 + 8.6,
        2.0,
    );
    // Upper blue-green curtain glass bay above SPD BANK framed by tan pilasters.
    super::super::hero_building::push_wing_box(
        &mut cb_green_glass,
        ts_side,
        -17.8,
        -9.8,
        0.06,
        0.24,
        cb_y0 + 8.8,
        cb_y1 - 0.6,
        3.0,
    );
    super::super::hero_building::push_louver_fins(
        &mut cb_stone,
        ts_side,
        -18.0,
        -9.6,
        3,
        0.0,
        0.42,
        cb_y0 + 8.6,
        cb_y1 + 0.2,
        0.35,
        2.0,
    );

    out.push(PropMesh::textured(
        cb_green_glass,
        "cq_apple_glass",
        0.08,
        0.16,
        Vec3::new(0.46, 0.78, 0.68),
        true,
    ));
    out.push(PropMesh::textured(
        cb_teal_sign,
        "cq_lamp_enamel",
        0.24,
        0.0,
        Vec3::new(0.35, 1.45, 1.25),
        false,
    ));
    out.push(PropMesh::textured(
        cb_spd_navy,
        "cq_painted_metal",
        0.38,
        0.25,
        Vec3::new(0.10, 0.22, 0.46),
        false,
    ));
    out.push(PropMesh::textured(
        cb_spd_beige,
        "cq_monument_granite",
        0.56,
        0.0,
        Vec3::new(0.84, 0.79, 0.70),
        false,
    ));
    out.push(PropMesh::textured(
        cb_orange_sign,
        "cq_lamp_enamel",
        0.28,
        0.0,
        Vec3::new(1.75, 0.56, 0.18),
        false,
    ));
    // Proud 3D granite corner piers flanking the recessed central LED frame
    push_local_box(
        &mut cb_stone,
        cb_center,
        cb_r,
        cb_f,
        -22.2,
        -18.0,
        cb_hd,
        cb_hd + 1.1,
        cb_y0,
        cb_y1 + 0.2,
        3.0,
    );
    push_local_box(
        &mut cb_stone,
        cb_center,
        cb_r,
        cb_f,
        10.2,
        12.6,
        cb_hd,
        cb_hd + 1.1,
        cb_y0,
        cb_y1 + 0.2,
        3.0,
    );
    // 3D recessed LED surround frame beams (top, bottom, left, right)
    push_local_box(
        &mut cb_dark,
        cb_center,
        cb_r,
        cb_f,
        -17.8,
        10.0,
        cb_hd,
        cb_hd + 0.95,
        cb_y1 - 3.6,
        cb_y1 - 2.9,
        2.0,
    );
    push_local_box(
        &mut cb_dark,
        cb_center,
        cb_r,
        cb_f,
        -17.8,
        10.0,
        cb_hd,
        cb_hd + 0.95,
        cb_y0 + 10.2,
        cb_y0 + 10.8,
        2.0,
    );
    push_local_box(
        &mut cb_dark,
        cb_center,
        cb_r,
        cb_f,
        -17.8,
        -17.1,
        cb_hd,
        cb_hd + 0.95,
        cb_y0 + 10.2,
        cb_y1 - 2.9,
        2.0,
    );
    push_local_box(
        &mut cb_dark,
        cb_center,
        cb_r,
        cb_f,
        9.3,
        10.0,
        cb_hd,
        cb_hd + 0.95,
        cb_y0 + 10.2,
        cb_y1 - 2.9,
        2.0,
    );
    // 3D bronze ground entrance canopy
    push_local_box(
        &mut cb_dark,
        cb_center,
        cb_r,
        cb_f,
        -17.8,
        10.0,
        cb_hd,
        cb_hd + 1.75,
        cb_y0 + 4.8,
        cb_y0 + 5.3,
        2.5,
    );
    out.push(PropMesh::textured(
        cb_stone,
        "cq_monument_granite",
        0.62,
        0.0,
        Vec3::new(0.66, 0.58, 0.46),
        false,
    ));
    out.push(PropMesh::textured(
        cb_dark,
        "cq_painted_metal",
        0.40,
        0.65,
        Vec3::new(0.26, 0.22, 0.18),
        false,
    ));
    // 重百 ground-floor lobby: the podium's east bay keeps clear of the 低层
    // 重百大楼 lot shell that interpenetrates the podium's west half.
    push_mall_lobby(
        &mut out,
        &MallLobby {
            center: cb_center,
            right: cb_r,
            fwd: cb_f,
            y0: cb_y0,
            r0: -21.0,
            r1: -2.4,
            f0: -7.3,
            f1: 10.7,
            door_r0: -7.6,
            door_r1: -3.0,
            door_h: 3.4,
            front_f: cb_hd,
            tunnel_f1: None,
            tunnel_patch: None,
            sign_tint: Vec3::new(1.75, 1.7, 1.55),
            sign_y: 3.9,
            sign_f0: cb_hd + 0.16,
            line_front: true,
            skirt: 3.0,
            add_jambs: true,
            cover: None,
        },
    );

    // ------------------------------------------------------------------
    // 5. 重庆都市广场 (Metropolitan Plaza) — Twin semicircular hotel towers
    //    behind Apple Store & Times Square along Zourong Rd / Linjiangmen
    // ------------------------------------------------------------------
    let dp_center = Vec2::new(262.0, 598.0);
    let dp_f = (monument - dp_center).normalize();
    let dp_r = Vec2::new(dp_f.y, -dp_f.x);
    let dp_y0 = sample_front_ground(dp_center, dp_r, dp_f, 44.0, 18.0, deck);
    let dp_floors = 18usize;
    let dp_fh = 3.5f32;
    let dp_h = dp_floors as f32 * dp_fh; // 63.0 m
    let dp_y1 = dp_y0 + dp_h;
    let dp_pod_y1 = dp_y0 + dp_h * 0.72; // 45.4 m connector podium

    let mut dp_concrete = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut dp_glass = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut dp_dark = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut dp_sign_cyan = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut dp_sign_white = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    // v0.3.1 WS-P2C: warm crown lighting band around the curved parapets.
    let mut dp_crown = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };

    let dp_pt = |r: f32, f: f32, y: f32| {
        Vec3::new(
            dp_center.x + dp_r.x * r + dp_f.x * f,
            y,
            dp_center.y + dp_r.y * r + dp_f.y * f,
        )
    };
    let dp_dir = |r: f32, f: f32| {
        Vec3::new(dp_r.x * r + dp_f.x * f, 0.0, dp_r.y * r + dp_f.y * f).normalize_or_zero()
    };

    // Central rectangular connector podium hollowed around the FULL ground-floor
    // mall atrium (`r = -15..15, f = -4..13.7, y = dp_y0..dp_y0 + 5.8`) so all
    // boutiques, colonnades, lounge islands, LED coves and escalators open wide!
    let dp_ceil_y = dp_y0 + 5.8;
    // Left & right structural side walls outside the lobby.
    push_local_box(
        &mut dp_concrete,
        dp_center,
        dp_r,
        dp_f,
        -17.0,
        -15.0,
        -14.0,
        14.0,
        dp_y0 - 4.0,
        dp_pod_y1,
        4.0,
    );
    push_local_box(
        &mut dp_concrete,
        dp_center,
        dp_r,
        dp_f,
        15.0,
        17.0,
        -14.0,
        14.0,
        dp_y0 - 4.0,
        dp_pod_y1,
        4.0,
    );
    // Rear core behind the lobby.
    push_local_box(
        &mut dp_concrete,
        dp_center,
        dp_r,
        dp_f,
        -15.0,
        15.0,
        -14.0,
        -4.0,
        dp_y0 - 4.0,
        dp_pod_y1,
        4.0,
    );
    // Upper podium floors above the atrium ceiling.
    push_local_box(
        &mut dp_concrete,
        dp_center,
        dp_r,
        dp_f,
        -15.0,
        15.0,
        -4.0,
        14.0,
        dp_ceil_y,
        dp_pod_y1,
        4.0,
    );
    // Solid foundation slab below the atrium floor.
    push_local_box(
        &mut dp_concrete,
        dp_center,
        dp_r,
        dp_f,
        -15.0,
        15.0,
        -4.0,
        14.0,
        dp_y0 - 4.0,
        dp_y0,
        4.0,
    );
    // Front wall flanking the entrance tunnel (`r = -2.2..2.2`).
    push_local_box(
        &mut dp_concrete,
        dp_center,
        dp_r,
        dp_f,
        -15.0,
        -2.2,
        13.7,
        14.0,
        dp_y0 - 4.0,
        dp_ceil_y,
        4.0,
    );
    push_local_box(
        &mut dp_concrete,
        dp_center,
        dp_r,
        dp_f,
        2.2,
        15.0,
        13.7,
        14.0,
        dp_y0 - 4.0,
        dp_ceil_y,
        4.0,
    );
    // Lintel closing above the entrance doorway.
    push_local_box(
        &mut dp_concrete,
        dp_center,
        dp_r,
        dp_f,
        -2.2,
        2.2,
        13.7,
        14.0,
        dp_y0 + 3.2,
        dp_ceil_y,
        4.0,
    );
    push_local_box(
        &mut dp_concrete,
        dp_center,
        dp_r,
        dp_f,
        -11.0,
        -2.2,
        14.0,
        19.5,
        dp_y0 - 4.0,
        dp_pod_y1,
        4.0,
    );
    push_local_box(
        &mut dp_concrete,
        dp_center,
        dp_r,
        dp_f,
        2.2,
        11.0,
        14.0,
        19.5,
        dp_y0 - 4.0,
        dp_pod_y1,
        4.0,
    );
    push_local_box(
        &mut dp_concrete,
        dp_center,
        dp_r,
        dp_f,
        -2.2,
        2.2,
        14.0,
        19.5,
        dp_y0 + 3.2,
        dp_pod_y1,
        4.0,
    );
    push_local_box(
        &mut dp_concrete,
        dp_center,
        dp_r,
        dp_f,
        -11.0,
        11.0,
        -19.5,
        -14.0,
        dp_y0 - 4.0,
        dp_pod_y1,
        4.0,
    );
    push_local_box(
        &mut dp_dark,
        dp_center,
        dp_r,
        dp_f,
        -11.2,
        11.2,
        19.3,
        19.7,
        dp_pod_y1,
        dp_pod_y1 + 0.7,
        2.0,
    );
    // Horizontal dark-glass ribbon windows across the front & rear stepped podium faces.
    for fl in 1..((dp_h * 0.72 / dp_fh) as usize) {
        let fy0 = dp_y0 + fl as f32 * dp_fh + 1.55;
        let fy1 = fy0 + 1.65;
        push_local_box(
            &mut dp_glass,
            dp_center,
            dp_r,
            dp_f,
            -10.2,
            10.2,
            19.45,
            19.62,
            fy0,
            fy1,
            2.0,
        );
        push_local_box(
            &mut dp_glass,
            dp_center,
            dp_r,
            dp_f,
            -10.2,
            10.2,
            -19.62,
            -19.45,
            fy0,
            fy1,
            2.0,
        );
    }

    // Twin semicircular C-shaped hotel towers flanking the podium, curving outward.
    let segs = 24usize;
    let r_out = 16.5f32;
    let r_in = 8.5f32;
    let arc_quad = |out: &mut CpuMesh, p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, expected_n: Vec3| {
        let n = (p1 - p0).cross(p2 - p0);
        if n.dot(expected_n) >= 0.0 {
            prop_quad(out, [p0, p1, p2, p3], expected_n);
        } else {
            prop_quad(out, [p0, p3, p2, p1], expected_n);
        }
    };

    for &side in &[-1.0f32, 1.0f32] {
        let c_r = side * 17.0;
        let c_f = 0.0f32;

        // Smooth semicircular arc from a = -PI/2 (rear flat cut) to +PI/2 (front flat cut).
        for s in 0..segs {
            let a0 = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * (s as f32 / segs as f32);
            let a1 = -std::f32::consts::FRAC_PI_2
                + std::f32::consts::PI * ((s + 1) as f32 / segs as f32);
            let am = 0.5 * (a0 + a1);
            let n_out = dp_dir(side * am.cos(), am.sin());
            let n_in = -n_out;

            let ro0 = (c_r + side * a0.cos() * r_out, c_f + a0.sin() * r_out);
            let ro1 = (c_r + side * a1.cos() * r_out, c_f + a1.sin() * r_out);
            let ri0 = (c_r + side * a0.cos() * r_in, c_f + a0.sin() * r_in);
            let ri1 = (c_r + side * a1.cos() * r_in, c_f + a1.sin() * r_in);

            // Foundation plinth below dp_y0.
            arc_quad(
                &mut dp_concrete,
                dp_pt(ro0.0, ro0.1, dp_y0 - 4.0),
                dp_pt(ro1.0, ro1.1, dp_y0 - 4.0),
                dp_pt(ro1.0, ro1.1, dp_y0 + 1.55),
                dp_pt(ro0.0, ro0.1, dp_y0 + 1.55),
                n_out,
            );
            // Smooth inner concave wall (full height).
            arc_quad(
                &mut dp_concrete,
                dp_pt(ri0.0, ri0.1, dp_y0 - 4.0),
                dp_pt(ri1.0, ri1.1, dp_y0 - 4.0),
                dp_pt(ri1.0, ri1.1, dp_y1),
                dp_pt(ri0.0, ri0.1, dp_y1),
                n_in,
            );
            // Outer curved floor-by-floor spandrel bands + recessed ribbon glass.
            let ro0_sp = (
                c_r + side * a0.cos() * (r_out + 0.22),
                c_f + a0.sin() * (r_out + 0.22),
            );
            let ro1_sp = (
                c_r + side * a1.cos() * (r_out + 0.22),
                c_f + a1.sin() * (r_out + 0.22),
            );
            let ro0_gl = (
                c_r + side * a0.cos() * (r_out - 0.14),
                c_f + a0.sin() * (r_out - 0.14),
            );
            let ro1_gl = (
                c_r + side * a1.cos() * (r_out - 0.14),
                c_f + a1.sin() * (r_out - 0.14),
            );
            for fl in 0..dp_floors {
                let fy0 = dp_y0 + fl as f32 * dp_fh;
                let fym = fy0 + 1.55;
                let fy1 = fy0 + dp_fh;
                arc_quad(
                    &mut dp_concrete,
                    dp_pt(ro0_sp.0, ro0_sp.1, fy0),
                    dp_pt(ro1_sp.0, ro1_sp.1, fy0),
                    dp_pt(ro1_sp.0, ro1_sp.1, fym),
                    dp_pt(ro0_sp.0, ro0_sp.1, fym),
                    n_out,
                );
                arc_quad(
                    &mut dp_glass,
                    dp_pt(ro0_gl.0, ro0_gl.1, fym),
                    dp_pt(ro1_gl.0, ro1_gl.1, fym),
                    dp_pt(ro1_gl.0, ro1_gl.1, fy1),
                    dp_pt(ro0_gl.0, ro0_gl.1, fy1),
                    n_out,
                );
            }
            // Top concrete roof cap & matched outer parapet rim (no overhang ears!).
            arc_quad(
                &mut dp_concrete,
                dp_pt(ri0.0, ri0.1, dp_y1),
                dp_pt(ro0_sp.0, ro0_sp.1, dp_y1),
                dp_pt(ro1_sp.0, ro1_sp.1, dp_y1),
                dp_pt(ri1.0, ri1.1, dp_y1),
                Vec3::Y,
            );
            arc_quad(
                &mut dp_dark,
                dp_pt(ro0_sp.0, ro0_sp.1, dp_y1),
                dp_pt(ro1_sp.0, ro1_sp.1, dp_y1),
                dp_pt(ro1_sp.0, ro1_sp.1, dp_y1 + 0.90),
                dp_pt(ro0_sp.0, ro0_sp.1, dp_y1 + 0.90),
                n_out,
            );
            // Vertical concrete rib mullion every 3 segments.
            if s > 0 && s % 3 == 0 {
                let rib_r = c_r + side * a0.cos() * (r_out + 0.14);
                let rib_f = c_f + a0.sin() * (r_out + 0.14);
                push_local_box(
                    &mut dp_concrete,
                    dp_center,
                    dp_r,
                    dp_f,
                    rib_r - 0.18,
                    rib_r + 0.18,
                    rib_f - 0.18,
                    rib_f + 0.18,
                    dp_y0,
                    dp_y1 + 0.5,
                    2.0,
                );
            }
            // v0.3.1 WS-P2C: slim dark bronze fins between the concrete ribs,
            // a podium/shaft belt course, and a warm crown lighting band set
            // proud of the curved parapet face.
            let ro0_band = (
                c_r + side * a0.cos() * (r_out + 0.30),
                c_f + a0.sin() * (r_out + 0.30),
            );
            let ro1_band = (
                c_r + side * a1.cos() * (r_out + 0.30),
                c_f + a1.sin() * (r_out + 0.30),
            );
            arc_quad(
                &mut dp_crown,
                dp_pt(ro0_band.0, ro0_band.1, dp_y1 + 0.50),
                dp_pt(ro1_band.0, ro1_band.1, dp_y1 + 0.50),
                dp_pt(ro1_band.0, ro1_band.1, dp_y1 + 0.72),
                dp_pt(ro0_band.0, ro0_band.1, dp_y1 + 0.72),
                n_out,
            );
            arc_quad(
                &mut dp_dark,
                dp_pt(ro0_band.0, ro0_band.1, dp_y0 + 5.90),
                dp_pt(ro1_band.0, ro1_band.1, dp_y0 + 5.90),
                dp_pt(ro1_band.0, ro1_band.1, dp_y0 + 6.22),
                dp_pt(ro0_band.0, ro0_band.1, dp_y0 + 6.22),
                n_out,
            );
            if s % 2 == 1 {
                let fin_r = c_r + side * a0.cos() * (r_out + 0.28);
                let fin_f = c_f + a0.sin() * (r_out + 0.28);
                push_local_box(
                    &mut dp_dark,
                    dp_center,
                    dp_r,
                    dp_f,
                    fin_r - 0.09,
                    fin_r + 0.09,
                    fin_f - 0.09,
                    fin_f + 0.09,
                    dp_y0 + 1.55,
                    dp_y1 + 0.55,
                    1.6,
                );
            }
        }

        // Exact flat cut end-walls closing the C-shaped arc at `a = ±PI/2`,
        // spanning strictly `f = r_in..r_out` (and `-r_out..-r_in`) along `r = c_r`!
        let end_n = dp_dir(-side, 0.0);
        for &end_f in &[-1.0f32, 1.0f32] {
            let f_lo = if end_f > 0.0 { c_f + r_in } else { c_f - r_out };
            let f_hi = if end_f > 0.0 { c_f + r_out } else { c_f - r_in };
            arc_quad(
                &mut dp_concrete,
                dp_pt(c_r, f_lo, dp_y0 - 4.0),
                dp_pt(c_r, f_hi, dp_y0 - 4.0),
                dp_pt(c_r, f_hi, dp_y1),
                dp_pt(c_r, f_lo, dp_y1),
                end_n,
            );
            // Top cap edge thickness for clean parapet silhouette.
            push_local_box(
                &mut dp_concrete,
                dp_center,
                dp_r,
                dp_f,
                c_r - 0.25,
                c_r + 0.25,
                f_lo,
                f_hi,
                dp_y0 - 4.0,
                dp_y1 + 0.4,
                3.0,
            );
            // Vertical column of dark recessed windows on the flat end-wall.
            let win_f = 0.5 * (f_lo + f_hi);
            for fl in 1..dp_floors {
                let fy0 = dp_y0 + fl as f32 * dp_fh + 1.25;
                let fy1 = fy0 + 1.75;
                let wr0 = c_r - side * 0.30;
                let wr1 = c_r + side * 0.12;
                push_local_box(
                    &mut dp_glass,
                    dp_center,
                    dp_r,
                    dp_f,
                    wr0.min(wr1),
                    wr0.max(wr1),
                    win_f - 1.35,
                    win_f + 1.35,
                    fy0,
                    fy1,
                    1.5,
                );
            }
        }
    }

    // Left tower crown glowing hotel logo (`R°` + horizontal neon strip, Photo 2!).
    push_local_box(
        &mut dp_sign_white,
        dp_center,
        dp_r,
        dp_f,
        -24.5,
        -18.5,
        16.5,
        17.0,
        dp_y1 - 3.6,
        dp_y1 - 1.6,
        1.5,
    );
    push_local_box(
        &mut dp_sign_cyan,
        dp_center,
        dp_r,
        dp_f,
        -22.8,
        -20.2,
        16.5,
        17.1,
        dp_y1 + 0.1,
        dp_y1 + 2.4,
        1.5,
    );
    // Right tower vertical cyan neon signage bars (`都 市 广 场`, Photo 2!).
    for idx in 0..4 {
        let sy = dp_y1 - 11.0 - idx as f32 * 5.2;
        push_local_box(
            &mut dp_sign_cyan,
            dp_center,
            dp_r,
            dp_f,
            21.6,
            25.0,
            16.45,
            16.95,
            sy - 1.5,
            sy + 1.5,
            1.5,
        );
    }

    out.push(PropMesh::textured(
        dp_concrete,
        "cq_monument_granite",
        0.74,
        0.0,
        Vec3::new(0.76, 0.70, 0.63),
        false,
    ));
    out.push(PropMesh::textured(
        dp_glass,
        "cq_apple_glass",
        0.10,
        0.18,
        Vec3::new(0.18, 0.24, 0.30),
        false,
    ));
    out.push(PropMesh::textured(
        dp_dark,
        "cq_painted_metal",
        0.48,
        0.55,
        Vec3::new(0.24, 0.23, 0.22),
        false,
    ));
    out.push(PropMesh::textured(
        dp_sign_cyan,
        "cq_lamp_enamel",
        0.22,
        0.0,
        Vec3::new(0.45, 1.35, 1.75),
        false,
    ));
    out.push(PropMesh::textured(
        dp_sign_white,
        "cq_lamp_enamel",
        0.22,
        0.0,
        Vec3::new(1.75, 1.85, 1.95),
        false,
    ));
    // v0.3.1 WS-P2C: warm crown lighting band on both hotel towers.
    out.push(PropMesh::textured(
        dp_crown,
        "cq_lamp_enamel",
        0.30,
        0.0,
        crate::city_chunks::cq_shopfronts::INTERIOR_PANEL_TINT,
        false,
    ));
    // Metropolitan Plaza ground-floor lobby inside the H-podium connector.
    push_mall_lobby(
        &mut out,
        &MallLobby {
            center: dp_center,
            right: dp_r,
            fwd: dp_f,
            y0: dp_y0,
            r0: -15.0,
            r1: 15.0,
            f0: -4.0,
            f1: 13.7,
            door_r0: -2.2,
            door_r1: 2.2,
            door_h: 3.2,
            front_f: 19.5,
            tunnel_f1: None,
            tunnel_patch: Some([-2.3, 2.3, 13.9, 19.5]),
            sign_tint: Vec3::new(0.5, 1.6, 1.9),
            sign_y: 3.7,
            sign_f0: 19.54,
            line_front: true,
            skirt: 3.0,
            add_jambs: true,
            // Terraced block burying the 1.4 m terrain rise in the room's
            // west half.
            cover: Some([-15.3, -6.6, -4.3, 8.2, 1.5]),
        },
    );
    // Grand entrance flight, street pavement to portal. The H-podium's front
    // tabs stand on `sample_front_ground`'s chunk-metadata lift, a full
    // storey over the 邹容路 pavement they front; the approach is a wide
    // granite flight with stone cheek balustrades. Its foot is the fronting
    // corridor's pavement edge, walked out along the portal axis, so the
    // bottom tread meets the kerb the street itself laid.
    {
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
        push_entrance_flight(
            &mut out,
            dp_center,
            dp_r,
            dp_f,
            -5.7,
            5.7,
            19.5,
            dp_foot_f,
            dp_y0,
            dp_base_y,
            dp_base_y - 0.5,
            0.6,
            0.0,
        );
    }

    out
}
