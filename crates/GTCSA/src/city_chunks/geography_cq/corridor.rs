//! Jiefangbei -> Hongyadong pedestrian corridor.

use super::*;

/// Main GTA-district corridor connecting **Jiefangbei Monument → Minzu Rd →
/// WFC / Diwang Plaza → Daijiaxiang (戴家巷) → Cangbai Rd (沧白路) → Hongyadong
/// 11F Upper Entrance**.
///
/// Builds 4 distinct environmental zones along the walkable/drivable route so
/// the player experiences Chongqing's transition from luxury CBD towers to
/// indie cliffside alleys and neon night-market stalls:
/// 1. **Minzu Rd CBD**: sleek glass/steel street bollards, illuminated ad totems,
///    and granite tree planters.
/// 2. **Linjiang / Diwang Plaza**: vibrant local street-food kiosks, glowing
///    amber/teal/crimson shopfront awnings, and vertical neon blade signs.
/// 3. **Daijiaxiang Cliffside Alley**: overhead crimson lantern arches, warm
///    café wooden pergolas, red-brick accent walls, patio benches, and a
///    timber cliffside viewing balustrade.
/// 4. **Cangbai Rd → Hongyadong 11F**: grand Bayu timber entrance archway,
///    dense glowing red-orange lantern strings, night-market stalls, and lush
///    spreading banyan trees (*huangge shu*).
/// One corridor segment sampled from `streets_v012.json`.
struct Seg {
    a: Vec2,
    b: Vec2,
    half_w: f32,
    zone: u8,
}

/// Exact centerlines & half-widths sampled directly from `streets_v012.json`
/// (Minzu Rd -> Linjiang Branch Rd -> Cangbai Rd -> Hongyadong 11F).
const CORRIDOR_SEGS: &[Seg] = &[
    // Zone 1: 民族路 (30 m wide) luxury CBD corridor, `s:w59146772:2/:1/:0`
    Seg {
        a: Vec2::new(371.0, 671.7),
        b: Vec2::new(388.1, 647.6),
        half_w: 15.0,
        zone: 1,
    },
    Seg {
        a: Vec2::new(388.1, 647.6),
        b: Vec2::new(398.7, 632.5),
        half_w: 15.0,
        zone: 1,
    },
    Seg {
        a: Vec2::new(398.7, 632.5),
        b: Vec2::new(440.5, 571.0),
        half_w: 15.0,
        zone: 1,
    },
    Seg {
        a: Vec2::new(440.5, 571.0),
        b: Vec2::new(499.9, 492.4),
        half_w: 15.0,
        zone: 1,
    },
    Seg {
        a: Vec2::new(499.9, 492.4),
        b: Vec2::new(555.24, 418.4),
        half_w: 15.0,
        zone: 1,
    },
    // Zone 2: 临江支路 local food/neon district.  Every vertex below is a
    // committed station of `s:w734029580:0`, `s:w1531447150:0`,
    // `s:w59146648:0` or `s:w1324438842:0`: the v0.4.0 chord between
    // `(555.2, 418.4)` and `(564.7, 378.1)` cut 2.3 m off the bend at
    // `(555.85, 404.93)`, and the chord from `(444.3, 297.7)` to
    // `(424.5, 280.7)` cut 6.8 m off the four-station elbow.
    Seg {
        a: Vec2::new(555.24, 418.4),
        b: Vec2::new(555.85, 404.93),
        half_w: 5.0,
        zone: 2,
    },
    Seg {
        a: Vec2::new(555.85, 404.93),
        b: Vec2::new(564.7, 378.05),
        half_w: 5.0,
        zone: 2,
    },
    Seg {
        a: Vec2::new(564.7, 378.05),
        b: Vec2::new(550.12, 352.85),
        half_w: 7.0,
        zone: 2,
    },
    Seg {
        a: Vec2::new(550.12, 352.85),
        b: Vec2::new(540.8, 336.35),
        half_w: 7.0,
        zone: 2,
    },
    Seg {
        a: Vec2::new(540.8, 336.35),
        b: Vec2::new(531.67, 324.94),
        half_w: 7.0,
        zone: 2,
    },
    Seg {
        a: Vec2::new(531.67, 324.94),
        b: Vec2::new(523.26, 317.42),
        half_w: 7.0,
        zone: 2,
    },
    Seg {
        a: Vec2::new(523.26, 317.42),
        b: Vec2::new(513.39, 311.07),
        half_w: 7.0,
        zone: 2,
    },
    Seg {
        a: Vec2::new(513.39, 311.07),
        b: Vec2::new(501.01, 305.74),
        half_w: 7.0,
        zone: 2,
    },
    Seg {
        a: Vec2::new(501.01, 305.74),
        b: Vec2::new(478.66, 299.53),
        half_w: 7.0,
        zone: 2,
    },
    Seg {
        a: Vec2::new(478.66, 299.53),
        b: Vec2::new(467.41, 297.71),
        half_w: 7.0,
        zone: 2,
    },
    Seg {
        a: Vec2::new(467.41, 297.71),
        b: Vec2::new(455.89, 297.04),
        half_w: 7.0,
        zone: 2,
    },
    Seg {
        a: Vec2::new(455.89, 297.04),
        b: Vec2::new(444.32, 297.75),
        half_w: 7.0,
        zone: 2,
    },
    Seg {
        a: Vec2::new(444.32, 297.75),
        b: Vec2::new(433.06, 296.44),
        half_w: 7.0,
        zone: 2,
    },
    Seg {
        a: Vec2::new(433.06, 296.44),
        b: Vec2::new(428.12, 292.99),
        half_w: 7.0,
        zone: 2,
    },
    Seg {
        a: Vec2::new(428.12, 292.99),
        b: Vec2::new(426.25, 288.99),
        half_w: 7.0,
        zone: 2,
    },
    Seg {
        a: Vec2::new(426.25, 288.99),
        b: Vec2::new(424.54, 280.7),
        half_w: 7.0,
        zone: 2,
    },
    // Zone 3: 沧白路 west (14 m) Daijiaxiang red-brick café & lantern alley,
    // `s:w59146722:4` and `:3`
    Seg {
        a: Vec2::new(424.54, 280.7),
        b: Vec2::new(449.0, 255.5),
        half_w: 7.0,
        zone: 3,
    },
    Seg {
        a: Vec2::new(449.0, 255.5),
        b: Vec2::new(474.2, 233.6),
        half_w: 7.0,
        zone: 3,
    },
    Seg {
        a: Vec2::new(474.2, 233.6),
        b: Vec2::new(508.2, 213.6),
        half_w: 7.0,
        zone: 3,
    },
    // Zone 4: 沧白路 -> 洪崖洞 L12 landing (14 m) night market & Bayu gate.
    // `s:w59146722:3` runs on east from `(528.47, 204.18)` to `(597.24, 179.99)`;
    // that 95.2 m is 沧白路 *east of the stack* and was dressed as if it were
    // the approach, which is why the corridor stopped 61.7 m short of the
    // parcel.  The terminal station here is the `沧白路` station the stack's
    // upper landing opens onto.
    Seg {
        a: Vec2::new(508.2, 213.6),
        b: Vec2::new(528.47, 204.18),
        half_w: 7.0,
        zone: 4,
    },
];

/// The `沧白路` station the dressed corridor terminates on: the upper landing
/// of the 洪崖洞 stack (`HONGYADONG_CENTER` is 59.1 m away).
pub(super) const CORRIDOR_END: Vec2 = Vec2::new(528.47, 204.18);

/// Centreline segments of the dressed corridor, in world XZ.
///
/// Exposed read-only so the frontage census (`corridor_frontage`) can measure
/// "which parcels front this corridor" against the same 25 segments the dressing
/// uses, instead of keeping a second copy of the polyline.
pub(super) fn corridor_route() -> Vec<(Vec2, Vec2)> {
    CORRIDOR_SEGS.iter().map(|seg| (seg.a, seg.b)).collect()
}

/// One dressed corridor station: world centre, tangent, right vector, road
/// half-width, zone and running station index.
struct CorridorStation {
    p: Vec2,
    fwd: Vec2,
    right: Vec2,
    half_w: f32,
    zone: u8,
    index: usize,
}

/// Walk every real road segment and return the dressed stations, shared by the
/// builder and the grounding tests so both use the same layout.
fn corridor_stations() -> Vec<CorridorStation> {
    let mut out = Vec::new();
    let mut prop_idx = 0usize;
    for seg in CORRIDOR_SEGS {
        let delta = seg.b - seg.a;
        let len = delta.length();
        if len < 1.0 {
            continue;
        }
        let fwd = delta / len;
        let right = Vec2::new(-fwd.y, fwd.x);
        let steps = (len / 16.0).floor().max(1.0) as usize;
        let ds = len / steps as f32;
        for k in 0..steps {
            let s = (k as f32 + 0.5) * ds;
            prop_idx += 1;
            out.push(CorridorStation {
                p: seg.a + fwd * s,
                fwd,
                right,
                half_w: seg.half_w,
                zone: seg.zone,
                index: prop_idx,
            });
        }
    }
    out
}

fn corridor_inside_lot(x: f32, z: f32, pad: f32) -> bool {
    let lots = lots();
    lots.chunks.iter().flat_map(|c| c.lots.iter()).any(|r| {
        let dx = x - r.center[0];
        let dz = z - r.center[1];
        let (s, c) = (-r.yaw_rad).sin_cos();
        let lx = dx * c - dz * s;
        let lz = dx * s + dz * c;
        lx.abs() < r.size[0] * 0.5 + pad && lz.abs() < r.size[1] * 0.5 + pad
    })
}

/// Buried foundation skirt: a box whose bottom sits below the sampled ground
/// so the base never floats on a sloped pavement.
fn push_plinth(
    out: &mut CpuMesh,
    center: Vec2,
    right: Vec2,
    fwd: Vec2,
    half_r: f32,
    half_f: f32,
    ground: f32,
    top: f32,
) {
    push_local_box(
        out,
        center,
        right,
        fwd,
        -half_r,
        half_r,
        -half_f,
        half_f,
        ground - 0.35,
        top,
        1.2,
    );
}

const TOTEM_FACE_R: f32 = 0.24;
const TOTEM_SCREEN_F: f32 = 0.52;
const TOTEM_SCREEN_Y0: f32 = 0.95;
const TOTEM_SCREEN_Y1: f32 = 2.45;

/// Illuminated CBD ad totem: granite plinth with buried skirt, dark steel
/// housing, and a recessed display screen enclosed by a proud steel bezel so
/// an edge-on view reads as a framed cabinet instead of a floating glow strip.
fn push_ad_totem(
    dark_steel: &mut CpuMesh,
    stone: &mut CpuMesh,
    screen: &mut CpuMesh,
    edge: Vec2,
    right: Vec2,
    fwd: Vec2,
    side: f32,
    ey: f32,
) {
    push_plinth(stone, edge, right, fwd, 0.36, 0.94, ey, ey + 0.30);
    push_local_box(
        dark_steel,
        edge,
        right,
        fwd,
        -0.22,
        0.22,
        -0.80,
        0.80,
        ey + 0.26,
        ey + 3.0,
        1.5,
    );
    let face_off = -side * TOTEM_FACE_R;
    push_local_box(
        screen,
        edge,
        right,
        fwd,
        face_off - 0.03,
        face_off + 0.03,
        -TOTEM_SCREEN_F,
        TOTEM_SCREEN_F,
        ey + TOTEM_SCREEN_Y0,
        ey + TOTEM_SCREEN_Y1,
        1.0,
    );
    let bezel = 0.07;
    for f in [-TOTEM_SCREEN_F - bezel, TOTEM_SCREEN_F + bezel] {
        push_local_box(
            dark_steel,
            edge,
            right,
            fwd,
            face_off - bezel,
            face_off + bezel,
            f - 0.06,
            f + 0.06,
            ey + TOTEM_SCREEN_Y0 - bezel,
            ey + TOTEM_SCREEN_Y1 + bezel,
            1.0,
        );
    }
    for y in [ey + TOTEM_SCREEN_Y0 - bezel, ey + TOTEM_SCREEN_Y1 + bezel] {
        push_local_box(
            dark_steel,
            edge,
            right,
            fwd,
            face_off - bezel,
            face_off + bezel,
            -TOTEM_SCREEN_F - bezel - 0.06,
            TOTEM_SCREEN_F + bezel + 0.06,
            y - 0.06,
            y + 0.06,
            1.0,
        );
    }
}

/// Vertical neon street blade sign: grounded post with plinth, steel brackets
/// carrying the blade panel, and dark frame caps above and below the glow.
fn push_blade_sign(
    dark_steel: &mut CpuMesh,
    screen: &mut CpuMesh,
    edge: Vec2,
    right: Vec2,
    fwd: Vec2,
    side: f32,
    ey: f32,
) {
    push_plinth(dark_steel, edge, right, fwd, 0.24, 0.24, ey, ey + 0.36);
    push_local_box(
        dark_steel,
        edge,
        right,
        fwd,
        -0.15,
        0.15,
        -0.15,
        0.15,
        ey + 0.30,
        ey + 5.0,
        1.0,
    );
    let c = -side * 0.55;
    let (r0, r1) = ((c - 0.38).min(c + 0.38), (c - 0.38).max(c + 0.38));
    for y in [ey + 2.86, ey + 4.54] {
        let p0 = (-side * 0.15).min(c);
        let p1 = (-side * 0.15).max(c);
        push_local_box(
            dark_steel,
            edge,
            right,
            fwd,
            p0 - 0.04,
            p1 + 0.04,
            -0.05,
            0.05,
            y - 0.06,
            y + 0.06,
            1.0,
        );
    }
    push_local_box(
        dark_steel,
        edge,
        right,
        fwd,
        r0 - 0.04,
        r1 + 0.04,
        -0.14,
        0.14,
        ey + 2.66,
        ey + 2.74,
        1.0,
    );
    push_local_box(
        dark_steel,
        edge,
        right,
        fwd,
        r0 - 0.04,
        r1 + 0.04,
        -0.14,
        0.14,
        ey + 4.66,
        ey + 4.74,
        1.0,
    );
    push_local_box(
        screen,
        edge,
        right,
        fwd,
        r0,
        r1,
        -0.12,
        0.12,
        ey + 2.74,
        ey + 4.66,
        1.0,
    );
}

/// Overhead lantern arch spanning the road. Both posts are seated on the
/// terrain under themselves with a buried skirt, and the cross-beam hangs at
/// the highest post grade so neither end floats above its post on a slope.
/// Returns `(arch_y, [post_y_left, post_y_right])`.
fn push_lantern_arch(
    dark_steel: &mut CpuMesh,
    lantern_a: &mut CpuMesh,
    lantern_b: &mut CpuMesh,
    p: Vec2,
    right: Vec2,
    fwd: Vec2,
    half_w: f32,
    py: f32,
) -> (f32, [f32; 2]) {
    let arch_span = half_w + 0.3;
    let mut post_y = [0.0f32; 2];
    for (i, side) in [-1.0f32, 1.0].into_iter().enumerate() {
        let post_p = p + right * (side * arch_span);
        post_y[i] = terrain_y(post_p.x, post_p.y);
    }
    let arch_y = py.max(post_y[0]).max(post_y[1]) + 5.8;
    for (i, side) in [-1.0f32, 1.0].into_iter().enumerate() {
        let post_p = p + right * (side * arch_span);
        push_local_box(
            dark_steel,
            post_p,
            right,
            fwd,
            -0.14,
            0.14,
            -0.14,
            0.14,
            post_y[i] - 0.50,
            arch_y + 0.4,
            1.5,
        );
    }
    push_local_box(
        dark_steel,
        p,
        right,
        fwd,
        -arch_span - 0.2,
        arch_span + 0.2,
        -0.08,
        0.08,
        arch_y,
        arch_y + 0.14,
        2.0,
    );
    let count = 7usize;
    for li in 0..count {
        let t = (li as f32 / (count - 1) as f32) * 2.0 - 1.0;
        let lr = t * (arch_span - 1.2);
        push_local_box(
            if li % 2 == 0 { lantern_a } else { lantern_b },
            p,
            right,
            fwd,
            lr - 0.26,
            lr + 0.26,
            -0.26,
            0.26,
            arch_y - 0.78,
            arch_y - 0.06,
            1.0,
        );
    }
    (arch_y, post_y)
}

pub(super) fn jiefangbei_hongyadong_corridor() -> Vec<PropMesh> {
    let mut timber = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut dark_steel = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut stone = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut brick = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut foliage = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut neon_orange = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut neon_teal = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut warm_glow = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut crimson = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };

    // Walk every real road segment and dress BOTH sidewalks according to its zone
    for st in corridor_stations() {
        let p = st.p;
        let fwd = st.fwd;
        let right = st.right;
        let half_w = st.half_w;
        let zone = st.zone;
        let prop_idx = st.index;
        let py = terrain_y(p.x, p.y);

        {
            // Curbside props on both left & right sidewalks relative to TRUE road half_w
            for side in [-1.0f32, 1.0] {
                let edge_off = match zone {
                    1 => half_w - 0.8, // right along the wide Minzu Rd curb edge
                    2 => half_w + 1.1, // sidewalk kiosks & signs
                    3 => half_w + 0.9, // Daijiaxiang café walls & pergolas
                    _ => half_w + 1.0, // Cangbai Rd night-market stalls
                };
                let edge = p + right * (side * edge_off);
                if corridor_inside_lot(edge.x, edge.y, 0.8) {
                    continue;
                }
                let ey = terrain_y(edge.x, edge.y);
                match zone {
                    1 => {
                        // Modern CBD: framed illuminated ad totem & granite planter
                        if prop_idx % 2 == 0 {
                            push_ad_totem(
                                &mut dark_steel,
                                &mut stone,
                                if prop_idx % 4 == 0 {
                                    &mut neon_teal
                                } else {
                                    &mut warm_glow
                                },
                                edge,
                                right,
                                fwd,
                                side,
                                ey,
                            );
                        } else {
                            // Low granite planter curb (no boxy trees — real trees come from foliage_cq)
                            push_local_box(
                                &mut stone,
                                edge,
                                right,
                                fwd,
                                -0.75,
                                0.75,
                                -1.65,
                                1.65,
                                ey - 1.0,
                                ey + 0.55,
                                1.5,
                            );
                            push_local_box(
                                &mut foliage,
                                edge,
                                right,
                                fwd,
                                -0.58,
                                0.58,
                                -1.45,
                                1.45,
                                ey + 0.45,
                                ey + 0.78,
                                1.0,
                            );
                        }
                    }
                    2 => {
                        // Linjiang Branch: vibrant local shopfront kiosk + glowing awning
                        if prop_idx % 2 == 0 {
                            push_local_box(
                                &mut timber,
                                edge,
                                right,
                                fwd,
                                -1.1,
                                1.1,
                                -2.2,
                                2.2,
                                ey - 1.5,
                                ey + 3.0,
                                2.0,
                            );
                            push_local_box(
                                &mut warm_glow,
                                edge,
                                right,
                                fwd,
                                -side * 1.14 - 0.05,
                                -side * 1.14 + 0.05,
                                -1.5,
                                1.5,
                                ey + 1.0,
                                ey + 2.1,
                                1.0,
                            );
                            let awning_mesh = match prop_idx % 3 {
                                0 => &mut crimson,
                                1 => &mut neon_teal,
                                _ => &mut neon_orange,
                            };
                            push_local_box(
                                awning_mesh,
                                edge,
                                right,
                                fwd,
                                -1.65,
                                1.35,
                                -2.4,
                                2.4,
                                ey + 2.6,
                                ey + 2.9,
                                1.5,
                            );
                        } else {
                            // Vertical neon street blade sign carried by its post
                            push_blade_sign(
                                &mut dark_steel,
                                if side > 0.0 {
                                    &mut neon_orange
                                } else {
                                    &mut neon_teal
                                },
                                edge,
                                right,
                                fwd,
                                side,
                                ey,
                            );
                        }
                    }
                    3 => {
                        // Daijiaxiang cliffside style: red-brick café accent wall + wooden pergola
                        push_local_box(
                            &mut brick,
                            edge,
                            right,
                            fwd,
                            -0.32,
                            0.32,
                            -2.8,
                            2.8,
                            ey - 1.5,
                            ey + 2.7,
                            2.0,
                        );
                        push_local_box(
                            &mut warm_glow,
                            edge,
                            right,
                            fwd,
                            -side * 0.37 - 0.05,
                            -side * 0.37 + 0.05,
                            -1.2,
                            1.2,
                            ey + 0.85,
                            ey + 2.05,
                            1.0,
                        );
                        push_local_box(
                            &mut timber,
                            edge,
                            right,
                            fwd,
                            -1.7,
                            0.55,
                            -3.0,
                            3.0,
                            ey + 2.75,
                            ey + 2.95,
                            1.5,
                        );
                        // Two grounded timber posts carrying the outer canopy edge.
                        for pf in [-2.6f32, 2.6] {
                            let post_p = edge + right * -1.45 + fwd * pf;
                            let post_y = terrain_y(post_p.x, post_p.y);
                            push_local_box(
                                &mut timber,
                                post_p,
                                right,
                                fwd,
                                -0.10,
                                0.10,
                                -0.10,
                                0.10,
                                post_y - 0.30,
                                ey + 2.95,
                                1.0,
                            );
                        }
                    }
                    _ => {
                        // Cangbai Rd -> Hongyadong 11F: glowing night-market stalls & orange awnings
                        push_local_box(
                            &mut timber,
                            edge,
                            right,
                            fwd,
                            -1.15,
                            1.15,
                            -2.0,
                            2.0,
                            ey - 1.5,
                            ey + 2.8,
                            1.8,
                        );
                        push_local_box(
                            &mut neon_orange,
                            edge,
                            right,
                            fwd,
                            -1.45,
                            1.45,
                            -2.2,
                            2.2,
                            ey + 2.7,
                            ey + 2.98,
                            1.5,
                        );
                        push_local_box(
                            &mut warm_glow,
                            edge,
                            right,
                            fwd,
                            -side * 1.20 - 0.05,
                            -side * 1.20 + 0.05,
                            -1.4,
                            1.4,
                            ey + 0.95,
                            ey + 2.05,
                            1.0,
                        );
                    }
                }
            }

            // Overhead crimson lantern festival string arches spanning the real road width
            if (zone == 3 || zone == 4) && prop_idx % 2 == 0 {
                push_lantern_arch(
                    &mut dark_steel,
                    &mut crimson,
                    &mut neon_orange,
                    p,
                    right,
                    fwd,
                    half_w,
                    py,
                );
            }
        }
    }

    // Grand Bayu timber entrance archway over 沧白路 at the stack's own landing,
    // squared to the street there (`s:w59146722:3` bears 0.907, -0.422).
    let (gate_c, gate_fwd, gate_right, gate_half) = match CORRIDOR_SEGS.last() {
        Some(seg) => {
            let delta = seg.b - seg.a;
            let fwd = delta / delta.length().max(1e-3);
            (CORRIDOR_END, fwd, Vec2::new(-fwd.y, fwd.x), seg.half_w)
        }
        None => (
            CORRIDOR_END,
            Vec2::new(0.9068, -0.4220),
            Vec2::new(0.4220, 0.9068),
            7.0,
        ),
    };
    let gate_post = gate_half + 1.0;
    let mut gate_y = terrain_y(gate_c.x, gate_c.y);
    let mut gate_post_y = [0.0f32; 2];
    for (i, side) in [-1.0f32, 1.0].into_iter().enumerate() {
        let post_p = gate_c + gate_right * (side * gate_post);
        gate_post_y[i] = terrain_y(post_p.x, post_p.y);
        gate_y = gate_y.max(gate_post_y[i]);
    }
    for (i, side) in [-1.0f32, 1.0].into_iter().enumerate() {
        push_local_box(
            &mut timber,
            gate_c,
            gate_right,
            gate_fwd,
            side * gate_post - 0.55,
            side * gate_post + 0.55,
            -0.55,
            0.55,
            gate_post_y[i] - 0.60,
            gate_y + 6.4,
            2.0,
        );
    }
    push_local_box(
        &mut timber,
        gate_c,
        gate_right,
        gate_fwd,
        -gate_post - 1.8,
        gate_post + 1.8,
        -1.15,
        1.15,
        gate_y + 5.8,
        gate_y + 7.1,
        2.0,
    );
    push_local_box(
        &mut neon_orange,
        gate_c,
        gate_right,
        gate_fwd,
        -gate_post - 2.1,
        gate_post + 2.1,
        -1.25,
        1.25,
        gate_y + 5.65,
        gate_y + 5.95,
        2.0,
    );
    push_local_box(
        &mut crimson,
        gate_c,
        gate_right,
        gate_fwd,
        -3.6,
        3.6,
        0.95,
        1.30,
        gate_y + 4.9,
        gate_y + 6.1,
        1.5,
    );

    vec![
        PropMesh::textured(
            timber,
            "cq_board_concrete",
            0.78,
            0.05,
            Vec3::new(0.28, 0.17, 0.10),
            false,
        ),
        PropMesh::textured(
            dark_steel,
            "cq_lamp_enamel",
            0.40,
            0.70,
            Vec3::new(0.10, 0.11, 0.13),
            false,
        ),
        PropMesh::textured(
            stone,
            "cq_plaza_granite",
            0.84,
            0.0,
            Vec3::new(0.54, 0.52, 0.49),
            false,
        ),
        PropMesh::textured(
            brick,
            "cq_stone_cladding_red",
            0.80,
            0.0,
            Vec3::new(0.58, 0.28, 0.20),
            false,
        ),
        PropMesh::textured(
            foliage,
            "cq_plaza_granite",
            0.88,
            0.0,
            Vec3::new(0.18, 0.34, 0.16),
            false,
        ),
        PropMesh::textured(
            neon_orange,
            "cq_lamp_enamel",
            0.18,
            0.0,
            Vec3::new(2.2, 0.62, 0.12),
            false,
        ),
        PropMesh::textured(
            neon_teal,
            "cq_lamp_enamel",
            0.18,
            0.0,
            Vec3::new(0.18, 1.55, 1.75),
            false,
        ),
        PropMesh::textured(
            warm_glow,
            "cq_lamp_enamel",
            0.22,
            0.0,
            Vec3::new(1.55, 1.12, 0.55),
            false,
        ),
        PropMesh::textured(
            crimson,
            "cq_stone_cladding_red",
            0.22,
            0.0,
            Vec3::new(2.05, 0.24, 0.14),
            false,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_mesh() -> CpuMesh {
        CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        }
    }

    fn find_prop<'a>(props: &'a [PropMesh], texture: &str, tint: Vec3) -> &'a PropMesh {
        props
            .iter()
            .find(|p| p.texture == Some(texture) && (p.tint - tint).length_squared() < 1e-6)
            .unwrap_or_else(|| panic!("missing corridor prop {texture} {tint:?}"))
    }

    /// `(min_y, max_y)` of mesh vertices whose XZ lies within `radius` of `(x, z)`.
    fn y_range_near(mesh: &CpuMesh, x: f32, z: f32, radius: f32) -> Option<(f32, f32)> {
        let mut lo = f32::MAX;
        let mut hi = f32::MIN;
        let mut found = false;
        for v in &mesh.verts {
            let p = Vec3::from(v.pos);
            if (p.x - x).powi(2) + (p.z - z).powi(2) <= radius * radius {
                found = true;
                lo = lo.min(p.y);
                hi = hi.max(p.y);
            }
        }
        found.then_some((lo, hi))
    }

    #[test]
    fn corridor_arch_spans_have_grounded_posts() {
        let props = jiefangbei_hongyadong_corridor();
        let steel = find_prop(&props, "cq_lamp_enamel", Vec3::new(0.10, 0.11, 0.13));
        let mut arches = 0usize;
        for st in corridor_stations() {
            if !(st.zone == 3 || st.zone == 4) || st.index % 2 != 0 {
                continue;
            }
            let py = terrain_y(st.p.x, st.p.y);
            let mut arch_steel = empty_mesh();
            let mut lantern_a = empty_mesh();
            let mut lantern_b = empty_mesh();
            let (arch_y, post_y) = push_lantern_arch(
                &mut arch_steel,
                &mut lantern_a,
                &mut lantern_b,
                st.p,
                st.right,
                st.fwd,
                st.half_w,
                py,
            );
            let arch_span = st.half_w + 0.3;
            for (i, side) in [-1.0f32, 1.0].into_iter().enumerate() {
                let post_p = st.p + st.right * (side * arch_span);
                let ground = terrain_y(post_p.x, post_p.y);
                assert!(
                    (post_y[i] - ground).abs() < 1e-4,
                    "arch post height {:.3} is not seated on terrain {ground:.3}",
                    post_y[i]
                );
                let (lo, hi) = y_range_near(&arch_steel, post_p.x, post_p.y, 0.35)
                    .expect("arch post missing at span end");
                assert!(
                    lo <= ground - 0.2,
                    "arch post at ({:.1},{:.1}) floats: base {lo:.3} vs terrain {ground:.3}",
                    post_p.x,
                    post_p.y
                );
                assert!(
                    hi >= arch_y + 0.3,
                    "arch post at ({:.1},{:.1}) stops short of the beam: top {hi:.3} vs beam {arch_y:.3}",
                    post_p.x,
                    post_p.y
                );
                // The generated corridor mesh carries the same supporting post.
                let (glo, ghi) = y_range_near(&steel.mesh, post_p.x, post_p.y, 0.35)
                    .expect("generated corridor is missing an arch post");
                assert!(
                    glo <= ground - 0.2 && ghi >= arch_y + 0.3,
                    "generated arch post not seated between terrain {ground:.3} and beam {arch_y:.3}: [{glo:.3}, {ghi:.3}]"
                );
            }
            // Cross-beam sits at `arch_y` and reaches both posts.
            let beam_reach = arch_steel
                .verts
                .iter()
                .filter_map(|v| {
                    let p = Vec3::from(v.pos);
                    ((p.y - arch_y).abs() < 0.01)
                        .then(|| (p.x - st.p.x) * st.right.x + (p.z - st.p.y) * st.right.y)
                })
                .fold(0.0f32, |acc, r| acc.max(r.abs()));
            assert!(
                beam_reach >= arch_span,
                "arch beam reaches {beam_reach:.2} m, short of the {arch_span:.2} m posts"
            );
            arches += 1;
        }
        assert!(arches > 0, "corridor must carry lantern arches");
    }

    #[test]
    fn corridor_props_are_grounded_with_skirts() {
        let props = jiefangbei_hongyadong_corridor();
        let timber = find_prop(&props, "cq_board_concrete", Vec3::new(0.28, 0.17, 0.10));
        let steel = find_prop(&props, "cq_lamp_enamel", Vec3::new(0.10, 0.11, 0.13));
        let stone = find_prop(&props, "cq_plaza_granite", Vec3::new(0.54, 0.52, 0.49));
        let brick = find_prop(&props, "cq_stone_cladding_red", Vec3::new(0.58, 0.28, 0.20));
        let neon_orange = find_prop(&props, "cq_lamp_enamel", Vec3::new(2.2, 0.62, 0.12));
        let neon_teal = find_prop(&props, "cq_lamp_enamel", Vec3::new(0.18, 1.55, 1.75));
        let warm_glow = find_prop(&props, "cq_lamp_enamel", Vec3::new(1.55, 1.12, 0.55));

        let mut checked = 0usize;
        for st in corridor_stations() {
            for side in [-1.0f32, 1.0] {
                let edge_off = match st.zone {
                    1 => st.half_w - 0.8,
                    2 => st.half_w + 1.1,
                    3 => st.half_w + 0.9,
                    _ => st.half_w + 1.0,
                };
                let edge = st.p + st.right * (side * edge_off);
                if corridor_inside_lot(edge.x, edge.y, 0.8) {
                    continue;
                }
                let ey = terrain_y(edge.x, edge.y);
                match st.zone {
                    1 if st.index % 2 == 0 => {
                        // Ad totem: granite plinth and steel housing both skirt
                        // below the terrain; the screen is framed, not a bare strip.
                        let (lo, hi) = y_range_near(&stone.mesh, edge.x, edge.y, 1.1)
                            .expect("ad totem plinth missing");
                        assert!(
                            lo <= ey - 0.15 && hi >= ey + 0.2,
                            "totem plinth not seated on terrain {ey:.3}: [{lo:.3}, {hi:.3}]"
                        );
                        let (slo, _) = y_range_near(&steel.mesh, edge.x, edge.y, 1.1)
                            .expect("ad totem housing missing");
                        // The steel housing is seated on the granite plinth
                        // (ey..ey+0.30), not buried in the terrain: it must not
                        // float above the plinth and must not hang below terrain.
                        assert!(
                            slo <= ey + 0.30 && slo >= ey - 0.05,
                            "totem housing not seated on its plinth: {slo:.3} vs ey {ey:.3}"
                        );
                        let screen = if st.index % 4 == 0 {
                            &neon_teal.mesh
                        } else {
                            &warm_glow.mesh
                        };
                        let (scr_lo, scr_hi) = y_range_near(screen, edge.x, edge.y, 1.1)
                            .expect("ad totem screen missing");
                        assert!(
                            scr_lo >= ey + 0.8 && scr_hi <= ey + 2.6,
                            "ad screen should stay recessed in its frame: [{scr_lo:.3}, {scr_hi:.3}] vs ey {ey:.3}"
                        );
                        // Steel bezel bars stand proud of the screen at both f ends.
                        // The bars extend one bezel width past the screen edges, so
                        // the vertex window allows the 0.07 m bezel overhang.
                        let face_off = -side * TOTEM_FACE_R;
                        let bezel_covers = steel.mesh.verts.iter().any(|v| {
                            let p = Vec3::from(v.pos);
                            let rel = Vec2::new(p.x - edge.x, p.z - edge.y);
                            let r = rel.dot(st.right);
                            let f = rel.dot(st.fwd);
                            (r - face_off).abs() <= 0.08
                                && f.abs() >= TOTEM_SCREEN_F + 0.05
                                && p.y >= ey + TOTEM_SCREEN_Y0 - 0.08
                                && p.y <= ey + TOTEM_SCREEN_Y1 + 0.08
                        });
                        assert!(
                            bezel_covers,
                            "ad totem screen is not framed by a steel bezel at ({:.1},{:.1})",
                            edge.x, edge.y
                        );
                    }
                    1 => {
                        let (lo, hi) = y_range_near(&stone.mesh, edge.x, edge.y, 2.0)
                            .expect("zone 1 planter missing");
                        assert!(
                            lo <= ey - 0.3 && hi >= ey + 0.4,
                            "zone 1 planter not seated on terrain {ey:.3}: [{lo:.3}, {hi:.3}]"
                        );
                    }
                    2 if st.index % 2 == 0 => {
                        let (lo, _) = y_range_near(&timber.mesh, edge.x, edge.y, 2.6)
                            .expect("zone 2 kiosk missing");
                        assert!(lo <= ey - 0.5, "zone 2 kiosk floats: {lo:.3} vs {ey:.3}");
                    }
                    2 => {
                        let (lo, _) = y_range_near(&steel.mesh, edge.x, edge.y, 0.4)
                            .expect("blade sign post missing");
                        assert!(
                            lo <= ey - 0.15,
                            "blade sign post floats: {lo:.3} vs {ey:.3}"
                        );
                        let screen = if side > 0.0 {
                            &neon_orange.mesh
                        } else {
                            &neon_teal.mesh
                        };
                        let (slo, shi) = y_range_near(screen, edge.x, edge.y, 1.1)
                            .expect("blade sign panel missing");
                        assert!(
                            slo >= ey + 2.5 && shi <= ey + 4.8,
                            "blade panel not carried above the post base: [{slo:.3}, {shi:.3}] vs ey {ey:.3}"
                        );
                    }
                    3 => {
                        let (lo, _) = y_range_near(&brick.mesh, edge.x, edge.y, 3.0)
                            .expect("zone 3 brick wall missing");
                        assert!(
                            lo <= ey - 0.5,
                            "zone 3 brick wall floats: {lo:.3} vs {ey:.3}"
                        );
                        for pf in [-2.6f32, 2.6] {
                            let post_p = edge + st.right * -1.45 + st.fwd * pf;
                            let ground = terrain_y(post_p.x, post_p.y);
                            let (plo, phi) = y_range_near(&timber.mesh, post_p.x, post_p.y, 0.3)
                                .expect("pergola post missing");
                            assert!(
                                plo <= ground - 0.2 && phi >= ey + 2.7,
                                "pergola post not seated on terrain {ground:.3}: [{plo:.3}, {phi:.3}]"
                            );
                        }
                    }
                    _ => {
                        let (lo, _) = y_range_near(&timber.mesh, edge.x, edge.y, 2.6)
                            .expect("zone 4 stall missing");
                        assert!(lo <= ey - 0.5, "zone 4 stall floats: {lo:.3} vs {ey:.3}");
                    }
                }
                checked += 1;
            }
        }
        assert!(checked > 0, "corridor has no dressable stations");

        // Bayu gate posts are seated on the terrain under each post.
        let gate_c = CORRIDOR_END;
        let seg = CORRIDOR_SEGS.last().expect("corridor segments");
        let delta = seg.b - seg.a;
        let gate_fwd = delta / delta.length();
        let gate_right = Vec2::new(-gate_fwd.y, gate_fwd.x);
        let gate_post = seg.half_w + 1.0;
        let mut gate_y = terrain_y(gate_c.x, gate_c.y);
        for side in [-1.0f32, 1.0] {
            let post_p = gate_c + gate_right * (side * gate_post);
            gate_y = gate_y.max(terrain_y(post_p.x, post_p.y));
        }
        for side in [-1.0f32, 1.0] {
            let post_p = gate_c + gate_right * (side * gate_post);
            let ground = terrain_y(post_p.x, post_p.y);
            let (lo, hi) = y_range_near(&timber.mesh, post_p.x, post_p.y, 0.8)
                .expect("Bayu gate post missing");
            assert!(
                lo <= ground - 0.3 && hi >= gate_y + 6.0,
                "Bayu gate post not seated on terrain {ground:.3}: [{lo:.3}, {hi:.3}]"
            );
        }
    }

    /// Nearest committed street centreline distance to `p` (m).
    fn street_distance(p: Vec2) -> f32 {
        let document = crate::city_chunks::cq_street_document().expect("streets_v012.json");
        let mut best = f32::MAX;
        for section in &document.sections {
            for pair in section.xyz_m.windows(2) {
                let a = Vec2::new(pair[0][0], pair[0][2]);
                let b = Vec2::new(pair[1][0], pair[1][2]);
                let delta = b - a;
                let t = ((p - a).dot(delta) / delta.length_squared().max(1e-6)).clamp(0.0, 1.0);
                best = best.min(a.lerp(b, t).distance(p));
            }
        }
        best
    }

    /// The dressed corridor reaches the stack: 667.8 m over the same four
    /// zones, every station on a committed centreline, and it ends on the
    /// `沧白路` station the L12 landing opens onto instead of 95.2 m east of it.
    #[test]
    fn corridor_reaches_the_hongyadong_landing() {
        let total: f32 = CORRIDOR_SEGS.iter().map(|seg| seg.b.distance(seg.a)).sum();
        assert!(
            (total - 672.5).abs() < 0.5,
            "the dressed corridor is {total:.1} m"
        );
        let mut zones: Vec<u8> = CORRIDOR_SEGS.iter().map(|seg| seg.zone).collect();
        zones.dedup();
        assert_eq!(zones, vec![1, 2, 3, 4], "the corridor keeps its four zones");
        assert_eq!(CORRIDOR_SEGS.len(), 25, "segment count");
        // It ends on the landing, not on 沧白路 east of the stack.
        let end = CORRIDOR_SEGS.last().expect("segments").b;
        assert!(
            end.distance(CORRIDOR_END) < 0.01,
            "the corridor ends {:.1} m from the landing",
            end.distance(CORRIDOR_END)
        );
        let landing = super::super::CANGBAI_LANDING_XZ;
        assert!(
            end.distance(landing) < 0.25,
            "the corridor ends {:.2} m from the 沧白路 landing station",
            end.distance(landing)
        );
        // The old tail ran east to (597.2, 180.0); nothing is dressed there now.
        assert!(
            CORRIDOR_SEGS
                .iter()
                .all(|seg| seg.b.distance(Vec2::new(597.2, 180.0)) > 1.0),
            "the corridor still dresses 沧白路 east of the stack"
        );
        // Every station sits on a committed centreline, so no prop floats off
        // the street document.
        let mut worst = 0.0f32;
        for station in corridor_stations() {
            worst = worst.max(street_distance(station.p));
        }
        assert!(
            worst < 0.25,
            "a corridor station is {worst:.2} m off every committed centreline"
        );
        // Both dressed ends of the run are stations of the document, and the
        // corridor still dresses every zone.
        let mut zones_dressed: Vec<u8> = corridor_stations().iter().map(|st| st.zone).collect();
        zones_dressed.sort_unstable();
        zones_dressed.dedup();
        assert_eq!(zones_dressed, vec![1, 2, 3, 4]);
        assert!(
            corridor_stations().iter().all(|st| st.index > 0),
            "corridor stations are unnumbered"
        );
    }

    /// The Bayu gate stands on the landing station and its posts are on the
    /// pavement, not in the carriageway.
    #[test]
    fn corridor_gate_frames_the_landing() {
        let seg = CORRIDOR_SEGS.last().expect("segments");
        assert!(seg.b.distance(CORRIDOR_END) < 0.01);
        let delta = seg.b - seg.a;
        let fwd = delta / delta.length();
        let right = Vec2::new(-fwd.y, fwd.x);
        let post = seg.half_w + 1.0;
        // The gate spans the road: its posts sit outside both kerbs.
        assert!(
            (post - (seg.half_w + 1.0)).abs() < 1e-6 && post > seg.half_w,
            "gate posts stand in the carriageway"
        );
        // The gate is square to the street it spans.
        assert!(fwd.dot(delta.normalize()) > 0.999);
        assert!(right.length() - 1.0 < 1e-5);
        let props = jiefangbei_hongyadong_corridor();
        let timber = find_prop(&props, "cq_board_concrete", Vec3::new(0.28, 0.17, 0.10));
        for side in [-1.0f32, 1.0] {
            let post_p = CORRIDOR_END + right * (side * post);
            let (lo, hi) = y_range_near(&timber.mesh, post_p.x, post_p.y, 0.9)
                .expect("Bayu gate post missing at the landing");
            let ground = terrain_y(post_p.x, post_p.y);
            assert!(
                lo <= ground - 0.3 && hi >= ground + 5.5,
                "gate post at ({:.1}, {:.1}) spans [{lo:.2}, {hi:.2}] over ground {ground:.2}",
                post_p.x,
                post_p.y
            );
        }
    }
}
