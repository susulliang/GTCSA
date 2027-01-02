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

use std::sync::OnceLock;

use engine_render::mesh::{CpuMesh, Vertex};
use glam::{Vec2, Vec3};

use crate::city_chunks::cq_roads;
use crate::city_chunks::cq_street_contract::{Access, Section, StreetDocument};
use crate::city_chunks::geography_cq::{self, PropMesh};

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
// Deterministic hashing
// ---------------------------------------------------------------------------

fn ihash(a: u32, b: u32, c: u32) -> u32 {
    let mut h = a
        .wrapping_mul(374761393)
        .wrapping_add(b.wrapping_mul(668265263))
        .wrapping_add(c.wrapping_mul(1442695041));
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    h ^ (h >> 16)
}

fn hash01(a: u32, b: u32, c: u32) -> f32 {
    (ihash(a, b, c) >> 8) as f32 / 16_777_216.0
}

fn fnv1a(text: &str) -> u32 {
    let mut hash: u32 = 2_166_136_261;
    for byte in text.as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    hash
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

// ---------------------------------------------------------------------------
// Geometry helpers
// ---------------------------------------------------------------------------

fn empty_mesh() -> CpuMesh {
    CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    }
}

fn vertex(pos: Vec3, normal: Vec3) -> Vertex {
    Vertex {
        pos: pos.to_array(),
        normal: normal.to_array(),
        uv: [0.0, 0.0],
        tangent: [1.0, 0.0, 0.0, 1.0],
    }
}

fn quad(out: &mut CpuMesh, corners: [Vec3; 4], normal: Vec3) {
    let base = out.verts.len() as u32;
    for pos in corners {
        out.verts.push(vertex(pos, normal));
    }
    out.indices
        .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

fn tri(out: &mut CpuMesh, corners: [Vec3; 3], normal: Vec3) {
    let base = out.verts.len() as u32;
    for pos in corners {
        out.verts.push(vertex(pos, normal));
    }
    out.indices.extend_from_slice(&[base, base + 1, base + 2]);
}

/// Continuous world-space UV projection (same rule as the landmark props).
fn reproject_uvs(mesh: &mut CpuMesh, tile_m: f32) {
    let tile = tile_m.max(0.25);
    for vertex in &mut mesh.verts {
        let n = Vec3::from(vertex.normal);
        let p = Vec3::from(vertex.pos);
        let (u, v, tangent, sign) = if n.y.abs() > 0.7 {
            let sign = -n.y.signum();
            (p.x, p.z, Vec3::Z.cross(n).normalize() * sign, sign)
        } else {
            let t = Vec3::Y.cross(n).normalize_or_zero();
            (t.dot(p), p.y, t, 1.0)
        };
        vertex.uv = [u / tile, v / tile];
        vertex.tangent = tangent.extend(sign).to_array();
    }
}

/// Local frame: `(fwd, right)` unit vectors in XZ.
fn frame(yaw: f32) -> (Vec2, Vec2) {
    let (sin, cos) = yaw.sin_cos();
    (Vec2::new(cos, sin), Vec2::new(-sin, cos))
}

fn yaw_of(dir: Vec2) -> f32 {
    if dir.length_squared() < 1e-8 {
        0.0
    } else {
        dir.y.atan2(dir.x)
    }
}

/// Oriented box from local extents `(u, v)` along `right` / `fwd`.
#[allow(clippy::too_many_arguments)]
fn box_local(
    out: &mut CpuMesh,
    center: Vec2,
    right: Vec2,
    fwd: Vec2,
    u0: f32,
    u1: f32,
    v0: f32,
    v1: f32,
    y0: f32,
    y1: f32,
) {
    let at = |u: f32, v: f32, y: f32| {
        Vec3::new(
            center.x + right.x * u + fwd.x * v,
            y,
            center.y + right.y * u + fwd.y * v,
        )
    };
    let rn = Vec3::new(right.x, 0.0, right.y);
    let fnv = Vec3::new(fwd.x, 0.0, fwd.y);
    quad(
        out,
        [
            at(u0, v1, y0),
            at(u1, v1, y0),
            at(u1, v1, y1),
            at(u0, v1, y1),
        ],
        fnv,
    );
    quad(
        out,
        [
            at(u1, v0, y0),
            at(u0, v0, y0),
            at(u0, v0, y1),
            at(u1, v0, y1),
        ],
        -fnv,
    );
    quad(
        out,
        [
            at(u1, v0, y0),
            at(u1, v1, y0),
            at(u1, v1, y1),
            at(u1, v0, y1),
        ],
        rn,
    );
    quad(
        out,
        [
            at(u0, v1, y0),
            at(u0, v0, y0),
            at(u0, v0, y1),
            at(u0, v1, y1),
        ],
        -rn,
    );
    quad(
        out,
        [
            at(u0, v1, y1),
            at(u1, v1, y1),
            at(u1, v0, y1),
            at(u0, v0, y1),
        ],
        Vec3::Y,
    );
    quad(
        out,
        [
            at(u0, v0, y0),
            at(u1, v0, y0),
            at(u1, v1, y0),
            at(u0, v1, y0),
        ],
        Vec3::NEG_Y,
    );
}

/// Chamfered octagonal prism oriented in local `(u, v)` coordinates with
/// exact outward right-handed normals so granite plinths, caps, and steel
/// housings catch rim/specular highlights instead of reading as sharp boxes.
#[allow(clippy::too_many_arguments)]
fn beveled_box_local(
    out: &mut CpuMesh,
    center: Vec2,
    right: Vec2,
    fwd: Vec2,
    u0: f32,
    u1: f32,
    v0: f32,
    v1: f32,
    y0: f32,
    y1: f32,
    chamfer: f32,
) {
    let ch = chamfer.clamp(0.0, ((u1 - u0).min(v1 - v0) * 0.45).max(0.0));
    if ch < 1e-4 {
        box_local(out, center, right, fwd, u0, u1, v0, v1, y0, y1);
        return;
    }
    let at = |u: f32, v: f32, y: f32| {
        Vec3::new(
            center.x + right.x * u + fwd.x * v,
            y,
            center.y + right.y * u + fwd.y * v,
        )
    };
    let ring = [
        (u0 + ch, v0),
        (u1 - ch, v0),
        (u1, v0 + ch),
        (u1, v1 - ch),
        (u1 - ch, v1),
        (u0 + ch, v1),
        (u0, v1 - ch),
        (u0, v0 + ch),
    ];
    let n = ring.len();
    for i in 0..n {
        let (ua, va) = ring[i];
        let (ub, vb) = ring[(i + 1) % n];
        let du = ub - ua;
        let dv = vb - va;
        let normal_xz = (right * dv - fwd * du).normalize_or_zero();
        let normal = Vec3::new(normal_xz.x, 0.0, normal_xz.y);
        quad(
            out,
            [
                at(ua, va, y0),
                at(ub, vb, y0),
                at(ub, vb, y1),
                at(ua, va, y1),
            ],
            normal,
        );
    }
    let cu = (u0 + u1) * 0.5;
    let cv = (v0 + v1) * 0.5;
    let top_c = at(cu, cv, y1);
    let bot_c = at(cu, cv, y0);
    for i in 0..n {
        let (ua, va) = ring[i];
        let (ub, vb) = ring[(i + 1) % n];
        tri(out, [top_c, at(ua, va, y1), at(ub, vb, y1)], Vec3::Y);
        tri(out, [bot_c, at(ub, vb, y0), at(ua, va, y0)], Vec3::NEG_Y);
    }
}

fn disc(out: &mut CpuMesh, center: Vec3, u: Vec3, v: Vec3, r: f32, segs: usize, normal: Vec3) {
    let segs = segs.max(3);
    let ring: Vec<Vec3> = (0..segs)
        .map(|i| {
            let a = std::f32::consts::TAU * i as f32 / segs as f32;
            center + (u * a.cos() + v * a.sin()) * r
        })
        .collect();
    for i in 0..segs {
        tri(out, [center, ring[i], ring[(i + 1) % segs]], normal);
    }
}

/// Frustum/cylinder between two 3D points with optional end caps.
fn cylinder(out: &mut CpuMesh, a: Vec3, b: Vec3, r0: f32, r1: f32, segs: usize, caps: bool) {
    let axis_vec = b - a;
    let len = axis_vec.length();
    if len < 1e-4 {
        return;
    }
    let axis = axis_vec / len;
    let helper = if axis.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let u = axis.cross(helper).normalize_or_zero();
    let v = axis.cross(u).normalize_or_zero();
    if u.length_squared() < 0.5 || v.length_squared() < 0.5 {
        return;
    }
    let segs = segs.max(3);
    for i in 0..segs {
        let a0 = std::f32::consts::TAU * i as f32 / segs as f32;
        let a1 = std::f32::consts::TAU * (i + 1) as f32 / segs as f32;
        let (s0, c0) = a0.sin_cos();
        let (s1, c1) = a1.sin_cos();
        let rad0 = u * c0 + v * s0;
        let rad1 = u * c1 + v * s1;
        let p00 = a + rad0 * r0;
        let p01 = a + rad1 * r0;
        let p10 = b + rad0 * r1;
        let p11 = b + rad1 * r1;
        let mid_rad = (rad0 + rad1).normalize_or_zero();
        let slope = (r0 - r1) / len;
        let normal = (mid_rad + axis * slope).normalize_or_zero();
        if normal.length_squared() < 0.5 {
            continue;
        }
        quad(out, [p00, p10, p11, p01], normal);
    }
    if caps {
        if r0 > 1e-4 {
            disc(out, a, u, v, r0, segs, -axis);
        }
        if r1 > 1e-4 {
            disc(out, b, u, v, r1, segs, axis);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn cyl_y(out: &mut CpuMesh, c: Vec2, y0: f32, y1: f32, r0: f32, r1: f32, segs: usize, caps: bool) {
    cylinder(
        out,
        Vec3::new(c.x, y0, c.y),
        Vec3::new(c.x, y1, c.y),
        r0,
        r1,
        segs,
        caps,
    );
}

// ---------------------------------------------------------------------------
// Prop builders
// ---------------------------------------------------------------------------

fn build_bench(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    for u in [-0.68f32, 0.68] {
        box_local(
            b.bucket(Bucket::Stone),
            c,
            right,
            fwd,
            u - 0.09,
            u + 0.09,
            -0.22,
            0.22,
            base,
            ground + 0.44,
        );
    }
    for (v0, v1) in [(-0.24f32, -0.10f32), (-0.07, 0.07), (0.10, 0.24)] {
        box_local(
            b.bucket(Bucket::Timber),
            c,
            right,
            fwd,
            -0.88,
            0.88,
            v0,
            v1,
            ground + 0.44,
            ground + 0.50,
        );
    }
    for u in [-0.68f32, 0.68] {
        box_local(
            b.bucket(Bucket::Stone),
            c,
            right,
            fwd,
            u - 0.06,
            u + 0.06,
            0.22,
            0.30,
            ground + 0.44,
            ground + 0.90,
        );
    }
    box_local(
        b.bucket(Bucket::Timber),
        c,
        right,
        fwd,
        -0.88,
        0.88,
        0.26,
        0.31,
        ground + 0.58,
        ground + 0.88,
    );
}

fn build_bin(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    // Stepped chamfered dark-granite plinth + recessed shadow kick.
    beveled_box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.32,
        0.32,
        -0.27,
        0.27,
        base,
        ground + 0.09,
        0.045,
    );
    beveled_box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.28,
        0.28,
        -0.22,
        0.22,
        ground + 0.09,
        ground + 0.14,
        0.03,
    );
    // Dual-compartment dark-metal body with brushed-steel corner pilasters.
    for (u0, u1) in [(-0.275f32, -0.025f32), (0.025, 0.275)] {
        beveled_box_local(
            b.bucket(Bucket::MetalDark),
            c,
            right,
            fwd,
            u0,
            u1,
            -0.21,
            0.21,
            ground + 0.14,
            ground + 0.85,
            0.03,
        );
    }
    for u in [-0.285f32, 0.0, 0.285] {
        box_local(
            b.bucket(Bucket::MetalLight),
            c,
            right,
            fwd,
            u - 0.018,
            u + 0.018,
            -0.22,
            0.22,
            ground + 0.14,
            ground + 0.86,
        );
    }
    // Recessed brushed-steel aperture bezels + subtle warm indicator strips.
    for side in [-1.0f32, 1.0] {
        let v_in = side * 0.21;
        let v_out = side * 0.224;
        let (v0, v1) = if side > 0.0 {
            (v_in, v_out)
        } else {
            (v_out, v_in)
        };
        for (u0, u1) in [(-0.24f32, -0.05f32), (0.05, 0.24)] {
            box_local(
                b.bucket(Bucket::MetalLight),
                c,
                right,
                fwd,
                u0,
                u1,
                v0,
                v1,
                ground + 0.56,
                ground + 0.585,
            );
            box_local(
                b.bucket(Bucket::MetalLight),
                c,
                right,
                fwd,
                u0,
                u1,
                v0,
                v1,
                ground + 0.76,
                ground + 0.785,
            );
        }
        box_local(
            b.bucket(Bucket::LedAmber),
            c,
            right,
            fwd,
            -0.23,
            0.23,
            v0,
            v1,
            ground + 0.815,
            ground + 0.835,
        );
    }
    // Chamfered granite coping collar, beveled cap, and brushed-steel ridge.
    beveled_box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.33,
        0.33,
        -0.28,
        0.28,
        ground + 0.85,
        ground + 0.93,
        0.045,
    );
    beveled_box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.29,
        0.29,
        -0.24,
        0.24,
        ground + 0.93,
        ground + 0.97,
        0.04,
    );
    beveled_box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -0.08,
        0.08,
        -0.21,
        0.21,
        ground + 0.965,
        ground + 0.995,
        0.02,
    );
}

fn build_bollard(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    // Chamfered dark-granite base plinth.
    beveled_box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.175,
        0.175,
        -0.175,
        0.175,
        base,
        ground + 0.055,
        0.05,
    );
    // Brushed-steel base collar.
    cyl_y(
        b.bucket(Bucket::MetalLight),
        c,
        ground + 0.055,
        ground + 0.115,
        0.145,
        0.132,
        12,
        true,
    );
    // 12-sided tapered dark-granite shaft.
    cyl_y(
        b.bucket(Bucket::Stone),
        c,
        ground + 0.115,
        ground + 0.52,
        0.128,
        0.112,
        12,
        true,
    );
    // Lower brushed-steel reveal ring, subtle warm amber LED band, upper ring.
    cyl_y(
        b.bucket(Bucket::MetalLight),
        c,
        ground + 0.52,
        ground + 0.555,
        0.118,
        0.118,
        12,
        true,
    );
    cyl_y(
        b.bucket(Bucket::LedAmber),
        c,
        ground + 0.555,
        ground + 0.595,
        0.106,
        0.106,
        12,
        false,
    );
    cyl_y(
        b.bucket(Bucket::MetalLight),
        c,
        ground + 0.595,
        ground + 0.635,
        0.118,
        0.114,
        12,
        true,
    );
    // Dark-granite crown neck + beveled brushed-steel dome cap.
    cyl_y(
        b.bucket(Bucket::MetalDark),
        c,
        ground + 0.635,
        ground + 0.71,
        0.112,
        0.105,
        12,
        true,
    );
    cyl_y(
        b.bucket(Bucket::MetalLight),
        c,
        ground + 0.71,
        ground + 0.765,
        0.112,
        0.072,
        12,
        true,
    );
    cyl_y(
        b.bucket(Bucket::MetalLight),
        c,
        ground + 0.765,
        ground + 0.785,
        0.072,
        0.025,
        12,
        true,
    );
}

fn build_planter(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.65,
        0.65,
        -0.36,
        0.36,
        base,
        ground + 0.50,
    );
    box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.69,
        0.69,
        -0.40,
        0.40,
        ground + 0.46,
        ground + 0.58,
    );
    box_local(
        b.bucket(Bucket::Hedge),
        c,
        right,
        fwd,
        -0.56,
        0.56,
        -0.27,
        0.27,
        ground + 0.58,
        ground + 0.92,
    );
}

/// Shared-bike / e-bike frame: two wheels, painted frame, saddle, bars, battery.
fn build_bike(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32, paint: Bucket) {
    let (fwd, right) = frame(yaw);
    for v in [-0.55f32, 0.55] {
        let p = c + fwd * v;
        let center = Vec3::new(p.x, ground + 0.24, p.y);
        let axis = Vec3::new(right.x, 0.0, right.y) * 0.035;
        cylinder(
            b.bucket(Bucket::MetalDark),
            center - axis,
            center + axis,
            0.24,
            0.24,
            8,
            true,
        );
    }
    box_local(
        b.bucket(paint),
        c,
        right,
        fwd,
        -0.10,
        0.10,
        -0.42,
        0.42,
        ground + 0.34,
        ground + 0.68,
    );
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.11,
        0.11,
        -0.40,
        -0.14,
        ground + 0.68,
        ground + 0.78,
    );
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.025,
        0.025,
        0.40,
        0.44,
        ground + 0.68,
        ground + 0.90,
    );
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.24,
        0.24,
        0.40,
        0.46,
        ground + 0.88,
        ground + 0.93,
    );
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.08,
        0.08,
        -0.05,
        0.24,
        ground + 0.42,
        ground + 0.60,
    );
}

fn build_bike_dock(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -1.65,
        1.65,
        -0.09,
        0.09,
        base,
        ground + 0.14,
    );
    for i in 0..5 {
        let u = -1.40 + i as f32 * 0.70;
        box_local(
            b.bucket(Bucket::MetalDark),
            c,
            right,
            fwd,
            u - 0.045,
            u + 0.045,
            -0.06,
            0.06,
            ground + 0.14,
            ground + 0.86,
        );
    }
    for i in [0usize, 2, 4] {
        let u = -1.40 + i as f32 * 0.70;
        let p = c + right * u;
        build_bike(b, p, yaw, ground, Bucket::VehiclePaint);
    }
}

fn build_vending(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32, _variant: u32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    // Stepped chamfered dark-granite base plinth + brushed-steel kick collar.
    beveled_box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.52,
        0.52,
        -0.41,
        0.41,
        base,
        ground + 0.11,
        0.055,
    );
    beveled_box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -0.48,
        0.48,
        -0.37,
        0.37,
        ground + 0.11,
        ground + 0.155,
        0.04,
    );
    // Chamfered dark anodized architectural cabinet body (no bare red box).
    beveled_box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.45,
        0.45,
        -0.34,
        0.34,
        ground + 0.155,
        ground + 1.88,
        0.045,
    );
    // Brushed-steel corner pilasters and horizontal fascia trim bands.
    for u in [-0.435f32, 0.435] {
        box_local(
            b.bucket(Bucket::MetalLight),
            c,
            right,
            fwd,
            u - 0.025,
            u + 0.025,
            -0.352,
            0.352,
            ground + 0.155,
            ground + 1.88,
        );
    }
    for (y0, y1) in [
        (ground + 0.72, ground + 0.76),
        (ground + 1.72, ground + 1.77),
    ] {
        box_local(
            b.bucket(Bucket::MetalLight),
            c,
            right,
            fwd,
            -0.46,
            0.46,
            0.335,
            0.362,
            y0,
            y1,
        );
    }
    // Subtle warm amber indicator header & slim display shelf strips.
    box_local(
        b.bucket(Bucket::LedAmber),
        c,
        right,
        fwd,
        -0.36,
        0.36,
        0.34,
        0.358,
        ground + 1.78,
        ground + 1.82,
    );
    for sy in [ground + 0.96, ground + 1.24, ground + 1.52] {
        box_local(
            b.bucket(Bucket::LedAmber),
            c,
            right,
            fwd,
            -0.34,
            0.34,
            0.34,
            0.355,
            sy,
            sy + 0.025,
        );
    }
    // Brushed-steel dispensing bay frame.
    beveled_box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -0.35,
        0.35,
        0.335,
        0.362,
        ground + 0.25,
        ground + 0.65,
        0.02,
    );
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.31,
        0.31,
        0.355,
        0.368,
        ground + 0.30,
        ground + 0.60,
    );
    // Stepped chamfered dark-granite cornice cap.
    beveled_box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.50,
        0.50,
        -0.39,
        0.39,
        ground + 1.88,
        ground + 1.98,
        0.05,
    );
    beveled_box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -0.46,
        0.46,
        -0.35,
        0.35,
        ground + 1.98,
        ground + 2.02,
        0.04,
    );
}

fn build_stall(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32, variant: u32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    let canopy = if variant % 2 == 0 {
        Bucket::EnamelTeal
    } else {
        Bucket::EnamelCream
    };
    for (u, v) in [
        (-1.05f32, -0.62f32),
        (1.05, -0.62),
        (-1.05, 0.62),
        (1.05, 0.62),
    ] {
        box_local(
            b.bucket(Bucket::MetalDark),
            c,
            right,
            fwd,
            u - 0.035,
            u + 0.035,
            v - 0.035,
            v + 0.035,
            base,
            ground + 2.15,
        );
    }
    box_local(
        b.bucket(Bucket::Timber),
        c,
        right,
        fwd,
        -1.00,
        1.00,
        -0.50,
        0.50,
        ground + 0.55,
        ground + 1.02,
    );
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -1.02,
        1.02,
        -0.52,
        0.52,
        ground + 1.00,
        ground + 1.06,
    );
    box_local(
        b.bucket(Bucket::Timber),
        c,
        right,
        fwd,
        -0.92,
        -0.42,
        -0.22,
        0.24,
        ground + 1.06,
        ground + 1.24,
    );
    box_local(
        b.bucket(canopy),
        c,
        right,
        fwd,
        -1.28,
        1.28,
        -0.82,
        0.82,
        ground + 2.15,
        ground + 2.33,
    );
    box_local(
        b.bucket(canopy),
        c,
        right,
        fwd,
        -1.28,
        1.28,
        0.78,
        0.84,
        ground + 1.95,
        ground + 2.15,
    );
}

fn build_umbrella(b: &mut Buckets, c: Vec2, _yaw: f32, ground: f32, variant: u32) {
    let base = ground - SCATTER_SKIRT_M;
    let canopy = if variant % 2 == 0 {
        Bucket::EnamelCream
    } else {
        Bucket::EnamelTeal
    };
    cyl_y(
        b.bucket(Bucket::Stone),
        c,
        base,
        ground + 0.10,
        0.26,
        0.24,
        8,
        true,
    );
    cyl_y(
        b.bucket(Bucket::Stone),
        c,
        ground + 0.68,
        ground + 0.75,
        0.44,
        0.42,
        10,
        true,
    );
    cyl_y(
        b.bucket(Bucket::MetalLight),
        c,
        base,
        ground + 2.55,
        0.035,
        0.03,
        6,
        false,
    );
    cyl_y(
        b.bucket(canopy),
        c,
        ground + 2.02,
        ground + 2.52,
        1.18,
        0.06,
        8,
        true,
    );
    cyl_y(
        b.bucket(Bucket::MetalDark),
        c,
        ground + 2.52,
        ground + 2.62,
        0.05,
        0.02,
        6,
        true,
    );
}

fn build_utility_box(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.74,
        0.74,
        -0.42,
        0.42,
        base,
        ground + 0.14,
    );
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.64,
        0.64,
        -0.32,
        0.32,
        ground + 0.14,
        ground + 1.50,
    );
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.68,
        0.68,
        -0.36,
        0.36,
        ground + 1.50,
        ground + 1.58,
    );
    box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -0.02,
        0.02,
        0.32,
        0.345,
        ground + 0.24,
        ground + 1.42,
    );
    box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -0.58,
        0.58,
        0.32,
        0.335,
        ground + 1.02,
        ground + 1.06,
    );
}

fn build_cone(b: &mut Buckets, c: Vec2, _yaw: f32, ground: f32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(0.0);
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.19,
        0.19,
        -0.19,
        0.19,
        base,
        ground + 0.05,
    );
    cyl_y(
        b.bucket(Bucket::EnamelOrange),
        c,
        ground + 0.05,
        ground + 0.62,
        0.14,
        0.03,
        8,
        true,
    );
    cyl_y(
        b.bucket(Bucket::EnamelCream),
        c,
        ground + 0.28,
        ground + 0.40,
        0.105,
        0.078,
        8,
        false,
    );
}

fn build_barrier(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    for u in [-0.72f32, 0.72] {
        box_local(
            b.bucket(Bucket::MetalDark),
            c,
            right,
            fwd,
            u - 0.04,
            u + 0.04,
            -0.24,
            0.24,
            base,
            ground + 0.06,
        );
        box_local(
            b.bucket(Bucket::MetalDark),
            c,
            right,
            fwd,
            u - 0.04,
            u + 0.04,
            -0.04,
            0.04,
            ground + 0.06,
            ground + 1.02,
        );
    }
    for (y0, y1) in [
        (ground + 0.78, ground + 1.00),
        (ground + 0.38, ground + 0.52),
    ] {
        box_local(
            b.bucket(Bucket::EnamelRed),
            c,
            right,
            fwd,
            -0.82,
            0.82,
            -0.045,
            0.045,
            y0,
            y1,
        );
        for k in 0..4 {
            let u = -0.62 + k as f32 * 0.42;
            box_local(
                b.bucket(Bucket::EnamelCream),
                c,
                right,
                fwd,
                u - 0.11,
                u + 0.11,
                -0.052,
                0.052,
                y0,
                y1,
            );
        }
    }
}

fn build_sign_stand(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    // Weighted chamfered dark-granite plinth + brushed-steel seat collar.
    beveled_box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.44,
        0.44,
        -0.24,
        0.24,
        base,
        ground + 0.11,
        0.045,
    );
    beveled_box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -0.39,
        0.39,
        -0.19,
        0.19,
        ground + 0.11,
        ground + 0.14,
        0.03,
    );
    // Brushed-steel side uprights and top/bottom frame rails.
    for u in [-0.35f32, 0.35] {
        box_local(
            b.bucket(Bucket::MetalLight),
            c,
            right,
            fwd,
            u - 0.03,
            u + 0.03,
            -0.065,
            0.065,
            ground + 0.14,
            ground + 1.15,
        );
    }
    box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -0.38,
        0.38,
        -0.07,
        0.07,
        ground + 0.25,
        ground + 0.30,
    );
    box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -0.38,
        0.38,
        -0.07,
        0.07,
        ground + 1.09,
        ground + 1.15,
    );
    // Double-sided dark directory core with brushed-steel bezel and subtle
    // warm amber header indicator strip.
    beveled_box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.32,
        0.32,
        -0.045,
        0.045,
        ground + 0.30,
        ground + 1.09,
        0.015,
    );
    box_local(
        b.bucket(Bucket::Timber),
        c,
        right,
        fwd,
        -0.30,
        0.30,
        -0.055,
        0.055,
        ground + 0.31,
        ground + 0.38,
    );
    for side in [-1.0f32, 1.0] {
        let (v0, v1) = if side > 0.0 {
            (0.045, 0.058)
        } else {
            (-0.058, -0.045)
        };
        box_local(
            b.bucket(Bucket::LedAmber),
            c,
            right,
            fwd,
            -0.28,
            0.28,
            v0,
            v1,
            ground + 0.99,
            ground + 1.03,
        );
    }
    // Chamfered brushed-steel cornice cap.
    beveled_box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.41,
        0.41,
        -0.095,
        0.095,
        ground + 1.15,
        ground + 1.21,
        0.03,
    );
}

fn build_neon_board(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32, variant: u32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    let panel = if variant % 2 == 0 {
        Bucket::LedAmber
    } else {
        Bucket::LedRed
    };
    box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.34,
        0.34,
        -0.26,
        0.26,
        base,
        ground + 0.12,
    );
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.035,
        0.035,
        -0.035,
        0.035,
        ground + 0.12,
        ground + 2.95,
    );
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.36,
        0.36,
        -0.06,
        0.06,
        ground + 1.02,
        ground + 2.78,
    );
    box_local(
        b.bucket(panel),
        c,
        right,
        fwd,
        -0.31,
        0.31,
        0.06,
        0.075,
        ground + 1.10,
        ground + 2.70,
    );
    box_local(
        b.bucket(panel),
        c,
        right,
        fwd,
        -0.31,
        0.31,
        -0.075,
        -0.06,
        ground + 1.10,
        ground + 2.70,
    );
    box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.40,
        0.40,
        -0.08,
        0.08,
        ground + 2.78,
        ground + 2.88,
    );
}

fn build_info_totem(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32, _variant: u32) {
    let base = ground - SCATTER_SKIRT_M;
    let (fwd, right) = frame(yaw);
    // Two-tier chamfered dark-granite plinth + brushed-steel reveal collar.
    beveled_box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.50,
        0.50,
        -0.34,
        0.34,
        base,
        ground + 0.15,
        0.07,
    );
    beveled_box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.43,
        0.43,
        -0.27,
        0.27,
        ground + 0.15,
        ground + 0.27,
        0.055,
    );
    beveled_box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -0.38,
        0.38,
        -0.22,
        0.22,
        ground + 0.27,
        ground + 0.32,
        0.04,
    );
    // Chamfered dark-metal monolith core (replaces flat pillar + red LED face).
    beveled_box_local(
        b.bucket(Bucket::MetalDark),
        c,
        right,
        fwd,
        -0.34,
        0.34,
        -0.16,
        0.16,
        ground + 0.32,
        ground + 2.54,
        0.045,
    );
    // Brushed-steel edge pilasters + horizontal bezel dividers.
    for u in [-0.335f32, 0.335] {
        beveled_box_local(
            b.bucket(Bucket::MetalLight),
            c,
            right,
            fwd,
            u - 0.03,
            u + 0.03,
            -0.175,
            0.175,
            ground + 0.32,
            ground + 2.54,
            0.015,
        );
    }
    for (y0, y1) in [
        (ground + 0.72, ground + 0.77),
        (ground + 1.56, ground + 1.60),
        (ground + 2.34, ground + 2.39),
    ] {
        box_local(
            b.bucket(Bucket::MetalLight),
            c,
            right,
            fwd,
            -0.36,
            0.36,
            -0.18,
            0.18,
            y0,
            y1,
        );
    }
    // Subtle warm amber wayfinding indicator strips on both faces (never LedRed).
    for side in [-1.0f32, 1.0] {
        let (v0, v1) = if side > 0.0 {
            (0.16, 0.178)
        } else {
            (-0.178, -0.16)
        };
        // Header strip.
        box_local(
            b.bucket(Bucket::LedAmber),
            c,
            right,
            fwd,
            -0.27,
            0.27,
            v0,
            v1,
            ground + 2.41,
            ground + 2.455,
        );
        // Slim mid-level indicator bar + side vertical accent ticks.
        box_local(
            b.bucket(Bucket::LedAmber),
            c,
            right,
            fwd,
            -0.24,
            0.24,
            v0,
            v1,
            ground + 1.48,
            ground + 1.51,
        );
        for u in [-0.27f32, 0.27] {
            box_local(
                b.bucket(Bucket::LedAmber),
                c,
                right,
                fwd,
                u - 0.016,
                u + 0.016,
                v0,
                v1,
                ground + 0.86,
                ground + 1.38,
            );
        }
    }
    // Stepped chamfered dark-granite cornice cap + brushed-steel crown trim.
    beveled_box_local(
        b.bucket(Bucket::Stone),
        c,
        right,
        fwd,
        -0.41,
        0.41,
        -0.22,
        0.22,
        ground + 2.54,
        ground + 2.64,
        0.055,
    );
    beveled_box_local(
        b.bucket(Bucket::MetalLight),
        c,
        right,
        fwd,
        -0.37,
        0.37,
        -0.18,
        0.18,
        ground + 2.64,
        ground + 2.70,
        0.04,
    );
}

fn build_overhead_cable(b: &mut Buckets, c: Vec2, yaw: f32, ground: f32, variant: u32, span: f32) {
    let (fwd, right) = frame(yaw);
    let span = span.max(4.0);
    let base_h = 5.2 + hash01(variant, 1, 3) * 1.2;
    for cable in 0..3u32 {
        let v = (cable as f32 - 1.0) * 0.42;
        let h = base_h + cable as f32 * 0.18;
        let sag = 0.35 + hash01(variant, cable, 7) * 0.25;
        let mut prev: Option<Vec3> = None;
        for i in 0..=8 {
            let t = i as f32 / 8.0;
            let u = (t - 0.5) * span;
            let y = ground + h - sag * (std::f32::consts::PI * t).sin();
            let p = Vec3::new(
                c.x + right.x * u + fwd.x * v,
                y,
                c.y + right.y * u + fwd.y * v,
            );
            if let Some(q) = prev {
                cylinder(b.bucket(Bucket::MetalDark), q, p, 0.018, 0.018, 4, false);
            }
            prev = Some(p);
        }
        if cable == 0 {
            for (j, t) in [0.28f32, 0.46, 0.64].iter().enumerate() {
                let u = (t - 0.5) * span;
                let y = ground + h - sag * (std::f32::consts::PI * t).sin();
                let pc = Vec2::new(c.x + right.x * u + fwd.x * v, c.y + right.y * u + fwd.y * v);
                let cloth = match (variant as usize + j) % 3 {
                    0 => Bucket::EnamelCream,
                    1 => Bucket::EnamelRed,
                    _ => Bucket::EnamelTeal,
                };
                let hgt = 0.36 + hash01(variant, j as u32, 11) * 0.18;
                box_local(
                    b.bucket(cloth),
                    pc,
                    right,
                    fwd,
                    -0.22,
                    0.22,
                    -0.015,
                    0.015,
                    y - hgt - 0.02,
                    y - 0.02,
                );
            }
        }
    }
}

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

#[allow(clippy::too_many_arguments)]
fn build_prop(
    buckets: &mut Buckets,
    category: PropCategory,
    c: Vec2,
    yaw: f32,
    ground: f32,
    variant: u32,
    span: f32,
) {
    match category {
        PropCategory::Bench => build_bench(buckets, c, yaw, ground),
        PropCategory::Bin => build_bin(buckets, c, yaw, ground),
        PropCategory::Bollard => build_bollard(buckets, c, yaw, ground),
        PropCategory::Planter => build_planter(buckets, c, yaw, ground),
        PropCategory::EbikeCluster => build_bike(buckets, c, yaw, ground, Bucket::VehiclePaint),
        PropCategory::BikeDock => build_bike_dock(buckets, c, yaw, ground),
        PropCategory::VendingMachine => build_vending(buckets, c, yaw, ground, variant),
        PropCategory::Stall => build_stall(buckets, c, yaw, ground, variant),
        PropCategory::Umbrella => build_umbrella(buckets, c, yaw, ground, variant),
        PropCategory::UtilityBox => build_utility_box(buckets, c, yaw, ground),
        PropCategory::Cone => build_cone(buckets, c, yaw, ground),
        PropCategory::Barrier => build_barrier(buckets, c, yaw, ground),
        PropCategory::SignStand => build_sign_stand(buckets, c, yaw, ground),
        PropCategory::OverheadCable => build_overhead_cable(buckets, c, yaw, ground, variant, span),
        PropCategory::NeonBoard => build_neon_board(buckets, c, yaw, ground, variant),
        PropCategory::InfoTotem => build_info_totem(buckets, c, yaw, ground, variant),
    }
}

// ---------------------------------------------------------------------------
// Site exclusion
// ---------------------------------------------------------------------------

/// True when `(x, z)` lies inside any parcel footprint expanded by `pad`.
fn inside_lot(x: f32, z: f32, pad: f32) -> bool {
    geography_cq::lots()
        .chunks
        .iter()
        .flat_map(|chunk| chunk.lots.iter())
        .any(|row| {
            let dx = x - row.center[0];
            let dz = z - row.center[1];
            let (s, c) = (-row.yaw_rad).sin_cos();
            let lx = dx * c - dz * s;
            let lz = dx * s + dz * c;
            lx.abs() < row.size[0] * 0.5 + pad && lz.abs() < row.size[1] * 0.5 + pad
        })
}

fn inside_pit(x: f32, z: f32, margin: f32) -> bool {
    x >= geography_cq::PIT_X0 - margin
        && x <= geography_cq::PIT_X1 + margin
        && z >= geography_cq::PIT_Z0 - margin
        && z <= geography_cq::PIT_Z1 + margin
}

/// True when a scatter prop may not stand at `(x, z)`.
fn site_blocked(x: f32, z: f32, lot_pad: f32) -> bool {
    if !geography_cq::bounds_contain(Vec3::new(x, 0.0, z)) {
        return true;
    }
    if inside_lot(x, z, lot_pad) {
        return true;
    }
    let p = Vec2::new(x, z);
    if p.distance(Vec2::new(
        geography_cq::MONUMENT_X,
        geography_cq::MONUMENT_Z,
    )) < MONUMENT_CLEAR_R_M
    {
        return true;
    }
    if p.distance(Vec2::new(geography_cq::APPLE_X, geography_cq::APPLE_Z))
        < geography_cq::APPLE_PLATFORM_R_M + 5.5
    {
        return true;
    }
    if inside_pit(x, z, 2.5) {
        return true;
    }
    if crate::subway_line1::inside_entrance_well(x, z, 1.6) {
        return true;
    }
    false
}

/// Anchors of the fixed landmark prop clusters already shipped by the plaza
/// builders, so the scatter never double-dresses a spot that is already dense.
fn fixed_plaza_anchors() -> Vec<Vec2> {
    let monument = Vec2::new(geography_cq::MONUMENT_X, geography_cq::MONUMENT_Z);
    let mut anchors = Vec::new();
    for deg in [6.0f32, 48.0, 132.0, 176.0] {
        let angle = deg.to_radians();
        anchors.push(monument + Vec2::new(angle.cos(), angle.sin()) * 35.8);
    }
    for (ox, oz) in [
        (-15.0f32, 16.0f32),
        (16.5, 14.5),
        (-18.0, -15.0),
        (19.0, -12.0),
        (13.5, 22.0),
        (-23.0, 9.0),
        (-14.5, 11.5),
        (24.0, 8.5),
        (-6.0, 29.0),
        (6.0, 29.0),
        (-29.0, -5.0),
        (-29.0, 5.0),
        (29.0, -5.0),
        (29.0, 5.0),
        (-9.0, 26.5),
        (9.0, 26.5),
        (-26.5, 9.0),
        (26.5, -9.0),
        (26.5, 22.0),
        (38.0, 18.0),
    ] {
        anchors.push(monument + Vec2::new(ox, oz));
    }
    anchors
}

// ---------------------------------------------------------------------------
// Placement
// ---------------------------------------------------------------------------

struct Cand {
    category: PropCategory,
    p: Vec2,
    yaw: f32,
    ground: f32,
    spacing: f32,
    variant: u32,
    span: f32,
}

struct Placer {
    buckets: Buckets,
    placed: Vec<PlacedProp>,
    positions: Vec<Vec2>,
    fixed_anchors: Vec<Vec2>,
    plaza_count: usize,
    street_count: usize,
    overhead_count: usize,
}

impl Placer {
    fn new() -> Self {
        Self {
            buckets: Buckets::new(),
            placed: Vec::new(),
            positions: Vec::new(),
            fixed_anchors: fixed_plaza_anchors(),
            plaza_count: 0,
            street_count: 0,
            overhead_count: 0,
        }
    }

    fn can_place(&self, p: Vec2, spacing: f32) -> bool {
        if self
            .fixed_anchors
            .iter()
            .any(|anchor| anchor.distance(p) < 1.6)
        {
            return false;
        }
        self.positions.iter().all(|q| q.distance(p) >= spacing)
    }

    fn try_place(
        &mut self,
        cand: &Cand,
        zone: PropZone,
        section_index: Option<usize>,
        station_m: f32,
    ) -> bool {
        if self.placed.len() >= MAX_SCATTER_PROPS {
            return false;
        }
        if zone == PropZone::Plaza && self.plaza_count >= MAX_PLAZA_PROPS {
            return false;
        }
        if site_blocked(cand.p.x, cand.p.y, 0.35) {
            return false;
        }
        if !self.can_place(cand.p, cand.spacing.max(0.35)) {
            return false;
        }
        build_prop(
            &mut self.buckets,
            cand.category,
            cand.p,
            cand.yaw,
            cand.ground,
            cand.variant,
            cand.span,
        );
        self.placed.push(PlacedProp {
            category: cand.category,
            pos: Vec3::new(cand.p.x, cand.ground, cand.p.y),
            yaw: cand.yaw,
            scale: 1.0,
            zone,
            section_index,
            station_m,
        });
        self.positions.push(cand.p);
        match zone {
            PropZone::Plaza => self.plaza_count += 1,
            PropZone::Street => self.street_count += 1,
            PropZone::Overhead => self.overhead_count += 1,
        }
        true
    }
}

/// Expands a chosen category into one or more candidate props (clusters such as
/// bollard rows, e-bike clusters and bike docks stay coherent under thinning).
#[allow(clippy::too_many_arguments)]
fn expand_category(
    cands: &mut Vec<Cand>,
    category: PropCategory,
    anchor: Vec2,
    outward: Vec2,
    tangent: Vec2,
    ground: f32,
    variant: u32,
) {
    let out_yaw = yaw_of(outward);
    let tan_yaw = yaw_of(tangent);
    match category {
        PropCategory::Bollard => {
            for (i, offset) in [-1.15f32, 0.0, 1.15].iter().enumerate() {
                let p = anchor + tangent * *offset;
                cands.push(Cand {
                    category,
                    p,
                    yaw: out_yaw,
                    ground,
                    spacing: 0.95,
                    variant: variant.wrapping_add(i as u32 * 7),
                    span: 0.0,
                });
            }
        }
        PropCategory::EbikeCluster => {
            let count = 3 + (variant % 2) as usize;
            for i in 0..count {
                // Parked in a row parallel to the kerb, one bike per ~0.58 m.
                let p = anchor + outward * (0.25 + i as f32 * 0.58);
                cands.push(Cand {
                    category,
                    p,
                    yaw: tan_yaw + (hash01(variant, i as u32, 5) - 0.5) * 0.18,
                    ground,
                    spacing: 0.45,
                    variant: variant.wrapping_add(i as u32 * 13),
                    span: 0.0,
                });
            }
        }
        PropCategory::BikeDock => {
            cands.push(Cand {
                category,
                p: anchor,
                // Rail runs along the kerb, bikes stand across it.
                yaw: out_yaw,
                ground,
                spacing: 2.0,
                variant,
                span: 0.0,
            });
        }
        PropCategory::VendingMachine => {
            cands.push(Cand {
                category,
                p: anchor,
                yaw: yaw_of(-outward),
                ground,
                spacing: 1.1,
                variant,
                span: 0.0,
            });
        }
        PropCategory::Stall => {
            cands.push(Cand {
                category,
                p: anchor,
                yaw: out_yaw,
                ground,
                spacing: 2.4,
                variant,
                span: 0.0,
            });
        }
        PropCategory::Bench => {
            cands.push(Cand {
                category,
                p: anchor,
                yaw: out_yaw,
                ground,
                spacing: 1.7,
                variant,
                span: 0.0,
            });
        }
        PropCategory::Planter => {
            cands.push(Cand {
                category,
                p: anchor,
                yaw: out_yaw,
                ground,
                spacing: 1.4,
                variant,
                span: 0.0,
            });
        }
        PropCategory::UtilityBox => {
            cands.push(Cand {
                category,
                p: anchor,
                yaw: out_yaw,
                ground,
                spacing: 1.7,
                variant,
                span: 0.0,
            });
        }
        PropCategory::Barrier => {
            cands.push(Cand {
                category,
                p: anchor,
                yaw: out_yaw,
                ground,
                spacing: 1.8,
                variant,
                span: 0.0,
            });
        }
        PropCategory::SignStand => {
            cands.push(Cand {
                category,
                p: anchor,
                yaw: tan_yaw,
                ground,
                spacing: 1.0,
                variant,
                span: 0.0,
            });
        }
        PropCategory::NeonBoard => {
            cands.push(Cand {
                category,
                p: anchor,
                yaw: tan_yaw,
                ground,
                spacing: 1.1,
                variant,
                span: 0.0,
            });
        }
        PropCategory::Bin
        | PropCategory::Cone
        | PropCategory::Umbrella
        | PropCategory::InfoTotem => {
            cands.push(Cand {
                category,
                p: anchor,
                yaw: out_yaw,
                ground,
                spacing: MIN_SPACING_M,
                variant,
                span: 0.0,
            });
        }
        PropCategory::OverheadCable => {}
    }
}

/// Hero plaza: hashed cells over the Jiefangbei footprint, clustered on the rim.
fn place_plaza(pl: &mut Placer) {
    let (x0, x1, z0, z1) = geography_cq::plaza_rect_m();
    let deck = geography_cq::plaza_walk_y();
    let monument = Vec2::new(geography_cq::MONUMENT_X, geography_cq::MONUMENT_Z);
    let inset = PLAZA_EDGE_INSET_M;
    let cell = PLAZA_CELL_M;
    let nx = ((x1 - x0 - 2.0 * inset) / cell).floor().max(1.0) as i32;
    let nz = ((z1 - z0 - 2.0 * inset) / cell).floor().max(1.0) as i32;

    'plaza: for cz in 0..nz {
        for cx in 0..nx {
            if pl.plaza_count >= MAX_PLAZA_PROPS {
                break 'plaza;
            }
            let (ucx, ucz) = (cx as u32, cz as u32);
            let x = x0 + inset + (cx as f32 + 0.15 + 0.70 * hash01(ucx, ucz, 11)) * cell;
            let z = z0 + inset + (cz as f32 + 0.15 + 0.70 * hash01(ucx, ucz, 12)) * cell;
            let p = Vec2::new(x, z);
            let edge = -geography_cq::plaza_outside_m(x, z);
            let radial = p - monument;
            let radial = if radial.length_squared() > 1e-6 {
                radial.normalize()
            } else {
                Vec2::X
            };
            let tangent = Vec2::new(-radial.y, radial.x);
            let interior = edge > PLAZA_EDGE_BAND_M;
            let roll0 = ihash(ucx, ucz, 13) % 1000;
            if interior {
                if roll0 >= 140 {
                    continue;
                }
            } else if roll0 >= 860 {
                continue;
            }
            let variant = ihash(ucx, ucz, 22);
            let roll = ihash(ucx, ucz, 21) % 1000;
            let mut cands: Vec<Cand> = Vec::new();

            if interior {
                match roll % 3 {
                    0 => {
                        expand_category(
                            &mut cands,
                            PropCategory::Bench,
                            p,
                            radial,
                            tangent,
                            deck,
                            variant,
                        );
                        expand_category(
                            &mut cands,
                            PropCategory::Bin,
                            p + tangent * 1.5,
                            radial,
                            tangent,
                            deck,
                            variant.wrapping_add(3),
                        );
                    }
                    1 => expand_category(
                        &mut cands,
                        PropCategory::Planter,
                        p,
                        radial,
                        tangent,
                        deck,
                        variant,
                    ),
                    _ => expand_category(
                        &mut cands,
                        PropCategory::Bench,
                        p,
                        -radial,
                        tangent,
                        deck,
                        variant,
                    ),
                }
            } else if roll < 180 {
                // Seating cluster: bench + bin (+ optional second bench).
                expand_category(
                    &mut cands,
                    PropCategory::Bench,
                    p,
                    radial,
                    tangent,
                    deck,
                    variant,
                );
                expand_category(
                    &mut cands,
                    PropCategory::Bin,
                    p + tangent * 1.45,
                    radial,
                    tangent,
                    deck,
                    variant.wrapping_add(5),
                );
                if variant % 3 == 0 {
                    expand_category(
                        &mut cands,
                        PropCategory::Bench,
                        p + tangent * 3.0,
                        -radial,
                        tangent,
                        deck,
                        variant.wrapping_add(9),
                    );
                }
            } else if roll < 380 {
                expand_category(
                    &mut cands,
                    PropCategory::Planter,
                    p,
                    radial,
                    tangent,
                    deck,
                    variant,
                );
                expand_category(
                    &mut cands,
                    PropCategory::Bin,
                    p + tangent * 1.25,
                    radial,
                    tangent,
                    deck,
                    variant.wrapping_add(5),
                );
            } else if roll < 450 {
                if edge <= 10.0 {
                    expand_category(
                        &mut cands,
                        PropCategory::InfoTotem,
                        p,
                        -radial,
                        tangent,
                        deck,
                        variant,
                    );
                } else {
                    expand_category(
                        &mut cands,
                        PropCategory::Planter,
                        p,
                        radial,
                        tangent,
                        deck,
                        variant,
                    );
                }
            } else if roll < 560 {
                expand_category(
                    &mut cands,
                    PropCategory::Bin,
                    p,
                    radial,
                    tangent,
                    deck,
                    variant,
                );
                if variant % 2 == 0 {
                    expand_category(
                        &mut cands,
                        PropCategory::Bin,
                        p + tangent * 1.35,
                        radial,
                        tangent,
                        deck,
                        variant.wrapping_add(5),
                    );
                }
            } else if roll < 650 {
                if edge <= 12.0 && variant % 2 == 0 {
                    expand_category(
                        &mut cands,
                        PropCategory::BikeDock,
                        p,
                        radial,
                        tangent,
                        deck,
                        variant,
                    );
                } else {
                    expand_category(
                        &mut cands,
                        PropCategory::EbikeCluster,
                        p - radial * 0.8,
                        radial,
                        tangent,
                        deck,
                        variant,
                    );
                }
            } else if roll < 740 {
                expand_category(
                    &mut cands,
                    PropCategory::Bollard,
                    p,
                    radial,
                    tangent,
                    deck,
                    variant,
                );
            } else if roll < 830 {
                if edge <= 11.0 {
                    expand_category(
                        &mut cands,
                        PropCategory::VendingMachine,
                        p,
                        radial,
                        tangent,
                        deck,
                        variant,
                    );
                } else {
                    expand_category(
                        &mut cands,
                        PropCategory::Planter,
                        p,
                        radial,
                        tangent,
                        deck,
                        variant,
                    );
                }
            } else if roll < 910 {
                expand_category(
                    &mut cands,
                    PropCategory::Umbrella,
                    p,
                    radial,
                    tangent,
                    deck,
                    variant,
                );
                expand_category(
                    &mut cands,
                    PropCategory::SignStand,
                    p + tangent * 1.4,
                    radial,
                    tangent,
                    deck,
                    variant.wrapping_add(5),
                );
            } else if edge <= 9.0 {
                expand_category(
                    &mut cands,
                    PropCategory::Stall,
                    p,
                    radial,
                    tangent,
                    deck,
                    variant,
                );
            } else {
                expand_category(
                    &mut cands,
                    PropCategory::Bench,
                    p,
                    radial,
                    tangent,
                    deck,
                    variant,
                );
            }

            for cand in &cands {
                if pl.plaza_count >= MAX_PLAZA_PROPS {
                    break;
                }
                pl.try_place(cand, PropZone::Plaza, None, 0.0);
            }
        }
    }
}

struct StationPlan {
    station: f32,
    cands: Vec<Cand>,
}

fn street_eligible(section: &Section) -> bool {
    section.layer == 0
        && section.xyz_m.len() >= 2
        && section.length_m() >= 4.0
        && section
            .access
            .iter()
            .any(|access| matches!(access, Access::Walk | Access::Drive))
}

fn section_mid_xz(section: &Section) -> Vec2 {
    let count = section.xyz_m.len().max(1) as f32;
    let mut x = 0.0;
    let mut z = 0.0;
    for point in &section.xyz_m {
        x += point[0];
        z += point[2];
    }
    Vec2::new(x / count, z / count)
}

fn section_in_reach(section: &Section) -> bool {
    let mid = section_mid_xz(section);
    let monument = Vec2::new(geography_cq::MONUMENT_X, geography_cq::MONUMENT_Z);
    if mid.distance(monument) <= STREET_REACH_M {
        return true;
    }
    geography_cq::CQ_LANDMARKS
        .iter()
        .any(|landmark| mid.distance(landmark.center) <= LANDMARK_REACH_M)
}

fn pick_kerb_category(
    district: crate::metamap::schema::DistrictId,
    roll: u32,
    corridor_half: f32,
    drive: bool,
    variant: u32,
) -> PropCategory {
    use crate::metamap::schema::DistrictId;
    let jiefangbei = district == DistrictId::Jiefangbei;
    if jiefangbei {
        match roll {
            0..=109 => PropCategory::Bollard,
            110..=209 => PropCategory::Bin,
            210..=329 => PropCategory::Bench,
            330..=409 => PropCategory::Planter,
            410..=499 if corridor_half >= 3.2 => PropCategory::BikeDock,
            410..=599 => PropCategory::EbikeCluster,
            600..=679 if corridor_half >= 3.2 => PropCategory::VendingMachine,
            600..=739 => PropCategory::UtilityBox,
            740..=779 => PropCategory::Cone,
            780..=819 => PropCategory::Barrier,
            820..=869 => PropCategory::NeonBoard,
            870..=929 => PropCategory::SignStand,
            _ => {
                if drive && variant % 2 == 0 {
                    PropCategory::Bollard
                } else {
                    PropCategory::Planter
                }
            }
        }
    } else {
        match roll {
            0..=99 => PropCategory::Bollard,
            100..=179 => PropCategory::Bin,
            180..=259 => PropCategory::Cone,
            260..=339 => PropCategory::Barrier,
            340..=439 if corridor_half >= 4.0 => PropCategory::Stall,
            340..=539 => PropCategory::Umbrella,
            540..=639 => PropCategory::NeonBoard,
            640..=719 => PropCategory::EbikeCluster,
            720..=779 => PropCategory::SignStand,
            780..=839 => PropCategory::Planter,
            840..=899 if corridor_half >= 3.2 => PropCategory::VendingMachine,
            _ => PropCategory::Bench,
        }
    }
}

fn pick_threshold_category(roll: u32, corridor_half: f32) -> PropCategory {
    if roll < 120 {
        PropCategory::SignStand
    } else if roll < 230 {
        PropCategory::Planter
    } else if roll < 330 {
        PropCategory::Umbrella
    } else if roll < 420 && corridor_half >= 4.2 {
        PropCategory::Stall
    } else if roll < 520 {
        PropCategory::NeonBoard
    } else if roll < 610 && corridor_half >= 3.4 {
        PropCategory::VendingMachine
    } else if roll < 720 {
        PropCategory::Bin
    } else if roll < 800 {
        PropCategory::EbikeCluster
    } else if roll < 880 && corridor_half >= 3.2 {
        PropCategory::BikeDock
    } else {
        PropCategory::Bench
    }
}

fn section_station_plans(
    section: &Section,
    sh: u32,
    tuning: &cq_roads::RoadTuning,
) -> Vec<StationPlan> {
    let length = section.length_m();
    let drive = section.access.contains(&Access::Drive);
    let half_cw = cq_roads::carriageway_width(section) * 0.5;
    let corridor_half = cq_roads::corridor_half_m(section, tuning);
    if corridor_half < 1.25 {
        return Vec::new();
    }
    let rise = cq_roads::pavement_edge_rise_m(section);
    let step = STREET_STATION_STEP_M;
    let offset = hash01(sh, 1, 7) * step;
    if length <= offset + 0.5 {
        return Vec::new();
    }
    let count = ((length - offset) / step).floor() as u32 + 1;
    let mut plans = Vec::with_capacity(count as usize);
    for k in 0..count {
        let local_s = (offset + k as f32 * step).min(length);
        let station = section.station0_m + local_s;
        let Ok(sample) = section.sample(station) else {
            continue;
        };
        let base = Vec3::from_array(sample.xyz);
        let tangent = Vec2::new(sample.tangent[0], sample.tangent[2]).normalize_or_zero();
        let side = Vec2::new(sample.side[0], sample.side[2]).normalize_or_zero();
        if tangent.length_squared() < 0.5 || side.length_squared() < 0.5 {
            continue;
        }
        let center = Vec2::new(base.x, base.z);
        let ground = base.y + rise;
        let mut cands = Vec::new();
        for side_index in 0..2u32 {
            let sign = if side_index == 0 { -1.0 } else { 1.0 };
            let outward = side * sign;
            let salt = 100 + side_index * 53;
            let roll = ihash(sh, k, salt) % 1000;
            let variant = ihash(sh, k, salt + 1);
            let lat = if drive {
                (corridor_half - 0.78).max(half_cw + 0.42)
            } else {
                (corridor_half - 0.55).max(0.30)
            };
            if lat > corridor_half - 0.10 {
                continue;
            }
            let p = center + outward * lat;
            if geography_cq::plaza_outside_m(p.x, p.y) < 0.0 {
                continue;
            }
            let probe = center + outward * (corridor_half + 2.2);
            let probe_far = center + outward * (corridor_half + 5.0);
            let has_lot =
                inside_lot(probe.x, probe.y, 0.0) || inside_lot(probe_far.x, probe_far.y, 0.0);
            if has_lot && roll < 600 {
                let tlat = if drive {
                    (corridor_half - 1.15).max(half_cw + 0.55)
                } else {
                    (corridor_half - 0.85).max(0.35)
                };
                if tlat > corridor_half - 0.05 {
                    continue;
                }
                let tp = center + outward * tlat;
                if geography_cq::plaza_outside_m(tp.x, tp.y) < 0.0 || site_blocked(tp.x, tp.y, 0.32)
                {
                    continue;
                }
                let r2 = ihash(sh, k, salt + 2) % 1000;
                let category = pick_threshold_category(r2, corridor_half);
                expand_category(&mut cands, category, tp, outward, tangent, ground, variant);
            } else if roll < 940 {
                let district = geography_cq::district_of(p.x, p.y);
                let category = pick_kerb_category(district, roll, corridor_half, drive, variant);
                let kp = if category == PropCategory::Bollard && drive {
                    center + outward * (half_cw + 0.55)
                } else {
                    p
                };
                if geography_cq::plaza_outside_m(kp.x, kp.y) < 0.0 || site_blocked(kp.x, kp.y, 0.32)
                {
                    continue;
                }
                expand_category(&mut cands, category, kp, outward, tangent, ground, variant);
            }
        }
        // Overhead cable / laundry runs on narrow streets between the lots.
        if corridor_half <= 8.5 && geography_cq::plaza_outside_m(center.x, center.y) >= 1.0 {
            let oh_roll = ihash(sh, k, 977) % 1000;
            if oh_roll < 190
                && !cands
                    .iter()
                    .any(|c| c.category == PropCategory::OverheadCable)
            {
                let a = center + side * (corridor_half + 2.2);
                let b = center - side * (corridor_half + 2.2);
                let lots_both = inside_lot(a.x, a.y, 0.0) && inside_lot(b.x, b.y, 0.0);
                if (lots_both || corridor_half <= 5.2) && !site_blocked(center.x, center.y, 0.2) {
                    cands.push(Cand {
                        category: PropCategory::OverheadCable,
                        p: center,
                        yaw: yaw_of(tangent),
                        ground,
                        spacing: 2.4,
                        variant: ihash(sh, k, 978),
                        span: 2.0 * corridor_half + 1.4,
                    });
                }
            }
        }
        if !cands.is_empty() {
            plans.push(StationPlan { station, cands });
        }
    }
    plans
}

fn place_streets(pl: &mut Placer, document: &StreetDocument) -> (f32, usize) {
    let eligible: Vec<(usize, &Section)> = document
        .sections
        .iter()
        .enumerate()
        .filter(|(_, section)| street_eligible(section) && section_in_reach(section))
        .collect();
    let total_len: f32 = eligible.iter().map(|(_, s)| s.length_m()).sum();
    if total_len <= 0.0 {
        return (0.0, 0);
    }
    let budget = MAX_SCATTER_PROPS.saturating_sub(pl.placed.len());
    let tuning = cq_roads::RoadTuning::default();
    let mut sections_used = 0usize;
    for (index, section) in eligible {
        if pl.placed.len() >= MAX_SCATTER_PROPS {
            break;
        }
        let len = section.length_m();
        let sh = fnv1a(&section.id);
        let exact = len / total_len * budget as f32;
        let mut quota = exact.floor() as usize;
        if hash01(sh, 0, 991) < exact.fract() {
            quota += 1;
        }
        if quota == 0 {
            continue;
        }
        let plans = section_station_plans(section, sh, &tuning);
        let total_cands: usize = plans.iter().map(|plan| plan.cands.len()).sum();
        if total_cands == 0 {
            continue;
        }
        sections_used += 1;
        let mut acc = 0.0f32;
        let mut taken = 0usize;
        for plan in &plans {
            if pl.placed.len() >= MAX_SCATTER_PROPS {
                break;
            }
            acc += plan.cands.len() as f32 * quota as f32 / total_cands as f32;
            if acc >= 1.0 - 1e-6 && taken < quota {
                acc -= (acc.floor() as usize).max(1) as f32;
                for cand in &plan.cands {
                    if pl.placed.len() >= MAX_SCATTER_PROPS {
                        break;
                    }
                    let zone = if cand.category == PropCategory::OverheadCable {
                        PropZone::Overhead
                    } else {
                        PropZone::Street
                    };
                    if pl.try_place(cand, zone, Some(index), plan.station) {
                        taken += 1;
                    }
                }
            }
        }
    }
    (total_len, sections_used)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn mesh_checksum(mesh: &CpuMesh) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for vertex in &mesh.verts {
            for value in vertex.pos.iter().chain(vertex.normal.iter()) {
                hash ^= u64::from(value.to_bits());
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
        for &index in &mesh.indices {
            hash ^= u64::from(index);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }

    #[test]
    fn scatter_is_deterministic() {
        let first = build_scatter();
        let second = build_scatter();
        assert_eq!(first.placed, second.placed);
        assert_eq!(first.stats, second.stats);
        assert_eq!(first.draws.len(), second.draws.len());
        for (a, b) in first.draws.iter().zip(second.draws.iter()) {
            assert_eq!(a.family, b.family);
            assert_eq!(mesh_checksum(&a.mesh), mesh_checksum(&b.mesh));
        }
    }

    #[test]
    fn scatter_meets_density_targets() {
        let build = build_scatter();
        let stats = &build.stats;
        assert!(!build.placed.is_empty(), "scatter placed nothing");
        assert!(
            stats.total <= MAX_SCATTER_PROPS,
            "scatter {} exceeds cap {}",
            stats.total,
            MAX_SCATTER_PROPS
        );
        assert!(
            stats.total >= 600,
            "scatter only placed {} props; expected a dense district",
            stats.total
        );
        assert!(
            stats.plaza >= 80,
            "plaza only carries {} scatter props (floor 80)",
            stats.plaza
        );
        if crate::city_chunks::cq_street_document().is_some() && stats.street_length_m > 0.0 {
            let per_100m = stats.street as f32 / stats.street_length_m * 100.0;
            assert!(
                per_100m >= 8.0,
                "street density {per_100m:.1} props/100 m below the 8.0 floor"
            );
        }
        for category in PropCategory::ALL {
            assert!(
                stats.by_category[category.index()] > 0,
                "category {} has no placed props",
                category.as_str()
            );
        }
        // Batched output: one merged draw per material bucket, not per prop.
        assert!(
            stats.meshes <= BUCKET_COUNT && stats.meshes >= 6,
            "unexpected merged draw count {}",
            stats.meshes
        );
    }

    #[test]
    fn scatter_props_are_grounded() {
        let build = build_scatter();
        let deck = geography_cq::plaza_walk_y();
        let document = crate::city_chunks::cq_street_document();
        for prop in &build.placed {
            assert!(
                prop.pos.x.is_finite() && prop.pos.y.is_finite() && prop.pos.z.is_finite(),
                "non-finite placement {prop:?}"
            );
            let expected = match prop.zone {
                PropZone::Plaza => deck,
                PropZone::Street | PropZone::Overhead => {
                    let document = document.expect("street document required for street props");
                    let index = prop
                        .section_index
                        .expect("street prop carries its section index");
                    let section = &document.sections[index];
                    let sample = section
                        .sample(prop.station_m)
                        .expect("placed station stays inside its section");
                    sample.xyz[1] + cq_roads::pavement_edge_rise_m(section)
                }
            };
            assert!(
                (prop.pos.y - expected).abs() <= 0.01,
                "{:?} at ({:.1}, {:.1}) grounded at {:.3}, expected {:.3}",
                prop.category,
                prop.pos.x,
                prop.pos.z,
                prop.pos.y,
                expected
            );
        }
    }

    #[test]
    fn scatter_avoids_lots_monument_and_voids() {
        let build = build_scatter();
        let monument = Vec2::new(geography_cq::MONUMENT_X, geography_cq::MONUMENT_Z);
        let apple = Vec2::new(geography_cq::APPLE_X, geography_cq::APPLE_Z);
        for prop in &build.placed {
            let p = Vec2::new(prop.pos.x, prop.pos.z);
            assert!(
                !inside_lot(p.x, p.y, 0.15),
                "{:?} at ({:.1}, {:.1}) sits inside a parcel",
                prop.category,
                p.x,
                p.y
            );
            assert!(
                p.distance(monument) >= MONUMENT_CLEAR_R_M - 1e-3,
                "{:?} at ({:.1}, {:.1}) intrudes on the monument base ring",
                prop.category,
                p.x,
                p.y
            );
            assert!(
                p.distance(apple) >= geography_cq::APPLE_PLATFORM_R_M + 4.0,
                "{:?} at ({:.1}, {:.1}) intrudes on the Apple Store platform",
                prop.category,
                p.x,
                p.y
            );
            assert!(
                !inside_pit(p.x, p.y, 1.5),
                "{:?} at ({:.1}, {:.1}) overhangs the sunken court",
                prop.category,
                p.x,
                p.y
            );
            assert!(
                !crate::subway_line1::inside_entrance_well(p.x, p.y, 1.0),
                "{:?} at ({:.1}, {:.1}) blocks a subway entrance",
                prop.category,
                p.x,
                p.y
            );
        }
    }

    #[test]
    fn scatter_meshes_are_finite_and_use_shipped_pbr_families() {
        let build = build_scatter();
        assert!(!build.draws.is_empty());
        for draw in &build.draws {
            assert!(!draw.mesh.verts.is_empty(), "{} draw is empty", draw.family);
            assert!(
                !draw.mesh.indices.is_empty(),
                "{} draw has no faces",
                draw.family
            );
            assert_eq!(draw.mesh.indices.len() % 3, 0);
            for vertex in &draw.mesh.verts {
                assert!(
                    vertex.pos.iter().all(|value| value.is_finite()),
                    "{} has non-finite position",
                    draw.family
                );
                assert!(
                    vertex.normal.iter().all(|value| value.is_finite()),
                    "{} has non-finite normal",
                    draw.family
                );
                assert!(
                    vertex.uv.iter().all(|value| value.is_finite()),
                    "{} has non-finite uv",
                    draw.family
                );
            }
            for &index in &draw.mesh.indices {
                assert!(
                    (index as usize) < draw.mesh.verts.len(),
                    "{} index {index} out of range",
                    draw.family
                );
            }
            let dir = crate::runtime_paths::asset_path(
                crate::city_chunks::archetypes::prop_texture_dir(draw.family),
            );
            for (kind, names) in [
                ("albedo", &["albedo.jpg", "albedo.png"][..]),
                ("normal", &["normal.jpg", "normal.png"][..]),
                ("roughness", &["rough.jpg", "rough.png"][..]),
            ] {
                assert!(
                    names.iter().any(|name| dir.join(name).is_file()),
                    "{} is missing its {kind} map under {}",
                    draw.family,
                    dir.display()
                );
            }
        }
    }

    #[test]
    fn landmark_props_includes_scatter_output() {
        let scatter = scattered_props();
        assert!(!scatter.is_empty());
        // The orange cone bucket is scatter-only: its family/tint pair proves
        // `landmark_props()` actually appended `scattered_props()`.
        let marker = scatter
            .iter()
            .find(|prop| {
                prop.texture == Some("cq_lamp_enamel")
                    && (prop.tint - Vec3::new(0.95, 0.48, 0.12)).length_squared() < 1e-9
            })
            .expect("scatter cone bucket missing");
        let landmark = geography_cq::landmark_props();
        assert!(
            landmark.iter().any(|prop| {
                prop.texture == marker.texture && (prop.tint - marker.tint).length_squared() < 1e-9
            }),
            "landmark_props() did not include scattered_props()"
        );
    }
}
