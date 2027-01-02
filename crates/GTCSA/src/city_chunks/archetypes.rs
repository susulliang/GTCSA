//! Ten Hong Kong building archetypes and their procedural massing meshes
//! (workstream C2).
//!
//! Every lot in `assets/maps/hk_downtown/building_lots.json` names one of the
//! ten archetypes in [`Archetype`].  [`build_chunk_mesh`] turns a chunk's lots
//! into:
//!
//! * `high_batches` — one bevel-shaded [`CpuMesh`] per facade material, built
//!   from storey-snapped, real-world-scaled UVs and the same rounded edge normals
//!   the v0.2.1 hero geometry uses;
//! * one `hlod` [`CpuMesh`] — every hull in the chunk collapsed into a single
//!   mesh whose faces sample the `4 x 4` facade atlas, budgeted to
//!   `800..=1500` triangles so it renders as one draw call beyond `220 m`.
//!
//! The four C1 hero chunks never reach this module: they are `authored` in the
//! lot document and keep the `map_hk_cyberpunk` geometry byte-for-byte.

#![allow(dead_code)] // public generator surface consumed by phase G / tooling

use std::collections::HashMap;

use engine_core::Aabb;
use engine_render::mesh::{CpuMesh, Vertex, rounded_box_normal};
use glam::{Quat, Vec2, Vec3};

use crate::city_chunks::frontage::{
    FaceSignRequest, FrontSide, FrontagePlan, SignMount, SignOwner, SignPlan, plan_street,
    procedural_frontage,
};
use crate::city_chunks::geography::{CITY_CHUNK_SIZE_M, HERO_ENVELOPE_MAX, HERO_ENVELOPE_MIN};

/// Real-world floor-to-floor height the window families are derived against.
///
/// v0.2.7 W1: this is no longer the UV denominator.  It is the *reference
/// storey* that, multiplied by the measured number of storeys in a pack, gives
/// that pack's physical repeat (see [`FACADE_EXTENTS`]).  It stays 3.6 m because
/// it is also the height the generator stacks floors at, so a 3.6 m floor still
/// lands one texture storey high on every window family.
pub const STOREY_MODULE_M: f32 = 3.6;
/// Real-world brick course: a 65 mm brick plus a 10 mm joint.
pub const BRICK_COURSE_M: f32 = 0.075;
/// Real-world brick stretcher: 215 mm brick plus a 10 mm joint.
pub const BRICK_STRETCHER_M: f32 = 0.225;
/// Real-world Hong Kong footway block module (HyD 300 x 300 x 60 mm).
pub const PAVER_MODULE_M: f32 = 0.30;
/// Far-field triangle floor for one chunk HLOD.
pub const HLOD_MIN_TRIS: usize = 800;
/// Far-field triangle ceiling for one chunk HLOD.
pub const HLOD_MAX_TRIS: usize = 1_500;
/// Parcels per chunk whose HLOD keeps the crown, podium, sign fin and facade
/// fins.  D6 density raises some chunks to 20+ lots; the remaining parcels fall
/// back to the single 28-triangle prism so the far field stays one draw under
/// [`HLOD_MAX_TRIS`].
pub const HLOD_DETAILED_LOTS: usize = 10;
/// Fixed seed for the generated city's storefront signage.  A reload of the same
/// world reproduces every tenancy and every board artwork.
pub const STOREFRONT_SIGN_SEED: u64 = 0x5A17_2024;

// ---------------------------------------------------------------------------
// Facade materials (the 12 CC0 ambientCG packs, atlas tile order)
// ---------------------------------------------------------------------------

/// One of the twelve CC0 facade packs moved to `assets/textures/hk_facades/`.
///
/// The declaration order is the `4 x 4` atlas tile order, and it matches
/// `assets/textures/hk_facades/facades_manifest.json`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FacadeMaterial {
    CurtainGlassModern,
    CurtainGlassWarm,
    OfficeConcreteGrid,
    BrutalistBoardConcrete,
    HkMosaicTileTeal,
    HkMosaicTileCream,
    TerrazzoPodiumStone,
    CorrugatedRollShutter,
    WeatheredRedBrick,
    GraniteRetainingWall,
    WetHkAsphalt,
    SidewalkPavingBlocks,
}

impl FacadeMaterial {
    pub const ALL: [FacadeMaterial; 12] = [
        Self::CurtainGlassModern,
        Self::CurtainGlassWarm,
        Self::OfficeConcreteGrid,
        Self::BrutalistBoardConcrete,
        Self::HkMosaicTileTeal,
        Self::HkMosaicTileCream,
        Self::TerrazzoPodiumStone,
        Self::CorrugatedRollShutter,
        Self::WeatheredRedBrick,
        Self::GraniteRetainingWall,
        Self::WetHkAsphalt,
        Self::SidewalkPavingBlocks,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::CurtainGlassModern => "curtain_glass_modern",
            Self::CurtainGlassWarm => "curtain_glass_warm",
            Self::OfficeConcreteGrid => "office_concrete_grid",
            Self::BrutalistBoardConcrete => "brutalist_board_concrete",
            Self::HkMosaicTileTeal => "hk_mosaic_tile_teal",
            Self::HkMosaicTileCream => "hk_mosaic_tile_cream",
            Self::TerrazzoPodiumStone => "terrazzo_podium_stone",
            Self::CorrugatedRollShutter => "corrugated_roll_shutter",
            Self::WeatheredRedBrick => "weathered_red_brick",
            Self::GraniteRetainingWall => "granite_retaining_wall",
            Self::WetHkAsphalt => "wet_hk_asphalt",
            Self::SidewalkPavingBlocks => "sidewalk_paving_blocks",
        }
    }

    /// Texture directory relative to the repository root.
    pub fn dir(self) -> String {
        format!("assets/textures/hk_facades/{}", self.id())
    }

    pub const fn atlas_tile(self) -> u8 {
        self.index() as u8
    }

    /// Fallback albedo used when a texture directory is unavailable.
    pub const fn fallback_rgb(self) -> Vec3 {
        match self {
            Self::CurtainGlassModern => Vec3::new(0.30, 0.44, 0.50),
            Self::CurtainGlassWarm => Vec3::new(0.66, 0.52, 0.34),
            Self::OfficeConcreteGrid => Vec3::new(0.62, 0.62, 0.60),
            Self::BrutalistBoardConcrete => Vec3::new(0.52, 0.51, 0.48),
            Self::HkMosaicTileTeal => Vec3::new(0.36, 0.50, 0.48),
            Self::HkMosaicTileCream => Vec3::new(0.72, 0.65, 0.52),
            Self::TerrazzoPodiumStone => Vec3::new(0.68, 0.66, 0.62),
            Self::CorrugatedRollShutter => Vec3::new(0.46, 0.47, 0.46),
            Self::WeatheredRedBrick => Vec3::new(0.48, 0.30, 0.25),
            Self::GraniteRetainingWall => Vec3::new(0.50, 0.49, 0.46),
            Self::WetHkAsphalt => Vec3::new(0.17, 0.18, 0.19),
            Self::SidewalkPavingBlocks => Vec3::new(0.52, 0.51, 0.48),
        }
    }

    pub const fn roughness(self) -> f32 {
        match self {
            Self::CurtainGlassModern | Self::CurtainGlassWarm => 0.18,
            Self::OfficeConcreteGrid | Self::BrutalistBoardConcrete => 0.72,
            Self::HkMosaicTileTeal | Self::HkMosaicTileCream => 0.42,
            Self::TerrazzoPodiumStone => 0.34,
            Self::CorrugatedRollShutter => 0.48,
            Self::WeatheredRedBrick | Self::GraniteRetainingWall => 0.82,
            Self::WetHkAsphalt => 0.38,
            Self::SidewalkPavingBlocks => 0.68,
        }
    }

    pub const fn metallic(self) -> f32 {
        match self {
            Self::CurtainGlassModern | Self::CurtainGlassWarm => 0.55,
            Self::CorrugatedRollShutter => 0.65,
            Self::OfficeConcreteGrid => 0.12,
            _ => 0.0,
        }
    }
}

// ---------------------------------------------------------------------------
// Ground material mapping (v0.3.1 WS-P0F)
// ---------------------------------------------------------------------------

/// Wave-0 ground texture bake root (`tools/fixtures/ground_textures.json`).
pub const GROUND_TEXTURES_ROOT: &str = "assets/textures/ground";

/// Relative path from the Chongqing prop texture family directory
/// (`assets/maps/chongqing_cbd/textures/<family>`) to the ground bake root.
///
/// `PropMesh::texture` families are resolved as
/// `assets/maps/chongqing_cbd/textures/<family>` by the map builder, while the
/// Wave-0 ground sets live under `assets/textures/ground/<set>`. A ground
/// family is therefore the prefix below plus the set directory name; the
/// resolved path contains the `textures/ground/` segment that
/// `PbrMaterial::from_dir_*` recognises, so the full ground stack (macro
/// variation, seam map, height/POM, world-space stochastic tiling) binds with
/// no map-builder change.
pub const GROUND_FAMILY_PREFIX: &str = "../../../textures/ground/";

/// Ground family: grey granite setts 0.6 x 0.3 m, running bond (2.4 m tile).
pub const GROUND_GRANITE_PAVERS_RUNNING_BOND: &str =
    "../../../textures/ground/granite_pavers_running_bond";
/// Ground family: grey granite pavers 0.3 x 0.15 m, herringbone (2.4 m tile).
pub const GROUND_GRANITE_PAVERS_HERRINGBONE: &str =
    "../../../textures/ground/granite_pavers_herringbone";
/// Ground family: honed light-grey granite slabs 1.2 x 1.2 m (2.4 m tile).
pub const GROUND_GRANITE_SLABS: &str = "../../../textures/ground/granite_slabs";
/// Ground family: concrete pavers 0.4 x 0.2 m, running bond (1.6 m tile).
pub const GROUND_CONCRETE_PAVERS: &str = "../../../textures/ground/concrete_pavers";
/// Ground family: clay brick herringbone 0.2 x 0.1 m (1.6 m tile).
pub const GROUND_BRICK_HERRINGBONE: &str = "../../../textures/ground/brick_herringbone";
/// Ground family: polished terrazzo with brass divider strips (2.4 m tile).
pub const GROUND_TERRAZZO_INTERIOR: &str = "../../../textures/ground/terrazzo_interior";
/// Ground family: yellow tactile warning paving 0.3 m tiles (0.6 m tile).
pub const GROUND_TACTILE_YELLOW: &str = "../../../textures/ground/tactile_yellow";
/// Ground family: dark planting soil with bark mulch (2.0 m tile).
pub const GROUND_SOIL_MULCH: &str = "../../../textures/ground/soil_mulch";
/// Ground family: long granite kerb stones 1.0 x 0.5 m (2.0 m tile).
pub const GROUND_CURB_GRANITE: &str = "../../../textures/ground/curb_granite";
/// Ground family: loose roof-ballast gravel (2.0 m tile).
pub const GROUND_ROOF_GRAVEL: &str = "../../../textures/ground/roof_gravel";
/// Ground family: fine dense-graded asphalt (2.4 m tile).
pub const GROUND_ASPHALT_FINE: &str = "../../../textures/ground/asphalt_fine";
/// Ground family: coarse exposed-aggregate asphalt (2.4 m tile).
pub const GROUND_ASPHALT_COARSE: &str = "../../../textures/ground/asphalt_coarse";

/// Every ground texture set shipped by the Wave-0 bake, in manifest order.
pub const GROUND_FAMILIES: [&str; 12] = [
    GROUND_GRANITE_PAVERS_RUNNING_BOND,
    GROUND_GRANITE_PAVERS_HERRINGBONE,
    GROUND_GRANITE_SLABS,
    GROUND_CONCRETE_PAVERS,
    GROUND_BRICK_HERRINGBONE,
    GROUND_CURB_GRANITE,
    GROUND_TACTILE_YELLOW,
    GROUND_ASPHALT_FINE,
    GROUND_ASPHALT_COARSE,
    GROUND_TERRAZZO_INTERIOR,
    GROUND_SOIL_MULCH,
    GROUND_ROOF_GRAVEL,
];

/// Ground set directory name for a prop texture family, when `family` is a
/// ground family (e.g. `granite_slabs`), or `None` for a legacy CQ family.
pub fn ground_family_set(family: &str) -> Option<&str> {
    family.strip_prefix(GROUND_FAMILY_PREFIX)
}

/// Asset-relative directory a prop texture family resolves to.
///
/// Ground families resolve to `assets/textures/ground/<set>`; every other
/// family keeps the legacy `assets/maps/chongqing_cbd/textures/<family>` path.
pub fn prop_texture_dir(family: &str) -> String {
    match ground_family_set(family) {
        Some(set) => format!("{GROUND_TEXTURES_ROOT}/{set}"),
        None => format!("assets/maps/chongqing_cbd/textures/{family}"),
    }
}

/// World metres covered by one tile of a ground set (manifest `tile_metres`),
/// falling back to the modal 2.4 m for unknown sets.
pub fn ground_family_tile_metres(family: &str) -> f32 {
    match ground_family_set(family) {
        Some(set) => engine_render::material::ground_tile_metres(set),
        None => engine_render::material::GROUND_DEFAULT_TILE_METRES,
    }
}

// ---------------------------------------------------------------------------
// Physical extents (`metres_per_repeat_uv`), v0.2.7 W1
// ---------------------------------------------------------------------------

/// Where one family is projected, so a family that appears twice has to declare
/// both uses instead of inheriting one repeat by accident.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SurfaceRole {
    /// Vertical building elevation: U along the wall tangent, V up gravity.
    Wall,
    /// Horizontal apron / plate at lot level.
    Plate,
    /// Carriageway ribbon: U along cumulative station, V across.
    Road,
    /// Footway ribbon: U along cumulative station, V across.
    Walk,
    /// Curb face: U along cumulative station, V up the 0.12 m face.
    Curb,
    /// Bridge deck, fascia and pier: U along the run, V across or up.
    Deck,
    /// Shop sign board: one artwork per face, no family grain.
    Sign,
}

impl SurfaceRole {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Wall => "wall",
            Self::Plate => "plate",
            Self::Road => "road",
            Self::Walk => "walk",
            Self::Curb => "curb",
            Self::Deck => "deck",
            Self::Sign => "sign",
        }
    }
}

/// One family's measured physical repeat and the derivation behind it.
///
/// `modules_u` / `modules_v` are feature counts measured on the pack's own
/// albedo by `tools/report_v027_extents.py` (dominant pitch of the gradient
/// profile, cross-checked against the pixel counts in
/// `captures/v027/w1-uv-scale/`).  `reference_u_m` / `reference_v_m` are
/// `(min, nominal, max)` real-world sizes of that feature from building
/// practice, not from the texture.  `metres_u` / `metres_v` is the published
/// `metres_per_repeat_uv`, and `tolerance_m` is how far the measured value may
/// sit from `modules * nominal` before the table is treated as unverified.
#[derive(Clone, Copy, Debug)]
pub struct FacadeExtent {
    pub material: FacadeMaterial,
    pub feature_u: &'static str,
    pub feature_v: &'static str,
    pub modules_u: f32,
    pub modules_v: f32,
    pub reference_u_m: (f32, f32, f32),
    pub reference_v_m: (f32, f32, f32),
    pub metres_u: f32,
    pub metres_v: f32,
    pub tolerance_m: f32,
}

impl FacadeExtent {
    /// Module size the published repeat implies along U.
    pub fn implied_u_m(&self) -> f32 {
        self.metres_u / self.modules_u.max(1e-6)
    }

    /// Module size the published repeat implies along V.
    pub fn implied_v_m(&self) -> f32 {
        self.metres_v / self.modules_v.max(1e-6)
    }

    /// True when the published repeat keeps U's real-world module in range.
    pub fn u_in_range(&self) -> bool {
        let (lo, _, hi) = self.reference_u_m;
        implied_within(self.implied_u_m(), lo, hi)
    }

    /// True when the published repeat keeps V's real-world module in range.
    pub fn v_in_range(&self) -> bool {
        let (lo, _, hi) = self.reference_v_m;
        implied_within(self.implied_v_m(), lo, hi)
    }
}

fn implied_within(value: f32, lo: f32, hi: f32) -> bool {
    value.is_finite() && value >= lo && value <= hi
}

/// The twelve shipping families in [`FacadeMaterial::ALL`] order.
///
/// Derivation and tolerances: `docs/v0.2.7-w1-uv-scale.md` section 2.  The
/// counts here are the measurement output; the metres are
/// `modules * reference nominal`, rounded to 0.05 m.
pub const FACADE_EXTENTS: [FacadeExtent; 12] = [
    // 32 window panes across, 8 storeys up.  A 0.9 m curtain-wall pane and a
    // 3.6 m floor make the square 1K capture 28.8 m on both axes.
    FacadeExtent {
        material: FacadeMaterial::CurtainGlassModern,
        feature_u: "window pane (mullion bay)",
        feature_v: "storey band",
        modules_u: 32.0,
        modules_v: 8.0,
        reference_u_m: (0.60, 0.90, 1.50),
        reference_v_m: (2.90, 3.60, 4.50),
        metres_u: 28.8,
        metres_v: 28.8,
        tolerance_m: 1.5,
    },
    // 16 bays across; 8 storeys up.
    FacadeExtent {
        material: FacadeMaterial::CurtainGlassWarm,
        feature_u: "window bay",
        feature_v: "storey band",
        modules_u: 16.0,
        modules_v: 8.0,
        reference_u_m: (1.20, 1.80, 2.40),
        reference_v_m: (2.90, 3.60, 4.50),
        metres_u: 28.8,
        metres_v: 28.8,
        tolerance_m: 3.0,
    },
    // 14 mullion bays across; 8 spandrel bands up.
    FacadeExtent {
        material: FacadeMaterial::OfficeConcreteGrid,
        feature_u: "mullion bay",
        feature_v: "spandrel band (storey)",
        modules_u: 14.0,
        modules_v: 8.0,
        reference_u_m: (1.50, 2.06, 2.40),
        reference_v_m: (2.90, 3.60, 4.50),
        metres_u: 28.8,
        metres_v: 28.8,
        tolerance_m: 1.5,
    },
    // Aperiodic board-formed concrete: 4 form-board bands up the 512 px axis,
    // 8 across the 1024 px axis.  A 250 mm board keeps the source's 2:1 aspect
    // with square texels, which is why U is 2 m and V is 1 m.
    FacadeExtent {
        material: FacadeMaterial::BrutalistBoardConcrete,
        feature_u: "form-board width",
        feature_v: "form-board width",
        modules_u: 8.0,
        modules_v: 4.0,
        reference_u_m: (0.20, 0.25, 0.30),
        reference_v_m: (0.20, 0.25, 0.30),
        metres_u: 2.0,
        metres_v: 1.0,
        tolerance_m: 0.40,
    },
    // 6 x 6 mosaic modules, 250 mm each.
    FacadeExtent {
        material: FacadeMaterial::HkMosaicTileTeal,
        feature_u: "mosaic module",
        feature_v: "mosaic module",
        modules_u: 6.0,
        modules_v: 6.0,
        reference_u_m: (0.15, 0.25, 0.35),
        reference_v_m: (0.15, 0.25, 0.35),
        metres_u: 1.5,
        metres_v: 1.5,
        tolerance_m: 0.60,
    },
    // 8 modules across, 6 up.
    FacadeExtent {
        material: FacadeMaterial::HkMosaicTileCream,
        feature_u: "mosaic module",
        feature_v: "mosaic module",
        modules_u: 8.0,
        modules_v: 6.0,
        reference_u_m: (0.15, 0.25, 0.35),
        reference_v_m: (0.15, 0.25, 0.35),
        metres_u: 2.0,
        metres_v: 1.5,
        tolerance_m: 0.60,
    },
    // Aperiodic cast terrazzo: chips at 128 per tile, 8 mm each.
    FacadeExtent {
        material: FacadeMaterial::TerrazzoPodiumStone,
        feature_u: "aggregate chip",
        feature_v: "aggregate chip",
        modules_u: 128.0,
        modules_v: 128.0,
        reference_u_m: (0.005, 0.008, 0.015),
        reference_v_m: (0.005, 0.008, 0.015),
        metres_u: 1.0,
        metres_v: 1.0,
        tolerance_m: 0.30,
    },
    // 33 roll-shutter ribs at a 76 mm pitch.  The rib count is the least
    // certain measurement here (fine periodic detail aliases), which is why the
    // tolerance is the widest of the cadence families.
    FacadeExtent {
        material: FacadeMaterial::CorrugatedRollShutter,
        feature_u: "slat rib",
        feature_v: "slat rib",
        modules_u: 33.0,
        modules_v: 33.0,
        reference_u_m: (0.060, 0.076, 0.100),
        reference_v_m: (0.060, 0.076, 0.100),
        metres_u: 2.5,
        metres_v: 2.5,
        tolerance_m: 0.60,
    },
    // 12 stretchers across, 16 courses up.  A brick wall photographed square is
    // physically 2.7 x 1.2 m, so U and V differ by design, not by error.
    FacadeExtent {
        material: FacadeMaterial::WeatheredRedBrick,
        feature_u: "brick stretcher",
        feature_v: "brick course",
        modules_u: 12.0,
        modules_v: 16.0,
        reference_u_m: (0.20, 0.225, 0.25),
        reference_v_m: (0.065, 0.075, 0.095),
        metres_u: 2.7,
        metres_v: 1.2,
        tolerance_m: 0.25,
    },
    // Upstream Bricks090: 6 stretchers across, 18 courses up.
    FacadeExtent {
        material: FacadeMaterial::GraniteRetainingWall,
        feature_u: "brick stretcher",
        feature_v: "brick course",
        modules_u: 6.0,
        modules_v: 18.0,
        reference_u_m: (0.20, 0.225, 0.25),
        reference_v_m: (0.065, 0.075, 0.095),
        metres_u: 1.35,
        metres_v: 1.35,
        tolerance_m: 0.25,
    },
    // Aperiodic asphalt: 73 x 114 aggregate clusters per tile; 2 m puts the
    // chips at 17-27 mm, a wearing course, where 4 m put them at 35-55 mm.
    FacadeExtent {
        material: FacadeMaterial::WetHkAsphalt,
        feature_u: "aggregate chip",
        feature_v: "aggregate chip",
        modules_u: 73.0,
        modules_v: 114.0,
        reference_u_m: (0.010, 0.015, 0.030),
        reference_v_m: (0.010, 0.015, 0.030),
        metres_u: 2.0,
        metres_v: 2.0,
        tolerance_m: 0.50,
    },
    // 12 blocks along the run, 7 across it: a 300 mm block is square at
    // 3.6 x 2.1 m, which is the measured form of the "2 m V repeat".
    FacadeExtent {
        material: FacadeMaterial::SidewalkPavingBlocks,
        feature_u: "paver unit",
        feature_v: "paver unit",
        modules_u: 12.0,
        modules_v: 7.0,
        reference_u_m: (0.20, 0.30, 0.40),
        reference_v_m: (0.20, 0.30, 0.40),
        metres_u: 3.6,
        metres_v: 2.1,
        tolerance_m: 0.35,
    },
];

/// Every place a shipping family is projected, with the repeat that use gets.
///
/// The list exists so [`extent_qa_failures`] can prove that a family appearing
/// on two surfaces (plate and footway, shutter and bridge) resolves the same
/// physical repeat on both, instead of the second use inheriting a number from
/// whatever code path drew it.
pub const SHIPPING_USES: &[(FacadeMaterial, SurfaceRole, f32, f32)] = &[
    // Walls: U along the wall tangent, V up gravity.
    (
        FacadeMaterial::CurtainGlassModern,
        SurfaceRole::Wall,
        28.8,
        28.8,
    ),
    (
        FacadeMaterial::CurtainGlassWarm,
        SurfaceRole::Wall,
        28.8,
        28.8,
    ),
    (
        FacadeMaterial::OfficeConcreteGrid,
        SurfaceRole::Wall,
        28.8,
        28.8,
    ),
    (
        FacadeMaterial::BrutalistBoardConcrete,
        SurfaceRole::Wall,
        2.0,
        1.0,
    ),
    (
        FacadeMaterial::HkMosaicTileTeal,
        SurfaceRole::Wall,
        1.5,
        1.5,
    ),
    (
        FacadeMaterial::HkMosaicTileCream,
        SurfaceRole::Wall,
        2.0,
        1.5,
    ),
    (
        FacadeMaterial::TerrazzoPodiumStone,
        SurfaceRole::Wall,
        1.0,
        1.0,
    ),
    (
        FacadeMaterial::CorrugatedRollShutter,
        SurfaceRole::Wall,
        2.2,
        2.2,
    ),
    (
        FacadeMaterial::WeatheredRedBrick,
        SurfaceRole::Wall,
        2.7,
        1.2,
    ),
    (
        FacadeMaterial::GraniteRetainingWall,
        SurfaceRole::Wall,
        1.35,
        1.35,
    ),
    // Ground and street: same declaration, different axes.
    (
        FacadeMaterial::SidewalkPavingBlocks,
        SurfaceRole::Plate,
        3.6,
        2.1,
    ),
    (
        FacadeMaterial::SidewalkPavingBlocks,
        SurfaceRole::Walk,
        3.6,
        2.1,
    ),
    (FacadeMaterial::WetHkAsphalt, SurfaceRole::Road, 2.0, 2.0),
    (FacadeMaterial::WetHkAsphalt, SurfaceRole::Wall, 2.0, 2.0),
    (
        FacadeMaterial::GraniteRetainingWall,
        SurfaceRole::Curb,
        1.35,
        1.35,
    ),
    (
        FacadeMaterial::CorrugatedRollShutter,
        SurfaceRole::Deck,
        2.2,
        2.2,
    ),
];

impl FacadeMaterial {
    /// This family's measured physical extent, in metres per UV repeat.
    pub fn extent(self) -> &'static FacadeExtent {
        &FACADE_EXTENTS[self.index()]
    }

    /// `metres_per_repeat_uv`: the only input to a wall or ground UV scale.
    pub fn metres_per_repeat_uv(self) -> Vec2 {
        let extent = self.extent();
        Vec2::new(extent.metres_u, extent.metres_v)
    }
}

/// QA over the extent table and the uses that consume it.
///
/// `MAT-UV-001` fires when the repeat published for a family implies a module
/// (storey, course, paver, chip) outside the real-world range declared for that
/// feature — the check that would have caught every wall family being projected
/// at one 3.6 m tile.  `MAT-UV-002` fires when one family is used at two
/// different repeats, which is how the 122 m plate and the footway ended up
/// disagreeing about how big a paver is.
pub fn extent_qa_failures(
    extents: &[FacadeExtent],
    uses: &[(FacadeMaterial, SurfaceRole, f32, f32)],
) -> Vec<String> {
    let mut failures = Vec::new();
    for extent in extents {
        let id = extent.material.id();
        if !extent.u_in_range() {
            failures.push(format!(
                "MAT-UV-001 {id}: U repeat {:.2} m over {:.0} {} implies {:.3} m per unit, \
                 declared {:.3}..{:.3} m",
                extent.metres_u,
                extent.modules_u,
                extent.feature_u,
                extent.implied_u_m(),
                extent.reference_u_m.0,
                extent.reference_u_m.2
            ));
        }
        if !extent.v_in_range() {
            failures.push(format!(
                "MAT-UV-001 {id}: V repeat {:.2} m over {:.0} {} implies {:.3} m per unit, \
                 declared {:.3}..{:.3} m",
                extent.metres_v,
                extent.modules_v,
                extent.feature_v,
                extent.implied_v_m(),
                extent.reference_v_m.0,
                extent.reference_v_m.2
            ));
        }
    }
    for (index, (material, role, u, v)) in uses.iter().enumerate() {
        let extent = material.extent();
        if material.index() >= extents.len()
            || extent.metres_u != extents[material.index()].metres_u
        {
            // Only possible when a caller passes a different table than the
            // shipping one; keep the guard so the QA cannot silently pass.
            failures.push(format!(
                "MAT-UV-002 {}: use {:?} resolved against a foreign extent table",
                material.id(),
                role
            ));
            continue;
        }
        let tol = extent.tolerance_m.max(1e-3);
        if (u - extent.metres_u).abs() > tol || (v - extent.metres_v).abs() > tol {
            failures.push(format!(
                "MAT-UV-002 {} at {} ({u:.3} x {v:.3} m) shares a family repeat with \
                 its {:.3} x {:.3} m declaration",
                material.id(),
                role.id(),
                extent.metres_u,
                extent.metres_v
            ));
        }
        if uses[..index]
            .iter()
            .any(|(m, r, _, _)| m == material && r == role)
        {
            failures.push(format!(
                "MAT-UV-002 {}: role {} is registered twice",
                material.id(),
                role.id()
            ));
        }
    }
    failures
}

// ---------------------------------------------------------------------------
// Non-building content lots (workstream D2)
// ---------------------------------------------------------------------------

/// Street content that is *not* a building lot: parks, civic facilities, open
/// space and transport furniture.
///
/// The editor palette and the GTA anchor queries look these up by
/// [`ContentKind::id`], and [`ContentKind::is_building`] is `false` so the
/// density table, the building envelope colliders and the minimap building layer
/// never count them as occupied floor area.  Each kind samples one existing CC0
/// facade/atlas pack instead of adding a new bitmap: the v0.2.4 asset cap forbids
/// another texture family, and the art guide explicitly asks for a small kit
/// before new scans.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ContentKind {
    PocketPark,
    Plaza,
    TramStop,
    PoliceStation,
    FireStation,
    Clinic,
    PublicToilet,
    PierPromenade,
}

impl ContentKind {
    pub const ALL: [ContentKind; 8] = [
        Self::PocketPark,
        Self::Plaza,
        Self::TramStop,
        Self::PoliceStation,
        Self::FireStation,
        Self::Clinic,
        Self::PublicToilet,
        Self::PierPromenade,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::PocketPark => "pocket_park",
            Self::Plaza => "plaza",
            Self::TramStop => "tram_stop",
            Self::PoliceStation => "police_station",
            Self::FireStation => "fire_station",
            Self::Clinic => "clinic",
            Self::PublicToilet => "public_toilet",
            Self::PierPromenade => "pier_promenade",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::PocketPark => "Pocket park",
            Self::Plaza => "Market plaza",
            Self::TramStop => "Tram stop",
            Self::PoliceStation => "Police station",
            Self::FireStation => "Fire station",
            Self::Clinic => "Clinic",
            Self::PublicToilet => "Public toilet",
            Self::PierPromenade => "Pier promenade",
        }
    }

    /// Content lots are tagged `kind != "building"` for every consumer.
    pub const fn is_building(self) -> bool {
        false
    }

    /// `kind` column the editor palette and the lot document publish.
    pub const fn kind_tag(self) -> &'static str {
        "facility"
    }

    /// Facade atlas tile the far field samples for this content kind.
    pub const fn primary_material(self) -> FacadeMaterial {
        match self {
            Self::PocketPark => FacadeMaterial::SidewalkPavingBlocks,
            Self::Plaza => FacadeMaterial::HkMosaicTileTeal,
            Self::TramStop => FacadeMaterial::CurtainGlassModern,
            Self::PoliceStation => FacadeMaterial::OfficeConcreteGrid,
            Self::FireStation => FacadeMaterial::WeatheredRedBrick,
            Self::Clinic => FacadeMaterial::HkMosaicTileCream,
            Self::PublicToilet => FacadeMaterial::GraniteRetainingWall,
            Self::PierPromenade => FacadeMaterial::TerrazzoPodiumStone,
        }
    }

    pub const fn atlas_tile(self) -> u8 {
        self.primary_material().atlas_tile()
    }

    /// Open-air lots are ground plane, not massing: the HLOD draws them as a
    /// slab so a park never reads as a building in the far field.
    pub const fn is_open_air(self) -> bool {
        matches!(self, Self::PocketPark | Self::Plaza | Self::PierPromenade)
    }

    /// Nominal structure height, used for collision and the HLOD silhouette.
    pub const fn height_m(self) -> f32 {
        match self {
            Self::PocketPark => 0.9,
            Self::Plaza => 3.4,
            Self::TramStop => 3.2,
            Self::PoliceStation => 9.0,
            Self::FireStation => 9.6,
            Self::Clinic => 11.0,
            Self::PublicToilet => 3.0,
            Self::PierPromenade => 1.2,
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|kind| kind.id() == id)
    }
}

/// One non-building content parcel, positioned like a [`LotSpec`].
#[derive(Clone, Debug, PartialEq)]
pub struct ContentLotSpec {
    pub id: u32,
    pub kind: ContentKind,
    pub center: Vec2,
    pub size: Vec2,
    pub yaw_rad: f32,
    /// Full street-frame dressing: the seven authored Des Voeux seam parcels.
    /// Generated expansion facilities use a low-batch massing so one facility
    /// per chunk does not multiply the far-field draw count.
    pub rich: bool,
}

impl ContentLotSpec {
    fn frame(&self, chunk_origin: Vec3) -> LotFrame {
        LotFrame {
            center: Vec3::new(
                self.center.x - chunk_origin.x,
                0.0,
                self.center.y - chunk_origin.z,
            ),
            yaw: Quat::from_rotation_y(self.yaw_rad),
            half: Vec3::new(self.size.x * 0.5, self.kind.height_m(), self.size.y * 0.5),
        }
    }
}

// ---------------------------------------------------------------------------
// Ten HK archetypes
// ---------------------------------------------------------------------------

/// The ten distinct Hong Kong massing generators (roadmap §3 C3, C2 contract).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Archetype {
    BrutalistFinancialTower,
    TongLauShophouse,
    NeonCyberArcade,
    SteelGlassFootbridge,
    ColonialBankColonnade,
    GlassCurtainWallTower,
    MidRiseResidential,
    ElevatedFlyoverPylon,
    AlleyShophouse,
    WaterfrontWarehouse,
}

impl Archetype {
    pub const ALL: [Archetype; 10] = [
        Self::BrutalistFinancialTower,
        Self::TongLauShophouse,
        Self::NeonCyberArcade,
        Self::SteelGlassFootbridge,
        Self::ColonialBankColonnade,
        Self::GlassCurtainWallTower,
        Self::MidRiseResidential,
        Self::ElevatedFlyoverPylon,
        Self::AlleyShophouse,
        Self::WaterfrontWarehouse,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::BrutalistFinancialTower => "brutalist_financial_tower",
            Self::TongLauShophouse => "tong_lau_shophouse",
            Self::NeonCyberArcade => "neon_cyber_arcade",
            Self::SteelGlassFootbridge => "steel_glass_footbridge",
            Self::ColonialBankColonnade => "colonial_bank_colonnade",
            Self::GlassCurtainWallTower => "glass_curtain_wall_tower",
            Self::MidRiseResidential => "mid_rise_residential",
            Self::ElevatedFlyoverPylon => "elevated_flyover_pylon",
            Self::AlleyShophouse => "alley_shophouse",
            Self::WaterfrontWarehouse => "waterfront_warehouse",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::BrutalistFinancialTower => "Brutalist financial tower",
            Self::TongLauShophouse => "Tong Lau shophouse",
            Self::NeonCyberArcade => "Neon cyber-arcade / wet market",
            Self::SteelGlassFootbridge => "Steel-glass footbridge tube",
            Self::ColonialBankColonnade => "Colonial bank colonnade",
            Self::GlassCurtainWallTower => "Glass curtain-wall tower",
            Self::MidRiseResidential => "Mid-rise residential mansion",
            Self::ElevatedFlyoverPylon => "Elevated flyover pylons",
            Self::AlleyShophouse => "Alley shophouse",
            Self::WaterfrontWarehouse => "Waterfront warehouse",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|archetype| archetype.id() == id)
    }

    /// Primary facade sampled by the chunk HLOD atlas.
    pub const fn primary_material(self) -> FacadeMaterial {
        match self {
            Self::BrutalistFinancialTower => FacadeMaterial::BrutalistBoardConcrete,
            Self::TongLauShophouse => FacadeMaterial::HkMosaicTileCream,
            Self::NeonCyberArcade => FacadeMaterial::CurtainGlassWarm,
            Self::SteelGlassFootbridge => FacadeMaterial::CurtainGlassModern,
            Self::ColonialBankColonnade => FacadeMaterial::WeatheredRedBrick,
            Self::GlassCurtainWallTower => FacadeMaterial::CurtainGlassModern,
            Self::MidRiseResidential => FacadeMaterial::HkMosaicTileTeal,
            Self::ElevatedFlyoverPylon => FacadeMaterial::BrutalistBoardConcrete,
            Self::AlleyShophouse => FacadeMaterial::CorrugatedRollShutter,
            Self::WaterfrontWarehouse => FacadeMaterial::OfficeConcreteGrid,
        }
    }

    /// How this archetype hangs its tenancy boards, or `None` when the parcel has
    /// no shopfront at all (towers, a colonnade, a bridge stair, a pylon).
    ///
    /// Only the archetypes that already emitted storefront signs are tenancies:
    /// their hand-placed boards become per-bay, per-tenant boards from the shared
    /// ledger instead of a repeated shape pasted across the whole face.
    pub const fn storefront_mount(self) -> Option<SignMount> {
        match self {
            Self::NeonCyberArcade => Some(SignMount::ProjectingBlade),
            Self::AlleyShophouse => Some(SignMount::UpperWall),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Mesh building blocks
// ---------------------------------------------------------------------------

/// One face's tangent frame derived from its position and UV gradients.
#[derive(Clone, Copy)]
struct FaceFrame {
    /// Unit tangent projected off the face normal (not yet off the per-vertex normal).
    tangent: Vec3,
    /// Raw bitangent direction from the UV gradient; selects the handedness sign.
    bitangent: Vec3,
}

impl FaceFrame {
    /// Derives the tangent frame of one triangle from `dP/du` and `dP/dv`.
    ///
    /// Returns `None` when the UV triangle has (near) zero signed area, which
    /// happens on collapsed or vertex-wrapped atlas coordinates. Callers then get
    /// an orthogonal fallback instead of an `Inf`/`NaN` tangent.
    fn from_triangle(points: [Vec3; 3], uvs: [Vec2; 3], normal: Vec3) -> Option<Self> {
        let e1 = points[1] - points[0];
        let e2 = points[2] - points[0];
        let d1 = uvs[1] - uvs[0];
        let d2 = uvs[2] - uvs[0];
        let det = d1.x * d2.y - d1.y * d2.x;
        if !det.is_finite() || det.abs() < 1e-9 {
            return None;
        }
        let r = 1.0 / det;
        let t_raw = (e1 * d2.y - e2 * d1.y) * r;
        let b_raw = (e2 * d1.x - e1 * d2.x) * r;
        if !t_raw.is_finite() || !b_raw.is_finite() || t_raw.length_squared() < 1e-12 {
            return None;
        }
        let t = t_raw - normal * normal.dot(t_raw);
        let tangent = if t.length_squared() > 1e-12 {
            t.normalize()
        } else {
            orthogonal_axis(normal)
        };
        Some(Self {
            tangent,
            bitangent: b_raw,
        })
    }

    fn fallback(normal: Vec3) -> Self {
        Self {
            tangent: orthogonal_axis(normal),
            bitangent: Vec3::ZERO,
        }
    }
}

/// Any unit vector perpendicular to `n`, chosen from the world axis least aligned
/// with it. Keeps the TBN finite, so a degenerate UV face can never emit `NaN`.
fn orthogonal_axis(n: Vec3) -> Vec3 {
    let n = if n.length_squared() > 1e-12 {
        n.normalize()
    } else {
        Vec3::Y
    };
    let axis = if n.x.abs() <= n.y.abs() && n.x.abs() <= n.z.abs() {
        Vec3::X
    } else if n.y.abs() <= n.z.abs() {
        Vec3::Y
    } else {
        Vec3::Z
    };
    let t = axis - n * n.dot(axis);
    if t.length_squared() > 1e-12 {
        t.normalize()
    } else {
        Vec3::X
    }
}

#[derive(Default, Clone)]
pub(crate) struct MeshBuilder {
    verts: Vec<Vertex>,
    indices: Vec<u32>,
    /// Faces whose UV gradient was degenerate and received the orthogonal fallback.
    degenerate_uv_faces: usize,
}

impl MeshBuilder {
    pub(crate) fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    pub(crate) fn tri_count(&self) -> usize {
        self.indices.len() / 3
    }

    fn into_mesh(self) -> CpuMesh {
        CpuMesh {
            verts: self.verts,
            indices: self.indices,
        }
    }

    /// Same as [`Self::into_mesh`] for the frontage kit, which shares this builder.
    pub(crate) fn into_cpu(self) -> CpuMesh {
        self.into_mesh()
    }

    pub(crate) fn vertex_count(&self) -> usize {
        self.verts.len()
    }

    /// Pushes one vertex whose tangent is orthogonal to its own (bevel) normal.
    ///
    /// Vertices are never shared between faces, so a UV seam or a hard edge is
    /// split by construction; the handedness sign comes from the face's UV
    /// bitangent, which is what the PBR vertex path reconstructs as
    /// `cross(normal, tangent) * w`.
    fn vertex(&mut self, p: Vec3, n: Vec3, uv: Vec2, frame: FaceFrame) -> u32 {
        let id = self.verts.len() as u32;
        let n = n.normalize_or_zero();
        let mut t = frame.tangent - n * n.dot(frame.tangent);
        if t.length_squared() < 1e-12 {
            t = orthogonal_axis(n);
        }
        let t = t.normalize();
        let w = if frame.bitangent.length_squared() > 1e-12 && n.cross(t).dot(frame.bitangent) < 0.0
        {
            -1.0
        } else {
            1.0
        };
        self.verts.push(Vertex {
            pos: [p.x, p.y, p.z],
            normal: [n.x, n.y, n.z],
            uv: [uv.x, uv.y],
            tangent: [t.x, t.y, t.z, w],
        });
        id
    }

    fn face_frame(&mut self, points: [Vec3; 3], uvs: [Vec2; 3], normal: Vec3) -> FaceFrame {
        match FaceFrame::from_triangle(points, uvs, normal) {
            Some(frame) => frame,
            None => {
                self.degenerate_uv_faces += 1;
                FaceFrame::fallback(normal)
            }
        }
    }

    pub(crate) fn quad(&mut self, points: [Vec3; 4], uvs: [Vec2; 4], normals: [Vec3; 4]) {
        let face_normal = (normals[0] + normals[1] + normals[2] + normals[3]).normalize_or_zero();
        let frame = self.face_frame(
            [points[0], points[1], points[2]],
            [uvs[0], uvs[1], uvs[2]],
            face_normal,
        );
        let a = self.vertex(points[0], normals[0], uvs[0], frame);
        let b = self.vertex(points[1], normals[1], uvs[1], frame);
        let c = self.vertex(points[2], normals[2], uvs[2], frame);
        let d = self.vertex(points[3], normals[3], uvs[3], frame);
        self.indices.extend_from_slice(&[a, b, c, a, c, d]);
    }

    pub(crate) fn tri(&mut self, points: [Vec3; 3], uvs: [Vec2; 3], normal: Vec3) {
        let frame = self.face_frame(points, uvs, normal);
        let a = self.vertex(points[0], normal, uvs[0], frame);
        let b = self.vertex(points[1], normal, uvs[1], frame);
        let c = self.vertex(points[2], normal, uvs[2], frame);
        self.indices.extend_from_slice(&[a, b, c]);
    }
}

#[derive(Clone, Copy)]
pub(crate) enum UvMode {
    /// Real-world metres divided by the family's own `metres_per_repeat_uv`, so
    /// a 3.6 m floor lands one tile high on the window families and a 0.075 m
    /// brick course lands one course high on brick.  U is arc length along the
    /// wall-local tangent; V is world Y, so courses cannot drift with the lot.
    /// Continuous across faces: a 16 m plate spans 16/u tiles instead of
    /// wrapping at each vertex.
    Tiled,
    /// The whole face mapped inside one padded `4 x 4` atlas cell.  Used by the
    /// HLOD, where the complete elevation should fit in its island (no wrap, no
    /// bleed into the neighbouring cell at the lowest mip).
    AtlasIsland(u8),
    /// One repeat per face, independent of any family's grain.  Shop signs and
    /// other artworks use it so the storefront cadence stays a property of the
    /// bay geometry and never of the concrete behind it.
    Fitted,
}

/// Padding, as a fraction of one atlas cell, kept clear on every side of an
/// elevation island.  Wide enough for the 128 px companion mips to filter
/// without sampling the neighbouring family.
const ATLAS_ISLAND_PAD: f32 = 0.03;

#[inline]
pub(crate) fn atlas_tile(tile: u8) -> (f32, f32, f32) {
    // A 0.5% inset avoids bilinear bleeding between neighbouring atlas cells.
    const GRID: f32 = 4.0;
    const INSET: f32 = 0.005;
    let col = (tile % 4) as f32;
    let row = (tile / 4) as f32;
    (
        col / GRID + INSET,
        row / GRID + INSET,
        1.0 / GRID - INSET * 2.0,
    )
}

/// Maps one face-local coordinate (metres, centred on the face) to UVs.
///
/// `face_extent` is the full width/height of the face in metres and `repeat` is
/// the family's `metres_per_repeat_uv`.  The island mapping normalises the face
/// into its padded cell, so interpolation stays inside a single material family
/// even on a 61 m ground plate; [`UvMode::Fitted`] normalises the face into the
/// unit square; [`UvMode::Tiled`] divides metres by the family repeat.
#[inline]
pub(crate) fn uv_point(mode: UvMode, base: Vec2, face_extent: Vec2, repeat: Vec2) -> Vec2 {
    match mode {
        UvMode::Tiled => Vec2::new(base.x / repeat.x.max(0.01), base.y / repeat.y.max(0.01)),
        UvMode::AtlasIsland(tile) => {
            let (u0, v0, span) = atlas_tile(tile);
            let extent = face_extent.max(Vec2::splat(0.01));
            let pad = span * ATLAS_ISLAND_PAD;
            let inner = span - pad * 2.0;
            Vec2::new(
                u0 + pad + (base.x / extent.x + 0.5) * inner,
                v0 + pad + (base.y / extent.y + 0.5) * inner,
            )
        }
        UvMode::Fitted => {
            let extent = face_extent.max(Vec2::splat(0.01));
            Vec2::new(base.x / extent.x + 0.5, base.y / extent.y + 0.5)
        }
    }
}

/// Emits one box face with an outward winding.
///
/// The corner order above always winds toward the positive axis, so the negative
/// side of a box arrives reversed relative to its normal.  The renderer culls
/// back faces on the opaque pass, and those walls are the ones a player stands
/// in front of, so the order (and the per-vertex attributes with it) is mirrored
/// for the `sign == -1` side.
fn emit_face(
    out: &mut MeshBuilder,
    mut p: [Vec3; 4],
    mut uv: [Vec2; 4],
    mut n: [Vec3; 4],
    sign: f32,
) {
    if sign < 0.0 {
        p.reverse();
        uv.reverse();
        n.reverse();
    }
    out.quad(p, uv, n);
}

/// Appends one bevel-shaded box with metre-snapped UVs.
///
/// `material` supplies the repeat, so the projection cannot fall back to a
/// shared constant; `center.y` is added to every vertical face coordinate so V
/// is world Y (gravity) rather than the box's own half-height.
pub(crate) fn push_box(
    out: &mut MeshBuilder,
    center: Vec3,
    half: Vec3,
    yaw: Quat,
    mode: UvMode,
    material: FacadeMaterial,
) {
    let repeat = material.metres_per_repeat_uv();
    let h = half.max(Vec3::splat(0.01));
    let corner_normal = |local: Vec3| {
        let rounded = rounded_box_normal(local / h, 1.0, 0.045);
        yaw * rounded
    };
    let xf = |local: Vec3| center + yaw * local;

    // +X / -X
    for sign in [1.0_f32, -1.0] {
        let sx = h.x * sign;
        let p = [
            xf(Vec3::new(sx, -h.y, -h.z)),
            xf(Vec3::new(sx, h.y, -h.z)),
            xf(Vec3::new(sx, h.y, h.z)),
            xf(Vec3::new(sx, -h.y, h.z)),
        ];
        let n = [
            corner_normal(Vec3::new(sx, -h.y, -h.z)),
            corner_normal(Vec3::new(sx, h.y, -h.z)),
            corner_normal(Vec3::new(sx, h.y, h.z)),
            corner_normal(Vec3::new(sx, -h.y, h.z)),
        ];
        let uv = [
            uv_point(
                mode,
                Vec2::new(-h.z, -h.y + center.y),
                Vec2::new(h.z, h.y) * 2.0,
                repeat,
            ),
            uv_point(
                mode,
                Vec2::new(-h.z, h.y + center.y),
                Vec2::new(h.z, h.y) * 2.0,
                repeat,
            ),
            uv_point(
                mode,
                Vec2::new(h.z, h.y + center.y),
                Vec2::new(h.z, h.y) * 2.0,
                repeat,
            ),
            uv_point(
                mode,
                Vec2::new(h.z, -h.y + center.y),
                Vec2::new(h.z, h.y) * 2.0,
                repeat,
            ),
        ];
        emit_face(out, p, uv, n, sign);
    }
    // +Z / -Z
    for sign in [1.0_f32, -1.0] {
        let sz = h.z * sign;
        let p = [
            xf(Vec3::new(-h.x, -h.y, sz)),
            xf(Vec3::new(h.x, -h.y, sz)),
            xf(Vec3::new(h.x, h.y, sz)),
            xf(Vec3::new(-h.x, h.y, sz)),
        ];
        let n = [
            corner_normal(Vec3::new(-h.x, -h.y, sz)),
            corner_normal(Vec3::new(h.x, -h.y, sz)),
            corner_normal(Vec3::new(h.x, h.y, sz)),
            corner_normal(Vec3::new(-h.x, h.y, sz)),
        ];
        let uv = [
            uv_point(
                mode,
                Vec2::new(-h.x, -h.y + center.y),
                Vec2::new(h.x, h.y) * 2.0,
                repeat,
            ),
            uv_point(
                mode,
                Vec2::new(h.x, -h.y + center.y),
                Vec2::new(h.x, h.y) * 2.0,
                repeat,
            ),
            uv_point(
                mode,
                Vec2::new(h.x, h.y + center.y),
                Vec2::new(h.x, h.y) * 2.0,
                repeat,
            ),
            uv_point(
                mode,
                Vec2::new(-h.x, h.y + center.y),
                Vec2::new(h.x, h.y) * 2.0,
                repeat,
            ),
        ];
        emit_face(out, p, uv, n, sign);
    }
    // +Y / -Y
    for sign in [1.0_f32, -1.0] {
        let sy = h.y * sign;
        let p = [
            xf(Vec3::new(-h.x, sy, -h.z)),
            xf(Vec3::new(-h.x, sy, h.z)),
            xf(Vec3::new(h.x, sy, h.z)),
            xf(Vec3::new(h.x, sy, -h.z)),
        ];
        let n = [
            corner_normal(Vec3::new(-h.x, sy, -h.z)),
            corner_normal(Vec3::new(-h.x, sy, h.z)),
            corner_normal(Vec3::new(h.x, sy, h.z)),
            corner_normal(Vec3::new(h.x, sy, -h.z)),
        ];
        // Horizontal faces measure both axes in the ground plane, so V is depth
        // there, not gravity.
        let uv = [
            uv_point(
                mode,
                Vec2::new(-h.x, -h.z),
                Vec2::new(h.x, h.z) * 2.0,
                repeat,
            ),
            uv_point(
                mode,
                Vec2::new(-h.x, h.z),
                Vec2::new(h.x, h.z) * 2.0,
                repeat,
            ),
            uv_point(mode, Vec2::new(h.x, h.z), Vec2::new(h.x, h.z) * 2.0, repeat),
            uv_point(
                mode,
                Vec2::new(h.x, -h.z),
                Vec2::new(h.x, h.z) * 2.0,
                repeat,
            ),
        ];
        emit_face(out, p, uv, n, sign);
    }
}

/// Octagonal prism used only by the HLOD: 28 triangles, chamfered silhouette.
fn push_prism8(
    out: &mut MeshBuilder,
    center: Vec3,
    half: Vec3,
    mode: UvMode,
    material: FacadeMaterial,
) {
    let repeat = material.metres_per_repeat_uv();
    let hx = half.x.max(0.1);
    let hz = half.z.max(0.1);
    let hy = half.y.max(0.1);
    let cut = (hx.min(hz) * 0.34).min(6.0);
    let ring = [
        Vec2::new(-hx + cut, -hz),
        Vec2::new(hx - cut, -hz),
        Vec2::new(hx, -hz + cut),
        Vec2::new(hx, hz - cut),
        Vec2::new(hx - cut, hz),
        Vec2::new(-hx + cut, hz),
        Vec2::new(-hx, hz - cut),
        Vec2::new(-hx, -hz + cut),
    ];
    let bottom = center.y - hy;
    // Cumulative perimeter length: a stable, monotonic U axis for every side
    // face, including the 45-degree chamfers where `x + z` is constant.
    let mut perimeter = [0.0f32; 9];
    for slot in 0..8 {
        perimeter[slot + 1] = perimeter[slot] + (ring[(slot + 1) % 8] - ring[slot]).length();
    }
    for slot in 0..8 {
        let a = ring[slot];
        let b = ring[(slot + 1) % 8];
        let n0 = Vec3::new(a.x, 0.0, a.y).normalize_or_zero();
        let n1 = Vec3::new(b.x, 0.0, b.y).normalize_or_zero();
        let p = [
            center + Vec3::new(a.x, -hy, a.y),
            center + Vec3::new(a.x, hy, a.y),
            center + Vec3::new(b.x, hy, b.y),
            center + Vec3::new(b.x, -hy, b.y),
        ];
        // Face-local coordinates: `a.x + a.y` is constant along a 45-degree
        // chamfer edge, which collapsed the UV gradient there.  The perimeter is
        // monotonic, so every side face keeps a usable tangent frame.
        let edge = (b - a).length().max(0.01);
        let side_extent = Vec2::new(edge, hy * 2.0);
        let u0 = perimeter[slot];
        let u1 = perimeter[slot + 1];
        let uv = [
            uv_point(mode, Vec2::new(u0, -hy + center.y), side_extent, repeat),
            uv_point(mode, Vec2::new(u0, hy + center.y), side_extent, repeat),
            uv_point(mode, Vec2::new(u1, hy + center.y), side_extent, repeat),
            uv_point(mode, Vec2::new(u1, -hy + center.y), side_extent, repeat),
        ];
        out.quad(p, uv, [n0, n0, n1, n1]);
    }
    for slot in 1..7 {
        let a = ring[0];
        let b = ring[slot];
        let c = ring[slot + 1];
        let cap_extent = Vec2::new(hx, hz) * 2.0;
        // The ring runs counter-clockwise in XZ with +Y up, which cross-products
        // as a -Y normal: the +Y fan reverses the loop and the -Y cap keeps it.
        out.tri(
            [
                center + Vec3::new(a.x, hy - center.y, a.y),
                center + Vec3::new(c.x, hy - center.y, c.y),
                center + Vec3::new(b.x, hy - center.y, b.y),
            ],
            [
                uv_point(mode, Vec2::new(a.x, a.y), cap_extent, repeat),
                uv_point(mode, Vec2::new(c.x, c.y), cap_extent, repeat),
                uv_point(mode, Vec2::new(b.x, b.y), cap_extent, repeat),
            ],
            Vec3::Y,
        );
        out.tri(
            [
                center + Vec3::new(a.x, bottom - center.y, a.y),
                center + Vec3::new(b.x, bottom - center.y, b.y),
                center + Vec3::new(c.x, bottom - center.y, c.y),
            ],
            [
                uv_point(mode, Vec2::new(a.x, a.y), cap_extent, repeat),
                uv_point(mode, Vec2::new(b.x, b.y), cap_extent, repeat),
                uv_point(mode, Vec2::new(c.x, c.y), cap_extent, repeat),
            ],
            -Vec3::Y,
        );
    }
}

// ---------------------------------------------------------------------------
// Lot geometry
// ---------------------------------------------------------------------------

/// One procedural building parcel from `building_lots.json`.
#[derive(Clone, Debug, PartialEq)]
pub struct LotSpec {
    pub id: u32,
    pub archetype: Archetype,
    pub center: Vec2,
    pub size: Vec2,
    pub yaw_rad: f32,
    pub floors: u16,
    pub height_m: f32,
}

impl LotSpec {
    pub fn yaw(&self) -> Quat {
        Quat::from_rotation_y(self.yaw_rad)
    }

    pub fn half(&self) -> Vec3 {
        Vec3::new(self.size.x * 0.5, self.height_m * 0.5, self.size.y * 0.5)
    }
}

/// One material batch of a chunk's street-level geometry.
#[derive(Clone)]
pub struct ChunkBatch {
    pub material: FacadeMaterial,
    pub mesh: CpuMesh,
}

/// CPU meshes for one 128 m chunk.
#[derive(Clone)]
pub struct ChunkMesh {
    pub cx: i16,
    pub cz: i16,
    pub lot_count: usize,
    pub high_batches: Vec<ChunkBatch>,
    pub hlod: CpuMesh,
    pub aabb: Aabb,
    /// Faces whose UV gradient was degenerate (zero-area or vertex-wrapped UVs)
    /// and therefore needed the orthogonal tangent fallback.  The offline audit
    /// reports this; a non-zero value on the generated city is a content bug.
    pub degenerate_uv_faces: usize,
}

impl ChunkMesh {
    pub fn hlod_tris(&self) -> usize {
        self.hlod.indices.len() / 3
    }

    pub fn high_tris(&self) -> usize {
        self.high_batches
            .iter()
            .map(|batch| batch.mesh.indices.len() / 3)
            .sum()
    }
}

struct LotMaterials {
    builders: Vec<MeshBuilder>,
}

impl LotMaterials {
    fn new() -> Self {
        Self {
            builders: (0..FacadeMaterial::ALL.len())
                .map(|_| MeshBuilder::default())
                .collect(),
        }
    }

    fn push(
        &mut self,
        material: FacadeMaterial,
        center: Vec3,
        half: Vec3,
        yaw: Quat,
        mode: UvMode,
    ) {
        push_box(
            &mut self.builders[material.index()],
            center,
            half,
            yaw,
            mode,
            material,
        );
    }

    fn into_batches(self) -> Vec<ChunkBatch> {
        FacadeMaterial::ALL
            .into_iter()
            .zip(self.builders)
            .filter(|(_, builder)| !builder.is_empty())
            .map(|(material, builder)| ChunkBatch {
                material,
                mesh: builder.into_mesh(),
            })
            .collect()
    }
}

#[derive(Clone, Copy)]
struct LotFrame {
    center: Vec3,
    yaw: Quat,
    half: Vec3,
}

impl LotFrame {
    fn new(lot: &LotSpec, chunk_origin: Vec3) -> Self {
        Self {
            center: Vec3::new(
                lot.center.x - chunk_origin.x,
                0.0,
                lot.center.y - chunk_origin.z,
            ),
            yaw: lot.yaw(),
            half: Vec3::new(lot.size.x * 0.5, lot.height_m, lot.size.y * 0.5),
        }
    }

    fn point(&self, local: Vec3) -> Vec3 {
        self.center + self.yaw * local
    }
}

fn lot_box(
    out: &mut LotMaterials,
    frame: LotFrame,
    material: FacadeMaterial,
    local: Vec3,
    half: Vec3,
    mode: UvMode,
) {
    out.push(material, frame.point(local), half, frame.yaw, mode);
}

fn lot_rotated_box(
    out: &mut LotMaterials,
    frame: LotFrame,
    material: FacadeMaterial,
    local: Vec3,
    half: Vec3,
    spin: Quat,
    mode: UvMode,
) {
    out.push(material, frame.point(local), half, frame.yaw * spin, mode);
}

// ---------------------------------------------------------------------------
// Tenancy signage (workstream W6)
// ---------------------------------------------------------------------------

/// Resolves the storefront signage of a chunk's tenancy lots.
///
/// One plan per stable lot-face id, assigned in street order so neighbouring bays
/// never repeat the same artwork, and so a lot never draws a second copy of the
/// face it shares with the lot next door.  The same ledger feeds LOD0, LOD1 and
/// the HLOD fin, so no level can show a differently placed sign.
fn chunk_storefront_signs(
    lots: &[LotSpec],
    owner: SignOwner,
) -> HashMap<u32, (FrontagePlan, SignPlan)> {
    let mut faces = Vec::with_capacity(lots.len());
    let mut lot_faces: Vec<(u32, String)> = Vec::with_capacity(lots.len());
    for lot in lots {
        let Some(mount) = lot.archetype.storefront_mount() else {
            continue;
        };
        // The shop face of every archetype is its local +Z elevation.
        let Some(plan) = procedural_frontage(lot, FrontSide::PlusZ, STOREFRONT_SIGN_SEED) else {
            continue;
        };
        lot_faces.push((lot.id, plan.frontage_id.clone()));
        faces.push(FaceSignRequest {
            plan,
            mount,
            required_labels: Vec::new(),
        });
    }
    let street = plan_street(STOREFRONT_SIGN_SEED, &faces, owner);
    let mut out = HashMap::with_capacity(lot_faces.len());
    for (lot_id, frontage_id) in lot_faces {
        let (Some(request), Some(signs)) = (
            faces
                .iter()
                .find(|face| face.plan.frontage_id == frontage_id),
            street.plan_for(&frontage_id),
        ) else {
            // A repeated lot-face id was collapsed: the face is planned once.
            continue;
        };
        out.insert(lot_id, (request.plan.clone(), signs.clone()));
    }
    out
}

/// The storefront signage the generator resolves for these lots.
///
/// Public so QA tooling and the unit tests can read exactly the ledger the mesh
/// is built from: one entry per tenancy lot, one assignment per sign socket.
pub fn lot_storefront_signs(
    lots: &[LotSpec],
    owner: SignOwner,
) -> Vec<(u32, FrontagePlan, SignPlan)> {
    let mut out: Vec<(u32, FrontagePlan, SignPlan)> = chunk_storefront_signs(lots, owner)
        .into_iter()
        .map(|(lot_id, (frontage, signs))| (lot_id, frontage, signs))
        .collect();
    out.sort_by_key(|(lot_id, _, _)| *lot_id);
    out
}

/// Emits the boards the archetype owns for one tenancy face.
///
/// A yaw-only lot turns the face frame into the lot frame, so a board's face
/// coordinates map straight back onto lot-local ones (along -> local x, out ->
/// local z in front of the wall).  When the frontage kit owns the face this
/// emits nothing: the kit draws the same sockets, and the archetype's fins,
/// trusses, cages and signs on other elevations stay untouched.
fn emit_storefront_boards(
    out: &mut LotMaterials,
    lot: &LotSpec,
    chunk_origin: Vec3,
    frontage: &FrontagePlan,
    signs: &SignPlan,
) {
    if signs.owner != SignOwner::Archetype {
        return;
    }
    let frame = LotFrame::new(lot, chunk_origin);
    let half_len = frontage.frame.length_m * 0.5;
    let wall_z = lot.size.y * 0.5;
    for assignment in &signs.assignments {
        let board = assignment.board(&frontage.frame);
        let local = Vec3::new(
            assignment.along_m - half_len,
            assignment.height_m,
            wall_z + assignment.out_m,
        );
        // A sign board is artwork, not a surface: one repeat per face, so its
        // cadence comes from the bay geometry and never from the wall's grain.
        lot_box(
            out,
            frame,
            board.material,
            local,
            board.half,
            UvMode::Fitted,
        );
    }
}

// ---------------------------------------------------------------------------
// Per-archetype street-level geometry
// ---------------------------------------------------------------------------

fn paint_high(
    lot: &LotSpec,
    chunk_origin: Vec3,
    out: &mut LotMaterials,
    storefront: Option<&(FrontagePlan, SignPlan)>,
) {
    let frame = LotFrame::new(lot, chunk_origin);
    let hx = frame.half.x;
    let hz = frame.half.z;
    let h = frame.half.y;
    let tiled = UvMode::Tiled;

    // Every parcel gets a paved apron so the lot reads as a HK street frontage.
    // v0.2.7 C2: never over street space the slice already owns on this level —
    // an apron is a parcel overlay, not a second owner of the carriageway.
    let apron_center = Vec2::new(
        frame.center.x + chunk_origin.x,
        frame.center.z + chunk_origin.z,
    );
    let apron_half = Vec2::new(hx + 1.1, hz + 1.1);
    let apron_clipped =
        super::street_net::v027_slice().apron_is_clipped(apron_center, apron_half, lot.yaw_rad);
    if !apron_clipped {
        lot_box(
            out,
            frame,
            FacadeMaterial::SidewalkPavingBlocks,
            Vec3::new(0.0, 0.07, 0.0),
            Vec3::new(hx + 1.1, 0.07, hz + 1.1),
            tiled,
        );
    }

    match lot.archetype {
        Archetype::BrutalistFinancialTower => {
            lot_box(
                out,
                frame,
                FacadeMaterial::TerrazzoPodiumStone,
                Vec3::new(0.0, 2.0, 0.0),
                Vec3::new(hx * 1.04, 2.0, hz * 1.04),
                tiled,
            );
            // Split podium leaves a full-height atrium pass-through on the street axis.
            for sign in [1.0_f32, -1.0] {
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::BrutalistBoardConcrete,
                    Vec3::new(sign * hx * 0.62, 7.0, 0.0),
                    Vec3::new(hx * 0.34, 5.0, hz * 0.96),
                    tiled,
                );
            }
            lot_box(
                out,
                frame,
                FacadeMaterial::BrutalistBoardConcrete,
                Vec3::new(0.0, 7.0, -hz * 0.55),
                Vec3::new(hx * 0.62, 5.0, hz * 0.40),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::BrutalistBoardConcrete,
                Vec3::new(0.0, h * 0.5 + 6.0, 0.0),
                Vec3::new(hx * 0.72, h * 0.5 - 6.0, hz * 0.72),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::BrutalistBoardConcrete,
                Vec3::new(0.0, h * 0.86, 0.0),
                Vec3::new(hx * 0.62, h * 0.14, hz * 0.62),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::TerrazzoPodiumStone,
                Vec3::new(0.0, h + 2.0, 0.0),
                Vec3::new(hx * 0.46, 2.0, hz * 0.46),
                tiled,
            );
            // Exterior mega-brace trusses (Bank of China / HSBC reading).
            for sign in [1.0_f32, -1.0] {
                for off in [-0.42_f32, 0.42] {
                    lot_rotated_box(
                        out,
                        frame,
                        FacadeMaterial::BrutalistBoardConcrete,
                        Vec3::new(off * hx, h * 0.56, sign * hz * 0.76),
                        Vec3::new(0.28, h * 0.20, 0.28),
                        Quat::from_rotation_z(sign * off * 0.85),
                        tiled,
                    );
                }
            }
        }
        Archetype::TongLauShophouse => {
            lot_box(
                out,
                frame,
                FacadeMaterial::CorrugatedRollShutter,
                Vec3::new(0.0, 1.7, 0.0),
                Vec3::new(hx * 0.99, 1.7, hz * 0.99),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::HkMosaicTileCream,
                Vec3::new(0.0, (h + 3.4) * 0.5, 0.0),
                Vec3::new(hx * 0.94, (h - 3.4) * 0.5, hz * 0.94),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::HkMosaicTileCream,
                Vec3::new(0.0, 4.25, hz + 0.8),
                Vec3::new(hx * 0.62, 0.16, 1.9),
                tiled,
            );
            for slot in 0..4 {
                let x = (slot as f32 - 1.5) * hx * 0.42;
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::HkMosaicTileCream,
                    Vec3::new(x, 2.1, hz + 1.45),
                    Vec3::new(0.18, 2.1, 0.18),
                    tiled,
                );
            }
            // Wrought-iron window cages along the street facade.
            let floors = (lot.floors.max(3) as usize).min(6);
            for floor in 2..floors {
                for slot in 0..3 {
                    let x = (slot as f32 - 1.0) * hx * 0.52;
                    lot_box(
                        out,
                        frame,
                        FacadeMaterial::CorrugatedRollShutter,
                        Vec3::new(x, floor as f32 * 3.1 + 1.5, hz * 0.97),
                        Vec3::new(hx * 0.16, 0.55, 0.20),
                        tiled,
                    );
                }
            }
            lot_box(
                out,
                frame,
                FacadeMaterial::CorrugatedRollShutter,
                Vec3::new(hx * 0.20, h + 1.4, -hz * 0.20),
                Vec3::new(hx * 0.28, 1.4, hz * 0.28),
                tiled,
            );
        }
        Archetype::NeonCyberArcade => {
            lot_box(
                out,
                frame,
                FacadeMaterial::CorrugatedRollShutter,
                Vec3::new(0.0, 2.0, 0.0),
                Vec3::new(hx * 1.0, 2.0, hz * 1.0),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::CurtainGlassWarm,
                Vec3::new(0.0, (h + 4.0) * 0.5, 0.0),
                Vec3::new(hx * 0.94, (h - 4.0) * 0.5, hz * 0.94),
                tiled,
            );
            for slot in 0..3 {
                let y = 4.0 + slot as f32 * 3.4;
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::CorrugatedRollShutter,
                    Vec3::new(0.0, y, hz + 0.65),
                    Vec3::new(hx * 0.82, 0.14, 1.3),
                    tiled,
                );
            }
            // Cantilevered projecting neon sign frames are tenancy boards: the
            // shared ledger places one per bay with its own tenant and artwork
            // (see `emit_storefront_boards`), so the face is not painted with the
            // same five frames again.
            // Wet-market stalls under the arcade.
            for slot in 0..3 {
                let x = (slot as f32 - 1.0) * hx * 0.55;
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::HkMosaicTileTeal,
                    Vec3::new(x, 1.1, hz + 2.2),
                    Vec3::new(1.05, 1.1, 0.85),
                    tiled,
                );
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::CorrugatedRollShutter,
                    Vec3::new(x, 2.25, hz + 2.2),
                    Vec3::new(1.25, 0.08, 1.05),
                    tiled,
                );
            }
        }
        Archetype::SteelGlassFootbridge => {
            let host_h = (h + 6.0).max(16.0);
            for sign in [1.0_f32, -1.0] {
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::CurtainGlassModern,
                    Vec3::new(sign * hx * 0.72, host_h * 0.5, 0.0),
                    Vec3::new(hx * 0.16, host_h * 0.5, hz * 0.62),
                    tiled,
                );
            }
            lot_box(
                out,
                frame,
                FacadeMaterial::BrutalistBoardConcrete,
                Vec3::new(0.0, 6.0, 0.0),
                Vec3::new(hx * 0.56, 0.35, hz * 0.46),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::CurtainGlassModern,
                Vec3::new(0.0, 7.4, 0.0),
                Vec3::new(hx * 0.56, 1.3, hz * 0.46),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::BrutalistBoardConcrete,
                Vec3::new(0.0, 8.85, 0.0),
                Vec3::new(hx * 0.58, 0.18, hz * 0.48),
                tiled,
            );
            for sign in [1.0_f32, -1.0] {
                for step in 0..4 {
                    let t = step as f32;
                    lot_box(
                        out,
                        frame,
                        FacadeMaterial::BrutalistBoardConcrete,
                        Vec3::new(sign * (hx * 0.56 + 0.8 + t * 0.7), 3.9 - t * 1.15, 0.0),
                        Vec3::new(0.35, 0.16, hz * 0.42),
                        tiled,
                    );
                }
            }
        }
        Archetype::ColonialBankColonnade => {
            lot_box(
                out,
                frame,
                FacadeMaterial::GraniteRetainingWall,
                Vec3::new(0.0, 1.1, 0.0),
                Vec3::new(hx * 1.05, 1.1, hz * 1.05),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::WeatheredRedBrick,
                Vec3::new(0.0, (h + 2.2) * 0.5, 0.0),
                Vec3::new(hx * 0.95, (h - 2.2) * 0.5, hz * 0.95),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::TerrazzoPodiumStone,
                Vec3::new(0.0, h + 0.6, 0.0),
                Vec3::new(hx * 1.02, 0.6, hz * 1.02),
                tiled,
            );
            for slot in 0..5 {
                let x = (slot as f32 - 2.0) * hx * 0.36;
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::TerrazzoPodiumStone,
                    Vec3::new(x, (h - 2.2) * 0.5 + 2.2, hz + 1.35),
                    Vec3::new(0.32, (h - 2.2) * 0.5, 0.32),
                    tiled,
                );
            }
            lot_box(
                out,
                frame,
                FacadeMaterial::TerrazzoPodiumStone,
                Vec3::new(0.0, h - 0.6, hz + 1.45),
                Vec3::new(hx * 0.92, 0.5, 1.7),
                tiled,
            );
            for slot in 0..3 {
                let x = (slot as f32 - 1.0) * hx * 0.55;
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::WeatheredRedBrick,
                    Vec3::new(x, h + 1.6, hz * 0.55),
                    Vec3::new(hx * 0.14, 1.0, hz * 0.14),
                    tiled,
                );
            }
        }
        Archetype::GlassCurtainWallTower => {
            lot_box(
                out,
                frame,
                FacadeMaterial::OfficeConcreteGrid,
                Vec3::new(0.0, 4.0, 0.0),
                Vec3::new(hx * 1.0, 4.0, hz * 1.0),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::CurtainGlassModern,
                Vec3::new(0.0, (h + 8.0) * 0.5, 0.0),
                Vec3::new(hx * 0.82, (h - 8.0) * 0.5, hz * 0.82),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::CurtainGlassModern,
                Vec3::new(0.0, h * 0.83, 0.0),
                Vec3::new(hx * 0.70, h * 0.07, hz * 0.70),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::CurtainGlassModern,
                Vec3::new(0.0, h * 0.94, 0.0),
                Vec3::new(hx * 0.55, h * 0.06, hz * 0.55),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::OfficeConcreteGrid,
                Vec3::new(0.0, h + 3.0, 0.0),
                Vec3::new(hx * 0.42, 3.0, hz * 0.42),
                tiled,
            );
            for slot in 0..4 {
                let x = (slot as f32 - 1.5) * hx * 0.38;
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::OfficeConcreteGrid,
                    Vec3::new(x, (h + 8.0) * 0.5, hz * 0.84),
                    Vec3::new(0.12, (h - 8.0) * 0.5, 0.12),
                    tiled,
                );
            }
            lot_box(
                out,
                frame,
                FacadeMaterial::BrutalistBoardConcrete,
                Vec3::new(hx * 0.20, h + 9.0, 0.0),
                Vec3::new(0.14, 6.0, 0.14),
                tiled,
            );
        }
        Archetype::MidRiseResidential => {
            lot_box(
                out,
                frame,
                FacadeMaterial::HkMosaicTileCream,
                Vec3::new(0.0, 2.0, 0.0),
                Vec3::new(hx * 1.02, 2.0, hz * 1.02),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::HkMosaicTileTeal,
                Vec3::new(0.0, (h + 4.0) * 0.5, 0.0),
                Vec3::new(hx * 0.88, (h - 4.0) * 0.5, hz * 0.88),
                tiled,
            );
            let balcony_floors = (lot.floors / 6).clamp(3, 6) as usize;
            for floor in 0..balcony_floors {
                let y = 6.0 + floor as f32 * ((h - 8.0) / balcony_floors as f32).max(3.0);
                for sign in [1.0_f32, -1.0] {
                    lot_box(
                        out,
                        frame,
                        FacadeMaterial::HkMosaicTileCream,
                        Vec3::new(0.0, y, sign * (hz * 0.90 + 0.6)),
                        Vec3::new(hx * 0.62, 0.14, 0.72),
                        tiled,
                    );
                }
            }
            for slot in 0..8 {
                let x = (slot as f32 - 3.5) * hx * 0.20;
                let y = 8.0 + (slot % 4) as f32 * 5.2;
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::BrutalistBoardConcrete,
                    Vec3::new(x, y, hz * 0.90),
                    Vec3::new(0.34, 0.32, 0.34),
                    tiled,
                );
            }
            lot_box(
                out,
                frame,
                FacadeMaterial::HkMosaicTileCream,
                Vec3::new(-hx * 0.18, h + 1.2, -hz * 0.15),
                Vec3::new(hx * 0.22, 1.2, hz * 0.22),
                tiled,
            );
        }
        Archetype::ElevatedFlyoverPylon => {
            let deck_y = (h + 5.0).max(7.2);
            lot_box(
                out,
                frame,
                FacadeMaterial::WetHkAsphalt,
                Vec3::new(0.0, deck_y, 0.0),
                Vec3::new(hx * 1.0, 0.32, hz * 0.62),
                tiled,
            );
            for sign in [1.0_f32, -1.0] {
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::BrutalistBoardConcrete,
                    Vec3::new(0.0, deck_y + 0.85, sign * hz * 0.60),
                    Vec3::new(hx * 0.98, 0.42, 0.12),
                    tiled,
                );
            }
            for slot in 0..3 {
                let x = (slot as f32 - 1.0) * hx * 0.62;
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::BrutalistBoardConcrete,
                    Vec3::new(x, deck_y * 0.5, 0.0),
                    Vec3::new(0.55, deck_y * 0.5, hz * 0.30),
                    tiled,
                );
            }
            lot_rotated_box(
                out,
                frame,
                FacadeMaterial::WetHkAsphalt,
                Vec3::new(hx * 0.86, deck_y * 0.72, 0.0),
                Vec3::new(hx * 0.18, 0.28, hz * 0.50),
                Quat::from_rotation_z(-0.20),
                tiled,
            );
        }
        Archetype::AlleyShophouse => {
            lot_box(
                out,
                frame,
                FacadeMaterial::CorrugatedRollShutter,
                Vec3::new(0.0, 1.7, 0.0),
                Vec3::new(hx * 1.0, 1.7, hz * 1.0),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::HkMosaicTileCream,
                Vec3::new(0.0, (h + 3.4) * 0.5, 0.0),
                Vec3::new(hx * 0.92, (h - 3.4) * 0.5, hz * 0.92),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::CorrugatedRollShutter,
                Vec3::new(0.0, 3.6, hz + 0.75),
                Vec3::new(hx * 0.78, 0.12, 1.2),
                tiled,
            );
            // The alley's two upper boards are tenancy boards: the ledger places
            // one per bay with its own tenant and artwork.
            lot_box(
                out,
                frame,
                FacadeMaterial::CorrugatedRollShutter,
                Vec3::new(-hx * 0.25, h + 0.9, -hz * 0.30),
                Vec3::new(hx * 0.20, 0.9, hz * 0.18),
                tiled,
            );
        }
        Archetype::WaterfrontWarehouse => {
            lot_box(
                out,
                frame,
                FacadeMaterial::SidewalkPavingBlocks,
                Vec3::new(0.0, 0.25, 0.0),
                Vec3::new(hx * 1.18, 0.25, hz * 1.18),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::OfficeConcreteGrid,
                Vec3::new(0.0, h * 0.35 + 0.4, 0.0),
                Vec3::new(hx * 0.95, h * 0.35, hz * 0.95),
                tiled,
            );
            lot_rotated_box(
                out,
                frame,
                FacadeMaterial::OfficeConcreteGrid,
                Vec3::new(-hx * 0.36, h * 0.82, 0.0),
                Vec3::new(hx * 0.54, 0.16, hz * 0.98),
                Quat::from_rotation_z(0.16),
                tiled,
            );
            lot_rotated_box(
                out,
                frame,
                FacadeMaterial::OfficeConcreteGrid,
                Vec3::new(hx * 0.36, h * 0.82, 0.0),
                Vec3::new(hx * 0.54, 0.16, hz * 0.98),
                Quat::from_rotation_z(-0.16),
                tiled,
            );
            for slot in 0..3 {
                let x = (slot as f32 - 1.0) * hx * 0.55;
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::CorrugatedRollShutter,
                    Vec3::new(x, h * 0.24 + 0.4, hz * 0.96),
                    Vec3::new(hx * 0.18, h * 0.20, 0.14),
                    tiled,
                );
            }
            lot_box(
                out,
                frame,
                FacadeMaterial::CorrugatedRollShutter,
                Vec3::new(0.0, 3.6, hz * 1.10),
                Vec3::new(hx * 0.78, 0.16, 1.1),
                tiled,
            );
            for slot in 0..4 {
                let x = (slot as f32 - 1.5) * hx * 0.52;
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::GraniteRetainingWall,
                    Vec3::new(x, 0.75, hz * 1.18),
                    Vec3::new(0.28, 0.5, 0.28),
                    tiled,
                );
            }
        }
    }

    // Tenancy boards last: one owner per socket, from the shared ledger.
    if let Some((frontage, signs)) = storefront {
        emit_storefront_boards(out, lot, chunk_origin, frontage, signs);
    }
}

/// Building-free waterfront chunks (C1 `building_lots = 0`) still need a quay,
/// seawall and pier silhouette so the far field has no hole.
fn paint_waterfront_high(out: &mut LotMaterials) {
    let tiled = UvMode::Tiled;
    let frame = LotFrame {
        center: Vec3::new(CITY_CHUNK_SIZE_M * 0.5, 0.0, CITY_CHUNK_SIZE_M * 0.5),
        yaw: Quat::IDENTITY,
        half: Vec3::new(CITY_CHUNK_SIZE_M * 0.5, 4.0, CITY_CHUNK_SIZE_M * 0.5),
    };
    lot_box(
        out,
        frame,
        FacadeMaterial::SidewalkPavingBlocks,
        Vec3::new(0.0, 0.18, 34.0),
        Vec3::new(56.0, 0.18, 26.0),
        tiled,
    );
    lot_box(
        out,
        frame,
        FacadeMaterial::GraniteRetainingWall,
        Vec3::new(0.0, 0.9, 61.0),
        Vec3::new(58.0, 0.9, 1.2),
        tiled,
    );
    for pier in 0..2 {
        let x = (pier as f32 - 0.5) * 36.0;
        lot_box(
            out,
            frame,
            FacadeMaterial::SidewalkPavingBlocks,
            Vec3::new(x, 0.35, 72.0),
            Vec3::new(7.0, 0.35, 16.0),
            tiled,
        );
        for side in [1.0_f32, -1.0] {
            lot_box(
                out,
                frame,
                FacadeMaterial::GraniteRetainingWall,
                Vec3::new(x + side * 6.8, 0.55, 72.0),
                Vec3::new(0.35, 0.55, 16.0),
                tiled,
            );
        }
    }
    for slot in 0..18 {
        let x = (slot as f32 - 8.5) * 6.4;
        lot_box(
            out,
            frame,
            FacadeMaterial::CorrugatedRollShutter,
            Vec3::new(x, 1.1, 34.0),
            Vec3::new(0.09, 0.85, 0.09),
            tiled,
        );
    }
}

// ---------------------------------------------------------------------------
// Non-building content geometry (workstream D2)
// ---------------------------------------------------------------------------

/// Street-level geometry for one non-building content parcel.
///
/// These are deliberately cheap boxes and plates: the v0.2.4 slice proves the
/// *type* exists, is queryable and renders at street scale.  Workstream H owns
/// the kit that replaces the massing with real shopfronts, stalls and shelters.
fn paint_content(lot: &ContentLotSpec, chunk_origin: Vec3, out: &mut LotMaterials) {
    let frame = lot.frame(chunk_origin);
    let hx = frame.half.x;
    let hz = frame.half.z;
    let h = lot.kind.height_m();
    let tiled = UvMode::Tiled;
    let paving = FacadeMaterial::SidewalkPavingBlocks;
    let granite = FacadeMaterial::GraniteRetainingWall;

    // Every content parcel keeps a paved apron so it reads as public ground.
    lot_box(
        out,
        frame,
        paving,
        Vec3::new(0.0, 0.08, 0.0),
        Vec3::new(hx + 0.6, 0.08, hz + 0.6),
        tiled,
    );

    // D6 fills every generated chunk with one facility.  Painting the full
    // five-material dressing in all 56 chunks multiplies the 130 m facade batch
    // count past the street budget, so generated facilities keep a readable
    // three-material silhouette (canopies + benches, or one civic mass).  The
    // authored seam keeps the full dressing.
    if !lot.rich {
        match lot.kind {
            ContentKind::PocketPark | ContentKind::Plaza | ContentKind::PierPromenade => {
                for slot in 0..3 {
                    let x = (slot as f32 - 1.0) * hx * 0.55;
                    lot_box(
                        out,
                        frame,
                        FacadeMaterial::HkMosaicTileTeal,
                        Vec3::new(x, 2.4, -hz * 0.3),
                        Vec3::new(0.9, 0.7, 0.9),
                        tiled,
                    );
                }
                for slot in 0..2 {
                    let x = (slot as f32 - 0.5) * hx * 0.8;
                    lot_box(
                        out,
                        frame,
                        granite,
                        Vec3::new(x, 0.42, hz * 0.5),
                        Vec3::new(0.95, 0.14, 0.3),
                        tiled,
                    );
                }
            }
            _ => {
                lot_box(
                    out,
                    frame,
                    lot.kind.primary_material(),
                    Vec3::new(0.0, h * 0.5, 0.0),
                    Vec3::new(hx * 0.9, h * 0.5, hz * 0.9),
                    tiled,
                );
            }
        }
        return;
    }

    match lot.kind {
        ContentKind::PocketPark => {
            for slot in 0..3 {
                let x = (slot as f32 - 1.0) * hx * 0.55;
                lot_box(
                    out,
                    frame,
                    granite,
                    Vec3::new(x, 0.45, -hz * 0.35),
                    Vec3::new(0.7, 0.35, 0.7),
                    tiled,
                );
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::WeatheredRedBrick,
                    Vec3::new(x, 1.25, -hz * 0.35),
                    Vec3::new(0.14, 0.8, 0.14),
                    tiled,
                );
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::HkMosaicTileTeal,
                    Vec3::new(x, 2.5, -hz * 0.35),
                    Vec3::new(0.9, 0.8, 0.9),
                    tiled,
                );
            }
            for slot in 0..2 {
                let x = (slot as f32 - 0.5) * hx * 0.8;
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::HkMosaicTileCream,
                    Vec3::new(x, 0.42, hz * 0.55),
                    Vec3::new(0.95, 0.12, 0.28),
                    tiled,
                );
            }
        }
        ContentKind::Plaza => {
            for slot in 0..4 {
                let x = (slot as f32 - 1.5) * hx * 0.42;
                let z = -hz * 0.45;
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::HkMosaicTileTeal,
                    Vec3::new(x, 0.55, z),
                    Vec3::new(1.1, 0.45, 0.55),
                    tiled,
                );
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::CorrugatedRollShutter,
                    Vec3::new(x, 2.35, z),
                    Vec3::new(1.35, 0.06, 0.85),
                    tiled,
                );
                for side in [1.0_f32, -1.0] {
                    lot_box(
                        out,
                        frame,
                        FacadeMaterial::HkMosaicTileTeal,
                        Vec3::new(x + side * 1.15, 1.2, z + 0.6),
                        Vec3::new(0.06, 1.2, 0.06),
                        tiled,
                    );
                }
            }
            // Market gate frame on the street edge.
            for side in [1.0_f32, -1.0] {
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::WeatheredRedBrick,
                    Vec3::new(side * hx * 0.55, 1.9, hz * 0.72),
                    Vec3::new(0.22, 1.9, 0.22),
                    tiled,
                );
            }
            lot_box(
                out,
                frame,
                FacadeMaterial::WeatheredRedBrick,
                Vec3::new(0.0, 3.95, hz * 0.72),
                Vec3::new(hx * 0.62, 0.28, 0.28),
                tiled,
            );
        }
        ContentKind::TramStop => {
            lot_box(
                out,
                frame,
                granite,
                Vec3::new(0.0, 0.19, 0.0),
                Vec3::new(hx * 0.98, 0.19, hz * 0.98),
                tiled,
            );
            for slot in 0..4 {
                let x = (slot as f32 - 1.5) * hx * 0.45;
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::CurtainGlassModern,
                    Vec3::new(x, 1.45, -hz * 0.30),
                    Vec3::new(0.05, 1.45, 0.05),
                    tiled,
                );
            }
            lot_box(
                out,
                frame,
                FacadeMaterial::CurtainGlassModern,
                Vec3::new(0.0, 2.9, -hz * 0.30),
                Vec3::new(hx * 0.92, 0.08, hz * 0.55),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::HkMosaicTileTeal,
                Vec3::new(hx * 0.60, 1.2, -hz * 0.30),
                Vec3::new(0.22, 0.75, 0.10),
                tiled,
            );
        }
        ContentKind::PoliceStation => {
            lot_box(
                out,
                frame,
                FacadeMaterial::OfficeConcreteGrid,
                Vec3::new(0.0, 2.2, 0.0),
                Vec3::new(hx * 0.98, 2.2, hz * 0.98),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::OfficeConcreteGrid,
                Vec3::new(0.0, h * 0.5 + 2.2, 0.0),
                Vec3::new(hx * 0.72, h * 0.5 - 2.2, hz * 0.72),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::CurtainGlassModern,
                Vec3::new(0.0, 1.4, hz * 0.99),
                Vec3::new(hx * 0.30, 1.4, 0.06),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::BrutalistBoardConcrete,
                Vec3::new(0.0, 4.6, hz + 0.8),
                Vec3::new(hx * 0.55, 0.16, 1.0),
                tiled,
            );
            for side in [1.0_f32, -1.0] {
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::BrutalistBoardConcrete,
                    Vec3::new(side * hx * 0.45, 2.3, hz + 1.6),
                    Vec3::new(0.16, 2.3, 0.16),
                    tiled,
                );
            }
            lot_box(
                out,
                frame,
                FacadeMaterial::BrutalistBoardConcrete,
                Vec3::new(hx * 0.30, h + 0.9, 0.0),
                Vec3::new(0.10, 0.9, 0.10),
                tiled,
            );
        }
        ContentKind::FireStation => {
            lot_box(
                out,
                frame,
                FacadeMaterial::WeatheredRedBrick,
                Vec3::new(0.0, 2.6, 0.0),
                Vec3::new(hx * 0.98, 2.6, hz * 0.98),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::WeatheredRedBrick,
                Vec3::new(0.0, h * 0.5 + 2.6, 0.0),
                Vec3::new(hx * 0.70, h * 0.5 - 2.6, hz * 0.70),
                tiled,
            );
            for slot in 0..2 {
                let x = (slot as f32 - 0.5) * hx * 0.72;
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::CorrugatedRollShutter,
                    Vec3::new(x, 1.9, hz * 0.995),
                    Vec3::new(hx * 0.28, 1.9, 0.05),
                    tiled,
                );
            }
            lot_box(
                out,
                frame,
                FacadeMaterial::GraniteRetainingWall,
                Vec3::new(-hx * 0.72, h * 0.5, -hz * 0.5),
                Vec3::new(0.9, h * 0.5, 0.9),
                tiled,
            );
        }
        ContentKind::Clinic => {
            lot_box(
                out,
                frame,
                FacadeMaterial::HkMosaicTileCream,
                Vec3::new(0.0, 1.8, 0.0),
                Vec3::new(hx * 0.96, 1.8, hz * 0.96),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::HkMosaicTileCream,
                Vec3::new(0.0, h * 0.5 + 1.8, 0.0),
                Vec3::new(hx * 0.78, h * 0.5 - 1.8, hz * 0.78),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::HkMosaicTileTeal,
                Vec3::new(hx * 0.55, 3.4, hz + 0.65),
                Vec3::new(0.28, 0.8, 0.10),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::CurtainGlassModern,
                Vec3::new(0.0, 3.1, hz + 0.7),
                Vec3::new(hx * 0.42, 0.12, 0.7),
                tiled,
            );
            for slot in 0..4 {
                let x = (slot as f32 - 1.5) * hx * 0.42;
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::BrutalistBoardConcrete,
                    Vec3::new(x, 6.2, hz * 0.82),
                    Vec3::new(0.34, 0.30, 0.34),
                    tiled,
                );
            }
        }
        ContentKind::PublicToilet => {
            lot_box(
                out,
                frame,
                FacadeMaterial::GraniteRetainingWall,
                Vec3::new(0.0, h * 0.5, 0.0),
                Vec3::new(hx * 0.92, h * 0.5, hz * 0.92),
                tiled,
            );
            lot_box(
                out,
                frame,
                FacadeMaterial::SidewalkPavingBlocks,
                Vec3::new(0.0, h + 0.15, 0.0),
                Vec3::new(hx * 0.98, 0.15, hz * 0.98),
                tiled,
            );
            for side in [1.0_f32, -1.0] {
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::HkMosaicTileTeal,
                    Vec3::new(side * hx * 0.35, 1.05, hz * 0.93),
                    Vec3::new(0.42, 1.05, 0.04),
                    tiled,
                );
            }
            lot_box(
                out,
                frame,
                FacadeMaterial::BrutalistBoardConcrete,
                Vec3::new(hx * 0.55, h + 0.9, -hz * 0.4),
                Vec3::new(0.16, 0.9, 0.16),
                tiled,
            );
        }
        ContentKind::PierPromenade => {
            lot_box(
                out,
                frame,
                FacadeMaterial::SidewalkPavingBlocks,
                Vec3::new(0.0, 0.22, 0.0),
                Vec3::new(hx, 0.22, hz),
                tiled,
            );
            let posts = 12usize;
            for slot in 0..posts {
                let x = (slot as f32 / (posts as f32 - 1.0) - 0.5) * hx * 1.94;
                for side in [1.0_f32, -1.0] {
                    lot_box(
                        out,
                        frame,
                        FacadeMaterial::GraniteRetainingWall,
                        Vec3::new(x, 0.9, side * hz * 0.94),
                        Vec3::new(0.09, 0.7, 0.09),
                        tiled,
                    );
                }
            }
            for slot in 0..2 {
                let x = (slot as f32 - 0.5) * hx * 0.9;
                lot_box(
                    out,
                    frame,
                    FacadeMaterial::TerrazzoPodiumStone,
                    Vec3::new(x, 1.2, 0.0),
                    Vec3::new(0.9, 0.12, hz * 0.36),
                    tiled,
                );
                for side in [1.0_f32, -1.0] {
                    lot_box(
                        out,
                        frame,
                        FacadeMaterial::GraniteRetainingWall,
                        Vec3::new(x + side * 0.8, 0.65, 0.0),
                        Vec3::new(0.08, 0.65, 0.08),
                        tiled,
                    );
                }
            }
        }
    }
}

/// Cheap HLOD massing for a content parcel: one low prism in the atlas.
///
/// Content lots share the chunk budget with the buildings, so they contribute a
/// single prism instead of a full block.
fn paint_hlod_content(lot: &ContentLotSpec, chunk_origin: Vec3, out: &mut MeshBuilder) {
    let frame = lot.frame(chunk_origin);
    let mode = UvMode::AtlasIsland(lot.kind.atlas_tile());
    if lot.kind.is_open_air() {
        // 2-triangle pad: the far field must not read a park or pier as massing.
        push_box(
            out,
            frame.center + Vec3::new(0.0, 0.15, 0.0),
            Vec3::new(frame.half.x, 0.15, frame.half.z),
            Quat::IDENTITY,
            mode,
            lot.kind.primary_material(),
        );
        return;
    }
    let h = lot.kind.height_m().max(0.6);
    push_prism8(
        out,
        frame.center + Vec3::new(0.0, h * 0.5, 0.0),
        Vec3::new(frame.half.x, h * 0.5, frame.half.z),
        mode,
        lot.kind.primary_material(),
    );
}

// ---------------------------------------------------------------------------
// Chunk HLOD: one mesh, one atlas, 800..=1500 triangles
// ---------------------------------------------------------------------------

fn paint_hlod_lot(
    lot: &LotSpec,
    chunk_origin: Vec3,
    lot_count: usize,
    detail: bool,
    storefront: Option<&(FrontagePlan, SignPlan)>,
    out: &mut MeshBuilder,
) {
    let frame = LotFrame::new(lot, chunk_origin);
    let hlod_material = lot.archetype.primary_material();
    let tile = hlod_material.atlas_tile();
    let mode = UvMode::AtlasIsland(tile);
    let hx = frame.half.x;
    let hz = frame.half.z;
    let h = frame.half.y;
    let center = frame.center;

    // One chamfered massing prism keeps the HK skyline silhouette at 28
    // triangles per parcel.  A D6-dense chunk only spends the extra crown,
    // podium, sign fin and facade fins on its first
    // [`HLOD_DETAILED_LOTS`] parcels, so the one-draw far field stays inside
    // [`HLOD_MAX_TRIS`] no matter how many lots the density target adds.
    push_prism8(
        out,
        center + Vec3::new(0.0, h * 0.5, 0.0),
        Vec3::new(hx, h * 0.5, hz),
        mode,
        hlod_material,
    );
    if !detail {
        return;
    }
    push_box(
        out,
        center + Vec3::new(0.0, h + 0.5, 0.0),
        Vec3::new(hx * 0.82, 0.5, hz * 0.82),
        Quat::IDENTITY,
        mode,
        hlod_material,
    );
    // Street podium and projecting sign fin.
    push_box(
        out,
        center + Vec3::new(0.0, 2.0, 0.0),
        Vec3::new(hx * 1.02, 2.0, hz * 1.02),
        Quat::IDENTITY,
        mode,
        hlod_material,
    );
    // A tenancy lot keeps the board its own ledger resolved, at the exact LOD0
    // transform, so a switch between high detail and HLOD never shows a second
    // sign at a slightly different offset.  Parcels without a shopfront keep the
    // silhouette fin, and a kit-owned face contributes nothing here.
    match storefront {
        Some((frontage, signs)) if signs.owner == SignOwner::Archetype => {
            if let Some(board) = signs.hlod_board(&frontage.frame) {
                push_box(
                    out,
                    board.center - chunk_origin,
                    board.half,
                    board.yaw,
                    mode,
                    hlod_material,
                );
            }
        }
        Some(_) => {}
        None => push_box(
            out,
            center + Vec3::new(0.0, 5.5, hz + 0.4),
            Vec3::new(hx * 0.28, 1.4, 0.16),
            Quat::IDENTITY,
            mode,
            hlod_material,
        ),
    }

    // Facade fins restore vertical rhythm without a texture read per building.
    let fins = (10usize.saturating_sub(lot_count)).clamp(2, 6);
    for slot in 0..fins {
        let t = (slot as f32 + 1.0) / (fins as f32 + 1.0);
        let x = (t - 0.5) * hx * 1.5;
        push_box(
            out,
            center + Vec3::new(x, h * 0.55, hz * 0.94),
            Vec3::new(0.12, h * 0.42, 0.12),
            Quat::IDENTITY,
            mode,
            hlod_material,
        );
    }
}

/// One flat paving plate covering the city envelope minus the authored playable
/// block (which it overlaps by two metres), as a single draw.
///
/// The collision surface sits at `y = 0`; the visual plate is dropped five
/// centimetres so it can never z-fight with the authored Central roads it meets.
/// The chunk HLOD owns a block-scale ground plate too, but that plate is culled
/// inside the high-detail radius - without this mesh the expansion reads as
/// buildings floating over void at street level next to the generated lots.
pub fn build_expansion_ground_mesh() -> CpuMesh {
    let mut out = MeshBuilder::default();
    // Continuous metre UVs: the plate is up to 122 m across, so vertex-wrapped
    // atlas coordinates would interpolate across the whole atlas and sample the
    // wrong family.  It is drawn with the paving *tiling* material instead.
    let paving = UvMode::Tiled;
    for (center, half) in crate::city_chunks::geography::city_ground_rects() {
        push_box(
            &mut out,
            center - Vec3::Y * 0.05,
            half,
            Quat::IDENTITY,
            paving,
            FacadeMaterial::SidewalkPavingBlocks,
        );
    }
    out.into_mesh()
}

fn paint_hlod_context(cx: i16, cz: i16, waterfront: bool, out: &mut MeshBuilder) {
    // v0.2.7 C2: the far field of the slice derives its ground from the same
    // owned surface polygons the near street uses.  No anonymous plate or fixed
    // asphalt strip is painted over released street space there.
    match super::street_net::v027_slice().hlod_ground(cx, cz) {
        Some(ground) => paint_hlod_slice_ground(&ground, cx, cz, out),
        None => {
            paint_hlod_plate(waterfront, out);
            paint_hlod_furniture(out);
        }
    }
}

/// Far-context ground for one slice chunk: one flat quad per owned surface,
/// sampled with that surface's material atlas island.  Residual terrain is left
/// unclaimed so the eternal ground plate answers there instead of a slab that
/// could mask a released lane.
fn paint_hlod_slice_ground(
    ground: &[super::street_net::HlodGroundQuad],
    cx: i16,
    cz: i16,
    out: &mut MeshBuilder,
) {
    // Chunk meshes are chunk-local; surface polygons arrive in world XZ.
    let origin = Vec2::new(cx as f32 * CITY_CHUNK_SIZE_M, cz as f32 * CITY_CHUNK_SIZE_M);
    for quad in ground {
        let min = quad.min - origin;
        let max = quad.max - origin;
        let material = match quad.kind {
            super::street_net::SectionSurfaceKind::Carriageway => FacadeMaterial::WetHkAsphalt,
            super::street_net::SectionSurfaceKind::CurbFace
            | super::street_net::SectionSurfaceKind::Threshold => {
                FacadeMaterial::GraniteRetainingWall
            }
            super::street_net::SectionSurfaceKind::Sidewalk
            | super::street_net::SectionSurfaceKind::PublicOpenSpace
            | super::street_net::SectionSurfaceKind::ServiceYard => {
                FacadeMaterial::SidewalkPavingBlocks
            }
            super::street_net::SectionSurfaceKind::ResidualTerrain => continue,
        };
        let mode = UvMode::AtlasIsland(material.atlas_tile());
        let extent = max - min;
        let at =
            |u: f32, v: f32| Vec3::new(min.x + extent.x * u, quad.y_top_m, min.y + extent.y * v);
        let uv = |u: f32, v: f32| {
            // Centre the face on the island so the padded UVs stay in [0, 1].
            uv_point(
                mode,
                Vec2::new((u - 0.5) * extent.x, (v - 0.5) * extent.y),
                extent,
                material.metres_per_repeat_uv(),
            )
        };
        out.quad(
            [at(0.0, 0.0), at(0.0, 1.0), at(1.0, 1.0), at(1.0, 0.0)],
            [uv(0.0, 0.0), uv(0.0, 1.0), uv(1.0, 1.0), uv(1.0, 0.0)],
            [Vec3::Y; 4],
        );
    }
}

/// The pre-v0.2.7 far ground: one 122 m paving plate plus two fixed asphalt
/// strips per chunk.  Kept as the fallback for chunks no section owns, and as
/// the "before" arm of the slice occlusion test.
fn paint_hlod_plate(waterfront: bool, out: &mut MeshBuilder) {
    let sidewalk = UvMode::AtlasIsland(FacadeMaterial::SidewalkPavingBlocks.atlas_tile());
    let asphalt = UvMode::AtlasIsland(FacadeMaterial::WetHkAsphalt.atlas_tile());
    let granite = UvMode::AtlasIsland(FacadeMaterial::GraniteRetainingWall.atlas_tile());
    let base = Vec3::new(CITY_CHUNK_SIZE_M * 0.5, 0.0, CITY_CHUNK_SIZE_M * 0.5);
    // One block-scale ground plate + two kerb strips.
    push_box(
        out,
        base + Vec3::new(0.0, 0.12, 0.0),
        Vec3::new(61.0, 0.12, 61.0),
        Quat::IDENTITY,
        sidewalk,
        FacadeMaterial::SidewalkPavingBlocks,
    );
    for sign in [1.0_f32, -1.0] {
        push_box(
            out,
            base + Vec3::new(0.0, 0.28, sign * 54.0),
            Vec3::new(56.0, 0.16, 2.4),
            Quat::IDENTITY,
            asphalt,
            FacadeMaterial::WetHkAsphalt,
        );
    }
    if waterfront {
        push_box(
            out,
            base + Vec3::new(0.0, 0.9, 57.0),
            Vec3::new(58.0, 0.9, 1.1),
            Quat::IDENTITY,
            granite,
            FacadeMaterial::GraniteRetainingWall,
        );
        for pier in 0..2 {
            let x = (pier as f32 - 0.5) * 36.0;
            push_box(
                out,
                base + Vec3::new(x, 0.35, 68.0),
                Vec3::new(7.0, 0.35, 14.0),
                Quat::IDENTITY,
                sidewalk,
                FacadeMaterial::SidewalkPavingBlocks,
            );
            push_box(
                out,
                base + Vec3::new(x, 1.2, 68.0),
                Vec3::new(6.6, 0.5, 13.6),
                Quat::IDENTITY,
                asphalt,
                FacadeMaterial::WetHkAsphalt,
            );
        }
    }
}

fn paint_hlod_furniture(out: &mut MeshBuilder) {
    let granite = UvMode::AtlasIsland(FacadeMaterial::GraniteRetainingWall.atlas_tile());
    let base = Vec3::new(CITY_CHUNK_SIZE_M * 0.5, 0.0, CITY_CHUNK_SIZE_M * 0.5);
    // Street lamps / bollards anchored to the chunk transform.
    for slot in 0..8 {
        let x = (slot as f32 - 3.5) * 14.0;
        push_box(
            out,
            base + Vec3::new(x, 2.8, -58.0),
            Vec3::new(0.11, 2.8, 0.11),
            Quat::IDENTITY,
            granite,
            FacadeMaterial::GraniteRetainingWall,
        );
    }
    for slot in 0..4 {
        let z = (slot as f32 - 1.5) * 22.0;
        push_box(
            out,
            base + Vec3::new(-58.0, 0.55, z),
            Vec3::new(0.16, 0.55, 0.16),
            Quat::IDENTITY,
            granite,
            FacadeMaterial::GraniteRetainingWall,
        );
    }
}

fn pad_hlod_budget(out: &mut MeshBuilder) {
    let base = Vec3::new(CITY_CHUNK_SIZE_M * 0.5, 0.0, CITY_CHUNK_SIZE_M * 0.5);
    let granite = UvMode::AtlasIsland(FacadeMaterial::GraniteRetainingWall.atlas_tile());
    let mut slot = 0usize;
    while out.tri_count() < HLOD_MIN_TRIS && slot < 96 {
        let ring = slot / 12;
        let along = (slot % 12) as f32 - 5.5;
        let (x, z) = match ring % 4 {
            0 => (along * 9.0, 59.0),
            1 => (along * 9.0, -59.0),
            2 => (59.0, along * 9.0),
            _ => (-59.0, along * 9.0),
        };
        // A waist-high railing post / bollard is a plausible 12-tri filler.
        push_box(
            out,
            base + Vec3::new(x, 0.55, z),
            Vec3::new(0.09, 0.55, 0.09),
            Quat::IDENTITY,
            granite,
            FacadeMaterial::GraniteRetainingWall,
        );
        slot += 1;
    }
}

// ---------------------------------------------------------------------------
// Public chunk builder
// ---------------------------------------------------------------------------

/// Builds one chunk's `high_batches` and combined HLOD from building lots only.
pub fn build_chunk_mesh(cx: i16, cz: i16, lots: &[LotSpec], waterfront: bool) -> ChunkMesh {
    build_chunk_mesh_with_content(cx, cz, lots, &[], waterfront)
}

/// Builds one chunk's `high_batches` and combined HLOD, including the
/// non-building content parcels (workstream D2).
pub fn build_chunk_mesh_with_content(
    cx: i16,
    cz: i16,
    lots: &[LotSpec],
    content: &[ContentLotSpec],
    waterfront: bool,
) -> ChunkMesh {
    build_chunk_mesh_owned(cx, cz, lots, content, waterfront, SignOwner::Archetype)
}

/// Same build with explicit sign ownership.
///
/// The live path is [`SignOwner::Archetype`] because `city_chunk_plans` does not
/// activate the frontage kit yet; the kit path passes [`SignOwner::FrontageKit`],
/// which suppresses the archetype's shop-face boards while keeping its fins and
/// its signs on the other elevations.  Exactly one side emits each socket.
pub fn build_chunk_mesh_owned(
    cx: i16,
    cz: i16,
    lots: &[LotSpec],
    content: &[ContentLotSpec],
    waterfront: bool,
    sign_owner: SignOwner,
) -> ChunkMesh {
    let chunk_origin = Vec3::new(
        cx as f32 * CITY_CHUNK_SIZE_M,
        0.0,
        cz as f32 * CITY_CHUNK_SIZE_M,
    );
    let mut materials = LotMaterials::new();
    // One signage ledger per chunk, resolved before any lot is painted: a bay's
    // artwork is chosen against its neighbours, not re-derived per lot.
    let storefronts = chunk_storefront_signs(lots, sign_owner);

    if lots.is_empty() && waterfront {
        paint_waterfront_high(&mut materials);
    }
    for lot in lots {
        paint_high(lot, chunk_origin, &mut materials, storefronts.get(&lot.id));
    }
    for lot in content {
        paint_content(lot, chunk_origin, &mut materials);
    }

    let mut hlod = MeshBuilder::default();
    for (index, lot) in lots.iter().enumerate() {
        paint_hlod_lot(
            lot,
            chunk_origin,
            lots.len(),
            index < HLOD_DETAILED_LOTS,
            storefronts.get(&lot.id),
            &mut hlod,
        );
    }
    for lot in content {
        paint_hlod_content(lot, chunk_origin, &mut hlod);
    }
    paint_hlod_context(cx, cz, waterfront, &mut hlod);
    pad_hlod_budget(&mut hlod);

    let degenerate_uv_faces = materials
        .builders
        .iter()
        .map(|builder| builder.degenerate_uv_faces)
        .sum::<usize>()
        + hlod.degenerate_uv_faces;
    let high_batches = materials.into_batches();
    let hlod = hlod.into_mesh();
    let mut min = Vec3::splat(f32::MAX);
    let mut max = Vec3::splat(f32::MIN);
    let mut include = |mesh: &CpuMesh| {
        for vertex in &mesh.verts {
            let p = Vec3::from(vertex.pos);
            min = min.min(p);
            max = max.max(p);
        }
    };
    for batch in &high_batches {
        include(&batch.mesh);
    }
    include(&hlod);
    if min.x > max.x {
        min = Vec3::new(0.0, 0.0, 0.0);
        max = Vec3::new(CITY_CHUNK_SIZE_M, 1.0, CITY_CHUNK_SIZE_M);
    }
    let aabb = Aabb { min, max };

    ChunkMesh {
        cx,
        cz,
        lot_count: lots.len(),
        high_batches,
        hlod,
        aabb,
        degenerate_uv_faces,
    }
}

/// The four authored hero chunks, kept byte-identical to `map_hk_cyberpunk`.
pub fn is_hero_chunk(cx: i16, cz: i16) -> bool {
    let min_x = HERO_ENVELOPE_MIN.x;
    let max_x = HERO_ENVELOPE_MAX.x;
    let min_z = HERO_ENVELOPE_MIN.z;
    let max_z = HERO_ENVELOPE_MAX.z;
    let origin_x = cx as f32 * CITY_CHUNK_SIZE_M;
    let origin_z = cz as f32 * CITY_CHUNK_SIZE_M;
    origin_x >= min_x && origin_x < max_x && origin_z >= min_z && origin_z < max_z
}

/// Counts triangles whose geometric normal disagrees with their vertex normals.
///
/// The opaque pass culls back faces, so a box face that winds the wrong way is an
/// invisible wall.  This is the regression guard for both the archetypes and the
/// frontage kit.
#[cfg(test)]
pub(crate) fn outward_winding_errors(mesh: &CpuMesh) -> usize {
    mesh.indices
        .chunks_exact(3)
        .filter(|tri| {
            let p = [
                Vec3::from(mesh.verts[tri[0] as usize].pos),
                Vec3::from(mesh.verts[tri[1] as usize].pos),
                Vec3::from(mesh.verts[tri[2] as usize].pos),
            ];
            let n = [
                Vec3::from(mesh.verts[tri[0] as usize].normal),
                Vec3::from(mesh.verts[tri[1] as usize].normal),
                Vec3::from(mesh.verts[tri[2] as usize].normal),
            ];
            let geometric = (p[1] - p[0]).cross(p[2] - p[0]);
            let vertex = n[0] + n[1] + n[2];
            geometric.length_squared() > 1e-12
                && vertex.length_squared() > 1e-12
                && geometric.dot(vertex) <= 0.0
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lot(archetype: Archetype, height: f32) -> LotSpec {
        LotSpec {
            id: 0,
            archetype,
            center: Vec2::new(64.0, 64.0),
            size: Vec2::new(22.0, 18.0),
            yaw_rad: 0.0,
            floors: 8,
            height_m: height,
        }
    }

    /// Re-derives every triangle's tangent frame from its positions and UVs and
    /// checks the stored attributes against it.
    fn assert_tangent_frames_match_uv_gradients(mesh: &CpuMesh) -> usize {
        let mut checked = 0usize;
        for tri in mesh.indices.chunks_exact(3) {
            let v = [
                mesh.verts[tri[0] as usize],
                mesh.verts[tri[1] as usize],
                mesh.verts[tri[2] as usize],
            ];
            let p = v.map(|x| Vec3::from(x.pos));
            let n = v.map(|x| Vec3::from(x.normal));
            let uv = v.map(|x| Vec2::from(x.uv));
            for i in 0..3 {
                let t = Vec3::new(v[i].tangent[0], v[i].tangent[1], v[i].tangent[2]);
                let w = v[i].tangent[3];
                assert!(t.is_finite(), "non-finite tangent on triangle {tri:?}");
                assert!((t.length() - 1.0).abs() < 1e-3, "tangent not unit: {t:?}");
                assert!(w == 1.0 || w == -1.0, "handedness must be ±1, got {w}");
                assert!(
                    n[i].dot(t).abs() < 2e-3,
                    "tangent {t:?} is not orthogonal to normal {:?}",
                    n[i]
                );
            }

            let e1 = p[1] - p[0];
            let e2 = p[2] - p[0];
            let d1 = uv[1] - uv[0];
            let d2 = uv[2] - uv[0];
            let det = d1.x * d2.y - d1.y * d2.x;
            if det.abs() < 1e-9 {
                continue;
            }
            let r = 1.0 / det;
            let t_raw = (e1 * d2.y - e2 * d1.y) * r;
            let b_raw = (e2 * d1.x - e1 * d2.x) * r;
            for i in 0..3 {
                let expected = (t_raw - n[i] * n[i].dot(t_raw)).normalize();
                let t = Vec3::new(v[i].tangent[0], v[i].tangent[1], v[i].tangent[2]);
                assert!(
                    expected.dot(t) > 0.99,
                    "tangent {t:?} does not follow dP/du {expected:?}"
                );
                let w_expected = if n[i].cross(expected).dot(b_raw) < 0.0 {
                    -1.0
                } else {
                    1.0
                };
                assert_eq!(v[i].tangent[3], w_expected, "bitangent handedness mismatch");
            }
            checked += 1;
        }
        checked
    }

    #[test]
    fn tangents_follow_uv_gradients_on_rotated_x_and_z_walls() {
        let mut checked = 0usize;
        for yaw_deg in [0.0_f32, 37.0, 90.0, 180.0, 271.0] {
            let mut mesh = MeshBuilder::default();
            push_box(
                &mut mesh,
                Vec3::new(3.0, 4.0, -7.0),
                Vec3::new(2.5, 3.0, 1.4),
                Quat::from_rotation_y(yaw_deg.to_radians()),
                UvMode::Tiled,
                FacadeMaterial::BrutalistBoardConcrete,
            );
            let cpu = mesh.into_mesh();
            checked += assert_tangent_frames_match_uv_gradients(&cpu);

            // The ±X and ±Z walls must not share one hard-coded world tangent.
            let wall_tangents: Vec<[f32; 4]> = cpu
                .verts
                .iter()
                .filter(|v| Vec3::from(v.normal).y.abs() < 0.7)
                .map(|v| v.tangent)
                .collect();
            assert!(!wall_tangents.is_empty());
            let first = wall_tangents[0];
            assert!(
                wall_tangents.iter().any(|t| {
                    (t[0] - first[0]).abs() > 0.1
                        || (t[1] - first[1]).abs() > 0.1
                        || (t[2] - first[2]).abs() > 0.1
                }),
                "every wall at yaw {yaw_deg} kept the same tangent"
            );
        }
        assert!(checked >= 5 * 12, "expected at least one tri per box wall");
    }

    #[test]
    fn degenerate_uvs_get_an_orthogonal_fallback_and_are_counted() {
        let mut mesh = MeshBuilder::default();
        let p = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ];
        // Every corner shares one atlas coordinate: the UV gradient is zero.
        let uv = [Vec2::splat(0.25); 4];
        mesh.quad(p, uv, [Vec3::Z; 4]);
        assert_eq!(mesh.degenerate_uv_faces, 1);
        let cpu = mesh.into_mesh();
        for v in &cpu.verts {
            assert!(
                v.tangent.iter().all(|c| c.is_finite()),
                "fallback emitted NaN"
            );
            let t = Vec3::new(v.tangent[0], v.tangent[1], v.tangent[2]);
            let n = Vec3::from(v.normal);
            assert!((t.length() - 1.0).abs() < 1e-3);
            assert!(n.dot(t).abs() < 2e-3);
            assert_eq!(v.tangent[3], 1.0);
        }
    }

    #[test]
    fn metre_uvs_stay_continuous_across_four_eight_and_sixteen_metre_faces() {
        let material = FacadeMaterial::SidewalkPavingBlocks;
        let repeat = material.metres_per_repeat_uv();
        for extent in [4.0_f32, 8.0, 16.0] {
            let mut mesh = MeshBuilder::default();
            push_box(
                &mut mesh,
                Vec3::ZERO,
                Vec3::new(extent * 0.5, 2.0, 0.5),
                Quat::IDENTITY,
                UvMode::Tiled,
                material,
            );
            let cpu = mesh.into_mesh();
            // The +Z face is the third quad (vertices 8..12): +X, -X, +Z, -Z,
            // +Y, -Y.
            let face: Vec<Vec2> = cpu.verts[8..12].iter().map(|v| Vec2::from(v.uv)).collect();
            let u_min = face.iter().map(|uv| uv.x).fold(f32::MAX, f32::min);
            let u_max = face.iter().map(|uv| uv.x).fold(f32::MIN, f32::max);
            let expected = extent / repeat.x;
            assert!(
                (u_max - u_min - expected).abs() < 1e-4,
                "{extent} m face spans {} tiles, expected {expected}",
                u_max - u_min
            );
            // No vertex may wrap: the span is the whole extent, not a fraction.
            assert!(u_min.abs() < 1e-4 || (u_min.abs() - expected * 0.5).abs() < 1e-4);
            for uv in &face {
                assert!(uv.x.is_finite() && uv.y.is_finite());
            }
        }
    }

    #[test]
    fn every_family_projects_its_own_measured_extent() {
        for material in FacadeMaterial::ALL {
            let extent = material.extent();
            let mut mesh = MeshBuilder::default();
            push_box(
                &mut mesh,
                Vec3::new(0.0, 1.8, 0.0),
                Vec3::new(9.0, 1.8, 0.5),
                Quat::IDENTITY,
                UvMode::Tiled,
                material,
            );
            let cpu = mesh.into_mesh();
            // Faces 0/1 are the ±X walls (2 m wide), 2/3 the ±Z walls (18 m).
            for (quad, width) in [(0usize, 1.0_f32), (1, 1.0), (2, 18.0), (3, 18.0)] {
                let face: Vec<Vec2> = cpu.verts[quad * 4..quad * 4 + 4]
                    .iter()
                    .map(|v| Vec2::from(v.uv))
                    .collect();
                let u_span = face.iter().map(|uv| uv.x).fold(f32::MIN, f32::max)
                    - face.iter().map(|uv| uv.x).fold(f32::MAX, f32::min);
                let v_span = face.iter().map(|uv| uv.y).fold(f32::MIN, f32::max)
                    - face.iter().map(|uv| uv.y).fold(f32::MAX, f32::min);
                assert!(
                    (u_span - width / extent.metres_u).abs() < 1e-3,
                    "{} side face spans {u_span} tiles along U, expected {}",
                    material.id(),
                    width / extent.metres_u
                );
                assert!(
                    (v_span - 3.6 / extent.metres_v).abs() < 1e-3,
                    "{} side face spans {v_span} tiles along V, expected {}",
                    material.id(),
                    3.6 / extent.metres_v
                );
            }
        }
    }

    #[test]
    fn wall_v_is_gravity_not_the_box_half_height() {
        // Two stacked blocks of the same family: their shared joint must agree on
        // V, or the courses step by the box height at every floor.
        let material = FacadeMaterial::WeatheredRedBrick;
        let repeat = material.metres_per_repeat_uv();
        let mut mesh = MeshBuilder::default();
        for base in [0.0_f32, 3.6] {
            push_box(
                &mut mesh,
                Vec3::new(0.0, base + 1.8, 0.0),
                Vec3::new(4.0, 1.8, 0.5),
                Quat::IDENTITY,
                UvMode::Tiled,
                material,
            );
        }
        let cpu = mesh.into_mesh();
        // +Z face of the lower box is verts 8..12, of the upper box 32..36.
        let lower_top = cpu.verts[10].uv[1];
        let upper_bottom = cpu.verts[33].uv[1];
        assert!(
            (lower_top - upper_bottom).abs() < 1e-4,
            "stacked walls disagree on V at the joint: {lower_top} vs {upper_bottom}"
        );
        assert!(
            (upper_bottom - lower_top - 0.0).abs() < 1e-4,
            "V at the joint must not step by the box height"
        );
        let world = 3.6 / repeat.y;
        assert!(
            (lower_top - world).abs() < 1e-4,
            "V at 3.6 m is {lower_top} tiles, expected {world}"
        );
    }

    #[test]
    fn storefront_boards_ignore_the_wall_grain() {
        // One artwork per face: whatever the family's repeat is, the sign spans
        // exactly one tile, so a shop bay never inherits concrete grain.
        for material in FacadeMaterial::ALL {
            for half in [Vec3::new(1.6, 0.45, 0.06), Vec3::new(0.4, 1.2, 0.06)] {
                let mut mesh = MeshBuilder::default();
                push_box(
                    &mut mesh,
                    Vec3::new(0.0, 3.2, 0.0),
                    half,
                    Quat::IDENTITY,
                    UvMode::Fitted,
                    material,
                );
                let cpu = mesh.into_mesh();
                for face_start in [0usize, 4, 8, 12, 16, 20] {
                    let face: Vec<Vec2> = cpu.verts[face_start..face_start + 4]
                        .iter()
                        .map(|v| Vec2::from(v.uv))
                        .collect();
                    let u_span = face.iter().map(|uv| uv.x).fold(f32::MIN, f32::max)
                        - face.iter().map(|uv| uv.x).fold(f32::MAX, f32::min);
                    let v_span = face.iter().map(|uv| uv.y).fold(f32::MIN, f32::max)
                        - face.iter().map(|uv| uv.y).fold(f32::MAX, f32::min);
                    assert!(
                        (u_span - 1.0).abs() < 1e-4 && (v_span - 1.0).abs() < 1e-4,
                        "{} board face spans {u_span} x {v_span}, expected one repeat",
                        material.id()
                    );
                }
            }
        }
    }

    #[test]
    fn shipping_extent_table_passes_its_own_qa() {
        assert_eq!(FACADE_EXTENTS.len(), FacadeMaterial::ALL.len());
        for (slot, material) in FacadeMaterial::ALL.iter().enumerate() {
            assert_eq!(
                FACADE_EXTENTS[slot].material, *material,
                "extent table order stopped matching FacadeMaterial::ALL"
            );
        }
        let failures = extent_qa_failures(&FACADE_EXTENTS, SHIPPING_USES);
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn one_3_6_m_tile_for_every_wall_is_caught_as_a_0_45_m_storey() {
        // The pre-v0.2.7 projection: every family at `metres / 3.6` on both axes.
        let broken: Vec<FacadeExtent> = FACADE_EXTENTS
            .iter()
            .map(|extent| FacadeExtent {
                metres_u: 3.6,
                metres_v: 3.6,
                ..*extent
            })
            .collect();
        let failures = extent_qa_failures(&broken, SHIPPING_USES);
        for needle in [
            "MAT-UV-001 curtain_glass_modern: V repeat 3.60 m over 8 storey band implies 0.450 m",
            "MAT-UV-001 office_concrete_grid: V repeat 3.60 m over 8 spandrel band (storey) implies 0.450 m",
            "MAT-UV-001 weathered_red_brick: V repeat 3.60 m over 16 brick course implies 0.225 m",
        ] {
            assert!(
                failures.iter().any(|f| f.contains(needle)),
                "missing failure {needle:?} in {failures:#?}"
            );
        }
        let named = failures
            .iter()
            .filter(|f| f.starts_with("MAT-UV-001"))
            .count();
        assert!(
            named >= 11,
            "a single 3.6 m tile must trip at least 11 family axes, got {named}"
        );
    }

    #[test]
    fn a_family_used_at_two_scales_cannot_share_one_repeat() {
        // The pre-v0.2.7 paving split: footway 4 x 2 m, 122 m plate 3.6 x 3.6 m.
        let mut uses = SHIPPING_USES.to_vec();
        for (material, role, u, v) in uses.iter_mut() {
            if *material == FacadeMaterial::SidewalkPavingBlocks {
                if *role == SurfaceRole::Walk {
                    *u = 4.0;
                    *v = 2.0;
                } else {
                    *u = 3.6;
                    *v = 3.6;
                }
            }
        }
        let failures = extent_qa_failures(&FACADE_EXTENTS, &uses);
        assert!(
            failures
                .iter()
                .any(|f| f.starts_with("MAT-UV-002 sidewalk_paving_blocks at plate")),
            "plate repeat must be caught: {failures:#?}"
        );
        assert!(
            failures
                .iter()
                .any(|f| f.starts_with("MAT-UV-002 sidewalk_paving_blocks at walk")),
            "walk repeat must be caught: {failures:#?}"
        );
    }

    #[test]
    fn hlod_elevation_islands_stay_inside_their_padded_cell() {
        for tile in 0..12u8 {
            let mut mesh = MeshBuilder::default();
            push_box(
                &mut mesh,
                Vec3::ZERO,
                Vec3::new(9.0, 30.0, 6.0),
                Quat::IDENTITY,
                UvMode::AtlasIsland(tile),
                FacadeMaterial::ALL[tile as usize],
            );
            let cpu = mesh.into_mesh();
            let (u0, v0, span) = atlas_tile(tile);
            let pad = span * ATLAS_ISLAND_PAD;
            let mut varied = false;
            for v in &cpu.verts {
                let uv = Vec2::from(v.uv);
                assert!(
                    uv.x >= u0 + pad - 1e-5
                        && uv.x <= u0 + span - pad + 1e-5
                        && uv.y >= v0 + pad - 1e-5
                        && uv.y <= v0 + span - pad + 1e-5,
                    "tile {tile} UV {uv:?} escaped its cell"
                );
                if (uv.x - (u0 + pad)).abs() > 1e-4 {
                    varied = true;
                }
            }
            assert!(varied, "tile {tile} collapsed to one UV");
        }
    }

    #[test]
    fn every_generated_face_winds_outward() {
        for archetype in Archetype::ALL {
            let lots = vec![lot(archetype, 64.0)];
            let mesh = build_chunk_mesh(0, 0, &lots, false);
            for batch in &mesh.high_batches {
                assert_eq!(
                    outward_winding_errors(&batch.mesh),
                    0,
                    "{} {} has faces wound against their normals",
                    archetype.id(),
                    batch.material.id()
                );
            }
            assert_eq!(
                outward_winding_errors(&mesh.hlod),
                0,
                "{} HLOD has faces wound against their normals",
                archetype.id()
            );
        }
    }

    #[test]
    fn generated_chunks_have_no_degenerate_uv_faces() {
        for archetype in Archetype::ALL {
            let lots = vec![lot(archetype, 64.0)];
            let mesh = build_chunk_mesh(0, 0, &lots, false);
            assert_eq!(
                mesh.degenerate_uv_faces,
                0,
                "{} emitted faces with no UV gradient",
                archetype.id()
            );
            let frames = mesh
                .high_batches
                .iter()
                .map(|batch| assert_tangent_frames_match_uv_gradients(&batch.mesh))
                .sum::<usize>();
            assert!(frames > 0, "{} produced no triangles", archetype.id());
        }
    }

    #[test]
    fn ten_archetypes_are_distinct_and_parse_round_trip() {
        assert_eq!(Archetype::ALL.len(), 10);
        let ids: std::collections::HashSet<_> = Archetype::ALL
            .iter()
            .map(|archetype| archetype.id())
            .collect();
        assert_eq!(ids.len(), 10);
        for archetype in Archetype::ALL {
            assert_eq!(Archetype::parse(archetype.id()), Some(archetype));
            assert!(!archetype.label().is_empty());
        }
        assert_eq!(FacadeMaterial::ALL.len(), 12);
        assert_eq!(
            FacadeMaterial::ALL
                .iter()
                .map(|material| material.id())
                .collect::<Vec<_>>()
                .len(),
            12
        );
    }

    #[test]
    fn every_archetype_emits_a_nontrivial_massing_and_a_budgeted_hlod() {
        for archetype in Archetype::ALL {
            let lots = vec![lot(archetype, 90.0)];
            let mesh = build_chunk_mesh(0, 0, &lots, false);
            assert!(
                !mesh.high_batches.is_empty(),
                "{} has no high batches",
                archetype.id()
            );
            assert!(
                mesh.high_tris() > 40,
                "{} massing is too thin",
                archetype.id()
            );
            assert!(
                (HLOD_MIN_TRIS..=HLOD_MAX_TRIS).contains(&mesh.hlod_tris()),
                "{} HLOD tris {} outside {HLOD_MIN_TRIS}..={HLOD_MAX_TRIS}",
                archetype.id(),
                mesh.hlod_tris()
            );
        }
    }

    #[test]
    fn hero_envelope_resolves_to_the_four_authored_chunks() {
        let hero: Vec<_> = (-2..=2)
            .flat_map(|cx| (-2..=2).map(move |cz| (cx, cz)))
            .filter(|(cx, cz)| is_hero_chunk(*cx, *cz))
            .collect();
        assert_eq!(hero, vec![(-1, -1), (-1, 0), (0, -1), (0, 0)]);
    }

    fn content_lot(kind: ContentKind) -> ContentLotSpec {
        ContentLotSpec {
            id: 100,
            kind,
            center: Vec2::new(64.0, 64.0),
            size: Vec2::new(18.0, 12.0),
            yaw_rad: 0.0,
            rich: true,
        }
    }

    #[test]
    fn eight_content_kinds_are_tagged_non_building_with_atlas_tiles() {
        assert_eq!(ContentKind::ALL.len(), 8);
        let ids: std::collections::HashSet<_> =
            ContentKind::ALL.iter().map(|kind| kind.id()).collect();
        assert_eq!(ids.len(), 8, "content kind ids must be unique");
        for kind in ContentKind::ALL {
            assert_eq!(ContentKind::parse(kind.id()), Some(kind));
            assert!(
                !kind.is_building(),
                "{} must not count as a building",
                kind.id()
            );
            assert_eq!(kind.kind_tag(), "facility");
            assert!(!kind.label().is_empty());
            assert!(
                (kind.atlas_tile() as usize) < 16,
                "{} has no atlas cell",
                kind.id()
            );
            assert_eq!(kind.atlas_tile(), kind.primary_material().atlas_tile());
            assert!(kind.height_m() > 0.0);
        }
    }

    #[test]
    fn content_lots_render_at_street_scale_and_stay_inside_the_hlod_budget() {
        for kind in ContentKind::ALL {
            let content = [content_lot(kind)];
            let mesh = build_chunk_mesh_with_content(0, 0, &[], &content, false);
            assert!(
                !mesh.high_batches.is_empty(),
                "{} emits no street geometry",
                kind.id()
            );
            assert!(mesh.high_tris() > 20, "{} massing is too thin", kind.id());
            assert!(
                (HLOD_MIN_TRIS..=HLOD_MAX_TRIS).contains(&mesh.hlod_tris()),
                "{} HLOD tris {} outside {HLOD_MIN_TRIS}..={HLOD_MAX_TRIS}",
                kind.id(),
                mesh.hlod_tris()
            );
            // Content never contributes a solid full-height envelope block.
            let tallest = mesh
                .high_batches
                .iter()
                .flat_map(|batch| batch.mesh.verts.iter())
                .map(|vertex| vertex.pos[1])
                .fold(0.0_f32, f32::max);
            assert!(
                tallest <= kind.height_m() + 3.0,
                "{} reaches {tallest} m",
                kind.id()
            );
        }
    }

    // --- W6 storefront signage -------------------------------------------

    use crate::city_chunks::frontage::{SignLevel, SignRole};
    use std::collections::BTreeSet;

    /// Three contiguous tenancy lots on one street line (same `size.y`, so all
    /// three faces sit on `z = 72` and their bays genuinely neighbour each other).
    fn tenancy_lots() -> Vec<LotSpec> {
        vec![
            LotSpec {
                id: 11,
                archetype: Archetype::NeonCyberArcade,
                center: Vec2::new(30.0, 64.0),
                size: Vec2::new(22.0, 16.0),
                yaw_rad: 0.0,
                floors: 8,
                height_m: 26.0,
            },
            LotSpec {
                id: 12,
                archetype: Archetype::AlleyShophouse,
                center: Vec2::new(52.0, 64.0),
                size: Vec2::new(22.0, 16.0),
                yaw_rad: 0.0,
                floors: 6,
                height_m: 18.0,
            },
            LotSpec {
                id: 13,
                archetype: Archetype::NeonCyberArcade,
                center: Vec2::new(74.0, 64.0),
                size: Vec2::new(22.0, 16.0),
                yaw_rad: 0.0,
                floors: 8,
                height_m: 26.0,
            },
        ]
    }

    #[test]
    fn storefront_signs_have_one_owner_per_socket_and_no_coincident_boards() {
        let lots = tenancy_lots();
        for owner in [SignOwner::Archetype, SignOwner::FrontageKit] {
            let signed = lot_storefront_signs(&lots, owner);
            assert_eq!(signed.len(), lots.len());
            let mut ids: Vec<String> = Vec::new();
            let mut centers: Vec<Vec3> = Vec::new();
            for (_, frontage, signs) in &signed {
                assert_eq!(signs.owner, owner);
                for bay in &frontage.bays {
                    assert_eq!(
                        signs
                            .assignments
                            .iter()
                            .filter(|a| {
                                a.role == SignRole::TenantPrimary && a.socket.bay == bay.index
                            })
                            .count(),
                        1,
                        "bay {} does not own exactly one primary board",
                        bay.index
                    );
                }
                ids.extend(signs.owner_ids());
                centers.extend(signs.boards(&frontage.frame).iter().map(|b| b.center));
            }
            let unique: BTreeSet<&String> = ids.iter().collect();
            assert_eq!(unique.len(), ids.len(), "two boards claim one socket");
            for (index, a) in centers.iter().enumerate() {
                for b in centers.iter().skip(index + 1) {
                    assert!(
                        (*a - *b).length() > 0.2,
                        "two signs share one transform at {a:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn adjacent_bays_and_lots_do_not_repeat_sign_artwork() {
        let lots = tenancy_lots();
        let signed = lot_storefront_signs(&lots, SignOwner::Archetype);
        // (frontage id, bay) -> artwork, so neighbours are compared by tenancy
        // and not by a distance that depends on bay widths.
        let mut primaries: HashMap<(String, usize), u8> = HashMap::new();
        let mut secondaries: Vec<(String, usize, u8)> = Vec::new();
        for (_, frontage, signs) in &signed {
            for assignment in &signs.assignments {
                let key = (frontage.frontage_id.clone(), assignment.socket.bay);
                match assignment.role {
                    SignRole::TenantPrimary => {
                        primaries.insert(key, assignment.art_id());
                    }
                    SignRole::TenantSecondary => {
                        secondaries.push((key.0, key.1, assignment.art_id()))
                    }
                    SignRole::RequiredLabel => {}
                }
            }
        }
        assert!(primaries.len() > 15, "only {} bays", primaries.len());
        // Adjacent bays inside one face, and across the lot boundary.
        for (_, frontage, _) in &signed {
            for bay in 0..frontage.bays.len().saturating_sub(1) {
                let left = primaries[&(frontage.frontage_id.clone(), bay)];
                let right = primaries[&(frontage.frontage_id.clone(), bay + 1)];
                assert_ne!(
                    left,
                    right,
                    "{} bays {bay}/{} share atlas tile {left}",
                    frontage.frontage_id,
                    bay + 1
                );
            }
        }
        for pair in signed.windows(2) {
            let left_face = &pair[0].1;
            let right_face = &pair[1].1;
            let left = primaries[&(left_face.frontage_id.clone(), left_face.bays.len() - 1)];
            let right = primaries[&(right_face.frontage_id.clone(), 0)];
            assert_ne!(
                left, right,
                "the last bay of {} and the first of {} share atlas tile {left}",
                left_face.frontage_id, right_face.frontage_id
            );
        }
        // An upper board clears both adjacent tenancies (its own shop may repeat
        // its own fascia art on the second board).
        assert!(!secondaries.is_empty());
        for (frontage_id, bay, art) in secondaries {
            for neighbour in [bay.checked_sub(1), Some(bay + 1)].into_iter().flatten() {
                if let Some(other) = primaries.get(&(frontage_id.clone(), neighbour)) {
                    assert_ne!(
                        *other, art,
                        "{frontage_id} bay {bay} upper board repeats neighbour artwork {art}"
                    );
                }
            }
        }
    }

    #[test]
    fn hlod_keeps_the_same_sign_transform_as_lod0() {
        let lots = tenancy_lots();
        let signed = lot_storefront_signs(&lots, SignOwner::Archetype);
        let mesh = build_chunk_mesh_owned(0, 0, &lots, &[], false, SignOwner::Archetype);
        let chunk_origin = Vec3::ZERO;
        for (_, frontage, signs) in &signed {
            let fin = signs.hlod_board(&frontage.frame).expect("centre primary");
            // The far-field fin is an LOD0 board at its own transform, not an
            // extra board at a different offset.
            assert!(
                signs
                    .boards(&frontage.frame)
                    .iter()
                    .any(|board| (board.center - fin.center).length() < 1e-4
                        && (board.half - fin.half).length() < 1e-4),
                "{} HLOD fin is not an LOD0 board",
                frontage.frontage_id
            );
            // ...and it is the board the HLOD mesh actually carries.
            let local = fin.center - chunk_origin;
            for corner in [
                Vec3::new(1.0, 1.0, 1.0),
                Vec3::new(1.0, 1.0, -1.0),
                Vec3::new(1.0, -1.0, 1.0),
                Vec3::new(1.0, -1.0, -1.0),
                Vec3::new(-1.0, 1.0, 1.0),
                Vec3::new(-1.0, 1.0, -1.0),
                Vec3::new(-1.0, -1.0, 1.0),
                Vec3::new(-1.0, -1.0, -1.0),
            ] {
                let expected = local + fin.yaw * (fin.half * corner);
                assert!(
                    mesh.hlod
                        .verts
                        .iter()
                        .any(|v| (Vec3::from(v.pos) - expected).length() < 1e-3),
                    "{} HLOD does not carry its own sign corner {expected:?}",
                    frontage.frontage_id
                );
            }
        }
    }

    #[test]
    fn frontage_kit_ownership_suppresses_only_the_shop_face_boards() {
        let lots = tenancy_lots();
        let archetype = build_chunk_mesh_owned(0, 0, &lots, &[], false, SignOwner::Archetype);
        let kit_owned = build_chunk_mesh_owned(0, 0, &lots, &[], false, SignOwner::FrontageKit);
        let boards: usize = lot_storefront_signs(&lots, SignOwner::Archetype)
            .iter()
            .map(|(_, _, signs)| signs.assignments.len())
            .sum();
        assert!(boards > 0);
        assert_eq!(
            archetype.high_tris(),
            kit_owned.high_tris() + 12 * boards,
            "kit ownership must remove exactly the archetype storefront boards"
        );
        // Each tenancy lot keeps one far-field fin while it owns its face, and
        // none once the kit owns it.  The HLOD is padded to its triangle floor, so
        // the fin is checked by transform instead of by a triangle count.
        for (_, frontage, signs) in lot_storefront_signs(&lots, SignOwner::Archetype) {
            let fin = signs.hlod_board(&frontage.frame).expect("centre primary");
            let corner = fin.center + fin.yaw * fin.half;
            let present = |mesh: &ChunkMesh| {
                mesh.hlod
                    .verts
                    .iter()
                    .any(|v| (Vec3::from(v.pos) - corner).length() < 1e-3)
            };
            assert!(
                present(&archetype),
                "{} lost its HLOD sign",
                frontage.frontage_id
            );
            assert!(
                !present(&kit_owned),
                "{} kept an archetype HLOD sign on a kit-owned face",
                frontage.frontage_id
            );
        }
    }

    #[test]
    fn non_tenancy_archetypes_are_untouched_by_sign_ownership() {
        let lots = vec![
            lot(Archetype::BrutalistFinancialTower, 64.0),
            lot(Archetype::MidRiseResidential, 48.0),
            lot(Archetype::WaterfrontWarehouse, 30.0),
        ];
        assert!(lot_storefront_signs(&lots, SignOwner::Archetype).is_empty());
        let archetype = build_chunk_mesh_owned(0, 0, &lots, &[], false, SignOwner::Archetype);
        let kit_owned = build_chunk_mesh_owned(0, 0, &lots, &[], false, SignOwner::FrontageKit);
        assert_eq!(archetype.high_tris(), kit_owned.high_tris());
        assert_eq!(archetype.hlod_tris(), kit_owned.hlod_tris());
    }

    #[test]
    fn content_venue_labels_are_not_affected_by_sign_ownership() {
        let content = [
            content_lot(ContentKind::TramStop),
            content_lot(ContentKind::Clinic),
        ];
        let archetype = build_chunk_mesh_with_content(0, 0, &[], &content, false);
        let kit_owned = build_chunk_mesh_owned(0, 0, &[], &content, false, SignOwner::FrontageKit);
        assert!(archetype.high_tris() > 20);
        assert_eq!(archetype.high_tris(), kit_owned.high_tris());
        assert_eq!(archetype.hlod_tris(), kit_owned.hlod_tris());
    }

    #[test]
    fn generated_storefronts_still_carry_multi_level_signage() {
        let lots = tenancy_lots();
        let signed = lot_storefront_signs(&lots, SignOwner::Archetype);
        let mut multi_level = 0usize;
        for (_, _, signs) in &signed {
            let bays: BTreeSet<usize> = signs
                .assignments
                .iter()
                .filter(|a| a.role == SignRole::TenantSecondary)
                .map(|a| a.socket.bay)
                .collect();
            for bay in bays {
                let primary = signs.primary_for_bay(bay).expect("primary board");
                let secondary = signs
                    .assignments
                    .iter()
                    .find(|a| a.socket.bay == bay && a.role == SignRole::TenantSecondary)
                    .expect("upper board");
                assert_ne!(primary.socket.level, secondary.socket.level);
                assert_eq!(secondary.socket.level, SignLevel::UpperStorey);
                assert!(
                    secondary.height_m - primary.height_m >= 1.0,
                    "bay {bay} upper board is not on a separate storey"
                );
                multi_level += 1;
            }
        }
        assert!(multi_level > 0, "no generated shop kept an upper board");
    }

    #[test]
    fn storefront_sign_ledger_is_stable_across_reload_and_lot_order() {
        let lots = tenancy_lots();
        let first = lot_storefront_signs(&lots, SignOwner::Archetype);
        let mut reversed = lots.clone();
        reversed.reverse();
        let second = lot_storefront_signs(&reversed, SignOwner::Archetype);
        assert_eq!(first.len(), second.len());
        for ((id_a, face_a, signs_a), (id_b, face_b, signs_b)) in first.iter().zip(second.iter()) {
            assert_eq!(id_a, id_b);
            assert_eq!(face_a.frontage_id, face_b.frontage_id);
            assert_eq!(signs_a, signs_b, "lot {id_a} changed with lot order");
        }
        // Painting twice from the same seed is byte-identical.
        let again = build_chunk_mesh_owned(0, 0, &lots, &[], false, SignOwner::Archetype);
        let repeat = build_chunk_mesh_owned(0, 0, &lots, &[], false, SignOwner::Archetype);
        assert_eq!(again.high_tris(), repeat.high_tris());
        assert_eq!(again.hlod_tris(), repeat.hlod_tris());
    }

    /// Art-review hook: when `GTCSA_ART_OBJ_DIR` is set, writes the three-lot
    /// storefront strip and its sign ledger so a CPU dry-clay capture can be
    /// annotated with shop and atlas ids.  A normal test run is a no-op.
    #[test]
    fn dump_storefront_strip_obj_for_art_review() {
        let Ok(dir) = std::env::var("GTCSA_ART_OBJ_DIR") else {
            return;
        };
        let lots = tenancy_lots();
        let mesh = build_chunk_mesh_owned(0, 0, &lots, &[], false, SignOwner::Archetype);
        let mut obj = String::from("# GTCSA W6 storefront strip, chunk-local metres\n");
        let mut base = 1usize;
        for batch in &mesh.high_batches {
            obj.push_str(&format!("o {}\n", batch.material.id()));
            for vertex in &batch.mesh.verts {
                obj.push_str(&format!(
                    "v {} {} {}\n",
                    vertex.pos[0], vertex.pos[1], vertex.pos[2]
                ));
            }
            for tri in batch.mesh.indices.chunks_exact(3) {
                obj.push_str(&format!(
                    "f {} {} {}\n",
                    base + tri[0] as usize,
                    base + tri[1] as usize,
                    base + tri[2] as usize
                ));
            }
            base += batch.mesh.verts.len();
        }
        // Each board as its own group named after its lot, bay and atlas tile, so
        // a capture can colour and label the artwork identity of every shop.
        let signed = lot_storefront_signs(&lots, SignOwner::Archetype);
        for (lot_id, frontage, signs) in &signed {
            for assignment in &signs.assignments {
                let board = assignment.board(&frontage.frame);
                let mut builder = MeshBuilder::default();
                push_box(
                    &mut builder,
                    board.center,
                    board.half,
                    board.yaw,
                    UvMode::Fitted,
                    board.material,
                );
                let cpu = builder.into_mesh();
                obj.push_str(&format!(
                    "o sign_lot{lot_id}_bay{}_art{}\n",
                    assignment.socket.bay,
                    assignment.art_id()
                ));
                for vertex in &cpu.verts {
                    obj.push_str(&format!(
                        "v {} {} {}\n",
                        vertex.pos[0], vertex.pos[1], vertex.pos[2]
                    ));
                }
                for tri in cpu.indices.chunks_exact(3) {
                    obj.push_str(&format!(
                        "f {} {} {}\n",
                        base + tri[0] as usize,
                        base + tri[1] as usize,
                        base + tri[2] as usize
                    ));
                }
                base += cpu.verts.len();
            }
        }
        let dir = std::path::Path::new(&dir);
        std::fs::write(dir.join("storefront_strip_lod0.obj"), obj).expect("write strip OBJ");

        let mut csv = String::from(
            "lot_id,frontage_id,bay,level,slot,role,tenant_id,art_id,along_m,height_m,out_m,world_x,world_y,world_z\n",
        );
        for (lot_id, frontage, signs) in &signed {
            for assignment in &signs.assignments {
                let center = assignment.center(&frontage.frame);
                csv.push_str(&format!(
                    "{lot_id},{},{},{},{},{},{},{},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2}\n",
                    frontage.frontage_id,
                    assignment.socket.bay,
                    assignment.socket.level.id(),
                    assignment.socket.slot,
                    assignment.role.id(),
                    assignment.tenant_id,
                    assignment.art_id(),
                    assignment.along_m,
                    assignment.height_m,
                    assignment.out_m,
                    center.x,
                    center.y,
                    center.z
                ));
            }
        }
        std::fs::write(dir.join("storefront_strip_signs.csv"), csv).expect("write strip ledger");
    }

    /// Coverage of an upward-facing triangle at `(x, z)`, ignoring height.
    fn upward_tri_covers(mesh: &CpuMesh, x: f32, z: f32, y_min: f32, y_max: f32) -> bool {
        mesh.indices.chunks_exact(3).any(|tri| {
            let v = [
                mesh.verts[tri[0] as usize],
                mesh.verts[tri[1] as usize],
                mesh.verts[tri[2] as usize],
            ];
            let p = v.map(|vert| Vec3::from(vert.pos));
            let cross = (p[1] - p[0]).cross(p[2] - p[0]);
            if cross.y <= 1e-6 || p[0].y < y_min || p[0].y > y_max {
                return false;
            }
            let a = Vec2::new(p[0].x, p[0].z);
            let b = Vec2::new(p[1].x, p[1].z);
            let c = Vec2::new(p[2].x, p[2].z);
            let v0 = c - a;
            let v1 = b - a;
            let v2 = Vec2::new(x, z) - a;
            let den = v0.x * v1.y - v1.x * v0.y;
            if den.abs() < 1e-9 {
                return false;
            }
            let u = (v2.x * v1.y - v1.x * v2.y) / den;
            let t = (v0.x * v2.y - v2.x * v0.y) / den;
            u >= -0.02 && t >= -0.02 && u + t <= 1.02
        })
    }

    /// C2 ownership/depth proof: the far plate and the parcel apron used to sit
    /// above the slice's carriageway (0.24 m and 0.14 m against a 0.101 m lane).
    /// After the fix neither can cover a released lane of the slice.
    #[test]
    fn slice_far_ground_and_apron_no_longer_occlude_the_street() {
        use crate::city_chunks::street_net;
        // The generated lot that straddles the collector's west reach.
        let straddling = LotSpec {
            id: 7,
            archetype: Archetype::NeonCyberArcade,
            center: Vec2::new(606.0, 146.0),
            size: Vec2::new(19.4, 17.4),
            yaw_rad: 0.0,
            floors: 5,
            height_m: 20.4,
        };
        // Chunk meshes are chunk-local: world (606, 148) is local (94, 20) in
        // chunk (4,1), whose origin is (512, 128).
        let (lane_x, lane_z) = (94.0, 20.0);

        // BEFORE — the legacy far plate.
        let mut before_hlod = MeshBuilder::default();
        paint_hlod_plate(false, &mut before_hlod);
        let before_hlod = before_hlod.into_cpu();
        assert!(
            upward_tri_covers(&before_hlod, lane_x, lane_z, 0.2, 0.3),
            "baseline: the 0.24 m context plate must cover the lane"
        );

        // BEFORE — the legacy 1.1 m parcel apron.
        let mut before_apron = MeshBuilder::default();
        push_box(
            &mut before_apron,
            Vec3::new(lane_x, 0.07, lane_z - 2.0),
            Vec3::new(19.4 * 0.5 + 1.1, 0.07, 17.4 * 0.5 + 1.1),
            Quat::IDENTITY,
            UvMode::Tiled,
            FacadeMaterial::SidewalkPavingBlocks,
        );
        let before_apron = before_apron.into_cpu();
        assert!(
            upward_tri_covers(&before_apron, lane_x, lane_z, 0.13, 0.16),
            "baseline: the 0.14 m apron must cover the lane"
        );

        // AFTER — the compiled chunk for the slice chunk (4,1).
        let after = build_chunk_mesh(4, 1, &[straddling.clone()], false);
        assert!(
            !upward_tri_covers(&after.hlod, lane_x, lane_z, 0.2, 0.3),
            "the generic HLOD plate still covers the slice lane"
        );
        let apron_still = after
            .high_batches
            .iter()
            .any(|batch| upward_tri_covers(&batch.mesh, lane_x, lane_z, 0.13, 0.16));
        assert!(
            !apron_still,
            "a parcel apron still covers the slice carriageway"
        );
        // The apron decision is the reason: the street owns this ground.
        assert!(street_net::v027_slice().apron_is_clipped(
            Vec2::new(606.0, 146.0),
            Vec2::new(19.4 * 0.5 + 1.1, 17.4 * 0.5 + 1.1),
            0.0
        ));
        // Far ground is derived from the owned surfaces, one quad per surface.
        let ground = street_net::v027_slice()
            .hlod_ground(4, 1)
            .expect("slice chunk far ground");
        assert!(!ground.is_empty());
        assert!(ground.iter().all(|quad| quad.kind.is_street()));
        assert!(
            ground
                .iter()
                .any(|quad| quad.surface_id.ends_with("carriageway_r5_west"))
        );
        // ... and no chunk outside the slice changed its far ground.
        assert!(street_net::v027_slice().hlod_ground(6, 1).is_none());
    }

    /// Every ground family maps onto a shipped Wave-0 set directory carrying
    /// all six maps, and the tile scale matches the bake manifest.
    #[test]
    fn ground_families_resolve_to_baked_sets_and_tile_scales() {
        let manifest: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../tools/fixtures/ground_textures.json"
        ))
        .expect("ground manifest parses");
        let entries = manifest["sets"].as_array().expect("sets array");
        assert_eq!(GROUND_FAMILIES.len(), entries.len());
        for family in GROUND_FAMILIES {
            let set = ground_family_set(family).expect("family carries the ground prefix");
            assert!(
                family.starts_with(GROUND_FAMILY_PREFIX),
                "{family} is not a ground family"
            );
            let dir = prop_texture_dir(family);
            assert_eq!(dir, format!("{GROUND_TEXTURES_ROOT}/{set}"));
            assert!(
                engine_render::material::is_ground_material_dir(std::path::Path::new(&dir)),
                "{dir} does not trigger the ground material stack"
            );
            // The resolved prop path (legacy root + family) must exist on disk.
            let resolved = crate::runtime_paths::asset_path(format!(
                "assets/maps/chongqing_cbd/textures/{family}"
            ));
            for map in [
                "albedo.jpg",
                "normal.jpg",
                "rough.jpg",
                "macro.png",
                "seams.png",
                "height.png",
            ] {
                assert!(
                    resolved.join(map).is_file(),
                    "{set} is missing {map} at {}",
                    resolved.display()
                );
            }
            let entry = entries
                .iter()
                .find(|e| e["name"].as_str() == Some(set))
                .unwrap_or_else(|| panic!("manifest has no set {set}"));
            let manifest_tile = entry["tile_metres"].as_f64().expect("tile_metres") as f32;
            let mapped = ground_family_tile_metres(family);
            assert!(
                (mapped - manifest_tile).abs() < 1e-6,
                "{set}: mapped tile {mapped} vs manifest {manifest_tile}"
            );
            // Realistic paver/slab module: one tile spans 0.6..2.4 m.
            assert!(
                (0.6..=2.4).contains(&mapped),
                "{set} tile {mapped} m is outside the authored range"
            );
        }
        // Legacy families keep the slice texture directory and neutral tile.
        assert_eq!(ground_family_set("cq_monument_granite"), None);
        assert_eq!(
            prop_texture_dir("cq_monument_granite"),
            "assets/maps/chongqing_cbd/textures/cq_monument_granite"
        );
    }
}
