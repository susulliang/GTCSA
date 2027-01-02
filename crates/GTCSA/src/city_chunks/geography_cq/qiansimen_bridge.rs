//! 千厮门嘉陵江大桥 (Qiansimen Jialing River Bridge) — iconic single-pylon,
//! single-cable-plane double-deck steel truss landmark beside Hongyadong.
//!
//! Aligns exactly with the published `s:w345984427:0` deck ribbon in
//! `streets_v012.json`:
//! * South abutment: `(639.916, 22.00, 94.844)` (`s = 0.0 m`)
//! * River-road crossing (嘉陵江滨江路): `(627.086, 22.00, 61.680)` (`s = 35.5 m`)
//! * North clipped edge (toward Jiangbeizui): `(452.261, 22.00, -384.000)` (`s = 514.3 m`)
//!
//! Real-world proportions (scaled to fit the city skyline beside Hongyadong):
//! * Single sculpted "weaving shuttle" (*Sky Shuttle*) A-frame pylon rising
//!   from a cutwater river caisson (`y = -6.0 m`) to `y = 150.0 m` (`128 m`
//!   above the upper road deck), bowing outward around the double-deck truss.
//! * Double-deck steel Warren truss (`y = 14.2 .. 22.0 m`) carrying the upper
//!   4-lane carriageway and the lower CRT Line 6 rail deck.
//! * Single central plane of harp/fan stay cables anchored from the pylon
//!   upper shaft (`y = 66 .. 128 m`) down to the deck median spine.
//! * Warm amber-gold & white architectural night lighting harmonizing with
//!   Hongyadong's glowing stilted houses (HDR `min > 1.4` so daylight dims
//!   automatically via the scene emissive ramp), plus a red apex beacon.

use super::*;

/// South abutment of the bridge deck (`s = 0.0 m`).
pub(super) const BRIDGE_SOUTH_ABUTMENT: Vec2 = Vec2::new(639.916, 94.844);
/// North clipped end of the bridge deck (`s = 514.3 m`).
pub(super) const BRIDGE_NORTH_END: Vec2 = Vec2::new(452.261, -384.0);
/// Upper road deck elevation (river datum = ASL 190.0 - 168.0).
pub(super) const BRIDGE_DECK_Y: f32 = 22.00;
/// Lower CRT Line 6 rail deck elevation.
pub(super) const BRIDGE_RAIL_Y: f32 = 14.20;
/// Half-width of the double-deck steel truss.
pub(super) const BRIDGE_HALF_W: f32 = 7.40;
/// Station along the bridge centerline for the single iconic shuttle pylon.
/// `s = 140 m` places it over the Jialing River ~105 m north of Jiabin Rd,
/// framed directly beside Hongyadong from the riverfront.
pub(super) const PYLON_STATION_M: f32 = 140.0;
/// Bottom of the river caisson foundations (well below river surface).
pub(super) const PIER_FOOTING_Y: f32 = -6.0;
/// Apex height of the single shuttle pylon (128 m above upper road deck).
pub(super) const PYLON_APEX_Y: f32 = 150.0;
/// Clear span bay spacing for the steel Warren truss.
const TRUSS_BAY_M: f32 = 12.0;

/// Horizontal `(dir, side, length)` frame pointing south -> north along deck.
fn bridge_frame() -> (Vec2, Vec2, f32) {
    let delta = BRIDGE_NORTH_END - BRIDGE_SOUTH_ABUTMENT;
    let len = delta.length();
    let dir = delta / len;
    let side = Vec2::new(-dir.y, dir.x);
    (dir, side, len)
}

/// World point at `(station s, lateral offset r, height y)`.
fn bridge_pt(s: f32, r: f32, y: f32) -> Vec3 {
    let (dir, side, _) = bridge_frame();
    let xz = BRIDGE_SOUTH_ABUTMENT + dir * s + side * r;
    Vec3::new(xz.x, y, xz.y)
}

/// Emit an oriented rectangular beam connecting `a` to `b` with half-widths
/// `(hw, hh)` perpendicular to the beam axis.
fn push_beam(out: &mut CpuMesh, a: Vec3, b: Vec3, hw: f32, hh: f32) {
    let delta = b - a;
    let len = delta.length();
    if len < 1e-3 {
        return;
    }
    let fwd = delta / len;
    let up_ref = if fwd.y.abs() > 0.94 { Vec3::X } else { Vec3::Y };
    let right = fwd.cross(up_ref).normalize_or_zero();
    let up = right.cross(fwd).normalize_or_zero();

    let corners = |p: Vec3| {
        [
            p - right * hw - up * hh,
            p + right * hw - up * hh,
            p + right * hw + up * hh,
            p - right * hw + up * hh,
        ]
    };
    let c0 = corners(a);
    let c1 = corners(b);

    // 4 side faces
    let faces = [
        (0usize, 1usize, -up, right),
        (1, 2, right, up),
        (2, 3, up, -right),
        (3, 0, -right, -up),
    ];
    for &(i, j, n, t) in &faces {
        push_uv_quad(
            out,
            [
                (c0[i], [0.0, 0.0]),
                (c0[j], [1.0, 0.0]),
                (c1[j], [1.0, len * 0.25]),
                (c1[i], [0.0, len * 0.25]),
            ],
            n,
            t,
        );
    }
    // End caps
    push_uv_quad(
        out,
        [
            (c0[3], [0.0, 0.0]),
            (c0[2], [1.0, 0.0]),
            (c0[1], [1.0, 1.0]),
            (c0[0], [0.0, 1.0]),
        ],
        -fwd,
        right,
    );
    push_uv_quad(
        out,
        [
            (c1[0], [0.0, 0.0]),
            (c1[1], [1.0, 0.0]),
            (c1[2], [1.0, 1.0]),
            (c1[3], [0.0, 1.0]),
        ],
        fwd,
        right,
    );
}

/// Lateral half-spread of the iconic "weaving shuttle" pylon legs as a smooth
/// curve of `t` in `[0.0, 1.0]` from `y = 11.0` (pier saddle) to `PYLON_APEX_Y`.
fn pylon_half_spread(t: f32) -> f32 {
    if t < 0.14 {
        // Flare smoothly outward around the double-deck truss clearance.
        let u = t / 0.14;
        let s = u * u * (3.0 - 2.0 * u);
        8.6 + (13.4 - 8.6) * s
    } else {
        // Graceful shuttle taper inward to the pointed spire apex.
        let u = (t - 0.14) / 0.86;
        let curve = (1.0 - u).powf(1.28);
        13.4 * curve + 0.85 * (1.0 - u)
    }
}

/// Thickness `(along-deck, across-deck)` half-extents of each pylon leg.
fn pylon_leg_section(t: f32) -> (f32, f32) {
    let along = 3.2 * (1.0 - 0.62 * t);
    let across = 2.4 * (1.0 - 0.58 * t);
    (along, across)
}

/// Build the Qiansimen Bridge meshes: caisson & piers, shuttle pylon, double-deck
/// steel Warren truss, central stay-cable plane, and warm night LED accents.
pub(super) fn qiansimen_bridge() -> Vec<PropMesh> {
    let (_, _, bridge_len) = bridge_frame();
    let empty = || CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };

    let mut concrete = empty();
    let mut steel = empty();
    let mut rail_deck = empty();
    let mut rails = empty();
    let mut cables = empty();
    let mut led_gold = empty();
    let mut led_orange = empty();
    let mut beacon_red = empty();

    // ------------------------------------------------------------------
    // 1. Double-deck steel Warren truss + lower rail deck (s = 36 .. 514 m)
    // ------------------------------------------------------------------
    // Start the visible lower truss just north of the Jiabin Rd crossing
    // (`s = 35.5 m`) so the road intersection stays clear and unobstructed.
    let truss_start_s = 38.0f32;
    let truss_end_s = bridge_len;
    let num_bays = ((truss_end_s - truss_start_s) / TRUSS_BAY_M).ceil() as usize;
    let bay_len = (truss_end_s - truss_start_s) / num_bays as f32;

    // Continuous outer upper & lower chord box girders + side parapets.
    for side in [-1.0f32, 1.0] {
        let r = side * BRIDGE_HALF_W;
        // Upper chord (right under the road deck edge).
        push_beam(
            &mut steel,
            bridge_pt(0.0, r, BRIDGE_DECK_Y - 0.45),
            bridge_pt(truss_end_s, r, BRIDGE_DECK_Y - 0.45),
            0.55,
            0.65,
        );
        // Upper roadway guardrail / parapet.
        push_beam(
            &mut steel,
            bridge_pt(0.0, r, BRIDGE_DECK_Y + 0.65),
            bridge_pt(truss_end_s, r, BRIDGE_DECK_Y + 0.65),
            0.22,
            0.55,
        );
        // Lower chord (CRT Line 6 rail deck level).
        push_beam(
            &mut steel,
            bridge_pt(truss_start_s, r, BRIDGE_RAIL_Y),
            bridge_pt(truss_end_s, r, BRIDGE_RAIL_Y),
            0.55,
            0.65,
        );

        // Warm amber-gold architectural LED fascia strips along both deck edges.
        let r_led = side * (BRIDGE_HALF_W + 0.60);
        push_beam(
            &mut led_gold,
            bridge_pt(truss_start_s, r_led, BRIDGE_DECK_Y - 0.42),
            bridge_pt(truss_end_s, r_led, BRIDGE_DECK_Y - 0.42),
            0.14,
            0.20,
        );
        push_beam(
            &mut led_gold,
            bridge_pt(truss_start_s, r_led, BRIDGE_RAIL_Y + 0.05),
            bridge_pt(truss_end_s, r_led, BRIDGE_RAIL_Y + 0.05),
            0.14,
            0.20,
        );
    }

    // Warren truss diagonals + vertical hangers + cross floor beams.
    for i in 0..num_bays {
        let s0 = truss_start_s + i as f32 * bay_len;
        let s1 = s0 + bay_len;
        let mid = 0.5 * (s0 + s1);
        let rising_first = i % 2 == 0;

        for side in [-1.0f32, 1.0] {
            let r = side * BRIDGE_HALF_W;
            let (p_lo, p_hi) = if rising_first {
                (
                    bridge_pt(s0, r, BRIDGE_RAIL_Y + 0.4),
                    bridge_pt(mid, r, BRIDGE_DECK_Y - 0.6),
                )
            } else {
                (
                    bridge_pt(mid, r, BRIDGE_RAIL_Y + 0.4),
                    bridge_pt(s0, r, BRIDGE_DECK_Y - 0.6),
                )
            };
            push_beam(&mut steel, p_lo, p_hi, 0.30, 0.34);

            let (q_lo, q_hi) = if rising_first {
                (
                    bridge_pt(mid, r, BRIDGE_DECK_Y - 0.6),
                    bridge_pt(s1, r, BRIDGE_RAIL_Y + 0.4),
                )
            } else {
                (
                    bridge_pt(s1, r, BRIDGE_DECK_Y - 0.6),
                    bridge_pt(mid, r, BRIDGE_RAIL_Y + 0.4),
                )
            };
            push_beam(&mut steel, q_lo, q_hi, 0.30, 0.34);

            // Vertical stiffener at bay boundary.
            push_beam(
                &mut steel,
                bridge_pt(s0, r, BRIDGE_RAIL_Y + 0.3),
                bridge_pt(s0, r, BRIDGE_DECK_Y - 0.5),
                0.24,
                0.24,
            );
        }

        // Cross-beams supporting upper road deck & lower rail deck.
        push_beam(
            &mut steel,
            bridge_pt(s0, -BRIDGE_HALF_W, BRIDGE_DECK_Y - 0.85),
            bridge_pt(s0, BRIDGE_HALF_W, BRIDGE_DECK_Y - 0.85),
            0.35,
            0.40,
        );
        push_beam(
            &mut steel,
            bridge_pt(s0, -BRIDGE_HALF_W, BRIDGE_RAIL_Y - 0.25),
            bridge_pt(s0, BRIDGE_HALF_W, BRIDGE_RAIL_Y - 0.25),
            0.35,
            0.40,
        );
    }

    // Lower CRT Line 6 enclosed dark-steel floor slab.
    let (dir, side, _) = bridge_frame();
    let p_a_l = bridge_pt(truss_start_s, -BRIDGE_HALF_W + 0.4, BRIDGE_RAIL_Y + 0.25);
    let p_a_r = bridge_pt(truss_start_s, BRIDGE_HALF_W - 0.4, BRIDGE_RAIL_Y + 0.25);
    let p_b_r = bridge_pt(truss_end_s, BRIDGE_HALF_W - 0.4, BRIDGE_RAIL_Y + 0.25);
    let p_b_l = bridge_pt(truss_end_s, -BRIDGE_HALF_W + 0.4, BRIDGE_RAIL_Y + 0.25);
    let d3 = Vec3::new(dir.x, 0.0, dir.y);
    let s3 = Vec3::new(side.x, 0.0, side.y);
    push_uv_quad(
        &mut rail_deck,
        [
            (p_a_l, [0.0, 0.0]),
            (p_a_r, [2.0, 0.0]),
            (p_b_r, [2.0, (truss_end_s - truss_start_s) * 0.1]),
            (p_b_l, [0.0, (truss_end_s - truss_start_s) * 0.1]),
        ],
        Vec3::Y,
        d3,
    );
    // Underside of rail deck so looking up from the river is solid.
    let under_off = Vec3::new(0.0, -0.75, 0.0);
    push_uv_quad(
        &mut rail_deck,
        [
            (p_a_r + under_off, [0.0, 0.0]),
            (p_a_l + under_off, [2.0, 0.0]),
            (
                p_b_l + under_off,
                [2.0, (truss_end_s - truss_start_s) * 0.1],
            ),
            (
                p_b_r + under_off,
                [0.0, (truss_end_s - truss_start_s) * 0.1],
            ),
        ],
        -Vec3::Y,
        -s3,
    );

    // Dual-track CRT Line 6 steel rails on the lower deck so the double-deck
    // road-over-rail configuration reads clearly from side and river views.
    for track_center in [-2.6f32, 2.6] {
        for rail_off in [-0.72f32, 0.72] {
            push_beam(
                &mut rails,
                bridge_pt(truss_start_s, track_center + rail_off, BRIDGE_RAIL_Y + 0.42),
                bridge_pt(truss_end_s, track_center + rail_off, BRIDGE_RAIL_Y + 0.42),
                0.09,
                0.14,
            );
        }
    }

    // Yuzhong Peninsula inner-tunnel portal frame at the south abutment
    // (`s = 0.0 m`) so the upper road deck runs straight into the cliff tunnel
    // (`千厮门隧道` / `qiansimen_approach.rs`) with a clean architectural mouth.
    let portal_s = -1.5f32;
    let portal_h = 6.2f32;
    for side_s in [-1.0f32, 1.0] {
        push_beam(
            &mut concrete,
            bridge_pt(
                portal_s,
                side_s * (BRIDGE_HALF_W + 1.0),
                BRIDGE_DECK_Y - 1.5,
            ),
            bridge_pt(
                portal_s,
                side_s * (BRIDGE_HALF_W + 1.0),
                BRIDGE_DECK_Y + portal_h + 1.8,
            ),
            1.35,
            2.4,
        );
    }
    push_beam(
        &mut concrete,
        bridge_pt(
            portal_s,
            -BRIDGE_HALF_W - 2.3,
            BRIDGE_DECK_Y + portal_h + 0.9,
        ),
        bridge_pt(
            portal_s,
            BRIDGE_HALF_W + 2.3,
            BRIDGE_DECK_Y + portal_h + 0.9,
        ),
        1.4,
        1.65,
    );
    // Warm portal brow light framing the tunnel entrance.
    push_beam(
        &mut led_gold,
        bridge_pt(
            portal_s + 1.55,
            -BRIDGE_HALF_W + 0.4,
            BRIDGE_DECK_Y + portal_h + 0.1,
        ),
        bridge_pt(
            portal_s + 1.55,
            BRIDGE_HALF_W - 0.4,
            BRIDGE_DECK_Y + portal_h + 0.1,
        ),
        0.22,
        0.24,
    );
    // Extend upper road deck side girders slightly into the cliff bore (`s = -6..0`).
    for side_s in [-1.0f32, 1.0] {
        let r = side_s * BRIDGE_HALF_W;
        push_beam(
            &mut steel,
            bridge_pt(-6.0, r, BRIDGE_DECK_Y - 0.45),
            bridge_pt(0.5, r, BRIDGE_DECK_Y - 0.45),
            0.55,
            0.65,
        );
        push_beam(
            &mut steel,
            bridge_pt(-6.0, r, BRIDGE_DECK_Y + 0.65),
            bridge_pt(0.5, r, BRIDGE_DECK_Y + 0.65),
            0.22,
            0.55,
        );
    }

    // ------------------------------------------------------------------
    // 2. River piers & main shuttle pylon caisson
    // ------------------------------------------------------------------
    // Main pylon cutwater caisson + twin plinths.
    push_beam(
        &mut concrete,
        bridge_pt(PYLON_STATION_M, 0.0, PIER_FOOTING_Y),
        bridge_pt(PYLON_STATION_M, 0.0, 12.2),
        14.8,
        6.2,
    );
    // Pointed upstream/downstream cutwater fins.
    for sign in [-1.0f32, 1.0] {
        push_beam(
            &mut concrete,
            bridge_pt(PYLON_STATION_M, sign * 15.2, PIER_FOOTING_Y),
            bridge_pt(PYLON_STATION_M, sign * 15.2, 11.4),
            3.2,
            2.6,
        );
    }

    // Secondary concrete river/bank piers supporting the north span.
    for &pier_s in &[380.0f32, 490.0f32] {
        for side in [-1.0f32, 1.0] {
            push_beam(
                &mut concrete,
                bridge_pt(pier_s, side * (BRIDGE_HALF_W - 1.2), PIER_FOOTING_Y),
                bridge_pt(pier_s, side * (BRIDGE_HALF_W - 1.2), BRIDGE_RAIL_Y - 0.3),
                1.85,
                2.20,
            );
        }
        // Cap beam connecting twin pier columns.
        push_beam(
            &mut concrete,
            bridge_pt(pier_s, -BRIDGE_HALF_W - 0.5, BRIDGE_RAIL_Y - 1.2),
            bridge_pt(pier_s, BRIDGE_HALF_W + 0.5, BRIDGE_RAIL_Y - 1.2),
            2.4,
            1.3,
        );
    }

    // ------------------------------------------------------------------
    // 3. Single sculpted "weaving shuttle" A-frame pylon
    // ------------------------------------------------------------------
    let pylon_base_y = 11.0f32;
    let pylon_steps = 22usize;
    for k in 0..pylon_steps {
        let t0 = k as f32 / pylon_steps as f32;
        let t1 = (k + 1) as f32 / pylon_steps as f32;
        let y0 = pylon_base_y + (PYLON_APEX_Y - pylon_base_y) * t0;
        let y1 = pylon_base_y + (PYLON_APEX_Y - pylon_base_y) * t1;
        let r0 = pylon_half_spread(t0);
        let r1 = pylon_half_spread(t1);
        let (along, across) = pylon_leg_section(0.5 * (t0 + t1));

        for sign in [-1.0f32, 1.0] {
            let p0 = bridge_pt(PYLON_STATION_M, sign * r0, y0);
            let p1 = bridge_pt(PYLON_STATION_M, sign * r1, y1);
            push_beam(&mut concrete, p0, p1, across, along);

            // Warm gold-amber edge lighting racing up both outer shuttle legs
            // (slightly proud on both front & outer faces so it reads crisply
            // from every riverfront and side angle).
            let led0 = bridge_pt(PYLON_STATION_M, sign * (r0 + across + 0.18), y0);
            let led1 = bridge_pt(PYLON_STATION_M, sign * (r1 + across + 0.18), y1);
            push_beam(&mut led_gold, led0, led1, 0.38, 0.40);
            for face_s in [-1.0f32, 1.0] {
                let f0 = bridge_pt(PYLON_STATION_M + face_s * (along + 0.14), sign * r0, y0);
                let f1 = bridge_pt(PYLON_STATION_M + face_s * (along + 0.14), sign * r1, y1);
                push_beam(&mut led_gold, f0, f1, 0.28, 0.22);
            }
        }
    }

    // Horizontal shuttle cross-beams tying the two legs together.
    for &(beam_y, beam_hh) in &[(13.6f32, 1.45f32), (56.0f32, 2.2f32), (102.0f32, 1.9f32)] {
        let t = ((beam_y - pylon_base_y) / (PYLON_APEX_Y - pylon_base_y)).clamp(0.0, 1.0);
        let spread = pylon_half_spread(t);
        push_beam(
            &mut concrete,
            bridge_pt(PYLON_STATION_M, -spread, beam_y),
            bridge_pt(PYLON_STATION_M, spread, beam_y),
            1.65,
            beam_hh,
        );
        // Subtle warm LED strip along both faces of the cross-beam.
        for face_s in [-1.0f32, 1.0] {
            push_beam(
                &mut led_gold,
                bridge_pt(PYLON_STATION_M + face_s * 1.85, -spread * 0.90, beam_y),
                bridge_pt(PYLON_STATION_M + face_s * 1.85, spread * 0.90, beam_y),
                0.28,
                0.32,
            );
        }
    }

    // Apex spire + aviation red warning beacon.
    push_beam(
        &mut steel,
        bridge_pt(PYLON_STATION_M, 0.0, PYLON_APEX_Y - 1.5),
        bridge_pt(PYLON_STATION_M, 0.0, PYLON_APEX_Y + 6.0),
        0.55,
        0.55,
    );
    push_beam(
        &mut beacon_red,
        bridge_pt(PYLON_STATION_M, 0.0, PYLON_APEX_Y + 5.8),
        bridge_pt(PYLON_STATION_M, 0.0, PYLON_APEX_Y + 7.2),
        0.65,
        0.65,
    );

    // ------------------------------------------------------------------
    // 4. Single central plane of orange harp/fan stay cables
    // ------------------------------------------------------------------
    // 12 cables north (main river span) + 7 cables south (back span).
    let north_cables = 12usize;
    for i in 0..north_cables {
        let f = i as f32 / (north_cables - 1) as f32;
        let anchor_y = 66.0 + f * 62.0; // y = 66 .. 128 m
        let deck_s = PYLON_STATION_M + 36.0 + f * 204.0; // s = 176 .. 380 m
        let a = bridge_pt(PYLON_STATION_M, 0.0, anchor_y);
        let b = bridge_pt(deck_s, 0.0, BRIDGE_DECK_Y + 0.4);
        push_beam(&mut cables, a, b, 0.24, 0.24);
        push_beam(&mut led_orange, a, b, 0.16, 0.16);
    }
    let south_cables = 7usize;
    for i in 0..south_cables {
        let f = i as f32 / (south_cables - 1) as f32;
        let anchor_y = 66.0 + f * 56.0; // y = 66 .. 122 m
        let deck_s = PYLON_STATION_M - 30.0 - f * 64.0; // s = 110 .. 46 m
        let a = bridge_pt(PYLON_STATION_M, 0.0, anchor_y);
        let b = bridge_pt(deck_s, 0.0, BRIDGE_DECK_Y + 0.4);
        push_beam(&mut cables, a, b, 0.24, 0.24);
        push_beam(&mut led_orange, a, b, 0.16, 0.16);
    }

    // Central median anchor spine along the stay-cable zone.
    push_beam(
        &mut concrete,
        bridge_pt(42.0, 0.0, BRIDGE_DECK_Y + 0.55),
        bridge_pt(386.0, 0.0, BRIDGE_DECK_Y + 0.55),
        0.55,
        0.65,
    );

    repair_winding(&mut concrete);
    repair_winding(&mut steel);
    repair_winding(&mut rail_deck);
    repair_winding(&mut rails);
    repair_winding(&mut cables);
    repair_winding(&mut led_gold);
    repair_winding(&mut led_orange);
    repair_winding(&mut beacon_red);

    vec![
        PropMesh::textured(
            concrete,
            "cq_fv_pier_stone_dark",
            0.78,
            0.05,
            Vec3::new(0.76, 0.77, 0.80),
            false,
        ),
        PropMesh::textured(
            steel,
            "cq_fv_pier_stone_dark",
            0.44,
            0.78,
            Vec3::new(0.42, 0.44, 0.48),
            false,
        ),
        PropMesh::textured(
            rail_deck,
            "cq_fv_pier_stone_dark",
            0.78,
            0.25,
            Vec3::new(0.18, 0.20, 0.24),
            false,
        ),
        PropMesh::textured(
            rails,
            "cq_lamp_enamel",
            0.30,
            0.90,
            Vec3::new(0.68, 0.70, 0.74),
            false,
        ),
        PropMesh::textured(
            cables,
            "cq_lamp_enamel",
            0.35,
            0.35,
            Vec3::new(0.95, 0.40, 0.12),
            false,
        ),
        PropMesh::textured(
            led_gold,
            "cq_lamp_enamel",
            0.25,
            0.0,
            Vec3::new(4.6, 2.75, 1.02),
            true,
        ),
        PropMesh::textured(
            led_orange,
            "cq_lamp_enamel",
            0.25,
            0.0,
            Vec3::new(4.4, 1.48, 0.24),
            true,
        ),
        PropMesh::textured(
            beacon_red,
            "cq_lamp_enamel",
            0.25,
            0.0,
            Vec3::new(3.8, 0.45, 0.35),
            true,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qiansimen_bridge_pylon_and_spans_are_grounded_and_framed() {
        let meshes = qiansimen_bridge();
        assert_eq!(
            meshes.len(),
            8,
            "concrete, steel, rail deck, steel rails, orange cables, 3 emissives"
        );

        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut total_tris = 0usize;
        for m in &meshes {
            assert!(!m.mesh.verts.is_empty(), "empty Qiansimen mesh layer");
            total_tris += m.mesh.indices.len() / 3;
            for v in &m.mesh.verts {
                min_y = min_y.min(v.pos[1]);
                max_y = max_y.max(v.pos[1]);
            }
        }
        assert!(
            min_y <= PIER_FOOTING_Y + 0.1,
            "pylon footing must extend below river datum, got min_y={min_y}"
        );
        assert!(
            max_y >= PYLON_APEX_Y + 6.0,
            "pylon apex + beacon must reach above {PYLON_APEX_Y} m, got max_y={max_y}"
        );
        assert!(
            total_tris > 1_000 && total_tris < 20_000,
            "bridge triangle count should be crisp and lightweight, got {total_tris}"
        );
        println!(
            "[qiansimen] meshes={} tris={} min_y={min_y:.1} max_y={max_y:.1} pylon_xz=({:.1}, {:.1})",
            meshes.len(),
            total_tris,
            bridge_pt(PYLON_STATION_M, 0.0, 0.0).x,
            bridge_pt(PYLON_STATION_M, 0.0, 0.0).z,
        );
    }
}
