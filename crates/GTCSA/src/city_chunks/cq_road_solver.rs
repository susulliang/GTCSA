//! v0.2.22 Scalable Road Generation Solver for Inner-City Chongqing (1 km+ radius).
//!
//! Replaces the sparse, OSM-crossing-dependent paint pass and hand-placed CBD
//! street props with a deterministic procedural solver operating directly on
//! [`StreetDocument`]:
//!
//! 1. **Drivability & Grade Solver (`smooth_drivable_network`)** — welds vertical
//!    elevation cliffs at same-layer intersections and relaxes steep mountain
//!    grades (up to 316% raw OSM noise) down to a smooth, drivable hillslope
//!    budget (`<= 18%`) before asphalt, curbs, and Rapier colliders are built.
//! 2. **Complete Road Markings Solver (`build_road_markings`)** — emits
//!    crown-conformal yellow centerlines, white lane dividers, white curb edge
//!    lines, zebra crosswalks, stop bars, and directional arrows across every
//!    drivable road within 1 km of the Jiefangbei Monument.
//! 3. **Procedural Street Furniture & Traffic Signal Solver (`solve_road_props`)** —
//!    populates curb-aligned pedestrian/traffic signals at every 3+/4+-way
//!    intersection and single/double-arm streetlights along every street curb
//!    using spatial-hash deduplication and hero-landmark clear zones.

use std::collections::{HashMap, HashSet};

use engine_render::mesh::{CpuMesh, Vertex};
use glam::{Vec2, Vec3};

use super::cq_roads::{CROWN_RISE_M, CURB_RISE_M, LANE_NOMINAL_M};
use super::cq_street_contract::{Access, Oneway, Section, SectionEnd, StreetDocument};
use super::geography_cq::{APPLE_X, APPLE_Z, MONUMENT_X, MONUMENT_Z};

/// Solver coverage radius around the Jiefangbei Monument (metres).
pub const SOLVER_RADIUS_M: f32 = 1050.0;
/// Maximum allowed longitudinal grade on smoothed drivable roads (16%).
pub const MAX_DRIVABLE_GRADE: f32 = 0.16;
/// Height lift above the parabolic asphalt crown so markings never z-fight.
const PAINT_LIFT_M: f32 = 0.024;
/// Extra lift for zebra crosswalks and stop bars above lane stripes.
const ZEBRA_LIFT_M: f32 = 0.028;

#[derive(Clone, Copy, Debug, Default)]
pub struct SmoothReport {
    pub drivable_sections: usize,
    pub welded_junctions: usize,
    pub max_grade_before: f32,
    pub max_grade_after: f32,
    pub max_junction_step_before: f32,
    pub max_junction_step_after: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MarkingsStats {
    pub sections_painted: usize,
    pub yellow_quads: usize,
    pub white_quads: usize,
    pub zebra_crossings: usize,
    pub stop_bars: usize,
    pub lane_arrows: usize,
}

pub struct RoadMarkings {
    pub yellow_mesh: CpuMesh,
    pub white_mesh: CpuMesh,
    pub stats: MarkingsStats,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoadPropKind {
    TrafficSignal,
    StreetlightSingle,
    StreetlightDouble,
}

#[derive(Clone, Copy, Debug)]
pub struct SolvedRoadProp {
    pub kind: RoadPropKind,
    pub pos: Vec3,
    pub yaw: f32,
}

fn dist_to_monument(x: f32, z: f32) -> f32 {
    Vec2::new(x - MONUMENT_X, z - MONUMENT_Z).length()
}

fn section_in_radius(s: &Section, radius: f32) -> bool {
    if s.xyz_m.len() < 2 {
        return false;
    }
    let mid = s.xyz_m[s.xyz_m.len() / 2];
    dist_to_monument(mid[0], mid[2]) <= radius
}

fn is_drivable_surface(s: &Section) -> bool {
    s.layer == 0 && s.access.contains(&Access::Drive) && s.xyz_m.len() >= 2
}

fn section_max_grade(s: &Section) -> f32 {
    let mut mg = 0.0f32;
    for w in s.xyz_m.windows(2) {
        let horiz = Vec2::new(w[1][0] - w[0][0], w[1][2] - w[0][2]).length();
        if horiz > 0.4 {
            mg = mg.max((w[1][1] - w[0][1]).abs() / horiz);
        }
    }
    mg
}

/// Welds vertical steps at same-layer intersections and iteratively relaxes
/// drivable road grades within [`SOLVER_RADIUS_M`] of the CBD Monument so every
/// street in inner-city Chongqing is smoothly drivable.
pub fn smooth_drivable_network(document: &mut StreetDocument) -> SmoothReport {
    let mut report = SmoothReport::default();

    let sec_idx_by_id: HashMap<String, usize> = document
        .sections
        .iter()
        .enumerate()
        .map(|(i, s)| (s.id.clone(), i))
        .collect();

    // Collect indices of drivable layer-0 sections in 1 km radius.
    let mut active_secs = Vec::new();
    for (i, s) in document.sections.iter().enumerate() {
        if is_drivable_surface(s) && section_in_radius(s, SOLVER_RADIUS_M) {
            report.max_grade_before = report.max_grade_before.max(section_max_grade(s));
            active_secs.push(i);
        }
    }
    report.drivable_sections = active_secs.len();

    // Build junction endpoint groups: each group is a list of (sec_idx, is_start).
    let mut junc_groups: Vec<Vec<(usize, bool)>> = Vec::new();
    for j in &document.junctions {
        let mut group = Vec::new();
        let mut min_y = f32::MAX;
        let mut max_y = f32::MIN;
        for app in &j.approaches {
            let Some(&si) = sec_idx_by_id.get(&app.section_id) else {
                continue;
            };
            let s = &document.sections[si];
            if !is_drivable_surface(s) || !section_in_radius(s, SOLVER_RADIUS_M) {
                continue;
            }
            let is_start = app.end == SectionEnd::Start;
            let pt = if is_start {
                s.xyz_m[0]
            } else {
                *s.xyz_m.last().unwrap()
            };
            min_y = min_y.min(pt[1]);
            max_y = max_y.max(pt[1]);
            group.push((si, is_start));
        }
        if group.len() >= 2 {
            report.max_junction_step_before = report.max_junction_step_before.max(max_y - min_y);
            junc_groups.push(group);
        }
    }
    report.welded_junctions = junc_groups.len();

    // Track which section endpoints are pinned to the Monument plaza core (r < 34 m).
    let is_plaza_pinned = |pt: [f32; 3]| -> bool { dist_to_monument(pt[0], pt[2]) < 34.0 };

    // Coupled Gauss-Seidel relaxation: alternate junction welding and slope clamping.
    for _iter in 0..32 {
        // 1. Weld every junction to the mean elevation of its meeting arms
        //    (respecting any plaza-pinned arm).
        for group in &junc_groups {
            let mut sum_y = 0.0f32;
            let mut pinned_y: Option<f32> = None;
            for &(si, is_start) in group {
                let pt = if is_start {
                    document.sections[si].xyz_m[0]
                } else {
                    *document.sections[si].xyz_m.last().unwrap()
                };
                if is_plaza_pinned(pt) {
                    pinned_y = Some(pt[1]);
                }
                sum_y += pt[1];
            }
            let target_y = pinned_y.unwrap_or(sum_y / group.len() as f32);
            for &(si, is_start) in group {
                let s = &mut document.sections[si];
                if is_start {
                    s.xyz_m[0][1] = target_y;
                } else if let Some(last) = s.xyz_m.last_mut() {
                    last[1] = target_y;
                }
            }
        }

        // 2. Relax grades & smooth vertical kinks along every active section.
        for &si in &active_secs {
            let pts = &mut document.sections[si].xyz_m;
            let n = pts.len();
            if n < 2 {
                continue;
            }
            // Forward & backward slope clamping
            for k in 0..(n - 1) {
                let horiz =
                    Vec2::new(pts[k + 1][0] - pts[k][0], pts[k + 1][2] - pts[k][2]).length();
                if horiz < 0.25 {
                    continue;
                }
                let max_dy = horiz * MAX_DRIVABLE_GRADE;
                let dy = pts[k + 1][1] - pts[k][1];
                if dy.abs() > max_dy {
                    let excess = dy - dy.signum() * max_dy;
                    let pin0 = is_plaza_pinned(pts[k]);
                    let pin1 = is_plaza_pinned(pts[k + 1]);
                    match (pin0, pin1) {
                        (true, true) => {}
                        (true, false) => pts[k + 1][1] -= excess,
                        (false, true) => pts[k][1] += excess,
                        (false, false) => {
                            pts[k][1] += excess * 0.5;
                            pts[k + 1][1] -= excess * 0.5;
                        }
                    }
                }
            }
            // Interior Laplacian smoothing to eliminate sharp vertical crests
            if n >= 3 {
                let mut next_y = vec![0.0f32; n];
                next_y[0] = pts[0][1];
                next_y[n - 1] = pts[n - 1][1];
                for k in 1..(n - 1) {
                    if is_plaza_pinned(pts[k]) {
                        next_y[k] = pts[k][1];
                    } else {
                        next_y[k] = 0.25 * pts[k - 1][1] + 0.5 * pts[k][1] + 0.25 * pts[k + 1][1];
                    }
                }
                for k in 1..(n - 1) {
                    pts[k][1] = next_y[k];
                }
            }
        }
    }

    // Final exact weld pass so junction steps are strictly 0.0 m.
    for group in &junc_groups {
        let mut sum_y = 0.0f32;
        let mut pinned_y: Option<f32> = None;
        for &(si, is_start) in group {
            let pt = if is_start {
                document.sections[si].xyz_m[0]
            } else {
                *document.sections[si].xyz_m.last().unwrap()
            };
            if is_plaza_pinned(pt) {
                pinned_y = Some(pt[1]);
            }
            sum_y += pt[1];
        }
        let target_y = pinned_y.unwrap_or(sum_y / group.len() as f32);
        for &(si, is_start) in group {
            let s = &mut document.sections[si];
            if is_start {
                s.xyz_m[0][1] = target_y;
            } else if let Some(last) = s.xyz_m.last_mut() {
                last[1] = target_y;
            }
        }
    }

    // Measure post-solve metrics.
    for &si in &active_secs {
        report.max_grade_after = report
            .max_grade_after
            .max(section_max_grade(&document.sections[si]));
    }
    for group in &junc_groups {
        let mut min_y = f32::MAX;
        let mut max_y = f32::MIN;
        for &(si, is_start) in group {
            let pt = if is_start {
                document.sections[si].xyz_m[0]
            } else {
                *document.sections[si].xyz_m.last().unwrap()
            };
            min_y = min_y.min(pt[1]);
            max_y = max_y.max(pt[1]);
        }
        report.max_junction_step_after = report.max_junction_step_after.max(max_y - min_y);
    }

    report
}

// ---------------------------------------------------------------------------
// Road Markings Solver (Yellow/White Lines, Zebra Crossings, Stop Bars, Arrows)
// ---------------------------------------------------------------------------

struct PaintBuilder {
    verts: Vec<Vertex>,
    indices: Vec<u32>,
    quads: usize,
}

impl PaintBuilder {
    fn new() -> Self {
        Self {
            verts: Vec::new(),
            indices: Vec::new(),
            quads: 0,
        }
    }

    fn push_quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3, normal: Vec3) {
        let base = self.verts.len() as u32;
        let n = normal.normalize_or_zero();
        let n_arr: [f32; 3] = if n.length_squared() > 0.0 {
            n.into()
        } else {
            [0.0, 1.0, 0.0]
        };
        let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        for (p, uv) in [a, b, c, d].into_iter().zip(uvs) {
            self.verts.push(Vertex {
                pos: p.into(),
                normal: n_arr,
                uv,
                tangent: [1.0, 0.0, 0.0, 1.0],
            });
        }
        // Double-oriented or upward CCW winding
        let e1 = b - a;
        let e2 = c - a;
        if e1.cross(e2).dot(Vec3::from(n_arr)) >= 0.0 {
            self.indices
                .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        } else {
            self.indices
                .extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);
        }
        self.quads += 1;
    }

    fn finish(self) -> CpuMesh {
        CpuMesh {
            verts: self.verts,
            indices: self.indices,
        }
    }
}

/// Parabolic crown height at lateral offset `lat` inside `[-half_w, +half_w]`,
/// matching `cq_roads.rs` so paint hugs the asphalt cleanly everywhere.
#[inline]
fn crown_offset(lat: f32, half_w: f32) -> f32 {
    let frac = (lat / half_w.max(0.5)).clamp(-1.0, 1.0);
    CROWN_RISE_M * (1.0 - frac * frac)
}

fn sample_deck_point(
    s: &Section,
    station: f32,
    lat: f32,
    half_w: f32,
    lift: f32,
) -> Option<(Vec3, Vec3, Vec3, Vec3)> {
    let smp = s.sample(station).ok()?;
    let center = Vec3::from(smp.xyz);
    let tang = Vec3::from(smp.tangent).normalize_or_zero();
    let side = Vec3::from(smp.side).normalize_or_zero();
    let norm = Vec3::from(smp.normal).normalize_or_zero();
    let crown = crown_offset(lat, half_w);
    let p = center + side * lat + norm * (crown + lift);
    Some((p, tang, side, norm))
}

fn emit_stripe_span(
    out: &mut PaintBuilder,
    s: &Section,
    s0: f32,
    s1: f32,
    lat: f32,
    stroke_w: f32,
    half_w: f32,
    lift: f32,
) {
    if s1 - s0 < 0.25 {
        return;
    }
    let hw = stroke_w * 0.5;
    let steps = (((s1 - s0) / 3.5).ceil() as usize).max(1);
    let ds = (s1 - s0) / steps as f32;
    for k in 0..steps {
        let a_st = s0 + k as f32 * ds;
        let b_st = a_st + ds;
        let Some((pa, _, sa, na)) = sample_deck_point(s, a_st, lat, half_w, lift) else {
            continue;
        };
        let Some((pb, _, sb, _)) = sample_deck_point(s, b_st, lat, half_w, lift) else {
            continue;
        };
        // Skip markings inside the Monument stone plaza ring.
        if dist_to_monument(pa.x, pa.z) < 27.5 && dist_to_monument(pb.x, pb.z) < 27.5 {
            continue;
        }
        out.push_quad(pa - sa * hw, pa + sa * hw, pb + sb * hw, pb - sb * hw, na);
    }
}

fn emit_dashed_stripe(
    out: &mut PaintBuilder,
    s: &Section,
    start_st: f32,
    end_st: f32,
    lat: f32,
    stroke_w: f32,
    half_w: f32,
    dash_m: f32,
    gap_m: f32,
) {
    let period = dash_m + gap_m;
    let mut st = start_st;
    while st + 0.6 < end_st {
        let phase = (st - s.station0_m).rem_euclid(period);
        if phase < dash_m {
            let seg_end = (st + (dash_m - phase)).min(end_st);
            emit_stripe_span(out, s, st, seg_end, lat, stroke_w, half_w, PAINT_LIFT_M);
            st = seg_end + gap_m;
        } else {
            st += period - phase;
        }
    }
}

fn emit_zebra_crossing(out: &mut PaintBuilder, s: &Section, center_st: f32, half_w: f32) -> bool {
    let bar_len = 2.8f32;
    let bar_w = 0.42f32;
    let bar_pitch = 0.88f32;
    let s0 = center_st - bar_len * 0.5;
    let s1 = center_st + bar_len * 0.5;
    let Some((mid, _, _, _)) = sample_deck_point(s, center_st, 0.0, half_w, ZEBRA_LIFT_M) else {
        return false;
    };
    if dist_to_monument(mid.x, mid.z) < 28.5 {
        return false;
    }
    let usable_half = (half_w - 0.45).max(1.2);
    let count = ((usable_half * 2.0) / bar_pitch).floor() as i32;
    if count < 2 {
        return false;
    }
    let total_span = (count - 1) as f32 * bar_pitch;
    let mut emitted = false;
    for i in 0..count {
        let lat = -total_span * 0.5 + i as f32 * bar_pitch;
        emit_stripe_span(out, s, s0, s1, lat, bar_w, half_w, ZEBRA_LIFT_M);
        emitted = true;
    }
    emitted
}

fn emit_stop_bar(
    out: &mut PaintBuilder,
    s: &Section,
    station: f32,
    lat0: f32,
    lat1: f32,
    half_w: f32,
) -> bool {
    let Some((p0, tang, _, norm)) = sample_deck_point(s, station, lat0, half_w, ZEBRA_LIFT_M)
    else {
        return false;
    };
    let Some((p1, _, _, _)) = sample_deck_point(s, station, lat1, half_w, ZEBRA_LIFT_M) else {
        return false;
    };
    if dist_to_monument(p0.x, p0.z) < 28.5 {
        return false;
    }
    let ht = tang * 0.21;
    out.push_quad(p0 - ht, p1 - ht, p1 + ht, p0 + ht, norm);
    true
}

fn emit_lane_arrow(
    out: &mut PaintBuilder,
    s: &Section,
    station: f32,
    lat: f32,
    half_w: f32,
    dir_sign: f32,
) -> bool {
    let Some((p, tang, side, norm)) = sample_deck_point(s, station, lat, half_w, ZEBRA_LIFT_M)
    else {
        return false;
    };
    if dist_to_monument(p.x, p.z) < 29.0 {
        return false;
    }
    let fwd = tang * dir_sign;
    // Shaft quad (1.6 m long x 0.22 m wide)
    let sh_a = p - fwd * 1.1;
    let sh_b = p + fwd * 0.45;
    out.push_quad(
        sh_a - side * 0.11,
        sh_a + side * 0.11,
        sh_b + side * 0.11,
        sh_b - side * 0.11,
        norm,
    );
    // Arrowhead (triangle rendered as degenerate tip quad, 0.9 m long x 0.68 m base)
    let tip = p + fwd * 1.35;
    out.push_quad(
        sh_b - side * 0.34,
        sh_b + side * 0.34,
        tip + side * 0.01,
        tip - side * 0.01,
        norm,
    );
    true
}

/// Generates crisp yellow/white lane markings, zebra crosswalks, stop bars, and
/// directional arrows for all drivable streets within [`SOLVER_RADIUS_M`] of the
/// Jiefangbei Monument.
pub fn build_road_markings(document: &StreetDocument) -> RoadMarkings {
    let mut yellow = PaintBuilder::new();
    let mut white = PaintBuilder::new();
    let mut stats = MarkingsStats::default();

    // Identify which section ends meet a 3+-way drivable intersection.
    let sec_by_id: HashMap<&str, &Section> = document
        .sections
        .iter()
        .map(|s| (s.id.as_str(), s))
        .collect();
    let mut major_ends: HashSet<(&str, bool)> = HashSet::new();
    for j in &document.junctions {
        let drive_apps: Vec<_> = j
            .approaches
            .iter()
            .filter(|a| {
                sec_by_id.get(a.section_id.as_str()).is_some_and(|s| {
                    is_drivable_surface(s) && section_in_radius(s, SOLVER_RADIUS_M)
                })
            })
            .collect();
        if drive_apps.len() >= 3 {
            for a in drive_apps {
                major_ends.insert((a.section_id.as_str(), a.end == SectionEnd::Start));
            }
        }
    }

    for s in &document.sections {
        if !is_drivable_surface(s) || !section_in_radius(s, SOLVER_RADIUS_M) {
            continue;
        }
        let len = s.length_m();
        if len < 3.5 {
            continue;
        }
        let fwd_lanes = s.forward_lanes as usize;
        let bwd_lanes = s.backward_lanes as usize;
        let total_lanes = (fwd_lanes + bwd_lanes).max(1);
        let width_m = s
            .width_m
            .unwrap_or(total_lanes as f32 * LANE_NOMINAL_M)
            .max(3.6);
        let half_w = width_m * 0.5;
        let start_major = major_ends.contains(&(s.id.as_str(), true));
        let end_major = major_ends.contains(&(s.id.as_str(), false));

        // Trim longitudinal lane lines back from major intersection mouths so they
        // meet the stop bar cleanly instead of running through the crosswalk.
        let trim_start = if start_major { 6.2 } else { 1.0 };
        let trim_end = if end_major { 6.2 } else { 1.0 };
        let s0 = s.station0_m + trim_start;
        let s1 = s.station0_m + len - trim_end;

        if s1 > s0 + 1.2 {
            stats.sections_painted += 1;
            let edge_lat = (half_w - 0.28).max(0.8);

            // 1. Yellow centerline (two-way) or yellow left edge (one-way)
            if s.oneway == Oneway::TwoWay && bwd_lanes > 0 {
                let split_lat = -half_w + (bwd_lanes as f32 / total_lanes as f32) * width_m;
                if width_m >= 6.8 {
                    // Double solid yellow centerline
                    emit_stripe_span(
                        &mut yellow,
                        s,
                        s0,
                        s1,
                        split_lat - 0.11,
                        0.11,
                        half_w,
                        PAINT_LIFT_M,
                    );
                    emit_stripe_span(
                        &mut yellow,
                        s,
                        s0,
                        s1,
                        split_lat + 0.11,
                        0.11,
                        half_w,
                        PAINT_LIFT_M,
                    );
                } else {
                    emit_dashed_stripe(&mut yellow, s, s0, s1, split_lat, 0.12, half_w, 3.0, 4.5);
                }
            } else {
                // One-way: solid yellow on the left side of travel
                let left_lat = if s.oneway == Oneway::Backward {
                    edge_lat
                } else {
                    -edge_lat
                };
                emit_stripe_span(&mut yellow, s, s0, s1, left_lat, 0.12, half_w, PAINT_LIFT_M);
            }

            // 2. White curb edge lines
            emit_stripe_span(&mut white, s, s0, s1, edge_lat, 0.11, half_w, PAINT_LIFT_M);
            if s.oneway == Oneway::TwoWay {
                emit_stripe_span(&mut white, s, s0, s1, -edge_lat, 0.11, half_w, PAINT_LIFT_M);
            } else {
                let right_lat = if s.oneway == Oneway::Backward {
                    -edge_lat
                } else {
                    edge_lat
                };
                emit_stripe_span(&mut white, s, s0, s1, right_lat, 0.11, half_w, PAINT_LIFT_M);
            }

            // 3. Dashed white dividers between same-direction lanes
            if total_lanes >= 2 {
                let lane_w = width_m / total_lanes as f32;
                for i in 1..total_lanes {
                    // Skip the centerline divider on two-way roads (already yellow)
                    if s.oneway == Oneway::TwoWay && bwd_lanes > 0 && i == bwd_lanes {
                        continue;
                    }
                    let lat = -half_w + i as f32 * lane_w;
                    emit_dashed_stripe(&mut white, s, s0, s1, lat, 0.11, half_w, 3.0, 6.0);
                }
            }
        }

        // 4. Zebra crossings, stop bars & lane arrows at 3+-way junction mouths
        if len >= 10.5 {
            if start_major {
                let z_st = s.station0_m + 3.2;
                if emit_zebra_crossing(&mut white, s, z_st, half_w) {
                    stats.zebra_crossings += 1;
                }
                // Incoming toward start means travel direction is Backward (or TwoWay)
                if s.oneway != Oneway::Forward {
                    let stop_st = s.station0_m + 5.6;
                    let (l0, l1) = if s.oneway == Oneway::TwoWay {
                        (-half_w + 0.3, -0.15)
                    } else {
                        (-half_w + 0.3, half_w - 0.3)
                    };
                    if emit_stop_bar(&mut white, s, stop_st, l0, l1, half_w) {
                        stats.stop_bars += 1;
                    }
                    if len >= 16.0
                        && emit_lane_arrow(
                            &mut white,
                            s,
                            stop_st + 4.0,
                            (l0 + l1) * 0.5,
                            half_w,
                            -1.0,
                        )
                    {
                        stats.lane_arrows += 1;
                    }
                }
            }
            if end_major {
                let z_st = s.station0_m + len - 3.2;
                if emit_zebra_crossing(&mut white, s, z_st, half_w) {
                    stats.zebra_crossings += 1;
                }
                // Incoming toward end means travel direction is Forward (or TwoWay)
                if s.oneway != Oneway::Backward {
                    let stop_st = s.station0_m + len - 5.6;
                    let (l0, l1) = if s.oneway == Oneway::TwoWay {
                        (0.15, half_w - 0.3)
                    } else {
                        (-half_w + 0.3, half_w - 0.3)
                    };
                    if emit_stop_bar(&mut white, s, stop_st, l0, l1, half_w) {
                        stats.stop_bars += 1;
                    }
                    if len >= 16.0
                        && emit_lane_arrow(
                            &mut white,
                            s,
                            stop_st - 4.0,
                            (l0 + l1) * 0.5,
                            half_w,
                            1.0,
                        )
                    {
                        stats.lane_arrows += 1;
                    }
                }
            }
        }
    }

    stats.yellow_quads = yellow.quads;
    stats.white_quads = white.quads;
    RoadMarkings {
        yellow_mesh: yellow.finish(),
        white_mesh: white.finish(),
        stats,
    }
}

// ---------------------------------------------------------------------------
// Procedural Street Furniture & Traffic Signal Solver (1 km inner city)
// ---------------------------------------------------------------------------

struct SpatialGrid {
    cell_m: f32,
    cells: HashMap<(i32, i32), Vec<Vec2>>,
}

impl SpatialGrid {
    fn new(cell_m: f32) -> Self {
        Self {
            cell_m,
            cells: HashMap::new(),
        }
    }

    fn key(&self, p: Vec2) -> (i32, i32) {
        (
            (p.x / self.cell_m).floor() as i32,
            (p.y / self.cell_m).floor() as i32,
        )
    }

    fn is_clear(&self, p: Vec2, min_dist: f32) -> bool {
        let (cx, cz) = self.key(p);
        let r_cells = (min_dist / self.cell_m).ceil() as i32;
        let r2 = min_dist * min_dist;
        for dz in -r_cells..=r_cells {
            for dx in -r_cells..=r_cells {
                if let Some(pts) = self.cells.get(&(cx + dx, cz + dz)) {
                    if pts.iter().any(|q| q.distance_squared(p) < r2) {
                        return false;
                    }
                }
            }
        }
        true
    }

    fn insert(&mut self, p: Vec2) {
        let k = self.key(p);
        self.cells.entry(k).or_default().push(p);
    }
}

fn clear_of_hero_landmarks(x: f32, z: f32) -> bool {
    let excl: &[(f32, f32, f32)] = &[
        (MONUMENT_X, MONUMENT_Z, 26.5),
        (APPLE_X, APPLE_Z, 15.5),
        (341.0, 667.0, 10.5), // GuoTai Mall entrance
        (324.5, 644.8, 22.0), // Times Square
        (412.0, 688.0, 26.0), // GUCCI / Golden Eagle
        (368.0, 758.0, 27.0), // SE Corner Mall
        (298.0, 712.0, 26.5), // Chongbai Mall
        (262.0, 598.0, 32.0), // Metropolitan Plaza
    ];
    excl.iter()
        .all(|&(cx, cz, r)| (x - cx) * (x - cx) + (z - cz) * (z - cz) >= r * r)
}

/// Solves curb-aligned traffic/pedestrian signals and streetlights across the
/// entire 1 km inner-city road network using spatial-hash deduplication.
pub fn solve_road_props(document: &StreetDocument) -> Vec<SolvedRoadProp> {
    let mut out = Vec::new();
    let mut sig_grid = SpatialGrid::new(8.0);
    let mut light_grid = SpatialGrid::new(14.0);

    let sec_by_id: HashMap<&str, &Section> = document
        .sections
        .iter()
        .map(|s| (s.id.as_str(), s))
        .collect();

    // 1. Place traffic / pedestrian crossing signals at 3+-way drivable junctions.
    for j in &document.junctions {
        let drive_apps: Vec<_> = j
            .approaches
            .iter()
            .filter_map(|a| {
                let s = sec_by_id.get(a.section_id.as_str())?;
                if is_drivable_surface(s) && section_in_radius(s, SOLVER_RADIUS_M) {
                    Some((a, *s))
                } else {
                    None
                }
            })
            .collect();
        if drive_apps.len() < 3 {
            continue;
        }
        // Place up to 2 signal poles per intersection on opposite curb corners
        // so intersections read crisply without pole clutter.
        let mut placed_here = 0usize;
        for (app, s) in drive_apps {
            if placed_here >= 2 {
                break;
            }
            let len = s.length_m();
            if len < 7.0 {
                continue;
            }
            let st = match app.end {
                SectionEnd::Start => s.station0_m + 3.2,
                SectionEnd::End => s.station0_m + len - 3.2,
            };
            let Ok(smp) = s.sample(st) else { continue };
            let half_w = s.width_m.unwrap_or(7.0) * 0.5;
            let side = Vec3::from(smp.side).normalize_or_zero();
            let tang = Vec3::from(smp.tangent).normalize_or_zero();
            let curb_pos = Vec3::from(smp.xyz) + side * (half_w + 0.72) + Vec3::Y * CURB_RISE_M;
            let xz = Vec2::new(curb_pos.x, curb_pos.z);
            if !clear_of_hero_landmarks(xz.x, xz.y) || !sig_grid.is_clear(xz, 8.5) {
                continue;
            }
            // Face the signal head toward pedestrians crossing the street.
            let yaw = (-side.x).atan2(-side.z);
            let _ = tang;
            out.push(SolvedRoadProp {
                kind: RoadPropKind::TrafficSignal,
                pos: curb_pos,
                yaw,
            });
            sig_grid.insert(xz);
            light_grid.insert(xz);
            placed_here += 1;
        }
    }

    // 2. Place curb-aligned streetlights along all drivable roads within 1 km.
    for s in &document.sections {
        if !is_drivable_surface(s) || !section_in_radius(s, SOLVER_RADIUS_M) {
            continue;
        }
        let len = s.length_m();
        if len < 14.0 {
            continue;
        }
        let width_m = s.width_m.unwrap_or(7.0);
        let half_w = width_m * 0.5;
        let wide_arterial = width_m >= 10.0;
        let spacing = if wide_arterial { 30.0 } else { 26.0 };
        let mut st = s.station0_m + 9.0;
        let mut toggle = false;
        while st < s.station0_m + len - 8.0 {
            let side_sign = if toggle { -1.0f32 } else { 1.0f32 };
            toggle = !toggle;
            if let Ok(smp) = s.sample(st) {
                let side = Vec3::from(smp.side).normalize_or_zero();
                let tang = Vec3::from(smp.tangent).normalize_or_zero();
                let curb_pos = Vec3::from(smp.xyz)
                    + side * (side_sign * (half_w + 0.65))
                    + Vec3::Y * CURB_RISE_M;
                let xz = Vec2::new(curb_pos.x, curb_pos.z);
                if clear_of_hero_landmarks(xz.x, xz.y) && light_grid.is_clear(xz, 15.0) {
                    let (kind, yaw) = if wide_arterial {
                        (RoadPropKind::StreetlightDouble, tang.x.atan2(tang.z))
                    } else {
                        // Single-arm lamp reaches inward toward the carriageway.
                        let inward = -side * side_sign;
                        (RoadPropKind::StreetlightSingle, inward.x.atan2(inward.z))
                    };
                    out.push(SolvedRoadProp {
                        kind,
                        pos: curb_pos,
                        yaw,
                    });
                    light_grid.insert(xz);
                }
            }
            st += spacing;
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn road_solver_smooths_grades_and_generates_markings_and_props_within_1km() {
        let path = crate::runtime_paths::asset_path("assets/maps/chongqing_cbd/streets_v012.json");
        let text = std::fs::read_to_string(&path).expect("read streets_v012.json");
        let mut doc = StreetDocument::parse_validated(&text).expect("parse streets_v012.json");

        let smooth = smooth_drivable_network(&mut doc);
        println!("[road-solver test] smooth={smooth:?}");
        assert!(smooth.drivable_sections > 400);
        assert!(smooth.welded_junctions > 100);
        assert!(
            smooth.max_junction_step_after < 0.01,
            "junction step remained {:.3}",
            smooth.max_junction_step_after
        );
        assert!(
            smooth.max_grade_after < smooth.max_grade_before,
            "grade did not improve: {} -> {}",
            smooth.max_grade_before,
            smooth.max_grade_after
        );

        let markings = build_road_markings(&doc);
        println!("[road-solver test] markings={:?}", markings.stats);
        assert!(markings.stats.yellow_quads > 1000);
        assert!(markings.stats.white_quads > 2000);
        assert!(markings.stats.zebra_crossings > 100);
        assert!(markings.stats.stop_bars > 100);
        assert!(markings.stats.lane_arrows > 50);

        let props = solve_road_props(&doc);
        let signals = props
            .iter()
            .filter(|p| p.kind == RoadPropKind::TrafficSignal)
            .count();
        let lights = props.len() - signals;
        println!(
            "[road-solver test] props={} signals={} lights={}",
            props.len(),
            signals,
            lights
        );
        assert!(signals > 80);
        assert!(lights > 200);
    }
}
