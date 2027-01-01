//! S — Chongqing shopfronts at eye level (v0.2.12 wave 1).
//!
//! The plan (§6 "S, parcel to pavement") gives S one job: turn the street
//! contract's [`Frontage`] intervals into sloped, accessible shop bays and a
//! shop kit, without owning the road, the facade or a host binding.  This module
//! is that job and nothing else:
//!
//! * **Frontage, not nearest geometry.**  A bay exists only where a
//!   [`Frontage`] names a walkable [`Section`] and a station interval.  Every
//!   point is produced by [`Section::sample`], so a shop cannot drift onto the
//!   embankment that happens to be the nearest XZ polygon.
//! * **Parcel edge on the same level.**  The front plane sits on the section's
//!   own kerb line (half its declared width), the pavement band in front of it
//!   keeps [`CLEAR_PATH_MIN_M`], and a deck above the bay with no headroom is a
//!   recorded skip ([`SkipReason::UnderElevatedDeck`]), never a placement.
//! * **Obstacles split, they do not decorate.**  Building entries and stairs,
//!   service gaps, poles, tree pits, crossings and reserved hero frontages
//!   remove stations from the usable run before a bay is planned.  A lot whose
//!   door reservation is its own is a *door bay*, not an obstacle.
//! * **Bays 3–6 m, plinths stepped to the real threshold.**  Each bay carries
//!   its own deck heights, slope and sill, so an uphill row steps instead of
//!   floating or burying the glass.
//! * **Four visually distinct recipes** (small eatery, convenience shop,
//!   pharmacy, shuttered service bay) over a single shop kit atlas
//!   ([`ShopSurface`], `assets/textures/cq_shops/atlas.png`), batched per chunk
//!   and per atlas tile.
//! * **Signs are sockets, not collision.**  A sign is a [`SignSocket`] with
//!   `no_collision: true`; only the hard kit surfaces declare a destruction
//!   class, so a board can never become a wall the player walks into.
//!
//! Signage is fictional and authored: the eight tenants in [`SHOP_TENANTS`] are
//! invented shop names, drawn with a licence-cleared CJK face, and the review
//! table lives in `assets/textures/cq_shops/atlas_manifest.json`.  No logo,
//! wordmark or real tenant is copied, and the Apple Store landmark (with its
//! approach) is reserved by [`ShopOptions::apple_reservation`].
//!
//! Output is CPU geometry grouped by chunk and atlas tile plus the ledger a host
//! needs to register it: batches, doorways, clear-path reservations, sign
//! sockets and skip reasons.  Nothing here touches `main.rs`, a material index
//! or a physics world; the host registration request is a single line in
//! `city_chunks/mod.rs` plus one material for the atlas.

#![allow(dead_code)] // S surface consumed by C's wave-2 host registration

use std::collections::{BTreeMap, BTreeSet};

use engine_render::mesh::CpuMesh;
use glam::{Vec2, Vec3};

use crate::city_chunks::archetypes::MeshBuilder;
use crate::city_chunks::cq_street_contract::{
    Access, EnvelopePurpose, Frontage, Section, SectionSample, Side, StreetDocument, WorldEnvelope,
};
use crate::city_chunks::geography::CITY_CHUNK_SIZE_M;
use crate::city_chunks::geography_cq::{APPLE_PLATFORM_R_M, APPLE_X, APPLE_Z};

// ---------------------------------------------------------------------------
// Metric contract
// ---------------------------------------------------------------------------

/// Narrowest tenancy bay.  Three metres still fits a 1.05 m door, two glazing
/// panels and a pier without the row reading as a corridor.
pub const BAY_MIN_M: f32 = 3.0;
/// Widest tenancy bay.  Beyond six metres a single sign stops being credible
/// under the municipal sign rule "width must not exceed the premises width".
pub const BAY_MAX_M: f32 = 6.0;
/// Width the equal-bay division aims at before it is clamped into the band above.
pub const BAY_TARGET_M: f32 = 4.4;
/// Provisional clear pedestrian path the plan asks S to keep (§6.1).
pub const CLEAR_PATH_MIN_M: f32 = 1.8;
/// Setback of the shop front plane behind the kerb line, so a proud pier or
/// threshold cannot eat into the pedestrian band.
pub const KERB_SETBACK_M: f32 = 0.06;
/// Shared pier between two bays of one run.
pub const PIER_M: f32 = 0.36;
/// Pier depth into the parcel, behind the front plane.
pub const PIER_DEPTH_M: f32 = 0.46;
/// Smallest visible threshold step: below this a sill reads as a flush floor.
pub const PLINTH_STEP_MIN_M: f32 = 0.02;
/// Largest single step a customer takes from pavement to shop floor, measured
/// where the pavement is highest in the bay (and at the door).  The kick plate is
/// a wedge: where the pavement falls away inside the bay it stands taller, and
/// `ShopBay::plinth_low_m` reports that lower-edge height.
pub const PLINTH_STEP_MAX_M: f32 = 0.18;
/// Height of the kick plate above the threshold.
pub const KICK_PLATE_M: f32 = 0.26;
/// Downward foundation skirt drop below `deck_rel` on sloped streets so no
/// shopfront plinth, pier, or corner return ever shows air underneath.
pub const PLINTH_SKIRT_DROP_M: f32 = 0.45;
/// Glazing plane setback behind the front plane.
pub const GLAZING_RECESS_M: f32 = 0.30;
/// Side reveal depth at a bay jamb.
pub const SIDE_REVEAL_M: f32 = 0.20;
/// Underside of the sign band / head of the shop opening.
pub const SHOP_HEAD_M: f32 = 2.78;
/// Top of the sign band.  `SHOP_HEAD_M..SIGN_BAND_TOP_M` is the board band, which
/// the municipal rule keeps between the ground-floor lintel and the first-floor
/// window sill.
pub const SIGN_BAND_TOP_M: f32 = 3.62;
/// Total kit height used for the headroom test against decks overhead.
pub const SHOP_TOTAL_HEIGHT_M: f32 = 3.9;
/// Interior depth card distance behind the front plane: the "depth" a player
/// reads through the glass, not a walkable room.
pub const INTERIOR_DEPTH_M: f32 = 3.2;
/// Awning projection.  Kept inside the clear path so it is never an obstacle.
pub const AWNING_PROJECT_M: f32 = 1.05;
/// Blade-sign projection and band; above head height, no collision.
pub const BLADE_PROJECT_M: f32 = 0.62;
pub const BLADE_WIDTH_M: f32 = 0.56;
pub const BLADE_HEIGHT_M: f32 = 1.15;
pub const BLADE_BOTTOM_M: f32 = 3.00;
/// Widest sign board inset from a bay edge, so a board never spans two tenancies.
pub const SIGN_INSET_M: f32 = 0.16;
/// Station margin kept clear on either side of an obstacle span.
pub const OBSTACLE_CLEAR_M: f32 = 0.35;
/// Two frontages whose ends are this close on a shared node form one corner.
pub const CORNER_SNAP_M: f32 = 0.6;
/// Tangent difference above which a shared node is a corner, not a straight seam.
pub const CORNER_ANGLE_RAD: f32 = 0.44;
/// Depth of the corner return that wraps the pier and (for its owner) the board.
pub const CORNER_RETURN_M: f32 = 0.45;
/// Reservation margin around the Apple Store platform, on top of its radius.
pub const APPLE_RESERVATION_M: f32 = 2.5;
/// A door step higher than this makes the unit unenterable from the pavement.
pub const DOOR_STEP_MAX_M: f32 = 0.45;
/// Shop door leaf width and height above the threshold.
pub const SHOP_DOOR_WIDTH_M: f32 = 1.05;
pub const SHOP_DOOR_HEIGHT_M: f32 = 2.15;

// ---------------------------------------------------------------------------
// Shop kit atlas
// ---------------------------------------------------------------------------

/// Tile grid of `assets/textures/cq_shops/atlas.png` (8 x 8 tiles of 256 px).
pub const ATLAS_GRID: u32 = 8;
/// Pixel size of one atlas tile.
pub const ATLAS_TILE_PX: u32 = 256;
/// Inset kept clear inside every tile so bilinear filtering cannot bleed.
const TILE_INSET: f32 = 0.006;

/// One tile of the shop kit atlas.
///
/// Tile 0..=7 are the eight tenant sign boards, 8..=15 their blade signs,
/// 16..=23 the kit materials and 24..=31 the trim materials.  The order is the
/// published contract in `atlas_manifest.json`; a host registers one material
/// for the whole atlas and batches by `ShopSurface`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ShopSurface(pub u8);

impl ShopSurface {
    pub const SIGN_0: Self = Self(0);
    pub const BLADE_0: Self = Self(8);
    pub const GLAZING_LIT: Self = Self(16);
    pub const GLAZING_DARK: Self = Self(17);
    pub const ROLLER_SHUTTER: Self = Self(18);
    pub const INTERIOR_CARD: Self = Self(19);
    pub const INTERIOR_PANEL: Self = Self(20);
    pub const KICK_PLATE: Self = Self(21);
    pub const AWNING_TEAL: Self = Self(22);
    pub const AWNING_OXBLOOD: Self = Self(23);
    pub const MULLION: Self = Self(24);
    pub const PIER_STONE: Self = Self(25);
    pub const THRESHOLD: Self = Self(26);
    pub const REVEAL: Self = Self(27);
    pub const SOFFIT: Self = Self(28);
    pub const SHUTTER_HOUSING: Self = Self(29);
    pub const SIGN_EDGE: Self = Self(30);
    pub const NEUTRAL: Self = Self(31);

    /// Every tile the kit emits, in atlas order.
    pub const ALL: [Self; 32] = [
        Self(0),
        Self(1),
        Self(2),
        Self(3),
        Self(4),
        Self(5),
        Self(6),
        Self(7),
        Self(8),
        Self(9),
        Self(10),
        Self(11),
        Self(12),
        Self(13),
        Self(14),
        Self(15),
        Self(16),
        Self(17),
        Self(18),
        Self(19),
        Self(20),
        Self(21),
        Self(22),
        Self(23),
        Self(24),
        Self(25),
        Self(26),
        Self(27),
        Self(28),
        Self(29),
        Self(30),
        Self(31),
    ];

    pub fn tile(self) -> u8 {
        self.0
    }

    /// Stable id used by the atlas manifest and by batch reports.
    pub fn id(self) -> &'static str {
        match self.0 {
            0 => "sign_steps_noodles",
            1 => "sign_tikan_convenience",
            2 => "sign_wudu_pharmacy",
            3 => "sign_iron_gate_hardware",
            4 => "sign_peninsula_tea",
            5 => "sign_jialing_sundries",
            6 => "sign_alley_tailor",
            7 => "sign_yudu_books",
            8 => "blade_steps_noodles",
            9 => "blade_tikan_convenience",
            10 => "blade_wudu_pharmacy",
            11 => "blade_iron_gate_hardware",
            12 => "blade_peninsula_tea",
            13 => "blade_jialing_sundries",
            14 => "blade_alley_tailor",
            15 => "blade_yudu_books",
            16 => "glazing_lit",
            17 => "glazing_dark",
            18 => "roller_shutter",
            19 => "interior_card",
            20 => "interior_panel",
            21 => "kick_plate",
            22 => "awning_teal",
            23 => "awning_oxblood",
            24 => "mullion",
            25 => "pier_stone",
            26 => "threshold_granite",
            27 => "reveal_plaster",
            28 => "soffit",
            29 => "shutter_housing",
            30 => "sign_edge_enamel",
            _ => "neutral",
        }
    }

    /// Physical size of one tile repeat, metres.  Signs are fitted (one tile per
    /// board); materials tile at their own scale.
    pub fn metres_per_tile(self) -> Vec2 {
        match self.0 {
            16 | 17 => Vec2::new(1.35, 1.35),
            18 | 29 => Vec2::new(0.95, 0.95),
            19 => Vec2::new(2.2, 2.2),
            20 => Vec2::new(0.7, 0.7),
            21 => Vec2::new(1.1, 0.3),
            22 | 23 => Vec2::new(0.62, 0.62),
            24 => Vec2::new(0.5, 1.0),
            25 => Vec2::new(1.2, 1.2),
            26 => Vec2::new(0.8, 0.8),
            27 => Vec2::new(1.0, 1.0),
            28 => Vec2::new(1.4, 1.4),
            30 => Vec2::new(1.0, 1.0),
            _ => Vec2::new(1.0, 1.0),
        }
    }

    /// How a host should treat this surface.  Signs never collide; only the hard
    /// kit surfaces declare the existing destruction class.
    pub fn policy(self) -> ShopSurfacePolicy {
        match self.0 {
            16 | 17 => ShopSurfacePolicy {
                collides: false,
                destruction: None,
            },
            18 | 29 => ShopSurfacePolicy {
                collides: true,
                destruction: Some(ShopDestruction::HardPanel),
            },
            19 | 20 => ShopSurfacePolicy {
                collides: false,
                destruction: None,
            },
            21 => ShopSurfacePolicy {
                collides: true,
                destruction: Some(ShopDestruction::HardPanel),
            },
            22 | 23 => ShopSurfacePolicy {
                collides: false,
                destruction: None,
            },
            0..=15 => ShopSurfacePolicy {
                collides: false,
                destruction: None,
            },
            _ => ShopSurfacePolicy {
                collides: true,
                destruction: None,
            },
        }
    }

    /// Board tile for tenant `index` (0..8).
    pub fn sign_board(index: usize) -> Self {
        Self((index % 8) as u8)
    }

    /// Blade tile for tenant `index` (0..8).
    pub fn blade(index: usize) -> Self {
        Self(8 + (index % 8) as u8)
    }
}

/// Collision / destruction policy of one kit surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShopSurfacePolicy {
    /// Whether the surface is part of the wall the player and vehicles hit.
    pub collides: bool,
    /// Set only for hard surfaces the existing destruction system should own.
    pub destruction: Option<ShopDestruction>,
}

/// The destruction classes this kit asks the host to register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShopDestruction {
    /// Rigid enamel / roller-shutter panel.
    HardPanel,
}

impl ShopDestruction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::HardPanel => "hard_panel",
        }
    }
}

// ---------------------------------------------------------------------------
// Recipes and fictional tenants
// ---------------------------------------------------------------------------

/// The four distinct bay recipes the plan asks for (§6.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ShopRecipe {
    SmallEatery,
    ConvenienceShop,
    Pharmacy,
    ShutteredServiceBay,
}

impl ShopRecipe {
    pub const ALL: [Self; 4] = [
        Self::SmallEatery,
        Self::ConvenienceShop,
        Self::Pharmacy,
        Self::ShutteredServiceBay,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::SmallEatery => "small_eatery",
            Self::ConvenienceShop => "convenience_shop",
            Self::Pharmacy => "pharmacy",
            Self::ShutteredServiceBay => "shuttered_service_bay",
        }
    }

    /// Shop opening: what sits behind the glass, and how tall the board is.
    pub fn plan(self) -> RecipePlan {
        match self {
            Self::SmallEatery => RecipePlan {
                glazing: ShopSurface::GLAZING_LIT,
                shutter: false,
                awning: true,
                awning_surface: ShopSurface::AWNING_TEAL,
                blade_sign: true,
                lit_panel: true,
                interior_card: ShopSurface::INTERIOR_CARD,
            },
            Self::ConvenienceShop => RecipePlan {
                glazing: ShopSurface::GLAZING_LIT,
                shutter: false,
                awning: false,
                awning_surface: ShopSurface::AWNING_TEAL,
                blade_sign: true,
                lit_panel: true,
                interior_card: ShopSurface::INTERIOR_CARD,
            },
            Self::Pharmacy => RecipePlan {
                glazing: ShopSurface::GLAZING_LIT,
                shutter: false,
                awning: false,
                awning_surface: ShopSurface::AWNING_OXBLOOD,
                blade_sign: true,
                lit_panel: true,
                interior_card: ShopSurface::INTERIOR_CARD,
            },
            Self::ShutteredServiceBay => RecipePlan {
                glazing: ShopSurface::GLAZING_DARK,
                shutter: true,
                awning: false,
                awning_surface: ShopSurface::AWNING_OXBLOOD,
                blade_sign: false,
                lit_panel: false,
                interior_card: ShopSurface::INTERIOR_CARD,
            },
        }
    }
}

/// The parts one recipe switches on.
#[derive(Clone, Copy, Debug)]
pub struct RecipePlan {
    pub glazing: ShopSurface,
    pub shutter: bool,
    pub awning: bool,
    pub awning_surface: ShopSurface,
    pub blade_sign: bool,
    pub lit_panel: bool,
    pub interior_card: ShopSurface,
}

/// One fictional tenant.  Every name is invented for this release, and the
/// pinyin column is the reviewed romanisation used on the board's subline.
#[derive(Clone, Copy, Debug)]
pub struct ShopTenant {
    /// Stable id used by the atlas manifest and the sign socket.
    pub id: &'static str,
    /// Shop board text, simplified Chinese.
    pub zh: &'static str,
    /// Reviewed pinyin for the board subline.
    pub pinyin: &'static str,
    /// English gloss recorded for reviewers; not printed as a brand.
    pub en: &'static str,
    pub recipe: ShopRecipe,
}

/// The eight fictional tenants, one per sign tile.
///
/// These are authored names for this build.  They are not presented as real
/// businesses and carry no logo: the board is set in a licence-cleared CJK face
/// and the glyph inventory is verified against the atlas manifest.
pub const SHOP_TENANTS: [ShopTenant; 8] = [
    ShopTenant {
        id: "steps-noodles",
        zh: "石阶小面",
        pinyin: "SHI JIE XIAO MIAN",
        en: "Stone Steps Noodles",
        recipe: ShopRecipe::SmallEatery,
    },
    ShopTenant {
        id: "tikan-convenience",
        zh: "梯坎便利",
        pinyin: "TI KAN BIAN LI",
        en: "Tikan Convenience",
        recipe: ShopRecipe::ConvenienceShop,
    },
    ShopTenant {
        id: "wudu-pharmacy",
        zh: "雾都药房",
        pinyin: "WU DU YAO FANG",
        en: "Wudu Pharmacy",
        recipe: ShopRecipe::Pharmacy,
    },
    ShopTenant {
        id: "iron-gate-hardware",
        zh: "铁门五金",
        pinyin: "TIE MEN WU JIN",
        en: "Iron Gate Hardware",
        recipe: ShopRecipe::ShutteredServiceBay,
    },
    ShopTenant {
        id: "peninsula-tea",
        zh: "半岛凉茶",
        pinyin: "BAN DAO LIANG CHA",
        en: "Peninsula Herbal Tea",
        recipe: ShopRecipe::SmallEatery,
    },
    ShopTenant {
        id: "jialing-sundries",
        zh: "嘉陵杂货",
        pinyin: "JIA LING ZA HUO",
        en: "Jialing Sundries",
        recipe: ShopRecipe::ConvenienceShop,
    },
    ShopTenant {
        id: "alley-tailor",
        zh: "巷口裁缝",
        pinyin: "XIANG KOU CAI FENG",
        en: "Alley Tailor",
        recipe: ShopRecipe::ShutteredServiceBay,
    },
    ShopTenant {
        id: "yudu-books",
        zh: "渝都书局",
        pinyin: "YU DU SHU JU",
        en: "Yudu Books",
        recipe: ShopRecipe::ConvenienceShop,
    },
];

/// Atlas tile of a tenant's board.
pub fn tenant_sign_surface(tenant: usize) -> ShopSurface {
    ShopSurface::sign_board(tenant)
}

/// Atlas tile of a tenant's blade sign.
pub fn tenant_blade_surface(tenant: usize) -> ShopSurface {
    ShopSurface::blade(tenant)
}

/// Tenant index for a contract shop name id (`n:shop:yudu`), if the fiction table
/// already covers it.  A contract name is never replaced by a different tenant.
pub fn tenant_for_sign_name(sign_name_id: &str) -> Option<usize> {
    let key = sign_name_id.rsplit(':').next().unwrap_or(sign_name_id);
    match key {
        "yudu" => Some(7),
        "steps-noodles" | "steps_noodles" => Some(0),
        "tikan-convenience" | "tikan_convenience" => Some(1),
        "wudu-pharmacy" | "wudu_pharmacy" => Some(2),
        "iron-gate-hardware" | "iron_gate_hardware" => Some(3),
        "peninsula-tea" | "peninsula_tea" => Some(4),
        "jialing-sundries" | "jialing_sundries" => Some(5),
        "alley-tailor" | "alley_tailor" => Some(6),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Inputs from the site plan
// ---------------------------------------------------------------------------

/// An obstacle the site plan knows about but the street contract does not carry
/// as an envelope: a building entry, a stair flight, a service gap, a pole or a
/// pit.  Stations are measured on the frontage's own section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteFeatureKind {
    /// Shared building entrance, not a shop door.
    Entry,
    /// Stair flight up to a raised entrance.
    Stairs,
    /// Fire/service gap between two parcels.
    ServiceGap,
    /// Lamp post, sign post or utility pole on the kerb line.
    Pole,
    /// Basement light well / pit at the facade.
    Pit,
}

impl SiteFeatureKind {
    pub fn id(self) -> &'static str {
        match self {
            Self::Entry => "entry",
            Self::Stairs => "stairs",
            Self::ServiceGap => "service_gap",
            Self::Pole => "pole",
            Self::Pit => "pit",
        }
    }
}

/// One obstacle span on one side of one section.
#[derive(Clone, Copy, Debug)]
pub struct SiteFeature {
    pub kind: SiteFeatureKind,
    pub section_id: &'static str,
    pub side: Side,
    pub s0_m: f32,
    pub s1_m: f32,
}

/// Everything S needs besides the street document.
#[derive(Clone, Debug)]
pub struct ShopOptions {
    /// Lots whose frontage is an authored hero facade and must not be replaced.
    pub reserved_hero_lots: Vec<String>,
    /// Contract name ids of landmark storefronts to preserve (Apple Store).
    pub reserved_hero_names: Vec<String>,
    /// Whether the Apple Store platform reservation is applied.  On by default;
    /// a fixture that does not contain the plaza can switch it off.
    pub apple_reservation: bool,
    /// Site-plan obstacles for this coverage.
    pub features: Vec<SiteFeature>,
}

impl Default for ShopOptions {
    fn default() -> Self {
        Self {
            reserved_hero_lots: Vec::new(),
            reserved_hero_names: vec!["n:apple".to_string(), "n:shop:apple".to_string()],
            apple_reservation: true,
            features: Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// Plan output
// ---------------------------------------------------------------------------

/// Why a frontage produced no shop.  Every skip is recorded; a silent gap is a
/// bug, not an optimisation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SkipReason {
    /// The contract says "no shop here" (`s0 == s1`).
    EmptyInterval,
    /// The section has no walk access.
    NotWalkable,
    /// `width_m` is null: unmeasured, so the pavement cannot be verified.
    UnmeasuredWidth,
    /// The pavement band is narrower than the clear path the plan requires.
    NoClearPath,
    /// Reserved hero frontage (existing authored facade).
    ReservedHeroFacade,
    /// Reserved landmark approach (Apple Store platform).
    ReservedLandmark,
    /// A road deck above the bay leaves no shop headroom.
    UnderElevatedDeck,
    /// Every usable run is shorter than [`BAY_MIN_M`].
    TooNarrow,
    /// The contract names a sign the fiction table cannot draw.
    MissingSignName,
    /// The door threshold is higher than a customer can step.
    ThresholdTooHigh,
    /// The frontage interval lies outside the section's own stations.
    StationOutOfRange,
}

impl SkipReason {
    pub fn id(self) -> &'static str {
        match self {
            Self::EmptyInterval => "empty_interval",
            Self::NotWalkable => "not_walkable",
            Self::UnmeasuredWidth => "unmeasured_width",
            Self::NoClearPath => "no_clear_path",
            Self::ReservedHeroFacade => "reserved_hero_facade",
            Self::ReservedLandmark => "reserved_landmark",
            Self::UnderElevatedDeck => "under_elevated_deck",
            Self::TooNarrow => "too_narrow",
            Self::MissingSignName => "missing_sign_name",
            Self::ThresholdTooHigh => "threshold_too_high",
            Self::StationOutOfRange => "station_out_of_range",
        }
    }
}

/// A recorded skip, with the lot and the reason.
#[derive(Clone, Debug, PartialEq)]
pub struct ShopSkip {
    pub lot_id: String,
    pub section_id: String,
    pub reason: SkipReason,
    pub detail: String,
}

/// How a bay meets a corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CornerRole {
    /// No corner at either end of this bay.
    None,
    /// This bay owns the corner return: its board wraps the return.
    Owner,
    /// The neighbouring lot owns the corner; this board stops short of it.
    Neighbour,
}

/// One planned tenancy.
#[derive(Clone, Debug, PartialEq)]
pub struct ShopBay {
    pub lot_id: String,
    pub section_id: String,
    pub side: Side,
    /// Index within the lot's row, counted uphill/along the section.
    pub index: usize,
    pub s0_m: f32,
    pub s1_m: f32,
    pub width_m: f32,
    /// Deck height at the bay's two ends, in station order.
    pub deck_start_m: f32,
    pub deck_end_m: f32,
    /// Lowest and highest deck under the bay, sampled across its width.
    pub deck_low_m: f32,
    pub deck_high_m: f32,
    /// Deck rise over the bay width (dimensionless, can be negative downhill).
    pub slope: f32,
    /// Finished shop floor for this tenancy.
    pub sill_y_m: f32,
    /// Visible kick plate at the low and high end of the bay.
    pub plinth_low_m: f32,
    pub plinth_high_m: f32,
    pub recipe: ShopRecipe,
    /// Index into [`SHOP_TENANTS`].
    pub tenant: usize,
    /// This bay carries the shop's own door.
    pub door: bool,
    pub awning: bool,
    pub blade_sign: bool,
    pub shuttered: bool,
    /// Last bay of a run: emits the closing pier.
    pub close_pier: bool,
    pub corner: CornerRole,
    pub corner_at_start: bool,
    pub corner_at_end: bool,
    pub chunk: [i16; 2],
}

impl ShopBay {
    /// Lateral offset of the front plane from the section centreline.
    pub fn front_offset_m(&self, section: &Section) -> f32 {
        (section.width_m.unwrap_or(0.0) * 0.5 - KERB_SETBACK_M).max(0.05)
    }
}

/// One door the gameplay layer may use.  The bay stays decorative until a host
/// chooses to make it enterable.
#[derive(Clone, Debug, PartialEq)]
pub struct Doorway {
    pub lot_id: String,
    pub section_id: String,
    pub side: Side,
    pub s0_m: f32,
    pub s1_m: f32,
    /// Finished floor the kit built, after the threshold decision below.
    pub sill_y_m: f32,
    /// The contract's `Frontage::door_y_m`, kept so a host can see the lift.
    pub contract_door_y_m: f32,
    pub step_m: f32,
    pub width_m: f32,
}

/// Sign socket: a board the host may light, never a collider.
#[derive(Clone, Debug, PartialEq)]
pub struct SignSocket {
    pub id: String,
    pub lot_id: String,
    pub bay_index: usize,
    pub tenant: usize,
    pub kind: SignKind,
    pub surface: ShopSurface,
    pub center_m: [f32; 3],
    pub half_m: [f32; 3],
    pub yaw_rad: f32,
    /// Always true: a board must not enter player or vehicle collision.
    pub no_collision: bool,
    /// Height of the board's underside above the pavement.
    pub min_clearance_m: f32,
}

/// Board or blade.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignKind {
    Band,
    Blade,
}

impl SignKind {
    pub fn id(self) -> &'static str {
        match self {
            Self::Band => "band",
            Self::Blade => "blade",
        }
    }
}

/// The pedestrian band kept clear in front of a row.
#[derive(Clone, Debug, PartialEq)]
pub struct ClearPathReservation {
    pub lot_id: String,
    pub section_id: String,
    pub side: Side,
    pub s0_m: f32,
    pub s1_m: f32,
    pub depth_m: f32,
    pub polygon_xz: Vec<[f32; 2]>,
}

/// Two lots that meet at a shared node with a real direction change.
#[derive(Clone, Debug, PartialEq)]
pub struct CornerJoint {
    pub node: String,
    pub owner_lot: String,
    pub neighbour_lot: String,
    pub owner_section: String,
    pub neighbour_section: String,
    pub corner_xz: [f32; 2],
    pub deck_y_m: f32,
    /// Direction change at the corner, radians.
    pub turn_rad: f32,
    /// Local frontage station (0..length) of the corner on the owner's section.
    pub owner_station_m: f32,
    /// Local frontage station of the same corner on the neighbour's section.
    pub neighbour_station_m: f32,
}

/// One chunk's geometry for one atlas tile.
#[derive(Clone)]
pub struct ShopBatch {
    pub chunk: [i16; 2],
    pub surface: ShopSurface,
    pub mesh: CpuMesh,
}

impl ShopBatch {
    pub fn tris(&self) -> usize {
        self.mesh.indices.len() / 3
    }
}

/// Everything S hands back.
#[derive(Clone, Default)]
pub struct ShopfrontPlan {
    pub bays: Vec<ShopBay>,
    pub skips: Vec<ShopSkip>,
    pub doorways: Vec<Doorway>,
    pub signs: Vec<SignSocket>,
    pub clear_paths: Vec<ClearPathReservation>,
    pub corners: Vec<CornerJoint>,
    pub batches: Vec<ShopBatch>,
}

impl ShopfrontPlan {
    pub fn total_tris(&self) -> usize {
        self.batches.iter().map(ShopBatch::tris).sum()
    }

    pub fn recipes(&self) -> BTreeSet<ShopRecipe> {
        self.bays.iter().map(|bay| bay.recipe).collect()
    }

    pub fn skip_count(&self, reason: SkipReason) -> usize {
        self.skips
            .iter()
            .filter(|skip| skip.reason == reason)
            .count()
    }

    /// Deterministic digest of the plan and its geometry.  Two runs over the same
    /// document must produce the same value, whatever order the frontages arrive
    /// in; the stable-reload test asserts exactly that.
    pub fn digest_sha256(&self) -> String {
        let mut hasher = Digest::new();
        for bay in &self.bays {
            hasher.update(
                format!(
                    "bay|{}|{}|{:?}|{}|{:.4}|{:.4}|{:.4}|{:.4}|{:.4}|{:.4}|{:.4}|{:?}|{}|{}|{}|{}|{}|{:?}|{},{}",
                    bay.lot_id,
                    bay.section_id,
                    bay.side,
                    bay.index,
                    bay.s0_m,
                    bay.s1_m,
                    bay.width_m,
                    bay.deck_low_m,
                    bay.deck_high_m,
                    bay.sill_y_m,
                    bay.plinth_low_m,
                    bay.recipe,
                    bay.tenant,
                    bay.door,
                    bay.awning,
                    bay.blade_sign,
                    bay.shuttered,
                    bay.corner,
                    bay.chunk[0],
                    bay.chunk[1],
                )
                .as_bytes(),
            );
        }
        for skip in &self.skips {
            hasher.update(
                format!(
                    "skip|{}|{}|{}|{}",
                    skip.lot_id,
                    skip.section_id,
                    skip.reason.id(),
                    skip.detail
                )
                .as_bytes(),
            );
        }
        for sign in &self.signs {
            hasher.update(
                format!(
                    "sign|{}|{}|{}|{}|{}|{:?}|{:?}",
                    sign.id,
                    sign.kind.id(),
                    sign.surface.id(),
                    sign.tenant,
                    sign.bay_index,
                    sign.center_m,
                    sign.half_m
                )
                .as_bytes(),
            );
        }
        for batch in &self.batches {
            hasher.update(
                format!(
                    "batch|{},{}|{}|{}",
                    batch.chunk[0],
                    batch.chunk[1],
                    batch.surface.id(),
                    batch.tris()
                )
                .as_bytes(),
            );
            for vert in &batch.mesh.verts {
                for value in vert.pos.iter().chain(vert.normal.iter()) {
                    hasher.update(&value.to_bits().to_le_bytes());
                }
                for value in vert.uv.iter() {
                    hasher.update(&value.to_bits().to_le_bytes());
                }
            }
            for index in &batch.mesh.indices {
                hasher.update(&index.to_le_bytes());
            }
        }
        hasher.finish()
    }
}

/// Minimal SHA-256 wrapper over the `ring` digest already in the crate graph.
struct Digest(ring::digest::Context);

impl Digest {
    fn new() -> Self {
        Self(ring::digest::Context::new(&ring::digest::SHA256))
    }

    fn update(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    fn finish(self) -> String {
        self.0
            .finish()
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Planner inputs and internals
// ---------------------------------------------------------------------------

/// A gap in the usable run.  Everything here removes stations; nothing here is
/// decorative.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum ObstacleKind {
    Entry,
    Stairs,
    ServiceGap,
    Pole,
    Pit,
    Crossing,
    Reserved,
}

impl ObstacleKind {
    fn id(self) -> &'static str {
        match self {
            Self::Entry => "entry",
            Self::Stairs => "stairs",
            Self::ServiceGap => "service_gap",
            Self::Pole => "pole",
            Self::Pit => "pit",
            Self::Crossing => "crossing",
            Self::Reserved => "reserved",
        }
    }

    /// Station clearance around the obstacle.  A 0.3 m pole does not need a
    /// 0.35 m halo on both sides; a building entry does.
    fn clearance(self) -> f32 {
        match self {
            Self::Pole => 0.15,
            Self::ServiceGap => 0.2,
            Self::Pit | Self::Crossing => 0.3,
            Self::Entry | Self::Stairs | Self::Reserved => 0.35,
        }
    }

    fn from_feature(kind: SiteFeatureKind) -> Self {
        match kind {
            SiteFeatureKind::Entry => Self::Entry,
            SiteFeatureKind::Stairs => Self::Stairs,
            SiteFeatureKind::ServiceGap => Self::ServiceGap,
            SiteFeatureKind::Pole => Self::Pole,
            SiteFeatureKind::Pit => Self::Pit,
        }
    }
}

/// One obstacle span on a frontage.
#[derive(Clone, Copy, Debug)]
struct ObstacleSpan {
    s0: f32,
    s1: f32,
    kind: ObstacleKind,
}

impl ObstacleSpan {
    fn width(&self) -> f32 {
        (self.s1 - self.s0).max(0.0)
    }
}

/// A usable interval after obstacles are removed.
#[derive(Clone, Debug)]
struct UsableRun {
    s0: f32,
    s1: f32,
    /// Obstacles narrower than [`NARROW_GAP_M`] that were absorbed into the run,
    /// so the bay layout reports what it spans.
    absorbed: Vec<ObstacleKind>,
}

impl UsableRun {
    fn width(&self) -> f32 {
        (self.s1 - self.s0).max(0.0)
    }
}

/// An obstacle narrower than this is merged into a neighbouring run instead of
/// deleting a shop bay: a 0.3 m pole base or a 0.6 m step is a pier, not a gap.
const NARROW_GAP_M: f32 = 0.9;

/// FNV-1a over bytes, mixed with a salt.  Stable across processes and reloads;
/// no hash-map iteration order enters the result.
fn stable_hash(seed: &str, salt: u64) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64 ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    for byte in seed.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Unit value in `0..1` derived from a stable hash.
fn stable_unit(seed: &str, salt: u64) -> f32 {
    (stable_hash(seed, salt) >> 11) as f32 / (1u64 << 53) as f32
}

/// Signed lateral offset of a point from a section's centreline, positive toward
/// [`Side::Right`].
fn lateral_offset(sample: &SectionSample, point_xz: [f32; 2]) -> f32 {
    let dx = point_xz[0] - sample.xyz[0];
    let dz = point_xz[1] - sample.xyz[2];
    dx * sample.side[0] + dz * sample.side[2]
}

/// Station of the closest point on a section's polyline.  Used only to turn a
/// reserved polygon into a station span; bay placement itself is station-first.
fn closest_station(section: &Section, point_xz: [f32; 2]) -> f32 {
    let stations = section.stations();
    let mut best = (f32::MAX, section.station0_m);
    for (index, pair) in section.xyz_m.windows(2).enumerate() {
        let a = Vec2::new(pair[0][0], pair[0][2]);
        let b = Vec2::new(pair[1][0], pair[1][2]);
        let p = Vec2::new(point_xz[0], point_xz[1]);
        let ab = b - a;
        let len_sq = ab.length_squared();
        let t = if len_sq <= 1e-9 {
            0.0
        } else {
            ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0)
        };
        let closest = a + ab * t;
        let distance = (p - closest).length();
        if distance < best.0 {
            let station = stations[index] + (stations[index + 1] - stations[index]) * t;
            best = (distance, station);
        }
    }
    best.1
}

fn point_in_polygon(point: [f32; 2], ring: &[[f32; 2]]) -> bool {
    if ring.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut previous = ring[ring.len() - 1];
    for current in ring {
        let crosses = (current[1] > point[1]) != (previous[1] > point[1]);
        if crosses {
            let dx = previous[0] - current[0];
            let dz = previous[1] - current[1];
            let x = current[0] + dx * (point[1] - current[1]) / dz;
            if point[0] < x {
                inside = !inside;
            }
        }
        previous = *current;
    }
    inside
}

fn segment_intersects(a0: [f32; 2], a1: [f32; 2], b0: [f32; 2], b1: [f32; 2]) -> bool {
    let orient = |p: [f32; 2], q: [f32; 2], r: [f32; 2]| {
        (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
    };
    let d1 = orient(b0, b1, a0);
    let d2 = orient(b0, b1, a1);
    let d3 = orient(a0, a1, b0);
    let d4 = orient(a0, a1, b1);
    ((d1 > 0.0) != (d2 > 0.0)) && ((d3 > 0.0) != (d4 > 0.0))
}

/// Conservative XZ overlap: a vertex inside either ring, or crossing edges.
fn polygons_overlap(a: &[[f32; 2]], b: &[[f32; 2]]) -> bool {
    if a.len() < 3 || b.len() < 3 {
        return false;
    }
    if a.iter().any(|point| point_in_polygon(*point, b)) {
        return true;
    }
    if b.iter().any(|point| point_in_polygon(*point, a)) {
        return true;
    }
    for index in 0..a.len() {
        let a0 = a[index];
        let a1 = a[(index + 1) % a.len()];
        for other in 0..b.len() {
            let b0 = b[other];
            let b1 = b[(other + 1) % b.len()];
            if segment_intersects(a0, a1, b0, b1) {
                return true;
            }
        }
    }
    false
}

/// The kerb line a frontage faces: half of the section's own declared width.
fn front_lateral_m(section: &Section) -> Option<f32> {
    section
        .width_m
        .filter(|width| *width > 0.0)
        .map(|width| width * 0.5)
}

/// Point on the front plane at `station`, at the deck height of that station.
fn front_point(section: &Section, side: Side, station: f32) -> Option<Vec3> {
    let sample = section.sample(station).ok()?;
    let half = (front_lateral_m(section)? - KERB_SETBACK_M).max(0.05);
    let sign = match side {
        Side::Right => 1.0,
        Side::Left => -1.0,
    };
    Some(Vec3::new(
        sample.xyz[0] + sample.side[0] * half * sign,
        sample.xyz[1],
        sample.xyz[2] + sample.side[2] * half * sign,
    ))
}

/// Outward horizontal normal of a frontage (away from the parcel, toward the
/// pavement).
fn outward_normal(section: &Section, side: Side, station: f32) -> Option<Vec3> {
    let sample = section.sample(station).ok()?;
    let sign = match side {
        Side::Right => -1.0,
        Side::Left => 1.0,
    };
    let mut normal = Vec3::new(sample.side[0] * sign, 0.0, sample.side[2] * sign);
    if normal.length_squared() <= 1e-6 {
        return None;
    }
    normal = normal.normalize();
    Some(normal)
}

/// Horizontal tangent, so a bay's along-axis is level and all slope stays in the
/// deck heights.
fn horizontal_tangent(section: &Section, station: f32) -> Option<Vec3> {
    let sample = section.sample(station).ok()?;
    let mut tangent = Vec3::new(sample.tangent[0], 0.0, sample.tangent[2]);
    if tangent.length_squared() <= 1e-6 {
        return None;
    }
    tangent = tangent.normalize();
    Some(tangent)
}

/// Deck height at one station of the frontage's own section.
fn deck_y(section: &Section, station: f32) -> Option<f32> {
    section.sample(station).ok().map(|sample| sample.xyz[1])
}

fn tangent_at(section: &Section, station: f32) -> Option<Vec3> {
    let sample = section.sample(station).ok()?;
    Some(Vec3::new(sample.tangent[0], 0.0, sample.tangent[2]).normalize_or_zero())
}

/// Station spans of a reserved envelope projected onto this frontage.
fn envelope_span(envelope: &WorldEnvelope, section: &Section, side: Side) -> Option<(f32, f32)> {
    let half = front_lateral_m(section)?;
    let mut stations: Vec<f32> = Vec::new();
    for vertex in &envelope.polygon_xz {
        let station = closest_station(section, *vertex);
        let sample = section.sample(station).ok()?;
        let lateral = lateral_offset(&sample, *vertex);
        let same_side = match side {
            Side::Right => lateral > 0.0,
            Side::Left => lateral < 0.0,
        };
        if same_side && lateral.abs() <= half + 3.0 {
            stations.push(station);
        }
    }
    if stations.is_empty() {
        return None;
    }
    stations.sort_by(f32::total_cmp);
    Some((stations[0], *stations.last().expect("non-empty")))
}

/// Remove obstacle spans from `[s0, s1]`, then merge narrow gaps so a pole or a
/// step does not delete a viable bay.
fn usable_runs(s0: f32, s1: f32, obstacles: &[ObstacleSpan]) -> Vec<UsableRun> {
    let mut spans: Vec<ObstacleSpan> = obstacles
        .iter()
        .map(|span| {
            let margin = span.kind.clearance();
            ObstacleSpan {
                s0: (span.s0 - margin).max(s0),
                s1: (span.s1 + margin).min(s1),
                kind: span.kind,
            }
        })
        .filter(|span| span.s1 > span.s0)
        .collect();
    spans.sort_by(|a, b| a.s0.total_cmp(&b.s0));
    let mut merged: Vec<ObstacleSpan> = Vec::new();
    for span in spans {
        match merged.last_mut() {
            Some(last) if span.s0 <= last.s1 + 1e-4 => {
                last.s1 = last.s1.max(span.s1);
            }
            _ => merged.push(span),
        }
    }
    let mut runs: Vec<UsableRun> = Vec::new();
    let mut cursor = s0;
    for span in &merged {
        if span.s0 > cursor + 1e-4 {
            runs.push(UsableRun {
                s0: cursor,
                s1: span.s0,
                absorbed: Vec::new(),
            });
        }
        cursor = cursor.max(span.s1);
    }
    if s1 > cursor + 1e-4 {
        runs.push(UsableRun {
            s0: cursor,
            s1,
            absorbed: Vec::new(),
        });
    }
    // Merge a short remnant across one narrow obstacle into its neighbour.
    let mut index = 0;
    while index < runs.len() {
        if runs[index].width() >= BAY_MIN_M || runs.len() == 1 {
            index += 1;
            continue;
        }
        let previous_gap = if index > 0 {
            runs[index].s0 - runs[index - 1].s1
        } else {
            f32::MAX
        };
        let next_gap = if index + 1 < runs.len() {
            runs[index + 1].s0 - runs[index].s1
        } else {
            f32::MAX
        };
        let neighbour = if previous_gap <= next_gap && index > 0 {
            Some(index - 1)
        } else if index + 1 < runs.len() {
            Some(index + 1)
        } else {
            None
        };
        let Some(neighbour) = neighbour else {
            index += 1;
            continue;
        };
        let gap = if neighbour < index {
            previous_gap
        } else {
            next_gap
        };
        let merged_width = runs[neighbour].width() + runs[index].width() + gap;
        if gap > NARROW_GAP_M || merged_width > BAY_MAX_M * 2.0 {
            index += 1;
            continue;
        }
        let low = runs[index.min(neighbour)].s0;
        let high = runs[index.max(neighbour)].s1;
        let earlier_end = runs[index.min(neighbour)].s1;
        let later_start = runs[index.max(neighbour)].s0;
        let absorbed_kind = merged
            .iter()
            .find(|span| span.s0 >= earlier_end - 1e-3 && span.s1 <= later_start + 1e-3)
            .map(|span| span.kind);
        let mut absorbed = runs[neighbour].absorbed.clone();
        absorbed.extend(runs[index].absorbed.iter().copied());
        if let Some(kind) = absorbed_kind {
            absorbed.push(kind);
        }
        runs[neighbour] = UsableRun {
            s0: low,
            s1: high,
            absorbed,
        };
        runs.remove(index);
        index = index.saturating_sub(1);
    }
    runs
}

/// Widths of the bays in one usable run: equal division, clamped into
/// [`BAY_MIN_M`]..=[`BAY_MAX_M`], jittered per lot so a reload reproduces it.
fn bay_widths(seed: &str, length: f32) -> Vec<f32> {
    if length + 1e-4 < BAY_MIN_M {
        return Vec::new();
    }
    let ideal = (length / BAY_TARGET_M).round().max(1.0);
    let least = (length / BAY_MAX_M).ceil().max(1.0);
    let most = (length / BAY_MIN_M).floor().max(1.0);
    let count = ideal.max(least).min(most).max(1.0) as usize;
    let mut widths: Vec<f32> = (0..count)
        .map(|index| {
            let jitter = 0.96 + 0.08 * stable_unit(seed, 0x51_00 + index as u64);
            length / count as f32 * jitter
        })
        .collect();
    let total: f32 = widths.iter().sum();
    for width in &mut widths {
        *width *= length / total.max(1e-4);
    }
    // A jittered bay must still obey the band; nudge the pair instead of the row.
    for index in 0..widths.len() {
        if widths[index] < BAY_MIN_M && index + 1 < widths.len() {
            let deficit = BAY_MIN_M - widths[index];
            widths[index] += deficit;
            widths[index + 1] -= deficit;
        }
    }
    widths
}

// ---------------------------------------------------------------------------
// Kit geometry
// ---------------------------------------------------------------------------

type BatchMap = BTreeMap<BatchKey, MeshBuilder>;

fn chunk_of(x: f32, z: f32) -> [i16; 2] {
    [
        (x / CITY_CHUNK_SIZE_M).floor() as i16,
        (z / CITY_CHUNK_SIZE_M).floor() as i16,
    ]
}

/// Atlas UV for a tiled surface, given face-local metres.  `v` runs up the face,
/// so a sign board reads upright instead of mirrored.
fn tiled_uv(surface: ShopSurface, metres: Vec2) -> Vec2 {
    let grid = ATLAS_GRID as f32;
    let span = 1.0 / grid;
    let inset = span * TILE_INSET;
    let inner = span - inset * 2.0;
    let tile = surface.tile() as u32;
    let col = (tile % ATLAS_GRID) as f32;
    let row = (tile / ATLAS_GRID) as f32;
    let repeat = surface.metres_per_tile();
    let u = (metres.x / repeat.x.max(0.05)).rem_euclid(1.0);
    let v = (metres.y / repeat.y.max(0.05)).rem_euclid(1.0);
    Vec2::new(
        col * span + inset + u * inner,
        row * span + inset + (1.0 - v) * inner,
    )
}

/// Atlas UV for a fitted surface (one tile across the whole face).
fn fitted_uv(surface: ShopSurface, unit: Vec2) -> Vec2 {
    let grid = ATLAS_GRID as f32;
    let span = 1.0 / grid;
    let inset = span * TILE_INSET;
    let inner = span - inset * 2.0;
    let tile = surface.tile() as u32;
    let col = (tile % ATLAS_GRID) as f32;
    let row = (tile / ATLAS_GRID) as f32;
    Vec2::new(
        col * span + inset + unit.x.clamp(0.0, 1.0) * inner,
        row * span + inset + (1.0 - unit.y.clamp(0.0, 1.0)) * inner,
    )
}

/// One bay's local frame: `x` runs along the frontage, `y` is up from the deck at
/// the bay start, `z` points out of the shop toward the pavement.
struct BayGeom {
    origin: Vec3,
    u: Vec3,
    n: Vec3,
    len: f32,
    deck0: f32,
    deck1: f32,
    sill: f32,
    chunk: [i16; 2],
    /// Stable per-bay id: a destructible surface batches under it so every panel
    /// the destruction system owns is its own draw and its own arm.
    panel: u16,
}

/// Batch key: chunk, atlas tile, and the per-bay panel group (0 = merged).
type BatchKey = ([i16; 2], ShopSurface, u16);

fn batch_key(frame: &BayGeom, surface: ShopSurface) -> BatchKey {
    let group = if surface.policy().destruction.is_some() {
        frame.panel
    } else {
        0
    };
    (frame.chunk, surface, group)
}

impl BayGeom {
    fn p(&self, x: f32, y: f32, z: f32) -> Vec3 {
        self.origin + self.u * x + Vec3::Y * y + self.n * z
    }

    /// Deck height above `deck0` at local `x`.
    fn deck_rel(&self, x: f32) -> f32 {
        let t = (x / self.len.max(0.01)).clamp(0.0, 1.0);
        (self.deck1 - self.deck0) * t
    }

    fn sill_rel(&self) -> f32 {
        self.sill - self.deck0
    }
}

/// Reorders a quad so its winding faces `normal`.  A left-side frontage has the
/// opposite handedness from a right-side one, and a single kit must cull
/// correctly on both.
fn oriented(corners: [Vec3; 4], uvs: [Vec2; 4], normal: Vec3) -> ([Vec3; 4], [Vec2; 4]) {
    let cross = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
    if cross.dot(normal) < 0.0 {
        (
            [corners[0], corners[3], corners[2], corners[1]],
            [uvs[0], uvs[3], uvs[2], uvs[1]],
        )
    } else {
        (corners, uvs)
    }
}

fn emit_tiled(
    batches: &mut BatchMap,
    frame: &BayGeom,
    surface: ShopSurface,
    corners: [Vec3; 4],
    metres: [Vec2; 4],
    normal: Vec3,
) {
    let uvs = metres.map(|value| tiled_uv(surface, value));
    let (corners, uvs) = oriented(corners, uvs, normal);
    batches
        .entry(batch_key(frame, surface))
        .or_default()
        .quad(corners, uvs, [normal; 4]);
}

fn emit_fitted(
    batches: &mut BatchMap,
    frame: &BayGeom,
    surface: ShopSurface,
    corners: [Vec3; 4],
    unit: [Vec2; 4],
    normal: Vec3,
) {
    let uvs = unit.map(|value| fitted_uv(surface, value));
    let (corners, uvs) = oriented(corners, uvs, normal);
    batches
        .entry(batch_key(frame, surface))
        .or_default()
        .quad(corners, uvs, [normal; 4]);
}

/// One kit surface as an oriented area, so a board can also be a sign socket.
struct EmittedFace {
    corners: [Vec3; 4],
}

/// Flat facing surface with a fitted artwork (signs).
fn push_board(
    batches: &mut BatchMap,
    frame: &BayGeom,
    surface: ShopSurface,
    corners: [Vec3; 4],
    normal: Vec3,
) -> EmittedFace {
    emit_fitted(
        batches,
        frame,
        surface,
        corners,
        [
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(0.0, 1.0),
        ],
        normal,
    );
    EmittedFace { corners }
}

/// Emits a frontage bay's kit.  All faces are wound outward from `+z` (toward the
/// pavement) whatever the section's side, so back-face culling stays correct on
/// both sides of a street.
fn emit_bay(batches: &mut BatchMap, signs: &mut Vec<SignSocket>, section: &Section, bay: &ShopBay) {
    let Some(origin) = front_point(section, bay.side, bay.s0_m) else {
        return;
    };
    let Some(u) = horizontal_tangent(section, bay.s0_m) else {
        return;
    };
    let Some(n) = outward_normal(section, bay.side, bay.s0_m) else {
        return;
    };
    let frame = BayGeom {
        origin,
        u,
        n,
        len: bay.width_m,
        deck0: bay.deck_start_m,
        deck1: bay.deck_end_m,
        sill: bay.sill_y_m,
        chunk: bay.chunk,
        panel: (stable_hash(
            &format!(
                "{}|{}|{:?}|{}",
                bay.lot_id, bay.section_id, bay.side, bay.index
            ),
            0x9E37,
        ) & 0xFFFF) as u16,
    };
    let len = frame.len.max(BAY_MIN_M * 0.5);
    let sill = frame.sill_rel();
    let head = sill + SHOP_HEAD_M;
    let band_bottom = sill + SHOP_HEAD_M + 0.06;
    let band_top = sill + SIGN_BAND_TOP_M;
    let recipe = bay.recipe.plan();
    let down = -Vec3::Y;
    let bay_hash = stable_hash(
        &format!(
            "style|{}|{}|{:?}|{}",
            bay.lot_id, bay.section_id, bay.side, bay.index
        ),
        0x51C3,
    );
    let in_corridor = (260.0..=660.0).contains(&frame.origin.x)
        && (60.0..=690.0).contains(&frame.origin.z);

    // Pier at the bay start (and a closing pier on the last bay of a run).
    let pier_height = band_top - frame.deck_rel(0.0).min(frame.deck_rel(len));
    emit_pier(batches, &frame, 0.0, pier_height);
    if bay.close_pier {
        emit_pier(batches, &frame, len, band_top - frame.deck_rel(len));
    }

    // Kick plate: a wedge whose bottom drops `PLINTH_SKIRT_DROP_M` below the
    // pavement grade so sloped streets never expose air under the shop base.
    let kick_b0 = frame.deck_rel(0.0) - PLINTH_SKIRT_DROP_M;
    let kick_b1 = frame.deck_rel(len) - PLINTH_SKIRT_DROP_M;
    emit_tiled(
        batches,
        &frame,
        ShopSurface::KICK_PLATE,
        [
            frame.p(0.0, kick_b0, 0.0),
            frame.p(len, kick_b1, 0.0),
            frame.p(len, sill, 0.0),
            frame.p(0.0, sill, 0.0),
        ],
        [
            Vec2::new(0.0, 0.0),
            Vec2::new(len, 0.0),
            Vec2::new(len, sill - kick_b0.min(kick_b1)),
            Vec2::new(0.0, sill - kick_b0.min(kick_b1)),
        ],
        frame.n,
    );

    // Threshold band from the front plane back to the glazing, plus a
    // subtle recessed soffit strip at the opening head for deeper shadow.
    emit_tiled(
        batches,
        &frame,
        ShopSurface::THRESHOLD,
        [
            frame.p(0.0, sill, 0.0),
            frame.p(len, sill, 0.0),
            frame.p(len, sill, -GLAZING_RECESS_M),
            frame.p(0.0, sill, -GLAZING_RECESS_M),
        ],
        [
            Vec2::new(0.0, 0.0),
            Vec2::new(len, 0.0),
            Vec2::new(len, GLAZING_RECESS_M),
            Vec2::new(0.0, GLAZING_RECESS_M),
        ],
        Vec3::Y,
    );
    emit_tiled(
        batches,
        &frame,
        ShopSurface::SOFFIT,
        [
            frame.p(0.0, head, 0.0),
            frame.p(0.0, head, -GLAZING_RECESS_M),
            frame.p(len, head, -GLAZING_RECESS_M),
            frame.p(len, head, 0.0),
        ],
        [
            Vec2::new(0.0, 0.0),
            Vec2::new(0.0, GLAZING_RECESS_M),
            Vec2::new(len, GLAZING_RECESS_M),
            Vec2::new(len, 0.0),
        ],
        down,
    );

    // Side reveals at both jambs.
    for (x, sign) in [(0.0_f32, 1.0_f32), (len, -1.0)] {
        emit_tiled(
            batches,
            &frame,
            ShopSurface::REVEAL,
            [
                frame.p(x, sill, 0.0),
                frame.p(x, sill, -GLAZING_RECESS_M),
                frame.p(x, head, -GLAZING_RECESS_M),
                frame.p(x, head, 0.0),
            ],
            [
                Vec2::new(0.0, 0.0),
                Vec2::new(GLAZING_RECESS_M, 0.0),
                Vec2::new(GLAZING_RECESS_M, head),
                Vec2::new(0.0, head),
            ],
            frame.u * sign,
        );
    }

    // Opening: glazing panels, mullions and (in the door bay) the door itself.
    let glass_left = SIDE_REVEAL_M;
    let glass_right = len - SIDE_REVEAL_M;
    let door_span = if bay.door {
        let centre = len * 0.5;
        let half = SHOP_DOOR_WIDTH_M * 0.5;
        Some((centre - half, centre + half))
    } else {
        None
    };
    let mut panels: Vec<(f32, f32)> = Vec::new();
    let mut cursor = glass_left;
    let panel_target = 1.25;
    while cursor < glass_right - 0.2 {
        let mut next = (cursor + panel_target).min(glass_right);
        if let Some((door0, door1)) = door_span {
            if cursor < door1 && next > door0 {
                if cursor < door0 {
                    next = door0;
                } else {
                    cursor = door1;
                    continue;
                }
            }
        }
        panels.push((cursor, next));
        cursor = next;
    }
    // Half-drawn shutter variety for lived-in Chongqing/NYC micro-narratives.
    let half_shutter = bay.shuttered && !bay.door && (bay_hash % 3 != 0);
    let shutter_drop_frac = 0.44 + ((bay_hash >> 4) % 4) as f32 * 0.05;
    for (index, (x0, x1)) in panels.iter().enumerate() {
        let inset = 0.045;
        let (a, b) = (x0 + inset, x1 - inset);
        if b - a <= 0.05 {
            continue;
        }
        if bay.shuttered {
            let z = -0.12;
            let shutter_bottom = if half_shutter {
                head - (head - sill) * shutter_drop_frac
            } else {
                sill + 0.02
            };
            emit_tiled(
                batches,
                &frame,
                ShopSurface::ROLLER_SHUTTER,
                [
                    frame.p(a, shutter_bottom, z),
                    frame.p(b, shutter_bottom, z),
                    frame.p(b, head - 0.04, z),
                    frame.p(a, head - 0.04, z),
                ],
                [
                    Vec2::new(a, 0.0),
                    Vec2::new(b, 0.0),
                    Vec2::new(b, head - shutter_bottom),
                    Vec2::new(a, head - shutter_bottom),
                ],
                frame.n,
            );
            // Bottom rail + vertical guide rails for the rolling shutter.
            emit_tiled(
                batches,
                &frame,
                ShopSurface::MULLION,
                [
                    frame.p(a, shutter_bottom - 0.04, z + 0.02),
                    frame.p(b, shutter_bottom - 0.04, z + 0.02),
                    frame.p(b, shutter_bottom + 0.02, z + 0.02),
                    frame.p(a, shutter_bottom + 0.02, z + 0.02),
                ],
                [
                    Vec2::new(a, 0.0),
                    Vec2::new(b, 0.0),
                    Vec2::new(b, 0.06),
                    Vec2::new(a, 0.06),
                ],
                frame.n,
            );
            if half_shutter {
                emit_tiled(
                    batches,
                    &frame,
                    ShopSurface::GLAZING_DARK,
                    [
                        frame.p(a, sill + 0.02, -GLAZING_RECESS_M),
                        frame.p(b, sill + 0.02, -GLAZING_RECESS_M),
                        frame.p(b, shutter_bottom, -GLAZING_RECESS_M),
                        frame.p(a, shutter_bottom, -GLAZING_RECESS_M),
                    ],
                    [
                        Vec2::new(a, 0.0),
                        Vec2::new(b, 0.0),
                        Vec2::new(b, shutter_bottom - sill),
                        Vec2::new(a, shutter_bottom - sill),
                    ],
                    frame.n,
                );
            }
            if index > 0 {
                emit_mullion(batches, &frame, *x0, sill, head, z);
            }
        } else {
            let z = -GLAZING_RECESS_M;
            emit_tiled(
                batches,
                &frame,
                recipe.glazing,
                [
                    frame.p(a, sill + 0.02, z),
                    frame.p(b, sill + 0.02, z),
                    frame.p(b, head - 0.04, z),
                    frame.p(a, head - 0.04, z),
                ],
                [
                    Vec2::new(a, 0.0),
                    Vec2::new(b, 0.0),
                    Vec2::new(b, head - sill),
                    Vec2::new(a, head - sill),
                ],
                frame.n,
            );
            if index > 0 {
                emit_mullion(batches, &frame, *x0, sill, head, z);
            }
        }
    }
    if let Some((door0, door1)) = door_span {
        emit_door(batches, &frame, door0, door1, sill, head);
    }

    // Interior depth card: the back of the tenancy, plus a lit ceiling panel.
    let card_z = -INTERIOR_DEPTH_M;
    emit_tiled(
        batches,
        &frame,
        recipe.interior_card,
        [
            frame.p(0.12, sill + 0.05, card_z),
            frame.p(len - 0.12, sill + 0.05, card_z),
            frame.p(len - 0.12, head, card_z),
            frame.p(0.12, head, card_z),
        ],
        [
            Vec2::new(0.0, 0.0),
            Vec2::new(len, 0.0),
            Vec2::new(len, head - sill),
            Vec2::new(0.0, head - sill),
        ],
        frame.n,
    );
    for (x, sign) in [(0.12_f32, 1.0_f32), (len - 0.12, -1.0)] {
        emit_tiled(
            batches,
            &frame,
            ShopSurface::REVEAL,
            [
                frame.p(x, sill, -GLAZING_RECESS_M),
                frame.p(x, sill, card_z),
                frame.p(x, head, card_z),
                frame.p(x, head, -GLAZING_RECESS_M),
            ],
            [
                Vec2::new(GLAZING_RECESS_M, 0.0),
                Vec2::new(-card_z, 0.0),
                Vec2::new(-card_z, head - sill),
                Vec2::new(GLAZING_RECESS_M, head - sill),
            ],
            frame.u * sign,
        );
    }
    emit_tiled(
        batches,
        &frame,
        ShopSurface::NEUTRAL,
        [
            frame.p(0.12, sill, -GLAZING_RECESS_M),
            frame.p(len - 0.12, sill, -GLAZING_RECESS_M),
            frame.p(len - 0.12, sill, card_z),
            frame.p(0.12, sill, card_z),
        ],
        [
            Vec2::new(0.12, GLAZING_RECESS_M),
            Vec2::new(len - 0.12, GLAZING_RECESS_M),
            Vec2::new(len - 0.12, -card_z),
            Vec2::new(0.12, -card_z),
        ],
        Vec3::Y,
    );
    if recipe.lit_panel {
        // Upper warm ceiling strip + mid-height counter glow for strong
        // warm-interior vs. cool-exterior contrast (Hitman 3 Chongqing style).
        emit_tiled(
            batches,
            &frame,
            ShopSurface::INTERIOR_PANEL,
            [
                frame.p(0.26, head - 0.56, card_z + 0.04),
                frame.p(len - 0.26, head - 0.56, card_z + 0.04),
                frame.p(len - 0.26, head - 0.14, card_z + 0.04),
                frame.p(0.26, head - 0.14, card_z + 0.04),
            ],
            [
                Vec2::new(0.26, head - 0.56),
                Vec2::new(len - 0.26, head - 0.56),
                Vec2::new(len - 0.26, head - 0.14),
                Vec2::new(0.26, head - 0.14),
            ],
            frame.n,
        );
        let counter_y0 = sill + 0.92;
        let counter_y1 = sill + 1.24;
        emit_tiled(
            batches,
            &frame,
            ShopSurface::INTERIOR_PANEL,
            [
                frame.p(0.38, counter_y0, card_z + 0.06),
                frame.p(len - 0.38, counter_y0, card_z + 0.06),
                frame.p(len - 0.38, counter_y1, card_z + 0.06),
                frame.p(0.38, counter_y1, card_z + 0.06),
            ],
            [
                Vec2::new(0.38, counter_y0),
                Vec2::new(len - 0.38, counter_y0),
                Vec2::new(len - 0.38, counter_y1),
                Vec2::new(0.38, counter_y1),
            ],
            frame.n,
        );
    }

    // Shutter box above a closed service bay, with underside return.
    if recipe.shutter {
        let x0 = 0.05;
        let x1 = len - 0.05;
        emit_tiled(
            batches,
            &frame,
            ShopSurface::SHUTTER_HOUSING,
            [
                frame.p(x0, head, 0.06),
                frame.p(x1, head, 0.06),
                frame.p(x1, head + 0.24, 0.06),
                frame.p(x0, head + 0.24, 0.06),
            ],
            [
                Vec2::new(x0, head),
                Vec2::new(x1, head),
                Vec2::new(x1, head + 0.24),
                Vec2::new(x0, head + 0.24),
            ],
            frame.n,
        );
        emit_tiled(
            batches,
            &frame,
            ShopSurface::SHUTTER_HOUSING,
            [
                frame.p(x0, head, 0.06),
                frame.p(x0, head, -0.14),
                frame.p(x1, head, -0.14),
                frame.p(x1, head, 0.06),
            ],
            [
                Vec2::new(x0, 0.0),
                Vec2::new(x0, 0.20),
                Vec2::new(x1, 0.20),
                Vec2::new(x1, 0.0),
            ],
            down,
        );
    }

    // Sign band.  A neighbouring corner owner shortens the board instead of
    // letting two flat signs fight over the return.
    let inset_start = SIGN_INSET_M
        + if bay.corner_at_start && bay.corner == CornerRole::Neighbour {
            CORNER_RETURN_M
        } else {
            0.0
        };
    let inset_end = SIGN_INSET_M
        + if bay.corner_at_end && bay.corner == CornerRole::Neighbour {
            CORNER_RETURN_M
        } else {
            0.0
        };
    let band_x0 = inset_start;
    let band_x1 = (len - inset_end).max(inset_start + 0.6);
    let board = push_board(
        batches,
        &frame,
        ShopSurface::sign_board(bay.tenant),
        [
            frame.p(band_x0, band_bottom, 0.07),
            frame.p(band_x1, band_bottom, 0.07),
            frame.p(band_x1, band_top, 0.07),
            frame.p(band_x0, band_top, 0.07),
        ],
        frame.n,
    );
    emit_band_edges(batches, &frame, band_x0, band_x1, band_bottom, band_top);
    let centre = board.corners.iter().fold(Vec3::ZERO, |acc, p| acc + *p) / 4.0;
    signs.push(SignSocket {
        id: format!("sign:{}:band:{}", bay.lot_id, bay.index),
        lot_id: bay.lot_id.clone(),
        bay_index: bay.index,
        tenant: bay.tenant,
        kind: SignKind::Band,
        surface: ShopSurface::sign_board(bay.tenant),
        center_m: [centre.x, centre.y, centre.z],
        half_m: [
            (band_x1 - band_x0) * 0.5,
            (band_top - band_bottom) * 0.5,
            0.02,
        ],
        yaw_rad: frame.u.z.atan2(frame.u.x),
        no_collision: true,
        min_clearance_m: band_bottom + frame.deck0 - bay.deck_low_m,
    });

    // Corner return: the owner wraps the board around the return.
    if bay.corner == CornerRole::Owner {
        let (x, sign) = if bay.corner_at_start {
            (0.0_f32, 1.0_f32)
        } else {
            (len, -1.0)
        };
        emit_tiled(
            batches,
            &frame,
            ShopSurface::sign_board(bay.tenant),
            [
                frame.p(x, band_bottom, 0.07),
                frame.p(x, band_bottom, -CORNER_RETURN_M),
                frame.p(x, band_top, -CORNER_RETURN_M),
                frame.p(x, band_top, 0.07),
            ],
            [
                Vec2::new(0.0, 0.0),
                Vec2::new(CORNER_RETURN_M, 0.0),
                Vec2::new(CORNER_RETURN_M, band_top - band_bottom),
                Vec2::new(0.0, band_top - band_bottom),
            ],
            frame.u * sign,
        );
        emit_corner_pier(batches, &frame, x, band_top - frame.deck_rel(x));
    }

    // Awning: sloped canopy with varied projection, pitch and oxblood/teal
    // alternation, staying strictly inside `AWNING_PROJECT_M`.
    if bay.awning {
        let x0 = 0.08;
        let x1 = len - 0.08;
        let proj = (0.78 + ((bay_hash >> 8) % 5) as f32 * 0.0675).min(AWNING_PROJECT_M);
        let drop = 0.24 + ((bay_hash >> 12) % 4) as f32 * 0.045;
        let awning_surface = if bay.recipe == ShopRecipe::SmallEatery && (bay_hash & 2) != 0 {
            ShopSurface::AWNING_OXBLOOD
        } else {
            recipe.awning_surface
        };
        let high = sill + SHOP_HEAD_M - 0.02;
        let low = high - drop;
        emit_tiled(
            batches,
            &frame,
            awning_surface,
            [
                frame.p(x0, high, -0.12),
                frame.p(x1, high, -0.12),
                frame.p(x1, low, proj),
                frame.p(x0, low, proj),
            ],
            [
                Vec2::new(x0, 0.0),
                Vec2::new(x1, 0.0),
                Vec2::new(x1, proj + 0.12),
                Vec2::new(x0, proj + 0.12),
            ],
            (frame.u.cross(Vec3::new(0.0, low - high, proj + 0.12))).normalize_or_zero(),
        );
        emit_tiled(
            batches,
            &frame,
            awning_surface,
            [
                frame.p(x0, low, proj),
                frame.p(x1, low, proj),
                frame.p(x1, low - 0.20, proj),
                frame.p(x0, low - 0.20, proj),
            ],
            [
                Vec2::new(x0, 0.0),
                Vec2::new(x1, 0.0),
                Vec2::new(x1, 0.20),
                Vec2::new(x0, 0.20),
            ],
            frame.n,
        );
        emit_tiled(
            batches,
            &frame,
            ShopSurface::SOFFIT,
            [
                frame.p(x0, high, -0.12),
                frame.p(x0, low, proj),
                frame.p(x1, low, proj),
                frame.p(x1, high, -0.12),
            ],
            [
                Vec2::new(x0, 0.0),
                Vec2::new(x0, proj + 0.12),
                Vec2::new(x1, proj + 0.12),
                Vec2::new(x1, 0.0),
            ],
            down,
        );
        // Side steel support struts connecting the canopy back into the pier line.
        for (sx, sign) in [(x0 + 0.06, 1.0_f32), (x1 - 0.06, -1.0_f32)] {
            emit_tiled(
                batches,
                &frame,
                ShopSurface::MULLION,
                [
                    frame.p(sx, low - 0.03, proj * 0.88),
                    frame.p(sx, low + 0.02, proj * 0.88),
                    frame.p(sx, high - 0.22, -0.12),
                    frame.p(sx, high - 0.27, -0.12),
                ],
                [
                    Vec2::new(0.0, 0.0),
                    Vec2::new(0.05, 0.0),
                    Vec2::new(0.05, proj + 0.12),
                    Vec2::new(0.0, proj + 0.12),
                ],
                frame.u * sign,
            );
        }
    }

    // Projecting blade sign, mounted on the start pier, staggered slightly for
    // Hitman 3 Chongqing vertical sign rhythm while preserving clearances.
    if bay.blade_sign {
        let blade = tenant_blade_surface(bay.tenant);
        let stagger_y = if in_corridor {
            ((bay_hash >> 16) % 4) as f32 * 0.12
        } else {
            ((bay_hash >> 16) % 3) as f32 * 0.08
        };
        let blade_proj = (0.50 + ((bay_hash >> 20) % 4) as f32 * 0.06).min(0.68);
        let y0 = sill + BLADE_BOTTOM_M + stagger_y;
        let y1 = y0 + BLADE_HEIGHT_M;
        let xa = -BLADE_WIDTH_M * 0.5;
        let xb = BLADE_WIDTH_M * 0.5;
        let z0 = 0.10;
        let z1 = z0 + blade_proj;
        for (x, sign) in [(xa, -1.0_f32), (xb, 1.0_f32)] {
            emit_fitted(
                batches,
                &frame,
                blade,
                [
                    frame.p(x, y0, z0),
                    frame.p(x, y0, z1),
                    frame.p(x, y1, z1),
                    frame.p(x, y1, z0),
                ],
                [
                    Vec2::new(0.0, 0.0),
                    Vec2::new(1.0, 0.0),
                    Vec2::new(1.0, 1.0),
                    Vec2::new(0.0, 1.0),
                ],
                frame.u * sign,
            );
        }
        // Closed blade-sign cabinet edges (front, back, top, bottom) so it never
        // reads as two floating paper-thin quads.
        emit_tiled(
            batches,
            &frame,
            ShopSurface::SIGN_EDGE,
            [
                frame.p(xa, y0, z1),
                frame.p(xb, y0, z1),
                frame.p(xb, y1, z1),
                frame.p(xa, y1, z1),
            ],
            [
                Vec2::new(0.0, 0.0),
                Vec2::new(BLADE_WIDTH_M, 0.0),
                Vec2::new(BLADE_WIDTH_M, BLADE_HEIGHT_M),
                Vec2::new(0.0, BLADE_HEIGHT_M),
            ],
            frame.n,
        );
        emit_tiled(
            batches,
            &frame,
            ShopSurface::SIGN_EDGE,
            [
                frame.p(xb, y0, z0),
                frame.p(xa, y0, z0),
                frame.p(xa, y1, z0),
                frame.p(xb, y1, z0),
            ],
            [
                Vec2::new(0.0, 0.0),
                Vec2::new(BLADE_WIDTH_M, 0.0),
                Vec2::new(BLADE_WIDTH_M, BLADE_HEIGHT_M),
                Vec2::new(0.0, BLADE_HEIGHT_M),
            ],
            -frame.n,
        );
        emit_tiled(
            batches,
            &frame,
            ShopSurface::SIGN_EDGE,
            [
                frame.p(xa, y1, z0),
                frame.p(xb, y1, z0),
                frame.p(xb, y1, z1),
                frame.p(xa, y1, z1),
            ],
            [
                Vec2::new(0.0, 0.0),
                Vec2::new(BLADE_WIDTH_M, 0.0),
                Vec2::new(BLADE_WIDTH_M, blade_proj),
                Vec2::new(0.0, blade_proj),
            ],
            Vec3::Y,
        );
        emit_tiled(
            batches,
            &frame,
            ShopSurface::SIGN_EDGE,
            [
                frame.p(xa, y0, z1),
                frame.p(xb, y0, z1),
                frame.p(xb, y0, z0),
                frame.p(xa, y0, z0),
            ],
            [
                Vec2::new(0.0, 0.0),
                Vec2::new(BLADE_WIDTH_M, 0.0),
                Vec2::new(BLADE_WIDTH_M, blade_proj),
                Vec2::new(0.0, blade_proj),
            ],
            down,
        );
        // Two solid 3D steel mounting arms spanning from z = -0.12 (embedded in
        // the pier) out to z = 0.14 (clamped firmly into the blade cabinet).
        for frac in [0.18_f32, 0.82_f32] {
            let by = y0 + BLADE_HEIGHT_M * frac;
            emit_solid_box(
                batches,
                &frame,
                ShopSurface::MULLION,
                -0.04,
                0.04,
                by - 0.04,
                by + 0.04,
                -0.12,
                0.14,
            );
        }
        let centre = frame.p(0.0, (y0 + y1) * 0.5, 0.10 + blade_proj * 0.5);
        signs.push(SignSocket {
            id: format!("sign:{}:blade:{}", bay.lot_id, bay.index),
            lot_id: bay.lot_id.clone(),
            bay_index: bay.index,
            tenant: bay.tenant,
            kind: SignKind::Blade,
            surface: blade,
            center_m: [centre.x, centre.y, centre.z],
            half_m: [
                BLADE_WIDTH_M * 0.5,
                BLADE_HEIGHT_M * 0.5,
                blade_proj * 0.5,
            ],
            yaw_rad: frame.n.z.atan2(frame.n.x),
            no_collision: true,
            min_clearance_m: y0 + frame.deck0 - bay.deck_low_m,
        });
    }
}

/// Shared pier, with a front face proud of the glass line and a downward
/// foundation skirt below the sloped pavement.
fn emit_pier(batches: &mut BatchMap, frame: &BayGeom, x: f32, height: f32) {
    let half = PIER_M * 0.5;
    let (x0, x1) = (x - half, x + half);
    let front = 0.05;
    let back = -PIER_DEPTH_M;
    let base = frame.deck_rel(x) - PLINTH_SKIRT_DROP_M;
    let top = frame.deck_rel(x) + height.max(0.4);
    emit_tiled(
        batches,
        frame,
        ShopSurface::PIER_STONE,
        [
            frame.p(x0, base, front),
            frame.p(x1, base, front),
            frame.p(x1, top, front),
            frame.p(x0, top, front),
        ],
        [
            Vec2::new(x0, base),
            Vec2::new(x1, base),
            Vec2::new(x1, top),
            Vec2::new(x0, top),
        ],
        frame.n,
    );
    for (edge, sign) in [(x0, -1.0_f32), (x1, 1.0)] {
        emit_tiled(
            batches,
            frame,
            ShopSurface::PIER_STONE,
            [
                frame.p(edge, base, front),
                frame.p(edge, base, back),
                frame.p(edge, top, back),
                frame.p(edge, top, front),
            ],
            [
                Vec2::new(front, base),
                Vec2::new(back, base),
                Vec2::new(back, top),
                Vec2::new(front, top),
            ],
            frame.u * sign,
        );
    }
    emit_tiled(
        batches,
        frame,
        ShopSurface::PIER_STONE,
        [
            frame.p(x0, top, front),
            frame.p(x1, top, front),
            frame.p(x1, top, back),
            frame.p(x0, top, back),
        ],
        [
            Vec2::new(x0, front),
            Vec2::new(x1, front),
            Vec2::new(x1, back),
            Vec2::new(x0, back),
        ],
        Vec3::Y,
    );
}

fn emit_corner_pier(batches: &mut BatchMap, frame: &BayGeom, x: f32, height: f32) {
    let base = frame.deck_rel(x) - PLINTH_SKIRT_DROP_M;
    let top = frame.deck_rel(x) + height.max(0.4);
    let (za, zb) = (0.07_f32, -CORNER_RETURN_M);
    emit_tiled(
        batches,
        frame,
        ShopSurface::PIER_STONE,
        [
            frame.p(x - CORNER_RETURN_M * 0.5, base, za),
            frame.p(x + CORNER_RETURN_M * 0.5, base, za),
            frame.p(x + CORNER_RETURN_M * 0.5, top, za),
            frame.p(x - CORNER_RETURN_M * 0.5, top, za),
        ],
        [
            Vec2::new(za, base),
            Vec2::new(za, base),
            Vec2::new(za, top),
            Vec2::new(za, top),
        ],
        frame.n,
    );
    emit_tiled(
        batches,
        frame,
        ShopSurface::PIER_STONE,
        [
            frame.p(x - CORNER_RETURN_M * 0.5, base, za),
            frame.p(x - CORNER_RETURN_M * 0.5, base, zb),
            frame.p(x - CORNER_RETURN_M * 0.5, top, zb),
            frame.p(x - CORNER_RETURN_M * 0.5, top, za),
        ],
        [
            Vec2::new(za, base),
            Vec2::new(zb, base),
            Vec2::new(zb, top),
            Vec2::new(za, top),
        ],
        frame.u * -1.0,
    );
}

fn emit_mullion(batches: &mut BatchMap, frame: &BayGeom, x: f32, sill: f32, head: f32, z: f32) {
    let half = 0.035;
    let depth = 0.05;
    emit_tiled(
        batches,
        frame,
        ShopSurface::MULLION,
        [
            frame.p(x - half, sill, z + depth),
            frame.p(x + half, sill, z + depth),
            frame.p(x + half, head, z + depth),
            frame.p(x - half, head, z + depth),
        ],
        [
            Vec2::new(x - half, sill),
            Vec2::new(x + half, sill),
            Vec2::new(x + half, head),
            Vec2::new(x - half, head),
        ],
        frame.n,
    );
}

/// Closed 3D box in bay-local coordinates, used for mounting brackets and
/// backing cabinets so no sign or bracket looks paper-thin or detached.
#[allow(clippy::too_many_arguments)]
fn emit_solid_box(
    batches: &mut BatchMap,
    frame: &BayGeom,
    surface: ShopSurface,
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
    z0: f32,
    z1: f32,
) {
    let dx = (x1 - x0).abs();
    let dy = (y1 - y0).abs();
    let dz = (z1 - z0).abs();
    // Front (+n) and back (-n).
    emit_tiled(
        batches,
        frame,
        surface,
        [
            frame.p(x0, y0, z1),
            frame.p(x1, y0, z1),
            frame.p(x1, y1, z1),
            frame.p(x0, y1, z1),
        ],
        [
            Vec2::new(0.0, 0.0),
            Vec2::new(dx, 0.0),
            Vec2::new(dx, dy),
            Vec2::new(0.0, dy),
        ],
        frame.n,
    );
    emit_tiled(
        batches,
        frame,
        surface,
        [
            frame.p(x1, y0, z0),
            frame.p(x0, y0, z0),
            frame.p(x0, y1, z0),
            frame.p(x1, y1, z0),
        ],
        [
            Vec2::new(0.0, 0.0),
            Vec2::new(dx, 0.0),
            Vec2::new(dx, dy),
            Vec2::new(0.0, dy),
        ],
        -frame.n,
    );
    // Left (-u) and right (+u).
    emit_tiled(
        batches,
        frame,
        surface,
        [
            frame.p(x0, y0, z0),
            frame.p(x0, y0, z1),
            frame.p(x0, y1, z1),
            frame.p(x0, y1, z0),
        ],
        [
            Vec2::new(0.0, 0.0),
            Vec2::new(dz, 0.0),
            Vec2::new(dz, dy),
            Vec2::new(0.0, dy),
        ],
        -frame.u,
    );
    emit_tiled(
        batches,
        frame,
        surface,
        [
            frame.p(x1, y0, z1),
            frame.p(x1, y0, z0),
            frame.p(x1, y1, z0),
            frame.p(x1, y1, z1),
        ],
        [
            Vec2::new(0.0, 0.0),
            Vec2::new(dz, 0.0),
            Vec2::new(dz, dy),
            Vec2::new(0.0, dy),
        ],
        frame.u,
    );
    // Top (+Y) and bottom (-Y).
    emit_tiled(
        batches,
        frame,
        surface,
        [
            frame.p(x0, y1, z0),
            frame.p(x1, y1, z0),
            frame.p(x1, y1, z1),
            frame.p(x0, y1, z1),
        ],
        [
            Vec2::new(0.0, 0.0),
            Vec2::new(dx, 0.0),
            Vec2::new(dx, dz),
            Vec2::new(0.0, dz),
        ],
        Vec3::Y,
    );
    emit_tiled(
        batches,
        frame,
        surface,
        [
            frame.p(x0, y0, z1),
            frame.p(x1, y0, z1),
            frame.p(x1, y0, z0),
            frame.p(x0, y0, z0),
        ],
        [
            Vec2::new(0.0, 0.0),
            Vec2::new(dx, 0.0),
            Vec2::new(dx, dz),
            Vec2::new(0.0, dz),
        ],
        -Vec3::Y,
    );
}

/// Board surround: closed backing cabinet spanning into the pier/lintel line
/// (`z = -0.10`) plus a crisp front lip so no fascia sign ever hovers in air.
fn emit_band_edges(batches: &mut BatchMap, frame: &BayGeom, x0: f32, x1: f32, y0: f32, y1: f32) {
    let z = 0.07;
    let z_back = -0.10;
    // Closed cabinet box behind the board artwork.
    emit_solid_box(
        batches,
        frame,
        ShopSurface::SIGN_EDGE,
        x0,
        x1,
        y0,
        y1,
        z_back,
        z - 0.005,
    );
    // Subtle proud top & bottom lip rails framing the lit board face.
    emit_tiled(
        batches,
        frame,
        ShopSurface::SIGN_EDGE,
        [
            frame.p(x0, y1, z + 0.05),
            frame.p(x1, y1, z + 0.05),
            frame.p(x1, y1, z),
            frame.p(x0, y1, z),
        ],
        [
            Vec2::new(x0, z),
            Vec2::new(x1, z),
            Vec2::new(x1, z + 0.05),
            Vec2::new(x0, z + 0.05),
        ],
        Vec3::Y,
    );
    emit_tiled(
        batches,
        frame,
        ShopSurface::SIGN_EDGE,
        [
            frame.p(x0, y0, z),
            frame.p(x1, y0, z),
            frame.p(x1, y0 - 0.05, z),
            frame.p(x0, y0 - 0.05, z),
        ],
        [
            Vec2::new(x0, z),
            Vec2::new(x1, z),
            Vec2::new(x1, z + 0.05),
            Vec2::new(x0, z + 0.05),
        ],
        -Vec3::Y,
    );
}

/// Frame the shop's own door, recessed into the opening.
fn emit_door(batches: &mut BatchMap, frame: &BayGeom, x0: f32, x1: f32, sill: f32, head: f32) {
    let z = -GLAZING_RECESS_M + 0.04;
    let top = sill + SHOP_DOOR_HEIGHT_M;
    emit_tiled(
        batches,
        frame,
        ShopSurface::MULLION,
        [
            frame.p(x0 - 0.06, sill, z),
            frame.p(x0, sill, z),
            frame.p(x0, top + 0.08, z),
            frame.p(x0 - 0.06, top + 0.08, z),
        ],
        [
            Vec2::new(x0, sill),
            Vec2::new(x0, sill),
            Vec2::new(x0, top),
            Vec2::new(x0, top),
        ],
        frame.n,
    );
    emit_tiled(
        batches,
        frame,
        ShopSurface::MULLION,
        [
            frame.p(x1, sill, z),
            frame.p(x1 + 0.06, sill, z),
            frame.p(x1 + 0.06, top + 0.08, z),
            frame.p(x1, top + 0.08, z),
        ],
        [
            Vec2::new(x1, sill),
            Vec2::new(x1, sill),
            Vec2::new(x1, top),
            Vec2::new(x1, top),
        ],
        frame.n,
    );
    emit_tiled(
        batches,
        frame,
        ShopSurface::GLAZING_DARK,
        [
            frame.p(x0 + 0.04, sill + 0.02, z + 0.02),
            frame.p(x1 - 0.04, sill + 0.02, z + 0.02),
            frame.p(x1 - 0.04, top, z + 0.02),
            frame.p(x0 + 0.04, top, z + 0.02),
        ],
        [
            Vec2::new(x0, 0.0),
            Vec2::new(x1, 0.0),
            Vec2::new(x1, top - sill),
            Vec2::new(x0, top - sill),
        ],
        frame.n,
    );
    let transom = head - (top + 0.08);
    if transom > 0.15 {
        emit_tiled(
            batches,
            frame,
            ShopSurface::GLAZING_LIT,
            [
                frame.p(x0, top + 0.08, z),
                frame.p(x1, top + 0.08, z),
                frame.p(x1, head - 0.04, z),
                frame.p(x0, head - 0.04, z),
            ],
            [
                Vec2::new(x0, top),
                Vec2::new(x1, top),
                Vec2::new(x1, head),
                Vec2::new(x0, head),
            ],
            frame.n,
        );
    }
}

// ---------------------------------------------------------------------------
// Planner
// ---------------------------------------------------------------------------

/// Frontage stations are 0..length (the contract's convention); section samples
/// are station0-based so a clipped way resumes instead of restarting.  Every
/// conversion goes through this pair.
fn abs_station(section: &Section, local: f32) -> f32 {
    section.station0_m + local
}

fn local_station(section: &Section, station: f32) -> f32 {
    station - section.station0_m
}

fn skip_for(frontage: &Frontage, reason: SkipReason, detail: impl Into<String>) -> ShopSkip {
    ShopSkip {
        lot_id: frontage.lot_id.clone(),
        section_id: frontage.section_id.clone(),
        reason,
        detail: detail.into(),
    }
}

/// Widen a reserved envelope into a station span on this frontage.
fn obstacle_from_envelope(
    envelope: &WorldEnvelope,
    section: &Section,
    side: Side,
    s0: f32,
    s1: f32,
) -> Option<ObstacleSpan> {
    let (a, b) = envelope_span(envelope, section, side)?;
    let (a, b) = (local_station(section, a), local_station(section, b));
    let low = a.min(b).max(s0);
    let high = a.max(b).min(s1);
    if high <= low + 0.05 {
        return None;
    }
    Some(ObstacleSpan {
        s0: low,
        s1: high,
        kind: ObstacleKind::from_envelope(envelope.purpose),
    })
}

impl ObstacleKind {
    fn from_envelope(purpose: EnvelopePurpose) -> Self {
        match purpose {
            EnvelopePurpose::Door => Self::Entry,
            EnvelopePurpose::TreePit => Self::Pit,
            EnvelopePurpose::Crossing => Self::Crossing,
            EnvelopePurpose::SignalVisibility => Self::Pole,
            EnvelopePurpose::Landmark => Self::Reserved,
            _ => Self::Reserved,
        }
    }
}

/// True when a road deck above this bay leaves less headroom than the kit needs.
fn deck_overhead(
    document: &StreetDocument,
    footprint: &[[f32; 2]],
    deck_y: f32,
    required: f32,
    base_layer: i32,
) -> Option<String> {
    for envelope in &document.envelopes {
        if envelope.purpose != EnvelopePurpose::Road {
            continue;
        }
        // Only a *higher deck* is overhead.  The road envelope of a ground way
        // that merely rises beside the frontage (a ramp, a junction approach)
        // overlaps the shop band at the same layer and is not a deck at all;
        // treating it as one skipped two gold-route frontages that have full
        // headroom above them.
        let layer = envelope
            .surface_id
            .strip_prefix("road:")
            .and_then(|id| document.section(id))
            .map(|section| section.layer);
        if let Some(layer) = layer {
            if layer <= base_layer {
                continue;
            }
        }
        let headroom = envelope.y_min_m - deck_y;
        if headroom <= 0.15 || headroom >= required {
            continue;
        }
        if polygons_overlap(footprint, &envelope.polygon_xz) {
            return Some(envelope.surface_id.clone());
        }
    }
    None
}

/// XZ band between the front plane and `depth` metres behind it.
fn band_polygon(section: &Section, side: Side, s0: f32, s1: f32, depth: f32) -> Vec<[f32; 2]> {
    let Some(a) = front_point(section, side, abs_station(section, s0)) else {
        return Vec::new();
    };
    let Some(b) = front_point(section, side, abs_station(section, s1)) else {
        return Vec::new();
    };
    let Some(n) = outward_normal(section, side, abs_station(section, (s0 + s1) * 0.5)) else {
        return Vec::new();
    };
    let inner = |point: Vec3| [point.x - n.x * depth, point.z - n.z * depth];
    vec![[a.x, a.z], [b.x, b.z], inner(b), inner(a)]
}

/// Plan the shopfronts of one street document.
pub fn plan_shopfronts(document: &StreetDocument, options: &ShopOptions) -> ShopfrontPlan {
    let sections: BTreeMap<&str, &Section> = document
        .sections
        .iter()
        .map(|section| (section.id.as_str(), section))
        .collect();
    let corners = detect_corners(document, &sections);
    let mut plan = ShopfrontPlan {
        corners: corners.clone(),
        ..ShopfrontPlan::default()
    };
    let mut order: Vec<&Frontage> = document.frontages.iter().collect();
    order.sort_by(|a, b| {
        a.section_id
            .cmp(&b.section_id)
            .then(a.s0_m.total_cmp(&b.s0_m))
            .then(a.lot_id.cmp(&b.lot_id))
    });

    for frontage in order {
        let Some(section) = sections.get(frontage.section_id.as_str()) else {
            plan.skips.push(skip_for(
                frontage,
                SkipReason::StationOutOfRange,
                "section is not in the document",
            ));
            continue;
        };
        if frontage.is_empty() {
            plan.skips.push(skip_for(
                frontage,
                SkipReason::EmptyInterval,
                "contract says no shop here",
            ));
            continue;
        }
        if !section.access.contains(&Access::Walk) {
            plan.skips.push(skip_for(
                frontage,
                SkipReason::NotWalkable,
                "section has no walk access",
            ));
            continue;
        }
        let Some(half) = front_lateral_m(section) else {
            plan.skips.push(skip_for(
                frontage,
                SkipReason::UnmeasuredWidth,
                "width_m is null; the pavement band cannot be verified",
            ));
            continue;
        };
        if half * 2.0 < frontage.clear_zone_m + 0.4 {
            plan.skips.push(skip_for(
                frontage,
                SkipReason::NoClearPath,
                format!(
                    "section is {:.2} m wide; {:.2} m clear path plus a wall does not fit",
                    half * 2.0,
                    frontage.clear_zone_m
                ),
            ));
            continue;
        }
        let length = section.length_m();
        if frontage.s0_m < -0.001 || frontage.s1_m > length + 0.001 {
            plan.skips.push(skip_for(
                frontage,
                SkipReason::StationOutOfRange,
                format!(
                    "interval {}..{} outside 0..{length:.2}",
                    frontage.s0_m, frontage.s1_m
                ),
            ));
            continue;
        }
        if options
            .reserved_hero_lots
            .iter()
            .any(|lot| lot == &frontage.lot_id)
        {
            plan.skips.push(skip_for(
                frontage,
                SkipReason::ReservedHeroFacade,
                "authored hero frontage is preserved",
            ));
            continue;
        }
        if let Some(sign) = frontage.sign_name_id.as_deref() {
            if options.reserved_hero_names.iter().any(|name| name == sign) {
                plan.skips.push(skip_for(
                    frontage,
                    SkipReason::ReservedHeroFacade,
                    format!("landmark storefront {sign} is preserved"),
                ));
                continue;
            }
            let known_name = document.name(sign).is_some();
            if !known_name || tenant_for_sign_name(sign).is_none() {
                plan.skips.push(skip_for(
                    frontage,
                    SkipReason::MissingSignName,
                    format!("contract sign {sign} has no reviewed board in the kit atlas"),
                ));
                continue;
            }
        }

        // Parcel edge midpoint, used for the reserved landmark test.
        let mid_local = (frontage.s0_m + frontage.s1_m) * 0.5;
        if options.apple_reservation {
            if let Some(point) =
                front_point(section, frontage.side, abs_station(section, mid_local))
            {
                let dx = point.x - APPLE_X;
                let dz = point.z - APPLE_Z;
                if (dx * dx + dz * dz).sqrt() <= APPLE_PLATFORM_R_M + APPLE_RESERVATION_M {
                    plan.skips.push(skip_for(
                        frontage,
                        SkipReason::ReservedLandmark,
                        "Apple Store platform and approach are preserved",
                    ));
                    continue;
                }
            }
        }

        // Obstacles: site-plan features plus the contract's reservations.
        let mut obstacles: Vec<ObstacleSpan> = Vec::new();
        for feature in &options.features {
            if feature.section_id != frontage.section_id || feature.side != frontage.side {
                continue;
            }
            let low = feature.s0_m.min(feature.s1_m).max(frontage.s0_m);
            let high = feature.s0_m.max(feature.s1_m).min(frontage.s1_m);
            if high > low {
                obstacles.push(ObstacleSpan {
                    s0: low,
                    s1: high,
                    kind: ObstacleKind::from_feature(feature.kind),
                });
            }
        }
        let mut shop_door: Option<(f32, f32)> = None;
        for envelope in &document.envelopes {
            let own_door = envelope.purpose == EnvelopePurpose::Door
                && envelope.surface_id.contains(&frontage.lot_id);
            if own_door {
                if let Some(span) = obstacle_from_envelope(
                    envelope,
                    section,
                    frontage.side,
                    frontage.s0_m,
                    frontage.s1_m,
                ) {
                    shop_door = Some((span.s0, span.s1));
                }
                continue;
            }
            match envelope.purpose {
                EnvelopePurpose::Door
                | EnvelopePurpose::TreePit
                | EnvelopePurpose::Crossing
                | EnvelopePurpose::SignalVisibility
                | EnvelopePurpose::Landmark => {
                    if let Some(span) = obstacle_from_envelope(
                        envelope,
                        section,
                        frontage.side,
                        frontage.s0_m,
                        frontage.s1_m,
                    ) {
                        obstacles.push(span);
                    }
                }
                _ => {}
            }
        }

        // Cheap, correct 3D test before anything is planned: a deck above the
        // bay with no headroom means no shop here, however close the parcel is.
        let s0_abs = abs_station(section, frontage.s0_m);
        let s1_abs = abs_station(section, frontage.s1_m);
        let deck_start = deck_y(section, s0_abs).unwrap_or(frontage.door_y_m);
        let deck_end = deck_y(section, s1_abs).unwrap_or(frontage.door_y_m);
        let deck_high = deck_start.max(deck_end);
        let footprint = band_polygon(
            section,
            frontage.side,
            frontage.s0_m,
            frontage.s1_m,
            INTERIOR_DEPTH_M,
        );
        if !footprint.is_empty() {
            if let Some(deck) = deck_overhead(
                document,
                &footprint,
                deck_high,
                SHOP_TOTAL_HEIGHT_M + PLINTH_STEP_MAX_M,
                section.layer,
            ) {
                plan.skips.push(skip_for(
                    frontage,
                    SkipReason::UnderElevatedDeck,
                    format!("deck {deck} leaves no shop headroom above y={deck_high:.2} m"),
                ));
                continue;
            }
        }

        let runs = usable_runs(frontage.s0_m, frontage.s1_m, &obstacles);
        let seed = format!(
            "{}|{}|{:?}",
            frontage.lot_id, frontage.section_id, frontage.side
        );
        let fixed_tenant = frontage
            .sign_name_id
            .as_deref()
            .and_then(tenant_for_sign_name);
        let base_tenant = fixed_tenant.unwrap_or((stable_hash(&seed, 0x7E11) % 8) as usize);
        // One door per lot: the owner supplies the station, and exactly one bay
        // contains it.  Spreading it over every overlapping bay would open three
        // doorways into one tenancy.
        let door_centre = shop_door.map(|(a, b)| (a + b) * 0.5);
        let mut bays: Vec<ShopBay> = Vec::new();
        let mut bay_index = 0usize;
        for run in &runs {
            let widths = bay_widths(&seed, run.width());
            if widths.is_empty() {
                continue;
            }
            let mut cursor = run.s0;
            for width in widths {
                let bay_s0 = cursor;
                let bay_s1 = (cursor + width).min(run.s1);
                cursor = bay_s1;
                if bay_s1 - bay_s0 < BAY_MIN_M - 0.01 {
                    continue;
                }
                let contains_door = door_centre
                    .map(|centre| centre >= bay_s0 && centre < bay_s1)
                    .unwrap_or(false);
                let Some((sill, deck_low, deck_high_bay, slope)) =
                    bay_thresholds(section, frontage, bay_s0, bay_s1, contains_door, shop_door)
                else {
                    plan.skips.push(skip_for(
                        frontage,
                        SkipReason::ThresholdTooHigh,
                        format!(
                            "door sill {:.3} m is more than {DOOR_STEP_MAX_M} m above the pavement at {bay_s0:.1}..{bay_s1:.1}",
                            frontage.door_y_m
                        ),
                    ));
                    bays.clear();
                    break;
                };
                let tenant = fixed_tenant.unwrap_or((base_tenant + bay_index * 3) % 8);
                let recipe = SHOP_TENANTS[tenant].recipe;
                let style = recipe.plan();
                let chunk = front_point(
                    section,
                    frontage.side,
                    abs_station(section, (bay_s0 + bay_s1) * 0.5),
                )
                .map(|point| chunk_of(point.x, point.z))
                .unwrap_or([0, 0]);
                let (corner, corner_at_start, corner_at_end) =
                    corner_role(&corners, frontage, bay_s0, bay_s1);
                bays.push(ShopBay {
                    lot_id: frontage.lot_id.clone(),
                    section_id: frontage.section_id.clone(),
                    side: frontage.side,
                    index: bay_index,
                    s0_m: bay_s0,
                    s1_m: bay_s1,
                    width_m: bay_s1 - bay_s0,
                    deck_start_m: deck_y(section, abs_station(section, bay_s0)).unwrap_or(deck_low),
                    deck_end_m: deck_y(section, abs_station(section, bay_s1))
                        .unwrap_or(deck_high_bay),
                    deck_low_m: deck_low,
                    deck_high_m: deck_high_bay,
                    slope,
                    sill_y_m: sill,
                    plinth_low_m: sill - deck_low,
                    plinth_high_m: sill - deck_high_bay,
                    recipe,
                    tenant,
                    door: contains_door,
                    awning: style.awning,
                    blade_sign: style.blade_sign,
                    shuttered: style.shutter,
                    close_pier: false,
                    corner,
                    corner_at_start,
                    corner_at_end,
                    chunk,
                });
                bay_index += 1;
            }
        }
        if bays.is_empty() {
            plan.skips.push(skip_for(
                frontage,
                SkipReason::TooNarrow,
                format!(
                    "no usable run reaches {BAY_MIN_M} m after {} obstacle(s)",
                    obstacles.len()
                ),
            ));
            continue;
        }
        // The last bay uphill closes the row with a pier.
        if let Some(last) = bays.last_mut() {
            last.close_pier = true;
        }
        // A lot without a door reservation still needs an entrance: the bay
        // nearest the lot midpoint carries it, chosen by station, not by XZ.
        if door_centre.is_none() {
            let mid = (frontage.s0_m + frontage.s1_m) * 0.5;
            if let Some((index, _)) = bays.iter().enumerate().min_by(|a, b| {
                let da = ((a.1.s0_m + a.1.s1_m) * 0.5 - mid).abs();
                let db = ((b.1.s0_m + b.1.s1_m) * 0.5 - mid).abs();
                da.total_cmp(&db)
            }) {
                bays[index].door = true;
            }
        }
        for bay in &bays {
            if bay.door {
                plan.doorways.push(Doorway {
                    lot_id: bay.lot_id.clone(),
                    section_id: bay.section_id.clone(),
                    side: bay.side,
                    s0_m: bay.s0_m + (bay.width_m - SHOP_DOOR_WIDTH_M) * 0.5,
                    s1_m: bay.s0_m + (bay.width_m + SHOP_DOOR_WIDTH_M) * 0.5,
                    sill_y_m: bay.sill_y_m,
                    contract_door_y_m: frontage.door_y_m,
                    step_m: bay.sill_y_m - bay.deck_high_m,
                    width_m: SHOP_DOOR_WIDTH_M,
                });
            }
        }
        plan.clear_paths
            .push(clear_path(section, frontage, half, frontage.clear_zone_m));
        plan.bays.append(&mut bays);
    }

    // Geometry, then the batches sorted by chunk and tile.
    let mut batches: BatchMap = BTreeMap::new();
    for bay in &plan.bays {
        let Some(section) = sections.get(bay.section_id.as_str()) else {
            continue;
        };
        emit_bay(&mut batches, &mut plan.signs, section, bay);
    }
    plan.batches = batches
        .into_iter()
        .filter(|(_, builder)| !builder.is_empty())
        .map(|((chunk, surface, _panel), builder)| ShopBatch {
            chunk,
            surface,
            mesh: builder.into_cpu(),
        })
        .collect();
    plan.signs
        .sort_by(|a, b| a.id.cmp(&b.id).then(a.kind.id().cmp(b.kind.id())));
    plan
}

/// Deck range, sill and plinth for one bay.  A door bay must match the contract's
/// door sill; other bays step within one riser of their own pavement.
fn bay_thresholds(
    section: &Section,
    frontage: &Frontage,
    s0: f32,
    s1: f32,
    has_door: bool,
    door_span: Option<(f32, f32)>,
) -> Option<(f32, f32, f32, f32)> {
    let mut decks: Vec<f32> = Vec::new();
    for step in 0..=4 {
        let t = step as f32 / 4.0;
        let station = abs_station(section, s0 + (s1 - s0) * t);
        decks.push(deck_y(section, station)?);
    }
    let deck_low = decks.iter().copied().fold(f32::MAX, f32::min);
    let deck_high = decks.iter().copied().fold(f32::MIN, f32::max);
    let slope = (deck_high - deck_low) / (s1 - s0).max(0.01);
    let (sill, threshold_deck) = if has_door {
        let door = door_span.unwrap_or((s0, s1));
        let door_mid = ((door.0 + door.1) * 0.5).clamp(s0, s1);
        let at_door = deck_y(section, abs_station(section, door_mid))?;
        (
            frontage.door_y_m.max(deck_high + PLINTH_STEP_MIN_M),
            at_door,
        )
    } else {
        let low = deck_high + PLINTH_STEP_MIN_M;
        let high = deck_high + PLINTH_STEP_MAX_M;
        (frontage.door_y_m.clamp(low, high), deck_high)
    };
    let step = sill - threshold_deck;
    if has_door && step > DOOR_STEP_MAX_M {
        return None;
    }
    Some((sill, deck_low, deck_high, slope))
}

/// Corner role of a bay, from the joint ledger.
fn corner_role(
    corners: &[CornerJoint],
    frontage: &Frontage,
    s0: f32,
    s1: f32,
) -> (CornerRole, bool, bool) {
    for joint in corners {
        let (section, lot, station, role) =
            if joint.owner_lot == frontage.lot_id && joint.owner_section == frontage.section_id {
                (
                    joint.owner_section.as_str(),
                    joint.owner_lot.as_str(),
                    joint.owner_station_m,
                    CornerRole::Owner,
                )
            } else if joint.neighbour_lot == frontage.lot_id
                && joint.neighbour_section == frontage.section_id
            {
                (
                    joint.neighbour_section.as_str(),
                    joint.neighbour_lot.as_str(),
                    joint.neighbour_station_m,
                    CornerRole::Neighbour,
                )
            } else {
                continue;
            };
        let _ = (section, lot);
        let at_start = (s0 - station).abs() <= CORNER_SNAP_M;
        let at_end = (s1 - station).abs() <= CORNER_SNAP_M;
        if at_start || at_end {
            return (role, at_start, at_end);
        }
    }
    (CornerRole::None, false, false)
}

/// Pedestrian band in front of a row, so a later producer can test clearance.
fn clear_path(
    section: &Section,
    frontage: &Frontage,
    _half: f32,
    depth: f32,
) -> ClearPathReservation {
    ClearPathReservation {
        lot_id: frontage.lot_id.clone(),
        section_id: frontage.section_id.clone(),
        side: frontage.side,
        s0_m: frontage.s0_m,
        s1_m: frontage.s1_m,
        depth_m: depth,
        polygon_xz: band_polygon(section, frontage.side, frontage.s0_m, frontage.s1_m, depth),
    }
}

/// Corner joints: two frontages that reach the same traversable node with a real
/// direction change and the same deck.  A collinear seam is a continuing row, not
/// a corner.
fn detect_corners(
    document: &StreetDocument,
    sections: &BTreeMap<&str, &Section>,
) -> Vec<CornerJoint> {
    struct EndRef<'a> {
        frontage: &'a Frontage,
        section: &'a Section,
        local: f32,
        deck: f32,
    }
    let mut at_node: BTreeMap<String, Vec<EndRef<'_>>> = BTreeMap::new();
    for frontage in &document.frontages {
        let Some(section) = sections.get(frontage.section_id.as_str()) else {
            continue;
        };
        if !section.access.contains(&Access::Walk) {
            continue;
        }
        let length = section.length_m();
        for (local, port) in [
            (frontage.s0_m, section.from.clone()),
            (frontage.s1_m, section.to.clone()),
        ] {
            let at_start = local.abs() <= CORNER_SNAP_M;
            let at_end = (local - length).abs() <= CORNER_SNAP_M;
            if !at_start && !at_end {
                continue;
            }
            let Some(node) = port else { continue };
            if node.starts_with("b:") {
                continue;
            }
            let Some(deck) = deck_y(section, abs_station(section, local)) else {
                continue;
            };
            at_node.entry(node).or_default().push(EndRef {
                frontage,
                section,
                local,
                deck,
            });
        }
    }
    let mut joints = Vec::new();
    for (node, ends) in &at_node {
        for (index, first) in ends.iter().enumerate() {
            for second in ends.iter().skip(index + 1) {
                if first.frontage.lot_id == second.frontage.lot_id
                    || first.section.id == second.section.id
                {
                    continue;
                }
                if (first.deck - second.deck).abs() > 0.35 {
                    continue;
                }
                let (Some(a), Some(b)) = (
                    tangent_at(first.section, abs_station(first.section, first.local)),
                    tangent_at(second.section, abs_station(second.section, second.local)),
                ) else {
                    continue;
                };
                let turn = a.angle_between(b);
                if turn <= CORNER_ANGLE_RAD || turn >= std::f32::consts::PI - CORNER_ANGLE_RAD {
                    continue;
                }
                let (owner, neighbour) = if first.frontage.lot_id < second.frontage.lot_id {
                    (first, second)
                } else {
                    (second, first)
                };
                let (Some(p0), Some(p1)) = (
                    front_point(
                        owner.section,
                        owner.frontage.side,
                        abs_station(owner.section, owner.local),
                    ),
                    front_point(
                        neighbour.section,
                        neighbour.frontage.side,
                        abs_station(neighbour.section, neighbour.local),
                    ),
                ) else {
                    continue;
                };
                joints.push(CornerJoint {
                    node: node.clone(),
                    owner_lot: owner.frontage.lot_id.clone(),
                    neighbour_lot: neighbour.frontage.lot_id.clone(),
                    owner_section: owner.section.id.clone(),
                    neighbour_section: neighbour.section.id.clone(),
                    corner_xz: [(p0.x + p1.x) * 0.5, (p0.z + p1.z) * 0.5],
                    deck_y_m: (owner.deck + neighbour.deck) * 0.5,
                    turn_rad: turn,
                    owner_station_m: owner.local,
                    neighbour_station_m: neighbour.local,
                });
            }
        }
    }
    joints.sort_by(|a, b| {
        (a.node.as_str(), a.owner_lot.as_str()).cmp(&(b.node.as_str(), b.owner_lot.as_str()))
    });
    joints
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::city_chunks::cq_street_contract::{
        Coverage, NameEntry, NameKind, Oneway, WidthSource,
    };

    pub(crate) fn section(
        id: &str,
        from: Option<&str>,
        to: Option<&str>,
        layer: i32,
        xyz: Vec<[f32; 3]>,
        width: Option<f32>,
    ) -> Section {
        Section {
            id: id.to_string(),
            parent: format!("w:{id}"),
            from: from.map(str::to_string),
            to: to.map(str::to_string),
            surface_id: format!("ground:{id}"),
            layer,
            access: vec![Access::Walk, Access::Drive],
            xyz_m: xyz,
            station0_m: 0.0,
            width_m: width,
            width_source: WidthSource::Authored,
            material: "asphalt".to_string(),
            forward_lanes: 1,
            backward_lanes: 1,
            oneway: Oneway::TwoWay,
            name_id: None,
            clipped: false,
        }
    }

    pub(crate) fn walk_section(id: &str, xyz: Vec<[f32; 3]>, width: Option<f32>) -> Section {
        let mut section = section(id, None, None, 0, xyz, width);
        section.access = vec![Access::Walk];
        section.forward_lanes = 0;
        section.backward_lanes = 0;
        section
    }

    pub(crate) fn frontage(
        lot: &str,
        section: &str,
        side: Side,
        s0: f32,
        s1: f32,
        door_y: f32,
    ) -> Frontage {
        Frontage {
            lot_id: lot.to_string(),
            section_id: section.to_string(),
            side,
            s0_m: s0,
            s1_m: s1,
            door_y_m: door_y,
            clear_zone_m: CLEAR_PATH_MIN_M,
            sign_name_id: None,
        }
    }

    pub(crate) fn document(
        sections: Vec<Section>,
        frontages: Vec<Frontage>,
        envelopes: Vec<WorldEnvelope>,
    ) -> StreetDocument {
        StreetDocument {
            schema: 1,
            doc: "cq_shopfronts_test".to_string(),
            frame: "cq_slice_xz_m".to_string(),
            source_manifest: "test".to_string(),
            note: None,
            coverage: Coverage {
                polygon_xz: vec![
                    [-880.0, -370.0],
                    [1520.0, -370.0],
                    [1520.0, 1650.0],
                    [-880.0, 1650.0],
                ],
                crossing_ways: Vec::new(),
            },
            names: vec![NameEntry {
                id: "n:test".to_string(),
                zh: "测试路".to_string(),
                en: Some("Test Rd".to_string()),
                source: "authored".to_string(),
                kind: NameKind::Street,
            }],
            sections,
            junctions: Vec::new(),
            frontages,
            name_runs: Vec::new(),
            envelopes,
            crossings: Vec::new(),
            data_gaps: Vec::new(),
        }
    }

    #[test]
    fn atlas_manifest_matches_the_kit_contract() {
        use std::collections::BTreeSet;
        use std::path::Path;

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let manifest_path = root.join("assets/textures/cq_shops/atlas_manifest.json");
        let raw = std::fs::read_to_string(&manifest_path)
            .expect("atlas manifest missing; run tools/build_cq_shop_atlas.py");
        let value: serde_json::Value = serde_json::from_str(&raw).expect("manifest json");

        let tiles = value["tiles"].as_array().expect("tiles");
        assert_eq!(tiles.len(), ShopSurface::ALL.len(), "tile count drifted");
        for (index, tile) in tiles.iter().enumerate() {
            assert_eq!(tile["index"].as_u64().expect("index") as usize, index);
            assert_eq!(
                tile["id"].as_str().expect("id"),
                ShopSurface(index as u8).id(),
                "atlas tile {index} was renamed without the kit"
            );
        }

        let tenants = value["tenants"].as_array().expect("tenants");
        assert_eq!(tenants.len(), SHOP_TENANTS.len());
        for (index, tenant) in tenants.iter().enumerate() {
            assert_eq!(tenant["id"].as_str().expect("id"), SHOP_TENANTS[index].id);
            assert_eq!(tenant["zh"].as_str().expect("zh"), SHOP_TENANTS[index].zh);
            assert_eq!(
                tenant["provenance"].as_str().expect("provenance"),
                "authored_fictional",
                "a real tenant must never be shipped as fiction"
            );
        }

        let reviewed: BTreeSet<String> = value["glyphs"]["inventory"]
            .as_array()
            .expect("glyph inventory")
            .iter()
            .filter(|entry| entry["present"].as_bool().unwrap_or(false))
            .map(|entry| entry["char"].as_str().expect("char").to_string())
            .collect();
        for tenant in SHOP_TENANTS {
            for character in tenant.zh.chars() {
                assert!(
                    reviewed.contains(&character.to_string()),
                    "glyph {character} in {} was never reviewed",
                    tenant.id
                );
            }
        }

        let atlas_path = root.join("assets/textures/cq_shops/atlas.png");
        let bytes = std::fs::read(&atlas_path).expect("atlas png missing");
        let digest = ring::digest::digest(&ring::digest::SHA256, &bytes);
        let hex: String = digest
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(
            value["image_sha256"].as_str().expect("image sha"),
            hex,
            "the shipped atlas does not match its manifest"
        );
    }

    #[test]
    fn apple_landmark_approach_is_reserved() {
        // A plaza-edge frontage that runs through the landmark platform.
        let doc = document(
            vec![walk_section(
                "s:apple",
                vec![
                    [APPLE_X, 219.0, APPLE_Z - 12.0],
                    [APPLE_X, 219.0, APPLE_Z + 12.0],
                ],
                Some(6.0),
            )],
            vec![frontage(
                "lot:apple-approach",
                "s:apple",
                Side::Right,
                2.0,
                20.0,
                219.02,
            )],
            Vec::new(),
        );
        let plan = plan_shopfronts(&doc, &ShopOptions::default());
        assert!(plan.bays.is_empty(), "the Apple platform must stay clear");
        assert_eq!(plan.skip_count(SkipReason::ReservedLandmark), 1);

        // With the reservation switched off the same frontage plans normally, so
        // the skip is the landmark and not an accident of the geometry.
        let open = plan_shopfronts(
            &doc,
            &ShopOptions {
                apple_reservation: false,
                ..ShopOptions::default()
            },
        );
        assert!(!open.bays.is_empty());
    }

    #[test]
    fn fixture_frontages_fit_the_contract_interval() {
        let document = StreetDocument::fixture().expect("fixture validates");
        let plan = plan_shopfronts(&document, &ShopOptions::default());
        assert!(
            !plan.bays.is_empty(),
            "the fixture has one tenanted frontage"
        );

        let lot = "lot:cq:zhonghua-1207";
        let bays: Vec<&ShopBay> = plan.bays.iter().filter(|bay| bay.lot_id == lot).collect();
        assert!(
            bays.len() >= 2,
            "a 12 m frontage splits into at least two bays"
        );
        let mut cursor = 18.0;
        for bay in &bays {
            assert!(
                bay.s0_m >= 17.99 && bay.s1_m <= 30.01,
                "{:?}",
                (bay.s0_m, bay.s1_m)
            );
            assert!(
                (bay.width_m - (bay.s1_m - bay.s0_m)).abs() < 1e-4,
                "width must be the measured interval"
            );
            assert!(
                (BAY_MIN_M..=BAY_MAX_M).contains(&bay.width_m),
                "bay width {} is outside {BAY_MIN_M}..={BAY_MAX_M}",
                bay.width_m
            );
            assert!(
                (bay.s0_m - cursor).abs() < 0.01,
                "bays must tile the interval"
            );
            cursor = bay.s1_m;
            assert_eq!(bay.tenant, 7, "the contract's 渝都书局 board must be used");
            assert_eq!(bay.section_id, "cz:zh:main-s");
        }
        assert!((cursor - 30.0).abs() < 0.01);
        assert_eq!(
            bays.iter().filter(|bay| bay.door).count(),
            1,
            "one tenancy opens one door"
        );
        assert_eq!(
            plan.doorways
                .iter()
                .filter(|door| door.lot_id == lot)
                .count(),
            1
        );
        assert_eq!(
            plan.bays
                .iter()
                .filter(|bay| bay.section_id == "cz:zh:main-s")
                .count(),
            bays.len()
        );
        assert!(plan.total_tris() > 200, "the kit emits real geometry");
        assert!(
            plan.batches
                .iter()
                .all(|batch| !batch.mesh.verts.is_empty()),
            "no empty batch is published"
        );
        // Every sign is a socket, never a collider.
        for sign in &plan.signs {
            assert!(sign.no_collision);
            assert!(
                !sign.surface.policy().collides,
                "{} collides",
                sign.surface.id()
            );
        }
    }

    #[test]
    fn uphill_thresholds_step_with_the_pavement() {
        // 12 m at 5.8%: enough that a flat sill would bury the uphill bays.
        let mut doc = document(
            vec![section(
                "s:slope",
                None,
                None,
                0,
                vec![
                    [600.0, 240.0, 0.0],
                    [600.0, 240.35, 6.0],
                    [600.0, 240.7, 12.0],
                ],
                Some(7.0),
            )],
            vec![frontage(
                "lot:slope",
                "s:slope",
                Side::Right,
                0.0,
                12.0,
                240.40,
            )],
            Vec::new(),
        );
        doc.frontages[0].clear_zone_m = 1.8;
        let plan = plan_shopfronts(&doc, &ShopOptions::default());
        assert!(plan.bays.len() >= 2, "expected a split row");
        let mut previous_sill = f32::MIN;
        for bay in &plan.bays {
            assert!(bay.slope > 0.0, "the row climbs");
            assert!(
                bay.sill_y_m >= bay.deck_high_m + PLINTH_STEP_MIN_M - 1e-3,
                "sill {} below the highest pavement {} in the bay",
                bay.sill_y_m,
                bay.deck_high_m
            );
            assert!(
                bay.plinth_high_m <= PLINTH_STEP_MAX_M + 1e-3,
                "a {} m plinth is a wall, not a step",
                bay.plinth_high_m
            );
            assert!(
                bay.sill_y_m >= previous_sill - 1e-3,
                "sills must not step downhill in an uphill row"
            );
            previous_sill = bay.sill_y_m;
        }
        let door = plan.doorways.first().expect("the lot has a door");
        assert!(
            door.step_m >= 0.0 && door.step_m <= DOOR_STEP_MAX_M,
            "{:?}",
            door
        );
        assert_eq!(door.contract_door_y_m, 240.40);
    }

    #[test]
    fn plan_is_byte_stable_across_reload_and_frontage_order() {
        let document = StreetDocument::fixture().expect("fixture validates");
        let first = plan_shopfronts(&document, &ShopOptions::default());
        let second = plan_shopfronts(&document, &ShopOptions::default());
        assert_eq!(first.digest_sha256(), second.digest_sha256());

        let mut shuffled = document.clone();
        shuffled.frontages.reverse();
        shuffled.sections.reverse();
        let third = plan_shopfronts(&shuffled, &ShopOptions::default());
        assert_eq!(
            first.digest_sha256(),
            third.digest_sha256(),
            "a reload that reorders the document must rebuild the same row"
        );
        assert_eq!(first.bays.len(), third.bays.len());
    }

    #[test]
    fn no_shop_under_an_elevated_deck() {
        // The fixture's 沧白路 deck at layer 3 sits above y = 219.4 m.
        let deck = WorldEnvelope {
            surface_id: "deck:cangbai-3".to_string(),
            polygon_xz: vec![
                [380.0, 368.0],
                [470.0, 358.0],
                [469.0, 345.0],
                [379.0, 355.0],
            ],
            y_min_m: 219.4,
            y_max_m: 221.4,
            purpose: EnvelopePurpose::Road,
        };
        let doc = document(
            vec![section(
                "s:under",
                None,
                None,
                0,
                vec![[385.0, 219.0, 368.0], [465.0, 219.0, 352.0]],
                Some(8.0),
            )],
            vec![frontage(
                "lot:under",
                "s:under",
                Side::Right,
                2.0,
                18.0,
                219.05,
            )],
            vec![deck],
        );
        let plan = plan_shopfronts(&doc, &ShopOptions::default());
        assert!(plan.bays.is_empty(), "no bay may sit under the deck");
        assert_eq!(
            plan.skip_count(SkipReason::UnderElevatedDeck),
            1,
            "{:?}",
            plan.skips
        );
        assert!(
            plan.skips
                .iter()
                .any(|skip| skip.detail.contains("headroom"))
        );
    }

    #[test]
    fn bays_follow_their_frontage_station_not_the_nearest_xz() {
        // A decoy deck 1 m away and 4 m higher must not capture the bays.
        let decoy = section(
            "s:decoy",
            None,
            None,
            2,
            vec![[601.0, 244.0, 0.0], [601.0, 244.0, 20.0]],
            Some(7.0),
        );
        let doc = document(
            vec![
                section(
                    "s:real",
                    None,
                    None,
                    0,
                    vec![[600.0, 240.0, 0.0], [600.0, 240.2, 20.0]],
                    Some(7.0),
                ),
                decoy,
            ],
            vec![frontage(
                "lot:real",
                "s:real",
                Side::Right,
                1.0,
                19.0,
                240.1,
            )],
            Vec::new(),
        );
        let plan = plan_shopfronts(&doc, &ShopOptions::default());
        assert!(!plan.bays.is_empty());
        for bay in &plan.bays {
            assert_eq!(bay.section_id, "s:real");
            assert!(
                (240.0..=240.4).contains(&bay.sill_y_m),
                "sill {} came from another deck",
                bay.sill_y_m
            );
            let section = doc.section("s:real").unwrap();
            let point = front_point(
                section,
                bay.side,
                section.station0_m + (bay.s0_m + bay.s1_m) * 0.5,
            )
            .unwrap();
            assert!(
                (point.x - 603.44).abs() < 0.2,
                "front plane {} is not on its own section",
                point.x
            );
        }
        assert!(plan.bays.iter().all(|bay| bay.section_id != "s:decoy"));
    }

    #[test]
    fn corner_lots_turn_instead_of_fighting() {
        let doc = document(
            vec![
                section(
                    "s:a",
                    None,
                    Some("n:corner"),
                    0,
                    vec![[700.0, 240.0, 0.0], [700.0, 240.0, 10.0]],
                    Some(7.0),
                ),
                section(
                    "s:b",
                    Some("n:corner"),
                    None,
                    0,
                    vec![[700.0, 240.0, 10.0], [710.0, 240.0, 10.0]],
                    Some(7.0),
                ),
            ],
            vec![
                frontage("lot:a-corner", "s:a", Side::Right, 2.0, 10.0, 240.02),
                frontage("lot:b-corner", "s:b", Side::Right, 0.0, 8.0, 240.02),
            ],
            Vec::new(),
        );
        let plan = plan_shopfronts(&doc, &ShopOptions::default());
        assert_eq!(plan.corners.len(), 1, "{:?}", plan.corners);
        let joint = &plan.corners[0];
        assert_eq!(joint.owner_lot, "lot:a-corner");
        assert_eq!(joint.neighbour_lot, "lot:b-corner");
        assert!(joint.turn_rad > 1.4, "the corner turns about 90 degrees");
        let owners = plan
            .bays
            .iter()
            .filter(|bay| bay.corner == CornerRole::Owner)
            .count();
        let neighbours = plan
            .bays
            .iter()
            .filter(|bay| bay.corner == CornerRole::Neighbour)
            .count();
        assert_eq!(owners, 1, "one lot owns the corner return");
        assert_eq!(neighbours, 1, "the neighbour stops short of it");
        assert!(plan.total_tris() > 0);
    }

    #[test]
    fn four_recipes_appear_on_a_full_row() {
        let mut doc = document(
            vec![section(
                "s:row",
                None,
                None,
                0,
                vec![[800.0, 250.0, 0.0], [800.0, 250.0, 30.0]],
                Some(8.0),
            )],
            vec![frontage("lot:row", "s:row", Side::Right, 0.0, 30.0, 250.02)],
            Vec::new(),
        );
        doc.frontages[0].clear_zone_m = 1.8;
        let plan = plan_shopfronts(&doc, &ShopOptions::default());
        assert!(plan.bays.len() >= 5, "{:?}", plan.bays.len());
        assert!(
            plan.recipes().len() >= 4,
            "a 30 m row must show all four recipes, saw {:?}",
            plan.recipes()
        );
    }

    #[test]
    fn inaccessible_frontages_are_skipped_with_a_reason() {
        let doc = document(
            vec![
                section(
                    "s:narrow",
                    None,
                    None,
                    0,
                    vec![[900.0, 240.0, 0.0], [900.0, 240.0, 12.0]],
                    Some(2.0),
                ),
                walk_section(
                    "s:unmeasured",
                    vec![[920.0, 240.0, 0.0], [920.0, 240.0, 12.0]],
                    None,
                ),
                section(
                    "s:lane",
                    None,
                    None,
                    0,
                    vec![[940.0, 240.0, 0.0], [940.0, 240.0, 12.0]],
                    Some(8.0),
                ),
            ],
            vec![
                frontage("lot:narrow", "s:narrow", Side::Right, 1.0, 11.0, 240.02),
                frontage(
                    "lot:unmeasured",
                    "s:unmeasured",
                    Side::Right,
                    1.0,
                    11.0,
                    240.02,
                ),
                frontage("lot:empty", "s:lane", Side::Right, 5.0, 5.0, 240.02),
            ],
            Vec::new(),
        );
        let mut doc = doc;
        doc.sections[2].access = vec![Access::Drive];
        doc.sections[2].forward_lanes = 1;
        doc.sections[2].backward_lanes = 1;
        let plan = plan_shopfronts(&doc, &ShopOptions::default());
        assert_eq!(
            plan.skip_count(SkipReason::NoClearPath),
            1,
            "{:?}",
            plan.skips
        );
        assert_eq!(plan.skip_count(SkipReason::UnmeasuredWidth), 1);
        assert_eq!(plan.skip_count(SkipReason::EmptyInterval), 1);
        assert!(plan.bays.is_empty());
    }

    #[test]
    fn pedestrian_band_and_sign_clearance_are_kept() {
        let document = StreetDocument::fixture().expect("fixture validates");
        let plan = plan_shopfronts(&document, &ShopOptions::default());
        for reservation in &plan.clear_paths {
            assert!(
                reservation.depth_m >= CLEAR_PATH_MIN_M - 1e-4,
                "{:?} is shallower than the plan asks",
                reservation
            );
            assert_eq!(reservation.polygon_xz.len(), 4);
        }
        for sign in &plan.signs {
            assert!(
                sign.min_clearance_m >= 2.4,
                "a board at {} m is a collision risk",
                sign.min_clearance_m
            );
            let half = sign.half_m;
            if sign.kind == SignKind::Blade {
                assert!(
                    half[2] * 2.0 <= CLEAR_PATH_MIN_M,
                    "blade projects into the path"
                );
            }
        }
        for bay in &plan.bays {
            assert!(
                bay.plinth_high_m <= PLINTH_STEP_MAX_M + 1e-3,
                "kick plate {} m high",
                bay.plinth_high_m
            );
        }
    }

    #[test]
    fn obstacles_split_the_row_and_narrow_gaps_are_absorbed() {
        let features = vec![
            SiteFeature {
                kind: SiteFeatureKind::Entry,
                section_id: "s:split",
                side: Side::Right,
                s0_m: 9.0,
                s1_m: 10.2,
            },
            SiteFeature {
                kind: SiteFeatureKind::Pole,
                section_id: "s:split",
                side: Side::Right,
                s0_m: 3.0,
                s1_m: 3.3,
            },
        ];
        let doc = document(
            vec![section(
                "s:split",
                None,
                None,
                0,
                vec![[960.0, 240.0, 0.0], [960.0, 240.0, 24.0]],
                Some(8.0),
            )],
            vec![frontage(
                "lot:split",
                "s:split",
                Side::Right,
                0.0,
                24.0,
                240.02,
            )],
            Vec::new(),
        );
        let options = ShopOptions {
            features,
            ..ShopOptions::default()
        };
        let plan = plan_shopfronts(&doc, &options);
        assert!(!plan.bays.is_empty());
        for bay in &plan.bays {
            assert!(
                bay.s1_m <= 8.9 || bay.s0_m >= 10.3,
                "bay {:?} spans the building entry at 9.0..10.2",
                (bay.s0_m, bay.s1_m)
            );
        }
        // The 0.3 m pole does not delete a bay: it becomes a pier inside a run.
        assert!(
            plan.bays.iter().any(|bay| bay.s0_m < 3.0 && bay.s1_m > 3.3),
            "a narrow pole must be absorbed, not turn into a gap"
        );
    }

    #[test]
    fn shopfront_plinths_ground_below_deck_and_signs_attach_flush() {
        let doc = document(
            vec![section(
                "s:slope-ground",
                None,
                None,
                0,
                vec![
                    [600.0, 240.0, 0.0],
                    [600.0, 240.6, 12.0],
                    [600.0, 241.2, 24.0],
                ],
                Some(7.0),
            )],
            vec![frontage(
                "lot:slope-ground",
                "s:slope-ground",
                Side::Right,
                0.0,
                24.0,
                240.65,
            )],
            Vec::new(),
        );
        let plan = plan_shopfronts(&doc, &ShopOptions::default());
        assert!(!plan.bays.is_empty(), "sloped frontage must produce bays");
        let sec = doc.section("s:slope-ground").expect("section");

        // (a) Every bay's kick plate and piers reach at or below deck_low_m + 0.02
        // (and with PLINTH_SKIRT_DROP_M well below the lowest pavement edge).
        let kick_min_y = plan
            .batches
            .iter()
            .filter(|b| b.surface == ShopSurface::KICK_PLATE)
            .flat_map(|b| b.mesh.verts.iter().map(|v| v.pos[1]))
            .fold(f32::INFINITY, f32::min);
        let pier_min_y = plan
            .batches
            .iter()
            .filter(|b| b.surface == ShopSurface::PIER_STONE)
            .flat_map(|b| b.mesh.verts.iter().map(|v| v.pos[1]))
            .fold(f32::INFINITY, f32::min);
        let min_deck = plan
            .bays
            .iter()
            .map(|bay| bay.deck_low_m)
            .fold(f32::INFINITY, f32::min);
        assert!(
            kick_min_y <= min_deck - PLINTH_SKIRT_DROP_M + 0.02,
            "kick plate min_y {kick_min_y:.3} did not extend below deck {min_deck:.3}"
        );
        assert!(
            pier_min_y <= min_deck - PLINTH_SKIRT_DROP_M + 0.02,
            "pier min_y {pier_min_y:.3} did not extend below deck {min_deck:.3}"
        );

        // (b) Every sign band cabinet and blade-sign bracket reaches back
        // into or past the pier/wall plane (signed offset <= 0.02 m).
        let origin = front_point(sec, Side::Right, 0.0).expect("origin");
        let normal = outward_normal(sec, Side::Right, 0.0).expect("normal");
        let edge_min_z = plan
            .batches
            .iter()
            .filter(|b| b.surface == ShopSurface::SIGN_EDGE)
            .flat_map(|b| b.mesh.verts.iter())
            .map(|v| (Vec3::from(v.pos) - origin).dot(normal))
            .fold(f32::INFINITY, f32::min);
        assert!(
            edge_min_z <= 0.02,
            "sign cabinet rear {edge_min_z:.3} floats off the wall plane"
        );
        let bracket_min_z = plan
            .batches
            .iter()
            .filter(|b| b.surface == ShopSurface::MULLION)
            .flat_map(|b| b.mesh.verts.iter())
            .map(|v| (Vec3::from(v.pos) - origin).dot(normal))
            .fold(f32::INFINITY, f32::min);
        assert!(
            bracket_min_z <= 0.02,
            "mullion/bracket rear {bracket_min_z:.3} floats off the pier wall plane"
        );
        assert!(!plan.signs.is_empty(), "expected sign sockets to be emitted");
        for sign in &plan.signs {
            assert!(sign.no_collision, "signs must never collide");
        }
    }
}

// ---------------------------------------------------------------------------
// Offline eye-height preview
// ---------------------------------------------------------------------------

/// CPU rasteriser used only to publish eye-height evidence from a host without a
/// GPU, Vulkan ICD or display.  It reads the committed atlas and the kit's own
/// vertex/index buffers, so the frame is the generated geometry, not a mock-up.
#[cfg(test)]
mod preview {
    use super::*;
    use image::{Rgba, RgbaImage};

    /// Eye height above the pavement the player stands on.
    pub const EYE_HEIGHT_M: f32 = 1.62;

    pub struct Camera {
        pub eye: Vec3,
        pub target: Vec3,
        pub fov_y_deg: f32,
    }

    impl Camera {
        fn basis(&self) -> (Vec3, Vec3, Vec3) {
            let forward = (self.target - self.eye).normalize();
            // Right-handed camera: looking along +Z with +Y up puts +X on the
            // viewer's left, which is where the parcel is on a right-side row.
            let right = forward.cross(Vec3::Y).normalize();
            let up = right.cross(forward).normalize();
            (forward, right, up)
        }
    }

    fn sky(ndc_y: f32) -> Vec3 {
        let horizon = Vec3::new(0.74, 0.72, 0.67);
        let zenith = Vec3::new(0.42, 0.52, 0.62);
        let t = ((ndc_y + 1.0) * 0.5).clamp(0.0, 1.0);
        horizon.lerp(zenith, t.powf(0.7))
    }

    /// Renders the batches at `width x height` with `ss` x `ss` supersampling.
    /// Returns the image and the number of triangles that reached the raster.
    pub fn render(
        batches: &[ShopBatch],
        camera: &Camera,
        width: u32,
        height: u32,
        atlas: &RgbaImage,
        ss: u32,
    ) -> (RgbaImage, usize) {
        let w = width * ss;
        let h = height * ss;
        let (forward, right, up) = camera.basis();
        let tan_half = (camera.fov_y_deg.to_radians() * 0.5).tan();
        let focal = (h as f32 * 0.5) / tan_half;
        let mut colour = vec![Vec3::ZERO; (w * h) as usize];
        let mut depth = vec![f32::INFINITY; (w * h) as usize];
        for y in 0..h {
            let ndc = 1.0 - 2.0 * (y as f32 + 0.5) / h as f32;
            let row = sky(ndc);
            for x in 0..w {
                colour[(y * w + x) as usize] = row;
            }
        }
        let sun = Vec3::new(-0.42, 0.80, -0.44).normalize();
        let sun_colour = Vec3::new(1.02, 0.95, 0.84);
        let sky_ambient = Vec3::new(0.36, 0.40, 0.46);
        let ground_bounce = Vec3::new(0.30, 0.26, 0.21);
        let mut drawn = 0usize;

        for batch in batches {
            let mesh = &batch.mesh;
            for triangle in mesh.indices.chunks(3) {
                let [a, b, c] = [
                    &mesh.verts[triangle[0] as usize],
                    &mesh.verts[triangle[1] as usize],
                    &mesh.verts[triangle[2] as usize],
                ];
                let pa = Vec3::from(a.pos);
                let pb = Vec3::from(b.pos);
                let pc = Vec3::from(c.pos);
                let normal = (Vec3::from(a.normal) + Vec3::from(b.normal) + Vec3::from(c.normal))
                    .normalize_or_zero();
                let centroid = (pa + pb + pc) / 3.0;
                if normal.dot(camera.eye - centroid) <= 0.0 {
                    continue;
                }
                let rel = [pa - camera.eye, pb - camera.eye, pc - camera.eye];
                let view: Vec<Vec3> = rel
                    .iter()
                    .map(|p| Vec3::new(p.dot(right), p.dot(up), p.dot(forward)))
                    .collect();
                if view.iter().any(|p| p.z <= 0.12) {
                    continue;
                }
                let screen: Vec<Vec2> = view
                    .iter()
                    .map(|p| {
                        Vec2::new(
                            w as f32 * 0.5 + p.x / p.z * focal,
                            h as f32 * 0.5 - p.y / p.z * focal,
                        )
                    })
                    .collect();
                let min_x = screen
                    .iter()
                    .map(|p| p.x)
                    .fold(f32::MAX, f32::min)
                    .floor()
                    .max(0.0) as u32;
                let max_x = screen
                    .iter()
                    .map(|p| p.x)
                    .fold(f32::MIN, f32::max)
                    .ceil()
                    .min(w as f32) as u32;
                let min_y = screen
                    .iter()
                    .map(|p| p.y)
                    .fold(f32::MAX, f32::min)
                    .floor()
                    .max(0.0) as u32;
                let max_y = screen
                    .iter()
                    .map(|p| p.y)
                    .fold(f32::MIN, f32::max)
                    .ceil()
                    .min(h as f32) as u32;
                if min_x >= max_x || min_y >= max_y {
                    continue;
                }
                let area = (screen[1].x - screen[0].x) * (screen[2].y - screen[0].y)
                    - (screen[2].x - screen[0].x) * (screen[1].y - screen[0].y);
                if area.abs() < 1e-6 {
                    continue;
                }
                let ndl = normal.dot(sun).max(0.0);
                let ambient = sky_ambient * (0.55 + 0.45 * normal.y.max(0.0))
                    + ground_bounce * (-normal.y).max(0.0) * 0.5;
                let light = ambient + sun_colour * ndl * 1.05;
                let uv = [Vec2::from(a.uv), Vec2::from(b.uv), Vec2::from(c.uv)];
                drawn += 1;
                for py in min_y..max_y {
                    for px in min_x..max_x {
                        let point = Vec2::new(px as f32 + 0.5, py as f32 + 0.5);
                        let w0 = ((screen[1].x - point.x) * (screen[2].y - point.y)
                            - (screen[2].x - point.x) * (screen[1].y - point.y))
                            / area;
                        let w1 = ((screen[2].x - point.x) * (screen[0].y - point.y)
                            - (screen[0].x - point.x) * (screen[2].y - point.y))
                            / area;
                        let w2 = 1.0 - w0 - w1;
                        if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                            continue;
                        }
                        let inv_z = w0 / view[0].z + w1 / view[1].z + w2 / view[2].z;
                        if inv_z <= 0.0 {
                            continue;
                        }
                        let z = 1.0 / inv_z;
                        let index = (py * w + px) as usize;
                        if z >= depth[index] {
                            continue;
                        }
                        depth[index] = z;
                        let u = (uv[0].x * w0 + uv[1].x * w1 + uv[2].x * w2).rem_euclid(1.0);
                        let v = (uv[0].y * w0 + uv[1].y * w1 + uv[2].y * w2).rem_euclid(1.0);
                        let tx = (u * atlas.width() as f32) as u32 % atlas.width();
                        let ty = (v * atlas.height() as f32) as u32 % atlas.height();
                        let texel = atlas.get_pixel(tx, ty);
                        let albedo = Vec3::new(
                            (texel[0] as f32 / 255.0).powf(2.2),
                            (texel[1] as f32 / 255.0).powf(2.2),
                            (texel[2] as f32 / 255.0).powf(2.2),
                        );
                        let mut lit = albedo * light;
                        let fog = 1.0 - (-(z * z) / (170.0 * 170.0)).exp();
                        lit = lit.lerp(sky(1.0 - 2.0 * (py as f32 + 0.5) / h as f32), fog * 0.6);
                        // Reinhard shoulder so sunlit stone does not clip to white.
                        colour[index] = Vec3::new(
                            lit.x / (lit.x + 0.92),
                            lit.y / (lit.y + 0.92),
                            lit.z / (lit.z + 0.92),
                        );
                    }
                }
            }
        }

        let mut out = RgbaImage::new(width, height);
        for y in 0..height {
            for x in 0..width {
                let mut sum = Vec3::ZERO;
                for sy in 0..ss {
                    for sx in 0..ss {
                        sum += colour[((y * ss + sy) * w + (x * ss + sx)) as usize];
                    }
                }
                let value = sum / (ss * ss) as f32;
                let encode =
                    |channel: f32| (channel.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8;
                out.put_pixel(
                    x,
                    y,
                    Rgba([encode(value.x), encode(value.y), encode(value.z), 255]),
                );
            }
        }
        (out, drawn)
    }
}

#[cfg(test)]
mod captures {
    use super::tests::{document, frontage, section};
    use super::*;

    /// A flat pavement / road plate so the eye-height frame has a ground plane.
    fn plate(
        origin: Vec3,
        along: Vec3,
        out: Vec3,
        along_m: f32,
        out_m: f32,
        rise: f32,
        surface: ShopSurface,
    ) -> ShopBatch {
        let far = Vec3::Y * rise;
        let corners = [
            origin,
            origin + along * along_m + far,
            origin + along * along_m + out * out_m + far,
            origin + out * out_m,
        ];
        let metres = [
            Vec2::new(0.0, 0.0),
            Vec2::new(along_m, 0.0),
            Vec2::new(along_m, out_m),
            Vec2::new(0.0, out_m),
        ];
        let uvs = metres.map(|value| tiled_uv(surface, value));
        let mut mesh = CpuMesh {
            verts: Vec::new(),
            indices: Vec::new(),
        };
        for (index, corner) in corners.iter().enumerate() {
            mesh.verts.push(engine_render::mesh::Vertex {
                pos: [corner.x, corner.y, corner.z],
                normal: [0.0, 1.0, 0.0],
                uv: [uvs[index].x, uvs[index].y],
                tangent: [1.0, 0.0, 0.0, 1.0],
            });
        }
        mesh.indices = vec![0, 3, 2, 0, 2, 1];
        ShopBatch {
            chunk: [0, 0],
            surface,
            mesh,
        }
    }

    /// Writes the eye-height shop-row frames a host with no GPU can still review.
    /// A no-op unless `GTCSA_CQ_SHOP_CAPTURE=1`, so the normal suite stays clean.
    #[test]
    fn eye_height_captures() {
        if std::env::var("GTCSA_CQ_SHOP_CAPTURE").is_err() {
            eprintln!("cq_shopfronts capture: skipped (set GTCSA_CQ_SHOP_CAPTURE=1)");
            return;
        }
        use std::path::{Path, PathBuf};

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let out_dir = root.join("captures/v0212-shops");
        std::fs::create_dir_all(&out_dir).expect("capture dir");
        let atlas_path = root.join("assets/textures/cq_shops/atlas.png");
        let atlas = image::open(&atlas_path)
            .expect("shop atlas missing; run tools/build_cq_shop_atlas.py")
            .to_rgba8();

        let fixture = StreetDocument::fixture().expect("fixture validates");
        let fixture_plan = plan_shopfronts(&fixture, &ShopOptions::default());

        let mut sloped = document(
            vec![section(
                "s:slope",
                None,
                None,
                0,
                vec![
                    [600.0, 240.0, 0.0],
                    [600.0, 240.5, 12.0],
                    [600.0, 241.0, 24.0],
                ],
                Some(7.0),
            )],
            vec![frontage(
                "lot:slope",
                "s:slope",
                Side::Right,
                0.0,
                24.0,
                240.55,
            )],
            Vec::new(),
        );
        sloped.frontages[0].clear_zone_m = 1.8;
        let slope_plan = plan_shopfronts(&sloped, &ShopOptions::default());

        let corner = document(
            vec![
                section(
                    "s:a",
                    None,
                    Some("n:corner"),
                    0,
                    vec![[700.0, 240.0, 0.0], [700.0, 240.0, 10.0]],
                    Some(7.0),
                ),
                section(
                    "s:b",
                    Some("n:corner"),
                    None,
                    0,
                    vec![[700.0, 240.0, 10.0], [710.0, 240.0, 10.0]],
                    Some(7.0),
                ),
            ],
            vec![
                frontage("lot:a-corner", "s:a", Side::Right, 2.0, 10.0, 240.02),
                frontage("lot:b-corner", "s:b", Side::Right, 0.0, 8.0, 240.02),
            ],
            Vec::new(),
        );
        let corner_plan = plan_shopfronts(&corner, &ShopOptions::default());

        struct Shot {
            name: &'static str,
            plan: ShopfrontPlan,
            plate: ShopBatch,
            camera: preview::Camera,
            note: &'static str,
        }
        let eye = preview::EYE_HEIGHT_M;
        let fixture_section = fixture.section("cz:zh:main-s").expect("section");
        let fixture_start = front_point(fixture_section, Side::Right, 18.0).expect("front");
        let fixture_n = outward_normal(fixture_section, Side::Right, 18.0).expect("normal");
        let fixture_u = horizontal_tangent(fixture_section, 18.0).expect("tangent");
        let fixture_rise = deck_y(fixture_section, 43.0).expect("deck") - fixture_start.y;
        let slope_section = sloped.section("s:slope").expect("section");
        let slope_start = front_point(slope_section, Side::Right, 0.0).expect("front");
        let slope_n = outward_normal(slope_section, Side::Right, 6.0).expect("normal");
        let slope_u = horizontal_tangent(slope_section, 0.0).expect("tangent");
        let slope_rise = deck_y(slope_section, 24.0).expect("deck") - slope_start.y;

        let shots = vec![
            Shot {
                name: "eye-row-fixture",
                plan: fixture_plan,
                plate: plate(
                    fixture_start - fixture_u * 25.0 - fixture_n * 0.4,
                    fixture_u,
                    fixture_n,
                    220.0,
                    200.0,
                    fixture_rise * 220.0 / 25.0,
                    ShopSurface::THRESHOLD,
                ),
                camera: preview::Camera {
                    eye: fixture_start + fixture_u * 5.6 + fixture_n * 7.4 + Vec3::Y * eye,
                    target: fixture_start + fixture_u * 6.2 + Vec3::Y * (eye - 0.18),
                    fov_y_deg: 52.0,
                },
                note: "contract fixture row on cz:zh:main-s, three bays and the 渝都书局 board",
            },
            Shot {
                name: "eye-row-slope",
                plan: slope_plan,
                plate: plate(
                    slope_start - slope_u * 25.0 - slope_n * 0.4,
                    slope_u,
                    slope_n,
                    220.0,
                    200.0,
                    slope_rise * 220.0 / 24.0,
                    ShopSurface::THRESHOLD,
                ),
                camera: preview::Camera {
                    eye: slope_start + slope_n * 6.8 + slope_u * (-0.5) + Vec3::Y * eye,
                    target: slope_start + slope_u * 10.0 + Vec3::Y * (eye - 0.12),
                    fov_y_deg: 54.0,
                },
                note: "4.2% uphill row: stepped plinths to the real thresholds",
            },
            Shot {
                name: "eye-corner",
                plan: corner_plan,
                plate: plate(
                    Vec3::new(600.0, 240.0, -80.0),
                    Vec3::X,
                    Vec3::Z,
                    200.0,
                    200.0,
                    0.0,
                    ShopSurface::THRESHOLD,
                ),
                camera: preview::Camera {
                    eye: Vec3::new(699.6, 240.0 + eye, 12.4),
                    target: Vec3::new(703.4, 241.15, 6.5),
                    fov_y_deg: 58.0,
                },
                note: "L corner: one lot owns the return, the neighbour's board stops short",
            },
        ];

        let mut entries = Vec::new();
        for shot in shots {
            let mut batches = shot.plan.batches.clone();
            batches.push(shot.plate);
            let (image, tris) = preview::render(&batches, &shot.camera, 1280, 720, &atlas, 2);
            let path: PathBuf = out_dir.join(format!("{}.png", shot.name));
            image.save(&path).expect("write capture");
            let bytes = std::fs::read(&path).expect("read capture");
            let digest = ring::digest::digest(&ring::digest::SHA256, &bytes);
            let hex: String = digest
                .as_ref()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            entries.push(format!(
                "    {{\"name\": \"{}\", \"png\": \"{}\", \"sha256\": \"{}\", \"bytes\": {}, \
                 \"resolution\": [1280, 720], \"supersample\": 2, \"triangles\": {}, \
                 \"eye_m\": [{:.3}, {:.3}, {:.3}], \"look_at_m\": [{:.3}, {:.3}, {:.3}], \
                 \"fov_y_deg\": {:.1}, \"note\": \"{}\"}}",
                shot.name,
                path.file_name().unwrap().to_string_lossy(),
                hex,
                bytes.len(),
                tris,
                shot.camera.eye.x,
                shot.camera.eye.y,
                shot.camera.eye.z,
                shot.camera.target.x,
                shot.camera.target.y,
                shot.camera.target.z,
                shot.camera.fov_y_deg,
                shot.note
            ));
            println!("wrote {} ({} tris, {})", path.display(), tris, hex);
        }
        let manifest = format!(
            "{{\n  \"schema\": 1,\n  \"doc\": \"v0212_shopfront_eye_height\",\n  \
             \"renderer\": \"src/city_chunks/cq_shopfronts.rs::preview (CPU raster, no GPU)\",\n  \
             \"atlas\": \"assets/textures/cq_shops/atlas.png\",\n  \
             \"atlas_sha256\": \"{}\",\n  \
             \"limit\": \"CPU software capture: layout, geometry and atlas only; not a GPU visual-parity verdict.\",\n  \
             \"frames\": [\n{}\n  ]\n}}\n",
            {
                let bytes = std::fs::read(&atlas_path).expect("atlas");
                let digest = ring::digest::digest(&ring::digest::SHA256, &bytes);
                digest
                    .as_ref()
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>()
            },
            entries.join(",\n")
        );
        std::fs::write(out_dir.join("capture_manifest.json"), manifest).expect("manifest");
        println!(
            "capture manifest: {}",
            out_dir.join("capture_manifest.json").display()
        );
    }
}
