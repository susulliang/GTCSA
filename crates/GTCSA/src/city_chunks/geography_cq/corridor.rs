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

    // Exact centerlines & half-widths sampled directly from `streets_v012.json`
    // (Minzu Rd -> Linjiang Branch Rd -> Cangbai Rd -> Hongyadong 11F).
    struct Seg {
        a: Vec2,
        b: Vec2,
        half_w: f32,
        zone: u8,
    }
    let segs: &[Seg] = &[
        // Zone 1: Minzu Rd (民族路, 30 m wide) luxury CBD corridor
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
            b: Vec2::new(555.2, 418.4),
            half_w: 15.0,
            zone: 1,
        },
        // Zone 2: Linjiang Branch Rd (临江支路, 7–14 m wide) local food/neon district
        Seg {
            a: Vec2::new(555.2, 418.4),
            b: Vec2::new(564.7, 378.1),
            half_w: 5.0,
            zone: 2,
        },
        Seg {
            a: Vec2::new(564.7, 378.1),
            b: Vec2::new(550.1, 352.8),
            half_w: 7.0,
            zone: 2,
        },
        Seg {
            a: Vec2::new(550.1, 352.8),
            b: Vec2::new(540.8, 336.4),
            half_w: 7.0,
            zone: 2,
        },
        Seg {
            a: Vec2::new(540.8, 336.4),
            b: Vec2::new(523.3, 317.4),
            half_w: 7.0,
            zone: 2,
        },
        Seg {
            a: Vec2::new(523.3, 317.4),
            b: Vec2::new(501.0, 305.7),
            half_w: 7.0,
            zone: 2,
        },
        Seg {
            a: Vec2::new(501.0, 305.7),
            b: Vec2::new(467.4, 297.7),
            half_w: 7.0,
            zone: 2,
        },
        Seg {
            a: Vec2::new(467.4, 297.7),
            b: Vec2::new(444.3, 297.7),
            half_w: 7.0,
            zone: 2,
        },
        Seg {
            a: Vec2::new(444.3, 297.7),
            b: Vec2::new(424.5, 280.7),
            half_w: 7.0,
            zone: 2,
        },
        // Zone 3: Cangbai Rd West (沧白路, 14 m wide) Daijiaxiang red-brick café & lantern alley
        Seg {
            a: Vec2::new(424.5, 280.7),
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
        // Zone 4: Cangbai Rd -> Hongyadong 11F (沧白路, 14 m wide) night-market & Bayu gate
        Seg {
            a: Vec2::new(508.2, 213.6),
            b: Vec2::new(544.8, 198.0),
            half_w: 7.0,
            zone: 4,
        },
        Seg {
            a: Vec2::new(544.8, 198.0),
            b: Vec2::new(597.2, 180.0),
            half_w: 7.0,
            zone: 4,
        },
    ];

    let lots = lots();
    let is_inside_lot = |x: f32, z: f32, pad: f32| -> bool {
        lots.chunks.iter().flat_map(|c| c.lots.iter()).any(|r| {
            let dx = x - r.center[0];
            let dz = z - r.center[1];
            let (s, c) = (-r.yaw_rad).sin_cos();
            let lx = dx * c - dz * s;
            let lz = dx * s + dz * c;
            lx.abs() < r.size[0] * 0.5 + pad && lz.abs() < r.size[1] * 0.5 + pad
        })
    };

    // Walk every real road segment and dress BOTH sidewalks according to its zone
    let mut prop_idx = 0usize;
    for seg in segs {
        let a = seg.a;
        let b = seg.b;
        let delta = b - a;
        let len = delta.length();
        if len < 1.0 {
            continue;
        }
        let fwd = delta / len;
        let right = Vec2::new(-fwd.y, fwd.x);
        let steps = (len / 16.0).floor().max(1.0) as usize;
        let ds = len / steps as f32;
        let zone = seg.zone;
        let half_w = seg.half_w;

        for k in 0..steps {
            let s = (k as f32 + 0.5) * ds;
            let p = a + fwd * s;
            let py = terrain_y(p.x, p.y);
            prop_idx += 1;

            // Curbside props on both left & right sidewalks relative to TRUE road half_w
            for side in [-1.0f32, 1.0] {
                let edge_off = match zone {
                    1 => half_w - 0.8, // right along the wide Minzu Rd curb edge
                    2 => half_w + 1.1, // sidewalk kiosks & signs
                    3 => half_w + 0.9, // Daijiaxiang café walls & pergolas
                    _ => half_w + 1.0, // Cangbai Rd night-market stalls
                };
                let edge = p + right * (side * edge_off);
                if is_inside_lot(edge.x, edge.y, 0.8) {
                    continue;
                }
                let ey = terrain_y(edge.x, edge.y);
                match zone {
                    1 => {
                        // Modern CBD: sleek illuminated digital ad totem & granite bollard
                        if prop_idx % 2 == 0 {
                            push_local_box(
                                &mut dark_steel,
                                edge,
                                right,
                                fwd,
                                -0.22,
                                0.22,
                                -0.80,
                                0.80,
                                ey - 1.2,
                                ey + 3.0,
                                1.5,
                            );
                            let face_off = -side * 0.24;
                            push_local_box(
                                if prop_idx % 4 == 0 {
                                    &mut neon_teal
                                } else {
                                    &mut warm_glow
                                },
                                edge,
                                right,
                                fwd,
                                face_off - 0.04,
                                face_off + 0.04,
                                -0.64,
                                0.64,
                                ey + 0.7,
                                ey + 2.7,
                                1.0,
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
                            // Vertical neon street blade sign
                            push_local_box(
                                &mut dark_steel,
                                edge,
                                right,
                                fwd,
                                -0.15,
                                0.15,
                                -0.15,
                                0.15,
                                ey - 1.2,
                                ey + 5.0,
                                1.0,
                            );
                            push_local_box(
                                if side > 0.0 {
                                    &mut neon_orange
                                } else {
                                    &mut neon_teal
                                },
                                edge,
                                right,
                                fwd,
                                -side * 0.55 - 0.38,
                                -side * 0.55 + 0.38,
                                -0.12,
                                0.12,
                                ey + 2.7,
                                ey + 4.7,
                                1.0,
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
                let arch_span = half_w + 0.3;
                let arch_y = py + 5.8;
                for side in [-1.0f32, 1.0] {
                    let post_p = p + right * (side * arch_span);
                    let post_y = terrain_y(post_p.x, post_p.y);
                    push_local_box(
                        &mut dark_steel,
                        post_p,
                        right,
                        fwd,
                        -0.14,
                        0.14,
                        -0.14,
                        0.14,
                        post_y - 1.5,
                        arch_y + 0.4,
                        1.5,
                    );
                }
                push_local_box(
                    &mut dark_steel,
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
                        if li % 2 == 0 {
                            &mut crimson
                        } else {
                            &mut neon_orange
                        },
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
            }
        }
    }

    // Grand Bayu timber entrance archway framing Hongyadong 11F on Cangbai Rd (`544.8, 190.5`)
    let gate_c = Vec2::new(544.8, 190.5);
    let gate_fwd = Vec2::new(0.0, -1.0);
    let gate_right = Vec2::new(1.0, 0.0);
    let gate_y = terrain_y(gate_c.x, gate_c.y);
    for side in [-1.0f32, 1.0] {
        push_local_box(
            &mut timber,
            gate_c,
            gate_right,
            gate_fwd,
            side * 6.8 - 0.55,
            side * 6.8 + 0.55,
            -0.55,
            0.55,
            gate_y - 1.5,
            gate_y + 6.4,
            2.0,
        );
    }
    push_local_box(
        &mut timber,
        gate_c,
        gate_right,
        gate_fwd,
        -8.6,
        8.6,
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
        -8.9,
        8.9,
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
