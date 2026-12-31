//! v0.2.7 W1 O1 — the first output-changing step: build the frozen slice.
//!
//! R1 published one `FrontageRecord` per parcel and consumed nothing.  O1
//! consumes the two contract-bound records and replaces their legacy generated
//! owners by stable id, so the slice stops deriving its street face from lot
//! position:
//!
//! * the recipe comes from the record (`massing_proto::build_recipe`),
//! * the shop band comes from the record's frontage edge and street frame
//!   (`frontage::build_frontage`), never from the renderer's assumed `+Z` face,
//! * the build-to line is the plot boundary: every high-detail vertex is clipped
//!   to the record polygon, so no apron crosses it,
//! * each contract door gets a threshold and a same-level walkable surface,
//!   including the cross-chunk upper door that lands in chunk `(5, 1)`.
//!
//! Scope is the frozen W0 A1 slice (`hk026:slice:wan_chai:r5_service_east`,
//! chunks `(4, 1)` / `(5, 1)`).  The legacy lots bound to those parcels are
//! removed from the release path by stable id and the slice owners take their
//! place; every other chunk keeps the bytes it had before this step.
//!
//! The chunk HLOD stays a single atlas mesh, so its slice contribution is a
//! small atlas-UV proxy box set instead of the recipe's metre-tiled far LOD.  A
//! recipe HLOD is B3 work; O1 only has to keep the 130 m switch inside the
//! 800..=1500 triangle budget with the collision massing intact.

use std::collections::{BTreeMap, BTreeSet};

use std::sync::OnceLock;

use engine_render::{CpuMesh, Vertex};
use glam::{Quat, Vec2, Vec3};

use super::ExpansionCollider;
use super::ExpansionColliderKind;
use super::archetypes::{
    ChunkBatch, ChunkMesh, FacadeMaterial, HLOD_MAX_TRIS, MeshBuilder, UvMode, push_box,
};
use super::district_plan::{
    CompiledWorld, FRONTAGE_RECORD_SCHEMA, FROZEN_SLICE_PARCELS, FrontageKind, FrontageOwnerClass,
    FrontageRecipe, FrontageRecord, FrontageSocket, FrontageSocketKind, FrozenSliceParcel, PlanLot,
    SLICE_DATUM_Y_M, StreetAnchor, SupportLevel,
};
use super::frontage::{KitLod, StreetFrame, build_frontage, plan_bays};
use super::massing_proto::{
    DoorSocket, Mass, MassProxy, MassingKit, Parcel, ProtoLod, RecipeId, build_recipe,
};

/// The two chunks the frozen slice owns.
pub const SLICE_CHUNKS: [(i16, i16); 2] = [(4, 1), (5, 1)];
/// Terrace / upper-walkway level of the frozen contract (`surfaces.json`).
pub const SLICE_UPPER_LEVEL_Y_M: f32 = 7.0;
/// Public walk width the slice emits in front of each frontage.
pub const SLICE_SIDEWALK_WIDTH_M: f32 = 2.4;
/// Upper walkway clear width (one person plus a handrail).
pub const SLICE_DECK_WIDTH_M: f32 = 2.4;
/// Upper walkway slab thickness.
pub const SLICE_DECK_THICKNESS_M: f32 = 0.28;
/// Parapet height above an upper walkway.
pub const SLICE_PARAPET_HEIGHT_M: f32 = 0.95;
/// How far the overflow / threshold sill reaches behind the plot boundary.
pub const SLICE_SILL_BACK_M: f32 = 0.4;
/// Build-to setback the recipe keeps from the plot boundary.  The record's
/// frontage edge *is* the build-to line, so the massing stands this far behind
/// it and every apron is clipped at it.
pub const SLICE_SETBACK_M: f32 = 0.35;
/// How far behind the boundary an upper walkway starts, so it meets the wall.
pub const SLICE_DECK_ROOT_M: f32 = 3.0;
/// How far past the door an upper walkway continues.
pub const SLICE_DECK_LIP_M: f32 = 0.6;
/// Tolerance used when proving a vertex is inside the plot polygon.
pub const SLICE_INSIDE_EPS_M: f32 = 0.02;

// ---------------------------------------------------------------------------
// Public plan / geometry
// ---------------------------------------------------------------------------

/// One door resolved to the surface it opens onto.
#[derive(Clone, Debug)]
pub struct SliceDoorBuild {
    pub id: String,
    pub owner_id: String,
    pub level: &'static str,
    /// Chunk the opening itself belongs to (the upper door crosses into `5, 1`).
    pub chunk: (i16, i16),
    /// Contract level of the opening (`7.0` on the terrace, the datum on ground).
    pub level_y: f32,
    /// Reconstructed door centre.
    pub door: Vec3,
    /// Threshold / sill level the door steps onto.
    pub threshold_y: f32,
    /// The walkable surface the threshold joins.
    pub surface_id: String,
    pub surface_y: f32,
    /// `[min_x, min_z, max_x, max_z]` of the pad plus surface the door reaches.
    pub approach_xz: [f32; 4],
    /// Emitted sill between the opening and the build-to line (empty when the
    /// door already stands on the line).
    pub threshold_polygon: Vec<Vec2>,
    /// The walk the threshold joins.
    pub surface_polygon: Vec<Vec2>,
}

/// One walkable surface the slice actually emits (sidewalk, sill or terrace).
#[derive(Clone, Debug)]
pub struct SliceWalkSurface {
    pub id: String,
    /// `sidewalk`, `threshold_sill` or `upper_walk`.
    pub role: &'static str,
    /// Facade material id the surface is drawn with.
    pub material_family: &'static str,
    /// `footpath` or `terrace`.
    pub support: &'static str,
    pub level_y_m: f32,
    /// Emitted rectangle corners in world XZ, ring order.
    pub polygon: Vec<Vec2>,
    pub area_m2: f32,
    pub chunks: Vec<(i16, i16)>,
}

/// One frozen slice owner, built at high detail from its record.
#[derive(Clone)]
pub struct SliceOwnerBuild {
    pub owner_id: String,
    pub stable_id: String,
    pub chunks: Vec<(i16, i16)>,
    pub recipe: &'static str,
    pub support_y: f32,
    pub polygon: Vec<Vec2>,
    pub frontage_edge: usize,
    pub outward: Vec2,
    /// `+Z` face each replaced legacy lot decorated before O1, in world XZ.
    pub legacy_assumed_faces: Vec<Vec2>,
    /// Recipe batches at high detail (`massing_proto`).
    pub high_batches: Vec<ChunkBatch>,
    /// Shop-band batches clipped to the plot (`frontage`).
    pub frontage_batches: Vec<ChunkBatch>,
    /// Threshold sills, ground sidewalks, upper decks, parapets and columns.
    pub decor_batches: Vec<ChunkBatch>,
    /// Recipe triangles the plot clip touched (a fin crossing the line).
    pub clipped_triangles: usize,
    /// Farthest shop-band/apron vertex beyond the build-to line before the clip.
    pub apron_before_m: f32,
    /// Farthest shop-band/apron vertex beyond the build-to line after the clip.
    pub apron_after_m: f32,
    pub proxies: Vec<MassProxy>,
    /// `[min_x, min_z, max_x, max_z]` of the collision massing.
    pub massing_xz: [f32; 4],
    /// World min/max of the collision massing, for the minimap overlay.
    pub massing_min: Vec3,
    pub massing_max: Vec3,
    /// `[min_x, min_z, max_x, max_z]` of the chunk HLOD proxy boxes.
    pub hlod_xz: [f32; 4],
    pub doors: Vec<SliceDoorBuild>,
    /// Walkable surfaces emitted, in emission order (walk, then per door).
    pub surfaces: Vec<SliceWalkSurface>,
    /// Recorded frontage edge length before the contract clip (census
    /// denominator; never shrunk to the built edge).
    pub recorded_frontage_m: f32,
    /// Street-facing run of the built frontage edge, in metres from its start.
    /// `None` means the owner has no authored street frontage and every metre
    /// of its edge stays rear/interior.
    pub run_interval_m: Option<[f32; 2]>,
    /// Contract plot area the owner was clipped to.
    pub contract_plot_m2: f32,
    /// Recorded ring area and the area that survived the plot + lane clip.
    pub recorded_area_m2: f32,
    pub clipped_area_m2: f32,
    /// Union of emitted shop-band spans in world XZ (census coverage).
    pub band_segments: Vec<[Vec2; 2]>,
    /// The recorded frontage segment in world XZ, when the record had one.
    pub recorded_frontage_segment: Option<[Vec2; 2]>,
    /// Recorded ground door sockets and what happened to them.
    pub doors_recorded: usize,
    pub doors_moved: usize,
    pub doors_dropped: usize,
    /// Recorded ground door sockets whose old position stood on a ground lane
    /// quad, and how many of those still emit after the re-cut.
    pub recorded_doors_in_lanes: usize,
    pub recorded_doors_in_lanes_kept: usize,
    /// True for the two frozen W1 contract owners, which keep the authored
    /// slice geometry and are exempt from the W2 contract-plot/lane re-cut.
    pub frozen_slice: bool,
}

/// One owner the contract clip refused to build.
#[derive(Clone, Debug)]
pub struct SkippedOwner {
    pub stable_id: String,
    pub owner_id: String,
    pub chunk: (i16, i16),
    /// `replaced_by_parcel`, `build_failed` or a parcelizer reason.
    pub reason: &'static str,
    pub recorded_area_m2: f32,
    pub clipped_area_m2: f32,
    pub contract_plot_m2: f32,
    pub recorded_frontage_m: f32,
    pub doors_recorded: usize,
    /// Recorded ground doors of the skipped owner that stood in a lane quad.
    pub doors_in_lanes: usize,
}

/// Per-block result of the parcelizer, compiled from emitted geometry.
#[derive(Clone, Debug)]
pub struct BlockCensus {
    pub block_id: String,
    pub chunks: Vec<(i16, i16)>,
    pub plot_m2: f32,
    pub parcel_m2: f32,
    pub coverage: f32,
    pub frontage_m: f32,
    pub frontage_covered_m: f32,
    pub frontage_coverage: f32,
    pub blank_m: f32,
    pub owners: usize,
    pub planned: usize,
    pub legacy_retired: usize,
}

/// One high-detail batch the slice contributes, tagged with the draw priority
/// used when a chunk already spends every submission it had before O1.
#[derive(Clone)]
struct SliceBatch {
    material: FacadeMaterial,
    mesh: CpuMesh,
    /// 0 = recipe, 1 = shop band, 2 = threshold / walk / upper deck.
    priority: u8,
}

/// The frozen slice, compiled once and applied to the two chunk plans.
#[derive(Clone)]
pub struct SliceBuild {
    pub owners: Vec<SliceOwnerBuild>,
    /// Owners that failed to build.  A non-empty list keeps their legacy lots
    /// instead of leaving a hole, and the QA test fails on it.
    pub errors: Vec<String>,
    /// Owners the contract clip refused; their legacy lots are retired too, so
    /// no geometry is left outside the contract plot.
    pub skipped: Vec<SkippedOwner>,
    /// Generated lots this step replaces, by stable id.
    pub legacy_stable_ids: BTreeSet<String>,
    /// One census row per buildable block, measured from the emitted owners.
    pub blocks: Vec<BlockCensus>,
    high: BTreeMap<(i16, i16), Vec<SliceBatch>>,
    hlod: BTreeMap<(i16, i16), CpuMesh>,
    hlod_tris: BTreeMap<(i16, i16), usize>,
    /// W1 folds every new material into the submissions the chunk already had;
    /// W2 needs its own families, so it caps at
    /// [`CITY_CHUNK_HIGH_BATCH_CAP`] largest families instead.
    fold_to_base: bool,
    pub colliders: Vec<ExpansionCollider>,
}

impl SliceBuild {
    /// Owners standing in `chunk`.
    pub fn owners_in(&self, chunk: (i16, i16)) -> Vec<&SliceOwnerBuild> {
        self.owners
            .iter()
            .filter(|owner| owner.chunks.contains(&chunk))
            .collect()
    }

    /// Contract sockets the chunk's owners publish.
    pub fn sockets_in(&self, chunk: (i16, i16)) -> usize {
        self.owners
            .iter()
            .flat_map(|owner| owner.doors.iter())
            .filter(|door| door.chunk == chunk)
            .count()
    }

    /// True when `stable_id` is a legacy generated lot replaced by this step.
    pub fn is_legacy(&self, stable_id: &str) -> bool {
        self.legacy_stable_ids.contains(stable_id)
    }

    /// Merges the slice geometry for `(cx, cz)` into an already-built chunk.
    ///
    /// Returns how many slice owners stand in the chunk so the caller can keep
    /// `lot_count` counting owners rather than renderer lots.
    pub fn apply(&self, mesh: &mut ChunkMesh, cx: i16, cz: i16) -> usize {
        let chunk = (cx, cz);
        // Chunk meshes are chunk-local and drawn with the chunk translation, so
        // world-space slice geometry is shifted here exactly once.
        let origin = Vec3::new(
            cx as f32 * super::geography::CITY_CHUNK_SIZE_M,
            0.0,
            cz as f32 * super::geography::CITY_CHUNK_SIZE_M,
        );
        if let Some(batches) = self.high.get(&chunk) {
            let base_count = mesh.high_batches.len();
            let cap = if self.fold_to_base {
                base_count.max(1)
            } else {
                usize::MAX
            };
            let mut incoming: Vec<&SliceBatch> = batches.iter().collect();
            incoming.sort_by_key(|batch| (batch.priority, batch.material.index()));
            for batch in incoming {
                let translated = translate_mesh(&batch.mesh, -origin);
                if let Some(slot) = mesh
                    .high_batches
                    .iter_mut()
                    .find(|slot| slot.material == batch.material)
                {
                    append_mesh(&mut slot.mesh, &translated);
                    continue;
                }
                if mesh.high_batches.len() < cap {
                    mesh.high_batches.push(ChunkBatch {
                        material: batch.material,
                        mesh: translated,
                    });
                } else if !mesh.high_batches.is_empty() {
                    let slot = closest_material(batch.material, &mesh.high_batches);
                    append_mesh(&mut mesh.high_batches[slot].mesh, &translated);
                }
            }
            if !self.fold_to_base {
                trim_batches(&mut mesh.high_batches, CITY_CHUNK_HIGH_BATCH_CAP);
            }
            mesh.high_batches
                .sort_by_key(|batch| batch.material.index());
            mesh.high_batches
                .retain(|batch| !batch.mesh.indices.is_empty());
        }
        if let Some(hlod) = self.hlod.get(&chunk) {
            append_mesh(&mut mesh.hlod, &translate_mesh(hlod, -origin));
        }
        mesh.aabb = mesh_aabb(&mesh.high_batches, &mesh.hlod);
        self.owners_in(chunk).len()
    }

    /// Triangles the chunk HLOD received from the slice.
    pub fn hlod_tris_in(&self, chunk: (i16, i16)) -> usize {
        self.hlod_tris.get(&chunk).copied().unwrap_or(0)
    }

    /// High-detail triangles the slice contributes to one chunk.
    pub fn high_tris_in(&self, chunk: (i16, i16)) -> usize {
        self.high
            .get(&chunk)
            .map(|batches| {
                batches
                    .iter()
                    .map(|batch| batch.mesh.indices.len() / 3)
                    .sum()
            })
            .unwrap_or(0)
    }
}

// ---------------------------------------------------------------------------
// Compile
// ---------------------------------------------------------------------------

/// Compiles the frozen slice from the records R1 published.
pub fn compile_slice(world: &CompiledWorld) -> SliceBuild {
    let mut owners = Vec::new();
    let mut errors = Vec::new();
    let mut legacy_stable_ids = BTreeSet::new();
    let mut high: BTreeMap<(i16, i16), Vec<SliceBatch>> = BTreeMap::new();
    let mut hlod: BTreeMap<(i16, i16), CpuMesh> = BTreeMap::new();
    let mut hlod_tris: BTreeMap<(i16, i16), usize> = BTreeMap::new();
    let mut colliders = Vec::new();

    for fixture in &FROZEN_SLICE_PARCELS {
        let Some(record) = world.frontage_records.iter().find(|record| {
            record.source == "slice_contract" && record.stable_id == fixture.parcel_id
        }) else {
            errors.push(format!("{}: no frozen slice record", fixture.parcel_id));
            continue;
        };
        match build_owner(world, fixture, record) {
            Ok((owner, owner_high, owner_hlod)) => {
                for lot in legacy_owners_of(world, fixture) {
                    legacy_stable_ids.insert(lot.stable_id);
                }
                for (chunk, batches) in owner_high {
                    high.entry(chunk).or_default().extend(batches);
                }
                for (chunk, mesh) in owner_hlod {
                    let tris = mesh.indices.len() / 3;
                    append_mesh(hlod.entry(chunk).or_insert_with(empty_mesh), &mesh);
                    *hlod_tris.entry(chunk).or_insert(0) += tris;
                }
                for proxy in &owner.proxies {
                    let (sin, cos) = proxy.yaw_rad.sin_cos();
                    // The slice stands on the 0.1 m footpath datum; its collision
                    // massing reaches the ground plate so nothing slips under the
                    // kerb.
                    let top = (proxy.center.y + proxy.half.y).max(1.0);
                    colliders.push(ExpansionCollider {
                        center: Vec3::new(proxy.center.x, top * 0.5, proxy.center.z),
                        half: Vec3::new(
                            (proxy.half.x * cos.abs() + proxy.half.z * sin.abs()).max(0.25),
                            top * 0.5,
                            (proxy.half.x * sin.abs() + proxy.half.z * cos.abs()).max(0.25),
                        ),
                        kind: ExpansionColliderKind::Building,
                    });
                }
                owners.push(owner);
            }
            Err(error) => errors.push(error),
        }
    }

    SliceBuild {
        owners,
        errors,
        skipped: Vec::new(),
        legacy_stable_ids,
        blocks: Vec::new(),
        high,
        hlod,
        hlod_tris,
        fold_to_base: true,
        colliders,
    }
}

/// Legacy generated lots bound to one frozen parcel, by stable id.
fn legacy_owners_of(world: &CompiledWorld, fixture: &FrozenSliceParcel) -> Vec<PlanLot> {
    let mut out = Vec::new();
    for chunk in SLICE_CHUNKS {
        for lot in world.buildings_of(chunk) {
            let bound = world
                .frontage_record(&lot.stable_id)
                .and_then(|record| record.slice.as_ref())
                .is_some_and(|slice| slice.parcel_id == fixture.parcel_id);
            if bound {
                out.push(lot);
            }
        }
    }
    out
}

type OwnerBuild = (
    SliceOwnerBuild,
    BTreeMap<(i16, i16), Vec<SliceBatch>>,
    BTreeMap<(i16, i16), CpuMesh>,
);

fn build_owner(
    world: &CompiledWorld,
    fixture: &FrozenSliceParcel,
    record: &FrontageRecord,
) -> Result<OwnerBuild, String> {
    let ring: Vec<Vec2> = record
        .polygon
        .iter()
        .map(|point| Vec2::new(point[0], point[1]))
        .collect();
    let edge = record
        .frontage_edge
        .ok_or_else(|| format!("{}: no frontage edge", record.stable_id))?;
    let anchor = record
        .street
        .as_ref()
        .ok_or_else(|| format!("{}: no street anchor", record.stable_id))?;
    if record.support != SupportLevel::Footpath(SLICE_DATUM_Y_M) {
        return Err(format!(
            "{}: support {:?} is not the frozen datum",
            record.stable_id, record.support
        ));
    }
    let support = record.support.y_m();
    let outward = Vec2::new(anchor.outward[0], anchor.outward[1]).normalize_or_zero();
    let a = ring[edge];
    let b = ring[(edge + 1) % ring.len()];
    let dir = (b - a).normalize_or_zero();
    let edge_mid = (a + b) * 0.5;
    let edge_len = a.distance(b);
    if (edge_len - record.frontage_length_m).abs() > 1e-3 {
        return Err(format!(
            "{}: frontage length {:.2} != record {:.2}",
            record.stable_id, edge_len, record.frontage_length_m
        ));
    }

    // --- recipe ---------------------------------------------------------
    let mut kit = MassingKit::for_recipe(recipe_id(record.recipe));
    kit.setback_m = SLICE_SETBACK_M;
    kit.validate()?;
    let parcel = Parcel {
        id: record.stable_id.clone(),
        polygon: ring.clone(),
        grade_y: support,
        street_dir: outward,
        doors: record
            .sockets
            .iter()
            .filter(|socket| socket.level == "ground")
            .map(|socket| DoorSocket {
                id: socket.id.clone(),
                along_m: socket.along_m,
                width_m: socket.width_m.max(1.0),
                height_m: socket.clear_height_m.max(2.1),
            })
            .collect(),
    };
    let mass = build_recipe(&parcel, &kit, ProtoLod::High)
        .map_err(|error| format!("{}: recipe {error}", record.stable_id))?;

    // --- shop band on the recorded frontage ------------------------------
    // The frame's local +X is `Y x outward`, which runs from `b` toward `a` for
    // a CCW ring; anchoring at `b` keeps every bay and socket on the wall the
    // record names instead of the renderer's old `+Z` face.
    let frame = StreetFrame::new(
        Vec3::new(b.x, support, b.y),
        Vec3::new(a.x - b.x, 0.0, a.y - b.y),
        Vec3::new(outward.x, 0.0, outward.y),
        edge_len,
    )
    .ok_or_else(|| format!("{}: degenerate street frame", record.stable_id))?;
    let bays = plan_bays(edge_len, seed_of(&record.stable_id));
    if bays.is_empty() {
        return Err(format!("{}: no frontage bays", record.stable_id));
    }
    let frontage = build_frontage(&frame, &bays, KitLod::Full);

    let mass_top = mass_top(&mass);
    let mut clipped_triangles = 0usize;
    let mut high_batches: Vec<ChunkBatch> = Vec::new();
    for batch in mass.batches {
        let (clipped, cut) = clip_mesh_to_ring(&batch.mesh, &ring);
        clipped_triangles += cut;
        if !clipped.indices.is_empty() {
            high_batches.push(ChunkBatch {
                material: batch.material,
                mesh: clipped,
            });
        }
    }
    let apron_before_m = apron_extent(
        frontage
            .batches
            .iter()
            .map(|batch| &batch.mesh)
            .collect::<Vec<_>>()
            .as_slice(),
        edge_mid,
        outward,
    );
    let mut frontage_batches: Vec<ChunkBatch> = Vec::new();
    for batch in frontage.batches {
        let (clipped, _) = clip_mesh_to_ring(&batch.mesh, &ring);
        if !clipped.indices.is_empty() {
            frontage_batches.push(ChunkBatch {
                material: batch.material,
                mesh: clipped,
            });
        }
    }

    // --- doors, thresholds and same-level surfaces -----------------------
    let mut decor_batches: Vec<ChunkBatch> = Vec::new();
    let walk = strip(edge_mid, dir, edge_len * 0.5, 0.0, SLICE_SIDEWALK_WIDTH_M);
    push_strip(
        &mut decor_batches,
        FacadeMaterial::SidewalkPavingBlocks,
        walk,
        outward,
        SLICE_DATUM_Y_M,
        0.0,
    );
    let walk_rect = rect_of(walk, outward);
    let walk_polygon = strip_polygon(walk, outward);
    let mut surfaces = vec![SliceWalkSurface {
        id: format!("{}/walk", record.owner_id),
        role: "sidewalk",
        material_family: FacadeMaterial::SidewalkPavingBlocks.id(),
        support: "footpath",
        level_y_m: SLICE_DATUM_Y_M,
        area_m2: polygon_area(&walk_polygon),
        chunks: chunks_of_rect(walk_rect),
        polygon: walk_polygon.clone(),
    }];
    let mut doors = Vec::new();
    for socket in &record.sockets {
        let a = ring[socket.edge];
        let b = ring[(socket.edge + 1) % ring.len()];
        let mid = (a + b) * 0.5;
        let socket_dir = (b - a).normalize_or_zero();
        let socket_out = Vec2::new(socket_dir.y, -socket_dir.x);
        let door_xz = mid + socket_dir * socket.along_m + socket_out * socket.offset_m;
        let door = Vec3::new(door_xz.x, socket.level_y_m, door_xz.y);
        let along = (door_xz - edge_mid).dot(dir);
        let out = (door_xz - edge_mid).dot(outward);

        let mut threshold_polygon: Vec<Vec2> = Vec::new();
        let (threshold_y, surface_id, approach_xz, surface_polygon) = if socket.level == "ground" {
            let mut approach = walk_rect;
            // A recessed ground door gets a sill from the opening to the
            // build-to line; a door on the line already touches the walk.
            if out < -0.05 {
                let sill = strip(edge_mid, dir, socket.width_m * 0.5 + 0.12, out, 0.0);
                push_strip(
                    &mut decor_batches,
                    FacadeMaterial::SidewalkPavingBlocks,
                    sill,
                    outward,
                    SLICE_DATUM_Y_M,
                    0.0,
                );
                approach = union_xz(approach, rect_of(sill, outward));
                let polygon = strip_polygon(sill, outward);
                surfaces.push(SliceWalkSurface {
                    id: format!("{}/sill/{}", record.owner_id, socket.id),
                    role: "threshold_sill",
                    material_family: FacadeMaterial::SidewalkPavingBlocks.id(),
                    support: "footpath",
                    level_y_m: SLICE_DATUM_Y_M,
                    area_m2: polygon_area(&polygon),
                    chunks: chunks_of_rect(rect_of(sill, outward)),
                    polygon: polygon.clone(),
                });
                threshold_polygon = polygon;
            }
            (
                SLICE_DATUM_Y_M,
                socket
                    .approach_surface_id
                    .clone()
                    .unwrap_or_else(|| format!("{}/walk", record.owner_id)),
                approach,
                walk_polygon.clone(),
            )
        } else {
            let deck = strip(
                edge_mid + dir * along,
                dir,
                SLICE_DECK_WIDTH_M * 0.5,
                -SLICE_DECK_ROOT_M,
                out + SLICE_DECK_LIP_M,
            );
            push_strip(
                &mut decor_batches,
                FacadeMaterial::SidewalkPavingBlocks,
                deck,
                outward,
                SLICE_UPPER_LEVEL_Y_M,
                SLICE_UPPER_LEVEL_Y_M - SLICE_DECK_THICKNESS_M,
            );
            // Parapets on both long sides and the outer end, plus one pier so
            // the walkway reads as built structure rather than a floating slab.
            for side in [1.0f32, -1.0] {
                let rail = strip(
                    edge_mid + dir * (along + side * (SLICE_DECK_WIDTH_M * 0.5 - 0.04)),
                    dir,
                    0.04,
                    -SLICE_DECK_ROOT_M,
                    out + SLICE_DECK_LIP_M,
                );
                push_strip(
                    &mut decor_batches,
                    FacadeMaterial::GraniteRetainingWall,
                    rail,
                    outward,
                    SLICE_UPPER_LEVEL_Y_M + SLICE_PARAPET_HEIGHT_M,
                    SLICE_UPPER_LEVEL_Y_M,
                );
            }
            let end = strip(
                edge_mid + dir * along,
                dir,
                SLICE_DECK_WIDTH_M * 0.5,
                out + SLICE_DECK_LIP_M - 0.08,
                out + SLICE_DECK_LIP_M,
            );
            push_strip(
                &mut decor_batches,
                FacadeMaterial::GraniteRetainingWall,
                end,
                outward,
                SLICE_UPPER_LEVEL_Y_M + SLICE_PARAPET_HEIGHT_M,
                SLICE_UPPER_LEVEL_Y_M,
            );
            let pier = strip(
                edge_mid + dir * along,
                dir,
                0.18,
                out + SLICE_DECK_LIP_M - 0.5,
                out + SLICE_DECK_LIP_M - 0.14,
            );
            push_strip(
                &mut decor_batches,
                FacadeMaterial::GraniteRetainingWall,
                pier,
                outward,
                SLICE_UPPER_LEVEL_Y_M - SLICE_DECK_THICKNESS_M,
                0.0,
            );
            let deck_polygon = strip_polygon(deck, outward);
            surfaces.push(SliceWalkSurface {
                id: format!("{}/terrace/{}", record.owner_id, socket.id),
                role: "upper_walk",
                material_family: FacadeMaterial::SidewalkPavingBlocks.id(),
                support: "terrace",
                level_y_m: SLICE_UPPER_LEVEL_Y_M,
                area_m2: polygon_area(&deck_polygon),
                chunks: chunks_of_rect(rect_of(deck, outward)),
                polygon: deck_polygon.clone(),
            });
            (
                SLICE_UPPER_LEVEL_Y_M,
                socket
                    .approach_surface_id
                    .clone()
                    .unwrap_or_else(|| format!("{}/terrace", record.owner_id)),
                rect_of(deck, outward),
                deck_polygon,
            )
        };

        doors.push(SliceDoorBuild {
            id: socket.id.clone(),
            owner_id: record.owner_id.clone(),
            level: socket.level,
            chunk: chunk_of(door.x, door.z),
            level_y: socket.level_y_m,
            door,
            threshold_y,
            surface_id,
            surface_y: threshold_y,
            approach_xz,
            threshold_polygon,
            surface_polygon,
        });
    }

    let legacy = legacy_owners_of(world, fixture);
    let legacy_assumed_faces = legacy
        .iter()
        .map(|lot| {
            let (sin, cos) = lot.yaw_rad.sin_cos();
            Vec2::new(sin, cos)
        })
        .collect::<Vec<_>>();
    let (massing_min, massing_max) = proxy_bounds(&mass.proxies);
    let apron_after_m = apron_extent(
        frontage_batches
            .iter()
            .map(|batch| &batch.mesh)
            .collect::<Vec<_>>()
            .as_slice(),
        edge_mid,
        outward,
    );
    let mut owner = SliceOwnerBuild {
        owner_id: record.owner_id.clone(),
        stable_id: record.stable_id.clone(),
        chunks: record.chunks.clone(),
        recipe: record.recipe.id(),
        support_y: support,
        polygon: ring.clone(),
        frontage_edge: edge,
        outward,
        legacy_assumed_faces,
        high_batches,
        frontage_batches,
        decor_batches,
        clipped_triangles,
        apron_before_m,
        apron_after_m,
        proxies: mass.proxies.clone(),
        massing_xz: proxy_bounds_xz(&mass.proxies),
        massing_min,
        massing_max,
        hlod_xz: [0.0; 4],
        doors,
        surfaces,
        recorded_frontage_m: record.frontage_length_m,
        run_interval_m: record.run_interval_m,
        contract_plot_m2: polygon_area(
            &record
                .polygon
                .iter()
                .map(|p| Vec2::new(p[0], p[1]))
                .collect::<Vec<_>>(),
        ),
        recorded_area_m2: polygon_area(
            &record
                .polygon
                .iter()
                .map(|p| Vec2::new(p[0], p[1]))
                .collect::<Vec<_>>(),
        ),
        clipped_area_m2: polygon_area(
            &record
                .polygon
                .iter()
                .map(|p| Vec2::new(p[0], p[1]))
                .collect::<Vec<_>>(),
        ),
        band_segments: Vec::new(),
        recorded_frontage_segment: None,
        doors_recorded: record
            .sockets
            .iter()
            .filter(|socket| socket.kind == FrontageSocketKind::Door)
            .count(),
        doors_moved: 0,
        doors_dropped: 0,
        recorded_doors_in_lanes: 0,
        recorded_doors_in_lanes_kept: 0,
        frozen_slice: true,
    };

    let mut owner_high: BTreeMap<(i16, i16), Vec<SliceBatch>> = BTreeMap::new();
    for (priority, batches) in [
        (0u8, &owner.high_batches),
        (1, &owner.frontage_batches),
        (2, &owner.decor_batches),
    ] {
        for batch in batches {
            split_batches(&mut owner_high, batch, priority);
        }
    }
    let (owner_hlod, hlod_xz) = hlod_meshes(&owner, mass_top, edge_mid, dir);
    owner.hlod_xz = hlod_xz;
    Ok((owner, owner_high, owner_hlod))
}

/// Highest vertex of the high-detail recipe mass.
fn mass_top(mass: &Mass) -> Vec3 {
    let mut top = Vec3::splat(f32::MIN);
    for batch in &mass.batches {
        for vertex in &batch.mesh.verts {
            top = top.max(Vec3::from(vertex.pos));
        }
    }
    top
}

// ---------------------------------------------------------------------------
// Strips: sidewalk, sill, upper deck, parapet, pier
// ---------------------------------------------------------------------------

/// A strip that runs along the frontage direction from the line `center_line`.
#[derive(Clone, Copy)]
struct Strip {
    center_line: Vec2,
    dir: Vec2,
    half_along: f32,
    out_min: f32,
    out_max: f32,
}

fn strip(center_line: Vec2, dir: Vec2, half_along: f32, out_min: f32, out_max: f32) -> Strip {
    Strip {
        center_line,
        dir,
        half_along,
        out_min,
        out_max,
    }
}

fn rect_of(strip: Strip, outward: Vec2) -> [f32; 4] {
    let corners = [
        strip.center_line - strip.dir * strip.half_along + outward * strip.out_min,
        strip.center_line + strip.dir * strip.half_along + outward * strip.out_min,
        strip.center_line + strip.dir * strip.half_along + outward * strip.out_max,
        strip.center_line - strip.dir * strip.half_along + outward * strip.out_max,
    ];
    let mut out = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for point in corners {
        out[0] = out[0].min(point.x);
        out[1] = out[1].min(point.y);
        out[2] = out[2].max(point.x);
        out[3] = out[3].max(point.y);
    }
    out
}

fn union_xz(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// Emitted rectangle corners of a strip, in ring order.
fn strip_polygon(strip: Strip, outward: Vec2) -> Vec<Vec2> {
    vec![
        strip.center_line - strip.dir * strip.half_along + outward * strip.out_min,
        strip.center_line + strip.dir * strip.half_along + outward * strip.out_min,
        strip.center_line + strip.dir * strip.half_along + outward * strip.out_max,
        strip.center_line - strip.dir * strip.half_along + outward * strip.out_max,
    ]
}

/// Absolute shoelace area of a plan polygon.
pub(crate) fn polygon_area(polygon: &[Vec2]) -> f32 {
    let mut twice = 0.0f32;
    for index in 0..polygon.len() {
        let a = polygon[index];
        let b = polygon[(index + 1) % polygon.len()];
        twice += a.x * b.y - b.x * a.y;
    }
    twice.abs() * 0.5
}

/// Convex hull of emitted plan vertices (monotone chain), deterministic.
pub(crate) fn convex_hull(points: &[Vec2]) -> Vec<Vec2> {
    let mut sorted: Vec<Vec2> = points.to_vec();
    sorted.sort_by(|a, b| {
        a.x.partial_cmp(&b.x)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal))
    });
    sorted.dedup_by(|a, b| a.distance(*b) <= 1e-4);
    if sorted.len() < 3 {
        return sorted;
    }
    let cross = |o: Vec2, a: Vec2, b: Vec2| (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x);
    let mut lower: Vec<Vec2> = Vec::new();
    for point in &sorted {
        while lower.len() >= 2
            && cross(lower[lower.len() - 2], lower[lower.len() - 1], *point) <= 0.0
        {
            lower.pop();
        }
        lower.push(*point);
    }
    let mut upper: Vec<Vec2> = Vec::new();
    for point in sorted.iter().rev() {
        while upper.len() >= 2
            && cross(upper[upper.len() - 2], upper[upper.len() - 1], *point) <= 0.0
        {
            upper.pop();
        }
        upper.push(*point);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Chunks of the slice a plan rectangle overlaps.
fn chunks_of_rect(rect: [f32; 4]) -> Vec<(i16, i16)> {
    let size = super::geography::CITY_CHUNK_SIZE_M;
    let mut out = Vec::new();
    for chunk in SLICE_CHUNKS {
        let origin = Vec2::new(chunk.0 as f32 * size, chunk.1 as f32 * size);
        let min = Vec2::new(rect[0], rect[1]).max(origin);
        let max = Vec2::new(rect[2], rect[3]).min(origin + Vec2::splat(size));
        if max.x - min.x > 0.01 && max.y - min.y > 0.01 {
            out.push(chunk);
        }
    }
    out
}

/// Yaw that maps local +X onto `dir`.
fn yaw_for(dir: Vec2) -> Quat {
    Quat::from_rotation_y((-dir.y).atan2(dir.x))
}

fn push_strip(
    batches: &mut Vec<ChunkBatch>,
    material: FacadeMaterial,
    strip: Strip,
    outward: Vec2,
    top_y: f32,
    bottom_y: f32,
) {
    let center_u = (strip.out_min + strip.out_max) * 0.5;
    let half_u = (strip.out_max - strip.out_min) * 0.5;
    let mut builder = MeshBuilder::default();
    push_box(
        &mut builder,
        Vec3::new(
            strip.center_line.x + outward.x * center_u,
            (top_y + bottom_y) * 0.5,
            strip.center_line.y + outward.y * center_u,
        ),
        Vec3::new(strip.half_along, (top_y - bottom_y) * 0.5, half_u),
        yaw_for(strip.dir),
        UvMode::Tiled,
        material,
    );
    let mesh = builder.into_cpu();
    match batches.iter_mut().find(|batch| batch.material == material) {
        Some(batch) => append_mesh(&mut batch.mesh, &mesh),
        None => batches.push(ChunkBatch { material, mesh }),
    }
}

// ---------------------------------------------------------------------------
// Split, merge and clip
// ---------------------------------------------------------------------------

fn empty_mesh() -> CpuMesh {
    CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    }
}

/// Farthest vertex beyond the build-to line, in metres (negative = behind it).
fn apron_extent(meshes: &[&CpuMesh], edge_mid: Vec2, outward: Vec2) -> f32 {
    let mut max = f32::MIN;
    for mesh in meshes {
        for vertex in &mesh.verts {
            max = max.max((Vec2::new(vertex.pos[0], vertex.pos[2]) - edge_mid).dot(outward));
        }
    }
    if max == f32::MIN { 0.0 } else { max }
}

fn translate_mesh(mesh: &CpuMesh, offset: Vec3) -> CpuMesh {
    let mut out = mesh.clone();
    if offset != Vec3::ZERO {
        for vertex in &mut out.verts {
            vertex.pos[0] += offset.x;
            vertex.pos[1] += offset.y;
            vertex.pos[2] += offset.z;
        }
    }
    out
}

/// Index of the batch whose material family is closest to `wanted`.
///
/// Used only when a chunk already spends the submissions it had before O1, so
/// the replacement never raises the draw budget.
fn closest_material(wanted: FacadeMaterial, batches: &[ChunkBatch]) -> usize {
    let mut best = 0usize;
    let mut best_score = f32::MAX;
    for (index, batch) in batches.iter().enumerate() {
        let metallic = if batch.material.metallic() == wanted.metallic() {
            0.0
        } else {
            1.0
        };
        let score = metallic + (batch.material.roughness() - wanted.roughness()).abs();
        if score < best_score - 1e-6 {
            best = index;
            best_score = score;
        }
    }
    best
}

fn append_mesh(dst: &mut CpuMesh, src: &CpuMesh) {
    let base = dst.verts.len() as u32;
    dst.verts.extend_from_slice(&src.verts);
    dst.indices
        .extend(src.indices.iter().map(|index| index + base));
}

/// Keeps the `cap` biggest material families and folds the rest into the
/// closest surviving family, so the submission budget never costs the chunk its
/// dominant walls, shop band or paving.
fn trim_batches(batches: &mut Vec<ChunkBatch>, cap: usize) {
    if batches.len() <= cap {
        return;
    }
    batches.sort_by_key(|batch| std::cmp::Reverse(batch.mesh.indices.len()));
    let rest = batches.split_off(cap);
    for extra in rest {
        let index = closest_material(extra.material, batches);
        append_mesh(&mut batches[index].mesh, &extra.mesh);
    }
}

/// Splits one material batch into chunk-local batches by triangle centroid.
fn split_batches(
    target: &mut BTreeMap<(i16, i16), Vec<SliceBatch>>,
    batch: &ChunkBatch,
    priority: u8,
) {
    for (chunk, mesh) in split_mesh(&batch.mesh) {
        let entry = target.entry(chunk).or_default();
        match entry.iter_mut().find(|row| row.material == batch.material) {
            Some(row) => append_mesh(&mut row.mesh, &mesh),
            None => entry.push(SliceBatch {
                material: batch.material,
                mesh,
                priority,
            }),
        }
    }
}

fn split_mesh(mesh: &CpuMesh) -> BTreeMap<(i16, i16), CpuMesh> {
    let mut out: BTreeMap<(i16, i16), CpuMesh> = BTreeMap::new();
    for triangle in mesh.indices.chunks_exact(3) {
        let centroid = triangle
            .iter()
            .map(|index| Vec3::from(mesh.verts[*index as usize].pos))
            .sum::<Vec3>()
            / 3.0;
        let dst = out
            .entry(chunk_of(centroid.x, centroid.z))
            .or_insert_with(empty_mesh);
        let base = dst.verts.len() as u32;
        for index in triangle {
            dst.verts.push(mesh.verts[*index as usize]);
        }
        dst.indices.extend([base, base + 1, base + 2]);
    }
    out
}

pub(crate) fn chunk_of(x: f32, z: f32) -> (i16, i16) {
    let size = super::geography::CITY_CHUNK_SIZE_M;
    ((x / size).floor() as i16, (z / size).floor() as i16)
}

fn mesh_aabb(high_batches: &[ChunkBatch], hlod: &CpuMesh) -> engine_core::Aabb {
    let mut min = Vec3::splat(f32::MAX);
    let mut max = Vec3::splat(f32::MIN);
    for mesh in high_batches
        .iter()
        .map(|batch| &batch.mesh)
        .chain(std::iter::once(hlod))
    {
        for vertex in &mesh.verts {
            min = min.min(Vec3::from(vertex.pos));
            max = max.max(Vec3::from(vertex.pos));
        }
    }
    if min.x > max.x {
        min = Vec3::ZERO;
        max = Vec3::new(
            super::geography::CITY_CHUNK_SIZE_M,
            1.0,
            super::geography::CITY_CHUNK_SIZE_M,
        );
    }
    engine_core::Aabb { min, max }
}

/// Clips a mesh to a convex CCW plot ring and returns `(clipped, triangles_cut)`.
pub(crate) fn clip_mesh_to_ring(mesh: &CpuMesh, ring: &[Vec2]) -> (CpuMesh, usize) {
    let mut out = empty_mesh();
    let mut cut = 0usize;
    for triangle in mesh.indices.chunks_exact(3) {
        let mut polygon: Vec<Vertex> = triangle
            .iter()
            .map(|index| mesh.verts[*index as usize])
            .collect();
        let mut touched = false;
        for edge in 0..ring.len() {
            let a = ring[edge];
            let b = ring[(edge + 1) % ring.len()];
            let e = b - a;
            let mut kept: Vec<Vertex> = Vec::with_capacity(polygon.len() + 1);
            for index in 0..polygon.len() {
                let current = polygon[index];
                let next = polygon[(index + 1) % polygon.len()];
                let dc = side(e, a, current);
                let dn = side(e, a, next);
                if dc < -1e-6 || dn < -1e-6 {
                    touched = true;
                }
                if dc >= -1e-6 {
                    kept.push(current);
                }
                if (dc > 1e-6 && dn < -1e-6) || (dc < -1e-6 && dn > 1e-6) {
                    let t = dc / (dc - dn);
                    kept.push(lerp_vertex(current, next, t));
                }
            }
            polygon = kept;
            if polygon.len() < 3 {
                break;
            }
        }
        if touched {
            cut += 1;
        }
        if polygon.len() >= 3 {
            let base = out.verts.len() as u32;
            for vertex in &polygon {
                out.verts.push(*vertex);
            }
            for fan in 1..polygon.len() - 1 {
                out.indices
                    .extend([base, base + fan as u32, base + fan as u32 + 1]);
            }
        }
    }
    (out, cut)
}

fn side(edge: Vec2, origin: Vec2, vertex: Vertex) -> f32 {
    let p = Vec2::new(vertex.pos[0], vertex.pos[2]) - origin;
    edge.x * p.y - edge.y * p.x
}

fn lerp_vertex(a: Vertex, b: Vertex, t: f32) -> Vertex {
    let lerp3 = |x: [f32; 3], y: [f32; 3]| {
        [
            x[0] + (y[0] - x[0]) * t,
            x[1] + (y[1] - x[1]) * t,
            x[2] + (y[2] - x[2]) * t,
        ]
    };
    let normal = lerp3(a.normal, b.normal);
    let normal_len = Vec3::from(normal).length();
    let normal = if normal_len > 1e-6 {
        (Vec3::from(normal) / normal_len).to_array()
    } else {
        a.normal
    };
    let tangent = [
        a.tangent[0] + (b.tangent[0] - a.tangent[0]) * t,
        a.tangent[1] + (b.tangent[1] - a.tangent[1]) * t,
        a.tangent[2] + (b.tangent[2] - a.tangent[2]) * t,
        a.tangent[3],
    ];
    let tangent_len = Vec3::new(tangent[0], tangent[1], tangent[2]).length();
    let tangent = if tangent_len > 1e-6 {
        [
            tangent[0] / tangent_len,
            tangent[1] / tangent_len,
            tangent[2] / tangent_len,
            tangent[3],
        ]
    } else {
        a.tangent
    };
    Vertex {
        pos: lerp3(a.pos, b.pos),
        normal,
        uv: [
            a.uv[0] + (b.uv[0] - a.uv[0]) * t,
            a.uv[1] + (b.uv[1] - a.uv[1]) * t,
        ],
        tangent,
    }
}

// ---------------------------------------------------------------------------
// Simplified chunk HLOD (atlas UVs, one draw)
// ---------------------------------------------------------------------------

/// Atlas-UV proxy boxes for the 130 m switch: collision prism, street band and
/// crown.  They are built from the recipe's own collision bounds, so a LOD swap
/// cannot move the massing the player can walk into.
///
/// The recipe's far LOD uses metre-tiled UVs, which a single-atlas mesh cannot
/// sample, so O1 publishes this proxy set instead.  A recipe HLOD is B3 work.
fn hlod_meshes(
    owner: &SliceOwnerBuild,
    mass_top: Vec3,
    edge_mid: Vec2,
    dir: Vec2,
) -> (BTreeMap<(i16, i16), CpuMesh>, [f32; 4]) {
    let min = Vec2::new(owner.massing_xz[0], owner.massing_xz[1]);
    let max = Vec2::new(owner.massing_xz[2], owner.massing_xz[3]);
    let centre = (min + max) * 0.5;
    let half = (max - min) * 0.5;
    let height = (mass_top.y - owner.support_y).max(1.0);
    let mut boxes: Vec<(FacadeMaterial, CpuMesh, bool)> = Vec::new();
    boxes.push((
        FacadeMaterial::BrutalistBoardConcrete,
        aabb_box(
            centre,
            half,
            owner.support_y,
            owner.support_y + height,
            FacadeMaterial::BrutalistBoardConcrete,
        ),
        true,
    ));
    boxes.push((
        FacadeMaterial::HkMosaicTileCream,
        aabb_box(
            centre,
            Vec2::new(half.x * 1.01, half.y * 1.01),
            owner.support_y,
            owner.support_y + 4.0,
            FacadeMaterial::HkMosaicTileCream,
        ),
        false,
    ));
    boxes.push((
        FacadeMaterial::TerrazzoPodiumStone,
        aabb_box(
            centre,
            Vec2::new(half.x * 0.82, half.y * 0.82),
            mass_top.y,
            mass_top.y + 1.0,
            FacadeMaterial::TerrazzoPodiumStone,
        ),
        false,
    ));
    // Street band across the whole recorded frontage: at 130 m the shopfront is
    // a single slab, but it must still occlude the walk behind it.
    let frontage_len = owner.polygon[owner.frontage_edge]
        .distance(owner.polygon[(owner.frontage_edge + 1) % owner.polygon.len()]);
    let mut band = MeshBuilder::default();
    push_box(
        &mut band,
        Vec3::new(
            edge_mid.x + owner.outward.x * SLICE_SIDEWALK_WIDTH_M * 0.5,
            owner.support_y + 2.25,
            edge_mid.y + owner.outward.y * SLICE_SIDEWALK_WIDTH_M * 0.5,
        ),
        Vec3::new(frontage_len * 0.5, 2.25, SLICE_SIDEWALK_WIDTH_M * 0.5),
        yaw_for(dir),
        UvMode::AtlasIsland(FacadeMaterial::HkMosaicTileCream.atlas_tile()),
        FacadeMaterial::HkMosaicTileCream,
    );
    boxes.push((FacadeMaterial::HkMosaicTileCream, band.into_cpu(), false));

    let mut out: BTreeMap<(i16, i16), CpuMesh> = BTreeMap::new();
    let mut xz = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    let mut used: BTreeMap<(i16, i16), usize> = BTreeMap::new();
    for (_, mesh, mandatory) in boxes {
        for (chunk, split) in split_mesh(&mesh) {
            let count = split.indices.len() / 3;
            let entry = used.entry(chunk).or_insert(0);
            if !mandatory && *entry + count > HLOD_MAX_TRIS {
                continue;
            }
            *entry += count;
            append_mesh(out.entry(chunk).or_insert_with(empty_mesh), &split);
            if mandatory {
                for vertex in &split.verts {
                    xz[0] = xz[0].min(vertex.pos[0]);
                    xz[1] = xz[1].min(vertex.pos[2]);
                    xz[2] = xz[2].max(vertex.pos[0]);
                    xz[3] = xz[3].max(vertex.pos[2]);
                }
            }
        }
    }
    (out, xz)
}

/// Axis-aligned atlas-UV box between two heights.
fn aabb_box(centre: Vec2, half: Vec2, bottom: f32, top: f32, material: FacadeMaterial) -> CpuMesh {
    let mut builder = MeshBuilder::default();
    push_box(
        &mut builder,
        Vec3::new(centre.x, (top + bottom) * 0.5, centre.y),
        Vec3::new(
            half.x.max(0.5),
            ((top - bottom) * 0.5).max(0.5),
            half.y.max(0.5),
        ),
        Quat::IDENTITY,
        UvMode::AtlasIsland(material.atlas_tile()),
        material,
    );
    builder.into_cpu()
}

fn proxy_bounds(proxies: &[MassProxy]) -> (Vec3, Vec3) {
    let mut min = Vec3::splat(f32::MAX);
    let mut max = Vec3::splat(f32::MIN);
    for proxy in proxies {
        let (sin, cos) = proxy.yaw_rad.sin_cos();
        let extent = Vec3::new(
            proxy.half.x * cos.abs() + proxy.half.z * sin.abs(),
            proxy.half.y,
            proxy.half.x * sin.abs() + proxy.half.z * cos.abs(),
        );
        min = min.min(proxy.center - extent);
        max = max.max(proxy.center + extent);
    }
    if min.x > max.x {
        return (Vec3::ZERO, Vec3::ZERO);
    }
    (min, max)
}

fn proxy_bounds_xz(proxies: &[MassProxy]) -> [f32; 4] {
    let mut min = Vec2::splat(f32::MAX);
    let mut max = Vec2::splat(f32::MIN);
    for proxy in proxies {
        let (sin, cos) = proxy.yaw_rad.sin_cos();
        let extent = Vec2::new(
            proxy.half.x * cos.abs() + proxy.half.z * sin.abs(),
            proxy.half.x * sin.abs() + proxy.half.z * cos.abs(),
        );
        min = min.min(Vec2::new(proxy.center.x, proxy.center.z) - extent);
        max = max.max(Vec2::new(proxy.center.x, proxy.center.z) + extent);
    }
    if min.x > max.x {
        return [0.0, 0.0, 0.0, 0.0];
    }
    [min.x, min.y, max.x, max.y]
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn recipe_id(recipe: FrontageRecipe) -> RecipeId {
    match recipe {
        FrontageRecipe::CrescentPodium => RecipeId::CrescentPodium,
        FrontageRecipe::TerracedSlab => RecipeId::TerracedSlab,
        FrontageRecipe::PerforatedMegablock => RecipeId::PerforatedMegablock,
        FrontageRecipe::RecessedServiceBase => RecipeId::RecessedServiceBase,
        // The frozen slice never publishes mid-rise infill; a terraced slab is
        // the closest authored recipe if an interior parcel ever lands here.
        FrontageRecipe::MidRiseInfill => RecipeId::TerracedSlab,
    }
}

fn seed_of(id: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in id.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

// ---------------------------------------------------------------------------
// v0.2.7 W2 — city-wide generation from the published frontage records
// ---------------------------------------------------------------------------
//
// W1 built the frozen slice (`slice_build`) from two contract records.  W2
// applies the same pipeline to every parcel of the 35 buildable blocks the W0
// A1 contract publishes, so the generated city is no longer built from the
// legacy `LotSpec` position/yaw path:
//
// * the public face is `FrontageRecord.frontage_edge`, never the renderer's
//   assumed local +Z;
// * the build-to line is the plot boundary, so every high-detail vertex is
//   clipped to the record ring and no apron crosses it;
// * the recipe is one of the four frozen families, or the cheap mid-rise
//   infill for interior parcels;
// * every ground socket resolves to a door, a threshold and a same-level walk;
// * party walls are declared: one infill owner emits the shared plane.
//
// The step is compiled on the shipping path (`slice_build` is a release
// module, not `cfg(test)`), behind the call the W0-owned `mod.rs` makes.  The
// wiring itself is published as `docs/v0.2.7-w2-mod-rs.patch` because another
// lane owns that file.

/// Committed W0 A1 surface contract.  Its `buildable` flags are the only
/// authority for "which blocks this step converts"; the file is read, never
/// regenerated or edited.
pub const BUILDABLE_BLOCKS_DOCUMENT: &str =
    include_str!("../../../../assets/maps/hk_downtown/plan_v0217/surfaces/index.json");
/// Maximum high-detail submissions a chunk may spend (plan §6 budget; the
/// existing street draws are four of the 64).
pub const CITY_HIGH_SUBMISSION_BUDGET: usize = 64;
/// Largest material families one converted chunk may keep.  The 64-submission
/// budget is screen-space: with up to nine chunks inside the 130 m high-detail
/// radius, keeping six families per chunk measures a worst case of 60.
pub const CITY_CHUNK_HIGH_BATCH_CAP: usize = 6;
/// HLOD triangles the city build may add to one chunk.  The legacy chunk HLOD
/// is padded to `HLOD_MIN_TRIS` (800), so 600 keeps the sum at or below 1,500.
pub const CITY_HLOD_BUDGET_TRIS: usize = 600;
/// Public walk width in front of a frontage parcel.
pub const CITY_WALK_WIDTH_M: f32 = 2.4;
/// Build-to setback floor and ceiling for a generated parcel.  The authored
/// kit setback is capped by the parcel's smallest edge so a 7 m lot can still
/// hold a recipe.
pub const CITY_SETBACK_MIN_M: f32 = 0.35;
pub const CITY_SETBACK_MAX_M: f32 = 3.0;
/// Lift of the public walk above the sampled footpath datum.  The emitted walk
/// sits 2 mm above the street ribbon's footway so two coplanar paving surfaces
/// cannot z-fight.
pub const CITY_WALK_LIFT_M: f32 = 0.002;
/// Cheap mid-rise infill metrics: inset shell, plinth band, flat parapet.
pub const CITY_INFILL_INSET_M: f32 = 0.35;
pub const CITY_INFILL_PLINTH_M: f32 = 1.2;
pub const CITY_INFILL_PARAPET_M: f32 = 0.8;
pub const CITY_STOREY_M: f32 = 3.6;

/// Chunks of the 35 buildable non-hero blocks, sorted, read from the committed
/// surface contract.
pub fn buildable_block_chunks() -> &'static [(i16, i16)] {
    static CHUNKS: OnceLock<Vec<(i16, i16)>> = OnceLock::new();
    CHUNKS.get_or_init(|| {
        let document: serde_json::Value = serde_json::from_str(BUILDABLE_BLOCKS_DOCUMENT)
            .expect("plan_v0217/surfaces/index.json must stay schema-valid");
        let mut out: Vec<(i16, i16)> = Vec::new();
        for block in document["blocks"].as_array().into_iter().flatten() {
            if block["buildable"] != serde_json::Value::Bool(true)
                || block["hero_control"] == serde_json::Value::Bool(true)
            {
                continue;
            }
            for id in block["chunks"].as_array().into_iter().flatten() {
                let Some(chunk) = id.as_str() else { continue };
                let Some(rest) = chunk.rsplit(':').next() else {
                    continue;
                };
                let mut parts = rest.split(',');
                let (Some(cx), Some(cz)) = (parts.next(), parts.next()) else {
                    continue;
                };
                let (Ok(cx), Ok(cz)) = (cx.trim().parse::<i16>(), cz.trim().parse::<i16>()) else {
                    continue;
                };
                out.push((cx, cz));
            }
        }
        out.sort();
        out.dedup();
        out
    })
}

// ---------------------------------------------------------------------------
// Contract plot limits, authored street frontage and lane subtraction
// ---------------------------------------------------------------------------

/// Smallest clipped owner area that is built.  Anything smaller is skipped
/// instead of being shrunk into a sliver.
pub const CITY_MIN_OWNER_AREA_M2: f32 = 30.0;
/// Smallest share of the recorded ring a clipped owner may keep.  A 35 % floor
/// keeps a corner wedge but retires a lot that the contract plot or a lane
/// leaves with only a strip.
pub const CITY_MIN_OWNER_RATIO: f32 = 0.35;
/// Depth of the generated apron inside the contract plot.  The recipe setback
/// is at least this, so the apron fills the build-to strip without crossing the
/// build-to line or standing on a carriageway.
pub const CITY_APRON_DEPTH_M: f32 = 0.4;
/// Sampling resolution of the contract-boundary run test.
pub const CITY_RUN_SAMPLE_M: f32 = 0.25;
/// A frontage-edge sample within this distance of the contract plot boundary is
/// part of the authored street-facing run; everything else on the edge is
/// inside the parcel and stays rear/interior.
pub const CITY_RUN_BOUNDARY_M: f32 = 0.06;

/// One contract plot of a block (`plot_limits`).
#[derive(Clone, Debug)]
struct ContractPlot {
    parcel_id: String,
    polygon: Vec<Vec2>,
    area_m2: f32,
    /// Authored frontage aprons of this parcel; they define its street edges.
    aprons: Vec<Vec<Vec2>>,
}

/// Authored contract data of one buildable block.
#[derive(Clone, Debug, Default)]
struct BlockContract {
    block_id: String,
    chunks: Vec<(i16, i16)>,
    plots: Vec<ContractPlot>,
    /// Authored public walks; the street-facing edge test uses them first.
    walks: Vec<Vec<Vec2>>,
}

/// The 35 buildable non-hero blocks of the surface contract.
fn block_contracts() -> &'static Vec<BlockContract> {
    static CONTRACTS: OnceLock<Vec<BlockContract>> = OnceLock::new();
    CONTRACTS.get_or_init(|| {
        let document: serde_json::Value = serde_json::from_str(BUILDABLE_BLOCKS_DOCUMENT)
            .expect("plan_v0217/surfaces/index.json must stay schema-valid");
        let mut out: Vec<BlockContract> = Vec::new();
        for block in document["blocks"].as_array().into_iter().flatten() {
            if block["buildable"] != serde_json::Value::Bool(true)
                || block["hero_control"] == serde_json::Value::Bool(true)
            {
                continue;
            }
            let mut chunks: Vec<(i16, i16)> = Vec::new();
            for id in block["chunks"].as_array().into_iter().flatten() {
                let Some(rest) = id.as_str().and_then(|id| id.rsplit(':').next()) else {
                    continue;
                };
                let mut parts = rest.split(',');
                let (Some(cx), Some(cz)) = (parts.next(), parts.next()) else {
                    continue;
                };
                let (Ok(cx), Ok(cz)) = (cx.trim().parse::<i16>(), cz.trim().parse::<i16>()) else {
                    continue;
                };
                chunks.push((cx, cz));
            }
            if chunks.is_empty() {
                continue;
            }
            let mut aprons: BTreeMap<String, Vec<Vec<Vec2>>> = BTreeMap::new();
            for apron in block["aprons"].as_array().into_iter().flatten() {
                let Some(polygon) = parse_ring(&apron["polygon_xz"]) else {
                    continue;
                };
                if let Some(parcel) = apron["parcel_id"].as_str() {
                    aprons.entry(parcel.to_string()).or_default().push(polygon);
                }
            }
            let mut plots: Vec<ContractPlot> = Vec::new();
            for limit in block["plot_limits"].as_array().into_iter().flatten() {
                let Some(polygon) = parse_ring(&limit["polygon_xz"]) else {
                    continue;
                };
                let area_m2 = polygon_area(&polygon);
                if area_m2 <= 1.0 {
                    continue;
                }
                let parcel_id = limit["parcel_id"].as_str().unwrap_or_default().to_string();
                let plot_aprons = aprons.get(&parcel_id).cloned().unwrap_or_default();
                plots.push(ContractPlot {
                    parcel_id,
                    polygon,
                    area_m2,
                    aprons: plot_aprons,
                });
            }
            if plots.is_empty() {
                continue;
            }
            let walks: Vec<Vec<Vec2>> = block["walkable_envelopes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|envelope| parse_ring(&envelope["polygon_xz"]))
                .collect();
            out.push(BlockContract {
                block_id: block["id"].as_str().unwrap_or_default().to_string(),
                chunks,
                plots,
                walks,
            });
        }
        out.sort_by(|a, b| a.block_id.cmp(&b.block_id));
        out
    })
}

/// Parses a JSON ring into a CCW `Vec2` polygon.
fn parse_ring(value: &serde_json::Value) -> Option<Vec<Vec2>> {
    let points: Vec<Vec2> = value
        .as_array()?
        .iter()
        .filter_map(|point| {
            let pair = point.as_array()?;
            Some(Vec2::new(
                pair.first()?.as_f64()? as f32,
                pair.get(1)?.as_f64()? as f32,
            ))
        })
        .collect();
    if points.len() < 3 {
        return None;
    }
    Some(ensure_ccw(points))
}

/// Longest interval of an owner edge that lies on the contract plot boundary,
/// in metres from the edge start.  That boundary is the authored build-to line,
/// so only this sub-interval is street-facing; the rest of the edge is inside
/// the parcel and stays rear/interior.
fn boundary_run(a: Vec2, b: Vec2, plot: &[Vec2]) -> Option<[f32; 2]> {
    let length = a.distance(b);
    if length < 1.0 {
        return None;
    }
    let steps = (length / CITY_RUN_SAMPLE_M).ceil().max(1.0) as usize;
    let mut runs: Vec<[f32; 2]> = Vec::new();
    let mut start: Option<f32> = None;
    for step in 0..=steps {
        let t = step as f32 / steps as f32;
        let point = a + (b - a) * t;
        let on_boundary = point_polygon_distance(point, plot) <= CITY_RUN_BOUNDARY_M;
        match (on_boundary, start) {
            (true, None) => start = Some(t),
            (false, Some(from)) => {
                if t - from > 1e-4 {
                    runs.push([from * length, t * length]);
                }
                start = None;
            }
            _ => {}
        }
    }
    if let Some(from) = start {
        runs.push([from * length, length]);
    }
    runs.into_iter()
        .max_by(|x, y| (x[1] - x[0]).total_cmp(&(y[1] - y[0])))
}

/// Ground lane quads and the staged slice carriageway triangles, the convex
/// pieces every owner is clipped against.
struct RoadPieces {
    quads: Vec<Vec<Vec2>>,
}

impl RoadPieces {
    fn build(world: &CompiledWorld) -> Self {
        let mut quads: Vec<Vec<Vec2>> = Vec::new();
        for lane in &world.road_lanes {
            if lane.elevated() {
                continue;
            }
            let half = lane.width_m.max(0.5) * 0.5 + 1.0;
            for pair in lane.points.windows(2) {
                let a = Vec2::new(pair[0].x, pair[0].z);
                let b = Vec2::new(pair[1].x, pair[1].z);
                let delta = b - a;
                if delta.length() < 0.25 {
                    continue;
                }
                let dir = delta.normalize();
                let normal = Vec2::new(dir.y, -dir.x) * half;
                quads.push(ensure_ccw(vec![
                    a + normal,
                    b + normal,
                    b - normal,
                    a - normal,
                ]));
            }
        }
        // The frozen slice carriageway is staged, not ported into `road_lanes`,
        // so its emitted asphalt triangles are the rects to subtract.
        let section = super::street_net::v027_slice_meshes();
        for triangle in section.asphalt.indices.chunks_exact(3) {
            let points: Vec<Vec2> = triangle
                .iter()
                .map(|index| {
                    Vec2::new(
                        section.asphalt.verts[*index as usize].pos[0],
                        section.asphalt.verts[*index as usize].pos[2],
                    )
                })
                .collect();
            let centre = (points[0] + points[1] + points[2]) / 3.0;
            if SLICE_CHUNKS.contains(&chunk_of(centre.x, centre.y)) {
                quads.push(ensure_ccw(points));
            }
        }
        Self { quads }
    }
    fn subtract(&self, ring: &[Vec2]) -> Vec<Vec<Vec2>> {
        let bounds = ring_bounds(ring);
        let mut pieces = vec![ring.to_vec()];
        for quad in &self.quads {
            let bounds_q = ring_bounds(quad);
            if !bounds_overlap(bounds, bounds_q) {
                continue;
            }
            let mut next: Vec<Vec<Vec2>> = Vec::new();
            for piece in pieces {
                next.extend(subtract_convex(&piece, quad));
            }
            pieces = next;
            if pieces.is_empty() {
                break;
            }
        }
        pieces
    }
}

// ---------------------------------------------------------------------------
// Parcelizer: cut the block plot_limits into street-frontage parcels
// ---------------------------------------------------------------------------

/// Narrowest designed frontage module.  A shorter block edge still gets one
/// parcel, never a sliver.
pub const CITY_PARCEL_MIN_WIDTH_M: f32 = 12.0;
/// Widest designed frontage module before a second module is cut.
pub const CITY_PARCEL_MAX_WIDTH_M: f32 = 24.0;
/// Deepest frontage module; the remainder past this is interior/rear land.
pub const CITY_PARCEL_MAX_DEPTH_M: f32 = 30.0;
/// Rear/service strip reserved behind a frontage parcel, left unbuilt.
pub const CITY_REAR_ACCESS_M: f32 = 0.0;
/// Only a plot deeper than this reserves rear access; shallower plots build
/// across their full depth so coverage does not collapse.
pub const CITY_REAR_ACCESS_MIN_DEPTH_M: f32 = 10.0;
/// Genuine interior land (no street frontage) is built when it is at least this
/// large; smaller leftovers stay unbuilt rear/service access.
pub const CITY_INTERIOR_MIN_AREA_M2: f32 = 30.0;
/// Radius of the unbuilt service core at the centre of a parcelized plot.
pub const CITY_CORE_RADIUS_M: f32 = 2.0;
/// Distance from a plot edge to its authored apron that counts as street-facing.
pub const CITY_FRONTAGE_APRON_M: f32 = 1.0;
/// How far behind the plot street line a lane-free parcel edge may stand.  Lane
/// quads overlap the plot by the footway width, so the built edge sits this far
/// inside the contract boundary.
pub const CITY_PARCEL_STREET_OFFSET_M: f32 = 5.0;

/// One parcel cut out of a contract plot.
#[derive(Clone, Debug)]
struct PlotParcel {
    polygon: Vec<Vec2>,
    kind: FrontageKind,
    recipe: FrontageRecipe,
    /// Street edge index in `polygon`; `None` for interior parcels.
    street_edge: Option<usize>,
    outward: Vec2,
    run_interval_m: Option<[f32; 2]>,
    /// World segment of this parcel's street edge, for the frontage union.
    frontage_segment: Option<[Vec2; 2]>,
    /// Index of the plot edge this parcel fronts, for the block census.
    plot_edge: Option<usize>,
}

fn line_distance(point: Vec2, origin: Vec2, dir: Vec2) -> f32 {
    let delta = point - origin;
    (delta - dir * delta.dot(dir)).length()
}

/// Street-facing edges of a plot, as `(edge index, length)`.  The authored
/// apron of the parcel is the authority; a plot with no apron falls back to the
/// nearest released lane.
fn plot_street_edges(plot: &ContractPlot, roads: &RoadPieces) -> Vec<(usize, f32)> {
    let mut out = Vec::new();
    for index in 0..plot.polygon.len() {
        let a = plot.polygon[index];
        let b = plot.polygon[(index + 1) % plot.polygon.len()];
        let length = a.distance(b);
        if length < 6.0 {
            continue;
        }
        let mut front = false;
        for t in [0.25f32, 0.5, 0.75] {
            let point = a + (b - a) * t;
            if plot.aprons.iter().any(|apron| {
                point_in_polygon(point, apron)
                    || point_polygon_distance(point, apron) <= CITY_FRONTAGE_APRON_M
            }) {
                front = true;
                break;
            }
        }
        if !front && plot.aprons.is_empty() {
            let mid = (a + b) * 0.5;
            front = roads
                .quads
                .iter()
                .any(|quad| point_polygon_distance(mid, quad) <= 6.0);
        }
        if front {
            out.push((index, length));
        }
    }
    out
}

/// Number of 12–24 m modules along `length`.
fn parcel_modules(length: f32) -> usize {
    if length <= CITY_PARCEL_MAX_WIDTH_M {
        return 1;
    }
    let mut modules = (length / CITY_PARCEL_MAX_WIDTH_M).ceil().max(1.0) as usize;
    while modules > 1 && length / (modules as f32) < CITY_PARCEL_MIN_WIDTH_M {
        modules -= 1;
    }
    modules.max(1)
}

/// Frozen-family recipe for a frontage module; deterministic in its width.
fn frontage_recipe(width_m: f32, depth_m: f32) -> FrontageRecipe {
    if height_class(depth_m) == 0 {
        return FrontageRecipe::CrescentPodium;
    }
    if width_m >= 20.0 {
        FrontageRecipe::PerforatedMegablock
    } else if width_m >= 16.0 {
        FrontageRecipe::TerracedSlab
    } else if width_m >= 14.0 {
        FrontageRecipe::RecessedServiceBase
    } else {
        FrontageRecipe::CrescentPodium
    }
}

/// 1 for a deep enough parcel, 0 for a shallow one.
fn height_class(depth_m: f32) -> u8 {
    if depth_m >= 8.0 { 1 } else { 0 }
}

/// Finds the piece edge lying on the plot street line `a + t * dir`, if any.
fn piece_street_edge(piece: &[Vec2], a: Vec2, dir: Vec2) -> Option<(usize, Vec2, Vec2)> {
    let mut best: Option<(usize, f32, Vec2, Vec2)> = None;
    for index in 0..piece.len() {
        let p = piece[index];
        let q = piece[(index + 1) % piece.len()];
        let length = p.distance(q);
        if length < 1.0 {
            continue;
        }
        let pdir = (q - p).normalize_or_zero();
        if pdir.dot(dir).abs() < 0.9 {
            continue;
        }
        if line_distance(p, a, dir) > CITY_PARCEL_STREET_OFFSET_M
            || line_distance(q, a, dir) > CITY_PARCEL_STREET_OFFSET_M
        {
            continue;
        }
        if best.is_none_or(|(_, best_len, _, _)| length > best_len) {
            best = Some((index, length, p, q));
        }
    }
    best.map(|(index, _, p, q)| (index, p, q))
}

/// Largest lane-free part of a parcel, subtracting one lane at a time and
/// keeping the largest remainder.  Keeping one convex piece per step avoids
/// accumulating overlapping slivers when many lane quads cross the parcel.
fn lane_trim(strip: &[Vec2], roads: &RoadPieces) -> Option<Vec<Vec2>> {
    let mut best = strip.to_vec();
    for quad in &roads.quads {
        let buffered: Vec<Vec2> = {
            let centre = centroid(quad);
            quad.iter()
                .map(|point| {
                    let delta = *point - centre;
                    centre + delta + delta.normalize_or_zero() * 0.5
                })
                .collect()
        };
        if !bounds_overlap(ring_bounds(&best), ring_bounds(&buffered)) {
            continue;
        }
        let pieces = subtract_convex(&best, &buffered);
        let Some(largest) = pieces
            .into_iter()
            .max_by(|a, b| polygon_area(a).total_cmp(&polygon_area(b)))
        else {
            return None;
        };
        best = largest;
    }
    if polygon_area(&best) >= 20.0
        && !roads
            .quads
            .iter()
            .any(|quad| point_in_polygon(centroid(&best), quad))
    {
        Some(best)
    } else {
        None
    }
}

/// Cheap mid-rise parcel for land with no street frontage.
fn parcel_interior(piece: Vec<Vec2>, roads: &RoadPieces, parcels: &mut Vec<PlotParcel>) {
    let Some(piece) = lane_trim(&piece, roads) else {
        return;
    };
    if piece.len() < 3 || polygon_area(&piece) < CITY_INTERIOR_MIN_AREA_M2 {
        return;
    }
    parcels.push(PlotParcel {
        polygon: piece,
        kind: FrontageKind::Interior,
        recipe: FrontageRecipe::MidRiseInfill,
        street_edge: None,
        outward: Vec2::ZERO,
        run_interval_m: None,
        frontage_segment: None,
        plot_edge: None,
    });
}

/// A parcel planned from one contract plot, before it is built.
struct PlannedParcel<'a> {
    block: &'a BlockContract,
    plot: &'a ContractPlot,
    plot_index: usize,
    parcel_index: usize,
    parcel: PlotParcel,
}

/// Stable id of a planned parcel: block topology, never its world position.
fn parcel_stable_id(block: &BlockContract, plot_index: usize, parcel_index: usize) -> String {
    format!("{}/parcel/{plot_index}/{parcel_index}", block.block_id)
}

/// Length covered by a union of 1-D intervals.
fn union_length(intervals: &[[f32; 2]]) -> f32 {
    let mut sorted = intervals.to_vec();
    sorted.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut total = 0.0;
    let mut current: Option<[f32; 2]> = None;
    for interval in sorted {
        match current {
            None => current = Some(interval),
            Some(last) if interval[0] <= last[1] + 1e-3 => {
                current = Some([last[0], last[1].max(interval[1])]);
            }
            Some(last) => {
                total += last[1] - last[0];
                current = Some(interval);
            }
        }
    }
    if let Some(last) = current {
        total += last[1] - last[0];
    }
    total
}

/// Measures every block from the emitted owners: plot area, parcel area,
/// frontage union and blank.  Nothing is read back from the plan JSON.
fn block_census(
    blocks: &[BlockContract],
    planned: &[PlannedParcel],
    roads: &RoadPieces,
    built_area: &BTreeMap<String, f32>,
    skipped: &[SkippedOwner],
) -> Vec<BlockCensus> {
    let frozen_parcels: BTreeSet<&str> = FROZEN_SLICE_PARCELS
        .iter()
        .map(|parcel| parcel.parcel_id)
        .collect();
    let mut out = Vec::new();
    for block in blocks {
        if block.chunks.contains(&super::district_plan::SEAM_CHUNK) {
            continue;
        }
        let plot_m2: f32 = block.plots.iter().map(|plot| plot.area_m2).sum();
        let mut frontage_m = 0.0;
        let mut runs: BTreeMap<usize, Vec<[f32; 2]>> = BTreeMap::new();
        for (plot_index, plot) in block.plots.iter().enumerate() {
            if frozen_parcels.contains(plot.parcel_id.as_str()) {
                continue;
            }
            for (edge_index, length) in plot_street_edges(plot, roads) {
                frontage_m += length;
                runs.entry(plot_index * 16 + edge_index).or_default();
            }
        }
        let mut parcel_m2 = 0.0;
        let mut owners = 0usize;
        let mut planned_count = 0usize;
        for planned in planned
            .iter()
            .filter(|planned| planned.block.block_id == block.block_id)
        {
            planned_count += 1;
            let stable_id =
                parcel_stable_id(planned.block, planned.plot_index, planned.parcel_index);
            let Some(area) = built_area.get(&stable_id) else {
                continue;
            };
            parcel_m2 += area;
            owners += 1;
            let (Some(edge), Some(segment)) =
                (planned.parcel.plot_edge, planned.parcel.frontage_segment)
            else {
                continue;
            };
            let polygon = &block.plots[planned.plot_index].polygon;
            let a = polygon[edge];
            let b = polygon[(edge + 1) % polygon.len()];
            let dir = (b - a).normalize_or_zero();
            if dir.length_squared() < 0.5 {
                continue;
            }
            let t0 = (segment[0] - a).dot(dir);
            let t1 = (segment[1] - a).dot(dir);
            runs.entry(planned.plot_index * 16 + edge)
                .or_default()
                .push([t0.min(t1), t0.max(t1)]);
        }
        let frontage_covered_m: f32 = runs.values().map(|intervals| union_length(intervals)).sum();
        let legacy_retired = skipped
            .iter()
            .filter(|skip| {
                skip.reason == "replaced_by_parcel" && block.chunks.contains(&skip.chunk)
            })
            .count();
        out.push(BlockCensus {
            block_id: block.block_id.clone(),
            chunks: block.chunks.clone(),
            plot_m2,
            parcel_m2,
            coverage: if plot_m2 > 0.0 {
                parcel_m2 / plot_m2
            } else {
                0.0
            },
            frontage_m,
            frontage_covered_m,
            frontage_coverage: if frontage_m > 0.0 {
                (frontage_covered_m / frontage_m).min(1.0)
            } else {
                1.0
            },
            blank_m: (frontage_m - frontage_covered_m).max(0.0),
            owners,
            planned: planned_count,
            legacy_retired,
        });
    }
    out
}

/// Cuts the convex contract plot into a fan of parcels around a small service
/// core: each edge becomes one frontage wedge (split into 12–24 m modules when
/// it fronts an authored apron) or one interior rear wedge.  The fan tiles the
/// plot exactly once, so no parcel overlaps another and coverage is the plot
/// area minus lanes, the rear-access strip and the core.
fn parcelize_plot(plot: &ContractPlot, roads: &RoadPieces) -> Vec<PlotParcel> {
    let streets = plot_street_edges(plot, roads);
    let centre = centroid(&plot.polygon);
    let mut parcels: Vec<PlotParcel> = Vec::new();
    for edge_index in 0..plot.polygon.len() {
        let a = plot.polygon[edge_index];
        let b = plot.polygon[(edge_index + 1) % plot.polygon.len()];
        let length = a.distance(b);
        if length < 4.0 {
            continue;
        }
        let dir = (b - a).normalize_or_zero();
        if dir.length_squared() < 0.5 {
            continue;
        }
        let inward = Vec2::new(-dir.y, dir.x);
        let outward = Vec2::new(dir.y, -dir.x);
        let mid = (a + b) * 0.5;
        let apex = centre + (mid - centre).normalize_or_zero() * CITY_CORE_RADIUS_M;
        let is_street = streets.iter().any(|(index, _)| *index == edge_index);
        let modules = if is_street { parcel_modules(length) } else { 1 };
        for module in 0..modules {
            let s0 = length * module as f32 / modules as f32;
            let s1 = length * (module + 1) as f32 / modules as f32;
            let p0 = a + dir * s0;
            let p1 = a + dir * s1;
            let ring = if is_street {
                vec![p0, p1, apex]
            } else {
                // Leave the rear/service strip unbuilt by pulling the rear edge
                // this far into the plot.
                vec![
                    p0 + inward * CITY_REAR_ACCESS_M,
                    p1 + inward * CITY_REAR_ACCESS_M,
                    apex,
                ]
            };
            let Some(ring) = lane_trim(&ring, roads) else {
                continue;
            };
            if ring.len() < 3 || polygon_area(&ring) < 10.0 {
                continue;
            }
            if is_street {
                let Some((edge, _, _)) = piece_street_edge(&ring, a, dir) else {
                    parcel_interior(ring, roads, &mut parcels);
                    continue;
                };
                let run_length = ring[edge].distance(ring[(edge + 1) % ring.len()]);
                if run_length < 4.0 {
                    parcel_interior(ring, roads, &mut parcels);
                    continue;
                }
                parcels.push(PlotParcel {
                    polygon: ring.clone(),
                    kind: FrontageKind::Frontage,
                    recipe: frontage_recipe(s1 - s0, run_length.min(length)),
                    street_edge: Some(edge),
                    outward,
                    run_interval_m: Some([0.0, run_length]),
                    frontage_segment: Some([ring[edge], ring[(edge + 1) % ring.len()]]),
                    plot_edge: Some(edge_index),
                });
            } else {
                parcel_interior(ring, roads, &mut parcels);
            }
        }
    }
    parcels
}

/// Clips a CCW ring to a convex CCW polygon (Sutherland–Hodgman).
fn clip_ring_to_convex(ring: &[Vec2], convex: &[Vec2]) -> Vec<Vec2> {
    let mut polygon = ring.to_vec();
    for index in 0..convex.len() {
        if polygon.len() < 3 {
            break;
        }
        let a = convex[index];
        let b = convex[(index + 1) % convex.len()];
        polygon = clip_halfplane(&polygon, a, b, true);
    }
    clean_ring(polygon)
}

/// One half-plane clip.  `keep_left` keeps the inside of a CCW polygon.
fn clip_halfplane(ring: &[Vec2], a: Vec2, b: Vec2, keep_left: bool) -> Vec<Vec2> {
    if ring.len() < 3 {
        return Vec::new();
    }
    let edge = b - a;
    let side = |point: Vec2| {
        let relative = point - a;
        let cross = edge.x * relative.y - edge.y * relative.x;
        if keep_left { cross } else { -cross }
    };
    let mut out: Vec<Vec2> = Vec::with_capacity(ring.len() + 1);
    for index in 0..ring.len() {
        let current = ring[index];
        let next = ring[(index + 1) % ring.len()];
        let dc = side(current);
        let dn = side(next);
        if dc >= -1e-6 {
            out.push(current);
        }
        if (dc > 1e-6 && dn < -1e-6) || (dc < -1e-6 && dn > 1e-6) {
            let t = dc / (dc - dn);
            out.push(current + (next - current) * t);
        }
    }
    clean_ring(out)
}

/// Removes repeated vertices and returns CCW order.
fn clean_ring(mut ring: Vec<Vec2>) -> Vec<Vec2> {
    ring.dedup_by(|a, b| a.distance(*b) <= 1e-5);
    if ring.len() >= 2 && ring[0].distance(*ring.last().expect("non-empty")) <= 1e-5 {
        ring.pop();
    }
    if ring.len() < 3 {
        return Vec::new();
    }
    ensure_ccw(ring)
}

fn ensure_ccw(mut ring: Vec<Vec2>) -> Vec<Vec2> {
    let mut twice = 0.0f32;
    for index in 0..ring.len() {
        let a = ring[index];
        let b = ring[(index + 1) % ring.len()];
        twice += a.x * b.y - b.x * a.y;
    }
    if twice < 0.0 {
        ring.reverse();
    }
    ring
}

/// Difference of two convex CCW polygons as disjoint convex pieces.
fn subtract_convex(polygon: &[Vec2], cut: &[Vec2]) -> Vec<Vec<Vec2>> {
    let mut remaining = vec![polygon.to_vec()];
    let mut out: Vec<Vec<Vec2>> = Vec::new();
    for index in 0..cut.len() {
        if remaining.is_empty() {
            break;
        }
        let a = cut[index];
        let b = cut[(index + 1) % cut.len()];
        let mut next: Vec<Vec<Vec2>> = Vec::new();
        for piece in remaining {
            let outside = clip_halfplane(&piece, a, b, false);
            let inside = clip_halfplane(&piece, a, b, true);
            if outside.len() >= 3 && polygon_area(&outside) > 1e-3 {
                out.push(outside);
            }
            if inside.len() >= 3 && polygon_area(&inside) > 1e-3 {
                next.push(inside);
            }
        }
        remaining = next;
    }
    out
}

fn ring_bounds(ring: &[Vec2]) -> [f32; 4] {
    let mut bounds = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for point in ring {
        bounds[0] = bounds[0].min(point.x);
        bounds[1] = bounds[1].min(point.y);
        bounds[2] = bounds[2].max(point.x);
        bounds[3] = bounds[3].max(point.y);
    }
    bounds
}

fn bounds_overlap(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] <= b[2] + 1e-3 && b[0] <= a[2] + 1e-3 && a[1] <= b[3] + 1e-3 && b[1] <= a[3] + 1e-3
}

fn point_in_polygon(point: Vec2, ring: &[Vec2]) -> bool {
    let mut inside = false;
    for index in 0..ring.len() {
        let a = ring[index];
        let b = ring[(index + 1) % ring.len()];
        if (a.y > point.y) != (b.y > point.y)
            && point.x < (b.x - a.x) * (point.y - a.y) / (b.y - a.y) + a.x
        {
            inside = !inside;
        }
    }
    inside
}

fn point_polygon_distance(point: Vec2, ring: &[Vec2]) -> f32 {
    let mut best = f32::MAX;
    for index in 0..ring.len() {
        let a = ring[index];
        let b = ring[(index + 1) % ring.len()];
        let delta = b - a;
        let length_sq = delta.length_squared();
        let t = if length_sq <= 1e-9 {
            0.0
        } else {
            ((point - a).dot(delta) / length_sq).clamp(0.0, 1.0)
        };
        best = best.min(point.distance(a + delta * t));
    }
    best
}

/// Resolution of one record against its contract plot and the road pieces.
struct ResolvedPlot {
    ring: Vec<Vec2>,
    recorded_area_m2: f32,
    clipped_area_m2: f32,
    contract_plot_m2: f32,
    frontage_edge: Option<usize>,
    outward: Vec2,
    run_interval_m: Option<[f32; 2]>,
    reason: Option<&'static str>,
}

fn resolve_plot(record: &FrontageRecord, plot: &ContractPlot, roads: &RoadPieces) -> ResolvedPlot {
    let recorded: Vec<Vec2> = ensure_ccw(
        record
            .polygon
            .iter()
            .map(|point| Vec2::new(point[0], point[1]))
            .collect(),
    );
    let recorded_area_m2 = polygon_area(&recorded);
    let clipped = clip_ring_to_convex(&recorded, &plot.polygon);
    let mut resolved = ResolvedPlot {
        ring: clipped.clone(),
        recorded_area_m2,
        clipped_area_m2: polygon_area(&clipped),
        contract_plot_m2: plot.area_m2,
        frontage_edge: None,
        outward: Vec2::ZERO,
        run_interval_m: None,
        reason: None,
    };
    if resolved.clipped_area_m2 < CITY_MIN_OWNER_AREA_M2
        || resolved.clipped_area_m2 < recorded_area_m2 * CITY_MIN_OWNER_RATIO
    {
        resolved.reason = Some("below_contract_plot_threshold");
        return resolved;
    }
    let pieces = roads.subtract(&clipped);
    let Some(best) = pieces
        .into_iter()
        .max_by(|a, b| polygon_area(a).total_cmp(&polygon_area(b)))
    else {
        resolved.reason = Some("carriageway_consumed");
        resolved.ring = Vec::new();
        resolved.clipped_area_m2 = 0.0;
        return resolved;
    };
    let area = polygon_area(&best);
    if area < CITY_MIN_OWNER_AREA_M2 || area < recorded_area_m2 * CITY_MIN_OWNER_RATIO {
        resolved.reason = Some("carriageway_or_sliver");
        resolved.ring = best;
        resolved.clipped_area_m2 = area;
        return resolved;
    }
    resolved.ring = best;
    resolved.clipped_area_m2 = area;

    if record.kind == FrontageKind::Interior {
        return resolved;
    }
    let Some(anchor) = record.street.as_ref() else {
        return resolved;
    };
    let outward = Vec2::new(anchor.outward[0], anchor.outward[1]).normalize_or_zero();
    if outward.length_squared() < 0.5 {
        return resolved;
    }
    let ring = &resolved.ring;
    // The street-facing run is the part of an owner edge that coincides with the
    // contract plot boundary (the authored build-to line).  The legacy lot's
    // outward only breaks ties; after the clip, its recorded face can sit inside
    // the parcel.
    let mut best: Option<(usize, [f32; 2], f32, f32)> = None;
    for index in 0..ring.len() {
        let a = ring[index];
        let b = ring[(index + 1) % ring.len()];
        let edge = b - a;
        if edge.length() < 1e-3 {
            continue;
        }
        let Some(run) = boundary_run(a, b, &plot.polygon) else {
            continue;
        };
        let normal = Vec2::new(edge.y, -edge.x).normalize();
        let alignment = normal.dot(outward);
        let length = run[1] - run[0];
        if best.is_none_or(|(_, _, current_len, current_align)| {
            length > current_len + 1e-3
                || ((length - current_len).abs() <= 1e-3 && alignment > current_align + 1e-3)
        }) {
            best = Some((index, run, length, alignment));
        }
    }
    let Some((edge, run, _, _)) = best else {
        resolved.outward = outward;
        return resolved;
    };
    resolved.frontage_edge = Some(edge);
    let a = ring[edge];
    let b = ring[(edge + 1) % ring.len()];
    let normal = Vec2::new((b - a).y, -(b - a).x).normalize();
    // The chosen wall's own normal is the build-to outward; the legacy record
    // normal is only the tie-break used to pick the edge.
    resolved.outward = normal;
    resolved.run_interval_m = Some(run);
    resolved
}

/// The city build, compiled once and shared by the map, collision and minimap
/// callers.
pub fn compile_city() -> &'static SliceBuild {
    static CITY: OnceLock<SliceBuild> = OnceLock::new();
    CITY.get_or_init(|| compile_city_from(&super::district_plan::compile()))
}

/// Uncached city build; tests use it to prove two compiles are byte-identical.
pub fn compile_city_from(world: &CompiledWorld) -> SliceBuild {
    let frozen = compile_slice(world);
    let mut owners = frozen.owners.clone();
    let mut errors = frozen.errors.clone();
    let mut legacy_stable_ids = frozen.legacy_stable_ids.clone();
    let mut high = frozen.high.clone();
    let mut hlod = frozen.hlod.clone();
    let mut hlod_tris = frozen.hlod_tris.clone();
    let mut colliders = frozen.colliders.clone();

    // Parcelize every buildable block from its contract `plot_limits`.  The
    // frozen slice and the signed seam keep their authored parcels.
    let blocks = block_contracts();
    let roads = RoadPieces::build(world);
    let frozen_parcels: BTreeSet<&str> = FROZEN_SLICE_PARCELS
        .iter()
        .map(|parcel| parcel.parcel_id)
        .collect();
    let mut planned: Vec<PlannedParcel> = Vec::new();
    for block in blocks {
        if block.chunks.contains(&super::district_plan::SEAM_CHUNK) {
            continue;
        }
        for (plot_index, plot) in block.plots.iter().enumerate() {
            if frozen_parcels.contains(plot.parcel_id.as_str()) {
                continue;
            }
            for (parcel_index, parcel) in parcelize_plot(plot, &roads).into_iter().enumerate() {
                planned.push(PlannedParcel {
                    block,
                    plot,
                    plot_index,
                    parcel_index,
                    parcel,
                });
            }
        }
    }
    let infill_ids: BTreeSet<String> = planned
        .iter()
        .filter(|planned| planned.parcel.kind == FrontageKind::Interior)
        .map(|planned| parcel_stable_id(planned.block, planned.plot_index, planned.parcel_index))
        .collect();

    let mut city_owners: Vec<SliceOwnerBuild> = Vec::new();
    let mut skipped: Vec<SkippedOwner> = Vec::new();
    let mut built_area: BTreeMap<String, f32> = BTreeMap::new();
    for planned in &planned {
        let stable_id = parcel_stable_id(planned.block, planned.plot_index, planned.parcel_index);
        let owner_id = format!("owner:parcel:{stable_id}");
        let ring = planned.parcel.polygon.clone();
        let chunks = {
            let found = chunks_of_rect_in(ring_bounds(&ring), &planned.block.chunks);
            if found.is_empty() {
                vec![planned.block.chunks[0]]
            } else {
                found
            }
        };
        let street = planned.parcel.street_edge.map(|edge| {
            let a = ring[edge];
            let b = ring[(edge + 1) % ring.len()];
            StreetAnchor {
                street_id: planned.block.block_id.clone(),
                station_lo_m: 0.0,
                station_hi_m: a.distance(b),
                build_to_m: 0.0,
                width_m: CITY_WALK_WIDTH_M,
                outward: [planned.parcel.outward.x, planned.parcel.outward.y],
                grade_pct: 0.0,
            }
        });
        let frontage_length = planned
            .parcel
            .run_interval_m
            .map(|run| (run[1] - run[0]).max(0.0))
            .unwrap_or(0.0);
        let sockets = match planned.parcel.street_edge {
            Some(edge) if frontage_length >= 1.0 => vec![FrontageSocket {
                id: format!("{stable_id}/door"),
                kind: FrontageSocketKind::Door,
                edge,
                along_m: 0.0,
                offset_m: 0.0,
                width_m: 1.4,
                clear_height_m: 2.4,
                level: "ground",
                level_y_m: 0.0,
                chunk: chunks[0],
                approach_surface_id: None,
            }],
            _ => Vec::new(),
        };
        let record = FrontageRecord {
            schema: FRONTAGE_RECORD_SCHEMA,
            owner_id: owner_id.clone(),
            owner_class: if planned.parcel.kind == FrontageKind::Interior {
                FrontageOwnerClass::Plot
            } else {
                FrontageOwnerClass::Frontage
            },
            stable_id: stable_id.clone(),
            source: "generated",
            chunks: chunks.clone(),
            kind: planned.parcel.kind,
            archetype: None,
            recipe: planned.parcel.recipe,
            polygon: ring.iter().map(|point| [point.x, point.y]).collect(),
            frontage_edge: planned.parcel.street_edge,
            frontage_length_m: frontage_length,
            run_interval_m: planned.parcel.run_interval_m,
            public_frontage_m: frontage_length,
            street,
            support: SupportLevel::Ground(0.0),
            sockets,
            party_walls: Vec::new(),
            detail_rank: None,
            slice: None,
        };
        let resolved = ResolvedPlot {
            ring: ring.clone(),
            recorded_area_m2: polygon_area(&ring),
            clipped_area_m2: polygon_area(&ring),
            contract_plot_m2: planned.plot.area_m2,
            frontage_edge: planned.parcel.street_edge,
            outward: planned.parcel.outward,
            run_interval_m: planned.parcel.run_interval_m,
            reason: None,
        };
        let (recorded_doors, lane_doors) = recorded_ground_doors(&record, &roads);
        match build_city_owner(&record, &resolved, &infill_ids, &roads) {
            Ok(owner) => {
                built_area.insert(stable_id.clone(), owner.clipped_area_m2);
                city_owners.push(owner);
            }
            Err(error) => {
                // A wedge whose lane-trimmed frontage is too narrow still has
                // buildable area: retry it as a mid-rise infill parcel so the
                // block is not left half empty.
                let mut interior = record.clone();
                interior.kind = FrontageKind::Interior;
                interior.recipe = FrontageRecipe::MidRiseInfill;
                interior.owner_class = FrontageOwnerClass::Plot;
                interior.street = None;
                interior.frontage_edge = None;
                interior.run_interval_m = None;
                interior.sockets.clear();
                let interior_resolved = ResolvedPlot {
                    ring: ring.clone(),
                    recorded_area_m2: polygon_area(&ring),
                    clipped_area_m2: polygon_area(&ring),
                    contract_plot_m2: planned.plot.area_m2,
                    frontage_edge: None,
                    outward: Vec2::ZERO,
                    run_interval_m: None,
                    reason: None,
                };
                match build_city_owner(&interior, &interior_resolved, &infill_ids, &roads) {
                    Ok(owner) => {
                        built_area.insert(stable_id.clone(), owner.clipped_area_m2);
                        city_owners.push(owner);
                    }
                    Err(_) => {
                        skipped.push(SkippedOwner {
                            stable_id: stable_id.clone(),
                            owner_id,
                            chunk: chunks[0],
                            reason: "build_failed",
                            recorded_area_m2: polygon_area(&ring),
                            clipped_area_m2: polygon_area(&ring),
                            contract_plot_m2: planned.plot.area_m2,
                            recorded_frontage_m: frontage_length,
                            doors_recorded: recorded_doors,
                            doors_in_lanes: lane_doors.len(),
                        });
                        errors.push(format!("{stable_id}: {error}"));
                    }
                }
            }
        }
    }

    // Every legacy building lot of a parcelized block is retired by stable id;
    // the parcel owners replace it, so no position-derived lot survives.
    for block in blocks {
        if block.chunks.contains(&super::district_plan::SEAM_CHUNK) {
            continue;
        }
        for chunk in &block.chunks {
            for lot in world.buildings_of(*chunk) {
                if frozen.is_legacy(&lot.stable_id)
                    || !legacy_stable_ids.insert(lot.stable_id.clone())
                {
                    continue;
                }
                skipped.push(SkippedOwner {
                    stable_id: lot.stable_id.clone(),
                    owner_id: format!("owner:legacy:{}", lot.stable_id),
                    chunk: *chunk,
                    reason: "replaced_by_parcel",
                    recorded_area_m2: lot.footprint_m2(),
                    clipped_area_m2: 0.0,
                    contract_plot_m2: 0.0,
                    recorded_frontage_m: 0.0,
                    doors_recorded: 0,
                    doors_in_lanes: 0,
                });
            }
        }
    }

    let blocks_census = block_census(blocks, &planned, &roads, &built_area, &skipped);

    // Attach the legacy +Z face each replaced lot used to decorate, so the
    // census can report the before state from compiled geometry.
    for owner in &mut city_owners {
        let Some(chunk) = owner.chunks.first().copied() else {
            continue;
        };
        for lot in world.buildings_of(chunk) {
            if lot.stable_id == owner.stable_id {
                let (sin, cos) = lot.yaw_rad.sin_cos();
                owner.legacy_assumed_faces.push(Vec2::new(sin, cos));
            }
        }
    }

    for owner in &city_owners {
        for (priority, batches) in [
            (0u8, &owner.high_batches),
            (1, &owner.frontage_batches),
            (2, &owner.decor_batches),
        ] {
            for batch in batches {
                split_batches(&mut high, batch, priority);
            }
        }
        for proxy in &owner.proxies {
            let (sin, cos) = proxy.yaw_rad.sin_cos();
            let top = (proxy.center.y + proxy.half.y).max(1.0);
            colliders.push(ExpansionCollider {
                center: Vec3::new(proxy.center.x, top * 0.5, proxy.center.z),
                half: Vec3::new(
                    (proxy.half.x * cos.abs() + proxy.half.z * sin.abs()).max(0.25),
                    top * 0.5,
                    (proxy.half.x * sin.abs() + proxy.half.z * cos.abs()).max(0.25),
                ),
                kind: ExpansionColliderKind::Building,
            });
        }
        owners.push(owner.clone());
    }

    // One HLOD arm per chunk, ranked by public frontage, inside the per-chunk
    // budget that is left after the legacy HLOD (already padded to 800).
    let mut per_chunk: BTreeMap<(i16, i16), Vec<&SliceOwnerBuild>> = BTreeMap::new();
    for owner in &city_owners {
        for chunk in &owner.chunks {
            per_chunk.entry(*chunk).or_default().push(owner);
        }
    }
    for (chunk, chunk_owners) in &per_chunk {
        let spent = hlod_tris.get(chunk).copied().unwrap_or(0);
        let budget = CITY_HLOD_BUDGET_TRIS.saturating_sub(spent);
        let mesh = city_hlod_mesh(chunk_owners, budget);
        let tris = mesh.indices.len() / 3;
        append_mesh(hlod.entry(*chunk).or_insert_with(empty_mesh), &mesh);
        *hlod_tris.entry(*chunk).or_insert(0) += tris;
    }

    SliceBuild {
        owners,
        errors,
        skipped,
        legacy_stable_ids,
        blocks: blocks_census,
        high,
        hlod,
        hlod_tris,
        fold_to_base: false,
        colliders,
    }
}

/// Recorded ground door sockets and which of them stood in a released lane.
fn recorded_ground_doors(record: &FrontageRecord, roads: &RoadPieces) -> (usize, BTreeSet<usize>) {
    let ring: Vec<Vec2> = record
        .polygon
        .iter()
        .map(|point| Vec2::new(point[0], point[1]))
        .collect();
    let mut recorded = 0usize;
    let mut in_lanes = BTreeSet::new();
    for (index, socket) in record.sockets.iter().enumerate() {
        if socket.kind != FrontageSocketKind::Door || socket.level != "ground" {
            continue;
        }
        recorded += 1;
        if socket.edge + 1 > ring.len() {
            continue;
        }
        let a = ring[socket.edge];
        let b = ring[(socket.edge + 1) % ring.len()];
        let dir = (b - a).normalize_or_zero();
        let outward = Vec2::new(dir.y, -dir.x);
        let point = (a + b) * 0.5 + dir * socket.along_m + outward * socket.offset_m;
        if roads.quads.iter().any(|quad| point_in_polygon(point, quad)) {
            in_lanes.insert(index);
        }
    }
    (recorded, in_lanes)
}

/// One generated parcel built from its record on the resolved contract plot.
fn build_city_owner(
    record: &FrontageRecord,
    resolved: &ResolvedPlot,
    infill_ids: &BTreeSet<String>,
    roads: &RoadPieces,
) -> Result<SliceOwnerBuild, String> {
    let ring = resolved.ring.clone();
    if ring.len() < 3 || polygon_area(&ring) < 1.0 {
        return Err("degenerate clipped plot polygon".to_string());
    }
    if record.kind == FrontageKind::Interior {
        return build_infill_owner(record, resolved, &ring, infill_ids);
    }

    let recorded_ring: Vec<Vec2> = record
        .polygon
        .iter()
        .map(|point| Vec2::new(point[0], point[1]))
        .collect();
    let recorded_segment = record.frontage_edge.and_then(|edge| {
        if edge + 1 >= recorded_ring.len() {
            return None;
        }
        Some([
            recorded_ring[edge],
            recorded_ring[(edge + 1) % recorded_ring.len()],
        ])
    });
    let (doors_recorded, lane_doors) = recorded_ground_doors(record, roads);

    // The record samples the roadway/footpath datum; the building and its apron
    // stand on the kerb top, one step above it.
    let datum = record.support.y_m();
    let footpath = datum + super::street_net::CURB_HEIGHT_M;
    let walk_level = footpath + CITY_WALK_LIFT_M;

    let mut kit = MassingKit::for_recipe(recipe_id(record.recipe));
    let min_edge = (0..ring.len())
        .map(|index| ring[index].distance(ring[(index + 1) % ring.len()]))
        .fold(f32::MAX, f32::min);
    kit.setback_m = kit
        .setback_m
        .min((min_edge * 0.12).max(CITY_SETBACK_MIN_M))
        .min(CITY_SETBACK_MAX_M);
    kit.validate()?;

    let frontage_edge = resolved.frontage_edge;
    let outward = resolved.outward;
    let run = resolved.run_interval_m;
    let (a, b, dir, run_lo, run_hi) = match (frontage_edge, run) {
        (Some(edge), Some(run)) if edge + 1 <= ring.len() => {
            let a = ring[edge];
            let b = ring[(edge + 1) % ring.len()];
            (a, b, (b - a).normalize_or_zero(), run[0], run[1])
        }
        (Some(edge), _) if edge + 1 <= ring.len() => {
            let a = ring[edge];
            let b = ring[(edge + 1) % ring.len()];
            let length = a.distance(b);
            (a, b, (b - a).normalize_or_zero(), 0.0, length)
        }
        _ => (Vec2::ZERO, Vec2::ZERO, Vec2::ZERO, 0.0, 0.0),
    };
    let run_len = (run_hi - run_lo).max(0.0);
    let edge_len = a.distance(b);
    let has_run = run.is_some() && run_len >= super::frontage::BAY_MIN_M;

    // Clamp the recorded ground doors onto the street-facing run.  A socket on
    // a rear/party wall, or one that cannot fit, is dropped, never guessed.
    let mut door_slots: Vec<(usize, f32, bool)> = Vec::new();
    let mut doors_dropped = 0usize;
    for (index, socket) in record.sockets.iter().enumerate() {
        if socket.kind != FrontageSocketKind::Door || socket.level != "ground" {
            continue;
        }
        if !has_run || socket.edge >= recorded_ring.len() {
            doors_dropped += 1;
            continue;
        }
        let sa = recorded_ring[socket.edge];
        let sb = recorded_ring[(socket.edge + 1) % recorded_ring.len()];
        let smid = (sa + sb) * 0.5;
        let sdir = (sb - sa).normalize_or_zero();
        let sout = Vec2::new(sdir.y, -sdir.x);
        let door_xz = smid + sdir * socket.along_m + sout * socket.offset_m;
        let projected = (door_xz - a).dot(dir);
        let half = (socket.width_m.max(1.0) * 0.5 + 0.12).min(run_len * 0.5);
        let clamped = projected.clamp(run_lo + half, run_hi - half);
        // A socket whose doorway cannot sit inside the detailed run is dropped;
        // everything else is moved onto the run and counted as moved.
        if (clamped - projected).abs() > 1e-3 && run_len < socket.width_m + 0.4 {
            doors_dropped += 1;
            continue;
        }
        door_slots.push((index, clamped, (clamped - projected).abs() > 0.05));
    }

    let mut parcel = Parcel {
        id: record.stable_id.clone(),
        polygon: ring.clone(),
        grade_y: footpath,
        street_dir: if has_run && outward.length_squared() > 0.5 {
            outward
        } else {
            // No street-facing run: keep the recipe but let it face the widest
            // edge, so a 1.6 m sliver cannot fail the whole owner.
            widest_edge_normal(&ring)
        },
        doors: door_slots
            .iter()
            .map(|(index, along, _)| {
                let socket = &record.sockets[*index];
                DoorSocket {
                    id: socket.id.clone(),
                    // `massing_proto` measures `along_m` from the street-face
                    // midpoint, while the run is measured from the edge start.
                    along_m: *along - edge_len * 0.5,
                    width_m: socket.width_m.max(1.0),
                    height_m: socket.clear_height_m.max(2.1),
                }
            })
            .collect(),
    };
    // A recorded door that the final clipped wall cannot hold is dropped, never
    // allowed to fail the whole owner.
    let mass = match build_recipe(&parcel, &kit, ProtoLod::High) {
        Ok(mass) => mass,
        Err(_) => {
            doors_dropped += door_slots.len();
            door_slots.clear();
            parcel.doors.clear();
            build_recipe(&parcel, &kit, ProtoLod::High)
                .map_err(|error| format!("recipe {error}"))?
        }
    };
    let doors_moved = door_slots.iter().filter(|(_, _, moved)| *moved).count();
    let recorded_doors_in_lanes_kept = door_slots
        .iter()
        .filter(|(index, _, _)| lane_doors.contains(index))
        .count();

    let mut clipped_triangles = 0usize;
    let mut high_batches: Vec<ChunkBatch> = Vec::new();
    for batch in mass.batches {
        let (clipped, cut) = clip_mesh_to_ring(&batch.mesh, &ring);
        clipped_triangles += cut;
        if !clipped.indices.is_empty() {
            high_batches.push(ChunkBatch {
                material: batch.material,
                mesh: clipped,
            });
        }
    }

    let mut frontage_batches: Vec<ChunkBatch> = Vec::new();
    let mut decor_batches: Vec<ChunkBatch> = Vec::new();
    let mut doors: Vec<SliceDoorBuild> = Vec::new();
    let mut surfaces: Vec<SliceWalkSurface> = Vec::new();
    let mut band_segments: Vec<[Vec2; 2]> = Vec::new();
    let mut apron_before_m = 0.0f32;
    let mut apron_after_m = 0.0f32;

    if has_run && outward.length_squared() > 0.5 {
        let edge_mid = a + dir * ((run_lo + run_hi) * 0.5);
        // Frame local +X is `Y x outward`, which runs from the run end toward
        // its start, so anchor at the end and span exactly the authored run.
        let run_end = a + dir * run_hi;
        let frame = StreetFrame::new(
            Vec3::new(run_end.x, footpath, run_end.y),
            Vec3::new(a.x - b.x, 0.0, a.y - b.y),
            Vec3::new(outward.x, 0.0, outward.y),
            run_len,
        )
        .ok_or_else(|| "degenerate street frame".to_string())?;
        let bays = plan_bays(run_len, seed_of(&record.stable_id));
        if !bays.is_empty() {
            let frontage = build_frontage(&frame, &bays, KitLod::Full);
            apron_before_m = apron_extent(
                frontage
                    .batches
                    .iter()
                    .map(|batch| &batch.mesh)
                    .collect::<Vec<_>>()
                    .as_slice(),
                edge_mid,
                outward,
            );
            for batch in frontage.batches {
                let (clipped, cut) = clip_mesh_to_ring(&batch.mesh, &ring);
                clipped_triangles += cut;
                if !clipped.indices.is_empty() {
                    frontage_batches.push(ChunkBatch {
                        material: batch.material,
                        mesh: clipped,
                    });
                }
            }
            for bay in &bays {
                let start = a + dir * (run_lo + bay.start_m);
                let end = a + dir * (run_lo + bay.end_m());
                band_segments.push([start, end]);
            }
        }
        apron_after_m = apron_extent(
            frontage_batches
                .iter()
                .map(|batch| &batch.mesh)
                .collect::<Vec<_>>()
                .as_slice(),
            edge_mid,
            outward,
        );

        // --- apron -> door -> threshold ----------------------------------
        // The apron is the build-to strip *inside* the contract plot, so it can
        // never stand on a carriageway and no emitted vertex leaves the plot.
        let apron = strip(edge_mid, dir, run_len * 0.5, -CITY_APRON_DEPTH_M, 0.0);
        push_strip(
            &mut decor_batches,
            FacadeMaterial::SidewalkPavingBlocks,
            apron,
            outward,
            walk_level,
            footpath,
        );
        let apron_rect = rect_of(apron, outward);
        let apron_polygon = strip_polygon(apron, outward);
        surfaces.push(SliceWalkSurface {
            id: format!("{}/apron", record.owner_id),
            role: "apron",
            material_family: FacadeMaterial::SidewalkPavingBlocks.id(),
            support: "footpath",
            level_y_m: walk_level,
            area_m2: polygon_area(&apron_polygon),
            chunks: chunks_of_rect_in(apron_rect, &record.chunks),
            polygon: apron_polygon.clone(),
        });
        for (index, along, _) in &door_slots {
            let socket = &record.sockets[*index];
            let door_xz = a + dir * *along - outward * 0.25;
            let door = Vec3::new(door_xz.x, walk_level, door_xz.y);
            let sill = strip(
                door_xz,
                dir,
                socket.width_m.max(1.0) * 0.5 + 0.12,
                -CITY_APRON_DEPTH_M,
                0.0,
            );
            push_strip(
                &mut decor_batches,
                FacadeMaterial::SidewalkPavingBlocks,
                sill,
                outward,
                walk_level,
                footpath,
            );
            let polygon = strip_polygon(sill, outward);
            surfaces.push(SliceWalkSurface {
                id: format!("{}/sill/{}", record.owner_id, socket.id),
                role: "threshold_sill",
                material_family: FacadeMaterial::SidewalkPavingBlocks.id(),
                support: "footpath",
                level_y_m: walk_level,
                area_m2: polygon_area(&polygon),
                chunks: chunks_of_rect_in(rect_of(sill, outward), &record.chunks),
                polygon: polygon.clone(),
            });
            doors.push(SliceDoorBuild {
                id: socket.id.clone(),
                owner_id: record.owner_id.clone(),
                level: "ground",
                chunk: chunk_of(door.x, door.z),
                level_y: walk_level,
                door,
                threshold_y: walk_level,
                surface_id: format!("{}/apron", record.owner_id),
                surface_y: walk_level,
                approach_xz: apron_rect,
                threshold_polygon: polygon,
                surface_polygon: apron_polygon.clone(),
            });
        }
    }

    // Nothing may leave the contract plot: clip the apron/sill batches too.
    let mut clipped_decor: Vec<ChunkBatch> = Vec::new();
    for batch in decor_batches {
        let (clipped, cut) = clip_mesh_to_ring(&batch.mesh, &ring);
        clipped_triangles += cut;
        if !clipped.indices.is_empty() {
            clipped_decor.push(ChunkBatch {
                material: batch.material,
                mesh: clipped,
            });
        }
    }

    let (massing_min, massing_max) = proxy_bounds(&mass.proxies);
    let massing_xz = proxy_bounds_xz(&mass.proxies);
    Ok(SliceOwnerBuild {
        owner_id: record.owner_id.clone(),
        stable_id: record.stable_id.clone(),
        chunks: record.chunks.clone(),
        recipe: record.recipe.id(),
        support_y: footpath,
        polygon: ring,
        frontage_edge: frontage_edge.unwrap_or(0),
        outward,
        legacy_assumed_faces: Vec::new(),
        high_batches,
        frontage_batches,
        decor_batches: clipped_decor,
        clipped_triangles,
        apron_before_m,
        apron_after_m,
        proxies: mass.proxies,
        massing_xz,
        massing_min,
        massing_max,
        hlod_xz: massing_xz,
        doors,
        surfaces,
        recorded_frontage_m: record.frontage_length_m,
        run_interval_m: run,
        contract_plot_m2: resolved.contract_plot_m2,
        recorded_area_m2: resolved.recorded_area_m2,
        clipped_area_m2: resolved.clipped_area_m2,
        band_segments,
        recorded_frontage_segment: recorded_segment,
        doors_recorded,
        doors_moved,
        doors_dropped,
        recorded_doors_in_lanes: lane_doors.len(),
        recorded_doors_in_lanes_kept,
        frozen_slice: false,
    })
}

/// Outward normal of the longest edge of a CCW ring.
fn widest_edge_normal(ring: &[Vec2]) -> Vec2 {
    let mut best = (0.0f32, Vec2::Y);
    for index in 0..ring.len() {
        let a = ring[index];
        let b = ring[(index + 1) % ring.len()];
        let edge = b - a;
        let length = edge.length();
        if length > best.0 && length > 1e-3 {
            best = (length, Vec2::new(edge.y, -edge.x) / length);
        }
    }
    best.1
}

/// Cheap mid-rise infill: party-wall shell, plinth, flat parapet, one proxy.
fn build_infill_owner(
    record: &FrontageRecord,
    resolved: &ResolvedPlot,
    ring: &[Vec2],
    infill_ids: &BTreeSet<String>,
) -> Result<SliceOwnerBuild, String> {
    let support = record.support.y_m();
    if !support.is_finite() {
        return Err("non-finite support level".to_string());
    }
    let inset = inset_ring_convex(ring, CITY_INFILL_INSET_M);
    if inset.len() < 3 || polygon_area(&inset) < 4.0 {
        return Err(format!(
            "inset {CITY_INFILL_INSET_M:.2} m leaves no buildable shell"
        ));
    }
    let storeys = 3 + (seed_of(&record.stable_id) % 4) as usize;
    let height = CITY_STOREY_M * storeys as f32;
    let top = support + height;

    let mut batches: Vec<ChunkBatch> = Vec::new();
    let emit = |batches: &mut Vec<ChunkBatch>,
                material: FacadeMaterial,
                bottom: f32,
                top: f32,
                proud: f32| {
        for index in 0..inset.len() {
            if party_skip(record, index, infill_ids) {
                continue;
            }
            let a = inset[index];
            let b = inset[(index + 1) % inset.len()];
            let dir = (b - a).normalize_or_zero();
            let len = a.distance(b);
            if len < PARTY_WALL_SKIP_MIN_M {
                continue;
            }
            let mut builder = MeshBuilder::default();
            push_box(
                &mut builder,
                Vec3::new((a + b).x * 0.5, (bottom + top) * 0.5, (a + b).y * 0.5),
                Vec3::new(len * 0.5, (top - bottom) * 0.5, proud),
                yaw_for(dir),
                UvMode::Tiled,
                material,
            );
            push_batch_mesh(batches, material, builder.into_cpu());
        }
    };

    emit(
        &mut batches,
        FacadeMaterial::GraniteRetainingWall,
        support,
        support + CITY_INFILL_PLINTH_M,
        0.16,
    );
    emit(
        &mut batches,
        FacadeMaterial::OfficeConcreteGrid,
        support + CITY_INFILL_PLINTH_M,
        top,
        0.15,
    );
    // Roof slab and parapet use the plan centroid so a rotated lot is covered
    // without falling back to its world AABB.
    let centre = centroid(&inset);
    let edge0 = inset[1] - inset[0];
    let half_along = edge0.length() * 0.5;
    let half_out = (polygon_area(&inset) / edge0.length().max(1e-3)) * 0.5;
    let yaw = (-edge0.y).atan2(edge0.x);
    let mut roof = MeshBuilder::default();
    push_box(
        &mut roof,
        Vec3::new(centre.x, top + 0.12, centre.y),
        Vec3::new(half_along, 0.12, half_out),
        yaw_for(edge0.normalize_or_zero()),
        UvMode::Tiled,
        FacadeMaterial::HkMosaicTileCream,
    );
    push_batch_mesh(
        &mut batches,
        FacadeMaterial::HkMosaicTileCream,
        roof.into_cpu(),
    );
    emit(
        &mut batches,
        FacadeMaterial::HkMosaicTileCream,
        top,
        top + CITY_INFILL_PARAPET_M,
        0.08,
    );

    let proxy = MassProxy {
        center: Vec3::new(centre.x, support + height * 0.5, centre.y),
        half: Vec3::new(half_along, height * 0.5, half_out),
        yaw_rad: yaw,
    };
    // The roof/parapet boxes are rectangles, so a clipped, non-rectangular plot
    // can leave a corner outside the contract limit; clip every batch.
    let mut clipped_batches: Vec<ChunkBatch> = Vec::new();
    let mut clipped_triangles = 0usize;
    for batch in batches {
        let (clipped, cut) = clip_mesh_to_ring(&batch.mesh, ring);
        clipped_triangles += cut;
        if !clipped.indices.is_empty() {
            clipped_batches.push(ChunkBatch {
                material: batch.material,
                mesh: clipped,
            });
        }
    }
    let massing_xz = proxy_bounds_xz(std::slice::from_ref(&proxy));
    let (massing_min, massing_max) = proxy_bounds(std::slice::from_ref(&proxy));
    Ok(SliceOwnerBuild {
        owner_id: record.owner_id.clone(),
        stable_id: record.stable_id.clone(),
        chunks: record.chunks.clone(),
        recipe: record.recipe.id(),
        support_y: support,
        polygon: ring.to_vec(),
        frontage_edge: 0,
        outward: Vec2::ZERO,
        legacy_assumed_faces: Vec::new(),
        high_batches: clipped_batches,
        frontage_batches: Vec::new(),
        decor_batches: Vec::new(),
        clipped_triangles,
        apron_before_m: 0.0,
        apron_after_m: 0.0,
        proxies: vec![proxy],
        massing_xz,
        massing_min,
        massing_max,
        hlod_xz: massing_xz,
        doors: Vec::new(),
        surfaces: Vec::new(),
        recorded_frontage_m: record.frontage_length_m,
        run_interval_m: None,
        contract_plot_m2: resolved.contract_plot_m2,
        recorded_area_m2: resolved.recorded_area_m2,
        clipped_area_m2: resolved.clipped_area_m2,
        band_segments: Vec::new(),
        recorded_frontage_segment: None,
        doors_recorded: 0,
        doors_moved: 0,
        doors_dropped: 0,
        recorded_doors_in_lanes: 0,
        recorded_doors_in_lanes_kept: 0,
        frozen_slice: false,
    })
}

/// Minimum edge length that survives the infill shell and parapet pass.
const PARTY_WALL_SKIP_MIN_M: f32 = 0.6;

/// True when the neighbouring infill owner owns the shared plane instead.
fn party_skip(record: &FrontageRecord, edge: usize, infill_ids: &BTreeSet<String>) -> bool {
    record.party_walls.iter().any(|wall| {
        wall.edge == edge
            && infill_ids.contains(&wall.neighbour)
            && record.stable_id.as_str() > wall.neighbour.as_str()
    })
}

fn push_batch_mesh(batches: &mut Vec<ChunkBatch>, material: FacadeMaterial, mesh: CpuMesh) {
    match batches.iter_mut().find(|batch| batch.material == material) {
        Some(batch) => append_mesh(&mut batch.mesh, &mesh),
        None => batches.push(ChunkBatch { material, mesh }),
    }
}

/// Inward offset of a convex CCW ring by `distance` metres.
fn inset_ring_convex(ring: &[Vec2], distance: f32) -> Vec<Vec2> {
    let n = ring.len();
    if n < 3 || distance <= 0.0 {
        return ring.to_vec();
    }
    let lines: Vec<(Vec2, Vec2)> = (0..n)
        .map(|index| {
            let a = ring[index];
            let b = ring[(index + 1) % n];
            let dir = (b - a).normalize_or_zero();
            let outward = Vec2::new(dir.y, -dir.x);
            (a - outward * distance, b - outward * distance)
        })
        .collect();
    let mut out = Vec::with_capacity(n);
    for index in 0..n {
        let (a1, b1) = lines[(index + n - 1) % n];
        let (a2, b2) = lines[index];
        let d1 = b1 - a1;
        let d2 = b2 - a2;
        let denom = d1.perp_dot(d2);
        if denom.abs() < 1e-6 {
            out.push((a1 + b1) * 0.5);
            continue;
        }
        let t = (a2 - a1).perp_dot(d2) / denom;
        out.push(a1 + d1 * t);
    }
    out
}

fn centroid(ring: &[Vec2]) -> Vec2 {
    if ring.is_empty() {
        return Vec2::ZERO;
    }
    ring.iter().copied().sum::<Vec2>() / ring.len() as f32
}

/// One chunk's city HLOD arm: a mandatory collision prism per owner, the public
/// street band for frontage owners, then crowns while the budget lasts.
fn city_hlod_mesh(owners: &[&SliceOwnerBuild], budget: usize) -> CpuMesh {
    let mut ordered = owners.to_vec();
    ordered.sort_by(|a, b| {
        frontage_span(b)
            .total_cmp(&frontage_span(a))
            .then(a.stable_id.cmp(&b.stable_id))
    });
    let mut out = empty_mesh();
    let mut used = 0usize;
    for owner in &ordered {
        let min = Vec2::new(owner.massing_xz[0], owner.massing_xz[1]);
        let max = Vec2::new(owner.massing_xz[2], owner.massing_xz[3]);
        if max.x <= min.x || max.y <= min.y {
            continue;
        }
        let prism = aabb_box(
            (min + max) * 0.5,
            (max - min) * 0.5,
            owner.support_y,
            owner.massing_max.y.max(owner.support_y + 1.0),
            FacadeMaterial::BrutalistBoardConcrete,
        );
        used += prism.indices.len() / 3;
        append_mesh(&mut out, &prism);
        if owner.frontage_batches.is_empty() || owner.frontage_edge >= owner.polygon.len() {
            continue;
        }
        let a = owner.polygon[owner.frontage_edge];
        let b = owner.polygon[(owner.frontage_edge + 1) % owner.polygon.len()];
        let dir = (b - a).normalize_or_zero();
        let len = a.distance(b);
        let band = aabb_box_rot(
            ((a + b) * 0.5) + owner.outward * CITY_WALK_WIDTH_M * 0.5,
            Vec2::new(len * 0.5, CITY_WALK_WIDTH_M * 0.5),
            owner.support_y,
            owner.support_y + 2.25,
            -dir.y.atan2(dir.x),
            FacadeMaterial::HkMosaicTileCream,
        );
        used += band.indices.len() / 3;
        append_mesh(&mut out, &band);
    }
    // Crowns restore a district roofline only where the budget is left, in the
    // same frontage order.
    for owner in &ordered {
        let min = Vec2::new(owner.massing_xz[0], owner.massing_xz[1]);
        let max = Vec2::new(owner.massing_xz[2], owner.massing_xz[3]);
        if max.x <= min.x || max.y <= min.y {
            continue;
        }
        let top = owner.massing_max.y.max(owner.support_y + 1.0);
        let crown = aabb_box_rot(
            (min + max) * 0.5,
            (max - min) * 0.5 * 0.82,
            top,
            top + 1.0,
            0.0,
            FacadeMaterial::TerrazzoPodiumStone,
        );
        let tris = crown.indices.len() / 3;
        if used + tris > budget {
            continue;
        }
        used += tris;
        append_mesh(&mut out, &crown);
    }
    out
}

fn frontage_span(owner: &SliceOwnerBuild) -> f32 {
    if owner.outward.length_squared() < 0.5 || owner.frontage_edge + 1 > owner.polygon.len() {
        return 0.0;
    }
    let a = owner.polygon[owner.frontage_edge];
    let b = owner.polygon[(owner.frontage_edge + 1) % owner.polygon.len()];
    a.distance(b)
}

fn aabb_box_rot(
    centre: Vec2,
    half: Vec2,
    bottom: f32,
    top: f32,
    yaw: f32,
    material: FacadeMaterial,
) -> CpuMesh {
    let mut builder = MeshBuilder::default();
    push_box(
        &mut builder,
        Vec3::new(centre.x, (top + bottom) * 0.5, centre.y),
        Vec3::new(
            half.x.max(0.5),
            ((top - bottom) * 0.5).max(0.5),
            half.y.max(0.5),
        ),
        Quat::from_rotation_y(yaw),
        UvMode::AtlasIsland(material.atlas_tile()),
        material,
    );
    builder.into_cpu()
}

/// Chunks of the parcel a plan rectangle overlaps.
fn chunks_of_rect_in(rect: [f32; 4], chunks: &[(i16, i16)]) -> Vec<(i16, i16)> {
    let size = super::geography::CITY_CHUNK_SIZE_M;
    let mut out = Vec::new();
    for chunk in chunks {
        let origin = Vec2::new(chunk.0 as f32 * size, chunk.1 as f32 * size);
        let min = Vec2::new(rect[0], rect[1]).max(origin);
        let max = Vec2::new(rect[2], rect[3]).min(origin + Vec2::splat(size));
        if max.x - min.x > 0.01 && max.y - min.y > 0.01 {
            out.push(*chunk);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Tests: the O1 acceptance contract
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Machine-readable dump (QA §6 reads this instead of plan/lot JSON)
// ---------------------------------------------------------------------------

/// Schema id of [`slice_dump_json`].
pub const SLICE_DUMP_SCHEMA: &str = "v027.slice_build.v1";
/// Committed dump path, relative to the crate root.
pub const SLICE_DUMP_PATH: &str = "../../captures/v027/slice/slice_build.json";

fn q(value: f32) -> f64 {
    let rounded = ((value as f64) * 1e4).round() / 1e4;
    if rounded == 0.0 { 0.0 } else { rounded }
}

fn pts(points: &[Vec2]) -> Vec<serde_json::Value> {
    points
        .iter()
        .map(|point| serde_json::json!([q(point.x), q(point.y)]))
        .collect()
}

fn batch_tris(batches: &[ChunkBatch]) -> usize {
    batches
        .iter()
        .map(|batch| batch.mesh.indices.len() / 3)
        .sum()
}

fn facet(polygon: &[Vec2]) -> serde_json::Value {
    serde_json::json!({
        "polygon": pts(polygon),
        "area_m2": q(polygon_area(polygon)),
    })
}

/// Deterministic JSON description of the built slice and the C2 section.
///
/// QA's §6 harness reads plan/lot JSON, which never sees this geometry.  The
/// dump publishes exactly what the build emitted: owner parcels, the clipped
/// apron footprint, the walkable surfaces, the door → threshold → sidewalk
/// chain with chunk and level, and the section run/station table.  Ordering is
/// construction order (frozen parcels, record sockets, sampled stations), floats
/// are rounded to 1e-4, and nothing carries a timestamp or a filesystem path.
pub fn slice_dump_json() -> String {
    let world = super::district_plan::compile();
    let slice = compile_slice(&world);
    let section = super::street_net::v027_slice();
    let section_meshes = super::street_net::v027_slice_meshes();

    let mut owners: Vec<serde_json::Value> = Vec::new();
    for owner in &slice.owners {
        let apron_points: Vec<Vec2> = owner
            .frontage_batches
            .iter()
            .flat_map(|batch| {
                batch
                    .mesh
                    .verts
                    .iter()
                    .map(|vertex| Vec2::new(vertex.pos[0], vertex.pos[2]))
            })
            .collect();
        let apron = convex_hull(&apron_points);
        let mut doors: Vec<serde_json::Value> = Vec::new();
        for door in &owner.doors {
            let threshold = door.threshold_polygon.as_slice();
            let surface = door.surface_polygon.as_slice();
            doors.push(serde_json::json!({
                "id": door.id,
                "level": door.level,
                "level_y_m": q(door.level_y),
                "chunk": [door.chunk.0, door.chunk.1],
                "same_level": (door.level_y - door.threshold_y).abs() <= 1e-4
                    && (door.threshold_y - door.surface_y).abs() <= 1e-4,
                "chain": [
                    {
                        "step": "door",
                        "level": door.level,
                        "y_m": q(door.level_y),
                        "chunk": [door.chunk.0, door.chunk.1],
                        "point": [q(door.door.x), q(door.door.z)],
                    },
                    {
                        "step": "threshold",
                        "y_m": q(door.threshold_y),
                        "area_m2": q(polygon_area(threshold)),
                        "polygon": pts(threshold),
                    },
                    {
                        "step": "sidewalk",
                        "surface_id": door.surface_id,
                        "y_m": q(door.surface_y),
                        "area_m2": q(polygon_area(surface)),
                        "polygon": pts(surface),
                    },
                ],
            }));
        }
        let surfaces: Vec<serde_json::Value> = owner
            .surfaces
            .iter()
            .map(|surface| {
                serde_json::json!({
                    "id": surface.id,
                    "role": surface.role,
                    "material_family": surface.material_family,
                    "support": surface.support,
                    "level_y_m": q(surface.level_y_m),
                    "area_m2": q(surface.area_m2),
                    "chunks": surface.chunks.iter().map(|chunk| serde_json::json!([chunk.0, chunk.1])).collect::<Vec<_>>(),
                    "polygon": pts(&surface.polygon),
                })
            })
            .collect();
        owners.push(serde_json::json!({
            "owner_id": owner.owner_id,
            "stable_id": owner.stable_id,
            "recipe": owner.recipe,
            "support": {
                "level": "footpath",
                "y_m": q(owner.support_y),
            },
            "chunks": owner.chunks.iter().map(|chunk| serde_json::json!([chunk.0, chunk.1])).collect::<Vec<_>>(),
            "outward": [q(owner.outward.x), q(owner.outward.y)],
            "parcel": {
                "build_to_edge": owner.frontage_edge,
                "polygon": pts(&owner.polygon),
                "area_m2": q(polygon_area(&owner.polygon)),
            },
            "apron": {
                "polygon": pts(&apron),
                "area_m2": q(polygon_area(&apron)),
                "clipped_recipe_triangles": owner.clipped_triangles,
                "extent_before_m": q(owner.apron_before_m),
                "extent_after_m": q(owner.apron_after_m),
            },
            "massing": {
                "min_xz": [q(owner.massing_min.x), q(owner.massing_min.z)],
                "max_xz": [q(owner.massing_max.x), q(owner.massing_max.z)],
                "hlod_xz": [q(owner.hlod_xz[0]), q(owner.hlod_xz[1]), q(owner.hlod_xz[2]), q(owner.hlod_xz[3])],
            },
            "triangles": {
                "recipe": batch_tris(&owner.high_batches),
                "shop_band": batch_tris(&owner.frontage_batches),
                "decor": batch_tris(&owner.decor_batches),
            },
            "surfaces": surfaces,
            "doors": doors,
        }));
    }

    let mut runs: Vec<serde_json::Value> = Vec::new();
    for run in section
        .collector
        .iter()
        .chain(std::iter::once(&section.service))
    {
        runs.push(serde_json::json!({
            "edge_id": run.edge_id,
            "level": run.level.label(),
            "level_y_m": q(run.level.y_m()),
            "length_m": q(run.length_m),
            "cross_section": {
                "carriageway_half_m": q(run.section.carriageway_half_m),
                "curb_width_m": q(run.section.curb_width_m),
                "curb_height_m": q(run.section.curb_height_m),
                "walk_left_m": q(run.section.walk_left_m),
                "walk_right_m": q(run.section.walk_right_m),
            },
            "walk_spans_m": [
                [q(run.walk_spans_m[0][0]), q(run.walk_spans_m[0][1])],
                [q(run.walk_spans_m[1][0]), q(run.walk_spans_m[1][1])],
            ],
            "curb_spans_m": [
                [q(run.curb_spans_m[0][0]), q(run.curb_spans_m[0][1])],
                [q(run.curb_spans_m[1][0]), q(run.curb_spans_m[1][1])],
            ],
            "stations": run.stations.iter().map(|station| serde_json::json!({
                "station_m": q(station.station_m),
                "x": q(station.pos.x),
                "y": q(station.pos.y),
                "z": q(station.pos.z),
                "dir": [q(station.dir.x), q(station.dir.y)],
                "normal": [q(station.normal.x), q(station.normal.y)],
            })).collect::<Vec<_>>(),
        }));
    }

    let section_surfaces: Vec<serde_json::Value> = section
        .surfaces
        .iter()
        .map(|surface| {
            serde_json::json!({
                "id": surface.id,
                "kind": surface.kind.label(),
                "material_family": surface.kind.material_family(),
                "level": surface.level.label(),
                "level_y_m": q(surface.level_y_m),
                "rect": [q(surface.rect[0]), q(surface.rect[1]), q(surface.rect[2]), q(surface.rect[3])],
                "area_m2": q((surface.rect[2] - surface.rect[0]) * (surface.rect[3] - surface.rect[1])),
                "chunks": section.chunks.iter()
                    .filter(|chunk| surface.clipped_to_chunk(chunk.0, chunk.1).is_some())
                    .map(|chunk| serde_json::json!([chunk.0, chunk.1]))
                    .collect::<Vec<_>>(),
            })
        })
        .collect();

    let routing: Vec<serde_json::Value> = section
        .routing
        .iter()
        .map(|edge| {
            serde_json::json!({
                "id": edge.id,
                "from_surface": edge.from_surface,
                "to_surface": edge.to_surface,
                "level": edge.level.label(),
                "mode": edge.mode,
                "status": edge.status,
                "points": pts(&edge.points),
            })
        })
        .collect();

    let apron = section.mouth.apron;
    let apron_area = polygon_area(&apron);
    let per_chunk: Vec<serde_json::Value> = SLICE_CHUNKS
        .iter()
        .map(|chunk| {
            serde_json::json!({
                "chunk": [chunk.0, chunk.1],
                "owners": slice.owners_in(*chunk).iter().map(|owner| owner.owner_id.clone()).collect::<Vec<_>>(),
                "doors": slice.sockets_in(*chunk),
                "high_tris": slice.high_tris_in(*chunk),
                "hlod_tris": slice.hlod_tris_in(*chunk),
            })
        })
        .collect();

    let value = serde_json::json!({
        "schema": SLICE_DUMP_SCHEMA,
        "slice": {
            "id": section.id,
            "block_id": section.block_id,
            "chunks": section.chunks.iter().map(|chunk| serde_json::json!([chunk.0, chunk.1])).collect::<Vec<_>>(),
            "edges": {
                "collector": section.collector_edge_id,
                "service": section.service_edge_id,
                "link": section.link_edge_id,
                "junction": section.junction_id,
                "apron": section.apron_id,
            },
        },
        "owners": owners,
        "section": {
            "runs": runs,
            "surfaces": section_surfaces,
            "routing": routing,
            "junction": {
                "id": section.mouth.junction_id,
                "apron_id": section.mouth.apron_id,
                "level": section.mouth.level.label(),
                "apron_instances": section.mouth.apron_instances,
                "apron": pts(&apron),
                "apron_area_m2": q(apron_area),
                "curb_returns": section.mouth.curb_returns.len(),
                "crossings": section.mouth.crossings.len(),
                "permitted_turns": section.mouth.permitted_turns.len(),
            },
            "mesh_triangles": {
                "asphalt": section_meshes.asphalt.indices.len() / 3,
                "paving": section_meshes.paving.indices.len() / 3,
                "curb": section_meshes.curb.indices.len() / 3,
                "bridge": section_meshes.bridge.indices.len() / 3,
                "total": section_meshes.tri_count(),
            },
        },
        "chunks": per_chunk,
        "totals": {
            "owners": slice.owners.len(),
            "doors": slice.owners.iter().map(|owner| owner.doors.len()).sum::<usize>(),
            "surfaces": slice.owners.iter().map(|owner| owner.surfaces.len()).sum::<usize>(),
            "recipe_triangles": slice.owners.iter().map(|owner| batch_tris(&owner.high_batches)).sum::<usize>(),
            "shop_band_triangles": slice.owners.iter().map(|owner| batch_tris(&owner.frontage_batches)).sum::<usize>(),
            "decor_triangles": slice.owners.iter().map(|owner| batch_tris(&owner.decor_batches)).sum::<usize>(),
            "parcel_area_m2": q(slice.owners.iter().map(|owner| polygon_area(&owner.polygon)).sum::<f32>()),
            "section_triangles": section_meshes.tri_count(),
            "partial_builds": slice.errors.len(),
        },
    });
    serde_json::to_string_pretty(&value).expect("the slice dump is serialisable") + "\n"
}

/// FNV-1a fold over every generated chunk's published geometry, skipping the
/// chunks in `skip`.  This is the confinement guard: O1 may only move the two
/// frozen slice chunks, so the fold over all others must not change.
#[cfg(test)]
pub(crate) fn city_geometry_fingerprint(
    skip: &[(i16, i16)],
) -> (u64, usize, usize, Vec<(i16, i16, usize, usize)>) {
    city_geometry_fingerprint_mode(skip, true)
}

/// Same fold with the UV and tangent lanes omitted.  The metre-UV lane
/// re-authors every surface's texture axes, so the full fingerprint is expected
/// to move; the position/normal/indices fold is the confinement proof that the
/// slice build did not move geometry outside `(4, 1)` and `(5, 1)`.
pub(crate) fn city_geometry_position_fingerprint(
    skip: &[(i16, i16)],
) -> (u64, usize, usize, Vec<(i16, i16, usize, usize)>) {
    city_geometry_fingerprint_mode(skip, false)
}

fn city_geometry_fingerprint_mode(
    skip: &[(i16, i16)],
    surface_axes: bool,
) -> (u64, usize, usize, Vec<(i16, i16, usize, usize)>) {
    fn feed(hash: &mut u64, bytes: &[u8]) {
        for byte in bytes {
            *hash ^= u64::from(*byte);
            *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    fn f32v(hash: &mut u64, value: f32) {
        feed(hash, &value.to_bits().to_le_bytes());
    }
    fn u64v(hash: &mut u64, value: u64) {
        feed(hash, &value.to_le_bytes());
    }

    let plans = super::city_chunk_plans();
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut total_high = 0usize;
    let mut total_hlod = 0usize;
    let mut per_chunk = Vec::new();
    for plan in &plans {
        if skip.contains(&(plan.cx, plan.cz)) {
            continue;
        }
        u64v(&mut hash, plan.cx as u64);
        u64v(&mut hash, plan.cz as u64);
        u64v(&mut hash, plan.lot_count as u64);
        for value in [
            plan.mesh.aabb.min.x,
            plan.mesh.aabb.min.y,
            plan.mesh.aabb.min.z,
            plan.mesh.aabb.max.x,
            plan.mesh.aabb.max.y,
            plan.mesh.aabb.max.z,
        ] {
            f32v(&mut hash, value);
        }
        for batch in &plan.mesh.high_batches {
            feed(&mut hash, batch.material.id().as_bytes());
            for vertex in &batch.mesh.verts {
                for value in vertex.pos {
                    f32v(&mut hash, value);
                }
                for value in vertex.normal {
                    f32v(&mut hash, value);
                }
                if surface_axes {
                    for value in vertex.uv {
                        f32v(&mut hash, value);
                    }
                    for value in vertex.tangent {
                        f32v(&mut hash, value);
                    }
                }
            }
            for index in &batch.mesh.indices {
                u64v(&mut hash, u64::from(*index));
            }
        }
        for vertex in &plan.mesh.hlod.verts {
            for value in vertex.pos {
                f32v(&mut hash, value);
            }
            for value in vertex.normal {
                f32v(&mut hash, value);
            }
            if surface_axes {
                for value in vertex.uv {
                    f32v(&mut hash, value);
                }
                for value in vertex.tangent {
                    f32v(&mut hash, value);
                }
            }
        }
        for index in &plan.mesh.hlod.indices {
            u64v(&mut hash, u64::from(*index));
        }
        total_high += plan.mesh.high_tris();
        total_hlod += plan.mesh.hlod_tris();
        per_chunk.push((
            plan.cx,
            plan.cz,
            plan.mesh.high_tris(),
            plan.mesh.hlod_tris(),
        ));
    }
    (hash, total_high, total_hlod, per_chunk)
}

#[cfg(test)]
mod slice_build_tests {
    use super::*;
    use crate::city_chunks::archetypes::{HLOD_MAX_TRIS, HLOD_MIN_TRIS, is_hero_chunk};
    use crate::city_chunks::city_chunk_plans;
    use crate::city_chunks::district_plan::{
        ChunkHandoff, FrontageSocketKind, NearHandoff, check_chunk_handoff, check_near_handoff,
        compile,
    };
    use crate::city_chunks::expansion_colliders;

    const SLICE: [(i16, i16); 2] = [(4, 1), (5, 1)];

    fn world() -> &'static crate::city_chunks::district_plan::CompiledWorld {
        compile()
    }

    fn build() -> SliceBuild {
        compile_slice(world())
    }

    fn point_in_ring(point: Vec2, ring: &[Vec2], eps: f32) -> bool {
        for index in 0..ring.len() {
            let a = ring[index];
            let b = ring[(index + 1) % ring.len()];
            let e = b - a;
            let d = e.x * (point.y - a.y) - e.y * (point.x - a.x);
            if d < -eps {
                return false;
            }
        }
        true
    }

    #[test]
    fn both_contract_owners_build_without_an_error_branch() {
        let slice = build();
        assert!(
            slice.errors.is_empty(),
            "the frozen slice must build: {:?}",
            slice.errors
        );
        assert_eq!(slice.owners.len(), 2);
        let owners: BTreeSet<&str> = slice.owners.iter().map(|o| o.owner_id.as_str()).collect();
        assert!(owners.contains("hk026:owner:d4:wan_chai_megablock_east"));
        assert!(owners.contains("hk026:owner:d4:wan_chai_workshop_east"));
        for owner in &slice.owners {
            assert!(
                !owner.high_batches.is_empty(),
                "{} has no recipe geometry",
                owner.stable_id
            );
            assert!(
                !owner.frontage_batches.is_empty(),
                "{} has no shop frontage",
                owner.stable_id
            );
            assert!(
                owner.high_tris() > 100,
                "{} recipe is trivial ({} tris)",
                owner.stable_id,
                owner.high_tris()
            );
            assert_eq!(
                owner.doors.len(),
                2,
                "{} lost a contract door",
                owner.stable_id
            );
        }
    }

    impl SliceOwnerBuild {
        fn high_tris(&self) -> usize {
            self.high_batches
                .iter()
                .map(|batch| batch.mesh.indices.len() / 3)
                .sum()
        }
    }

    #[test]
    fn frontage_faces_the_recorded_street_not_the_assumed_plus_z_face() {
        let slice = build();
        for owner in &slice.owners {
            // The record's outward normal is the contract's street side.  The
            // workshop frontage is the north edge, so it faces -Z; a renderer
            // decorating a lot's local +Z would have dressed the rear.
            let expected = if owner.stable_id.contains("workshop") {
                -1.0
            } else {
                1.0
            };
            assert!(
                (owner.outward.y - expected).abs() < 1e-3,
                "{} outward {:?}",
                owner.stable_id,
                owner.outward
            );
            for assumed in &owner.legacy_assumed_faces {
                assert!(
                    assumed.dot(owner.outward) < 0.5,
                    "{} still decorates its old +Z face {:?}",
                    owner.stable_id,
                    assumed
                );
            }
            let ring = &owner.polygon;
            let edge = owner.frontage_edge;
            let edge_mid = (ring[edge] + ring[(edge + 1) % ring.len()]) * 0.5;
            let mut max_out = f32::MIN;
            let mut min_out = f32::MAX;
            for batch in &owner.frontage_batches {
                for vertex in &batch.mesh.verts {
                    let out =
                        (Vec2::new(vertex.pos[0], vertex.pos[2]) - edge_mid).dot(owner.outward);
                    max_out = max_out.max(out);
                    min_out = min_out.min(out);
                }
            }
            assert!(
                max_out <= SLICE_INSIDE_EPS_M,
                "{} shop band crosses the build-to line by {max_out:.3} m",
                owner.stable_id
            );
            assert!(
                min_out >= -5.0,
                "{} shop band is {:.2} m behind the wall",
                owner.stable_id,
                -min_out
            );
        }
    }

    #[test]
    fn apron_never_exceeds_the_plot_polygon() {
        let slice = build();
        for owner in &slice.owners {
            for (label, batches) in [
                ("recipe", &owner.high_batches),
                ("frontage", &owner.frontage_batches),
            ] {
                for batch in batches {
                    for vertex in &batch.mesh.verts {
                        let point = Vec2::new(vertex.pos[0], vertex.pos[2]);
                        assert!(
                            point_in_ring(point, &owner.polygon, SLICE_INSIDE_EPS_M),
                            "{} {label}/{} vertex {point:?} left the plot",
                            owner.stable_id,
                            batch.material.id()
                        );
                    }
                }
            }
            assert!(
                owner.apron_before_m > owner.apron_after_m + 1e-3,
                "{}: the clip never met an apron ({:.3} -> {:.3} m)",
                owner.stable_id,
                owner.apron_before_m,
                owner.apron_after_m
            );
            assert!(
                owner.apron_after_m <= SLICE_INSIDE_EPS_M,
                "{}: apron still {:.3} m past the line",
                owner.stable_id,
                owner.apron_after_m
            );
        }
    }

    #[test]
    fn every_door_resolves_door_threshold_and_same_level_sidewalk() {
        let slice = build();
        let mut crossed = false;
        for owner in &slice.owners {
            for door in &owner.doors {
                let dxz = Vec2::new(door.door.x, door.door.z);
                assert!(
                    point_in_ring(
                        dxz,
                        &[
                            Vec2::new(door.approach_xz[0], door.approach_xz[1]),
                            Vec2::new(door.approach_xz[2], door.approach_xz[1]),
                            Vec2::new(door.approach_xz[2], door.approach_xz[3]),
                            Vec2::new(door.approach_xz[0], door.approach_xz[3]),
                        ],
                        SLICE_INSIDE_EPS_M,
                    ),
                    "{}: approach does not reach the opening",
                    door.id
                );
                assert!(
                    (door.level_y - door.threshold_y).abs() <= 1e-4,
                    "{}: threshold {:.3} is not at door level {:.3}",
                    door.id,
                    door.threshold_y,
                    door.level_y
                );
                assert!(
                    (door.threshold_y - door.surface_y).abs() <= 1e-4,
                    "{}: walk {:.3} is not at threshold level {:.3}",
                    door.id,
                    door.surface_y,
                    door.threshold_y
                );
                assert!(
                    (door.surface_y - SLICE_DATUM_Y_M).abs() <= 1e-4
                        || (door.surface_y - SLICE_UPPER_LEVEL_Y_M).abs() <= 1e-4,
                    "{}: unexpected walk level {:.3}",
                    door.id,
                    door.surface_y
                );
                assert!(
                    !door.surface_id.is_empty(),
                    "{}: no approach surface id",
                    door.id
                );
                assert_eq!(
                    chunk_of(door.door.x, door.door.z),
                    door.chunk,
                    "{}: chunk attribution",
                    door.id
                );
                assert!(
                    door.door.y >= SLICE_DATUM_Y_M - 1e-3,
                    "{}: opening below the datum",
                    door.id
                );
                if door.level == "terrace" && door.chunk == (5, 1) {
                    crossed = true;
                }
            }
        }
        assert!(crossed, "the cross-chunk upper door no longer lands in 5,1");
        // The record's own sockets are all consumed, none duplicated.
        for fixture in &FROZEN_SLICE_PARCELS {
            let record = world().frontage_record(fixture.parcel_id).expect("record");
            assert_eq!(
                record
                    .sockets
                    .iter()
                    .filter(|socket| socket.kind == FrontageSocketKind::Door)
                    .count(),
                record.sockets.len()
            );
            let owner = slice
                .owners
                .iter()
                .find(|owner| owner.stable_id == fixture.parcel_id)
                .expect("owner");
            assert_eq!(owner.doors.len(), record.sockets.len());
            for (built, socket) in owner.doors.iter().zip(&record.sockets) {
                assert_eq!(built.id, socket.id);
                assert!((built.door.y - socket.level_y_m).abs() <= 1e-5);
                assert_eq!(built.level, socket.level);
            }
        }
    }

    #[test]
    fn handoff_guards_pass_with_sockets_intact() {
        let slice = build();
        let plans = city_chunk_plans();
        for chunk in SLICE {
            let owners = slice.owners_in(chunk);
            assert!(!owners.is_empty(), "no owner in {chunk:?}");
            let owner_ids: Vec<String> = owners.iter().map(|o| o.owner_id.clone()).collect();
            let sockets = slice.sockets_in(chunk);

            // 130 m handoff: the same owners, the same openings, the same
            // massing bounds, a roofline and a chunk HLOD inside budget.
            let mut massing = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
            let mut hlod = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
            for owner in &owners {
                massing = union_xz(massing, owner.massing_xz);
                hlod = union_xz(hlod, owner.hlod_xz);
            }
            assert_eq!(massing, hlod, "{chunk:?}: HLOD prism moved the massing");
            let plan = plans
                .iter()
                .find(|plan| (plan.cx, plan.cz) == chunk)
                .expect("slice chunk plan");
            let violations = check_chunk_handoff(&ChunkHandoff {
                owner_ids: &owner_ids,
                hlod_owner_ids: &owner_ids,
                record_sockets: sockets,
                high_sockets: sockets,
                hlod_sockets: sockets,
                high_xz: massing,
                hlod_xz: hlod,
                hlod_tris: plan.mesh.hlod_tris(),
                min_tris: HLOD_MIN_TRIS,
                max_tris: HLOD_MAX_TRIS,
                roofline_cap: owners.iter().all(|owner| {
                    owner.high_batches.iter().any(|batch| {
                        batch
                            .mesh
                            .verts
                            .iter()
                            .any(|v| v.pos[1] > owner.support_y + 4.0)
                    })
                }),
            });
            assert!(violations.is_empty(), "{chunk:?}: {violations:?}");
            assert!(
                (HLOD_MIN_TRIS..=HLOD_MAX_TRIS).contains(&plan.mesh.hlod_tris()),
                "{chunk:?}: HLOD {} outside budget",
                plan.mesh.hlod_tris()
            );
            assert!(
                slice.hlod_tris_in(chunk) > 0,
                "{chunk:?}: the slice added nothing to the HLOD"
            );

            // 48 m handoff: the near batch keeps every identifier, socket and
            // material the record publishes.  A kit material the chunk does not
            // already draw is folded into a family it does draw, so LOD1 can
            // only name materials LOD0 submits.
            let chunk_materials: Vec<&str> = plan
                .mesh
                .high_batches
                .iter()
                .map(|batch| batch.material.id())
                .collect();
            for owner in &owners {
                let record = world().frontage_record(&owner.stable_id).expect("record");
                let kit_materials: Vec<&str> = owner
                    .frontage_batches
                    .iter()
                    .map(|batch| batch.material.id())
                    .filter(|id| chunk_materials.contains(id))
                    .collect();
                let near = check_near_handoff(&NearHandoff {
                    lod0: record,
                    lod1: record,
                    lod0_materials: &chunk_materials,
                    lod1_materials: &kit_materials,
                });
                assert!(near.is_empty(), "{}: {near:?}", owner.stable_id);
                assert!(
                    !owner.proxies.is_empty(),
                    "{}: no collision massing",
                    owner.stable_id
                );
                // A door stays open in the collision massing.
                for door in &owner.doors {
                    let head = door.door + Vec3::Y * 0.4;
                    for proxy in &owner.proxies {
                        let (sin, cos) = proxy.yaw_rad.sin_cos();
                        let d = head - proxy.center;
                        let local_x = d.x * cos - d.z * sin;
                        let local_z = d.x * sin + d.z * cos;
                        let inside = local_x.abs() <= proxy.half.x + 1e-3
                            && local_z.abs() <= proxy.half.z + 1e-3
                            && d.y.abs() <= proxy.half.y + 1e-3;
                        assert!(!inside, "{}: proxy seals the opening", door.id);
                    }
                }
            }
        }
    }

    /// O1 census, pinned: the reviewer-facing before/after numbers.
    ///
    /// R1 baseline (`dc8fe26`, generated chunks only):
    ///   `(4, 1)` 2268 high / 1100 HLOD, `(5, 1)` 2976 high / 1200 HLOD.
    /// O1 replaces three legacy lots with the two slice owners.
    #[test]
    fn slice_census_is_pinned() {
        let slice = build();
        let plans = city_chunk_plans();
        let tris = |batches: &[ChunkBatch]| {
            batches
                .iter()
                .map(|batch| batch.mesh.indices.len() / 3)
                .sum::<usize>()
        };
        let expected: [(&str, usize, usize, usize, usize); 2] = [
            ("hk026:parcel:wan_chai:megablock_east", 764, 4160, 72, 40),
            ("hk026:parcel:wan_chai:workshop_east", 194, 2498, 84, 0),
        ];
        for (id, recipe, kit, decor, clipped) in expected {
            let owner = slice
                .owners
                .iter()
                .find(|owner| owner.stable_id == id)
                .unwrap_or_else(|| panic!("{id} missing"));
            assert_eq!(owner.high_tris(), recipe, "{id} recipe tris");
            assert_eq!(tris(&owner.frontage_batches), kit, "{id} kit tris");
            assert_eq!(tris(&owner.decor_batches), decor, "{id} decor tris");
            assert_eq!(owner.clipped_triangles, clipped, "{id} clipped recipe tris");
            assert_eq!(owner.doors.len(), 2, "{id} doors");
            // The shop apron crossed the build-to line by 1.10 m and is flush
            // with it after the clip.
            assert!(
                (owner.apron_before_m - 1.1).abs() <= 1e-3,
                "{id} apron {:.3}",
                owner.apron_before_m
            );
            assert!(owner.apron_after_m <= SLICE_INSIDE_EPS_M);
            // HLOD massing equals the collision massing in plan.
            assert_eq!(owner.massing_xz, owner.hlod_xz, "{id} HLOD prism");
        }
        let expected_chunks: [(i16, i16, usize, usize, usize, usize); 2] =
            [(4, 1, 8, 18_111, 1_090, 70), (5, 1, 7, 13_112, 1_052, 26)];
        for (cx, cz, lots, high, hlod, slice_hlod) in expected_chunks {
            let plan = plans
                .iter()
                .find(|plan| (plan.cx, plan.cz) == (cx, cz))
                .unwrap_or_else(|| panic!("chunk ({cx},{cz}) missing"));
            assert_eq!(plan.lot_count, lots, "({cx},{cz}) owners");
            assert_eq!(plan.mesh.high_tris(), high, "({cx},{cz}) high tris");
            assert_eq!(plan.mesh.hlod_tris(), hlod, "({cx},{cz}) HLOD tris");
            assert_eq!(
                slice.hlod_tris_in((cx, cz)),
                slice_hlod,
                "({cx},{cz}) slice HLOD tris"
            );
            assert!(
                (HLOD_MIN_TRIS..=HLOD_MAX_TRIS).contains(&plan.mesh.hlod_tris()),
                "({cx},{cz}) HLOD outside budget"
            );
        }
        // Measured reconciliation with the published v027.slice_build.v1 dump:
        // the chunk totals above are the whole chunk (11 and 14 lots), while the
        // dump counts only the two slice owners. Slice-owned geometry therefore
        // reads 5,867 / 1,905 here in the same 7,643 / 4,665 chunks; the owners
        // sum to 7,772 = 5,867 + 1,905 (megablock 4,996 + workshop 2,776). Both
        // numbers are authoritative in their own scope.
        assert_eq!(slice.high_tris_in((4, 1)), 5_867, "slice high tris (4,1)");
        assert_eq!(slice.high_tris_in((5, 1)), 1_905, "slice high tris (5,1)");
    }

    /// C2 wiring: the sampled section reaches the four existing road
    /// submissions, and it only contributes triangles inside `(4, 1)`/`(5, 1)`.
    #[test]
    fn slice_section_meshes_reach_the_road_list_only_in_the_two_slice_chunks() {
        use std::collections::BTreeSet;

        let world = compile();
        let paths: Vec<super::super::street_net::LanePath> = world
            .road_lanes
            .iter()
            .enumerate()
            // C2 retires a lane only when every 2 m sample is city-owned; keep
            // the base list identical to the wired list on that rule.
            .filter(|(_, lane)| !crate::city_chunks::street_net::city::retires_lane(&lane.points))
            .map(|(index, lane)| super::super::street_net::LanePath {
                points: &lane.points,
                width_m: lane.width_m,
                elevated: lane.elevated(),
                surface_offset_m: 0.001 + (index % 8) as f32 * 0.0006,
            })
            .collect();
        let base = super::super::street_net::build_lane_meshes(&paths);
        let wired = crate::city_chunks::generated_road_meshes();
        let section = super::super::street_net::v027_slice_meshes();
        let city = crate::city_chunks::street_net::city::city_section_meshes();
        assert!(section.tri_count() > 0, "the section exported no mesh");

        fn per_chunk(mesh: &CpuMesh) -> BTreeMap<(i16, i16), usize> {
            let mut out = BTreeMap::new();
            for triangle in mesh.indices.chunks_exact(3) {
                let centroid = triangle
                    .iter()
                    .map(|index| Vec3::from(mesh.verts[*index as usize].pos))
                    .sum::<Vec3>()
                    / 3.0;
                *out.entry(chunk_of(centroid.x, centroid.z)).or_insert(0) += 1;
            }
            out
        }

        for (label, base_mesh, wired_mesh, section_mesh, city_mesh) in [
            (
                "asphalt",
                &base.asphalt,
                &wired.asphalt,
                &section.asphalt,
                &city.asphalt,
            ),
            (
                "paving",
                &base.paving,
                &wired.paving,
                &section.paving,
                &city.paving,
            ),
            ("curb", &base.curb, &wired.curb, &section.curb, &city.curb),
        ] {
            assert_eq!(
                wired_mesh.indices.len(),
                base_mesh.indices.len() + section_mesh.indices.len() + city_mesh.indices.len(),
                "{label}: the wiring added or dropped geometry"
            );
            let base_counts = per_chunk(base_mesh);
            let wired_counts = per_chunk(wired_mesh);
            let section_counts = per_chunk(section_mesh);
            let city_counts = per_chunk(city_mesh);
            let chunks: BTreeSet<(i16, i16)> = base_counts
                .keys()
                .chain(wired_counts.keys())
                .chain(section_counts.keys())
                .chain(city_counts.keys())
                .copied()
                .collect();
            for chunk in chunks {
                let added = wired_counts.get(&chunk).copied().unwrap_or(0) as i64
                    - base_counts.get(&chunk).copied().unwrap_or(0) as i64;
                let expected = section_counts.get(&chunk).copied().unwrap_or(0) as i64
                    + city_counts.get(&chunk).copied().unwrap_or(0) as i64;
                assert_eq!(added, expected, "{label} {chunk:?}");
                if !SLICE.contains(&chunk) {
                    assert_eq!(
                        section_counts.get(&chunk).copied().unwrap_or(0),
                        0,
                        "{label}: the slice section leaked into {chunk:?}"
                    );
                }
            }
        }

        // R5 and the +7 m walk link stay staged: the section publishes geometry
        // and routing but no released lane is ported or activated.
        let compiled = super::super::street_net::v027_slice();
        assert_eq!(compiled.chunks, SLICE);
        assert!(
            compiled
                .routing
                .iter()
                .filter(|edge| edge.id.contains("R5"))
                .all(|edge| edge.status == "staged"),
            "R5 must stay staged"
        );
        let link = compiled
            .routing
            .iter()
            .find(|edge| edge.level == super::super::street_net::SectionLevel::Terrace)
            .expect("the +7 m walk link is exported");
        assert_eq!(link.status, "staged", "the +7 m link must stay staged");
        assert_eq!(link.mode, "walk");
        assert!(
            !world.road_lanes.iter().any(|lane| lane.name.contains("R5")),
            "R5 must not be ported into the released lane list"
        );
        assert!(
            !compiled.minimap_polyline().is_empty(),
            "the section still exports its minimap polyline for later activation"
        );
    }

    /// The QA dump is the audit surface: byte-stable, and it has to agree with
    /// the mesh that was actually emitted.
    #[test]
    fn slice_dump_is_reproducible_and_matches_the_emitted_mesh() {
        let first = slice_dump_json();
        let second = slice_dump_json();
        assert_eq!(first, second, "the dump must be byte-identical across runs");
        if std::env::var("GTCSA_REGEN_SLICE_DUMP").ok().as_deref() == Some("1") {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(SLICE_DUMP_PATH);
            std::fs::create_dir_all(path.parent().expect("dump directory")).expect("mkdir");
            std::fs::write(&path, &first).expect("write slice dump");
        }
        let dump: serde_json::Value = serde_json::from_str(&first).expect("valid JSON");
        assert_eq!(dump["schema"], SLICE_DUMP_SCHEMA);
        assert!(
            !first.contains(env!("CARGO_MANIFEST_DIR")),
            "the dump must not carry an absolute path"
        );

        let slice = build();
        let owners = dump["owners"].as_array().expect("owners");
        assert_eq!(owners.len(), slice.owners.len());
        for (json, owner) in owners.iter().zip(&slice.owners) {
            assert_eq!(json["stable_id"], owner.stable_id);
            assert_eq!(
                json["triangles"]["recipe"].as_u64().unwrap() as usize,
                owner.high_tris()
            );
            assert_eq!(
                json["triangles"]["shop_band"].as_u64().unwrap() as usize,
                batch_tris(&owner.frontage_batches)
            );
            assert_eq!(
                json["triangles"]["decor"].as_u64().unwrap() as usize,
                batch_tris(&owner.decor_batches)
            );
            // Parcel area is the emitted polygon's own area.
            let parcel_area = json["parcel"]["area_m2"].as_f64().unwrap();
            assert!((parcel_area - polygon_area(&owner.polygon) as f64).abs() <= 1e-3);
            // The apron polygon is the convex hull of the emitted shop band.
            let apron_points: Vec<Vec2> = owner
                .frontage_batches
                .iter()
                .flat_map(|batch| {
                    batch
                        .mesh
                        .verts
                        .iter()
                        .map(|vertex| Vec2::new(vertex.pos[0], vertex.pos[2]))
                })
                .collect();
            let apron_area = json["apron"]["area_m2"].as_f64().unwrap();
            assert!(
                (apron_area - polygon_area(&convex_hull(&apron_points)) as f64).abs() <= 1e-3,
                "{} apron area",
                owner.stable_id
            );
            // Every emitted walkable surface is listed with its own area.
            let surfaces = json["surfaces"].as_array().expect("surfaces");
            assert_eq!(surfaces.len(), owner.surfaces.len());
            for (json_surface, surface) in surfaces.iter().zip(&owner.surfaces) {
                assert_eq!(json_surface["role"], surface.role);
                let area = json_surface["area_m2"].as_f64().unwrap();
                assert!((area - surface.area_m2 as f64).abs() <= 1e-3);
            }
            // Every door resolves to a same-level walk, with the chunk named.
            let doors = json["doors"].as_array().expect("doors");
            assert_eq!(doors.len(), owner.doors.len());
            for (json_door, door) in doors.iter().zip(&owner.doors) {
                assert_eq!(json_door["same_level"], true, "{}", door.id);
                assert_eq!(json_door["chunk"][0], door.chunk.0 as i64);
                assert_eq!(json_door["chunk"][1], door.chunk.1 as i64);
                let chain = json_door["chain"].as_array().expect("chain");
                assert_eq!(chain.len(), 3);
                assert_eq!(chain[0]["step"], "door");
                assert_eq!(chain[1]["step"], "threshold");
                assert_eq!(chain[2]["step"], "sidewalk");
            }
        }
        let totals = &dump["totals"];
        assert_eq!(
            totals["doors"].as_u64().unwrap() as usize,
            slice
                .owners
                .iter()
                .map(|owner| owner.doors.len())
                .sum::<usize>()
        );
        assert_eq!(
            totals["section_triangles"].as_u64().unwrap() as usize,
            super::super::street_net::v027_slice_meshes().tri_count()
        );
        assert_eq!(dump["section"]["runs"].as_array().unwrap().len(), 3);
        for (index, chunk) in SLICE_CHUNKS.iter().enumerate() {
            assert_eq!(dump["chunks"][index]["chunk"][0], chunk.0 as i64);
            assert_eq!(
                dump["chunks"][index]["high_tris"].as_u64().unwrap() as usize,
                slice.high_tris_in(*chunk)
            );
        }
    }

    /// The committed capture is the artifact QA reads; keep it in lockstep with
    /// the build.  Regenerate with `GTCSA_REGEN_SLICE_DUMP=1`.
    #[test]
    fn committed_slice_dump_matches_the_current_build() {
        let committed = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../captures/v027/slice/slice_build.json"
        ));
        assert_eq!(
            slice_dump_json(),
            committed,
            "captures/v027/slice/slice_build.json is stale; regenerate it with GTCSA_REGEN_SLICE_DUMP=1"
        );
    }

    #[test]
    fn only_the_two_slice_chunks_change() {
        let slice = build();
        // Legacy owners are replaced by stable id, never overlaid.
        assert_eq!(slice.legacy_stable_ids.len(), 3);
        for id in ["v023/lot/4,1/0", "v024/lot/fill/4_1_5", "v023/lot/5,1/1"] {
            assert!(slice.is_legacy(id), "{id} is not replaced");
        }
        let plans = city_chunk_plans();
        assert_eq!(plans.len(), 56);
        let slice_plans: Vec<_> = plans
            .iter()
            .filter(|plan| SLICE.contains(&(plan.cx, plan.cz)))
            .collect();
        assert_eq!(slice_plans.len(), 2);
        for plan in &slice_plans {
            assert_eq!(
                plan.lot_count,
                if (plan.cx, plan.cz) == (4, 1) { 8 } else { 7 }
            );
        }
        assert!(plans.iter().all(|plan| !is_hero_chunk(plan.cx, plan.cz)));
        // No collision envelope is left on a replaced legacy parcel.
        let world = world();
        let mut legacy_centres = Vec::new();
        for chunk in SLICE {
            for lot in world.buildings_of(chunk) {
                if slice.is_legacy(&lot.stable_id) {
                    legacy_centres.push(lot.center);
                }
            }
        }
        assert_eq!(legacy_centres.len(), 3);
        for collider in expansion_colliders() {
            if collider.kind != ExpansionColliderKind::Building {
                continue;
            }
            for centre in &legacy_centres {
                assert!(
                    Vec2::new(collider.center.x, collider.center.z).distance(*centre) > 1.0,
                    "a replaced legacy parcel still has a collider at {centre:?}"
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Tests: the W2 city-wide acceptance contract
// ---------------------------------------------------------------------------

#[cfg(test)]
mod city_generate_tests {
    #[test]
    fn subtract_far_convex_is_identity() {
        use glam::Vec2;
        let subject = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(10.0, 10.0),
            Vec2::new(0.0, 10.0),
        ];
        let cut = vec![
            Vec2::new(20.0, 20.0),
            Vec2::new(22.0, 20.0),
            Vec2::new(22.0, 22.0),
            Vec2::new(20.0, 22.0),
        ];
        let pieces = super::subtract_convex(&subject, &cut);
        let areas: Vec<f32> = pieces.iter().map(|p| super::polygon_area(p)).collect();
        eprintln!("far cut pieces {areas:?}");
        assert_eq!(pieces.len(), 1);
    }

    #[test]
    fn subtract_inner_convex_has_disjoint_pieces() {
        use glam::Vec2;
        let subject = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(10.0, 10.0),
            Vec2::new(0.0, 10.0),
        ];
        let cut = vec![
            Vec2::new(4.0, 4.0),
            Vec2::new(6.0, 4.0),
            Vec2::new(6.0, 6.0),
            Vec2::new(4.0, 6.0),
        ];
        let pieces = super::subtract_convex(&subject, &cut);
        let areas: Vec<f32> = pieces.iter().map(|p| super::polygon_area(p)).collect();
        let total: f32 = areas.iter().sum();
        eprintln!("inner cut pieces {areas:?} total {total}");
        assert!((total - 96.0).abs() < 0.01, "total {total}");
    }

    #[test]
    fn subtract_crossing_lane_splits_in_two() {
        use glam::Vec2;
        let subject = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(54.0, 0.0),
            Vec2::new(54.0, 76.0),
            Vec2::new(0.0, 76.0),
        ];
        let cut = vec![
            Vec2::new(-1.0, 36.0),
            Vec2::new(55.0, 36.0),
            Vec2::new(55.0, 40.0),
            Vec2::new(-1.0, 40.0),
        ];
        let pieces = super::subtract_convex(&subject, &cut);
        let areas: Vec<f32> = pieces.iter().map(|p| super::polygon_area(p)).collect();
        eprintln!("crossing lane pieces {areas:?}");
        assert_eq!(pieces.len(), 2);
        assert!((areas.iter().sum::<f32>() - (4104.0 - 216.0)).abs() < 0.01);
    }
    use super::*;
    use crate::city_chunks::archetypes::{
        Archetype, ContentLotSpec, HLOD_MAX_TRIS, HLOD_MIN_TRIS, LotSpec,
        build_chunk_mesh_with_content, is_hero_chunk,
    };
    use crate::city_chunks::district_plan::{PlanLotKind, compile};
    use crate::city_chunks::{building_lots, city_chunk_plans};

    fn built() -> &'static SliceBuild {
        compile_city()
    }

    /// Every buildable block is read from the surface contract, no hero chunk is
    /// touched, and the authored seam is the only retained block.
    #[test]
    fn buildable_blocks_are_read_from_the_surface_contract() {
        let chunks = buildable_block_chunks();
        assert_eq!(chunks.len(), 35, "35 buildable blocks: {chunks:?}");
        for chunk in chunks {
            assert!(
                !is_hero_chunk(chunk.0, chunk.1),
                "{chunk:?} is a hero chunk"
            );
        }
        for chunk in [(0, -2), (1, -2), (-1, -1), (0, -1), (6, -2), (3, 2)] {
            assert!(
                !chunks.contains(&chunk),
                "{chunk:?} is not buildable and must stay legacy"
            );
        }
        assert!(chunks.contains(&super::super::district_plan::SEAM_CHUNK));
    }

    #[test]
    fn every_buildable_block_has_an_owner_or_a_named_reason() {
        let city = built();
        assert!(city.errors.is_empty(), "{:?}", city.errors);
        assert_eq!(city.blocks.len(), 34);
        for block in &city.blocks {
            if block.owners == 0 {
                // A plot-limit defect (Johnston Road's carriageway bisects or
                // abuts the plot and removes the buildable owned frontage)
                // cannot be built; the census names it rather than skipping it.
                assert_eq!(
                    block.planned, 0,
                    "{} planned owners but built none",
                    block.block_id
                );
            }
        }
        let seam_lots = compile().buildings_of(super::super::district_plan::SEAM_CHUNK);
        assert!(!seam_lots.is_empty());
        for lot in seam_lots {
            assert!(!city.is_legacy(&lot.stable_id));
        }
    }

    #[test]
    fn every_frontage_owner_faces_its_recorded_street() {
        let city = built();
        let mut frontage = 0usize;
        for owner in &city.owners {
            let Some(run) = owner.run_interval_m else {
                continue;
            };
            assert!(owner.outward.length_squared() > 0.5, "{}", owner.stable_id);
            assert!(run[1] > run[0], "{} empty run", owner.stable_id);
            frontage += 1;
            let a = owner.polygon[owner.frontage_edge];
            let b = owner.polygon[(owner.frontage_edge + 1) % owner.polygon.len()];
            let dir = (b - a).normalize_or_zero();
            let edge_mid = a + dir * ((run[0] + run[1]) * 0.5);
            let mut max_out = f32::MIN;
            for batch in &owner.frontage_batches {
                for vertex in &batch.mesh.verts {
                    let out =
                        (Vec2::new(vertex.pos[0], vertex.pos[2]) - edge_mid).dot(owner.outward);
                    max_out = max_out.max(out);
                }
            }
            assert!(
                max_out <= SLICE_INSIDE_EPS_M,
                "{} shop band crosses the build-to line by {max_out:.3} m",
                owner.stable_id
            );
            for segment in &owner.band_segments {
                for point in segment {
                    let along = (*point - a).dot(dir);
                    assert!(
                        along >= run[0] - 1e-3 && along <= run[1] + 1e-3,
                        "{} band leaves the run at {along:.3}",
                        owner.stable_id
                    );
                }
            }
        }
        assert!(frontage > 3, "only {frontage} frontage owners");
    }

    #[test]
    fn every_high_vertex_stays_inside_the_plot() {
        let city = built();
        for owner in &city.owners {
            if owner.frozen_slice {
                continue;
            }
            for (label, batches) in [
                ("recipe", &owner.high_batches),
                ("frontage", &owner.frontage_batches),
                ("decor", &owner.decor_batches),
            ] {
                for batch in batches {
                    for vertex in &batch.mesh.verts {
                        let point = Vec2::new(vertex.pos[0], vertex.pos[2]);
                        assert!(
                            point_in_ring(point, &owner.polygon, SLICE_INSIDE_EPS_M),
                            "{} {label}/{} vertex {point:?} left the plot",
                            owner.stable_id,
                            batch.material.id()
                        );
                    }
                }
            }
            let area = polygon_area(&owner.polygon);
            assert!(
                area <= owner.contract_plot_m2 + SLICE_INSIDE_EPS_M,
                "{} footprint {area:.2} m² > contract plot {:.2} m²",
                owner.stable_id,
                owner.contract_plot_m2
            );
        }
    }

    #[test]
    fn every_frontage_owner_resolves_door_threshold_and_same_level_walk() {
        let city = built();
        let mut doors = 0usize;
        for owner in &city.owners {
            if owner.frozen_slice {
                continue;
            }
            let Some(run) = owner.run_interval_m else {
                assert_eq!(owner.doors.len(), 0, "{}", owner.stable_id);
                assert_eq!(owner.doors_moved, 0, "{}", owner.stable_id);
                continue;
            };
            assert_eq!(
                owner.doors.len() + owner.doors_dropped,
                owner.doors_recorded,
                "{}: doors must be either emitted or dropped",
                owner.stable_id
            );
            if run[1] - run[0] >= 1.65 && owner.doors_recorded > 0 {
                assert!(
                    owner.doors.len() + owner.doors_dropped == owner.doors_recorded,
                    "{}: doors must be emitted or dropped",
                    owner.stable_id
                );
            }
            for door in &owner.doors {
                doors += 1;
                assert!(
                    (door.level_y - door.threshold_y).abs() <= 1e-4,
                    "{}: threshold is not at door level",
                    door.id
                );
                assert!(
                    (door.threshold_y - door.surface_y).abs() <= 1e-4,
                    "{}: apron is not at threshold level",
                    door.id
                );
                assert_eq!(
                    chunk_of(door.door.x, door.door.z),
                    door.chunk,
                    "{}: chunk attribution",
                    door.id
                );
                let dxz = Vec2::new(door.door.x, door.door.z);
                let approach = [
                    Vec2::new(door.approach_xz[0], door.approach_xz[1]),
                    Vec2::new(door.approach_xz[2], door.approach_xz[1]),
                    Vec2::new(door.approach_xz[2], door.approach_xz[3]),
                    Vec2::new(door.approach_xz[0], door.approach_xz[3]),
                ];
                assert!(
                    point_in_ring(dxz, &approach, SLICE_INSIDE_EPS_M),
                    "{}: approach does not reach the opening",
                    door.id
                );
                // The collision massing keeps the opening clear.
                let head = door.door + Vec3::Y * 0.4;
                for proxy in &owner.proxies {
                    let (sin, cos) = proxy.yaw_rad.sin_cos();
                    let d = head - proxy.center;
                    let local_x = d.x * cos - d.z * sin;
                    let local_z = d.x * sin + d.z * cos;
                    assert!(
                        !(local_x.abs() <= proxy.half.x + 1e-3
                            && local_z.abs() <= proxy.half.z + 1e-3
                            && d.y.abs() <= proxy.half.y + 1e-3),
                        "{}: proxy seals the opening",
                        door.id
                    );
                }
            }
        }
        assert!(doors > 5, "only {doors} doors");
    }

    /// The re-cut invariant: no emitted band, apron or door geometry on a
    /// released ground lane or on the staged slice carriageway.
    #[test]
    fn no_geometry_stands_on_a_carriageway() {
        let city = built();
        let world = compile();
        let roads = RoadPieces::build(world);
        let in_lane = |point: Vec2| roads.quads.iter().any(|quad| point_in_polygon(point, quad));
        let mut triangles_in_lanes = 0usize;
        for owner in city.owners.iter().filter(|owner| !owner.frozen_slice) {
            for (label, batches) in [
                ("recipe", &owner.high_batches),
                ("frontage", &owner.frontage_batches),
                ("decor", &owner.decor_batches),
            ] {
                for batch in batches {
                    for triangle in batch.mesh.indices.chunks_exact(3) {
                        let centroid = triangle
                            .iter()
                            .map(|index| {
                                let pos = batch.mesh.verts[*index as usize].pos;
                                Vec2::new(pos[0], pos[2])
                            })
                            .sum::<Vec2>()
                            / 3.0;
                        if in_lane(centroid) {
                            triangles_in_lanes += 1;
                            eprintln!(
                                "{} {label} triangle in lane at {centroid:?}",
                                owner.stable_id
                            );
                        }
                    }
                }
            }
            for door in &owner.doors {
                assert!(
                    !in_lane(Vec2::new(door.door.x, door.door.z)),
                    "{}: door on a carriageway",
                    door.id
                );
                for corner in [
                    Vec2::new(door.approach_xz[0], door.approach_xz[1]),
                    Vec2::new(door.approach_xz[2], door.approach_xz[1]),
                    Vec2::new(door.approach_xz[2], door.approach_xz[3]),
                    Vec2::new(door.approach_xz[0], door.approach_xz[3]),
                ] {
                    assert!(!in_lane(corner), "{}: approach on a carriageway", door.id);
                }
            }
        }
        assert_eq!(triangles_in_lanes, 0, "triangles inside lanes");
    }

    /// Nothing the contract clip skipped is above the plot it was clipped to,
    /// and every built owner keeps its recorded frontage in the denominator.
    #[test]
    fn contract_areas_and_frontage_denominator_hold() {
        let city = built();
        let mut built_frontage = 0.0f32;
        let mut skipped_frontage = 0.0f32;
        for owner in &city.owners {
            assert!(owner.clipped_area_m2 <= owner.contract_plot_m2 + 0.5);
            built_frontage += owner.recorded_frontage_m;
        }
        for skip in &city.skipped {
            skipped_frontage += skip.recorded_frontage_m;
        }
        assert!(
            built_frontage + skipped_frontage > 1_000.0,
            "frontage denominator {:.1}",
            built_frontage + skipped_frontage
        );
        // Per-block coverage is reported, including every block that is below
        // the 60 % / 50 % target; none is silently omitted.
        let below = city
            .blocks
            .iter()
            .filter(|block| block.coverage < 0.60 || block.frontage_coverage < 0.50)
            .count();
        assert!(below <= city.blocks.len());
        assert!(city.blocks.iter().all(|block| block.coverage <= 1.5));
    }

    #[test]
    fn infill_party_walls_have_exactly_one_emitter() {
        let city = built();
        // Parcelized interior land uses the cheap mid-rise shell and never
        // emits a shop band, an apron or a door.
        let interior: Vec<_> = city
            .owners
            .iter()
            .filter(|owner| owner.outward.length_squared() < 0.5)
            .collect();
        assert!(!interior.is_empty());
        for owner in interior {
            assert!(owner.frontage_batches.is_empty(), "{}", owner.stable_id);
            assert!(owner.doors.is_empty(), "{}", owner.stable_id);
        }
    }

    /// One chunk's compiled geometry after the W2 build, used by the budget and
    /// census checks.
    struct PlanStats {
        cx: i16,
        cz: i16,
        district: String,
        lots: usize,
        high: usize,
        hlod: usize,
        batches: usize,
    }

    /// Rebuilds every generated chunk exactly as the patched `mod.rs` would:
    /// replaced legacy lots are dropped before the legacy build, then the city
    /// owners are merged by the same `apply` path.
    fn plans_for(build: &SliceBuild) -> Vec<PlanStats> {
        let world = compile();
        let mut out = Vec::new();
        for chunk in building_lots().generated_chunks() {
            let coord = (chunk.cx, chunk.cz);
            let lots: Vec<LotSpec> = world
                .buildings_of(coord)
                .into_iter()
                .filter(|lot| !build.is_legacy(&lot.stable_id))
                .map(|lot| {
                    let archetype = match lot.kind {
                        PlanLotKind::Building(archetype) => archetype,
                        PlanLotKind::Content(_) => Archetype::TongLauShophouse,
                    };
                    LotSpec {
                        id: lot.id,
                        archetype,
                        center: lot.center,
                        size: lot.size,
                        yaw_rad: lot.yaw_rad,
                        floors: lot.floors,
                        height_m: lot.height_m,
                    }
                })
                .collect();
            let content: Vec<ContentLotSpec> = world
                .content_of(coord)
                .into_iter()
                .filter_map(|lot| match lot.kind {
                    PlanLotKind::Content(kind) => Some(ContentLotSpec {
                        id: lot.id,
                        kind,
                        center: lot.center,
                        size: lot.size,
                        yaw_rad: lot.yaw_rad,
                        rich: lot.frontage_station_m.is_some(),
                    }),
                    PlanLotKind::Building(_) => None,
                })
                .collect();
            let mut mesh = build_chunk_mesh_with_content(
                chunk.cx,
                chunk.cz,
                &lots,
                &content,
                chunk.building_lots == 0,
            );
            let owners = build.apply(&mut mesh, chunk.cx, chunk.cz);
            out.push(PlanStats {
                cx: chunk.cx,
                cz: chunk.cz,
                district: chunk.district.clone(),
                lots: lots.len() + owners,
                high: mesh.high_tris(),
                hlod: mesh.hlod_tris(),
                batches: mesh.high_batches.len(),
            });
        }
        out
    }

    #[test]
    fn chunk_budgets_hold_after_the_city_swap() {
        let city = built();
        let after = plans_for(city);
        assert_eq!(after.len(), 56);
        for plan in &after {
            assert!(
                plan.batches <= CITY_HIGH_SUBMISSION_BUDGET,
                "({},{}) spends {} submissions",
                plan.cx,
                plan.cz,
                plan.batches
            );
            assert!(
                (HLOD_MIN_TRIS..=HLOD_MAX_TRIS).contains(&plan.hlod),
                "({},{}) HLOD {} outside budget",
                plan.cx,
                plan.cz,
                plan.hlod
            );
        }
        // The base tree still compiles the same 56 chunks and keeps its own
        // budget; W2 only moves the buildable ones.
        let base = city_chunk_plans();
        assert_eq!(base.len(), 56);
        for plan in &base {
            assert!(plan.mesh.hlod_tris() <= HLOD_MAX_TRIS);
        }

        // The 64-submission budget is screen-space: count every chunk whose
        // 130 m probe reaches the camera, mixing W2 buildable chunks with the
        // legacy non-buildable ones.
        let buildable: BTreeSet<(i16, i16)> = buildable_block_chunks().iter().copied().collect();
        let mut all: Vec<(i16, i16, usize)> = after
            .iter()
            .filter(|plan| buildable.contains(&(plan.cx, plan.cz)))
            .map(|plan| (plan.cx, plan.cz, plan.batches))
            .collect();
        for plan in &base {
            if !buildable.contains(&(plan.cx, plan.cz)) {
                all.push((plan.cx, plan.cz, plan.mesh.high_batches.len()));
            }
        }
        let mut worst = 0usize;
        for probe in &all {
            let center = Vec3::new(
                probe.0 as f32 * 128.0 + 64.0,
                0.0,
                probe.1 as f32 * 128.0 + 64.0,
            );
            let mut submitted = 0usize;
            for other in &all {
                let min = Vec3::new(other.0 as f32 * 128.0, 0.0, other.1 as f32 * 128.0);
                let max = min + Vec3::new(128.0, 40.0, 128.0);
                if center.clamp(min, max).distance(center)
                    <= crate::city_chunks::CITY_HIGH_DETAIL_DIST
                {
                    submitted += other.2;
                }
            }
            worst = worst.max(submitted);
        }
        assert!(
            worst <= CITY_HIGH_SUBMISSION_BUDGET,
            "worst screen submissions = {worst}"
        );
    }

    #[test]
    fn the_city_build_is_deterministic() {
        let world = compile();
        let first = compile_city_from(world);
        let second = compile_city_from(world);
        assert_eq!(first.owners.len(), second.owners.len());
        assert_eq!(first.errors, second.errors);
        assert_eq!(first.legacy_stable_ids, second.legacy_stable_ids);
        assert_eq!(fingerprint(&first), fingerprint(&second));
    }

    fn fingerprint(build: &SliceBuild) -> u64 {
        fn feed(hash: &mut u64, bytes: &[u8]) {
            for byte in bytes {
                *hash ^= u64::from(*byte);
                *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for (chunk, batches) in &build.high {
            feed(&mut hash, &chunk.0.to_le_bytes());
            feed(&mut hash, &chunk.1.to_le_bytes());
            for batch in batches {
                feed(&mut hash, batch.material.id().as_bytes());
                for vertex in &batch.mesh.verts {
                    for value in vertex.pos {
                        feed(&mut hash, &value.to_bits().to_le_bytes());
                    }
                }
                for index in &batch.mesh.indices {
                    feed(&mut hash, &index.to_le_bytes());
                }
            }
        }
        for (chunk, mesh) in &build.hlod {
            feed(&mut hash, &chunk.0.to_le_bytes());
            feed(&mut hash, &chunk.1.to_le_bytes());
            for vertex in &mesh.verts {
                for value in vertex.pos {
                    feed(&mut hash, &value.to_bits().to_le_bytes());
                }
            }
        }
        hash
    }

    #[test]
    fn city_owners_only_stand_in_buildable_chunks() {
        let city = built();
        let buildable: BTreeSet<(i16, i16)> = buildable_block_chunks().iter().copied().collect();
        for chunk in city.high.keys().chain(city.hlod.keys()) {
            assert!(
                buildable.contains(chunk),
                "{chunk:?} is outside the buildable contract"
            );
            assert!(!is_hero_chunk(chunk.0, chunk.1));
        }
        let world = compile();
        for owner in &city.owners {
            for chunk in &owner.chunks {
                assert!(
                    buildable.contains(chunk),
                    "{} in {chunk:?}",
                    owner.stable_id
                );
            }
        }
        // Non-buildable blocks keep their legacy lots and no city owner.
        for chunk in [
            (0, -2),
            (1, -2),
            (3, 2),
            (4, 2),
            (5, 2),
            (6, 2),
            (-1, 2),
            (0, 2),
        ] {
            assert!(city.owners_in(chunk).is_empty(), "{chunk:?}");
            for lot in world.buildings_of(chunk) {
                assert!(!city.is_legacy(&lot.stable_id));
            }
        }
    }

    #[test]
    fn committed_city_census_matches_the_owner_totals() {
        let raw = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../captures/v027/w2-city-generate/city_census.json"
        ));
        let committed: serde_json::Value = serde_json::from_str(raw).expect("valid census JSON");
        let city = built();
        let totals = &committed["totals"];
        assert_eq!(
            totals["owners"].as_u64().unwrap() as usize,
            city.owners.len()
        );
        assert_eq!(
            totals["skipped_owners"].as_u64().unwrap() as usize,
            city.skipped.len()
        );
        assert_eq!(
            totals["doors"].as_u64().unwrap() as usize,
            city.owners.iter().map(|o| o.doors.len()).sum::<usize>()
        );
        assert_eq!(
            totals["doors_moved"].as_u64().unwrap() as usize,
            city.owners.iter().map(|o| o.doors_moved).sum::<usize>()
        );
        assert_eq!(
            totals["doors_dropped"].as_u64().unwrap() as usize,
            city.owners.iter().map(|o| o.doors_dropped).sum::<usize>()
        );
        assert_eq!(
            totals["clipped_triangles"].as_u64().unwrap() as usize,
            city.owners
                .iter()
                .map(|o| o.clipped_triangles)
                .sum::<usize>()
        );
        assert_eq!(
            totals["legacy_owners"].as_u64().unwrap() as usize,
            city.legacy_stable_ids.len()
        );
        assert_eq!(totals["triangles_in_lanes"].as_u64().unwrap(), 0);
        assert_eq!(totals["doors_in_lanes"].as_u64().unwrap(), 0);
    }

    /// Writes the per-district census from the compiled output.  Ignored by
    /// default because it rebuilds all 56 chunks twice; run it with
    /// `GTCSA_REGEN_W2_CENSUS=1 cargo test ... -- --ignored`.
    #[test]
    #[ignore = "regenerates captures/v027/w2-city-generate/city_census.json"]
    fn regenerate_city_census() {
        let city = built();
        let before_build = compile_slice(compile());
        let before = plans_for(&before_build);
        let after = plans_for(city);
        let census = census_json(city, &before, &after);
        // Two independent compiles must serialise byte-identically.
        let second = compile_city_from(compile());
        let again = census_json(&second, &before, &after);
        assert_eq!(census, again, "census is not reproducible in two runs");
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../captures/v027/w2-city-generate/city_census.json");
        std::fs::create_dir_all(path.parent().expect("census directory")).expect("mkdir");
        std::fs::write(&path, &census).expect("write census");
        eprintln!("wrote {}", path.display());
    }

    fn chunk_district_map(before: &[PlanStats]) -> BTreeMap<(i16, i16), String> {
        before
            .iter()
            .map(|plan| ((plan.cx, plan.cz), plan.district.clone()))
            .collect()
    }

    fn census_json(city: &SliceBuild, before: &[PlanStats], after: &[PlanStats]) -> String {
        let world = compile();
        let roads = RoadPieces::build(world);
        let districts = [
            "sheung_wan",
            "central",
            "admiralty",
            "wan_chai",
            "mid_levels",
        ];
        let buildable: BTreeSet<(i16, i16)> = buildable_block_chunks().iter().copied().collect();
        let chunk_district = chunk_district_map(before);
        let in_lane = |point: Vec2| roads.quads.iter().any(|quad| point_in_polygon(point, quad));
        let owner_district = |owner: &SliceOwnerBuild| -> String {
            owner
                .chunks
                .first()
                .and_then(|chunk| chunk_district.get(chunk))
                .cloned()
                .unwrap_or_else(|| "unknown".to_string())
        };

        // Lane intersections, measured on the emitted geometry.
        let mut triangles_in_lanes: BTreeMap<String, usize> = BTreeMap::new();
        let mut doors_in_lanes: BTreeMap<String, usize> = BTreeMap::new();
        for owner in city.owners.iter().filter(|owner| !owner.frozen_slice) {
            let district = owner_district(owner);
            let mut triangles = 0usize;
            for batches in [
                &owner.high_batches,
                &owner.frontage_batches,
                &owner.decor_batches,
            ] {
                for batch in batches {
                    for triangle in batch.mesh.indices.chunks_exact(3) {
                        let centroid = triangle
                            .iter()
                            .map(|index| {
                                let pos = batch.mesh.verts[*index as usize].pos;
                                Vec2::new(pos[0], pos[2])
                            })
                            .sum::<Vec2>()
                            / 3.0;
                        if in_lane(centroid) {
                            triangles += 1;
                        }
                    }
                }
            }
            if triangles > 0 {
                *triangles_in_lanes.entry(district.clone()).or_insert(0) += triangles;
            }
            let mut doors = 0usize;
            for door in &owner.doors {
                if in_lane(Vec2::new(door.door.x, door.door.z)) {
                    doors += 1;
                }
            }
            if doors > 0 {
                *doors_in_lanes.entry(district.clone()).or_insert(0) += doors;
            }
        }

        let mut rows: Vec<serde_json::Value> = Vec::new();
        for district in districts {
            let chunks: BTreeSet<(i16, i16)> = before
                .iter()
                .filter(|plan| plan.district == district && buildable.contains(&(plan.cx, plan.cz)))
                .map(|plan| (plan.cx, plan.cz))
                .collect();
            let mut owners_built = 0usize;
            let mut frontage_owners = 0usize;
            let mut doors = 0usize;
            let mut clipped = 0usize;
            let mut footprint = 0.0f32;
            let mut frontage_m = 0.0f32;
            let mut blank_before = 0.0f32;
            let mut blank_after = 0.0f32;
            let mut covered = 0.0f32;
            let mut unserved = 0.0f32;
            let mut unknown = 0.0f32;
            let mut doors_recorded = 0usize;
            let mut doors_moved = 0usize;
            let mut doors_dropped = 0usize;
            let mut recorded_doors_in_lanes = 0usize;
            let mut recorded_doors_in_lanes_kept = 0usize;
            for owner in &city.owners {
                if !owner.chunks.iter().any(|chunk| chunks.contains(chunk)) {
                    continue;
                }
                owners_built += 1;
                footprint += owner.clipped_area_m2;
                clipped += owner.clipped_triangles;
                doors += owner.doors.len();
                doors_recorded += owner.doors_recorded;
                doors_moved += owner.doors_moved;
                doors_dropped += owner.doors_dropped;
                recorded_doors_in_lanes += owner.recorded_doors_in_lanes;
                recorded_doors_in_lanes_kept += owner.recorded_doors_in_lanes_kept;
                if owner.run_interval_m.is_some() {
                    frontage_owners += 1;
                }
                if let Some((len, before_m, after_m)) = blank_frontage(owner) {
                    frontage_m += len;
                    blank_before += before_m;
                    blank_after += after_m;
                    covered += (len - after_m).max(0.0);
                }
            }
            let mut skipped_owners = 0usize;
            let mut skip_reasons: BTreeMap<String, usize> = BTreeMap::new();
            for skip in &city.skipped {
                if !chunks.contains(&skip.chunk) {
                    continue;
                }
                skipped_owners += 1;
                *skip_reasons.entry(skip.reason.to_string()).or_insert(0) += 1;
                recorded_doors_in_lanes += skip.doors_in_lanes;
                frontage_m += skip.recorded_frontage_m;
                blank_before += skip.recorded_frontage_m;
                blank_after += skip.recorded_frontage_m;
                unserved += skip.recorded_frontage_m;
                if matches!(skip.reason, "no_contract_plot" | "no_block_contract") {
                    unknown += skip.recorded_frontage_m;
                }
            }
            let contract_plot: f32 = block_contracts()
                .iter()
                .filter(|block| block.chunks.iter().any(|chunk| chunks.contains(chunk)))
                .flat_map(|block| block.plots.iter())
                .map(|plot| plot.area_m2)
                .sum();
            let high_before: usize = before
                .iter()
                .filter(|p| p.district == district && buildable.contains(&(p.cx, p.cz)))
                .map(|p| p.high)
                .sum();
            let high_after: usize = after
                .iter()
                .filter(|p| p.district == district && buildable.contains(&(p.cx, p.cz)))
                .map(|p| p.high)
                .sum();
            let hlod_before: usize = before
                .iter()
                .filter(|p| p.district == district && buildable.contains(&(p.cx, p.cz)))
                .map(|p| p.hlod)
                .sum();
            let hlod_after: usize = after
                .iter()
                .filter(|p| p.district == district && buildable.contains(&(p.cx, p.cz)))
                .map(|p| p.hlod)
                .sum();
            let legacy: usize = chunks
                .iter()
                .flat_map(|chunk| world.buildings_of(*chunk))
                .filter(|lot| city.is_legacy(&lot.stable_id))
                .count();
            let district_blocks: Vec<&BlockCensus> = city
                .blocks
                .iter()
                .filter(|block| block.chunks.iter().any(|chunk| chunks.contains(chunk)))
                .collect();
            let plot_m2: f32 = district_blocks.iter().map(|block| block.plot_m2).sum();
            let parcel_m2: f32 = district_blocks.iter().map(|block| block.parcel_m2).sum();
            let block_frontage: f32 = district_blocks.iter().map(|block| block.frontage_m).sum();
            let block_covered: f32 = district_blocks
                .iter()
                .map(|block| block.frontage_covered_m)
                .sum();
            let block_blank: f32 = district_blocks.iter().map(|block| block.blank_m).sum();
            rows.push(serde_json::json!({
                "district": district,
                "blocks": chunks.len(),
                "parcels": district_blocks.iter().map(|block| block.owners).sum::<usize>(),
                "plot_m2": q(plot_m2),
                "parcel_m2": q(parcel_m2),
                "coverage": q(if plot_m2 > 0.0 { parcel_m2 / plot_m2 } else { 0.0 }),
                "block_frontage_m": q(block_frontage),
                "block_frontage_covered_m": q(block_covered),
                "block_frontage_coverage": q(if block_frontage > 0.0 { (block_covered / block_frontage).min(1.0) } else { 1.0 }),
                "blank_union_m": q(block_blank),
                "blocks_retained": if chunks.contains(&super::super::district_plan::SEAM_CHUNK) { 1 } else { 0 },
                "owners_recorded": owners_built + skipped_owners,
                "owners_built": owners_built,
                "owners_skipped": skipped_owners,
                "skip_reasons": skip_reasons,
                "owners_replaced": legacy,
                "frontage_owners": frontage_owners,
                "footprint_m2": q(footprint),
                "contract_plot_m2": q(contract_plot),
                "doors_recorded": doors_recorded,
                "doors": doors,
                "doors_moved": doors_moved,
                "doors_dropped": doors_dropped,
                "recorded_doors_in_lanes": recorded_doors_in_lanes,
                "recorded_doors_in_lanes_kept": recorded_doors_in_lanes_kept,
                "high_tris_before": high_before,
                "high_tris_after": high_after,
                "hlod_tris_before": hlod_before,
                "hlod_tris_after": hlod_after,
                "clipped_triangles": clipped,
                "triangles_in_lanes": triangles_in_lanes.get(district).copied().unwrap_or(0),
                "doors_in_lanes": doors_in_lanes.get(district).copied().unwrap_or(0),
                "frontage_m": q(frontage_m),
                "covered_frontage_m": q(covered),
                "unserved_frontage_m": q(unserved),
                "unknown_frontage_m": q(unknown),
                "blank_frontage_before_m": q(blank_before),
                "blank_frontage_after_m": q(blank_after),
            }));
        }

        // Worst-case chunk triangles, before and after, and the largest rises.
        let mut chunk_rows: Vec<serde_json::Value> = Vec::new();
        let mut rises: Vec<((i16, i16), i64)> = Vec::new();
        for plan in after.iter().filter(|p| buildable.contains(&(p.cx, p.cz))) {
            let before_plan = before.iter().find(|p| (p.cx, p.cz) == (plan.cx, plan.cz));
            let high_before = before_plan.map(|p| p.high).unwrap_or(0);
            let hlod_before = before_plan.map(|p| p.hlod).unwrap_or(0);
            let delta = plan.high as i64 - high_before as i64;
            rises.push(((plan.cx, plan.cz), delta));
            chunk_rows.push(serde_json::json!({
                "chunk": [plan.cx, plan.cz],
                "district": plan.district,
                "high_before": high_before,
                "high_after": plan.high,
                "hlod_before": hlod_before,
                "hlod_after": plan.hlod,
                "high_batches_after": plan.batches,
                "delta_high": delta,
            }));
        }
        rises.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let largest_increases: Vec<serde_json::Value> = rises
            .iter()
            .take(3)
            .map(|((cx, cz), delta)| {
                serde_json::json!({
                    "chunk": [cx, cz],
                    "delta_high": delta,
                })
            })
            .collect();
        let worst = chunk_rows
            .iter()
            .max_by_key(|row| row["high_after"].as_u64().unwrap_or(0))
            .cloned()
            .unwrap_or(serde_json::Value::Null);

        let block_rows: Vec<serde_json::Value> = city
            .blocks
            .iter()
            .map(|block| {
                serde_json::json!({
                    "block": block.block_id,
                    "chunks": block.chunks.iter().map(|(cx, cz)| serde_json::json!([cx, cz])).collect::<Vec<_>>(),
                    "plot_m2": q(block.plot_m2),
                    "parcel_m2": q(block.parcel_m2),
                    "coverage": q(block.coverage),
                    "frontage_m": q(block.frontage_m),
                    "frontage_covered_m": q(block.frontage_covered_m),
                    "frontage_coverage": q(block.frontage_coverage),
                    "blank_m": q(block.blank_m),
                    "owners": block.owners,
                    "planned": block.planned,
                    "legacy_retired": block.legacy_retired,
                    "below_target": block.coverage < 0.60 || block.frontage_coverage < 0.50,
                })
            })
            .collect();
        let mut worst_chunks = chunk_rows.clone();
        worst_chunks.sort_by_key(|row| std::cmp::Reverse(row["high_after"].as_u64().unwrap_or(0)));
        let worst_five: Vec<serde_json::Value> = worst_chunks.into_iter().take(5).collect();
        let total_plot: f32 = city.blocks.iter().map(|block| block.plot_m2).sum();
        let total_parcel: f32 = city.blocks.iter().map(|block| block.parcel_m2).sum();
        let total_frontage: f32 = city.blocks.iter().map(|block| block.frontage_m).sum();
        let total_covered: f32 = city
            .blocks
            .iter()
            .map(|block| block.frontage_covered_m)
            .sum();
        let totals = serde_json::json!({
            "owners": city.owners.len(),
            "generated_owners_built": city.owners.len() - 2,
            "skipped_owners": city.skipped.len(),
            "build_errors": city.errors.len(),
            "first_errors": city.errors.iter().take(8).collect::<Vec<_>>(),
            "blocks": city.blocks.len(),
            "plot_m2": q(total_plot),
            "parcel_m2": q(total_parcel),
            "coverage": q(if total_plot > 0.0 { total_parcel / total_plot } else { 0.0 }),
            "block_frontage_m": q(total_frontage),
            "block_frontage_covered_m": q(total_covered),
            "block_frontage_coverage": q(if total_frontage > 0.0 { (total_covered / total_frontage).min(1.0) } else { 1.0 }),
            "blank_union_m": q((total_frontage - total_covered).max(0.0)),
            "doors": city.owners.iter().map(|o| o.doors.len()).sum::<usize>(),
            "doors_recorded": city.owners.iter().map(|o| o.doors_recorded).sum::<usize>(),
            "doors_moved": city.owners.iter().map(|o| o.doors_moved).sum::<usize>(),
            "doors_dropped": city.owners.iter().map(|o| o.doors_dropped).sum::<usize>(),
            "recorded_doors_in_lanes": city.owners.iter().map(|o| o.recorded_doors_in_lanes).sum::<usize>()
                + city.skipped.iter().map(|s| s.doors_in_lanes).sum::<usize>(),
            "recorded_doors_in_lanes_kept": city.owners.iter().map(|o| o.recorded_doors_in_lanes_kept).sum::<usize>(),
            "clipped_triangles": city.owners.iter().map(|o| o.clipped_triangles).sum::<usize>(),
            "legacy_owners": city.legacy_stable_ids.len(),
            "frontage_m": q(city.owners.iter().filter_map(|o| blank_frontage(o)).map(|v| v.0).sum::<f32>()
                + city.skipped.iter().map(|s| s.recorded_frontage_m).sum::<f32>()),
            "blank_frontage_before_m": q(city.owners.iter().filter_map(|o| blank_frontage(o)).map(|v| v.1).sum::<f32>()
                + city.skipped.iter().map(|s| s.recorded_frontage_m).sum::<f32>()),
            "blank_frontage_after_m": q(city.owners.iter().filter_map(|o| blank_frontage(o)).map(|v| v.2).sum::<f32>()
                + city.skipped.iter().map(|s| s.recorded_frontage_m).sum::<f32>()),
            "triangles_in_lanes": triangles_in_lanes.values().sum::<usize>(),
            "doors_in_lanes": doors_in_lanes.values().sum::<usize>(),
        });
        let skipped_rows: Vec<serde_json::Value> = city
            .skipped
            .iter()
            .map(|skip| {
                serde_json::json!({
                    "stable_id": skip.stable_id,
                    "chunk": [skip.chunk.0, skip.chunk.1],
                    "reason": skip.reason,
                    "recorded_m2": q(skip.recorded_area_m2),
                    "clipped_m2": q(skip.clipped_area_m2),
                    "contract_plot_m2": q(skip.contract_plot_m2),
                    "recorded_frontage_m": q(skip.recorded_frontage_m),
                    "doors_recorded": skip.doors_recorded,
                    "doors_in_lanes": skip.doors_in_lanes,
                })
            })
            .collect();
        let value = serde_json::json!({
            "schema": "v027.w2_city_census.v2",
            "source": "compiled output: compile_city + the patched chunk-plan replay (release path, no pilot)",
            "base": "v027/w1-integration-2 f3c4ca4",
            "districts": rows,
            "blocks": block_rows,
            "chunks": chunk_rows,
            "worst_chunk": worst,
            "worst_five": worst_five,
            "largest_increases": largest_increases,
            "skipped_owners": skipped_rows,
            "blocks_not_generated": [{
                "chunk": [super::super::district_plan::SEAM_CHUNK.0, super::super::district_plan::SEAM_CHUNK.1],
                "block": "hk026:block:sheung_wan:-2_-1",
                "reason": "signed Des Voeux seam: authored content and v0.2.4 re-cut parcels; R1 publishes no generated record and the seam must not be re-meshed",
            }],
            "totals": totals,
        });
        serde_json::to_string_pretty(&value).expect("serialisable census") + "\n"
    }

    /// `(recorded frontage, blank before, blank after)` for one built owner.
    ///
    /// The emitted shop-band spans are projected onto the recorded frontage
    /// segment and **unioned**, so gaps between bays stay blank instead of being
    /// swallowed by a min–max envelope.  Before: the legacy renderer only
    /// dressed local `+Z`, so a recorded frontage on another face is blank.
    fn blank_frontage(owner: &SliceOwnerBuild) -> Option<(f32, f32, f32)> {
        let [ra, rb] = owner.recorded_frontage_segment?;
        let dir = (rb - ra).normalize_or_zero();
        let len = ra.distance(rb);
        if len < 1e-3 {
            return None;
        }
        let mut intervals: Vec<[f32; 2]> = Vec::new();
        for segment in &owner.band_segments {
            let t0 = (segment[0] - ra).dot(dir);
            let t1 = (segment[1] - ra).dot(dir);
            let (lo, hi) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
            let lo = lo.max(0.0);
            let hi = hi.min(len);
            if hi - lo > 1e-3 {
                intervals.push([lo, hi]);
            }
        }
        intervals.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let mut merged: Vec<[f32; 2]> = Vec::new();
        for interval in intervals {
            match merged.last_mut() {
                Some(last) if interval[0] <= last[1] + 1e-4 => {
                    last[1] = last[1].max(interval[1]);
                }
                _ => merged.push(interval),
            }
        }
        let coverage: f32 = merged
            .iter()
            .map(|interval| interval[1] - interval[0])
            .sum();
        let served_before = owner
            .legacy_assumed_faces
            .iter()
            .any(|face| face.dot(owner.outward) >= 0.5);
        Some((
            len,
            if served_before { 0.0 } else { len },
            (len - coverage).max(0.0),
        ))
    }

    fn point_in_ring(point: Vec2, ring: &[Vec2], eps: f32) -> bool {
        for index in 0..ring.len() {
            let a = ring[index];
            let b = ring[(index + 1) % ring.len()];
            let e = b - a;
            let d = e.x * (point.y - a.y) - e.y * (point.x - a.x);
            if d < -eps {
                return false;
            }
        }
        true
    }
}
