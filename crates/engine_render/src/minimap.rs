//! v0.2.3 minimap renderer.
//!
//! This module is deliberately independent of the gameplay crate. The caller
//! converts its map document (roads, lanes, building AABBs, districts and POIs)
//! into [`MinimapData`], passes the local player pose and a [`MinimapView`], and
//! receives triangles in the existing [`HudVertex`] format. The renderer never
//! touches `GTCSA`, the filesystem or GPU state, so it can be unit tested and
//! previewed on the CPU.
//!
//! Coordinate contract: the map is authored in the XZ plane, `+X` points east
//! and `+Z` points south. A fixed view is north-up: east is screen-right and
//! south is screen-down. `yaw` radians run from `+X` towards `+Z`, which keeps
//! the player arrow consistent with a forward vector of
//! `(cos(yaw), sin(yaw))` in world XZ.
//!
//! Static road/lane/building/district geometry is cached as world-projected
//! triangles. In follow mode the cache covers the view plus a margin; per frame
//! the cached triangles are translated and clipped to the panel, so only icons
//! are rebuilt each frame. The cache is invalidated by a data revision bump, a
//! panel/layout change, a zoom change, a fixed-bounds change, or when the player
//! walks out of the cached margin.
//!
//! v0.2.9 layers, bottom to top: water, district tint, block fill, roads,
//! lanes, wall ribbon, buildings, markers, gates. Empty layers cost nothing, so
//! a document without them (the shipped slice) renders exactly as before.
//!
//! LOD is selected from the projected scale ([`MinimapLod`]): the follow view
//! keeps every class, the district view trades side streets for block fill, and
//! the overview keeps arterials, the wall and the gates only. The per-frame
//! vertex budget floors at [`MINIMAP_VERTEX_BUDGET`] and grows with the visible
//! document up to [`MAX_MINIMAP_VERTEX_BUDGET`], so a 2.3 km city degrades by
//! detail level instead of silently clipping.

use crate::hud::{Hud2d, HudVertex, UiLayout, UiRect};
use crate::text::{ATLAS_HEIGHT, ATLAS_WIDTH};
use glam::Vec2;

/// Minimum per-frame vertex budget for the minimap layer. The HUD pool is
/// 65,536 vertices; 4,096 leaves headroom for the rest of the in-game HUD and
/// is the budget the shipped slice has always rendered with.
pub const MINIMAP_VERTEX_BUDGET: usize = 4096;

/// Ceiling the budget may grow to when the visible document is larger than the
/// shipped slice. 24,576 vertices is 37% of the 65,536-vertex HUD pool, so the
/// walled-city views still leave room for the rest of the HUD while the 42-chunk
/// slice keeps its original 4,096 floor.
pub const MAX_MINIMAP_VERTEX_BUDGET: usize = 24_576;

/// Background plus up to four border rects: 5 fans x 6 vertices.
const CHROME_VERTEX_RESERVE: usize = 30;

/// A candidate is accepted inside the carriageway half-width plus this
/// sidewalk margin (roadmap §8.1).
pub const STREET_ACCEPT_SIDEWALK_M: f32 = 1.8;
/// A challenger must beat the retained street by this distance before it wins.
pub const STREET_SWITCH_MARGIN_M: f32 = 3.0;
/// How long a challenger must stay better before the label switches.
pub const STREET_HOLD_S: f32 = 0.4;
/// Vertical tolerance when the host reports the player's height and the label
/// carries a deck height. A stacked crossing cannot steal the lower street.
pub const STREET_LEVEL_TOLERANCE_M: f32 = 2.0;
/// Minimum visible span (reference units) before a road may carry a label.
pub const LABEL_MIN_SPAN_PX: f32 = 38.0;
/// A span is "low curvature" when its maximum sagitta is at most this fraction
/// of its chord.
pub const LABEL_MAX_CURVATURE: f32 = 0.22;

/// Placeholder used when the atlas is unavailable during CPU previews. It is
/// the same 2x2 white texel sampled by every untextured HUD quad.
const WHITE_UV: [f32; 2] = [0.5 / ATLAS_WIDTH as f32, 0.5 / ATLAS_HEIGHT as f32];

// ---------------------------------------------------------------------------
// Data model
// ---------------------------------------------------------------------------

/// Road taxonomy used only to pick a default width and a fill colour. Gameplay
/// classes are mapped by the adapter, so this module stays neutral.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MinimapRoadClass {
    Highway,
    Arterial,
    #[default]
    UrbanMain,
    SideStreet,
    Alley,
    Flyover,
}

impl MinimapRoadClass {
    pub const COUNT: usize = 6;

    pub const fn index(self) -> usize {
        match self {
            Self::Highway => 0,
            Self::Arterial => 1,
            Self::UrbanMain => 2,
            Self::SideStreet => 3,
            Self::Alley => 4,
            Self::Flyover => 5,
        }
    }

    /// Authored width when a road does not carry an explicit `width_m`.
    pub const fn default_width_m(self) -> f32 {
        match self {
            Self::Highway => 22.0,
            Self::Arterial => 18.0,
            Self::UrbanMain => 16.0,
            Self::SideStreet => 11.0,
            Self::Alley => 5.0,
            Self::Flyover => 9.0,
        }
    }
}

/// A road centreline with an authored carriageway width.
#[derive(Clone, Debug, PartialEq)]
pub struct MinimapRoad {
    pub points: Vec<Vec2>,
    pub class: MinimapRoadClass,
    pub width_m: f32,
}

/// A lane centreline. Lanes are drawn as thin guide lines above the road fill.
#[derive(Clone, Debug, PartialEq)]
pub struct MinimapLane {
    pub points: Vec<Vec2>,
    pub width_m: f32,
}

/// A pedestrian-only path. Walkways are drawn as thin dashed lines above the
/// road fill and below the buildings, so a plaza edge reads without competing
/// with a driveway.
#[derive(Clone, Debug, PartialEq)]
pub struct MinimapPath {
    pub points: Vec<Vec2>,
    pub width_m: f32,
}

/// Street hierarchy used to rank labels and choose the follow-radar callout.
///
/// `Current` is assigned at runtime by the street tracker and is deliberately
/// absent here: the document never decides which street the player is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MinimapLabelPriority {
    /// Trunk road, waterfront highway or tram arterial.
    Arterial,
    /// Ordinary named carriageway.
    #[default]
    Collector,
    /// Side street and alley.
    Local,
    /// Named pedestrian way.
    Path,
}

impl MinimapLabelPriority {
    /// Lower rank draws first. The runtime current street outranks everything.
    pub const fn rank(self) -> u8 {
        match self {
            Self::Arterial => 0,
            Self::Collector => 1,
            Self::Local => 2,
            Self::Path => 3,
        }
    }
}

/// UI script used to resolve a bilingual street name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MinimapTextScript {
    /// Local Chinese wording (`name:zh`).
    #[default]
    Chinese,
    /// Verified Latin wording (`name:en`); falls back to the local name.
    Latin,
}

/// One named street run: a polyline plus the verified bilingual spellings.
///
/// `en` is `Some` only when the name table carries a verified romanisation.
/// A missing translation is never invented at draw time; [`Self::text`] falls
/// back to the local name, which the HUD font can render.
#[derive(Clone, Debug, PartialEq)]
pub struct MinimapLabel {
    pub zh: String,
    pub en: Option<String>,
    pub points: Vec<Vec2>,
    /// Representative deck height in world metres, used to separate stacked
    /// crossings when the host can report the player's height.
    pub y_m: f32,
    /// Deck/level ordinal from the street document (0 = ground).
    pub level: i16,
    pub width_m: f32,
    pub priority: MinimapLabelPriority,
    pub walk_only: bool,
}

impl MinimapLabel {
    pub fn text(&self, script: MinimapTextScript) -> &str {
        match script {
            MinimapTextScript::Chinese => &self.zh,
            MinimapTextScript::Latin => self.en.as_deref().unwrap_or(&self.zh),
        }
    }
}

/// One occupied cell of the label grid.
///
/// The renderer only ever asks for the player's cell plus its eight neighbours,
/// so a current-street lookup never scans every way in the city.
#[derive(Clone, Debug, PartialEq)]
pub struct MinimapLabelBucket {
    pub cx: i16,
    pub cz: i16,
    /// Indices into [`MinimapData::labels`].
    pub labels: Vec<u32>,
}

/// A building footprint polygon in world XZ. `height_m` is kept for callers
/// that want to tint landmarks; the default styling ignores it.
#[derive(Clone, Debug, PartialEq)]
pub struct MinimapBuilding {
    pub footprint: Vec<Vec2>,
    pub height_m: f32,
}

/// A street block: the face enclosed by the street arrangement inside the city
/// wall. Blocks replace building footprints at the district LOD.
#[derive(Clone, Debug, PartialEq)]
pub struct MinimapBlock {
    pub polygon: Vec<Vec2>,
}

/// A river polygon. Water is context, not extent, so it never widens
/// [`MinimapData::bounds`].
#[derive(Clone, Debug, PartialEq)]
pub struct MinimapWater {
    pub polygon: Vec<Vec2>,
}

/// The city wall as a closed ribbon. `width_m` is the authored world width; the
/// renderer clamps the drawn ribbon to a legible screen width.
#[derive(Clone, Debug, PartialEq)]
pub struct MinimapWall {
    pub points: Vec<Vec2>,
    pub width_m: f32,
}

/// A gate point of interest. `name` and `open` are authored data (never
/// inferred at draw time) so a closed gate reads differently from an open one.
#[derive(Clone, Debug, PartialEq)]
pub struct MinimapGate {
    pub name: String,
    pub pos: Vec2,
    pub open: bool,
}

/// A district boundary and its tint. Concave polygons are supported.
#[derive(Clone, Debug, PartialEq)]
pub struct MinimapDistrict {
    pub name: String,
    pub polygon: Vec<Vec2>,
    pub tint: [f32; 4],
}

/// Static map markers baked into the data document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MinimapMarkerKind {
    Extraction,
    Mission,
    Poi,
}

impl MinimapMarkerKind {
    /// Marker glyph reused from the dynamic icon palette.
    pub const fn icon_kind(self) -> MinimapIconKind {
        match self {
            Self::Extraction => MinimapIconKind::Extraction,
            Self::Mission => MinimapIconKind::Objective,
            Self::Poi => MinimapIconKind::Fixer,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MinimapMarker {
    pub pos: Vec2,
    pub kind: MinimapMarkerKind,
}

/// Neutral map document handed to [`MinimapRenderer`].
///
/// `revision` must change whenever the geometry is rebuilt; the renderer uses it
/// to invalidate its static cache. A map loaded once can leave it at `0`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MinimapData {
    pub revision: u64,
    pub roads: Vec<MinimapRoad>,
    pub lanes: Vec<MinimapLane>,
    pub buildings: Vec<MinimapBuilding>,
    pub districts: Vec<MinimapDistrict>,
    pub markers: Vec<MinimapMarker>,
    /// River fill, drawn under every other layer.
    pub water: Vec<MinimapWater>,
    /// Pedestrian-only paths, drawn above the roads and below the buildings.
    pub walkways: Vec<MinimapPath>,
    /// Named street runs used for the current-street label and the map labels.
    pub labels: Vec<MinimapLabel>,
    /// Spatial grid over [`Self::labels`]; `cell_size_m == 0` disables lookup.
    pub label_buckets: Vec<MinimapLabelBucket>,
    pub label_cell_m: f32,
    /// Derived street blocks, drawn between the district tint and the roads.
    pub blocks: Vec<MinimapBlock>,
    /// City wall ribbon, drawn above the roads.
    pub wall: Vec<MinimapWall>,
    /// Gate points of interest with their authored name and open/closed state.
    pub gates: Vec<MinimapGate>,
}

impl MinimapData {
    /// Union of every finite road/lane/building/district/block/wall/gate/marker
    /// position. Water is deliberately excluded: a river polygon is closed
    /// against the view frame and would swamp the playable extent.
    pub fn bounds(&self) -> Option<MinimapBounds> {
        let mut bounds: Option<MinimapBounds> = None;
        let mut include = |candidate: Option<MinimapBounds>| {
            if let Some(candidate) = candidate {
                bounds = Some(bounds.map_or(candidate, |current| current.union(candidate)));
            }
        };
        for road in &self.roads {
            include(MinimapBounds::from_points(&road.points));
        }
        for lane in &self.lanes {
            include(MinimapBounds::from_points(&lane.points));
        }
        for walkway in &self.walkways {
            include(MinimapBounds::from_points(&walkway.points));
        }
        for building in &self.buildings {
            include(MinimapBounds::from_points(&building.footprint));
        }
        for block in &self.blocks {
            include(MinimapBounds::from_points(&block.polygon));
        }
        for wall in &self.wall {
            include(MinimapBounds::from_points(&wall.points));
        }
        for district in &self.districts {
            include(MinimapBounds::from_points(&district.polygon));
        }
        for marker in &self.markers {
            if marker.pos.is_finite() {
                include(Some(MinimapBounds::new(marker.pos, marker.pos)));
            }
        }
        for gate in &self.gates {
            if gate.pos.is_finite() {
                include(Some(MinimapBounds::new(gate.pos, gate.pos)));
            }
        }
        bounds
    }

    /// Indices of labels in the player's chunk and its eight neighbours.
    ///
    /// The grid is baked once by the adapter; a frame never walks every way.
    /// When the document has no grid (a hand-built test fixture), every label is
    /// returned so the caller still works, but the shipped data always has one.
    pub fn label_indices_near(&self, pos: Vec2) -> Vec<usize> {
        if !pos.is_finite() {
            return Vec::new();
        }
        if self.label_cell_m <= 0.0 || self.label_buckets.is_empty() {
            return (0..self.labels.len()).collect();
        }
        let cell = self.label_cell_m.max(1.0);
        let cx = (pos.x / cell).floor() as i16;
        let cz = (pos.y / cell).floor() as i16;
        let mut out = Vec::new();
        for bucket in &self.label_buckets {
            if (bucket.cx - cx).abs() > 1 || (bucket.cz - cz).abs() > 1 {
                continue;
            }
            for index in &bucket.labels {
                let index = *index as usize;
                if index < self.labels.len() && !out.contains(&index) {
                    out.push(index);
                }
            }
        }
        out
    }
}

/// Dynamic icon billboards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MinimapIconKind {
    Player,
    Police,
    Objective,
    Extraction,
    Fixer,
    Vehicle,
    /// City gate that is open: a hollow ring in the gate palette.
    GateOpen,
    /// City gate that is closed: a solid block in the gate palette.
    GateClosed,
}

impl MinimapIconKind {
    pub const COUNT: usize = 8;

    pub const fn index(self) -> usize {
        match self {
            Self::Player => 0,
            Self::Police => 1,
            Self::Objective => 2,
            Self::Extraction => 3,
            Self::Fixer => 4,
            Self::Vehicle => 5,
            Self::GateOpen => 6,
            Self::GateClosed => 7,
        }
    }

    /// Objectives, extraction/fixer markers and gates clamp to the panel edge
    /// when they are outside the visible window: they are navigation targets,
    /// not hostiles. Police/vehicles are culled instead so the map never implies
    /// a hostile is at the border.
    pub const fn clamps_to_edge(self) -> bool {
        matches!(
            self,
            Self::Player
                | Self::Objective
                | Self::Extraction
                | Self::Fixer
                | Self::GateOpen
                | Self::GateClosed
        )
    }
}

/// Detail level of the static map layers.
///
/// The thresholds are projected pixels per world metre: a 136 px panel at the
/// follow zoom (0.55 px/m) keeps every class, a ~1.2 km fixed window lands in
/// the district band, and the whole 2.3 km walled city falls through to the
/// overview.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MinimapLod {
    /// Street level: every road class, building footprints, gates.
    Follow,
    /// 1:1500-1:5000: side streets and alleys make way for block fill.
    District,
    /// Whole-city: arterials, wall ribbon, gates.
    Overview,
}

impl MinimapLod {
    /// Scale at or above which every layer is kept (px per world metre).
    pub const FOLLOW_SCALE: f32 = 0.35;
    /// Scale at or above which the district layer is used.
    pub const DISTRICT_SCALE: f32 = 0.075;

    pub fn for_scale(scale: f32) -> Self {
        if !scale.is_finite() || scale <= 0.0 {
            return Self::Overview;
        }
        if scale >= Self::FOLLOW_SCALE {
            Self::Follow
        } else if scale >= Self::DISTRICT_SCALE {
            Self::District
        } else {
            Self::Overview
        }
    }

    /// Road classes this level draws.
    pub const fn keeps_road_class(self, class: MinimapRoadClass) -> bool {
        match self {
            Self::Follow => true,
            Self::District => !matches!(
                class,
                MinimapRoadClass::SideStreet | MinimapRoadClass::Alley
            ),
            Self::Overview => matches!(
                class,
                MinimapRoadClass::Highway | MinimapRoadClass::Arterial
            ),
        }
    }

    /// Building footprints only survive at street level; the district and
    /// overview levels draw blocks or nothing.
    pub const fn draws_buildings(self) -> bool {
        matches!(self, Self::Follow)
    }

    /// Block fill is a district-scale cue, not a street-level one.
    pub const fn draws_blocks(self) -> bool {
        matches!(self, Self::District)
    }

    /// Gate icon size multiplier: overview icons shrink so 17 pins cannot
    /// swallow the panel.
    pub const fn gate_icon_scale(self) -> f32 {
        match self {
            Self::Follow => 1.0,
            Self::District => 0.9,
            Self::Overview => 0.75,
        }
    }

    /// Closed gates are decluttered at overview scale where 17 pins would sit
    /// ~8 px apart; open gates are always drawn.
    pub const fn merges_closed_gates(self) -> bool {
        matches!(self, Self::Overview)
    }
}

impl Default for MinimapLod {
    fn default() -> Self {
        Self::Follow
    }
}

/// A per-frame icon. `yaw` rotates the player/vehicle glyph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MinimapIcon {
    pub kind: MinimapIconKind,
    pub pos: Vec2,
    pub yaw: f32,
}

/// Player pose used both for the follow view centre and the player glyph.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MinimapPose {
    pub position: Vec2,
    pub yaw: f32,
}

/// Top-down view selection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MinimapView {
    /// Fixed north-up view of an explicit world rectangle.
    Fixed(MinimapBounds),
    /// Player-centred window; [`MinimapStyle::zoom`] sets the scale.
    Follow,
}

/// Visual tuning. Everything is authored in 1920x1080 reference units and
/// converted to physical pixels through [`UiLayout`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MinimapStyle {
    /// Follow-mode scale in reference pixels per world metre (higher = closer).
    pub zoom: f32,
    /// Extra fraction of the visible window cached around the player.
    pub cache_margin: f32,
    pub background: [f32; 4],
    pub border: [f32; 4],
    pub border_width: f32,
    pub district_outline: [f32; 4],
    pub district_outline_width: f32,
    pub water_fill: [f32; 4],
    /// Pedestrian path stroke and dash pattern, in reference units.
    pub walkway_color: [f32; 4],
    pub walkway_width: f32,
    pub walkway_dash: f32,
    pub walkway_gap: f32,
    pub block_fill: [f32; 4],
    pub wall_fill: [f32; 4],
    pub wall_outline: [f32; 4],
    pub wall_outline_width: f32,
    /// Minimum drawn wall ribbon width in reference units, never below 2 px.
    pub wall_min_width: f32,
    pub building_fill: [f32; 4],
    pub building_outline: [f32; 4],
    pub building_outline_width: f32,
    pub road_casing: [f32; 4],
    pub road_class_colors: [[f32; 4]; MinimapRoadClass::COUNT],
    pub road_min_width: f32,
    pub road_outline_width: f32,
    pub lane_color: [f32; 4],
    pub lane_width: f32,
    pub icon_size: f32,
    pub icon_border_width: f32,
    pub icon_border: [f32; 4],
    pub icon_colors: [[f32; 4]; MinimapIconKind::COUNT],
    /// Inset from the panel edge for clamped icons, in reference units.
    pub edge_inset: f32,
}

impl Default for MinimapStyle {
    fn default() -> Self {
        Self {
            zoom: 0.55,
            cache_margin: 0.35,
            background: [0.02, 0.03, 0.05, 0.86],
            border: [0.10, 0.90, 0.70, 0.95],
            border_width: 1.0,
            district_outline: [0.30, 0.55, 0.65, 0.30],
            district_outline_width: 0.8,
            // Cool flat river tint: clearly bluer than the panel background
            // without competing with the warm road palette.
            water_fill: [0.12, 0.28, 0.40, 1.0],
            walkway_color: [0.52, 0.62, 0.58, 0.85],
            walkway_width: 1.2,
            walkway_dash: 5.0,
            walkway_gap: 4.0,
            block_fill: [0.22, 0.23, 0.25, 0.95],
            // Desaturated stone with a dark edge, above the warm road palette.
            wall_fill: [0.58, 0.52, 0.42, 1.0],
            wall_outline: [0.03, 0.03, 0.04, 0.95],
            wall_outline_width: 1.0,
            wall_min_width: 2.0,
            building_fill: [0.10, 0.14, 0.20, 0.95],
            building_outline: [0.24, 0.32, 0.40, 0.85],
            building_outline_width: 0.6,
            road_casing: [0.02, 0.03, 0.04, 0.95],
            road_class_colors: [
                [0.55, 0.60, 0.68, 1.0],
                [0.48, 0.52, 0.60, 1.0],
                [0.42, 0.46, 0.54, 1.0],
                [0.36, 0.40, 0.46, 1.0],
                [0.30, 0.33, 0.38, 1.0],
                [0.60, 0.48, 0.30, 1.0],
            ],
            road_min_width: 1.5,
            road_outline_width: 0.75,
            lane_color: [0.58, 0.78, 0.88, 0.65],
            lane_width: 0.7,
            icon_size: 7.0,
            icon_border_width: 1.0,
            icon_border: [0.01, 0.02, 0.03, 0.95],
            icon_colors: [
                [0.25, 1.00, 0.55, 1.0],
                [1.00, 0.28, 0.22, 1.0],
                [1.00, 0.78, 0.15, 1.0],
                [0.20, 0.85, 1.00, 1.0],
                [0.85, 0.35, 1.00, 1.0],
                [0.95, 0.95, 0.75, 1.0],
                // Open gates: navigation teal.
                [0.30, 0.95, 0.85, 1.0],
                // Closed gates: warm rust, the "no exit here" beat.
                [0.95, 0.42, 0.24, 1.0],
            ],
            edge_inset: 5.0,
        }
    }
}

impl MinimapStyle {
    /// Warm paper field with dark ink roads and muted river fill, for the
    /// centered city map. The follow radar keeps the dark cyberpunk palette.
    pub fn paper() -> Self {
        Self {
            zoom: 0.55,
            cache_margin: 0.35,
            background: [0.90, 0.85, 0.74, 1.0],
            border: [0.20, 0.16, 0.11, 0.95],
            border_width: 1.5,
            district_outline: [0.42, 0.35, 0.24, 0.30],
            district_outline_width: 0.8,
            water_fill: [0.55, 0.66, 0.69, 1.0],
            walkway_color: [0.46, 0.37, 0.24, 0.95],
            walkway_width: 1.1,
            walkway_dash: 4.0,
            walkway_gap: 3.0,
            block_fill: [0.83, 0.77, 0.65, 1.0],
            wall_fill: [0.54, 0.44, 0.31, 1.0],
            wall_outline: [0.22, 0.17, 0.11, 0.95],
            wall_outline_width: 1.0,
            wall_min_width: 2.0,
            building_fill: [0.80, 0.74, 0.62, 0.85],
            building_outline: [0.45, 0.38, 0.27, 0.55],
            building_outline_width: 0.5,
            road_casing: [0.72, 0.66, 0.53, 0.95],
            road_class_colors: [
                // Inks: trunk black-brown, arterial dark umber, urban umber,
                // side street lighter, alley sepia, flyover warm ochre.
                [0.13, 0.11, 0.09, 1.0],
                [0.20, 0.16, 0.11, 1.0],
                [0.28, 0.23, 0.16, 1.0],
                [0.40, 0.34, 0.23, 1.0],
                [0.52, 0.45, 0.32, 1.0],
                [0.44, 0.31, 0.15, 1.0],
            ],
            road_min_width: 1.2,
            road_outline_width: 0.6,
            lane_color: [0.55, 0.47, 0.34, 0.55],
            lane_width: 0.6,
            icon_size: 7.0,
            icon_border_width: 1.0,
            icon_border: [0.10, 0.08, 0.05, 0.95],
            icon_colors: [
                [0.05, 0.42, 0.22, 1.0],
                [0.72, 0.10, 0.08, 1.0],
                [0.75, 0.50, 0.05, 1.0],
                [0.05, 0.38, 0.55, 1.0],
                [0.42, 0.12, 0.50, 1.0],
                [0.30, 0.27, 0.18, 1.0],
                [0.05, 0.45, 0.40, 1.0],
                [0.60, 0.25, 0.10, 1.0],
            ],
            edge_inset: 5.0,
        }
    }
}

// ---------------------------------------------------------------------------
// Projection
// ---------------------------------------------------------------------------

/// Axis-aligned world XZ rectangle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MinimapBounds {
    pub min: Vec2,
    pub max: Vec2,
}

impl MinimapBounds {
    pub fn new(a: Vec2, b: Vec2) -> Self {
        Self {
            min: a.min(b),
            max: a.max(b),
        }
    }

    pub fn from_center_half(center: Vec2, half: Vec2) -> Self {
        let half = half.max(Vec2::ZERO);
        Self {
            min: center - half,
            max: center + half,
        }
    }

    pub fn from_points(points: &[Vec2]) -> Option<Self> {
        let mut iter = points.iter().copied().filter(|p| p.is_finite());
        let first = iter.next()?;
        let mut bounds = Self {
            min: first,
            max: first,
        };
        for point in iter {
            bounds.min = bounds.min.min(point);
            bounds.max = bounds.max.max(point);
        }
        Some(bounds)
    }

    pub fn width(self) -> f32 {
        (self.max.x - self.min.x).max(0.0)
    }

    pub fn height(self) -> f32 {
        (self.max.y - self.min.y).max(0.0)
    }

    pub fn center(self) -> Vec2 {
        (self.min + self.max) * 0.5
    }

    /// Expand by `fraction` of the half extents on every side.
    pub fn expand(self, fraction: f32) -> Self {
        let half = (self.max - self.min) * 0.5;
        let half = half.max(Vec2::splat(0.5)) * (1.0 + fraction.max(0.0));
        Self::from_center_half(self.center(), half)
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    pub fn contains(self, point: Vec2) -> bool {
        point.x >= self.min.x
            && point.x <= self.max.x
            && point.y >= self.min.y
            && point.y <= self.max.y
    }

    pub fn contains_bounds(self, other: Self) -> bool {
        other.min.x >= self.min.x
            && other.min.y >= self.min.y
            && other.max.x <= self.max.x
            && other.max.y <= self.max.y
    }

    pub fn intersects(self, other: Self) -> bool {
        self.max.x >= other.min.x
            && other.max.x >= self.min.x
            && self.max.y >= other.min.y
            && other.max.y >= self.min.y
    }
}

/// Uniform world-XZ to panel-pixel mapping. North-up and axis aligned: `+X`
/// maps to screen-right, `+Z` maps to screen-down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MinimapProjection {
    pub panel: UiRect,
    pub bounds: MinimapBounds,
    /// Physical pixels per world metre.
    pub scale: f32,
}

impl MinimapProjection {
    /// Fit `bounds` inside `panel` without stretching.
    pub fn fit(panel: UiRect, bounds: MinimapBounds) -> Self {
        let sx = panel.w.max(1.0) / bounds.width().max(1.0e-3);
        let sy = panel.h.max(1.0) / bounds.height().max(1.0e-3);
        let mut scale = sx.min(sy);
        if !scale.is_finite() || scale <= 0.0 {
            scale = 1.0;
        }
        Self {
            panel,
            bounds,
            scale,
        }
    }

    /// Use a known scale; `bounds` may be larger than the panel (cache margin).
    pub fn with_scale(panel: UiRect, bounds: MinimapBounds, scale: f32) -> Self {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        Self {
            panel,
            bounds,
            scale,
        }
    }

    pub fn project(self, world: Vec2) -> Vec2 {
        let screen_center = Vec2::new(
            self.panel.x + self.panel.w * 0.5,
            self.panel.y + self.panel.h * 0.5,
        );
        screen_center + (world - self.bounds.center()) * self.scale
    }

    pub fn unproject(self, screen: Vec2) -> Vec2 {
        let screen_center = Vec2::new(
            self.panel.x + self.panel.w * 0.5,
            self.panel.y + self.panel.h * 0.5,
        );
        self.bounds.center() + (screen - screen_center) / self.scale
    }

    /// Clamp a projected world point to the panel, inset by `inset_px`.
    /// Returns the clamped position and whether the source was outside.
    pub fn clamp_to_panel(self, world: Vec2, inset_px: f32) -> (Vec2, bool) {
        let projected = self.project(world);
        let inset = inset_px.max(0.0);
        let min = Vec2::new(self.panel.x + inset, self.panel.y + inset);
        let max = Vec2::new(self.panel.right() - inset, self.panel.bottom() - inset);
        let inside = projected.x >= min.x
            && projected.x <= max.x
            && projected.y >= min.y
            && projected.y <= max.y;
        let center = Vec2::new(
            self.panel.x + self.panel.w * 0.5,
            self.panel.y + self.panel.h * 0.5,
        );
        let x = if min.x <= max.x {
            projected.x.clamp(min.x, max.x)
        } else {
            center.x
        };
        let y = if min.y <= max.y {
            projected.y.clamp(min.y, max.y)
        } else {
            center.y
        };
        (Vec2::new(x, y), !inside)
    }

    pub fn contains_screen(self, point: Vec2, inset_px: f32) -> bool {
        let inset = inset_px.max(0.0);
        point.x >= self.panel.x + inset
            && point.x <= self.panel.right() - inset
            && point.y >= self.panel.y + inset
            && point.y <= self.panel.bottom() - inset
    }
}

// ---------------------------------------------------------------------------
// Renderer
// ---------------------------------------------------------------------------

/// Per-frame diagnostics returned by [`MinimapRenderer::draw`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MinimapStats {
    pub static_rebuilt: bool,
    pub static_builds: usize,
    pub cached_triangles: usize,
    pub static_vertices: usize,
    pub chrome_vertices: usize,
    pub icon_vertices: usize,
    pub clamped_icons: usize,
    pub culled_icons: usize,
    pub total_vertices: usize,
    pub budget_hit: bool,
    /// Per-frame vertex budget this draw was capped to.
    pub budget: usize,
    /// Detail level the static layers were built at.
    pub lod: MinimapLod,
    /// Gate icons actually drawn (after overview declutter).
    pub gates_drawn: usize,
    /// Closed gates merged into a neighbouring pin at overview scale.
    pub gates_merged: usize,
    /// Label candidates that survived the span/curvature fit for this frame.
    pub label_candidates: usize,
    /// Labels the current-street tracker resolved (`None` in a plaza/unmapped).
    pub current_street: Option<usize>,
}

/// One screen-space label slot. The renderer fits it; the HUD owns the font and
/// therefore the final text box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MinimapLabelCandidate {
    /// Index into [`MinimapData::labels`].
    pub label: usize,
    /// Text baseline-left anchor in physical pixels, before the HUD clamps it.
    pub anchor: Vec2,
    /// Screen-space bearing of the fitted span, radians. Upright text ignores
    /// it; a future rotated renderer may use it.
    pub bearing: f32,
    /// Visible straight span this candidate sits on, in pixels.
    pub span_px: f32,
    /// [`MinimapLabelPriority::rank`] of the source run.
    pub rank: u8,
}

/// Current-street resolver with distance/time hysteresis (roadmap §8.1).
///
/// Candidate search is restricted to the player's label-grid cell plus its
/// neighbours. The previous street is retained until a challenger is closer by
/// [`STREET_SWITCH_MARGIN_M`] for [`STREET_HOLD_S`], and a lost street is
/// dropped after the same hold so a plaza or unmapped area never keeps a stale
/// name indefinitely.
#[derive(Clone, Debug, Default)]
pub struct MinimapStreetTracker {
    current: Option<usize>,
    challenger: Option<usize>,
    challenger_since: f32,
    lost_since: Option<f32>,
    last_now: f32,
    initialized: bool,
    /// Cached 3x3 label indices; refreshed only when the player changes cell.
    near_cell: Option<(i16, i16)>,
    near: Vec<usize>,
    /// Player deck height when the host can report it.
    pub player_height: Option<f32>,
}

impl MinimapStreetTracker {
    pub fn current(&self) -> Option<usize> {
        self.current
    }

    pub fn reset(&mut self) {
        *self = Self {
            player_height: self.player_height,
            ..Self::default()
        };
    }

    /// Feed one frame. `now_s` is a monotonic clock in seconds.
    pub fn update(
        &mut self,
        data: &MinimapData,
        pos: Vec2,
        yaw: f32,
        now_s: f32,
    ) -> Option<usize> {
        if !pos.is_finite() || !now_s.is_finite() {
            return self.current;
        }
        if !self.initialized || now_s < self.last_now {
            self.initialized = true;
            self.last_now = now_s;
            self.lost_since = None;
            self.challenger = None;
        }
        self.last_now = now_s;
        let forward = Vec2::new(yaw.cos(), yaw.sin());
        let cell = if data.label_cell_m > 0.0 {
            Some((
                (pos.x / data.label_cell_m).floor() as i16,
                (pos.y / data.label_cell_m).floor() as i16,
            ))
        } else {
            None
        };
        if cell != self.near_cell || self.near.is_empty() {
            self.near = data.label_indices_near(pos);
            self.near_cell = cell;
        }
        let near = &self.near;

        // Height filtering keeps a deck from claiming the street beneath it.
        let mut best: Option<(usize, f32, f32)> = None;
        let mut pass = 0;
        while pass < 2 {
            for index in near {
                let Some(label) = data.labels.get(*index) else {
                    continue;
                };
                if label.points.len() < 2 {
                    continue;
                }
                if pass == 0
                    && let (Some(height), true) = (self.player_height, label.y_m.is_finite())
                    && (label.y_m - height).abs() > STREET_LEVEL_TOLERANCE_M
                {
                    continue;
                }
                let (dist, tangent) = polyline_probe(&label.points, pos);
                if !dist.is_finite() {
                    continue;
                }
                let half_width = if label.width_m.is_finite() && label.width_m > 0.0 {
                    label.width_m * 0.5
                } else {
                    1.0
                };
                if dist > half_width + STREET_ACCEPT_SIDEWALK_M {
                    continue;
                }
                let alignment = tangent.map_or(0.0, |t| t.dot(forward).abs());
                let score = dist + (1.0 - alignment) * 1.5;
                if best.is_none_or(|(_, best_score, _)| score < best_score) {
                    best = Some((*index, score, dist));
                }
            }
            // If the height filter rejected every candidate, retry without it so
            // a coarse deck height cannot blank the label.
            if best.is_some() || self.player_height.is_none() {
                break;
            }
            pass += 1;
        }

        match best {
            None => {
                // Keep the previous name for the hold window, then clear it.
                if self.current.is_some() {
                    let since = *self.lost_since.get_or_insert(now_s);
                    if now_s - since >= STREET_HOLD_S {
                        self.current = None;
                        self.challenger = None;
                        self.lost_since = None;
                    }
                } else {
                    self.lost_since = None;
                }
            }
            Some((candidate, _, candidate_dist)) => {
                self.lost_since = None;
                if self.current == Some(candidate) {
                    self.challenger = None;
                    return self.current;
                }
                match self.current {
                    None => {
                        self.current = Some(candidate);
                        self.challenger = None;
                    }
                    Some(current) => {
                        // The retained street's distance may be larger than the
                        // accept radius once the player leaves it; treat that as
                        // infinitely far so the challenger can win immediately
                        // after the hold.
                        let current_dist = data
                            .labels
                            .get(current)
                            .and_then(|label| {
                                let (dist, _) = polyline_probe(&label.points, pos);
                                (dist <= label.width_m.max(1.0) * 0.5
                                    + STREET_ACCEPT_SIDEWALK_M)
                                    .then_some(dist)
                            })
                            .unwrap_or(f32::INFINITY);
                        let wins_by_margin =
                            candidate_dist + STREET_SWITCH_MARGIN_M < current_dist;
                        if self.challenger != Some(candidate) {
                            self.challenger = Some(candidate);
                            self.challenger_since = now_s;
                        }
                        let held = now_s - self.challenger_since >= STREET_HOLD_S;
                        if wins_by_margin && held {
                            self.current = Some(candidate);
                            self.challenger = None;
                        }
                    }
                }
            }
        }
        self.current
    }
}

/// Nearest point on a polyline, the tangent at that point, and the distance.
fn polyline_probe(points: &[Vec2], pos: Vec2) -> (f32, Option<Vec2>) {
    let mut best_dist = f32::INFINITY;
    let mut best_tangent = None;
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if !a.is_finite() || !b.is_finite() {
            continue;
        }
        let segment = b - a;
        let len_sq = segment.length_squared();
        if len_sq <= 1.0e-9 {
            continue;
        }
        let t = ((pos - a).dot(segment) / len_sq).clamp(0.0, 1.0);
        let closest = a + segment * t;
        let dist = closest.distance(pos);
        if dist < best_dist {
            best_dist = dist;
            best_tangent = Some(segment / len_sq.sqrt());
        }
    }
    (best_dist, best_tangent)
}

#[derive(Clone, Copy, Debug)]
struct CachedTriangle {
    points: [Vec2; 3],
    color: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct StaticKey {
    revision: u64,
    panel: UiRect,
    unit: f32,
    zoom: f32,
    view: MinimapView,
    lod: MinimapLod,
}

struct StaticCache {
    key: Option<StaticKey>,
    projection: MinimapProjection,
    bounds: MinimapBounds,
    triangles: Vec<CachedTriangle>,
    label_candidates: Vec<MinimapLabelCandidate>,
}

impl Default for StaticCache {
    fn default() -> Self {
        Self {
            key: None,
            projection: MinimapProjection {
                panel: UiRect {
                    x: 0.0,
                    y: 0.0,
                    w: 1.0,
                    h: 1.0,
                },
                bounds: MinimapBounds::default(),
                scale: 1.0,
            },
            bounds: MinimapBounds::default(),
            triangles: Vec::new(),
            label_candidates: Vec::new(),
        }
    }
}

/// Turns a [`MinimapData`] document plus player pose and icons into HUD
/// triangles. Static map geometry is cached; only icons are rebuilt per frame.
pub struct MinimapRenderer {
    style: MinimapStyle,
    budget: usize,
    /// Hard cap set by [`Self::with_budget`] / [`Self::draw_into_hud`]. When it
    /// is `None` the budget grows with the visible document, up to
    /// [`MAX_MINIMAP_VERTEX_BUDGET`].
    hard_cap: Option<usize>,
    cache: StaticCache,
    static_builds: usize,
    /// Cached label slots translated by the current follow pan.
    frame_labels: Vec<MinimapLabelCandidate>,
    street: MinimapStreetTracker,
    current_street: Option<usize>,
    /// Deterministic clock override for tests; otherwise the renderer times
    /// itself from its first draw.
    street_now: Option<f32>,
    clock_start: Option<std::time::Instant>,
    last_projection: Option<MinimapProjection>,
}

impl Default for MinimapRenderer {
    fn default() -> Self {
        Self::new(MinimapStyle::default())
    }
}

impl MinimapRenderer {
    pub fn new(style: MinimapStyle) -> Self {
        Self {
            style,
            budget: MINIMAP_VERTEX_BUDGET,
            hard_cap: None,
            cache: StaticCache::default(),
            static_builds: 0,
            frame_labels: Vec::new(),
            street: MinimapStreetTracker::default(),
            current_street: None,
            street_now: None,
            clock_start: None,
            last_projection: None,
        }
    }

    /// Pins an absolute per-frame budget instead of letting it scale.
    pub fn with_budget(mut self, budget: usize) -> Self {
        let budget = budget.max(3);
        self.budget = budget;
        self.hard_cap = Some(budget);
        self
    }

    pub fn style(&self) -> &MinimapStyle {
        &self.style
    }

    /// Replaces the style and invalidates cached geometry.
    pub fn set_style(&mut self, style: MinimapStyle) {
        self.style = style;
        self.invalidate_static();
    }

    pub fn budget(&self) -> usize {
        self.hard_cap.unwrap_or(self.budget)
    }

    pub fn set_budget(&mut self, budget: usize) {
        let budget = budget.max(3);
        self.budget = budget;
        self.hard_cap = Some(budget);
    }

    /// Number of times static geometry has been tessellated in this renderer's
    /// lifetime. Useful for assertions and telemetry.
    pub fn static_builds(&self) -> usize {
        self.static_builds
    }

    /// Forces the next frame to rebuild roads/buildings/districts.
    pub fn invalidate_static(&mut self) {
        self.cache.key = None;
    }

    /// Screen-space label slots fitted by the last draw. The HUD measures the
    /// text and performs the final collision pass.
    pub fn label_candidates(&self) -> &[MinimapLabelCandidate] {
        &self.frame_labels
    }

    /// Projection used by the last draw, for HUD overlays that must place the
    /// player icon or clamp a callout.
    pub fn last_projection(&self) -> Option<MinimapProjection> {
        self.last_projection
    }

    /// Index into [`MinimapData::labels`] of the street under the player, or
    /// `None` in a plaza, building or unmapped area.
    pub fn current_street(&self) -> Option<usize> {
        self.current_street
    }

    /// Host hook: the player's deck height, when available, separates a stacked
    /// crossing. Passing `None` disables the height filter.
    pub fn set_player_height(&mut self, height: Option<f32>) {
        let height = height.filter(|value| value.is_finite());
        if self.street.player_height != height {
            self.street.player_height = height;
        }
    }

    /// Deterministic time for replay tests. `None` restores the wall clock.
    pub fn set_street_clock(&mut self, now_s: Option<f32>) {
        self.street_now = now_s.filter(|value| value.is_finite());
    }

    /// Appends one minimap layer to `out`.
    ///
    /// `out` may already contain other HUD geometry; the renderer only spends
    /// its own [`Self::budget`] vertices and never touches earlier entries.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        data: &MinimapData,
        pose: MinimapPose,
        view: MinimapView,
        icons: &[MinimapIcon],
        layout: &UiLayout,
        panel: UiRect,
        out: &mut Vec<HudVertex>,
    ) -> MinimapStats {
        let pose = MinimapPose {
            position: if pose.position.is_finite() {
                pose.position
            } else {
                Vec2::ZERO
            },
            yaw: if pose.yaw.is_finite() { pose.yaw } else { 0.0 },
        };
        self.draw_with_cap(data, pose, view, icons, layout, panel, out, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_with_cap(
        &mut self,
        data: &MinimapData,
        pose: MinimapPose,
        view: MinimapView,
        icons: &[MinimapIcon],
        layout: &UiLayout,
        panel: UiRect,
        out: &mut Vec<HudVertex>,
        cap: Option<usize>,
    ) -> MinimapStats {
        let unit = layout.unit;
        let visible = Self::visible_bounds(&self.style, pose, view, unit, panel);
        let projection = Self::projection_for(&self.style, pose, view, unit, panel, visible);
        let lod = MinimapLod::for_scale(projection.scale);
        self.last_projection = Some(projection);
        let now_s = self.street_now.unwrap_or_else(|| {
            self.clock_start
                .get_or_insert_with(std::time::Instant::now)
                .elapsed()
                .as_secs_f32()
        });
        self.current_street = self.street.update(data, pose.position, pose.yaw, now_s);
        let key = StaticKey {
            revision: data.revision,
            panel,
            unit,
            zoom: self.style.zoom,
            view,
            lod,
        };
        let cache_valid = self.cache.key == Some(key) && self.cache.bounds.contains_bounds(visible);
        let static_rebuilt = !cache_valid;
        if static_rebuilt {
            self.rebuild_static(data, key, view, visible, panel, unit, lod);
        }

        // Scale the budget with the visible document. The floor is the shipped
        // slice budget, so nothing about the 42-chunk slice changes; the
        // ceiling keeps the walled-city views from starving the rest of the HUD.
        // A clipped triangle expands to a quad fan (6 vertices instead of 3),
        // so the demand carries 25% slack; without it the last wall segment
        // would be dropped even though the total would have fit.
        let static_demand = self
            .cache
            .triangles
            .len()
            .saturating_mul(3)
            .saturating_add(self.cache.triangles.len() / 4);
        let icon_demand = (data.markers.len() + data.gates.len() + icons.len() + 1) * 24;
        // Chrome is background + up to four border rects, 6 vertices each.
        let demand = static_demand
            .saturating_add(icon_demand)
            .saturating_add(CHROME_VERTEX_RESERVE);
        let ceiling = cap
            .or(self.hard_cap)
            .unwrap_or(MAX_MINIMAP_VERTEX_BUDGET)
            .max(3);
        let budget = demand.min(ceiling).max(self.budget.min(ceiling)).max(3);

        let start = out.len();
        let limit = start.saturating_add(budget);
        let mut sink = VertexSink::new(out, limit);
        let mut stats = MinimapStats {
            static_rebuilt,
            budget,
            lod,
            ..MinimapStats::default()
        };

        self.draw_chrome(&mut sink, panel, unit, &mut stats);

        // Keep room for the icons so a dense road cache cannot hide objectives.
        let icon_reserve = (icons.len() + data.markers.len() + data.gates.len() + 1) * 24;
        let full_limit = sink.limit;
        sink.limit = full_limit.saturating_sub(icon_reserve);
        let static_start = sink.out.len();
        let pan = (self.cache.projection.bounds.center() - projection.bounds.center())
            * self.cache.projection.scale;
        for triangle in &self.cache.triangles {
            sink.push_triangle_clipped(
                [
                    triangle.points[0] + pan,
                    triangle.points[1] + pan,
                    triangle.points[2] + pan,
                ],
                triangle.color,
                panel,
            );
        }
        stats.static_vertices = sink.out.len() - static_start;
        stats.cached_triangles = self.cache.triangles.len();
        sink.limit = full_limit;

        // Labels are cached geometry: only the pan translation is per frame.
        self.frame_labels.clear();
        self.frame_labels
            .extend(self.cache.label_candidates.iter().map(|candidate| {
                MinimapLabelCandidate {
                    anchor: candidate.anchor + pan,
                    ..*candidate
                }
            }));
        stats.label_candidates = self.frame_labels.len();
        stats.current_street = self.current_street;

        let icon_start = sink.out.len();
        let icon_px = layout.px(self.style.icon_size).max(2.0);
        let radius = icon_px * 0.5;

        for marker in &data.markers {
            self.draw_one_icon(
                &mut sink,
                projection,
                unit,
                radius,
                marker.kind.icon_kind(),
                marker.pos,
                0.0,
                &mut stats,
            );
        }
        for icon in icons {
            self.draw_one_icon(
                &mut sink, projection, unit, radius, icon.kind, icon.pos, icon.yaw, &mut stats,
            );
        }
        self.draw_gates(&mut sink, projection, unit, radius, data, lod, &mut stats);
        self.draw_one_icon(
            &mut sink,
            projection,
            unit,
            radius,
            MinimapIconKind::Player,
            pose.position,
            pose.yaw,
            &mut stats,
        );

        stats.icon_vertices = sink.out.len() - icon_start;
        stats.total_vertices = sink.out.len() - start;
        stats.static_builds = self.static_builds;
        stats.budget_hit = sink.hit;
        stats
    }

    /// Convenience wrapper for the live HUD. Caps the layer to the remaining
    /// space in the shared [`Hud2d`] vertex pool (the rest of the HUD is queued
    /// before the minimap), so the map can grow with the city without ever
    /// truncating text or weapon panels.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_into_hud(
        &mut self,
        hud: &mut Hud2d,
        data: &MinimapData,
        pose: MinimapPose,
        view: MinimapView,
        icons: &[MinimapIcon],
        layout: &UiLayout,
        panel: UiRect,
    ) -> MinimapStats {
        let ceiling = self.hard_cap.unwrap_or(MAX_MINIMAP_VERTEX_BUDGET);
        let remaining = hud
            .max_verts()
            .saturating_sub(hud.vertex_count())
            .min(ceiling);
        if remaining < 3 {
            return MinimapStats {
                budget_hit: true,
                static_builds: self.static_builds,
                ..MinimapStats::default()
            };
        }
        let pose = MinimapPose {
            position: if pose.position.is_finite() {
                pose.position
            } else {
                Vec2::ZERO
            },
            yaw: if pose.yaw.is_finite() { pose.yaw } else { 0.0 },
        };
        self.draw_with_cap(
            data,
            pose,
            view,
            icons,
            layout,
            panel,
            &mut hud.vertices,
            Some(remaining),
        )
    }

    fn visible_bounds(
        style: &MinimapStyle,
        pose: MinimapPose,
        view: MinimapView,
        unit: f32,
        panel: UiRect,
    ) -> MinimapBounds {
        match view {
            MinimapView::Fixed(bounds) => bounds,
            MinimapView::Follow => {
                let scale = (style.zoom * unit).max(1.0e-4);
                let half = Vec2::new(panel.w * 0.5 / scale, panel.h * 0.5 / scale);
                MinimapBounds::from_center_half(pose.position, half)
            }
        }
    }

    fn projection_for(
        style: &MinimapStyle,
        _pose: MinimapPose,
        view: MinimapView,
        unit: f32,
        panel: UiRect,
        visible: MinimapBounds,
    ) -> MinimapProjection {
        match view {
            MinimapView::Fixed(bounds) => MinimapProjection::fit(panel, bounds),
            MinimapView::Follow => {
                let scale = (style.zoom * unit).max(1.0e-4);
                MinimapProjection::with_scale(panel, visible, scale)
            }
        }
    }

    fn rebuild_static(
        &mut self,
        data: &MinimapData,
        key: StaticKey,
        view: MinimapView,
        visible: MinimapBounds,
        panel: UiRect,
        unit: f32,
        lod: MinimapLod,
    ) {
        let (bounds, projection) = match view {
            MinimapView::Fixed(bounds) => (bounds, MinimapProjection::fit(panel, bounds)),
            MinimapView::Follow => {
                let scale = (self.style.zoom * unit).max(1.0e-4);
                let bounds = visible.expand(self.style.cache_margin);
                (bounds, MinimapProjection::with_scale(panel, bounds, scale))
            }
        };
        let mut triangles = Vec::new();
        let style = &self.style;
        // A map without arterials (the shipped Chongqing slice is alley-heavy)
        // would lose its whole road network at the overview level. Step down one
        // level for roads only, so the LOD never turns a city into a blank panel.
        let road_lod = if data
            .roads
            .iter()
            .any(|road| lod.keeps_road_class(road.class))
        {
            lod
        } else if data
            .roads
            .iter()
            .any(|road| MinimapLod::District.keeps_road_class(road.class))
        {
            MinimapLod::District
        } else {
            MinimapLod::Follow
        };

        // Water sits under everything: rivers frame the city silhouette.
        for water in &data.water {
            if water.polygon.len() < 3 {
                continue;
            }
            let Some(bbox) = MinimapBounds::from_points(&water.polygon) else {
                continue;
            };
            if !bbox.intersects(bounds) {
                continue;
            }
            add_polygon_fill(&mut triangles, &water.polygon, projection, style.water_fill);
        }

        for district in &data.districts {
            if district.polygon.len() < 3 {
                continue;
            }
            let Some(bbox) = MinimapBounds::from_points(&district.polygon) else {
                continue;
            };
            if !bbox.intersects(bounds) {
                continue;
            }
            add_polygon_fill(&mut triangles, &district.polygon, projection, district.tint);
            // A chunk outline is a useful block boundary at street level, but at
            // full-city zoom 183 outlines read as a 128 m grid over the whole
            // map, so the overview drops them.
            if lod != MinimapLod::Overview {
                add_polygon_outline(
                    &mut triangles,
                    &district.polygon,
                    projection,
                    style.district_outline_width * unit,
                    style.district_outline,
                );
            }
        }

        // Block fill replaces building footprints at the district LOD and is
        // dropped entirely at overview scale, where it would read as noise.
        // One axis-aligned quad per block is the district-scale silhouette: a
        // fully triangulated face with an outline costs ~40% of the budget for
        // detail that is sub-pixel at 1:5000.
        if lod.draws_blocks() {
            for block in &data.blocks {
                if block.polygon.len() < 3 {
                    continue;
                }
                let Some(bbox) = MinimapBounds::from_points(&block.polygon) else {
                    continue;
                };
                if !bbox.intersects(bounds) {
                    continue;
                }
                add_bbox_fill(&mut triangles, bbox, projection, style.block_fill);
            }
        }

        if lod.draws_buildings() {
            for building in &data.buildings {
                if building.footprint.len() < 3 {
                    continue;
                }
                let Some(bbox) = MinimapBounds::from_points(&building.footprint) else {
                    continue;
                };
                if !bbox.intersects(bounds) {
                    continue;
                }
                add_polygon_fill(
                    &mut triangles,
                    &building.footprint,
                    projection,
                    style.building_fill,
                );
            }
            for building in &data.buildings {
                if building.footprint.len() < 3 {
                    continue;
                }
                let Some(bbox) = MinimapBounds::from_points(&building.footprint) else {
                    continue;
                };
                if !bbox.intersects(bounds) {
                    continue;
                }
                add_polygon_outline(
                    &mut triangles,
                    &building.footprint,
                    projection,
                    style.building_outline_width * unit,
                    style.building_outline,
                );
            }
        }

        // Casings first, then fills, so a wide road never paints over the fill
        // of the road it overlaps at a junction. Below street level a casing is
        // sub-pixel, so the district and overview LODs drop it.
        for road in &data.roads {
            if road_lod != MinimapLod::Follow {
                break;
            }
            if !road_lod.keeps_road_class(road.class) {
                continue;
            }
            let Some(bbox) = MinimapBounds::from_points(&road.points) else {
                continue;
            };
            if road.points.len() < 2 || !bbox.intersects(bounds) {
                continue;
            }
            let width = road_width_px(road, projection.scale, style, unit);
            add_polyline(
                &mut triangles,
                &road.points,
                projection,
                width + style.road_outline_width * unit * 2.0,
                style.road_casing,
            );
        }
        for road in &data.roads {
            if !road_lod.keeps_road_class(road.class) {
                continue;
            }
            let Some(bbox) = MinimapBounds::from_points(&road.points) else {
                continue;
            };
            if road.points.len() < 2 || !bbox.intersects(bounds) {
                continue;
            }
            let width = road_width_px(road, projection.scale, style, unit);
            let color = style.road_class_colors[road.class.index()];
            add_polyline_lod(
                &mut triangles,
                &road.points,
                projection,
                width,
                color,
                road_lod != MinimapLod::Overview,
            );
        }
        for lane in &data.lanes {
            let Some(bbox) = MinimapBounds::from_points(&lane.points) else {
                continue;
            };
            if lane.points.len() < 2 || !bbox.intersects(bounds) {
                continue;
            }
            add_polyline(
                &mut triangles,
                &lane.points,
                projection,
                style.lane_width * unit,
                style.lane_color,
            );
        }
        // Pedestrian-only ways are context, not carriageways: dashed and thin,
        // drawn above the road fill so a plaza edge stays legible.
        for walkway in &data.walkways {
            let Some(bbox) = MinimapBounds::from_points(&walkway.points) else {
                continue;
            };
            if walkway.points.len() < 2 || !bbox.intersects(bounds) {
                continue;
            }
            let width = if walkway.width_m.is_finite() && walkway.width_m > 0.0 {
                (walkway.width_m * projection.scale).max(1.0)
            } else {
                1.5
            };
            add_dashed_polyline(
                &mut triangles,
                &walkway.points,
                projection,
                width.min(style.walkway_width * unit * 2.0),
                style.walkway_color,
                style.walkway_dash * unit,
                style.walkway_gap * unit,
            );
        }

        // The wall ribbon goes above the streets: at full-city zoom it is the
        // silhouette of the whole map, so its casing is drawn first.
        for wall in &data.wall {
            if wall.points.len() < 2 {
                continue;
            }
            let Some(bbox) = MinimapBounds::from_points(&wall.points) else {
                continue;
            };
            if !bbox.intersects(bounds) {
                continue;
            }
            let width = wall_width_px(wall, projection.scale, style, unit);
            add_polyline(
                &mut triangles,
                &wall.points,
                projection,
                width + style.wall_outline_width * unit * 2.0,
                style.wall_outline,
            );
        }
        for wall in &data.wall {
            if wall.points.len() < 2 {
                continue;
            }
            let Some(bbox) = MinimapBounds::from_points(&wall.points) else {
                continue;
            };
            if !bbox.intersects(bounds) {
                continue;
            }
            let width = wall_width_px(wall, projection.scale, style, unit);
            add_polyline(
                &mut triangles,
                &wall.points,
                projection,
                width,
                style.wall_fill,
            );
        }

        let label_candidates =
            build_label_candidates(data, projection, panel, bounds, unit);
        self.cache = StaticCache {
            key: Some(key),
            projection,
            bounds,
            triangles,
            label_candidates,
        };
        self.static_builds += 1;
    }

    fn draw_chrome(
        &self,
        sink: &mut VertexSink<'_>,
        panel: UiRect,
        unit: f32,
        stats: &mut MinimapStats,
    ) {
        let before = sink.out.len();
        if self.style.background[3] > 0.0 {
            sink.push_rect(panel, self.style.background);
        }
        let border = self.style.border_width * unit;
        if border > 0.0 && self.style.border[3] > 0.0 {
            let border = border.min(panel.w * 0.5).min(panel.h * 0.5);
            if border > 0.0 {
                sink.push_rect(
                    UiRect {
                        x: panel.x,
                        y: panel.y,
                        w: panel.w,
                        h: border,
                    },
                    self.style.border,
                );
                sink.push_rect(
                    UiRect {
                        x: panel.x,
                        y: panel.bottom() - border,
                        w: panel.w,
                        h: border,
                    },
                    self.style.border,
                );
                let inner_h = (panel.h - border * 2.0).max(0.0);
                if inner_h > 0.0 {
                    sink.push_rect(
                        UiRect {
                            x: panel.x,
                            y: panel.y + border,
                            w: border,
                            h: inner_h,
                        },
                        self.style.border,
                    );
                    sink.push_rect(
                        UiRect {
                            x: panel.right() - border,
                            y: panel.y + border,
                            w: border,
                            h: inner_h,
                        },
                        self.style.border,
                    );
                }
            }
        }
        stats.chrome_vertices = sink.out.len() - before;
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_one_icon(
        &self,
        sink: &mut VertexSink<'_>,
        projection: MinimapProjection,
        unit: f32,
        radius: f32,
        kind: MinimapIconKind,
        world: Vec2,
        yaw: f32,
        stats: &mut MinimapStats,
    ) -> bool {
        if !world.is_finite() {
            stats.culled_icons += 1;
            return false;
        }
        let inset = radius + self.style.edge_inset * unit;
        let (center, clamped) = projection.clamp_to_panel(world, inset);
        if clamped && !kind.clamps_to_edge() {
            stats.culled_icons += 1;
            return false;
        }
        if clamped {
            stats.clamped_icons += 1;
        }
        let scale = if clamped { 1.15 } else { 1.0 };
        let outer_r = radius * scale;
        let inner_r = (radius - self.style.icon_border_width * unit).max(radius * 0.35) * scale;
        let color = self.style.icon_colors[kind.index()];
        let border = self.style.icon_border;
        match kind {
            MinimapIconKind::Player => {
                push_arrow(sink, center, yaw, outer_r, border);
                push_arrow(sink, center, yaw, inner_r, color);
            }
            MinimapIconKind::Vehicle => {
                push_vehicle(sink, center, yaw, outer_r, border);
                push_vehicle(sink, center, yaw, inner_r, color);
            }
            MinimapIconKind::Police => {
                push_square(sink, center, outer_r, border);
                push_square(sink, center, inner_r, color);
            }
            MinimapIconKind::Objective => {
                push_diamond(sink, center, outer_r, border);
                push_diamond(sink, center, inner_r, color);
            }
            MinimapIconKind::Extraction => {
                push_diamond(sink, center, outer_r, border);
                push_square(sink, center, inner_r * 0.7, color);
            }
            MinimapIconKind::Fixer => {
                push_square(sink, center, outer_r, border);
                push_diamond(sink, center, inner_r * 0.85, color);
            }
            // Hollow ring: the gate is passable.
            MinimapIconKind::GateOpen => {
                push_diamond(sink, center, outer_r, border);
                push_diamond(sink, center, inner_r, color);
                push_diamond(sink, center, inner_r * 0.45, border);
            }
            // Solid block: the gate is sealed.
            MinimapIconKind::GateClosed => {
                push_square(sink, center, outer_r, border);
                push_square(sink, center, inner_r, color);
            }
        }
        true
    }

    /// Gate POIs. Open gates are always pinned; at overview scale closed gates
    /// that would collide with an already-drawn pin are merged into it, because
    /// 17 icons in a 136 px panel sit ~8 px apart.
    fn draw_gates(
        &self,
        sink: &mut VertexSink<'_>,
        projection: MinimapProjection,
        unit: f32,
        radius: f32,
        data: &MinimapData,
        lod: MinimapLod,
        stats: &mut MinimapStats,
    ) {
        let gate_radius = (radius * lod.gate_icon_scale()).max(2.0);
        let merge_distance = gate_radius * 2.2;
        let mut closed_pins: Vec<Vec2> = Vec::new();
        for gate in &data.gates {
            if !gate.pos.is_finite() {
                stats.culled_icons += 1;
                continue;
            }
            let screen = projection.project(gate.pos);
            if !gate.open && lod.merges_closed_gates() {
                if closed_pins
                    .iter()
                    .any(|pin| pin.distance(screen) < merge_distance)
                {
                    stats.gates_merged += 1;
                    continue;
                }
                closed_pins.push(screen);
            }
            let kind = if gate.open {
                MinimapIconKind::GateOpen
            } else {
                MinimapIconKind::GateClosed
            };
            if self.draw_one_icon(
                sink,
                projection,
                unit,
                gate_radius,
                kind,
                gate.pos,
                0.0,
                stats,
            ) {
                stats.gates_drawn += 1;
            }
        }
    }
}

fn road_width_px(road: &MinimapRoad, scale: f32, style: &MinimapStyle, unit: f32) -> f32 {
    let authored = if road.width_m.is_finite() && road.width_m > 0.0 {
        road.width_m
    } else {
        road.class.default_width_m()
    };
    (authored * scale).max(style.road_min_width * unit)
}

/// Wall ribbon width: the authored world width, clamped up to the legible
/// minimum so the wall never disappears at full-city zoom.
fn wall_width_px(wall: &MinimapWall, scale: f32, style: &MinimapStyle, unit: f32) -> f32 {
    let authored = if wall.width_m.is_finite() && wall.width_m > 0.0 {
        wall.width_m
    } else {
        3.0
    };
    (authored * scale).max(style.wall_min_width.max(2.0) * unit)
}

// ---------------------------------------------------------------------------
// Vertex sink + clipping
// ---------------------------------------------------------------------------

struct VertexSink<'a> {
    out: &'a mut Vec<HudVertex>,
    limit: usize,
    hit: bool,
}

impl<'a> VertexSink<'a> {
    fn new(out: &'a mut Vec<HudVertex>, limit: usize) -> Self {
        Self {
            out,
            limit,
            hit: false,
        }
    }

    fn push_fan(&mut self, points: &[Vec2], color: [f32; 4]) {
        if points.len() < 3 {
            return;
        }
        let needed = (points.len() - 2) * 3;
        if self.out.len().saturating_add(needed) > self.limit {
            self.hit = true;
            return;
        }
        for index in 1..points.len() - 1 {
            for vertex in [points[0], points[index], points[index + 1]] {
                self.out.push(HudVertex {
                    pos: [vertex.x, vertex.y],
                    uv: WHITE_UV,
                    color,
                });
            }
        }
    }

    fn push_rect(&mut self, rect: UiRect, color: [f32; 4]) {
        if rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let points = [
            Vec2::new(rect.x, rect.y),
            Vec2::new(rect.right(), rect.y),
            Vec2::new(rect.right(), rect.bottom()),
            Vec2::new(rect.x, rect.bottom()),
        ];
        self.push_fan(&points, color);
    }

    fn push_triangle_clipped(&mut self, triangle: [Vec2; 3], color: [f32; 4], panel: UiRect) {
        if !triangle.iter().all(|point| point.is_finite()) {
            return;
        }
        if triangle.iter().all(|point| rect_contains(panel, *point)) {
            self.push_fan(&triangle, color);
            return;
        }
        if !triangle_bbox_intersects(triangle, panel) {
            return;
        }
        let (clipped, len) = clip_triangle_to_rect(triangle, panel);
        if len >= 3 {
            self.push_fan(&clipped[..len], color);
        }
    }
}

fn rect_contains(rect: UiRect, point: Vec2) -> bool {
    point.x >= rect.x && point.x <= rect.right() && point.y >= rect.y && point.y <= rect.bottom()
}

fn triangle_bbox_intersects(triangle: [Vec2; 3], rect: UiRect) -> bool {
    let min_x = triangle[0].x.min(triangle[1].x).min(triangle[2].x);
    let max_x = triangle[0].x.max(triangle[1].x).max(triangle[2].x);
    let min_y = triangle[0].y.min(triangle[1].y).min(triangle[2].y);
    let max_y = triangle[0].y.max(triangle[1].y).max(triangle[2].y);
    max_x >= rect.x && min_x <= rect.right() && max_y >= rect.y && min_y <= rect.bottom()
}

fn clip_triangle_to_rect(triangle: [Vec2; 3], rect: UiRect) -> ([Vec2; 8], usize) {
    let mut a = [Vec2::ZERO; 8];
    let mut b = [Vec2::ZERO; 8];
    a[..3].copy_from_slice(&triangle);
    let mut len = clip_half_plane(&a[..3], &mut b, 0, rect.x, true);
    len = clip_half_plane(&b[..len], &mut a, 0, rect.right(), false);
    len = clip_half_plane(&a[..len], &mut b, 1, rect.y, true);
    len = clip_half_plane(&b[..len], &mut a, 1, rect.bottom(), false);
    (a, len)
}

fn clip_half_plane(
    input: &[Vec2],
    out: &mut [Vec2],
    axis: usize,
    boundary: f32,
    keep_greater: bool,
) -> usize {
    let count = input.len();
    if count == 0 {
        return 0;
    }
    let mut len = 0;
    for index in 0..count {
        let a = input[index];
        let b = input[(index + 1) % count];
        let da = signed_distance(a, axis, boundary, keep_greater);
        let db = signed_distance(b, axis, boundary, keep_greater);
        let a_inside = da >= -1.0e-5;
        let b_inside = db >= -1.0e-5;
        if a_inside != b_inside {
            let denom = da - db;
            let t = if denom.abs() > 1.0e-9 {
                (da / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            if len < out.len() {
                out[len] = a + (b - a) * t;
                len += 1;
            }
        }
        if b_inside && len < out.len() {
            out[len] = b;
            len += 1;
        }
    }
    len
}

fn signed_distance(point: Vec2, axis: usize, boundary: f32, keep_greater: bool) -> f32 {
    let value = if axis == 0 { point.x } else { point.y };
    if keep_greater {
        value - boundary
    } else {
        boundary - value
    }
}

// ---------------------------------------------------------------------------
// Static geometry authoring
// ---------------------------------------------------------------------------

/// Fit upright label slots to low-curvature visible spans.
///
/// This runs once per static rebuild (data revision, panel, zoom, view, LOD),
/// never per frame, and never walks a way that is outside the visible bounds.
fn build_label_candidates(
    data: &MinimapData,
    projection: MinimapProjection,
    panel: UiRect,
    visible: MinimapBounds,
    unit: f32,
) -> Vec<MinimapLabelCandidate> {
    let inset = 8.0 * unit;
    let clip = UiRect {
        x: panel.x + inset,
        y: panel.y + inset,
        w: (panel.w - inset * 2.0).max(1.0),
        h: (panel.h - inset * 2.0).max(1.0),
    };
    let mut out: Vec<MinimapLabelCandidate> = Vec::new();
    for (index, label) in data.labels.iter().enumerate() {
        if label.points.len() < 2 {
            continue;
        }
        let Some(bbox) = MinimapBounds::from_points(&label.points) else {
            continue;
        };
        if !bbox.intersects(visible) {
            continue;
        }
        let screen: Vec<Vec2> = label
            .points
            .iter()
            .map(|point| projection.project(*point))
            .collect();
        let mut run: Vec<Vec2> = Vec::new();
        for point in screen
            .iter()
            .copied()
            .chain(std::iter::once(Vec2::new(f32::NAN, f32::NAN)))
        {
            if point.is_finite() && rect_contains(clip, point) {
                run.push(point);
            } else {
                if let Some(slots) = label_slots(&run, index, label.priority, unit) {
                    out.extend(slots);
                }
                run.clear();
            }
        }
    }
    out.sort_by(|a, b| {
        a.rank
            .cmp(&b.rank)
            .then_with(|| b.span_px.total_cmp(&a.span_px))
    });
    out.truncate(96);
    out
}

/// Slots for one visible run: the longest straight span, plus a repeat only
/// when the run is long enough to keep the two labels apart.
fn label_slots(
    run: &[Vec2],
    label: usize,
    priority: MinimapLabelPriority,
    unit: f32,
) -> Option<Vec<MinimapLabelCandidate>> {
    if run.len() < 2 {
        return None;
    }
    let (length, chord) = run_length(run);
    let chord_len = chord.length();
    let min_span = LABEL_MIN_SPAN_PX * unit;
    if length < min_span || chord_len < min_span {
        return None;
    }
    // Low curvature: no interior point may sit far from the chord.
    let sagitta = run
        .iter()
        .map(|point| {
            let offset = *point - run[0];
            let t = (offset.dot(chord) / chord.length_squared().max(1.0e-6)).clamp(0.0, 1.0);
            (offset - chord * t).length()
        })
        .fold(0.0f32, f32::max);
    if sagitta / chord_len > LABEL_MAX_CURVATURE {
        return None;
    }
    let bearing = chord.y.atan2(chord.x);
    let mut slots = vec![MinimapLabelCandidate {
        label,
        anchor: point_at_fraction(run, 0.5),
        bearing,
        span_px: length,
        rank: priority.rank(),
    }];
    // A second label is only allowed on a separated span of the same run.
    if length > 240.0 * unit {
        let a = point_at_fraction(run, 0.28);
        let b = point_at_fraction(run, 0.72);
        if a.distance(b) > 140.0 * unit {
            slots.push(MinimapLabelCandidate {
                label,
                anchor: b,
                bearing,
                span_px: length * 0.44,
                rank: priority.rank(),
            });
        }
    }
    Some(slots)
}

fn run_length(points: &[Vec2]) -> (f32, Vec2) {
    let mut length = 0.0;
    for pair in points.windows(2) {
        length += pair[0].distance(pair[1]);
    }
    (length, *points.last().unwrap() - points[0])
}

fn point_at_fraction(points: &[Vec2], fraction: f32) -> Vec2 {
    let total = run_length(points).0;
    if total <= 1.0e-4 {
        return points[0];
    }
    let target = total * fraction.clamp(0.0, 1.0);
    let mut walked = 0.0;
    for pair in points.windows(2) {
        let segment = pair[1] - pair[0];
        let length = segment.length();
        if walked + length >= target && length > 1.0e-4 {
            let t = ((target - walked) / length).clamp(0.0, 1.0);
            return pair[0] + segment * t;
        }
        walked += length;
    }
    *points.last().unwrap()
}

fn add_polyline(
    out: &mut Vec<CachedTriangle>,
    points: &[Vec2],
    projection: MinimapProjection,
    width: f32,
    color: [f32; 4],
) {
    add_polyline_lod(out, points, projection, width, color, true);
}

/// Polyline with optional joints. At overview scale every segment is shorter
/// than a pixel, so the joint squares are invisible and only cost vertices;
/// dropping them lets a 2.3 km wall and its streets fit the budget.
fn add_polyline_lod(
    out: &mut Vec<CachedTriangle>,
    points: &[Vec2],
    projection: MinimapProjection,
    width: f32,
    color: [f32; 4],
    joints: bool,
) {
    if points.len() < 2 || width <= 0.0 || color[3] <= 0.0 {
        return;
    }
    let screen: Vec<Vec2> = points
        .iter()
        .map(|point| projection.project(*point))
        .collect();
    for window in screen.windows(2) {
        add_segment(out, window[0], window[1], width, color);
    }
    if joints {
        // Square joints hide the wedge gaps between consecutive segments.
        for point in screen.iter().skip(1).take(screen.len().saturating_sub(2)) {
            add_square(out, *point, width * 0.5, color);
        }
    }
}

/// Dashed pedestrian path. Dashes are measured in screen pixels so the pattern
/// reads at radar scale and at the centered map's district scale.
fn add_dashed_polyline(
    out: &mut Vec<CachedTriangle>,
    points: &[Vec2],
    projection: MinimapProjection,
    width: f32,
    color: [f32; 4],
    dash: f32,
    gap: f32,
) {
    if points.len() < 2 || width <= 0.0 || color[3] <= 0.0 {
        return;
    }
    let screen: Vec<Vec2> = points
        .iter()
        .map(|point| projection.project(*point))
        .collect();
    let dash = dash.max(0.5);
    let gap = gap.max(0.5);
    let period = dash + gap;
    let mut travelled = 0.0f32;
    for window in screen.windows(2) {
        let (a, b) = (window[0], window[1]);
        let segment = b - a;
        let length = segment.length();
        if !length.is_finite() || length <= 1.0e-4 {
            continue;
        }
        let dir = segment / length;
        let mut cursor = 0.0;
        while cursor < length {
            let phase = (travelled + cursor) % period;
            let run = if phase < dash {
                (dash - phase).min(length - cursor)
            } else {
                (period - phase).min(length - cursor)
            };
            if phase < dash {
                let start = a + dir * cursor;
                let end = a + dir * (cursor + run);
                add_segment(out, start, end, width, color);
            }
            cursor += run.max(0.01);
        }
        travelled += length;
    }
}

fn add_polygon_outline(
    out: &mut Vec<CachedTriangle>,
    points: &[Vec2],
    projection: MinimapProjection,
    width: f32,
    color: [f32; 4],
) {
    let screen: Vec<Vec2> = points
        .iter()
        .map(|point| projection.project(*point))
        .collect();
    for index in 0..screen.len() {
        add_segment(
            out,
            screen[index],
            screen[(index + 1) % screen.len()],
            width,
            color,
        );
        add_square(out, screen[index], width * 0.5, color);
    }
}

/// One axis-aligned quad covering a world-space envelope. Used for the
/// district-scale block silhouette.
fn add_bbox_fill(
    out: &mut Vec<CachedTriangle>,
    bounds: MinimapBounds,
    projection: MinimapProjection,
    color: [f32; 4],
) {
    if color[3] <= 0.0 {
        return;
    }
    let min = projection.project(bounds.min);
    let max = projection.project(bounds.max);
    add_quad(
        out,
        [min, Vec2::new(max.x, min.y), max, Vec2::new(min.x, max.y)],
        color,
    );
}

fn add_polygon_fill(
    out: &mut Vec<CachedTriangle>,
    points: &[Vec2],
    projection: MinimapProjection,
    color: [f32; 4],
) {
    if points.len() < 3 || color[3] <= 0.0 {
        return;
    }
    let screen: Vec<Vec2> = points
        .iter()
        .map(|point| projection.project(*point))
        .collect();
    for triangle in triangulate_polygon(&screen) {
        add_triangle(out, triangle, color);
    }
}

fn add_segment(out: &mut Vec<CachedTriangle>, a: Vec2, b: Vec2, width: f32, color: [f32; 4]) {
    let delta = b - a;
    let length = delta.length();
    if length < 1.0e-5 || width <= 0.0 {
        return;
    }
    let normal = Vec2::new(-delta.y, delta.x) / length * (width * 0.5);
    add_quad(out, [a + normal, b + normal, b - normal, a - normal], color);
}

fn add_square(out: &mut Vec<CachedTriangle>, center: Vec2, radius: f32, color: [f32; 4]) {
    if radius <= 0.0 {
        return;
    }
    add_quad(
        out,
        [
            center + Vec2::new(-radius, -radius),
            center + Vec2::new(radius, -radius),
            center + Vec2::new(radius, radius),
            center + Vec2::new(-radius, radius),
        ],
        color,
    );
}

fn add_quad(out: &mut Vec<CachedTriangle>, points: [Vec2; 4], color: [f32; 4]) {
    add_triangle(out, [points[0], points[1], points[2]], color);
    add_triangle(out, [points[0], points[2], points[3]], color);
}

fn add_triangle(out: &mut Vec<CachedTriangle>, points: [Vec2; 3], color: [f32; 4]) {
    if !points.iter().all(|point| point.is_finite()) {
        return;
    }
    let area = (points[1] - points[0]).perp_dot(points[2] - points[0]);
    if area.abs() < 1.0e-6 {
        return;
    }
    out.push(CachedTriangle { points, color });
}

/// Ear-clipping triangulation for simple polygons (convex or concave).
fn triangulate_polygon(points: &[Vec2]) -> Vec<[Vec2; 3]> {
    let mut polygon: Vec<Vec2> = points
        .iter()
        .copied()
        .filter(|point| point.is_finite())
        .collect();
    polygon.dedup_by(|a, b| (*a - *b).length_squared() < 1.0e-8);
    if polygon.len() > 1 && (polygon[0] - polygon[polygon.len() - 1]).length_squared() < 1.0e-8 {
        polygon.pop();
    }
    if polygon.len() < 3 {
        return Vec::new();
    }
    if signed_area(&polygon) < 0.0 {
        polygon.reverse();
    }

    let mut indices: Vec<usize> = (0..polygon.len()).collect();
    let mut triangles = Vec::new();
    let mut guard = 0usize;
    let max_guard = polygon.len() * polygon.len();
    while indices.len() > 3 && guard < max_guard {
        guard += 1;
        let mut clipped = false;
        for index in 0..indices.len() {
            let previous = indices[(index + indices.len() - 1) % indices.len()];
            let current = indices[index];
            let next = indices[(index + 1) % indices.len()];
            let a = polygon[previous];
            let b = polygon[current];
            let c = polygon[next];
            if (b - a).perp_dot(c - b) <= 1.0e-6 {
                continue;
            }
            let contains_other = indices.iter().any(|other| {
                *other != previous
                    && *other != current
                    && *other != next
                    && point_in_triangle(polygon[*other], a, b, c)
            });
            if contains_other {
                continue;
            }
            triangles.push([a, b, c]);
            indices.remove(index);
            clipped = true;
            break;
        }
        if !clipped {
            break;
        }
    }
    if indices.len() == 3 {
        triangles.push([
            polygon[indices[0]],
            polygon[indices[1]],
            polygon[indices[2]],
        ]);
    }
    if triangles.is_empty() && polygon.len() >= 3 {
        for index in 1..polygon.len() - 1 {
            triangles.push([polygon[0], polygon[index], polygon[index + 1]]);
        }
    }
    triangles
}

fn signed_area(points: &[Vec2]) -> f32 {
    let mut area = 0.0;
    for index in 0..points.len() {
        let a = points[index];
        let b = points[(index + 1) % points.len()];
        area += a.perp_dot(b);
    }
    area * 0.5
}

fn point_in_triangle(point: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let ab = (b - a).perp_dot(point - a);
    let bc = (c - b).perp_dot(point - b);
    let ca = (a - c).perp_dot(point - c);
    ab >= -1.0e-6 && bc >= -1.0e-6 && ca >= -1.0e-6
}

// ---------------------------------------------------------------------------
// Icon glyphs
// ---------------------------------------------------------------------------

fn push_square(sink: &mut VertexSink<'_>, center: Vec2, radius: f32, color: [f32; 4]) {
    if radius <= 0.0 {
        return;
    }
    let points = [
        center + Vec2::new(-radius, -radius),
        center + Vec2::new(radius, -radius),
        center + Vec2::new(radius, radius),
        center + Vec2::new(-radius, radius),
    ];
    sink.push_fan(&points, color);
}

fn push_diamond(sink: &mut VertexSink<'_>, center: Vec2, radius: f32, color: [f32; 4]) {
    if radius <= 0.0 {
        return;
    }
    let points = [
        center + Vec2::new(0.0, -radius),
        center + Vec2::new(radius, 0.0),
        center + Vec2::new(0.0, radius),
        center + Vec2::new(-radius, 0.0),
    ];
    sink.push_fan(&points, color);
}

fn push_arrow(sink: &mut VertexSink<'_>, center: Vec2, yaw: f32, radius: f32, color: [f32; 4]) {
    if radius <= 0.0 {
        return;
    }
    let direction = Vec2::new(yaw.cos(), yaw.sin());
    let perpendicular = Vec2::new(-direction.y, direction.x);
    let points = [
        center + direction * radius,
        center - direction * radius * 0.7 + perpendicular * radius * 0.7,
        center - direction * radius * 0.7 - perpendicular * radius * 0.7,
    ];
    sink.push_fan(&points, color);
}

fn push_vehicle(sink: &mut VertexSink<'_>, center: Vec2, yaw: f32, radius: f32, color: [f32; 4]) {
    if radius <= 0.0 {
        return;
    }
    let direction = Vec2::new(yaw.cos(), yaw.sin());
    let perpendicular = Vec2::new(-direction.y, direction.x);
    let front = center + direction * radius * 1.1;
    let back = center - direction * radius * 1.1;
    let side = perpendicular * radius * 0.55;
    let points = [front + side, front - side, back - side, back + side];
    sink.push_fan(&points, color);
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> UiLayout {
        UiLayout::new(1920, 1080, 1.0, None)
    }

    fn panel() -> UiRect {
        UiRect {
            x: 20.0,
            y: 30.0,
            w: 136.0,
            h: 136.0,
        }
    }

    fn road_data() -> MinimapData {
        MinimapData {
            revision: 1,
            roads: vec![
                MinimapRoad {
                    points: vec![
                        Vec2::new(-1000.0, 0.0),
                        Vec2::new(0.0, 0.0),
                        Vec2::new(1000.0, 0.0),
                    ],
                    class: MinimapRoadClass::Arterial,
                    width_m: 18.0,
                },
                MinimapRoad {
                    points: vec![Vec2::new(0.0, -1000.0), Vec2::new(0.0, 1000.0)],
                    class: MinimapRoadClass::UrbanMain,
                    width_m: 16.0,
                },
            ],
            lanes: vec![MinimapLane {
                points: vec![Vec2::new(-1000.0, 3.0), Vec2::new(1000.0, 3.0)],
                width_m: 3.5,
            }],
            buildings: vec![MinimapBuilding {
                footprint: vec![
                    Vec2::new(-40.0, -40.0),
                    Vec2::new(40.0, -40.0),
                    Vec2::new(40.0, 40.0),
                    Vec2::new(-40.0, 40.0),
                ],
                height_m: 120.0,
            }],
            districts: vec![MinimapDistrict {
                name: "Central".into(),
                polygon: vec![
                    Vec2::new(-200.0, -200.0),
                    Vec2::new(200.0, -200.0),
                    Vec2::new(200.0, 200.0),
                    Vec2::new(-200.0, 200.0),
                ],
                tint: [0.1, 0.3, 0.35, 0.15],
            }],
            markers: vec![MinimapMarker {
                pos: Vec2::new(0.0, 0.0),
                kind: MinimapMarkerKind::Extraction,
            }],
            ..MinimapData::default()
        }
    }

    #[test]
    fn projection_is_north_up_and_centered() {
        let panel = UiRect {
            x: 10.0,
            y: 20.0,
            w: 100.0,
            h: 100.0,
        };
        let bounds = MinimapBounds::new(Vec2::splat(-500.0), Vec2::splat(500.0));
        let projection = MinimapProjection::fit(panel, bounds);
        assert!((projection.scale - 0.1).abs() < 1.0e-4);
        assert!((projection.project(Vec2::ZERO) - Vec2::new(60.0, 70.0)).length() < 1.0e-4);
        // East is screen-right.
        assert!(
            (projection.project(Vec2::new(100.0, 0.0)) - Vec2::new(70.0, 70.0)).length() < 1.0e-4
        );
        // South is screen-down, so north (-Z) is screen-up.
        assert!(
            (projection.project(Vec2::new(0.0, 100.0)) - Vec2::new(60.0, 80.0)).length() < 1.0e-4
        );
        assert!(
            (projection.project(Vec2::new(0.0, -100.0)) - Vec2::new(60.0, 60.0)).length() < 1.0e-4
        );
        let round_trip = projection.unproject(projection.project(Vec2::new(37.0, -81.0)));
        assert!((round_trip - Vec2::new(37.0, -81.0)).length() < 1.0e-3);
    }

    #[test]
    fn follow_projection_centers_the_player_and_applies_ui_scale() {
        let hd = layout();
        let panel = panel();
        let style = MinimapStyle {
            zoom: 1.0,
            ..MinimapStyle::default()
        };
        let pose = MinimapPose {
            position: Vec2::new(100.0, 200.0),
            yaw: 0.0,
        };
        let visible =
            MinimapRenderer::visible_bounds(&style, pose, MinimapView::Follow, hd.unit, panel);
        let projection = MinimapRenderer::projection_for(
            &style,
            pose,
            MinimapView::Follow,
            hd.unit,
            panel,
            visible,
        );
        let center = Vec2::new(panel.x + panel.w * 0.5, panel.y + panel.h * 0.5);
        assert!((projection.project(pose.position) - center).length() < 1.0e-4);
        assert!(
            (projection.project(pose.position + Vec2::new(10.0, 0.0))
                - (center + Vec2::new(10.0, 0.0)))
            .length()
                < 1.0e-4
        );

        // A 4K layout has unit 2.0, so the same world offset is twice the pixels.
        let uhd = UiLayout::new(3840, 2160, 1.0, None);
        let uhd_panel = UiRect {
            x: 0.0,
            y: 0.0,
            w: 272.0,
            h: 272.0,
        };
        let uhd_visible =
            MinimapRenderer::visible_bounds(&style, pose, MinimapView::Follow, uhd.unit, uhd_panel);
        let uhd_projection = MinimapRenderer::projection_for(
            &style,
            pose,
            MinimapView::Follow,
            uhd.unit,
            uhd_panel,
            uhd_visible,
        );
        let uhd_center = Vec2::new(136.0, 136.0);
        assert!(
            (uhd_projection.project(pose.position + Vec2::new(10.0, 0.0))
                - (uhd_center + Vec2::new(20.0, 0.0)))
            .length()
                < 1.0e-4
        );
    }

    #[test]
    fn off_map_objectives_clamp_to_the_panel_edge() {
        let panel = UiRect {
            x: 10.0,
            y: 20.0,
            w: 100.0,
            h: 100.0,
        };
        let bounds = MinimapBounds::new(Vec2::splat(-100.0), Vec2::splat(100.0));
        let projection = MinimapProjection::fit(panel, bounds);
        let (inside, clamped) = projection.clamp_to_panel(Vec2::ZERO, 5.0);
        assert!(!clamped);
        assert!((inside - Vec2::new(60.0, 70.0)).length() < 1.0e-4);

        let (edge, clamped) = projection.clamp_to_panel(Vec2::new(1000.0, 0.0), 5.0);
        assert!(clamped);
        assert!((edge.x - (panel.right() - 5.0)).abs() < 1.0e-4);
        assert!((edge.y - 70.0).abs() < 1.0e-4);

        let (corner, clamped) = projection.clamp_to_panel(Vec2::new(1000.0, 1000.0), 5.0);
        assert!(clamped);
        assert!((corner.x - (panel.right() - 5.0)).abs() < 1.0e-4);
        assert!((corner.y - (panel.bottom() - 5.0)).abs() < 1.0e-4);
    }

    #[test]
    fn static_cache_is_reused_while_the_player_pans_inside_the_margin() {
        let mut renderer = MinimapRenderer::new(MinimapStyle {
            zoom: 0.5,
            ..MinimapStyle::default()
        });
        let data = road_data();
        let layout = layout();
        let panel = panel();
        let mut out = Vec::new();

        let first = renderer.draw(
            &data,
            MinimapPose {
                position: Vec2::ZERO,
                yaw: 0.0,
            },
            MinimapView::Follow,
            &[],
            &layout,
            panel,
            &mut out,
        );
        assert_eq!(first.static_builds, 1);
        assert!(first.static_rebuilt);
        assert!(first.static_vertices > 0);
        let static_start = first.chrome_vertices;
        let static_end = static_start + first.static_vertices;
        let static_first = out[static_start..static_end].to_vec();

        out.clear();
        let second = renderer.draw(
            &data,
            MinimapPose {
                position: Vec2::new(5.0, 0.0),
                yaw: 0.0,
            },
            MinimapView::Follow,
            &[],
            &layout,
            panel,
            &mut out,
        );
        assert_eq!(second.static_builds, 1);
        assert!(!second.static_rebuilt);
        let static_second = out[static_start..static_start + second.static_vertices].to_vec();
        assert_eq!(static_first.len(), static_second.len());
        assert!(
            (static_first[0].pos[0] - static_second[0].pos[0]).abs() > 0.5,
            "panning must translate the cached static layer"
        );

        out.clear();
        let moved = renderer.draw(
            &data,
            MinimapPose {
                position: Vec2::new(5000.0, 0.0),
                yaw: 0.0,
            },
            MinimapView::Follow,
            &[],
            &layout,
            panel,
            &mut out,
        );
        assert_eq!(moved.static_builds, 2);
        assert!(moved.static_rebuilt);
    }

    #[test]
    fn fixed_view_static_layer_ignores_player_movement() {
        let mut renderer = MinimapRenderer::default();
        let data = road_data();
        let layout = layout();
        let panel = panel();
        let bounds = MinimapBounds::new(Vec2::splat(-500.0), Vec2::splat(500.0));
        let mut out = Vec::new();

        let first = renderer.draw(
            &data,
            MinimapPose {
                position: Vec2::new(-100.0, 20.0),
                yaw: 0.0,
            },
            MinimapView::Fixed(bounds),
            &[],
            &layout,
            panel,
            &mut out,
        );
        out.clear();
        let second = renderer.draw(
            &data,
            MinimapPose {
                position: Vec2::new(300.0, -200.0),
                yaw: 1.0,
            },
            MinimapView::Fixed(bounds),
            &[],
            &layout,
            panel,
            &mut out,
        );
        assert_eq!(first.static_builds, second.static_builds);
        assert!(!second.static_rebuilt);
        assert_eq!(first.total_vertices, second.total_vertices);
    }

    #[test]
    fn only_icons_change_between_frames() {
        let mut renderer = MinimapRenderer::new(MinimapStyle {
            zoom: 0.5,
            ..MinimapStyle::default()
        });
        let data = road_data();
        let layout = layout();
        let panel = panel();
        let mut out = Vec::new();
        let pose = MinimapPose {
            position: Vec2::ZERO,
            yaw: 0.0,
        };
        let icons_a = [MinimapIcon {
            kind: MinimapIconKind::Police,
            pos: Vec2::new(20.0, 10.0),
            yaw: 0.0,
        }];
        let icons_b = [MinimapIcon {
            kind: MinimapIconKind::Police,
            pos: Vec2::new(-30.0, 40.0),
            yaw: 0.5,
        }];

        let a = renderer.draw(
            &data,
            pose,
            MinimapView::Follow,
            &icons_a,
            &layout,
            panel,
            &mut out,
        );
        let static_a = out[a.chrome_vertices..a.chrome_vertices + a.static_vertices].to_vec();
        out.clear();
        let b = renderer.draw(
            &data,
            pose,
            MinimapView::Follow,
            &icons_b,
            &layout,
            panel,
            &mut out,
        );
        let static_b = out[b.chrome_vertices..b.chrome_vertices + b.static_vertices].to_vec();
        assert_eq!(a.static_builds, b.static_builds);
        assert!(!b.static_rebuilt);
        assert_eq!(static_a.len(), static_b.len());
        for (left, right) in static_a.iter().zip(static_b.iter()) {
            assert_eq!(left.pos, right.pos);
            assert_eq!(left.uv, right.uv);
            assert_eq!(left.color, right.color);
        }
        assert!(a.icon_vertices > 0);
        assert_eq!(a.icon_vertices, b.icon_vertices);
    }

    #[test]
    fn vertex_budget_is_never_exceeded() {
        let mut data = MinimapData {
            revision: 7,
            ..MinimapData::default()
        };
        for index in 0..60 {
            let offset = index as f32 * 6.0 - 180.0;
            data.roads.push(MinimapRoad {
                points: vec![Vec2::new(-600.0, offset), Vec2::new(600.0, offset)],
                class: MinimapRoadClass::SideStreet,
                width_m: 10.0,
            });
            data.roads.push(MinimapRoad {
                points: vec![Vec2::new(offset, -600.0), Vec2::new(offset, 600.0)],
                class: MinimapRoadClass::SideStreet,
                width_m: 10.0,
            });
        }
        for index in 0..30 {
            let x = index as f32 * 20.0 - 300.0;
            data.buildings.push(MinimapBuilding {
                footprint: vec![
                    Vec2::new(x, -50.0),
                    Vec2::new(x + 12.0, -50.0),
                    Vec2::new(x + 12.0, 50.0),
                    Vec2::new(x, 50.0),
                ],
                height_m: 40.0,
            });
        }
        let mut renderer = MinimapRenderer::new(MinimapStyle {
            zoom: 0.5,
            ..MinimapStyle::default()
        })
        .with_budget(600);
        let mut out = Vec::new();
        let stats = renderer.draw(
            &data,
            MinimapPose::default(),
            MinimapView::Follow,
            &[MinimapIcon {
                kind: MinimapIconKind::Objective,
                pos: Vec2::new(5000.0, 5000.0),
                yaw: 0.0,
            }],
            &layout(),
            panel(),
            &mut out,
        );
        assert!(
            stats.total_vertices <= 600,
            "budget exceeded: {}",
            stats.total_vertices
        );
        assert!(stats.budget_hit);
        assert!(stats.cached_triangles > 0);
    }

    #[test]
    fn objective_icon_clamps_and_police_is_culled() {
        let mut renderer = MinimapRenderer::default();
        let data = MinimapData {
            revision: 1,
            markers: vec![MinimapMarker {
                pos: Vec2::new(10_000.0, 10_000.0),
                kind: MinimapMarkerKind::Extraction,
            }],
            ..MinimapData::default()
        };
        let bounds = MinimapBounds::new(Vec2::splat(-100.0), Vec2::splat(100.0));
        let mut out = Vec::new();
        let stats = renderer.draw(
            &data,
            MinimapPose::default(),
            MinimapView::Fixed(bounds),
            &[
                MinimapIcon {
                    kind: MinimapIconKind::Objective,
                    pos: Vec2::new(10_000.0, 0.0),
                    yaw: 0.0,
                },
                MinimapIcon {
                    kind: MinimapIconKind::Police,
                    pos: Vec2::new(10_000.0, 0.0),
                    yaw: 0.0,
                },
            ],
            &layout(),
            panel(),
            &mut out,
        );
        assert_eq!(stats.clamped_icons, 2);
        assert_eq!(stats.culled_icons, 1);
        assert!(stats.icon_vertices > 0);
    }

    #[test]
    fn data_bounds_cover_every_primitive() {
        let data = road_data();
        let bounds = data.bounds().expect("fixture has geometry");
        assert!(bounds.contains(Vec2::new(-1000.0, 0.0)));
        assert!(bounds.contains(Vec2::new(1000.0, 1000.0)));
        assert!(bounds.contains(Vec2::new(200.0, 200.0)));
        assert_eq!(bounds.min, Vec2::splat(-1000.0));
        assert_eq!(bounds.max, Vec2::splat(1000.0));
    }

    #[test]
    fn concave_building_footprint_triangulates() {
        let polygon = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(10.0, 10.0),
            Vec2::new(4.0, 4.0),
            Vec2::new(0.0, 10.0),
        ];
        let triangles = triangulate_polygon(&polygon);
        assert!(!triangles.is_empty());
        let area: f32 = triangles
            .iter()
            .map(|triangle| {
                (triangle[1] - triangle[0])
                    .perp_dot(triangle[2] - triangle[0])
                    .abs()
                    * 0.5
            })
            .sum();
        assert!((area - 70.0).abs() < 0.01, "area {area} does not match 70");
    }

    fn road(points: &[(f32, f32)], class: MinimapRoadClass, width_m: f32) -> MinimapRoad {
        MinimapRoad {
            points: points.iter().map(|(x, z)| Vec2::new(*x, *z)).collect(),
            class,
            width_m,
        }
    }

    #[test]
    fn label_candidates_are_cached_and_only_repeat_on_separated_spans() {
        let data = MinimapData {
            revision: 3,
            roads: vec![road(
                &[(-90.0, 0.0), (90.0, 0.0)],
                MinimapRoadClass::Arterial,
                16.0,
            )],
            labels: vec![MinimapLabel {
                zh: "民族路".into(),
                en: Some("Minzu Rd".into()),
                points: vec![Vec2::new(-90.0, 0.0), Vec2::new(90.0, 0.0)],
                y_m: 0.0,
                level: 0,
                width_m: 10.0,
                priority: MinimapLabelPriority::Arterial,
                walk_only: false,
            }],
            ..MinimapData::default()
        };
        let mut renderer = MinimapRenderer::new(MinimapStyle::default());
        let mut out = Vec::new();
        let stats = renderer.draw(
            &data,
            MinimapPose::default(),
            MinimapView::Follow,
            &[],
            &layout(),
            panel(),
            &mut out,
        );
        assert!(stats.label_candidates >= 1);
        let builds = renderer.static_builds();
        assert_eq!(builds, 1, "labels scanned every way twice");
        let before = renderer.label_candidates()[0].anchor;
        renderer.draw(
            &data,
            MinimapPose {
                position: Vec2::new(4.0, 0.0),
                ..MinimapPose::default()
            },
            MinimapView::Follow,
            &[],
            &layout(),
            panel(),
            &mut out,
        );
        assert_eq!(renderer.static_builds(), builds, "label cache was rebuilt");
        let after = renderer.label_candidates()[0].anchor;
        assert!((before.x - after.x).abs() > 0.5, "pan ignored labels");

        // A very long run may repeat, but only on a separated span.
        let long = MinimapData {
            revision: 4,
            labels: vec![MinimapLabel {
                zh: "长街".into(),
                en: None,
                points: vec![Vec2::new(-120.0, 0.0), Vec2::new(120.0, 0.0)],
                y_m: 0.0,
                level: 0,
                width_m: 8.0,
                priority: MinimapLabelPriority::Collector,
                walk_only: false,
            }],
            ..MinimapData::default()
        };
        renderer.draw(
            &long,
            MinimapPose::default(),
            MinimapView::Follow,
            &[],
            &layout(),
            panel(),
            &mut out,
        );
        let candidates: Vec<_> = renderer
            .label_candidates()
            .iter()
            .filter(|candidate| candidate.label == 0)
            .collect();
        if candidates.len() > 1 {
            assert!(
                candidates[0].anchor.distance(candidates[1].anchor)
                    > LABEL_MIN_SPAN_PX * layout().unit * 2.0,
                "repeat labels were not separated"
            );
        }
    }

    #[test]
    fn label_candidates_fit_upright_low_curvature_spans() {
        let data = MinimapData {
            revision: 2,
            roads: vec![road(
                &[(-80.0, 0.0), (80.0, 0.0)],
                MinimapRoadClass::Arterial,
                16.0,
            )],
            labels: vec![
                MinimapLabel {
                    zh: "民族路".into(),
                    en: Some("Minzu Rd".into()),
                    points: vec![Vec2::new(-70.0, 0.0), Vec2::new(70.0, 0.0)],
                    y_m: 0.0,
                    level: 0,
                    width_m: 10.0,
                    priority: MinimapLabelPriority::Arterial,
                    walk_only: false,
                },
                MinimapLabel {
                    zh: "弯道".into(),
                    en: None,
                    points: vec![
                        Vec2::new(-70.0, 30.0),
                        Vec2::new(0.0, 90.0),
                        Vec2::new(70.0, 30.0),
                    ],
                    y_m: 0.0,
                    level: 0,
                    width_m: 8.0,
                    priority: MinimapLabelPriority::Collector,
                    walk_only: false,
                },
            ],
            ..MinimapData::default()
        };
        let mut renderer = MinimapRenderer::new(MinimapStyle::default());
        let mut out = Vec::new();
        renderer.draw(
            &data,
            MinimapPose::default(),
            MinimapView::Follow,
            &[],
            &layout(),
            panel(),
            &mut out,
        );
        let straight = renderer
            .label_candidates()
            .iter()
            .find(|candidate| candidate.label == 0)
            .expect("straight arterial has a label slot");
        assert!(
            straight.bearing.abs() < 0.05
                || (straight.bearing.abs() - std::f32::consts::PI).abs() < 0.05,
            "label was not fitted along the straight span: {}",
            straight.bearing
        );
        let p = panel();
        assert!(
            straight.anchor.x >= p.x
                && straight.anchor.y >= p.y
                && straight.anchor.x <= p.right()
                && straight.anchor.y <= p.bottom()
        );
        assert!(
            renderer
                .label_candidates()
                .iter()
                .all(|candidate| candidate.label != 1),
            "the high-curvature span must not carry a label"
        );
    }

    #[test]
    fn street_tracker_keeps_the_old_name_across_a_short_gap() {
        let data = MinimapData {
            revision: 1,
            labels: vec![MinimapLabel {
                zh: "民族路".into(),
                en: Some("Minzu Rd".into()),
                points: vec![Vec2::new(-50.0, 0.0), Vec2::new(50.0, 0.0)],
                y_m: 0.0,
                level: 0,
                width_m: 10.0,
                priority: MinimapLabelPriority::Arterial,
                walk_only: false,
            }],
            ..MinimapData::default()
        };
        let mut tracker = MinimapStreetTracker::default();
        assert_eq!(
            tracker.update(&data, Vec2::new(0.0, 0.0), 0.0, 0.0),
            Some(0)
        );
        assert_eq!(
            tracker.update(&data, Vec2::new(0.0, 40.0), 0.0, 0.2),
            Some(0)
        );
        assert_eq!(tracker.update(&data, Vec2::new(0.0, 40.0), 0.0, 0.7), None);
    }

    fn expanded_data() -> MinimapData {
        MinimapData {
            revision: 9,
            roads: vec![
                road(
                    &[(-900.0, 0.0), (900.0, 0.0)],
                    MinimapRoadClass::Arterial,
                    18.0,
                ),
                road(
                    &[(-900.0, 400.0), (900.0, 400.0)],
                    MinimapRoadClass::SideStreet,
                    11.0,
                ),
            ],
            buildings: vec![MinimapBuilding {
                footprint: vec![
                    Vec2::new(-50.0, -50.0),
                    Vec2::new(50.0, -50.0),
                    Vec2::new(50.0, 50.0),
                    Vec2::new(-50.0, 50.0),
                ],
                height_m: 80.0,
            }],
            blocks: vec![MinimapBlock {
                polygon: vec![
                    Vec2::new(-200.0, -200.0),
                    Vec2::new(200.0, -200.0),
                    Vec2::new(200.0, 200.0),
                    Vec2::new(-200.0, 200.0),
                ],
            }],
            water: vec![MinimapWater {
                polygon: vec![
                    Vec2::new(-1200.0, -600.0),
                    Vec2::new(1200.0, -600.0),
                    Vec2::new(1200.0, -200.0),
                    Vec2::new(-1200.0, -200.0),
                ],
            }],
            wall: vec![MinimapWall {
                points: vec![
                    Vec2::new(-300.0, -300.0),
                    Vec2::new(300.0, -300.0),
                    Vec2::new(300.0, 300.0),
                    Vec2::new(-300.0, 300.0),
                    Vec2::new(-300.0, -300.0),
                ],
                width_m: 3.0,
            }],
            gates: vec![
                MinimapGate {
                    name: "CHAOTIANMEN".into(),
                    pos: Vec2::new(760.0, -600.0),
                    open: true,
                },
                MinimapGate {
                    name: "DONGSHUIMEN".into(),
                    pos: Vec2::new(800.0, 0.0),
                    open: true,
                },
                MinimapGate {
                    name: "TAIPINGMEN".into(),
                    pos: Vec2::new(800.0, 200.0),
                    open: true,
                },
                MinimapGate {
                    name: "CUIWEIMEN".into(),
                    pos: Vec2::new(795.0, 10.0),
                    open: false,
                },
                MinimapGate {
                    name: "RENHEMEN".into(),
                    pos: Vec2::new(792.0, 20.0),
                    open: false,
                },
                MinimapGate {
                    name: "JINTANGMEN".into(),
                    pos: Vec2::new(-800.0, 590.0),
                    open: false,
                },
                MinimapGate {
                    name: "TONGYUANMEN".into(),
                    pos: Vec2::new(-800.0, -590.0),
                    open: true,
                },
            ],
            ..MinimapData::default()
        }
    }

    #[test]
    fn every_icon_kind_has_a_distinct_index_and_gates_clamp() {
        let kinds = [
            MinimapIconKind::Player,
            MinimapIconKind::Police,
            MinimapIconKind::Objective,
            MinimapIconKind::Extraction,
            MinimapIconKind::Fixer,
            MinimapIconKind::Vehicle,
            MinimapIconKind::GateOpen,
            MinimapIconKind::GateClosed,
        ];
        assert_eq!(kinds.len(), MinimapIconKind::COUNT);
        let mut seen = std::collections::BTreeSet::new();
        for kind in kinds {
            assert!(kind.index() < MinimapIconKind::COUNT);
            assert!(seen.insert(kind.index()), "{kind:?} shares an index");
        }
        assert!(MinimapIconKind::GateOpen.clamps_to_edge());
        assert!(MinimapIconKind::GateClosed.clamps_to_edge());
    }

    #[test]
    fn wall_ribbon_never_draws_thinner_than_two_pixels() {
        let style = MinimapStyle::default();
        let wall = MinimapWall {
            points: vec![Vec2::new(0.0, 0.0), Vec2::new(100.0, 0.0)],
            width_m: 3.0,
        };
        // Follow scale: 3 m is 1.65 px, so the minimum takes over.
        let follow = wall_width_px(&wall, 0.55, &style, 1.0);
        assert!(follow >= 2.0, "follow wall width {follow}");
        // Full-city overview scale: 3 m is 0.18 px.
        let overview = wall_width_px(&wall, 0.059, &style, 1.0);
        assert!(overview >= 2.0, "overview wall width {overview}");
        // A 4K layout scales the pixel floor with the UI unit.
        let uhd = wall_width_px(&wall, 0.059, &style, 2.0);
        assert!(uhd >= 4.0, "4K wall width {uhd}");
        // A wide authored wall keeps its world width at follow scale.
        let wide = MinimapWall {
            points: wall.points.clone(),
            width_m: 30.0,
        };
        assert!((wall_width_px(&wide, 1.0, &style, 1.0) - 30.0).abs() < 1.0e-4);
    }

    #[test]
    fn lod_selection_follows_the_projected_scale() {
        assert_eq!(MinimapLod::for_scale(0.55), MinimapLod::Follow);
        assert_eq!(MinimapLod::for_scale(0.12), MinimapLod::District);
        assert_eq!(MinimapLod::for_scale(0.059), MinimapLod::Overview);
        assert_eq!(MinimapLod::for_scale(f32::NAN), MinimapLod::Overview);
        assert!(MinimapLod::Follow.keeps_road_class(MinimapRoadClass::Alley));
        assert!(!MinimapLod::District.keeps_road_class(MinimapRoadClass::Alley));
        assert!(MinimapLod::District.keeps_road_class(MinimapRoadClass::UrbanMain));
        assert!(!MinimapLod::Overview.keeps_road_class(MinimapRoadClass::UrbanMain));
        assert!(MinimapLod::Follow.draws_buildings());
        assert!(!MinimapLod::District.draws_buildings());
        assert!(MinimapLod::District.draws_blocks());
        assert!(!MinimapLod::Overview.draws_blocks());
    }

    #[test]
    fn district_lod_drops_side_streets_and_footprints_for_blocks() {
        let mut renderer = MinimapRenderer::default();
        let layout = layout();
        let panel = panel();
        let mut out = Vec::new();

        // A 1 km window on a 136 px panel is the district band. With an
        // arterial present, adding a side street must not add a triangle: the
        // side street is what the district LOD drops.
        let data = MinimapData {
            revision: 9,
            roads: expanded_data().roads,
            ..MinimapData::default()
        };
        let stats = renderer.draw(
            &data,
            MinimapPose::default(),
            MinimapView::Fixed(MinimapBounds::new(Vec2::splat(-500.0), Vec2::splat(500.0))),
            &[],
            &layout,
            panel,
            &mut out,
        );
        assert_eq!(stats.lod, MinimapLod::District);
        let with_side_street = stats.cached_triangles;

        let mut arterial_only = MinimapData {
            revision: 10,
            roads: expanded_data().roads,
            ..MinimapData::default()
        };
        arterial_only
            .roads
            .retain(|road| road.class == MinimapRoadClass::Arterial);
        out.clear();
        let stats = renderer.draw(
            &arterial_only,
            MinimapPose::default(),
            MinimapView::Fixed(MinimapBounds::new(Vec2::splat(-500.0), Vec2::splat(500.0))),
            &[],
            &layout,
            panel,
            &mut out,
        );
        assert!(stats.cached_triangles > 0);
        assert_eq!(stats.lod, MinimapLod::District);
        assert_eq!(
            stats.cached_triangles, with_side_street,
            "the district LOD kept a side street"
        );

        // Full-city window: only arterials, the wall and the gates survive.
        let mut city = MinimapData {
            revision: 11,
            roads: expanded_data().roads,
            ..MinimapData::default()
        };
        city.roads
            .retain(|road| road.class == MinimapRoadClass::Arterial);
        out.clear();
        let stats = renderer.draw(
            &city,
            MinimapPose::default(),
            MinimapView::Fixed(MinimapBounds::new(
                Vec2::splat(-1500.0),
                Vec2::splat(1500.0),
            )),
            &[],
            &layout,
            panel,
            &mut out,
        );
        assert_eq!(stats.lod, MinimapLod::Overview);
        assert!(stats.cached_triangles > 0, "wall and arterial must draw");
    }

    #[test]
    fn water_and_wall_layers_render_and_follow_the_lod() {
        let mut renderer = MinimapRenderer::default();
        let layout = layout();
        let panel = panel();
        let mut out = Vec::new();
        let bounds = MinimapBounds::new(Vec2::splat(-500.0), Vec2::splat(500.0));

        let water_only = MinimapData {
            revision: 11,
            water: expanded_data().water,
            ..MinimapData::default()
        };
        let stats = renderer.draw(
            &water_only,
            MinimapPose::default(),
            MinimapView::Fixed(bounds),
            &[],
            &layout,
            panel,
            &mut out,
        );
        assert!(stats.cached_triangles > 0, "water layer drew nothing");

        let wall_only = MinimapData {
            revision: 12,
            wall: expanded_data().wall,
            ..MinimapData::default()
        };
        out.clear();
        let stats = renderer.draw(
            &wall_only,
            MinimapPose::default(),
            MinimapView::Fixed(bounds),
            &[],
            &layout,
            panel,
            &mut out,
        );
        assert!(stats.cached_triangles > 0, "wall layer drew nothing");
    }

    #[test]
    fn overview_declutters_closed_gates_and_keeps_every_open_gate() {
        let decode = |name: &str| format!("cqoc:gate:{name}");
        let data = MinimapData {
            revision: 13,
            districts: vec![MinimapDistrict {
                name: "CITY".into(),
                polygon: vec![
                    Vec2::splat(-1000.0),
                    Vec2::new(1000.0, -1000.0),
                    Vec2::splat(1000.0),
                    Vec2::new(-1000.0, 1000.0),
                ],
                tint: [0.1, 0.1, 0.1, 0.3],
            }],
            gates: vec![
                ("chaotianmen", 1500.0, -600.0, true),
                ("dongshuimen", 1500.0, 0.0, true),
                ("taipingmen", 1500.0, 600.0, true),
                ("tongyuanmen", -1500.0, -600.0, true),
                ("cuiweimen", 1490.0, 10.0, false),
                ("renhemen", 1485.0, 20.0, false),
                ("jinzimen", 1495.0, 30.0, false),
                ("fenghuangmen", 1500.0, 40.0, false),
                ("jintangmen", -1490.0, 590.0, false),
                ("dingyuanmen", -1495.0, 600.0, false),
                ("xishuimen", -1500.0, 610.0, false),
            ]
            .into_iter()
            .map(|(name, x, z, open)| MinimapGate {
                name: decode(name),
                pos: Vec2::new(x, z),
                open,
            })
            .collect(),
            ..MinimapData::default()
        };
        let open = data.gates.iter().filter(|gate| gate.open).count();
        let closed = data.gates.len() - open;
        assert!(closed > 1);

        let mut renderer = MinimapRenderer::default();
        let mut out = Vec::new();
        let stats = renderer.draw(
            &data,
            MinimapPose::default(),
            MinimapView::Fixed(MinimapBounds::new(
                Vec2::splat(-1600.0),
                Vec2::splat(1600.0),
            )),
            &[],
            &layout(),
            panel(),
            &mut out,
        );
        assert_eq!(stats.lod, MinimapLod::Overview);
        assert_eq!(
            stats.gates_drawn + stats.gates_merged,
            data.gates.len(),
            "every gate is either drawn or merged"
        );
        assert!(stats.gates_merged > 0, "closed gates were not decluttered");
        assert!(
            stats.gates_drawn >= open,
            "an open gate was merged away: {} < {open}",
            stats.gates_drawn
        );
        // Every open gate is clamped (they sit outside the 1600 m window) and
        // must not be culled.
        assert_eq!(stats.culled_icons, 0);
    }

    #[test]
    fn overview_never_drops_the_whole_road_network() {
        // No arterial anywhere (the shipped Chongqing slice is alley-heavy):
        // the overview must step down instead of drawing a blank panel.
        let data = MinimapData {
            revision: 31,
            roads: vec![
                road(&[(-900.0, 0.0), (900.0, 0.0)], MinimapRoadClass::Alley, 5.0),
                road(
                    &[(-900.0, 100.0), (900.0, 100.0)],
                    MinimapRoadClass::SideStreet,
                    11.0,
                ),
            ],
            ..MinimapData::default()
        };
        let mut renderer = MinimapRenderer::default();
        let mut out = Vec::new();
        let stats = renderer.draw(
            &data,
            MinimapPose::default(),
            MinimapView::Fixed(MinimapBounds::new(
                Vec2::splat(-1500.0),
                Vec2::splat(1500.0),
            )),
            &[],
            &layout(),
            panel(),
            &mut out,
        );
        assert_eq!(stats.lod, MinimapLod::Overview);
        assert!(
            stats.cached_triangles > 0,
            "the overview dropped the only road network"
        );
    }

    #[test]
    fn vertex_budget_grows_with_the_document_up_to_the_ceiling() {
        // A small document keeps the shipped 4,096 floor.
        let small = road_data();
        let mut renderer = MinimapRenderer::default();
        let mut out = Vec::new();
        let stats = renderer.draw(
            &small,
            MinimapPose::default(),
            MinimapView::Follow,
            &[],
            &layout(),
            panel(),
            &mut out,
        );
        assert_eq!(stats.budget, MINIMAP_VERTEX_BUDGET);
        assert!(!stats.budget_hit);

        // A full-city document gets more room, bounded by the ceiling.
        let mut city = MinimapData {
            revision: 21,
            ..MinimapData::default()
        };
        for index in 0..120 {
            let offset = index as f32 * 20.0 - 1200.0;
            let points = (0..24)
                .map(|step| {
                    Vec2::new(
                        -1500.0 + step as f32 * 130.0,
                        offset + if step % 2 == 0 { 0.0 } else { 8.0 },
                    )
                })
                .collect();
            city.roads.push(MinimapRoad {
                points,
                class: MinimapRoadClass::Arterial,
                width_m: 18.0,
            });
        }
        out.clear();
        let stats = renderer.draw(
            &city,
            MinimapPose::default(),
            MinimapView::Fixed(MinimapBounds::new(
                Vec2::splat(-1600.0),
                Vec2::splat(1600.0),
            )),
            &[],
            &layout(),
            panel(),
            &mut out,
        );
        assert!(
            stats.budget > MINIMAP_VERTEX_BUDGET,
            "full-city budget did not scale: {}",
            stats.budget
        );
        assert!(stats.budget <= MAX_MINIMAP_VERTEX_BUDGET);
        assert!(stats.total_vertices <= stats.budget);

        // An explicitly capped renderer still clips (the HUD pool contract).
        let mut capped = MinimapRenderer::default().with_budget(600);
        out.clear();
        let stats = capped.draw(
            &city,
            MinimapPose::default(),
            MinimapView::Fixed(MinimapBounds::new(
                Vec2::splat(-1600.0),
                Vec2::splat(1600.0),
            )),
            &[],
            &layout(),
            panel(),
            &mut out,
        );
        assert!(stats.total_vertices <= 600);
        assert!(stats.budget_hit);
    }
}
