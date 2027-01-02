//! Apple Store Jiefangbei & sunken court.

use super::*;

/// The deck the plaza props stand on (the 2 cm pavement lift included).
pub(super) fn plaza_deck() -> f32 {
    chunk_ground_y(MONUMENT_X, MONUMENT_Z).unwrap_or(PLAZA_DECK_Y) + PLAZA_PAVEMENT_LIFT_M
}

// ---------------------------------------------------------------------------
// Apple Store: glass cylinder at 国泰广场
// ---------------------------------------------------------------------------

/// Store centre on the open plaza deck, positioned clear of Times Square so
/// the GuoTai Mall subway-style entrance sits directly on its east flank.
pub const APPLE_X: f32 = 320.0;
/// Store centre Z.
pub const APPLE_Z: f32 = 668.0;
/// Glass radius: 14.8 m diameter (the reference reads ~15 m).
pub const APPLE_RADIUS_M: f32 = 7.4;
/// Glass height: full 14.6 m cylinder rising ABOVE the open plaza deck.
pub const APPLE_GLASS_HEIGHT_M: f32 = 14.6;
/// Raised circular platform radius (broad concentric steps beyond it).
pub const APPLE_PLATFORM_R_M: f32 = 10.8;
/// Open circular floor well radius leading down the glass spiral stairs.
pub const APPLE_WELL_R_M: f32 = 4.65;
/// Plinth above the open plaza deck (6 crisp concentric 0.15 m granite steps).
pub const APPLE_PLATFORM_RISE_M: f32 = 0.90;

/// GuoTai Mall (国泰广场) subway-style entrance opening east of the Apple Store.
pub const PIT_X0: f32 = 335.0;
pub const PIT_X1: f32 = 347.0;
pub const PIT_Z0: f32 = 661.0;
pub const PIT_Z1: f32 = 673.0;
/// Underground mall concourse & stairwell depth below the plaza deck.
pub const PIT_DEPTH_M: f32 = 6.0;
/// Stair opening Z span on the GuoTai Mall pavilion.
pub const PIT_STAIR_Z0: f32 = 663.0;
pub const PIT_STAIR_Z1: f32 = 671.0;

/// Apple silhouette, normalised to roughly [-1, 1]; the notch is the dip at
/// the top centre. Triangulated as a fan from the centroid.
pub(super) const APPLE_LOGO_OUTLINE: [(f32, f32); 20] = [
    (0.00, -1.00),
    (-0.45, -0.95),
    (-0.80, -0.70),
    (-0.97, -0.30),
    (-0.99, 0.12),
    (-0.90, 0.46),
    (-0.66, 0.66),
    (-0.40, 0.70),
    (-0.22, 0.62),
    (-0.10, 0.44),
    (0.00, 0.40),
    (0.10, 0.44),
    (0.22, 0.62),
    (0.40, 0.70),
    (0.66, 0.66),
    (0.90, 0.46),
    (0.99, 0.12),
    (0.97, -0.30),
    (0.80, -0.70),
    (0.45, -0.95),
];

/// Local-light anchors for the Apple Store: ground-floor retail glow inside
/// the glass cylinder, warm canopy spill facing the plaza, and the underground
/// flagship hall under its LED strips. Engine-agnostic for tests.
pub(super) fn apple_store_light_anchors(deck: f32) -> Vec<LampLightAnchor> {
    let floor = deck + APPLE_PLATFORM_RISE_M;
    let under_y = deck - PIT_DEPTH_M;
    vec![
        LampLightAnchor {
            position: Vec3::new(APPLE_X, floor + 4.6, APPLE_Z),
            color: Vec3::new(1.0, 0.96, 0.90),
            radius: 14.0,
            intensity: 2.4,
        },
        LampLightAnchor {
            position: Vec3::new(APPLE_X, floor + 2.9, APPLE_Z + APPLE_RADIUS_M + 0.9),
            color: Vec3::new(1.0, 0.94, 0.86),
            radius: 10.0,
            intensity: 1.7,
        },
        LampLightAnchor {
            position: Vec3::new(APPLE_X, under_y + 3.1, APPLE_Z),
            color: Vec3::new(0.95, 0.98, 1.0),
            radius: 18.0,
            intensity: 2.8,
        },
    ]
}

pub(super) fn apple_store(ground: f32) -> Vec<PropMesh> {
    use std::f32::consts::TAU;
    let mut stone = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut glass = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut stair_glass = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut metal = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut oak = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut under_wall = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut ceiling = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut logo = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };

    // Concentric circular stepped dark-granite amphitheater platform standing
    // ABOVE the open plaza deck (Photo 1!). The full 14.6 m glass cylinder rises
    // cleanly above ground, while the spiral glass staircase descends down into
    // the underground flagship store beneath the plaza deck.
    let plaza_y = ground;
    let floor = plaza_y + APPLE_PLATFORM_RISE_M;
    let top = floor + APPLE_GLASS_HEIGHT_M;
    let well_r: f32 = APPLE_WELL_R_M;
    let under_y: f32 = plaza_y - PIT_DEPTH_M;
    let ceil_y: f32 = plaza_y - 0.38;
    let entrance_a: f32 = std::f32::consts::FRAC_PI_2;
    let door_h: f32 = floor + 3.80;

    // Six crisp concentric granite steps (0.15 m riser x 0.42 m tread) climbing
    // from the open plaza deck up to the raised circular landing deck.
    let step_count = 6usize;
    let step_rise = APPLE_PLATFORM_RISE_M / step_count as f32;
    let step_w = 0.42f32;
    for i in 0..step_count {
        let outer = APPLE_PLATFORM_R_M + step_w * (step_count - i) as f32;
        let inner = (outer - step_w - 0.04).max(APPLE_PLATFORM_R_M - 0.04);
        let st_top = plaza_y + step_rise * (i + 1) as f32;
        let st_bot = plaza_y + step_rise * i as f32;
        prop_annulus(&mut stone, APPLE_X, APPLE_Z, inner, outer, st_top, 64, true);
        prop_wall_arc(
            &mut stone, APPLE_X, APPLE_Z, outer, 0.0, TAU, st_bot, st_top, 64, false,
        );
    }
    // Upper landing deck WITH open circular floor well (`r = well_r`) looking
    // straight down onto the glass spiral stairs & underground flagship store!
    prop_annulus(
        &mut stone,
        APPLE_X,
        APPLE_Z,
        well_r,
        APPLE_PLATFORM_R_M,
        floor,
        64,
        true,
    );
    // Floor-well curb liner down into the underground ceiling oculus.
    prop_wall_arc(
        &mut metal,
        APPLE_X,
        APPLE_Z,
        well_r,
        0.0,
        TAU,
        ceil_y,
        floor + 0.02,
        48,
        true,
    );
    // Ring of 24 glowing recessed rim lights circling the floor well opening.
    for k in 0..24 {
        let a = TAU * k as f32 / 24.0;
        let lx = APPLE_X + a.cos() * (well_r + 0.24);
        let lz = APPLE_Z + a.sin() * (well_r + 0.24);
        prop_disc(&mut logo, lx, lz, 0.11, floor + 0.02, 8, true);
    }
    // Safety stainless-steel balustrade around the floor well, with a wide
    // open walk-in gap aligned straight with the +Z front entrance doorway.
    let rail_r = well_r + 0.14;
    let rail_gap = 0.44f32;
    let mut prev_rail_post: Option<(f32, Vec3)> = None;
    for k in 0..24 {
        let a0 = TAU * k as f32 / 24.0;
        let a1 = TAU * (k + 1) as f32 / 24.0;
        let am = (a0 + a1) * 0.5;
        let d = (am - entrance_a).sin().atan2((am - entrance_a).cos()).abs();
        if d < rail_gap {
            prev_rail_post = None;
            continue;
        }
        let p0 = Vec3::new(
            APPLE_X + a0.cos() * rail_r,
            floor + 0.98,
            APPLE_Z + a0.sin() * rail_r,
        );
        let p1 = Vec3::new(
            APPLE_X + a1.cos() * rail_r,
            floor + 0.98,
            APPLE_Z + a1.sin() * rail_r,
        );
        prop_bar(&mut metal, p0, p1, 0.028, Vec3::Y);
        if prev_rail_post.is_none() || k % 2 == 0 {
            prop_bar(&mut metal, p0 - Vec3::Y * 0.98, p0, 0.024, Vec3::Z);
        }
        prev_rail_post = Some((a1, p1));
    }

    // Glazing cylinder: 24 vertical curved panels (exact APPLE_RADIUS_M
    // diameter and APPLE_GLASS_HEIGHT_M height). The 2 front panels facing +Z
    // (k = 5, 6: 75°..105°) open from floor..door_h for a grand 3.86 m wide
    // entrance doorway, with curved glass continuing seamlessly above door_h.
    let panels = 24usize;
    let door_k0 = 5usize;
    let door_k1 = 6usize;
    for k in 0..panels {
        let a0 = TAU * k as f32 / panels as f32;
        let a1 = TAU * (k + 1) as f32 / panels as f32;
        let is_door = k == door_k0 || k == door_k1;
        let bot = if is_door { door_h } else { floor };
        prop_wall_arc(
            &mut glass,
            APPLE_X,
            APPLE_Z,
            APPLE_RADIUS_M,
            a0,
            a1,
            bot,
            top,
            1,
            false,
        );
    }
    for k in 0..panels {
        let a = TAU * k as f32 / panels as f32;
        // Skip the centre mullion right inside the open doorway (k == 6) so
        // the walk-in opening is completely clear up to door_h.
        let m_bot = if k == door_k1 { door_h } else { floor - 0.02 };
        yaw_box(
            &mut metal,
            APPLE_X + a.cos() * APPLE_RADIUS_M,
            APPLE_Z + a.sin() * APPLE_RADIUS_M,
            m_bot,
            top + 0.02,
            0.055,
            0.075,
            a,
        );
    }
    // Spider fittings at every panel joint (6 rows x 24 columns), skipping the
    // doorway centre joint at row 1.
    for row in 1..6 {
        let y = floor + APPLE_GLASS_HEIGHT_M * row as f32 / 6.0;
        for k in 0..panels {
            if k == door_k1 && y < door_h {
                continue;
            }
            let a = TAU * k as f32 / panels as f32;
            yaw_box(
                &mut metal,
                APPLE_X + a.cos() * APPLE_RADIUS_M,
                APPLE_Z + a.sin() * APPLE_RADIUS_M,
                y - 0.16,
                y + 0.16,
                0.18,
                0.04,
                a,
            );
        }
    }
    // Sleek frameless glass entrance transom header, vertical stainless jambs,
    // projecting minimalist glass canopy, and recessed open sliding door leaves.
    let jamb_l = TAU * door_k0 as f32 / panels as f32;
    let jamb_r = TAU * (door_k1 + 1) as f32 / panels as f32;
    let p_jl = Vec3::new(
        APPLE_X + jamb_l.cos() * APPLE_RADIUS_M,
        door_h,
        APPLE_Z + jamb_l.sin() * APPLE_RADIUS_M,
    );
    let p_jr = Vec3::new(
        APPLE_X + jamb_r.cos() * APPLE_RADIUS_M,
        door_h,
        APPLE_Z + jamb_r.sin() * APPLE_RADIUS_M,
    );
    prop_bar(&mut metal, p_jl, p_jr, 0.065, Vec3::Y);
    for a in [jamb_l, jamb_r] {
        yaw_box(
            &mut metal,
            APPLE_X + a.cos() * APPLE_RADIUS_M,
            APPLE_Z + a.sin() * APPLE_RADIUS_M,
            floor,
            door_h,
            0.12,
            0.18,
            a,
        );
    }
    // Projecting frameless glass canopy above the entrance (+Z overhang).
    let canopy_z0 = APPLE_Z + APPLE_RADIUS_M - 0.50;
    let canopy_z1 = APPLE_Z + APPLE_RADIUS_M + 1.15;
    axis_box(
        &mut stair_glass,
        Vec3::new(APPLE_X - 2.15, door_h - 0.05, canopy_z0),
        Vec3::new(APPLE_X + 2.15, door_h + 0.04, canopy_z1),
    );
    axis_box(
        &mut metal,
        Vec3::new(APPLE_X - 2.18, door_h - 0.06, canopy_z1 - 0.06),
        Vec3::new(APPLE_X + 2.18, door_h + 0.05, canopy_z1 + 0.04),
    );
    // Flanking glass sliding door leaves parked open on the left & right jambs.
    for side in [-1.0f32, 1.0] {
        let leaf_x0 = APPLE_X + side * 1.42;
        let leaf_x1 = APPLE_X + side * 1.92;
        let (lx0, lx1) = (leaf_x0.min(leaf_x1), leaf_x0.max(leaf_x1));
        axis_box(
            &mut stair_glass,
            Vec3::new(lx0, floor + 0.02, APPLE_Z + APPLE_RADIUS_M - 0.42),
            Vec3::new(lx1, door_h - 0.08, APPLE_Z + APPLE_RADIUS_M - 0.36),
        );
        // Vertical brushed stainless pull handle.
        axis_box(
            &mut metal,
            Vec3::new(
                APPLE_X + side * 1.46 - 0.02,
                floor + 0.90,
                APPLE_Z + APPLE_RADIUS_M - 0.45,
            ),
            Vec3::new(
                APPLE_X + side * 1.46 + 0.02,
                floor + 1.65,
                APPLE_Z + APPLE_RADIUS_M - 0.33,
            ),
        );
    }
    // Metal top ring, eight radial glass/steel roof spokes, and central hub.
    prop_wall_arc(
        &mut metal,
        APPLE_X,
        APPLE_Z,
        APPLE_RADIUS_M + 0.10,
        0.0,
        TAU,
        top - 0.36,
        top,
        24,
        false,
    );
    prop_annulus(
        &mut metal,
        APPLE_X,
        APPLE_Z,
        APPLE_RADIUS_M - 0.18,
        APPLE_RADIUS_M + 0.16,
        top,
        24,
        true,
    );
    prop_annulus(
        &mut metal,
        APPLE_X,
        APPLE_Z,
        APPLE_RADIUS_M - 0.18,
        APPLE_RADIUS_M + 0.16,
        top - 0.36,
        24,
        false,
    );
    for k in 0..8 {
        let a = TAU * k as f32 / 8.0 + 0.12;
        let r_mid = (APPLE_RADIUS_M + 0.30) * 0.5;
        yaw_box(
            &mut metal,
            APPLE_X + a.cos() * r_mid,
            APPLE_Z + a.sin() * r_mid,
            top - 0.30,
            top - 0.20,
            0.05,
            APPLE_RADIUS_M - 0.30,
            a,
        );
    }
    prop_wall_arc(
        &mut metal,
        APPLE_X,
        APPLE_Z,
        0.34,
        0.0,
        TAU,
        top - 0.34,
        top,
        12,
        false,
    );
    prop_disc(&mut metal, APPLE_X, APPLE_Z, 0.34, top, 12, true);

    // v0.3.1 WS-P2C: structural rib frame + stepped roof crown. Two slim steel
    // transom rings tie the 24 vertical mullions together, and a raised crown
    // ring caps the glass cylinder without changing the glazing height.
    for frac in [1.0f32 / 3.0, 2.0 / 3.0] {
        let ty = floor + APPLE_GLASS_HEIGHT_M * frac;
        prop_wall_arc(
            &mut metal,
            APPLE_X,
            APPLE_Z,
            APPLE_RADIUS_M + 0.07,
            0.0,
            TAU,
            ty - 0.08,
            ty + 0.08,
            48,
            false,
        );
    }
    prop_wall_arc(
        &mut metal,
        APPLE_X,
        APPLE_Z,
        APPLE_RADIUS_M + 0.16,
        0.0,
        TAU,
        top + 0.04,
        top + 0.30,
        32,
        false,
    );
    prop_annulus(
        &mut metal,
        APPLE_X,
        APPLE_Z,
        APPLE_RADIUS_M - 0.10,
        APPLE_RADIUS_M + 0.22,
        top + 0.30,
        32,
        true,
    );
    prop_annulus(
        &mut metal,
        APPLE_X,
        APPLE_Z,
        APPLE_RADIUS_M - 0.10,
        APPLE_RADIUS_M + 0.16,
        top + 0.04,
        32,
        false,
    );

    // v0.3.1 WS-P2C: visible interior silhouette through the glass shell — a
    // timber mezzanine gallery ring with a glass balustrade above the floor,
    // and a ring of oak display tables on the ground floor.
    let mezz_y = floor + 6.80;
    prop_annulus(&mut oak, APPLE_X, APPLE_Z, 3.40, 6.90, mezz_y, 40, true);
    prop_annulus(
        &mut oak,
        APPLE_X,
        APPLE_Z,
        3.40,
        6.90,
        mezz_y - 0.22,
        40,
        false,
    );
    prop_wall_arc(
        &mut oak,
        APPLE_X,
        APPLE_Z,
        6.90,
        0.0,
        TAU,
        mezz_y - 0.22,
        mezz_y,
        40,
        false,
    );
    prop_wall_arc(
        &mut stair_glass,
        APPLE_X,
        APPLE_Z,
        3.42,
        0.0,
        TAU,
        mezz_y,
        mezz_y + 1.02,
        40,
        false,
    );
    prop_wall_arc(
        &mut metal,
        APPLE_X,
        APPLE_Z,
        3.42,
        0.0,
        TAU,
        mezz_y + 1.02,
        mezz_y + 1.08,
        40,
        false,
    );
    for k in 0..8 {
        let a = TAU * k as f32 / 8.0 + 0.2;
        let tx = APPLE_X + a.cos() * 5.75;
        let tz = APPLE_Z + a.sin() * 5.75;
        yaw_box(&mut oak, tx, tz, floor, floor + 0.86, 0.72, 0.38, a);
        yaw_box(
            &mut metal,
            tx,
            tz,
            floor + 0.86,
            floor + 0.91,
            0.50,
            0.22,
            a,
        );
    }
    // v0.3.1 WS-P3C: emissive ceiling light strips visible through the glass —
    // two concentric ring strips under the roof, eight radial blades, and an
    // under-mezzanine cove strip that washes the display floor.
    prop_annulus(
        &mut logo,
        APPLE_X,
        APPLE_Z,
        5.75,
        6.55,
        top - 0.52,
        40,
        false,
    );
    prop_annulus(
        &mut logo,
        APPLE_X,
        APPLE_Z,
        3.70,
        4.15,
        top - 0.52,
        32,
        false,
    );
    for k in 0..8 {
        let a = TAU * k as f32 / 8.0 + 0.12;
        let p0 = Vec3::new(
            APPLE_X + a.cos() * 3.65,
            top - 0.56,
            APPLE_Z + a.sin() * 3.65,
        );
        let p1 = Vec3::new(
            APPLE_X + a.cos() * 6.60,
            top - 0.56,
            APPLE_Z + a.sin() * 6.60,
        );
        prop_bar(&mut logo, p0, p1, 0.055, Vec3::Y);
    }
    prop_annulus(
        &mut logo,
        APPLE_X,
        APPLE_Z,
        3.68,
        6.62,
        mezz_y - 0.27,
        40,
        false,
    );
    // Slim dark trim rings framing the ceiling light strips.
    prop_annulus(
        &mut metal,
        APPLE_X,
        APPLE_Z,
        6.58,
        6.72,
        top - 0.50,
        40,
        false,
    );
    prop_annulus(
        &mut metal,
        APPLE_X,
        APPLE_Z,
        3.55,
        3.68,
        top - 0.50,
        32,
        false,
    );

    // -----------------------------------------------------------------------
    // Hero centerpiece: Glass Spiral Staircase (Photo 3!)
    // Central cylindrical glass core + 28 cantilevered frosted-glass treads +
    // stainless spider pins + curved glass balustrade + tubular handrail.
    // -----------------------------------------------------------------------
    let core_r: f32 = 1.55;
    let tread_r0: f32 = 1.58;
    let tread_r1: f32 = 3.92;
    prop_wall_arc(
        &mut stair_glass,
        APPLE_X,
        APPLE_Z,
        core_r,
        0.0,
        TAU,
        under_y,
        floor + 1.80,
        24,
        false,
    );
    // Stainless steel tension collars on the central glass shaft.
    for cy in [under_y + 0.08, under_y + 2.75, ceil_y, floor + 0.05] {
        prop_annulus(
            &mut metal,
            APPLE_X,
            APPLE_Z,
            core_r - 0.05,
            core_r + 0.06,
            cy,
            24,
            true,
        );
    }
    pub(super) const TREADS: usize = 28;
    let sweep = TAU * 0.90;
    // End the top tread directly in front of the +Z doorway entrance so a
    // player walking inside steps smoothly onto the glass spiral stairs.
    let a_start = entrance_a - 0.10 - sweep;
    let mut prev_rail: Option<Vec3> = None;
    for i in 0..TREADS {
        let t = i as f32 / (TREADS - 1) as f32;
        let a = a_start + t * sweep;
        let y = under_y + 0.18 + t * (floor - under_y - 0.20);
        let r_mid = (tread_r0 + tread_r1) * 0.5;
        let tx = APPLE_X + a.cos() * r_mid;
        let tz = APPLE_Z + a.sin() * r_mid;
        // Frosted laminated glass tread (0.09 m thick).
        yaw_box(
            &mut stair_glass,
            tx,
            tz,
            y - 0.045,
            y + 0.045,
            0.38,
            tread_r1 - tread_r0,
            a,
        );
        // Outer & inner stainless spider-pin brackets.
        for r_pin in [tread_r0 + 0.08, tread_r1 - 0.06] {
            yaw_box(
                &mut metal,
                APPLE_X + a.cos() * r_pin,
                APPLE_Z + a.sin() * r_pin,
                y - 0.055,
                y + 0.055,
                0.06,
                0.06,
                a,
            );
        }
        // Curved outer glass balustrade panel segment rising 1.05 m above tread.
        let panel_r = tread_r1 + 0.03;
        yaw_box(
            &mut stair_glass,
            APPLE_X + a.cos() * panel_r,
            APPLE_Z + a.sin() * panel_r,
            y,
            y + 1.04,
            0.40,
            0.03,
            a,
        );
        // Continuous curved stainless tubular handrail.
        let rail_pt = Vec3::new(
            APPLE_X + a.cos() * (panel_r + 0.06),
            y + 1.00,
            APPLE_Z + a.sin() * (panel_r + 0.06),
        );
        if let Some(prev) = prev_rail {
            prop_bar(&mut metal, prev, rail_pt, 0.028, Vec3::Y);
        }
        prev_rail = Some(rail_pt);
    }
    // Flat frosted-glass top landing bridging the well rim flush onto the top tread.
    let a_top = entrance_a - 0.10;
    let land_r0 = tread_r1 - 0.18;
    let land_r1 = well_r + 0.02;
    let landing_r = (land_r0 + land_r1) * 0.5;
    yaw_box(
        &mut stair_glass,
        APPLE_X + a_top.cos() * landing_r,
        APPLE_Z + a_top.sin() * landing_r,
        floor - 0.06,
        floor + 0.005,
        1.10,
        land_r1 - land_r0,
        a_top,
    );

    // -----------------------------------------------------------------------
    // Full Underground Flagship Store (Photo 2!): 28 x 22 m bright retail hall
    // with poured concrete floor, white oculus ceiling, 9 parallel linear LED
    // light strips, 4 silver columns, oak display tables with miniature devices,
    // and backlit perimeter gallery lightboxes.
    // -----------------------------------------------------------------------
    let (ux0, ux1) = (APPLE_X - 14.0, APPLE_X + 14.0);
    let (uz0, uz1) = (APPLE_Z - 11.0, APPLE_Z + 11.0);
    // Light-grey poured concrete floor.
    monument_quad(
        &mut under_wall,
        [
            Vec3::new(ux0, under_y, uz0),
            Vec3::new(ux1, under_y, uz0),
            Vec3::new(ux1, under_y, uz1),
            Vec3::new(ux0, under_y, uz1),
        ],
        Vec3::Y,
    );
    // Four perimeter walls (inward facing). East wall (`ux1`) leaves a wide
    // underground mall portal (`z = PIT_STAIR_Z0..PIT_STAIR_Z1`, height 3.8 m)
    // connecting straight into the GuoTai Mall concourse!
    monument_quad(
        &mut under_wall,
        [
            Vec3::new(ux0, under_y, uz0),
            Vec3::new(ux0, ceil_y, uz0),
            Vec3::new(ux1, ceil_y, uz0),
            Vec3::new(ux1, under_y, uz0),
        ],
        Vec3::Z,
    );
    monument_quad(
        &mut under_wall,
        [
            Vec3::new(ux1, under_y, uz1),
            Vec3::new(ux1, ceil_y, uz1),
            Vec3::new(ux0, ceil_y, uz1),
            Vec3::new(ux0, under_y, uz1),
        ],
        Vec3::NEG_Z,
    );
    monument_quad(
        &mut under_wall,
        [
            Vec3::new(ux0, under_y, uz1),
            Vec3::new(ux0, ceil_y, uz1),
            Vec3::new(ux0, ceil_y, uz0),
            Vec3::new(ux0, under_y, uz0),
        ],
        Vec3::X,
    );
    let portal_z0 = PIT_STAIR_Z0;
    let portal_z1 = PIT_STAIR_Z1;
    let portal_top = under_y + 3.80;
    monument_quad(
        &mut under_wall,
        [
            Vec3::new(ux1, under_y, uz0),
            Vec3::new(ux1, ceil_y, uz0),
            Vec3::new(ux1, ceil_y, portal_z0),
            Vec3::new(ux1, under_y, portal_z0),
        ],
        Vec3::NEG_X,
    );
    monument_quad(
        &mut under_wall,
        [
            Vec3::new(ux1, under_y, portal_z1),
            Vec3::new(ux1, ceil_y, portal_z1),
            Vec3::new(ux1, ceil_y, uz1),
            Vec3::new(ux1, under_y, uz1),
        ],
        Vec3::NEG_X,
    );
    monument_quad(
        &mut under_wall,
        [
            Vec3::new(ux1, portal_top, portal_z0),
            Vec3::new(ux1, ceil_y, portal_z0),
            Vec3::new(ux1, ceil_y, portal_z1),
            Vec3::new(ux1, portal_top, portal_z1),
        ],
        Vec3::NEG_X,
    );
    // Stainless portal frame around the underground GuoTai Mall connection.
    axis_box(
        &mut metal,
        Vec3::new(ux1 - 0.14, under_y, portal_z0 - 0.12),
        Vec3::new(ux1 + 0.14, portal_top + 0.12, portal_z0 + 0.08),
    );
    axis_box(
        &mut metal,
        Vec3::new(ux1 - 0.14, under_y, portal_z1 - 0.08),
        Vec3::new(ux1 + 0.14, portal_top + 0.12, portal_z1 + 0.12),
    );
    axis_box(
        &mut metal,
        Vec3::new(ux1 - 0.14, portal_top - 0.06, portal_z0 - 0.12),
        Vec3::new(ux1 + 0.14, portal_top + 0.14, portal_z1 + 0.12),
    );
    // Stepped bright white ceiling oculus around the spiral stairwell.
    prop_annulus(
        &mut ceiling,
        APPLE_X,
        APPLE_Z,
        well_r,
        15.0,
        ceil_y,
        48,
        false,
    );
    prop_annulus(
        &mut metal,
        APPLE_X,
        APPLE_Z,
        well_r + 0.08,
        well_r + 0.65,
        ceil_y - 0.08,
        40,
        false,
    );
    // Nine parallel continuous linear recessed white LED ceiling light strips!
    for idx in -4..=4 {
        let lz = APPLE_Z + idx as f32 * 2.35;
        if (lz - APPLE_Z).abs() < well_r + 0.25 {
            // Split left and right around the circular stairwell oculus.
            axis_box(
                &mut logo,
                Vec3::new(ux0 + 0.6, ceil_y - 0.06, lz - 0.08),
                Vec3::new(APPLE_X - well_r - 0.4, ceil_y - 0.01, lz + 0.08),
            );
            axis_box(
                &mut logo,
                Vec3::new(APPLE_X + well_r + 0.4, ceil_y - 0.06, lz - 0.08),
                Vec3::new(ux1 - 0.6, ceil_y - 0.01, lz + 0.08),
            );
        } else {
            axis_box(
                &mut logo,
                Vec3::new(ux0 + 0.6, ceil_y - 0.06, lz - 0.08),
                Vec3::new(ux1 - 0.6, ceil_y - 0.01, lz + 0.08),
            );
        }
    }
    // Backlit horizontal gallery lightboxes along north and west walls (east wall
    // stays open for the wide underground GuoTai Mall concourse portal!).
    axis_box(
        &mut logo,
        Vec3::new(ux0 + 3.0, under_y + 1.85, uz0 + 0.08),
        Vec3::new(ux1 - 3.0, under_y + 2.95, uz0 + 0.16),
    );
    axis_box(
        &mut logo,
        Vec3::new(ux0 + 0.08, under_y + 1.85, uz0 + 3.0),
        Vec3::new(ux0 + 0.16, under_y + 2.95, uz1 - 3.0),
    );
    // Four brushed-silver cylindrical structural columns flanking the sales floor
    // (positioned cleanly outside the oak display table grid so nothing clips).
    for &(cx, cz) in &[(-10.8f32, -4.8f32), (10.8, -4.8), (-10.8, 4.8), (10.8, 4.8)] {
        oct_frustum(
            &mut metal,
            APPLE_X + cx,
            APPLE_Z + cz,
            0.42,
            0.42,
            under_y,
            ceil_y,
        );
    }
    // Two rows of light warm-oak display tables with miniature glowing devices.
    for row_z in [-6.8f32, 6.2] {
        for col_x in [-7.5f32, 0.0, 7.5] {
            let tx = APPLE_X + col_x;
            let tz = APPLE_Z + row_z;
            // Tabletop slab.
            axis_box(
                &mut oak,
                Vec3::new(tx - 1.7, under_y + 0.80, tz - 0.55),
                Vec3::new(tx + 1.7, under_y + 0.90, tz + 0.55),
            );
            // Four square oak legs.
            for &(lx, lz) in &[
                (-1.58f32, -0.43f32),
                (1.58, -0.43),
                (-1.58, 0.43),
                (1.58, 0.43),
            ] {
                axis_box(
                    &mut oak,
                    Vec3::new(tx + lx - 0.08, under_y, tz + lz - 0.08),
                    Vec3::new(tx + lx + 0.08, under_y + 0.80, tz + lz + 0.08),
                );
            }
            // Three upright miniature display screens (iPhone/iPad/MacBook silhouettes).
            for dx in [-1.05f32, 0.0, 1.05] {
                axis_box(
                    &mut metal,
                    Vec3::new(tx + dx - 0.16, under_y + 0.90, tz - 0.04),
                    Vec3::new(tx + dx + 0.16, under_y + 1.12, tz + 0.04),
                );
                axis_box(
                    &mut logo,
                    Vec3::new(tx + dx - 0.13, under_y + 0.93, tz + 0.04),
                    Vec3::new(tx + dx + 0.13, under_y + 1.09, tz + 0.055),
                );
            }
        }
    }

    // Suspended white Apple logo on the upper level, facing the plaza (+Z).
    let logo_centre = Vec3::new(APPLE_X, floor + 9.70, APPLE_Z + 2.0);
    let (sx, sy) = (2.30f32, 2.15f32);
    let at = |x: f32, y: f32| {
        Vec3::new(
            logo_centre.x + x * sx,
            logo_centre.y + y * sy,
            logo_centre.z,
        )
    };
    let centroid = at(0.0, 0.0);
    for k in 0..APPLE_LOGO_OUTLINE.len() {
        let a = APPLE_LOGO_OUTLINE[k];
        let b = APPLE_LOGO_OUTLINE[(k + 1) % APPLE_LOGO_OUTLINE.len()];
        prop_tri(&mut logo, [centroid, at(a.0, a.1), at(b.0, b.1)], Vec3::Z);
    }
    let leaf_centre = (0.28f32, 0.92f32);
    let (lr_x, lr_y, tilt) = (0.38f32, 0.16f32, 0.62f32);
    let leaf: [Vec3; 8] = std::array::from_fn(|k| {
        let a = TAU * k as f32 / 8.0;
        let (s, c) = a.sin_cos();
        let x = leaf_centre.0 + c * lr_x * tilt.cos() - s * lr_y * tilt.sin();
        let y = leaf_centre.1 + c * lr_x * tilt.sin() + s * lr_y * tilt.cos();
        at(x, y)
    });
    let leaf_mid = at(leaf_centre.0, leaf_centre.1);
    for k in 0..8 {
        prop_tri(&mut logo, [leaf_mid, leaf[k], leaf[(k + 1) % 8]], Vec3::Z);
    }
    axis_box(
        &mut metal,
        Vec3::new(APPLE_X - 0.03, floor + 11.9, APPLE_Z + 1.97),
        Vec3::new(APPLE_X + 0.03, top - 0.30, APPLE_Z + 2.03),
    );

    for part in [
        &mut stone,
        &mut glass,
        &mut stair_glass,
        &mut metal,
        &mut oak,
        &mut under_wall,
        &mut ceiling,
        &mut logo,
    ] {
        repair_winding(part);
    }
    reproject_uvs(&mut stone, 1.2);
    reproject_uvs(&mut glass, 3.0);
    reproject_uvs(&mut stair_glass, 1.4);
    reproject_uvs(&mut metal, 1.0);
    reproject_uvs(&mut oak, 1.2);
    reproject_uvs(&mut under_wall, 3.0);
    reproject_uvs(&mut ceiling, 2.0);
    reproject_uvs(&mut logo, 2.0);

    vec![
        // v0.3.1 WS-P0F: the stepped platform treads, risers and landing deck
        // bind the honed `granite_slabs` ground set (1.2 m slabs, 2.4 m tile).
        PropMesh::textured(
            stone,
            archetypes::GROUND_GRANITE_SLABS,
            0.64,
            0.0,
            Vec3::new(0.46, 0.48, 0.50),
            false,
        ),
        PropMesh::textured(
            glass,
            "cq_apple_glass",
            0.06,
            0.10,
            Vec3::new(0.76, 0.90, 0.92),
            true,
        ),
        PropMesh::textured(
            stair_glass,
            "cq_apple_glass",
            0.08,
            0.12,
            Vec3::new(0.84, 1.06, 1.12),
            true,
        ),
        PropMesh::textured(
            metal,
            "cq_apple_metal",
            0.24,
            0.92,
            Vec3::splat(1.16),
            false,
        ),
        PropMesh::textured(
            oak,
            "cq_monument_stone",
            0.66,
            0.0,
            Vec3::new(1.15, 0.88, 0.62),
            false,
        ),
        PropMesh::textured(
            under_wall,
            "cq_monument_stone",
            0.52,
            0.0,
            Vec3::new(0.92, 0.94, 0.96),
            false,
        ),
        // Soft light-grey ceiling so the 9 linear LED strips pop crisply.
        PropMesh::textured(
            ceiling,
            "cq_lamp_enamel",
            0.38,
            0.0,
            Vec3::new(0.98, 1.00, 1.03),
            false,
        ),
        PropMesh::textured(logo, "cq_lamp_enamel", 0.35, 0.0, Vec3::splat(2.10), false),
    ]
}

/// The sunken 国泰 court: 30 x 30 m, 6 m below the deck, with a granite
/// stair on its east edge and a glass-and-steel balustrade around the opening.
pub(super) fn sunken_court(deck: f32) -> Vec<PropMesh> {
    let pit_floor = deck - PIT_DEPTH_M;
    let mut paving = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut walls = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut rail_glass = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut rail_metal = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };

    // Emit the sunken court floor as a 64-segment ray-cast ring from the
    // Apple Store open circular stairwell well (`APPLE_WELL_R_M`) out to the
    // exact `[PIT_X0..PIT_X1] x [PIT_Z0..PIT_Z1]` court boundary, so the floor
    // Emit the GuoTai Mall stairwell pit floor + three solid retaining walls.
    // The west wall leaves a wide underground portal (`z = PIT_STAIR_Z0..PIT_STAIR_Z1`)
    // connecting straight into the east wall of the underground Apple Store!
    prop_quad(
        &mut paving,
        [
            Vec3::new(PIT_X0, pit_floor, PIT_Z0),
            Vec3::new(PIT_X1, pit_floor, PIT_Z0),
            Vec3::new(PIT_X1, pit_floor, PIT_Z1),
            Vec3::new(PIT_X0, pit_floor, PIT_Z1),
        ],
        Vec3::Y,
    );
    prop_quad(
        &mut walls,
        [
            Vec3::new(PIT_X0, pit_floor, PIT_Z0),
            Vec3::new(PIT_X1, pit_floor, PIT_Z0),
            Vec3::new(PIT_X1, deck, PIT_Z0),
            Vec3::new(PIT_X0, deck, PIT_Z0),
        ],
        Vec3::Z,
    );
    prop_quad(
        &mut walls,
        [
            Vec3::new(PIT_X1, pit_floor, PIT_Z1),
            Vec3::new(PIT_X0, pit_floor, PIT_Z1),
            Vec3::new(PIT_X0, deck, PIT_Z1),
            Vec3::new(PIT_X1, deck, PIT_Z1),
        ],
        Vec3::NEG_Z,
    );
    prop_quad(
        &mut walls,
        [
            Vec3::new(PIT_X1, pit_floor, PIT_Z0),
            Vec3::new(PIT_X1, pit_floor, PIT_Z1),
            Vec3::new(PIT_X1, deck, PIT_Z1),
            Vec3::new(PIT_X1, deck, PIT_Z0),
        ],
        Vec3::NEG_X,
    );
    // West retaining wall framing the underground portal into Apple Store.
    prop_quad(
        &mut walls,
        [
            Vec3::new(PIT_X0, pit_floor, PIT_Z1),
            Vec3::new(PIT_X0, pit_floor, PIT_STAIR_Z1),
            Vec3::new(PIT_X0, deck, PIT_STAIR_Z1),
            Vec3::new(PIT_X0, deck, PIT_Z1),
        ],
        Vec3::X,
    );
    prop_quad(
        &mut walls,
        [
            Vec3::new(PIT_X0, pit_floor, PIT_STAIR_Z0),
            Vec3::new(PIT_X0, pit_floor, PIT_Z0),
            Vec3::new(PIT_X0, deck, PIT_Z0),
            Vec3::new(PIT_X0, deck, PIT_STAIR_Z0),
        ],
        Vec3::X,
    );

    // Balustrade: glass infill, steel handrail and posts, broken at the stair.
    let handrail = |glass: &mut CpuMesh, metal: &mut CpuMesh, a: Vec3, b: Vec3| {
        let length = (b - a).length();
        let dir = (b - a) / length.max(0.01);
        let up = Vec3::Y;
        let base = deck + 0.06;
        let top = deck + 1.12;
        prop_quad(
            glass,
            [a, b, b + up * (top - base), a + up * (top - base)],
            Vec3::new(-dir.z, 0.0, dir.x),
        );
        prop_quad(
            metal,
            [
                Vec3::new(a.x, top, a.z) - Vec3::new(dir.z, 0.0, -dir.x) * 0.035,
                Vec3::new(b.x, top, b.z) - Vec3::new(dir.z, 0.0, -dir.x) * 0.035,
                Vec3::new(b.x, top + 0.07, b.z) + Vec3::new(dir.z, 0.0, -dir.x) * 0.035,
                Vec3::new(a.x, top + 0.07, a.z) + Vec3::new(dir.z, 0.0, -dir.x) * 0.035,
            ],
            Vec3::Y,
        );
        let posts = (length / 2.4).ceil() as usize;
        for k in 0..=posts {
            let t = k as f32 / posts.max(1) as f32;
            let p = a.lerp(b, t);
            axis_box(
                metal,
                Vec3::new(p.x - 0.04, base, p.z - 0.04),
                Vec3::new(p.x + 0.04, top + 0.07, p.z + 0.04),
            );
        }
    };
    // Underground GuoTai Mall (国泰广场) subway-style entrance pavilion standing
    // right beside the above-ground Apple Store on its east flank (Photo 1 & 2).
    let mut bronze = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut amber_glass = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut red_glass = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut sign_glow = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };

    // Subway-style granite stair descending from the +Z front entrance down
    // northward into the underground concourse (y: deck -> pit_floor), shifted
    // onto the east half of the pavilion (`stair_x0..PIT_X1 - 0.4`) so a flat
    // 4.4 m wide underground landing stays 100% open right in front of the
    // Apple Store east-wall portal!
    let stair_x0 = PIT_X0 + 4.8;
    let steps = 16usize;
    let dz = (PIT_Z1 - PIT_Z0 - 2.6) / steps as f32;
    let dy = PIT_DEPTH_M / steps as f32;
    for i in 0..steps {
        let z_front = PIT_Z1 - dz * i as f32;
        let z_back = z_front - dz;
        let top = deck - dy * i as f32;
        axis_box(
            &mut paving,
            Vec3::new(stair_x0, pit_floor, z_back),
            Vec3::new(PIT_X1 - 0.4, top, z_front),
        );
        axis_box(
            &mut sign_glow,
            Vec3::new(stair_x0 + 0.15, top - 0.02, z_front - 0.08),
            Vec3::new(PIT_X1 - 0.55, top + 0.015, z_front + 0.01),
        );
    }
    // Warm recessed bottom landing threshold bar guiding into the Apple portal.
    axis_box(
        &mut sign_glow,
        Vec3::new(PIT_X0 + 0.55, pit_floor + 0.005, PIT_Z0 + 1.05),
        Vec3::new(PIT_X1 - 0.55, pit_floor + 0.035, PIT_Z0 + 1.22),
    );

    // Dark bronze flat-roofed pavilion shell (Photo 2!) framing the glowing
    // amber/red backlit mosaic glass facade facing +Z toward the plaza.
    let roof_y = deck + 3.65;
    let fascia_top = deck + 4.35;
    axis_box(
        &mut bronze,
        Vec3::new(PIT_X0 - 0.70, roof_y, PIT_Z0 - 0.60),
        Vec3::new(PIT_X1 + 0.90, fascia_top, PIT_Z1 + 1.15),
    );
    // Narrow brushed-metal drip cap & lower soffit return lip so the bronze
    // canopy catches a crisp sky highlight instead of reading as a black bar.
    axis_box(
        &mut rail_metal,
        Vec3::new(PIT_X0 - 0.74, fascia_top - 0.07, PIT_Z0 - 0.64),
        Vec3::new(PIT_X1 + 0.94, fascia_top + 0.04, PIT_Z1 + 1.21),
    );
    axis_box(
        &mut rail_metal,
        Vec3::new(PIT_X0 - 0.72, roof_y - 0.04, PIT_Z1 + 1.08),
        Vec3::new(PIT_X1 + 0.92, roof_y + 0.05, PIT_Z1 + 1.19),
    );
    // Warm recessed downlight strip under the canopy soffit edge.
    for k in 0..7 {
        let lx = PIT_X0 + 0.8 + k as f32 * 1.75;
        axis_box(
            &mut sign_glow,
            Vec3::new(lx - 0.14, roof_y - 0.04, PIT_Z1 + 0.32),
            Vec3::new(lx + 0.14, roof_y + 0.01, PIT_Z1 + 0.54),
        );
    }
    // Low west cheek wall near the Apple Store steps so the descending subway
    // stairs & glowing amber mosaic wall read clearly from the Apple Store side.
    axis_box(
        &mut bronze,
        Vec3::new(PIT_X0 - 0.45, deck, PIT_Z0 - 0.40),
        Vec3::new(PIT_X0 + 0.30, roof_y, PIT_Z0 + 3.2),
    );
    axis_box(
        &mut bronze,
        Vec3::new(PIT_X1 - 0.35, deck, PIT_Z0 - 0.40),
        Vec3::new(PIT_X1 + 0.50, roof_y, PIT_Z1 + 0.40),
    );
    axis_box(
        &mut bronze,
        Vec3::new(PIT_X0 - 0.50, deck, PIT_Z0 - 0.50),
        Vec3::new(PIT_X1 + 0.50, roof_y, PIT_Z0 + 0.45),
    );

    // Iconic glowing AMBER-YELLOW & CRIMSON-RED stained-glass mosaic facade
    // visible down the subway entrance stairs + right-hand crimson entry wing.
    let mosaic_cols = 10usize;
    let mosaic_rows = 6usize;
    let mx0 = PIT_X0 + 0.45;
    let mx1 = PIT_X1 - 0.45;
    let mw = (mx1 - mx0) / mosaic_cols as f32;
    let mh = (roof_y - (pit_floor + 0.25)) / mosaic_rows as f32;
    for r in 0..mosaic_rows {
        for c in 0..mosaic_cols {
            let x0 = mx0 + c as f32 * mw + 0.04;
            let x1 = x0 + mw - 0.08;
            let y0 = pit_floor + 0.25 + r as f32 * mh + 0.04;
            let y1 = y0 + mh - 0.08;
            let is_red =
                (c >= 6 && (r + c) % 3 == 0) || (c == 7 && r % 2 == 1) || (c == 8 && r == 4);
            let target = if is_red {
                &mut red_glass
            } else {
                &mut amber_glass
            };
            axis_box(
                target,
                Vec3::new(x0, y0, PIT_Z0 + 0.48),
                Vec3::new(x1, y1, PIT_Z0 + 0.60),
            );
        }
    }
    for r in 0..5 {
        for c in 0..3 {
            let x0 = PIT_X1 - 3.6 + c as f32 * 1.05;
            let x1 = x0 + 0.96;
            let y0 = deck + 0.08 + r as f32 * 0.68;
            let y1 = y0 + 0.60;
            let is_red = (r + c) % 2 == 0;
            let target = if is_red {
                &mut red_glass
            } else {
                &mut amber_glass
            };
            axis_box(
                target,
                Vec3::new(x0, y0, PIT_Z1 - 0.16),
                Vec3::new(x1, y1, PIT_Z1 - 0.04),
            );
        }
    }
    // Dark-bronze vertical mullions framing the glowing mosaic glass back wall
    // (kept off the open front stair threshold so walking down is unobstructed).
    for k in 0..=4 {
        let mx = PIT_X0 + 0.45 + k as f32 * ((PIT_X1 - PIT_X0 - 0.90) / 4.0);
        axis_box(
            &mut bronze,
            Vec3::new(mx - 0.08, pit_floor, PIT_Z0 + 0.42),
            Vec3::new(mx + 0.08, roof_y, PIT_Z0 + 0.68),
        );
    }

    // Illuminated `✿` 6-petal flower emblem + sleek neon-tube strokes for
    // `国 泰 广 场` mounted cleanly above the dark-bronze pavilion fascia.
    let sign_y = fascia_top + 0.72;
    let flower_x = PIT_X0 + 2.0;
    let flower_z = PIT_Z1 + 0.88;
    let stroke = |m: &mut CpuMesh, x0: f32, y0: f32, x1: f32, y1: f32| {
        prop_bar(
            m,
            Vec3::new(x0, y0, flower_z),
            Vec3::new(x1, y1, flower_z),
            0.042,
            Vec3::Z,
        );
    };
    for k in 0..6 {
        let a = std::f32::consts::TAU * k as f32 / 6.0;
        let a2 = std::f32::consts::TAU * (k + 1) as f32 / 6.0;
        stroke(
            &mut sign_glow,
            flower_x + a.cos() * 0.44,
            sign_y + a.sin() * 0.44,
            flower_x + a2.cos() * 0.44,
            sign_y + a2.sin() * 0.44,
        );
    }
    // `国` (box + 玉)
    let gx = PIT_X0 + 4.1;
    stroke(
        &mut sign_glow,
        gx - 0.46,
        sign_y - 0.46,
        gx + 0.46,
        sign_y - 0.46,
    );
    stroke(
        &mut sign_glow,
        gx - 0.46,
        sign_y + 0.46,
        gx + 0.46,
        sign_y + 0.46,
    );
    stroke(
        &mut sign_glow,
        gx - 0.46,
        sign_y - 0.46,
        gx - 0.46,
        sign_y + 0.46,
    );
    stroke(
        &mut sign_glow,
        gx + 0.46,
        sign_y - 0.46,
        gx + 0.46,
        sign_y + 0.46,
    );
    stroke(
        &mut sign_glow,
        gx - 0.24,
        sign_y + 0.20,
        gx + 0.24,
        sign_y + 0.20,
    );
    stroke(&mut sign_glow, gx - 0.20, sign_y, gx + 0.20, sign_y);
    stroke(
        &mut sign_glow,
        gx - 0.28,
        sign_y - 0.22,
        gx + 0.28,
        sign_y - 0.22,
    );
    stroke(&mut sign_glow, gx, sign_y - 0.22, gx, sign_y + 0.20);
    // `泰`
    let tx = PIT_X0 + 6.0;
    stroke(
        &mut sign_glow,
        tx - 0.36,
        sign_y + 0.38,
        tx + 0.36,
        sign_y + 0.38,
    );
    stroke(
        &mut sign_glow,
        tx - 0.32,
        sign_y + 0.20,
        tx + 0.32,
        sign_y + 0.20,
    );
    stroke(
        &mut sign_glow,
        tx - 0.48,
        sign_y + 0.02,
        tx + 0.48,
        sign_y + 0.02,
    );
    stroke(&mut sign_glow, tx, sign_y + 0.48, tx - 0.44, sign_y - 0.14);
    stroke(&mut sign_glow, tx, sign_y + 0.48, tx + 0.44, sign_y - 0.14);
    stroke(&mut sign_glow, tx, sign_y - 0.02, tx, sign_y - 0.48);
    stroke(
        &mut sign_glow,
        tx - 0.36,
        sign_y - 0.24,
        tx - 0.08,
        sign_y - 0.42,
    );
    stroke(
        &mut sign_glow,
        tx + 0.36,
        sign_y - 0.24,
        tx + 0.08,
        sign_y - 0.42,
    );
    // `广`
    let ax = PIT_X0 + 7.9;
    stroke(&mut sign_glow, ax, sign_y + 0.48, ax, sign_y + 0.34);
    stroke(
        &mut sign_glow,
        ax - 0.42,
        sign_y + 0.32,
        ax + 0.48,
        sign_y + 0.32,
    );
    stroke(
        &mut sign_glow,
        ax - 0.38,
        sign_y + 0.32,
        ax - 0.44,
        sign_y - 0.46,
    );
    // `场`
    let cx = PIT_X0 + 9.8;
    stroke(
        &mut sign_glow,
        cx - 0.48,
        sign_y + 0.10,
        cx - 0.12,
        sign_y + 0.10,
    );
    stroke(
        &mut sign_glow,
        cx - 0.30,
        sign_y + 0.44,
        cx - 0.30,
        sign_y - 0.30,
    );
    stroke(
        &mut sign_glow,
        cx - 0.48,
        sign_y - 0.34,
        cx - 0.08,
        sign_y - 0.16,
    );
    stroke(
        &mut sign_glow,
        cx + 0.02,
        sign_y + 0.36,
        cx + 0.44,
        sign_y + 0.36,
    );
    stroke(
        &mut sign_glow,
        cx + 0.44,
        sign_y + 0.36,
        cx + 0.02,
        sign_y + 0.06,
    );
    stroke(
        &mut sign_glow,
        cx - 0.02,
        sign_y + 0.06,
        cx + 0.48,
        sign_y + 0.06,
    );
    stroke(
        &mut sign_glow,
        cx + 0.48,
        sign_y + 0.06,
        cx + 0.34,
        sign_y - 0.46,
    );
    stroke(
        &mut sign_glow,
        cx + 0.18,
        sign_y + 0.06,
        cx - 0.04,
        sign_y - 0.42,
    );

    // Underground concourse floor extending west straight into Apple Store's
    // east-wall underground portal (`APPLE_X + 13.8`).
    let conn_x0 = APPLE_X + 13.8;
    prop_quad(
        &mut paving,
        [
            Vec3::new(conn_x0, pit_floor, PIT_Z0),
            Vec3::new(PIT_X1, pit_floor, PIT_Z0),
            Vec3::new(PIT_X1, pit_floor, PIT_Z1),
            Vec3::new(conn_x0, pit_floor, PIT_Z1),
        ],
        Vec3::Y,
    );

    let inset = 0.12;
    handrail(
        &mut rail_glass,
        &mut rail_metal,
        Vec3::new(PIT_X0, deck + 0.06, PIT_Z0 + inset),
        Vec3::new(PIT_X1, deck + 0.06, PIT_Z0 + inset),
    );
    handrail(
        &mut rail_glass,
        &mut rail_metal,
        Vec3::new(PIT_X0 + inset, deck + 0.06, PIT_Z0),
        Vec3::new(PIT_X0 + inset, deck + 0.06, PIT_Z1),
    );
    handrail(
        &mut rail_glass,
        &mut rail_metal,
        Vec3::new(PIT_X1 - inset, deck + 0.06, PIT_Z0),
        Vec3::new(PIT_X1 - inset, deck + 0.06, PIT_Z1),
    );

    for part in [
        &mut paving,
        &mut walls,
        &mut bronze,
        &mut amber_glass,
        &mut red_glass,
        &mut sign_glow,
        &mut rail_glass,
        &mut rail_metal,
    ] {
        repair_winding(part);
    }
    reproject_uvs(&mut paving, 1.6);
    reproject_uvs(&mut walls, 2.0);
    reproject_uvs(&mut bronze, 2.0);
    reproject_uvs(&mut amber_glass, 1.5);
    reproject_uvs(&mut red_glass, 1.5);
    reproject_uvs(&mut sign_glow, 1.5);
    reproject_uvs(&mut rail_glass, 2.0);
    reproject_uvs(&mut rail_metal, 1.0);

    vec![
        // v0.3.1 WS-P0F: the sunken 国泰 court floor and subway steps bind the
        // `concrete_pavers` ground set (0.4 x 0.2 m units, 1.6 m tile); the
        // vertical retaining walls keep the legacy per-face granite.
        PropMesh::textured(
            paving,
            archetypes::GROUND_CONCRETE_PAVERS,
            0.78,
            0.0,
            Vec3::new(0.60, 0.59, 0.56),
            false,
        ),
        PropMesh::textured(
            walls,
            "cq_plaza_granite",
            0.74,
            0.0,
            Vec3::new(0.60, 0.59, 0.56),
            false,
        ),
        PropMesh::textured(
            bronze,
            "cq_apple_metal",
            0.40,
            0.68,
            Vec3::new(0.24, 0.16, 0.12),
            false,
        ),
        // v0.2.20: backlit mosaic glass keeps its warm amber/red hue without
        // exceeding the emissive threshold at noon (reads as glass, not a lamp).
        PropMesh::textured(
            amber_glass,
            "cq_lamp_enamel",
            0.26,
            0.0,
            Vec3::new(0.62, 0.40, 0.14),
            false,
        ),
        PropMesh::textured(
            red_glass,
            "cq_lamp_enamel",
            0.26,
            0.0,
            Vec3::new(0.58, 0.16, 0.12),
            false,
        ),
        PropMesh::textured(
            sign_glow,
            "cq_lamp_enamel",
            0.24,
            0.0,
            Vec3::new(2.05, 1.55, 1.02),
            false,
        ),
        PropMesh::textured(
            rail_glass,
            "cq_apple_glass",
            0.08,
            0.10,
            Vec3::splat(1.15),
            true,
        )
        .no_shadow(),
        PropMesh::textured(
            rail_metal,
            "cq_apple_metal",
            0.30,
            0.90,
            Vec3::splat(1.15),
            false,
        ),
    ]
}

// ---------------------------------------------------------------------------
// 石板铺装 — large stone-slab paving
// ---------------------------------------------------------------------------

/// Slab module: 2.2 m along the paving grid's `u` axis and 1.4 m along `v`,
/// laid in a running bond 30 degrees off the slice axes so the courses follow
/// the street cross instead of the map grid.
pub const PAVING_SLAB_U_M: f32 = 1.05;
/// Slab module width along the paving grid's `v` axis (square granite grid, Photo 2).
pub const PAVING_SLAB_V_M: f32 = 1.05;
/// Joint gap between slabs. The plaza deck plate is the joint bed, so the lines
/// read as recessed shadows instead of a painted grid.
pub const PAVING_JOINT_M: f32 = 0.032;
/// Slab top above the plaza deck. The player still walks on the deck plate, so
/// this is the lip of real stone rather than a second floor.
pub(super) const PAVING_LIFT_M: f32 = 0.018;
/// Bold dark charcoal-slate concentric square band every 10 courses (Photo 2).
pub(super) const PAVING_BAND_EVERY: i32 = 10;
