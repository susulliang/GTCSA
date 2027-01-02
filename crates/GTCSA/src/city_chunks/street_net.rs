//! Workstream D3: road ribbons fitted to revised street centrelines.
//!
//! A [`StreetSpec`] is a polyline in the XZ plane plus a road section: a
//! carriageway, a curb, a continuous footpath and a frontage bay on each side.
//! [`Street`] samples that polyline by **cumulative arc length**, so every
//! derived surface (carriageway, curb, walk, frontage bay, lane, parking bay,
//! collider) shares one station coordinate system.  That is what keeps tyres
//! and feet on the same grade:
//!
//! * [`Street::height_at_station`] is the single grade function;
//! * [`Street::surface_height`] answers the ground query for the street layer;
//! * [`Street::colliders`] emits stepped boxes whose **top face** is sampled
//!   from the same function, so a collider can never disagree with the query by
//!   more than [`COLLIDER_HEIGHT_EPS_M`];
//! * [`Street::build_meshes`] emits the visible road, curb, walk and bay with
//!   metre UVs (`u` carries accumulated distance, so a seam between two chunks
//!   never restarts the texture).
//!
//! Intersections are *trimmed*, not overlapped: the first and last
//! [`StreetSpec::trim_start_m`] / [`StreetSpec::trim_end_m`] metres belong to
//! the junction owner and are left out of the ribbon.  Bridges live on their own
//! [`StreetLayer`], so a deck over the road is a separate surface with its own
//! collider instead of a raised patch of road.

#![allow(dead_code)] // D3 surface API consumed by the compiler and B/E/H

use engine_render::mesh::{CpuMesh, Vertex};
use glam::{Quat, Vec2, Vec3};

use crate::city_chunks::archetypes::FacadeMaterial;
use crate::city_chunks::district_plan::FLYOVER_DECK_THICKNESS_M;

// v0.2.7 W2: the city-wide C2 sections.  `#[path]` keeps the module next to
// this file without a `mod.rs` edit; W0 owns the shared draw wiring.
#[path = "sections_city.rs"]
pub mod city;

/// Standard curb rise (metres).
pub const CURB_HEIGHT_M: f32 = 0.12;
/// Curb stone width (metres).
pub const CURB_WIDTH_M: f32 = 0.15;
/// Continuous footpath width required by the brief (metres).
pub const WALK_WIDTH_M: f32 = 2.4;
/// Narrowest footpath the route may ever pinch to (metres).
pub const MIN_WALK_WIDTH_M: f32 = 1.8;
/// Depth of the frontage-facing shop bay behind the walk (metres).
pub const FRONTAGE_BAY_M: f32 = 2.0;
/// Clearance kept between the footpath edge and a parcel frontage (metres).
pub const PARCEL_CLEARANCE_M: f32 = 0.5;
/// Smallest horizontal turn radius a 7 m vehicle may be asked to take.
pub const MIN_TURN_RADIUS_M: f32 = 12.0;
/// Ribbon tessellation step (metres).
pub const RIBBON_STEP_M: f32 = 2.0;
/// Wave-0 ground texture set bound to a legacy street ground family.
///
/// P0D/P0E ground overhaul: every street surface (carriageway, footway,
/// kerb and bridge deck) resolves to a set baked under
/// `assets/textures/ground/` (`tools/fixtures/ground_textures.json`), not the
/// old `hk_facades` ground reuse.  `CorrugatedRollShutter` is the bridge-deck
/// structure slot in this module, never a shop wall; it binds the same granite
/// family as `cq_roads::RoadMaterial::Structure`.
pub const fn ground_set_for(material: FacadeMaterial) -> Option<&'static str> {
    match material {
        FacadeMaterial::WetHkAsphalt => Some("asphalt_fine"),
        FacadeMaterial::SidewalkPavingBlocks => Some("granite_pavers_running_bond"),
        FacadeMaterial::GraniteRetainingWall | FacadeMaterial::CorrugatedRollShutter => {
            Some("curb_granite")
        }
        _ => None,
    }
}

/// Physical tile repeat of the Wave-0 ground set bound to `material`, metres.
///
/// Values are the `tile_metres` field of `tools/fixtures/ground_textures.json`:
/// `asphalt_fine` 2.4, `granite_pavers_running_bond` 2.4, `curb_granite` 2.0.
/// `None` for a wall family that has no ground set.
pub const fn ground_tile_m(material: FacadeMaterial) -> Option<f32> {
    match material {
        FacadeMaterial::WetHkAsphalt | FacadeMaterial::SidewalkPavingBlocks => Some(2.4),
        FacadeMaterial::GraniteRetainingWall | FacadeMaterial::CorrugatedRollShutter => Some(2.0),
        _ => None,
    }
}

/// Physical repeat of a street surface family, in metres.
///
/// v0.2.7 W1: street UVs read the same `metres_per_repeat_uv` the facades use,
/// so a stone is one size along the street, up the curb and on the deck.  The
/// previous single `STREET_UV_REPEAT_M = 4` was a second, independent guess and
/// made the footway disagree with the ground plate about how big a paver is.
///
/// v0.3.1 P0E: a ground family now repeats at its Wave-0 ground set's
/// `tile_metres` ([`ground_tile_m`]) so the mesh UVs line up with the texture
/// the renderer binds, instead of the retired facade-pack extent.
#[inline]
fn street_repeat(material: FacadeMaterial) -> Vec2 {
    match ground_tile_m(material) {
        Some(tile_m) => Vec2::splat(tile_m),
        None => material.metres_per_repeat_uv(),
    }
}
/// Collider step on a ramp: `0.5 m` at 1:12 stays inside the 3 cm tolerance.
pub const RAMP_STEP_M: f32 = 0.5;
/// Chaikin corner-cut passes applied to the authored centreline.
pub const CENTRELINE_FILLET_PASSES: usize = 2;
/// Largest accepted difference between a collider top and the ground query.
pub const COLLIDER_HEIGHT_EPS_M: f32 = 0.03;
/// Curb height left at a dropped crossing (metres).
pub const DROPPED_CURB_M: f32 = 0.02;

/// Which layered surface a query addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StreetLayer {
    /// Road, curb, walk and frontage bay at grade.
    Street,
    /// Elevated deck; overlaps [`StreetLayer::Street`] in plan view.
    Bridge,
}

impl StreetLayer {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Street => "street",
            Self::Bridge => "bridge",
        }
    }
}

/// Which footway sides a section carries.
///
/// `Left` is the `+normal` side of the authored direction, `Right` the
/// `-normal` side.  The legacy v0.2.4 corridor keeps `Both`, so adding the
/// selector never changes a shipped ribbon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalkSides {
    Both,
    Left,
    Right,
    None,
}

impl WalkSides {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Both => "both",
            Self::Left => "left",
            Self::Right => "right",
            Self::None => "none",
        }
    }

    /// True when a side sign (`+1` left, `-1` right) carries a footway.
    pub const fn has(self, side: f32) -> bool {
        match self {
            Self::Both => true,
            Self::Left => side > 0.0,
            Self::Right => side < 0.0,
            Self::None => false,
        }
    }
}

/// One grade key: the road height at a station.
#[derive(Clone, Copy, Debug)]
pub struct GradeKey {
    pub station_m: f32,
    pub height_m: f32,
}

/// A bridge deck over a street, positioned by station across the carriageway.
#[derive(Clone, Copy, Debug)]
pub struct BridgeSpec {
    pub id: &'static str,
    /// Street station the deck is centred on.
    pub station_m: f32,
    /// Deck top height above the street grade (metres).
    pub clearance_m: f32,
    /// Deck thickness (metres).
    pub thickness_m: f32,
    /// Deck width along the street (metres).
    pub width_m: f32,
    /// Deck span across the street (metres, centred on the centreline).
    pub span_m: f32,
    /// Pier lateral offsets from the centreline (metres); empty means a
    /// cantilevered deck that needs no pier.
    pub pier_offsets_m: &'static [f32],
}

/// Authored input for one street ribbon.
#[derive(Clone, Copy, Debug)]
pub struct StreetSpec {
    pub id: &'static str,
    pub label: &'static str,
    /// Centreline control points in world XZ (metres).
    pub points: &'static [(f32, f32)],
    /// Half carriageway width (metres).
    pub half_carriageway_m: f32,
    pub walk_m: f32,
    pub bay_m: f32,
    /// Which sides carry the footpath and frontage bay.
    pub walk_sides: WalkSides,
    /// Carriageway crossfall as a percentage drop from the crown to the kerb.
    /// `0.0` keeps a flat section, which is what the shipped corridor uses.
    pub crossfall_pct: f32,
    /// Metres handed to the west junction owner and left out of this ribbon.
    pub trim_start_m: f32,
    /// Metres handed to the east junction owner and left out of this ribbon.
    pub trim_end_m: f32,
    pub grade: &'static [GradeKey],
    /// `(start, end)` station ranges where the curb is dropped for a crossing.
    pub dropped_crossings: &'static [(f32, f32)],
    pub bridges: &'static [BridgeSpec],
}

/// A sampled centreline frame.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub station_m: f32,
    pub pos: Vec2,
    pub dir: Vec2,
    pub normal: Vec2,
    pub yaw_rad: f32,
}

/// A stepped collider emitted by a ribbon or a deck.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StreetCollider {
    pub center: Vec3,
    pub half: Vec3,
    pub layer: StreetLayer,
    pub kind: StreetColliderKind,
}

/// What part of the section a collider stands in for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreetColliderKind {
    Carriageway,
    Walk,
    FrontageBay,
    BridgeDeck,
    BridgePier,
}

impl StreetColliderKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Carriageway => "carriageway",
            Self::Walk => "walk",
            Self::FrontageBay => "frontage_bay",
            Self::BridgeDeck => "bridge_deck",
            Self::BridgePier => "bridge_pier",
        }
    }

    /// Ground colliders carry a player/vehicle; deck and pier are structure.
    pub const fn is_ground(self) -> bool {
        matches!(self, Self::Carriageway | Self::Walk | Self::FrontageBay)
    }
}

/// A resolved street ribbon.
#[derive(Clone, Debug)]
pub struct Street {
    pub spec: StreetSpec,
    points: Vec<Vec2>,
    cum: Vec<f32>,
    length_m: f32,
    bridges: Vec<BridgeDeck>,
}

/// A resolved bridge deck.
#[derive(Clone, Copy, Debug)]
pub struct BridgeDeck {
    pub id: &'static str,
    pub station_m: f32,
    pub center: Vec3,
    pub yaw_rad: f32,
    pub half: Vec3,
    pub pier_offsets_m: &'static [f32],
}

impl Street {
    pub fn new(spec: StreetSpec) -> Self {
        assert!(spec.points.len() >= 2, "a street needs two control points");
        let mut points: Vec<Vec2> = spec.points.iter().map(|(x, z)| Vec2::new(*x, *z)).collect();
        // Greybox centrelines are authored as a few control points; cutting the
        // corners twice keeps the tangents continuous enough that a 7.9 m lateral
        // offset never projects onto the wrong side of the curb band.
        for _ in 0..CENTRELINE_FILLET_PASSES {
            points = fillet_polyline(&points);
        }
        let mut cum = Vec::with_capacity(points.len());
        let mut total = 0.0_f32;
        for pair in points.windows(2) {
            cum.push(total);
            total += pair[1].distance(pair[0]);
        }
        cum.push(total);
        assert!(total > 1.0, "street {} is too short", spec.id);
        let mut street = Self {
            spec,
            points,
            cum,
            length_m: total,
            bridges: Vec::new(),
        };
        street.bridges = spec
            .bridges
            .iter()
            .map(|bridge| {
                let frame = street.sample(bridge.station_m);
                let height = street.height_at_station(bridge.station_m) + bridge.clearance_m;
                let half = Vec3::new(
                    bridge.span_m * 0.5,
                    bridge.thickness_m * 0.5,
                    bridge.width_m * 0.5,
                );
                BridgeDeck {
                    id: bridge.id,
                    station_m: bridge.station_m,
                    center: Vec3::new(frame.pos.x, height - half.y, frame.pos.y),
                    // The deck crosses the street, so its long axis is the
                    // street normal.
                    yaw_rad: frame.yaw_rad + std::f32::consts::FRAC_PI_2,
                    half,
                    pier_offsets_m: bridge.pier_offsets_m,
                }
            })
            .collect();
        street
    }

    /// Full polyline length in metres.
    pub fn length_m(&self) -> f32 {
        self.length_m
    }

    /// Station handed to the west junction.
    pub fn start_station_m(&self) -> f32 {
        self.spec.trim_start_m.clamp(0.0, self.length_m - 1.0)
    }

    /// Station handed to the east junction.
    pub fn end_station_m(&self) -> f32 {
        (self.length_m - self.spec.trim_end_m).max(self.start_station_m() + 1.0)
    }

    /// Length of the trimmed (owned) ribbon.
    pub fn kept_length_m(&self) -> f32 {
        self.end_station_m() - self.start_station_m()
    }

    /// Half width reserved for the carriageway, curb and footpath.
    pub fn corridor_half_m(&self) -> f32 {
        self.spec.half_carriageway_m + CURB_WIDTH_M + self.spec.walk_m
    }

    /// Half width a parcel edge must stay outside of (section + clearance).
    pub fn keep_out_half_m(&self) -> f32 {
        self.corridor_half_m() + PARCEL_CLEARANCE_M
    }

    /// Half width covered by the visible ribbon, frontage bay included.
    pub fn outer_half_m(&self) -> f32 {
        self.corridor_half_m() + self.spec.bay_m
    }

    /// Samples the centreline at a station, clamped to the authored polyline.
    pub fn sample(&self, station_m: f32) -> Frame {
        let station = station_m.clamp(0.0, self.length_m);
        let mut index = 0usize;
        while index + 2 < self.cum.len() && station > self.cum[index + 1] {
            index += 1;
        }
        let a = self.points[index];
        let b = self.points[index + 1];
        let span = (self.cum[index + 1] - self.cum[index]).max(1e-4);
        let t = ((station - self.cum[index]) / span).clamp(0.0, 1.0);
        let pos = a + (b - a) * t;
        let dir = (b - a).normalize_or_zero();
        let normal = Vec2::new(-dir.y, dir.x);
        Frame {
            station_m: station,
            pos,
            dir,
            normal,
            yaw_rad: dir.y.atan2(dir.x) * -1.0,
        }
    }

    /// Nearest `(station, lateral)` for a world XZ position.
    ///
    /// `lateral` is positive on the centreline normal side.  Each segment is
    /// measured in **its own frame** instead of against the nearest point, so a
    /// point on the outside of a greybox kink is still classified against the
    /// section it actually belongs to.  A point beyond either end reports a
    /// station outside the authored range so the section query rejects it.
    pub fn project(&self, pos: Vec2) -> (f32, f32) {
        let mut best: Option<(f32, f32, f32)> = None;
        for index in 0..self.points.len() - 1 {
            let a = self.points[index];
            let ab = self.points[index + 1] - a;
            let len_sq = ab.length_squared();
            if len_sq <= 1e-8 {
                continue;
            }
            let length = len_sq.sqrt();
            let dir = ab / length;
            let normal = Vec2::new(-dir.y, dir.x);
            let t = (pos - a).dot(ab) / len_sq;
            let along = t.clamp(0.0, 1.0);
            let station = if t < 0.0 {
                -0.5
            } else if t > 1.0 {
                self.length_m + 0.5
            } else {
                self.cum[index] + length * along
            };
            let lateral = (pos - (a + ab * along)).dot(normal);
            // Prefer an interior segment; an overshoot candidate is only used
            // when no interior one exists.
            let score = if t < 0.0 || t > 1.0 {
                lateral.abs() + 1.0e5
            } else {
                lateral.abs()
            };
            if best.is_none_or(|(best_score, _, _)| score < best_score) {
                best = Some((score, station, lateral));
            }
        }
        match best {
            Some((_, station, lateral)) => (station, lateral),
            None => (self.start_station_m(), 0.0),
        }
    }

    /// Arc length of the *closest* point on the centreline.
    ///
    /// Unlike [`Street::project`], which answers in the frame of the section a
    /// point actually faces, this always returns a station inside
    /// `[0, length]`.  The parcel re-cut uses it to decide whether a footprint
    /// crosses a junction trim, so a parcel merely sitting beside a bowed
    /// centreline is not mistaken for one straddling the trim.
    pub fn station_clamped(&self, pos: Vec2) -> f32 {
        let mut best = (f32::MAX, 0.0_f32);
        for index in 0..self.points.len() - 1 {
            let a = self.points[index];
            let ab = self.points[index + 1] - a;
            let len_sq = ab.length_squared();
            if len_sq <= 1e-8 {
                continue;
            }
            let t = ((pos - a).dot(ab) / len_sq).clamp(0.0, 1.0);
            let distance = pos.distance(a + ab * t);
            if distance < best.0 {
                best = (distance, self.cum[index] + len_sq.sqrt() * t);
            }
        }
        best.1
    }

    /// Nearest polyline segment as `(start, unit direction, unit normal)`.
    ///
    /// Used by the parcel re-cut so a lot is trimmed against the straight piece
    /// of centreline that actually passes it, not against a frame that has
    /// already turned.
    pub fn nearest_segment(&self, pos: Vec2) -> (Vec2, Vec2, Vec2) {
        let mut best = (f32::MAX, self.points[0], Vec2::X);
        for index in 0..self.points.len() - 1 {
            let a = self.points[index];
            let b = self.points[index + 1];
            let ab = b - a;
            let len_sq = ab.length_squared();
            if len_sq <= 1e-8 {
                continue;
            }
            let t = ((pos - a).dot(ab) / len_sq).clamp(0.0, 1.0);
            let distance = pos.distance(a + ab * t);
            if distance < best.0 {
                best = (distance, a, ab.normalize_or_zero());
            }
        }
        let normal = Vec2::new(-best.2.y, best.2.x);
        (best.1, best.2, normal)
    }

    /// The single grade function every surface and collider reads.
    pub fn height_at_station(&self, station_m: f32) -> f32 {
        let keys = self.spec.grade;
        if keys.is_empty() {
            return 0.0;
        }
        let station = station_m.clamp(0.0, self.length_m);
        if station <= keys[0].station_m {
            return keys[0].height_m;
        }
        for pair in keys.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if station <= b.station_m {
                let span = (b.station_m - a.station_m).max(1e-4);
                let t = (station - a.station_m) / span;
                return a.height_m + (b.height_m - a.height_m) * t;
            }
        }
        keys[keys.len() - 1].height_m
    }

    /// Local gradient `dh/ds` at a station.
    pub fn slope_at_station(&self, station_m: f32) -> f32 {
        let delta = 0.25_f32;
        let a = self.height_at_station((station_m - delta).max(0.0));
        let b = self.height_at_station((station_m + delta).min(self.length_m));
        (b - a).abs() / (2.0 * delta)
    }

    /// Crossfall drop from the crown to a lateral offset, in metres.
    ///
    /// The section is crowned on the centreline, so the drop grows with
    /// `|lateral|` and is capped at the carriageway edge.  With
    /// [`StreetSpec::crossfall_pct`] at `0.0` this is exactly zero and the
    /// shipped geometry is unchanged.
    pub fn crossfall_drop_m(&self, lateral_m: f32) -> f32 {
        let half = self.spec.half_carriageway_m.max(0.0);
        let capped = lateral_m.abs().min(half);
        (self.spec.crossfall_pct.max(0.0) / 100.0) * capped
    }

    /// Carriageway height at a station and lateral offset.
    pub fn road_height_at_station(&self, station_m: f32, lateral_m: f32) -> f32 {
        self.height_at_station(station_m) - self.crossfall_drop_m(lateral_m)
    }

    /// Curvature radius of the centreline at a station, in metres.
    ///
    /// Samples `±`[`RIBBON_STEP_M`] around the station and fits the circle
    /// through the three points.  A straight run reports
    /// [`f32::INFINITY`]; a degenerate reversal reports `0.0`.
    pub fn curvature_radius_m(&self, station_m: f32) -> f32 {
        let a = self.sample((station_m - RIBBON_STEP_M).max(0.0)).pos;
        let b = self.sample(station_m.clamp(0.0, self.length_m)).pos;
        let c = self
            .sample((station_m + RIBBON_STEP_M).min(self.length_m))
            .pos;
        let ab = (b - a).length();
        let bc = (c - b).length();
        let ca = (c - a).length();
        if ab < 1e-4 || bc < 1e-4 || ca < 1e-4 {
            return f32::INFINITY;
        }
        let cross = (b - a).perp_dot(c - a).abs();
        if cross <= 1e-6 {
            return f32::INFINITY;
        }
        let radius = (ab * bc * ca) / (2.0 * cross);
        if radius > 1.0e5 {
            f32::INFINITY
        } else {
            radius
        }
    }

    /// True when the station sits inside a dropped-crossing range.
    pub fn is_dropped_crossing(&self, station_m: f32) -> bool {
        self.spec
            .dropped_crossings
            .iter()
            .any(|(start, end)| station_m >= *start && station_m <= *end)
    }

    /// Height of the footpath at a station: curb height above the road, or
    /// [`DROPPED_CURB_M`] at a crossing.
    pub fn walk_height_at_station(&self, station_m: f32) -> f32 {
        let rise = if self.is_dropped_crossing(station_m) {
            DROPPED_CURB_M
        } else {
            CURB_HEIGHT_M
        };
        self.height_at_station(station_m) + rise
    }

    /// Ground height for the street layer at a world position.
    pub fn street_surface(&self, pos: Vec3) -> Option<f32> {
        if !pos.is_finite() {
            return None;
        }
        let (station, lateral) = self.project(Vec2::new(pos.x, pos.z));
        if station < self.start_station_m() || station > self.end_station_m() {
            return None;
        }
        let lateral = lateral.abs();
        if lateral <= self.spec.half_carriageway_m {
            Some(self.road_height_at_station(station, lateral))
        } else if lateral <= self.outer_half_m() {
            Some(self.walk_height_at_station(station))
        } else {
            None
        }
    }

    /// Ground height for a layered query: [`StreetLayer::Bridge`] only answers
    /// inside a deck footprint, [`StreetLayer::Street`] never does.
    pub fn surface_height(&self, pos: Vec3, layer: StreetLayer) -> Option<f32> {
        match layer {
            StreetLayer::Street => self.street_surface(pos),
            StreetLayer::Bridge => self.bridges.iter().find_map(|deck| {
                if deck.contains(pos) {
                    Some(deck.center.y + deck.half.y)
                } else {
                    None
                }
            }),
        }
    }

    /// Bridges resolved by this street.
    pub fn bridges(&self) -> &[BridgeDeck] {
        &self.bridges
    }

    /// Smallest horizontal radius over the owned ribbon, sampling every 4 m.
    ///
    /// Straight runs report [`f32::INFINITY`]; a degenerate reversal reports 0.
    pub fn min_turn_radius_m(&self) -> f32 {
        let mut samples = Vec::new();
        let mut station = self.start_station_m();
        while station <= self.end_station_m() + 1e-3 {
            samples.push(self.sample(station).pos);
            station += 4.0;
        }
        if samples.len() < 3 {
            return f32::INFINITY;
        }
        let mut min = f32::INFINITY;
        for window in samples.windows(3) {
            let (a, b, c) = (window[0], window[1], window[2]);
            let ab = (b - a).length();
            let bc = (c - b).length();
            let ca = (c - a).length();
            let cross = (b - a).perp_dot(c - a).abs();
            if cross <= 1e-5 {
                continue;
            }
            let radius = (ab * bc * ca) / (2.0 * cross);
            min = min.min(radius);
        }
        min
    }

    /// Largest tangent change between two consecutive 4 m samples, in degrees.
    pub fn max_tangent_step_deg(&self) -> f32 {
        let mut previous: Option<Vec2> = None;
        let mut worst = 0.0_f32;
        let mut station = self.start_station_m();
        while station <= self.end_station_m() + 1e-3 {
            let dir = self.sample(station).dir;
            if let Some(previous) = previous {
                let angle = previous.perp_dot(dir).atan2(previous.dot(dir));
                worst = worst.max(angle.abs().to_degrees());
            }
            previous = Some(dir);
            station += 4.0;
        }
        worst
    }

    /// Stepped colliders for the owned ribbon plus every bridge deck.
    ///
    /// Each box is axis-aligned and stretched along the local tangent with a
    /// small overlap, so a bend never opens a slot.  The top face is the grade
    /// sampled at the box centre: the ground query in this module is the same
    /// function, which is what keeps tyres and feet on one surface.  On a ramp
    /// the step shrinks to [`RAMP_STEP_M`] so the stepped top never disagrees
    /// with the continuous grade by more than
    /// [`COLLIDER_HEIGHT_EPS_M`].
    pub fn colliders(&self) -> Vec<StreetCollider> {
        let mut out = Vec::new();
        let half_carriage = self.spec.half_carriageway_m;
        let walk = self.spec.walk_m;
        let mut station = self.start_station_m();
        while station <= self.end_station_m() + 1e-3 {
            let step = if self.slope_at_station(station) > 0.005 {
                RAMP_STEP_M
            } else {
                RIBBON_STEP_M
            };
            let next = (station + step).min(self.end_station_m());
            let mid = (station + next) * 0.5;
            let frame = self.sample(mid);
            let along = (next - station) * 0.5 * 1.12;
            let yaw = frame.yaw_rad;
            let (sin, cos) = yaw.sin_cos();
            let half_x = (along * cos.abs() + half_carriage * sin.abs()).max(0.25);
            let half_z = (along * sin.abs() + half_carriage * cos.abs()).max(0.25);
            // The top face is read back from the same ground query the tyres and
            // feet use, at the box centre.  On a ramp a laterally offset box
            // re-projects to a slightly different station than its own midpoint,
            // and a station-based top would then disagree with the query by more
            // than the tolerance; sampling the query removes that gap by
            // construction.
            let road_top = self
                .street_surface(Vec3::new(frame.pos.x, 0.0, frame.pos.y))
                .unwrap_or_else(|| self.height_at_station(mid));
            out.push(StreetCollider {
                center: Vec3::new(frame.pos.x, road_top - 0.5, frame.pos.y),
                half: Vec3::new(half_x.max(0.25), 0.5, half_z.max(0.25)),
                layer: StreetLayer::Street,
                kind: StreetColliderKind::Carriageway,
            });

            let edge = half_carriage + CURB_WIDTH_M + walk * 0.5;
            for side in [1.0_f32, -1.0] {
                if !self.spec.walk_sides.has(side) {
                    continue;
                }
                let center = frame.pos + frame.normal * (side * edge);
                let half_x = (along * cos.abs() + (walk * 0.5) * sin.abs()).max(0.2);
                let half_z = (along * sin.abs() + (walk * 0.5) * cos.abs()).max(0.2);
                let walk_top = self
                    .street_surface(Vec3::new(center.x, 0.0, center.y))
                    .unwrap_or_else(|| self.walk_height_at_station(mid));
                out.push(StreetCollider {
                    center: Vec3::new(center.x, walk_top - 0.5, center.y),
                    half: Vec3::new(half_x, 0.5, half_z),
                    layer: StreetLayer::Street,
                    kind: StreetColliderKind::Walk,
                });
            }
            if next <= station + 1e-6 {
                break;
            }
            station = next;
        }
        for deck in &self.bridges {
            out.push(StreetCollider {
                center: deck.center,
                half: deck.half,
                layer: StreetLayer::Bridge,
                kind: StreetColliderKind::BridgeDeck,
            });
            let yaw = deck.yaw_rad;
            let (sin, cos) = yaw.sin_cos();
            for offset in deck.pier_offsets_m {
                let lateral = Vec3::new(cos, 0.0, -sin) * *offset;
                let base = deck.center - Vec3::Y * deck.half.y;
                // Piers run from the street grade to the underside of the deck.
                let half_y = base.y.max(0.5) * 0.5;
                out.push(StreetCollider {
                    center: Vec3::new(base.x + lateral.x, half_y, base.z + lateral.z),
                    half: Vec3::new(0.35, half_y, 0.35),
                    layer: StreetLayer::Bridge,
                    kind: StreetColliderKind::BridgePier,
                });
            }
        }
        out
    }

    /// Visible meshes: carriageway, curb, footpath + frontage bay, bridge deck.
    pub fn build_meshes(&self) -> StreetMeshes {
        let mut asphalt = MeshAcc::default();
        let mut paving = MeshAcc::default();
        let mut curb = MeshAcc::default();
        let mut bridge = MeshAcc::default();
        let half_carriage = self.spec.half_carriageway_m;
        let walk_inner = half_carriage + CURB_WIDTH_M;
        let walk_outer = walk_inner + self.spec.walk_m;
        let bay_outer = walk_outer + self.spec.bay_m;

        let stations = self.station_steps();
        for pair in stations.windows(2) {
            let (s0, s1) = (pair[0], pair[1]);
            let f0 = self.sample(s0);
            let f1 = self.sample(s1);
            let crown_n0 = self.road_height_at_station(s0, -half_carriage);
            let crown_n1 = self.road_height_at_station(s1, -half_carriage);
            let crown_p0 = self.road_height_at_station(s0, half_carriage);
            let crown_p1 = self.road_height_at_station(s1, half_carriage);
            let w0 = self.walk_height_at_station(s0);
            let w1 = self.walk_height_at_station(s1);
            let asphalt_repeat = street_repeat(FacadeMaterial::WetHkAsphalt);
            let paving_repeat = street_repeat(FacadeMaterial::SidewalkPavingBlocks);
            let curb_repeat = street_repeat(FacadeMaterial::GraniteRetainingWall);
            let u_a0 = s0 / asphalt_repeat.x;
            let u_a1 = s1 / asphalt_repeat.x;
            let u_p0 = s0 / paving_repeat.x;
            let u_p1 = s1 / paving_repeat.x;
            let u_c0 = s0 / curb_repeat.x;
            let u_c1 = s1 / curb_repeat.x;

            // Carriageway, crowned when the section carries a crossfall.
            asphalt.quad(
                [
                    world(f0, -half_carriage, crown_n0),
                    world(f1, -half_carriage, crown_n1),
                    world(f1, half_carriage, crown_p1),
                    world(f0, half_carriage, crown_p0),
                ],
                [
                    Vec2::new(u_a0, 0.0),
                    Vec2::new(u_a1, 0.0),
                    Vec2::new(u_a1, half_carriage * 2.0 / asphalt_repeat.y),
                    Vec2::new(u_a0, half_carriage * 2.0 / asphalt_repeat.y),
                ],
                Vec3::Y,
                Vec3::new(f0.dir.x, 0.0, f0.dir.y),
                Vec3::new(f0.normal.x, 0.0, f0.normal.y),
            );

            for side in [1.0_f32, -1.0] {
                if !self.spec.walk_sides.has(side) {
                    continue;
                }
                let inner = side * walk_inner;
                let outer = side * walk_outer;
                let bay = side * bay_outer;
                let v0 = 0.0;
                let v1 = self.spec.walk_m / paving_repeat.y;
                // Road edge under this kerb, crossfall included.
                let e0 = self.road_height_at_station(s0, inner);
                let e1 = self.road_height_at_station(s1, inner);
                // Footpath at curb height (or dropped at a crossing).
                paving.quad(
                    [
                        world(f0, inner, w0),
                        world(f1, inner, w1),
                        world(f1, outer, w1),
                        world(f0, outer, w0),
                    ],
                    [
                        Vec2::new(u_p0, v0),
                        Vec2::new(u_p1, v0),
                        Vec2::new(u_p1, v1),
                        Vec2::new(u_p0, v1),
                    ],
                    Vec3::Y,
                    Vec3::new(f0.dir.x, 0.0, f0.dir.y),
                    Vec3::new(f0.normal.x, 0.0, f0.normal.y) * side,
                );
                // Frontage bay paving behind the walk.
                paving.quad(
                    [
                        world(f0, outer, w0),
                        world(f1, outer, w1),
                        world(f1, bay, w1),
                        world(f0, bay, w0),
                    ],
                    [
                        Vec2::new(u_p0, v1),
                        Vec2::new(u_p1, v1),
                        Vec2::new(u_p1, v1 + self.spec.bay_m / paving_repeat.y),
                        Vec2::new(u_p0, v1 + self.spec.bay_m / paving_repeat.y),
                    ],
                    Vec3::Y,
                    Vec3::new(f0.dir.x, 0.0, f0.dir.y),
                    Vec3::new(f0.normal.x, 0.0, f0.normal.y) * side,
                );
                // Curb face and nose, unless the curb is dropped here.
                let dropped = self.is_dropped_crossing(s0) && self.is_dropped_crossing(s1);
                let face = if dropped { 0.0 } else { CURB_HEIGHT_M };
                curb.quad(
                    [
                        world(f0, inner, e0),
                        world(f1, inner, e1),
                        world(f1, inner, w1),
                        world(f0, inner, w0),
                    ],
                    [
                        Vec2::new(u_c0, 0.0),
                        Vec2::new(u_c1, 0.0),
                        Vec2::new(u_c1, face / curb_repeat.y),
                        Vec2::new(u_c0, face / curb_repeat.y),
                    ],
                    Vec3::new(f0.normal.x, 0.0, f0.normal.y) * side,
                    Vec3::new(f0.dir.x, 0.0, f0.dir.y),
                    Vec3::Y,
                );
            }
        }

        for deck in &self.bridges {
            let yaw = Quat::from_rotation_y(deck.yaw_rad);
            push_deck(&mut bridge, deck.center, deck.half, yaw);
            let (sin, cos) = deck.yaw_rad.sin_cos();
            for offset in deck.pier_offsets_m {
                let lateral = Vec3::new(cos, 0.0, -sin) * *offset;
                let base = deck.center - Vec3::Y * deck.half.y;
                let center = Vec3::new(base.x + lateral.x, base.y * 0.5, base.z + lateral.z);
                push_deck(
                    &mut bridge,
                    Vec3::new(center.x, center.y, center.z),
                    Vec3::new(0.35, base.y * 0.5, 0.35),
                    Quat::IDENTITY,
                );
            }
        }

        StreetMeshes {
            asphalt: asphalt.into_mesh(),
            paving: paving.into_mesh(),
            curb: curb.into_mesh(),
            bridge: bridge.into_mesh(),
        }
    }

    /// Stations of the owned ribbon, `RIBBON_STEP_M` apart, inclusive.
    pub fn station_steps(&self) -> Vec<f32> {
        let mut out = Vec::new();
        let mut station = self.start_station_m();
        let end = self.end_station_m();
        while station < end {
            out.push(station);
            station += RIBBON_STEP_M;
        }
        out.push(end);
        out
    }

    /// Lane centrelines parallel to the carriageway at a lateral offset.
    pub fn lane_station_range(&self) -> (f32, f32) {
        (self.start_station_m(), self.end_station_m())
    }
}

impl BridgeDeck {
    /// True when a world position falls under the deck footprint.
    pub fn contains(&self, pos: Vec3) -> bool {
        let (sin, cos) = self.yaw_rad.sin_cos();
        let local = Vec3::new(pos.x - self.center.x, 0.0, pos.z - self.center.z);
        let x = local.x * cos - local.z * sin;
        let z = local.x * sin + local.z * cos;
        x.abs() <= self.half.x && z.abs() <= self.half.z
    }

    /// Top face height.
    pub fn deck_top_m(&self) -> f32 {
        self.center.y + self.half.y
    }
}

/// One Chaikin corner-cutting pass; endpoints are preserved.
fn fillet_polyline(points: &[Vec2]) -> Vec<Vec2> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut out = Vec::with_capacity(points.len() * 2);
    out.push(points[0]);
    for pair in points.windows(2) {
        out.push(pair[0] * 0.75 + pair[1] * 0.25);
        out.push(pair[0] * 0.25 + pair[1] * 0.75);
    }
    out.push(points[points.len() - 1]);
    out
}

fn world(frame: Frame, lateral: f32, y: f32) -> Vec3 {
    Vec3::new(
        frame.pos.x + frame.normal.x * lateral,
        y,
        frame.pos.y + frame.normal.y * lateral,
    )
}

/// Meshes emitted by one street ribbon.
#[derive(Clone)]
pub struct StreetMeshes {
    pub asphalt: CpuMesh,
    pub paving: CpuMesh,
    pub curb: CpuMesh,
    pub bridge: CpuMesh,
}

impl StreetMeshes {
    pub fn tri_count(&self) -> usize {
        (self.asphalt.indices.len()
            + self.paving.indices.len()
            + self.curb.indices.len()
            + self.bridge.indices.len())
            / 3
    }

    pub fn is_empty(&self) -> bool {
        self.tri_count() == 0
    }
}

#[derive(Default)]
struct MeshAcc {
    verts: Vec<Vertex>,
    indices: Vec<u32>,
}

impl MeshAcc {
    /// Pushes one vertex with the tangent frame of its own surface.
    ///
    /// `along` is the direction the U axis advances in (the run for a ribbon, the
    /// deck axis for a box face) and `across` is the direction V advances in. The
    /// handedness sign is taken from the same pair, exactly like the PBR vertex
    /// path reconstructs `cross(normal, tangent) * w`.
    ///
    /// v0.2.7 A2: this used to hardcode `[1,0,0,1]`, which rotated the normal map
    /// by 90 degrees and mirrored it on every street that does not run along X.
    fn vertex(&mut self, pos: Vec3, normal: Vec3, uv: Vec2, along: Vec3, across: Vec3) -> u32 {
        let id = self.verts.len() as u32;
        let n = normal.normalize_or_zero();
        let mut t = along - n * n.dot(along);
        if t.length_squared() < 1e-12 {
            let fallback = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Z };
            t = fallback - n * n.dot(fallback);
        }
        let t = t.normalize();
        let mut b = across - n * n.dot(across);
        if b.length_squared() < 1e-12 {
            b = n.cross(t);
        }
        let b = b.normalize();
        let w = if n.cross(t).dot(b) < 0.0 { -1.0 } else { 1.0 };
        self.verts.push(Vertex {
            pos: [pos.x, pos.y, pos.z],
            normal: [n.x, n.y, n.z],
            uv: [uv.x, uv.y],
            tangent: [t.x, t.y, t.z, w],
        });
        id
    }

    fn quad(&mut self, points: [Vec3; 4], uvs: [Vec2; 4], normal: Vec3, along: Vec3, across: Vec3) {
        let a = self.vertex(points[0], normal, uvs[0], along, across);
        let b = self.vertex(points[1], normal, uvs[1], along, across);
        let c = self.vertex(points[2], normal, uvs[2], along, across);
        let d = self.vertex(points[3], normal, uvs[3], along, across);
        self.indices.extend_from_slice(&[a, b, c, a, c, d]);
    }

    /// One triangle with an explicit frame (used by the v0.2.7 city junction
    /// aprons, which are ear-clipped rather than rectangular).
    fn tri(&mut self, points: [Vec3; 3], uvs: [Vec2; 3], normal: Vec3, along: Vec3, across: Vec3) {
        let a = self.vertex(points[0], normal, uvs[0], along, across);
        let b = self.vertex(points[1], normal, uvs[1], along, across);
        let c = self.vertex(points[2], normal, uvs[2], along, across);
        self.indices.extend_from_slice(&[a, b, c]);
    }

    fn into_mesh(self) -> CpuMesh {
        CpuMesh {
            verts: self.verts,
            indices: self.indices,
        }
    }
}

/// Axis-aligned box used for deck and pier visuals.
///
/// UVs are metre-based on every face: a face of `2 * u` by `2 * v` metres spans
/// `2u / metres_per_repeat` repeats on each axis. The old code mapped one whole
/// repeat across any face, so a 56 m deck carried a single 4 m stone.
fn push_deck(out: &mut MeshAcc, center: Vec3, half: Vec3, yaw: Quat) {
    for axis in 0..3 {
        for sign in [1.0_f32, -1.0] {
            let mut a = Vec3::ZERO;
            a[axis] = half[axis] * sign;
            let (u, v, n) = match axis {
                0 => (
                    Vec3::new(0.0, 0.0, half.z),
                    Vec3::new(0.0, half.y, 0.0),
                    Vec3::X * sign,
                ),
                1 => (
                    Vec3::new(half.x, 0.0, 0.0),
                    Vec3::new(0.0, 0.0, half.z),
                    Vec3::Y * sign,
                ),
                _ => (
                    Vec3::new(half.x, 0.0, 0.0),
                    Vec3::new(0.0, half.y, 0.0),
                    Vec3::Z * sign,
                ),
            };
            let p = [
                center + yaw * (a - u - v),
                center + yaw * (a + u - v),
                center + yaw * (a + u + v),
                center + yaw * (a - u + v),
            ];
            let n = yaw * n;
            let repeat = street_repeat(FacadeMaterial::CorrugatedRollShutter);
            let u_span = 2.0 * u.length() / repeat.x;
            let v_span = 2.0 * v.length() / repeat.y;
            let uv = [
                Vec2::new(0.0, 0.0),
                Vec2::new(u_span, 0.0),
                Vec2::new(u_span, v_span),
                Vec2::new(0.0, v_span),
            ];
            out.quad(p, uv, n, yaw * u, yaw * v);
        }
    }
}

/// Runtime input for one generated-district lane ribbon.
///
/// The hero corridor is a single authored [`StreetSpec`]; the rest of the city
/// comes from the metamap as many short polylines.  This is the same section in
/// a form that can be built from runtime lane data.
pub struct LanePath<'a> {
    pub points: &'a [Vec3],
    pub width_m: f32,
    pub elevated: bool,
    /// Coplanar-overlap guard: crossing lanes get sub-centimetre offsets so two
    /// asphalt surfaces never z-fight at a junction.
    pub surface_offset_m: f32,
}

/// Meshes every generated lane run with the hero section: wet asphalt with
/// metre UVs, a granite curb, a paving footpath where another lane does not
/// occupy it, and a bridge box (top, fascia, underside, piers) for elevated
/// runs.  All runs of the city merge into the same four meshes, so the whole
/// generated network costs at most four extra street draw submissions.
pub fn build_lane_meshes(lanes: &[LanePath<'_>]) -> StreetMeshes {
    use std::collections::HashMap;
    let mut asphalt = MeshAcc::default();
    let mut paving = MeshAcc::default();
    let mut curb = MeshAcc::default();
    let mut bridge = MeshAcc::default();
    // v0.2.7 C2: a cell is only occupied by another lane when that lane is on the
    // *same surface level*.  A deck above a street may overlap it in plan; the
    // walk under the deck still belongs to the street.  The old check keyed the
    // cell alone, so 27% of the walk band was suppressed by a lane at a
    // different elevation.
    let mut occupancy: HashMap<(i32, i32), Vec<(usize, f32)>> = HashMap::new();
    let cell = |point: Vec3| {
        (
            (point.x / 2.0).floor() as i32,
            (point.z / 2.0).floor() as i32,
        )
    };
    for (index, lane) in lanes.iter().enumerate() {
        for pair in lane.points.windows(2) {
            let steps = (pair[0].distance(pair[1]) / 2.0).ceil().max(1.0) as usize;
            for step in 0..=steps {
                let point = pair[0].lerp(pair[1], step as f32 / steps as f32);
                occupancy
                    .entry(cell(point))
                    .or_default()
                    .push((index, point.y + lane.surface_offset_m));
            }
        }
    }
    let blocked_by_other = |point: Vec3, surface_y: f32, index: usize| {
        occupancy.get(&cell(point)).is_some_and(|owners| {
            owners.iter().any(|(owner, level_y)| {
                *owner != index && (*level_y - surface_y).abs() <= SURFACE_LEVEL_TOLERANCE_M
            })
        })
    };

    for (index, lane) in lanes.iter().enumerate() {
        let mut points: Vec<Vec3> = Vec::with_capacity(lane.points.len());
        for point in lane.points {
            if points
                .last()
                .is_none_or(|last: &Vec3| last.distance(*point) > 0.05)
            {
                points.push(*point);
            }
        }
        if points.len() < 2 {
            continue;
        }
        let half = lane.width_m.max(1.0) * 0.5;
        let thickness = FLYOVER_DECK_THICKNESS_M;
        let mut station = 0.0_f32;
        for pair in points.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let planar = Vec2::new(b.x - a.x, b.z - a.z);
            let length = planar.length();
            if length < 0.05 {
                continue;
            }
            let dir = planar / length;
            let normal = Vec3::new(-dir.y, 0.0, dir.x);
            let along = Vec3::new(dir.x, 0.0, dir.y);
            let y0 = a.y + lane.surface_offset_m;
            let y1 = b.y + lane.surface_offset_m;
            let asphalt_repeat = street_repeat(FacadeMaterial::WetHkAsphalt);
            let paving_repeat = street_repeat(FacadeMaterial::SidewalkPavingBlocks);
            let curb_repeat = street_repeat(FacadeMaterial::GraniteRetainingWall);
            let deck_repeat = street_repeat(FacadeMaterial::CorrugatedRollShutter);
            let u_a0 = station / asphalt_repeat.x;
            let u_a1 = (station + length) / asphalt_repeat.x;
            let u_p0 = station / paving_repeat.x;
            let u_p1 = (station + length) / paving_repeat.x;
            let u_c0 = station / curb_repeat.x;
            let u_c1 = (station + length) / curb_repeat.x;
            let u_d0 = station / deck_repeat.x;
            let u_d1 = (station + length) / deck_repeat.x;
            let at = |point: Vec3, lateral: f32, y: f32| {
                Vec3::new(
                    point.x + normal.x * lateral,
                    y,
                    point.z + normal.z * lateral,
                )
            };
            // Carriageway.
            asphalt.quad(
                [
                    at(a, -half, y0),
                    at(b, -half, y1),
                    at(b, half, y1),
                    at(a, half, y0),
                ],
                [
                    Vec2::new(u_a0, 0.0),
                    Vec2::new(u_a1, 0.0),
                    Vec2::new(u_a1, half * 2.0 / asphalt_repeat.y),
                    Vec2::new(u_a0, half * 2.0 / asphalt_repeat.y),
                ],
                Vec3::Y,
                along,
                normal,
            );
            if lane.elevated {
                let underside = thickness;
                for side in [1.0_f32, -1.0] {
                    bridge.quad(
                        [
                            at(a, side * half, y0),
                            at(b, side * half, y1),
                            at(b, side * half, y1 - underside),
                            at(a, side * half, y0 - underside),
                        ],
                        [
                            Vec2::new(u_d0, 0.0),
                            Vec2::new(u_d1, 0.0),
                            Vec2::new(u_d1, underside / deck_repeat.y),
                            Vec2::new(u_d0, underside / deck_repeat.y),
                        ],
                        normal * side,
                        along,
                        Vec3::NEG_Y,
                    );
                }
                bridge.quad(
                    [
                        at(a, half, y0 - underside),
                        at(b, half, y1 - underside),
                        at(b, -half, y1 - underside),
                        at(a, -half, y0 - underside),
                    ],
                    [
                        Vec2::new(u_d0, 0.0),
                        Vec2::new(u_d1, 0.0),
                        Vec2::new(u_d1, half * 2.0 / deck_repeat.y),
                        Vec2::new(u_d0, half * 2.0 / deck_repeat.y),
                    ],
                    Vec3::NEG_Y,
                    along,
                    -normal,
                );
                if y0 - underside > 0.5 {
                    let mut pier = 0.0;
                    while pier <= length {
                        let point = a.lerp(b, pier / length);
                        let height = (point.y - underside).max(0.5);
                        push_deck(
                            &mut bridge,
                            Vec3::new(point.x, height * 0.5, point.z),
                            Vec3::new(0.35, height * 0.5, 0.35),
                            Quat::IDENTITY,
                        );
                        pier += 24.0;
                    }
                }
            } else {
                let curb_x = half + CURB_WIDTH_M;
                let walk_outer = curb_x + WALK_WIDTH_M;
                for side in [1.0_f32, -1.0] {
                    curb.quad(
                        [
                            at(a, side * curb_x, y0),
                            at(b, side * curb_x, y1),
                            at(b, side * curb_x, y1 + CURB_HEIGHT_M),
                            at(a, side * curb_x, y0 + CURB_HEIGHT_M),
                        ],
                        [
                            Vec2::new(u_c0, 0.0),
                            Vec2::new(u_c1, 0.0),
                            Vec2::new(u_c1, CURB_HEIGHT_M / curb_repeat.y),
                            Vec2::new(u_c0, CURB_HEIGHT_M / curb_repeat.y),
                        ],
                        normal * side,
                        along,
                        Vec3::Y,
                    );
                    let walk_mid = at((a + b) * 0.5, side * (curb_x + WALK_WIDTH_M * 0.5), 0.0);
                    if blocked_by_other(walk_mid, y0, index) {
                        continue;
                    }
                    paving.quad(
                        [
                            at(a, side * curb_x, y0 + CURB_HEIGHT_M),
                            at(b, side * curb_x, y1 + CURB_HEIGHT_M),
                            at(b, side * walk_outer, y1 + CURB_HEIGHT_M),
                            at(a, side * walk_outer, y0 + CURB_HEIGHT_M),
                        ],
                        [
                            Vec2::new(u_p0, 0.0),
                            Vec2::new(u_p1, 0.0),
                            Vec2::new(u_p1, WALK_WIDTH_M / paving_repeat.y),
                            Vec2::new(u_p0, WALK_WIDTH_M / paving_repeat.y),
                        ],
                        Vec3::Y,
                        along,
                        normal * side,
                    );
                }
            }
            station += length;
        }
        // Corner patch: 2 m sampling leaves a small wedge on a sharp turn.
        for index_point in 1..points.len().saturating_sub(1) {
            let before = Vec2::new(
                points[index_point].x - points[index_point - 1].x,
                points[index_point].z - points[index_point - 1].z,
            );
            let after = Vec2::new(
                points[index_point + 1].x - points[index_point].x,
                points[index_point + 1].z - points[index_point].z,
            );
            let (before, after) = (before.normalize_or_zero(), after.normalize_or_zero());
            if before.dot(after) > 0.998 {
                continue;
            }
            let bisector = (before + after).normalize_or_zero();
            let across = Vec2::new(-bisector.y, bisector.x);
            let center = points[index_point];
            let y = center.y + lane.surface_offset_m - 0.0008;
            let corner = |u: f32, v: f32| {
                Vec3::new(
                    center.x + bisector.x * u + across.x * v,
                    y,
                    center.z + bisector.y * u + across.y * v,
                )
            };
            // The wedge is a local patch, so its UVs are metres over the family
            // repeat measured from the corner rather than from station 0.
            let asphalt_repeat = street_repeat(FacadeMaterial::WetHkAsphalt);
            let span_u = half * 2.0 / asphalt_repeat.x;
            let span_v = half * 2.0 / asphalt_repeat.y;
            asphalt.quad(
                [
                    corner(half, -half),
                    corner(half, half),
                    corner(-half, half),
                    corner(-half, -half),
                ],
                [
                    Vec2::new(0.0, 0.0),
                    Vec2::new(0.0, span_v),
                    Vec2::new(span_u, span_v),
                    Vec2::new(span_u, 0.0),
                ],
                Vec3::Y,
                Vec3::new(across.x, 0.0, across.y),
                Vec3::new(bisector.x, 0.0, bisector.y),
            );
        }
    }

    StreetMeshes {
        asphalt: asphalt.into_mesh(),
        paving: paving.into_mesh(),
        curb: curb.into_mesh(),
        bridge: bridge.into_mesh(),
    }
}

// ---------------------------------------------------------------------------
// v0.2.7 C2 — one sampled section per corridor (Wan Chai R5/service slice)
// ---------------------------------------------------------------------------
//
// A corridor is sampled **once** into stations, and every derived surface
// (directed lanes, carriageway envelope, sidewalk bands, curb faces, the
// junction mouth, minimap polyline and QA geometry) is read from that one run.
// The slice fixture below is the compiled mirror of Wave 0's surface contract
// (`plan_v0217/surfaces/surfaces.json`, branch `v027/w0-surfaces`, sha
// `3c8f4e7`); W0's JSON stays canonical, and the table exists so this lane can
// compile, test and export the section without editing plan data.
//
// The contract's plan view is rectilinear, so the collector is sampled as two
// abutting reaches of one cross-section template: the bend is carried by the
// junction mouth instead of a second kerb pair drawn across it.  R5 itself
// stays **staged** — the section publishes its geometry for reuse but never
// activates the edge as a released road.

/// Slice identity published by the Wave 0 surface contract.
pub const V027_SLICE_ID: &str = "hk026:slice:wan_chai:r5_service_east";
/// Frozen curved collector for the slice.
pub const V027_COLLECTOR_EDGE_ID: &str = "hk026:edge:R5";
/// Six-metre service street between the two facing parcels.
pub const V027_SERVICE_EDGE_ID: &str = "hk026:edge:wan_chai:service_lane_east";
/// +7.0 m door-to-door walk link over the service street (staged, walk only).
pub const V027_LINK_EDGE_ID: &str = "hk026:edge:wan_chai:valley_link";
/// Junction that owns the one apron.
pub const V027_JUNCTION_ID: &str = "hk026:junction:wan_chai:r5_service_east";
/// The single junction apron.
pub const V027_APRON_ID: &str = "hk026:apron:wan_chai:r5_service_junction";
/// Generated chunks the slice touches.
pub const V027_SLICE_CHUNKS: [(i16, i16); 2] = [(4, 1), (5, 1)];
/// Station spacing used by the one sampled run.
pub const V027_SAMPLE_STEP_M: f32 = 1.0;
/// Two surfaces within this vertical band share one level and may not overlap.
pub const SURFACE_LEVEL_TOLERANCE_M: f32 = 0.35;
/// Thickness the far-context ground sits above its authored level.
pub const V027_HLOD_GROUND_LIFT_M: f32 = 0.02;

/// One elevation band.  Distinct levels may overlap in plan; the same level
/// may not have two exposed owners.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionLevel {
    Ground,
    Terrace,
}

impl SectionLevel {
    pub const fn y_m(self) -> f32 {
        match self {
            Self::Ground => 0.1,
            Self::Terrace => 7.0,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Ground => "ground",
            Self::Terrace => "terrace",
        }
    }
}

/// The seven owned surface kinds of the slice block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SectionSurfaceKind {
    Carriageway,
    Sidewalk,
    CurbFace,
    Threshold,
    ServiceYard,
    PublicOpenSpace,
    ResidualTerrain,
}

impl SectionSurfaceKind {
    pub const ALL: [Self; 7] = [
        Self::Carriageway,
        Self::Sidewalk,
        Self::CurbFace,
        Self::Threshold,
        Self::ServiceYard,
        Self::PublicOpenSpace,
        Self::ResidualTerrain,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Carriageway => "carriageway",
            Self::Sidewalk => "sidewalk",
            Self::CurbFace => "curb_face",
            Self::Threshold => "threshold",
            Self::ServiceYard => "service_yard",
            Self::PublicOpenSpace => "public_open_space",
            Self::ResidualTerrain => "residual_terrain",
        }
    }

    /// Canonical material family (`material_families.json#kind_to_family`).
    pub const fn material_family(self) -> &'static str {
        match self {
            Self::Carriageway => "asphalt_aggregate_repair",
            Self::Sidewalk | Self::PublicOpenSpace => "paver_drain_edge",
            Self::CurbFace | Self::Threshold => "granite_curb_jointed",
            Self::ServiceYard => "service_concrete_rough",
            Self::ResidualTerrain => "residual_granular",
        }
    }

    /// Street space: everything except unclaimed, physically safe terrain.
    /// Far ground and aprons may never cover it anonymously.
    pub const fn is_street(self) -> bool {
        !matches!(self, Self::ResidualTerrain)
    }
}

/// One owned surface of the slice block (plan rectangle at one level).
#[derive(Clone, Copy, Debug)]
pub struct SliceSurface {
    pub id: &'static str,
    pub kind: SectionSurfaceKind,
    pub level: SectionLevel,
    pub level_y_m: f32,
    /// `[min_x, min_z, max_x, max_z]` in metres.
    pub rect: [f32; 4],
}

impl SliceSurface {
    pub fn min(&self) -> Vec2 {
        Vec2::new(self.rect[0], self.rect[1])
    }

    pub fn max(&self) -> Vec2 {
        Vec2::new(self.rect[2], self.rect[3])
    }

    pub fn contains(&self, point: Vec2) -> bool {
        point.x >= self.rect[0]
            && point.x <= self.rect[2]
            && point.y >= self.rect[1]
            && point.y <= self.rect[3]
    }

    /// The part of this surface inside one generated chunk's 128 m rectangle.
    pub fn clipped_to_chunk(&self, cx: i16, cz: i16) -> Option<[f32; 4]> {
        let origin = Vec2::new(cx as f32 * 128.0, cz as f32 * 128.0);
        let min = self.min().max(origin);
        let max = self.max().min(origin + Vec2::splat(128.0));
        if max.x - min.x < 0.01 || max.y - min.y < 0.01 {
            return None;
        }
        Some([min.x, min.y, max.x, max.y])
    }
}

/// The cross-section swept along a corridor: carriageway, kerb and footpath.
#[derive(Clone, Copy, Debug)]
pub struct CrossSection {
    pub carriageway_half_m: f32,
    /// Kerb stone width (the slice authors a 1 m granite band).
    pub curb_width_m: f32,
    pub curb_height_m: f32,
    /// Footpath width on the `+normal` side.
    pub walk_left_m: f32,
    /// Footpath width on the `-normal` side.
    pub walk_right_m: f32,
}

impl CrossSection {
    pub fn walk_width_m(&self, side: usize) -> f32 {
        if side == 0 {
            self.walk_left_m
        } else {
            self.walk_right_m
        }
    }

    /// Inner edge of the footpath, measured from the centreline.
    pub fn walk_inner_offset_m(&self, _side: usize) -> f32 {
        self.carriageway_half_m + self.curb_width_m
    }

    /// Outer edge of the footpath, measured from the centreline.
    pub fn walk_outer_offset_m(&self, side: usize) -> f32 {
        self.walk_inner_offset_m(side) + self.walk_width_m(side)
    }

    /// Directed lane centres: the two halves of the carriageway, travelling in
    /// opposite directions along the run.
    pub fn lane_offsets_m(&self) -> [f32; 2] {
        let quarter = self.carriageway_half_m * 0.5;
        [quarter, -quarter]
    }
}

/// One station of the sampled run.  `pos.y` is the carriageway surface.
#[derive(Clone, Copy, Debug)]
pub struct SectionStation {
    pub station_m: f32,
    pub pos: Vec3,
    pub dir: Vec2,
    pub normal: Vec2,
}

impl SectionStation {
    pub fn plan(&self) -> Vec2 {
        Vec2::new(self.pos.x, self.pos.z)
    }

    pub fn offset(&self, lateral: f32) -> Vec2 {
        self.plan() + self.normal * lateral
    }

    pub fn offset_at(&self, lateral: f32, y: f32) -> Vec3 {
        Vec3::new(
            self.pos.x + self.normal.x * lateral,
            y,
            self.pos.z + self.normal.y * lateral,
        )
    }
}

/// A corridor sampled once.  Every derived surface reads these stations.
#[derive(Clone, Debug)]
pub struct SectionRun {
    pub edge_id: &'static str,
    pub level: SectionLevel,
    pub section: CrossSection,
    pub stations: Vec<SectionStation>,
    pub length_m: f32,
    /// Footpath station ranges per side (`0` = left/`+normal`, `1` = right).
    pub walk_spans_m: [[f32; 2]; 2],
    /// Kerb station ranges per side.
    pub curb_spans_m: [[f32; 2]; 2],
    /// Directed lane centre polylines: `[left, right]`.
    pub lane_centres: [Vec<Vec2>; 2],
}

impl SectionRun {
    pub fn carriageway_polygon(&self) -> Vec<Vec2> {
        let mut out: Vec<Vec2> = self
            .stations
            .iter()
            .map(|station| station.offset(self.section.carriageway_half_m))
            .collect();
        out.extend(
            self.stations
                .iter()
                .rev()
                .map(|station| station.offset(-self.section.carriageway_half_m)),
        );
        out
    }

    fn span_contains(&self, spans: &[[f32; 2]; 2], side: usize, station_m: f32) -> bool {
        let [a, b] = spans[side];
        station_m >= a && station_m <= b
    }
}

/// Samples one centreline into stations; the grade is read from the level, so
/// lanes, walks, kerbs and the junction all share the same vertical datum.
pub fn sample_section_run(
    edge_id: &'static str,
    level: SectionLevel,
    section: CrossSection,
    controls: &[(f32, f32)],
    walk_spans_m: [[f32; 2]; 2],
    curb_spans_m: [[f32; 2]; 2],
) -> SectionRun {
    assert!(controls.len() >= 2, "a section run needs two controls");
    let mut cum = Vec::with_capacity(controls.len());
    let mut total = 0.0_f32;
    cum.push(total);
    for pair in controls.windows(2) {
        total += Vec2::new(pair[0].0, pair[0].1).distance(Vec2::new(pair[1].0, pair[1].1));
        cum.push(total);
    }
    let length_m = total;
    let steps = (length_m / V027_SAMPLE_STEP_M).ceil().max(1.0) as usize;
    let mut stations = Vec::with_capacity(steps + 1);
    for index in 0..=steps {
        let station_m = (index as f32 * V027_SAMPLE_STEP_M).min(length_m);
        let mut seg = 0usize;
        while seg + 2 < cum.len() && station_m > cum[seg + 1] {
            seg += 1;
        }
        let a = Vec2::new(controls[seg].0, controls[seg].1);
        let b = Vec2::new(controls[seg + 1].0, controls[seg + 1].1);
        let span = (cum[seg + 1] - cum[seg]).max(1e-4);
        let t = ((station_m - cum[seg]) / span).clamp(0.0, 1.0);
        let pos = a + (b - a) * t;
        let dir = (b - a).normalize_or_zero();
        stations.push(SectionStation {
            station_m,
            pos: Vec3::new(pos.x, level.y_m(), pos.y),
            dir,
            normal: Vec2::new(-dir.y, dir.x),
        });
    }
    let lane_offsets = section.lane_offsets_m();
    let lane_centres = [
        stations
            .iter()
            .map(|station| station.offset(lane_offsets[0]))
            .collect(),
        stations
            .iter()
            .map(|station| station.offset(lane_offsets[1]))
            .collect(),
    ];
    SectionRun {
        edge_id,
        level,
        section,
        stations,
        length_m,
        walk_spans_m,
        curb_spans_m,
        lane_centres,
    }
}

/// A kerb return that joins a footpath edge to the next street's kerb line.
#[derive(Clone, Debug)]
pub struct CurbReturn {
    pub id: &'static str,
    pub from_surface: &'static str,
    pub to_surface: &'static str,
    /// Sampled arc from the stem kerb to the collector kerb.
    pub points: Vec<Vec2>,
    pub level: SectionLevel,
}

/// A pedestrian crossing: a walkable band across the carriageway with a
/// dropped kerb at each end.  It is a surface with two resolved ends, not an
/// XZ overlap of two rectangles.
#[derive(Clone, Debug)]
pub struct CrossingRamp {
    pub id: &'static str,
    pub band: [Vec2; 4],
    pub from_surface: &'static str,
    pub to_surface: &'static str,
    pub level: SectionLevel,
    pub from_curb_m: f32,
    pub to_curb_m: f32,
}

/// Declared movement through the junction.  A plan crossing on its own is not a
/// turn: the pair must also be at the same level.
#[derive(Clone, Copy, Debug)]
pub struct PermittedTurn {
    pub from_edge: &'static str,
    pub to_edge: &'static str,
    pub movement: &'static str,
}

/// The one junction mouth of the slice.
#[derive(Clone, Debug)]
pub struct JunctionMouth {
    pub junction_id: &'static str,
    pub apron_id: &'static str,
    pub level: SectionLevel,
    pub apron: [Vec2; 4],
    /// Number of apron surfaces authored for this intersection (must be 1).
    pub apron_instances: usize,
    pub curb_returns: Vec<CurbReturn>,
    pub crossings: Vec<CrossingRamp>,
    pub permitted_turns: Vec<PermittedTurn>,
}

impl JunctionMouth {
    /// A turn is legal only for a declared pair **and** only at one level, so a
    /// deck-to-street "turn" through the junction is rejected.
    pub fn permits_turn(
        &self,
        from_edge: &str,
        from_level: SectionLevel,
        to_edge: &str,
        to_level: SectionLevel,
    ) -> bool {
        from_level == to_level
            && self
                .permitted_turns
                .iter()
                .any(|turn| turn.from_edge == from_edge && turn.to_edge == to_edge)
    }
}

/// One exported routing edge.  `status` keeps R5 and the +7 m link staged.
#[derive(Clone, Debug)]
pub struct RoutingEdge {
    pub id: &'static str,
    pub from_surface: &'static str,
    pub to_surface: &'static str,
    pub level: SectionLevel,
    pub mode: &'static str,
    pub status: &'static str,
    pub points: Vec<Vec2>,
}

/// One far-context ground quad derived from an owned surface polygon.
#[derive(Clone, Copy, Debug)]
pub struct HlodGroundQuad {
    pub surface_id: &'static str,
    pub kind: SectionSurfaceKind,
    pub min: Vec2,
    pub max: Vec2,
    pub y_top_m: f32,
}

/// The compiled slice: one sampled run per reach plus the mouth and exports.
pub struct SliceSection {
    pub id: &'static str,
    pub block_id: &'static str,
    pub chunks: [(i16, i16); 2],
    pub collector_edge_id: &'static str,
    pub service_edge_id: &'static str,
    pub link_edge_id: &'static str,
    pub junction_id: &'static str,
    pub apron_id: &'static str,
    pub collector: Vec<SectionRun>,
    pub service: SectionRun,
    pub mouth: JunctionMouth,
    pub surfaces: Vec<SliceSurface>,
    pub routing: Vec<RoutingEdge>,
}

impl SliceSection {
    pub fn is_slice_chunk(&self, cx: i16, cz: i16) -> bool {
        self.chunks.contains(&(cx, cz))
    }

    /// Surface owner at a plan position on one level (`None` outside the block).
    pub fn surface_at(&self, x: f32, z: f32, level: SectionLevel) -> Option<&SliceSurface> {
        let point = Vec2::new(x, z);
        self.surfaces
            .iter()
            .find(|surface| surface.level == level && surface.contains(point))
    }

    /// Level-aware conflict: a height band is claimed when any owned street
    /// surface sits within [`SURFACE_LEVEL_TOLERANCE_M`] of it.
    pub fn claims_at(&self, x: f32, z: f32, y_m: f32) -> Option<&SliceSurface> {
        let point = Vec2::new(x, z);
        self.surfaces.iter().find(|surface| {
            surface.kind.is_street()
                && (surface.level_y_m - y_m).abs() <= SURFACE_LEVEL_TOLERANCE_M
                && surface.contains(point)
        })
    }

    /// The minimap polyline is the sampled collector centreline, in order.
    pub fn minimap_polyline(&self) -> Vec<Vec2> {
        let mut out = Vec::new();
        for run in &self.collector {
            for station in &run.stations {
                if out
                    .last()
                    .is_none_or(|last: &Vec2| last.distance(station.plan()) > 0.05)
                {
                    out.push(station.plan());
                }
            }
        }
        out
    }

    /// Far-context ground for one chunk, derived from the owned surfaces.
    /// Residual terrain is deliberately left to the eternal ground plate.
    pub fn hlod_ground(&self, cx: i16, cz: i16) -> Option<Vec<HlodGroundQuad>> {
        if !self.is_slice_chunk(cx, cz) {
            return None;
        }
        let mut out = Vec::new();
        for surface in &self.surfaces {
            if !surface.kind.is_street() {
                continue;
            }
            let Some(rect) = surface.clipped_to_chunk(cx, cz) else {
                continue;
            };
            out.push(HlodGroundQuad {
                surface_id: surface.id,
                kind: surface.kind,
                min: Vec2::new(rect[0], rect[1]),
                max: Vec2::new(rect[2], rect[3]),
                y_top_m: surface.level_y_m + V027_HLOD_GROUND_LIFT_M,
            });
        }
        Some(out)
    }

    /// True when a parcel apron would cover street space of this slice on the
    /// same level, so the parcel must not paint an apron there.
    pub fn apron_is_clipped(&self, center: Vec2, half: Vec2, yaw_rad: f32) -> bool {
        let cx = (center.x / 128.0).floor() as i16;
        let cz = (center.y / 128.0).floor() as i16;
        if !self.is_slice_chunk(cx, cz) {
            return false;
        }
        self.surfaces
            .iter()
            .filter(|surface| surface.kind.is_street() && surface.level == SectionLevel::Ground)
            .any(|surface| obb_meets_rect(center, half, yaw_rad, surface.min(), surface.max()))
    }

    /// Every sampled surface, in one export.
    pub fn qa_json(&self) -> String {
        use serde_json::json;
        let q = |v: f32| ((v as f64) * 1000.0).round() / 1000.0;
        let point = |p: &Vec2| json!([q(p.x), q(p.y)]);
        let run_json = |run: &SectionRun| {
            json!({
                "edge_id": run.edge_id,
                "level": run.level.label(),
                "level_y_m": q(run.level.y_m()),
                "sample_step_m": q(V027_SAMPLE_STEP_M),
                "length_m": q(run.length_m),
                "cross_section": {
                    "carriageway_half_m": q(run.section.carriageway_half_m),
                    "curb_width_m": q(run.section.curb_width_m),
                    "curb_height_m": q(run.section.curb_height_m),
                    "walk_left_m": q(run.section.walk_left_m),
                    "walk_right_m": q(run.section.walk_right_m),
                    "lane_offsets_m": run.section.lane_offsets_m().map(q),
                },
                "stations": run.stations.iter().map(|s| json!([
                    q(s.station_m), q(s.pos.x), q(s.pos.y), q(s.pos.z)
                ])).collect::<Vec<_>>(),
                "lane_centres": run.lane_centres.iter()
                    .map(|lane| lane.iter().map(point).collect::<Vec<_>>())
                    .collect::<Vec<_>>(),
                "carriageway_envelope": run.carriageway_polygon().iter().map(point).collect::<Vec<_>>(),
                "walk_spans_m": run.walk_spans_m,
                "curb_spans_m": run.curb_spans_m,
            })
        };
        let surfaces: Vec<_> = self
            .surfaces
            .iter()
            .map(|surface| {
                json!({
                    "id": surface.id,
                    "kind": surface.kind.label(),
                    "material_family": surface.kind.material_family(),
                    "level": surface.level.label(),
                    "level_y_m": q(surface.level_y_m),
                    "rect_xz": surface.rect.map(q),
                })
            })
            .collect();
        let mouth = &self.mouth;
        json!({
            "doc": "v027_slice_section_qa",
            "schema_version": 1,
            "slice": {
                "id": self.id,
                "block_id": self.block_id,
                "chunks": self.chunks.iter().map(|(cx, cz)| json!([cx, cz])).collect::<Vec<_>>(),
                "collector_edge_id": self.collector_edge_id,
                "service_edge_id": self.service_edge_id,
                "link_edge_id": self.link_edge_id,
                "junction_id": self.junction_id,
                "apron_id": self.apron_id,
            },
            "collector": self.collector.iter().map(&run_json).collect::<Vec<_>>(),
            "service": run_json(&self.service),
            "junction": {
                "junction_id": mouth.junction_id,
                "apron_id": mouth.apron_id,
                "level": mouth.level.label(),
                "apron_polygon": mouth.apron.iter().map(point).collect::<Vec<_>>(),
                "apron_instances": mouth.apron_instances,
                "curb_returns": mouth.curb_returns.iter().map(|ret| json!({
                    "id": ret.id,
                    "from_surface": ret.from_surface,
                    "to_surface": ret.to_surface,
                    "level": ret.level.label(),
                    "points": ret.points.iter().map(point).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
                "crossings": mouth.crossings.iter().map(|crossing| json!({
                    "id": crossing.id,
                    "from_surface": crossing.from_surface,
                    "to_surface": crossing.to_surface,
                    "level": crossing.level.label(),
                    "band": crossing.band.iter().map(point).collect::<Vec<_>>(),
                    "from_curb_m": q(crossing.from_curb_m),
                    "to_curb_m": q(crossing.to_curb_m),
                })).collect::<Vec<_>>(),
                "permitted_turns": mouth.permitted_turns.iter().map(|turn| json!({
                    "from_edge": turn.from_edge,
                    "to_edge": turn.to_edge,
                    "movement": turn.movement,
                })).collect::<Vec<_>>(),
            },
            "surfaces": surfaces,
            "minimap_polyline": self.minimap_polyline().iter().map(point).collect::<Vec<_>>(),
            "routing_edges": self.routing.iter().map(|edge| json!({
                "id": edge.id,
                "from_surface": edge.from_surface,
                "to_surface": edge.to_surface,
                "level": edge.level.label(),
                "mode": edge.mode,
                "status": edge.status,
                "points": edge.points.iter().map(point).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "hlod_ground": self.chunks.iter().map(|(cx, cz)| json!({
                "chunk": [cx, cz],
                "quads": self.hlod_ground(*cx, *cz).unwrap_or_default().iter().map(|quad| json!({
                    "surface_id": quad.surface_id,
                    "kind": quad.kind.label(),
                    "min": point(&quad.min),
                    "max": point(&quad.max),
                    "y_top_m": q(quad.y_top_m),
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        })
        .to_string()
    }
}

/// 2D separating-axis test between an oriented box and an axis-aligned rect.
fn obb_meets_rect(center: Vec2, half: Vec2, yaw_rad: f32, min: Vec2, max: Vec2) -> bool {
    let (sin, cos) = yaw_rad.sin_cos();
    let u = Vec2::new(cos, sin);
    let v = Vec2::new(-sin, cos);
    for axis in [Vec2::X, Vec2::Y, u, v] {
        let projected = center.dot(axis);
        let radius = half.x * u.dot(axis).abs() + half.y * v.dot(axis).abs();
        let a = min.dot(axis);
        let b = max.dot(axis);
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        if projected + radius < lo || projected - radius > hi {
            return false;
        }
    }
    true
}

/// Builds the one compiled slice.  Kept behind a `OnceLock` so every consumer
/// (mesh, ownership, HLOD, routing, QA) reads the same sampled run.
fn build_slice_section() -> SliceSection {
    // Collector, west reach: 7 m carriageway, 1 m granite kerb, 5 m walk on the
    // junction side and 4 m on the outer side.
    let west_section = CrossSection {
        carriageway_half_m: 3.5,
        curb_width_m: 1.0,
        curb_height_m: CURB_HEIGHT_M,
        walk_left_m: 5.0,
        walk_right_m: 4.0,
    };
    // South reach: same carriageway, the junction-side walk narrows to 3 m.
    let south_section = CrossSection {
        carriageway_half_m: 3.5,
        curb_width_m: 1.0,
        curb_height_m: CURB_HEIGHT_M,
        walk_left_m: 4.0,
        walk_right_m: 3.0,
    };
    // Service street: 6 m carriageway; the north walk belongs to the collector,
    // so only the 2 m workshop-side walk is emitted here.
    let service_section = CrossSection {
        carriageway_half_m: 3.0,
        curb_width_m: 0.0,
        curb_height_m: 0.0,
        walk_left_m: 2.0,
        walk_right_m: 0.0,
    };
    let collector = vec![
        sample_section_run(
            V027_COLLECTOR_EDGE_ID,
            SectionLevel::Ground,
            west_section,
            &[(600.0, 148.5), (649.0, 148.5)],
            [[0.0, 40.0], [0.0, 49.0]],
            [[0.0, 49.0], [0.0, 49.0]],
        ),
        sample_section_run(
            V027_COLLECTOR_EDGE_ID,
            SectionLevel::Ground,
            south_section,
            &[(652.5, 144.0), (652.5, 208.0)],
            [[20.0, 64.0], [0.0, 64.0]],
            [[20.0, 64.0], [0.0, 64.0]],
        ),
    ];
    let service = sample_section_run(
        V027_SERVICE_EDGE_ID,
        SectionLevel::Ground,
        service_section,
        &[(600.0, 161.0), (640.0, 161.0)],
        [[0.0, 40.0], [0.0, 0.0]],
        [[0.0, 0.0], [0.0, 0.0]],
    );
    let surfaces = slice_surfaces();
    // The mouth reports how many apron surfaces the block authored; the test
    // pins this at one so a second kerb pair can never be added silently.
    let apron_instances = surfaces
        .iter()
        .filter(|surface| {
            surface.kind == SectionSurfaceKind::Carriageway && surface.id.contains("apron")
        })
        .count();
    let mouth = JunctionMouth {
        junction_id: V027_JUNCTION_ID,
        apron_id: V027_APRON_ID,
        level: SectionLevel::Ground,
        apron: [
            Vec2::new(640.0, 153.0),
            Vec2::new(649.0, 153.0),
            Vec2::new(649.0, 164.0),
            Vec2::new(640.0, 164.0),
        ],
        apron_instances,
        curb_returns: vec![
            CurbReturn {
                id: "hk026:curb_return:wan_chai:r5_service_north",
                from_surface: "hk026:surface:wan_chai:sidewalk_south",
                to_surface: "hk026:surface:wan_chai:curb_south",
                points: quadratic_arc(
                    Vec2::new(640.0, 158.0),
                    Vec2::new(648.5, 158.0),
                    Vec2::new(649.0, 153.0),
                    6,
                ),
                level: SectionLevel::Ground,
            },
            CurbReturn {
                id: "hk026:curb_return:wan_chai:r5_service_south",
                from_surface: "hk026:surface:wan_chai:sidewalk_workshop_front",
                to_surface: "hk026:surface:wan_chai:sidewalk_west_vertical",
                points: quadratic_arc(
                    Vec2::new(640.0, 164.0),
                    Vec2::new(642.0, 164.6),
                    Vec2::new(644.0, 164.0),
                    4,
                ),
                level: SectionLevel::Ground,
            },
        ],
        crossings: vec![CrossingRamp {
            id: "hk026:crossing:wan_chai:r5_service_east",
            band: [
                Vec2::new(633.0, 158.0),
                Vec2::new(637.0, 158.0),
                Vec2::new(637.0, 164.0),
                Vec2::new(633.0, 164.0),
            ],
            from_surface: "hk026:surface:wan_chai:sidewalk_south",
            to_surface: "hk026:surface:wan_chai:sidewalk_workshop_front",
            level: SectionLevel::Ground,
            from_curb_m: DROPPED_CURB_M,
            to_curb_m: DROPPED_CURB_M,
        }],
        permitted_turns: vec![
            PermittedTurn {
                from_edge: V027_COLLECTOR_EDGE_ID,
                to_edge: V027_SERVICE_EDGE_ID,
                movement: "right",
            },
            PermittedTurn {
                from_edge: V027_SERVICE_EDGE_ID,
                to_edge: V027_COLLECTOR_EDGE_ID,
                movement: "right",
            },
        ],
    };
    let routing = vec![
        RoutingEdge {
            id: "road:hk026:edge:R5#slice_west",
            from_surface: "hk026:surface:wan_chai:carriageway_r5_west",
            to_surface: "hk026:surface:wan_chai:junction_apron_r5_service",
            level: SectionLevel::Ground,
            mode: "road",
            status: "staged",
            points: collector[0]
                .stations
                .iter()
                .map(SectionStation::plan)
                .collect(),
        },
        RoutingEdge {
            id: "road:hk026:edge:R5#slice_south",
            from_surface: "hk026:surface:wan_chai:junction_apron_r5_service",
            to_surface: "hk026:surface:wan_chai:carriageway_r5_east",
            level: SectionLevel::Ground,
            mode: "road",
            status: "staged",
            points: collector[1]
                .stations
                .iter()
                .map(SectionStation::plan)
                .collect(),
        },
        RoutingEdge {
            id: "road:hk026:edge:wan_chai:service_lane_east",
            from_surface: "hk026:surface:wan_chai:service_lane_east",
            to_surface: "hk026:surface:wan_chai:junction_apron_r5_service",
            level: SectionLevel::Ground,
            mode: "service",
            status: "slice_owned",
            points: service.stations.iter().map(SectionStation::plan).collect(),
        },
        RoutingEdge {
            id: "walk:hk026:crossing:wan_chai:r5_service_east",
            from_surface: "hk026:surface:wan_chai:sidewalk_south",
            to_surface: "hk026:surface:wan_chai:sidewalk_workshop_front",
            level: SectionLevel::Ground,
            mode: "walk",
            status: "slice_owned",
            points: vec![Vec2::new(635.0, 158.0), Vec2::new(635.0, 164.0)],
        },
        RoutingEdge {
            id: "walk:hk026:edge:wan_chai:valley_link",
            from_surface: "hk026:surface:wan_chai:upper_sidewalk_west",
            to_surface: "hk026:surface:wan_chai:upper_sidewalk_east",
            level: SectionLevel::Terrace,
            mode: "walk",
            status: "staged",
            points: vec![Vec2::new(620.0, 162.0), Vec2::new(648.0, 162.0)],
        },
    ];
    SliceSection {
        id: V027_SLICE_ID,
        block_id: "hk026:block:wan_chai:r5_service_east",
        chunks: V027_SLICE_CHUNKS,
        collector_edge_id: V027_COLLECTOR_EDGE_ID,
        service_edge_id: V027_SERVICE_EDGE_ID,
        link_edge_id: V027_LINK_EDGE_ID,
        junction_id: V027_JUNCTION_ID,
        apron_id: V027_APRON_ID,
        collector,
        service,
        mouth,
        surfaces,
        routing,
    }
}

fn quadratic_arc(a: Vec2, control: Vec2, b: Vec2, segments: usize) -> Vec<Vec2> {
    (0..=segments)
        .map(|index| {
            let t = index as f32 / segments as f32;
            let one = 1.0 - t;
            a * (one * one) + control * (2.0 * one * t) + b * (t * t)
        })
        .collect()
}

/// The 31 owned surfaces of the slice block.
///
/// Mirrors the Wave 0 contract row for row (id, kind, level, level height,
/// plan rectangle).  W0's JSON remains the canonical document; a build that
/// loads it will replace this table rather than re-deriving it.
fn slice_surfaces() -> Vec<SliceSurface> {
    vec![
        SliceSurface {
            id: "hk026:surface:wan_chai:carriageway_r5_east",
            kind: SectionSurfaceKind::Carriageway,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [649.0, 144.0, 656.0, 208.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:carriageway_r5_west",
            kind: SectionSurfaceKind::Carriageway,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [600.0, 145.0, 649.0, 152.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:curb_east_vertical",
            kind: SectionSurfaceKind::CurbFace,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [656.0, 144.0, 657.0, 208.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:curb_north",
            kind: SectionSurfaceKind::CurbFace,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [600.0, 144.0, 649.0, 145.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:curb_south",
            kind: SectionSurfaceKind::CurbFace,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [600.0, 152.0, 649.0, 153.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:curb_west_vertical",
            kind: SectionSurfaceKind::CurbFace,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [648.0, 164.0, 649.0, 208.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:junction_apron_r5_service",
            kind: SectionSurfaceKind::Carriageway,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [640.0, 153.0, 649.0, 164.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:megablock_north_residual",
            kind: SectionSurfaceKind::ResidualTerrain,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [600.0, 128.0, 664.0, 138.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:megablock_north_residual_e",
            kind: SectionSurfaceKind::ResidualTerrain,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [633.0, 138.0, 664.0, 140.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:megablock_north_residual_w",
            kind: SectionSurfaceKind::ResidualTerrain,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [600.0, 138.0, 627.0, 140.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:megablock_north_threshold",
            kind: SectionSurfaceKind::Threshold,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [627.0, 138.0, 633.0, 140.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:residual_east",
            kind: SectionSurfaceKind::ResidualTerrain,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [660.0, 144.0, 688.0, 208.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:residual_north_east",
            kind: SectionSurfaceKind::ResidualTerrain,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [664.0, 128.0, 688.0, 144.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:residual_south",
            kind: SectionSurfaceKind::ResidualTerrain,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [600.0, 196.0, 640.0, 208.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:residual_west_gap",
            kind: SectionSurfaceKind::ResidualTerrain,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [640.0, 164.0, 644.0, 208.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:service_lane_east",
            kind: SectionSurfaceKind::Carriageway,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [600.0, 158.0, 640.0, 164.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:sidewalk_east_vertical",
            kind: SectionSurfaceKind::Sidewalk,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [657.0, 144.0, 660.0, 208.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:sidewalk_north",
            kind: SectionSurfaceKind::Sidewalk,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [600.0, 140.0, 664.0, 144.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:sidewalk_south",
            kind: SectionSurfaceKind::Sidewalk,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [600.0, 153.0, 640.0, 158.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:sidewalk_west_vertical",
            kind: SectionSurfaceKind::Sidewalk,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [644.0, 164.0, 648.0, 208.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:sidewalk_workshop_front",
            kind: SectionSurfaceKind::Sidewalk,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [600.0, 164.0, 640.0, 166.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:upper_sidewalk_east",
            kind: SectionSurfaceKind::Sidewalk,
            level: SectionLevel::Terrace,
            level_y_m: 7.00,
            rect: [648.0, 160.0, 656.0, 164.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:upper_sidewalk_west",
            kind: SectionSurfaceKind::Sidewalk,
            level: SectionLevel::Terrace,
            level_y_m: 7.00,
            rect: [620.0, 160.0, 646.0, 164.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:upper_threshold_east",
            kind: SectionSurfaceKind::Threshold,
            level: SectionLevel::Terrace,
            level_y_m: 7.00,
            rect: [646.0, 160.0, 648.0, 164.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:valley_edge_open_space",
            kind: SectionSurfaceKind::PublicOpenSpace,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [592.0, 128.0, 600.0, 208.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:workshop_ground_threshold",
            kind: SectionSurfaceKind::Threshold,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [617.0, 166.0, 623.0, 168.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:workshop_residual_north",
            kind: SectionSurfaceKind::ResidualTerrain,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [600.0, 168.0, 640.0, 186.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:workshop_residual_se",
            kind: SectionSurfaceKind::ResidualTerrain,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [610.0, 186.0, 640.0, 196.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:workshop_residual_threshold_e",
            kind: SectionSurfaceKind::ResidualTerrain,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [623.0, 166.0, 640.0, 168.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:workshop_residual_threshold_w",
            kind: SectionSurfaceKind::ResidualTerrain,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [600.0, 166.0, 617.0, 168.0],
        },
        SliceSurface {
            id: "hk026:surface:wan_chai:workshop_service_yard",
            kind: SectionSurfaceKind::ServiceYard,
            level: SectionLevel::Ground,
            level_y_m: 0.10,
            rect: [600.0, 186.0, 610.0, 196.0],
        },
    ]
}

/// The compiled slice (built once).
pub fn v027_slice() -> &'static SliceSection {
    static SLICE: std::sync::OnceLock<SliceSection> = std::sync::OnceLock::new();
    SLICE.get_or_init(build_slice_section)
}

/// Meshes generated from the one sampled run: carriageway, footpaths, kerbs,
/// one junction apron and the crossing.  Staged: W0 adds these to the road draw
/// group when it retires the per-lane ribbons inside the slice envelope.
pub fn v027_slice_meshes() -> StreetMeshes {
    let slice = v027_slice();
    let mut asphalt = MeshAcc::default();
    let mut paving = MeshAcc::default();
    let mut curb = MeshAcc::default();
    // Wave-0 ground set tile metres: `asphalt_fine` 2.4 m,
    // `granite_pavers_running_bond` 2.4 m, `curb_granite` 2.0 m.
    let asphalt_tile = ground_tile_m(FacadeMaterial::WetHkAsphalt).expect("asphalt ground set");
    let paving_tile =
        ground_tile_m(FacadeMaterial::SidewalkPavingBlocks).expect("paving ground set");
    let curb_tile = ground_tile_m(FacadeMaterial::GraniteRetainingWall).expect("curb ground set");
    for run in slice
        .collector
        .iter()
        .chain(std::iter::once(&slice.service))
    {
        let y = run.level.y_m() + 0.001;
        for pair in run.stations.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            emit_section_band(
                &mut asphalt,
                a,
                b,
                -run.section.carriageway_half_m,
                run.section.carriageway_half_m,
                y,
                y,
                asphalt_tile,
            );
            for side in 0..2 {
                if !run.span_contains(&run.walk_spans_m, side, a.station_m)
                    || !run.span_contains(&run.walk_spans_m, side, b.station_m)
                {
                    continue;
                }
                let sign = if side == 0 { 1.0 } else { -1.0 };
                let inner = run.section.walk_inner_offset_m(side) * sign;
                let outer = run.section.walk_outer_offset_m(side) * sign;
                let top = y + run.section.curb_height_m;
                emit_section_band(&mut paving, a, b, inner, outer, top, top, paving_tile);
            }
            for side in 0..2 {
                if !run.span_contains(&run.curb_spans_m, side, a.station_m)
                    || !run.span_contains(&run.curb_spans_m, side, b.station_m)
                    || run.section.curb_width_m <= 0.0
                {
                    continue;
                }
                let sign = if side == 0 { 1.0 } else { -1.0 };
                let inner = run.section.carriageway_half_m * sign;
                let outer = run.section.walk_inner_offset_m(side) * sign;
                let top = y + run.section.curb_height_m;
                emit_section_band(&mut curb, a, b, inner, outer, top, top, curb_tile);
                let face = [
                    a.offset_at(inner, y),
                    b.offset_at(inner, y),
                    b.offset_at(inner, top),
                    a.offset_at(inner, top),
                ];
                curb.quad(
                    face,
                    [
                        Vec2::new(a.station_m / curb_tile, 0.0),
                        Vec2::new(b.station_m / curb_tile, 0.0),
                        Vec2::new(b.station_m / curb_tile, run.section.curb_height_m),
                        Vec2::new(a.station_m / curb_tile, run.section.curb_height_m),
                    ],
                    Vec3::new(
                        -run.stations[0].normal.x * sign,
                        0.0,
                        -run.stations[0].normal.y * sign,
                    ),
                    Vec3::new(run.stations[0].dir.x, 0.0, run.stations[0].dir.y),
                    Vec3::Y,
                );
            }
        }
    }
    // Junction apron: triangulated exactly once from the mouth polygon.
    let apron = slice.mouth.apron;
    let apron_y = slice.mouth.level.y_m() + 0.001;
    asphalt.quad(
        [
            Vec3::new(apron[0].x, apron_y, apron[0].y),
            Vec3::new(apron[1].x, apron_y, apron[1].y),
            Vec3::new(apron[2].x, apron_y, apron[2].y),
            Vec3::new(apron[3].x, apron_y, apron[3].y),
        ],
        [
            Vec2::new(apron[0].x / asphalt_tile, apron[0].y / asphalt_tile),
            Vec2::new(apron[1].x / asphalt_tile, apron[1].y / asphalt_tile),
            Vec2::new(apron[2].x / asphalt_tile, apron[2].y / asphalt_tile),
            Vec2::new(apron[3].x / asphalt_tile, apron[3].y / asphalt_tile),
        ],
        Vec3::Y,
        Vec3::X,
        Vec3::Z,
    );
    // Curb returns are kerb-top strips at walk height.
    let return_y = slice.mouth.level.y_m() + CURB_HEIGHT_M + 0.001;
    for ret in &slice.mouth.curb_returns {
        emit_polyline_strip(&mut curb, &ret.points, 0.5, return_y, curb_tile);
    }
    // The crossing is a dropped-kerb paving band at road level.
    for crossing in &slice.mouth.crossings {
        let band = crossing.band;
        let y = slice.mouth.level.y_m() + DROPPED_CURB_M + 0.001;
        paving.quad(
            [
                Vec3::new(band[0].x, y, band[0].y),
                Vec3::new(band[1].x, y, band[1].y),
                Vec3::new(band[2].x, y, band[2].y),
                Vec3::new(band[3].x, y, band[3].y),
            ],
            [
                Vec2::new(band[0].x / paving_tile, band[0].y / paving_tile),
                Vec2::new(band[1].x / paving_tile, band[1].y / paving_tile),
                Vec2::new(band[2].x / paving_tile, band[2].y / paving_tile),
                Vec2::new(band[3].x / paving_tile, band[3].y / paving_tile),
            ],
            Vec3::Y,
            Vec3::X,
            Vec3::Z,
        );
    }
    StreetMeshes {
        asphalt: asphalt.into_mesh(),
        paving: paving.into_mesh(),
        curb: curb.into_mesh(),
        bridge: CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        },
    }
}

fn emit_section_band(
    acc: &mut MeshAcc,
    a: SectionStation,
    b: SectionStation,
    inner: f32,
    outer: f32,
    y_a: f32,
    y_b: f32,
    uv_scale: f32,
) {
    acc.quad(
        [
            a.offset_at(inner, y_a),
            b.offset_at(inner, y_b),
            b.offset_at(outer, y_b),
            a.offset_at(outer, y_a),
        ],
        [
            Vec2::new(a.station_m / uv_scale, inner / uv_scale),
            Vec2::new(b.station_m / uv_scale, inner / uv_scale),
            Vec2::new(b.station_m / uv_scale, outer / uv_scale),
            Vec2::new(a.station_m / uv_scale, outer / uv_scale),
        ],
        Vec3::Y,
        Vec3::new(b.pos.x - a.pos.x, 0.0, b.pos.z - a.pos.z).normalize_or_zero(),
        Vec3::new(a.normal.x, 0.0, a.normal.y) * (outer - inner).signum(),
    );
}

fn emit_polyline_strip(acc: &mut MeshAcc, points: &[Vec2], half: f32, y: f32, uv_scale: f32) {
    for pair in points.windows(2) {
        let dir = (pair[1] - pair[0]).normalize_or_zero();
        let normal = Vec2::new(-dir.y, dir.x);
        let a = pair[0];
        let b = pair[1];
        acc.quad(
            [
                Vec3::new(a.x + normal.x * half, y, a.y + normal.y * half),
                Vec3::new(b.x + normal.x * half, y, b.y + normal.y * half),
                Vec3::new(b.x - normal.x * half, y, b.y - normal.y * half),
                Vec3::new(a.x - normal.x * half, y, a.y - normal.y * half),
            ],
            [
                Vec2::new(0.0, 0.0),
                Vec2::new(a.distance(b) / uv_scale, 0.0),
                Vec2::new(a.distance(b) / uv_scale, 1.0),
                Vec2::new(0.0, 1.0),
            ],
            Vec3::Y,
            Vec3::new(dir.x, 0.0, dir.y),
            Vec3::new(normal.x, 0.0, normal.y),
        );
    }
}

#[cfg(test)]
mod v027_section_tests {
    use super::*;

    fn upward_triangles(mesh: &CpuMesh) -> Vec<[Vec3; 3]> {
        mesh.indices
            .chunks_exact(3)
            .filter_map(|tri| {
                let p = [
                    Vec3::from(mesh.verts[tri[0] as usize].pos),
                    Vec3::from(mesh.verts[tri[1] as usize].pos),
                    Vec3::from(mesh.verts[tri[2] as usize].pos),
                ];
                let cross = (p[1] - p[0]).cross(p[2] - p[0]);
                // Generated ground quads wind either way depending on the run
                // direction; both windings are horizontal surfaces.
                (cross.y.abs() > 1e-6).then_some(p)
            })
            .collect()
    }

    fn covers(quad: [Vec3; 3], x: f32, z: f32) -> bool {
        let a = Vec2::new(quad[0].x, quad[0].z);
        let b = Vec2::new(quad[1].x, quad[1].z);
        let c = Vec2::new(quad[2].x, quad[2].z);
        let v0 = c - a;
        let v1 = b - a;
        let v2 = Vec2::new(x, z) - a;
        let den = v0.x * v1.y - v1.x * v0.y;
        if den.abs() < 1e-9 {
            return false;
        }
        let u = (v2.x * v1.y - v1.x * v2.y) / den;
        let v = (v0.x * v2.y - v2.x * v0.y) / den;
        u >= -0.02 && v >= -0.02 && u + v <= 1.02
    }

    #[test]
    fn slice_contract_has_one_owner_per_same_level_cell_and_one_apron() {
        let slice = v027_slice();
        assert_eq!(slice.surfaces.len(), 31, "published surface rows");
        let ids: std::collections::HashSet<_> =
            slice.surfaces.iter().map(|surface| surface.id).collect();
        assert_eq!(ids.len(), 31, "surface ids are unique");
        let kinds: std::collections::HashSet<_> =
            slice.surfaces.iter().map(|surface| surface.kind).collect();
        assert_eq!(kinds.len(), 7, "all seven kinds are represented");
        for kind in SectionSurfaceKind::ALL {
            assert!(
                slice.surfaces.iter().any(|surface| surface.kind == kind),
                "{} has no surface row",
                kind.label()
            );
        }
        // One apron for the intersection, no second kerb pair dressed as one.
        assert_eq!(slice.mouth.apron_instances, 1);
        assert_eq!(
            slice
                .surfaces
                .iter()
                .filter(|surface| surface.id.contains("apron"))
                .count(),
            1
        );
        // Same level may not have two exposed owners; a different level may.
        let street: Vec<_> = slice
            .surfaces
            .iter()
            .filter(|surface| surface.kind.is_street())
            .collect();
        for (index, a) in street.iter().enumerate() {
            for b in street.iter().skip(index + 1) {
                if a.level != b.level {
                    continue;
                }
                let overlap_x = a.max().x.min(b.max().x) - a.min().x.max(b.min().x);
                let overlap_z = a.max().y.min(b.max().y) - a.min().y.max(b.min().y);
                assert!(
                    overlap_x <= 1e-4 || overlap_z <= 1e-4,
                    "{} and {} share level {} plan cells",
                    a.id,
                    b.id,
                    a.level.label()
                );
            }
        }
        // The +7 m deck and the service street do overlap in plan.
        let ground = slice
            .surface_at(646.0, 162.0, SectionLevel::Ground)
            .expect("ground owner under the deck");
        let terrace = slice
            .surface_at(646.0, 162.0, SectionLevel::Terrace)
            .expect("terrace owner over the street");
        assert_eq!(ground.kind, SectionSurfaceKind::Carriageway);
        assert_eq!(terrace.kind, SectionSurfaceKind::Sidewalk);
        assert_ne!(ground.level, terrace.level);
    }

    #[test]
    fn lane_centres_sit_on_the_supported_carriageway() {
        let slice = v027_slice();
        let meshes = v027_slice_meshes();
        let asphalt = upward_triangles(&meshes.asphalt);
        let mut checked = 0usize;
        for run in slice
            .collector
            .iter()
            .chain(std::iter::once(&slice.service))
        {
            for lane in &run.lane_centres {
                for point in lane {
                    let owner = slice
                        .surface_at(point.x, point.y, SectionLevel::Ground)
                        .unwrap_or_else(|| {
                            panic!("{} lane centre {point:?} has no surface", run.edge_id)
                        });
                    assert_eq!(
                        owner.kind,
                        SectionSurfaceKind::Carriageway,
                        "{} lane centre {point:?} is owned by {}",
                        run.edge_id,
                        owner.id
                    );
                    let claimed = slice
                        .claims_at(point.x, point.y, run.level.y_m())
                        .expect("lane centre has a same-level street owner");
                    assert!(claimed.kind.is_street());
                    assert!(
                        asphalt.iter().any(|tri| covers(*tri, point.x, point.y)),
                        "{} lane centre {point:?} is not on a generated carriageway triangle",
                        run.edge_id
                    );
                    checked += 1;
                }
            }
        }
        assert!(checked > 200, "checked only {checked} lane centre samples");
    }

    #[test]
    fn crossing_is_a_complete_supported_walk_not_an_xz_intersection() {
        let slice = v027_slice();
        assert_eq!(slice.mouth.crossings.len(), 1, "one crossing at the mouth");
        let crossing = &slice.mouth.crossings[0];
        // Both ends resolve to a named footpath at the crossing's level.
        let from = slice
            .surfaces
            .iter()
            .find(|surface| surface.id == crossing.from_surface)
            .expect("crossing start surface");
        let to = slice
            .surfaces
            .iter()
            .find(|surface| surface.id == crossing.to_surface)
            .expect("crossing end surface");
        assert_eq!(from.kind, SectionSurfaceKind::Sidewalk);
        assert_eq!(to.kind, SectionSurfaceKind::Sidewalk);
        assert_eq!(from.level, crossing.level);
        assert_eq!(to.level, crossing.level);
        // Dropped kerbs on both ends, not a 0.12 m step into a carriageway.
        assert!((crossing.from_curb_m - DROPPED_CURB_M).abs() < 1e-6);
        assert!((crossing.to_curb_m - DROPPED_CURB_M).abs() < 1e-6);
        // Walking the band is supported at every sample: this is a route, not a
        // plan overlap of two rectangles.
        let x = 635.0;
        let mut z = 157.5_f32;
        while z <= 164.5 {
            let owner = slice
                .surface_at(x, z, SectionLevel::Ground)
                .unwrap_or_else(|| panic!("crossing gap at z={z}"));
            assert!(
                matches!(
                    owner.kind,
                    SectionSurfaceKind::Sidewalk | SectionSurfaceKind::Carriageway
                ),
                "crossing sample z={z} lands on {}",
                owner.id
            );
            z += 0.25;
        }
        let start = slice.surface_at(x, 157.5, SectionLevel::Ground).unwrap();
        let end = slice.surface_at(x, 164.5, SectionLevel::Ground).unwrap();
        assert_eq!(start.id, crossing.from_surface);
        assert_eq!(end.id, crossing.to_surface);
        // The routing graph carries the same connection at the same level.
        let edge = slice
            .routing
            .iter()
            .find(|edge| edge.id.ends_with(crossing.id))
            .expect("crossing routing edge");
        assert_eq!(edge.from_surface, crossing.from_surface);
        assert_eq!(edge.to_surface, crossing.to_surface);
        assert_eq!(edge.level, SectionLevel::Ground);
    }

    #[test]
    fn false_cross_deck_turn_is_rejected() {
        let mouth = &v027_slice().mouth;
        assert!(mouth.permits_turn(
            V027_SERVICE_EDGE_ID,
            SectionLevel::Ground,
            V027_COLLECTOR_EDGE_ID,
            SectionLevel::Ground
        ));
        assert!(mouth.permits_turn(
            V027_COLLECTOR_EDGE_ID,
            SectionLevel::Ground,
            V027_SERVICE_EDGE_ID,
            SectionLevel::Ground
        ));
        // The +7.0 m link crosses the service street in plan; turning onto it
        // from the street (or off it) is a cross-deck movement and is illegal.
        assert!(!mouth.permits_turn(
            V027_LINK_EDGE_ID,
            SectionLevel::Terrace,
            V027_SERVICE_EDGE_ID,
            SectionLevel::Ground
        ));
        assert!(!mouth.permits_turn(
            V027_SERVICE_EDGE_ID,
            SectionLevel::Ground,
            V027_LINK_EDGE_ID,
            SectionLevel::Terrace
        ));
        // Same edge, one level up, is not a declared movement either.
        assert!(!mouth.permits_turn(
            V027_COLLECTOR_EDGE_ID,
            SectionLevel::Terrace,
            V027_SERVICE_EDGE_ID,
            SectionLevel::Ground
        ));
        assert!(!mouth.permits_turn(
            V027_COLLECTOR_EDGE_ID,
            SectionLevel::Ground,
            V027_COLLECTOR_EDGE_ID,
            SectionLevel::Ground
        ));
    }

    #[test]
    fn junction_apron_is_triangulated_exactly_once() {
        let slice = v027_slice();
        let meshes = v027_slice_meshes();
        let apron = slice.mouth.apron;
        let inside = |p: Vec2| {
            p.x >= 640.0 - 0.01 && p.x <= 649.0 + 0.01 && p.y >= 153.0 - 0.01 && p.y <= 164.0 + 0.01
        };
        let apron_tris: Vec<_> = upward_triangles(&meshes.asphalt)
            .into_iter()
            .filter(|tri| tri.iter().all(|p| inside(Vec2::new(p.x, p.z))))
            .collect();
        assert_eq!(
            apron_tris.len(),
            2,
            "the apron must be one triangulated quad, found {}",
            apron_tris.len()
        );
        assert_eq!(apron.len(), 4);
        assert!(inside(apron[0]) && inside(apron[2]));
        // The apron is counted once in the ownership table as well.
        assert_eq!(slice.mouth.apron_instances, 1);
        assert_eq!(slice.mouth.apron_id, V027_APRON_ID);
    }

    #[test]
    fn minimap_and_routing_are_exported_from_the_same_sampled_run() {
        let slice = v027_slice();
        let polyline = slice.minimap_polyline();
        assert!(polyline.len() > 100, "minimap polyline too short");
        for point in &polyline {
            let nearest = slice
                .collector
                .iter()
                .flat_map(|run| run.stations.iter())
                .map(|station| station.plan().distance(*point))
                .fold(f32::MAX, f32::min);
            assert!(
                nearest <= 1.0,
                "minimap point {point:?} is {nearest:.2} m off the sampled run"
            );
        }
        let west = &slice.routing[0];
        let south = &slice.routing[1];
        assert_eq!(
            west.points,
            slice.collector[0]
                .stations
                .iter()
                .map(SectionStation::plan)
                .collect::<Vec<_>>()
        );
        assert_eq!(
            south.points,
            slice.collector[1]
                .stations
                .iter()
                .map(SectionStation::plan)
                .collect::<Vec<_>>()
        );
        // R5 and the +7 m link stay staged; the service street is slice-owned.
        assert!(
            slice
                .routing
                .iter()
                .filter(|edge| edge.id.contains("R5"))
                .all(|edge| edge.status == "staged")
        );
        let link = slice
            .routing
            .iter()
            .find(|edge| edge.level == SectionLevel::Terrace)
            .expect("staged terrace link");
        assert_eq!(link.status, "staged");
        assert_eq!(link.mode, "walk");
    }

    #[test]
    fn same_level_walks_are_suppressed_and_cross_level_walks_survive() {
        // Two lanes crossing at the same level keep the 2 m conflict guard.
        let flat = [
            LanePath {
                points: &[Vec3::new(600.0, 0.1, 158.0), Vec3::new(620.0, 0.1, 158.0)],
                width_m: 4.0,
                elevated: false,
                surface_offset_m: 0.001,
            },
            LanePath {
                points: &[Vec3::new(610.0, 0.1, 148.0), Vec3::new(610.0, 0.1, 168.0)],
                width_m: 4.0,
                elevated: false,
                surface_offset_m: 0.002,
            },
        ];
        let flat_meshes = build_lane_meshes(&flat);
        // A deck 7 m above the street must not suppress the street's walk.
        let deck = [
            LanePath {
                points: &[Vec3::new(600.0, 0.1, 158.0), Vec3::new(620.0, 0.1, 158.0)],
                width_m: 4.0,
                elevated: false,
                surface_offset_m: 0.001,
            },
            LanePath {
                points: &[Vec3::new(610.0, 7.0, 158.0), Vec3::new(610.0, 7.0, 178.0)],
                width_m: 4.0,
                elevated: true,
                surface_offset_m: 0.002,
            },
        ];
        let deck_meshes = build_lane_meshes(&deck);
        assert!(
            deck_meshes.paving.verts.len() > flat_meshes.paving.verts.len(),
            "a deck at +7 m still suppressed the street footpath: {} vs {}",
            deck_meshes.paving.verts.len(),
            flat_meshes.paving.verts.len()
        );
        assert!(
            deck_meshes.asphalt.verts.len() == flat_meshes.asphalt.verts.len(),
            "asphalt must not change with the level guard"
        );
    }

    #[test]
    fn qa_geometry_exports_one_sampled_run() {
        let json = v027_slice().qa_json();
        let value: serde_json::Value = serde_json::from_str(&json).expect("QA export parses");
        assert_eq!(value["slice"]["id"], V027_SLICE_ID);
        assert_eq!(value["surfaces"].as_array().unwrap().len(), 31);
        assert_eq!(value["junction"]["apron_instances"], 1);
        assert_eq!(value["collector"].as_array().unwrap().len(), 2);
        assert!(value["minimap_polyline"].as_array().unwrap().len() > 100);
        assert_eq!(value["hlod_ground"].as_array().unwrap().len(), 2);
        // Print for the shared-disk bundle when run with --nocapture.
        println!("{json}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STRAIGHT: [(f32, f32); 2] = [(-256.0, -12.0), (-128.0, -12.0)];
    const GRADE: [GradeKey; 5] = [
        GradeKey {
            station_m: 0.0,
            height_m: 0.0,
        },
        GradeKey {
            station_m: 40.0,
            height_m: 0.0,
        },
        GradeKey {
            station_m: 45.4,
            height_m: 0.45,
        },
        GradeKey {
            station_m: 70.0,
            height_m: 0.45,
        },
        GradeKey {
            station_m: 75.4,
            height_m: 0.0,
        },
    ];
    const BRIDGES: [BridgeSpec; 1] = [BridgeSpec {
        id: "test_bridge",
        station_m: 24.0,
        clearance_m: 6.4,
        thickness_m: 0.5,
        width_m: 3.2,
        span_m: 18.0,
        pier_offsets_m: &[-7.6, 7.6],
    }];

    fn straight() -> Street {
        Street::new(StreetSpec {
            id: "test_street",
            label: "Test street",
            points: &STRAIGHT,
            half_carriageway_m: 6.55,
            walk_m: WALK_WIDTH_M,
            bay_m: FRONTAGE_BAY_M,
            walk_sides: WalkSides::Both,
            crossfall_pct: 0.0,
            trim_start_m: 6.0,
            trim_end_m: 8.0,
            grade: &GRADE,
            dropped_crossings: &[(50.0, 54.0)],
            bridges: &BRIDGES,
        })
    }

    #[test]
    fn cumulative_arc_length_is_monotonic_and_matches_the_polyline() {
        let street = straight();
        assert!((street.length_m() - 128.0).abs() < 1e-3);
        assert!((street.start_station_m() - 6.0).abs() < 1e-3);
        assert!((street.end_station_m() - 120.0).abs() < 1e-3);
        assert!((street.kept_length_m() - 114.0).abs() < 1e-3);
        let mut previous = -1.0;
        for station in street.station_steps() {
            assert!(station > previous);
            previous = station;
        }
        let frame = street.sample(40.0);
        assert!((frame.pos.y - -12.0).abs() < 1e-4);
        assert!((frame.pos.x - -216.0).abs() < 1e-3);
        assert!((frame.yaw_rad).abs() < 1e-4);
    }

    #[test]
    fn intersections_are_trimmed_instead_of_overlapped() {
        let street = straight();
        // The first 6 m and the last 8 m belong to the junction owners.
        assert!((street.sample(0.0).pos.x - -256.0).abs() < 1e-3);
        assert!(
            street
                .street_surface(Vec3::new(-253.0, 0.1, -12.0))
                .is_none()
        );
        assert!(
            street
                .street_surface(Vec3::new(-249.0, 0.1, -12.0))
                .is_some()
        );
        assert!(
            street
                .street_surface(Vec3::new(-133.0, 0.1, -12.0))
                .is_none()
        );
        assert!(
            street
                .street_surface(Vec3::new(-137.0, 0.1, -12.0))
                .is_some()
        );
        assert!((street.outer_half_m() - (6.55 + 0.15 + 2.4 + 2.0)).abs() < 1e-4);
    }

    #[test]
    fn section_heights_and_ground_query_agree_with_every_collider() {
        let street = straight();
        let colliders = street.colliders();
        let mut walked = 0;
        for collider in &colliders {
            if collider.layer != StreetLayer::Street {
                continue;
            }
            let top = collider.center.y + collider.half.y;
            let query = street
                .street_surface(collider.center)
                .unwrap_or_else(|| panic!("collider at {:?} has no ground query", collider.center));
            assert!(
                (top - query).abs() <= COLLIDER_HEIGHT_EPS_M,
                "{} collider top {top} vs query {query}",
                collider.kind.label()
            );
            walked += 1;
        }
        assert!(walked > 0);
        // Carriageway query, curb query and bay query are all the same grade.
        for x in [-240.0_f32, -216.0, -180.0, -140.0] {
            let road = street.street_surface(Vec3::new(x, 0.1, -12.0)).unwrap();
            let walk = street
                .street_surface(Vec3::new(x, 0.1, -12.0 + 6.55 + 0.15 + 1.2))
                .unwrap();
            assert!((walk - road - CURB_HEIGHT_M).abs() < 1e-4);
        }
        // The raised table is a 1:12 ramp shared by tyres and feet.
        let mut grade_steps = Vec::new();
        let mut station = 40.0;
        while station <= 76.0 {
            grade_steps.push(street.height_at_station(station));
            station += 0.5;
        }
        for pair in grade_steps.windows(2) {
            assert!(
                (pair[1] - pair[0]).abs() <= 0.05,
                "ramp step {} exceeds 5 cm",
                (pair[1] - pair[0]).abs()
            );
        }
        assert!((street.height_at_station(45.4) - 0.45).abs() < 1e-4);
    }

    #[test]
    fn dropped_crossing_removes_the_curb_rise() {
        let street = straight();
        assert!(street.is_dropped_crossing(52.0));
        assert!(!street.is_dropped_crossing(20.0));
        let normal = street.walk_height_at_station(20.0) - street.height_at_station(20.0);
        let dropped = street.walk_height_at_station(52.0) - street.height_at_station(52.0);
        assert!((normal - CURB_HEIGHT_M).abs() < 1e-4);
        assert!((dropped - DROPPED_CURB_M).abs() < 1e-4);
        assert!(dropped < normal);
    }

    #[test]
    fn bridge_is_a_separate_layer_over_the_street() {
        let street = straight();
        let deck = street.bridges().first().expect("deck");
        assert!((deck.deck_top_m() - (6.4 + 0.0)).abs() < 1e-3);
        let on_bridge = Vec3::new(deck.center.x, 0.1, deck.center.z);
        assert_eq!(
            street.surface_height(on_bridge, StreetLayer::Street),
            Some(0.0)
        );
        assert_eq!(
            street.surface_height(on_bridge, StreetLayer::Bridge),
            Some(deck.deck_top_m())
        );
        let off_bridge = Vec3::new(deck.center.x, 0.1, deck.center.z + 30.0);
        assert!(
            street
                .surface_height(off_bridge, StreetLayer::Bridge)
                .is_none()
        );
        // The deck hangs above the carriageway instead of replacing it.
        let deck_colliders: Vec<_> = street
            .colliders()
            .into_iter()
            .filter(|collider| collider.layer == StreetLayer::Bridge)
            .collect();
        assert!(
            deck_colliders
                .iter()
                .any(|collider| collider.kind == StreetColliderKind::BridgeDeck)
        );
        for collider in deck_colliders {
            let bottom = collider.center.y - collider.half.y;
            if collider.kind == StreetColliderKind::BridgeDeck {
                assert!(bottom > 5.0, "deck bottom {bottom} is not above traffic");
            }
        }
    }

    #[test]
    fn metre_uvs_carry_across_chunk_boundaries() {
        let street = straight();
        let meshes = street.build_meshes();
        assert!(meshes.tri_count() > 0);
        let mut min_u = f32::MAX;
        let mut max_u = f32::MIN;
        for vertex in &meshes.asphalt.verts {
            min_u = min_u.min(vertex.uv[0]);
            max_u = max_u.max(vertex.uv[0]);
        }
        assert!(min_u >= 0.0);
        // u = station / asphalt repeat, so the ribbon spans (end - start) / repeat.
        let repeat = street_repeat(FacadeMaterial::WetHkAsphalt);
        assert!(
            (max_u - min_u - street.kept_length_m() / repeat.x).abs() < 0.6,
            "run of {} m spans {} asphalt repeats, expected {}",
            street.kept_length_m(),
            max_u - min_u,
            street.kept_length_m() / repeat.x
        );
        for vertex in &meshes.asphalt.verts {
            assert!(Vec3::from(vertex.normal).y > 0.9, "road normal is not up");
        }
    }

    #[test]
    fn curved_centreline_reports_a_finite_turn_radius() {
        let curved = Street::new(StreetSpec {
            id: "curved",
            label: "Curved",
            points: &[
                (-256.0, -12.0),
                (-216.0, -13.5),
                (-190.0, -17.0),
                (-160.0, -14.5),
                (-128.0, -12.0),
            ],
            half_carriageway_m: 6.55,
            walk_m: WALK_WIDTH_M,
            bay_m: FRONTAGE_BAY_M,
            walk_sides: WalkSides::Both,
            crossfall_pct: 0.0,
            trim_start_m: 6.0,
            trim_end_m: 8.0,
            grade: &[],
            dropped_crossings: &[],
            bridges: &[],
        });
        let radius = curved.min_turn_radius_m();
        assert!(radius.is_finite());
        assert!(
            radius > MIN_TURN_RADIUS_M,
            "turn radius {radius} is tighter than the vehicle envelope"
        );
        // A greybox polyline kinks at its control points; the envelope metric is
        // the turn radius, and no kink may exceed 15 degrees per 4 m sample.
        assert!(curved.max_tangent_step_deg() < 15.0);
    }

    #[test]
    fn zero_length_segments_never_produce_nan() {
        let street = Street::new(StreetSpec {
            id: "duplicate",
            label: "Duplicate point",
            points: &[(-128.0, -12.0), (-128.0, -12.0), (-100.0, -12.0)],
            half_carriageway_m: 4.0,
            walk_m: MIN_WALK_WIDTH_M,
            bay_m: 0.0,
            walk_sides: WalkSides::Both,
            crossfall_pct: 0.0,
            trim_start_m: 0.0,
            trim_end_m: 0.0,
            grade: &[],
            dropped_crossings: &[],
            bridges: &[],
        });
        assert!((street.length_m() - 28.0).abs() < 1e-3);
        for frame in street.station_steps().iter().map(|s| street.sample(*s)) {
            assert!(frame.pos.is_finite());
            assert!(frame.dir.is_finite());
        }
        assert_eq!(
            street.street_surface(Vec3::new(-128.0, 0.0, -12.0)),
            Some(0.0)
        );
    }

    #[test]
    fn crossfall_crowns_the_carriageway_and_zero_keeps_the_flat_section() {
        let flat = straight();
        assert_eq!(flat.crossfall_drop_m(4.0), 0.0);
        let road = flat.street_surface(Vec3::new(-216.0, 0.0, -12.0)).unwrap();
        assert!((road - flat.height_at_station(40.0)).abs() < 1e-4);

        let crowned = Street::new(StreetSpec {
            id: "crowned",
            label: "Crowned",
            points: &STRAIGHT,
            half_carriageway_m: 5.0,
            walk_m: WALK_WIDTH_M,
            bay_m: FRONTAGE_BAY_M,
            walk_sides: WalkSides::Both,
            crossfall_pct: 2.0,
            trim_start_m: 0.0,
            trim_end_m: 0.0,
            grade: &[],
            dropped_crossings: &[],
            bridges: &[],
        });
        let crown = crowned.sample(40.0).pos;
        let centre = crowned
            .street_surface(Vec3::new(crown.x, 0.0, crown.y))
            .unwrap();
        let (station, _) = crowned.project(Vec2::new(crown.x, crown.y));
        let edge = crowned.road_height_at_station(station, 5.0);
        assert!((centre - edge - 0.10).abs() < 1e-4);
        // The collider top is read back from the same query at the box centre.
        for collider in crowned.colliders() {
            if collider.kind != StreetColliderKind::Carriageway {
                continue;
            }
            let top = collider.center.y + collider.half.y;
            let query = crowned.street_surface(collider.center).unwrap();
            assert!((top - query).abs() <= COLLIDER_HEIGHT_EPS_M);
        }
    }

    #[test]
    fn curvature_reports_straight_as_infinite_and_a_bend_as_finite() {
        let flat = straight();
        assert!(flat.curvature_radius_m(60.0).is_infinite());
        let curved = Street::new(StreetSpec {
            id: "curved_measure",
            label: "Curved measure",
            points: &[
                (-256.0, -12.0),
                (-216.0, -13.5),
                (-190.0, -17.0),
                (-160.0, -14.5),
                (-128.0, -12.0),
            ],
            half_carriageway_m: 6.55,
            walk_m: WALK_WIDTH_M,
            bay_m: FRONTAGE_BAY_M,
            walk_sides: WalkSides::Both,
            crossfall_pct: 0.0,
            trim_start_m: 6.0,
            trim_end_m: 8.0,
            grade: &[],
            dropped_crossings: &[],
            bridges: &[],
        });
        assert!(
            curved
                .curvature_radius_m(curved.length_m() * 0.5)
                .is_finite()
        );
    }

    #[test]
    fn walk_sides_controls_footpath_colliders_and_mesh_sides() {
        let one_sided = Street::new(StreetSpec {
            id: "one_sided",
            label: "One sided",
            points: &STRAIGHT,
            half_carriageway_m: 5.0,
            walk_m: WALK_WIDTH_M,
            bay_m: FRONTAGE_BAY_M,
            walk_sides: WalkSides::Left,
            crossfall_pct: 0.0,
            trim_start_m: 0.0,
            trim_end_m: 0.0,
            grade: &[],
            dropped_crossings: &[],
            bridges: &[],
        });
        let colliders = one_sided.colliders();
        let walk_colliders = colliders
            .iter()
            .filter(|collider| collider.kind == StreetColliderKind::Walk)
            .count();
        let carriage_colliders = colliders
            .iter()
            .filter(|collider| collider.kind == StreetColliderKind::Carriageway)
            .count();
        assert!(carriage_colliders > 0);
        assert_eq!(walk_colliders, carriage_colliders);
        assert!(!one_sided.spec.walk_sides.has(-1.0));
    }

    /// One lane ribbon from `points`, used by the tangent and deck-UV tests.
    fn lane_ribbon(points: &[Vec3], elevated: bool) -> StreetMeshes {
        build_lane_meshes(&[LanePath {
            points,
            width_m: 7.0,
            elevated,
            surface_offset_m: 0.0,
        }])
    }

    /// The tangent of a ribbon vertex must follow the run, not world +X.
    ///
    /// Applied to carriageway, paving, curb and soffit quads, whose U axis is the
    /// station on every face — flat, vertical or downward. Deck box faces are
    /// excluded because `push_deck` numbers U along its own box axis.
    fn assert_tangent_follows_run(vertices: &[Vertex], along: Vec3, label: &str) {
        let along = along.normalize();
        assert!(!vertices.is_empty(), "{label}: no vertices");
        for vertex in vertices {
            let tangent = Vec3::new(vertex.tangent[0], vertex.tangent[1], vertex.tangent[2]);
            assert!(
                tangent.normalize().dot(along) > 0.999,
                "{label}: tangent {:?} is not the run direction {along:?}",
                vertex.tangent
            );
            let normal = Vec3::new(vertex.normal[0], vertex.normal[1], vertex.normal[2]);
            let bitangent = normal.cross(tangent) * vertex.tangent[3];
            assert!(
                bitangent.length() > 0.5 && bitangent.normalize().dot(along).abs() < 1e-3,
                "{label}: bitangent {bitangent:?} is not perpendicular to the run"
            );
        }
    }

    /// A carriageway's V axis runs from the left edge to the right edge, so the
    /// reconstructed bitangent must be `(-T.z, 0, T.x)` with `w = -1`. Paving
    /// mirrors on its opposite side, so it is deliberately not asserted here.
    fn assert_carriageway_handedness(vertices: &[Vertex], along: Vec3, label: &str) {
        let along = along.normalize();
        let expected = Vec3::new(-along.z, 0.0, along.x);
        let mut checked = 0;
        for vertex in vertices {
            let tangent = Vec3::new(vertex.tangent[0], vertex.tangent[1], vertex.tangent[2]);
            let normal = Vec3::new(vertex.normal[0], vertex.normal[1], vertex.normal[2]);
            if normal.y.abs() < 0.9 {
                continue;
            }
            assert_eq!(vertex.tangent[3], -1.0, "{label}: expected w = -1");
            let bitangent = normal.cross(tangent) * vertex.tangent[3];
            assert!(
                bitangent.normalize().dot(expected) > 0.999,
                "{label}: bitangent {bitangent:?} does not run across the carriageway {expected:?}"
            );
            checked += 1;
        }
        assert!(checked > 0, "{label}: no carriageway face was checked");
    }

    /// v0.2.7 A2 defect 3: `MeshAcc::vertex` hardcoded `[1,0,0,1]` for every
    /// carriageway, curb, walk, deck and pier vertex, so a normal map was rotated
    /// 90 degrees and mirrored on any road that does not run along X.
    #[test]
    fn z_running_carriageway_tangent_follows_the_run() {
        let points = [Vec3::new(10.0, 0.0, -30.0), Vec3::new(10.0, 0.0, 30.0)];
        let meshes = lane_ribbon(&points, false);
        assert_tangent_follows_run(&meshes.asphalt.verts, Vec3::Z, "asphalt +Z");
        assert_tangent_follows_run(&meshes.paving.verts, Vec3::Z, "paving +Z");
        assert_tangent_follows_run(&meshes.curb.verts, Vec3::Z, "curb +Z");
        assert_carriageway_handedness(&meshes.asphalt.verts, Vec3::Z, "asphalt +Z");
    }

    /// A diagonal run must rotate the tangent with it, not fall back to a world axis.
    #[test]
    fn diagonal_carriageway_tangent_follows_the_run() {
        let run = Vec3::new(28.0, 0.0, -28.0);
        let points = [Vec3::new(-14.0, 0.0, 14.0), Vec3::new(14.0, 0.0, -14.0)];
        let meshes = lane_ribbon(&points, false);
        assert_tangent_follows_run(&meshes.asphalt.verts, run, "asphalt diagonal");
        assert_tangent_follows_run(&meshes.paving.verts, run, "paving diagonal");
        assert_carriageway_handedness(&meshes.asphalt.verts, run, "asphalt diagonal");
    }

    /// A deck and its piers must keep the same run-aligned tangent as the road.
    #[test]
    fn elevated_deck_tangent_follows_the_run() {
        let points = [Vec3::new(0.0, 6.0, -40.0), Vec3::new(0.0, 6.0, 40.0)];
        let meshes = lane_ribbon(&points, true);
        assert!(!meshes.bridge.verts.is_empty());
        // Two fascia quads, then the underside: the soffit carries the run.
        let underside = &meshes.bridge.verts[8..12];
        assert_tangent_follows_run(underside, Vec3::Z, "deck underside +Z");
        for vertex in underside {
            assert_eq!(
                vertex.tangent[3], -1.0,
                "soffit bitangent must point across the deck"
            );
        }
    }

    /// v0.2.7 A2 defect 4: the curb face repeated every 4 m along and every 1 m
    /// up, a 4:1 stretch on a 0.12 m face.
    #[test]
    fn curb_face_uses_the_same_metre_repeat_on_both_axes() {
        let points = [Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 20.0)];
        let meshes = lane_ribbon(&points, false);
        let v_min = meshes
            .curb
            .verts
            .iter()
            .map(|vertex| vertex.uv[1])
            .fold(f32::INFINITY, f32::min);
        let v_max = meshes
            .curb
            .verts
            .iter()
            .map(|vertex| vertex.uv[1])
            .fold(f32::NEG_INFINITY, f32::max);
        let span = v_max - v_min;
        let repeat = street_repeat(FacadeMaterial::GraniteRetainingWall);
        let expected = CURB_HEIGHT_M / repeat.y;
        assert!(
            (span - expected).abs() < 1e-4,
            "curb V spans {span} across a {CURB_HEIGHT_M} m face; expected {expected} \
             for a {} m repeat",
            repeat.y
        );
    }

    /// v0.2.7 A2 defect 4: `push_deck` mapped one whole repeat across every box
    /// face, so a 30 m deck carried a single tile.
    #[test]
    fn deck_faces_use_metre_uvs_not_one_repeat_per_face() {
        let mut out = MeshAcc::default();
        let half = Vec3::new(28.0, 0.5, 2.4);
        push_deck(&mut out, Vec3::ZERO, half, Quat::IDENTITY);
        // The top face is the second quad in emission order: axis 1, sign +1.
        let top = &out.verts[8..12];
        let u_span = top
            .iter()
            .map(|vertex| vertex.uv[0])
            .fold(f32::NEG_INFINITY, f32::max)
            - top
                .iter()
                .map(|vertex| vertex.uv[0])
                .fold(f32::INFINITY, f32::min);
        let v_span = top
            .iter()
            .map(|vertex| vertex.uv[1])
            .fold(f32::NEG_INFINITY, f32::max)
            - top
                .iter()
                .map(|vertex| vertex.uv[1])
                .fold(f32::INFINITY, f32::min);
        let repeat = street_repeat(FacadeMaterial::CorrugatedRollShutter);
        assert!(
            (u_span - (2.0 * half.x) / repeat.x).abs() < 1e-4,
            "deck U spans {u_span}; a {} m deck needs {} repeats",
            2.0 * half.x,
            (2.0 * half.x) / repeat.x
        );
        assert!(
            (v_span - (2.0 * half.z) / repeat.y).abs() < 1e-4,
            "deck V spans {v_span}; a {} m deck depth needs {} repeats",
            2.0 * half.z,
            (2.0 * half.z) / repeat.y
        );
    }

    /// The footway and the 122 m plate are the same family, so they must resolve
    /// the same paver.  v0.2.7 W1: the walk was 4 x 2 m and the plate 3.6 x 3.6 m.
    #[test]
    fn walk_paving_uses_the_family_extent_not_a_local_repeat() {
        let points = [Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 40.0)];
        let meshes = lane_ribbon(&points, false);
        let repeat = street_repeat(FacadeMaterial::SidewalkPavingBlocks);
        let u_span = meshes
            .paving
            .verts
            .iter()
            .map(|vertex| vertex.uv[0])
            .fold(f32::NEG_INFINITY, f32::max)
            - meshes
                .paving
                .verts
                .iter()
                .map(|vertex| vertex.uv[0])
                .fold(f32::INFINITY, f32::min);
        assert!(
            (u_span - 40.0 / repeat.x).abs() < 1e-3,
            "a 40 m walk spans {u_span} paver repeats, expected {}",
            40.0 / repeat.x
        );
        // v0.3.1 P0E: the footway binds the Wave-0 `granite_pavers_running_bond`
        // set, whose manifest tile is 2.4 m on both axes (square).
        assert_eq!(
            ground_set_for(FacadeMaterial::SidewalkPavingBlocks),
            Some("granite_pavers_running_bond")
        );
        assert!((repeat.x - 2.4).abs() < 1e-6 && (repeat.y - 2.4).abs() < 1e-6);
        assert!(
            (repeat.x - repeat.y).abs() < 1e-6,
            "the ground set tile is square: {repeat:?}"
        );
    }

    /// Every street ground family maps to a Wave-0 ground set and repeats at
    /// that set's manifest `tile_metres` (`tools/fixtures/ground_textures.json`).
    #[test]
    fn street_ground_families_bind_wave0_sets_and_tile_metres() {
        let expected = [
            (FacadeMaterial::WetHkAsphalt, "asphalt_fine", 2.4),
            (
                FacadeMaterial::SidewalkPavingBlocks,
                "granite_pavers_running_bond",
                2.4,
            ),
            (FacadeMaterial::GraniteRetainingWall, "curb_granite", 2.0),
            (FacadeMaterial::CorrugatedRollShutter, "curb_granite", 2.0),
        ];
        for (material, set, tile_m) in expected {
            assert_eq!(ground_set_for(material), Some(set), "{material:?}");
            assert_eq!(ground_tile_m(material), Some(tile_m), "{material:?}");
            let repeat = street_repeat(material);
            assert!((repeat.x - tile_m).abs() < 1e-6 && (repeat.y - tile_m).abs() < 1e-6);
        }
        // Wall families keep their facade extent, not a ground tile.
        assert_eq!(ground_set_for(FacadeMaterial::HkMosaicTileCream), None);
        assert_eq!(ground_tile_m(FacadeMaterial::HkMosaicTileCream), None);
    }

    /// The v0.2.7 slice section uses the same ground-set tile metres as the
    /// lane ribbons instead of its old 6 m / 3 m / 2 m local repeats.
    #[test]
    fn slice_section_bands_follow_the_ground_set_tiles() {
        let meshes = v027_slice_meshes();
        let asphalt_tile = ground_tile_m(FacadeMaterial::WetHkAsphalt).unwrap();
        let paving_tile = ground_tile_m(FacadeMaterial::SidewalkPavingBlocks).unwrap();
        for (label, verts, tile) in [
            ("asphalt", &meshes.asphalt.verts, asphalt_tile),
            ("paving", &meshes.paving.verts, paving_tile),
        ] {
            assert!(!verts.is_empty(), "{label} mesh is empty");
            let min_u = verts.iter().map(|v| v.uv[0]).fold(f32::INFINITY, f32::min);
            let max_u = verts
                .iter()
                .map(|v| v.uv[0])
                .fold(f32::NEG_INFINITY, f32::max);
            let span_m = (max_u - min_u) * tile;
            assert!(
                span_m > 1.0,
                "{label} UVs span {span_m} m at a {tile} m tile; expected a real ribbon"
            );
        }
    }
}
