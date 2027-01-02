//! v0.2.6 Wave 2 (W1 lane P3) — compatibility importer for the shipped city chain.
//!
//! The v0.2.6 plan (§2 step 1) asks W1 to **add an importer for the shipped
//! inputs** before any geometry is replaced: in compatibility mode the old
//! patrol / mission / parking IDs, the tram stop order, the saved editor
//! operations and the published gameplay routes must still resolve, and every
//! exception must be written to a migration ledger instead of blessing a new
//! digest.
//!
//! The chain imported here is the one the repository actually ships:
//!
//! ```text
//! tools/cache/hk_osm_raw.json
//!   -> tools/build_hk_metamap.py   -> assets/maps/hk_downtown/metamap.json
//!   -> tools/build_hk_chunks.py    -> assets/maps/hk_downtown/building_lots.json
//!   -> city_chunks::district_plan::compile() -> v024_world_fixture.json
//! ```
//!
//! Nothing in this module writes to disk, mutates a document or feeds the
//! renderer: it is a read-only import that proves the shipped documents still
//! agree with each other and that the runtime IDs they publish still resolve.
//! The geometry replacement (W1 step 2) only starts once this parity table is
//! green.
//!
//! Compatibility mode is the only mode in this slice. [`import`] is the entry
//! point; every check reports its rows and problems, and
//! [`ImportedChain::ledger`] carries the reviewed exceptions.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::OnceLock;

use glam::{Vec2, Vec3};
use serde::Deserialize;
use serde_json::Value;

use crate::city_chunks::district_plan::{
    self, CompiledWorld, MigrationStatus, PlanLot, SEAM_CHUNK, TRIAL_CHUNK,
};
use crate::city_chunks::geography::{
    CITY_BOUNDS_MAX, CITY_BOUNDS_MIN, CITY_CHUNK_SIZE_M, city_metamap,
};

// ---------------------------------------------------------------------------
// Shipped paths and as-built baselines
// ---------------------------------------------------------------------------

/// Cached OpenStreetMap reference extraction (ODbL; see `ATTRIBUTION.md`).
pub const OSM_CACHE_PATH: &str = "tools/cache/hk_osm_raw.json";
/// The C1 city document.
pub const METAMAP_PATH: &str = "assets/maps/hk_downtown/metamap.json";
/// The C2 + D6 building-lot document.
pub const LOTS_PATH: &str = "assets/maps/hk_downtown/building_lots.json";
/// The saved in-game editor patch.
pub const OVERRIDES_PATH: &str = "assets/maps/hk_downtown/editor_overrides.json";
/// The compiled runtime fixture (`district_plan::FIXTURE_PATH`).
pub const FIXTURE_PATH: &str = district_plan::FIXTURE_PATH;

const OSM_CACHE_TEXT: &str = include_str!("../../../../tools/cache/hk_osm_raw.json");
const METAMAP_TEXT: &str = include_str!("../../../../assets/maps/hk_downtown/metamap.json");
const LOTS_TEXT: &str = include_str!("../../../../assets/maps/hk_downtown/building_lots.json");
const OVERRIDES_TEXT: &str =
    include_str!("../../../../assets/maps/hk_downtown/editor_overrides.json");
const FIXTURE_TEXT: &str =
    include_str!("../../../../assets/maps/hk_downtown/v024_world_fixture.json");

/// SHA-256 of the shipped documents this compatibility slice was imported
/// against.  These are the **as-built v0.2.5 values**, not a fresh digest: a
/// regeneration that changes them must be reviewed and the ledger updated in
/// the same commit, which is exactly what "don't bless a new digest" means.
pub const OSM_CACHE_SHA256: &str =
    "5bb9fe9a23aa1705afa10dbe894e5ff23182ddf6098cb8af00c36f8c5403b5ea";
/// See [`OSM_CACHE_SHA256`].
pub const METAMAP_SHA256: &str = "b61154a517bbdcf827f0e0f187bc2b6bf5fc1d59d06eb298a589e2e28bde88fc";
/// See [`OSM_CACHE_SHA256`].
pub const LOTS_SHA256: &str = "307c9ba6cee19c1813b14c0bc43c84ab33ee69916f7410801f471e803edd05bd";
/// See [`OSM_CACHE_SHA256`].
pub const OVERRIDES_SHA256: &str =
    "a3cf8bf22d83aa1754f7324478ab9608720bae475c77041ad2918ab611612dce";
/// See [`OSM_CACHE_SHA256`].  The fixture is W1 output; the reviewed Wave 3
/// combined regeneration is the only event allowed to move this pin.
pub const FIXTURE_SHA256: &str = "afff9b0221f0cc32e2784702678ceb70e1eeedc8ba5dec6cfa0a79ba513a9f01";

/// Compile-order digest published inside the reviewed Wave 3 fixture.
pub const FIXTURE_COMPILE_DIGEST: &str = "260db3be87213efb";
/// Derived revision of the saved editor patch (`hk_editor_overrides.layout_revision`).
pub const LAYOUT_REVISION: &str = "layout-eb792024241a38ee";

/// As-built census of the four stages (the compatibility baseline).
pub const OSM_ELEMENTS: usize = 8_156;
/// See [`OSM_ELEMENTS`].
pub const METAMAP_CHUNKS: usize = 60;
/// See [`OSM_ELEMENTS`].
pub const METAMAP_NODES: usize = 460;
/// See [`OSM_ELEMENTS`].
pub const METAMAP_LANES: usize = 783;
/// See [`OSM_ELEMENTS`].
pub const METAMAP_INTERSECTIONS: usize = 49;
/// See [`OSM_ELEMENTS`].
pub const METAMAP_PARKED: usize = 87;
/// See [`OSM_ELEMENTS`].
pub const LOT_CHUNKS: usize = 60;
/// See [`OSM_ELEMENTS`].
pub const LOT_ROWS: usize = 453;
/// See [`OSM_ELEMENTS`].
pub const AUTHORED_CHUNKS: usize = 4;
/// See [`OSM_ELEMENTS`].
pub const LEDGER_ROWS: usize = 404;
/// See [`OSM_ELEMENTS`].
pub const LEDGER_UNIQUE_IDS: usize = 403;

/// Metres per degree of longitude, from `tools/build_hk_metamap.py`
/// (`1_280 m / 0.026 deg`, the 1.935:1 compression).
const PROJECT_X_SCALE: f64 = 1_280.0 / 0.026;
/// Longitude mapped to `x = 0` (Pedder Street / Des Voeux Road Central).
const PROJECT_LON_0: f64 = 114.1586;
/// Authoring lattice the cross-street X is snapped to.
const NS_LATTICE_M: f64 = 16.0;
/// Minimum absolute X a snapped cross street is pushed to.
const NS_MIN_ABS_X: f64 = 176.0;

/// Tram stop labels in metamap lane order.  Order is load-bearing for traffic
/// and police routing, so the import pins it and fails on any reorder.
pub const STOP_ORDER: [&str; 8] = [
    "tram_stop_island",
    "exfil_mtr_emergency_exit",
    "city_central_piers",
    "city_midlevels_terrace",
    "city_sheung_wan_market",
    "city_admiralty_station",
    "city_wanchai_ferry",
    "city_wanchai_market",
];

/// The signed seam block audit as shipped (lots, lane conflicts, corridor clear).
pub const SEAM_BASELINE: (usize, usize, bool) = (9, 3, true);
/// The trial block audit as shipped.
pub const TRIAL_BASELINE: (usize, usize, bool) = (7, 4, true);

// ---------------------------------------------------------------------------
// Report types
// ---------------------------------------------------------------------------

/// One link of the shipped chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// Cached OSM extraction -> `metamap.json` (projection + census).
    OsmCache,
    /// `metamap.json` -> `building_lots.json`.
    Lots,
    /// `building_lots.json` -> `district_plan::compile()`.
    Compile,
}

impl Stage {
    pub const fn id(self) -> &'static str {
        match self {
            Self::OsmCache => "osm_cache",
            Self::Lots => "lots",
            Self::Compile => "compile",
        }
    }
}

/// One imported link: what was read, what it produced and whether it agreed.
#[derive(Clone, Debug)]
pub struct StageReport {
    pub stage: Stage,
    pub input: &'static str,
    pub output: &'static str,
    /// Rows the stage imported and cross-checked.
    pub rows: usize,
    /// Empty when the link reproduces the shipped output.
    pub problems: Vec<String>,
}

impl StageReport {
    pub fn ok(&self) -> bool {
        self.problems.is_empty()
    }
}

/// The ID families the compatibility mode has to keep resolvable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ParityKind {
    /// Bot patrol points (`wp_*` interior / route graph).
    Patrol,
    /// Scripted mission beats (`mission_*` and the cash-route beats).
    Mission,
    /// Kerbside parking slots (`v023/parked/NNN`).
    Parking,
    /// Tram stop labels, in published lane order.
    Stop,
    /// Saved editor operations (`lot:<cx>:<cz>:<id>`).
    Editor,
    /// Published gameplay routes (`v025/route/*`).
    Route,
}

impl ParityKind {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Patrol => "patrol",
            Self::Mission => "mission",
            Self::Parking => "parking",
            Self::Stop => "stop",
            Self::Editor => "editor",
            Self::Route => "route",
        }
    }

    pub const ALL: [ParityKind; 6] = [
        ParityKind::Patrol,
        ParityKind::Mission,
        ParityKind::Parking,
        ParityKind::Stop,
        ParityKind::Editor,
        ParityKind::Route,
    ];
}

/// How one legacy ID survived the import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParityStatus {
    /// Same id resolves to a live row.
    Resolved,
    /// Retired id that publishes a replacement id.
    Replacement(String),
    /// Retired with zero live consumers.
    Retired(String),
    /// No live row; the reason names what is missing.
    Unresolved(String),
}

impl ParityStatus {
    pub const fn id(&self) -> &'static str {
        match self {
            Self::Resolved => "resolved",
            Self::Replacement(_) => "replacement",
            Self::Retired(_) => "retired",
            Self::Unresolved(_) => "unresolved",
        }
    }

    pub fn is_resolved(&self) -> bool {
        matches!(self, Self::Resolved)
    }
}

/// One parity row: `id, kind, resolved yes/no/replacement, surface, note`.
#[derive(Clone, Debug)]
pub struct ParityRow {
    pub id: String,
    pub kind: ParityKind,
    pub status: ParityStatus,
    /// The surface the id lands on (`street@62m`, `parcel:<kind>`, `deck3`, …).
    pub surface: String,
    pub note: String,
}

/// Resolved / replacement / retired / unresolved totals.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ParityCounts {
    pub resolved: usize,
    pub replacement: usize,
    pub retired: usize,
    pub unresolved: usize,
}

impl ParityCounts {
    pub fn of(rows: &[ParityRow]) -> Self {
        let mut counts = Self::default();
        for row in rows {
            match row.status {
                ParityStatus::Resolved => counts.resolved += 1,
                ParityStatus::Replacement(_) => counts.replacement += 1,
                ParityStatus::Retired(_) => counts.retired += 1,
                ParityStatus::Unresolved(_) => counts.unresolved += 1,
            }
        }
        counts
    }

    pub fn total(&self) -> usize {
        self.resolved + self.replacement + self.retired + self.unresolved
    }
}

/// The compatibility parity table.
#[derive(Clone, Debug)]
pub struct ParityTable {
    pub rows: Vec<ParityRow>,
}

impl ParityTable {
    pub fn counts(&self) -> ParityCounts {
        ParityCounts::of(&self.rows)
    }

    pub fn rows_of(&self, kind: ParityKind) -> impl Iterator<Item = &ParityRow> {
        self.rows.iter().filter(move |row| row.kind == kind)
    }

    pub fn counts_of(&self, kind: ParityKind) -> ParityCounts {
        ParityCounts::of(&self.rows_of(kind).cloned().collect::<Vec<_>>())
    }

    pub fn unresolved(&self) -> impl Iterator<Item = &ParityRow> {
        self.rows
            .iter()
            .filter(|row| matches!(row.status, ParityStatus::Unresolved(_)))
    }
}

/// One reviewed exception.  The ledger replaces "bless a new digest": every id
/// that does not resolve directly is written down with its disposition.
#[derive(Clone, Debug)]
pub struct LedgerRow {
    pub id: String,
    pub kind: &'static str,
    /// `replacement`, `retired`, `duplicate`, `positional` or `density`.
    pub disposition: &'static str,
    pub replacement: Option<String>,
    pub reason: String,
    pub surface: String,
}

/// One audited block (signed seam / trial block).
#[derive(Clone, Debug)]
pub struct BlockSignature {
    pub chunk: (i16, i16),
    pub district: String,
    pub building_lots: usize,
    pub lane_conflicts: usize,
    pub corridor_clear: bool,
    /// Ordered ids of every compiled lot in the block.
    pub lot_ids: Vec<String>,
}

/// The saved editor patch after revalidation against the imported IDs.
#[derive(Clone, Debug)]
pub struct OverrideRevision {
    pub stored: String,
    pub derived: String,
    pub ops: usize,
    pub resolved_ops: usize,
    /// True only when a validated patch was restamped; compatibility mode never
    /// restamps, it reports the mismatch instead.
    pub restamped: bool,
    pub rows: Vec<ParityRow>,
}

/// The whole imported chain plus its compatibility evidence.
#[derive(Clone, Debug)]
pub struct ImportedChain {
    pub stages: Vec<StageReport>,
    /// `(path, sha256)` for every shipped input and the compiled output.
    pub digests: Vec<(&'static str, String)>,
    pub parity: ParityTable,
    pub ledger: Vec<LedgerRow>,
    pub seam: BlockSignature,
    pub trial: BlockSignature,
    pub overrides: OverrideRevision,
    pub layout_revision: String,
}

impl ImportedChain {
    pub fn stage(&self, stage: Stage) -> Option<&StageReport> {
        self.stages.iter().find(|report| report.stage == stage)
    }

    pub fn ok(&self) -> bool {
        self.stages.iter().all(StageReport::ok)
    }

    pub fn digest(&self, path: &str) -> Option<&str> {
        self.digests
            .iter()
            .find(|(candidate, _)| *candidate == path)
            .map(|(_, digest)| digest.as_str())
    }

    pub fn ledger_of(&self, kind: &str) -> impl Iterator<Item = &LedgerRow> {
        self.ledger.iter().filter(move |row| row.kind == kind)
    }
}

/// Imports the shipped chain once per process.
pub fn import() -> &'static ImportedChain {
    static CHAIN: OnceLock<ImportedChain> = OnceLock::new();
    CHAIN.get_or_init(build_import)
}

// ---------------------------------------------------------------------------
// Canonical JSON + digests
// ---------------------------------------------------------------------------

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
    digest.as_ref().iter().fold(String::new(), |mut out, byte| {
        out.push_str(&format!("{byte:02x}"));
        out
    })
}

/// `json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False)`.
///
/// `serde_json`'s default map is a `BTreeMap` and its number formatter matches
/// Python's shortest round-trip form, so the canonical text is byte-identical
/// on both sides of the tool boundary.
fn canonical_json(value: &Value) -> String {
    serde_json::to_string(value).expect("canonical JSON serialisation")
}

/// The editor patch's derived revision, mirroring
/// `tools/hk_editor_overrides.py::layout_revision`.
pub fn layout_revision(metamap: &Value, lots: &Value) -> String {
    let text = format!(
        "gtcsa-layout-v1\n{}\n{}",
        canonical_json(metamap),
        canonical_json(lots)
    );
    format!("layout-{}", &sha256_hex(text.as_bytes())[..16])
}

// ---------------------------------------------------------------------------
// Minimal document provenance
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct OsmCache {
    #[serde(default)]
    elements: Vec<OsmElement>,
    #[serde(default)]
    fetched_utc: Option<String>,
}

#[derive(Deserialize)]
struct OsmElement {
    #[serde(default)]
    tags: BTreeMap<String, String>,
    #[serde(default)]
    center: Option<OsmPoint>,
    #[serde(default)]
    geometry: Option<Vec<OsmPoint>>,
}

#[derive(Clone, Copy, Deserialize)]
struct OsmPoint {
    lon: f64,
    lat: f64,
}

#[derive(Deserialize)]
struct MetaProvenance {
    source: MetaSource,
    projection: Projection,
    city_bounds: Bounds,
    street_reference: Vec<StreetReference>,
}

#[derive(Deserialize)]
struct MetaSource {
    osm_cache: String,
    osm_fetched_utc: String,
    license: String,
}

#[derive(Deserialize)]
struct Projection {
    envelope: Envelope,
}

#[derive(Deserialize)]
struct Envelope {
    south: f64,
    west: f64,
    north: f64,
    east: f64,
}

#[derive(Clone, Copy, Deserialize)]
struct Bounds {
    min: [f32; 3],
    max: [f32; 3],
}

#[derive(Deserialize)]
struct StreetReference {
    name: String,
    x_m: f32,
    osm_lon: f64,
}

#[derive(Deserialize)]
struct LotsProvenance {
    chunk_size_m: f32,
    city_bounds: Bounds,
    hero_chunks: Vec<ChunkRef>,
    seam_chunk: ChunkRef,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
struct ChunkRef {
    cx: i16,
    cz: i16,
}

#[derive(Deserialize)]
struct OverrideDocument {
    schema_version: u32,
    base_layout_revision: String,
    ops: Vec<OverrideOp>,
}

#[derive(Deserialize)]
struct OverrideOp {
    id: String,
    op: String,
    kind: String,
    #[serde(default)]
    archetype: Option<String>,
    #[serde(default)]
    pos: Option<[f32; 3]>,
}

// ---------------------------------------------------------------------------
// OSM -> metamap
// ---------------------------------------------------------------------------

/// `'林士街 Rumsey Street'` -> `'Rumsey Street'` (ASCII suffix).
fn clean_name(name: &str) -> String {
    let index = name
        .char_indices()
        .find(|(_, ch)| ch.is_ascii())
        .map(|(index, _)| index)
        .unwrap_or(0);
    let cleaned = name[index..].trim();
    if cleaned.is_empty() {
        name.to_string()
    } else {
        cleaned.to_string()
    }
}

fn project_lon(lon: f64) -> f64 {
    (lon - PROJECT_LON_0) * PROJECT_X_SCALE
}

fn snap(value: f64, lattice: f64) -> f64 {
    (value / lattice).round() * lattice
}

/// The X the metamap compiler derives for one OSM cross street.
fn expected_street_x(osm_lon: f64) -> f64 {
    let raw = project_lon(osm_lon);
    let snapped = snap(raw, NS_LATTICE_M);
    if snapped.abs() < NS_MIN_ABS_X {
        NS_MIN_ABS_X.copysign(if raw == 0.0 { 1.0 } else { raw })
    } else {
        snapped
    }
}

fn chunk_of(x: f32, z: f32) -> (i16, i16) {
    chunk_of_f64(x as f64, z as f64)
}

fn chunk_of_f64(x: f64, z: f64) -> (i16, i16) {
    (
        (x / CITY_CHUNK_SIZE_M as f64).floor() as i16,
        (z / CITY_CHUNK_SIZE_M as f64).floor() as i16,
    )
}

fn parse_boundary_projection(metamap: &MetaProvenance) -> f64 {
    // The envelope is declared in the document; the projection scale is the
    // compiler constant.  Keeping the envelope check here catches a swapped
    // latitude/longitude window even when every number still looks plausible.
    let envelope = &metamap.projection.envelope;
    (metamap.city_bounds.max[0] - metamap.city_bounds.min[0]) as f64
        / (envelope.east - envelope.west)
}

fn osm_rows(osm: &OsmCache, meta: &MetaProvenance, problems: &mut Vec<String>) -> usize {
    let mut streets: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut buildings: BTreeMap<(i16, i16), usize> = BTreeMap::new();
    for element in &osm.elements {
        let tags = &element.tags;
        let name = tags.get("name");
        if let Some(center) = element.center {
            if tags.contains_key("building") {
                // Project in f64 exactly like the generator; casting first can
                // straddle a chunk boundary on the 256 m lines.
                let x = project_lon(center.lon);
                let z =
                    (PROJECT_LAT_NORTH - center.lat) * PROJECT_Z_SCALE + CITY_BOUNDS_MIN.z as f64;
                if CITY_BOUNDS_MIN.x as f64 <= x
                    && x < CITY_BOUNDS_MAX.x as f64
                    && CITY_BOUNDS_MIN.z as f64 <= z
                    && z < CITY_BOUNDS_MAX.z as f64
                {
                    *buildings.entry(chunk_of_f64(x, z)).or_default() += 1;
                }
                continue;
            }
        }
        let Some(name) = name else { continue };
        let Some(geometry) = element.geometry.as_ref() else {
            continue;
        };
        let drivable = tags
            .get("highway")
            .is_some_and(|class| DRIVABLE_HIGHWAYS.contains(&class.as_str()));
        if !drivable {
            continue;
        }
        let entry = streets.entry(clean_name(name)).or_default();
        entry.extend(geometry.iter().map(|point| point.lon));
    }

    if osm.fetched_utc.as_deref() != Some(meta.source.osm_fetched_utc.as_str()) {
        problems.push(format!(
            "OSM cache fetched_utc {:?} does not match metamap source {}",
            osm.fetched_utc, meta.source.osm_fetched_utc
        ));
    }
    if osm.elements.len() != OSM_ELEMENTS {
        problems.push(format!(
            "OSM cache holds {} elements, expected {OSM_ELEMENTS}",
            osm.elements.len()
        ));
    }
    if meta.source.license != "ODbL-1.0" {
        problems.push(format!("metamap licence is {}", meta.source.license));
    }
    if meta.source.osm_cache != OSM_CACHE_PATH {
        problems.push(format!(
            "metamap declares OSM cache {}, expected {OSM_CACHE_PATH}",
            meta.source.osm_cache
        ));
    }
    let scale = parse_boundary_projection(meta);
    if (scale - PROJECT_X_SCALE).abs() > 1.0 {
        problems.push(format!(
            "metamap envelope implies {scale:.2} m/deg, compiler constant is {PROJECT_X_SCALE:.2}"
        ));
    }

    for reference in &meta.street_reference {
        let Some(lons) = streets.get(&reference.name) else {
            problems.push(format!(
                "OSM cache has no drivable '{}' the metamap references",
                reference.name
            ));
            continue;
        };
        if lons.is_empty() {
            problems.push(format!(
                "OSM cache has no geometry for '{}'",
                reference.name
            ));
            continue;
        }
        let mean = lons.iter().sum::<f64>() / lons.len() as f64;
        if (mean - reference.osm_lon).abs() > 1e-5 {
            problems.push(format!(
                "{}: OSM mean longitude {mean:.6} != metamap {:.6}",
                reference.name, reference.osm_lon
            ));
        }
        let expected = expected_street_x(mean);
        if (expected - reference.x_m as f64).abs() > 1e-3 {
            problems.push(format!(
                "{}: projected x {expected:.1} != metamap x {:.1}",
                reference.name, reference.x_m
            ));
        }
    }

    for chunk in &city_metamap().chunks {
        let coord = (chunk.coord.cx, chunk.coord.cz);
        let hero = HERO_CHUNKS.contains(&coord);
        let expected = if hero {
            0
        } else {
            buildings.get(&coord).copied().unwrap_or(0)
        };
        if chunk.building_lots as usize != expected {
            problems.push(format!(
                "chunk({},{}) census {} != OSM building count {expected}",
                coord.0, coord.1, chunk.building_lots
            ));
        }
    }
    meta.street_reference.len() + city_metamap().chunks.len()
}

/// Latitude window north edge used by the compiler's reference Z projection.
const PROJECT_LAT_NORTH: f64 = 22.287;
/// Metres per degree of latitude for the reference Z projection.
const PROJECT_Z_SCALE: f64 = 64_000.0;

const DRIVABLE_HIGHWAYS: [&str; 11] = [
    "trunk",
    "trunk_link",
    "primary",
    "primary_link",
    "secondary",
    "secondary_link",
    "tertiary",
    "tertiary_link",
    "residential",
    "unclassified",
    "living_street",
];

const HERO_CHUNKS: [(i16, i16); 4] = [(-1, -1), (0, -1), (-1, 0), (0, 0)];

// ---------------------------------------------------------------------------
// metamap -> lots
// ---------------------------------------------------------------------------

fn lots_rows(meta: &MetaProvenance, lots: &LotsProvenance, problems: &mut Vec<String>) -> usize {
    if (lots.chunk_size_m - CITY_CHUNK_SIZE_M).abs() > 1e-3 {
        problems.push(format!(
            "lot document chunk_size_m {} does not match the {CITY_CHUNK_SIZE_M} m contract",
            lots.chunk_size_m
        ));
    }
    if lots.city_bounds.min != meta.city_bounds.min || lots.city_bounds.max != meta.city_bounds.max
    {
        problems.push("lot document city_bounds do not match the metamap envelope".to_string());
    }
    if (lots.seam_chunk.cx, lots.seam_chunk.cz) != SEAM_CHUNK {
        problems.push(format!(
            "lot document seam chunk ({},{}) != signed seam {SEAM_CHUNK:?}",
            lots.seam_chunk.cx, lots.seam_chunk.cz
        ));
    }
    let hero: BTreeSet<(i16, i16)> = lots
        .hero_chunks
        .iter()
        .map(|chunk| (chunk.cx, chunk.cz))
        .collect();
    if hero != HERO_CHUNKS.into_iter().collect::<BTreeSet<_>>() {
        problems.push("lot document hero chunks differ from the authored hero set".to_string());
    }

    let document = crate::city_chunks::building_lots();
    let mut rows = 0usize;
    for chunk in &document.chunks {
        rows += 1;
        let coord = (chunk.cx, chunk.cz);
        let Some(meta_chunk) =
            city_metamap().chunk(crate::metamap::schema::ChunkCoord::new(chunk.cx, chunk.cz))
        else {
            problems.push(format!(
                "lot chunk({},{}) is not in the metamap",
                chunk.cx, chunk.cz
            ));
            continue;
        };
        let district = meta_chunk
            .district
            .label()
            .to_lowercase()
            .replace([' ', '-'], "_");
        if chunk.district != district {
            problems.push(format!(
                "chunk({},{}) district {} != metamap {}",
                chunk.cx,
                chunk.cz,
                chunk.district,
                meta_chunk.district.label()
            ));
        }
        if chunk.authored != hero.contains(&coord) {
            problems.push(format!(
                "chunk({},{}) authored flag {} disagrees with the hero set",
                chunk.cx, chunk.cz, chunk.authored
            ));
        }
        if chunk.authored && !chunk.lots.is_empty() {
            problems.push(format!(
                "authored chunk({},{}) publishes {} generated lots",
                chunk.cx,
                chunk.cz,
                chunk.lots.len()
            ));
        }
        for lot in chunk.lots.iter() {
            rows += 1;
            if !document
                .archetypes
                .iter()
                .any(|row| row.id == lot.archetype)
            {
                problems.push(format!(
                    "lot({},{},{}) archetype {} is not in the palette",
                    chunk.cx, chunk.cz, lot.id, lot.archetype
                ));
            }
            let center = Vec2::from(lot.center);
            let origin = Vec2::new(
                chunk.cx as f32 * CITY_CHUNK_SIZE_M,
                chunk.cz as f32 * CITY_CHUNK_SIZE_M,
            );
            let inside = center.x >= origin.x
                && center.x < origin.x + CITY_CHUNK_SIZE_M
                && center.y >= origin.y
                && center.y < origin.y + CITY_CHUNK_SIZE_M;
            if !inside {
                problems.push(format!(
                    "lot({},{},{}) centre {center:?} escapes its chunk",
                    chunk.cx, chunk.cz, lot.id
                ));
            }
        }
        for facility in &chunk.facilities {
            rows += 1;
            if crate::city_chunks::archetypes::ContentKind::parse(&facility.kind).is_none() {
                problems.push(format!(
                    "facility({},{},{}) unknown kind {}",
                    chunk.cx, chunk.cz, facility.id, facility.kind
                ));
            }
        }
    }
    if document.chunks.len() != LOT_CHUNKS {
        problems.push(format!(
            "lot document has {} chunks, expected {LOT_CHUNKS}",
            document.chunks.len()
        ));
    }
    let total: usize = document.chunks.iter().map(|chunk| chunk.lots.len()).sum();
    if total != LOT_ROWS {
        problems.push(format!(
            "lot document publishes {total} lots, expected {LOT_ROWS}"
        ));
    }
    rows + city_metamap().chunks.len()
}

// ---------------------------------------------------------------------------
// lots -> compiled world
// ---------------------------------------------------------------------------

fn compile_rows(world: &CompiledWorld, problems: &mut Vec<String>) -> usize {
    if world.fixture_json() != FIXTURE_TEXT {
        problems
            .push("compile() does not reproduce the committed v024_world_fixture.json".to_string());
    }
    if world.digest() != FIXTURE_COMPILE_DIGEST {
        problems.push(format!(
            "compile() digest {} != shipped {FIXTURE_COMPILE_DIGEST}",
            world.digest()
        ));
    }
    let expected = [
        (("anchor", "direct"), 68usize),
        (("lot", "direct"), 239),
        (("lot", "moved"), 2),
        (("parking", "direct"), 86),
        (("parking", "retired"), 1),
        (("stop", "direct"), 7),
        (("stop", "alias"), 1),
    ];
    let mut census: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    for row in &world.ledger {
        *census.entry((row.class, row.status.id())).or_default() += 1;
    }
    for ((class, status), count) in expected {
        let actual = census.get(&(class, status)).copied().unwrap_or(0);
        if actual != count {
            problems.push(format!(
                "ledger {class}/{status} is {actual}, expected {count}"
            ));
        }
    }
    let unique: BTreeSet<&str> = world.ledger.iter().map(|row| row.id.as_str()).collect();
    if world.ledger.len() != LEDGER_ROWS || unique.len() != LEDGER_UNIQUE_IDS {
        problems.push(format!(
            "ledger has {} rows / {} unique ids, expected {LEDGER_ROWS} / {LEDGER_UNIQUE_IDS}",
            world.ledger.len(),
            unique.len()
        ));
    }

    let document = crate::city_chunks::building_lots();
    for chunk in document.generated_chunks() {
        if (chunk.cx, chunk.cz) == SEAM_CHUNK {
            continue;
        }
        let compiled = world.buildings_of((chunk.cx, chunk.cz));
        for lot in chunk.lots.iter().filter(|lot| lot.id < chunk.fill_from) {
            let found = compiled.iter().any(|plan| {
                plan.id == lot.id
                    && (plan.center.x - lot.center[0]).abs() < 1e-3
                    && (plan.center.y - lot.center[1]).abs() < 1e-3
            });
            if !found {
                problems.push(format!(
                    "compiled chunk({},{}) lost base lot {}",
                    chunk.cx, chunk.cz, lot.id
                ));
            }
        }
    }
    world.ledger.len() + city_metamap().chunks.len()
}

// ---------------------------------------------------------------------------
// Surfaces
// ---------------------------------------------------------------------------

/// True when `point` is inside the lot's rotated footprint.
fn lot_contains(lot: &PlanLot, point: Vec2) -> bool {
    let local = point - lot.center;
    let (sin, cos) = lot.yaw_rad.sin_cos();
    let x = local.x * cos + local.y * sin;
    let z = -local.x * sin + local.y * cos;
    x.abs() <= lot.size.x * 0.5 && z.abs() <= lot.size.y * 0.5
}

/// Readable surface the id lands on.  Street first (it owns the grade), then the
/// compiled parcel, then an authored deck, then the chunk's ground.
fn surface_of(pos: Vec3, layer: u8) -> String {
    let world = district_plan::compile();
    let chunk = chunk_of(pos.x, pos.z);
    let owner = district_plan::ownership_of(chunk, Vec2::new(pos.x, pos.z)).id();
    let street = &world.street;
    let (station, lateral) = street.project(Vec2::new(pos.x, pos.z));
    if station >= street.start_station_m()
        && station <= street.end_station_m()
        && lateral.abs() <= street.outer_half_m()
    {
        return format!("{owner}:street@{station:.0}m");
    }
    for lot in world.lots_of(chunk) {
        if !lot_contains(&lot, Vec2::new(pos.x, pos.z)) {
            continue;
        }
        return match lot.kind {
            district_plan::PlanLotKind::Building(archetype) => {
                format!("{owner}:parcel:{}", archetype.id())
            }
            district_plan::PlanLotKind::Content(kind) => {
                format!("{owner}:parcel:{}", kind.id())
            }
        };
    }
    if layer > 0 {
        return format!("{owner}:deck{layer}");
    }
    let district = crate::city_chunks::building_lots()
        .chunk(chunk.0, chunk.1)
        .map(|chunk| chunk.district.as_str())
        .unwrap_or("unknown");
    format!("{owner}:ground:{district}")
}

// ---------------------------------------------------------------------------
// Compatibility parity
// ---------------------------------------------------------------------------

fn ledger_status(world: &CompiledWorld, id: &str) -> Option<MigrationStatus> {
    world.ledger_row(id).map(|row| row.status)
}

fn status_from_ledger(world: &CompiledWorld, id: &str) -> ParityStatus {
    let Some(row) = world.ledger_row(id) else {
        return ParityStatus::Unresolved("id is absent from the compiled ledger".to_string());
    };
    match row.status {
        MigrationStatus::Direct | MigrationStatus::Moved => ParityStatus::Resolved,
        MigrationStatus::Alias => ParityStatus::Replacement(
            row.target
                .clone()
                .unwrap_or_else(|| "alias without target".to_string()),
        ),
        MigrationStatus::Retired => match row.target.clone() {
            Some(target) => ParityStatus::Replacement(target),
            None => ParityStatus::Retired(
                row.reason
                    .clone()
                    .unwrap_or_else(|| "retired in the compiled ledger".to_string()),
            ),
        },
    }
}

fn patrol_rows(world: &CompiledWorld) -> Vec<ParityRow> {
    crate::map_hk_cyberpunk::patrol_waypoints()
        .map(|(id, room, pos)| {
            let mut note = format!("patrol graph room '{room}'");
            if world.ledger_row(id).is_none() {
                note.push_str("; authored table owns the id (not a ledger row)");
            }
            let _ = pos;
            ParityRow {
                id: id.to_string(),
                kind: ParityKind::Patrol,
                status: ParityStatus::Resolved,
                // The authored hero block owns these interiors; naming the room
                // is more truthful than pretending they sit on generated ground.
                surface: format!("authored:{room}"),
                note,
            }
        })
        .collect()
}

fn mission_rows(world: &CompiledWorld) -> Vec<ParityRow> {
    crate::map_hk_cyberpunk::MISSION_ANCHORS
        .iter()
        .map(|anchor| {
            let id = anchor.anchor.id;
            let status = status_from_ledger(world, id);
            let position = district_plan::resolve_world_anchor(id)
                .map(|resolved| resolved.pos)
                .unwrap_or(anchor.anchor.pos);
            ParityRow {
                id: id.to_string(),
                kind: ParityKind::Mission,
                surface: surface_of(position, anchor.anchor.layer),
                status,
                note: format!(
                    "venue mission '{}' stage {}",
                    anchor.mission.slug(),
                    anchor.stage
                ),
            }
        })
        .collect()
}

fn parking_rows(world: &CompiledWorld) -> Vec<ParityRow> {
    city_metamap()
        .parked_vehicles
        .iter()
        .enumerate()
        .map(|(index, spawn)| {
            let id = district_plan::legacy_parking_id(index);
            let status = status_from_ledger(world, &id);
            let note = match world.ledger_row(&id) {
                Some(row) if row.status == MigrationStatus::Retired => row
                    .reason
                    .clone()
                    .unwrap_or_else(|| "bay retired by the corridor re-cut".to_string()),
                _ => format!(
                    "kerbside slot {} ({})",
                    spawn.slot_id.as_deref().unwrap_or("unnamed"),
                    spawn.allowed_archetypes.join("|")
                ),
            };
            ParityRow {
                id,
                kind: ParityKind::Parking,
                surface: surface_of(spawn.position(), 0),
                status,
                note,
            }
        })
        .collect()
}

fn stop_rows(world: &CompiledWorld) -> Vec<ParityRow> {
    let mut labels: Vec<String> = Vec::new();
    for lane in &city_metamap().lanes {
        if let Some(label) = lane.stop_label.as_deref() {
            if !labels.iter().any(|seen| seen == label) {
                labels.push(label.to_string());
            }
        }
    }
    labels
        .into_iter()
        .enumerate()
        .map(|(index, label)| {
            let status = status_from_ledger(world, &label);
            let position = city_metamap()
                .stop_lane(&label)
                .and_then(|lane| city_metamap().lane_ends(lane))
                .map(|(start, _)| start)
                .unwrap_or(Vec3::ZERO);
            let published = world
                .stops
                .iter()
                .find(|stop| stop.legacy_id == Some(label.as_str()));
            let note = match published {
                Some(stop) => format!(
                    "stop order {}/{}; published as {} at {:.0} m",
                    index + 1,
                    STOP_ORDER.len(),
                    stop.id,
                    stop.station_m
                ),
                None => format!(
                    "stop order {}/{}; metamap lane keeps the label",
                    index + 1,
                    STOP_ORDER.len()
                ),
            };
            ParityRow {
                id: label,
                kind: ParityKind::Stop,
                surface: surface_of(position, 0),
                status,
                note,
            }
        })
        .collect()
}

fn route_rows(world: &CompiledWorld) -> Vec<ParityRow> {
    district_plan::ROUTES
        .iter()
        .map(|route| {
            let first = route.points.first().copied().unwrap_or((0.0, 0.0));
            let _last = route.points.last().copied().unwrap_or((0.0, 0.0));
            let published = world.fixture_json().contains(route.id);
            let status = if published && route.points.len() >= 2 {
                ParityStatus::Resolved
            } else {
                ParityStatus::Unresolved("route is not published by compile()".to_string())
            };
            ParityRow {
                id: route.id.to_string(),
                kind: ParityKind::Route,
                surface: surface_of(Vec3::new(first.0, 0.0, first.1), 0),
                status,
                note: format!(
                    "{}; layer {}; {} points, crosses {}",
                    route.label,
                    route.layer,
                    route.points.len(),
                    route.crosses.join("/")
                ),
            }
        })
        .collect()
}

fn editor_rows(world: &CompiledWorld) -> (OverrideRevision, Vec<ParityRow>) {
    let document: OverrideDocument =
        serde_json::from_str(OVERRIDES_TEXT).expect("editor_overrides.json must stay schema-valid");
    let metamap: Value = serde_json::from_str(METAMAP_TEXT).expect("metamap.json");
    let lots: Value = serde_json::from_str(LOTS_TEXT).expect("building_lots.json");
    let derived = layout_revision(&metamap, &lots);
    let lot_document = crate::city_chunks::building_lots();
    let mut rows = Vec::new();
    let mut resolved = 0usize;
    for op in &document.ops {
        let parsed = parse_lot_op_id(&op.id);
        let row = match parsed {
            None => ParityRow {
                id: op.id.clone(),
                kind: ParityKind::Editor,
                status: ParityStatus::Unresolved(
                    "op id is not a lot:<cx>:<cz>:<id> key".to_string(),
                ),
                surface: op
                    .pos
                    .map(|pos| surface_of(Vec3::from(pos), 0))
                    .unwrap_or_else(|| "unknown".to_string()),
                note: format!("{} {}", op.op, op.kind),
            },
            Some((cx, cz, lot_id)) => {
                let lot = lot_document
                    .chunk(cx, cz)
                    .and_then(|chunk| chunk.lots.iter().find(|lot| lot.id == lot_id));
                let position = op.pos.map(Vec3::from).unwrap_or(Vec3::ZERO);
                let surface = lot
                    .map(|lot| Vec3::new(lot.center[0], 0.0, lot.center[1]))
                    .unwrap_or(position);
                match lot {
                    None => ParityRow {
                        id: op.id.clone(),
                        kind: ParityKind::Editor,
                        status: ParityStatus::Unresolved(format!(
                            "lot({cx},{cz},{lot_id}) is not in the imported document"
                        )),
                        surface: surface_of(position, 0),
                        note: format!("{} {}", op.op, op.kind),
                    },
                    Some(lot) => {
                        let mut problems = Vec::new();
                        if op.kind != "building" {
                            problems.push(format!("kind '{}' is not building", op.kind));
                        }
                        if op.archetype.as_deref() != Some(lot.archetype.as_str()) {
                            problems.push(format!(
                                "archetype {:?} != imported {}",
                                op.archetype, lot.archetype
                            ));
                        }
                        if let Some(pos) = op.pos {
                            if (pos[0] - lot.center[0]).abs() > 1e-4
                                || (pos[2] - lot.center[1]).abs() > 1e-4
                            {
                                problems.push(format!(
                                    "pos ({:.4},{:.4}) != imported ({:.4},{:.4})",
                                    pos[0], pos[2], lot.center[0], lot.center[1]
                                ));
                            }
                        }
                        if problems.is_empty() {
                            resolved += 1;
                            ParityRow {
                                id: op.id.clone(),
                                kind: ParityKind::Editor,
                                status: ParityStatus::Resolved,
                                surface: surface_of(surface, 0),
                                note: format!(
                                    "{} {} against imported lot({cx},{cz},{lot_id})",
                                    op.op, lot.archetype
                                ),
                            }
                        } else {
                            ParityRow {
                                id: op.id.clone(),
                                kind: ParityKind::Editor,
                                status: ParityStatus::Unresolved(problems.join("; ")),
                                surface: surface_of(surface, 0),
                                note: format!("{} {}", op.op, op.kind),
                            }
                        }
                    }
                }
            }
        };
        rows.push(row);
    }
    // Only a fully resolved patch may be restamped; compatibility mode never
    // writes, it reports a stale revision as an exception instead.
    let restamped = false;
    let revision = OverrideRevision {
        stored: document.base_layout_revision,
        derived,
        ops: document.ops.len(),
        resolved_ops: resolved,
        restamped,
        rows: rows.clone(),
    };
    let _ = document.schema_version;
    let _ = world;
    (revision, rows)
}

fn parse_lot_op_id(id: &str) -> Option<(i16, i16, u32)> {
    let rest = id.strip_prefix("lot:")?;
    let mut parts = rest.split(':');
    let cx = parts.next()?.parse().ok()?;
    let cz = parts.next()?.parse().ok()?;
    let lot_id = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((cx, cz, lot_id))
}

// ---------------------------------------------------------------------------
// Migration ledger
// ---------------------------------------------------------------------------

fn ledger_rows(world: &CompiledWorld) -> Vec<LedgerRow> {
    let mut rows = Vec::new();
    for row in &world.ledger {
        let position = row.pos.unwrap_or(Vec3::ZERO);
        match row.status {
            MigrationStatus::Direct => {}
            MigrationStatus::Moved => rows.push(LedgerRow {
                id: row.id.clone(),
                kind: row.class,
                disposition: "moved",
                replacement: None,
                reason: row
                    .reason
                    .clone()
                    .unwrap_or_else(|| "geometry moved with the signed seam".to_string()),
                surface: surface_of(position, 0),
            }),
            MigrationStatus::Alias => rows.push(LedgerRow {
                id: row.id.clone(),
                kind: row.class,
                disposition: "replacement",
                replacement: row.target.clone(),
                reason: row
                    .reason
                    .clone()
                    .unwrap_or_else(|| "alias row".to_string()),
                surface: surface_of(position, 0),
            }),
            MigrationStatus::Retired => match row.target.clone() {
                Some(target) => rows.push(LedgerRow {
                    id: row.id.clone(),
                    kind: row.class,
                    disposition: "replacement",
                    replacement: Some(target.clone()),
                    reason: row
                        .reason
                        .clone()
                        .unwrap_or_else(|| "retired id with replacement".to_string()),
                    surface: surface_of(
                        world
                            .parking
                            .iter()
                            .find(|slot| slot.id == target)
                            .map(|slot| slot.pos)
                            .unwrap_or(position),
                        0,
                    ),
                }),
                None => rows.push(LedgerRow {
                    id: row.id.clone(),
                    kind: row.class,
                    disposition: "retired",
                    replacement: None,
                    reason: row
                        .reason
                        .clone()
                        .unwrap_or_else(|| "zero live consumers".to_string()),
                    surface: surface_of(position, 0),
                }),
            },
        }
    }

    // A duplicated public id keeps only its first consumer; say so.
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for row in &world.ledger {
        *seen.entry(row.id.as_str()).or_default() += 1;
    }
    for id in seen
        .iter()
        .filter(|(_, count)| **count > 1)
        .map(|(id, _)| id)
    {
        rows.push(LedgerRow {
            id: (*id).to_string(),
            kind: "anchor",
            disposition: "duplicate",
            replacement: None,
            reason: "anchor row and tram stop row share the id; the first ledger row wins"
                .to_string(),
            surface: world
                .ledger_row(id)
                .map(|row| surface_of(row.pos.unwrap_or(Vec3::ZERO), 0))
                .unwrap_or_else(|| "unknown".to_string()),
        });
    }

    // A published target that is not itself a ledger id cannot be looked up by
    // id alone; it stays a reviewed exception until the target lands.
    let ids: BTreeSet<&str> = world.ledger.iter().map(|row| row.id.as_str()).collect();
    let mut published: BTreeSet<String> = BTreeSet::new();
    for row in &world.ledger {
        let Some(target) = row.target.as_deref() else {
            continue;
        };
        if ids.contains(target) || !published.insert(target.to_string()) {
            continue;
        }
        rows.push(LedgerRow {
            id: target.to_string(),
            kind: row.class,
            disposition: "unpublished",
            replacement: None,
            reason: "replacement target is published but owns no ledger row of its own".to_string(),
            surface: district_plan::resolve_world_anchor(target)
                .map(|resolved| surface_of(resolved.pos, 0))
                .unwrap_or_else(|| "unknown".to_string()),
        });
    }

    // D6 legacy over-density: the block keeps its parcels but misses the 45%
    // footprint ceiling; the chunks generator prints this as an exception too.
    let document = crate::city_chunks::building_lots();
    for chunk in document.generated_chunks() {
        if chunk.authored || chunk.building_lots == 0 {
            continue;
        }
        let footprint: f32 = chunk.lots.iter().map(|lot| lot.size[0] * lot.size[1]).sum();
        let share = footprint / chunk.buildable_m2 * 100.0;
        if share > 45.0 {
            rows.push(LedgerRow {
                id: format!("chunk({},{})", chunk.cx, chunk.cz),
                kind: "chunk",
                disposition: "density",
                replacement: None,
                reason: "legacy over-density: footprint stays above the 45% D6 ceiling".to_string(),
                surface: format!("chunk({},{}):{}", chunk.cx, chunk.cz, chunk.district),
            });
        }
    }

    // The street patrol ring is positional; only the interior/route points have
    // stable ids, which is why the parity table cannot cover the ring by id.
    rows.push(LedgerRow {
        id: "patrol/street_ring".to_string(),
        kind: "patrol",
        disposition: "positional",
        replacement: None,
        reason: "14 authored street patrol nodes are positions only; the ID contract starts at the interior waypoints"
            .to_string(),
        surface: "authored:street_ring".to_string(),
    });

    rows.sort_by(|a, b| (a.kind, a.id.as_str()).cmp(&(b.kind, b.id.as_str())));
    rows
}

// ---------------------------------------------------------------------------
// Signed seam / trial block
// ---------------------------------------------------------------------------

fn block_signature(world: &CompiledWorld, chunk: (i16, i16)) -> BlockSignature {
    let audit = world
        .block_audits
        .iter()
        .find(|row| row.chunk == chunk)
        .unwrap_or_else(|| panic!("chunk {chunk:?} has no audit row"));
    BlockSignature {
        chunk,
        district: audit.district.clone(),
        building_lots: audit.building_lots,
        lane_conflicts: audit.lane_conflicts,
        corridor_clear: audit.corridor_clear,
        lot_ids: world
            .lots_of(chunk)
            .into_iter()
            .map(|lot| lot.stable_id)
            .collect(),
    }
}

// ---------------------------------------------------------------------------
// Import
// ---------------------------------------------------------------------------

fn build_import() -> ImportedChain {
    let osm: OsmCache = serde_json::from_str(OSM_CACHE_TEXT).expect("OSM cache JSON");
    let meta: MetaProvenance = serde_json::from_str(METAMAP_TEXT).expect("metamap provenance");
    let lots: LotsProvenance = serde_json::from_str(LOTS_TEXT).expect("lot provenance");
    let world = district_plan::compile();

    let mut osm_problems = Vec::new();
    let osm_rows = osm_rows(&osm, &meta, &mut osm_problems);
    // The metamap link also asserts its own census and provenance.
    let stats = city_metamap().stats();
    for (label, actual, expected) in [
        ("chunks", stats.chunks, METAMAP_CHUNKS),
        ("nodes", stats.nodes, METAMAP_NODES),
        ("lanes", stats.lanes, METAMAP_LANES),
        ("intersections", stats.intersections, METAMAP_INTERSECTIONS),
        ("parked", stats.parked_vehicles, METAMAP_PARKED),
    ] {
        if actual != expected {
            osm_problems.push(format!("metamap {label} {actual} != {expected}"));
        }
    }
    let mut lots_problems = Vec::new();
    let lots_rows = lots_rows(&meta, &lots, &mut lots_problems);
    let mut compile_problems = Vec::new();
    let compile_rows = compile_rows(world, &mut compile_problems);

    let stages = vec![
        StageReport {
            stage: Stage::OsmCache,
            input: OSM_CACHE_PATH,
            output: METAMAP_PATH,
            rows: osm_rows,
            problems: osm_problems,
        },
        StageReport {
            stage: Stage::Lots,
            input: METAMAP_PATH,
            output: LOTS_PATH,
            rows: lots_rows,
            problems: lots_problems,
        },
        StageReport {
            stage: Stage::Compile,
            input: LOTS_PATH,
            output: FIXTURE_PATH,
            rows: compile_rows,
            problems: compile_problems,
        },
    ];

    let patrol = patrol_rows(world);
    let mission = mission_rows(world);
    let parking = parking_rows(world);
    let stop = stop_rows(world);
    let route = route_rows(world);
    let (overrides, editor) = editor_rows(world);

    let mut parity_rows = Vec::new();
    parity_rows.extend(patrol);
    parity_rows.extend(mission);
    parity_rows.extend(parking);
    parity_rows.extend(stop);
    parity_rows.extend(editor);
    parity_rows.extend(route);

    let digests = vec![
        (OSM_CACHE_PATH, sha256_hex(OSM_CACHE_TEXT.as_bytes())),
        (METAMAP_PATH, sha256_hex(METAMAP_TEXT.as_bytes())),
        (LOTS_PATH, sha256_hex(LOTS_TEXT.as_bytes())),
        (OVERRIDES_PATH, sha256_hex(OVERRIDES_TEXT.as_bytes())),
        (FIXTURE_PATH, sha256_hex(FIXTURE_TEXT.as_bytes())),
    ];

    ImportedChain {
        stages,
        digests,
        parity: ParityTable { rows: parity_rows },
        ledger: ledger_rows(world),
        seam: block_signature(world, SEAM_CHUNK),
        trial: block_signature(world, TRIAL_CHUNK),
        overrides,
        layout_revision: layout_revision(
            &serde_json::from_str(METAMAP_TEXT).expect("metamap JSON"),
            &serde_json::from_str(LOTS_TEXT).expect("lots JSON"),
        ),
    }
}

/// Absolute path of a shipped repository file (development checkout only).
pub fn repo_path(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn parity_counts(kind: ParityKind) -> (usize, usize, usize, usize) {
        let table = import();
        let counts = table.parity.counts_of(kind);
        (
            counts.resolved,
            counts.replacement,
            counts.retired,
            counts.unresolved,
        )
    }

    #[test]
    fn osm_cache_reproduces_every_cross_street_and_chunk_census() {
        let chain = import();
        let stage = chain.stage(Stage::OsmCache).expect("OSM stage");
        assert!(stage.ok(), "{:?}", stage.problems);
        assert_eq!(stage.rows, 70);
        let osm: OsmCache = serde_json::from_str(OSM_CACHE_TEXT).expect("OSM cache");
        assert_eq!(osm.elements.len(), OSM_ELEMENTS);
        let meta: MetaProvenance = serde_json::from_str(METAMAP_TEXT).expect("provenance");
        assert_eq!(meta.street_reference.len(), 10);
        for reference in &meta.street_reference {
            let expected = expected_street_x(reference.osm_lon);
            assert!(
                (expected - reference.x_m as f64).abs() < 1e-3,
                "{}",
                reference.name
            );
        }
    }

    #[test]
    fn metamap_to_lots_census_is_identical() {
        let chain = import();
        let stage = chain.stage(Stage::Lots).expect("lots stage");
        assert!(stage.ok(), "{:?}", stage.problems);
        let document = crate::city_chunks::building_lots();
        assert_eq!(document.chunks.len(), LOT_CHUNKS);
        assert_eq!(
            document.archetypes.len(),
            10,
            "the palette must stay the ten HK generators"
        );
        assert_eq!(document.generated_chunks().count(), 56);
        assert_eq!(document.authored_chunks().count(), AUTHORED_CHUNKS);
        assert_eq!(
            document
                .chunks
                .iter()
                .map(|chunk| chunk.lots.len())
                .sum::<usize>(),
            LOT_ROWS
        );
    }

    #[test]
    fn compatibility_mode_resolves_every_legacy_id() {
        let chain = import();
        let counts = chain.parity.counts();
        assert_eq!(counts.total(), 150);
        assert_eq!(
            counts.unresolved,
            0,
            "{:?}",
            chain.parity.unresolved().collect::<Vec<_>>()
        );
        assert_eq!(counts.replacement, 2);
        assert_eq!(counts.retired, 0);
        assert_eq!(counts.resolved, 148);

        assert_eq!(parity_counts(ParityKind::Patrol), (41, 0, 0, 0));
        assert_eq!(parity_counts(ParityKind::Mission), (11, 0, 0, 0));
        assert_eq!(parity_counts(ParityKind::Parking), (86, 1, 0, 0));
        assert_eq!(parity_counts(ParityKind::Stop), (7, 1, 0, 0));
        assert_eq!(parity_counts(ParityKind::Editor), (1, 0, 0, 0));
        assert_eq!(parity_counts(ParityKind::Route), (2, 0, 0, 0));
    }

    #[test]
    fn every_parity_row_carries_a_surface_and_a_note() {
        let chain = import();
        for row in &chain.parity.rows {
            assert!(!row.surface.is_empty(), "{} has no surface", row.id);
            assert!(!row.note.is_empty(), "{} has no note", row.id);
            assert!(
                row.surface.starts_with("hero:")
                    || row.surface.starts_with("generated:")
                    || row.surface.starts_with("shared_boundary:")
                    || row.surface.starts_with("authored:"),
                "{} has an unreadable surface {}",
                row.id,
                row.surface
            );
        }
    }

    #[test]
    fn parking_and_stop_rows_keep_their_published_identity() {
        let chain = import();
        let replacement = chain
            .parity
            .rows
            .iter()
            .find(|row| row.id == district_plan::legacy_parking_id(28))
            .expect("retired kerbside bay");
        assert_eq!(
            replacement.status,
            ParityStatus::Replacement("v024/slot/des_voeux_bay_0".to_string())
        );
        let stops: Vec<&str> = chain
            .parity
            .rows_of(ParityKind::Stop)
            .map(|row| row.id.as_str())
            .collect();
        assert_eq!(stops, STOP_ORDER);
        let market = chain
            .parity
            .rows
            .iter()
            .find(|row| row.id == "city_sheung_wan_market")
            .expect("market stop");
        assert_eq!(
            market.status,
            ParityStatus::Replacement("v024/stop/sheung_wan_market_junction".to_string())
        );
        // The alias lands on the published junction stop, in the same order slot.
        assert!(market.note.contains("5/8"));
    }

    #[test]
    fn editor_overrides_revalidate_before_restamping() {
        let chain = import();
        let overrides = &chain.overrides;
        assert_eq!(overrides.ops, 1);
        assert_eq!(overrides.resolved_ops, 1);
        assert_eq!(overrides.derived, chain.layout_revision);
        assert_eq!(overrides.derived, LAYOUT_REVISION);
        assert_eq!(overrides.stored, LAYOUT_REVISION);
        assert!(!overrides.restamped, "compatibility mode must not restamp");
        assert!(overrides.rows.iter().all(|row| row.status.is_resolved()));
    }

    #[test]
    fn signed_seam_and_trial_block_are_unchanged() {
        let chain = import();
        assert_eq!(SEAM_CHUNK, (-2, -1));
        assert_eq!(TRIAL_CHUNK, (-3, -2));
        assert_eq!(
            (
                chain.seam.building_lots,
                chain.seam.lane_conflicts,
                chain.seam.corridor_clear
            ),
            SEAM_BASELINE
        );
        assert_eq!(
            (
                chain.trial.building_lots,
                chain.trial.lane_conflicts,
                chain.trial.corridor_clear
            ),
            TRIAL_BASELINE
        );
        assert_eq!(chain.seam.district, "Sheung Wan");
        assert_eq!(chain.trial.district, "Sheung Wan");
        // The signed seam keeps its re-cut annex plus the six facilities.
        assert_eq!(chain.seam.lot_ids.len(), 22);
        assert!(chain.seam.lot_ids.iter().any(|id| id == "v023/lot/-2,-1/0"));
        assert!(
            chain
                .seam
                .lot_ids
                .iter()
                .any(|id| id == "v024/facility/pocket_park_seam")
        );
        // The trial block is exercised through the same audit path.
        // Trial block = 7 committed base parcels + 4 W3 massing + 1 facility.
        assert_eq!(chain.trial.lot_ids.len(), 12);
        assert!(
            chain
                .trial
                .lot_ids
                .iter()
                .any(|id| id == "v023/lot/-3,-2/0")
        );
        assert!(
            chain
                .trial
                .lot_ids
                .iter()
                .any(|id| id == "v025/massing/-3_-2_00")
        );
    }

    #[test]
    fn migration_ledger_lists_every_exception() {
        let chain = import();
        assert_eq!(chain.ledger.len(), 9, "{:#?}", chain.ledger);
        let ids: Vec<&str> = chain.ledger.iter().map(|row| row.id.as_str()).collect();
        for expected in [
            "v023/lot/-2,-1/0",
            "v023/lot/-2,-1/1",
            "v023/parked/028",
            "city_sheung_wan_market",
            "exfil_mtr_emergency_exit",
            "v024/slot/des_voeux_bay_0",
            "v024/stop/sheung_wan_market_junction",
            "chunk(-2,0)",
            "patrol/street_ring",
        ] {
            assert!(ids.contains(&expected), "ledger lost {expected}");
        }
        assert_eq!(chain.ledger_of("lot").count(), 2);
        assert_eq!(chain.ledger_of("parking").count(), 2);
        assert_eq!(chain.ledger_of("stop").count(), 2);
        assert_eq!(chain.ledger_of("anchor").count(), 1);
        assert_eq!(chain.ledger_of("chunk").count(), 1);
        assert_eq!(chain.ledger_of("patrol").count(), 1);
        // Every exception carries a reviewed disposition and a reason; none is
        // silently folded into a fresh digest.
        let mut dispositions: Vec<&str> = chain.ledger.iter().map(|row| row.disposition).collect();
        dispositions.sort_unstable();
        assert_eq!(
            dispositions,
            [
                "density",
                "duplicate",
                "moved",
                "moved",
                "positional",
                "replacement",
                "replacement",
                "unpublished",
                "unpublished",
            ]
        );
        assert!(chain.ledger.iter().all(|row| !row.reason.is_empty()));
    }
}
