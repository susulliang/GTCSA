//! W1/R — surfaces the player can actually use (v0.2.12).
//!
//! Consumes the schema-v1 street document ([`super::cq_street_contract`]) and
//! emits, from **one** station grid: the asphalt deck, gutters, kerbs,
//! pavements, the junction caps, repair patches, the collision support and the
//! directed lane centres.  Mesh, support and lane readings are all taken from
//! [`Section::sample`], so a tyre, a foot and a paint stripe cannot disagree
//! about the grade.
//!
//! The four rules this module exists to enforce:
//!
//! * **Station tessellation.**  Every span is at most [`ROAD_MAX_STEP_M`] long,
//!   is tightened on bends and grade changes so the chord error stays under
//!   [`ROAD_CHORD_ERROR_M`], and starts and ends on an authored shape point.
//! * **Trimmed, not overlapped.**  Ribbons are clipped at the junction polygon;
//!   the cap fills the junction exactly once (convex hull of the footprint plus
//!   the mouth cross-sections, fan-triangulated, therefore non-self-intersecting).
//!   No second hidden slab under a road, no 10 cm floating deck.
//! * **One owner per span.**  A span never crosses a 128 m chunk seam: the exact
//!   crossing station is inserted first, so the two chunks share the vertex
//!   instead of each emitting their own copy.  Negative coordinates use
//!   `floor`, not truncation.
//! * **Legal movement only.**  Directed lane centres follow `oneway`, including
//!   `-1`, and lanes only join at a junction where an `allowed_turns` entry
//!   permits the movement.
//!
//! Asphalt is a material recipe here, not a dark polygon: metre-scaled
//! aggregate/normal UVs ([`ASPHALT`]), a geometric crown, gutters at the kerb and
//! deterministic repair patches.  No lane line is baked into the albedo; paint
//! belongs to T and follows the lane geometry.
//!
//! Registration is **not** in this commit: `mod.rs` belongs to C.  See
//! [`REGISTRATION_NOTE`] and [`build_network`] for the two-line hand-off.

#![allow(dead_code)] // owner C wires this in after the wave-1 hand-off

use std::collections::HashMap;

use engine_render::mesh::{CpuMesh, Vertex};
use glam::{Vec2, Vec3};

use super::cq_street_contract::{
    Access, ContractError, ContractErrorCode, EnvelopePurpose, GradeClass, GradeSpan, Junction,
    Oneway, STAIR_MIN_TREAD_M, STAIR_RISE_M, STATION_EPS_M, Section, SectionEnd, SectionSample,
    StreetDocument, WorldEnvelope,
};

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

/// Longest station step on a straight, level run (metres).
pub const ROAD_MAX_STEP_M: f32 = 4.0;
/// Allowed deviation between a station chord and the sampled path (metres).
pub const ROAD_CHORD_ERROR_M: f32 = 0.15;
/// Shortest useful station step; below this the plan is a stutter (metres).
pub const ROAD_MIN_STEP_M: f32 = 0.25;
/// Bounded miter: beyond this extension ratio the corner is bevelled instead.
pub const ROAD_MITER_LIMIT: f32 = 1.6;
/// Absolute miter extension cap, independent of the lateral offset (metres).
pub const ROAD_MITER_MAX_M: f32 = 2.5;
/// Chunk edge used by the ownership table (metres).
pub const CHUNK_SIZE_M: f32 = 128.0;

/// Crown rise at the centreline above the lane edge (metres).
pub const CROWN_RISE_M: f32 = 0.05;
/// Gutter channel width at each kerb (metres).
pub const GUTTER_WIDTH_M: f32 = 0.45;
/// Gutter invert depth below the lane edge (metres).
pub const GUTTER_DROP_M: f32 = 0.04;
/// Kerb stone width (metres).
pub const CURB_WIDTH_M: f32 = 0.18;
/// Kerb top above the lane edge (metres): 4 cm gutter + 10 cm face.
pub const CURB_RISE_M: f32 = 0.14;
/// Default pavement width behind the kerb (metres).
pub const WALK_WIDTH_M: f32 = 2.4;
/// Cross-fall from the kerb top to the pavement edge (metres).
pub const WALK_FALL_M: f32 = 0.02;
/// Lane width assumed when the document carries no measured width (metres).
pub const LANE_NOMINAL_M: f32 = 3.25;
/// Width of an unnamed class-default carriageway when even lanes are unknown.
pub const FALLBACK_ROAD_WIDTH_M: f32 = 6.5;
/// Vertical tolerance a simplified collision mesh may leave (metres).
pub const PHYSICS_TOLERANCE_M: f32 = 0.02;
/// Acceptance limit for a tyre/foot sitting on the support (metres).
pub const CONTACT_TOLERANCE_M: f32 = 0.05;
/// Acceptance limit for two chunks meeting at a seam (metres).
pub const SEAM_TOLERANCE_M: f32 = 0.02;
/// Repair patch lift over the deck (metres).
pub const PATCH_LIFT_M: f32 = 0.004;

/// Depth of an elevated deck's beam: deck surface down to the soffit (metres).
pub const DECK_STRUCTURE_DEPTH_M: f32 = 1.25;
/// Parapet height above the deck edge (metres).
pub const DECK_PARAPET_HEIGHT_M: f32 = 1.10;
/// Parapet thickness behind the deck edge (metres).
pub const DECK_PARAPET_THICKNESS_M: f32 = 0.25;
/// Spacing of the piers that carry an elevated deck (metres).
pub const DECK_PIER_SPACING_M: f32 = 18.0;
/// Square pier width (metres).
pub const DECK_PIER_WIDTH_M: f32 = 0.9;
/// How far a pier foot is embedded into the ground (metres).
pub const DECK_PIER_EMBED_M: f32 = 0.60;

/// Asphalt is a material, not a flat polygon.
///
/// `tile_m` is the physical repeat of the albedo/normal pack, chosen so the
/// aggregate reads at metre scale instead of stretching over a 4 m span.  The
/// record carries no lane-line layer on purpose: markings follow lane geometry
/// and belong to T.
#[derive(Clone, Copy, Debug)]
pub struct AsphaltRecipe {
    /// Material family key C registers.
    pub family: &'static str,
    /// Albedo used when the pack is absent.
    pub fallback_rgb: [f32; 3],
    /// Dry-crown roughness: the 13:30 sun keeps highlights subdued.
    pub roughness: f32,
    pub metallic: f32,
    /// Physical repeat of the albedo in metres.
    pub tile_m: f32,
    /// Coarse aggregate repeat inside one albedo tile (metres).
    pub aggregate_m: f32,
    /// Normal-map strength for the fine aggregate.
    pub normal_strength: f32,
    /// Repair patch family; patches are geometry, never painted into the deck.
    pub patch_family: &'static str,
    /// Lane lines are *not* baked into the albedo.
    pub lane_lines_in_albedo: bool,
}

/// The asphalt material recipe handed to C.
///
/// `tile_m` matches `tools/fixtures/ground_textures.json#asphalt_fine`
/// (`tile_metres = 2.4`): the UVs divide world metres by this value so one
/// texture tile covers 2.4 m of deck.
pub const ASPHALT: AsphaltRecipe = AsphaltRecipe {
    family: "cq_asphalt_worn",
    fallback_rgb: [0.145, 0.142, 0.138],
    roughness: 0.86,
    metallic: 0.0,
    tile_m: 2.4,
    aggregate_m: 0.22,
    normal_strength: 0.75,
    patch_family: "cq_asphalt_patch",
    lane_lines_in_albedo: false,
};

/// Physical UV repeat per emitted batch, metres.
///
/// Wave-0 ground sets: `granite_pavers_running_bond` 2.4 m, `curb_granite`
/// 2.0 m, `tactile_yellow` 0.6 m, `brick_herringbone` 1.6 m, `asphalt_coarse`
/// 2.4 m.  The mesh UVs divide world metres by these values.
pub const PAVEMENT_TILE_M: f32 = 2.4;
/// Kerb stone UV repeat, metres.
pub const CURB_TILE_M: f32 = 2.0;
/// Tactile paving UV repeat, metres (`tactile_yellow`).
pub const TACTILE_TILE_M: f32 = 0.6;
/// Brick edging UV repeat, metres (`brick_herringbone`).
pub const BRICK_TILE_M: f32 = 1.6;
/// Drain grate / manhole cover UV repeat, metres.
pub const DRAIN_TILE_M: f32 = 0.5;

/// Kerb chamfer width and rise on the road-side top edge (metres).
pub const KERB_BEVEL_M: f32 = 0.03;
/// Kerb stone length along the street (metres): `curb_granite` is 1.0 x 0.5 m.
pub const KERB_STONE_LENGTH_M: f32 = 1.0;
/// Width of the dark joint seam band at each kerb stone joint (metres).
pub const KERB_JOINT_WIDTH_M: f32 = 0.012;
/// Lift of the joint seam band above the kerb top (metres).
pub const KERB_JOINT_LIFT_M: f32 = 0.002;
/// Brick edging band width behind the kerb (metres).
pub const BRICK_BAND_WIDTH_M: f32 = 0.20;
/// Lift of the brick edging band above the pavement (metres).
pub const BRICK_BAND_LIFT_M: f32 = 0.003;
/// Tactile paving strip depth along the street, one 0.6 m tile (metres).
pub const TACTILE_DEPTH_M: f32 = 0.6;
/// Tactile strip inset from the kerb and pavement edges (metres).
pub const TACTILE_INSET_M: f32 = 0.08;
/// Lift of the tactile strip above the pavement (metres).
pub const TACTILE_LIFT_M: f32 = 0.004;
/// Setback of a junction tactile pad from the junction port (metres).
pub const TACTILE_PORT_SETBACK_M: f32 = 0.9;
/// Gully drain grate length along the street (metres).
pub const DRAIN_LENGTH_M: f32 = 0.45;
/// Gully drain grate width across the gutter (metres).
pub const DRAIN_WIDTH_M: f32 = 0.30;
/// Nominal spacing of gully drains along a kerb (metres).
pub const DRAIN_SPACING_M: f32 = 24.0;
/// Manhole cover diameter (metres).
pub const MANHOLE_DIAMETER_M: f32 = 0.65;
/// Nominal spacing of manhole covers along a carriageway (metres).
pub const MANHOLE_SPACING_M: f32 = 34.0;
/// Lift of a drain grate / manhole cover above its deck (metres).
pub const COVER_LIFT_M: f32 = 0.004;

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

fn road_error(
    code: ContractErrorCode,
    path: impl Into<String>,
    detail: impl Into<String>,
) -> ContractError {
    ContractError::new(code, path, detail)
}

/// Stable content hash for deterministic, seed-free variation.
fn stable_hash(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

// ---------------------------------------------------------------------------
// Tuning
// ---------------------------------------------------------------------------

/// Road builder knobs.  Defaults are the roadmap's starting values.
#[derive(Clone, Copy, Debug)]
pub struct RoadTuning {
    pub max_step_m: f32,
    pub min_step_m: f32,
    pub chord_error_m: f32,
    pub miter_limit: f32,
    pub walk_width_m: f32,
    /// Support spans may be this many render steps long before verification.
    pub support_step_factor: f32,
    pub emit_patches: bool,
    /// Maximum stations one section may produce (guards pathological input).
    pub max_stations: usize,
    /// Support only: drop a station when the chord stays within this error (m).
    /// `0.0` keeps the exact render grid.
    pub decimate_chord_m: f32,
}

impl Default for RoadTuning {
    fn default() -> Self {
        Self {
            max_step_m: ROAD_MAX_STEP_M,
            min_step_m: ROAD_MIN_STEP_M,
            chord_error_m: ROAD_CHORD_ERROR_M,
            miter_limit: ROAD_MITER_LIMIT,
            walk_width_m: WALK_WIDTH_M,
            support_step_factor: 2.0,
            emit_patches: true,
            max_stations: 2048,
            decimate_chord_m: 0.0,
        }
    }
}

// ---------------------------------------------------------------------------
// Station planning
// ---------------------------------------------------------------------------

/// The station grid of one section.
///
/// `span_segment[k]` is the authored segment that span `k` (stations `k` and
/// `k+1`) lies inside, so the offset frame never mixes two segments.
#[derive(Clone, Debug)]
pub struct StationPlan {
    pub stations: Vec<f32>,
    pub span_segment: Vec<usize>,
    /// Largest step actually used (metres).
    pub max_step_m: f32,
}

impl StationPlan {
    pub fn len(&self) -> usize {
        self.stations.len()
    }

    pub fn is_empty(&self) -> bool {
        self.stations.len() < 2
    }

    /// Station of the crossing of the segment `[a, b]` with the vertical plane
    /// `axis == value`, if it crosses.
    fn crossing(a: Vec3, b: Vec3, axis: usize, value: f32) -> Option<f32> {
        let (av, bv) = (a[axis], b[axis]);
        if (bv - av).abs() < 1e-6 {
            return None;
        }
        let t = (value - av) / (bv - av);
        (t > 1e-4 && t < 1.0 - 1e-4).then_some(t)
    }
}

/// Plan the station grid of a section: authored shape points first, then a
/// uniform split that respects the 4 m step, then extra stations around bends
/// and grade changes.
pub fn plan_stations(section: &Section, tuning: &RoadTuning) -> Result<StationPlan, ContractError> {
    let vertices = section.stations();
    if vertices.len() < 2 || section.xyz_m.len() < 2 {
        return Err(road_error(
            ContractErrorCode::EmptyGeometry,
            format!("sections[{}]", section.id),
            "a road section needs two centreline points",
        ));
    }
    let mut stations: Vec<f32> = Vec::new();
    let mut span_segment: Vec<usize> = Vec::new();
    let mut widest = 0.0f32;
    for index in 0..vertices.len() - 1 {
        let seg_len = vertices[index + 1] - vertices[index];
        if !seg_len.is_finite() || seg_len <= 0.0 {
            return Err(road_error(
                ContractErrorCode::ZeroLengthSegment,
                format!("sections[{}]", section.id),
                format!("authored segment {index} has no length"),
            ));
        }
        let step = target_step(section, &vertices, index, tuning);
        let count = (seg_len / step).ceil().max(1.0);
        let steps = if count > tuning.max_stations as f32 {
            tuning.max_stations as f32
        } else {
            count
        } as usize;
        for k in 0..steps {
            stations.push(vertices[index] + seg_len * (k as f32 / steps as f32));
            span_segment.push(index);
            if k > 0 {
                widest = widest.max(seg_len / steps as f32);
            }
        }
    }
    stations.push(*vertices.last().expect("checked above"));
    // Keep the array strictly increasing after the float round trip.
    let mut deduped: Vec<f32> = Vec::with_capacity(stations.len());
    let mut deduped_spans: Vec<usize> = Vec::with_capacity(span_segment.len());
    for (index, station) in stations.iter().enumerate() {
        if deduped.last().is_none_or(|last| *station - *last > 1e-4) {
            deduped.push(*station);
            if index < span_segment.len() {
                deduped_spans.push(span_segment[index]);
            }
        }
    }
    deduped_spans.truncate(deduped.len().saturating_sub(1));
    if deduped.len() < 2 {
        return Err(road_error(
            ContractErrorCode::EmptyGeometry,
            format!("sections[{}]", section.id),
            "the station grid collapsed",
        ));
    }
    Ok(StationPlan {
        stations: deduped,
        span_segment: deduped_spans,
        max_step_m: widest,
    })
}

/// Step allowed inside one authored segment.
fn target_step(section: &Section, vertices: &[f32], index: usize, tuning: &RoadTuning) -> f32 {
    let mut step = tuning.max_step_m;
    for vertex in [index, index + 1] {
        if vertex == 0 || vertex + 1 >= vertices.len() {
            continue;
        }
        let (turn_rad, grade_delta) = deflection(section, vertex);
        let min_arm = (vertices[vertex] - vertices[vertex - 1])
            .min(vertices[vertex + 1] - vertices[vertex])
            .max(0.05);
        // Chord error of a circular arc: e = L^2 / 8R  =>  L = sqrt(8 R e).
        if turn_rad > 1e-4 {
            let radius = min_arm / turn_rad;
            step = step.min((8.0 * radius * tuning.chord_error_m).sqrt());
        }
        // Vertical curvature: a grade change is a bend seen from the side.
        if grade_delta > 1e-4 {
            let radius = min_arm / grade_delta;
            step = step.min((8.0 * radius * tuning.chord_error_m).sqrt());
        }
        // A real bend is sampled tighter than the chord bound needs, because the
        // *offset* curves at the kerb are the ones that visibly crack.
        if turn_rad >= 6f32.to_radians() || grade_delta >= 0.04 {
            step = step.min(1.5);
        } else if turn_rad >= 2f32.to_radians() || grade_delta >= 0.015 {
            step = step.min(2.25);
        }
    }
    step.clamp(tuning.min_step_m, tuning.max_step_m)
}

/// Horizontal turn angle (radians) and grade change at an interior vertex.
fn deflection(section: &Section, vertex: usize) -> (f32, f32) {
    let a = section.xyz_m[vertex - 1];
    let b = section.xyz_m[vertex];
    let c = section.xyz_m[vertex + 1];
    let d0 = Vec2::new(b[0] - a[0], b[2] - a[2]);
    let d1 = Vec2::new(c[0] - b[0], c[2] - b[2]);
    let turn = if d0.length_squared() <= 1e-9 || d1.length_squared() <= 1e-9 {
        0.0
    } else {
        let cos = (d0.normalize().dot(d1.normalize())).clamp(-1.0, 1.0);
        cos.acos()
    };
    let grade0 = (b[1] - a[1]) / d0.length().max(1e-4);
    let grade1 = (c[1] - b[1]) / d1.length().max(1e-4);
    (turn, (grade1 - grade0).abs())
}

/// Insert the exact station of every 128 m chunk seam a section crosses.
pub fn insert_chunk_crossings(section: &Section, plan: &mut StationPlan) {
    let mut extra: Vec<(f32, usize)> = Vec::new();
    for (index, pair) in plan.stations.windows(2).enumerate() {
        let a = section.sample(pair[0]).map(|s| Vec3::from_array(s.xyz));
        let b = section.sample(pair[1]).map(|s| Vec3::from_array(s.xyz));
        let (Ok(a), Ok(b)) = (a, b) else { continue };
        for axis in [0usize, 2usize] {
            let low = a[axis].min(b[axis]);
            let high = a[axis].max(b[axis]);
            let mut grid = (low / CHUNK_SIZE_M).floor() as i32;
            while (grid as f32) * CHUNK_SIZE_M <= high {
                let value = grid as f32 * CHUNK_SIZE_M;
                if value > low && value < high {
                    if let Some(t) = StationPlan::crossing(a, b, axis, value) {
                        extra.push((
                            pair[0] + (pair[1] - pair[0]) * t,
                            *plan.span_segment.get(index).unwrap_or(&0),
                        ));
                    }
                }
                grid += 1;
            }
        }
    }
    if extra.is_empty() {
        return;
    }
    merge_plan_stations(plan, extra);
}

/// Merge extra `(station, authored segment)` pairs into a plan, keeping the
/// station array strictly increasing and every span tied to its own segment.
fn merge_plan_stations(plan: &mut StationPlan, extra: Vec<(f32, usize)>) {
    if extra.is_empty() {
        return;
    }
    let mut merged: Vec<(f32, usize)> = plan
        .stations
        .iter()
        .copied()
        .zip(plan.span_segment.iter().copied())
        .collect();
    merged.extend(extra);
    merged.push((*plan.stations.last().expect("non-empty plan"), usize::MAX));
    merged.sort_by(|a, b| a.0.total_cmp(&b.0));
    merged.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-4);
    let mut stations = Vec::with_capacity(merged.len());
    let mut spans = Vec::with_capacity(merged.len());
    for (index, (station, segment)) in merged.iter().enumerate() {
        stations.push(*station);
        if index + 1 < merged.len() {
            spans.push(if *segment == usize::MAX {
                // The final station repeats the previous span's segment.
                spans.last().copied().unwrap_or(0)
            } else {
                *segment
            });
        }
    }
    plan.stations = stations;
    plan.span_segment = spans;
}
// ---------------------------------------------------------------------------
// Segment frames and offset rows
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct SegmentFrame {
    dir: Vec3,
    side: Vec3,
    normal: Vec3,
}

fn segment_frames(section: &Section) -> Vec<SegmentFrame> {
    let mut frames = Vec::with_capacity(section.xyz_m.len().saturating_sub(1));
    for pair in section.xyz_m.windows(2) {
        let a = Vec3::from_array(pair[0]);
        let b = Vec3::from_array(pair[1]);
        let dir = Vec3::new(b.x - a.x, 0.0, b.z - a.z).normalize_or_zero();
        let side = Vec3::Y.cross(dir).normalize_or_zero();
        let normal = dir.cross(side).normalize_or_zero();
        frames.push(SegmentFrame { dir, side, normal });
    }
    frames
}

/// One mesh vertex of a road surface.
#[derive(Clone, Copy, Debug)]
pub struct SurfaceVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

impl SurfaceVertex {
    fn new(pos: Vec3, normal: Vec3, uv: Vec2) -> Self {
        Self {
            pos: pos.to_array(),
            normal: normal.to_array(),
            uv: uv.to_array(),
        }
    }

    fn position(&self) -> Vec3 {
        Vec3::from_array(self.pos)
    }

    fn lerp(&self, other: &Self, t: f32) -> Self {
        let a = Vec3::from_array(self.pos);
        let b = Vec3::from_array(other.pos);
        let na = Vec3::from_array(self.normal);
        let nb = Vec3::from_array(other.normal);
        let ua = Vec2::from_array(self.uv);
        let ub = Vec2::from_array(other.uv);
        Self::new(
            a.lerp(b, t),
            na.lerp(nb, t).normalize_or_zero(),
            ua.lerp(ub, t),
        )
    }
}

/// The two offset positions a station contributes to one edge line.
///
/// `a` is used by the incoming span, `b` by the outgoing one.  A bounded miter
/// makes them equal; a bevel leaves them apart, and [`RoadGeometry`] closes the
/// wedge with one extra quad.
#[derive(Clone, Copy, Debug)]
struct OffsetRow {
    a: SurfaceVertex,
    b: SurfaceVertex,
    bevel: bool,
}

fn offset_rows(
    section: &Section,
    plan: &StationPlan,
    frames: &[SegmentFrame],
    lateral: f32,
    rise: f32,
    tex_u: f32,
    tile_m: f32,
    tuning: &RoadTuning,
) -> Vec<OffsetRow> {
    let count = plan.stations.len();
    let mut rows = Vec::with_capacity(count);
    for index in 0..count {
        let station = plan.stations[index];
        let Ok(sample) = section.sample(station) else {
            rows.push(OffsetRow {
                a: SurfaceVertex::new(Vec3::ZERO, Vec3::Y, Vec2::ZERO),
                b: SurfaceVertex::new(Vec3::ZERO, Vec3::Y, Vec2::ZERO),
                bevel: false,
            });
            continue;
        };
        let base = Vec3::from_array(sample.xyz);
        let incoming = plan
            .span_segment
            .get(index.saturating_sub(1))
            .copied()
            .unwrap_or(0)
            .min(frames.len().saturating_sub(1));
        let outgoing = plan
            .span_segment
            .get(index)
            .copied()
            .unwrap_or(incoming)
            .min(frames.len().saturating_sub(1));
        let f_in = frames[incoming];
        let f_out = frames[outgoing];
        let p_in = base + f_in.side * lateral + f_in.normal * rise;
        let p_out = base + f_out.side * lateral + f_out.normal * rise;
        let n_in = f_in.normal;
        let n_out = f_out.normal;
        let uv = |z: f32| Vec2::new(tex_u, z / tile_m);
        if index == 0 {
            let v = SurfaceVertex::new(p_out, n_out, uv(station));
            rows.push(OffsetRow {
                a: v,
                b: v,
                bevel: false,
            });
            continue;
        }
        if index + 1 == count {
            let v = SurfaceVertex::new(p_in, n_in, uv(station));
            rows.push(OffsetRow {
                a: v,
                b: v,
                bevel: false,
            });
            continue;
        }
        let mut bevel = false;
        let mut joint = match miter_point(p_in, f_in.dir, p_out, f_out.dir) {
            Some(point) => {
                let reference = (p_in + p_out) * 0.5;
                let extension = Vec2::new(point.x - reference.x, point.z - reference.z).length();
                let allowed =
                    (lateral.abs() * (tuning.miter_limit - 1.0)).clamp(0.02, ROAD_MITER_MAX_M);
                if extension <= allowed {
                    point
                } else {
                    bevel = true;
                    reference
                }
            }
            None => (p_in + p_out) * 0.5,
        };
        if bevel {
            rows.push(OffsetRow {
                a: SurfaceVertex::new(p_in, n_in, uv(station)),
                b: SurfaceVertex::new(p_out, n_out, uv(station)),
                bevel: true,
            });
            continue;
        }
        joint.y = (p_in.y + p_out.y) * 0.5;
        let normal = (n_in + n_out).normalize_or_zero();
        let v = SurfaceVertex::new(joint, normal, uv(station));
        rows.push(OffsetRow {
            a: v,
            b: v,
            bevel: false,
        });
    }
    rows
}

/// Intersection of two offset lines in plan; `None` for near-parallel lines.
fn miter_point(a: Vec3, da: Vec3, b: Vec3, db: Vec3) -> Option<Vec3> {
    let a2 = Vec2::new(a.x, a.z);
    let b2 = Vec2::new(b.x, b.z);
    let da2 = Vec2::new(da.x, da.z);
    let db2 = Vec2::new(db.x, db.z);
    let denom = da2.x * db2.y - da2.y * db2.x;
    if denom.abs() < 1e-5 {
        return None;
    }
    let t = ((b2.x - a2.x) * db2.y - (b2.y - a2.y) * db2.x) / denom;
    let point = a2 + da2 * t;
    Some(Vec3::new(point.x, a.y, point.y))
}

// ---------------------------------------------------------------------------
// Cross-section layout
// ---------------------------------------------------------------------------

/// Which mesh bucket a surface piece belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceClass {
    Asphalt,
    Gutter,
    Pavement,
    Curb,
    Patch,
    JunctionCap,
    /// Fascia, soffit, parapet and pier faces of an elevated deck.
    Structure,
}

impl SurfaceClass {
    fn tile_m(self) -> f32 {
        match self {
            SurfaceClass::Asphalt | SurfaceClass::Gutter | SurfaceClass::Patch => ASPHALT.tile_m,
            SurfaceClass::Pavement | SurfaceClass::JunctionCap => PAVEMENT_TILE_M,
            SurfaceClass::Curb | SurfaceClass::Structure => CURB_TILE_M,
        }
    }
}

/// One profile line: a constant lateral offset and rise.
#[derive(Clone, Copy, Debug)]
struct ProfileLine {
    lateral_m: f32,
    rise_m: f32,
    tex_u: f32,
    tile_m: f32,
}

#[derive(Clone, Copy, Debug)]
struct ProfileBand {
    left: usize,
    right: usize,
    class: SurfaceClass,
    /// `Some(sign)` = a vertical face at `sign * |lateral|`, facing the centre.
    face_sign: Option<f32>,
}

#[derive(Clone, Debug)]
struct ProfileLayout {
    width_m: f32,
    walk_only: bool,
    lines: Vec<ProfileLine>,
    bands: Vec<ProfileBand>,
}

/// Carriageway width: the tagged value, else the lane count, never zero.
pub fn carriageway_width(section: &Section) -> f32 {
    match section.width_m {
        Some(width) if width.is_finite() && width > 0.0 => width,
        _ => {
            let lanes = u16::from(section.forward_lanes) + u16::from(section.backward_lanes);
            if lanes == 0 {
                FALLBACK_ROAD_WIDTH_M
            } else {
                (f32::from(lanes) * LANE_NOMINAL_M).clamp(3.5, 30.0)
            }
        }
    }
}

/// Lateral half-width of the built corridor: the pavement outer edge.
///
/// This is the line the ground must meet, the line the deck fascia hangs from
/// and the line a pedestrian steps off; one function keeps all three equal.
pub fn corridor_half_m(section: &Section, tuning: &RoadTuning) -> f32 {
    let width = carriageway_width(section);
    if !section.access.contains(&Access::Drive) {
        return (width * 0.5).max(0.6);
    }
    width * 0.5 + CURB_WIDTH_M + tuning.walk_width_m.max(0.6)
}

/// Height of the pavement outer edge above the section's centreline `y`.
pub fn pavement_edge_rise_m(section: &Section) -> f32 {
    if section.access.contains(&Access::Drive) {
        -GUTTER_DROP_M + CURB_RISE_M - WALK_FALL_M
    } else {
        0.0
    }
}

fn profile_layout(section: &Section, tuning: &RoadTuning) -> ProfileLayout {
    let width = carriageway_width(section);
    if !section.access.contains(&Access::Drive) {
        let half = (width * 0.5).max(0.6);
        return ProfileLayout {
            width_m: width,
            walk_only: true,
            lines: vec![
                ProfileLine {
                    lateral_m: -half,
                    rise_m: 0.0,
                    tex_u: -half / PAVEMENT_TILE_M,
                    tile_m: PAVEMENT_TILE_M,
                },
                ProfileLine {
                    lateral_m: half,
                    rise_m: 0.0,
                    tex_u: half / PAVEMENT_TILE_M,
                    tile_m: PAVEMENT_TILE_M,
                },
            ],
            bands: vec![ProfileBand {
                left: 0,
                right: 1,
                class: SurfaceClass::Pavement,
                face_sign: None,
            }],
        };
    }
    let half = width * 0.5;
    let gutter = GUTTER_WIDTH_M.min((half * 0.35).max(0.1));
    let lane_edge = (half - gutter).max(0.1);
    let walk = tuning.walk_width_m.max(0.6);
    let kerb_top = -GUTTER_DROP_M + CURB_RISE_M;
    let walk_outer = kerb_top - WALK_FALL_M;
    let crown = CROWN_RISE_M;
    let crown_mid = crown * 0.75;
    let curb_outer = half + CURB_WIDTH_M;
    let walk_edge = curb_outer + walk;
    // Road-side top corner of each kerb is a real 45-degree chamfer: the flat
    // kerb top stops `bevel` short of the carriageway edge and the face starts
    // `bevel` below the top, so grazing light catches the edge instead of a
    // razor-thin 90-degree arris.
    let bevel = KERB_BEVEL_M.min(CURB_WIDTH_M * 0.4);
    let line = |lateral_m: f32, rise_m: f32, tile_m: f32| ProfileLine {
        lateral_m,
        rise_m,
        tex_u: lateral_m / tile_m,
        tile_m,
    };
    let asphalt_tile = ASPHALT.tile_m;
    let lines = vec![
        // 0 pavement outer (left)
        line(-walk_edge, walk_outer, PAVEMENT_TILE_M),
        // 1 kerb outer edge (left)
        line(-curb_outer, kerb_top, CURB_TILE_M),
        // 2 kerb top, road-side chamfer start (left)
        line(-half + bevel, kerb_top, CURB_TILE_M),
        // 3 kerb face top, chamfer end (left)
        line(-half, kerb_top - bevel, CURB_TILE_M),
        // 4 gutter invert (left)
        line(-half, -GUTTER_DROP_M, asphalt_tile),
        // 5 lane edge (left)
        line(-lane_edge, 0.0, asphalt_tile),
        // 6 crown quarter (left)
        line(-lane_edge * 0.5, crown_mid, asphalt_tile),
        // 7 crown
        line(0.0, crown, asphalt_tile),
        // 8 crown quarter (right)
        line(lane_edge * 0.5, crown_mid, asphalt_tile),
        // 9 lane edge (right)
        line(lane_edge, 0.0, asphalt_tile),
        // 10 gutter invert (right)
        line(half, -GUTTER_DROP_M, asphalt_tile),
        // 11 kerb face top, chamfer start (right)
        line(half, kerb_top - bevel, CURB_TILE_M),
        // 12 kerb top, road-side chamfer end (right)
        line(half - bevel, kerb_top, CURB_TILE_M),
        // 13 kerb outer edge (right)
        line(curb_outer, kerb_top, CURB_TILE_M),
        // 14 pavement outer (right)
        line(walk_edge, walk_outer, PAVEMENT_TILE_M),
    ];
    let band =
        |left: usize, right: usize, class: SurfaceClass, face_sign: Option<f32>| ProfileBand {
            left,
            right,
            class,
            face_sign,
        };
    let bands = vec![
        band(0, 1, SurfaceClass::Pavement, None),
        band(1, 2, SurfaceClass::Curb, None),
        // 45-degree kerb chamfer on the carriageway side.
        band(2, 3, SurfaceClass::Curb, None),
        band(3, 4, SurfaceClass::Curb, Some(-1.0)),
        band(4, 5, SurfaceClass::Gutter, None),
        band(5, 6, SurfaceClass::Asphalt, None),
        band(6, 7, SurfaceClass::Asphalt, None),
        band(7, 8, SurfaceClass::Asphalt, None),
        band(8, 9, SurfaceClass::Asphalt, None),
        band(9, 10, SurfaceClass::Gutter, None),
        band(10, 11, SurfaceClass::Curb, Some(1.0)),
        // 45-degree kerb chamfer on the carriageway side.
        band(11, 12, SurfaceClass::Curb, None),
        band(12, 13, SurfaceClass::Curb, None),
        band(13, 14, SurfaceClass::Pavement, None),
    ];
    ProfileLayout {
        width_m: width,
        walk_only: false,
        lines,
        bands,
    }
}
// ---------------------------------------------------------------------------
// Mesh accumulation
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct MeshBuilder {
    mesh: CpuMesh,
}

impl MeshBuilder {
    fn new() -> Self {
        Self {
            mesh: CpuMesh {
                verts: Vec::new(),
                indices: Vec::new(),
            },
        }
    }

    /// Append a convex polygon, oriented towards `hint` when given and upwards
    /// otherwise.  Consecutive duplicate points are dropped first, so a bevelled
    /// joint that degenerates to a triangle stays a triangle.
    fn push(&mut self, polygon: &[SurfaceVertex], hint: Option<Vec3>) {
        let mut points: Vec<SurfaceVertex> = Vec::with_capacity(polygon.len());
        for vertex in polygon {
            if points.last().is_none_or(|last: &SurfaceVertex| {
                last.position().distance(vertex.position()) > 1e-5
            }) {
                points.push(*vertex);
            }
        }
        if points.len() > 2 {
            let first = points[0].position();
            let last = points[points.len() - 1].position();
            if first.distance(last) <= 1e-5 {
                points.pop();
            }
        }
        if points.len() < 3 {
            return;
        }
        let mut facing = Vec3::ZERO;
        for index in 1..points.len() - 1 {
            let a = points[index].position() - points[0].position();
            let b = points[index + 1].position() - points[0].position();
            facing += a.cross(b);
        }
        let reference = hint.unwrap_or(Vec3::Y);
        let flip = facing.dot(reference) < 0.0;
        let base = self.mesh.verts.len() as u32;
        // Compute street-aligned tangent from UV edge so POM and normal maps
        // follow the road direction instead of world +X.
        let mut tangent_dir = Vec3::X;
        let dp1 = points[1].position() - points[0].position();
        let du1 = points[1].uv[0] - points[0].uv[0];
        let dv1 = points[1].uv[1] - points[0].uv[1];
        if points.len() >= 3 {
            let dp2 = points[2].position() - points[0].position();
            let du2 = points[2].uv[0] - points[0].uv[0];
            let dv2 = points[2].uv[1] - points[0].uv[1];
            let det = du1 * dv2 - du2 * dv1;
            if det.abs() > 1e-6 {
                let t = (dp1 * dv2 - dp2 * dv1) / det;
                if t.length_squared() > 1e-6 {
                    tangent_dir = t.normalize();
                }
            } else if dp1.length_squared() > 1e-6 {
                tangent_dir = dp1.normalize();
            }
        }
        let tangent = [tangent_dir.x, tangent_dir.y, tangent_dir.z, 1.0];
        for vertex in &points {
            self.mesh.verts.push(Vertex {
                pos: vertex.pos,
                normal: vertex.normal,
                uv: vertex.uv,
                tangent,
            });
        }
        for index in 1..points.len() - 1 {
            let (a, b, c) = (0u32, index as u32, index as u32 + 1);
            if flip {
                self.mesh
                    .indices
                    .extend_from_slice(&[base + a, base + c, base + b]);
            } else {
                self.mesh
                    .indices
                    .extend_from_slice(&[base + a, base + b, base + c]);
            }
        }
    }

    fn triangles(&self) -> usize {
        self.mesh.indices.len() / 3
    }
}

/// One convex surface polygon emitted before trimming.
#[derive(Clone, Debug)]
struct SurfacePiece {
    verts: Vec<SurfaceVertex>,
    class: SurfaceClass,
    span: usize,
    /// Expected facing for a vertical face (the kerb); `None` means "up".
    hint: Option<Vec3>,
}

impl SurfacePiece {
    fn centroid(&self) -> Vec3 {
        let mut sum = Vec3::ZERO;
        for vertex in &self.verts {
            sum += vertex.position();
        }
        sum / self.verts.len().max(1) as f32
    }
}

// ---------------------------------------------------------------------------
// Section surfaces
// ---------------------------------------------------------------------------

/// One section's tessellated, untrimmed surfaces plus its span table.
#[derive(Clone, Debug)]
pub struct SectionSurfaces {
    pub id: String,
    pub parent: String,
    pub layer: i32,
    pub surface_id: String,
    pub width_m: f32,
    pub walk_only: bool,
    pub plan: StationPlan,
    /// Chunk owner of each span, computed from the span midpoint.
    pub span_chunks: Vec<(i32, i32)>,
    /// Grade class of each span, one per station pair.
    pub span_classes: Vec<GradeClass>,
    /// Corners resolved as a bevel instead of a miter.
    pub bevels: usize,
    /// Treads emitted instead of a flat band: non-zero only where the way is
    /// rebuilt as a flight.
    pub stairs: usize,
    /// Spans built as smooth foot pavement with no vehicle access.
    pub foot_spans: usize,
    /// Spans rebuilt as tread-and-riser steps.
    pub stair_spans: usize,
    /// Shallowest tread emitted on this section (metres), `INFINITY` when there
    /// is no flight.
    pub thinnest_tread_m: f32,
    pieces: Vec<SurfacePiece>,
}

pub(crate) fn build_section(
    section: &Section,
    tuning: &RoadTuning,
) -> Result<SectionSurfaces, ContractError> {
    let mut plan = plan_stations(section, tuning)?;
    insert_chunk_crossings(section, &mut plan);
    if tuning.decimate_chord_m > 0.0 {
        decimate_plan(section, &mut plan, tuning.decimate_chord_m);
    }
    // The grade class is decided per span, so the class boundaries have to be
    // stations of the grid: a span that straddled one would be built as the
    // wrong thing for part of its length.
    let grade_spans = section.grade_spans();
    insert_grade_boundaries(&mut plan, &grade_spans);
    let layout = profile_layout(section, tuning);
    let frames = segment_frames(section);
    if frames.is_empty() {
        return Err(road_error(
            ContractErrorCode::EmptyGeometry,
            format!("sections[{}]", section.id),
            "no authored segment",
        ));
    }
    let span_classes: Vec<GradeClass> = (0..plan.stations.len().saturating_sub(1))
        .map(|span| {
            let mid = (plan.stations[span] + plan.stations[span + 1]) * 0.5;
            class_at(&grade_spans, mid)
        })
        .collect();
    let mut rows: Vec<Vec<OffsetRow>> = Vec::with_capacity(layout.lines.len());
    for line in &layout.lines {
        rows.push(offset_rows(
            section,
            &plan,
            &frames,
            line.lateral_m,
            line.rise_m,
            line.tex_u,
            line.tile_m,
            tuning,
        ));
    }
    let mut pieces: Vec<SurfacePiece> = Vec::new();
    let mut bevels = 0usize;
    for band in &layout.bands {
        let left = &rows[band.left];
        let right = &rows[band.right];
        for span in 0..plan.stations.len().saturating_sub(1) {
            // A flight owns its spans alone: treads and risers replace every
            // band there, or the kerb would run through the steps.
            if span_classes[span] == GradeClass::Stairs {
                continue;
            }
            let polygon = vec![
                left[span].b,
                left[span + 1].a,
                right[span + 1].a,
                right[span].b,
            ];
            let segment = plan
                .span_segment
                .get(span)
                .copied()
                .unwrap_or(0)
                .min(frames.len() - 1);
            let hint = band.face_sign.map(|sign| frames[segment].side * -sign);
            pieces.push(SurfacePiece {
                verts: polygon,
                class: band.class,
                span,
                hint,
            });
        }
        for station in 1..plan.stations.len().saturating_sub(1) {
            let span = station.saturating_sub(1);
            if span_classes.get(span) == Some(&GradeClass::Stairs) {
                continue;
            }
            if left[station].bevel || right[station].bevel {
                bevels += 1;
                let segment = plan
                    .span_segment
                    .get(station.saturating_sub(1))
                    .copied()
                    .unwrap_or(0)
                    .min(frames.len() - 1);
                let hint = band.face_sign.map(|sign| frames[segment].side * -sign);
                pieces.push(SurfacePiece {
                    verts: vec![
                        left[station].a,
                        left[station].b,
                        right[station].b,
                        right[station].a,
                    ],
                    class: band.class,
                    span: station.min(plan.stations.len().saturating_sub(2)),
                    hint,
                });
            }
        }
    }
    // A flight is steps, never a ribbon laid on the grade.  It is built over the
    // whole grade span, not over the plan spans inside it: OSM maps a flight
    // with nodes a metre apart, and a 1 m slice of a 90 % climb is a 40 cm rise,
    // not a stair.  The span is where the climb is, so the span is the flight.
    let mut stairs = 0usize;
    let mut thinnest_tread_m = f32::INFINITY;
    for grade_span in grade_spans
        .iter()
        .filter(|span| span.class == GradeClass::Stairs)
    {
        stairs += emit_flight(
            section,
            &plan,
            grade_span.start_m,
            grade_span.end_m,
            stair_half_m(&layout),
            &mut pieces,
            &mut thinnest_tread_m,
        );
    }
    // Repair patches ride on the carriageway, never on a flight or a foot ramp.
    if tuning.emit_patches && !layout.walk_only {
        emit_patches(
            section,
            &plan,
            &frames,
            layout.width_m,
            &span_classes,
            &mut pieces,
        );
    }
    let span_chunks = (0..plan.stations.len().saturating_sub(1))
        .map(|span| {
            let mid = (plan.stations[span] + plan.stations[span + 1]) * 0.5;
            match section.sample(mid) {
                Ok(sample) => chunk_of(sample.xyz[0], sample.xyz[2]),
                Err(_) => chunk_of(0.0, 0.0),
            }
        })
        .collect();
    let foot_spans = span_classes
        .iter()
        .filter(|class| **class == GradeClass::Foot)
        .count();
    let stair_spans = span_classes
        .iter()
        .filter(|class| **class == GradeClass::Stairs)
        .count();
    Ok(SectionSurfaces {
        id: section.id.clone(),
        parent: section.parent.clone(),
        layer: section.layer,
        surface_id: section.surface_id.clone(),
        width_m: layout.width_m,
        walk_only: layout.walk_only,
        plan,
        span_chunks,
        span_classes,
        bevels,
        stairs,
        foot_spans,
        stair_spans,
        thinnest_tread_m,
        pieces,
    })
}

/// Class of the grade span that contains `station`.
fn class_at(spans: &[GradeSpan], station: f32) -> GradeClass {
    spans
        .iter()
        .find(|span| station >= span.start_m && station < span.end_m)
        .or_else(|| {
            spans
                .iter()
                .rev()
                .find(|span| (station - span.end_m).abs() <= STATION_EPS_M)
        })
        .map(|span| span.class)
        .unwrap_or(GradeClass::Drive)
}

/// Lateral half-width a flight is built at.
///
/// A flight is a full-width stair street: on a foot way it spans the authored
/// width, and on a drive way it spans the built corridor, so the treads meet the
/// kerb line of the carriageway they interrupt instead of leaving a slot.
fn stair_half_m(layout: &ProfileLayout) -> f32 {
    if layout.walk_only {
        return (layout.width_m * 0.5).max(0.6);
    }
    layout
        .lines
        .last()
        .map(|line| line.lateral_m.abs())
        .unwrap_or(layout.width_m * 0.5)
}

/// Insert the exact stations where the grade class changes.
fn insert_grade_boundaries(plan: &mut StationPlan, spans: &[GradeSpan]) {
    let (Some(first), Some(last)) = (
        plan.stations.first().copied(),
        plan.stations.last().copied(),
    ) else {
        return;
    };
    let mut extra: Vec<(f32, usize)> = Vec::new();
    for span in spans {
        for station in [span.start_m, span.end_m] {
            if station <= first + 1e-3 || station >= last - 1e-3 {
                continue;
            }
            if plan
                .stations
                .iter()
                .any(|existing| (existing - station).abs() < 1e-4)
            {
                continue;
            }
            // The segment is the one of the plan span the boundary falls in.
            let index = plan
                .stations
                .windows(2)
                .position(|pair| station > pair[0] && station < pair[1])
                .unwrap_or(0);
            extra.push((station, plan.span_segment.get(index).copied().unwrap_or(0)));
        }
    }
    merge_plan_stations(plan, extra);
}

/// Emit `start_m..end_m` as one flight of treads and risers.
///
/// The run is split into `ceil(|dy| / STAIR_RISE_M)` steps: the tread is a level
/// pavement quad (so it lands in the collision support) and the riser is a
/// kerb-class stone face standing at the uphill end of that tread.  Returns the
/// tread count.
fn emit_flight(
    section: &Section,
    plan: &StationPlan,
    start_m: f32,
    end_m: f32,
    half: f32,
    pieces: &mut Vec<SurfacePiece>,
    thinnest_tread_m: &mut f32,
) -> usize {
    let (s0, s1) = (start_m, end_m);
    let (Ok(start), Ok(end)) = (section.sample(s0), section.sample(s1)) else {
        return 0;
    };
    let rise = end.xyz[1] - start.xyz[1];
    let count = ((rise.abs() / STAIR_RISE_M).ceil() as usize).max(1);
    let step_rise = rise / count as f32;
    let step_run = (s1 - s0) / count as f32;
    // A tread shallower than a foot is a terracing bug, not a stair: assert it
    // here so no classifier can ever terrace a gentle road at two centimetres.
    assert!(
        step_run >= STAIR_MIN_TREAD_M - 1e-4,
        "{} flight {s0:.1}..{s1:.1} would build {step_run:.3} m treads, below the {STAIR_MIN_TREAD_M:.2} m minimum (rise {rise:.2} m over {:.2} m of run)",
        section.id,
        s1 - s0
    );
    *thinnest_tread_m = thinnest_tread_m.min(step_run);
    // One point on a tread: station `sample`, `lateral` metres off the
    // centreline, at the level of the tread top.  Each end uses its own sampled
    // side, so a flight that crosses a bend still follows it.
    let point = |sample: &SectionSample, lateral: f32, height: f32| {
        Vec3::new(sample.xyz[0], height, sample.xyz[2]) + Vec3::from_array(sample.side) * lateral
    };
    let mut treads = 0usize;
    for step in 0..count {
        let from = s0 + step_run * step as f32;
        let to = from + step_run;
        // Tread top of this step; the last riser reaches the section's end.
        let y = start.xyz[1] + step_rise * step as f32;
        let (Ok(a), Ok(b)) = (section.sample(from), section.sample(to)) else {
            continue;
        };
        let tread = |sample: &SectionSample, lateral: f32| {
            SurfaceVertex::new(
                point(sample, lateral, y),
                Vec3::Y,
                Vec2::new(lateral / PAVEMENT_TILE_M, from / PAVEMENT_TILE_M),
            )
        };
        let span = plan
            .stations
            .partition_point(|station| *station <= from)
            .saturating_sub(1);
        pieces.push(SurfacePiece {
            verts: vec![
                tread(&a, -half),
                tread(&b, -half),
                tread(&b, half),
                tread(&a, half),
            ],
            class: SurfaceClass::Pavement,
            span,
            hint: None,
        });
        // Riser at the uphill end of this tread.  `hint` points down the
        // flight so the face looks at whoever is climbing it.
        if step_rise.abs() <= 1e-4 {
            continue;
        }
        let dir = Vec3::new(b.tangent[0], 0.0, b.tangent[2]).normalize_or_zero();
        let facing = -dir * step_rise.signum();
        let riser = |lateral: f32, height: f32| {
            SurfaceVertex::new(
                point(&b, lateral, height),
                facing,
                Vec2::new(lateral / CURB_TILE_M, height / CURB_TILE_M),
            )
        };
        let top = y + step_rise;
        pieces.push(SurfacePiece {
            verts: vec![
                riser(-half, y),
                riser(half, y),
                riser(half, top),
                riser(-half, top),
            ],
            class: SurfaceClass::Curb,
            span,
            hint: Some(facing),
        });
        treads += 1;
    }
    treads
}

/// Drop interior stations the chord already represents within `tolerance_m`.
///
/// Both ends, and every station next to a chunk seam, are always kept: a
/// simplified support must still meet the render mesh at the same vertices.
fn decimate_plan(section: &Section, plan: &mut StationPlan, tolerance_m: f32) {
    if plan.stations.len() < 3 {
        return;
    }
    let point_at = |station: f32| {
        section
            .sample(station)
            .map(|sample| Vec3::from_array(sample.xyz))
            .ok()
    };
    let chunk_at = |station: f32| {
        section
            .sample(station)
            .map(|sample| chunk_of(sample.xyz[0], sample.xyz[2]))
            .ok()
    };
    let mut kept: Vec<(f32, usize)> = vec![(
        plan.stations[0],
        plan.span_segment.first().copied().unwrap_or(0),
    )];
    let mut index = 1usize;
    while index < plan.stations.len() {
        let last = plan.stations.len() - 1;
        let segment_index = plan
            .span_segment
            .get(index)
            .copied()
            .unwrap_or_else(|| kept.last().map(|pair| pair.1).unwrap_or(0));
        if index == last {
            kept.push((plan.stations[index], segment_index));
            break;
        }
        let (previous_station, _) = *kept.last().expect("kept is never empty");
        let dropped = plan.stations[index];
        let next_station = plan.stations[index + 1];
        let removable = match (
            point_at(previous_station),
            point_at(dropped),
            point_at(next_station),
        ) {
            (Some(a), Some(mid), Some(b)) => {
                let seam_critical = chunk_at(previous_station) != chunk_at(next_station);
                let authored_point = section
                    .stations()
                    .iter()
                    .any(|station| (station - dropped).abs() <= 1e-3);
                // The span must stay inside one authored segment: the offset
                // frame is constant there, so the lateral edges are unchanged
                // and the simplified support still meets the render mesh.
                let authored = section.stations();
                let segment_end = authored
                    .get(segment_index + 1)
                    .copied()
                    .unwrap_or(f32::INFINITY);
                !seam_critical
                    && !authored_point
                    && next_station <= segment_end + 1e-3
                    && point_segment_distance(mid, a, b) <= tolerance_m
            }
            _ => false,
        };
        if !removable {
            kept.push((dropped, segment_index));
        }
        index += 1;
    }
    plan.stations = kept.iter().map(|pair| pair.0).collect();
    plan.span_segment = kept
        .iter()
        .take(kept.len().saturating_sub(1))
        .map(|pair| pair.1)
        .collect();
}

/// Distance from a point to a segment in 3D.
fn point_segment_distance(point: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let length_sq = ab.length_squared();
    if length_sq <= 1e-9 {
        return point.distance(a);
    }
    let t = ((point - a).dot(ab) / length_sq).clamp(0.0, 1.0);
    point.distance(a + ab * t)
}

/// Deterministic repair patches: a worn deck, not a paint layer.
fn emit_patches(
    section: &Section,
    plan: &StationPlan,
    frames: &[SegmentFrame],
    width_m: f32,
    span_classes: &[GradeClass],
    pieces: &mut Vec<SurfacePiece>,
) {
    let half = width_m * 0.5;
    let gutter = GUTTER_WIDTH_M.min((half * 0.35).max(0.1));
    let lane_edge = (half - gutter).max(0.2);
    for span in 0..plan.stations.len().saturating_sub(1) {
        // A patch is asphalt: it rides only on a span that is a carriageway.
        if span_classes.get(span) != Some(&GradeClass::Drive) {
            continue;
        }
        let seed = stable_hash(format!("{}#{span}", section.id).as_bytes());
        if seed % 5 != 0 {
            continue;
        }
        let (s0, s1) = (plan.stations[span], plan.stations[span + 1]);
        let length = (s1 - s0).min(2.0 + (seed >> 8) as f32 % 250.0 / 100.0);
        if length < 0.35 {
            continue;
        }
        let inset = (s1 - s0 - length) * 0.5;
        let index = *plan.span_segment.get(span).unwrap_or(&0);
        let frame = frames[index.min(frames.len() - 1)];
        let lateral_centre = ((seed >> 16) as f32 % 1000.0 / 1000.0 - 0.5) * lane_edge * 1.4;
        let patch_half = (0.45f32 + (seed >> 24) as f32 % 120.0 / 100.0).min(lane_edge * 0.45);
        let (l0, l1) = (
            (lateral_centre - patch_half).clamp(-lane_edge, lane_edge),
            (lateral_centre + patch_half).clamp(-lane_edge, lane_edge),
        );
        if l1 - l0 < 0.2 {
            continue;
        }
        let mut corners = Vec::with_capacity(4);
        for (station, lateral) in [
            (s0 + inset, l0),
            (s0 + inset + length, l0),
            (s0 + inset + length, l1),
            (s0 + inset, l1),
        ] {
            let Ok(sample) = section.sample(station) else {
                return;
            };
            let base = Vec3::from_array(sample.xyz);
            let rise = crown_rise(lateral, lane_edge) + PATCH_LIFT_M;
            let pos = base + frame.side * lateral + frame.normal * rise;
            let uv = Vec2::new(
                lateral / SurfaceClass::Patch.tile_m() + (seed % 97) as f32 * 0.013,
                station / SurfaceClass::Patch.tile_m() + (seed % 71) as f32 * 0.011,
            );
            corners.push(SurfaceVertex::new(pos, frame.normal, uv));
        }
        pieces.push(SurfacePiece {
            verts: corners,
            class: SurfaceClass::Patch,
            span,
            hint: None,
        });
    }
}

/// Crown height at a lateral offset (parabolic, zero at the lane edge).
fn crown_rise(lateral: f32, lane_edge: f32) -> f32 {
    if lane_edge <= 0.05 {
        return CROWN_RISE_M;
    }
    let t = (lateral / lane_edge).abs().min(1.0);
    CROWN_RISE_M * (1.0 - t * t)
}

// ---------------------------------------------------------------------------
// Micro-geometry: kerb joints, brick edging, tactile pads, drains, manholes
// ---------------------------------------------------------------------------

/// Cross-section dimensions of a drivable corridor, shared by the profile
/// layout and the micro-geometry builders so they cannot disagree.
#[derive(Clone, Copy, Debug)]
struct WalkProfile {
    half: f32,
    lane_edge: f32,
    gutter: f32,
    curb_outer: f32,
    walk_edge: f32,
    kerb_top: f32,
    bevel: f32,
}

fn walk_profile(section: &Section, tuning: &RoadTuning) -> Option<WalkProfile> {
    if !section.access.contains(&Access::Drive) {
        return None;
    }
    let half = carriageway_width(section) * 0.5;
    let gutter = GUTTER_WIDTH_M.min((half * 0.35).max(0.1));
    let lane_edge = (half - gutter).max(0.1);
    let walk = tuning.walk_width_m.max(0.6);
    let kerb_top = -GUTTER_DROP_M + CURB_RISE_M;
    let curb_outer = half + CURB_WIDTH_M;
    Some(WalkProfile {
        half,
        lane_edge,
        gutter,
        curb_outer,
        walk_edge: curb_outer + walk,
        kerb_top,
        bevel: KERB_BEVEL_M.min(CURB_WIDTH_M * 0.4),
    })
}

impl WalkProfile {
    /// Rise of the footway surface at `lateral` (kerb top down to walk outer).
    fn walk_rise(&self, lateral: f32) -> f32 {
        let span = (self.walk_edge - self.curb_outer).max(1e-3);
        let t = ((lateral.abs() - self.curb_outer) / span).clamp(0.0, 1.0);
        self.kerb_top - WALK_FALL_M * t
    }

    /// Rise of the gutter channel surface at `lateral` (lane edge to invert).
    fn gutter_rise(&self, lateral: f32) -> f32 {
        let t = ((lateral.abs() - self.lane_edge) / self.gutter.max(1e-3)).clamp(0.0, 1.0);
        -GUTTER_DROP_M * t
    }
}

fn station_is_stairs(surfaces: &SectionSurfaces, station: f32) -> bool {
    if surfaces.span_classes.is_empty() {
        return false;
    }
    let span = surfaces
        .plan
        .stations
        .partition_point(|s| *s <= station)
        .saturating_sub(1)
        .min(surfaces.span_classes.len() - 1);
    surfaces.span_classes[span] == GradeClass::Stairs
}

fn polygon_centroid_xz(polygon: &[[f32; 2]]) -> Option<(f32, f32)> {
    if polygon.is_empty() {
        return None;
    }
    let (mut sx, mut sz) = (0.0f32, 0.0f32);
    for point in polygon {
        sx += point[0];
        sz += point[1];
    }
    Some((sx / polygon.len() as f32, sz / polygon.len() as f32))
}

/// Push one upward-facing quad built from station/lateral coordinates, with
/// metre-scaled UVs (`uv = lateral / tile, station / tile`) and a lift above
/// the sampled surface so it never z-fights the deck it decorates.
#[allow(clippy::too_many_arguments)]
fn push_surface_quad(
    builder: &mut MeshBuilder,
    section: &Section,
    stations: (f32, f32),
    laterals: (f32, f32),
    rise: impl Fn(f32) -> f32,
    tile_m: f32,
    lift_m: f32,
    uv_offset: (f32, f32),
) -> bool {
    let mut corners: Vec<SurfaceVertex> = Vec::with_capacity(4);
    for (station, lateral) in [
        (stations.0, laterals.0),
        (stations.0, laterals.1),
        (stations.1, laterals.1),
        (stations.1, laterals.0),
    ] {
        let Ok(sample) = section.sample(station) else {
            return false;
        };
        let base = Vec3::from_array(sample.xyz);
        let side = Vec3::from_array(sample.side);
        let normal = Vec3::from_array(sample.normal);
        let pos = base + side * lateral + normal * (rise(lateral) + lift_m);
        let uv = Vec2::new(
            lateral / tile_m + uv_offset.0,
            station / tile_m + uv_offset.1,
        );
        corners.push(SurfaceVertex::new(pos, normal, uv));
    }
    builder.push(&corners, Some(Vec3::Y));
    true
}

/// Dark mortar seam bands across the kerb top at every kerb stone joint.
fn emit_kerb_joints(
    section: &Section,
    surfaces: &SectionSurfaces,
    tuning: &RoadTuning,
    out: &mut MeshBuilder,
) -> usize {
    let Some(profile) = walk_profile(section, tuning) else {
        return 0;
    };
    let flat_inner = profile.half + profile.bevel + 0.002;
    let flat_outer = profile.curb_outer - 0.002;
    if flat_outer - flat_inner < 0.02 {
        return 0;
    }
    let mut count = 0usize;
    for span in 0..surfaces.plan.stations.len().saturating_sub(1) {
        if surfaces.span_classes.get(span) == Some(&GradeClass::Stairs) {
            continue;
        }
        let (s0, s1) = (
            surfaces.plan.stations[span],
            surfaces.plan.stations[span + 1],
        );
        let mut station = ((s0 / KERB_STONE_LENGTH_M).floor() + 1.0) * KERB_STONE_LENGTH_M;
        while station < s1 - 1e-3 {
            if station > s0 + 0.05 && station < s1 - 0.05 {
                for side in [-1.0f32, 1.0] {
                    let (la, lb) = (side * flat_inner, side * flat_outer);
                    if push_surface_quad(
                        out,
                        section,
                        (
                            station - KERB_JOINT_WIDTH_M * 0.5,
                            station + KERB_JOINT_WIDTH_M * 0.5,
                        ),
                        (la.min(lb), la.max(lb)),
                        |_| profile.kerb_top,
                        CURB_TILE_M,
                        KERB_JOINT_LIFT_M,
                        (0.0, 0.0),
                    ) {
                        count += 1;
                    }
                }
            }
            station += KERB_STONE_LENGTH_M;
        }
    }
    count
}

/// Brick paver edging band laid on the footway behind the kerb.
fn emit_brick_band(
    section: &Section,
    surfaces: &SectionSurfaces,
    tuning: &RoadTuning,
    out: &mut MeshBuilder,
) -> usize {
    let Some(profile) = walk_profile(section, tuning) else {
        return 0;
    };
    let mut tris = 0usize;
    for span in 0..surfaces.plan.stations.len().saturating_sub(1) {
        if surfaces.span_classes.get(span) == Some(&GradeClass::Stairs) {
            continue;
        }
        let (s0, s1) = (
            surfaces.plan.stations[span],
            surfaces.plan.stations[span + 1],
        );
        for side in [-1.0f32, 1.0] {
            let la = side * profile.curb_outer;
            let outer = (profile.curb_outer + BRICK_BAND_WIDTH_M).min(profile.walk_edge - 0.05);
            let lb = side * outer;
            if (lb - la).abs() < 0.02 {
                continue;
            }
            let before = out.triangles();
            if push_surface_quad(
                out,
                section,
                (s0, s1),
                (la.min(lb), la.max(lb)),
                |lateral| profile.walk_rise(lateral),
                BRICK_TILE_M,
                BRICK_BAND_LIFT_M,
                (0.0, 0.0),
            ) {
                tris += out.triangles() - before;
            }
        }
    }
    tris
}

/// Stations where a section receives a tactile warning strip: crossing
/// envelopes on its deck, plus the footway just upstream of every junction
/// approach port.
fn tactile_stations(
    document: &StreetDocument,
    section: &Section,
    surfaces: &SectionSurfaces,
) -> Vec<f32> {
    let start = section.station0_m;
    let end = start + section.length_m();
    let in_range = |station: f32| {
        station > start + 0.2 && station < end - 0.2 && !station_is_stairs(surfaces, station)
    };
    let mut stations: Vec<f32> = Vec::new();
    let y_min = section
        .xyz_m
        .iter()
        .map(|point| point[1])
        .fold(f32::INFINITY, f32::min);
    let y_max = section
        .xyz_m
        .iter()
        .map(|point| point[1])
        .fold(f32::NEG_INFINITY, f32::max);
    for envelope in &document.envelopes {
        if envelope.purpose != EnvelopePurpose::Crossing {
            continue;
        }
        if envelope.y_max_m < y_min - 2.0 || envelope.y_min_m > y_max + 2.0 {
            continue;
        }
        let Some((cx, cz)) = polygon_centroid_xz(&envelope.polygon_xz) else {
            continue;
        };
        let mut best: Option<(f32, f32)> = None;
        for station in &surfaces.plan.stations {
            let Ok(sample) = section.sample(*station) else {
                continue;
            };
            let dx = sample.xyz[0] - cx;
            let dz = sample.xyz[2] - cz;
            let d2 = dx * dx + dz * dz;
            if best.is_none_or(|(best_d2, _)| d2 < best_d2) {
                best = Some((d2, *station));
            }
        }
        if let Some((d2, station)) = best {
            let reach = corridor_half_m(section, &RoadTuning::default()) + 3.0;
            if d2 <= reach * reach && in_range(station) {
                stations.push(station);
            }
        }
    }
    for junction in &document.junctions {
        if junction.layer != section.layer {
            continue;
        }
        for approach in &junction.approaches {
            if approach.section_id != section.id {
                continue;
            }
            let port = section.port_station(approach.end);
            let station = match approach.end {
                SectionEnd::Start => port + TACTILE_PORT_SETBACK_M,
                SectionEnd::End => port - TACTILE_PORT_SETBACK_M,
            };
            if in_range(station) {
                stations.push(station);
            }
        }
    }
    stations.sort_by(f32::total_cmp);
    stations.dedup_by(|a, b| (*a - *b).abs() < TACTILE_DEPTH_M * 0.9);
    stations
}

/// Yellow tactile warning pads on both footways at crossings and junction
/// approaches, lifted a few millimetres above the pavement.
fn emit_tactile_pads(
    document: &StreetDocument,
    section: &Section,
    surfaces: &SectionSurfaces,
    tuning: &RoadTuning,
    out: &mut MeshBuilder,
) -> usize {
    let Some(profile) = walk_profile(section, tuning) else {
        return 0;
    };
    let lateral_lo = profile.curb_outer + TACTILE_INSET_M;
    let lateral_hi = profile.walk_edge - TACTILE_INSET_M;
    if lateral_hi - lateral_lo < 0.3 {
        return 0;
    }
    let start = section.station0_m;
    let end = start + section.length_m();
    let mut pads = 0usize;
    for station in tactile_stations(document, section, surfaces) {
        let s0 = (station - TACTILE_DEPTH_M * 0.5).max(start);
        let s1 = (station + TACTILE_DEPTH_M * 0.5).min(end);
        if s1 - s0 < 0.2 {
            continue;
        }
        for side in [-1.0f32, 1.0] {
            let (la, lb) = (side * lateral_lo, side * lateral_hi);
            if push_surface_quad(
                out,
                section,
                (s0, s1),
                (la.min(lb), la.max(lb)),
                |lateral| profile.walk_rise(lateral),
                TACTILE_TILE_M,
                TACTILE_LIFT_M,
                (0.0, 0.0),
            ) {
                pads += 1;
            }
        }
    }
    pads
}

/// Gully drain grates in the gutter channel and manhole covers on the
/// carriageway, both deterministic per section.
fn emit_drains(
    section: &Section,
    surfaces: &SectionSurfaces,
    tuning: &RoadTuning,
    out: &mut MeshBuilder,
) -> usize {
    let Some(profile) = walk_profile(section, tuning) else {
        return 0;
    };
    let start = section.station0_m;
    let end = start + section.length_m();
    let mut count = 0usize;
    // Gully grates along both gutters.
    for side in [-1.0f32, 1.0] {
        let seed = stable_hash(format!("{}:drain:{side}", section.id).as_bytes());
        let phase = (seed % 1000) as f32 / 1000.0 * DRAIN_SPACING_M;
        let mut k = ((start - phase) / DRAIN_SPACING_M).ceil() as i64;
        loop {
            let station = k as f32 * DRAIN_SPACING_M + phase;
            if station >= end {
                break;
            }
            k += 1;
            if station <= start + 1.0
                || station >= end - 1.0
                || station_is_stairs(surfaces, station)
            {
                continue;
            }
            let centre = profile.half - profile.gutter * 0.5;
            let half_w = (DRAIN_WIDTH_M * 0.5).min(profile.gutter * 0.42);
            let (la, lb) = (side * (centre - half_w), side * (centre + half_w));
            if push_surface_quad(
                out,
                section,
                (
                    station - DRAIN_LENGTH_M * 0.5,
                    station + DRAIN_LENGTH_M * 0.5,
                ),
                (la.min(lb), la.max(lb)),
                |lateral| profile.gutter_rise(lateral),
                DRAIN_TILE_M,
                COVER_LIFT_M,
                (0.0, 0.0),
            ) {
                count += 1;
            }
        }
    }
    // Manhole covers on the carriageway.
    let seed = stable_hash(format!("{}:manhole", section.id).as_bytes());
    let phase = (seed % 1000) as f32 / 1000.0 * MANHOLE_SPACING_M;
    let radius = MANHOLE_DIAMETER_M * 0.5;
    let max_lateral = profile.lane_edge - radius - 0.05;
    let mut k = ((start - phase) / MANHOLE_SPACING_M).ceil() as i64;
    while max_lateral > 0.0 {
        let station = k as f32 * MANHOLE_SPACING_M + phase;
        if station >= end {
            break;
        }
        k += 1;
        if station <= start + 1.5 || station >= end - 1.5 || station_is_stairs(surfaces, station) {
            continue;
        }
        let lateral_c = (((seed >> 12) % 1000) as f32 / 1000.0 - 0.5) * max_lateral * 1.2;
        let lateral_c = lateral_c.clamp(-max_lateral, max_lateral);
        let mut ring: Vec<SurfaceVertex> = Vec::with_capacity(8);
        let mut ok = true;
        for index in 0..8 {
            let angle = std::f32::consts::TAU * index as f32 / 8.0;
            let s = station + angle.cos() * radius;
            let lateral = lateral_c + angle.sin() * radius;
            if s <= start || s >= end {
                ok = false;
                break;
            }
            let Ok(sample) = section.sample(s) else {
                ok = false;
                break;
            };
            let base = Vec3::from_array(sample.xyz);
            let side = Vec3::from_array(sample.side);
            let normal = Vec3::from_array(sample.normal);
            let rise = crown_rise(lateral, profile.lane_edge) + COVER_LIFT_M;
            let pos = base + side * lateral + normal * rise;
            let uv = Vec2::new(lateral / DRAIN_TILE_M, s / DRAIN_TILE_M);
            ring.push(SurfaceVertex::new(pos, normal, uv));
        }
        if ok && ring.len() >= 3 {
            out.push(&ring, Some(Vec3::Y));
            count += 1;
        }
    }
    count
}

// ---------------------------------------------------------------------------
// Chunk ownership
// ---------------------------------------------------------------------------

/// Deterministic chunk of a plan position.  `floor` (not `trunc`) keeps the
/// negative coordinates of the west/north frame continuous.
pub fn chunk_of(x: f32, z: f32) -> (i32, i32) {
    (
        (x / CHUNK_SIZE_M).floor() as i32,
        (z / CHUNK_SIZE_M).floor() as i32,
    )
}

// ---------------------------------------------------------------------------
// Junction trimming
// ---------------------------------------------------------------------------

/// A cut plane in plan: everything on the positive side is kept.
#[derive(Clone, Copy, Debug)]
struct TrimPlane {
    point: Vec2,
    normal: Vec2,
    /// Keep the surface under this plane but still cut the cap's mouth here.
    ///
    /// At a junction whose mouths sit at different levels the cap is graded to
    /// the street that passes through, so it lies up to a metre above the street
    /// it replaced.  Keeping the deck as well means a tyre or a foot never leaves
    /// its own street, and the cap still closes the junction.
    keep_deck: bool,
}

impl TrimPlane {
    fn signed_distance(&self, point: Vec2) -> f32 {
        (point - self.point).dot(self.normal)
    }
}

/// The footprint edge an approach crosses on its way out, as a trim plane.
fn mouth_plane(
    junction: &Junction,
    port: Vec3,
    outward: Vec3,
) -> Option<(TrimPlane, [f32; 2], [f32; 2], usize)> {
    let ring = &junction.footprint_xz;
    if ring.len() < 3 {
        return None;
    }
    let origin = Vec2::new(port.x, port.z);
    let dir = Vec2::new(outward.x, outward.z).normalize_or_zero();
    if dir.length_squared() < 0.5 {
        return None;
    }
    // Cast *into* the junction: the mouth is the first footprint edge between
    // the port and the middle, whether the port sits outside or inside it.
    let inward = -dir;
    let mut best: Option<(f32, usize)> = None;
    for (index, _) in ring.iter().enumerate() {
        let a = ring[index];
        let b = ring[(index + 1) % ring.len()];
        if let Some(t) = ray_segment(origin, inward, Vec2::from_array(a), Vec2::from_array(b)) {
            if t >= -1e-3 && best.is_none_or(|(best_t, _)| t < best_t) {
                best = Some((t, index));
            }
        }
    }
    let (_, index) = best?;
    let a = ring[index];
    let b = ring[(index + 1) % ring.len()];
    let edge = Vec2::from_array(b) - Vec2::from_array(a);
    if edge.length_squared() < 1e-6 {
        return None;
    }
    // Outward normal: away from the footprint centroid.
    let mut centroid = Vec2::ZERO;
    for vertex in ring {
        centroid += Vec2::from_array(*vertex);
    }
    centroid /= ring.len() as f32;
    let mut normal = Vec2::new(edge.y, -edge.x).normalize_or_zero();
    let mid = (Vec2::from_array(a) + Vec2::from_array(b)) * 0.5;
    if normal.dot(mid - centroid) < 0.0 {
        normal = -normal;
    }
    Some((
        TrimPlane {
            point: Vec2::from_array(a),
            normal,
            keep_deck: false,
        },
        a,
        b,
        index,
    ))
}

/// Ray/segment intersection parameter along `origin + t * dir`.
fn ray_segment(origin: Vec2, dir: Vec2, a: Vec2, b: Vec2) -> Option<f32> {
    let edge = b - a;
    let denom = dir.x * edge.y - dir.y * edge.x;
    if denom.abs() < 1e-7 {
        return None;
    }
    let diff = a - origin;
    let t = (diff.x * edge.y - diff.y * edge.x) / denom;
    let u = (diff.x * dir.y - diff.y * dir.x) / denom;
    ((0.0..=1.0).contains(&u)).then_some(t)
}

/// Clip a convex polygon to one side of a plane, interpolating every attribute.
fn clip_polygon(
    polygon: &[SurfaceVertex],
    plane: TrimPlane,
    keep_positive: bool,
) -> Vec<SurfaceVertex> {
    if polygon.len() < 3 {
        return Vec::new();
    }
    let inside = |vertex: &SurfaceVertex| {
        let point = Vec2::new(vertex.pos[0], vertex.pos[2]);
        let distance = plane.signed_distance(point);
        if keep_positive {
            distance >= -1e-6
        } else {
            distance <= 1e-6
        }
    };
    let mut out: Vec<SurfaceVertex> = Vec::with_capacity(polygon.len() + 2);
    for index in 0..polygon.len() {
        let current = polygon[index];
        let next = polygon[(index + 1) % polygon.len()];
        let current_in = inside(&current);
        let next_in = inside(&next);
        if current_in {
            out.push(current);
        }
        if current_in != next_in {
            let d0 = plane.signed_distance(Vec2::new(current.pos[0], current.pos[2]));
            let d1 = plane.signed_distance(Vec2::new(next.pos[0], next.pos[2]));
            let denom = d0 - d1;
            if denom.abs() > 1e-9 {
                let t = (d0 / denom).clamp(0.0, 1.0);
                out.push(current.lerp(&next, t));
            }
        }
    }
    out
}
// ---------------------------------------------------------------------------
// Junction caps
// ---------------------------------------------------------------------------

/// One mouth of a junction cap: the trimmed cross-section of an approach.
#[derive(Clone, Debug)]
pub struct CapMouth {
    pub approach_id: String,
    pub section_id: String,
    pub left: [f32; 3],
    pub right: [f32; 3],
    /// The approach keeps its deck across the junction (see `TrimPlane::keep_deck`).
    pub keep_deck: bool,
}

/// A junction filled exactly once.
#[derive(Clone, Debug)]
pub struct JunctionCap {
    pub junction_id: String,
    pub surface_id: String,
    pub layer: i32,
    pub ring_xz: Vec<[f32; 2]>,
    /// Deck height of each ring vertex, so a shared seam keeps the ribbon grade.
    pub ring_y_m: Vec<f32>,
    pub area_m2: f32,
    pub y_min_m: f32,
    pub y_max_m: f32,
    /// Every mouth chord is a ring edge, so the cap has no hole and no overlap.
    pub closed: bool,
    pub mouths: Vec<CapMouth>,
    pub curb_return_quads: usize,
    /// At least one approach keeps its deck over this cap, because the mouths sit
    /// at different levels and the street could not have kept its own grade.
    pub graded: bool,
}

#[derive(Clone, Copy, Debug)]
struct CapPoint {
    xz: Vec2,
    y: f32,
    normal: Vec3,
    mouth: Option<usize>,
}

fn polygon_signed_area(ring: &[Vec2]) -> f32 {
    let mut area = 0.0;
    for index in 0..ring.len() {
        let a = ring[index];
        let b = ring[(index + 1) % ring.len()];
        area += a.x * b.y - b.x * a.y;
    }
    area * 0.5
}

/// Convex hull that **keeps** collinear boundary points, because a mouth chord
/// must keep the exact vertices the ribbon ended on.
fn convex_hull(points: &[CapPoint]) -> Vec<CapPoint> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut order: Vec<usize> = (0..points.len()).collect();
    order.sort_by(|a, b| {
        (points[*a].xz.x, points[*a].xz.y)
            .partial_cmp(&(points[*b].xz.x, points[*b].xz.y))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let cross = |a: usize, b: usize, c: usize| {
        let pa = points[a].xz;
        let pb = points[b].xz;
        let pc = points[c].xz;
        (pb.x - pa.x) * (pc.y - pa.y) - (pb.y - pa.y) * (pc.x - pa.x)
    };
    let mut lower: Vec<usize> = Vec::new();
    for index in &order {
        while lower.len() >= 2
            && cross(lower[lower.len() - 2], lower[lower.len() - 1], *index) < -1e-6
        {
            lower.pop();
        }
        lower.push(*index);
    }
    let mut upper: Vec<usize> = Vec::new();
    for index in order.iter().rev() {
        while upper.len() >= 2
            && cross(upper[upper.len() - 2], upper[upper.len() - 1], *index) < -1e-6
        {
            upper.pop();
        }
        upper.push(*index);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    let mut ring: Vec<CapPoint> = Vec::with_capacity(lower.len());
    for index in lower {
        if ring
            .last()
            .is_none_or(|last: &CapPoint| last.xz.distance(points[index].xz) > 1e-4)
        {
            ring.push(points[index]);
        }
    }
    if ring.len() > 1 && ring[0].xz.distance(ring[ring.len() - 1].xz) <= 1e-4 {
        ring.pop();
    }
    ring
}

/// One upward cap triangle with the pavement UV grid.
fn cap_triangle(pieces: &mut Vec<SurfacePiece>, a: CapPoint, b: CapPoint, c: CapPoint) {
    let normal = Vec3::Y;
    // Caps draw with the asphalt material, so their UVs use its tile scale.
    let vertex = |point: CapPoint| {
        SurfaceVertex::new(
            Vec3::new(point.xz.x, point.y, point.xz.y),
            normal,
            Vec2::new(point.xz.x / ASPHALT.tile_m, point.xz.y / ASPHALT.tile_m),
        )
    };
    pieces.push(SurfacePiece {
        verts: vec![vertex(a), vertex(b), vertex(c)],
        class: SurfaceClass::JunctionCap,
        span: 0,
        hint: None,
    });
}

fn build_cap(junction: &Junction, mouths: Vec<CapMouth>) -> (JunctionCap, Vec<SurfacePiece>) {
    let mut points: Vec<CapPoint> = Vec::new();
    let mut mouth_stations: Vec<(Vec2, Vec2)> = Vec::new();
    for (index, mouth) in mouths.iter().enumerate() {
        let left = Vec3::from_array(mouth.left);
        let right = Vec3::from_array(mouth.right);
        points.push(CapPoint {
            xz: Vec2::new(left.x, left.z),
            y: left.y,
            normal: Vec3::Y,
            mouth: Some(index),
        });
        points.push(CapPoint {
            xz: Vec2::new(right.x, right.z),
            y: right.y,
            normal: Vec3::Y,
            mouth: Some(index),
        });
        mouth_stations.push((Vec2::new(left.x, left.z), Vec2::new(right.x, right.z)));
    }
    for vertex in &junction.footprint_xz {
        let xz = Vec2::from_array(*vertex);
        // Heights of the footprint-only corners are interpolated from the
        // mouths (inverse distance), so the deck keeps a continuous grade.
        let mut weight = 0.0;
        let mut y = 0.0;
        for (mouth, (left, right)) in mouths.iter().zip(&mouth_stations) {
            let mid = (*left + *right) * 0.5;
            let distance = (xz - mid).length().max(0.25);
            let w = 1.0 / (distance * distance);
            weight += w;
            y += w * (Vec3::from_array(mouth.left).y + Vec3::from_array(mouth.right).y) * 0.5;
        }
        points.push(CapPoint {
            xz,
            y: if weight > 0.0 { y / weight } else { 0.0 },
            normal: Vec3::Y,
            mouth: None,
        });
    }
    let ring = convex_hull(&points);
    let mut closed = ring.len() >= 3;
    // A mouth is closed only when its two endpoints are adjacent on the ring.
    for (index, (left, right)) in mouth_stations.iter().enumerate() {
        let left_at = ring.iter().position(|p| p.xz.distance(*left) <= 1e-3);
        let right_at = ring.iter().position(|p| p.xz.distance(*right) <= 1e-3);
        let adjacent = match (left_at, right_at) {
            (Some(a), Some(b)) => {
                let n = ring.len();
                (a + 1) % n == b || (b + 1) % n == a
            }
            _ => false,
        };
        if !adjacent {
            closed = false;
        }
        let _ = index;
    }
    // Triangulation of the cap.
    //
    // A single fan from `ring[0]` inherits that corner's height across the whole
    // junction, so the deck over the trimmed stretch of a street that merely
    // passes through tilts by the offset between that corner and the street's
    // own grade: QA measured 0.64–0.82 m of that across `s:w59146720:1`, which
    // reads as a break in the support and is what a tyre steps over at the
    // bridge edge.  Where two mouths face each other the junction is that street
    // passing through, so the cap is a strip between those two mouths — linear
    // between their own profiles, i.e. the grade the street arrives with — and a
    // gore at each side carries the remaining mouths into it.  Junctions with no
    // opposed pair keep the old fan.
    let mut pieces = Vec::new();
    if ring.len() >= 3 {
        let centre = ring.iter().fold(Vec2::ZERO, |sum, point| sum + point.xz) / ring.len() as f32;
        let mid = |mouth: &CapMouth| {
            Vec2::new(
                (mouth.left[0] + mouth.right[0]) * 0.5,
                (mouth.left[2] + mouth.right[2]) * 0.5,
            )
        };
        let mut through: Option<(f32, usize, usize)> = None;
        for a in 0..mouths.len() {
            for b in a + 1..mouths.len() {
                let da = (mid(&mouths[a]) - centre).normalize_or_zero();
                let db = (mid(&mouths[b]) - centre).normalize_or_zero();
                let dot = da.dot(db);
                if dot > -0.6 {
                    continue;
                }
                if through.is_none_or(|(best, _, _)| dot < best) {
                    through = Some((dot, a, b));
                }
            }
        }
        let ring_at = |point: [f32; 3]| {
            let xz = Vec2::new(point[0], point[2]);
            ring.iter()
                .position(|candidate| candidate.xz.distance(xz) <= 1e-3)
        };
        let strip = through.and_then(|(_, a, b)| {
            let mut order = vec![
                ring_at(mouths[a].left)?,
                ring_at(mouths[a].right)?,
                ring_at(mouths[b].left)?,
                ring_at(mouths[b].right)?,
            ];
            order.sort_unstable();
            order.dedup();
            (order.len() == 4).then_some(order)
        });
        if let Some(order) = strip {
            let quad: Vec<CapPoint> = order.iter().map(|index| ring[*index]).collect();
            cap_triangle(&mut pieces, quad[0], quad[1], quad[2]);
            cap_triangle(&mut pieces, quad[0], quad[2], quad[3]);
            for (from, to) in [(order[1], order[2]), (order[3], order[0])] {
                let mut chain: Vec<CapPoint> = Vec::new();
                let mut index = (from + 1) % ring.len();
                while index != to {
                    chain.push(ring[index]);
                    index = (index + 1) % ring.len();
                }
                chain.push(ring[to]);
                let hub = ring[from];
                for pair in chain.windows(2) {
                    cap_triangle(&mut pieces, hub, pair[0], pair[1]);
                }
            }
        } else {
            let base = ring[0];
            for index in 1..ring.len() - 1 {
                cap_triangle(&mut pieces, base, ring[index], ring[index + 1]);
            }
        }
    }
    let ring_xz: Vec<[f32; 2]> = ring.iter().map(|p| p.xz.to_array()).collect();
    let ring_y_m: Vec<f32> = ring.iter().map(|p| p.y).collect();
    let ring2: Vec<Vec2> = ring.iter().map(|p| p.xz).collect();
    let cap = JunctionCap {
        graded: mouths.iter().any(|mouth| mouth.keep_deck),
        junction_id: junction.id.clone(),
        surface_id: junction.surface_id.clone(),
        layer: junction.layer,
        area_m2: polygon_signed_area(&ring2).abs(),
        y_min_m: ring.iter().map(|p| p.y).fold(f32::INFINITY, f32::min),
        y_max_m: ring.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max),
        closed,
        mouths,
        ring_xz,
        ring_y_m,
        curb_return_quads: 0,
    };
    (cap, pieces)
}

/// Pavement bands that carry the sidewalk around the corner of a junction.
///
/// The band follows the cap boundary between two *different* approach mouths,
/// so the kerb line turns the corner instead of stopping at the first mouth.
/// A paver course rides 2 mm proud of the cap like a real slab; that is a joint,
/// not a floating deck.
fn curb_returns(cap: &JunctionCap, walk_width_m: f32) -> Vec<SurfacePiece> {
    let ring: Vec<Vec2> = cap.ring_xz.iter().copied().map(Vec2::from_array).collect();
    if ring.len() < 3 || walk_width_m <= 0.1 {
        return Vec::new();
    }
    let ccw = polygon_signed_area(&ring) > 0.0;
    let mut tags: Vec<Option<usize>> = vec![None; ring.len()];
    for (index, mouth) in cap.mouths.iter().enumerate() {
        let left = Vec2::new(mouth.left[0], mouth.left[2]);
        let right = Vec2::new(mouth.right[0], mouth.right[2]);
        for (at, point) in ring.iter().enumerate() {
            if point.distance(left) <= 1e-3 || point.distance(right) <= 1e-3 {
                tags[at] = Some(index);
            }
        }
    }
    let tagged: Vec<usize> = (0..ring.len()).filter(|at| tags[*at].is_some()).collect();
    if tagged.len() < 2 {
        return Vec::new();
    }
    // Inward miter at every ring vertex, so two corner quads share their edge.
    let inward = |index: usize| -> Vec2 {
        let edge = |a: usize, b: usize| {
            let delta = ring[b] - ring[a];
            if ccw {
                Vec2::new(-delta.y, delta.x)
            } else {
                Vec2::new(delta.y, -delta.x)
            }
            .normalize_or_zero()
        };
        let previous = edge((index + ring.len() - 1) % ring.len(), index);
        let next = edge(index, (index + 1) % ring.len());
        let average = (previous + next).normalize_or_zero();
        let cos_half = average.dot(next).max(0.35);
        average * (walk_width_m / cos_half).min(walk_width_m * 1.8)
    };
    let inner: Vec<Vec2> = (0..ring.len())
        .map(|index| ring[index] + inward(index))
        .collect();
    let height: Vec<f32> = ring
        .iter()
        .map(|point| cap_height(cap, *point) + 0.002)
        .collect();
    let up = Vec3::Y;
    let mut out = Vec::new();
    for k in 0..tagged.len() {
        let a = tagged[k];
        let b = tagged[(k + 1) % tagged.len()];
        let (Some(mouth_a), Some(mouth_b)) = (tags[a], tags[b]) else {
            continue;
        };
        if mouth_a == mouth_b {
            continue;
        }
        let mut at = a;
        let mut guard = 0;
        while at != b && guard <= ring.len() {
            let next = (at + 1) % ring.len();
            let quad = [
                (ring[at], inner[at], height[at]),
                (ring[next], inner[next], height[next]),
            ];
            let uv = |point: Vec2| Vec2::new(point.x / PAVEMENT_TILE_M, point.y / PAVEMENT_TILE_M);
            out.push(SurfacePiece {
                verts: vec![
                    SurfaceVertex::new(
                        Vec3::new(quad[0].0.x, quad[0].2, quad[0].0.y),
                        up,
                        uv(quad[0].0),
                    ),
                    SurfaceVertex::new(
                        Vec3::new(quad[0].1.x, quad[0].2, quad[0].1.y),
                        up,
                        uv(quad[0].1),
                    ),
                    SurfaceVertex::new(
                        Vec3::new(quad[1].1.x, quad[1].2, quad[1].1.y),
                        up,
                        uv(quad[1].1),
                    ),
                    SurfaceVertex::new(
                        Vec3::new(quad[1].0.x, quad[1].2, quad[1].0.y),
                        up,
                        uv(quad[1].0),
                    ),
                ],
                class: SurfaceClass::Pavement,
                span: 0,
                hint: None,
            });
            at = next;
            guard += 1;
        }
    }
    out
}

/// Height of the cap at a point of its own boundary (linear along the edge).
fn cap_height(cap: &JunctionCap, point: Vec2) -> f32 {
    if cap.ring_xz.is_empty() {
        return cap.y_min_m;
    }
    let mut best = (f32::INFINITY, cap.y_min_m);
    for index in 0..cap.ring_xz.len() {
        let next = (index + 1) % cap.ring_xz.len();
        let a = Vec2::from_array(cap.ring_xz[index]);
        let b = Vec2::from_array(cap.ring_xz[next]);
        let edge = b - a;
        let length_sq = edge.length_squared().max(1e-6);
        let t = ((point - a).dot(edge) / length_sq).clamp(0.0, 1.0);
        let closest = a + edge * t;
        let distance = closest.distance(point);
        if distance < best.0 {
            let ya = cap.ring_y_m.get(index).copied().unwrap_or(cap.y_min_m);
            let yb = cap.ring_y_m.get(next).copied().unwrap_or(cap.y_max_m);
            best = (distance, ya + (yb - ya) * t);
        }
    }
    best.1
}
// ---------------------------------------------------------------------------
// Directed lane centres
// ---------------------------------------------------------------------------

/// Travel direction of a lane relative to the section's point order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaneDirection {
    Forward,
    Backward,
}

impl LaneDirection {
    fn toward(self) -> SectionEnd {
        match self {
            LaneDirection::Forward => SectionEnd::End,
            LaneDirection::Backward => SectionEnd::Start,
        }
    }

    fn from(self) -> SectionEnd {
        match self {
            LaneDirection::Forward => SectionEnd::Start,
            LaneDirection::Backward => SectionEnd::End,
        }
    }

    /// Positive when the lane's right-hand side is the section's positive side.
    fn right_sign(self) -> f32 {
        match self {
            LaneDirection::Forward => -1.0,
            LaneDirection::Backward => 1.0,
        }
    }
}

/// One directed travel centre: the nav/traffic binding for R.
#[derive(Clone, Debug)]
pub struct DirectedLane {
    pub id: String,
    pub section_id: String,
    pub surface_id: String,
    pub layer: i32,
    pub direction: LaneDirection,
    /// Signed lateral offset from the centreline, metres.
    pub lateral_m: f32,
    pub width_m: f32,
    /// Centre points in travel order (`from` port first).
    pub points: Vec<[f32; 3]>,
    pub depart_port: SectionEnd,
    pub approach_port: SectionEnd,
    /// The run starts at the section's own `from` end.
    pub reaches_start: bool,
    /// The run reaches the section's own `to` end.
    pub reaches_end: bool,
    /// First station of the drivable run this lane covers (metres).
    pub station0_m: f32,
    /// One past the last station of the run.
    pub station1_m: f32,
}

/// One legal movement through a junction.
#[derive(Clone, Debug)]
pub struct LaneLink {
    pub junction_id: String,
    pub from_lane: String,
    pub to_lane: String,
    pub from_approach: String,
    pub to_approach: String,
}

/// Does the lane's run touch the section's `end` port?
fn reaches(lane: &DirectedLane, end: SectionEnd) -> bool {
    match end {
        SectionEnd::Start => lane.reaches_start,
        SectionEnd::End => lane.reaches_end,
    }
}

fn section_lanes(section: &Section, build: &SectionSurfaces) -> Vec<DirectedLane> {
    if !section.access.contains(&Access::Drive) || build.walk_only {
        return Vec::new();
    }
    let half = build.width_m * 0.5;
    let gutter = GUTTER_WIDTH_M.min((half * 0.35).max(0.1));
    let usable = (half - gutter).max(0.3);
    let total = usize::from(section.forward_lanes) + usize::from(section.backward_lanes);
    if total == 0 {
        return Vec::new();
    }
    // A lane may not cross a foot ramp or a flight: each contiguous run of
    // drive-class spans is its own lane, so vehicle navigation stops where the
    // carriageway does instead of driving up the steps.
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (span, class) in build.span_classes.iter().enumerate() {
        if *class != GradeClass::Drive {
            continue;
        }
        match runs.last_mut() {
            Some((_, end)) if *end + 1 == span => *end = span,
            _ => runs.push((span, span)),
        }
    }
    if runs.is_empty() {
        return Vec::new();
    }
    let lane_width = (usable * 2.0) / total as f32;
    let last_span = build.plan.stations.len().saturating_sub(2);
    let mut lanes = Vec::new();
    for (run_index, (first, last)) in runs.iter().copied().enumerate() {
        let suffix = if runs.len() > 1 {
            format!(":r{run_index}")
        } else {
            String::new()
        };
        let reaches_start = first == 0;
        let reaches_end = last == last_span;
        let mut push = |direction: LaneDirection, index: usize, lateral: f32| {
            let mut points = Vec::with_capacity(last - first + 2);
            for station in &build.plan.stations[first..=last + 1] {
                let Ok(sample) = section.sample(*station) else {
                    return;
                };
                let base = Vec3::from_array(sample.xyz);
                let side = Vec3::from_array(sample.side);
                let normal = Vec3::from_array(sample.normal);
                let pos = base + side * lateral + normal * crown_rise(lateral, usable);
                points.push(pos.to_array());
            }
            if direction == LaneDirection::Backward {
                points.reverse();
            }
            lanes.push(DirectedLane {
                id: format!(
                    "{}:lane:{}{suffix}:{}",
                    section.id,
                    match direction {
                        LaneDirection::Forward => "f",
                        LaneDirection::Backward => "b",
                    },
                    index
                ),
                section_id: section.id.clone(),
                surface_id: section.surface_id.clone(),
                layer: section.layer,
                direction,
                lateral_m: lateral,
                width_m: lane_width,
                points,
                depart_port: direction.from(),
                approach_port: direction.toward(),
                reaches_start,
                reaches_end,
                station0_m: build.plan.stations[first],
                station1_m: build.plan.stations[last + 1],
            });
        };
        for index in 0..usize::from(section.forward_lanes) {
            let lateral = -usable + lane_width * (index as f32 + 0.5);
            push(LaneDirection::Forward, index, lateral);
        }
        for index in 0..usize::from(section.backward_lanes) {
            let lateral = usable - lane_width * (index as f32 + 0.5);
            push(LaneDirection::Backward, index, lateral);
        }
    }
    lanes
}

fn build_lane_links(document: &StreetDocument, lanes: &[DirectedLane]) -> Vec<LaneLink> {
    let mut links = Vec::new();
    for junction in &document.junctions {
        for turn in &junction.allowed_turns {
            let Some(from_approach) = junction
                .approaches
                .iter()
                .find(|approach| approach.id == turn.from)
            else {
                continue;
            };
            let Some(to_approach) = junction
                .approaches
                .iter()
                .find(|approach| approach.id == turn.to)
            else {
                continue;
            };
            let mut incoming: Vec<&DirectedLane> = lanes
                .iter()
                .filter(|lane| {
                    lane.section_id == from_approach.section_id
                        && lane.approach_port == from_approach.end
                        // A lane cut short by a foot ramp or a flight does not
                        // reach the junction, so it cannot feed a turn.
                        && reaches(lane, from_approach.end)
                })
                .collect();
            let mut outgoing: Vec<&DirectedLane> = lanes
                .iter()
                .filter(|lane| {
                    lane.section_id == to_approach.section_id
                        && lane.depart_port == to_approach.end
                        && reaches(lane, to_approach.end)
                })
                .collect();
            // Rightmost lane first, so a right-hand-traffic junction keeps its
            // movements ordered instead of crossing itself.
            incoming.sort_by(|a, b| {
                (a.lateral_m * a.direction.right_sign())
                    .total_cmp(&(b.lateral_m * b.direction.right_sign()))
                    .then(a.id.cmp(&b.id))
            });
            outgoing.sort_by(|a, b| {
                (a.lateral_m * a.direction.right_sign())
                    .total_cmp(&(b.lateral_m * b.direction.right_sign()))
                    .then(a.id.cmp(&b.id))
            });
            for (from, to) in incoming.iter().zip(outgoing.iter()) {
                links.push(LaneLink {
                    junction_id: junction.id.clone(),
                    from_lane: from.id.clone(),
                    to_lane: to.id.clone(),
                    from_approach: from_approach.id.clone(),
                    to_approach: to_approach.id.clone(),
                });
            }
        }
    }
    links.sort_by(|a, b| {
        (
            a.junction_id.as_str(),
            a.from_lane.as_str(),
            a.to_lane.as_str(),
        )
            .cmp(&(
                b.junction_id.as_str(),
                b.from_lane.as_str(),
                b.to_lane.as_str(),
            ))
    });
    links
}

/// True when a lane would drive against the document's `oneway`.
pub fn oneway_violation(document: &StreetDocument, lane: &DirectedLane) -> Option<String> {
    let section = document.section(&lane.section_id)?;
    match section.oneway {
        Oneway::Backward if lane.direction == LaneDirection::Forward => Some(format!(
            "{} runs forward on a oneway=-1 section {}",
            lane.id, section.id
        )),
        Oneway::Forward if lane.direction == LaneDirection::Backward => Some(format!(
            "{} runs backward on a oneway=forward section {}",
            lane.id, section.id
        )),
        _ => {
            // A lane cut short by a foot ramp does not start at its declared
            // port on purpose; only a lane that reaches the port is checked.
            if !reaches(lane, lane.depart_port) {
                return None;
            }
            let from = Vec3::from_array(*lane.points.first().unwrap_or(&[0.0; 3]));
            let port = section.port_station(lane.depart_port);
            match section.sample(port) {
                Ok(sample) => {
                    if from.distance(Vec3::from_array(sample.xyz)) > 6.0 {
                        Some(format!(
                            "{} departs {} m from its declared port on {}",
                            lane.id,
                            from.distance(Vec3::from_array(sample.xyz)),
                            section.id
                        ))
                    } else {
                        None
                    }
                }
                Err(_) => None,
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Collision support
// ---------------------------------------------------------------------------

/// Collision triangle soup for the road surfaces.
#[derive(Clone, Debug, Default)]
pub struct SupportMesh {
    pub vertices: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

impl SupportMesh {
    fn from_pieces(pieces: &[SurfacePiece]) -> Self {
        let mut mesh = Self::default();
        for piece in pieces {
            if !matches!(
                piece.class,
                SurfaceClass::Asphalt
                    | SurfaceClass::Gutter
                    | SurfaceClass::Pavement
                    | SurfaceClass::JunctionCap
                    | SurfaceClass::Structure
            ) {
                continue;
            }
            let base = mesh.vertices.len() as u32;
            for vertex in &piece.verts {
                mesh.vertices.push(vertex.pos);
            }
            for index in 1..piece.verts.len().saturating_sub(1) {
                mesh.triangles
                    .push([base, base + index as u32, base + index as u32 + 1]);
            }
        }
        mesh
    }

    pub fn triangles_len(&self) -> usize {
        self.triangles.len()
    }
}

/// XZ-bucketed height query over a triangle soup.
#[derive(Clone, Debug)]
pub struct SurfaceIndex {
    cell_m: f32,
    buckets: HashMap<(i32, i32), Vec<usize>>,
    triangles: Vec<[Vec3; 3]>,
}

impl SurfaceIndex {
    fn from_pieces(pieces: &[SurfacePiece]) -> Self {
        let mut vertices: Vec<Vec3> = Vec::new();
        let mut triangles: Vec<[usize; 3]> = Vec::new();
        for piece in pieces {
            if !matches!(
                piece.class,
                SurfaceClass::Asphalt
                    | SurfaceClass::Gutter
                    | SurfaceClass::Pavement
                    | SurfaceClass::JunctionCap
            ) {
                continue;
            }
            let base = vertices.len();
            for vertex in &piece.verts {
                vertices.push(vertex.position());
            }
            for index in 1..piece.verts.len().saturating_sub(1) {
                triangles.push([base, base + index, base + index + 1]);
            }
        }
        Self::new(&vertices, &triangles)
    }

    pub fn new(vertices: &[Vec3], triangles: &[[usize; 3]]) -> Self {
        let cell_m = 4.0;
        let mut buckets: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        let mut tris = Vec::with_capacity(triangles.len());
        for (index, tri) in triangles.iter().enumerate() {
            let points = [vertices[tri[0]], vertices[tri[1]], vertices[tri[2]]];
            tris.push(points);
            let min_x = points.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
            let max_x = points.iter().map(|p| p.x).fold(f32::NEG_INFINITY, f32::max);
            let min_z = points.iter().map(|p| p.z).fold(f32::INFINITY, f32::min);
            let max_z = points.iter().map(|p| p.z).fold(f32::NEG_INFINITY, f32::max);
            let cx0 = (min_x / cell_m).floor() as i32;
            let cx1 = (max_x / cell_m).floor() as i32;
            let cz0 = (min_z / cell_m).floor() as i32;
            let cz1 = (max_z / cell_m).floor() as i32;
            for cx in cx0..=cx1 {
                for cz in cz0..=cz1 {
                    buckets.entry((cx, cz)).or_default().push(index);
                }
            }
        }
        Self {
            cell_m,
            buckets,
            triangles: tris,
        }
    }

    /// Highest surface height at a plan position, or `None` over a hole.
    pub fn height_at(&self, x: f32, z: f32) -> Option<f32> {
        let cell = (
            (x / self.cell_m).floor() as i32,
            (z / self.cell_m).floor() as i32,
        );
        let point = Vec2::new(x, z);
        let mut best: Option<f32> = None;
        if let Some(bucket) = self.buckets.get(&cell) {
            for index in bucket {
                if let Some(height) = triangle_height(&self.triangles[*index], point) {
                    best = Some(best.map_or(height, |current: f32| current.max(height)));
                }
            }
        }
        best
    }

    /// Surface height closest to `reference`, so a deck above a street cannot
    /// answer for the street.  Used by the contact and patch probes.
    pub fn height_near(&self, x: f32, z: f32, reference: f32) -> Option<f32> {
        let cell = (
            (x / self.cell_m).floor() as i32,
            (z / self.cell_m).floor() as i32,
        );
        let point = Vec2::new(x, z);
        let mut best: Option<f32> = None;
        if let Some(bucket) = self.buckets.get(&cell) {
            for index in bucket {
                if let Some(height) = triangle_height(&self.triangles[*index], point) {
                    best = Some(match best {
                        Some(current) => {
                            if (height - reference).abs() < (current - reference).abs() {
                                height
                            } else {
                                current
                            }
                        }
                        None => height,
                    });
                }
            }
        }
        best
    }

    pub fn triangles_len(&self) -> usize {
        self.triangles.len()
    }

    /// Largest |Δheight| between this surface and `other` over `probes`, plus
    /// the number of probes that found no covering triangle at all.
    pub fn deviation(&self, other: &SurfaceIndex, probes: &[[f32; 3]]) -> (f32, usize) {
        let mut worst = 0.0f32;
        let mut uncovered = 0usize;
        for probe in probes {
            let a = self.height_at(probe[0], probe[2]);
            let b = other.height_at(probe[0], probe[2]);
            match (a, b) {
                (Some(a), Some(b)) => worst = worst.max((a - b).abs()),
                _ => uncovered += 1,
            }
        }
        (worst, uncovered)
    }
}

fn triangle_height(triangle: &[Vec3; 3], point: Vec2) -> Option<f32> {
    let [a, b, c] = *triangle;
    let v0 = Vec2::new(b.x - a.x, b.z - a.z);
    let v1 = Vec2::new(c.x - a.x, c.z - a.z);
    let denom = v0.x * v1.y - v0.y * v1.x;
    if denom.abs() < 1e-9 {
        return None;
    }
    let v2 = Vec2::new(point.x - a.x, point.y - a.z);
    let u = (v2.x * v1.y - v2.y * v1.x) / denom;
    let v = (v0.x * v2.y - v0.y * v2.x) / denom;
    if u < -1e-4 || v < -1e-4 || u + v > 1.0 + 1e-4 {
        return None;
    }
    Some(a.y + (b.y - a.y) * u + (c.y - a.y) * v)
}
// ---------------------------------------------------------------------------
// Assembly
// ---------------------------------------------------------------------------

/// A road movement removed by a reservation (plaza, landmark, tree pit).
#[derive(Clone, Debug)]
pub struct RoadExclusion {
    pub section_id: String,
    pub envelope_surface: String,
    pub purpose: EnvelopePurpose,
    pub centroid_m: [f32; 3],
    pub reason: &'static str,
}

/// One chunk's contiguous ownership of a section.
#[derive(Clone, Debug)]
pub struct ChunkPiece {
    pub chunk: (i32, i32),
    pub section_id: String,
    pub parent: String,
    pub surface_id: String,
    pub layer: i32,
    pub station_span_m: (f32, f32),
}

/// Vertical spread of the approaches' ends above which a junction is a graded
/// crossing rather than one paved plate (metres).
pub const JUNCTION_PLATE_TOLERANCE_M: f32 = 0.50;

/// Spread past which the mouths are not one junction level at all, but a change
/// of level the cap is meant to carry (metres).
pub const JUNCTION_TRIM_SPREAD_M: f32 = 4.00;

/// Depth of cut past which a junction is replacing a real stretch of street
/// rather than clipping a corner (metres).
pub const JUNCTION_GRADE_DEPTH_M: f32 = 2.00;

/// Fraction of a graded junction's cut pulled back towards the port, so the
/// street keeps its own grade through most of the junction.
pub const JUNCTION_GRADE_KEEP: f32 = 0.70;

fn collect_trims(document: &StreetDocument) -> HashMap<String, Vec<(String, TrimPlane)>> {
    let mut out: HashMap<String, Vec<(String, TrimPlane)>> = HashMap::new();
    for junction in &document.junctions {
        // Every approach's mouth first, because a junction's own level is decided
        // by where its mouths are and how high each street is there, not by the
        // node they share.  A junction whose mouths sit at one level is a paved
        // plate; one whose mouths span metres — this hill crosses streets at
        // clearly different levels — cannot be a plate, and a cap laid over it
        // lies up to a metre above the street that was cut (QA measured 0.82 m of
        // that over 11 m of `s:w59146720:1`).  A graded junction keeps every deck
        // to its own port and lets the cap bridge only the short middle, so each
        // street keeps the grade it authored.
        let mut pending: Vec<(&str, &Section, TrimPlane, Vec3, f32, f32)> = Vec::new();
        for approach in &junction.approaches {
            let Some(section) = document.section(&approach.section_id) else {
                continue;
            };
            let station = section.port_station(approach.end);
            let Ok(sample) = section.sample(station) else {
                continue;
            };
            let tangent = Vec3::from_array(sample.tangent);
            let (outward, inward) = match approach.end {
                SectionEnd::End => (tangent, -1.0),
                SectionEnd::Start => (-tangent, 1.0),
            };
            let Some((mut plane, _, _, _)) =
                mouth_plane(junction, Vec3::from_array(sample.xyz), outward)
            else {
                continue;
            };
            // A junction is paved flat ground; a flight is not.  Clipping a
            // flight at the footprint edge deletes every tread and leaves the
            // cap's asphalt ramp in its place — that is exactly the "black ramp"
            // of QA pose 04, where the 八一路 climb starts inside a 12 m junction
            // footprint.  The cut therefore stops at the section's own port,
            // which keeps the mouth (the cap still closes the junction) and keeps
            // the steps.
            if flight_at_port(section, approach.end) {
                plane.point = Vec2::new(sample.xyz[0], sample.xyz[2]);
            }
            let port = Vec3::from_array(sample.xyz);
            pending.push((approach.id.as_str(), section, plane, port, station, inward));
        }
        // Height of each street at its own mouth: the port station walked back
        // by the depth the cut made, so the comparison is between the surfaces
        // that will actually meet, not between the shared node they leave from.
        let mouth_y = |section: &Section,
                       plane: &TrimPlane,
                       port: Vec3,
                       port_station: f32,
                       inward: f32|
         -> Option<f32> {
            let stations = section.stations();
            let depth = Vec2::new(port.x, port.z).distance(plane.point);
            if depth <= 1e-3 {
                return section
                    .sample(port_station)
                    .ok()
                    .map(|sample| sample.xyz[1]);
            }
            let station = (port_station + inward * depth).clamp(stations[0], *stations.last()?);
            section.sample(station).ok().map(|sample| sample.xyz[1])
        };
        let mut low = f32::INFINITY;
        let mut high = f32::NEG_INFINITY;
        for (_, section, plane, port, station, inward) in &pending {
            if let Some(y) = mouth_y(section, plane, *port, *station, *inward) {
                low = low.min(y);
                high = high.max(y);
            }
        }
        // A plate is only wrong while the mouths are close enough that a street
        // could have kept its own grade through the junction.  Where they differ
        // by metres — the 八一路 junctions climb 9 m inside the footprint — the
        // junction really is a change of level, and the trimmed decks plus the
        // cap are the right geometry.  A junction whose cuts are only a metre or
        // two deep has no stretch of street to keep, so it always keeps the plate.
        let mut max_depth = 0.0f32;
        for (_, _, plane, port, _, _) in &pending {
            max_depth = max_depth.max(Vec2::new(port.x, port.z).distance(plane.point));
        }
        let spread = high - low;
        let graded = max_depth > JUNCTION_GRADE_DEPTH_M
            && spread > JUNCTION_PLATE_TOLERANCE_M
            && spread <= JUNCTION_TRIM_SPREAD_M;
        for (approach_id, section, mut plane, _, _, _) in pending {
            if graded {
                // The deck stays; only the cap's mouth moves.  See
                // `TrimPlane::keep_deck`: the street keeps the grade it authored
                // across the junction and the cap closes the junction under it.
                plane.keep_deck = true;
            }
            out.entry(section.id.clone())
                .or_default()
                .push((approach_id.to_string(), plane));
        }
    }
    // The 嘉陵江滨江路 steep-alley flight (metamap lanes 347/348, river datum
    // [412.49,22.0,134.27] -> [402.45,6.26,133.49], 156 %) climbs into the
    // north-west corner of the elevated deck `s:w831047009:0`.  That deck was
    // compiled flat to its end station at [412.39,140.58], so its corner lay
    // flat across the stair head and the QA stair pose camera at
    // [414.3,23.7,136.1] saw nothing but that slab.  The deck now ends at the
    // embankment shoulder x=414: the authored abutment blocks
    // (`geography_cq::steep_alley_stairs`) carry the road end at deck level,
    // the stair notch opens off the shoulder's west face, and the deck keeps
    // its grade east of the shoulder — so the flight is the topmost surface
    // along the alley.
    if document.section("s:w831047009:0").is_some() {
        out.entry("s:w831047009:0".to_string()).or_default().push((
            "alley-stair-shoulder".to_string(),
            TrimPlane {
                point: Vec2::new(414.0, 134.0),
                normal: Vec2::new(1.0, 0.0),
                keep_deck: false,
            },
        ));
    }
    out
}

/// Does the section start (or end) with a flight?
fn flight_at_port(section: &Section, end: SectionEnd) -> bool {
    let spans = section.grade_spans();
    match end {
        SectionEnd::Start => spans.first(),
        SectionEnd::End => spans.last(),
    }
    .is_some_and(|span| span.class == GradeClass::Stairs)
}

fn point_in_ring(ring: &[[f32; 2]], point: Vec2) -> bool {
    if ring.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut previous = Vec2::from_array(ring[ring.len() - 1]);
    for vertex in ring {
        let current = Vec2::from_array(*vertex);
        if (current.y > point.y) != (previous.y > point.y) {
            let dx = previous.x - current.x;
            let dy = previous.y - current.y;
            let x = current.x + dx * (point.y - current.y) / dy;
            if point.x < x {
                inside = !inside;
            }
        }
        previous = current;
    }
    inside
}

struct SectionAssembly {
    surfaces: SectionSurfaces,
    pieces: Vec<SurfacePiece>,
    untrimmed: usize,
}

fn assemble(
    document: &StreetDocument,
    tuning: &RoadTuning,
    trims: &HashMap<String, Vec<(String, TrimPlane)>>,
    plazas: &[&WorldEnvelope],
    exclusions: &mut Vec<RoadExclusion>,
) -> Result<Vec<SectionAssembly>, ContractError> {
    let mut sections: Vec<&Section> = document.sections.iter().collect();
    sections.sort_by(|a, b| a.id.cmp(&b.id));
    let mut out = Vec::with_capacity(sections.len());
    for section in sections {
        // v0.2.13: a section whose access was withdrawn is not part of the
        // visible street network (the CBD's underground ways). It keeps its
        // document identity but emits no carriageway, kerb, cap or support.
        if section.access.is_empty() {
            continue;
        }
        let surfaces = build_section(section, tuning)?;
        let planes = trims.get(&section.id);
        let mut pieces = Vec::with_capacity(surfaces.pieces.len());
        for piece in &surfaces.pieces {
            let mut polygon = piece.verts.clone();
            if let Some(planes) = planes {
                for (_, plane) in planes {
                    if plane.keep_deck {
                        continue;
                    }
                    polygon = clip_polygon(&polygon, *plane, true);
                    if polygon.len() < 3 {
                        break;
                    }
                }
            }
            if polygon.len() < 3 {
                continue;
            }
            let trimmed = SurfacePiece {
                verts: polygon,
                class: piece.class,
                span: piece.span,
                hint: piece.hint,
            };
            if matches!(trimmed.class, SurfaceClass::Asphalt | SurfaceClass::Gutter) {
                let centroid = trimmed.centroid();
                if let Some(plaza) = plazas.iter().find(|plaza| {
                    centroid.y >= plaza.y_min_m - 0.05
                        && centroid.y <= plaza.y_max_m + 0.05
                        && point_in_ring(&plaza.polygon_xz, Vec2::new(centroid.x, centroid.z))
                }) {
                    exclusions.push(RoadExclusion {
                        section_id: section.id.clone(),
                        envelope_surface: plaza.surface_id.clone(),
                        purpose: plaza.purpose,
                        centroid_m: centroid.to_array(),
                        reason: "carriageway would cross a reserved pedestrian plaza",
                    });
                    continue;
                }
            }
            pieces.push(trimmed);
        }
        let untrimmed = surfaces.pieces.len();
        out.push(SectionAssembly {
            surfaces,
            pieces,
            untrimmed,
        });
    }
    Ok(out)
}

/// Mouth endpoints of one trimmed approach: the two outer seam vertices.
fn mouth_endpoints(pieces: &[SurfacePiece], plane: TrimPlane) -> Option<([f32; 3], [f32; 3])> {
    let along = Vec2::new(-plane.normal.y, plane.normal.x);
    let mut best: Option<(f32, Vec3, f32, Vec3)> = None;
    for piece in pieces {
        if !matches!(
            piece.class,
            SurfaceClass::Asphalt | SurfaceClass::Gutter | SurfaceClass::Pavement
        ) {
            continue;
        }
        for vertex in &piece.verts {
            let point = Vec2::new(vertex.pos[0], vertex.pos[2]);
            if plane.signed_distance(point).abs() > 2e-3 {
                continue;
            }
            let projection = point.dot(along);
            let position = Vec3::from_array(vertex.pos);
            best = match best {
                None => Some((projection, position, projection, position)),
                Some((low, low_p, high, high_p)) => Some((
                    low.min(projection),
                    if projection < low { position } else { low_p },
                    high.max(projection),
                    if projection > high { position } else { high_p },
                )),
            };
        }
    }
    best.map(|(_, low, _, high)| (low.to_array(), high.to_array()))
}

// ---------------------------------------------------------------------------
// Network
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct RoadStats {
    pub sections: usize,
    pub spans: usize,
    pub stations: usize,
    pub asphalt_tris: usize,
    pub gutter_tris: usize,
    pub pavement_tris: usize,
    pub curb_tris: usize,
    pub patch_tris: usize,
    pub cap_tris: usize,
    pub support_tris: usize,
    pub support_exact: bool,
    /// Deviation of the published support from the render surface.
    pub support_deviation_m: f32,
    /// Holes in the published support.
    pub support_uncovered_probes: usize,
    /// Deviation the rejected coarse candidate would have introduced.
    pub support_candidate_deviation_m: f32,
    pub support_candidate_uncovered: usize,
    /// Elevated sections that received fascia, soffit, parapet and piers.
    pub deck_sections: usize,
    /// Deck spans covered by the structure.
    pub deck_spans: usize,
    /// Deck spans with a pier within half a pier spacing.
    pub deck_spans_supported: usize,
    /// Piers built to the ground under the decks.
    pub deck_piers: usize,
    /// At-grade road edge walls that close a drop to the field.
    pub deck_retaining_walls: usize,
    /// Triangles of fascia/soffit/parapet/pier geometry.
    pub deck_structure_tris: usize,
    pub max_step_m: f32,
    pub max_chord_error_m: f32,
    pub bevels: usize,
    /// Tactile paving pads emitted at crossings / junction mouths.
    pub tactile_pads: usize,
    /// Brick edging band triangles.
    pub brick_tris: usize,
    /// Gully drain grates and manhole covers emitted.
    pub drains: usize,
    /// Kerb stone joint seam bands emitted.
    pub kerb_joints: usize,
    /// Treads emitted by the stair builder on foot sections above the drive
    /// grade: a stair street is steps, not an asphalt slope.
    pub stairs: usize,
    pub lanes: usize,
    pub lane_links: usize,
    pub exclusions: usize,
    pub chunk_pieces: usize,
}

/// Everything R hands to C, built from one validated document.
#[derive(Clone)]
pub struct RoadNetwork {
    pub asphalt: CpuMesh,
    pub gutters: CpuMesh,
    pub pavement: CpuMesh,
    pub curb: CpuMesh,
    pub patches: CpuMesh,
    pub caps: CpuMesh,
    /// Fascia, soffit, parapet and pier geometry of every elevated deck.
    pub structure: CpuMesh,
    /// Yellow tactile paving pads at crossings and junction mouths.
    pub tactile: CpuMesh,
    /// Brick edging band along the footway behind the kerb.
    pub brick: CpuMesh,
    /// Gully drain grates and manhole covers.
    pub drains: CpuMesh,
    /// Dark seam bands at kerb stone joints.
    pub kerb_joints: CpuMesh,
    pub support: SupportMesh,
    pub lanes: Vec<DirectedLane>,
    pub lane_links: Vec<LaneLink>,
    pub junctions: Vec<JunctionCap>,
    pub ownership: Vec<ChunkPiece>,
    pub exclusions: Vec<RoadExclusion>,
    pub stats: RoadStats,
}

/// Material slot a batch resolves to.  C maps these onto the CQ material table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoadMaterial {
    Asphalt,
    AsphaltPatch,
    Pavement,
    Curb,
    /// Deck structure: the same stone family as the kerb.
    Structure,
    /// Yellow tactile warning strip at crossings and junction mouths.
    Tactile,
    /// Brick edging band on the footway behind the kerb.
    Brick,
    /// Cast-iron drain grates and manhole covers.
    Drain,
    /// Dark mortar seam bands at kerb stone joints.
    Joint,
}

/// One draw submission of the road bundle.
pub struct RoadDraw<'a> {
    pub label: &'static str,
    pub mesh: &'a CpuMesh,
    pub material: RoadMaterial,
}

impl RoadNetwork {
    /// Draw list in a stable order, empty meshes omitted.
    pub fn draws(&self) -> Vec<RoadDraw<'_>> {
        let mut out = Vec::new();
        for (label, mesh, material) in [
            ("cq_roads_asphalt", &self.asphalt, RoadMaterial::Asphalt),
            ("cq_roads_caps", &self.caps, RoadMaterial::Asphalt),
            ("cq_roads_gutters", &self.gutters, RoadMaterial::Asphalt),
            (
                "cq_roads_patches",
                &self.patches,
                RoadMaterial::AsphaltPatch,
            ),
            ("cq_roads_pavement", &self.pavement, RoadMaterial::Pavement),
            ("cq_roads_curb", &self.curb, RoadMaterial::Curb),
            (
                "cq_roads_structure",
                &self.structure,
                RoadMaterial::Structure,
            ),
            ("cq_roads_tactile", &self.tactile, RoadMaterial::Tactile),
            ("cq_roads_brick_band", &self.brick, RoadMaterial::Brick),
            ("cq_roads_drains", &self.drains, RoadMaterial::Drain),
            (
                "cq_roads_kerb_joints",
                &self.kerb_joints,
                RoadMaterial::Joint,
            ),
        ] {
            if !mesh.indices.is_empty() {
                out.push(RoadDraw {
                    label,
                    mesh,
                    material,
                });
            }
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Elevated deck structure
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
struct DeckStructureStats {
    sections: usize,
    spans: usize,
    spans_supported: usize,
    piers: usize,
    /// Ground-road edge walls that close a drop from the pavement to the field.
    retaining_walls: usize,
    tris: usize,
}

/// Appends one structure quad to the render mesh and the support pieces.
fn push_structure_quad(
    mesh: &mut MeshBuilder,
    pieces: &mut Vec<SurfacePiece>,
    corners: [Vec3; 4],
    hint: Vec3,
    span: usize,
) {
    let verts: Vec<SurfaceVertex> = corners
        .iter()
        .map(|point| {
            SurfaceVertex::new(
                *point,
                hint,
                Vec2::new((point.x + point.z) / CURB_TILE_M, point.y / CURB_TILE_M),
            )
        })
        .collect();
    mesh.push(&verts, Some(hint));
    pieces.push(SurfacePiece {
        verts,
        class: SurfaceClass::Structure,
        span,
        hint: Some(hint),
    });
}

/// A box from `base` down to `ground`, used for the piers.
fn push_structure_box(
    mesh: &mut MeshBuilder,
    pieces: &mut Vec<SurfacePiece>,
    centre: Vec3,
    along: Vec3,
    across: Vec3,
    half_along: f32,
    half_across: f32,
    top: f32,
    bottom: f32,
    span: usize,
) {
    let corner = |sa: f32, sc: f32, y: f32| {
        Vec3::new(
            centre.x + along.x * sa * half_along + across.x * sc * half_across,
            y,
            centre.z + along.z * sa * half_along + across.z * sc * half_across,
        )
    };
    let quad = |a: Vec3,
                b: Vec3,
                c: Vec3,
                d: Vec3,
                normal: Vec3,
                span: usize,
                mesh: &mut MeshBuilder,
                pieces: &mut Vec<SurfacePiece>| {
        push_structure_quad(mesh, pieces, [a, b, c, d], normal, span);
    };
    // Four faces; the top is under the soffit and the bottom is in the ground.
    quad(
        corner(-1.0, -1.0, top),
        corner(1.0, -1.0, top),
        corner(1.0, -1.0, bottom),
        corner(-1.0, -1.0, bottom),
        -across,
        span,
        mesh,
        pieces,
    );
    quad(
        corner(1.0, 1.0, top),
        corner(-1.0, 1.0, top),
        corner(-1.0, 1.0, bottom),
        corner(1.0, 1.0, bottom),
        across,
        span,
        mesh,
        pieces,
    );
    quad(
        corner(1.0, -1.0, top),
        corner(1.0, 1.0, top),
        corner(1.0, 1.0, bottom),
        corner(1.0, -1.0, bottom),
        along,
        span,
        mesh,
        pieces,
    );
    quad(
        corner(-1.0, 1.0, top),
        corner(-1.0, -1.0, top),
        corner(-1.0, -1.0, bottom),
        corner(-1.0, 1.0, bottom),
        -along,
        span,
        mesh,
        pieces,
    );
    quad(
        corner(-1.0, -1.0, bottom),
        corner(1.0, -1.0, bottom),
        corner(1.0, 1.0, bottom),
        corner(-1.0, 1.0, bottom),
        Vec3::NEG_Y,
        span,
        mesh,
        pieces,
    );
}

/// How far above the ground a section has to sit before it counts as a deck (m).
pub const DECK_MIN_CLEARANCE_M: f32 = 1.5;
/// Minimum drop from a pavement edge to the field before a retaining wall (m).
pub const RETAINING_MIN_DROP_M: f32 = 0.35;

/// Fascia beam, underside soffit, parapet and piers for every elevated deck.
///
/// A deck is any section whose deck sits more than [`DECK_MIN_CLEARANCE_M`]
/// above the ground the field reads under it; the OSM `layer` sign is not a
/// reliable "above" (the stacked 沧白路 crossing carries its upper deck as
/// layer `-4`), which is why the test is geometric.  The beam closes the deck
/// edge down to the soffit, the parapet closes the outer edge up, and a pier
/// every [`DECK_PIER_SPACING_M`] reaches the ground under the span so no deck
/// vertex floats.
fn build_deck_structure(
    document: &StreetDocument,
    render: &[SectionAssembly],
    tuning: &RoadTuning,
    ground: &dyn Fn(f32, f32) -> f32,
) -> (MeshBuilder, Vec<SurfacePiece>, DeckStructureStats) {
    let mut mesh = MeshBuilder::new();
    let mut pieces: Vec<SurfacePiece> = Vec::new();
    let mut stats = DeckStructureStats::default();
    for assembly in render {
        let surfaces = &assembly.surfaces;
        let Some(section) = document.section(&surfaces.id) else {
            continue;
        };
        let stations = &surfaces.plan.stations;
        if stations.len() < 2 {
            continue;
        }
        let half = corridor_half_m(section, tuning);
        let rise = pavement_edge_rise_m(section);
        // Authored embankment shoulder (see `collect_trims`): the deck ends at
        // x=414, so its beam structure must end there too instead of hanging
        // soffit, parapet and piers over the stair notch.
        let shoulder_cut = (surfaces.id == "s:w831047009:0").then_some(414.0f32);
        let start = *stations.first().expect("checked above");
        let end = *stations.last().expect("checked above");
        let Ok(midpoint) = section.sample((start + end) * 0.5) else {
            continue;
        };
        if midpoint.xyz[1] + rise <= ground(midpoint.xyz[0], midpoint.xyz[2]) + DECK_MIN_CLEARANCE_M
        {
            continue;
        }
        // Pier stations: the two ends plus every spacing, so the first and last
        // span are carried even when a short deck fits no full interval.
        let mut pier_stations: Vec<f32> = Vec::new();
        let count = ((end - start) / DECK_PIER_SPACING_M).floor().max(0.0) as usize;
        for index in 0..=count {
            pier_stations.push(start + index as f32 * DECK_PIER_SPACING_M);
        }
        if end - *pier_stations.last().expect("at least the start") > DECK_PIER_SPACING_M * 0.5 {
            pier_stations.push(end);
        }
        stats.sections += 1;
        stats.piers += pier_stations.len() * 2;

        for span in 0..stations.len() - 1 {
            let (s0, s1) = (stations[span], stations[span + 1]);
            let (Ok(a), Ok(b)) = (section.sample(s0), section.sample(s1)) else {
                continue;
            };
            let (pa, pb) = (Vec3::from_array(a.xyz), Vec3::from_array(b.xyz));
            let (na, nb) = (Vec3::from_array(a.side), Vec3::from_array(b.side));
            let deck_a = pa.y + rise;
            let deck_b = pb.y + rise;
            let soffit_a = deck_a - DECK_STRUCTURE_DEPTH_M;
            let soffit_b = deck_b - DECK_STRUCTURE_DEPTH_M;
            let at = |point: Vec3, normal: Vec3, lateral: f32, y: f32| {
                Vec3::new(
                    point.x + normal.x * lateral,
                    y,
                    point.z + normal.z * lateral,
                )
            };
            let left_a = at(pa, na, half, 0.0);
            let left_b = at(pb, nb, half, 0.0);
            let right_a = at(pa, na, -half, 0.0);
            let right_b = at(pb, nb, -half, 0.0);
            let lift = |point: Vec3, y: f32| Vec3::new(point.x, y, point.z);
            let left_out = Vec3::new(na.x, 0.0, na.z).normalize_or_zero();
            let right_out = -left_out;
            let parapet = DECK_PARAPET_HEIGHT_M;
            let thick = DECK_PARAPET_THICKNESS_M;
            // Clip a structure quad against the authored embankment shoulder
            // (x >= cut) so no soffit, fascia or parapet overhangs the stair
            // notch west of it. Triangles keep their last corner twice.
            let shoulder_clip = |corners: [Vec3; 4]| -> Option<[Vec3; 4]> {
                let Some(cut) = shoulder_cut else {
                    return Some(corners);
                };
                if corners.iter().all(|corner| corner.x < cut) {
                    return None;
                }
                if corners.iter().all(|corner| corner.x >= cut) {
                    return Some(corners);
                }
                let mut out: Vec<Vec3> = Vec::new();
                for index in 0..4 {
                    let cur = corners[index];
                    let next = corners[(index + 1) % 4];
                    if cur.x >= cut {
                        out.push(cur);
                    }
                    if (cur.x >= cut) != (next.x >= cut) {
                        let t = (cut - cur.x) / (next.x - cur.x);
                        out.push(cur.lerp(next, t));
                    }
                }
                let third = out.len() >= 3;
                out.resize(4, *out.last().unwrap_or(&corners[0]));
                third.then(|| [out[0], out[1], out[2], *out.get(3).unwrap_or(&out[2])])
            };

            // Underside soffit.
            if let Some(corners) = shoulder_clip([
                lift(left_a, soffit_a),
                lift(left_b, soffit_b),
                lift(right_b, soffit_b),
                lift(right_a, soffit_a),
            ]) {
                push_structure_quad(&mut mesh, &mut pieces, corners, Vec3::NEG_Y, span);
            }
            // Fascia beam down each edge.
            if let Some(corners) = shoulder_clip([
                lift(left_a, deck_a),
                lift(left_b, deck_b),
                lift(left_b, soffit_b),
                lift(left_a, soffit_a),
            ]) {
                push_structure_quad(&mut mesh, &mut pieces, corners, left_out, span);
            }
            if let Some(corners) = shoulder_clip([
                lift(right_a, deck_a),
                lift(right_b, deck_b),
                lift(right_b, soffit_b),
                lift(right_a, soffit_a),
            ]) {
                push_structure_quad(&mut mesh, &mut pieces, corners, right_out, span);
            }
            // Parapet: outer face, inner face and cap, both sides.
            for (base_a, base_b, outward, inward) in [
                (left_a, left_b, left_out, -left_out),
                (right_a, right_b, right_out, -right_out),
            ] {
                let outer_a = base_a;
                let outer_b = base_b;
                let inner_a = lift(
                    Vec3::new(
                        base_a.x - outward.x * thick,
                        0.0,
                        base_a.z - outward.z * thick,
                    ),
                    0.0,
                );
                let inner_b = lift(
                    Vec3::new(
                        base_b.x - outward.x * thick,
                        0.0,
                        base_b.z - outward.z * thick,
                    ),
                    0.0,
                );
                let peak_a = deck_a + parapet;
                let peak_b = deck_b + parapet;
                if let Some(corners) = shoulder_clip([
                    lift(outer_a, deck_a),
                    lift(outer_b, deck_b),
                    lift(outer_b, peak_b),
                    lift(outer_a, peak_a),
                ]) {
                    push_structure_quad(&mut mesh, &mut pieces, corners, outward, span);
                }
                if let Some(corners) = shoulder_clip([
                    lift(inner_a, peak_a),
                    lift(inner_b, peak_b),
                    lift(inner_b, deck_b),
                    lift(inner_a, deck_a),
                ]) {
                    push_structure_quad(&mut mesh, &mut pieces, corners, inward, span);
                }
                if let Some(corners) = shoulder_clip([
                    lift(outer_a, peak_a),
                    lift(outer_b, peak_b),
                    lift(inner_b, peak_b),
                    lift(inner_a, peak_a),
                ]) {
                    push_structure_quad(&mut mesh, &mut pieces, corners, Vec3::Y, span);
                }
            }
            stats.spans += 1;
            if pier_stations
                .iter()
                .any(|pier| (pier - s0).abs() <= DECK_PIER_SPACING_M * 0.5)
            {
                stats.spans_supported += 1;
            }
        }

        // End caps close the beam at both portals.
        for station in [start, end] {
            let Ok(sample) = section.sample(station) else {
                continue;
            };
            if shoulder_cut.is_some_and(|cut| sample.xyz[0] < cut) {
                continue;
            }
            let point = Vec3::from_array(sample.xyz);
            let normal = Vec3::from_array(sample.side);
            let deck = point.y + rise;
            let left = Vec3::new(
                point.x + normal.x * half,
                deck - DECK_STRUCTURE_DEPTH_M,
                point.z + normal.z * half,
            );
            let right = Vec3::new(
                point.x - normal.x * half,
                deck - DECK_STRUCTURE_DEPTH_M,
                point.z - normal.z * half,
            );
            let toward = if (station - start).abs() < 0.01 {
                -Vec3::new(sample.tangent[0], 0.0, sample.tangent[2]).normalize_or_zero()
            } else {
                Vec3::new(sample.tangent[0], 0.0, sample.tangent[2]).normalize_or_zero()
            };
            push_structure_quad(
                &mut mesh,
                &mut pieces,
                [
                    Vec3::new(left.x, deck, left.z),
                    Vec3::new(right.x, deck, right.z),
                    right,
                    left,
                ],
                toward,
                0,
            );
        }

        // Piers to the ground under the deck.
        for station in &pier_stations {
            let Ok(sample) = section.sample(*station) else {
                continue;
            };
            if shoulder_cut.is_some_and(|cut| sample.xyz[0] < cut) {
                continue;
            }
            let point = Vec3::from_array(sample.xyz);
            let normal = Vec3::from_array(sample.side);
            let along = Vec3::new(sample.tangent[0], 0.0, sample.tangent[2]).normalize_or_zero();
            let deck = point.y + rise;
            let top = deck - DECK_STRUCTURE_DEPTH_M;
            for lateral in [half * 0.5, -half * 0.5] {
                let centre = Vec3::new(
                    point.x + normal.x * lateral,
                    0.0,
                    point.z + normal.z * lateral,
                );
                let foot = ground(centre.x, centre.z) - DECK_PIER_EMBED_M;
                if top <= foot + 0.2 {
                    continue;
                }
                push_structure_box(
                    &mut mesh,
                    &mut pieces,
                    centre,
                    along,
                    Vec3::new(normal.x, 0.0, normal.z),
                    DECK_PIER_WIDTH_M * 0.5,
                    DECK_PIER_WIDTH_M * 0.5,
                    top,
                    foot,
                    0,
                );
            }
        }
    }
    stats.tris = mesh.triangles();
    (mesh, pieces, stats)
}

fn point_in_poly_xz(pt: Vec2, ring: &[[f32; 2]]) -> bool {
    if ring.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = ring.len() - 1;
    for i in 0..ring.len() {
        let xi = ring[i][0];
        let zi = ring[i][1];
        let xj = ring[j][0];
        let zj = ring[j][1];
        let intersects = ((zi > pt.y) != (zj > pt.y))
            && (pt.x
                < (xj - xi) * (pt.y - zi) / ((zj - zi).abs().max(1e-6) * (zj - zi).signum()) + xi);
        if intersects {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Retaining walls under ground roads that sit on an embankment.
///
/// A ground-level section whose pavement edge stands more than
/// [`RETAINING_MIN_DROP_M`] above the field just outside it would otherwise show
/// its pavement ribbon with nothing beneath.  The wall runs from the edge down to
/// the field, so every abutment of a road on the Chongqing banks is closed.
///
/// Segments inside a junction's trim plane or footprint are skipped so retaining
/// walls never slice across an intersection mouth and block cross traffic.
fn build_ground_retaining(
    document: &StreetDocument,
    render: &[SectionAssembly],
    trims: &HashMap<String, Vec<(String, TrimPlane)>>,
    tuning: &RoadTuning,
    ground: &dyn Fn(f32, f32) -> f32,
    mesh: &mut MeshBuilder,
    pieces: &mut Vec<SurfacePiece>,
    stats: &mut DeckStructureStats,
) {
    let junc_footprints: Vec<(Vec2, f32, &[[f32; 2]])> = document
        .junctions
        .iter()
        .filter(|j| j.footprint_xz.len() >= 3)
        .map(|j| {
            let mut sum = Vec2::ZERO;
            for p in &j.footprint_xz {
                sum += Vec2::new(p[0], p[1]);
            }
            let c = sum / j.footprint_xz.len() as f32;
            let mut max_r2 = 0.0f32;
            for p in &j.footprint_xz {
                max_r2 = max_r2.max(c.distance_squared(Vec2::new(p[0], p[1])));
            }
            (c, max_r2.sqrt() + 2.5, j.footprint_xz.as_slice())
        })
        .collect();

    for assembly in render {
        let surfaces = &assembly.surfaces;
        let Some(section) = document.section(&surfaces.id) else {
            continue;
        };
        let stations = &surfaces.plan.stations;
        if stations.len() < 2 {
            continue;
        }
        let sec_trims = trims.get(&surfaces.id);
        let half = corridor_half_m(section, tuning);
        let rise = pavement_edge_rise_m(section);
        let start = *stations.first().expect("checked above");
        let end = *stations.last().expect("checked above");
        let Ok(midpoint) = section.sample((start + end) * 0.5) else {
            continue;
        };
        // Elevated decks get fascia and piers; only the at-grade roads need a
        // retaining wall against the field.
        if midpoint.xyz[1] + rise > ground(midpoint.xyz[0], midpoint.xyz[2]) + DECK_MIN_CLEARANCE_M
        {
            continue;
        }
        for span in 0..stations.len() - 1 {
            let (Ok(a), Ok(b)) = (
                section.sample(stations[span]),
                section.sample(stations[span + 1]),
            ) else {
                continue;
            };
            let (pa, pb) = (Vec3::from_array(a.xyz), Vec3::from_array(b.xyz));
            let (na, nb) = (Vec3::from_array(a.side), Vec3::from_array(b.side));
            for lateral in [half, -half] {
                let ea = Vec3::new(
                    pa.x + na.x * lateral,
                    pa.y + rise - 0.02,
                    pa.z + na.z * lateral,
                );
                let eb = Vec3::new(
                    pb.x + nb.x * lateral,
                    pb.y + rise - 0.02,
                    pb.z + nb.z * lateral,
                );
                let ea_xz = Vec2::new(ea.x, ea.z);
                let eb_xz = Vec2::new(eb.x, eb.z);
                let mid_xz = (ea_xz + eb_xz) * 0.5;
                if let Some(planes) = sec_trims
                    && planes.iter().any(|(_, plane)| {
                        plane.signed_distance(ea_xz) < 1.5
                            || plane.signed_distance(eb_xz) < 1.5
                            || plane.signed_distance(mid_xz) < 1.5
                    })
                {
                    continue;
                }
                if junc_footprints.iter().any(|(c, r, ring)| {
                    (mid_xz.distance_squared(*c) <= r * r && point_in_poly_xz(mid_xz, ring))
                        || (ea_xz.distance_squared(*c) <= r * r && point_in_poly_xz(ea_xz, ring))
                        || (eb_xz.distance_squared(*c) <= r * r && point_in_poly_xz(eb_xz, ring))
                }) {
                    continue;
                }
                let fa = ground(ea.x, ea.z) - DECK_PIER_EMBED_M;
                let fb = ground(eb.x, eb.z) - DECK_PIER_EMBED_M;
                if ea.y - fa < RETAINING_MIN_DROP_M && eb.y - fb < RETAINING_MIN_DROP_M {
                    continue;
                }
                let outward = if lateral > 0.0 {
                    Vec3::new(na.x, 0.0, na.z).normalize_or_zero()
                } else {
                    -Vec3::new(na.x, 0.0, na.z).normalize_or_zero()
                };
                push_structure_quad(
                    mesh,
                    pieces,
                    [ea, eb, Vec3::new(eb.x, fb, eb.z), Vec3::new(ea.x, fa, ea.z)],
                    outward,
                    span,
                );
                stats.retaining_walls += 1;
            }
        }
    }
}

/// The whole R pipeline for one document.
pub fn build_network(
    document: &StreetDocument,
    tuning: &RoadTuning,
) -> Result<RoadNetwork, ContractError> {
    build_network_with_ground(document, tuning, &|x, z| {
        super::geography_cq::terrain_y(x, z)
    })
}

/// Same as [`build_network`], with the ground under an elevated deck supplied by
/// the caller.
///
/// Piers reach this ground so no deck floats; tests pass a fixed closure instead
/// of the slice height field.
pub fn build_network_with_ground(
    document: &StreetDocument,
    tuning: &RoadTuning,
    ground: &dyn Fn(f32, f32) -> f32,
) -> Result<RoadNetwork, ContractError> {
    let mut trims = collect_trims(document);
    // A withdrawn (underground) way must not cut a notch into the surface
    // streets it used to join.
    let withdrawn: std::collections::HashSet<&str> = document
        .sections
        .iter()
        .filter(|section| section.access.is_empty())
        .map(|section| section.id.as_str())
        .collect();
    if !withdrawn.is_empty() {
        trims.retain(|id, _| !withdrawn.contains(id.as_str()));
        for planes in trims.values_mut() {
            planes.retain(|(partner, _)| !withdrawn.contains(partner.as_str()));
        }
    }
    let plazas: Vec<&WorldEnvelope> = document
        .envelopes
        .iter()
        .filter(|envelope| envelope.purpose == EnvelopePurpose::Plaza)
        .collect();
    let mut exclusions = Vec::new();
    let render = assemble(document, tuning, &trims, &plazas, &mut exclusions)?;
    let support_tuning = RoadTuning {
        decimate_chord_m: PHYSICS_TOLERANCE_M * 0.5,
        ..*tuning
    };
    let mut ignored = Vec::new();
    let coarse = assemble(document, &support_tuning, &trims, &plazas, &mut ignored)?;

    // Junction caps: one per junction, built from the trimmed mouths.
    let (mut caps, cap_pieces) = junction_caps(document, &render, &trims, tuning);

    /// Emit the batches.
    let mut asphalt_ = MeshBuilder::new();
    let mut gutters = MeshBuilder::new();
    let mut pavement = MeshBuilder::new();
    let mut curb = MeshBuilder::new();
    let mut patches = MeshBuilder::new();
    let mut cap_mesh = MeshBuilder::new();
    let mut tactile_mesh = MeshBuilder::new();
    let mut brick_mesh = MeshBuilder::new();
    let mut drain_mesh = MeshBuilder::new();
    let mut kerb_joint_mesh = MeshBuilder::new();
    let mut bevels = 0usize;
    let mut render_surface_pieces: Vec<SurfacePiece> = Vec::new();
    for assembly in &render {
        bevels += assembly.surfaces.bevels;
        for piece in &assembly.pieces {
            emit(
                &mut asphalt_,
                &mut gutters,
                &mut pavement,
                &mut curb,
                &mut patches,
                piece,
            );
            render_surface_pieces.push(piece.clone());
        }
    }
    // Micro-geometry is decoration on top of the deck: it never enters the
    // support pieces, so collision/height parity is unchanged.
    let mut micro = RoadStats::default();
    for assembly in &render {
        let Some(section) = document.section(&assembly.surfaces.id) else {
            continue;
        };
        micro.kerb_joints +=
            emit_kerb_joints(section, &assembly.surfaces, tuning, &mut kerb_joint_mesh);
        micro.brick_tris += emit_brick_band(section, &assembly.surfaces, tuning, &mut brick_mesh);
        micro.tactile_pads += emit_tactile_pads(
            document,
            section,
            &assembly.surfaces,
            tuning,
            &mut tactile_mesh,
        );
        micro.drains += emit_drains(section, &assembly.surfaces, tuning, &mut drain_mesh);
    }
    for piece in &cap_pieces {
        cap_mesh.push(&piece.verts, piece.hint);
    }
    for piece in &cap_pieces {
        render_surface_pieces.push(piece.clone());
    }

    // Elevated decks: fascia, soffit, parapet and piers to the ground.
    let (mut structure_mesh, mut structure_pieces, mut deck_stats) =
        build_deck_structure(document, &render, tuning, ground);
    // At-grade roads on a bank: retaining walls down to the field.
    build_ground_retaining(
        document,
        &render,
        &trims,
        tuning,
        ground,
        &mut structure_mesh,
        &mut structure_pieces,
        &mut deck_stats,
    );
    deck_stats.tris = structure_mesh.triangles();

    // Support: the coarse grid is only accepted when it is verifiably close.
    let render_index = SurfaceIndex::from_pieces(&render_surface_pieces);
    let probes: Vec<[f32; 3]> = render_surface_pieces
        .iter()
        .flat_map(|piece| piece.verts.iter().map(|vertex| vertex.pos))
        .collect();
    let mut coarse_pieces: Vec<SurfacePiece> = Vec::new();
    for assembly in &coarse {
        coarse_pieces.extend(assembly.pieces.iter().cloned());
    }
    coarse_pieces.extend(cap_pieces.iter().cloned());
    coarse_pieces.extend(structure_pieces.iter().cloned());
    let coarse_index = SurfaceIndex::from_pieces(&coarse_pieces);
    let (candidate_deviation, candidate_uncovered) = render_index.deviation(&coarse_index, &probes);
    let (support, support_exact, support_deviation) =
        if candidate_uncovered == 0 && candidate_deviation <= PHYSICS_TOLERANCE_M {
            (
                SupportMesh::from_pieces(&coarse_pieces),
                false,
                candidate_deviation,
            )
        } else {
            // The simplification is rejected: publish the exact surface instead.
            let mut exact = render_surface_pieces.clone();
            exact.extend(structure_pieces.iter().cloned());
            (SupportMesh::from_pieces(&exact), true, 0.0)
        };

    // Lanes and legal junction movements.
    let mut lanes = Vec::new();
    for assembly in &render {
        if let Some(section) = document.section(&assembly.surfaces.id) {
            lanes.extend(section_lanes(section, &assembly.surfaces));
        }
    }
    lanes.sort_by(|a, b| a.id.cmp(&b.id));
    let lane_links = build_lane_links(document, &lanes);

    // Ownership table.
    let mut ownership = Vec::new();
    for assembly in &render {
        let surfaces = &assembly.surfaces;
        let mut run: Option<(i32, i32, f32, f32)> = None;
        for span in 0..surfaces.plan.stations.len().saturating_sub(1) {
            let chunk = surfaces.span_chunks.get(span).copied().unwrap_or((0, 0));
            let start = surfaces.plan.stations[span];
            let end = surfaces.plan.stations[span + 1];
            match run {
                Some((cx, cz, s0, _)) if (cx, cz) == chunk => {
                    run = Some((cx, cz, s0, end));
                }
                Some((cx, cz, s0, s1)) => {
                    ownership.push(ChunkPiece {
                        chunk: (cx, cz),
                        section_id: surfaces.id.clone(),
                        parent: surfaces.parent.clone(),
                        surface_id: surfaces.surface_id.clone(),
                        layer: surfaces.layer,
                        station_span_m: (s0, s1),
                    });
                    run = Some((chunk.0, chunk.1, start, end));
                }
                None => run = Some((chunk.0, chunk.1, start, end)),
            }
        }
        if let Some((cx, cz, s0, s1)) = run {
            ownership.push(ChunkPiece {
                chunk: (cx, cz),
                section_id: surfaces.id.clone(),
                parent: surfaces.parent.clone(),
                surface_id: surfaces.surface_id.clone(),
                layer: surfaces.layer,
                station_span_m: (s0, s1),
            });
        }
    }
    ownership.sort_by(|a, b| {
        (
            a.chunk.0,
            a.chunk.1,
            a.section_id.as_str(),
            a.station_span_m.0,
        )
            .partial_cmp(&(
                b.chunk.0,
                b.chunk.1,
                b.section_id.as_str(),
                b.station_span_m.0,
            ))
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    // Stats, including the measured chord error of the tessellation.
    let mut stats = RoadStats {
        sections: render.len(),
        asphalt_tris: asphalt_.triangles(),
        gutter_tris: gutters.triangles(),
        pavement_tris: pavement.triangles(),
        curb_tris: curb.triangles(),
        patch_tris: patches.triangles(),
        cap_tris: cap_mesh.triangles(),
        support_tris: support.triangles_len(),
        support_exact,
        support_deviation_m: support_deviation,
        support_uncovered_probes: 0,
        support_candidate_deviation_m: candidate_deviation,
        support_candidate_uncovered: candidate_uncovered,
        bevels,
        lanes: lanes.len(),
        lane_links: lane_links.len(),
        exclusions: exclusions.len(),
        chunk_pieces: ownership.len(),
        deck_sections: deck_stats.sections,
        deck_spans: deck_stats.spans,
        deck_spans_supported: deck_stats.spans_supported,
        deck_piers: deck_stats.piers,
        deck_retaining_walls: deck_stats.retaining_walls,
        deck_structure_tris: deck_stats.tris,
        tactile_pads: micro.tactile_pads,
        brick_tris: micro.brick_tris,
        drains: micro.drains,
        kerb_joints: micro.kerb_joints,
        ..RoadStats::default()
    };
    for assembly in &render {
        stats.stations += assembly.surfaces.plan.stations.len();
        stats.spans += assembly.surfaces.plan.stations.len().saturating_sub(1);
        stats.stairs += assembly.surfaces.stairs;
        stats.max_step_m = stats.max_step_m.max(assembly.surfaces.plan.max_step_m);
        let Some(section) = document.section(&assembly.surfaces.id) else {
            continue;
        };
        for span in 0..assembly.surfaces.plan.stations.len().saturating_sub(1) {
            let (s0, s1) = (
                assembly.surfaces.plan.stations[span],
                assembly.surfaces.plan.stations[span + 1],
            );
            let (Ok(a), Ok(b), Ok(mid)) = (
                section.sample(s0),
                section.sample(s1),
                section.sample((s0 + s1) * 0.5),
            ) else {
                continue;
            };
            let a = Vec3::from_array(a.xyz);
            let b = Vec3::from_array(b.xyz);
            let mid = Vec3::from_array(mid.xyz);
            let chord = (a + b) * 0.5;
            stats.max_chord_error_m = stats.max_chord_error_m.max(mid.distance(chord));
        }
    }
    exclusions.sort_by(|a, b| {
        (a.section_id.as_str(), a.envelope_surface.as_str())
            .cmp(&(b.section_id.as_str(), b.envelope_surface.as_str()))
    });

    Ok(RoadNetwork {
        asphalt: asphalt_.mesh,
        gutters: gutters.mesh,
        pavement: pavement.mesh,
        curb: curb.mesh,
        patches: patches.mesh,
        caps: cap_mesh.mesh,
        structure: structure_mesh.mesh,
        tactile: tactile_mesh.mesh,
        brick: brick_mesh.mesh,
        drains: drain_mesh.mesh,
        kerb_joints: kerb_joint_mesh.mesh,
        support,
        lanes,
        lane_links,
        junctions: caps,
        ownership,
        exclusions,
        stats,
    })
}

/// One cap per junction, built from the trimmed mouths of its approaches.
fn junction_caps(
    document: &StreetDocument,
    render: &[SectionAssembly],
    trims: &HashMap<String, Vec<(String, TrimPlane)>>,
    tuning: &RoadTuning,
) -> (Vec<JunctionCap>, Vec<SurfacePiece>) {
    let mut junctions: Vec<&Junction> = document.junctions.iter().collect();
    junctions.sort_by(|a, b| a.id.cmp(&b.id));
    let mut caps = Vec::with_capacity(junctions.len());
    let mut cap_pieces: Vec<SurfacePiece> = Vec::new();
    for junction in junctions {
        let mut mouths: Vec<CapMouth> = Vec::new();
        let mut approach_ids: Vec<&str> = junction
            .approaches
            .iter()
            .map(|approach| approach.id.as_str())
            .collect();
        approach_ids.sort_unstable();
        for approach_id in approach_ids {
            let Some(approach) = junction
                .approaches
                .iter()
                .find(|approach| approach.id == approach_id)
            else {
                continue;
            };
            let Some(assembly) = render
                .iter()
                .find(|assembly| assembly.surfaces.id == approach.section_id)
            else {
                continue;
            };
            let Some(plane) = trims.get(&approach.section_id).and_then(|planes| {
                planes
                    .iter()
                    .find(|(id, _)| *id == approach.id)
                    .map(|(_, plane)| *plane)
            }) else {
                continue;
            };
            // A kept deck has no edge on the mouth plane, so the mouth is
            // recovered by clipping a copy of the pieces here; the cap still has
            // to close against the cross-section the street would have had.
            let clipped: Vec<SurfacePiece>;
            let pieces = if plane.keep_deck {
                clipped = assembly
                    .pieces
                    .iter()
                    .filter_map(|piece| {
                        let polygon = clip_polygon(&piece.verts, plane, true);
                        (polygon.len() >= 3).then(|| SurfacePiece {
                            verts: polygon,
                            class: piece.class,
                            span: piece.span,
                            hint: piece.hint,
                        })
                    })
                    .collect();
                &clipped[..]
            } else {
                &assembly.pieces[..]
            };
            let Some((left, right)) = mouth_endpoints(pieces, plane) else {
                continue;
            };
            mouths.push(CapMouth {
                approach_id: approach.id.clone(),
                section_id: approach.section_id.clone(),
                left,
                right,
                keep_deck: plane.keep_deck,
            });
        }
        let (mut cap, pieces) = build_cap(junction, mouths);
        let returns = curb_returns(&cap, tuning.walk_width_m);
        cap.curb_return_quads = returns.len();
        cap_pieces.extend(pieces);
        cap_pieces.extend(returns);
        caps.push(cap);
    }
    (caps, cap_pieces)
}

fn emit(
    asphalt: &mut MeshBuilder,
    gutters: &mut MeshBuilder,
    pavement: &mut MeshBuilder,
    curb: &mut MeshBuilder,
    patches: &mut MeshBuilder,
    piece: &SurfacePiece,
) {
    let target = match piece.class {
        SurfaceClass::Asphalt => asphalt,
        SurfaceClass::Gutter => gutters,
        SurfaceClass::Pavement => pavement,
        SurfaceClass::Curb => curb,
        SurfaceClass::Patch => patches,
        SurfaceClass::JunctionCap => curb,
        SurfaceClass::Structure => curb,
    };
    target.push(&piece.verts, piece.hint);
}
// ---------------------------------------------------------------------------
// Inventory of every ground producer this release touches
// ---------------------------------------------------------------------------

/// What happens to an existing ground producer when R lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disposition {
    /// Removed once the covered sections carry the new surface.
    Replace,
    /// Left alone: it owns a different level or a different purpose.
    Retain,
    /// Kept but rebound to the section registry (support/lane/name).
    Adapt,
    /// Outside the Chongqing coverage of this release.
    Outside,
}

/// One row of the disposition table (§4.1).
#[derive(Clone, Copy, Debug)]
pub struct GroundProducerRow {
    pub id: &'static str,
    pub file: &'static str,
    pub line: u32,
    pub disposition: Disposition,
    /// Triangles measured at `v0.2.12` wave 0 (`cargo test ground_producer_census`).
    pub triangles: usize,
    pub note: &'static str,
}

/// Every existing ground producer, with the owner and the reason.
///
/// The triangle counts are measured, not estimated: `ground_producer_census`
/// re-measures them and fails with the new number when a producer changes.
pub const GROUND_PRODUCERS: &[GroundProducerRow] = &[
    GroundProducerRow {
        id: "cbd_street_mesh",
        file: "crates/GTCSA/src/city_chunks/geography_cq.rs",
        line: 1324,
        disposition: Disposition::Replace,
        triangles: 11764,
        note: "independent per-span quads at a 0.10 m lift with repeated UVs; replaced by cq_roads ribbons on covered sections",
    },
    GroundProducerRow {
        id: "cbd_ground_mesh",
        file: "crates/GTCSA/src/city_chunks/geography_cq.rs",
        line: 1413,
        disposition: Disposition::Retain,
        triangles: 22346,
        note: "terrain field, 249 m plaza deck and catch plate; the deck is the pedestrian plaza, never a carriageway",
    },
    GroundProducerRow {
        id: "cbd_terrain_trimesh",
        file: "crates/GTCSA/src/city_chunks/geography_cq.rs",
        line: 1550,
        disposition: Disposition::Adapt,
        triangles: 22346,
        note: "same soup as ground_mesh; the road support is registered beside it, not inside it",
    },
    GroundProducerRow {
        id: "cbd_plaza_slabs",
        file: "crates/GTCSA/src/city_chunks/geography_cq.rs",
        line: 3343,
        disposition: Disposition::Retain,
        triangles: 6427,
        note: "paving_parts: granite slabs, joints and border; pedestrian-only, no kerb or gutter",
    },
    GroundProducerRow {
        id: "cbd_street_parts",
        file: "crates/GTCSA/src/city_chunks/geography_cq.rs",
        line: 3571,
        disposition: Disposition::Retain,
        triangles: 6336,
        note: "street_parts: the lamp ring props around the monument, not carriageway",
    },
    GroundProducerRow {
        id: "cbd_bridge_tunnel_lanes",
        file: "crates/GTCSA/src/city_chunks/geography_cq.rs",
        line: 1329,
        disposition: Disposition::Outside,
        triangles: 0,
        note: "bridge/tunnel lanes are skipped by street_mesh; they need authored deck profiles, not a drape",
    },
    GroundProducerRow {
        id: "walled_streets",
        file: "crates/GTCSA/src/city_chunks/walled_city.rs",
        line: 1593,
        disposition: Disposition::Retain,
        triangles: 37862,
        note: "build_streets: the extended walled-city routes keep their existing geometry and IDs",
    },
    GroundProducerRow {
        id: "walled_street_blocks",
        file: "crates/GTCSA/src/city_chunks/walled_city.rs",
        line: 743,
        disposition: Disposition::Retain,
        triangles: 37862,
        note: "street_render_blocks: the same mesh split on the chunk grid",
    },
    GroundProducerRow {
        id: "walled_ground",
        file: "crates/GTCSA/src/city_chunks/walled_city.rs",
        line: 1496,
        disposition: Disposition::Retain,
        triangles: 8384,
        note: "build_ground: DEM extension ground under the walled frame",
    },
    GroundProducerRow {
        id: "walled_ground_trimesh",
        file: "crates/GTCSA/src/city_chunks/walled_city.rs",
        line: 769,
        disposition: Disposition::Retain,
        triangles: 8384,
        note: "collision form of the extension ground; independent of the CBD slices",
    },
    GroundProducerRow {
        id: "hk_expansion_ground",
        file: "crates/GTCSA/src/city_chunks/archetypes.rs",
        line: 2826,
        disposition: Disposition::Outside,
        triangles: 48,
        note: "Hong Kong plate; the CQ build never draws it",
    },
    GroundProducerRow {
        id: "hk_far_ground",
        file: "crates/GTCSA/src/city_chunks/sections_city.rs",
        line: 1537,
        disposition: Disposition::Outside,
        triangles: 3845,
        note: "Hong Kong far-ground from the owned surface ledger; HK coordinates only",
    },
];

/// One measured row of the census.
#[derive(Clone, Copy, Debug)]
pub struct GroundProducerMeasurement {
    pub id: &'static str,
    pub triangles: usize,
}

/// Re-measure every producer in [`GROUND_PRODUCERS`] so the table cannot drift.
pub fn measure_ground_producers() -> Vec<GroundProducerMeasurement> {
    use crate::city_chunks::{archetypes, geography_cq, street_net, walled_city};
    let mesh_tris = |mesh: &CpuMesh| mesh.indices.len() / 3;
    let prop_tris = |props: &[geography_cq::PropMesh]| -> usize {
        props.iter().map(|prop| prop.mesh.indices.len() / 3).sum()
    };
    let deck = geography_cq::PLAZA_DECK_Y;
    let mut out = Vec::new();
    let mut push = |id: &'static str, triangles: usize| {
        out.push(GroundProducerMeasurement { id, triangles });
    };
    push("cbd_street_mesh", mesh_tris(&geography_cq::street_mesh()));
    push("cbd_ground_mesh", mesh_tris(&geography_cq::ground_mesh()));
    push(
        "cbd_terrain_trimesh",
        geography_cq::terrain_trimesh().1.len(),
    );
    push(
        "cbd_plaza_slabs",
        prop_tris(&geography_cq::paving_parts(deck)),
    );
    push(
        "cbd_street_parts",
        prop_tris(&geography_cq::street_parts(deck)),
    );
    push("cbd_bridge_tunnel_lanes", 0);
    push(
        "walled_streets",
        mesh_tris(walled_city::expansion_streets()),
    );
    push(
        "walled_street_blocks",
        walled_city::street_render_blocks()
            .iter()
            .map(|block| block.mesh.indices.len() / 3)
            .sum(),
    );
    push("walled_ground", mesh_tris(walled_city::expansion_ground()));
    push(
        "walled_ground_trimesh",
        walled_city::ground_trimesh().1.len(),
    );
    push(
        "hk_expansion_ground",
        mesh_tris(&archetypes::build_expansion_ground_mesh()),
    );
    push(
        "hk_far_ground",
        mesh_tris(&street_net::city::far_ground_mesh()),
    );
    out
}

// ---------------------------------------------------------------------------
// Hand-off
// ---------------------------------------------------------------------------

/// Registration request for owner C.  Nothing in this branch edits a shared file.
pub const REGISTRATION_NOTE: &str = "\
C, two edits, both in crates/GTCSA/src/city_chunks/mod.rs:
1. next to `pub mod cq_street_contract;` add `pub mod cq_roads;`
2. in `build_hk_city_map`, where `geography_cq::street_mesh()` is uploaded, build
   `let network = cq_roads::build_network(&document, &cq_roads::RoadTuning::default())?;`
   then upload `network.draws()` with `GpuMesh::from_cpu(device, draw.label, draw.mesh)`
   and bind RoadMaterial::{Asphalt, AsphaltPatch} to the registered `ASPHALT`
   recipe (family `cq_asphalt_worn`, patch family `cq_asphalt_patch`, both
   registered *before* the paving slot so `ground_material_index` stays last),
   Pavement to `CQ_GROUND_FAMILY` and Curb to `cq_plaza_granite`.
   Register `network.support` as the road trimesh beside the terrain collider,
   feed `network.lanes` / `network.lane_links` to the lane graph and
   `network.ownership` to the chunk streaming table. Keep the legacy
   `street_mesh` behind the development selector until Q signs coverage parity.
   `network.exclusions` must be empty for the shipped CBD slice.
";
// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests;
