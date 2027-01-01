//! F — facade variation for the v0.2.12 Chongqing gold route.
//!
//! The slice already carries eleven CC0 facade families
//! ([`geography_cq::FACADE_FAMILIES`]), each a whole building type.  This module
//! is the missing middle: a deterministic *recipe* per parcel that turns a
//! palette into built form, composed at three scales.
//!
//! # What this module owns
//!
//! * [`gold_route_inventory`] — the bound material, roughness, normal, UV repeat
//!   and per-draw tint of every family a player actually sees on the gold route,
//!   plus the pinned landmark sets and the monument sightline.
//! * [`VARIANT_ASSETS`] — forty-two exclusively named `cq_fv_*` materials.  One
//!   *skin* per recipe finish repaints the wall; the rest are the accents §6
//!   asks for (plinth, fins, entrance, mechanical band, cap, parapet, awning,
//!   deep reveal).  Each maps to an *explicit* demolition policy or is
//!   registered as dressing; there is no catch-all that can swallow a new
//!   material into a concrete default.
//! * [`choose_recipe`] — district × use × height band decides the allowed
//!   recipes; a stable lot hash only breaks ties inside the allowance.  Pinned
//!   landmarks and the monument sightline never take a variant.
//! * [`BlockPalette`], [`BuildingRhythm`], [`BayVariation`] — the three scales:
//!   block-era palette, per-building structural rhythm, restrained per-bay
//!   variation (±3.5 % value on alternating bays, no hue rotation).
//! * [`build_variants`] — pure geometry + draw records for the integration call.
//!   It does **not** mutate the chunk plans: the massing shell, the HLOD mesh and
//!   the family batches stay byte-identical, so nothing can pop at the LOD
//!   switch.
//!
//! # How a skin sits on the massing
//!
//! The shipped massing is unchanged.  A recipe's skin is a closed rounded wall
//! 0.26 m outside it, so it covers the family material (and the shipped 4.2 m
//! podium band, which already stands 0.20 m proud) instead of z-fighting with
//! it.  Collars, fins and awnings then stand 0.02-0.30 m outside the skin.  A
//! carved hole therefore shows the skin's own back face, exactly like the
//! existing `thin_shell` facade model, and the base batch keeps its policy.
//!
//! # What this module does not own
//!
//! `main.rs`, `city_chunks/mod.rs` and `geography_cq.rs` are owner C's write set
//! in the v0.2.12 swarm.  This file therefore compiles as an unregistered module
//! and hands back two calls:
//!
//! ```ignore
//! // once, after the eleven CQ facade materials + road + paving are registered
//! let variants = city_chunks::cq_facade_variants::register_variant_materials(&mut renderer);
//! // once per map build, after `city_chunk_plans()`; append each chunk's draws
//! let (chunks, report) = city_chunks::cq_facade_variants::build_variants(&plans, &variants);
//! ```
//!
//! [`build_variants`] returns one [`VariantChunk`] per planned chunk.  Each
//! [`VariantBatch`] carries its own `material_id`, `tint`, mesh and optional
//! demolition policy, so the host uploads it through the same
//! `add_mesh_with_lods` ladder as the family batches (LOD1 simplified, HLOD
//! empty, same `d1`/`d2`) and appends it to the chunk's draw list.  Registering
//! the call changes no default output until the host calls it.
//!
//! # Greyscale contract
//!
//! Adjacent buildings must read apart in a black-and-white print, not only in
//! hue.  [`facade_luminance`] turns a plan into a coverage-weighted luminance
//! (the skin dominates it, as it dominates the wall), and [`greyscale_gap`] is
//! the published metric the capture gate uses.  No global saturation, exposure
//! or grade is touched anywhere in this module.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use glam::{Vec2, Vec3};

use engine_render::mesh::{CpuMesh, Vertex};
use engine_render::{LOW_MIP_SIZE, PbrMaterial, Renderer};

use crate::city_chunks::cbd_demolition::{self, CbdDemolition};
use crate::city_chunks::geography_cq;
use crate::city_chunks::massing_proto;
use crate::city_chunks::{CityChunkPlan, LotRow};

/// Runtime root every exclusive `cq_fv_*` family lives under.
pub const VARIANT_TEXTURE_ROOT: &str = "assets/maps/chongqing_cbd/textures";

/// Bake manifest for the exclusive families (`tools/cq_fv_bake.py`).
///
/// Embedded so a build can prove which CC0 sources and digests produced the
/// shipped `cq_fv_*` directories without reading the repository layout.
pub const VARIANT_MANIFEST: &str =
    include_str!("../../../../assets/maps/chongqing_cbd/textures/facade_variants_manifest.json");

/// How far a recipe skin stands outside the massing shell, metres.
///
/// The shipped podium band already stands 0.20 m proud of the shaft, so a
/// thinner skin would be buried in the ground floor.  0.26 m clears it and stays
/// well inside the "does not change the silhouette" budget at HLOD distance.
pub const SKIN_PROUD_M: f32 = 0.32;

/// Deepest projection any variant geometry makes past the footprint, metres.
///
/// A skin stands 0.26 m out and the deepest awning projects 0.95 m from it.  At
/// the 260 m HLOD switch that is a small fraction of a pixel, so the far mesh
/// keeps the shipped massing unchanged and nothing pops.
pub const MAX_ACCENT_PROUD_M: f32 = SKIN_PROUD_M + 0.95 + 0.06;

/// Value step applied to alternating bays, as a multiplier on the skin and
/// accent tint.  A *value* step only: no hue or saturation move.
pub const BAY_VALUE_STEP: f32 = 0.035;

/// Radius within which two composed buildings must not share a skin finish.
pub const NEIGHBOUR_SEPARATION_M: f32 = 60.0;

// ---------------------------------------------------------------------------
// District, use, band, hash
// ---------------------------------------------------------------------------

/// The three districts the gold route crosses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum District {
    /// 解放碑 ridge retail core.
    Jiefangbei,
    /// Hongyadong cliff stack (hillside blocks).
    Hongyadong,
    /// Jialing riverside at river level.
    JialingRiverside,
}

impl District {
    pub const ALL: [Self; 3] = [Self::Jiefangbei, Self::Hongyadong, Self::JialingRiverside];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Jiefangbei => "jiefangbei",
            Self::Hongyadong => "hongyadong",
            Self::JialingRiverside => "jialing_riverside",
        }
    }

    /// Slice district of a parcel centre.
    pub fn of(row: &LotRow) -> Self {
        match geography_cq::district_of(row.center[0], row.center[1]).wire_id() {
            "hongyadong" => Self::Hongyadong,
            "jialing_riverside" => Self::JialingRiverside,
            // A walled-city or unknown id stays on the ridge palette rather
            // than inventing a district the slice does not have.
            _ => Self::Jiefangbei,
        }
    }
}

/// What a parcel is used for, inferred from the committed massing.
///
/// This is authored inference, not an OSM tag: the slice's lot document carries
/// real names (`大厦`, `广场`, `艺术中心`, `酒店`) and archetypes but no `building`
/// tag, so the rules below are written down instead of guessed per parcel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LotUse {
    Retail,
    Office,
    MixedUse,
    Civic,
}

/// Height band a parcel falls into, metres above its grade.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HeightBand {
    /// Shop-podium scale, `< 24 m`.
    Podium,
    /// Older mixed-use / mid-rise, `24..90 m`.
    MidRise,
    /// CBD tower, `90..240 m`.
    Tower,
    /// Supertall, `>= 240 m`.
    Supertall,
}

impl HeightBand {
    pub fn of(height_m: f32) -> Self {
        if height_m >= 240.0 {
            Self::Supertall
        } else if height_m >= 90.0 {
            Self::Tower
        } else if height_m >= 24.0 {
            Self::MidRise
        } else {
            Self::Podium
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::Podium => "podium",
            Self::MidRise => "mid_rise",
            Self::Tower => "tower",
            Self::Supertall => "supertall",
        }
    }
}

/// Stable per-parcel hash used only to break ties inside an allowed recipe set.
///
/// Independent of `geography_cq`'s private lot hash on purpose: a recipe must
/// reproduce across a regenerated document, and this is a pure function of the
/// parcel identity that ships with the document.
pub fn stable_lot_hash(row: &LotRow) -> u32 {
    let mut x = row
        .osm_id
        .unwrap_or(u64::from(row.id))
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (u64::from(row.id) << 32)
        ^ (row.center[0].to_bits() as u64).rotate_left(17)
        ^ (row.center[1].to_bits() as u64).rotate_left(41);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    (x >> 32) as u32
}

/// Everything recipe selection is allowed to read.
#[derive(Clone, Copy, Debug)]
pub struct LotFacts {
    pub district: District,
    pub use_: LotUse,
    pub band: HeightBand,
    pub height_m: f32,
    pub hash: u32,
    /// `Some(site)` when the parcel is a pinned landmark or inside the monument
    /// sightline; a pinned parcel never takes a variant.
    pub pin: Option<&'static str>,
}

/// Classifies one parcel's use from its committed name and archetype.
pub fn lot_use(row: &LotRow) -> LotUse {
    let name = row.name.as_str();
    let archetype = row.archetype.as_str();
    // Civic first: 艺术中心 / 旧址 / 馆 are civic even at mall height, and
    // mis-reading one as retail would put awnings on a museum.
    if name.contains("艺")
        || name.contains("术")
        || name.contains("旧址")
        || name.contains("馆")
        || name.contains("剧")
        || archetype.contains("civic")
        || archetype.contains("institutional")
    {
        return LotUse::Civic;
    }
    if name.contains("广场")
        || name.contains("购物")
        || name.contains("商场")
        || name.contains("百货")
        || name.contains("文化")
        || archetype.contains("arcade")
        || archetype.contains("shophouse")
    {
        return LotUse::Retail;
    }
    if name.contains("酒店")
        || name.contains("大厦")
        || name.contains("中心")
        || name.contains("公寓")
        || archetype.contains("curtain")
    {
        return LotUse::Office;
    }
    match HeightBand::of(geography_cq::lot_height(row)) {
        HeightBand::Podium => LotUse::Retail,
        HeightBand::MidRise => LotUse::MixedUse,
        HeightBand::Tower | HeightBand::Supertall => LotUse::Office,
    }
}

/// Facts for one parcel, including the pin lookup.
pub fn lot_facts(row: &LotRow) -> LotFacts {
    LotFacts {
        district: District::of(row),
        use_: lot_use(row),
        band: HeightBand::of(geography_cq::lot_height(row)),
        height_m: geography_cq::lot_height(row),
        hash: stable_lot_hash(row),
        pin: pin_of(row),
    }
}

// ---------------------------------------------------------------------------
// Landmark pins and the monument sightline
// ---------------------------------------------------------------------------

/// The corridor from 解放碑 toward Chaotianmen that the reference view opens.
///
/// The slice frame is `+x` east and `+z` south; Chaotianmen lies ~1.25 km
/// north-east of the monument, so the sightline direction is `(0.908, -0.419)`
/// normalised.  A parcel whose footprint reaches into the corridor keeps its
/// shipped material and takes no variant.
#[derive(Clone, Copy, Debug)]
pub struct Sightline {
    pub origin: Vec2,
    pub direction: Vec2,
    pub length_m: f32,
    pub half_width_m: f32,
}

impl Sightline {
    /// True when a footprint disc of `radius` around `centre` touches the
    /// corridor.
    pub fn contains(&self, centre: Vec2, radius: f32) -> bool {
        let rel = centre - self.origin;
        let along = rel.dot(self.direction);
        if along < -radius || along > self.length_m + radius {
            return false;
        }
        let across = (rel - self.direction * along).length();
        across <= self.half_width_m + radius
    }
}

/// Monument → Chaotianmen sightline, pinned for the whole release.
pub const MONUMENT_SIGHTLINE: Sightline = Sightline {
    origin: Vec2::new(geography_cq::MONUMENT_X, geography_cq::MONUMENT_Z),
    direction: Vec2::new(0.908, -0.419),
    length_m: 320.0,
    half_width_m: 26.0,
};

/// The pinned landmark material sets, by `geography_cq` family name.
///
/// The ten verified skyline towers keep their family (and their per-draw tint of
/// one) whether or not a recipe would otherwise fire; the 解放碑 framing
/// families are pinned as a set because the reference view is composed of them.
pub const PINNED_FAMILIES: [&str; 5] = [
    "cq_glass_tower_teal",
    "cq_glass_tower_bronze",
    "cq_podium_facets",
    "cq_stone_department",
    "cq_fin_tower",
];

/// Why a parcel took no variant.
pub fn pin_of(row: &LotRow) -> Option<&'static str> {
    if let Some(tower) = geography_cq::skyline_tower(row.osm_id) {
        return Some(tower.label);
    }
    let half = Vec2::new(row.size[0], row.size[1]) * 0.5;
    if MONUMENT_SIGHTLINE.contains(Vec2::from(row.center), half.length()) {
        return Some("monument sightline");
    }
    if row.name.contains("解放碑") {
        return Some("monument parcel");
    }
    None
}

// ---------------------------------------------------------------------------
// Inventory of the visible families on the gold route
// ---------------------------------------------------------------------------

/// Normal-map provenance of a shipped family.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NormalSource {
    /// Authored `normal.jpg` beside the albedo.
    Authored,
    /// Flat normal (no authored map).
    Flat,
}

impl NormalSource {
    pub const fn file(self) -> &'static str {
        match self {
            Self::Authored => "normal.jpg",
            Self::Flat => "flat",
        }
    }
}

/// One row of the gold-route surface inventory.
#[derive(Clone, Copy, Debug)]
pub struct SurfaceInventory {
    /// Bound `geography_cq` family directory (the material the batch resolves to).
    pub family: &'static str,
    /// Fallback albedo / roughness / metallic declared beside the family.
    pub fallback: (Vec3, f32, f32),
    /// Authored normal map and the relief strength it is sampled at.
    pub normal: NormalSource,
    pub normal_strength: f32,
    /// Physical U/V repeat in metres.
    pub uv_repeat_m: (f32, f32),
    /// Per-draw tint the family is registered with. Pinned families stay at one.
    pub tint: Vec3,
    /// Pin reason, when the family belongs to a landmark set.
    pub landmark: Option<&'static str>,
}

/// Per-family normal strength (authored relief scale).
///
/// Glass families keep the mullion relief but not the pane noise; stone and
/// concrete keep the full relief so a chipped edge reads at street distance.
const NORMAL_STRENGTH: [f32; 11] = [
    0.55, 0.65, 1.00, 1.00, 0.95, 1.05, 1.00, 0.85, 0.55, 0.55, 0.60,
];

/// Per-family per-draw tint.
///
/// Deliberately small multipliers: the shipped albedo already carries the
/// family's colour, and the release must not push a global saturation or
/// exposure change through the scene to make one shot read.  Every entry stays
/// inside ±4 % and never crosses hue.
const FAMILY_TINTS: [Vec3; 11] = [
    Vec3::new(1.00, 1.00, 1.00),
    Vec3::new(1.00, 1.00, 1.00),
    Vec3::new(1.00, 0.99, 0.98),
    Vec3::new(1.02, 1.00, 0.97),
    Vec3::new(0.99, 0.99, 1.00),
    Vec3::new(1.00, 1.00, 1.00),
    Vec3::new(1.01, 1.01, 1.00),
    Vec3::new(0.98, 0.99, 1.00),
    Vec3::new(1.00, 1.00, 1.00),
    Vec3::new(1.00, 1.00, 1.00),
    Vec3::new(1.00, 1.00, 1.00),
];

/// Pin reason for a shipped family, if the set is pinned.
fn family_pin(family: &str) -> Option<&'static str> {
    match family {
        "cq_glass_tower_teal" | "cq_glass_tower_bronze" => Some("monument framing"),
        "cq_podium_facets" => Some("monument framing podium"),
        _ => None,
    }
}

/// Inventory of every family visible on the gold route, in registration order.
///
/// Mirrors `geography_cq::FACADE_FAMILIES` one-to-one; a test keeps the two lists
/// from drifting.
pub fn gold_route_inventory() -> Vec<SurfaceInventory> {
    geography_cq::FACADE_FAMILIES
        .iter()
        .enumerate()
        .map(|(slot, family)| SurfaceInventory {
            family,
            fallback: geography_cq::FACADE_FALLBACKS[slot],
            normal: NormalSource::Authored,
            normal_strength: NORMAL_STRENGTH[slot],
            uv_repeat_m: geography_cq::FACADE_TILE_UV_M[slot],
            tint: if family_pin(family).is_some() {
                Vec3::ONE
            } else {
                FAMILY_TINTS[slot]
            },
            landmark: family_pin(family),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// The exclusive material library
// ---------------------------------------------------------------------------

/// The composed frontage recipes of §6 of the v0.2.12 plan plus the v0.2.13
/// Jiefangbei landmark typologies.
///
/// The first four are the v0.2.12 recipes and keep their geometry, material
/// sets and ids byte-for-byte.  The six added in v0.2.13 are grounded in real
/// Jiefangbei / Chongqing CBD buildings (see `LANDMARK_RESEARCH` and the bake
/// manifest): WFC's vertical lines and faceted crown, Yingli's double-skin
/// breathing glass, WTC/Xinhua granite piers, 时代广场's bronze curtain wall and
/// lit crown, 重百/大都会's department-store stone, and the dense 八一路
/// shop-row tile/awning language.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FrontageRecipe {
    /// Pale stone shop base, champagne/bronze fins, recessed cap.
    RetailHighRise,
    /// Clear glazed entrance, teal or smoke curtain wall, mechanical band.
    Office,
    /// Awnings, warm ceramic tile or brick, parapet with weathering.
    OlderMixedUse,
    /// Stone plinth, pale concrete strips, stepped roof, deep reveals.
    CivicHillside,
    /// WFC-class vertical-line curtain wall with a faceted star crown.
    GlassMullion,
    /// Yingli / WTC-class ribbon spandrel over glazing, breathing double skin.
    RibbonSpandrel,
    /// Xinhua / WTC-class granite piers with horizontal glazing.
    GranitePier,
    /// 重百 / 大都会 department-store stone, signage frame, awnings.
    DepartmentStone,
    /// 时代广场-class bronze curtain wall and a lit stepped crown.
    BronzeCrown,
    /// 八一路 dense shop row: glazed tile, awnings, parapet and shop reveal.
    TiledShopRow,
}

/// Which vertical rhythm a recipe's fin layer draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinKind {
    /// No fin layer.
    None,
    /// The v0.2.12 boutique fin: narrow, deep, on the street faces.
    Boutique,
    /// WFC-class mullion: thin, shallow, close pitch.
    Mullion,
    /// Granite pier: wide, shallow, wide pitch.
    Pier,
    /// Signage frame: a short projecting frame at the shop band.
    SignFrame,
}

/// Structural form of one recipe: which accent layers it emits and the kind of
/// fin it uses.
///
/// Geometry (`push_layer`) and the completeness test both read this table, so a
/// new recipe can never advertise a layer it does not draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecipeForm {
    pub fin: FinKind,
    pub entrance: bool,
    pub band: bool,
    pub cap: bool,
    pub parapet: bool,
    pub awning: bool,
    pub plinth: bool,
    pub reveal: bool,
    /// Cap is a stack of setback steps rather than one collar.
    pub stepped_cap: bool,
}

const FORM_RETAIL: RecipeForm = RecipeForm {
    fin: FinKind::Boutique,
    entrance: false,
    band: false,
    cap: true,
    parapet: false,
    awning: false,
    plinth: false,
    reveal: false,
    stepped_cap: false,
};

impl FrontageRecipe {
    pub const ALL: [Self; 10] = [
        Self::RetailHighRise,
        Self::Office,
        Self::OlderMixedUse,
        Self::CivicHillside,
        Self::GlassMullion,
        Self::RibbonSpandrel,
        Self::GranitePier,
        Self::DepartmentStone,
        Self::BronzeCrown,
        Self::TiledShopRow,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::RetailHighRise => "retail_high_rise",
            Self::Office => "office",
            Self::OlderMixedUse => "older_mixed_use",
            Self::CivicHillside => "civic_hillside",
            Self::GlassMullion => "glass_mullion",
            Self::RibbonSpandrel => "ribbon_spandrel",
            Self::GranitePier => "granite_pier",
            Self::DepartmentStone => "department_stone",
            Self::BronzeCrown => "bronze_crown",
            Self::TiledShopRow => "tiled_shop_row",
        }
    }

    pub const fn slot(self) -> usize {
        match self {
            Self::RetailHighRise => 0,
            Self::Office => 1,
            Self::OlderMixedUse => 2,
            Self::CivicHillside => 3,
            Self::GlassMullion => 4,
            Self::RibbonSpandrel => 5,
            Self::GranitePier => 6,
            Self::DepartmentStone => 7,
            Self::BronzeCrown => 8,
            Self::TiledShopRow => 9,
        }
    }

    /// The layers this recipe actually draws.
    pub const fn form(self) -> RecipeForm {
        match self {
            Self::RetailHighRise => FORM_RETAIL,
            Self::Office => RecipeForm {
                fin: FinKind::None,
                entrance: true,
                band: true,
                cap: false,
                parapet: false,
                awning: false,
                plinth: false,
                reveal: false,
                stepped_cap: false,
            },
            Self::OlderMixedUse => RecipeForm {
                fin: FinKind::None,
                entrance: false,
                band: false,
                cap: false,
                parapet: true,
                awning: true,
                plinth: false,
                reveal: false,
                stepped_cap: false,
            },
            Self::CivicHillside => RecipeForm {
                fin: FinKind::None,
                entrance: false,
                band: false,
                cap: true,
                parapet: false,
                awning: false,
                plinth: true,
                reveal: true,
                stepped_cap: true,
            },
            // WFC: vertical lines, clear entrance, mechanical band, crown.
            Self::GlassMullion => RecipeForm {
                fin: FinKind::Mullion,
                entrance: true,
                band: true,
                cap: true,
                parapet: false,
                awning: false,
                plinth: false,
                reveal: false,
                stepped_cap: false,
            },
            // Yingli / WTC ribbon: entrance, spandrel band, crown.
            Self::RibbonSpandrel => RecipeForm {
                fin: FinKind::None,
                entrance: true,
                band: true,
                cap: true,
                parapet: false,
                awning: false,
                plinth: false,
                reveal: false,
                stepped_cap: false,
            },
            // Xinhua / WTC granite piers, plinth and parapet.
            Self::GranitePier => RecipeForm {
                fin: FinKind::Pier,
                entrance: true,
                band: false,
                cap: false,
                parapet: true,
                awning: false,
                plinth: true,
                reveal: false,
                stepped_cap: false,
            },
            // 重百 / 大都会: stone base, signage frame, awnings, parapet.
            Self::DepartmentStone => RecipeForm {
                fin: FinKind::SignFrame,
                entrance: true,
                band: false,
                cap: true,
                parapet: true,
                awning: true,
                plinth: true,
                reveal: false,
                stepped_cap: false,
            },
            // 时代广场: bronze wall, lit band, stepped crown.
            Self::BronzeCrown => RecipeForm {
                fin: FinKind::None,
                entrance: true,
                band: true,
                cap: true,
                parapet: false,
                awning: false,
                plinth: false,
                reveal: false,
                stepped_cap: true,
            },
            // 八一路 shop row: signage frame, awnings, parapet, shop reveal.
            Self::TiledShopRow => RecipeForm {
                fin: FinKind::SignFrame,
                entrance: false,
                band: false,
                cap: false,
                parapet: true,
                awning: true,
                plinth: false,
                reveal: true,
                stepped_cap: false,
            },
        }
    }

    /// True when the recipe draws `layer`.
    pub const fn uses_layer(self, layer: AccentLayer) -> bool {
        let form = self.form();
        match layer {
            AccentLayer::Skin => true,
            AccentLayer::Plinth => form.plinth,
            AccentLayer::Fin => !matches!(form.fin, FinKind::None),
            AccentLayer::Entrance => form.entrance,
            AccentLayer::Band => form.band,
            AccentLayer::Cap => form.cap,
            AccentLayer::Parapet => form.parapet,
            AccentLayer::Awning => form.awning,
            AccentLayer::Reveal => form.reveal,
        }
    }
}

/// Which layer of a building a material belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AccentLayer {
    /// The wall itself: a rounded skin 0.26 m outside the massing.
    Skin,
    Plinth,
    Fin,
    Entrance,
    Band,
    Cap,
    Parapet,
    Awning,
    Reveal,
}

impl AccentLayer {
    /// Every layer, in emission order.
    pub const ALL: [Self; 9] = [
        Self::Skin,
        Self::Plinth,
        Self::Fin,
        Self::Entrance,
        Self::Band,
        Self::Cap,
        Self::Parapet,
        Self::Awning,
        Self::Reveal,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Skin => "skin",
            Self::Plinth => "plinth",
            Self::Fin => "fin",
            Self::Entrance => "entrance",
            Self::Band => "band",
            Self::Cap => "cap",
            Self::Parapet => "parapet",
            Self::Awning => "awning",
            Self::Reveal => "reveal",
        }
    }

    /// True for layers that run per bay, so they split into two value tones;
    /// false for single collars and point features.
    pub const fn per_bay(self) -> bool {
        matches!(self, Self::Skin | Self::Fin | Self::Awning)
    }
}

/// How a variant material behaves under fire.
///
/// `Facade` delegates to a *named existing* family policy in
/// [`cbd_demolition`]; `Dressing` is the explicit "registered as dressing"
/// answer for metal fins and canvas awnings.  There is deliberately no default
/// arm: a new material that is neither listed nor registered fails
/// `every_variant_material_is_exclusive_named_and_has_a_disposition`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VariantDemolition {
    /// Existing `geography_cq::FACADE_FAMILIES` entry whose policy this material
    /// inherits.
    Facade(&'static str),
    /// Registered dressing: drawn and lit, never carved.
    Dressing,
}

/// One exclusively named variant material.
#[derive(Clone, Copy, Debug)]
pub struct VariantAsset {
    /// Directory and log name; every one starts with `cq_fv_`.
    pub id: &'static str,
    /// Recipes this finish/ accent is compatible with.  Empty for a landmark
    /// signature material that is only selected by a [`LandmarkFace`].
    pub recipes: &'static [FrontageRecipe],
    pub layer: AccentLayer,
    /// Fallback albedo (sRGB), roughness, metallic — equal to the baked mean so
    /// the unbound path reads like the textured one.
    pub fallback: (Vec3, f32, f32),
    /// Physical U/V repeat in metres.
    pub tile_m: (f32, f32),
    pub normal_strength: f32,
    pub demolition: VariantDemolition,
    pub note: &'static str,
}

/// The forty-two exclusive variant materials.
///
/// Each recipe owns two skin finishes, so two neighbouring same-recipe blocks
/// still separate in greyscale (pale vs warm stone, teal vs smoke glass, ceramic
/// vs brick, pale vs ash concrete).
pub const VARIANT_ASSETS: [VariantAsset; 42] = [
    VariantAsset {
        id: "cq_fv_retail_stone_pale",
        recipes: &[FrontageRecipe::RetailHighRise],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.81, 0.77, 0.70), 0.58, 0.0),
        tile_m: (3.0, 3.6),
        normal_strength: 0.70,
        demolition: VariantDemolition::Facade("cq_stone_department"),
        note: "honed pale limestone shop base and shaft",
    },
    VariantAsset {
        id: "cq_fv_retail_stone_warm",
        recipes: &[FrontageRecipe::RetailHighRise],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.60, 0.57, 0.53), 0.66, 0.0),
        tile_m: (3.0, 3.6),
        normal_strength: 0.80,
        demolition: VariantDemolition::Facade("cq_stone_department"),
        note: "second stone finish, one value step down",
    },
    VariantAsset {
        id: "cq_fv_retail_stone_grey",
        recipes: &[FrontageRecipe::RetailHighRise],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.67, 0.66, 0.64), 0.64, 0.0),
        tile_m: (3.0, 3.6),
        normal_strength: 0.75,
        demolition: VariantDemolition::Facade("cq_stone_department"),
        note: "third stone finish, neutral grey",
    },
    VariantAsset {
        id: "cq_fv_retail_fin_champagne",
        recipes: &[
            FrontageRecipe::RetailHighRise,
            FrontageRecipe::GranitePier,
            FrontageRecipe::DepartmentStone,
            FrontageRecipe::TiledShopRow,
        ],
        layer: AccentLayer::Fin,
        fallback: (Vec3::new(0.69, 0.63, 0.43), 0.34, 0.86),
        tile_m: (1.2, 1.2),
        normal_strength: 1.10,
        demolition: VariantDemolition::Dressing,
        note: "champagne anodized fin",
    },
    VariantAsset {
        id: "cq_fv_retail_fin_bronze",
        recipes: &[FrontageRecipe::RetailHighRise, FrontageRecipe::GranitePier],
        layer: AccentLayer::Fin,
        fallback: (Vec3::new(0.53, 0.44, 0.30), 0.40, 0.82),
        tile_m: (1.2, 1.2),
        normal_strength: 1.10,
        demolition: VariantDemolition::Dressing,
        note: "darker bronze fin alternative",
    },
    VariantAsset {
        id: "cq_fv_retail_cap_recess",
        recipes: &[
            FrontageRecipe::RetailHighRise,
            FrontageRecipe::GlassMullion,
            FrontageRecipe::RibbonSpandrel,
            FrontageRecipe::DepartmentStone,
            FrontageRecipe::BronzeCrown,
        ],
        layer: AccentLayer::Cap,
        fallback: (Vec3::new(0.42, 0.41, 0.40), 0.86, 0.0),
        tile_m: (2.4, 2.4),
        normal_strength: 0.60,
        demolition: VariantDemolition::Facade("cq_board_concrete"),
        note: "recessed roof cap and soffit",
    },
    VariantAsset {
        id: "cq_fv_office_glass_clear",
        recipes: &[
            FrontageRecipe::Office,
            FrontageRecipe::GlassMullion,
            FrontageRecipe::RibbonSpandrel,
            FrontageRecipe::GranitePier,
            FrontageRecipe::DepartmentStone,
            FrontageRecipe::BronzeCrown,
        ],
        layer: AccentLayer::Entrance,
        fallback: (Vec3::new(0.52, 0.53, 0.54), 0.11, 0.32),
        tile_m: (8.0, 16.0),
        normal_strength: 0.55,
        demolition: VariantDemolition::Facade("cq_glass_tower_blue"),
        note: "clear glazed entrance",
    },
    VariantAsset {
        id: "cq_fv_office_curtain_teal",
        recipes: &[FrontageRecipe::Office],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.22, 0.32, 0.34), 0.24, 0.34),
        tile_m: (12.0, 21.6),
        normal_strength: 0.85,
        demolition: VariantDemolition::Facade("cq_glass_tower_teal"),
        note: "teal curtain wall",
    },
    VariantAsset {
        id: "cq_fv_office_curtain_smoke",
        recipes: &[FrontageRecipe::Office],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.37, 0.39, 0.39), 0.28, 0.30),
        tile_m: (12.0, 21.6),
        normal_strength: 0.85,
        demolition: VariantDemolition::Facade("cq_glass_tower_ribbon"),
        note: "smoke curtain wall",
    },
    VariantAsset {
        id: "cq_fv_office_curtain_graphite",
        recipes: &[FrontageRecipe::Office],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.20, 0.22, 0.24), 0.30, 0.36),
        tile_m: (12.0, 21.6),
        normal_strength: 0.90,
        demolition: VariantDemolition::Facade("cq_glass_tower_ribbon"),
        note: "graphite curtain wall, the dark third finish",
    },
    VariantAsset {
        id: "cq_fv_office_mech_band",
        recipes: &[
            FrontageRecipe::Office,
            FrontageRecipe::GlassMullion,
            FrontageRecipe::RibbonSpandrel,
            FrontageRecipe::BronzeCrown,
        ],
        layer: AccentLayer::Band,
        fallback: (Vec3::new(0.45, 0.46, 0.48), 0.56, 0.44),
        tile_m: (1.6, 1.6),
        normal_strength: 1.30,
        demolition: VariantDemolition::Facade("cq_board_concrete"),
        note: "louvred mechanical band under the crown",
    },
    VariantAsset {
        id: "cq_fv_mixed_ceramic_warm",
        recipes: &[FrontageRecipe::OlderMixedUse],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.64, 0.54, 0.41), 0.40, 0.0),
        tile_m: (1.20, 0.90),
        normal_strength: 1.00,
        demolition: VariantDemolition::Facade("cq_podium_frontage"),
        note: "warm glazed ceramic tile, 300 x 150 mm",
    },
    VariantAsset {
        id: "cq_fv_mixed_brick_warm",
        recipes: &[FrontageRecipe::OlderMixedUse],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.49, 0.36, 0.29), 0.78, 0.0),
        tile_m: (1.35, 1.20),
        normal_strength: 1.10,
        demolition: VariantDemolition::Facade("cq_stone_department"),
        note: "215 x 75 mm running-bond brick",
    },
    VariantAsset {
        id: "cq_fv_mixed_render_warm",
        recipes: &[FrontageRecipe::OlderMixedUse],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.66, 0.58, 0.48), 0.84, 0.0),
        tile_m: (2.4, 2.4),
        normal_strength: 0.70,
        demolition: VariantDemolition::Facade("cq_panel_midrise"),
        note: "warm rendered stucco between ceramic and brick",
    },
    VariantAsset {
        id: "cq_fv_mixed_parapet_weather",
        recipes: &[
            FrontageRecipe::OlderMixedUse,
            FrontageRecipe::GranitePier,
            FrontageRecipe::DepartmentStone,
            FrontageRecipe::TiledShopRow,
        ],
        layer: AccentLayer::Parapet,
        fallback: (Vec3::new(0.62, 0.59, 0.52), 0.88, 0.0),
        tile_m: (2.4, 1.2),
        normal_strength: 0.75,
        demolition: VariantDemolition::Facade("cq_panel_midrise"),
        note: "weathered parapet band",
    },
    VariantAsset {
        id: "cq_fv_mixed_awning_canvas",
        recipes: &[
            FrontageRecipe::OlderMixedUse,
            FrontageRecipe::DepartmentStone,
            FrontageRecipe::TiledShopRow,
        ],
        layer: AccentLayer::Awning,
        fallback: (Vec3::new(0.43, 0.37, 0.29), 0.84, 0.0),
        tile_m: (2.0, 1.0),
        normal_strength: 0.90,
        demolition: VariantDemolition::Dressing,
        note: "woven canvas awning",
    },
    VariantAsset {
        id: "cq_fv_civic_stone_plinth",
        recipes: &[
            FrontageRecipe::CivicHillside,
            FrontageRecipe::GranitePier,
            FrontageRecipe::DepartmentStone,
        ],
        layer: AccentLayer::Plinth,
        fallback: (Vec3::new(0.55, 0.54, 0.52), 0.72, 0.0),
        tile_m: (2.0, 1.0),
        normal_strength: 1.00,
        demolition: VariantDemolition::Facade("cq_stone_tower_dark"),
        note: "stone retaining plinth with courses",
    },
    VariantAsset {
        id: "cq_fv_civic_concrete_pale",
        recipes: &[FrontageRecipe::CivicHillside],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.81, 0.81, 0.79), 0.70, 0.0),
        tile_m: (3.0, 3.6),
        normal_strength: 0.90,
        demolition: VariantDemolition::Facade("cq_panel_midrise"),
        note: "pale board-marked concrete strip",
    },
    VariantAsset {
        id: "cq_fv_civic_concrete_ash",
        recipes: &[FrontageRecipe::CivicHillside],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.58, 0.58, 0.57), 0.74, 0.0),
        tile_m: (3.0, 3.6),
        normal_strength: 0.95,
        demolition: VariantDemolition::Facade("cq_panel_midrise"),
        note: "ash-grey concrete, the second civic finish",
    },
    VariantAsset {
        id: "cq_fv_civic_concrete_white",
        recipes: &[FrontageRecipe::CivicHillside],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.70, 0.70, 0.69), 0.68, 0.0),
        tile_m: (3.0, 3.6),
        normal_strength: 0.85,
        demolition: VariantDemolition::Facade("cq_panel_midrise"),
        note: "white concrete, the mid civic finish",
    },
    VariantAsset {
        id: "cq_fv_civic_soffit_reveal",
        recipes: &[FrontageRecipe::CivicHillside, FrontageRecipe::TiledShopRow],
        layer: AccentLayer::Reveal,
        fallback: (Vec3::new(0.35, 0.35, 0.33), 0.90, 0.0),
        tile_m: (1.8, 1.8),
        normal_strength: 0.55,
        demolition: VariantDemolition::Facade("cq_board_concrete"),
        note: "deep reveal / soffit shadow band",
    },
    // --- v0.2.13 Jiefangbei landmark typologies --------------------------
    // Stone skins: 重百 / 大都会 department stone (limestone, sandstone) and the
    // WTC / 新华 granite darkness.
    VariantAsset {
        id: "cq_fv_retail_stone_limestone",
        recipes: &[
            FrontageRecipe::RetailHighRise,
            FrontageRecipe::DepartmentStone,
            FrontageRecipe::GranitePier,
        ],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.83, 0.80, 0.73), 0.60, 0.0),
        tile_m: (3.0, 3.6),
        normal_strength: 0.70,
        demolition: VariantDemolition::Facade("cq_stone_department"),
        note: "重百 / 大都会 pale limestone, honed with 0.62 m courses",
    },
    VariantAsset {
        id: "cq_fv_retail_stone_sandstone",
        recipes: &[
            FrontageRecipe::RetailHighRise,
            FrontageRecipe::DepartmentStone,
            FrontageRecipe::GranitePier,
        ],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.68, 0.59, 0.47), 0.72, 0.0),
        tile_m: (3.0, 3.6),
        normal_strength: 0.78,
        demolition: VariantDemolition::Facade("cq_stone_department"),
        note: "金渝-class warm sandstone pier infill, the second department finish",
    },
    VariantAsset {
        id: "cq_fv_retail_stone_basalt",
        recipes: &[FrontageRecipe::GranitePier],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.33, 0.34, 0.35), 0.58, 0.0),
        tile_m: (3.0, 3.6),
        normal_strength: 0.85,
        demolition: VariantDemolition::Facade("cq_stone_tower_dark"),
        note: "新华 / WTC dark basalt-granite pier field",
    },
    // Glass skins: WFC silver-blue mullion glass, Yingli double-skin blue,
    // WTC pale spandrel and 时代广场 amber/smoke bronze.
    VariantAsset {
        id: "cq_fv_glass_mullion_silver",
        recipes: &[FrontageRecipe::GlassMullion, FrontageRecipe::RibbonSpandrel],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.46, 0.54, 0.62), 0.18, 0.45),
        tile_m: (12.0, 21.6),
        normal_strength: 0.55,
        demolition: VariantDemolition::Facade("cq_glass_tower_blue"),
        note: "WFC silver-blue vertical-line curtain wall, hidden-frame glazing",
    },
    VariantAsset {
        id: "cq_fv_glass_mullion_blue",
        recipes: &[
            FrontageRecipe::GlassMullion,
            FrontageRecipe::RibbonSpandrel,
            FrontageRecipe::BronzeCrown,
        ],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.28, 0.41, 0.52), 0.22, 0.40),
        tile_m: (12.0, 21.6),
        normal_strength: 0.60,
        demolition: VariantDemolition::Facade("cq_glass_tower_blue"),
        note: "英利 IFC double-skin breathing glass, the cooler blue outer pane",
    },
    VariantAsset {
        id: "cq_fv_glass_spandrel_pale",
        recipes: &[FrontageRecipe::RibbonSpandrel, FrontageRecipe::GlassMullion],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.58, 0.62, 0.62), 0.34, 0.22),
        tile_m: (18.0, 28.8),
        normal_strength: 0.70,
        demolition: VariantDemolition::Facade("cq_glass_tower_ribbon"),
        note: "WTC / ribbon-office pale spandrel over green-grey glazing",
    },
    VariantAsset {
        id: "cq_fv_glass_bronze_amber",
        recipes: &[FrontageRecipe::BronzeCrown],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.64, 0.47, 0.29), 0.26, 0.38),
        tile_m: (12.0, 21.6),
        normal_strength: 0.55,
        demolition: VariantDemolition::Facade("cq_glass_tower_bronze"),
        note: "时代广场 amber-bronze curtain wall over the department podium",
    },
    VariantAsset {
        id: "cq_fv_glass_bronze_smoke",
        recipes: &[FrontageRecipe::BronzeCrown],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.42, 0.33, 0.25), 0.30, 0.34),
        tile_m: (12.0, 21.6),
        normal_strength: 0.58,
        demolition: VariantDemolition::Facade("cq_glass_tower_bronze"),
        note: "deeper smoke-bronze pane for a second 时代广场-class tower",
    },
    // 八一路 shop-row tile and terracotta panel.
    VariantAsset {
        id: "cq_fv_mixed_tile_cream",
        recipes: &[
            FrontageRecipe::TiledShopRow,
            FrontageRecipe::DepartmentStone,
        ],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.72, 0.68, 0.57), 0.40, 0.0),
        tile_m: (1.20, 0.90),
        normal_strength: 1.00,
        demolition: VariantDemolition::Facade("cq_panel_midrise"),
        note: "cream glazed wall tile, 300 x 150 mm, the 1990s 解放碑 shop row",
    },
    VariantAsset {
        id: "cq_fv_mixed_tile_green",
        recipes: &[FrontageRecipe::TiledShopRow],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.55, 0.63, 0.56), 0.40, 0.0),
        tile_m: (1.20, 0.90),
        normal_strength: 1.00,
        demolition: VariantDemolition::Facade("cq_panel_midrise"),
        note: "pale green glazed tile, the second 八一路 shop-row finish",
    },
    VariantAsset {
        id: "cq_fv_mixed_panel_terracotta",
        recipes: &[FrontageRecipe::TiledShopRow],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.66, 0.55, 0.44), 0.66, 0.0),
        tile_m: (2.4, 2.4),
        normal_strength: 0.80,
        demolition: VariantDemolition::Facade("cq_panel_midrise"),
        note: "terracotta rainscreen panel between tile and brick",
    },
    VariantAsset {
        id: "cq_fv_dept_stone_ash",
        recipes: &[FrontageRecipe::DepartmentStone, FrontageRecipe::GranitePier],
        layer: AccentLayer::Skin,
        fallback: (Vec3::new(0.53, 0.53, 0.51), 0.62, 0.0),
        tile_m: (3.0, 3.6),
        normal_strength: 0.72,
        demolition: VariantDemolition::Facade("cq_stone_tower_dark"),
        note: "金鹰 / 银座 ash stone cladding, the cooler department finish",
    },
    // Accents: mullion and pier fins, spandrel band, lit bronze crown and the
    // red/ivory signage frame.
    VariantAsset {
        id: "cq_fv_mullion_fin_silver",
        recipes: &[FrontageRecipe::GlassMullion, FrontageRecipe::RibbonSpandrel],
        layer: AccentLayer::Fin,
        fallback: (Vec3::new(0.74, 0.75, 0.76), 0.30, 0.88),
        tile_m: (0.9, 1.2),
        normal_strength: 1.10,
        demolition: VariantDemolition::Dressing,
        note: "WFC silver anodized mullion fin at a 0.9 m pitch",
    },
    VariantAsset {
        id: "cq_fv_pier_stone_dark",
        recipes: &[FrontageRecipe::GranitePier, FrontageRecipe::DepartmentStone],
        layer: AccentLayer::Fin,
        fallback: (Vec3::new(0.31, 0.32, 0.33), 0.70, 0.0),
        tile_m: (3.6, 3.6),
        normal_strength: 1.00,
        demolition: VariantDemolition::Facade("cq_stone_tower_dark"),
        note: "新华 / WTC wide granite pier, 0.85 m wide at a 3.6 m pitch",
    },
    VariantAsset {
        id: "cq_fv_spandrel_band_pale",
        recipes: &[
            FrontageRecipe::RibbonSpandrel,
            FrontageRecipe::GlassMullion,
            FrontageRecipe::BronzeCrown,
        ],
        layer: AccentLayer::Band,
        fallback: (Vec3::new(0.62, 0.66, 0.66), 0.40, 0.20),
        tile_m: (3.6, 1.6),
        normal_strength: 1.20,
        demolition: VariantDemolition::Dressing,
        note: "pale spandrel band under the crown, the ribbon-office rhythm",
    },
    VariantAsset {
        id: "cq_fv_crown_bronze_lit",
        recipes: &[FrontageRecipe::BronzeCrown],
        layer: AccentLayer::Cap,
        fallback: (Vec3::new(0.72, 0.52, 0.26), 0.34, 0.55),
        tile_m: (2.4, 2.4),
        normal_strength: 0.60,
        demolition: VariantDemolition::Facade("cq_glass_tower_bronze"),
        note: "lit bronze crown band, the 时代广场 night signature",
    },
    VariantAsset {
        id: "cq_fv_sign_frame_red",
        recipes: &[
            FrontageRecipe::DepartmentStone,
            FrontageRecipe::TiledShopRow,
        ],
        layer: AccentLayer::Fin,
        fallback: (Vec3::new(0.52, 0.17, 0.13), 0.48, 0.30),
        tile_m: (2.0, 1.0),
        normal_strength: 0.90,
        demolition: VariantDemolition::Dressing,
        note: "red signage frame over the shop band, 重百 / 八一路 storefront",
    },
    // Landmark signature surfaces: only selected by a [`LandmarkFace`], never by
    // the procedural recipe table.
    VariantAsset {
        id: "cq_fv_landmark_wfc_crown",
        recipes: &[],
        layer: AccentLayer::Cap,
        fallback: (Vec3::new(0.64, 0.72, 0.80), 0.14, 0.60),
        tile_m: (3.0, 1.8),
        normal_strength: 0.45,
        demolition: VariantDemolition::Facade("cq_glass_tower_blue"),
        note: "WFC faceted star crown, hidden-frame reflective glass",
    },
    VariantAsset {
        id: "cq_fv_landmark_times_crown",
        recipes: &[],
        layer: AccentLayer::Cap,
        fallback: (Vec3::new(0.74, 0.55, 0.28), 0.30, 0.65),
        tile_m: (3.0, 1.8),
        normal_strength: 0.55,
        demolition: VariantDemolition::Facade("cq_glass_tower_bronze"),
        note: "时代广场 gold crown and LED band above the bronze curtain wall",
    },
    VariantAsset {
        id: "cq_fv_landmark_xinhua_node",
        recipes: &[],
        layer: AccentLayer::Band,
        fallback: (Vec3::new(0.57, 0.55, 0.50), 0.58, 0.0),
        tile_m: (3.0, 1.2),
        normal_strength: 0.95,
        demolition: VariantDemolition::Facade("cq_stone_tower_dark"),
        note: "新华 '竹节' three-storey node band with chamfered corners",
    },
    VariantAsset {
        id: "cq_fv_landmark_daduhui_ribbon",
        recipes: &[],
        layer: AccentLayer::Band,
        fallback: (Vec3::new(0.70, 0.70, 0.66), 0.38, 0.18),
        tile_m: (4.0, 1.2),
        normal_strength: 0.70,
        demolition: VariantDemolition::Facade("cq_glass_tower_ribbon"),
        note: "大都会 horizontal silk-ribbon panel and box-module fascia",
    },
];

/// Material slot of an asset id, or `None` when the id is not in the library.
pub fn asset_slot(id: &str) -> Option<usize> {
    VARIANT_ASSETS.iter().position(|asset| asset.id == id)
}

/// Assets of one recipe and layer, in table order.
pub fn layer_assets(recipe: FrontageRecipe, layer: AccentLayer) -> Vec<usize> {
    VARIANT_ASSETS
        .iter()
        .enumerate()
        .filter(|(_, asset)| asset.recipes.contains(&recipe) && asset.layer == layer)
        .map(|(slot, _)| slot)
        .collect()
}

/// The demolition policy a material inherits, or `None` for dressing.
pub fn demolition_for(asset: &VariantAsset) -> Option<CbdDemolition> {
    match asset.demolition {
        VariantDemolition::Facade(family) => Some(cbd_demolition::for_facade_family(family)),
        VariantDemolition::Dressing => None,
    }
}

/// True for the shipped cream family, which no recipe may replace in the
/// library.
///
/// `cq_panel_midrise` is the pale panel mid-rise the slice already ships (and the
/// `HkMosaicTileCream` batch tag it borrows).  It stays registered, it keeps
/// every parcel outside the composed core, and the civic recipe delegates two of
/// its finishes to its policy.
pub const CREAM_FAMILY: &str = "cq_panel_midrise";

// ---------------------------------------------------------------------------
// Individually authored landmark faces
// ---------------------------------------------------------------------------

/// One custom face for a named Jiefangbei landmark.
///
/// Unlike a procedural recipe, a landmark face is a hand-authored composition:
/// one named skin, a fixed bay rhythm, a crown treatment and the accent layers
/// that building actually reads by.  It is emitted in addition to the shipped
/// massing (which keeps its family batch), never instead of it, and only for the
/// pinned skyline towers, so the monument sightline and the cream pass are
/// untouched.
#[derive(Clone, Copy, Debug)]
pub struct LandmarkFace {
    pub osm_id: u64,
    pub label: &'static str,
    /// Structural form the face borrows (its fin rhythm and layer defaults).
    pub base: FrontageRecipe,
    /// Skin material id.
    pub skin: &'static str,
    /// Extra layers: `(asset id, layer)`.
    pub layers: &'static [(&'static str, AccentLayer)],
    pub bay_m: f32,
    pub cap_m: f32,
    pub band_at: f32,
    /// Number of band collars; `>1` distributes them evenly up the shaft.
    pub bands: u8,
    pub plinth_m: f32,
    /// Real building / style the face is grounded in.
    pub source: &'static str,
    pub note: &'static str,
}

/// The v0.2.13 landmark faces, one per named tower the slice carries.
///
/// Every id is a [`geography_cq::CQ_SKYLINE`] tower, so the parcel is already
/// pinned (it takes no procedural recipe) and its massing, HLOD and base family
/// batch are unchanged.
pub const LANDMARK_FACES: [LandmarkFace; 7] = [
    LandmarkFace {
        osm_id: 1_314_075_403,
        label: "重庆环球金融中心 / WFC",
        base: FrontageRecipe::GlassMullion,
        skin: "cq_fv_glass_mullion_silver",
        layers: &[
            ("cq_fv_mullion_fin_silver", AccentLayer::Fin),
            ("cq_fv_landmark_wfc_crown", AccentLayer::Cap),
            ("cq_fv_office_glass_clear", AccentLayer::Entrance),
        ],
        bay_m: 2.8,
        cap_m: 4.2,
        band_at: 0.94,
        bands: 1,
        plinth_m: 5.0,
        source: "WFC, 339 m; vertical-line hidden-frame glass, folded corners, faceted star crown",
        note: "close vertical mullion rhythm, mechanical band and a faceted reflective crown",
    },
    LandmarkFace {
        osm_id: 704_026_256,
        label: "英利国际购物中心 / Yingli IFC",
        base: FrontageRecipe::RibbonSpandrel,
        skin: "cq_fv_glass_mullion_blue",
        layers: &[
            ("cq_fv_spandrel_band_pale", AccentLayer::Band),
            ("cq_fv_landmark_wfc_crown", AccentLayer::Cap),
            ("cq_fv_office_glass_clear", AccentLayer::Entrance),
        ],
        bay_m: 3.6,
        cap_m: 2.8,
        band_at: 0.90,
        bands: 1,
        plinth_m: 6.0,
        source: "英利 IFC, 288 m; first double-skin breathing glass curtain wall in Chongqing, IFC-MALL podium",
        note: "double-skin blue glazing, pale spandrel band and an IFC-MALL podium entrance",
    },
    LandmarkFace {
        osm_id: 412_612_144,
        label: "重庆时代广场 / Times Square",
        base: FrontageRecipe::BronzeCrown,
        skin: "cq_fv_glass_bronze_amber",
        layers: &[
            ("cq_fv_crown_bronze_lit", AccentLayer::Band),
            ("cq_fv_landmark_times_crown", AccentLayer::Cap),
            ("cq_fv_retail_stone_pale", AccentLayer::Plinth),
        ],
        bay_m: 3.2,
        cap_m: 4.0,
        band_at: 0.90,
        bands: 1,
        plinth_m: 6.0,
        source: "时代广场 (原美美百货), 195 m; amber-bronze curtain wall over a department podium, lit crown",
        note: "amber-bronze wall, lit band, gold stepped crown and a pale stone department podium",
    },
    LandmarkFace {
        osm_id: 486_221_602,
        label: "新华国际 / Xinhua",
        base: FrontageRecipe::GranitePier,
        skin: "cq_fv_retail_stone_basalt",
        layers: &[
            ("cq_fv_pier_stone_dark", AccentLayer::Fin),
            ("cq_fv_landmark_xinhua_node", AccentLayer::Band),
            ("cq_fv_mixed_parapet_weather", AccentLayer::Parapet),
        ],
        bay_m: 7.2,
        cap_m: 0.0,
        band_at: 0.25,
        bands: 4,
        plinth_m: 5.4,
        source: "新华国际, 239 m; '竹节' three-storey node bands, chamfered corners, tapering crown",
        note: "dark granite pier field with four stone node bands and a weathered parapet",
    },
    LandmarkFace {
        osm_id: 439_938_678,
        label: "金渝大厦 / Jinyu",
        base: FrontageRecipe::GranitePier,
        skin: "cq_fv_retail_stone_sandstone",
        layers: &[
            ("cq_fv_pier_stone_dark", AccentLayer::Fin),
            ("cq_fv_retail_cap_recess", AccentLayer::Cap),
        ],
        bay_m: 7.0,
        cap_m: 2.2,
        band_at: 0.0,
        bands: 0,
        plinth_m: 5.4,
        source: "金渝大厦 (原纽约纽约大厦), 228 m, 2004; stone-fin office tower by 英利地产",
        note: "warm sandstone field, dark granite piers and a recessed stone crown",
    },
    LandmarkFace {
        osm_id: 412_612_147,
        label: "重庆大都会广场 / Daduhui",
        base: FrontageRecipe::DepartmentStone,
        skin: "cq_fv_dept_stone_ash",
        layers: &[
            ("cq_fv_landmark_daduhui_ribbon", AccentLayer::Band),
            ("cq_fv_sign_frame_red", AccentLayer::Fin),
            ("cq_fv_office_glass_clear", AccentLayer::Entrance),
            ("cq_fv_mixed_parapet_weather", AccentLayer::Parapet),
        ],
        bay_m: 5.6,
        cap_m: 1.8,
        band_at: 0.30,
        bands: 3,
        plinth_m: 4.4,
        source: "大都会东方广场; horizontal silk-ribbon panels with scattered box modules and three street-level entrances",
        note: "ash stone with three ribbon fascia bands, a red signage frame and a glazed street entrance",
    },
    LandmarkFace {
        osm_id: 64_902_246,
        label: "重庆世界贸易中心 / WTC",
        base: FrontageRecipe::GranitePier,
        skin: "cq_fv_retail_stone_basalt",
        layers: &[
            ("cq_fv_pier_stone_dark", AccentLayer::Fin),
            ("cq_fv_spandrel_band_pale", AccentLayer::Band),
            ("cq_fv_retail_cap_recess", AccentLayer::Cap),
        ],
        bay_m: 7.2,
        cap_m: 2.0,
        band_at: 0.92,
        bands: 1,
        plinth_m: 5.4,
        source: "重庆世界贸易中心, 262 m; granite-pier tower with horizontal glazing bands",
        note: "dark granite piers, a pale spandrel band at the crown and a recessed cap",
    },
];

/// The custom face for a parcel's OSM id, if it is a named landmark.
pub fn landmark_face(osm_id: Option<u64>) -> Option<&'static LandmarkFace> {
    let id = osm_id?;
    LANDMARK_FACES.iter().find(|face| face.osm_id == id)
}

// ---------------------------------------------------------------------------
// Three scales
// ---------------------------------------------------------------------------

/// Block-era palette: the shared palette one street length is painted from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockEra {
    /// 1990s stone-and-tile trade era (解放碑 ridge).
    TradeEra,
    /// Curtain-wall glass era (tower ring).
    GlassEra,
    /// Brick, tile and awnings (older mixed-use).
    MixedEra,
    /// Civic / hillside stone and concrete.
    CivicEra,
}

impl BlockEra {
    pub const fn id(self) -> &'static str {
        match self {
            Self::TradeEra => "trade_era",
            Self::GlassEra => "glass_era",
            Self::MixedEra => "mixed_era",
            Self::CivicEra => "civic_era",
        }
    }
}

/// Scale 1: the block-era palette a parcel is composed from.
#[derive(Clone, Copy, Debug)]
pub struct BlockPalette {
    pub district: District,
    pub era: BlockEra,
    /// The block's two allowed recipes, in preference order.
    pub allowed: [Option<FrontageRecipe>; 2],
    /// Block-wide value bias applied to the draw tint (±2 %).
    pub tint_bias: Vec3,
}

/// Scale 2: one building's structural rhythm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BuildingRhythm {
    /// Structural bay pitch, metres.
    pub bay_m: f32,
    /// Fin pitch and depth, metres (0 pitch = no fins).
    pub fin_pitch_m: f32,
    pub fin_depth_m: f32,
    pub fin_width_m: f32,
    /// Podium / plinth height above grade, metres.
    pub plinth_m: f32,
    /// Mechanical band top position as a fraction of the height, and its height.
    pub band_at: f32,
    pub band_m: f32,
    /// Cap and parapet bands, metres.
    pub cap_m: f32,
    pub parapet_m: f32,
    /// Deep-reveal height, metres.
    pub reveal_m: f32,
    /// Awning line above grade, metres (0 = none).
    pub awning_y_m: f32,
    /// Number of stepped roof setbacks above the cap.
    pub steps: u8,
}

/// Scale 3: restrained per-bay variation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BayVariation {
    /// Value multiplier of the two alternating bay tones.
    pub tones: [f32; 2],
    /// Alternate-bay depth jitter on fins, metres.
    pub depth_jitter_m: f32,
    /// Advance alternate bays by half a tile so two neighbours never sample the
    /// same texture column.
    pub uv_phase_flip: bool,
}

/// Scale 1 decision.
pub fn block_palette(facts: &LotFacts) -> BlockPalette {
    let era = match (facts.district, facts.band) {
        (District::Jiefangbei, HeightBand::Tower | HeightBand::Supertall) => BlockEra::GlassEra,
        (District::Jiefangbei, _) => BlockEra::TradeEra,
        (District::Hongyadong, _) => BlockEra::CivicEra,
        (District::JialingRiverside, _) => BlockEra::MixedEra,
    };
    let bias = era_bias(era);
    let (first, second) = match era {
        BlockEra::TradeEra => (FrontageRecipe::RetailHighRise, Some(FrontageRecipe::Office)),
        BlockEra::GlassEra => (FrontageRecipe::Office, Some(FrontageRecipe::RetailHighRise)),
        BlockEra::MixedEra => (
            FrontageRecipe::OlderMixedUse,
            Some(FrontageRecipe::RetailHighRise),
        ),
        BlockEra::CivicEra => (
            FrontageRecipe::CivicHillside,
            Some(FrontageRecipe::OlderMixedUse),
        ),
    };
    BlockPalette {
        district: facts.district,
        era,
        allowed: [Some(first), second],
        tint_bias: bias,
    }
}

/// Per-draw value bias of one block era (±2 %, value only).
pub const fn era_bias(era: BlockEra) -> Vec3 {
    match era {
        BlockEra::TradeEra => Vec3::new(1.015, 1.000, 0.975),
        BlockEra::GlassEra => Vec3::new(0.995, 1.000, 1.005),
        BlockEra::MixedEra => Vec3::new(1.010, 0.995, 0.980),
        BlockEra::CivicEra => Vec3::new(0.990, 0.995, 1.000),
    }
}

/// Scale 2 decision: the structural rhythm of one building.
pub fn building_rhythm(recipe: FrontageRecipe, facts: &LotFacts) -> BuildingRhythm {
    let h = facts.hash;
    let rhythm = match recipe {
        FrontageRecipe::RetailHighRise => BuildingRhythm {
            bay_m: 6.4 + (h % 3) as f32 * 0.8,
            fin_pitch_m: 2.8 + (h >> 3) as f32 % 3.0 * 0.2,
            fin_depth_m: 0.24 + (h >> 6) as f32 % 3.0 * 0.03,
            fin_width_m: 0.20,
            plinth_m: 4.2,
            band_at: 0.0,
            band_m: 0.0,
            cap_m: 2.2 + (h >> 9) as f32 % 2.0 * 0.5,
            parapet_m: 0.0,
            reveal_m: 0.0,
            awning_y_m: 0.0,
            steps: 1,
        },
        FrontageRecipe::Office => BuildingRhythm {
            bay_m: 3.0 + (h % 2) as f32 * 0.4,
            fin_pitch_m: 0.0,
            fin_depth_m: 0.0,
            fin_width_m: 0.0,
            plinth_m: 5.2,
            band_at: 0.90 + (h >> 4) as f32 % 3.0 * 0.01,
            band_m: 2.2,
            cap_m: 0.0,
            parapet_m: 0.0,
            reveal_m: 0.0,
            awning_y_m: 0.0,
            steps: 0,
        },
        FrontageRecipe::OlderMixedUse => BuildingRhythm {
            bay_m: 3.2 + (h % 4) as f32 * 0.3,
            fin_pitch_m: 0.0,
            fin_depth_m: 0.0,
            fin_width_m: 0.0,
            plinth_m: 0.0,
            band_at: 0.0,
            band_m: 0.0,
            cap_m: 0.0,
            parapet_m: 1.2 + (h >> 7) as f32 % 3.0 * 0.18,
            reveal_m: 0.0,
            awning_y_m: 3.4,
            steps: 0,
        },
        FrontageRecipe::CivicHillside => BuildingRhythm {
            bay_m: 4.8,
            fin_pitch_m: 0.0,
            fin_depth_m: 0.0,
            fin_width_m: 0.0,
            plinth_m: 1.6,
            band_at: 0.0,
            band_m: 0.0,
            cap_m: 1.4,
            parapet_m: 0.0,
            reveal_m: 0.85 + (h % 3) as f32 * 0.15,
            awning_y_m: 0.0,
            steps: 2,
        },
        // WFC: a close vertical rhythm, a mechanical band and a faceted crown.
        FrontageRecipe::GlassMullion => BuildingRhythm {
            bay_m: 2.8 + (h % 2) as f32 * 0.4,
            fin_pitch_m: 0.86 + (h >> 4) as f32 % 3.0 * 0.06,
            fin_depth_m: 0.14 + (h >> 7) as f32 % 3.0 * 0.02,
            fin_width_m: 0.07,
            plinth_m: 5.0,
            band_at: 0.94,
            band_m: 2.6,
            cap_m: 3.4,
            parapet_m: 0.0,
            reveal_m: 0.0,
            awning_y_m: 0.0,
            steps: 1,
        },
        // Yingli / WTC ribbon: wide bays, spandrel band, thin crown.
        FrontageRecipe::RibbonSpandrel => BuildingRhythm {
            bay_m: 3.6 + (h % 3) as f32 * 0.3,
            fin_pitch_m: 0.0,
            fin_depth_m: 0.0,
            fin_width_m: 0.0,
            plinth_m: 6.0,
            band_at: 0.90 + (h >> 5) as f32 % 3.0 * 0.01,
            band_m: 2.0,
            cap_m: 2.2,
            parapet_m: 0.0,
            reveal_m: 0.0,
            awning_y_m: 0.0,
            steps: 0,
        },
        // Xinhua / WTC granite pier: wide piers, plinth and parapet.
        FrontageRecipe::GranitePier => BuildingRhythm {
            bay_m: 7.2 + (h % 3) as f32 * 0.6,
            fin_pitch_m: 3.4 + (h >> 4) as f32 % 3.0 * 0.3,
            fin_depth_m: 0.18 + (h >> 8) as f32 % 2.0 * 0.03,
            fin_width_m: 0.85,
            plinth_m: 5.4,
            band_at: 0.0,
            band_m: 0.0,
            cap_m: 0.0,
            parapet_m: 1.3 + (h >> 7) as f32 % 3.0 * 0.12,
            reveal_m: 0.0,
            awning_y_m: 0.0,
            steps: 0,
        },
        // 重百 / 大都会 department stone: signage frame, awnings, parapet.
        FrontageRecipe::DepartmentStone => BuildingRhythm {
            bay_m: 5.6 + (h % 3) as f32 * 0.6,
            fin_pitch_m: 2.2 + (h >> 3) as f32 % 3.0 * 0.2,
            fin_depth_m: 0.38 + (h >> 6) as f32 % 3.0 * 0.04,
            fin_width_m: 0.14,
            plinth_m: 4.4,
            band_at: 0.0,
            band_m: 0.0,
            cap_m: 1.8,
            parapet_m: 1.15 + (h >> 9) as f32 % 2.0 * 0.18,
            reveal_m: 0.0,
            awning_y_m: 3.8,
            steps: 0,
        },
        // 时代广场: bronze wall, lit band and a stepped crown.
        FrontageRecipe::BronzeCrown => BuildingRhythm {
            bay_m: 3.2 + (h % 2) as f32 * 0.3,
            fin_pitch_m: 0.0,
            fin_depth_m: 0.0,
            fin_width_m: 0.0,
            plinth_m: 5.6,
            band_at: 0.90 + (h >> 4) as f32 % 3.0 * 0.01,
            band_m: 2.4,
            cap_m: 3.0,
            parapet_m: 0.0,
            reveal_m: 0.0,
            awning_y_m: 0.0,
            steps: 2,
        },
        // 八一路 shop row: short bays, awnings, parapet and a deep shop reveal.
        FrontageRecipe::TiledShopRow => BuildingRhythm {
            bay_m: 3.0 + (h % 4) as f32 * 0.25,
            fin_pitch_m: 2.0 + (h >> 3) as f32 % 3.0 * 0.2,
            fin_depth_m: 0.36,
            fin_width_m: 0.12,
            plinth_m: 0.0,
            band_at: 0.0,
            band_m: 0.0,
            cap_m: 0.0,
            parapet_m: 1.15 + (h >> 7) as f32 % 3.0 * 0.14,
            reveal_m: 0.55,
            awning_y_m: 3.2,
            steps: 0,
        },
    };
    // A 12 m shed must not get a 4.2 m podium plus a 2.2 m cap: clamp every
    // vertical band so the structural rhythm always leaves a shaft.
    let limit = facts.height_m.max(3.0);
    BuildingRhythm {
        cap_m: rhythm.cap_m.min(limit * 0.18).max(0.0),
        plinth_m: rhythm.plinth_m.min(limit * 0.30).max(0.0),
        band_m: rhythm.band_m.min(limit * 0.12),
        parapet_m: rhythm.parapet_m.min(limit * 0.16),
        ..rhythm
    }
}

/// Scale 3 decision: restrained per-bay value and depth variation.
pub fn bay_variation(facts: &LotFacts) -> BayVariation {
    let jitter = (facts.hash >> 11) as f32 % 3.0;
    BayVariation {
        tones: [1.0, 1.0 - BAY_VALUE_STEP],
        depth_jitter_m: 0.015 + jitter * 0.005,
        uv_phase_flip: facts.hash & 1 == 1,
    }
}

/// Per-draw tint of one bay tone, before the block bias is folded in.
pub fn bay_tint(variation: &BayVariation, bay: usize) -> Vec3 {
    Vec3::splat(variation.tones[bay % variation.tones.len()])
}

// ---------------------------------------------------------------------------
// Recipe selection
// ---------------------------------------------------------------------------

/// Selection outcome for one parcel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecipeChoice {
    /// Landmark or sightline parcel: shipped family, tint one, no variant.
    Pinned(&'static str),
    Variant(FrontageRecipe),
}

/// The ordered recipe candidates of one `(district, use, band)` cell.
///
/// The first entry is the v0.2.12 preference (so an unchanged hash-0 parcel
/// keeps its old recipe); the rest are the v0.2.13 typologies that stop a street
/// from repeating one frontage.  A cell always returns at least one recipe.
pub fn recipe_candidates(
    district: District,
    use_: LotUse,
    band: HeightBand,
) -> &'static [FrontageRecipe] {
    use FrontageRecipe as R;
    match (district, use_, band) {
        // 解放碑 retail core: shop podiums keep the retail recipe; tower-height
        // retail becomes an office tower with a shop base.  Department stone and
        // the 八一路 tile row are the two new podium languages.
        (District::Jiefangbei, LotUse::Retail, HeightBand::Podium | HeightBand::MidRise) => {
            &[R::RetailHighRise, R::DepartmentStone, R::TiledShopRow]
        }
        (District::Jiefangbei, LotUse::Retail, _) => &[
            R::Office,
            R::BronzeCrown,
            R::GlassMullion,
            R::RibbonSpandrel,
        ],
        (District::Jiefangbei, LotUse::Office, _) => &[
            R::Office,
            R::GlassMullion,
            R::RibbonSpandrel,
            R::GranitePier,
            R::BronzeCrown,
        ],
        (District::Jiefangbei, LotUse::MixedUse, HeightBand::Podium) => {
            &[R::RetailHighRise, R::TiledShopRow, R::DepartmentStone]
        }
        (District::Jiefangbei, LotUse::MixedUse, HeightBand::MidRise) => {
            &[R::OlderMixedUse, R::TiledShopRow, R::DepartmentStone]
        }
        (District::Jiefangbei, LotUse::MixedUse, _) => {
            &[R::Office, R::RibbonSpandrel, R::GlassMullion]
        }
        (District::Jiefangbei, LotUse::Civic, _) => &[R::CivicHillside],
        // Cliff band: hillside stone and concrete win, with the mixed-use street
        // wall where the parcel is only podium height.
        (District::Hongyadong, LotUse::Civic, _) => &[R::CivicHillside],
        (District::Hongyadong, LotUse::MixedUse, HeightBand::Podium) => {
            &[R::OlderMixedUse, R::TiledShopRow]
        }
        (District::Hongyadong, LotUse::MixedUse, _) => &[R::CivicHillside, R::GranitePier],
        (District::Hongyadong, LotUse::Retail, _) => &[R::RetailHighRise, R::TiledShopRow],
        (District::Hongyadong, LotUse::Office, _) => &[R::CivicHillside, R::GranitePier],
        // River strip: older mixed-use street wall, no glass towers at grade.
        (District::JialingRiverside, LotUse::Office, HeightBand::Tower | HeightBand::Supertall) => {
            &[R::Office, R::RibbonSpandrel, R::GlassMullion]
        }
        (District::JialingRiverside, LotUse::Office, _) => &[R::OlderMixedUse, R::TiledShopRow],
        (District::JialingRiverside, LotUse::Civic, _) => &[R::CivicHillside],
        (District::JialingRiverside, LotUse::Retail, _) => &[R::RetailHighRise, R::DepartmentStone],
        (District::JialingRiverside, LotUse::MixedUse, _) => &[R::OlderMixedUse, R::TiledShopRow],
    }
}

/// Deterministic recipe for one parcel.
///
/// The cell table above is explicit and total over `(district, use, band)`; the
/// stable lot hash picks one candidate, so two parcels in the same cell do not
/// automatically share a frontage.  A pinned parcel short circuits before any
/// of this and keeps its shipped family.
pub fn choose_recipe(facts: &LotFacts) -> RecipeChoice {
    if let Some(pin) = facts.pin {
        return RecipeChoice::Pinned(pin);
    }
    let candidates = recipe_candidates(facts.district, facts.use_, facts.band);
    let chosen = candidates[(facts.hash as usize) % candidates.len().max(1)];
    RecipeChoice::Variant(chosen)
}

/// Zone-tiered recipe override for non-pinned corridor parcels north of
/// Jiefangbei -> Hongyadong (`#7`). Keeps `SIX_BUILDING_SEQUENCE` untouched.
fn choose_recipe_for_row(row: &LotRow, facts: &LotFacts) -> RecipeChoice {
    if let Some(pin) = facts.pin {
        return RecipeChoice::Pinned(pin);
    }
    if row
        .osm_id
        .is_some_and(|id| SIX_BUILDING_SEQUENCE.contains(&id))
    {
        return choose_recipe(facts);
    }
    if let Some(zone) = corridor_zone(row.center[0], row.center[1]) {
        let pool: &[FrontageRecipe] = match (zone, facts.band) {
            (CorridorZone::MinzuCbd, HeightBand::Tower | HeightBand::Supertall) => &[
                FrontageRecipe::GlassMullion,
                FrontageRecipe::RibbonSpandrel,
                FrontageRecipe::BronzeCrown,
            ],
            (CorridorZone::MinzuCbd, _) => &[
                FrontageRecipe::DepartmentStone,
                FrontageRecipe::RetailHighRise,
                FrontageRecipe::GlassMullion,
            ],
            (CorridorZone::LinjiangPlaza, HeightBand::Podium | HeightBand::MidRise) => {
                &[FrontageRecipe::TiledShopRow, FrontageRecipe::OlderMixedUse]
            }
            (CorridorZone::DaijiaxiangWest, HeightBand::Podium | HeightBand::MidRise) => {
                &[FrontageRecipe::CivicHillside, FrontageRecipe::OlderMixedUse]
            }
            (CorridorZone::CangbaiHongyadong, HeightBand::Podium | HeightBand::MidRise) => &[
                FrontageRecipe::TiledShopRow,
                FrontageRecipe::DepartmentStone,
                FrontageRecipe::RetailHighRise,
            ],
            _ => return choose_recipe(facts),
        };
        return RecipeChoice::Variant(pool[(facts.hash as usize) % pool.len()]);
    }
    choose_recipe(facts)
}

/// The full per-building plan: recipe, palette, rhythm, finish and bay tone.
#[derive(Clone, Copy, Debug)]
pub struct FacadePlan {
    pub choice: RecipeChoice,
    pub recipe: Option<FrontageRecipe>,
    pub palette: BlockPalette,
    pub rhythm: BuildingRhythm,
    pub bays: BayVariation,
    /// Skin finish inside the recipe's option list (0 or 1).
    pub finish: u8,
    /// Shipped `geography_cq` family the massing batch already uses.
    pub base_family: &'static str,
    /// Encoded luminance of that family's fallback albedo.
    pub base_luminance: f32,
    /// Effective roof height above grade, metres.
    pub height_m: f32,
}

/// North-of-Jiefangbei -> Hongyadong corridor sub-zones (`#7` design brief).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CorridorZone {
    /// Zone 1: Minzu Rd CBD (sleek glass/spandrel/department stone).
    MinzuCbd,
    /// Zone 2: Linjiang Branch Rd / Diwang Plaza (tiled shop rows & weathered mixed-use).
    LinjiangPlaza,
    /// Zone 3: Cangbai Rd West / Daijiaxiang (warm terracotta/brick/civic hillside).
    DaijiaxiangWest,
    /// Zone 4: Cangbai Rd -> Hongyadong 11F (dense Bayu-accented retail).
    CangbaiHongyadong,
}

/// Maps a slice XZ position to its North Jiefangbei -> Hongyadong corridor zone.
pub fn corridor_zone(x: f32, z: f32) -> Option<CorridorZone> {
    if !(260.0..=660.0).contains(&x) || !(140.0..=690.0).contains(&z) {
        return None;
    }
    if z >= 418.0 {
        Some(CorridorZone::MinzuCbd)
    } else if z >= 280.0 && x >= 420.0 {
        Some(CorridorZone::LinjiangPlaza)
    } else if z >= 210.0 && x <= 520.0 {
        Some(CorridorZone::DaijiaxiangWest)
    } else if z <= 215.0 && x >= 500.0 {
        Some(CorridorZone::CangbaiHongyadong)
    } else {
        None
    }
}

/// True when a parcel is inside the composed core the gold route reads.
///
/// The slice is 768 x 896 m; the route and its cross streets occupy the middle
/// third, so skins stop at 340 m from the monument (and cover the whole
/// cliff/river band and the North Jiefangbei -> Hongyadong corridor).
pub fn variant_eligible(row: &LotRow) -> bool {
    let centre = Vec2::from(row.center);
    let dx = centre.x - geography_cq::MONUMENT_X;
    let dz = centre.y - geography_cq::MONUMENT_Z;
    let d = (dx * dx + dz * dz).sqrt();
    if d <= 340.0 {
        return true;
    }
    if corridor_zone(centre.x, centre.y).is_some() {
        return true;
    }
    District::of(row) != District::Jiefangbei && d <= 620.0
}

/// Luminance a skin finish contributes, before accents.
pub fn skin_luminance(recipe: FrontageRecipe, finish: u8) -> f32 {
    match accent_slot(recipe, AccentLayer::Skin, finish) {
        Some(slot) => encoded_luminance(VARIANT_ASSETS[slot].fallback.0),
        None => 0.0,
    }
}

/// Deterministic finish schedule for every composed parcel.
///
/// The recipe is a pure function of one parcel; the *finish* also has to keep
/// two neighbours apart in greyscale, which is a property of the pair.  The
/// schedule is therefore built once over the committed document in a stable
/// order: each parcel takes the finish that maximises its luminance distance to
/// every already-placed composed parcel within
/// [`NEIGHBOUR_SEPARATION_M`] (ties fall back to the hash).  Same document in,
/// same schedule out — a reload cannot reshuffle a facade.
pub fn finish_schedule() -> &'static BTreeMap<(u32, u32), u8> {
    static SCHEDULE: OnceLock<BTreeMap<(u32, u32), u8>> = OnceLock::new();
    SCHEDULE.get_or_init(|| {
        let mut rows: Vec<&LotRow> = geography_cq::lots()
            .chunks
            .iter()
            .flat_map(|chunk| chunk.lots.iter())
            .collect();
        // Stable order independent of chunk grouping: by place, then id.
        rows.sort_by_key(|row| (row.center[0].to_bits(), row.center[1].to_bits(), row.id));

        // Pass 1: one finish per composed parcel, hash first.
        struct Placed {
            centre: Vec2,
            recipe: FrontageRecipe,
            finish: u8,
            options: usize,
            key: (u32, u32),
        }
        let mut placed: Vec<Placed> = Vec::new();
        for row in &rows {
            if !variant_eligible(row) {
                continue;
            }
            let facts = lot_facts(row);
            let RecipeChoice::Variant(recipe) = choose_recipe_for_row(row, &facts) else {
                continue;
            };
            let options = layer_assets(recipe, AccentLayer::Skin).len();
            if options == 0 {
                continue;
            }
            placed.push(Placed {
                centre: Vec2::from(row.center),
                recipe,
                finish: ((facts.hash as usize) >> 5) as u8 % options as u8,
                options,
                key: (row.center[0].to_bits(), row.center[1].to_bits()),
            });
        }

        // Pass 2: greedy separation from the nearest already-placed neighbour.
        for index in 0..placed.len() {
            let centre = placed[index].centre;
            let nearest = (0..index)
                .filter(|other| {
                    let distance = placed[*other].centre.distance(centre);
                    distance >= 2.0 && distance <= NEIGHBOUR_SEPARATION_M
                })
                .min_by(|a, b| {
                    placed[*a]
                        .centre
                        .distance(centre)
                        .total_cmp(&placed[*b].centre.distance(centre))
                });
            let Some(nearest) = nearest else { continue };
            let options = placed[index].options;
            if options < 2 {
                continue;
            }
            let other_recipe = placed[nearest].recipe;
            let other_tone = skin_luminance(other_recipe, placed[nearest].finish);
            let current = placed[index].finish as usize;
            let best = (0..options)
                .map(|option| {
                    (
                        option,
                        (skin_luminance(placed[index].recipe, option as u8) - other_tone).abs(),
                    )
                })
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(option, _)| option)
                .unwrap_or(current);
            placed[index].finish = best as u8;
        }

        // Pass 3: repair.  Flip any parcel that still matches its nearest
        // composed neighbour, but only when the flip strictly improves the
        // worst gap to its four closest neighbours, so the pass cannot cycle.
        for _ in 0..8 {
            let mut changed = false;
            for index in 0..placed.len() {
                let options = placed[index].options;
                if options < 2 {
                    continue;
                }
                let mut closest: Vec<(f32, usize)> = (0..placed.len())
                    .filter(|other| *other != index)
                    .map(|other| (placed[other].centre.distance(placed[index].centre), other))
                    .filter(|(distance, _)| (2.0..=NEIGHBOUR_SEPARATION_M).contains(distance))
                    .collect();
                if closest.is_empty() {
                    continue;
                }
                closest.sort_by(|a, b| a.0.total_cmp(&b.0));
                closest.truncate(4);
                let score = |finish: u8| {
                    let tone = skin_luminance(placed[index].recipe, finish);
                    closest
                        .iter()
                        .map(|(_, other)| {
                            let other = &placed[*other];
                            (tone - skin_luminance(other.recipe, other.finish)).abs()
                        })
                        .fold(f32::MAX, f32::min)
                };
                let current = placed[index].finish;
                let best = (0..options)
                    .map(|option| option as u8)
                    .max_by(|a, b| score(*a).total_cmp(&score(*b)))
                    .unwrap_or(current);
                if score(best) > score(current) + 1e-6 {
                    placed[index].finish = best;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        placed
            .into_iter()
            .map(|entry| (entry.key, entry.finish))
            .collect()
    })
}

/// Skin finish of one parcel; falls back to the hash when the parcel is outside
/// the schedule (a layout move re-derives the schedule at next boot).
pub fn finish_of(row: &LotRow, facts: &LotFacts) -> u8 {
    finish_schedule()
        .get(&(row.center[0].to_bits(), row.center[1].to_bits()))
        .copied()
        .unwrap_or_else(|| ((facts.hash as usize) >> 5) as u8 % 3)
}

/// Builds the plan for one parcel, or `None` when the parcel is outside the
/// gold-route core and takes no variant at all.
pub fn plan_for(row: &LotRow) -> Option<FacadePlan> {
    if !variant_eligible(row) {
        return None;
    }
    let facts = lot_facts(row);
    let choice = choose_recipe_for_row(row, &facts);
    let family_slot = geography_cq::facade_family(row);
    let base_family = geography_cq::FACADE_FAMILIES[family_slot];
    let palette = block_palette(&facts);
    let recipe = match choice {
        RecipeChoice::Pinned(_) => None,
        RecipeChoice::Variant(recipe) => Some(recipe),
    };
    let rhythm = match recipe {
        Some(recipe) => building_rhythm(recipe, &facts),
        None => building_rhythm(FrontageRecipe::Office, &facts),
    };
    let bays = bay_variation(&facts);
    let finish = match recipe {
        Some(_) => finish_of(row, &facts),
        None => 0,
    };
    Some(FacadePlan {
        choice,
        recipe,
        palette,
        rhythm,
        bays,
        finish,
        base_family,
        base_luminance: encoded_luminance(geography_cq::FACADE_FALLBACKS[family_slot].0),
        height_m: facts.height_m.max(3.0),
    })
}

/// The material slot for one layer of a building, honouring its finish.
///
/// A layer with no dedicated material borrows a *named* material from its own
/// recipe (the civic stepped roof is cast in the same pale/ash concrete as its
/// wall).  There is no global default: an unmatched pair returns `None` and the
/// layer is not drawn.
pub fn accent_slot(recipe: FrontageRecipe, layer: AccentLayer, finish: u8) -> Option<usize> {
    let options = layer_assets(recipe, layer);
    if options.is_empty() {
        return match (recipe, layer) {
            (FrontageRecipe::CivicHillside, AccentLayer::Cap) => {
                accent_slot(recipe, AccentLayer::Skin, finish)
            }
            _ => None,
        };
    }
    Some(options[(finish as usize) % options.len()])
}

// ---------------------------------------------------------------------------
// Greyscale metrics
// ---------------------------------------------------------------------------

/// Encoded (gamma) luminance of an sRGB-coded albedo triple.
///
/// The fallback albedos and the baked texture means are both stored as
/// sRGB-coded 0..1 values, so the same Rec.709 weights apply to the textured and
/// unbound paths alike.
pub fn encoded_luminance(rgb: Vec3) -> f32 {
    0.2126 * rgb.x + 0.7152 * rgb.y + 0.0722 * rgb.z
}

/// Weight each layer contributes to the facade's tonal average.  The skin owns
/// the wall, exactly as it does in the render.
fn layer_weight(layer: AccentLayer) -> f32 {
    match layer {
        AccentLayer::Skin => 0.90,
        AccentLayer::Plinth => 0.035,
        AccentLayer::Entrance => 0.035,
        AccentLayer::Band => 0.030,
        AccentLayer::Cap => 0.030,
        AccentLayer::Parapet => 0.028,
        AccentLayer::Fin => 0.040,
        AccentLayer::Awning => 0.022,
        AccentLayer::Reveal => 0.020,
    }
}

/// Full-facade luminance of a planned building: skin plus accents.
pub fn facade_luminance(plan: &FacadePlan) -> f32 {
    let Some(recipe) = plan.recipe else {
        return plan.base_luminance;
    };
    let mut sum = 0.0;
    let mut weight = 0.0;
    for layer in AccentLayer::ALL {
        if let Some(slot) = accent_slot(recipe, layer, plan.finish) {
            let asset = &VARIANT_ASSETS[slot];
            let w = layer_weight(layer);
            sum += encoded_luminance(asset.fallback.0) * w;
            weight += w;
        }
    }
    if weight <= 0.0 {
        return plan.base_luminance;
    }
    sum / weight
}

/// Absolute luminance difference between two plans.
pub fn greyscale_gap(a: &FacadePlan, b: &FacadePlan) -> f32 {
    (facade_luminance(a) - facade_luminance(b)).abs()
}

// ---------------------------------------------------------------------------
// Geometry: skins, collars, fins, awnings, reveals
// ---------------------------------------------------------------------------

/// Setback tiers of a parcel, mirrored from `geography_cq`'s massing solver.
///
/// `geography_cq::TIER_SCALES` / `TIER_SHARES` are private and this workstream
/// may not edit `geography_cq.rs`, so the tables are pinned here instead: a skin
/// that ignored them would close the setback of every tiered tower.  A change to
/// the massing tables must be mirrored here (the integration note says so), and
/// `tier_tables_match_the_massing_contract` pins the values.
pub const TIER_SCALES: [[f32; 3]; 3] = [[1.0, 0.78, 0.58], [1.0, 0.78, 0.58], [1.0, 0.68, 0.52]];
pub const TIER_SHARES: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.68, 0.32, 0.0], [0.55, 0.30, 0.15]];

/// `(bottom, top, footprint scale)` of every tier of one parcel.
fn tier_bounds(row: &LotRow, base: f32, height: f32) -> Vec<(f32, f32, f32)> {
    let tiers = geography_cq::lot_tiers(row).clamp(1, 3) as usize;
    let scales = TIER_SCALES[tiers - 1];
    let shares = TIER_SHARES[tiers - 1];
    let mut bottom = base;
    let mut out = Vec::with_capacity(tiers);
    for tier in 0..tiers {
        let top = if tier + 1 == tiers {
            base + height
        } else {
            bottom + height * shares[tier]
        };
        if top > bottom + 0.05 {
            out.push((bottom, top, scales[tier]));
        }
        bottom = top;
    }
    out
}

/// Footprint scale of the tier that contains `y`.
fn tier_scale_at(row: &LotRow, base: f32, height: f32, y: f32) -> f32 {
    tier_bounds(row, base, height)
        .into_iter()
        .find(|(bottom, top, _)| y >= *bottom && y <= *top)
        .map_or(1.0, |(_, _, scale)| scale)
}

/// Top of the street-level tier, which is where fins and awnings stop.
fn first_tier_top(row: &LotRow, base: f32, height: f32) -> f32 {
    tier_bounds(row, base, height)
        .first()
        .map_or(base + height, |(_, top, _)| *top)
}

fn corner_radius_m(half: Vec2) -> f32 {
    let min_side = (half.x.min(half.y) * 2.0).max(0.5);
    (min_side * 0.09).clamp(0.45, 2.6)
}

fn corner_segments(_radius: f32) -> usize {
    // The massing spends 3-4 segments per corner; a 0.26 m skin and a 0.3 m
    // collar are thin enough that two read as round and cost a third less.
    2
}

/// World-space rounded footprint ring, outward-offset by `proud`.
///
/// Uses the same solver as the shipped massing
/// ([`massing_proto::round_convex_corners`]) so a skin or collar follows the
/// rounded parcel instead of cutting the corner off.
fn rounded_ring(row: &LotRow, scale: f32, proud: f32) -> Vec<(Vec3, Vec3)> {
    let half_base = Vec2::new(row.size[0], row.size[1]) * 0.5 * scale;
    let half = half_base + Vec2::splat(proud);
    let radius = corner_radius_m(half);
    let segments = corner_segments(corner_radius_m(half_base));
    let corners = [
        Vec2::new(-half.x, -half.y),
        Vec2::new(half.x, -half.y),
        Vec2::new(half.x, half.y),
        Vec2::new(-half.x, half.y),
    ];
    let ring = massing_proto::round_convex_corners(&corners, radius, segments);
    let (sin, cos) = row.yaw_rad.sin_cos();
    let centre = Vec2::new(row.center[0], row.center[1]);
    ring.iter()
        .enumerate()
        .map(|(index, point)| {
            let next = ring[(index + 1) % ring.len()];
            let normal = massing_proto::edge_normal(*point, next);
            let world = Vec3::new(
                centre.x + point.x * cos - point.y * sin,
                0.0,
                centre.y + point.x * sin + point.y * cos,
            );
            let world_normal = Vec3::new(
                normal.x * cos - normal.y * sin,
                0.0,
                normal.x * sin + normal.y * cos,
            );
            (world, world_normal)
        })
        .collect()
}

fn push_quad(out: &mut CpuMesh, corners: [Vec3; 4], normal: Vec3, uv: [[f32; 2]; 4]) {
    let base = out.verts.len() as u32;
    let geo = (corners[1] - corners[0]).cross(corners[3] - corners[0]);
    for (pos, uv) in corners.into_iter().zip(uv) {
        out.verts.push(Vertex {
            pos: pos.into(),
            normal: normal.into(),
            uv,
            tangent: [1.0, 0.0, 0.0, 1.0],
        });
    }
    if geo.dot(normal) < 0.0 {
        out.indices
            .extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);
    } else {
        out.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

/// Wall UVs from the ring station and the height, so a bay lands on a bay.
fn uv_pair(station: f32, y: f32, y0: f32, tile: (f32, f32), phase: f32) -> [f32; 2] {
    [
        (station + phase) / tile.0.max(0.05),
        (y - y0) / tile.1.max(0.05),
    ]
}

/// The recipe skin: a rounded wall offset [`SKIN_PROUD_M`] outside the massing,
/// split into bays that alternate value tone.  Tier 0 extends down to
/// `lot_foot_bottom(row)` so sloped Chongqing hillsides never show a floating
/// skin edge at the downhill corner.
fn push_skin(
    out: &mut CpuMesh,
    row: &LotRow,
    base: f32,
    height: f32,
    bay_m: f32,
    tile: (f32, f32),
    tone: usize,
    phase_flip: bool,
) -> bool {
    let foot = geography_cq::lot_foot_bottom(row).min(base);
    let mut wrote = false;
    for (idx, (y0, y1, scale)) in tier_bounds(row, base, height).into_iter().enumerate() {
        let bottom = if idx == 0 { foot } else { y0 };
        wrote |= push_skin_tier(out, row, bottom, y1, scale, bay_m, tile, tone, phase_flip);
    }
    wrote
}

#[allow(clippy::too_many_arguments)]
fn push_skin_tier(
    out: &mut CpuMesh,
    row: &LotRow,
    y0: f32,
    y1: f32,
    scale: f32,
    bay_m: f32,
    tile: (f32, f32),
    tone: usize,
    phase_flip: bool,
) -> bool {
    if y1 <= y0 + 0.05 {
        return false;
    }
    let ring = rounded_ring(row, scale, SKIN_PROUD_M);
    if ring.len() < 3 {
        return false;
    }
    let before = out.indices.len();
    let n = ring.len();
    let mut station = 0.0f32;
    let phase = if phase_flip { tile.0 * 0.5 } else { 0.0 };
    for i in 0..n {
        let (a, normal) = ring[i];
        let (b, _) = ring[(i + 1) % n];
        let len = ((b.x - a.x).powi(2) + (b.z - a.z).powi(2)).sqrt();
        if len < 1e-4 {
            continue;
        }
        // Only the long faces carry a bay rhythm; a corner arc or a short
        // return is a single quad in tone 0.
        let bays = if len >= bay_m.max(0.5) * 1.5 {
            ((len / bay_m.max(0.5)).ceil() as usize).max(1)
        } else {
            1
        };
        let step = len / bays as f32;
        for bay in 0..bays {
            if bay % 2 != tone {
                continue;
            }
            let s0 = station + step * bay as f32;
            let s1 = s0 + step;
            let p0 = a + Vec3::new(
                (b.x - a.x) / len * (step * bay as f32),
                0.0,
                (b.z - a.z) / len * (step * bay as f32),
            );
            let p1 = a + Vec3::new(
                (b.x - a.x) / len * (step * (bay + 1) as f32),
                0.0,
                (b.z - a.z) / len * (step * (bay + 1) as f32),
            );
            push_quad(
                out,
                [
                    Vec3::new(p0.x, y0, p0.z),
                    Vec3::new(p1.x, y0, p1.z),
                    Vec3::new(p1.x, y1, p1.z),
                    Vec3::new(p0.x, y1, p0.z),
                ],
                normal,
                [
                    uv_pair(s0, y0, y0, tile, phase),
                    uv_pair(s1, y0, y0, tile, phase),
                    uv_pair(s1, y1, y0, tile, phase),
                    uv_pair(s0, y1, y0, tile, phase),
                ],
            );
        }
        station += len;
    }
    out.indices.len() > before
}

/// One proud collar around the whole footprint: outer wall, a top rim back to
/// the skin and (optionally) a bottom rim.
#[allow(clippy::too_many_arguments)]
fn push_collar(
    out: &mut CpuMesh,
    row: &LotRow,
    collar_base: (f32, f32),
    y0: f32,
    y1: f32,
    proud: f32,
    bottom: bool,
    tile: (f32, f32),
) {
    if y1 <= y0 + 0.01 {
        return;
    }
    let scale = tier_scale_at(row, collar_base.0, collar_base.1, y1);
    let outer = rounded_ring(row, scale, proud);
    let inner = rounded_ring(row, scale, SKIN_PROUD_M);
    if outer.len() < 3 || outer.len() != inner.len() {
        return;
    }
    let n = outer.len();
    for i in 0..n {
        let j = (i + 1) % n;
        let (a, normal) = outer[i];
        let (b, _) = outer[j];
        let (ia, _) = inner[i];
        let (ib, _) = inner[j];
        push_quad(
            out,
            [
                Vec3::new(a.x, y0, a.z),
                Vec3::new(b.x, y0, b.z),
                Vec3::new(b.x, y1, b.z),
                Vec3::new(a.x, y1, a.z),
            ],
            normal,
            [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        );
        // Top rim back to the skin so collars never read as hollow from above.
        push_quad(
            out,
            [
                Vec3::new(a.x, y1, a.z),
                Vec3::new(b.x, y1, b.z),
                Vec3::new(ib.x, y1, ib.z),
                Vec3::new(ia.x, y1, ia.z),
            ],
            Vec3::Y,
            [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        );
        if bottom {
            push_quad(
                out,
                [
                    Vec3::new(ib.x, y0, ib.z),
                    Vec3::new(ia.x, y0, ia.z),
                    Vec3::new(a.x, y0, a.z),
                    Vec3::new(b.x, y0, b.z),
                ],
                Vec3::NEG_Y,
                [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            );
        }
    }
}

/// Depth every wall-mounted projection embeds inside the wall plane, metres.
/// Prevents hairline air gaps on rounded corners or sloped streets.
pub const WALL_EMBED_M: f32 = 0.06;

/// One projecting box on a wall plane: fins, awning slabs, AC racks, and
/// entrance portals.  Rear embeds [`WALL_EMBED_M`] into `wall` and emits all
/// visible faces including the top cap so nothing looks hollow or floating.
#[allow(clippy::too_many_arguments)]
fn push_projection(
    out: &mut CpuMesh,
    wall: Vec3,
    tangent: Vec3,
    normal: Vec3,
    width: f32,
    depth: f32,
    y0: f32,
    y1: f32,
    tile: (f32, f32),
) {
    let half = width * 0.5;
    let a = wall - tangent * half - normal * WALL_EMBED_M;
    let b = wall + tangent * half - normal * WALL_EMBED_M;
    let af = wall - tangent * half + normal * depth;
    let bf = wall + tangent * half + normal * depth;
    let (a0, b0) = (Vec3::new(a.x, y0, a.z), Vec3::new(b.x, y0, b.z));
    let (a1, b1) = (Vec3::new(a.x, y1, a.z), Vec3::new(b.x, y1, b.z));
    let (af0, bf0) = (Vec3::new(af.x, y0, af.z), Vec3::new(bf.x, y0, bf.z));
    let (af1, bf1) = (Vec3::new(af.x, y1, af.z), Vec3::new(bf.x, y1, bf.z));
    let uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    push_quad(out, [af0, bf0, bf1, af1], normal, uv);
    push_quad(out, [a0, af0, af1, a1], -tangent, uv);
    push_quad(out, [b0, bf0, bf1, b1], tangent, uv);
    push_quad(out, [af0, bf0, b0, a0], Vec3::NEG_Y, uv);
    push_quad(out, [a1, b1, bf1, af1], Vec3::Y, uv);
    let _ = tile;
}

/// Emits a closed 3D projecting box starting at `z_back` (signed offset along
/// `normal` from `wall`) and ending at `z_front`.  Used for mounting brackets
/// and cantilevered blade-sign cabinets so every sign has a physical, closed
/// steel support reaching straight into the wall.
#[allow(clippy::too_many_arguments)]
fn push_offset_box(
    out: &mut CpuMesh,
    wall: Vec3,
    tangent: Vec3,
    normal: Vec3,
    width: f32,
    z_back: f32,
    z_front: f32,
    y0: f32,
    y1: f32,
) {
    let half = width * 0.5;
    let ab = wall - tangent * half + normal * z_back;
    let bb = wall + tangent * half + normal * z_back;
    let af = wall - tangent * half + normal * z_front;
    let bf = wall + tangent * half + normal * z_front;
    let (ab0, bb0) = (Vec3::new(ab.x, y0, ab.z), Vec3::new(bb.x, y0, bb.z));
    let (ab1, bb1) = (Vec3::new(ab.x, y1, ab.z), Vec3::new(bb.x, y1, bb.z));
    let (af0, bf0) = (Vec3::new(af.x, y0, af.z), Vec3::new(bf.x, y0, bf.z));
    let (af1, bf1) = (Vec3::new(af.x, y1, af.z), Vec3::new(bf.x, y1, bf.z));
    let uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    push_quad(out, [af0, bf0, bf1, af1], normal, uv);
    push_quad(out, [bb0, ab0, ab1, bb1], -normal, uv);
    push_quad(out, [ab0, af0, af1, ab1], -tangent, uv);
    push_quad(out, [bf0, bb0, bb1, bf1], tangent, uv);
    push_quad(out, [af0, bf0, bb0, ab0], Vec3::NEG_Y, uv);
    push_quad(out, [ab1, bb1, bf1, af1], Vec3::Y, uv);
}

/// The four wall planes of a parcel: `(mid point, outward normal, tangent, half
/// length)` for the `+x`, `-x`, `+z` and `-z` local faces.
fn wall_planes(row: &LotRow, y: f32, base: f32, height: f32) -> [(Vec3, Vec3, Vec3, f32); 4] {
    let (sin, cos) = row.yaw_rad.sin_cos();
    let lx = Vec3::new(cos, 0.0, sin);
    let lz = Vec3::new(-sin, 0.0, cos);
    let scale = tier_scale_at(row, base, height, y);
    let half_x = row.size[0] * 0.5 * scale;
    let half_z = row.size[1] * 0.5 * scale;
    let base = Vec3::new(row.center[0], y, row.center[1]);
    [
        (base + lx * half_x, lx, lz, half_z),
        (base - lx * half_x, -lx, lz, half_z),
        (base + lz * half_z, lz, lx, half_x),
        (base - lz * half_z, -lz, lx, half_x),
    ]
}

/// Emits stacked AC condenser / louver box dressing on corridor parcels
/// (Zones 1-4), zero collision, strictly inside `MAX_ACCENT_PROUD_M`, with
/// rear steel mounting frames embedded into the wall plane.
fn push_ac_condensers(
    out: &mut CpuMesh,
    row: &LotRow,
    base: f32,
    height: f32,
    rhythm: &BuildingRhythm,
    hash: u32,
) -> bool {
    if height < 8.0 {
        return false;
    }
    let top_y = (base + height - rhythm.parapet_m.max(1.2) - 1.0)
        .min(first_tier_top(row, base, height) - 1.0);
    let start_y = base + rhythm.awning_y_m.max(3.6) + 1.6;
    if top_y <= start_y + 0.8 {
        return false;
    }
    let planes = wall_planes(row, base, base, height);
    let longest = planes
        .iter()
        .map(|(_, _, _, half)| *half)
        .fold(0.0f32, f32::max);
    let radius = corner_radius_m(Vec2::new(row.size[0], row.size[1]) * 0.5);
    let unit_w = 0.88;
    let unit_h = 0.62;
    let unit_d = 0.42; // well inside MAX_ACCENT_PROUD_M (SKIN_PROUD_M + 1.01)
    let tile = (1.6, 1.6);
    let mut wrote = false;
    let floors = ((top_y - start_y) / 3.4).floor().clamp(1.0, 4.0) as usize;
    for (plane_idx, (wall, normal, tangent, half)) in planes.into_iter().enumerate() {
        // Place primarily on side/secondary walls and occasional front bays.
        if half >= longest - 1e-3 && (hash.wrapping_add(plane_idx as u32) & 1) == 0 {
            continue;
        }
        let usable = (half - radius - 0.6).max(0.0) * 2.0;
        if usable < 2.0 {
            continue;
        }
        let slots = ((usable / 4.0).floor() as usize).clamp(1, 3);
        let step = usable / slots as f32;
        let wall = wall + normal * SKIN_PROUD_M;
        for slot in 0..slots {
            if ((hash as usize).wrapping_add(slot + plane_idx)) % 2 != 0 {
                continue;
            }
            let offset = -half + radius + 0.6 + step * (slot as f32 + 0.5);
            for floor in 0..floors {
                let y0 = start_y + floor as f32 * 3.4;
                if y0 + unit_h > top_y {
                    break;
                }
                let anchor = wall + tangent * offset;
                // Rear steel mounting rail anchored flush into the wall.
                push_offset_box(
                    out,
                    anchor,
                    tangent,
                    normal,
                    unit_w + 0.08,
                    -WALL_EMBED_M,
                    0.06,
                    y0 - 0.04,
                    y0 + 0.05,
                );
                push_projection(
                    out,
                    anchor,
                    tangent,
                    normal,
                    unit_w,
                    unit_d,
                    y0,
                    y0 + unit_h,
                    tile,
                );
                wrote = true;
            }
        }
    }
    wrote
}

/// Emits unmistakably Chongqing CBD layered vertical blade signs and horizontal
/// fascia signboards on corridor buildings (Zones 1-4).
///
/// Every sign is a closed 3D cabinet with physical steel mounting brackets
/// spanning from `-WALL_EMBED_M` inside the wall plane out to the sign body —
/// zero air gap from any camera angle — and stays strictly inside
/// `MAX_ACCENT_PROUD_M`.
fn push_corridor_signage(
    sign_out: &mut CpuMesh,
    bracket_out: &mut CpuMesh,
    row: &LotRow,
    base: f32,
    height: f32,
    rhythm: &BuildingRhythm,
    hash: u32,
) -> bool {
    if height < 7.0 {
        return false;
    }
    let tier_top = first_tier_top(row, base, height);
    let planes = wall_planes(row, base, base, height);
    let radius = corner_radius_m(Vec2::new(row.size[0], row.size[1]) * 0.5);
    let mut wrote = false;

    for (plane_idx, (wall_raw, normal, tangent, half)) in planes.into_iter().enumerate() {
        let usable = (half - radius - 0.5).max(0.0) * 2.0;
        if usable < 3.6 {
            continue;
        }
        let wall = wall_raw + normal * SKIN_PROUD_M;

        // 1. Horizontal fascia signboard above the ground-floor retail band.
        let fascia_y0 = base + rhythm.awning_y_m.max(3.6) + 0.14;
        let fascia_y1 = (fascia_y0 + 1.15).min(tier_top - 0.8);
        if fascia_y1 > fascia_y0 + 0.55 {
            let fascia_w = (usable * 0.72).clamp(3.2, 11.5);
            let fascia_depth = 0.28; // well inside MAX_ACCENT_PROUD_M
            push_offset_box(
                sign_out,
                wall,
                tangent,
                normal,
                fascia_w,
                0.04,
                fascia_depth,
                fascia_y0,
                fascia_y1,
            );
            // Solid steel mounting brackets tying the fascia back into the wall.
            let bracket_count = ((fascia_w / 3.2).round() as usize).clamp(2, 4);
            for bi in 0..bracket_count {
                let frac = if bracket_count == 1 {
                    0.5
                } else {
                    bi as f32 / (bracket_count - 1) as f32
                };
                let bx = (frac - 0.5) * (fascia_w - 0.5);
                push_offset_box(
                    bracket_out,
                    wall + tangent * bx,
                    tangent,
                    normal,
                    0.10,
                    -WALL_EMBED_M,
                    fascia_depth - 0.04,
                    fascia_y0 + 0.08,
                    fascia_y1 - 0.08,
                );
            }
            wrote = true;
        }

        // 2. Layered vertical projecting neon blade signs on street-facing bays.
        let blade_min_y = base + rhythm.awning_y_m.max(3.8) + 0.9;
        let blade_max_y = (base + 15.5).min(tier_top - 1.2);
        if blade_max_y > blade_min_y + 2.4 {
            let slots = ((usable / 5.4).floor() as usize).clamp(1, 3);
            let step = usable / slots as f32;
            let blade_w = 0.24;
            let blade_z0 = 0.14;
            let blade_z1 = 0.76; // 0.76 m proud of skin <= MAX_ACCENT_PROUD_M
            for slot in 0..slots {
                // Alternate placement so signage feels organic, not uniform wallpaper.
                if (hash.wrapping_add((plane_idx * 3 + slot * 5) as u32) % 3) == 2 && slots > 1 {
                    continue;
                }
                let offset = -half + radius + 0.5 + step * (slot as f32 + 0.5);
                let h_var =
                    2.6 + ((hash.wrapping_add((plane_idx + slot) as u32) % 4) as f32) * 0.95;
                let y_off = ((hash.wrapping_add((plane_idx * 7 + slot) as u32) % 3) as f32) * 0.65;
                let y0 = (blade_min_y + y_off).min(blade_max_y - 2.2);
                let y1 = (y0 + h_var).min(blade_max_y);
                if y1 <= y0 + 1.8 {
                    continue;
                }
                let anchor = wall + tangent * offset;
                push_offset_box(
                    sign_out, anchor, tangent, normal, blade_w, blade_z0, blade_z1, y0, y1,
                );
                // Upper and lower steel mounting brackets embedded into the wall.
                for frac in [0.16_f32, 0.84_f32] {
                    let by = y0 + (y1 - y0) * frac;
                    push_offset_box(
                        bracket_out,
                        anchor,
                        tangent,
                        normal,
                        0.08,
                        -WALL_EMBED_M,
                        blade_z0 + 0.06,
                        by - 0.06,
                        by + 0.06,
                    );
                }
                wrote = true;
            }
        }
    }
    wrote
}

/// Emits one material layer of one building.
///
/// `tone` selects which half of the per-bay rhythm this call writes; layers that
/// are not per-bay ignore it and are written once (tone 0).  Returns true when
/// geometry was written.
#[allow(clippy::too_many_arguments)]
pub fn push_layer(
    out: &mut CpuMesh,
    row: &LotRow,
    plan: &FacadePlan,
    base: f32,
    height: f32,
    layer: AccentLayer,
    tone: usize,
) -> bool {
    let Some(recipe) = plan.recipe else {
        return false;
    };
    if !recipe.uses_layer(layer) {
        return false;
    }
    let Some(slot) = accent_slot(recipe, layer, plan.finish) else {
        return false;
    };
    let tile = VARIANT_ASSETS[slot].tile_m;
    let rhythm = plan.rhythm;
    if !layer.per_bay() && tone != 0 {
        return false;
    }
    let form = recipe.form();

    match layer {
        // The wall: one skin per finish, alternating bay value.
        AccentLayer::Skin => push_skin(
            out,
            row,
            base,
            height,
            rhythm.bay_m,
            tile,
            tone,
            plan.bays.uv_phase_flip,
        ),
        AccentLayer::Fin => push_fin(
            out,
            row,
            base,
            height,
            &rhythm,
            plan.bays.depth_jitter_m,
            tile,
            tone,
            form.fin,
        ),
        AccentLayer::Entrance => push_entrance(out, row, base, height, &rhythm, tile),
        AccentLayer::Band => push_band(out, row, base, height, &rhythm, tile),
        AccentLayer::Cap => push_cap(out, row, base, height, &rhythm, tile, form.stepped_cap),
        AccentLayer::Parapet => push_parapet(out, row, base, height, &rhythm, tile),
        AccentLayer::Awning => push_awning(out, row, base, height, &rhythm, tile, tone),
        AccentLayer::Plinth => push_plinth(out, row, base, height, &rhythm, tile),
        AccentLayer::Reveal => push_reveal(out, row, base, height, &rhythm, tile),
    }
}

/// Fins, mullions, granite piers and the shop signage frame.
#[allow(clippy::too_many_arguments)]
fn push_fin(
    out: &mut CpuMesh,
    row: &LotRow,
    base: f32,
    height: f32,
    rhythm: &BuildingRhythm,
    depth_jitter_m: f32,
    tile: (f32, f32),
    tone: usize,
    kind: FinKind,
) -> bool {
    let top = base + height;
    let radius = corner_radius_m(Vec2::new(row.size[0], row.size[1]) * 0.5);
    // (pitch, width, depth, footprint inset, y0, y1, jitter)
    let (pitch, width, depth, inset, y0, y1) = match kind {
        FinKind::None => return false,
        FinKind::Boutique => (
            rhythm.fin_pitch_m,
            rhythm.fin_width_m,
            rhythm.fin_depth_m,
            0.2,
            base + rhythm.plinth_m,
            (top - rhythm.cap_m).min(first_tier_top(row, base, height)),
        ),
        FinKind::Mullion => (
            rhythm.fin_pitch_m,
            rhythm.fin_width_m,
            rhythm.fin_depth_m,
            0.15,
            base + rhythm.plinth_m,
            top - rhythm.cap_m,
        ),
        FinKind::Pier => (
            rhythm.fin_pitch_m,
            rhythm.fin_width_m,
            rhythm.fin_depth_m,
            0.3,
            base + rhythm.plinth_m,
            top - rhythm.parapet_m,
        ),
        FinKind::SignFrame => (
            rhythm.fin_pitch_m,
            rhythm.fin_width_m,
            rhythm.fin_depth_m,
            0.3,
            base + rhythm.awning_y_m.max(3.0),
            base + rhythm.awning_y_m.max(3.0) + 1.7,
        ),
    };
    if pitch < 0.3 || width <= 0.0 || y1 <= y0 + 0.05 {
        return false;
    }
    let mut wrote = false;
    let planes = wall_planes(row, base, base, height);
    let longest = planes
        .iter()
        .map(|(_, _, _, half)| *half)
        .fold(0.0f32, f32::max);
    for (wall, normal, tangent, half) in planes {
        if half < longest - 1e-3 {
            continue;
        }
        let usable = (half - radius - inset).max(0.0) * 2.0;
        if usable < pitch * 2.0 {
            continue;
        }
        let bays = (usable / pitch).floor() as usize;
        if bays == 0 {
            continue;
        }
        let step = usable / bays as f32;
        let wall = wall + normal * SKIN_PROUD_M;
        for bay in 0..bays {
            if bay % 2 != tone {
                continue;
            }
            let offset = -half + radius + inset + step * (bay as f32 + 0.5);
            let jitter = if bay % 4 >= 2 { 0.0 } else { depth_jitter_m };
            push_projection(
                out,
                wall + tangent * offset,
                tangent,
                normal,
                width,
                depth + jitter,
                y0,
                y1,
                tile,
            );
            wrote = true;
        }
    }
    wrote
}

fn push_entrance(
    out: &mut CpuMesh,
    row: &LotRow,
    base: f32,
    height: f32,
    rhythm: &BuildingRhythm,
    tile: (f32, f32),
) -> bool {
    let (wall, normal, tangent, half) = wall_planes(row, base, base, height)
        .into_iter()
        .max_by(|a, b| a.3.total_cmp(&b.3))
        .expect("four wall planes");
    let width = (half * 0.8).clamp(4.0, 14.0);
    let foot = geography_cq::lot_foot_bottom(row).min(base);
    push_projection(
        out,
        wall + normal * SKIN_PROUD_M,
        tangent,
        normal,
        width,
        0.30,
        foot,
        base + rhythm.plinth_m.min(height * 0.4),
        tile,
    );
    true
}

fn push_band(
    out: &mut CpuMesh,
    row: &LotRow,
    base: f32,
    height: f32,
    rhythm: &BuildingRhythm,
    tile: (f32, f32),
) -> bool {
    let y = base + height * rhythm.band_at;
    if rhythm.band_m <= 0.0 {
        return false;
    }
    push_collar(
        out,
        row,
        (base, height),
        y,
        y + rhythm.band_m,
        SKIN_PROUD_M + 0.09,
        false,
        tile,
    );
    true
}

fn push_cap(
    out: &mut CpuMesh,
    row: &LotRow,
    base: f32,
    height: f32,
    rhythm: &BuildingRhythm,
    tile: (f32, f32),
    stepped: bool,
) -> bool {
    let top = base + height;
    if rhythm.cap_m <= 0.0 {
        return false;
    }
    push_collar(
        out,
        row,
        (base, height),
        top - rhythm.cap_m,
        top,
        SKIN_PROUD_M + 0.12,
        true,
        tile,
    );
    if stepped {
        let steps = rhythm.steps.max(1) as f32;
        for step in 1..=rhythm.steps {
            let y = top - rhythm.cap_m + rhythm.cap_m * (step as f32 / (steps + 1.0));
            if y <= base + rhythm.plinth_m {
                continue;
            }
            push_collar(
                out,
                row,
                (base, height),
                y,
                y + 0.5,
                SKIN_PROUD_M + 0.15 + 0.06 * step as f32,
                false,
                tile,
            );
        }
    }
    true
}

fn push_parapet(
    out: &mut CpuMesh,
    row: &LotRow,
    base: f32,
    height: f32,
    rhythm: &BuildingRhythm,
    tile: (f32, f32),
) -> bool {
    if rhythm.parapet_m <= 0.0 {
        return false;
    }
    let top = base + height;
    push_collar(
        out,
        row,
        (base, height),
        top - rhythm.parapet_m,
        top,
        SKIN_PROUD_M + 0.08,
        false,
        tile,
    );
    true
}

fn push_awning(
    out: &mut CpuMesh,
    row: &LotRow,
    base: f32,
    height: f32,
    rhythm: &BuildingRhythm,
    tile: (f32, f32),
    tone: usize,
) -> bool {
    let radius = corner_radius_m(Vec2::new(row.size[0], row.size[1]) * 0.5);
    let mut wrote = false;
    let planes = wall_planes(row, base, base, height);
    let longest = planes
        .iter()
        .map(|(_, _, _, half)| *half)
        .fold(0.0f32, f32::max);
    for (wall, normal, tangent, half) in planes {
        if half < longest - 1e-3 {
            continue;
        }
        let usable = (half - radius - 0.3).max(0.0) * 2.0;
        if usable < rhythm.bay_m * 2.0 {
            continue;
        }
        let bays = (usable / rhythm.bay_m).floor() as usize;
        if bays == 0 {
            continue;
        }
        let pitch = usable / bays as f32;
        let wall = wall + normal * SKIN_PROUD_M;
        for bay in 0..bays {
            if bay % 2 != tone {
                continue;
            }
            let offset = -half + radius + 0.3 + pitch * (bay as f32 + 0.5);
            push_projection(
                out,
                wall + tangent * offset,
                tangent,
                normal,
                (pitch * 0.82).min(4.2),
                0.95,
                base + rhythm.awning_y_m,
                base + rhythm.awning_y_m + 0.09,
                tile,
            );
            wrote = true;
        }
    }
    wrote
}

fn push_plinth(
    out: &mut CpuMesh,
    row: &LotRow,
    base: f32,
    height: f32,
    rhythm: &BuildingRhythm,
    tile: (f32, f32),
) -> bool {
    if rhythm.plinth_m <= 0.0 {
        return false;
    }
    let foot = geography_cq::lot_foot_bottom(row).min(base - 0.04);
    push_collar(
        out,
        row,
        (base, height),
        foot,
        base + rhythm.plinth_m,
        SKIN_PROUD_M + 0.11,
        true,
        tile,
    );
    true
}

fn push_reveal(
    out: &mut CpuMesh,
    row: &LotRow,
    base: f32,
    height: f32,
    rhythm: &BuildingRhythm,
    tile: (f32, f32),
) -> bool {
    if rhythm.reveal_m <= 0.0 {
        return false;
    }
    let top = base + height;
    push_collar(
        out,
        row,
        (base, height),
        top - rhythm.cap_m - rhythm.reveal_m,
        top - rhythm.cap_m,
        SKIN_PROUD_M + 0.07,
        false,
        tile,
    );
    true
}

// ---------------------------------------------------------------------------
// Landmark face geometry
// ---------------------------------------------------------------------------

/// Rhythm of a landmark face: the base recipe's defaults with the face's
/// hand-authored bay, crown, band and plinth overrides.
fn landmark_rhythm(face: &LandmarkFace, row: &LotRow, height: f32) -> BuildingRhythm {
    let facts = lot_facts(row);
    let mut rhythm = building_rhythm(face.base, &facts);
    rhythm.bay_m = face.bay_m;
    rhythm.cap_m = face.cap_m.min(height * 0.18).max(0.0);
    rhythm.plinth_m = face.plinth_m.min(height * 0.30).max(0.0);
    rhythm.band_at = face.band_at;
    rhythm.band_m = if face.bands > 0 { 1.4 } else { 0.0 };
    rhythm.steps = 2;
    rhythm
}

/// Emits one landmark layer into the mesh of its own material slot.
pub fn push_landmark_layer(
    out: &mut CpuMesh,
    row: &LotRow,
    face: &LandmarkFace,
    base: f32,
    height: f32,
    layer: AccentLayer,
    slot: usize,
) -> bool {
    let tile = VARIANT_ASSETS[slot].tile_m;
    let rhythm = landmark_rhythm(face, row, height);
    match layer {
        AccentLayer::Skin => push_skin(out, row, base, height, face.bay_m, tile, 0, false),
        AccentLayer::Fin => push_fin(
            out,
            row,
            base,
            height,
            &rhythm,
            0.0,
            tile,
            0,
            face.base.form().fin,
        ),
        AccentLayer::Entrance => push_entrance(out, row, base, height, &rhythm, tile),
        AccentLayer::Band => {
            if face.bands == 0 {
                return false;
            }
            if face.bands == 1 {
                let y = base + height * face.band_at;
                push_collar(
                    out,
                    row,
                    (base, height),
                    y,
                    y + rhythm.band_m,
                    SKIN_PROUD_M + 0.05,
                    false,
                    tile,
                );
            } else {
                for step in 1..=face.bands {
                    let y = base + height * (step as f32 / (face.bands as f32 + 1.0));
                    push_collar(
                        out,
                        row,
                        (base, height),
                        y,
                        y + 1.2,
                        SKIN_PROUD_M + 0.05,
                        false,
                        tile,
                    );
                }
            }
            true
        }
        AccentLayer::Cap => {
            if face.cap_m <= 0.0 {
                return false;
            }
            push_cap(out, row, base, height, &rhythm, tile, true)
        }
        AccentLayer::Parapet => push_parapet(out, row, base, height, &rhythm, tile),
        AccentLayer::Awning => push_awning(out, row, base, height, &rhythm, tile, 0),
        AccentLayer::Plinth => push_plinth(out, row, base, height, &rhythm, tile),
        AccentLayer::Reveal => push_reveal(out, row, base, height, &rhythm, tile),
    }
}

// ---------------------------------------------------------------------------
// Material registration and draw records
// ---------------------------------------------------------------------------

/// Material ids of [`VARIANT_ASSETS`], in table order.
#[derive(Clone, Debug)]
pub struct VariantMaterialTable {
    pub ids: Vec<usize>,
}

impl VariantMaterialTable {
    /// Material id of an asset slot, or `None` when the table is short (which
    /// means the host forgot to register; the caller skips rather than drawing a
    /// material with the wrong albedo).
    pub fn material_id(&self, slot: usize) -> Option<usize> {
        self.ids.get(slot).copied()
    }
}

/// Registers the forty-two exclusive materials as their own streaming materials.
///
/// Call once, right after the CQ facade materials.  The directories are the baked
/// `cq_fv_*` packs; an absent pack falls back to the declared mean colour and
/// roughness, so the fallback path is a first-class look, not a grey box.
pub fn register_variant_materials(renderer: &mut Renderer) -> VariantMaterialTable {
    let mut ids = Vec::with_capacity(VARIANT_ASSETS.len());
    for asset in VARIANT_ASSETS.iter() {
        let dir = crate::runtime_paths::asset_path(format!("{VARIANT_TEXTURE_ROOT}/{}", asset.id));
        let (fallback, rough, metallic) = asset.fallback;
        let material = PbrMaterial::from_dir_streaming(
            &renderer.ctx.device,
            &renderer.ctx.queue,
            &renderer.mat_layout,
            Some(&dir),
            fallback,
            rough,
            metallic,
            LOW_MIP_SIZE,
        );
        ids.push(renderer.add_streaming_material(material));
    }
    println!(
        "[materials] cq facade variants registered: {} exclusive materials (CC0 manifest {} bytes)",
        ids.len(),
        VARIANT_MANIFEST.len()
    );
    VariantMaterialTable { ids }
}

/// One draw batch of variant geometry.
pub struct VariantBatch {
    pub asset: usize,
    pub label: String,
    pub material_id: usize,
    pub tint: Vec3,
    pub mesh: CpuMesh,
    pub policy: Option<CbdDemolition>,
}

/// Variant batches of one chunk.
pub struct VariantChunk {
    pub cx: i16,
    pub cz: i16,
    pub batches: Vec<VariantBatch>,
    pub buildings: usize,
    /// Parcels that emitted nothing (pinned, or outside the composed core).
    pub skipped: usize,
}

/// Census of one [`build_variants`] call.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VariantReport {
    pub chunks: usize,
    pub buildings: usize,
    pub pinned: usize,
    pub skipped: usize,
    pub batches: usize,
    pub tris: usize,
    /// Building count per recipe, in [`FrontageRecipe::ALL`] order.
    pub per_recipe: [usize; 10],
    /// Batch count per asset slot.
    pub per_asset: Vec<usize>,
    /// Landmark faces emitted (one per matched named building).
    pub landmarks: usize,
    /// High-detail triangles of the custom landmark faces.
    pub landmark_tris: usize,
}

impl VariantReport {
    pub fn summary(&self) -> String {
        format!(
            "{} chunks / {} variant buildings ({} pinned, {} outside core) -> {} batches, {} tris; {}; landmarks {} ({} tris)",
            self.chunks,
            self.buildings,
            self.pinned,
            self.skipped,
            self.batches,
            self.tris,
            FrontageRecipe::ALL
                .iter()
                .zip(self.per_recipe)
                .map(|(recipe, count)| format!("{}={count}", recipe.id()))
                .collect::<Vec<_>>()
                .join(" "),
            self.landmarks,
            self.landmark_tris
        )
    }
}

/// Builds the variant draws for every planned chunk.
///
/// Pure: the chunk plans are only *read*.  A pinned parcel, or one outside
/// [`variant_eligible`], emits nothing, so the shipped massing, its HLOD and the
/// family batches stay byte-identical.
pub fn build_variants(
    plans: &[CityChunkPlan],
    table: &VariantMaterialTable,
) -> (Vec<VariantChunk>, VariantReport) {
    let mut report = VariantReport {
        per_asset: vec![0; VARIANT_ASSETS.len()],
        ..VariantReport::default()
    };
    let mut chunks: Vec<VariantChunk> = Vec::new();
    for plan in plans {
        let Some(chunk) = geography_cq::lots()
            .chunks
            .iter()
            .find(|candidate| candidate.cx == plan.cx && candidate.cz == plan.cz)
        else {
            continue;
        };
        // One mesh per (asset, bay tone, block era, landmark); BTreeMap keeps the
        // batch order stable across reloads.
        let mut meshes: BTreeMap<(usize, usize, usize, bool), CpuMesh> = BTreeMap::new();
        let mut buildings = 0usize;
        let mut skipped = 0usize;
        let mut pinned = 0usize;
        for row in &chunk.lots {
            // Skip Hongyadong (#139, replaced by our custom 12-story 吊脚楼 landmark).
            if row.osm_id == Some(939_578_294) {
                skipped += 1;
                continue;
            }
            // A named landmark takes its custom, individually authored face.
            // Its parcel stays pinned, so the massing and its family batch are
            // untouched; the face only overlays the visible wall.
            if let Some(face) = landmark_face(row.osm_id) {
                let base = geography_cq::lot_base_y(row);
                let height = geography_cq::lot_height(row).max(3.0);
                let era = match face.base {
                    FrontageRecipe::GlassMullion
                    | FrontageRecipe::RibbonSpandrel
                    | FrontageRecipe::BronzeCrown => era_slot(BlockEra::GlassEra),
                    _ => era_slot(BlockEra::TradeEra),
                };
                let mut wrote = false;
                if let Some(slot) = asset_slot(face.skin) {
                    let entry = meshes
                        .entry((slot, 0, era, true))
                        .or_insert_with(|| CpuMesh {
                            verts: Vec::new(),
                            indices: Vec::new(),
                        });
                    wrote |= push_landmark_layer(
                        entry,
                        row,
                        face,
                        base,
                        height,
                        AccentLayer::Skin,
                        slot,
                    );
                }
                for (asset_id, layer) in face.layers {
                    let Some(slot) = asset_slot(asset_id) else {
                        continue;
                    };
                    let entry = meshes
                        .entry((slot, 0, era, true))
                        .or_insert_with(|| CpuMesh {
                            verts: Vec::new(),
                            indices: Vec::new(),
                        });
                    wrote |= push_landmark_layer(entry, row, face, base, height, *layer, slot);
                }
                pinned += 1;
                if wrote {
                    buildings += 1;
                    report.landmarks += 1;
                } else {
                    skipped += 1;
                }
                continue;
            }
            let Some(building) = plan_for(row) else {
                skipped += 1;
                continue;
            };
            let Some(recipe) = building.recipe else {
                pinned += 1;
                skipped += 1;
                continue;
            };
            let base = geography_cq::lot_base_y(row);
            let height = geography_cq::lot_height(row).max(3.0);
            let era = era_slot(building.palette.era);
            let mut wrote = false;
            for layer in AccentLayer::ALL {
                let Some(slot) = accent_slot(recipe, layer, building.finish) else {
                    continue;
                };
                for tone in 0..if layer.per_bay() { 2 } else { 1 } {
                    let entry = meshes
                        .entry((slot, tone, era, false))
                        .or_insert_with(|| CpuMesh {
                            verts: Vec::new(),
                            indices: Vec::new(),
                        });
                    if push_layer(entry, row, &building, base, height, layer, tone) {
                        wrote = true;
                    }
                }
            }
            if wrote {
                buildings += 1;
                report.buildings += 1;
                report.per_recipe[recipe.slot()] += 1;
            }
            // Corridor Chongqing CBD signage (fascia boards + vertical blade
            // signs with steel wall brackets) across all 4 corridor zones.
            if let Some(zone) = corridor_zone(row.center[0], row.center[1]) {
                let facts = lot_facts(row);
                let sign_id = match zone {
                    CorridorZone::MinzuCbd => {
                        if (facts.hash & 1) == 0 {
                            "cq_fv_crown_bronze_lit"
                        } else {
                            "cq_fv_sign_frame_red"
                        }
                    }
                    CorridorZone::LinjiangPlaza | CorridorZone::CangbaiHongyadong => {
                        "cq_fv_sign_frame_red"
                    }
                    CorridorZone::DaijiaxiangWest => "cq_fv_crown_bronze_lit",
                };
                if let (Some(sign_slot), Some(bracket_slot)) =
                    (asset_slot(sign_id), asset_slot("cq_fv_mullion_fin_silver"))
                {
                    let mut sign_mesh = CpuMesh {
                        verts: Vec::new(),
                        indices: Vec::new(),
                    };
                    let mut bracket_mesh = CpuMesh {
                        verts: Vec::new(),
                        indices: Vec::new(),
                    };
                    if push_corridor_signage(
                        &mut sign_mesh,
                        &mut bracket_mesh,
                        row,
                        base,
                        height,
                        &building.rhythm,
                        facts.hash,
                    ) {
                        let sign_entry =
                            meshes
                                .entry((sign_slot, 0, era, false))
                                .or_insert_with(|| CpuMesh {
                                    verts: Vec::new(),
                                    indices: Vec::new(),
                                });
                        let base_v = sign_entry.verts.len() as u32;
                        sign_entry.verts.extend(sign_mesh.verts);
                        sign_entry
                            .indices
                            .extend(sign_mesh.indices.into_iter().map(|i| i + base_v));

                        let br_entry =
                            meshes
                                .entry((bracket_slot, 0, era, false))
                                .or_insert_with(|| CpuMesh {
                                    verts: Vec::new(),
                                    indices: Vec::new(),
                                });
                        let br_base = br_entry.verts.len() as u32;
                        br_entry.verts.extend(bracket_mesh.verts);
                        br_entry
                            .indices
                            .extend(bracket_mesh.indices.into_iter().map(|i| i + br_base));
                    }
                }
            }
            // Stacked AC condenser louver boxes on corridor parcels (Zones 1-4)
            // using the existing mechanical band material slot.
            if corridor_zone(row.center[0], row.center[1]).is_some()
                && matches!(
                    recipe,
                    FrontageRecipe::OlderMixedUse
                        | FrontageRecipe::TiledShopRow
                        | FrontageRecipe::CivicHillside
                        | FrontageRecipe::DepartmentStone
                        | FrontageRecipe::RetailHighRise
                )
            {
                if let Some(mech_slot) = asset_slot("cq_fv_office_mech_band") {
                    let entry =
                        meshes
                            .entry((mech_slot, 0, era, false))
                            .or_insert_with(|| CpuMesh {
                                verts: Vec::new(),
                                indices: Vec::new(),
                            });
                    let facts = lot_facts(row);
                    push_ac_condensers(entry, row, base, height, &building.rhythm, facts.hash);
                }
            }
        }
        let mut batches = Vec::new();
        for ((slot, tone, era, landmark), mesh) in meshes {
            if mesh.indices.is_empty() {
                continue;
            }
            let Some(material_id) = table.material_id(slot) else {
                continue;
            };
            let asset = &VARIANT_ASSETS[slot];
            let tint = if landmark {
                era_bias_index(era)
            } else {
                Vec3::splat(1.0 - BAY_VALUE_STEP * tone as f32) * era_bias_index(era)
            };
            report.batches += 1;
            report.tris += mesh.indices.len() / 3;
            if landmark {
                report.landmark_tris += mesh.indices.len() / 3;
            }
            report.per_asset[slot] += 1;
            batches.push(VariantBatch {
                asset: slot,
                label: format!(
                    "cq_chunk_{}_{}_fv_{}{}{}",
                    plan.cx,
                    plan.cz,
                    asset.id,
                    if tone == 0 { "" } else { "_b" },
                    if landmark { "_lm" } else { "" }
                ),
                material_id,
                tint,
                mesh,
                policy: demolition_for(asset),
            });
        }
        chunks.push(VariantChunk {
            cx: plan.cx,
            cz: plan.cz,
            batches,
            buildings,
            skipped,
        });
        report.pinned += pinned;
        report.skipped += skipped;
    }
    report.chunks = chunks.len();
    (chunks, report)
}

/// Stable index of a block era for the tint bucket.
fn era_slot(era: BlockEra) -> usize {
    match era {
        BlockEra::TradeEra => 0,
        BlockEra::GlassEra => 1,
        BlockEra::MixedEra => 2,
        BlockEra::CivicEra => 3,
    }
}

/// Per-draw value bias of one block era slot.
fn era_bias_index(slot: usize) -> Vec3 {
    match slot {
        0 => era_bias(BlockEra::TradeEra),
        1 => era_bias(BlockEra::GlassEra),
        2 => era_bias(BlockEra::MixedEra),
        _ => era_bias(BlockEra::CivicEra),
    }
}

// ---------------------------------------------------------------------------
// Capture helpers
// ---------------------------------------------------------------------------

/// Composition signature of one parcel, for the capture report and tests.
pub fn composition_key(row: &LotRow) -> String {
    let facts = lot_facts(row);
    match choose_recipe_for_row(row, &facts) {
        RecipeChoice::Pinned(pin) => format!("pinned:{pin}"),
        RecipeChoice::Variant(recipe) => {
            let plan = plan_for(row).expect("eligible parcel has a plan");
            format!(
                "{}:fin{}:bay{:.1}:pitch{:.1}:band{:.2}:cap{:.1}:par{:.1}",
                recipe.id(),
                plan.finish,
                plan.rhythm.bay_m,
                plan.rhythm.fin_pitch_m.max(plan.rhythm.awning_y_m),
                plan.rhythm.band_at,
                plan.rhythm.cap_m,
                plan.rhythm.parapet_m
            )
        }
    }
}

/// The fixed six-building sequence of the facade capture gate.
///
/// Hand-picked the same way [`geography_cq::CQ_SKYLINE`] and `FACADE_DRESSING`
/// are: the north-axis frontage between 解放碑 and 国泰艺术中心, ordered as the
/// capture camera sweeps west to east.  Two of the six are pinned landmarks
/// (时代广场, 金渝) so the capture also proves the pin; the other four are one
/// retail, one civic and two older mixed-use blocks.
pub const SIX_BUILDING_SEQUENCE: [u64; 6] = [
    809713447, // 重庆国泰广场 — retail high-rise
    412612156, // 重庆国泰艺术中心 — civic / hillside
    412612144, // 重庆时代广场 — pinned bronze glass
    439938686, // unnamed mid-rise north-east of the civic block — mixed-use
    439938678, // 金渝大厦 — pinned fin tower
    846586995, // unnamed 89.6 m slab — mixed-use, second finish
];

/// One row of the capture sequence.
#[derive(Clone, Debug)]
pub struct SequenceEntry {
    pub osm_id: u64,
    pub label: String,
    pub center: Vec2,
    pub height_m: f32,
    pub key: String,
    pub pinned: bool,
    pub recipe: Option<FrontageRecipe>,
    pub luminance: f32,
}

/// Resolves [`SIX_BUILDING_SEQUENCE`] against the committed lot document.
pub fn six_building_sequence() -> Vec<SequenceEntry> {
    let rows: Vec<&LotRow> = geography_cq::lots()
        .chunks
        .iter()
        .flat_map(|chunk| chunk.lots.iter())
        .collect();
    SIX_BUILDING_SEQUENCE
        .iter()
        .filter_map(|osm_id| {
            let row = rows.iter().find(|row| row.osm_id == Some(*osm_id))?;
            let facts = lot_facts(row);
            let plan = plan_for(row);
            Some(SequenceEntry {
                osm_id: *osm_id,
                label: if row.name.is_empty() {
                    format!("lot:{}", row.id)
                } else {
                    row.name.clone()
                },
                center: Vec2::from(row.center),
                height_m: geography_cq::lot_height(row),
                key: composition_key(row),
                pinned: matches!(choose_recipe(&facts), RecipeChoice::Pinned(_)),
                recipe: plan.as_ref().and_then(|plan| plan.recipe),
                luminance: plan.as_ref().map_or(0.0, facade_luminance),
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn sequence_rows() -> Vec<&'static LotRow> {
        let rows: Vec<&'static LotRow> = geography_cq::lots()
            .chunks
            .iter()
            .flat_map(|chunk| chunk.lots.iter())
            .collect();
        SIX_BUILDING_SEQUENCE
            .iter()
            .map(|id| {
                *rows
                    .iter()
                    .find(|row| row.osm_id == Some(*id))
                    .unwrap_or_else(|| panic!("sequence id {id} must exist in the lot document"))
            })
            .collect()
    }

    fn table() -> VariantMaterialTable {
        VariantMaterialTable {
            ids: (0..VARIANT_ASSETS.len()).collect(),
        }
    }

    /// Layers each recipe draws; the emission match must agree.
    fn recipe_uses_layer(recipe: FrontageRecipe, layer: AccentLayer) -> bool {
        recipe.uses_layer(layer)
    }

    #[test]
    fn inventory_matches_registered_families() {
        let inventory = gold_route_inventory();
        assert_eq!(inventory.len(), geography_cq::FACADE_FAMILIES.len());
        for (slot, entry) in inventory.iter().enumerate() {
            assert_eq!(entry.family, geography_cq::FACADE_FAMILIES[slot]);
            assert_eq!(entry.uv_repeat_m, geography_cq::FACADE_TILE_UV_M[slot]);
            let (_, rough, metallic) = entry.fallback;
            assert!((0.0..=1.0).contains(&rough), "{} roughness", entry.family);
            assert!((0.0..=1.0).contains(&metallic), "{} metallic", entry.family);
            // No inventory tint may push a family further than 5 %.
            for axis in [entry.tint.x, entry.tint.y, entry.tint.z] {
                assert!(
                    (0.95..=1.05).contains(&axis),
                    "{} tint {axis} outside the ±5 % contract",
                    entry.family
                );
            }
        }
        // The cream family stays in the inventory and stays unpinned.
        let cream = inventory
            .iter()
            .find(|entry| entry.family == CREAM_FAMILY)
            .expect("cream family present");
        assert!(cream.landmark.is_none());
        // The three 解放碑 framing families are pinned and keep tint one.
        for family in [
            "cq_glass_tower_teal",
            "cq_glass_tower_bronze",
            "cq_podium_facets",
        ] {
            let entry = inventory
                .iter()
                .find(|entry| entry.family == family)
                .expect("framing family present");
            assert!(entry.landmark.is_some(), "{family} must be pinned");
            assert_eq!(entry.tint, Vec3::ONE);
        }
    }

    #[test]
    fn every_variant_material_is_exclusive_named_and_has_a_disposition() {
        for asset in VARIANT_ASSETS.iter() {
            assert!(
                asset.id.starts_with("cq_fv_"),
                "{} must use the exclusive cq_fv_ prefix",
                asset.id
            );
            assert!(
                !geography_cq::FACADE_FAMILIES.contains(&asset.id),
                "{} must not shadow a shipped family",
                asset.id
            );
            assert!(
                asset.id != CREAM_FAMILY,
                "the cream family can never be replaced by a variant"
            );
            match asset.demolition {
                VariantDemolition::Facade(family) => {
                    assert!(
                        geography_cq::FACADE_FAMILIES.contains(&family),
                        "{} delegates to unknown family {family}",
                        asset.id
                    );
                    // The delegation must land on a real policy, not the
                    // concrete default that swallows unknown families.
                    let policy = cbd_demolition::for_facade_family(family);
                    assert_ne!(
                        policy.label, "concrete_default",
                        "{} falls through to the default policy via {family}",
                        asset.id
                    );
                }
                VariantDemolition::Dressing => {
                    assert!(
                        demolition_for(asset).is_none(),
                        "{} is dressing but resolves a policy",
                        asset.id
                    );
                }
            }
        }
        // No duplicate ids: one asset, one material slot.
        let mut ids: Vec<&str> = VARIANT_ASSETS.iter().map(|asset| asset.id).collect();
        ids.sort_unstable();
        let unique = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), unique, "variant ids must be unique");
    }

    #[test]
    fn every_new_family_resolves_a_real_demolition_policy() {
        // The explicit v0.2.13 guard: a new surface may delegate to an existing
        // family, but it may never fall through to the catch-all concrete
        // default.  `concrete_default` is a gameplay decision, not a bucket.
        for asset in VARIANT_ASSETS.iter() {
            if let VariantDemolition::Facade(family) = asset.demolition {
                let policy = cbd_demolition::for_facade_family(family);
                assert_ne!(
                    policy.label, "concrete_default",
                    "{} delegates to {family}, which resolves concrete_default",
                    asset.id
                );
            }
        }
        // A landmark face may only name materials that exist and that register.
        for face in LANDMARK_FACES.iter() {
            assert!(
                asset_slot(face.skin).is_some(),
                "{} names missing skin {}",
                face.label,
                face.skin
            );
            for (asset_id, _) in face.layers {
                let slot = asset_slot(asset_id)
                    .unwrap_or_else(|| panic!("{} names missing layer {asset_id}", face.label));
                let asset = &VARIANT_ASSETS[slot];
                if let VariantDemolition::Facade(family) = asset.demolition {
                    assert_ne!(
                        cbd_demolition::for_facade_family(family).label,
                        "concrete_default",
                        "{} layer {asset_id} falls to concrete_default",
                        face.label
                    );
                }
            }
        }
    }

    #[test]
    fn landmark_faces_cover_named_towers_and_stay_inside_the_budget() {
        let rows: Vec<&'static LotRow> = geography_cq::lots()
            .chunks
            .iter()
            .flat_map(|chunk| chunk.lots.iter())
            .collect();
        let mut checked = 0usize;
        for face in LANDMARK_FACES.iter() {
            let row = *rows
                .iter()
                .find(|row| row.osm_id == Some(face.osm_id))
                .unwrap_or_else(|| panic!("landmark {} has no parcel", face.label));
            assert!(
                geography_cq::skyline_tower(row.osm_id).is_some(),
                "{} must be a verified skyline tower",
                face.label
            );
            assert!(matches!(
                choose_recipe(&lot_facts(row)),
                RecipeChoice::Pinned(_)
            ));
            let base = geography_cq::lot_base_y(row);
            let height = geography_cq::lot_height(row).max(3.0);
            let mut mesh = CpuMesh {
                verts: Vec::new(),
                indices: Vec::new(),
            };
            let skin = asset_slot(face.skin).expect("skin in library");
            push_landmark_layer(&mut mesh, row, face, base, height, AccentLayer::Skin, skin);
            for (asset_id, layer) in face.layers {
                let slot = asset_slot(asset_id).expect("layer in library");
                push_landmark_layer(&mut mesh, row, face, base, height, *layer, slot);
            }
            assert!(
                !mesh.verts.is_empty(),
                "{} emitted no landmark geometry",
                face.label
            );
            // Same silhouette contract as the procedural accents.
            let (sin, cos) = row.yaw_rad.sin_cos();
            let half = Vec2::new(row.size[0], row.size[1]) * 0.5;
            for vertex in &mesh.verts {
                let dx = vertex.pos[0] - row.center[0];
                let dz = vertex.pos[2] - row.center[1];
                let local = Vec2::new(dx * cos + dz * sin, -dx * sin + dz * cos);
                let outside = (local.x.abs() - half.x).max(local.y.abs() - half.y);
                assert!(
                    outside <= MAX_ACCENT_PROUD_M + 0.01,
                    "{} accent {outside:.3} m outside its footprint",
                    face.label
                );
            }
            // A landmark face is an overlay, not a new tower: keep each one
            // well under the six-building accent budget so the v0.2.12 render
            // budget is not regressed.
            assert!(
                mesh.verts.len() < 6_000,
                "{} landmark face is {} vertices",
                face.label,
                mesh.verts.len()
            );
            checked += 1;
        }
        assert_eq!(checked, LANDMARK_FACES.len());
        assert!(checked >= 6, "the named landmark set must stay complete");
    }

    #[test]
    fn composed_core_shows_a_materially_wider_library() {
        // The owner complaint was that the CBD read as a handful of repeated
        // facades.  Count what a walk through the composed core actually sees:
        // at least eight of the ten recipes and a broad spread of compositions.
        let mut recipes: Vec<&str> = Vec::new();
        let mut keys: Vec<String> = Vec::new();
        for chunk in &geography_cq::lots().chunks {
            for row in &chunk.lots {
                if !variant_eligible(row) {
                    continue;
                }
                let facts = lot_facts(row);
                let RecipeChoice::Variant(recipe) = choose_recipe(&facts) else {
                    continue;
                };
                recipes.push(recipe.id());
                keys.push(composition_key(row));
            }
        }
        recipes.sort_unstable();
        recipes.dedup();
        keys.sort_unstable();
        keys.dedup();
        println!(
            "DIVERSITY recipes = {} / {}  compositions = {}",
            recipes.len(),
            FrontageRecipe::ALL.len(),
            keys.len()
        );
        assert!(
            recipes.len() >= 8,
            "the composed core must show at least eight recipes, got {recipes:?}"
        );
        assert!(
            keys.len() >= 30,
            "the composed core must show at least 30 distinct compositions, got {}",
            keys.len()
        );
    }

    #[test]
    fn every_recipe_has_a_complete_layer_set() {
        for recipe in FrontageRecipe::ALL {
            for layer in AccentLayer::ALL {
                if !recipe_uses_layer(recipe, layer) {
                    continue;
                }
                assert!(
                    accent_slot(recipe, layer, 0).is_some(),
                    "{} has no {} material",
                    recipe.id(),
                    layer.id()
                );
            }
            // Every finish must resolve every drawn layer, so a building can
            // never fall back to an untextured slot.
            for finish in 0..3u8 {
                for layer in AccentLayer::ALL {
                    if recipe_uses_layer(recipe, layer) {
                        assert!(
                            accent_slot(recipe, layer, finish).is_some(),
                            "{} finish {finish} misses {}",
                            recipe.id(),
                            layer.id()
                        );
                    }
                }
            }
            // Two skin finishes per recipe is what makes neighbours separate.
            assert!(
                layer_assets(recipe, AccentLayer::Skin).len() >= 3,
                "{} needs three skin finishes so a same-recipe cluster can separate",
                recipe.id()
            );
        }
    }

    #[test]
    fn recipe_is_stable_across_calls_and_reloads() {
        for row in sequence_rows() {
            let first = choose_recipe(&lot_facts(row));
            for _ in 0..8 {
                assert_eq!(first, choose_recipe(&lot_facts(row)));
            }
            let plan = plan_for(row).expect("sequence parcel is inside the composed core");
            let again = plan_for(row).expect("plan is stable");
            assert_eq!(plan.finish, again.finish);
            assert_eq!(plan.rhythm, again.rhythm);
            assert_eq!(plan.bays, again.bays);
            assert_eq!(composition_key(row), composition_key(row));
        }
        // The whole schedule is a pure function of the committed document.
        let first = finish_schedule().clone();
        assert_eq!(&first, finish_schedule());
    }

    #[test]
    fn recipes_respond_to_district_use_and_band() {
        let base = LotFacts {
            district: District::Jiefangbei,
            use_: LotUse::Office,
            band: HeightBand::Tower,
            height_m: 120.0,
            hash: 0,
            pin: None,
        };
        assert_eq!(
            choose_recipe(&base),
            RecipeChoice::Variant(FrontageRecipe::Office)
        );
        // District moves the same use/band to the hillside palette.
        let hillside = LotFacts {
            district: District::Hongyadong,
            ..base
        };
        assert_eq!(
            choose_recipe(&hillside),
            RecipeChoice::Variant(FrontageRecipe::CivicHillside)
        );
        // Use moves retail at podium height to the retail recipe.
        let retail = LotFacts {
            use_: LotUse::Retail,
            band: HeightBand::Podium,
            height_m: 18.0,
            ..base
        };
        assert_eq!(
            choose_recipe(&retail),
            RecipeChoice::Variant(FrontageRecipe::RetailHighRise)
        );
        // Band moves mixed-use from retail to older mixed-use to office.
        let mut mixed = LotFacts {
            use_: LotUse::MixedUse,
            band: HeightBand::Podium,
            height_m: 18.0,
            ..base
        };
        assert_eq!(
            choose_recipe(&mixed),
            RecipeChoice::Variant(FrontageRecipe::RetailHighRise)
        );
        mixed.band = HeightBand::MidRise;
        mixed.height_m = 60.0;
        assert_eq!(
            choose_recipe(&mixed),
            RecipeChoice::Variant(FrontageRecipe::OlderMixedUse)
        );
        mixed.band = HeightBand::Tower;
        mixed.height_m = 140.0;
        assert_eq!(
            choose_recipe(&mixed),
            RecipeChoice::Variant(FrontageRecipe::Office)
        );
        // A civic parcel is civic at any band.
        let civic = LotFacts {
            use_: LotUse::Civic,
            ..base
        };
        assert_eq!(
            choose_recipe(&civic),
            RecipeChoice::Variant(FrontageRecipe::CivicHillside)
        );
        // A pinned parcel never reaches the table at all.
        let pinned = LotFacts {
            pin: Some("test"),
            ..base
        };
        assert_eq!(choose_recipe(&pinned), RecipeChoice::Pinned("test"));
    }

    #[test]
    fn pinned_landmarks_and_sightline_never_take_a_variant() {
        let mut pinned = 0;
        for chunk in &geography_cq::lots().chunks {
            for row in &chunk.lots {
                let facts = lot_facts(row);
                if geography_cq::skyline_tower(row.osm_id).is_some() {
                    pinned += 1;
                    assert!(matches!(choose_recipe(&facts), RecipeChoice::Pinned(_)));
                    if let Some(plan) = plan_for(row) {
                        assert!(plan.recipe.is_none(), "{} took a variant", row.name);
                        assert_eq!(
                            composition_key(row),
                            format!("pinned:{}", facts.pin.unwrap())
                        );
                    }
                }
            }
        }
        assert!(pinned >= 10, "the verified skyline table must stay pinned");
        // The sightline is a real corridor: a point on the axis is inside, a
        // point behind the monument is not.
        assert!(MONUMENT_SIGHTLINE.contains(
            MONUMENT_SIGHTLINE.origin + MONUMENT_SIGHTLINE.direction * 100.0,
            4.0
        ));
        assert!(!MONUMENT_SIGHTLINE.contains(
            MONUMENT_SIGHTLINE.origin - MONUMENT_SIGHTLINE.direction * 100.0,
            4.0
        ));
    }

    impl FacadePlan {
        fn batches_are_empty(&self) -> bool {
            self.recipe.is_none()
        }
    }

    #[test]
    fn six_building_sequence_meets_the_composition_gate() {
        let rows = sequence_rows();
        assert_eq!(
            rows.len(),
            6,
            "the capture sequence must resolve six parcels"
        );
        let entries = six_building_sequence();
        assert_eq!(entries.len(), 6);
        // Neighbouring entries never repeat a composition...
        for pair in entries.windows(2) {
            assert_ne!(
                pair[0].key, pair[1].key,
                "neighbouring blocks share a composition: {}",
                pair[0].label
            );
        }
        // ...and the sequence as a whole shows at least four distinct ones.
        let mut keys: Vec<&str> = entries.iter().map(|entry| entry.key.as_str()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert!(
            keys.len() >= 4,
            "six buildings must show at least four compositions, got {keys:?}"
        );
        // Three different recipes across the sequence prove the palette is not
        // one look.
        let mut recipes: Vec<&str> = entries
            .iter()
            .filter_map(|entry| entry.recipe.map(|recipe| recipe.id()))
            .collect();
        recipes.sort_unstable();
        recipes.dedup();
        assert!(
            recipes.len() >= 3,
            "the sequence must mix at least three variant recipes, got {recipes:?}"
        );
        // Adjacent buildings separate in greyscale, not only in hue.
        for pair in entries.windows(2) {
            let gap = (pair[0].luminance - pair[1].luminance).abs();
            assert!(
                gap >= 0.02,
                "{} -> {} only differs by {gap:.4} luminance",
                pair[0].label,
                pair[1].label
            );
        }
        // And the sequence is reproducible, not a lucky hash draw.
        let again = six_building_sequence();
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.key.clone())
                .collect::<Vec<_>>(),
            again
                .iter()
                .map(|entry| entry.key.clone())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn adjacent_buildings_separate_in_greyscale() {
        // Each composed parcel must read apart from its nearest composed
        // neighbour in black and white; the finish schedule is what guarantees
        // it.  Coincident lots (the document carries a podium and a tower record
        // for the same OSM footprint) are one building and are skipped.
        let mut rows: Vec<&LotRow> = geography_cq::lots()
            .chunks
            .iter()
            .flat_map(|chunk| chunk.lots.iter())
            .collect();
        rows.sort_by_key(|row| (row.center[0].to_bits(), row.center[1].to_bits(), row.id));
        let mut checked = 0usize;
        let mut worst = f32::MAX;
        for (index, a) in rows.iter().enumerate() {
            let Some(plan_a) = plan_for(a) else { continue };
            if plan_a.recipe.is_none() {
                continue;
            }
            let centre_a = Vec2::from(a.center);
            let nearest = rows
                .iter()
                .enumerate()
                .filter(|(other_index, other)| *other_index != index)
                .filter_map(|(_, other)| {
                    let distance = Vec2::from(other.center).distance(centre_a);
                    if distance > NEIGHBOUR_SEPARATION_M || distance < 2.0 {
                        return None;
                    }
                    plan_for(other)
                        .filter(|plan| plan.recipe.is_some())
                        .map(|plan| (distance, plan, *other))
                })
                .min_by(|x, y| x.0.total_cmp(&y.0));
            let Some((distance, plan_b, other)) = nearest else {
                continue;
            };
            checked += 1;
            let luminance = greyscale_gap(&plan_a, &plan_b);
            worst = worst.min(luminance);
            assert!(
                luminance >= 0.02,
                "{} and {} are {:.1} m apart, luminance gap {luminance:.4} ({:?} vs {:?})",
                a.name,
                other.name,
                distance,
                composition_key(a),
                composition_key(other)
            );
        }
        assert!(checked > 20, "the composed core must have neighbours");
        assert!(worst >= 0.02);
    }

    #[test]
    fn bay_variation_is_restrained_and_hueless() {
        for chunk in &geography_cq::lots().chunks {
            for row in &chunk.lots {
                let Some(plan) = plan_for(row) else {
                    continue;
                };
                let facts = lot_facts(row);
                let bays = bay_variation(&facts);
                for tone in 0..2 {
                    let tint = bay_tint(&bays, tone);
                    // Pure value: no channel may move relative to another.
                    assert!((tint.x - tint.y).abs() < 1e-6 && (tint.y - tint.z).abs() < 1e-6);
                    assert!((1.0 - BAY_VALUE_STEP - 1e-6..=1.0 + 1e-6).contains(&tint.x));
                }
                let block = plan.palette.tint_bias;
                for axis in [block.x, block.y, block.z] {
                    assert!(
                        (0.97..=1.03).contains(&axis),
                        "block tint {axis} must stay inside ±3 %"
                    );
                }
                assert!(bays.depth_jitter_m <= 0.03);
            }
        }
    }

    #[test]
    fn accents_stay_inside_the_silhouette_budget() {
        let mut total = 0usize;
        for row in sequence_rows() {
            let Some(plan) = plan_for(row) else {
                continue;
            };
            let mut mesh = CpuMesh {
                verts: Vec::new(),
                indices: Vec::new(),
            };
            let base = geography_cq::lot_base_y(row);
            let height = geography_cq::lot_height(row);
            for layer in AccentLayer::ALL {
                push_layer(&mut mesh, row, &plan, base, height, layer, 0);
            }
            total += mesh.verts.len();
            // Nothing may stand further than the proud budget outside the
            // parcel's own rectangle (corners included).
            let (sin, cos) = row.yaw_rad.sin_cos();
            let half = Vec2::new(row.size[0], row.size[1]) * 0.5;
            for vertex in &mesh.verts {
                let dx = vertex.pos[0] - row.center[0];
                let dz = vertex.pos[2] - row.center[1];
                let local = Vec2::new(dx * cos + dz * sin, -dx * sin + dz * cos);
                let outside = (local.x.abs() - half.x).max(local.y.abs() - half.y);
                assert!(
                    outside <= MAX_ACCENT_PROUD_M + 0.01,
                    "accent {outside:.3} m outside the footprint of {}",
                    row.name
                );
            }
        }
        assert!(total > 0, "the sequence must emit geometry");
        assert!(total < 12_000, "accent budget blown: {total} vertices");
    }

    #[test]
    fn build_variants_is_pure_and_idempotent() {
        let plans = geography_cq::chunk_plans();
        let before = plans
            .iter()
            .map(|plan| {
                (
                    plan.cx,
                    plan.cz,
                    plan.mesh.high_tris(),
                    plan.mesh.hlod_tris(),
                )
            })
            .collect::<Vec<_>>();
        let (first, report_a) = build_variants(&plans, &table());
        let after = plans
            .iter()
            .map(|plan| {
                (
                    plan.cx,
                    plan.cz,
                    plan.mesh.high_tris(),
                    plan.mesh.hlod_tris(),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            before, after,
            "build_variants must not touch the chunk plans"
        );
        let (second, report_b) = build_variants(&plans, &table());
        assert_eq!(report_a, report_b, "two builds must report the same census");
        assert!(
            report_a.buildings > 0,
            "the composed core must produce variants"
        );
        assert_eq!(report_a.batches, report_b.batches);
        let digest = |chunks: &[VariantChunk]| {
            let mut bytes = Vec::new();
            for chunk in chunks {
                for batch in &chunk.batches {
                    for vertex in &batch.mesh.verts {
                        for value in vertex.pos.iter().chain(vertex.normal.iter()) {
                            bytes.extend_from_slice(&value.to_bits().to_le_bytes());
                        }
                    }
                }
            }
            bytes
        };
        assert_eq!(digest(&first), digest(&second));
        // Every batch names a real material slot and a policy or dressing.
        for chunk in &first {
            for batch in &chunk.batches {
                assert!(batch.material_id < VARIANT_ASSETS.len());
                assert!(!batch.mesh.verts.is_empty());
                let asset = &VARIANT_ASSETS[batch.asset];
                assert_eq!(
                    batch.policy.is_some(),
                    !matches!(asset.demolition, VariantDemolition::Dressing)
                );
            }
        }
    }

    #[test]
    fn capture_gate_report() {
        // Prints the numbers the capture report quotes, and fails if any of the
        // gate conditions regress.
        let entries = six_building_sequence();
        println!("GATE six-building sequence (north axis, west to east):");
        for entry in &entries {
            println!(
                "GATE  {:>12} {:>18} {:>6.1} m  {:<8} lum {:.3}  {}",
                entry.osm_id,
                entry.label,
                entry.height_m,
                entry.recipe.map_or("pinned", |recipe| recipe.id()),
                entry.luminance,
                entry.key
            );
        }
        let mut keys: Vec<&str> = entries.iter().map(|entry| entry.key.as_str()).collect();
        keys.sort_unstable();
        keys.dedup();
        let mut recipes: Vec<&str> = entries
            .iter()
            .filter_map(|entry| entry.recipe.map(|recipe| recipe.id()))
            .collect();
        recipes.sort_unstable();
        recipes.dedup();
        println!(
            "GATE distinct compositions = {} / recipes = {}",
            keys.len(),
            recipes.len()
        );
        for pair in entries.windows(2) {
            println!(
                "GATE adjacent gap {:.3}  {} -> {}",
                (pair[0].luminance - pair[1].luminance).abs(),
                pair[0].label,
                pair[1].label
            );
        }
        assert!(keys.len() >= 4);
        assert!(recipes.len() >= 3);
        for pair in entries.windows(2) {
            assert!((pair[0].luminance - pair[1].luminance).abs() >= 0.02);
        }

        let plans = geography_cq::chunk_plans();
        let baseline_high: usize = plans.iter().map(|plan| plan.mesh.high_tris()).sum();
        let baseline_hlod: usize = plans.iter().map(|plan| plan.mesh.hlod_tris()).sum();
        let (chunks, report) = build_variants(&plans, &table());
        println!("CENSUS {}", report.summary());
        println!(
            "CENSUS baseline high_tris = {baseline_high}, hlod_tris = {baseline_hlod}; variant tris = {} ({:.1} % of high)",
            report.tris,
            100.0 * report.tris as f32 / baseline_high.max(1) as f32
        );
        println!(
            "CENSUS hlod untouched = {}",
            plans
                .iter()
                .map(|plan| plan.mesh.hlod_tris())
                .sum::<usize>()
                == baseline_hlod
        );
        let empty = chunks
            .iter()
            .filter(|chunk| chunk.batches.is_empty())
            .count();
        println!("CENSUS chunks without variants = {empty}");
        assert!(report.buildings > 20, "the composed core must be populated");
        assert_eq!(
            plans
                .iter()
                .map(|plan| plan.mesh.hlod_tris())
                .sum::<usize>(),
            baseline_hlod,
            "the far HLOD must stay untouched"
        );
        // Batches are bounded: at most two tones per material per chunk.
        for chunk in &chunks {
            assert!(chunk.batches.len() <= VARIANT_ASSETS.len() * 2);
        }
    }

    #[test]
    fn tier_tables_match_the_massing_contract() {
        // Pinned copy of `geography_cq::TIER_SCALES` / `TIER_SHARES` (private).
        // If the massing changes these, this test and the skin both need the new
        // numbers, otherwise a skin would close a setback.
        assert_eq!(TIER_SCALES[0], [1.0, 0.78, 0.58]);
        assert_eq!(TIER_SCALES[1], [1.0, 0.78, 0.58]);
        assert_eq!(TIER_SCALES[2], [1.0, 0.68, 0.52]);
        assert_eq!(TIER_SHARES[0], [1.0, 0.0, 0.0]);
        assert_eq!(TIER_SHARES[1], [0.68, 0.32, 0.0]);
        assert_eq!(TIER_SHARES[2], [0.55, 0.30, 0.15]);
        // Every tier stack ends exactly at the roof.
        for chunk in &geography_cq::lots().chunks {
            for row in &chunk.lots {
                let base = geography_cq::lot_base_y(row);
                let height = geography_cq::lot_height(row);
                let bounds = tier_bounds(row, base, height);
                assert!(!bounds.is_empty());
                assert!((bounds[0].0 - base).abs() < 1e-3);
                assert!((bounds[bounds.len() - 1].1 - (base + height)).abs() < 1e-3);
                for pair in bounds.windows(2) {
                    assert!(
                        (pair[0].1 - pair[1].0).abs() < 1e-3,
                        "tier stacks must join"
                    );
                }
            }
        }
    }

    #[test]
    fn skin_follows_tier_setbacks() {
        let mut checked = 0usize;
        for chunk in &geography_cq::lots().chunks {
            for row in &chunk.lots {
                if geography_cq::lot_tiers(row) < 2 {
                    continue;
                }
                let Some(plan) = plan_for(row) else {
                    continue;
                };
                if plan.recipe.is_none() {
                    continue;
                }
                let base = geography_cq::lot_base_y(row);
                let height = geography_cq::lot_height(row);
                let first_top = first_tier_top(row, base, height);
                let mut mesh = CpuMesh {
                    verts: Vec::new(),
                    indices: Vec::new(),
                };
                push_layer(&mut mesh, row, &plan, base, height, AccentLayer::Skin, 0);
                push_layer(&mut mesh, row, &plan, base, height, AccentLayer::Skin, 1);
                let (sin, cos) = row.yaw_rad.sin_cos();
                let mut lower = 0.0f32;
                let mut upper = 0.0f32;
                for vertex in &mesh.verts {
                    let dx = vertex.pos[0] - row.center[0];
                    let dz = vertex.pos[2] - row.center[1];
                    let extent = (dx * cos + dz * sin)
                        .abs()
                        .max((-dx * sin + dz * cos).abs());
                    if vertex.pos[1] <= first_top + 0.01 {
                        lower = lower.max(extent);
                    } else {
                        upper = upper.max(extent);
                    }
                }
                assert!(lower > 0.0, "tiered skin must emit the street tier");
                if upper > 0.0 {
                    checked += 1;
                    assert!(
                        upper < lower - 0.5,
                        "{} skin closes its setback: {upper:.2} vs {lower:.2}",
                        row.name
                    );
                }
            }
        }
        assert!(
            checked > 0,
            "the slice must contain a tiered composed tower"
        );
    }

    #[test]
    fn variant_manifest_matches_the_library() {
        let manifest: serde_json::Value =
            serde_json::from_str(VARIANT_MANIFEST).expect("variant manifest is valid JSON");
        let families = manifest["families"]
            .as_array()
            .expect("manifest carries families");
        assert_eq!(families.len(), VARIANT_ASSETS.len());
        for asset in VARIANT_ASSETS.iter() {
            let record = families
                .iter()
                .find(|record| record["id"] == asset.id)
                .unwrap_or_else(|| panic!("{} missing from the manifest", asset.id));
            assert_eq!(record["license"], "CC0-1.0");
            assert_eq!(record["layer"], asset.layer.id());
            // Every family records the real building/style it is grounded in.
            assert!(
                record["source_building"]
                    .as_str()
                    .is_some_and(|value| !value.is_empty()),
                "{} has no source_building",
                asset.id
            );
            assert!(
                record["style"]
                    .as_str()
                    .is_some_and(|value| !value.is_empty()),
                "{} has no style",
                asset.id
            );
            let files = record["files"].as_object().expect("file digests");
            for name in ["albedo.jpg", "normal.jpg", "rough.jpg"] {
                let digest = files[name]["sha256"].as_str().expect("sha256");
                assert_eq!(digest.len(), 64, "{} {name} digest", asset.id);
            }
            let tile_u = record["metres_per_tile"].as_f64().expect("tile u") as f32;
            let tile_v = record["metres_per_tile_v"].as_f64().expect("tile v") as f32;
            assert!(
                (tile_u - asset.tile_m.0).abs() < 1e-4,
                "{} tile u",
                asset.id
            );
            assert!(
                (tile_v - asset.tile_m.1).abs() < 1e-4,
                "{} tile v",
                asset.id
            );
            let rgb = record["fallback"]["rgb"].as_array().expect("fallback rgb");
            let declared = Vec3::new(
                rgb[0].as_f64().unwrap() as f32,
                rgb[1].as_f64().unwrap() as f32,
                rgb[2].as_f64().unwrap() as f32,
            );
            assert!(
                (declared - asset.fallback.0).length() < 1e-3,
                "{} fallback drifted from the bake",
                asset.id
            );
        }
        // Every landmark face's skin and layers are manifest families.
        for face in LANDMARK_FACES.iter() {
            for id in std::iter::once(face.skin).chain(face.layers.iter().map(|(id, _)| *id)) {
                assert!(
                    families.iter().any(|record| record["id"] == id),
                    "{} references {id}, which has no bake record",
                    face.label
                );
            }
        }
    }

    #[test]
    fn variant_assets_are_shipped_on_disk() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(VARIANT_TEXTURE_ROOT);
        for asset in VARIANT_ASSETS.iter() {
            let dir = root.join(asset.id);
            assert!(dir.is_dir(), "missing variant pack {}", dir.display());
            for name in ["albedo.jpg", "normal.jpg", "rough.jpg", "roughness.jpg"] {
                assert!(dir.join(name).is_file(), "{} missing {name}", asset.id);
            }
        }
    }

    #[test]
    fn corridor_zones_and_ac_condensers_stay_in_bounds() {
        assert_eq!(corridor_zone(388.1, 647.6), Some(CorridorZone::MinzuCbd));
        assert_eq!(
            corridor_zone(523.3, 317.4),
            Some(CorridorZone::LinjiangPlaza)
        );
        assert_eq!(
            corridor_zone(449.0, 255.5),
            Some(CorridorZone::DaijiaxiangWest)
        );
        assert_eq!(
            corridor_zone(544.8, 198.0),
            Some(CorridorZone::CangbaiHongyadong)
        );
        assert_eq!(corridor_zone(120.0, 60.0), None);

        let mut emitted = 0usize;
        for chunk in &geography_cq::lots().chunks {
            for row in &chunk.lots {
                if !matches!(
                    corridor_zone(row.center[0], row.center[1]),
                    Some(
                        CorridorZone::LinjiangPlaza
                            | CorridorZone::DaijiaxiangWest
                            | CorridorZone::CangbaiHongyadong
                    )
                ) {
                    continue;
                }
                let Some(plan) = plan_for(row) else { continue };
                if plan.recipe.is_none() {
                    continue;
                }
                let base = geography_cq::lot_base_y(row);
                let height = geography_cq::lot_height(row).max(3.0);
                let mut mesh = CpuMesh {
                    verts: Vec::new(),
                    indices: Vec::new(),
                };
                let facts = lot_facts(row);
                if push_ac_condensers(&mut mesh, row, base, height, &plan.rhythm, facts.hash) {
                    emitted += 1;
                    let (sin, cos) = row.yaw_rad.sin_cos();
                    let half = Vec2::new(row.size[0], row.size[1]) * 0.5;
                    for vertex in &mesh.verts {
                        let dx = vertex.pos[0] - row.center[0];
                        let dz = vertex.pos[2] - row.center[1];
                        let local = Vec2::new(dx * cos + dz * sin, -dx * sin + dz * cos);
                        let outside = (local.x.abs() - half.x).max(local.y.abs() - half.y);
                        assert!(
                            outside <= MAX_ACCENT_PROUD_M + 0.01,
                            "AC condenser {outside:.3} m outside footprint of {}",
                            row.name
                        );
                    }
                }
            }
        }
        assert!(
            emitted > 0,
            "expected AC condenser accents in corridor Zones 2-4"
        );
    }

    #[test]
    fn corridor_signage_and_ac_units_attach_flush_to_walls() {
        let mut signed_by_zone = [0usize; 4];
        let mut checked_brackets = 0usize;
        let mut checked_ac = 0usize;
        let mut checked_skirts = 0usize;

        for chunk in &geography_cq::lots().chunks {
            for row in &chunk.lots {
                let Some(zone) = corridor_zone(row.center[0], row.center[1]) else {
                    continue;
                };
                let Some(plan) = plan_for(row) else { continue };
                let Some(_recipe) = plan.recipe else { continue };
                let base = geography_cq::lot_base_y(row);
                let foot = geography_cq::lot_foot_bottom(row).min(base - 0.04);
                let height = geography_cq::lot_height(row).max(3.0);
                let facts = lot_facts(row);
                let (sin, cos) = row.yaw_rad.sin_cos();
                let half = Vec2::new(row.size[0], row.size[1]) * 0.5;
                let skin_half = half + Vec2::splat(SKIN_PROUD_M);

                // (a) Verify signage brackets embed flush into the wall plane
                // (at least one vertex inside skin_half + 0.02 m).
                let mut sign_mesh = CpuMesh {
                    verts: Vec::new(),
                    indices: Vec::new(),
                };
                let mut bracket_mesh = CpuMesh {
                    verts: Vec::new(),
                    indices: Vec::new(),
                };
                if push_corridor_signage(
                    &mut sign_mesh,
                    &mut bracket_mesh,
                    row,
                    base,
                    height,
                    &plan.rhythm,
                    facts.hash,
                ) {
                    let zi = match zone {
                        CorridorZone::MinzuCbd => 0,
                        CorridorZone::LinjiangPlaza => 1,
                        CorridorZone::DaijiaxiangWest => 2,
                        CorridorZone::CangbaiHongyadong => 3,
                    };
                    signed_by_zone[zi] += 1;
                    assert!(
                        !bracket_mesh.verts.is_empty(),
                        "corridor signage on {} must emit steel mounting brackets",
                        row.name
                    );
                    let mut min_proud = f32::MAX;
                    let mut max_outside = f32::NEG_INFINITY;
                    for vertex in bracket_mesh.verts.iter().chain(sign_mesh.verts.iter()) {
                        let dx = vertex.pos[0] - row.center[0];
                        let dz = vertex.pos[2] - row.center[1];
                        let local = Vec2::new(dx * cos + dz * sin, -dx * sin + dz * cos);
                        let outside = (local.x.abs() - half.x).max(local.y.abs() - half.y);
                        max_outside = max_outside.max(outside);
                    }
                    for vertex in &bracket_mesh.verts {
                        let dx = vertex.pos[0] - row.center[0];
                        let dz = vertex.pos[2] - row.center[1];
                        let local = Vec2::new(dx * cos + dz * sin, -dx * sin + dz * cos);
                        let proud_of_skin =
                            (local.x.abs() - skin_half.x).max(local.y.abs() - skin_half.y);
                        min_proud = min_proud.min(proud_of_skin);
                    }
                    assert!(
                        min_proud <= 0.02,
                        "sign bracket on {} floats {min_proud:.3} m from skin wall",
                        row.name
                    );
                    assert!(
                        max_outside <= MAX_ACCENT_PROUD_M + 0.01,
                        "signage on {} exceeds MAX_ACCENT_PROUD_M ({max_outside:.3})",
                        row.name
                    );
                    checked_brackets += 1;
                }

                // (b) Verify AC condenser rear rails embed into the wall plane.
                let mut ac_mesh = CpuMesh {
                    verts: Vec::new(),
                    indices: Vec::new(),
                };
                if push_ac_condensers(&mut ac_mesh, row, base, height, &plan.rhythm, facts.hash) {
                    let mut min_proud = f32::MAX;
                    for vertex in &ac_mesh.verts {
                        let dx = vertex.pos[0] - row.center[0];
                        let dz = vertex.pos[2] - row.center[1];
                        let local = Vec2::new(dx * cos + dz * sin, -dx * sin + dz * cos);
                        let proud_of_skin =
                            (local.x.abs() - skin_half.x).max(local.y.abs() - skin_half.y);
                        min_proud = min_proud.min(proud_of_skin);
                    }
                    assert!(
                        min_proud <= 0.02,
                        "AC unit on {} floats {min_proud:.3} m from skin wall",
                        row.name
                    );
                    checked_ac += 1;
                }

                // (c) Verify skin & plinth skirt reach down to lot_foot_bottom.
                let mut skin_mesh = CpuMesh {
                    verts: Vec::new(),
                    indices: Vec::new(),
                };
                if push_skin(
                    &mut skin_mesh,
                    row,
                    base,
                    height,
                    plan.rhythm.bay_m,
                    (3.0, 3.0),
                    0,
                    false,
                ) || push_skin(
                    &mut skin_mesh,
                    row,
                    base,
                    height,
                    plan.rhythm.bay_m,
                    (3.0, 3.0),
                    1,
                    false,
                ) {
                    let min_y = skin_mesh
                        .verts
                        .iter()
                        .map(|v| v.pos[1])
                        .fold(f32::INFINITY, f32::min);
                    assert!(
                        min_y <= foot + 0.02,
                        "skin skirt on {} stops at {min_y:.3}, above foot_bottom {foot:.3}",
                        row.name
                    );
                    checked_skirts += 1;
                }
            }
        }
        assert!(
            signed_by_zone.iter().all(|&c| c > 0),
            "every corridor zone must receive signage, got {signed_by_zone:?}"
        );
        assert!(
            checked_brackets > 10,
            "expected >=10 corridor buildings with brackets"
        );
        assert!(checked_ac > 0, "expected AC units on corridor buildings");
        assert!(
            checked_skirts > 10,
            "expected grounded skin skirts on corridor buildings"
        );
    }
}
