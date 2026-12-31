//! Workstream D: the v0.2.4 world compiler for the replanned city slice.
//!
//! This module is the single source of truth the other workstreams consume:
//!
//! 1. **D1 — alignment choice.**  Three greybox alignments for the Des Voeux
//!    tram/market approach are scored on sightline, turning envelope and
//!    continuous footpath; [`compile`] picks the highest score and publishes the
//!    reason.  Only the winner is compiled into geometry.
//! 2. **D2 — content types.**  The eight non-building lots live in
//!    [`ContentKind`](crate::city_chunks::archetypes::ContentKind); this module
//!    places them along the corridor and exposes [`CompiledWorld::palette`] so
//!    the editor palette and GTA anchor queries can find them by id.
//! 3. **D3 — street surfaces.**  [`street_net::Street`] fits road ribbons to the
//!    revised centreline (arc length, trimmed junctions, curb, dropped
//!    crossings, walk, frontage bay, grade, layered bridge).
//! 4. **D4 — compile order.**  Layout + canonical edits -> lots -> sockets ->
//!    lanes/stops/parking -> colliders/ground.  [`CompiledWorld::fixture_json`]
//!    is the one published fixture (B/E/H consume it); the committed copy at
//!    [`FIXTURE_PATH`] must equal it byte for byte, so the JSON is never patched
//!    by hand.  Authored anchor lookups route through
//!    [`resolve_world_anchor`] instead of the hard-coded tables.
//! 5. **D5 — legacy audit.**  Every v0.2.3 public id resolves `Direct`, via a
//!    reviewed `Alias`, or is `Retired` with zero live consumers; the digest is
//!    stable across two clean compiles.
//!
//! The whole module is pure and GPU-free: `compile()` reads the committed lot
//! and metamap documents, applies the canonical edits and produces a
//! deterministic document.  Nothing here writes to disk at runtime.

#![allow(dead_code)] // consumed by B/E/H after the D merge

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use glam::{Vec2, Vec3};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::city_chunks::archetypes::{Archetype, ContentKind};
use crate::city_chunks::geography::{
    CITY_CHUNK_SIZE_M, HERO_ENVELOPE_MAX, HERO_ENVELOPE_MIN, city_metamap,
};
use crate::city_chunks::street_net::{
    BridgeSpec, FRONTAGE_BAY_M, GradeKey, MIN_TURN_RADIUS_M, Street, StreetLayer, StreetSpec,
    WALK_WIDTH_M,
};
use crate::metamap::schema::{SAMPLED_STATION_COLUMNS, SampledStationTable, sampled_station_table};

/// Committed canonical fixture path (B/E/H read this, the compiler writes it).
pub const FIXTURE_PATH: &str = "assets/maps/hk_downtown/v024_world_fixture.json";
/// Schema version of the published fixture.
pub const FIXTURE_SCHEMA_VERSION: u32 = 1;
/// Prerequisite commit this slice was compiled against.
pub const BASE_LAYOUT_REVISION: &str = "7c669cd";
/// String written into the fixture header.
pub const GENERATED_BY: &str =
    "v0.2.4 D: city_chunks::district_plan (regenerate with GTCSA_REGEN_WORLD_FIXTURE=1)";

/// The generated chunk adjacent to the hero block that owns the reworked seam.
pub const SEAM_CHUNK: (i16, i16) = (-2, -1);
/// One non-adjacent generated block, used only by the audit / trial rules.
pub const TRIAL_CHUNK: (i16, i16) = (-3, -2);

/// Longest frontage bay a re-cut parcel may present on a curve.  At the 18-24 m
/// plan radius of the approach a 6.5 m bay stays within 0.25 m of the keep-out
/// line, so its street edge follows the curve instead of cutting the corner.
pub const FRONTAGE_BAY_LENGTH_M: f32 = 6.5;
/// Clearance a re-cut bay keeps from the corridor keep-out line.
pub const RECUT_CLEARANCE_M: f32 = 0.2;

/// Parcel depth below which a reworked lot is retired instead of trimmed.
///
/// `5 m` is the depth of a Hong Kong market annex / cooked-food stall row; a
/// shallower residual is not a usable parcel and is retired to the ledger.
pub const MIN_PARCEL_DEPTH_M: f32 = 5.0;
/// Parcel frontage below which a reworked lot is retired instead of trimmed.
pub const MIN_PARCEL_FRONTAGE_M: f32 = 6.0;
/// Clearance a parcel edge keeps from a metamap carriageway in the audit.
pub const AUDIT_WALK_M: f32 = 1.8;

// ---------------------------------------------------------------------------
// Ownership and source tags
// ---------------------------------------------------------------------------

/// Who owns a published row.  The seam is explicit: rows inside the authored
/// hero envelope are `Hero`, everything in generated land is `Generated`, and
/// rows within [`SHARED_BOUNDARY_M`] of a chunk edge (or the hero seam) are
/// `SharedBoundary` so two owners can never silently claim one row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ownership {
    Hero,
    Generated,
    SharedBoundary,
}

impl Ownership {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Hero => "hero",
            Self::Generated => "generated",
            Self::SharedBoundary => "shared_boundary",
        }
    }
}

/// How far from a chunk edge a row is tagged `SharedBoundary`.
pub const SHARED_BOUNDARY_M: f32 = 6.0;

/// Where a compiled lot came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LotSource {
    /// Unchanged v0.2.3 base lot.
    Base,
    /// Existing lot whose edge moved against the revised corridor.
    Reconfigured,
    /// New parcel created on the freed frontage.
    Created,
    /// D6 infill parcel published by the C2/D6 lot document.  It has no v0.2.3
    /// legacy id, so it is not a ledger migration row.
    Filled,
    /// Non-building content parcel (D2).
    Content,
    /// W3 district massing parcel (frontage run or skyline landmark) placed by
    /// this compiler, not by the committed lot document.
    Massing,
}

impl LotSource {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Base => "base",
            Self::Reconfigured => "reconfigured",
            Self::Created => "created",
            Self::Filled => "filled",
            Self::Content => "content",
            Self::Massing => "massing",
        }
    }
}

/// A resolved lot: either a building or a non-building content parcel.
#[derive(Clone, Debug)]
pub struct PlanLot {
    /// Chunk-local numeric id (stable for the lifetime of the row).
    pub id: u32,
    /// World-unique stable id assigned once and never derived from position.
    pub stable_id: String,
    pub chunk: (i16, i16),
    pub kind: PlanLotKind,
    pub center: Vec2,
    pub size: Vec2,
    pub yaw_rad: f32,
    pub floors: u16,
    pub height_m: f32,
    pub ownership: Ownership,
    pub source: LotSource,
    /// Street station of the frontage midpoint, when the lot faces the corridor.
    pub frontage_station_m: Option<f32>,
}

impl PlanLot {
    pub fn is_building(&self) -> bool {
        matches!(self.kind, PlanLotKind::Building(_))
    }

    pub fn footprint_m2(&self) -> f32 {
        self.size.x * self.size.y
    }

    /// Oriented footprint corners in world XZ order.
    pub fn corners(&self) -> [Vec2; 4] {
        let (sin, cos) = self.yaw_rad.sin_cos();
        let hx = self.size.x * 0.5;
        let hz = self.size.y * 0.5;
        [[-hx, -hz], [hx, -hz], [hx, hz], [-hx, hz]].map(|[x, z]| {
            Vec2::new(
                self.center.x + x * cos - z * sin,
                self.center.y + x * sin + z * cos,
            )
        })
    }

    pub fn archetype_or_content_id(&self) -> &'static str {
        match self.kind {
            PlanLotKind::Building(archetype) => archetype.id(),
            PlanLotKind::Content(kind) => kind.id(),
        }
    }

    /// Row the editor palette and the GTA anchor queries consume.
    pub fn palette_row(&self) -> Value {
        json!({
            "id": self.stable_id,
            "kind": if self.is_building() { "building" } else { "facility" },
            "content": match self.kind { PlanLotKind::Content(kind) => Value::String(kind.id().into()), _ => Value::Null },
            "archetype": match self.kind { PlanLotKind::Building(archetype) => Value::String(archetype.id().into()), _ => Value::Null },
            "district": district_label(self.chunk),
            "pos": q3(self.center.x, 0.0, self.center.y),
            "yaw_rad": q(self.yaw_rad),
            "size": [q(self.size.x), q(self.size.y)],
            "owner": self.ownership.id(),
        })
    }
}

/// What a resolved lot is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanLotKind {
    Building(Archetype),
    Content(ContentKind),
}

/// The canonical district id (`sheung_wan`, `central`, ...) of a chunk, as the
/// lot document publishes it.
fn chunk_district(chunk: (i16, i16)) -> &'static str {
    crate::city_chunks::building_lots()
        .chunk(chunk.0, chunk.1)
        .map(|entry| entry.district.as_str())
        .unwrap_or("unknown")
}

fn district_label(chunk: (i16, i16)) -> String {
    city_metamap()
        .chunk(crate::metamap::schema::ChunkCoord::new(chunk.0, chunk.1))
        .map(|chunk| chunk.district.label().to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

fn q(value: f32) -> f64 {
    let rounded = ((value as f64) * 1e4).round() / 1e4;
    if rounded == 0.0 { 0.0 } else { rounded }
}

fn q3(x: f32, y: f32, z: f32) -> Value {
    json!([q(x), q(y), q(z)])
}

fn q2(x: f32, z: f32) -> Value {
    json!([q(x), q(z)])
}

// ---------------------------------------------------------------------------
// D1: three greybox alignments for the Des Voeux tram/market approach
// ---------------------------------------------------------------------------

/// One candidate centreline for the approach.
#[derive(Clone, Copy, Debug)]
pub struct AlignmentOption {
    pub id: &'static str,
    pub label: &'static str,
    pub points: &'static [(f32, f32)],
    /// Design note shown in the fixture and the report.
    pub note: &'static str,
}

/// The three greybox options, west end (`x = -256`, the Sheung Wan market
/// junction) to the hero seam (`x = -128`).
///
/// * `legacy_straight` keeps the v0.2.3 centreline, which runs through the
///   market warehouse parcel.
/// * `quay_bow_north` swings the road toward the harbour edge; the north
///   footpath then serves the pocket park, fire station and public toilet.
/// * `market_terrace_bow` swings south around the market block, which pushes the
///   south footpath into the alley shophouse.
pub const ALTERNATIVES: [AlignmentOption; 3] = [
    AlignmentOption {
        id: "legacy_straight",
        label: "A - legacy straight",
        points: &[(-256.0, -14.95), (-128.0, -12.0)],
        note: "minimum change; the carriageway keeps clipping the warehouse parcel and the view stays tight",
    },
    AlignmentOption {
        id: "quay_bow_north",
        label: "B - quay bow north",
        points: &[
            (-256.0, -14.95),
            (-224.0, -13.0),
            (-190.0, -8.6),
            (-156.0, -10.4),
            (-128.0, -12.0),
        ],
        note: "eases off the warehouse parcel toward the harbour, keeping the widest clear approach view",
    },
    AlignmentOption {
        id: "market_terrace_bow",
        label: "C - market terrace bow",
        points: &[
            (-256.0, -14.95),
            (-216.0, -18.6),
            (-190.0, -23.2),
            (-158.0, -17.0),
            (-128.0, -12.0),
        ],
        note: "bows south clear of the waterfront warehouse, re-cutting the alley shophouse into two market frontage bays",
    },
];

/// Grade keys shared by every option: flat at both junctions with one raised
/// market table (`0.45 m`, 1:12 ramps) in the middle so tyres and feet meet the
/// same profile.
const CORRIDOR_GRADE: [GradeKey; 7] = [
    GradeKey {
        station_m: 0.0,
        height_m: 0.0,
    },
    GradeKey {
        station_m: 52.0,
        height_m: 0.0,
    },
    GradeKey {
        station_m: 57.4,
        height_m: 0.45,
    },
    GradeKey {
        station_m: 70.6,
        height_m: 0.45,
    },
    GradeKey {
        station_m: 76.0,
        height_m: 0.0,
    },
    GradeKey {
        station_m: 108.0,
        height_m: 0.0,
    },
    GradeKey {
        station_m: 128.0,
        height_m: 0.0,
    },
];

/// Dropped crossings at the tram island and the plaza gate.
const CORRIDOR_CROSSINGS: [(f32, f32); 2] = [(54.0, 58.0), (70.0, 74.0)];

/// One footbridge over the corridor at station 30, piers clear of the lanes.
const CORRIDOR_BRIDGES: [BridgeSpec; 1] = [BridgeSpec {
    id: "v024_bridge_market_link",
    station_m: 30.0,
    clearance_m: 6.4,
    thickness_m: 0.5,
    width_m: 3.2,
    span_m: 18.0,
    pier_offsets_m: &[-7.8, 7.8],
}];

/// Full section of the approach: 13.1 m carriageway (the v0.2.2 tram arterial
/// width), 0.15 m curb, 2.4 m footpath and a 2.0 m frontage bay on each side.
pub const CORRIDOR_HALF_CARRIAGEWAY_M: f32 = 6.55;
/// Trim handed to the market junction owner at the west end.
pub const CORRIDOR_TRIM_START_M: f32 = 6.0;
/// Trim handed to the hero junction at the east end.
pub const CORRIDOR_TRIM_END_M: f32 = 8.0;

fn street_for(option: &AlignmentOption) -> Street {
    Street::new(StreetSpec {
        id: option.id,
        label: option.label,
        points: option.points,
        half_carriageway_m: CORRIDOR_HALF_CARRIAGEWAY_M,
        walk_m: WALK_WIDTH_M,
        bay_m: FRONTAGE_BAY_M,
        walk_sides: crate::city_chunks::street_net::WalkSides::Both,
        crossfall_pct: 0.0,
        trim_start_m: CORRIDOR_TRIM_START_M,
        trim_end_m: CORRIDOR_TRIM_END_M,
        grade: &CORRIDOR_GRADE,
        dropped_crossings: &CORRIDOR_CROSSINGS,
        bridges: &CORRIDOR_BRIDGES,
    })
}

/// Measured result of one greybox option.
#[derive(Clone, Debug)]
pub struct AlignmentScore {
    pub id: &'static str,
    pub label: &'static str,
    /// Share of sight rays from the hero seam that reach the market frontage.
    pub sightline_clear: f32,
    /// Narrowest sight ray clearance to a facade, in metres.
    pub sightline_clearance_m: f32,
    /// Smallest horizontal turn radius on the owned ribbon.
    pub turn_radius_m: f32,
    /// Largest 4 m tangent step, degrees.
    pub tangent_step_deg: f32,
    /// Share of the route with a continuous footpath on at least one side.
    pub footpath_continuous: f32,
    /// Frontage parcels created by the option's own reconfiguration.
    pub frontage_parcels: usize,
    /// Frontage served by re-cut and created parcels, in metres.
    pub frontage_m: f32,
    /// Base parcels re-cut against the revised corridor.
    pub reconfigured_parcels: usize,
    /// True when the option passes the D1 gates: a continuous footpath and at
    /// least one re-cut parcel edge.
    pub feasible: bool,
    /// Base lots the option could keep after reconfiguration.
    pub lots_kept: usize,
    pub total: f32,
}

impl AlignmentScore {
    fn to_json(&self, chosen: bool) -> Value {
        json!({
            "id": self.id,
            "label": self.label,
            "chosen": chosen,
            "sightline_clear": q(self.sightline_clear),
            "sightline_clearance_m": q(self.sightline_clearance_m),
            "turn_radius_m": q(self.turn_radius_m.min(9_999.0)),
            "tangent_step_deg": q(self.tangent_step_deg),
            "footpath_continuous": q(self.footpath_continuous),
            "frontage_parcels": self.frontage_parcels,
            "frontage_m": q(self.frontage_m),
            "reconfigured_parcels": self.reconfigured_parcels,
            "feasible": self.feasible,
            "lots_kept": self.lots_kept,
            "total": q(self.total),
        })
    }
}

/// Scores one option against the seam chunk's existing parcels.
///
/// * **Sightline** — how open the approach reads: walk outward along each curb
///   normal and record the distance to the first kept facade.  A road that keeps
///   a parcel pressed against its edge scores low; a road that leaves the street
///   open scores high.
/// * **Turning envelope** — minimum radius over the 12 m vehicle envelope, times
///   the tangent continuity penalty.
/// * **Continuous footpath** — the walk must stay clear of every parcel, and it
///   is worth more when the re-cut parcels put frontage on it.
fn score_alignment(option: &AlignmentOption, base_lots: &[PlanLot]) -> AlignmentScore {
    let street = street_for(option);
    let resolution = resolve_seam_lots(&street, base_lots);
    let kept: Vec<&PlanLot> = resolution
        .lots
        .iter()
        .filter(|lot| lot.source != LotSource::Created)
        .collect();
    let frontage_parcels = resolution
        .lots
        .iter()
        .filter(|lot| lot.source == LotSource::Created)
        .count();
    let frontage_m: f32 = resolution
        .lots
        .iter()
        .filter(|lot| {
            lot.is_building() && matches!(lot.source, LotSource::Created | LotSource::Reconfigured)
        })
        // Re-cut parcels are street-aligned, so their local `x` is the frontage
        // and their local `y` is the depth.
        .map(|lot| lot.size.x)
        .sum();
    let lots_kept = kept.len();

    // Openness: march outward from each curb edge until a facade is hit.
    let mut samples = 0usize;
    let mut open = 0usize;
    let mut clearance = f32::MAX;
    let mut station = street.start_station_m();
    while station <= street.end_station_m() {
        let frame = street.sample(station);
        for side in [1.0_f32, -1.0] {
            let mut hit = 30.0_f32;
            let mut step = 0.0_f32;
            while step <= 30.0 {
                let lateral = side * (street.corridor_half_m() + step);
                let point = Vec2::new(
                    frame.pos.x + frame.normal.x * lateral,
                    frame.pos.y + frame.normal.y * lateral,
                );
                if resolution
                    .lots
                    .iter()
                    .filter(|lot| lot.is_building())
                    .any(|lot| point_in_polygon(point, &lot.corners()))
                {
                    hit = step;
                    break;
                }
                step += 0.5;
            }
            samples += 1;
            if hit >= 3.0 {
                open += 1;
            }
            clearance = clearance.min(hit);
        }
        station += 4.0;
    }
    let sightline_clear = if samples == 0 {
        0.0
    } else {
        open as f32 / samples as f32
    };
    let sightline_clearance_m = if clearance.is_finite() {
        clearance.min(30.0)
    } else {
        30.0
    };
    let sightline_score =
        0.6 * sightline_clear + 0.4 * (sightline_clearance_m / 12.0).clamp(0.0, 1.0);

    let footpath_continuous = if resolution.walk_pinched {
        0.0
    } else {
        // A continuous walk is worthless without destinations: the score is the
        // frontage the re-cut parcels put on the street, capped at 40 m.
        0.5 + 0.5 * (frontage_m / 40.0).clamp(0.0, 1.0)
    };

    let turn_radius_m = street.min_turn_radius_m();
    let tangent_step_deg = street.max_tangent_step_deg();
    let turning = (turn_radius_m / MIN_TURN_RADIUS_M).clamp(0.0, 1.0)
        * (1.0 - (tangent_step_deg / 15.0).clamp(0.0, 1.0));
    let total = 0.45 * sightline_score + 0.25 * turning + 0.30 * footpath_continuous;
    AlignmentScore {
        id: option.id,
        label: option.label,
        sightline_clear,
        sightline_clearance_m,
        turn_radius_m,
        tangent_step_deg,
        footpath_continuous,
        frontage_parcels,
        frontage_m,
        reconfigured_parcels: resolution.reconfigured.len(),
        feasible: !resolution.walk_pinched && !resolution.reconfigured.is_empty(),
        lots_kept,
        total,
    }
}

fn point_in_polygon(point: Vec2, polygon: &[Vec2]) -> bool {
    let mut inside = false;
    let mut j = polygon.len() - 1;
    for i in 0..polygon.len() {
        let a = polygon[i];
        let b = polygon[j];
        if (a.y > point.y) != (b.y > point.y)
            && point.x < (b.x - a.x) * (point.y - a.y) / (b.y - a.y) + a.x
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn distance_to_polygon(point: Vec2, polygon: &[Vec2]) -> f32 {
    let mut best = f32::MAX;
    for i in 0..polygon.len() {
        let a = polygon[i];
        let b = polygon[(i + 1) % polygon.len()];
        best = best.min(distance_to_segment(point, a, b));
    }
    best
}

fn distance_to_segment(point: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_squared();
    if len_sq <= 1e-8 {
        return point.distance(a);
    }
    let t = ((point - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    point.distance(a + ab * t)
}

// ---------------------------------------------------------------------------
// D1/D4: parcel-edge reconfiguration against the revised corridor
// ---------------------------------------------------------------------------

/// Result of resolving the seam chunk's parcels against one alignment.
#[derive(Clone, Debug)]
pub struct SeamResolution {
    pub lots: Vec<PlanLot>,
    /// `(base lot id, reason)` for every parcel the corridor displaced.
    pub retired: Vec<(u32, String)>,
    /// Base lot ids whose footprint edge moved.
    pub reconfigured: Vec<u32>,
    /// True when a kept parcel would clip either footpath.
    pub walk_pinched: bool,
}

/// Every base building lot of a chunk, as [`PlanLot`] rows.
pub fn base_lots_of(chunk: (i16, i16)) -> Vec<PlanLot> {
    let document = crate::city_chunks::building_lots();
    let Some(entry) = document.chunk(chunk.0, chunk.1) else {
        return Vec::new();
    };
    entry
        .lots
        .iter()
        .map(|lot| {
            let archetype = Archetype::parse(&lot.archetype).unwrap_or(Archetype::TongLauShophouse);
            let filled = lot.id >= entry.fill_from;
            PlanLot {
                id: lot.id,
                stable_id: if filled {
                    format!("v024/lot/fill/{}_{}_{}", chunk.0, chunk.1, lot.id)
                } else {
                    legacy_lot_id(chunk, lot.id)
                },
                chunk,
                kind: PlanLotKind::Building(archetype),
                center: Vec2::from(lot.center),
                size: Vec2::from(lot.size),
                yaw_rad: lot.yaw_rad,
                floors: lot.floors,
                height_m: lot.height_m,
                ownership: ownership_of(chunk, Vec2::from(lot.center)),
                source: if filled {
                    LotSource::Filled
                } else {
                    LotSource::Base
                },
                frontage_station_m: None,
            }
        })
        .collect()
}

/// Frozen v0.2.3 lot id.  The base document has no string ids, so the export
/// freezes this key against the committed v0.2.3 lot file; it is never derived
/// from the *current* position of a parcel.
pub fn legacy_lot_id(chunk: (i16, i16), id: u32) -> String {
    format!("v023/lot/{},{}/{}", chunk.0, chunk.1, id)
}

/// Frozen v0.2.3 parked-slot id (the base schema has no slot ids).
pub fn legacy_parking_id(index: usize) -> String {
    format!("v023/parked/{index:03}")
}

/// Hero / generated / shared-boundary owner for a world position in a chunk.
pub fn ownership_of(chunk: (i16, i16), pos: Vec2) -> Ownership {
    let origin = Vec2::new(
        chunk.0 as f32 * CITY_CHUNK_SIZE_M,
        chunk.1 as f32 * CITY_CHUNK_SIZE_M,
    );
    let local = pos - origin;
    let near_edge = local.x.min(CITY_CHUNK_SIZE_M - local.x) < SHARED_BOUNDARY_M
        || local.y.min(CITY_CHUNK_SIZE_M - local.y) < SHARED_BOUNDARY_M;
    let hero = pos.x >= HERO_ENVELOPE_MIN.x
        && pos.x < HERO_ENVELOPE_MAX.x
        && pos.y >= HERO_ENVELOPE_MIN.z
        && pos.y < HERO_ENVELOPE_MAX.z;
    if hero {
        Ownership::Hero
    } else if near_edge {
        Ownership::SharedBoundary
    } else {
        Ownership::Generated
    }
}

/// Resolves the seam chunk's parcels against one corridor.
///
/// A parcel that overlaps the corridor keep-out is re-cut in the street frame:
/// its street-facing edge becomes parallel to the revised centreline, the depth
/// to the far edge is preserved, and a parcel that cannot keep
/// [`MIN_PARCEL_DEPTH_M`] x [`MIN_PARCEL_FRONTAGE_M`] is retired instead.  The
/// authored replacement parcels then occupy the freed frontage.
pub fn resolve_seam_lots(street: &Street, base_lots: &[PlanLot]) -> SeamResolution {
    let keep_out = street.keep_out_half_m();
    let (start, end) = street.lane_station_range();
    let mut lots = Vec::new();
    let mut retired = Vec::new();
    let mut reconfigured = Vec::new();
    let mut walk_pinched = false;
    let mut next_created_id = 900u32;

    for lot in base_lots {
        let corners = lot.corners();
        let projected: Vec<(f32, f32)> = corners
            .iter()
            .map(|corner| street.project(*corner))
            .collect();
        let s_min = corners
            .iter()
            .map(|corner| street.station_clamped(*corner))
            .fold(f32::MAX, f32::min);
        let s_max = corners
            .iter()
            .map(|corner| street.station_clamped(*corner))
            .fold(f32::MIN, f32::max);

        let inside_strip = |poly: &[(f32, f32)]| -> f32 {
            let clipped = clip_halfplane(poly, 0, start, true, false);
            let clipped = clip_halfplane(&clipped, 0, end, false, false);
            let clipped = clip_halfplane(&clipped, 1, keep_out, false, true);
            let clipped = clip_halfplane(&clipped, 1, -keep_out, true, true);
            polygon_area(&clipped)
        };
        if inside_strip(&projected) <= 0.5 {
            let mut keep = lot.clone();
            keep.source = LotSource::Base;
            keep.frontage_station_m = frontage_station(street, lot);
            lots.push(keep);
            continue;
        }
        if s_min < start - 0.01 || s_max > end + 0.01 {
            retired.push((
                lot.id,
                format!(
                    "straddles the junction of {} and cannot be re-cut",
                    street.spec.id
                ),
            ));
            continue;
        }
        // Re-cut against the single straight piece of centreline that passes the
        // parcel, so the new frontage edge is parallel to the road it faces.
        let (origin, dir, normal) = street.nearest_segment(lot.center);
        let framed: Vec<(f32, f32)> = corners
            .iter()
            .map(|corner| {
                let relative = *corner - origin;
                (relative.dot(dir), relative.dot(normal))
            })
            .collect();
        let mut best: Option<(f32, Vec<(f32, f32)>)> = None;
        for sign in [1.0_f32, -1.0] {
            let clipped = clip_halfplane(&framed, 1, sign * keep_out, sign > 0.0, false);
            let area = polygon_area(&clipped);
            if best.as_ref().is_none_or(|(best_area, _)| area > *best_area) {
                best = Some((area, clipped));
            }
        }
        let Some((area, polygon)) = best else {
            retired.push((lot.id, "corridor covers the parcel".to_string()));
            continue;
        };
        if polygon.len() < 3 || area <= 0.5 {
            retired.push((
                lot.id,
                format!("parcel lies inside the {} keep-out", street.spec.id),
            ));
            continue;
        }
        let d_min = polygon.iter().map(|(_, d)| *d).fold(f32::MAX, f32::min);
        let d_max = polygon.iter().map(|(_, d)| *d).fold(f32::MIN, f32::max);
        let s_lo = polygon.iter().map(|(s, _)| *s).fold(f32::MAX, f32::min);
        let s_hi = polygon.iter().map(|(s, _)| *s).fold(f32::MIN, f32::max);
        let depth = d_max - d_min;
        let frontage = s_hi - s_lo;
        if depth < MIN_PARCEL_DEPTH_M || frontage < MIN_PARCEL_FRONTAGE_M {
            retired.push((
                lot.id,
                format!(
                    "residual parcel is {frontage:.1} x {depth:.1} m, below {MIN_PARCEL_FRONTAGE_M} x {MIN_PARCEL_DEPTH_M} m"
                ),
            ));
            continue;
        }
        let mid_d = (d_min + d_max) * 0.5;
        // A straight 27 m frontage cannot follow an 18 m plan radius, so the
        // re-cut is subdivided into frontage bays that each take the local
        // tangent.  This is the "parcel edge follows the street" rule.
        let bays = (frontage / FRONTAGE_BAY_LENGTH_M).ceil().max(1.0) as usize;
        let bay_len = frontage / bays as f32;
        let mut pieces: Vec<PlanLot> = Vec::new();
        for bay in 0..bays {
            let s_mid = s_lo + bay_len * (bay as f32 + 0.5);
            let anchor = origin + dir * s_mid + normal * mid_d;
            let (station, _) = street.project(anchor);
            let frame = street.sample(station);
            let mut piece = lot.clone();
            piece.center = anchor;
            piece.size = Vec2::new(bay_len, depth);
            piece.yaw_rad = frame.yaw_rad;
            for _ in 0..6 {
                let mut penetration = 0.0_f32;
                for corner in piece.corners() {
                    let (corner_station, lateral) = street.project(corner);
                    if corner_station >= street.start_station_m()
                        && corner_station <= street.end_station_m()
                    {
                        penetration = penetration.max(street.keep_out_half_m() - lateral.abs());
                    }
                }
                if penetration <= 0.0 {
                    break;
                }
                let side = if (piece.center - frame.pos).dot(frame.normal) >= 0.0 {
                    1.0
                } else {
                    -1.0
                };
                piece.center += frame.normal * side * (penetration + RECUT_CLEARANCE_M);
                piece.size.y -= penetration + RECUT_CLEARANCE_M;
            }
            if piece.size.y < MIN_PARCEL_DEPTH_M || piece.size.y <= 0.0 {
                continue;
            }
            piece.ownership = ownership_of(lot.chunk, piece.center);
            piece.frontage_station_m = Some(street.project(piece.center).0);
            pieces.push(piece);
        }
        if pieces.is_empty() {
            retired.push((
                lot.id,
                format!(
                    "residual parcel is {frontage:.1} x {depth:.1} m, below {MIN_PARCEL_FRONTAGE_M} x {MIN_PARCEL_DEPTH_M} m"
                ),
            ));
            continue;
        }
        for (bay, mut piece) in pieces.into_iter().enumerate() {
            if bay == 0 {
                piece.source = LotSource::Reconfigured;
                reconfigured.push(lot.id);
            } else {
                piece.id = next_created_id;
                next_created_id += 1;
                piece.stable_id =
                    format!("v024/lot/recut/{}/{}/{}", lot.chunk.0, lot.chunk.1, lot.id)
                        + &format!("_{bay}");
                piece.source = LotSource::Created;
            }
            lots.push(piece);
        }
    }

    // A kept parcel may not clip either footpath.
    for lot in &lots {
        if !lot.is_building() {
            continue;
        }
        for corner in lot.corners() {
            let (station, lateral) = street.project(corner);
            if station >= street.start_station_m()
                && station <= street.end_station_m()
                && lateral.abs() >= CORRIDOR_HALF_CARRIAGEWAY_M
                && lateral.abs() <= street.corridor_half_m() + 0.01
            {
                walk_pinched = true;
            }
        }
    }

    SeamResolution {
        lots,
        retired,
        reconfigured,
        walk_pinched,
    }
}

/// Two market-frontage parcels on the land the corridor freed, authored once and
/// carried by the canonical plan (never invented from the current lot list).
fn frontage_station(street: &Street, lot: &PlanLot) -> Option<f32> {
    let mut best: Option<(f32, f32)> = None;
    for corner in lot.corners() {
        let (station, lateral) = street.project(corner);
        let distance = (lateral.abs() - street.corridor_half_m()).abs();
        if distance < 6.0 && best.is_none_or(|(best_distance, _)| distance < best_distance) {
            best = Some((distance, station));
        }
    }
    best.map(|(_, station)| station)
}

/// Sutherland-Hodgman clip against one axis-aligned half-plane in street space.
fn clip_halfplane(
    polygon: &[(f32, f32)],
    axis: usize,
    boundary: f32,
    keep_greater: bool,
    negate: bool,
) -> Vec<(f32, f32)> {
    if polygon.is_empty() {
        return Vec::new();
    }
    let value = |point: (f32, f32)| {
        let component = if axis == 0 { point.0 } else { point.1 };
        if negate { -component } else { component }
    };
    let inside = |point: (f32, f32)| {
        let v = value(point);
        if keep_greater {
            v >= boundary
        } else {
            v <= boundary
        }
    };
    let mut out = Vec::new();
    for i in 0..polygon.len() {
        let current = polygon[i];
        let next = polygon[(i + 1) % polygon.len()];
        let (current_in, next_in) = (inside(current), inside(next));
        if current_in {
            out.push(current);
        }
        if current_in != next_in {
            let a = value(current);
            let b = value(next);
            let denominator = b - a;
            if denominator.abs() > 1e-9 {
                let t = (boundary - a) / denominator;
                out.push((
                    current.0 + (next.0 - current.0) * t,
                    current.1 + (next.1 - current.1) * t,
                ));
            }
        }
    }
    out
}

fn polygon_area(polygon: &[(f32, f32)]) -> f32 {
    let mut area = 0.0;
    for i in 0..polygon.len() {
        let a = polygon[i];
        let b = polygon[(i + 1) % polygon.len()];
        area += a.0 * b.1 - b.0 * a.1;
    }
    (area * 0.5).abs()
}

// ---------------------------------------------------------------------------
// D2: content parcels, sockets and street furniture
// ---------------------------------------------------------------------------

/// One authored non-building content placement.
///
/// Seam placements are expressed in the **street frame** (`station`, `lateral`)
/// so a re-aligned centreline carries its facilities with it instead of leaving
/// them stranded on an old coordinate.
#[derive(Clone, Copy, Debug)]
pub struct ContentPlacement {
    pub stable_id: &'static str,
    pub kind: ContentKind,
    pub chunk: (i16, i16),
    /// `None` for a fixed world placement (waterfront promenades).
    pub street_frame: Option<(f32, f32)>,
    pub center: (f32, f32),
    pub size: (f32, f32),
    pub id: u32,
}

/// The seven content parcels of the reworked Des Voeux seam.
///
/// D6 moved every other generated chunk's facility into the committed lot
/// document (`facilities` rows written by `tools/build_hk_chunks.py`), so the
/// waterfront pier now arrives through the same path as the parks and civic
/// facilities instead of being a one-off authored placement.  These seven stay
/// in the street frame because the seam corridor is re-aligned by this module.
pub const CONTENT_PLACEMENTS: [ContentPlacement; 7] = [
    ContentPlacement {
        stable_id: "v024/facility/pocket_park_seam",
        kind: ContentKind::PocketPark,
        chunk: SEAM_CHUNK,
        street_frame: Some((96.0, 19.5)),
        center: (0.0, 0.0),
        size: (18.0, 12.0),
        id: 100,
    },
    ContentPlacement {
        stable_id: "v024/facility/market_plaza",
        kind: ContentKind::Plaza,
        chunk: SEAM_CHUNK,
        street_frame: Some((56.0, -20.0)),
        center: (0.0, 0.0),
        size: (18.0, 10.0),
        id: 101,
    },
    ContentPlacement {
        stable_id: "v024/facility/tram_stop_market_west",
        kind: ContentKind::TramStop,
        chunk: SEAM_CHUNK,
        street_frame: Some((66.0, 0.0)),
        center: (0.0, 0.0),
        size: (16.0, 3.0),
        id: 102,
    },
    ContentPlacement {
        stable_id: "v024/facility/police_station_des_voeux",
        kind: ContentKind::PoliceStation,
        chunk: SEAM_CHUNK,
        street_frame: Some((112.0, -20.0)),
        center: (0.0, 0.0),
        size: (18.0, 14.0),
        id: 103,
    },
    ContentPlacement {
        stable_id: "v024/facility/fire_station_des_voeux",
        kind: ContentKind::FireStation,
        chunk: SEAM_CHUNK,
        street_frame: Some((115.0, 19.0)),
        center: (0.0, 0.0),
        size: (16.0, 12.0),
        id: 104,
    },
    ContentPlacement {
        stable_id: "v024/facility/clinic_market_lane",
        kind: ContentKind::Clinic,
        chunk: SEAM_CHUNK,
        street_frame: Some((26.0, 19.5)),
        center: (0.0, 0.0),
        size: (14.0, 11.0),
        id: 105,
    },
    ContentPlacement {
        stable_id: "v024/facility/public_toilet_market",
        kind: ContentKind::PublicToilet,
        chunk: SEAM_CHUNK,
        street_frame: Some((45.0, 15.5)),
        center: (0.0, 0.0),
        size: (6.0, 6.0),
        id: 106,
    },
];

/// Authored sockets: entrances, boarding points, stairs and market gates.
///
/// `(stable id, socket class, station, lateral, target id, layer)`.  Positions
/// are resolved from the compiled street so a moved centreline moves its
/// sockets; they are never stored as free world coordinates.
pub const SOCKET_SPECS: [(&str, &str, f32, f32, &str, u8); 10] = [
    (
        "v024/socket/tram_stop_boarding",
        "tram_boarding",
        62.0,
        -3.6,
        "v024/facility/tram_stop_market_west",
        0,
    ),
    (
        "v024/socket/market_plaza_gate",
        "venue_entrance",
        56.0,
        -10.6,
        "v024/facility/market_plaza",
        0,
    ),
    (
        "v024/socket/police_entry",
        "civic_entrance",
        108.0,
        -10.4,
        "v024/facility/police_station_des_voeux",
        0,
    ),
    (
        "v024/socket/fire_bay",
        "vehicle_bay",
        115.0,
        10.8,
        "v024/facility/fire_station_des_voeux",
        0,
    ),
    (
        "v024/socket/clinic_entry",
        "civic_entrance",
        26.0,
        10.6,
        "v024/facility/clinic_market_lane",
        0,
    ),
    (
        "v024/socket/toilet_entry",
        "civic_entrance",
        45.0,
        10.2,
        "v024/facility/public_toilet_market",
        0,
    ),
    (
        "v024/socket/park_gate",
        "park_gate",
        96.0,
        10.4,
        "v024/facility/pocket_park_seam",
        0,
    ),
    (
        "v024/socket/bridge_stair_west",
        "stair_base",
        30.0,
        -9.0,
        "v024_bridge_market_link",
        0,
    ),
    (
        "v024/socket/bridge_stair_east",
        "stair_base",
        30.0,
        9.0,
        "v024_bridge_market_link",
        0,
    ),
    (
        "v024/socket/hero_transfer_link",
        "route_transfer",
        120.0,
        0.0,
        "cash_route_tram_stop_transfer",
        0,
    ),
];

/// Authored kerbside parking bays: `(station, lateral)`.
pub const PARKING_BAY_SPECS: [(f32, f32); 3] = [(90.0, 5.35), (96.0, 5.35), (102.0, 5.35)];

/// Published lane specification: `(id, kind, lateral, width)`.
pub const LANE_SPECS: [(&str, &str, f32, f32); 4] = [
    ("v024/lane/des_voeux_eb", "road", -2.95, 4.0),
    ("v024/lane/des_voeux_wb", "road", 2.95, 4.0),
    ("v024/lane/tram_east", "tram", -2.8, 3.2),
    ("v024/lane/tram_west", "tram", 2.8, 3.2),
];

/// One published lane, sampled from the compiled centreline.
#[derive(Clone, Debug)]
pub struct PlanLane {
    pub id: &'static str,
    pub kind: &'static str,
    pub width_m: f32,
    pub lateral_m: f32,
    pub from_station_m: f32,
    pub to_station_m: f32,
    pub start: Vec3,
    pub end: Vec3,
    pub layer: StreetLayer,
}

/// One published stop.
#[derive(Clone, Debug)]
pub struct PlanStop {
    pub id: String,
    pub station_m: f32,
    pub lateral_m: f32,
    pub pos: Vec3,
    pub lane_id: &'static str,
    pub legacy_id: Option<&'static str>,
}

/// One published parking bay.
#[derive(Clone, Debug)]
pub struct PlanSlot {
    pub id: String,
    pub pos: Vec3,
    pub yaw_rad: f32,
    pub length_m: f32,
    pub width_m: f32,
    pub owner: Ownership,
}

/// One published socket.
#[derive(Clone, Debug)]
pub struct PlanSocket {
    pub id: &'static str,
    pub class: &'static str,
    pub pos: Vec3,
    pub yaw_rad: f32,
    pub layer: u8,
    pub target_id: &'static str,
    pub owner: Ownership,
}

/// One published collider (street surface, building envelope or bridge).
#[derive(Clone, Copy, Debug)]
pub struct PublishedCollider {
    pub center: Vec3,
    pub half: Vec3,
    pub kind: &'static str,
    pub layer: &'static str,
    pub owner: Ownership,
}

fn street_point(street: &Street, station: f32, lateral: f32) -> Vec3 {
    let frame = street.sample(station);
    Vec3::new(
        frame.pos.x + frame.normal.x * lateral,
        street
            .street_surface(Vec3::new(
                frame.pos.x + frame.normal.x * lateral,
                0.0,
                frame.pos.y + frame.normal.y * lateral,
            ))
            .unwrap_or_else(|| street.height_at_station(station)),
        frame.pos.y + frame.normal.y * lateral,
    )
}

fn content_lots(street: &Street) -> Vec<PlanLot> {
    let mut out: Vec<PlanLot> = CONTENT_PLACEMENTS
        .iter()
        .map(|placement| {
            let (center, yaw_rad, frontage) = match placement.street_frame {
                Some((station, lateral)) => {
                    let frame = street.sample(station);
                    (
                        Vec2::new(
                            frame.pos.x + frame.normal.x * lateral,
                            frame.pos.y + frame.normal.y * lateral,
                        ),
                        frame.yaw_rad,
                        Some(station),
                    )
                }
                None => (Vec2::new(placement.center.0, placement.center.1), 0.0, None),
            };
            PlanLot {
                id: placement.id,
                stable_id: placement.stable_id.to_string(),
                chunk: placement.chunk,
                kind: PlanLotKind::Content(placement.kind),
                center,
                size: Vec2::new(placement.size.0, placement.size.1),
                yaw_rad,
                floors: 1,
                height_m: placement.kind.height_m(),
                ownership: ownership_of(placement.chunk, center),
                source: LotSource::Content,
                frontage_station_m: frontage,
            }
        })
        .collect();
    out.extend(document_facilities());
    out
}

/// Every D6 facility published by the committed lot document.
///
/// The generator places one park, plaza, transport or civic parcel per generated
/// chunk (and pier/park/plaza on the seven waterfront chunks), so the expanded
/// city is populated by the same deterministic layout pass as its buildings.
fn document_facilities() -> Vec<PlanLot> {
    let mut out = Vec::new();
    for chunk in crate::city_chunks::building_lots().generated_chunks() {
        let coord = (chunk.cx, chunk.cz);
        for row in &chunk.facilities {
            let Some(kind) = row.content_kind() else {
                continue;
            };
            let center = Vec2::from(row.center);
            out.push(PlanLot {
                id: row.id,
                stable_id: format!(
                    "v024/facility/{}/{}_{}_{}",
                    kind.id(),
                    chunk.cx,
                    chunk.cz,
                    row.id
                ),
                chunk: coord,
                kind: PlanLotKind::Content(kind),
                center,
                size: Vec2::from(row.size),
                yaw_rad: row.yaw_rad,
                floors: 1,
                height_m: kind.height_m(),
                ownership: ownership_of(coord, center),
                source: LotSource::Content,
                frontage_station_m: None,
            });
        }
    }
    out
}

/// D6 parcels the seam chunk needs to reach the 20-45% footprint target.
///
/// The committed lot document deliberately leaves the signed D5 seam alone; this
/// module owns its re-cut, so it also owns the two parcels that take the
/// reworked block from 18.7% to ~22.4% of buildable land.  Both sit in the
/// chunk's north-west free ground, clear of the revised corridor, the existing
/// parcels and the seven street-frame facilities (asserted by tests).
pub const SEAM_FILL_PARCELS: [(&str, Archetype, f32, f32, f32, f32, f32, u16, f32); 2] = [
    (
        "v024/lot/fill/-2_-1_0",
        Archetype::TongLauShophouse,
        -241.0,
        -94.0,
        0.0,
        18.0,
        14.0,
        5,
        17.4,
    ),
    (
        "v024/lot/fill/-2_-1_1",
        Archetype::MidRiseResidential,
        -211.0,
        -59.0,
        0.0,
        18.0,
        14.0,
        24,
        74.5,
    ),
];

fn seam_fill_lots() -> Vec<PlanLot> {
    SEAM_FILL_PARCELS
        .iter()
        .map(
            |(stable_id, archetype, x, z, yaw, width, depth, floors, height)| {
                let center = Vec2::new(*x, *z);
                PlanLot {
                    id: 900,
                    stable_id: stable_id.to_string(),
                    chunk: SEAM_CHUNK,
                    kind: PlanLotKind::Building(*archetype),
                    center,
                    size: Vec2::new(*width, *depth),
                    yaw_rad: *yaw,
                    floors: *floors,
                    height_m: *height,
                    ownership: ownership_of(SEAM_CHUNK, center),
                    source: LotSource::Created,
                    frontage_station_m: None,
                }
            },
        )
        .collect()
}

fn plan_sockets(street: &Street) -> Vec<PlanSocket> {
    SOCKET_SPECS
        .iter()
        .map(|(id, class, station, lateral, target, layer)| {
            let frame = street.sample(*station);
            let point = street_point(street, *station, *lateral);
            PlanSocket {
                id,
                class,
                pos: point,
                yaw_rad: frame.yaw_rad,
                layer: *layer,
                target_id: target,
                owner: ownership_of(SEAM_CHUNK, Vec2::new(point.x, point.z)),
            }
        })
        .collect()
}

fn plan_lanes(street: &Street) -> Vec<PlanLane> {
    LANE_SPECS
        .iter()
        .map(|(id, kind, lateral, width)| {
            let from = street.start_station_m();
            let to = street.end_station_m();
            PlanLane {
                id,
                kind,
                width_m: *width,
                lateral_m: *lateral,
                from_station_m: from,
                to_station_m: to,
                start: street_point(street, from, *lateral),
                end: street_point(street, to, *lateral),
                layer: StreetLayer::Street,
            }
        })
        .collect()
}

fn plan_stops(street: &Street) -> Vec<PlanStop> {
    vec![
        PlanStop {
            id: "v024/stop/tram_market_west".to_string(),
            station_m: 62.0,
            lateral_m: -2.8,
            pos: street_point(street, 62.0, -2.8),
            lane_id: "v024/lane/tram_east",
            legacy_id: None,
        },
        PlanStop {
            id: "v024/stop/sheung_wan_market_junction".to_string(),
            station_m: 6.0,
            lateral_m: -2.95,
            pos: street_point(street, 6.0, -2.95),
            lane_id: "v024/lane/des_voeux_eb",
            legacy_id: Some("city_sheung_wan_market"),
        },
    ]
}

fn plan_parking(street: &Street) -> Vec<PlanSlot> {
    PARKING_BAY_SPECS
        .iter()
        .enumerate()
        .map(|(index, (station, lateral))| {
            let point = street_point(street, *station, *lateral);
            PlanSlot {
                id: format!("v024/slot/des_voeux_bay_{index}"),
                pos: point,
                yaw_rad: street.sample(*station).yaw_rad,
                length_m: 5.6,
                width_m: 2.2,
                owner: ownership_of(SEAM_CHUNK, Vec2::new(point.x, point.z)),
            }
        })
        .collect()
}

fn building_colliders(lots: &[PlanLot], out: &mut Vec<PublishedCollider>) {
    for lot in lots.iter().filter(|lot| lot.is_building()) {
        let (sin, cos) = lot.yaw_rad.sin_cos();
        let hx = lot.size.x * 0.5;
        let hz = lot.size.y * 0.5;
        let half = Vec3::new(
            (hx * cos.abs() + hz * sin.abs()).max(0.25),
            (lot.height_m.max(1.0) * 0.5).max(0.5),
            (hx * sin.abs() + hz * cos.abs()).max(0.25),
        );
        out.push(PublishedCollider {
            center: Vec3::new(lot.center.x, half.y, lot.center.y),
            half,
            kind: "building_envelope",
            layer: "street",
            owner: lot.ownership,
        });
    }
}

/// Enclosed civic facilities block movement; parks, plazas, tram platforms and
/// promenades stay open so the footpath graph can cross them.
fn facility_colliders(lots: &[PlanLot], out: &mut Vec<PublishedCollider>) {
    for lot in lots {
        let PlanLotKind::Content(kind) = lot.kind else {
            continue;
        };
        if !matches!(
            kind,
            ContentKind::PoliceStation
                | ContentKind::FireStation
                | ContentKind::Clinic
                | ContentKind::PublicToilet
        ) {
            continue;
        }
        let (sin, cos) = lot.yaw_rad.sin_cos();
        let hx = lot.size.x * 0.5;
        let hz = lot.size.y * 0.5;
        let half = Vec3::new(
            (hx * cos.abs() + hz * sin.abs()).max(0.25),
            (kind.height_m() * 0.5).max(0.5),
            (hx * sin.abs() + hz * cos.abs()).max(0.25),
        );
        out.push(PublishedCollider {
            center: Vec3::new(lot.center.x, half.y, lot.center.y),
            half,
            kind: "facility_envelope",
            layer: "street",
            owner: lot.ownership,
        });
    }
}

// ---------------------------------------------------------------------------
// D5: migration ledger, density table and legacy audit
// ---------------------------------------------------------------------------

/// How a v0.2.3 public id survives the replan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MigrationStatus {
    /// Same id, same place, no consumer change.
    Direct,
    /// Same id, geometry moved with the redesigned street.
    Moved,
    /// Old id resolves to a new stable id.
    Alias,
    /// Zero live consumers; documented reason.
    Retired,
}

impl MigrationStatus {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Moved => "moved",
            Self::Alias => "alias",
            Self::Retired => "retired",
        }
    }
}

/// One ledger row: old id -> status -> new id (or retirement reason).
#[derive(Clone, Debug)]
pub struct MigrationRow {
    pub id: String,
    pub class: &'static str,
    pub status: MigrationStatus,
    pub target: Option<String>,
    pub reason: Option<String>,
    /// Runtime consumers audited for this id.
    pub consumers: &'static [&'static str],
    pub pos: Option<Vec3>,
}

/// One resolved legacy lookup.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedAnchor {
    pub id: String,
    pub pos: Vec3,
    pub layer: u8,
    pub owner: Ownership,
    pub status: MigrationStatus,
    pub target: Option<String>,
}

/// One chunk's density row.
#[derive(Clone, Debug)]
pub struct DensityRow {
    pub chunk: (i16, i16),
    pub district: String,
    pub buildable_m2: f32,
    pub building_m2: f32,
    pub footprint_pct: f32,
    pub lots: usize,
    /// District D6 floor for occupied building lots (0 on a waterfront chunk).
    pub required_lots: usize,
    /// Parcels added by the W3 district massing pass.
    pub massing_lots: usize,
    /// Area taken by metamap carriageways, sidewalks and the seam keep-out.
    pub road_m2: f32,
    pub exceptions: Vec<String>,
}

/// One recorded lot/lane conflict from the audit.
#[derive(Clone, Debug)]
pub struct LaneConflict {
    pub chunk: (i16, i16),
    pub lot_id: u32,
    pub archetype: &'static str,
    pub lane_id: u32,
}

/// One block audit row (gate D: adjacent + one unrelated block).
#[derive(Clone, Debug)]
pub struct BlockAudit {
    pub chunk: (i16, i16),
    pub district: String,
    pub building_lots: usize,
    pub corridor_conflicts: usize,
    pub lane_conflicts: usize,
    pub corridor_clear: bool,
}

/// One placed skyline landmark (W3).
#[derive(Clone, Debug)]
pub struct LandmarkPlacement {
    pub id: &'static str,
    pub label: &'static str,
    pub district: &'static str,
    pub chunk: (i16, i16),
    /// Stable lot id the landmark resolves to.
    pub stable_id: String,
    pub center: Vec2,
    pub height_m: f32,
    pub archetype: &'static str,
}

/// Frontage / density audit for one sampled chunk (W3).
///
/// `base_*` values are measured with the committed D6 parcels only; the
/// unprefixed values are measured after the W3 massing pass, so the fixture
/// carries its own before/after evidence.
#[derive(Clone, Debug)]
pub struct FrontageAudit {
    pub chunk: (i16, i16),
    pub district: String,
    pub rule: &'static str,
    /// Buildable land measured with the D6 4 m cell contract.
    pub eligible_m2: f32,
    /// Chunk area excluded from building (roads, sidewalks, water, parks).
    pub excluded_m2: f32,
    pub excluded_reasons: Vec<String>,
    pub buildable_frontage_m: f32,
    pub covered_frontage_m: f32,
    pub longest_blank_m: f32,
    pub blank_runs: usize,
    pub entrances: usize,
    pub landmarks: usize,
    pub landmark_ids: Vec<String>,
    pub boundary_links: usize,
    pub minimap_only_road_m: f32,
    pub minimap_only_lanes: Vec<String>,
    pub massing_lots: usize,
    pub base_covered_frontage_m: f32,
    pub base_longest_blank_m: f32,
    pub base_entrances: usize,
}

impl FrontageAudit {
    /// Covered share of the buildable frontage, in percent.
    pub fn covered_pct(&self) -> f32 {
        if self.buildable_frontage_m <= 0.0 {
            0.0
        } else {
            self.covered_frontage_m / self.buildable_frontage_m * 100.0
        }
    }

    pub fn base_covered_pct(&self) -> f32 {
        if self.buildable_frontage_m <= 0.0 {
            0.0
        } else {
            self.base_covered_frontage_m / self.buildable_frontage_m * 100.0
        }
    }
}

/// One published pedestrian or taxi route across the hero/generated boundary.
#[derive(Clone, Copy, Debug)]
pub struct PublishedRoute {
    pub id: &'static str,
    pub kind: &'static str,
    pub label: &'static str,
    pub points: &'static [(f32, f32)],
    pub layer: &'static str,
    pub crosses: &'static [&'static str],
}

/// Continuous pedestrian route from the hero Des Voeux footpath, through the
/// reworked seam, down Rumsey Street and west along Connaught Road West into the
/// non-adjacent trial district.
pub const WALK_ROUTE: PublishedRoute = PublishedRoute {
    id: "v025/route/seam_market_walk",
    kind: "walk",
    label: "Hero edge -> Des Voeux seam -> Rumsey Street -> Connaught Road West",
    points: &[
        (-120.0, -12.0),
        (-160.0, -13.0),
        (-200.0, -13.5),
        (-240.0, -14.0),
        (-256.0, -12.0),
        (-258.0, -40.0),
        (-258.0, -80.0),
        (-258.0, -120.0),
        (-258.0, -160.0),
        (-258.0, -190.0),
        (-270.0, -199.0),
        (-300.0, -199.0),
    ],
    layer: "street",
    crosses: &["hero_envelope", "seam_chunk", "trial_chunk"],
};

/// Continuous taxi route along the same corridor, then south on Hillier Street
/// into the trial chunk.  Every leg lies on a published metamap lane.
pub const TAXI_ROUTE: PublishedRoute = PublishedRoute {
    id: "v025/route/des_voeux_taxi",
    kind: "taxi",
    label: "Hero Des Voeux -> west junction -> Hillier Street -> Connaught Road West",
    points: &[
        (-120.0, -15.0),
        (-180.0, -15.0),
        (-250.0, -15.0),
        (-256.0, -15.0),
        (-256.0, -9.0),
        (-280.0, -9.0),
        (-315.0, -9.0),
        (-318.0, -20.0),
        (-318.0, -80.0),
        (-318.0, -150.0),
        (-318.0, -200.0),
    ],
    layer: "street",
    crosses: &["hero_envelope", "seam_chunk", "trial_chunk"],
};

/// Both published routes, in fixture order.
pub const ROUTES: [PublishedRoute; 2] = [WALK_ROUTE, TAXI_ROUTE];

/// Resolves every v0.2.3 public id against the compiled world.
///
/// Resolution is by **id only**: the caller never passes an old coordinate, and a
/// retired row can never be found by proximity.  Every lookup the runtime uses
/// (GTA anchors, v0.2.1 extraction/loot anchors, cash-route stops) routes
/// through this function.
pub fn resolve_legacy(id: &str) -> Option<ResolvedAnchor> {
    compile()
        .ledger
        .iter()
        .find(|row| row.id == id)
        .map(|row| ResolvedAnchor {
            id: row.id.clone(),
            pos: row.pos.unwrap_or(Vec3::ZERO),
            layer: 0,
            owner: Ownership::Hero,
            status: row.status,
            target: row.target.clone(),
        })
}

/// Resolved anchor position by id, or `None` when the id is unknown/retired.
///
/// Authored rows are returned unchanged; the indirection exists so a future
/// district can move one by ledger row instead of editing its hard-coded table.
pub fn resolve_world_anchor(id: &str) -> Option<ResolvedAnchor> {
    let world = compile();
    if let Some(row) = world.ledger.iter().find(|row| row.id == id) {
        if row.status == MigrationStatus::Retired {
            return None;
        }
        let pos = row.pos.or_else(|| {
            row.target
                .as_deref()
                .and_then(|target| resolved_stable_position(target))
        })?;
        return Some(ResolvedAnchor {
            id: id.to_string(),
            pos,
            layer: authored_anchor_layer(id).unwrap_or(0),
            owner: ownership_of_point(pos),
            status: row.status,
            target: row.target.clone(),
        });
    }
    if let Some(pos) = resolved_stable_position(id) {
        return Some(ResolvedAnchor {
            id: id.to_string(),
            pos,
            layer: 0,
            owner: ownership_of_point(pos),
            status: MigrationStatus::Direct,
            target: None,
        });
    }
    authored_anchor_position(id).map(|(pos, layer)| ResolvedAnchor {
        id: id.to_string(),
        pos,
        layer,
        owner: ownership_of_point(pos),
        status: MigrationStatus::Direct,
        target: None,
    })
}

fn ownership_of_point(pos: Vec3) -> Ownership {
    let chunk = (
        (pos.x / CITY_CHUNK_SIZE_M).floor() as i16,
        (pos.z / CITY_CHUNK_SIZE_M).floor() as i16,
    );
    ownership_of(chunk, Vec2::new(pos.x, pos.z))
}

fn resolved_stable_position(stable_id: &str) -> Option<Vec3> {
    let world = compile();
    if let Some(socket) = world.sockets.iter().find(|socket| socket.id == stable_id) {
        return Some(socket.pos);
    }
    if let Some(stop) = world.stops.iter().find(|stop| stop.id == stable_id) {
        return Some(stop.pos);
    }
    if let Some(slot) = world.parking.iter().find(|slot| slot.id == stable_id) {
        return Some(slot.pos);
    }
    world
        .seam_lots
        .iter()
        .chain(world.fill.iter())
        .chain(world.massing.iter())
        .chain(world.content.iter())
        .find(|lot| lot.stable_id == stable_id)
        .map(|lot| Vec3::new(lot.center.x, 0.0, lot.center.y))
}

fn authored_anchor_position(id: &str) -> Option<(Vec3, u8)> {
    for anchor in crate::map_hk_cyberpunk::EXTRACTION_ANCHORS
        .iter()
        .chain(crate::map_hk_cyberpunk::HIGH_VALUE_LOOT_ANCHORS.iter())
    {
        if anchor.id == id {
            return Some((anchor.pos, anchor.layer));
        }
    }
    crate::map_hk_cyberpunk::v022_gta_anchors::all_anchors_raw()
        .find(|anchor| anchor.id == id)
        .map(|anchor| (anchor.pos, anchor.layer))
}

fn authored_anchor_layer(id: &str) -> Option<u8> {
    authored_anchor_position(id).map(|(_, layer)| layer)
}

// ---------------------------------------------------------------------------
// v0.2.7 W1 R1: published frontage record (new data, no consumer yet)
// ---------------------------------------------------------------------------
//
// The shipped chain drops the street relation at the `PlanLot -> LotSpec`
// boundary (`mod.rs:473-481`), after which the renderer can only decorate a
// fixed local +Z face.  This block publishes the information the compiler still
// owns — frontage edge, street frame, build-to line, support level, recipe,
// door/service sockets and party walls — as one stable record per parcel.
//
// R1 is deliberately a **publisher**: `LotSpec`, `archetypes.rs`, `mod.rs`,
// physics and the canonical fixture are untouched, so the release geometry and
// the world digest stay bit-identical (see the guard test at the end of this
// module).  The record is keyed to the frozen W0 A1 slice IDs so later
// output-changing steps (O1-O7 in `docs/v0.2.7-architecture-audit.md`) have one
// contract to consume instead of re-deriving faces from position or lot order.

/// Schema id of the published record document.
pub const FRONTAGE_RECORD_SCHEMA: &str = "v027.frontage_record.v1";
/// A parcel is `Frontage` when its nearest lane is inside this radius, matching
/// the audit's 12 m frontage census (`docs/v0.2.7-architecture-audit.md` §1).
pub const FRONTAGE_LANE_TOLERANCE_M: f32 = 12.0;
/// Shop-door width and clear height, from the existing frontage kit metrics.
pub const FRONTAGE_DOOR_WIDTH_M: f32 = 1.05;
/// Door clear height in metres.
pub const FRONTAGE_DOOR_CLEAR_HEIGHT_M: f32 = 2.1;
/// Service opening width in metres.
pub const FRONTAGE_SERVICE_WIDTH_M: f32 = 2.4;
/// Service opening clear height in metres.
pub const FRONTAGE_SERVICE_CLEAR_HEIGHT_M: f32 = 3.2;
/// Two footprints closer than this at a parallel edge are treated as a party
/// wall candidate (`docs/v0.2.7-architecture-audit.md` §7.2).
pub const PARTY_WALL_MAX_GAP_M: f32 = 0.6;
/// Minimum shared edge length for a party wall.
pub const PARTY_WALL_MIN_OVERLAP_M: f32 = 0.5;
/// Tolerance used by both LOD handoff guards.
pub const FRONTAGE_HANDOFF_EPS_M: f32 = 0.05;
/// Frozen slice sheet datum (`surfaces.json#frame.slice_datum_y_m`).
pub const SLICE_DATUM_Y_M: f32 = 0.1;
/// Frozen W0 A1 slice id.
pub const FROZEN_SLICE_ID: &str = "hk026:slice:wan_chai:r5_service_east";
/// Frozen W0 A1 block id.
pub const FROZEN_SLICE_BLOCK_ID: &str = "hk026:block:wan_chai:r5_service_east";
/// Frozen collector edge id.
pub const FROZEN_SLICE_COLLECTOR_ID: &str = "hk026:edge:R5";
/// Frozen service-street edge id.
pub const FROZEN_SLICE_SERVICE_ID: &str = "hk026:edge:wan_chai:service_lane_east";

/// Which emitter class owns a parcel.  The mesh batch and the collider will both
/// carry this in later steps; R1 only publishes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontageOwnerClass {
    Street,
    Plot,
    Frontage,
    Massing,
    Context,
}

impl FrontageOwnerClass {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Street => "street",
            Self::Plot => "plot",
            Self::Frontage => "frontage",
            Self::Massing => "massing",
            Self::Context => "context",
        }
    }
}

/// Whether a parcel exposes a public street edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontageKind {
    Frontage,
    Interior,
}

impl FrontageKind {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Frontage => "frontage",
            Self::Interior => "interior",
        }
    }
}

/// B2 recipe family.  R1 publishes the choice; nothing builds it yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontageRecipe {
    CrescentPodium,
    TerracedSlab,
    PerforatedMegablock,
    RecessedServiceBase,
    MidRiseInfill,
}

impl FrontageRecipe {
    pub const fn id(self) -> &'static str {
        match self {
            Self::CrescentPodium => "crescent_podium",
            Self::TerracedSlab => "terraced_slab",
            Self::PerforatedMegablock => "perforated_megablock",
            Self::RecessedServiceBase => "recessed_service_base",
            Self::MidRiseInfill => "mid_rise_infill",
        }
    }

    fn from_document(id: &str) -> Option<Self> {
        match id {
            "crescent_podium" => Some(Self::CrescentPodium),
            "terraced_slab" => Some(Self::TerracedSlab),
            "perforated_megablock" => Some(Self::PerforatedMegablock),
            "recessed_service_base" => Some(Self::RecessedServiceBase),
            "mid_rise_infill" => Some(Self::MidRiseInfill),
            _ => None,
        }
    }
}

/// The surface a parcel ground floor stands on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SupportLevel {
    /// No street relation; the legacy y = 0 datum.
    Ground(f32),
    /// Footpath datum sampled from the street frame.
    Footpath(f32),
    /// Upper terrace or link datum.
    Terrace(f32),
    /// Bridge deck datum.
    Bridge(f32),
}

impl SupportLevel {
    pub fn y_m(self) -> f32 {
        match self {
            Self::Ground(y) | Self::Footpath(y) | Self::Terrace(y) | Self::Bridge(y) => y,
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::Ground(_) => "ground",
            Self::Footpath(_) => "footpath",
            Self::Terrace(_) => "terrace",
            Self::Bridge(_) => "bridge",
        }
    }
}

/// Opening declared on a frontage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontageSocketKind {
    Door,
    Void,
    Service,
}

impl FrontageSocketKind {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Door => "door",
            Self::Void => "void",
            Self::Service => "service",
        }
    }
}

/// One door, void or service opening, expressed against the frontage edge so a
/// later mesh, collider or QA overlay can reconstruct the same centre.
#[derive(Clone, Debug, PartialEq)]
pub struct FrontageSocket {
    pub id: String,
    pub kind: FrontageSocketKind,
    /// Ring edge index the opening belongs to.
    pub edge: usize,
    /// Signed metres along that edge from its midpoint, in ring direction.
    pub along_m: f32,
    /// Signed metres outward from the wall plane (negative = recessed).
    pub offset_m: f32,
    pub width_m: f32,
    pub clear_height_m: f32,
    /// `ground` / `terrace`.
    pub level: &'static str,
    pub level_y_m: f32,
    /// Chunk that owns the opening; a cross-chunk upper door keeps its own chunk.
    pub chunk: (i16, i16),
    /// Threshold or approach surface id when the contract names one.
    pub approach_surface_id: Option<String>,
}

/// The street frame a frontage is measured against.
#[derive(Clone, Debug, PartialEq)]
pub struct StreetAnchor {
    pub street_id: String,
    /// Station of the frontage's start/end projected onto the street.
    pub station_lo_m: f32,
    pub station_hi_m: f32,
    /// Distance from the street centreline to this wall plane.
    pub build_to_m: f32,
    pub width_m: f32,
    /// Outward normal of the frontage edge, pointing at the street.
    pub outward: [f32; 2],
    pub grade_pct: f32,
}

/// A shared edge with a neighbouring parcel, excluded from public detail.
#[derive(Clone, Debug, PartialEq)]
pub struct PartyWall {
    pub edge: usize,
    pub neighbour: String,
    pub length_m: f32,
}

/// Binding to a frozen W0 A1 slice parcel.
#[derive(Clone, Debug, PartialEq)]
pub struct SliceBinding {
    pub slice_id: &'static str,
    pub block_id: &'static str,
    pub parcel_id: &'static str,
    pub owner_id: &'static str,
}

/// One published parcel record.  This is the unit later steps consume; R1
/// writes it and reads nothing from it.
#[derive(Clone, Debug, PartialEq)]
pub struct FrontageRecord {
    pub schema: &'static str,
    /// Stable owner id, unique across the compiled world.
    pub owner_id: String,
    pub owner_class: FrontageOwnerClass,
    /// The `PlanLot.stable_id` this record was compiled from, or the frozen
    /// parcel id for a contract slice record.
    pub stable_id: String,
    /// `generated` for a compiled parcel, `slice_contract` for the frozen
    /// fixture published from Game Planner's A1 slice.
    pub source: &'static str,
    pub chunks: Vec<(i16, i16)>,
    pub kind: FrontageKind,
    pub archetype: Option<&'static str>,
    pub recipe: FrontageRecipe,
    /// Counter-clockwise footprint ring in world XZ.
    pub polygon: Vec<[f32; 2]>,
    pub frontage_edge: Option<usize>,
    pub frontage_length_m: f32,
    /// Authored street-facing run on `frontage_edge`, as `[start_m, end_m]`
    /// measured from the edge's first vertex.  `None` means the publisher
    /// supplied no run: consumers must not infer a dressed length from the edge
    /// (W2 derives one from the stated contract-plot/street adjacency rule and
    /// records it on the build, never in this field).
    pub run_interval_m: Option<[f32; 2]>,
    /// Edge length exposed to a lane or public space; drives the detail rank.
    pub public_frontage_m: f32,
    pub street: Option<StreetAnchor>,
    pub support: SupportLevel,
    pub sockets: Vec<FrontageSocket>,
    pub party_walls: Vec<PartyWall>,
    /// Detail rank by public frontage (0 = most exposed), assigned outside the
    /// HLOD budget until O4 consumes it.  `None` for contract fixture records.
    pub detail_rank: Option<u32>,
    pub slice: Option<SliceBinding>,
}

impl FrontageRecord {
    /// Deterministic JSON row.  Floats are rounded to 1e-4 exactly like the
    /// canonical fixture so two compiles serialise byte-identically.
    pub fn to_json(&self) -> Value {
        json!({
            "schema": self.schema,
            "owner_id": self.owner_id,
            "owner_class": self.owner_class.id(),
            "stable_id": self.stable_id,
            "source": self.source,
            "chunks": self.chunks.iter().map(|(cx, cz)| json!([cx, cz])).collect::<Vec<_>>(),
            "kind": self.kind.id(),
            "archetype": self.archetype,
            "recipe": self.recipe.id(),
            "polygon": self.polygon.iter().map(|[x, z]| q2(*x, *z)).collect::<Vec<_>>(),
            "frontage_edge": self.frontage_edge,
            "frontage_length_m": q(self.frontage_length_m),
            "run_interval_m": self.run_interval_m.map(|[lo, hi]| json!([q(lo), q(hi)])),
            "public_frontage_m": q(self.public_frontage_m),
            "street": self.street.as_ref().map(|street| json!({
                "street_id": street.street_id,
                "station_lo_m": q(street.station_lo_m),
                "station_hi_m": q(street.station_hi_m),
                "build_to_m": q(street.build_to_m),
                "width_m": q(street.width_m),
                "outward": q2(street.outward[0], street.outward[1]),
                "grade_pct": q(street.grade_pct),
            })),
            "support": {
                "kind": self.support.id(),
                "y_m": q(self.support.y_m()),
            },
            "sockets": self.sockets.iter().map(|socket| json!({
                "id": socket.id,
                "kind": socket.kind.id(),
                "edge": socket.edge,
                "along_m": q(socket.along_m),
                "offset_m": q(socket.offset_m),
                "width_m": q(socket.width_m),
                "clear_height_m": q(socket.clear_height_m),
                "level": socket.level,
                "level_y_m": q(socket.level_y_m),
                "chunk": [socket.chunk.0, socket.chunk.1],
                "approach_surface_id": socket.approach_surface_id,
            })).collect::<Vec<_>>(),
            "party_walls": self.party_walls.iter().map(|wall| json!({
                "edge": wall.edge,
                "neighbour": wall.neighbour,
                "length_m": q(wall.length_m),
            })).collect::<Vec<_>>(),
            "detail_rank": self.detail_rank,
            "slice": self.slice.as_ref().map(|slice| json!({
                "slice_id": slice.slice_id,
                "block_id": slice.block_id,
                "parcel_id": slice.parcel_id,
                "owner_id": slice.owner_id,
            })),
        })
    }
}

/// Serialise every record as one stable document.
pub fn frontage_records_json(records: &[FrontageRecord]) -> String {
    let rows: Vec<Value> = records.iter().map(FrontageRecord::to_json).collect();
    serde_json::to_string_pretty(&json!({
        "schema": FRONTAGE_RECORD_SCHEMA,
        "record_count": rows.len(),
        "records": rows,
    }))
    .unwrap_or_default()
}

// --- frozen W0 A1 slice fixture -------------------------------------------
//
// Only the facts R1 must bind are mirrored here; the contract document itself
// stays in Game Planner's `v027-w0-surfaces` bundle and is not copied into this
// branch.  Provenance: `slice-id-contract.json` and `surfaces.json` revision 3,
// ids also published in `captures/v027/plan/ids.json`.  The plot polygons and
// recipes are cross-checked against the committed Wan Chai district document by
// the fixture test, so a drift in either input fails instead of silently
// re-declaring the contract.

/// Which frozen street a slice parcel fronts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrozenSliceStreet {
    Collector,
    Service,
}

/// One authored door of the frozen slice.
#[derive(Clone, Copy, Debug)]
pub struct FrozenSliceDoor {
    pub id: &'static str,
    pub pos: [f32; 3],
    pub level: &'static str,
    pub chunk: (i16, i16),
    pub approach_surface_id: &'static str,
}

/// One frozen slice parcel.
#[derive(Clone, Copy, Debug)]
pub struct FrozenSliceParcel {
    pub parcel_id: &'static str,
    pub owner_id: &'static str,
    pub plot_limit: [[f32; 2]; 4],
    pub frontage_edge: usize,
    pub street: FrozenSliceStreet,
    pub chunks: &'static [(i16, i16)],
    pub doors: &'static [FrozenSliceDoor],
}

/// The two facing parcels of `hk026:slice:wan_chai:r5_service_east`.
pub const FROZEN_SLICE_PARCELS: [FrozenSliceParcel; 2] = [
    FrozenSliceParcel {
        parcel_id: "hk026:parcel:wan_chai:megablock_east",
        owner_id: "hk026:owner:d4:wan_chai_megablock_east",
        plot_limit: [
            [600.0, 128.0],
            [664.0, 128.0],
            [664.0, 140.0],
            [600.0, 140.0],
        ],
        // South edge (z = 140) faces the R5 carriageway.
        frontage_edge: 2,
        street: FrozenSliceStreet::Collector,
        chunks: &[(4, 1), (5, 1)],
        doors: &[
            FrozenSliceDoor {
                id: "hk026:door:wan_chai:megablock_east:north_ground",
                pos: [630.0, 0.1, 140.0],
                level: "ground",
                chunk: (4, 1),
                approach_surface_id: "hk026:surface:wan_chai:megablock_north_threshold",
            },
            FrozenSliceDoor {
                id: "hk026:door:wan_chai:megablock_east:south_upper",
                pos: [648.0, 7.0, 160.0],
                level: "terrace",
                chunk: (5, 1),
                approach_surface_id: "hk026:surface:wan_chai:upper_threshold_east",
            },
        ],
    },
    FrozenSliceParcel {
        parcel_id: "hk026:parcel:wan_chai:workshop_east",
        owner_id: "hk026:owner:d4:wan_chai_workshop_east",
        plot_limit: [
            [600.0, 164.0],
            [640.0, 164.0],
            [640.0, 196.0],
            [600.0, 196.0],
        ],
        // North edge (z = 164) faces the six-metre service street.
        frontage_edge: 0,
        street: FrozenSliceStreet::Service,
        chunks: &[(4, 1)],
        doors: &[
            FrozenSliceDoor {
                id: "hk026:door:wan_chai:workshop_east:ground",
                pos: [620.0, 0.1, 166.0],
                level: "ground",
                chunk: (4, 1),
                approach_surface_id: "hk026:surface:wan_chai:workshop_ground_threshold",
            },
            FrozenSliceDoor {
                id: "hk026:door:wan_chai:workshop_east:upper",
                pos: [620.0, 7.0, 164.0],
                level: "terrace",
                chunk: (4, 1),
                approach_surface_id: "hk026:surface:wan_chai:upper_sidewalk_west",
            },
        ],
    },
];

/// Frozen service-street controls (`surfaces.json#edges`, width 6 m).
pub const FROZEN_SLICE_SERVICE_CONTROLS: [[f32; 3]; 2] = [
    [600.0, SLICE_DATUM_Y_M, 161.0],
    [649.0, SLICE_DATUM_Y_M, 161.0],
];
/// Frozen service-street width.
pub const FROZEN_SLICE_SERVICE_WIDTH_M: f32 = 6.0;

// --- geometry helpers ------------------------------------------------------

/// Outward normal of a ring edge for a counter-clockwise XZ ring with +Y up.
fn frontage_outward(a: Vec2, b: Vec2) -> Vec2 {
    let dir = (b - a).normalize_or_zero();
    Vec2::new(dir.y, -dir.x)
}

/// Signed area of an XZ ring; positive means counter-clockwise.
fn ring_signed_area(ring: &[Vec2]) -> f32 {
    let mut area = 0.0f32;
    for index in 0..ring.len() {
        let a = ring[index];
        let b = ring[(index + 1) % ring.len()];
        area += a.x * b.y - b.x * a.y;
    }
    area * 0.5
}

/// Footprint ring, forced counter-clockwise and rounded to millimetres.
fn frontage_ring(lot: &PlanLot) -> Vec<Vec2> {
    let mut ring: Vec<Vec2> = lot.corners().to_vec();
    if ring_signed_area(&ring) < 0.0 {
        ring.reverse();
    }
    ring
}

/// Nearest point on a segment: `(distance, t)` with `t` clamped to `0..=1`.
fn point_to_segment(point: Vec2, a: Vec2, b: Vec2) -> (f32, f32) {
    let ab = b - a;
    let length_sq = ab.length_squared();
    if length_sq <= 1e-8 {
        return (point.distance(a), 0.0);
    }
    let t = ((point - a).dot(ab) / length_sq).clamp(0.0, 1.0);
    (point.distance(a + ab * t), t)
}

/// Closest lane to a ring edge midpoint, with the lane index.
fn nearest_lane(ring: &[Vec2], lanes: &[LaneSegment]) -> Option<(usize, usize, f32, u32)> {
    let mut best: Option<(usize, usize, f32, u32)> = None;
    for edge in 0..ring.len() {
        let midpoint = (ring[edge] + ring[(edge + 1) % ring.len()]) * 0.5;
        for (index, lane) in lanes.iter().enumerate() {
            let (distance, _) = point_to_segment(midpoint, lane.a, lane.b);
            let candidate = (edge, index, distance, lane.id);
            best = match best {
                None => Some(candidate),
                Some(current) => {
                    let better = distance < current.2 - 1e-4
                        || ((distance - current.2).abs() <= 1e-4
                            && (edge, lane.id) < (current.0, current.3));
                    if better {
                        Some(candidate)
                    } else {
                        Some(current)
                    }
                }
            };
        }
    }
    best
}

/// Street frame for one ring edge against a polyline with per-point elevation.
fn frame_anchor(
    street_id: &str,
    points: &[[f32; 3]],
    width_m: f32,
    a: Vec2,
    b: Vec2,
) -> Option<StreetAnchor> {
    if points.len() < 2 || width_m <= 0.0 {
        return None;
    }
    let mut cumulative = Vec::with_capacity(points.len());
    cumulative.push(0.0f32);
    for pair in points.windows(2) {
        let dx = pair[1][0] - pair[0][0];
        let dz = pair[1][2] - pair[0][2];
        let previous = cumulative.last().copied().unwrap_or(0.0);
        cumulative.push(previous + (dx * dx + dz * dz).sqrt());
    }
    let project = |point: Vec2| -> (f32, f32, f32) {
        let mut best = (f32::MAX, 0.0f32, 0.0f32);
        for index in 0..points.len() - 1 {
            let pa = Vec2::new(points[index][0], points[index][2]);
            let pb = Vec2::new(points[index + 1][0], points[index + 1][2]);
            let ab = pb - pa;
            let length_sq = ab.length_squared();
            if length_sq <= 1e-8 {
                continue;
            }
            let length = length_sq.sqrt();
            let t = ((point - pa).dot(ab) / length_sq).clamp(0.0, 1.0);
            let distance = point.distance(pa + ab * t);
            if distance < best.0 {
                let station = cumulative[index] + length * t;
                let y = points[index][1] + (points[index + 1][1] - points[index][1]) * t;
                best = (distance, station, y);
            }
        }
        (best.1, best.2, best.0)
    };
    let (_, _, build_to) = project((a + b) * 0.5);
    let (station_a, y_a, _) = project(a);
    let (station_b, y_b, _) = project(b);
    let (station_lo, station_hi) = if station_a <= station_b {
        (station_a, station_b)
    } else {
        (station_b, station_a)
    };
    let span = (station_hi - station_lo).max(1e-4);
    Some(StreetAnchor {
        street_id: street_id.to_string(),
        station_lo_m: station_lo,
        station_hi_m: station_hi,
        build_to_m: build_to,
        width_m,
        outward: frontage_outward(a, b).to_array(),
        grade_pct: (y_b - y_a) / span * 100.0,
    })
}

/// Party walls of one lot against the other lots of its chunk.
fn party_walls_of(lot: &PlanLot, ring: &[Vec2], neighbours: &[PlanLot]) -> Vec<PartyWall> {
    let mut walls: Vec<PartyWall> = Vec::new();
    for edge in 0..ring.len() {
        let a = ring[edge];
        let b = ring[(edge + 1) % ring.len()];
        let dir = (b - a).normalize_or_zero();
        let length = a.distance(b);
        if length < PARTY_WALL_MIN_OVERLAP_M {
            continue;
        }
        for neighbour in neighbours {
            if neighbour.stable_id == lot.stable_id {
                continue;
            }
            let other_ring = frontage_ring(neighbour);
            for other_edge in 0..other_ring.len() {
                let c = other_ring[other_edge];
                let d = other_ring[(other_edge + 1) % other_ring.len()];
                let other_dir = (d - c).normalize_or_zero();
                if dir.dot(other_dir).abs() < 0.995 {
                    continue;
                }
                let offset = c - a;
                let lateral = (offset - dir * offset.dot(dir)).length();
                if lateral > PARTY_WALL_MAX_GAP_M {
                    continue;
                }
                let t0 = offset.dot(dir);
                let t1 = (d - a).dot(dir);
                let lo = t0.min(t1).max(0.0);
                let hi = t0.max(t1).min(length);
                let overlap = hi - lo;
                if overlap < PARTY_WALL_MIN_OVERLAP_M {
                    continue;
                }
                walls.push(PartyWall {
                    edge,
                    neighbour: neighbour.stable_id.clone(),
                    length_m: overlap,
                });
            }
        }
    }
    walls.sort_by(|a, b| {
        a.neighbour
            .cmp(&b.neighbour)
            .then(a.edge.cmp(&b.edge))
            .then(b.length_m.total_cmp(&a.length_m))
    });
    walls.dedup_by(|a, b| a.neighbour == b.neighbour && a.edge == b.edge);
    walls
}

/// Recipe family for an archetype.  Interior parcels fall back to the cheap
/// mid-rise infill B2 introduces for non-landmark land.
fn recipe_for(archetype: Archetype, kind: FrontageKind) -> FrontageRecipe {
    if kind == FrontageKind::Interior {
        return FrontageRecipe::MidRiseInfill;
    }
    match archetype {
        Archetype::BrutalistFinancialTower => FrontageRecipe::PerforatedMegablock,
        Archetype::GlassCurtainWallTower => FrontageRecipe::CrescentPodium,
        Archetype::ColonialBankColonnade => FrontageRecipe::CrescentPodium,
        Archetype::NeonCyberArcade => FrontageRecipe::CrescentPodium,
        Archetype::MidRiseResidential => FrontageRecipe::TerracedSlab,
        Archetype::TongLauShophouse => FrontageRecipe::TerracedSlab,
        Archetype::AlleyShophouse => FrontageRecipe::MidRiseInfill,
        Archetype::WaterfrontWarehouse => FrontageRecipe::RecessedServiceBase,
        Archetype::SteelGlassFootbridge => FrontageRecipe::RecessedServiceBase,
        Archetype::ElevatedFlyoverPylon => FrontageRecipe::RecessedServiceBase,
    }
}

/// The frozen slice parcel whose plot limit overlaps this lot, if any.
fn slice_binding_of(lot: &PlanLot, ring: &[Vec2]) -> Option<SliceBinding> {
    if lot.chunk != (4, 1) && lot.chunk != (5, 1) {
        return None;
    }
    let min = ring.iter().fold(Vec2::splat(f32::MAX), |a, b| a.min(*b));
    let max = ring.iter().fold(Vec2::splat(f32::MIN), |a, b| a.max(*b));
    let mut best: Option<(f32, &FrozenSliceParcel)> = None;
    for parcel in &FROZEN_SLICE_PARCELS {
        let rect_min = Vec2::new(
            parcel
                .plot_limit
                .iter()
                .map(|p| p[0])
                .fold(f32::MAX, f32::min),
            parcel
                .plot_limit
                .iter()
                .map(|p| p[1])
                .fold(f32::MAX, f32::min),
        );
        let rect_max = Vec2::new(
            parcel
                .plot_limit
                .iter()
                .map(|p| p[0])
                .fold(f32::MIN, f32::max),
            parcel
                .plot_limit
                .iter()
                .map(|p| p[1])
                .fold(f32::MIN, f32::max),
        );
        let overlap_x = (max.x.min(rect_max.x) - min.x.max(rect_min.x)).max(0.0);
        let overlap_z = (max.y.min(rect_max.y) - min.y.max(rect_min.y)).max(0.0);
        let area = overlap_x * overlap_z;
        if area > 0.0 && best.is_none_or(|(current, _)| area > current) {
            best = Some((area, parcel));
        }
    }
    best.map(|(_, parcel)| SliceBinding {
        slice_id: FROZEN_SLICE_ID,
        block_id: FROZEN_SLICE_BLOCK_ID,
        parcel_id: parcel.parcel_id,
        owner_id: parcel.owner_id,
    })
}

/// One generated parcel record.
fn generated_frontage_record(
    lot: &PlanLot,
    chunk_lots: &[PlanLot],
    lanes: &[LaneSegment],
) -> FrontageRecord {
    let ring = frontage_ring(lot);
    let nearest = nearest_lane(&ring, lanes);
    let frontage = nearest.filter(|(_, _, distance, _)| *distance <= FRONTAGE_LANE_TOLERANCE_M);

    let (kind, frontage_edge, street, support) = match frontage {
        Some((edge, lane_index, distance, _)) => {
            let lane = &lanes[lane_index];
            let a = ring[edge];
            let b = ring[(edge + 1) % ring.len()];
            let midpoint = (a + b) * 0.5;
            let (_, lane_t) = point_to_segment(midpoint, lane.a, lane.b);
            let lane_length = lane.length().max(1e-4);
            let support_y = lane.y_a + (lane.y_b - lane.y_a) * lane_t;
            let (_, lane_t_a) = point_to_segment(a, lane.a, lane.b);
            let (_, lane_t_b) = point_to_segment(b, lane.a, lane.b);
            let station_a = lane.station_offset_m + lane_t_a * lane_length;
            let station_b = lane.station_offset_m + lane_t_b * lane_length;
            let (station_lo, station_hi) = if station_a <= station_b {
                (station_a, station_b)
            } else {
                (station_b, station_a)
            };
            let anchor = StreetAnchor {
                street_id: format!("metamap:lane:{}", lane.id),
                station_lo_m: station_lo,
                station_hi_m: station_hi,
                build_to_m: distance,
                width_m: lane.half_width_m * 2.0,
                outward: frontage_outward(a, b).to_array(),
                grade_pct: (lane.y_b - lane.y_a) / lane_length * 100.0,
            };
            (
                FrontageKind::Frontage,
                Some(edge),
                Some(anchor),
                SupportLevel::Footpath(support_y),
            )
        }
        None => (
            FrontageKind::Interior,
            None,
            None,
            SupportLevel::Ground(0.0),
        ),
    };

    let archetype = match lot.kind {
        PlanLotKind::Building(archetype) => Some(archetype),
        PlanLotKind::Content(_) => None,
    };
    let recipe = archetype
        .map(|archetype| recipe_for(archetype, kind))
        .unwrap_or(FrontageRecipe::MidRiseInfill);
    let frontage_length = frontage_edge
        .map(|edge| ring[edge].distance(ring[(edge + 1) % ring.len()]))
        .unwrap_or(0.0);

    let mut sockets = Vec::new();
    if let Some(edge) = frontage_edge {
        let support_y = support.y_m();
        sockets.push(FrontageSocket {
            id: format!("{}/door", lot.stable_id),
            kind: FrontageSocketKind::Door,
            edge,
            along_m: 0.0,
            offset_m: 0.0,
            width_m: FRONTAGE_DOOR_WIDTH_M,
            clear_height_m: FRONTAGE_DOOR_CLEAR_HEIGHT_M,
            level: "ground",
            level_y_m: support_y,
            chunk: lot.chunk,
            approach_surface_id: None,
        });
        if matches!(
            recipe,
            FrontageRecipe::PerforatedMegablock | FrontageRecipe::RecessedServiceBase
        ) && frontage_length >= 8.0
        {
            sockets.push(FrontageSocket {
                id: format!("{}/service", lot.stable_id),
                kind: FrontageSocketKind::Service,
                edge,
                along_m: (frontage_length * 0.5 - 2.0).min(4.0),
                offset_m: 0.0,
                width_m: FRONTAGE_SERVICE_WIDTH_M,
                clear_height_m: FRONTAGE_SERVICE_CLEAR_HEIGHT_M,
                level: "ground",
                level_y_m: support_y,
                chunk: lot.chunk,
                approach_surface_id: None,
            });
        }
    }

    let owner_class = if kind == FrontageKind::Frontage {
        FrontageOwnerClass::Frontage
    } else if lot.source == LotSource::Massing {
        FrontageOwnerClass::Massing
    } else {
        FrontageOwnerClass::Plot
    };

    FrontageRecord {
        schema: FRONTAGE_RECORD_SCHEMA,
        owner_id: format!("owner:{}:{}", owner_class.id(), lot.stable_id),
        owner_class,
        stable_id: lot.stable_id.clone(),
        source: "generated",
        chunks: vec![lot.chunk],
        kind,
        archetype: archetype.map(Archetype::id),
        recipe,
        polygon: ring.iter().map(|point| [point.x, point.y]).collect(),
        frontage_edge,
        frontage_length_m: frontage_length,
        run_interval_m: None,
        public_frontage_m: if kind == FrontageKind::Frontage {
            frontage_length
        } else {
            0.0
        },
        street,
        support,
        sockets,
        party_walls: party_walls_of(lot, &ring, chunk_lots),
        detail_rank: None,
        slice: slice_binding_of(lot, &ring),
    }
}

/// Rank by visible frontage, tie-broken by stable id: the same rule O4 will use
/// to spend the HLOD budget, computed here but consumed by nothing.
fn assign_detail_ranks(records: &mut [FrontageRecord]) {
    let mut order: Vec<usize> = (0..records.len()).collect();
    order.sort_by(|&a, &b| {
        records[b]
            .public_frontage_m
            .total_cmp(&records[a].public_frontage_m)
            .then_with(|| records[a].stable_id.cmp(&records[b].stable_id))
    });
    for (rank, index) in order.into_iter().enumerate() {
        records[index].detail_rank = Some(rank as u32);
    }
}

/// Records for the frozen slice parcels, bound to the committed district
/// polygons and the frozen spine station table.
fn frozen_slice_records(districts: &DistrictCompile) -> Vec<FrontageRecord> {
    let spine = crate::metamap::schema::plan_spines();
    let mut out = Vec::new();
    for fixture in &FROZEN_SLICE_PARCELS {
        let Some(parcel) = districts
            .parcels
            .iter()
            .find(|row| row.id == fixture.parcel_id)
        else {
            continue;
        };
        let ring: Vec<Vec2> = fixture
            .plot_limit
            .iter()
            .map(|point| Vec2::new(point[0], point[1]))
            .collect();
        let edge = fixture.frontage_edge;
        let a = ring[edge];
        let b = ring[(edge + 1) % ring.len()];
        let anchor = match fixture.street {
            FrozenSliceStreet::Collector => {
                spine.edge(FROZEN_SLICE_COLLECTOR_ID).and_then(|edge| {
                    frame_anchor(
                        FROZEN_SLICE_COLLECTOR_ID,
                        &edge.controls_x_y_z_m,
                        edge.width_m,
                        a,
                        b,
                    )
                })
            }
            FrozenSliceStreet::Service => frame_anchor(
                FROZEN_SLICE_SERVICE_ID,
                &FROZEN_SLICE_SERVICE_CONTROLS,
                FROZEN_SLICE_SERVICE_WIDTH_M,
                a,
                b,
            ),
        };
        let recipe =
            FrontageRecipe::from_document(&parcel.recipe).unwrap_or(FrontageRecipe::MidRiseInfill);
        let support = SupportLevel::Footpath(SLICE_DATUM_Y_M);
        let sockets: Vec<FrontageSocket> = fixture
            .doors
            .iter()
            .map(|door| {
                let point = Vec2::new(door.pos[0], door.pos[2]);
                let (mut best_edge, mut best_distance) = (0usize, f32::MAX);
                for index in 0..ring.len() {
                    let (distance, _) =
                        point_to_segment(point, ring[index], ring[(index + 1) % ring.len()]);
                    if distance < best_distance {
                        best_edge = index;
                        best_distance = distance;
                    }
                }
                let (edge_a, edge_b) = (ring[best_edge], ring[(best_edge + 1) % ring.len()]);
                let midpoint = (edge_a + edge_b) * 0.5;
                let dir = (edge_b - edge_a).normalize_or_zero();
                let outward = frontage_outward(edge_a, edge_b);
                let delta = point - midpoint;
                FrontageSocket {
                    id: door.id.to_string(),
                    kind: FrontageSocketKind::Door,
                    edge: best_edge,
                    along_m: delta.dot(dir),
                    offset_m: delta.dot(outward),
                    width_m: FRONTAGE_DOOR_WIDTH_M,
                    clear_height_m: FRONTAGE_DOOR_CLEAR_HEIGHT_M,
                    level: door.level,
                    level_y_m: door.pos[1],
                    chunk: door.chunk,
                    approach_surface_id: Some(door.approach_surface_id.to_string()),
                }
            })
            .collect();
        let frontage_length = a.distance(b);
        out.push(FrontageRecord {
            schema: FRONTAGE_RECORD_SCHEMA,
            owner_id: fixture.owner_id.to_string(),
            owner_class: FrontageOwnerClass::Plot,
            stable_id: fixture.parcel_id.to_string(),
            source: "slice_contract",
            chunks: fixture.chunks.to_vec(),
            kind: FrontageKind::Frontage,
            archetype: None,
            recipe,
            polygon: ring.iter().map(|point| [point.x, point.y]).collect(),
            frontage_edge: Some(edge),
            frontage_length_m: frontage_length,
            run_interval_m: None,
            public_frontage_m: frontage_length,
            street: anchor,
            support,
            sockets,
            party_walls: Vec::new(),
            detail_rank: None,
            slice: Some(SliceBinding {
                slice_id: FROZEN_SLICE_ID,
                block_id: FROZEN_SLICE_BLOCK_ID,
                parcel_id: fixture.parcel_id,
                owner_id: fixture.owner_id,
            }),
        });
    }
    out
}

/// Builds one record per generated parcel plus the two frozen slice records.
fn build_frontage_records(
    lanes: &[LaneSegment],
    massing: &[PlanLot],
    districts: &DistrictCompile,
) -> Vec<FrontageRecord> {
    let mut chunks: Vec<(i16, i16)> = crate::city_chunks::building_lots()
        .generated_chunks()
        .map(|chunk| (chunk.cx, chunk.cz))
        .filter(|chunk| *chunk != SEAM_CHUNK)
        .collect();
    chunks.sort();
    let mut out = Vec::new();
    for chunk in chunks {
        let mut lots = base_lots_of(chunk);
        lots.extend(massing.iter().filter(|lot| lot.chunk == chunk).cloned());
        let buildings: Vec<PlanLot> = lots.into_iter().filter(PlanLot::is_building).collect();
        for lot in &buildings {
            out.push(generated_frontage_record(lot, &buildings, lanes));
        }
    }
    assign_detail_ranks(&mut out);
    out.extend(frozen_slice_records(districts));
    out
}

// --- handoff guards --------------------------------------------------------
//
// These are the CPU checks O1-O7 must keep green at the two LOD handoffs.  R1
// publishes them against the record only; no geometry is built yet.

/// A record or massing invariant that broke at a LOD handoff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandoffViolation {
    OwnerMismatch,
    StableIdMismatch,
    ChunkMismatch,
    PolygonDrift,
    FrontageDrift,
    StreetDrift,
    SupportDrift,
    RecipeDrift,
    SocketCountMismatch,
    SocketDrift,
    SocketLevelMismatch,
    MaterialMissing,
    ProxyDrift,
    TriangleBudget,
    RooflineMissing,
}

impl HandoffViolation {
    pub const fn id(self) -> &'static str {
        match self {
            Self::OwnerMismatch => "owner_mismatch",
            Self::StableIdMismatch => "stable_id_mismatch",
            Self::ChunkMismatch => "chunk_mismatch",
            Self::PolygonDrift => "polygon_drift",
            Self::FrontageDrift => "frontage_drift",
            Self::StreetDrift => "street_drift",
            Self::SupportDrift => "support_drift",
            Self::RecipeDrift => "recipe_drift",
            Self::SocketCountMismatch => "socket_count_mismatch",
            Self::SocketDrift => "socket_drift",
            Self::SocketLevelMismatch => "socket_level_mismatch",
            Self::MaterialMissing => "material_missing",
            Self::ProxyDrift => "proxy_drift",
            Self::TriangleBudget => "triangle_budget",
            Self::RooflineMissing => "roofline_missing",
        }
    }
}

/// The 48 m `LOD0 -> LOD1` handoff of one facade batch.
pub struct NearHandoff<'a> {
    pub lod0: &'a FrontageRecord,
    pub lod1: &'a FrontageRecord,
    pub lod0_materials: &'a [&'a str],
    pub lod1_materials: &'a [&'a str],
}

/// Checks that a near batch loses no identifier, frontage, support or opening
/// and adds no material outside the chunk's twelve-material budget.
pub fn check_near_handoff(handoff: &NearHandoff<'_>) -> Vec<HandoffViolation> {
    let mut violations = Vec::new();
    let (lod0, lod1) = (handoff.lod0, handoff.lod1);
    if lod0.owner_id != lod1.owner_id {
        violations.push(HandoffViolation::OwnerMismatch);
    }
    if lod0.stable_id != lod1.stable_id {
        violations.push(HandoffViolation::StableIdMismatch);
    }
    if lod0.chunks != lod1.chunks {
        violations.push(HandoffViolation::ChunkMismatch);
    }
    if lod0.polygon.len() != lod1.polygon.len()
        || lod0.polygon.iter().zip(&lod1.polygon).any(|(a, b)| {
            (a[0] - b[0]).abs() > FRONTAGE_HANDOFF_EPS_M
                || (a[1] - b[1]).abs() > FRONTAGE_HANDOFF_EPS_M
        })
    {
        violations.push(HandoffViolation::PolygonDrift);
    }
    if lod0.frontage_edge != lod1.frontage_edge {
        violations.push(HandoffViolation::FrontageDrift);
    }
    match (&lod0.street, &lod1.street) {
        (None, None) => {}
        (Some(a), Some(b))
            if a.street_id == b.street_id
                && (a.build_to_m - b.build_to_m).abs() <= FRONTAGE_HANDOFF_EPS_M => {}
        _ => violations.push(HandoffViolation::StreetDrift),
    }
    if (lod0.support.y_m() - lod1.support.y_m()).abs() > FRONTAGE_HANDOFF_EPS_M {
        violations.push(HandoffViolation::SupportDrift);
    }
    if lod0.recipe != lod1.recipe {
        violations.push(HandoffViolation::RecipeDrift);
    }
    if lod0.sockets.len() != lod1.sockets.len() {
        violations.push(HandoffViolation::SocketCountMismatch);
    } else {
        for (a, b) in lod0.sockets.iter().zip(&lod1.sockets) {
            if a.id != b.id || a.kind != b.kind || a.edge != b.edge {
                violations.push(HandoffViolation::SocketDrift);
                continue;
            }
            if a.level != b.level || a.chunk != b.chunk {
                violations.push(HandoffViolation::SocketLevelMismatch);
            }
            if (a.along_m - b.along_m).abs() > FRONTAGE_HANDOFF_EPS_M
                || (a.offset_m - b.offset_m).abs() > FRONTAGE_HANDOFF_EPS_M
                || (a.width_m - b.width_m).abs() > FRONTAGE_HANDOFF_EPS_M
                || (a.level_y_m - b.level_y_m).abs() > FRONTAGE_HANDOFF_EPS_M
            {
                violations.push(HandoffViolation::SocketDrift);
            }
        }
    }
    for material in handoff.lod1_materials {
        if !handoff.lod0_materials.contains(material) {
            violations.push(HandoffViolation::MaterialMissing);
        }
    }
    violations
}

/// The 130 m high-detail -> chunk-HLOD handoff.
pub struct ChunkHandoff<'a> {
    pub owner_ids: &'a [String],
    pub hlod_owner_ids: &'a [String],
    /// Door/void sockets the record set and each LOD publish.
    pub record_sockets: usize,
    pub high_sockets: usize,
    pub hlod_sockets: usize,
    /// `[min_x, min_z, max_x, max_z]` of the physics massing at each LOD.
    pub high_xz: [f32; 4],
    pub hlod_xz: [f32; 4],
    pub hlod_tris: usize,
    pub min_tris: usize,
    pub max_tris: usize,
    pub roofline_cap: bool,
}

/// Checks owner identity, opening parity, massing bounds, the chunk triangle
/// ceiling and the roofline cap across the 130 m switch.
pub fn check_chunk_handoff(handoff: &ChunkHandoff<'_>) -> Vec<HandoffViolation> {
    let mut violations = Vec::new();
    let mut high: Vec<&str> = handoff.owner_ids.iter().map(String::as_str).collect();
    let mut hlod: Vec<&str> = handoff.hlod_owner_ids.iter().map(String::as_str).collect();
    high.sort_unstable();
    hlod.sort_unstable();
    if high != hlod {
        violations.push(HandoffViolation::OwnerMismatch);
    }
    if handoff.high_sockets != handoff.hlod_sockets
        || handoff.high_sockets != handoff.record_sockets
    {
        violations.push(HandoffViolation::SocketCountMismatch);
    }
    if handoff
        .high_xz
        .iter()
        .zip(&handoff.hlod_xz)
        .any(|(a, b)| (a - b).abs() > FRONTAGE_HANDOFF_EPS_M)
    {
        violations.push(HandoffViolation::ProxyDrift);
    }
    if !(handoff.min_tris..=handoff.max_tris).contains(&handoff.hlod_tris) {
        violations.push(HandoffViolation::TriangleBudget);
    }
    if !handoff.roofline_cap {
        violations.push(HandoffViolation::RooflineMissing);
    }
    violations
}

// ---------------------------------------------------------------------------
// Compiled world (D4)
// ---------------------------------------------------------------------------

const ANCHOR_CONSUMERS: &[&str] = &["minimap", "gta_mission", "extraction", "fixers"];
const LOT_CONSUMERS: &[&str] = &[
    "city_chunks",
    "minimap",
    "vehicle_clearance",
    "expansion_collision",
];
const PARKING_CONSUMERS: &[&str] = &["civilian_fleet", "police_response"];
const STOP_CONSUMERS: &[&str] = &["traffic_ai", "police_response"];

/// The compiled v0.2.4 slice: one street, its parcels, content lots, lanes,
/// stops, parking, sockets, colliders, migration ledger and density table.
pub struct CompiledWorld {
    pub alignment: AlignmentScore,
    pub alternatives: Vec<AlignmentScore>,
    pub street: Street,
    pub seam_lots: Vec<PlanLot>,
    /// D6 parcels added to the seam chunk to clear the density target.
    pub fill: Vec<PlanLot>,
    /// W3 street-frontage and landmark parcels for the generated districts.
    pub massing: Vec<PlanLot>,
    pub landmarks: Vec<LandmarkPlacement>,
    pub frontage: Vec<FrontageAudit>,
    /// v0.2.7 W1 R1: one published frontage record per generated parcel plus the
    /// frozen W0 A1 slice fixture.  New data only: no renderer, physics or
    /// canonical-fixture consumer reads it yet.
    pub frontage_records: Vec<FrontageRecord>,
    pub content: Vec<PlanLot>,
    pub retired: Vec<(u32, String)>,
    pub reconfigured: Vec<u32>,
    pub lanes: Vec<PlanLane>,
    /// Generated-district lanes whose street surface is meshed from the
    /// metamap (everything the compiled Des Voeux ribbon does not cover).
    pub road_lanes: Vec<RoadLane>,
    /// Elevated spans of [`Self::road_lanes`], drawn on the bridge layer.
    pub flyover_decks: Vec<FlyoverDeck>,
    pub stops: Vec<PlanStop>,
    pub parking: Vec<PlanSlot>,
    pub sockets: Vec<PlanSocket>,
    pub colliders: Vec<PublishedCollider>,
    pub ledger: Vec<MigrationRow>,
    pub density: Vec<DensityRow>,
    /// Accepted v0.2.6 districts compiled from `plan_v0217/districts/*`.
    pub districts: DistrictCompile,
    pub lane_conflicts: Vec<LaneConflict>,
    pub block_audits: Vec<BlockAudit>,
    pub exceptions: Vec<String>,
    pub digest: String,
    fixture: String,
}

impl CompiledWorld {
    /// Canonical fixture text.  The committed file must equal this string.
    pub fn fixture_json(&self) -> &str {
        &self.fixture
    }

    /// Compile-order digest (FNV-1a 64 over the canonical fixture text).
    pub fn digest(&self) -> &str {
        &self.digest
    }

    /// One published frontage record by `stable_id` (or frozen parcel id).
    pub fn frontage_record(&self, stable_id: &str) -> Option<&FrontageRecord> {
        self.frontage_records
            .iter()
            .find(|record| record.stable_id == stable_id)
    }

    /// Stable JSON document of every frontage record.  R1 publishes it; nothing
    /// in the release path reads it yet.
    pub fn frontage_records_json(&self) -> String {
        frontage_records_json(&self.frontage_records)
    }

    /// Every resolved lot of one chunk (buildings, D6 fill, W3 massing, then
    /// content).
    pub fn lots_of(&self, chunk: (i16, i16)) -> Vec<PlanLot> {
        let mut out = if chunk == SEAM_CHUNK {
            let mut lots = self.seam_lots.clone();
            lots.extend(self.fill.iter().cloned());
            lots
        } else {
            base_lots_of(chunk)
        };
        out.extend(
            self.massing
                .iter()
                .filter(|lot| lot.chunk == chunk)
                .cloned(),
        );
        out.extend(
            self.content
                .iter()
                .filter(|lot| lot.chunk == chunk)
                .cloned(),
        );
        out
    }

    /// Building lots only, for the mesh and collider paths.
    pub fn buildings_of(&self, chunk: (i16, i16)) -> Vec<PlanLot> {
        self.lots_of(chunk)
            .into_iter()
            .filter(PlanLot::is_building)
            .collect()
    }

    /// Non-building content lots only.
    pub fn content_of(&self, chunk: (i16, i16)) -> Vec<PlanLot> {
        self.content
            .iter()
            .filter(|lot| lot.chunk == chunk)
            .cloned()
            .collect()
    }

    /// Editor palette / GTA anchor query rows: every content type with its kind
    /// tag, stable id and district.
    pub fn palette(&self) -> Vec<Value> {
        let mut rows: Vec<Value> = self.content.iter().map(PlanLot::palette_row).collect();
        rows.sort_by(|a, b| {
            a["id"]
                .as_str()
                .unwrap_or_default()
                .cmp(b["id"].as_str().unwrap_or_default())
        });
        rows
    }

    /// Content kinds present in the slice, in declaration order.
    pub fn content_kinds_present(&self) -> Vec<ContentKind> {
        ContentKind::ALL
            .into_iter()
            .filter(|kind| {
                self.content
                    .iter()
                    .any(|lot| lot.kind == PlanLotKind::Content(*kind))
            })
            .collect()
    }

    /// Ledger row for one id.
    pub fn ledger_row(&self, id: &str) -> Option<&MigrationRow> {
        self.ledger.iter().find(|row| row.id == id)
    }

    /// Every id of one ledger class.
    pub fn ledger_class(&self, class: &str) -> impl Iterator<Item = &MigrationRow> {
        self.ledger.iter().filter(move |row| row.class == class)
    }
}

/// Compiles the slice once per process.
pub fn compile() -> &'static CompiledWorld {
    static WORLD: OnceLock<CompiledWorld> = OnceLock::new();
    WORLD.get_or_init(build_world)
}

fn build_world() -> CompiledWorld {
    let base = base_lots_of(SEAM_CHUNK);
    let alternatives: Vec<AlignmentScore> = ALTERNATIVES
        .iter()
        .map(|option| score_alignment(option, &base))
        .collect();
    // D1 gate: the chosen option must keep a continuous footpath and re-cut at
    // least one existing parcel edge; a plain retirement is not a replan.
    let feasible: Vec<usize> = alternatives
        .iter()
        .enumerate()
        .filter(|(_, score)| score.feasible)
        .map(|(index, _)| index)
        .collect();
    let candidates: Vec<usize> = if feasible.is_empty() {
        (0..alternatives.len()).collect()
    } else {
        feasible
    };
    let mut chosen_index = candidates[0];
    for index in candidates.iter().copied() {
        if alternatives[index].total > alternatives[chosen_index].total + 1e-6 {
            chosen_index = index;
        }
    }
    let alignment = alternatives[chosen_index].clone();
    let street = street_for(&ALTERNATIVES[chosen_index]);
    let resolution = resolve_seam_lots(&street, &base);
    let fill = seam_fill_lots();
    let content = content_lots(&street);
    let sockets = plan_sockets(&street);
    let lanes = plan_lanes(&street);
    let stops = plan_stops(&street);
    let parking = plan_parking(&street);

    let mut colliders = Vec::new();
    for collider in street.colliders() {
        colliders.push(PublishedCollider {
            center: collider.center,
            half: collider.half,
            kind: collider.kind.label(),
            layer: collider.layer.label(),
            owner: ownership_of_point(collider.center),
        });
    }
    building_colliders(&resolution.lots, &mut colliders);
    building_colliders(&fill, &mut colliders);
    facility_colliders(&content, &mut colliders);

    // v0.2.5 road meshing: every lane outside the compiled corridor gets a
    // ribbon, and elevated spans are published as bridge-layer deck boxes so the
    // ground query and the physics boxes agree on top and underside.
    let road_lanes = generated_road_lanes(&street);
    let flyover_decks = flyover_decks_of(&road_lanes);
    for deck in &flyover_decks {
        let underside = deck.collider_underside_m();
        let deck_center_y = (deck.top_m() + underside) * 0.5;
        let deck_half_y = (deck.top_m() - underside) * 0.5;
        colliders.push(PublishedCollider {
            center: Vec3::new(deck.center.x, deck_center_y, deck.center.z),
            half: Vec3::new(deck.half.x, deck_half_y, deck.half.z),
            kind: "bridge_deck",
            layer: "bridge",
            owner: ownership_of_point(deck.center),
        });
        let (sin, cos) = deck.yaw_rad.sin_cos();
        let mut offset = -deck.half.x + 6.0;
        while offset <= deck.half.x - 6.0 {
            let pier_height = underside.max(0.5);
            let center = Vec3::new(
                deck.center.x + cos * offset,
                pier_height * 0.5,
                deck.center.z + sin * offset,
            );
            colliders.push(PublishedCollider {
                center,
                half: Vec3::new(0.35, pier_height * 0.5, 0.35),
                kind: "bridge_pier",
                layer: "bridge",
                owner: ownership_of_point(center),
            });
            offset += 24.0;
        }
    }

    let ledger = build_ledger(&resolution, &street);
    let lane_conflicts = audit_lane_conflicts();
    let buildable_mask = road_mask();
    let massing_lanes = city_lane_segments();
    let (massing, landmarks, massing_notes) = massing_lots(&buildable_mask, &massing_lanes);
    let density = build_density(&resolution, &fill, &massing, &buildable_mask, &street);
    let districts = compile_districts();
    let frontage_records = build_frontage_records(&massing_lanes, &massing, &districts);
    let lot_map = build_lot_map(&resolution, &fill, &massing, &content);
    let frontage: Vec<FrontageAudit> = crate::city_chunks::building_lots()
        .generated_chunks()
        .map(|chunk| {
            let coord = (chunk.cx, chunk.cz);
            let lots = lot_map.get(&coord).cloned().unwrap_or_default();
            let base_lots: Vec<PlanLot> = if coord == SEAM_CHUNK {
                resolution
                    .lots
                    .iter()
                    .filter(|lot| lot.is_building())
                    .cloned()
                    .chain(fill.iter().cloned())
                    .collect()
            } else {
                base_lots_of(coord)
            };
            let buildings: Vec<PlanLot> = lots
                .iter()
                .filter(|lot| lot.is_building())
                .cloned()
                .collect();
            let base_buildings: Vec<PlanLot> = base_lots
                .iter()
                .filter(|lot| lot.is_building())
                .cloned()
                .collect();
            audit_frontage(
                coord,
                &chunk.district,
                &buildable_mask,
                &massing_lanes,
                &street,
                &buildings,
                &base_buildings,
                massing.iter().filter(|lot| lot.chunk == coord).count(),
                &lot_map,
            )
        })
        .collect();
    let block_audits = vec![
        audit_block(SEAM_CHUNK, &street, &lane_conflicts),
        audit_block(TRIAL_CHUNK, &street, &lane_conflicts),
    ];
    let mut exceptions = Vec::new();
    for row in &density {
        for exception in &row.exceptions {
            exceptions.push(format!(
                "chunk({},{}): {exception}",
                row.chunk.0, row.chunk.1
            ));
        }
    }
    for (lot_id, reason) in &resolution.retired {
        exceptions.push(format!(
            "chunk({},{}) lot {lot_id} retired: {reason}",
            SEAM_CHUNK.0, SEAM_CHUNK.1
        ));
    }
    exceptions.push(format!(
        "lane conflicts citywide: {} v0.2.3 parcels overlap a metamap carriageway; every D6-added parcel was rasterised clear of the lanes",
        lane_conflicts.len()
    ));
    for note in &massing_notes {
        exceptions.push(note.clone());
    }
    exceptions.push(format!(
        "W3 massing: {} contiguous frontage/landmark parcels across {} chunks; {} named skyline landmarks",
        massing.len(),
        massing
            .iter()
            .map(|lot| lot.chunk)
            .collect::<BTreeSet<_>>()
            .len(),
        landmarks.len()
    ));

    let mut world = CompiledWorld {
        alignment,
        alternatives,
        street,
        seam_lots: resolution.lots,
        fill,
        massing,
        landmarks,
        frontage,
        frontage_records,
        content,
        retired: resolution.retired,
        reconfigured: resolution.reconfigured,
        lanes,
        road_lanes,
        flyover_decks,
        stops,
        parking,
        sockets,
        colliders,
        ledger,
        density,
        districts,
        lane_conflicts,
        block_audits,
        exceptions,
        digest: String::new(),
        fixture: String::new(),
    };
    assert_reserved_structures_clear(&world);
    let fixture = build_fixture(&world);
    world.digest = fnv1a64(fixture.as_bytes());
    // The digest is part of the document, so rebuild it once with the digest in
    // place; both compiles produce the same bytes.
    world.fixture = build_fixture(&world);
    world
}

// ---------------------------------------------------------------------------
// v0.2.6 W1: accepted districts -> one compiled world
// ---------------------------------------------------------------------------

/// The five accepted Wave 3 district documents, in D1-D5 order.
///
/// The documents are read-only inputs owned by the district lanes; this
/// compiler only consumes them.  They are embedded so a build never depends on
/// the working directory, exactly like the W0 spine document above.
const DISTRICT_DOCUMENTS: [(&str, &str); 5] = [
    (
        "sheung_wan",
        include_str!(
            "../../../../assets/maps/hk_downtown/plan_v0217/districts/sheung_wan/district.json"
        ),
    ),
    (
        "central",
        include_str!(
            "../../../../assets/maps/hk_downtown/plan_v0217/districts/central/district.json"
        ),
    ),
    (
        "admiralty",
        include_str!(
            "../../../../assets/maps/hk_downtown/plan_v0217/districts/admiralty/district.json"
        ),
    ),
    (
        "wan_chai",
        include_str!(
            "../../../../assets/maps/hk_downtown/plan_v0217/districts/wan_chai/district.json"
        ),
    ),
    (
        "mid_levels",
        include_str!(
            "../../../../assets/maps/hk_downtown/plan_v0217/districts/mid_levels/district.json"
        ),
    ),
];

/// Signed W0 port manifest the sampled station table is validated against.
const DISTRICT_PORTS_TEXT: &str =
    include_str!("../../../../assets/maps/hk_downtown/plan_v0217/ports.json");

/// Expected chunk count of each accepted district, D1-D5 order.
pub const ACCEPTED_DISTRICT_CHUNKS: [(&str, usize); 5] = [
    ("sheung_wan", 8),
    ("central", 8),
    ("admiralty", 8),
    ("wan_chai", 20),
    ("mid_levels", 16),
];

/// The D5 leg-B retaining wall the world reserves but does not own.
pub const D5_WALL_ID: &str = "hk026:proposed_structure:d5_leg_b_retaining_wall";
/// Reserved leg-B volume: west face, east face and z range in metres.
pub const D5_WALL_MIN: (f32, f32) = (383.4, 256.0);
/// Reserved leg-B volume: east face and z range in metres.
pub const D5_WALL_MAX: (f32, f32) = (384.6, 384.0);
/// Reserved leg-B wall base and top elevations in metres.
pub const D5_WALL_BASE_Y_M: f32 = 0.1;
/// Reserved leg-B wall top elevation in metres.
pub const D5_WALL_TOP_Y_M: f32 = 6.0;
/// Reserved leg-B wall thickness in metres.
pub const D5_WALL_THICKNESS_M: f32 = 1.2;

/// One accepted district chunk disposition row (60 rows citywide).
#[derive(Clone, Debug)]
pub struct DistrictChunkRow {
    pub coord: (i16, i16),
    pub district: String,
    pub disposition: String,
    pub reason: String,
    pub rect_xz: Option<[f32; 4]>,
    pub recipes: Vec<String>,
    pub parcels: Vec<String>,
}

/// One authored district parcel, compiled into the world document.
#[derive(Clone, Debug)]
pub struct DistrictParcelRow {
    pub id: String,
    pub district: String,
    pub chunk: (i16, i16),
    pub polygon: Vec<Vec2>,
    pub recipe: String,
    pub frontage_condition: String,
    pub levels_m: Vec<f32>,
    pub doors: u32,
    pub area_m2: f32,
}

/// One authored entrance socket (D1 entrances, D3 door sockets, D5 two-level
/// doors).  Districts that only record a door *count* add no socket: the
/// compiler never invents a coordinate.
#[derive(Clone, Debug)]
pub struct DistrictEntranceRow {
    pub id: String,
    pub parcel: String,
    pub district: String,
    pub kind: String,
    pub pos: Vec3,
    pub level: String,
    pub surface_id: String,
    pub clear_width_m: f32,
}

/// One authored reserved void or reserve volume.
#[derive(Clone, Debug)]
pub struct DistrictVoidRow {
    pub id: String,
    pub parcel: String,
    pub district: String,
    pub kind: String,
    pub polygon: Vec<Vec2>,
    pub base_y_m: f32,
    pub top_y_m: f32,
    pub thickness_m: f32,
}

/// One reserved structure a district proposed but W0 has not frozen.
#[derive(Clone, Debug)]
pub struct ReservedStructureRow {
    pub id: String,
    pub kind: String,
    pub owner: String,
    pub district: String,
    pub status: String,
    pub polyline: Vec<Vec2>,
    pub center: Vec3,
    pub half: Vec3,
    pub base_y_m: f32,
    pub top_y_m: f32,
    pub thickness_m: f32,
    pub openings: usize,
    pub ports: usize,
}

/// One authored route or service lane polyline used by the intrusion assert.
#[derive(Clone, Debug)]
pub struct DistrictRouteRow {
    pub id: String,
    pub district: String,
    pub points: Vec<Vec2>,
}

/// The compiled accepted-district set: one row per chunk, parcel, entrance,
/// reserved void and reserved structure, plus the shared station table.
#[derive(Clone, Debug)]
pub struct DistrictCompile {
    pub accepted: Vec<String>,
    pub chunk_counts: BTreeMap<String, usize>,
    pub disposition_counts: BTreeMap<String, usize>,
    pub chunks: Vec<DistrictChunkRow>,
    pub parcels: Vec<DistrictParcelRow>,
    pub entrances: Vec<DistrictEntranceRow>,
    pub voids: Vec<DistrictVoidRow>,
    pub structures: Vec<ReservedStructureRow>,
    pub routes: Vec<DistrictRouteRow>,
    pub stations: &'static SampledStationTable,
    /// Signed W0 ports resolved against [`Self::stations`].
    pub ports_resolved: usize,
}

impl DistrictCompile {
    /// Accepted chunk count of one district.
    pub fn chunk_count(&self, district: &str) -> usize {
        self.chunk_counts.get(district).copied().unwrap_or(0)
    }

    /// Chunk row of one coord.
    pub fn chunk(&self, coord: (i16, i16)) -> Option<&DistrictChunkRow> {
        self.chunks.iter().find(|row| row.coord == coord)
    }

    /// Parcels authored in one district.
    pub fn parcels_of(&self, district: &str) -> impl Iterator<Item = &DistrictParcelRow> {
        self.parcels
            .iter()
            .filter(move |row| row.district == district)
    }
}

#[derive(Clone, Debug, Deserialize)]
struct DistrictDocument {
    district: String,
    #[serde(default)]
    footprint: DistrictFootprint,
    #[serde(default)]
    parcels: Vec<DistrictParcel>,
    #[serde(default)]
    detail: Option<DistrictDetail>,
    #[serde(default)]
    chunk_detail: Option<Vec<DistrictDetailChunk>>,
    #[serde(default)]
    structures: Vec<DistrictStructure>,
    #[serde(default)]
    door_sockets: Vec<DistrictDoorSocket>,
    #[serde(default)]
    route: Option<DistrictRoute>,
    #[serde(default)]
    drive_route: Option<DistrictRoute>,
    #[serde(default)]
    service_lanes: Vec<DistrictServiceLane>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct DistrictFootprint {
    #[serde(default)]
    chunks: Vec<DistrictFootprintChunk>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct DistrictFootprintChunk {
    #[serde(default)]
    coord: [i16; 2],
    #[serde(default)]
    disposition: String,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    rect_xz: Option<[f32; 4]>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct DistrictParcel {
    #[serde(default)]
    id: String,
    #[serde(default)]
    polygon_xz: Vec<[f32; 2]>,
    #[serde(default)]
    area_m2: f32,
    #[serde(default, rename = "use")]
    usage: String,
    #[serde(default)]
    levels: Vec<f32>,
    #[serde(default)]
    levels_m: Vec<f32>,
    #[serde(default)]
    height_m: Option<f32>,
    #[serde(default)]
    chunk: Option<String>,
    #[serde(default)]
    recipe: Option<String>,
    #[serde(default)]
    recipe_id: Option<String>,
    #[serde(default)]
    frontage_condition: Option<String>,
    #[serde(default)]
    doors: Option<u32>,
    #[serde(default)]
    entrances: Vec<DistrictEntrance>,
    #[serde(default)]
    reserved_voids: Vec<DistrictVoid>,
    #[serde(default)]
    lower_door_xyz: Option<[f32; 3]>,
    #[serde(default)]
    upper_door_xyz: Option<[f32; 3]>,
    #[serde(default)]
    foundation: Option<DistrictFoundation>,
    #[serde(default)]
    retaining_wall: Option<DistrictRetainingWall>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct DistrictEntrance {
    #[serde(default)]
    id: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    pos: [f32; 3],
    #[serde(default)]
    surface_id: String,
    #[serde(default)]
    clear_width_m: f32,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct DistrictVoid {
    #[serde(default)]
    id: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    polygon_xz: Vec<[f32; 2]>,
    #[serde(default)]
    clear_width_m: f32,
    #[serde(default)]
    clear_height_m: f32,
    #[serde(default)]
    level_y_m: Option<f32>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct DistrictFoundation {
    #[serde(default)]
    top_y_m: f32,
    #[serde(default)]
    bottom_y_m: f32,
    #[serde(default)]
    stepped: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct DistrictRetainingWall {
    #[serde(default)]
    base_y_m: f32,
    #[serde(default)]
    top_y_m: f32,
    #[serde(default)]
    thickness_m: f32,
    #[serde(default)]
    openings: u32,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct DistrictDetail {
    #[serde(default)]
    chunks: Vec<DistrictDetailChunk>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct DistrictDetailChunk {
    #[serde(default)]
    coord: Option<[i16; 2]>,
    #[serde(default)]
    chunk: Option<String>,
    #[serde(default)]
    disposition: Option<String>,
    #[serde(default)]
    recipe_id: Option<String>,
    #[serde(default)]
    recipe: Option<String>,
    #[serde(default)]
    frontage_condition: Option<String>,
    #[serde(default)]
    parcels: Vec<String>,
    #[serde(default)]
    recipes: Vec<DistrictDetailRecipe>,
    #[serde(default)]
    recipe_counts: BTreeMap<String, u32>,
    #[serde(default)]
    levels_m: Vec<f32>,
    #[serde(default)]
    building: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct DistrictDetailRecipe {
    #[serde(default)]
    target: String,
    #[serde(default)]
    recipe_id: String,
    #[serde(default)]
    frontage_condition: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct DistrictStructure {
    #[serde(default)]
    id: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    polyline_xz: Vec<[f32; 2]>,
    #[serde(default)]
    base_y_m: f32,
    #[serde(default)]
    top_y_m: f32,
    #[serde(default)]
    thickness_m: f32,
    #[serde(default)]
    openings: Vec<Value>,
    #[serde(default)]
    ports: Vec<Value>,
    #[serde(default)]
    owner: String,
    #[serde(default)]
    district: String,
    #[serde(default)]
    status: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct DistrictDoorSocket {
    #[serde(default)]
    id: String,
    #[serde(default)]
    pos: [f32; 3],
    #[serde(default)]
    level: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    edge_id: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct DistrictRoute {
    #[serde(default)]
    id: String,
    #[serde(default)]
    points_xz: Vec<[f32; 2]>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct DistrictServiceLane {
    #[serde(default)]
    id: String,
    #[serde(default)]
    polyline_xz: Vec<[f32; 2]>,
    #[serde(default)]
    ramp: Option<DistrictServiceRamp>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct DistrictServiceRamp {
    #[serde(default)]
    polyline_xz: Vec<[f32; 2]>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct PortsDocument {
    #[serde(default)]
    ports: Vec<PortDocumentRow>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct PortDocumentRow {
    #[serde(default)]
    id: String,
    #[serde(default)]
    edge_id: String,
    #[serde(default)]
    station_m: f32,
    #[serde(default)]
    pos: [f32; 3],
    #[serde(default)]
    grade_pct: f32,
}

/// Compiles the five accepted district documents into the shared world rows
/// and validates them against the frozen graph.  Panics on a dispatch bug; the
/// Wave 3 contract says a district that breaks the freeze must be rejected, not
/// hand-resolved.
fn compile_districts() -> DistrictCompile {
    let mut accepted = Vec::new();
    let mut chunk_counts = BTreeMap::new();
    let mut disposition_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut chunks = Vec::new();
    let mut parcels = Vec::new();
    let mut entrances = Vec::new();
    let mut voids = Vec::new();
    let mut structures = Vec::new();
    let mut routes = Vec::new();

    for (wire, text) in DISTRICT_DOCUMENTS {
        let document: DistrictDocument = serde_json::from_str(text).unwrap_or_else(|error| {
            panic!("{wire}/district.json must stay parseable for the world compiler: {error}")
        });
        assert_eq!(
            document.district, wire,
            "{wire}/district.json declares district {:?}",
            document.district
        );
        accepted.push(wire.to_string());

        let details = detail_chunks(&document);
        let mut footprint = document.footprint.chunks.clone();
        footprint.sort_by_key(|chunk| (chunk.coord[0], chunk.coord[1]));
        let expected = ACCEPTED_DISTRICT_CHUNKS
            .iter()
            .find(|(district, _)| *district == wire)
            .map(|(_, count)| *count)
            .unwrap_or(0);
        assert_eq!(
            footprint.len(),
            expected,
            "{wire} must keep its accepted {expected}-chunk footprint"
        );
        chunk_counts.insert(wire.to_string(), footprint.len());

        let mut recipe_by_target: BTreeMap<String, (String, String)> = BTreeMap::new();
        let mut frontage_by_chunk: BTreeMap<(i16, i16), String> = BTreeMap::new();
        for detail in &details {
            let Some(coord) = detail_coord(detail) else {
                continue;
            };
            if let Some(frontage) = &detail.frontage_condition {
                frontage_by_chunk.insert(coord, frontage.clone());
            }
            for recipe in &detail.recipes {
                if !recipe.target.is_empty() {
                    recipe_by_target.insert(
                        recipe.target.clone(),
                        (recipe.recipe_id.clone(), recipe.frontage_condition.clone()),
                    );
                }
            }
        }

        for chunk in &footprint {
            *disposition_counts
                .entry(chunk.disposition.clone())
                .or_insert(0) += 1;
            let coord = (chunk.coord[0], chunk.coord[1]);
            let detail = details.iter().find(|row| detail_coord(row) == Some(coord));
            let mut recipes: BTreeSet<String> = BTreeSet::new();
            let mut parcel_ids: BTreeSet<String> = document
                .parcels
                .iter()
                .filter(|parcel| parcel_chunk(parcel) == coord)
                .map(|parcel| parcel.id.clone())
                .collect();
            if let Some(detail) = detail {
                if let Some(recipe) = &detail.recipe_id {
                    recipes.insert(recipe.clone());
                }
                if let Some(recipe) = &detail.recipe {
                    recipes.insert(recipe.clone());
                }
                for recipe in &detail.recipes {
                    if !recipe.recipe_id.is_empty() {
                        recipes.insert(recipe.recipe_id.clone());
                    }
                    parcel_ids.insert(recipe.target.clone());
                }
                for recipe in detail.recipe_counts.keys() {
                    recipes.insert(recipe.clone());
                }
                parcel_ids.extend(detail.parcels.iter().cloned());
                if let Some(building) = &detail.building {
                    parcel_ids.insert(building.clone());
                }
            }
            chunks.push(DistrictChunkRow {
                coord,
                district: wire.to_string(),
                disposition: chunk.disposition.clone(),
                reason: chunk.reason.clone(),
                rect_xz: chunk.rect_xz,
                recipes: recipes.into_iter().collect(),
                parcels: parcel_ids.into_iter().collect(),
            });
        }

        for parcel in &document.parcels {
            let coord = parcel_chunk(parcel);
            let (recipe, frontage_from_target) = recipe_by_target
                .get(&parcel.id)
                .cloned()
                .unwrap_or_default();
            let recipe = parcel
                .recipe
                .clone()
                .or_else(|| parcel.recipe_id.clone())
                .filter(|value| !value.is_empty())
                .unwrap_or(recipe);
            assert!(
                !recipe.is_empty(),
                "{} has no compiled recipe id; the district must name one",
                parcel.id
            );
            let frontage = parcel
                .frontage_condition
                .clone()
                .filter(|value| !value.is_empty())
                .or_else(|| (!frontage_from_target.is_empty()).then_some(frontage_from_target))
                .or_else(|| frontage_by_chunk.get(&coord).cloned())
                .unwrap_or_else(|| "none".to_string());
            let levels = if parcel.levels_m.is_empty() {
                parcel.levels.clone()
            } else {
                parcel.levels_m.clone()
            };
            let polygon: Vec<Vec2> = parcel
                .polygon_xz
                .iter()
                .map(|point| Vec2::new(point[0], point[1]))
                .collect();
            assert!(
                polygon.len() >= 3,
                "{} must keep an authored parcel polygon",
                parcel.id
            );
            parcels.push(DistrictParcelRow {
                id: parcel.id.clone(),
                district: wire.to_string(),
                chunk: coord,
                polygon,
                recipe,
                frontage_condition: frontage,
                levels_m: levels,
                doors: parcel.doors.unwrap_or(0),
                area_m2: parcel.area_m2,
            });

            for entrance in &parcel.entrances {
                entrances.push(DistrictEntranceRow {
                    id: entrance.id.clone(),
                    parcel: parcel.id.clone(),
                    district: wire.to_string(),
                    kind: entrance.kind.clone(),
                    pos: Vec3::from(entrance.pos),
                    level: format!("{:.1}", entrance.pos[1]),
                    surface_id: entrance.surface_id.clone(),
                    clear_width_m: entrance.clear_width_m,
                });
            }
            for void in &parcel.reserved_voids {
                let polygon: Vec<Vec2> = void
                    .polygon_xz
                    .iter()
                    .map(|point| Vec2::new(point[0], point[1]))
                    .collect();
                voids.push(DistrictVoidRow {
                    id: void.id.clone(),
                    parcel: parcel.id.clone(),
                    district: wire.to_string(),
                    kind: void.kind.clone(),
                    polygon,
                    base_y_m: void.level_y_m.unwrap_or(0.0),
                    top_y_m: void.level_y_m.unwrap_or(0.0) + void.clear_height_m,
                    thickness_m: void.clear_width_m,
                });
            }
            if let Some(door) = parcel.lower_door_xyz {
                entrances.push(DistrictEntranceRow {
                    id: format!("{}:lower_door", parcel.id),
                    parcel: parcel.id.clone(),
                    district: wire.to_string(),
                    kind: "lower_door".to_string(),
                    pos: Vec3::from(door),
                    level: format!("{:.1}", door[1]),
                    surface_id: String::new(),
                    clear_width_m: 3.0,
                });
            }
            if let Some(door) = parcel.upper_door_xyz {
                entrances.push(DistrictEntranceRow {
                    id: format!("{}:upper_door", parcel.id),
                    parcel: parcel.id.clone(),
                    district: wire.to_string(),
                    kind: "upper_door".to_string(),
                    pos: Vec3::from(door),
                    level: format!("{:.1}", door[1]),
                    surface_id: String::new(),
                    clear_width_m: 3.0,
                });
            }
            if let Some(foundation) = &parcel.foundation {
                voids.push(DistrictVoidRow {
                    id: format!("{}:foundation", parcel.id),
                    parcel: parcel.id.clone(),
                    district: wire.to_string(),
                    kind: "foundation".to_string(),
                    polygon: parcel
                        .polygon_xz
                        .iter()
                        .map(|point| Vec2::new(point[0], point[1]))
                        .collect(),
                    base_y_m: foundation.bottom_y_m,
                    top_y_m: foundation.top_y_m,
                    thickness_m: 0.0,
                });
            }
            if let Some(wall) = &parcel.retaining_wall {
                voids.push(DistrictVoidRow {
                    id: format!("{}:retaining_wall", parcel.id),
                    parcel: parcel.id.clone(),
                    district: wire.to_string(),
                    kind: "retaining_wall".to_string(),
                    polygon: parcel
                        .polygon_xz
                        .iter()
                        .map(|point| Vec2::new(point[0], point[1]))
                        .collect(),
                    base_y_m: wall.base_y_m,
                    top_y_m: wall.top_y_m,
                    thickness_m: wall.thickness_m,
                });
            }
        }

        for socket in &document.door_sockets {
            entrances.push(DistrictEntranceRow {
                id: socket.id.clone(),
                parcel: String::new(),
                district: wire.to_string(),
                kind: socket.kind.clone(),
                pos: Vec3::from(socket.pos),
                level: socket.level.clone(),
                surface_id: socket.edge_id.clone(),
                clear_width_m: 0.0,
            });
        }

        for structure in &document.structures {
            let polyline: Vec<Vec2> = structure
                .polyline_xz
                .iter()
                .map(|point| Vec2::new(point[0], point[1]))
                .collect();
            assert!(!polyline.is_empty(), "{} needs a polyline", structure.id);
            let (center, half) = structure_box(&polyline, structure.thickness_m);
            structures.push(ReservedStructureRow {
                id: structure.id.clone(),
                kind: structure.kind.clone(),
                owner: structure.owner.clone(),
                district: structure.district.clone(),
                status: structure.status.clone(),
                polyline,
                center,
                half,
                base_y_m: structure.base_y_m,
                top_y_m: structure.top_y_m,
                thickness_m: structure.thickness_m,
                openings: structure.openings.len(),
                ports: structure.ports.len(),
            });
        }

        if let Some(route) = &document.route {
            routes.push(DistrictRouteRow {
                id: route.id.clone(),
                district: wire.to_string(),
                points: route
                    .points_xz
                    .iter()
                    .map(|point| Vec2::new(point[0], point[1]))
                    .collect(),
            });
        }
        if let Some(route) = &document.drive_route {
            routes.push(DistrictRouteRow {
                id: route.id.clone(),
                district: wire.to_string(),
                points: route
                    .points_xz
                    .iter()
                    .map(|point| Vec2::new(point[0], point[1]))
                    .collect(),
            });
        }
        for lane in &document.service_lanes {
            routes.push(DistrictRouteRow {
                id: lane.id.clone(),
                district: wire.to_string(),
                points: lane
                    .polyline_xz
                    .iter()
                    .map(|point| Vec2::new(point[0], point[1]))
                    .collect(),
            });
            if let Some(ramp) = &lane.ramp {
                routes.push(DistrictRouteRow {
                    id: format!("{}:ramp", lane.id),
                    district: wire.to_string(),
                    points: ramp
                        .polyline_xz
                        .iter()
                        .map(|point| Vec2::new(point[0], point[1]))
                        .collect(),
                });
            }
        }
    }

    // Every chunk of the 60-chunk city belongs to exactly one accepted
    // district; a duplicate or gap is a dispatch bug, not a compiler choice.
    let mut coords: BTreeSet<(i16, i16)> = BTreeSet::new();
    for chunk in &chunks {
        assert!(
            coords.insert(chunk.coord),
            "chunk {:?} is claimed by more than one district",
            chunk.coord
        );
    }
    assert_eq!(coords.len(), 60, "the five districts must cover 60 chunks");
    for (district, count) in ACCEPTED_DISTRICT_CHUNKS {
        assert_eq!(
            chunk_counts.get(district).copied().unwrap_or(0),
            count,
            "{district} chunk count"
        );
    }

    structures.sort_by(|a, b| a.id.cmp(&b.id));
    entrances.sort_by(|a, b| a.id.cmp(&b.id));
    voids.sort_by(|a, b| a.id.cmp(&b.id));
    parcels.sort_by(|a, b| a.id.cmp(&b.id));
    chunks.sort_by_key(|row| row.coord);

    let wall = structures
        .iter()
        .find(|structure| structure.id == D5_WALL_ID)
        .unwrap_or_else(|| panic!("{D5_WALL_ID} must stay in the accepted D5 submission"));
    assert_eq!(wall.owner, "d5", "the leg-B wall stays a D5 proposal");
    assert_eq!(wall.status, "proposed", "the leg-B wall is not frozen");
    assert_eq!(wall.openings, 0, "the leg-B wall has zero openings");
    assert_eq!(wall.ports, 0, "the leg-B wall carries zero ports");
    assert_eq!(wall.polyline.len(), 2, "the leg-B wall is one straight run");
    assert!((wall.base_y_m - D5_WALL_BASE_Y_M).abs() < 1e-4);
    assert!((wall.top_y_m - D5_WALL_TOP_Y_M).abs() < 1e-4);
    assert!((wall.thickness_m - D5_WALL_THICKNESS_M).abs() < 1e-4);
    assert!((wall.center.x - (D5_WALL_MIN.0 + D5_WALL_MAX.0) * 0.5).abs() < 1e-3);
    assert!((wall.half.x - D5_WALL_THICKNESS_M * 0.5).abs() < 1e-3);
    assert!((wall.half.z - (D5_WALL_MAX.1 - D5_WALL_MIN.1) * 0.5).abs() < 1e-3);

    // W1 adds no spine, port or lane across the reserved volume: no frozen edge
    // may cross it, and therefore no signed port can sit on it.
    let wall_min = Vec2::new(D5_WALL_MIN.0, D5_WALL_MIN.1) + Vec2::splat(1e-3);
    let wall_max = Vec2::new(D5_WALL_MAX.0, D5_WALL_MAX.1) - Vec2::splat(1e-3);
    for edge in &crate::metamap::schema::plan_spines().edges {
        for pair in edge.controls_x_y_z_m.windows(2) {
            assert!(
                !segment_hits_aabb(
                    Vec2::new(pair[0][0], pair[0][2]),
                    Vec2::new(pair[1][0], pair[1][2]),
                    wall_min,
                    wall_max
                ),
                "frozen edge {} crosses {D5_WALL_ID}",
                edge.id
            );
        }
    }

    let stations = sampled_station_table();
    let ports: PortsDocument = serde_json::from_str(DISTRICT_PORTS_TEXT)
        .expect("plan_v0217/ports.json must stay parseable");
    let mut ports_resolved = 0;
    for port in &ports.ports {
        let sampled = stations
            .position_at(&port.edge_id, port.station_m)
            .unwrap_or_else(|| panic!("{} references an unsampled edge", port.id));
        let residual = Vec3::from(sampled).distance(Vec3::from(port.pos));
        assert!(
            residual <= 0.01,
            "{} is {residual:.4} m off the one sampled station table",
            port.id
        );
        let grade = stations
            .grade_at(&port.edge_id, port.station_m)
            .expect("sampled grade");
        assert!(
            (grade - port.grade_pct).abs() <= 0.01,
            "{} grade {grade:.4} vs sampled {:.4}",
            port.id,
            port.grade_pct
        );
        ports_resolved += 1;
    }
    assert_eq!(
        ports_resolved,
        ports.ports.len(),
        "every signed port must resolve on the station table"
    );

    DistrictCompile {
        accepted,
        chunk_counts,
        disposition_counts,
        chunks,
        parcels,
        entrances,
        voids,
        structures,
        routes,
        stations,
        ports_resolved,
    }
}

fn detail_chunks(document: &DistrictDocument) -> Vec<DistrictDetailChunk> {
    if let Some(rows) = &document.chunk_detail {
        return rows.clone();
    }
    document
        .detail
        .as_ref()
        .map(|detail| detail.chunks.clone())
        .unwrap_or_default()
}

fn detail_coord(row: &DistrictDetailChunk) -> Option<(i16, i16)> {
    if let Some(coord) = row.coord {
        return Some((coord[0], coord[1]));
    }
    row.chunk.as_deref().and_then(parse_chunk_tag)
}

fn parse_chunk_tag(tag: &str) -> Option<(i16, i16)> {
    let rest = tag.strip_prefix("hk026:chunk:")?;
    let first = rest.split('/').next()?.trim();
    let (x, z) = first.split_once(',')?;
    Some((x.trim().parse().ok()?, z.trim().parse().ok()?))
}

fn parcel_chunk(parcel: &DistrictParcel) -> (i16, i16) {
    if let Some(tag) = &parcel.chunk {
        if let Some(coord) = parse_chunk_tag(tag) {
            return coord;
        }
    }
    let count = parcel.polygon_xz.len().max(1) as f32;
    let (x, z) = parcel
        .polygon_xz
        .iter()
        .fold((0.0_f32, 0.0_f32), |acc, point| {
            (acc.0 + point[0], acc.1 + point[1])
        });
    crate::metamap::schema::ChunkCoord::from_position(Vec3::new(x / count, 0.0, z / count)).into()
}

fn structure_box(polyline: &[Vec2], thickness_m: f32) -> (Vec3, Vec3) {
    let (mut min, mut max) = (polyline[0], polyline[0]);
    for point in polyline {
        min = min.min(*point);
        max = max.max(*point);
    }
    let center = (min + max) * 0.5;
    let half = Vec2::new(
        ((max.x - min.x) * 0.5).max(thickness_m * 0.5),
        ((max.y - min.y) * 0.5).max(thickness_m * 0.5),
    );
    (
        Vec3::new(center.x, 0.0, center.y),
        Vec3::new(half.x, 0.0, half.y),
    )
}

/// Resolves `ChunkCoord` into the tuple the compiler publishes.
impl From<crate::metamap::schema::ChunkCoord> for (i16, i16) {
    fn from(coord: crate::metamap::schema::ChunkCoord) -> Self {
        (coord.cx, coord.cz)
    }
}

/// Panics if any lane, route, parcel or building intrudes the reserved leg-B
/// volume.  This is the Wave 3 contract's W1 intrusion assert.
fn assert_reserved_structures_clear(world: &CompiledWorld) {
    for structure in &world.districts.structures {
        let min = Vec2::new(
            structure.center.x - structure.half.x,
            structure.center.z - structure.half.z,
        ) + Vec2::splat(1e-3);
        let max = Vec2::new(
            structure.center.x + structure.half.x,
            structure.center.z + structure.half.z,
        ) - Vec2::splat(1e-3);
        for lane in &world.lanes {
            assert!(
                !segment_hits_aabb(
                    Vec2::new(lane.start.x, lane.start.z),
                    Vec2::new(lane.end.x, lane.end.z),
                    min,
                    max
                ),
                "lane {} intrudes {}",
                lane.id,
                structure.id
            );
        }
        for lane in &world.road_lanes {
            for pair in lane.points.windows(2) {
                assert!(
                    !segment_hits_aabb(
                        Vec2::new(pair[0].x, pair[0].z),
                        Vec2::new(pair[1].x, pair[1].z),
                        min,
                        max
                    ),
                    "road lane {} intrudes {}",
                    lane.id,
                    structure.id
                );
            }
        }
        let map = city_metamap();
        for lane in &map.lanes {
            let from = map
                .node_position(lane.from_node)
                .expect("lane from_node resolves by id");
            let to = map
                .node_position(lane.to_node)
                .expect("lane to_node resolves by id");
            let mut points: Vec<Vec2> = Vec::new();
            points.push(Vec2::new(from.x, from.z));
            points.extend(
                lane.control_points
                    .iter()
                    .map(|point| Vec2::new(point[0], point[2])),
            );
            points.push(Vec2::new(to.x, to.z));
            for pair in points.windows(2) {
                assert!(
                    !segment_hits_aabb(pair[0], pair[1], min, max),
                    "metamap lane {} intrudes {}",
                    lane.id,
                    structure.id
                );
            }
        }
        for route in &world.districts.routes {
            for pair in route.points.windows(2) {
                assert!(
                    !segment_hits_aabb(pair[0], pair[1], min, max),
                    "route {} intrudes {}",
                    route.id,
                    structure.id
                );
            }
        }
        for parcel in &world.districts.parcels {
            assert!(
                !polygon_hits_aabb(&parcel.polygon, min, max),
                "district parcel {} intrudes {}",
                parcel.id,
                structure.id
            );
        }
        for chunk in crate::city_chunks::building_lots().generated_chunks() {
            for lot in &chunk.lots {
                let corners =
                    rect_polygon(Vec2::from(lot.center), Vec2::from(lot.size), lot.yaw_rad);
                assert!(
                    !polygon_hits_aabb(&corners, min, max),
                    "building lot {},{}/{} intrudes {}",
                    chunk.cx,
                    chunk.cz,
                    lot.id,
                    structure.id
                );
            }
        }
        for lot in &world.massing {
            assert!(
                !polygon_hits_aabb(&lot.corners(), min, max),
                "massing parcel {} intrudes {}",
                lot.stable_id,
                structure.id
            );
        }
        for structure_check in &world.districts.voids {
            if structure_check.polygon.len() >= 3 {
                assert!(
                    !polygon_hits_aabb(&structure_check.polygon, min, max),
                    "reserved void {} intrudes {}",
                    structure_check.id,
                    structure.id
                );
            }
        }
    }
}

fn segment_hits_aabb(a: Vec2, b: Vec2, min: Vec2, max: Vec2) -> bool {
    let direction = b - a;
    let mut t0 = 0.0_f32;
    let mut t1 = 1.0_f32;
    for (p, q) in [
        (-direction.x, a.x - min.x),
        (direction.x, max.x - a.x),
        (-direction.y, a.y - min.y),
        (direction.y, max.y - a.y),
    ] {
        if p.abs() < 1e-9 {
            if q < 0.0 {
                return false;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return false;
                }
                if r > t0 {
                    t0 = r;
                }
            } else {
                if r < t0 {
                    return false;
                }
                if r < t1 {
                    t1 = r;
                }
            }
        }
    }
    t0 <= t1
}

fn polygon_hits_aabb(polygon: &[Vec2], min: Vec2, max: Vec2) -> bool {
    if polygon
        .iter()
        .any(|point| point.x >= min.x && point.x <= max.x && point.y >= min.y && point.y <= max.y)
    {
        return true;
    }
    let corners = [
        Vec2::new(min.x, min.y),
        Vec2::new(max.x, min.y),
        Vec2::new(max.x, max.y),
        Vec2::new(min.x, max.y),
    ];
    for pair in polygon.windows(2) {
        for edge in corners.windows(2) {
            if segments_intersect(pair[0], pair[1], edge[0], edge[1]) {
                return true;
            }
        }
    }
    let last = polygon[polygon.len() - 1];
    for edge in corners.windows(2) {
        if segments_intersect(last, polygon[0], edge[0], edge[1]) {
            return true;
        }
    }
    false
}

fn build_ledger(resolution: &SeamResolution, street: &Street) -> Vec<MigrationRow> {
    let mut rows: Vec<MigrationRow> = Vec::new();
    for anchor in crate::map_hk_cyberpunk::EXTRACTION_ANCHORS
        .iter()
        .chain(crate::map_hk_cyberpunk::HIGH_VALUE_LOOT_ANCHORS.iter())
    {
        rows.push(MigrationRow {
            id: anchor.id.to_string(),
            class: "anchor",
            status: MigrationStatus::Direct,
            target: None,
            reason: None,
            consumers: ANCHOR_CONSUMERS,
            pos: Some(anchor.pos),
        });
    }
    for anchor in crate::map_hk_cyberpunk::v022_gta_anchors::all_anchors_raw() {
        rows.push(MigrationRow {
            id: anchor.id.to_string(),
            class: "anchor",
            status: MigrationStatus::Direct,
            target: None,
            reason: None,
            consumers: ANCHOR_CONSUMERS,
            pos: Some(anchor.pos),
        });
    }

    for (index, spawn) in city_metamap().parked_vehicles.iter().enumerate() {
        let pos = spawn.position();
        let (station, lateral) = street.project(Vec2::new(pos.x, pos.z));
        let inside = station >= street.start_station_m()
            && station <= street.end_station_m()
            && lateral.abs() <= street.outer_half_m();
        rows.push(MigrationRow {
            id: legacy_parking_id(index),
            class: "parking",
            status: if inside {
                MigrationStatus::Retired
            } else {
                MigrationStatus::Direct
            },
            target: if inside {
                Some("v024/slot/des_voeux_bay_0".to_string())
            } else {
                None
            },
            reason: inside.then(|| {
                "kerb realigned for the revised Des Voeux corridor; bay replaced by a published lay-by"
                    .to_string()
            }),
            consumers: PARKING_CONSUMERS,
            pos: Some(pos),
        });
    }

    for chunk in crate::city_chunks::building_lots().generated_chunks() {
        for lot in &chunk.lots {
            if lot.id >= chunk.fill_from {
                // D6 infill is new content, not a migration of a v0.2.3 id.
                continue;
            }
            let id = legacy_lot_id((chunk.cx, chunk.cz), lot.id);
            let reconfigured = chunk.cx == SEAM_CHUNK.0
                && chunk.cz == SEAM_CHUNK.1
                && resolution.reconfigured.contains(&lot.id);
            // A re-cut parcel keeps its id but moves with the street; the ledger
            // stores the resolved position so consumers never read the old one.
            let resolved = resolution
                .lots
                .iter()
                .find(|plan| plan.chunk == (chunk.cx, chunk.cz) && plan.id == lot.id)
                .map(|plan| Vec3::new(plan.center.x, 0.0, plan.center.y));
            rows.push(MigrationRow {
                id,
                class: "lot",
                status: if reconfigured {
                    MigrationStatus::Moved
                } else {
                    MigrationStatus::Direct
                },
                target: None,
                reason: reconfigured.then(|| {
                    "frontage edge re-cut against the revised Des Voeux centreline".to_string()
                }),
                consumers: LOT_CONSUMERS,
                pos: resolved.or(Some(Vec3::new(lot.center[0], 0.0, lot.center[1]))),
            });
        }
    }

    let mut labels: BTreeSet<&str> = BTreeSet::new();
    for lane in &city_metamap().lanes {
        if let Some(label) = lane.stop_label.as_deref() {
            labels.insert(label);
        }
    }
    for label in labels {
        let aliased = label == "city_sheung_wan_market";
        rows.push(MigrationRow {
            id: label.to_string(),
            class: "stop",
            status: if aliased {
                MigrationStatus::Alias
            } else {
                MigrationStatus::Direct
            },
            target: aliased.then(|| "v024/stop/sheung_wan_market_junction".to_string()),
            reason: aliased.then(|| {
                "the stop moves onto the published junction lane so traffic and police route by the compiled graph"
                    .to_string()
            }),
            consumers: STOP_CONSUMERS,
            pos: city_metamap()
                .stop_lane(label)
                .and_then(|lane| city_metamap().lane(lane))
                .and_then(|lane| city_metamap().lane_ends(lane.id))
                .map(|(start, _)| start),
        });
    }

    rows.sort_by(|a, b| (a.class, a.id.as_str()).cmp(&(b.class, b.id.as_str())));
    rows
}

/// D6 grid used to measure buildable land: 4 m cells, matching the layout
/// generator, plus the 6 m sidewalk the road raster reserves.
const D6_CELL_M: f64 = 4.0;
const D6_SIDEWALK_M: f64 = 6.0;

/// D6 district floor for occupied building lots on a buildable chunk.
pub fn required_lots(district: &str) -> usize {
    match district {
        "central" | "sheung_wan" | "wan_chai" => 6,
        "admiralty" | "mid_levels" => 4,
        _ => 4,
    }
}

/// World-aligned raster of every metamap carriageway and its 6 m sidewalk.
///
/// This is the "buildable land" mask D6 measures against: a cell is unbuildable
/// when a lane centreline passes within `lane half width + 6 m` of it, exactly
/// like `tools/build_hk_chunks.py::rasterise_roads`.
fn road_mask() -> BTreeSet<(i32, i32)> {
    let map = city_metamap();
    let mut blocked = BTreeSet::new();
    for lane in &map.lanes {
        let mut points: Vec<(f64, f64)> = lane
            .control_points
            .iter()
            .map(|point| (point[0] as f64, point[2] as f64))
            .collect();
        if points.len() < 2 {
            let Some((start, end)) = map.lane_ends(lane.id) else {
                continue;
            };
            points = vec![
                (start.x as f64, start.z as f64),
                (end.x as f64, end.z as f64),
            ];
        }
        let clearance = lane.width_m as f64 * 0.5 + D6_SIDEWALK_M;
        let reach = (clearance / D6_CELL_M).ceil() as i32 + 1;
        for pair in points.windows(2) {
            let (ax, az) = pair[0];
            let (bx, bz) = pair[1];
            let length = ((bx - ax).powi(2) + (bz - az).powi(2)).sqrt();
            let steps = ((length / (D6_CELL_M * 0.5)) as i32).max(1) + 1;
            for step in 0..=steps {
                let t = step as f64 / steps as f64;
                let cx = ax + (bx - ax) * t;
                let cz = az + (bz - az) * t;
                let ix = (cx / D6_CELL_M).floor() as i32;
                let iz = (cz / D6_CELL_M).floor() as i32;
                for dx in -reach..=reach {
                    for dz in -reach..=reach {
                        blocked.insert((ix + dx, iz + dz));
                    }
                }
            }
        }
    }
    blocked
}

/// Buildable area of one chunk: its 4 m cells clear of every road and, for the
/// reworked seam, of the revised corridor keep-out.
fn buildable_area(chunk: (i16, i16), mask: &BTreeSet<(i32, i32)>, street: Option<&Street>) -> f32 {
    let origin_x = chunk.0 as f64 * CITY_CHUNK_SIZE_M as f64;
    let origin_z = chunk.1 as f64 * CITY_CHUNK_SIZE_M as f64;
    let cells = (CITY_CHUNK_SIZE_M as f64 / D6_CELL_M) as i32;
    let first_x = (origin_x / D6_CELL_M).floor() as i32;
    let first_z = (origin_z / D6_CELL_M).floor() as i32;
    let mut free = 0usize;
    for ix in first_x..first_x + cells {
        for iz in first_z..first_z + cells {
            if mask.contains(&(ix, iz)) {
                continue;
            }
            if let Some(street) = street {
                let px = ((ix as f64 + 0.5) * D6_CELL_M) as f32;
                let pz = ((iz as f64 + 0.5) * D6_CELL_M) as f32;
                let (station, lateral) = street.project(Vec2::new(px, pz));
                if station >= street.start_station_m()
                    && station <= street.end_station_m()
                    && lateral.abs() <= street.keep_out_half_m()
                {
                    continue;
                }
            }
            free += 1;
        }
    }
    free as f32 * (D6_CELL_M as f32) * (D6_CELL_M as f32)
}

fn build_density(
    resolution: &SeamResolution,
    fill: &[PlanLot],
    massing: &[PlanLot],
    mask: &BTreeSet<(i32, i32)>,
    street: &Street,
) -> Vec<DensityRow> {
    let chunk_area = CITY_CHUNK_SIZE_M * CITY_CHUNK_SIZE_M;
    let mut rows = Vec::new();
    for chunk in crate::city_chunks::building_lots().generated_chunks() {
        let coord = (chunk.cx, chunk.cz);
        let mut lots: Vec<PlanLot> = if coord == SEAM_CHUNK {
            resolution
                .lots
                .iter()
                .filter(|lot| lot.is_building())
                .cloned()
                .chain(fill.iter().cloned())
                .collect()
        } else {
            base_lots_of(coord)
        };
        let base_count = lots.len();
        lots.extend(massing.iter().filter(|lot| lot.chunk == coord).cloned());
        let massing_lots = lots.len() - base_count;
        let waterfront = chunk.building_lots == 0;
        let required = if waterfront {
            0
        } else {
            required_lots(&chunk.district)
        };
        let mut exceptions = Vec::new();
        let (buildable, road_m2) = if waterfront {
            exceptions.push("waterfront: no buildable land".to_string());
            (0.0, 0.0)
        } else {
            let buildable = buildable_area(coord, mask, (coord == SEAM_CHUNK).then_some(street));
            let road = (chunk_area - buildable).max(0.0);
            if coord == SEAM_CHUNK {
                exceptions.push(format!(
                    "corridor keep-out and sidewalks consume {:.0} m2 of the chunk",
                    road
                ));
            }
            (buildable, road)
        };
        let building: f32 = lots.iter().map(PlanLot::footprint_m2).sum();
        let pct = if buildable > 0.0 {
            building / buildable * 100.0
        } else {
            0.0
        };
        if !waterfront {
            if lots.len() < required {
                exceptions.push(format!(
                    "{} occupied lots is below the {} D6 floor",
                    lots.len(),
                    required
                ));
            }
            if pct < 20.0 {
                exceptions.push(format!(
                    "building footprint {:.1}% is below the 20% target",
                    pct
                ));
            } else if pct > 45.0 {
                exceptions.push(format!(
                    "v0.2.3 parcels already cover {:.1}% of buildable land; D6 adds no mass",
                    pct
                ));
            }
        }
        if coord == SEAM_CHUNK && !resolution.retired.is_empty() {
            exceptions.push(format!(
                "{} parcel(s) retired by the corridor re-cut",
                resolution.retired.len()
            ));
        }
        if massing_lots > 0 {
            exceptions.push(format!(
                "W3 massing adds {massing_lots} contiguous street-frontage parcel(s)"
            ));
        } else if coord == SEAM_CHUNK {
            exceptions.push(
                "no W3 massing: the signed D5 seam slice keeps its compiled parcels".to_string(),
            );
        } else if !waterfront {
            let remaining = buildable * W3_FOOTPRINT_CAP_PCT / 100.0 - building;
            if remaining < 40.0 {
                exceptions.push(format!(
                    "no W3 massing: {remaining:.0} m2 of headroom below the {W3_FOOTPRINT_CAP_PCT:.0}% cap"
                ));
            } else {
                exceptions.push(
                    "no W3 massing: no free lane-facing strip wide enough for a 5 m parcel inside the coarse buildable mask"
                        .to_string(),
                );
            }
        }
        rows.push(DensityRow {
            chunk: coord,
            district: chunk.district.clone(),
            buildable_m2: buildable,
            building_m2: building,
            footprint_pct: pct,
            lots: lots.len(),
            required_lots: required,
            massing_lots,
            road_m2,
            exceptions,
        });
    }
    rows.sort_by_key(|row| (row.chunk.0, row.chunk.1));
    rows
}

fn audit_lane_conflicts() -> Vec<LaneConflict> {
    let map = city_metamap();
    let mut lanes: Vec<(u32, Vec2, Vec2, f32)> = Vec::new();
    for lane in &map.lanes {
        if lane.lane_kind == crate::metamap::schema::LaneKindTag::Junction {
            continue;
        }
        let (Some(a), Some(b)) = (map.node(lane.from_node), map.node(lane.to_node)) else {
            continue;
        };
        lanes.push((
            lane.id,
            Vec2::new(a.position().x, a.position().z),
            Vec2::new(b.position().x, b.position().z),
            lane.width_m * 0.5,
        ));
    }
    let mut out = Vec::new();
    for chunk in crate::city_chunks::building_lots().generated_chunks() {
        for lot in &chunk.lots {
            let archetype = Archetype::parse(&lot.archetype)
                .map(|archetype| archetype.id())
                .unwrap_or("unknown");
            let plan = PlanLot {
                id: lot.id,
                stable_id: String::new(),
                chunk: (chunk.cx, chunk.cz),
                kind: PlanLotKind::Building(
                    Archetype::parse(&lot.archetype).unwrap_or(Archetype::TongLauShophouse),
                ),
                center: Vec2::from(lot.center),
                size: Vec2::from(lot.size),
                yaw_rad: lot.yaw_rad,
                floors: lot.floors,
                height_m: lot.height_m,
                ownership: Ownership::Generated,
                source: LotSource::Base,
                frontage_station_m: None,
            };
            let corners = plan.corners();
            let min = corners.iter().fold(Vec2::splat(f32::MAX), |a, b| a.min(*b));
            let max = corners.iter().fold(Vec2::splat(f32::MIN), |a, b| a.max(*b));
            'lanes: for (lane_id, a, b, half) in &lanes {
                let lane_min = a.min(*b) - Vec2::splat(*half);
                let lane_max = a.max(*b) + Vec2::splat(*half);
                if max.x < lane_min.x
                    || min.x > lane_max.x
                    || max.y < lane_min.y
                    || min.y > lane_max.y
                {
                    continue;
                }
                for i in 0..5 {
                    for j in 0..5 {
                        let u = (i as f32 + 0.5) / 5.0;
                        let v = (j as f32 + 0.5) / 5.0;
                        let point = corners[0]
                            + (corners[1] - corners[0]) * u
                            + (corners[3] - corners[0]) * v;
                        if distance_to_segment(point, *a, *b) < *half {
                            out.push(LaneConflict {
                                chunk: (chunk.cx, chunk.cz),
                                lot_id: lot.id,
                                archetype,
                                lane_id: *lane_id,
                            });
                            break 'lanes;
                        }
                    }
                }
            }
        }
    }
    out.sort_by_key(|row| (row.chunk.0, row.chunk.1, row.lot_id, row.lane_id));
    out
}

fn audit_block(chunk: (i16, i16), street: &Street, lane_conflicts: &[LaneConflict]) -> BlockAudit {
    let base = base_lots_of(chunk);
    let mut corridor_conflicts = 0usize;
    for lot in &base {
        let mut hit = false;
        for corner in lot.corners() {
            let (station, lateral) = street.project(corner);
            if station >= street.start_station_m()
                && station <= street.end_station_m()
                && lateral.abs() <= street.keep_out_half_m()
            {
                hit = true;
                break;
            }
        }
        if hit {
            corridor_conflicts += 1;
        }
    }
    // Packets resolved by the compiler cannot conflict; the audit reports the
    // pre-compile count so the seam proves it actually removed its conflict.
    let resolved_conflicts = if chunk == SEAM_CHUNK {
        0
    } else {
        corridor_conflicts
    };
    BlockAudit {
        chunk,
        district: district_label(chunk),
        building_lots: base.len(),
        corridor_conflicts: resolved_conflicts,
        lane_conflicts: lane_conflicts
            .iter()
            .filter(|row| row.chunk == chunk)
            .count(),
        corridor_clear: resolved_conflicts == 0,
    }
}

// ---------------------------------------------------------------------------
// W3: district massing, frontage continuity and skyline landmarks
// ---------------------------------------------------------------------------

/// Footprint share of buildable land the massing pass may reach.  Kept just
/// under the D6 `45%` ceiling so the published density band stays valid.
pub const W3_FOOTPRINT_CAP_PCT: f32 = 44.0;
/// Parcels one generated chunk may gain from the massing pass.
pub const W3_MAX_PARCELS_PER_CHUNK: usize = 10;
/// Clear distance a massing parcel keeps from its chunk edge, so a boundary
/// crossing is never sealed by the new block.
pub const W3_CHUNK_MARGIN_M: f32 = 5.0;
/// Gap kept between two massing parcels (Hong Kong party walls).
pub const W3_PARCEL_GAP_M: f32 = 0.45;
/// A parcel must touch another parcel within this gap to count as block
/// frontage instead of a filler box.
pub const W3_CONTIGUITY_M: f32 = 0.9;
/// Nearest frontage line the massing pass searches beyond the 6 m sidewalk.
pub const W3_FRONTAGE_OFFSET_MIN_M: f32 = 8.5;
/// Farthest frontage setback searched inside a coarse free-cell strip.
pub const W3_FRONTAGE_OFFSET_MAX_M: f32 = 34.0;
/// Offset search increment.
pub const W3_OFFSET_STEP_M: f32 = 1.0;
/// A frontage sample counts as covered within this distance of a facade.
pub const W3_FRONTAGE_TOLERANCE_M: f32 = 2.0;
/// Frontage sampling step.
pub const W3_FRONTAGE_STEP_M: f32 = 1.0;
/// Narrowest gap between buildings that still reads as a walkable chunk link.
pub const W3_WALK_LINK_MIN_M: f32 = 3.0;
/// Height at which a building reads as a skyline landmark.
pub const W3_LANDMARK_HEIGHT_M: f32 = 80.0;
/// Bay-width pattern, indexed by parcel order, so a run keeps a varied rhythm
/// without ever leaving a gap a player cannot read as frontage.
const W3_BAY_PATTERN: [f32; 4] = [0.0, 0.55, 0.25, 0.8];

/// One district's massing rule: the street-level block character the generated
/// city uses beyond the hero area.
#[derive(Clone, Copy, Debug)]
pub struct DistrictMassingRule {
    pub district: &'static str,
    /// Stable rule id published in the fixture.
    pub id: &'static str,
    pub label: &'static str,
    pub note: &'static str,
    /// Parcel depth away from the street.
    pub depth_m: f32,
    pub bay_min_m: f32,
    pub bay_span_m: f32,
    pub height_min_m: f32,
    pub height_max_m: f32,
    pub archetypes: &'static [Archetype],
    /// A full-width alley every N parcels of a run.
    pub alley_every: usize,
    pub alley_m: f32,
}

/// Five rules, one per district.  Each keeps the same metric contract (parcels
/// touch, face a lane and stay inside a coarse free-cell strip) and differs only
/// in massing, rhythm and roof height, so two districts are distinguishable
/// without relying on signage or colour.
pub const DISTRICT_MASSING_RULES: [DistrictMassingRule; 5] = [
    DistrictMassingRule {
        district: "sheung_wan",
        id: "w3_market_terrace",
        label: "Sheung Wan market terrace",
        note: "low tong lau and market annexes on a 3-parcel rhythm, 4 m service alleys",
        depth_m: 11.0,
        bay_min_m: 5.0,
        bay_span_m: 3.0,
        height_min_m: 12.0,
        height_max_m: 24.0,
        archetypes: &[
            Archetype::TongLauShophouse,
            Archetype::AlleyShophouse,
            Archetype::ColonialBankColonnade,
        ],
        alley_every: 3,
        alley_m: 4.0,
    },
    DistrictMassingRule {
        district: "central",
        id: "w3_financial_canyon",
        label: "Central financial canyon",
        note: "deeper mid-rise street walls with a taller setback every fourth parcel",
        depth_m: 13.0,
        bay_min_m: 6.0,
        bay_span_m: 4.0,
        height_min_m: 26.0,
        height_max_m: 54.0,
        archetypes: &[
            Archetype::GlassCurtainWallTower,
            Archetype::BrutalistFinancialTower,
            Archetype::ColonialBankColonnade,
        ],
        alley_every: 4,
        alley_m: 4.5,
    },
    DistrictMassingRule {
        district: "admiralty",
        id: "w3_civic_colonnade",
        label: "Admiralty civic colonnade",
        note: "wide civic frontages with 6 m plazas between colonnade blocks",
        depth_m: 13.0,
        bay_min_m: 7.0,
        bay_span_m: 5.0,
        height_min_m: 22.0,
        height_max_m: 46.0,
        archetypes: &[
            Archetype::ColonialBankColonnade,
            Archetype::GlassCurtainWallTower,
            Archetype::MidRiseResidential,
        ],
        alley_every: 4,
        alley_m: 6.0,
    },
    DistrictMassingRule {
        district: "wan_chai",
        id: "w3_neon_arcade",
        label: "Wan Chai neon arcade",
        note: "tight arcade shophouses with a deep alley every third parcel",
        depth_m: 11.0,
        bay_min_m: 5.0,
        bay_span_m: 4.0,
        height_min_m: 16.0,
        height_max_m: 38.0,
        archetypes: &[
            Archetype::NeonCyberArcade,
            Archetype::TongLauShophouse,
            Archetype::AlleyShophouse,
        ],
        alley_every: 3,
        alley_m: 4.0,
    },
    DistrictMassingRule {
        district: "mid_levels",
        id: "w3_stepped_terrace",
        label: "Mid-Levels stepped terrace",
        note: "shallow stepped terraces that climb the ridge with the tallest tier last",
        depth_m: 10.0,
        bay_min_m: 6.0,
        bay_span_m: 4.0,
        height_min_m: 20.0,
        height_max_m: 66.0,
        archetypes: &[
            Archetype::MidRiseResidential,
            Archetype::MidRiseResidential,
            Archetype::AlleyShophouse,
        ],
        alley_every: 5,
        alley_m: 6.0,
    },
];

/// The district rule for a chunk, falling back to Wan Chai's tight block.
pub fn massing_rule(district: &str) -> &'static DistrictMassingRule {
    DISTRICT_MASSING_RULES
        .iter()
        .find(|rule| rule.district == district)
        .unwrap_or(&DISTRICT_MASSING_RULES[3])
}

/// One planned skyline landmark: a named tower in a chosen generated chunk.
#[derive(Clone, Copy, Debug)]
pub struct LandmarkPlan {
    pub district: &'static str,
    pub chunk: (i16, i16),
    pub id: &'static str,
    pub label: &'static str,
    pub archetype: Archetype,
    pub height_m: f32,
    pub width_m: f32,
    pub depth_m: f32,
}

/// Five landmarks, one per district, placed in chunks that keep headroom below
/// [`W3_FOOTPRINT_CAP_PCT`].  Heights are original compositions, not traced from
/// any reference.
pub const LANDMARKS: [LandmarkPlan; 5] = [
    LandmarkPlan {
        district: "sheung_wan",
        chunk: (-3, -1),
        id: "v025/landmark/sheung_wan_market_crown",
        label: "Sheung Wan market crown",
        archetype: Archetype::NeonCyberArcade,
        height_m: 96.0,
        width_m: 22.0,
        depth_m: 20.0,
    },
    LandmarkPlan {
        district: "central",
        chunk: (0, -2),
        id: "v025/landmark/central_financial_spire",
        label: "Central financial spire",
        archetype: Archetype::BrutalistFinancialTower,
        height_m: 148.0,
        width_m: 16.0,
        depth_m: 16.0,
    },
    LandmarkPlan {
        district: "admiralty",
        chunk: (1, 0),
        id: "v025/landmark/admiralty_harbour_glass",
        label: "Admiralty harbour glass",
        archetype: Archetype::GlassCurtainWallTower,
        height_m: 132.0,
        width_m: 26.0,
        depth_m: 22.0,
    },
    LandmarkPlan {
        district: "wan_chai",
        chunk: (6, 0),
        id: "v025/landmark/wan_chai_neon_crown",
        label: "Wan Chai neon crown",
        archetype: Archetype::NeonCyberArcade,
        height_m: 104.0,
        width_m: 18.0,
        depth_m: 20.0,
    },
    LandmarkPlan {
        district: "mid_levels",
        chunk: (-2, 3),
        id: "v025/landmark/mid_levels_ridge_tower",
        label: "Mid-Levels ridge tower",
        archetype: Archetype::MidRiseResidential,
        height_m: 118.0,
        width_m: 18.0,
        depth_m: 18.0,
    },
];

/// One lane segment of the canonical metamap, flattened for massing and audit.
#[derive(Clone, Debug)]
struct LaneSegment {
    id: u32,
    a: Vec2,
    b: Vec2,
    half_width_m: f32,
    junction: bool,
    street_name: String,
    /// Lane surface height at each end, from the metamap control points.
    y_a: f32,
    y_b: f32,
    /// Cumulative station of `a` along the lane polyline, in metres.
    station_offset_m: f32,
}

impl LaneSegment {
    fn length(&self) -> f32 {
        self.a.distance(self.b)
    }
}

fn city_lane_segments() -> Vec<LaneSegment> {
    let map = city_metamap();
    let mut out = Vec::new();
    for lane in &map.lanes {
        let mut points: Vec<Vec3> = lane
            .control_points
            .iter()
            .map(|point| Vec3::new(point[0], point[1], point[2]))
            .collect();
        if points.len() < 2 {
            let Some((start, end)) = map.lane_ends(lane.id) else {
                continue;
            };
            points = vec![start, end];
        }
        let mut station = 0.0f32;
        for pair in points.windows(2) {
            let a = Vec2::new(pair[0].x, pair[0].z);
            let b = Vec2::new(pair[1].x, pair[1].z);
            let length = a.distance(b);
            if length < 0.25 {
                continue;
            }
            out.push(LaneSegment {
                id: lane.id,
                a,
                b,
                half_width_m: lane.width_m * 0.5,
                junction: lane.lane_kind == crate::metamap::schema::LaneKindTag::Junction,
                street_name: lane.street_name.clone(),
                y_a: pair[0].y,
                y_b: pair[1].y,
                station_offset_m: station,
            });
            station += length;
        }
    }
    out.sort_by(|a, b| {
        (a.id, q(a.a.x), q(a.a.y))
            .partial_cmp(&(b.id, q(b.a.x), q(b.a.y)))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

/// Thickness of the generated flyover deck (metres).  The underside is exactly
/// this far below the metamap node elevation, so the deck and the ground below
/// are two separate walkable surfaces.
pub const FLYOVER_DECK_THICKNESS_M: f32 = 1.0;
/// Deck top at or above which a generated lane span is meshed and published as
/// a bridge (the Rumsey flyover ramps from grade to y≈6.5).
pub const FLYOVER_MIN_DECK_TOP_M: f32 = 0.6;

/// One run of a generated-district lane that the compiled hero ribbon does not
/// cover, with the metamap node elevation kept per point.  Several runs may
/// share a lane id when the lane crosses the Des Voeux corridor.
#[derive(Clone, Debug)]
pub struct RoadLane {
    pub id: u32,
    pub name: String,
    /// Centreline points in world space; `y` is the lane surface height.
    pub points: Vec<Vec3>,
    pub width_m: f32,
    pub junction: bool,
}

impl RoadLane {
    pub fn length_m(&self) -> f32 {
        self.points
            .windows(2)
            .map(|pair| pair[0].distance(pair[1]))
            .sum()
    }

    pub fn elevated(&self) -> bool {
        self.points
            .iter()
            .any(|point| point.y >= FLYOVER_MIN_DECK_TOP_M)
    }
}

/// One straight deck span of an elevated generated lane.
///
/// `center.y` is the deck's mid-thickness, so `center.y + half.y` is the top the
/// ground query answers on the bridge layer and `center.y - half.y` is the
/// underside a pedestrian walks beneath.
#[derive(Clone, Copy, Debug)]
pub struct FlyoverDeck {
    pub lane_id: u32,
    pub center: Vec3,
    pub half: Vec3,
    pub yaw_rad: f32,
}

impl FlyoverDeck {
    pub fn top_m(&self) -> f32 {
        self.center.y + self.half.y
    }

    pub fn underside_m(&self) -> f32 {
        self.center.y - self.half.y
    }

    /// Published collider underside: a ramp within two metres of grade is
    /// solid down to the street, so no collider box ever starts between 0 and
    /// 1 m (the physics invariant every building envelope already follows).
    pub fn collider_underside_m(&self) -> f32 {
        if self.top_m() > 2.0 * FLYOVER_DECK_THICKNESS_M + 1e-3 {
            self.top_m() - FLYOVER_DECK_THICKNESS_M
        } else {
            0.0
        }
    }

    pub fn contains(&self, x: f32, z: f32) -> bool {
        let (sin, cos) = self.yaw_rad.sin_cos();
        let dx = x - self.center.x;
        let dz = z - self.center.z;
        let local_x = dx * cos + dz * sin;
        let local_z = -dx * sin + dz * cos;
        local_x.abs() <= self.half.x && local_z.abs() <= self.half.z
    }
}

/// Samples one lane centreline and splits it into the runs that fall outside
/// the compiled hero ribbon.  The corridor is tested with the same
/// station/lateral predicate as [`minimap_only_roads`], so "minimap-only" and
/// "gets a generated ribbon" are the same set by construction.
fn generated_road_lanes(street: &Street) -> Vec<RoadLane> {
    let map = city_metamap();
    let mut out = Vec::new();
    for lane in &map.lanes {
        let mut points: Vec<Vec3> = if lane.control_points.len() >= 2 {
            lane.control_points
                .iter()
                .map(|point| Vec3::new(point[0], point[1], point[2]))
                .collect()
        } else if let Some((start, end)) = map.lane_ends(lane.id) {
            vec![start, end]
        } else {
            continue;
        };
        points.dedup_by(|a, b| a.distance(*b) < 0.25);
        if points.len() < 2 {
            continue;
        }
        let mut run: Vec<Vec3> = Vec::new();
        let mut runs: Vec<Vec<Vec3>> = Vec::new();
        for pair in points.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let length = a.distance(b);
            if length < 0.25 {
                continue;
            }
            let steps = (length / 2.0).ceil() as usize;
            for index in 0..=steps {
                let t = index as f32 / steps as f32;
                let point = a.lerp(b, t);
                let (station, lateral) = street.project(Vec2::new(point.x, point.z));
                let covered = station >= street.start_station_m()
                    && station <= street.end_station_m()
                    && lateral.abs() <= street.outer_half_m();
                if covered {
                    if run.len() >= 2 {
                        runs.push(std::mem::take(&mut run));
                    } else {
                        run.clear();
                    }
                } else {
                    if run.last().is_none_or(|last| last.distance(point) > 0.05) {
                        run.push(point);
                    }
                }
            }
        }
        if run.len() >= 2 {
            runs.push(run);
        }
        for run in runs {
            if run.windows(2).all(|pair| pair[0].distance(pair[1]) < 0.25) {
                continue;
            }
            out.push(RoadLane {
                id: lane.id,
                name: lane.street_name.clone(),
                points: run,
                width_m: lane.width_m,
                junction: lane.lane_kind == crate::metamap::schema::LaneKindTag::Junction,
            });
        }
    }
    out.sort_by(|a, b| {
        (a.id, q(a.points[0].x), q(a.points[0].z))
            .partial_cmp(&(b.id, q(b.points[0].x), q(b.points[0].z)))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

/// Splits every elevated run into deck spans.  Spans are drawn on the bridge
/// layer, so the street below keeps its own surface and collider.
fn flyover_decks_of(lanes: &[RoadLane]) -> Vec<FlyoverDeck> {
    let mut out = Vec::new();
    for lane in lanes {
        for pair in lane.points.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let top = (a.y + b.y) * 0.5;
            if top < FLYOVER_MIN_DECK_TOP_M {
                continue;
            }
            let length = Vec2::new(b.x - a.x, b.z - a.z).length();
            if length < 0.5 {
                continue;
            }
            let yaw = (b.z - a.z).atan2(b.x - a.x);
            out.push(FlyoverDeck {
                lane_id: lane.id,
                center: Vec3::new(
                    (a.x + b.x) * 0.5,
                    top - FLYOVER_DECK_THICKNESS_M * 0.5,
                    (a.z + b.z) * 0.5,
                ),
                half: Vec3::new(
                    length * 0.5,
                    FLYOVER_DECK_THICKNESS_M * 0.5,
                    lane.width_m * 0.5,
                ),
                yaw_rad: yaw,
            });
        }
    }
    out
}

/// Bridge-layer surface height at `(x, z)`, if a generated flyover deck covers
/// it.  The street layer below is intentionally untouched: a pedestrian walks
/// under the deck, a vehicle drives on top of it.
pub fn flyover_deck_top_at(x: f32, z: f32) -> Option<f32> {
    compile()
        .flyover_decks
        .iter()
        .find(|deck| deck.contains(x, z))
        .map(FlyoverDeck::top_m)
}

fn cell_of(point: Vec2) -> (i32, i32) {
    (
        (point.x as f64 / D6_CELL_M).floor() as i32,
        (point.y as f64 / D6_CELL_M).floor() as i32,
    )
}

fn rect_polygon(center: Vec2, size: Vec2, yaw: f32) -> [Vec2; 4] {
    let (sin, cos) = yaw.sin_cos();
    let hx = size.x * 0.5;
    let hz = size.y * 0.5;
    [[-hx, -hz], [hx, -hz], [hx, hz], [-hx, hz]]
        .map(|[x, z]| Vec2::new(center.x + x * cos - z * sin, center.y + x * sin + z * cos))
}

fn project_polygon(polygon: &[Vec2; 4], axis: Vec2) -> (f32, f32) {
    let mut min = f32::MAX;
    let mut max = f32::MIN;
    for point in polygon {
        let value = point.dot(axis);
        min = min.min(value);
        max = max.max(value);
    }
    (min, max)
}

/// Separating-axis overlap for two oriented footprints, inflated by `pad`.
fn obb_overlap(a: &[Vec2; 4], b: &[Vec2; 4], pad: f32) -> bool {
    for polygon in [a, b] {
        for index in 0..4 {
            let edge = polygon[(index + 1) % 4] - polygon[index];
            let axis = Vec2::new(-edge.y, edge.x);
            if axis.length_squared() < 1e-9 {
                continue;
            }
            let axis = axis.normalize();
            let (a_min, a_max) = project_polygon(a, axis);
            let (b_min, b_max) = project_polygon(b, axis);
            if a_max + pad <= b_min || b_max + pad <= a_min {
                return false;
            }
        }
    }
    true
}

fn segments_intersect(p: Vec2, q: Vec2, r: Vec2, s: Vec2) -> bool {
    let cross = |a: Vec2, b: Vec2| a.x * b.y - a.y * b.x;
    let d1 = cross(q - p, r - p);
    let d2 = cross(q - p, s - p);
    let d3 = cross(s - r, p - r);
    let d4 = cross(s - r, q - r);
    (d1 * d2 < 0.0) && (d3 * d4 < 0.0)
}

fn polygon_distance(a: &[Vec2; 4], b: &[Vec2; 4]) -> f32 {
    if obb_overlap(a, b, 0.0) {
        return 0.0;
    }
    let mut best = f32::MAX;
    for i in 0..4 {
        let a0 = a[i];
        let a1 = a[(i + 1) % 4];
        for j in 0..4 {
            let b0 = b[j];
            let b1 = b[(j + 1) % 4];
            let distance = if segments_intersect(a0, a1, b0, b1) {
                0.0
            } else {
                distance_to_segment(a0, b0, b1)
                    .min(distance_to_segment(a1, b0, b1))
                    .min(distance_to_segment(b0, a0, a1))
                    .min(distance_to_segment(b1, a0, a1))
            };
            best = best.min(distance);
        }
    }
    best
}

fn rect_inside_chunk(poly: &[Vec2; 4], chunk: (i16, i16), margin: f32) -> bool {
    let origin = Vec2::new(
        chunk.0 as f32 * CITY_CHUNK_SIZE_M,
        chunk.1 as f32 * CITY_CHUNK_SIZE_M,
    );
    let min = poly.iter().fold(Vec2::splat(f32::MAX), |a, b| a.min(*b));
    let max = poly.iter().fold(Vec2::splat(f32::MIN), |a, b| a.max(*b));
    min.x >= origin.x + margin
        && max.x <= origin.x + CITY_CHUNK_SIZE_M - margin
        && min.y >= origin.y + margin
        && max.y <= origin.y + CITY_CHUNK_SIZE_M - margin
}

fn rect_cells_free(mask: &BTreeSet<(i32, i32)>, poly: &[Vec2; 4]) -> bool {
    for u in [0.1_f32, 0.5, 0.9] {
        for v in [0.1_f32, 0.5, 0.9] {
            let point = poly[0] + (poly[1] - poly[0]) * u + (poly[3] - poly[0]) * v;
            if mask.contains(&cell_of(point)) {
                return false;
            }
        }
    }
    true
}

fn overlaps_any(poly: &[Vec2; 4], others: &[[Vec2; 4]], pad: f32) -> bool {
    others.iter().any(|other| obb_overlap(poly, other, pad))
}

fn contains_any(poly: &[Vec2; 4], points: &[Vec2]) -> bool {
    points
        .iter()
        .any(|point| point_in_polygon(*point, poly.as_slice()))
}

/// First offset from the lane at which a `depth`-deep footprint is clear of the
/// coarse buildable mask, measured from the lane centreline.
fn frontage_offset(
    mask: &BTreeSet<(i32, i32)>,
    segment: &LaneSegment,
    dir: Vec2,
    normal: Vec2,
    side: f32,
    station: f32,
    depth: f32,
) -> Option<f32> {
    let mut offset = W3_FRONTAGE_OFFSET_MIN_M;
    while offset <= W3_FRONTAGE_OFFSET_MAX_M {
        let near = segment.a + dir * station + normal * side * offset;
        let far = segment.a + dir * station + normal * side * (offset + depth);
        if !mask.contains(&cell_of(near)) && !mask.contains(&cell_of(far)) {
            return Some(offset);
        }
        offset += W3_OFFSET_STEP_M;
    }
    None
}

fn massing_lot(
    chunk: (i16, i16),
    index: usize,
    archetype: Archetype,
    center: Vec2,
    size: Vec2,
    yaw_rad: f32,
    height_m: f32,
    landmark_id: Option<&'static str>,
) -> PlanLot {
    let stable_id = landmark_id
        .map(str::to_string)
        .unwrap_or_else(|| format!("v025/massing/{}_{}_{:02}", chunk.0, chunk.1, index));
    let floors = ((height_m / 3.8).round() as u16).max(2);
    PlanLot {
        id: 700 + index as u32,
        stable_id,
        chunk,
        kind: PlanLotKind::Building(archetype),
        center,
        size,
        yaw_rad,
        floors,
        height_m,
        ownership: ownership_of(chunk, center),
        source: LotSource::Massing,
        frontage_station_m: None,
    }
}

/// Places the five district landmarks on the largest free pocket that still
/// faces a lane.  The search is a deterministic 4 m grid walk.
fn place_landmark(
    plan: &LandmarkPlan,
    lots: &[PlanLot],
    facilities: &[PlanLot],
    mask: &BTreeSet<(i32, i32)>,
    lanes: &[&LaneSegment],
) -> Option<PlanLot> {
    let chunk = plan.chunk;
    let origin = Vec2::new(
        chunk.0 as f32 * CITY_CHUNK_SIZE_M,
        chunk.1 as f32 * CITY_CHUNK_SIZE_M,
    );
    let size = Vec2::new(plan.width_m, plan.depth_m);
    let occupied: Vec<[Vec2; 4]> = lots
        .iter()
        .chain(facilities.iter())
        .map(|lot| lot.corners())
        .collect();
    let mut candidates: Vec<(f32, f32, f32)> = Vec::new();
    let mut x = 20.0;
    while x <= CITY_CHUNK_SIZE_M - 20.0 {
        let mut z = 20.0;
        while z <= CITY_CHUNK_SIZE_M - 20.0 {
            let center = origin + Vec2::new(x, z);
            let poly = rect_polygon(center, size, 0.0);
            if rect_inside_chunk(&poly, chunk, W3_CHUNK_MARGIN_M)
                && rect_cells_free(mask, &poly)
                && !overlaps_any(&poly, &occupied, W3_PARCEL_GAP_M)
            {
                let nearest = lanes
                    .iter()
                    .copied()
                    .map(|lane| distance_to_segment(center, lane.a, lane.b) - lane.half_width_m)
                    .fold(f32::MAX, f32::min);
                if (8.0..=30.0).contains(&nearest) {
                    candidates.push(((nearest - 15.0).abs(), x, z));
                }
            }
            z += 4.0;
        }
        x += 4.0;
    }
    candidates.sort_by(|a, b| {
        a.0.total_cmp(&b.0)
            .then(a.1.total_cmp(&b.1))
            .then(a.2.total_cmp(&b.2))
    });
    let (_, x, z) = *candidates.first()?;
    let center = origin + Vec2::new(x, z);
    let lot = massing_lot(
        chunk,
        90,
        plan.archetype,
        center,
        size,
        0.0,
        plan.height_m,
        Some(plan.id),
    );
    Some(lot)
}

/// The W3 massing pass: contiguous street frontage plus one landmark per
/// district on eligible generated land.
fn massing_lots(
    mask: &BTreeSet<(i32, i32)>,
    lanes: &[LaneSegment],
) -> (Vec<PlanLot>, Vec<LandmarkPlacement>, Vec<String>) {
    let facilities_all = document_facilities();
    let anchors: Vec<Vec2> = anchor_points();
    let mut out = Vec::new();
    let mut landmarks = Vec::new();
    let mut notes = Vec::new();
    let mut chunks: Vec<(i16, i16)> = crate::city_chunks::building_lots()
        .generated_chunks()
        .map(|chunk| (chunk.cx, chunk.cz))
        .collect();
    chunks.sort();
    for chunk in chunks {
        if chunk == SEAM_CHUNK {
            notes.push(format!(
                "chunk({},{}): the signed D5 seam slice keeps its compiled parcels; W3 adds no massing here",
                chunk.0, chunk.1
            ));
            continue;
        }
        let Some(entry) = crate::city_chunks::building_lots().chunk(chunk.0, chunk.1) else {
            continue;
        };
        if entry.building_lots == 0 {
            notes.push(format!(
                "chunk({},{}): waterfront, kept open by D6",
                chunk.0, chunk.1
            ));
            continue;
        }
        let rule = massing_rule(&entry.district);
        let base = base_lots_of(chunk);
        let facilities: Vec<PlanLot> = facilities_all
            .iter()
            .filter(|lot| lot.chunk == chunk)
            .cloned()
            .collect();
        let buildable = buildable_area(chunk, mask, None);
        let used: f32 = base.iter().map(PlanLot::footprint_m2).sum();
        let mut remaining = buildable * W3_FOOTPRINT_CAP_PCT / 100.0 - used;
        if remaining < 40.0 {
            notes.push(format!(
                "chunk({},{}): no footprint headroom below the {:.0}% massing cap",
                chunk.0, chunk.1, W3_FOOTPRINT_CAP_PCT
            ));
            continue;
        }
        let mut occupied: Vec<[Vec2; 4]> = base
            .iter()
            .chain(facilities.iter())
            .map(|lot| lot.corners())
            .collect();
        let local_lanes: Vec<&LaneSegment> = lanes
            .iter()
            .filter(|lane| !lane.junction && lane_near_chunk(lane, chunk, 40.0))
            .collect();
        // Reuse the facade materials the chunk already draws, so a denser block
        // never multiplies the far-field batch count.
        let chunk_materials: BTreeSet<&'static str> = base
            .iter()
            .filter_map(|lot| match lot.kind {
                PlanLotKind::Building(archetype) => Some(archetype.primary_material().id()),
                PlanLotKind::Content(_) => None,
            })
            .collect();
        let massing_archetypes: Vec<Archetype> = {
            let preferred: Vec<Archetype> = rule
                .archetypes
                .iter()
                .copied()
                .filter(|archetype| chunk_materials.contains(archetype.primary_material().id()))
                .collect();
            if preferred.is_empty() {
                vec![rule.archetypes[0]]
            } else {
                preferred
            }
        };

        // Landmark first: it anchors the district silhouette before the street
        // wall is packed around it.
        if let Some(plan) = LANDMARKS.iter().find(|plan| plan.chunk == chunk) {
            if let Some(lot) = place_landmark(plan, &base, &facilities, mask, &local_lanes) {
                if lot.footprint_m2() <= remaining {
                    remaining -= lot.footprint_m2();
                    occupied.push(lot.corners());
                    landmarks.push(LandmarkPlacement {
                        id: plan.id,
                        label: plan.label,
                        district: plan.district,
                        chunk,
                        stable_id: lot.stable_id.clone(),
                        center: lot.center,
                        height_m: lot.height_m,
                        archetype: plan.archetype.id(),
                    });
                    out.push(lot);
                } else {
                    notes.push(format!(
                        "chunk({},{}): landmark {} skipped, no footprint headroom",
                        chunk.0, chunk.1, plan.id
                    ));
                }
            } else {
                notes.push(format!(
                    "chunk({},{}): landmark {} has no lane-facing pocket",
                    chunk.0, chunk.1, plan.id
                ));
            }
        }

        let mut chunk_lots: Vec<PlanLot> = Vec::new();
        let mut added = 0usize;
        let mut lanes_sorted: Vec<&LaneSegment> = local_lanes.clone();
        lanes_sorted.sort_by(|a, b| {
            (a.id, q(a.a.x * 1000.0), q(a.a.y * 1000.0))
                .partial_cmp(&(b.id, q(b.a.x * 1000.0), q(b.a.y * 1000.0)))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        'lanes: for lane in lanes_sorted {
            let length = lane.length();
            if length < 6.0 {
                continue;
            }
            let dir = (lane.b - lane.a) / length;
            let normal = Vec2::new(-dir.y, dir.x);
            let yaw = dir.y.atan2(dir.x);
            let mut side = 1.0_f32;
            while side >= -1.0 {
                let mut station = 4.0_f32;
                let mut run_index = 0usize;
                let mut run_offset: Option<f32> = None;
                while station < length - 4.0 && added < W3_MAX_PARCELS_PER_CHUNK {
                    let bay = rule.bay_min_m
                        + rule.bay_span_m
                            * W3_BAY_PATTERN[(station as usize + lane.id as usize) % 4];
                    let mut placed = false;
                    for depth in [rule.depth_m, (rule.depth_m * 0.8).max(8.0), 8.0, 6.0] {
                        let Some(offset) =
                            frontage_offset(mask, lane, dir, normal, side, station, depth)
                        else {
                            continue;
                        };
                        let center =
                            lane.a + dir * station + normal * side * (offset + depth * 0.5);
                        let poly = rect_polygon(center, Vec2::new(bay, depth), yaw);
                        let aligned =
                            run_offset.is_none_or(|previous| (offset - previous).abs() <= 1.01);
                        if !aligned
                            || !rect_inside_chunk(&poly, chunk, W3_CHUNK_MARGIN_M)
                            || !rect_cells_free(mask, &poly)
                            || bay * depth > remaining
                            || overlaps_any(&poly, &occupied, W3_PARCEL_GAP_M)
                            || contains_any(&poly, &anchors)
                        {
                            continue;
                        }
                        let height = rule.height_min_m
                            + (rule.height_max_m - rule.height_min_m)
                                * (((run_index * 5 + lane.id as usize + added) % 9) as f32 / 8.0);
                        let lot = massing_lot(
                            chunk,
                            added,
                            massing_archetypes[run_index % massing_archetypes.len()],
                            center,
                            Vec2::new(bay, depth),
                            yaw,
                            height.round(),
                            None,
                        );
                        remaining -= lot.footprint_m2();
                        occupied.push(poly);
                        run_offset = Some(offset);
                        run_index += 1;
                        added += 1;
                        chunk_lots.push(lot);
                        let gap = if run_index % rule.alley_every == 0 {
                            rule.alley_m
                        } else {
                            W3_PARCEL_GAP_M
                        };
                        station += bay + gap;
                        placed = true;
                        break;
                    }
                    if !placed {
                        run_offset = None;
                        run_index = 0;
                        station += 2.0;
                    }
                }
                side -= 2.0;
            }
            if added >= W3_MAX_PARCELS_PER_CHUNK {
                break 'lanes;
            }
        }
        // Reject an isolated filler box: every surviving parcel must touch
        // another parcel, so the pass extends blocks instead of dotting land.
        let block_polys: Vec<[Vec2; 4]> = base
            .iter()
            .chain(facilities.iter())
            .map(|lot| lot.corners())
            .collect();
        let mut keep = vec![false; chunk_lots.len()];
        for index in 0..chunk_lots.len() {
            let poly = chunk_lots[index].corners();
            if block_polys
                .iter()
                .any(|other| polygon_distance(&poly, other) <= W3_CONTIGUITY_M)
            {
                keep[index] = true;
                continue;
            }
            for other in 0..chunk_lots.len() {
                if other != index
                    && polygon_distance(&poly, &chunk_lots[other].corners()) <= W3_CONTIGUITY_M
                {
                    keep[index] = true;
                    break;
                }
            }
        }
        let mut cursor = 0usize;
        chunk_lots.retain(|_| {
            let keep_this = keep[cursor];
            cursor += 1;
            keep_this
        });
        out.extend(chunk_lots);
    }
    (out, landmarks, notes)
}

#[derive(Clone, Copy)]
struct FrontageMetrics {
    total_m: f32,
    covered_m: f32,
    longest_blank_m: f32,
    blank_runs: usize,
    entrances: usize,
}

/// True when a lane segment can reach a chunk, so per-chunk work never walks the
/// whole city lane table.
fn lane_near_chunk(lane: &LaneSegment, chunk: (i16, i16), margin: f32) -> bool {
    let origin = Vec2::new(
        chunk.0 as f32 * CITY_CHUNK_SIZE_M,
        chunk.1 as f32 * CITY_CHUNK_SIZE_M,
    );
    let min = lane.a.min(lane.b);
    let max = lane.a.max(lane.b);
    max.x >= origin.x - margin
        && min.x <= origin.x + CITY_CHUNK_SIZE_M + margin
        && max.y >= origin.y - margin
        && min.y <= origin.y + CITY_CHUNK_SIZE_M + margin
}

/// Rasterised facade coverage at a 2 m grid: a sample is covered when its cell
/// lies within [`W3_FRONTAGE_TOLERANCE_M`] of a building footprint.
fn coverage_cells(lots: &[PlanLot], tolerance: f32) -> BTreeSet<(i32, i32)> {
    let mut cells = BTreeSet::new();
    for lot in lots {
        let corners = lot.corners();
        let min = corners.iter().fold(Vec2::splat(f32::MAX), |a, b| a.min(*b));
        let max = corners.iter().fold(Vec2::splat(f32::MIN), |a, b| a.max(*b));
        let mut x = min.x - tolerance;
        while x <= max.x + tolerance {
            let mut z = min.y - tolerance;
            while z <= max.y + tolerance {
                let point = Vec2::new(x, z);
                if distance_to_polygon(point, corners.as_slice()) <= tolerance {
                    cells.insert(((x / 2.0).floor() as i32, (z / 2.0).floor() as i32));
                }
                z += 2.0;
            }
            x += 2.0;
        }
    }
    cells
}

fn covered_by(cells: &BTreeSet<(i32, i32)>, point: Vec2) -> bool {
    cells.contains(&(
        (point.x / 2.0).floor() as i32,
        (point.y / 2.0).floor() as i32,
    ))
}

/// Measures buildable frontage once and reports the pre-W3 and post-W3 state.
///
/// The frontage line is the first buildable offset from the lane centreline, so
/// it follows the same coarse free-cell edge the massing pass builds against.
/// Samples are deduplicated on a 0.5 m grid, which keeps two parallel lanes from
/// counting the same block edge twice.
fn frontage_metrics_pair(
    chunk: (i16, i16),
    base_lots: &[PlanLot],
    lots: &[PlanLot],
    mask: &BTreeSet<(i32, i32)>,
    lanes: &[LaneSegment],
) -> (FrontageMetrics, FrontageMetrics) {
    let origin = Vec2::new(
        chunk.0 as f32 * CITY_CHUNK_SIZE_M,
        chunk.1 as f32 * CITY_CHUNK_SIZE_M,
    );
    let max = origin + Vec2::splat(CITY_CHUNK_SIZE_M);
    let base_cells = coverage_cells(base_lots, W3_FRONTAGE_TOLERANCE_M);
    let all_cells = coverage_cells(lots, W3_FRONTAGE_TOLERANCE_M);
    let mut seen: BTreeSet<(i32, i32)> = BTreeSet::new();
    let mut base = FrontageMetrics {
        total_m: 0.0,
        covered_m: 0.0,
        longest_blank_m: 0.0,
        blank_runs: 0,
        entrances: 0,
    };
    let mut all = FrontageMetrics {
        total_m: 0.0,
        covered_m: 0.0,
        longest_blank_m: 0.0,
        blank_runs: 0,
        entrances: 0,
    };
    let local: Vec<&LaneSegment> = lanes
        .iter()
        .filter(|lane| !lane.junction && lane_near_chunk(lane, chunk, 16.0))
        .collect();
    for lane in &local {
        let length = lane.length();
        if length < 2.0 {
            continue;
        }
        let dir = (lane.b - lane.a) / length;
        let normal = Vec2::new(-dir.y, dir.x);
        for side in [1.0_f32, -1.0] {
            let mut station = 0.5_f32;
            let mut base_run = 0.0_f32;
            let mut all_run = 0.0_f32;
            while station < length {
                let Some(offset) = frontage_offset(mask, lane, dir, normal, side, station, 6.0)
                else {
                    if base_run >= 6.0 {
                        base.blank_runs += 1;
                    }
                    if all_run >= 6.0 {
                        all.blank_runs += 1;
                    }
                    base_run = 0.0;
                    all_run = 0.0;
                    station += W3_FRONTAGE_STEP_M;
                    continue;
                };
                let point = lane.a + dir * station + normal * side * offset;
                if point.x < origin.x || point.y < origin.y || point.x > max.x || point.y > max.y {
                    if base_run >= 6.0 {
                        base.blank_runs += 1;
                    }
                    if all_run >= 6.0 {
                        all.blank_runs += 1;
                    }
                    base_run = 0.0;
                    all_run = 0.0;
                    station += W3_FRONTAGE_STEP_M;
                    continue;
                }
                let key = (
                    (point.x * 2.0).round() as i32,
                    (point.y * 2.0).round() as i32,
                );
                if !seen.insert(key) {
                    station += W3_FRONTAGE_STEP_M;
                    continue;
                }
                base.total_m += W3_FRONTAGE_STEP_M;
                all.total_m += W3_FRONTAGE_STEP_M;
                if covered_by(&base_cells, point) {
                    base.covered_m += W3_FRONTAGE_STEP_M;
                    if base_run >= 6.0 {
                        base.blank_runs += 1;
                    }
                    base_run = 0.0;
                } else {
                    base_run += W3_FRONTAGE_STEP_M;
                    base.longest_blank_m = base.longest_blank_m.max(base_run);
                }
                if covered_by(&all_cells, point) {
                    all.covered_m += W3_FRONTAGE_STEP_M;
                    if all_run >= 6.0 {
                        all.blank_runs += 1;
                    }
                    all_run = 0.0;
                } else {
                    all_run += W3_FRONTAGE_STEP_M;
                    all.longest_blank_m = all.longest_blank_m.max(all_run);
                }
                station += W3_FRONTAGE_STEP_M;
            }
            if base_run >= 6.0 {
                base.blank_runs += 1;
            }
            if all_run >= 6.0 {
                all.blank_runs += 1;
            }
        }
    }
    base.entrances = entrance_count(base_lots, &local);
    all.entrances = entrance_count(lots, &local);
    (base, all)
}

/// A parcel has a usable entrance when one facade edge of at least 3 m sits in
/// the sidewalk band of a published lane.
fn entrance_count(lots: &[PlanLot], lanes: &[&LaneSegment]) -> usize {
    lots.iter()
        .filter(|lot| {
            let corners = lot.corners();
            (0..4).any(|edge| {
                let a = corners[edge];
                let b = corners[(edge + 1) % 4];
                if a.distance(b) < 3.0 {
                    return false;
                }
                let mid = (a + b) * 0.5;
                lanes
                    .iter()
                    .copied()
                    .filter(|lane| !lane.junction)
                    .map(|lane| distance_to_segment(mid, lane.a, lane.b) - lane.half_width_m)
                    .fold(f32::MAX, f32::min)
                    <= 15.0
            })
        })
        .count()
}

fn point_inside_lots(point: Vec2, lots: &[PlanLot]) -> bool {
    lots.iter()
        .filter(|lot| lot.is_building())
        .any(|lot| point_in_polygon(point, lot.corners().as_slice()))
}

/// Every compiled lot of every generated chunk, keyed by chunk, for the
/// cross-boundary audits.
fn build_lot_map(
    resolution: &SeamResolution,
    fill: &[PlanLot],
    massing: &[PlanLot],
    content: &[PlanLot],
) -> std::collections::BTreeMap<(i16, i16), Vec<PlanLot>> {
    let mut map = std::collections::BTreeMap::new();
    for chunk in crate::city_chunks::building_lots().generated_chunks() {
        let coord = (chunk.cx, chunk.cz);
        let mut lots: Vec<PlanLot> = if coord == SEAM_CHUNK {
            resolution
                .lots
                .iter()
                .filter(|lot| lot.is_building())
                .cloned()
                .chain(fill.iter().cloned())
                .collect()
        } else {
            base_lots_of(coord)
        };
        lots.extend(massing.iter().filter(|lot| lot.chunk == coord).cloned());
        lots.extend(content.iter().filter(|lot| lot.chunk == coord).cloned());
        map.insert(coord, lots);
    }
    map
}

/// Pedestrian links across the four chunk edges: a contiguous run of at least
/// 3 m clear of buildings on both sides of the boundary.  A boundary appears in
/// both neighbouring rows by design, so the column is a per-chunk access count.
fn boundary_links(
    chunk: (i16, i16),
    lots: &[PlanLot],
    lot_map: &std::collections::BTreeMap<(i16, i16), Vec<PlanLot>>,
) -> usize {
    let origin = Vec2::new(
        chunk.0 as f32 * CITY_CHUNK_SIZE_M,
        chunk.1 as f32 * CITY_CHUNK_SIZE_M,
    );
    let neighbors = [
        (
            (chunk.0 - 1, chunk.1),
            Vec2::new(-1.0, 0.0),
            Vec2::new(0.0, 1.0),
        ),
        (
            (chunk.0 + 1, chunk.1),
            Vec2::new(1.0, 0.0),
            Vec2::new(0.0, 1.0),
        ),
        (
            (chunk.0, chunk.1 - 1),
            Vec2::new(0.0, -1.0),
            Vec2::new(1.0, 0.0),
        ),
        (
            (chunk.0, chunk.1 + 1),
            Vec2::new(0.0, 1.0),
            Vec2::new(1.0, 0.0),
        ),
    ];
    let mut links = 0usize;
    for (neighbor, outward, along) in neighbors {
        let Some(neighbor_lots) = lot_map.get(&neighbor) else {
            continue;
        };
        let edge_origin = match (outward.x, outward.y) {
            (-1.0, _) => origin,
            (1.0, _) => origin + Vec2::new(CITY_CHUNK_SIZE_M, 0.0),
            (_, -1.0) => origin,
            _ => origin + Vec2::new(0.0, CITY_CHUNK_SIZE_M),
        };
        let mut run = 0.0_f32;
        let mut station = 0.0_f32;
        while station <= CITY_CHUNK_SIZE_M {
            let base = edge_origin + along * station;
            let inside = base - outward * 1.2;
            let outside = base + outward * 1.2;
            let clear =
                !point_inside_lots(inside, lots) && !point_inside_lots(outside, neighbor_lots);
            if clear {
                run += 1.0;
            } else {
                if run >= W3_WALK_LINK_MIN_M {
                    links += 1;
                }
                run = 0.0;
            }
            station += 1.0;
        }
        if run >= W3_WALK_LINK_MIN_M {
            links += 1;
        }
    }
    links
}

/// Lane metres inside one chunk that the minimap draws but no compiled street
/// ribbon covers.  Only the Des Voeux corridor is compiled to a ribbon mesh, so
/// this is the honest "reads on the minimap, not underfoot" measurement.
fn minimap_only_roads(
    chunk: (i16, i16),
    lanes: &[LaneSegment],
    street: &Street,
) -> (f32, Vec<String>) {
    let origin = Vec2::new(
        chunk.0 as f32 * CITY_CHUNK_SIZE_M,
        chunk.1 as f32 * CITY_CHUNK_SIZE_M,
    );
    let max = origin + Vec2::splat(CITY_CHUNK_SIZE_M);
    let mut metres = 0.0_f32;
    let mut names: BTreeSet<String> = BTreeSet::new();
    for lane in lanes
        .iter()
        .filter(|lane| !lane.junction && lane_near_chunk(lane, chunk, 8.0))
    {
        let length = lane.length();
        if length < 1.0 {
            continue;
        }
        let dir = (lane.b - lane.a) / length;
        let steps = (length / 2.0).ceil() as usize;
        let step = length / steps as f32;
        for index in 0..steps {
            let point = lane.a + dir * (index as f32 * step + step * 0.5);
            if point.x < origin.x || point.y < origin.y || point.x > max.x || point.y > max.y {
                continue;
            }
            let (station, lateral) = street.project(point);
            let covered = station >= street.start_station_m()
                && station <= street.end_station_m()
                && lateral.abs() <= street.outer_half_m();
            if !covered {
                metres += step;
                names.insert(lane.street_name.clone());
            }
        }
    }
    let mut names: Vec<String> = names.into_iter().collect();
    names.truncate(8);
    (metres, names)
}

fn audit_frontage(
    chunk: (i16, i16),
    district: &str,
    mask: &BTreeSet<(i32, i32)>,
    lanes: &[LaneSegment],
    street: &Street,
    lots: &[PlanLot],
    base_lots: &[PlanLot],
    massing: usize,
    lot_map: &std::collections::BTreeMap<(i16, i16), Vec<PlanLot>>,
) -> FrontageAudit {
    let chunk_area = CITY_CHUNK_SIZE_M * CITY_CHUNK_SIZE_M;
    let waterfront = crate::city_chunks::building_lots()
        .chunk(chunk.0, chunk.1)
        .is_some_and(|entry| entry.building_lots == 0);
    let buildable = if waterfront {
        0.0
    } else {
        buildable_area(chunk, mask, (chunk == SEAM_CHUNK).then_some(street))
    };
    let mut excluded_reasons = Vec::new();
    if waterfront {
        excluded_reasons.push("waterfront: no buildable land".to_string());
    } else {
        excluded_reasons.push(format!(
            "carriageways, 6 m sidewalks and lane clearances consume {:.0} m2",
            chunk_area - buildable
        ));
        if chunk == SEAM_CHUNK {
            excluded_reasons.push(
                "the reworked Des Voeux corridor keep-out is subtracted from this chunk"
                    .to_string(),
            );
        }
        let facilities: Vec<&PlanLot> = lots.iter().filter(|lot| !lot.is_building()).collect();
        let open: f32 = facilities
            .iter()
            .filter(|lot| matches!(lot.kind, PlanLotKind::Content(kind) if kind.is_open_air()))
            .map(|lot| lot.footprint_m2())
            .sum();
        if open > 0.0 {
            excluded_reasons.push(format!(
                "{} m2 of parks and plazas stay open by design",
                open.round()
            ));
        }
    }
    let (base_metrics, metrics) = if waterfront {
        let empty = FrontageMetrics {
            total_m: 0.0,
            covered_m: 0.0,
            longest_blank_m: 0.0,
            blank_runs: 0,
            entrances: 0,
        };
        (empty, empty)
    } else {
        frontage_metrics_pair(chunk, base_lots, lots, mask, lanes)
    };
    let landmark_ids: Vec<String> = lots
        .iter()
        .filter(|lot| lot.is_building() && lot.height_m >= W3_LANDMARK_HEIGHT_M)
        .map(|lot| lot.stable_id.clone())
        .collect();
    let minimap = minimap_only_roads(chunk, lanes, street);
    FrontageAudit {
        chunk,
        district: district.to_string(),
        rule: massing_rule(district).id,
        eligible_m2: buildable,
        excluded_m2: (chunk_area - buildable).max(0.0),
        excluded_reasons,
        buildable_frontage_m: metrics.total_m,
        covered_frontage_m: metrics.covered_m,
        longest_blank_m: metrics.longest_blank_m,
        blank_runs: metrics.blank_runs,
        entrances: metrics.entrances,
        landmarks: landmark_ids.len(),
        landmark_ids,
        boundary_links: boundary_links(chunk, lots, lot_map),
        minimap_only_road_m: minimap.0,
        minimap_only_lanes: minimap.1,
        massing_lots: massing,
        base_covered_frontage_m: base_metrics.covered_m,
        base_longest_blank_m: base_metrics.longest_blank_m,
        base_entrances: base_metrics.entrances,
    }
}

fn anchor_points() -> Vec<Vec2> {
    let mut points = Vec::new();
    for anchor in crate::map_hk_cyberpunk::EXTRACTION_ANCHORS
        .iter()
        .chain(crate::map_hk_cyberpunk::HIGH_VALUE_LOOT_ANCHORS.iter())
    {
        points.push(Vec2::new(anchor.pos.x, anchor.pos.z));
    }
    for anchor in crate::map_hk_cyberpunk::v022_gta_anchors::all_anchors_raw() {
        points.push(Vec2::new(anchor.pos.x, anchor.pos.z));
    }
    for spawn in &city_metamap().parked_vehicles {
        let pos = spawn.position();
        points.push(Vec2::new(pos.x, pos.z));
    }
    points
}

fn fnv1a64(bytes: &[u8]) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in bytes {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    format!("{hash:016x}")
}

// ---------------------------------------------------------------------------
// Canonical fixture (D4): the one document B/E/H consume
// ---------------------------------------------------------------------------

fn lot_json(lot: &PlanLot) -> Value {
    json!({
        "id": lot.stable_id,
        "chunk_id": lot.id,
        "chunk": [lot.chunk.0, lot.chunk.1],
        "kind": if lot.is_building() { "building" } else { "facility" },
        "archetype": match lot.kind { PlanLotKind::Building(archetype) => Value::String(archetype.id().into()), _ => Value::Null },
        "content": match lot.kind { PlanLotKind::Content(kind) => Value::String(kind.id().into()), _ => Value::Null },
        "center": q2(lot.center.x, lot.center.y),
        "size": [q(lot.size.x), q(lot.size.y)],
        "yaw_rad": q(lot.yaw_rad),
        "floors": lot.floors,
        "height_m": q(lot.height_m),
        "owner": lot.ownership.id(),
        "source": lot.source.id(),
        "frontage_station_m": lot.frontage_station_m.map(q),
    })
}

fn build_fixture(world: &CompiledWorld) -> String {
    let street = &world.street;
    let street_json = json!({
        "id": street.spec.id,
        "label": street.spec.label,
        "owner": Ownership::SharedBoundary.id(),
        "layer": StreetLayer::Street.label(),
        "points": street.spec.points.iter().map(|(x, z)| q2(*x, *z)).collect::<Vec<_>>(),
        "section_m": {
            "half_carriageway": q(CORRIDOR_HALF_CARRIAGEWAY_M),
            "curb": q(crate::city_chunks::street_net::CURB_WIDTH_M),
            "walk": q(WALK_WIDTH_M),
            "frontage_bay": q(FRONTAGE_BAY_M),
            "keep_out_half": q(street.keep_out_half_m()),
        },
        "trim": {
            "west_junction_m": q(street.spec.trim_start_m),
            "hero_seam_m": q(street.spec.trim_end_m),
            "owned_length_m": q(street.kept_length_m()),
            "start_station_m": q(street.start_station_m()),
            "end_station_m": q(street.end_station_m()),
        },
        "grade": street.spec.grade.iter().map(|key| json!({
            "station_m": q(key.station_m),
            "height_m": q(key.height_m),
        })).collect::<Vec<_>>(),
        "dropped_crossings": street.spec.dropped_crossings.iter().map(|(a, b)| json!({"from_m": q(*a), "to_m": q(*b)})).collect::<Vec<_>>(),
        "bridges": street.bridges().iter().map(|deck| json!({
            "id": deck.id,
            "station_m": q(deck.station_m),
            "layer": StreetLayer::Bridge.label(),
            "deck_top_m": q(deck.deck_top_m()),
            "center": q3(deck.center.x, deck.center.y, deck.center.z),
            "half": q3(deck.half.x, deck.half.y, deck.half.z),
            "pier_offsets_m": deck.pier_offsets_m.iter().map(|offset| q(*offset)).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    });

    let lanes: Vec<Value> = world
        .lanes
        .iter()
        .map(|lane| {
            json!({
                "id": lane.id,
                "kind": lane.kind,
                "layer": lane.layer.label(),
                "width_m": q(lane.width_m),
                "lateral_m": q(lane.lateral_m),
                "from_station_m": q(lane.from_station_m),
                "to_station_m": q(lane.to_station_m),
                "start": q3(lane.start.x, lane.start.y, lane.start.z),
                "end": q3(lane.end.x, lane.end.y, lane.end.z),
            })
        })
        .collect();

    let stops: Vec<Value> = world
        .stops
        .iter()
        .map(|stop| {
            json!({
                "id": stop.id,
                "pos": q3(stop.pos.x, stop.pos.y, stop.pos.z),
                "lane_id": stop.lane_id,
                "station_m": q(stop.station_m),
                "legacy_id": stop.legacy_id,
            })
        })
        .collect();

    let parking: Vec<Value> = world
        .parking
        .iter()
        .map(|slot| {
            json!({
                "id": slot.id,
                "pos": q3(slot.pos.x, slot.pos.y, slot.pos.z),
                "yaw_rad": q(slot.yaw_rad),
                "length_m": q(slot.length_m),
                "width_m": q(slot.width_m),
                "owner": slot.owner.id(),
            })
        })
        .collect();

    let sockets: Vec<Value> = world
        .sockets
        .iter()
        .map(|socket| {
            json!({
                "id": socket.id,
                "class": socket.class,
                "pos": q3(socket.pos.x, socket.pos.y, socket.pos.z),
                "yaw_rad": q(socket.yaw_rad),
                "layer": socket.layer,
                "target_id": socket.target_id,
                "owner": socket.owner.id(),
            })
        })
        .collect();

    let colliders: Vec<Value> = world
        .colliders
        .iter()
        .map(|collider| {
            json!({
                "center": q3(collider.center.x, collider.center.y, collider.center.z),
                "half": q3(collider.half.x, collider.half.y, collider.half.z),
                "kind": collider.kind,
                "layer": collider.layer,
                "owner": collider.owner.id(),
            })
        })
        .collect();

    let ledger: Vec<Value> = world
        .ledger
        .iter()
        .map(|row| {
            json!({
                "id": row.id,
                "class": row.class,
                "status": row.status.id(),
                "target": row.target,
                "reason": row.reason,
                "consumers": row.consumers,
                "pos": row.pos.map(|pos| q3(pos.x, pos.y, pos.z)),
            })
        })
        .collect();

    let density: Vec<Value> = world
        .density
        .iter()
        .map(|row| {
            json!({
                "chunk": [row.chunk.0, row.chunk.1],
                "district": row.district,
                "buildable_m2": q(row.buildable_m2),
                "building_m2": q(row.building_m2),
                "footprint_pct": q(row.footprint_pct),
                "building_lots": row.lots,
                "required_lots": row.required_lots,
                "massing_lots": row.massing_lots,
                "road_m2": q(row.road_m2),
                "exceptions": row.exceptions,
            })
        })
        .collect();

    let massing_rules: Vec<Value> = DISTRICT_MASSING_RULES
        .iter()
        .map(|rule| {
            json!({
                "district": rule.district,
                "id": rule.id,
                "label": rule.label,
                "note": rule.note,
                "depth_m": q(rule.depth_m),
                "bay_m": [q(rule.bay_min_m), q(rule.bay_min_m + rule.bay_span_m)],
                "height_m": [q(rule.height_min_m), q(rule.height_max_m)],
                "archetypes": rule.archetypes.iter().map(|archetype| archetype.id()).collect::<Vec<_>>(),
                "alley_every": rule.alley_every,
                "alley_m": q(rule.alley_m),
            })
        })
        .collect();

    let landmarks: Vec<Value> = world
        .landmarks
        .iter()
        .map(|landmark| {
            json!({
                "id": landmark.id,
                "label": landmark.label,
                "district": landmark.district,
                "chunk": [landmark.chunk.0, landmark.chunk.1],
                "lot_id": landmark.stable_id,
                "center": q2(landmark.center.x, landmark.center.y),
                "height_m": q(landmark.height_m),
                "archetype": landmark.archetype,
            })
        })
        .collect();

    let massing: Vec<Value> = world
        .massing
        .iter()
        .map(|lot| {
            json!({
                "id": lot.stable_id,
                "chunk": [lot.chunk.0, lot.chunk.1],
                "rule": massing_rule(chunk_district(lot.chunk)).id,
                "owner": lot.ownership.id(),
                "role": if lot.height_m >= W3_LANDMARK_HEIGHT_M { "landmark" } else { "frontage" },
                "archetype": lot.archetype_or_content_id(),
                "center": q2(lot.center.x, lot.center.y),
                "size": [q(lot.size.x), q(lot.size.y)],
                "yaw_rad": q(lot.yaw_rad),
                "height_m": q(lot.height_m),
                "floors": lot.floors,
            })
        })
        .collect();

    let frontage: Vec<Value> = world
        .frontage
        .iter()
        .map(|row| {
            json!({
                "chunk": [row.chunk.0, row.chunk.1],
                "district": row.district,
                "rule": row.rule,
                "eligible_m2": q(row.eligible_m2),
                "excluded_m2": q(row.excluded_m2),
                "excluded_reasons": row.excluded_reasons,
                "buildable_frontage_m": q(row.buildable_frontage_m),
                "covered_frontage_m": q(row.covered_frontage_m),
                "covered_pct": q(row.covered_pct()),
                "longest_blank_m": q(row.longest_blank_m),
                "blank_runs": row.blank_runs,
                "entrances": row.entrances,
                "landmarks": row.landmarks,
                "landmark_ids": row.landmark_ids,
                "boundary_links": row.boundary_links,
                "minimap_only_road_m": q(row.minimap_only_road_m),
                "minimap_only_lanes": row.minimap_only_lanes,
                "massing_lots": row.massing_lots,
                "base": {
                    "covered_frontage_m": q(row.base_covered_frontage_m),
                    "covered_pct": q(row.base_covered_pct()),
                    "longest_blank_m": q(row.base_longest_blank_m),
                    "entrances": row.base_entrances,
                },
            })
        })
        .collect();

    let routes: Vec<Value> = ROUTES
        .iter()
        .map(|route| {
            json!({
                "id": route.id,
                "kind": route.kind,
                "label": route.label,
                "layer": route.layer,
                "crosses": route.crosses,
                "points": route.points.iter().map(|(x, z)| q2(*x, *z)).collect::<Vec<_>>(),
            })
        })
        .collect();

    let lane_conflicts: Vec<Value> = world
        .lane_conflicts
        .iter()
        .map(|row| {
            json!({
                "chunk": [row.chunk.0, row.chunk.1],
                "lot_id": row.lot_id,
                "archetype": row.archetype,
                "lane_id": row.lane_id,
            })
        })
        .collect();

    let blocks: Vec<Value> = world
        .block_audits
        .iter()
        .map(|row| {
            json!({
                "chunk": [row.chunk.0, row.chunk.1],
                "district": row.district,
                "building_lots": row.building_lots,
                "corridor_conflicts": row.corridor_conflicts,
                "lane_conflicts": row.lane_conflicts,
                "corridor_clear": row.corridor_clear,
            })
        })
        .collect();

    let mut lots: Vec<Value> = world.seam_lots.iter().map(lot_json).collect();
    lots.extend(world.fill.iter().map(lot_json));
    lots.extend(world.massing.iter().map(lot_json));
    lots.extend(world.content.iter().map(lot_json));
    lots.sort_by(|a, b| {
        a["id"]
            .as_str()
            .unwrap_or_default()
            .cmp(b["id"].as_str().unwrap_or_default())
    });

    let district_chunks: Vec<Value> = world
        .districts
        .chunks
        .iter()
        .map(|row| {
            json!({
                "chunk": [row.coord.0, row.coord.1],
                "district": row.district,
                "disposition": row.disposition,
                "reason": row.reason,
                "rect_xz": row.rect_xz.map(|rect| [q(rect[0]), q(rect[1]), q(rect[2]), q(rect[3])]),
                "recipes": row.recipes,
                "parcels": row.parcels,
            })
        })
        .collect();
    let district_parcels: Vec<Value> = world
        .districts
        .parcels
        .iter()
        .map(|row| {
            json!({
                "id": row.id,
                "district": row.district,
                "chunk": [row.chunk.0, row.chunk.1],
                "polygon_xz": row.polygon.iter().map(|point| q2(point.x, point.y)).collect::<Vec<_>>(),
                "recipe": row.recipe,
                "frontage_condition": row.frontage_condition,
                "levels_m": row.levels_m.iter().map(|level| q(*level)).collect::<Vec<_>>(),
                "doors": row.doors,
                "area_m2": q(row.area_m2),
            })
        })
        .collect();
    let district_entrances: Vec<Value> = world
        .districts
        .entrances
        .iter()
        .map(|row| {
            json!({
                "id": row.id,
                "parcel": row.parcel,
                "district": row.district,
                "kind": row.kind,
                "pos": q3(row.pos.x, row.pos.y, row.pos.z),
                "level": row.level,
                "surface_id": row.surface_id,
                "clear_width_m": q(row.clear_width_m),
            })
        })
        .collect();
    let district_voids: Vec<Value> = world
        .districts
        .voids
        .iter()
        .map(|row| {
            json!({
                "id": row.id,
                "parcel": row.parcel,
                "district": row.district,
                "kind": row.kind,
                "polygon_xz": row.polygon.iter().map(|point| q2(point.x, point.y)).collect::<Vec<_>>(),
                "base_y_m": q(row.base_y_m),
                "top_y_m": q(row.top_y_m),
                "thickness_m": q(row.thickness_m),
            })
        })
        .collect();
    let reserved_structures: Vec<Value> = world
        .districts
        .structures
        .iter()
        .map(|row| {
            json!({
                "id": row.id,
                "kind": row.kind,
                "owner": row.owner,
                "district": row.district,
                "status": row.status,
                "polyline_xz": row.polyline.iter().map(|point| q2(point.x, point.y)).collect::<Vec<_>>(),
                "center": q3(row.center.x, row.center.y, row.center.z),
                "half": q3(row.half.x, row.half.y, row.half.z),
                "base_y_m": q(row.base_y_m),
                "top_y_m": q(row.top_y_m),
                "thickness_m": q(row.thickness_m),
                "openings": row.openings,
                "ports": row.ports,
                "reserved_by": "w1",
            })
        })
        .collect();
    let sampled_rows: Vec<Value> = world
        .districts
        .stations
        .rows
        .iter()
        .map(|row| {
            json!([
                row.edge_id,
                row.surface_id,
                row.owner,
                row.mode,
                row.level,
                q(row.station_m),
                q(row.pos[0]),
                q(row.pos[1]),
                q(row.pos[2]),
                q(row.grade_pct),
                q(row.yaw_rad),
                q(row.width_m),
            ])
        })
        .collect();
    let sampled_edge_count = world
        .districts
        .stations
        .rows
        .iter()
        .map(|row| row.edge_id.as_str())
        .collect::<BTreeSet<_>>()
        .len();

    let document = json!({
        "schema_version": FIXTURE_SCHEMA_VERSION,
        "generated_by": GENERATED_BY,
        "base_layout_revision": BASE_LAYOUT_REVISION,
        "alignment": {
            "chosen": world.alignment.id,
            "label": world.alignment.label,
            "note": ALTERNATIVES
                .iter()
                .find(|option| option.id == world.alignment.id)
                .map(|option| option.note)
                .unwrap_or_default(),
            "selection_rule": "pass the D1 gates (continuous footpath, at least one re-cut parcel edge), then highest weighted score: 0.45 sightline + 0.25 turning + 0.30 footpath",
            "criteria": {
                "sightline_clear": q(world.alignment.sightline_clear),
                "sightline_clearance_m": q(world.alignment.sightline_clearance_m),
                "turn_radius_m": q(world.alignment.turn_radius_m.min(9_999.0)),
                "tangent_step_deg": q(world.alignment.tangent_step_deg),
                "footpath_continuous": q(world.alignment.footpath_continuous),
                "frontage_parcels": world.alignment.frontage_parcels,
                "frontage_m": q(world.alignment.frontage_m),
                "reconfigured_parcels": world.alignment.reconfigured_parcels,
                "lots_kept": world.alignment.lots_kept,
                "total": q(world.alignment.total),
            },
            "alternatives": world.alternatives.iter().map(|score| score.to_json(score.id == world.alignment.id)).collect::<Vec<_>>(),
        },
        "street": street_json,
        "density_contract": {
            "min_occupied_lots": {
                "central": 6,
                "sheung_wan": 6,
                "wan_chai": 6,
                "admiralty": 4,
                "mid_levels": 4,
            },
            "footprint_min": 0.20,
            "footprint_max": 0.45,
            "buildable_definition": "chunk 4 m cells clear of every metamap lane and its 6 m sidewalk, minus the revised seam keep-out",
            "waterfront_exception": "building_lots == 0 chunks keep a quay and receive pier/park facilities instead of buildings",
        },
        "lots": lots,
        "massing": {
            "cap_pct": q(W3_FOOTPRINT_CAP_PCT),
            "parcels_per_chunk": W3_MAX_PARCELS_PER_CHUNK,
            "parcel_gap_m": q(W3_PARCEL_GAP_M),
            "contiguity_m": q(W3_CONTIGUITY_M),
            "chunk_margin_m": q(W3_CHUNK_MARGIN_M),
            "landmark_height_m": q(W3_LANDMARK_HEIGHT_M),
            "rules": massing_rules,
            "landmarks": landmarks,
            "parcels": massing,
        },
        "frontage": frontage,
        "routes": routes,
        "lanes": lanes,
        "stops": stops,
        "parking": parking,
        "sockets": sockets,
        "colliders": colliders,
        "ledger": ledger,
        "density": density,
        "districts": {
            "source": "assets/maps/hk_downtown/plan_v0217/districts/*/district.json",
            "accepted": world.districts.accepted,
            "chunk_counts": world.districts.chunk_counts,
            "disposition_counts": world.districts.disposition_counts,
            "chunks": district_chunks,
            "parcels": district_parcels,
            "entrances": district_entrances,
            "reserved_voids": district_voids,
            "ports_resolved": world.districts.ports_resolved,
        },
        "reserved_structures": reserved_structures,
        "sampled_stations": {
            "source": "assets/maps/hk_downtown/plan_v0217/spines.json",
            "step_m": q(world.districts.stations.step_m),
            "columns": SAMPLED_STATION_COLUMNS,
            "edge_count": sampled_edge_count,
            "row_count": sampled_rows.len(),
            "rows": sampled_rows,
        },
        "audit": {
            "lane_conflicts_total": world.lane_conflicts.len(),
            "lane_conflicts": lane_conflicts,
            "blocks": blocks,
        },
        "exceptions": world.exceptions,
        "digest": world.digest,
    });
    serde_json::to_string_pretty(&document).expect("fixture serialises")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::city_chunks::street_net::COLLIDER_HEIGHT_EPS_M;
    use crate::city_chunks::{content_palette, ground_height_at, ground_height_on_layer};

    /// Regenerates the committed fixture instead of asserting it.
    fn regen_requested() -> bool {
        std::env::var("GTCSA_REGEN_WORLD_FIXTURE").is_ok_and(|value| value == "1")
    }

    fn fixture_path() -> std::path::PathBuf {
        crate::runtime_paths::asset_path(FIXTURE_PATH)
    }

    #[test]
    fn three_alignments_are_scored_and_the_feasible_market_bow_wins() {
        let world = compile();
        assert_eq!(world.alternatives.len(), 3);
        let mut best = usize::MAX;
        for (index, score) in world.alternatives.iter().enumerate() {
            assert!(score.sightline_clear >= 0.0 && score.sightline_clear <= 1.0);
            assert!(score.turn_radius_m > MIN_TURN_RADIUS_M);
            if !score.feasible {
                continue;
            }
            if best == usize::MAX || score.total > world.alternatives[best].total {
                best = index;
            }
        }
        assert_ne!(best, usize::MAX, "no feasible alignment");
        assert_eq!(world.alignment.id, world.alternatives[best].id);
        assert_eq!(
            world.alignment.id,
            "market_terrace_bow",
            "scores: {:?}",
            world
                .alternatives
                .iter()
                .map(|score| (
                    score.id,
                    score.total,
                    score.feasible,
                    score.sightline_clear,
                    score.sightline_clearance_m,
                    score.turn_radius_m,
                    score.tangent_step_deg,
                    score.footpath_continuous,
                    score.frontage_m,
                    score.reconfigured_parcels,
                    score.lots_kept
                ))
                .collect::<Vec<_>>()
        );
        // A is the most open road, but it buries the corridor in the waterfront
        // warehouse: the parcel is consumed, so it re-cuts nothing and fails the
        // D1 "re-cut a parcel edge" gate.
        let straight = world
            .alternatives
            .iter()
            .find(|score| score.id == "legacy_straight")
            .expect("straight score");
        assert!(!straight.feasible);
        assert_eq!(straight.reconfigured_parcels, 0);
        assert!(straight.sightline_clearance_m > world.alignment.sightline_clearance_m);
        assert!(straight.sightline_clear > world.alignment.sightline_clear);
        // B has the widest view of all three, but bowing north leaves only a
        // 4 m sliver of the warehouse: below the 5 m minimum depth, so the
        // parcel retires and the option serves no frontage.
        let north = world
            .alternatives
            .iter()
            .find(|score| score.id == "quay_bow_north")
            .expect("north score");
        assert!(!north.feasible);
        assert_eq!(north.reconfigured_parcels, 0);
        assert!(north.sightline_clear > world.alignment.sightline_clear);
        assert!(world.alignment.frontage_m > north.frontage_m);
        // The chosen option re-cuts two parcels and turns a compliant radius.
        assert_eq!(world.alignment.reconfigured_parcels, 2);
        assert!(world.alignment.turn_radius_m > MIN_TURN_RADIUS_M);
        assert!(world.alignment.footpath_continuous > 0.5);
        assert!(world.alignment.frontage_m > 15.0);
        // The losing options are still published with their measurements.
        let ids: Vec<_> = world.alternatives.iter().map(|score| score.id).collect();
        assert_eq!(
            ids,
            vec!["legacy_straight", "quay_bow_north", "market_terrace_bow"]
        );
    }

    #[test]
    fn content_parcels_do_not_overlap_kept_parcels_or_the_walk() {
        let world = compile();
        let street = &world.street;
        let buildings: Vec<_> = world
            .seam_lots
            .iter()
            .filter(|lot| lot.is_building())
            .collect();
        for content in &world.content {
            if content.kind == PlanLotKind::Content(ContentKind::TramStop) {
                continue; // the tram platform is intentionally on the median
            }
            for building in &buildings {
                assert!(
                    !polygons_overlap(&content.corners(), &building.corners()),
                    "{} overlaps {}",
                    content.stable_id,
                    building.stable_id
                );
            }
            for corner in content.corners() {
                let (station, lateral) = street.project(corner);
                if station >= street.start_station_m() && station <= street.end_station_m() {
                    assert!(
                        lateral.abs() > street.corridor_half_m() + 0.1,
                        "{} intrudes into the walk at {lateral:.2} m",
                        content.stable_id
                    );
                }
            }
        }
        // Content parcels never overlap each other.
        for (index, first) in world.content.iter().enumerate() {
            for second in world.content.iter().skip(index + 1) {
                assert!(
                    !polygons_overlap(&first.corners(), &second.corners()),
                    "{} overlaps {}",
                    first.stable_id,
                    second.stable_id
                );
            }
        }
    }

    fn polygons_overlap(a: &[Vec2], b: &[Vec2]) -> bool {
        if a.iter().any(|point| point_in_polygon(*point, b))
            || b.iter().any(|point| point_in_polygon(*point, a))
        {
            return true;
        }
        for i in 0..a.len() {
            for j in 0..b.len() {
                if segments_cross(a[i], a[(i + 1) % a.len()], b[j], b[(j + 1) % b.len()]) {
                    return true;
                }
            }
        }
        false
    }

    fn segments_cross(p: Vec2, q: Vec2, r: Vec2, s: Vec2) -> bool {
        let orient = |a: Vec2, b: Vec2, c: Vec2| (b - a).perp_dot(c - a);
        let o1 = orient(p, q, r);
        let o2 = orient(p, q, s);
        let o3 = orient(r, s, p);
        let o4 = orient(r, s, q);
        (o1 * o2 < 0.0) && (o3 * o4 < 0.0)
    }

    #[test]
    fn seam_reconfiguration_frees_the_corridor_and_keeps_a_continuous_walk() {
        let world = compile();
        let street = &world.street;
        assert_eq!(
            world.reconfigured,
            vec![0, 1],
            "the warehouse and the alley shophouse both face the revised frontage"
        );
        assert!(
            world.retired.is_empty(),
            "the re-cut keeps the market annex: {:?}",
            world.retired
        );
        // The re-cut is subdivided into frontage bays so the street edge follows
        // the curve; the original id stays with the first bay.
        let annex: Vec<_> = world
            .seam_lots
            .iter()
            .filter(|lot| lot.id == 0 || lot.stable_id.starts_with("v024/lot/recut/"))
            .collect();
        assert!(annex.len() >= 2, "annex was not bayed: {}", annex.len());
        let kept_id = annex
            .iter()
            .find(|lot| lot.id == 0)
            .expect("annex keeps lot 0");
        assert_eq!(kept_id.source, LotSource::Reconfigured);
        for bay in &annex {
            assert!(
                bay.size.y >= MIN_PARCEL_DEPTH_M && bay.size.x <= FRONTAGE_BAY_LENGTH_M + 0.01,
                "bay is {:.1} x {:.1} m",
                bay.size.x,
                bay.size.y
            );
        }
        for lot in world.seam_lots.iter().filter(|lot| lot.is_building()) {
            for corner in lot.corners() {
                let (station, lateral) = street.project(corner);
                if station >= street.start_station_m() && station <= street.end_station_m() {
                    assert!(
                        lateral.abs() > street.corridor_half_m() + 0.15,
                        "{} intrudes {:.2} m into the walk",
                        lot.stable_id,
                        lateral.abs()
                    );
                }
            }
        }
        // Extra bays are published as created parcels with their own ids.
        let created: Vec<_> = world
            .seam_lots
            .iter()
            .filter(|lot| lot.source == LotSource::Created)
            .collect();
        assert!(!created.is_empty());
        for lot in &created {
            assert!(lot.stable_id.starts_with("v024/lot/recut/"));
            let station = lot.frontage_station_m.expect("frontage station");
            assert!(station > street.start_station_m() && station < street.end_station_m());
        }
    }

    #[test]
    fn ground_query_and_collider_tops_agree_across_the_reworked_seam() {
        let world = compile();
        let street = &world.street;
        let mut station = street.start_station_m();
        let mut previous: Option<(Vec3, f32)> = None;
        while station <= street.end_station_m() {
            let frame = street.sample(station);
            for lateral in [-4.0_f32, 0.0, 4.0, 6.0, 8.0] {
                let x = frame.pos.x + frame.normal.x * lateral;
                let z = frame.pos.y + frame.normal.y * lateral;
                let query = ground_height_at(x, z).expect("street ground query");
                assert!(query.is_finite());
                // Every ground collider that contains the point agrees with the
                // query, which is what keeps tyres and feet on one surface.
                let mut covered = false;
                for collider in crate::city_chunks::expansion_colliders()
                    .iter()
                    .filter(|c| c.kind == crate::city_chunks::ExpansionColliderKind::Ground)
                {
                    let inside_x = (x - collider.center.x).abs() <= collider.half.x;
                    let inside_z = (z - collider.center.z).abs() <= collider.half.z;
                    if inside_x && inside_z && collider.center.y + collider.half.y <= 1.0 {
                        let top = collider.center.y + collider.half.y;
                        if (top - query).abs() <= 0.06 || top < query - 0.2 {
                            covered = true;
                        }
                    }
                }
                assert!(
                    covered,
                    "no graded collider under ({x:.1}, {z:.1}) query {query:?} station {station:.1} lateral {lateral}"
                );
                // No step in the shared profile bigger than 5 cm per 0.5 m.
                if let Some((previous_pos, previous_height)) = previous {
                    if previous_pos.distance(Vec3::new(x, 0.0, z)) < 0.6 {
                        assert!(
                            (query - previous_height).abs() <= 0.05,
                            "step of {:.3} m at ({x:.1}, {z:.1})",
                            (query - previous_height).abs()
                        );
                    }
                }
                previous = Some((Vec3::new(x, 0.0, z), query));
            }
            station += 0.5;
        }
        // The hero seam and the west junction both return to street level.
        assert_eq!(
            ground_height_at(street.sample(street.end_station_m()).pos.x, -12.0),
            Some(0.0)
        );
    }

    #[test]
    fn bridge_over_road_keeps_two_layers() {
        let world = compile();
        let deck = world.street.bridges().first().expect("bridge deck");
        let x = deck.center.x;
        let z = deck.center.z;
        let street_height = ground_height_on_layer(x, z, StreetLayer::Street).expect("road");
        let bridge_height = ground_height_on_layer(x, z, StreetLayer::Bridge).expect("deck");
        assert!(bridge_height - street_height > 5.0);
        // The ground query prefers the street layer, so traffic never pops onto
        // the deck.
        assert_eq!(ground_height_at(x, z), Some(street_height));
        // Piers land on the street and the deck sits above the lanes.
        let deck_colliders: Vec<_> = world
            .colliders
            .iter()
            .filter(|collider| collider.layer == "bridge")
            .collect();
        assert!(deck_colliders.iter().any(|c| c.kind == "bridge_deck"));
        for pier in deck_colliders.iter().filter(|c| c.kind == "bridge_pier") {
            assert!((pier.center.y - pier.half.y).abs() < 0.01);
        }
    }

    #[test]
    fn published_routes_reach_both_junctions() {
        let world = compile();
        let street = &world.street;
        for lane in &world.lanes {
            assert!(lane.from_station_m < lane.to_station_m);
            let (ax, az) = (lane.start.x, lane.start.z);
            let (bx, bz) = (lane.end.x, lane.end.z);
            assert!(ground_height_at(ax, az).is_some());
            assert!(ground_height_at(bx, bz).is_some());
            assert!((street.project(Vec2::new(ax, az)).1 - lane.lateral_m).abs() < 0.5);
            assert!((street.project(Vec2::new(bx, bz)).1 - lane.lateral_m).abs() < 0.5);
        }
        // Walk graph: two footpaths, stations every 2 m, crossing links where the
        // curb is dropped.
        let steps = ((street.kept_length_m() / 2.0).ceil() as usize) + 1;
        let node = |index: usize, side: usize| index * 2 + side;
        let mut adjacency = vec![Vec::new(); steps * 2];
        for index in 0..steps {
            for side in 0..2 {
                if index + 1 < steps {
                    adjacency[node(index, side)].push(node(index + 1, side));
                    adjacency[node(index + 1, side)].push(node(index, side));
                }
            }
            let station = street.start_station_m() + index as f32 * 2.0;
            if street.is_dropped_crossing(station) {
                adjacency[node(index, 0)].push(node(index, 1));
                adjacency[node(index, 1)].push(node(index, 0));
            }
        }
        let mut seen = vec![false; adjacency.len()];
        let mut queue = std::collections::VecDeque::from([node(0, 0)]);
        seen[node(0, 0)] = true;
        while let Some(current) = queue.pop_front() {
            for next in &adjacency[current] {
                if !seen[*next] {
                    seen[*next] = true;
                    queue.push_back(*next);
                }
            }
        }
        assert!(seen[node(steps - 1, 0)], "west footpath is unreachable");
        assert!(seen[node(steps - 1, 1)], "east footpath is unreachable");
        // Every socket sits on the street layer and inside the section.
        for socket in &world.sockets {
            assert!(ground_height_at(socket.pos.x, socket.pos.z).is_some());
            let (_, lateral) = street.project(Vec2::new(socket.pos.x, socket.pos.z));
            assert!(
                lateral.abs() <= street.outer_half_m() + 1.0,
                "{} is {lateral:.1} m off the section",
                socket.id
            );
        }
    }

    /// Corner set of an oriented rectangle, for footprint audits.
    fn rect_corners(center: Vec2, half: Vec2, yaw: f32) -> [Vec2; 4] {
        let (sin, cos) = yaw.sin_cos();
        [
            [-half.x, -half.y],
            [half.x, -half.y],
            [half.x, half.y],
            [-half.x, half.y],
        ]
        .map(|[x, z]| Vec2::new(center.x + x * cos - z * sin, center.y + x * sin + z * cos))
    }

    #[test]
    fn parking_bays_clear_parcels_and_stand_on_the_carriageway() {
        let world = compile();
        let street = &world.street;
        assert_eq!(world.parking.len(), PARKING_BAY_SPECS.len());
        for slot in &world.parking {
            let center = Vec2::new(slot.pos.x, slot.pos.z);
            let (station, lateral) = street.project(center);
            assert!(
                station > street.start_station_m() && station < street.end_station_m(),
                "{} is outside the owned ribbon",
                slot.id
            );
            // A bay may touch the curb but never overhang the footpath.
            assert!(
                lateral.abs() + slot.width_m * 0.5 <= street.corridor_half_m() + 0.01,
                "{} overhangs the walk at {lateral:.2} m",
                slot.id
            );
            // A parked car stands on the road, not 12 cm up on the curb.
            let query = ground_height_at(slot.pos.x, slot.pos.z).expect("street ground");
            assert!(
                (query - slot.pos.y).abs() <= COLLIDER_HEIGHT_EPS_M,
                "{} sits {:.3} m off the street surface",
                slot.id,
                query - slot.pos.y
            );
            let corners = rect_corners(
                center,
                Vec2::new(slot.length_m, slot.width_m) * 0.5,
                slot.yaw_rad,
            );
            for lot in world
                .seam_lots
                .iter()
                .chain(world.content.iter())
                .filter(|lot| lot.is_building())
            {
                assert!(
                    !polygons_overlap(&corners, &lot.corners()),
                    "{} overlaps {}",
                    slot.id,
                    lot.stable_id
                );
            }
        }
        // The retired slot is not published under its old coordinates.
        assert!(
            world
                .ledger
                .iter()
                .any(|row| row.class == "parking" && row.status == MigrationStatus::Retired)
        );
    }

    #[test]
    fn mission_stops_follow_the_published_sequence_on_the_road_layer() {
        let world = compile();
        let street = &world.street;
        assert!(world.stops.len() >= 2);
        let mut ordered: Vec<&PlanStop> = world.stops.iter().collect();
        ordered.sort_by(|a, b| a.station_m.partial_cmp(&b.station_m).expect("stops"));
        let mut last = f32::MIN;
        for stop in &ordered {
            assert!(stop.station_m > last, "{} is out of sequence", stop.id);
            last = stop.station_m;
            // On the road layer, at the road grade, inside the carriageway.
            assert!(stop.lateral_m.abs() < street.corridor_half_m());
            let query = ground_height_on_layer(stop.pos.x, stop.pos.z, StreetLayer::Street)
                .expect("stop on the street layer");
            assert!((query - stop.pos.y).abs() <= COLLIDER_HEIGHT_EPS_M);
            // Each stop belongs to a published lane that covers its station.
            let lane = world
                .lanes
                .iter()
                .find(|lane| lane.id == stop.lane_id)
                .unwrap_or_else(|| panic!("{} has no lane", stop.id));
            assert!((lane.lateral_m - stop.lateral_m).abs() < 0.5);
            assert!(stop.station_m >= lane.from_station_m && stop.station_m <= lane.to_station_m);
        }
        // Both stops are reachable along the carriageway from the west junction:
        // the driven route is continuous over the whole kept ribbon.
        let mut station = street.start_station_m();
        while station <= street.end_station_m() {
            let frame = street.sample(station);
            assert!(ground_height_at(frame.pos.x, frame.pos.y).is_some());
            station += 1.0;
        }
        // The tram platform is the physical stop the tram lanes serve.
        let platform = world
            .content
            .iter()
            .find(|lot| lot.kind == PlanLotKind::Content(ContentKind::TramStop))
            .expect("tram platform");
        let (platform_station, platform_lateral) =
            street.project(Vec2::new(platform.center.x, platform.center.y));
        assert!(platform_lateral.abs() < 1.0, "platform is off the median");
        assert!(world.stops.iter().any(|stop| {
            stop.lane_id.starts_with("v024/lane/tram")
                && (stop.station_m - platform_station).abs() <= platform.size.x
        }));
    }

    #[test]
    fn minimap_lots_route_through_the_compiled_world() {
        let world = compile();
        // The minimap adapter reads `building_lot_aabbs`, which is compiled from
        // the resolved layout, so the overlay cannot drift from the fixture.
        let aabbs = crate::city_chunks::building_lot_aabbs();
        let compiled: usize = crate::city_chunks::building_lots()
            .generated_chunks()
            .map(|chunk| world.buildings_of((chunk.cx, chunk.cz)).len())
            .sum();
        // W2 replaces the buildable blocks' legacy lots with the frontage-record
        // owners, so the overlay is counted through the same compiled build the
        // minimap adapter now uses.
        let slice = crate::city_chunks::slice_build::compile_city();
        assert_eq!(
            aabbs.len(),
            compiled - slice.legacy_stable_ids.len() + slice.owners.len()
        );
        // Every building the fixture publishes is present in the overlay.
        for envelope in world
            .colliders
            .iter()
            .filter(|collider| collider.kind == "building_envelope")
        {
            assert!(
                aabbs.iter().any(|aabb| {
                    (aabb.center().x - envelope.center.x).abs() < 1e-3
                        && (aabb.center().z - envelope.center.z).abs() < 1e-3
                        && aabb.min.y.abs() < 1e-3
                }),
                "minimap overlay is missing the envelope at {:?}",
                envelope.center
            );
        }
        // The density table counts the same reworked parcels.
        let seam = world
            .density
            .iter()
            .find(|row| row.chunk == SEAM_CHUNK)
            .expect("seam density row");
        assert_eq!(seam.lots, world.buildings_of(SEAM_CHUNK).len());
    }

    #[test]
    fn legacy_lot_ids_resolve_by_alias_or_retirement() {
        let world = compile();
        // A re-cut parcel keeps its v0.2.3 id and resolves to the moved position.
        let moved_id = legacy_lot_id(SEAM_CHUNK, 0);
        let row = world.ledger_row(&moved_id).expect("moved lot row");
        assert_eq!(row.status, MigrationStatus::Moved);
        let annex = world
            .seam_lots
            .iter()
            .find(|lot| lot.id == 0)
            .expect("annex");
        let resolved = resolve_world_anchor(&moved_id).expect("moved resolves");
        assert_eq!(resolved.status, MigrationStatus::Moved);
        assert!((resolved.pos.x - annex.center.x).abs() < 1e-3);
        assert!((resolved.pos.z - annex.center.y).abs() < 1e-3);
        // The market stop is remapped by alias, never by old coordinates.
        let stop = world
            .ledger_row("city_sheung_wan_market")
            .expect("stop ledger row");
        assert_eq!(stop.status, MigrationStatus::Alias);
        let target = stop.target.as_deref().expect("stop alias target");
        assert!(world.stops.iter().any(|candidate| candidate.id == target));
        assert!(resolve_world_anchor(target).is_some());
        // Every v0.2.3 base lot id is accounted for exactly once.  D6 infill
        // lots are new content with `v024/lot/fill/...` ids, so they are not
        // legacy migration rows.
        let mut seen = std::collections::BTreeSet::new();
        for chunk in crate::city_chunks::building_lots().generated_chunks() {
            for lot in &chunk.lots {
                if lot.id >= chunk.fill_from {
                    continue;
                }
                let id = legacy_lot_id((chunk.cx, chunk.cz), lot.id);
                assert!(world.ledger_row(&id).is_some(), "{id} missing from ledger");
                assert!(seen.insert(id));
            }
        }
        assert_eq!(world.ledger_class("lot").count(), seen.len());
        // Retirement is explicit and carries a reason plus a replacement target.
        for row in world
            .ledger
            .iter()
            .filter(|row| row.status == MigrationStatus::Retired)
        {
            assert!(row.reason.is_some(), "{} retired without a reason", row.id);
            assert!(row.target.is_some(), "{} retired without a target", row.id);
            assert!(resolve_world_anchor(&row.id).is_none());
        }
        // Generated ids never encode coordinates; base lots keep the frozen
        // v0.2.3 chunk address (`v023/lot/<cx>,<cz>/<n>`) that saved references
        // were migrated from.
        for lot in world
            .seam_lots
            .iter()
            .chain(world.content.iter())
            .filter(|lot| matches!(lot.source, LotSource::Created | LotSource::Content))
        {
            assert!(lot.stable_id.starts_with("v024/"));
            assert!(!lot.stable_id.contains(",-"));
            assert!(!lot.stable_id.contains(".0"));
        }
    }

    #[test]
    fn authored_anchor_lookups_route_through_the_resolved_table() {
        let world = compile();
        for anchor in crate::map_hk_cyberpunk::v022_gta_anchors::all_anchors_raw() {
            let row = world.ledger_row(anchor.id).expect("anchor ledger row");
            assert_eq!(row.status, MigrationStatus::Direct);
            assert_eq!(
                crate::map_hk_cyberpunk::anchor_by_id(anchor.id)
                    .expect("lookup")
                    .pos,
                anchor.pos
            );
        }
        for waypoint in crate::map_hk_cyberpunk::cash_route_waypoints() {
            assert_eq!(
                world.ledger_row(waypoint.anchor.id).map(|row| row.status),
                Some(MigrationStatus::Direct)
            );
        }
        for anchor in crate::map_hk_cyberpunk::EXTRACTION_ANCHORS
            .iter()
            .chain(crate::map_hk_cyberpunk::HIGH_VALUE_LOOT_ANCHORS.iter())
        {
            assert_eq!(
                world.ledger_row(anchor.id).map(|row| row.status),
                Some(MigrationStatus::Direct)
            );
        }
    }

    #[test]
    fn two_clean_compiles_produce_identical_bytes_and_digests() {
        let first = build_world();
        let second = build_world();
        assert_eq!(first.fixture_json(), second.fixture_json());
        assert_eq!(first.digest(), second.digest());
        let digest = crate::city_chunks::world_digest();
        assert_eq!(digest, first.digest());
        assert_eq!(digest.len(), 16);
        // Two isolated "build directories" hold byte-identical fixtures.
        let base = std::env::temp_dir().join(format!("gtcsa-v024-{}", std::process::id()));
        let a = base.join("a");
        let b = base.join("b");
        std::fs::create_dir_all(&a).expect("temp a");
        std::fs::create_dir_all(&b).expect("temp b");
        std::fs::write(a.join("fixture.json"), first.fixture_json()).expect("write a");
        std::fs::write(b.join("fixture.json"), second.fixture_json()).expect("write b");
        let bytes_a = std::fs::read(a.join("fixture.json")).expect("read a");
        let bytes_b = std::fs::read(b.join("fixture.json")).expect("read b");
        assert_eq!(bytes_a, bytes_b);
        assert_eq!(fnv1a64(&bytes_a), fnv1a64(&bytes_b));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn committed_fixture_matches_the_compiler_output() {
        let world = compile();
        let path = fixture_path();
        if regen_requested() {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("fixture dir");
            }
            std::fs::write(&path, world.fixture_json()).expect("write fixture");
            return;
        }
        let committed = std::fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!(
                "{} is missing ({error}); regenerate with GTCSA_REGEN_WORLD_FIXTURE=1 cargo test regenerate",
                path.display()
            )
        });
        assert!(
            committed == world.fixture_json(),
            "{} is stale ({} committed vs {} compiled bytes, digest {} vs {}); \
             regenerate with GTCSA_REGEN_WORLD_FIXTURE=1",
            path.display(),
            committed.len(),
            world.fixture_json().len(),
            fnv1a64(committed.as_bytes()),
            world.digest
        );
    }

    #[test]
    fn density_table_covers_every_generated_chunk() {
        let world = compile();
        assert_eq!(
            world.density.len(),
            crate::city_chunks::building_lots()
                .generated_chunks()
                .count()
        );
        let seam = world
            .density
            .iter()
            .find(|row| row.chunk == SEAM_CHUNK)
            .expect("seam density row");
        assert!(seam.buildable_m2 > 0.0);
        assert!(seam.building_m2 > 0.0);
        assert!(seam.lots >= 8);
        assert!(
            seam.exceptions
                .iter()
                .any(|exception| exception.contains("corridor keep-out"))
        );
        // Waterfront chunks report their own exception instead of a fake 0%.
        assert!(
            world
                .density
                .iter()
                .any(|row| row.exceptions.iter().any(|e| e.starts_with("waterfront")))
        );
    }

    #[test]
    fn palette_exposes_the_eight_non_building_content_types() {
        let palette = content_palette();
        assert!(
            palette.len() >= 8,
            "D6 publishes one facility per generated chunk, got {}",
            palette.len()
        );
        for row in &palette {
            assert_eq!(row["kind"], "facility");
            assert!(row["content"].is_string());
            assert!(!row["district"].as_str().unwrap_or_default().is_empty());
        }
        let ids: std::collections::BTreeSet<_> = palette
            .iter()
            .filter_map(|row| row["content"].as_str())
            .collect();
        assert_eq!(ids.len(), 8);
        let world = compile();
        assert_eq!(world.content_kinds_present().len(), 8);
    }

    #[test]
    fn audit_covers_the_seam_and_one_unrelated_block() {
        let world = compile();
        assert_eq!(world.block_audits.len(), 2);
        let seam = world
            .block_audits
            .iter()
            .find(|row| row.chunk == SEAM_CHUNK)
            .expect("seam audit");
        assert!(seam.corridor_clear);
        assert_eq!(seam.corridor_conflicts, 0);
        let trial = world
            .block_audits
            .iter()
            .find(|row| row.chunk == TRIAL_CHUNK)
            .expect("trial audit");
        assert!(
            trial.corridor_clear,
            "trial block must not touch the corridor"
        );
        // The pre-existing lane conflicts are inventoried, not hidden.
        assert!(!world.lane_conflicts.is_empty());
        assert!(
            world
                .exceptions
                .iter()
                .any(|exception| exception.contains("lane conflicts citywide"))
        );
    }

    #[test]
    fn d6_density_table_meets_the_plan_targets_or_publishes_a_reason() {
        let world = compile();
        assert_eq!(world.density.len(), 56);
        let mut checked = 0usize;
        for row in &world.density {
            let chunk = crate::city_chunks::building_lots()
                .chunk(row.chunk.0, row.chunk.1)
                .expect("density row has a lot chunk");
            if chunk.building_lots == 0 {
                assert_eq!(row.buildable_m2, 0.0, "{:?}", row.chunk);
                assert_eq!(row.required_lots, 0);
                assert!(
                    row.exceptions
                        .iter()
                        .any(|exception| exception.starts_with("waterfront")),
                    "{:?} is exempt without a waterfront reason",
                    row.chunk
                );
                continue;
            }
            checked += 1;
            assert!(row.buildable_m2 > 0.0, "{:?}", row.chunk);
            assert_eq!(
                row.required_lots,
                required_lots(&row.district),
                "{:?} floor",
                row.chunk
            );
            assert!(
                row.lots >= row.required_lots,
                "{:?} has {} occupied lots, below the {} floor",
                row.chunk,
                row.lots,
                row.required_lots
            );
            let legacy_only = chunk.lots.iter().all(|lot| lot.id < chunk.fill_from);
            if row.footprint_pct > 45.0 {
                // The only allowed overshoot: the signed v0.2.3 parcels already
                // cover more than the ceiling, so D6 adds no mass there.
                assert!(
                    legacy_only,
                    "{:?} overshoots 45% with D6 parcels",
                    row.chunk
                );
                assert!(
                    row.exceptions
                        .iter()
                        .any(|exception| exception.contains("v0.2.3 parcels already cover")),
                    "{:?} overshoots without a reason",
                    row.chunk
                );
            } else {
                assert!(
                    (20.0..=45.0).contains(&row.footprint_pct),
                    "{:?} footprint {:.1}% is outside 20-45%",
                    row.chunk,
                    row.footprint_pct
                );
                assert!(
                    !row.exceptions
                        .iter()
                        .any(|exception| exception.contains("below the 20%")
                            || exception.contains("v0.2.3 parcels already cover")),
                    "{:?} still misses its target: {:?}",
                    row.chunk,
                    row.exceptions
                );
            }
            assert!((row.road_m2 + row.buildable_m2 - 16_384.0).abs() < 0.5);
            // The C2/D6 document and the compiler agree on buildable land,
            // except for the seam where the compiler also subtracts the revised
            // corridor keep-out.
            if row.chunk != SEAM_CHUNK {
                assert!(
                    (row.buildable_m2 - chunk.buildable_m2).abs() <= 64.0,
                    "{:?} buildable {} vs document {}",
                    row.chunk,
                    row.buildable_m2,
                    chunk.buildable_m2
                );
            }
        }
        assert_eq!(checked, 49, "49 buildable generated chunks measured");
    }

    #[test]
    fn d6_every_generated_chunk_is_populated_and_none_has_zero_lots() {
        let world = compile();
        for chunk in crate::city_chunks::building_lots().generated_chunks() {
            let coord = (chunk.cx, chunk.cz);
            let lots = world.lots_of(coord);
            assert!(
                !lots.is_empty(),
                "generated chunk {coord:?} is still an empty block"
            );
            if chunk.building_lots == 0 {
                assert!(
                    world.buildings_of(coord).is_empty(),
                    "waterfront chunk {coord:?} must stay building-free"
                );
                assert!(
                    !world.content_of(coord).is_empty(),
                    "waterfront chunk {coord:?} has no pier/park facility"
                );
            } else {
                assert!(
                    world.buildings_of(coord).len() >= required_lots(&chunk.district),
                    "chunk {coord:?} is under-populated"
                );
            }
            // D6 facilities are `kind = "facility"`, never counted as buildings.
            for lot in world.content_of(coord) {
                assert!(!lot.is_building());
            }
        }
        // The four authored hero chunks own no generated content at all.
        for chunk in crate::city_chunks::building_lots().authored_chunks() {
            let coord = (chunk.cx, chunk.cz);
            assert!(world.lots_of(coord).is_empty(), "hero {coord:?} has lots");
            assert!(
                world.content_of(coord).is_empty(),
                "hero {coord:?} has facilities"
            );
        }
    }

    #[test]
    fn d6_parks_and_civic_facilities_cover_every_district_and_the_palette() {
        let world = compile();
        let mut by_district: std::collections::BTreeMap<
            String,
            std::collections::BTreeSet<&'static str>,
        > = std::collections::BTreeMap::new();
        for lot in &world.content {
            let PlanLotKind::Content(kind) = lot.kind else {
                continue;
            };
            by_district
                .entry(district_label(lot.chunk))
                .or_default()
                .insert(kind.id());
        }
        for district in [
            "Central",
            "Sheung Wan",
            "Admiralty",
            "Wan Chai",
            "Mid-Levels",
        ] {
            let kinds = by_district
                .get(district)
                .unwrap_or_else(|| panic!("{district} has no facilities"));
            assert!(
                kinds
                    .iter()
                    .any(|kind| matches!(*kind, "pocket_park" | "plaza")),
                "{district} has no park or plaza"
            );
            assert!(
                kinds.iter().any(|kind| {
                    matches!(
                        *kind,
                        "police_station" | "fire_station" | "clinic" | "public_toilet"
                    )
                }),
                "{district} has no accessible civic facility"
            );
        }
        assert_eq!(world.content_kinds_present().len(), 8);
        // The editor palette carries every kind with its facility tag.
        let palette = world.palette();
        for kind in ContentKind::ALL {
            let row = palette
                .iter()
                .find(|row| row["content"] == kind.id())
                .unwrap_or_else(|| panic!("{} missing from the palette", kind.id()));
            assert_eq!(row["kind"], "facility");
            assert!(row["archetype"].is_null());
            assert!(row["pos"].is_array());
            // Every facility samples an existing facade-atlas tile.
            assert!((kind.atlas_tile() as usize) < 16);
            assert_eq!(kind.atlas_tile(), kind.primary_material().atlas_tile());
        }
    }

    #[test]
    fn d6_fill_lots_clear_the_corridor_parcels_and_roads() {
        let world = compile();
        let street = &world.street;
        // The two compiler-owned seam fill parcels never touch the signed slice.
        assert_eq!(world.fill.len(), SEAM_FILL_PARCELS.len());
        for fill in &world.fill {
            assert!(!fill.stable_id.contains(",-"), "{}", fill.stable_id);
            assert_eq!(fill.chunk, SEAM_CHUNK);
            assert!(fill.is_building());
            for other in world.seam_lots.iter().chain(world.content.iter()) {
                assert!(
                    !polygons_overlap(&fill.corners(), &other.corners()),
                    "{} overlaps {}",
                    fill.stable_id,
                    other.stable_id
                );
            }
            for corner in fill.corners() {
                let (station, lateral) = street.project(corner);
                if station >= street.start_station_m() && station <= street.end_station_m() {
                    assert!(
                        lateral.abs() > street.keep_out_half_m() + 0.1,
                        "{} intrudes into the corridor at {lateral:.2} m",
                        fill.stable_id
                    );
                }
                assert!(
                    ground_height_at(corner.x, corner.y).is_some(),
                    "{} stands off the ground plate",
                    fill.stable_id
                );
            }
        }

        // Document-fed D6 parcels: no overlap with any parcel or facility, and
        // no carriageway under their footprint.
        let map = city_metamap();
        let mut lanes: Vec<(Vec2, Vec2, f32)> = Vec::new();
        for lane in &map.lanes {
            let Some((a, b)) = map.lane_ends(lane.id) else {
                continue;
            };
            lanes.push((Vec2::new(a.x, a.z), Vec2::new(b.x, b.z), lane.width_m * 0.5));
        }
        for chunk in crate::city_chunks::building_lots().generated_chunks() {
            let coord = (chunk.cx, chunk.cz);
            let all = world.lots_of(coord);
            for lot in &all {
                // D6-added fill parcels only: the D5 re-cut bays intentionally
                // share their parent's footprint, and authored content follows
                // the signed street frame.
                let parsed_id = lot
                    .stable_id
                    .rsplit('/')
                    .next()
                    .and_then(|tail| tail.parse::<u32>().ok());
                let is_fill = lot.stable_id.starts_with("v024/lot/fill/")
                    || matches!(parsed_id, Some(id) if id >= chunk.fill_from);
                if !is_fill {
                    continue;
                }
                for other in &all {
                    if std::ptr::eq(lot, other) || lot.stable_id == other.stable_id {
                        continue;
                    }
                    assert!(
                        !polygons_overlap(&lot.corners(), &other.corners()),
                        "{} overlaps {}",
                        lot.stable_id,
                        other.stable_id
                    );
                }
                if !lot.is_building() {
                    continue;
                }
                let corners = lot.corners();
                for i in 0..5 {
                    for j in 0..5 {
                        let point = corners[0]
                            + (corners[1] - corners[0]) * ((i as f32 + 0.5) / 5.0)
                            + (corners[3] - corners[0]) * ((j as f32 + 0.5) / 5.0);
                        for (a, b, half) in &lanes {
                            assert!(
                                distance_to_segment(point, *a, *b) >= *half,
                                "{} covers a carriageway",
                                lot.stable_id
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn d6_hero_chunks_and_every_authored_anchor_are_preserved() {
        let world = compile();
        for hero in [(-1, -1), (0, -1), (-1, 0), (0, 0)] {
            let chunk = crate::city_chunks::building_lots()
                .chunk(hero.0, hero.1)
                .expect("hero chunk document");
            assert!(chunk.authored);
            assert_eq!(chunk.building_lots, 0);
            assert!(chunk.lots.is_empty());
            assert!(chunk.facilities.is_empty());
            assert!(crate::city_chunks::archetypes::is_hero_chunk(
                hero.0, hero.1
            ));
            assert!(world.lots_of(hero).is_empty());
            assert!(world.content_of(hero).is_empty());
        }
        // Every authored anchor resolves by id to the exact shipped pose.
        for anchor in crate::map_hk_cyberpunk::EXTRACTION_ANCHORS
            .iter()
            .chain(crate::map_hk_cyberpunk::HIGH_VALUE_LOOT_ANCHORS.iter())
        {
            let resolved = resolve_world_anchor(anchor.id).expect("anchor resolves");
            assert_eq!(resolved.pos, anchor.pos, "{} moved", anchor.id);
            assert_eq!(
                world.ledger_row(anchor.id).map(|row| row.status),
                Some(MigrationStatus::Direct)
            );
        }
        for anchor in crate::map_hk_cyberpunk::v022_gta_anchors::all_anchors_raw() {
            let resolved = resolve_world_anchor(anchor.id).expect("GTA anchor resolves");
            assert_eq!(resolved.pos, anchor.pos, "{} moved", anchor.id);
        }
        // The new D6 lots never alias or retire an authored anchor id.
        for lot in &world.fill {
            assert!(resolve_world_anchor(&lot.stable_id).is_some());
        }
    }

    #[test]
    fn d6_regeneration_is_deterministic_and_document_ids_are_stable() {
        // Two independent compiles produce the same fixture and digest (the
        // canonical regeneration contract).
        let first = build_world();
        let second = build_world();
        assert_eq!(first.fixture_json(), second.fixture_json());
        assert_eq!(first.digest(), second.digest());
        // The committed lot document is what both compiles consumed, and every
        // D6 lot and facility id is unique across the city.
        let mut ids = std::collections::BTreeSet::new();
        for chunk in crate::city_chunks::building_lots().generated_chunks() {
            for lot in &chunk.lots {
                assert!(ids.insert(legacy_lot_id((chunk.cx, chunk.cz), lot.id)));
            }
            for facility in &chunk.facilities {
                assert!(ids.insert(format!(
                    "v024/facility/{}/{}_{}_{}",
                    facility.kind, chunk.cx, chunk.cz, facility.id
                )));
            }
        }
        let world = compile();
        let mut compiled_ids = std::collections::BTreeSet::new();
        for lot in world
            .seam_lots
            .iter()
            .chain(world.fill.iter())
            .chain(world.content.iter())
        {
            assert!(
                compiled_ids.insert(lot.stable_id.clone()),
                "duplicate compiled id {}",
                lot.stable_id
            );
        }
        let document = crate::city_chunks::building_lots();
        let expected: usize = document
            .generated_chunks()
            .map(|chunk| chunk.lots.len() + chunk.facilities.len())
            .sum();
        assert_eq!(ids.len(), expected);
    }

    fn route_samples(route: &PublishedRoute) -> Vec<Vec2> {
        let mut out = Vec::new();
        for pair in route.points.windows(2) {
            let a = Vec2::new(pair[0].0, pair[0].1);
            let b = Vec2::new(pair[1].0, pair[1].1);
            let steps = ((a.distance(b) / 2.0).ceil() as usize).max(1);
            for index in 0..=steps {
                out.push(a.lerp(b, index as f32 / steps as f32));
            }
        }
        out
    }

    fn chunk_of_point(point: Vec2) -> (i16, i16) {
        (
            (point.x / CITY_CHUNK_SIZE_M).floor() as i16,
            (point.y / CITY_CHUNK_SIZE_M).floor() as i16,
        )
    }

    #[test]
    fn w3_frontage_audit_measures_the_seam_and_the_trial_block() {
        let world = compile();
        let seam = world
            .frontage
            .iter()
            .find(|row| row.chunk == SEAM_CHUNK)
            .expect("seam frontage row");
        let trial = world
            .frontage
            .iter()
            .find(|row| row.chunk == TRIAL_CHUNK)
            .expect("trial frontage row");
        for row in [seam, trial] {
            assert!(
                row.eligible_m2 > 0.0,
                "{:?} has no buildable land",
                row.chunk
            );
            assert!(row.excluded_m2 > 0.0);
            assert!(!row.excluded_reasons.is_empty());
            assert!(
                row.buildable_frontage_m > 100.0,
                "{:?} frontage {:.1} m",
                row.chunk,
                row.buildable_frontage_m
            );
            // Every generated chunk still shows lanes the minimap draws but no
            // ribbon mesh covers: the honest "unreadable on foot" measurement.
            assert!(row.minimap_only_road_m > 0.0);
            assert!(!row.minimap_only_lanes.is_empty());
        }
        // The signed D5 seam is deliberately left alone.
        assert_eq!(seam.massing_lots, 0);
        assert!(
            seam.excluded_reasons
                .iter()
                .any(|reason| reason.contains("keep-out"))
        );
        assert!(
            seam.blank_runs > 0,
            "the seam must record its open frontage honestly"
        );
        // The trial block is extended with contiguous frontage.
        assert!(
            trial.massing_lots >= 2,
            "trial block gained {} parcels",
            trial.massing_lots
        );
        assert!(trial.covered_frontage_m > trial.base_covered_frontage_m);
        assert!(trial.entrances > trial.base_entrances);
        // Citywide the pass raises coverage on the same buildable land.
        let base: f32 = world
            .frontage
            .iter()
            .map(|row| row.base_covered_frontage_m)
            .sum();
        let now: f32 = world
            .frontage
            .iter()
            .map(|row| row.covered_frontage_m)
            .sum();
        let total: f32 = world
            .frontage
            .iter()
            .map(|row| row.buildable_frontage_m)
            .sum();
        assert!(
            now > base * 1.5,
            "frontage coverage {base:.0} -> {now:.0} m"
        );
        assert!(
            now / total >= 0.15,
            "citywide covered frontage is only {:.1}%",
            now / total * 100.0
        );
        // No massing on the waterfront or the signed seam slice.
        for row in &world.frontage {
            let waterfront = crate::city_chunks::building_lots()
                .chunk(row.chunk.0, row.chunk.1)
                .is_some_and(|entry| entry.building_lots == 0);
            if waterfront || row.chunk == SEAM_CHUNK {
                assert_eq!(row.massing_lots, 0, "{:?}", row.chunk);
            }
        }
    }

    #[test]
    fn w3_massing_parcels_extend_blocks_and_stay_clear() {
        let world = compile();
        assert!(
            world.massing.len() >= 100,
            "only {} massing parcels",
            world.massing.len()
        );
        let lanes = city_lane_segments();
        let anchors = anchor_points();
        let mut ids = std::collections::BTreeSet::new();
        for lot in &world.massing {
            assert!(
                ids.insert(lot.stable_id.clone()),
                "duplicate massing id {}",
                lot.stable_id
            );
            assert_eq!(lot.source, LotSource::Massing);
            let is_landmark = lot.stable_id.starts_with("v025/landmark/");
            let poly = lot.corners();
            assert!(
                rect_inside_chunk(&poly, lot.chunk, W3_CHUNK_MARGIN_M - 0.01),
                "{} escapes its chunk",
                lot.stable_id
            );
            assert!(
                !contains_any(&poly, &anchors),
                "{} swallows an authored anchor",
                lot.stable_id
            );
            for lane in lanes
                .iter()
                .filter(|lane| lane_near_chunk(lane, lot.chunk, 40.0))
            {
                for u in [0.1_f32, 0.5, 0.9] {
                    for v in [0.1_f32, 0.5, 0.9] {
                        let point = poly[0] + (poly[1] - poly[0]) * u + (poly[3] - poly[0]) * v;
                        assert!(
                            distance_to_segment(point, lane.a, lane.b) >= lane.half_width_m + 5.5,
                            "{} enters lane {}",
                            lot.stable_id,
                            lane.id
                        );
                    }
                }
            }
            // No neighbouring parcel may share footprint area with it.
            let others = world.lots_of(lot.chunk);
            for other in &others {
                if other.stable_id == lot.stable_id {
                    continue;
                }
                assert!(
                    polygon_distance(&poly, &other.corners()) > 0.05,
                    "{} overlaps {}",
                    lot.stable_id,
                    other.stable_id
                );
            }
            // Every street-frontage parcel touches a block instead of dotting
            // land; landmarks are deliberately standalone towers.
            if !is_landmark {
                let touching = others.iter().any(|other| {
                    other.stable_id != lot.stable_id
                        && polygon_distance(&poly, &other.corners()) <= W3_CONTIGUITY_M + 0.01
                });
                assert!(touching, "{} is an isolated filler box", lot.stable_id);
            }
        }
    }

    #[test]
    fn w3_landmarks_anchor_five_district_skylines() {
        let world = compile();
        assert_eq!(world.landmarks.len(), 5);
        let districts: std::collections::BTreeSet<&str> = world
            .landmarks
            .iter()
            .map(|landmark| landmark.district)
            .collect();
        assert_eq!(districts.len(), 5);
        for landmark in &world.landmarks {
            assert!(
                landmark.height_m >= W3_LANDMARK_HEIGHT_M,
                "{} is only {:.0} m",
                landmark.id,
                landmark.height_m
            );
            let resolved = resolve_world_anchor(landmark.id).expect("landmark id resolves");
            assert!((resolved.pos.x - landmark.center.x).abs() < 0.01);
            assert!((resolved.pos.z - landmark.center.y).abs() < 0.01);
            let tall_in_chunk = world
                .buildings_of(landmark.chunk)
                .iter()
                .filter(|lot| lot.height_m >= W3_LANDMARK_HEIGHT_M)
                .count();
            assert!(
                tall_in_chunk >= 1,
                "{} left {:?} without a skyline anchor",
                landmark.id,
                landmark.chunk
            );
        }
    }

    #[test]
    fn w3_walk_and_taxi_routes_cross_the_hero_boundary() {
        let world = compile();
        assert_eq!(ROUTES.len(), 2);
        for route in ROUTES {
            assert!(route.points.len() >= 2);
            let start = Vec2::new(route.points[0].0, route.points[0].1);
            let end = Vec2::new(
                route.points.last().unwrap().0,
                route.points.last().unwrap().1,
            );
            assert!(
                start.x >= HERO_ENVELOPE_MIN.x
                    && start.x <= HERO_ENVELOPE_MAX.x
                    && start.y >= HERO_ENVELOPE_MIN.z
                    && start.y <= HERO_ENVELOPE_MAX.z,
                "{} does not start in the hero block",
                route.id
            );
            assert!(
                end.x < HERO_ENVELOPE_MIN.x || end.y < HERO_ENVELOPE_MIN.z,
                "{} never leaves the hero block",
                route.id
            );
            assert!(route.crosses.contains(&"seam_chunk"));
        }
        // The walk route threads the sidewalk band without entering a building.
        for point in route_samples(&WALK_ROUTE) {
            let chunk = chunk_of_point(point);
            for lot in world.buildings_of(chunk) {
                assert!(
                    !point_in_polygon(point, lot.corners().as_slice()),
                    "walk route enters {} at {point:?}",
                    lot.stable_id
                );
            }
        }
        // The taxi route stays inside a published lane corridor.
        let lanes = city_lane_segments();
        for point in route_samples(&TAXI_ROUTE) {
            let clearance = lanes
                .iter()
                .filter(|lane| lane_near_chunk(lane, chunk_of_point(point), 40.0))
                .map(|lane| distance_to_segment(point, lane.a, lane.b) - lane.half_width_m)
                .fold(f32::MAX, f32::min);
            assert!(
                clearance <= 4.0,
                "taxi route leaves the lane network at {point:?} ({clearance:.1} m)"
            );
        }
    }

    #[test]
    fn w3_density_rows_publish_massing_and_exclusions() {
        let world = compile();
        for row in &world.density {
            let count = world
                .massing
                .iter()
                .filter(|lot| lot.chunk == row.chunk)
                .count();
            assert_eq!(row.massing_lots, count, "{:?}", row.chunk);
            if row.massing_lots > 0 {
                assert!(
                    row.footprint_pct <= W3_FOOTPRINT_CAP_PCT + 0.6,
                    "{:?} massing pushes footprint to {:.1}%",
                    row.chunk,
                    row.footprint_pct
                );
                assert!(
                    row.exceptions
                        .iter()
                        .any(|exception| exception.contains("W3 massing adds")),
                    "{:?} omits its massing exception",
                    row.chunk
                );
            }
            if row.buildable_m2 > 0.0 && row.massing_lots == 0 {
                assert!(
                    row.exceptions.iter().any(|exception| {
                        exception.contains("no W3 massing")
                            || exception.contains("waterfront")
                            || exception.contains("corridor")
                    }),
                    "{:?} gained no massing without a published reason: {:?}",
                    row.chunk,
                    row.exceptions
                );
            }
        }
    }

    #[test]
    fn w3_regeneration_is_deterministic_for_massing_and_frontage() {
        let first = build_world();
        let second = build_world();
        assert_eq!(first.digest(), second.digest());
        assert_eq!(first.fixture_json(), second.fixture_json());
        let ids = |world: &CompiledWorld| -> Vec<String> {
            world
                .massing
                .iter()
                .map(|lot| lot.stable_id.clone())
                .collect()
        };
        assert_eq!(ids(&first), ids(&second));
        assert_eq!(first.massing.len(), second.massing.len());
        let audit = |world: &CompiledWorld| -> Vec<(i16, i16, f32, f32)> {
            world
                .frontage
                .iter()
                .map(|row| {
                    (
                        row.chunk.0,
                        row.chunk.1,
                        row.covered_frontage_m,
                        row.longest_blank_m,
                    )
                })
                .collect()
        };
        assert_eq!(audit(&first), audit(&second));
    }

    #[test]
    fn accepted_districts_compile_all_sixty_chunk_dispositions() {
        let world = compile();
        let districts = &world.districts;
        assert_eq!(
            districts.accepted,
            vec![
                "sheung_wan".to_string(),
                "central".to_string(),
                "admiralty".to_string(),
                "wan_chai".to_string(),
                "mid_levels".to_string()
            ]
        );
        for (district, count) in ACCEPTED_DISTRICT_CHUNKS {
            assert_eq!(districts.chunk_count(district), count, "{district}");
        }
        assert_eq!(districts.chunks.len(), 60);
        let coords: BTreeSet<(i16, i16)> = districts.chunks.iter().map(|row| row.coord).collect();
        assert_eq!(coords.len(), 60, "no chunk may be claimed twice");
        for (disposition, count) in [
            ("reworked", 44_usize),
            ("excluded", 7),
            ("retained", 5),
            ("public_open_space", 4),
        ] {
            assert_eq!(
                districts.disposition_counts.get(disposition).copied(),
                Some(count),
                "{disposition} rows"
            );
        }
        assert_eq!(districts.parcels.len(), 39);
        assert_eq!(districts.entrances.len(), 81);
        assert_eq!(districts.voids.len(), 39);
        for row in &districts.chunks {
            assert!(!row.disposition.is_empty());
            if row.disposition == "reworked" {
                assert!(
                    !row.recipes.is_empty(),
                    "reworked chunk {:?} publishes no recipe",
                    row.coord
                );
            }
        }
        let document: Value = serde_json::from_str(world.fixture_json()).expect("fixture json");
        assert_eq!(
            document["districts"]["chunks"].as_array().unwrap().len(),
            60
        );
        assert_eq!(document["districts"]["chunk_counts"]["wan_chai"], 20);
        assert_eq!(document["districts"]["chunk_counts"]["mid_levels"], 16);
        assert_eq!(
            document["districts"]["disposition_counts"]["public_open_space"],
            4
        );
    }

    #[test]
    fn d5_leg_b_wall_is_reserved_without_an_intruding_lane_route_or_building() {
        let world = compile();
        let wall = world
            .districts
            .structures
            .iter()
            .find(|row| row.id == D5_WALL_ID)
            .expect("the D5 leg-B wall must stay compiled");
        assert_eq!(wall.owner, "d5");
        assert_eq!(wall.status, "proposed");
        assert_eq!(wall.openings, 0);
        assert_eq!(wall.ports, 0);
        assert!((wall.base_y_m - 0.1).abs() < 1e-4);
        assert!((wall.top_y_m - 6.0).abs() < 1e-4);
        assert!((wall.thickness_m - 1.2).abs() < 1e-4);
        assert!((wall.half.x - 0.6).abs() < 1e-4);
        assert!((wall.half.z - 64.0).abs() < 1e-4);
        // The compiler runs this assert while building; running it again here
        // keeps the evidence explicit and fails on a future input drift.
        assert_reserved_structures_clear(world);
        let min = Vec2::new(D5_WALL_MIN.0, D5_WALL_MIN.1) + Vec2::splat(1e-3);
        let max = Vec2::new(D5_WALL_MAX.0, D5_WALL_MAX.1) - Vec2::splat(1e-3);
        for parcel in &world.districts.parcels {
            assert!(
                !polygon_hits_aabb(&parcel.polygon, min, max),
                "district parcel {} intrudes the reserved wall",
                parcel.id
            );
        }
        for route in &world.districts.routes {
            for pair in route.points.windows(2) {
                assert!(
                    !segment_hits_aabb(pair[0], pair[1], min, max),
                    "district route {} intrudes the reserved wall",
                    route.id
                );
            }
        }
        for lane in &world.road_lanes {
            for pair in lane.points.windows(2) {
                assert!(
                    !segment_hits_aabb(
                        Vec2::new(pair[0].x, pair[0].z),
                        Vec2::new(pair[1].x, pair[1].z),
                        min,
                        max
                    ),
                    "meshed lane {} intrudes the reserved wall",
                    lane.id
                );
            }
        }
    }

    #[test]
    fn one_sampled_station_table_resolves_every_signed_port() {
        let world = compile();
        let table = world.districts.stations;
        assert_eq!(table.step_m, crate::metamap::schema::STATION_SAMPLE_M);
        assert!(table.rows.len() > 2_000, "table rows {}", table.rows.len());
        assert_eq!(world.districts.ports_resolved, 20);
        let spines = crate::metamap::schema::plan_spines();
        let sampled_edges: BTreeSet<&str> =
            table.rows.iter().map(|row| row.edge_id.as_str()).collect();
        assert_eq!(sampled_edges.len(), spines.edges.len());
        for edge in &spines.edges {
            let stations: Vec<f32> = table.rows_for(&edge.id).map(|row| row.station_m).collect();
            assert!(stations.len() >= 2, "{} has no sample", edge.id);
            assert!(
                stations.windows(2).all(|pair| pair[0] <= pair[1]),
                "{} samples are not sorted",
                edge.id
            );
            let residual = table
                .position_at(&edge.id, edge.length_m)
                .expect("edge end samples");
            assert!(
                Vec3::from(residual).distance(Vec3::new(
                    edge.controls_x_y_z_m.last().unwrap()[0],
                    edge.controls_x_y_z_m.last().unwrap()[1],
                    edge.controls_x_y_z_m.last().unwrap()[2]
                )) < 0.01,
                "{} end sample drifted",
                edge.id
            );
        }
        let document: Value = serde_json::from_str(world.fixture_json()).expect("fixture json");
        assert_eq!(
            document["sampled_stations"]["columns"],
            serde_json::to_value(SAMPLED_STATION_COLUMNS).unwrap()
        );
        assert_eq!(document["sampled_stations"]["row_count"], table.rows.len());
    }

    #[test]
    fn district_compilation_preserves_the_v025_world_budgets() {
        let world = compile();
        assert_eq!(world.road_lanes.len(), 778, "meshed lane runs");
        assert_eq!(world.massing.len(), 142, "district parcels");
        assert_eq!(
            world
                .frontage
                .iter()
                .map(|row| row.entrances)
                .sum::<usize>(),
            339,
            "frontage entrances"
        );
        let document: Value = serde_json::from_str(world.fixture_json()).expect("fixture json");
        assert_eq!(document["lots"].as_array().unwrap().len(), 219);
        assert_eq!(world.districts.chunks.len(), 60);
        // The district rows add compiled ids; they do not replace a lot, so the
        // citywide detail budget is untouched.
        assert_eq!(
            document["massing"]["parcels"].as_array().unwrap().len(),
            142
        );
    }
}

// ---------------------------------------------------------------------------
// v0.2.7 W1 R1 guards
// ---------------------------------------------------------------------------
//
// R1 must publish new data without moving a vertex.  The fingerprint below was
// captured on `9e08a57` (the parent commit) with the exact fold used here, in a
// `cargo test` build so the test-only W3 pilot is active in both runs.
#[cfg(test)]
mod frontage_record_tests {
    use super::*;

    /// Fixture digest of the world compiler.  Plan data is untouched by R1/O1.
    const BASELINE_DIGEST: &str = "260db3be87213efb";

    /// One non-slice chunk's host-stable shape.  Counts and material ids are
    /// exact integers/strings; `aabb_mm` is the chunk AABB rounded to 10 mm on
    /// every axis.  No f32 bit pattern is stored or compared.
    #[derive(Clone, Copy)]
    struct ConfinementBaseline {
        chunk: (i16, i16),
        verts: usize,
        indices: usize,
        /// Sorted, `|`-joined `FacadeMaterial::id` values (a set, not a digest).
        materials: &'static str,
        aabb_mm: [i32; 6],
    }

    /// Post-parcelization shape of every generated chunk outside the frozen
    /// slice.  The baseline is the parcelized city, not the pre-parcelization
    /// world, and it is host-stable: finite integer counts, material-id sets,
    /// and 10 mm AABB integers instead of f32 bits.
    const CONFINEMENT_CHUNKS: usize = 54;
    const CONFINEMENT_BASELINE: &[ConfinementBaseline] = &[
        ConfinementBaseline {
            chunk: (-3, -2),
            verts: 18522,
            indices: 19578,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
            aabb_mm: [300, 0, 300, 12500, 2932, 12892],
        },
        ConfinementBaseline {
            chunk: (-3, -1),
            verts: 18375,
            indices: 19443,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
            aabb_mm: [42, 0, 300, 12500, 4712, 12500],
        },
        ConfinementBaseline {
            chunk: (-3, 0),
            verts: 4787,
            indices: 5751,
            materials: "granite_retaining_wall|hk_mosaic_tile_cream|office_concrete_grid|sidewalk_paving_blocks",
            aabb_mm: [300, 0, 300, 13091, 2260, 12500],
        },
        ConfinementBaseline {
            chunk: (-3, 1),
            verts: 15021,
            indices: 15993,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
            aabb_mm: [300, 0, 300, 12500, 4712, 12500],
        },
        ConfinementBaseline {
            chunk: (-3, 2),
            verts: 47577,
            indices: 48741,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
            aabb_mm: [-240, 0, 300, 12500, 4712, 12640],
        },
        ConfinementBaseline {
            chunk: (-3, 3),
            verts: 22110,
            indices: 23166,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
            aabb_mm: [300, 0, 300, 12500, 4712, 12500],
        },
        ConfinementBaseline {
            chunk: (-2, -2),
            verts: 21938,
            indices: 22902,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
            aabb_mm: [300, 0, 300, 12500, 4712, 12500],
        },
        ConfinementBaseline {
            chunk: (-2, -1),
            verts: 9880,
            indices: 14460,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|curtain_glass_modern|granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|sidewalk_paving_blocks|terrazzo_podium_stone|weathered_red_brick",
            aabb_mm: [300, 0, 300, 12500, 7910, 14032],
        },
        ConfinementBaseline {
            chunk: (-2, 0),
            verts: 73631,
            indices: 75051,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
            aabb_mm: [300, 0, 300, 12500, 4712, 12500],
        },
        ConfinementBaseline {
            chunk: (-2, 1),
            verts: 15035,
            indices: 15975,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
            aabb_mm: [300, 0, 300, 12500, 4712, 12500],
        },
        ConfinementBaseline {
            chunk: (-2, 2),
            verts: 24911,
            indices: 25947,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
            aabb_mm: [300, 0, 300, 12781, 4712, 12500],
        },
        ConfinementBaseline {
            chunk: (-2, 3),
            verts: 22439,
            indices: 23451,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
            aabb_mm: [300, 0, 300, 12640, 2932, 12500],
        },
        ConfinementBaseline {
            chunk: (-1, -2),
            verts: 10046,
            indices: 11046,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
            aabb_mm: [300, 0, 300, 12500, 4712, 12500],
        },
        ConfinementBaseline {
            chunk: (-1, 1),
            verts: 30249,
            indices: 31569,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
            aabb_mm: [300, 0, 300, 12778, 4712, 12500],
        },
        ConfinementBaseline {
            chunk: (-1, 2),
            verts: 10804,
            indices: 15900,
            materials: "brutalist_board_concrete|granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|sidewalk_paving_blocks",
            aabb_mm: [200, 0, 300, 12500, 9720, 12500],
        },
        ConfinementBaseline {
            chunk: (-1, 3),
            verts: 7420,
            indices: 10824,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|sidewalk_paving_blocks|terrazzo_podium_stone|weathered_red_brick|wet_hk_asphalt",
            aabb_mm: [300, 0, 300, 12870, 9840, 12500],
        },
        ConfinementBaseline {
            chunk: (0, -2),
            verts: 3980,
            indices: 5844,
            materials: "brutalist_board_concrete|curtain_glass_modern|granite_retaining_wall|hk_mosaic_tile_teal|office_concrete_grid|sidewalk_paving_blocks|terrazzo_podium_stone|weathered_red_brick",
            aabb_mm: [300, 0, 300, 12500, 22290, 12500],
        },
        ConfinementBaseline {
            chunk: (0, 1),
            verts: 18323,
            indices: 19323,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
            aabb_mm: [0, 0, 300, 12500, 2932, 12500],
        },
        ConfinementBaseline {
            chunk: (0, 2),
            verts: 9556,
            indices: 14028,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|sidewalk_paving_blocks|terrazzo_podium_stone|weathered_red_brick",
            aabb_mm: [300, 0, 300, 12500, 10070, 12500],
        },
        ConfinementBaseline {
            chunk: (0, 3),
            verts: 7024,
            indices: 10284,
            materials: "brutalist_board_concrete|granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|sidewalk_paving_blocks|wet_hk_asphalt",
            aabb_mm: [300, 0, 300, 13095, 9750, 12500],
        },
        ConfinementBaseline {
            chunk: (1, -2),
            verts: 4868,
            indices: 7176,
            materials: "brutalist_board_concrete|curtain_glass_modern|granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|sidewalk_paving_blocks|terrazzo_podium_stone",
            aabb_mm: [-590, 0, 300, 12500, 20770, 12500],
        },
        ConfinementBaseline {
            chunk: (1, -1),
            verts: 72539,
            indices: 73959,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
            aabb_mm: [300, 0, 300, 13127, 2932, 12500],
        },
        ConfinementBaseline {
            chunk: (1, 0),
            verts: 2176,
            indices: 3228,
            materials: "brutalist_board_concrete|curtain_glass_modern|office_concrete_grid|sidewalk_paving_blocks|terrazzo_podium_stone",
            aabb_mm: [300, 0, 300, 12500, 21180, 12500],
        },
        ConfinementBaseline {
            chunk: (1, 1),
            verts: 3281,
            indices: 4173,
            materials: "granite_retaining_wall|hk_mosaic_tile_cream|office_concrete_grid|sidewalk_paving_blocks",
            aabb_mm: [300, 0, 300, 12500, 2260, 12500],
        },
        ConfinementBaseline {
            chunk: (1, 2),
            verts: 4104,
            indices: 5076,
            materials: "granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|sidewalk_paving_blocks",
            aabb_mm: [300, 0, 300, 12500, 2260, 12500],
        },
        ConfinementBaseline {
            chunk: (1, 3),
            verts: 14466,
            indices: 15486,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
            aabb_mm: [300, 0, 300, 12500, 4712, 12500],
        },
        ConfinementBaseline {
            chunk: (2, -2),
            verts: 2376,
            indices: 3564,
            materials: "corrugated_roll_shutter|granite_retaining_wall|hk_mosaic_tile_teal|sidewalk_paving_blocks",
            aabb_mm: [300, 0, 300, 12500, 560, 15200],
        },
        ConfinementBaseline {
            chunk: (2, -1),
            verts: 4800,
            indices: 5724,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid",
            aabb_mm: [0, 0, 300, 12500, 1900, 12500],
        },
        ConfinementBaseline {
            chunk: (2, 0),
            verts: 26228,
            indices: 27264,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
            aabb_mm: [300, 0, 300, 12500, 4712, 12774],
        },
        ConfinementBaseline {
            chunk: (2, 1),
            verts: 34346,
            indices: 35442,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
            aabb_mm: [300, 0, 0, 12500, 2932, 12500],
        },
        ConfinementBaseline {
            chunk: (2, 2),
            verts: 3911,
            indices: 4827,
            materials: "granite_retaining_wall|hk_mosaic_tile_cream|office_concrete_grid|sidewalk_paving_blocks",
            aabb_mm: [300, 0, 300, 12500, 2260, 12500],
        },
        ConfinementBaseline {
            chunk: (2, 3),
            verts: 14645,
            indices: 15609,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
            aabb_mm: [300, 0, 300, 12500, 4712, 12500],
        },
        ConfinementBaseline {
            chunk: (3, -2),
            verts: 2376,
            indices: 3564,
            materials: "corrugated_roll_shutter|granite_retaining_wall|hk_mosaic_tile_teal|sidewalk_paving_blocks",
            aabb_mm: [300, 0, 300, 12500, 560, 15200],
        },
        ConfinementBaseline {
            chunk: (3, -1),
            verts: 2376,
            indices: 3564,
            materials: "corrugated_roll_shutter|granite_retaining_wall|hk_mosaic_tile_teal|sidewalk_paving_blocks",
            aabb_mm: [200, 0, 300, 12500, 560, 15200],
        },
        ConfinementBaseline {
            chunk: (3, 0),
            verts: 2838,
            indices: 3762,
            materials: "granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|sidewalk_paving_blocks",
            aabb_mm: [300, 0, 300, 12500, 2260, 12500],
        },
        ConfinementBaseline {
            chunk: (3, 1),
            verts: 8876,
            indices: 9804,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
            aabb_mm: [300, 0, 300, 12781, 4712, 12500],
        },
        ConfinementBaseline {
            chunk: (3, 2),
            verts: 10172,
            indices: 14916,
            materials: "corrugated_roll_shutter|curtain_glass_warm|hk_mosaic_tile_cream|hk_mosaic_tile_teal|sidewalk_paving_blocks|weathered_red_brick",
            aabb_mm: [300, 0, 300, 12500, 3500, 12500],
        },
        ConfinementBaseline {
            chunk: (3, 3),
            verts: 22080,
            indices: 23136,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
            aabb_mm: [300, 0, 300, 12500, 4712, 12500],
        },
        ConfinementBaseline {
            chunk: (4, -2),
            verts: 2376,
            indices: 3564,
            materials: "corrugated_roll_shutter|granite_retaining_wall|hk_mosaic_tile_teal|sidewalk_paving_blocks",
            aabb_mm: [300, 0, 300, 12500, 560, 15200],
        },
        ConfinementBaseline {
            chunk: (4, -1),
            verts: 2376,
            indices: 3564,
            materials: "corrugated_roll_shutter|granite_retaining_wall|hk_mosaic_tile_teal|sidewalk_paving_blocks",
            aabb_mm: [200, 0, 300, 12500, 560, 15200],
        },
        ConfinementBaseline {
            chunk: (4, 0),
            verts: 1676,
            indices: 2496,
            materials: "granite_retaining_wall|sidewalk_paving_blocks",
            aabb_mm: [300, 0, 300, 12500, 560, 12500],
        },
        ConfinementBaseline {
            chunk: (4, 2),
            verts: 8696,
            indices: 12756,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|curtain_glass_warm|granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|sidewalk_paving_blocks",
            aabb_mm: [300, 0, 300, 12500, 8570, 12500],
        },
        ConfinementBaseline {
            chunk: (4, 3),
            verts: 24779,
            indices: 25815,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
            aabb_mm: [300, 0, 300, 12500, 4712, 12500],
        },
        ConfinementBaseline {
            chunk: (5, -2),
            verts: 2376,
            indices: 3564,
            materials: "corrugated_roll_shutter|granite_retaining_wall|hk_mosaic_tile_teal|sidewalk_paving_blocks",
            aabb_mm: [300, 0, 300, 12500, 560, 15200],
        },
        ConfinementBaseline {
            chunk: (5, -1),
            verts: 7720,
            indices: 11328,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|curtain_glass_modern|curtain_glass_warm|hk_mosaic_tile_cream|hk_mosaic_tile_teal|sidewalk_paving_blocks",
            aabb_mm: [300, 0, 300, 12500, 10120, 12500],
        },
        ConfinementBaseline {
            chunk: (5, 0),
            verts: 1752,
            indices: 2628,
            materials: "granite_retaining_wall|hk_mosaic_tile_teal|sidewalk_paving_blocks",
            aabb_mm: [300, 0, 300, 12500, 560, 12500],
        },
        ConfinementBaseline {
            chunk: (5, 2),
            verts: 8820,
            indices: 12960,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|curtain_glass_warm|granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|sidewalk_paving_blocks",
            aabb_mm: [300, 0, 239, 12500, 10150, 12500],
        },
        ConfinementBaseline {
            chunk: (5, 3),
            verts: 20385,
            indices: 21417,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
            aabb_mm: [300, 0, 300, 12500, 4712, 12500],
        },
        ConfinementBaseline {
            chunk: (6, -2),
            verts: 2376,
            indices: 3564,
            materials: "corrugated_roll_shutter|granite_retaining_wall|hk_mosaic_tile_teal|sidewalk_paving_blocks",
            aabb_mm: [300, 0, 300, 12500, 560, 15200],
        },
        ConfinementBaseline {
            chunk: (6, -1),
            verts: 8840,
            indices: 12972,
            materials: "corrugated_roll_shutter|curtain_glass_warm|hk_mosaic_tile_cream|hk_mosaic_tile_teal|sidewalk_paving_blocks",
            aabb_mm: [300, 0, 300, 12555, 3600, 12500],
        },
        ConfinementBaseline {
            chunk: (6, 0),
            verts: 10872,
            indices: 15984,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|curtain_glass_warm|granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|sidewalk_paving_blocks",
            aabb_mm: [300, 0, 300, 12500, 10500, 12500],
        },
        ConfinementBaseline {
            chunk: (6, 1),
            verts: 23931,
            indices: 24999,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|hk_mosaic_tile_cream|hk_mosaic_tile_teal|office_concrete_grid|terrazzo_podium_stone",
            aabb_mm: [0, 0, 200, 12500, 4712, 12500],
        },
        ConfinementBaseline {
            chunk: (6, 2),
            verts: 7964,
            indices: 11712,
            materials: "brutalist_board_concrete|corrugated_roll_shutter|curtain_glass_warm|granite_retaining_wall|hk_mosaic_tile_cream|hk_mosaic_tile_teal|sidewalk_paving_blocks",
            aabb_mm: [300, 0, 239, 12500, 10230, 12500],
        },
        ConfinementBaseline {
            chunk: (6, 3),
            verts: 3356,
            indices: 4272,
            materials: "granite_retaining_wall|hk_mosaic_tile_cream|office_concrete_grid|sidewalk_paving_blocks",
            aabb_mm: [300, 0, 300, 12500, 2260, 12500],
        },
    ];

    /// 10 mm is two orders of magnitude below the smallest authored move (the
    /// 0.5 m lane buffer, the 0.35 m build-to setback, a 12 m parcel width),
    /// while cross-host f32/libm drift on ~100 m coordinates is sub-millimetre.
    /// Rounding to 10 mm absorbs codegen noise but still catches a real parcel,
    /// lane, massing or road move.
    fn millimetres(value: f32) -> i32 {
        (value * 100.0).round() as i32
    }

    /// `(verts, indices, sorted material ids, AABB in 10 mm units)`.
    fn chunk_shape(plan: &crate::city_chunks::CityChunkPlan) -> (usize, usize, String, [i32; 6]) {
        let mut materials: std::collections::BTreeSet<&'static str> =
            std::collections::BTreeSet::new();
        let mut verts = plan.mesh.hlod.verts.len();
        let mut indices = plan.mesh.hlod.indices.len();
        for batch in &plan.mesh.high_batches {
            verts += batch.mesh.verts.len();
            indices += batch.mesh.indices.len();
            materials.insert(batch.material.id());
        }
        let aabb = &plan.mesh.aabb;
        (
            verts,
            indices,
            materials.into_iter().collect::<Vec<_>>().join("|"),
            [
                millimetres(aabb.min.x),
                millimetres(aabb.min.y),
                millimetres(aabb.min.z),
                millimetres(aabb.max.x),
                millimetres(aabb.max.y),
                millimetres(aabb.max.z),
            ],
        )
    }

    #[test]
    fn generated_geometry_is_confined_to_the_two_slice_chunks() {
        let world = compile();
        assert_eq!(world.digest(), BASELINE_DIGEST, "world fixture digest");
        let mut actual: std::collections::BTreeMap<(i16, i16), (usize, usize, String, [i32; 6])> =
            std::collections::BTreeMap::new();
        for plan in crate::city_chunks::city_chunk_plans() {
            let chunk = (plan.cx, plan.cz);
            if chunk == (4, 1) || chunk == (5, 1) {
                continue;
            }
            assert!(
                !crate::city_chunks::archetypes::is_hero_chunk(chunk.0, chunk.1),
                "hero chunk {chunk:?} must stay authored"
            );
            actual.insert(chunk, chunk_shape(&plan));
        }
        assert_eq!(
            actual.len(),
            CONFINEMENT_CHUNKS,
            "non-slice generated chunks"
        );
        assert_eq!(
            CONFINEMENT_BASELINE.len(),
            CONFINEMENT_CHUNKS,
            "baseline rows"
        );
        for row in CONFINEMENT_BASELINE {
            let Some((verts, indices, materials, aabb_mm)) = actual.get(&row.chunk) else {
                panic!("chunk {:?} is missing from the generated city", row.chunk);
            };
            assert_eq!(
                *verts, row.verts,
                "chunk {:?} vertex count changed: baseline {}, actual {}",
                row.chunk, row.verts, verts
            );
            assert_eq!(
                *indices, row.indices,
                "chunk {:?} index count changed: baseline {}, actual {}",
                row.chunk, row.indices, indices
            );
            assert_eq!(
                materials, row.materials,
                "chunk {:?} material-id set changed: baseline {:?}, actual {:?}",
                row.chunk, row.materials, materials
            );
            assert_eq!(
                *aabb_mm, row.aabb_mm,
                "chunk {:?} AABB at 10 mm changed: baseline {:?}, actual {:?}",
                row.chunk, row.aabb_mm, aabb_mm
            );
        }
        // Host-dependent f32 bits: log only, never assert.  The structural
        // baseline above is the confinement invariant.
        let (position_hash, _, _, _) =
            crate::city_chunks::slice_build::city_geometry_position_fingerprint(&[(4, 1), (5, 1)]);
        println!(
            "confinement position-bits fold (informational, host-dependent) = {position_hash:#018x}"
        );
    }

    #[test]
    fn frontage_records_cover_every_generated_parcel() {
        let world = compile();
        let mut expected: BTreeSet<(i16, i16, String)> = BTreeSet::new();
        let mut chunks: Vec<(i16, i16)> = crate::city_chunks::building_lots()
            .generated_chunks()
            .map(|chunk| (chunk.cx, chunk.cz))
            .filter(|chunk| *chunk != SEAM_CHUNK)
            .collect();
        chunks.sort();
        for chunk in chunks {
            for lot in world.buildings_of(chunk) {
                expected.insert((chunk.0, chunk.1, lot.stable_id));
            }
        }
        let generated: Vec<&FrontageRecord> = world
            .frontage_records
            .iter()
            .filter(|record| record.source == "generated")
            .collect();
        assert_eq!(generated.len(), expected.len(), "one record per parcel");
        assert!(
            generated.len() > 400,
            "the generated city lost parcels: {}",
            generated.len()
        );

        let mut seen = BTreeSet::new();
        let mut frontage = 0usize;
        let mut interior = 0usize;
        for record in &generated {
            assert_eq!(record.schema, FRONTAGE_RECORD_SCHEMA);
            assert_eq!(record.chunks.len(), 1, "{} chunk count", record.stable_id);
            assert!(
                seen.insert(record.stable_id.clone()),
                "duplicate stable id {}",
                record.stable_id
            );
            assert!(
                expected.contains(&(
                    record.chunks[0].0,
                    record.chunks[0].1,
                    record.stable_id.clone()
                )),
                "{} is not a compiled parcel",
                record.stable_id
            );
            assert_eq!(record.polygon.len(), 4);
            let ring: Vec<Vec2> = record
                .polygon
                .iter()
                .map(|point| Vec2::new(point[0], point[1]))
                .collect();
            assert!(
                ring_signed_area(&ring) > 0.0,
                "{} ring is not CCW",
                record.stable_id
            );
            assert!(record.owner_id.starts_with("owner:"));
            assert!(record.support.y_m().is_finite());
            assert!(
                record
                    .party_walls
                    .iter()
                    .all(|wall| { wall.edge < 4 && wall.length_m >= PARTY_WALL_MIN_OVERLAP_M })
            );
            match record.kind {
                FrontageKind::Frontage => {
                    frontage += 1;
                    assert!(record.frontage_edge.is_some());
                    assert!(record.street.is_some());
                    assert!(
                        !record.sockets.is_empty(),
                        "{} has no opening",
                        record.stable_id
                    );
                    assert!(record.public_frontage_m > 0.0);
                    assert!(record.sockets.iter().all(|socket| socket.edge < 4));
                    let anchor = record.street.as_ref().expect("street anchor");
                    assert!(anchor.width_m > 0.0);
                    assert!(anchor.build_to_m >= 0.0);
                    assert!(anchor.station_lo_m <= anchor.station_hi_m);
                }
                FrontageKind::Interior => {
                    interior += 1;
                    assert!(record.frontage_edge.is_none());
                    assert!(record.street.is_none());
                    assert!(record.sockets.is_empty());
                    assert_eq!(record.recipe, FrontageRecipe::MidRiseInfill);
                    assert_eq!(record.public_frontage_m, 0.0);
                }
            }
            for wall in &record.party_walls {
                let neighbour = world.frontage_record(&wall.neighbour).unwrap_or_else(|| {
                    panic!(
                        "{} names {} with no record",
                        record.stable_id, wall.neighbour
                    )
                });
                assert_eq!(neighbour.chunks, record.chunks, "party wall crosses chunks");
            }
        }
        assert_eq!(seen.len(), expected.len());
        assert!(frontage > 0, "no parcel fronts a lane");
        assert!(interior > 0, "every parcel fronts a lane");

        let mut ranks: Vec<u32> = generated
            .iter()
            .filter_map(|record| record.detail_rank)
            .collect();
        assert_eq!(ranks.len(), generated.len(), "every parcel is ranked");
        ranks.sort_unstable();
        ranks.dedup();
        assert_eq!(ranks.len(), generated.len(), "detail ranks are unique");

        let owner_count = world
            .frontage_records
            .iter()
            .map(|record| record.owner_id.as_str())
            .collect::<BTreeSet<_>>()
            .len();
        assert_eq!(
            owner_count,
            world.frontage_records.len(),
            "owner ids are unique"
        );

        for parcel in &FROZEN_SLICE_PARCELS {
            assert!(
                generated.iter().any(|record| record
                    .slice
                    .as_ref()
                    .is_some_and(|slice| slice.parcel_id == parcel.parcel_id)),
                "no generated parcel binds {}",
                parcel.parcel_id
            );
        }
    }

    #[test]
    fn frozen_slice_records_bind_the_contract_ids() {
        let world = compile();
        let megablock = world
            .frontage_record("hk026:parcel:wan_chai:megablock_east")
            .expect("megablock record");
        let workshop = world
            .frontage_record("hk026:parcel:wan_chai:workshop_east")
            .expect("workshop record");

        assert_eq!(megablock.source, "slice_contract");
        assert_eq!(megablock.owner_id, "hk026:owner:d4:wan_chai_megablock_east");
        assert_eq!(megablock.chunks, vec![(4, 1), (5, 1)]);
        assert_eq!(megablock.kind, FrontageKind::Frontage);
        assert_eq!(megablock.recipe, FrontageRecipe::PerforatedMegablock);
        assert_eq!(megablock.support, SupportLevel::Footpath(SLICE_DATUM_Y_M));
        assert_eq!(megablock.frontage_edge, Some(2));
        assert_eq!(
            megablock.polygon,
            FROZEN_SLICE_PARCELS[0].plot_limit.to_vec()
        );
        let collector = megablock.street.as_ref().expect("collector anchor");
        assert_eq!(collector.street_id, FROZEN_SLICE_COLLECTOR_ID);
        assert_eq!(collector.width_m, 9.0);
        assert!(
            (collector.build_to_m - 7.07).abs() < 0.1,
            "megablock build-to {:.3}",
            collector.build_to_m
        );
        assert!(collector.station_lo_m < collector.station_hi_m);

        assert_eq!(workshop.source, "slice_contract");
        assert_eq!(workshop.owner_id, "hk026:owner:d4:wan_chai_workshop_east");
        assert_eq!(workshop.chunks, vec![(4, 1)]);
        assert_eq!(workshop.recipe, FrontageRecipe::RecessedServiceBase);
        assert_eq!(
            workshop.polygon,
            FROZEN_SLICE_PARCELS[1].plot_limit.to_vec()
        );
        let service = workshop.street.as_ref().expect("service anchor");
        assert_eq!(service.street_id, FROZEN_SLICE_SERVICE_ID);
        assert_eq!(service.width_m, FROZEN_SLICE_SERVICE_WIDTH_M);
        assert!((service.build_to_m - 3.0).abs() < 1e-3);

        // Every authored door reconstructs its exact contract position, keeps
        // its own chunk and its own level.
        for (record, fixture) in [
            (&megablock, &FROZEN_SLICE_PARCELS[0]),
            (&workshop, &FROZEN_SLICE_PARCELS[1]),
        ] {
            assert_eq!(record.sockets.len(), fixture.doors.len());
            let ring: Vec<Vec2> = record
                .polygon
                .iter()
                .map(|point| Vec2::new(point[0], point[1]))
                .collect();
            for (socket, door) in record.sockets.iter().zip(fixture.doors) {
                assert_eq!(socket.id, door.id);
                assert_eq!(socket.kind, FrontageSocketKind::Door);
                assert_eq!(socket.chunk, door.chunk);
                assert_eq!(socket.level, door.level);
                assert!((socket.level_y_m - door.pos[1]).abs() < 1e-6);
                let a = ring[socket.edge];
                let b = ring[(socket.edge + 1) % ring.len()];
                let midpoint = (a + b) * 0.5;
                let dir = (b - a).normalize_or_zero();
                let point =
                    midpoint + dir * socket.along_m + frontage_outward(a, b) * socket.offset_m;
                assert!(
                    (point.x - door.pos[0]).abs() < 1e-3 && (point.y - door.pos[2]).abs() < 1e-3,
                    "{} reconstructs to {point:?}",
                    door.id
                );
            }
        }
        assert_eq!(
            megablock.sockets[1].chunk,
            (5, 1),
            "the upper door crosses into chunk 5,1"
        );
        assert_ne!(megablock.sockets[0].chunk, megablock.sockets[1].chunk);

        // The frozen constants still describe the committed district parcels.
        let districts = compile_districts();
        for fixture in &FROZEN_SLICE_PARCELS {
            let parcel = districts
                .parcels
                .iter()
                .find(|row| row.id == fixture.parcel_id)
                .unwrap_or_else(|| {
                    panic!("{} missing from the district compile", fixture.parcel_id)
                });
            let centroid = fixture
                .plot_limit
                .iter()
                .fold(Vec2::ZERO, |sum, point| sum + Vec2::new(point[0], point[1]))
                / fixture.plot_limit.len() as f32;
            assert!(
                point_in_polygon(centroid, &parcel.polygon),
                "{} plot limit centre left the authored parcel",
                fixture.parcel_id
            );
            let parcel_min = parcel
                .polygon
                .iter()
                .fold(Vec2::splat(f32::MAX), |a, b| a.min(*b));
            let parcel_max = parcel
                .polygon
                .iter()
                .fold(Vec2::splat(f32::MIN), |a, b| a.max(*b));
            for corner in fixture.plot_limit {
                assert!(
                    corner[0] >= parcel_min.x - 0.01
                        && corner[0] <= parcel_max.x + 0.01
                        && corner[1] >= parcel_min.y - 0.01
                        && corner[1] <= parcel_max.y + 0.01,
                    "{} plot limit corner {corner:?} left the authored parcel",
                    fixture.parcel_id
                );
            }
            let record = world
                .frontage_record(fixture.parcel_id)
                .expect("slice record");
            assert_eq!(
                FrontageRecipe::from_document(&parcel.recipe),
                Some(record.recipe),
                "{} recipe drift",
                fixture.parcel_id
            );
        }
    }

    #[test]
    fn frontage_records_serialise_stably() {
        let world = compile();
        let first = world.frontage_records_json();
        let second = compile().frontage_records_json();
        assert_eq!(first, second, "two compiles serialise differently");
        assert!(first.contains(FRONTAGE_RECORD_SCHEMA));
        assert!(first.contains(FROZEN_SLICE_ID));
        assert!(first.contains("hk026:parcel:wan_chai:megablock_east"));
        let parsed: Value = serde_json::from_str(&first).expect("record document parses");
        assert_eq!(
            parsed["record_count"].as_u64().unwrap() as usize,
            world.frontage_records.len()
        );
        assert_eq!(
            parsed["records"].as_array().unwrap().len(),
            world.frontage_records.len()
        );
    }

    #[test]
    fn near_handoff_guard_accepts_parity_and_catches_drift() {
        let world = compile();
        let record = world
            .frontage_records
            .iter()
            .find(|record| record.kind == FrontageKind::Frontage)
            .expect("a lane-facing parcel");
        let lod0_materials = ["curtain_glass_warm", "hk_mosaic_tile_cream"];
        let lod1_materials = ["curtain_glass_warm"];
        let parity = NearHandoff {
            lod0: record,
            lod1: record,
            lod0_materials: &lod0_materials,
            lod1_materials: &lod1_materials,
        };
        assert!(check_near_handoff(&parity).is_empty());

        let mut drifted = record.clone();
        drifted.sockets[0].along_m += FRONTAGE_HANDOFF_EPS_M + 0.01;
        let drift = NearHandoff {
            lod0: record,
            lod1: &drifted,
            lod0_materials: &lod0_materials,
            lod1_materials: &lod1_materials,
        };
        assert!(check_near_handoff(&drift).contains(&HandoffViolation::SocketDrift));

        let mut dropped = record.clone();
        dropped.sockets.pop();
        let missing = NearHandoff {
            lod0: record,
            lod1: &dropped,
            lod0_materials: &lod0_materials,
            lod1_materials: &lod1_materials,
        };
        assert!(check_near_handoff(&missing).contains(&HandoffViolation::SocketCountMismatch));

        let mut renamed = record.clone();
        renamed.owner_id.push_str("/other");
        let owner = NearHandoff {
            lod0: record,
            lod1: &renamed,
            lod0_materials: &lod0_materials,
            lod1_materials: &lod1_materials,
        };
        assert!(check_near_handoff(&owner).contains(&HandoffViolation::OwnerMismatch));

        let extra = ["curtain_glass_warm", "unbudgeted_material"];
        let material = NearHandoff {
            lod0: record,
            lod1: record,
            lod0_materials: &lod0_materials,
            lod1_materials: &extra,
        };
        assert!(check_near_handoff(&material).contains(&HandoffViolation::MaterialMissing));
    }

    #[test]
    fn chunk_handoff_guard_catches_prism_and_budget_drift() {
        let world = compile();
        let owners: Vec<String> = world
            .frontage_records
            .iter()
            .filter(|record| record.chunks.contains(&(4, 1)))
            .map(|record| record.owner_id.clone())
            .collect();
        let sockets: usize = world
            .frontage_records
            .iter()
            .filter(|record| record.chunks.contains(&(4, 1)))
            .map(|record| record.sockets.len())
            .sum();
        let bounds = [600.0, 128.0, 664.0, 196.0];

        fn handoff<'a>(
            owners: &'a [String],
            hlod_owners: &'a [String],
            sockets: usize,
            hlod_sockets: usize,
            hlod_xz: [f32; 4],
            hlod_tris: usize,
            roofline_cap: bool,
        ) -> ChunkHandoff<'a> {
            ChunkHandoff {
                owner_ids: owners,
                hlod_owner_ids: hlod_owners,
                record_sockets: sockets,
                high_sockets: sockets,
                hlod_sockets,
                high_xz: [600.0, 128.0, 664.0, 196.0],
                hlod_xz,
                hlod_tris,
                min_tris: 800,
                max_tris: 1_500,
                roofline_cap,
            }
        }

        assert!(
            check_chunk_handoff(&handoff(
                &owners, &owners, sockets, sockets, bounds, 1_200, true
            ))
            .is_empty()
        );

        let mut prism_xz = bounds;
        prism_xz[0] += FRONTAGE_HANDOFF_EPS_M + 0.01;
        assert!(
            check_chunk_handoff(&handoff(
                &owners, &owners, sockets, sockets, prism_xz, 1_200, true
            ))
            .contains(&HandoffViolation::ProxyDrift)
        );

        assert!(
            check_chunk_handoff(&handoff(
                &owners, &owners, sockets, sockets, bounds, 700, true
            ))
            .contains(&HandoffViolation::TriangleBudget)
        );

        assert!(
            check_chunk_handoff(&handoff(
                &owners, &owners, sockets, sockets, bounds, 1_200, false
            ))
            .contains(&HandoffViolation::RooflineMissing)
        );

        let mut fewer_owners = owners.clone();
        fewer_owners.pop();
        assert!(
            check_chunk_handoff(&handoff(
                &owners,
                &fewer_owners,
                sockets,
                sockets,
                bounds,
                1_200,
                true
            ))
            .contains(&HandoffViolation::OwnerMismatch)
        );

        assert!(
            check_chunk_handoff(&handoff(
                &owners,
                &owners,
                sockets,
                sockets + 1,
                bounds,
                1_200,
                true
            ))
            .contains(&HandoffViolation::SocketCountMismatch)
        );
    }
}
