//! v0.3.1 WS-P2D: deterministic district prop scatter for the Chongqing CBD.
//!
//! The landmark pass builds the hero set pieces (monument, Apple Store, plaza
//! lamps, corridor kiosks); this module fills the remaining street and plaza
//! ground with the everyday clutter that makes the city read as lived-in:
//! benches, bins, bollards, planters, e-bike clusters, shared-bike docks,
//! vending machines, stalls, umbrellas, utility boxes, cones, barriers, sign
//! stands, overhead cables/laundry, neon boards and info totems.
//!
//! Placement is fully deterministic and keyed to committed data only:
//!
//! * **Hero plaza** — the Jiefangbei footprint from
//!   [`geography_cq::plaza_rect_m`] on a hashed [`PLAZA_CELL_M`] grid. Clusters
//!   hug the plaza rim (seating, planters, totems, docks, stalls) with a light
//!   interior sprinkle of seating and planters. Grounded on
//!   [`geography_cq::plaza_walk_y`].
//! * **Street document** — ground sections of [`super::cq_street_document`]
//!   (`layer == 0`, walk/drive, inside the hero reach). Stations are sampled at
//!   [`STREET_STATION_STEP_M`] with a per-section hashed offset. Kerb furniture
//!   stands on the pavement band; storefront thresholds (detected from lot
//!   footprints behind the corridor edge) get sign stands, chalkboards,
//!   planters, umbrellas, stalls, neon boards and vending machines. Grounded on
//!   the section's pavement grade (`sample.y + pavement_edge_rise_m`).
//! * **Narrow streets** — overhead cable/laundry runs span between the lots on
//!   either side.
//!
//! Every candidate is rejected when it falls inside a parcel footprint, the
//! monument base ring, the Apple Store platform, the sunken GuoTai court, a
//! Line 1 entrance well, or too close to an already-placed prop or a known
//! fixed landmark prop cluster. The total is capped at [`MAX_SCATTER_PROPS`].
//!
//! Output is instancing-friendly: every placed prop is appended into a small
//! fixed set of material buckets (family + tint + roughness + metallic), so
//! ~1000 props collapse into ~12 merged [`PropMesh`] draws. All texture
//! families reuse shipped PBR packs under
//! `assets/maps/chongqing_cbd/textures/<family>`; no new textures are needed.

mod builders;
mod placement;
#[cfg(test)]
mod tests;

use std::sync::OnceLock;

use engine_render::mesh::CpuMesh;
use glam::Vec3;

use crate::city_chunks::geography_cq::{self, PropMesh};

use self::builders::{empty_mesh, reproject_uvs};
use self::placement::{Placer, place_plaza, place_streets};

/// Hard cap on placed scatter props (instances, not draw calls).
pub const MAX_SCATTER_PROPS: usize = 1200;
/// Cap on props placed inside the hero plaza footprint.
pub const MAX_PLAZA_PROPS: usize = 300;
/// Buried base skirt below the sampled ground (m); keeps every base seated.
pub const SCATTER_SKIRT_M: f32 = 0.08;
/// Radius around the monument kept clear of scatter props (m). Covers the
/// chain bollard ring (10.6 m), planted band (15.6 m) and stair openings.
pub const MONUMENT_CLEAR_R_M: f32 = 18.0;
/// Hero reach around the monument for street sections (m).
pub const STREET_REACH_M: f32 = 300.0;
/// Reach around named landmark anchors for street sections (m).
pub const LANDMARK_REACH_M: f32 = 110.0;
/// Hashed plaza scatter grid pitch (m).
pub const PLAZA_CELL_M: f32 = 5.2;
/// Plaza rim inset from the square edge (m).
pub const PLAZA_EDGE_INSET_M: f32 = 2.2;
/// Inward width of the plaza edge band that carries the dense clusters (m).
pub const PLAZA_EDGE_BAND_M: f32 = 17.0;
/// Station pitch along street sections (m).
pub const STREET_STATION_STEP_M: f32 = 7.0;
/// Default minimum centre spacing between distinct props (m).
pub const MIN_SPACING_M: f32 = 0.85;

/// The prop families scattered by this module.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PropCategory {
    Bench,
    Bin,
    Bollard,
    Planter,
    EbikeCluster,
    BikeDock,
    VendingMachine,
    Stall,
    Umbrella,
    UtilityBox,
    Cone,
    Barrier,
    SignStand,
    OverheadCable,
    NeonBoard,
    InfoTotem,
}

impl PropCategory {
    pub const COUNT: usize = 16;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Bench,
        Self::Bin,
        Self::Bollard,
        Self::Planter,
        Self::EbikeCluster,
        Self::BikeDock,
        Self::VendingMachine,
        Self::Stall,
        Self::Umbrella,
        Self::UtilityBox,
        Self::Cone,
        Self::Barrier,
        Self::SignStand,
        Self::OverheadCable,
        Self::NeonBoard,
        Self::InfoTotem,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bench => "bench",
            Self::Bin => "bin",
            Self::Bollard => "bollard",
            Self::Planter => "planter",
            Self::EbikeCluster => "ebike",
            Self::BikeDock => "bike_dock",
            Self::VendingMachine => "vending",
            Self::Stall => "stall",
            Self::Umbrella => "umbrella",
            Self::UtilityBox => "utility_box",
            Self::Cone => "cone",
            Self::Barrier => "barrier",
            Self::SignStand => "sign_stand",
            Self::OverheadCable => "overhead_cable",
            Self::NeonBoard => "neon_board",
            Self::InfoTotem => "info_totem",
        }
    }

    pub const fn index(self) -> usize {
        match self {
            Self::Bench => 0,
            Self::Bin => 1,
            Self::Bollard => 2,
            Self::Planter => 3,
            Self::EbikeCluster => 4,
            Self::BikeDock => 5,
            Self::VendingMachine => 6,
            Self::Stall => 7,
            Self::Umbrella => 8,
            Self::UtilityBox => 9,
            Self::Cone => 10,
            Self::Barrier => 11,
            Self::SignStand => 12,
            Self::OverheadCable => 13,
            Self::NeonBoard => 14,
            Self::InfoTotem => 15,
        }
    }
}

/// Where a scatter prop was placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropZone {
    Plaza,
    Street,
    Overhead,
}

/// One placed scatter prop (grounding / exclusion tests read this directly).
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedProp {
    pub category: PropCategory,
    /// `x`, sampled ground `y`, `z` of the prop anchor.
    pub pos: Vec3,
    pub yaw: f32,
    pub scale: f32,
    pub zone: PropZone,
    /// Index into the street document's `sections`, when placed on a section.
    pub section_index: Option<usize>,
    /// Absolute station (m) in the owning section.
    pub station_m: f32,
}

/// Placement census for logs, tests and the evidence report.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScatterStats {
    pub total: usize,
    pub by_category: [usize; PropCategory::COUNT],
    pub plaza: usize,
    pub street: usize,
    pub overhead: usize,
    /// Total length of the hero-reachable street sections sampled (m).
    pub street_length_m: f32,
    pub sections: usize,
    /// Number of merged [`PropMesh`] draws produced.
    pub meshes: usize,
    pub vertices: usize,
    pub triangles: usize,
}

impl ScatterStats {
    pub fn summary(&self) -> String {
        let cats = PropCategory::ALL
            .iter()
            .map(|category| {
                format!(
                    "{}={}",
                    category.as_str(),
                    self.by_category[category.index()]
                )
            })
            .collect::<Vec<_>>()
            .join(" ");
        let per100 = if self.street_length_m > 0.0 {
            self.street as f32 / self.street_length_m * 100.0
        } else {
            0.0
        };
        format!(
            "cq prop scatter total={} plaza={} street={} overhead={} street_len={:.0}m ({:.1}/100m) meshes={} verts={} tris={} | {cats}",
            self.total,
            self.plaza,
            self.street,
            self.overhead,
            self.street_length_m,
            per100,
            self.meshes,
            self.vertices,
            self.triangles
        )
    }
}

// ---------------------------------------------------------------------------
// Material buckets (instancing-friendly merged draws)
// ---------------------------------------------------------------------------

const BUCKET_COUNT: usize = 14;

#[derive(Clone, Copy)]
#[allow(dead_code)]
enum Bucket {
    MetalDark = 0,
    MetalLight = 1,
    Stone = 2,
    Timber = 3,
    Hedge = 4,
    BoardConcrete = 5,
    LedAmber = 6,
    LedRed = 7,
    EnamelTeal = 8,
    EnamelRed = 9,
    EnamelCream = 10,
    EnamelOrange = 11,
    VehiclePaint = 12,
    EnamelBlue = 13,
}

struct BucketSpec {
    family: &'static str,
    rough: f32,
    metallic: f32,
    tint: Vec3,
    cast_shadow: bool,
    tile_m: f32,
}

/// Every family here is a shipped PBR pack under
/// `assets/maps/chongqing_cbd/textures/<family>` (albedo + normal + rough).
const BUCKET_SPECS: [BucketSpec; BUCKET_COUNT] = [
    BucketSpec {
        family: "cq_painted_metal",
        rough: 0.42,
        metallic: 0.78,
        tint: Vec3::new(0.26, 0.27, 0.29),
        cast_shadow: true,
        tile_m: 0.8,
    },
    BucketSpec {
        family: "cq_metal_column",
        rough: 0.38,
        metallic: 0.85,
        tint: Vec3::ONE,
        cast_shadow: true,
        tile_m: 0.8,
    },
    BucketSpec {
        family: "cq_plaza_granite",
        rough: 0.72,
        metallic: 0.0,
        tint: Vec3::new(0.46, 0.46, 0.45),
        cast_shadow: true,
        tile_m: 1.2,
    },
    BucketSpec {
        family: "cq_tree_bark",
        rough: 0.72,
        metallic: 0.0,
        tint: Vec3::new(1.12, 0.92, 0.72),
        cast_shadow: true,
        tile_m: 1.0,
    },
    BucketSpec {
        family: "cq_plaza_hedge",
        rough: 0.90,
        metallic: 0.0,
        tint: Vec3::new(0.28, 0.38, 0.25),
        cast_shadow: true,
        tile_m: 1.0,
    },
    BucketSpec {
        family: "cq_board_concrete",
        rough: 0.82,
        metallic: 0.0,
        tint: Vec3::new(0.60, 0.58, 0.54),
        cast_shadow: true,
        tile_m: 1.4,
    },
    BucketSpec {
        family: "cq_led_amber",
        rough: 0.24,
        metallic: 0.0,
        tint: geography_cq::LED_AMBER_TINT,
        cast_shadow: false,
        tile_m: 1.0,
    },
    BucketSpec {
        family: "cq_led_red",
        rough: 0.24,
        metallic: 0.0,
        tint: geography_cq::LED_RED_TINT,
        cast_shadow: false,
        tile_m: 1.0,
    },
    BucketSpec {
        family: "cq_lamp_enamel",
        rough: 0.40,
        metallic: 0.0,
        tint: Vec3::new(0.22, 0.52, 0.58),
        cast_shadow: true,
        tile_m: 0.8,
    },
    BucketSpec {
        family: "cq_lamp_enamel",
        rough: 0.40,
        metallic: 0.0,
        tint: Vec3::new(0.72, 0.20, 0.18),
        cast_shadow: true,
        tile_m: 0.8,
    },
    BucketSpec {
        family: "cq_lamp_enamel",
        rough: 0.40,
        metallic: 0.0,
        tint: Vec3::new(0.86, 0.80, 0.66),
        cast_shadow: true,
        tile_m: 0.8,
    },
    BucketSpec {
        family: "cq_lamp_enamel",
        rough: 0.40,
        metallic: 0.0,
        tint: Vec3::new(0.95, 0.48, 0.12),
        cast_shadow: true,
        tile_m: 0.8,
    },
    BucketSpec {
        family: "cq_apple_metal",
        rough: 0.26,
        metallic: 0.92,
        tint: Vec3::new(0.34, 0.62, 0.68),
        cast_shadow: true,
        tile_m: 1.0,
    },
    BucketSpec {
        family: "cq_painted_metal",
        rough: 0.42,
        metallic: 0.78,
        tint: Vec3::new(0.22, 0.34, 0.62),
        cast_shadow: true,
        tile_m: 0.8,
    },
];

struct Buckets {
    meshes: [CpuMesh; BUCKET_COUNT],
}

impl Buckets {
    fn new() -> Self {
        Self {
            meshes: std::array::from_fn(|_| empty_mesh()),
        }
    }

    fn bucket(&mut self, bucket: Bucket) -> &mut CpuMesh {
        &mut self.meshes[bucket as usize]
    }
}

// ---------------------------------------------------------------------------
// Build + cache
// ---------------------------------------------------------------------------

struct CachedDraw {
    mesh: CpuMesh,
    family: &'static str,
    rough: f32,
    metallic: f32,
    tint: Vec3,
    cast_shadow: bool,
}

impl CachedDraw {
    fn to_prop(&self) -> PropMesh {
        PropMesh {
            mesh: self.mesh.clone(),
            texture: Some(self.family),
            colour: [1.0, 1.0, 1.0],
            rough: self.rough,
            metallic: self.metallic,
            tint: self.tint,
            alpha_blend: false,
            cast_shadow: self.cast_shadow,
            double_sided: false,
            alpha_test: false,
            lods: None,
        }
    }
}

struct ScatterBuild {
    draws: Vec<CachedDraw>,
    stats: ScatterStats,
    placed: Vec<PlacedProp>,
}

fn build_scatter() -> ScatterBuild {
    let mut placer = Placer::new();
    place_plaza(&mut placer);
    let (street_length_m, sections) = match crate::city_chunks::cq_street_document() {
        Some(document) => place_streets(&mut placer, document),
        None => (0.0, 0),
    };

    let mut stats = ScatterStats {
        total: placer.placed.len(),
        plaza: placer.plaza_count,
        street: placer.street_count,
        overhead: placer.overhead_count,
        street_length_m,
        sections,
        ..ScatterStats::default()
    };
    for prop in &placer.placed {
        stats.by_category[prop.category.index()] += 1;
    }

    let mut draws = Vec::new();
    for (index, mut mesh) in placer.buckets.meshes.into_iter().enumerate() {
        if mesh.verts.is_empty() || mesh.indices.is_empty() {
            continue;
        }
        let spec = &BUCKET_SPECS[index];
        geography_cq::repair_winding(&mut mesh);
        reproject_uvs(&mut mesh, spec.tile_m);
        stats.vertices += mesh.verts.len();
        stats.triangles += mesh.indices.len() / 3;
        draws.push(CachedDraw {
            mesh,
            family: spec.family,
            rough: spec.rough,
            metallic: spec.metallic,
            tint: spec.tint,
            cast_shadow: spec.cast_shadow,
        });
    }
    stats.meshes = draws.len();
    ScatterBuild {
        draws,
        stats,
        placed: placer.placed,
    }
}

struct ScatterCache {
    draws: Vec<CachedDraw>,
    stats: ScatterStats,
    placed: Vec<PlacedProp>,
}

fn cache() -> &'static ScatterCache {
    static CACHE: OnceLock<ScatterCache> = OnceLock::new();
    CACHE.get_or_init(|| {
        let build = build_scatter();
        println!("[cq-props] {}", build.stats.summary());
        ScatterCache {
            draws: build.draws,
            stats: build.stats,
            placed: build.placed,
        }
    })
}

/// Cached scatter props as merged [`PropMesh`] draws (one per material bucket).
pub fn scattered_props() -> Vec<PropMesh> {
    cache().draws.iter().map(CachedDraw::to_prop).collect()
}

/// Census of the cached scatter placement.
pub fn scatter_stats() -> ScatterStats {
    cache().stats.clone()
}

/// Every placed scatter prop (grounding / exclusion audit).
pub fn placed_scatter_props() -> &'static [PlacedProp] {
    &cache().placed
}
