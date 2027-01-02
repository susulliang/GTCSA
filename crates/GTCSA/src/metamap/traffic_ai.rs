//! Lane-level traffic intelligence: hierarchical A*, the Intelligent Driver
//! Model and the deterministic ambient traffic pool.
//!
//! **Routing.** A* runs on two tiers. The coarse tier searches the authored road
//! nodes for the *intersection gate* sequence (nodes that are not a plain
//! degree-two pass-through), which is the same trick a city-scale router uses to
//! keep the search space tiny. The fine tier then runs a lane-level A* between
//! consecutive gates with turn-angle penalties, dynamic blockage penalties and
//! lane-change edges (`+4.5 m`) through
//! [`MetaLaneSegment::left_adjacent_lane`] / `right_adjacent_lane`, so a lane
//! blocked by a parked car is overtaken rather than ploughed through. If the
//! coarse tier cannot connect two lane chains, the fine tier runs directly.
//!
//! **Longitudinal control.** [`idm_accel`] is the Intelligent Driver Model,
//! queried against the `18 m` lead gap produced by the spatial index.
//!
//! **Ambient traffic.** [`AmbientTrafficPool`] runs 8 / 16 / 24 vehicles
//! (`Performance` / `Standard` / `Ultra`) inside an `80 m .. 220 m` annulus around
//! the player and never pops one in inside the `85 m` camera frustum. Spawn and
//! recycle decisions use an integer xorshift RNG, so the same seed always yields
//! the same traffic.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use glam::Vec3;

use crate::metamap::schema::{
    CityMetaMap, LaneKindTag, MetaIntersection, MetaLaneSegment, RoadClass, SignalPhase,
};

/// Cost of moving to an adjacent same-direction lane, in metres of progress.
pub const LANE_CHANGE_COST_M: f32 = 4.5;
/// Turn penalty, in metres of progress per degree of heading change.
pub const TURN_COST_PER_DEGREE_M: f32 = 0.15;
/// Penalty for driving through a lane that is currently blocked.
pub const BLOCKED_LANE_COST_M: f32 = 400.0;
/// Fastest lane in the city; the A* heuristic normalises against it.
pub const MAX_CITY_SPEED_MPS: f32 = 22.2;
/// Best-case cost per metre (fastest lane), used by the A* heuristic.
const MIN_COST_PER_M: f32 = 0.6;
/// Ambient traffic annulus around the player, in metres.
pub const AMBIENT_SPAWN_MIN_M: f32 = 80.0;
pub const AMBIENT_SPAWN_MAX_M: f32 = 220.0;
pub const AMBIENT_DESPAWN_M: f32 = 260.0;
/// Nothing spawns closer than this inside the camera cone.
pub const AMBIENT_FRUSTUM_MIN_M: f32 = 85.0;
/// Half angle of the camera cone used for the pop-in test.
pub const AMBIENT_FRUSTUM_HALF_ANGLE_DEG: f32 = 38.0;
/// Minimum bumper distance between two ambient vehicles on the same lane.
pub const AMBIENT_MIN_SPACING_M: f32 = 14.0;
/// Lead-gap scan distance used by the IDM.
pub const IDM_LOOKAHEAD_M: f32 = 18.0;
/// Hard ambient speed clamp, m/s.
pub const MAX_AMBIENT_SPEED_MPS: f32 = 30.0;
/// Largest distance from a lane centre at which a physical hull is projected
/// onto that lane for slot ownership.
pub const TRAFFIC_LANE_PROBE_M: f32 = 3.2;
/// Maximum absolute lane grade (rise / horizontal run) a car-capable lane may
/// have. Chongqing's hillside streets sit well under this; stair ways and
/// near-vertical pedestrian alleys sit far above it.
pub const CAR_MAX_GRADE: f32 = 0.35;

// --- Occupancy model tuning (W2) -------------------------------------------

/// Air gap kept between two granted swept envelopes, in metres.
pub const OCCUPANCY_MARGIN_M: f32 = 0.40;
/// Lateral tolerance for treating a body in another lane as a merging leader.
pub const MERGE_LATERAL_M: f32 = 0.70;
/// Bucket length of one lane slot, in metres. Two authorities must never
/// simulate separate bodies inside the same bucket.
pub const LANE_SLOT_M: f32 = 7.0;
/// Largest single low-speed recovery step, in metres per tick.
pub const RECOVERY_STEP_M: f32 = 0.06;
/// Contact speed below which a bounded recovery step may move a hull.
pub const RECOVERY_MAX_SPEED_MPS: f32 = 2.0;
/// Recovery ticks before a hull is left at rest for the host collision solver.
/// At [`RECOVERY_STEP_M`] this covers the widest residual overlap (a tram hull)
/// without ever teleporting a body.
pub const MAX_RECOVERY_TICKS: u32 = 160;
/// Seconds a blocked car may wait before it recycles out of view.
pub const BLOCKED_RECYCLE_SECS: f32 = 30.0;
/// Forward probe used to reject spawns that would be trapped behind a hull.
pub const ESCAPE_LOOKAHEAD_M: f32 = 90.0;
/// Lane transitions inspected by the escape probe.
pub const ESCAPE_LANE_HOPS: usize = 3;
/// Truncation search iterations per conflicted proposal.
pub const TRUNCATION_STEPS: u32 = 6;
/// Fastest a car may be travelling when it accepts a lane-change reroute.
pub const REROUTE_MAX_SPEED_MPS: f32 = 2.5;

/// X/Z of the authored parked tram on the Des Voeux westbound track.
///
/// Provenance: `map_hk_v021::double_decker_tram` places
/// `double_decker_tram(ctx, Vec3::new(-74.0, TRAM_PARKED_Y, -9.2), 0.0)` and its
/// solid body masses are `6.4 x 1.25 x 1.2 m` half extents. `lane_graph.rs`
/// validates the same `(-80.4 ..= -67.6, -10.4 ..= -8.0)` footprint. It is a
/// static hull, so it occupies that area for the full test horizon instead of
/// running a timetable.
pub const PARKED_TRAM_XZ: [f32; 2] = [-74.0, -9.2];
pub const PARKED_TRAM_HALF_LENGTH_M: f32 = 6.4;
pub const PARKED_TRAM_HALF_WIDTH_M: f32 = 1.2;
/// Lower / upper solid body mass of the tram above the rail head, in metres.
pub const PARKED_TRAM_BOTTOM_Y: f32 = 0.30;
pub const PARKED_TRAM_TOP_Y: f32 = 4.74;
/// The authored footprint is only seeded when a tram track passes this close.
pub const AUTHORED_FOOTPRINT_MATCH_M: f32 = 2.5;

// --- Sampled-run geometry (W2) ---------------------------------------------

/// Vertical band used to give every run segment a stable deck identity.
///
/// A segment's deck id is the floor of its mid height divided by this band, so
/// the lower lane (`y = 0`) and a flyover (`y = 7.2`) are different surfaces
/// even when they share the same X/Z footprint.
pub const DECK_BAND_M: f32 = 4.0;
/// Largest vertical difference two lanes may have and still be lane-change
/// neighbours. This is a grade tolerance, not a deck-crossing permit: a car
/// still has to reach a node or a ramp to change level.
pub const LANE_CHANGE_GRADE_TOLERANCE_M: f32 = 1.0;

/// Stable surface/deck identity of one sampled run segment.
///
/// `street` is a deterministic hash of the authored street name and `deck` is
/// the quantised height band. Two runs with the same street name at the same
/// level share a surface id; a flyover above them does not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SurfaceId {
    pub street: u32,
    pub deck: i32,
}

impl SurfaceId {
    pub fn new(street: &str, mid_y: f32) -> Self {
        Self {
            street: stable_hash(street),
            deck: (mid_y / DECK_BAND_M).floor() as i32,
        }
    }

    pub fn same_surface(self, other: Self) -> bool {
        self == other
    }
}

fn stable_hash(text: &str) -> u32 {
    let mut hash = 2_166_136_261u32;
    for byte in text.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    hash
}

/// Vertical extent of one run segment in world metres.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HeightInterval {
    pub min_y: f32,
    pub max_y: f32,
}

impl HeightInterval {
    pub fn new(a: Vec3, b: Vec3) -> Self {
        Self {
            min_y: a.y.min(b.y),
            max_y: a.y.max(b.y),
        }
    }

    pub fn overlaps(self, other: Self) -> bool {
        self.min_y <= other.max_y && other.min_y <= self.max_y
    }

    pub fn mid_y(self) -> f32 {
        0.5 * (self.min_y + self.max_y)
    }
}

/// One straight piece of a sampled run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RunSegment {
    pub start: Vec3,
    pub end: Vec3,
    pub length_m: f32,
    pub surface: SurfaceId,
    pub height: HeightInterval,
}

impl RunSegment {
    pub fn direction(&self) -> Vec3 {
        (self.end - self.start).normalize_or_zero()
    }
}

/// Interpolated pose on a sampled run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaneSample {
    pub pos: Vec3,
    pub tangent: Vec3,
    /// Index into [`LaneRun::segments`].
    pub segment: usize,
    pub surface: SurfaceId,
    pub height: HeightInterval,
    /// Distance travelled along the whole run to `pos`.
    pub station_m: f32,
}

/// A lane centreline compiled to a polyline with cumulative **3D** arc length,
/// per-segment surface/deck identity and a height interval.
///
/// This is the single geometry the lane network, spatial index and walk graph
/// sample. Everything that asks "where is station `s`" or "what is the closest
/// point" goes through it, so no consumer falls back to an endpoint chord.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LaneRun {
    points: Vec<Vec3>,
    cumulative: Vec<f32>,
    segments: Vec<RunSegment>,
}

impl LaneRun {
    /// Builds a run from an authored polyline. Degenerate consecutive points are
    /// dropped so a zero-length control pair never creates a broken segment.
    pub fn from_polyline(points: Vec<Vec3>, surface_name: &str) -> Self {
        let mut cleaned: Vec<Vec3> = Vec::with_capacity(points.len());
        for point in points {
            if cleaned
                .last()
                .is_none_or(|last: &Vec3| last.distance_squared(point) > 1e-6)
            {
                cleaned.push(point);
            }
        }
        if cleaned.is_empty() {
            return Self::default();
        }
        if cleaned.len() == 1 {
            cleaned.push(cleaned[0]);
        }
        let mut cumulative = Vec::with_capacity(cleaned.len());
        cumulative.push(0.0);
        let mut segments = Vec::with_capacity(cleaned.len() - 1);
        for pair in cleaned.windows(2) {
            let start = pair[0];
            let end = pair[1];
            let length_m = start.distance(end);
            let height = HeightInterval::new(start, end);
            let surface = SurfaceId::new(surface_name, height.mid_y());
            segments.push(RunSegment {
                start,
                end,
                length_m,
                surface,
                height,
            });
            cumulative.push(cumulative.last().copied().unwrap_or(0.0) + length_m);
        }
        Self {
            points: cleaned,
            cumulative,
            segments,
        }
    }

    /// Builds a run from one metamap lane, using `control_points` when authored.
    pub fn from_metamap_lane(map: &CityMetaMap, lane: &MetaLaneSegment) -> Self {
        let points = map.lane_polyline(lane.id);
        if points.len() >= 2 {
            Self::from_polyline(points, &lane.street_name)
        } else {
            let ends = map.lane_ends(lane.id).unwrap_or((Vec3::ZERO, Vec3::ZERO));
            Self::from_polyline(vec![ends.0, ends.1], &lane.street_name)
        }
    }

    pub fn points(&self) -> &[Vec3] {
        &self.points
    }

    pub fn segments(&self) -> &[RunSegment] {
        &self.segments
    }

    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    pub fn length(&self) -> f32 {
        self.cumulative.last().copied().unwrap_or(0.0)
    }

    pub fn start(&self) -> Vec3 {
        self.points.first().copied().unwrap_or(Vec3::ZERO)
    }

    pub fn end(&self) -> Vec3 {
        self.points.last().copied().unwrap_or(Vec3::ZERO)
    }

    /// Interpolated pose at `station` metres along the run (clamped).
    pub fn sample_at(&self, station: f32) -> LaneSample {
        if self.segments.is_empty() {
            let pos = self.start();
            return LaneSample {
                pos,
                tangent: Vec3::Z,
                segment: 0,
                surface: SurfaceId::new("", pos.y),
                height: HeightInterval {
                    min_y: pos.y,
                    max_y: pos.y,
                },
                station_m: 0.0,
            };
        }
        let station = station.clamp(0.0, self.length());
        // Runs are small authored polylines; a linear scan keeps the result
        // bit-stable and allocation free.
        let mut segment = self.segments.len() - 1;
        for (index, seg) in self.segments.iter().enumerate() {
            let end = self.cumulative[index + 1];
            if station <= end + 1e-6 {
                segment = index;
                break;
            }
            if seg.length_m <= 1e-6 {
                segment = index;
            }
        }
        let seg = self.segments[segment];
        let base = self.cumulative[segment];
        let t = if seg.length_m <= 1e-6 {
            0.0
        } else {
            ((station - base) / seg.length_m).clamp(0.0, 1.0)
        };
        LaneSample {
            pos: seg.start.lerp(seg.end, t),
            tangent: seg.direction(),
            segment,
            surface: seg.surface,
            height: seg.height,
            station_m: station,
        }
    }

    /// Surface identity at a station.
    pub fn surface_at(&self, station: f32) -> SurfaceId {
        self.sample_at(station).surface
    }

    /// Closest point on the sampled run: `(station, point, 3D distance)`.
    ///
    /// The distance is 3D, not an XZ projection, so a lower bay never snaps onto
    /// the flyover directly above it.
    pub fn closest(&self, pos: Vec3) -> (f32, Vec3, f32) {
        if self.segments.is_empty() {
            let point = self.start();
            return (0.0, point, point.distance(pos));
        }
        let mut best = (0.0f32, self.start(), f32::INFINITY);
        for (index, seg) in self.segments.iter().enumerate() {
            let delta = seg.end - seg.start;
            let length_sq = delta.length_squared();
            let t = if length_sq <= 1e-6 {
                0.0
            } else {
                ((pos - seg.start).dot(delta) / length_sq).clamp(0.0, 1.0)
            };
            let point = seg.start + delta * t;
            let distance = point.distance(pos);
            if distance < best.2 {
                best = (self.cumulative[index] + t * seg.length_m, point, distance);
            }
        }
        best
    }

    /// Axis-aligned bounds of the sampled polyline.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        if self.points.is_empty() {
            return (Vec3::ZERO, Vec3::ZERO);
        }
        let mut min = self.points[0];
        let mut max = self.points[0];
        for point in &self.points[1..] {
            min = min.min(*point);
            max = max.max(*point);
        }
        (min, max)
    }

    /// True when two runs share a deck at at least one sampled station.
    pub fn shares_deck(&self, other: &Self) -> bool {
        self.segments.iter().any(|a| {
            other
                .segments
                .iter()
                .any(|b| a.surface.same_surface(b.surface) && a.height.overlaps(b.height))
        })
    }

    /// Steepest absolute grade (rise over horizontal run) across the run's
    /// segments. A zero-length horizontal segment is treated as vertical.
    pub fn max_abs_grade(&self) -> f32 {
        let mut max_grade = 0.0f32;
        for seg in &self.segments {
            let dx = seg.end.x - seg.start.x;
            let dz = seg.end.z - seg.start.z;
            let horizontal = (dx * dx + dz * dz).sqrt();
            let rise = (seg.end.y - seg.start.y).abs();
            let grade = if horizontal <= 0.05 {
                if rise > 0.05 { f32::INFINITY } else { 0.0 }
            } else {
                rise / horizontal
            };
            if grade > max_grade {
                max_grade = grade;
            }
        }
        max_grade
    }
}

// ---------------------------------------------------------------------------
// Lane network
// ---------------------------------------------------------------------------

/// One lane as the traffic layer sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NetLane {
    pub id: u32,
    pub from_node: u32,
    pub to_node: u32,
    pub start: Vec3,
    pub end: Vec3,
    pub length_m: f32,
    pub speed_limit_mps: f32,
    pub class: RoadClass,
    pub lane_kind: LaneKindTag,
    pub is_tram_track: bool,
    pub left: Option<u32>,
    pub right: Option<u32>,
    /// Surface/deck identity at the mid-run station.
    pub surface: SurfaceId,
}

impl NetLane {
    pub fn direction(&self) -> Vec3 {
        (self.end - self.start).normalize_or_zero()
    }

    pub fn yaw(&self) -> f32 {
        let direction = self.direction();
        direction.x.atan2(direction.z)
    }
}

/// A planned drive over lane segments.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LanePath {
    pub lanes: Vec<u32>,
    pub points: Vec<[f32; 3]>,
    pub length_m: f32,
    pub cost: f32,
    pub lane_changes: u32,
}

/// A hierarchical plan: the coarse intersection gates plus the fine lane path.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HierarchicalRoute {
    pub gates: Vec<u32>,
    pub path: LanePath,
}

impl HierarchicalRoute {
    pub fn lanes(&self) -> &[u32] {
        &self.path.lanes
    }

    pub fn points(&self) -> &[[f32; 3]] {
        &self.path.points
    }

    pub fn length_m(&self) -> f32 {
        self.path.length_m
    }
}

/// Lane graph plus the signal table, built once per metamap document.
#[derive(Clone, Debug, Default)]
pub struct LaneNetwork {
    lanes: Vec<NetLane>,
    /// Sampled runs parallel to `lanes`; index by lane slot.
    runs: Vec<LaneRun>,
    slot: Vec<Option<usize>>,
    nodes: Vec<Vec3>,
    outgoing: Vec<Vec<u32>>,
    incoming: Vec<Vec<u32>>,
    is_gate: Vec<bool>,
    signals: Vec<MetaIntersection>,
    lane_signal: Vec<Option<usize>>,
    inferred_links: usize,
    /// Vehicle-capability grade filter, parallel to `lanes`: true only for
    /// car-capable lanes (never stair alleys, service-only ways or lanes
    /// steeper than [`CAR_MAX_GRADE`]).
    car_eligible: Vec<bool>,
}

impl LaneNetwork {
    pub fn from_metamap(map: &CityMetaMap) -> Self {
        Self::from_metamap_filtered(map, |_| true)
    }

    /// Builds the network with the car filter additionally restricted to the
    /// listed road classes (the CQ hero map uses `UrbanMain` + `SideStreet`).
    pub fn from_metamap_for_road_classes(map: &CityMetaMap, allowed: &[RoadClass]) -> Self {
        Self::from_metamap_filtered(map, |class| allowed.contains(&class))
    }

    fn from_metamap_filtered(map: &CityMetaMap, class_allowed: impl Fn(RoadClass) -> bool) -> Self {
        let mut network = Self {
            nodes: map.nodes.iter().map(|node| node.position()).collect(),
            outgoing: vec![Vec::new(); map.nodes.len()],
            incoming: vec![Vec::new(); map.nodes.len()],
            is_gate: vec![false; map.nodes.len()],
            signals: map.intersections.clone(),
            ..Self::default()
        };
        let max_lane = map.lanes.iter().map(|lane| lane.id).max().unwrap_or(0) as usize;
        network.slot = vec![None; max_lane + 1];
        network.lane_signal = vec![None; max_lane + 1];
        let mut entries: Vec<(NetLane, LaneRun)> = Vec::with_capacity(map.lanes.len());
        for lane in &map.lanes {
            let Some((start, end)) = map.lane_ends(lane.id) else {
                continue;
            };
            let run = LaneRun::from_metamap_lane(map, lane);
            let net = NetLane {
                id: lane.id,
                from_node: lane.from_node,
                to_node: lane.to_node,
                start,
                end,
                length_m: run.length(),
                speed_limit_mps: lane.speed_limit_mps,
                class: lane.class,
                lane_kind: lane.lane_kind,
                is_tram_track: lane.is_tram_track,
                left: lane.left_adjacent_lane,
                right: lane.right_adjacent_lane,
                surface: run.surface_at(run.length() * 0.5),
            };
            let signal = map.intersection_for_lane(lane.id).and_then(|signal| {
                network
                    .signals
                    .iter()
                    .position(|candidate| candidate.id == signal.id)
            });
            network.lane_signal[lane.id as usize] = signal;
            network.outgoing[lane.from_node as usize].push(lane.id);
            network.incoming[lane.to_node as usize].push(lane.id);
            entries.push((net, run));
        }
        entries.sort_by_key(|(lane, _)| lane.id);
        network.lanes = entries.iter().map(|(lane, _)| *lane).collect();
        network.runs = entries.into_iter().map(|(_, run)| run).collect();
        // Sorting invalidates the slot cache.
        for (index, lane) in network.lanes.iter().enumerate() {
            network.slot[lane.id as usize] = Some(index);
        }
        // Vehicle-capability grade filter: cars never take stair alleys,
        // service-only ways or lanes steeper than CAR_MAX_GRADE.
        network.car_eligible = network
            .lanes
            .iter()
            .zip(network.runs.iter())
            .map(|(lane, run)| class_allowed(lane.class) && lane_is_car_capable(lane, run))
            .collect();
        network.infer_missing_adjacency();
        network.mark_gates();
        for list in network
            .outgoing
            .iter_mut()
            .chain(network.incoming.iter_mut())
        {
            list.sort_unstable();
        }
        network
    }

    /// Same-direction parallel lanes without an authored link are linked from
    /// geometry (offset `2.4..4.6 m`, at least `8 m` of overlap, `< 15°` apart)
    /// **only when they share a surface**. A flyover stacked above a street is
    /// never a lane-change neighbour, even when the XZ offset would match: the
    /// height band and surface id have to agree within the grade tolerance.
    /// Deterministic: the closest lane wins, ties break on lane id.
    fn infer_missing_adjacency(&mut self) {
        let count = self.lanes.len();
        if count < 2 {
            return;
        }
        struct Adjacency {
            start: Vec3,
            length_m: f32,
            direction: Vec3,
            right: Vec3,
            surface: SurfaceId,
            mid_y: f32,
        }
        let geometry: Vec<Adjacency> = self
            .lanes
            .iter()
            .enumerate()
            .map(|(index, lane)| {
                let run = &self.runs[index];
                let start_sample = run.sample_at(0.0);
                let mid = run.sample_at(run.length() * 0.5);
                let direction = start_sample.tangent;
                Adjacency {
                    start: run.start(),
                    length_m: lane.length_m,
                    direction,
                    right: Vec3::new(direction.z, 0.0, -direction.x),
                    surface: lane.surface,
                    mid_y: mid.pos.y,
                }
            })
            .collect();
        for i in 0..count {
            if self.lanes[i].left.is_some() || self.lanes[i].right.is_some() {
                continue;
            }
            let a_len = geometry[i].length_m;
            let a_dir = geometry[i].direction;
            if a_dir.length_squared() < 0.5 {
                continue;
            }
            let right = geometry[i].right;
            let mut best: Option<(f32, usize, bool)> = None;
            for j in 0..count {
                if i == j {
                    continue;
                }
                let b = &geometry[j];
                // Surface qualification: a lower bay and a flyover seven metres
                // above it are different decks even if the lateral offset ties.
                if !geometry[i].surface.same_surface(b.surface) {
                    continue;
                }
                if (geometry[i].mid_y - b.mid_y).abs() > LANE_CHANGE_GRADE_TOLERANCE_M {
                    continue;
                }
                if a_dir.dot(b.direction) < 0.966 {
                    continue;
                }
                let delta = b.start - geometry[i].start;
                let lateral = delta.dot(right);
                if !(2.4..=4.6).contains(&lateral.abs()) {
                    continue;
                }
                if delta.dot(a_dir).abs() > 6.0 {
                    continue;
                }
                let overlap = a_len.min(b.length_m) - delta.dot(a_dir).abs();
                if overlap < 8.0 {
                    continue;
                }
                let better = match best {
                    None => true,
                    Some((distance, other, _)) => {
                        lateral.abs() < distance - 1e-3
                            || ((lateral.abs() - distance).abs() <= 1e-3
                                && self.lanes[j].id < self.lanes[other].id)
                    }
                };
                if better {
                    best = Some((lateral.abs(), j, lateral > 0.0));
                }
            }
            if let Some((_, j, on_right)) = best {
                if on_right {
                    self.lanes[i].right = Some(self.lanes[j].id);
                    if self.lanes[j].left.is_none() {
                        self.lanes[j].left = Some(self.lanes[i].id);
                    }
                } else {
                    self.lanes[i].left = Some(self.lanes[j].id);
                    if self.lanes[j].right.is_none() {
                        self.lanes[j].right = Some(self.lanes[i].id);
                    }
                }
                self.inferred_links += 1;
            }
        }
    }

    /// A gate is a node that is not a plain degree-two pass-through: junctions,
    /// terminals and one-way splits all qualify.
    fn mark_gates(&mut self) {
        for node in 0..self.is_gate.len() {
            let out = self.outgoing[node].len();
            let incoming = self.incoming[node].len();
            self.is_gate[node] = out != 1 || incoming != 1 || out + incoming != 2;
        }
    }

    /// Links filled in from geometry instead of being authored.
    pub fn inferred_links(&self) -> usize {
        self.inferred_links
    }

    pub fn lane(&self, id: u32) -> Option<NetLane> {
        self.lanes
            .get(*self.slot.get(id as usize)?.as_ref()?)
            .copied()
    }

    pub fn lanes(&self) -> &[NetLane] {
        &self.lanes
    }

    pub fn node_position(&self, node: u32) -> Option<Vec3> {
        self.nodes.get(node as usize).copied()
    }

    pub fn gate_count(&self) -> usize {
        self.is_gate.iter().filter(|gate| **gate).count()
    }

    pub fn signals(&self) -> &[MetaIntersection] {
        &self.signals
    }

    /// Sampled centreline of one lane.
    pub fn run(&self, id: u32) -> Option<&LaneRun> {
        let slot = *self.slot.get(id as usize)?.as_ref()?;
        self.runs.get(slot)
    }

    /// Tangent of one lane at a station along its sampled run.
    pub fn tangent_at(&self, lane: u32, distance: f32) -> Option<Vec3> {
        self.run(lane).map(|run| run.sample_at(distance).tangent)
    }

    /// Travel yaw of one lane at a station, derived from the sampled tangent.
    pub fn yaw_at(&self, lane: u32, distance: f32) -> Option<f32> {
        let tangent = self.tangent_at(lane, distance)?;
        (tangent.length_squared() > 0.5).then(|| tangent.x.atan2(tangent.z))
    }

    pub fn point_at(&self, lane: u32, distance: f32) -> Option<Vec3> {
        self.run(lane).map(|run| run.sample_at(distance).pos)
    }

    /// Centre of a lane (ambient-traffic candidate test).
    pub fn lane_center(&self, id: u32) -> Option<Vec3> {
        self.run(id)
            .map(|run| run.sample_at(run.length() * 0.5).pos)
    }

    /// Signal state governing `lane` at `now_secs`.
    pub fn phase_for_lane(&self, lane: u32, now_secs: f32) -> Option<SignalPhase> {
        let signal = self.lane_signal.get(lane as usize).copied().flatten()?;
        let intersection = self.signals.get(signal)?;
        let direction = self.tangent_at(lane, 0.0)?;
        Some(intersection.phase_for_lane(lane, direction, now_secs))
    }

    /// Nearest lane to a world position (bridge between the spatial index and
    /// ad-hoc queries; the grid is the fast path). Projection is 3D, so a lower
    /// lane wins over the flyover stacked directly above it.
    pub fn nearest_lane(&self, pos: Vec3, max_radius: f32) -> Option<(u32, f32)> {
        let mut best: Option<(u32, f32)> = None;
        for lane in &self.lanes {
            let Some(run) = self.run(lane.id) else {
                continue;
            };
            let (_, _, distance) = run.closest(pos);
            if distance > max_radius {
                continue;
            }
            if best.is_none_or(|(id, current)| {
                distance < current - 1e-4 || ((distance - current).abs() <= 1e-4 && lane.id < id)
            }) {
                best = Some((lane.id, distance));
            }
        }
        best
    }

    /// Lane, distance along it and lateral offset for a world position. Used to
    /// project a physical registry hull onto the lane it occupies. Both the
    /// station and the offset come from the sampled run.
    pub fn project(&self, pos: Vec3, max_radius: f32) -> Option<(u32, f32, f32)> {
        let mut best: Option<(u32, f32, f32)> = None;
        for lane in &self.lanes {
            let Some(run) = self.run(lane.id) else {
                continue;
            };
            let (along, _, lateral) = run.closest(pos);
            if lateral > max_radius {
                continue;
            }
            if best.is_none_or(|(id, _, current)| {
                lateral < current - 1e-4 || ((lateral - current).abs() <= 1e-4 && lane.id < id)
            }) {
                best = Some((lane.id, along, lateral));
            }
        }
        best
    }

    /// Onward lanes from a lane's end node, straightest first. Read-only view of
    /// the routing successor list used by ambient reroutes.
    pub fn onward_lanes(&self, lane: u32) -> Vec<u32> {
        let Some(lane) = self.lane(lane) else {
            return Vec::new();
        };
        self.onward(&lane, &BTreeSet::new())
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    }

    /// Outgoing lanes from a lane's end node, straightest first.
    fn onward(&self, lane: &NetLane, blocked: &BTreeSet<u32>) -> Vec<(u32, f32)> {
        let direction = self
            .tangent_at(lane.id, lane.length_m)
            .unwrap_or_else(|| lane.direction());
        let mut candidates: Vec<(u32, f32, f32)> = self.outgoing[lane.to_node as usize]
            .iter()
            .filter_map(|id| self.lane(*id))
            .filter(|next| !blocked.contains(&next.id))
            .map(|next| {
                let next_direction = self
                    .tangent_at(next.id, 0.0)
                    .unwrap_or_else(|| next.direction());
                let angle = direction
                    .dot(next_direction)
                    .clamp(-1.0, 1.0)
                    .acos()
                    .to_degrees();
                (next.id, lane_cost(&next), angle * TURN_COST_PER_DEGREE_M)
            })
            .collect();
        candidates.sort_by(|a, b| a.2.total_cmp(&b.2).then_with(|| a.0.cmp(&b.0)));
        candidates
            .into_iter()
            .map(|(id, cost, turn)| (id, cost + turn))
            .collect()
    }

    fn successors(&self, lane: &NetLane, blocked: &BTreeSet<u32>) -> Vec<(u32, f32)> {
        let mut out = self.onward(lane, blocked);
        for adjacent in [lane.left, lane.right].into_iter().flatten() {
            let Some(next) = self.lane(adjacent) else {
                continue;
            };
            if blocked.contains(&next.id) {
                continue;
            }
            // A lane change costs the lateral move *and* the travel of the
            // lane being entered, exactly like an onward link.
            out.push((next.id, LANE_CHANGE_COST_M + lane_cost(&next)));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Hierarchical route from one lane to another.
    pub fn plan(&self, from_lane: u32, to_lane: u32, blocked: &[u32]) -> Option<HierarchicalRoute> {
        let from = self.lane(from_lane)?;
        let to = self.lane(to_lane)?;
        let blocked: BTreeSet<u32> = blocked.iter().copied().collect();
        if from_lane == to_lane {
            let mut path = self.single_lane_path(from);
            path.cost += if blocked.contains(&from.id) {
                BLOCKED_LANE_COST_M
            } else {
                0.0
            };
            return Some(HierarchicalRoute {
                gates: vec![from.from_node, from.to_node],
                path,
            });
        }
        let gates = self.coarse_gates(from.to_node, to.from_node, &blocked);
        if let Some(gates) = &gates {
            if let Some(path) = self.fine_path(from_lane, to_lane, gates, &blocked) {
                return Some(HierarchicalRoute {
                    gates: gates.clone(),
                    path,
                });
            }
        }
        // No coarse corridor (or a gate leg the lane graph cannot serve): fall
        // back to a single lane-level search so routing never dead-ends.
        let lanes = self.astar_lanes(from_lane, Goal::Lane(to_lane), &blocked)?;
        let path = self.build_path(&lanes);
        Some(HierarchicalRoute {
            gates: vec![from.to_node, to.to_node],
            path,
        })
    }

    fn fine_path(
        &self,
        from_lane: u32,
        to_lane: u32,
        gates: &[u32],
        blocked: &BTreeSet<u32>,
    ) -> Option<LanePath> {
        let mut lanes: Vec<u32> = vec![from_lane];
        let mut cursor = from_lane;
        for gate in gates.iter().skip(1) {
            let leg = self.astar_lanes(cursor, Goal::Node(*gate), blocked)?;
            // `leg` starts with `cursor`; drop the duplicate when appending.
            lanes.extend(leg.iter().skip(1).copied());
            cursor = *leg.last()?;
        }
        if cursor != to_lane {
            lanes.push(to_lane);
        }
        Some(self.build_path(&lanes))
    }

    /// Coarse A* over road nodes; returns the gate sequence including both ends.
    pub fn coarse_gates(
        &self,
        start_node: u32,
        goal_node: u32,
        blocked: &BTreeSet<u32>,
    ) -> Option<Vec<u32>> {
        if start_node as usize >= self.nodes.len() || goal_node as usize >= self.nodes.len() {
            return None;
        }
        if start_node == goal_node {
            return Some(vec![start_node]);
        }
        let goal_pos = self.nodes[goal_node as usize];
        let count = self.nodes.len();
        let mut g = vec![f32::INFINITY; count];
        let mut came: Vec<Option<u32>> = vec![None; count];
        let mut closed = vec![false; count];
        let mut heap: BinaryHeap<Reverse<(i64, u32)>> = BinaryHeap::new();
        g[start_node as usize] = 0.0;
        heap.push(Reverse((0, start_node)));
        while let Some(Reverse((_, node))) = heap.pop() {
            if closed[node as usize] {
                continue;
            }
            closed[node as usize] = true;
            if node == goal_node {
                let mut path = vec![node];
                let mut cursor = node;
                while let Some(previous) = came[cursor as usize] {
                    path.push(previous);
                    cursor = previous;
                }
                path.reverse();
                return Some(compress_gates(&path, &self.is_gate));
            }
            for lane in self.outgoing[node as usize]
                .iter()
                .filter_map(|id| self.lane(*id))
            {
                let mut step = lane.length_m * cost_weight(lane.speed_limit_mps);
                if blocked.contains(&lane.id) {
                    step += BLOCKED_LANE_COST_M;
                }
                let tentative = g[node as usize] + step;
                let next = lane.to_node;
                if tentative < g[next as usize] - 1e-4 {
                    g[next as usize] = tentative;
                    came[next as usize] = Some(node);
                    let heuristic = self.nodes[next as usize].distance(goal_pos) * MIN_COST_PER_M;
                    heap.push(Reverse((sort_key(tentative + heuristic), next)));
                }
            }
        }
        None
    }

    fn astar_lanes(
        &self,
        start_lane: u32,
        goal: Goal,
        blocked: &BTreeSet<u32>,
    ) -> Option<Vec<u32>> {
        let start_slot = *self.slot.get(start_lane as usize)?.as_ref()?;
        let goal_pos = match goal {
            Goal::Node(node) => *self.nodes.get(node as usize)?,
            Goal::Lane(lane) => self.lane(lane)?.end,
        };
        let count = self.lanes.len();
        let mut g = vec![f32::INFINITY; count];
        let mut came: Vec<Option<usize>> = vec![None; count];
        let mut closed = vec![false; count];
        let mut heap: BinaryHeap<Reverse<(i64, u32)>> = BinaryHeap::new();
        g[start_slot] = 0.0;
        let heuristic = |lane: &NetLane| lane.end.distance(goal_pos) * MIN_COST_PER_M;
        heap.push(Reverse((
            sort_key(heuristic(&self.lanes[start_slot])),
            start_lane,
        )));
        while let Some(Reverse((_, lane_id))) = heap.pop() {
            let Some(slot) = self.slot.get(lane_id as usize).and_then(|slot| *slot) else {
                continue;
            };
            if closed[slot] {
                continue;
            }
            closed[slot] = true;
            let current = self.lanes[slot];
            let reached = match goal {
                Goal::Lane(lane) => lane_id == lane,
                Goal::Node(node) => current.to_node == node,
            };
            if reached {
                return Some(self.reconstruct(&came, slot));
            }
            for (next_id, cost) in self.successors(&current, blocked) {
                let Some(next_slot) = self.slot.get(next_id as usize).and_then(|slot| *slot) else {
                    continue;
                };
                let next = self.lanes[next_slot];
                let mut step = cost;
                if blocked.contains(&next_id) {
                    step += BLOCKED_LANE_COST_M;
                }
                let tentative = g[slot] + step;
                if tentative < g[next_slot] - 1e-4 {
                    g[next_slot] = tentative;
                    came[next_slot] = Some(slot);
                    heap.push(Reverse((sort_key(tentative + heuristic(&next)), next_id)));
                }
            }
        }
        None
    }

    fn reconstruct(&self, came: &[Option<usize>], last_slot: usize) -> Vec<u32> {
        let mut lanes = vec![self.lanes[last_slot].id];
        let mut cursor = last_slot;
        let mut guard = 0;
        while let Some(previous) = came[cursor] {
            lanes.push(self.lanes[previous].id);
            cursor = previous;
            guard += 1;
            if guard > 4096 {
                break;
            }
        }
        lanes.reverse();
        lanes
    }

    fn run_points(&self, lane: &NetLane) -> Vec<[f32; 3]> {
        self.run(lane.id)
            .map(|run| run.points().iter().map(|point| point.to_array()).collect())
            .unwrap_or_else(|| vec![lane.start.to_array(), lane.end.to_array()])
    }

    fn single_lane_path(&self, lane: NetLane) -> LanePath {
        LanePath {
            lanes: vec![lane.id],
            points: self.run_points(&lane),
            length_m: lane.length_m,
            cost: lane_cost(&lane),
            lane_changes: 0,
        }
    }

    fn build_path(&self, lanes: &[u32]) -> LanePath {
        let mut path = LanePath::default();
        let mut previous: Option<NetLane> = None;
        for id in lanes {
            let Some(lane) = self.lane(*id) else {
                continue;
            };
            // The lane's sampled run, not its endpoint chord: a bend keeps every
            // authored control point in the route point list.
            for point in self.run_points(&lane) {
                let duplicate = path
                    .points
                    .last()
                    .is_some_and(|last| Vec3::from(*last).distance(Vec3::from(point)) < 0.25);
                if !duplicate {
                    path.points.push(point);
                }
            }
            path.length_m += lane.length_m;
            path.cost += lane_cost(&lane);
            if let Some(previous) = &previous {
                let previous_dir = self
                    .tangent_at(previous.id, previous.length_m)
                    .unwrap_or_else(|| previous.direction());
                let next_dir = self
                    .tangent_at(lane.id, 0.0)
                    .unwrap_or_else(|| lane.direction());
                let angle = previous_dir
                    .dot(next_dir)
                    .clamp(-1.0, 1.0)
                    .acos()
                    .to_degrees();
                path.cost += angle * TURN_COST_PER_DEGREE_M;
                if previous.to_node != lane.from_node {
                    path.cost += LANE_CHANGE_COST_M;
                    path.lane_changes += 1;
                }
            }
            path.lanes.push(lane.id);
            previous = Some(lane);
        }
        path
    }

    /// Deterministic next lane of an ambient vehicle: straightest unblocked
    /// continuation, ties broken by lane id.
    pub fn next_lane(&self, lane: u32, blocked: &BTreeSet<u32>) -> Option<u32> {
        let current = self.lane(lane)?;
        self.onward(&current, blocked).first().map(|(id, _)| *id)
    }

    /// Deterministic next car-eligible lane: straightest unblocked continuation
    /// that also passes the vehicle-capability grade filter.
    pub fn next_lane_car(&self, lane: u32, blocked: &BTreeSet<u32>) -> Option<u32> {
        let current = self.lane(lane)?;
        self.onward(&current, blocked)
            .into_iter()
            .find(|(id, _)| self.lane_car_eligible(*id))
            .map(|(id, _)| id)
    }

    /// True when `id` passes the vehicle-capability grade filter.
    pub fn lane_car_eligible(&self, id: u32) -> bool {
        self.slot
            .get(id as usize)
            .and_then(|slot| *slot)
            .and_then(|index| self.car_eligible.get(index).copied())
            .unwrap_or(false)
    }

    /// Number of lanes a car may spawn and drive on.
    pub fn car_eligible_lane_count(&self) -> usize {
        self.car_eligible
            .iter()
            .filter(|eligible| **eligible)
            .count()
    }
}

/// Vehicle-capability grade filter for one lane: cars never take stair alleys,
/// service-only ways or lanes steeper than [`CAR_MAX_GRADE`].
fn lane_is_car_capable(lane: &NetLane, run: &LaneRun) -> bool {
    !matches!(lane.class, RoadClass::SteepAlley)
        && !matches!(lane.lane_kind, LaneKindTag::Service | LaneKindTag::Tram)
        && !lane.is_tram_track
        && run.max_abs_grade() <= CAR_MAX_GRADE
}

#[derive(Clone, Copy, Debug)]
enum Goal {
    Node(u32),
    Lane(u32),
}

fn cost_weight(speed_mps: f32) -> f32 {
    (12.0 / speed_mps.max(3.0)).clamp(MIN_COST_PER_M, 1.8)
}

/// Keeps only the intersection gates plus both endpoints of a coarse node path.
fn compress_gates(path: &[u32], is_gate: &[bool]) -> Vec<u32> {
    let mut gates: Vec<u32> = Vec::new();
    for (index, node) in path.iter().enumerate() {
        let keep = index == 0
            || index + 1 == path.len()
            || is_gate.get(*node as usize).copied().unwrap_or(true);
        if keep && gates.last() != Some(node) {
            gates.push(*node);
        }
    }
    gates
}

fn lane_cost(lane: &NetLane) -> f32 {
    lane.length_m * cost_weight(lane.speed_limit_mps)
}

fn sort_key(cost: f32) -> i64 {
    (cost * 64.0) as i64
}

// ---------------------------------------------------------------------------
// Intelligent Driver Model
// ---------------------------------------------------------------------------

/// IDM constants. Defaults are the roadmap's comfortable-city values.
#[derive(Clone, Copy, Debug)]
pub struct IdmParams {
    /// Comfortable acceleration, m/s².
    pub a_max: f32,
    /// Comfortable braking, m/s².
    pub b_comf: f32,
    /// Minimum bumper gap at standstill, m.
    pub s0: f32,
    /// Time headway, s.
    pub time_headway: f32,
    /// Free-flow exponent.
    pub delta: u32,
    /// Hard braking clamp, m/s² (negative).
    pub max_brake: f32,
}

impl Default for IdmParams {
    fn default() -> Self {
        Self {
            a_max: 3.8,
            b_comf: 5.2,
            s0: 2.6,
            time_headway: 1.1,
            delta: 4,
            max_brake: -11.0,
        }
    }
}

/// Longitudinal acceleration from the Intelligent Driver Model.
///
/// `gap` is the bumper-to-bumper distance to the lead vehicle, `v_lead` its
/// speed. A gap at or below `s0` brakes hard; an empty road accelerates at
/// `a_max`.
pub fn idm_accel(v: f32, v_desired: f32, gap: f32, v_lead: f32) -> f32 {
    idm_accel_with(&IdmParams::default(), v, v_desired, gap, v_lead)
}

pub fn idm_accel_with(params: &IdmParams, v: f32, v_desired: f32, gap: f32, v_lead: f32) -> f32 {
    let v = v.max(0.0);
    let v_desired = v_desired.max(0.0);
    let delta_v = v - v_lead;
    let interaction = (2.0 * (params.a_max * params.b_comf).sqrt()).max(1e-3);
    let desired_gap =
        (params.s0 + (v * params.time_headway + (v * delta_v) / interaction).max(0.0)).max(0.0);
    let free_term = 1.0 - (v / v_desired.max(1.0)).powi(params.delta as i32);
    let interaction_term = (desired_gap / gap.max(0.25)).powi(2);
    let accel = params.a_max * (free_term - interaction_term);
    accel.clamp(params.max_brake, params.a_max)
}

/// Equilibrium bumper gap for `v` following a leader at `v_lead`.
pub fn idm_steady_gap(v: f32, v_lead: f32) -> f32 {
    idm_steady_gap_with(&IdmParams::default(), v, v_lead)
}

pub fn idm_steady_gap_with(params: &IdmParams, v: f32, v_lead: f32) -> f32 {
    let v = v.max(0.0);
    let delta_v = v - v_lead;
    let interaction = (2.0 * (params.a_max * params.b_comf).sqrt()).max(1e-3);
    params.s0 + (v * params.time_headway + (v * delta_v) / interaction).max(0.0)
}

// ---------------------------------------------------------------------------
// Occupancy: swept envelopes, lane slots and promotion
// ---------------------------------------------------------------------------

/// Who owns the space an envelope occupies. Declaration order *is* the grant
/// order: the parked tram keeps right of way over physical registry hulls, and
/// physical hulls keep it over kinematic ambient cars.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TrafficActorKind {
    /// Authored static hull (the parked tram). Never yields.
    Tram,
    /// Physical registry hull simulated by the physics world.
    Physical,
    /// Kinematic ambient car simulated by [`AmbientTrafficPool`].
    Ambient,
}

/// Stable identity of one occupancy actor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TrafficActor {
    pub kind: TrafficActorKind,
    pub id: u64,
}

impl TrafficActor {
    pub const fn tram(id: u64) -> Self {
        Self {
            kind: TrafficActorKind::Tram,
            id,
        }
    }

    pub const fn physical(id: u32) -> Self {
        Self {
            kind: TrafficActorKind::Physical,
            id: id as u64,
        }
    }

    pub const fn ambient(id: u64) -> Self {
        Self {
            kind: TrafficActorKind::Ambient,
            id,
        }
    }
}

/// Axis-aligned swept envelope: an X/Z rectangle, a world height interval and
/// the tick window during which the actor holds that space.
///
/// A parked hull occupies its rectangle for the full test horizon
/// (`leave_tick == u64::MAX`). Height intervals are compared in world space, so
/// a taxi on a flyover never blocks the tram on the deck below.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SweptEnvelope {
    pub actor: TrafficActor,
    pub min_x: f32,
    pub max_x: f32,
    pub min_z: f32,
    pub max_z: f32,
    pub bottom_y: f32,
    pub top_y: f32,
    pub enter_tick: u64,
    pub leave_tick: u64,
}

impl SweptEnvelope {
    /// One hull at rest, `bottom_y = center.y` and `top_y = center.y + height`.
    pub fn hull(
        actor: TrafficActor,
        center: Vec3,
        half_length_m: f32,
        half_width_m: f32,
        yaw: f32,
        height_m: f32,
        enter_tick: u64,
        leave_tick: u64,
    ) -> Self {
        let (min_x, max_x, min_z, max_z) = hull_bounds(center, half_length_m, half_width_m, yaw);
        Self {
            actor,
            min_x,
            max_x,
            min_z,
            max_z,
            bottom_y: center.y,
            top_y: center.y + height_m.max(0.2),
            enter_tick,
            leave_tick,
        }
    }

    /// Union of the hulls at `from` and `to`, i.e. the space the actor sweeps
    /// during one tick.
    #[allow(clippy::too_many_arguments)]
    pub fn swept(
        actor: TrafficActor,
        from: (Vec3, f32),
        to: (Vec3, f32),
        half_length_m: f32,
        half_width_m: f32,
        height_m: f32,
        enter_tick: u64,
        leave_tick: u64,
    ) -> Self {
        let a = hull_bounds(from.0, half_length_m, half_width_m, from.1);
        let b = hull_bounds(to.0, half_length_m, half_width_m, to.1);
        Self {
            actor,
            min_x: a.0.min(b.0),
            max_x: a.1.max(b.1),
            min_z: a.2.min(b.2),
            max_z: a.3.max(b.3),
            bottom_y: from.0.y.min(to.0.y),
            top_y: from.0.y.max(to.0.y) + height_m.max(0.2),
            enter_tick,
            leave_tick,
        }
    }

    pub fn center(&self) -> Vec3 {
        Vec3::new(
            0.5 * (self.min_x + self.max_x),
            0.5 * (self.bottom_y + self.top_y),
            0.5 * (self.min_z + self.max_z),
        )
    }

    /// X/Z rectangles overlap on both axes.
    pub fn xz_overlaps(&self, other: &Self) -> bool {
        self.min_x < other.max_x
            && other.min_x < self.max_x
            && self.min_z < other.max_z
            && other.min_z < self.max_z
    }

    /// World height intervals overlap, so two decks never conflict.
    pub fn y_overlaps(&self, other: &Self) -> bool {
        self.bottom_y < other.top_y && other.bottom_y < self.top_y
    }

    pub fn time_overlaps(&self, other: &Self) -> bool {
        self.enter_tick < other.leave_tick && other.enter_tick < self.leave_tick
    }

    /// The candidate-conflict test from the plan: X/Z sweep, height interval and
    /// tick window must all overlap.
    pub fn conflicts(&self, other: &Self) -> bool {
        self.xz_overlaps(other) && self.y_overlaps(other) && self.time_overlaps(other)
    }

    /// Envelope grown by `margin` on every X/Z side. Candidates are tested
    /// padded, which keeps an air gap and makes the committed result overlap
    /// free rather than merely "close".
    pub fn padded(&self, margin: f32) -> Self {
        let margin = margin.max(0.0);
        Self {
            min_x: self.min_x - margin,
            max_x: self.max_x + margin,
            min_z: self.min_z - margin,
            max_z: self.max_z + margin,
            ..*self
        }
    }

    pub fn contains_xz(&self, point: Vec3) -> bool {
        point.x >= self.min_x
            && point.x <= self.max_x
            && point.z >= self.min_z
            && point.z <= self.max_z
    }

    /// Separating-axis depth of a conflicting pair, `0` when they are clear.
    pub fn penetration(&self, other: &Self) -> f32 {
        if !self.y_overlaps(other) {
            return 0.0;
        }
        let x = (self.max_x.min(other.max_x) - self.min_x.max(other.min_x)).max(0.0);
        let z = (self.max_z.min(other.max_z) - self.min_z.max(other.min_z)).max(0.0);
        if x <= 0.0 || z <= 0.0 {
            return 0.0;
        }
        x.min(z)
    }
}

/// Axis-aligned bound of one oriented hull.
fn hull_bounds(
    center: Vec3,
    half_length_m: f32,
    half_width_m: f32,
    yaw: f32,
) -> (f32, f32, f32, f32) {
    let (sin, cos) = yaw.sin_cos();
    // Forward is `+Z` rotated by `yaw`, matching [`NetLane::yaw`].
    let forward = (sin, cos);
    let right = (cos, -sin);
    let extent_x = forward.0.abs() * half_length_m + right.0.abs() * half_width_m;
    let extent_z = forward.1.abs() * half_length_m + right.1.abs() * half_width_m;
    (
        center.x - extent_x,
        center.x + extent_x,
        center.z - extent_z,
        center.z + extent_z,
    )
}

/// The authored parked tram as a persistent occupied footprint.
///
/// The tram body's long axis runs along X on the westbound track, which is
/// `yaw = π/2` in the lane convention used by [`NetLane::yaw`] (forward `+Z`).
pub fn authored_parked_tram_envelope() -> SweptEnvelope {
    SweptEnvelope::hull(
        TrafficActor::tram(1),
        Vec3::new(PARKED_TRAM_XZ[0], PARKED_TRAM_BOTTOM_Y, PARKED_TRAM_XZ[1]),
        PARKED_TRAM_HALF_LENGTH_M,
        PARKED_TRAM_HALF_WIDTH_M,
        std::f32::consts::FRAC_PI_2,
        PARKED_TRAM_TOP_Y - PARKED_TRAM_BOTTOM_Y,
        0,
        u64::MAX,
    )
}

/// Occupancy of one fixed tick, ordered by grant priority and then actor id so
/// every scan is independent of the order actors were inserted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OccupancySnapshot {
    envelopes: Vec<SweptEnvelope>,
}

impl OccupancySnapshot {
    pub fn from_envelopes(mut envelopes: Vec<SweptEnvelope>) -> Self {
        envelopes.sort_by_key(|envelope| (envelope.actor.kind, envelope.actor.id));
        envelopes.dedup_by_key(|envelope| envelope.actor);
        Self { envelopes }
    }

    pub fn envelopes(&self) -> &[SweptEnvelope] {
        &self.envelopes
    }

    pub fn len(&self) -> usize {
        self.envelopes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.envelopes.is_empty()
    }

    /// First (highest priority) envelope the candidate conflicts with.
    pub fn first_conflict(&self, candidate: &SweptEnvelope) -> Option<SweptEnvelope> {
        self.envelopes
            .iter()
            .find(|envelope| envelope.actor != candidate.actor && envelope.conflicts(candidate))
            .copied()
    }

    pub fn conflict_count(&self, candidate: &SweptEnvelope) -> usize {
        self.envelopes
            .iter()
            .filter(|envelope| envelope.actor != candidate.actor && envelope.conflicts(candidate))
            .count()
    }

    /// Deepest overlap between any two envelopes in the snapshot. Soak tests
    /// assert this stays at zero beyond the documented tolerance.
    pub fn worst_penetration(&self) -> f32 {
        let mut worst = 0.0f32;
        for (index, envelope) in self.envelopes.iter().enumerate() {
            for other in &self.envelopes[index + 1..] {
                worst = worst.max(envelope.penetration(other));
            }
        }
        worst
    }

    /// Inserts one granted envelope, keeping the priority order.
    pub fn push(&mut self, envelope: SweptEnvelope) {
        match self
            .envelopes
            .binary_search_by_key(&(envelope.actor.kind, envelope.actor.id), |candidate| {
                (candidate.actor.kind, candidate.actor.id)
            }) {
            Ok(slot) => self.envelopes[slot] = envelope,
            Err(slot) => self.envelopes.insert(slot, envelope),
        }
    }
}

/// Tick-stamped reservations. A grant holds its swept space until
/// `leave_tick`; the entry is released once the rear of that hull has cleared.
#[derive(Clone, Debug, Default)]
pub struct TrafficReservations {
    entries: BTreeMap<TrafficActor, SweptEnvelope>,
    released_total: u64,
}

impl TrafficReservations {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, envelope: SweptEnvelope) -> Option<SweptEnvelope> {
        self.entries.insert(envelope.actor, envelope)
    }

    pub fn release(&mut self, actor: TrafficActor) -> bool {
        self.entries.remove(&actor).is_some()
    }

    /// Drops reservations whose rear has cleared; returns how many were freed.
    pub fn release_expired(&mut self, tick: u64) -> usize {
        let before = self.entries.len();
        self.entries
            .retain(|_, envelope| envelope.leave_tick > tick);
        let released = before - self.entries.len();
        self.released_total += released as u64;
        released
    }

    pub fn envelope(&self, actor: TrafficActor) -> Option<SweptEnvelope> {
        self.entries.get(&actor).copied()
    }

    pub fn envelopes(&self) -> impl Iterator<Item = &SweptEnvelope> {
        self.entries.values()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn released_total(&self) -> u64 {
        self.released_total
    }
}

/// One `LANE_SLOT_M` bucket of a lane. A physical hull and an ambient car must
/// never be simulated as separate bodies inside the same slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LaneSlot {
    pub lane: u32,
    pub bucket: i32,
}

impl LaneSlot {
    pub fn containing(lane: u32, distance_along_m: f32) -> Self {
        Self {
            lane,
            bucket: (distance_along_m.max(0.0) / LANE_SLOT_M).floor() as i32,
        }
    }

    /// First and last bucket a hull of `half_length_m` covers.
    pub fn span(lane: u32, distance_along_m: f32, half_length_m: f32) -> (Self, Self) {
        let reach = half_length_m.max(0.0) + 1.0;
        (
            Self::containing(lane, (distance_along_m - reach).max(0.0)),
            Self::containing(lane, distance_along_m + reach),
        )
    }
}

/// Lane-slot ownership held by physical registry hulls. Ambient cars may not
/// spawn or move into a slot that a physical body already simulates.
#[derive(Clone, Debug, Default)]
pub struct LaneSlotTable {
    owners: BTreeMap<LaneSlot, u32>,
}

impl LaneSlotTable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn owner(&self, slot: LaneSlot) -> Option<u32> {
        self.owners.get(&slot).copied()
    }

    pub fn is_free(&self, slot: LaneSlot) -> bool {
        !self.owners.contains_key(&slot)
    }

    /// Claims one slot for `vehicle_id`; fails when another hull already owns it.
    pub fn claim(&mut self, slot: LaneSlot, vehicle_id: u32) -> bool {
        match self.owners.get(&slot) {
            Some(existing) if *existing == vehicle_id => true,
            Some(_) => false,
            None => {
                self.owners.insert(slot, vehicle_id);
                true
            }
        }
    }

    pub fn release_vehicle(&mut self, vehicle_id: u32) -> usize {
        let before = self.owners.len();
        self.owners.retain(|_, owner| *owner != vehicle_id);
        before - self.owners.len()
    }

    pub fn clear(&mut self) {
        self.owners.clear();
    }

    pub fn len(&self) -> usize {
        self.owners.len()
    }

    pub fn is_empty(&self) -> bool {
        self.owners.is_empty()
    }
}

/// One physical registry hull reported to the traffic authority each tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhysicalTrafficBody {
    pub vehicle_id: u32,
    /// Tyre-contact ground point (the GLB origin, not the collider centre).
    pub center: Vec3,
    pub yaw: f32,
    pub half_length_m: f32,
    pub half_width_m: f32,
    pub height_m: f32,
    pub speed_mps: f32,
    /// Lane and distance along it, when the registry projected the hull.
    pub lane: Option<(u32, f32)>,
}

impl PhysicalTrafficBody {
    pub fn envelope(&self, tick: u64, dt: f32) -> SweptEnvelope {
        let forward = Vec3::new(self.yaw.sin(), 0.0, self.yaw.cos());
        let next = self.center + forward * (self.speed_mps * dt.max(0.0));
        SweptEnvelope::swept(
            TrafficActor::physical(self.vehicle_id),
            (self.center, self.yaw),
            (next, self.yaw),
            self.half_length_m,
            self.half_width_m,
            self.height_m,
            tick,
            tick.saturating_add(1),
        )
    }
}

/// Hand-off record returned when an ambient car becomes a physical body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PromotionTicket {
    pub ambient_id: u64,
    pub vehicle_id: u32,
    pub archetype: AmbientArchetype,
    pub lane: u32,
    pub distance_along_m: f32,
    pub slot: LaneSlot,
    /// Ground (tyre-contact) spawn point and heading for the new body.
    pub position: Vec3,
    pub yaw: f32,
    pub speed_mps: f32,
}

/// Per-tick occupancy counters (W0 `--stats` hook).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TrafficTickStats {
    pub tick: u64,
    /// Live ambient actors after the tick.
    pub actors: usize,
    /// Envelopes in the tick snapshot.
    pub occupancy: usize,
    pub proposals: usize,
    pub granted: usize,
    /// Proposals committed with a shortened travel.
    pub truncated: usize,
    /// Proposals that took a legal lane alternative.
    pub rerouted: usize,
    /// Proposals stopped before a blocked zone.
    pub held: usize,
    /// Bounded recovery steps applied to a residual overlap.
    pub recovered: usize,
    /// Actors recycled because a blocked queue could not clear.
    pub recycled_stuck: usize,
    pub released_reservations: usize,
    /// Candidate envelope tests performed this tick.
    pub conflict_checks: usize,
    pub longest_wait_secs: f32,
    pub worst_penetration_m: f32,
}

/// Longitudinal leader chosen for one ambient car.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrafficLeader {
    pub actor: TrafficActor,
    /// Bumper-to-bumper gap along the car's heading, in metres.
    pub gap_m: f32,
    pub speed_mps: f32,
    /// The leader is on another lane that merges into, or crosses, ours.
    pub crossing: bool,
}

/// Highest speed from which a car can still stop inside `gap_m`.
pub fn braking_speed_limit(gap_m: f32, b_comf: f32) -> f32 {
    (2.0 * b_comf.max(0.1) * gap_m.max(0.0)).sqrt()
}

/// Keeps the closest leader, breaking ties on actor priority so the result is
/// independent of scan order.
fn pick_leader(
    best: &mut Option<TrafficLeader>,
    actor: TrafficActor,
    gap_m: f32,
    speed_mps: f32,
    crossing: bool,
) {
    if !gap_m.is_finite() || gap_m > IDM_LOOKAHEAD_M + 24.0 {
        return;
    }
    let candidate = TrafficLeader {
        actor,
        gap_m,
        speed_mps,
        crossing,
    };
    let better = match best {
        None => true,
        Some(current) => {
            gap_m < current.gap_m - 1e-3
                || ((gap_m - current.gap_m).abs() <= 1e-3
                    && (actor.kind, actor.id) < (current.actor.kind, current.actor.id))
        }
    };
    if better {
        *best = Some(candidate);
    }
}

/// Advances `travel` metres along the lane chain, returning the new lane, the
/// distance along it and whether the chain dead-ended.
fn advance(
    net: &LaneNetwork,
    lane: u32,
    distance_along_m: f32,
    travel: f32,
    blocked: &BTreeSet<u32>,
) -> (u32, f32, bool) {
    let mut lane = lane;
    let mut distance = distance_along_m;
    let mut travel = travel.max(0.0);
    let mut guard = 0;
    while travel > 0.0 && guard < 8 {
        guard += 1;
        let Some(segment) = net.lane(lane) else {
            return (lane, distance, true);
        };
        let remaining = segment.length_m - distance;
        if travel < remaining {
            return (lane, distance + travel, false);
        }
        travel -= remaining.max(0.0);
        match net.next_lane_car(lane, blocked) {
            Some(next) => {
                lane = next;
                distance = 0.0;
            }
            None => return (lane, segment.length_m, true),
        }
    }
    (lane, distance, false)
}

// ---------------------------------------------------------------------------
// Ambient traffic pool
// ---------------------------------------------------------------------------

/// Quality tier → ambient vehicle budget.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrafficQuality {
    Performance,
    #[default]
    Standard,
    Ultra,
}

impl TrafficQuality {
    pub const fn pool_size(self) -> usize {
        match self {
            Self::Performance => 8,
            Self::Standard => 16,
            Self::Ultra => 24,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Performance => "performance",
            Self::Standard => "standard",
            Self::Ultra => "ultra",
        }
    }
}

/// Ambient vehicle archetype (asset ids owned by the drivable-vehicle workstream).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AmbientArchetype {
    Taxi,
    MinibusRed,
    CyberCoupe,
    DeliveryVan,
}

impl AmbientArchetype {
    pub const ALL: [Self; 4] = [
        Self::Taxi,
        Self::MinibusRed,
        Self::CyberCoupe,
        Self::DeliveryVan,
    ];

    pub const fn asset(self) -> &'static str {
        match self {
            Self::Taxi => "hk_taxi",
            Self::MinibusRed => "minibus_red",
            Self::CyberCoupe => "cyber_coupe",
            Self::DeliveryVan => "delivery_van",
        }
    }

    /// Bumper-to-bumper length, used for spacing.
    pub const fn length_m(self) -> f32 {
        match self {
            Self::Taxi => 4.6,
            Self::MinibusRed => 6.7,
            Self::CyberCoupe => 4.4,
            Self::DeliveryVan => 5.4,
        }
    }

    /// Hull half width, used by the occupancy envelopes.
    pub const fn half_width_m(self) -> f32 {
        match self {
            Self::Taxi => 0.90,
            Self::MinibusRed => 1.10,
            Self::CyberCoupe => 0.92,
            Self::DeliveryVan => 1.02,
        }
    }

    /// Hull height above the lane sample (contact patch), in metres.
    pub const fn height_m(self) -> f32 {
        match self {
            Self::Taxi => 1.55,
            Self::MinibusRed => 2.95,
            Self::CyberCoupe => 1.30,
            Self::DeliveryVan => 2.45,
        }
    }

    /// Free-flow cruise speed in m/s.
    pub const fn cruise_mps(self) -> f32 {
        match self {
            Self::Taxi => 11.5,
            Self::MinibusRed => 12.8,
            Self::CyberCoupe => 14.5,
            Self::DeliveryVan => 9.6,
        }
    }
}

/// One live ambient vehicle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AmbientVehicle {
    pub id: u64,
    pub lane: u32,
    /// Metres travelled into [`AmbientVehicle::lane`].
    pub distance_along_m: f32,
    pub speed_mps: f32,
    pub archetype: AmbientArchetype,
    pub spawned_at_secs: f32,
    /// Sim seconds spent held behind an occupied zone; cleared on movement.
    pub waited_secs: f32,
    /// Consecutive fixed ticks held at zero speed by the occupancy resolver.
    pub blocked_ticks: u32,
    /// Consecutive bounded recovery steps applied to this hull.
    pub recovery_ticks: u32,
}

/// Per-frame input for the pool.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AmbientContext {
    pub player: Vec3,
    /// Camera / player forward, flattened to XZ.
    pub forward: Vec3,
    pub now_secs: f32,
    pub dt: f32,
}

impl AmbientContext {
    pub fn new(player: Vec3, forward: Vec3, now_secs: f32, dt: f32) -> Self {
        Self {
            player,
            forward: Vec3::new(forward.x, 0.0, forward.z).normalize_or_zero(),
            now_secs,
            dt: dt.max(0.0),
        }
    }
}

/// What one pool update did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AmbientUpdate {
    pub spawned: Vec<u64>,
    pub removed: Vec<u64>,
}

impl AmbientUpdate {
    pub fn recycled(&self) -> usize {
        self.removed.len()
    }
}

/// Deterministic integer RNG (xorshift64*), so traffic is reproducible in tests
/// and across machines without depending on the `rand` version.
#[derive(Clone, Debug)]
pub struct DeterministicRng {
    state: u64,
}

impl DeterministicRng {
    pub fn new(seed: u64) -> Self {
        Self {
            state: (seed ^ 0x9E37_79B9_7F4A_7C15) | 1,
        }
    }

    pub fn next_u32(&mut self) -> u32 {
        let mut state = self.state;
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        self.state = state;
        (state.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) as u32
    }

    /// Uniform `[0, 1)`.
    pub fn next_unit(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / 16_777_216.0
    }

    pub fn range(&mut self, low: f32, high: f32) -> f32 {
        if high <= low {
            return low;
        }
        low + self.next_unit() * (high - low)
    }

    pub fn index(&mut self, len: usize) -> usize {
        if len == 0 {
            return 0;
        }
        self.next_u32() as usize % len
    }
}

/// Recycled ambient traffic pool.
#[derive(Clone, Debug)]
pub struct AmbientTrafficPool {
    quality: TrafficQuality,
    capacity: usize,
    rng: DeterministicRng,
    vehicles: Vec<AmbientVehicle>,
    next_id: u64,
    spawn_min_m: f32,
    spawn_max_m: f32,
    despawn_m: f32,
    frustum_min_m: f32,
    frustum_cos: f32,
    spawned_total: u64,
    recycled_total: u64,
    /// Fixed-tick clock used by every reservation window.
    tick: u64,
    /// Persistent static hulls (the authored parked tram) held for the horizon.
    static_footprints: Vec<SweptEnvelope>,
    /// Seeded once, the first time the pool sees a lane network.
    footprints_seeded: bool,
    /// Physical registry hulls republished every tick by the host.
    physical: Vec<PhysicalTrafficBody>,
    /// Ambient grants with their clearing window.
    reservations: TrafficReservations,
    /// Lane slots owned by physical hulls.
    slots: LaneSlotTable,
    stats: TrafficTickStats,
    promoted_total: u64,
}

impl AmbientTrafficPool {
    pub fn new(quality: TrafficQuality, seed: u64) -> Self {
        Self {
            quality,
            capacity: quality.pool_size(),
            rng: DeterministicRng::new(seed),
            vehicles: Vec::new(),
            next_id: 1,
            spawn_min_m: AMBIENT_SPAWN_MIN_M,
            spawn_max_m: AMBIENT_SPAWN_MAX_M,
            despawn_m: AMBIENT_DESPAWN_M,
            frustum_min_m: AMBIENT_FRUSTUM_MIN_M,
            frustum_cos: AMBIENT_FRUSTUM_HALF_ANGLE_DEG.to_radians().cos(),
            spawned_total: 0,
            recycled_total: 0,
            tick: 0,
            static_footprints: Vec::new(),
            footprints_seeded: false,
            physical: Vec::new(),
            reservations: TrafficReservations::new(),
            slots: LaneSlotTable::new(),
            stats: TrafficTickStats::default(),
            promoted_total: 0,
        }
    }

    pub fn quality(&self) -> TrafficQuality {
        self.quality
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Caps the live pool below the quality tier's default budget (the CQ
    /// hero map runs 8 / 12 / 16 to stay conservative on 16 GB machines).
    pub fn set_capacity_cap(&mut self, cap: usize) {
        self.capacity = cap.clamp(1, self.quality.pool_size());
    }

    /// Builder form of [`Self::set_capacity_cap`].
    pub fn with_capacity_cap(mut self, cap: usize) -> Self {
        self.set_capacity_cap(cap);
        self
    }

    pub fn vehicles(&self) -> &[AmbientVehicle] {
        &self.vehicles
    }

    pub fn spawned_total(&self) -> u64 {
        self.spawned_total
    }

    pub fn recycled_total(&self) -> u64 {
        self.recycled_total
    }

    pub fn vehicle_position(&self, net: &LaneNetwork, vehicle: &AmbientVehicle) -> Option<Vec3> {
        net.point_at(vehicle.lane, vehicle.distance_along_m)
    }

    /// True when a spawn point at `pos` would pop in view of the player.
    pub fn spawn_point_is_culled(&self, pos: Vec3, player: Vec3, forward: Vec3) -> bool {
        let delta = pos - player;
        let distance = delta.length();
        if distance >= self.frustum_min_m {
            return true;
        }
        if distance < 1e-3 {
            return false;
        }
        delta.dot(forward) / distance < self.frustum_cos
    }

    /// Fixed-tick clock of the pool.
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// Counters for the previous fixed tick (W0 `--stats` hook).
    pub fn stats(&self) -> TrafficTickStats {
        self.stats
    }

    /// Static hulls held for the whole run (the authored parked tram).
    pub fn static_footprints(&self) -> &[SweptEnvelope] {
        &self.static_footprints
    }

    /// Replaces the persistent static hulls. Tests use this to prove that a
    /// cleared footprint lets a blocked queue move again.
    pub fn set_static_footprints(&mut self, footprints: Vec<SweptEnvelope>) {
        self.footprints_seeded = true;
        self.static_footprints = footprints;
    }

    /// Physical registry hulls, republished every fixed tick.
    pub fn physical(&self) -> &[PhysicalTrafficBody] {
        &self.physical
    }

    /// Lane-slot owner when a physical hull holds the slot.
    pub fn lane_slot_owner(&self, slot: LaneSlot) -> Option<u32> {
        self.slots.owner(slot)
    }

    pub fn slot_claims(&self) -> usize {
        self.slots.len()
    }

    /// Promotions this pool has handed to the physical registry.
    pub fn promoted_total(&self) -> u64 {
        self.promoted_total
    }

    /// Current occupancy snapshot (static hulls, physical hulls, live grants).
    pub fn occupancy(&self) -> OccupancySnapshot {
        self.snapshot(self.tick, 0.0)
    }

    pub fn ambient_archetype(&self, id: u64) -> Option<AmbientArchetype> {
        self.vehicles
            .iter()
            .find(|vehicle| vehicle.id == id)
            .map(|vehicle| vehicle.archetype)
    }

    /// Publishes the physical registry hulls. Ownership of every reported lane
    /// slot moves to the physical body, so an ambient car can never simulate a
    /// slot that already has a physics body in it.
    pub fn publish_physical(&mut self, bodies: Vec<PhysicalTrafficBody>) -> usize {
        let mut bodies = bodies;
        bodies.sort_by_key(|body| body.vehicle_id);
        bodies.dedup_by_key(|body| body.vehicle_id);
        self.physical = bodies;
        self.slots.clear();
        let mut claimed = 0;
        for body in &self.physical {
            let Some((lane, distance)) = body.lane else {
                continue;
            };
            let (first, last) = LaneSlot::span(lane, distance, body.half_length_m);
            for bucket in first.bucket..=last.bucket {
                if self.slots.claim(LaneSlot { lane, bucket }, body.vehicle_id) {
                    claimed += 1;
                }
            }
        }
        claimed
    }

    /// Releases one physical hull's slots and occupancy.
    pub fn release_physical(&mut self, vehicle_id: u32) -> bool {
        let before = self.physical.len();
        self.physical.retain(|body| body.vehicle_id != vehicle_id);
        self.slots.release_vehicle(vehicle_id);
        self.reservations
            .release(TrafficActor::physical(vehicle_id));
        self.physical.len() != before
    }

    /// Atomic ambient → physical promotion.
    ///
    /// The kinematic actor leaves the pool in the same call that claims the lane
    /// slot for `vehicle_id`, so no tick can ever simulate both bodies in that
    /// slot. The host spawns the physics body from the returned ticket.
    pub fn promote_to_physical(
        &mut self,
        net: &LaneNetwork,
        ambient_id: u64,
        vehicle_id: u32,
    ) -> Option<PromotionTicket> {
        let index = self
            .vehicles
            .iter()
            .position(|vehicle| vehicle.id == ambient_id)?;
        let slot = LaneSlot::containing(
            self.vehicles[index].lane,
            self.vehicles[index].distance_along_m,
        );
        if let Some(owner) = self.slots.owner(slot)
            && owner != vehicle_id
        {
            return None;
        }
        let vehicle = self.vehicles.remove(index);
        self.slots.claim(slot, vehicle_id);
        self.reservations.release(TrafficActor::ambient(ambient_id));
        let position = net
            .point_at(vehicle.lane, vehicle.distance_along_m)
            .unwrap_or(Vec3::ZERO);
        let yaw = net
            .yaw_at(vehicle.lane, vehicle.distance_along_m)
            .unwrap_or(0.0);
        let ticket = PromotionTicket {
            ambient_id,
            vehicle_id,
            archetype: vehicle.archetype,
            lane: vehicle.lane,
            distance_along_m: vehicle.distance_along_m,
            slot,
            position,
            yaw,
            speed_mps: vehicle.speed_mps,
        };
        // The physical hull owns its space immediately, before the host
        // republishes its body list on the next tick.
        self.physical.push(PhysicalTrafficBody {
            vehicle_id,
            center: position,
            yaw,
            half_length_m: vehicle.archetype.length_m() * 0.5,
            half_width_m: vehicle.archetype.half_width_m(),
            height_m: vehicle.archetype.height_m(),
            speed_mps: 0.0,
            lane: Some((vehicle.lane, vehicle.distance_along_m)),
        });
        self.promoted_total += 1;
        Some(ticket)
    }

    /// Test seam: inserts one ambient actor without going through the annulus.
    #[cfg(test)]
    pub(crate) fn insert_ambient(
        &mut self,
        lane: u32,
        distance_along_m: f32,
        archetype: AmbientArchetype,
    ) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.vehicles.push(AmbientVehicle {
            id,
            lane,
            distance_along_m,
            speed_mps: archetype.cruise_mps(),
            archetype,
            spawned_at_secs: 0.0,
            waited_secs: 0.0,
            blocked_ticks: 0,
            recovery_ticks: 0,
        });
        id
    }

    /// Test seam: reverses the actor vector so a fixture can prove the result
    /// does not depend on iteration / insertion order.
    #[cfg(test)]
    pub(crate) fn reverse_actors(&mut self) {
        self.vehicles.reverse();
    }

    /// Snapshot of every actor's swept envelope for one fixed tick.
    fn snapshot(&self, tick: u64, dt: f32) -> OccupancySnapshot {
        let mut envelopes: Vec<SweptEnvelope> = Vec::with_capacity(
            self.static_footprints.len() + self.physical.len() + self.reservations.len(),
        );
        envelopes.extend(self.static_footprints.iter().copied());
        envelopes.extend(
            self.physical
                .iter()
                .map(|body| body.envelope(tick, dt.max(0.0))),
        );
        envelopes.extend(self.reservations.envelopes().copied());
        OccupancySnapshot::from_envelopes(envelopes)
    }

    /// Seeds the authored parked tram the first time a network is seen. The
    /// footprint is only added when a tram track actually passes under it, so a
    /// different city document never inherits an invisible hull.
    fn ensure_authored_footprints(&mut self, net: &LaneNetwork) {
        if self.footprints_seeded {
            return;
        }
        self.footprints_seeded = true;
        let center = Vec3::new(PARKED_TRAM_XZ[0], 0.0, PARKED_TRAM_XZ[1]);
        let present = net.lanes().iter().any(|lane| {
            lane.is_tram_track
                && net
                    .run(lane.id)
                    .is_some_and(|run| run.closest(center).2 <= AUTHORED_FOOTPRINT_MATCH_M)
        });
        if present {
            self.static_footprints.push(authored_parked_tram_envelope());
        }
    }

    /// Advances the pool one fixed tick.
    ///
    /// Occupancy is snapshotted once, movements are proposed from that
    /// snapshot, overlapping swept envelopes are resolved in a stable order
    /// (tram, physical hulls, then ambient actors by id) and only then are the
    /// positions committed. The result therefore never depends on the order
    /// actors were inserted into the vector.
    pub fn update(
        &mut self,
        net: &LaneNetwork,
        ctx: AmbientContext,
        blocked: &[u32],
    ) -> AmbientUpdate {
        let blocked: BTreeSet<u32> = blocked.iter().copied().collect();
        let mut update = AmbientUpdate::default();
        self.ensure_authored_footprints(net);
        self.tick = self.tick.saturating_add(1);
        let tick = self.tick;
        let dt = ctx.dt;
        let released_reservations = self.reservations.release_expired(tick);
        self.stats = TrafficTickStats {
            tick,
            released_reservations,
            ..TrafficTickStats::default()
        };

        // 1. Recycle dead-lane and out-of-range actors (unchanged contract).
        let mut alive: Vec<AmbientVehicle> = Vec::with_capacity(self.vehicles.len());
        for vehicle in std::mem::take(&mut self.vehicles) {
            let Some(position) = self.vehicle_position(net, &vehicle) else {
                update.removed.push(vehicle.id);
                continue;
            };
            if position.distance(ctx.player) > self.despawn_m {
                update.removed.push(vehicle.id);
                continue;
            }
            alive.push(vehicle);
        }
        // 2. Stable actor order, independent of vector insertion order.
        alive.sort_by_key(|vehicle| vehicle.id);

        // 3. Snapshot occupancy exactly once for this fixed tick. Every live
        //    actor holds its current hull, so a later proposal can never move
        //    into a space an earlier actor still occupies.
        let mut occupancy = self.snapshot(tick, dt);
        for vehicle in &alive {
            occupancy.push(self.swept_move(
                net,
                vehicle,
                vehicle.lane,
                vehicle.distance_along_m,
                tick,
            ));
        }
        self.stats.occupancy = occupancy.len();

        // 4. Propose from the snapshot, then grant in priority order and commit.
        let proposals: Vec<Proposal> = alive
            .iter()
            .map(|vehicle| self.propose(net, vehicle, &alive, &ctx, &blocked, &occupancy))
            .collect();
        self.stats.proposals = proposals.len();

        let mut committed: Vec<AmbientVehicle> = Vec::with_capacity(alive.len());
        for proposal in &proposals {
            let grant = self.grant(net, dt, tick, &blocked, &mut occupancy, proposal);
            let mut vehicle = grant.vehicle;
            vehicle.lane = grant.lane;
            vehicle.distance_along_m = grant.distance_along_m;
            vehicle.speed_mps = grant.speed_mps.clamp(0.0, MAX_AMBIENT_SPEED_MPS);
            // Held, or creeping at a fraction of a metre per second behind a
            // blocked zone, both count as waiting for the queue metrics.
            let waiting = grant.held || vehicle.speed_mps < 0.5;
            if waiting {
                vehicle.waited_secs += dt.max(0.0);
                vehicle.blocked_ticks = vehicle.blocked_ticks.saturating_add(1);
            } else {
                vehicle.waited_secs = 0.0;
                vehicle.blocked_ticks = 0;
            }
            vehicle.recovery_ticks = if grant.recovered {
                vehicle.recovery_ticks.saturating_add(1)
            } else {
                0
            };
            self.stats.granted += usize::from(!grant.held);
            self.stats.truncated += usize::from(grant.truncated);
            self.stats.rerouted += usize::from(grant.rerouted);
            self.stats.held += usize::from(grant.held);
            self.stats.recovered += usize::from(grant.recovered);
            self.stats.conflict_checks += grant.checks;
            self.stats.longest_wait_secs = self.stats.longest_wait_secs.max(vehicle.waited_secs);
            occupancy.push(grant.envelope);
            self.reservations.insert(grant.envelope);

            // A queue that cannot clear is recycled only out of view, so the
            // pool never pops a taxi out in front of the player.
            let out_of_view = self.vehicle_position(net, &vehicle).is_none_or(|position| {
                self.spawn_point_is_culled(position, ctx.player, ctx.forward)
            });
            let stuck_secs = vehicle.blocked_ticks as f32 * dt.max(0.0);
            if waiting && stuck_secs > BLOCKED_RECYCLE_SECS && out_of_view {
                update.removed.push(vehicle.id);
                self.reservations.release(TrafficActor::ambient(vehicle.id));
                self.stats.recycled_stuck += 1;
                continue;
            }
            committed.push(vehicle);
        }
        self.stats.worst_penetration_m = occupancy.worst_penetration();
        self.vehicles = committed;
        self.recycled_total += update.removed.len() as u64;

        // 5. Refill the pool from free annulus lanes.
        let mut attempts = 0;
        while self.vehicles.len() < self.capacity && attempts < self.capacity * 16 {
            attempts += 1;
            let Some(vehicle) = self.try_spawn(net, &ctx, &blocked) else {
                continue;
            };
            update.spawned.push(vehicle.id);
            self.vehicles.push(vehicle);
        }
        self.stats.actors = self.vehicles.len();
        update
    }

    fn desired_speed(&self, net: &LaneNetwork, vehicle: &AmbientVehicle, now_secs: f32) -> f32 {
        let Some(lane) = net.lane(vehicle.lane) else {
            return 0.0;
        };
        let mut desired = vehicle.archetype.cruise_mps().min(lane.speed_limit_mps);
        if let Some(phase) = net.phase_for_lane(vehicle.lane, now_secs) {
            let remaining = (lane.length_m - vehicle.distance_along_m).max(0.0);
            // Virtual stop line 6 m before the junction.
            let stop_gap = 6.0;
            let ability = ((remaining - stop_gap) / IDM_LOOKAHEAD_M).clamp(0.0, 1.0);
            desired = match phase {
                SignalPhase::Red => desired * ability,
                SignalPhase::Amber => desired * ability * 0.6,
                SignalPhase::Green | SignalPhase::Uncontrolled => desired,
            };
        }
        desired.max(0.0)
    }

    /// One movement proposal, computed from the tick snapshot only.
    fn propose(
        &self,
        net: &LaneNetwork,
        vehicle: &AmbientVehicle,
        alive: &[AmbientVehicle],
        ctx: &AmbientContext,
        blocked: &BTreeSet<u32>,
        occupancy: &OccupancySnapshot,
    ) -> Proposal {
        let params = IdmParams::default();
        let position = self.vehicle_position(net, vehicle).unwrap_or(Vec3::ZERO);
        let leader = self.scan_leaders(net, vehicle, position, alive, occupancy);
        let mut desired = self.desired_speed(net, vehicle, ctx.now_secs);
        let mut gap = f32::INFINITY;
        let mut lead_speed = 0.0;
        if let Some(leader) = &leader {
            gap = leader.gap_m;
            lead_speed = leader.speed_mps;
            // Braking-distance-aware ceiling: never keep more speed than can be
            // stopped inside the remaining gap.
            let ceiling = braking_speed_limit(gap - params.s0, params.b_comf);
            desired = desired.min(ceiling);
        }
        let accel = idm_accel_with(&params, vehicle.speed_mps, desired, gap, lead_speed);
        let speed = (vehicle.speed_mps + accel * ctx.dt.max(0.0)).clamp(0.0, MAX_AMBIENT_SPEED_MPS);
        let (lane, distance, dead_end) = advance(
            net,
            vehicle.lane,
            vehicle.distance_along_m,
            speed * ctx.dt.max(0.0),
            blocked,
        );
        Proposal {
            vehicle: *vehicle,
            lane,
            distance_along_m: distance,
            speed_mps: if dead_end { 0.0 } else { speed },
        }
    }

    /// Leader selection: same-lane gap, adjacent/merging lane conflict and
    /// crossing hulls. Ties break on actor priority, never on insertion order.
    fn scan_leaders(
        &self,
        net: &LaneNetwork,
        vehicle: &AmbientVehicle,
        position: Vec3,
        alive: &[AmbientVehicle],
        occupancy: &OccupancySnapshot,
    ) -> Option<TrafficLeader> {
        let segment = net.lane(vehicle.lane)?;
        let direction = net
            .tangent_at(vehicle.lane, vehicle.distance_along_m)
            .unwrap_or_else(|| segment.direction());
        if direction.length_squared() < 0.25 {
            return None;
        }
        let right = Vec3::new(direction.z, 0.0, -direction.x);
        let my_half_length = vehicle.archetype.length_m() * 0.5;
        let my_half_width = vehicle.archetype.half_width_m();
        let own_hull = SweptEnvelope::hull(
            TrafficActor::ambient(vehicle.id),
            position,
            my_half_length,
            my_half_width,
            net.yaw_at(vehicle.lane, vehicle.distance_along_m)
                .unwrap_or_else(|| segment.yaw()),
            vehicle.archetype.height_m(),
            0,
            1,
        );
        let mut best: Option<TrafficLeader> = None;

        for other in alive {
            if other.id == vehicle.id {
                continue;
            }
            let Some(other_position) = net.point_at(other.lane, other.distance_along_m) else {
                continue;
            };
            let delta = other_position - position;
            let along = delta.dot(direction);
            if along <= 0.0 || along > IDM_LOOKAHEAD_M + other.archetype.length_m() {
                continue;
            }
            let lateral = delta.dot(right).abs();
            let same_lane = other.lane == vehicle.lane;
            let lateral_limit = my_half_width
                + other.archetype.half_width_m()
                + if same_lane { 0.0 } else { MERGE_LATERAL_M };
            if lateral > lateral_limit {
                continue;
            }
            // Another deck is not a merge.
            if !same_lane && delta.y.abs() > 1.5 {
                continue;
            }
            let gap = along - my_half_length - other.archetype.length_m() * 0.5;
            pick_leader(
                &mut best,
                TrafficActor::ambient(other.id),
                gap.max(0.0),
                other.speed_mps,
                !same_lane,
            );
        }

        for envelope in occupancy.envelopes() {
            if envelope.actor.kind == TrafficActorKind::Ambient {
                // Ambient cars are handled from their exact lane distance above.
                continue;
            }
            if !own_hull.y_overlaps(envelope) {
                // A flyover car never brakes for the tram on the deck below.
                continue;
            }
            let delta = envelope.center() - position;
            let along = delta.dot(direction);
            if along <= 0.0 || along > IDM_LOOKAHEAD_M + 24.0 {
                continue;
            }
            let extent_x = 0.5 * (envelope.max_x - envelope.min_x);
            let extent_z = 0.5 * (envelope.max_z - envelope.min_z);
            let extent_along = extent_x * direction.x.abs() + extent_z * direction.z.abs();
            let extent_lateral = extent_x * right.x.abs() + extent_z * right.z.abs();
            if delta.dot(right).abs() > my_half_width + extent_lateral + MERGE_LATERAL_M {
                continue;
            }
            let gap = along - my_half_length - extent_along;
            let speed = self.physical_speed(envelope.actor);
            pick_leader(&mut best, envelope.actor, gap.max(0.0), speed, true);
        }
        best
    }

    fn physical_speed(&self, actor: TrafficActor) -> f32 {
        if actor.kind != TrafficActorKind::Physical {
            return 0.0;
        }
        self.physical
            .iter()
            .find(|body| body.vehicle_id as u64 == actor.id)
            .map_or(0.0, |body| body.speed_mps)
    }

    /// Swept envelope of one ambient car moving to `lane`/`distance_along_m`.
    fn swept_move(
        &self,
        net: &LaneNetwork,
        vehicle: &AmbientVehicle,
        lane: u32,
        distance_along_m: f32,
        tick: u64,
    ) -> SweptEnvelope {
        let from = self.vehicle_position(net, vehicle).unwrap_or(Vec3::ZERO);
        let from_yaw = net
            .yaw_at(vehicle.lane, vehicle.distance_along_m)
            .unwrap_or(0.0);
        let to = net.point_at(lane, distance_along_m).unwrap_or(from);
        let to_yaw = net.yaw_at(lane, distance_along_m).unwrap_or(from_yaw);
        SweptEnvelope::swept(
            TrafficActor::ambient(vehicle.id),
            (from, from_yaw),
            (to, to_yaw),
            vehicle.archetype.length_m() * 0.5,
            vehicle.archetype.half_width_m(),
            vehicle.archetype.height_m(),
            tick,
            tick.saturating_add(1),
        )
    }

    /// Physical slot owner blocking `lane`/`distance`, if any.
    fn slot_conflict(
        &self,
        lane: u32,
        distance_along_m: f32,
        half_length_m: f32,
        ignore: Option<u32>,
    ) -> Option<u32> {
        let (first, last) = LaneSlot::span(lane, distance_along_m, half_length_m);
        for bucket in first.bucket..=last.bucket {
            if let Some(owner) = self.slots.owner(LaneSlot { lane, bucket })
                && Some(owner) != ignore
            {
                return Some(owner);
            }
        }
        None
    }

    /// How long a grant holds its space: one tick, unless the hull is still
    /// clearing a static footprint, in which case the reservation lasts until
    /// its rear has passed.
    fn reservation_window(
        &self,
        envelope: &SweptEnvelope,
        vehicle: &AmbientVehicle,
        dt: f32,
        tick: u64,
    ) -> u64 {
        let mut ticks = 1u64;
        if dt > 0.0
            && self
                .static_footprints
                .iter()
                .any(|footprint| footprint.xz_overlaps(envelope))
        {
            let clearance = vehicle.archetype.length_m()
                + 2.0 * OCCUPANCY_MARGIN_M
                + (envelope.max_x - envelope.min_x);
            let needed = (clearance / vehicle.speed_mps.max(1.0) / dt).ceil() as u64;
            ticks = ticks.max(needed);
        }
        tick.saturating_add(ticks)
    }

    /// Resolves one proposal against the snapshot and the grants already made
    /// this tick. Returns the committed move plus the counters it produced.
    fn grant(
        &self,
        net: &LaneNetwork,
        dt: f32,
        tick: u64,
        blocked: &BTreeSet<u32>,
        occupancy: &mut OccupancySnapshot,
        proposal: &Proposal,
    ) -> GrantedMove {
        let vehicle = proposal.vehicle;
        let half_length = vehicle.archetype.length_m() * 0.5;
        let mut checks = 0usize;
        let mut chosen: Option<(u32, f32, f32)> = None;
        let mut truncated = false;
        let mut rerouted = false;

        let full = self.swept_move(
            net,
            &vehicle,
            proposal.lane,
            proposal.distance_along_m,
            tick,
        );
        checks += 1;
        let full_free = occupancy
            .first_conflict(&full.padded(OCCUPANCY_MARGIN_M))
            .is_none()
            && self
                .slot_conflict(proposal.lane, proposal.distance_along_m, half_length, None)
                .is_none();
        if full_free {
            chosen = Some((proposal.lane, proposal.distance_along_m, proposal.speed_mps));
        } else if proposal.lane == vehicle.lane {
            // Truncate the travel to the last conflict-free fraction so the car
            // stops before the blocked zone instead of entering it.
            let mut low = 0.0f32;
            let mut high = 1.0f32;
            let mut best: Option<f32> = None;
            for _ in 0..TRUNCATION_STEPS {
                let mid = 0.5 * (low + high);
                let distance = vehicle.distance_along_m
                    + (proposal.distance_along_m - vehicle.distance_along_m) * mid;
                let envelope = self.swept_move(net, &vehicle, proposal.lane, distance, tick);
                checks += 1;
                let free = occupancy
                    .first_conflict(&envelope.padded(OCCUPANCY_MARGIN_M))
                    .is_none()
                    && self
                        .slot_conflict(proposal.lane, distance, half_length, None)
                        .is_none();
                if free {
                    low = mid;
                    best = Some(mid);
                } else {
                    high = mid;
                }
            }
            if let Some(fraction) = best
                && fraction > 0.02
            {
                let distance = vehicle.distance_along_m
                    + (proposal.distance_along_m - vehicle.distance_along_m) * fraction;
                chosen = Some((proposal.lane, distance, proposal.speed_mps * fraction));
                truncated = true;
            }
        }

        if chosen.is_none()
            && vehicle.speed_mps <= REROUTE_MAX_SPEED_MPS
            && let Some((lane, distance)) =
                self.legal_alternative(net, &vehicle, occupancy, tick, blocked, &mut checks)
        {
            chosen = Some((lane, distance, 0.0));
            rerouted = true;
        }

        let held = chosen.is_none();
        let (lane, mut distance, mut speed) =
            chosen.unwrap_or((vehicle.lane, vehicle.distance_along_m, 0.0));
        let mut envelope = self.swept_move(net, &vehicle, lane, distance, tick);
        let mut recovered = false;
        if held
            && vehicle.speed_mps <= RECOVERY_MAX_SPEED_MPS
            && vehicle.recovery_ticks < MAX_RECOVERY_TICKS
            && let Some(conflict) = occupancy.first_conflict(&envelope.padded(OCCUPANCY_MARGIN_M))
        {
            // Bounded low-speed recovery: step the hull out of a residual
            // overlap instead of leaving two bodies interpenetrating.
            let segment = net.lane(lane);
            let direction = net.tangent_at(lane, distance).unwrap_or(Vec3::X);
            let limit = segment.map_or(distance, |segment| segment.length_m);
            let ahead = (conflict.center() - envelope.center()).dot(direction) >= 0.0;
            let step = if ahead {
                -RECOVERY_STEP_M
            } else {
                RECOVERY_STEP_M
            };
            let candidate = (distance + step).clamp(0.0, limit);
            let candidate_envelope = self.swept_move(net, &vehicle, lane, candidate, tick);
            checks += 1;
            // Accept the step when it moves the hull away from the blocking body
            // and does not open a new contact: a deep overlap needs many bounded
            // steps, so the test has to be directional, not just "clear or not".
            let before = (envelope.center() - conflict.center()).length_squared();
            let after = (candidate_envelope.center() - conflict.center()).length_squared();
            let contacts = occupancy.conflict_count(&candidate_envelope.padded(OCCUPANCY_MARGIN_M));
            if after > before + 1e-6 && contacts <= 1 {
                distance = candidate;
                envelope = candidate_envelope;
                recovered = true;
                speed = 0.0;
            }
        }
        let leave_tick = self.reservation_window(&envelope, &vehicle, dt, tick);
        GrantedMove {
            vehicle,
            lane,
            distance_along_m: distance,
            speed_mps: speed,
            envelope: SweptEnvelope {
                leave_tick,
                ..envelope
            },
            truncated,
            rerouted,
            held,
            recovered,
            checks,
        }
    }

    /// A legal alternative when the proposal is blocked: an adjacent lane, or a
    /// free successor at the lane end. `None` means the car must stop.
    fn legal_alternative(
        &self,
        net: &LaneNetwork,
        vehicle: &AmbientVehicle,
        occupancy: &OccupancySnapshot,
        tick: u64,
        blocked: &BTreeSet<u32>,
        checks: &mut usize,
    ) -> Option<(u32, f32)> {
        let segment = net.lane(vehicle.lane)?;
        let half_length = vehicle.archetype.length_m() * 0.5;
        let mut candidates: Vec<(u32, f32)> = Vec::new();
        for adjacent in [segment.left, segment.right].into_iter().flatten() {
            let Some(next) = net.lane(adjacent) else {
                continue;
            };
            if next.is_tram_track || blocked.contains(&next.id) || !net.lane_car_eligible(next.id) {
                continue;
            }
            let next_dir = net
                .tangent_at(next.id, 0.0)
                .unwrap_or_else(|| next.direction());
            let current_dir = net
                .tangent_at(segment.id, vehicle.distance_along_m)
                .unwrap_or_else(|| segment.direction());
            if next_dir.dot(current_dir) < 0.7 {
                continue;
            }
            candidates.push((next.id, vehicle.distance_along_m.min(next.length_m)));
        }
        if segment.length_m - vehicle.distance_along_m < 2.0 {
            for next in net.onward_lanes(segment.id) {
                let Some(next_lane) = net.lane(next) else {
                    continue;
                };
                if next_lane.is_tram_track
                    || blocked.contains(&next)
                    || !net.lane_car_eligible(next)
                {
                    continue;
                }
                candidates.push((next, 0.0));
            }
        }
        for (lane, distance) in candidates {
            if self
                .slot_conflict(lane, distance, half_length, None)
                .is_some()
            {
                continue;
            }
            let envelope = self.swept_move(net, vehicle, lane, distance, tick);
            *checks += 1;
            if occupancy
                .first_conflict(&envelope.padded(OCCUPANCY_MARGIN_M))
                .is_none()
            {
                return Some((lane, distance));
            }
        }
        None
    }

    /// True when the lane path ahead stays clear of every static hull, so a car
    /// spawned here is not trapped behind a parked tram with no way out.
    fn escape_clear(&self, net: &LaneNetwork, lane: u32, distance_along_m: f32) -> bool {
        if self.static_footprints.is_empty() {
            return true;
        }
        let empty = BTreeSet::new();
        let mut lane = lane;
        let mut distance = distance_along_m;
        let mut travelled = 0.0f32;
        for _ in 0..ESCAPE_LANE_HOPS {
            let Some(segment) = net.lane(lane) else {
                return true;
            };
            let mut probe = distance;
            while probe <= segment.length_m {
                let Some(point) = net.point_at(lane, probe) else {
                    break;
                };
                if self.static_footprints.iter().any(|footprint| {
                    footprint.contains_xz(point)
                        && point.y >= footprint.bottom_y
                        && point.y <= footprint.top_y
                }) {
                    return false;
                }
                probe += 4.0;
            }
            travelled += (segment.length_m - distance).max(0.0);
            if travelled > ESCAPE_LOOKAHEAD_M {
                return true;
            }
            match net.next_lane_car(lane, &empty) {
                Some(next) => {
                    lane = next;
                    distance = 0.0;
                }
                None => return true,
            }
        }
        true
    }

    fn try_spawn(
        &mut self,
        net: &LaneNetwork,
        ctx: &AmbientContext,
        blocked: &BTreeSet<u32>,
    ) -> Option<AmbientVehicle> {
        let mut candidates: Vec<u32> = Vec::new();
        for lane in net.lanes() {
            if blocked.contains(&lane.id) || lane.is_tram_track || !net.lane_car_eligible(lane.id) {
                continue;
            }
            let Some(center) = net.lane_center(lane.id) else {
                continue;
            };
            let distance = center.distance(ctx.player);
            if (self.spawn_min_m..=self.spawn_max_m).contains(&distance) {
                candidates.push(lane.id);
            }
        }
        if candidates.is_empty() {
            return None;
        }
        for _ in 0..6 {
            let lane_id = candidates[self.rng.index(candidates.len())];
            let Some(lane) = net.lane(lane_id) else {
                continue;
            };
            let distance = self.rng.range(0.15, 0.85) * lane.length_m;
            let archetype = AmbientArchetype::ALL[self.rng.index(AmbientArchetype::ALL.len())];
            let Some(position) = net.point_at(lane_id, distance) else {
                continue;
            };
            let to_player = position.distance(ctx.player);
            if !(self.spawn_min_m..=self.spawn_max_m).contains(&to_player) {
                continue;
            }
            if !self.spawn_point_is_culled(position, ctx.player, ctx.forward) {
                continue;
            }
            if self.vehicles.iter().any(|other| {
                other.lane == lane_id
                    && (other.distance_along_m - distance).abs() < AMBIENT_MIN_SPACING_M
            }) {
                continue;
            }
            // Never spawn into a slot a physical registry hull already simulates.
            let half_length = archetype.length_m() * 0.5;
            if self
                .slot_conflict(lane_id, distance, half_length, None)
                .is_some()
            {
                continue;
            }
            let envelope = SweptEnvelope::hull(
                TrafficActor::ambient(self.next_id),
                position,
                half_length,
                archetype.half_width_m(),
                net.yaw_at(lane_id, distance).unwrap_or_else(|| lane.yaw()),
                archetype.height_m(),
                self.tick,
                self.tick.saturating_add(1),
            );
            if self
                .static_footprints
                .iter()
                .any(|footprint| footprint.conflicts(&envelope.padded(OCCUPANCY_MARGIN_M)))
            {
                continue;
            }
            if self.physical.iter().any(|body| {
                body.envelope(self.tick, 0.0)
                    .conflicts(&envelope.padded(OCCUPANCY_MARGIN_M))
            }) {
                continue;
            }
            // A car that would be trapped behind a static hull is not a valid
            // spawn: it would queue forever in view.
            if !self.escape_clear(net, lane_id, distance) {
                continue;
            }
            let id = self.next_id;
            self.next_id += 1;
            self.spawned_total += 1;
            return Some(AmbientVehicle {
                id,
                lane: lane_id,
                distance_along_m: distance,
                speed_mps: archetype.cruise_mps().min(lane.speed_limit_mps),
                archetype,
                spawned_at_secs: ctx.now_secs,
                waited_secs: 0.0,
                blocked_ticks: 0,
                recovery_ticks: 0,
            });
        }
        None
    }
}

/// One car's proposed movement for the tick, derived from the snapshot.
#[derive(Clone, Copy, Debug)]
struct Proposal {
    vehicle: AmbientVehicle,
    lane: u32,
    distance_along_m: f32,
    speed_mps: f32,
}

/// The movement actually granted to one car this tick.
#[derive(Clone, Copy, Debug)]
struct GrantedMove {
    vehicle: AmbientVehicle,
    lane: u32,
    distance_along_m: f32,
    speed_mps: f32,
    envelope: SweptEnvelope,
    truncated: bool,
    rerouted: bool,
    held: bool,
    recovered: bool,
    checks: usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metamap::schema::{
        ChunkCoord, CityMetaMap, DistrictId, MetaChunk, MetaLaneSegment, MetaRoadNode,
    };

    fn node(id: u32, name: &str, pos: [f32; 3]) -> MetaRoadNode {
        MetaRoadNode {
            id,
            name: String::from(name),
            pos,
            junction_id: None,
            width_m: 3.5,
            lane_kind: LaneKindTag::Road,
            stop: None,
        }
    }

    fn lane(
        id: u32,
        from: u32,
        to: u32,
        class: RoadClass,
        left: Option<u32>,
        right: Option<u32>,
    ) -> MetaLaneSegment {
        MetaLaneSegment {
            id,
            street_name: String::from("Test Avenue"),
            district: DistrictId::Central,
            class,
            from_node: from,
            to_node: to,
            left_adjacent_lane: left,
            right_adjacent_lane: right,
            width_m: 3.5,
            speed_limit_mps: class.default_speed_mps(),
            is_tram_track: false,
            control_points: Vec::new(),
            lane_kind: LaneKindTag::Road,
            two_way: false,
            stop_label: None,
            lanes_total: 1,
            bridge: false,
            tunnel: false,
        }
    }

    fn map(nodes: Vec<MetaRoadNode>, lanes: Vec<MetaLaneSegment>) -> CityMetaMap {
        CityMetaMap {
            schema_version: crate::metamap::schema::CITY_SCHEMA_VERSION,
            chunk_size_m: crate::metamap::schema::CHUNK_SIZE_M,
            chunks: vec![MetaChunk {
                coord: ChunkCoord::new(0, 0),
                district: DistrictId::Central,
                lane_count: lanes.len() as u32,
                building_lots: 0,
            }],
            nodes,
            lanes,
            intersections: Vec::new(),
            parked_vehicles: Vec::new(),
        }
    }

    /// Two-lane avenue with an overtaking pair: lane 1 is the straight
    /// continuation and lane 3 the parallel overtaking lane.
    fn overtaking_network() -> LaneNetwork {
        let nodes = vec![
            node(0, "a", [0.0, 0.0, 0.0]),
            node(1, "b", [40.0, 0.0, 0.0]),
            node(2, "c", [80.0, 0.0, 0.0]),
            node(3, "a2", [0.0, 0.0, 3.5]),
            node(4, "b2", [40.0, 0.0, 3.5]),
            node(5, "c2", [80.0, 0.0, 3.5]),
        ];
        let lanes = vec![
            lane(0, 0, 1, RoadClass::UrbanMain, None, Some(2)),
            lane(1, 1, 2, RoadClass::UrbanMain, None, Some(3)),
            lane(2, 3, 4, RoadClass::UrbanMain, Some(0), None),
            lane(3, 4, 5, RoadClass::UrbanMain, Some(1), None),
        ];
        let map = map(nodes, lanes);
        map.validate().expect("synthetic map is valid");
        LaneNetwork::from_metamap(&map)
    }

    /// Three parallel chains of 20 m lanes, long enough to fill the ambient
    /// annulus around the middle of the avenue.
    fn long_avenue() -> LaneNetwork {
        let chains = 3;
        let segments = 49;
        let step = 20.0f32;
        let mut nodes = Vec::new();
        let mut lanes = Vec::new();
        for chain in 0..chains {
            for index in 0..=segments {
                let id = (chain * (segments + 1) + index) as u32;
                nodes.push(node(
                    id,
                    &format!("n{chain}_{index}"),
                    [index as f32 * step, 0.0, chain as f32 * 3.5],
                ));
            }
        }
        for chain in 0..chains {
            for index in 0..segments {
                let from = (chain * (segments + 1) + index) as u32;
                let to = from + 1;
                let id = lanes.len() as u32;
                // Adjacent same-segment lanes overtake each other.
                let left = if chain > 0 {
                    Some(id - segments as u32)
                } else {
                    None
                };
                let right = if chain + 1 < chains {
                    Some(id + segments as u32)
                } else {
                    None
                };
                lanes.push(lane(id, from, to, RoadClass::UrbanMain, left, right));
            }
        }
        let map = map(nodes, lanes);
        map.validate().expect("avenue is valid");
        LaneNetwork::from_metamap(&map)
    }

    /// W2 fixture: one 40 m carriageway bending 16 m sideways, authored with
    /// `control_points` the way the W1 compiler emits a curved street.
    fn curved_map() -> CityMetaMap {
        let nodes = vec![
            node(0, "bend_in", [0.0, 0.0, 0.0]),
            node(1, "bend_out", [40.0, 0.0, 0.0]),
        ];
        let mut bend = lane(0, 0, 1, RoadClass::UrbanMain, None, None);
        bend.control_points = vec![
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 16.0],
            [20.0, 0.0, 16.0],
            [30.0, 0.0, 16.0],
            [40.0, 0.0, 0.0],
        ];
        let map = map(nodes, vec![bend]);
        map.validate().expect("curved fixture is valid");
        map
    }

    /// W2 fixture: two stacked decks plus the genuine same-level neighbour
    /// beside the lower one.
    ///
    /// * lane 0 — lower carriageway at `y = 0`, `z = 0`
    /// * lane 1 — flyover at `y = 7.2`, `z = 3.2`
    /// * lane 2 — same-level lane beside lane 0 at `y = 0`, `z = 3.2`
    ///
    /// Lanes 0 and 2 are the only pair that may change lanes into each other.
    fn stacked_deck_map() -> CityMetaMap {
        let nodes = vec![
            node(0, "lower_in", [0.0, 0.0, 0.0]),
            node(1, "lower_out", [40.0, 0.0, 0.0]),
            node(2, "upper_in", [0.0, 7.2, 3.2]),
            node(3, "upper_out", [40.0, 7.2, 3.2]),
            node(4, "level_in", [0.0, 0.0, 3.2]),
            node(5, "level_out", [40.0, 0.0, 3.2]),
        ];
        let lanes = vec![
            lane(0, 0, 1, RoadClass::UrbanMain, None, None),
            lane(1, 2, 3, RoadClass::UrbanMain, None, None),
            lane(2, 4, 5, RoadClass::UrbanMain, None, None),
        ];
        let map = map(nodes, lanes);
        map.validate().expect("stacked fixture is valid");
        map
    }

    #[test]
    fn coarse_tier_collapses_pass_through_nodes() {
        let network = overtaking_network();
        // Degree-two nodes are not gates; the ends and the split are.
        assert!(network.gate_count() >= 2);
        let gates = network.coarse_gates(0, 2, &BTreeSet::new()).expect("gates");
        assert_eq!(gates.first(), Some(&0));
        assert_eq!(gates.last(), Some(&2));
        assert!(gates.len() <= 3, "gates {gates:?}");
    }

    #[test]
    fn astar_routes_around_a_parked_car() {
        let network = overtaking_network();
        let clear = network.plan(0, 3, &[]).expect("clear route");
        assert_eq!(clear.lanes().first(), Some(&0));
        assert_eq!(clear.lanes().last(), Some(&3));
        assert!(
            clear.lanes().contains(&1),
            "the clear route uses the straight lane: {:?}",
            clear.lanes()
        );
        assert!(clear.path.lane_changes >= 1, "goal lane needs one change");

        let blocked = network.plan(0, 3, &[1]).expect("blocked route");
        assert_eq!(blocked.lanes().first(), Some(&0));
        assert_eq!(blocked.lanes().last(), Some(&3));
        assert!(
            !blocked.lanes().contains(&1),
            "parked car lane must be avoided: {:?}",
            blocked.lanes()
        );
        assert_eq!(
            blocked.path.lane_changes, 1,
            "route uses the overtaking lane"
        );
        assert!(blocked.path.points.len() >= 3);
        assert!(blocked.path.length_m > 100.0);
        assert!(blocked.path.cost >= clear.path.cost);
    }

    #[test]
    fn lane_change_links_are_inferred_from_geometry_when_unwritten() {
        let nodes = vec![
            node(0, "a", [0.0, 0.0, 0.0]),
            node(1, "b", [40.0, 0.0, 0.0]),
            node(2, "a2", [0.0, 0.0, 3.2]),
            node(3, "b2", [40.0, 0.0, 3.2]),
        ];
        let lanes = vec![
            lane(0, 0, 1, RoadClass::UrbanMain, None, None),
            lane(1, 2, 3, RoadClass::UrbanMain, None, None),
        ];
        let map = map(nodes, lanes);
        map.validate().expect("valid");
        let network = LaneNetwork::from_metamap(&map);
        assert_eq!(network.inferred_links(), 1);
        let first = network.lane(0).unwrap();
        assert!(first.right == Some(1) || first.left == Some(1));
        assert!(network.lane(1).unwrap().is_symmetric(first));
    }

    /// W2 failing test: a lane change has to stay on one deck.
    ///
    /// Fails today because [`LaneNetwork::infer_missing_adjacency`] scores the
    /// lateral offset from `start` in the horizontal plane and never compares
    /// the two lanes' height, so the flyover 7.2 m above lane 0 wins the tie
    /// against the real same-level lane beside it.
    #[test]
    fn w2_stacked_decks_are_not_lane_change_neighbours() {
        let network = LaneNetwork::from_metamap(&stacked_deck_map());
        let lower = network.lane(0).expect("lower lane");
        assert_ne!(
            lower.right,
            Some(1),
            "lane 1 is 7.2 m above lane 0 and must not be a lane-change target"
        );
        assert_ne!(lower.left, Some(1), "lane 1 is on the upper deck");
        assert!(
            lower.left == Some(2) || lower.right == Some(2),
            "the same-level neighbour is lane 2, got left={:?} right={:?}",
            lower.left,
            lower.right
        );
        let upper = network.lane(1).expect("upper lane");
        assert_ne!(upper.left, Some(0), "the lower lane is a different deck");
        assert_ne!(upper.right, Some(0), "the lower lane is a different deck");
    }

    /// W2 failing test: the traffic pose, not just the renderer, has to follow
    /// the authored `control_points`.
    ///
    /// Fails today because [`NetLane`] is built from
    /// [`CityMetaMap::lane_ends`] alone: the arc is reported as 40 m instead of
    /// 57.7 m and the mid-run pose is the chord midpoint (20, 0, 0), 16 m
    /// inside the bend.
    #[test]
    fn w2_curved_lane_advances_along_the_sampled_run() {
        let network = LaneNetwork::from_metamap(&curved_map());
        let lane = network.lane(0).expect("curve lane");
        assert!(
            (lane.length_m - 57.736).abs() < 0.2,
            "lane length {:.3} m is the endpoint chord, not the sampled arc",
            lane.length_m
        );
        let pose = network.point_at(0, lane.length_m * 0.5).expect("pose");
        assert!(
            pose.distance(Vec3::new(20.0, 0.0, 16.0)) < 0.6,
            "mid-run pose {pose:?} is on the endpoint chord"
        );
    }

    /// W2 failing test: nearest-lane projection must use the sampled run, so a
    /// car on the bend projects onto its own lane instead of reporting a large
    /// lateral error (or no lane at all).
    #[test]
    fn w2_curved_lane_projection_uses_the_sampled_run() {
        let network = LaneNetwork::from_metamap(&curved_map());
        let (lane, along, lateral) = network
            .project(Vec3::new(20.0, 0.0, 16.0), 3.0)
            .expect("the apex is 0 m from its own centreline");
        assert_eq!(lane, 0);
        assert!(
            (20.0..38.0).contains(&along),
            "station {along:.2} m along the run"
        );
        assert!(lateral < 0.5, "lateral error {lateral:.2} m");
    }

    /// W2 control: a genuine same-level merge must keep working after the
    /// surface-qualified rewrite.
    #[test]
    fn w2_same_level_merge_still_works() {
        let network = overtaking_network();
        assert_eq!(network.lane(0).expect("lane 0").right, Some(2));
        let route = network.plan(0, 3, &[]).expect("same-level merge route");
        assert_eq!(route.lanes().first(), Some(&0));
        assert_eq!(route.lanes().last(), Some(&3));
        assert!(route.path.lane_changes >= 1);
    }

    /// W2 control: the parked tram still owns its own deck, and the deck above
    /// it stays clear. Both stay true when occupancy becomes surface-qualified.
    #[test]
    fn w2_occupied_tram_envelope_keeps_the_deck_above_clear() {
        let tram = authored_parked_tram_envelope();
        let flyover = SweptEnvelope::hull(
            TrafficActor::ambient(77),
            Vec3::new(PARKED_TRAM_XZ[0], 8.0, PARKED_TRAM_XZ[1]),
            2.3,
            0.9,
            0.0,
            1.5,
            10,
            20,
        );
        assert!(
            !flyover.conflicts(&tram),
            "an upper-deck car must not be blocked by the tram below"
        );
        let same_deck = SweptEnvelope::hull(
            TrafficActor::ambient(78),
            Vec3::new(PARKED_TRAM_XZ[0], 0.4, PARKED_TRAM_XZ[1]),
            2.3,
            0.9,
            0.0,
            1.5,
            10,
            20,
        );
        assert!(
            same_deck.conflicts(&tram),
            "a car on the tram's own deck still conflicts with it"
        );
    }

    #[test]
    fn hierarchical_route_crosses_the_central_fixture() {
        let map = crate::metamap::schema::central_v022_fixture();
        let network = LaneNetwork::from_metamap(map);
        let start = map.stop_lane("cash_route_tram_depot_gate").unwrap();
        let goal = map.stop_lane("cash_route_final_drop").unwrap();
        let route = network.plan(start, goal, &[]).expect("route");
        assert_eq!(route.lanes().first(), Some(&start));
        assert_eq!(route.lanes().last(), Some(&goal));
        assert!(route.length_m() > 40.0);
        assert!(!route.gates.is_empty());
        // Blocking the direct stops must not crash routing; it either detours
        // or reports no route, but it never panics.
        let blocked = vec![goal];
        let detour = network.plan(start, goal, &blocked);
        if let Some(detour) = detour {
            assert_eq!(detour.lanes().last(), Some(&goal));
        }
    }

    #[test]
    fn idm_matches_the_roadmap_curve() {
        let params = IdmParams::default();
        assert!((params.a_max - 3.8).abs() < 1e-6);
        assert!((params.b_comf - 5.2).abs() < 1e-6);
        assert!((params.s0 - 2.6).abs() < 1e-6);
        assert!((params.time_headway - 1.1).abs() < 1e-6);
        // Free road: accelerate, capped at a_max.
        let free = idm_accel(0.0, 12.0, 200.0, 0.0);
        assert!(free > 3.0, "free acceleration {free:.2}");
        assert!(free <= params.a_max + 1e-4);
        // Stopped at the minimum gap: neutral.
        assert!(idm_accel(0.0, 12.0, 2.6, 0.0).abs() < 1e-3);
        // Closing fast on a stopped car: brake hard but never below the clamp.
        let brake = idm_accel(14.0, 14.0, 6.0, 0.0);
        assert!(brake < -3.0, "braking {brake:.2}");
        assert!(brake >= params.max_brake);
        // Equilibrium: IDM settles where `1 - (v/v0)^4 == (s*/s)^2`, i.e. a
        // little wider than the free-flow `s*` whenever the car cruises below
        // its desired speed.
        let desired = 14.0f32;
        for speed in [4.0f32, 8.0, 11.0] {
            let s_star = idm_steady_gap(speed, speed);
            let equilibrium = s_star / (1.0 - (speed / desired).powi(4)).sqrt();
            assert!(
                idm_accel(speed, desired, equilibrium, speed).abs() < 0.05,
                "not settled at speed {speed} ({:.3})",
                idm_accel(speed, desired, equilibrium, speed)
            );
            assert!(equilibrium >= s_star);
            assert!(
                idm_accel(speed, desired, s_star * 0.5, speed) < -3.0,
                "half the steady gap must brake hard"
            );
        }
        // Faster traffic keeps a longer gap.
        assert!(idm_steady_gap(14.0, 14.0) > idm_steady_gap(4.0, 4.0) + 5.0);
    }

    #[test]
    fn pool_budget_matches_the_quality_tier() {
        assert_eq!(TrafficQuality::Performance.pool_size(), 8);
        assert_eq!(TrafficQuality::Standard.pool_size(), 16);
        assert_eq!(TrafficQuality::Ultra.pool_size(), 24);
        for quality in [
            TrafficQuality::Performance,
            TrafficQuality::Standard,
            TrafficQuality::Ultra,
        ] {
            let pool = AmbientTrafficPool::new(quality, 3);
            assert_eq!(pool.capacity(), quality.pool_size());
            assert_eq!(pool.vehicles().len(), 0);
        }
    }

    #[test]
    fn ambient_traffic_spawns_inside_the_annulus_and_outside_the_frustum() {
        let network = long_avenue();
        let mut pool = AmbientTrafficPool::new(TrafficQuality::Standard, 11);
        let mut player = Vec3::new(200.0, 0.0, 3.5);
        let forward = Vec3::new(1.0, 0.0, 0.0);
        let mut spawned = 0;
        for step in 0..200 {
            if step == 60 {
                player = Vec3::new(500.0, 0.0, 3.5);
            }
            if step == 120 {
                player = Vec3::new(800.0, 0.0, 3.5);
            }
            let ctx = AmbientContext::new(player, forward, step as f32 * 0.05, 0.05);
            let update = pool.update(&network, ctx, &[]);
            spawned += update.spawned.len();
            for id in &update.spawned {
                let vehicle = pool
                    .vehicles()
                    .iter()
                    .find(|vehicle| vehicle.id == *id)
                    .expect("spawned vehicle is live");
                let position = pool.vehicle_position(&network, vehicle).expect("position");
                let distance = position.distance(player);
                assert!(
                    (AMBIENT_SPAWN_MIN_M..=AMBIENT_SPAWN_MAX_M).contains(&distance),
                    "spawned {distance:.1} m from the player"
                );
                assert!(
                    pool.spawn_point_is_culled(position, player, forward),
                    "spawn popped in inside the 85 m frustum"
                );
            }
        }
        assert!(spawned > 20, "only {spawned} spawns");
        assert!(
            pool.recycled_total() > 0,
            "recycled {}",
            pool.recycled_total()
        );
        assert!(
            pool.vehicles().len() >= pool.capacity() / 2,
            "pool only refilled to {} of {}",
            pool.vehicles().len(),
            pool.capacity()
        );
    }

    #[test]
    fn ambient_traffic_is_deterministic_and_recycles() {
        let network = long_avenue();
        let forward = Vec3::new(1.0, 0.0, 0.0);
        let run = |seed: u64| {
            let mut pool = AmbientTrafficPool::new(TrafficQuality::Performance, seed);
            let mut log = Vec::new();
            for step in 0..120 {
                let player = Vec3::new(300.0 + step as f32 * 2.0, 0.0, 3.5);
                let ctx = AmbientContext::new(player, forward, step as f32 * 0.05, 0.05);
                pool.update(&network, ctx, &[]);
                log.push(
                    pool.vehicles()
                        .iter()
                        .map(|vehicle| (vehicle.id, vehicle.lane, vehicle.speed_mps.to_bits()))
                        .collect::<Vec<_>>(),
                );
            }
            (pool, log)
        };
        let (pool_a, log_a) = run(99);
        let (pool_b, log_b) = run(99);
        assert_eq!(log_a, log_b, "same seed must replay identically");
        assert_eq!(pool_a.vehicles(), pool_b.vehicles());
        assert_eq!(pool_a.spawned_total(), pool_b.spawned_total());
        assert_eq!(pool_a.recycled_total(), pool_b.recycled_total());
        let (pool_c, _) = run(100);
        assert_ne!(
            pool_a.vehicles(),
            pool_c.vehicles(),
            "a different seed must produce different traffic"
        );
        // Every vehicle sits on a live lane and keeps a legal speed.
        for vehicle in pool_a.vehicles() {
            assert!(vehicle.speed_mps >= 0.0 && vehicle.speed_mps <= 30.0);
            assert!(network.lane(vehicle.lane).is_some());
        }
    }

    #[test]
    fn ambient_pool_never_stacks_vehicles_on_one_lane() {
        let network = long_avenue();
        let mut pool = AmbientTrafficPool::new(TrafficQuality::Ultra, 5);
        let ctx = AmbientContext::new(Vec3::new(500.0, 0.0, 3.5), Vec3::X, 0.0, 0.05);
        pool.update(&network, ctx, &[]);
        for step in 0..400 {
            let ctx = AmbientContext::new(
                Vec3::new(500.0, 0.0, 3.5),
                Vec3::X,
                step as f32 * 0.05,
                0.05,
            );
            pool.update(&network, ctx, &[]);
        }
        let mut by_lane: std::collections::BTreeMap<u32, Vec<f32>> = Default::default();
        for vehicle in pool.vehicles() {
            by_lane
                .entry(vehicle.lane)
                .or_default()
                .push(vehicle.distance_along_m);
        }
        let mut shared_lanes = 0;
        for (lane, mut distances) in by_lane {
            if distances.len() > 1 {
                shared_lanes += 1;
            }
            distances.sort_by(f32::total_cmp);
            for pair in distances.windows(2) {
                let gap = pair[1] - pair[0];
                assert!(gap >= 6.0, "lane {lane} vehicles only {gap:.1} m apart");
            }
        }
        assert!(shared_lanes > 0, "no lane carried two vehicles");
    }

    // -- W2 occupancy fixtures ---------------------------------------------

    const DT: f32 = 1.0 / 64.0;

    fn tram_lane(id: u32, from: u32, to: u32) -> MetaLaneSegment {
        let mut segment = lane(id, from, to, RoadClass::UrbanMain, None, None);
        segment.is_tram_track = true;
        segment.lane_kind = LaneKindTag::Tram;
        segment
    }

    /// Des Voeux hero corridor: a westbound road lane that runs through the
    /// authored parked tram, the tram track the hull sits on, and a northbound
    /// side street whose successor lane merges into the occupied corridor.
    fn des_voeux_net(flyover: bool) -> LaneNetwork {
        let mut nodes = vec![
            node(0, "dv_w_switch", [-42.0, 0.1, -9.05]),
            node(1, "dv_w_market", [-50.0, 0.1, -9.05]),
            node(2, "dv_w_platform", [-62.0, 0.1, -9.05]),
            node(3, "dv_w_west", [-87.0, 0.1, -9.05]),
            node(4, "dv_tram_w_stop", [-62.0, 0.1, -9.2]),
            node(5, "dv_tram_w_a", [-86.0, 0.1, -9.2]),
            node(6, "dv_w_side", [-62.0, 0.1, -25.0]),
        ];
        let mut lanes = vec![
            lane(0, 0, 1, RoadClass::TramArterial, None, None),
            lane(1, 1, 2, RoadClass::TramArterial, None, None),
            // The authored westbound lane runs straight through the tram hull.
            lane(2, 2, 3, RoadClass::TramArterial, None, None),
            tram_lane(3, 4, 5),
            // Side street whose successor (lane 2) is the occupied corridor.
            lane(4, 6, 2, RoadClass::UrbanMain, None, None),
        ];
        if flyover {
            // Elevated deck 7 m above the tram: same X/Z, different height.
            nodes.push(node(7, "dv_flyover_a", [-90.0, 7.0, -9.2]));
            nodes.push(node(8, "dv_flyover_b", [-60.0, 7.0, -9.2]));
            lanes.push(lane(5, 7, 8, RoadClass::ElevatedFlyover, None, None));
        }
        let map = map(nodes, lanes);
        map.validate().expect("Des Voeux corridor is valid");
        LaneNetwork::from_metamap(&map)
    }

    /// One 120 m lane so the IDM has room to settle.
    fn straight_net() -> LaneNetwork {
        let nodes = vec![
            node(0, "straight_a", [0.0, 0.1, 0.0]),
            node(1, "straight_b", [120.0, 0.1, 0.0]),
        ];
        let lanes = vec![lane(0, 0, 1, RoadClass::UrbanMain, None, None)];
        let map = map(nodes, lanes);
        map.validate().expect("straight lane is valid");
        LaneNetwork::from_metamap(&map)
    }

    /// Side road that ends at a T junction and can only continue into the main
    /// lane, so the two trajectories genuinely converge.
    fn merge_net() -> LaneNetwork {
        let nodes = vec![
            node(0, "tee_center", [0.0, 0.1, 0.0]),
            node(1, "tee_east", [60.0, 0.1, 0.0]),
            node(2, "tee_south", [0.0, 0.1, -40.0]),
        ];
        let lanes = vec![
            lane(0, 0, 1, RoadClass::UrbanMain, None, None),
            lane(1, 2, 0, RoadClass::UrbanMain, None, None),
        ];
        let map = map(nodes, lanes);
        map.validate().expect("T junction is valid");
        LaneNetwork::from_metamap(&map)
    }

    /// Two lanes that cross at the origin without sharing a node.
    fn crossing_net() -> LaneNetwork {
        let nodes = vec![
            node(0, "cross_w", [-40.0, 0.1, 0.0]),
            node(1, "cross_e", [40.0, 0.1, 0.0]),
            node(2, "cross_s", [0.0, 0.1, -40.0]),
            node(3, "cross_n", [0.0, 0.1, 40.0]),
        ];
        let lanes = vec![
            lane(0, 0, 1, RoadClass::UrbanMain, None, None),
            lane(1, 2, 3, RoadClass::UrbanMain, None, None),
        ];
        let map = map(nodes, lanes);
        map.validate().expect("crossing is valid");
        LaneNetwork::from_metamap(&map)
    }

    /// One-way east-west and south-north arms through a signalised box.
    fn four_way_net() -> LaneNetwork {
        let nodes = vec![
            node(0, "box_center", [0.0, 0.1, 0.0]),
            node(1, "box_east", [40.0, 0.1, 0.0]),
            node(2, "box_east_far", [80.0, 0.1, 0.0]),
            node(3, "box_west", [-40.0, 0.1, 0.0]),
            node(4, "box_west_far", [-80.0, 0.1, 0.0]),
            node(5, "box_north", [0.0, 0.1, 40.0]),
            node(6, "box_north_far", [0.0, 0.1, 80.0]),
            node(7, "box_south", [0.0, 0.1, -40.0]),
            node(8, "box_south_far", [0.0, 0.1, -80.0]),
        ];
        let lanes = vec![
            lane(0, 4, 3, RoadClass::UrbanMain, None, None),
            lane(1, 3, 0, RoadClass::UrbanMain, None, None),
            lane(2, 0, 1, RoadClass::UrbanMain, None, None),
            lane(3, 1, 2, RoadClass::UrbanMain, None, None),
            lane(4, 8, 7, RoadClass::UrbanMain, None, None),
            lane(5, 7, 0, RoadClass::UrbanMain, None, None),
            lane(6, 0, 5, RoadClass::UrbanMain, None, None),
            lane(7, 5, 6, RoadClass::UrbanMain, None, None),
        ];
        let mut map = map(nodes, lanes);
        map.intersections.push(MetaIntersection {
            id: 0,
            name: String::from("Des Voeux box"),
            center: [0.0, 0.1, 0.0],
            radius_m: 8.0,
            incoming_lanes: vec![1, 5],
            outgoing_lanes: vec![2, 6],
            has_traffic_light: true,
            cycle_secs: 24.0,
            signal_offset_secs: 0.0,
        });
        map.validate().expect("four-way box is valid");
        LaneNetwork::from_metamap(&map)
    }

    fn run_ticks(
        pool: &mut AmbientTrafficPool,
        net: &LaneNetwork,
        player: Vec3,
        ticks: u32,
        mut each: impl FnMut(u32, &AmbientTrafficPool),
    ) {
        let forward = Vec3::X;
        for step in 0..ticks {
            let ctx = AmbientContext::new(player, forward, step as f32 * DT, DT);
            pool.update(net, ctx, &[]);
            assert!(
                pool.stats().worst_penetration_m <= 0.05,
                "tick {step}: swept envelopes overlap by {:.3} m",
                pool.stats().worst_penetration_m
            );
            each(step, pool);
        }
    }

    fn car_position(net: &LaneNetwork, pool: &AmbientTrafficPool, id: u64) -> Option<Vec3> {
        let car = pool.vehicles().iter().find(|car| car.id == id)?;
        net.point_at(car.lane, car.distance_along_m)
    }

    fn car_speed(pool: &AmbientTrafficPool, id: u64) -> Option<f32> {
        pool.vehicles()
            .iter()
            .find(|car| car.id == id)
            .map(|car| car.speed_mps)
    }

    #[test]
    fn same_lane_following_keeps_a_braking_gap() {
        let net = straight_net();
        let mut pool = AmbientTrafficPool::new(TrafficQuality::Performance, 11);
        let leader = pool.insert_ambient(0, 40.0, AmbientArchetype::DeliveryVan);
        let follower = pool.insert_ambient(0, 10.0, AmbientArchetype::CyberCoupe);
        let mut closest = f32::INFINITY;
        let mut slowed = false;
        run_ticks(&mut pool, &net, Vec3::new(0.0, 0.1, 0.0), 900, |_, pool| {
            let lead = pool
                .vehicles()
                .iter()
                .find(|car| car.id == leader)
                .expect("leader lives");
            let follow = pool
                .vehicles()
                .iter()
                .find(|car| car.id == follower)
                .expect("follower lives");
            assert!(
                lead.distance_along_m > follow.distance_along_m,
                "the leader must stay ahead"
            );
            let gap = lead.distance_along_m - follow.distance_along_m - 4.6;
            closest = closest.min(gap);
            if follow.speed_mps < follow.archetype.cruise_mps() - 0.5 {
                slowed = true;
            }
            assert!(gap > 0.0, "bumper gap {gap:.2} m");
        });
        assert!(slowed, "the follower never gave up speed for its leader");
        assert!(closest > 1.5, "closest bumper gap was {closest:.2} m");
        assert!(
            pool.vehicles().len() == 2,
            "no pool churn on a straight lane"
        );
    }

    #[test]
    fn merging_car_yields_to_the_lane_it_joins() {
        let net = merge_net();
        let mut pool = AmbientTrafficPool::new(TrafficQuality::Performance, 3);
        let main = pool.insert_ambient(0, 0.0, AmbientArchetype::DeliveryVan);
        let merger = pool.insert_ambient(1, 33.0, AmbientArchetype::CyberCoupe);
        let mut merger_held = 0u32;
        run_ticks(
            &mut pool,
            &net,
            Vec3::new(30.0, 0.1, 0.0),
            640,
            |_, pool| {
                let speed = car_speed(pool, merger).unwrap_or(0.0);
                let main_x = car_position(&net, pool, main).map_or(f32::MAX, |position| position.x);
                if speed <= 0.5 && (0.0..=12.0).contains(&main_x) {
                    merger_held += 1;
                }
            },
        );
        assert!(
            merger_held > 0,
            "the merging car never yielded at the junction"
        );
        for id in [main, merger] {
            let x = car_position(&net, &pool, id).expect("car lives").x;
            assert!(x > 50.0, "car {id} did not clear the merge (x {x:.1})");
        }
    }

    #[test]
    fn perpendicular_crossing_resolves_in_a_stable_order() {
        let net = crossing_net();
        let mut pool = AmbientTrafficPool::new(TrafficQuality::Performance, 5);
        let east = pool.insert_ambient(0, 34.0, AmbientArchetype::CyberCoupe);
        let north = pool.insert_ambient(1, 34.0, AmbientArchetype::CyberCoupe);
        let mut north_held = 0u32;
        run_ticks(&mut pool, &net, Vec3::ZERO, 700, |_, pool| {
            if car_speed(pool, north).unwrap_or(1.0) <= 0.01 {
                north_held += 1;
            }
        });
        assert!(
            north_held > 0,
            "the second car never yielded inside the crossing"
        );
        let east_x = car_position(&net, &pool, east).expect("east car").x;
        let north_z = car_position(&net, &pool, north).expect("north car").z;
        assert!(east_x > 5.0, "the granted car must pass: x {east_x:.1}");
        assert!(north_z > 5.0, "the yielding car must pass once clear");
    }

    #[test]
    fn taxi_stops_before_the_parked_tram() {
        let net = des_voeux_net(false);
        let mut pool = AmbientTrafficPool::new(TrafficQuality::Performance, 7);
        let taxi = pool.insert_ambient(1, 6.0, AmbientArchetype::Taxi);
        let tram = authored_parked_tram_envelope();
        let mut bumper_min = f32::INFINITY;
        let mut held = 0u32;
        run_ticks(
            &mut pool,
            &net,
            Vec3::new(-62.0, 0.1, -9.05),
            640,
            |_, pool| {
                let car = pool
                    .vehicles()
                    .iter()
                    .find(|car| car.id == taxi)
                    .expect("taxi lives");
                let position = net
                    .point_at(car.lane, car.distance_along_m)
                    .expect("position");
                // Heading west: the bumper leads the centre by half the hull.
                bumper_min = bumper_min.min(position.x - car.archetype.length_m() * 0.5);
                if car.speed_mps <= 0.01 {
                    held += 1;
                }
            },
        );
        assert_eq!(pool.static_footprints().len(), 1, "tram footprint seeded");
        assert!(held > 100, "the taxi never stopped (held {held} ticks)");
        assert!(
            bumper_min > tram.max_x,
            "taxi bumper reached {bumper_min:.2} m, tram rear is {:.2}",
            tram.max_x
        );
    }

    #[test]
    fn successor_lane_entry_also_yields_to_the_tram() {
        let net = des_voeux_net(false);
        let mut pool = AmbientTrafficPool::new(TrafficQuality::Performance, 13);
        let corridor = pool.insert_ambient(2, 2.0, AmbientArchetype::Taxi);
        let side = pool.insert_ambient(4, 8.0, AmbientArchetype::Taxi);
        let tram = authored_parked_tram_envelope();
        run_ticks(
            &mut pool,
            &net,
            Vec3::new(-62.0, 0.1, -9.05),
            900,
            |_, pool| {
                for id in [corridor, side] {
                    let car = pool
                        .vehicles()
                        .iter()
                        .find(|car| car.id == id)
                        .expect("car lives");
                    let position = net
                        .point_at(car.lane, car.distance_along_m)
                        .expect("position");
                    let bumper = position.x - car.archetype.length_m() * 0.5;
                    assert!(
                        bumper > tram.max_x,
                        "car {id} entered the tram footprint ({bumper:.2})"
                    );
                }
            },
        );
        let side_car = pool
            .vehicles()
            .iter()
            .find(|car| car.id == side)
            .expect("side car lives");
        assert!(
            side_car.lane == 4 || side_car.lane == 2,
            "successor car stayed on a corridor lane: {}",
            side_car.lane
        );
    }

    #[test]
    fn overpass_taxi_does_not_yield_to_the_tram_below() {
        let net = des_voeux_net(true);
        let mut pool = AmbientTrafficPool::new(TrafficQuality::Performance, 17);
        let flyover = pool.insert_ambient(5, 4.0, AmbientArchetype::Taxi);
        let mut slowest = f32::INFINITY;
        run_ticks(
            &mut pool,
            &net,
            Vec3::new(-75.0, 7.1, -9.2),
            115,
            |_, pool| {
                slowest = slowest.min(car_speed(pool, flyover).unwrap_or(0.0));
            },
        );
        let x = car_position(&net, &pool, flyover).expect("flyover taxi").x;
        assert!(
            slowest > 9.0,
            "the flyover taxi slowed to {slowest:.1} m/s for the tram below"
        );
        assert!(
            x > -68.0,
            "the flyover taxi did not cross the tram (x {x:.1})"
        );
    }

    #[test]
    fn reversed_actor_iteration_produces_the_same_result() {
        let run = |reversed: bool| {
            let net = des_voeux_net(false);
            let mut pool = AmbientTrafficPool::new(TrafficQuality::Performance, 2023);
            pool.insert_ambient(2, 3.0, AmbientArchetype::Taxi);
            pool.insert_ambient(4, 4.0, AmbientArchetype::Taxi);
            if reversed {
                pool.reverse_actors();
            }
            let mut log = Vec::new();
            for step in 0..400 {
                let ctx = AmbientContext::new(
                    Vec3::new(-62.0, 0.1, -9.05),
                    Vec3::X,
                    step as f32 * DT,
                    DT,
                );
                pool.update(&net, ctx, &[]);
                for car in pool.vehicles() {
                    log.push((
                        car.id,
                        car.lane,
                        car.distance_along_m.to_bits(),
                        car.speed_mps.to_bits(),
                    ));
                }
            }
            log
        };
        assert_eq!(
            run(false),
            run(true),
            "actor iteration order must not change the result"
        );
    }

    #[test]
    fn cleared_tram_footprint_lets_the_queue_move_again() {
        let net = des_voeux_net(false);
        let mut pool = AmbientTrafficPool::new(TrafficQuality::Performance, 21);
        let taxi = pool.insert_ambient(1, 6.0, AmbientArchetype::Taxi);
        let player = Vec3::new(-62.0, 0.1, -9.05);
        run_ticks(&mut pool, &net, player, 600, |_, _| {});
        let parked = car_position(&net, &pool, taxi).expect("taxi lives").x;
        assert!(
            parked - 2.3 > -67.6,
            "taxi bumper queued past the tram rear at {parked:.2}"
        );

        pool.set_static_footprints(Vec::new());
        run_ticks(&mut pool, &net, player, 600, |_, _| {});
        let moved = car_position(&net, &pool, taxi)
            .expect("taxi still in the pool")
            .x;
        assert!(
            moved < -80.0,
            "queue must move once the footprint clears (x {moved:.2})"
        );
        assert_eq!(pool.vehicles().len(), 1, "the pool keeps the car");
    }

    #[test]
    fn busy_intersection_soak_never_overlaps() {
        let net = four_way_net();
        let mut pool = AmbientTrafficPool::new(TrafficQuality::Performance, 99);
        let mut ids = Vec::new();
        for lane in [1u32, 5] {
            for distance in [4.0f32, 12.0, 22.0, 32.0] {
                ids.push(pool.insert_ambient(lane, distance, AmbientArchetype::Taxi));
            }
        }
        let mut start = std::collections::BTreeMap::new();
        for id in &ids {
            start.insert(*id, car_position(&net, &pool, *id).expect("start position"));
        }
        let mut longest_wait = 0.0f32;
        run_ticks(&mut pool, &net, Vec3::ZERO, 2_560, |_, pool| {
            assert_eq!(pool.vehicles().len(), 8, "pool size must hold");
            for car in pool.vehicles() {
                longest_wait = longest_wait.max(car.waited_secs);
            }
        });
        assert_eq!(pool.vehicles().len(), 8, "pool size after the soak");
        assert!(
            longest_wait < 39.0,
            "a car waited {longest_wait:.1} s at the box (the run is 40 s)"
        );
        let mut crossed = 0;
        for id in &ids {
            let now = car_position(&net, &pool, *id).expect("car lives");
            let started = start.get(id).copied().unwrap_or(Vec3::ZERO);
            if (now.x - started.x).abs().max((now.z - started.z).abs()) > 20.0 {
                crossed += 1;
            }
        }
        assert!(crossed >= 6, "only {crossed} of 8 cars cleared the box");
        assert!(pool.stats().worst_penetration_m <= 0.05);
    }

    #[test]
    fn busy_intersection_soak_is_reproducible() {
        let run = || {
            let net = four_way_net();
            let mut pool = AmbientTrafficPool::new(TrafficQuality::Performance, 99);
            for lane in [1u32, 5] {
                for distance in [4.0f32, 12.0, 22.0, 32.0] {
                    pool.insert_ambient(lane, distance, AmbientArchetype::Taxi);
                }
            }
            let mut log = Vec::new();
            for step in 0..600 {
                let ctx = AmbientContext::new(Vec3::ZERO, Vec3::X, step as f32 * DT, DT);
                pool.update(&net, ctx, &[]);
                for car in pool.vehicles() {
                    log.push((
                        car.id,
                        car.lane,
                        car.distance_along_m.to_bits(),
                        car.speed_mps.to_bits(),
                    ));
                }
            }
            log
        };
        assert_eq!(run(), run(), "the same seed must replay identically");
    }

    #[test]
    fn promotion_moves_slot_ownership_atomically() {
        let net = des_voeux_net(false);
        let mut pool = AmbientTrafficPool::new(TrafficQuality::Performance, 1);
        let player = Vec3::new(-62.0, 0.1, -9.05);
        run_ticks(&mut pool, &net, player, 1, |_, _| {});
        let ambient = pool.insert_ambient(2, 10.0, AmbientArchetype::Taxi);
        let slot = LaneSlot::containing(2, 10.0);
        let ticket = pool
            .promote_to_physical(&net, ambient, 42)
            .expect("promotion ticket");
        assert_eq!(ticket.vehicle_id, 42);
        assert_eq!(ticket.archetype, AmbientArchetype::Taxi);
        assert!(
            pool.vehicles().iter().all(|car| car.id != ambient),
            "the kinematic actor must leave the pool"
        );
        assert_eq!(pool.lane_slot_owner(slot), Some(42));
        assert!(pool.physical().iter().any(|body| body.vehicle_id == 42));
        assert!(
            pool.occupancy()
                .envelopes()
                .iter()
                .any(|envelope| envelope.actor.kind == TrafficActorKind::Physical),
            "the physical hull takes the space immediately"
        );
        assert!(
            pool.promote_to_physical(&net, ambient, 43).is_none(),
            "one promotion per ambient actor"
        );
        // A second ambient car cannot be promoted into the same lane slot.
        let other = pool.insert_ambient(2, 11.0, AmbientArchetype::Taxi);
        assert!(
            pool.promote_to_physical(&net, other, 43).is_none(),
            "the slot already has a physical owner"
        );
        assert_eq!(pool.promoted_total(), 1);
    }

    #[test]
    fn physical_hull_blocks_the_ambient_slot_it_owns() {
        let net = long_avenue();
        let mut pool = AmbientTrafficPool::new(TrafficQuality::Performance, 5);
        let player = Vec3::new(300.0, 0.0, 3.5);
        // Lane 20 is the 20 m segment from x=400 to x=420 on the first chain.
        let physical = PhysicalTrafficBody {
            vehicle_id: 3,
            center: Vec3::new(410.0, 0.1, 0.0),
            yaw: std::f32::consts::FRAC_PI_2,
            half_length_m: 2.3,
            half_width_m: 0.9,
            height_m: 1.5,
            speed_mps: 0.0,
            lane: Some((20, 10.0)),
        };
        let claimed = pool.publish_physical(vec![physical]);
        assert!(claimed > 0, "the physical body must own its slots");
        let blocking = LaneSlot::containing(20, 10.0);
        let follower = pool.insert_ambient(19, 18.0, AmbientArchetype::Taxi);
        let mut min_x = f32::INFINITY;
        run_ticks(&mut pool, &net, player, 640, |_, pool| {
            for car in pool.vehicles() {
                let (first, last) = LaneSlot::span(
                    car.lane,
                    car.distance_along_m,
                    car.archetype.length_m() * 0.5,
                );
                for bucket in first.bucket..=last.bucket {
                    assert_ne!(
                        pool.lane_slot_owner(LaneSlot {
                            lane: car.lane,
                            bucket
                        }),
                        Some(3),
                        "ambient car {} simulates a physical slot",
                        car.id
                    );
                }
            }
            if let Some(position) = car_position(&net, pool, follower) {
                min_x = min_x.min(position.x);
            }
        });
        assert_eq!(pool.lane_slot_owner(blocking), Some(3));
        assert!(
            min_x > 396.0,
            "the follower drove into the physical hull (x {min_x:.2})"
        );
    }

    #[test]
    fn pool_capacity_and_recycling_survive_the_occupancy_pipeline() {
        let net = long_avenue();
        let mut pool = AmbientTrafficPool::new(TrafficQuality::Standard, 42);
        let mut player = Vec3::new(200.0, 0.0, 3.5);
        for step in 0..240 {
            if step == 80 {
                player = Vec3::new(500.0, 0.0, 3.5);
            }
            if step == 160 {
                player = Vec3::new(800.0, 0.0, 3.5);
            }
            let ctx = AmbientContext::new(player, Vec3::X, step as f32 * 0.05, 0.05);
            pool.update(&net, ctx, &[]);
            assert!(pool.vehicles().len() <= pool.capacity());
            assert!(pool.stats().worst_penetration_m <= 0.05);
        }
        assert!(pool.spawned_total() > 0);
        assert!(pool.recycled_total() > 0);
        assert!(pool.vehicles().len() >= pool.capacity() / 2);
    }

    #[test]
    fn residual_overlap_recovers_without_interpenetrating() {
        let net = des_voeux_net(false);
        let mut pool = AmbientTrafficPool::new(TrafficQuality::Performance, 31);
        // Spawned on top of the parked tram: the worst residual overlap.
        let trapped = pool.insert_ambient(2, 12.0, AmbientArchetype::Taxi);
        let tram = authored_parked_tram_envelope();
        let player = Vec3::new(-62.0, 0.1, -9.05);
        let mut start_penetration = 0.0f32;
        let mut recovered = 0u32;
        for step in 0..900 {
            let ctx = AmbientContext::new(player, Vec3::X, step as f32 * DT, DT);
            pool.update(&net, ctx, &[]);
            if step == 0 {
                start_penetration = pool.stats().worst_penetration_m;
            }
            recovered += pool.stats().recovered as u32;
        }
        assert!(
            start_penetration > 1.0,
            "the fixture must start overlapping, got {start_penetration:.2}"
        );
        assert!(recovered > 0, "no bounded recovery step was applied");
        assert_eq!(pool.stats().worst_penetration_m, 0.0);
        let position = car_position(&net, &pool, trapped).expect("taxi lives");
        assert!(
            position.x > tram.max_x || position.x < tram.min_x,
            "the hull recovered out of the tram (x {:.2})",
            position.x
        );
    }

    /// Ten-minute hero-corridor soak at the two shipped quality tiers.
    ///
    /// The first eight minutes hold the authored parked tram in place: the
    /// ground queue must keep yielding with zero swept-envelope overlaps while
    /// the flyover taxi above it keeps moving. The last two minutes remove the
    /// static footprint and prove the queue drains, so a long wait is a legible
    /// obstruction rather than a persistent occupancy deadlock.
    #[test]
    fn hero_corridor_ten_minute_soak_at_two_qualities() {
        let net = des_voeux_net(true);
        let player = Vec3::new(-50.0, 0.1, -9.05);
        let forward = Vec3::new(-1.0, 0.0, 0.0);
        let tram = authored_parked_tram_envelope();
        let soak_ticks = (480.0 / DT) as u32;
        let drain_ticks = (120.0 / DT) as u32;
        for quality in [TrafficQuality::Performance, TrafficQuality::Standard] {
            let mut pool = AmbientTrafficPool::new(quality, 20_250);
            let corridor = pool.insert_ambient(1, 6.0, AmbientArchetype::Taxi);
            let successor = pool.insert_ambient(4, 8.0, AmbientArchetype::Taxi);
            let flyover = pool.insert_ambient(5, 4.0, AmbientArchetype::Taxi);
            let mut held = 0u64;
            let mut truncated = 0u64;
            let mut checks = 0u64;
            let mut longest_wait = 0.0f32;
            let mut flyover_slowest = f32::INFINITY;
            let mut worst_overlap = 0.0f32;
            for step in 0..soak_ticks {
                let ctx = AmbientContext::new(player, forward, step as f32 * DT, DT);
                pool.update(&net, ctx, &[]);
                let stats = pool.stats();
                worst_overlap = worst_overlap.max(stats.worst_penetration_m);
                assert!(
                    stats.worst_penetration_m <= 0.05,
                    "{quality:?} tick {step}: overlap {:.3} m",
                    stats.worst_penetration_m
                );
                held += stats.held as u64;
                truncated += stats.truncated as u64;
                checks += stats.conflict_checks as u64;
                for car in pool.vehicles() {
                    longest_wait = longest_wait.max(car.waited_secs);
                    if car.id == flyover && step < 115 {
                        flyover_slowest = flyover_slowest.min(car.speed_mps);
                    }
                }
                for id in [corridor, successor] {
                    let car = pool
                        .vehicles()
                        .iter()
                        .find(|car| car.id == id)
                        .expect("ground taxi lives");
                    let position = net
                        .point_at(car.lane, car.distance_along_m)
                        .expect("position");
                    let bumper = position.x - car.archetype.length_m() * 0.5;
                    assert!(
                        bumper > tram.max_x,
                        "{quality:?} tick {step}: car {id} bumper reached {bumper:.2}"
                    );
                }
            }
            assert!(truncated > 0, "{quality:?}: no proposal was truncated");
            assert!(longest_wait > 60.0, "{quality:?}: no queue formed");
            assert!(
                flyover_slowest > 9.0,
                "{quality:?}: the flyover taxi slowed to {flyover_slowest:.1} m/s"
            );

            // The obstruction is static, not a deadlock: clearing it must let
            // both ground cars make real progress.
            let soak_end: Vec<(u64, Vec3)> = [corridor, successor]
                .into_iter()
                .filter_map(|id| {
                    let car = pool.vehicles().iter().find(|car| car.id == id)?;
                    Some((id, net.point_at(car.lane, car.distance_along_m)?))
                })
                .collect();
            pool.set_static_footprints(Vec::new());
            let mut drained = [false; 2];
            for step in 0..drain_ticks {
                let ctx = AmbientContext::new(player, forward, (soak_ticks + step) as f32 * DT, DT);
                pool.update(&net, ctx, &[]);
                let stats = pool.stats();
                worst_overlap = worst_overlap.max(stats.worst_penetration_m);
                assert!(
                    stats.worst_penetration_m <= 0.05,
                    "{quality:?} drain tick {step}: overlap {:.3} m",
                    stats.worst_penetration_m
                );
                for (index, (id, start)) in soak_end.iter().enumerate() {
                    if let Some(car) = pool.vehicles().iter().find(|car| car.id == *id)
                        && let Some(position) = net.point_at(car.lane, car.distance_along_m)
                        && position.distance(*start) > 15.0
                    {
                        drained[index] = true;
                    }
                }
            }
            assert!(
                drained.iter().all(|drained| *drained),
                "{quality:?}: queue did not drain after the tram footprint cleared: {drained:?}"
            );
            println!(
                "{quality:?}: 10 min hero corridor -> soak ticks {soak_ticks} + drain ticks {drain_ticks}, held {held}, truncated {truncated}, conflict checks {checks}, longest wait {longest_wait:.1} s, worst overlap {worst_overlap:.4} m, drained {drained:?}, pool {}",
                pool.vehicles().len()
            );
        }
    }

    #[test]
    fn car_eligibility_excludes_stair_alleys_service_and_steep_lanes() {
        let nodes = vec![
            node(0, "a", [0.0, 0.0, 0.0]),
            node(1, "b", [20.0, 0.0, 0.0]),
            node(2, "c", [0.0, 0.0, 20.0]),
            node(3, "d", [20.0, 0.0, 20.0]),
            node(4, "e", [0.0, 0.0, 40.0]),
            node(5, "f", [10.0, 8.0, 40.0]),
            node(6, "g", [0.0, 0.0, 60.0]),
            node(7, "h", [20.0, 0.0, 60.0]),
        ];
        let mut stair = lane(0, 0, 1, RoadClass::SteepAlley, None, None);
        stair.street_name = String::from("Stair Alley");
        let mut steep = lane(1, 4, 5, RoadClass::SideStreet, None, None);
        steep.street_name = String::from("Steep Street");
        let mut service = lane(2, 2, 3, RoadClass::SideStreet, None, None);
        service.lane_kind = LaneKindTag::Service;
        let road = lane(3, 6, 7, RoadClass::SideStreet, None, None);
        let main = lane(4, 6, 7, RoadClass::UrbanMain, None, None);
        let network =
            LaneNetwork::from_metamap(&map(nodes, vec![stair, steep, service, road, main]));
        assert!(
            !network.lane_car_eligible(0),
            "stair alley must reject cars"
        );
        assert!(!network.lane_car_eligible(1), ">35% grade must reject cars");
        assert!(
            !network.lane_car_eligible(2),
            "service-only lane must reject cars"
        );
        assert!(
            network.lane_car_eligible(3),
            "flat side_street road is car-capable"
        );
        assert!(
            network.lane_car_eligible(4),
            "flat urban_main is car-capable"
        );
        assert_eq!(network.car_eligible_lane_count(), 2);
    }

    #[test]
    fn ambient_pool_never_spawns_on_or_transitions_into_ineligible_lanes() {
        // 300 m chain: lanes 0..4 are flat urban_main, lane 4 is a steep alley
        // spur off the end of lane 3. Cars must stop at the alley mouth.
        let xs = [0.0f32, 60.0, 120.0, 180.0, 240.0, 300.0];
        let nodes: Vec<MetaRoadNode> = xs
            .iter()
            .enumerate()
            .map(|(i, x)| node(i as u32, &format!("n{i}"), [*x, 0.0, 0.0]))
            .collect();
        let mut lanes: Vec<MetaLaneSegment> = (0..4)
            .map(|i| lane(i, i, i + 1, RoadClass::UrbanMain, None, None))
            .collect();
        lanes.push(lane(4, 4, 5, RoadClass::SteepAlley, None, None));
        let network = LaneNetwork::from_metamap(&map(nodes, lanes));
        assert!(!network.lane_car_eligible(4));
        let mut pool = AmbientTrafficPool::new(TrafficQuality::Performance, 17);
        let player = Vec3::new(150.0, 0.0, 0.0);
        let forward = Vec3::X;
        let dt = 1.0 / 30.0;
        let mut saw_car = false;
        for step in 0..1800 {
            let ctx = AmbientContext::new(player, forward, step as f32 * dt, dt);
            pool.update(&network, ctx, &[]);
            for car in pool.vehicles() {
                saw_car = true;
                assert_ne!(car.lane, 4, "car entered the steep alley spur");
                assert!(network.lane_car_eligible(car.lane));
            }
        }
        assert!(saw_car, "pool should spawn on the eligible chain");
        // A network with only ineligible lanes spawns nothing.
        let nodes = vec![
            node(0, "a", [0.0, 0.0, 0.0]),
            node(1, "b", [60.0, 0.0, 0.0]),
        ];
        let only_stairs = LaneNetwork::from_metamap(&map(
            nodes,
            vec![lane(0, 0, 1, RoadClass::SteepAlley, None, None)],
        ));
        let mut empty = AmbientTrafficPool::new(TrafficQuality::Performance, 3);
        for step in 0..300 {
            let ctx = AmbientContext::new(Vec3::new(30.0, 0.0, 0.0), Vec3::X, step as f32 * dt, dt);
            empty.update(&only_stairs, ctx, &[]);
        }
        assert!(empty.vehicles().is_empty());
    }

    #[test]
    fn cq_metamap_car_eligible_lanes_are_only_urban_and_side_streets() {
        let meta = crate::city_chunks::geography_cq::metamap();
        let network = LaneNetwork::from_metamap_for_road_classes(
            meta,
            &[RoadClass::UrbanMain, RoadClass::SideStreet],
        );
        let eligible = network.car_eligible_lane_count();
        assert!(
            eligible >= 100,
            "expected a drivable CQ network, got {eligible}"
        );
        let mut main = 0usize;
        let mut side = 0usize;
        for lane in network.lanes() {
            if !network.lane_car_eligible(lane.id) {
                continue;
            }
            assert!(
                !matches!(lane.class, RoadClass::SteepAlley),
                "stair alley eligible"
            );
            assert!(!matches!(
                lane.lane_kind,
                LaneKindTag::Service | LaneKindTag::Tram
            ));
            assert!(
                network
                    .run(lane.id)
                    .is_some_and(|run| run.max_abs_grade() <= CAR_MAX_GRADE),
                "lane {} exceeds the car grade cap",
                lane.id
            );
            match lane.class {
                RoadClass::UrbanMain => main += 1,
                RoadClass::SideStreet => side += 1,
                other => panic!("unexpected CQ car class {other:?}"),
            }
        }
        assert!(main > 0 && side > 0, "urban_main={main} side_street={side}");
    }

    #[test]
    fn pool_capacity_cap_bounds_live_vehicles() {
        let network = long_avenue();
        let player = Vec3::new(490.0, 0.0, 3.5);
        let forward = Vec3::X;
        let dt = 1.0 / 30.0;
        let mut pool = AmbientTrafficPool::new(TrafficQuality::Ultra, 23).with_capacity_cap(12);
        assert_eq!(pool.capacity(), 12);
        let mut peak = 0usize;
        for step in 0..600 {
            let ctx = AmbientContext::new(player, forward, step as f32 * dt, dt);
            pool.update(&network, ctx, &[]);
            peak = peak.max(pool.vehicles().len());
        }
        assert!(peak > 0, "pool should fill");
        assert!(peak <= 12, "capacity cap exceeded: {peak}");
    }

    impl NetLane {
        fn is_symmetric(&self, other: NetLane) -> bool {
            other.left == Some(self.id) || other.right == Some(self.id)
        }
    }
}
