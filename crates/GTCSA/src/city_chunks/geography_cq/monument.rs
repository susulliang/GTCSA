//! Liberation Monument (`解放碑`) procedural geometry.

use super::*;

/// Apothem (centre-to-face distance) of the eight-sided shaft.
///
/// The reference photograph reads far slimmer than the old 2.12 m shaft: at
/// 1.86 m the plinth-to-shaft ratio lands on the photo's 1.45, and the shaft
/// stops looking like a cylinder from the plaza edge.
pub(super) const SHAFT_APOTHEM: f32 = 1.86;
/// Shaft foot and head, measured from the plaza.
pub(super) const SHAFT_Y0: f32 = 3.10;
pub(super) const SHAFT_Y1: f32 = 19.30;
/// Thin dark cornice that closes the shaft and opens the clock stage.
pub(super) const SHAFT_CORNICE_Y1: f32 = 19.42;
/// The dark enamel clock band sits directly under the crown moulding, one
/// stage between the shaft cornice and the dome. The old band started 2.5 m
/// lower and carried the gallery roof, which made the crown read bottom-heavy
/// against the photo's single slender silhouette.
pub(super) const CLOCK_BAND_Y1: f32 = 21.10;
pub(super) const CLOCK_BAND_APOTHEM: f32 = 2.02;
/// Centre of the four clock faces inside the band.
pub(super) const CLOCK_CENTRE_Y: f32 = 20.26;
/// Enamel dial radius; the gilded bezel runs a further 0.14 m out.
pub(super) const CLOCK_DIAL_R_M: f32 = 0.64;

pub(super) fn monument_vertex(pos: Vec3, normal: Vec3) -> Vertex {
    Vertex {
        pos: pos.to_array(),
        normal: normal.to_array(),
        uv: [0.0, 0.0],
        tangent: [1.0, 0.0, 0.0, 1.0],
    }
}

/// One quad with a caller-supplied outward normal.
///
/// Winding is normalised afterwards by [`repair_winding`], so callers only have
/// to get the normal right; the dark-navy-face regression came from guessing
/// the winding per part.
pub(super) fn monument_quad(out: &mut CpuMesh, corners: [Vec3; 4], normal: Vec3) {
    let base = out.verts.len() as u32;
    for pos in corners {
        out.verts.push(monument_vertex(pos, normal));
    }
    out.indices
        .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// Regular octagon whose flat faces sit on the axes, so the +Z and +X elevations
/// are panels rather than corners. `apothem` is the centre-to-face distance.
pub(super) fn oct_ring(out: &mut CpuMesh, cx: f32, cz: f32, apothem: f32, y0: f32, y1: f32) {
    use std::f32::consts::{FRAC_PI_4, PI};
    let radius = apothem / (PI / 8.0).cos();
    for k in 0..8 {
        let a0 = PI / 8.0 + k as f32 * FRAC_PI_4;
        let a1 = a0 + FRAC_PI_4;
        let mid = (a0 + a1) * 0.5;
        let at = |a: f32, y: f32| Vec3::new(cx + a.cos() * radius, y, cz + a.sin() * radius);
        monument_quad(
            out,
            [at(a0, y0), at(a1, y0), at(a1, y1), at(a0, y1)],
            Vec3::new(mid.cos(), 0.0, mid.sin()),
        );
    }
}

/// Faceted band that tapers from `a0` to `a1` between `y0` and `y1` — the dome.
pub(super) fn oct_frustum(out: &mut CpuMesh, cx: f32, cz: f32, a0: f32, a1: f32, y0: f32, y1: f32) {
    use std::f32::consts::{FRAC_PI_4, PI};
    if a1 <= 0.01 {
        return;
    }
    // Equal elevations form a horizontal tread or soffit.
    let rise = y1 - y0;
    for k in 0..8 {
        let a0a = PI / 8.0 + k as f32 * FRAC_PI_4;
        let a1a = a0a + FRAC_PI_4;
        let mid = (a0a + a1a) * 0.5;
        let at = |a: f32, apothem: f32, y: f32| {
            let radius = apothem / (PI / 8.0).cos();
            Vec3::new(cx + a.cos() * radius, y, cz + a.sin() * radius)
        };
        let normal = Vec3::new(mid.cos() * rise, a0 - a1, mid.sin() * rise).normalize();
        monument_quad(
            out,
            [
                at(a0a, a0, y0),
                at(a1a, a0, y0),
                at(a1a, a1, y1),
                at(a0a, a1, y1),
            ],
            normal,
        );
    }
}

/// Flat octagonal lid (fan) closing the top of a ring.
pub(super) fn oct_lid(out: &mut CpuMesh, cx: f32, cz: f32, apothem: f32, y: f32) {
    use std::f32::consts::{FRAC_PI_4, PI};
    let radius = apothem / (PI / 8.0).cos();
    let normal = Vec3::Y;
    let centre = out.verts.len() as u32;
    out.verts
        .push(monument_vertex(Vec3::new(cx, y, cz), normal));
    let first = out.verts.len() as u32;
    for k in 0..8 {
        let a = PI / 8.0 + k as f32 * FRAC_PI_4;
        out.verts.push(monument_vertex(
            Vec3::new(cx + a.cos() * radius, y, cz + a.sin() * radius),
            normal,
        ));
    }
    for k in 0..8u32 {
        out.indices
            .extend_from_slice(&[centre, first + k, first + (k + 1) % 8]);
    }
}

/// Inward-facing octagonal wall lining so breaches and bottom edges show solid
/// interior masonry thickness instead of invisible back-culled space.
pub(super) fn oct_ring_inward(out: &mut CpuMesh, cx: f32, cz: f32, apothem: f32, y0: f32, y1: f32) {
    use std::f32::consts::{FRAC_PI_4, PI};
    let radius = apothem / (PI / 8.0).cos();
    for k in 0..8 {
        let a0 = PI / 8.0 + k as f32 * FRAC_PI_4;
        let a1 = a0 + FRAC_PI_4;
        let mid = (a0 + a1) * 0.5;
        let at = |a: f32, y: f32| Vec3::new(cx + a.cos() * radius, y, cz + a.sin() * radius);
        monument_quad(
            out,
            [at(a1, y0), at(a0, y0), at(a0, y1), at(a1, y1)],
            Vec3::new(-mid.cos(), 0.0, -mid.sin()),
        );
    }
}

/// Downward-facing octagonal soffit / floor cap closing the underside of a ring.
pub(super) fn oct_lid_down(out: &mut CpuMesh, cx: f32, cz: f32, apothem: f32, y: f32) {
    use std::f32::consts::{FRAC_PI_4, PI};
    let radius = apothem / (PI / 8.0).cos();
    let normal = Vec3::NEG_Y;
    let centre = out.verts.len() as u32;
    out.verts
        .push(monument_vertex(Vec3::new(cx, y, cz), normal));
    let first = out.verts.len() as u32;
    for k in 0..8 {
        let a = PI / 8.0 + k as f32 * FRAC_PI_4;
        out.verts.push(monument_vertex(
            Vec3::new(cx + a.cos() * radius, y, cz + a.sin() * radius),
            normal,
        ));
    }
    for k in 0..8u32 {
        out.indices
            .extend_from_slice(&[centre, first + (k + 1) % 8, first + k]);
    }
}

/// Horizontal octagonal rim capping the wall thickness between `inner_a` and `outer_a`.
pub(super) fn oct_annulus(
    out: &mut CpuMesh,
    cx: f32,
    cz: f32,
    inner_a: f32,
    outer_a: f32,
    y: f32,
    up: bool,
) {
    use std::f32::consts::{FRAC_PI_4, PI};
    let ri = inner_a / (PI / 8.0).cos();
    let ro = outer_a / (PI / 8.0).cos();
    let normal = if up { Vec3::Y } else { Vec3::NEG_Y };
    for k in 0..8 {
        let a0 = PI / 8.0 + k as f32 * FRAC_PI_4;
        let a1 = a0 + FRAC_PI_4;
        let p0 = Vec3::new(cx + a0.cos() * ri, y, cz + a0.sin() * ri);
        let p1 = Vec3::new(cx + a1.cos() * ri, y, cz + a1.sin() * ri);
        let p2 = Vec3::new(cx + a1.cos() * ro, y, cz + a1.sin() * ro);
        let p3 = Vec3::new(cx + a0.cos() * ro, y, cz + a0.sin() * ro);
        if up {
            monument_quad(out, [p0, p1, p2, p3], normal);
        } else {
            monument_quad(out, [p3, p2, p1, p0], normal);
        }
    }
}

/// Axis-aligned box without its floor face (steps, cheeks, rails).
pub(super) fn axis_box(out: &mut CpuMesh, min: Vec3, max: Vec3) {
    let (x0, y0, z0) = (min.x, min.y, min.z);
    let (x1, y1, z1) = (max.x, max.y, max.z);
    for (corners, normal) in [
        (
            [
                Vec3::new(x0, y0, z1),
                Vec3::new(x1, y0, z1),
                Vec3::new(x1, y1, z1),
                Vec3::new(x0, y1, z1),
            ],
            Vec3::Z,
        ),
        (
            [
                Vec3::new(x1, y0, z0),
                Vec3::new(x0, y0, z0),
                Vec3::new(x0, y1, z0),
                Vec3::new(x1, y1, z0),
            ],
            Vec3::NEG_Z,
        ),
        (
            [
                Vec3::new(x1, y0, z1),
                Vec3::new(x1, y0, z0),
                Vec3::new(x1, y1, z0),
                Vec3::new(x1, y1, z1),
            ],
            Vec3::X,
        ),
        (
            [
                Vec3::new(x0, y0, z0),
                Vec3::new(x0, y0, z1),
                Vec3::new(x0, y1, z1),
                Vec3::new(x0, y1, z0),
            ],
            Vec3::NEG_X,
        ),
        (
            [
                Vec3::new(x0, y1, z0),
                Vec3::new(x1, y1, z0),
                Vec3::new(x1, y1, z1),
                Vec3::new(x0, y1, z1),
            ],
            Vec3::Y,
        ),
    ] {
        monument_quad(out, corners, normal);
    }
}

/// Box rotated about Y: `yaw` points its `half_d` axis outward.
pub(super) fn yaw_box(
    out: &mut CpuMesh,
    cx: f32,
    cz: f32,
    y0: f32,
    y1: f32,
    half_w: f32,
    half_d: f32,
    yaw: f32,
) {
    let (sin, cos) = yaw.sin_cos();
    let at = |u: f32, d: f32, y: f32| Vec3::new(cx - sin * u + cos * d, y, cz + cos * u + sin * d);
    let radial = Vec3::new(cos, 0.0, sin);
    let tangent = Vec3::new(-sin, 0.0, cos);
    let (w, d) = (half_w, half_d);
    for (corners, normal) in [
        (
            [at(-w, d, y0), at(w, d, y0), at(w, d, y1), at(-w, d, y1)],
            radial,
        ),
        (
            [at(w, -d, y0), at(-w, -d, y0), at(-w, -d, y1), at(w, -d, y1)],
            -radial,
        ),
        (
            [at(w, d, y0), at(w, -d, y0), at(w, -d, y1), at(w, d, y1)],
            tangent,
        ),
        (
            [at(-w, -d, y0), at(-w, d, y0), at(-w, d, y1), at(-w, -d, y1)],
            -tangent,
        ),
        (
            [at(-w, d, y1), at(w, d, y1), at(w, -d, y1), at(-w, -d, y1)],
            Vec3::Y,
        ),
    ] {
        monument_quad(out, corners, normal);
    }
}

/// One clock face: enamel dial, gold ring, minute track, hour + minute hands.
///
/// The reference has four faces, one per cardinal elevation, so `ang` is 0,
/// PI/2, PI and 3PI/2 while `apothem` is the clock-stage face distance.
/// `dial_r` is the enamel dial radius; the bezel, ticks and hands are laid out
/// proportionally, so the face scales with the band height instead of
/// overflowing a slimmer clock stage.
pub(super) fn clock_face(
    dial: &mut CpuMesh,
    gold: &mut CpuMesh,
    ink: &mut CpuMesh,
    cx: f32,
    cz: f32,
    apothem: f32,
    ang: f32,
    centre_y: f32,
    dial_r: f32,
) {
    use std::f32::consts::TAU;
    let normal = Vec3::new(ang.cos(), 0.0, ang.sin());
    let right = Vec3::Y.cross(normal);
    let origin = Vec3::new(cx, centre_y, cz) + normal * apothem;
    let at = |u: f32, v: f32, d: f32| origin + right * u + Vec3::Y * v + normal * d;
    // Every offset below was authored for a 0.78 m dial; `k` keeps the
    // proportion when the clock stage shrinks.
    let k = (dial_r / 0.78).max(0.35);
    // Enamel dial.
    let radius = dial_r;
    let segments = 48usize;
    let centre = dial.verts.len() as u32;
    dial.verts.push(monument_vertex(at(0.0, 0.0, 0.02), normal));
    let first = dial.verts.len() as u32;
    for k2 in 0..=segments {
        let a = k2 as f32 / segments as f32 * TAU;
        dial.verts.push(monument_vertex(
            at(a.cos() * radius, a.sin() * radius, 0.02),
            normal,
        ));
    }
    for k2 in 0..segments as u32 {
        dial.indices
            .extend_from_slice(&[centre, first + k2, first + k2 + 1]);
    }
    // Turn a stepped brass profile around the dial. The inner lip meets the
    // enamel and the outer return closes against the clock tower.
    let profile = [
        (radius, 0.02),
        (radius, 0.065),
        (radius + 0.034 * k, 0.095),
        (radius + 0.105 * k, 0.095),
        (radius + 0.14 * k, 0.055),
        (radius + 0.14 * k, 0.0),
    ];
    for i in 0..segments {
        let radial = |j: usize| {
            let angle = j as f32 / segments as f32 * TAU;
            right * angle.cos() + Vec3::Y * angle.sin()
        };
        let (r0, r1) = (radial(i), radial(i + 1));
        let outward = (r0 + r1).normalize();
        for pair in profile.windows(2) {
            let [(a, da), (b, db)] = [pair[0], pair[1]];
            monument_quad(
                gold,
                [
                    origin + r0 * a + normal * da,
                    origin + r1 * a + normal * da,
                    origin + r1 * b + normal * db,
                    origin + r0 * b + normal * db,
                ],
                (normal * (b - a) + outward * (da - db)).normalize(),
            );
        }
    }
    // Minute track with longer quarter-hour batons.
    for minute in 0..60 {
        let (u, v) = (minute as f32 / 60.0 * TAU).sin_cos();
        let (inner, width) = if minute % 15 == 0 {
            (0.52, 0.038)
        } else if minute % 5 == 0 {
            (0.59, 0.030)
        } else {
            (0.68, 0.010)
        };
        let tick = |r: f32, w: f32| at((u * r - v * w) * k, (v * r + u * w) * k, 0.035);
        monument_quad(
            ink,
            [
                tick(inner, width),
                tick(inner, -width),
                tick(0.72, -width),
                tick(0.72, width),
            ],
            normal,
        );
    }
    // Twelve raised gilded hour batons sitting proud of the minute track, plus
    // a thin inner chapter ring that frames the hands like a cast bronze dial.
    for hour in 0..12 {
        let (u, v) = (hour as f32 / 12.0 * TAU).sin_cos();
        let (inner, outer, half_w) = (0.44f32, 0.58f32, 0.022f32);
        let tick = |r: f32, w: f32| at((u * r - v * w) * k, (v * r + u * w) * k, 0.048);
        monument_quad(
            gold,
            [
                tick(inner, half_w),
                tick(inner, -half_w),
                tick(outer, -half_w),
                tick(outer, half_w),
            ],
            normal,
        );
    }
    let ring_segs = 40usize;
    for i in 0..ring_segs {
        let a0 = i as f32 / ring_segs as f32 * TAU;
        let a1 = (i + 1) as f32 / ring_segs as f32 * TAU;
        let p = |a: f32, r: f32| at(a.cos() * r * k, a.sin() * r * k, 0.042);
        monument_quad(
            gold,
            [p(a0, 0.365), p(a0, 0.395), p(a1, 0.395), p(a1, 0.365)],
            normal,
        );
    }
    // Hands frozen at ten past ten, like the reference photograph. The minute
    // hand carries a short counterweight tail behind the brass pivot.
    for (length, width, angle, tail) in [
        (0.44f32, 0.055f32, -55.0f32.to_radians(), 0.0f32),
        (0.64f32, 0.045f32, 60.0f32.to_radians(), 0.14f32),
    ] {
        let (sin, cos) = angle.sin_cos();
        let (du, dv) = (sin, cos);
        let (pu, pv) = (cos, -sin);
        monument_quad(
            ink,
            [
                at(pu * width * k, pv * width * k, 0.08),
                at(-pu * width * k, -pv * width * k, 0.08),
                at(
                    du * length * k - pu * width * k,
                    dv * length * k - pv * width * k,
                    0.08,
                ),
                at(
                    du * length * k + pu * width * k,
                    dv * length * k + pv * width * k,
                    0.08,
                ),
            ],
            normal,
        );
        if tail > 0.0 {
            monument_quad(
                ink,
                [
                    at(
                        -du * tail * k - pu * width * k * 1.35,
                        -dv * tail * k - pv * width * k * 1.35,
                        0.08,
                    ),
                    at(
                        -du * tail * k + pu * width * k * 1.35,
                        -dv * tail * k + pv * width * k * 1.35,
                        0.08,
                    ),
                    at(pu * width * k * 1.35, pv * width * k * 1.35, 0.08),
                    at(-pu * width * k * 1.35, -pv * width * k * 1.35, 0.08),
                ],
                normal,
            );
        }
    }
    // Brass pivot over both hands.
    for i in 0..8 {
        let point = |j: usize| {
            let (sin, cos) = (j as f32 * TAU / 16.0).sin_cos();
            at(cos * 0.085 * k, sin * 0.085 * k, 0.10)
        };
        monument_quad(
            gold,
            [
                at(0.0, 0.0, 0.10),
                point(i * 2),
                point(i * 2 + 1),
                point(i * 2 + 2),
            ],
            normal,
        );
    }
}

/// Half-width and depth of the recessed vertical rib on every shaft face.
pub(super) const SHAFT_RIB_HALF_W: f32 = 0.30;
pub(super) const SHAFT_RIB_DEPTH: f32 = 0.16;

/// One octagonal shaft band whose faces carry a recessed vertical rib.
///
/// The face panels stay on the apothem plane and the rib is cut *into* them, so
/// the shaft reads as cream stone fluting with a shadowed slot (the reference's
/// vertical ribbing) instead of the old proud terracotta bands. The slot jambs,
/// soffit and sill go to `shadow`, which carries the darker stone tint.
pub(super) fn oct_ribbed_ring(
    face: &mut CpuMesh,
    shadow: &mut CpuMesh,
    cx: f32,
    cz: f32,
    apothem: f32,
    y0: f32,
    y1: f32,
) {
    use std::f32::consts::{FRAC_PI_4, PI};
    let half = apothem * (PI / 8.0).tan();
    for k in 0..8 {
        let a0 = PI / 8.0 + k as f32 * FRAC_PI_4;
        let mid = a0 + FRAC_PI_4 * 0.5;
        let n = Vec3::new(mid.cos(), 0.0, mid.sin());
        let t = Vec3::new(-mid.sin(), 0.0, mid.cos());
        let centre = Vec3::new(cx, 0.0, cz) + n * apothem;
        // `d` pushes a point into the wall, away from the outward normal.
        let at = |u: f32, y: f32, d: f32| centre + t * u + Vec3::Y * y - n * d;
        for (u0, u1) in [(-half, -SHAFT_RIB_HALF_W), (SHAFT_RIB_HALF_W, half)] {
            monument_quad(
                face,
                [
                    at(u0, y0, 0.0),
                    at(u1, y0, 0.0),
                    at(u1, y1, 0.0),
                    at(u0, y1, 0.0),
                ],
                n,
            );
        }
        // Back of the slot, one rib depth behind the panels.
        monument_quad(
            face,
            [
                at(-SHAFT_RIB_HALF_W, y0, SHAFT_RIB_DEPTH),
                at(SHAFT_RIB_HALF_W, y0, SHAFT_RIB_DEPTH),
                at(SHAFT_RIB_HALF_W, y1, SHAFT_RIB_DEPTH),
                at(-SHAFT_RIB_HALF_W, y1, SHAFT_RIB_DEPTH),
            ],
            n,
        );
        // Jambs.
        monument_quad(
            shadow,
            [
                at(-SHAFT_RIB_HALF_W, y0, SHAFT_RIB_DEPTH),
                at(-SHAFT_RIB_HALF_W, y0, 0.0),
                at(-SHAFT_RIB_HALF_W, y1, 0.0),
                at(-SHAFT_RIB_HALF_W, y1, SHAFT_RIB_DEPTH),
            ],
            t,
        );
        monument_quad(
            shadow,
            [
                at(SHAFT_RIB_HALF_W, y0, 0.0),
                at(SHAFT_RIB_HALF_W, y0, SHAFT_RIB_DEPTH),
                at(SHAFT_RIB_HALF_W, y1, SHAFT_RIB_DEPTH),
                at(SHAFT_RIB_HALF_W, y1, 0.0),
            ],
            -t,
        );
        // Soffit and sill closing the slot at both ends.
        monument_quad(
            shadow,
            [
                at(-SHAFT_RIB_HALF_W, y1, SHAFT_RIB_DEPTH),
                at(SHAFT_RIB_HALF_W, y1, SHAFT_RIB_DEPTH),
                at(SHAFT_RIB_HALF_W, y1, 0.0),
                at(-SHAFT_RIB_HALF_W, y1, 0.0),
            ],
            Vec3::NEG_Y,
        );
        monument_quad(
            shadow,
            [
                at(-SHAFT_RIB_HALF_W, y0, 0.0),
                at(SHAFT_RIB_HALF_W, y0, 0.0),
                at(SHAFT_RIB_HALF_W, y0, SHAFT_RIB_DEPTH),
                at(-SHAFT_RIB_HALF_W, y0, SHAFT_RIB_DEPTH),
            ],
            Vec3::Y,
        );
    }
}

/// 解放碑 parts, split by material: (mesh, solid colour, roughness, metallic).
///
/// Seven materials, all non-emissive: cream limestone, dark granite base, a
/// darker limestone for the rib shadows, the dark enamel clock band, gold trim,
/// enamel clock dials and near-black clock furniture. The massing follows the
/// reference photograph: three granite step rings, a plinth with a recessed
/// entrance, a cream shaft with recessed vertical ribs, a dark clock band with
/// four faces directly under the crown moulding, two stone moulding steps, a
/// grey-green copper dome with a short lantern, and the slim spike that tops out
/// at [`MONUMENT_HEIGHT_M`].
///
/// The reference reads as one slender silhouette: no gallery roof, a clock stage
/// only 1.7 m tall, and a dome that grows out of the moulding instead of sitting
/// on a 3.1 m hat. Those three ratios are what this pass corrects.
pub fn monument_meshes() -> Vec<PropMesh> {
    use std::f32::consts::{FRAC_PI_4, PI};
    let mut stone = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut granite = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    // The rib jambs/soffits: same limestone family, darker tint, so the fluting
    // reads as a shadowed slot rather than a painted stripe.
    let mut rib_shadow = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    // Dark enamel clock band (the reference's near-black stage).
    let mut band = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut gold = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut dial = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut ink = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    // Carved grey-granite trim: chamfered plinth cap cornice, base shoe, shaft
    // necking capital, string courses and the crown moulding. Keeps the cream
    // limestone shaft reading as carved stone with distinct horizontal breaks.
    let mut trim = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    // Carved frieze / inscription stone: a proud banded relief course around the
    // shaft foot and the backing tablet behind the gilded vertical inscription.
    let mut relief = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    // Weathered grey-green copper dome, its lantern and the slim spike.
    let mut dome = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut spike = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let my = chunk_ground_y(MONUMENT_X, MONUMENT_Z).unwrap_or(0.0);
    let (cx, cz) = (MONUMENT_X, MONUMENT_Z);

    // Stepped granite base: three shallow octagonal steps, a platform, the
    // plinth block and its cornice. The apothems follow the slimmer shaft, so
    // the plinth stays 1.5x the shaft instead of the old 1.35x on a fat post.
    // Revolve the entire profile so adjacent risers share a tread. The
    // chamfers catch light at grazing angles around the full perimeter.
    let profile = [
        (3.90, 0.00),
        (3.90, 0.17),
        (3.87, 0.20),
        (3.62, 0.20),
        (3.62, 0.37),
        (3.59, 0.40),
        (3.36, 0.40),
        (3.36, 0.57),
        (3.33, 0.60),
        (3.06, 0.60),
        (3.06, 1.16),
        (3.02, 1.20),
        (2.66, 1.20),
        (2.66, 2.80),
        (2.80, 2.86),
        (2.80, 3.04),
        (2.74, SHAFT_Y0),
    ];
    for pair in profile.windows(2) {
        let [(a, y0), (b, y1)] = [pair[0], pair[1]];
        oct_frustum(&mut granite, cx, cz, a, b, my + y0, my + y1);
    }
    oct_lid(&mut granite, cx, cz, 2.74, my + SHAFT_Y0);
    // Chamfered grey-granite trim: a proud base shoe at the plinth foot and a
    // three-step chamfered cap cornice over the plinth (bevelled ovolo, fascia,
    // weathered top chamfer) so the granite base reads as dressed stone.
    for (a, b, y0, y1) in [
        (3.06f32, 3.12f32, 0.60f32, 0.72f32),
        (3.12, 3.06, 0.72, 0.84),
        (2.66, 2.86, 2.74, 2.86),
        (2.86, 2.86, 2.86, 2.98),
        (2.86, 2.72, 2.98, 3.10),
    ] {
        oct_frustum(&mut trim, cx, cz, a, b, my + y0, my + y1);
    }
    // Carved relief frieze around all eight faces of the shaft foot: a framed
    // band with five raised relief blocks per face (inscribed stone course).
    {
        use std::f32::consts::FRAC_PI_4;
        let face_a = SHAFT_APOTHEM + 0.005;
        for k in 0..8 {
            let mid = PI / 4.0 + k as f32 * FRAC_PI_4;
            let (sin, cos) = mid.sin_cos();
            let bcx = cx + cos * face_a;
            let bcz = cz + sin * face_a;
            for (y0, y1) in [(4.02f32, 4.14f32), (4.62, 4.74)] {
                yaw_box(&mut relief, bcx, bcz, my + y0, my + y1, 0.66, 0.032, mid);
            }
            for u in [-0.48f32, -0.24, 0.0, 0.24, 0.48] {
                yaw_box(
                    &mut relief,
                    cx + cos * face_a - sin * u,
                    cz + sin * face_a + cos * u,
                    my + 4.20,
                    my + 4.56,
                    0.055,
                    0.042,
                    mid,
                );
            }
        }
    }
    // Two chamfered grey-granite string courses framing the inscription zone.
    for sy in [8.86f32, 13.30f32] {
        for (a, b, y0, y1) in [
            (SHAFT_APOTHEM, SHAFT_APOTHEM + 0.05, sy, sy + 0.07),
            (SHAFT_APOTHEM + 0.05, SHAFT_APOTHEM, sy + 0.07, sy + 0.14),
        ] {
            oct_frustum(&mut trim, cx, cz, a, b, my + y0, my + y1);
        }
    }
    // Carved capital ring under the shaft cornice (chamfered necking).
    oct_frustum(
        &mut trim,
        cx,
        cz,
        SHAFT_APOTHEM,
        SHAFT_APOTHEM + 0.13,
        my + SHAFT_Y1 - 0.26,
        my + SHAFT_Y1 - 0.12,
    );
    oct_frustum(
        &mut trim,
        cx,
        cz,
        SHAFT_APOTHEM + 0.13,
        SHAFT_APOTHEM + 0.10,
        my + SHAFT_Y1 - 0.12,
        my + SHAFT_Y1,
    );
    // Solid base closure & thick inner granite wall so blasts never reveal an empty shell.
    oct_lid_down(&mut granite, cx, cz, 3.90, my);
    oct_ring_inward(&mut granite, cx, cz, 2.15, my, my + SHAFT_Y0);
    oct_lid_down(&mut granite, cx, cz, 2.74, my + SHAFT_Y0 - 0.35);
    // South stair: seven risers from the plaza to the plinth, with cheeks.
    for i in 0..7 {
        let top = 1.20 - 0.15 * (i + 1) as f32;
        let z0 = cz + 3.06 + i as f32 * 0.34;
        axis_box(
            &mut granite,
            Vec3::new(cx - 2.55, my, z0),
            Vec3::new(cx + 2.55, my + top, z0 + 0.34),
        );
    }
    for side in [-1.0f32, 1.0] {
        let x = cx + side * 2.66;
        axis_box(
            &mut granite,
            Vec3::new(x - 0.15, my, cz + 3.06),
            Vec3::new(x + 0.15, my + 1.32, cz + 5.45),
        );
    }
    // Granite surround, inset double leaves and paired bronze pulls.
    let entrance =
        |mesh: &mut CpuMesh, x: f32, w: f32, bottom: f32, top: f32, back: f32, front: f32| {
            axis_box(
                mesh,
                Vec3::new(cx + x - w * 0.5, my + bottom, cz + back),
                Vec3::new(cx + x + w * 0.5, my + top, cz + front),
            );
        };
    entrance(&mut granite, 0.0, 1.72, 2.65, 2.79, 2.65, 2.86);
    for side in [-1.0, 1.0] {
        entrance(&mut granite, side * 0.76, 0.16, 1.20, 2.65, 2.65, 2.82);
        entrance(&mut ink, side * 0.344, 0.674, 1.20, 2.65, 2.65, 2.69);
        for (bottom, top) in [(1.28, 1.78), (1.87, 2.57)] {
            entrance(&mut band, side * 0.344, 0.54, bottom, top, 2.68, 2.71);
        }
        entrance(&mut gold, side * 0.13, 0.035, 1.90, 2.13, 2.70, 2.76);
    }

    // Slender cream shaft: ribbed panels, one recessed vertical slot per face.
    oct_ribbed_ring(
        &mut stone,
        &mut rib_shadow,
        cx,
        cz,
        SHAFT_APOTHEM,
        my + SHAFT_Y0,
        my + SHAFT_Y1,
    );
    // Inside-out masonry construction: 0.42 m thick double-walled limestone shaft,
    // inward wall lining, bottom/top wall rims, solid internal floor slabs, and a
    // central reinforced stairwell core so any breach reveals real architecture.
    let inner_shaft_a = (SHAFT_APOTHEM - 0.42).max(0.8);
    oct_ring_inward(
        &mut stone,
        cx,
        cz,
        inner_shaft_a,
        my + SHAFT_Y0,
        my + SHAFT_Y1,
    );
    oct_annulus(
        &mut stone,
        cx,
        cz,
        inner_shaft_a,
        SHAFT_APOTHEM,
        my + SHAFT_Y0,
        false,
    );
    oct_annulus(
        &mut stone,
        cx,
        cz,
        inner_shaft_a,
        SHAFT_APOTHEM,
        my + SHAFT_Y1,
        true,
    );
    oct_lid_down(&mut stone, cx, cz, SHAFT_APOTHEM, my + SHAFT_Y0);
    oct_lid(&mut stone, cx, cz, SHAFT_APOTHEM, my + SHAFT_Y1);
    // Central inner concrete/limestone stairwell core rising full shaft height.
    pub(super) const CORE_A: f32 = 0.56;
    oct_ring(
        &mut rib_shadow,
        cx,
        cz,
        CORE_A,
        my + SHAFT_Y0,
        my + SHAFT_Y1,
    );
    oct_lid_down(&mut rib_shadow, cx, cz, CORE_A, my + SHAFT_Y0);
    oct_lid(&mut rib_shadow, cx, cz, CORE_A, my + SHAFT_Y1);
    // Four internal reinforced floor slabs dividing the monument interior.
    for slab_y in [6.5f32, 10.5, 14.5, 18.0] {
        let y0 = my + slab_y;
        let y1 = y0 + 0.28;
        oct_annulus(
            &mut rib_shadow,
            cx,
            cz,
            CORE_A,
            inner_shaft_a + 0.04,
            y0,
            false,
        );
        oct_annulus(
            &mut rib_shadow,
            cx,
            cz,
            CORE_A,
            inner_shaft_a + 0.04,
            y1,
            true,
        );
        oct_ring(&mut rib_shadow, cx, cz, inner_shaft_a + 0.02, y0, y1);
    }
    // Eight proud terracotta-amber ribbed corner pilasters + tapered capitals
    // matching the reference photo's signature warm vertical stripes.
    let corner_radius = SHAFT_APOTHEM / (PI / 8.0).cos() - 0.03;
    for k in 0..8 {
        let yaw = PI / 8.0 + k as f32 * FRAC_PI_4;
        let (sin, cos) = yaw.sin_cos();
        yaw_box(
            &mut gold,
            cx + cos * corner_radius,
            cz + sin * corner_radius,
            my + SHAFT_Y0,
            my + SHAFT_Y1 - 0.9,
            0.22,
            0.20,
            yaw,
        );
        // Slightly stepped darker cap at the top of each terracotta pilaster.
        yaw_box(
            &mut gold,
            cx + cos * (corner_radius - 0.03),
            cz + sin * (corner_radius - 0.03),
            my + SHAFT_Y1 - 0.9,
            my + SHAFT_Y1,
            0.18,
            0.16,
            yaw,
        );
    }
    // Eight projecting concrete corner buttresses around the octagonal base plinth.
    for k in 0..8 {
        let yaw = PI / 8.0 + k as f32 * FRAC_PI_4;
        let (sin, cos) = yaw.sin_cos();
        let br = 2.75 / (PI / 8.0).cos() - 0.08;
        yaw_box(
            &mut granite,
            cx + cos * br,
            cz + sin * br,
            my + 0.60,
            my + SHAFT_Y0,
            0.26,
            0.34,
            yaw,
        );
    }
    // Five vertically stacked recessed rectangular windows on all 4 diagonal faces.
    for k in [1usize, 3, 5, 7] {
        let face_ang = k as f32 * FRAC_PI_4;
        let fn_dir = Vec3::new(face_ang.cos(), 0.0, face_ang.sin());
        let ft = Vec3::new(-face_ang.sin(), 0.0, face_ang.cos());
        let fc = Vec3::new(cx, 0.0, cz) + fn_dir * (SHAFT_APOTHEM + 0.015);
        for &wy in &[5.4f32, 8.6, 11.8, 15.0, 18.0] {
            let cy = my + wy;
            let hw = 0.24;
            let hh = 0.42;
            // Dark recessed window pane.
            monument_quad(
                &mut ink,
                [
                    fc - ft * hw + Vec3::Y * (cy - hh),
                    fc + ft * hw + Vec3::Y * (cy - hh),
                    fc + ft * hw + Vec3::Y * (cy + hh),
                    fc - ft * hw + Vec3::Y * (cy + hh),
                ],
                fn_dir,
            );
            // Proud light-grey concrete sill and lintel framing.
            let frame_out = fn_dir * 0.05;
            monument_quad(
                &mut granite,
                [
                    fc - ft * (hw + 0.06) + Vec3::Y * (cy - hh - 0.10) + frame_out,
                    fc + ft * (hw + 0.06) + Vec3::Y * (cy - hh - 0.10) + frame_out,
                    fc + ft * (hw + 0.06) + Vec3::Y * (cy - hh) + frame_out,
                    fc - ft * (hw + 0.06) + Vec3::Y * (cy - hh) + frame_out,
                ],
                fn_dir,
            );
            monument_quad(
                &mut granite,
                [
                    fc - ft * (hw + 0.06) + Vec3::Y * (cy + hh) + frame_out,
                    fc + ft * (hw + 0.06) + Vec3::Y * (cy + hh) + frame_out,
                    fc + ft * (hw + 0.06) + Vec3::Y * (cy + hh + 0.10) + frame_out,
                    fc - ft * (hw + 0.06) + Vec3::Y * (cy + hh + 0.10) + frame_out,
                ],
                fn_dir,
            );
        }
    }
    // Thin dark cornice closing the shaft and opening the clock band.
    oct_ring(
        &mut band,
        cx,
        cz,
        SHAFT_APOTHEM + 0.10,
        my + SHAFT_Y1,
        my + SHAFT_CORNICE_Y1,
    );

    // Clock stage: solid dark enamel masonry band with thick inner wall & caps.
    oct_ring(
        &mut band,
        cx,
        cz,
        CLOCK_BAND_APOTHEM,
        my + SHAFT_CORNICE_Y1,
        my + CLOCK_BAND_Y1,
    );
    let clock_inner_a = (CLOCK_BAND_APOTHEM - 0.38).max(0.9);
    oct_ring_inward(
        &mut band,
        cx,
        cz,
        clock_inner_a,
        my + SHAFT_CORNICE_Y1,
        my + CLOCK_BAND_Y1,
    );
    oct_lid_down(&mut band, cx, cz, CLOCK_BAND_APOTHEM, my + SHAFT_CORNICE_Y1);
    oct_lid(&mut band, cx, cz, CLOCK_BAND_APOTHEM, my + CLOCK_BAND_Y1);
    oct_annulus(
        &mut band,
        cx,
        cz,
        clock_inner_a,
        CLOCK_BAND_APOTHEM,
        my + SHAFT_CORNICE_Y1,
        false,
    );
    oct_annulus(
        &mut band,
        cx,
        cz,
        clock_inner_a,
        CLOCK_BAND_APOTHEM,
        my + CLOCK_BAND_Y1,
        true,
    );
    for k in 0..4 {
        clock_face(
            &mut dial,
            &mut gold,
            &mut ink,
            cx,
            cz,
            CLOCK_BAND_APOTHEM,
            k as f32 * FRAC_PI_4 * 2.0,
            my + CLOCK_CENTRE_Y,
            CLOCK_DIAL_R_M,
        );
    }

    // Crown moulding under the dome: two stone steps, the wider one capping the
    // clock band. The old open gallery (3.12 m slab roof over eight posts and
    // three rails) is gone: the reference photograph shows a slim moulding
    // directly under the dome, and that hat was what made the crown read wide.
    oct_ring(
        &mut trim,
        cx,
        cz,
        CLOCK_BAND_APOTHEM + 0.10,
        my + 21.10,
        my + 21.24,
    );
    oct_ring(
        &mut trim,
        cx,
        cz,
        CLOCK_BAND_APOTHEM - 0.02,
        my + 21.24,
        my + 21.36,
    );
    oct_lid(&mut trim, cx, cz, CLOCK_BAND_APOTHEM - 0.02, my + 21.36);
    oct_lid_down(&mut trim, cx, cz, CLOCK_BAND_APOTHEM + 0.10, my + 21.10);
    // Solid underside and inner lining for the copper dome.
    oct_lid_down(&mut dome, cx, cz, 2.02, my + 21.36);
    oct_ring_inward(&mut dome, cx, cz, 1.66, my + 21.36, my + 22.88);

    // Grey-green copper dome: a squat bell whose height is about 1.15x its
    // radius, which is what the photo's silhouette measures. The old dome was
    // 3.2 m tall on the same base and read as a helmet; shortening it is the
    // "smaller dome" half of the crown correction.
    for (a0, a1, y0, y1) in [
        (2.02f32, 2.01f32, 21.36f32, 21.66f32),
        (2.01, 1.97, 21.66, 21.94),
        (1.97, 1.89, 21.94, 22.24),
        (1.89, 1.77, 22.24, 22.56),
        (1.77, 1.58, 22.56, 22.88),
        (1.58, 1.32, 22.88, 23.18),
        (1.32, 1.00, 23.18, 23.44),
        (1.00, 0.62, 23.44, 23.60),
        (0.62, 0.32, 23.60, 23.66),
    ] {
        oct_frustum(&mut dome, cx, cz, a0, a1, my + y0, my + y1);
    }
    oct_lid(&mut dome, cx, cz, 0.32, my + 23.66);
    // Lantern: a short open drum with eight posts under a small copper eave. It
    // stays narrower than the dome cap, so the crown tapers instead of ending
    // on a wider hat.
    oct_ring(&mut dome, cx, cz, 0.26, my + 23.66, my + 23.78);
    for k in 0..8 {
        let ang = k as f32 * FRAC_PI_4;
        let (sin, cos) = ang.sin_cos();
        yaw_box(
            &mut dome,
            cx + cos * 0.20,
            cz + sin * 0.20,
            my + 23.78,
            my + 24.14,
            0.036,
            0.036,
            ang,
        );
    }
    oct_lid(&mut dome, cx, cz, 0.26, my + 24.14);
    oct_ring(&mut dome, cx, cz, 0.34, my + 24.14, my + 24.26);
    oct_lid(&mut dome, cx, cz, 0.34, my + 24.26);
    // Crenellated observation gallery parapet & dark window arcade around the crown.
    for k in 0..8 {
        let fa = k as f32 * FRAC_PI_4;
        let (s, c) = fa.sin_cos();
        // Dark recessed observation gallery window slot on each face.
        let fn_dir = Vec3::new(c, 0.0, s);
        let ft = Vec3::new(-s, 0.0, c);
        let wc = Vec3::new(cx, my + 22.05, cz) + fn_dir * 1.98;
        monument_quad(
            &mut ink,
            [
                wc - ft * 0.42 - Vec3::Y * 0.34,
                wc + ft * 0.42 - Vec3::Y * 0.34,
                wc + ft * 0.42 + Vec3::Y * 0.34,
                wc - ft * 0.42 + Vec3::Y * 0.34,
            ],
            fn_dir,
        );
        // Three projecting toothed battlements per parapet edge.
        for tooth in [-0.36f32, 0.0, 0.36] {
            let bp = Vec3::new(cx, my, cz) + fn_dir * 2.02 + ft * tooth;
            yaw_box(
                &mut stone,
                bp.x,
                bp.z,
                my + 22.40,
                my + 22.74,
                0.10,
                0.14,
                fa,
            );
        }
    }

    // Slim spike: a thin rod with a finial collar and a tapered tip that lands
    // exactly on MONUMENT_HEIGHT_M.
    pub(super) const ROD: f32 = 0.040;
    axis_box(
        &mut spike,
        Vec3::new(cx - ROD, my + 24.26, cz - ROD),
        Vec3::new(cx + ROD, my + 27.30, cz + ROD),
    );
    for k in 0..8 {
        let ang = k as f32 * FRAC_PI_4;
        let (sin, cos) = ang.sin_cos();
        yaw_box(
            &mut spike,
            cx + cos * 0.09,
            cz + sin * 0.09,
            my + 27.30,
            my + 27.38,
            0.018,
            0.018,
            ang,
        );
    }
    oct_frustum(&mut spike, cx, cz, 0.045, 0.012, my + 27.38, my + 27.50);
    // Four small angled anemometer / wind-vane flags mounted near the mast crown
    // (kept within +-0.22 m radius to preserve the slim-mast silhouette contract).
    for k in 0..4 {
        let ang = k as f32 * std::f32::consts::FRAC_PI_2 + 0.35;
        let (sin, cos) = ang.sin_cos();
        yaw_box(
            &mut ink,
            cx + cos * 0.16,
            cz + sin * 0.16,
            my + 26.72 + (k % 2) as f32 * 0.28,
            my + 26.94 + (k % 2) as f32 * 0.28,
            0.09,
            0.025,
            ang,
        );
    }

    // Vertical gilded inscription: one plaque per character of 人民解放纪念碑,
    // set on a dark bronze backing tablet with a carved stone surround so the
    // characters read as mounted metalwork instead of paint on the shaft.
    {
        let z = cz + SHAFT_APOTHEM + 0.016;
        monument_quad(
            &mut ink,
            [
                Vec3::new(cx - 0.27, my + 9.20, z),
                Vec3::new(cx + 0.27, my + 9.20, z),
                Vec3::new(cx + 0.27, my + 12.95, z),
                Vec3::new(cx - 0.27, my + 12.95, z),
            ],
            Vec3::Z,
        );
    }
    for k in 0..7 {
        let y0 = 9.30 + k as f32 * 0.50;
        let z = cz + SHAFT_APOTHEM + 0.036;
        monument_quad(
            &mut gold,
            [
                Vec3::new(cx - 0.20, my + y0, z),
                Vec3::new(cx + 0.20, my + y0, z),
                Vec3::new(cx + 0.20, my + y0 + 0.44, z),
                Vec3::new(cx - 0.20, my + y0 + 0.44, z),
            ],
            Vec3::Z,
        );
    }

    // Per-part UV repeat: the limestone shaft is a 1.5 m ashlar module, the rib
    // slots a tighter 0.9 m sheet so the jambs keep their own grain, and the
    // gilded trim, dome panels and enamel dials keep their tighter repeats. One
    // shared 2 m tile washed the stone joints out at eye level.
    //
    // v0.3.1 WS-P0F: the granite base is split into material zones. Horizontal
    // step treads become honed `granite_slabs` (1.2 m module) and the plinth
    // cap band `granite_pavers_herringbone` (2.4 m tile); vertical risers,
    // buttresses and the entrance surround stay on the legacy per-face
    // `cq_plaza_granite` family. All three are reprojected at their own module.
    let (granite_steps, granite_cap, granite_walls) = split_granite_zones(&granite, my);
    let mut granite = granite_walls;
    let mut granite_steps = granite_steps;
    let mut granite_cap = granite_cap;
    for (part, tile) in [
        (&mut stone, 1.5f32),
        (&mut granite, 1.5),
        (&mut granite_steps, 1.2),
        (&mut granite_cap, 2.4),
        (&mut trim, 1.2),
        (&mut relief, 1.0),
        (&mut rib_shadow, 0.9),
        (&mut band, 1.2),
        (&mut gold, 0.8),
        (&mut dial, 1.0),
        (&mut ink, 1.0),
        (&mut dome, 1.0),
        (&mut spike, 0.5),
    ] {
        repair_winding(part);
        reproject_uvs(part, tile);
    }
    let mut out = vec![
        // Warm cream limestone shaft, toned down from near-white marble so the
        // carved faces read as stone under the sunset key light.
        PropMesh::textured(
            stone,
            "cq_monument_stone",
            0.58,
            0.0,
            Vec3::new(0.76, 0.72, 0.64),
            false,
        ),
        // Cool light-mid weathered concrete base plinth, buttresses & window frames.
        PropMesh::textured(
            granite,
            "cq_plaza_granite",
            0.84,
            0.0,
            Vec3::new(0.58, 0.58, 0.56),
            false,
        ),
        // v0.3.1 WS-P0F: honed granite slab step rings (ground stack).
        PropMesh::textured(
            granite_steps,
            archetypes::GROUND_GRANITE_SLABS,
            0.72,
            0.0,
            Vec3::new(0.58, 0.58, 0.56),
            false,
        ),
        // v0.3.1 WS-P0F: granite herringbone plinth cap band (ground stack).
        PropMesh::textured(
            granite_cap,
            archetypes::GROUND_GRANITE_PAVERS_HERRINGBONE,
            0.80,
            0.0,
            Vec3::new(0.56, 0.56, 0.54),
            false,
        ),
        // v0.3.1 WS-P2C: dressed grey-granite trim (chamfered plinth cornice,
        // base shoe, string courses, shaft capital, crown moulding).
        PropMesh::textured(
            trim,
            "cq_monument_granite",
            0.66,
            0.0,
            Vec3::new(0.44, 0.42, 0.39),
            false,
        ),
        // v0.3.1 WS-P2C: carved relief frieze and inscription course stone.
        PropMesh::textured(
            relief,
            "cq_monument_marble",
            0.54,
            0.0,
            Vec3::new(0.68, 0.64, 0.56),
            false,
        ),
        // Recessed rib slots & inner core: darker warm grey-beige limestone.
        PropMesh::textured(
            rib_shadow,
            "cq_monument_stone",
            0.70,
            0.0,
            Vec3::new(0.50, 0.47, 0.42),
            false,
        ),
        // Dark enamel clock band (the reference's near-black clock stage).
        PropMesh::textured(
            band,
            "cq_monument_band",
            0.46,
            0.05,
            Vec3::new(0.27, 0.28, 0.31),
            false,
        ),
        // Warm terracotta-amber ochre corner pilasters & trim.
        PropMesh::textured(
            gold,
            "cq_apple_metal",
            0.62,
            0.12,
            Vec3::new(0.84, 0.44, 0.20),
            false,
        ),
        PropMesh::textured(
            dial,
            "cq_lamp_enamel",
            0.34,
            0.0,
            Vec3::new(0.94, 0.96, 0.98),
            false,
        ),
        PropMesh::textured(ink, "cq_apple_metal", 0.46, 0.30, Vec3::splat(0.10), false),
        // Light cool concrete-grey observation crown & dome.
        PropMesh::textured(
            dome,
            "cq_monument_dome",
            0.58,
            0.72,
            Vec3::new(0.78, 0.80, 0.80),
            false,
        ),
        // Slim silver-grey mast and anemometer finial.
        PropMesh::textured(
            spike,
            "cq_monument_spike",
            0.32,
            0.88,
            Vec3::new(0.88, 0.90, 0.92),
            false,
        ),
    ];
    out.extend(plaza_zone_parts(my + PLAZA_PAVEMENT_LIFT_M));
    out
}

/// Splits the monument's granite base into horizontal stone zones.
///
/// Returns `(step_treads, plinth_cap, vertical_walls)`. Upward faces below the
/// plinth cap (`my + 1.25`) are the three shallow step rings and the platform
/// tread; upward faces above it are the plinth cap band. Every other triangle
/// (risers, buttress faces, entrance surround, soffits) stays on the legacy
/// per-face granite family, whose UVs are projected along the wall tangent
/// rather than the ground stack's top-down XZ projection.
fn split_granite_zones(mesh: &CpuMesh, my: f32) -> (CpuMesh, CpuMesh, CpuMesh) {
    let mut steps = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut cap = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut walls = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    for tri in mesh.indices.chunks_exact(3) {
        let v0 = mesh.verts[tri[0] as usize];
        let v1 = mesh.verts[tri[1] as usize];
        let v2 = mesh.verts[tri[2] as usize];
        let up = Vec3::from(v0.normal).y > 0.5
            && Vec3::from(v1.normal).y > 0.5
            && Vec3::from(v2.normal).y > 0.5;
        let cy = (v0.pos[1] + v1.pos[1] + v2.pos[1]) / 3.0;
        let target = if up && cy < my + 1.25 {
            &mut steps
        } else if up {
            &mut cap
        } else {
            &mut walls
        };
        let base = target.verts.len() as u32;
        target.verts.push(v0);
        target.verts.push(v1);
        target.verts.push(v2);
        target
            .indices
            .extend_from_slice(&[base, base + 1, base + 2]);
    }
    (steps, cap, walls)
}

/// Flat upward-facing XZ rectangle at height `y`.
fn push_flat_rect(out: &mut CpuMesh, x0: f32, x1: f32, z0: f32, z1: f32, y: f32) {
    prop_quad(
        out,
        [
            Vec3::new(x0, y, z1),
            Vec3::new(x1, y, z1),
            Vec3::new(x1, y, z0),
            Vec3::new(x0, y, z0),
        ],
        Vec3::Y,
    );
}

/// 解放碑 plaza ground zones (v0.3.1 WS-P0F).
///
/// Lays the Wave-0 ground-material zones over the surveyed plaza deck at
/// authored lifts above the legacy slab field and ring, without touching the
/// collider or the [`plaza_walk_y`] datum:
///
/// * field — `granite_pavers_running_bond` (0.6 x 0.3 m setts, 2.4 m tile),
/// * ring band — `granite_pavers_herringbone` framing the planted ring,
/// * inner court — `granite_slabs` inside the planted band,
/// * cardinal approaches — `concrete_pavers` walkways,
/// * crossing strips — `tactile_yellow` pads at the walkway ends,
/// * planted ring — `soil_mulch` on the planter bed top.
///
/// Every zone is horizontal (normal +Y), casts no shadow, and skips the sunken
/// 国泰 court, the Apple Store stairwell well and the Line 1 subway openings.
fn plaza_zone_parts(deck: f32) -> Vec<PropMesh> {
    use std::f32::consts::TAU;
    let field_y = deck + 0.034;
    let ring_y = deck + 0.076;
    let soil_y = deck + 0.452;

    let (px0, px1) = (
        MONUMENT_X - PLAZA_SIZE_X_M * 0.5,
        MONUMENT_X + PLAZA_SIZE_X_M * 0.5,
    );
    let (pz0, pz1) = (
        MONUMENT_Z - PLAZA_SIZE_Z_M * 0.5,
        MONUMENT_Z + PLAZA_SIZE_Z_M * 0.5,
    );
    // Inset one border course so the zones never overhang the deck edge.
    let inset = PAVING_BORDER_M;
    let (ix0, ix1, iz0, iz1) = (px0 + inset, px1 - inset, pz0 + inset, pz1 - inset);

    let mut field = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut walkways = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut tactile = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut inner = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut ring = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut soil = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };

    let tile = 2.4f32; // `granite_pavers_running_bond` tile_metres
    let half = tile * 0.5;
    let ox = MONUMENT_X - half;
    let oz = MONUMENT_Z - half;
    let i_min = ((ix0 - ox) / tile).ceil() as i32;
    let i_max = ((ix1 - ox) / tile).floor() as i32 - 1;
    let j_min = ((iz0 - oz) / tile).ceil() as i32;
    let j_max = ((iz1 - oz) / tile).floor() as i32 - 1;
    let cell_open = |x0: f32, x1: f32, z0: f32, z1: f32| -> bool {
        // Sunken 国泰 court opening (with one-cell clearance).
        let pit_clear = 1.0;
        if x1 > PIT_X0 - pit_clear
            && x0 < PIT_X1 + pit_clear
            && z1 > PIT_Z0 - pit_clear
            && z0 < PIT_Z1 + pit_clear
        {
            return false;
        }
        let (cx, cz) = ((x0 + x1) * 0.5, (z0 + z1) * 0.5);
        if (cx - APPLE_X).hypot(cz - APPLE_Z) < APPLE_WELL_R_M + 1.6 {
            return false;
        }
        !crate::subway_line1::inside_entrance_well(cx, cz, 1.0)
    };
    for j in j_min..=j_max {
        for i in i_min..=i_max {
            let x0 = ox + i as f32 * tile;
            let x1 = x0 + tile;
            let z0 = oz + j as f32 * tile;
            let z1 = z0 + tile;
            let (cx, cz) = (x0 + half, z0 + half);
            let r = (cx - MONUMENT_X).hypot(cz - MONUMENT_Z);
            // Field starts at the outer edge of the ring band.
            if r < 22.0 {
                continue;
            }
            // The four cardinal walkways replace the field cells they cover.
            if j == 0 && i.abs() >= 10 {
                continue;
            }
            if i == 0 && j.abs() >= 10 {
                continue;
            }
            if !cell_open(x0, x1, z0, z1) {
                continue;
            }
            push_flat_rect(&mut field, x0, x1, z0, z1, field_y);
        }
    }

    // Cardinal approaches: 2.4 m wide concrete-paver walkways from the ring
    // band to the deck edge, ending in a 2.4 m yellow tactile pad.
    let edge_i = 20;
    let edge_j = 19;
    for (axis_x, sign) in [(true, 1i32), (true, -1), (false, 1), (false, -1)] {
        let n = if axis_x { edge_i } else { edge_j };
        for k in 10..=n {
            let idx = k * sign;
            let (x0, x1, z0, z1) = if axis_x {
                let x0 = ox + idx as f32 * tile;
                (x0, x0 + tile, MONUMENT_Z - half, MONUMENT_Z + half)
            } else {
                let z0 = oz + idx as f32 * tile;
                (MONUMENT_X - half, MONUMENT_X + half, z0, z0 + tile)
            };
            if !cell_open(x0, x1, z0, z1) {
                continue;
            }
            if k == n {
                push_flat_rect(&mut tactile, x0, x1, z0, z1, field_y);
            } else {
                push_flat_rect(&mut walkways, x0, x1, z0, z1, field_y);
            }
        }
    }

    // Inner court between the monument base and the planted band.
    let segs = 64usize;
    for k in 0..segs {
        let a0 = TAU * k as f32 / segs as f32;
        let a1 = TAU * (k + 1) as f32 / segs as f32;
        let mid = (a0 + a1) * 0.5;
        let r0 = 4.2f32;
        let r1 = 12.0f32;
        let at =
            |a: f32, r: f32| Vec3::new(MONUMENT_X + a.cos() * r, field_y, MONUMENT_Z + a.sin() * r);
        let cx = MONUMENT_X + mid.cos() * r1;
        let cz = MONUMENT_Z + mid.sin() * r1;
        if crate::subway_line1::inside_entrance_well(cx, cz, 1.0) {
            continue;
        }
        prop_quad(
            &mut inner,
            [at(a0, r0), at(a0, r1), at(a1, r1), at(a1, r0)],
            Vec3::Y,
        );
    }

    // Herringbone ring band framing the planted ring (over the legacy ring).
    prop_annulus(
        &mut ring, MONUMENT_X, MONUMENT_Z, 17.2, 23.6, ring_y, 72, true,
    );

    // Planted ring bed top: dark soil/mulch between the inner court and the
    // outer ring, broken by the four stair openings like the hedge arcs.
    let band_inner = 12.0f32;
    let band_outer = 15.6f32;
    let gap = 1.9 / band_inner;
    for k in 0..4 {
        let centre_angle = k as f32 * TAU / 4.0;
        let a0 = centre_angle + gap;
        let a1 = centre_angle + TAU / 4.0 - gap;
        let arcs = 10usize;
        for s in 0..arcs {
            let b0 = a0 + (a1 - a0) * s as f32 / arcs as f32;
            let b1 = a0 + (a1 - a0) * (s + 1) as f32 / arcs as f32;
            let at = |a: f32, r: f32| {
                Vec3::new(MONUMENT_X + a.cos() * r, soil_y, MONUMENT_Z + a.sin() * r)
            };
            prop_quad(
                &mut soil,
                [
                    at(b0, band_inner),
                    at(b0, band_outer),
                    at(b1, band_outer),
                    at(b1, band_inner),
                ],
                Vec3::Y,
            );
        }
    }

    let mut out = Vec::new();
    for (mut mesh, family, rough, tint) in [
        (
            field,
            archetypes::GROUND_GRANITE_PAVERS_RUNNING_BOND,
            0.80f32,
            Vec3::new(0.46, 0.46, 0.45),
        ),
        (
            walkways,
            archetypes::GROUND_CONCRETE_PAVERS,
            0.82,
            Vec3::new(0.52, 0.50, 0.47),
        ),
        (
            tactile,
            archetypes::GROUND_TACTILE_YELLOW,
            0.72,
            Vec3::new(0.82, 0.68, 0.12),
        ),
        (
            inner,
            archetypes::GROUND_GRANITE_SLABS,
            0.66,
            Vec3::new(0.52, 0.52, 0.51),
        ),
        (
            ring,
            archetypes::GROUND_GRANITE_PAVERS_HERRINGBONE,
            0.78,
            Vec3::new(0.40, 0.40, 0.39),
        ),
        (
            soil,
            archetypes::GROUND_SOIL_MULCH,
            0.94,
            Vec3::new(0.24, 0.21, 0.17),
        ),
    ] {
        if mesh.indices.is_empty() {
            continue;
        }
        repair_winding(&mut mesh);
        reproject_uvs(&mut mesh, 2.4);
        out.push(PropMesh::textured(mesh, family, rough, 0.0, tint, false).no_shadow());
    }
    out
}
/// One textured prop draw of the second city.
///
/// `texture` is a family directory under `assets/maps/chongqing_cbd/textures`
/// (albedo + normal + packed ARM). `tint` multiplies the albedo and doubles as
/// the emissive gain: values above 1.4 emit in `pbr.wgsl`, which is how the LED
/// walls and lamp globes read at night without a second shader.
pub struct PropMesh {
    pub mesh: CpuMesh,
    pub texture: Option<&'static str>,
    pub colour: [f32; 3],
    pub rough: f32,
    pub metallic: f32,
    pub tint: Vec3,
    pub alpha_blend: bool,
    /// Flat decals (paving grid, terracotta ring) must not cast 1 cm shadows
    /// across the plaza at the low evening sun.
    pub cast_shadow: bool,
    /// Drawn with back-face culling disabled. Leaf cards are single-sided quads
    /// whose underside must stay visible; the renderer flips the shaded normal
    /// on the back face instead of dropping it.
    pub double_sided: bool,
    /// Albedo alpha is a cutout mask. The colour pass already discards below
    /// 0.45; this flag makes the shadow pass sample the same mask, so a leaf
    /// card casts leaf-shaped shadow rather than a quad.
    pub alpha_test: bool,
    /// Optional mid/far tiers. Present only for props whose silhouette must step
    /// down with projected size (v0.2.12 foliage); `None` keeps the old single
    /// mesh.
    pub lods: Option<PropLods>,
}

/// Two extra distance tiers for one prop, plus the switch distances in metres.
///
/// The renderer registers the produced `lod0/mid/far` ladder with hysteresis,
/// so a camera sitting on a switch distance does not alternate between tiers.
pub struct PropLods {
    pub mid: CpuMesh,
    pub far: CpuMesh,
    pub d1: f32,
    pub d2: f32,
    pub max_dist: f32,
    pub hysteresis: f32,
}

impl PropMesh {
    pub(super) fn textured(
        mesh: CpuMesh,
        family: &'static str,
        rough: f32,
        metallic: f32,
        tint: Vec3,
        alpha_blend: bool,
    ) -> Self {
        Self {
            mesh,
            texture: Some(family),
            colour: [1.0, 1.0, 1.0],
            rough,
            metallic,
            tint,
            alpha_blend,
            cast_shadow: !alpha_blend,
            double_sided: false,
            alpha_test: false,
            lods: None,
        }
    }

    pub(super) fn no_shadow(mut self) -> Self {
        self.cast_shadow = false;
        self
    }
}

/// World-space metres of one texture tile, per prop. Shared by the reproject
/// pass so every face of a prop samples the same continuous tile grid.
pub(super) const PROP_UV_TILE_M: f32 = 2.0;

/// Rewrites zero UVs into a continuous world-space projection.
///
/// The monument builders carry no UVs (they predate the textured materials), so
/// this projects each vertex through its normal's dominant plane instead of
/// rebuilding every quad call.
pub(super) fn reproject_uvs(mesh: &mut CpuMesh, tile_m: f32) {
    let tile = tile_m.max(0.25);
    for vertex in &mut mesh.verts {
        let n = Vec3::from(vertex.normal);
        let p = Vec3::from(vertex.pos);
        // Keep the tangent frame aligned with the projection. A fixed +X
        // tangent collapses the normal map on east/west walls.
        let (u, v, tangent, sign) = if n.y.abs() > 0.7 {
            let sign = -n.y.signum();
            (p.x, p.z, Vec3::Z.cross(n).normalize() * sign, sign)
        } else {
            let t = Vec3::Y.cross(n).normalize_or_zero();
            (t.dot(p), p.y, t, 1.0)
        };
        vertex.uv = [u / tile, v / tile];
        vertex.tangent = tangent.extend(sign).to_array();
    }
}

pub(super) fn prop_quad(out: &mut CpuMesh, corners: [Vec3; 4], normal: Vec3) {
    let base = out.verts.len() as u32;
    for pos in corners {
        out.verts.push(monument_vertex(pos, normal));
    }
    out.indices
        .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

pub(super) fn prop_tri(out: &mut CpuMesh, corners: [Vec3; 3], normal: Vec3) {
    let base = out.verts.len() as u32;
    for pos in corners {
        out.verts.push(monument_vertex(pos, normal));
    }
    out.indices.extend_from_slice(&[base, base + 1, base + 2]);
}

/// Flat ring between `r0` and `r1` at height `y`, facing up or down.
pub(super) fn prop_annulus(
    out: &mut CpuMesh,
    cx: f32,
    cz: f32,
    r0: f32,
    r1: f32,
    y: f32,
    segments: usize,
    up: bool,
) {
    use std::f32::consts::TAU;
    let normal = if up { Vec3::Y } else { Vec3::NEG_Y };
    let segments = segments.max(3);
    for k in 0..segments {
        let a0 = TAU * k as f32 / segments as f32;
        let a1 = TAU * (k + 1) as f32 / segments as f32;
        let at = |a: f32, r: f32| Vec3::new(cx + a.cos() * r, y, cz + a.sin() * r);
        prop_quad(
            out,
            [at(a0, r0), at(a0, r1), at(a1, r1), at(a1, r0)],
            normal,
        );
    }
}

pub(super) fn prop_disc(
    out: &mut CpuMesh,
    cx: f32,
    cz: f32,
    r: f32,
    y: f32,
    segments: usize,
    up: bool,
) {
    use std::f32::consts::TAU;
    let normal = if up { Vec3::Y } else { Vec3::NEG_Y };
    let segments = segments.max(3);
    let centre = out.verts.len() as u32;
    out.verts
        .push(monument_vertex(Vec3::new(cx, y, cz), normal));
    for k in 0..segments {
        let a = TAU * k as f32 / segments as f32;
        out.verts.push(monument_vertex(
            Vec3::new(cx + a.cos() * r, y, cz + a.sin() * r),
            normal,
        ));
    }
    for k in 0..segments {
        let a = centre + 1 + k as u32;
        let b = centre + 1 + ((k + 1) % segments) as u32;
        out.indices.extend_from_slice(&[centre, a, b]);
    }
}

/// Vertical wall arc between `a0` and `a1` about `(cx, cz)`. Outward normals;
/// `repair_winding` normalises the triangle order, so the inner and outer faces
/// of a planter can both be built with the same helper.
pub(super) fn prop_wall_arc(
    out: &mut CpuMesh,
    cx: f32,
    cz: f32,
    r: f32,
    a0: f32,
    a1: f32,
    y0: f32,
    y1: f32,
    segments: usize,
    inward: bool,
) {
    // Outward normal: the caller passes the mesh to `repair_winding`, which
    // fixes winding; the normal is what matters.
    let segments = segments.max(2);
    for k in 0..segments {
        let b0 = a0 + (a1 - a0) * k as f32 / segments as f32;
        let b1 = a0 + (a1 - a0) * (k + 1) as f32 / segments as f32;
        let mid = (b0 + b1) * 0.5;
        let at = |a: f32, y: f32| Vec3::new(cx + a.cos() * r, y, cz + a.sin() * r);
        let sign = if inward { -1.0 } else { 1.0 };
        prop_quad(
            out,
            [at(b0, y0), at(b1, y0), at(b1, y1), at(b0, y1)],
            Vec3::new(mid.cos() * sign, 0.0, mid.sin() * sign),
        );
    }
}

/// Low-poly sphere, enough for the tree canopies and the lamp globes.
pub(super) fn prop_sphere(out: &mut CpuMesh, centre: Vec3, r: f32, segments: usize, rings: usize) {
    use std::f32::consts::{PI, TAU};
    let segments = segments.max(4);
    let rings = rings.max(3);
    for ring in 0..rings {
        let v0 = ring as f32 / rings as f32;
        let v1 = (ring + 1) as f32 / rings as f32;
        let t0 = v0 * PI;
        let t1 = v1 * PI;
        for k in 0..segments {
            let a0 = TAU * k as f32 / segments as f32;
            let a1 = TAU * (k + 1) as f32 / segments as f32;
            let p = |theta: f32, phi: f32| {
                let n = Vec3::new(
                    theta.sin() * phi.cos(),
                    theta.cos(),
                    theta.sin() * phi.sin(),
                );
                (centre + n * r, n)
            };
            let (p00, n00) = p(t0, a0);
            let (p01, n01) = p(t0, a1);
            let (p10, n10) = p(t1, a0);
            let (p11, _n11) = p(t1, a1);
            let normal = (n00 + n01 + n10).normalize_or_zero();
            prop_quad(out, [p00, p01, p11, p10], normal);
        }
    }
}
