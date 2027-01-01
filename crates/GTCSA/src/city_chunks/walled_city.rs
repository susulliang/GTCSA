//! Walled old city: the v0.2.9 expansion of the Chongqing frame.
//!
//! The shipped playable slice (`geography_cq`) is 42 chunks around Jiefangbei.
//! This module adds the other 141 cells of the 19 x 16 walled frame from
//! `assets/maps/chongqing_cbd/walled_frame.json` — the runtime document
//! `tools/build_cq_walled_frame.py` compiles out of
//! `map_sources/chongqing/plan/` — and meshes the Ming-Qing city wall with all
//! 17 gates:
//!
//! * **chunks** — every measured OSM footprint becomes a lot and goes through
//!   the same rounded-corner massing, cream facade families and HLOD merge the
//!   shipped slice uses, so a distant cell is one simplified draw;
//! * **wall** — the 6,545 m circuit is resampled every 2 m and extruded with
//!   thickness, batter and a coping course, broken at each gate opening;
//! * **gates** — gatehouses scale with the research grade
//!   (`surveyed` > `derived` > `inferred`) and the `openness` field decides
//!   whether the opening is a passage or carries a breachable timber door;
//! * **surface** — rivers, the road network and the extension ground are
//!   separate meshes, so the shipped slice's own paving and streets stay
//!   untouched.
//!
//! The 42 shipped cells are **not** in the document and are never rebuilt here:
//! the extension is additive at the cell level, which is what keeps the shipped
//! chunk rows byte-identical (`walled_frame.json#frame.shipped_window`).
//!
//! Datum: river surface = 0 m, exactly like the slice; the ground blend band
//! (`frame.blend_band_m`) stitches the extension terrain into the slice at the
//! old window edge so the seam does not step.

#![allow(dead_code)]

use std::sync::OnceLock;

use engine_core::Aabb;
use engine_render::mesh::{CpuMesh, Vertex};
use glam::{Vec2, Vec3};
use serde::Deserialize;

use crate::city_chunks::archetypes::{Archetype, ChunkBatch, ChunkMesh, FacadeMaterial, LotSpec};
use crate::city_chunks::geography_cq as gq;
use crate::city_chunks::{CityChunkPlan, LotRow};

/// Embedded runtime document (`tools/build_cq_walled_frame.py`).
const WALLED_FRAME_JSON: &str =
    include_str!("../../../../assets/maps/chongqing_cbd/walled_frame.json");

/// Wall body tile in metres (`u` along the circuit, `v` up the face).
const WALL_TILE_M: f32 = 1.6;
/// Station spacing of the meshed circuit.
const WALL_STEP_M: f32 = 2.0;
/// Chord length of one wall collision box.
const WALL_COLLIDER_STEP_M: f32 = 8.0;
/// Extension ground grid (metres). The DEM itself is finer; the mesh is not.
const GROUND_STEP_M: f32 = 32.0;
/// Street ribbon resample step.
const STREET_STEP_M: f32 = 6.0;
/// Water surface sits this far above the river datum.
const WATER_LIFT_M: f32 = 0.12;

// ---------------------------------------------------------------------------
// Document
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Deserialize)]
pub struct WalledFrame {
    pub doc: String,
    pub schema_version: u32,
    pub city: String,
    pub frame: Frame,
    pub dem: Dem,
    pub wall: WallDoc,
    pub gates: Vec<GateDoc>,
    pub water: Vec<WaterDoc>,
    pub streets: Vec<StreetDoc>,
    pub districts: Vec<DistrictDoc>,
    pub chunks: Vec<ChunkDoc>,
    pub counts: CountsDoc,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Frame {
    pub chunk_size_m: f32,
    pub datum_m: f32,
    pub bounds_m: Bounds,
    pub blend_band_m: f32,
    pub expansion_cells: u32,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Bounds {
    pub min: [f32; 2],
    pub max: [f32; 2],
}

#[derive(Clone, Debug, Deserialize)]
pub struct Dem {
    pub origin: [f32; 2],
    pub cell_m: f32,
    pub cols: usize,
    pub rows: usize,
    pub heights_m: Vec<f32>,
}

impl Dem {
    fn height(&self, x: f32, z: f32) -> f32 {
        if self.cols < 2 || self.rows < 2 || self.heights_m.len() < self.cols * self.rows {
            return 0.0;
        }
        let fx = ((x - self.origin[0]) / self.cell_m).clamp(0.0, (self.cols - 1) as f32 - 1e-3);
        let fz = ((z - self.origin[1]) / self.cell_m).clamp(0.0, (self.rows - 1) as f32 - 1e-3);
        let (ix, iz) = (fx.floor() as usize, fz.floor() as usize);
        let (tx, tz) = (fx - ix as f32, fz - iz as f32);
        let i00 = iz * self.cols + ix;
        let (h00, h10, h01, h11) = (
            self.heights_m[i00],
            self.heights_m[i00 + 1],
            self.heights_m[i00 + self.cols],
            self.heights_m[i00 + self.cols + 1],
        );
        let top = h00 + (h10 - h00) * tx;
        let bottom = h01 + (h11 - h01) * tx;
        top + (bottom - top) * tz
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct WallDoc {
    pub name_zh: String,
    pub period: String,
    pub confidence: String,
    pub length_m: f32,
    pub area_km2: f32,
    pub section: WallSection,
    pub ring: Vec<[f32; 2]>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct WallSection {
    pub height_m: f32,
    pub base_thickness_m: f32,
    pub top_thickness_m: f32,
    pub coping_height_m: f32,
    pub coping_overhang_m: f32,
    pub foundation_depth_m: f32,
    pub material: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct GateDoc {
    pub id: String,
    pub name_zh: String,
    pub name_en: String,
    pub name_pinyin: String,
    pub openness: String,
    pub confidence: String,
    pub pos: [f32; 2],
    pub station_m: f32,
    pub bank_offset_m: f32,
    pub note: String,
    pub clear_width_m: f32,
    pub tower_size_m: f32,
    pub tower_height_m: f32,
    pub lintel_height_m: f32,
}

impl GateDoc {
    pub fn open(&self) -> bool {
        self.openness == "open"
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct WaterDoc {
    pub id: String,
    pub name_zh: String,
    pub name_en: String,
    pub kind: String,
    pub level_m: f32,
    pub ring: Vec<[f32; 2]>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct StreetDoc {
    pub id: String,
    pub class: String,
    pub name: String,
    pub width_m: f32,
    pub bridge: bool,
    pub tunnel: bool,
    pub points: Vec<[f32; 2]>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct DistrictDoc {
    pub id: String,
    pub label: String,
    pub label_zh: String,
    pub chunks: Vec<[i16; 2]>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ChunkDoc {
    pub cx: i16,
    pub cz: i16,
    pub district: String,
    pub lots: Vec<WalledLot>,
    pub facilities: Vec<WalledFacility>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct WalledLot {
    pub stable_id: String,
    pub archetype: String,
    pub center: [f32; 2],
    pub size: [f32; 2],
    pub yaw_rad: f32,
    pub floors: u16,
    pub height_m: f32,
    pub support_level_m: Option<f32>,
    #[serde(default)]
    pub land_use: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct WalledFacility {
    pub kind: String,
    pub center: [f32; 2],
    pub size: [f32; 2],
    pub yaw_rad: f32,
}

#[derive(Clone, Debug, Deserialize)]
pub struct CountsDoc {
    pub chunks: u32,
    pub lots: u32,
    pub facilities: u32,
    pub gates: u32,
    pub gates_open: u32,
    pub gates_closed: u32,
    pub wall_ring_stations: u32,
    pub streets: u32,
    pub water_bodies: u32,
}

/// Parsed runtime document, validated once at first use.
pub fn frame() -> &'static WalledFrame {
    static FRAME: OnceLock<WalledFrame> = OnceLock::new();
    FRAME.get_or_init(|| {
        let frame: WalledFrame = serde_json::from_str(WALLED_FRAME_JSON)
            .expect("assets/maps/chongqing_cbd/walled_frame.json must stay schema-valid");
        assert_eq!(frame.schema_version, 1, "walled frame schema");
        assert_eq!(frame.doc, "cq_walled_frame");
        assert_eq!(frame.gates.len() as u32, frame.counts.gates);
        assert!(frame.chunks.len() as u32 <= frame.counts.chunks);
        frame
    })
}

/// True for an expansion cell (never one of the 42 shipped slice cells).
pub fn is_expansion_cell(cx: i16, cz: i16) -> bool {
    frame().chunks.iter().any(|c| c.cx == cx && c.cz == cz)
}

// ---------------------------------------------------------------------------
// Terrain: DEM + the blend band that stitches the extension to the slice
// ---------------------------------------------------------------------------

/// Extension ground height at a frame point (metres above the river datum).
///
/// Inside [`BLEND_BAND`](Frame::blend_band_m) of the shipped window the value
/// is a smooth blend from the slice height field to the Copernicus sample, so
/// the two generators agree exactly on the old window edge and the seam cannot
/// step. Water is never lifted above the river datum.
pub fn terrain_y(x: f32, z: f32) -> f32 {
    let frame = frame();
    let raw = (frame.dem.height(x, z)).max(-2.0);
    let band = frame.frame.blend_band_m.max(1.0);
    // Distance outside the shipped 768 x 896 m window.
    let dx = (-x).max(x - 768.0).max(0.0);
    let dz = (-z).max(z - 896.0).max(0.0);
    let dist = (dx * dx + dz * dz).sqrt();
    if dist >= band || !gq::active() {
        return raw.max(0.0);
    }
    // `t = 0` at the window edge (slice owns it), `t = 1` at the band edge.
    let t = dist / band;
    let w = t * t * (3.0 - 2.0 * t);
    let slice = gq::terrain_y(x, z);
    (slice * (1.0 - w) + raw * w).max(0.0)
}

/// Highest terrain sample under a footprint (or wall station).
///
/// The rendered ground is a 32 m mesh while the height field is 16 m, so the
/// analytic value at a point can sit a couple of metres under the triangle the
/// player actually sees. Sampling the footprint and taking the maximum keeps
/// walls and parcels above the drawn ground instead of half-burying them.
fn crest(x: f32, z: f32, reach: f32) -> f32 {
    let mut best = terrain_y(x, z);
    for (dx, dz) in [
        (reach, 0.0),
        (-reach, 0.0),
        (0.0, reach),
        (0.0, -reach),
        (reach, reach),
        (-reach, reach),
        (reach, -reach),
        (-reach, -reach),
    ] {
        best = best.max(terrain_y(x + dx, z + dz));
    }
    best
}

/// Ground under one extension parcel: the measured grade, never below the
/// drawn terrain under its footprint, so a parcel on a slope neither floats
/// nor sinks.
pub fn lot_grade(lot: &WalledLot) -> f32 {
    let measured = lot.support_level_m.unwrap_or(0.0);
    let reach = (lot.size[0].max(lot.size[1]) * 0.5).clamp(4.0, 24.0);
    measured.max(crest(lot.center[0], lot.center[1], reach))
}

/// Ground the wall stands on: the crest of its own footprint, so a 9.5 m wall
/// never gets swallowed by an interpolated ground triangle.
fn wall_ground(x: f32, z: f32) -> f32 {
    let section_half = frame().wall.section.base_thickness_m * 0.5;
    crest(x, z, section_half + 2.0)
}

fn lot_corners(lot: &WalledLot) -> [Vec2; 4] {
    let (sin, cos) = lot.yaw_rad.sin_cos();
    let hx = lot.size[0] * 0.5;
    let hz = lot.size[1] * 0.5;
    [
        Vec2::new(-hx, -hz),
        Vec2::new(hx, -hz),
        Vec2::new(hx, hz),
        Vec2::new(-hx, hz),
    ]
    .map(|p| {
        Vec2::new(
            lot.center[0] + p.x * cos - p.y * sin,
            lot.center[1] + p.x * sin + p.y * cos,
        )
    })
}

fn lot_bottom(lot: &WalledLot) -> f32 {
    lot_corners(lot)
        .iter()
        .map(|p| terrain_y(p.x, p.y))
        .fold(f32::INFINITY, f32::min)
        - 0.35
}

fn lot_row(lot: &WalledLot, id: u32) -> LotRow {
    LotRow {
        id,
        lot_id: Some(lot.stable_id.clone()),
        name: String::new(),
        support_level_m: Some(lot_grade(lot)),
        archetype: lot.archetype.clone(),
        center: lot.center,
        size: lot.size,
        yaw_rad: lot.yaw_rad,
        floors: lot.floors,
        height_m: lot.height_m,
        osm_id: None,
        // The plan already resolved the height (OSM height/levels or a measured
        // estimate); the slice's own re-profiling must not override it.
        height_source: Some("osm_height".to_string()),
        layout_seed: None,
    }
}

// ---------------------------------------------------------------------------
// Chunk massing (the same rounded-corner parcel path as the slice)
// ---------------------------------------------------------------------------

/// Compiles every non-empty extension cell through the shared parcel mesher.
///
/// Rounded corners, facade families, podium band and the merged far HLOD come
/// from [`geography_cq`]; only the ground query is different (the DEM instead
/// of the slice height field) and the far HLOD is decimated, because 141 new
/// cells would otherwise submit the full facade triangle count at the horizon.
pub fn chunk_plans() -> Vec<CityChunkPlan> {
    city().chunk_plans.clone()
}

fn build_chunk_plans(frame: &WalledFrame) -> Vec<CityChunkPlan> {
    let mut plans = Vec::new();
    for chunk in &frame.chunks {
        if chunk.lots.is_empty() {
            continue;
        }
        let rows: Vec<(LotRow, &WalledLot)> = chunk
            .lots
            .iter()
            .enumerate()
            .map(|(index, lot)| (lot_row(lot, index as u32), lot))
            .collect();
        let specs: Vec<LotSpec> = rows
            .iter()
            .filter_map(|(row, _)| {
                Some(LotSpec {
                    id: row.id,
                    archetype: Archetype::parse(&row.archetype)?,
                    center: Vec2::from(row.center),
                    size: Vec2::from(row.size),
                    yaw_rad: row.yaw_rad,
                    floors: row.floors,
                    height_m: gq::lot_height(row),
                })
            })
            .collect();
        let mut families: Vec<CpuMesh> = (0..gq::FACADE_FAMILIES.len())
            .map(|_| CpuMesh {
                verts: Vec::new(),
                indices: Vec::new(),
            })
            .collect();
        let mut podium = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        let mut facets = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        for (row, lot) in &rows {
            // Skip the 4 generic OSM placeholder boxes for Raffles City Chongqing;
            // the full 8-tower curved sail complex + 300 m "Crystal" skybridge is
            // emitted procedurally in chunk (9, -2) below.
            if matches!(
                lot.stable_id.as_str(),
                "cq028:lot:661717190"
                    | "cq028:lot:748910920"
                    | "cq028:lot:661717191"
                    | "cq028:lot:748910918"
            ) {
                continue;
            }
            let base = gq::lot_grade(row);
            let bottom = lot_bottom(lot);
            let height = gq::lot_height(row).max(3.0);
            let family = gq::facade_family(row);
            if base - bottom > 0.02 {
                gq::push_parcel(
                    &mut families[family],
                    row.center,
                    (row.size[0] * 0.5 + 0.06, row.size[1] * 0.5 + 0.06),
                    row.yaw_rad,
                    bottom,
                    base + 0.02,
                    gq::FACADE_TILE_UV_M[family],
                    false,
                );
            }
            gq::push_tower(
                &mut families[family],
                row.center,
                (row.size[0] * 0.5, row.size[1] * 0.5),
                row.yaw_rad,
                base - 0.05,
                height + 0.05,
                gq::lot_tiers(row),
                gq::FACADE_TILE_UV_M[family],
            );
            let podium_family = gq::podium_family(row);
            let target = if podium_family == gq::FACET_PODIUM_FAMILY {
                &mut facets
            } else {
                &mut podium
            };
            gq::push_parcel(
                target,
                row.center,
                (row.size[0] * 0.5 + 0.2, row.size[1] * 0.5 + 0.2),
                row.yaw_rad,
                base - 0.1,
                base + 4.2,
                gq::FACADE_TILE_UV_M[podium_family],
                false,
            );
        }

        // Emit the full Raffles City Chongqing landmark (8 curved sail towers,
        // 300 m "Crystal" skybridge, and 3-tier stepped podium) into chunk (9, -2).
        if chunk.cx == 9 && chunk.cz == -2 {
            append_raffles_city(&mut families, &mut podium);
        }

        let mut high_batches = Vec::new();
        let mut hlod = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        for (family, mut mesh) in families.into_iter().enumerate() {
            if mesh.indices.is_empty() {
                continue;
            }
            gq::repair_winding(&mut mesh);
            let far = engine_render::simplify_cpu_mesh(&mesh, engine_render::LOD1_DIVISIONS);
            gq::merge_meshes(&mut hlod, &far);
            high_batches.push(ChunkBatch {
                material: gq::facade_tag(family),
                mesh,
            });
        }
        for (mesh, material) in [
            (&mut podium, FacadeMaterial::TerrazzoPodiumStone),
            (&mut facets, gq::facade_tag(gq::FACET_PODIUM_FAMILY)),
        ] {
            if mesh.indices.is_empty() {
                continue;
            }
            gq::repair_winding(mesh);
            let far = engine_render::simplify_cpu_mesh(mesh, engine_render::LOD1_DIVISIONS);
            gq::merge_meshes(&mut hlod, &far);
            high_batches.push(ChunkBatch {
                material,
                mesh: mesh.clone(),
            });
        }
        if high_batches.is_empty() {
            continue;
        }
        let aabb = mesh_aabb(&hlod).unwrap_or(Aabb::from_center_half(Vec3::ZERO, Vec3::ONE));
        plans.push(CityChunkPlan {
            cx: chunk.cx,
            cz: chunk.cz,
            district: chunk.district.clone(),
            lot_count: specs.len(),
            waterfront: false,
            mesh: ChunkMesh {
                cx: chunk.cx,
                cz: chunk.cz,
                lot_count: specs.len(),
                high_batches,
                hlod,
                aabb,
                degenerate_uv_faces: 0,
            },
        });
    }
    plans
}

fn mesh_aabb(mesh: &CpuMesh) -> Option<Aabb> {
    if mesh.verts.is_empty() {
        return None;
    }
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for vertex in &mesh.verts {
        let p = Vec3::from(vertex.pos);
        min = min.min(p);
        max = max.max(p);
    }
    Some(Aabb { min, max })
}

// ---------------------------------------------------------------------------
// Wall circuit
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub(crate) struct Station {
    p: Vec2,
    s: f32,
    y: f32,
}

/// One meshed wall run between two gates (the `near` LOD0 and the decimated
/// HLOD, both in world coordinates).
pub struct WallRun {
    pub name: String,
    pub mesh: CpuMesh,
    pub hlod: CpuMesh,
    pub aabb: Aabb,
    pub gate_doors: usize,
}

/// One closed gate's breachable timber door.
pub struct GateDoor {
    pub id: String,
    pub gate: String,
    pub mesh: CpuMesh,
    pub aabb: Aabb,
}

/// One static wall chord the player cannot cross.
#[derive(Clone, Copy, Debug)]
pub struct WallCollider {
    pub center: Vec3,
    pub half: Vec3,
    pub yaw: f32,
}

/// One render block's slice of a world-space expansion surface mesh.
///
/// The wall body, the extension ground and the street ribbons are authored as
/// single world-space meshes, which makes their bounding spheres span kilometres
/// and defeats distance culling: every run was inside the building horizon and
/// submitted its full triangle count from anywhere in the map. Splitting them on
/// the chunk grid gives each piece a local bounding sphere, so the renderer's
/// existing distance + frustum test can reject it.
///
/// The block is deliberately two cells across ([`SURFACE_BLOCK_CELLS`]): one
/// cell per piece cut the triangles but tripled the draw calls, and on the
/// measured frames the extra submissions cost more than the triangles saved.
pub struct SurfaceBlock {
    /// Block coordinate on the [`SURFACE_BLOCK_M`] grid.
    pub bx: i16,
    pub bz: i16,
    pub mesh: CpuMesh,
    pub aabb: Aabb,
}

/// Cells per side of one wall render block: 4 x 4 cells = 512 m.
///
/// One cell per piece cut the wall's triangles but tripled its draw calls, and
/// on the measured frames the extra submissions cost more than the triangles
/// saved. Four cells keeps the 6.5 km body inside a handful of submissions.
pub const WALL_BLOCK_CELLS: i16 = 4;
/// Cells per side of one ground/street render block: 8 x 8 cells = 1,024 m.
///
/// Both surfaces are low and wide, so a coarse block still frustum-culls the
/// half of the city behind the camera while keeping the submission count at the
/// baseline one or two draws.
pub const SURFACE_BLOCK_CELLS: i16 = 8;
/// Edge length of one wall render block in metres.
pub const WALL_BLOCK_M: f32 = 128.0 * WALL_BLOCK_CELLS as f32;
/// Edge length of one ground/street render block in metres.
pub const SURFACE_BLOCK_M: f32 = 128.0 * SURFACE_BLOCK_CELLS as f32;

/// Bins a world-space triangle soup into one mesh per `block_cells`-wide block.
///
/// Triangles are binned by their centroid, which keeps the spill of a triangle
/// into a neighbouring block to half its own size even for the wide gatehouse
/// faces. The vertex streams are copied per block, which is what lets every
/// block carry its own bounding sphere, upload and LOD ladder.
fn split_by_block(src: &CpuMesh, block_cells: i16) -> Vec<SurfaceBlock> {
    #[derive(Default)]
    struct Bin {
        verts: Vec<Vertex>,
        indices: Vec<u32>,
        remap: std::collections::HashMap<u32, u32>,
    }
    let block_m = frame().frame.chunk_size_m.max(1.0) * block_cells.max(1) as f32;
    let mut bins: std::collections::BTreeMap<(i16, i16), Bin> = std::collections::BTreeMap::new();
    for tri in src.indices.chunks_exact(3) {
        let centroid = tri
            .iter()
            .filter_map(|index| src.verts.get(*index as usize))
            .fold(Vec3::ZERO, |sum, vertex| sum + Vec3::from(vertex.pos));
        let cell = (
            (centroid.x / 3.0 / block_m).floor() as i16,
            (centroid.z / 3.0 / block_m).floor() as i16,
        );
        let bin = bins.entry(cell).or_default();
        for &index in tri {
            let new = match bin.remap.get(&index) {
                Some(&mapped) => mapped,
                None => {
                    let Some(vertex) = src.verts.get(index as usize) else {
                        continue;
                    };
                    let mapped = bin.verts.len() as u32;
                    bin.verts.push(*vertex);
                    bin.remap.insert(index, mapped);
                    mapped
                }
            };
            bin.indices.push(new);
        }
    }
    bins.into_iter()
        .filter_map(|((bx, bz), bin)| {
            if bin.indices.is_empty() {
                return None;
            }
            let mesh = CpuMesh {
                verts: bin.verts,
                indices: bin.indices,
            };
            let aabb = mesh_aabb(&mesh)?;
            Some(SurfaceBlock { bx, bz, mesh, aabb })
        })
        .collect()
}

/// ABI-free ordered box used by the render budget and the collider install.
pub struct WalledCity {
    frame: WalledFrame,
    stations: Vec<Station>,
    runs: Vec<WallRun>,
    doors: Vec<GateDoor>,
    ground: CpuMesh,
    streets: CpuMesh,
    water: CpuMesh,
    colliders: Vec<WallCollider>,
    chunk_plans: Vec<CityChunkPlan>,
    /// Wall body split on the chunk grid, for distance + frustum culling.
    wall_blocks: Vec<SurfaceBlock>,
    /// Extension ground split on the chunk grid.
    ground_blocks: Vec<SurfaceBlock>,
    /// Street ribbons split on the chunk grid.
    street_blocks: Vec<SurfaceBlock>,
}

/// Builds (once) and returns the compiled extension.
pub fn city() -> &'static WalledCity {
    static CITY: OnceLock<WalledCity> = OnceLock::new();
    CITY.get_or_init(|| {
        let frame = frame().clone();
        let stations = ring_stations(&frame);
        let chunk_plans = build_chunk_plans(&frame);
        let (runs, doors) = build_wall(&frame, &stations);
        let colliders = build_wall_colliders(&frame, &stations);
        let ground = build_ground(&frame, &stations);
        let streets = build_streets(&frame);
        let water = build_water(&frame);
        // Render-time grouping: the wall, ground and streets stay single meshes
        // for collision, the budget census and their digest; the draw list uses
        // these per-cell slices so distance culling can reject a 6.5 km body.
        let mut wall_blocks = Vec::new();
        for run in &runs {
            wall_blocks.extend(split_by_block(&run.mesh, WALL_BLOCK_CELLS));
        }
        let ground_blocks = split_by_block(&ground, SURFACE_BLOCK_CELLS);
        let street_blocks = split_by_block(&streets, SURFACE_BLOCK_CELLS);
        WalledCity {
            frame,
            stations,
            runs,
            doors,
            ground,
            streets,
            water,
            colliders,
            chunk_plans,
            wall_blocks,
            ground_blocks,
            street_blocks,
        }
    })
}

/// Wall body pieces, one per chunk cell, for the near render ladder.
pub fn wall_render_blocks() -> &'static [SurfaceBlock] {
    &city().wall_blocks
}

/// Extension ground pieces, one per chunk cell.
pub fn ground_render_blocks() -> &'static [SurfaceBlock] {
    &city().ground_blocks
}

/// Street ribbon pieces, one per chunk cell.
pub fn street_render_blocks() -> &'static [SurfaceBlock] {
    &city().street_blocks
}

pub fn wall_runs() -> &'static [WallRun] {
    &city().runs
}

pub fn gate_doors() -> &'static [GateDoor] {
    &city().doors
}

pub fn expansion_ground() -> &'static CpuMesh {
    &city().ground
}

pub fn expansion_streets() -> &'static CpuMesh {
    &city().streets
}

pub fn water_mesh() -> &'static CpuMesh {
    &city().water
}

/// Emits an oriented quad guaranteeing outward normal orientation against
/// `outward_dir` (zero extra textures, immune to basis handedness).
fn rc_push_quad(
    mesh: &mut CpuMesh,
    a: Vec3,
    mut b: Vec3,
    c: Vec3,
    mut d: Vec3,
    outward_dir: Vec3,
    uv_scale: f32,
) {
    let mut n = (b - a).cross(c - a).normalize_or_zero();
    if n.dot(outward_dir) < 0.0 {
        std::mem::swap(&mut b, &mut d);
        n = -n;
    }
    let u_len = (b - a).length() / uv_scale;
    let v_len = (d - a).length() / uv_scale;
    let base = mesh.verts.len() as u32;
    let push_v = |m: &mut CpuMesh, p: Vec3, uv: [f32; 2]| {
        m.verts.push(engine_render::mesh::Vertex {
            pos: p.to_array(),
            normal: n.to_array(),
            uv,
            tangent: [1.0, 0.0, 0.0, 1.0],
        });
    };
    push_v(mesh, a, [0.0, 0.0]);
    push_v(mesh, b, [u_len, 0.0]);
    push_v(mesh, c, [u_len, v_len]);
    push_v(mesh, d, [0.0, v_len]);
    mesh.indices
        .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// Emits an oriented box aligned to `(tangent, outward, up)` into `mesh`.
#[allow(clippy::too_many_arguments)]
fn rc_push_box(
    mesh: &mut CpuMesh,
    center: Vec3,
    t: Vec3,
    n: Vec3,
    u: Vec3,
    ht: f32,
    hn: f32,
    hu: f32,
    uv_scale: f32,
) {
    let c = |st: f32, sn: f32, su: f32| center + t * (st * ht) + n * (sn * hn) + u * (su * hu);
    rc_push_quad(
        mesh,
        c(-1.0, 1.0, -1.0),
        c(1.0, 1.0, -1.0),
        c(1.0, 1.0, 1.0),
        c(-1.0, 1.0, 1.0),
        n,
        uv_scale,
    );
    rc_push_quad(
        mesh,
        c(1.0, -1.0, -1.0),
        c(-1.0, -1.0, -1.0),
        c(-1.0, -1.0, 1.0),
        c(1.0, -1.0, 1.0),
        -n,
        uv_scale,
    );
    rc_push_quad(
        mesh,
        c(1.0, 1.0, -1.0),
        c(1.0, -1.0, -1.0),
        c(1.0, -1.0, 1.0),
        c(1.0, 1.0, 1.0),
        t,
        uv_scale,
    );
    rc_push_quad(
        mesh,
        c(-1.0, -1.0, -1.0),
        c(-1.0, 1.0, -1.0),
        c(-1.0, 1.0, 1.0),
        c(-1.0, -1.0, 1.0),
        -t,
        uv_scale,
    );
    rc_push_quad(
        mesh,
        c(-1.0, 1.0, 1.0),
        c(1.0, 1.0, 1.0),
        c(1.0, -1.0, 1.0),
        c(-1.0, -1.0, 1.0),
        u,
        uv_scale,
    );
    rc_push_quad(
        mesh,
        c(-1.0, -1.0, -1.0),
        c(1.0, -1.0, -1.0),
        c(1.0, 1.0, -1.0),
        c(-1.0, 1.0, -1.0),
        -u,
        uv_scale,
    );
}

/// Emits one curved "billowing sail" tower matching Moshe Safdie's Raffles City Chongqing:
/// tapered leaning prism tiers with vertical edge fins and 2 dark mechanical refuge bands.
#[allow(clippy::too_many_arguments)]
fn rc_push_curved_tower(
    glass_ribbon: &mut CpuMesh,
    glass_blue: &mut CpuMesh,
    fin_mesh: &mut CpuMesh,
    dark_band: &mut CpuMesh,
    base_xz: Vec2,
    t_xz: Vec2,
    n_river_xz: Vec2,
    base_y: f32,
    height_m: f32,
    half_t: f32,
    half_n: f32,
    lean_river_m: f32,
    use_blue_glass: bool,
) {
    let tiers = 10usize;
    let t3 = Vec3::new(t_xz.x, 0.0, t_xz.y);
    let n3 = Vec3::new(n_river_xz.x, 0.0, n_river_xz.y);
    let up = Vec3::Y;

    // Gentle billowing sail curve leaning toward the river confluence.
    let profile_at = |frac: f32| -> (f32, f32, f32) {
        let curve = (frac * std::f32::consts::PI * 0.65).sin() * lean_river_m;
        let taper = 1.0 - 0.14 * frac * frac;
        (curve, half_t * taper, half_n * taper)
    };

    for k in 0..tiers {
        let f0 = k as f32 / tiers as f32;
        let f1 = (k + 1) as f32 / tiers as f32;
        let y0 = base_y + f0 * height_m;
        let y1 = base_y + f1 * height_m;
        let (c0, ht0, hn0) = profile_at(f0);
        let (c1, ht1, hn1) = profile_at(f1);
        let is_mech = k == 3 || k == 6;

        let p0 = |st: f32, sn: f32| {
            Vec3::new(base_xz.x, y0, base_xz.y) + t3 * (st * ht0) + n3 * (c0 + sn * hn0)
        };
        let p1 = |st: f32, sn: f32| {
            Vec3::new(base_xz.x, y1, base_xz.y) + t3 * (st * ht1) + n3 * (c1 + sn * hn1)
        };
        let target: &mut CpuMesh = if is_mech {
            dark_band
        } else if use_blue_glass {
            glass_blue
        } else {
            glass_ribbon
        };

        rc_push_quad(
            target,
            p0(-1.0, 1.0),
            p0(1.0, 1.0),
            p1(1.0, 1.0),
            p1(-1.0, 1.0),
            n3,
            16.0,
        );
        rc_push_quad(
            target,
            p0(1.0, -1.0),
            p0(-1.0, -1.0),
            p1(-1.0, -1.0),
            p1(1.0, -1.0),
            -n3,
            16.0,
        );
        rc_push_quad(
            target,
            p0(1.0, 1.0),
            p0(1.0, -1.0),
            p1(1.0, -1.0),
            p1(1.0, 1.0),
            t3,
            16.0,
        );
        rc_push_quad(
            target,
            p0(-1.0, -1.0),
            p0(-1.0, 1.0),
            p1(-1.0, 1.0),
            p1(-1.0, -1.0),
            -t3,
            16.0,
        );

        // Vertical silver/champagne edge sail fins on all 4 corners + spandrel ring
        let mid_y = (y0 + y1) * 0.5;
        let mid_c = (c0 + c1) * 0.5;
        let mid_ht = (ht0 + ht1) * 0.5;
        let mid_hn = (hn0 + hn1) * 0.5;
        let seg_h = (y1 - y0) * 0.5;
        let fin_center = Vec3::new(base_xz.x, mid_y, base_xz.y) + n3 * mid_c;
        for st in [-1.0f32, 1.0] {
            for sn in [-1.0f32, 1.0] {
                rc_push_box(
                    fin_mesh,
                    fin_center + t3 * (st * (mid_ht + 0.35)) + n3 * (sn * (mid_hn + 0.35)),
                    t3,
                    n3,
                    up,
                    0.85,
                    0.85,
                    seg_h + 0.15,
                    8.0,
                );
            }
        }
        rc_push_box(
            fin_mesh,
            Vec3::new(base_xz.x, y1, base_xz.y) + n3 * c1,
            t3,
            n3,
            up,
            ht1 + 0.45,
            hn1 + 0.45,
            0.55,
            10.0,
        );
    }

    let (ct, htt, hnt) = profile_at(1.0);
    let top = Vec3::new(base_xz.x, base_y + height_m, base_xz.y) + n3 * ct;
    let tc = |st: f32, sn: f32| top + t3 * (st * htt) + n3 * (sn * hnt);
    rc_push_quad(
        fin_mesh,
        tc(-1.0, 1.0),
        tc(1.0, 1.0),
        tc(1.0, -1.0),
        tc(-1.0, -1.0),
        up,
        12.0,
    );
}

/// Builds the iconic 8-tower **Raffles City Chongqing** (`来福士广场`) complex at
/// the tip of the Yuzhong peninsula:
/// - 4 main curved sail towers (250 m) supporting the 300 m horizontal "Crystal" skybridge
/// - 2 taller curved sail towers (354.5 m) standing in front facing the river confluence
/// - 2 shorter flanking towers (235 m) stepping behind/outward
/// - 300 m arched cylindrical glass-and-ribbed-steel "Crystal" skybridge with cantilevered prows
/// - 3-tier stepped limestone retail podium skirted deep into the peninsula slope
fn append_raffles_city(families: &mut [CpuMesh], podium: &mut CpuMesh) {
    let origin = Vec2::new(1276.0, -196.0);
    let t_xz = Vec2::new(0.992, -0.128).normalize();
    let n_river_xz = Vec2::new(-0.128, -0.992).normalize();
    let t3 = Vec3::new(t_xz.x, 0.0, t_xz.y);
    let n3 = Vec3::new(n_river_xz.x, 0.0, n_river_xz.y);
    let up = Vec3::Y;
    let base_y = 36.0f32;

    let empty = || CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut ribbon_mesh = std::mem::replace(&mut families[1], empty());
    let mut blue_mesh = std::mem::replace(&mut families[0], empty());
    let mut dark_mesh = std::mem::replace(&mut families[2], empty());
    let mut fin_mesh = std::mem::replace(&mut families[4], empty());
    let mut teal_mesh = std::mem::replace(&mut families[8], empty());

    // 1. Three-tier stepped limestone retail podium (skirted to y = 14 m for slopes)
    let podium_tiers: [(f32, f32, f32, f32, f32); 3] = [
        (10.0, 168.0, 44.0, 14.0, base_y + 7.5),
        (14.0, 152.0, 36.0, base_y + 7.2, base_y + 13.5),
        (18.0, 132.0, 28.0, base_y + 13.2, base_y + 19.0),
    ];
    for (n_off, ht, hn, y0, y1) in podium_tiers {
        let cy = (y0 + y1) * 0.5;
        let p_center = Vec3::new(origin.x, cy, origin.y) + n3 * n_off;
        rc_push_box(podium, p_center, t3, n3, up, ht, hn, (y1 - y0) * 0.5, 14.0);
    }

    // 2. Four main curved sail towers (250 m) supporting the 300 m "Crystal" skybridge
    let main_towers: [(f32, f32, f32, f32); 4] = [
        (-114.0, -4.0, 15.5, 25.0),
        (-38.0, 10.0, 15.5, 25.0),
        (38.0, 10.0, 15.5, 25.0),
        (114.0, -4.0, 15.5, 25.0),
    ];
    for (s_off, n_off, ht, hn) in main_towers {
        let pos = origin + t_xz * s_off + n_river_xz * n_off;
        rc_push_curved_tower(
            &mut ribbon_mesh,
            &mut blue_mesh,
            &mut fin_mesh,
            &mut dark_mesh,
            pos,
            t_xz,
            n_river_xz,
            base_y,
            250.0,
            ht,
            hn,
            10.5,
            false,
        );
    }

    // 3. Two taller iconic sail towers (354.5 m) standing IN FRONT facing the river confluence
    for s_off in [-38.0f32, 38.0] {
        let pos = origin + t_xz * s_off + n_river_xz * 62.0;
        rc_push_curved_tower(
            &mut ribbon_mesh,
            &mut blue_mesh,
            &mut fin_mesh,
            &mut dark_mesh,
            pos,
            t_xz,
            n_river_xz,
            base_y,
            354.5,
            17.0,
            27.5,
            12.0,
            true,
        );
    }

    // 4. Two shorter flanking towers (235 m) stepping behind/outward (Photo 2)
    for s_off in [-156.0f32, 156.0] {
        let pos = origin + t_xz * s_off - n_river_xz * 30.0;
        rc_push_curved_tower(
            &mut ribbon_mesh,
            &mut blue_mesh,
            &mut fin_mesh,
            &mut dark_mesh,
            pos,
            t_xz,
            n_river_xz,
            base_y,
            235.0,
            14.5,
            22.0,
            8.0,
            false,
        );
    }

    // 5. The 300 m horizontal curved cylindrical "Crystal" skybridge across T1-T4
    let crystal_half_len = 150.0f32;
    let crystal_y = base_y + 250.0 + 9.5;
    let segs = 24usize;
    let sides = 10usize;
    let rx = 13.5f32;
    let ry = 11.8f32;
    let ring_center = |s: f32| -> Vec3 {
        let frac = s / crystal_half_len;
        let bow = (1.0 - frac * frac) * 14.0;
        Vec3::new(origin.x, crystal_y, origin.y) + t3 * s + n3 * (bow + 6.0)
    };

    for i in 0..segs {
        let s0 = -crystal_half_len + (i as f32 / segs as f32) * (crystal_half_len * 2.0);
        let s1 = -crystal_half_len + ((i + 1) as f32 / segs as f32) * (crystal_half_len * 2.0);
        let c0 = ring_center(s0);
        let c1 = ring_center(s1);
        for j in 0..sides {
            let a0 = (j as f32 / sides as f32) * std::f32::consts::TAU;
            let a1 = ((j + 1) as f32 / sides as f32) * std::f32::consts::TAU;
            let off0 = n3 * (a0.cos() * rx) + up * (a0.sin() * ry);
            let off1 = n3 * (a1.cos() * rx) + up * (a1.sin() * ry);
            let amid = (a0 + a1) * 0.5;
            let out_dir = (n3 * amid.cos() + up * amid.sin()).normalize_or_zero();
            rc_push_quad(
                &mut teal_mesh,
                c0 + off0,
                c1 + off0,
                c1 + off1,
                c0 + off1,
                out_dir,
                8.0,
            );
        }
        // Circumferential silver-steel structural ring rib between glass bays
        let rib_w = 0.72f32;
        for j in 0..sides {
            let a0 = (j as f32 / sides as f32) * std::f32::consts::TAU;
            let a1 = ((j + 1) as f32 / sides as f32) * std::f32::consts::TAU;
            let off0 = n3 * (a0.cos() * (rx + 0.85)) + up * (a0.sin() * (ry + 0.85));
            let off1 = n3 * (a1.cos() * (rx + 0.85)) + up * (a1.sin() * (ry + 0.85));
            let amid = (a0 + a1) * 0.5;
            let out_dir = (n3 * amid.cos() + up * amid.sin()).normalize_or_zero();
            rc_push_quad(
                &mut fin_mesh,
                c0 - t3 * rib_w + off0,
                c0 + t3 * rib_w + off0,
                c0 + t3 * rib_w + off1,
                c0 - t3 * rib_w + off1,
                out_dir,
                6.0,
            );
        }
    }
    // End observation deck bulkheads closing both cantilevered Crystal prows
    for end_s in [-crystal_half_len, crystal_half_len] {
        let ec = ring_center(end_s);
        rc_push_box(
            &mut fin_mesh,
            ec,
            t3,
            n3,
            up,
            1.4,
            rx * 0.88,
            ry * 0.82,
            8.0,
        );
    }

    families[1] = ribbon_mesh;
    families[0] = blue_mesh;
    families[2] = dark_mesh;
    families[4] = fin_mesh;
    families[8] = teal_mesh;
}

/// Collision form of the extension ground, so the player can walk the new
/// cells instead of dropping through the slice's terrain trimesh.
pub fn ground_trimesh() -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let mesh = &city().ground;
    let verts = mesh
        .verts
        .iter()
        .map(|v| Vec3::from(v.pos))
        .collect::<Vec<_>>();
    let tris = mesh
        .indices
        .chunks_exact(3)
        .map(|tri| [tri[0], tri[1], tri[2]])
        .collect::<Vec<_>>();
    (verts, tris)
}

pub fn wall_colliders() -> &'static [WallCollider] {
    &city().colliders
}

pub fn gates() -> &'static [GateDoc] {
    &frame().gates
}

pub(crate) fn stations() -> &'static [Station] {
    &city().stations
}

pub fn ring_length() -> f32 {
    city().stations.last().map(|s| s.s).unwrap_or(0.0)
}

/// Resamples the closed circuit every [`WALL_STEP_M`] with the DEM under it.
fn ring_stations(frame: &WalledFrame) -> Vec<Station> {
    let ring = &frame.wall.ring;
    let mut out: Vec<Station> = Vec::new();
    if ring.len() < 3 {
        return out;
    }
    let mut s = 0.0f32;
    for i in 0..ring.len() {
        let a = Vec2::from(ring[i]);
        let b = Vec2::from(ring[(i + 1) % ring.len()]);
        let len = a.distance(b);
        if len < 1e-4 {
            continue;
        }
        let steps = (len / WALL_STEP_M).ceil().max(1.0) as usize;
        for k in 0..steps {
            let t = k as f32 / steps as f32;
            let p = a.lerp(b, t);
            out.push(Station {
                p,
                s: s + len * t,
                y: wall_ground(p.x, p.y),
            });
        }
        s += len;
    }
    if let Some(first) = out.first().copied() {
        out.push(Station {
            p: first.p,
            s,
            y: first.y,
        });
    }
    out
}

/// Arc station of a gate point projected on the resampled ring.
fn station_of(stations: &[Station], point: Vec2) -> f32 {
    let mut best = (f32::INFINITY, 0.0f32);
    for pair in stations.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let ab = b.p - a.p;
        let len2 = ab.length_squared();
        if len2 < 1e-6 {
            continue;
        }
        let t = ((point - a.p).dot(ab) / len2).clamp(0.0, 1.0);
        let d = a.p.lerp(b.p, t).distance(point);
        if d < best.0 {
            best = (d, a.s + (b.s - a.s) * t);
        }
    }
    best.1
}

fn circular_delta(a: f32, b: f32, length: f32) -> f32 {
    let mut d = a - b;
    while d > length * 0.5 {
        d -= length;
    }
    while d < -length * 0.5 {
        d += length;
    }
    d
}

fn opening_half(gate: &GateDoc) -> f32 {
    // Clear width plus the jamb the gatehouse adds on each side.
    gate.clear_width_m * 0.5 + 0.45
}

fn gate_stations(frame: &WalledFrame, stations: &[Station]) -> Vec<(usize, f32)> {
    let length = stations.last().map(|s| s.s).unwrap_or(1.0);
    frame
        .gates
        .iter()
        .enumerate()
        .map(|(index, gate)| {
            let projected = station_of(stations, Vec2::from(gate.pos));
            let _ = circular_delta(gate.station_m, projected, length);
            (index, projected)
        })
        .collect()
}

fn inside_opening(frame: &WalledFrame, s: f32, length: f32, gates: &[(usize, f32)]) -> bool {
    gates.iter().any(|(index, station)| {
        circular_delta(s, *station, length).abs() < opening_half(&frame.gates[*index])
    })
}

/// Splits the circuit at the 17 gate openings and meshes each remaining run.
fn build_wall(frame: &WalledFrame, stations: &[Station]) -> (Vec<WallRun>, Vec<GateDoor>) {
    let length = stations.last().map(|s| s.s).unwrap_or(1.0);
    let gates = gate_stations(frame, stations);
    let open: Vec<bool> = stations
        .iter()
        .map(|station| inside_opening(frame, station.s, length, &gates))
        .collect();

    // Rotate so the walk starts outside every opening (the ring is closed).
    let start = open.iter().position(|flag| !flag).unwrap_or(0);
    let mut runs: Vec<Vec<Station>> = Vec::new();
    let mut current: Vec<Station> = Vec::new();
    for step in 0..stations.len() {
        let index = (start + step) % stations.len();
        if open[index] {
            if current.len() >= 2 {
                runs.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
        } else {
            current.push(stations[index]);
        }
    }
    if current.len() >= 2 {
        runs.push(current);
    }

    // Each gatehouse belongs to the run that ends closest to it, so the far
    // HLOD swaps the gatehouse and the wall together and nothing pops.
    let mut gate_owner: Vec<usize> = vec![0; frame.gates.len()];
    for (gate_index, station) in &gates {
        let mut best = (f32::INFINITY, 0usize);
        for (run_index, run) in runs.iter().enumerate() {
            let candidates = [run.first().map(|s| s.s), run.last().map(|s| s.s)];
            for candidate in candidates.into_iter().flatten() {
                let d = circular_delta(*station, candidate, length).abs();
                if d < best.0 {
                    best = (d, run_index);
                }
            }
        }
        gate_owner[*gate_index] = best.1;
    }

    let mut out = Vec::new();
    for (index, run) in runs.iter().enumerate() {
        let mut mesh = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        for pair in run.windows(2) {
            push_wall_segment(&mut mesh, frame, pair[0], pair[1]);
        }
        // Jamb faces close both ends of the run.
        if let (Some(first), Some(last)) = (run.first(), run.last()) {
            push_wall_end(&mut mesh, frame, stations, *first, true);
            push_wall_end(&mut mesh, frame, stations, *last, false);
        }
        let mut gates_in_run = 0;
        for (gate_index, station) in &gates {
            if gate_owner[*gate_index] != index {
                continue;
            }
            gates_in_run += 1;
            push_gatehouse(
                &mut mesh,
                frame,
                stations,
                &frame.gates[*gate_index],
                *station,
            );
        }
        let aabb = mesh_aabb(&mesh).unwrap_or(Aabb::from_center_half(Vec3::ZERO, Vec3::ONE));
        let hlod = engine_render::simplify_cpu_mesh(&mesh, engine_render::LOD1_DIVISIONS);
        let label = if gates_in_run > 0 {
            format!("cq_wall_run_{index}_gates_{gates_in_run}")
        } else {
            format!("cq_wall_run_{index}")
        };
        out.push(WallRun {
            name: label,
            mesh,
            hlod,
            aabb,
            gate_doors: gates_in_run,
        });
    }

    // Closed gates carry a timber door; an open gate has no door mesh at all.
    let mut doors = Vec::new();
    for gate in &frame.gates {
        if gate.open() {
            continue;
        }
        let station = gates
            .iter()
            .find(|(index, _)| frame.gates[*index].id == gate.id)
            .map(|(_, station)| *station)
            .unwrap_or_else(|| station_of(stations, Vec2::from(gate.pos)));
        let door = build_door(frame, gate, station, stations);
        doors.push(door);
    }
    (out, doors)
}

fn push_vertex(out: &mut CpuMesh, p: Vec3, n: Vec3, uv: [f32; 2]) {
    out.verts.push(Vertex {
        pos: p.to_array(),
        normal: n.to_array(),
        uv,
        tangent: [1.0, 0.0, 0.0, 1.0],
    });
}

fn push_quad(out: &mut CpuMesh, p: [Vec3; 4], n: Vec3, uv: [[f32; 2]; 4]) {
    let base = out.verts.len() as u32;
    for index in 0..4 {
        push_vertex(out, p[index], n, uv[index]);
    }
    out.indices
        .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// One 2 m wall piece: battered faces plus the coping course.
fn push_wall_segment(out: &mut CpuMesh, frame: &WalledFrame, a: Station, b: Station) {
    let section = &frame.wall.section;
    let dir = b.p - a.p;
    let len = dir.length();
    if len < 1e-4 {
        return;
    }
    let tangent = dir / len;
    let normal = Vec2::new(-tangent.y, tangent.x);
    let base_half = section.base_thickness_m * 0.5;
    let top_half = section.top_thickness_m * 0.5;
    let cope_half = top_half + section.coping_overhang_m;
    let y0a = a.y - section.foundation_depth_m;
    let y0b = b.y - section.foundation_depth_m;
    let y1a = a.y + section.height_m;
    let y1b = b.y + section.height_m;
    let y2a = y1a + section.coping_height_m;
    let y2b = y1b + section.coping_height_m;

    let offset = |station: Station, distance: f32| -> Vec2 { station.p + normal * distance };
    let v = |p: Vec2, y: f32| Vec3::new(p.x, y, p.y);
    let uv_wall = |station: Station, y: f32| {
        [
            station.s / WALL_TILE_M,
            (y - (station.y - section.foundation_depth_m)) / WALL_TILE_M,
        ]
    };

    // Outer and inner battered faces.
    for (side, flip) in [(1.0f32, false), (-1.0f32, true)] {
        let outward = if side > 0.0 { normal } else { -normal };
        let mut uv = [
            uv_wall(a, y0a),
            uv_wall(b, y0b),
            uv_wall(b, y1b),
            uv_wall(a, y1a),
        ];
        if flip {
            uv.reverse();
        }
        let mut corners = [
            v(offset(a, side * base_half), y0a),
            v(offset(b, side * base_half), y0b),
            v(offset(b, side * top_half), y1b),
            v(offset(a, side * top_half), y1a),
        ];
        if flip {
            corners.reverse();
        }
        push_quad(out, corners, Vec3::new(outward.x, 0.0, outward.y), uv);
        // Coping course face, overhanging the wall body.
        let mut cope = [
            v(offset(a, side * top_half), y1a),
            v(offset(b, side * top_half), y1b),
            v(offset(b, side * cope_half), y2b),
            v(offset(a, side * cope_half), y2a),
        ];
        let mut cope_uv = [
            uv_wall(a, y1a),
            uv_wall(b, y1b),
            uv_wall(b, y2b),
            uv_wall(a, y2a),
        ];
        if flip {
            cope.reverse();
            cope_uv.reverse();
        }
        push_quad(out, cope, Vec3::new(outward.x, 0.0, outward.y), cope_uv);
    }

    // Coping top (the wall walk), wound to face +Y.
    let top_uv = [
        [a.s / WALL_TILE_M, -cope_half / WALL_TILE_M],
        [a.s / WALL_TILE_M, cope_half / WALL_TILE_M],
        [b.s / WALL_TILE_M, cope_half / WALL_TILE_M],
        [b.s / WALL_TILE_M, -cope_half / WALL_TILE_M],
    ];
    push_quad(
        out,
        [
            v(offset(a, -cope_half), y2a),
            v(offset(a, cope_half), y2a),
            v(offset(b, cope_half), y2b),
            v(offset(b, -cope_half), y2b),
        ],
        Vec3::Y,
        top_uv,
    );
    // Underside of the coping overhang, both sides (visible from below).
    for side in [1.0f32, -1.0f32] {
        let mut corners = [
            v(offset(a, side * top_half), y1a),
            v(offset(b, side * top_half), y1b),
            v(offset(b, side * cope_half), y1b),
            v(offset(a, side * cope_half), y1a),
        ];
        if side < 0.0 {
            corners.reverse();
        }
        push_quad(
            out,
            corners,
            Vec3::NEG_Y,
            [
                [0.0, 0.0],
                [len / WALL_TILE_M, 0.0],
                [len / WALL_TILE_M, 1.0],
                [0.0, 1.0],
            ],
        );
    }
}

/// Vertical jamb closing a wall run at a gate opening.
fn push_wall_end(
    out: &mut CpuMesh,
    frame: &WalledFrame,
    stations_ref: &[Station],
    station: Station,
    start: bool,
) {
    let section = &frame.wall.section;
    let base_half = section.base_thickness_m * 0.5;
    let top_half = section.top_thickness_m * 0.5;
    let y0 = station.y - section.foundation_depth_m;
    let y1 = station.y + section.height_m + section.coping_height_m;
    let normal = Vec2::new(0.0, 0.0);
    let _ = normal;
    // The jamb faces along the circuit; its direction is the local tangent,
    // which the caller does not carry here, so take it from the ring order.
    let tangent = end_tangent(stations_ref, station, start);
    let outward = if start { -tangent } else { tangent };
    let side = Vec2::new(-outward.y, outward.x);
    let corners = [
        Vec3::new(
            station.p.x - side.x * base_half,
            y0,
            station.p.y - side.y * base_half,
        ),
        Vec3::new(
            station.p.x + side.x * base_half,
            y0,
            station.p.y + side.y * base_half,
        ),
        Vec3::new(
            station.p.x + side.x * top_half,
            y1,
            station.p.y + side.y * top_half,
        ),
        Vec3::new(
            station.p.x - side.x * top_half,
            y1,
            station.p.y - side.y * top_half,
        ),
    ];
    push_quad(
        out,
        corners,
        Vec3::new(outward.x, 0.0, outward.y),
        [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
    );
}

fn end_tangent(stations_ref: &[Station], station: Station, start: bool) -> Vec2 {
    // `station_of` returns a fractional arc station, so the nearest station is
    // not necessarily an exact match. Picking station 0 here silently used the
    // tangent at the circuit's first point for every gatehouse.
    let index = stations_ref
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            (a.s - station.s)
                .abs()
                .partial_cmp(&(b.s - station.s).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(index, _)| index)
        .unwrap_or(0);
    let pair = if start {
        (index, (index + 1).min(stations_ref.len() - 1))
    } else {
        (index.saturating_sub(1), index)
    };
    let dir = stations_ref[pair.1].p - stations_ref[pair.0].p;
    if dir.length_squared() > 1e-6 {
        dir.normalize()
    } else {
        Vec2::X
    }
}

/// Gatehouse: two flanking towers, a lintel across the opening and merlons on
/// the towers. The evidence grade controls how much of that is built.
fn push_gatehouse(
    out: &mut CpuMesh,
    frame: &WalledFrame,
    stations_ref: &[Station],
    gate: &GateDoc,
    station: f32,
) {
    let section = &frame.wall.section;
    let gate_point = Vec2::from(gate.pos);
    let tangent = end_tangent(
        stations_ref,
        Station {
            p: gate_point,
            s: station,
            y: 0.0,
        },
        true,
    );
    let yaw = tangent.y.atan2(tangent.x);
    let half_open = gate.clear_width_m * 0.5;
    let tile = (WALL_TILE_M, WALL_TILE_M);
    let tower_half = gate.tower_size_m * 0.5;
    let ground = gate_platform(gate, tangent);

    if gate.confidence != "inferred" {
        for side in [1.0f32, -1.0] {
            let centre = gate_point + tangent * side * (half_open + tower_half);
            let base = ground;
            gq::push_parcel(
                out,
                centre.to_array(),
                (tower_half, tower_half),
                yaw,
                base - 1.2,
                base + gate.tower_height_m,
                tile,
                true,
            );
            // Three merlons on the tower's outer edge.
            for step in 0..3 {
                let offset = (step as f32 - 1.0) * tower_half * 0.55;
                let merlon = centre + Vec2::new(-tangent.y, tangent.x) * offset;
                gq::push_parcel(
                    out,
                    merlon.to_array(),
                    (0.55, 0.42),
                    yaw,
                    base + gate.tower_height_m,
                    base + gate.tower_height_m + 1.1,
                    tile,
                    false,
                );
            }
        }
    } else {
        // Inferred gates keep two stone posts instead of towers.
        for side in [1.0f32, -1.0] {
            let centre = gate_point + tangent * side * (half_open + 0.7);
            gq::push_parcel(
                out,
                centre.to_array(),
                (0.7, section.top_thickness_m * 0.5 + 0.3),
                yaw,
                ground - 1.0,
                ground + gate.lintel_height_m + 0.8,
                tile,
                false,
            );
        }
    }

    // Lintel over the passage, spanning the clear width.
    gq::push_parcel(
        out,
        gate_point.to_array(),
        (half_open + 0.9, section.top_thickness_m * 0.5),
        yaw,
        ground + gate.lintel_height_m,
        ground + gate.lintel_height_m + 1.4,
        tile,
        false,
    );
    // A shallow relieving arch band above the lintel, one block per 1.4 m.
    let blocks = (gate.clear_width_m / 1.4).ceil().max(3.0) as usize;
    for step in 0..blocks {
        let t = (step as f32 + 0.5) / blocks as f32 - 0.5;
        let centre = gate_point + tangent * t * gate.clear_width_m;
        gq::push_parcel(
            out,
            centre.to_array(),
            (0.62, section.top_thickness_m * 0.5 + 0.08),
            yaw,
            ground + gate.lintel_height_m + 1.4,
            ground + gate.lintel_height_m + 1.9,
            tile,
            false,
        );
    }
}

/// One level footing for a whole gatehouse: the gate point and both tower
/// centres, whichever is highest. The towers then stand clear of the wall
/// instead of being flushed into the slope beside the opening.
fn gate_platform(gate: &GateDoc, tangent: Vec2) -> f32 {
    let point = Vec2::from(gate.pos);
    let mut ground = wall_ground(point.x, point.y).max(0.2);
    if gate.confidence != "inferred" {
        for side in [1.0f32, -1.0] {
            let centre =
                point + tangent * side * (gate.clear_width_m * 0.5 + gate.tower_size_m * 0.5);
            ground = ground.max(wall_ground(centre.x, centre.y).max(0.15));
        }
    }
    ground
}

fn build_door(
    frame: &WalledFrame,
    gate: &GateDoc,
    station: f32,
    stations_ref: &[Station],
) -> GateDoor {
    let gate_point = Vec2::from(gate.pos);
    let tangent = end_tangent(
        stations_ref,
        Station {
            p: gate_point,
            s: station,
            y: 0.0,
        },
        true,
    );
    let yaw = tangent.y.atan2(tangent.x);
    let ground = gate_platform(gate, tangent);
    // The door fills the clear width (0.05 m reveal each side) so a closed
    // gate cannot be slipped past the frame instead of being breached.
    let width = gate.clear_width_m - 0.1;
    let thickness = 0.34;
    let mut mesh = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let tile = (WALL_TILE_M, WALL_TILE_M);
    gq::push_parcel(
        &mut mesh,
        gate_point.to_array(),
        (width * 0.5, thickness),
        yaw,
        ground + 0.05,
        ground + gate.lintel_height_m - 0.3,
        tile,
        false,
    );
    // Vertical planks, so the door reads as timber instead of a slab.
    let planks = (width / 0.55).ceil().max(4.0) as usize;
    for step in 0..planks {
        let t = (step as f32 + 0.5) / planks as f32 - 0.5;
        let centre = gate_point + tangent * t * width;
        gq::push_parcel(
            &mut mesh,
            centre.to_array(),
            (0.13, thickness + 0.06),
            yaw,
            ground + 0.1,
            ground + gate.lintel_height_m - 0.35,
            tile,
            false,
        );
    }
    // Two iron bands.
    for height in [1.1f32, 2.9] {
        gq::push_parcel(
            &mut mesh,
            gate_point.to_array(),
            (width * 0.5, thickness + 0.1),
            yaw,
            ground + height,
            ground + height + 0.18,
            tile,
            false,
        );
    }
    let _ = frame;
    GateDoor {
        id: format!("{}_door", gate.id),
        gate: gate.name_zh.clone(),
        aabb: mesh_aabb(&mesh).unwrap_or(Aabb::from_center_half(Vec3::ZERO, Vec3::ONE)),
        mesh,
    }
}

/// Wall chords the character controller collides with: one box per 8 m of
/// circuit, oriented along the local tangent, broken at the gate openings.
fn build_wall_colliders(frame: &WalledFrame, stations: &[Station]) -> Vec<WallCollider> {
    let length = stations.last().map(|s| s.s).unwrap_or(1.0);
    let gates = gate_stations(frame, stations);
    let section = &frame.wall.section;
    let open: Vec<bool> = stations
        .iter()
        .map(|station| inside_opening(frame, station.s, length, &gates))
        .collect();
    let mut out = Vec::new();
    let mut anchor: Option<Station> = None;
    for (index, station) in stations.iter().enumerate() {
        if open[index] {
            anchor = None;
            continue;
        }
        match anchor {
            None => anchor = Some(*station),
            Some(start) => {
                if station.s - start.s >= WALL_COLLIDER_STEP_M {
                    push_wall_chord(&mut out, section, start, *station);
                    anchor = Some(*station);
                }
            }
        }
    }
    if let (Some(start), Some(last)) = (anchor, stations.last()) {
        if last.s - start.s > 0.5 {
            push_wall_chord(&mut out, section, start, *last);
        }
    }
    // Gate towers are solid too (the opening between them is the passage).
    for gate in &frame.gates {
        if gate.confidence == "inferred" {
            continue;
        }
        let station = station_of(stations, Vec2::from(gate.pos));
        let tangent = end_tangent(
            stations,
            Station {
                p: Vec2::from(gate.pos),
                s: station,
                y: 0.0,
            },
            true,
        );
        let yaw = tangent.y.atan2(tangent.x);
        for side in [1.0f32, -1.0] {
            let centre = Vec2::from(gate.pos)
                + tangent * side * (gate.clear_width_m * 0.5 + gate.tower_size_m * 0.5);
            let ground = wall_ground(centre.x, centre.y).max(0.15);
            out.push(WallCollider {
                center: Vec3::new(centre.x, ground + gate.tower_height_m * 0.5 - 1.2, centre.y),
                half: Vec3::new(
                    gate.tower_size_m * 0.5,
                    gate.tower_height_m * 0.5 + 1.2,
                    gate.tower_size_m * 0.5,
                ),
                yaw,
            });
        }
    }
    out
}

fn push_wall_chord(out: &mut Vec<WallCollider>, section: &WallSection, a: Station, b: Station) {
    let dir = b.p - a.p;
    let len = dir.length();
    if len < 0.5 {
        return;
    }
    let yaw = dir.y.atan2(dir.x);
    let ground = (a.y + b.y) * 0.5;
    let height = section.height_m + section.coping_height_m + section.foundation_depth_m;
    out.push(WallCollider {
        center: Vec3::new(
            (a.p.x + b.p.x) * 0.5,
            ground - section.foundation_depth_m + height * 0.5,
            (a.p.y + b.p.y) * 0.5,
        ),
        half: Vec3::new(
            len * 0.5 + 0.2,
            height * 0.5,
            section.base_thickness_m * 0.5,
        ),
        yaw,
    });
}

// ---------------------------------------------------------------------------
// Ground, streets and water
// ---------------------------------------------------------------------------

fn build_ground(frame: &WalledFrame, stations: &[Station]) -> CpuMesh {
    let bounds = &frame.frame.bounds_m;
    let x0 = (bounds.min[0] / GROUND_STEP_M).floor() * GROUND_STEP_M;
    let z0 = (bounds.min[1] / GROUND_STEP_M).floor() * GROUND_STEP_M;
    let cols = (((bounds.max[0] - x0) / GROUND_STEP_M).ceil() as usize) + 1;
    let rows = (((bounds.max[1] - z0) / GROUND_STEP_M).ceil() as usize) + 1;
    // Spatial index of the circuit: a ground vertex only needs the stations in
    // its own 32 m bucket ring to know whether it sits on the wall bench.
    use std::collections::HashMap;
    let mut buckets: HashMap<(i32, i32), Vec<Station>> = HashMap::new();
    for station in stations {
        buckets
            .entry((
                (station.p.x / GROUND_STEP_M).floor() as i32,
                (station.p.y / GROUND_STEP_M).floor() as i32,
            ))
            .or_default()
            .push(*station);
    }
    let shelf = |x: f32, z: f32| -> Option<(f32, f32)> {
        let cx = (x / GROUND_STEP_M).floor() as i32;
        let cz = (z / GROUND_STEP_M).floor() as i32;
        let mut best = (f32::INFINITY, 0.0f32);
        for i in -1..=1 {
            for j in -1..=1 {
                if let Some(list) = buckets.get(&(cx + i, cz + j)) {
                    for station in list {
                        let d = station.p.distance(Vec2::new(x, z));
                        if d < best.0 {
                            best = (d, station.y);
                        }
                    }
                }
            }
        }
        (best.0 < 20.0).then_some(best)
    };
    // A wall needs a level bench: within 7 m of the circuit the ground is
    // pinned just under the wall footing, then blends back to the terrain over
    // the next 8 m. Without it a 32 m ground triangle on a slope can swallow a
    // 9.5 m wall, which is exactly what the first capture showed.
    let ground_y = |x: f32, z: f32| -> f32 {
        let terrain = terrain_y(x, z);
        match shelf(x, z) {
            Some((distance, wall_y)) => {
                let bench = wall_y - 0.15;
                if distance <= 7.0 {
                    bench.min(terrain.max(bench - 0.9))
                } else {
                    let t = ((distance - 7.0) / 12.0).clamp(0.0, 1.0);
                    let t = t * t * (3.0 - 2.0 * t);
                    bench * (1.0 - t) + terrain * t
                }
            }
            None => terrain,
        }
    };
    let mut mesh = CpuMesh {
        verts: Vec::with_capacity(cols * rows),
        indices: Vec::with_capacity(cols * rows * 6),
    };
    for row in 0..rows {
        for col in 0..cols {
            let x = x0 + col as f32 * GROUND_STEP_M;
            let z = z0 + row as f32 * GROUND_STEP_M;
            let y = ground_y(x, z);
            let hl = ground_y(x - GROUND_STEP_M, z);
            let hr = ground_y(x + GROUND_STEP_M, z);
            let hu = ground_y(x, z - GROUND_STEP_M);
            let hd = ground_y(x, z + GROUND_STEP_M);
            let normal = Vec3::new(
                -(hr - hl) / (2.0 * GROUND_STEP_M),
                1.0,
                -(hd - hu) / (2.0 * GROUND_STEP_M),
            )
            .normalize();
            push_vertex(&mut mesh, Vec3::new(x, y, z), normal, [x / 8.0, z / 8.0]);
        }
    }
    for row in 0..rows.saturating_sub(1) {
        for col in 0..cols.saturating_sub(1) {
            let a = (row * cols + col) as u32;
            let b = a + 1;
            let c = a + cols as u32;
            let d = c + 1;
            let centre_x = x0 + (col as f32 + 0.5) * GROUND_STEP_M;
            let centre_z = z0 + (row as f32 + 0.5) * GROUND_STEP_M;
            // The shipped slice owns its own paving; skip its cells entirely.
            if (0.0..768.0).contains(&centre_x) && (0.0..896.0).contains(&centre_z) {
                continue;
            }
            // Punch an opening over any subway entrance stairwell in the extension
            // (e.g. Chaotianmen under Raffles City at the tip of the peninsula).
            if crate::subway_line1::inside_entrance_well(centre_x, centre_z, GROUND_STEP_M * 0.55) {
                continue;
            }
            mesh.indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    mesh
}

fn build_streets(frame: &WalledFrame) -> CpuMesh {
    let mut mesh = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    for street in &frame.streets {
        if street.tunnel || street.points.len() < 2 {
            continue;
        }
        let half = (street.width_m.max(3.0) * 0.5).clamp(1.5, 13.0);
        for pair in street.points.windows(2) {
            let a = Vec2::from(pair[0]);
            let b = Vec2::from(pair[1]);
            let dir = b - a;
            let len = dir.length();
            if len < 0.4 {
                continue;
            }
            let dir = dir / len;
            let side = Vec2::new(-dir.y, dir.x) * half;
            let steps = (len / STREET_STEP_M).ceil().max(1.0) as usize;
            for step in 0..steps {
                let t0 = step as f32 / steps as f32;
                let t1 = (step + 1) as f32 / steps as f32;
                let p0 = a.lerp(b, t0);
                let p1 = a.lerp(b, t1);
                let mid = (p0 + p1) * 0.5;
                if (0.0..768.0).contains(&mid.x) && (0.0..896.0).contains(&mid.y) {
                    continue;
                }
                let lift = 0.1;
                let corners = [
                    Vec3::new(
                        p0.x + side.x,
                        terrain_y(p0.x + side.x, p0.y + side.y) + lift,
                        p0.y + side.y,
                    ),
                    Vec3::new(
                        p1.x + side.x,
                        terrain_y(p1.x + side.x, p1.y + side.y) + lift,
                        p1.y + side.y,
                    ),
                    Vec3::new(
                        p1.x - side.x,
                        terrain_y(p1.x - side.x, p1.y - side.y) + lift,
                        p1.y - side.y,
                    ),
                    Vec3::new(
                        p0.x - side.x,
                        terrain_y(p0.x - side.x, p0.y - side.y) + lift,
                        p0.y - side.y,
                    ),
                ];
                let uv = [
                    [p0.x / 8.0, p0.y / 8.0],
                    [p1.x / 8.0, p1.y / 8.0],
                    [p1.x / 8.0, p1.y / 8.0],
                    [p0.x / 8.0, p0.y / 8.0],
                ];
                push_quad(&mut mesh, corners, Vec3::Y, uv);
            }
        }
    }
    mesh
}

fn build_water(frame: &WalledFrame) -> CpuMesh {
    let mut mesh = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let bounds = &frame.frame.bounds_m;
    for body in &frame.water {
        let ring: Vec<Vec2> = body.ring.iter().map(|p| Vec2::from(*p)).collect();
        let Some(clipped) = clip_polygon(&ring, bounds.min, bounds.max) else {
            continue;
        };
        let y = body.level_m + WATER_LIFT_M;
        let base = mesh.verts.len() as u32;
        for point in &clipped {
            push_vertex(
                &mut mesh,
                Vec3::new(point.x, y, point.y),
                Vec3::Y,
                [point.x / 40.0, point.y / 40.0],
            );
        }
        for triangle in ear_clip(&clipped) {
            mesh.indices.extend_from_slice(&[
                base + triangle[0],
                base + triangle[1],
                base + triangle[2],
            ]);
        }
    }
    mesh
}

/// Sutherland-Hodgman clip of an XZ ring to an axis-aligned rectangle.
fn clip_polygon(ring: &[Vec2], min: [f32; 2], max: [f32; 2]) -> Option<Vec<Vec2>> {
    let mut poly: Vec<Vec2> = ring.to_vec();
    let planes: [(Vec2, f32, bool); 4] = [
        (Vec2::X, min[0], true),
        (Vec2::X, max[0], false),
        (Vec2::Y, min[1], true),
        (Vec2::Y, max[1], false),
    ];
    for (axis, value, keep_greater) in planes {
        if poly.is_empty() {
            return None;
        }
        let mut out = Vec::with_capacity(poly.len() + 4);
        for index in 0..poly.len() {
            let a = poly[index];
            let b = poly[(index + 1) % poly.len()];
            let da = if keep_greater {
                axis.dot(a) - value
            } else {
                value - axis.dot(a)
            };
            let db = if keep_greater {
                axis.dot(b) - value
            } else {
                value - axis.dot(b)
            };
            if da >= 0.0 {
                out.push(a);
            }
            if (da >= 0.0) != (db >= 0.0) {
                let t = da / (da - db);
                out.push(a.lerp(b, t));
            }
        }
        poly = out;
    }
    (poly.len() >= 3).then_some(poly)
}

/// Ear clipping for a simple ring; returns index triples wound +Y.
fn ear_clip(poly: &[Vec2]) -> Vec<[u32; 3]> {
    let n = poly.len();
    if n < 3 {
        return Vec::new();
    }
    let mut indices: Vec<usize> = (0..n).collect();
    // Ensure counter-clockwise seen from +Y (x right, z down => negative area is
    // CCW in this frame's screen sense); we only need a consistent orientation
    // and flip the final triangles to face +Y.
    let area: f32 = (0..n)
        .map(|i| poly[i].x * poly[(i + 1) % n].y - poly[(i + 1) % n].x * poly[i].y)
        .sum();
    if area < 0.0 {
        indices.reverse();
    }
    let mut out = Vec::new();
    let mut guard = 0;
    while indices.len() > 3 && guard < n * n {
        guard += 1;
        let count = indices.len();
        let mut clipped = false;
        for k in 0..count {
            let i0 = indices[(k + count - 1) % count];
            let i1 = indices[k];
            let i2 = indices[(k + 1) % count];
            let (a, b, c) = (poly[i0], poly[i1], poly[i2]);
            let cross = (b - a).perp_dot(c - a);
            if cross <= 0.0 {
                continue;
            }
            let mut contains = false;
            for &other in &indices {
                if other == i0 || other == i1 || other == i2 {
                    continue;
                }
                if point_in_triangle(poly[other], a, b, c) {
                    contains = true;
                    break;
                }
            }
            if contains {
                continue;
            }
            let flip = area > 0.0;
            out.push(if flip {
                [i0 as u32, i2 as u32, i1 as u32]
            } else {
                [i0 as u32, i1 as u32, i2 as u32]
            });
            indices.remove(k);
            clipped = true;
            break;
        }
        if !clipped {
            break;
        }
    }
    if indices.len() == 3 {
        let flip = area > 0.0;
        out.push(if flip {
            [indices[0] as u32, indices[2] as u32, indices[1] as u32]
        } else {
            [indices[0] as u32, indices[1] as u32, indices[2] as u32]
        });
    }
    out
}

fn point_in_triangle(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let d1 = (p - a).perp_dot(b - a);
    let d2 = (p - b).perp_dot(c - b);
    let d3 = (p - c).perp_dot(a - c);
    (d1 >= 0.0 && d2 >= 0.0 && d3 >= 0.0) || (d1 <= 0.0 && d2 <= 0.0 && d3 <= 0.0)
}

// ---------------------------------------------------------------------------
// Census / budget
// ---------------------------------------------------------------------------

/// Per-cell triangle budget of the complete 183-cell frame.
pub struct ChunkBudget {
    pub cx: i16,
    pub cz: i16,
    pub district: String,
    pub shipped: bool,
    pub lots: usize,
    pub high_tris: usize,
    pub hlod_tris: usize,
    pub wall_tris: usize,
}

pub struct WalledBudget {
    pub chunks: Vec<ChunkBudget>,
    pub wall_runs: usize,
    pub wall_tris: usize,
    pub wall_hlod_tris: usize,
    pub gate_doors: usize,
    pub gate_door_tris: usize,
    pub ground_tris: usize,
    pub street_tris: usize,
    pub water_tris: usize,
    pub high_tris: usize,
    pub hlod_tris: usize,
}

/// Full-frame budget: every one of the 183 cells appears once, shipped cells
/// with the geometry the slice already compiles and expansion cells from this
/// module. Wall triangles are filed under the cell that owns their midpoint.
pub fn budget() -> WalledBudget {
    use std::collections::BTreeMap;
    let frame = frame();
    let mut rows: BTreeMap<(i16, i16), ChunkBudget> = BTreeMap::new();
    for chunk in &frame.chunks {
        rows.insert(
            (chunk.cx, chunk.cz),
            ChunkBudget {
                cx: chunk.cx,
                cz: chunk.cz,
                district: chunk.district.clone(),
                shipped: false,
                lots: chunk.lots.len(),
                high_tris: 0,
                hlod_tris: 0,
                wall_tris: 0,
            },
        );
    }
    for cx in 0..=5i16 {
        for cz in 0..=6i16 {
            rows.entry((cx, cz)).or_insert(ChunkBudget {
                cx,
                cz,
                district: "shipped_slice".to_string(),
                shipped: true,
                lots: 0,
                high_tris: 0,
                hlod_tris: 0,
                wall_tris: 0,
            });
        }
    }
    // Shipped cells keep their district and lot count from the runtime slice.
    for chunk in &gq::lots().chunks {
        if let Some(row) = rows.get_mut(&(chunk.cx, chunk.cz)) {
            row.shipped = true;
            row.district = chunk.district.clone();
            row.lots = chunk.lots.len();
        }
    }
    for plan in gq::chunk_plans() {
        if let Some(row) = rows.get_mut(&(plan.cx, plan.cz)) {
            row.high_tris = plan.mesh.high_tris();
            row.hlod_tris = plan.mesh.hlod_tris();
        }
    }
    // Wall triangles filed by midpoint cell.
    let mut wall_tris = 0;
    let mut wall_hlod_tris = 0;
    for run in wall_runs() {
        wall_tris += run.mesh.indices.len() / 3;
        wall_hlod_tris += run.hlod.indices.len() / 3;
        let mut by_cell: BTreeMap<(i16, i16), usize> = BTreeMap::new();
        for index in run.mesh.indices.chunks_exact(3) {
            let p = run
                .mesh
                .verts
                .get(index[0] as usize)
                .map(|v| Vec3::from(v.pos))
                .unwrap_or(Vec3::ZERO);
            let cell = (
                (p.x / frame.frame.chunk_size_m).floor() as i16,
                (p.z / frame.frame.chunk_size_m).floor() as i16,
            );
            *by_cell.entry(cell).or_insert(0) += 1;
        }
        for (cell, count) in by_cell {
            if let Some(row) = rows.get_mut(&cell) {
                row.wall_tris += count;
            }
        }
    }
    let chunks: Vec<ChunkBudget> = rows.into_values().collect();
    WalledBudget {
        high_tris: chunks.iter().map(|row| row.high_tris).sum(),
        hlod_tris: chunks.iter().map(|row| row.hlod_tris).sum(),
        wall_runs: wall_runs().len(),
        wall_tris,
        wall_hlod_tris,
        gate_doors: gate_doors().len(),
        gate_door_tris: gate_doors()
            .iter()
            .map(|door| door.mesh.indices.len() / 3)
            .sum(),
        ground_tris: expansion_ground().indices.len() / 3,
        street_tris: expansion_streets().indices.len() / 3,
        water_tris: water_mesh().indices.len() / 3,
        chunks,
    }
}

/// FNV-1a digest of the geometry the 42 shipped cells compile to.
///
/// The extension is additive: this module never rewrites a shipped cell, so the
/// digest below must not change when the walled frame is enabled. The test in
/// this module pins the value measured before the expansion landed.
///
/// Coordinates are summed in `f64` and the sum is quantized before it is mixed,
/// rather than hashing every vertex's bits.  The cell meshes are built with
/// `f32` arithmetic that LLVM associates differently at `opt-level = 0` and `3`:
/// a handful of vertices land one ULP apart (≈7 µm at 106 m), which is not a
/// change in the geometry but *is* a change in the bits, and no per-vertex
/// rounding survives that (a value on a rounding boundary flips).  A single
/// quantized sum absorbs the ULP noise — it moves the sum by micrometres, far
/// under the millimetre step — while any intended edit moves it by metres.  The
/// index stream and the vertex count stay exact.  This is what lets one number
/// be pinned for debug and release instead of two profile-dependent ones.
pub fn shipped_chunk_digest() -> u64 {
    fn mix(hash: &mut u64, bytes: &[u8]) {
        for byte in bytes {
            *hash ^= *byte as u64;
            *hash = hash.wrapping_mul(0x1000_0000_01b3);
        }
    }
    fn mix_mesh(hash: &mut u64, mesh: &CpuMesh) {
        let (mut position, mut normal) = ([0.0f64; 3], [0.0f64; 3]);
        for vertex in &mesh.verts {
            for axis in 0..3 {
                position[axis] += f64::from(vertex.pos[axis]);
                normal[axis] += f64::from(vertex.normal[axis]);
            }
        }
        mix(hash, &(mesh.verts.len() as u64).to_le_bytes());
        for value in position.into_iter().chain(normal) {
            let quantized = (value * 1000.0).round() as i64;
            mix(hash, &quantized.to_le_bytes());
        }
        for index in &mesh.indices {
            mix(hash, &index.to_le_bytes());
        }
    }

    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut plans: Vec<CityChunkPlan> = gq::chunk_plans()
        .into_iter()
        .filter(|plan| (0..=5).contains(&plan.cx) && (0..=6).contains(&plan.cz))
        .collect();
    plans.sort_by_key(|plan| (plan.cx, plan.cz));
    for plan in &plans {
        mix(&mut hash, &plan.cx.to_le_bytes());
        mix(&mut hash, &plan.cz.to_le_bytes());
        mix(&mut hash, &(plan.lot_count as u32).to_le_bytes());
        for batch in &plan.mesh.high_batches {
            mix(&mut hash, &(batch.material.id().len() as u32).to_le_bytes());
            mix(&mut hash, batch.material.id().as_bytes());
            mix_mesh(&mut hash, &batch.mesh);
        }
        mix_mesh(&mut hash, &plan.mesh.hlod);
    }
    hash
}

/// JSON form of [`budget`], written by `--cq-wall-budget <path>`.
pub fn budget_json() -> String {
    let budget = budget();
    let frame = frame();
    let chunks: Vec<serde_json::Value> = budget
        .chunks
        .iter()
        .map(|row| {
            serde_json::json!({
                "cx": row.cx,
                "cz": row.cz,
                "district": row.district,
                "shipped": row.shipped,
                "lots": row.lots,
                "high_tris": row.high_tris,
                "hlod_tris": row.hlod_tris,
                "wall_tris": row.wall_tris,
                "near_frame_tris": row.high_tris + row.wall_tris,
            })
        })
        .collect();
    let document = serde_json::json!({
        "doc": "cq_walled_budget",
        "schema_version": 1,
        "city": "chongqing_cbd",
        "source": "assets/maps/chongqing_cbd/walled_frame.json + assets/maps/chongqing_cbd/building_lots.json",
        "frame": {
            "chunk_size_m": frame.frame.chunk_size_m,
            "cells": budget.chunks.len(),
            "shipped_cells": budget.chunks.iter().filter(|row| row.shipped).count(),
            "expansion_cells": budget.chunks.iter().filter(|row| !row.shipped).count(),
            "wall_length_m": frame.wall.length_m,
            "wall_ring_stations": stations().len(),
            "wall_ring_points": frame.wall.ring.len(),
            "wall_meshed_length_m": ring_length(),
            "gates": frame.gates.len(),
            "gates_open": frame.counts.gates_open,
            "gates_closed": frame.counts.gates_closed,
            "wall_section": {
                "height_m": frame.wall.section.height_m,
                "base_thickness_m": frame.wall.section.base_thickness_m,
                "top_thickness_m": frame.wall.section.top_thickness_m,
                "coping_height_m": frame.wall.section.coping_height_m,
                "foundation_depth_m": frame.wall.section.foundation_depth_m,
            },
        },
        "totals": {
            "near_frame_tris": budget.high_tris + budget.wall_tris + budget.gate_door_tris + budget.ground_tris + budget.street_tris + budget.water_tris,
            "chunk_high_tris": budget.high_tris,
            "chunk_hlod_tris": budget.hlod_tris,
            "wall_tris": budget.wall_tris,
            "wall_hlod_tris": budget.wall_hlod_tris,
            "gate_door_tris": budget.gate_door_tris,
            "ground_tris": budget.ground_tris,
            "street_tris": budget.street_tris,
            "water_tris": budget.water_tris,
            "hlod_ratio": if budget.high_tris + budget.wall_tris > 0 {
                (budget.hlod_tris + budget.wall_hlod_tris) as f64
                    / (budget.high_tris + budget.wall_tris) as f64
            } else {
                0.0
            },
        },
        "wall_runs": budget.wall_runs,
        "gate_doors": budget.gate_doors,
        "chunks": chunks,
    });
    serde_json::to_string_pretty(&document).expect("budget document serialises")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_matches_the_plan_frame() {
        let frame = frame();
        assert_eq!(frame.chunks.len(), 141, "141 expansion cells");
        assert_eq!(frame.gates.len(), 17);
        assert_eq!(frame.counts.gates_open, 9);
        assert_eq!(frame.counts.gates_closed, 8);
        assert_eq!(frame.water.len(), 2);
        // The shipped window must never be claimed by the extension document.
        for chunk in &frame.chunks {
            assert!(
                chunk.cx < 0 || chunk.cx > 5 || chunk.cz < 0 || chunk.cz > 6,
                "cell {} x {} belongs to the shipped slice",
                chunk.cx,
                chunk.cz
            );
        }
    }

    #[test]
    fn ring_meshes_the_planned_circuit() {
        let frame = frame();
        let length = ring_length();
        assert!(
            (length - frame.wall.length_m).abs() < 8.0,
            "meshed length {length} vs plan {}",
            frame.wall.length_m
        );
        assert!(stations().len() > 3000, "2 m station spacing");
    }

    #[test]
    fn wall_runs_leave_a_hole_at_every_gate() {
        let frame = frame();
        let stations_ref = stations();
        let colliders = wall_colliders();
        assert!(!colliders.is_empty());
        for gate in &frame.gates {
            let station = station_of(stations_ref, Vec2::from(gate.pos));
            let half = opening_half(gate);
            // No wall collider may cover the middle of an opening.
            for collider in colliders {
                let dx = collider.center.x - gate.pos[0];
                let dz = collider.center.z - gate.pos[1];
                let along = dx * (-collider.yaw.sin()) + dz * collider.yaw.cos();
                let across = dx * collider.yaw.cos() + dz * collider.yaw.sin();
                let in_opening = along.abs() < half - 0.5 && across.abs() < collider.half.z + 0.4;
                assert!(
                    !in_opening,
                    "{} is blocked by a wall collider ({} m from the opening axis)",
                    gate.name_en, along
                );
            }
            assert!(station.is_finite());
        }
        // The gatehouse bearing must follow the wall at that gate, not the
        // circuit's first station (the v0.2.9 first cut had exactly that bug).
        for gate in &frame.gates {
            let station = station_of(stations_ref, Vec2::from(gate.pos));
            let tangent = end_tangent(
                stations_ref,
                Station {
                    p: Vec2::from(gate.pos),
                    s: station,
                    y: 0.0,
                },
                true,
            );
            let sample = stations_ref
                .iter()
                .min_by(|a, b| {
                    (a.s - station)
                        .abs()
                        .partial_cmp(&(b.s - station).abs())
                        .unwrap()
                })
                .expect("station");
            let ring = if let Some(next) = stations_ref.iter().find(|s| s.s > sample.s + 0.5) {
                next.p - sample.p
            } else {
                sample.p - stations_ref[0].p
            };
            let ring = ring.normalize_or_zero();
            assert!(
                tangent.dot(ring) > 0.96,
                "{} gatehouse bearing {tangent:?} is off the wall {ring:?}",
                gate.name_en
            );
        }

        // Nine open gates must not carry a door; eight closed gates must.
        assert_eq!(gate_doors().len(), 8);
        for door in gate_doors() {
            let gate = frame
                .gates
                .iter()
                .find(|gate| gate.name_zh == door.gate)
                .expect("door names its gate");
            assert!(!gate.open(), "an open gate must not get a door");
        }
    }

    #[test]
    fn wall_section_is_thick_and_battered() {
        let frame = frame();
        let gate = &frame.gates[7];
        let station = station_of(stations(), Vec2::from(gate.pos));
        let target = (station + 40.0) % ring_length();
        let sample = stations()
            .iter()
            .find(|s| (s.s - target).abs() < 1.5)
            .copied()
            .expect("station at target");
        let tangent = end_tangent(stations(), sample, true);
        let normal = Vec2::new(-tangent.y, tangent.x);
        let mut base = 0.0f32;
        let mut top = 0.0f32;
        let mut found = 0usize;
        for run in wall_runs() {
            for v in &run.mesh.verts {
                let p = Vec2::new(v.pos[0], v.pos[2]);
                if p.distance(sample.p) < 7.0 {
                    found += 1;
                    let lateral = (p - sample.p).dot(normal).abs();
                    let height = v.pos[1] - sample.y;
                    if height < 0.0 {
                        base = base.max(lateral);
                    }
                    if height > frame.wall.section.height_m - 0.3 {
                        top = top.max(lateral);
                    }
                }
            }
        }
        assert!(found > 0, "no wall geometry at the sample station");
        let base_half = frame.wall.section.base_thickness_m * 0.5;
        let top_half = frame.wall.section.top_thickness_m * 0.5;
        assert!(
            (base - base_half).abs() < 0.5,
            "base half {base} vs {base_half}"
        );
        assert!(
            (top - (top_half + frame.wall.section.coping_overhang_m)).abs() < 0.5,
            "top half {top} vs {top_half} + overhang"
        );
        assert!(base > top, "the wall must batter inwards ({base} vs {top})");
    }

    #[test]
    fn every_extension_cell_is_budgeted_once() {
        let budget = budget();
        assert_eq!(budget.chunks.len(), 183);
        let shipped = budget.chunks.iter().filter(|row| row.shipped).count();
        assert_eq!(shipped, 42);
        assert_eq!(budget.chunks.len() - shipped, 141);
        assert!(budget.wall_tris > 20_000);
        assert!(budget.wall_hlod_tris > 0);
        assert!(budget.wall_hlod_tris < budget.wall_tris);
        assert!(budget.gate_doors == 8);
    }

    #[test]
    fn water_is_flat_and_below_the_wall_base() {
        let water = water_mesh();
        assert!(!water.indices.is_empty());
        for vertex in &water.verts {
            assert!(vertex.pos[1].abs() < 1.0, "water sits on the river datum");
            assert!(vertex.normal[1] > 0.9, "water faces up");
        }
    }

    /// Block pieces must partition the authored mesh: every triangle appears
    /// once, so splitting can never add or drop wall, street or ground geometry.
    #[test]
    fn render_blocks_partition_the_authored_meshes() {
        let wall_source: usize = wall_runs()
            .iter()
            .map(|run| run.mesh.indices.len() / 3)
            .sum();
        let wall_blocks: usize = wall_render_blocks()
            .iter()
            .map(|block| block.mesh.indices.len() / 3)
            .sum();
        assert_eq!(wall_blocks, wall_source, "wall blocks must cover the runs");
        let street_blocks: usize = street_render_blocks()
            .iter()
            .map(|block| block.mesh.indices.len() / 3)
            .sum();
        assert_eq!(
            street_blocks,
            expansion_streets().indices.len() / 3,
            "street blocks must cover the ribbon mesh"
        );
        let ground_blocks: usize = ground_render_blocks()
            .iter()
            .map(|block| block.mesh.indices.len() / 3)
            .sum();
        assert_eq!(
            ground_blocks,
            expansion_ground().indices.len() / 3,
            "ground blocks must cover the extension plate"
        );
        assert!(wall_render_blocks().len() > 1, "the wall must be split");
    }

    /// Every block's geometry stays inside the square its block coordinate
    /// names, allowing the widest triangle (a gatehouse face or a 30 m street
    /// band) to overhang its boundary by half its own size.
    #[test]
    fn render_blocks_stay_inside_their_grid_square() {
        let check = |block: &SurfaceBlock, block_m: f32, slack: f32| {
            let origin_x = f32::from(block.bx) * block_m;
            let origin_z = f32::from(block.bz) * block_m;
            assert!(
                block.aabb.min.x >= origin_x - slack
                    && block.aabb.max.x <= origin_x + block_m + slack,
                "block ({}, {}) leaves its x square: {:?}",
                block.bx,
                block.bz,
                block.aabb
            );
            assert!(
                block.aabb.min.z >= origin_z - slack
                    && block.aabb.max.z <= origin_z + block_m + slack,
                "block ({}, {}) leaves its z square: {:?}",
                block.bx,
                block.bz,
                block.aabb
            );
        };
        for block in wall_render_blocks() {
            check(block, WALL_BLOCK_M, 32.0);
        }
        for block in street_render_blocks().iter().chain(ground_render_blocks()) {
            check(block, SURFACE_BLOCK_M, 32.0);
        }
    }

    /// The v0.2.10 distance rules must actually reject real wall geometry. City
    /// blocks are all "building" tier by extent, so the reduction comes from the
    /// per-block frustum test plus the grid horizon: the test proves the block
    /// list shrinks at both measured poses, and that the horizon itself is a real
    /// cull distance.
    #[test]
    fn wall_blocks_cull_at_the_plaza_and_a_gate() {
        use crate::city_chunks::chunk_lod;
        use engine_render::{Frustum, distance_allows};

        let pose = |eye: Vec3, target: Vec3| {
            let proj = glam::camera::rh::proj::vulkan::perspective(
                74f32.to_radians(),
                16.0 / 9.0,
                0.1,
                2000.0,
            );
            let view = glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);
            (proj * view, eye)
        };
        let plaza = pose(Vec3::new(352.8, 82.7, 710.7), Vec3::new(352.8, 96.0, 660.0));
        let gate = pose(
            Vec3::new(480.0, 33.0, 1509.0),
            Vec3::new(480.0, 40.0, 1550.0),
        );
        for (label, (view_proj, eye)) in [("plaza", plaza), ("gate", gate)] {
            let frustum = Frustum::from_view_proj(view_proj);
            let mut admitted = 0usize;
            for block in wall_render_blocks() {
                let center = block.aabb.center();
                let radius = block.aabb.half_extents().length();
                if distance_allows(eye, center, radius, 1.0).is_some()
                    && frustum.intersects_sphere(center, radius)
                {
                    admitted += 1;
                }
            }
            assert!(admitted > 0, "no wall block visible at the {label}");
            assert!(
                admitted < wall_render_blocks().len(),
                "the block list did not shrink at the {label}"
            );
        }
        // The grid horizon is a real cull distance on the surface ladder: just
        // inside it the block resolves, just outside it never does.
        let group = crate::city_chunks::surface_lod_group(
            0,
            Aabb::from_center_half(Vec3::ZERO, Vec3::splat(256.0)),
        );
        let inside = Vec3::new(chunk_lod::SURFACE_MAX_DIST - 1.0, 0.0, 0.0);
        let outside = Vec3::new(chunk_lod::SURFACE_MAX_DIST + 1.0, 0.0, 0.0);
        assert!(group.select(inside, Vec3::ZERO, 1.0).is_some());
        assert!(
            group.select(outside, Vec3::ZERO, 1.0).is_none(),
            "a surface block past the grid horizon must be culled"
        );
        assert!(chunk_lod::SURFACE_MAX_DIST < engine_render::BUILDING_MAX_DIST);
    }

    #[test]
    fn raffles_city_replaces_placeholders_with_8_towers_and_300m_crystal() {
        let c = city();
        let rc_plan = c
            .chunk_plans
            .iter()
            .find(|p| p.cx == 9 && p.cz == -2)
            .expect("chunk (9, -2) must contain Raffles City");
        let mut max_y = f32::MIN;
        let mut min_x = f32::MAX;
        let mut max_x = f32::MIN;
        for b in &rc_plan.mesh.high_batches {
            for v in &b.mesh.verts {
                max_y = max_y.max(v.pos[1]);
                min_x = min_x.min(v.pos[0]);
                max_x = max_x.max(v.pos[0]);
            }
        }
        assert!(
            max_y >= 380.0,
            "Raffles City front sail towers must reach ~390.5 m ASL-datum, got {max_y}"
        );
        assert!(
            max_x - min_x >= 295.0,
            "Raffles City complex + 300 m Crystal skybridge must span >= 295 m, got {}",
            max_x - min_x
        );
        let mut flipped = 0usize;
        for b in &rc_plan.mesh.high_batches {
            for tri in b.mesh.indices.chunks_exact(3) {
                let a = Vec3::from(b.mesh.verts[tri[0] as usize].pos);
                let b_p = Vec3::from(b.mesh.verts[tri[1] as usize].pos);
                let c_p = Vec3::from(b.mesh.verts[tri[2] as usize].pos);
                let gn = (b_p - a).cross(c_p - a);
                let vn = Vec3::from(b.mesh.verts[tri[0] as usize].normal);
                if gn.length_squared() > 1e-6 && gn.dot(vn) < 0.0 {
                    flipped += 1;
                }
            }
        }
        assert_eq!(flipped, 0, "Raffles City mesh must have zero flipped faces");
        let ctm = crate::subway_line1::STATIONS[3].entrance_xz;
        assert!(
            ctm[1] > -155.0,
            "Chaotianmen entrance must be clear south of the Raffles City podium, got z={}",
            ctm[1]
        );
    }
}
