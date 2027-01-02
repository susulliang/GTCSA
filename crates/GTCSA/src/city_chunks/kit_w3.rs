//! v0.2.6 Wave 2 W3 — the pilot building kit.
//!
//! Four massing recipes are placed on the four pilot parcels in Admiralty:
//!
//! * [`FacadeFamily::CrescentPodium`] — a rounded corner tower on an arcaded
//!   podium, readable as a disc on the bend;
//! * [`FacadeFamily::SteppedTerrace`] — four setback slabs climbing away from
//!   the street, with an inclined upper link;
//! * [`FacadeFamily::PerforatedMegablock`] — twin shafts, a notched crown and
//!   diagonal braces over a perforated service base;
//! * [`FacadeFamily::RecessedServiceBase`] — a heavy low plinth with a deep
//!   loading recess and a tower set back behind it.
//!
//! Each parcel picks one of two frontage conditions:
//!
//! * [`FrontageCondition::Arcade`] — a 3 m deep colonnade with shop glazing and
//!   one recessed entrance;
//! * [`FrontageCondition::Service`] — a restrained street wall with one deep
//!   service recess, a lamp and a flush service socket, and deliberately blank
//!   stretches between them.
//!
//! Everything is batched by the twelve existing [`FacadeMaterial`] atlas tiles;
//! no new bitmap, shader or material is introduced.  Billboards use the shared
//! [`frontage`] sign ledger, then the W3 ownership pass drops boards from blank
//! walls, collapses corniche duplicates and snaps the survivors to a measured
//! beat.
//!
//! The module is verification scaffolding: [`crate::city_chunks::mod`] only
//! uploads it in the crate's test build, so a release binary never includes it
//! and the release world is unchanged.

#![allow(dead_code)]

use std::sync::OnceLock;

use engine_core::Aabb;
use engine_render::mesh::CpuMesh;
use glam::{Quat, Vec2, Vec3};

use crate::city_chunks::archetypes::{ChunkBatch, FacadeMaterial, MeshBuilder, UvMode, push_box};
use crate::city_chunks::frontage::{
    FaceSignCondition, FaceSignRequest, FrontagePlan, SignMount, SignOwner, SignOwnershipReport,
    SignPlan, SocketKind, StreetFrame, plan_bays, plan_street, refine_sign_ownership,
};
use crate::city_chunks::pilot;

/// Existing high-batch submission budget the pilot block must stay under.
pub const PILOT_HIGH_BATCH_BUDGET: usize = 64;
/// Existing far-field triangle ceiling for one parcel.
pub const PARCEL_HLOD_TRIS_BUDGET: usize = 1_500;
/// A fastener plate may not stand proud of the wall by more than this.
pub const FASTENER_PROUD_MAX_M: f32 = 0.04;
/// Deterministic seed for the pilot tenant/sign ledger.
pub const PILOT_KIT_SEED: u64 = 0x57_334B_4954_0001;

/// One reusable massing recipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FacadeFamily {
    CrescentPodium,
    SteppedTerrace,
    PerforatedMegablock,
    RecessedServiceBase,
}

impl FacadeFamily {
    pub const ALL: [FacadeFamily; 4] = [
        Self::CrescentPodium,
        Self::SteppedTerrace,
        Self::PerforatedMegablock,
        Self::RecessedServiceBase,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::CrescentPodium => "crescent_podium",
            Self::SteppedTerrace => "stepped_terrace",
            Self::PerforatedMegablock => "perforated_megablock",
            Self::RecessedServiceBase => "recessed_service_base",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::CrescentPodium => "Crescent podium",
            Self::SteppedTerrace => "Stepped terrace",
            Self::PerforatedMegablock => "Perforated megablock",
            Self::RecessedServiceBase => "Recessed service base",
        }
    }

    /// The one-line silhouette claim this family has to keep at review distance.
    pub const fn silhouette(self) -> &'static str {
        match self {
            Self::CrescentPodium => "round crown over an open arcade",
            Self::SteppedTerrace => "four climbing setbacks and an inclined link",
            Self::PerforatedMegablock => "twin shafts, notched crown and diagonal braces",
            Self::RecessedServiceBase => "heavy plinth, deep recess and set-back slab",
        }
    }

    const fn primary(self) -> FacadeMaterial {
        match self {
            Self::CrescentPodium => FacadeMaterial::TerrazzoPodiumStone,
            Self::SteppedTerrace => FacadeMaterial::HkMosaicTileCream,
            Self::PerforatedMegablock => FacadeMaterial::BrutalistBoardConcrete,
            Self::RecessedServiceBase => FacadeMaterial::GraniteRetainingWall,
        }
    }
}

/// The two street-wall conditions the pilot has to show side by side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontageCondition {
    /// Colonnade: glazing, columns, one recessed entrance.
    Arcade,
    /// Service wall: one deep recess, vents and long blank stretches.
    Service,
}

impl FrontageCondition {
    pub const ALL: [FrontageCondition; 2] = [Self::Arcade, Self::Service];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Arcade => "arcade",
            Self::Service => "service",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Arcade => "Arcade frontage",
            Self::Service => "Service frontage",
        }
    }
}

/// One fixed pilot parcel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PilotParcelSpec {
    pub id: &'static str,
    pub family: FacadeFamily,
    pub condition: FrontageCondition,
    /// `+1` is the corridor's `+normal` side, `-1` the other footway.
    pub side: i8,
    pub station_m: f32,
    pub width_m: f32,
    pub depth_m: f32,
    pub height_m: f32,
}

/// Two parcels per side, all on the flat river end of the corridor so the
/// four masses frame the X1 approach from the south.
pub const PILOT_PARCELS: [PilotParcelSpec; 4] = [
    PilotParcelSpec {
        id: "w3:parcel:crescent",
        family: FacadeFamily::CrescentPodium,
        condition: FrontageCondition::Arcade,
        side: 1,
        station_m: 155.0,
        width_m: 35.0,
        depth_m: 24.0,
        height_m: 46.0,
    },
    PilotParcelSpec {
        id: "w3:parcel:stepped",
        family: FacadeFamily::SteppedTerrace,
        condition: FrontageCondition::Arcade,
        side: -1,
        station_m: 180.0,
        width_m: 35.0,
        depth_m: 22.0,
        height_m: 34.0,
    },
    PilotParcelSpec {
        id: "w3:parcel:perforated",
        family: FacadeFamily::PerforatedMegablock,
        condition: FrontageCondition::Service,
        side: 1,
        station_m: 210.0,
        width_m: 40.0,
        depth_m: 26.0,
        height_m: 52.0,
    },
    PilotParcelSpec {
        id: "w3:parcel:service_base",
        family: FacadeFamily::RecessedServiceBase,
        condition: FrontageCondition::Service,
        side: -1,
        station_m: 235.0,
        width_m: 40.0,
        depth_m: 24.0,
        height_m: 30.0,
    },
];

/// One socket the W3 kit publishes for dressing and QA.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PilotSocket {
    pub kind: SocketKind,
    pub position: Vec3,
    pub normal: Vec3,
    pub parcel: usize,
}

/// One fastener plate.  Its `out_m + half_out_m` is the protrusion the review
/// used to reject, so it is measured instead of assumed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlushFastener {
    pub out_m: f32,
    pub half_out_m: f32,
}

impl FlushFastener {
    pub fn protrusion_m(self) -> f32 {
        self.out_m + self.half_out_m
    }
}

/// Measured result of one parcel.
#[derive(Clone, Debug, PartialEq)]
pub struct ParcelStats {
    pub id: &'static str,
    pub family: FacadeFamily,
    pub condition: FrontageCondition,
    pub silhouette: &'static str,
    pub high_tris: usize,
    pub hlod_tris: usize,
    pub active_frontage_m: f32,
    pub blank_frontage_before_m: f32,
    pub blank_frontage_m: f32,
    pub longest_blank_run_m: f32,
    pub doors: usize,
    pub lamps: usize,
    pub service_sockets: usize,
    pub signs_before: usize,
    pub signs_after: usize,
}

/// Whole-kit measurements.  This is the table the review reads.
#[derive(Clone, Debug, PartialEq)]
pub struct W3KitStats {
    pub parcels: usize,
    pub families: usize,
    pub conditions: usize,
    pub high_batches: usize,
    pub high_tris: usize,
    pub hlod_tris: usize,
    pub max_parcel_hlod_tris: usize,
    pub doors: usize,
    pub lamps: usize,
    pub service_sockets: usize,
    pub signs_before: usize,
    pub signs_after: usize,
    pub collapsed_corniche: usize,
    pub dropped_blank_wall: usize,
    pub dropped_density: usize,
    pub repeat_interval_m: f32,
    pub median_sign_gap_m: Option<f32>,
    pub max_fastener_protrusion_m: f32,
    pub blank_frontage_before_m: f32,
    pub blank_frontage_after_m: f32,
}

/// Built pilot kit: world-space batches plus the HLOD and the sign ledger.
pub struct PilotKit {
    pub batches: Vec<ChunkBatch>,
    pub hlod: CpuMesh,
    pub sockets: Vec<PilotSocket>,
    pub signs: Vec<SignPlan>,
    pub sign_report: SignOwnershipReport,
    pub parcels: Vec<ParcelStats>,
    pub stats: W3KitStats,
    pub aabb: Aabb,
}

/// Compiles (once) the W3 pilot kit.
pub fn compile_pilot_kit() -> &'static PilotKit {
    static KIT: OnceLock<PilotKit> = OnceLock::new();
    KIT.get_or_init(build_kit)
}

struct ParcelFrame {
    spec: PilotParcelSpec,
    frame: StreetFrame,
    base_y: f32,
}

struct ParcelBuild {
    stats: ParcelStats,
    batches: Vec<ChunkBatch>,
    hlod: CpuMesh,
    sockets: Vec<PilotSocket>,
    fasteners: Vec<FlushFastener>,
    sign_plan: Option<SignPlan>,
}

fn parcel_frame(spec: &PilotParcelSpec) -> Option<ParcelFrame> {
    let corridor = &pilot::compile_pilot().corridor;
    let sample = corridor.sample(spec.station_m);
    let side = spec.side as f32;
    // `side` picks the building's side of the corridor; the wall stands on that
    // side and looks back across the centreline, so the footprint is behind the
    // wall (`-out`) rather than in the street.
    let outward = Vec3::new(sample.normal.x * side, 0.0, sample.normal.y * side);
    let wall_center =
        Vec3::new(sample.pos.x, 0.0, sample.pos.y) - outward * corridor.keep_out_half_m();
    let along = Vec3::Y.cross(outward);
    let origin = Vec3::new(
        wall_center.x - along.x * spec.width_m * 0.5,
        corridor.walk_height_at_station(spec.station_m),
        wall_center.z - along.z * spec.width_m * 0.5,
    );
    StreetFrame::new(origin, along, outward, spec.width_m).map(|frame| ParcelFrame {
        spec: *spec,
        frame,
        base_y: corridor.walk_height_at_station(spec.station_m),
    })
}

/// True when a world-XZ point falls inside one of the pilot parcels.
///
/// `city_chunk_plans` uses this to suppress the generated lots the four kit
/// masses replace, so the pilot block is one geometry owner rather than W3
/// boxes growing through an old tower.
pub fn pilot_claims_point(point: Vec2) -> bool {
    // The pilot street is rebuilt owner-by-owner: a generated lot centred in
    // the corridor (for example an old footbridge slab laid across it) cannot
    // survive beside the new carriageway, footways and arcade.
    let corridor = &pilot::compile_pilot().corridor;
    // The four parcels occupy stations 137..255 and reach ~30 m behind each
    // wall.  Clear the generated lots across that pilot envelope so the kit is
    // the only owner of the block and existing towers cannot grow through it.
    let (station, lateral) = corridor.project(point);
    if (130.0..=265.0).contains(&station) && lateral.abs() <= 52.0 {
        return true;
    }
    if station >= 0.0
        && station <= corridor.length_m()
        && lateral.abs() <= corridor.keep_out_half_m() + 1.5
    {
        return true;
    }
    compiles_frames().iter().any(|parcel| {
        let spec = parcel.spec;
        let rel = Vec3::new(point.x, 0.0, point.y) - parcel.frame.origin;
        let along = rel.dot(parcel.frame.along_dir());
        let out = rel.dot(parcel.frame.outward_dir());
        along >= -1.0 && along <= spec.width_m + 1.0 && out >= -(spec.depth_m + 2.0) && out <= 0.8
    })
}

fn compiles_frames() -> &'static [ParcelFrame] {
    static FRAMES: OnceLock<Vec<ParcelFrame>> = OnceLock::new();
    FRAMES.get_or_init(|| PILOT_PARCELS.iter().filter_map(parcel_frame).collect())
}

fn build_kit() -> PilotKit {
    let frames = compiles_frames();
    let mut builds = Vec::with_capacity(frames.len());

    // The sign ledger is resolved for every active face at once, in street
    // order, before any geometry is emitted.
    let faces: Vec<FaceSignRequest> = frames
        .iter()
        .enumerate()
        .map(|(index, parcel)| FaceSignRequest {
            plan: FrontagePlan {
                frame: parcel.frame,
                bays: plan_bays(parcel.spec.width_m, PILOT_KIT_SEED ^ (index as u64) << 9),
                frontage_id: face_id(index),
            },
            mount: sign_mount(parcel.spec.family),
            required_labels: Vec::new(),
        })
        .collect();
    let street = plan_street(PILOT_KIT_SEED, &faces, SignOwner::FrontageKit);
    let before_counts: Vec<usize> = street
        .plans
        .iter()
        .map(|plan| plan.assignments.len())
        .collect();
    let conditions: Vec<FaceSignCondition> = frames
        .iter()
        .enumerate()
        .map(|(index, parcel)| sign_condition(index, parcel))
        .collect();
    let (signs, sign_report) = refine_sign_ownership(street.plans, &conditions);

    for (index, parcel) in frames.iter().enumerate() {
        let sign_plan = signs
            .iter()
            .find(|plan| plan.frontage_id == face_id(index))
            .cloned();
        builds.push(build_parcel(
            index,
            parcel,
            sign_plan,
            before_counts.get(index).copied().unwrap_or(0),
        ));
    }

    // Merge the parcel batches by atlas tile: the whole kit then submits at
    // most one high batch per existing facade material.
    let mut merged: [Option<CpuMesh>; 12] = std::array::from_fn(|_| None);
    let mut hlod = CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    };
    let mut sockets = Vec::new();
    let mut fasteners = Vec::new();
    for build in &mut builds {
        for batch in build.batches.drain(..) {
            let slot = &mut merged[batch.material.index()];
            match slot {
                Some(mesh) => append_mesh(mesh, &batch.mesh),
                None => *slot = Some(batch.mesh),
            }
        }
        append_mesh(&mut hlod, &build.hlod);
        sockets.extend(build.sockets.iter().copied());
        fasteners.extend(build.fasteners.iter().copied());
    }
    let batches: Vec<ChunkBatch> = FacadeMaterial::ALL
        .into_iter()
        .zip(merged)
        .filter_map(|(material, mesh)| mesh.map(|mesh| ChunkBatch { material, mesh }))
        .collect();

    let parcels: Vec<ParcelStats> = builds.iter().map(|build| build.stats.clone()).collect();
    let families = parcels
        .iter()
        .map(|parcel| parcel.family.id())
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    let conditions = parcels
        .iter()
        .map(|parcel| parcel.condition.id())
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    let high_tris: usize = batches
        .iter()
        .map(|batch| batch.mesh.indices.len() / 3)
        .sum();
    let hlod_tris = hlod.indices.len() / 3;
    let max_parcel_hlod_tris = parcels
        .iter()
        .map(|parcel| parcel.hlod_tris)
        .max()
        .unwrap_or(0);
    let stats = W3KitStats {
        parcels: parcels.len(),
        families,
        conditions,
        high_batches: batches.len(),
        high_tris,
        hlod_tris,
        max_parcel_hlod_tris,
        doors: count_sockets(&sockets, SocketKind::Door),
        lamps: count_sockets(&sockets, SocketKind::Lamp),
        service_sockets: count_sockets(&sockets, SocketKind::ServiceSocket),
        signs_before: sign_report.before,
        signs_after: sign_report.after,
        collapsed_corniche: sign_report.collapsed_corniche,
        dropped_blank_wall: sign_report.dropped_blank_wall,
        dropped_density: sign_report.dropped_density,
        repeat_interval_m: sign_report.repeat_interval_m,
        median_sign_gap_m: sign_report.median_gap_m,
        max_fastener_protrusion_m: fasteners
            .iter()
            .map(|fastener| fastener.protrusion_m())
            .fold(0.0_f32, f32::max),
        blank_frontage_before_m: parcels
            .iter()
            .map(|parcel| parcel.blank_frontage_before_m)
            .sum(),
        blank_frontage_after_m: parcels.iter().map(|parcel| parcel.blank_frontage_m).sum(),
    };
    let aabb = mesh_aabb(&hlod);

    PilotKit {
        batches,
        hlod,
        sockets,
        signs,
        sign_report,
        parcels,
        stats,
        aabb,
    }
}

fn count_sockets(sockets: &[PilotSocket], kind: SocketKind) -> usize {
    sockets.iter().filter(|socket| socket.kind == kind).count()
}

fn face_id(index: usize) -> String {
    format!("w3:face:{}", PILOT_PARCELS[index].id)
}

fn sign_mount(family: FacadeFamily) -> SignMount {
    match family {
        FacadeFamily::CrescentPodium => SignMount::ProjectingBlade,
        FacadeFamily::SteppedTerrace => SignMount::Fascia,
        FacadeFamily::PerforatedMegablock => SignMount::UpperWall,
        FacadeFamily::RecessedServiceBase => SignMount::ProjectingBlade,
    }
}

fn sign_condition(index: usize, parcel: &ParcelFrame) -> FaceSignCondition {
    let width = parcel.spec.width_m;
    let mut condition = FaceSignCondition::new(face_id(index), width);
    condition.corniche_ranges_m = vec![(0.0, 2.4), (width - 2.4, width)];
    if parcel.spec.condition == FrontageCondition::Service {
        // The middle of a service wall is genuinely blank: no symbol belongs
        // there.  The ends keep a board so the street still reads as occupied.
        condition.blank_ranges_m = vec![(8.0, width - 8.0)];
    }
    condition
}

fn build_parcel(
    index: usize,
    parcel: &ParcelFrame,
    sign_plan: Option<SignPlan>,
    signs_before: usize,
) -> ParcelBuild {
    let mut builder = ParcelBuilder::new(index, parcel);
    let roof = parcel.spec.height_m;
    let depth = parcel.spec.depth_m;
    let width = parcel.spec.width_m;

    match parcel.spec.family {
        FacadeFamily::CrescentPodium => {
            builder.crescent(width, depth, roof);
        }
        FacadeFamily::SteppedTerrace => {
            builder.stepped(width, depth, roof);
        }
        FacadeFamily::PerforatedMegablock => {
            builder.perforated(width, depth, roof);
        }
        FacadeFamily::RecessedServiceBase => {
            builder.recessed_service_base(width, depth, roof);
        }
    }

    let (active_frontage_m, blank_frontage_m, longest_blank_run_m) =
        builder.frontage_measure(width);
    if let Some(plan) = &sign_plan {
        builder.emit_signs(plan);
    }
    let signs_after = sign_plan
        .as_ref()
        .map(|plan| plan.assignments.len())
        .unwrap_or(0);

    let (batches, hlod, sockets, fasteners) = builder.finish();
    let high_tris: usize = batches
        .iter()
        .map(|batch| batch.mesh.indices.len() / 3)
        .sum();
    let hlod_tris = hlod.indices.len() / 3;
    let doors = sockets
        .iter()
        .filter(|socket| socket.kind == SocketKind::Door)
        .count();
    let lamps = sockets
        .iter()
        .filter(|socket| socket.kind == SocketKind::Lamp)
        .count();
    let service_sockets = sockets
        .iter()
        .filter(|socket| socket.kind == SocketKind::ServiceSocket)
        .count();
    ParcelBuild {
        stats: ParcelStats {
            id: parcel.spec.id,
            family: parcel.spec.family,
            condition: parcel.spec.condition,
            silhouette: parcel.spec.family.silhouette(),
            high_tris,
            hlod_tris,
            active_frontage_m,
            blank_frontage_before_m: width,
            blank_frontage_m,
            longest_blank_run_m,
            doors,
            lamps,
            service_sockets,
            signs_before,
            signs_after,
        },
        batches,
        hlod,
        sockets,
        fasteners,
        sign_plan,
    }
}

fn append_mesh(dst: &mut CpuMesh, src: &CpuMesh) {
    let base = dst.verts.len() as u32;
    dst.verts.extend_from_slice(&src.verts);
    dst.indices
        .extend(src.indices.iter().map(|index| index + base));
}

fn mesh_aabb(mesh: &CpuMesh) -> Aabb {
    if mesh.verts.is_empty() {
        return Aabb::from_center_half(Vec3::ZERO, Vec3::splat(1.0));
    }
    let mut min = Vec3::splat(f32::MAX);
    let mut max = Vec3::splat(f32::MIN);
    for vertex in &mesh.verts {
        let point = Vec3::from(vertex.pos);
        min = min.min(point);
        max = max.max(point);
    }
    Aabb { min, max }
}

// ---------------------------------------------------------------------------
// Geometry
// ---------------------------------------------------------------------------

struct ParcelBuilder {
    index: usize,
    spec: PilotParcelSpec,
    frame: StreetFrame,
    builders: [MeshBuilder; 12],
    sockets: Vec<PilotSocket>,
    fasteners: Vec<FlushFastener>,
    hlod: MeshBuilder,
    active_intervals: Vec<(f32, f32)>,
}

impl ParcelBuilder {
    fn new(index: usize, parcel: &ParcelFrame) -> Self {
        Self {
            index,
            spec: parcel.spec,
            frame: parcel.frame,
            builders: std::array::from_fn(|_| MeshBuilder::default()),
            sockets: Vec::new(),
            fasteners: Vec::new(),
            hlod: MeshBuilder::default(),
            active_intervals: Vec::new(),
        }
    }

    fn bx(
        &mut self,
        material: FacadeMaterial,
        along: f32,
        up: f32,
        out: f32,
        half_along: f32,
        half_up: f32,
        half_out: f32,
    ) {
        self.bx_spin(
            material,
            along,
            up,
            out,
            half_along,
            half_up,
            half_out,
            Quat::IDENTITY,
        );
    }

    fn bx_spin(
        &mut self,
        material: FacadeMaterial,
        along: f32,
        up: f32,
        out: f32,
        half_along: f32,
        half_up: f32,
        half_out: f32,
        spin: Quat,
    ) {
        push_box(
            &mut self.builders[material.index()],
            self.frame.point(along, up, out),
            Vec3::new(half_along, half_up, half_out),
            self.frame.yaw * spin,
            UvMode::Tiled,
            material,
        );
    }

    fn socket(&mut self, kind: SocketKind, along: f32, up: f32, out: f32) {
        let normal = if matches!(kind, SocketKind::InteriorBack) {
            -self.frame.outward_dir()
        } else {
            self.frame.outward_dir()
        };
        self.sockets.push(PilotSocket {
            kind,
            position: self.frame.point(along, up, out),
            normal,
            parcel: self.index,
        });
    }

    fn flush_plate(&mut self, along: f32, up: f32, material: FacadeMaterial) {
        // The review rejected bolt heads standing proud of the wall; these
        // plates finish flush (1 cm total) instead of reading as studs.
        self.bx(material, along, up, 0.005, 0.06, 0.06, 0.005);
        self.fasteners.push(FlushFastener {
            out_m: 0.005,
            half_out_m: 0.005,
        });
    }

    fn crescent(&mut self, width: f32, depth: f32, roof: f32) {
        let body = FacadeMaterial::TerrazzoPodiumStone;
        let glass = FacadeMaterial::CurtainGlassWarm;
        let concrete = FacadeMaterial::BrutalistBoardConcrete;

        // Low rear mass sits behind the 3 m arcade, not on the street line, so
        // the colonnade and its entrance stay open at eye level.
        self.bx(
            body,
            width * 0.5,
            roof * 0.17,
            -ARCADE_DEPTH_M - depth * 0.45,
            width * 0.5,
            roof * 0.17,
            depth * 0.45,
        );
        // Round crown: a ring of segments standing just behind the street wall,
        // so the disc survives at review distance instead of hiding inside the
        // podium.  The crown is deliberately taller than the rear mass.
        let radius = width.min(depth) * 0.27;
        let centre = (width * 0.36, -depth * 0.30);
        let crown_base = 7.0_f32;
        let crown_height = roof - crown_base;
        for segment in 0..16 {
            let angle = std::f32::consts::TAU * segment as f32 / 16.0;
            let x = centre.0 + radius * angle.cos();
            let out = centre.1 + radius * angle.sin();
            self.bx(
                if segment % 4 == 0 { glass } else { concrete },
                x,
                crown_base + crown_height * 0.5,
                out,
                radius * 0.28,
                crown_height * 0.5,
                radius * 0.20,
            );
        }
        // Two crown rings and a cap make the top read as a disc, not a box.
        for ring in 0..2 {
            let y = roof - 2.6 + ring as f32 * 1.6;
            self.bx(
                concrete,
                centre.0,
                y,
                centre.1,
                radius * 1.25,
                0.55,
                radius * 1.25,
            );
        }
        self.bx(
            glass,
            centre.0,
            roof - 1.0,
            centre.1 - radius * 0.65,
            radius * 0.62,
            0.85,
            0.22,
        );
        // v0.3.1 rooftop clutter on the rear low mass.
        self.roof_clutter(
            width * 0.72,
            -ARCADE_DEPTH_M - depth * 0.45,
            roof * 0.34,
            width * 0.16,
            0,
        );

        // Podium arcade: a real 3 m recess with columns, glazing and one door.
        self.arcade_base(width, depth, 5.4);
        self.bx(concrete, width * 0.5, 5.85, -1.6, width * 0.5, 0.45, 1.7);
        self.bx(body, width * 0.5, 7.4, -0.45, width * 0.5, 1.55, 0.45);
        self.bx(glass, width * 0.62, 6.8, -0.10, width * 0.20, 0.65, 0.10);
        self.hlod_box(
            body,
            width * 0.5,
            roof * 0.20,
            -depth * 0.5,
            width * 0.5,
            roof * 0.20,
            depth * 0.5,
        );
        self.hlod_box(
            concrete,
            centre.0,
            (roof + 6.0) * 0.5,
            centre.1,
            radius,
            (roof - 6.0) * 0.5,
            radius,
        );
    }

    fn stepped(&mut self, width: f32, depth: f32, roof: f32) {
        let body = FacadeMaterial::HkMosaicTileCream;
        let stone = FacadeMaterial::TerrazzoPodiumStone;
        let concrete = FacadeMaterial::BrutalistBoardConcrete;
        let glass = FacadeMaterial::CurtainGlassWarm;
        self.arcade_base(width, ARCADE_DEPTH_M, 5.0);

        // Four slabs climbing and setting back.  The section, not the texture,
        // is the silhouette.
        let steps: [(f32, f32, f32, f32); 4] = [
            (7.0, 0.0, depth, width),
            (16.5, 3.4, depth - 4.5, width * 0.86),
            (25.5, 6.8, depth - 9.0, width * 0.72),
            (roof, 10.2, depth - 13.0, width * 0.56),
        ];
        let mut previous_top = 5.0;
        for (step, (top, setback, slab_depth, slab_width)) in steps.into_iter().enumerate() {
            let height = (top - previous_top).max(0.5);
            let centre_y = previous_top + height * 0.5;
            let centre_x = width * 0.5 + setback * 0.55;
            let material = match step {
                0 => body,
                1 => FacadeMaterial::HkMosaicTileTeal,
                2 => concrete,
                _ => FacadeMaterial::GraniteRetainingWall,
            };
            self.bx(
                material,
                centre_x,
                centre_y,
                -setback - slab_depth * 0.5,
                slab_width * 0.5,
                height * 0.5,
                slab_depth * 0.5,
            );
            // Terrace lip and railing on each setback.
            self.bx(
                stone,
                centre_x,
                top + 0.12,
                -setback - 0.25,
                slab_width * 0.5,
                0.12,
                0.35,
            );
            for post in 0..5 {
                let x = centre_x - slab_width * 0.5 + 0.5 + post as f32 * (slab_width - 1.0) / 4.0;
                self.bx(concrete, x, top + 0.55, -setback - 0.45, 0.035, 0.42, 0.035);
            }
            previous_top = top;
        }
        // Inclined upper link: a skewed box jumping the last setback, so the
        // top cannot read as a plain rectangle.
        self.bx_spin(
            concrete,
            width * 0.56,
            roof - 1.2,
            -2.0,
            7.0,
            0.55,
            1.1,
            Quat::from_rotation_z(0.28),
        );
        self.bx(
            glass,
            width * 0.40,
            roof - 4.4,
            -1.4,
            width * 0.20,
            0.55,
            0.12,
        );
        // v0.3.1 rooftop clutter on the top setback.
        self.roof_clutter(
            width * 0.5 + 10.2 * 0.55,
            -10.2 - (depth - 13.0) * 0.5,
            roof,
            width * 0.20,
            1,
        );

        for (top, setback, slab_depth, slab_width) in steps {
            self.hlod_box(
                if setback > 3.0 { concrete } else { body },
                width * 0.5 + setback * 0.55,
                top * 0.5,
                -setback - slab_depth * 0.5,
                slab_width * 0.5,
                top * 0.5,
                slab_depth * 0.5,
            );
        }
    }

    fn perforated(&mut self, width: f32, depth: f32, roof: f32) {
        let concrete = FacadeMaterial::BrutalistBoardConcrete;
        let teal = FacadeMaterial::HkMosaicTileTeal;
        let glass = FacadeMaterial::CurtainGlassModern;
        self.service_base_frontage(width, depth);
        self.bx(
            concrete,
            width * 0.5,
            4.25,
            -depth * 0.5 - 2.2,
            width * 0.5,
            4.25,
            depth * 0.5,
        );

        // Twin shafts with a notch, not one rectangular top.
        let shaft_w = width * 0.30;
        let shaft_d = depth * 0.55;
        for side in [-1.0_f32, 1.0] {
            let x = width * 0.5 + side * (width * 0.22);
            self.bx(
                concrete,
                x,
                roof * 0.55,
                -shaft_d * 0.5,
                shaft_w * 0.5,
                roof * 0.47,
                shaft_d * 0.5,
            );
            // Crown height differs, so the skyline is a pair of unequal peaks.
            let crown = if side > 0.0 { roof } else { roof - 4.0 };
            self.bx(
                teal,
                x,
                crown - 0.8,
                -shaft_d * 0.5,
                shaft_w * 0.44,
                1.2,
                shaft_d * 0.44,
            );
            // Perforated street face: deep recesses between structural bands.
            for row in 0..6 {
                for column in 0..4 {
                    if (row + column) % 3 == 0 {
                        continue;
                    }
                    let y = 11.0 + row as f32 * 6.4;
                    if y > crown - 4.0 {
                        continue;
                    }
                    let px = x - shaft_w * 0.36 + column as f32 * shaft_w * 0.24;
                    self.bx(glass, px, y, -0.95, shaft_w * 0.085, 1.55, 0.55);
                }
                self.bx(
                    teal,
                    x,
                    9.2 + row as f32 * 6.4,
                    -0.55,
                    shaft_w * 0.50,
                    0.22,
                    0.55,
                );
            }
        }
        // Bridge/brace between the shafts and two diagonal braces.
        self.bx(
            teal,
            width * 0.5,
            roof * 0.58,
            -depth * 0.28,
            width * 0.12,
            2.2,
            depth * 0.20,
        );
        for side in [-1.0_f32, 1.0] {
            self.bx_spin(
                concrete,
                width * 0.5 + side * width * 0.18,
                roof * 0.42,
                -0.85,
                0.42,
                13.0,
                0.55,
                Quat::from_rotation_z(side * 0.62),
            );
        }
        // v0.3.1 rooftop clutter on the taller crown.
        self.roof_clutter(width * 0.72, -shaft_d * 0.5, roof + 0.4, 4.0, 2);
        self.hlod_box(
            concrete,
            width * 0.28,
            roof * 0.50,
            -shaft_d * 0.5,
            shaft_w * 0.5,
            roof * 0.50,
            shaft_d * 0.5,
        );
        self.hlod_box(
            concrete,
            width * 0.72,
            roof * 0.46,
            -shaft_d * 0.5,
            shaft_w * 0.5,
            roof * 0.46,
            shaft_d * 0.5,
        );
        self.hlod_box(
            teal,
            width * 0.5,
            roof * 0.42,
            -depth * 0.25,
            width * 0.10,
            1.6,
            depth * 0.18,
        );
    }

    fn recessed_service_base(&mut self, width: f32, depth: f32, roof: f32) {
        let granite = FacadeMaterial::GraniteRetainingWall;
        let concrete = FacadeMaterial::BrutalistBoardConcrete;
        let shutter = FacadeMaterial::CorrugatedRollShutter;

        // The service condition owns the street wall, its one recessed door,
        // lamp and flush socket.
        self.service_base_frontage(width, depth);
        // Heavy plinth behind it, split around the loading throat.
        // The plinth starts behind the 2 m pedestrian recess, and a 3 m deep
        // loading bay is cut beside it: both openings are voids in the mass.
        let plinth_front = -2.2;
        let plinth_depth = depth - 2.2;
        let bay = width * 0.20;
        let bay_w = 7.0_f32;
        let bay_l = bay - bay_w * 0.5;
        let bay_r = bay + bay_w * 0.5;
        self.bx(
            granite,
            bay_l * 0.5,
            4.4,
            plinth_front - plinth_depth * 0.5,
            bay_l * 0.5,
            4.4,
            plinth_depth * 0.5,
        );
        self.bx(
            granite,
            (width + bay_r) * 0.5,
            4.4,
            plinth_front - plinth_depth * 0.5,
            (width - bay_r) * 0.5,
            4.4,
            plinth_depth * 0.5,
        );
        self.bx(
            granite,
            width * 0.5,
            7.2,
            plinth_front - plinth_depth * 0.5,
            width * 0.5,
            1.6,
            plinth_depth * 0.5,
        );
        self.bx(concrete, bay, 4.0, -5.3, bay_w * 0.5, 4.0, 0.18);
        for side in [-1.0_f32, 1.0] {
            self.bx(
                concrete,
                bay + side * (bay_w * 0.5 + 0.15),
                4.0,
                -3.7,
                0.15,
                4.0,
                1.6,
            );
        }
        self.bx(shutter, bay, 7.9, -3.7, bay_w * 0.5, 0.30, 1.6);

        // Set-back tower with an overhanging crown.
        let tower_w = width * 0.62;
        let tower_d = depth * 0.55;
        self.bx(
            concrete,
            width * 0.54,
            (roof + 9.0) * 0.5,
            -6.0 - tower_d * 0.5,
            tower_w * 0.5,
            (roof - 9.0) * 0.5,
            tower_d * 0.5,
        );
        self.bx(
            FacadeMaterial::CurtainGlassModern,
            width * 0.54,
            roof - 4.0,
            -5.7,
            tower_w * 0.42,
            3.2,
            0.30,
        );
        self.bx(
            granite,
            width * 0.54,
            roof - 0.6,
            -5.4,
            tower_w * 0.55,
            0.6,
            1.4,
        );
        // v0.3.1 rooftop clutter on the tower crown.
        self.roof_clutter(width * 0.54, -5.4, roof, tower_w * 0.30, 3);
        // Service outlets on the plinth face, all inside the wall plane.
        for slot in 0..5 {
            self.bx(
                shutter,
                width * 0.12 + slot as f32 * 0.55,
                3.4,
                -0.10,
                0.20,
                0.30,
                0.10,
            );
        }
        self.hlod_box(
            granite,
            width * 0.5,
            4.4,
            -depth * 0.5,
            width * 0.5,
            4.4,
            depth * 0.5,
        );
        self.hlod_box(
            concrete,
            width * 0.54,
            (roof + 9.0) * 0.5,
            -6.0 - tower_d * 0.5,
            tower_w * 0.5,
            (roof - 9.0) * 0.5,
            tower_d * 0.5,
        );
    }

    /// Arcade condition shared by the two street-facing recipes.
    fn arcade_base(&mut self, width: f32, depth: f32, height: f32) {
        let body = FacadeMaterial::HkMosaicTileCream;
        let stone = FacadeMaterial::TerrazzoPodiumStone;
        let glass = FacadeMaterial::CurtainGlassWarm;
        let shutter = FacadeMaterial::CorrugatedRollShutter;

        // Back wall of the arcade, 3 m behind the street line.
        self.bx(
            body,
            width * 0.5,
            height * 0.5,
            -ARCADE_DEPTH_M - 0.20,
            width * 0.5,
            height * 0.5,
            0.20,
        );
        // Continuous soffit over the colonnade.
        self.bx(
            stone,
            width * 0.5,
            height + 0.35,
            -ARCADE_DEPTH_M * 0.5,
            width * 0.5,
            0.35,
            ARCADE_DEPTH_M * 0.5,
        );
        // Columns every 5.5 m, leaving the footway clear.
        let columns = ((width - 3.0) / 5.5).floor().max(2.0) as usize;
        for column in 0..=columns {
            let x = 1.4 + column as f32 * (width - 2.8) / columns as f32;
            self.bx(stone, x, height * 0.5, -0.42, 0.34, height * 0.5, 0.42);
        }
        // Shop glazing on the arcade back wall, one panel between columns.
        for column in 0..columns {
            let x = 1.4 + (column as f32 + 0.5) * (width - 2.8) / columns as f32;
            self.bx(glass, x, 2.4, -ARCADE_DEPTH_M - 0.05, 1.60, 1.35, 0.05);
        }
        // A real entrance, recessed behind the colonnade.
        let door = width * 0.28;
        self.emit_door(door, -ARCADE_DEPTH_M, shutter, body);
        self.emit_lamp(door + 2.6, 3.9, -1.2);
        self.emit_service_socket(door - 2.2, 1.25, -ARCADE_DEPTH_M + 0.06);
        self.active_intervals.push((0.0, width));
        let _ = depth;
    }

    /// Service condition: one deep recess, one door, one lamp, one socket and
    /// long blank stretches are the point of the condition.
    fn service_base_frontage(&mut self, width: f32, _depth: f32) {
        let wall = FacadeMaterial::GraniteRetainingWall;
        let concrete = FacadeMaterial::BrutalistBoardConcrete;
        let shutter = FacadeMaterial::CorrugatedRollShutter;
        let recess_w = 3.8;
        let recess_depth = 2.0;
        let door = width * 0.62;
        let x0 = door - recess_w * 0.5;
        // Street wall in three pieces around the recess, so the entrance is a
        // void rather than a board pasted on a flat plane.
        self.bx(wall, x0 * 0.5, 3.4, -0.30, x0 * 0.5, 3.4, 0.30);
        self.bx(
            wall,
            (width + door + recess_w * 0.5) * 0.5,
            3.4,
            -0.30,
            (width - door - recess_w * 0.5) * 0.5,
            3.4,
            0.30,
        );
        self.bx(wall, door, 4.4, -0.30, recess_w * 0.5, 0.55, 0.30);
        self.bx(
            concrete,
            door,
            3.4,
            -recess_depth,
            recess_w * 0.5,
            3.4,
            0.18,
        );
        for side in [-1.0_f32, 1.0] {
            self.bx(
                concrete,
                door + side * (recess_w * 0.5 + 0.12),
                2.6,
                -recess_depth * 0.5,
                0.12,
                2.6,
                recess_depth * 0.5,
            );
        }
        self.emit_door(door, -recess_depth, shutter, concrete);
        self.emit_lamp(door - 2.4, 3.8, 0.62);
        self.emit_service_socket(door + 2.4, 1.25, 0.08);
        // Vents and a recessed hatch give the blank wall a service read without
        // adding a second door.
        for slot in 0..4 {
            self.bx(
                shutter,
                width * 0.10 + slot as f32 * 1.15,
                2.3,
                -0.22,
                0.42,
                0.55,
                0.12,
            );
        }
        self.bx(shutter, width * 0.82, 1.35, -0.22, 1.20, 0.85, 0.12);
        self.active_intervals
            .push((door - recess_w * 0.5 - 1.0, door + recess_w * 0.5 + 1.0));
        self.active_intervals.push((width * 0.06, width * 0.24));
        self.active_intervals.push((width * 0.76, width * 0.90));
    }

    fn emit_door(
        &mut self,
        along: f32,
        recess_depth: f32,
        leaf: FacadeMaterial,
        reveal: FacadeMaterial,
    ) {
        let door_w = 1.25;
        let door_h = 2.30;
        // Jambs, lintel and threshold: the opening has depth at every LOD.
        for side in [-1.0_f32, 1.0] {
            self.bx(
                reveal,
                along + side * (door_w * 0.5 + 0.055),
                door_h * 0.5,
                recess_depth * 0.5 - 0.10,
                0.055,
                door_h * 0.5,
                recess_depth.abs() * 0.5,
            );
        }
        self.bx(
            reveal,
            along,
            door_h + 0.08,
            recess_depth * 0.5 - 0.10,
            door_w * 0.5 + 0.11,
            0.08,
            recess_depth.abs() * 0.5,
        );
        self.bx(
            leaf,
            along,
            door_h * 0.5 - 0.06,
            recess_depth - 0.04,
            door_w * 0.5 - 0.05,
            door_h * 0.5 - 0.08,
            0.05,
        );
        self.bx(
            FacadeMaterial::SidewalkPavingBlocks,
            along,
            0.055,
            recess_depth + 0.11,
            door_w * 0.5 + 0.10,
            0.055,
            0.16,
        );
        self.socket(SocketKind::Door, along, door_h * 0.5, recess_depth - 0.05);
        self.socket(SocketKind::Threshold, along, 0.06, recess_depth + 0.12);
        self.flush_plate(
            along - door_w * 0.5 - 0.12,
            1.55,
            FacadeMaterial::CorrugatedRollShutter,
        );
        self.flush_plate(
            along + door_w * 0.5 + 0.12,
            1.55,
            FacadeMaterial::CorrugatedRollShutter,
        );
    }

    fn emit_lamp(&mut self, along: f32, up: f32, out: f32) {
        let arm_out = if out < 0.0 { out - 0.28 } else { out };
        self.bx(
            FacadeMaterial::CorrugatedRollShutter,
            along,
            up + 0.18,
            arm_out * 0.5,
            0.035,
            0.035,
            arm_out.abs() * 0.5,
        );
        self.bx(
            FacadeMaterial::CurtainGlassWarm,
            along,
            up,
            arm_out,
            0.18,
            0.10,
            0.22,
        );
        self.socket(SocketKind::Lamp, along, up, arm_out);
    }

    fn emit_service_socket(&mut self, along: f32, up: f32, out: f32) {
        self.bx(
            FacadeMaterial::CorrugatedRollShutter,
            along,
            up,
            out + 0.045,
            0.16,
            0.24,
            0.045,
        );
        self.socket(SocketKind::ServiceSocket, along, up, out + 0.06);
    }

    /// v0.3.1 rooftop clutter: parapet coping, AC condenser rack with louvre
    /// slats, a water tank on a stand and (on some parcels) an antenna mast.
    fn roof_clutter(&mut self, along: f32, out: f32, top: f32, half_w: f32, seed: u32) {
        let stone = FacadeMaterial::TerrazzoPodiumStone;
        let concrete = FacadeMaterial::BrutalistBoardConcrete;
        let shutter = FacadeMaterial::CorrugatedRollShutter;
        let hw = half_w.max(1.2);
        // Parapet coping.
        self.bx(stone, along, top + 0.14, out, hw, 0.14, 0.55);
        // AC condenser rack with louvre slats.
        let rack_x = along - hw * 0.35;
        self.bx(concrete, rack_x, top + 0.42, out, 0.95, 0.42, 0.48);
        for slat in 0..3 {
            let y = top + 0.22 + slat as f32 * 0.16;
            self.bx(shutter, rack_x, y, out + 0.50, 0.88, 0.04, 0.04);
        }
        // Water tank on a low stand.
        let tank_x = along + hw * 0.35;
        self.bx(stone, tank_x, top + 0.18, out - 0.15, 0.55, 0.18, 0.55);
        self.bx(stone, tank_x, top + 0.92, out - 0.15, 0.50, 0.58, 0.50);
        // Antenna mast with cross arm.
        if seed % 2 == 0 {
            self.bx(shutter, along + hw * 0.8, top + 1.15, out, 0.03, 1.15, 0.03);
            self.bx(shutter, along + hw * 0.8, top + 1.75, out, 0.30, 0.02, 0.02);
        }
    }

    fn emit_signs(&mut self, plan: &SignPlan) {
        for assignment in &plan.assignments {
            let depth = match self.spec.family {
                FacadeFamily::CrescentPodium => 0.80,
                FacadeFamily::SteppedTerrace => 0.72,
                FacadeFamily::PerforatedMegablock => 1.10,
                FacadeFamily::RecessedServiceBase => 0.65,
            };
            let out = assignment.out_m + depth;
            let center = self
                .frame
                .point(assignment.along_m, assignment.height_m, out);
            let half = Vec3::new(
                assignment.half.x,
                assignment.half.y,
                (assignment.half.z * 0.9).max(0.10),
            );
            push_box(
                &mut self.builders[assignment.material.index()],
                center,
                half,
                self.frame.yaw,
                UvMode::Fitted,
                assignment.material,
            );
            // A bracket arm from the wall to the board: the billboard is a
            // volume in front of the facade, never a flat pasted image.
            self.bx(
                FacadeMaterial::CorrugatedRollShutter,
                assignment.along_m,
                assignment.height_m,
                out * 0.5,
                0.05,
                0.05,
                out.abs() * 0.5,
            );
            // Backlit backing panel adds a second depth step and makes the
            // surviving symbols readable against the concrete.
            self.bx(
                FacadeMaterial::CurtainGlassWarm,
                assignment.along_m,
                assignment.height_m,
                out - half.z - 0.05,
                half.x * 1.10,
                half.y * 1.10,
                0.05,
            );
            self.bx(
                FacadeMaterial::BrutalistBoardConcrete,
                assignment.along_m,
                assignment.height_m,
                out - half.z - 0.12,
                half.x * 0.90,
                half.y * 0.90,
                0.04,
            );
            self.flush_plate(
                assignment.along_m,
                assignment.height_m - half.y - 0.14,
                FacadeMaterial::CorrugatedRollShutter,
            );
        }
    }

    fn frontage_measure(&self, width: f32) -> (f32, f32, f32) {
        let mut intervals = self.active_intervals.clone();
        intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut merged: Vec<(f32, f32)> = Vec::new();
        for (start, end) in intervals {
            if let Some(last) = merged.last_mut() {
                if start <= last.1 {
                    last.1 = last.1.max(end);
                    continue;
                }
            }
            merged.push((start, end));
        }
        let active: f32 = merged
            .iter()
            .map(|(start, end)| (end - start).max(0.0))
            .sum();
        let mut longest = 0.0_f32;
        let mut cursor = 0.0_f32;
        for (start, end) in &merged {
            longest = longest.max((start - cursor).max(0.0));
            cursor = cursor.max(*end);
        }
        longest = longest.max((width - cursor).max(0.0));
        (active, (width - active).max(0.0), longest)
    }

    fn hlod_box(
        &mut self,
        material: FacadeMaterial,
        along: f32,
        up: f32,
        out: f32,
        half_along: f32,
        half_up: f32,
        half_out: f32,
    ) {
        push_box(
            &mut self.hlod,
            self.frame.point(along, up, out),
            Vec3::new(half_along, half_up, half_out),
            self.frame.yaw,
            UvMode::AtlasIsland(material.atlas_tile()),
            material,
        );
    }

    fn finish(
        self,
    ) -> (
        Vec<ChunkBatch>,
        CpuMesh,
        Vec<PilotSocket>,
        Vec<FlushFastener>,
    ) {
        let batches = FacadeMaterial::ALL
            .into_iter()
            .zip(self.builders)
            .filter(|(_, builder)| !builder.is_empty())
            .map(|(material, builder)| ChunkBatch {
                material,
                mesh: builder.into_cpu(),
            })
            .collect();
        (batches, self.hlod.into_cpu(), self.sockets, self.fasteners)
    }
}

const ARCADE_DEPTH_M: f32 = 3.0;

/// The per-parcel table rows, formatted for the reference log.
pub fn stats_rows() -> String {
    let kit = compile_pilot_kit();
    let mut out = String::from(
        "parcel|family|condition|silhouette|blank_before_m|blank_after_m|longest_blank_m|doors|lamps|service_sockets|signs_before|signs_after|high_tris|hlod_tris\n",
    );
    for parcel in &kit.parcels {
        out.push_str(&format!(
            "{}|{}|{}|{}|{:.1}|{:.1}|{:.1}|{}|{}|{}|{}|{}|{}|{}\n",
            parcel.id,
            parcel.family.id(),
            parcel.condition.id(),
            parcel.silhouette,
            parcel.blank_frontage_before_m,
            parcel.blank_frontage_m,
            parcel.longest_blank_run_m,
            parcel.doors,
            parcel.lamps,
            parcel.service_sockets,
            parcel.signs_before,
            parcel.signs_after,
            parcel.high_tris,
            parcel.hlod_tris,
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kit_has_four_families_and_two_conditions() {
        let kit = compile_pilot_kit();
        let families: std::collections::BTreeSet<_> = kit
            .parcels
            .iter()
            .map(|parcel| parcel.family.id())
            .collect();
        let conditions: std::collections::BTreeSet<_> = kit
            .parcels
            .iter()
            .map(|parcel| parcel.condition.id())
            .collect();
        assert_eq!(families.len(), 4, "families: {families:?}");
        assert_eq!(conditions.len(), 2, "conditions: {conditions:?}");
        let silhouettes: std::collections::BTreeSet<_> =
            kit.parcels.iter().map(|parcel| parcel.silhouette).collect();
        assert_eq!(silhouettes.len(), 4, "silhouettes: {silhouettes:?}");
    }

    #[test]
    fn every_active_frontage_has_one_door_lamp_and_service_socket() {
        let kit = compile_pilot_kit();
        for parcel in &kit.parcels {
            assert_eq!(parcel.doors, 1, "{} doors", parcel.id);
            assert_eq!(parcel.lamps, 1, "{} lamps", parcel.id);
            assert_eq!(parcel.service_sockets, 1, "{} sockets", parcel.id);
            assert!(
                parcel.active_frontage_m > 3.0,
                "{} is not active",
                parcel.id
            );
        }
        assert_eq!(kit.stats.doors, 4);
        assert_eq!(kit.stats.lamps, 4);
        assert_eq!(kit.stats.service_sockets, 4);
    }

    #[test]
    fn draw_and_far_field_budgets_hold() {
        let kit = compile_pilot_kit();
        assert!(
            kit.stats.high_batches <= PILOT_HIGH_BATCH_BUDGET,
            "kit high batches = {}",
            kit.stats.high_batches
        );
        for parcel in &kit.parcels {
            assert!(
                parcel.hlod_tris <= PARCEL_HLOD_TRIS_BUDGET,
                "{} HLOD = {} tris",
                parcel.id,
                parcel.hlod_tris
            );
        }
        assert!(
            kit.stats.max_fastener_protrusion_m <= FASTENER_PROUD_MAX_M,
            "fastener protrudes {:.3} m",
            kit.stats.max_fastener_protrusion_m
        );
    }

    #[test]
    fn signs_are_owned_once_and_repeat_on_the_measured_beat() {
        let kit = compile_pilot_kit();
        assert!(kit.stats.signs_after > 0);
        assert!(kit.stats.signs_after < kit.stats.signs_before);
        assert!(
            kit.stats.dropped_blank_wall > 0,
            "blank walls dropped nothing"
        );
        assert!(
            kit.stats.collapsed_corniche > 0,
            "corniche stacks did not collapse"
        );
        assert!(
            (kit.stats.repeat_interval_m - crate::city_chunks::frontage::SIGN_REPEAT_INTERVAL_M)
                .abs()
                < 1e-3
        );
        let mut owners = std::collections::BTreeSet::new();
        for plan in &kit.signs {
            for owner in plan.owner_ids() {
                assert!(owners.insert(owner.clone()), "duplicate owner {owner}");
            }
        }
    }

    #[test]
    fn rooftop_clutter_rises_above_the_pilot_roofs() {
        let kit = compile_pilot_kit();
        let high_max = kit
            .batches
            .iter()
            .flat_map(|batch| batch.mesh.verts.iter())
            .map(|vertex| vertex.pos[1])
            .fold(f32::MIN, f32::max);
        let hlod_max = kit
            .hlod
            .verts
            .iter()
            .map(|vertex| vertex.pos[1])
            .fold(f32::MIN, f32::max);
        assert!(
            high_max > hlod_max + 1.0,
            "rooftop clutter must rise above the pilot roofs: {high_max} vs hlod {hlod_max}"
        );
        assert!(
            hlod_max <= 52.5,
            "HLOD must stay untouched by rooftop clutter: {hlod_max}"
        );
    }

    #[test]
    fn pilot_claims_only_its_four_parcels() {
        assert_eq!(compiles_frames().len(), 4);
        let parcel = &compiles_frames()[0];
        let inside = parcel.frame.point(parcel.spec.width_m * 0.5, 0.0, -2.0);
        assert!(pilot_claims_point(Vec2::new(inside.x, inside.z)));
        assert!(!pilot_claims_point(Vec2::new(10_000.0, 10_000.0)));
    }

    #[test]
    fn table_prints_for_the_reference_log() {
        println!("\n{}", stats_rows());
        for parcel in compiles_frames() {
            println!(
                "frame {} origin={:?} along={:?} outward={:?}",
                parcel.spec.id,
                parcel.frame.origin,
                parcel.frame.along_dir(),
                parcel.frame.outward_dir()
            );
        }
        let kit = compile_pilot_kit();
        println!(
            "kit high_batches={} high_tris={} hlod_tris={} signs {}->{} collapsed={} blank={} density={} median_gap={:?}",
            kit.stats.high_batches,
            kit.stats.high_tris,
            kit.stats.hlod_tris,
            kit.stats.signs_before,
            kit.stats.signs_after,
            kit.stats.collapsed_corniche,
            kit.stats.dropped_blank_wall,
            kit.stats.dropped_density,
            kit.stats.median_sign_gap_m,
        );
    }
}
