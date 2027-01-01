//! v0.2.12 W1/T — lane paint, pedestrian crossings and signal control.
//!
//! Roadmap §5 gives this lane the markings and the lights.  The module reads the
//! *same* schema v1 street document as mesh, support and sensors
//! ([`super::cq_street_contract`]) and never invents geometry of its own:
//!
//! * Paint is generated in road coordinates from [`Section::sample`], the single
//!   station query, so a stripe sits on the deck the mesh builds.  Each stroke is
//!   lifted by [`PaintDesignValues::deck_lift_m`] above that sample and carries a
//!   per-batch depth-bias hint; there is no ray cast from the sky and no second
//!   deck guess.
//! * Dashboard pattern lengths are anchored at the *parent* station
//!   ([`Section::station0_m`]), so a dash continues across a chunk split instead
//!   of restarting at the new section.
//! * Lane paint follows the legal travel direction (`oneway=-1` included), and a
//!   turn arrow exists only where the reviewed manifest tags one *and* the
//!   junction's `allowed_turns` support it.
//! * One [`SignalPlan`] per controlled, same-level node.  Approach groups and the
//!   conflict matrix are computed deterministically from the approaches' entry
//!   bearings; the default plan is two-phase (A green, A amber, all red, B green,
//!   B amber, all red) on simulation time.  The visible head, the pedestrian
//!   aspect and the vehicle stop constraint are all read from
//!   [`SignalPlan::frame`], so they cannot disagree.
//! * Signals are used when the document *tags* one (`signal_visibility`
//!   reservation at the node); an authored install is accepted only from a
//!   reviewed manifest entry, and a tagged crosswalk alone never creates a signal.
//!   Legacy lights that overlap a controlled node are reported for removal.
//!
//! # Design values, not surveyed facts
//!
//! [`PaintDesignValues`] holds the mockup defaults from the roadmap: 0.12 m
//! stroke, 3 m dash / 6 m gap, 0.45 m zebra bars.  They are tunable design
//! numbers.  Nothing here claims a municipal standard, and a width the document
//! does not know (`width_m: null`) receives no lane paint at all rather than an
//! invented lane grid.
//!
//! # What this module does *not* do
//!
//! No host registration (C owns `main.rs`, `mod.rs` and `geography_cq.rs`), no
//! road surface or collider (R owns those), no traffic fleet (the plan forbids
//! adding one for this release), no decal ray casting and no material upload.
//! [`compile_cq_road_details`] is the single integration entry point; see the
//! registration note in `docs/v0.2.12-t-paint-report.md`.

#![allow(clippy::needless_range_loop)]

use std::collections::{BTreeMap, BTreeSet};

use engine_render::{CpuMesh, Vertex};
use serde::Deserialize;

use super::cq_street_contract::{
    Access, Approach, EnvelopePurpose, Junction, Section, SectionEnd, StreetDocument, WorldEnvelope,
};

// ---------------------------------------------------------------------------
// Constants and embedded inputs
// ---------------------------------------------------------------------------

/// Version of this paint/signal producer.  Bump with any change to the output
/// digest so a handoff cannot silently compare two recipes.
pub const CQ_ROAD_DETAILS_VERSION: u32 = 1;

/// Reviewed paint/signal manifest for the v0.2.12 fixture and pilot.
pub const CQ_PAINT_MANIFEST: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/maps/chongqing_cbd/streets_v012_paint_manifest.json"
));

/// A stop line defaults this far upstream of the junction port when the
/// document does not give one.  Design value.
pub const DEFAULT_STOP_SETBACK_M: f32 = 5.0;

/// Signal heads sit this far beyond the kerb line so a mirror does not clip the
/// housing.  Design value.
pub const SIGNAL_HEAD_KERB_OFFSET_M: f32 = 0.9;

/// Signal pole height used by the visual head instances.  Design value.
pub const SIGNAL_HEAD_HEIGHT_M: f32 = 3.2;

/// Horizontal reach of a streetlamp/signal bracket arm over the kerb edge.
/// Design value aligned with wide arterial curbs along Minzu Rd.
pub const SIGNAL_BRACKET_REACH_M: f32 = 1.65;

/// A legacy light closer than this to a controlled node is stripped.
pub const LEGACY_LIGHT_RADIUS_M: f32 = 25.0;

/// A legacy light must be this close in height to be the same deck.
pub const LEGACY_LIGHT_LEVEL_TOLERANCE_M: f32 = 3.5;

/// Height of the paint band above the deck.  Small enough not to float, large
/// enough to win against the deck at the test's depth precision; the batch also
/// carries a depth-bias hint for renderers that prefer bias to an offset.
pub const PAINT_DEPTH_BIAS_UNITS: i32 = -2;

/// Zebra bars sit a few millimetres above the lane paint so the two never share
/// a plane where they meet.
pub const CROSSING_LIFT_M: f32 = 0.003;

// ---------------------------------------------------------------------------
// Design values
// ---------------------------------------------------------------------------

/// Tunable design values for the paint recipe.  **Not surveyed facts.**
#[derive(Clone, Debug, PartialEq)]
pub struct PaintDesignValues {
    /// Nominal line width (m).
    pub stroke_m: f32,
    /// Dash on-length (m).
    pub dash_m: f32,
    /// Dash off-length (m).
    pub gap_m: f32,
    /// Edge line inset from the carriageway edge (m).
    pub edge_inset_m: f32,
    /// Stop bar thickness along the direction of travel (m).
    pub stop_line_m: f32,
    /// Margin kept inside a crossing envelope (m).
    pub crossing_margin_m: f32,
    /// Zebra bar width across the crossing (m).
    pub zebra_bar_m: f32,
    /// Gap between zebra bars (m).
    pub zebra_gap_m: f32,
    /// Arrow length (m).
    pub arrow_length_m: f32,
    /// Arrow width (m).
    pub arrow_width_m: f32,
    /// Arrow tail set back from the stop line (m).
    pub arrow_setback_m: f32,
    /// Paint height above the deck sample (m).
    pub deck_lift_m: f32,
    /// Maximum station step when tessellating a stroke (m).
    pub max_station_step_m: f32,
    /// Roughness of the paint material; worn, never a glossy white bar.
    pub roughness: f32,
    /// Yellow separation colour (linear-ish albedo used as a fallback tint).
    pub yellow_rgb: [f32; 3],
    /// White paint colour.
    pub white_rgb: [f32; 3],
}

impl Default for PaintDesignValues {
    fn default() -> Self {
        Self {
            stroke_m: 0.12,
            dash_m: 3.0,
            gap_m: 6.0,
            edge_inset_m: 0.15,
            stop_line_m: 0.30,
            crossing_margin_m: 0.15,
            zebra_bar_m: 0.45,
            zebra_gap_m: 0.55,
            arrow_length_m: 3.0,
            arrow_width_m: 1.0,
            arrow_setback_m: 6.0,
            deck_lift_m: 0.018,
            max_station_step_m: 2.0,
            roughness: 0.62,
            yellow_rgb: [0.72, 0.55, 0.10],
            white_rgb: [0.80, 0.80, 0.78],
        }
    }
}

impl PaintDesignValues {
    /// One dashboard cell (dash + gap).  Clamped so a zero gap cannot divide by
    /// zero when the station modulo is taken.
    pub fn pattern_m(&self) -> f32 {
        (self.dash_m.max(0.05) + self.gap_m.max(0.05)).max(0.1)
    }

    /// Metres of painted surface per 1.0 of texture V (one wear repeat per metre).
    pub fn wear_uv_metres(&self) -> f32 {
        1.0
    }

    /// Higher-contrast marking preset for damp Chongqing arterial corridors
    /// (Minzu Rd -> Linjiang Branch Rd -> Cangbai Rd). Keeps [`Default`] intact
    /// so existing contract digests do not drift.
    pub fn corridor_high_contrast() -> Self {
        Self {
            stop_line_m: 0.36,
            zebra_bar_m: 0.50,
            zebra_gap_m: 0.50,
            yellow_rgb: [0.80, 0.60, 0.12],
            white_rgb: [0.86, 0.86, 0.83],
            roughness: 0.56,
            ..Self::default()
        }
    }
}

// ---------------------------------------------------------------------------
// Paint vocabulary
// ---------------------------------------------------------------------------

/// Paint colour.  Yellow separates opposing flow; white divides same-direction
/// lanes and marks edges, stops and crossings.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum PaintColour {
    Yellow,
    White,
}

impl PaintColour {
    pub fn as_str(self) -> &'static str {
        match self {
            PaintColour::Yellow => "yellow",
            PaintColour::White => "white",
        }
    }

    pub fn rgb(self, design: &PaintDesignValues) -> [f32; 3] {
        match self {
            PaintColour::Yellow => design.yellow_rgb,
            PaintColour::White => design.white_rgb,
        }
    }
}

/// A supported turn arrow.  Anything else is not painted.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum TurnArrow {
    Left,
    Through,
    Right,
}

/// What a painted stroke is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PaintKind {
    /// Yellow separation between opposing directions.
    CentreSeparation,
    /// White divider between two lanes going the same way.
    LaneDivider,
    /// White line at the edge of the carriageway.
    EdgeLine,
    /// White stop bar at a junction approach.
    StopLine,
    /// White zebra bar inside a crossing envelope.
    Zebra,
}

impl PaintKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PaintKind::CentreSeparation => "centre_separation",
            PaintKind::LaneDivider => "lane_divider",
            PaintKind::EdgeLine => "edge_line",
            PaintKind::StopLine => "stop_line",
            PaintKind::Zebra => "zebra",
        }
    }
}

/// Where a stroke came from.  A reviewer can tell a recipe from a manifest tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintSource {
    /// Derived from the document's lane configuration.
    Recipe,
    /// Derived from a crossing envelope.
    CrossingEnvelope,
    /// A reviewed manifest tag.
    ManifestTag,
}

impl PaintSource {
    pub fn as_str(self) -> &'static str {
        match self {
            PaintSource::Recipe => "recipe",
            PaintSource::CrossingEnvelope => "crossing_envelope",
            PaintSource::ManifestTag => "manifest_tag",
        }
    }
}

/// One deck-conforming point of a stroke.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaintPoint {
    /// Point on the deck sample, lifted by `deck_lift_m`.
    pub pos: [f32; 3],
    /// Unit direction the stroke is expanded across (its width axis).
    pub across: [f32; 3],
    /// Deck normal at this point.
    pub normal: [f32; 3],
}

/// A painted ribbon: centre polyline plus a width and a per-point across axis.
#[derive(Clone, Debug, PartialEq)]
pub struct PaintStroke {
    pub kind: PaintKind,
    pub colour: PaintColour,
    pub source: PaintSource,
    pub section_id: String,
    pub surface_id: String,
    /// Generated station span.  Clipping can shorten the geometry without
    /// changing this record, so treat it as provenance rather than a bound.
    pub station_m: [f32; 2],
    pub width_m: f32,
    pub points: Vec<PaintPoint>,
}

impl PaintStroke {
    /// Left and right edge of the ribbon at every point.
    pub fn edges(&self) -> Vec<([f32; 3], [f32; 3])> {
        let half = self.width_m * 0.5;
        self.points
            .iter()
            .map(|point| {
                (
                    add(point.pos, scale(point.across, half)),
                    add(point.pos, scale(point.across, -half)),
                )
            })
            .collect()
    }

    /// Widest edge-to-edge extent in XZ, used by tests and diagnostics.
    pub fn xz_bounds(&self) -> [[f32; 2]; 2] {
        let mut bounds = [[f32::MAX, f32::MAX], [f32::MIN, f32::MIN]];
        for (left, right) in self.edges() {
            for point in [left, right] {
                bounds[0][0] = bounds[0][0].min(point[0]);
                bounds[0][1] = bounds[0][1].min(point[2]);
                bounds[1][0] = bounds[1][0].max(point[0]);
                bounds[1][1] = bounds[1][1].max(point[2]);
            }
        }
        bounds
    }
}

/// A filled painted patch (currently only turn arrows) as explicit triangles.
#[derive(Clone, Debug, PartialEq)]
pub struct PaintPatch {
    pub arrow: TurnArrow,
    pub colour: PaintColour,
    pub source: PaintSource,
    pub section_id: String,
    pub surface_id: String,
    /// Station of the arrow tail and head.
    pub station_m: [f32; 2],
    pub triangles: Vec<[[f32; 3]; 3]>,
    /// Unit legal-travel direction the arrow points along.
    pub heading: [f32; 3],
    /// Stable centroid of the painted triangles.
    pub centroid: [f32; 3],
}

/// Vertex layout and material hint for one colour batch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaintMaterial {
    pub rgb: [f32; 3],
    pub roughness: f32,
    pub metallic: f32,
    /// Metres of painted surface per 1.0 of texture V.
    pub uv_metres: f32,
    /// Pipeline depth bias to use together with the mesh offset.
    pub depth_bias_units: i32,
}

/// One drawable batch of paint.
#[derive(Clone)]
pub struct PaintBatch {
    pub colour: PaintColour,
    pub material: PaintMaterial,
    pub mesh: CpuMesh,
    pub stroke_count: usize,
    pub patch_count: usize,
}

/// Counts a gate can quote without walking the geometry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaintStats {
    pub strokes: usize,
    pub yellow_strokes: usize,
    pub white_strokes: usize,
    pub zebra_strokes: usize,
    pub arrows: usize,
    pub clipped_pieces: usize,
    pub sections_without_width: usize,
    pub junction_cap_clips: usize,
    pub keep_out_clips: usize,
}

/// All paint produced for one document.
#[derive(Clone, Default)]
pub struct RoadPaint {
    pub strokes: Vec<PaintStroke>,
    pub patches: Vec<PaintPatch>,
    pub batches: Vec<PaintBatch>,
    pub stats: PaintStats,
    pub diagnostics: Vec<String>,
}

// ---------------------------------------------------------------------------
// Keep-outs
// ---------------------------------------------------------------------------

/// Why paint must not land on a patch of the deck.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeepOutReason {
    /// Junction cap polygon owned by R.
    JunctionCap,
    /// Pedestrian island.
    Island,
    /// Gully / drain cover.
    Drain,
    /// Pedestrian plaza (no vehicle lane paint on Ronan's stroll).
    Plaza,
    /// Marked crossing: longitudinal paint stops short of the zebra.
    Crossing,
    /// Tree pit.
    TreePit,
    /// Door / threshold clearance.
    Door,
    /// Landmark reservation.
    Landmark,
}

impl KeepOutReason {
    pub fn as_str(self) -> &'static str {
        match self {
            KeepOutReason::JunctionCap => "junction_cap",
            KeepOutReason::Island => "island",
            KeepOutReason::Drain => "drain",
            KeepOutReason::Plaza => "plaza",
            KeepOutReason::Crossing => "crossing",
            KeepOutReason::TreePit => "tree_pit",
            KeepOutReason::Door => "door",
            KeepOutReason::Landmark => "landmark",
        }
    }
}

/// A 3D region paint must avoid.
///
/// Schema v1 has purposes for plaza, tree pit, door, landmark and crossing but
/// no `island` or `drain`, so R/C pass those two through this list.  The height
/// band is tested, not just XZ: a plaza at 249 m never clips paint at 220 m.
#[derive(Clone, Debug, PartialEq)]
pub struct PaintKeepOut {
    pub polygon_xz: Vec<[f32; 2]>,
    pub y_min_m: f32,
    pub y_max_m: f32,
    pub reason: KeepOutReason,
}

impl PaintKeepOut {
    fn overlaps_height(&self, y_min: f32, y_max: f32) -> bool {
        self.y_min_m <= y_max + 0.02 && self.y_max_m >= y_min - 0.02
    }
}

// ---------------------------------------------------------------------------
// Manifest
// ---------------------------------------------------------------------------

/// A tagged or authored turn arrow.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct TurnArrowTag {
    pub section_id: String,
    /// Lane index counted from the kerb on the right of legal travel.
    pub lane: u8,
    pub turn: TurnArrow,
    /// Optional station of the arrow tail; defaults to a stop-line setback.
    #[serde(default)]
    pub station_m: Option<f32>,
    /// `tagged`, `authored`, …  Provenance is required.
    pub source: String,
    /// An unreviewed tag is read, reported and ignored.
    pub reviewed: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

/// A reviewed authored signal install.  Only used when the document has no
/// tagged signal at that node, and only when `reviewed` is true.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct SignalOverride {
    pub junction_id: String,
    pub reviewed: bool,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default)]
    pub date: Option<String>,
}

/// Reviewed paint/signal manifest.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct PaintManifest {
    pub schema: u32,
    pub doc: String,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub signals: Vec<SignalOverride>,
    #[serde(default)]
    pub turn_arrows: Vec<TurnArrowTag>,
}

impl PaintManifest {
    pub fn parse(text: &str) -> Result<Self, String> {
        let manifest: Self =
            serde_json::from_str(text).map_err(|error| format!("paint manifest JSON: {error}"))?;
        if manifest.schema != CQ_ROAD_DETAILS_VERSION {
            return Err(format!(
                "paint manifest schema {} is not {CQ_ROAD_DETAILS_VERSION}",
                manifest.schema
            ));
        }
        Ok(manifest)
    }

    /// The committed manifest.
    pub fn embedded() -> Self {
        Self::parse(CQ_PAINT_MANIFEST).expect("committed paint manifest parses")
    }

    /// SHA-256 of the committed manifest bytes.
    pub fn sha256() -> String {
        sha256_hex(CQ_PAINT_MANIFEST.as_bytes())
    }

    fn override_for(&self, junction_id: &str) -> Option<&SignalOverride> {
        self.signals
            .iter()
            .find(|entry| entry.junction_id == junction_id)
    }
}

// ---------------------------------------------------------------------------
// Signals vocabulary
// ---------------------------------------------------------------------------

/// Vehicle aspect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Aspect {
    Red,
    Amber,
    Green,
}

impl Aspect {
    pub fn as_str(self) -> &'static str {
        match self {
            Aspect::Red => "red",
            Aspect::Amber => "amber",
            Aspect::Green => "green",
        }
    }

    /// Does the stop constraint hold a vehicle behind the line?  Amber counts:
    /// the fixture vehicle can always stop from approach speed.  Design decision,
    /// not a legal claim.
    pub fn requires_stop(self) -> bool {
        !matches!(self, Aspect::Green)
    }
}

/// Pedestrian aspect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PedAspect {
    Walk,
    DontWalk,
}

/// Phase shape of the default plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhaseKind {
    Green,
    Amber,
    AllRed,
}

impl PhaseKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PhaseKind::Green => "green",
            PhaseKind::Amber => "amber",
            PhaseKind::AllRed => "all_red",
        }
    }
}

/// One phase of a plan.
#[derive(Clone, Debug, PartialEq)]
pub struct SignalPhase {
    pub kind: PhaseKind,
    /// Movement groups that hold green.
    pub green: Vec<String>,
    /// Movement groups that hold amber.
    pub amber: Vec<String>,
    /// Crossing surface ids that hold walk.
    pub walk: Vec<String>,
    pub duration_s: f32,
}

impl SignalPhase {
    fn label(&self) -> String {
        match self.kind {
            PhaseKind::Green => format!("green:{}", self.green.join("+")),
            PhaseKind::Amber => format!("amber:{}", self.amber.join("+")),
            PhaseKind::AllRed => "all_red".to_string(),
        }
    }
}

/// Approach bearings that move together.
#[derive(Clone, Debug, PartialEq)]
pub struct ApproachGroup {
    pub id: String,
    pub approach_ids: Vec<String>,
    /// Entry bearing of the first member, `approach -> junction`.
    pub axis: [f32; 3],
}

/// A stop line driven by the controller.
#[derive(Clone, Debug, PartialEq)]
pub struct StopConstraint {
    pub approach_id: String,
    pub section_id: String,
    pub group: String,
    pub station_m: f32,
}

/// Vehicle or pedestrian head.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadKind {
    Vehicle,
    Pedestrian,
}

/// A placed signal head.
#[derive(Clone, Debug, PartialEq)]
pub struct SignalHead {
    pub id: String,
    pub junction_id: String,
    pub kind: HeadKind,
    /// Vehicle heads belong to an approach, pedestrian heads to a crossing.
    pub approach_id: Option<String>,
    pub crossing_id: Option<String>,
    pub group: String,
    /// Pole base on the deck.
    pub position: [f32; 3],
    /// Unit direction the lenses face (towards oncoming traffic / pedestrians).
    pub facing: [f32; 3],
}

/// Why a node is controlled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalEvidence {
    /// The document reserves signal visibility at the node.
    Tagged,
    /// A reviewed manifest override.
    Authored,
}

impl SignalEvidence {
    pub fn as_str(self) -> &'static str {
        match self {
            SignalEvidence::Tagged => "tagged",
            SignalEvidence::Authored => "authored",
        }
    }
}

/// Pedestrian control bound to one crossing.
#[derive(Clone, Debug, PartialEq)]
pub struct CrossingControl {
    pub crossing_id: String,
    pub section_id: String,
    /// Movement group whose traffic crosses this zebra.
    pub crossed_group: String,
    pub heads: Vec<String>,
}

/// One signal group: a controlled same-level node.
#[derive(Clone, Debug, PartialEq)]
pub struct SignalPlan {
    pub junction_id: String,
    pub surface_id: String,
    pub layer: i32,
    pub groups: Vec<ApproachGroup>,
    /// Group pairs that may never hold green together.
    pub conflicts: Vec<(String, String)>,
    pub phases: Vec<SignalPhase>,
    pub heads: Vec<SignalHead>,
    pub stops: Vec<StopConstraint>,
    pub crossings: Vec<CrossingControl>,
    pub cycle_s: f32,
    pub offset_s: f32,
    pub evidence: SignalEvidence,
    pub evidence_note: String,
}

/// Timing of the default two-phase plan.  Design values.
#[derive(Clone, Debug, PartialEq)]
pub struct SignalTiming {
    pub green_s: f32,
    pub amber_s: f32,
    pub all_red_s: f32,
    pub offset_s: f32,
}

impl Default for SignalTiming {
    fn default() -> Self {
        Self {
            green_s: 18.0,
            amber_s: 3.0,
            all_red_s: 2.0,
            offset_s: 0.0,
        }
    }
}

/// One approach's stop state at one instant.
#[derive(Clone, Debug, PartialEq)]
pub struct StopState {
    pub approach_id: String,
    pub section_id: String,
    pub station_m: f32,
    pub aspect: Aspect,
    pub requires_stop: bool,
}

/// The controller output for one plan at one instant.
#[derive(Clone, Debug, PartialEq)]
pub struct SignalFrame {
    pub phase_index: usize,
    pub phase_kind: PhaseKind,
    /// Group -> vehicle aspect.
    pub vehicle: BTreeMap<String, Aspect>,
    /// Crossing surface id -> pedestrian aspect.
    pub pedestrian: BTreeMap<String, PedAspect>,
    pub stops: Vec<StopState>,
}

/// A visual head state read from the controller.
#[derive(Clone, Debug, PartialEq)]
pub struct HeadView {
    pub head_id: String,
    pub kind: HeadKind,
    pub position: [f32; 3],
    pub facing: [f32; 3],
    pub aspect: Option<Aspect>,
    pub pedestrian: Option<PedAspect>,
}

/// A legacy light that may conflict with the new controller.
///
/// Deliberately decoupled from the metamap types: C adapts its
/// `MetaIntersection` rows into this record and removes whatever is returned.
#[derive(Clone, Debug, PartialEq)]
pub struct LegacySignal {
    pub id: String,
    pub center_xz: [f32; 2],
    pub y_m: f32,
    pub radius_m: f32,
}

/// Every plan plus what was skipped and removed.
#[derive(Clone, Debug, Default)]
pub struct SignalSystem {
    pub plans: Vec<SignalPlan>,
    pub stripped_legacy: Vec<String>,
    pub diagnostics: Vec<String>,
}

// ---------------------------------------------------------------------------
// Config and output
// ---------------------------------------------------------------------------

/// Everything the producer needs besides the street document.
#[derive(Clone, Debug)]
pub struct RoadDetailConfig {
    pub design: PaintDesignValues,
    pub timing: SignalTiming,
    pub manifest: Option<PaintManifest>,
    /// Island and drain reservations from R/C.  Schema v1 cannot carry them.
    pub keep_outs: Vec<PaintKeepOut>,
}

impl Default for RoadDetailConfig {
    fn default() -> Self {
        Self {
            design: PaintDesignValues::default(),
            timing: SignalTiming::default(),
            manifest: Some(PaintManifest::embedded()),
            keep_outs: Vec::new(),
        }
    }
}

impl RoadDetailConfig {
    pub fn with_design(design: PaintDesignValues) -> Self {
        Self {
            design,
            ..Self::default()
        }
    }
}

/// Paint and signals for one document, plus a handoff digest.
#[derive(Clone)]
pub struct RoadDetails {
    pub paint: RoadPaint,
    pub signals: SignalSystem,
    pub diagnostics: Vec<String>,
    /// Input document identity echoed for the handoff.
    pub document_manifest: String,
    pub schema_version: u32,
    pub producer_version: u32,
}

impl RoadDetails {
    /// Canonical digest of the produced paint and signal plans.  Two runs of the
    /// same document, design values and manifest produce the same digest.
    pub fn digest(&self) -> String {
        let mut text = format!(
            "cq_road_details/v{}/{}",
            self.producer_version, self.document_manifest
        );
        for stroke in &self.paint.strokes {
            text.push_str(&format!(
                "\nstroke|{}|{}|{}|{}|{}|{:.3}|{:.3}|{:.3}",
                stroke.section_id,
                stroke.kind.as_str(),
                stroke.colour.as_str(),
                stroke.source.as_str(),
                stroke.points.len(),
                stroke.station_m[0],
                stroke.station_m[1],
                stroke.width_m
            ));
            for point in &stroke.points {
                text.push_str(&format!(
                    "|{:.3},{:.3},{:.3}",
                    point.pos[0], point.pos[1], point.pos[2]
                ));
            }
        }
        for patch in &self.paint.patches {
            text.push_str(&format!(
                "\narrow|{}|{:?}|{}|{:.3},{:.3},{:.3}",
                patch.section_id,
                patch.arrow,
                patch.triangles.len(),
                patch.centroid[0],
                patch.centroid[1],
                patch.centroid[2]
            ));
        }
        for plan in &self.signals.plans {
            text.push_str(&format!(
                "\nplan|{}|{}|{:.3}|{:.3}|{}",
                plan.junction_id,
                plan.evidence.as_str(),
                plan.cycle_s,
                plan.offset_s,
                plan.groups
                    .iter()
                    .map(|group| format!("{}=[{}]", group.id, group.approach_ids.join(",")))
                    .collect::<Vec<_>>()
                    .join(";")
            ));
            for phase in &plan.phases {
                text.push_str(&format!(
                    "\nphase|{}|{:.3}",
                    phase.label(),
                    phase.duration_s
                ));
            }
        }
        sha256_hex(text.as_bytes())
    }
}

// ---------------------------------------------------------------------------
// Integration entry point
// ---------------------------------------------------------------------------

/// Build every marking and signal plan for `document`.
///
/// C calls this once per accepted street document and binds the returned
/// [`PaintBatch`] meshes (one per colour) plus the [`SignalPlan`] list.  The
/// function is pure: no I/O, no renderer, no clock.
pub fn compile_cq_road_details(
    document: &StreetDocument,
    config: &RoadDetailConfig,
) -> RoadDetails {
    let mut diagnostics = Vec::new();
    let manifest = config.manifest.clone().unwrap_or_else(|| PaintManifest {
        schema: CQ_ROAD_DETAILS_VERSION,
        doc: "none".to_string(),
        note: None,
        signals: Vec::new(),
        turn_arrows: Vec::new(),
    });

    let mut keep_outs = config.keep_outs.clone();
    for envelope in &document.envelopes {
        if let Some(reason) = derived_keep_out_reason(envelope.purpose) {
            keep_outs.push(PaintKeepOut {
                polygon_xz: envelope.polygon_xz.clone(),
                y_min_m: envelope.y_min_m,
                y_max_m: envelope.y_max_m,
                reason,
            });
        }
    }
    for junction in &document.junctions {
        keep_outs.push(PaintKeepOut {
            polygon_xz: junction.footprint_xz.clone(),
            y_min_m: junction_deck_y(document, junction) - 1.0,
            y_max_m: junction_deck_y(document, junction) + 1.5,
            reason: KeepOutReason::JunctionCap,
        });
    }

    let mut paint = build_paint(document, config, &manifest, &keep_outs, &mut diagnostics);
    let signals = build_signals(document, config, &manifest, &mut diagnostics);

    // Paint is only meaningful where a deck exists; report the sections that
    // were skipped so a gate cannot read a blank street as "no markings needed".
    for section in &document.sections {
        if section.access.contains(&Access::Drive) && section.width_m.is_none() {
            diagnostics.push(format!(
                "[paint] {} has no measured width: no lane paint (a missing width is not 0 m)",
                section.id
            ));
        }
    }
    paint.stats.sections_without_width = document
        .sections
        .iter()
        .filter(|section| section.access.contains(&Access::Drive) && section.width_m.is_none())
        .count();

    RoadDetails {
        paint,
        signals,
        diagnostics,
        document_manifest: document.source_manifest.clone(),
        schema_version: CQ_ROAD_DETAILS_VERSION,
        producer_version: CQ_ROAD_DETAILS_VERSION,
    }
}

fn derived_keep_out_reason(purpose: EnvelopePurpose) -> Option<KeepOutReason> {
    match purpose {
        EnvelopePurpose::Plaza => Some(KeepOutReason::Plaza),
        EnvelopePurpose::TreePit => Some(KeepOutReason::TreePit),
        EnvelopePurpose::Door => Some(KeepOutReason::Door),
        EnvelopePurpose::Landmark => Some(KeepOutReason::Landmark),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Paint: lane layout
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TravelDirection {
    Forward,
    Backward,
}

/// One direction's share of the carriageway, in `side` coordinates.
#[derive(Clone, Copy, Debug)]
struct LaneGroup {
    direction: TravelDirection,
    lanes: u8,
    left_u: f32,
    right_u: f32,
}

impl LaneGroup {
    fn lane_width(&self) -> f32 {
        (self.right_u - self.left_u) / f32::from(self.lanes.max(1))
    }

    /// Lateral offsets of the dividers inside this group.
    fn dividers(&self) -> Vec<f32> {
        let lane = self.lane_width();
        (1..self.lanes)
            .map(|index| self.left_u + lane * f32::from(index))
            .collect()
    }
}

#[derive(Clone, Debug)]
struct LaneLayout {
    left_u: f32,
    right_u: f32,
    groups: Vec<LaneGroup>,
    /// Boundary between opposing directions, when both exist.
    centre_u: Option<f32>,
}

impl LaneLayout {
    /// Lane centre for a manifest tag, counted from the right of legal travel.
    fn lane_centre(&self, direction: TravelDirection, lane: u8) -> Option<f32> {
        let group = self
            .groups
            .iter()
            .find(|group| group.direction == direction)?;
        if lane >= group.lanes {
            return None;
        }
        let lane_w = group.lane_width();
        let index = f32::from(lane) + 0.5;
        Some(match direction {
            TravelDirection::Forward => group.right_u - lane_w * index,
            TravelDirection::Backward => group.left_u + lane_w * index,
        })
    }
}

/// Derive the lane grid from `width_m`, lane counts and `oneway`.
///
/// Right-hand traffic: opposing directions split the carriageway, forward lanes
/// on the `+side` half, backward lanes on the `-side` half.  A one-way section
/// uses the full width for its single direction, so it can never receive a
/// yellow separation line.
fn lane_layout(section: &Section) -> Option<LaneLayout> {
    if !section.access.contains(&Access::Drive) {
        return None;
    }
    let width = section.width_m?;
    if !(width.is_finite() && width > 0.5) {
        return None;
    }
    let forward = section.forward_lanes;
    let backward = section.backward_lanes;
    let total = u16::from(forward) + u16::from(backward);
    if total == 0 {
        return None;
    }
    let left_u = -width * 0.5;
    let right_u = width * 0.5;
    let two_way = forward > 0 && backward > 0;
    if !two_way {
        let lanes = forward.max(backward);
        let direction = if backward > 0 {
            TravelDirection::Backward
        } else {
            TravelDirection::Forward
        };
        return Some(LaneLayout {
            left_u,
            right_u,
            groups: vec![LaneGroup {
                direction,
                lanes,
                left_u,
                right_u,
            }],
            centre_u: None,
        });
    }
    let lane_w = width / f32::from(total);
    let boundary = left_u + lane_w * f32::from(backward);
    Some(LaneLayout {
        left_u,
        right_u,
        groups: vec![
            LaneGroup {
                direction: TravelDirection::Backward,
                lanes: backward,
                left_u,
                right_u: boundary,
            },
            LaneGroup {
                direction: TravelDirection::Forward,
                lanes: forward,
                left_u: boundary,
                right_u,
            },
        ],
        centre_u: Some(boundary),
    })
}

fn travel_sign(section: &Section) -> f32 {
    match section.oneway {
        super::cq_street_contract::Oneway::Backward => -1.0,
        _ => 1.0,
    }
}

// ---------------------------------------------------------------------------
// Paint: generation
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn build_paint(
    document: &StreetDocument,
    config: &RoadDetailConfig,
    manifest: &PaintManifest,
    keep_outs: &[PaintKeepOut],
    diagnostics: &mut Vec<String>,
) -> RoadPaint {
    let design = &config.design;
    let mut paint = RoadPaint::default();

    // Zebra envelopes also stop lane paint: no through line runs across a
    // crossing, and the two paint layers never share a plane.
    let mut longitudinal_blockers = keep_outs.to_vec();
    for envelope in &document.envelopes {
        if envelope.purpose == EnvelopePurpose::Crossing {
            longitudinal_blockers.push(PaintKeepOut {
                polygon_xz: envelope.polygon_xz.clone(),
                y_min_m: envelope.y_min_m,
                y_max_m: envelope.y_max_m,
                reason: KeepOutReason::Crossing,
            });
        }
    }

    for section in &document.sections {
        let layout = match lane_layout(section) {
            Some(layout) => layout,
            None => continue,
        };
        let (s0, s1) = section_paint_bounds(document, section, design);
        if s1 - s0 < 1.0 {
            continue;
        }

        // Longitudinal lines: yellow separation, white dividers, white edges.
        if let Some(centre) = layout.centre_u {
            push_longitudinal(
                &mut paint,
                section,
                PaintKind::CentreSeparation,
                PaintColour::Yellow,
                PaintSource::Recipe,
                centre,
                s0,
                s1,
                false,
                design,
                &longitudinal_blockers,
            );
        }
        for group in &layout.groups {
            for divider in group.dividers() {
                push_longitudinal(
                    &mut paint,
                    section,
                    PaintKind::LaneDivider,
                    PaintColour::White,
                    PaintSource::Recipe,
                    divider,
                    s0,
                    s1,
                    true,
                    design,
                    &longitudinal_blockers,
                );
            }
        }
        let edge = layout.right_u - design.edge_inset_m - design.stroke_m * 0.5;
        let left_edge = layout.left_u + design.edge_inset_m + design.stroke_m * 0.5;
        for lateral in [left_edge, edge] {
            push_longitudinal(
                &mut paint,
                section,
                PaintKind::EdgeLine,
                PaintColour::White,
                PaintSource::Recipe,
                lateral,
                s0,
                s1,
                false,
                design,
                &longitudinal_blockers,
            );
        }

        // Stop bars at every approach this section feeds, whether or not the
        // node is signalised: the geometry is the document's stop station.
        for junction in &document.junctions {
            for approach in &junction.approaches {
                if approach.section_id != section.id {
                    continue;
                }
                let stop = approach
                    .stop_station_m
                    .unwrap_or_else(|| default_stop_station(section, approach));
                let direction = approach_direction(approach);
                let Some(group) = layout
                    .groups
                    .iter()
                    .find(|group| group.direction == direction)
                else {
                    continue;
                };
                let (from, to) = match direction {
                    TravelDirection::Forward => (
                        layout.centre_u.unwrap_or(group.left_u),
                        group.right_u - design.edge_inset_m,
                    ),
                    TravelDirection::Backward => (
                        group.left_u + design.edge_inset_m,
                        layout.centre_u.unwrap_or(group.right_u),
                    ),
                };
                push_stop_bar(
                    &mut paint,
                    section,
                    &junction.id,
                    stop,
                    (from, to),
                    design,
                    &longitudinal_blockers,
                    diagnostics,
                );
            }
        }

        // Zebra bars inside every crossing envelope over this deck.
        for crossing in crossing_matches(document, section) {
            push_zebra(
                &mut paint,
                section,
                &crossing,
                design,
                keep_outs,
                diagnostics,
            );
        }

        // Turn arrows: manifest tags only, and only where the junction agrees.
        for tag in manifest
            .turn_arrows
            .iter()
            .filter(|tag| tag.section_id == section.id)
        {
            push_arrow(
                &mut paint,
                document,
                section,
                &layout,
                tag,
                design,
                diagnostics,
            );
        }
    }

    paint.batches = build_batches(&paint.strokes, &paint.patches, design);
    paint.stats.strokes = paint.strokes.len();
    paint.stats.yellow_strokes = paint
        .strokes
        .iter()
        .filter(|stroke| stroke.colour == PaintColour::Yellow)
        .count();
    paint.stats.white_strokes = paint
        .strokes
        .iter()
        .filter(|stroke| stroke.colour == PaintColour::White)
        .count();
    paint.stats.zebra_strokes = paint
        .strokes
        .iter()
        .filter(|stroke| stroke.kind == PaintKind::Zebra)
        .count();
    paint.stats.arrows = paint.patches.len();
    paint
}

/// Paint spans the whole section, except for a small margin at a *real* port.
///
/// A section end that continues into another section of the same parent (a
/// chunk or coverage split) is not a port: paint runs through it, so a dash and
/// a solid edge line resume exactly where the previous piece ended.
fn section_paint_bounds(
    document: &StreetDocument,
    section: &Section,
    design: &PaintDesignValues,
) -> (f32, f32) {
    let stations = section.stations();
    let (Some(first), Some(last)) = (stations.first().copied(), stations.last().copied()) else {
        return (0.0, 0.0);
    };
    let margin = design.stroke_m * 2.0;
    let mut s0 = first + margin;
    let mut s1 = last - margin;
    if section
        .from
        .as_deref()
        .is_some_and(|node| continues_at(document, section, node))
    {
        s0 = first;
    }
    if section
        .to
        .as_deref()
        .is_some_and(|node| continues_at(document, section, node))
    {
        s1 = last;
    }
    (s0, s1)
}

fn continues_at(document: &StreetDocument, section: &Section, node: &str) -> bool {
    document.sections.iter().any(|other| {
        other.id != section.id
            && other.parent == section.parent
            && (other.from.as_deref() == Some(node) || other.to.as_deref() == Some(node))
    })
}

fn approach_direction(approach: &Approach) -> TravelDirection {
    // Traffic reaching the junction at the section's `end` travelled forward.
    match approach.end {
        SectionEnd::End => TravelDirection::Forward,
        SectionEnd::Start => TravelDirection::Backward,
    }
}

fn default_stop_station(section: &Section, approach: &Approach) -> f32 {
    let port = section.port_station(approach.end);
    match approach.end {
        SectionEnd::End => port - DEFAULT_STOP_SETBACK_M,
        SectionEnd::Start => port + DEFAULT_STOP_SETBACK_M,
    }
}

/// Station grid for one stroke: section vertices plus at most `max_step`.
fn station_path(section: &Section, s0: f32, s1: f32, max_step: f32) -> Vec<f32> {
    let mut anchors = vec![s0];
    for station in section.stations() {
        if station > s0 + 1e-3 && station < s1 - 1e-3 {
            anchors.push(station);
        }
    }
    anchors.push(s1);
    let mut out = Vec::new();
    for pair in anchors.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let span = b - a;
        if span <= 1e-5 {
            continue;
        }
        let steps = (span / max_step.max(0.2)).ceil().max(1.0) as usize;
        for index in 0..steps {
            let station = a + span * index as f32 / steps as f32;
            if out.last().is_none_or(|last: &f32| station - last > 1e-4) {
                out.push(station);
            }
        }
    }
    if out.last().is_none_or(|last| s1 - last > 1e-4) {
        out.push(s1);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn push_longitudinal(
    paint: &mut RoadPaint,
    section: &Section,
    kind: PaintKind,
    colour: PaintColour,
    source: PaintSource,
    lateral: f32,
    s0: f32,
    s1: f32,
    dashed: bool,
    design: &PaintDesignValues,
    keep_outs: &[PaintKeepOut],
) {
    let mut intervals = vec![(s0, s1)];
    if dashed {
        intervals = dash_intervals(s0, s1, design);
    }
    for (a, b) in intervals {
        if b - a < 0.15 {
            continue;
        }
        let Some(stroke) = make_stroke(
            section,
            kind,
            colour,
            source,
            lateral,
            a,
            b,
            design.stroke_m,
            design,
        ) else {
            continue;
        };
        let (pieces, clipped_by) = clip_stroke(&stroke, keep_outs);
        count_clipping(paint, &pieces, &clipped_by);
        for piece in pieces {
            paint.strokes.push(piece);
        }
    }
}

fn count_clipping(paint: &mut RoadPaint, pieces: &[PaintStroke], reasons: &[KeepOutReason]) {
    if reasons.is_empty() {
        return;
    }
    paint.stats.clipped_pieces += pieces.len().max(1);
    for reason in reasons {
        if *reason == KeepOutReason::JunctionCap {
            paint.stats.junction_cap_clips += 1;
        } else {
            paint.stats.keep_out_clips += 1;
        }
    }
}

/// Dash cells anchored at absolute parent station, so a chunk split cannot
/// restart the pattern.
fn dash_intervals(s0: f32, s1: f32, design: &PaintDesignValues) -> Vec<(f32, f32)> {
    let dash = design.dash_m.max(0.05);
    let pattern = design.pattern_m();
    let first_cell = (s0 / pattern).floor() as i64 - 1;
    let last_cell = (s1 / pattern).ceil() as i64 + 1;
    let mut out = Vec::new();
    for cell in first_cell..=last_cell {
        let cell_start = cell as f32 * pattern;
        let on_start = cell_start.max(s0);
        let on_end = (cell_start + dash).min(s1);
        if on_end - on_start >= 0.15 {
            out.push((on_start, on_end));
        }
    }
    out
}

fn paint_crown_rise(section: &Section, lateral: f32) -> f32 {
    let width = match section.width_m {
        Some(w) if w.is_finite() && w > 0.0 => w,
        _ => 7.0,
    };
    let half = width * 0.5;
    let gutter = (0.45f32).min((half * 0.35).max(0.1));
    let lane_edge = (half - gutter).max(0.1);
    let t = (lateral / lane_edge).abs().min(1.0);
    0.05 * (1.0 - t * t)
}

#[allow(clippy::too_many_arguments)]
fn make_stroke(
    section: &Section,
    kind: PaintKind,
    colour: PaintColour,
    source: PaintSource,
    lateral: f32,
    s0: f32,
    s1: f32,
    width: f32,
    design: &PaintDesignValues,
) -> Option<PaintStroke> {
    let stations = station_path(section, s0, s1, design.max_station_step_m);
    let mut points = Vec::with_capacity(stations.len());
    let crown = paint_crown_rise(section, lateral);
    for station in stations {
        let sample = section.sample(station).ok()?;
        let side = normalize_xz(sample.side);
        let pos = [
            sample.xyz[0] + sample.side[0] * lateral,
            sample.xyz[1] + crown + design.deck_lift_m,
            sample.xyz[2] + sample.side[2] * lateral,
        ];
        points.push(PaintPoint {
            pos,
            across: side,
            normal: sample.normal,
        });
    }
    if points.len() < 2 {
        return None;
    }
    Some(PaintStroke {
        kind,
        colour,
        source,
        section_id: section.id.clone(),
        surface_id: section.surface_id.clone(),
        station_m: [s0, s1],
        width_m: width,
        points,
    })
}

#[allow(clippy::too_many_arguments)]
fn push_stop_bar(
    paint: &mut RoadPaint,
    section: &Section,
    junction_id: &str,
    station: f32,
    lateral: (f32, f32),
    design: &PaintDesignValues,
    keep_outs: &[PaintKeepOut],
    diagnostics: &mut Vec<String>,
) {
    let sample = match section.sample(station) {
        Ok(sample) => sample,
        Err(error) => {
            diagnostics.push(format!(
                "[paint] stop bar for {junction_id} on {}: {error}",
                section.id
            ));
            return;
        }
    };
    let sign = travel_sign(section);
    let across = normalize_xz([
        sample.tangent[0] * sign,
        sample.tangent[1] * sign,
        sample.tangent[2] * sign,
    ]);
    let steps = ((lateral.1 - lateral.0) / 1.5).ceil().max(1.0) as usize;
    let mut points = Vec::with_capacity(steps + 1);
    for index in 0..=steps {
        let u = lateral.0 + (lateral.1 - lateral.0) * index as f32 / steps as f32;
        let crown = paint_crown_rise(section, u);
        points.push(PaintPoint {
            pos: [
                sample.xyz[0] + sample.side[0] * u,
                sample.xyz[1] + crown + design.deck_lift_m,
                sample.xyz[2] + sample.side[2] * u,
            ],
            across,
            normal: sample.normal,
        });
    }
    let stroke = PaintStroke {
        kind: PaintKind::StopLine,
        colour: PaintColour::White,
        source: PaintSource::Recipe,
        section_id: section.id.clone(),
        surface_id: section.surface_id.clone(),
        station_m: [station, station],
        width_m: design.stop_line_m,
        points,
    };
    // Stop bars are the document's control geometry: they are deliberately not
    // clipped by the node box, only by real keep-outs and the plaza.
    let mut blockers = keep_outs.to_vec();
    blockers.retain(|keep_out| keep_out.reason != KeepOutReason::JunctionCap);
    let (pieces, clipped_by) = clip_stroke(&stroke, &blockers);
    count_clipping(paint, &pieces, &clipped_by);
    for piece in pieces {
        paint.strokes.push(piece);
    }
}

/// A crossing envelope matched to one section's deck.
#[derive(Clone, Debug)]
struct CrossingMatch {
    envelope: WorldEnvelope,
    /// Envelope vertices in (station, lateral) coordinates.
    road_polygon: Vec<[f32; 2]>,
    station_m: [f32; 2],
    lateral_m: [f32; 2],
}

fn crossing_matches(document: &StreetDocument, section: &Section) -> Vec<CrossingMatch> {
    let mut out = Vec::new();
    for envelope in &document.envelopes {
        if envelope.purpose != EnvelopePurpose::Crossing {
            continue;
        }
        if !envelope
            .polygon_xz
            .iter()
            .all(|point| point.iter().all(|v| v.is_finite()))
        {
            continue;
        }
        // The crossing must be on *this* deck.  Compare against the deck height
        // at the crossing, not the section's global range: a long graded
        // through-way can otherwise claim a crossing hundreds of metres away.
        let centroid = polygon_centroid(&envelope.polygon_xz);
        let [centre_station, _] = project_xz_to_section(section, centroid);
        let Ok(deck) = section.sample(centre_station) else {
            continue;
        };
        let band = (envelope.y_min_m + envelope.y_max_m) * 0.5;
        if (band - deck.xyz[1]).abs() > 1.5 {
            continue;
        }
        if !xz_overlap_envelope_section(&envelope.polygon_xz, section) {
            continue;
        }
        let road_polygon: Vec<[f32; 2]> = envelope
            .polygon_xz
            .iter()
            .map(|point| project_xz_to_section(section, *point))
            .collect();
        let mut station_range = [f32::MAX, f32::MIN];
        let mut lateral_range = [f32::MAX, f32::MIN];
        for point in &road_polygon {
            station_range[0] = station_range[0].min(point[0]);
            station_range[1] = station_range[1].max(point[0]);
            lateral_range[0] = lateral_range[0].min(point[1]);
            lateral_range[1] = lateral_range[1].max(point[1]);
        }
        out.push(CrossingMatch {
            envelope: envelope.clone(),
            road_polygon,
            station_m: station_range,
            lateral_m: lateral_range,
        });
    }
    out.sort_by(|a, b| a.envelope.surface_id.cmp(&b.envelope.surface_id));
    out
}

#[allow(clippy::too_many_arguments)]
fn push_zebra(
    paint: &mut RoadPaint,
    section: &Section,
    crossing: &CrossingMatch,
    design: &PaintDesignValues,
    keep_outs: &[PaintKeepOut],
    diagnostics: &mut Vec<String>,
) {
    let Some(width) = section.width_m else {
        diagnostics.push(format!(
            "[paint] crossing {} over {} has no measured width: no zebra",
            crossing.envelope.surface_id, section.id
        ));
        return;
    };
    let half = width * 0.5 - design.edge_inset_m - design.stroke_m;
    if half <= design.zebra_bar_m {
        return;
    }
    let lateral_min = crossing.lateral_m[0].max(-half);
    let lateral_max = crossing.lateral_m[1].min(half);
    if lateral_max - lateral_min < design.zebra_bar_m {
        return;
    }
    let pitch = design.zebra_bar_m + design.zebra_gap_m;
    let mut u = lateral_min + design.zebra_bar_m * 0.5;
    while u + design.zebra_bar_m * 0.5 <= lateral_max + 1e-3 {
        let intervals = polygon_line_intervals(&crossing.road_polygon, u);
        let Some((mut a, mut b)) = intervals
            .into_iter()
            .max_by(|left, right| (left.1 - left.0).total_cmp(&(right.1 - right.0)))
        else {
            u += pitch;
            continue;
        };
        a += design.crossing_margin_m;
        b -= design.crossing_margin_m;
        if b - a < 0.5 {
            u += pitch;
            continue;
        }
        // Keep the bar inside the envelope even when the envelope is rotated
        // relative to the road: shrink until every corner is inside.
        let mut guard = 0;
        while guard < 40 && b - a >= 0.5 {
            let inside = inside_envelope(section, &crossing.envelope.polygon_xz, a, b, u, design);
            if inside {
                break;
            }
            a += 0.05;
            b -= 0.05;
            guard += 1;
        }
        if b - a >= 0.5 {
            let mut stations = Vec::new();
            let steps = ((b - a) / design.max_station_step_m).ceil().max(1.0) as usize;
            for index in 0..=steps {
                stations.push(a + (b - a) * index as f32 / steps as f32);
            }
            let mut points = Vec::with_capacity(stations.len());
            let mut ok = true;
            for station in stations {
                match section.sample(station) {
                    Ok(sample) => {
                        let side = normalize_xz(sample.side);
                        let crown = paint_crown_rise(section, u);
                        points.push(PaintPoint {
                            pos: [
                                sample.xyz[0] + sample.side[0] * u,
                                sample.xyz[1] + crown + design.deck_lift_m + CROSSING_LIFT_M,
                                sample.xyz[2] + sample.side[2] * u,
                            ],
                            across: side,
                            normal: sample.normal,
                        });
                    }
                    Err(_) => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok && points.len() >= 2 {
                let stroke = PaintStroke {
                    kind: PaintKind::Zebra,
                    colour: PaintColour::White,
                    source: PaintSource::CrossingEnvelope,
                    section_id: section.id.clone(),
                    surface_id: section.surface_id.clone(),
                    station_m: [a, b],
                    width_m: design.zebra_bar_m,
                    points,
                };
                let (pieces, clipped_by) = clip_stroke(&stroke, keep_outs);
                count_clipping(paint, &pieces, &clipped_by);
                for piece in pieces {
                    paint.strokes.push(piece);
                }
            }
        }
        u += pitch;
    }
}

fn inside_envelope(
    section: &Section,
    polygon_xz: &[[f32; 2]],
    a: f32,
    b: f32,
    u: f32,
    design: &PaintDesignValues,
) -> bool {
    let half_bar = design.zebra_bar_m * 0.5;
    for station in [a, b] {
        for lateral in [u - half_bar, u + half_bar] {
            let Ok(sample) = section.sample(station) else {
                return false;
            };
            let xz = [
                sample.xyz[0] + sample.side[0] * lateral,
                sample.xyz[2] + sample.side[2] * lateral,
            ];
            if !point_in_polygon(xz, polygon_xz) {
                return false;
            }
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn push_arrow(
    paint: &mut RoadPaint,
    document: &StreetDocument,
    section: &Section,
    layout: &LaneLayout,
    tag: &TurnArrowTag,
    design: &PaintDesignValues,
    diagnostics: &mut Vec<String>,
) {
    if !tag.reviewed {
        diagnostics.push(format!(
            "[paint] turn arrow tag on {} is not reviewed; ignored",
            tag.section_id
        ));
        return;
    }
    if tag.source != "tagged" && tag.source != "authored" {
        diagnostics.push(format!(
            "[paint] turn arrow on {} has unknown source {:?}; ignored",
            tag.section_id, tag.source
        ));
        return;
    }
    let direction = travel_sign(section);
    let travel = if direction >= 0.0 {
        TravelDirection::Forward
    } else {
        TravelDirection::Backward
    };
    let Some(lateral) = layout.lane_centre(travel, tag.lane) else {
        diagnostics.push(format!(
            "[paint] turn arrow on {} lane {} is outside the lane grid",
            tag.section_id, tag.lane
        ));
        return;
    };
    let sign = direction;
    let stations = section.stations();
    let Some(last) = stations.last().copied() else {
        return;
    };
    let Some(first) = stations.first().copied() else {
        return;
    };
    // Only at a junction approach, and only for a movement the junction allows.
    let mut stop_station = None;
    for junction in &document.junctions {
        let Some(approach) = junction
            .approaches
            .iter()
            .find(|approach| approach.section_id == section.id)
        else {
            continue;
        };
        stop_station = Some(
            approach
                .stop_station_m
                .unwrap_or_else(|| default_stop_station(section, approach)),
        );
        let Some(inbound) = arrival_bearing(section, approach) else {
            diagnostics.push(format!(
                "[paint] turn arrow on {} is attached to the end its one-way travel leaves by; ignored",
                tag.section_id
            ));
            return;
        };
        let supported = junction
            .allowed_turns
            .iter()
            .filter(|turn| turn.from == approach.id)
            .filter_map(|turn| {
                junction
                    .approaches
                    .iter()
                    .find(|other| other.id == turn.to)
                    .and_then(|other| {
                        document
                            .section(&other.section_id)
                            .map(|exit| arrival_bearing(exit, other).unwrap_or([1.0, 0.0, 0.0]))
                    })
            })
            .any(|exit_bearing| turn_matches(tag.turn, inbound, exit_bearing));
        if !supported {
            diagnostics.push(format!(
                "[paint] turn arrow {:?} on {} is not an allowed movement at {}; ignored",
                tag.turn, tag.section_id, junction.id
            ));
            return;
        }
    }
    let Some(stop) = stop_station else {
        diagnostics.push(format!(
            "[paint] turn arrow on {} has no junction approach; ignored",
            tag.section_id
        ));
        return;
    };
    let tail = tag
        .station_m
        .unwrap_or(stop - design.arrow_setback_m * sign);
    let length = design.arrow_length_m;
    let head = tail + length * sign;
    if head > last || tail < first {
        diagnostics.push(format!(
            "[paint] turn arrow on {} falls outside the section station span",
            tag.section_id
        ));
        return;
    }
    let polygon = arrow_polygon(tag.turn, length, design.arrow_width_m);
    let mut triangles = Vec::new();
    let mut centroid = [0.0f32; 3];
    let mut count = 0.0f32;
    let fan = triangulate_star(&polygon);
    for tri in fan {
        let mut out = [[0.0f32; 3]; 3];
        for (index, corner) in tri.iter().enumerate() {
            let along = corner[1] * sign;
            let across = corner[0];
            let station = tail + along;
            match section.sample(station) {
                Ok(sample) => {
                    let u = lateral + across;
                    let crown = paint_crown_rise(section, u);
                    out[index] = [
                        sample.xyz[0] + sample.side[0] * u,
                        sample.xyz[1] + crown + design.deck_lift_m,
                        sample.xyz[2] + sample.side[2] * u,
                    ];
                    centroid[0] += out[index][0];
                    centroid[1] += out[index][1];
                    centroid[2] += out[index][2];
                    count += 1.0;
                }
                Err(_) => {
                    return;
                }
            }
        }
        triangles.push(out);
    }
    if count > 0.0 {
        centroid[0] /= count;
        centroid[1] /= count;
        centroid[2] /= count;
    }
    let sample = match section.sample((tail + head) * 0.5) {
        Ok(sample) => sample,
        Err(_) => return,
    };
    let heading = normalize_xz([
        sample.tangent[0] * sign,
        sample.tangent[1] * sign,
        sample.tangent[2] * sign,
    ]);
    paint.patches.push(PaintPatch {
        arrow: tag.turn,
        colour: PaintColour::White,
        source: PaintSource::ManifestTag,
        section_id: section.id.clone(),
        surface_id: section.surface_id.clone(),
        station_m: [tail.min(head), tail.max(head)],
        triangles,
        heading,
        centroid,
    });
}

/// Unit bearing at which an approach enters its junction, or `None` when the
/// document attaches the junction to the end a one-way street leaves by.
fn arrival_bearing(section: &Section, approach: &Approach) -> Option<[f32; 3]> {
    use super::cq_street_contract::Oneway;
    let sample = section.sample(section.port_station(approach.end)).ok()?;
    let end_sign = match approach.end {
        SectionEnd::End => 1.0,
        SectionEnd::Start => -1.0,
    };
    if section.oneway != Oneway::TwoWay && travel_sign(section) != end_sign {
        return None;
    }
    Some(normalize_xz([
        sample.tangent[0] * end_sign,
        sample.tangent[1] * end_sign,
        sample.tangent[2] * end_sign,
    ]))
}

/// Does an outbound bearing from `exit` correspond to `turn` relative to the
/// entry bearing?  Leaving the junction means travelling away, which is the
/// exit approach's own (reversed) entry bearing.
fn turn_matches(turn: TurnArrow, entry: [f32; 3], exit_entry: [f32; 3]) -> bool {
    let outbound = [-exit_entry[0], 0.0, -exit_entry[2]];
    let right = [-entry[2], 0.0, entry[0]];
    let dot_through = dot(entry, outbound);
    let dot_right = dot(right, outbound);
    match turn {
        TurnArrow::Through => dot_through > 0.7,
        TurnArrow::Right => dot_right > 0.2,
        TurnArrow::Left => dot_right < -0.2,
    }
}

/// Arrow outline in (across, along) metres, tail at along = 0.
fn arrow_polygon(turn: TurnArrow, length: f32, width: f32) -> Vec<[f32; 2]> {
    let l = length;
    let w = width;
    let shaft = w * 0.15;
    match turn {
        TurnArrow::Through => vec![
            [-shaft, 0.0],
            [shaft, 0.0],
            [shaft, l * 0.58],
            [w * 0.5, l * 0.58],
            [0.0, l],
            [-w * 0.5, l * 0.58],
            [-shaft, l * 0.58],
        ],
        TurnArrow::Left => vec![
            [-shaft, 0.0],
            [shaft, 0.0],
            [shaft, l * 0.62],
            [-l * 0.34, l * 0.62],
            [-l * 0.52, l * 0.535],
            [-l * 0.34, l * 0.45],
            [-shaft, l * 0.45],
        ],
        TurnArrow::Right => vec![
            [-shaft, 0.0],
            [shaft, 0.0],
            [shaft, l * 0.45],
            [l * 0.34, l * 0.45],
            [l * 0.52, l * 0.535],
            [l * 0.34, l * 0.62],
            [-shaft, l * 0.62],
        ],
    }
}

fn triangulate_star(polygon: &[[f32; 2]]) -> Vec<[[f32; 2]; 3]> {
    if polygon.len() < 3 {
        return Vec::new();
    }
    let mut centroid = [0.0f32; 2];
    for point in polygon {
        centroid[0] += point[0];
        centroid[1] += point[1];
    }
    centroid[0] /= polygon.len() as f32;
    centroid[1] /= polygon.len() as f32;
    let mut out = Vec::with_capacity(polygon.len());
    for index in 0..polygon.len() {
        let a = polygon[index];
        let b = polygon[(index + 1) % polygon.len()];
        out.push([centroid, a, b]);
    }
    out
}

// ---------------------------------------------------------------------------
// Paint: mesh
// ---------------------------------------------------------------------------

fn build_batches(
    strokes: &[PaintStroke],
    patches: &[PaintPatch],
    design: &PaintDesignValues,
) -> Vec<PaintBatch> {
    let mut batches = Vec::new();
    for colour in [PaintColour::Yellow, PaintColour::White] {
        let mut verts: Vec<Vertex> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        let stroke_count = strokes
            .iter()
            .filter(|stroke| stroke.colour == colour)
            .count();
        let patch_count = patches
            .iter()
            .filter(|patch| patch.colour == colour)
            .count();
        if stroke_count == 0 && patch_count == 0 {
            continue;
        }
        for stroke in strokes.iter().filter(|stroke| stroke.colour == colour) {
            let edges = stroke.edges();
            let mut travelled = 0.0f32;
            for index in 0..edges.len() - 1 {
                let (left_a, right_a) = edges[index];
                let (left_b, right_b) = edges[index + 1];
                let step = distance3(left_a, left_b);
                let v0 = travelled / design.wear_uv_metres();
                let v1 = (travelled + step) / design.wear_uv_metres();
                travelled += step;
                let normal = stroke.points[index].normal;
                let base = verts.len() as u32;
                let corners = [
                    (left_a, [0.0, v0]),
                    (right_a, [1.0, v0]),
                    (right_b, [1.0, v1]),
                    (left_b, [0.0, v1]),
                ];
                for (pos, uv) in corners {
                    verts.push(Vertex {
                        pos,
                        normal,
                        uv,
                        tangent: [
                            stroke.points[index].across[0],
                            stroke.points[index].across[1],
                            stroke.points[index].across[2],
                            1.0,
                        ],
                    });
                }
                // Counter-clockwise from above for a +Y deck.
                indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
            }
        }
        for patch in patches.iter().filter(|patch| patch.colour == colour) {
            for triangle in &patch.triangles {
                // Keep every arrow triangle facing up: the renderer culls.
                let mut triangle = *triangle;
                if triangle_faces_up(triangle) < 0.0 {
                    triangle.swap(1, 2);
                }
                let base = verts.len() as u32;
                let fwd = glam::Vec3::from(patch.heading).normalize_or_zero();
                let right = glam::Vec3::new(-fwd.z, 0.0, fwd.x);
                let uv_scale = 1.0 / design.wear_uv_metres().max(0.5);
                for pos in triangle {
                    let p = glam::Vec3::from(pos);
                    verts.push(Vertex {
                        pos,
                        normal: [0.0, 1.0, 0.0],
                        uv: [p.dot(right) * uv_scale, p.dot(fwd) * uv_scale],
                        tangent: [patch.heading[0], patch.heading[1], patch.heading[2], 1.0],
                    });
                }
                indices.extend_from_slice(&[base, base + 1, base + 2]);
            }
        }
        batches.push(PaintBatch {
            colour,
            material: PaintMaterial {
                rgb: colour.rgb(design),
                roughness: design.roughness,
                metallic: 0.0,
                uv_metres: design.wear_uv_metres(),
                depth_bias_units: PAINT_DEPTH_BIAS_UNITS,
            },
            mesh: CpuMesh { verts, indices },
            stroke_count,
            patch_count,
        });
    }
    batches
}

// ---------------------------------------------------------------------------
// Signals
// ---------------------------------------------------------------------------

fn build_signals(
    document: &StreetDocument,
    config: &RoadDetailConfig,
    manifest: &PaintManifest,
    diagnostics: &mut Vec<String>,
) -> SignalSystem {
    let mut system = SignalSystem::default();
    for junction in &document.junctions {
        let approaches: Vec<&Approach> = junction
            .approaches
            .iter()
            .filter(|approach| {
                document
                    .section(&approach.section_id)
                    .is_some_and(|section| section.access.contains(&Access::Drive))
            })
            .collect();
        if approaches.len() < 2 {
            continue;
        }
        let deck_y = junction_deck_y(document, junction);
        let tagged = document.envelopes.iter().any(|envelope| {
            envelope.purpose == EnvelopePurpose::SignalVisibility
                && envelope.y_min_m <= deck_y + 6.0
                && envelope.y_max_m >= deck_y - 1.0
                && polygons_touch(&envelope.polygon_xz, &junction.footprint_xz)
        });
        let (evidence, note) = if tagged {
            (
                SignalEvidence::Tagged,
                "document reserves signal visibility at this node".to_string(),
            )
        } else {
            match manifest.override_for(&junction.id) {
                Some(entry) if entry.reviewed => (
                    SignalEvidence::Authored,
                    entry
                        .reason
                        .clone()
                        .unwrap_or_else(|| "reviewed authored install".to_string()),
                ),
                Some(_) => {
                    diagnostics.push(format!(
                        "[signals] {} has an unreviewed authored install; ignored (a crosswalk alone is not a signal)",
                        junction.id
                    ));
                    continue;
                }
                None => {
                    diagnostics.push(format!(
                        "[signals] {} is uncontrolled: no tagged signal and no reviewed override",
                        junction.id
                    ));
                    continue;
                }
            }
        };

        let plan = build_plan(
            document,
            junction,
            &approaches,
            evidence,
            note,
            &config.timing,
            diagnostics,
        );
        system.plans.push(plan);
    }
    system
        .plans
        .sort_by(|a, b| a.junction_id.cmp(&b.junction_id));
    system
}

fn junction_deck_y(document: &StreetDocument, junction: &Junction) -> f32 {
    let mut sum = 0.0;
    let mut count = 0.0;
    for approach in &junction.approaches {
        if let Some(section) = document.section(&approach.section_id) {
            if let Ok(sample) = section.sample(section.port_station(approach.end)) {
                sum += sample.xyz[1];
                count += 1.0;
            }
        }
    }
    if count > 0.0 { sum / count } else { 0.0 }
}

fn build_plan(
    document: &StreetDocument,
    junction: &Junction,
    approaches: &[&Approach],
    evidence: SignalEvidence,
    note: String,
    timing: &SignalTiming,
    diagnostics: &mut Vec<String>,
) -> SignalPlan {
    let mut sorted: Vec<&Approach> = approaches.to_vec();
    sorted.sort_by(|a, b| a.id.cmp(&b.id));

    // Deterministic bearing clustering: an approach joins a group when its entry
    // bearing is parallel or antiparallel to the group's axis.
    let mut groups: Vec<ApproachGroup> = Vec::new();
    let mut entry: BTreeMap<String, ([f32; 3], f32, String)> = BTreeMap::new();
    for approach in &sorted {
        let Some(section) = document.section(&approach.section_id) else {
            continue;
        };
        let port = section.port_station(approach.end);
        if section.sample(port).is_err() {
            continue;
        }
        let Some(bearing) = arrival_bearing(section, approach) else {
            diagnostics.push(format!(
                "[signals] {} is attached to the end its one-way travel leaves by; no head",
                approach.id
            ));
            continue;
        };
        let stop = approach
            .stop_station_m
            .unwrap_or_else(|| default_stop_station(section, approach));
        entry.insert(approach.id.clone(), (bearing, stop, section.id.clone()));
        let existing = groups.iter_mut().find(|group| {
            let alignment = dot(group.axis, bearing);
            alignment.abs() > 0.7
        });
        match existing {
            Some(group) => group.approach_ids.push(approach.id.clone()),
            None => groups.push(ApproachGroup {
                id: format!("g{}", groups.len() + 1),
                approach_ids: vec![approach.id.clone()],
                axis: bearing,
            }),
        }
    }
    if groups.len() > 2 {
        diagnostics.push(format!(
            "[signals] {} has {} approach groups; only the first two get a phase, the rest stay red until a reviewed multi-phase plan exists",
            junction.id,
            groups.len()
        ));
    }
    let active: Vec<ApproachGroup> = groups.iter().take(2).cloned().collect();

    // Every distinct group pair conflicts: two groups exist precisely because
    // their bearings are not a legal simultaneous pair.
    let mut conflicts = Vec::new();
    for i in 0..active.len() {
        for j in (i + 1)..active.len() {
            conflicts.push((active[i].id.clone(), active[j].id.clone()));
        }
    }

    let deck_y = junction_deck_y(document, junction);
    let mut heads = Vec::new();
    let mut stops = Vec::new();
    for approach in &sorted {
        let Some((bearing, stop, section_id)) = entry.get(&approach.id) else {
            continue;
        };
        let Some(section) = document.section(section_id) else {
            continue;
        };
        let group = active
            .iter()
            .find(|group| group.approach_ids.contains(&approach.id))
            .map(|group| group.id.clone());
        let Some(group) = group else {
            continue;
        };
        stops.push(StopConstraint {
            approach_id: approach.id.clone(),
            section_id: section_id.clone(),
            group: group.clone(),
            station_m: *stop,
        });
        // Pole on the kerb to the right of approach travel, set back from the
        // kerb line, shifted upstream if it would block a door.
        let sign = match approach_direction(approach) {
            TravelDirection::Forward => 1.0,
            TravelDirection::Backward => -1.0,
        };
        let half = section.width_m.unwrap_or(5.0) * 0.5;
        let mut pole_station = *stop;
        let mut sample = match section.sample(pole_station) {
            Ok(sample) => sample,
            Err(error) => {
                diagnostics.push(format!("[signals] {} pole: {error}", approach.id));
                continue;
            }
        };
        for _ in 0..6 {
            let lateral = sign * (half + SIGNAL_HEAD_KERB_OFFSET_M);
            let xz = [
                sample.xyz[0] + sample.side[0] * lateral,
                sample.xyz[2] + sample.side[2] * lateral,
            ];
            let blocked = document.envelopes.iter().any(|envelope| {
                envelope.purpose == EnvelopePurpose::Door
                    && envelope.y_min_m <= deck_y + 2.0
                    && envelope.y_max_m >= deck_y - 0.5
                    && point_in_polygon(xz, &envelope.polygon_xz)
            });
            if !blocked {
                break;
            }
            pole_station -= sign * 1.0;
            sample = match section.sample(pole_station) {
                Ok(sample) => sample,
                Err(_) => break,
            };
            diagnostics.push(format!(
                "[signals] {} pole moved upstream to {:.1} m to clear a door",
                approach.id, pole_station
            ));
        }
        let lateral = sign * (half + SIGNAL_HEAD_KERB_OFFSET_M);
        let position = [
            sample.xyz[0] + sample.side[0] * lateral,
            sample.xyz[1],
            sample.xyz[2] + sample.side[2] * lateral,
        ];
        heads.push(SignalHead {
            id: format!("s:{}:{}", junction.id, approach.id),
            junction_id: junction.id.clone(),
            kind: HeadKind::Vehicle,
            approach_id: Some(approach.id.clone()),
            crossing_id: None,
            group,
            position,
            facing: [-bearing[0], 0.0, -bearing[2]],
        });
    }

    // Crossings over this junction's approaches get a pedestrian head pair and a
    // walk phase that never overlaps the crossed traffic.
    let mut crossings = Vec::new();
    let mut seen_crossings: BTreeSet<String> = BTreeSet::new();
    for approach in &sorted {
        let Some(section) = document.section(&approach.section_id) else {
            continue;
        };
        let group = active
            .iter()
            .find(|group| group.approach_ids.contains(&approach.id))
            .map(|group| group.id.clone());
        let Some(group) = group else {
            continue;
        };
        for crossing in crossing_matches(document, section) {
            let centre_xz = polygon_centroid(&crossing.envelope.polygon_xz);
            let distance = planar_distance_to_polygon(centre_xz, &junction.footprint_xz);
            if distance > LEGACY_LIGHT_RADIUS_M {
                continue;
            }
            let sample = match section.sample((crossing.station_m[0] + crossing.station_m[1]) * 0.5)
            {
                Ok(sample) => sample,
                Err(_) => continue,
            };
            let half = section.width_m.unwrap_or(5.0) * 0.5 + 0.6;
            let deck = sample.xyz[1];
            let crossing_id = crossing.envelope.surface_id.clone();
            if !seen_crossings.insert(crossing_id.clone()) {
                // The same zebra can touch two approaches at a corner; one
                // control group owns it, so one head pair is enough.
                continue;
            }
            let mut head_ids = Vec::new();
            for (suffix, sign) in [("near", 1.0f32), ("far", -1.0f32)] {
                let head_id = format!("p:{crossing_id}:{suffix}");
                head_ids.push(head_id.clone());
                heads.push(SignalHead {
                    id: head_id,
                    junction_id: junction.id.clone(),
                    kind: HeadKind::Pedestrian,
                    approach_id: None,
                    crossing_id: Some(crossing_id.clone()),
                    group: group.clone(),
                    position: [
                        centre_xz[0] + sample.side[0] * half * sign,
                        deck,
                        centre_xz[1] + sample.side[2] * half * sign,
                    ],
                    facing: [-sample.side[0] * sign, 0.0, -sample.side[2] * sign],
                });
            }
            crossings.push(CrossingControl {
                crossing_id,
                section_id: section.id.clone(),
                crossed_group: group.clone(),
                heads: head_ids,
            });
        }
    }

    // Two-phase default: A green, A amber, all red, B green, B amber, all red.
    let mut phases = Vec::new();
    for group in &active {
        let walk: Vec<String> = crossings
            .iter()
            .filter(|crossing| crossing.crossed_group != group.id)
            .map(|crossing| crossing.crossing_id.clone())
            .collect();
        phases.push(SignalPhase {
            kind: PhaseKind::Green,
            green: vec![group.id.clone()],
            amber: Vec::new(),
            walk,
            duration_s: timing.green_s.max(1.0),
        });
        phases.push(SignalPhase {
            kind: PhaseKind::Amber,
            green: Vec::new(),
            amber: vec![group.id.clone()],
            walk: Vec::new(),
            duration_s: timing.amber_s.max(0.5),
        });
        phases.push(SignalPhase {
            kind: PhaseKind::AllRed,
            green: Vec::new(),
            amber: Vec::new(),
            walk: Vec::new(),
            duration_s: timing.all_red_s.max(0.0),
        });
    }
    if phases.is_empty() {
        phases.push(SignalPhase {
            kind: PhaseKind::AllRed,
            green: Vec::new(),
            amber: Vec::new(),
            walk: Vec::new(),
            duration_s: 1.0,
        });
    }
    let cycle_s: f32 = phases.iter().map(|phase| phase.duration_s).sum();

    SignalPlan {
        junction_id: junction.id.clone(),
        surface_id: junction.surface_id.clone(),
        layer: junction.layer,
        groups: active,
        conflicts,
        phases,
        heads,
        stops,
        crossings,
        cycle_s,
        offset_s: timing.offset_s,
        evidence,
        evidence_note: note,
    }
}

impl SignalPlan {
    /// Phase and elapsed time inside it at a simulation instant.
    pub fn phase_at(&self, sim_seconds: f32) -> (usize, f32) {
        if self.cycle_s <= 1e-4 {
            return (0, 0.0);
        }
        let mut t = (sim_seconds + self.offset_s).rem_euclid(self.cycle_s);
        for (index, phase) in self.phases.iter().enumerate() {
            if t < phase.duration_s {
                return (index, t);
            }
            t -= phase.duration_s;
        }
        (
            self.phases.len().saturating_sub(1),
            self.phases
                .last()
                .map(|phase| phase.duration_s)
                .unwrap_or(0.0),
        )
    }

    /// The one controller output: heads, pedestrian aspects and stop constraints.
    pub fn frame(&self, sim_seconds: f32) -> SignalFrame {
        let (index, _) = self.phase_at(sim_seconds);
        let phase = &self.phases[index.min(self.phases.len() - 1)];
        let mut vehicle = BTreeMap::new();
        for group in &self.groups {
            let aspect = if phase.green.contains(&group.id) {
                Aspect::Green
            } else if phase.amber.contains(&group.id) {
                Aspect::Amber
            } else {
                Aspect::Red
            };
            vehicle.insert(group.id.clone(), aspect);
        }
        let mut pedestrian = BTreeMap::new();
        for crossing in &self.crossings {
            pedestrian.insert(
                crossing.crossing_id.clone(),
                if phase.walk.contains(&crossing.crossing_id) {
                    PedAspect::Walk
                } else {
                    PedAspect::DontWalk
                },
            );
        }
        let stops = self
            .stops
            .iter()
            .map(|stop| {
                let aspect = vehicle.get(&stop.group).copied().unwrap_or(Aspect::Red);
                StopState {
                    approach_id: stop.approach_id.clone(),
                    section_id: stop.section_id.clone(),
                    station_m: stop.station_m,
                    aspect,
                    requires_stop: aspect.requires_stop(),
                }
            })
            .collect();
        SignalFrame {
            phase_index: index,
            phase_kind: phase.kind,
            vehicle,
            pedestrian,
            stops,
        }
    }

    /// Visual heads read from the same controller frame.
    pub fn head_views(&self, sim_seconds: f32) -> Vec<HeadView> {
        let frame = self.frame(sim_seconds);
        self.heads
            .iter()
            .map(|head| match head.kind {
                HeadKind::Vehicle => HeadView {
                    head_id: head.id.clone(),
                    kind: head.kind,
                    position: head.position,
                    facing: head.facing,
                    aspect: frame.vehicle.get(&head.group).copied(),
                    pedestrian: None,
                },
                HeadKind::Pedestrian => HeadView {
                    head_id: head.id.clone(),
                    kind: head.kind,
                    position: head.position,
                    facing: head.facing,
                    aspect: None,
                    pedestrian: head
                        .crossing_id
                        .as_ref()
                        .and_then(|id| frame.pedestrian.get(id).copied()),
                },
            })
            .collect()
    }

    /// Does any conflicting pair hold green at the same instant?
    pub fn conflicting_greens(&self, sim_seconds: f32) -> Option<(String, String)> {
        let frame = self.frame(sim_seconds);
        self.conflicts.iter().find_map(|(a, b)| {
            let ga = frame.vehicle.get(a).copied().unwrap_or(Aspect::Red) == Aspect::Green;
            let gb = frame.vehicle.get(b).copied().unwrap_or(Aspect::Red) == Aspect::Green;
            if ga && gb {
                Some((a.clone(), b.clone()))
            } else {
                None
            }
        })
    }
}

impl SignalSystem {
    pub fn plan(&self, junction_id: &str) -> Option<&SignalPlan> {
        self.plans
            .iter()
            .find(|plan| plan.junction_id == junction_id)
    }

    /// Head states for every plan, for the renderer's instance list.
    pub fn head_views(&self, sim_seconds: f32) -> Vec<HeadView> {
        let mut out = Vec::new();
        for plan in &self.plans {
            out.extend(plan.head_views(sim_seconds));
        }
        out
    }

    /// Stop constraints for every plan, for the traffic adapter.
    pub fn stop_states(&self, sim_seconds: f32) -> Vec<StopState> {
        let mut out = Vec::new();
        for plan in &self.plans {
            out.extend(plan.frame(sim_seconds).stops);
        }
        out
    }
}

/// Remove legacy lights that sit on a controlled node and report their ids.
///
/// The caller (C) adapts `MetaIntersection` rows into [`LegacySignal`], calls
/// this once after integration, and disables whatever comes back.  A light is
/// stripped when it is on the plan's deck and close enough to the plan's stop
/// cluster that two controllers would command the same traffic.
pub fn strip_conflicting_legacy_lights(
    system: &SignalSystem,
    legacy: &mut Vec<LegacySignal>,
) -> Vec<String> {
    let mut stripped = Vec::new();
    legacy.retain(|light| {
        let conflict = system.plans.iter().any(|plan| {
            if plan.heads.is_empty() {
                return false;
            }
            if (light.y_m - plan_deck_y(plan)).abs() > LEGACY_LIGHT_LEVEL_TOLERANCE_M {
                return false;
            }
            plan.center_distance(light.center_xz) <= LEGACY_LIGHT_RADIUS_M + light.radius_m.max(0.0)
        });
        if conflict {
            stripped.push(light.id.clone());
            false
        } else {
            true
        }
    });
    stripped.sort();
    stripped
}

/// Deterministic streetlamp/signal-pole bracket mount aligned with a controlled
/// intersection head so poles and overhead luminaire arms share one datum.
#[derive(Clone, Debug, PartialEq)]
pub struct LampBracketAnchor {
    pub head_id: String,
    pub junction_id: String,
    /// Pole base position on the sidewalk behind the kerb line.
    pub base_pos: [f32; 3],
    /// Unit horizontal direction the bracket arm reaches toward the carriageway.
    pub arm_dir: [f32; 3],
    /// Bracket mount height above `base_pos[1]` (m).
    pub mount_height_m: f32,
    /// Horizontal arm reach (m).
    pub reach_m: f32,
}

/// Derives overhead streetlamp/signal bracket anchors from controlled vehicle
/// heads while keeping pole bases strictly behind `SIGNAL_HEAD_KERB_OFFSET_M`.
pub fn corridor_lamp_brackets(plans: &[SignalPlan]) -> Vec<LampBracketAnchor> {
    let mut out = Vec::new();
    for plan in plans {
        for head in &plan.heads {
            if head.kind != HeadKind::Vehicle {
                continue;
            }
            let dir = normalize_xz(head.facing);
            let dir = if dot(dir, dir) > 0.25 {
                dir
            } else {
                [1.0, 0.0, 0.0]
            };
            out.push(LampBracketAnchor {
                head_id: head.id.clone(),
                junction_id: plan.junction_id.clone(),
                base_pos: head.position,
                arm_dir: dir,
                mount_height_m: SIGNAL_HEAD_HEIGHT_M + 1.45,
                reach_m: SIGNAL_BRACKET_REACH_M,
            });
        }
    }
    out.sort_by(|a, b| a.head_id.cmp(&b.head_id));
    out
}

/// Mean height of a plan's heads, i.e. the deck the plan controls.
fn plan_deck_y(plan: &SignalPlan) -> f32 {
    if plan.heads.is_empty() {
        return f32::NAN;
    }
    plan.heads.iter().map(|head| head.position[1]).sum::<f32>() / plan.heads.len() as f32
}

impl SignalPlan {
    /// Approximate plan centre used to decide legacy-light conflicts.
    fn center_distance(&self, point: [f32; 2]) -> f32 {
        if self.heads.is_empty() {
            return f32::MAX;
        }
        let mut centre = [0.0f32; 2];
        for head in &self.heads {
            centre[0] += head.position[0];
            centre[1] += head.position[2];
        }
        centre[0] /= self.heads.len() as f32;
        centre[1] /= self.heads.len() as f32;
        ((point[0] - centre[0]).powi(2) + (point[1] - centre[1]).powi(2)).sqrt()
    }
}

// ---------------------------------------------------------------------------
// Geometry helpers
// ---------------------------------------------------------------------------

fn polygon_line_intervals(polygon: &[[f32; 2]], line: f32) -> Vec<(f32, f32)> {
    if polygon.len() < 3 {
        return Vec::new();
    }
    let mut crossings = Vec::new();
    for index in 0..polygon.len() {
        let a = polygon[index];
        let b = polygon[(index + 1) % polygon.len()];
        let (a_line, b_line) = (a[1], b[1]);
        if (a_line > line) == (b_line > line) {
            continue;
        }
        let t = (line - a_line) / (b_line - a_line);
        crossings.push(a[0] + (b[0] - a[0]) * t);
    }
    crossings.sort_by(f32::total_cmp);
    let mut out = Vec::new();
    for pair in crossings.chunks(2) {
        if pair.len() == 2 && pair[1] - pair[0] > 1e-4 {
            out.push((pair[0], pair[1]));
        }
    }
    out
}

fn project_xz_to_section(section: &Section, point: [f32; 2]) -> [f32; 2] {
    let stations = section.stations();
    let mut best = (f32::MAX, stations.first().copied().unwrap_or(0.0));
    for index in 0..section.xyz_m.len().saturating_sub(1) {
        let a = section.xyz_m[index];
        let b = section.xyz_m[index + 1];
        let ab = [b[0] - a[0], b[2] - a[2]];
        let ap = [point[0] - a[0], point[1] - a[2]];
        let len2 = ab[0] * ab[0] + ab[1] * ab[1];
        let t = if len2 <= 1e-9 {
            0.0
        } else {
            ((ap[0] * ab[0] + ap[1] * ab[1]) / len2).clamp(0.0, 1.0)
        };
        let q = [a[0] + ab[0] * t, a[2] + ab[1] * t];
        let d2 = (point[0] - q[0]).powi(2) + (point[1] - q[1]).powi(2);
        if d2 < best.0 {
            let station = stations[index] + (stations[index + 1] - stations[index]) * t;
            best = (d2, station);
        }
    }
    let Ok(sample) = section.sample(best.1) else {
        return [best.1, 0.0];
    };
    let offset = [point[0] - sample.xyz[0], point[1] - sample.xyz[2]];
    let lateral = offset[0] * sample.side[0] + offset[1] * sample.side[2];
    [best.1, lateral]
}

/// Clip a stroke against every keep-out whose height band contains the paint.
fn clip_stroke(
    stroke: &PaintStroke,
    keep_outs: &[PaintKeepOut],
) -> (Vec<PaintStroke>, Vec<KeepOutReason>) {
    let mut pieces = vec![stroke.clone()];
    let mut reasons = Vec::new();
    for keep_out in keep_outs {
        if keep_out.polygon_xz.len() < 3 {
            continue;
        }
        let mut next = Vec::new();
        let mut changed = false;
        for piece in &pieces {
            let y_min = piece
                .points
                .iter()
                .map(|point| point.pos[1])
                .fold(f32::MAX, f32::min);
            let y_max = piece
                .points
                .iter()
                .map(|point| point.pos[1])
                .fold(f32::MIN, f32::max);
            if !keep_out.overlaps_height(y_min, y_max) {
                next.push(piece.clone());
                continue;
            }
            let split = split_out_of_polygon(piece, &keep_out.polygon_xz);
            let removed = split.len() != 1
                || split.first().map(|one| one.points.len()) != Some(piece.points.len());
            if removed {
                changed = true;
            }
            next.extend(split);
        }
        if changed {
            reasons.push(keep_out.reason);
        }
        pieces = next;
        if pieces.is_empty() {
            break;
        }
    }
    pieces.retain(|piece| piece.points.len() >= 2);
    (pieces, reasons)
}

fn split_out_of_polygon(stroke: &PaintStroke, polygon: &[[f32; 2]]) -> Vec<PaintStroke> {
    if stroke.points.len() < 2 {
        return Vec::new();
    }
    let mut pieces: Vec<PaintStroke> = Vec::new();
    let mut current: Vec<PaintPoint> = Vec::new();
    for pair in stroke.points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let mut cuts = vec![0.0f32, 1.0f32];
        for index in 0..polygon.len() {
            let p = polygon[index];
            let q = polygon[(index + 1) % polygon.len()];
            let seg_a = [a.pos[0], a.pos[2]];
            let seg_b = [b.pos[0], b.pos[2]];
            if let Some(t) = segment_intersection_t(seg_a, seg_b, p, q) {
                if t > 1e-4 && t < 1.0 - 1e-4 {
                    cuts.push(t);
                }
            }
        }
        cuts.sort_by(f32::total_cmp);
        cuts.dedup_by(|left, right| (*left - *right).abs() < 1e-5);
        for window in cuts.windows(2) {
            let (t0, t1) = (window[0], window[1]);
            if t1 - t0 < 1e-5 {
                continue;
            }
            let mid = lerp_point(a, b, (t0 + t1) * 0.5);
            if point_in_polygon([mid.pos[0], mid.pos[2]], polygon) {
                if !current.is_empty() {
                    if current.len() >= 2 {
                        pieces.push(stroke_with(stroke, std::mem::take(&mut current)));
                    } else {
                        current.clear();
                    }
                }
                continue;
            }
            if current.is_empty() {
                current.push(lerp_point(a, b, t0));
            }
            current.push(lerp_point(a, b, t1));
        }
    }
    if current.len() >= 2 {
        pieces.push(stroke_with(stroke, current));
    }
    pieces
}

fn stroke_with(template: &PaintStroke, points: Vec<PaintPoint>) -> PaintStroke {
    PaintStroke {
        points,
        ..template.clone()
    }
}

fn lerp_point(a: PaintPoint, b: PaintPoint, t: f32) -> PaintPoint {
    PaintPoint {
        pos: lerp3(a.pos, b.pos, t),
        across: normalize_xz(lerp3(a.across, b.across, t)),
        normal: normalize3(lerp3(a.normal, b.normal, t)),
    }
}

fn segment_intersection_t(a: [f32; 2], b: [f32; 2], p: [f32; 2], q: [f32; 2]) -> Option<f32> {
    let r = [b[0] - a[0], b[1] - a[1]];
    let s = [q[0] - p[0], q[1] - p[1]];
    let denom = r[0] * s[1] - r[1] * s[0];
    if denom.abs() < 1e-9 {
        return None;
    }
    let ap = [p[0] - a[0], p[1] - a[1]];
    let t = (ap[0] * s[1] - ap[1] * s[0]) / denom;
    let u = (ap[0] * r[1] - ap[1] * r[0]) / denom;
    if (-1e-4..=1.0 + 1e-4).contains(&t) && (-1e-4..=1.0 + 1e-4).contains(&u) {
        Some(t.clamp(0.0, 1.0))
    } else {
        None
    }
}

fn xz_overlap_envelope_section(polygon: &[[f32; 2]], section: &Section) -> bool {
    let mut bounds = [[f32::MAX, f32::MAX], [f32::MIN, f32::MIN]];
    for point in polygon {
        bounds[0][0] = bounds[0][0].min(point[0]);
        bounds[0][1] = bounds[0][1].min(point[1]);
        bounds[1][0] = bounds[1][0].max(point[0]);
        bounds[1][1] = bounds[1][1].max(point[1]);
    }
    let mut section_bounds = [[f32::MAX, f32::MAX], [f32::MIN, f32::MIN]];
    for point in &section.xyz_m {
        section_bounds[0][0] = section_bounds[0][0].min(point[0]);
        section_bounds[0][1] = section_bounds[0][1].min(point[2]);
        section_bounds[1][0] = section_bounds[1][0].max(point[0]);
        section_bounds[1][1] = section_bounds[1][1].max(point[2]);
    }
    let half = section.width_m.unwrap_or(6.0) * 0.5;
    bounds[1][0] + half >= section_bounds[0][0]
        && bounds[0][0] - half <= section_bounds[1][0]
        && bounds[1][1] + half >= section_bounds[0][1]
        && bounds[0][1] - half <= section_bounds[1][1]
}

fn polygons_touch(a: &[[f32; 2]], b: &[[f32; 2]]) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    for point in a {
        if point_in_polygon(*point, b) {
            return true;
        }
    }
    for point in b {
        if point_in_polygon(*point, a) {
            return true;
        }
    }
    for index in 0..a.len() {
        let p = a[index];
        let q = a[(index + 1) % a.len()];
        for other in 0..b.len() {
            if segment_intersection_t(p, q, b[other], b[(other + 1) % b.len()]).is_some() {
                return true;
            }
        }
    }
    false
}

fn polygon_centroid(polygon: &[[f32; 2]]) -> [f32; 2] {
    if polygon.is_empty() {
        return [0.0, 0.0];
    }
    let mut sum = [0.0f32; 2];
    for point in polygon {
        sum[0] += point[0];
        sum[1] += point[1];
    }
    [sum[0] / polygon.len() as f32, sum[1] / polygon.len() as f32]
}

fn planar_distance_to_polygon(point: [f32; 2], polygon: &[[f32; 2]]) -> f32 {
    if polygon.len() < 2 {
        return f32::MAX;
    }
    if point_in_polygon(point, polygon) {
        return 0.0;
    }
    let mut best = f32::MAX;
    for index in 0..polygon.len() {
        let a = polygon[index];
        let b = polygon[(index + 1) % polygon.len()];
        best = best.min(point_segment_distance(point, a, b));
    }
    best
}

fn point_segment_distance(point: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let ap = [point[0] - a[0], point[1] - a[1]];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if len2 <= 1e-9 {
        0.0
    } else {
        ((ap[0] * ab[0] + ap[1] * ab[1]) / len2).clamp(0.0, 1.0)
    };
    let q = [a[0] + ab[0] * t, a[1] + ab[1] * t];
    ((point[0] - q[0]).powi(2) + (point[1] - q[1]).powi(2)).sqrt()
}

pub(crate) fn point_in_polygon(point: [f32; 2], polygon: &[[f32; 2]]) -> bool {
    if polygon.len() < 3 {
        return false;
    }
    for index in 0..polygon.len() {
        let a = polygon[index];
        let b = polygon[(index + 1) % polygon.len()];
        if point_segment_distance(point, a, b) < 1e-4 {
            return true;
        }
    }
    let mut inside = false;
    let mut previous = polygon[polygon.len() - 1];
    for current in polygon {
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

fn triangle_faces_up(triangle: [[f32; 3]; 3]) -> f32 {
    let a = triangle[0];
    let b = triangle[1];
    let c = triangle[2];
    (b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2])
}

fn distance3(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt()
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: [f32; 3], factor: f32) -> [f32; 3] {
    [a[0] * factor, a[1] * factor, a[2] * factor]
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let length = dot(v, v).sqrt();
    if length <= 1e-9 {
        [0.0, 1.0, 0.0]
    } else {
        [v[0] / length, v[1] / length, v[2] / length]
    }
}

fn normalize_xz(v: [f32; 3]) -> [f32; 3] {
    let length = (v[0] * v[0] + v[2] * v[2]).sqrt();
    if length <= 1e-9 {
        [1.0, 0.0, 0.0]
    } else {
        [v[0] / length, 0.0, v[2] / length]
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
    digest
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

// ---------------------------------------------------------------------------
// Tests — roadmap §5 evidence
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> StreetDocument {
        StreetDocument::fixture().expect("the v0.2.12 contract fixture must validate")
    }

    fn compile(doc: &StreetDocument) -> RoadDetails {
        compile_cq_road_details(doc, &RoadDetailConfig::default())
    }

    fn manifest(json: &str) -> PaintManifest {
        PaintManifest::parse(json).expect("test manifest parses")
    }

    fn merged_intervals(mut values: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
        values.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out: Vec<(f32, f32)> = Vec::new();
        for (a, b) in values {
            match out.last_mut() {
                Some(last) if a <= last.1 + 1e-3 => last.1 = last.1.max(b),
                _ => out.push((a, b)),
            }
        }
        out
    }

    fn station_span(section: &Section, stroke: &PaintStroke) -> (f32, f32) {
        let first = stroke.points.first().expect("non-empty stroke");
        let last = stroke.points.last().expect("non-empty stroke");
        let a = project_xz_to_section(section, [first.pos[0], first.pos[2]])[0];
        let b = project_xz_to_section(section, [last.pos[0], last.pos[2]])[0];
        (a.min(b), a.max(b))
    }

    // ----------------------------------------------------------------- paint

    #[test]
    fn fixture_receives_the_expected_marking_recipe() {
        let document = fixture();
        let details = compile(&document);
        let paint = &details.paint;

        assert!(
            paint.stats.yellow_strokes > 0,
            "two-way roads need a yellow separation"
        );
        assert!(
            paint.stats.zebra_strokes >= 6,
            "the crossing must be a real zebra"
        );
        assert_eq!(
            paint.stats.arrows, 1,
            "only the reviewed manifest arrow is painted"
        );
        assert_eq!(paint.batches.len(), 2, "one mesh per paint colour");

        // Every painted surface is a carriageway the document knows.
        for stroke in &paint.strokes {
            let section = document
                .section(&stroke.section_id)
                .expect("owning section");
            assert_eq!(
                stroke.surface_id, section.surface_id,
                "paint must carry its own deck identity"
            );
        }
        // A pedestrian plaza edge and an unmeasured alley get no lane paint.
        assert!(
            paint
                .strokes
                .iter()
                .all(|stroke| stroke.section_id != "cz:plaza:edge"),
            "Ronan's stroll must not be paved with lane paint"
        );
        assert!(
            paint
                .strokes
                .iter()
                .all(|stroke| stroke.section_id != "cz:alley:unnamed")
        );
        assert!(paint.stats.sections_without_width >= 1);
        assert!(
            details
                .diagnostics
                .iter()
                .any(|line| line.contains("missing width is not 0 m")),
            "an unmeasured width must be reported, not guessed"
        );
        // The digest is stable for unchanged inputs.
        assert_eq!(details.digest(), compile(&document).digest());
        assert_eq!(details.digest().len(), 64);
    }

    #[test]
    fn one_way_bend_has_no_yellow_and_follows_legal_travel() {
        let mut document = fixture();
        // Bend the one-way run and remove the reference to a junction: a
        // one-way street must never grow a centre separation line.
        let section = document
            .sections
            .iter_mut()
            .find(|section| section.id == "cz:zr:nb")
            .unwrap();
        section.xyz_m = vec![
            [560.0, 200.0, 880.0],
            [562.0, 200.0, 850.0],
            [570.0, 200.0, 820.0],
            [582.0, 200.0, 790.0],
            [590.0, 200.0, 760.0],
        ];
        section.station0_m = 0.0;
        let details = compile(&document);
        let strokes: Vec<&PaintStroke> = details
            .paint
            .strokes
            .iter()
            .filter(|stroke| stroke.section_id == "cz:zr:nb")
            .collect();
        assert!(!strokes.is_empty(), "the bend must still be marked");
        assert!(
            strokes
                .iter()
                .all(|stroke| stroke.colour == PaintColour::White),
            "a one-way carriageway has no opposing flow to separate"
        );
        assert!(
            strokes
                .iter()
                .any(|stroke| stroke.kind == PaintKind::LaneDivider),
            "two same-direction lanes need a white divider"
        );
        assert_eq!(
            strokes
                .iter()
                .filter(|stroke| stroke.kind == PaintKind::EdgeLine)
                .count(),
            2
        );
        // The paint follows the bend rather than a straight chord.
        for stroke in &strokes {
            let first = stroke.points.first().unwrap().pos;
            let last = stroke.points.last().unwrap().pos;
            let chord_mid = [(first[0] + last[0]) * 0.5, (first[2] + last[2]) * 0.5];
            let actual = stroke
                .points
                .iter()
                .map(|point| {
                    ((point.pos[0] - chord_mid[0]).powi(2) + (point.pos[2] - chord_mid[1]).powi(2))
                        .sqrt()
                })
                .fold(0.0f32, f32::max);
            if (first[2] - last[2]).abs() > 60.0 {
                assert!(
                    actual > 1.0,
                    "{:?} looks like a straight chord across the bend",
                    stroke.kind
                );
            }
        }
    }

    #[test]
    fn backward_one_way_arrow_points_along_legal_travel() {
        // A minimal synthetic junction: one `oneway=-1` section entering, one
        // two-way section leaving.  Legal travel runs `to -> from`, so the arrow
        // must point at the point order's reverse and sit on the driver's right.
        let json = r#"{
          "schema": 1, "doc": "t", "frame": "cq_slice_xz_m", "source_manifest": "t",
          "coverage": {"polygon_xz": [[500,700],[700,700],[700,900],[500,900]]},
          "names": [{"id":"n:t","zh":"测试路","en":"Test Rd","source":"fixture","kind":"street"}],
          "sections": [
            {"id":"t:oneway","parent":"t:w1","from":"t:j","to":null,"surface_id":"t:one",
             "layer":0,"access":["walk","drive"],
             "xyz_m":[[600,200,800],[600,200,820],[610,200,840]],
             "station0_m":0.0,"width_m":7.0,"width_source":"tagged","material":"asphalt",
             "forward_lanes":0,"backward_lanes":2,"oneway":"backward","name_id":"n:t","clipped":false},
            {"id":"t:other","parent":"t:w2","from":null,"to":"t:j","surface_id":"t:two",
             "layer":0,"access":["walk","drive"],
             "xyz_m":[[600,200,770],[600,200,800]],
             "station0_m":0.0,"width_m":7.0,"width_source":"tagged","material":"asphalt",
             "forward_lanes":1,"backward_lanes":1,"oneway":"two_way","name_id":"n:t","clipped":false}
          ],
          "junctions": [{"id":"t:j","surface_id":"t:j","layer":0,
            "approaches":[
              {"id":"a:one","section_id":"t:oneway","end":"start","movement_group":"one","stop_station_m":null},
              {"id":"a:other","section_id":"t:other","end":"end","movement_group":"two","stop_station_m":null}
            ],
            "allowed_turns":[{"from":"a:one","to":"a:other"}],
            "footprint_xz":[[596,796],[604,796],[604,804],[596,804]]}],
          "envelopes": []
        }"#;
        let document = StreetDocument::parse_validated(json).expect("synthetic junction is valid");
        let config = RoadDetailConfig {
            manifest: Some(manifest(
                r#"{"schema":1,"doc":"t","turn_arrows":[{"section_id":"t:oneway","lane":0,"turn":"through","station_m":11.0,"source":"tagged","reviewed":true}]}"#,
            )),
            ..RoadDetailConfig::default()
        };
        let details = compile_cq_road_details(&document, &config);
        let patch = details
            .paint
            .patches
            .first()
            .expect("the tagged through arrow must be painted");
        assert_eq!(patch.section_id, "t:oneway");
        // Legal travel runs to -> from, i.e. from z = 840 back towards z = 800,
        // so the heading must be -Z even though the point order grows in +Z.
        assert!(
            dot(patch.heading, [0.0, 0.0, -1.0]) > 0.99,
            "arrow heading {:?} ignores oneway=-1",
            patch.heading
        );
        // Lane 0 is the driver's right-hand lane; for a reversed section that is
        // the negative `side` half, so the lateral offset is negative.
        let section = document.section("t:oneway").unwrap();
        let lateral = project_xz_to_section(section, [patch.centroid[0], patch.centroid[2]])[1];
        assert!(
            lateral < -0.5,
            "lane 0 of a backward one-way must sit on the driver's right, got {lateral}"
        );
        // No yellow centre line anywhere on the reversed one-way run.
        assert!(
            details
                .paint
                .strokes
                .iter()
                .filter(|stroke| stroke.section_id == "t:oneway")
                .all(|stroke| stroke.colour == PaintColour::White)
        );
    }

    #[test]
    fn dash_phase_is_continuous_across_a_chunk_split() {
        let document = fixture();
        let baseline = compile(&document);
        let original = document.section("cz:zr:nb").unwrap();
        let baseline_dashes: Vec<(f32, f32)> = baseline
            .paint
            .strokes
            .iter()
            .filter(|stroke| {
                stroke.section_id == "cz:zr:nb" && stroke.kind == PaintKind::LaneDivider
            })
            .map(|stroke| station_span(original, stroke))
            .collect();
        assert!(
            baseline_dashes.len() > 4,
            "the fixture run needs several dashes"
        );

        // Split the run mid-dash at station 47 m (dash cell 45..48).
        let (split, first_id, second_id) = split_section(&document, "cz:zr:nb", 47.0);
        let split_details = compile(&split);
        let mut split_dashes: Vec<(f32, f32)> = Vec::new();
        for id in [&first_id, &second_id] {
            let section = split.section(id).unwrap();
            for stroke in
                split_details.paint.strokes.iter().filter(|stroke| {
                    &stroke.section_id == id && stroke.kind == PaintKind::LaneDivider
                })
            {
                split_dashes.push(station_span(section, stroke));
            }
        }
        assert_eq!(
            split_dashes.len(),
            baseline_dashes.len() + 1,
            "exactly one dash straddles the seam and must become two strokes"
        );
        assert_eq!(
            merged_intervals(split_dashes.clone()),
            merged_intervals(baseline_dashes),
            "the dash pattern must resume at the parent station, not restart"
        );
        // Gaps stay a full 6 m: no doubled dash, no missing segment at the seam.
        let merged = merged_intervals(split_dashes);
        for pair in merged.windows(2) {
            let gap = pair[1].0 - pair[0].1;
            assert!(
                (gap - 6.0).abs() < 0.05,
                "dash gap {gap} m at the seam is not the design 6 m"
            );
        }
    }

    fn split_section(
        document: &StreetDocument,
        id: &str,
        station: f32,
    ) -> (StreetDocument, String, String) {
        let mut out = document.clone();
        let index = out
            .sections
            .iter()
            .position(|section| section.id == id)
            .expect("section exists");
        let original = out.sections[index].clone();
        let stations = original.stations();
        let cut = original.station0_m + station;
        let sample = original
            .sample(cut)
            .expect("split station is inside the section");
        let mut first_xyz: Vec<[f32; 3]> = original
            .xyz_m
            .iter()
            .zip(stations.iter())
            .filter(|(_, s)| **s < cut - 1e-4)
            .map(|(point, _)| *point)
            .collect();
        first_xyz.push(sample.xyz);
        let mut second_xyz = vec![sample.xyz];
        second_xyz.extend(
            original
                .xyz_m
                .iter()
                .zip(stations.iter())
                .filter(|(_, s)| **s > cut + 1e-4)
                .map(|(point, _)| *point),
        );
        let seam = format!("n:{id}:seam");
        let first_id = format!("{id}:a");
        let second_id = format!("{id}:b");
        let mut first = original.clone();
        first.id = first_id.clone();
        first.xyz_m = first_xyz;
        first.to = Some(seam.clone());
        let mut second = original.clone();
        second.id = second_id.clone();
        second.xyz_m = second_xyz;
        second.from = Some(seam);
        second.station0_m = cut;
        out.sections[index] = first;
        out.sections.push(second);
        for run in &mut out.name_runs {
            if run.section_ids.iter().any(|entry| entry == id) {
                run.section_ids.retain(|entry| entry != id);
                run.section_ids.push(first_id.clone());
                run.section_ids.push(second_id.clone());
            }
        }
        out.validate()
            .expect("the split document is a valid street document");
        out.sections.sort_by(|a, b| a.id.cmp(&b.id));
        (out, first_id, second_id)
    }

    #[test]
    fn zebra_stripes_stay_inside_the_crossing_envelope() {
        let document = fixture();
        let details = compile(&document);
        let envelope = document
            .envelopes
            .iter()
            .find(|envelope| envelope.surface_id == "crossing:zhonghua:01")
            .expect("crossing envelope");
        let zebra: Vec<&PaintStroke> = details
            .paint
            .strokes
            .iter()
            .filter(|stroke| stroke.kind == PaintKind::Zebra)
            .collect();
        assert!(zebra.len() >= 6, "a crossing this wide needs several bars");
        assert!(
            zebra
                .iter()
                .all(|stroke| stroke.section_id == "cz:zh:main-s"),
            "the zebra belongs to the deck under the crossing"
        );
        for stroke in &zebra {
            for (left, right) in stroke.edges() {
                assert!(
                    point_in_polygon([left[0], left[2]], &envelope.polygon_xz),
                    "zebra corner {left:?} leaves the crossing envelope"
                );
                assert!(
                    point_in_polygon([right[0], right[2]], &envelope.polygon_xz),
                    "zebra corner {right:?} leaves the crossing envelope"
                );
            }
        }
    }

    #[test]
    fn paint_never_lands_on_an_unrelated_deck() {
        let document = fixture();
        let details = compile(&document);
        let design = PaintDesignValues::default();
        for stroke in &details.paint.strokes {
            let section = document
                .section(&stroke.section_id)
                .expect("owning section");
            let width = section.width_m.expect("painted sections are measured");
            for point in &stroke.points {
                let [station, lateral] =
                    project_xz_to_section(section, [point.pos[0], point.pos[2]]);
                let sample = section.sample(station).expect("paint stays on its section");
                assert!(
                    lateral.abs() <= width * 0.5 + 0.4,
                    "{} point {:?} is {lateral} m off its carriageway",
                    stroke.section_id,
                    point.pos
                );
                let deck = sample.xyz[1] + paint_crown_rise(section, lateral);
                assert!(
                    (point.pos[1] - (deck + design.deck_lift_m)).abs() < 0.03,
                    "{} {point:?} does not sit on its own deck ({deck})",
                    stroke.section_id
                );
                assert!(
                    point.pos[1] > deck + 0.004,
                    "paint must never z-fight or sink into the deck"
                );
                assert!(
                    point.pos[1] < deck + 0.05,
                    "paint must never float above the deck"
                );
            }
        }
        // The overpass keeps its own paint and receives nothing from the street
        // that passes 300 m away; the surface street receives nothing from it.
        for stroke in &details.paint.strokes {
            if stroke.section_id == "cz:cangbai:deck" {
                assert!(
                    stroke.points.iter().all(|point| point.pos[2] < 420.0),
                    "overpass paint escaped its deck"
                );
            } else {
                assert!(
                    stroke.points.iter().all(|point| point.pos[2] < 900.0),
                    "paint landed outside the authored world"
                );
            }
        }
        assert!(
            details
                .paint
                .strokes
                .iter()
                .filter(|stroke| stroke.section_id == "cz:zh:main-s")
                .all(|stroke| stroke.points.iter().all(|point| point.pos[1] < 221.5))
        );
    }

    #[test]
    fn junction_caps_islands_and_drains_clip_through_paint() {
        let document = fixture();
        let details = compile(&document);
        // The junction cap starts at z = 652: the yellow line stops there.
        let yellow = details
            .paint
            .strokes
            .iter()
            .find(|stroke| {
                stroke.section_id == "cz:zh:main-s" && stroke.kind == PaintKind::CentreSeparation
            })
            .expect("yellow separation on the arterial");
        assert!(
            yellow.points.iter().all(|point| point.pos[2] <= 652.2),
            "lane paint must be trimmed at the junction cap"
        );
        assert!(details.paint.stats.junction_cap_clips > 0);

        // An island reservation over the centre line, and a drain over the east
        // edge line, both supplied by R/C because schema v1 has no such purpose.
        let config = RoadDetailConfig {
            keep_outs: vec![
                PaintKeepOut {
                    polygon_xz: vec![
                        [498.0, 618.0],
                        [502.0, 618.0],
                        [502.0, 624.0],
                        [498.0, 624.0],
                    ],
                    y_min_m: 218.0,
                    y_max_m: 222.0,
                    reason: KeepOutReason::Island,
                },
                PaintKeepOut {
                    polygon_xz: vec![
                        [503.6, 630.0],
                        [504.4, 630.0],
                        [504.4, 631.0],
                        [503.6, 631.0],
                    ],
                    y_min_m: 218.0,
                    y_max_m: 222.0,
                    reason: KeepOutReason::Drain,
                },
            ],
            ..RoadDetailConfig::default()
        };
        let clipped = compile_cq_road_details(&document, &config);
        let yellow = clipped
            .paint
            .strokes
            .iter()
            .find(|stroke| {
                stroke.section_id == "cz:zh:main-s" && stroke.kind == PaintKind::CentreSeparation
            })
            .expect("yellow separation survives the island");
        assert!(
            yellow
                .points
                .iter()
                .all(|point| !(point.pos[2] > 618.06 && point.pos[2] < 623.94)),
            "paint crossed the pedestrian island"
        );
        let east_edge: Vec<&PaintStroke> = clipped
            .paint
            .strokes
            .iter()
            .filter(|stroke| {
                stroke.section_id == "cz:zh:main-s" && stroke.kind == PaintKind::EdgeLine
            })
            .collect();
        assert!(
            east_edge.iter().all(|stroke| stroke
                .points
                .iter()
                .all(|point| !(point.pos[2] > 630.06
                    && point.pos[2] < 630.94
                    && point.pos[0] > 503.66))),
            "paint covered a drain"
        );
        assert!(clipped.paint.stats.keep_out_clips >= 2);
        // The plaza reservation is 249 m up: it must not clip a 220 m street.
        assert!(
            clipped
                .paint
                .strokes
                .iter()
                .any(|stroke| stroke.section_id == "cz:zh:main-s")
        );
    }

    #[test]
    fn arrows_exist_only_where_reviewed_and_supported() {
        let document = fixture();
        let details = compile(&document);
        let patch = details.paint.patches.first().expect("reviewed left arrow");
        assert_eq!(patch.arrow, TurnArrow::Left);
        assert_eq!(patch.section_id, "cz:zh:side");
        assert_eq!(patch.source, PaintSource::ManifestTag);
        assert!(
            dot(patch.heading, [1.0, 0.0, 0.0]) > 0.99,
            "the arrow must point along legal travel, not node order"
        );
        // Lane 0 of the eastern approach is the kerbside (southern) lane.
        let section = document.section("cz:zh:side").unwrap();
        let lateral = project_xz_to_section(section, [patch.centroid[0], patch.centroid[2]])[1];
        assert!(
            lateral > 0.5,
            "lane 0 must be the kerbside lane, got {lateral}"
        );

        // Unsupported movement: a T-junction has no through movement here.
        let unsupported = RoadDetailConfig {
            manifest: Some(manifest(
                r#"{"schema":1,"doc":"t","turn_arrows":[{"section_id":"cz:zh:side","lane":0,"turn":"through","station_m":58.0,"source":"authored","reviewed":true}]}"#,
            )),
            ..RoadDetailConfig::default()
        };
        let details = compile_cq_road_details(&document, &unsupported);
        assert!(
            details.paint.patches.is_empty(),
            "an unsupported arrow was painted"
        );
        assert!(
            details
                .diagnostics
                .iter()
                .any(|line| line.contains("not an allowed movement"))
        );

        // Unreviewed tags are read, reported and ignored.
        let unreviewed = RoadDetailConfig {
            manifest: Some(manifest(
                r#"{"schema":1,"doc":"t","turn_arrows":[{"section_id":"cz:zh:side","lane":0,"turn":"left","station_m":58.0,"source":"tagged","reviewed":false}]}"#,
            )),
            ..RoadDetailConfig::default()
        };
        let details = compile_cq_road_details(&document, &unreviewed);
        assert!(details.paint.patches.is_empty());
        assert!(
            details
                .diagnostics
                .iter()
                .any(|line| line.contains("not reviewed"))
        );

        // A section that is not a junction approach cannot carry an arrow.
        let off_junction = RoadDetailConfig {
            manifest: Some(manifest(
                r#"{"schema":1,"doc":"t","turn_arrows":[{"section_id":"cz:zr:nb","lane":0,"turn":"left","station_m":40.0,"source":"authored","reviewed":true}]}"#,
            )),
            ..RoadDetailConfig::default()
        };
        let details = compile_cq_road_details(&document, &off_junction);
        assert!(details.paint.patches.is_empty());
        assert!(
            details
                .diagnostics
                .iter()
                .any(|line| line.contains("no junction approach"))
        );
    }

    // --------------------------------------------------------------- signals

    #[test]
    fn tagged_signal_controls_the_fixture_node() {
        let document = fixture();
        let details = compile(&document);
        assert_eq!(
            details.signals.plans.len(),
            1,
            "one plan per controlled node"
        );
        let plan = &details.signals.plans[0];
        assert_eq!(plan.junction_id, "cz:j:zhonghua");
        assert_eq!(plan.evidence, SignalEvidence::Tagged);
        assert_eq!(plan.layer, 0);
        assert_eq!(plan.groups.len(), 2, "a T-junction has two approach groups");
        assert_eq!(plan.conflicts.len(), 1);
        assert_eq!(
            plan.phases.len(),
            6,
            "A green, A amber, all red, B green, B amber, all red"
        );
        assert!(
            (plan.cycle_s - 46.0).abs() < 1e-3,
            "default cycle is 2 x (18+3+2) s"
        );
        // The two arterial approaches share a group; the side street is the other.
        let arterial = plan
            .groups
            .iter()
            .find(|group| group.approach_ids.contains(&"a:zh-main-s".to_string()))
            .unwrap();
        assert!(arterial.approach_ids.contains(&"a:zh-main-n".to_string()));
        // Vehicle heads face oncoming traffic, poles are on the kerb, and each
        // stop line is upstream of the port.
        assert_eq!(
            plan.heads
                .iter()
                .filter(|head| head.kind == HeadKind::Vehicle)
                .count(),
            3
        );
        assert_eq!(
            plan.heads
                .iter()
                .filter(|head| head.kind == HeadKind::Pedestrian)
                .count(),
            2
        );
        let main_s = plan
            .heads
            .iter()
            .find(|head| head.approach_id.as_deref() == Some("a:zh-main-s"))
            .unwrap();
        assert!(
            main_s.facing[2] < -0.9,
            "the northbound head must face south, got {:?}",
            main_s.facing
        );
        assert!(
            (main_s.position[0] - 506.0).abs() < 1.0,
            "pole must sit on the east kerb"
        );
        for stop in &plan.stops {
            let section = document.section(&stop.section_id).unwrap();
            let approach = document
                .junctions
                .iter()
                .find(|junction| junction.id == plan.junction_id)
                .unwrap()
                .approaches
                .iter()
                .find(|approach| approach.id == stop.approach_id)
                .unwrap();
            let port = section.port_station(approach.end);
            let upstream = match approach.end {
                SectionEnd::End => port - stop.station_m,
                SectionEnd::Start => stop.station_m - port,
            };
            assert!(
                upstream >= super::super::cq_street_contract::STOP_LINE_MIN_UPSTREAM_M,
                "{} stop line is not upstream",
                stop.approach_id
            );
        }
        // The manifest's unreviewed override is inert because the document tags.
        assert!(
            details
                .signals
                .plans
                .iter()
                .all(|plan| plan.evidence == SignalEvidence::Tagged)
        );
    }

    #[test]
    fn a_crosswalk_alone_is_not_a_signal() {
        let mut document = fixture();
        document
            .envelopes
            .retain(|envelope| envelope.purpose != EnvelopePurpose::SignalVisibility);
        document
            .validate()
            .expect("fixture without the signal reservation is valid");
        assert!(
            document
                .envelopes
                .iter()
                .any(|envelope| envelope.purpose == EnvelopePurpose::Crossing)
        );
        let uncontrolled = compile(&document);
        assert!(
            uncontrolled.signals.plans.is_empty(),
            "a tagged crosswalk is not proof of a signal"
        );
        assert!(
            uncontrolled
                .diagnostics
                .iter()
                .any(|line| line.contains("crosswalk alone is not a signal")
                    || line.contains("uncontrolled")),
            "{:?}",
            uncontrolled.diagnostics
        );

        // A reviewed authored install is the only other way in.
        let reviewed = RoadDetailConfig {
            manifest: Some(manifest(
                r#"{"schema":1,"doc":"t","signals":[{"junction_id":"cz:j:zhonghua","reviewed":true,"reason":"pilot install","owner":"T","date":"2026-12-21"}]}"#,
            )),
            ..RoadDetailConfig::default()
        };
        let authored = compile_cq_road_details(&document, &reviewed);
        assert_eq!(authored.signals.plans.len(), 1);
        assert_eq!(authored.signals.plans[0].evidence, SignalEvidence::Authored);
        assert_eq!(authored.signals.plans[0].evidence_note, "pilot install");
    }

    #[test]
    fn signal_cycle_is_identical_at_30_and_120_fps() {
        let document = fixture();
        let details = compile(&document);
        let plan = &details.signals.plans[0];
        let mut sequences = Vec::new();
        for fps in [30.0f32, 120.0] {
            let dt = 1.0 / fps;
            let mut t = 0.0f32;
            let mut phases: Vec<usize> = Vec::new();
            let mut frames_per_phase: Vec<usize> = vec![0; plan.phases.len()];
            let mut time = 0.0f32;
            while time < plan.cycle_s - dt * 0.5 {
                let frame = plan.frame(t);
                if phases.last() != Some(&frame.phase_index) {
                    phases.push(frame.phase_index);
                }
                frames_per_phase[frame.phase_index] += 1;
                t += dt;
                time += dt;
            }
            assert_eq!(
                phases,
                (0..plan.phases.len()).collect::<Vec<_>>(),
                "{fps} fps did not walk the phases in order"
            );
            for (index, phase) in plan.phases.iter().enumerate() {
                let observed = frames_per_phase[index] as f32 * dt;
                assert!(
                    (observed - phase.duration_s).abs() <= dt + 1e-3,
                    "{fps} fps measured {observed} s for phase {index}, expected {}",
                    phase.duration_s
                );
            }
            sequences.push(phases);
        }
        assert_eq!(
            sequences[0], sequences[1],
            "phases must be simulation-time driven"
        );
    }

    #[test]
    fn no_conflicting_greens_across_a_full_cycle() {
        let document = fixture();
        let details = compile(&document);
        let plan = &details.signals.plans[0];
        assert!(
            !plan.conflicts.is_empty(),
            "the fixture junction must declare a conflict"
        );
        let mut t = 0.0f32;
        while t < plan.cycle_s * 2.0 {
            assert_eq!(
                plan.conflicting_greens(t),
                None,
                "two conflicting movements held green at t = {t}"
            );
            t += 0.1;
        }
        // Amber never overlaps the next group's green.
        let mut t = 0.0f32;
        while t < plan.cycle_s * 2.0 {
            let frame = plan.frame(t);
            if frame.phase_kind == PhaseKind::Amber {
                let amber_group = &plan.phases[frame.phase_index].amber;
                for group in &plan.groups {
                    if !amber_group.contains(&group.id) {
                        assert_eq!(
                            frame.vehicle[&group.id],
                            Aspect::Red,
                            "another group was not red during amber at t = {t}"
                        );
                    }
                }
            }
            t += 0.1;
        }
    }

    #[test]
    fn pedestrian_walk_only_on_a_compatible_phase() {
        let document = fixture();
        let details = compile(&document);
        let plan = &details.signals.plans[0];
        let crossing = plan
            .crossings
            .first()
            .expect("the crossing must be bound to the controller");
        let mut walked = false;
        let mut t = 0.0f32;
        while t < plan.cycle_s * 2.0 {
            let frame = plan.frame(t);
            if frame.pedestrian[&crossing.crossing_id] == PedAspect::Walk {
                walked = true;
                assert_eq!(
                    frame.vehicle[&crossing.crossed_group],
                    Aspect::Red,
                    "walk was shown while the crossed road had green at t = {t}"
                );
            }
            t += 0.05;
        }
        assert!(walked, "the pedestrian head never showed walk");
        // The visual head is driven by the same frame.
        let views = plan.head_views(30.0);
        let ped = views
            .iter()
            .find(|view| view.kind == HeadKind::Pedestrian)
            .unwrap();
        assert_eq!(
            ped.pedestrian,
            Some(plan.frame(30.0).pedestrian[&crossing.crossing_id])
        );
    }

    #[test]
    fn red_stops_and_green_resumes_a_vehicle_behind_the_line() {
        let document = fixture();
        let details = compile(&document);
        let plan = &details.signals.plans[0];
        let approach_id = "a:zh-side";
        let stop = plan
            .stops
            .iter()
            .find(|stop| stop.approach_id == approach_id)
            .expect("side approach stop line");
        let stop_station = stop.station_m;

        // Controlled probe: kinematic, deterministic, no traffic fleet.
        let mut station = stop_station - 20.0;
        let mut speed = 8.0f32;
        let mut t = 0.0f32;
        let dt = 1.0 / 60.0;
        let mut stopped_frames = 0;
        let mut max_station_while_stopped = f32::MIN;
        let mut crossed_at = None;
        let green_start = plan
            .phases
            .iter()
            .take_while(|phase| {
                !(phase.kind == PhaseKind::Green && phase.green.contains(&stop.group))
            })
            .map(|phase| phase.duration_s)
            .sum::<f32>();
        while t < plan.cycle_s * 1.5 {
            let state = plan
                .frame(t)
                .stops
                .into_iter()
                .find(|state| state.approach_id == approach_id)
                .unwrap();
            if state.requires_stop {
                if crossed_at.is_none() {
                    max_station_while_stopped = max_station_while_stopped.max(station);
                }
                let remaining = stop_station - station;
                if remaining > 0.05 {
                    speed = (speed - 2.5 * dt).max(0.0);
                    speed = speed.min((2.0 * 2.5 * remaining).sqrt());
                } else {
                    speed = 0.0;
                }
                if speed <= 0.01 {
                    stopped_frames += 1;
                }
            } else {
                speed = (speed + 2.5 * dt).min(8.0);
            }
            station += speed * dt;
            if crossed_at.is_none() && station > stop_station {
                crossed_at = Some(t);
            }
            t += dt;
        }
        assert!(stopped_frames > 30, "the probe never came to rest on red");
        assert!(
            max_station_while_stopped <= stop_station - 0.05,
            "the probe rolled over the stop line on red: {max_station_while_stopped} > {stop_station}"
        );
        let crossed = crossed_at.expect("the probe never resumed");
        assert!(
            crossed > green_start,
            "the probe crossed at {crossed} s, before the green at {green_start} s"
        );
        assert!(
            crossed < green_start + plan.phases[0].duration_s.max(6.0),
            "the probe did not resume promptly after green"
        );
    }

    #[test]
    fn legacy_lights_on_the_controlled_node_are_stripped() {
        let document = fixture();
        let details = compile(&document);
        let mut legacy = vec![
            LegacySignal {
                id: "legacy:cq:zhonghua".into(),
                center_xz: [500.0, 660.0],
                y_m: 220.4,
                radius_m: 14.0,
            },
            LegacySignal {
                id: "legacy:elsewhere".into(),
                center_xz: [0.0, 0.0],
                y_m: 220.0,
                radius_m: 8.0,
            },
            LegacySignal {
                id: "legacy:plaza-deck".into(),
                center_xz: [500.0, 660.0],
                y_m: 249.2,
                radius_m: 8.0,
            },
        ];
        let stripped = strip_conflicting_legacy_lights(&details.signals, &mut legacy);
        assert_eq!(stripped, vec!["legacy:cq:zhonghua".to_string()]);
        assert_eq!(legacy.len(), 2);
        assert!(legacy.iter().all(|light| light.id != "legacy:cq:zhonghua"));
        assert!(
            legacy.iter().any(|light| light.id == "legacy:plaza-deck"),
            "a light on another deck is not a conflict"
        );
    }

    #[test]
    fn signal_plan_digest_is_stable_and_covers_the_manifest() {
        let document = fixture();
        let first = compile(&document);
        let second = compile(&document);
        assert_eq!(first.digest(), second.digest());
        assert_eq!(PaintManifest::sha256(), PaintManifest::sha256());
        assert_eq!(PaintManifest::sha256().len(), 64);
        let mut other = document.clone();
        other.sections[0].xyz_m[0][0] += 0.5;
        let third = compile(&other);
        assert_ne!(
            first.digest(),
            third.digest(),
            "the digest must see geometry"
        );
    }

    #[test]
    fn corridor_lamp_brackets_and_high_contrast_preset() {
        let document = fixture();
        let details = compile(&document);
        let a = corridor_lamp_brackets(&details.signals.plans);
        let b = corridor_lamp_brackets(&details.signals.plans);
        assert_eq!(a, b);
        for anchor in &a {
            assert!(anchor.mount_height_m > SIGNAL_HEAD_HEIGHT_M);
            assert!((anchor.reach_m - SIGNAL_BRACKET_REACH_M).abs() < 1e-4);
            let horiz = (anchor.arm_dir[0] * anchor.arm_dir[0]
                + anchor.arm_dir[2] * anchor.arm_dir[2])
                .sqrt();
            assert!((horiz - 1.0).abs() < 1e-3);
        }
        let hc = PaintDesignValues::corridor_high_contrast();
        let def = PaintDesignValues::default();
        assert!(hc.stop_line_m >= def.stop_line_m);
        assert!(hc.zebra_bar_m >= def.zebra_bar_m);
        assert!(hc.roughness <= def.roughness);
    }
}

// ---------------------------------------------------------------------------
// Captures: a deterministic software raster of the fixture deck, paint and heads
// ---------------------------------------------------------------------------
//
// This sandbox has no Vulkan ICD, so the evidence is a software render of the
// produced geometry, not a GPU frame.  It still answers the question the
// roadmap asks: at driver and pedestrian eye height, in daylight and at night,
// is the paint on the deck and is the lit aspect readable?  The raster uses the
// module's own strokes, batches and head views, so it cannot drift from them.

#[cfg(test)]
mod capture {
    use std::path::{Path, PathBuf};

    use glam::Vec3;

    use super::*;

    const W: u32 = 960;
    const H: u32 = 540;

    pub(super) struct Tri {
        pub(super) p: [Vec3; 3],
        pub(super) colour: Vec3,
        pub(super) emissive: f32,
    }

    fn quad(tris: &mut Vec<Tri>, a: Vec3, b: Vec3, c: Vec3, d: Vec3, colour: Vec3, emissive: f32) {
        tris.push(Tri {
            p: [a, b, c],
            colour,
            emissive,
        });
        tris.push(Tri {
            p: [a, c, d],
            colour,
            emissive,
        });
    }

    fn cuboid(tris: &mut Vec<Tri>, centre: Vec3, size: Vec3, colour: Vec3) {
        let h = size * 0.5;
        let (x, y, z) = (Vec3::X * h.x, Vec3::Y * h.y, Vec3::Z * h.z);
        let p = |sx: f32, sy: f32, sz: f32| centre + x * sx + y * sy + z * sz;
        quad(
            tris,
            p(-1.0, 1.0, -1.0),
            p(1.0, 1.0, -1.0),
            p(1.0, 1.0, 1.0),
            p(-1.0, 1.0, 1.0),
            colour,
            0.0,
        );
        quad(
            tris,
            p(-1.0, -1.0, 1.0),
            p(1.0, -1.0, 1.0),
            p(1.0, -1.0, -1.0),
            p(-1.0, -1.0, -1.0),
            colour,
            0.0,
        );
        quad(
            tris,
            p(-1.0, -1.0, -1.0),
            p(1.0, -1.0, -1.0),
            p(1.0, 1.0, -1.0),
            p(-1.0, 1.0, -1.0),
            colour,
            0.0,
        );
        quad(
            tris,
            p(1.0, -1.0, 1.0),
            p(-1.0, -1.0, 1.0),
            p(-1.0, 1.0, 1.0),
            p(1.0, 1.0, 1.0),
            colour,
            0.0,
        );
        quad(
            tris,
            p(-1.0, -1.0, 1.0),
            p(-1.0, -1.0, -1.0),
            p(-1.0, 1.0, -1.0),
            p(-1.0, 1.0, 1.0),
            colour,
            0.0,
        );
        quad(
            tris,
            p(1.0, -1.0, -1.0),
            p(1.0, -1.0, 1.0),
            p(1.0, 1.0, 1.0),
            p(1.0, 1.0, -1.0),
            colour,
            0.0,
        );
    }

    /// Capture-only stand-in for R's carriageway.  Not shipped geometry: it only
    /// gives the paint something to lie on, using the same station samples.
    pub(super) fn deck_triangles(document: &StreetDocument, focus: Vec3, radius: f32) -> Vec<Tri> {
        let mut tris = Vec::new();
        let asphalt = Vec3::new(0.14, 0.14, 0.15);
        for section in &document.sections {
            let half = section.width_m.unwrap_or(6.0) * 0.5;
            let stations = section.stations();
            let (Some(first), Some(last)) = (stations.first().copied(), stations.last().copied())
            else {
                continue;
            };
            let mut station = first;
            while station < last - 1e-3 {
                let next = (station + 3.0).min(last);
                let (Ok(a), Ok(b)) = (section.sample(station), section.sample(next)) else {
                    station = next;
                    continue;
                };
                let a_pos = Vec3::from(a.xyz);
                if a_pos.distance(focus) > radius {
                    station = next;
                    continue;
                }
                let a_side_unit = Vec3::from(a.side);
                let b_side_unit = Vec3::from(b.side);
                let a_side = a_side_unit * half;
                let b_side = b_side_unit * half;
                let b_pos = Vec3::from(b.xyz);
                quad(
                    &mut tris,
                    a_pos + a_side,
                    a_pos - a_side,
                    b_pos - b_side,
                    b_pos + b_side,
                    asphalt,
                    0.0,
                );
                // Kerb-high footway either side, so the deck reads as a street
                // and its edge is never a floating slab.
                let kerb = 0.14;
                let footway = 2.2;
                let paving = Vec3::new(0.33, 0.33, 0.34);
                for side in [-1.0f32, 1.0] {
                    let inner_a = a_pos + a_side_unit * half * side + Vec3::Y * kerb;
                    let outer_a = a_pos + a_side_unit * (half + footway) * side + Vec3::Y * kerb;
                    let inner_b = b_pos + b_side_unit * half * side + Vec3::Y * kerb;
                    let outer_b = b_pos + b_side_unit * (half + footway) * side + Vec3::Y * kerb;
                    quad(&mut tris, inner_a, outer_a, outer_b, inner_b, paving, 0.0);
                    let drop = Vec3::Y * 2.5;
                    let fill = Vec3::new(0.20, 0.20, 0.21);
                    quad(
                        &mut tris,
                        outer_a,
                        outer_a - drop,
                        outer_b - drop,
                        outer_b,
                        fill,
                        0.0,
                    );
                }
                station = next;
            }
        }
        tris
    }

    pub(super) fn paint_triangles(details: &RoadDetails) -> Vec<Tri> {
        let mut tris = Vec::new();
        for batch in &details.paint.batches {
            let colour = Vec3::from(batch.material.rgb);
            for index in batch.mesh.indices.chunks(3) {
                if index.len() < 3 {
                    continue;
                }
                let point = |i: u32| Vec3::from(batch.mesh.verts[i as usize].pos);
                tris.push(Tri {
                    p: [point(index[0]), point(index[1]), point(index[2])],
                    colour,
                    emissive: 0.0,
                });
            }
        }
        tris
    }

    pub(super) fn head_triangles(views: &[HeadView]) -> Vec<Tri> {
        let mut tris = Vec::new();
        let pole = Vec3::new(0.26, 0.27, 0.28);
        let housing = Vec3::new(0.045, 0.045, 0.05);
        for view in views {
            let base = Vec3::from(view.position);
            let facing = Vec3::from(view.facing).normalize_or_zero();
            let right = Vec3::Y.cross(facing).normalize_or_zero();
            if view.kind == HeadKind::Vehicle {
                cuboid(
                    &mut tris,
                    base + Vec3::Y * 1.6,
                    Vec3::new(0.12, 3.2, 0.12),
                    pole,
                );
                cuboid(
                    &mut tris,
                    base + Vec3::Y * 2.6,
                    Vec3::new(0.40, 1.05, 0.32),
                    housing,
                );
                for (aspect, height, colour) in [
                    (Aspect::Red, 2.95f32, Vec3::new(1.0, 0.10, 0.06)),
                    (Aspect::Amber, 2.60, Vec3::new(1.0, 0.58, 0.06)),
                    (Aspect::Green, 2.25, Vec3::new(0.10, 1.0, 0.32)),
                ] {
                    let active = view.aspect == Some(aspect);
                    let colour = if active { colour } else { colour * 0.22 };
                    let centre = base + Vec3::Y * height + facing * 0.17;
                    let size = 0.14;
                    quad(
                        &mut tris,
                        centre - right * size - Vec3::Y * size,
                        centre + right * size - Vec3::Y * size,
                        centre + right * size + Vec3::Y * size,
                        centre - right * size + Vec3::Y * size,
                        colour,
                        if active { 1.8 } else { 0.01 },
                    );
                }
            } else {
                cuboid(
                    &mut tris,
                    base + Vec3::Y * 1.25,
                    Vec3::new(0.10, 2.5, 0.10),
                    pole,
                );
                cuboid(
                    &mut tris,
                    base + Vec3::Y * 2.45,
                    Vec3::new(0.30, 0.60, 0.26),
                    housing,
                );
                let walk = view.pedestrian == Some(PedAspect::Walk);
                let colour = if walk {
                    Vec3::new(0.10, 1.0, 0.32)
                } else {
                    Vec3::new(1.0, 0.12, 0.06)
                };
                let centre = base + Vec3::Y * 2.45 + facing * 0.16;
                quad(
                    &mut tris,
                    centre - right * 0.09 - Vec3::Y * 0.09,
                    centre + right * 0.09 - Vec3::Y * 0.09,
                    centre + right * 0.09 + Vec3::Y * 0.09,
                    centre - right * 0.09 + Vec3::Y * 0.09,
                    colour,
                    1.8,
                );
            }
        }
        tris
    }

    fn render(tris: &[Tri], eye: Vec3, target: Vec3, day: bool) -> Vec<u8> {
        let view = glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);
        let proj = glam::camera::rh::proj::directx::perspective(
            58f32.to_radians(),
            W as f32 / H as f32,
            0.08,
            900.0,
        );
        let clip_from_world = proj * view;
        let mut depth = vec![f32::INFINITY; (W * H) as usize];
        let mut pixels = vec![0u8; (W * H * 4) as usize];
        let (sky_top, sky_bottom) = if day {
            (Vec3::new(0.52, 0.62, 0.76), Vec3::new(0.78, 0.80, 0.81))
        } else {
            (
                Vec3::new(0.008, 0.012, 0.030),
                Vec3::new(0.045, 0.045, 0.075),
            )
        };
        for y in 0..H {
            let t = y as f32 / H as f32;
            let c = sky_top.lerp(sky_bottom, t);
            for x in 0..W {
                let i = ((y * W + x) * 4) as usize;
                pixels[i] = (c.x.clamp(0.0, 1.0) * 255.0) as u8;
                pixels[i + 1] = (c.y.clamp(0.0, 1.0) * 255.0) as u8;
                pixels[i + 2] = (c.z.clamp(0.0, 1.0) * 255.0) as u8;
                pixels[i + 3] = 255;
            }
        }
        let sun = if day {
            Vec3::new(0.38, 0.86, 0.34).normalize()
        } else {
            Vec3::new(-0.30, 0.62, 0.42).normalize()
        };
        for tri in tris {
            // Clip against the near plane in homogeneous space so a deck quad
            // straddling the camera plane is trimmed, not dropped.
            let mut polygon: Vec<[f32; 4]> = tri
                .p
                .iter()
                .map(|point| {
                    let clip = clip_from_world * point.extend(1.0);
                    [clip.x, clip.y, clip.z, clip.w]
                })
                .collect();
            let mut clipped: Vec<[f32; 4]> = Vec::new();
            for index in 0..polygon.len() {
                let current = polygon[index];
                let next = polygon[(index + 1) % polygon.len()];
                let current_in = current[3] >= 0.05;
                let next_in = next[3] >= 0.05;
                if current_in {
                    clipped.push(current);
                }
                if current_in != next_in {
                    let t = (0.05 - current[3]) / (next[3] - current[3]);
                    clipped.push([
                        current[0] + (next[0] - current[0]) * t,
                        current[1] + (next[1] - current[1]) * t,
                        current[2] + (next[2] - current[2]) * t,
                        0.05,
                    ]);
                }
            }
            if clipped.len() < 3 {
                continue;
            }
            polygon = clipped;
            let mut normal = (tri.p[1] - tri.p[0])
                .cross(tri.p[2] - tri.p[0])
                .normalize_or_zero();
            if normal.y < 0.0 {
                normal = -normal;
            }
            let light = if day {
                0.34 + 0.80 * normal.dot(sun).max(0.0)
            } else {
                0.20 + 0.12 * normal.dot(sun).max(0.0)
            };
            let mut rgb = tri.colour * light + tri.colour * tri.emissive;
            // Distance haze: keeps far fixture fragments from reading as
            // floating ribbons against the sky.
            let centroid = (tri.p[0] + tri.p[1] + tri.p[2]) / 3.0;
            let haze = ((centroid.distance(eye) - 45.0) / 80.0).clamp(0.0, 0.85);
            rgb = rgb.lerp(sky_bottom, haze * if day { 1.0 } else { 0.7 });
            for corner in 1..polygon.len() - 1 {
                let triangle = [polygon[0], polygon[corner], polygon[corner + 1]];
                let mut screen = [(0.0f32, 0.0f32, 0.0f32); 3];
                for (index, clip) in triangle.iter().enumerate() {
                    screen[index] = (
                        (clip[0] / clip[3] * 0.5 + 0.5) * W as f32,
                        (0.5 - clip[1] / clip[3] * 0.5) * H as f32,
                        clip[2] / clip[3],
                    );
                }
                let (a, b, c) = (screen[0], screen[1], screen[2]);
                let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
                if area.abs() < 1e-5 {
                    continue;
                }
                let min_x = a.0.min(b.0).min(c.0).floor().max(0.0) as i32;
                let max_x = a.0.max(b.0).max(c.0).ceil().min(W as f32 - 1.0) as i32;
                let min_y = a.1.min(b.1).min(c.1).floor().max(0.0) as i32;
                let max_y = a.1.max(b.1).max(c.1).ceil().min(H as f32 - 1.0) as i32;
                for py in min_y..=max_y {
                    for px in min_x..=max_x {
                        let p = (px as f32 + 0.5, py as f32 + 0.5);
                        let w0 = ((b.0 - p.0) * (c.1 - p.1) - (b.1 - p.1) * (c.0 - p.0)) / area;
                        let w1 = ((c.0 - p.0) * (a.1 - p.1) - (c.1 - p.1) * (a.0 - p.0)) / area;
                        let w2 = 1.0 - w0 - w1;
                        if w0 < -0.001 || w1 < -0.001 || w2 < -0.001 {
                            continue;
                        }
                        let z = a.2 * w0 + b.2 * w1 + c.2 * w2;
                        let index = (py * W as i32 + px) as usize;
                        if z >= depth[index] {
                            continue;
                        }
                        depth[index] = z;
                        let i = index * 4;
                        pixels[i] = (rgb.x.clamp(0.0, 1.0) * 255.0) as u8;
                        pixels[i + 1] = (rgb.y.clamp(0.0, 1.0) * 255.0) as u8;
                        pixels[i + 2] = (rgb.z.clamp(0.0, 1.0) * 255.0) as u8;
                        pixels[i + 3] = 255;
                    }
                }
            }
        }
        pixels
    }

    fn mean_luma(pixels: &[u8]) -> f32 {
        let mut sum = 0.0f64;
        let mut count = 0.0f64;
        for pixel in pixels.chunks(4) {
            sum += 0.2126 * pixel[0] as f64 + 0.7152 * pixel[1] as f64 + 0.0722 * pixel[2] as f64;
            count += 1.0;
        }
        (sum / count.max(1.0) / 255.0) as f32
    }

    fn capture_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../captures/v0212/paint")
    }

    fn write_png(path: &Path, pixels: &[u8]) {
        image::save_buffer(path, pixels, W, H, image::ColorType::Rgba8)
            .unwrap_or_else(|error| panic!("write {}: {error}", path.display()));
    }

    #[test]
    fn captures_day_and_night_from_driver_and_pedestrian_height() {
        let document = StreetDocument::fixture().expect("fixture");
        let config = RoadDetailConfig::default();
        let design = config.design.clone();
        let details = compile_cq_road_details(&document, &config);
        let views = details.signals.head_views(1.0);
        assert!(views.iter().any(|view| view.kind == HeadKind::Vehicle));

        let focus = Vec3::new(500.0, 220.0, 660.0);
        let mut tris = deck_triangles(&document, focus, 140.0);
        let deck_count = tris.len();
        tris.extend(paint_triangles(&details));
        let paint_count = tris.len() - deck_count;
        tris.extend(head_triangles(&views));
        assert!(deck_count > 100, "capture deck is empty");
        assert!(paint_count > 100, "capture paint is empty");

        // Driver eye 1.35 m over the deck, looking north at the junction; the
        // pedestrian stands on the near kerb 1.7 m up, looking across the zebra.
        let poses = [
            (
                "day-driver",
                Vec3::new(500.0, 220.55, 630.0),
                Vec3::new(500.0, 220.10, 662.0),
                true,
            ),
            (
                "day-pedestrian",
                Vec3::new(495.0, 221.42, 644.5),
                Vec3::new(505.0, 219.95, 651.5),
                true,
            ),
            (
                "night-driver",
                Vec3::new(500.0, 220.55, 630.0),
                Vec3::new(500.0, 220.10, 662.0),
                false,
            ),
            (
                "night-pedestrian",
                Vec3::new(495.0, 221.42, 644.5),
                Vec3::new(505.0, 219.95, 651.5),
                false,
            ),
        ];

        let dir = capture_dir();
        std::fs::create_dir_all(&dir).expect("create capture directory");
        let mut records = Vec::new();
        let mut lumas: Vec<(&str, f32)> = Vec::new();
        for (name, eye, target, day) in poses {
            let pixels = render(&tris, eye, target, day);
            let path = dir.join(format!("{name}.png"));
            write_png(&path, &pixels);
            let bytes = std::fs::read(&path).expect("read back capture");
            let luma = mean_luma(&pixels);
            records.push(serde_json::json!({
                "name": name,
                "file": format!("{name}.png"),
                "sha256": sha256_hex(&bytes),
                "eye_m": [eye.x, eye.y, eye.z],
                "target_m": [target.x, target.y, target.z],
                "daylight": day,
                "mean_luma": luma,
            }));
            lumas.push((name, luma));
        }
        let day_driver = lumas
            .iter()
            .find(|(name, _)| *name == "day-driver")
            .unwrap()
            .1;
        let night_driver = lumas
            .iter()
            .find(|(name, _)| *name == "night-driver")
            .unwrap()
            .1;
        let day_ped = lumas
            .iter()
            .find(|(name, _)| *name == "day-pedestrian")
            .unwrap()
            .1;
        let night_ped = lumas
            .iter()
            .find(|(name, _)| *name == "night-pedestrian")
            .unwrap()
            .1;
        assert!(
            day_driver > night_driver * 1.6,
            "day {day_driver} and night {night_driver} are not distinct"
        );
        assert!(day_ped > night_ped * 1.6);
        assert!(day_driver > 0.15, "the daylight capture is nearly black");

        let manifest = serde_json::json!({
            "tag": "v0.2.12-t-paint",
            "fixture": "assets/maps/chongqing_cbd/streets_v012_fixture.json",
            "fixture_sha256": StreetDocument::fixture_sha256(),
            "paint_manifest_sha256": PaintManifest::sha256(),
            "paint_digest": details.digest(),
            "producer_version": CQ_ROAD_DETAILS_VERSION,
            "renderer": "software raster (no Vulkan ICD in this sandbox); layout evidence, not GPU parity",
            "resolution": [W, H],
            "design_values": {
                "stroke_m": design.stroke_m,
                "dash_m": design.dash_m,
                "gap_m": design.gap_m,
                "zebra_bar_m": design.zebra_bar_m,
                "arrow_length_m": design.arrow_length_m,
                "deck_lift_m": design.deck_lift_m,
                "note": "design values, not surveyed facts"
            },
            "stats": {
                "strokes": details.paint.stats.strokes,
                "yellow": details.paint.stats.yellow_strokes,
                "white": details.paint.stats.white_strokes,
                "zebra": details.paint.stats.zebra_strokes,
                "arrows": details.paint.stats.arrows,
                "junction_cap_clips": details.paint.stats.junction_cap_clips,
                "keep_out_clips": details.paint.stats.keep_out_clips,
            },
            "signal": details.signals.plans.first().map(|plan| serde_json::json!({
                "junction": plan.junction_id,
                "evidence": plan.evidence.as_str(),
                "cycle_s": plan.cycle_s,
                "phases": plan.phases.iter().map(|phase| phase.label()).collect::<Vec<_>>(),
                "heads": plan.heads.len(),
            })),
            "shots": records,
        });
        let manifest_path = dir.join("capture_manifest.json");
        std::fs::write(
            &manifest_path,
            format!(
                "{}\n",
                serde_json::to_string_pretty(&manifest).expect("manifest serializes")
            ),
        )
        .expect("write capture manifest");
    }
}
