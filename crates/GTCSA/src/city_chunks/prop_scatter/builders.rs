use engine_render::mesh::{CpuMesh, Vertex};
use glam::{Vec2, Vec3};

use super::placement::hash01;
use super::{Bucket, Buckets, PropCategory, SCATTER_SKIRT_M};

// ---------------------------------------------------------------------------
// Geometry helpers
// ---------------------------------------------------------------------------

pub(super) fn empty_mesh() -> CpuMesh {
    CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    }
}

fn vertex(pos: Vec3, normal: Vec3) -> Vertex {
    Vertex {
        pos: pos.to_array(),
        normal: normal.to_array(),
        uv: [0.0, 0.0],
        tangent: [1.0, 0.0, 0.0, 1.0],
    }
}

fn quad(out: &mut CpuMesh, corners: [Vec3; 4], normal: Vec3) {
    let base = out.verts.len() as u32;
    for pos in corners {
        out.verts.push(vertex(pos, normal));
    }
    out.indices
        .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

fn tri(out: &mut CpuMesh, corners: [Vec3; 3], normal: Vec3) {
    let base = out.verts.len() as u32;
    for pos in corners {
        out.verts.push(vertex(pos, normal));
    }
    out.indices.extend_from_slice(&[base, base + 1, base + 2]);
}

/// Continuous world-space UV projection (same rule as the landmark props).
pub(super) fn reproject_uvs(mesh: &mut CpuMesh, tile_m: f32) {
    let tile = tile_m.max(0.25);
    for vertex in &mut mesh.verts {
        let n = Vec3::from(vertex.normal);
        let p = Vec3::from(vertex.pos);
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

/// Local frame: `(fwd, right)` unit vectors in XZ.
fn frame(yaw: f32) -> (Vec2, Vec2) {
    let (sin, cos) = yaw.sin_cos();
    (Vec2::new(cos, sin), Vec2::new(-sin, cos))
}

pub(super) fn yaw_of(dir: Vec2) -> f32 {
    if dir.length_squared() < 1e-8 {
        0.0
    } else {
        dir.y.atan2(dir.x)
    }
}

/// Oriented box from local extents `(u, v)` along `right` / `fwd`.
#[allow(clippy::too_many_arguments)]
fn box_local(
    out: &mut CpuMesh,
    center: Vec2,
    right: Vec2,
    fwd: Vec2,
    u0: f32,
    u1: f32,
    v0: f32,
    v1: f32,
    y0: f32,
    y1: f32,
) {
    let at = |u: f32, v: f32, y: f32| {
        Vec3::new(
            center.x + right.x * u + fwd.x * v,
            y,
            center.y + right.y * u + fwd.y * v,
        )
    };
    let rn = Vec3::new(right.x, 0.0, right.y);
    let fnv = Vec3::new(fwd.x, 0.0, fwd.y);
    quad(
        out,
        [
            at(u0, v1, y0),
            at(u1, v1, y0),
            at(u1, v1, y1),
            at(u0, v1, y1),
        ],
        fnv,
    );
    quad(
        out,
        [
            at(u1, v0, y0),
            at(u0, v0, y0),
            at(u0, v0, y1),
            at(u1, v0, y1),
        ],
        -fnv,
    );
    quad(
        out,
        [
            at(u1, v0, y0),
            at(u1, v1, y0),
            at(u1, v1, y1),
            at(u1, v0, y1),
        ],
        rn,
    );
    quad(
        out,
        [
            at(u0, v1, y0),
            at(u0, v0, y0),
            at(u0, v0, y1),
            at(u0, v1, y1),
        ],
        -rn,
    );
    quad(
        out,
        [
            at(u0, v1, y1),
            at(u1, v1, y1),
            at(u1, v0, y1),
            at(u0, v0, y1),
        ],
        Vec3::Y,
    );
    quad(
        out,
        [
            at(u0, v0, y0),
            at(u1, v0, y0),
            at(u1, v1, y0),
            at(u0, v1, y0),
        ],
        Vec3::NEG_Y,
    );
}

/// Chamfered octagonal prism oriented in local `(u, v)` coordinates with
/// exact outward right-handed normals so granite plinths, caps, and steel
/// housings catch rim/specular highlights instead of reading as sharp boxes.
#[allow(clippy::too_many_arguments)]
fn beveled_box_local(
    out: &mut CpuMesh,
    center: Vec2,
    right: Vec2,
    fwd: Vec2,
    u0: f32,
    u1: f32,
    v0: f32,
    v1: f32,
    y0: f32,
    y1: f32,
    chamfer: f32,
) {
    let ch = chamfer.clamp(0.0, ((u1 - u0).min(v1 - v0) * 0.45).max(0.0));
    if ch < 1e-4 {
        box_local(out, center, right, fwd, u0, u1, v0, v1, y0, y1);
        return;
    }
    let at = |u: f32, v: f32, y: f32| {
        Vec3::new(
            center.x + right.x * u + fwd.x * v,
            y,
            center.y + right.y * u + fwd.y * v,
        )
    };
    let ring = [
        (u0 + ch, v0),
        (u1 - ch, v0),
        (u1, v0 + ch),
        (u1, v1 - ch),
        (u1 - ch, v1),
        (u0 + ch, v1),
        (u0, v1 - ch),
        (u0, v0 + ch),
    ];
    let n = ring.len();
    for i in 0..n {
        let (ua, va) = ring[i];
        let (ub, vb) = ring[(i + 1) % n];
        let du = ub - ua;
        let dv = vb - va;
        let normal_xz = (right * dv - fwd * du).normalize_or_zero();
        let normal = Vec3::new(normal_xz.x, 0.0, normal_xz.y);
        quad(
            out,
            [
                at(ua, va, y0),
                at(ub, vb, y0),
                at(ub, vb, y1),
                at(ua, va, y1),
            ],
            normal,
        );
    }
    let cu = (u0 + u1) * 0.5;
    let cv = (v0 + v1) * 0.5;
    let top_c = at(cu, cv, y1);
    let bot_c = at(cu, cv, y0);
    for i in 0..n {
        let (ua, va) = ring[i];
        let (ub, vb) = ring[(i + 1) % n];
        tri(out, [top_c, at(ua, va, y1), at(ub, vb, y1)], Vec3::Y);
        tri(out, [bot_c, at(ub, vb, y0), at(ua, va, y0)], Vec3::NEG_Y);
    }
}

fn disc(out: &mut CpuMesh, center: Vec3, u: Vec3, v: Vec3, r: f32, segs: usize, normal: Vec3) {
    let segs = segs.max(3);
    let ring: Vec<Vec3> = (0..segs)
        .map(|i| {
            let a = std::f32::consts::TAU * i as f32 / segs as f32;
            center + (u * a.cos() + v * a.sin()) * r
        })
        .collect();
    for i in 0..segs {
        tri(out, [center, ring[i], ring[(i + 1) % segs]], normal);
    }
}

/// Frustum/cylinder between two 3D points with optional end caps.
fn cylinder(out: &mut CpuMesh, a: Vec3, b: Vec3, r0: f32, r1: f32, segs: usize, caps: bool) {
    let axis_vec = b - a;
    let len = axis_vec.length();
    if len < 1e-4 {
        return;
    }
    let axis = axis_vec / len;
    let helper = if axis.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let u = axis.cross(helper).normalize_or_zero();
    let v = axis.cross(u).normalize_or_zero();
    if u.length_squared() < 0.5 || v.length_squared() < 0.5 {
        return;
    }
    let segs = segs.max(3);
    for i in 0..segs {
        let a0 = std::f32::consts::TAU * i as f32 / segs as f32;
        let a1 = std::f32::consts::TAU * (i + 1) as f32 / segs as f32;
        let (s0, c0) = a0.sin_cos();
        let (s1, c1) = a1.sin_cos();
        let rad0 = u * c0 + v * s0;
        let rad1 = u * c1 + v * s1;
        let p00 = a + rad0 * r0;
        let p01 = a + rad1 * r0;
        let p10 = b + rad0 * r1;
        let p11 = b + rad1 * r1;
        let mid_rad = (rad0 + rad1).normalize_or_zero();
        let slope = (r0 - r1) / len;
        let normal = (mid_rad + axis * slope).normalize_or_zero();
        if normal.length_squared() < 0.5 {
            continue;
        }
        quad(out, [p00, p10, p11, p01], normal);
    }
    if caps {
        if r0 > 1e-4 {
            disc(out, a, u, v, r0, segs, -axis);
        }
        if r1 > 1e-4 {
            disc(out, b, u, v, r1, segs, axis);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn cyl_y(out: &mut CpuMesh, c: Vec2, y0: f32, y1: f32, r0: f32, r1: f32, segs: usize, caps: bool) {
    cylinder(
        out,
        Vec3::new(c.x, y0, c.y),
        Vec3::new(c.x, y1, c.y),
        r0,
        r1,
        segs,
        caps,
    );
}

// ---------------------------------------------------------------------------

// Prop builders
// ---------------------------------------------------------------------------

fn build_bench(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    for u in [-0.68f32, 0.68] {
        box_local(
            b.bucket(Bucket::Stone),
            c,
            right,
            fwd,
            u - 0.09,
            u + 0.09,
            -0.22,
            0.22,
            base,
            ground + 0.44,
        );
    }
    for (v0, v1) in [(-0.24f32, -0.10f32), (-0.07, 0.07), (0.10, 0.24)] {
        box_local(
            b.bucket(Bucket::Timber),
            c,
            right,
            fwd,
            -0.88,
            0.88,
            v0,
            v1,
            ground + 0.44,
            ground + 0.50,
        );
    }
    for u in [-0.68f32, 0.68] {
        box_local(
            b.bucket(Bucket::Stone),
            c,
            right,
            fwd,
            u - 0.06,
            u + 0.06,
            0.22,
            0.30,
            ground + 0.44,
            ground + 0.90,
        );
    }
    box_local(
        b.bucket(Bucket::Timber),
        c,
        right,
        fwd,
        -0.88,
        0.88,
        0.26,
        0.31,
        ground + 0.58,
        ground + 0.88,
    );
}

fn build_bin(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    // Stepped chamfered dark-granite plinth + recessed shadow kick.
    beveled_box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.32,
        0.32,
        -0.27,
        0.27,
        base,
        ground + 0.09,
        0.045,
    );
    beveled_box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.28,
        0.28,
        -0.22,
        0.22,
        ground + 0.09,
        ground + 0.14,
        0.03,
    );
    // Dual-compartment dark-metal body with brushed-steel corner pilasters.
    for (u0, u1) in [(-0.275f32, -0.025f32), (0.025, 0.275)] {
        beveled_box_local(
            b.bucket(Bucket::MetalDark),
            c,
            right,
            fwd,
            u0,
            u1,
            -0.21,
            0.21,
            ground + 0.14,
            ground + 0.85,
            0.03,
        );
    }
    for u in [-0.285f32, 0.0, 0.285] {
        box_local(
            b.bucket(Bucket::MetalLight),
            c,
            right,
            fwd,
            u - 0.018,
            u + 0.018,
            -0.22,
            0.22,
            ground + 0.14,
            ground + 0.86,
        );
    }
    // Recessed brushed-steel aperture bezels + subtle warm indicator strips.
    for side in [-1.0f32, 1.0] {
        let v_in = side * 0.21;
        let v_out = side * 0.224;
        let (v0, v1) = if side > 0.0 {
            (v_in, v_out)
        } else {
            (v_out, v_in)
        };
        for (u0, u1) in [(-0.24f32, -0.05f32), (0.05, 0.24)] {
            box_local(
                b.bucket(Bucket::MetalLight),
                c,
                right,
                fwd,
                u0,
                u1,
                v0,
                v1,
                ground + 0.56,
                ground + 0.585,
            );
            box_local(
                b.bucket(Bucket::MetalLight),
                c,
                right,
                fwd,
                u0,
                u1,
                v0,
                v1,
                ground + 0.76,
                ground + 0.785,
            );
        }
        box_local(
            b.bucket(Bucket::LedAmber),
            c,
            right,
            fwd,
            -0.23,
            0.23,
            v0,
            v1,
            ground + 0.815,
            ground + 0.835,
        );
    }
    // Chamfered granite coping collar, beveled cap, and brushed-steel ridge.
    beveled_box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.33,
        0.33,
        -0.28,
        0.28,
        ground + 0.85,
        ground + 0.93,
        0.045,
    );
    beveled_box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.29,
        0.29,
        -0.24,
        0.24,
        ground + 0.93,
        ground + 0.97,
        0.04,
    );
    beveled_box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -0.08,
        0.08,
        -0.21,
        0.21,
        ground + 0.965,
        ground + 0.995,
        0.02,
    );
}

fn build_bollard(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    // Chamfered dark-granite base plinth.
    beveled_box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.175,
        0.175,
        -0.175,
        0.175,
        base,
        ground + 0.055,
        0.05,
    );
    // Brushed-steel base collar.
    cyl_y(
        b.bucket(Bucket::MetalLight),
        c,
        ground + 0.055,
        ground + 0.115,
        0.145,
        0.132,
        12,
        true,
    );
    // 12-sided tapered dark-granite shaft.
    cyl_y(
        b.bucket(Bucket::Stone),
        c,
        ground + 0.115,
        ground + 0.52,
        0.128,
        0.112,
        12,
        true,
    );
    // Lower brushed-steel reveal ring, subtle warm amber LED band, upper ring.
    cyl_y(
        b.bucket(Bucket::MetalLight),
        c,
        ground + 0.52,
        ground + 0.555,
        0.118,
        0.118,
        12,
        true,
    );
    cyl_y(
        b.bucket(Bucket::LedAmber),
        c,
        ground + 0.555,
        ground + 0.595,
        0.106,
        0.106,
        12,
        false,
    );
    cyl_y(
        b.bucket(Bucket::MetalLight),
        c,
        ground + 0.595,
        ground + 0.635,
        0.118,
        0.114,
        12,
        true,
    );
    // Dark-granite crown neck + beveled brushed-steel dome cap.
    cyl_y(
        b.bucket(Bucket::MetalDark),
        c,
        ground + 0.635,
        ground + 0.71,
        0.112,
        0.105,
        12,
        true,
    );
    cyl_y(
        b.bucket(Bucket::MetalLight),
        c,
        ground + 0.71,
        ground + 0.765,
        0.112,
        0.072,
        12,
        true,
    );
    cyl_y(
        b.bucket(Bucket::MetalLight),
        c,
        ground + 0.765,
        ground + 0.785,
        0.072,
        0.025,
        12,
        true,
    );
}

fn build_planter(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.65,
        0.65,
        -0.36,
        0.36,
        base,
        ground + 0.50,
    );
    box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.69,
        0.69,
        -0.40,
        0.40,
        ground + 0.46,
        ground + 0.58,
    );
    box_local(
        b.bucket(Bucket::Hedge),
        c,
        right,
        fwd,
        -0.56,
        0.56,
        -0.27,
        0.27,
        ground + 0.58,
        ground + 0.92,
    );
}

/// Shared-bike / e-bike frame: two wheels, painted frame, saddle, bars, battery.
fn build_bike(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32, paint: Bucket) {
    let (fwd, right) = frame(yaw);
    for v in [-0.55f32, 0.55] {
        let p = c + fwd * v;
        let center = Vec3::new(p.x, ground + 0.24, p.y);
        let axis = Vec3::new(right.x, 0.0, right.y) * 0.035;
        cylinder(
            b.bucket(Bucket::MetalDark),
            center - axis,
            center + axis,
            0.24,
            0.24,
            8,
            true,
        );
    }
    box_local(
        b.bucket(paint),
        c,
        right,
        fwd,
        -0.10,
        0.10,
        -0.42,
        0.42,
        ground + 0.34,
        ground + 0.68,
    );
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.11,
        0.11,
        -0.40,
        -0.14,
        ground + 0.68,
        ground + 0.78,
    );
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.025,
        0.025,
        0.40,
        0.44,
        ground + 0.68,
        ground + 0.90,
    );
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.24,
        0.24,
        0.40,
        0.46,
        ground + 0.88,
        ground + 0.93,
    );
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.08,
        0.08,
        -0.05,
        0.24,
        ground + 0.42,
        ground + 0.60,
    );
}

fn build_bike_dock(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -1.65,
        1.65,
        -0.09,
        0.09,
        base,
        ground + 0.14,
    );
    for i in 0..5 {
        let u = -1.40 + i as f32 * 0.70;
        box_local(
            b.bucket(Bucket::MetalDark),
            c,
            right,
            fwd,
            u - 0.045,
            u + 0.045,
            -0.06,
            0.06,
            ground + 0.14,
            ground + 0.86,
        );
    }
    for i in [0usize, 2, 4] {
        let u = -1.40 + i as f32 * 0.70;
        let p = c + right * u;
        build_bike(b, p, yaw, ground, Bucket::VehiclePaint);
    }
}

fn build_vending(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32, _variant: u32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    // Stepped chamfered dark-granite base plinth + brushed-steel kick collar.
    beveled_box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.52,
        0.52,
        -0.41,
        0.41,
        base,
        ground + 0.11,
        0.055,
    );
    beveled_box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -0.48,
        0.48,
        -0.37,
        0.37,
        ground + 0.11,
        ground + 0.155,
        0.04,
    );
    // Chamfered dark anodized architectural cabinet body (no bare red box).
    beveled_box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.45,
        0.45,
        -0.34,
        0.34,
        ground + 0.155,
        ground + 1.88,
        0.045,
    );
    // Brushed-steel corner pilasters and horizontal fascia trim bands.
    for u in [-0.435f32, 0.435] {
        box_local(
            b.bucket(Bucket::MetalLight),
            c,
            right,
            fwd,
            u - 0.025,
            u + 0.025,
            -0.352,
            0.352,
            ground + 0.155,
            ground + 1.88,
        );
    }
    for (y0, y1) in [
        (ground + 0.72, ground + 0.76),
        (ground + 1.72, ground + 1.77),
    ] {
        box_local(
            b.bucket(Bucket::MetalLight),
            c,
            right,
            fwd,
            -0.46,
            0.46,
            0.335,
            0.362,
            y0,
            y1,
        );
    }
    // Subtle warm amber indicator header & slim display shelf strips.
    box_local(
        b.bucket(Bucket::LedAmber),
        c,
        right,
        fwd,
        -0.36,
        0.36,
        0.34,
        0.358,
        ground + 1.78,
        ground + 1.82,
    );
    for sy in [ground + 0.96, ground + 1.24, ground + 1.52] {
        box_local(
            b.bucket(Bucket::LedAmber),
            c,
            right,
            fwd,
            -0.34,
            0.34,
            0.34,
            0.355,
            sy,
            sy + 0.025,
        );
    }
    // Brushed-steel dispensing bay frame.
    beveled_box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -0.35,
        0.35,
        0.335,
        0.362,
        ground + 0.25,
        ground + 0.65,
        0.02,
    );
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.31,
        0.31,
        0.355,
        0.368,
        ground + 0.30,
        ground + 0.60,
    );
    // Stepped chamfered dark-granite cornice cap.
    beveled_box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.50,
        0.50,
        -0.39,
        0.39,
        ground + 1.88,
        ground + 1.98,
        0.05,
    );
    beveled_box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -0.46,
        0.46,
        -0.35,
        0.35,
        ground + 1.98,
        ground + 2.02,
        0.04,
    );
}

fn build_stall(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32, variant: u32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    let canopy = if variant % 2 == 0 {
        Bucket::EnamelTeal
    } else {
        Bucket::EnamelCream
    };
    for (u, v) in [
        (-1.05f32, -0.62f32),
        (1.05, -0.62),
        (-1.05, 0.62),
        (1.05, 0.62),
    ] {
        box_local(
            b.bucket(Bucket::MetalDark),
            c,
            right,
            fwd,
            u - 0.035,
            u + 0.035,
            v - 0.035,
            v + 0.035,
            base,
            ground + 2.15,
        );
    }
    box_local(
        b.bucket(Bucket::Timber),
        c,
        right,
        fwd,
        -1.00,
        1.00,
        -0.50,
        0.50,
        ground + 0.55,
        ground + 1.02,
    );
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -1.02,
        1.02,
        -0.52,
        0.52,
        ground + 1.00,
        ground + 1.06,
    );
    box_local(
        b.bucket(Bucket::Timber),
        c,
        right,
        fwd,
        -0.92,
        -0.42,
        -0.22,
        0.24,
        ground + 1.06,
        ground + 1.24,
    );
    box_local(
        b.bucket(canopy),
        c,
        right,
        fwd,
        -1.28,
        1.28,
        -0.82,
        0.82,
        ground + 2.15,
        ground + 2.33,
    );
    box_local(
        b.bucket(canopy),
        c,
        right,
        fwd,
        -1.28,
        1.28,
        0.78,
        0.84,
        ground + 1.95,
        ground + 2.15,
    );
}

fn build_umbrella(b: &mut Buckets, c: Vec2, _yaw: f32, ground: f32, variant: u32) {
    let base = ground - SCATTER_SKIRT_M;
    let canopy = if variant % 2 == 0 {
        Bucket::EnamelTeal
    } else {
        Bucket::EnamelRed
    };
    cyl_y(
        b.bucket(Bucket::Stone),
        c,
        base,
        ground + 0.10,
        0.26,
        0.24,
        8,
        true,
    );
    cyl_y(
        b.bucket(Bucket::Stone),
        c,
        ground + 0.68,
        ground + 0.75,
        0.44,
        0.42,
        10,
        true,
    );
    cyl_y(
        b.bucket(Bucket::MetalLight),
        c,
        base,
        ground + 2.55,
        0.035,
        0.03,
        6,
        false,
    );
    cyl_y(
        b.bucket(canopy),
        c,
        ground + 2.02,
        ground + 2.52,
        1.18,
        0.06,
        8,
        true,
    );
    cyl_y(
        b.bucket(Bucket::MetalDark),
        c,
        ground + 2.52,
        ground + 2.62,
        0.05,
        0.02,
        6,
        true,
    );
}

fn build_utility_box(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.74,
        0.74,
        -0.42,
        0.42,
        base,
        ground + 0.14,
    );
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.64,
        0.64,
        -0.32,
        0.32,
        ground + 0.14,
        ground + 1.50,
    );
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.68,
        0.68,
        -0.36,
        0.36,
        ground + 1.50,
        ground + 1.58,
    );
    box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -0.02,
        0.02,
        0.32,
        0.345,
        ground + 0.24,
        ground + 1.42,
    );
    box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -0.58,
        0.58,
        0.32,
        0.335,
        ground + 1.02,
        ground + 1.06,
    );
}

fn build_cone(b: &mut Buckets, c: Vec2, _yaw: f32, ground: f32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(0.0);
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.19,
        0.19,
        -0.19,
        0.19,
        base,
        ground + 0.05,
    );
    cyl_y(
        b.bucket(Bucket::EnamelOrange),
        c,
        ground + 0.05,
        ground + 0.62,
        0.14,
        0.03,
        8,
        true,
    );
    cyl_y(
        b.bucket(Bucket::EnamelCream),
        c,
        ground + 0.28,
        ground + 0.40,
        0.105,
        0.078,
        8,
        false,
    );
}

fn build_barrier(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    for u in [-0.72f32, 0.72] {
        box_local(
            b.bucket(Bucket::MetalDark),
            c,
            right,
            fwd,
            u - 0.04,
            u + 0.04,
            -0.24,
            0.24,
            base,
            ground + 0.06,
        );
        box_local(
            b.bucket(Bucket::MetalDark),
            c,
            right,
            fwd,
            u - 0.04,
            u + 0.04,
            -0.04,
            0.04,
            ground + 0.06,
            ground + 1.02,
        );
    }
    for (y0, y1) in [
        (ground + 0.78, ground + 1.00),
        (ground + 0.38, ground + 0.52),
    ] {
        box_local(
            b.bucket(Bucket::EnamelRed),
            c,
            right,
            fwd,
            -0.82,
            0.82,
            -0.045,
            0.045,
            y0,
            y1,
        );
        for k in 0..4 {
            let u = -0.62 + k as f32 * 0.42;
            box_local(
                b.bucket(Bucket::EnamelCream),
                c,
                right,
                fwd,
                u - 0.11,
                u + 0.11,
                -0.052,
                0.052,
                y0,
                y1,
            );
        }
    }
}

fn build_sign_stand(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    // Weighted chamfered dark-granite plinth + brushed-steel seat collar.
    beveled_box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.44,
        0.44,
        -0.24,
        0.24,
        base,
        ground + 0.11,
        0.045,
    );
    beveled_box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -0.39,
        0.39,
        -0.19,
        0.19,
        ground + 0.11,
        ground + 0.14,
        0.03,
    );
    // Brushed-steel side uprights and top/bottom frame rails.
    for u in [-0.35f32, 0.35] {
        box_local(
            b.bucket(Bucket::MetalLight),
            c,
            right,
            fwd,
            u - 0.03,
            u + 0.03,
            -0.065,
            0.065,
            ground + 0.14,
            ground + 1.15,
        );
    }
    box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -0.38,
        0.38,
        -0.07,
        0.07,
        ground + 0.25,
        ground + 0.30,
    );
    box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -0.38,
        0.38,
        -0.07,
        0.07,
        ground + 1.09,
        ground + 1.15,
    );
    // Double-sided dark directory core with brushed-steel bezel and subtle
    // warm amber header indicator strip.
    beveled_box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.32,
        0.32,
        -0.045,
        0.045,
        ground + 0.30,
        ground + 1.09,
        0.015,
    );
    box_local(
        b.bucket(Bucket::Timber),
        c,
        right,
        fwd,
        -0.30,
        0.30,
        -0.055,
        0.055,
        ground + 0.31,
        ground + 0.38,
    );
    for side in [-1.0f32, 1.0] {
        let (v0, v1) = if side > 0.0 {
            (0.045, 0.058)
        } else {
            (-0.058, -0.045)
        };
        box_local(
            b.bucket(Bucket::LedAmber),
            c,
            right,
            fwd,
            -0.28,
            0.28,
            v0,
            v1,
            ground + 0.99,
            ground + 1.03,
        );
    }
    // Chamfered brushed-steel cornice cap.
    beveled_box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.41,
        0.41,
        -0.095,
        0.095,
        ground + 1.15,
        ground + 1.21,
        0.03,
    );
}

fn build_neon_board(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32, variant: u32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    let panel = if variant % 2 == 0 {
        Bucket::LedAmber
    } else {
        Bucket::LedRed
    };
    box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.34,
        0.34,
        -0.26,
        0.26,
        base,
        ground + 0.12,
    );
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.035,
        0.035,
        -0.035,
        0.035,
        ground + 0.12,
        ground + 2.95,
    );
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.36,
        0.36,
        -0.06,
        0.06,
        ground + 1.02,
        ground + 2.78,
    );
    box_local(
        b.bucket(panel),
        c,
        right,
        fwd,
        -0.31,
        0.31,
        0.06,
        0.075,
        ground + 1.10,
        ground + 2.70,
    );
    box_local(
        b.bucket(panel),
        c,
        right,
        fwd,
        -0.31,
        0.31,
        -0.075,
        -0.06,
        ground + 1.10,
        ground + 2.70,
    );
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.40,
        0.40,
        -0.08,
        0.08,
        ground + 2.78,
        ground + 2.88,
    );
}

fn build_info_totem(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32, _variant: u32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    // Two-tier chamfered dark-granite plinth + brushed-steel reveal collar.
    beveled_box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.50,
        0.50,
        -0.34,
        0.34,
        base,
        ground + 0.15,
        0.07,
    );
    beveled_box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.43,
        0.43,
        -0.27,
        0.27,
        ground + 0.15,
        ground + 0.27,
        0.055,
    );
    beveled_box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -0.38,
        0.38,
        -0.22,
        0.22,
        ground + 0.27,
        ground + 0.32,
        0.04,
    );
    // Chamfered dark-metal monolith core (replaces flat pillar + red LED face).
    beveled_box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.34,
        0.34,
        -0.16,
        0.16,
        ground + 0.32,
        ground + 2.54,
        0.045,
    );
    // Brushed-steel edge pilasters + horizontal bezel dividers.
    for u in [-0.335f32, 0.335] {
        beveled_box_local(
            b.bucket(Bucket::MetalLight),
            c,
            right,
            fwd,
            u - 0.03,
            u + 0.03,
            -0.175,
            0.175,
            ground + 0.32,
            ground + 2.54,
            0.015,
        );
    }
    for (y0, y1) in [
        (ground + 0.72, ground + 0.77),
        (ground + 1.56, ground + 1.60),
        (ground + 2.34, ground + 2.39),
    ] {
        box_local(
            b.bucket(Bucket::MetalLight),
            c,
            right,
            fwd,
            -0.36,
            0.36,
            -0.18,
            0.18,
            y0,
            y1,
        );
    }
    // Subtle warm amber wayfinding indicator strips on both faces (never LedRed).
    for side in [-1.0f32, 1.0] {
        let (v0, v1) = if side > 0.0 {
            (0.16, 0.178)
        } else {
            (-0.178, -0.16)
        };
        // Header strip.
        box_local(
            b.bucket(Bucket::LedAmber),
            c,
            right,
            fwd,
            -0.27,
            0.27,
            v0,
            v1,
            ground + 2.41,
            ground + 2.455,
        );
        // Slim mid-level indicator bar + side vertical accent ticks.
        box_local(
            b.bucket(Bucket::LedAmber),
            c,
            right,
            fwd,
            -0.24,
            0.24,
            v0,
            v1,
            ground + 1.48,
            ground + 1.51,
        );
        for u in [-0.27f32, 0.27] {
            box_local(
                b.bucket(Bucket::LedAmber),
                c,
                right,
                fwd,
                u - 0.016,
                u + 0.016,
                v0,
                v1,
                ground + 0.86,
                ground + 1.38,
            );
        }
    }
    // Stepped chamfered dark-granite cornice cap + brushed-steel crown trim.
    beveled_box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.41,
        0.41,
        -0.22,
        0.22,
        ground + 2.54,
        ground + 2.64,
        0.055,
    );
    beveled_box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -0.37,
        0.37,
        -0.18,
        0.18,
        ground + 2.64,
        ground + 2.70,
        0.04,
    );
}

fn build_overhead_cable(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32, variant: u32, span: f32) {
    let (fwd, right) = frame(yaw);
    let span = span.max(4.0);
    let base_h = 5.2 + hash01(variant, 1, 3) * 1.2;
    for cable in 0..3u32 {
        let v = (cable as f32 - 1.0) * 0.42;
        let h = base_h + cable as f32 * 0.18;
        let sag = 0.35 + hash01(variant, cable, 7) * 0.25;
        // Wall anchor brackets embedded at both opposing lot endpoints.
        for end_u in [-span * 0.5, span * 0.5] {
            let ap = Vec2::new(
                c.x + right.x * end_u + fwd.x * v,
                c.y + right.y * end_u + fwd.y * v,
            );
            box_local(
                b.bucket(Bucket::MetalDark),
                ap,
                right,
                fwd,
                -0.06,
                0.06,
                -0.06,
                0.06,
                ground + h - 0.08,
                ground + h + 0.08,
            );
        }
        let mut prev: Option<Vec3> = None;
        for i in 0..=8 {
            let t = i as f32 / 8.0;
            let u = (t - 0.5) * span;
            let y = ground + h - sag * (std::f32::consts::PI * t).sin();
            let p = Vec3::new(
                c.x + right.x * u + fwd.x * v,
                y,
                c.y + right.y * u + fwd.y * v,
            );
            if let Some(q) = prev {
                cylinder(b.bucket(Bucket::MetalDark), q, p, 0.018, 0.018, 4, false);
            }
            prev = Some(p);
        }
        if cable == 0 {
            for (j, t) in [0.28f32, 0.46, 0.64].iter().enumerate() {
                let u = (t - 0.5) * span;
                let y = ground + h - sag * (std::f32::consts::PI * t).sin();
                let pc = Vec2::new(c.x + right.x * u + fwd.x * v, c.y + right.y * u + fwd.y * v);
                let cloth = match (variant as usize + j) % 3 {
                    0 => Bucket::EnamelCream,
                    1 => Bucket::EnamelRed,
                    _ => Bucket::EnamelTeal,
                };
                let hgt = 0.36 + hash01(variant, j as u32, 11) * 0.18;
                box_local(
                    b.bucket(cloth),
                    pc,
                    right,
                    fwd,
                    -0.22,
                    0.22,
                    -0.015,
                    0.015,
                    y - hgt - 0.02,
                    y - 0.02,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_prop(
    buckets: &mut Buckets,
    category: PropCategory,
    c: Vec2,
    yaw: f32,
    ground: f32,
    variant: u32,
    span: f32,
) {
    match category {
        PropCategory::Bench => build_bench(buckets, c, yaw, ground),
        PropCategory::Bin => build_bin(buckets, c, yaw, ground),
        PropCategory::Bollard => build_bollard(buckets, c, yaw, ground),
        PropCategory::Planter => build_planter(buckets, c, yaw, ground),
        PropCategory::EbikeCluster => build_bike(buckets, c, yaw, ground, Bucket::VehiclePaint),
        PropCategory::BikeDock => build_bike_dock(buckets, c, yaw, ground),
        PropCategory::VendingMachine => build_vending(buckets, c, yaw, ground, variant),
        PropCategory::Stall => build_stall(buckets, c, yaw, ground, variant),
        PropCategory::Umbrella => build_umbrella(buckets, c, yaw, ground, variant),
        PropCategory::UtilityBox => build_utility_box(buckets, c, yaw, ground),
        PropCategory::Cone => build_cone(buckets, c, yaw, ground),
        PropCategory::Barrier => build_barrier(buckets, c, yaw, ground),
        PropCategory::SignStand => build_sign_stand(buckets, c, yaw, ground),
        PropCategory::OverheadCable => build_overhead_cable(buckets, c, yaw, ground, variant, span),
        PropCategory::NeonBoard => build_neon_board(buckets, c, yaw, ground, variant),
        PropCategory::InfoTotem => build_info_totem(buckets, c, yaw, ground, variant),
    }
}
