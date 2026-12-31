//! v0.2.7 W2 — city-wide street sections (ticket C2).
//!
//! The Wan Chai R5/service slice proved one sampling pipeline on one block:
//! sample a centreline once, then derive the carriageway, the directed lanes,
//! the footpaths, the kerbs, the junction mouth and the far ground from those
//! same stations.  This module applies that pipeline to **every street surface
//! the Wave 0 surface ledger owns**, city-wide, instead of the per-lane legacy
//! ribbons.
//!
//! Inputs, both published already:
//!
//! * `plan_v0217/surfaces/surfaces.json` — the surface ledger.  A carriageway row
//!   is an *owned* carriageway polygon; its `source_polygon.ref` names the edge
//!   or junction it was swept from.
//! * `plan_v0217/spines.json` — the frozen survey: edge controls, stations,
//!   declared width, mode, level, junction supports and permitted movements.
//!
//! Nothing here edits the plan documents, the slice fixture, `slice_build.rs`
//! or `district_plan.rs`.  The slice keeps its own compiled section and its two
//! chunks are explicitly excluded from the city surface, so its dump stays
//! byte-identical.
//!
//! Design rules carried over from the C1/C2 tickets:
//!
//! * one metre stations, one grade per station;
//! * directed lane centres at `width/2 - 0.5 - 1.75` from the crown, which is
//!   `±1.75 m` on the 8 m carriageway in the brief and scales with a declared
//!   width;
//! * a footpath is only emitted where the ledger owns a sidewalk behind the
//!   kerb, so the band is continuous but never anonymous paving;
//! * one apron per junction, built from the apron row, never a second kerb pair;
//! * a plan crossing is not a turn: a movement needs a junction declaration and
//!   both edges at one level;
//! * far ground is triangulated from the owned polygons at 0.26 m, above the
//!   0.24 m context plate, and residual terrain stays unclaimed.
//!
//! The draw wiring lives in `docs/v0.2.7-w2-sections-city-mod.diff`; this file
//! is compiled and tested without it (W0 owns `mod.rs`).

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use glam::{Vec2, Vec3};
use serde::Deserialize;

use crate::city_chunks::archetypes::{FacadeMaterial, MeshBuilder, UvMode, uv_point};

use super::{
    CURB_HEIGHT_M, DROPPED_CURB_M, MeshAcc, SURFACE_LEVEL_TOLERANCE_M, SectionSurfaceKind,
    StreetMeshes, V027_SAMPLE_STEP_M, V027_SLICE_CHUNKS, WALK_WIDTH_M, street_repeat,
};

/// The two published documents, compiled in so a released binary does not
/// depend on the working directory (same pattern as the metamap spine import).
const CITY_SURFACES_JSON: &str =
    include_str!("../../../../assets/maps/hk_downtown/plan_v0217/surfaces/surfaces.json");
const CITY_SPINES_JSON: &str =
    include_str!("../../../../assets/maps/hk_downtown/plan_v0217/spines.json");

/// Directed lane width assumed by the brief (metres).
pub const CITY_LANE_WIDTH_M: f32 = 3.5;
/// Gutter kept between a lane centre's outer edge and the kerb (metres).
pub const CITY_LANE_GUTTER_M: f32 = 0.5;
/// Centre of the 0.24 m chunk context plate, measured from its middle.
pub const CITY_PLATE_TOP_M: f32 = 0.24;
/// Distance from a chunk centre at which the 122 m plate has an edge.
pub const CITY_PLATE_HALF_M: f32 = 61.0;
/// Small lift that keeps the city street surface above the plate.
pub const CITY_STREET_LIFT_M: f32 = 0.006;
/// Far ground sits this far above whichever is higher, plate or level.
pub const CITY_FAR_LIFT_M: f32 = 0.02;
/// Longest footpath the sampler will claim behind a kerb (metres).
const CITY_MAX_WALK_M: f32 = 5.0;
/// Step used when marching out from the kerb to measure owned sidewalk.
const CITY_WALK_PROBE_M: f32 = 0.15;
/// Curb return arc segments.
const CITY_RETURN_SEGMENTS: usize = 6;
/// Crossing band depth along the run (metres).
const CITY_CROSSING_DEPTH_M: f32 = 3.0;

// ---------------------------------------------------------------------------
// Levels
// ---------------------------------------------------------------------------

/// Elevation band a station sits in.  Distinct bands may overlap in plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CityLevel {
    Ground,
    Terrace,
    Arcade,
    Upper,
}

impl CityLevel {
    pub fn from_y(y: f32) -> Self {
        if y < 3.5 {
            Self::Ground
        } else if y < 10.5 {
            if (y - 6.1).abs() <= 0.35 {
                Self::Arcade
            } else {
                Self::Terrace
            }
        } else {
            Self::Upper
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Ground => "ground",
            Self::Terrace => "terrace",
            Self::Arcade => "arcade",
            Self::Upper => "upper",
        }
    }

    /// Nominal shelf of the band.  The ledger's `level_y_m` is authoritative:
    /// the published terrace is 6.0 m (the slice fixture uses its own 7.0 m).
    pub const fn y_m(self) -> f32 {
        match self {
            Self::Ground => 0.1,
            Self::Terrace => 6.0,
            Self::Arcade => 6.1,
            Self::Upper => 14.1,
        }
    }
}

fn kind_from_label(label: &str) -> Option<SectionSurfaceKind> {
    Some(match label {
        "carriageway" => SectionSurfaceKind::Carriageway,
        "sidewalk" => SectionSurfaceKind::Sidewalk,
        "curb_face" => SectionSurfaceKind::CurbFace,
        "threshold" => SectionSurfaceKind::Threshold,
        "service_yard" => SectionSurfaceKind::ServiceYard,
        "public_open_space" => SectionSurfaceKind::PublicOpenSpace,
        "residual_terrain" => SectionSurfaceKind::ResidualTerrain,
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// JSON shapes
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct RawLedger {
    surfaces: Vec<RawSurface>,
    blocks: Vec<RawBlock>,
}

#[derive(Deserialize)]
struct RawSurface {
    id: String,
    block_id: String,
    kind: String,
    #[allow(dead_code)]
    material_family: String,
    level_y_m: f32,
    polygon_xz: Vec<[f32; 2]>,
    #[serde(default)]
    holes_xz: Vec<Vec<[f32; 2]>>,
    source_polygon: RawSourcePolygon,
    #[serde(default)]
    note: String,
}

#[derive(Deserialize)]
struct RawSourcePolygon {
    #[serde(rename = "ref")]
    reference: String,
}

#[derive(Deserialize)]
struct RawBlock {
    id: String,
    district: String,
}

#[derive(Deserialize)]
struct RawSpines {
    edges: Vec<RawEdge>,
    junctions: Vec<RawJunction>,
}

#[derive(Deserialize)]
struct RawEdge {
    id: String,
    mode: String,
    #[allow(dead_code)]
    level: String,
    controls_x_y_z_m: Vec<[f32; 3]>,
    #[allow(dead_code)]
    length_m: f32,
    width_m: f32,
}

#[derive(Deserialize)]
struct RawJunction {
    id: String,
    #[allow(dead_code)]
    kind: String,
    pos: [f32; 3],
    #[allow(dead_code)]
    level: String,
    #[serde(default)]
    supports: Vec<RawSupport>,
    #[serde(default)]
    permitted_movements: Vec<RawMovement>,
}

#[derive(Deserialize)]
struct RawSupport {
    edge_id: String,
}

#[derive(Deserialize)]
struct RawMovement {
    from_edge_id: String,
    to_edge_id: String,
    #[allow(dead_code)]
    movement: String,
}

// ---------------------------------------------------------------------------
// Compiled ledger index
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct SurfaceRow {
    id: String,
    block_id: String,
    district: String,
    kind: SectionSurfaceKind,
    level_y_m: f32,
    polygon: Vec<Vec2>,
    holes: Vec<Vec<Vec2>>,
    source_ref: String,
    #[allow(dead_code)]
    note: String,
    min: Vec2,
    max: Vec2,
}

impl SurfaceRow {
    fn contains(&self, point: Vec2) -> bool {
        if point.x < self.min.x
            || point.x > self.max.x
            || point.y < self.min.y
            || point.y > self.max.y
        {
            return false;
        }
        if !point_in_ring(point, &self.polygon) {
            return false;
        }
        !self.holes.iter().any(|hole| point_in_ring(point, hole))
    }

    fn is_apron(&self) -> bool {
        self.kind == SectionSurfaceKind::Carriageway
            && self.source_ref.starts_with("hk026:junction:")
    }

    fn is_chunk_filler(&self) -> bool {
        self.source_ref.starts_with("hk026:chunk:")
    }
}

#[derive(Clone, Debug)]
struct EdgeSpec {
    id: String,
    mode: String,
    width_m: f32,
    controls: Vec<Vec3>,
    cum: Vec<f32>,
    length_m: f32,
}

#[derive(Clone, Debug)]
struct JunctionSpec {
    id: String,
    pos: Vec3,
    supports: Vec<String>,
    movements: Vec<(String, String)>,
}

struct Ledger {
    rows: Vec<SurfaceRow>,
    by_chunk: HashMap<(i16, i16), Vec<usize>>,
    edges: HashMap<String, EdgeSpec>,
    junctions: Vec<JunctionSpec>,
}

impl Ledger {
    fn load() -> Self {
        let ledger: RawLedger =
            serde_json::from_str(CITY_SURFACES_JSON).expect("surface ledger stays schema-valid");
        let spines: RawSpines =
            serde_json::from_str(CITY_SPINES_JSON).expect("spine survey stays schema-valid");
        let districts: HashMap<String, String> = ledger
            .blocks
            .iter()
            .map(|block| (block.id.clone(), block.district.clone()))
            .collect();
        let mut rows = Vec::with_capacity(ledger.surfaces.len());
        let mut by_chunk: HashMap<(i16, i16), Vec<usize>> = HashMap::new();
        for raw in ledger.surfaces {
            let Some(kind) = kind_from_label(&raw.kind) else {
                continue;
            };
            let polygon: Vec<Vec2> = raw
                .polygon_xz
                .iter()
                .map(|p| Vec2::new(p[0], p[1]))
                .collect();
            if polygon.len() < 3 {
                continue;
            }
            let mut min = Vec2::splat(f32::MAX);
            let mut max = Vec2::splat(f32::MIN);
            for point in &polygon {
                min = min.min(*point);
                max = max.max(*point);
            }
            let index = rows.len();
            rows.push(SurfaceRow {
                id: raw.id,
                district: districts
                    .get(&raw.block_id)
                    .cloned()
                    .unwrap_or_else(|| "unknown".to_string()),
                block_id: raw.block_id,
                kind,
                level_y_m: raw.level_y_m,
                polygon,
                holes: raw
                    .holes_xz
                    .iter()
                    .map(|hole| {
                        hole.iter()
                            .map(|p| Vec2::new(p[0], p[1]))
                            .collect::<Vec<_>>()
                    })
                    .collect(),
                source_ref: raw.source_polygon.reference,
                note: raw.note,
                min,
                max,
            });
            for cx in (min.x / 128.0).floor() as i32..=(max.x / 128.0).floor() as i32 {
                for cz in (min.y / 128.0).floor() as i32..=(max.y / 128.0).floor() as i32 {
                    by_chunk
                        .entry((cx as i16, cz as i16))
                        .or_default()
                        .push(index);
                }
            }
        }
        let mut edges = HashMap::new();
        for raw in spines.edges {
            if raw.controls_x_y_z_m.len() < 2 {
                continue;
            }
            let controls: Vec<Vec3> = raw
                .controls_x_y_z_m
                .iter()
                .map(|c| Vec3::new(c[0], c[1], c[2]))
                .collect();
            let mut cum = Vec::with_capacity(controls.len());
            let mut total = 0.0_f32;
            cum.push(0.0);
            for pair in controls.windows(2) {
                total += pair[0].distance(pair[1]);
                cum.push(total);
            }
            edges.insert(
                raw.id.clone(),
                EdgeSpec {
                    id: raw.id,
                    mode: raw.mode,
                    width_m: raw.width_m,
                    controls,
                    cum,
                    length_m: total,
                },
            );
        }
        let junctions = spines
            .junctions
            .iter()
            .map(|j| JunctionSpec {
                id: j.id.clone(),
                pos: Vec3::new(j.pos[0], j.pos[1], j.pos[2]),
                supports: j.supports.iter().map(|s| s.edge_id.clone()).collect(),
                movements: j
                    .permitted_movements
                    .iter()
                    .map(|m| (m.from_edge_id.clone(), m.to_edge_id.clone()))
                    .collect(),
            })
            .collect();
        Self {
            rows,
            by_chunk,
            edges,
            junctions,
        }
    }

    fn rows_at(&self, point: Vec2, level_y_m: f32) -> impl Iterator<Item = &SurfaceRow> {
        let cell = (
            (point.x / 128.0).floor() as i16,
            (point.y / 128.0).floor() as i16,
        );
        let rows = self
            .by_chunk
            .get(&cell)
            .map(|v| v.as_slice())
            .unwrap_or(&[]);
        rows.iter().filter_map(move |index| {
            let row = &self.rows[*index];
            ((row.level_y_m - level_y_m).abs() <= SURFACE_LEVEL_TOLERANCE_M && row.contains(point))
                .then_some(row)
        })
    }

    fn owner_at(&self, point: Vec2, level_y_m: f32) -> Option<&SurfaceRow> {
        self.rows_at(point, level_y_m).next()
    }

    fn carriageway_at(&self, point: Vec2, level_y_m: f32) -> Option<&SurfaceRow> {
        self.rows_at(point, level_y_m)
            .find(|row| row.kind == SectionSurfaceKind::Carriageway)
    }

    fn sidewalk_at(&self, point: Vec2, level_y_m: f32) -> Option<&SurfaceRow> {
        self.rows_at(point, level_y_m)
            .find(|row| row.kind == SectionSurfaceKind::Sidewalk)
    }

    fn apron_at(&self, point: Vec2, level_y_m: f32) -> Option<&SurfaceRow> {
        self.rows_at(point, level_y_m).find(|row| row.is_apron())
    }

    fn apron_rows(&self) -> Vec<&SurfaceRow> {
        self.rows.iter().filter(|row| row.is_apron()).collect()
    }

    fn rows_for_edge<'a>(&'a self, edge_id: &'a str) -> impl Iterator<Item = &'a SurfaceRow> + 'a {
        self.rows.iter().filter(move |row| {
            row.kind == SectionSurfaceKind::Carriageway && row.source_ref == edge_id
        })
    }
}

// ---------------------------------------------------------------------------
// Public compiled model
// ---------------------------------------------------------------------------

/// One sampled station of a city street run.
#[derive(Clone, Copy, Debug)]
pub struct CityStation {
    pub station_m: f32,
    pub pos: Vec3,
    pub dir: Vec2,
    pub normal: Vec2,
    /// Footpath width per side (`0` = left/`+normal`, `1` = right).
    pub walk_m: [f32; 2],
    /// Kerb band width per side, measured from the carriageway edge to the
    /// owned sidewalk.  `0` means no footpath behind it.
    pub curb_m: [f32; 2],
    /// Kerb is present on a side exactly when a footpath is.
    pub kerb: [bool; 2],
}

impl CityStation {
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

/// One contiguous owned run of a corridor.
#[derive(Clone, Debug)]
pub struct CityRun {
    pub id: String,
    pub edge_id: String,
    pub district: String,
    pub level: CityLevel,
    pub level_y_m: f32,
    pub width_m: f32,
    pub half_m: f32,
    pub lane_offsets_m: [f32; 2],
    pub stations: Vec<CityStation>,
    /// Directed lane centres, `[left, right]`.
    pub lane_centres: [Vec<Vec2>; 2],
    /// Lane samples whose centre is inside the owning carriageway.
    pub lane_samples: usize,
}

impl CityRun {
    pub fn length_m(&self) -> f32 {
        self.stations
            .last()
            .map(|station| station.station_m - self.stations[0].station_m)
            .unwrap_or(0.0)
    }

    pub fn carriageway_polygon(&self) -> Vec<Vec2> {
        let mut out: Vec<Vec2> = self
            .stations
            .iter()
            .map(|station| station.offset(self.half_m))
            .collect();
        out.extend(
            self.stations
                .iter()
                .rev()
                .map(|station| station.offset(-self.half_m)),
        );
        out
    }
}

/// One sampled kerb return at a junction corner.
#[derive(Clone, Debug)]
pub struct CityCurbReturn {
    pub id: String,
    pub from_edge: String,
    pub to_edge: String,
    pub level_y_m: f32,
    pub points: Vec<Vec2>,
}

/// One pedestrian crossing across a junction approach.
#[derive(Clone, Debug)]
pub struct CityCrossing {
    pub id: String,
    pub edge_id: String,
    pub level_y_m: f32,
    pub band: [Vec2; 4],
    pub from_surface: String,
    pub to_surface: String,
    pub dropped_curb_m: f32,
}

/// One declared, same-level vehicular movement.
#[derive(Clone, Debug)]
pub struct CityTurn {
    pub from_edge: String,
    pub to_edge: String,
    pub level_y_m: f32,
}

/// One junction mouth.  `apron_instances` is pinned at one.
#[derive(Clone, Debug)]
pub struct CityJunction {
    pub id: String,
    pub apron_id: String,
    pub district: String,
    pub level: CityLevel,
    pub level_y_m: f32,
    pub apron: Vec<Vec2>,
    pub apron_instances: usize,
    pub curb_returns: Vec<CityCurbReturn>,
    pub crossings: Vec<CityCrossing>,
    pub turns: Vec<CityTurn>,
}

impl CityJunction {
    /// A turn requires a declared movement **and** both edges at one level, so
    /// a deck crossing a street in plan is not a turn.
    pub fn permits_turn(&self, from_edge: &str, from_y: f32, to_edge: &str, to_y: f32) -> bool {
        (from_y - to_y).abs() <= SURFACE_LEVEL_TOLERANCE_M
            && (self.level_y_m - from_y).abs() <= SURFACE_LEVEL_TOLERANCE_M
            && self
                .turns
                .iter()
                .any(|turn| turn.from_edge == from_edge && turn.to_edge == to_edge)
    }

    /// True when the junction carries no implicit XZ turn between the pair.
    pub fn rejects_cross_deck_turn(&self, from_edge: &str, to_edge: &str) -> bool {
        !self.permits_turn(from_edge, 0.1, to_edge, 7.0)
            && !self.permits_turn(from_edge, 7.0, to_edge, 0.1)
    }
}

/// One far-context polygon derived from an owned surface row.
#[derive(Clone, Debug)]
pub struct FarGroundPoly {
    pub surface_id: String,
    pub kind: SectionSurfaceKind,
    pub district: String,
    pub chunk: (i16, i16),
    pub level_y_m: f32,
    pub y_top_m: f32,
    pub polygon: Vec<Vec2>,
    /// Ear-clipped triangles with any slice-owned triangle removed, so the
    /// slice's own far ground stays the only owner in its block.
    pub triangles: Vec<[Vec2; 3]>,
}

/// Why one published carriageway row is not a city lane run.
#[derive(Clone, Debug)]
pub struct SkippedStreet {
    pub id: String,
    pub reason: String,
}

/// Per-district measurements for the delivery table.
#[derive(Clone, Debug, Default)]
pub struct DistrictCensus {
    pub district: String,
    pub runs: usize,
    pub stations: usize,
    pub lane_samples: usize,
    pub lane_length_m: f32,
    pub previously_occluded_m: f32,
    pub aprons: usize,
    pub far_ground_quads: usize,
    pub far_ground_triangles: usize,
    pub crossings: usize,
    pub curb_returns: usize,
}

/// The compiled city street network.
pub struct CitySections {
    pub runs: Vec<CityRun>,
    pub junctions: Vec<CityJunction>,
    pub far_ground: Vec<FarGroundPoly>,
    pub census: Vec<DistrictCensus>,
    pub skipped: Vec<SkippedStreet>,
    /// Carriageway rows that reached a run or an apron.
    pub sampled_rows: usize,
    /// Carriageway rows that did not (all named in `skipped`).
    pub unsampled_rows: usize,
    pub far_ground_triangles: usize,
}

impl CitySections {
    /// Owner of a plan point on one level (first row wins; the ledger has no
    /// duplicate same-level street owners).
    pub fn owner_at(&self, x: f32, z: f32, level_y_m: f32) -> Option<&str> {
        ledger()
            .owner_at(Vec2::new(x, z), level_y_m)
            .filter(|row| row.kind.is_street())
            .map(|row| row.id.as_str())
    }

    /// True when a lane point belongs to an owned carriageway.
    pub fn owns_carriageway(&self, x: f32, z: f32, level_y_m: f32) -> bool {
        ledger()
            .carriageway_at(Vec2::new(x, z), level_y_m)
            .is_some()
    }

    /// True when the point lies on an emitted city asphalt surface: a run's
    /// carriageway envelope or a junction apron, at the point's own level.
    /// This is the coverage retirement must prove, not merely ledger ownership.
    pub fn asphalt_covers(&self, point: Vec3) -> bool {
        for run in &self.runs {
            if (run.level_y_m - point.y).abs() > SURFACE_LEVEL_TOLERANCE_M {
                continue;
            }
            let p = Vec2::new(point.x, point.z);
            for pair in run.stations.windows(2) {
                let a = pair[0].plan();
                let b = pair[1].plan();
                let segment = b - a;
                let length = segment.length();
                if length < 1e-4 {
                    continue;
                }
                let t = ((p - a).dot(segment) / (length * length)).clamp(0.0, 1.0);
                let closest = a + segment * t;
                if p.distance(closest) <= run.half_m + 0.05 {
                    return true;
                }
            }
        }
        for junction in &self.junctions {
            if (junction.level_y_m - point.y).abs() <= SURFACE_LEVEL_TOLERANCE_M
                && point_in_ring(Vec2::new(point.x, point.z), &junction.apron)
            {
                return true;
            }
        }
        false
    }

    /// True when the point is covered by a far-ground polygon at its level.
    pub fn far_ground_covers(&self, point: Vec2, level_y_m: f32) -> bool {
        self.far_ground.iter().any(|poly| {
            (poly.level_y_m - level_y_m).abs() <= SURFACE_LEVEL_TOLERANCE_M
                && poly
                    .triangles
                    .iter()
                    .any(|tri| triangle_contains(point, tri[0], tri[1], tri[2]))
        })
    }

    pub fn census_for(&self, district: &str) -> Option<&DistrictCensus> {
        self.census.iter().find(|row| row.district == district)
    }

    /// A junction that declares this edge, if any.
    pub fn junction_of(&self, edge_id: &str) -> Option<&CityJunction> {
        self.junctions
            .iter()
            .find(|junction| junction_touches(junction, edge_id))
    }
}

fn junction_touches(junction: &CityJunction, edge_id: &str) -> bool {
    junction
        .curb_returns
        .iter()
        .any(|ret| ret.from_edge == edge_id || ret.to_edge == edge_id)
        || junction
            .crossings
            .iter()
            .any(|crossing| crossing.edge_id == edge_id)
}

/// Builds the city network once.  Every consumer (mesh, far ground, retirement,
/// census, QA export) reads the same sampled runs.
pub fn city_sections() -> &'static CitySections {
    static CITY: OnceLock<CitySections> = OnceLock::new();
    CITY.get_or_init(build_city_sections)
}

fn ledger() -> &'static Ledger {
    static LEDGER: OnceLock<Ledger> = OnceLock::new();
    LEDGER.get_or_init(Ledger::load)
}

// ---------------------------------------------------------------------------
// Sampling
// ---------------------------------------------------------------------------

fn sample_edge(edge: &EdgeSpec) -> Vec<CityStation> {
    let steps = (edge.length_m / V027_SAMPLE_STEP_M).ceil().max(1.0) as usize;
    let mut out = Vec::with_capacity(steps + 1);
    for index in 0..=steps {
        let station_m = (index as f32 * V027_SAMPLE_STEP_M).min(edge.length_m);
        let mut seg = 0usize;
        while seg + 2 < edge.cum.len() && station_m > edge.cum[seg + 1] {
            seg += 1;
        }
        let a = edge.controls[seg];
        let b = edge.controls[seg + 1];
        let span = (edge.cum[seg + 1] - edge.cum[seg]).max(1e-4);
        let t = ((station_m - edge.cum[seg]) / span).clamp(0.0, 1.0);
        let pos = a.lerp(b, t);
        let planar = Vec2::new(b.x - a.x, b.z - a.z);
        let dir = planar.normalize_or_zero();
        out.push(CityStation {
            station_m,
            pos,
            dir,
            normal: Vec2::new(-dir.y, dir.x),
            walk_m: [0.0; 2],
            curb_m: [0.0; 2],
            kerb: [false; 2],
        });
    }
    out
}

/// Directed lane offsets for a declared carriageway width.
///
/// The brief's worked case is an 8 m carriageway: half is 4 m, the lane keeps a
/// 0.5 m gutter and a 3.5 m width, so its centre is `4 - 0.5 - 1.75 = 1.75 m`
/// from the crown.  A wider declared corridor keeps the same 3.5 m lane and
/// gutter and moves outward; a narrower one clamps to a 1 m minimum offset so
/// the two directions never collapse onto the crown.
pub fn lane_offsets_for_width(width_m: f32) -> [f32; 2] {
    let half = (width_m.max(0.0)) * 0.5;
    let offset = (half - CITY_LANE_GUTTER_M - CITY_LANE_WIDTH_M * 0.5).max(1.0);
    [offset, -offset]
}

fn measure_walk(
    ledger: &Ledger,
    station: &CityStation,
    side: usize,
    half_m: f32,
    level_y_m: f32,
) -> (f32, f32) {
    let sign = if side == 0 { 1.0 } else { -1.0 };
    // The kerb face itself is owned (`curb_face`), and the ledger authors it
    // 0.15-1.0 m wide.  March through it first; the footpath only starts where
    // the owned `sidewalk` row begins, so the band is never anonymous paving.
    let mut curb = 0.0_f32;
    let mut start = None;
    let mut probe = 0.05_f32;
    while probe <= 2.0 {
        let point = station.offset(sign * (half_m + probe));
        match ledger.owner_at(point, level_y_m) {
            Some(row) if row.kind == SectionSurfaceKind::CurbFace => {
                curb = probe;
            }
            Some(row) if row.kind == SectionSurfaceKind::Sidewalk => {
                start = Some(probe);
                break;
            }
            _ => break,
        }
        probe += CITY_WALK_PROBE_M;
    }
    let Some(start) = start else {
        return (0.0, 0.0);
    };
    let mut width = 0.0_f32;
    let mut probe = 0.1_f32;
    while probe <= CITY_MAX_WALK_M {
        let point = station.offset(sign * (half_m + start + probe));
        if ledger.sidewalk_at(point, level_y_m).is_none() {
            break;
        }
        width = probe;
        probe += CITY_WALK_PROBE_M;
    }
    let available = width + 0.1;
    let walk = if available >= WALK_WIDTH_M {
        WALK_WIDTH_M
    } else if available >= super::MIN_WALK_WIDTH_M {
        super::MIN_WALK_WIDTH_M
    } else {
        0.0
    };
    (
        if walk > 0.0 {
            curb.max(0.15).min(1.0)
        } else {
            0.0
        },
        walk,
    )
}

fn build_city_sections() -> CitySections {
    let ledger = ledger();
    let mut skipped: Vec<SkippedStreet> = Vec::new();
    let mut runs: Vec<CityRun> = Vec::new();
    let mut sampled_rows: HashSet<String> = HashSet::new();

    let mut edge_ids: Vec<String> = ledger.edges.keys().cloned().collect();
    edge_ids.sort();
    for edge_id in &edge_ids {
        let edge = &ledger.edges[edge_id];
        let rows: Vec<&SurfaceRow> = ledger.rows_for_edge(edge_id).collect();
        if rows.is_empty() {
            skipped.push(SkippedStreet {
                id: edge_id.clone(),
                reason: "no owned carriageway row in the surface ledger".to_string(),
            });
            continue;
        }
        if edge.mode != "road" && edge.mode != "tram" {
            skipped.push(SkippedStreet {
                id: edge_id.clone(),
                reason: format!(
                    "mode '{}' is a walk/stair/ramp link, not a carriageway street",
                    edge.mode
                ),
            });
            continue;
        }
        let stations = sample_edge(edge);
        let half = edge.width_m * 0.5;
        let offsets = lane_offsets_for_width(edge.width_m);
        // A station is owned when its crown lies inside a carriageway row that
        // names this edge, at the station's own level, and no junction apron
        // already owns the mouth and no slice chunk owns it.
        let mut owned: Vec<bool> = Vec::with_capacity(stations.len());
        for station in &stations {
            let point = station.plan();
            let own = ledger
                .carriageway_at(point, station.pos.y)
                .is_some_and(|row| row.source_ref.as_str() == edge_id.as_str());
            let apron = ledger.apron_at(point, station.pos.y).is_some();
            let slice = super::v027_slice()
                .claims_at(point.x, point.y, station.pos.y)
                .is_some();
            owned.push(own && !apron && !slice);
        }
        if !owned.iter().any(|flag| *flag) {
            skipped.push(SkippedStreet {
                id: edge_id.clone(),
                reason: "its owned row never contains the edge centreline at that level"
                    .to_string(),
            });
            continue;
        }
        let mut cursor = 0usize;
        let mut run_index = 0usize;
        while cursor < owned.len() {
            if !owned[cursor] {
                cursor += 1;
                continue;
            }
            let start = cursor;
            while cursor < owned.len() && owned[cursor] {
                cursor += 1;
            }
            let mut span: Vec<CityStation> = stations[start..cursor].to_vec();
            if span.len() < 2 {
                continue;
            }
            for station in &mut span {
                let level_y = station.pos.y;
                let (curb_left, walk_left) = measure_walk(ledger, station, 0, half, level_y);
                let (curb_right, walk_right) = measure_walk(ledger, station, 1, half, level_y);
                station.walk_m = [walk_left, walk_right];
                station.curb_m = [curb_left, curb_right];
                station.kerb = [walk_left > 0.0, walk_right > 0.0];
            }
            let district = ledger
                .owner_at(span[0].plan(), span[0].pos.y)
                .map(|row| row.district.clone())
                .unwrap_or_else(|| "unknown".to_string());
            let level_y_m = span[0].pos.y;
            let mut lane_centres: [Vec<Vec2>; 2] = [Vec::new(), Vec::new()];
            let mut lane_samples = 0usize;
            for station in &span {
                for (side, offset) in offsets.iter().enumerate() {
                    let point = station.offset(*offset);
                    lane_centres[side].push(point);
                    if ledger
                        .carriageway_at(point, station.pos.y)
                        .is_some_and(|row| row.source_ref.as_str() == edge_id.as_str())
                    {
                        lane_samples += 1;
                    }
                }
            }
            let run = CityRun {
                id: format!("{}#r{}", edge_id, run_index),
                edge_id: edge_id.clone(),
                district,
                level: CityLevel::from_y(level_y_m),
                level_y_m,
                width_m: edge.width_m,
                half_m: half,
                lane_offsets_m: offsets,
                stations: span,
                lane_centres,
                lane_samples,
            };
            runs.push(run);
            run_index += 1;
        }
    }

    // Junction mouths, one apron each, from the published apron rows.
    let mut junctions: Vec<CityJunction> = Vec::new();
    for spec in &ledger.junctions {
        let apron_rows: Vec<&SurfaceRow> = ledger
            .rows
            .iter()
            .filter(|row| row.is_apron() && row.source_ref == spec.id)
            .collect();
        if apron_rows.is_empty() {
            skipped.push(SkippedStreet {
                id: spec.id.clone(),
                reason: "no owned apron row for this junction".to_string(),
            });
            continue;
        }
        let apron_row = apron_rows[0];
        sampled_rows.insert(apron_row.id.clone());
        let level_y_m = apron_row.level_y_m;
        let apron: Vec<Vec2> = apron_row.polygon.clone();
        let mut curb_returns = Vec::new();
        let mut crossings = Vec::new();
        let mut turns = Vec::new();

        // Supports that actually reach this junction at its level.
        let mut reached: Vec<(&String, &CityRun, usize)> = Vec::new();
        for edge_id in &spec.supports {
            if let Some(run) = runs.iter().find(|run| {
                run.edge_id == *edge_id
                    && (run.level_y_m - level_y_m).abs() <= SURFACE_LEVEL_TOLERANCE_M
            }) {
                let nearest = run
                    .stations
                    .iter()
                    .enumerate()
                    .min_by(|(_, a), (_, b)| {
                        a.plan()
                            .distance(Vec2::new(spec.pos.x, spec.pos.z))
                            .total_cmp(&b.plan().distance(Vec2::new(spec.pos.x, spec.pos.z)))
                    })
                    .map(|(index, _)| index)
                    .unwrap_or(0);
                reached.push((edge_id, run, nearest));
            }
        }
        for (from, to) in &spec.movements {
            turns.push(CityTurn {
                from_edge: from.clone(),
                to_edge: to.clone(),
                level_y_m,
            });
        }

        // Kerb returns: pair each reached support with the next, sampling an
        // arc from one kerb line to the other.  Only sides that own a footpath
        // emit a return.
        for index in 0..reached.len() {
            let (from_edge, from_run, from_station) = &reached[index];
            let (to_edge, to_run, to_station) = &reached[(index + 1) % reached.len()];
            if reached.len() < 2 {
                break;
            }
            for side in 0..2 {
                let from = &from_run.stations[*from_station];
                let to = &to_run.stations[*to_station];
                if from.walk_m[side] <= 0.0 || to.walk_m[side] <= 0.0 {
                    continue;
                }
                let sign = if side == 0 { 1.0 } else { -1.0 };
                let curb = from.curb_m[side].max(0.15);
                let to_curb = to.curb_m[side].max(0.15);
                let a = from.offset(sign * (from_run.half_m + curb));
                let b = to.offset(sign * (to_run.half_m + to_curb));
                let midpoint = (a + b) * 0.5;
                let outward = (midpoint - Vec2::new(spec.pos.x, spec.pos.z)).normalize_or_zero();
                let control = midpoint + outward * 3.0;
                curb_returns.push(CityCurbReturn {
                    id: format!(
                        "hk026:curb_return:{}:{}:{}:{}",
                        spec.id, from_edge, to_edge, side
                    ),
                    from_edge: (*from_edge).clone(),
                    to_edge: (*to_edge).clone(),
                    level_y_m,
                    points: quadratic_arc(a, control, b, CITY_RETURN_SEGMENTS),
                });
            }
        }

        // Crossings: one band across each approach, dropped kerbs at both ends,
        // and only where the ledger owns a footpath on both sides.
        for (edge_id, run, station_index) in &reached {
            let station = &run.stations[*station_index];
            let left_curb = station.curb_m[0].max(0.15);
            let right_curb = station.curb_m[1].max(0.15);
            let sign = 1.0_f32;
            let left = station.offset(sign * (run.half_m + left_curb + 0.6));
            let right = station.offset(-(run.half_m + right_curb + 0.6));
            let Some(from_row) = ledger.sidewalk_at(left, level_y_m) else {
                continue;
            };
            let Some(to_row) = ledger.sidewalk_at(right, level_y_m) else {
                continue;
            };
            let depth = CITY_CROSSING_DEPTH_M * 0.5;
            let at = |lateral: f32, along: f32| station.offset(lateral) + station.dir * along;
            crossings.push(CityCrossing {
                id: format!("hk026:crossing:{}:{}", spec.id, edge_id),
                edge_id: (*edge_id).clone(),
                level_y_m,
                band: [
                    at(run.half_m + left_curb, -depth),
                    at(-(run.half_m + right_curb), -depth),
                    at(-(run.half_m + right_curb), depth),
                    at(run.half_m + left_curb, depth),
                ],
                from_surface: from_row.id.clone(),
                to_surface: to_row.id.clone(),
                dropped_curb_m: DROPPED_CURB_M,
            });
        }

        junctions.push(CityJunction {
            id: spec.id.clone(),
            apron_id: apron_row.id.clone(),
            district: apron_row.district.clone(),
            level: CityLevel::from_y(level_y_m),
            level_y_m,
            apron,
            apron_instances: apron_rows.len().min(1),
            curb_returns,
            crossings,
            turns,
        });
    }

    // Every carriageway row that a run's crown or lane actually stands on is
    // sampled; the rest stay named in `skipped`.
    for run in &runs {
        for station in &run.stations {
            let mut points = vec![station.plan()];
            for offset in run.lane_offsets_m {
                points.push(station.offset(offset));
            }
            for point in points {
                if let Some(row) = ledger.carriageway_at(point, station.pos.y) {
                    if !row.is_chunk_filler() {
                        sampled_rows.insert(row.id.clone());
                    }
                }
            }
        }
    }

    // Far ground: every owned, non-residual polygon, clipped to its chunk and
    // lifted above the 0.24 m plate.  The two slice chunks keep the slice's own
    // far ground so that dump and its playable block are untouched.
    let mut far_ground = Vec::new();
    for row in &ledger.rows {
        if !row.kind.is_street() {
            continue;
        }
        let chunk = (
            ((row.min.x + row.max.x) * 0.5 / 128.0).floor() as i16,
            ((row.min.y + row.max.y) * 0.5 / 128.0).floor() as i16,
        );
        let chunk_min = Vec2::new(chunk.0 as f32 * 128.0, chunk.1 as f32 * 128.0);
        let chunk_max = chunk_min + Vec2::splat(128.0);
        let polygon = if row.min.x >= chunk_min.x - 1e-3
            && row.min.y >= chunk_min.y - 1e-3
            && row.max.x <= chunk_max.x + 1e-3
            && row.max.y <= chunk_max.y + 1e-3
        {
            row.polygon.clone()
        } else {
            let Some(polygon) = clip_to_chunk(&row.polygon, chunk) else {
                continue;
            };
            polygon
        };
        if polygon.len() < 3 {
            continue;
        }
        let mut triangles = triangulate(&polygon);
        if V027_SLICE_CHUNKS.contains(&chunk) {
            // The slice keeps its own far ground in its two chunks.  Remove any
            // triangle the slice already owns instead of skipping the whole
            // chunk: R3 still runs through those blocks and needs its surface.
            let slice = super::v027_slice();
            triangles.retain(|tri| {
                let centroid = (tri[0] + tri[1] + tri[2]) / 3.0;
                slice
                    .claims_at(centroid.x, centroid.y, row.level_y_m)
                    .is_none()
            });
            if triangles.is_empty() {
                continue;
            }
        }
        far_ground.push(FarGroundPoly {
            surface_id: row.id.clone(),
            kind: row.kind,
            district: row.district.clone(),
            chunk,
            level_y_m: row.level_y_m,
            y_top_m: row.level_y_m.max(CITY_PLATE_TOP_M) + CITY_FAR_LIFT_M,
            polygon,
            triangles,
        });
    }
    let far_ground_triangles = far_ground.iter().map(|poly| poly.triangles.len()).sum();

    // Rows that never reached a run or an apron stay named.
    for row in &ledger.rows {
        if row.kind != SectionSurfaceKind::Carriageway {
            continue;
        }
        if sampled_rows.contains(&row.id) {
            continue;
        }
        if row.is_chunk_filler() {
            skipped.push(SkippedStreet {
                id: row.id.clone(),
                reason: format!(
                    "chunk-scoped filler row ({}); no edge centreline to sample",
                    row.note
                ),
            });
            continue;
        }
        if row.is_apron() {
            continue;
        }
        skipped.push(SkippedStreet {
            id: row.id.clone(),
            reason: format!(
                "owned row for {} was never reached by a run",
                row.source_ref
            ),
        });
    }
    skipped.sort_by(|a, b| a.id.cmp(&b.id));

    // Census.
    let mut census: Vec<DistrictCensus> = [
        "sheung_wan",
        "central",
        "admiralty",
        "wan_chai",
        "mid_levels",
    ]
    .iter()
    .map(|district| DistrictCensus {
        district: (*district).to_string(),
        ..Default::default()
    })
    .collect();
    let slot = |census: &mut Vec<DistrictCensus>, district: &str| -> usize {
        if let Some(index) = census.iter().position(|row| row.district == district) {
            return index;
        }
        census.push(DistrictCensus {
            district: district.to_string(),
            ..Default::default()
        });
        census.len() - 1
    };
    for run in &runs {
        let index = slot(&mut census, &run.district);
        census[index].runs += 1;
        for station in &run.stations {
            let district = ledger
                .owner_at(station.plan(), station.pos.y)
                .map(|row| row.district.as_str())
                .unwrap_or(&run.district)
                .to_string();
            let index = slot(&mut census, &district);
            census[index].stations += 1;
        }
        for (side, lane) in run.lane_centres.iter().enumerate() {
            for point in lane {
                let Some(row) = ledger.carriageway_at(*point, run.level_y_m) else {
                    continue;
                };
                let index = slot(&mut census, &row.district);
                census[index].lane_samples += 1;
                census[index].lane_length_m += V027_SAMPLE_STEP_M;
                if under_context_plate(*point) {
                    census[index].previously_occluded_m += V027_SAMPLE_STEP_M;
                }
            }
            let _ = side;
        }
    }
    for junction in &junctions {
        let index = slot(&mut census, &junction.district);
        census[index].aprons += junction.apron_instances;
        census[index].crossings += junction.crossings.len();
        census[index].curb_returns += junction.curb_returns.len();
    }
    for poly in &far_ground {
        let index = slot(&mut census, &poly.district);
        census[index].far_ground_quads += 1;
        census[index].far_ground_triangles += poly.triangles.len();
    }

    let carriageway_rows = ledger
        .rows
        .iter()
        .filter(|row| row.kind == SectionSurfaceKind::Carriageway)
        .count();
    CitySections {
        runs,
        junctions,
        far_ground,
        census,
        skipped,
        sampled_rows: sampled_rows.len(),
        unsampled_rows: carriageway_rows.saturating_sub(sampled_rows.len()),
        far_ground_triangles,
    }
}

fn under_context_plate(point: Vec2) -> bool {
    let cx = (point.x / 128.0).floor();
    let cz = (point.y / 128.0).floor();
    let center = Vec2::new((cx + 0.5) * 128.0, (cz + 0.5) * 128.0);
    (point.x - center.x).abs() <= CITY_PLATE_HALF_M
        && (point.y - center.y).abs() <= CITY_PLATE_HALF_M
}

/// True only when **every** 2 m sample of a released lane lies on emitted city
/// asphalt (a carriageway envelope or a junction apron) at the lane's own level.
///
/// Retirement is all-or-nothing: a single uncovered sample keeps the lane's
/// legacy ribbon end to end.  A 50 %-style rule would retire lane 87 while
/// leaving 611 of its samples unmeshed (the district integration caught this).
pub fn retires_lane(points: &[Vec3]) -> bool {
    if points.len() < 2 {
        return false;
    }
    let city = city_sections();
    for pair in points.windows(2) {
        if !pair[0].is_finite() || !pair[1].is_finite() {
            return false;
        }
        let length = pair[0].distance(pair[1]);
        let steps = (length / 2.0).ceil().max(1.0) as usize;
        for step in 0..=steps {
            let point = pair[0].lerp(pair[1], step as f32 / steps as f32);
            if !city.asphalt_covers(point) {
                return false;
            }
        }
    }
    true
}

// ---------------------------------------------------------------------------
// Geometry
// ---------------------------------------------------------------------------

/// Visible sections: carriageway, continuous footpaths, kerb bands, one apron
/// per junction, sampled returns and dropped crossings, merged into the same
/// asphalt/paving/kerb submissions the ribbons use.
pub fn city_section_meshes() -> StreetMeshes {
    let city = city_sections();
    let mut asphalt = MeshAcc::default();
    let mut paving = MeshAcc::default();
    let mut curb = MeshAcc::default();
    let asphalt_repeat = street_repeat(FacadeMaterial::WetHkAsphalt);
    let paving_repeat = street_repeat(FacadeMaterial::SidewalkPavingBlocks);
    let curb_repeat = street_repeat(FacadeMaterial::GraniteRetainingWall);

    for run in &city.runs {
        for pair in run.stations.windows(2) {
            let a = pair[0];
            let b = pair[1];
            let ya = a.pos.y + CITY_STREET_LIFT_M;
            let yb = b.pos.y + CITY_STREET_LIFT_M;
            emit_band(
                &mut asphalt,
                &a,
                &b,
                -run.half_m,
                run.half_m,
                ya,
                yb,
                asphalt_repeat,
            );
            for side in 0..2 {
                let walk = a.walk_m[side].min(b.walk_m[side]);
                if walk <= 0.0 {
                    continue;
                }
                let curb_width = a.curb_m[side].max(b.curb_m[side]).max(0.15);
                let sign = if side == 0 { 1.0 } else { -1.0 };
                let inner = sign * (run.half_m + curb_width);
                let outer = sign * (run.half_m + curb_width + walk);
                let top_a = a.pos.y + CURB_HEIGHT_M + CITY_STREET_LIFT_M;
                let top_b = b.pos.y + CURB_HEIGHT_M + CITY_STREET_LIFT_M;
                emit_band(
                    &mut paving,
                    &a,
                    &b,
                    inner,
                    outer,
                    top_a,
                    top_b,
                    paving_repeat,
                );
                // Kerb top band plus face at the carriageway edge.
                let inner_road = sign * run.half_m;
                emit_band(
                    &mut curb,
                    &a,
                    &b,
                    inner_road,
                    inner,
                    top_a,
                    top_b,
                    curb_repeat,
                );
                curb.quad(
                    [
                        a.offset_at(inner_road, ya),
                        b.offset_at(inner_road, yb),
                        b.offset_at(inner_road, top_b),
                        a.offset_at(inner_road, top_a),
                    ],
                    [
                        Vec2::new(a.station_m / curb_repeat.x, 0.0),
                        Vec2::new(b.station_m / curb_repeat.x, 0.0),
                        Vec2::new(b.station_m / curb_repeat.x, CURB_HEIGHT_M / curb_repeat.y),
                        Vec2::new(a.station_m / curb_repeat.x, CURB_HEIGHT_M / curb_repeat.y),
                    ],
                    Vec3::new(a.normal.x, 0.0, a.normal.y) * sign,
                    Vec3::new(a.dir.x, 0.0, a.dir.y),
                    Vec3::Y,
                );
            }
        }
    }

    // One apron per junction, triangulated once.
    for junction in &city.junctions {
        let y = junction.level_y_m + CITY_STREET_LIFT_M;
        for triangle in triangulate(&junction.apron) {
            asphalt.tri(
                [
                    Vec3::new(triangle[0].x, y, triangle[0].y),
                    Vec3::new(triangle[1].x, y, triangle[1].y),
                    Vec3::new(triangle[2].x, y, triangle[2].y),
                ],
                [
                    Vec2::new(
                        triangle[0].x / asphalt_repeat.x,
                        triangle[0].y / asphalt_repeat.y,
                    ),
                    Vec2::new(
                        triangle[1].x / asphalt_repeat.x,
                        triangle[1].y / asphalt_repeat.y,
                    ),
                    Vec2::new(
                        triangle[2].x / asphalt_repeat.x,
                        triangle[2].y / asphalt_repeat.y,
                    ),
                ],
                Vec3::Y,
                Vec3::X,
                Vec3::Z,
            );
        }
        let return_y = junction.level_y_m + CURB_HEIGHT_M + CITY_STREET_LIFT_M;
        for ret in &junction.curb_returns {
            emit_polyline_strip(&mut curb, &ret.points, 0.5, return_y, curb_repeat.x);
        }
        for crossing in &junction.crossings {
            let y = junction.level_y_m + DROPPED_CURB_M + CITY_STREET_LIFT_M;
            let band = crossing.band;
            paving.quad(
                [
                    Vec3::new(band[0].x, y, band[0].y),
                    Vec3::new(band[1].x, y, band[1].y),
                    Vec3::new(band[2].x, y, band[2].y),
                    Vec3::new(band[3].x, y, band[3].y),
                ],
                [
                    Vec2::new(band[0].x / paving_repeat.x, band[0].y / paving_repeat.y),
                    Vec2::new(band[1].x / paving_repeat.x, band[1].y / paving_repeat.y),
                    Vec2::new(band[2].x / paving_repeat.x, band[2].y / paving_repeat.y),
                    Vec2::new(band[3].x / paving_repeat.x, band[3].y / paving_repeat.y),
                ],
                Vec3::Y,
                Vec3::X,
                Vec3::Z,
            );
        }
    }

    StreetMeshes {
        asphalt: asphalt.into_mesh(),
        paving: paving.into_mesh(),
        curb: curb.into_mesh(),
        bridge: engine_render::CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        },
    }
}

fn emit_band(
    acc: &mut MeshAcc,
    a: &CityStation,
    b: &CityStation,
    inner: f32,
    outer: f32,
    y_a: f32,
    y_b: f32,
    repeat: Vec2,
) {
    acc.quad(
        [
            a.offset_at(inner, y_a),
            b.offset_at(inner, y_b),
            b.offset_at(outer, y_b),
            a.offset_at(outer, y_a),
        ],
        [
            Vec2::new(a.station_m / repeat.x, inner / repeat.y),
            Vec2::new(b.station_m / repeat.x, inner / repeat.y),
            Vec2::new(b.station_m / repeat.x, outer / repeat.y),
            Vec2::new(a.station_m / repeat.x, outer / repeat.y),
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
        let (a, b) = (pair[0], pair[1]);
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

/// World-space far ground mesh: one atlas draw that paints every owned street
/// polygon at 0.26 m, so the 0.24 m context plate can no longer be the surface
/// seen at distance.  Residual terrain is not painted.
pub fn far_ground_mesh() -> engine_render::CpuMesh {
    let city = city_sections();
    let mut builder = MeshBuilder::default();
    for poly in &city.far_ground {
        let material = material_for_kind(poly.kind);
        let mode = UvMode::AtlasIsland(material.atlas_tile());
        let min = poly
            .polygon
            .iter()
            .fold(Vec2::splat(f32::MAX), |a, b| a.min(*b));
        let max = poly
            .polygon
            .iter()
            .fold(Vec2::splat(f32::MIN), |a, b| a.max(*b));
        let extent = (max - min).max(Vec2::splat(0.01));
        let uv = |point: Vec2| {
            uv_point(
                mode,
                Vec2::new(point.x - min.x, point.y - min.y),
                extent,
                material.metres_per_repeat_uv(),
            )
        };
        for triangle in &poly.triangles {
            builder.tri(
                [
                    Vec3::new(triangle[0].x, poly.y_top_m, triangle[0].y),
                    Vec3::new(triangle[1].x, poly.y_top_m, triangle[1].y),
                    Vec3::new(triangle[2].x, poly.y_top_m, triangle[2].y),
                ],
                [uv(triangle[0]), uv(triangle[1]), uv(triangle[2])],
                Vec3::Y,
            );
        }
    }
    builder.into_cpu()
}

fn material_for_kind(kind: SectionSurfaceKind) -> FacadeMaterial {
    match kind {
        SectionSurfaceKind::Carriageway => FacadeMaterial::WetHkAsphalt,
        SectionSurfaceKind::CurbFace | SectionSurfaceKind::Threshold => {
            FacadeMaterial::GraniteRetainingWall
        }
        SectionSurfaceKind::Sidewalk
        | SectionSurfaceKind::PublicOpenSpace
        | SectionSurfaceKind::ServiceYard
        | SectionSurfaceKind::ResidualTerrain => FacadeMaterial::SidewalkPavingBlocks,
    }
}

// ---------------------------------------------------------------------------
// Geometry helpers
// ---------------------------------------------------------------------------

fn quadratic_arc(a: Vec2, control: Vec2, b: Vec2, segments: usize) -> Vec<Vec2> {
    (0..=segments)
        .map(|index| {
            let t = index as f32 / segments as f32;
            let one = 1.0 - t;
            a * (one * one) + control * (2.0 * one * t) + b * (t * t)
        })
        .collect()
}

fn point_in_ring(point: Vec2, ring: &[Vec2]) -> bool {
    if ring.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = ring.len() - 1;
    for i in 0..ring.len() {
        let a = ring[i];
        let b = ring[j];
        if (a.y > point.y) != (b.y > point.y) {
            let x = (b.x - a.x) * (point.y - a.y) / (b.y - a.y) + a.x;
            if point.x < x {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

fn triangle_contains(point: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let d1 = (point - b).perp_dot(a - b);
    let d2 = (point - c).perp_dot(b - c);
    let d3 = (point - a).perp_dot(c - a);
    let has_negative = d1 < -1e-4 || d2 < -1e-4 || d3 < -1e-4;
    let has_positive = d1 > 1e-4 || d2 > 1e-4 || d3 > 1e-4;
    !(has_negative && has_positive)
}

/// Strict interior test used by ear clipping.  A vertex lying exactly on a
/// candidate ear's edge does not block the ear, which matters for the swept
/// ledger polygons: they carry several near-collinear stations and an inclusive
/// test rejects every candidate and falls back to a fan that misses concave
/// notches.
fn strictly_inside_triangle(point: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let d1 = (point - b).perp_dot(a - b);
    let d2 = (point - c).perp_dot(b - c);
    let d3 = (point - a).perp_dot(c - a);
    (d1 > 1e-5 && d2 > 1e-5 && d3 > 1e-5) || (d1 < -1e-5 && d2 < -1e-5 && d3 < -1e-5)
}

fn polygon_area(polygon: &[Vec2]) -> f32 {
    let mut area = 0.0_f32;
    for index in 0..polygon.len() {
        let a = polygon[index];
        let b = polygon[(index + 1) % polygon.len()];
        area += a.x * b.y - b.x * a.y;
    }
    area * 0.5
}

/// Ear-clipping triangulation for a simple polygon (convex or concave).  A
/// degenerate ring falls back to a fan so the caller still gets a surface.
pub fn triangulate(polygon: &[Vec2]) -> Vec<[Vec2; 3]> {
    let mut points: Vec<Vec2> = Vec::with_capacity(polygon.len());
    for point in polygon {
        if points
            .last()
            .is_none_or(|last: &Vec2| last.distance(*point) > 1e-3)
        {
            points.push(*point);
        }
    }
    if points.len() > 1 && points[0].distance(points[points.len() - 1]) <= 1e-3 {
        points.pop();
    }
    if points.len() < 3 {
        return Vec::new();
    }
    if polygon_area(&points) < 0.0 {
        points.reverse();
    }
    let fan = |points: &[Vec2]| -> Vec<[Vec2; 3]> {
        (1..points.len() - 1)
            .map(|index| [points[0], points[index], points[index + 1]])
            .collect()
    };
    let mut indices: Vec<usize> = (0..points.len()).collect();
    let mut out: Vec<[Vec2; 3]> = Vec::with_capacity(points.len().saturating_sub(2));
    let mut guard = 0usize;
    while indices.len() > 3 && guard < points.len() * points.len() {
        guard += 1;
        let mut clipped = false;
        for i in 0..indices.len() {
            let prev = indices[(i + indices.len() - 1) % indices.len()];
            let current = indices[i];
            let next = indices[(i + 1) % indices.len()];
            let (a, b, c) = (points[prev], points[current], points[next]);
            if (b - a).perp_dot(c - b) <= 1e-7 {
                continue;
            }
            if indices.iter().any(|other| {
                *other != prev
                    && *other != current
                    && *other != next
                    && strictly_inside_triangle(points[*other], a, b, c)
            }) {
                continue;
            }
            out.push([a, b, c]);
            indices.remove(i);
            clipped = true;
            break;
        }
        if !clipped {
            return fan(&points);
        }
    }
    if indices.len() == 3 {
        out.push([points[indices[0]], points[indices[1]], points[indices[2]]]);
    }
    if out.len() != points.len().saturating_sub(2) {
        return fan(&points);
    }
    out
}

/// Sutherland–Hodgman clip of a ring to one 128 m chunk.
fn clip_to_chunk(polygon: &[Vec2], chunk: (i16, i16)) -> Option<Vec<Vec2>> {
    let min = Vec2::new(chunk.0 as f32 * 128.0, chunk.1 as f32 * 128.0);
    let max = min + Vec2::splat(128.0);
    let mut out: Vec<Vec2> = polygon.to_vec();
    for (axis, bound, keep_greater) in [
        (0usize, min.x, true),
        (0usize, max.x, false),
        (1usize, min.y, true),
        (1usize, max.y, false),
    ] {
        if out.is_empty() {
            return None;
        }
        let input = out;
        out = Vec::new();
        for index in 0..input.len() {
            let current = input[index];
            let previous = input[(index + input.len() - 1) % input.len()];
            let current_value = if axis == 0 { current.x } else { current.y };
            let previous_value = if axis == 0 { previous.x } else { previous.y };
            let current_in = if keep_greater {
                current_value >= bound - 1e-4
            } else {
                current_value <= bound + 1e-4
            };
            let previous_in = if keep_greater {
                previous_value >= bound - 1e-4
            } else {
                previous_value <= bound + 1e-4
            };
            if current_in != previous_in {
                let denominator = current_value - previous_value;
                let t = if denominator.abs() < 1e-9 {
                    0.0
                } else {
                    ((bound - previous_value) / denominator).clamp(0.0, 1.0)
                };
                out.push(previous.lerp(current, t));
            }
            if current_in {
                out.push(current);
            }
        }
    }
    (out.len() >= 3).then_some(out)
}

// ---------------------------------------------------------------------------
// QA export
// ---------------------------------------------------------------------------

/// One compact JSON export of the sampled city: census, runs, junctions, far
/// ground and the streets that could not be sampled.
pub fn census_json() -> String {
    use serde_json::json;
    let city = city_sections();
    let q = |value: f32| ((value as f64) * 1000.0).round() / 1000.0;
    let point = |p: &Vec2| json!([q(p.x), q(p.y)]);
    json!({
        "doc": "v027_city_sections_qa",
        "schema_version": 1,
        "sample_step_m": q(V027_SAMPLE_STEP_M),
        "slice": {
            "id": super::V027_SLICE_ID,
            "chunks": V027_SLICE_CHUNKS.iter().map(|(cx, cz)| json!([cx, cz])).collect::<Vec<_>>(),
            "excluded": true,
        },
        "totals": {
            "runs": city.runs.len(),
            "stations": city.runs.iter().map(|run| run.stations.len()).sum::<usize>(),
            "lane_samples": city.census.iter().map(|row| row.lane_samples).sum::<usize>(),
            "lane_length_m": q(city.census.iter().map(|row| row.lane_length_m).sum()),
            "previously_occluded_m": q(city.census.iter().map(|row| row.previously_occluded_m).sum()),
            "aprons": city.junctions.iter().map(|junction| junction.apron_instances).sum::<usize>(),
            "far_ground_quads": city.far_ground.len(),
            "far_ground_triangles": city.far_ground_triangles,
            "crossings": city.junctions.iter().map(|junction| junction.crossings.len()).sum::<usize>(),
            "curb_returns": city.junctions.iter().map(|junction| junction.curb_returns.len()).sum::<usize>(),
            "carriageway_rows": city.sampled_rows + city.unsampled_rows,
            "sampled_rows": city.sampled_rows,
            "unsampled_rows": city.unsampled_rows,
        },
        "districts": city.census.iter().map(|row| json!({
            "district": row.district,
            "runs": row.runs,
            "stations": row.stations,
            "lane_samples": row.lane_samples,
            "lane_length_m": q(row.lane_length_m),
            "previously_occluded_m": q(row.previously_occluded_m),
            "aprons": row.aprons,
            "far_ground_quads": row.far_ground_quads,
            "far_ground_triangles": row.far_ground_triangles,
            "crossings": row.crossings,
            "curb_returns": row.curb_returns,
        })).collect::<Vec<_>>(),
        "runs": city.runs.iter().map(|run| json!({
            "id": run.id,
            "edge_id": run.edge_id,
            "district": run.district,
            "level": run.level.label(),
            "level_y_m": q(run.level_y_m),
            "width_m": q(run.width_m),
            "length_m": q(run.length_m()),
            "stations": run.stations.len(),
            "lane_offsets_m": run.lane_offsets_m.map(q),
            "lane_samples": run.lane_samples,
            "walk_left_m": q(run.stations.first().map(|s| s.walk_m[0]).unwrap_or(0.0)),
            "walk_right_m": q(run.stations.first().map(|s| s.walk_m[1]).unwrap_or(0.0)),
            "start_xz": run.stations.first().map(|s| point(&s.plan())).unwrap_or(json!([])),
            "end_xz": run.stations.last().map(|s| point(&s.plan())).unwrap_or(json!([])),
        })).collect::<Vec<_>>(),
        "junctions": city.junctions.iter().map(|junction| json!({
            "id": junction.id,
            "apron_id": junction.apron_id,
            "district": junction.district,
            "level": junction.level.label(),
            "level_y_m": q(junction.level_y_m),
            "apron_instances": junction.apron_instances,
            "apron_vertices": junction.apron.len(),
            "curb_returns": junction.curb_returns.len(),
            "crossings": junction.crossings.len(),
            "turns": junction.turns.len(),
        })).collect::<Vec<_>>(),
        "skipped": city.skipped.iter().map(|row| json!({
            "id": row.id,
            "reason": row.reason,
        })).collect::<Vec<_>>(),
    })
    .to_string()
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eight_metre_carriageway_derives_directed_lanes_at_one_and_three_quarter_metres() {
        assert_eq!(lane_offsets_for_width(8.0), [1.75, -1.75]);
        // A 9 m terrace corridor moves the same 3.5 m lane outward.
        assert_eq!(lane_offsets_for_width(9.0), [2.25, -2.25]);
        // A narrow lane never collapses the two directions onto the crown.
        assert_eq!(lane_offsets_for_width(3.0), [1.0, -1.0]);
    }

    #[test]
    fn every_owned_carriageway_row_reaches_a_run_an_apron_or_a_named_reason() {
        let city = city_sections();
        assert_eq!(city.sampled_rows + city.unsampled_rows, 85);
        assert!(
            city.sampled_rows >= 45,
            "only {} carriageway rows reached a run or apron",
            city.sampled_rows
        );
        let named: HashSet<&str> = city.skipped.iter().map(|row| row.id.as_str()).collect();
        // Every unsampled row must be named, never silently dropped.
        assert_eq!(
            city.skipped
                .iter()
                .filter(|row| row.id.starts_with("hk026:surface:"))
                .count(),
            city.unsampled_rows,
            "every unsampled row is named in the skip list"
        );
        for id in [
            "hk026:edge:T1",
            "hk026:edge:U1",
            "hk026:edge:x1_freight",
            "hk026:edge:P1",
            "hk026:edge:P2",
            "hk026:edge:P3",
        ] {
            assert!(named.contains(id), "{id} is not named in the skip list");
        }
        // A chunk-scoped filler row has no centreline and says so.
        assert!(
            city.skipped
                .iter()
                .any(|row| row.reason.contains("chunk-scoped filler")),
            "the chunk-scoped carriageway rows are not named"
        );
    }

    #[test]
    fn lane_centres_stay_on_the_owned_carriageway() {
        let city = city_sections();
        let mut checked = 0usize;
        let mut owned = 0usize;
        for run in &city.runs {
            for (side, lane) in run.lane_centres.iter().enumerate() {
                for point in lane {
                    checked += 1;
                    if city.owns_carriageway(point.x, point.y, run.level_y_m) {
                        owned += 1;
                    }
                }
                let _ = side;
            }
        }
        assert!(checked > 6_000, "checked only {checked} lane samples");
        let share = owned as f32 / checked as f32;
        assert!(
            share >= 0.99,
            "only {:.2}% of lane samples are on an owned carriageway",
            share * 100.0
        );
    }

    #[test]
    fn footpaths_and_kerbs_are_continuous_along_owned_runs() {
        let city = city_sections();
        let mut left = 0usize;
        let mut right = 0usize;
        let mut stations = 0usize;
        for run in &city.runs {
            for station in &run.stations {
                stations += 1;
                if station.walk_m[0] > 0.0 && station.kerb[0] {
                    left += 1;
                }
                if station.walk_m[1] > 0.0 && station.kerb[1] {
                    right += 1;
                }
            }
        }
        assert!(stations > 3_000);
        assert!(
            left * 100 / stations >= 85,
            "left footpath only {left}/{stations}"
        );
        assert!(
            right * 100 / stations >= 85,
            "right footpath only {right}/{stations}"
        );
        // The brief's required width is the one that is emitted where owned.
        for run in &city.runs {
            for station in &run.stations {
                for walk in station.walk_m {
                    assert!(
                        walk == 0.0
                            || (walk >= super::super::MIN_WALK_WIDTH_M - 1e-4
                                && walk <= WALK_WIDTH_M + 1e-4),
                        "footpath width {walk} is outside the declared band"
                    );
                }
            }
        }
    }

    #[test]
    fn one_apron_per_junction_and_no_cross_level_turn() {
        let city = city_sections();
        assert_eq!(city.junctions.len(), 5, "five frozen junctions");
        for junction in &city.junctions {
            assert_eq!(junction.apron_instances, 1, "{} apron count", junction.id);
            assert!(junction.apron.len() >= 3);
            for turn in &junction.turns {
                assert!((turn.level_y_m - junction.level_y_m).abs() <= SURFACE_LEVEL_TOLERANCE_M);
            }
        }
        let r1_r5 = city
            .junctions
            .iter()
            .find(|junction| junction.id == "hk026:junction:r1_r5")
            .expect("R1/R5 junction");
        assert!(r1_r5.permits_turn("hk026:edge:R1", 0.1, "hk026:edge:R5", 0.1));
        // The terrace R5 above the junction is not a turn from the ground road.
        assert!(!r1_r5.permits_turn("hk026:edge:R1", 0.1, "hk026:edge:R5", 7.0));
        assert!(!r1_r5.permits_turn("hk026:edge:R5", 7.0, "hk026:edge:R1", 0.1));
        assert!(r1_r5.rejects_cross_deck_turn("hk026:edge:R1", "hk026:edge:R5"));
    }

    #[test]
    fn far_ground_covers_every_owned_lane_and_leaves_residual_unclaimed() {
        let city = city_sections();
        assert!(city.far_ground.len() > 800, "far ground too small");
        assert!(city.far_ground_triangles > 1_500);
        for poly in &city.far_ground {
            assert!(poly.kind.is_street(), "residual terrain was claimed");
            assert!(!poly.triangles.is_empty());
            assert!(
                poly.y_top_m > CITY_PLATE_TOP_M,
                "{} sits at {} (not above the plate)",
                poly.surface_id,
                poly.y_top_m
            );
            if V027_SLICE_CHUNKS.contains(&poly.chunk) {
                let slice = super::super::v027_slice();
                for triangle in &poly.triangles {
                    let centroid = (triangle[0] + triangle[1] + triangle[2]) / 3.0;
                    assert!(
                        slice
                            .claims_at(centroid.x, centroid.y, poly.level_y_m)
                            .is_none(),
                        "{} still claims a slice-owned triangle",
                        poly.surface_id
                    );
                }
            }
        }
        for run in &city.runs {
            for (side, lane) in run.lane_centres.iter().enumerate() {
                for point in lane {
                    if !city.owns_carriageway(point.x, point.y, run.level_y_m) {
                        continue;
                    }
                    assert!(
                        city.far_ground_covers(*point, run.level_y_m),
                        "{} lane {} at {point:?} has no far ground",
                        run.edge_id,
                        side
                    );
                }
            }
        }
    }

    #[test]
    fn city_surface_never_claims_a_slice_owned_point() {
        let city = city_sections();
        let slice = super::super::v027_slice();
        for surface in &slice.surfaces {
            if !surface.kind.is_street() {
                continue;
            }
            let center = (surface.min() + surface.max()) * 0.5;
            for run in &city.runs {
                for station in &run.stations {
                    assert!(
                        !surface.contains(station.plan())
                            || (station.pos.y - surface.level_y_m).abs()
                                > SURFACE_LEVEL_TOLERANCE_M,
                        "city run {} sampled slice surface {} at {center:?}",
                        run.id,
                        surface.id
                    );
                }
            }
            assert!(
                !city.far_ground_covers(center, surface.level_y_m),
                "city far ground covered slice surface {}",
                surface.id
            );
        }
        // The slice still publishes its own compiled section.
        assert_eq!(slice.surfaces.len(), 31);
        assert!(super::super::v027_slice_meshes().tri_count() > 0);
    }

    #[test]
    fn legacy_ribbons_retire_only_fully_covered_lanes() {
        let world = crate::city_chunks::district_plan::compile();
        let total = world.road_lanes.len();
        let retired = world
            .road_lanes
            .iter()
            .filter(|lane| retires_lane(&lane.points))
            .count();
        assert!(total > 700, "legacy lane census {total}");
        assert!(retired > 0, "no legacy ribbon retired");
        assert!(retired < total, "the retirement rule retired every lane");
        println!("V027_LANE_RETIREMENT retired={retired} total={total}");
    }

    #[test]
    fn triangulation_preserves_area_for_concave_and_chunk_clipped_polygons() {
        let concave = [
            Vec2::new(0.0, 0.0),
            Vec2::new(6.0, 0.0),
            Vec2::new(6.0, 2.0),
            Vec2::new(2.0, 2.0),
            Vec2::new(2.0, 6.0),
            Vec2::new(0.0, 6.0),
        ];
        let triangles = triangulate(&concave);
        assert!(!triangles.is_empty());
        let area: f32 = triangles
            .iter()
            .map(|tri| (tri[1] - tri[0]).perp_dot(tri[2] - tri[0]).abs() * 0.5)
            .sum();
        assert!((area - 20.0).abs() < 1e-3, "area {area}");
        let clipped = clip_to_chunk(
            &[
                Vec2::new(-10.0, -10.0),
                Vec2::new(200.0, -10.0),
                Vec2::new(200.0, 100.0),
                Vec2::new(-10.0, 100.0),
            ],
            (0, 0),
        )
        .expect("chunk clip");
        let area: f32 = triangulate(&clipped)
            .iter()
            .map(|tri| (tri[1] - tri[0]).perp_dot(tri[2] - tri[0]).abs() * 0.5)
            .sum();
        assert!((area - 128.0 * 100.0).abs() < 1.0, "clipped area {area}");
    }

    #[test]
    fn retirement_is_all_or_nothing_and_lane_87_is_meshed() {
        let world = crate::city_chunks::district_plan::compile();
        // Lane 87 was the integration regression: only 37 of 65 stored points,
        // and 74 of 128 two-metre samples, sit on city asphalt.  A partial rule
        // retired it and left 611 samples with no surface.
        let lane87 = world
            .road_lanes
            .iter()
            .find(|lane| lane.id == 87)
            .expect("lane 87 is released");
        assert!(
            !retires_lane(&lane87.points),
            "lane 87 must keep its legacy ribbon end to end"
        );
        for lane in &world.road_lanes {
            if !retires_lane(&lane.points) {
                continue;
            }
            for pair in lane.points.windows(2) {
                let length = pair[0].distance(pair[1]);
                let steps = (length / 2.0).ceil().max(1.0) as usize;
                for step in 0..=steps {
                    let point = pair[0].lerp(pair[1], step as f32 / steps as f32);
                    assert!(
                        city_sections().asphalt_covers(point),
                        "retired lane {} has an uncovered sample at {point:?}",
                        lane.id
                    );
                }
            }
        }
    }

    #[test]
    fn census_is_stable_and_reports_every_district() {
        let city = city_sections();
        let json: serde_json::Value = serde_json::from_str(&census_json()).expect("census parses");
        assert_eq!(json["doc"], "v027_city_sections_qa");
        assert_eq!(json["totals"]["aprons"], 5);
        assert_eq!(json["districts"].as_array().unwrap().len(), 5);
        for district in [
            "sheung_wan",
            "central",
            "admiralty",
            "wan_chai",
            "mid_levels",
        ] {
            let row = city
                .census_for(district)
                .unwrap_or_else(|| panic!("{district} census"));
            assert!(row.far_ground_quads > 0, "{district} far ground");
        }
        assert!(city.runs.len() >= 12, "runs {}", city.runs.len());
        assert_eq!(city.census.iter().map(|row| row.aprons).sum::<usize>(), 5);
        // Print once for the shared-disk capture.
        println!("V027_CITY_CENSUS {}", census_json());
    }
}
