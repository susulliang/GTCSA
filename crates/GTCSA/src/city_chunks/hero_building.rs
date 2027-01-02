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

// ---------------------------------------------------------------------------
// v0.3.1 facade depth kit
// ---------------------------------------------------------------------------

/// Depth every projecting kit box embeds into the wall plane, metres.
const KIT_EMBED_M: f32 = 0.06;
/// Projection of a projecting cornice / string course band, metres.
pub const CORNICE_DEPTH_M: f32 = 0.22;

/// Projecting cornice / string course band across a facade wing, with a drip
/// lip so the silhouette steps instead of reading as a painted line.
#[allow(clippy::too_many_arguments)]
pub fn push_cornice(
    out: &mut CpuMesh,
    frame: WingFrame,
    u0: f32,
    u1: f32,
    v_face: f32,
    depth: f32,
    y: f32,
    thickness: f32,
    uv_scale: f32,
) {
    let depth = depth.max(0.04);
    let thickness = thickness.max(0.04);
    push_wing_box(
        out,
        frame,
        u0,
        u1,
        v_face - KIT_EMBED_M,
        v_face + depth,
        y,
        y + thickness,
        uv_scale,
    );
    // Drip lip under the outer edge.
    push_wing_box(
        out,
        frame,
        u0,
        u1,
        v_face + depth - 0.05,
        v_face + depth + 0.04,
        y - 0.07,
        y,
        uv_scale,
    );
}

/// Emits a grid of recessed windows: projecting surrounds (jambs, lintel,
/// sill), recessed glass panes, and projecting mullions/transoms.
///
/// Returns the number of windows emitted (`cols * rows`, each clamped to >= 1).
#[allow(clippy::too_many_arguments)]
pub fn push_recessed_window_grid(
    frame_mesh: &mut CpuMesh,
    glass_mesh: &mut CpuMesh,
    frame: WingFrame,
    u0: f32,
    u1: f32,
    v_face: f32,
    y0: f32,
    y1: f32,
    cols: usize,
    rows: usize,
    margin_u: f32,
    margin_v: f32,
    recess: f32,
    reveal: f32,
    mullion: f32,
    uv_scale: f32,
) -> usize {
    let cols = cols.max(1);
    let rows = rows.max(1);
    let cell_w = (u1 - u0) / cols as f32;
    let cell_h = (y1 - y0) / rows as f32;
    let win_w = (cell_w - margin_u * 2.0).max(0.35);
    let win_h = (cell_h - margin_v * 2.0).max(0.45);
    let recess = recess.max(0.05);
    let reveal = reveal.max(0.03);
    let mullion = mullion.max(0.03);
    let front = v_face + reveal * 0.6;
    for r in 0..rows {
        let cy = y0 + cell_h * (r as f32 + 0.5);
        let wy0 = cy - win_h * 0.5;
        let wy1 = cy + win_h * 0.5;
        for c in 0..cols {
            let cu = u0 + cell_w * (c as f32 + 0.5);
            let wu0 = cu - win_w * 0.5;
            let wu1 = cu + win_w * 0.5;
            // Recessed glass pane.
            push_wing_box(
                glass_mesh,
                frame,
                wu0,
                wu1,
                v_face - recess - 0.04,
                v_face - recess,
                wy0,
                wy1,
                uv_scale,
            );
            // Reveal surround: sill, lintel and two jambs reaching back to the glass.
            push_wing_box(
                frame_mesh,
                frame,
                wu0 - reveal,
                wu1 + reveal,
                v_face - recess,
                front,
                wy0 - reveal,
                wy0,
                uv_scale,
            );
            push_wing_box(
                frame_mesh,
                frame,
                wu0 - reveal,
                wu1 + reveal,
                v_face - recess,
                front,
                wy1,
                wy1 + reveal,
                uv_scale,
            );
            push_wing_box(
                frame_mesh,
                frame,
                wu0 - reveal,
                wu0,
                v_face - recess,
                front,
                wy0,
                wy1,
                uv_scale,
            );
            push_wing_box(
                frame_mesh,
                frame,
                wu1,
                wu1 + reveal,
                v_face - recess,
                front,
                wy0,
                wy1,
                uv_scale,
            );
            // Centre mullion, and a transom on tall windows.
            push_wing_box(
                frame_mesh,
                frame,
                cu - mullion * 0.5,
                cu + mullion * 0.5,
                v_face - recess * 0.5,
                v_face + reveal * 0.25,
                wy0,
                wy1,
                uv_scale,
            );
            if win_h > 1.6 {
                push_wing_box(
                    frame_mesh,
                    frame,
                    wu0,
                    wu1,
                    v_face - recess * 0.5,
                    v_face + reveal * 0.25,
                    cy - mullion * 0.4,
                    cy + mullion * 0.4,
                    uv_scale,
                );
            }
        }
    }
    cols * rows
}

/// Sloped-looking fabric awning / canopy with a hanging valance and side
/// cheeks, anchored into the wall plane.
#[allow(clippy::too_many_arguments)]
pub fn push_awning(
    out: &mut CpuMesh,
    frame: WingFrame,
    u0: f32,
    u1: f32,
    v_face: f32,
    out_m: f32,
    y: f32,
    drop_m: f32,
    thickness: f32,
    uv_scale: f32,
) {
    let out_m = out_m.max(0.15);
    let thickness = thickness.max(0.03);
    let drop_m = drop_m.max(0.05);
    // Canopy deck.
    push_wing_box(
        out,
        frame,
        u0,
        u1,
        v_face - KIT_EMBED_M,
        v_face + out_m,
        y,
        y + thickness,
        uv_scale,
    );
    // Hanging front valance.
    push_wing_box(
        out,
        frame,
        u0,
        u1,
        v_face + out_m - 0.05,
        v_face + out_m,
        y - drop_m,
        y,
        uv_scale,
    );
    // Side cheeks closing the wedge.
    for (a, b) in [(u0, u0 + 0.05), (u1 - 0.05, u1)] {
        push_wing_box(
            out,
            frame,
            a,
            b,
            v_face,
            v_face + out_m,
            y - drop_m,
            y,
            uv_scale,
        );
    }
}

/// Cantilevered balcony: slab, front and side parapets, and two support
/// brackets under the slab.
#[allow(clippy::too_many_arguments)]
pub fn push_balcony(
    out: &mut CpuMesh,
    frame: WingFrame,
    u_center: f32,
    width: f32,
    v_face: f32,
    out_m: f32,
    y_floor: f32,
    slab_t: f32,
    rail_h: f32,
    uv_scale: f32,
) {
    let half = (width * 0.5).max(0.4);
    let out_m = out_m.max(0.3);
    let slab_t = slab_t.max(0.08);
    let rail_h = rail_h.max(0.3);
    let u0 = u_center - half;
    let u1 = u_center + half;
    // Slab.
    push_wing_box(
        out,
        frame,
        u0,
        u1,
        v_face - KIT_EMBED_M,
        v_face + out_m,
        y_floor,
        y_floor + slab_t,
        uv_scale,
    );
    // Front parapet.
    push_wing_box(
        out,
        frame,
        u0,
        u1,
        v_face + out_m - 0.08,
        v_face + out_m,
        y_floor + slab_t,
        y_floor + slab_t + rail_h,
        uv_scale,
    );
    // Side parapets.
    for (a, b) in [(u0, u0 + 0.08), (u1 - 0.08, u1)] {
        push_wing_box(
            out,
            frame,
            a,
            b,
            v_face,
            v_face + out_m,
            y_floor + slab_t,
            y_floor + slab_t + rail_h,
            uv_scale,
        );
    }
    // Support brackets under the slab.
    for frac in [0.18f32, 0.82] {
        let bu = u0 + width * frac;
        push_wing_box(
            out,
            frame,
            bu - 0.06,
            bu + 0.06,
            v_face,
            v_face + out_m * 0.72,
            y_floor - 0.36,
            y_floor,
            uv_scale,
        );
    }
}

/// Rooftop clutter kit: parapet copings, AC condenser rack with louvre slats,
/// pipe runs, a water tank on a stand and an antenna mast.  Deterministic for
/// a given `seed`; every box stays inside `[u0, u1] x [v_back, v_front]`.
/// Returns the number of distinct clutter pieces emitted.
#[allow(clippy::too_many_arguments)]
pub fn push_rooftop_clutter(
    out: &mut CpuMesh,
    frame: WingFrame,
    u0: f32,
    u1: f32,
    v_back: f32,
    v_front: f32,
    y_roof: f32,
    seed: u32,
    uv_scale: f32,
) -> usize {
    let width = (u1 - u0).max(0.5);
    let depth = (v_front - v_back).max(0.5);
    let mut pieces = 0usize;
    // Parapet copings along front and back edges.
    let coping_t: f32 = 0.34;
    let coping_h: f32 = 0.32;
    push_wing_box(
        out,
        frame,
        u0,
        u1,
        v_front - coping_t.min(depth * 0.5),
        v_front + 0.06,
        y_roof,
        y_roof + coping_h,
        uv_scale,
    );
    push_wing_box(
        out,
        frame,
        u0,
        u1,
        v_back - 0.06,
        v_back + coping_t.min(depth * 0.5),
        y_roof,
        y_roof + coping_h,
        uv_scale,
    );
    pieces += 2;
    let hash = seed.wrapping_mul(0x9E37_79B1).wrapping_add(0x7F4A_7C15);
    // AC condenser rack (rail + units + louvre slats) if there is room.
    if width > 3.2 {
        let units = 1 + (hash & 1) as usize;
        let rack_w = 0.9 * units as f32 + 0.3;
        let ru0 = (u0 + 0.6).min(u1 - rack_w - 0.4);
        let ru1 = ru0 + rack_w;
        let rv = v_back + 0.55;
        push_wing_box(
            out,
            frame,
            ru0,
            ru1,
            rv,
            rv + 0.7,
            y_roof,
            y_roof + 0.14,
            uv_scale,
        );
        for unit in 0..units {
            let cu0 = ru0 + 0.15 + 0.9 * unit as f32;
            let cu1 = cu0 + 0.8;
            push_wing_box(
                out,
                frame,
                cu0,
                cu1,
                rv + 0.05,
                rv + 0.65,
                y_roof + 0.14,
                y_roof + 0.86,
                uv_scale,
            );
            for slat in [0.32f32, 0.54] {
                push_wing_box(
                    out,
                    frame,
                    cu0 + 0.05,
                    cu1 - 0.05,
                    rv + 0.65,
                    rv + 0.72,
                    y_roof + 0.14 + slat,
                    y_roof + 0.14 + slat + 0.10,
                    uv_scale,
                );
            }
        }
        pieces += 1;
    }
    // Pipe run along the back of the roof with two saddles.
    if width > 1.6 {
        push_wing_box(
            out,
            frame,
            u0 + 0.35,
            u1 - 0.35,
            v_back + 0.9,
            v_back + 1.02,
            y_roof + 0.2,
            y_roof + 0.34,
            uv_scale,
        );
        for frac in [0.25f32, 0.75] {
            let pu = u0 + width * frac;
            push_wing_box(
                out,
                frame,
                pu - 0.05,
                pu + 0.05,
                v_back + 0.86,
                v_back + 1.06,
                y_roof,
                y_roof + 0.24,
                uv_scale,
            );
        }
        pieces += 1;
    }
    // Water tank on a low stand, near the far corner.
    if width > 3.0 && depth > 2.0 {
        let tu = (u1 - 1.4).max(u0 + 1.2);
        let tv = (v_front - 1.4).min(v_back + depth - 1.0);
        push_wing_box(
            out,
            frame,
            tu - 0.75,
            tu + 0.75,
            tv - 0.75,
            tv + 0.75,
            y_roof,
            y_roof + 0.3,
            uv_scale,
        );
        push_wing_box(
            out,
            frame,
            tu - 0.7,
            tu + 0.7,
            tv - 0.7,
            tv + 0.7,
            y_roof + 0.3,
            y_roof + 1.75,
            uv_scale,
        );
        push_wing_box(
            out,
            frame,
            tu - 0.78,
            tu + 0.78,
            tv - 0.78,
            tv + 0.78,
            y_roof + 1.75,
            y_roof + 1.87,
            uv_scale,
        );
        pieces += 1;
    }
    // Antenna mast with a cross arm.
    if width > 5.0 {
        let mu = (u1 - 0.8).max(u0 + 0.8);
        let mv = v_back + 1.6;
        push_wing_box(
            out,
            frame,
            mu - 0.05,
            mu + 0.05,
            mv - 0.05,
            mv + 0.05,
            y_roof,
            y_roof + 2.7,
            uv_scale,
        );
        push_wing_box(
            out,
            frame,
            mu - 0.55,
            mu + 0.55,
            mv - 0.04,
            mv + 0.04,
            y_roof + 2.1,
            y_roof + 2.18,
            uv_scale,
        );
        pieces += 1;
    }
    pieces
}

/// Extruded 3D emissive sign box: cabinet rails into `frame_mesh`, the
/// emissive face recessed inside the frame into `sign_mesh`, and steel wall
/// brackets into `bracket_mesh`.
#[allow(clippy::too_many_arguments)]
pub fn push_emissive_sign_box(
    frame_mesh: &mut CpuMesh,
    sign_mesh: &mut CpuMesh,
    bracket_mesh: &mut CpuMesh,
    frame: WingFrame,
    u0: f32,
    u1: f32,
    v_face: f32,
    depth: f32,
    y0: f32,
    y1: f32,
    border: f32,
    uv_scale: f32,
) {
    let depth = depth.max(0.12);
    let border = border.clamp(0.04, ((u1 - u0) * 0.25).min((y1 - y0) * 0.25).max(0.04));
    // Extruded cabinet rails.
    push_wing_box(
        frame_mesh,
        frame,
        u0,
        u1,
        v_face - KIT_EMBED_M,
        v_face + depth,
        y1 - border,
        y1,
        uv_scale,
    );
    push_wing_box(
        frame_mesh,
        frame,
        u0,
        u1,
        v_face - KIT_EMBED_M,
        v_face + depth,
        y0,
        y0 + border,
        uv_scale,
    );
    push_wing_box(
        frame_mesh,
        frame,
        u0,
        u0 + border,
        v_face - KIT_EMBED_M,
        v_face + depth,
        y0,
        y1,
        uv_scale,
    );
    push_wing_box(
        frame_mesh,
        frame,
        u1 - border,
        u1,
        v_face - KIT_EMBED_M,
        v_face + depth,
        y0,
        y1,
        uv_scale,
    );
    // Emissive face set back 0.05 m inside the frame front.
    push_wing_box(
        sign_mesh,
        frame,
        u0 + border,
        u1 - border,
        v_face + depth - 0.07,
        v_face + depth - 0.02,
        y0 + border,
        y1 - border,
        uv_scale,
    );
    // Steel mounting brackets anchored into the wall.
    for frac in [0.2f32, 0.8] {
        let by = y0 + (y1 - y0) * frac;
        for bu in [u0 + 0.16, u1 - 0.28] {
            push_wing_box(
                bracket_mesh,
                frame,
                bu,
                bu + 0.12,
                v_face - KIT_EMBED_M,
                v_face + 0.06,
                by - 0.06,
                by + 0.06,
                uv_scale,
            );
        }
    }
}

/// Ground-floor shop depth: plinth band, projecting threshold step, recessed
/// door with surround and mullion, and display-window reveals either side.
/// Returns the number of shopfront bays emitted (1 door + up to 2 displays).
#[allow(clippy::too_many_arguments)]
pub fn push_shopfront_depth(
    frame_mesh: &mut CpuMesh,
    glass_mesh: &mut CpuMesh,
    frame: WingFrame,
    u0: f32,
    u1: f32,
    v_face: f32,
    y0: f32,
    y1: f32,
    door_u: f32,
    recess: f32,
    threshold_h: f32,
    plinth_h: f32,
    uv_scale: f32,
) -> usize {
    let recess = recess.max(0.08);
    let threshold_h = threshold_h.max(0.06);
    let plinth_h = plinth_h.max(0.1);
    let mut bays = 0usize;
    // Stone plinth band.
    push_wing_box(
        frame_mesh,
        frame,
        u0,
        u1,
        v_face - KIT_EMBED_M,
        v_face + 0.12,
        y0,
        y0 + plinth_h,
        uv_scale,
    );
    // Threshold step in front of the door.
    let door_half = 0.62;
    push_wing_box(
        frame_mesh,
        frame,
        door_u - door_half - 0.12,
        door_u + door_half + 0.12,
        v_face - KIT_EMBED_M,
        v_face + 0.38,
        y0,
        y0 + threshold_h,
        uv_scale,
    );
    // Door surround jambs and header.
    let door_y0 = y0 + threshold_h;
    let door_y1 = (y1 - 0.2).max(door_y0 + 0.8);
    let surround = v_face + 0.16;
    for (a, b) in [
        (door_u - door_half - 0.12, door_u - door_half),
        (door_u + door_half, door_u + door_half + 0.12),
    ] {
        push_wing_box(
            frame_mesh,
            frame,
            a,
            b,
            v_face - KIT_EMBED_M,
            surround,
            door_y0,
            door_y1,
            uv_scale,
        );
    }
    push_wing_box(
        frame_mesh,
        frame,
        door_u - door_half - 0.12,
        door_u + door_half + 0.12,
        v_face - KIT_EMBED_M,
        surround + 0.02,
        door_y1,
        y1,
        uv_scale,
    );
    // Recessed door leaves behind the surround plane, plus a centre mullion.
    let glass_v0 = v_face + 0.02;
    let glass_v1 = v_face + 0.02 + recess * 0.25;
    push_wing_box(
        glass_mesh,
        frame,
        door_u - door_half + 0.04,
        door_u + door_half - 0.04,
        glass_v0,
        glass_v1,
        door_y0,
        door_y1,
        uv_scale,
    );
    push_wing_box(
        frame_mesh,
        frame,
        door_u - 0.04,
        door_u + 0.04,
        glass_v0,
        glass_v1 + 0.06,
        door_y0,
        door_y1,
        uv_scale,
    );
    bays += 1;

    // Display-window reveals either side of the door.
    let sill_y = y0 + plinth_h.max(threshold_h) + 0.1;
    let regions = [
        (u0 + 0.22, door_u - door_half - 0.24),
        (door_u + door_half + 0.24, u1 - 0.22),
    ];
    for (a, b) in regions {
        if b - a < 0.7 || y1 - 0.18 <= sill_y + 0.5 {
            continue;
        }
        // Header and sill.
        push_wing_box(
            frame_mesh,
            frame,
            a,
            b,
            v_face - KIT_EMBED_M,
            surround,
            y1 - 0.18,
            y1,
            uv_scale,
        );
        push_wing_box(
            frame_mesh,
            frame,
            a,
            b,
            v_face - KIT_EMBED_M,
            surround,
            sill_y - 0.12,
            sill_y,
            uv_scale,
        );
        // Jambs.
        for (ja, jb) in [(a, a + 0.1), (b - 0.1, b)] {
            push_wing_box(
                frame_mesh,
                frame,
                ja,
                jb,
                v_face - KIT_EMBED_M,
                surround,
                sill_y,
                y1 - 0.18,
                uv_scale,
            );
        }
        // Recessed display glass.
        push_wing_box(
            glass_mesh,
            frame,
            a + 0.1,
            b - 0.1,
            glass_v0,
            glass_v1,
            sill_y,
            y1 - 0.18,
            uv_scale,
        );
        bays += 1;
    }
    bays
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> WingFrame {
        WingFrame::from_forward(Vec2::new(10.0, -4.0), Vec2::new(0.0, 1.0))
    }

    fn check_finite(mesh: &CpuMesh) {
        for vertex in &mesh.verts {
            for value in vertex.pos.iter().chain(vertex.normal.iter()) {
                assert!(value.is_finite(), "non-finite vertex {vertex:?}");
            }
        }
    }

    fn v_bounds(mesh: &CpuMesh, frame: WingFrame) -> (f32, f32) {
        let fwd = Vec3::new(frame.forward.x, 0.0, frame.forward.y);
        let origin = Vec3::new(frame.origin.x, 0.0, frame.origin.y);
        let mut min = f32::MAX;
        let mut max = f32::MIN;
        for vertex in &mesh.verts {
            let v = (Vec3::from(vertex.pos) - origin).dot(fwd);
            min = min.min(v);
            max = max.max(v);
        }
        (min, max)
    }

    fn y_bounds(mesh: &CpuMesh) -> (f32, f32) {
        let mut min = f32::MAX;
        let mut max = f32::MIN;
        for vertex in &mesh.verts {
            min = min.min(vertex.pos[1]);
            max = max.max(vertex.pos[1]);
        }
        (min, max)
    }

    #[test]
    fn cornice_projects_and_window_grid_is_recessed() {
        let frame = frame();
        let mut cornice = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        push_cornice(
            &mut cornice,
            frame,
            -4.0,
            4.0,
            0.0,
            CORNICE_DEPTH_M,
            12.0,
            0.3,
            2.0,
        );
        check_finite(&cornice);
        let (_, vmax) = v_bounds(&cornice, frame);
        assert!(
            vmax >= CORNICE_DEPTH_M + 0.03,
            "cornice only projects {vmax} m"
        );
        assert!(!cornice.indices.is_empty());

        let mut frame_mesh = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        let mut glass = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        let count = push_recessed_window_grid(
            &mut frame_mesh,
            &mut glass,
            frame,
            -5.0,
            5.0,
            0.0,
            6.0,
            13.0,
            3,
            2,
            0.25,
            0.3,
            0.22,
            0.12,
            0.07,
            2.0,
        );
        assert_eq!(count, 6);
        check_finite(&frame_mesh);
        check_finite(&glass);
        let (_, frame_v) = v_bounds(&frame_mesh, frame);
        let (_, glass_v) = v_bounds(&glass, frame);
        assert!(frame_v > 0.05, "reveal surround must project: {frame_v}");
        assert!(
            glass_v < 0.0,
            "glass must sit behind the wall plane: {glass_v}"
        );
        assert!(
            frame_v - glass_v > 0.2,
            "reveal depth too shallow: {frame_v} vs {glass_v}"
        );
        // Window count scales with the grid dimensions.
        let mut f2 = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        let mut g2 = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        let count2 = push_recessed_window_grid(
            &mut f2, &mut g2, frame, -5.0, 5.0, 0.0, 6.0, 13.0, 5, 3, 0.2, 0.2, 0.2, 0.1, 0.06, 2.0,
        );
        assert_eq!(count2, 15);
        assert!(f2.verts.len() > frame_mesh.verts.len());
        assert!(g2.verts.len() > glass.verts.len());
    }

    #[test]
    fn awning_balcony_and_shopfront_add_ground_floor_depth() {
        let frame = frame();
        let mut awning = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        push_awning(
            &mut awning,
            frame,
            -3.0,
            3.0,
            0.0,
            1.1,
            3.6,
            0.24,
            0.08,
            2.0,
        );
        check_finite(&awning);
        let (_, vmax) = v_bounds(&awning, frame);
        assert!(
            vmax >= 1.1 - 1e-3,
            "awning must project its full depth: {vmax}"
        );
        let (ymin, _) = y_bounds(&awning);
        assert!(ymin < 3.6 - 0.2, "awning valance must hang below the deck");
        // A canopy out to 1.1 m must stay finite and closed.
        assert!(awning.verts.len() >= 4 * 8);

        let mut balcony = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        push_balcony(
            &mut balcony,
            frame,
            0.0,
            2.4,
            0.0,
            1.0,
            15.0,
            0.16,
            1.0,
            2.0,
        );
        check_finite(&balcony);
        let (_, vmax) = v_bounds(&balcony, frame);
        assert!(vmax >= 1.0, "balcony must project 1.0 m: {vmax}");
        let (_, ymax) = y_bounds(&balcony);
        assert!(
            ymax >= 15.0 + 0.16 + 1.0 - 1e-3,
            "balcony rail missing: {ymax}"
        );

        let mut shop_frame = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        let mut shop_glass = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        let bays = push_shopfront_depth(
            &mut shop_frame,
            &mut shop_glass,
            frame,
            -5.0,
            5.0,
            0.0,
            0.0,
            4.2,
            0.6,
            0.32,
            0.12,
            0.35,
            2.0,
        );
        assert!(bays >= 1, "shopfront must emit the door bay");
        check_finite(&shop_frame);
        check_finite(&shop_glass);
        let (_, frame_v) = v_bounds(&shop_frame, frame);
        let (_, glass_v) = v_bounds(&shop_glass, frame);
        assert!(
            frame_v >= 0.34,
            "door threshold/surround must project: {frame_v}"
        );
        assert!(
            glass_v < frame_v - 0.1,
            "shop glass must sit behind the surround: {glass_v} vs {frame_v}"
        );
        let (ymin, ymax) = y_bounds(&shop_frame);
        assert!(ymin <= 0.001 && ymax >= 4.2 - 1e-3);
    }

    #[test]
    fn rooftop_clutter_is_deterministic_and_covers_the_roof() {
        let frame = frame();
        let mut a = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        let mut b = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        let pieces_a = push_rooftop_clutter(&mut a, frame, -6.0, 6.0, -4.0, 0.0, 40.0, 17, 2.0);
        let pieces_b = push_rooftop_clutter(&mut b, frame, -6.0, 6.0, -4.0, 0.0, 40.0, 17, 2.0);
        assert!(
            pieces_a >= 4,
            "expected coping, rack, tank and mast: {pieces_a}"
        );
        assert_eq!(pieces_a, pieces_b);
        assert_eq!(a.verts.len(), b.verts.len());
        check_finite(&a);
        let (ymin, ymax) = y_bounds(&a);
        assert!(
            ymin >= 40.0 - 0.5 && ymax > 42.0,
            "antenna mast missing: {ymax}"
        );
        let fwd = Vec3::new(frame.forward.x, 0.0, frame.forward.y);
        let right = Vec3::new(frame.right.x, 0.0, frame.right.y);
        let origin = Vec3::new(frame.origin.x, 0.0, frame.origin.y);
        for vertex in &a.verts {
            let rel = Vec3::from(vertex.pos) - origin;
            let u = rel.dot(right);
            let v = rel.dot(fwd);
            assert!((-6.3..=6.3).contains(&u), "clutter u out of roof: {u}");
            assert!((-4.3..=0.3).contains(&v), "clutter v out of roof: {v}");
        }
    }

    #[test]
    fn sign_box_is_extruded_with_recessed_emissive_face() {
        let frame = frame();
        let mut frame_mesh = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        let mut sign_mesh = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        let mut brackets = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        push_emissive_sign_box(
            &mut frame_mesh,
            &mut sign_mesh,
            &mut brackets,
            frame,
            -3.0,
            3.0,
            0.0,
            0.34,
            8.0,
            9.2,
            0.11,
            2.0,
        );
        check_finite(&frame_mesh);
        check_finite(&sign_mesh);
        check_finite(&brackets);
        assert!(!frame_mesh.verts.is_empty() && !sign_mesh.verts.is_empty());
        assert!(!brackets.verts.is_empty());
        let (frame_min, frame_max) = v_bounds(&frame_mesh, frame);
        let (sign_min, sign_max) = v_bounds(&sign_mesh, frame);
        let (bracket_min, _) = v_bounds(&brackets, frame);
        assert!(
            frame_max >= 0.34 - 1e-3,
            "cabinet frame not extruded: {frame_max}"
        );
        assert!(
            sign_max <= frame_max - 0.01,
            "emissive face must be recessed inside the frame: {sign_max} vs {frame_max}"
        );
        assert!(
            sign_min > 0.0,
            "emissive face sits behind the wall plane: {sign_min}"
        );
        assert!(
            bracket_min <= -KIT_EMBED_M + 1e-3,
            "brackets must anchor into the wall: {bracket_min}"
        );
        assert!(frame_min < 0.0, "cabinet must embed into the wall plane");
    }
}
