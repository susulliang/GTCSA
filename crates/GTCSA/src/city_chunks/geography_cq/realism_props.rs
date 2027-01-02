//! v0.2.20 realism props & `landmark_props()` assembler.

use super::*;

/// Every second-city prop draw: the monument parts first, then the plaza and
/// the Apple Store.
/// Emit a quad whose winding and normal both point along `outward_ref`.
pub(super) fn realism_quad(out: &mut CpuMesh, c: [Vec3; 4], outward_ref: Vec3) {
    let n = (c[1] - c[0]).cross(c[2] - c[0]);
    if n.length_squared() < 1e-10 {
        return;
    }
    let n = n.normalize();
    if n.dot(outward_ref) >= 0.0 {
        monument_quad(out, c, n);
    } else {
        monument_quad(out, [c[0], c[3], c[2], c[1]], -n);
    }
}

/// General 8-sided oriented cylinder/prism between two 3D points (wheels, lattice
/// struts, lamp hardware). Winding is verified outward on every side face.
pub(super) fn realism_cyl(out: &mut CpuMesh, a: Vec3, b: Vec3, radius: f32, segs: usize) {
    use std::f32::consts::TAU;
    let axis = (b - a).normalize_or_zero();
    if axis.length_squared() < 0.5 {
        return;
    }
    let helper = if axis.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let u = axis.cross(helper).normalize_or_zero() * radius;
    let v = axis.cross(u).normalize_or_zero() * radius;
    let mid = (a + b) * 0.5;
    for i in 0..segs {
        let t0 = TAU * i as f32 / segs as f32;
        let t1 = TAU * (i + 1) as f32 / segs as f32;
        let (s0, c0) = t0.sin_cos();
        let (s1, c1) = t1.sin_cos();
        let r0 = u * c0 + v * s0;
        let r1 = u * c1 + v * s1;
        let (p00, p10) = (a + r0, b + r0);
        let (p01, p11) = (a + r1, b + r1);
        realism_quad(out, [p00, p10, p11, p01], ((p00 + p11) * 0.5) - mid);
    }
}

/// Six-faced convex box/frustum with independent bottom and top rectangles
/// (sloped car windshields, taxi cabins and sloped granite curbs).
#[allow(clippy::too_many_arguments)]
pub(super) fn realism_frustum(
    out: &mut CpuMesh,
    center: Vec2,
    right: Vec2,
    fwd: Vec2,
    r_bot: f32,
    f_bot: f32,
    r_top: f32,
    f_top: f32,
    shift_f_top: f32,
    y0: f32,
    y1: f32,
) {
    let at = |r: f32, f: f32, y: f32| {
        Vec3::new(
            center.x + right.x * r + fwd.x * f,
            y,
            center.y + right.y * r + fwd.y * f,
        )
    };
    let b = [
        at(-r_bot, -f_bot, y0),
        at(r_bot, -f_bot, y0),
        at(r_bot, f_bot, y0),
        at(-r_bot, f_bot, y0),
    ];
    let t = [
        at(-r_top, -f_top + shift_f_top, y1),
        at(r_top, -f_top + shift_f_top, y1),
        at(r_top, f_top + shift_f_top, y1),
        at(-r_top, f_top + shift_f_top, y1),
    ];
    let ctr = (b[0] + b[2] + t[0] + t[2]) * 0.25;
    let face_ctr = |c: [Vec3; 4]| (c[0] + c[1] + c[2] + c[3]) * 0.25;
    realism_quad(out, [b[0], b[1], b[2], b[3]], Vec3::new(0.0, -1.0, 0.0));
    realism_quad(out, [t[0], t[1], t[2], t[3]], Vec3::new(0.0, 1.0, 0.0));
    for quad in [
        [b[0], b[1], t[1], t[0]],
        [b[1], b[2], t[2], t[1]],
        [b[2], b[3], t[3], t[2]],
        [b[3], b[0], t[0], t[3]],
    ] {
        realism_quad(out, quad, face_ctr(quad) - ctr);
    }
}

/// One parked Chongqing vehicle built from a tapered lower body, sloped glass
/// cabin, four dark wheels and a warm roof taxi lamp where applicable.
#[allow(clippy::too_many_arguments)]
pub(super) fn push_parked_car(
    body: &mut CpuMesh,
    cabin_trim: &mut CpuMesh,
    roof_sign: &mut CpuMesh,
    cx: f32,
    cz: f32,
    fwd: Vec2,
    ground: f32,
    taxi: bool,
) {
    let center = Vec2::new(cx, cz);
    let fwd = fwd.normalize_or_zero();
    let right = Vec2::new(-fwd.y, fwd.x);
    // Wheels have radius 0.33 m and sit at `y + 0.33`, so the tyre contact
    // patch is exactly `y`: keep it on the sampled ground, never 2 cm above.
    let y = ground;
    // Lower body with subtle tumblehome taper.
    realism_frustum(
        body,
        center,
        right,
        fwd,
        0.90,
        2.22,
        0.86,
        2.10,
        0.0,
        y + 0.26,
        y + 0.84,
    );
    // Sloped cabin greenhouse (shorter front/back roof -> raked windshields).
    realism_frustum(
        cabin_trim,
        center,
        right,
        fwd,
        0.84,
        1.32,
        0.68,
        0.78,
        -0.06,
        y + 0.83,
        y + 1.44,
    );
    // Four wheels: axle along `right`, radius 0.33 m.
    for (rx, rz) in [
        (-0.82f32, -1.38f32),
        (0.82, -1.38),
        (-0.82, 1.38),
        (0.82, 1.38),
    ] {
        let p = center + right * rx + fwd * rz;
        let pa = Vec3::new(p.x - right.x * 0.11, y + 0.33, p.y - right.y * 0.11);
        let pb = Vec3::new(p.x + right.x * 0.11, y + 0.33, p.y + right.y * 0.11);
        realism_cyl(cabin_trim, pa, pb, 0.33, 10);
    }
    if taxi {
        // Roof taxi lamp base sits on the cabin roof centre.
        realism_frustum(
            roof_sign,
            center + fwd * -0.06,
            right,
            fwd,
            0.28,
            0.16,
            0.26,
            0.14,
            0.0,
            y + 1.44,
            y + 1.62,
        );
    }
}

pub(super) fn realism_prop_mesh(
    mesh: CpuMesh,
    family: &'static str,
    rough: f32,
    metal: f32,
    tint: Vec3,
) -> PropMesh {
    PropMesh::textured(mesh, family, rough, metal, tint, false)
}

/// v0.2.20 (W3/W4/W5/W6) batched street-level realism kit: cast-iron manholes and
/// slot drains, timber-and-granite bench/bin clusters, rustable utility cabinets,
/// parked Chongqing yellow taxis & MPVs aligned to live carriageway centrelines,
/// Times Square podium mullion/cornice relief, and a lattice construction crane
/// placed on a verified lot- and road-free parcel of open ground.
pub fn v0220_realism_props(deck: f32) -> Vec<PropMesh> {
    use std::f32::consts::TAU;
    let mut out = Vec::new();
    let monument = Vec2::new(MONUMENT_X, MONUMENT_Z);
    let empty = || CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };

    // --- 1. Flush cast-iron manholes & slot drains (dark iron, catches sky glint) ---
    let mut iron = empty();
    for k in 0..14 {
        let a = TAU * k as f32 / 14.0 + 0.19;
        let r = if k % 2 == 0 { 40.5 } else { 47.0 };
        let px = MONUMENT_X + a.cos() * r;
        let pz = MONUMENT_Z + a.sin() * r;
        // Keep the Apple well and Guotai stair cut completely clear.
        if (Vec2::new(px, pz) - Vec2::new(APPLE_X, APPLE_Z)).length() < APPLE_PLATFORM_R_M + 5.0
            || (px > PIT_X0 - 2.0 && px < PIT_X1 + 2.0 && pz > PIT_Z0 - 2.0 && pz < PIT_Z1 + 2.0)
        {
            continue;
        }
        prop_disc(&mut iron, px, pz, 0.42, deck + 0.022, 16, true);
        prop_annulus(&mut iron, px, pz, 0.42, 0.50, deck + 0.024, 16, true);
    }
    for k in 0..6 {
        let sx = 312.0 + k as f32 * 14.0;
        axis_box(
            &mut iron,
            Vec3::new(sx, deck + 0.018, 742.2),
            Vec3::new(sx + 4.6, deck + 0.023, 742.44),
        );
    }
    reproject_uvs(&mut iron, 0.9);
    out.push(
        PropMesh::textured(
            iron,
            "cq_painted_metal",
            0.42,
            0.78,
            Vec3::new(0.38, 0.38, 0.39),
            false,
        )
        .no_shadow(),
    );

    // --- 2. Story-cluster benches, bins and rustable utility cabinets -------------
    let mut wood = empty();
    let mut granite = empty();
    let mut cabinet_metal = empty();
    for deg in [6.0f32, 48.0, 132.0, 176.0] {
        let ang = deg.to_radians();
        let radial = Vec2::new(ang.cos(), ang.sin());
        let tangent = Vec2::new(-radial.y, radial.x);
        let base = monument + radial * 35.8;
        let bx = base.x;
        let bz = base.y;
        // Two granite trestle legs + 3 timber seat slats + timber backrest.
        for leg in [-0.72f32, 0.72] {
            let lc = Vec2::new(bx, bz) + tangent * leg;
            realism_frustum(
                &mut granite,
                lc,
                tangent,
                radial,
                0.16,
                0.24,
                0.14,
                0.22,
                0.0,
                deck,
                deck + 0.43,
            );
        }
        for s in 0..3 {
            let sc = base + radial * (-0.17 + s as f32 * 0.17);
            realism_frustum(
                &mut wood,
                sc,
                tangent,
                radial,
                0.96,
                0.07,
                0.96,
                0.07,
                0.0,
                deck + 0.43,
                deck + 0.48,
            );
        }
        // Low backrest on the outer (away from monument) side.
        let bc = base + radial * 0.27;
        realism_frustum(
            &mut wood,
            bc,
            tangent,
            radial,
            0.94,
            0.035,
            0.94,
            0.03,
            0.0,
            deck + 0.54,
            deck + 0.86,
        );
        // Dual-compartment municipal bin beside each bench (0.42 m octagon body).
        let bin_c = base + tangent * 1.65;
        oct_frustum(
            &mut cabinet_metal,
            bin_c.x,
            bin_c.y,
            0.24,
            0.24,
            deck,
            deck + 0.88,
        );
        oct_frustum(
            &mut granite,
            bin_c.x,
            bin_c.y,
            0.27,
            0.23,
            deck + 0.88,
            deck + 1.00,
        );
        // Weathered painted-steel utility cabinet behind the cluster (rustable).
        let uc = base + radial * 2.35 - tangent * 2.6;
        realism_frustum(
            &mut cabinet_metal,
            uc,
            tangent,
            radial,
            0.62,
            0.34,
            0.62,
            0.34,
            0.0,
            deck,
            deck + 1.52,
        );
        // Recessed door seam bar on cabinet face for detail.
        realism_frustum(
            &mut granite,
            uc + radial * 0.345,
            tangent,
            radial,
            0.03,
            0.012,
            0.03,
            0.012,
            0.0,
            deck + 0.12,
            deck + 1.40,
        );
    }
    reproject_uvs(&mut wood, 1.2);
    reproject_uvs(&mut granite, 1.4);
    reproject_uvs(&mut cabinet_metal, 1.5);
    out.push(PropMesh::textured(
        wood,
        "cq_tree_bark",
        0.72,
        0.0,
        Vec3::new(1.12, 0.92, 0.72),
        false,
    ));
    out.push(PropMesh::textured(
        granite,
        "cq_monument_granite",
        0.82,
        0.0,
        Vec3::new(0.52, 0.52, 0.53),
        false,
    ));
    out.push(PropMesh::textured(
        cabinet_metal,
        "cq_painted_metal",
        0.56,
        0.55,
        Vec3::new(0.46, 0.49, 0.47),
        false,
    ));

    // --- 3. Parked Chongqing yellow taxis, silver MPVs & road-edge curbs ---------
    let mut taxi_paint = empty();
    let mut silver_paint = empty();
    let mut car_trim = empty();
    let mut car_signs = empty();
    let mut curb_stone = empty();
    let mut cars_placed: Vec<Vec2> = Vec::new();
    let mut ranked: Vec<([f32; 2], [f32; 2], f32)> = carriageway_segments()
        .into_iter()
        .filter_map(|(_, a, b)| {
            let va = Vec2::new(a[0], a[1]);
            let vb = Vec2::new(b[0], b[1]);
            let len = (vb - va).length();
            let dm = ((va + vb) * 0.5 - monument).length();
            if (28.0..95.0).contains(&len) && (58.0..165.0).contains(&dm) {
                Some((a, b, dm))
            } else {
                None
            }
        })
        .collect();
    ranked.sort_by(|x, y| x.2.partial_cmp(&y.2).unwrap_or(std::cmp::Ordering::Equal));
    for (a, b, _) in ranked {
        let va = Vec2::new(a[0], a[1]);
        let vb = Vec2::new(b[0], b[1]);
        let fwd = (vb - va).normalize_or_zero();
        let right = Vec2::new(-fwd.y, fwd.x);
        let side = if cars_placed.len() % 2 == 0 {
            1.0
        } else {
            -1.0
        };
        let pos = (va + vb) * 0.5 + right * (5.4 * side);
        if (pos - Vec2::new(APPLE_X, APPLE_Z)).length() < APPLE_PLATFORM_R_M + 9.0
            || cars_placed.iter().any(|p| (p - pos).length() < 24.0)
        {
            continue;
        }
        let Some(g) = chunk_ground_y(pos.x, pos.y) else {
            continue;
        };
        let idx = cars_placed.len();
        if idx < 4 {
            push_parked_car(
                &mut taxi_paint,
                &mut car_trim,
                &mut car_signs,
                pos.x,
                pos.y,
                fwd,
                g,
                true,
            );
        } else if idx < 6 {
            push_parked_car(
                &mut silver_paint,
                &mut car_trim,
                &mut car_signs,
                pos.x,
                pos.y,
                fwd,
                g,
                false,
            );
        } else {
            break;
        }
        // 0.16 m chamfered granite curb run just outside the parked vehicle.
        let c0 = pos + right * (side * 3.6) - fwd * 7.0;
        let c1 = pos + right * (side * 3.6) + fwd * 7.0;
        let g0 = chunk_ground_y(c0.x, c0.y).unwrap_or(g);
        let g1 = chunk_ground_y(c1.x, c1.y).unwrap_or(g);
        for s in 0..10 {
            let t0 = s as f32 / 10.0;
            let t1 = (s as f32 + 0.96) / 10.0;
            let q0 = c0.lerp(c1, t0);
            let q1 = c0.lerp(c1, t1);
            let yb0 = g0 + (g1 - g0) * t0;
            let yb1 = g0 + (g1 - g0) * t1;
            let half_w = 0.18f32;
            let bot = [
                Vec3::new(q0.x - right.x * half_w, yb0 - 0.05, q0.y - right.y * half_w),
                Vec3::new(q0.x + right.x * half_w, yb0 - 0.05, q0.y + right.y * half_w),
                Vec3::new(q1.x + right.x * half_w, yb1 - 0.05, q1.y + right.y * half_w),
                Vec3::new(q1.x - right.x * half_w, yb1 - 0.05, q1.y - right.y * half_w),
            ];
            let top = [
                Vec3::new(bot[0].x, yb0 + 0.16, bot[0].z),
                Vec3::new(bot[1].x, yb0 + 0.16, bot[1].z),
                Vec3::new(bot[2].x, yb1 + 0.16, bot[2].z),
                Vec3::new(bot[3].x, yb1 + 0.16, bot[3].z),
            ];
            let ctr = (bot[0] + bot[2] + top[0] + top[2]) * 0.25;
            let fc = |c: [Vec3; 4]| (c[0] + c[1] + c[2] + c[3]) * 0.25;
            realism_quad(
                &mut curb_stone,
                [bot[0], bot[1], top[1], top[0]],
                fc([bot[0], bot[1], top[1], top[0]]) - ctr,
            );
            realism_quad(
                &mut curb_stone,
                [bot[1], bot[2], top[2], top[1]],
                fc([bot[1], bot[2], top[2], top[1]]) - ctr,
            );
            realism_quad(
                &mut curb_stone,
                [bot[2], bot[3], top[3], top[2]],
                fc([bot[2], bot[3], top[3], top[2]]) - ctr,
            );
            realism_quad(
                &mut curb_stone,
                [bot[3], bot[0], top[0], top[3]],
                fc([bot[3], bot[0], top[0], top[3]]) - ctr,
            );
            realism_quad(&mut curb_stone, top, Vec3::Y);
        }
        cars_placed.push(pos);
    }
    reproject_uvs(&mut taxi_paint, 2.0);
    reproject_uvs(&mut silver_paint, 2.0);
    reproject_uvs(&mut car_trim, 1.4);
    reproject_uvs(&mut car_signs, 0.6);
    reproject_uvs(&mut curb_stone, 1.2);
    out.push(PropMesh::textured(
        taxi_paint,
        "cq_apple_metal",
        0.26,
        0.92,
        Vec3::new(1.18, 0.80, 0.07),
        false,
    ));
    out.push(PropMesh::textured(
        silver_paint,
        "cq_apple_metal",
        0.26,
        0.92,
        Vec3::new(0.74, 0.77, 0.82),
        false,
    ));
    out.push(PropMesh::textured(
        car_trim,
        "cq_painted_metal",
        0.46,
        0.35,
        Vec3::new(0.20, 0.22, 0.25),
        false,
    ));
    out.push(PropMesh::textured(
        car_signs,
        "cq_lamp_enamel",
        0.4,
        0.0,
        Vec3::new(1.22, 1.14, 0.86),
        false,
    ));
    out.push(PropMesh::textured(
        curb_stone,
        "cq_monument_granite",
        0.84,
        0.0,
        Vec3::new(0.46, 0.46, 0.47),
        false,
    ));

    // --- 4. Construction lattice crane on verified lot- and road-free ground ----
    let lots_doc = lots();
    let road_segs = carriageway_segments();
    let mut crane_site: Option<Vec2> = None;
    'site: for ix in 0..16 {
        for iz in 0..14 {
            let x = 455.0 + ix as f32 * 13.0;
            let z = 545.0 + iz as f32 * 13.0;
            let p = Vec2::new(x, z);
            if (p - monument).length() < 135.0 {
                continue;
            }
            let lot_clear = lots_doc.chunks.iter().flat_map(|c| &c.lots).all(|lot| {
                let lc = Vec2::new(lot.center[0], lot.center[1]);
                let clear_r = lot.size[0].max(lot.size[1]) * 0.56 + 15.0;
                (p - lc).length() > clear_r
            });
            if !lot_clear {
                continue;
            }
            let road_clear = road_segs.iter().all(|(_, ra, rb)| {
                let a = Vec2::new(ra[0], ra[1]);
                let b = Vec2::new(rb[0], rb[1]);
                let ab = b - a;
                let t = ((p - a).dot(ab) / ab.length_squared().max(1.0)).clamp(0.0, 1.0);
                (p - (a + ab * t)).length() > 17.0
            });
            if road_clear {
                crane_site = Some(p);
                break 'site;
            }
        }
    }
    if let Some(cs) = crane_site {
        if let Some(g) = chunk_ground_y(cs.x, cs.y) {
            let mut yellow = empty();
            let mut dark = empty();
            // Concrete crane pad + blue-grey site hoarding perimeter.
            let mut pad = empty();
            axis_box(
                &mut pad,
                Vec3::new(cs.x - 3.4, g - 0.2, cs.y - 3.4),
                Vec3::new(cs.x + 3.4, g + 0.45, cs.y + 3.4),
            );
            reproject_uvs(&mut pad, 1.6);
            out.push(PropMesh::textured(
                pad,
                "cq_monument_granite",
                0.9,
                0.0,
                Vec3::new(0.55, 0.55, 0.54),
                false,
            ));
            // Lattice mast: 4 legs + ring struts every 4.5 m up to 52 m.
            let mast_h = 52.0f32;
            let half = 0.95f32;
            let corners = [
                Vec2::new(-half, -half),
                Vec2::new(half, -half),
                Vec2::new(half, half),
                Vec2::new(-half, half),
            ];
            for c in corners {
                realism_cyl(
                    &mut yellow,
                    Vec3::new(cs.x + c.x, g + 0.4, cs.y + c.y),
                    Vec3::new(cs.x + c.x, g + mast_h, cs.y + c.y),
                    0.13,
                    6,
                );
            }
            let bays = (mast_h / 4.4) as usize;
            for b in 0..bays {
                let ya = g + 0.5 + b as f32 * 4.4;
                let yb = ya + 4.4;
                for k in 0..4 {
                    let ca = corners[k];
                    let cb = corners[(k + 1) % 4];
                    realism_cyl(
                        &mut yellow,
                        Vec3::new(cs.x + ca.x, ya, cs.y + ca.y),
                        Vec3::new(cs.x + cb.x, ya, cs.y + cb.y),
                        0.08,
                        5,
                    );
                    realism_cyl(
                        &mut yellow,
                        Vec3::new(cs.x + ca.x, ya, cs.y + ca.y),
                        Vec3::new(cs.x + cb.x, yb, cs.y + cb.y),
                        0.07,
                        5,
                    );
                }
            }
            // Jib (38 m toward north-west over the skyline) + counter-jib (12 m) at 52 m.
            let jib_dir = Vec3::new(-0.62, 0.0, -0.78).normalize();
            let side_dir = Vec3::new(-jib_dir.z, 0.0, jib_dir.x);
            let top_y = g + mast_h + 1.8;
            let low_y = g + mast_h - 0.4;
            let jib_len = 38.0f32;
            let counter_len = 12.0f32;
            for s in [-1.0f32, 1.0] {
                let lat = side_dir * (s * 0.85);
                realism_cyl(
                    &mut yellow,
                    Vec3::new(cs.x, low_y, cs.y) + lat,
                    Vec3::new(cs.x, low_y + 0.5, cs.y) + jib_dir * jib_len + lat * 0.25,
                    0.11,
                    5,
                );
                realism_cyl(
                    &mut yellow,
                    Vec3::new(cs.x, low_y, cs.y) + lat,
                    Vec3::new(cs.x, low_y, cs.y) - jib_dir * counter_len + lat,
                    0.11,
                    5,
                );
            }
            realism_cyl(
                &mut yellow,
                Vec3::new(cs.x, top_y + 3.2, cs.y),
                Vec3::new(cs.x, low_y + 0.5, cs.y) + jib_dir * (jib_len * 0.62),
                0.075,
                5,
            );
            realism_cyl(
                &mut yellow,
                Vec3::new(cs.x, top_y + 3.2, cs.y),
                Vec3::new(cs.x, low_y, cs.y) - jib_dir * counter_len,
                0.075,
                5,
            );
            // Apex tower peak above slewing cab.
            realism_cyl(
                &mut yellow,
                Vec3::new(cs.x, low_y, cs.y),
                Vec3::new(cs.x, top_y + 3.4, cs.y),
                0.22,
                6,
            );
            // Hoist cable + concrete counterweight block on counter-jib.
            let tip = Vec3::new(cs.x, low_y + 0.5, cs.y) + jib_dir * (jib_len * 0.78);
            realism_cyl(
                &mut dark,
                tip,
                Vec3::new(tip.x, tip.y - 26.0, tip.z),
                0.045,
                4,
            );
            axis_box(
                &mut dark,
                Vec3::new(
                    cs.x - jib_dir.x * 10.5 - 1.3,
                    low_y - 2.4,
                    cs.y - jib_dir.z * 10.5 - 1.3,
                ),
                Vec3::new(
                    cs.x - jib_dir.x * 10.5 + 1.3,
                    low_y + 0.2,
                    cs.y - jib_dir.z * 10.5 + 1.3,
                ),
            );
            reproject_uvs(&mut yellow, 1.5);
            reproject_uvs(&mut dark, 1.2);
            out.push(PropMesh::textured(
                yellow,
                "cq_apple_metal",
                0.30,
                0.75,
                Vec3::new(1.16, 0.76, 0.10),
                false,
            ));
            out.push(PropMesh::textured(
                dark,
                "cq_painted_metal",
                0.62,
                0.55,
                Vec3::new(0.38, 0.38, 0.40),
                false,
            ));
        }
    }
    out
}

pub fn landmark_props() -> Vec<PropMesh> {
    let mut out = monument_meshes();
    let deck = plaza_deck();
    out.extend(sunken_court(deck));
    out.extend(apple_store(deck));
    out.extend(plaza_props(deck));
    out.extend(facade_dressing());
    out.extend(cbd_four_landmarks(deck));
    out.extend(chongqing_art_museum(deck));
    out.extend(hongyadong_complex());
    // v0.4.1 vertical stream: the river-landing lift core under the stack and the
    // 千厮门大桥 south approach bore that finally ties the deck to 沧白路.
    out.extend(super::hyd_vertical::vertical_props());
    out.extend(super::qiansimen_approach::approach_props());
    out.extend(super::qiansimen_bridge::qiansimen_bridge());
    // v0.4.1: the 解放碑 -> 洪崖洞 corridor frontage is a real building row, not
    // a placeholder block; its cladding is authored by `corridor_frontage`.
    out.extend(corridor_frontage_facades());
    out.extend(jiefangbei_hongyadong_corridor());
    out.extend(steep_alley_stairs());
    out.extend(v0220_realism_props(deck));
    // v0.3.1 WS-P2D: deterministic district prop scatter (benches, bins,
    // bollards, planters, e-bikes, bike docks, vending, stalls, umbrellas,
    // utility boxes, cones, barriers, sign stands, cables/laundry, neon
    // boards, info totems), merged into a handful of material-bucket draws.
    out.extend(crate::city_chunks::prop_scatter::scattered_props());
    out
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

    fn min_y(mesh: &CpuMesh) -> f32 {
        mesh.verts.iter().map(|v| v.pos[1]).fold(f32::MAX, f32::min)
    }

    #[test]
    fn parked_car_wheels_sit_on_sampled_ground() {
        let ground = 42.0f32;
        let mut body = empty_mesh();
        let mut trim = empty_mesh();
        let mut sign = empty_mesh();
        push_parked_car(
            &mut body,
            &mut trim,
            &mut sign,
            10.0,
            20.0,
            Vec2::new(1.0, 0.0),
            ground,
            true,
        );
        // The lower body rides on 0.26 m ground clearance above the wheel
        // contact patch; the wheels in `trim` are the parts that touch the
        // sampled ground, and the roof taxi lamp rides on the cabin roof.
        let body_lo = min_y(&body);
        assert!(
            (body_lo - (ground + 0.26)).abs() <= 0.01,
            "body min_y {body_lo:.3} is not at the 0.26 m ride height over {ground:.3}"
        );
        let trim_lo = min_y(&trim);
        assert!(
            (trim_lo - ground).abs() <= 0.02,
            "tyre contact patch {trim_lo:.3} is not seated on ground {ground:.3}"
        );
        // The roof taxi lamp rides on the cabin roof.
        assert!(sign.verts.iter().any(|v| v.pos[1] > ground + 1.4));
    }

    #[test]
    fn plaza_street_clusters_are_grounded_on_deck() {
        let deck = plaza_deck();
        let props = v0220_realism_props(deck);
        let find = |tint: Vec3| {
            props
                .iter()
                .find(|p| (p.tint - tint).length_squared() < 1e-6)
                .unwrap_or_else(|| panic!("missing realism prop {tint:?}"))
        };
        let wood = find(Vec3::new(1.12, 0.92, 0.72));
        let granite = find(Vec3::new(0.52, 0.52, 0.53));
        let cabinet = find(Vec3::new(0.46, 0.49, 0.47));

        // Bench legs, bin lids and utility cabinets stand directly on the deck.
        for (name, mesh) in [("granite", &granite.mesh), ("cabinet", &cabinet.mesh)] {
            let lo = min_y(mesh);
            assert!(
                (lo - deck).abs() <= 0.02,
                "{name} base {lo:.3} is not grounded on deck {deck:.3}"
            );
        }
        // Timber slats sit on the grounded granite legs (never floating).
        let wood_lo = min_y(&wood.mesh);
        assert!(
            wood_lo >= deck + 0.30 && wood_lo <= deck + 0.50,
            "bench timber slats at {wood_lo:.3} are detached from the deck {deck:.3}"
        );
    }
}
