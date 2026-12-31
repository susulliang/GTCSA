//! Reusable **Photo -> Facade -> Building Model** kit for Chongqing CBD hero
//! landmarks.
//!
//! Every chamfered corner landmark around Jiefangbei shares the same urban
//! massing grammar: a **45-degree front face** looking at the Liberation
//! Monument flanked by **two street-parallel wings** receding along Minquan Rd
//! and Zourong Rd. This module turns that grammar into composable primitives
//! (`WingFrame`, `ChamferedCornerSpec`, recessed portals, louver fins, fanned
//! curtain panels, framed billboards, and stepped crowns) so new buildings can
//! be authored from reference photos without duplicating low-level mesh math.

use engine_render::{CpuMesh, Vertex};
use glam::{Vec2, Vec3};

/// Orthonormal local coordinate frame for a single facade wing.
#[derive(Clone, Copy, Debug)]
pub struct WingFrame {
    /// Center point on the wing's facade plane (XZ).
    pub origin: Vec2,
    /// Unit vector running left-to-right along the facade (+U).
    pub right: Vec2,
    /// Unit vector pointing outward from the facade (+V).
    pub forward: Vec2,
}

impl WingFrame {
    pub fn from_forward(origin: Vec2, forward: Vec2) -> Self {
        let f = forward.normalize_or_zero();
        let f = if f.length_squared() < 1e-6 {
            Vec2::new(0.0, 1.0)
        } else {
            f
        };
        let r = Vec2::new(-f.y, f.x);
        Self {
            origin,
            right: r,
            forward: f,
        }
    }

    pub fn point(self, u: f32, v: f32, y: f32) -> Vec3 {
        let xz = self.origin + self.right * u + self.forward * v;
        Vec3::new(xz.x, y, xz.y)
    }

    pub fn dir(self, du: f32, dv: f32) -> Vec3 {
        let d = self.right * du + self.forward * dv;
        Vec3::new(d.x, 0.0, d.y).normalize_or_zero()
    }
}

/// Parametric specification for a **45-degree chamfered corner** building whose
/// front face looks directly at a landmark (e.g., Liberation Monument) while
/// its left and right wings extend back parallel to the intersecting streets.
#[derive(Clone, Copy, Debug)]
pub struct ChamferedCornerSpec {
    pub center: Vec2,
    /// Outward direction of the 45-degree front face (usually `monument - center`).
    pub face_dir: Vec2,
    /// Width of the central chamfered front face (m).
    pub front_w: f32,
    /// Length of the left wing receding parallel to the first cross street (m).
    pub left_len: f32,
    /// Length of the right wing receding parallel to the second cross street (m).
    pub right_len: f32,
    /// Outward turn angle of each flanking wing relative to the front face (rad).
    /// `FRAC_PI_4` (45 deg) aligns orthogonal Minquan/Zourong wings when the
    /// front face is a true 45-degree chamfer!
    pub wing_angle_rad: f32,
}

impl ChamferedCornerSpec {
    /// Returns `(front, left_wing, right_wing)` frames anchored seamlessly at
    /// the left and right edges of the 45-degree chamfered front face.
    pub fn frames(self) -> (WingFrame, WingFrame, WingFrame) {
        let front = WingFrame::from_forward(self.center, self.face_dir);
        let (s, c) = self.wing_angle_rad.sin_cos();

        // Left wing starts at u = -front_w * 0.5 and angles backward (-forward).
        let l_fwd = (front.forward * c - front.right * s).normalize();
        let l_right = Vec2::new(-l_fwd.y, l_fwd.x);
        let l_anchor = self.center - front.right * (self.front_w * 0.5);
        let l_origin = l_anchor - l_right * (self.left_len * 0.5);
        let left = WingFrame {
            origin: l_origin,
            right: l_right,
            forward: l_fwd,
        };

        // Right wing starts at u = +front_w * 0.5 and angles backward (-forward).
        let r_fwd = (front.forward * c + front.right * s).normalize();
        let r_right = Vec2::new(-r_fwd.y, r_fwd.x);
        let r_anchor = self.center + front.right * (self.front_w * 0.5);
        let r_origin = r_anchor + r_right * (self.right_len * 0.5);
        let right = WingFrame {
            origin: r_origin,
            right: r_right,
            forward: r_fwd,
        };

        (front, left, right)
    }
}

fn push_quad(out: &mut CpuMesh, pts: [Vec3; 4], normal: Vec3, tangent: Vec3, uv_scale: f32) {
    let base = out.verts.len() as u32;
    let e1 = pts[1] - pts[0];
    let e2 = pts[2] - pts[0];
    let auto_n = e1.cross(e2).normalize_or_zero();
    let flip = auto_n.dot(normal) < 0.0;
    let du = e1.length() / uv_scale.max(0.25);
    let dv = (pts[3] - pts[0]).length() / uv_scale.max(0.25);
    let uvs = [[0.0, dv], [du, dv], [du, 0.0], [0.0, 0.0]];
    for i in 0..4 {
        out.verts.push(Vertex {
            pos: pts[i].to_array(),
            normal: normal.to_array(),
            uv: uvs[i],
            tangent: [tangent.x, tangent.y, tangent.z, 1.0],
        });
    }
    if flip {
        out.indices
            .extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);
    } else {
        out.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

/// Emit a solid 3D box in a [`WingFrame`]'s local `(u, v, y)` coordinates.
#[allow(clippy::too_many_arguments)]
pub fn push_wing_box(
    out: &mut CpuMesh,
    frame: WingFrame,
    u0: f32,
    u1: f32,
    v0: f32,
    v1: f32,
    y0: f32,
    y1: f32,
    uv_scale: f32,
) {
    let p000 = frame.point(u0, v0, y0);
    let p100 = frame.point(u1, v0, y0);
    let p010 = frame.point(u0, v1, y0);
    let p110 = frame.point(u1, v1, y0);
    let p001 = frame.point(u0, v0, y1);
    let p101 = frame.point(u1, v0, y1);
    let p011 = frame.point(u0, v1, y1);
    let p111 = frame.point(u1, v1, y1);
    let r = Vec3::new(frame.right.x, 0.0, frame.right.y);
    let f = Vec3::new(frame.forward.x, 0.0, frame.forward.y);
    // Front (+V), Back (-V), Left (-U), Right (+U), Top (+Y), Bottom (-Y).
    push_quad(out, [p010, p110, p111, p011], f, r, uv_scale);
    push_quad(out, [p100, p000, p001, p101], -f, -r, uv_scale);
    push_quad(out, [p000, p010, p011, p001], -r, f, uv_scale);
    push_quad(out, [p110, p100, p101, p111], r, -f, uv_scale);
    push_quad(out, [p011, p111, p101, p001], Vec3::Y, r, uv_scale);
    push_quad(out, [p000, p100, p110, p010], Vec3::NEG_Y, r, uv_scale);
}

/// Emit a fanned/tilted 3D curtain-wall panel (used for Times Square's 4
/// overlapping rose-lattice glass sails).
#[allow(clippy::too_many_arguments)]
pub fn push_angled_panel(
    out: &mut CpuMesh,
    frame: WingFrame,
    u_center: f32,
    v_center: f32,
    width: f32,
    thickness: f32,
    y0: f32,
    y1: f32,
    yaw_rad: f32,
    uv_scale: f32,
) {
    let (s, c) = yaw_rad.sin_cos();
    let local_fwd = (frame.forward * c + frame.right * s).normalize();
    let sub = WingFrame::from_forward(
        frame.origin + frame.right * u_center + frame.forward * v_center,
        local_fwd,
    );
    push_wing_box(
        out,
        sub,
        -width * 0.5,
        width * 0.5,
        -thickness * 0.5,
        thickness * 0.5,
        y0,
        y1,
        uv_scale,
    );
}

/// Emit evenly spaced projecting vertical louver fins across a facade wing.
#[allow(clippy::too_many_arguments)]
pub fn push_louver_fins(
    out: &mut CpuMesh,
    frame: WingFrame,
    u0: f32,
    u1: f32,
    count: usize,
    v0: f32,
    v1: f32,
    y0: f32,
    y1: f32,
    half_width: f32,
    uv_scale: f32,
) {
    if count == 0 {
        return;
    }
    let step = if count == 1 {
        0.0
    } else {
        (u1 - u0) / (count - 1) as f32
    };
    for i in 0..count {
        let u = u0 + step * i as f32;
        push_wing_box(
            out,
            frame,
            u - half_width,
            u + half_width,
            v0,
            v1,
            y0,
            y1,
            uv_scale,
        );
    }
}

/// Emit a 3D unlit cabinet frame (top, bottom, left, right rails) surrounding a
/// billboard or LED display bay.
#[allow(clippy::too_many_arguments)]
pub fn push_framed_billboard(
    out: &mut CpuMesh,
    frame: WingFrame,
    u0: f32,
    u1: f32,
    v0: f32,
    v1: f32,
    y0: f32,
    y1: f32,
    rail_w: f32,
    uv_scale: f32,
) {
    push_wing_box(out, frame, u0, u1, v0, v1, y1 - rail_w, y1, uv_scale);
    push_wing_box(out, frame, u0, u1, v0, v1, y0, y0 + rail_w, uv_scale);
    push_wing_box(out, frame, u0, u0 + rail_w, v0, v1, y0, y1, uv_scale);
    push_wing_box(out, frame, u1 - rail_w, u1, v0, v1, y0, y1, uv_scale);
}

/// Emit a deeply carved multi-storey recessed portal atrium (stone surround
/// jambs + deep lintel + recessed dark glass back wall + mullion grid), matching
/// landmark bank/mall entrances such as **ICBC** beside GUCCI.
#[allow(clippy::too_many_arguments)]
pub fn push_recessed_portal(
    frame_mesh: &mut CpuMesh,
    glass_mesh: &mut CpuMesh,
    frame: WingFrame,
    u0: f32,
    u1: f32,
    v_face: f32,
    recess_depth: f32,
    y0: f32,
    y1: f32,
    jamb_w: f32,
    uv_scale: f32,
) {
    let v_back = v_face - recess_depth;
    // Surround jambs, deep lintel header, and raised threshold sill.
    push_wing_box(
        frame_mesh,
        frame,
        u0 - jamb_w,
        u0,
        v_back,
        v_face + 0.35,
        y0,
        y1 + jamb_w,
        uv_scale,
    );
    push_wing_box(
        frame_mesh,
        frame,
        u1,
        u1 + jamb_w,
        v_back,
        v_face + 0.35,
        y0,
        y1 + jamb_w,
        uv_scale,
    );
    push_wing_box(
        frame_mesh,
        frame,
        u0 - jamb_w,
        u1 + jamb_w,
        v_back,
        v_face + 0.45,
        y1,
        y1 + jamb_w,
        uv_scale,
    );
    // Dark recessed interior glass wall set deep behind the stone jambs.
    push_wing_box(
        glass_mesh,
        frame,
        u0,
        u1,
        v_back - 0.15,
        v_back + 0.08,
        y0,
        y1,
        2.0,
    );
    // Crisp interior vertical & horizontal mullions inside the carved atrium.
    push_louver_fins(
        frame_mesh,
        frame,
        u0 + 1.2,
        u1 - 1.2,
        4,
        v_back + 0.05,
        v_back + 0.28,
        y0,
        y1,
        0.09,
        1.5,
    );
    for h_frac in [0.33f32, 0.66] {
        let hy = y0 + (y1 - y0) * h_frac;
        push_wing_box(
            frame_mesh,
            frame,
            u0,
            u1,
            v_back + 0.05,
            v_back + 0.28,
            hy - 0.10,
            hy + 0.10,
            1.5,
        );
    }
}

/// Emit a multi-tier ziggurat setback crown (used on Chongbai Mall's terraced
/// upper bands).
#[allow(clippy::too_many_arguments)]
pub fn push_stepped_crown(
    out: &mut CpuMesh,
    frame: WingFrame,
    u_half: f32,
    v_back: f32,
    v_front: f32,
    y_base: f32,
    tiers: usize,
    tier_h: f32,
    setback_m: f32,
    uv_scale: f32,
) {
    for i in 0..tiers {
        let sb = setback_m * i as f32;
        let y0 = y_base + tier_h * i as f32;
        let y1 = y0 + tier_h;
        push_wing_box(
            out,
            frame,
            -(u_half - sb).max(2.0),
            (u_half - sb).max(2.0),
            v_back + sb * 0.4,
            v_front - sb,
            y0,
            y1,
            uv_scale,
        );
    }
}
