//! W0/C — schema v1 of the shared Chongqing street document (v0.2.12).
//!
//! One document type carries the street network that V bakes, R meshes, T
//! paints, S fronts, U labels and Q measures.  The plan's dispatch table gives
//! C the shared schema and fixture; this module is that contract and **nothing
//! else**: there is no producer here, no geometry, no network access and no
//! runtime consumer.  Registering it changes no default output.
//!
//! # What a consumer may rely on
//!
//! * [`Section::sample`] is the *single* station query.  Mesh, support, paint,
//!   sensors and cameras must all read the same [`SectionSample`] grid, so a
//!   tyre and a lane stripe cannot disagree about the grade.
//! * Stations are horizontal metres, cumulative along the parent way and
//!   continued across chunk/coverage clipping ([`Section::station0_m`]).  A
//!   clipped pair of one way must resume, not restart ([`StreetDocument::validate`]).
//! * A junction joins only approaches on its own `layer`.  Two decks that cross
//!   in XZ without a shared traversable node are *not* a turn — the fixture
//!   proves this with an overpass above a differently named street.
//! * A stop line is always upstream of the junction port
//!   ([`STOP_LINE_MIN_UPSTREAM_M`]).
//! * A frontage interval may be empty (`s0_m == s1_m`): that means "no shop
//!   here", not an error.
//! * `width_m: null` means *unmeasured*, never zero metres.
//!
//! # Scope of this commit
//!
//! Only the schema, its validation and the hand-authored, **test-only** fixture
//! [`CQ_STREET_FIXTURE`] (`assets/maps/chongqing_cbd/streets_v012_fixture.json`).
//! The real bake (`assets/maps/chongqing_cbd/streets_v012.json`) and
//! `map_sources/chongqing/streets_v012/` belong to V.  The fixture is synthetic:
//! it is not a survey record and must never be shipped as map content.
//!
//! Wire format follows the roadmap's proposed interchange shape, with explicit
//! provenance fields the consumers need.  Coordinate order is `[x, y, z]` in the
//! shipped `cq_slice_xz_m` frame:
//!
//! ```text
//! x_m = (lon - 106.575) * 96898.57 + 512
//! z_m = (29.571 - lat) * 110845.24 - 512
//! ```
//!
//! Units are metres; a document that carries degrees is rejected
//! ([`ContractErrorCode::LooksLikeDegrees`]) instead of silently landing a street
//! 10 000 km away.

#![allow(dead_code)] // W0 contract surface: no consumer is wired up yet

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Contract constants
// ---------------------------------------------------------------------------

/// Schema version of this document.  Bump together with [`schema_digest`].
pub const CQ_STREET_SCHEMA_VERSION: u32 = 1;
/// Required value of [`StreetDocument::frame`].
pub const CQ_STREET_FRAME: &str = "cq_slice_xz_m";
/// Prefix that marks a coverage-boundary port ("the way continues outside").
pub const BOUNDARY_PORT_PREFIX: &str = "b:";
/// Station comparison tolerance (metres).  Quantization is 1 mm.
pub const STATION_EPS_M: f32 = 0.001;
/// Shortest allowed sub-segment; anything shorter is a zero-length tangent.
pub const MIN_SEGMENT_M: f32 = 0.01;
/// A stop line must sit at least this far upstream of the junction port.
pub const STOP_LINE_MIN_UPSTREAM_M: f32 = 1.0;
/// Provisional clear pedestrian path behind a shop bay.
pub const FRONTAGE_CLEAR_MIN_M: f32 = 1.8;
/// Allowed difference between a door sill and the deck under that bay.
pub const DOOR_Y_TOLERANCE_M: f32 = 1.2;
/// Metric extent of the authored Chongqing world (walled frame `bounds_m`).
pub const CQ_WORLD_X_M: [f32; 2] = [-896.0, 1536.0];
/// Metric extent of the authored Chongqing world, Z axis.
pub const CQ_WORLD_Z_M: [f32; 2] = [-384.0, 1664.0];
/// Plausible deck heights: the river datum is 168 m, the plaza deck 249 m.
pub const CQ_WORLD_Y_M: [f32; 2] = [100.0, 400.0];
/// A whole section whose XZ components stay inside ±180 m is degrees, not metres.
pub const DEGREE_SUSPICION_M: f32 = 180.0;

/// Steepest gradient a carriageway may carry and still be built as a road.
///
/// `0.20` is 1 in 5, about 11.3°: past it a tyre loses the deck and the slice's
/// vehicle navigation cannot use the span, whatever the OSM `highway` tag says.
/// Chongqing is a stair city — 八一路 climbs at roughly 92–100 % — so this is a
/// real classification boundary, not a cosmetic one: a span above it gets no
/// drive lane, and above [`MAX_FOOT_GRADE`] it is rebuilt as steps
/// ([`GradeClass`], [`STAIR_RISE_M`]).
pub const MAX_DRIVE_GRADE: f32 = 0.20;

/// Steepest gradient a smooth foot pavement may carry (metres of rise per metre
/// of run).
///
/// `0.35` is 1 in 2.9, about 19.3°.  A pedestrian can walk a ramp this steep and
/// the city is full of them, so the span stays one smooth paved surface — but a
/// vehicle cannot, so it carries no drive lane and no kerbed carriageway.  Past
/// it a slope is not walkable as a ramp and the span is built as tread-and-riser
/// steps instead.
pub const MAX_FOOT_GRADE: f32 = 0.35;

/// Rise of one tread on a rebuilt stair span (metres).
///
/// 0.17 m is the usual maximum riser in a public stair: a flight is
/// `ceil(rise / STAIR_RISE_M)` steps, so the run per tread follows the grade.
pub const STAIR_RISE_M: f32 = 0.17;

/// Shallowest tread a built flight may carry (metres).
///
/// Below 0.10 m a "tread" is a nick in a wall, not a step, and a flight built
/// that way is a terracing bug rather than a stair.  The mesh builder asserts
/// this on every tread it emits; the diagnostics that classified the packaged
/// document measured 0.12 m at the thinnest real flight.
pub const STAIR_MIN_TREAD_M: f32 = 0.10;

/// Steepest rise a flight can be built at with [`STAIR_RISE_M`] risers and
/// [`STAIR_MIN_TREAD_M`] treads (metres of rise per metre of run).
///
/// A flight is `ceil(rise / 0.17)` risers, so its treads are `run * 0.17 / rise`
/// long: a span steeper than 1.7 cannot be stepped without falling under the
/// tread floor.  Source data does contain such node pairs (a 3.3 m rise inside
/// 1 m), and those are treated as a wall to be smoothed into the neighbouring
/// flight rather than cut at, because a 5 cm tread is a trap, not a step.
pub const MAX_STAIR_GRADE: f32 = STAIR_RISE_M / STAIR_MIN_TREAD_M;

/// Length of the window a grade is measured over (metres).
///
/// A grade read from one authored segment is noise: two OSM nodes three metres
/// apart with 0.7 m of surveyed height between them read as 21 % and are not a
/// ramp, and a stair way whose nodes are one metre apart reads as a wall.  Five
/// metres is about a wheelbase, so short node jitter is averaged away while a
/// real pitch is still measured at its own grade: 八一路 climbs 8.4 m in 9 m,
/// and a 10 m window would hide that 94 % behind the 128 m of 11 % that
/// follows it.  It is also the span a way is classified and built in
/// ([`Section::grade_spans`]), so the boundary between a carriageway, a foot
/// pavement and a flight falls on this grid instead of on one bad node.
pub const DRIVE_GRADE_WINDOW_M: f32 = 5.0;

/// How one span of a way is built.
///
/// The classification is per *span*, not per way: a 137 m street whose first
/// nine metres climb at 92 % is a flight followed by a foot pavement, and a
/// 623 m road with one 25 % window keeps its carriageway either side of that
/// window.  Demoting the whole way was the bug this enum replaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GradeClass {
    /// At most [`MAX_DRIVE_GRADE`]: a carriageway, lanes included.
    Drive,
    /// Between [`MAX_DRIVE_GRADE`] and [`MAX_FOOT_GRADE`]: smooth foot
    /// pavement, no vehicle access.
    Foot,
    /// Above [`MAX_FOOT_GRADE`]: tread-and-riser steps, no vehicle access.
    Stairs,
}

impl GradeClass {
    /// Classify one measured grade.
    pub fn of_grade(grade: f32) -> Self {
        if grade <= MAX_DRIVE_GRADE {
            GradeClass::Drive
        } else if grade <= MAX_FOOT_GRADE {
            GradeClass::Foot
        } else {
            GradeClass::Stairs
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            GradeClass::Drive => "drive",
            GradeClass::Foot => "foot",
            GradeClass::Stairs => "stairs",
        }
    }
}

/// One homogeneous run of a way: stations `start_m..end_m`, measured grade and
/// the class the mesh builder must use there.
#[derive(Clone, Copy, Debug)]
pub struct GradeSpan {
    /// First station of the run (metres along the parent way).
    pub start_m: f32,
    /// One past the last station of the run.
    pub end_m: f32,
    /// Steepest five-metre window inside the run: a switchback that climbs and
    /// drops has a low net grade and is still a flight.
    pub grade: f32,
    /// What the builder must put here.
    pub class: GradeClass,
}

/// The hand-authored, **test-only** fixture.  Synthetic; never shipped.
pub const CQ_STREET_FIXTURE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/maps/chongqing_cbd/streets_v012_fixture.json"
));

// ---------------------------------------------------------------------------
// Small wire enums
// ---------------------------------------------------------------------------

/// Who may use a section.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    /// Foot traffic.
    Walk,
    /// Motor traffic.
    Drive,
}

impl Access {
    pub fn as_str(self) -> &'static str {
        match self {
            Access::Walk => "walk",
            Access::Drive => "drive",
        }
    }
}

/// Where a width came from.  A missing width is `None`, not `0 m`.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WidthSource {
    /// Class default, no tag in the source.
    ClassDefault,
    /// Present in the source tags.
    Tagged,
    /// Reviewed override or authored value.
    Authored,
}

/// Permitted travel relative to the section's point order, mirroring OSM
/// `oneway`.  `Backward` is `oneway=-1`: travel runs `to -> from`.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Oneway {
    TwoWay,
    Forward,
    Backward,
}

/// Which end of a section meets a junction.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SectionEnd {
    /// The `from` end.
    Start,
    /// The `to` end.
    End,
}

/// Side of the carriageway measured along `from -> to`.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
}

/// What a [`NameEntry`] names.  Shop signs must carry both scripts.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NameKind {
    Street,
    Shop,
    Landmark,
}

/// Label rank used by the map presentation.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum NamePriority {
    Arterial,
    Collector,
    Local,
}

/// Reserved three-dimensional volume.  Every purpose is tested in 3D, never by
/// an XZ-only test, so a sunken court and an overpass stay distinct.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum EnvelopePurpose {
    /// Road swept volume.
    Road,
    /// Walkway / pavement.
    Walkway,
    /// Pedestrian plaza deck.
    Plaza,
    /// Landmark reservation (monument platform, sightline).
    Landmark,
    /// Tree pit.
    TreePit,
    /// Door / threshold clearance.
    Door,
    /// Pedestrian crossing.
    Crossing,
    /// Signal visibility reservation.
    SignalVisibility,
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// Why a document was rejected.  Codes are stable; tests match on them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContractErrorCode {
    InvalidJson,
    SchemaVersion,
    Frame,
    SourceManifest,
    EmptyDocument,
    InvalidId,
    DuplicateId,
    MissingNameText,
    MissingProvenance,
    BilingualSign,
    UnknownReference,
    EmptyGeometry,
    CoordinateNotFinite,
    CoordinateOutOfWorld,
    LooksLikeDegrees,
    ZeroLengthSegment,
    StationNotMonotone,
    StationOutOfRange,
    WidthNotFinite,
    WidthNotPositive,
    LaneAccessMismatch,
    OnewayLaneMismatch,
    NodePortDangling,
    PortOutsideCoverage,
    PortInsideCoverage,
    ClippedFlagWithoutBoundary,
    ThroughWayLostByEndpointFilter,
    StationContinuity,
    JunctionLevelMismatch,
    JunctionTooSmall,
    TurnUnknownApproach,
    StopLineNotUpstream,
    DegeneratePolygon,
    FrontageInverted,
    FrontageBeyondSection,
    FrontageNotWalkable,
    FrontageClearTooNarrow,
    FrontageLevelMismatch,
    NameRunNotConnected,
    NameRunLevelScope,
    NameRunBounds,
    NameRunUnnamedSection,
    EnvelopeNotFinite,
    EnvelopeDegenerate,
    EnvelopeHeight,
    InvalidValue,
}

impl ContractErrorCode {
    pub fn as_str(self) -> &'static str {
        use ContractErrorCode::*;
        match self {
            InvalidJson => "invalid_json",
            SchemaVersion => "schema_version",
            Frame => "frame",
            SourceManifest => "source_manifest",
            EmptyDocument => "empty_document",
            InvalidId => "invalid_id",
            DuplicateId => "duplicate_id",
            MissingNameText => "missing_name_text",
            MissingProvenance => "missing_provenance",
            BilingualSign => "bilingual_sign",
            UnknownReference => "unknown_reference",
            EmptyGeometry => "empty_geometry",
            CoordinateNotFinite => "coordinate_not_finite",
            CoordinateOutOfWorld => "coordinate_out_of_world",
            LooksLikeDegrees => "looks_like_degrees",
            ZeroLengthSegment => "zero_length_segment",
            StationNotMonotone => "station_not_monotone",
            StationOutOfRange => "station_out_of_range",
            WidthNotFinite => "width_not_finite",
            WidthNotPositive => "width_not_positive",
            LaneAccessMismatch => "lane_access_mismatch",
            OnewayLaneMismatch => "oneway_lane_mismatch",
            NodePortDangling => "node_port_dangling",
            PortOutsideCoverage => "port_outside_coverage",
            PortInsideCoverage => "port_inside_coverage",
            ClippedFlagWithoutBoundary => "clipped_without_boundary",
            ThroughWayLostByEndpointFilter => "through_way_lost_by_endpoint_filter",
            StationContinuity => "station_continuity",
            JunctionLevelMismatch => "junction_level_mismatch",
            JunctionTooSmall => "junction_too_small",
            TurnUnknownApproach => "turn_unknown_approach",
            StopLineNotUpstream => "stop_line_not_upstream",
            DegeneratePolygon => "degenerate_polygon",
            FrontageInverted => "frontage_inverted",
            FrontageBeyondSection => "frontage_beyond_section",
            FrontageNotWalkable => "frontage_not_walkable",
            FrontageClearTooNarrow => "frontage_clear_too_narrow",
            FrontageLevelMismatch => "frontage_level_mismatch",
            NameRunNotConnected => "name_run_not_connected",
            NameRunLevelScope => "name_run_level_scope",
            NameRunBounds => "name_run_bounds",
            NameRunUnnamedSection => "name_run_unnamed_section",
            EnvelopeNotFinite => "envelope_not_finite",
            EnvelopeDegenerate => "envelope_degenerate",
            EnvelopeHeight => "envelope_height",
            InvalidValue => "invalid_value",
        }
    }
}

/// A rejected document, with the path that failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContractError {
    pub code: ContractErrorCode,
    pub path: String,
    pub detail: String,
}

impl ContractError {
    pub fn new(
        code: ContractErrorCode,
        path: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            code,
            path: path.into(),
            detail: detail.into(),
        }
    }
}

impl fmt::Display for ContractError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} [{}]: {}", self.path, self.code.as_str(), self.detail)
    }
}

impl std::error::Error for ContractError {}

type ContractResult<T> = Result<T, ContractError>;

// ---------------------------------------------------------------------------
// Names
// ---------------------------------------------------------------------------

/// A street, shop or landmark name in both scripts.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct NameEntry {
    pub id: String,
    /// Local (Chinese) spelling.  Always present.
    pub zh: String,
    /// Verified romanization.  Required for [`NameKind::Shop`], never invented.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub en: Option<String>,
    /// Provenance: `osm`, `fixture`, `authored`, …  Required.
    pub source: String,
    pub kind: NameKind,
}

// ---------------------------------------------------------------------------
// Sections
// ---------------------------------------------------------------------------

/// One physical carriageway / walkway run between two ports.
///
/// `xyz_m` is the centreline (interior shape points preserve curvature);
/// `station0_m` is the cumulative parent-way station of the first point, so a
/// section clipped at a chunk or coverage boundary resumes float-free.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Section {
    pub id: String,
    /// Source way id.  Chunk-local ids are never map identities.
    pub parent: String,
    /// Interior node id at the first point; `null` is a reported dangle.
    #[serde(default)]
    pub from: Option<String>,
    /// Interior node id at the last point; `null` is a reported dangle.
    #[serde(default)]
    pub to: Option<String>,
    pub surface_id: String,
    /// Deck order.  `layer` orders road decks; it is not a height in metres.
    pub layer: i32,
    pub access: Vec<Access>,
    /// Centreline points in `[x, y, z]` metres.
    pub xyz_m: Vec<[f32; 3]>,
    pub station0_m: f32,
    /// Carriageway width.  `None` means unmeasured — never `0 m`.
    #[serde(default)]
    pub width_m: Option<f32>,
    pub width_source: WidthSource,
    pub material: String,
    /// Lanes travelling `from -> to`.
    pub forward_lanes: u8,
    /// Lanes travelling `to -> from` (OSM `lanes:backward`).
    pub backward_lanes: u8,
    pub oneway: Oneway,
    /// Name of the street this section belongs to; `null` is an unnamed way.
    #[serde(default)]
    pub name_id: Option<String>,
    /// True when this run was split at the coverage polygon with both ends
    /// outside it: the way continues off-map and must not be dropped.
    #[serde(default)]
    pub clipped: bool,
}

/// One station query result.  Every consumer of a section reads this type, so
/// mesh, support, paint and sensors share one grade and one frame.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct SectionSample {
    pub section_id: String,
    pub station_m: f32,
    pub xyz: [f32; 3],
    /// Unit tangent, `from -> to`.
    pub tangent: [f32; 3],
    /// Unit lateral pointing to [`Side::Right`] of the tangent.
    pub side: [f32; 3],
    /// Deck normal (up for a level road).
    pub normal: [f32; 3],
    pub surface_id: String,
}

impl Section {
    fn error(&self, code: ContractErrorCode, detail: impl Into<String>) -> ContractError {
        ContractError::new(code, format!("sections[{}]", self.id), detail)
    }

    /// Station of every point, computed from the authored `station0_m`.
    pub fn stations(&self) -> Vec<f32> {
        let mut stations = Vec::with_capacity(self.xyz_m.len());
        let mut station = self.station0_m;
        stations.push(station);
        for pair in self.xyz_m.windows(2) {
            station += horizontal_distance(pair[0], pair[1]);
            stations.push(station);
        }
        stations
    }

    /// Total horizontal length in metres.
    pub fn length_m(&self) -> f32 {
        self.stations().last().copied().unwrap_or(self.station0_m) - self.station0_m
    }

    /// Station at one end.
    pub fn port_station(&self, end: SectionEnd) -> f32 {
        match end {
            SectionEnd::Start => self.station0_m,
            SectionEnd::End => self.station0_m + self.length_m(),
        }
    }

    /// Start and end point of permitted travel.  A `Backward` (`oneway=-1`)
    /// section travels `to -> from`; paint must follow this, not point order.
    pub fn travel_ends(&self) -> ([f32; 3], [f32; 3]) {
        let first = *self.xyz_m.first().expect("validated geometry");
        let last = *self.xyz_m.last().expect("validated geometry");
        match self.oneway {
            Oneway::Backward => (last, first),
            Oneway::Forward | Oneway::TwoWay => (first, last),
        }
    }

    /// Steepest grade a vehicle meets: the mean gradient over the shortest
    /// window of at least [`DRIVE_GRADE_WINDOW_M`] metres, or over the whole
    /// section when it is shorter.
    ///
    /// Measuring per authored segment instead would read OSM node jitter as a
    /// wall (two nodes 3 m apart with 0.7 m between them are 23 %, not a ramp),
    /// and measuring only the net grade would hide a switchback.
    pub fn max_grade(&self) -> f32 {
        let stations = self.stations();
        let count = self.xyz_m.len();
        if count < 2 {
            return 0.0;
        }
        let mut grade = 0.0_f32;
        for index in 0..count - 1 {
            let start = stations[index];
            // The first station at least one window away; the last point when
            // the remnant is shorter than the window.
            let mut end = count - 1;
            for (offset, station) in stations.iter().enumerate().skip(index + 1) {
                if station - start >= DRIVE_GRADE_WINDOW_M {
                    end = offset;
                    break;
                }
            }
            let run = stations[end] - start;
            if run > MIN_SEGMENT_M {
                let rise = (self.xyz_m[end][1] - self.xyz_m[index][1]).abs();
                grade = grade.max(rise / run);
            }
        }
        grade
    }

    /// Net grade: total rise over total horizontal length.
    ///
    /// A switchback that climbs and drops has a low net grade and a high
    /// [`Section::max_grade`], so both are tested before a deck is called
    /// driveable.
    pub fn mean_grade(&self) -> f32 {
        let length = self.length_m();
        if length <= MIN_SEGMENT_M || self.xyz_m.len() < 2 {
            return 0.0;
        }
        let first = self.xyz_m[0][1];
        let last = self.xyz_m[self.xyz_m.len() - 1][1];
        (last - first).abs() / length
    }

    /// True when any span of the way passes [`MAX_DRIVE_GRADE`]: that span
    /// carries no carriageway, and one past [`MAX_FOOT_GRADE`] is built as steps.
    pub fn exceeds_drive_grade(&self) -> bool {
        self.grade_spans()
            .iter()
            .any(|span| span.class != GradeClass::Drive)
    }

    /// Every homogeneous grade span of this way, in station order.
    ///
    /// The way is tiled in [`DRIVE_GRADE_WINDOW_M`] windows that are also cut at
    /// every authored node; each window is classified by its own rise over its
    /// own run, and adjacent windows of the same class are merged.  Cutting at
    /// the nodes as well as on the grid is what makes the rule honest at both
    /// ends: a window that straddles two nodes averages two grades together and
    /// can call a 24 % segment "20 %" (the mesh then builds a ribbon a tyre
    /// would slide down), and the window grid alone keeps one steep node pair
    /// from terracing 128 m of a 2 % road.
    ///
    /// The merged span's grade is the steepest window inside it, not its net
    /// grade, so a switchback cannot hide behind its own descent.
    pub fn grade_spans(&self) -> Vec<GradeSpan> {
        let stations = self.stations();
        let (Some(first), Some(last)) = (stations.first().copied(), stations.last().copied())
        else {
            return Vec::new();
        };
        if last - first <= MIN_SEGMENT_M || self.xyz_m.len() < 2 {
            return Vec::new();
        }
        let mut cuts = vec![first];
        for index in 1..self.xyz_m.len() {
            let run = stations[index] - stations[index - 1];
            if run > DRIVE_GRADE_WINDOW_M {
                let pieces = (run / DRIVE_GRADE_WINDOW_M).ceil() as usize;
                for step in 1..pieces {
                    cuts.push(stations[index - 1] + run * (step as f32 / pieces as f32));
                }
            }
            // Every authored node is a cut, so no window can span two node pairs
            // — unless the node pair is itself unbuildable (see MAX_STAIR_GRADE):
            // a 3.3 m rise inside 1 m of run is a wall in the source data, and
            // cutting there would ask for 5 cm treads.  Those pairs are left to
            // the window grid, which spreads the rise into a flight that fits.
            let rise = (self.xyz_m[index][1] - self.xyz_m[index - 1][1]).abs();
            let buildable = run <= MIN_SEGMENT_M || rise <= MAX_STAIR_GRADE * run;
            if buildable && stations[index] > first + MIN_SEGMENT_M {
                cuts.push(stations[index]);
            }
        }
        let y_at = |station: f32| -> Option<f32> {
            let index = cuts_index(&stations, station)?;
            let span = stations[index + 1] - stations[index];
            let t = if span.abs() <= STATION_EPS_M {
                0.0
            } else {
                ((station - stations[index]) / span).clamp(0.0, 1.0)
            };
            Some(self.xyz_m[index][1] + (self.xyz_m[index + 1][1] - self.xyz_m[index][1]) * t)
        };
        let mut runs: Vec<GradeSpan> = Vec::new();
        for pair in cuts.windows(2) {
            let (start_m, end_m) = (pair[0], pair[1]);
            let run = end_m - start_m;
            if run <= MIN_SEGMENT_M {
                continue;
            }
            let (Some(a), Some(b)) = (y_at(start_m), y_at(end_m)) else {
                continue;
            };
            let grade = (b - a).abs() / run;
            let class = GradeClass::of_grade(grade);
            match runs.last_mut() {
                Some(run_span) if run_span.class == class => {
                    run_span.end_m = end_m;
                    // The run is classified by its steepest window, not its net
                    // grade: a switchback that climbs and drops has a low net
                    // grade and is still a flight.
                    run_span.grade = run_span.grade.max(grade);
                }
                _ => runs.push(GradeSpan {
                    start_m,
                    end_m,
                    grade,
                    class,
                }),
            }
        }
        // A run shorter than one tread cannot be built as that run: a boundary
        // that lands a centimetre from an authored node would otherwise ask for
        // a 1 cm step.  Absorb those into the neighbouring run; the leftover
        // centimetre keeps the neighbour's class, which is what its own grade on
        // that grid cell was measured to be.
        let mut cleaned: Vec<GradeSpan> = Vec::with_capacity(runs.len());
        for run in runs {
            let short = run.end_m - run.start_m < STAIR_MIN_TREAD_M;
            match cleaned.last_mut() {
                Some(previous) if short => previous.end_m = run.end_m,
                _ => cleaned.push(run),
            }
        }
        if cleaned.len() > 1 && cleaned[0].end_m - cleaned[0].start_m < STAIR_MIN_TREAD_M {
            let first = cleaned.remove(0);
            cleaned[0].start_m = first.start_m;
        }
        cleaned
    }

    /// Steepest span grade in the classification.
    pub fn steepest_span_grade(&self) -> f32 {
        self.grade_spans()
            .iter()
            .fold(0.0_f32, |worst, span| worst.max(span.grade))
    }

    /// True when at least one span passes [`MAX_DRIVE_GRADE`]: the way keeps
    /// `Access::Drive` only for the spans that are still a carriageway.
    pub fn has_steep_span(&self) -> bool {
        self.grade_spans()
            .iter()
            .any(|span| span.class != GradeClass::Drive)
    }

    /// True when no span of the way is a carriageway: the way carries no
    /// vehicle access at all and drops `Access::Drive`.
    pub fn is_foot_way(&self) -> bool {
        let spans = self.grade_spans();
        !spans.is_empty() && spans.iter().all(|span| span.class != GradeClass::Drive)
    }

    /// Spans rebuilt as tread-and-riser steps.
    pub fn stair_spans(&self) -> Vec<GradeSpan> {
        self.grade_spans()
            .into_iter()
            .filter(|span| span.class == GradeClass::Stairs)
            .collect()
    }

    /// A foot-only section steeper than the drive limit: it is built as steps,
    /// never as an asphalt slope.
    pub fn is_stairs(&self) -> bool {
        !self.access.contains(&Access::Drive) && !self.stair_spans().is_empty()
    }

    /// Number of treads needed to climb this section at [`STAIR_RISE_M`].
    pub fn stair_steps(&self) -> usize {
        if self.xyz_m.len() < 2 {
            return 0;
        }
        let rise = (self.xyz_m[self.xyz_m.len() - 1][1] - self.xyz_m[0][1]).abs();
        ((rise / STAIR_RISE_M).ceil() as usize).max(1)
    }

    /// The single station query.  Mesh, support, paint and sensors must all use
    /// this grid; `Err(StationOutOfRange)` outside the section's span.
    pub fn sample(&self, station_m: f32) -> ContractResult<SectionSample> {
        let stations = self.stations();
        let (Some(first), Some(last)) = (stations.first().copied(), stations.last().copied())
        else {
            return Err(self.error(ContractErrorCode::EmptyGeometry, "no centreline points"));
        };
        if !station_m.is_finite()
            || station_m < first - STATION_EPS_M
            || station_m > last + STATION_EPS_M
        {
            return Err(self.error(
                ContractErrorCode::StationOutOfRange,
                format!("station {station_m} outside {first}..={last}"),
            ));
        }
        let station = station_m.clamp(first, last);
        let mut index = 0usize;
        while index + 2 < stations.len() && station > stations[index + 1] {
            index += 1;
        }
        let span = stations[index + 1] - stations[index];
        let t = if span.abs() <= STATION_EPS_M {
            0.0
        } else {
            ((station - stations[index]) / span).clamp(0.0, 1.0)
        };
        let a = self.xyz_m[index];
        let b = self.xyz_m[index + 1];
        let xyz = [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ];
        let tangent = normalized3([b[0] - a[0], b[1] - a[1], b[2] - a[2]]);
        let mut side = cross3([0.0, 1.0, 0.0], tangent);
        if length3(side) <= 1e-5 {
            side = [1.0, 0.0, 0.0];
        }
        let side = normalized3(side);
        let normal = normalized3(cross3(tangent, side));
        Ok(SectionSample {
            section_id: self.id.clone(),
            station_m: station,
            xyz,
            tangent,
            side,
            normal,
            surface_id: self.surface_id.clone(),
        })
    }

    fn validate(
        &self,
        names: &HashMap<&str, &NameEntry>,
        coverage: &Coverage,
    ) -> ContractResult<()> {
        if self.id.trim().is_empty() {
            return Err(self.error(ContractErrorCode::InvalidId, "empty section id"));
        }
        if self.parent.trim().is_empty() {
            return Err(self.error(ContractErrorCode::MissingProvenance, "empty parent way id"));
        }
        if self.surface_id.trim().is_empty() {
            return Err(self.error(ContractErrorCode::InvalidId, "empty surface_id"));
        }
        if self.xyz_m.len() < 2 {
            return Err(self.error(
                ContractErrorCode::EmptyGeometry,
                "a section needs at least two centreline points",
            ));
        }
        // Geometry: finite, in the authored world, and metres rather than degrees.
        let mut degree_like = true;
        for (index, point) in self.xyz_m.iter().enumerate() {
            if !point.iter().all(|value| value.is_finite()) {
                return Err(self.error(
                    ContractErrorCode::CoordinateNotFinite,
                    format!("point {index} is not finite"),
                ));
            }
            if !(CQ_WORLD_X_M[0]..=CQ_WORLD_X_M[1]).contains(&point[0])
                || !(CQ_WORLD_Z_M[0]..=CQ_WORLD_Z_M[1]).contains(&point[2])
                || !(CQ_WORLD_Y_M[0]..=CQ_WORLD_Y_M[1]).contains(&point[1])
            {
                return Err(self.error(
                    ContractErrorCode::CoordinateOutOfWorld,
                    format!("point {index} {point:?} is outside the Chongqing metric frame"),
                ));
            }
            if point[0].abs() > DEGREE_SUSPICION_M || point[2].abs() > DEGREE_SUSPICION_M {
                degree_like = false;
            }
        }
        if degree_like {
            return Err(self.error(
                ContractErrorCode::LooksLikeDegrees,
                "every point fits inside ±180 m of XZ, i.e. WGS84 degrees in a metric frame (swapped lat/lon?)",
            ));
        }
        // Monotone stations: no zero-length segment may restart or reverse one.
        for (index, pair) in self.xyz_m.windows(2).enumerate() {
            let step = horizontal_distance(pair[0], pair[1]);
            if !step.is_finite() || step < MIN_SEGMENT_M {
                return Err(self.error(
                    ContractErrorCode::ZeroLengthSegment,
                    format!("segment {index} is {step:.6} m long"),
                ));
            }
        }
        if !self.station0_m.is_finite() || self.station0_m < 0.0 {
            return Err(self.error(
                ContractErrorCode::StationNotMonotone,
                format!(
                    "station0_m {} is not a finite non-negative station",
                    self.station0_m
                ),
            ));
        }
        // Width: missing is not zero.
        match self.width_m {
            Some(width) if !width.is_finite() => {
                return Err(self.error(ContractErrorCode::WidthNotFinite, format!("width {width}")));
            }
            Some(width) if width <= 0.0 => {
                return Err(self.error(
                    ContractErrorCode::WidthNotPositive,
                    format!("width {width} m; a missing width is null, not 0"),
                ));
            }
            _ => {}
        }
        // Access vs lanes: a pedestrian-only way has no vehicle lane to paint.
        if self.access.is_empty() {
            return Err(self.error(ContractErrorCode::LaneAccessMismatch, "no access list"));
        }
        let mut seen_access: BTreeSet<Access> = BTreeSet::new();
        for access in &self.access {
            if !seen_access.insert(*access) {
                return Err(self.error(
                    ContractErrorCode::LaneAccessMismatch,
                    format!("duplicate access {}", access.as_str()),
                ));
            }
        }
        let drive = self.access.contains(&Access::Drive);
        if !drive && (self.forward_lanes > 0 || self.backward_lanes > 0) {
            return Err(self.error(
                ContractErrorCode::LaneAccessMismatch,
                format!(
                    "walk-only section declares {} forward / {} backward lanes",
                    self.forward_lanes, self.backward_lanes
                ),
            ));
        }
        if drive && self.forward_lanes == 0 && self.backward_lanes == 0 {
            return Err(self.error(
                ContractErrorCode::LaneAccessMismatch,
                "driveable section declares no lane",
            ));
        }
        // `oneway=-1` reversal: lanes must agree with travel relative to points.
        // A walk-only way has no directed carriageway, so it is exempt.
        match self.oneway {
            _ if !drive => {}
            Oneway::Forward if self.backward_lanes > 0 => {
                return Err(self.error(
                    ContractErrorCode::OnewayLaneMismatch,
                    format!(
                        "oneway=forward but {} backward lane(s); a reversed way was re-tagged without swapping lanes",
                        self.backward_lanes
                    ),
                ));
            }
            Oneway::Backward if self.forward_lanes > 0 => {
                return Err(self.error(
                    ContractErrorCode::OnewayLaneMismatch,
                    format!(
                        "oneway=-1 (backward) but {} forward lane(s); travel runs to->from, lanes were not swapped",
                        self.forward_lanes
                    ),
                ));
            }
            Oneway::TwoWay if self.forward_lanes == 0 || self.backward_lanes == 0 => {
                return Err(self.error(
                    ContractErrorCode::OnewayLaneMismatch,
                    "two-way section needs lanes in both directions",
                ));
            }
            _ => {}
        }
        // Names.
        match self.name_id.as_deref() {
            None => {}
            Some(name_id) => match names.get(name_id) {
                None => {
                    return Err(self.error(
                        ContractErrorCode::UnknownReference,
                        format!("name {name_id} is not in the name table"),
                    ));
                }
                Some(entry) if entry.kind != NameKind::Street => {
                    return Err(self.error(
                        ContractErrorCode::UnknownReference,
                        format!("name {name_id} is a {:?}, not a street", entry.kind),
                    ));
                }
                Some(_) => {}
            },
        }
        // Ports: an endpoint outside the coverage polygon needs a boundary port,
        // otherwise an endpoint filter would silently delete the crossing.
        let first = self.xyz_m[0];
        let last = *self.xyz_m.last().expect("checked above");
        let first_inside = coverage.contains([first[0], first[2]]);
        let last_inside = coverage.contains([last[0], last[2]]);
        if !first_inside {
            match self.from.as_deref() {
                Some(port) if port.starts_with(BOUNDARY_PORT_PREFIX) => {}
                _ => {
                    return Err(self.error(
                        ContractErrorCode::PortOutsideCoverage,
                        format!(
                            "start {first:?} is outside coverage but port {:?} is not a `{BOUNDARY_PORT_PREFIX}` boundary id",
                            self.from
                        ),
                    ));
                }
            }
        }
        if !last_inside {
            match self.to.as_deref() {
                Some(port) if port.starts_with(BOUNDARY_PORT_PREFIX) => {}
                _ => {
                    return Err(self.error(
                        ContractErrorCode::PortOutsideCoverage,
                        format!(
                            "end {last:?} is outside coverage but port {:?} is not a `{BOUNDARY_PORT_PREFIX}` boundary id",
                            self.to
                        ),
                    ));
                }
            }
        }
        let interior_inside = self.xyz_m[1..self.xyz_m.len() - 1]
            .iter()
            .any(|point| coverage.contains([point[0], point[2]]));
        if !first_inside && !last_inside && interior_inside && !self.clipped {
            return Err(self.error(
                ContractErrorCode::ThroughWayLostByEndpointFilter,
                "both ends are outside coverage but the middle is inside: the way must be split at the polygon with `clipped: true`",
            ));
        }
        if self.clipped
            && !self
                .from
                .as_deref()
                .is_some_and(|port| port.starts_with(BOUNDARY_PORT_PREFIX))
            && !self
                .to
                .as_deref()
                .is_some_and(|port| port.starts_with(BOUNDARY_PORT_PREFIX))
        {
            return Err(self.error(
                ContractErrorCode::ClippedFlagWithoutBoundary,
                "`clipped: true` needs at least one boundary port",
            ));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Junctions
// ---------------------------------------------------------------------------

/// One section end feeding a junction.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Approach {
    pub id: String,
    pub section_id: String,
    /// Which end of `section_id` meets the junction.
    pub end: SectionEnd,
    /// Movement group the signal plan drives (e.g. `ns-through`).
    pub movement_group: String,
    /// Optional stop line, upstream of the junction port.
    #[serde(default)]
    pub stop_station_m: Option<f32>,
}

/// A permitted movement between two approaches of the same junction.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Turn {
    pub from: String,
    pub to: String,
}

/// A junction: approaches, permitted turns, footprint and stop lines.
///
/// Two decks crossing in XZ without a shared traversable node are *not* a
/// junction; joining them is rejected ([`ContractErrorCode::JunctionLevelMismatch`]).
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Junction {
    pub id: String,
    pub surface_id: String,
    pub layer: i32,
    pub approaches: Vec<Approach>,
    #[serde(default)]
    pub allowed_turns: Vec<Turn>,
    pub footprint_xz: Vec<[f32; 2]>,
}

impl Junction {
    fn error(&self, code: ContractErrorCode, detail: impl Into<String>) -> ContractError {
        ContractError::new(code, format!("junctions[{}]", self.id), detail)
    }
}

// ---------------------------------------------------------------------------
// Frontages
// ---------------------------------------------------------------------------

/// A buildable shop interval on one side of a walkable section.
///
/// `s0_m == s1_m` is legal and means "no shop on this interval"; a door sill is
/// measured on the same level as the deck under the bay.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Frontage {
    pub lot_id: String,
    pub section_id: String,
    pub side: Side,
    pub s0_m: f32,
    pub s1_m: f32,
    pub door_y_m: f32,
    /// Clear pedestrian path to keep in front of the bay.
    pub clear_zone_m: f32,
    /// Bilingual shop sign for this bay, if the lot is tenanted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sign_name_id: Option<String>,
}

impl Frontage {
    fn error(&self, code: ContractErrorCode, detail: impl Into<String>) -> ContractError {
        ContractError::new(
            code,
            format!("frontages[{}/{}]", self.section_id, self.lot_id),
            detail,
        )
    }

    /// Empty interval: a valid statement that no shop sits here.
    pub fn is_empty(&self) -> bool {
        (self.s1_m - self.s0_m).abs() <= STATION_EPS_M
    }
}

// ---------------------------------------------------------------------------
// Name runs
// ---------------------------------------------------------------------------

/// One labelled run of one street name over connected sections.
///
/// A run never merges disconnected streets that happen to share a spelling:
/// two carriageways of a divided road are two runs with one `name_id`.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct NameRun {
    pub name_id: String,
    pub section_ids: Vec<String>,
    /// `[[min_x, min_z], [max_x, max_z]]`.
    pub bounds_xz: [[f32; 2]; 2],
    /// Levels this run is drawn at.
    pub levels: Vec<i32>,
    pub priority: NamePriority,
}

impl NameRun {
    fn error(&self, code: ContractErrorCode, detail: impl Into<String>) -> ContractError {
        ContractError::new(code, format!("name_runs[{}]", self.name_id), detail)
    }
}

// ---------------------------------------------------------------------------
// Envelopes
// ---------------------------------------------------------------------------

/// A reserved 3D volume: road swept volume, walkway, plaza, landmark, tree pit,
/// door, crossing or signal visibility.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct WorldEnvelope {
    pub surface_id: String,
    pub polygon_xz: Vec<[f32; 2]>,
    pub y_min_m: f32,
    pub y_max_m: f32,
    pub purpose: EnvelopePurpose,
}

impl WorldEnvelope {
    fn error(&self, code: ContractErrorCode, detail: impl Into<String>) -> ContractError {
        ContractError::new(code, format!("envelopes[{}]", self.surface_id), detail)
    }
}

// ---------------------------------------------------------------------------
// Coverage
// ---------------------------------------------------------------------------

/// The baked polygon plus the raw ways that intersect it, recorded **before**
/// endpoint filtering so a dropped through-way can be detected.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Coverage {
    pub polygon_xz: Vec<[f32; 2]>,
    /// Every source way whose geometry intersects the polygon.  Each one must
    /// survive as at least one section.
    #[serde(default)]
    pub crossing_ways: Vec<String>,
}

impl Coverage {
    /// Ray-casting point test in XZ; edge hits count as inside.
    pub fn contains(&self, point: [f32; 2]) -> bool {
        let ring = &self.polygon_xz;
        if ring.len() < 3 {
            return false;
        }
        for index in 0..ring.len() {
            let a = ring[index];
            let b = ring[(index + 1) % ring.len()];
            if point_on_segment(point, a, b) {
                return true;
            }
        }
        let mut inside = false;
        let mut previous = ring[ring.len() - 1];
        for current in ring {
            let crosses = (current[1] > point[1]) != (previous[1] > point[1]);
            if crosses {
                let dx = previous[0] - current[0];
                let dy = previous[1] - current[1];
                let x = current[0] + dx * (point[1] - current[1]) / dy;
                if point[0] < x {
                    inside = !inside;
                }
            }
            previous = *current;
        }
        inside
    }
}

// ---------------------------------------------------------------------------
// Document
// ---------------------------------------------------------------------------

/// Schema v1 street document.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct StreetDocument {
    pub schema: u32,
    /// Short document kind, e.g. `cq_streets_v012_fixture`.
    pub doc: String,
    pub frame: String,
    pub source_manifest: String,
    /// Free-text note (fixture provenance, licence pointer, …).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub coverage: Coverage,
    pub names: Vec<NameEntry>,
    pub sections: Vec<Section>,
    #[serde(default)]
    pub junctions: Vec<Junction>,
    #[serde(default)]
    pub frontages: Vec<Frontage>,
    #[serde(default)]
    pub name_runs: Vec<NameRun>,
    #[serde(default)]
    pub envelopes: Vec<WorldEnvelope>,
    /// Tagged OSM pedestrian crossing nodes inside the AOI.
    ///
    /// The committed snapshot has no node elements, so this is empty and
    /// [`DataGap`] records why; an empty list is not "no crossings exist in the
    /// city", it is "this snapshot cannot show them".
    #[serde(default)]
    pub crossings: Vec<Crossing>,
    /// Data the bake could not produce, stated instead of invented.
    #[serde(default)]
    pub data_gaps: Vec<DataGap>,
}

/// One tagged OSM crossing node, snapped onto the section it crosses.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Crossing {
    /// OSM node id (`n…`).
    pub node_id: String,
    pub x_m: f32,
    pub z_m: f32,
    /// Section the node was snapped to.
    pub section_id: String,
    pub station_m: f32,
    /// `zebra`, `traffic_signals`, `unmarked`, …
    pub kind: String,
    /// Parent way (`w…`).
    pub way_id: String,
}

/// A fact the bake could not establish from its inputs.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct DataGap {
    pub id: String,
    /// `absent`, `untagged`, `outside_aoi`, …
    pub status: String,
    pub detail: String,
}

impl StreetDocument {
    /// Parse schema v1 JSON.
    pub fn parse(text: &str) -> ContractResult<Self> {
        serde_json::from_str(text).map_err(|error| {
            ContractError::new(ContractErrorCode::InvalidJson, "$", error.to_string())
        })
    }

    /// Parse and validate.
    pub fn parse_validated(text: &str) -> ContractResult<Self> {
        let document = Self::parse(text)?;
        document.validate()?;
        Ok(document)
    }

    /// The parsed, validated test-only fixture.
    pub fn fixture() -> ContractResult<Self> {
        Self::parse_validated(CQ_STREET_FIXTURE)
    }

    /// Binary-level fixture digest (SHA-256 of the committed bytes).
    pub fn fixture_sha256() -> String {
        let digest = ring::digest::digest(&ring::digest::SHA256, CQ_STREET_FIXTURE.as_bytes());
        digest
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    pub fn section(&self, id: &str) -> Option<&Section> {
        self.sections.iter().find(|section| section.id == id)
    }

    pub fn name(&self, id: &str) -> Option<&NameEntry> {
        self.names.iter().find(|name| name.id == id)
    }

    /// Structural validation of the whole document.  First failure wins, and the
    /// error names the path so a producer can act on it.
    pub fn validate(&self) -> ContractResult<()> {
        if self.schema != CQ_STREET_SCHEMA_VERSION {
            return Err(ContractError::new(
                ContractErrorCode::SchemaVersion,
                "schema",
                format!(
                    "schema {} is not supported (expected {CQ_STREET_SCHEMA_VERSION})",
                    self.schema
                ),
            ));
        }
        if self.frame != CQ_STREET_FRAME {
            return Err(ContractError::new(
                ContractErrorCode::Frame,
                "frame",
                format!("frame {:?} is not {CQ_STREET_FRAME}", self.frame),
            ));
        }
        if self.source_manifest.trim().is_empty() {
            return Err(ContractError::new(
                ContractErrorCode::SourceManifest,
                "source_manifest",
                "a bake without a manifest digest is not reproducible",
            ));
        }
        if self.coverage.polygon_xz.len() < 3 {
            return Err(ContractError::new(
                ContractErrorCode::DegeneratePolygon,
                "coverage.polygon_xz",
                "coverage needs at least three vertices",
            ));
        }
        if !self
            .coverage
            .polygon_xz
            .iter()
            .flatten()
            .all(|value| value.is_finite())
        {
            return Err(ContractError::new(
                ContractErrorCode::CoordinateNotFinite,
                "coverage.polygon_xz",
                "coverage vertex is not finite",
            ));
        }
        if polygon_area(&self.coverage.polygon_xz).abs() < 1.0 {
            return Err(ContractError::new(
                ContractErrorCode::DegeneratePolygon,
                "coverage.polygon_xz",
                "coverage has no usable area",
            ));
        }

        // Names.
        if self.names.is_empty() {
            return Err(ContractError::new(
                ContractErrorCode::EmptyDocument,
                "names",
                "a street document needs a name table",
            ));
        }
        let mut names: HashMap<&str, &NameEntry> = HashMap::new();
        for name in &self.names {
            let path = format!("names[{}]", name.id);
            if name.id.trim().is_empty() {
                return Err(ContractError::new(
                    ContractErrorCode::InvalidId,
                    "names",
                    "empty name id",
                ));
            }
            if names.insert(name.id.as_str(), name).is_some() {
                return Err(ContractError::new(
                    ContractErrorCode::DuplicateId,
                    &path,
                    "duplicate name id",
                ));
            }
            if name.zh.trim().is_empty() {
                return Err(ContractError::new(
                    ContractErrorCode::MissingNameText,
                    &path,
                    "no local spelling",
                ));
            }
            if name.source.trim().is_empty() {
                return Err(ContractError::new(
                    ContractErrorCode::MissingProvenance,
                    &path,
                    "no name provenance",
                ));
            }
            if name.kind == NameKind::Shop
                && name.en.as_deref().map(str::trim).unwrap_or("").is_empty()
            {
                return Err(ContractError::new(
                    ContractErrorCode::BilingualSign,
                    &path,
                    "a shop sign needs both scripts; do not invent a translation for a street",
                ));
            }
        }

        // Sections.
        if self.sections.is_empty() {
            return Err(ContractError::new(
                ContractErrorCode::EmptyDocument,
                "sections",
                "no street sections",
            ));
        }
        let mut sections: HashMap<&str, &Section> = HashMap::new();
        for section in &self.sections {
            if sections.insert(section.id.as_str(), section).is_some() {
                return Err(section.error(ContractErrorCode::DuplicateId, "duplicate section id"));
            }
            section.validate(&names, &self.coverage)?;
        }
        // Coverage inventory: every raw way that intersects the polygon must
        // survive as at least one section, even when neither of its ends is
        // inside.  Endpoint-membership filtering fails exactly here.
        let represented: BTreeSet<&str> = self
            .sections
            .iter()
            .map(|section| section.parent.as_str())
            .collect();
        for way in &self.coverage.crossing_ways {
            if !represented.contains(way.as_str()) {
                return Err(ContractError::new(
                    ContractErrorCode::ThroughWayLostByEndpointFilter,
                    format!("coverage.crossing_ways[{way}]"),
                    "this way intersects the coverage polygon but no section carries it (endpoint filtering?)",
                ));
            }
        }

        // A node id used by one section only is a dangle wearing a node's name.
        let mut node_uses: BTreeMap<&str, usize> = BTreeMap::new();
        for section in &self.sections {
            for port in [section.from.as_deref(), section.to.as_deref()]
                .into_iter()
                .flatten()
            {
                if !port.starts_with(BOUNDARY_PORT_PREFIX) {
                    *node_uses.entry(port).or_insert(0) += 1;
                }
            }
        }
        for (node, uses) in &node_uses {
            if *uses < 2 {
                return Err(ContractError::new(
                    ContractErrorCode::NodePortDangling,
                    format!("sections[*].ports[{node}]"),
                    "a node port used by one section is an interior dangle; use null",
                ));
            }
        }
        // Cumulative station survives clipping: same parent, touching ends.
        for section in &self.sections {
            let Some(to) = section.to.as_deref() else {
                continue;
            };
            for other in &self.sections {
                if other.parent != section.parent
                    || other.id == section.id
                    || other.from.as_deref() != Some(to)
                {
                    continue;
                }
                let expected = section.station0_m + section.length_m();
                if (other.station0_m - expected).abs() > STATION_EPS_M {
                    return Err(other.error(
                        ContractErrorCode::StationContinuity,
                        format!(
                            "resumes at {:.3} m but {} ends at {:.3} m; a clipped way must resume, not restart",
                            other.station0_m, section.id, expected
                        ),
                    ));
                }
            }
        }

        // Junctions: same level only, stop lines upstream, turns resolvable.
        let mut junction_surfaces: BTreeSet<&str> = BTreeSet::new();
        let mut junction_ids: BTreeSet<&str> = BTreeSet::new();
        for junction in &self.junctions {
            if !junction_ids.insert(junction.id.as_str()) {
                return Err(junction.error(ContractErrorCode::DuplicateId, "duplicate junction id"));
            }
            if !junction_surfaces.insert(junction.surface_id.as_str()) {
                return Err(junction.error(
                    ContractErrorCode::DuplicateId,
                    "two junctions share one surface id",
                ));
            }
            if junction.approaches.len() < 2 {
                return Err(junction.error(
                    ContractErrorCode::JunctionTooSmall,
                    "a junction needs at least two approaches",
                ));
            }
            if junction.footprint_xz.len() < 3
                || !junction
                    .footprint_xz
                    .iter()
                    .flatten()
                    .all(|value| value.is_finite())
                || polygon_area(&junction.footprint_xz).abs() < 0.25
            {
                return Err(junction.error(
                    ContractErrorCode::DegeneratePolygon,
                    "junction footprint needs a non-degenerate polygon",
                ));
            }
            let mut approach_ids: BTreeSet<&str> = BTreeSet::new();
            for approach in &junction.approaches {
                if !approach_ids.insert(approach.id.as_str()) {
                    return Err(junction.error(
                        ContractErrorCode::DuplicateId,
                        format!("duplicate approach id {}", approach.id),
                    ));
                }
                let path = format!("junctions[{}].approaches[{}]", junction.id, approach.id);
                let Some(section) = sections.get(approach.section_id.as_str()) else {
                    return Err(ContractError::new(
                        ContractErrorCode::UnknownReference,
                        path,
                        format!("section {} is not in the document", approach.section_id),
                    ));
                };
                if section.layer != junction.layer {
                    return Err(ContractError::new(
                        ContractErrorCode::JunctionLevelMismatch,
                        path,
                        format!(
                            "section {} is on layer {} but the junction is on layer {}; XZ crossing is not a turn",
                            section.id, section.layer, junction.layer
                        ),
                    ));
                }
                if let Some(stop) = approach.stop_station_m {
                    if !stop.is_finite() {
                        return Err(ContractError::new(
                            ContractErrorCode::StopLineNotUpstream,
                            path,
                            "stop station is not finite",
                        ));
                    }
                    let port = section.port_station(approach.end);
                    let upstream = match approach.end {
                        // Traffic approaches the port travelling forward.
                        SectionEnd::End => port - stop,
                        // Traffic approaches the port travelling backward.
                        SectionEnd::Start => stop - port,
                    };
                    if upstream < STOP_LINE_MIN_UPSTREAM_M {
                        return Err(ContractError::new(
                            ContractErrorCode::StopLineNotUpstream,
                            path,
                            format!(
                                "stop line {stop:.3} m is {upstream:.3} m from port {port:.3} m; it must sit upstream by at least {STOP_LINE_MIN_UPSTREAM_M} m"
                            ),
                        ));
                    }
                }
            }
            for turn in &junction.allowed_turns {
                if !approach_ids.contains(turn.from.as_str())
                    || !approach_ids.contains(turn.to.as_str())
                {
                    return Err(junction.error(
                        ContractErrorCode::TurnUnknownApproach,
                        format!(
                            "turn {} -> {} names an approach outside this junction",
                            turn.from, turn.to
                        ),
                    ));
                }
            }
        }

        // Frontages: on a walkable sidewalk of the same level, measured on the
        // deck; an empty interval is legal.
        for frontage in &self.frontages {
            let Some(section) = sections.get(frontage.section_id.as_str()) else {
                return Err(frontage.error(
                    ContractErrorCode::UnknownReference,
                    format!("section {} is not in the document", frontage.section_id),
                ));
            };
            if !section.access.contains(&Access::Walk) {
                return Err(frontage.error(
                    ContractErrorCode::FrontageNotWalkable,
                    format!("section {} has no walk access", section.id),
                ));
            }
            if !frontage.s0_m.is_finite() || !frontage.s1_m.is_finite() {
                return Err(frontage.error(
                    ContractErrorCode::FrontageInverted,
                    "interval is not finite",
                ));
            }
            if frontage.s1_m < frontage.s0_m - STATION_EPS_M {
                return Err(frontage.error(
                    ContractErrorCode::FrontageInverted,
                    format!("s1 {} is before s0 {}", frontage.s1_m, frontage.s0_m),
                ));
            }
            let length = section.length_m();
            if frontage.s0_m < -STATION_EPS_M
                || frontage.s1_m > length + STATION_EPS_M
                || frontage.s0_m > length + STATION_EPS_M
            {
                return Err(frontage.error(
                    ContractErrorCode::FrontageBeyondSection,
                    format!(
                        "interval {}..{} is outside 0..{length:.3} of {}",
                        frontage.s0_m, frontage.s1_m, section.id
                    ),
                ));
            }
            if frontage.is_empty() {
                continue;
            }
            if !frontage.clear_zone_m.is_finite() || frontage.clear_zone_m < FRONTAGE_CLEAR_MIN_M {
                return Err(frontage.error(
                    ContractErrorCode::FrontageClearTooNarrow,
                    format!(
                        "clear zone {} m is below the provisional {} m path",
                        frontage.clear_zone_m, FRONTAGE_CLEAR_MIN_M
                    ),
                ));
            }
            let a = section.sample(frontage.s0_m)?;
            let b = section.sample(frontage.s1_m)?;
            let (low, high) = (
                a.xyz[1].min(b.xyz[1]) - DOOR_Y_TOLERANCE_M,
                a.xyz[1].max(b.xyz[1]) + DOOR_Y_TOLERANCE_M,
            );
            if !frontage.door_y_m.is_finite() || !(low..=high).contains(&frontage.door_y_m) {
                return Err(frontage.error(
                    ContractErrorCode::FrontageLevelMismatch,
                    format!(
                        "door sill {} m is not within {low:.2}..={high:.2} m of the deck under the bay",
                        frontage.door_y_m
                    ),
                ));
            }
            if let Some(sign) = frontage.sign_name_id.as_deref() {
                match names.get(sign) {
                    Some(entry) if entry.kind == NameKind::Shop => {}
                    Some(entry) => {
                        return Err(frontage.error(
                            ContractErrorCode::BilingualSign,
                            format!("{sign} is a {:?}, not a shop sign", entry.kind),
                        ));
                    }
                    None => {
                        return Err(frontage.error(
                            ContractErrorCode::UnknownReference,
                            format!("sign {sign} is not in the name table"),
                        ));
                    }
                }
            }
        }

        // Name runs: one name, connected sections, declared levels, real bounds.
        for run in &self.name_runs {
            let path = format!("name_runs[{}]", run.name_id);
            let Some(entry) = names.get(run.name_id.as_str()) else {
                return Err(ContractError::new(
                    ContractErrorCode::UnknownReference,
                    &path,
                    "name is not in the name table",
                ));
            };
            if entry.kind != NameKind::Street {
                return Err(ContractError::new(
                    ContractErrorCode::UnknownReference,
                    &path,
                    "a run labels a street",
                ));
            }
            if run.section_ids.is_empty() {
                return Err(run.error(ContractErrorCode::NameRunNotConnected, "run has no section"));
            }
            if run.levels.is_empty() {
                return Err(run.error(
                    ContractErrorCode::NameRunLevelScope,
                    "run declares no level",
                ));
            }
            let mut run_sections: Vec<&Section> = Vec::new();
            for id in &run.section_ids {
                let Some(section) = sections.get(id.as_str()) else {
                    return Err(run.error(
                        ContractErrorCode::UnknownReference,
                        format!("section {id} is not in the document"),
                    ));
                };
                if section.name_id.as_deref() != Some(run.name_id.as_str()) {
                    return Err(run.error(
                        ContractErrorCode::NameRunUnnamedSection,
                        format!("section {id} is not tagged with this name"),
                    ));
                }
                if !run.levels.contains(&section.layer) {
                    return Err(run.error(
                        ContractErrorCode::NameRunLevelScope,
                        format!(
                            "section {id} is on layer {} but the run declares {:?}",
                            section.layer, run.levels
                        ),
                    ));
                }
                run_sections.push(section);
            }
            // Connectivity: the run must walk its own sections through ports.
            let mut reached: BTreeSet<&str> = BTreeSet::new();
            reached.insert(run_sections[0].id.as_str());
            loop {
                let mut grew = false;
                for section in &run_sections {
                    if reached.contains(section.id.as_str()) {
                        continue;
                    }
                    let touches = run_sections.iter().any(|other| {
                        reached.contains(other.id.as_str()) && (shares_port(section, other))
                    });
                    if touches {
                        reached.insert(section.id.as_str());
                        grew = true;
                    }
                }
                if !grew {
                    break;
                }
            }
            if reached.len() != run_sections.len() {
                return Err(run.error(
                    ContractErrorCode::NameRunNotConnected,
                    "sections of one run are not connected; the same spelling on two disconnected streets is two runs",
                ));
            }
            if run.bounds_xz[0][0] > run.bounds_xz[1][0]
                || run.bounds_xz[0][1] > run.bounds_xz[1][1]
            {
                return Err(run.error(
                    ContractErrorCode::NameRunBounds,
                    "bounds are not [[min_x, min_z], [max_x, max_z]]",
                ));
            }
            if !run
                .bounds_xz
                .iter()
                .flatten()
                .all(|value| value.is_finite())
            {
                return Err(run.error(ContractErrorCode::NameRunBounds, "bounds are not finite"));
            }
            for section in &run_sections {
                for point in &section.xyz_m {
                    if point[0] < run.bounds_xz[0][0] - STATION_EPS_M
                        || point[0] > run.bounds_xz[1][0] + STATION_EPS_M
                        || point[2] < run.bounds_xz[0][1] - STATION_EPS_M
                        || point[2] > run.bounds_xz[1][1] + STATION_EPS_M
                    {
                        return Err(run.error(
                            ContractErrorCode::NameRunBounds,
                            format!("bounds do not contain {:?} of {}", point, section.id),
                        ));
                    }
                }
            }
        }

        // Envelopes: 3D reservations, one per surface.
        let mut envelope_surfaces: BTreeSet<&str> = BTreeSet::new();
        for envelope in &self.envelopes {
            if !envelope_surfaces.insert(envelope.surface_id.as_str()) {
                return Err(envelope.error(
                    ContractErrorCode::DuplicateId,
                    "two envelopes share one surface id",
                ));
            }
            if envelope.polygon_xz.len() < 3
                || !envelope
                    .polygon_xz
                    .iter()
                    .flatten()
                    .all(|value| value.is_finite())
            {
                return Err(envelope.error(
                    ContractErrorCode::EnvelopeNotFinite,
                    "envelope polygon needs three finite vertices",
                ));
            }
            if polygon_area(&envelope.polygon_xz).abs() < 0.05 {
                return Err(envelope.error(
                    ContractErrorCode::EnvelopeDegenerate,
                    "envelope polygon has no usable area",
                ));
            }
            if !envelope.y_min_m.is_finite()
                || !envelope.y_max_m.is_finite()
                || envelope.y_max_m - envelope.y_min_m < 0.05
            {
                return Err(envelope.error(
                    ContractErrorCode::EnvelopeHeight,
                    format!(
                        "height band {}..{} is not usable",
                        envelope.y_min_m, envelope.y_max_m
                    ),
                ));
            }
        }

        // Crossings: a tagged node snapped onto a section in the AOI.
        let mut crossing_ids: BTreeSet<&str> = BTreeSet::new();
        for crossing in &self.crossings {
            let path = format!("crossings[{}]", crossing.node_id);
            if crossing.node_id.trim().is_empty() {
                return Err(ContractError::new(
                    ContractErrorCode::InvalidId,
                    "crossings",
                    "empty crossing node id",
                ));
            }
            if !crossing_ids.insert(crossing.node_id.as_str()) {
                return Err(ContractError::new(
                    ContractErrorCode::DuplicateId,
                    &path,
                    "two crossings share one node id",
                ));
            }
            if !crossing.x_m.is_finite()
                || !crossing.z_m.is_finite()
                || !crossing.station_m.is_finite()
            {
                return Err(ContractError::new(
                    ContractErrorCode::CoordinateNotFinite,
                    &path,
                    "crossing position is not finite",
                ));
            }
            let Some(section) = self.section(&crossing.section_id) else {
                return Err(ContractError::new(
                    ContractErrorCode::UnknownReference,
                    &path,
                    "crossing names no section",
                ));
            };
            let start = section.station0_m;
            let end = start + section.length_m();
            if crossing.station_m < start - 0.01 || crossing.station_m > end + 0.01 {
                return Err(ContractError::new(
                    ContractErrorCode::StationOutOfRange,
                    &path,
                    "crossing station is off its section",
                ));
            }
            if !self
                .coverage
                .contains([crossing.x_m, crossing.z_m])
            {
                return Err(ContractError::new(
                    ContractErrorCode::PortOutsideCoverage,
                    &path,
                    "crossing lies outside the AOI",
                ));
            }
        }

        // Data gaps: stated facts, never a place to hide crossings.
        let mut gap_ids: BTreeSet<&str> = BTreeSet::new();
        for gap in &self.data_gaps {
            let path = format!("data_gaps[{}]", gap.id);
            if gap.id.trim().is_empty() {
                return Err(ContractError::new(
                    ContractErrorCode::InvalidId,
                    "data_gaps",
                    "empty data gap id",
                ));
            }
            if !gap_ids.insert(gap.id.as_str()) {
                return Err(ContractError::new(
                    ContractErrorCode::DuplicateId,
                    &path,
                    "two data gaps share one id",
                ));
            }
            if gap.status.trim().is_empty() || gap.detail.trim().is_empty() {
                return Err(ContractError::new(
                    ContractErrorCode::InvalidValue,
                    &path,
                    "a data gap needs a status and a detail",
                ));
            }            if gap.id == "osm_crossing_nodes" && !self.crossings.is_empty() {
                return Err(ContractError::new(
                    ContractErrorCode::InvalidValue,
                    &path,
                    "the crossing gap is declared but crossings exist",
                ));
            }
        }

        Ok(())
    }
    pub fn bake(&self) -> String {
        let mut document = self.clone();
        document.canonicalize();
        let mut text = serde_json::to_string_pretty(&document).expect("schema v1 serializes");
        text.push('\n');
        text
    }

    /// In-place canonical ordering.  Geometry point order is preserved: it is
    /// direction, not clutter.
    pub fn canonicalize(&mut self) {
        self.coverage.polygon_xz = canonical_ring(&self.coverage.polygon_xz);
        self.coverage.crossing_ways.sort();
        self.coverage.crossing_ways.dedup();
        self.names.sort_by(|a, b| a.id.cmp(&b.id));
        for section in &mut self.sections {
            section.access.sort();
            section.xyz_m = section
                .xyz_m
                .iter()
                .map(|point| [q3(point[0]), q3(point[1]), q3(point[2])])
                .collect();
            section.station0_m = q3(section.station0_m);
            section.width_m = section.width_m.map(q3);
        }
        self.sections.sort_by(|a, b| a.id.cmp(&b.id));
        for junction in &mut self.junctions {
            junction.footprint_xz = canonical_ring(&junction.footprint_xz);
            junction.approaches.sort_by(|a, b| a.id.cmp(&b.id));
            for approach in &mut junction.approaches {
                approach.stop_station_m = approach.stop_station_m.map(q3);
            }
            junction.allowed_turns.sort_by(|a, b| {
                (a.from.as_str(), a.to.as_str()).cmp(&(b.from.as_str(), b.to.as_str()))
            });
            junction.allowed_turns.dedup();
        }
        self.junctions.sort_by(|a, b| a.id.cmp(&b.id));
        for frontage in &mut self.frontages {
            frontage.s0_m = q3(frontage.s0_m);
            frontage.s1_m = q3(frontage.s1_m);
            frontage.door_y_m = q3(frontage.door_y_m);
            frontage.clear_zone_m = q3(frontage.clear_zone_m);
        }
        self.frontages.sort_by(|a, b| {
            a.section_id
                .cmp(&b.section_id)
                .then(a.s0_m.total_cmp(&b.s0_m))
                .then(a.lot_id.cmp(&b.lot_id))
        });
        for run in &mut self.name_runs {
            run.section_ids.sort();
            run.section_ids.dedup();
            run.levels.sort();
            run.levels.dedup();
            run.bounds_xz = [
                [q3(run.bounds_xz[0][0]), q3(run.bounds_xz[0][1])],
                [q3(run.bounds_xz[1][0]), q3(run.bounds_xz[1][1])],
            ];
        }
        self.name_runs.sort_by(|a, b| {
            (
                a.name_id.as_str(),
                a.section_ids.first().map(String::as_str),
            )
                .cmp(&(
                    b.name_id.as_str(),
                    b.section_ids.first().map(String::as_str),
                ))
        });
        for envelope in &mut self.envelopes {
            envelope.polygon_xz = canonical_ring(&envelope.polygon_xz);
            envelope.y_min_m = q3(envelope.y_min_m);
            envelope.y_max_m = q3(envelope.y_max_m);
        }
        self.envelopes.sort_by(|a, b| {
            (a.purpose, a.surface_id.as_str()).cmp(&(b.purpose, b.surface_id.as_str()))
        });
        for crossing in &mut self.crossings {
            crossing.x_m = q3(crossing.x_m);
            crossing.z_m = q3(crossing.z_m);
            crossing.station_m = q3(crossing.station_m);
        }
        self.crossings
            .sort_by(|a, b| a.node_id.cmp(&b.node_id));
        self.data_gaps.sort_by(|a, b| a.id.cmp(&b.id));
    }
}

// ---------------------------------------------------------------------------
// Schema digest
// ---------------------------------------------------------------------------

/// Declared field inventory of schema v1.  [`schema_digest`] hashes exactly this
/// list, and a test keeps it equal to what serde actually emits.
const SCHEMA_V1_FIELDS: &[(&str, &[&str])] = &[
    (
        "StreetDocument",
        &[
            "schema",
            "doc",
            "frame",
            "source_manifest",
            "note",
            "coverage",
            "names",
            "sections",
            "junctions",
            "frontages",
            "name_runs",
            "envelopes",
            "crossings",
            "data_gaps",
        ],
    ),
    ("Coverage", &["polygon_xz", "crossing_ways"]),
    (
        "Crossing",
        &[
            "node_id",
            "x_m",
            "z_m",
            "section_id",
            "station_m",
            "kind",
            "way_id",
        ],
    ),
    ("DataGap", &["id", "status", "detail"]),
    ("NameEntry", &["id", "zh", "en", "source", "kind"]),
    (
        "Section",
        &[
            "id",
            "parent",
            "from",
            "to",
            "surface_id",
            "layer",
            "access",
            "xyz_m",
            "station0_m",
            "width_m",
            "width_source",
            "material",
            "forward_lanes",
            "backward_lanes",
            "oneway",
            "name_id",
            "clipped",
        ],
    ),
    (
        "SectionSample",
        &[
            "section_id",
            "station_m",
            "xyz",
            "tangent",
            "side",
            "normal",
            "surface_id",
        ],
    ),
    (
        "Junction",
        &[
            "id",
            "surface_id",
            "layer",
            "approaches",
            "allowed_turns",
            "footprint_xz",
        ],
    ),
    (
        "Approach",
        &[
            "id",
            "section_id",
            "end",
            "movement_group",
            "stop_station_m",
        ],
    ),
    ("Turn", &["from", "to"]),
    (
        "Frontage",
        &[
            "lot_id",
            "section_id",
            "side",
            "s0_m",
            "s1_m",
            "door_y_m",
            "clear_zone_m",
            "sign_name_id",
        ],
    ),
    (
        "NameRun",
        &["name_id", "section_ids", "bounds_xz", "levels", "priority"],
    ),
    (
        "WorldEnvelope",
        &["surface_id", "polygon_xz", "y_min_m", "y_max_m", "purpose"],
    ),
];

/// Digest of the schema v1 field inventory, for branch handoffs: a wave-1
/// worker that sees a different digest is on a different contract.
pub fn schema_digest() -> String {
    let mut text = format!("cq_street_contract/v{CQ_STREET_SCHEMA_VERSION}/{CQ_STREET_FRAME}");
    for (type_name, fields) in SCHEMA_V1_FIELDS {
        text.push('\n');
        text.push_str(type_name);
        text.push(':');
        text.push_str(&fields.join(","));
    }
    format!("{:016x}", fnv1a64(text.as_bytes()))
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn q3(value: f32) -> f32 {
    let quantized = (value * 1000.0).round() / 1000.0;
    if quantized == 0.0 { 0.0 } else { quantized }
}

fn horizontal_distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((b[0] - a[0]).powi(2) + (b[2] - a[2]).powi(2)).sqrt()
}

/// Index of the authored segment a station falls in, using the same walk as
/// [`Section::sample`] so a grade read here and a tyre read there agree.
fn cuts_index(stations: &[f32], station_m: f32) -> Option<usize> {
    if stations.len() < 2 {
        return None;
    }
    let station = station_m.clamp(stations[0], stations[stations.len() - 1]);
    let mut index = 0usize;
    while index + 2 < stations.len() && station > stations[index + 1] {
        index += 1;
    }
    Some(index)
}

fn length3(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn normalized3(v: [f32; 3]) -> [f32; 3] {
    let length = length3(v);
    if length <= 1e-9 {
        [0.0, 0.0, 0.0]
    } else {
        [v[0] / length, v[1] / length, v[2] / length]
    }
}

fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn polygon_area(ring: &[[f32; 2]]) -> f32 {
    let mut area = 0.0f32;
    for index in 0..ring.len() {
        let a = ring[index];
        let b = ring[(index + 1) % ring.len()];
        area += a[0] * b[1] - b[0] * a[1];
    }
    area * 0.5
}

fn point_on_segment(point: [f32; 2], a: [f32; 2], b: [f32; 2]) -> bool {
    let cross = (b[0] - a[0]) * (point[1] - a[1]) - (b[1] - a[1]) * (point[0] - a[0]);
    if cross.abs() > 1e-3 {
        return false;
    }
    let dot = (point[0] - a[0]) * (b[0] - a[0]) + (point[1] - a[1]) * (b[1] - a[1]);
    dot >= -1e-3 && dot <= (b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + 1e-3
}

/// Rotate a closed ring to start at its lexicographically smallest vertex.
/// Winding is preserved, so the polygon keeps its meaning.
fn canonical_ring(ring: &[[f32; 2]]) -> Vec<[f32; 2]> {
    if ring.len() < 2 {
        return ring.to_vec();
    }
    let start = ring
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            (a[0], a[1])
                .partial_cmp(&(b[0], b[1]))
                .expect("finite ring")
        })
        .map(|(index, _)| index)
        .unwrap_or(0);
    let mut rotated = Vec::with_capacity(ring.len());
    for offset in 0..ring.len() {
        let point = ring[(start + offset) % ring.len()];
        rotated.push([q3(point[0]), q3(point[1])]);
    }
    rotated
}

fn shares_port(a: &Section, b: &Section) -> bool {
    let left = [a.from.as_deref(), a.to.as_deref()];
    let right = [b.from.as_deref(), b.to.as_deref()];
    left.iter().flatten().any(|port| {
        !port.starts_with(BOUNDARY_PORT_PREFIX) && right.iter().flatten().any(|other| other == port)
    })
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

// ---------------------------------------------------------------------------
// Tests — the fixture acceptance from roadmap §3
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> StreetDocument {
        StreetDocument::fixture().expect("the v0.2.12 contract fixture must validate")
    }

    fn expect_code(result: ContractResult<()>, code: ContractErrorCode) -> ContractError {
        match result {
            Ok(()) => panic!("expected {code:?}, but the document validated"),
            Err(error) => {
                assert_eq!(error.code, code, "wrong rejection: {error}");
                error
            }
        }
    }

    /// Do two centreline polylines cross in XZ?  A crossing without a shared
    /// node is exactly what must *not* become a turn.
    fn xz_crossing(a: &Section, b: &Section) -> bool {
        let segments = |section: &Section| {
            section
                .xyz_m
                .windows(2)
                .map(|pair| ([pair[0][0], pair[0][2]], [pair[1][0], pair[1][2]]))
                .collect::<Vec<_>>()
        };
        let cross = |p: [f32; 2], q: [f32; 2], r: [f32; 2]| {
            (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
        };
        segments(a).iter().any(|(p, q)| {
            segments(b).iter().any(|(r, s)| {
                cross(*r, *s, *p) * cross(*r, *s, *q) < 0.0
                    && cross(*p, *q, *r) * cross(*p, *q, *s) < 0.0
            })
        })
    }

    #[test]
    fn fixture_is_schema_v1_and_covers_every_acceptance_case() {
        let document = fixture();
        assert_eq!(document.schema, CQ_STREET_SCHEMA_VERSION);
        assert_eq!(document.frame, CQ_STREET_FRAME);
        // Curved road across a 128 m chunk seam: one parent, station continues.
        let seam = document
            .sections
            .iter()
            .filter(|section| section.parent == "cz:w:minzu")
            .collect::<Vec<_>>();
        assert_eq!(seam.len(), 2, "the curved road is clipped at the seam");
        assert!(
            seam.iter()
                .any(|section| section.xyz_m.iter().any(|point| point[0] == 384.0))
        );
        let mut ordered = seam.clone();
        ordered.sort_by(|a, b| a.station0_m.total_cmp(&b.station0_m));
        assert!(
            (ordered[1].station0_m - (ordered[0].station0_m + ordered[0].length_m())).abs()
                <= STATION_EPS_M,
            "station must resume across the seam"
        );
        // T-junction on a grade.
        let junction = document
            .junctions
            .iter()
            .find(|junction| junction.id == "cz:j:zhonghua")
            .expect("T-junction");
        assert_eq!(junction.approaches.len(), 3);
        assert!(
            junction
                .approaches
                .iter()
                .any(|approach| approach.stop_station_m.is_some())
        );
        // Parallel carriageway: two runs, one name.
        let divided = document
            .name_runs
            .iter()
            .filter(|run| run.name_id == "n:zourong")
            .count();
        assert_eq!(divided, 2, "a divided road is two runs of one name");
        // Pedestrian-only plaza edge and its plaza envelope.
        let plaza_edge = document.section("cz:plaza:edge").expect("plaza edge");
        assert_eq!(plaza_edge.access, vec![Access::Walk]);
        assert_eq!(plaza_edge.forward_lanes + plaza_edge.backward_lanes, 0);
        assert!(
            document
                .envelopes
                .iter()
                .any(|envelope| envelope.purpose == EnvelopePurpose::Plaza)
        );
        // Overpass above a differently named street, no junction between them.
        let deck = document.section("cz:cangbai:deck").expect("overpass deck");
        assert_eq!(deck.layer, 3);
        assert_ne!(
            deck.name_id,
            document.section("cz:minzu:seg2").unwrap().name_id
        );
        let under = document
            .section("cz:minzu:seg2")
            .expect("street under the deck");
        assert!(
            xz_crossing(deck, under),
            "the fixture must actually stack the deck over the street"
        );
        let clearance = (deck.xyz_m[1][1] - under.xyz_m[1][1]).abs();
        assert!(
            clearance > 5.0,
            "deck clearance {clearance} m is not a real overpass"
        );
        for junction in &document.junctions {
            let touches_deck = junction
                .approaches
                .iter()
                .any(|approach| approach.section_id == deck.id);
            assert!(
                !touches_deck,
                "the overpass must not be joined to the surface street"
            );
        }
        // Unnamed alley is valid and inherits nothing.
        let alley = document.section("cz:alley:unnamed").expect("alley");
        assert!(alley.name_id.is_none());
        assert!(alley.width_m.is_none(), "a missing width is not 0 m");
        // Bilingual storefront.
        let fronts = document
            .frontages
            .iter()
            .filter(|frontage| frontage.sign_name_id.is_some())
            .collect::<Vec<_>>();
        assert_eq!(fronts.len(), 1);
        let sign = document
            .name(fronts[0].sign_name_id.as_deref().unwrap())
            .unwrap();
        assert_eq!(sign.kind, NameKind::Shop);
        assert!(sign.zh.chars().any(|c| c as u32 > 0x2e80));
        assert!(sign.en.as_deref().unwrap().contains(' '));
    }

    #[test]
    fn fixture_round_trips_through_the_canonical_bake() {
        let document = fixture();
        let baked = document.bake();
        let reparsed = StreetDocument::parse_validated(&baked).expect("bake is schema v1");
        assert_eq!(baked, reparsed.bake(), "bake must be a fixed point");
        let raw = StreetDocument::parse(CQ_STREET_FIXTURE).unwrap();
        assert_eq!(raw.bake(), baked, "raw fixture and baked form agree");
        // Round-trip through serde JSON, not just our parser.
        let value: serde_json::Value = serde_json::from_str(&baked).unwrap();
        let again: StreetDocument = serde_json::from_value(value).unwrap();
        assert_eq!(again.bake(), baked);
    }

    #[test]
    fn bake_is_byte_identical_under_permuted_input_order() {
        let document = fixture();
        let baseline = document.bake();
        let mut permuted = document.clone();
        permuted.names.reverse();
        permuted.sections.reverse();
        permuted.junctions.reverse();
        permuted.frontages.reverse();
        permuted.name_runs.reverse();
        permuted.envelopes.reverse();
        permuted.coverage.crossing_ways.reverse();
        for section in &mut permuted.sections {
            section.access.reverse();
        }
        for junction in &mut permuted.junctions {
            junction.approaches.reverse();
            junction.allowed_turns.reverse();
        }
        for run in &mut permuted.name_runs {
            run.section_ids.reverse();
            run.levels.reverse();
        }
        // A producer may also start a coverage ring at a different vertex.
        if let Some((first, rest)) = permuted.coverage.polygon_xz.split_first() {
            let mut rotated = rest.to_vec();
            rotated.push(*first);
            permuted.coverage.polygon_xz = rotated;
        }
        permuted
            .validate()
            .expect("permutation is still a valid document");
        assert_eq!(permuted.bake(), baseline, "bake is order independent");
        // And it is stable across repeated bakes.
        assert_eq!(document.bake(), baseline);
    }

    #[test]
    fn swapped_lat_lon_is_rejected() {
        let document = fixture();
        let mut swapped = document.clone();
        let section = swapped
            .sections
            .iter_mut()
            .find(|section| section.id == "cz:zh:side")
            .unwrap();
        for point in &mut section.xyz_m {
            // A projection bug that swaps axes puts latitude in x and longitude in z.
            *point = [29.559, point[1], 106.577];
        }
        let error = expect_code(swapped.validate(), ContractErrorCode::LooksLikeDegrees);
        assert!(error.detail.contains("degrees"), "{error}");

        // Longitude in x, latitude in z: still degrees, still rejected.
        let mut unprojected = document.clone();
        let section = unprojected
            .sections
            .iter_mut()
            .find(|section| section.id == "cz:alley:unnamed")
            .unwrap();
        for point in &mut section.xyz_m {
            *point = [106.577, point[1], 29.559];
        }
        let error = expect_code(unprojected.validate(), ContractErrorCode::LooksLikeDegrees);
        assert!(error.detail.contains("swapped lat/lon"), "{error}");

        // A metre value outside the authored world is not a coordinate either.
        let mut faraway = document.clone();
        faraway.sections[0].xyz_m[0] = [10_000.0, 210.0, 300.0];
        expect_code(faraway.validate(), ContractErrorCode::CoordinateOutOfWorld);
    }

    #[test]
    fn overpass_joined_at_xz_is_rejected() {
        let document = fixture();
        let deck = document.section("cz:cangbai:deck").unwrap().clone();
        let street = document.section("cz:zh:main-n").unwrap().clone();
        assert_ne!(deck.layer, street.layer, "the fixture separates the decks");
        let mut joined = document.clone();
        let junction = joined
            .junctions
            .iter_mut()
            .find(|junction| junction.id == "cz:j:zhonghua")
            .unwrap();
        junction.approaches.push(Approach {
            id: "a:cangbai-deck".into(),
            section_id: deck.id.clone(),
            end: SectionEnd::End,
            movement_group: "upper-deck".into(),
            stop_station_m: None,
        });
        let error = expect_code(joined.validate(), ContractErrorCode::JunctionLevelMismatch);
        assert!(
            error.detail.contains("XZ crossing is not a turn"),
            "{error}"
        );
    }

    #[test]
    fn negative_oneway_reversal_is_rejected() {
        let document = fixture();
        // A correct `oneway=-1` run travels to -> from and paints accordingly.
        let through = document.section("cz:jialing:through").unwrap();
        assert_eq!(through.oneway, Oneway::Backward);
        let (start, end) = through.travel_ends();
        assert_eq!(start, *through.xyz_m.last().unwrap());
        assert_eq!(end, through.xyz_m[0]);

        // A bake that reverses the point order to "normalize" `oneway=-1` and
        // re-tags the section forward without swapping the lane counts would
        // route traffic against the tag; it is rejected instead.
        let mut reversed = document.clone();
        let section = reversed
            .sections
            .iter_mut()
            .find(|section| section.id == "cz:jialing:through")
            .unwrap();
        section.xyz_m.reverse();
        section.oneway = Oneway::Forward;
        let error = expect_code(reversed.validate(), ContractErrorCode::OnewayLaneMismatch);
        assert!(error.detail.contains("backward lane"), "{error}");

        // Nor may a two-way street be silently narrowed by the same mistake.
        let mut narrowed = document.clone();
        let section = narrowed
            .sections
            .iter_mut()
            .find(|section| section.id == "cz:zh:main-s")
            .unwrap();
        section.oneway = Oneway::Backward;
        let error = expect_code(narrowed.validate(), ContractErrorCode::OnewayLaneMismatch);
        assert!(error.detail.contains("oneway=-1"), "{error}");
    }

    #[test]
    fn through_way_lost_by_endpoint_filtering_is_rejected() {
        let document = fixture();
        let through = document.section("cz:jialing:through").unwrap();
        assert!(through.clipped);
        assert!(
            through
                .from
                .as_deref()
                .unwrap()
                .starts_with(BOUNDARY_PORT_PREFIX)
        );

        // Endpoint filtering keeps the way but labels its outdoor ends as nodes.
        let mut node_ports = document.clone();
        let section = node_ports
            .sections
            .iter_mut()
            .find(|section| section.id == "cz:jialing:through")
            .unwrap();
        section.from = Some("n:jialing:west".into());
        section.to = Some("n:jialing:east".into());
        expect_code(
            node_ports.validate(),
            ContractErrorCode::PortOutsideCoverage,
        );

        // The whole section dropped by the filter: the inventory still lists it.
        let mut dropped = document.clone();
        dropped
            .sections
            .retain(|section| section.id != "cz:jialing:through");
        dropped.name_runs.retain(|run| run.name_id != "n:jialing");
        let error = expect_code(
            dropped.validate(),
            ContractErrorCode::ThroughWayLostByEndpointFilter,
        );
        assert!(error.path.contains("cz:w:jialing"), "{error}");

        // And a kept crossing that forgets it was split at the polygon.
        let mut unflagged = document.clone();
        let section = unflagged
            .sections
            .iter_mut()
            .find(|section| section.id == "cz:jialing:through")
            .unwrap();
        section.clipped = false;
        expect_code(
            unflagged.validate(),
            ContractErrorCode::ThroughWayLostByEndpointFilter,
        );

        // Conversely, an interior run may not claim a boundary port it never had.
        let mut interior = document.clone();
        let section = interior
            .sections
            .iter_mut()
            .find(|section| section.id == "cz:minzu:seg1")
            .unwrap();
        section.clipped = true;
        expect_code(
            interior.validate(),
            ContractErrorCode::ClippedFlagWithoutBoundary,
        );
    }

    #[test]
    fn consumer_invariants_hold_on_the_fixture() {
        let document = fixture();
        // Monotone stations and non-zero tangents on every section.
        for section in &document.sections {
            let stations = section.stations();
            for pair in stations.windows(2) {
                assert!(pair[1] > pair[0], "{} stations must increase", section.id);
                assert!(
                    pair[1] - pair[0] >= MIN_SEGMENT_M,
                    "{} has a zero-length segment",
                    section.id
                );
            }
            let sample = section
                .sample(section.port_station(SectionEnd::End))
                .unwrap();
            assert!((length3(sample.tangent) - 1.0).abs() < 1e-4);
            assert!(length3(sample.side) > 0.5);
            assert!(length3(sample.normal) > 0.5);
            assert!(sample.xyz.iter().all(|value| value.is_finite()));
        }
        // Stop lines are upstream of their junction port.
        for junction in &document.junctions {
            for approach in &junction.approaches {
                let Some(stop) = approach.stop_station_m else {
                    continue;
                };
                let section = document.section(&approach.section_id).unwrap();
                let port = section.port_station(approach.end);
                let upstream = match approach.end {
                    SectionEnd::End => port - stop,
                    SectionEnd::Start => stop - port,
                };
                assert!(upstream >= STOP_LINE_MIN_UPSTREAM_M, "{}", approach.id);
            }
        }
        // An empty frontage interval is a legal "no shop here".
        let empty = document
            .frontages
            .iter()
            .find(|frontage| frontage.is_empty())
            .expect("the fixture keeps an empty interval");
        assert_eq!(empty.s0_m, empty.s1_m);

        // Finite widths: NaN and 0 m are rejected, a missing width is accepted.
        let mut zero = document.clone();
        zero.sections
            .iter_mut()
            .find(|section| section.id == "cz:alley:unnamed")
            .unwrap()
            .width_m = Some(0.0);
        expect_code(zero.validate(), ContractErrorCode::WidthNotPositive);
        let mut nan = document.clone();
        nan.sections[0].width_m = Some(f32::NAN);
        expect_code(nan.validate(), ContractErrorCode::WidthNotFinite);

        // Same spelling on two disconnected streets is two runs, not one.
        let mut merged = document.clone();
        let nb = merged
            .name_runs
            .iter()
            .position(|run| run.name_id == "n:zourong")
            .unwrap();
        let mut merged_run = merged.name_runs[nb].clone();
        let other = merged
            .name_runs
            .iter()
            .filter(|run| run.name_id == "n:zourong")
            .find(|run| run.section_ids[0] != merged_run.section_ids[0])
            .unwrap()
            .clone();
        merged_run.section_ids.extend(other.section_ids);
        merged.name_runs.retain(|run| run.name_id != "n:zourong");
        merged.name_runs.push(merged_run.clone());
        expect_code(merged.validate(), ContractErrorCode::NameRunNotConnected);

        // An unnamed alley may not be swallowed by a neighbouring name run.
        let mut inherited = document.clone();
        inherited.name_runs[0]
            .section_ids
            .push("cz:alley:unnamed".into());
        expect_code(
            inherited.validate(),
            ContractErrorCode::NameRunUnnamedSection,
        );

        // A stop line downstream of the crossing is rejected.
        let mut late = document.clone();
        let junction = late
            .junctions
            .iter_mut()
            .find(|junction| junction.id == "cz:j:zhonghua")
            .unwrap();
        let approach = junction
            .approaches
            .iter_mut()
            .find(|approach| approach.stop_station_m.is_some())
            .unwrap();
        approach.stop_station_m = Some(approach.stop_station_m.unwrap() + 20.0);
        expect_code(late.validate(), ContractErrorCode::StopLineNotUpstream);
    }

    #[test]
    fn schema_digest_matches_the_serialized_field_inventory() {
        let document = fixture();
        let sample = document
            .section("cz:minzu:seg1")
            .unwrap()
            .sample(0.0)
            .unwrap();
        let values: Vec<(&str, serde_json::Value)> = vec![
            ("StreetDocument", serde_json::to_value(&document).unwrap()),
            (
                "Coverage",
                serde_json::to_value(&document.coverage).unwrap(),
            ),
            (
                "NameEntry",
                serde_json::to_value(&document.names[0]).unwrap(),
            ),
            (
                "Section",
                serde_json::to_value(&document.sections[0]).unwrap(),
            ),
            ("SectionSample", serde_json::to_value(&sample).unwrap()),
            (
                "Junction",
                serde_json::to_value(&document.junctions[0]).unwrap(),
            ),
            (
                "Approach",
                serde_json::to_value(&document.junctions[0].approaches[0]).unwrap(),
            ),
            (
                "Turn",
                serde_json::to_value(&document.junctions[0].allowed_turns[0]).unwrap(),
            ),
            (
                "Frontage",
                serde_json::to_value(&document.frontages[0]).unwrap(),
            ),
            (
                "NameRun",
                serde_json::to_value(&document.name_runs[0]).unwrap(),
            ),
            (
                "WorldEnvelope",
                serde_json::to_value(&document.envelopes[0]).unwrap(),
            ),
            (
                "Crossing",
                serde_json::to_value(Crossing {
                    node_id: "n1".to_string(),
                    x_m: 0.0,
                    z_m: 0.0,
                    section_id: document.sections[0].id.clone(),
                    station_m: 0.0,
                    kind: "zebra".to_string(),
                    way_id: "w1".to_string(),
                })
                .unwrap(),
            ),
            (
                "DataGap",
                serde_json::to_value(DataGap {
                    id: "osm_crossing_nodes".to_string(),
                    status: "absent".to_string(),
                    detail: "no node elements".to_string(),
                })
                .unwrap(),
            ),
        ];
        for (type_name, value) in values {
            let mut actual = value
                .as_object()
                .expect("schema types serialize as objects")
                .keys()
                .cloned()
                .collect::<Vec<_>>();
            actual.sort();
            let declared = SCHEMA_V1_FIELDS
                .iter()
                .find(|(name, _)| *name == type_name)
                .map(|(_, fields)| {
                    let mut fields = fields
                        .iter()
                        .map(|field| field.to_string())
                        .collect::<Vec<_>>();
                    fields.sort();
                    fields
                })
                .unwrap_or_else(|| panic!("{type_name} is missing from SCHEMA_V1_FIELDS"));
            assert_eq!(actual, declared, "{type_name} field inventory drifted");
        }
        assert_eq!(schema_digest().len(), 16);
        assert_eq!(
            schema_digest(),
            "d8a6be0c6cdd0f43",
            "schema v1 field inventory changed: the crossing and data-gap fields are additive \
             (serde defaults), so a v1 document without them still parses; bump the schema \
             version before changing a required field"
        );
        assert_eq!(
            StreetDocument::fixture_sha256(),
            "73ce92f334c15c7984edcb81fd1e6fd38ef5f1db28fde9161b6779e0bbfddcb3",
            "the shared fixture changed: version it, notify wave-1 branches and regenerate once"
        );
        assert_eq!(StreetDocument::fixture_sha256().len(), 64);
    }
}
