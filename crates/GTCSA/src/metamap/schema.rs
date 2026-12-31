//! Serializable city metamap document (`assets/maps/hk_downtown/metamap.json`).
//!
//! The document is the single authoring source for city geography: 128 m
//! streaming chunks, the district/road-class taxonomy, the drivable lane graph
//! with same-direction adjacent-lane links, signalised intersections with a
//! deterministic green/amber/red cycle, and the parked-vehicle spawn anchors the
//! drivable-vehicle workstream fills.
//!
//! Workstream C1 owns the final `assets/maps/hk_downtown/metamap.json` city
//! geography. This module ships the **schema** plus the embedded Central
//! hero-block fixture ([`central_v022_fixture`]) that the v0.2.2 network was
//! migrated onto, so the city document can grow without moving a single lane
//! under the existing lane / police / GTA tests.
//!
//! An extra per-lane `lane_kind` / `two_way` / `stop_label` triple is carried
//! alongside the gameplay fields: those three are what the `LaneSource`
//! contract in [`crate::lane_graph`] needs to rebuild the v0.2.2 road graph
//! byte-for-byte, and dropping them would silently change traffic rules.

use std::path::Path;
use std::sync::OnceLock;

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Version of the document this build understands. Bumped on breaking changes;
/// C1 authors must keep it in lockstep.
pub const CITY_SCHEMA_VERSION: u32 = 3;
/// Streaming chunk edge length in metres (`10 × 6` chunks = 1,280 m × 768 m).
pub const CHUNK_SIZE_M: f32 = 128.0;
/// Spatial index cell edge length in metres (workstream B invariant).
pub const SPATIAL_CELL_SIZE_M: f32 = 16.0;
/// Where C1 publishes the final city document, relative to the repository root.
pub const CITY_ASSET_PATH: &str = "assets/maps/hk_downtown/metamap.json";
/// Amber window at the end of every green phase, in seconds.
pub const SIGNAL_AMBER_SECS: f32 = 3.0;

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// Why a metamap document could not be read or trusted.
#[derive(Debug)]
pub enum MetaMapError {
    Io(std::io::Error),
    Json(serde_json::Error),
    Schema(String),
}

impl std::fmt::Display for MetaMapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "metamap io error: {error}"),
            Self::Json(error) => write!(f, "metamap json error: {error}"),
            Self::Schema(message) => write!(f, "metamap schema error: {message}"),
        }
    }
}

impl std::error::Error for MetaMapError {}

impl From<std::io::Error> for MetaMapError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for MetaMapError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

fn schema_error<T>(message: impl Into<String>) -> Result<T, MetaMapError> {
    Err(MetaMapError::Schema(message.into()))
}

// ---------------------------------------------------------------------------
// Geography
// ---------------------------------------------------------------------------

/// `128 m` streaming chunk address. `cx` runs east, `cz` runs inland (uphill).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct ChunkCoord {
    pub cx: i16,
    pub cz: i16,
}

impl ChunkCoord {
    pub const fn new(cx: i16, cz: i16) -> Self {
        Self { cx, cz }
    }

    /// Chunk containing a world position. Floor based, so negative coordinates
    /// (Sheung Wan / the west harbour front) stay in the chunk they overlap.
    pub fn from_position(pos: Vec3) -> Self {
        Self {
            cx: (pos.x / CHUNK_SIZE_M).floor() as i16,
            cz: (pos.z / CHUNK_SIZE_M).floor() as i16,
        }
    }

    /// South-west (minimum x/z) corner of the chunk.
    pub fn origin(self) -> Vec3 {
        Vec3::new(
            self.cx as f32 * CHUNK_SIZE_M,
            0.0,
            self.cz as f32 * CHUNK_SIZE_M,
        )
    }

    /// Centre of the chunk in the XZ plane.
    pub fn center(self) -> Vec3 {
        self.origin() + Vec3::new(CHUNK_SIZE_M * 0.5, 0.0, CHUNK_SIZE_M * 0.5)
    }
}

/// North-shore district a chunk belongs to.
///
/// v0.2.9: the closed eight-variant enum could not describe the walled-city
/// expansion (nine Chongqing districts, five of them unknown to Hong Kong), so a
/// district id is now an interned snake_case wire id resolved through
/// [`DISTRICT_CATALOGUE`]. The shipped constants (`DistrictId::Central`, …) keep
/// every existing call site source-compatible, and a data document can add a
/// district without a code change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DistrictId(&'static str);

/// City a district belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DistrictCity {
    HongKong,
    Chongqing,
}

/// One catalogue row: the label and city a wire id carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DistrictStyle {
    pub id: DistrictId,
    pub label: &'static str,
    pub label_zh: &'static str,
    pub city: DistrictCity,
}

/// Every district the shipped documents name. A document may still carry an id
/// outside this table: [`DistrictId::from_wire`] validates its shape, not its
/// membership, and unknown ids render with a neutral tint.
pub const DISTRICT_CATALOGUE: &[DistrictStyle] = &[
    DistrictStyle {
        id: DistrictId::SheungWan,
        label: "Sheung Wan",
        label_zh: "上環",
        city: DistrictCity::HongKong,
    },
    DistrictStyle {
        id: DistrictId::Central,
        label: "Central",
        label_zh: "中環",
        city: DistrictCity::HongKong,
    },
    DistrictStyle {
        id: DistrictId::Admiralty,
        label: "Admiralty",
        label_zh: "金鐘",
        city: DistrictCity::HongKong,
    },
    DistrictStyle {
        id: DistrictId::WanChai,
        label: "Wan Chai",
        label_zh: "灣仔",
        city: DistrictCity::HongKong,
    },
    DistrictStyle {
        id: DistrictId::MidLevels,
        label: "Mid-Levels",
        label_zh: "半山",
        city: DistrictCity::HongKong,
    },
    DistrictStyle {
        id: DistrictId::Jiefangbei,
        label: "Jiefangbei",
        label_zh: "解放碑",
        city: DistrictCity::Chongqing,
    },
    DistrictStyle {
        id: DistrictId::Hongyadong,
        label: "Hongyadong",
        label_zh: "洪崖洞",
        city: DistrictCity::Chongqing,
    },
    DistrictStyle {
        id: DistrictId::JialingRiverside,
        label: "Jialing Riverside",
        label_zh: "嘉陵江滨江",
        city: DistrictCity::Chongqing,
    },
    DistrictStyle {
        id: DistrictId::Chaotianmen,
        label: "Chaotianmen",
        label_zh: "朝天门",
        city: DistrictCity::Chongqing,
    },
    DistrictStyle {
        id: DistrictId::Dongshuimen,
        label: "Dongshuimen",
        label_zh: "东水门",
        city: DistrictCity::Chongqing,
    },
    DistrictStyle {
        id: DistrictId::Taipingmen,
        label: "Taipingmen",
        label_zh: "太平门",
        city: DistrictCity::Chongqing,
    },
    DistrictStyle {
        id: DistrictId::Nanjimen,
        label: "Nanjimen",
        label_zh: "南纪门",
        city: DistrictCity::Chongqing,
    },
    DistrictStyle {
        id: DistrictId::Jiaochangkou,
        label: "Jiaochangkou",
        label_zh: "较场口",
        city: DistrictCity::Chongqing,
    },
    DistrictStyle {
        id: DistrictId::Tongyuanmen,
        label: "Tongyuanmen",
        label_zh: "通远门",
        city: DistrictCity::Chongqing,
    },
];

#[allow(non_upper_case_globals)]
impl DistrictId {
    pub const SheungWan: Self = Self("sheung_wan");
    pub const Central: Self = Self("central");
    pub const Admiralty: Self = Self("admiralty");
    pub const WanChai: Self = Self("wan_chai");
    pub const MidLevels: Self = Self("mid_levels");
    /// Chongqing hero slice: Jiefangbei ridge retail core.
    pub const Jiefangbei: Self = Self("jiefangbei");
    /// Chongqing hero slice: Hongyadong cliff stack.
    pub const Hongyadong: Self = Self("hongyadong");
    /// Chongqing hero slice: Jialing riverside (Jiabin Road) at river level.
    pub const JialingRiverside: Self = Self("jialing_riverside");
    /// Walled-city expansion: east tip at the confluence.
    pub const Chaotianmen: Self = Self("chaotianmen");
    /// Walled-city expansion: east wall, 东水门.
    pub const Dongshuimen: Self = Self("dongshuimen");
    /// Walled-city expansion: south-east Yangtze wall, 太平门.
    pub const Taipingmen: Self = Self("taipingmen");
    /// Walled-city expansion: south-west Yangtze wall, 南纪门.
    pub const Nanjimen: Self = Self("nanjimen");
    /// Walled-city expansion: 较场口 ridge.
    pub const Jiaochangkou: Self = Self("jiaochangkou");
    /// Walled-city expansion: west closure, 通远门.
    pub const Tongyuanmen: Self = Self("tongyuanmen");

    /// Snake_case wire id (`sheung_wan`, `central`, …).
    pub const fn wire_id(self) -> &'static str {
        self.0
    }

    /// Catalogue row for this id, when the id is one of the shipped districts.
    pub fn style(self) -> Option<&'static DistrictStyle> {
        DISTRICT_CATALOGUE.iter().find(|style| style.id == self)
    }

    /// Human label (`Sheung Wan`, …); an unlisted id reads as `District`.
    pub fn label(self) -> &'static str {
        self.style().map_or("District", |style| style.label)
    }

    /// Parses the snake_case wire id (`sheung_wan`, `central`, …). Any
    /// well-formed id is accepted and interned; membership is not required, so a
    /// new district only needs its document rows, not a code change.
    pub fn from_wire(value: &str) -> Option<Self> {
        if !is_wire_id(value) {
            return None;
        }
        Some(Self(intern_district(value)?))
    }

    /// True for the Chongqing districts (both shipped slice and walled city).
    pub fn is_chongqing(self) -> bool {
        self.style()
            .is_some_and(|style| style.city == DistrictCity::Chongqing)
    }
}

/// A wire id is a lowercase snake_case identifier no longer than 48 bytes.
fn is_wire_id(value: &str) -> bool {
    let bytes = value.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 48
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_')
}

/// Interns an unknown but well-formed district id for the process lifetime.
/// Catalogue ids are returned without touching the lock; the table is capped so
/// a hostile document cannot leak memory one district at a time.
fn intern_district(value: &str) -> Option<&'static str> {
    const MAX_INTERNED: usize = 256;
    static INTERNED: OnceLock<std::sync::Mutex<std::collections::HashSet<&'static str>>> =
        OnceLock::new();
    if let Some(style) = DISTRICT_CATALOGUE.iter().find(|style| style.id.0 == value) {
        return Some(style.id.0);
    }
    let mut interned = INTERNED
        .get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(existing) = interned.get(value) {
        return Some(existing);
    }
    if interned.len() >= MAX_INTERNED {
        return None;
    }
    let leaked: &'static str = Box::leak(value.to_string().into_boxed_str());
    interned.insert(leaked);
    Some(leaked)
}

impl Serialize for DistrictId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0)
    }
}

impl<'de> Deserialize<'de> for DistrictId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        DistrictId::from_wire(&value)
            .ok_or_else(|| serde::de::Error::custom(format!("'{value}' is not a district wire id")))
    }
}

/// Road taxonomy; drives speed, lane counts and the traffic mix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoadClass {
    /// Connaught Road / Harcourt Road waterfront (3+3, 70 km/h).
    WaterfrontHighway,
    /// Des Voeux Road / Hennessy Road (2+2 with a shared tramway, 50 km/h).
    TramArterial,
    /// Queen's Road / Queensway (2+2, 45 km/h).
    UrbanMain,
    /// Pedder Street / Wyndham Street / Johnston Road (35 km/h).
    SideStreet,
    /// Pottinger Street / Ladder Street — steps and walking-speed lanes.
    SteepAlley,
    /// Canal Road / Rumsey Street flyover ramps (grade separated, `y > 6.5 m`).
    ElevatedFlyover,
}

impl RoadClass {
    pub const fn label(self) -> &'static str {
        match self {
            Self::WaterfrontHighway => "waterfront_highway",
            Self::TramArterial => "tram_arterial",
            Self::UrbanMain => "urban_main",
            Self::SideStreet => "side_street",
            Self::SteepAlley => "steep_alley",
            Self::ElevatedFlyover => "elevated_flyover",
        }
    }

    /// Parses the snake_case wire id (`side_street`, …).
    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "waterfront_highway" => Some(Self::WaterfrontHighway),
            "tram_arterial" => Some(Self::TramArterial),
            "urban_main" => Some(Self::UrbanMain),
            "side_street" => Some(Self::SideStreet),
            "steep_alley" => Some(Self::SteepAlley),
            "elevated_flyover" => Some(Self::ElevatedFlyover),
            _ => None,
        }
    }

    /// Posted limit in m/s, used when a lane does not override it.
    pub const fn default_speed_mps(self) -> f32 {
        match self {
            Self::WaterfrontHighway => 19.4,
            Self::TramArterial => 13.9,
            Self::UrbanMain => 12.5,
            Self::SideStreet => 9.7,
            Self::SteepAlley => 4.2,
            Self::ElevatedFlyover => 16.7,
        }
    }

    /// Lanes per direction this class is built with (traffic-mix authoring hint).
    pub const fn lanes_per_direction(self) -> u8 {
        match self {
            Self::WaterfrontHighway => 3,
            Self::TramArterial | Self::UrbanMain | Self::ElevatedFlyover => 2,
            Self::SideStreet => 1,
            Self::SteepAlley => 1,
        }
    }

    /// True when the roadway is not at street level (bridge / flyover ramp).
    pub const fn is_grade_separated(self) -> bool {
        matches!(self, Self::ElevatedFlyover)
    }
}

/// Driving-layer lane tag. This mirrors the v0.2.2 `LaneKind` so the lane graph
/// can rebuild its junction / tramway / service rules from the document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LaneKindTag {
    /// Mixed-traffic carriageway.
    #[default]
    Road,
    /// Shared tramway track (same tarmac as the adjacent road lane).
    Tram,
    /// Low-speed service access (loading bays, LKF approach).
    Service,
    /// Short connector inside a junction box.
    Junction,
}

impl LaneKindTag {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Road => "road",
            Self::Tram => "tram",
            Self::Service => "service",
            Self::Junction => "junction",
        }
    }
}

/// A lane centre / stop position in world space.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MetaRoadNode {
    pub id: u32,
    /// Stable authored name (`dv_e_depot`, `lkf_mtr`, …) used by diagnostics,
    /// stop labels and the v0.2.2 lane instrumentation.
    pub name: String,
    /// Exact world position, including elevation / bridge height.
    pub pos: [f32; 3],
    /// Intersection this node sits in, when it is part of one.
    #[serde(default)]
    pub junction_id: Option<u32>,
    /// Lane width at this node in metres.
    #[serde(default = "default_lane_width")]
    pub width_m: f32,
    /// See [`LaneKindTag`].
    #[serde(default)]
    pub lane_kind: LaneKindTag,
    /// Authored stop served here (cash-route beat, fixer venue, MTR exit).
    #[serde(default)]
    pub stop: Option<String>,
}

const fn default_lane_width() -> f32 {
    4.0
}

impl MetaRoadNode {
    pub fn position(&self) -> Vec3 {
        Vec3::from(self.pos)
    }
}

/// One directed drivable lane segment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MetaLaneSegment {
    pub id: u32,
    /// Street name, e.g. `Des Voeux Road Central`, `Hennessy Road`.
    pub street_name: String,
    pub district: DistrictId,
    pub class: RoadClass,
    pub from_node: u32,
    pub to_node: u32,
    /// Same-direction lane to the left, used for overtaking.
    #[serde(default)]
    pub left_adjacent_lane: Option<u32>,
    /// Same-direction lane to the right, used for overtaking.
    #[serde(default)]
    pub right_adjacent_lane: Option<u32>,
    pub width_m: f32,
    pub speed_limit_mps: f32,
    /// Shared tramway track rather than a general traffic lane.
    #[serde(default)]
    pub is_tram_track: bool,
    /// Piecewise-linear centreline when it is not a straight node-to-node run.
    #[serde(default)]
    pub control_points: Vec<[f32; 3]>,
    /// Driving-layer tag (see [`LaneKindTag`]).
    #[serde(default)]
    pub lane_kind: LaneKindTag,
    /// The authored connector may be driven in both directions.
    #[serde(default)]
    pub two_way: bool,
    /// Stop label this lane delivers (matches [`MetaRoadNode::stop`]).
    #[serde(default)]
    pub stop_label: Option<String>,
    /// Total carriageway lanes this segment belongs to, both directions
    /// counted (OSM `lanes`). Absent in the HK document, which predates the
    /// field; defaults to one lane so HK traffic behaviour is unchanged.
    #[serde(default = "default_lanes_total")]
    pub lanes_total: u8,
    /// The segment runs on a bridge deck (elevated above the ground mesh).
    #[serde(default)]
    pub bridge: bool,
    /// The segment runs inside a tunnel (enclosed, no sky access).
    #[serde(default)]
    pub tunnel: bool,
}

const fn default_lanes_total() -> u8 {
    1
}

impl MetaLaneSegment {
    pub fn is_adjacent_to(&self, other: u32) -> bool {
        self.left_adjacent_lane == Some(other) || self.right_adjacent_lane == Some(other)
    }
}

/// Signalised (or uncontrolled) junction.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MetaIntersection {
    pub id: u32,
    #[serde(default)]
    pub name: String,
    pub center: [f32; 3],
    pub radius_m: f32,
    #[serde(default)]
    pub incoming_lanes: Vec<u32>,
    #[serde(default)]
    pub outgoing_lanes: Vec<u32>,
    #[serde(default)]
    pub has_traffic_light: bool,
    /// Full green + green + amber cycle. `56.0` = 28 s per axis.
    #[serde(default)]
    pub cycle_secs: f32,
    /// Phase offset so neighbouring junctions do not flash in lockstep.
    #[serde(default)]
    pub signal_offset_secs: f32,
}

/// Light state for one lane at one instant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalPhase {
    Green,
    Amber,
    Red,
    /// No light at this junction (give-way / unsignalised apron).
    Uncontrolled,
}

impl SignalPhase {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Green => "green",
            Self::Amber => "amber",
            Self::Red => "red",
            Self::Uncontrolled => "uncontrolled",
        }
    }

    /// 0.0 = drive through, 1.0 = must stop.
    pub const fn stop_weight(self) -> f32 {
        match self {
            Self::Green => 0.0,
            Self::Amber => 0.35,
            Self::Red => 1.0,
            Self::Uncontrolled => 0.0,
        }
    }
}

/// Axes are derived from the lane heading: 0 = east-west, 1 = north-south.
pub fn signal_axis(direction: Vec3) -> u8 {
    if direction.x.abs() >= direction.z.abs() {
        0
    } else {
        1
    }
}

impl MetaIntersection {
    pub fn center_pos(&self) -> Vec3 {
        Vec3::from(self.center)
    }

    pub fn serves(&self, lane: u32) -> bool {
        self.incoming_lanes.contains(&lane) || self.outgoing_lanes.contains(&lane)
    }

    /// Green / amber / red for `lane` at `now_secs`. `direction` is the lane's
    /// travel direction, which decides the axis group.
    pub fn phase_for_lane(&self, lane: u32, direction: Vec3, now_secs: f32) -> SignalPhase {
        if !self.has_traffic_light || self.cycle_secs <= 0.0 || !self.serves(lane) {
            return SignalPhase::Uncontrolled;
        }
        let cycle = self.cycle_secs;
        let half = cycle * 0.5;
        let offset = if signal_axis(direction) == 0 {
            0.0
        } else {
            half
        };
        let axis_time = (now_secs + self.signal_offset_secs + offset).rem_euclid(cycle);
        if axis_time < half - SIGNAL_AMBER_SECS {
            SignalPhase::Green
        } else if axis_time < half {
            SignalPhase::Amber
        } else {
            SignalPhase::Red
        }
    }

    /// Seconds until the current phase ends (diagnostics / HUD countdowns).
    pub fn time_to_change(&self, lane: u32, direction: Vec3, now_secs: f32) -> f32 {
        if !self.has_traffic_light || self.cycle_secs <= 0.0 || !self.serves(lane) {
            return f32::INFINITY;
        }
        let cycle = self.cycle_secs;
        let half = cycle * 0.5;
        let offset = if signal_axis(direction) == 0 {
            0.0
        } else {
            half
        };
        let axis_time = (now_secs + self.signal_offset_secs + offset).rem_euclid(cycle);
        if axis_time < half {
            half - axis_time
        } else {
            cycle - axis_time
        }
    }
}

/// Kerbside parked-vehicle anchor owned by the drivable-vehicle workstream.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParkedVehicleSpawn {
    /// Stable slot identity assigned once by the metamap compiler. Editor
    /// overrides target this ID, so it must not be derived from the position or
    /// the array index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot_id: Option<String>,
    pub pos: [f32; 3],
    pub yaw_rad: f32,
    /// Archetype ids from `assets/vehicles/*` (`hk_taxi`, `cyber_coupe`, …).
    #[serde(default)]
    pub allowed_archetypes: Vec<String>,
}

impl ParkedVehicleSpawn {
    pub fn position(&self) -> Vec3 {
        Vec3::from(self.pos)
    }

    pub fn forward(&self) -> Vec3 {
        Vec3::new(self.yaw_rad.sin(), 0.0, self.yaw_rad.cos())
    }
}

/// One streaming chunk and what it contains.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MetaChunk {
    pub coord: ChunkCoord,
    pub district: DistrictId,
    /// Lanes authored in this chunk (population bookkeeping for C1 streaming).
    #[serde(default)]
    pub lane_count: u32,
    /// Building parcels C1 bakes into this chunk.
    #[serde(default)]
    pub building_lots: u32,
}

impl MetaChunk {
    /// True when the shipped document authors no lane inside this chunk.
    ///
    /// The four lane-free Mid-Levels terrace chunks are the only ones allowed
    /// to answer `true`; the pilot block has to give each one a street or a
    /// documented open-space reason before it can claim coverage.
    pub const fn is_lane_free(&self) -> bool {
        self.lane_count == 0
    }
}

/// The whole document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CityMetaMap {
    pub schema_version: u32,
    #[serde(default = "default_chunk_size")]
    pub chunk_size_m: f32,
    #[serde(default)]
    pub chunks: Vec<MetaChunk>,
    #[serde(default)]
    pub nodes: Vec<MetaRoadNode>,
    #[serde(default)]
    pub lanes: Vec<MetaLaneSegment>,
    #[serde(default)]
    pub intersections: Vec<MetaIntersection>,
    #[serde(default)]
    pub parked_vehicles: Vec<ParkedVehicleSpawn>,
}

const fn default_chunk_size() -> f32 {
    CHUNK_SIZE_M
}

/// Document census, printed at load and asserted by tests.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MetaMapStats {
    pub schema_version: u32,
    pub chunks: usize,
    pub nodes: usize,
    pub lanes: usize,
    pub intersections: usize,
    pub parked_vehicles: usize,
    pub lane_length_m: f32,
}

impl CityMetaMap {
    /// Parses and validates a document.
    pub fn from_json_str(text: &str) -> Result<Self, MetaMapError> {
        let map: Self = serde_json::from_str(text)?;
        map.validate()?;
        Ok(map)
    }

    /// Reads and validates a document from disk.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, MetaMapError> {
        let text = std::fs::read_to_string(path)?;
        Self::from_json_str(&text)
    }

    /// Serialises the document (fixtures / tooling round-trip).
    pub fn to_json_string(&self) -> Result<String, MetaMapError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Structural validation. Catches every authoring mistake that would
    /// otherwise surface as a silent missing lane at runtime.
    pub fn validate(&self) -> Result<(), MetaMapError> {
        if self.schema_version != CITY_SCHEMA_VERSION {
            return schema_error(format!(
                "schema_version {} is not supported (expected {CITY_SCHEMA_VERSION})",
                self.schema_version
            ));
        }
        if (self.chunk_size_m - CHUNK_SIZE_M).abs() > 0.001 {
            return schema_error(format!(
                "chunk_size_m {} does not match the {CHUNK_SIZE_M} m streaming contract",
                self.chunk_size_m
            ));
        }
        if self.nodes.is_empty() {
            return schema_error("document has no road nodes");
        }
        if self.lanes.is_empty() {
            return schema_error("document has no lanes");
        }
        // v0.2.9: ids are stable keys, not dense array slots. A 183-chunk city
        // with its own namespace may start at any id and skip numbers, so
        // membership is checked against a set and every reference resolves by
        // id. The shipped documents keep their dense 0..N ids, which remain
        // valid inputs.
        let mut node_ids = std::collections::HashSet::with_capacity(self.nodes.len());
        let mut node_seen = std::collections::HashSet::with_capacity(self.nodes.len());
        for node in &self.nodes {
            if !node_seen.insert(node.id) {
                return schema_error(format!("duplicate node id {}", node.id));
            }
            node_ids.insert(node.id);
            if node.name.is_empty() {
                return schema_error(format!("node {} has no name", node.id));
            }
            if !node.pos.iter().all(|value| value.is_finite()) {
                return schema_error(format!("node {} has a non-finite position", node.id));
            }
            if node.width_m <= 0.0 {
                return schema_error(format!("node {} has no lane width", node.id));
            }
        }
        let mut lane_ids = std::collections::HashSet::with_capacity(self.lanes.len());
        let mut lane_seen = std::collections::HashSet::with_capacity(self.lanes.len());
        for lane in &self.lanes {
            if !lane_seen.insert(lane.id) {
                return schema_error(format!("duplicate lane id {}", lane.id));
            }
            lane_ids.insert(lane.id);
            if !node_ids.contains(&lane.from_node) {
                return schema_error(format!(
                    "lane {} from_node references unknown node {}",
                    lane.id, lane.from_node
                ));
            }
            if !node_ids.contains(&lane.to_node) {
                return schema_error(format!(
                    "lane {} to_node references unknown node {}",
                    lane.id, lane.to_node
                ));
            }
            if lane.from_node == lane.to_node {
                return schema_error(format!("lane {} starts and ends on one node", lane.id));
            }
            if lane.width_m <= 0.0 {
                return schema_error(format!("lane {} has no width", lane.id));
            }
            if !(0.5..=70.0).contains(&lane.speed_limit_mps) {
                return schema_error(format!(
                    "lane {} has an implausible speed limit {} m/s",
                    lane.id, lane.speed_limit_mps
                ));
            }
            if lane.control_points.len() == 1 {
                return schema_error(format!("lane {} has a one-point centreline", lane.id));
            }
        }
        for lane in &self.lanes {
            for adjacent in [lane.left_adjacent_lane, lane.right_adjacent_lane]
                .into_iter()
                .flatten()
            {
                if adjacent == lane.id {
                    return schema_error(format!("lane {} is its own neighbour", lane.id));
                }
                if !lane_ids.contains(&adjacent) {
                    return schema_error(format!(
                        "lane {} references unknown adjacent lane {adjacent}",
                        lane.id
                    ));
                }
                let Some(other) = self.lane(adjacent) else {
                    return schema_error(format!(
                        "lane {} references unknown adjacent lane {adjacent}",
                        lane.id
                    ));
                };
                if other.from_node == lane.from_node && other.to_node == lane.to_node {
                    return schema_error(format!(
                        "lane {} treats its parallel twin {adjacent} as an adjacent lane",
                        lane.id
                    ));
                }
            }
        }
        for intersection in &self.intersections {
            for lane in intersection
                .incoming_lanes
                .iter()
                .chain(intersection.outgoing_lanes.iter())
            {
                if !lane_ids.contains(lane) {
                    return schema_error(format!(
                        "intersection {} references unknown lane {lane}",
                        intersection.id
                    ));
                }
            }
            if intersection.has_traffic_light && intersection.cycle_secs <= 0.0 {
                return schema_error(format!(
                    "signalised intersection {} has no cycle length",
                    intersection.id
                ));
            }
            if intersection.radius_m <= 0.0 {
                return schema_error(format!("intersection {} has no radius", intersection.id));
            }
        }
        for chunk in &self.chunks {
            if self
                .chunks
                .iter()
                .filter(|other| other.coord == chunk.coord)
                .count()
                > 1
            {
                return schema_error(format!(
                    "duplicate chunk ({}, {})",
                    chunk.coord.cx, chunk.coord.cz
                ));
            }
        }
        for spawn in &self.parked_vehicles {
            if !spawn.pos.iter().all(|value| value.is_finite()) {
                return schema_error("parked-vehicle spawn has a non-finite position");
            }
        }
        Ok(())
    }

    /// Node by id. Dense documents hit the array slot; a sparse id falls back
    /// to a scan, so a document with its own id namespace still resolves.
    pub fn node(&self, id: u32) -> Option<&MetaRoadNode> {
        self.nodes
            .get(id as usize)
            .filter(|node| node.id == id)
            .or_else(|| self.nodes.iter().find(|node| node.id == id))
    }

    pub fn lane(&self, id: u32) -> Option<&MetaLaneSegment> {
        self.lanes
            .get(id as usize)
            .filter(|lane| lane.id == id)
            .or_else(|| self.lanes.iter().find(|lane| lane.id == id))
    }

    pub fn node_index(&self, name: &str) -> Option<u32> {
        self.nodes
            .iter()
            .find(|node| node.name == name)
            .map(|node| node.id)
    }

    pub fn node_position(&self, id: u32) -> Option<Vec3> {
        self.node(id).map(MetaRoadNode::position)
    }

    pub fn lane_ends(&self, id: u32) -> Option<(Vec3, Vec3)> {
        let lane = self.lane(id)?;
        Some((
            self.node_position(lane.from_node)?,
            self.node_position(lane.to_node)?,
        ))
    }

    pub fn lane_direction(&self, id: u32) -> Option<Vec3> {
        let (a, b) = self.lane_ends(id)?;
        Some((b - a).normalize_or_zero())
    }

    pub fn lane_length(&self, id: u32) -> Option<f32> {
        let (a, b) = self.lane_ends(id)?;
        Some(a.distance(b))
    }

    /// Centreline, using `control_points` when the lane is curved.
    pub fn lane_polyline(&self, id: u32) -> Vec<Vec3> {
        let Some(lane) = self.lane(id) else {
            return Vec::new();
        };
        if lane.control_points.len() >= 2 {
            lane.control_points
                .iter()
                .copied()
                .map(Vec3::from)
                .collect()
        } else {
            self.lane_ends(id)
                .map(|(a, b)| vec![a, b])
                .unwrap_or_default()
        }
    }

    pub fn incoming_lanes(&self, node: u32) -> impl Iterator<Item = &MetaLaneSegment> {
        self.lanes.iter().filter(move |lane| lane.to_node == node)
    }

    pub fn outgoing_lanes(&self, node: u32) -> impl Iterator<Item = &MetaLaneSegment> {
        self.lanes.iter().filter(move |lane| lane.from_node == node)
    }

    pub fn lane_between(&self, from: u32, to: u32) -> Option<u32> {
        self.lanes
            .iter()
            .find(|lane| lane.from_node == from && lane.to_node == to)
            .map(|lane| lane.id)
    }

    /// Lane carrying an authored stop label.
    pub fn stop_lane(&self, label: &str) -> Option<u32> {
        self.lanes
            .iter()
            .find(|lane| lane.stop_label.as_deref() == Some(label))
            .map(|lane| lane.id)
            .or_else(|| {
                self.nodes
                    .iter()
                    .find(|node| node.stop.as_deref() == Some(label))
                    .and_then(|node| {
                        self.lanes
                            .iter()
                            .find(|lane| lane.to_node == node.id)
                            .map(|lane| lane.id)
                    })
            })
    }

    pub fn chunk(&self, coord: ChunkCoord) -> Option<&MetaChunk> {
        self.chunks.iter().find(|chunk| chunk.coord == coord)
    }

    pub fn chunk_of(&self, pos: Vec3) -> Option<&MetaChunk> {
        self.chunk(ChunkCoord::from_position(pos))
    }

    /// Intersection that serves `lane`, if any.
    pub fn intersection_for_lane(&self, lane: u32) -> Option<&MetaIntersection> {
        self.intersections
            .iter()
            .find(|intersection| intersection.serves(lane))
    }

    pub fn stats(&self) -> MetaMapStats {
        MetaMapStats {
            schema_version: self.schema_version,
            chunks: self.chunks.len(),
            nodes: self.nodes.len(),
            lanes: self.lanes.len(),
            intersections: self.intersections.len(),
            parked_vehicles: self.parked_vehicles.len(),
            lane_length_m: self
                .lanes
                .iter()
                .filter_map(|lane| self.lane_length(lane.id))
                .sum(),
        }
    }

    /// One-line census for the boot log.
    pub fn summary(&self) -> String {
        let stats = self.stats();
        format!(
            "metamap v{} chunks={} nodes={} lanes={} length={:.0}m intersections={} parked={}",
            stats.schema_version,
            stats.chunks,
            stats.nodes,
            stats.lanes,
            stats.lane_length_m,
            stats.intersections,
            stats.parked_vehicles
        )
    }
}

// ---------------------------------------------------------------------------
// v0.2.6 W0 frozen city graph (`plan_v0217/spines.json`)
// ---------------------------------------------------------------------------

/// Committed W0 spine document the pilot block reads (never writes).
pub const PLAN_SPINES_PATH: &str = "assets/maps/hk_downtown/plan_v0217/spines.json";

const PLAN_SPINES_TEXT: &str =
    include_str!("../../../../assets/maps/hk_downtown/plan_v0217/spines.json");

/// One authored edge of the frozen W0 graph, in world metres.
#[derive(Clone, Debug, Deserialize)]
pub struct PlanSpineEdge {
    pub id: String,
    #[serde(default)]
    pub alignment: Option<String>,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub usage: String,
    #[serde(default)]
    pub level: String,
    #[serde(default)]
    pub surface: String,
    #[serde(default)]
    pub surface_kind: String,
    #[serde(default)]
    pub controls_x_y_z_m: Vec<[f32; 3]>,
    #[serde(default)]
    pub stations_m: Vec<f32>,
    #[serde(default)]
    pub grades_pct: Vec<f32>,
    #[serde(default)]
    pub length_m: f32,
    #[serde(default)]
    pub max_abs_grade_pct: f32,
    #[serde(default)]
    pub width_m: f32,
    #[serde(default)]
    pub thickness_m: f32,
    #[serde(default)]
    pub sidewalk_sides: Vec<String>,
    #[serde(default)]
    pub traversal_mask: Vec<String>,
    #[serde(default)]
    pub notes: String,
}

impl PlanSpineEdge {
    /// Centreline points projected to world XZ.
    pub fn xz_controls(&self) -> Vec<(f32, f32)> {
        self.controls_x_y_z_m
            .iter()
            .map(|point| (point[0], point[2]))
            .collect()
    }

    /// Vertical control points `(station_m, y_m)`.
    pub fn grade_keys(&self) -> Vec<(f32, f32)> {
        self.controls_x_y_z_m
            .iter()
            .enumerate()
            .map(|(index, point)| {
                let station = self.stations_m.get(index).copied().unwrap_or(0.0);
                (station, point[1])
            })
            .collect()
    }

    /// True when the section is published with a footway on both sides.
    pub fn footway_both(&self) -> bool {
        self.sidewalk_sides.iter().any(|side| side == "both")
    }
}

/// One level of a stacked crossing.
#[derive(Clone, Debug, Deserialize)]
pub struct PlanCrossingSupport {
    pub support_id: String,
    pub level: String,
    pub top_y_m: f32,
    pub underside_y_m: f32,
}

/// One declared clearance inside a stacked crossing.
#[derive(Clone, Debug, Deserialize)]
pub struct PlanCrossingClearance {
    pub under: String,
    pub over: String,
    pub clear_m: f32,
    pub requirement: String,
}

/// A stacked crossing such as X1.
#[derive(Clone, Debug, Deserialize)]
pub struct PlanSpineCrossing {
    pub id: String,
    pub at_xz: [f32; 2],
    #[serde(default)]
    pub supports: Vec<PlanCrossingSupport>,
    #[serde(default)]
    pub level_links: Vec<String>,
    #[serde(default)]
    pub clearance_m: Vec<PlanCrossingClearance>,
    #[serde(default)]
    pub no_implicit_turn: bool,
    #[serde(default)]
    pub notes: String,
}

impl PlanSpineCrossing {
    pub fn support(&self, support_id: &str) -> Option<&PlanCrossingSupport> {
        self.supports
            .iter()
            .find(|support| support.support_id == support_id)
    }
}

/// The frozen W0 spine document.
#[derive(Clone, Debug, Deserialize)]
pub struct PlanSpineDocument {
    pub schema_version: u32,
    #[serde(default)]
    pub edges: Vec<PlanSpineEdge>,
    #[serde(default)]
    pub crossings: Vec<PlanSpineCrossing>,
}

impl PlanSpineDocument {
    pub fn edge(&self, id: &str) -> Option<&PlanSpineEdge> {
        self.edges.iter().find(|edge| edge.id == id)
    }

    pub fn crossing(&self, id: &str) -> Option<&PlanSpineCrossing> {
        self.crossings.iter().find(|crossing| crossing.id == id)
    }
}

/// Parsed W0 spine document, embedded at compile time.
pub fn plan_spines() -> &'static PlanSpineDocument {
    static SPINES: OnceLock<PlanSpineDocument> = OnceLock::new();
    SPINES.get_or_init(|| {
        serde_json::from_str(PLAN_SPINES_TEXT)
            .expect("assets/maps/hk_downtown/plan_v0217/spines.json must stay schema-valid")
    })
}

// ---------------------------------------------------------------------------
// v0.2.6 W1 compiled station table
// ---------------------------------------------------------------------------

/// Uniform station sample interval of [`SampledStationTable`], in metres.
pub const STATION_SAMPLE_M: f32 = 4.0;

/// Column names of one [`SampledStation`] row, in published order.
pub const SAMPLED_STATION_COLUMNS: [&str; 12] = [
    "edge_id",
    "surface_id",
    "owner",
    "mode",
    "level",
    "station_m",
    "x_m",
    "y_m",
    "z_m",
    "grade_pct",
    "yaw_rad",
    "width_m",
];

/// One station sample of one frozen W0 edge.
///
/// The table is sampled **once** from `spines.json` and is the only spline
/// sample the world compiler, the exporters and the consumers share; no
/// exporter re-samples an edge on its own.
#[derive(Clone, Debug, PartialEq)]
pub struct SampledStation {
    pub edge_id: String,
    pub surface_id: String,
    pub owner: String,
    pub mode: String,
    pub level: String,
    pub station_m: f32,
    pub pos: [f32; 3],
    pub grade_pct: f32,
    pub yaw_rad: f32,
    pub width_m: f32,
}

/// Every frozen edge sampled on one uniform station grid.
#[derive(Clone, Debug)]
pub struct SampledStationTable {
    pub step_m: f32,
    pub rows: Vec<SampledStation>,
}

impl SampledStationTable {
    /// Rows for one edge, in station order.
    pub fn rows_for(&self, edge_id: &str) -> impl Iterator<Item = &SampledStation> {
        self.rows.iter().filter(move |row| row.edge_id == edge_id)
    }

    /// Edge station count (all edges).
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// True when the table has no rows.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Linearly interpolated position at an arbitrary station of one edge.
    pub fn position_at(&self, edge_id: &str, station_m: f32) -> Option<[f32; 3]> {
        let (before, after) = self.bracket(edge_id, station_m)?;
        let span = after.station_m - before.station_m;
        let t = if span.abs() <= f32::EPSILON {
            0.0
        } else {
            ((station_m - before.station_m) / span).clamp(0.0, 1.0)
        };
        Some([
            before.pos[0] + (after.pos[0] - before.pos[0]) * t,
            before.pos[1] + (after.pos[1] - before.pos[1]) * t,
            before.pos[2] + (after.pos[2] - before.pos[2]) * t,
        ])
    }

    /// Linearly interpolated grade in percent at an arbitrary station.
    pub fn grade_at(&self, edge_id: &str, station_m: f32) -> Option<f32> {
        let (before, after) = self.bracket(edge_id, station_m)?;
        let span = after.station_m - before.station_m;
        let t = if span.abs() <= f32::EPSILON {
            0.0
        } else {
            ((station_m - before.station_m) / span).clamp(0.0, 1.0)
        };
        Some(before.grade_pct + (after.grade_pct - before.grade_pct) * t)
    }

    /// Linearly interpolated heading at an arbitrary station.
    pub fn yaw_at(&self, edge_id: &str, station_m: f32) -> Option<f32> {
        self.bracket(edge_id, station_m)
            .map(|(before, _)| before.yaw_rad)
    }

    fn bracket(&self, edge_id: &str, station_m: f32) -> Option<(&SampledStation, &SampledStation)> {
        let mut previous: Option<&SampledStation> = None;
        let mut last: Option<&SampledStation> = None;
        for row in self.rows_for(edge_id) {
            if let Some(before) = previous {
                if station_m <= row.station_m {
                    return Some((before, row));
                }
            } else if station_m <= row.station_m {
                return Some((row, row));
            }
            previous = Some(row);
            last = Some(row);
        }
        last.map(|row| (row, row))
    }
}

/// Parsed station table, sampled once per process.
pub fn sampled_station_table() -> &'static SampledStationTable {
    static TABLE: OnceLock<SampledStationTable> = OnceLock::new();
    TABLE.get_or_init(build_station_table)
}

fn build_station_table() -> SampledStationTable {
    let document = plan_spines();
    let mut rows = Vec::new();
    for edge in &document.edges {
        let controls = &edge.controls_x_y_z_m;
        if controls.len() < 2 {
            continue;
        }
        let mut cumulative = Vec::with_capacity(controls.len());
        cumulative.push(0.0_f32);
        for pair in controls.windows(2) {
            let dx = pair[1][0] - pair[0][0];
            let dz = pair[1][2] - pair[0][2];
            let previous = cumulative.last().copied().unwrap_or(0.0);
            cumulative.push(previous + (dx * dx + dz * dz).sqrt());
        }
        let total = cumulative.last().copied().unwrap_or(0.0);
        // The uniform grid keeps one shared station system; the authored
        // control stations are added as exact rows so a consumer interpolating
        // between rows never cuts a control vertex.
        let mut stations: Vec<f32> = Vec::new();
        let mut station = 0.0_f32;
        while station < total - 1e-3 {
            stations.push(station);
            station += STATION_SAMPLE_M;
        }
        stations.push(total);
        for authored in &edge.stations_m {
            if *authored >= 0.0 && *authored <= total + 1e-3 {
                stations.push(authored.clamp(0.0, total));
            }
        }
        stations.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        stations.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
        for station in stations {
            rows.push(sample_station(edge, controls, &cumulative, station));
        }
    }
    SampledStationTable {
        step_m: STATION_SAMPLE_M,
        rows,
    }
}

fn sample_station(
    edge: &PlanSpineEdge,
    controls: &[[f32; 3]],
    cumulative: &[f32],
    station_m: f32,
) -> SampledStation {
    let total = cumulative.last().copied().unwrap_or(0.0);
    let station = station_m.clamp(0.0, total);
    let mut segment = controls.len() - 2;
    for index in 0..controls.len() - 1 {
        if station <= cumulative[index + 1] + 1e-4 {
            segment = index;
            break;
        }
    }
    let start = cumulative[segment];
    let end = cumulative[segment + 1];
    let span = (end - start).max(f32::EPSILON);
    let t = ((station - start) / span).clamp(0.0, 1.0);
    let a = controls[segment];
    let b = controls[segment + 1];
    let dx = b[0] - a[0];
    let dz = b[2] - a[2];
    let horizontal = (dx * dx + dz * dz).sqrt().max(f32::EPSILON);
    SampledStation {
        edge_id: edge.id.clone(),
        surface_id: edge.surface.clone(),
        owner: edge.owner.clone(),
        mode: edge.mode.clone(),
        level: edge.level.clone(),
        station_m: station,
        pos: [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ],
        grade_pct: (b[1] - a[1]) / horizontal * 100.0,
        yaw_rad: dz.atan2(dx),
        width_m: edge.width_m,
    }
}

/// The Central hero-block fixture the v0.2.2 `NODE_SPECS` / `EDGE_SPECS` tables
/// were migrated into. Embedded, so builds and CI never read `assets/`.
pub fn central_v022_fixture() -> &'static CityMetaMap {
    static FIXTURE: OnceLock<CityMetaMap> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        CityMetaMap::from_json_str(include_str!("fixtures/hk_central_v022.json"))
            .expect("embedded hk_central_v022 metamap fixture must stay valid")
    })
}

/// The final C1 city document when it exists, otherwise the embedded Central
/// fixture. Never fails: a broken city asset degrades to the known-good block
/// instead of leaving the player without a road network.
pub fn load_city() -> CityMetaMap {
    match CityMetaMap::load(CITY_ASSET_PATH) {
        Ok(map) => map,
        Err(_) => central_v022_fixture().clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_preserves_the_authored_v022_network() {
        let map = central_v022_fixture();
        let stats = map.stats();
        assert_eq!(stats.schema_version, CITY_SCHEMA_VERSION);
        assert_eq!(stats.nodes, 60, "authored v0.2.2 node count");
        assert_eq!(stats.lanes, 82, "authored v0.2.2 lane count");
        assert!(stats.lane_length_m > 600.0);
        assert!(!map.chunks.is_empty());
        assert!(!map.intersections.is_empty());
        assert!(!map.parked_vehicles.is_empty());
        for label in [
            "cash_route_tram_depot_gate",
            "cash_route_armored_pickup",
            "cash_route_tram_stop_transfer",
            "cash_route_market_curve",
            "cash_route_east_switch",
            "cash_route_final_drop",
            "fixer_big_fai",
            "exfil_mtr_emergency_exit",
        ] {
            assert!(map.stop_lane(label).is_some(), "missing stop {label}");
        }
        assert_eq!(
            map.node_index("dv_e_depot")
                .map(|id| map.nodes[id as usize].pos),
            Some([-86.0, 0.1, -14.95])
        );
    }

    #[test]
    fn fixture_round_trips_through_json() {
        let map = central_v022_fixture();
        let text = map.to_json_string().expect("serialise");
        let parsed = CityMetaMap::from_json_str(&text).expect("parse");
        assert_eq!(parsed.stats(), map.stats());
        assert_eq!(parsed.nodes, map.nodes);
        assert_eq!(parsed.lanes, map.lanes);
        assert_eq!(parsed.intersections, map.intersections);
    }

    #[test]
    fn embedded_fixture_is_the_validated_asset_schema() {
        // C1 publishes the city here; the fixture must stay a valid document of
        // the same schema so the two can merge without a migration.
        assert_eq!(CITY_ASSET_PATH, "assets/maps/hk_downtown/metamap.json");
        let map = load_city();
        assert!(map.validate().is_ok());
        assert_eq!(map.schema_version, CITY_SCHEMA_VERSION);
    }

    #[test]
    fn validation_rejects_broken_documents() {
        let mut map = central_v022_fixture().clone();
        map.schema_version = CITY_SCHEMA_VERSION + 1;
        assert!(map.validate().is_err(), "version gate");

        let mut map = central_v022_fixture().clone();
        map.lanes[0].to_node = 9_999;
        let error = map.validate().expect_err("dangling lane endpoint");
        assert!(error.to_string().contains("9999"), "{error}");

        let mut map = central_v022_fixture().clone();
        map.lanes[1].id = map.lanes[0].id;
        assert!(map.validate().is_err(), "duplicate lane id");

        let mut map = central_v022_fixture().clone();
        map.lanes[2].speed_limit_mps = 0.0;
        assert!(map.validate().is_err(), "zero speed");

        let mut map = central_v022_fixture().clone();
        map.intersections[0].cycle_secs = 0.0;
        assert!(map.validate().is_err(), "signal without a cycle");

        let mut map = central_v022_fixture().clone();
        map.chunk_size_m = 64.0;
        assert!(map.validate().is_err(), "chunk size contract");
    }

    #[test]
    fn signal_cycle_alternates_between_the_two_axes() {
        let map = central_v022_fixture();
        let intersection = map
            .intersections
            .iter()
            .find(|intersection| intersection.name == "central_boulevard_south_cross")
            .expect("signalised junction");
        assert!(intersection.has_traffic_light);
        let east_west = map
            .lanes
            .iter()
            .find(|lane| {
                intersection.serves(lane.id)
                    && signal_axis(map.lane_direction(lane.id).unwrap()) == 0
            })
            .expect("east-west lane");
        let north_south = map
            .lanes
            .iter()
            .find(|lane| {
                intersection.serves(lane.id)
                    && signal_axis(map.lane_direction(lane.id).unwrap()) == 1
            })
            .expect("north-south lane");
        let ew_dir = map.lane_direction(east_west.id).unwrap();
        let ns_dir = map.lane_direction(north_south.id).unwrap();
        assert_eq!(
            intersection.phase_for_lane(east_west.id, ew_dir, 0.0),
            SignalPhase::Green
        );
        assert_eq!(
            intersection.phase_for_lane(north_south.id, ns_dir, 0.0),
            SignalPhase::Red
        );
        // 2 s before the axis swap the east-west group is amber, then red.
        assert_eq!(
            intersection.phase_for_lane(east_west.id, ew_dir, 26.0),
            SignalPhase::Amber
        );
        assert_eq!(
            intersection.phase_for_lane(east_west.id, ew_dir, 28.5),
            SignalPhase::Red
        );
        assert_eq!(
            intersection.phase_for_lane(north_south.id, ns_dir, 28.5),
            SignalPhase::Green
        );
        assert!(intersection.time_to_change(east_west.id, ew_dir, 0.0) > 20.0);
        // A lane the junction does not serve is not governed by its lights.
        let unrelated = map
            .lanes
            .iter()
            .find(|lane| !intersection.serves(lane.id))
            .unwrap();
        assert_eq!(
            intersection.phase_for_lane(unrelated.id, Vec3::X, 0.0),
            SignalPhase::Uncontrolled
        );
    }

    #[test]
    fn chunks_are_floor_addressed_and_lanes_stay_inside_their_chunk() {
        let map = central_v022_fixture();
        let pos = Vec3::new(-0.5, 0.0, -0.5);
        let coord = ChunkCoord::from_position(pos);
        assert_eq!((coord.cx, coord.cz), (-1, -1));
        assert!(coord.center().x < pos.x);
        assert_eq!(
            ChunkCoord::from_position(Vec3::new(127.9, 0.0, 0.1)),
            ChunkCoord::new(0, 0)
        );
        assert_eq!(
            ChunkCoord::from_position(Vec3::new(128.0, 0.0, 0.0)),
            ChunkCoord::new(1, 0)
        );
        for lane in &map.lanes {
            let (a, _) = map.lane_ends(lane.id).unwrap();
            assert!(
                map.chunk_of(a).is_some(),
                "lane {} starts outside every authored chunk",
                lane.id
            );
        }
    }

    #[test]
    fn adjacent_lane_links_stay_off_parallel_twins() {
        let map = central_v022_fixture();
        for lane in &map.lanes {
            for adjacent in [lane.left_adjacent_lane, lane.right_adjacent_lane]
                .into_iter()
                .flatten()
            {
                let other = map.lane(adjacent).expect("adjacent lane exists");
                assert_ne!(other.id, lane.id);
            }
        }
    }
}
