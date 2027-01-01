//! v0.2.12 paper-leaf foliage for the 解放碑 square.
//!
//! v0.2.8 described each crown with overlapping low-poly ellipsoid blobs plus a
//! dark inner core. That reads as a solid mass at pedestrian distance, and the
//! roadmap asks for thin leaves with sky between them. This module keeps the
//! v0.2.8 layout — three species, the same fork heights, the same limb and twig
//! counts, the same 19 legacy rows plus the nine strip ginkgos, the same
//! planters, grates, clearances and exclusions — and replaces only the crown
//! primitive:
//!
//! * **法桐 / plane** — broad lobed leaf, 11 m spreading crown;
//! * **香樟 / camphor** — pointed oval evergreen, 8.3 m rounded crown;
//! * **银杏 / ginkgo** — narrow fan-leaf street tree, 7.6 m upright crown.
//!
//! Each terminal twig carries stratified, folded card clusters sampled from the
//! original `cq_leaf_atlas` RGBA sheet (four species rows by four cutout
//! variants). A card is two quads folded around the midrib: the fold gives the
//! paper thickness in silhouette without a solid shell, and the atlas alpha
//! supplies the lobed / pointed / fan outline. Cards are two-sided, so the
//! underside stays visible; there is no camera-facing cross and no ellipsoid at
//! any tier, including the crown interior.
//!
//! Tiers are per tree, not per batch, so a tree at the camera can be near while
//! one across the square is an impostor:
//!
//! | tier | primitive | triangles per plane tree |
//! | --- | --- | --- |
//! | near | leaf and small-cluster cards on terminal twigs | ~1.5 k |
//! | mid | fewer, larger branch-oriented clusters | ~0.5 k |
//! | far | sparse crown silhouette cards, no solid disc | ~0.2 k |
//!
//! The renderer picks the tier from projected size with hysteresis (see
//! `engine_render::lod::LodRegistry::set_hysteresis`), so a camera hovering on a
//! switch distance cannot alternate frames.
//!
//! Beds use a separate low creeping recipe: hedge sprigs laid almost flat over a
//! clipped dark base, never tree cards, and no tree grows through a grate.
//!
//! Only one call connects this module to `geography_cq`:
//! `plaza_foliage(deck)` is appended at the end of `plaza_props`.
//!
//! Destruction: stone planters use `cq_planter_stone` and grates
//! `cq_apple_metal`; both resolve through
//! [`cbd_demolition::for_prop_texture`](crate::city_chunks::cbd_demolition::for_prop_texture)
//! and register as live meshes. Leaf cards stay on the organic carve path
//! (`cq_leaf_atlas`), so a burst tears a local hole but foliage is never a
//! structural shell. Each tree owns its own leaf mesh, so carving one crown
//! cannot turn a whole row invisible.

use std::f32::consts::{FRAC_PI_2, TAU};

use engine_render::mesh::{CpuMesh, Vertex};
use glam::{Vec2, Vec3};

use crate::city_chunks::geography_cq::{
    APPLE_PLATFORM_R_M, APPLE_X, APPLE_Z, MONUMENT_X, MONUMENT_Z, PIT_X0, PIT_X1, PIT_Z0, PIT_Z1,
    PLAZA_DECK_Y, PLAZA_PAVEMENT_LIFT_M, PLAZA_SIZE_X_M, PLAZA_SIZE_Z_M, PropLods, PropMesh,
    chunk_ground_y, terrain_y,
};

/// Actual rendered ground/sidewalk surface height at `(x, z)`, or `None`
/// outside the active Chongqing slice's playable bounds.
///
/// Uses [`terrain_y`] (which blends directly to the reconciled
/// `streets_v012.json` road grade at the kerb), NOT [`chunk_ground_y`] (which
/// returns the minimum OSM node elevation across an entire 128 m chunk — and
/// returns `None` on chunks without road nodes — causing corridor treebeds and
/// props to float, sink, or silently vanish on Chongqing's slopes).
pub fn ground_surface_y(x: f32, z: f32) -> Option<f32> {
    let (lo, hi) = crate::city_chunks::geography_cq::playable_bounds();
    if x < lo.x || x > hi.x || z < lo.z || z > hi.z {
        return None;
    }
    Some(terrain_y(x, z))
}

/// True when `(x, z)` lies on the flat Jiefangbei Monument plaza deck.
fn inside_plaza_deck(x: f32, z: f32) -> bool {
    (x - MONUMENT_X).abs() <= PLAZA_SIZE_X_M * 0.5 && (z - MONUMENT_Z).abs() <= PLAZA_SIZE_Z_M * 0.5
}

/// Samples the rendered ground surface at the centre and all four rotated
/// footprint corners. Returns `(center_y, min_corner_y, max_corner_y)`.
fn footprint_ground_range(centre: Vec2, yaw: f32, half: Vec2) -> (f32, f32, f32) {
    let cy = terrain_y(centre.x, centre.y);
    let mut lo = cy;
    let mut hi = cy;
    for sx in [-half.x, half.x] {
        for sz in [-half.y, half.y] {
            let wp = local_to_world(centre, yaw, Vec2::new(sx, sz));
            let gy = terrain_y(wp.x, wp.y);
            lo = lo.min(gy);
            hi = hi.max(gy);
        }
    }
    (cy, lo, hi)
}

/// UV metres per texture tile for the bark this module emits.
const BARK_TILE_M: f32 = 1.10;
const PLANTER_TILE_M: f32 = 1.30;
const SOIL_TILE_M: f32 = 1.10;
const GRATE_TILE_M: f32 = 0.85;

/// Cutout sheet layout. `tools/make_cq_proc_textures.py` writes this grid into
/// `assets/maps/chongqing_cbd/textures/cq_leaf_atlas`; a test checks the shipped
/// PNG, so the two cannot drift silently.
pub const LEAF_ATLAS_GRID: usize = 4;
/// Species rows of the sheet.
pub const ROW_PLANE: usize = 0;
pub const ROW_CAMPHOR: usize = 1;
pub const ROW_GINKGO: usize = 2;
pub const ROW_HEDGE: usize = 3;
/// Cutout variants inside a row: 0 single leaf, 1 pair, 2 three-leaf sprig,
/// 3 dense spray used by the mid and far tiers.
pub const VARIANT_SINGLE: usize = 0;
pub const VARIANT_PAIR: usize = 1;
pub const VARIANT_SPRIG: usize = 2;
pub const VARIANT_SPRAY: usize = 3;

/// Hysteresis as a fraction of the tier distances: a tier only changes once the
/// camera clears the switch by 14%.
pub const TIER_HYSTERESIS: f32 = 0.14;

/// One of the three street-tree species. The enum is public so a capture or a
/// budget test can count the layout without rebuilding the meshes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Species {
    /// 法桐: large spreading broadleaf, the reference's dominant square tree.
    Plane,
    /// 香樟: medium rounded evergreen.
    Camphor,
    /// 银杏: narrow, upright street tree.
    Ginkgo,
}

impl Species {
    pub const ALL: [Species; 3] = [Species::Plane, Species::Camphor, Species::Ginkgo];

    pub fn label(self) -> &'static str {
        match self {
            Species::Plane => "plane",
            Species::Camphor => "camphor",
            Species::Ginkgo => "ginkgo",
        }
    }

    fn shape(self) -> &'static SpeciesShape {
        match self {
            Species::Plane => &PLANE,
            Species::Camphor => &CAMPHOR,
            Species::Ginkgo => &GINKGO,
        }
    }

    /// Atlas row carrying this species' cutouts.
    pub fn leaf_row(self) -> usize {
        match self {
            Species::Plane => ROW_PLANE,
            Species::Camphor => ROW_CAMPHOR,
            Species::Ginkgo => ROW_GINKGO,
        }
    }

    fn bark_tint(self) -> Vec3 {
        match self {
            // Plane bark is pale and mottled; the tint lifts the shared brown
            // bark family toward the reference's grey-green trunk.
            Species::Plane => Vec3::new(1.24, 1.20, 1.12),
            Species::Camphor => Vec3::new(0.95, 0.89, 0.82),
            Species::Ginkgo => Vec3::new(1.06, 0.98, 0.88),
        }
    }

    fn leaf_tint(self) -> Vec3 {
        match self {
            // Deep humid Chongqing olive-green canopy palette (matches Last Remains).
            Species::Plane => Vec3::new(0.27, 0.38, 0.20),
            Species::Camphor => Vec3::new(0.23, 0.35, 0.18),
            Species::Ginkgo => Vec3::new(0.36, 0.43, 0.21),
        }
    }
}

/// One placed tree, in world XZ metres.
#[derive(Clone, Copy, Debug)]
pub struct TreePlacement {
    pub x: f32,
    pub z: f32,
    pub species: Species,
}

/// The plaza deck these props stand on.
pub fn plaza_deck() -> f32 {
    chunk_ground_y(MONUMENT_X, MONUMENT_Z).unwrap_or(PLAZA_DECK_Y) + PLAZA_PAVEMENT_LIFT_M
}

/// Every tree in the pass: clean boulevard rows lining both sides of
/// Minquan Rd (民权路) and Zourong Rd (邹容路), strictly clear of every hero
/// building, the Monument ring, Apple Store, and GuoTai Mall.
pub fn tree_placements() -> Vec<TreePlacement> {
    let excl: &[(f32, f32, f32)] = &[
        (MONUMENT_X, MONUMENT_Z, 26.0),
        (APPLE_X, APPLE_Z, 15.0),
        (341.0, 667.0, 10.0), // GuoTai Mall entrance
        (324.5, 644.8, 22.5), // Times Square
        (412.0, 688.0, 26.5), // GUCCI / Golden Eagle
        (368.0, 758.0, 27.5), // SE Corner Mall (Rolex/CRD/ABC)
        (298.0, 712.0, 27.0), // Chongbai Mall
        (262.0, 598.0, 32.5), // Metropolitan Plaza
    ];
    let is_clear = |x: f32, z: f32| -> bool {
        excl.iter()
            .all(|&(cx, cz, r)| (x - cx) * (x - cx) + (z - cz) * (z - cz) >= r * r)
    };
    let arms: &[(Vec2, Vec2, f32, f32)] = &[
        // Minquan Rd (NW arm, west of Apple/Monument)
        (Vec2::new(325.9, 682.8), Vec2::new(242.0, 638.0), 10.5, 16.0),
        // Minquan Rd (SE arm, toward Chaotianmen)
        (Vec2::new(380.8, 710.2), Vec2::new(456.0, 756.0), 10.5, 16.0),
        // Zourong Rd (NE arm, between Times Square & GUCCI)
        (Vec2::new(371.0, 671.7), Vec2::new(412.0, 614.0), 10.0, 16.0),
        // Zourong Rd (SW arm, between Chongbai & SE Corner Mall)
        (Vec2::new(337.3, 721.2), Vec2::new(282.0, 811.0), 10.0, 16.0),
    ];
    let mut out = Vec::new();
    let mut idx = 0usize;
    for &(p0, p1, off, step) in arms {
        let d = p1 - p0;
        let len = d.length();
        if len < 1.0 {
            continue;
        }
        let u = d / len;
        let n = Vec2::new(-u.y, u.x);
        let mut t = 6.0f32;
        while t < len - 3.0 {
            for side in [-1.0f32, 1.0] {
                let p = p0 + u * t + n * (off * side);
                if is_clear(p.x, p.y) {
                    let species = match idx % 3 {
                        0 => Species::Camphor,
                        1 => Species::Plane,
                        _ => Species::Ginkgo,
                    };
                    out.push(TreePlacement {
                        x: p.x,
                        z: p.y,
                        species,
                    });
                    idx += 1;
                }
            }
            t += step;
        }
    }
    // North of Jiefangbei -> Hongyadong corridor street trees (Zone 1 Minzu Rd
    // outer curbs, sparse Zone 3/4 Daijiaxiang & Cangbai Rd cliff-edge trees).
    for &(a, b, half_w, zone) in CORRIDOR_SEGS {
        let p0 = Vec2::from(a);
        let p1 = Vec2::from(b);
        let d = p1 - p0;
        let len = d.length();
        if len < 12.0 {
            continue;
        }
        let (off, step, sides): (f32, f32, &[f32]) = match zone {
            1 => (half_w + 1.85, 16.0, &[-1.0, 1.0]),
            3 => (half_w + 2.15, 20.0, &[-1.0, 1.0]),
            4 => (half_w + 2.25, 22.0, &[1.0]),
            _ => continue,
        };
        let u = d / len;
        let n = Vec2::new(-u.y, u.x);
        let mut t = 4.5f32;
        while t < len - 3.5 {
            for &side in sides {
                let p = p0 + u * t + n * (off * side);
                if corridor_prop_clear(p.x, p.y, 1.2) && ground_surface_y(p.x, p.y).is_some() {
                    let species = match (zone, idx % 3) {
                        (1, 0) => Species::Plane,
                        (1, 1) => Species::Camphor,
                        (1, _) => Species::Ginkgo,
                        (3, 0) => Species::Ginkgo,
                        (3, _) => Species::Camphor,
                        _ => Species::Ginkgo,
                    };
                    out.push(TreePlacement {
                        x: p.x,
                        z: p.y,
                        species,
                    });
                    idx += 1;
                }
            }
            t += step;
        }
    }
    out
}

/// Centerlines, road half-widths, and district zones for the north-of-Jiefangbei
/// -> Hongyadong corridor (matched to `streets_v012.json` and the design brief).
const CORRIDOR_SEGS: &[([f32; 2], [f32; 2], f32, u8)] = &[
    // Zone 1: Minzu Rd (民族路, 30 m wide)
    ([371.0, 671.7], [388.1, 647.6], 15.0, 1),
    ([388.1, 647.6], [398.7, 632.5], 15.0, 1),
    ([398.7, 632.5], [440.5, 571.0], 15.0, 1),
    ([440.5, 571.0], [499.9, 492.4], 15.0, 1),
    ([499.9, 492.4], [555.2, 418.4], 15.0, 1),
    // Zone 2: Linjiang Branch Rd (临江支路)
    ([555.2, 418.4], [564.7, 378.1], 5.0, 2),
    ([564.7, 378.1], [550.1, 352.8], 7.0, 2),
    ([550.1, 352.8], [540.8, 336.4], 7.0, 2),
    ([540.8, 336.4], [523.3, 317.4], 7.0, 2),
    ([523.3, 317.4], [501.0, 305.7], 7.0, 2),
    ([501.0, 305.7], [467.4, 297.7], 7.0, 2),
    ([467.4, 297.7], [444.3, 297.7], 7.0, 2),
    ([444.3, 297.7], [424.5, 280.7], 7.0, 2),
    // Zone 3: Cangbai Rd West / Daijiaxiang (沧白路/戴家巷)
    ([424.5, 280.7], [449.0, 255.5], 7.0, 3),
    ([449.0, 255.5], [474.2, 233.6], 7.0, 3),
    ([474.2, 233.6], [508.2, 213.6], 7.0, 3),
    // Zone 4: Cangbai Rd -> Hongyadong 11F (沧白路)
    ([508.2, 213.6], [544.8, 198.0], 7.0, 4),
    ([544.8, 198.0], [597.2, 180.0], 7.0, 4),
];

fn point_to_seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_squared();
    if len_sq < 1e-4 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// Checks hero buildings, monument ring, Art Museum sightline, Hongyadong 12F,
/// Bayu entrance gate, and every corridor carriageway centerline.
fn corridor_prop_clear(x: f32, z: f32, pad: f32) -> bool {
    let excl: &[(f32, f32, f32)] = &[
        (MONUMENT_X, MONUMENT_Z, 26.0),
        (APPLE_X, APPLE_Z, 15.0),
        (341.0, 667.0, 10.0),   // GuoTai Mall entrance
        (324.5, 644.8, 22.5),   // Times Square
        (412.0, 688.0, 26.5),   // GUCCI / Golden Eagle
        (368.0, 758.0, 27.5),   // SE Corner Mall
        (298.0, 712.0, 27.0),   // Chongbai Mall
        (262.0, 598.0, 32.5),   // Metropolitan Plaza
        (307.0, 539.4, 27.0),   // Chongqing Art Museum footprint & core sightline
        (544.84, 147.37, 35.0), // Hongyadong 12F hero
        (544.8, 190.5, 13.0),   // Bayu entrance gate
    ];
    let p = Vec2::new(x, z);
    if excl.iter().any(|&(cx, cz, r)| {
        let rr = r + pad;
        (x - cx) * (x - cx) + (z - cz) * (z - cz) < rr * rr
    }) {
        return false;
    }
    for &(a, b, half_w, _) in CORRIDOR_SEGS {
        if point_to_seg_dist(p, Vec2::from(a), Vec2::from(b)) < half_w + 0.55 {
            return false;
        }
    }
    true
}

/// The two long rows and the east row of the existing square layout.
///
/// Coordinates and clearances are unchanged from the v0.2.7 `plaza_props`
/// loop: rows at 45.4 m / 44.8 m from the monument, an east row at 47.4 m, and
/// a 15.5 m Apple Store / 27 m monument exclusion.
pub fn legacy_rows() -> Vec<TreePlacement> {
    let mut out = Vec::new();
    let mut push = |x: f32, z: f32, species: Species| {
        let to_apple = ((x - APPLE_X).powi(2) + (z - APPLE_Z).powi(2)).sqrt();
        let to_monument = ((x - MONUMENT_X).powi(2) + (z - MONUMENT_Z).powi(2)).sqrt();
        if to_apple < APPLE_PLATFORM_R_M + 4.7 || to_monument < 27.0 {
            return;
        }
        out.push(TreePlacement { x, z, species });
    };
    // Existing south / north rows: eight slots at 13.4 m centres.
    for k in 0..8 {
        let x = MONUMENT_X - 47.0 + k as f32 * 13.4;
        let south = if k % 3 == 0 {
            Species::Camphor
        } else {
            Species::Plane
        };
        let north = if k % 3 == 2 {
            Species::Camphor
        } else {
            Species::Plane
        };
        push(x, MONUMENT_Z - 45.4, south);
        push(x, MONUMENT_Z + 44.8, north);
    }
    // Existing east row: five slots at 15 m centres.
    for k in 0..5 {
        let x = MONUMENT_X + 47.4;
        let z = MONUMENT_Z - 36.0 + k as f32 * 15.0;
        let species = if k % 2 == 0 {
            Species::Camphor
        } else {
            Species::Plane
        };
        push(x, z, species);
    }
    out
}

/// One perimeter planter strip along a square edge.
#[derive(Clone, Copy, Debug)]
struct Strip {
    centre: Vec2,
    yaw: f32,
    half: Vec2,
    tree: bool,
}

/// Perimeter planter strips, inset 2.15 m from each edge so the public
/// footway stays open. Strips that would cross the 国泰 sunken court or the
/// Apple Store platform are omitted.
fn perimeter_strips() -> Vec<Strip> {
    let (px0, px1, pz0, pz1) = plaza_bounds();
    let mut out = Vec::new();
    let half = Vec2::new(4.0, 0.75);
    let pit = (Vec2::new(PIT_X0, PIT_Z0), Vec2::new(PIT_X1, PIT_Z1));
    let apple_half = APPLE_PLATFORM_R_M + 0.4;
    let apple = (
        Vec2::new(APPLE_X - apple_half, APPLE_Z - apple_half),
        Vec2::new(APPLE_X + apple_half, APPLE_Z + apple_half),
    );

    let mut rows = Vec::new();
    // South and north edges: strips run east-west at a fixed z.
    for (index, x) in edge_line(px0 + 8.0, px1 - 8.0, 11.5)
        .into_iter()
        .enumerate()
    {
        rows.push((Vec2::new(x, pz0 + 2.15), 0.0, index));
        rows.push((Vec2::new(x, pz1 - 2.15), 0.0, index));
    }
    // West and east edges: strips run north-south at a fixed x.
    for (index, z) in edge_line(pz0 + 8.0, pz1 - 8.0, 12.0)
        .into_iter()
        .enumerate()
    {
        rows.push((Vec2::new(px0 + 2.15, z), FRAC_PI_2, index + 1));
        rows.push((Vec2::new(px1 - 2.15, z), FRAC_PI_2, index + 1));
    }
    for (centre, yaw, index) in rows {
        let (ex, ez) = rotated_extent(half, yaw);
        if overlaps(centre, ex, ez, pit.0, pit.1, 0.35)
            || overlaps(centre, ex, ez, apple.0, apple.1, 0.0)
        {
            continue;
        }
        out.push(Strip {
            centre,
            yaw,
            half,
            tree: index % 3 == 0,
        });
    }
    out
}

fn strip_trees(strips: &[Strip]) -> Vec<TreePlacement> {
    strips
        .iter()
        .filter(|strip| strip.tree)
        .map(|strip| TreePlacement {
            x: strip.centre.x,
            z: strip.centre.y,
            species: Species::Ginkgo,
        })
        .collect()
}

fn plaza_bounds() -> (f32, f32, f32, f32) {
    (
        MONUMENT_X - PLAZA_SIZE_X_M * 0.5,
        MONUMENT_X + PLAZA_SIZE_X_M * 0.5,
        MONUMENT_Z - PLAZA_SIZE_Z_M * 0.5,
        MONUMENT_Z + PLAZA_SIZE_Z_M * 0.5,
    )
}

/// Evenly spaced positions between `start` and `end`, centred so both ends keep
/// the same margin.
fn edge_line(start: f32, end: f32, spacing: f32) -> Vec<f32> {
    let span = (end - start).max(0.0);
    let count = (span / spacing).floor() as usize + 1;
    let used = (count.saturating_sub(1)) as f32 * spacing;
    let offset = (span - used) * 0.5;
    (0..count)
        .map(|index| start + offset + index as f32 * spacing)
        .collect()
}

fn rotated_extent(half: Vec2, yaw: f32) -> (f32, f32) {
    let (sin, cos) = yaw.sin_cos();
    (
        half.x * cos.abs() + half.y * sin.abs(),
        half.x * sin.abs() + half.y * cos.abs(),
    )
}

fn overlaps(centre: Vec2, ex: f32, ez: f32, min: Vec2, max: Vec2, margin: f32) -> bool {
    centre.x + ex > min.x - margin
        && centre.x - ex < max.x + margin
        && centre.y + ez > min.y - margin
        && centre.y - ez < max.y + margin
}

/// Stable per-tree seed. Derived from the quantised world position and species,
/// not from a list index, so inserting a strip or reordering a row cannot change
/// an existing crown and two chunks that meet at a boundary agree.
pub fn tree_seed(x: f32, z: f32, species: Species) -> u32 {
    let qx = (x * 512.0).round() as i32 as u32;
    let qz = (z * 512.0).round() as i32 as u32;
    let row = species.leaf_row() as u32;
    let mut h = qx.wrapping_mul(0x9E37_79B9)
        ^ qz.wrapping_mul(0x85EB_CA6B)
        ^ row.wrapping_mul(0xC2B2_AE35)
        ^ 0x5EED_1201;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2545_F491);
    h ^= h >> 13;
    h
}

// ---------------------------------------------------------------------------
// Crown build (public so tests and captures can measure one tree)
// ---------------------------------------------------------------------------

/// Three leaf tiers plus the shared bark of one tree, in world space.
pub struct Crown {
    /// Leaf and small-cluster cards on terminal twigs.
    pub near: CpuMesh,
    /// Fewer, larger branch-oriented clusters.
    pub mid: CpuMesh,
    /// Sparse crown silhouette cards.
    pub far: CpuMesh,
    /// Trunk, limbs and twigs.
    pub bark: CpuMesh,
    /// Height of the main fork above the deck.
    pub fork_y: f32,
    /// Crown half-extents (x, y, z) around `crown_centre`.
    pub crown_half: Vec3,
    /// Crown centre above the deck.
    pub crown_centre: f32,
}

/// Builds one tree at `origin` (its base, world space). Deterministic in
/// `(species, seed)`.
pub fn build_tree(species: Species, seed: u32, origin: Vec3) -> Crown {
    let shape = species.shape();
    let mut bark = MeshBuilder::new();
    let mut near = MeshBuilder::new();
    let mut mid = MeshBuilder::new();
    let mut far = MeshBuilder::new();
    let branches = grow_branches(&mut bark, origin, species, seed);
    place_near_tier(&mut near, species, seed, origin, &branches.terminals);
    place_volume_cards(
        &mut near,
        species,
        seed,
        origin,
        &shape.near,
        shape.inner_cards,
        211,
    );
    place_mid_tier(&mut mid, species, seed, origin, &branches.limbs);
    place_volume_cards(
        &mut mid,
        species,
        seed,
        origin,
        &shape.mid,
        shape.mid_fill,
        601,
    );
    place_far_tier(&mut far, species, seed, origin);
    bark.finish(BARK_TILE_M);
    Crown {
        near: near.into_mesh(),
        mid: mid.into_mesh(),
        far: far.into_mesh(),
        bark: bark.into_mesh(),
        fork_y: shape.trunk_split,
        crown_half: Vec3::new(shape.crown.rx, shape.crown.ry, shape.crown.rx),
        crown_centre: shape.crown.y,
    }
}

/// Builds every foliage prop the square draws.
///
/// The caller appends this to `plaza_props`, so the return type is the existing
/// [`PropMesh`] list and the rest of the map build is untouched.
pub fn plaza_foliage(deck: f32) -> Vec<PropMesh> {
    let mut bark = [MeshBuilder::new(), MeshBuilder::new(), MeshBuilder::new()];
    let mut leaf_props = Vec::new();
    let mut planter_stone = MeshBuilder::new();
    let mut soil = MeshBuilder::new();
    let mut grates = MeshBuilder::new();
    let mut beds = MeshBuilder::new();
    let mut bed_base = MeshBuilder::new();

    let add_tree = |tree: &TreePlacement,
                    bark: &mut [MeshBuilder; 3],
                    planter_stone: &mut MeshBuilder,
                    soil: &mut MeshBuilder,
                    grates: &mut MeshBuilder,
                    beds: &mut MeshBuilder,
                    bed_base: &mut MeshBuilder,
                    leaf_props: &mut Vec<PropMesh>| {
        // Keep Jiefangbei plaza-square trees locked to the flat plaza deck;
        // ground outer boulevard arms and all north-of-Jiefangbei corridor
        // trees directly to the rendered `terrain_y` surface.
        let in_plaza = inside_plaza_deck(tree.x, tree.z);
        let tree_deck = if in_plaza {
            deck
        } else {
            ground_surface_y(tree.x, tree.z).unwrap_or(deck)
        };
        let seed = tree_seed(tree.x, tree.z, tree.species);
        let crown = build_tree(tree.species, seed, Vec3::new(tree.x, tree_deck, tree.z));
        bark[tree.species.leaf_row()].append(&crown.bark);
        leaf_props.push(leaf_prop(crown, tree.species));

        // Square planter, grate and shrub corners, unless the 2.9 m planter
        // would clip the sunken court or the Apple Store platform.
        let centre = Vec2::new(tree.x, tree.z);
        if planter_clear(centre, Vec2::new(1.45, 1.45), 0.0) {
            push_planter(
                planter_stone,
                soil,
                centre,
                0.0,
                Vec2::new(1.45, 1.45),
                0.48,
                0.18,
                tree_deck,
            );
            let (_, _, hi_y) = footprint_ground_range(centre, 0.0, Vec2::new(1.45, 1.45));
            let rim_base = if in_plaza {
                tree_deck
            } else {
                tree_deck.max(hi_y - 0.14)
            };
            push_grate(grates, centre, 0.0, 0.40, 0.52, rim_base + 0.44);
            // Clipped creeping bed inside the planter: four low runs with a
            // small opening for the trunk keep the soil covered without ever
            // growing tree cards through the grate.
            // Keep corridor low shrub cards in `corridor_story_props()` so the
            // Jiefangbei plaza `beds` mesh stays bounded to the plaza deck.
            let emit_plaza_bed = in_plaza;
            for (index, (local_centre, half)) in [
                (Vec2::new(0.0, 0.84), Vec2::new(1.06, 0.26)),
                (Vec2::new(0.0, -0.84), Vec2::new(1.06, 0.26)),
                (Vec2::new(0.84, 0.0), Vec2::new(0.26, 0.58)),
                (Vec2::new(-0.84, 0.0), Vec2::new(0.26, 0.58)),
            ]
            .into_iter()
            .enumerate()
            {
                push_box(
                    bed_base,
                    centre,
                    0.0,
                    local_centre,
                    half,
                    rim_base + 0.40,
                    rim_base + 0.66,
                );
                if emit_plaza_bed {
                    push_bed_run(
                        beds,
                        centre,
                        0.0,
                        local_centre,
                        half,
                        rim_base + 0.48,
                        seed ^ (index as u32).wrapping_mul(977),
                        (half.x * 2.0).ceil() as usize * 2,
                    );
                }
            }
        }
    };

    for tree in tree_placements() {
        add_tree(
            &tree,
            &mut bark,
            &mut planter_stone,
            &mut soil,
            &mut grates,
            &mut beds,
            &mut bed_base,
            &mut leaf_props,
        );
    }

    let strips = perimeter_strips();
    for (index, strip) in strips.iter().enumerate() {
        push_planter(
            &mut planter_stone,
            &mut soil,
            strip.centre,
            strip.yaw,
            strip.half,
            0.55,
            0.20,
            deck,
        );
        // Clipped bed along the strip, split around a street tree so the trunk
        // has a clear planting gap.
        if strip.tree {
            for sign in [-1.0f32, 1.0] {
                let local = Vec2::new(sign * 2.10, 0.0);
                let half = Vec2::new(1.55, 0.55);
                push_box(
                    &mut bed_base,
                    strip.centre,
                    strip.yaw,
                    local,
                    half,
                    deck + 0.50,
                    deck + 0.78,
                );
                push_bed_run(
                    &mut beds,
                    strip.centre,
                    strip.yaw,
                    local,
                    half,
                    deck + 0.56,
                    0xBED0_0000 ^ (index as u32).wrapping_mul(2_654_435_761) ^ sign.to_bits(),
                    (half.x * 2.0).ceil() as usize * 2,
                );
            }
        } else {
            let half = Vec2::new(3.65, 0.55);
            push_box(
                &mut bed_base,
                strip.centre,
                strip.yaw,
                Vec2::ZERO,
                half,
                deck + 0.50,
                deck + 0.78,
            );
            push_bed_run(
                &mut beds,
                strip.centre,
                strip.yaw,
                Vec2::ZERO,
                half,
                deck + 0.56,
                0xBED0_0000 ^ (index as u32).wrapping_mul(2_246_822_519),
                (half.x * 2.0).ceil() as usize * 2,
            );
        }
        if strip.tree {
            // Trees are placed exclusively by `tree_placements()` along Minquan
            // and Zourong roads so nothing clips into hero buildings.
            let _ = &mut grates;
        }
    }

    for mesh in bark.iter_mut() {
        mesh.finish(BARK_TILE_M);
    }
    planter_stone.finish(PLANTER_TILE_M);
    soil.finish(SOIL_TILE_M);
    grates.finish(GRATE_TILE_M);
    bed_base.finish(SOIL_TILE_M);
    beds.finish_leaf();

    let mut props = Vec::new();
    for (index, species) in Species::ALL.iter().enumerate() {
        let mut mesh = std::mem::replace(&mut bark[index], MeshBuilder::new());
        mesh.finish(BARK_TILE_M);
        props.push(PropMesh {
            mesh: mesh.into_mesh(),
            texture: Some("cq_tree_bark"),
            colour: [1.0, 1.0, 1.0],
            rough: 0.90,
            metallic: 0.0,
            tint: species.bark_tint(),
            alpha_blend: false,
            cast_shadow: true,
            double_sided: false,
            alpha_test: false,
            lods: None,
        });
    }
    props.extend(leaf_props);
    props.push(PropMesh {
        mesh: planter_stone.into_mesh(),
        texture: Some("cq_planter_stone"),
        colour: [1.0, 1.0, 1.0],
        rough: 0.80,
        metallic: 0.0,
        tint: Vec3::new(0.70, 0.68, 0.64),
        alpha_blend: false,
        cast_shadow: true,
        double_sided: false,
        alpha_test: false,
        lods: None,
    });
    // The soil is a dark terracotta read; it must not cast a shadow through
    // the planter rim.
    props.push(PropMesh {
        mesh: soil.into_mesh(),
        texture: Some("cq_plaza_terracotta"),
        colour: [1.0, 1.0, 1.0],
        rough: 0.95,
        metallic: 0.0,
        tint: Vec3::new(0.36, 0.28, 0.21),
        alpha_blend: false,
        cast_shadow: false,
        double_sided: false,
        alpha_test: false,
        lods: None,
    });
    props.push(PropMesh {
        mesh: grates.into_mesh(),
        texture: Some("cq_apple_metal"),
        colour: [1.0, 1.0, 1.0],
        rough: 0.48,
        metallic: 0.86,
        tint: Vec3::new(0.34, 0.34, 0.35),
        alpha_blend: false,
        cast_shadow: true,
        double_sided: false,
        alpha_test: false,
        lods: None,
    });
    // Bed base: dark clipped mass under the creeping leaf cards. It keeps the
    // existing `cq_plaza_hedge` organic-carve policy alive.
    props.push(PropMesh {
        mesh: bed_base.into_mesh(),
        texture: Some("cq_plaza_hedge"),
        colour: [1.0, 1.0, 1.0],
        rough: 0.90,
        metallic: 0.0,
        tint: Vec3::new(0.30, 0.42, 0.26),
        alpha_blend: false,
        cast_shadow: true,
        double_sided: false,
        alpha_test: false,
        lods: None,
    });
    // Creeping hedge sprigs: low, mostly horizontal cards over the bed base.
    props.push(PropMesh {
        mesh: beds.into_mesh(),
        texture: Some("cq_leaf_atlas"),
        colour: [1.0, 1.0, 1.0],
        rough: 0.72,
        metallic: 0.0,
        // v0.2.20 (W6): humid deep-olive hedge foliage, not bright chartreuse.
        tint: Vec3::new(0.62, 0.84, 0.48),
        alpha_blend: false,
        cast_shadow: true,
        double_sided: true,
        alpha_test: true,
        lods: None,
    });
    // Dense, grounded storytelling props & urban clutter along the corridor
    // north of Jiefangbei -> Hongyadong (kept in separate meshes so plaza bed
    // bounds remain strictly anchored to `deck`).
    props.extend(corridor_story_props());
    props
        .into_iter()
        .filter(|prop| !prop.mesh.indices.is_empty())
        .collect()
}

/// Builds grounded, batched sidewalk storytelling props, architectural clutter,
/// and low planters along the north-of-Jiefangbei -> Hongyadong corridor
/// (inspired by Hitman 3's Chongqing and The Division's NYC).
pub fn corridor_story_props() -> Vec<PropMesh> {
    let mut steel = MeshBuilder::new();
    let mut stone = MeshBuilder::new();
    let mut soil = MeshBuilder::new();
    let mut concrete = MeshBuilder::new();
    let mut timber = MeshBuilder::new();
    let mut awning = MeshBuilder::new();
    let mut red_safety = MeshBuilder::new();
    let mut amber_glow = MeshBuilder::new();
    let mut cyan_glow = MeshBuilder::new();
    let mut hedge_base = MeshBuilder::new();
    let mut hedge_cards = MeshBuilder::new();

    // Helper: grounded bollard with base flange and downward skirt.
    let push_bollard = |out: &mut MeshBuilder, pos: Vec2, y: f32| {
        let (_, lo, _) = footprint_ground_range(pos, 0.0, Vec2::new(0.11, 0.11));
        let y0 = y.min(lo) - 0.12;
        push_box(
            out,
            pos,
            0.0,
            Vec2::ZERO,
            Vec2::new(0.11, 0.11),
            y0,
            y + 0.08,
        );
        push_box(
            out,
            pos,
            0.0,
            Vec2::ZERO,
            Vec2::new(0.068, 0.068),
            y + 0.08,
            y + 0.86,
        );
        push_box(
            out,
            pos,
            0.0,
            Vec2::ZERO,
            Vec2::new(0.075, 0.075),
            y + 0.78,
            y + 0.84,
        );
    };

    // Helper: dark-enamel litter bin with hood and foundation skirt.
    let push_trash_bin = |out: &mut MeshBuilder, pos: Vec2, yaw: f32, y: f32| {
        let (_, lo, _) = footprint_ground_range(pos, yaw, Vec2::new(0.25, 0.25));
        let y0 = y.min(lo) - 0.14;
        push_box(
            out,
            pos,
            yaw,
            Vec2::ZERO,
            Vec2::new(0.22, 0.22),
            y0,
            y + 0.68,
        );
        push_box(
            out,
            pos,
            yaw,
            Vec2::ZERO,
            Vec2::new(0.25, 0.25),
            y + 0.68,
            y + 0.76,
        );
        push_box(
            out,
            pos,
            yaw,
            Vec2::new(0.0, 0.18),
            Vec2::new(0.24, 0.04),
            y + 0.76,
            y + 0.90,
        );
        push_box(
            out,
            pos,
            yaw,
            Vec2::ZERO,
            Vec2::new(0.25, 0.25),
            y + 0.90,
            y + 0.95,
        );
    };

    // Helper: utility / traffic control junction cabinet (The Division NYC).
    let push_utility_box = |metal: &mut MeshBuilder,
                            beacon: &mut MeshBuilder,
                            pos: Vec2,
                            yaw: f32,
                            y: f32,
                            lit: bool| {
        let (_, lo, _) = footprint_ground_range(pos, yaw, Vec2::new(0.42, 0.27));
        let y0 = y.min(lo) - 0.20;
        // Concrete plinth skirt grounded into sloped sidewalk.
        push_box(
            metal,
            pos,
            yaw,
            Vec2::ZERO,
            Vec2::new(0.42, 0.27),
            y0,
            y + 0.14,
        );
        // Cabinet body.
        push_box(
            metal,
            pos,
            yaw,
            Vec2::ZERO,
            Vec2::new(0.39, 0.24),
            y + 0.14,
            y + 1.34,
        );
        // Sloped/overhanging rain cap.
        push_box(
            metal,
            pos,
            yaw,
            Vec2::ZERO,
            Vec2::new(0.43, 0.28),
            y + 1.34,
            y + 1.42,
        );
        // Cool status indicator strip on front face for Hitman 3 contrast.
        if lit {
            push_box(
                beacon,
                pos,
                yaw,
                Vec2::new(0.0, -0.255),
                Vec2::new(0.11, 0.015),
                y + 1.08,
                y + 1.15,
            );
        }
    };

    // Helper: timber-slat street bench with individually grounded steel legs.
    let push_bench =
        |metal: &mut MeshBuilder, wood: &mut MeshBuilder, pos: Vec2, yaw: f32, y: f32| {
            for sx in [-0.72f32, 0.72] {
                let leg_wp = local_to_world(pos, yaw, Vec2::new(sx, 0.0));
                let leg_y = terrain_y(leg_wp.x, leg_wp.y);
                let y0 = y.min(leg_y) - 0.14;
                push_box(
                    metal,
                    pos,
                    yaw,
                    Vec2::new(sx, 0.0),
                    Vec2::new(0.05, 0.24),
                    y0,
                    y + 0.42,
                );
                push_box(
                    metal,
                    pos,
                    yaw,
                    Vec2::new(sx, 0.22),
                    Vec2::new(0.05, 0.04),
                    y + 0.42,
                    y + 0.84,
                );
            }
            // Seat slats.
            push_box(
                wood,
                pos,
                yaw,
                Vec2::new(0.0, -0.02),
                Vec2::new(0.92, 0.24),
                y + 0.42,
                y + 0.48,
            );
            // Backrest.
            push_box(
                wood,
                pos,
                yaw,
                Vec2::new(0.0, 0.20),
                Vec2::new(0.92, 0.04),
                y + 0.62,
                y + 0.82,
            );
        };

    // Helper: stepped concrete Jersey barrier with red/amber top reflector.
    let push_barrier =
        |conc: &mut MeshBuilder, red: &mut MeshBuilder, pos: Vec2, yaw: f32, y: f32| {
            let (_, lo, _) = footprint_ground_range(pos, yaw, Vec2::new(0.82, 0.29));
            let y0 = y.min(lo) - 0.18;
            push_box(
                conc,
                pos,
                yaw,
                Vec2::ZERO,
                Vec2::new(0.82, 0.29),
                y0,
                y + 0.24,
            );
            push_box(
                conc,
                pos,
                yaw,
                Vec2::ZERO,
                Vec2::new(0.80, 0.16),
                y + 0.24,
                y + 0.82,
            );
            push_box(
                red,
                pos,
                yaw,
                Vec2::ZERO,
                Vec2::new(0.76, 0.05),
                y + 0.82,
                y + 0.90,
            );
        };

    // Helper: traffic cone (base + tapered square tiers).
    let push_cone = |red: &mut MeshBuilder, conc: &mut MeshBuilder, pos: Vec2, y: f32| {
        let (_, lo, _) = footprint_ground_range(pos, 0.0, Vec2::new(0.19, 0.19));
        let y0 = y.min(lo) - 0.08;
        push_box(
            conc,
            pos,
            0.0,
            Vec2::ZERO,
            Vec2::new(0.19, 0.19),
            y0,
            y + 0.05,
        );
        push_box(
            red,
            pos,
            0.0,
            Vec2::ZERO,
            Vec2::new(0.14, 0.14),
            y + 0.05,
            y + 0.30,
        );
        push_box(
            conc,
            pos,
            0.0,
            Vec2::ZERO,
            Vec2::new(0.10, 0.10),
            y + 0.30,
            y + 0.42,
        );
        push_box(
            red,
            pos,
            0.0,
            Vec2::ZERO,
            Vec2::new(0.065, 0.065),
            y + 0.42,
            y + 0.68,
        );
    };

    // Helper: noodle-stall / snack-stand micro-cluster (Hitman 3 Chongqing).
    let push_noodle_stall = |metal: &mut MeshBuilder,
                             wood: &mut MeshBuilder,
                             canvas: &mut MeshBuilder,
                             glow: &mut MeshBuilder,
                             red: &mut MeshBuilder,
                             pos: Vec2,
                             yaw: f32,
                             y: f32| {
        let (_, lo, _) = footprint_ground_range(pos, yaw, Vec2::new(0.90, 0.42));
        let y0 = y.min(lo) - 0.20;
        // Cart base & warm counter top.
        push_box(
            metal,
            pos,
            yaw,
            Vec2::ZERO,
            Vec2::new(0.84, 0.36),
            y0,
            y + 0.82,
        );
        push_box(
            wood,
            pos,
            yaw,
            Vec2::ZERO,
            Vec2::new(0.90, 0.42),
            y + 0.82,
            y + 0.90,
        );
        // Canopy posts.
        for sx in [-0.82f32, 0.82] {
            for sz in [-0.36f32, 0.36] {
                push_box(
                    metal,
                    pos,
                    yaw,
                    Vec2::new(sx, sz),
                    Vec2::new(0.03, 0.03),
                    y + 0.88,
                    y + 2.38,
                );
            }
        }
        // Overhead awning canopy.
        push_box(
            canvas,
            pos,
            yaw,
            Vec2::ZERO,
            Vec2::new(1.02, 0.58),
            y + 2.34,
            y + 2.46,
        );
        // Two warm hanging lanterns under the canopy.
        for lx in [-0.52f32, 0.52] {
            push_box(
                glow,
                pos,
                yaw,
                Vec2::new(lx, -0.44),
                Vec2::new(0.11, 0.11),
                y + 1.98,
                y + 2.26,
            );
            push_box(
                red,
                pos,
                yaw,
                Vec2::new(lx, -0.44),
                Vec2::new(0.07, 0.07),
                y + 2.26,
                y + 2.32,
            );
        }
        // Low folding stools & blue/red storage crate beside the cart.
        for (ox, oz) in [(-0.52f32, -0.78f32), (0.42, -0.74), (1.18, 0.05)] {
            let wp = local_to_world(pos, yaw, Vec2::new(ox, oz));
            let sy = ground_surface_y(wp.x, wp.y).unwrap_or(y);
            let (_, slo, _) = footprint_ground_range(wp, yaw, Vec2::new(0.18, 0.18));
            let sy0 = sy.min(slo) - 0.08;
            if ox < 1.0 {
                push_box(
                    metal,
                    wp,
                    yaw,
                    Vec2::ZERO,
                    Vec2::new(0.14, 0.14),
                    sy0,
                    sy + 0.38,
                );
                push_box(
                    red,
                    wp,
                    yaw,
                    Vec2::ZERO,
                    Vec2::new(0.16, 0.16),
                    sy + 0.38,
                    sy + 0.44,
                );
            } else {
                // Side storage crate.
                push_box(
                    wood,
                    wp,
                    yaw,
                    Vec2::ZERO,
                    Vec2::new(0.24, 0.18),
                    sy0,
                    sy + 0.32,
                );
            }
        }
    };

    // Helper: café / night-market patio umbrella with grounded base weight.
    let push_umbrella = |metal: &mut MeshBuilder,
                         conc: &mut MeshBuilder,
                         canvas: &mut MeshBuilder,
                         pos: Vec2,
                         yaw: f32,
                         y: f32| {
        let (_, lo, _) = footprint_ground_range(pos, yaw, Vec2::new(0.24, 0.24));
        let y0 = y.min(lo) - 0.14;
        push_box(
            conc,
            pos,
            yaw,
            Vec2::ZERO,
            Vec2::new(0.22, 0.22),
            y0,
            y + 0.12,
        );
        push_box(
            metal,
            pos,
            yaw,
            Vec2::ZERO,
            Vec2::new(0.035, 0.035),
            y + 0.10,
            y + 2.38,
        );
        // Lean crossed canopy silhouette.
        push_box(
            canvas,
            pos,
            yaw,
            Vec2::ZERO,
            Vec2::new(1.05, 1.05),
            y + 2.26,
            y + 2.36,
        );
        push_box(
            canvas,
            pos,
            yaw + std::f32::consts::FRAC_PI_4,
            Vec2::ZERO,
            Vec2::new(0.78, 0.78),
            y + 2.36,
            y + 2.46,
        );
    };

    // Helper: compact Chongqing CBD news/drink kiosk grounded with skirt.
    let push_kiosk = |metal: &mut MeshBuilder,
                      canvas: &mut MeshBuilder,
                      glow: &mut MeshBuilder,
                      pos: Vec2,
                      yaw: f32,
                      y: f32| {
        let (_, lo, _) = footprint_ground_range(pos, yaw, Vec2::new(1.05, 0.68));
        let y0 = y.min(lo) - 0.20;
        push_box(
            metal,
            pos,
            yaw,
            Vec2::ZERO,
            Vec2::new(1.00, 0.62),
            y0,
            y + 2.42,
        );
        // Warm illuminated counter window facing the street.
        push_box(
            glow,
            pos,
            yaw,
            Vec2::new(0.0, -0.635),
            Vec2::new(0.76, 0.02),
            y + 1.04,
            y + 1.92,
        );
        // Overhanging rain awning.
        push_box(
            canvas,
            pos,
            yaw,
            Vec2::new(0.0, -0.18),
            Vec2::new(1.16, 0.84),
            y + 2.38,
            y + 2.50,
        );
    };

    // Helper: corridor lamp bracket pole (single-arm mast overhanging sidewalk edge).
    let push_lamp_bracket =
        |metal: &mut MeshBuilder, glow: &mut MeshBuilder, pos: Vec2, yaw: f32, y: f32| {
            let (_, lo, _) = footprint_ground_range(pos, yaw, Vec2::new(0.12, 0.12));
            let y0 = y.min(lo) - 0.22;
            push_box(
                metal,
                pos,
                yaw,
                Vec2::ZERO,
                Vec2::new(0.09, 0.09),
                y0,
                y + 4.85,
            );
            push_box(
                metal,
                pos,
                yaw,
                Vec2::new(0.0, 0.65),
                Vec2::new(0.045, 0.68),
                y + 4.72,
                y + 4.82,
            );
            push_box(
                glow,
                pos,
                yaw,
                Vec2::new(0.0, 1.24),
                Vec2::new(0.14, 0.22),
                y + 4.60,
                y + 4.72,
            );
        };

    // Helper: cliffside steel guardrail segment between two world points.
    let push_rail_span = |metal: &mut MeshBuilder, a: Vec2, b: Vec2| {
        let delta = b - a;
        let len = delta.length();
        if len < 0.8 {
            return;
        }
        let yaw = delta.y.atan2(delta.x);
        let posts = ((len / 2.2).ceil() as usize).max(2);
        let mut prev: Option<(Vec2, f32)> = None;
        for i in 0..=posts {
            let t = i as f32 / posts as f32;
            let p = a + delta * t;
            let Some(gy) = ground_surface_y(p.x, p.y) else {
                prev = None;
                continue;
            };
            push_box(
                metal,
                p,
                yaw,
                Vec2::ZERO,
                Vec2::new(0.045, 0.045),
                gy - 0.22,
                gy + 1.06,
            );
            if let Some((pa, ay)) = prev {
                let mid = (pa + p) * 0.5;
                let my = (ay + gy) * 0.5;
                let span_half = pa.distance(p) * 0.5;
                let seg_yaw = (p.y - pa.y).atan2(p.x - pa.x);
                push_box(
                    metal,
                    mid,
                    seg_yaw,
                    Vec2::ZERO,
                    Vec2::new(span_half, 0.038),
                    my + 0.98,
                    my + 1.06,
                );
                push_box(
                    metal,
                    mid,
                    seg_yaw,
                    Vec2::ZERO,
                    Vec2::new(span_half, 0.028),
                    my + 0.50,
                    my + 0.56,
                );
            }
            prev = Some((p, gy));
        }
    };

    // Walk corridor segments using staggered stations so we enrich — never
    // overlap — the midpoint props emitted by `jiefangbei_hongyadong_corridor()`.
    let mut seq = 0u32;
    for &(a_arr, b_arr, half_w, zone) in CORRIDOR_SEGS {
        let a = Vec2::from(a_arr);
        let b = Vec2::from(b_arr);
        let delta = b - a;
        let len = delta.length();
        if len < 4.0 {
            continue;
        }
        let fwd = delta / len;
        let right = Vec2::new(-fwd.y, fwd.x);
        let yaw = fwd.y.atan2(fwd.x);
        let step = match zone {
            1 => 8.5,
            2 => 8.0,
            3 => 8.5,
            _ => 8.0,
        };
        let mut s = 3.0f32;
        while s < len - 2.0 {
            seq = seq.wrapping_add(1);
            for side in [-1.0f32, 1.0] {
                let curb_off = half_w + if zone == 1 { 1.15 } else { 1.35 };
                let p = a + fwd * s + right * (side * curb_off);
                if !corridor_prop_clear(p.x, p.y, 0.6) {
                    continue;
                }
                let Some(gy) = ground_surface_y(p.x, p.y) else {
                    continue;
                };
                let face_in = if side > 0.0 {
                    yaw + std::f32::consts::PI
                } else {
                    yaw
                };
                match zone {
                    1 => {
                        match seq % 6 {
                            0 => {
                                // Paired curb bollards + litter bin.
                                push_bollard(&mut steel, p - fwd * 0.9, gy);
                                push_bollard(&mut steel, p + fwd * 0.9, gy);
                                let bp = p + fwd * 1.9;
                                if let Some(by) = ground_surface_y(bp.x, bp.y) {
                                    push_trash_bin(&mut steel, bp, face_in, by);
                                }
                            }
                            1 => {
                                // Low granite planter with clipped creeping shrub.
                                let half = Vec2::new(1.55, 0.56);
                                push_planter(&mut stone, &mut soil, p, yaw, half, 0.48, 0.14, gy);
                                let (_, _, hi) = footprint_ground_range(p, yaw, half);
                                let rim_base = gy.max(hi - 0.14);
                                let hedge_half = Vec2::new(1.30, 0.36);
                                push_box(
                                    &mut hedge_base,
                                    p,
                                    yaw,
                                    Vec2::ZERO,
                                    hedge_half,
                                    rim_base + 0.42,
                                    rim_base + 0.68,
                                );
                                push_bed_run(
                                    &mut hedge_cards,
                                    p,
                                    yaw,
                                    Vec2::ZERO,
                                    hedge_half,
                                    rim_base + 0.48,
                                    tree_seed(p.x, p.y, Species::Camphor) ^ seq,
                                    7,
                                );
                            }
                            2 => {
                                // Street bench + flanking litter bin.
                                push_bench(&mut steel, &mut timber, p, face_in, gy);
                                let bp = p + fwd * 1.5;
                                if let Some(by) = ground_surface_y(bp.x, bp.y) {
                                    push_trash_bin(&mut steel, bp, face_in, by);
                                }
                            }
                            3 => {
                                // Utility/traffic junction cabinet with cool cyan LED.
                                push_utility_box(&mut steel, &mut cyan_glow, p, face_in, gy, true);
                                let kp = p + right * (side * 1.25);
                                if side > 0.0 && corridor_prop_clear(kp.x, kp.y, 0.8) {
                                    if let Some(ky) = ground_surface_y(kp.x, kp.y) {
                                        push_kiosk(
                                            &mut steel,
                                            &mut awning,
                                            &mut amber_glow,
                                            kp,
                                            face_in,
                                            ky,
                                        );
                                    }
                                }
                            }
                            4 => {
                                // Overhead lamp bracket facing the carriageway.
                                push_lamp_bracket(&mut steel, &mut amber_glow, p, face_in, gy);
                            }
                            _ => {
                                // Secondary Minzu Rd planter bed for lush CBD rhythm.
                                let half = Vec2::new(1.35, 0.52);
                                push_planter(&mut stone, &mut soil, p, yaw, half, 0.46, 0.14, gy);
                                let (_, _, hi) = footprint_ground_range(p, yaw, half);
                                let rim_base = gy.max(hi - 0.14);
                                let hedge_half = Vec2::new(1.10, 0.34);
                                push_box(
                                    &mut hedge_base,
                                    p,
                                    yaw,
                                    Vec2::ZERO,
                                    hedge_half,
                                    rim_base + 0.40,
                                    rim_base + 0.66,
                                );
                                push_bed_run(
                                    &mut hedge_cards,
                                    p,
                                    yaw,
                                    Vec2::ZERO,
                                    hedge_half,
                                    rim_base + 0.46,
                                    tree_seed(p.x, p.y, Species::Plane) ^ seq,
                                    6,
                                );
                            }
                        }
                    }
                    2 => {
                        match seq % 4 {
                            0 => {
                                // Hitman 3 CQ noodle-stall micro-cluster (outer shop edge).
                                let sp = a + fwd * s + right * (side * (half_w + 1.85));
                                if corridor_prop_clear(sp.x, sp.y, 0.5) {
                                    if let Some(sy) = ground_surface_y(sp.x, sp.y) {
                                        push_noodle_stall(
                                            &mut steel,
                                            &mut timber,
                                            &mut awning,
                                            &mut amber_glow,
                                            &mut red_safety,
                                            sp,
                                            face_in,
                                            sy,
                                        );
                                    }
                                }
                            }
                            1 => {
                                // Concrete Jersey barrier + twin traffic cones at bend.
                                push_barrier(&mut concrete, &mut red_safety, p, yaw, gy);
                                let c1 = p + fwd * 1.15;
                                let c2 = p - fwd * 1.15;
                                if let Some(cy) = ground_surface_y(c1.x, c1.y) {
                                    push_cone(&mut red_safety, &mut concrete, c1, cy);
                                }
                                if let Some(cy) = ground_surface_y(c2.x, c2.y) {
                                    push_cone(&mut red_safety, &mut concrete, c2, cy);
                                }
                            }
                            2 => {
                                // Utility junction box + litter bin + umbrella cluster.
                                push_utility_box(&mut steel, &mut cyan_glow, p, face_in, gy, false);
                                let bp = p + fwd * 1.05;
                                if let Some(by) = ground_surface_y(bp.x, bp.y) {
                                    push_trash_bin(&mut steel, bp, face_in, by);
                                }
                                let up = p - fwd * 1.35 + right * (side * 0.65);
                                if corridor_prop_clear(up.x, up.y, 0.5) {
                                    if let Some(uy) = ground_surface_y(up.x, up.y) {
                                        push_umbrella(
                                            &mut steel,
                                            &mut concrete,
                                            &mut awning,
                                            up,
                                            face_in,
                                            uy,
                                        );
                                    }
                                }
                            }
                            _ => {
                                push_bollard(&mut steel, p - fwd * 0.75, gy);
                                push_bollard(&mut steel, p + fwd * 0.75, gy);
                                push_lamp_bracket(&mut steel, &mut amber_glow, p, face_in, gy);
                            }
                        }
                    }
                    3 => {
                        match seq % 4 {
                            0 => {
                                // Cliffside Daijiaxiang viewing bench + café umbrella + bin.
                                push_bench(&mut steel, &mut timber, p, face_in, gy);
                                let bp = p + fwd * 1.4;
                                if let Some(by) = ground_surface_y(bp.x, bp.y) {
                                    push_trash_bin(&mut steel, bp, face_in, by);
                                }
                                if side > 0.0 {
                                    let up = p - fwd * 1.5;
                                    if corridor_prop_clear(up.x, up.y, 0.5) {
                                        if let Some(uy) = ground_surface_y(up.x, up.y) {
                                            push_umbrella(
                                                &mut steel,
                                                &mut concrete,
                                                &mut awning,
                                                up,
                                                face_in,
                                                uy,
                                            );
                                        }
                                    }
                                }
                            }
                            1 => {
                                push_bollard(&mut steel, p, gy);
                                push_lamp_bracket(
                                    &mut steel,
                                    &mut amber_glow,
                                    p + fwd * 0.9,
                                    face_in,
                                    gy,
                                );
                            }
                            2 => {
                                let half = Vec2::new(1.15, 0.48);
                                push_planter(&mut stone, &mut soil, p, yaw, half, 0.46, 0.14, gy);
                                let (_, _, hi) = footprint_ground_range(p, yaw, half);
                                let rim_base = gy.max(hi - 0.14);
                                let hedge_half = Vec2::new(0.92, 0.30);
                                push_box(
                                    &mut hedge_base,
                                    p,
                                    yaw,
                                    Vec2::ZERO,
                                    hedge_half,
                                    rim_base + 0.40,
                                    rim_base + 0.65,
                                );
                                push_bed_run(
                                    &mut hedge_cards,
                                    p,
                                    yaw,
                                    Vec2::ZERO,
                                    hedge_half,
                                    rim_base + 0.46,
                                    tree_seed(p.x, p.y, Species::Ginkgo) ^ seq,
                                    5,
                                );
                            }
                            _ => {
                                push_utility_box(&mut steel, &mut cyan_glow, p, face_in, gy, true);
                            }
                        }
                    }
                    _ => {
                        // Zone 4: Cangbai Rd -> Hongyadong 11F night-market approach.
                        match seq % 3 {
                            0 if side > 0.0 => {
                                let sp = a + fwd * s + right * (side * (half_w + 1.85));
                                if corridor_prop_clear(sp.x, sp.y, 0.5) {
                                    if let Some(sy) = ground_surface_y(sp.x, sp.y) {
                                        push_noodle_stall(
                                            &mut steel,
                                            &mut timber,
                                            &mut awning,
                                            &mut amber_glow,
                                            &mut red_safety,
                                            sp,
                                            face_in,
                                            sy,
                                        );
                                    }
                                }
                            }
                            0 => {
                                // River-side café umbrella / stall shelter.
                                push_umbrella(
                                    &mut steel,
                                    &mut concrete,
                                    &mut awning,
                                    p,
                                    face_in,
                                    gy,
                                );
                            }
                            1 => {
                                push_bollard(&mut steel, p - fwd * 0.8, gy);
                                push_bollard(&mut steel, p + fwd * 0.8, gy);
                                push_trash_bin(&mut steel, p, face_in, gy);
                            }
                            _ => {
                                push_lamp_bracket(&mut steel, &mut amber_glow, p, face_in, gy);
                            }
                        }
                    }
                }
            }
            s += step;
        }

        // Cliffside guardrails along the north (river-facing, side = -1) edge of
        // Zone 3 Daijiaxiang & Zone 4 Cangbai Rd (skipping Bayu gate opening).
        if zone == 3 || zone == 4 {
            let rail_off = -(half_w + 1.55);
            let r0 = a + right * rail_off;
            let r1 = b + right * rail_off;
            let mid = (r0 + r1) * 0.5;
            if corridor_prop_clear(mid.x, mid.y, 0.0) {
                push_rail_span(&mut steel, r0, r1);
            }
        }
    }

    // Art Museum forecourt edge planters (east/NE edge facing Minzu Rd — keeps
    // the building itself and central sightline completely open).
    for (px, pz, yaw) in [
        (334.5, 545.0, -0.58f32),
        (338.2, 536.0, -0.58),
        (331.0, 553.5, -0.58),
        (325.0, 514.0, 0.98),
    ] {
        if let Some(gy) = ground_surface_y(px, pz) {
            let p = Vec2::new(px, pz);
            let half = Vec2::new(1.85, 0.62);
            push_planter(&mut stone, &mut soil, p, yaw, half, 0.50, 0.16, gy);
            let (_, _, hi) = footprint_ground_range(p, yaw, half);
            let rim_base = gy.max(hi - 0.14);
            let hedge_half = Vec2::new(1.56, 0.42);
            push_box(
                &mut hedge_base,
                p,
                yaw,
                Vec2::ZERO,
                hedge_half,
                rim_base + 0.44,
                rim_base + 0.72,
            );
            push_bed_run(
                &mut hedge_cards,
                p,
                yaw,
                Vec2::ZERO,
                hedge_half,
                rim_base + 0.50,
                tree_seed(px, pz, Species::Camphor),
                8,
            );
            let bp = p + Vec2::new(2.2, 1.4);
            if let Some(by) = ground_surface_y(bp.x, bp.y) {
                push_bench(&mut steel, &mut timber, bp, yaw, by);
            }
        }
    }

    steel.finish(1.1);
    stone.finish(PLANTER_TILE_M);
    soil.finish(SOIL_TILE_M);
    concrete.finish(1.2);
    timber.finish(1.0);
    awning.finish(1.2);
    red_safety.finish(0.9);
    amber_glow.finish(0.5);
    cyan_glow.finish(0.5);
    hedge_base.finish(SOIL_TILE_M);
    hedge_cards.finish_leaf();

    vec![
        PropMesh {
            mesh: steel.into_mesh(),
            texture: Some("cq_painted_metal"),
            colour: [1.0, 1.0, 1.0],
            rough: 0.52,
            metallic: 0.72,
            tint: Vec3::new(0.24, 0.27, 0.30),
            alpha_blend: false,
            cast_shadow: true,
            double_sided: false,
            alpha_test: false,
            lods: None,
        },
        PropMesh {
            mesh: stone.into_mesh(),
            texture: Some("cq_planter_stone"),
            colour: [1.0, 1.0, 1.0],
            rough: 0.80,
            metallic: 0.0,
            tint: Vec3::new(0.68, 0.66, 0.62),
            alpha_blend: false,
            cast_shadow: true,
            double_sided: false,
            alpha_test: false,
            lods: None,
        },
        PropMesh {
            mesh: soil.into_mesh(),
            texture: Some("cq_plaza_terracotta"),
            colour: [1.0, 1.0, 1.0],
            rough: 0.95,
            metallic: 0.0,
            tint: Vec3::new(0.36, 0.28, 0.21),
            alpha_blend: false,
            cast_shadow: false,
            double_sided: false,
            alpha_test: false,
            lods: None,
        },
        PropMesh {
            mesh: concrete.into_mesh(),
            texture: Some("cq_board_concrete"),
            colour: [1.0, 1.0, 1.0],
            rough: 0.86,
            metallic: 0.0,
            tint: Vec3::new(0.62, 0.62, 0.60),
            alpha_blend: false,
            cast_shadow: true,
            double_sided: false,
            alpha_test: false,
            lods: None,
        },
        PropMesh {
            mesh: timber.into_mesh(),
            texture: Some("cq_fv_mixed_brick_warm"),
            colour: [1.0, 1.0, 1.0],
            rough: 0.78,
            metallic: 0.0,
            tint: Vec3::new(0.72, 0.50, 0.34),
            alpha_blend: false,
            cast_shadow: true,
            double_sided: false,
            alpha_test: false,
            lods: None,
        },
        PropMesh {
            mesh: awning.into_mesh(),
            texture: Some("cq_fv_mixed_awning_canvas"),
            colour: [1.0, 1.0, 1.0],
            rough: 0.88,
            metallic: 0.0,
            tint: Vec3::new(0.24, 0.44, 0.46),
            alpha_blend: false,
            cast_shadow: true,
            double_sided: false,
            alpha_test: false,
            lods: None,
        },
        PropMesh {
            mesh: red_safety.into_mesh(),
            texture: Some("cq_sign_frame_red"),
            colour: [1.0, 1.0, 1.0],
            rough: 0.48,
            metallic: 0.15,
            tint: Vec3::new(0.86, 0.24, 0.18),
            alpha_blend: false,
            cast_shadow: true,
            double_sided: false,
            alpha_test: false,
            lods: None,
        },
        PropMesh {
            mesh: amber_glow.into_mesh(),
            texture: Some("cq_led_amber"),
            colour: [1.0, 1.0, 1.0],
            rough: 0.32,
            metallic: 0.0,
            tint: Vec3::new(1.15, 0.76, 0.34),
            alpha_blend: false,
            cast_shadow: false,
            double_sided: false,
            alpha_test: false,
            lods: None,
        },
        PropMesh {
            mesh: cyan_glow.into_mesh(),
            texture: Some("cq_led_cyan"),
            colour: [1.0, 1.0, 1.0],
            rough: 0.30,
            metallic: 0.0,
            tint: Vec3::new(0.32, 0.88, 0.96),
            alpha_blend: false,
            cast_shadow: false,
            double_sided: false,
            alpha_test: false,
            lods: None,
        },
        PropMesh {
            mesh: hedge_base.into_mesh(),
            texture: Some("cq_plaza_hedge"),
            colour: [1.0, 1.0, 1.0],
            rough: 0.90,
            metallic: 0.0,
            tint: Vec3::new(0.30, 0.42, 0.26),
            alpha_blend: false,
            cast_shadow: true,
            double_sided: false,
            alpha_test: false,
            lods: None,
        },
        PropMesh {
            mesh: hedge_cards.into_mesh(),
            texture: Some("cq_leaf_atlas"),
            colour: [1.0, 1.0, 1.0],
            rough: 0.72,
            metallic: 0.0,
            tint: Vec3::new(0.62, 0.84, 0.48),
            alpha_blend: false,
            cast_shadow: true,
            double_sided: true,
            alpha_test: true,
            lods: None,
        },
    ]
    .into_iter()
    .filter(|prop| !prop.mesh.indices.is_empty())
    .collect()
}

fn leaf_prop(crown: Crown, species: Species) -> PropMesh {
    let d1 = crown.crown_half.x * 8.0;
    let d2 = crown.crown_half.x * 18.0;
    PropMesh {
        mesh: crown.near,
        texture: Some("cq_leaf_atlas"),
        colour: [1.0, 1.0, 1.0],
        rough: 0.90,
        metallic: 0.0,
        tint: species.leaf_tint(),
        alpha_blend: false,
        cast_shadow: true,
        double_sided: true,
        alpha_test: true,
        lods: Some(PropLods {
            mid: crown.mid,
            far: crown.far,
            d1,
            d2,
            max_dist: (crown.crown_half.x * 75.0).max(180.0),
            hysteresis: TIER_HYSTERESIS,
        }),
    }
}

fn planter_clear(centre: Vec2, half: Vec2, yaw: f32) -> bool {
    let (ex, ez) = rotated_extent(half, yaw);
    let pit_min = Vec2::new(PIT_X0, PIT_Z0);
    let pit_max = Vec2::new(PIT_X1, PIT_Z1);
    if overlaps(centre, ex, ez, pit_min, pit_max, 0.30) {
        return false;
    }
    let apple_half = APPLE_PLATFORM_R_M + 0.4;
    let apple_min = Vec2::new(APPLE_X - apple_half, APPLE_Z - apple_half);
    let apple_max = Vec2::new(APPLE_X + apple_half, APPLE_Z + apple_half);
    !overlaps(centre, ex, ez, apple_min, apple_max, 0.0)
}

// ---------------------------------------------------------------------------
// Species shape tables
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct CrownShape {
    /// Crown centre above the deck.
    y: f32,
    rx: f32,
    ry: f32,
}

/// Leaf card recipe for one tier.
struct LeafTier {
    /// Cards attached to each terminal twig (near) or structural limb (mid).
    cards: usize,
    /// Card length in metres.
    len: f32,
    /// Card width as a fraction of its length.
    width: f32,
    /// Half-dihedral around the midrib, radians.
    fold: f32,
    /// Tip droop as a fraction of the card length.
    droop: f32,
    /// Extra outward reach past the twig tip, in metres. The leaf cloud, not
    /// the bark, defines the crown rim.
    spread: f32,
    /// Cutout variants this tier draws from.
    variants: &'static [usize],
}

struct SpeciesShape {
    trunk_split: f32,
    trunk_r0: f32,
    trunk_r1: f32,
    leader_top: f32,
    leader_r1: f32,
    limbs: usize,
    limb_start: f32,
    limb_len: f32,
    limb_r0: f32,
    limb_r1: f32,
    twigs: usize,
    twig_len: f32,
    crown: CrownShape,
    near: LeafTier,
    mid: LeafTier,
    /// Cards stratified through the crown volume so the interior is not a hole
    /// ring around the limbs.
    inner_cards: usize,
    /// Same idea for the mid tier, with the larger cluster cards.
    mid_fill: usize,
    /// Crown silhouette cards; placed on the crown envelope, never a shell.
    far_cards: usize,
    far_len: f32,
    far_width: f32,
}

static PLANE: SpeciesShape = SpeciesShape {
    trunk_split: 3.5,
    trunk_r0: 0.40,
    trunk_r1: 0.28,
    leader_top: 7.0,
    leader_r1: 0.07,
    limbs: 4,
    limb_start: 3.0,
    limb_len: 3.5,
    limb_r0: 0.16,
    limb_r1: 0.065,
    twigs: 3,
    twig_len: 3.3,
    crown: CrownShape {
        y: 7.60,
        rx: 6.00,
        ry: 2.00,
    },
    near: LeafTier {
        cards: 10,
        len: 1.00,
        width: 0.82,
        fold: 0.52,
        droop: 0.30,
        spread: 0.95,
        variants: &[VARIANT_SPRAY, VARIANT_SPRAY, VARIANT_SPRIG],
    },
    mid: LeafTier {
        cards: 8,
        len: 1.60,
        width: 0.66,
        fold: 0.42,
        droop: 0.34,
        spread: 0.0,
        variants: &[VARIANT_SPRAY, VARIANT_SPRIG],
    },
    inner_cards: 40,
    mid_fill: 40,
    far_cards: 44,
    far_len: 1.95,
    far_width: 0.86,
};

static CAMPHOR: SpeciesShape = SpeciesShape {
    trunk_split: 2.6,
    trunk_r0: 0.33,
    trunk_r1: 0.23,
    leader_top: 5.2,
    leader_r1: 0.06,
    limbs: 5,
    limb_start: 2.2,
    limb_len: 2.9,
    limb_r0: 0.13,
    limb_r1: 0.05,
    twigs: 2,
    twig_len: 2.1,
    crown: CrownShape {
        y: 6.05,
        rx: 3.75,
        ry: 1.95,
    },
    near: LeafTier {
        cards: 9,
        len: 0.85,
        width: 0.76,
        fold: 0.58,
        droop: 0.26,
        spread: 0.50,
        variants: &[VARIANT_SPRAY, VARIANT_SPRAY, VARIANT_SPRIG],
    },
    mid: LeafTier {
        cards: 8,
        len: 1.35,
        width: 0.62,
        fold: 0.46,
        droop: 0.30,
        spread: 0.0,
        variants: &[VARIANT_SPRAY, VARIANT_SPRIG],
    },
    inner_cards: 28,
    mid_fill: 30,
    far_cards: 36,
    far_len: 1.60,
    far_width: 0.84,
};

static GINKGO: SpeciesShape = SpeciesShape {
    trunk_split: 2.3,
    trunk_r0: 0.25,
    trunk_r1: 0.18,
    leader_top: 4.2,
    leader_r1: 0.05,
    limbs: 3,
    limb_start: 2.0,
    limb_len: 2.4,
    limb_r0: 0.11,
    limb_r1: 0.045,
    twigs: 2,
    twig_len: 1.5,
    crown: CrownShape {
        y: 5.45,
        rx: 2.15,
        ry: 1.80,
    },
    near: LeafTier {
        cards: 10,
        len: 0.70,
        width: 0.92,
        fold: 0.46,
        droop: 0.22,
        spread: 0.30,
        variants: &[VARIANT_SPRAY, VARIANT_SPRAY, VARIANT_SPRIG],
    },
    mid: LeafTier {
        cards: 9,
        len: 1.10,
        width: 0.78,
        fold: 0.40,
        droop: 0.26,
        spread: 0.0,
        variants: &[VARIANT_SPRAY, VARIANT_SPRIG],
    },
    inner_cards: 38,
    mid_fill: 36,
    far_cards: 42,
    far_len: 1.35,
    far_width: 1.05,
};

// ---------------------------------------------------------------------------
// Growth
// ---------------------------------------------------------------------------

/// One terminal twig, in world space. Leaves attach along it.
struct Terminal {
    start: Vec3,
    tip: Vec3,
    /// 0 at the trunk, 1 at the crown edge; drives stratification and droop.
    edge: f32,
}

/// One structural limb, used by the mid tier's branch-oriented clusters.
struct LimbFrame {
    start: Vec3,
    tip: Vec3,
    dir: Vec3,
    edge: f32,
}

struct Branches {
    terminals: Vec<Terminal>,
    limbs: Vec<LimbFrame>,
}

/// Emits exactly the v0.2.8 trunk/limb/twig tubes and records the frames the
/// leaf tiers attach to. The trunk geometry is unchanged on purpose.
fn grow_branches(bark: &mut MeshBuilder, base: Vec3, species: Species, seed: u32) -> Branches {
    let shape = species.shape();
    let mut terminals = Vec::new();
    let mut limbs = Vec::new();

    // Root flare: one flared collar plus a short trunk section.
    bark.tube(
        base + Vec3::Y * 0.02,
        Vec3::Y,
        0.95,
        shape.trunk_r0 * 1.55,
        shape.trunk_r0,
        8,
        1,
        Vec3::ZERO,
    );
    bark.tube(
        base + Vec3::Y * 0.92,
        Vec3::Y,
        shape.trunk_split - 0.92,
        shape.trunk_r0,
        shape.trunk_r1,
        8,
        2,
        Vec3::new(0.02, 0.0, 0.01),
    );
    // Central leader: the fork above the limbs stays visible under the crown.
    bark.tube(
        base + Vec3::Y * shape.trunk_split,
        Vec3::Y,
        (shape.leader_top - shape.trunk_split).max(0.4),
        shape.trunk_r1 * 0.86,
        shape.leader_r1,
        7,
        2,
        Vec3::new(0.14, 0.0, -0.10),
    );

    for limb in 0..shape.limbs {
        let a = TAU * limb as f32 / shape.limbs as f32 + 0.35 + hash01(seed, limb as u32, 7) * 0.30;
        let out = Vec3::new(a.cos(), 0.0, a.sin());
        let dir = (out * 0.72 + Vec3::Y * 0.70).normalize_or_zero();
        let start =
            base + Vec3::Y * (shape.limb_start + (hash01(seed, limb as u32, 11) - 0.5) * 0.35);
        let len = shape.limb_len * (0.90 + 0.20 * hash01(seed, limb as u32, 13));
        let tip = start + dir * len;
        bark.tube(
            start,
            dir,
            len,
            shape.limb_r0,
            shape.limb_r1,
            6,
            2,
            out * 0.15,
        );
        let edge = (0.35 + 0.45 * hash01(seed, limb as u32, 19)).clamp(0.0, 1.0);
        limbs.push(LimbFrame {
            start,
            tip,
            dir,
            edge,
        });
        for twig in 0..shape.twigs {
            let b = a
                + (twig as f32 / shape.twigs as f32) * TAU
                + hash01(seed, limb as u32, twig as u32 + 17) * 0.7;
            let tw = Vec3::new(b.cos(), 0.0, b.sin());
            let tdir = (tw * 0.55 + Vec3::Y * 0.82).normalize_or_zero();
            let tstart = start + dir * (len * 0.62) + Vec3::Y * 0.08;
            let tlen = shape.twig_len * (0.80 + 0.35 * hash01(seed, limb as u32, twig as u32 + 23));
            bark.tube(
                tstart,
                tdir,
                tlen,
                shape.limb_r1 * 0.85,
                shape.limb_r1 * 0.28,
                5,
                1,
                tw * 0.08,
            );
            terminals.push(Terminal {
                start: tstart,
                tip: tstart + tdir * tlen,
                edge: (edge + 0.20).clamp(0.0, 1.0),
            });
        }
        // One extra shoot from the limb tip keeps the crown from reading as a
        // bare fork once the lower leaves are shot away.
        let tip_dir = (out * 0.45 + Vec3::Y * 0.88).normalize_or_zero();
        let shoot_start = tip - Vec3::Y * 0.05;
        let shoot_len = shape.twig_len * 0.75;
        bark.tube(
            shoot_start,
            tip_dir,
            shoot_len,
            shape.limb_r1 * 0.55,
            shape.limb_r1 * 0.22,
            5,
            1,
            Vec3::ZERO,
        );
        terminals.push(Terminal {
            start: shoot_start,
            tip: shoot_start + tip_dir * shoot_len,
            edge: (edge + 0.35).clamp(0.0, 1.0),
        });
    }
    Branches { terminals, limbs }
}

/// Near tier: small folded leaf and sprig cards stratified along each terminal
/// twig. Orientations fan upward and outward, never one camera-facing cross.
fn place_near_tier(
    out: &mut MeshBuilder,
    species: Species,
    seed: u32,
    base: Vec3,
    terminals: &[Terminal],
) {
    let shape = species.shape();
    let tier = &shape.near;
    let fork_clear = base.y + shape.trunk_split + 0.45;
    for (ti, terminal) in terminals.iter().enumerate() {
        let axis = (terminal.tip - terminal.start).normalize_or_zero();
        for slot in 0..tier.cards {
            let tag = (ti * 37 + slot) as u32;
            // Stratified along the twig, biased to the tip, plus a lateral
            // offset so cards do not sit on one line.
            let t = ((slot as f32 + 0.5) / tier.cards as f32).powf(0.82) * 1.02;
            let along = terminal.start + axis * ((terminal.tip - terminal.start).length() * t);
            let (perp_a, perp_b) = perpendicular_basis(axis);
            let angle = TAU * hash01(seed, tag, 3) + slot as f32 * 2.399_963_2;
            let radius = (0.10 + 0.34 * hash01(seed, tag, 5)) * (0.55 + 0.75 * t);
            let outward = Vec3::new(along.x - base.x, 0.0, along.z - base.z).normalize_or_zero();
            // Leaves, not bark, define the crown rim: the cloud reaches past the
            // twig tip with a seeded spread so the silhouette is soft.
            let reach = tier.spread * (0.30 + 0.85 * t) * (0.70 + 0.60 * hash01(seed, tag, 9));
            let anchor = along
                + perp_a * (angle.cos() * radius)
                + perp_b * (angle.sin() * radius)
                + outward * reach;
            if anchor.y < fork_clear {
                continue;
            }
            // Stratify the leaf axis: mostly up-and-out, with the edge clusters
            // drooping. `edge` rises toward the crown rim.
            let outward_mix = 0.35 + 0.45 * hash01(seed, tag, 7);
            let pitch = 0.10 + 0.95 * hash01(seed, tag, 11) - 0.55 * terminal.edge;
            let dir = (outward * outward_mix * pitch.cos() + Vec3::Y * pitch.sin() + axis * 0.25)
                .normalize_or_zero();
            if dir.length_squared() < 0.5 {
                continue;
            }
            let variant = tier.variants[(hash01(seed, tag, 13) * tier.variants.len() as f32)
                as usize
                % tier.variants.len()];
            let roll = TAU * hash01(seed, tag, 17);
            let scale = 0.82 + 0.34 * hash01(seed, tag, 19);
            let len = tier.len * scale;
            let card = CardFrame {
                origin: anchor,
                axis: dir,
                roll,
                half_len: len * 0.5,
                half_width: len * tier.width * 0.5,
                fold: tier.fold * (0.8 + 0.4 * hash01(seed, tag, 23)),
                droop: len * tier.droop * (0.25 + 0.9 * terminal.edge),
                cell: Cell {
                    row: species.leaf_row(),
                    col: variant,
                },
            };
            out.leaf_card(&card);
        }
    }
}

/// Volume fill for the near tier: cards stratified through the crown body so the
/// limbs do not read as a hollow ring with leaves only on the rim. Still cards,
/// still cutouts — not a core blob.
fn place_volume_cards(
    out: &mut MeshBuilder,
    species: Species,
    seed: u32,
    base: Vec3,
    tier: &LeafTier,
    count: usize,
    tag_base: u32,
) {
    let shape = species.shape();
    let centre = Vec3::new(base.x, base.y + shape.crown.y, base.z);
    for slot in 0..count {
        let tag = slot as u32 + tag_base;
        let u = (slot as f32 + 0.5) / shape.inner_cards as f32;
        let y = 1.0 - 2.0 * u;
        let r = (1.0 - y * y).max(0.0).sqrt();
        let phi = slot as f32 * 2.399_963_2 + hash01(seed, tag, 73) * 0.7;
        let shell = 0.24 + 0.62 * hash01(seed, tag, 79);
        let anchor = centre
            + Vec3::new(
                phi.cos() * r * shape.crown.rx * shell,
                y * shape.crown.ry * shell,
                phi.sin() * r * shape.crown.rx * shell,
            );
        let a = TAU * hash01(seed, tag, 83);
        let pitch = 0.15 + 1.0 * hash01(seed, tag, 89);
        let dir = Vec3::new(a.cos() * pitch.cos(), pitch.sin(), a.sin() * pitch.cos());
        let variant = tier.variants
            [(hash01(seed, tag, 97) * tier.variants.len() as f32) as usize % tier.variants.len()];
        let len = tier.len * (1.05 + 0.35 * hash01(seed, tag, 103));
        let card = CardFrame {
            origin: anchor,
            axis: dir,
            roll: TAU * hash01(seed, tag, 107),
            half_len: len * 0.5,
            half_width: len * tier.width * 0.5,
            fold: tier.fold,
            droop: len * tier.droop * 0.7,
            cell: Cell {
                row: species.leaf_row(),
                col: variant,
            },
        };
        out.leaf_card(&card);
    }
}

/// Mid tier: fewer, larger clusters attached along each structural limb, sized
/// so the crown keeps its coverage at distance instead of thinning to sticks.
fn place_mid_tier(
    out: &mut MeshBuilder,
    species: Species,
    seed: u32,
    base: Vec3,
    limbs: &[LimbFrame],
) {
    let shape = species.shape();
    let tier = &shape.mid;
    for (li, limb) in limbs.iter().enumerate() {
        for slot in 0..tier.cards {
            let tag = (li * 53 + slot) as u32;
            let t = (slot as f32 + 0.5) / tier.cards as f32 * 0.92;
            let centre = limb.start + (limb.tip - limb.start) * t;
            let outward = Vec3::new(centre.x - base.x, 0.0, centre.z - base.z).normalize_or_zero();
            let angle = TAU * hash01(seed, tag, 29) + slot as f32 * 2.399_963_2;
            let (perp_a, perp_b) = perpendicular_basis(limb.dir);
            let radius = 0.35 + 0.55 * hash01(seed, tag, 31);
            let anchor = centre + perp_a * (angle.cos() * radius) + perp_b * (angle.sin() * radius);
            let dir = (outward * (0.55 + 0.35 * hash01(seed, tag, 37))
                + Vec3::Y * (0.25 + 0.55 * hash01(seed, tag, 41))
                + limb.dir * 0.30)
                .normalize_or_zero();
            if dir.length_squared() < 0.5 {
                continue;
            }
            let variant = tier.variants[(hash01(seed, tag, 43) * tier.variants.len() as f32)
                as usize
                % tier.variants.len()];
            let len = tier.len * (0.82 + 0.36 * hash01(seed, tag, 47));
            let card = CardFrame {
                origin: anchor,
                axis: dir,
                roll: TAU * hash01(seed, tag, 53),
                half_len: len * 0.5,
                half_width: len * tier.width * 0.5,
                fold: tier.fold,
                droop: len * tier.droop * (0.4 + 0.8 * limb.edge),
                cell: Cell {
                    row: species.leaf_row(),
                    col: variant,
                },
            };
            out.leaf_card(&card);
        }
    }
}

/// Far tier: sparse silhouette cards spread through the crown envelope. The
/// cards are stratified in direction as well as position, so a crown seen from
/// any yaw shows a mix of angles instead of a shell of edge-on slats. Sparse by
/// design: the gaps are what keeps a distant crown from becoming a disc.
fn place_far_tier(out: &mut MeshBuilder, species: Species, seed: u32, base: Vec3) {
    let shape = species.shape();
    let centre = Vec3::new(base.x, base.y + shape.crown.y, base.z);
    for slot in 0..shape.far_cards {
        let tag = slot as u32 + 401;
        // Fibonacci sphere for position: deterministic, evenly spread, never a
        // ring or a single flat layer.
        let u = (slot as f32 + 0.5) / shape.far_cards as f32;
        let y = 1.0 - 2.0 * u;
        let r = (1.0 - y * y).max(0.0).sqrt();
        let phi = slot as f32 * 2.399_963_2 + hash01(seed, tag, 59) * 0.45;
        let radial = Vec3::new(phi.cos() * r, y, phi.sin() * r);
        let shell = 0.58 + 0.36 * hash01(seed, tag, 61);
        let anchor = centre
            + Vec3::new(
                radial.x * shape.crown.rx * shell,
                radial.y * shape.crown.ry * shell,
                radial.z * shape.crown.rx * shell,
            );
        // Leaf-cluster axis: up and outward, with a seeded tilt so the card is
        // not tangent to the envelope and never edge-on to every camera.
        let outward = Vec3::new(radial.x, 0.0, radial.z).normalize_or_zero();
        let tilt = 0.25 + 1.0 * hash01(seed, tag, 67);
        let heading = TAU * hash01(seed, tag, 71);
        let dir = (outward * tilt.cos()
            + Vec3::Y * tilt.sin()
            + Vec3::new(heading.cos(), 0.0, heading.sin()) * 0.45)
            .normalize_or_zero();
        if dir.length_squared() < 0.5 {
            continue;
        }
        let len = shape.far_len * (0.82 + 0.30 * hash01(seed, tag, 73));
        let card = CardFrame {
            origin: anchor,
            axis: dir,
            roll: TAU * hash01(seed, tag, 79),
            half_len: len * 0.5,
            half_width: len * shape.far_width * 0.5,
            fold: 0.40,
            droop: len * 0.16,
            cell: Cell {
                row: species.leaf_row(),
                col: VARIANT_SPRAY,
            },
        };
        out.leaf_card(&card);
    }
}

/// Low creeping bed run: hedge sprig cards laid nearly flat over a strip, with
/// a little lift so the bed is not a second flat decal.
fn push_bed_run(
    out: &mut MeshBuilder,
    centre: Vec2,
    yaw: f32,
    local_centre: Vec2,
    half: Vec2,
    y: f32,
    seed: u32,
    count: usize,
) {
    for slot in 0..count {
        let t = (slot as f32 + 0.5) / count as f32;
        let local = Vec2::new(
            local_centre.x + (t * 2.0 - 1.0) * half.x * 0.86,
            local_centre.y + (hash01(seed, slot as u32, 3) - 0.5) * half.y * 1.3,
        );
        let p = local_to_world(centre, yaw, local);
        let anchor = Vec3::new(p.x, y + 0.06 + 0.10 * hash01(seed, slot as u32, 5), p.y);
        // Creeping: mostly horizontal, rolled around the surface normal.
        let heading = yaw + (hash01(seed, slot as u32, 7) - 0.5) * 1.6;
        let pitch = 0.10 + 0.45 * hash01(seed, slot as u32, 11);
        let axis = Vec3::new(
            heading.cos() * pitch.cos(),
            pitch.sin(),
            heading.sin() * pitch.cos(),
        );
        let len = 0.34 + 0.26 * hash01(seed, slot as u32, 13);
        let card = CardFrame {
            origin: anchor,
            axis,
            roll: TAU * hash01(seed, slot as u32, 17),
            half_len: len * 0.5,
            half_width: len * 0.70 * 0.5,
            fold: 0.55,
            droop: len * 0.10,
            cell: Cell {
                row: ROW_HEDGE,
                col: 1 + (slot % 3),
            },
        };
        out.leaf_card(&card);
    }
}

fn perpendicular_basis(axis: Vec3) -> (Vec3, Vec3) {
    let a = axis.normalize_or_zero();
    let helper = if a.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let u = a.cross(helper).normalize_or_zero();
    let v = a.cross(u).normalize_or_zero();
    (u, v)
}

// ---------------------------------------------------------------------------
// Hard props
// ---------------------------------------------------------------------------

fn local_to_world(centre: Vec2, yaw: f32, local: Vec2) -> Vec2 {
    let (sin, cos) = yaw.sin_cos();
    Vec2::new(
        centre.x + local.x * cos - local.y * sin,
        centre.y + local.x * sin + local.y * cos,
    )
}

fn push_planter(
    stone: &mut MeshBuilder,
    soil: &mut MeshBuilder,
    centre: Vec2,
    yaw: f32,
    half: Vec2,
    height: f32,
    wall: f32,
    deck: f32,
) {
    let y1 = deck.max(footprint_ground_range(centre, yaw, half).2 - 0.14) + height;
    let lo_y = footprint_ground_range(centre, yaw, half).1;
    let y0 = deck.min(lo_y) - 0.18;
    // Four wall boxes with a downward stone foundation skirt so sloped
    // Chongqing sidewalks never reveal air underneath any planter corner.
    // The short sides are shortened so the corners do not double up.
    push_box(
        stone,
        centre,
        yaw,
        Vec2::new(0.0, half.y - wall * 0.5),
        Vec2::new(half.x, wall * 0.5),
        y0,
        y1,
    );
    push_box(
        stone,
        centre,
        yaw,
        Vec2::new(0.0, -(half.y - wall * 0.5)),
        Vec2::new(half.x, wall * 0.5),
        y0,
        y1,
    );
    push_box(
        stone,
        centre,
        yaw,
        Vec2::new(half.x - wall * 0.5, 0.0),
        Vec2::new(wall * 0.5, half.y - wall),
        y0,
        y1,
    );
    push_box(
        stone,
        centre,
        yaw,
        Vec2::new(-(half.x - wall * 0.5), 0.0),
        Vec2::new(wall * 0.5, half.y - wall),
        y0,
        y1,
    );
    // Dark soil plane just below the rim.
    let inset = Vec2::new(half.x - wall * 1.1, half.y - wall * 1.1);
    let y = y1 - 0.06;
    let at = |lx: f32, lz: f32| {
        let p = local_to_world(centre, yaw, Vec2::new(lx, lz));
        Vec3::new(p.x, y, p.y)
    };
    soil.quad(
        [
            at(-inset.x, -inset.y),
            at(-inset.x, inset.y),
            at(inset.x, inset.y),
            at(inset.x, -inset.y),
        ],
        Vec3::Y,
    );
}

fn push_grate(out: &mut MeshBuilder, centre: Vec2, yaw: f32, inner: f32, outer: f32, g: f32) {
    let mut ring = |a: Vec2, b: Vec2| {
        let p = |local: Vec2| {
            let w = local_to_world(centre, yaw, local);
            Vec3::new(w.x, g, w.y)
        };
        out.quad(
            [p(a), p(Vec2::new(b.x, a.y)), p(b), p(Vec2::new(a.x, b.y))],
            Vec3::Y,
        );
    };
    // Four flat bars around the trunk opening.
    ring(Vec2::new(-outer, inner), Vec2::new(outer, outer));
    ring(Vec2::new(-outer, -outer), Vec2::new(outer, -inner));
    ring(Vec2::new(inner, -inner), Vec2::new(outer, inner));
    ring(Vec2::new(-outer, -inner), Vec2::new(-inner, inner));
}

fn push_box(
    out: &mut MeshBuilder,
    centre: Vec2,
    yaw: f32,
    local_centre: Vec2,
    half: Vec2,
    y0: f32,
    y1: f32,
) {
    let corners = [
        local_centre + Vec2::new(-half.x, -half.y),
        local_centre + Vec2::new(half.x, -half.y),
        local_centre + Vec2::new(half.x, half.y),
        local_centre + Vec2::new(-half.x, half.y),
    ];
    let world = |local: Vec2, y: f32| {
        let p = local_to_world(centre, yaw, local);
        Vec3::new(p.x, y, p.y)
    };
    // Four vertical faces, outward normals in local space.
    for (index, normal) in [
        Vec2::new(0.0, -1.0),
        Vec2::new(1.0, 0.0),
        Vec2::new(0.0, 1.0),
        Vec2::new(-1.0, 0.0),
    ]
    .into_iter()
    .enumerate()
    {
        let a = corners[index];
        let b = corners[(index + 1) % 4];
        let n = local_to_world(Vec2::ZERO, yaw, normal);
        out.quad(
            [world(a, y0), world(b, y0), world(b, y1), world(a, y1)],
            Vec3::new(n.x, 0.0, n.y),
        );
    }
    // Top and bottom caps.
    out.quad(
        [
            world(corners[0], y1),
            world(corners[1], y1),
            world(corners[2], y1),
            world(corners[3], y1),
        ],
        Vec3::Y,
    );
    out.quad(
        [
            world(corners[3], y0),
            world(corners[2], y0),
            world(corners[1], y0),
            world(corners[0], y0),
        ],
        Vec3::NEG_Y,
    );
}

// ---------------------------------------------------------------------------
// Leaf cards and the low-poly mesh builder
// ---------------------------------------------------------------------------

/// One atlas cell: species row and cutout variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cell {
    row: usize,
    col: usize,
}

impl Cell {
    /// `(origin, size)` of the cell in UV space. The sheet is a square grid, so
    /// the same arithmetic serves the asset generator and the mesh.
    fn uv_rect(self, grid: usize) -> (Vec2, Vec2) {
        let step = 1.0 / grid as f32;
        (
            Vec2::new(self.col as f32 * step, self.row as f32 * step),
            Vec2::splat(step),
        )
    }
}

/// One folded paper leaf card.
struct CardFrame {
    origin: Vec3,
    /// Base-to-tip direction.
    axis: Vec3,
    /// Rotation of the width axis around `axis`.
    roll: f32,
    half_len: f32,
    half_width: f32,
    /// Half-dihedral around the midrib.
    fold: f32,
    /// Tip droop in metres, applied quadratically.
    droop: f32,
    cell: Cell,
}

struct MeshBuilder {
    mesh: CpuMesh,
}

impl MeshBuilder {
    fn new() -> Self {
        Self {
            mesh: CpuMesh {
                verts: Vec::new(),
                indices: Vec::new(),
            },
        }
    }

    fn into_mesh(self) -> CpuMesh {
        self.mesh
    }

    /// Copies another mesh into this builder.
    fn append(&mut self, other: &CpuMesh) {
        let base = self.mesh.verts.len() as u32;
        self.mesh.verts.extend_from_slice(&other.verts);
        self.mesh
            .indices
            .extend(other.indices.iter().map(|index| index + base));
    }

    /// Tube/box meshes get the shared world-space UV projection.
    fn finish(&mut self, tile: f32) {
        fix_winding(&mut self.mesh);
        project_uvs(&mut self.mesh, tile);
    }

    /// Leaf cards author their own atlas UVs, so only the winding is normalised
    /// (and even that is cosmetic: the mesh draws two-sided).
    fn finish_leaf(&mut self) {
        fix_winding(&mut self.mesh);
    }

    fn vertex_uv(&mut self, pos: Vec3, normal: Vec3, uv: Vec2, tangent: Vec3) -> u32 {
        let index = self.mesh.verts.len() as u32;
        self.mesh.verts.push(Vertex {
            pos: pos.to_array(),
            normal: normal.to_array(),
            uv: uv.to_array(),
            tangent: [tangent.x, tangent.y, tangent.z, 1.0],
        });
        index
    }

    fn vertex(&mut self, pos: Vec3, normal: Vec3) -> u32 {
        self.vertex_uv(pos, normal, Vec2::ZERO, Vec3::X)
    }

    fn quad(&mut self, points: [Vec3; 4], normal: Vec3) {
        let base = self.vertex(points[0], normal);
        self.vertex(points[1], normal);
        self.vertex(points[2], normal);
        self.vertex(points[3], normal);
        self.mesh
            .indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    fn quad_n(&mut self, points: [Vec3; 4], normals: [Vec3; 4]) {
        let base = self.vertex(points[0], normals[0]);
        self.vertex(points[1], normals[1]);
        self.vertex(points[2], normals[2]);
        self.vertex(points[3], normals[3]);
        self.mesh
            .indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    fn tri_n(&mut self, points: [Vec3; 3], normals: [Vec3; 3]) {
        let base = self.vertex(points[0], normals[0]);
        self.vertex(points[1], normals[1]);
        self.vertex(points[2], normals[2]);
        self.mesh
            .indices
            .extend_from_slice(&[base, base + 1, base + 2]);
    }

    /// Two-segment folded card: four quads (two per side of the midrib) with a
    /// dihedral that gives the paper thickness in silhouette.
    fn leaf_card(&mut self, card: &CardFrame) {
        let axis = card.axis.normalize_or_zero();
        if axis.length_squared() < 0.5 || card.half_len <= 0.001 {
            return;
        }
        let (u, v) = perpendicular_basis(axis);
        let side = u * card.roll.cos() + v * card.roll.sin();
        let normal = axis.cross(side).normalize_or_zero();
        if normal.length_squared() < 0.5 {
            return;
        }
        let (cell_origin, cell_size) = card.cell.uv_rect(LEAF_ATLAS_GRID);
        // Station layout: base, mid, tip. Widths taper so the quad is not a
        // rectangle behind the cutout.
        let stations = [(0.0f32, 0.52f32), (0.55, 1.0), (1.0, 0.40)];
        let fold = card.fold.clamp(0.0, 1.2);
        let (sin_f, cos_f) = fold.sin_cos();
        // Per-station midrib and the two folded half surfaces.
        struct Station {
            mid: Vec3,
            left: Vec3,
            right: Vec3,
            left_n: Vec3,
            right_n: Vec3,
            left_dir: Vec3,
            right_dir: Vec3,
        }
        let mut rings: Vec<Station> = Vec::with_capacity(stations.len());
        for (t, width) in stations {
            let mid =
                card.origin + axis * (t * card.half_len * 2.0) + Vec3::NEG_Y * (card.droop * t * t);
            let w = card.half_width * width;
            let left_dir = (side * cos_f + normal * sin_f).normalize_or_zero();
            let right_dir = (-side * cos_f + normal * sin_f).normalize_or_zero();
            rings.push(Station {
                mid,
                left: mid + left_dir * w,
                right: mid + right_dir * w,
                left_n: axis.cross(left_dir).normalize_or_zero(),
                right_n: right_dir.cross(axis).normalize_or_zero(),
                left_dir,
                right_dir,
            });
        }
        // UVs: v runs tip (top of the cell) to base; u spans one half each side
        // of the midrib, inset from the cell edge so mip bleed stays in gutter.
        let v_at = |t: f32| cell_origin.y + cell_size.y * (0.92 - 0.84 * t);
        let u_mid = cell_origin.x + cell_size.x * 0.5;
        let u_left = cell_origin.x + cell_size.x * 0.06;
        let u_right = cell_origin.x + cell_size.x * 0.94;
        for seg in 0..stations.len() - 1 {
            let t0 = stations[seg].0;
            let t1 = stations[seg + 1].0;
            let a = &rings[seg];
            let b = &rings[seg + 1];
            // Left half: outer edge (low u) -> midrib (u 0.5). The u axis runs
            // from the outer edge toward the midrib, so the tangent is -left_dir.
            let base = self.vertex_uv(a.left, a.left_n, Vec2::new(u_left, v_at(t0)), -a.left_dir);
            self.vertex_uv(b.left, b.left_n, Vec2::new(u_left, v_at(t1)), -b.left_dir);
            self.vertex_uv(b.mid, b.left_n, Vec2::new(u_mid, v_at(t1)), -b.left_dir);
            self.vertex_uv(a.mid, a.left_n, Vec2::new(u_mid, v_at(t0)), -a.left_dir);
            self.mesh.indices.extend_from_slice(&[
                base,
                base + 1,
                base + 2,
                base,
                base + 2,
                base + 3,
            ]);
            // Right half: midrib -> outer edge (high u).
            let base = self.vertex_uv(a.mid, a.right_n, Vec2::new(u_mid, v_at(t0)), a.right_dir);
            self.vertex_uv(b.mid, b.right_n, Vec2::new(u_mid, v_at(t1)), b.right_dir);
            self.vertex_uv(
                b.right,
                b.right_n,
                Vec2::new(u_right, v_at(t1)),
                b.right_dir,
            );
            self.vertex_uv(
                a.right,
                a.right_n,
                Vec2::new(u_right, v_at(t0)),
                a.right_dir,
            );
            self.mesh.indices.extend_from_slice(&[
                base,
                base + 1,
                base + 2,
                base,
                base + 2,
                base + 3,
            ]);
        }
    }

    /// Tapered tube from `base` along `dir`, with an optional quadratic bend.
    fn tube(
        &mut self,
        base: Vec3,
        dir: Vec3,
        length: f32,
        r0: f32,
        r1: f32,
        sides: usize,
        segments: usize,
        bend: Vec3,
    ) {
        if length <= 0.01 || sides < 3 {
            return;
        }
        let axis = dir.normalize_or_zero();
        if axis.length_squared() < 0.5 {
            return;
        }
        let helper = if axis.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
        let u = axis.cross(helper).normalize_or_zero();
        let v = axis.cross(u).normalize_or_zero();
        let segments = segments.max(1);
        let mut rings: Vec<(Vec3, f32)> = Vec::with_capacity(segments + 1);
        for step in 0..=segments {
            let t = step as f32 / segments as f32;
            rings.push((
                base + axis * (length * t) + bend * (t * t),
                r0 + (r1 - r0) * t,
            ));
        }
        let tilt = (r0 - r1) / length;
        let mut ring_verts: Vec<Vec<(Vec3, Vec3)>> = Vec::with_capacity(rings.len());
        for (centre, radius) in &rings {
            let mut ring = Vec::with_capacity(sides);
            for side in 0..sides {
                let angle = TAU * side as f32 / sides as f32;
                let radial = u * angle.cos() + v * angle.sin();
                let normal = (radial + axis * tilt).normalize_or_zero();
                ring.push((*centre + radial * *radius, normal));
            }
            ring_verts.push(ring);
        }
        for step in 0..segments {
            for side in 0..sides {
                let next = (side + 1) % sides;
                let a = ring_verts[step][side];
                let b = ring_verts[step][next];
                let c = ring_verts[step + 1][next];
                let d = ring_verts[step + 1][side];
                self.quad_n([a.0, b.0, c.0, d.0], [a.1, b.1, c.1, d.1]);
            }
        }
        // Pointed tip: a small cone cap, which reads as a cut branch end.
        let (last_centre, last_radius) = rings[segments];
        let tip = last_centre + axis * (last_radius.max(0.02) * 1.4);
        let last = &ring_verts[segments];
        for side in 0..sides {
            let next = (side + 1) % sides;
            self.tri_n(
                [last[side].0, last[next].0, tip],
                [last[side].1, last[next].1, axis],
            );
        }
    }
}

fn hash01(seed: u32, a: u32, b: u32) -> f32 {
    let mut h =
        seed.wrapping_mul(0x9E37_79B9) ^ a.wrapping_mul(0x85EB_CA6B) ^ b.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2545_F491);
    h ^= h >> 13;
    (h & 0xFFFF) as f32 / 65535.0
}

fn fix_winding(mesh: &mut CpuMesh) {
    for tri in mesh.indices.chunks_exact_mut(3) {
        let p = [
            Vec3::from(mesh.verts[tri[0] as usize].pos),
            Vec3::from(mesh.verts[tri[1] as usize].pos),
            Vec3::from(mesh.verts[tri[2] as usize].pos),
        ];
        let n = Vec3::from(mesh.verts[tri[0] as usize].normal)
            + Vec3::from(mesh.verts[tri[1] as usize].normal)
            + Vec3::from(mesh.verts[tri[2] as usize].normal);
        if (p[1] - p[0]).cross(p[2] - p[0]).dot(n) < 0.0 {
            tri.swap(1, 2);
        }
    }
}

fn project_uvs(mesh: &mut CpuMesh, tile_m: f32) {
    let tile = tile_m.max(0.25);
    for vertex in &mut mesh.verts {
        let n = Vec3::from(vertex.normal);
        let p = Vec3::from(vertex.pos);
        let (u, v) = if n.y.abs() > 0.7 {
            (p.x, p.z)
        } else {
            let t = Vec3::new(n.z, 0.0, -n.x).normalize_or_zero();
            (t.x * p.x + t.z * p.z, p.y)
        };
        vertex.uv = [u / tile, v / tile];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    fn leaves_count(props: &[PropMesh]) -> usize {
        let mut set = std::collections::HashSet::new();
        for prop in props {
            if prop.texture == Some("cq_leaf_atlas") && prop.lods.is_some() {
                set.insert((
                    prop.rough.to_bits(),
                    prop.metallic.to_bits(),
                    prop.alpha_blend,
                    prop.alpha_test,
                ));
            }
        }
        set.len()
    }

    fn tri_count(mesh: &CpuMesh) -> usize {
        mesh.indices.len() / 3
    }

    fn bounds(mesh: &CpuMesh) -> (Vec3, Vec3) {
        let mut lo = Vec3::splat(f32::MAX);
        let mut hi = Vec3::splat(f32::MIN);
        for v in &mesh.verts {
            let p = Vec3::from(v.pos);
            lo = lo.min(p);
            hi = hi.max(p);
        }
        (lo, hi)
    }

    fn tri_uvs(mesh: &CpuMesh) -> Vec<[Vec2; 3]> {
        mesh.indices
            .chunks_exact(3)
            .map(|tri| {
                [
                    Vec2::from(mesh.verts[tri[0] as usize].uv),
                    Vec2::from(mesh.verts[tri[1] as usize].uv),
                    Vec2::from(mesh.verts[tri[2] as usize].uv),
                ]
            })
            .collect()
    }

    #[test]
    fn three_species_hold_three_distinct_scales() {
        let deck = 40.0f32;
        let build = |species: Species| {
            build_tree(
                species,
                tree_seed(10.0, 20.0, species),
                Vec3::new(10.0, deck, 20.0),
            )
        };
        let plane = build(Species::Plane);
        let camphor = build(Species::Camphor);
        let ginkgo = build(Species::Ginkgo);
        let height = |crown: &Crown| {
            let (_, hi) = bounds(&crown.near);
            hi.y - deck
        };
        let width = |crown: &Crown| {
            let (lo, hi) = bounds(&crown.near);
            hi.x - lo.x
        };
        assert!(
            height(&plane) > height(&camphor) + 1.6,
            "plane {:.1} m vs camphor {:.1} m",
            height(&plane),
            height(&camphor)
        );
        assert!(
            height(&camphor) > height(&ginkgo) + 0.3,
            "camphor {:.1} m vs ginkgo {:.1} m",
            height(&camphor),
            height(&ginkgo)
        );
        assert!(
            width(&plane) > width(&camphor) + 1.6,
            "plane crown {:.1} m vs camphor {:.1} m",
            width(&plane),
            width(&camphor)
        );
        assert!(
            width(&camphor) > width(&ginkgo) + 1.2,
            "camphor crown {:.1} m vs ginkgo {:.1} m",
            width(&camphor),
            width(&ginkgo)
        );
    }

    /// Every card samples the species row of the sheet, inside a single cell and
    /// away from the cell border (so mip bleed cannot pull in a neighbour).
    #[test]
    fn leaf_cards_only_sample_their_species_cell() {
        let step = 1.0 / LEAF_ATLAS_GRID as f32;
        let deck = 40.0f32;
        for species in Species::ALL {
            let crown = build_tree(
                species,
                tree_seed(10.0, 20.0, species),
                Vec3::new(10.0, deck, 20.0),
            );
            for (tier, mesh) in [
                ("near", &crown.near),
                ("mid", &crown.mid),
                ("far", &crown.far),
            ] {
                let row = species.leaf_row() as f32;
                assert!(
                    !mesh.indices.is_empty(),
                    "{} {tier} tier is empty",
                    species.label()
                );
                for uvs in tri_uvs(mesh) {
                    for uv in uvs {
                        assert!(
                            uv.y >= row * step - 1e-4 && uv.y <= (row + 1.0) * step + 1e-4,
                            "{} {tier} uv v={:.3} leaves row {row}",
                            species.label(),
                            uv.y
                        );
                        let col = (uv.x / step).floor();
                        assert!((0.0..LEAF_ATLAS_GRID as f32).contains(&col), "col {col}");
                        let local = uv.x - col * step;
                        assert!(
                            local > step * 0.03 && local < step * 0.97,
                            "{} {tier} uv u={:.3} sits on a cell border",
                            species.label(),
                            uv.x
                        );
                    }
                }
            }
        }
    }

    /// No camera-facing cross: card normals spread over the sphere, and no
    /// single direction owns a large share.
    #[test]
    fn card_normals_are_stratified_not_one_cross() {
        let deck = 40.0f32;
        for species in Species::ALL {
            let crown = build_tree(
                species,
                tree_seed(10.0, 20.0, species),
                Vec3::new(10.0, deck, 20.0),
            );
            let mut normals = Vec::new();
            for tri in crown.near.indices.chunks_exact(3) {
                let a = Vec3::from(crown.near.verts[tri[0] as usize].normal);
                let b = Vec3::from(crown.near.verts[tri[1] as usize].normal);
                let c = Vec3::from(crown.near.verts[tri[2] as usize].normal);
                normals.push((a + b + c).normalize_or_zero());
            }
            assert!(normals.len() > 100);
            for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                let aligned = normals.iter().filter(|n| n.dot(axis).abs() > 0.97).count() as f32
                    / normals.len() as f32;
                assert!(
                    aligned < 0.18,
                    "{}: {:.0}% of cards face {axis:?}",
                    species.label(),
                    aligned * 100.0
                );
            }
            let upward = normals.iter().filter(|n| n.y > 0.5).count();
            let sideways = normals.iter().filter(|n| n.y.abs() < 0.4).count();
            assert!(
                upward > 10 && sideways > 10,
                "{} has no orientation spread",
                species.label()
            );
        }
    }

    /// The main fork stays clear: no leaf card sits on the trunk axis below the
    /// first limbs, so the branch structure reads through the crown.
    #[test]
    fn significant_forks_keep_negative_space() {
        let deck = 40.0f32;
        for species in Species::ALL {
            let crown = build_tree(
                species,
                tree_seed(10.0, 20.0, species),
                Vec3::new(10.0, deck, 20.0),
            );
            let fork_y = deck + crown.fork_y;
            for v in &crown.near.verts {
                let p = Vec3::from(v.pos);
                if p.y > fork_y + 0.45 {
                    continue;
                }
                let radial = Vec2::new(p.x - 10.0, p.z - 20.0).length();
                assert!(
                    radial > 0.75,
                    "{} leaf at {:.2} m from the trunk axis at y={:.1}",
                    species.label(),
                    radial,
                    p.y - deck
                );
            }
        }
    }

    #[test]
    fn seeds_are_stable_and_position_derived() {
        let deck = 40.0f32;
        for species in Species::ALL {
            let seed = tree_seed(11.25, -8.5, species);
            let a = build_tree(species, seed, Vec3::new(11.25, deck, -8.5));
            let b = build_tree(species, seed, Vec3::new(11.25, deck, -8.5));
            assert_eq!(a.near.verts.len(), b.near.verts.len());
            assert_eq!(a.near.indices, b.near.indices);
            for (va, vb) in a.near.verts.iter().zip(&b.near.verts) {
                assert_eq!(va.pos, vb.pos);
                assert_eq!(va.uv, vb.uv);
            }
            // The same position hash is independent of any list index.
            assert_eq!(seed, tree_seed(11.25, -8.5, species));
            assert_ne!(seed, tree_seed(11.26, -8.5, species));
        }
    }

    #[test]
    fn leaf_props_take_the_masked_two_sided_path() {
        let props = plaza_foliage(plaza_deck());
        let leaves: Vec<_> = props
            .iter()
            .filter(|prop| prop.texture == Some("cq_leaf_atlas") && prop.lods.is_some())
            .collect();
        assert_eq!(
            leaves.len(),
            tree_placements().len(),
            "one leaf mesh per tree"
        );
        for prop in &leaves {
            assert!(
                prop.double_sided,
                "leaf cards must not lose their back face"
            );
            assert!(prop.alpha_test, "leaf cards need the masked shadow path");
            assert!(prop.cast_shadow);
            let lods = prop.lods.as_ref().unwrap();
            assert!(
                lods.d1 > 4.0 && lods.d2 > lods.d1,
                "tier distances {lods:?}",
                lods = (lods.d1, lods.d2)
            );
            assert!(lods.hysteresis >= 0.1);
        }
        for prop in &props {
            if prop.texture == Some("cq_tree_bark") || prop.texture == Some("cq_planter_stone") {
                assert!(!prop.double_sided);
                assert!(!prop.alpha_test);
                assert!(prop.lods.is_none());
            }
        }
    }

    /// Beds are their own low creeping recipe: hedge cells, flat cards, no tree
    /// cards below the canopy.
    #[test]
    fn beds_use_a_low_creeping_recipe() {
        let deck = plaza_deck();
        let props = plaza_foliage(deck);
        let beds = props
            .iter()
            .find(|prop| prop.texture == Some("cq_leaf_atlas") && prop.lods.is_none())
            .expect("no creeping bed prop");
        assert!(beds.double_sided && beds.alpha_test);
        assert!(!beds.mesh.indices.is_empty());
        let (lo, hi) = bounds(&beds.mesh);
        assert!(
            hi.y - deck < 1.05,
            "bed leaves stand {:.2} m high",
            hi.y - deck
        );
        assert!(lo.y >= deck - 0.05);
        let step = 1.0 / LEAF_ATLAS_GRID as f32;
        for uvs in tri_uvs(&beds.mesh) {
            for uv in uvs {
                let row = (uv.y / step).floor();
                assert_eq!(row as usize, ROW_HEDGE, "bed card uses row {row}");
            }
        }
        // The bed base keeps the existing organic-carve family alive.
        assert!(
            props
                .iter()
                .any(|prop| prop.texture == Some("cq_plaza_hedge"))
        );
    }

    #[test]
    fn planters_and_grates_use_live_destruction_families() {
        let props = plaza_foliage(plaza_deck());
        for family in ["cq_planter_stone", "cq_apple_metal", "cq_plaza_hedge"] {
            assert!(
                props.iter().any(|prop| prop.texture == Some(family)),
                "missing {family}"
            );
        }
        use crate::city_chunks::cbd_demolition;
        for family in ["cq_planter_stone", "cq_apple_metal", "cq_leaf_atlas"] {
            assert!(
                cbd_demolition::for_prop_texture(family).is_some(),
                "{family} is not wired into mesh destruction"
            );
        }
    }

    // -----------------------------------------------------------------------
    // Original atlas + CPU silhouette evidence
    // -----------------------------------------------------------------------

    fn atlas_path() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/maps/chongqing_cbd/textures/cq_leaf_atlas/albedo.png")
    }

    fn load_atlas() -> image::RgbaImage {
        image::open(atlas_path())
            .expect("cq_leaf_atlas/albedo.png is missing; run tools/make_cq_proc_textures.py")
            .to_rgba8()
    }

    fn sample_alpha(atlas: &image::RgbaImage, uv: Vec2) -> f32 {
        let w = atlas.width() as f32;
        let h = atlas.height() as f32;
        let x = (uv.x * w).clamp(0.0, w - 1.0);
        let y = (uv.y * h).clamp(0.0, h - 1.0);
        let x0 = x.floor() as u32;
        let y0 = y.floor() as u32;
        let fx = x - x0 as f32;
        let fy = y - y0 as f32;
        let p = |dx: u32, dy: u32| {
            let px = atlas.get_pixel(
                (x0 + dx).min(atlas.width() - 1),
                (y0 + dy).min(atlas.height() - 1),
            );
            px.0[3] as f32 / 255.0
        };
        let top = p(0, 0) * (1.0 - fx) + p(1, 0) * fx;
        let bottom = p(0, 1) * (1.0 - fx) + p(1, 1) * fx;
        top * (1.0 - fy) + bottom * fy
    }

    /// One orthographic silhouette: returns the mask, its pixel bounds and the
    /// coverage inside the crown's central disc.
    struct Silhouette {
        mask: Vec<u8>,
        w: usize,
        h: usize,
        lo: (usize, usize),
        hi: (usize, usize),
    }

    impl Silhouette {
        fn coverage(&self) -> f32 {
            let mut hit = 0usize;
            for y in self.lo.1..=self.hi.1 {
                for x in self.lo.0..=self.hi.0 {
                    if self.mask[y * self.w + x] > 0 {
                        hit += 1;
                    }
                }
            }
            let area = (self.hi.0 - self.lo.0 + 1) * (self.hi.1 - self.lo.1 + 1);
            hit as f32 / area.max(1) as f32
        }

        fn core_coverage(&self) -> f32 {
            let cx = (self.lo.0 + self.hi.0) as f32 * 0.5;
            let cy = (self.lo.1 + self.hi.1) as f32 * 0.5;
            let rx = (self.hi.0 - self.lo.0) as f32 * 0.5 * 0.45;
            let ry = (self.hi.1 - self.lo.1) as f32 * 0.5 * 0.45;
            let mut hit = 0usize;
            let mut total = 0usize;
            for y in self.lo.1..=self.hi.1 {
                for x in self.lo.0..=self.hi.0 {
                    let dx = (x as f32 - cx) / rx.max(1.0);
                    let dy = (y as f32 - cy) / ry.max(1.0);
                    if dx * dx + dy * dy <= 1.0 {
                        total += 1;
                        if self.mask[y * self.w + x] > 0 {
                            hit += 1;
                        }
                    }
                }
            }
            hit as f32 / total.max(1) as f32
        }

        /// Boundary pixels of the silhouette: ragged leaf edges score much
        /// higher than the circle a blob or an ellipsoid shell would leave.
        fn edge_quotient(&self) -> f32 {
            let mut perimeter = 0usize;
            let mut area = 0usize;
            for y in self.lo.1..=self.hi.1 {
                for x in self.lo.0..=self.hi.0 {
                    if self.mask[y * self.w + x] == 0 {
                        continue;
                    }
                    area += 1;
                    let edge = x == 0
                        || y == 0
                        || x + 1 >= self.w
                        || y + 1 >= self.h
                        || self.mask[y * self.w + x - 1] == 0
                        || self.mask[y * self.w + x + 1] == 0
                        || self.mask[(y - 1) * self.w + x] == 0
                        || self.mask[(y + 1) * self.w + x] == 0;
                    if edge {
                        perimeter += 1;
                    }
                }
            }
            let area = area.max(1) as f32;
            perimeter as f32 * perimeter as f32 / (4.0 * PI * area)
        }
    }

    fn rasterize(
        atlas: &image::RgbaImage,
        mesh: &CpuMesh,
        centre: Vec3,
        yaw: f32,
        size: usize,
    ) -> Silhouette {
        let right = Vec3::new(yaw.cos(), 0.0, yaw.sin());
        let mut lo = Vec3::splat(f32::MAX);
        let mut hi = Vec3::splat(f32::MIN);
        for v in &mesh.verts {
            let p = Vec3::from(v.pos);
            lo = lo.min(p);
            hi = hi.max(p);
        }
        let extent = (hi - lo).max_element().max(0.5);
        let scale = size as f32 / (extent * 1.15);
        let to_px = |p: Vec3| {
            let rel = p - centre;
            (
                size as f32 * 0.5 + rel.dot(right) * scale,
                size as f32 * 0.5 - rel.y * scale,
            )
        };
        let mut mask = vec![0u8; size * size];
        for tri in mesh.indices.chunks_exact(3) {
            let i = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
            let p = [
                Vec3::from(mesh.verts[i[0]].pos),
                Vec3::from(mesh.verts[i[1]].pos),
                Vec3::from(mesh.verts[i[2]].pos),
            ];
            let uv = [
                Vec2::from(mesh.verts[i[0]].uv),
                Vec2::from(mesh.verts[i[1]].uv),
                Vec2::from(mesh.verts[i[2]].uv),
            ];
            let s = [to_px(p[0]), to_px(p[1]), to_px(p[2])];
            let min_x = s[0].0.min(s[1].0).min(s[2].0).floor().max(0.0) as usize;
            let max_x = (s[0].0.max(s[1].0).max(s[2].0).ceil() as usize).min(size - 1);
            let min_y = s[0].1.min(s[1].1).min(s[2].1).floor().max(0.0) as usize;
            let max_y = (s[0].1.max(s[1].1).max(s[2].1).ceil() as usize).min(size - 1);
            let det = (s[1].0 - s[0].0) * (s[2].1 - s[0].1) - (s[2].0 - s[0].0) * (s[1].1 - s[0].1);
            if det.abs() < 1e-5 {
                continue;
            }
            for y in min_y..=max_y {
                for x in min_x..=max_x {
                    let px = x as f32 + 0.5;
                    let py = y as f32 + 0.5;
                    let w0 = ((s[1].1 - s[2].1) * (px - s[2].0)
                        + (s[2].0 - s[1].0) * (py - s[2].1))
                        / det;
                    let w1 = ((s[2].1 - s[0].1) * (px - s[2].0)
                        + (s[0].0 - s[2].0) * (py - s[2].1))
                        / det;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < -0.01 || w1 < -0.01 || w2 < -0.01 {
                        continue;
                    }
                    let uv_sample = uv[0] * w0 + uv[1] * w1 + uv[2] * w2;
                    if sample_alpha(atlas, uv_sample) >= 0.45 {
                        mask[y * size + x] = 1;
                    }
                }
            }
        }
        let mut blo = (usize::MAX, usize::MAX);
        let mut bhi = (0usize, 0usize);
        for y in 0..size {
            for x in 0..size {
                if mask[y * size + x] > 0 {
                    blo = (blo.0.min(x), blo.1.min(y));
                    bhi = (bhi.0.max(x), bhi.1.max(y));
                }
            }
        }
        assert!(blo.0 != usize::MAX, "silhouette is empty");
        Silhouette {
            mask,
            w: size,
            h: size,
            lo: blo,
            hi: bhi,
        }
    }

    fn write_evidence(name: &str, silhouette: &Silhouette) {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../captures/v0212-foliage/cpu");
        if std::fs::create_dir_all(&root).is_err() {
            return;
        }
        let mut image = image::GrayImage::new(silhouette.w as u32, silhouette.h as u32);
        for y in 0..silhouette.h {
            for x in 0..silhouette.w {
                let on = silhouette.mask[y * silhouette.w + x] > 0;
                image.put_pixel(x as u32, y as u32, image::Luma([if on { 235 } else { 18 }]));
            }
        }
        let _ = image.save(root.join(format!("{name}.png")));
    }

    pub(super) fn evidence_enabled() -> bool {
        std::env::var("GTCSA_FOLIAGE_EVIDENCE").is_ok()
    }

    /// The shipped atlas must be an original cutout mask: four non-empty rows,
    /// real holes, no solid cell, and dilated colour under transparent texels so
    /// mips cannot darken a leaf edge.
    #[test]
    fn atlas_is_a_dilated_original_cutout_sheet() {
        let atlas = load_atlas();
        assert_eq!(atlas.width() as usize, LEAF_ATLAS_GRID * 256);
        assert_eq!(atlas.height() as usize, LEAF_ATLAS_GRID * 256);
        let cell = atlas.width() as usize / LEAF_ATLAS_GRID;
        for row in 0..LEAF_ATLAS_GRID {
            for col in 0..LEAF_ATLAS_GRID {
                let mut hit = 0usize;
                let mut opaque = 0usize;
                for y in 0..cell {
                    for x in 0..cell {
                        let p = atlas.get_pixel((col * cell + x) as u32, (row * cell + y) as u32);
                        let a = p.0[3];
                        if a > 127 {
                            hit += 1;
                            if a >= 254 {
                                opaque += 1;
                            }
                        }
                    }
                }
                let coverage = hit as f32 / (cell * cell) as f32;
                assert!(
                    coverage > 0.06 && coverage < 0.70,
                    "cell {row}:{col} coverage {coverage:.2} is not a leaf cutout"
                );
                assert!(
                    (opaque as f32 / cell as f32 / cell as f32) < 0.70,
                    "cell {row}:{col} is a solid stamp"
                );
            }
        }
        // Dilation: transparent texels next to an edge still carry leaf colour,
        // which is what the CPU mip chain averages.
        let mut checked = 0usize;
        for y in 2..atlas.height() - 2 {
            for x in 2..atlas.width() - 2 {
                let p = atlas.get_pixel(x, y);
                if p.0[3] != 0 {
                    continue;
                }
                let neighbour_opaque =
                    [(2i32, 0i32), (-2, 0), (0, 2), (0, -2)]
                        .iter()
                        .any(|(dx, dy)| {
                            atlas
                                .get_pixel((x as i32 + dx) as u32, (y as i32 + dy) as u32)
                                .0[3]
                                > 127
                        });
                if neighbour_opaque {
                    checked += 1;
                    let rgb = p.0[0] as u32 + p.0[1] as u32 + p.0[2] as u32;
                    assert!(rgb > 9, "transparent edge texel at {x},{y} was not dilated");
                }
            }
        }
        assert!(checked > 500, "only {checked} edge texels checked");
        // Hedges are their own row with a lighter, yellower leaf than the
        // evergreens: the sheet must not be one flat green.
        let mean_row = |row: usize| {
            let mut sum = [0u32; 3];
            let mut count = 0u32;
            for y in 0..cell {
                for x in 0..cell {
                    let p = atlas.get_pixel((x) as u32, (row * cell + y) as u32);
                    if p.0[3] > 127 {
                        sum[0] += p.0[0] as u32;
                        sum[1] += p.0[1] as u32;
                        sum[2] += p.0[2] as u32;
                        count += 1;
                    }
                }
            }
            let count = count.max(1);
            Vec3::new(
                sum[0] as f32 / count as f32,
                sum[1] as f32 / count as f32,
                sum[2] as f32 / count as f32,
            )
        };
        let ginkgo = mean_row(ROW_GINKGO);
        let camphor = mean_row(ROW_CAMPHOR);
        assert!(
            ginkgo.y > camphor.y + 8.0 && ginkgo.x > camphor.x + 20.0,
            "ginkgo {ginkgo:?} is not the yellow-green row next to camphor {camphor:?}"
        );
    }

    /// Backlit crown silhouettes from four yaws, per species and tier. Checks
    /// the gate's "no round core, no solid ellipsoid, sky between the leaves"
    /// and that the three species read apart by outline alone.
    #[test]
    fn silhouettes_have_sky_gaps_and_distinct_species_outlines() {
        let atlas = load_atlas();
        let deck = 40.0f32;
        let size = 220usize;
        let mut aspect = Vec::new();
        for species in Species::ALL {
            let crown = build_tree(
                species,
                tree_seed(10.0, 20.0, species),
                Vec3::new(10.0, deck, 20.0),
            );
            let centre = Vec3::new(10.0, deck + crown.crown_centre, 20.0);
            let tiers = [
                ("near", &crown.near),
                ("mid", &crown.mid),
                ("far", &crown.far),
            ];
            let mut per_tier_coverage = Vec::new();
            for (name, mesh) in tiers {
                let mut coverages = Vec::new();
                for yaw in [0.0f32, 0.8, 1.6, 2.4] {
                    let sil = rasterize(&atlas, mesh, centre, yaw, size);
                    if evidence_enabled() {
                        write_evidence(&format!("{}_{}_{:.1}", species.label(), name, yaw), &sil);
                    }
                    let coverage = sil.coverage();
                    assert!(
                        coverage > 0.10,
                        "{} {name} tier covers only {:.2} from yaw {yaw}",
                        species.label(),
                        coverage
                    );
                    assert!(
                        coverage < 0.92,
                        "{} {name} tier is a filled mass ({:.2})",
                        species.label(),
                        coverage
                    );
                    assert!(
                        sil.core_coverage() < 0.98,
                        "{} {name} tier has an opaque round core ({:.2})",
                        species.label(),
                        sil.core_coverage()
                    );
                    assert!(
                        sil.edge_quotient() > 1.6,
                        "{} {name} tier silhouette is too round ({:.2})",
                        species.label(),
                        sil.edge_quotient()
                    );
                    if name == "near" && yaw == 0.0 {
                        aspect.push(
                            (sil.hi.0 - sil.lo.0 + 1) as f32 / (sil.hi.1 - sil.lo.1 + 1) as f32,
                        );
                    }
                    coverages.push(coverage);
                }
                let max = coverages.iter().cloned().fold(0.0f32, f32::max);
                let min = coverages.iter().cloned().fold(f32::MAX, f32::min);
                assert!(
                    max / min.max(0.01) < 2.6,
                    "{} {name} reads as one camera-facing cross ({min:.2}..{max:.2})",
                    species.label()
                );
                per_tier_coverage.push((name, coverages));
            }
            // Mid and far keep most of the near tier's coverage: a distant tier
            // may not thin out into sticks.
            let near: f32 = per_tier_coverage[0].1.iter().sum::<f32>() / 4.0;
            for (name, coverages) in per_tier_coverage.iter().skip(1) {
                let mean: f32 = coverages.iter().sum::<f32>() / 4.0;
                assert!(
                    mean > near * 0.55,
                    "{} {name} keeps only {:.0}% of the near coverage",
                    species.label(),
                    mean / near * 100.0
                );
            }
        }
        // Plane is the wide spreading crown, ginkgo the narrow fan.
        assert!(
            aspect[0] > aspect[1] + 0.10 && aspect[1] > aspect[2] + 0.10,
            "silhouette aspects {:?} do not separate the species",
            aspect
        );
    }

    #[test]
    fn corridor_story_props_are_non_empty_and_grounded() {
        let props = corridor_story_props();
        assert!(
            !props.is_empty(),
            "corridor storytelling props should not be empty"
        );
        for prop in &props {
            assert!(!prop.mesh.indices.is_empty());
            assert!(prop.mesh.verts.len() > 0);
            for v in &prop.mesh.verts {
                assert!(v.pos[0].is_finite() && v.pos[1].is_finite() && v.pos[2].is_finite());
            }
        }
        // Verify key corridor prop families are emitted.
        for expected in [
            "cq_painted_metal",
            "cq_planter_stone",
            "cq_board_concrete",
            "cq_fv_mixed_brick_warm",
            "cq_fv_mixed_awning_canvas",
            "cq_sign_frame_red",
            "cq_led_amber",
            "cq_led_cyan",
            "cq_plaza_hedge",
            "cq_leaf_atlas",
        ] {
            assert!(
                props.iter().any(|p| p.texture == Some(expected)),
                "missing corridor prop family {expected}"
            );
        }
    }

    /// Verifies that every generated tree, treebed/planter, and corridor prop
    /// station sits flush on `terrain_y` (or `deck` inside the flat Jiefangbei
    /// plaza) with a downward skirt below the lowest sloped footprint corner,
    /// and that the corridor is richly populated (not barren).
    #[test]
    fn corridor_trees_and_props_are_flush_and_non_barren() {
        let deck = plaza_deck();
        let trees = tree_placements();
        let mut zone_tree_counts = [0usize; 5];
        for tree in &trees {
            let expected_y = if inside_plaza_deck(tree.x, tree.z) {
                deck
            } else {
                ground_surface_y(tree.x, tree.z)
                    .unwrap_or_else(|| panic!("tree outside slice at ({}, {})", tree.x, tree.z))
            };
            let crown = build_tree(
                tree.species,
                tree_seed(tree.x, tree.z, tree.species),
                Vec3::new(tree.x, expected_y, tree.z),
            );
            let (bark_lo, _) = bounds(&crown.bark);
            assert!(
                bark_lo.y - expected_y <= 0.08,
                "floating tree at ({:.1}, {:.1}): min_y={:.3} vs surface={:.3}",
                tree.x,
                tree.z,
                bark_lo.y,
                expected_y
            );
            // Verify planter skirt extends below the lowest sloped corner.
            let centre = Vec2::new(tree.x, tree.z);
            if planter_clear(centre, Vec2::new(1.45, 1.45), 0.0) {
                let mut stone = MeshBuilder::new();
                let mut soil = MeshBuilder::new();
                push_planter(
                    &mut stone,
                    &mut soil,
                    centre,
                    0.0,
                    Vec2::new(1.45, 1.45),
                    0.48,
                    0.18,
                    expected_y,
                );
                let stone_mesh = stone.into_mesh();
                let (planter_lo, planter_hi) = bounds(&stone_mesh);
                let (_, min_corner_y, _) =
                    footprint_ground_range(centre, 0.0, Vec2::new(1.45, 1.45));
                assert!(
                    planter_lo.y - min_corner_y <= 0.08,
                    "floating planter at ({:.1}, {:.1}): min_y={:.3} vs min_corner_y={:.3}",
                    tree.x,
                    tree.z,
                    planter_lo.y,
                    min_corner_y
                );
                assert!(
                    planter_lo.y <= min_corner_y - 0.12,
                    "planter skirt too shallow at ({:.1}, {:.1}): min_y={:.3} vs min_corner_y={:.3}",
                    tree.x,
                    tree.z,
                    planter_lo.y,
                    min_corner_y
                );
                assert!(planter_hi.y > min_corner_y + 0.30);
            }
            // Count corridor trees by zone.
            let p = Vec2::new(tree.x, tree.z);
            for &(a, b, half_w, zone) in CORRIDOR_SEGS {
                if point_to_seg_dist(p, Vec2::from(a), Vec2::from(b)) <= half_w + 4.0 {
                    zone_tree_counts[zone as usize] += 1;
                    break;
                }
            }
        }
        assert!(
            zone_tree_counts[1] >= 20,
            "Zone 1 Minzu Rd looks barren: only {} trees",
            zone_tree_counts[1]
        );
        assert!(
            zone_tree_counts[3] + zone_tree_counts[4] >= 6,
            "Zones 3/4 Daijiaxiang+Cangbai look barren: only {} trees",
            zone_tree_counts[3] + zone_tree_counts[4]
        );

        // Verify corridor_story_props() contains rich geometry across the
        // entire corridor and that every vertex of grounded meshes sits near
        // or above a valid terrain band (no chunk_ground_y 10-40 m drops!).
        let props = corridor_story_props();
        let total_tris: usize = props.iter().map(|p| tri_count(&p.mesh)).sum();
        assert!(
            total_tris >= 2500,
            "corridor props look barren: only {total_tris} triangles"
        );
        let stone_mesh = props
            .iter()
            .find(|p| p.texture == Some("cq_planter_stone"))
            .expect("missing corridor stone planters");
        let mut max_planter_float = f32::NEG_INFINITY;
        for tri in stone_mesh.mesh.indices.chunks_exact(3) {
            let v0 = Vec3::from(stone_mesh.mesh.verts[tri[0] as usize].pos);
            let v1 = Vec3::from(stone_mesh.mesh.verts[tri[1] as usize].pos);
            let v2 = Vec3::from(stone_mesh.mesh.verts[tri[2] as usize].pos);
            let n = Vec3::from(stone_mesh.mesh.verts[tri[0] as usize].normal);
            // Bottom caps of every stone planter wall must sit below terrain_y.
            if n.y < -0.9 {
                let cx = (v0.x + v1.x + v2.x) / 3.0;
                let cz = (v0.z + v1.z + v2.z) / 3.0;
                let min_y = v0.y.min(v1.y).min(v2.y);
                let sy = terrain_y(cx, cz);
                let delta = min_y - sy;
                max_planter_float = max_planter_float.max(delta);
                assert!(
                    delta <= 0.08,
                    "floating corridor planter bottom at ({cx:.1}, {cz:.1}): min_y={min_y:.3} vs terrain_y={sy:.3} (delta={delta:.3})"
                );
            }
        }
        assert!(
            max_planter_float <= 0.08,
            "worst corridor planter float {max_planter_float:.3} m > 0.08 m"
        );
    }
}
