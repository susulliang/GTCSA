//! v0.2.22+ Global Road Generation Solver for Walled-City Chongqing.
//!
//! Solves drivable continuity, smooth vertical curvature, bold road markings,
//! and curb-aligned street furniture directly on [`StreetDocument`]:
//!
//! 1. **Global Elevation & C¹ Seam Solver (`smooth_drivable_network`)**:
//!    - Subdivides long `layer == 0` road spans (`> 6 m`) into dense control
//!      points so vertical curves bend smoothly instead of kinking at vertices.
//!    - Clusters **every** coincident `layer == 0` endpoint (both `drive` AND
//!      `walk` sections!) by shared OSM node ID (`from`/`to`), `junctions`
//!      approaches, AND spatial XZ proximity (`<= 1.5 m`).
//!    - Smoothly blends the Monument plaza datum (`81.02 m`) with a cosine
//!      falloff (`28 m .. 85 m`) so there is never a hard step at the plaza edge.
//!    - Runs 64 coupled Gauss-Seidel iterations of junction welding, slope
//!      clamping (`<= 15%`), and interior C¹ Laplacian smoothing, eliminating all
//!      218+ vertical seam cliffs (`max_node_step -> 0.000 m`).
//! 2. **Bold Continuous Road Markings (`build_road_markings`)**:
//!    - Derives realistic lane counts from `width_m` when OSM under-reports
//!      lanes on wide boulevards (e.g. 22–30 m avenues).
//!    - Emits `0.18 m` wide yellow centerlines, white curb edge lines, dashed
//!      white lane dividers, `0.48 m` zebra crosswalks, `0.48 m` stop bars, and
//!      directional arrows sampled every `2.0 m` at `0.048 m` above the parabolic
//!      asphalt crown so stripes stay continuous and crisp at every angle.
//! 3. **Procedural Street Furniture & Traffic Signals (`solve_road_props`)**:
//!    - Places curb-aligned pedestrian/traffic signals at every 3+/4+-way
//!      intersection and single/double-arm streetlights along every drivable curb
//!      within 1 km using spatial-hash deduplication and landmark clear zones.

use std::collections::HashMap;

use engine_render::mesh::{CpuMesh, Vertex};
use glam::{Vec2, Vec3};

use super::cq_roads::{CROWN_RISE_M, CURB_RISE_M, LANE_NOMINAL_M};
use super::cq_street_contract::{Access, Oneway, Section, SectionEnd, StreetDocument};
use super::geography_cq::{APPLE_X, APPLE_Z, MONUMENT_X, MONUMENT_Z};

/// Solver coverage radius around the Jiefangbei Monument (metres): covers 100%
/// of the walled-city road network (`[-896..1536] x [-384..1664]`, max ~1565 m).
pub const SOLVER_RADIUS_M: f32 = 2000.0;
/// Maximum allowed longitudinal grade on smoothed drivable roads (12%).
pub const MAX_DRIVABLE_GRADE: f32 = 0.12;
/// Target plaza deck elevation near the Monument core (metres).
const PLAZA_CORE_Y: f32 = 81.02;
/// Height lift above the parabolic asphalt crown so markings never clip under
/// sloped or curved road triangles.
const PAINT_LIFT_M: f32 = 0.068;
/// Extra lift for zebra crosswalks, stop bars, and arrows above lane stripes.
const ZEBRA_LIFT_M: f32 = 0.078;
/// Maximum spine segment length after subdivision for smooth C¹ vertical curves.
const SUBDIV_MAX_SEG_M: f32 = 5.0;

#[derive(Clone, Copy, Debug, Default)]
pub struct SmoothReport {
    pub active_sections: usize,
    pub drivable_sections: usize,
    /// Active sections on an authored layer above the surface (`layer > 0`).
    pub elevated_sections: usize,
    /// Weld clusters whose members do not all sit on one authored layer.
    pub cross_layer_welds: usize,
    /// Sections whose whole profile is a flight and was left as authored.
    pub stair_sections_preserved: usize,
    pub welded_nodes: usize,
    pub max_grade_before: f32,
    pub max_grade_after: f32,
    pub max_node_step_before: f32,
    pub max_node_step_after: f32,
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

fn is_surface_layer(s: &Section) -> bool {
    s.layer == 0 && s.xyz_m.len() >= 2
}

/// Sections that carry walkable support and therefore take part in the solve.
///
/// v0.4.1: this used to be `layer == 0`, which meant an authored elevated layer
/// was not merely unreachable, it was *unweldable*: 嘉陵江滨江路 at the 洪崖洞
/// site is `layer + 1` on one carriageway and `layer 0` on the other (the OSM
/// extract tags `bridge=yes` on one way only), so the riverside landing could
/// never join the surface network by construction. Every authored layer at or
/// above the surface is support now; underground decks (`layer < 0`) are not,
/// because the bake samples their y from the DEM above them rather than from a
/// bore profile (reported as a data gap), so welding them to the surface would
/// invent a vertical.
fn is_support_section(s: &Section) -> bool {
    s.layer >= 0 && s.xyz_m.len() >= 2
}

fn is_drivable_surface(s: &Section) -> bool {
    s.layer >= 0 && s.access.contains(&Access::Drive) && s.xyz_m.len() >= 2
}

/// Largest vertical gap two coincident endpoints may have and still be welded
/// when they sit on different authored layers (metres).
///
/// A shared OSM node is a topological connection, but the bake's y is a DEM
/// sample, so a deck end and the road it lands on can disagree by the deck
/// clearance. Over this gap the pair is a stacked crossing, not a weld: a
/// 嘉陵江滨江路 carriageway 9.9 m above the at-grade road beside it keeps its
/// deck, and the authored bridge-head ramp is what joins the two levels. At or
/// under it the two ends really do meet, and the weld settles them together.
const WELD_STACK_TOL_M: f32 = 2.0;

/// A flight keeps its authored profile: no subdivision, no grade clamp, no
/// Laplacian. Its endpoints still weld, so it stays attached to both roads.
///
/// Only an *authored* flight qualifies (`material = stairs`). A baked street
/// whose DEM sample happens to exceed the foot cap is a profile the solver must
/// still flatten, or the cliff noise stays in the collision surface.
fn preserves_profile(s: &Section) -> bool {
    s.material == "stairs" && s.is_stairs()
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

/// Smooth cosine blend weight toward the Monument plaza datum (`81.02 m`):
/// `1.0` inside `r <= 28 m`, smoothly tapering to `0.0` at `r >= 85 m`.
#[inline]
fn plaza_blend_weight(x: f32, z: f32) -> f32 {
    let r = dist_to_monument(x, z);
    if r <= 28.0 {
        1.0
    } else if r >= 85.0 {
        0.0
    } else {
        let t = (r - 28.0) / (85.0 - 28.0);
        0.5 * (1.0 + (t * std::f32::consts::PI).cos())
    }
}

/// Subdivides any segment longer than [`SUBDIV_MAX_SEG_M`] along a section spine
/// so iterative smoothing produces smooth C¹ vertical curves instead of kinks.
fn subdivide_section_spine(s: &mut Section) {
    if s.xyz_m.len() < 2 {
        return;
    }
    let mut out = Vec::with_capacity(s.xyz_m.len() * 2);
    out.push(s.xyz_m[0]);
    for w in s.xyz_m.windows(2) {
        let a = Vec3::from(w[0]);
        let b = Vec3::from(w[1]);
        let horiz = Vec2::new(b.x - a.x, b.z - a.z).length();
        let segs = ((horiz / SUBDIV_MAX_SEG_M).ceil() as usize).clamp(1, 32);
        for k in 1..=segs {
            let t = k as f32 / segs as f32;
            let p = a.lerp(b, t);
            out.push([p.x, p.y, p.z]);
        }
    }
    s.xyz_m = out;
}

/// The elevation one weld cluster settles on.
///
/// Members on a single authored layer keep the drive-weighted mean this solver
/// has always used. A cluster that spans layers settles on the weighted mean of
/// its **lowest** layer instead: that layer is the surveyed surface, so an
/// elevated carriageway end at a shared node ramps down onto the road it lands
/// beside (嘉陵江滨江路's `layer +1` carriageway) rather than dragging the road up
/// to a bridge-floor estimate.
fn weld_target(document: &StreetDocument, group: &[(usize, bool)]) -> f32 {
    let min_layer = group
        .iter()
        .map(|&(si, _)| document.sections[si].layer)
        .min()
        .unwrap_or(0);
    let mut w_sum = 0.0f32;
    let mut y_sum = 0.0f32;
    for &(si, is_start) in group {
        let s = &document.sections[si];
        if s.layer != min_layer {
            continue;
        }
        let pt = if is_start {
            s.xyz_m[0]
        } else {
            *s.xyz_m.last().unwrap()
        };
        let arm_w = if s.access.contains(&Access::Drive) {
            3.0
        } else {
            1.0
        };
        w_sum += arm_w;
        y_sum += pt[1] * arm_w;
    }
    y_sum / w_sum.max(1.0)
}

/// Welds ALL coincident `layer == 0` road endpoints (both `drive` and `walk`,
/// whether linked via `junctions`, shared `from`/`to` node IDs, or spatial XZ
/// proximity `<= 1.5 m`) and relaxes grades & vertical curvature across the
/// entire 1 km inner-city network.
pub fn smooth_drivable_network(document: &mut StreetDocument) -> SmoothReport {
    let mut report = SmoothReport::default();

    let sec_idx_by_id: HashMap<String, usize> = document
        .sections
        .iter()
        .enumerate()
        .map(|(i, s)| (s.id.clone(), i))
        .collect();

    // 1. Collect every support section in the solver radius, whatever layer it
    //    is authored on: the surface, the 滨江路 riverside deck and every other
    //    elevated carriageway all carry walkable support.
    let mut active_secs = Vec::new();
    let mut preserved_secs = Vec::new();
    for (i, s) in document.sections.iter().enumerate() {
        if is_support_section(s) && section_in_radius(s, SOLVER_RADIUS_M) {
            if is_drivable_surface(s) {
                report.drivable_sections += 1;
                report.max_grade_before = report.max_grade_before.max(section_max_grade(s));
            }
            if s.layer > 0 {
                report.elevated_sections += 1;
            }
            if preserves_profile(s) {
                report.stair_sections_preserved += 1;
                preserved_secs.push(i);
            }
            active_secs.push(i);
        }
    }
    report.active_sections = active_secs.len();

    // 2. Subdivide long spans before relaxation so vertical curves stay C¹ smooth.
    //    A flight is already a node per riser and must not be resampled.
    for &si in &active_secs {
        if preserved_secs.contains(&si) {
            continue;
        }
        subdivide_section_spine(&mut document.sections[si]);
    }

    // 3. Build unified endpoint weld clusters via Union-Find across:
    //    (a) shared `from`/`to` OSM node IDs,
    //    (b) `document.junctions` approaches,
    //    (c) spatial XZ proximity <= 1.5 m.
    // Endpoint ID: `ep_id = 2 * k` for start of `active_secs[k]`, `2 * k + 1` for end.
    let n_ep = active_secs.len() * 2;
    let mut parent: Vec<usize> = (0..n_ep).collect();
    fn find(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    fn union(p: &mut [usize], a: usize, b: usize) {
        let ra = find(p, a);
        let rb = find(p, b);
        if ra != rb {
            p[rb] = ra;
        }
    }

    let mut sec_to_active: HashMap<usize, usize> = HashMap::with_capacity(active_secs.len());
    let mut node_id_map: HashMap<String, Vec<(usize, f32, i32)>> = HashMap::new();
    let mut spatial_buckets: HashMap<(i32, i32), Vec<(usize, Vec2, f32, i32)>> = HashMap::new();

    for (k, &si) in active_secs.iter().enumerate() {
        sec_to_active.insert(si, k);
        let s = &document.sections[si];
        let ends = [
            (2 * k, s.from.as_deref(), s.xyz_m[0]),
            (2 * k + 1, s.to.as_deref(), *s.xyz_m.last().unwrap()),
        ];
        for (ep, opt_nid, pt) in ends {
            if let Some(nid) = opt_nid {
                // A shared OSM node is a topological connection, but the bake
                // samples y from the DEM, so one node can carry a deck end and
                // the road underneath it. Weld only the members that could meet:
                // same layer, or a gap inside the stack tolerance.
                let members = node_id_map.entry(nid.to_string()).or_default();
                for &(other_ep, other_y, other_layer) in members.iter() {
                    if other_layer == s.layer || (pt[1] - other_y).abs() <= WELD_STACK_TOL_M {
                        union(&mut parent, other_ep, ep);
                    }
                }
                members.push((ep, pt[1], s.layer));
            }
            let xz = Vec2::new(pt[0], pt[2]);
            let cx = (xz.x / 2.0).floor() as i32;
            let cz = (xz.y / 2.0).floor() as i32;
            for dz in -1..=1 {
                for dx in -1..=1 {
                    if let Some(list) = spatial_buckets.get(&(cx + dx, cz + dz)) {
                        for &(other_ep, other_xz, other_y, other_layer) in list {
                            // Proximity is a guess; a shared node is a fact. Only
                            // weld two near-coincident ends when they could
                            // physically meet: same authored layer, or a vertical
                            // gap small enough to be a ramp end rather than a deck
                            // passing over the road below it.
                            let same_layer = other_layer == s.layer;
                            if !same_layer && (pt[1] - other_y).abs() > WELD_STACK_TOL_M {
                                continue;
                            }
                            if xz.distance_squared(other_xz) <= 1.5 * 1.5 {
                                union(&mut parent, other_ep, ep);
                            }
                        }
                    }
                }
            }
            spatial_buckets
                .entry((cx, cz))
                .or_default()
                .push((ep, xz, pt[1], s.layer));
        }
    }

    for j in &document.junctions {
        let mut first_ep: Option<usize> = None;
        for app in &j.approaches {
            let Some(&si) = sec_idx_by_id.get(&app.section_id) else {
                continue;
            };
            let Some(&k) = sec_to_active.get(&si) else {
                continue;
            };
            let ep = if app.end == SectionEnd::Start {
                2 * k
            } else {
                2 * k + 1
            };
            if let Some(f) = first_ep {
                union(&mut parent, f, ep);
            } else {
                first_ep = Some(ep);
            }
        }
    }

    let mut clusters_map: HashMap<usize, Vec<(usize, bool)>> = HashMap::new();
    for ep in 0..n_ep {
        let r = find(&mut parent, ep);
        let si = active_secs[ep / 2];
        let is_start = ep % 2 == 0;
        clusters_map.entry(r).or_default().push((si, is_start));
    }
    let weld_groups: Vec<Vec<(usize, bool)>> = clusters_map
        .into_values()
        .filter(|g| g.len() >= 2)
        .collect();
    report.welded_nodes = weld_groups.len();
    report.cross_layer_welds = weld_groups
        .iter()
        .filter(|group| {
            let first = document.sections[group[0].0].layer;
            group
                .iter()
                .any(|&(si, _)| document.sections[si].layer != first)
        })
        .count();

    // Measure pre-solve max vertical step across all welded node clusters.
    for group in &weld_groups {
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
        report.max_node_step_before = report.max_node_step_before.max(max_y - min_y);
    }

    // Precompute intersection tables for every welded cluster with degree >= 3:
    // `(center_xz, table_radius)` so all arms entering an intersection meet on
    // a level horizontal table across the full cross-street width before curving
    // smoothly (C¹) into their uphill/downhill grade.
    let mut node_tables: Vec<Option<(Vec2, f32)>> = Vec::with_capacity(weld_groups.len());
    for group in &weld_groups {
        if group.len() >= 3 {
            let mut sum_xz = Vec2::ZERO;
            let mut max_w = 0.0f32;
            for &(si, is_start) in group {
                let s = &document.sections[si];
                let pt = if is_start {
                    s.xyz_m[0]
                } else {
                    *s.xyz_m.last().unwrap()
                };
                sum_xz += Vec2::new(pt[0], pt[2]);
                max_w = max_w.max(s.width_m.unwrap_or(8.0));
            }
            let center = sum_xz / group.len() as f32;
            let table_r = (max_w * 0.5 + 3.0).clamp(6.0, 18.0);
            node_tables.push(Some((center, table_r)));
        } else {
            node_tables.push(None);
        }
    }

    // 4. Coupled Gauss-Seidel relaxation (80 iterations):
    //    - Weld every node cluster (weighted 3x toward drivable arms + smooth
    //      cosine blend toward PLAZA_CORE_Y near the Monument during phases 0..56).
    //    - Flatten intersection throats (degree >= 3) into smooth horizontal tables.
    //    - Clamp longitudinal slope <= MAX_DRIVABLE_GRADE (12%).
    //    - Smooth interior points with Laplacian filter for C¹ continuity.
    for iter in 0..80 {
        let use_plaza_pull = iter < 56;
        for (gi, group) in weld_groups.iter().enumerate() {
            let mut max_plaza_w = 0.0f32;
            for &(si, is_start) in group {
                let s = &document.sections[si];
                let pt = if is_start {
                    s.xyz_m[0]
                } else {
                    *s.xyz_m.last().unwrap()
                };
                max_plaza_w = max_plaza_w.max(plaza_blend_weight(pt[0], pt[2]));
            }
            let mean_y = weld_target(&document, group);
            let target_y = if use_plaza_pull {
                mean_y * (1.0 - max_plaza_w) + PLAZA_CORE_Y * max_plaza_w
            } else {
                mean_y
            };
            let table_info = node_tables[gi];
            for &(si, is_start) in group {
                let s = &mut document.sections[si];
                // A flight keeps its authored risers: its end welds to the road
                // it meets, but the throat taper must not smooth the steps away.
                let flight = preserves_profile(s);
                if is_start {
                    s.xyz_m[0][1] = target_y;
                } else if let Some(last) = s.xyz_m.last_mut() {
                    last[1] = target_y;
                }
                // Flatten the intersection throat smoothly out to `table_r + 12 m`
                if let Some((center_xz, table_r)) = table_info {
                    if flight {
                        continue;
                    }
                    let taper_end = table_r + 12.0;
                    for pt in &mut s.xyz_m {
                        let d = Vec2::new(pt[0], pt[2]).distance(center_xz);
                        if d < taper_end {
                            let blend = if d <= table_r {
                                0.72
                            } else {
                                let t = (d - table_r) / 12.0;
                                0.72 * 0.5 * (1.0 + (t * std::f32::consts::PI).cos())
                            };
                            pt[1] = pt[1] * (1.0 - blend) + target_y * blend;
                        }
                    }
                }
            }
        }

        for &si in &active_secs {
            if preserved_secs.contains(&si) {
                continue;
            }
            let is_drive = document.sections[si].access.contains(&Access::Drive);
            let grade_cap = if is_drive { MAX_DRIVABLE_GRADE } else { 0.18 };
            let pts = &mut document.sections[si].xyz_m;
            let n = pts.len();
            if n < 2 {
                continue;
            }
            // Forward + backward pass slope clamping
            for k in 0..(n - 1) {
                let horiz =
                    Vec2::new(pts[k + 1][0] - pts[k][0], pts[k + 1][2] - pts[k][2]).length();
                if horiz < 0.2 {
                    continue;
                }
                let max_dy = horiz * grade_cap;
                let dy = pts[k + 1][1] - pts[k][1];
                if dy.abs() > max_dy {
                    let excess = dy - dy.signum() * max_dy;
                    let w0 = if use_plaza_pull {
                        plaza_blend_weight(pts[k][0], pts[k][2])
                    } else {
                        0.0
                    };
                    let w1 = if use_plaza_pull {
                        plaza_blend_weight(pts[k + 1][0], pts[k + 1][2])
                    } else {
                        0.0
                    };
                    let f0 = (1.0 - w0).max(0.08);
                    let f1 = (1.0 - w1).max(0.08);
                    let denom = f0 + f1;
                    pts[k][1] += excess * (f0 / denom);
                    pts[k + 1][1] -= excess * (f1 / denom);
                }
            }
            // Interior C¹ Laplacian smoothing + smooth plaza blend
            if n >= 3 {
                let mut next_y = vec![0.0f32; n];
                next_y[0] = pts[0][1];
                next_y[n - 1] = pts[n - 1][1];
                for k in 1..(n - 1) {
                    let lap = 0.25 * pts[k - 1][1] + 0.5 * pts[k][1] + 0.25 * pts[k + 1][1];
                    if use_plaza_pull {
                        let pw = plaza_blend_weight(pts[k][0], pts[k][2]);
                        next_y[k] = lap * (1.0 - pw) + PLAZA_CORE_Y * pw;
                    } else {
                        next_y[k] = lap;
                    }
                }
                for k in 1..(n - 1) {
                    pts[k][1] = next_y[k];
                }
            }
        }
    }

    // 5. Final exact weld pass so every shared node / junction step is strictly 0.000 m.
    for group in &weld_groups {
        let target_y = weld_target(document, group);
        for &(si, is_start) in group {
            let s = &mut document.sections[si];
            if is_start {
                s.xyz_m[0][1] = target_y;
            } else if let Some(last) = s.xyz_m.last_mut() {
                last[1] = target_y;
            }
        }
    }

    // Reseat every authored flight on the weld it just took. A flight is a
    // uniform run of risers, so moving one end by the weld has to move the whole
    // run; otherwise the first tread absorbs the shift and grade_spans reads a
    // 200 % step at the throat.
    for &si in &preserved_secs {
        let section = &mut document.sections[si];
        let last = section.xyz_m.len() - 1;
        if last < 2 {
            continue;
        }
        let y0 = section.xyz_m[0][1];
        let y1 = section.xyz_m[last][1];
        for (index, point) in section.xyz_m.iter_mut().enumerate().take(last).skip(1) {
            point[1] = y0 + (y1 - y0) * index as f32 / last as f32;
        }
    }

    // Measure post-solve metrics.
    for &si in &active_secs {
        if is_drivable_surface(&document.sections[si]) {
            report.max_grade_after = report
                .max_grade_after
                .max(section_max_grade(&document.sections[si]));
        }
    }
    for group in &weld_groups {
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
        report.max_node_step_after = report.max_node_step_after.max(max_y - min_y);
    }

    report
}

// ---------------------------------------------------------------------------
// Bold Continuous Road Markings Solver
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

/// Zero-allocation O(log N) spine sampler precomputed once per section.
struct FastSpine<'a> {
    pts: &'a [[f32; 3]],
    stations: Vec<f32>,
}

impl<'a> FastSpine<'a> {
    fn new(s: &'a Section) -> Self {
        let mut stations = Vec::with_capacity(s.xyz_m.len());
        let mut acc = s.station0_m;
        stations.push(acc);
        for w in s.xyz_m.windows(2) {
            acc += (Vec3::from(w[1]) - Vec3::from(w[0])).length();
            stations.push(acc);
        }
        Self {
            pts: &s.xyz_m,
            stations,
        }
    }

    fn length(&self) -> f32 {
        self.stations
            .last()
            .zip(self.stations.first())
            .map(|(l, f)| l - f)
            .unwrap_or(0.0)
    }

    fn sample(&self, station: f32) -> Option<(Vec3, Vec3, Vec3, Vec3)> {
        if self.pts.len() < 2 {
            return None;
        }
        let first = self.stations[0];
        let last = *self.stations.last()?;
        let st = station.clamp(first, last);
        let idx = match self
            .stations
            .binary_search_by(|v| v.partial_cmp(&st).unwrap_or(std::cmp::Ordering::Equal))
        {
            Ok(i) => i.min(self.pts.len() - 2),
            Err(i) => i.saturating_sub(1).min(self.pts.len() - 2),
        };
        let a = Vec3::from(self.pts[idx]);
        let b = Vec3::from(self.pts[idx + 1]);
        let s0 = self.stations[idx];
        let s1 = self.stations[idx + 1];
        let t = if s1 - s0 > 1e-5 {
            ((st - s0) / (s1 - s0)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let pos = a.lerp(b, t);
        let tang = (b - a).normalize_or_zero();
        let horiz = Vec3::new(tang.x, 0.0, tang.z).normalize_or_zero();
        if horiz.length_squared() < 1e-6 {
            return None;
        }
        let side = Vec3::new(-horiz.z, 0.0, horiz.x);
        let norm = side.cross(tang).normalize_or_zero();
        let norm = if norm.y < 0.0 { -norm } else { norm };
        Some((
            pos,
            tang,
            side,
            if norm.length_squared() > 0.0 {
                norm
            } else {
                Vec3::Y
            },
        ))
    }

    fn deck_point(
        &self,
        station: f32,
        lat: f32,
        half_w: f32,
        lift: f32,
    ) -> Option<(Vec3, Vec3, Vec3, Vec3)> {
        let (center, tang, side, norm) = self.sample(station)?;
        let crown = crown_offset(lat, half_w);
        let p = center + side * lat + norm * (crown + lift);
        Some((p, tang, side, norm))
    }
}

fn emit_stripe_span(
    out: &mut PaintBuilder,
    spine: &FastSpine<'_>,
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
    let steps = (((s1 - s0) / 2.2).ceil() as usize).clamp(1, 512);
    let ds = (s1 - s0) / steps as f32;
    for k in 0..steps {
        let a_st = s0 + k as f32 * ds;
        let b_st = a_st + ds;
        let Some((pa, _, sa, na)) = spine.deck_point(a_st, lat, half_w, lift) else {
            continue;
        };
        let Some((pb, _, sb, _)) = spine.deck_point(b_st, lat, half_w, lift) else {
            continue;
        };
        if dist_to_monument(pa.x, pa.z) < 27.5 && dist_to_monument(pb.x, pb.z) < 27.5 {
            continue;
        }
        if crate::subway_line1::inside_entrance_well(pa.x, pa.z, 0.5)
            || crate::subway_line1::inside_entrance_well(pb.x, pb.z, 0.5)
        {
            continue;
        }
        out.push_quad(pa - sa * hw, pa + sa * hw, pb + sb * hw, pb - sb * hw, na);
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_dashed_stripe(
    out: &mut PaintBuilder,
    spine: &FastSpine<'_>,
    station0: f32,
    start_st: f32,
    end_st: f32,
    lat: f32,
    stroke_w: f32,
    half_w: f32,
    dash_m: f32,
    gap_m: f32,
) {
    let period = (dash_m + gap_m).max(1.0);
    let mut st = start_st;
    let mut guard = 0usize;
    while st + 0.6 < end_st && guard < 4096 {
        guard += 1;
        let phase = (st - station0).rem_euclid(period);
        if phase < dash_m {
            let seg_end = (st + (dash_m - phase)).min(end_st);
            emit_stripe_span(out, spine, st, seg_end, lat, stroke_w, half_w, PAINT_LIFT_M);
            st = (seg_end + gap_m).max(st + 0.5);
        } else {
            st = (st + (period - phase)).max(st + 0.5);
        }
    }
}

fn emit_zebra_crossing(
    out: &mut PaintBuilder,
    spine: &FastSpine<'_>,
    center_st: f32,
    half_w: f32,
) -> bool {
    let bar_len = 3.2f32;
    let bar_w = 0.48f32;
    let bar_pitch = 0.94f32;
    let s0 = center_st - bar_len * 0.5;
    let s1 = center_st + bar_len * 0.5;
    let Some((mid, _, _, _)) = spine.deck_point(center_st, 0.0, half_w, ZEBRA_LIFT_M) else {
        return false;
    };
    if dist_to_monument(mid.x, mid.z) < 28.5 {
        return false;
    }
    let usable_half = (half_w - 0.50).max(1.2);
    let count = ((usable_half * 2.0) / bar_pitch).floor() as i32;
    if count < 2 {
        return false;
    }
    let total_span = (count - 1) as f32 * bar_pitch;
    let mut emitted = false;
    for i in 0..count {
        let lat = -total_span * 0.5 + i as f32 * bar_pitch;
        emit_stripe_span(out, spine, s0, s1, lat, bar_w, half_w, ZEBRA_LIFT_M);
        emitted = true;
    }
    emitted
}

fn emit_stop_bar(
    out: &mut PaintBuilder,
    spine: &FastSpine<'_>,
    station: f32,
    lat0: f32,
    lat1: f32,
    half_w: f32,
) -> bool {
    let Some((p0, tang, _, norm)) = spine.deck_point(station, lat0, half_w, ZEBRA_LIFT_M) else {
        return false;
    };
    let Some((p1, _, _, _)) = spine.deck_point(station, lat1, half_w, ZEBRA_LIFT_M) else {
        return false;
    };
    if dist_to_monument(p0.x, p0.z) < 28.5 {
        return false;
    }
    let ht = tang * 0.25;
    out.push_quad(p0 - ht, p1 - ht, p1 + ht, p0 + ht, norm);
    true
}

fn emit_lane_arrow(
    out: &mut PaintBuilder,
    spine: &FastSpine<'_>,
    station: f32,
    lat: f32,
    half_w: f32,
    dir_sign: f32,
) -> bool {
    let Some((p, tang, side, norm)) = spine.deck_point(station, lat, half_w, ZEBRA_LIFT_M) else {
        return false;
    };
    if dist_to_monument(p.x, p.z) < 29.0 {
        return false;
    }
    let fwd = tang * dir_sign;
    let sh_a = p - fwd * 1.25;
    let sh_b = p + fwd * 0.55;
    out.push_quad(
        sh_a - side * 0.14,
        sh_a + side * 0.14,
        sh_b + side * 0.14,
        sh_b - side * 0.14,
        norm,
    );
    let tip = p + fwd * 1.60;
    out.push_quad(
        sh_b - side * 0.42,
        sh_b + side * 0.42,
        tip + side * 0.01,
        tip - side * 0.01,
        norm,
    );
    true
}

/// Generates bold, continuous yellow/white lane markings, zebra crosswalks, stop
/// bars, and directional arrows for all drivable streets within [`SOLVER_RADIUS_M`].
pub fn build_road_markings(document: &StreetDocument) -> RoadMarkings {
    let mut yellow = PaintBuilder::new();
    let mut white = PaintBuilder::new();
    let mut stats = MarkingsStats::default();

    let sec_by_id: HashMap<&str, &Section> = document
        .sections
        .iter()
        .map(|s| (s.id.as_str(), s))
        .collect();
    let mut major_ends: HashMap<(&str, bool), f32> = HashMap::new();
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
            let max_cross_w = drive_apps
                .iter()
                .filter_map(|a| sec_by_id.get(a.section_id.as_str()))
                .map(|s| s.width_m.unwrap_or(8.0))
                .fold(8.0f32, f32::max);
            let throat = (max_cross_w * 0.5 + 1.5).clamp(5.5, 16.5);
            for a in drive_apps {
                major_ends
                    .entry((a.section_id.as_str(), a.end == SectionEnd::Start))
                    .and_modify(|v| *v = v.max(throat))
                    .or_insert(throat);
            }
        }
    }

    for s in &document.sections {
        if !is_drivable_surface(s) || !section_in_radius(s, SOLVER_RADIUS_M) {
            continue;
        }
        let spine = FastSpine::new(s);
        let len = spine.length();
        if len < 3.5 {
            continue;
        }
        let raw_lanes = (s.forward_lanes as usize + s.backward_lanes as usize).max(1);
        let width_m = s
            .width_m
            .unwrap_or(raw_lanes as f32 * LANE_NOMINAL_M)
            .max(4.0);
        // Derive realistic lane count from actual width when OSM under-reports
        // lanes on wide boulevards (e.g., 22–30 m avenues).
        let width_lanes = ((width_m / 3.6).round() as usize).clamp(1, 6);
        let total_lanes = raw_lanes.max(width_lanes);
        let half_w = width_m * 0.5;
        let start_throat = major_ends.get(&(s.id.as_str(), true)).copied();
        let end_throat = major_ends.get(&(s.id.as_str(), false)).copied();

        let trim_start = start_throat
            .map(|t| (t + 5.2).min(len * 0.38))
            .unwrap_or(0.0);
        let trim_end = end_throat.map(|t| (t + 5.2).min(len * 0.38)).unwrap_or(0.0);
        let s0 = s.station0_m + trim_start;
        let s1 = s.station0_m + len - trim_end;

        if s1 > s0 + 1.0 {
            stats.sections_painted += 1;
            let edge_lat = (half_w - 0.35).max(0.9);
            // Treat wide boulevards (>= 12 m) as divided two-way arterials even
            // when OSM omitted `backward_lanes`, so major avenues get bold double
            // yellow centerlines.
            let is_two_way = s.oneway == Oneway::TwoWay || width_m >= 12.0;
            let center_lane_idx = total_lanes / 2;

            // 1. Bold yellow centerline (two-way / wide arterial) or yellow left edge (narrow one-way)
            if is_two_way && total_lanes >= 2 {
                let split_lat = -half_w + (center_lane_idx as f32 / total_lanes as f32) * width_m;
                if width_m >= 6.5 {
                    // Double solid yellow centerline (`0.20 m` each, `0.20 m` gap)
                    emit_stripe_span(
                        &mut yellow,
                        &spine,
                        s0,
                        s1,
                        split_lat - 0.20,
                        0.20,
                        half_w,
                        PAINT_LIFT_M,
                    );
                    emit_stripe_span(
                        &mut yellow,
                        &spine,
                        s0,
                        s1,
                        split_lat + 0.20,
                        0.20,
                        half_w,
                        PAINT_LIFT_M,
                    );
                } else {
                    emit_dashed_stripe(
                        &mut yellow,
                        &spine,
                        s.station0_m,
                        s0,
                        s1,
                        split_lat,
                        0.20,
                        half_w,
                        4.0,
                        4.0,
                    );
                }
            } else {
                let left_lat = if s.oneway == Oneway::Backward {
                    edge_lat
                } else {
                    -edge_lat
                };
                emit_stripe_span(
                    &mut yellow,
                    &spine,
                    s0,
                    s1,
                    left_lat,
                    0.22,
                    half_w,
                    PAINT_LIFT_M,
                );
            }

            // 2. Continuous solid white curb edge lines on both sides
            emit_stripe_span(
                &mut white,
                &spine,
                s0,
                s1,
                edge_lat,
                0.20,
                half_w,
                PAINT_LIFT_M,
            );
            emit_stripe_span(
                &mut white,
                &spine,
                s0,
                s1,
                -edge_lat,
                0.20,
                half_w,
                PAINT_LIFT_M,
            );

            // 3. Bold dashed white lane dividers between same-direction lanes
            if total_lanes >= 2 {
                let lane_w = width_m / total_lanes as f32;
                for i in 1..total_lanes {
                    if is_two_way && i == center_lane_idx {
                        continue;
                    }
                    let lat = -half_w + i as f32 * lane_w;
                    emit_dashed_stripe(
                        &mut white,
                        &spine,
                        s.station0_m,
                        s0,
                        s1,
                        lat,
                        0.20,
                        half_w,
                        4.5,
                        3.5,
                    );
                }
            }
        }

        // 4. Zebra crossings, stop bars & directional arrows at 3+-way junction mouths
        if len >= 16.0 {
            if let Some(throat) = start_throat {
                let z_st = s.station0_m + (throat + 2.0).min(len * 0.30);
                if emit_zebra_crossing(&mut white, &spine, z_st, half_w) {
                    stats.zebra_crossings += 1;
                }
                if s.oneway != Oneway::Forward || width_m >= 12.0 {
                    let stop_st = z_st + 2.8;
                    let (l0, l1) = if s.oneway == Oneway::TwoWay || width_m >= 12.0 {
                        (-half_w + 0.35, -0.28)
                    } else {
                        (-half_w + 0.35, half_w - 0.35)
                    };
                    if emit_stop_bar(&mut white, &spine, stop_st, l0, l1, half_w) {
                        stats.stop_bars += 1;
                    }
                    if len >= 24.0
                        && emit_lane_arrow(
                            &mut white,
                            &spine,
                            stop_st + 4.5,
                            (l0 + l1) * 0.5,
                            half_w,
                            -1.0,
                        )
                    {
                        stats.lane_arrows += 1;
                    }
                }
            }
            if let Some(throat) = end_throat {
                let z_st = s.station0_m + len - (throat + 2.0).min(len * 0.30);
                if emit_zebra_crossing(&mut white, &spine, z_st, half_w) {
                    stats.zebra_crossings += 1;
                }
                if s.oneway != Oneway::Backward || width_m >= 12.0 {
                    let stop_st = z_st - 2.8;
                    let (l0, l1) = if s.oneway == Oneway::TwoWay || width_m >= 12.0 {
                        (0.28, half_w - 0.35)
                    } else {
                        (-half_w + 0.35, half_w - 0.35)
                    };
                    if emit_stop_bar(&mut white, &spine, stop_st, l0, l1, half_w) {
                        stats.stop_bars += 1;
                    }
                    if len >= 24.0
                        && emit_lane_arrow(
                            &mut white,
                            &spine,
                            stop_st - 4.5,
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
        (341.0, 667.0, 10.5),
        (324.5, 644.8, 22.0),
        (412.0, 688.0, 26.0),
        (368.0, 758.0, 27.0),
        (298.0, 712.0, 26.5),
        (262.0, 598.0, 32.0),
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
        let max_cross_w = drive_apps
            .iter()
            .map(|(_, s)| s.width_m.unwrap_or(8.0))
            .fold(8.0f32, f32::max);
        let throat = (max_cross_w * 0.5 + 1.5).clamp(5.5, 16.5);
        let mut placed_here = 0usize;
        for (app, s) in drive_apps {
            if placed_here >= 2 {
                break;
            }
            let spine = FastSpine::new(s);
            let len = spine.length();
            if len < 12.0 {
                continue;
            }
            let offset = (throat + 2.0).min(len * 0.32);
            let st = match app.end {
                SectionEnd::Start => s.station0_m + offset,
                SectionEnd::End => s.station0_m + len - offset,
            };
            let Some((center, _, side, _)) = spine.sample(st) else {
                continue;
            };
            let half_w = s.width_m.unwrap_or(7.0) * 0.5;
            let curb_pos = center + side * (half_w + 0.72) + Vec3::Y * CURB_RISE_M;
            let xz = Vec2::new(curb_pos.x, curb_pos.z);
            if !clear_of_hero_landmarks(xz.x, xz.y) || !sig_grid.is_clear(xz, 8.5) {
                continue;
            }
            let yaw = (-side.x).atan2(-side.z);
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
        let spine = FastSpine::new(s);
        let len = spine.length();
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
            if let Some((center, tang, side, _)) = spine.sample(st) {
                let curb_pos =
                    center + side * (side_sign * (half_w + 0.65)) + Vec3::Y * CURB_RISE_M;
                let xz = Vec2::new(curb_pos.x, curb_pos.z);
                if clear_of_hero_landmarks(xz.x, xz.y) && light_grid.is_clear(xz, 15.0) {
                    let (kind, yaw) = if wide_arterial {
                        (RoadPropKind::StreetlightDouble, tang.x.atan2(tang.z))
                    } else {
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
        assert!(smooth.active_sections >= 700);
        assert!(smooth.drivable_sections > 550);
        assert!(smooth.welded_nodes > 250);
        assert!(
            smooth.max_node_step_after < 0.005,
            "node step remained {:.4}",
            smooth.max_node_step_after
        );
        assert!(
            smooth.max_grade_after < smooth.max_grade_before * 0.5,
            "grade did not improve enough: {} -> {}",
            smooth.max_grade_before,
            smooth.max_grade_after
        );

        let markings = build_road_markings(&doc);
        println!("[road-solver test] markings={:?}", markings.stats);
        assert!(markings.stats.yellow_quads > 2000);
        assert!(markings.stats.white_quads > 5000);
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
