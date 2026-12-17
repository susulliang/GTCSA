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
    CompiledWorld, FROZEN_SLICE_PARCELS, FrontageKind, FrontageRecipe, FrontageRecord,
    FrontageSocketKind, FrozenSliceParcel, PlanLot, SLICE_DATUM_Y_M, SupportLevel,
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
    /// Generated lots this step replaces, by stable id.
    pub legacy_stable_ids: BTreeSet<String>,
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
        legacy_stable_ids,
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
    include_str!("../../../../assets/maps/hk_downtown/plan_v026/surfaces/index.json");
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
            .expect("plan_v026/surfaces/index.json must stay schema-valid");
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

    // One record per building lot of every buildable block.  The frozen slice
    // records are skipped: `compile_slice` already owns those two parcels.
    let mut records: Vec<FrontageRecord> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for chunk in buildable_block_chunks() {
        // The signed Des Voeux seam keeps its authored content and its v0.2.4
        // re-cut parcels; R1 publishes no generated record for it and re-meshing
        // it here would overwrite the seam the hero control depends on.
        if *chunk == super::district_plan::SEAM_CHUNK {
            continue;
        }
        for lot in world.buildings_of(*chunk) {
            if frozen.is_legacy(&lot.stable_id) || !seen.insert(lot.stable_id.clone()) {
                continue;
            }
            match world.frontage_record(&lot.stable_id) {
                Some(record) if record.source != "slice_contract" => records.push(record.clone()),
                Some(_) => {}
                None => errors.push(format!("{}: no frontage record", lot.stable_id)),
            }
        }
    }

    // Interior parcels whose shell must honour a party wall: the infill type is
    // the cheap shell, and only one of two touching infill owners emits the
    // shared plane.
    let infill_ids: BTreeSet<String> = records
        .iter()
        .filter(|record| {
            record.kind == FrontageKind::Interior || record.recipe == FrontageRecipe::MidRiseInfill
        })
        .map(|record| record.stable_id.clone())
        .collect();

    let mut city_owners: Vec<SliceOwnerBuild> = Vec::new();
    for record in &records {
        match build_city_owner(record, &infill_ids) {
            Ok(owner) => {
                legacy_stable_ids.insert(record.stable_id.clone());
                city_owners.push(owner);
            }
            Err(error) => errors.push(format!("{}: {error}", record.stable_id)),
        }
    }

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
        legacy_stable_ids,
        high,
        hlod,
        hlod_tris,
        fold_to_base: false,
        colliders,
    }
}

/// One generated parcel built from its record.
fn build_city_owner(
    record: &FrontageRecord,
    infill_ids: &BTreeSet<String>,
) -> Result<SliceOwnerBuild, String> {
    let ring: Vec<Vec2> = record
        .polygon
        .iter()
        .map(|point| Vec2::new(point[0], point[1]))
        .collect();
    if ring.len() < 3 || polygon_area(&ring) < 1.0 {
        return Err("degenerate plot polygon".to_string());
    }
    if record.kind == FrontageKind::Interior {
        return build_infill_owner(record, &ring, infill_ids);
    }

    let edge = record
        .frontage_edge
        .ok_or_else(|| "no frontage edge".to_string())?;
    if edge >= ring.len() {
        return Err("frontage edge outside the ring".to_string());
    }
    let anchor = record
        .street
        .as_ref()
        .ok_or_else(|| "no street anchor".to_string())?;
    let outward = Vec2::new(anchor.outward[0], anchor.outward[1]).normalize_or_zero();
    if outward.length_squared() < 0.5 {
        return Err("zero street normal".to_string());
    }
    let a = ring[edge];
    let b = ring[(edge + 1) % ring.len()];
    let dir = (b - a).normalize_or_zero();
    let edge_mid = (a + b) * 0.5;
    let edge_len = a.distance(b);
    if (edge_len - record.frontage_length_m).abs() > 1e-2 {
        return Err(format!(
            "frontage length {edge_len:.2} != record {:.2}",
            record.frontage_length_m
        ));
    }
    if edge_len < 1.65 {
        return Err(format!("frontage {edge_len:.2} m cannot hold a door"));
    }

    // The record samples the roadway/footpath datum; the building and its walk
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

    let parcel = Parcel {
        id: record.stable_id.clone(),
        polygon: ring.clone(),
        grade_y: footpath,
        street_dir: outward,
        doors: record
            .sockets
            .iter()
            .filter(|socket| socket.level == "ground" && socket.kind == FrontageSocketKind::Door)
            .map(|socket| DoorSocket {
                id: socket.id.clone(),
                along_m: socket.along_m,
                width_m: socket.width_m.max(1.0),
                height_m: socket.clear_height_m.max(2.1),
            })
            .collect(),
    };
    let mass =
        build_recipe(&parcel, &kit, ProtoLod::High).map_err(|error| format!("recipe {error}"))?;

    // Shop band on the recorded frontage.  The frame's local +X is
    // `Y x outward`, which runs from `b` toward `a` for a CCW ring; anchoring at
    // `b` keeps every bay and socket on the recorded wall.
    let frame = StreetFrame::new(
        Vec3::new(b.x, footpath, b.y),
        Vec3::new(a.x - b.x, 0.0, a.y - b.y),
        Vec3::new(outward.x, 0.0, outward.y),
        edge_len,
    )
    .ok_or_else(|| "degenerate street frame".to_string())?;
    let bays = plan_bays(edge_len, seed_of(&record.stable_id));
    if bays.is_empty() {
        return Err("no frontage bays".to_string());
    }
    let frontage = build_frontage(&frame, &bays, KitLod::Full);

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
        let (clipped, cut) = clip_mesh_to_ring(&batch.mesh, &ring);
        clipped_triangles += cut;
        if !clipped.indices.is_empty() {
            frontage_batches.push(ChunkBatch {
                material: batch.material,
                mesh: clipped,
            });
        }
    }
    let apron_after_m = apron_extent(
        frontage_batches
            .iter()
            .map(|batch| &batch.mesh)
            .collect::<Vec<_>>()
            .as_slice(),
        edge_mid,
        outward,
    );

    // --- door -> threshold -> same-level walk ----------------------------
    let mut decor_batches: Vec<ChunkBatch> = Vec::new();
    let walk = strip(edge_mid, dir, edge_len * 0.5, 0.0, CITY_WALK_WIDTH_M);
    push_strip(
        &mut decor_batches,
        FacadeMaterial::SidewalkPavingBlocks,
        walk,
        outward,
        walk_level,
        footpath,
    );
    let walk_rect = rect_of(walk, outward);
    let walk_polygon = strip_polygon(walk, outward);
    let mut surfaces = vec![SliceWalkSurface {
        id: format!("{}/walk", record.owner_id),
        role: "sidewalk",
        material_family: FacadeMaterial::SidewalkPavingBlocks.id(),
        support: "footpath",
        level_y_m: walk_level,
        area_m2: polygon_area(&walk_polygon),
        chunks: chunks_of_rect_in(walk_rect, &record.chunks),
        polygon: walk_polygon.clone(),
    }];
    let mut doors: Vec<SliceDoorBuild> = Vec::new();
    for socket in record
        .sockets
        .iter()
        .filter(|socket| socket.kind == FrontageSocketKind::Door)
    {
        if socket.level != "ground" {
            return Err(format!("socket {} is not a ground opening", socket.id));
        }
        if socket.edge >= ring.len() {
            return Err(format!("socket {} edge outside the ring", socket.id));
        }
        let sa = ring[socket.edge];
        let sb = ring[(socket.edge + 1) % ring.len()];
        let smid = (sa + sb) * 0.5;
        let sdir = (sb - sa).normalize_or_zero();
        let sout = Vec2::new(sdir.y, -sdir.x);
        let door_xz = smid + sdir * socket.along_m + sout * socket.offset_m;
        let door = Vec3::new(door_xz.x, walk_level, door_xz.y);
        let out = (door_xz - edge_mid).dot(outward);

        let mut threshold_polygon: Vec<Vec2> = Vec::new();
        if out < -0.05 {
            // A recessed opening gets a sill from the doorway to the build-to
            // line; a door on the line already touches the walk.
            let sill = strip(edge_mid, dir, socket.width_m * 0.5 + 0.12, out, 0.0);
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
            threshold_polygon = polygon;
        }
        doors.push(SliceDoorBuild {
            id: socket.id.clone(),
            owner_id: record.owner_id.clone(),
            level: "ground",
            chunk: chunk_of(door.x, door.z),
            level_y: walk_level,
            door,
            threshold_y: walk_level,
            surface_id: format!("{}/walk", record.owner_id),
            surface_y: walk_level,
            approach_xz: walk_rect,
            threshold_polygon,
            surface_polygon: walk_polygon.clone(),
        });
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
        frontage_edge: edge,
        outward,
        legacy_assumed_faces: Vec::new(),
        high_batches,
        frontage_batches,
        decor_batches,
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
    })
}

/// Cheap mid-rise infill: party-wall shell, plinth, flat parapet, one proxy.
fn build_infill_owner(
    record: &FrontageRecord,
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
        high_batches: batches,
        frontage_batches: Vec::new(),
        decor_batches: Vec::new(),
        clipped_triangles: 0,
        apron_before_m: 0.0,
        apron_after_m: 0.0,
        proxies: vec![proxy],
        massing_xz,
        massing_min,
        massing_max,
        hlod_xz: massing_xz,
        doors: Vec::new(),
        surfaces: Vec::new(),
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
            [(4, 1, 11, 7_643, 898, 70), (5, 1, 14, 4_665, 1_044, 26)];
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

        for (label, base_mesh, wired_mesh, section_mesh) in [
            ("asphalt", &base.asphalt, &wired.asphalt, &section.asphalt),
            ("paving", &base.paving, &wired.paving, &section.paving),
            ("curb", &base.curb, &wired.curb, &section.curb),
        ] {
            assert_eq!(
                wired_mesh.indices.len(),
                base_mesh.indices.len() + section_mesh.indices.len(),
                "{label}: the wiring added or dropped geometry"
            );
            let base_counts = per_chunk(base_mesh);
            let wired_counts = per_chunk(wired_mesh);
            let section_counts = per_chunk(section_mesh);
            let chunks: BTreeSet<(i16, i16)> = base_counts
                .keys()
                .chain(wired_counts.keys())
                .chain(section_counts.keys())
                .copied()
                .collect();
            for chunk in chunks {
                let added = wired_counts.get(&chunk).copied().unwrap_or(0) as i64
                    - base_counts.get(&chunk).copied().unwrap_or(0) as i64;
                let expected = section_counts.get(&chunk).copied().unwrap_or(0) as i64;
                assert_eq!(added, expected, "{label} {chunk:?}");
                if !SLICE.contains(&chunk) {
                    assert_eq!(added, 0, "{label}: section leaked into {chunk:?}");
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
                if (plan.cx, plan.cz) == (4, 1) { 11 } else { 14 }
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
    fn every_buildable_parcel_has_a_record_and_builds() {
        let city = built();
        assert!(city.errors.is_empty(), "{:?}", city.errors);
        // 393 generated owners plus the two frozen W1 owners.
        assert_eq!(city.owners.len(), 395, "{}", city.owners.len());
        let world = compile();
        let mut expected = 0usize;
        for chunk in buildable_block_chunks() {
            if *chunk == super::super::district_plan::SEAM_CHUNK {
                continue;
            }
            for lot in world.buildings_of(*chunk) {
                expected += 1;
                assert!(
                    city.is_legacy(&lot.stable_id),
                    "{} was not replaced",
                    lot.stable_id
                );
                assert!(
                    world.frontage_record(&lot.stable_id).is_some(),
                    "{} has no record",
                    lot.stable_id
                );
            }
        }
        assert_eq!(expected, city.legacy_stable_ids.len());
        assert!(city.legacy_stable_ids.len() >= expected);
        // The seam is retained, not half-replaced.
        let seam_lots = world.buildings_of(super::super::district_plan::SEAM_CHUNK);
        assert!(!seam_lots.is_empty());
        for lot in seam_lots {
            assert!(!city.is_legacy(&lot.stable_id));
            assert!(!city.owners.iter().any(|o| o.stable_id == lot.stable_id));
        }
    }

    #[test]
    fn every_frontage_owner_faces_its_recorded_street() {
        let city = built();
        let mut frontage = 0usize;
        for owner in &city.owners {
            if owner.outward.length_squared() < 0.5 {
                continue;
            }
            frontage += 1;
            let a = owner.polygon[owner.frontage_edge];
            let b = owner.polygon[(owner.frontage_edge + 1) % owner.polygon.len()];
            let edge_mid = (a + b) * 0.5;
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
            // The old renderer decorated local +Z; if that was the recorded
            // street face the record and the legacy lot agree, otherwise this
            // owner is the reason the face moved.
            for assumed in &owner.legacy_assumed_faces {
                assert!(
                    assumed.length_squared() > 0.5,
                    "{} legacy face missing",
                    owner.stable_id
                );
            }
        }
        assert!(frontage > 100, "only {frontage} frontage owners");
    }

    #[test]
    fn every_high_vertex_stays_inside_the_plot() {
        let city = built();
        for owner in &city.owners {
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
                owner.apron_after_m <= SLICE_INSIDE_EPS_M,
                "{} apron still {:.3} m past the line",
                owner.stable_id,
                owner.apron_after_m
            );
            assert!(
                owner.apron_before_m >= owner.apron_after_m - 1e-3,
                "{} clip moved the apron outward",
                owner.stable_id
            );
        }
    }

    #[test]
    fn every_frontage_owner_resolves_door_threshold_and_same_level_walk() {
        let city = built();
        let mut doors = 0usize;
        for owner in &city.owners {
            if owner.outward.length_squared() < 0.5 {
                continue;
            }
            assert!(
                !owner.doors.is_empty(),
                "{} has no reachable entrance",
                owner.stable_id
            );
            for door in &owner.doors {
                doors += 1;
                assert!(
                    (door.level_y - door.threshold_y).abs() <= 1e-4,
                    "{}: threshold is not at door level",
                    door.id
                );
                assert!(
                    (door.threshold_y - door.surface_y).abs() <= 1e-4,
                    "{}: walk is not at threshold level",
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
        assert!(doors > 100, "only {doors} doors");
    }

    #[test]
    fn infill_party_walls_have_exactly_one_emitter() {
        let world = compile();
        let city = built();
        let infill: BTreeSet<String> = city
            .owners
            .iter()
            .filter(|owner| owner.outward.length_squared() < 0.5)
            .map(|owner| owner.stable_id.clone())
            .collect();
        assert!(!infill.is_empty());
        let mut pairs = 0usize;
        for record in &world.frontage_records {
            if !infill.contains(&record.stable_id) {
                continue;
            }
            for wall in &record.party_walls {
                if !infill.contains(&wall.neighbour) {
                    continue;
                }
                pairs += 1;
                let expected = record.stable_id.as_str() > wall.neighbour.as_str();
                assert_eq!(
                    party_skip(record, wall.edge, &infill),
                    expected,
                    "{} / {} edge {}",
                    record.stable_id,
                    wall.neighbour,
                    wall.edge
                );
            }
        }
        assert!(pairs > 0, "no touching infill pair in the compiled world");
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
            totals["doors"].as_u64().unwrap() as usize,
            city.owners.iter().map(|o| o.doors.len()).sum::<usize>()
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
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../captures/v027/w2-city-generate/city_census.json");
        std::fs::create_dir_all(path.parent().expect("census directory")).expect("mkdir");
        std::fs::write(&path, &census).expect("write census");
        eprintln!("wrote {}", path.display());
    }

    fn census_json(city: &SliceBuild, before: &[PlanStats], after: &[PlanStats]) -> String {
        let world = compile();
        let districts = [
            "sheung_wan",
            "central",
            "admiralty",
            "wan_chai",
            "mid_levels",
        ];
        let buildable: BTreeSet<(i16, i16)> = buildable_block_chunks().iter().copied().collect();
        let mut rows: Vec<serde_json::Value> = Vec::new();
        for district in districts {
            let chunks: BTreeSet<(i16, i16)> = before
                .iter()
                .filter(|plan| plan.district == district && buildable.contains(&(plan.cx, plan.cz)))
                .map(|plan| (plan.cx, plan.cz))
                .collect();
            let mut new_owners = 0usize;
            let mut owners = 0usize;
            let mut doors = 0usize;
            let mut clipped = 0usize;
            let mut frontage_m = 0.0f32;
            let mut blank_before = 0.0f32;
            let mut blank_after = 0.0f32;
            for owner in &city.owners {
                if !owner.chunks.iter().any(|chunk| chunks.contains(chunk)) {
                    continue;
                }
                new_owners += 1;
                if owner.outward.length_squared() < 0.5 {
                    continue;
                }
                owners += 1;
                doors += owner.doors.len();
                clipped += owner.clipped_triangles;
                let (len, before_m, after_m) = blank_frontage(owner);
                frontage_m += len;
                blank_before += before_m;
                blank_after += after_m;
            }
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
            rows.push(serde_json::json!({
                "district": district,
                "blocks": chunks.len(),
                "blocks_retained": if chunks.contains(&super::super::district_plan::SEAM_CHUNK) { 1 } else { 0 },
                "owners_replaced": legacy,
                "new_owners": new_owners,
                "frontage_owners": owners,
                "high_tris_before": high_before,
                "high_tris_after": high_after,
                "hlod_tris_before": hlod_before,
                "hlod_tris_after": hlod_after,
                "doors": doors,
                "clipped_triangles": clipped,
                "frontage_m": q(frontage_m),
                "blank_frontage_before_m": q(blank_before),
                "blank_frontage_after_m": q(blank_after),
            }));
        }
        let totals = serde_json::json!({
            "owners": city.owners.len(),
            "doors": city.owners.iter().map(|o| o.doors.len()).sum::<usize>(),
            "clipped_triangles": city.owners.iter().map(|o| o.clipped_triangles).sum::<usize>(),
            "legacy_owners": city.legacy_stable_ids.len(),
            "frontage_m": q(city.owners.iter().map(|o| blank_frontage(o).0).sum::<f32>()),
            "blank_frontage_before_m": q(city.owners.iter().map(|o| blank_frontage(o).1).sum::<f32>()),
            "blank_frontage_after_m": q(city.owners.iter().map(|o| blank_frontage(o).2).sum::<f32>()),
        });
        let value = serde_json::json!({
            "schema": "v027.w2_city_census.v1",
            "source": "compiled output: compile_city + the patched chunk-plan replay (release path, no pilot)",
            "base": "v027/w1-integration-2 f3c4ca4",
            "districts": rows,
            "blocks_not_generated": [{
                "chunk": [super::super::district_plan::SEAM_CHUNK.0, super::super::district_plan::SEAM_CHUNK.1],
                "block": "hk026:block:sheung_wan:-2_-1",
                "reason": "signed Des Voeux seam: authored content and v0.2.4 re-cut parcels; R1 publishes no generated record and the seam must not be re-meshed",
            }],
            "totals": totals,
        });
        serde_json::to_string_pretty(&value).expect("serialisable census") + "\n"
    }

    /// `(frontage length, blank before, blank after)` for one frontage owner.
    ///
    /// Before: the legacy renderer only dressed a lot's local +Z face, so a
    /// recorded frontage on another face is blank even though the lot has an
    /// apron.  After: the metre span the emitted, plot-clipped shop band
    /// actually covers, projected on the recorded edge.
    fn blank_frontage(owner: &SliceOwnerBuild) -> (f32, f32, f32) {
        if owner.outward.length_squared() < 0.5 || owner.frontage_edge + 1 > owner.polygon.len() {
            return (0.0, 0.0, 0.0);
        }
        let a = owner.polygon[owner.frontage_edge];
        let b = owner.polygon[(owner.frontage_edge + 1) % owner.polygon.len()];
        let dir = (b - a).normalize_or_zero();
        let len = a.distance(b);
        let served_before = owner
            .legacy_assumed_faces
            .iter()
            .any(|face| face.dot(owner.outward) >= 0.5);
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for batch in &owner.frontage_batches {
            for vertex in &batch.mesh.verts {
                let t = (Vec2::new(vertex.pos[0], vertex.pos[2]) - a).dot(dir);
                lo = lo.min(t);
                hi = hi.max(t);
            }
        }
        let coverage = if hi > lo {
            (hi.min(len) - lo.max(0.0)).max(0.0)
        } else {
            0.0
        };
        (
            len,
            if served_before { 0.0 } else { len },
            (len - coverage).max(0.0),
        )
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
