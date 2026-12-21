//! v0.2.8 解放碑 CBD foliage pass.
//!
//! The v0.2.7 square was stamped from three low-poly spheres per tree and two
//! merged `PropMesh` draws (bark + foliage). This module replaces those stamps
//! with three species at three scales:
//!
//! * **法桐 / plane** — 11 m spreading crown, pale mottled bark, four limbs and
//!   a central leader, nineteen canopy blobs in four tiers;
//! * **香樟 / camphor** — 8.3 m rounded evergreen crown on five low limbs;
//! * **银杏 / ginkgo** — 7.6 m narrow street tree, three upright limbs.
//!
//! Tapered limbs support an inner canopy, alpha-tested leaf clusters and
//! two-sided branch sprays. Each species retains its own shape and tint.
//! The original outer rows are supplemented by paired pedestrian approaches.
//! Planters and grates follow the tree centres. The raised monument beds
//! leave four clear passages aligned to the stair openings.
//!
//! Destruction: stone planters use the `cq_planter_stone` family and grates
//! `cq_apple_metal`; both resolve through
//! [`cbd_demolition::for_prop_texture`](crate::city_chunks::cbd_demolition::for_prop_texture)
//! and register as live meshes. Canopies and shrubs are intentionally left on
//! the organic carve path: a burst tears a local hole in the canopy (the visual
//! reaction) but foliage has no structural shell and never blocks a route.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use engine_render::mesh::{CpuMesh, Vertex};
use glam::{Vec2, Vec3};

use crate::city_chunks::geography_cq::{
    APPLE_PLATFORM_R_M, APPLE_X, APPLE_Z, MONUMENT_X, MONUMENT_Z, PIT_X0, PIT_X1, PIT_Z0, PIT_Z1,
    PLAZA_DECK_Y, PLAZA_PAVEMENT_LIFT_M, PLAZA_SIZE_X_M, PLAZA_SIZE_Z_M, PropMesh, chunk_ground_y,
};

/// UV metres per texture tile for each surface this module emits.
const BARK_TILE_M: f32 = 1.10;
const CANOPY_TILE_M: f32 = 1.65;
const PLANTER_TILE_M: f32 = 1.30;
const SOIL_TILE_M: f32 = 1.10;
const GRATE_TILE_M: f32 = 0.85;
const HEDGE_TILE_M: f32 = 1.15;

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

    fn bark_tint(self) -> Vec3 {
        match self {
            // Plane bark is pale and mottled; the tint lifts the shared brown
            // bark family toward the reference's grey-green trunk.
            Species::Plane => Vec3::new(1.24, 1.20, 1.12),
            Species::Camphor => Vec3::new(0.95, 0.89, 0.82),
            Species::Ginkgo => Vec3::new(1.06, 0.98, 0.88),
        }
    }

    fn canopy_tint(self) -> Vec3 {
        match self {
            Species::Plane => Vec3::new(1.02, 0.89, 0.95),
            Species::Camphor => Vec3::new(0.92, 0.81, 0.88),
            // The street row reads a little warmer, like the reference's late
            // summer ginkgo edge.
            Species::Ginkgo => Vec3::new(1.10, 1.02, 0.74),
        }
    }

    fn canopy_family(self) -> &'static str {
        match self {
            Species::Plane => "cq_tree_foliage_broad",
            Species::Camphor | Species::Ginkgo => "cq_tree_foliage",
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

/// Every tree in the pass: the existing square rows plus the street strips.
pub fn tree_placements() -> Vec<TreePlacement> {
    let mut out = avenue_rows();
    out.extend(strip_trees(&perimeter_strips()));
    out
}

/// Extend the outer rows along the pedestrian approaches. Keep the two
/// crossing axes, sunken court and chandelier ring clear.
fn avenue_rows() -> Vec<TreePlacement> {
    let mut rows = legacy_rows();
    for side in [-1., 1.] {
        for (dx, dz) in [
            (10., 32.),
            (22., 31.),
            (32., 19.),
            (33., 6.),
            (33., -7.),
            (31., -20.),
            (17., -32.),
            (6., -33.),
        ] {
            let p = Vec2::new(MONUMENT_X + side * dx, MONUMENT_Z + dz);
            if planter_clear(p, Vec2::splat(2.5), 0.) {
                rows.push(TreePlacement {
                    x: p.x,
                    z: p.y,
                    species: if dz > 0. {
                        Species::Plane
                    } else {
                        Species::Camphor
                    },
                });
            }
        }
    }
    rows
}

/// Three staggered planting heights, interrupted at each stair. The outer
/// leaves use the same alpha-tested material as the camphor crowns.
pub(super) fn flower_beds(y: f32, inner: f32, outer: f32, gap: f32) -> [PropMesh; 2] {
    let mut shrubs = MeshBuilder::new();
    let mut blooms = MeshBuilder::new();
    for quarter in 0..4 {
        for row in 0..4 {
            let radius = inner + (outer - inner) * (row as f32 + 0.5) / 4.;
            for i in 0..30 {
                let seed = quarter * 120 + row * 30 + i;
                let angle = quarter as f32 * FRAC_PI_2
                    + gap
                    + (FRAC_PI_2 - 2. * gap) * (i as f32 + 0.5) / 30.;
                let r = radius + 0.18 * (hash01(seed, 1, 2) - 0.5);
                let p = Vec3::new(
                    MONUMENT_X + angle.cos() * r,
                    y,
                    MONUMENT_Z + angle.sin() * r,
                );
                let h =
                    0.22 + 0.18 * hash01(seed, 2, 3) + if row == 1 || row == 2 { 0.25 } else { 0. };
                shrubs.blob(
                    p + Vec3::Y * h * 0.35,
                    Vec3::new(0.62, h, 0.62),
                    4,
                    7,
                    0.26,
                    seed,
                );
                if row == 0 || row == 3 {
                    for j in 0..6 {
                        let offset =
                            Vec3::new(hash01(seed, j, 8) - 0.5, 0., hash01(seed, j, 9) - 0.5)
                                * 0.63;
                        let centre = p + offset + Vec3::Y * (h * 1.27 + hash01(seed, j, 7) * 0.14);
                        let tilt = Vec3::new(offset.x * 2., 1., offset.z * 2.).normalize();
                        let radius = 0.045 + 0.035 * hash01(seed, j, 12);
                        blooms.flower(centre, tilt, radius, TAU * hash01(seed, j, 13));
                    }
                }
            }
        }
    }
    shrubs.finish(1.35);
    blooms.finish(0.44);
    [
        prop(
            shrubs.into_mesh(),
            "cq_tree_foliage",
            0.84,
            0.,
            Vec3::new(1.12, 0.90, 0.84),
            true,
        ),
        prop(
            blooms.into_mesh(),
            "cq_petals",
            0.78,
            0.,
            Vec3::splat(1.18),
            false,
        ),
    ]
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

/// Build every foliage prop the square draws.
///
/// The caller appends this to `plaza_props`, so the return type is the existing
/// [`PropMesh`] list and the rest of the map build is untouched.
pub fn plaza_foliage(deck: f32) -> Vec<PropMesh> {
    let mut sprays = MeshBuilder::new();
    let mut plane_bark = MeshBuilder::new();
    let mut plane_canopy = MeshBuilder::new();
    let mut camphor_bark = MeshBuilder::new();
    let mut camphor_canopy = MeshBuilder::new();
    let mut ginkgo_bark = MeshBuilder::new();
    let mut ginkgo_canopy = MeshBuilder::new();
    // A dark inner core per species: the outer shell is sunlit, and its
    // underside would otherwise read as a bright leaf ceiling from below.
    let mut plane_inner = MeshBuilder::new();
    let mut camphor_inner = MeshBuilder::new();
    let mut ginkgo_inner = MeshBuilder::new();
    let mut planter_stone = MeshBuilder::new();
    let mut soil = MeshBuilder::new();
    let mut grates = MeshBuilder::new();
    let mut hedges = MeshBuilder::new();

    for (index, tree) in avenue_rows().into_iter().enumerate() {
        let seed = 0x5EED_0000 ^ (index as u32).wrapping_mul(2_654_435_761);
        let bark = bark_for(
            tree.species,
            &mut plane_bark,
            &mut camphor_bark,
            &mut ginkgo_bark,
        );
        let canopy = canopy_for(
            tree.species,
            &mut plane_canopy,
            &mut camphor_canopy,
            &mut ginkgo_canopy,
        );
        grow_tree(
            bark,
            canopy,
            &mut sprays,
            tree.x,
            tree.z,
            deck,
            tree.species,
            seed,
        );
        grow_inner_canopy(
            inner_for(
                tree.species,
                &mut plane_inner,
                &mut camphor_inner,
                &mut ginkgo_inner,
            ),
            tree.x,
            tree.z,
            deck,
            tree.species,
            seed,
        );
        // Square planter, grate and shrub corners, unless the 2.9 m planter
        // would clip the sunken court or the Apple Store platform.
        let centre = Vec2::new(tree.x, tree.z);
        if planter_clear(centre, Vec2::new(1.45, 1.45), 0.0) {
            push_planter(
                &mut planter_stone,
                &mut soil,
                centre,
                0.0,
                Vec2::new(1.45, 1.45),
                0.48,
                0.18,
                deck,
            );
            push_grate(&mut grates, centre, 0.0, 0.40, 0.52, deck + 0.44);
            // Clipped hedge ring inside the planter: four low boxes with a
            // small opening for the trunk keep the soil covered.
            for (local_centre, half) in [
                (Vec2::new(0.0, 0.84), Vec2::new(1.06, 0.26)),
                (Vec2::new(0.0, -0.84), Vec2::new(1.06, 0.26)),
                (Vec2::new(0.84, 0.0), Vec2::new(0.26, 0.58)),
                (Vec2::new(-0.84, 0.0), Vec2::new(0.26, 0.58)),
            ] {
                push_box(
                    &mut hedges,
                    centre,
                    0.0,
                    local_centre,
                    half,
                    deck + 0.40,
                    deck + 0.76,
                );
            }
        }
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
        // Clipped hedge along the strip, split around a street tree so the
        // trunk has a clear planting gap.
        if strip.tree {
            for sign in [-1.0f32, 1.0] {
                push_box(
                    &mut hedges,
                    strip.centre,
                    strip.yaw,
                    Vec2::new(sign * 2.10, 0.0),
                    Vec2::new(1.55, 0.55),
                    deck + 0.50,
                    deck + 0.88,
                );
            }
        } else {
            push_box(
                &mut hedges,
                strip.centre,
                strip.yaw,
                Vec2::ZERO,
                Vec2::new(3.65, 0.55),
                deck + 0.50,
                deck + 0.88,
            );
        }
        for slot in [-2.8f32, -1.4, 1.4, 2.8] {
            let p = local_to_world(strip.centre, strip.yaw, Vec2::new(slot, 0.0));
            hedges.blob(
                Vec3::new(p.x, deck + 0.88, p.y),
                Vec3::new(0.70, 0.22, 0.50),
                3,
                7,
                0.16,
                0x00C0_FFEE ^ (index as u32).wrapping_mul(977) ^ slot.to_bits(),
            );
        }
        if strip.tree {
            let seed = 0xF011_0000 ^ (index as u32).wrapping_mul(2_246_822_519);
            grow_tree(
                &mut ginkgo_bark,
                &mut ginkgo_canopy,
                &mut sprays,
                strip.centre.x,
                strip.centre.y,
                deck,
                Species::Ginkgo,
                seed,
            );
            grow_inner_canopy(
                &mut ginkgo_inner,
                strip.centre.x,
                strip.centre.y,
                deck,
                Species::Ginkgo,
                seed,
            );
            push_grate(
                &mut grates,
                strip.centre,
                strip.yaw,
                0.24,
                0.42,
                deck + 0.51,
            );
        }
    }

    for (mesh, tile) in [
        (&mut plane_bark, BARK_TILE_M),
        (&mut plane_canopy, CANOPY_TILE_M),
        (&mut camphor_bark, BARK_TILE_M),
        (&mut camphor_canopy, CANOPY_TILE_M),
        (&mut ginkgo_bark, BARK_TILE_M),
        (&mut ginkgo_canopy, CANOPY_TILE_M),
        (&mut plane_inner, CANOPY_TILE_M),
        (&mut camphor_inner, CANOPY_TILE_M),
        (&mut ginkgo_inner, CANOPY_TILE_M),
        (&mut planter_stone, PLANTER_TILE_M),
        (&mut soil, SOIL_TILE_M),
        (&mut grates, GRATE_TILE_M),
        (&mut hedges, HEDGE_TILE_M),
    ] {
        mesh.finish(tile);
    }

    // Preserve the explicit cutout UVs on the branch cards.
    fix_winding(&mut sprays.mesh);
    let props = vec![
        prop(
            sprays.into_mesh(),
            "cq_leaf_spray",
            0.78,
            0.,
            Vec3::new(0.96, 0.86, 0.98),
            false,
        ),
        prop(
            plane_bark.into_mesh(),
            "cq_tree_bark",
            0.90,
            0.0,
            Species::Plane.bark_tint(),
            true,
        ),
        prop(
            plane_canopy.into_mesh(),
            Species::Plane.canopy_family(),
            0.86,
            0.0,
            Species::Plane.canopy_tint(),
            true,
        ),
        prop(
            camphor_bark.into_mesh(),
            "cq_tree_bark",
            0.88,
            0.0,
            Species::Camphor.bark_tint(),
            true,
        ),
        prop(
            camphor_canopy.into_mesh(),
            Species::Camphor.canopy_family(),
            0.84,
            0.0,
            Species::Camphor.canopy_tint(),
            true,
        ),
        prop(
            ginkgo_bark.into_mesh(),
            "cq_tree_bark",
            0.90,
            0.0,
            Species::Ginkgo.bark_tint(),
            true,
        ),
        prop(
            ginkgo_canopy.into_mesh(),
            Species::Ginkgo.canopy_family(),
            0.86,
            0.0,
            Species::Ginkgo.canopy_tint(),
            true,
        ),
        // Dark inner cores: no shadows and a deep tint, so the shaded side of
        // the crown stays dark under the strong daytime ambient.
        prop(
            plane_inner.into_mesh(),
            Species::Plane.canopy_family(),
            0.94,
            0.0,
            Vec3::new(0.34, 0.42, 0.30),
            false,
        ),
        prop(
            camphor_inner.into_mesh(),
            Species::Camphor.canopy_family(),
            0.94,
            0.0,
            Vec3::new(0.30, 0.38, 0.27),
            false,
        ),
        prop(
            ginkgo_inner.into_mesh(),
            Species::Ginkgo.canopy_family(),
            0.94,
            0.0,
            Vec3::new(0.36, 0.34, 0.22),
            false,
        ),
        prop(
            planter_stone.into_mesh(),
            "cq_planter_stone",
            0.80,
            0.0,
            Vec3::new(0.70, 0.68, 0.64),
            true,
        ),
        // The soil is a dark terracotta read; it must not cast a shadow through
        // the planter rim.
        prop(
            soil.into_mesh(),
            "cq_plaza_terracotta",
            0.95,
            0.0,
            Vec3::new(0.36, 0.28, 0.21),
            false,
        ),
        prop(
            grates.into_mesh(),
            "cq_apple_metal",
            0.48,
            0.86,
            Vec3::new(0.34, 0.34, 0.35),
            true,
        ),
        prop(
            hedges.into_mesh(),
            "cq_plaza_hedge",
            0.88,
            0.0,
            Vec3::new(1.02, 1.18, 0.96),
            true,
        ),
    ];
    props
        .into_iter()
        .filter(|prop| !prop.mesh.indices.is_empty())
        .collect()
}

fn bark_for<'a>(
    species: Species,
    plane: &'a mut MeshBuilder,
    camphor: &'a mut MeshBuilder,
    ginkgo: &'a mut MeshBuilder,
) -> &'a mut MeshBuilder {
    match species {
        Species::Plane => plane,
        Species::Camphor => camphor,
        Species::Ginkgo => ginkgo,
    }
}

fn canopy_for<'a>(
    species: Species,
    plane: &'a mut MeshBuilder,
    camphor: &'a mut MeshBuilder,
    ginkgo: &'a mut MeshBuilder,
) -> &'a mut MeshBuilder {
    match species {
        Species::Plane => plane,
        Species::Camphor => camphor,
        Species::Ginkgo => ginkgo,
    }
}

fn inner_for<'a>(
    species: Species,
    plane: &'a mut MeshBuilder,
    camphor: &'a mut MeshBuilder,
    ginkgo: &'a mut MeshBuilder,
) -> &'a mut MeshBuilder {
    match species {
        Species::Plane => plane,
        Species::Camphor => camphor,
        Species::Ginkgo => ginkgo,
    }
}

fn prop(
    mesh: CpuMesh,
    family: &'static str,
    rough: f32,
    metallic: f32,
    tint: Vec3,
    cast_shadow: bool,
) -> PropMesh {
    PropMesh {
        mesh,
        texture: Some(family),
        colour: [1.0, 1.0, 1.0],
        rough,
        metallic,
        tint,
        alpha_blend: false,
        cast_shadow,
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

struct CanopyTier {
    /// Height above the deck.
    y: f32,
    /// Ring radius the satellite blobs sit on.
    ring: f32,
    /// Satellite blob count around the centre blob.
    count: usize,
    rx: f32,
    ry: f32,
    rz: f32,
    /// `false` leaves a hole under the crown so the branch fork stays visible
    /// and the underside is not one flat green disc.
    centre: bool,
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
    blob_rings: usize,
    blob_segments: usize,
    tiers: &'static [CanopyTier],
}

static PLANE: SpeciesShape = SpeciesShape {
    trunk_split: 3.5,
    trunk_r0: 0.34,
    trunk_r1: 0.24,
    leader_top: 7.0,
    leader_r1: 0.07,
    limbs: 4,
    limb_start: 3.0,
    limb_len: 3.5,
    limb_r0: 0.16,
    limb_r1: 0.065,
    twigs: 3,
    twig_len: 1.9,
    blob_rings: 5,
    blob_segments: 8,
    tiers: &[
        CanopyTier {
            y: 6.3,
            ring: 2.8,
            count: 5,
            rx: 2.25,
            ry: 1.75,
            rz: 2.25,
            centre: false,
        },
        CanopyTier {
            y: 7.6,
            ring: 2.5,
            count: 6,
            rx: 2.50,
            ry: 1.95,
            rz: 2.50,
            centre: true,
        },
        CanopyTier {
            y: 9.0,
            ring: 1.7,
            count: 4,
            rx: 2.10,
            ry: 1.60,
            rz: 2.10,
            centre: true,
        },
        CanopyTier {
            y: 10.0,
            ring: 0.0,
            count: 2,
            rx: 1.70,
            ry: 1.30,
            rz: 1.70,
            centre: true,
        },
    ],
};

static CAMPHOR: SpeciesShape = SpeciesShape {
    trunk_split: 2.6,
    trunk_r0: 0.27,
    trunk_r1: 0.19,
    leader_top: 5.2,
    leader_r1: 0.06,
    limbs: 5,
    limb_start: 2.2,
    limb_len: 2.9,
    limb_r0: 0.13,
    limb_r1: 0.05,
    twigs: 2,
    twig_len: 1.5,
    blob_rings: 4,
    blob_segments: 8,
    tiers: &[
        CanopyTier {
            y: 4.8,
            ring: 1.9,
            count: 4,
            rx: 1.70,
            ry: 1.50,
            rz: 1.70,
            centre: false,
        },
        CanopyTier {
            y: 6.0,
            ring: 1.6,
            count: 5,
            rx: 1.90,
            ry: 1.55,
            rz: 1.90,
            centre: true,
        },
        CanopyTier {
            y: 7.1,
            ring: 1.0,
            count: 3,
            rx: 1.50,
            ry: 1.20,
            rz: 1.50,
            centre: true,
        },
    ],
};

static GINKGO: SpeciesShape = SpeciesShape {
    trunk_split: 2.3,
    trunk_r0: 0.20,
    trunk_r1: 0.15,
    leader_top: 4.2,
    leader_r1: 0.05,
    limbs: 3,
    limb_start: 2.0,
    limb_len: 2.4,
    limb_r0: 0.11,
    limb_r1: 0.045,
    twigs: 2,
    twig_len: 1.2,
    blob_rings: 4,
    blob_segments: 7,
    tiers: &[
        CanopyTier {
            y: 4.3,
            ring: 1.2,
            count: 3,
            rx: 1.20,
            ry: 1.15,
            rz: 1.20,
            centre: false,
        },
        CanopyTier {
            y: 5.3,
            ring: 1.0,
            count: 4,
            rx: 1.30,
            ry: 1.25,
            rz: 1.30,
            centre: true,
        },
        CanopyTier {
            y: 6.3,
            ring: 0.6,
            count: 2,
            rx: 1.00,
            ry: 1.00,
            rz: 1.00,
            centre: true,
        },
        CanopyTier {
            y: 7.0,
            ring: 0.0,
            count: 1,
            rx: 0.80,
            ry: 0.80,
            rz: 0.80,
            centre: true,
        },
    ],
};

// ---------------------------------------------------------------------------
// Growth
// ---------------------------------------------------------------------------

fn grow_tree(
    bark: &mut MeshBuilder,
    canopy: &mut MeshBuilder,
    sprays: &mut MeshBuilder,
    x: f32,
    z: f32,
    deck: f32,
    species: Species,
    seed: u32,
) {
    let shape = species.shape();
    let base = Vec3::new(x, deck, z);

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
        }
        // One extra shoot from the limb tip keeps the crown from reading as a
        // bare fork once the lower canopy blobs are shot away.
        let tip_dir = (out * 0.45 + Vec3::Y * 0.88).normalize_or_zero();
        bark.tube(
            tip - Vec3::Y * 0.05,
            tip_dir,
            shape.twig_len * 0.75,
            shape.limb_r1 * 0.55,
            shape.limb_r1 * 0.22,
            5,
            1,
            Vec3::ZERO,
        );
    }

    for (tier_index, tier) in shape.tiers.iter().enumerate() {
        let y = deck + tier.y;
        let centre = Vec3::new(x, y, z);
        let s = 1.04 + 0.16 * hash01(seed, tier_index as u32, 31);
        if tier.centre {
            canopy.blob(
                centre,
                Vec3::new(tier.rx * s, tier.ry * s, tier.rz * s),
                shape.blob_rings,
                shape.blob_segments,
                0.10,
                seed ^ (tier_index as u32 * 97),
            );
        }
        for k in 0..tier.count {
            let a = TAU * k as f32 / tier.count as f32
                + 0.40
                + hash01(seed, tier_index as u32, k as u32) * 0.70;
            let r = tier.ring * (0.96 + 0.44 * hash01(seed, k as u32, tier_index as u32 + 41));
            let dy = (hash01(seed, k as u32, tier_index as u32 + 53) - 0.5) * 0.88;
            let s2 = 0.84 + 0.49 * hash01(seed, k as u32, tier_index as u32 + 61);
            let centre = Vec3::new(x + a.cos() * r, y + dy, z + a.sin() * r);
            // Vary the tilt and depth so the crown edge stays irregular
            // when viewed both from the plaza and through the branches.
            for spray in 0..3 {
                let angle = a + (spray as f32 - 1.) * 1.14;
                let dir = Vec3::new(angle.cos(), 0., angle.sin());
                let u = hash01(seed, spray + 3 * tier_index as u32, k as u32 + 111);
                let p = centre
                    + Vec3::new(dir.x * tier.rx, (u - 0.44) * tier.ry, dir.z * tier.rz) * s2 * 0.82;
                let roll = (u - 0.5) * 0.94;
                let side = (Vec3::Y.cross(dir) + Vec3::Y * roll) * tier.rx * 0.68;
                let lift =
                    (Vec3::Y - dir * (u - 0.55) - Vec3::Y.cross(dir) * roll) * tier.ry * 0.85;
                sprays.spray(p, side, lift);
            }
            canopy.blob(
                centre,
                Vec3::new(tier.rx, tier.ry, tier.rz) * s2 * 0.75,
                shape.blob_rings,
                shape.blob_segments,
                0.32,
                seed ^ (tier_index as u32 * 131) ^ (k as u32 * 17),
            );
        }
    }
}

fn grow_inner_canopy(
    out: &mut MeshBuilder,
    x: f32,
    z: f32,
    deck: f32,
    species: Species,
    seed: u32,
) {
    let shape = species.shape();
    for (index, tier) in shape.tiers.iter().enumerate() {
        // One smaller, darker blob per tier makes a solid inner core; the outer
        // shell's gaps and the open underside then read as shaded foliage.
        out.blob(
            Vec3::new(x, deck + tier.y + 0.10, z),
            Vec3::new(tier.rx * 0.72, tier.ry * 0.72, tier.rz * 0.72),
            4,
            7,
            0.08,
            seed ^ (index as u32).wrapping_mul(211),
        );
    }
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
    let y1 = deck + height;
    // Four wall boxes; the short sides are shortened so the corners do not
    // double up.
    push_box(
        stone,
        centre,
        yaw,
        Vec2::new(0.0, half.y - wall * 0.5),
        Vec2::new(half.x, wall * 0.5),
        deck,
        y1,
    );
    push_box(
        stone,
        centre,
        yaw,
        Vec2::new(0.0, -(half.y - wall * 0.5)),
        Vec2::new(half.x, wall * 0.5),
        deck,
        y1,
    );
    push_box(
        stone,
        centre,
        yaw,
        Vec2::new(half.x - wall * 0.5, 0.0),
        Vec2::new(wall * 0.5, half.y - wall),
        deck,
        y1,
    );
    push_box(
        stone,
        centre,
        yaw,
        Vec2::new(-(half.x - wall * 0.5), 0.0),
        Vec2::new(wall * 0.5, half.y - wall),
        deck,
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

fn push_grate(out: &mut MeshBuilder, centre: Vec2, yaw: f32, inner: f32, outer: f32, y: f32) {
    let mut ring = |a: Vec2, b: Vec2| {
        let p = |local: Vec2| {
            let w = local_to_world(centre, yaw, local);
            Vec3::new(w.x, y, w.y)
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
// Low-poly mesh builder
// ---------------------------------------------------------------------------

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

    fn finish(&mut self, tile: f32) {
        fix_winding(&mut self.mesh);
        for v in &mut self.mesh.verts {
            v.uv = (Vec2::from(v.uv) / tile).to_array();
        }
    }

    fn vertex(&mut self, pos: Vec3, normal: Vec3) -> u32 {
        let index = self.mesh.verts.len() as u32;
        self.mesh.verts.push(Vertex {
            pos: pos.to_array(),
            normal: normal.to_array(),
            uv: [0.0, 0.0],
            tangent: [1.0, 0.0, 0.0, 1.0],
        });
        index
    }

    // Five overlapping petals curve up from the centre. Both faces remain
    // visible at eye height using twenty triangles per bloom.
    fn flower(&mut self, p: Vec3, axis: Vec3, radius: f32, phase: f32) {
        let x = axis.cross(Vec3::Z).normalize();
        let z = axis.cross(x);
        for i in 0..5 {
            let angle = phase + TAU * i as f32 / 5.;
            let ray = x * angle.cos() + z * angle.sin();
            let width = axis.cross(ray) * radius * 0.45;
            let shoulder = p + (ray * 0.60 + axis * 0.21) * radius;
            let tip = p + (ray + axis * 0.53) * radius;
            let n = (axis - ray * 0.53).normalize();
            for normal in [n, -n] {
                self.quad([p, shoulder - width, tip, shoulder + width], normal);
            }
        }
    }

    fn spray(&mut self, p: Vec3, side: Vec3, lift: Vec3) {
        let outward = side.cross(lift).normalize();
        for n in [outward, -outward] {
            let first = self.mesh.verts.len();
            self.quad(
                [
                    p - side - lift,
                    p + side - lift,
                    p + side + lift,
                    p - side + lift,
                ],
                n,
            );
            for (v, uv) in
                self.mesh.verts[first..]
                    .iter_mut()
                    .zip([[0., 1.], [1., 1.], [1., 0.], [0., 0.]])
            {
                v.uv = uv;
                v.tangent = side.normalize().extend(-n.dot(outward).signum()).to_array();
            }
        }
    }

    fn quad(&mut self, points: [Vec3; 4], normal: Vec3) {
        let base = self.vertex(points[0], normal);
        self.vertex(points[1], normal);
        self.vertex(points[2], normal);
        self.vertex(points[3], normal);
        project_face(&mut self.mesh.verts[base as usize..]);
        self.mesh
            .indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    fn quad_n(&mut self, points: [Vec3; 4], normals: [Vec3; 4]) {
        let base = self.vertex(points[0], normals[0]);
        self.vertex(points[1], normals[1]);
        self.vertex(points[2], normals[2]);
        self.vertex(points[3], normals[3]);
        project_face(&mut self.mesh.verts[base as usize..]);
        self.mesh
            .indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    fn tri_n(&mut self, points: [Vec3; 3], normals: [Vec3; 3]) {
        let base = self.vertex(points[0], normals[0]);
        self.vertex(points[1], normals[1]);
        self.vertex(points[2], normals[2]);
        project_face(&mut self.mesh.verts[base as usize..]);
        self.mesh
            .indices
            .extend_from_slice(&[base, base + 1, base + 2]);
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

    /// Closed low-poly ellipsoid with a deterministic per-vertex wobble.
    fn blob(
        &mut self,
        centre: Vec3,
        radii: Vec3,
        rings: usize,
        segments: usize,
        wobble: f32,
        seed: u32,
    ) {
        let rings = rings.max(3);
        let segments = segments.max(3);
        let normal_at = |n: Vec3| {
            Vec3::new(
                n.x / radii.x.max(0.01),
                n.y / radii.y.max(0.01),
                n.z / radii.z.max(0.01),
            )
            .normalize_or_zero()
        };
        let point_at = |n: Vec3, ring: usize, side: usize| {
            let scale = 1.0 + wobble * (hash01(seed, ring as u32, side as u32) * 2.0 - 1.0);
            centre
                + Vec3::new(
                    n.x * radii.x * scale,
                    n.y * radii.y * scale,
                    n.z * radii.z * scale,
                )
        };
        let top = centre + Vec3::Y * radii.y;
        let bottom = centre - Vec3::Y * radii.y;
        let mut bands: Vec<Vec<(Vec3, Vec3)>> = Vec::with_capacity(rings - 2);
        for ring in 1..rings - 1 {
            let theta = PI * ring as f32 / (rings - 1) as f32;
            let mut band = Vec::with_capacity(segments);
            for side in 0..segments {
                let phi = TAU * side as f32 / segments as f32;
                let n = Vec3::new(
                    theta.sin() * phi.cos(),
                    theta.cos(),
                    theta.sin() * phi.sin(),
                );
                band.push((point_at(n, ring, side), normal_at(n)));
            }
            bands.push(band);
        }
        let top_normal = Vec3::Y;
        let bottom_normal = Vec3::NEG_Y;
        // Top fan.
        for side in 0..segments {
            let next = (side + 1) % segments;
            if let Some(first) = bands.first() {
                self.tri_n(
                    [top, first[side].0, first[next].0],
                    [top_normal, first[side].1, first[next].1],
                );
            }
        }
        // Middle bands.
        for band in 0..bands.len().saturating_sub(1) {
            for side in 0..segments {
                let next = (side + 1) % segments;
                let a = bands[band][side];
                let b = bands[band][next];
                let c = bands[band + 1][next];
                let d = bands[band + 1][side];
                self.quad_n([a.0, b.0, c.0, d.0], [a.1, b.1, c.1, d.1]);
            }
        }
        // Bottom fan.
        for side in 0..segments {
            let next = (side + 1) % segments;
            if let Some(last) = bands.last() {
                self.tri_n(
                    [bottom, last[next].0, last[side].0],
                    [bottom_normal, last[next].1, last[side].1],
                );
            }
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

/// Use one projection per primitive. Projecting each smooth vertex through
/// a different plane interpolates hundreds of metres across one leaf cluster,
/// forcing the shader to sample the last, nearly solid mip.
fn project_face(face: &mut [Vertex]) {
    let axis = face
        .iter()
        .map(|v| Vec3::from(v.normal))
        .sum::<Vec3>()
        .normalize_or_zero();
    let u = if axis.y.abs() > 0.7 {
        Vec3::X
    } else {
        Vec3::Y.cross(axis).normalize_or_zero()
    };
    let v = axis.cross(u).normalize_or_zero();
    for vertex in face {
        let p = Vec3::from(vertex.pos);
        let n = Vec3::from(vertex.normal);
        vertex.uv = [p.dot(u), p.dot(v)];
        let tangent = (u - n * n.dot(u))
            .try_normalize()
            .unwrap_or_else(|| n.any_orthonormal_vector());
        vertex.tangent = tangent.extend(1.).to_array();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tri_count(mesh: &CpuMesh) -> usize {
        mesh.indices.len() / 3
    }

    #[test]
    fn three_species_hold_three_distinct_scales() {
        let deck = plaza_deck();
        let props = plaza_foliage(deck);
        let canopy = |family: &str| {
            props
                .iter()
                .find(|prop| prop.texture == Some(family))
                .unwrap_or_else(|| panic!("no {family} canopy"))
        };
        let height = |prop: &PropMesh| {
            prop.mesh
                .verts
                .iter()
                .map(|v| v.pos[1])
                .fold(f32::NEG_INFINITY, f32::max)
                - deck
        };
        let width = |prop: &PropMesh| {
            let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
            for v in &prop.mesh.verts {
                lo = lo.min(v.pos[0]);
                hi = hi.max(v.pos[0]);
            }
            hi - lo
        };
        let plane = canopy("cq_tree_foliage_broad");
        let camphor = props
            .iter()
            .filter(|prop| prop.texture == Some("cq_tree_foliage"))
            .next()
            .expect("camphor canopy");
        let ginkgo = props
            .iter()
            .filter(|prop| prop.texture == Some("cq_tree_foliage"))
            .nth(1)
            .expect("ginkgo canopy");
        assert!(
            height(plane) > height(camphor) + 2.0,
            "plane {:.1} m vs camphor {:.1} m",
            height(plane),
            height(camphor)
        );
        assert!(
            height(camphor) > height(ginkgo) + 0.3,
            "camphor {:.1} m vs ginkgo {:.1} m",
            height(camphor),
            height(ginkgo)
        );
        assert!(
            width(plane) > width(camphor) + 2.0,
            "plane crown {:.1} m vs camphor {:.1} m",
            width(plane),
            width(camphor)
        );
    }

    #[test]
    fn placement_keeps_the_square_rows_and_clearances() {
        let legacy = legacy_rows();
        assert_eq!(legacy.len(), 19, "the existing 19 cleared square slots");
        for tree in &legacy {
            let to_apple = ((tree.x - APPLE_X).powi(2) + (tree.z - APPLE_Z).powi(2)).sqrt();
            let to_monument =
                ((tree.x - MONUMENT_X).powi(2) + (tree.z - MONUMENT_Z).powi(2)).sqrt();
            assert!(to_apple >= APPLE_PLATFORM_R_M + 4.7);
            assert!(to_monument >= 27.0);
            let (px0, px1, pz0, pz1) = plaza_bounds();
            assert!(tree.x > px0 && tree.x < px1 && tree.z > pz0 && tree.z < pz1);
        }
        let all = tree_placements();
        assert!(all.len() > legacy.len(), "the street strips add trees");
        let ginkgo = all
            .iter()
            .filter(|tree| tree.species == Species::Ginkgo)
            .count();
        assert!(ginkgo >= 6, "only {ginkgo} ginkgo street trees");
    }

    #[test]
    fn canopy_density_replaces_the_three_sphere_stamps() {
        let deck = plaza_deck();
        let props = plaza_foliage(deck);
        let trees = tree_placements().len();
        let canopy_tris: usize = props
            .iter()
            .filter(|prop| {
                prop.texture == Some("cq_tree_foliage")
                    || prop.texture == Some("cq_tree_foliage_broad")
                    || prop.texture == Some("cq_leaf_spray")
            })
            .map(|prop| tri_count(&prop.mesh))
            .sum();
        let bark_tris: usize = props
            .iter()
            .filter(|prop| prop.texture == Some("cq_tree_bark"))
            .map(|prop| tri_count(&prop.mesh))
            .sum();
        // The v0.2.7 stamp carried 300 canopy triangles and 16 bark triangles
        // per tree: 19 trees = 6,004 triangles in two draws.
        let legacy_tris = 19 * (16 + 300);
        let total = canopy_tris + bark_tris;
        let pass_tris: usize = props.iter().map(|prop| tri_count(&prop.mesh)).sum();
        let species = Species::ALL
            .iter()
            .map(|species| {
                tree_placements()
                    .iter()
                    .filter(|tree| tree.species == *species)
                    .count()
            })
            .collect::<Vec<_>>();
        println!(
            "[foliage] trees={trees} species={species:?} props={} canopy_tris={canopy_tris} bark_tris={bark_tris} tree_tris={total} pass_tris={pass_tris} legacy={legacy_tris}",
            props.len()
        );
        assert!(
            total > legacy_tris * 4,
            "only {total} tree triangles, not a denser replacement"
        );
        assert!(
            total < 60_000,
            "{total} tree triangles exceeds the foliage budget"
        );
        // Branch structure: the bark is no longer a tube per tree.
        assert!(
            bark_tris > 1_500,
            "bark carries {bark_tris} triangles; trunks/branches are still tubes"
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
        for family in ["cq_planter_stone", "cq_apple_metal"] {
            assert!(
                cbd_demolition::for_prop_texture(family).is_some(),
                "{family} is not wired into mesh destruction"
            );
        }
    }
}
