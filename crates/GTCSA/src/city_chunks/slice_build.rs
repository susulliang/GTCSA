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

use engine_render::{CpuMesh, Vertex};
use glam::{Quat, Vec2, Vec3};

use super::ExpansionCollider;
use super::ExpansionColliderKind;
use super::archetypes::{
    ChunkBatch, ChunkMesh, FacadeMaterial, HLOD_MAX_TRIS, MeshBuilder, UvMode, push_box,
};
use super::district_plan::{
    CompiledWorld, FROZEN_SLICE_PARCELS, FrontageRecipe, FrontageRecord, FrozenSliceParcel,
    PlanLot, SLICE_DATUM_Y_M, SupportLevel,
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
        let base_count = mesh.high_batches.len();
        if let Some(batches) = self.high.get(&chunk) {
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
                if mesh.high_batches.len() < base_count.max(1) {
                    mesh.high_batches.push(ChunkBatch {
                        material: batch.material,
                        mesh: translated,
                    });
                } else {
                    // O1 may not raise this chunk's submission count, so a
                    // material the chunk does not already draw is folded into
                    // the closest family it does draw.
                    let slot = closest_material(batch.material, &mesh.high_batches);
                    append_mesh(&mut mesh.high_batches[slot].mesh, &translated);
                }
            }
            mesh.high_batches
                .sort_by_key(|batch| batch.material.index());
            mesh.high_batches.retain(|batch| !batch.mesh.indices.is_empty());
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
                    colliders.push(ExpansionCollider {
                        center: proxy.center,
                        half: Vec3::new(
                            (proxy.half.x * cos.abs() + proxy.half.z * sin.abs()).max(0.25),
                            proxy.half.y.max(0.5),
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
    let walk = strip(
        edge_mid,
        dir,
        edge_len * 0.5,
        0.0,
        SLICE_SIDEWALK_WIDTH_M,
    );
    push_strip(
        &mut decor_batches,
        FacadeMaterial::SidewalkPavingBlocks,
        walk,
        outward,
        SLICE_DATUM_Y_M,
        0.0,
    );
    let walk_rect = rect_of(walk, outward);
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

        let (threshold_y, surface_id, approach_xz) = if socket.level == "ground" {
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
            }
            (
                SLICE_DATUM_Y_M,
                socket
                    .approach_surface_id
                    .clone()
                    .unwrap_or_else(|| format!("{}/walk", record.owner_id)),
                approach,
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
            (
                SLICE_UPPER_LEVEL_Y_M,
                socket
                    .approach_surface_id
                    .clone()
                    .unwrap_or_else(|| format!("{}/terrace", record.owner_id)),
                rect_of(deck, outward),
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
    );
    boxes.push((
        FacadeMaterial::HkMosaicTileCream,
        band.into_cpu(),
        false,
    ));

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
fn aabb_box(
    centre: Vec2,
    half: Vec2,
    bottom: f32,
    top: f32,
    material: FacadeMaterial,
) -> CpuMesh {
    let mut builder = MeshBuilder::default();
    push_box(
        &mut builder,
        Vec3::new(centre.x, (top + bottom) * 0.5, centre.y),
        Vec3::new(half.x.max(0.5), ((top - bottom) * 0.5).max(0.5), half.y.max(0.5)),
        Quat::IDENTITY,
        UvMode::AtlasIsland(material.atlas_tile()),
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
// Tests: the O1 acceptance contract
// ---------------------------------------------------------------------------

/// FNV-1a fold over every generated chunk's published geometry, skipping the
/// chunks in `skip`.  This is the confinement guard: O1 may only move the two
/// frozen slice chunks, so the fold over all others must not change.
#[cfg(test)]
pub(crate) fn city_geometry_fingerprint(
    skip: &[(i16, i16)],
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
                for value in vertex.uv {
                    f32v(&mut hash, value);
                }
                for value in vertex.tangent {
                    f32v(&mut hash, value);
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
            for value in vertex.uv {
                f32v(&mut hash, value);
            }
            for value in vertex.tangent {
                f32v(&mut hash, value);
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
        FrontageSocketKind, NearHandoff, ChunkHandoff, check_chunk_handoff, check_near_handoff,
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
            assert_eq!(owner.doors.len(), 2, "{} lost a contract door", owner.stable_id);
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
                    let out = (Vec2::new(vertex.pos[0], vertex.pos[2]) - edge_mid).dot(owner.outward);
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
            let record = world()
                .frontage_record(fixture.parcel_id)
                .expect("record");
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
                let record = world()
                    .frontage_record(&owner.stable_id)
                    .expect("record");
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
        let expected_chunks: [(i16, i16, usize, usize, usize, usize); 2] = [
            (4, 1, 11, 7_655, 1_054, 70),
            (5, 1, 14, 4_665, 1_198, 26),
        ];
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
            assert_eq!(plan.lot_count, if (plan.cx, plan.cz) == (4, 1) { 11 } else { 14 });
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
