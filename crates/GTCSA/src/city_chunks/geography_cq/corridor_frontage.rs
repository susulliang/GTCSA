//! v0.4.1 — 解放碑 → 洪崖洞 corridor frontage: real buildings, hero facades.
//!
//! Eighteen parcels lie within 48 m of the 740.6 m dressed corridor
//! (`corridor::CORRIDOR_SEGS`). At `68d226d` fourteen of them were the same
//! placeholder: `mid_rise_residential`, `height_m: 38.4`, `floors: 12`,
//! `height_source: "district_median_estimate"`. This module gives every one of
//! them an identity (name, height, floor count) and a hero facade built from the
//! [`hero_building`](super::super::hero_building) kit, and it does the same for
//! the six named landmarks that frame the route.
//!
//! ## What lives where
//!
//! * [`FRONTAGE_BUILDINGS`] is the corridor frontage census, one row per parcel,
//!   keyed by OSM way id. [`ROUTE_LANDMARKS`] holds the named buildings the brief
//!   calls out (WFC, 大都会, 英利, 新华, 时代广场) whose parcels sit on the
//!   plaza frame rather than on the dressed corridor itself.
//!   `tests::frontage_census_matches_the_corridor` recomputes the census from the
//!   compiled street document and `tests::frontage_lots_carry_their_real_massing`
//!   holds the committed `building_lots.json` to these tables, so the data and the
//!   code cannot drift.
//! * [`corridor_frontage_facades`] returns the facade meshes. Every mesh is
//!   grouped by PBR family, wound once with [`repair_winding`] and re-projected
//!   in metres with [`reproject_uvs`], so texel density matches the CBD towers
//!   the player walks past.
//!
//! ## Why the massing is not re-emitted here
//!
//! The parcel shell (`push_tower`) already carries the volume, the roof cap and
//! the destructible batch collider for every lot. Re-emitting it would duplicate
//! a solid on the same plane and leave two collision surfaces. This module is
//! therefore the **cladding** layer: it hangs relief, articulation and material
//! accents on the surveyed footprint and returns `PropMesh` entries that
//! `cbd_demolition::for_prop_texture` resolves, which is what makes a facade
//! solid, shootable and breachable.
//!
//! ## Night-only glow
//!
//! Sign families carry HDR practical tints with `min(r, g, b) > 1.4`, which
//! `pbr.wgsl` dims by day (`max(tint - 1.4, 0) * albedo * letter *
//! day_emissive_scale`). Day captures therefore show unlit cabinets; night
//! captures show the district lighting up.

use glam::{Vec2, Vec3};

use super::super::hero_building::{
    ChamferedCornerSpec, WingFrame, push_angled_panel, push_awning, push_cornice,
    push_emissive_sign_box, push_framed_billboard, push_louver_fins, push_recessed_portal,
    push_recessed_window_grid, push_shopfront_depth, push_stepped_crown, push_wing_box,
};
use super::*;

/// Metres of one texture tile on a frontage facade. The CBD facade batches use
/// whole-elevation tiles (12.8-31.2 m); a prop the player stands next to is
/// projected at 2 m, inside the 1.0-2.4 m band v0.4.1 asks for.
const UV_TILE_M: f32 = 2.0;

/// How far the 45-degree chamfer volume stands proud of the parcel corner (m).
///
/// The generic massing is a rounded rectangular shell at the surveyed footprint;
/// the chamfer is authored as a corner volume whose 45-degree face sits just in
/// front of that arris, so the corner reads chamfered from the monument instead
/// of as a right angle with a sign stuck on it.
const CHAMFER_PROUD_M: f32 = 0.6;

/// Frontage census radius from the dressed corridor, metres (v0.4.1 §2.6).
pub const FRONTAGE_RADIUS_M: f32 = 48.0;

/// Corner grammar of one frontage building.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Massing {
    /// Rectangular block against the street, no corner treatment.
    Block,
    /// 45-degree chamfered corner facing the monument, flanked by two
    /// street-parallel wings.
    ChamferedCorner,
}

/// Facade recipe: the reference grammar the building is decomposed into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FacadeStyle {
    /// Curtain-wall office or hotel tower over a stone retail podium.
    GlassTower,
    /// Department-store podium with ribbon spandrels and a deep colonnade.
    DepartmentStore,
    /// 12-18 storey hotel/office with a fanned curtain-wall sail.
    OfficeHotel,
    /// 4-6 storey 吊脚楼-adjacent mixed use against the 沧白路 cliff.
    CliffLowRise,
}

/// Where a row's height and floor count come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provenance {
    /// Published height/floors for the named building (source mandatory).
    Surveyed,
    /// No published figure for this parcel; massing authored from the street
    /// class and the neighbours that *are* surveyed.
    Authored,
    /// Committed OSM `height`/`levels` tag; value left untouched.
    OsmMeasured,
}

/// One corridor frontage building.
#[derive(Clone, Copy, Debug)]
pub struct FrontageBuilding {
    /// OSM way id of the parcel; the stable identity the label layer keys on.
    pub osm_id: u64,
    /// Name written into the lot row, so the building is reachable by label.
    pub label: &'static str,
    /// Street the frontage faces.
    pub street: &'static str,
    /// Roof height above the parcel grade, metres.
    pub height_m: f32,
    pub floors: u16,
    pub style: FacadeStyle,
    pub massing: Massing,
    pub provenance: Provenance,
    /// Citation for the height/floors, or the reasoning for an authored row.
    pub source: &'static str,
}

/// Figure sources for the tables below.
///
/// Nothing here is copied into `assets/`: `map_sources/chongqing/reference/`
/// allows only imagery whose licence clearly permits redistribution, and every
/// photograph found for these buildings is "cite only". See `report.md` in the
/// v0.4.1 mailbox for the per-URL licence status.
pub mod sources {
    /// 重庆环球金融中心 / WFC — 339 m, 72 floors (70-80 in circulation; CTBUH 338.9).
    pub const WFC: &str = "https://www.twarchitect.org.tw/works/重慶環球金融中心/";
    /// 大都会东方广场 — 8-level podium (33 m) + hotel 136.65 m + office 144.7 m.
    pub const DADUHUI: &str = "http://ztyjjh.cces.net.cn/html/jjh/621/638/content/4693.html";
    /// 英利国际金融中心 — 288 m, 58 floors over a 10-level B1-9F retail mall.
    pub const YINGLI: &str = "https://www.yingligj.com/ying-li-international-financial-centre";
    /// 新华国际 — 238.6 m, 49 floors over a 9-level 新华书店 podium.
    pub const XINHUA: &str = "https://www.cqxhgj.cn/index.html";
    /// 重庆时代广场 — 195 m, 3 x 38 F slabs + one 43 F composite tower.
    pub const TIMES_SQUARE: &str =
        "http://www.cqadi.com.cn/page/news-center/syjz/20221014/524500.html";
    /// 金渝大厦 — 228 m, 46 floors, 八一路 108 号 (ex 纽约纽约大厦).
    pub const JINYU: &str = "https://www.yingligj.com/new-york-new-york";
    /// 罗汉寺 — 5,160 m² walled compound, 1-3 storey halls, **no pagoda**.
    pub const LUOHAN: &str = "https://epaper.cqcb.com/html/202308/19/content_425748.html";
    /// 沧白路 — cliff-top street between 临江门 and 千厮门; low-rise frontage,
    /// 国泰艺术中心 (51 m) at the west end and the 洪崖洞 upper edge north.
    pub const CANGBAI: &str = "https://epaper.cqcb.com/html/202409/28/content_470589.html";
    /// 民族路 — the 30 m CBD boulevard the corridor opens along.
    pub const MINZU: &str = "http://www.cqzx.gov.cn/web/article/1437111271222632448/web/content_1437111271222632448.html";
}

/// The corridor frontage census, in corridor order (plaza → 洪崖洞).
///
/// `height_m` is the roof above the parcel's own grade. Rows marked
/// [`Provenance::Authored`] have no published figure: their massing follows the
/// street class and the surveyed neighbours on the same block (沧白路's south
/// side is low-rise/hotel fabric, 民族路 is CBD podium-and-tower), and the report
/// labels them as authored rather than implying a survey.
pub const FRONTAGE_BUILDINGS: &[FrontageBuilding] = &[
    // ---- 民族路, plaza end ------------------------------------------------
    FrontageBuilding {
        osm_id: 1_423_606_094,
        label: "民族路地块 03 / Minzu Rd lot 03",
        street: "民族路",
        height_m: 38.0,
        floors: 10,
        style: FacadeStyle::DepartmentStore,
        massing: Massing::ChamferedCorner,
        provenance: Provenance::Authored,
        source: sources::WFC,
    },
    FrontageBuilding {
        osm_id: 846_586_993,
        label: "民族路地块 07 / Minzu Rd lot 07",
        street: "民族路",
        height_m: 90.0,
        floors: 26,
        style: FacadeStyle::GlassTower,
        massing: Massing::ChamferedCorner,
        provenance: Provenance::Authored,
        source: sources::MINZU,
    },
    FrontageBuilding {
        osm_id: 846_586_992,
        label: "民族路地块 09 / Minzu Rd lot 09",
        street: "民族路",
        height_m: 30.0,
        floors: 8,
        style: FacadeStyle::CliffLowRise,
        massing: Massing::Block,
        provenance: Provenance::Authored,
        source: sources::MINZU,
    },
    FrontageBuilding {
        osm_id: 846_586_995,
        label: "民族路地块 11 / Minzu Rd lot 11",
        street: "民族路",
        height_m: 89.6,
        floors: 28,
        style: FacadeStyle::OfficeHotel,
        massing: Massing::ChamferedCorner,
        provenance: Provenance::OsmMeasured,
        source: "OSM building:levels tag (committed survey row, unchanged)",
    },
    FrontageBuilding {
        osm_id: 846_586_994,
        label: "民族路地块 13 / Minzu Rd lot 13",
        street: "民族路",
        height_m: 25.6,
        floors: 8,
        style: FacadeStyle::CliffLowRise,
        massing: Massing::Block,
        provenance: Provenance::OsmMeasured,
        source: "OSM building:levels tag (committed survey row, unchanged)",
    },
    FrontageBuilding {
        osm_id: 439_938_678,
        label: "金渝大厦 / Jinyu Building",
        street: "民族路",
        height_m: 228.0,
        floors: 46,
        style: FacadeStyle::GlassTower,
        massing: Massing::ChamferedCorner,
        provenance: Provenance::Surveyed,
        source: sources::JINYU,
    },
    // ---- 民族路 → 临江支路 elbow -----------------------------------------
    FrontageBuilding {
        osm_id: 809_713_457,
        label: "临江支路地块 02 / Linjiang lot 02",
        street: "临江支路",
        height_m: 84.0,
        floors: 24,
        style: FacadeStyle::GlassTower,
        massing: Massing::ChamferedCorner,
        provenance: Provenance::Authored,
        source: sources::CANGBAI,
    },
    FrontageBuilding {
        osm_id: 809_713_482,
        label: "临江支路地块 04 / Linjiang lot 04",
        street: "临江支路",
        height_m: 56.0,
        floors: 16,
        style: FacadeStyle::OfficeHotel,
        massing: Massing::Block,
        provenance: Provenance::Authored,
        source: sources::CANGBAI,
    },
    FrontageBuilding {
        osm_id: 809_713_480,
        label: "临江支路地块 06 / Linjiang lot 06",
        street: "临江支路",
        height_m: 46.0,
        floors: 13,
        style: FacadeStyle::OfficeHotel,
        massing: Massing::ChamferedCorner,
        provenance: Provenance::Authored,
        source: sources::CANGBAI,
    },
    FrontageBuilding {
        osm_id: 809_713_540,
        label: "临江支路地块 08 / Linjiang lot 08",
        street: "临江支路",
        height_m: 25.0,
        floors: 7,
        style: FacadeStyle::CliffLowRise,
        massing: Massing::Block,
        provenance: Provenance::Authored,
        source: sources::CANGBAI,
    },
    // ---- 沧白路 west: 4-6 storey 吊脚楼-adjacent row against the cliff -----
    FrontageBuilding {
        osm_id: 809_713_539,
        label: "沧白路地块 04 / Cangbai lot 04",
        street: "沧白路",
        height_m: 21.0,
        floors: 6,
        style: FacadeStyle::CliffLowRise,
        massing: Massing::Block,
        provenance: Provenance::Authored,
        source: sources::CANGBAI,
    },
    FrontageBuilding {
        osm_id: 809_713_541,
        label: "沧白路地块 06 / Cangbai lot 06",
        street: "沧白路",
        height_m: 15.0,
        floors: 4,
        style: FacadeStyle::CliffLowRise,
        massing: Massing::ChamferedCorner,
        provenance: Provenance::Authored,
        source: sources::CANGBAI,
    },
    FrontageBuilding {
        osm_id: 11_154_724,
        label: "沧白路地块 08 / Cangbai lot 08",
        street: "沧白路",
        height_m: 18.0,
        floors: 5,
        style: FacadeStyle::CliffLowRise,
        massing: Massing::ChamferedCorner,
        provenance: Provenance::Authored,
        source: sources::CANGBAI,
    },
    FrontageBuilding {
        osm_id: 809_713_507,
        label: "沧白路地块 10 / Cangbai lot 10",
        street: "沧白路",
        height_m: 21.0,
        floors: 6,
        style: FacadeStyle::CliffLowRise,
        massing: Massing::Block,
        provenance: Provenance::Authored,
        source: sources::CANGBAI,
    },
    // ---- 沧白路 east, toward the 千厮门 bridge landing -------------------
    FrontageBuilding {
        osm_id: 809_713_486,
        label: "沧白路地块 14 / Cangbai lot 14",
        street: "沧白路",
        height_m: 45.0,
        floors: 12,
        style: FacadeStyle::OfficeHotel,
        massing: Massing::ChamferedCorner,
        provenance: Provenance::Authored,
        source: sources::CANGBAI,
    },
    FrontageBuilding {
        osm_id: 809_713_485,
        label: "沧白路地块 18 / Cangbai lot 18",
        street: "沧白路",
        height_m: 63.0,
        floors: 18,
        style: FacadeStyle::OfficeHotel,
        massing: Massing::ChamferedCorner,
        provenance: Provenance::Authored,
        source: sources::CANGBAI,
    },
    FrontageBuilding {
        osm_id: 809_713_472,
        label: "沧白路地块 22 / Cangbai lot 22",
        street: "沧白路",
        height_m: 28.0,
        floors: 8,
        style: FacadeStyle::CliffLowRise,
        massing: Massing::Block,
        provenance: Provenance::Authored,
        source: sources::CANGBAI,
    },
    // ---- 洪崖洞 upper landing -------------------------------------------
    FrontageBuilding {
        osm_id: 939_578_294,
        label: "洪崖洞 / Hongyadong",
        street: "沧白路",
        height_m: 38.4,
        floors: 12,
        style: FacadeStyle::CliffLowRise,
        massing: Massing::Block,
        provenance: Provenance::Authored,
        source: "stack authored by geography_cq::hongyadong; this row is the lot ceiling",
    },
];

/// Named landmarks that frame the route and whose parcels sit on the plaza frame
/// (民族路 / 民权路 / 邹容路) rather than inside the 48 m corridor band.
///
/// Their heights are the published ones; the point of the pass is the facade
/// (chamfer, crown, relief, material), not the massing number.
pub const ROUTE_LANDMARKS: &[FrontageBuilding] = &[
    FrontageBuilding {
        osm_id: 1_314_075_403,
        label: "重庆环球金融中心 / WFC",
        street: "民族路",
        height_m: 339.0,
        floors: 72,
        style: FacadeStyle::GlassTower,
        massing: Massing::ChamferedCorner,
        provenance: Provenance::Surveyed,
        source: sources::WFC,
    },
    FrontageBuilding {
        osm_id: 412_612_147,
        label: "重庆大都会广场 / Metropolitan Plaza",
        street: "八一路",
        height_m: 144.7,
        floors: 34,
        style: FacadeStyle::DepartmentStore,
        massing: Massing::ChamferedCorner,
        provenance: Provenance::Surveyed,
        source: sources::DADUHUI,
    },
    FrontageBuilding {
        osm_id: 412_612_160,
        label: "英利国际购物中心裙楼 / Yingli podium",
        street: "民权路",
        height_m: 44.0,
        floors: 10,
        style: FacadeStyle::DepartmentStore,
        massing: Massing::ChamferedCorner,
        provenance: Provenance::Authored,
        source: sources::YINGLI,
    },
    FrontageBuilding {
        osm_id: 704_026_256,
        label: "英利国际金融中心 / Yingli IFC",
        street: "民权路",
        height_m: 288.0,
        floors: 58,
        style: FacadeStyle::GlassTower,
        massing: Massing::ChamferedCorner,
        provenance: Provenance::Surveyed,
        source: sources::YINGLI,
    },
    FrontageBuilding {
        osm_id: 486_221_602,
        label: "新华国际 / Xinhua International",
        street: "民权路",
        height_m: 238.6,
        floors: 49,
        style: FacadeStyle::GlassTower,
        massing: Massing::ChamferedCorner,
        provenance: Provenance::Surveyed,
        source: sources::XINHUA,
    },
    FrontageBuilding {
        osm_id: 412_612_144,
        label: "重庆时代广场 / Times Square",
        street: "邹容路",
        height_m: 195.0,
        floors: 43,
        style: FacadeStyle::OfficeHotel,
        massing: Massing::ChamferedCorner,
        provenance: Provenance::Surveyed,
        source: sources::TIMES_SQUARE,
    },
];

/// Every parcel this module dresses: the corridor census, then the landmarks.
pub fn frontage_rows() -> impl Iterator<Item = &'static FrontageBuilding> {
    FRONTAGE_BUILDINGS.iter().chain(ROUTE_LANDMARKS.iter())
}

/// Look up the row for a parcel, if this module owns it.
pub fn frontage_for(osm_id: Option<u64>) -> Option<&'static FrontageBuilding> {
    let id = osm_id?;
    frontage_rows().find(|row| row.osm_id == id)
}

/// True when this module owns the parcel's facade.
pub fn owns_lot(osm_id: Option<u64>) -> bool {
    frontage_for(osm_id).is_some()
}

// ---------------------------------------------------------------------------
// Site frame
// ---------------------------------------------------------------------------

/// One parcel in world XZ: centre, yaw axes, surveyed base and roof.
struct Site {
    center: Vec2,
    half: Vec2,
    x_axis: Vec2,
    z_axis: Vec2,
    y0: f32,
    y1: f32,
    /// Top of the full-width massing tier. Nothing above this is walled at the
    /// parcel edge, so the cladding stops here and the crown takes over.
    tier0_top: f32,
    tiers: usize,
}

impl Site {
    fn from_row(row: &LotRow) -> Self {
        let (sin, cos) = row.yaw_rad.sin_cos();
        let height = lot_height(row).max(3.0);
        let y0 = lot_base_y(row);
        let tiers = lot_tiers(row).clamp(1, 3) as usize;
        Self {
            center: Vec2::from(row.center),
            half: Vec2::new(row.size[0] * 0.5, row.size[1] * 0.5),
            x_axis: Vec2::new(cos, sin),
            z_axis: Vec2::new(-sin, cos),
            y0,
            y1: y0 + height,
            tier0_top: y0 + height * TIER_SHARES[tiers - 1][0],
            tiers,
        }
    }

    fn point(&self, sx: f32, sz: f32) -> Vec2 {
        self.center + self.x_axis * sx + self.z_axis * sz
    }

    /// Horizontal direction from the parcel centre to the monument.
    fn to_monument(&self) -> Vec2 {
        let to = Vec2::new(MONUMENT_X, MONUMENT_Z) - self.center;
        if to.length() < 1e-3 {
            Vec2::new(1.0, 0.0)
        } else {
            to.normalize()
        }
    }

    /// Half-extents of the roof-most massing tier.
    fn top_half(&self) -> Vec2 {
        self.half * TIER_SCALES[self.tiers - 1][self.tiers - 1]
    }
}

/// Which way the monument-facing corner lies along the parcel's x axis.
fn sx_sign(site: &Site, corner: Vec2) -> f32 {
    if (corner - site.center).dot(site.x_axis) >= 0.0 {
        1.0
    } else {
        -1.0
    }
}

/// Which way the monument-facing corner lies along the parcel's z axis.
fn sz_sign(site: &Site, corner: Vec2) -> f32 {
    if (corner - site.center).dot(site.z_axis) >= 0.0 {
        1.0
    } else {
        -1.0
    }
}

/// How far a wing can recede from its chamfer edge along `-right` before it
/// leaves the parcel, metres.
fn wall_run(site: &Site, edge: Vec2, right: Vec2) -> f32 {
    let d = edge - site.center;
    let ru = right.dot(site.x_axis);
    let rv = right.dot(site.z_axis);
    let run = if ru.abs() > rv.abs() {
        let u = d.dot(site.x_axis);
        if ru > 0.0 {
            u + site.half.x
        } else {
            site.half.x - u
        }
    } else {
        let v = d.dot(site.z_axis);
        if rv > 0.0 {
            v + site.half.y
        } else {
            site.half.y - v
        }
    };
    (run - 0.4).max(1.0)
}

/// Wing frame on a parcel wall: `axis` is the outward normal, `offset` the
/// wall centre relative to the parcel centre.
fn wall_frame(center: Vec2, offset: Vec2, axis: Vec2) -> WingFrame {
    WingFrame::from_forward(center + offset, axis)
}

// ---------------------------------------------------------------------------
// Facade builder
// ---------------------------------------------------------------------------

/// One building's meshes, grouped by PBR family before they become props.
struct Groups {
    stone: CpuMesh,
    metal: CpuMesh,
    glass: CpuMesh,
    sign: CpuMesh,
    /// Mounting brackets behind the sign cabinets; merged into the metal group
    /// so the bracket count does not cost another draw.
    bracket: CpuMesh,
}

fn empty_mesh() -> CpuMesh {
    CpuMesh {
        verts: Vec::new(),
        indices: Vec::new(),
    }
}

impl Groups {
    fn new() -> Self {
        Self {
            stone: empty_mesh(),
            metal: empty_mesh(),
            glass: empty_mesh(),
            sign: empty_mesh(),
            bracket: empty_mesh(),
        }
    }

    fn merge_brackets(&mut self) {
        let base = self.metal.verts.len() as u32;
        self.metal.verts.append(&mut self.bracket.verts);
        self.metal
            .indices
            .extend(self.bracket.indices.iter().map(|index| index + base));
        self.bracket.indices.clear();
    }
}

/// Facade material families per recipe. Every entry is an existing directory
/// under `assets/maps/chongqing_cbd/textures`, and every entry resolves through
/// `cbd_demolition::for_prop_texture`.
struct Palette {
    stone: &'static str,
    metal: &'static str,
    glass: &'static str,
    sign: &'static str,
    /// Emissive gain for the sign family; `min(r, g, b) > 1.4` so `pbr.wgsl`
    /// dims it by day.
    sign_tint: Vec3,
    stone_rough: f32,
    metal_metallic: f32,
    glass_rough: f32,
}

fn palette(style: FacadeStyle) -> Palette {
    match style {
        FacadeStyle::GlassTower => Palette {
            stone: "cq_fv_retail_stone_limestone",
            metal: "cq_fv_retail_fin_bronze",
            glass: "cq_fv_office_curtain_teal",
            sign: "cq_led_amber",
            sign_tint: Vec3::new(3.85, 2.55, 1.42),
            stone_rough: 0.62,
            metal_metallic: 0.72,
            glass_rough: 0.16,
        },
        FacadeStyle::DepartmentStore => Palette {
            stone: "cq_fv_dept_stone_ash",
            metal: "cq_fv_retail_fin_champagne",
            glass: "cq_fv_glass_spandrel_pale",
            sign: "cq_led_cyan",
            sign_tint: Vec3::new(1.62, 3.30, 3.90),
            stone_rough: 0.68,
            metal_metallic: 0.66,
            glass_rough: 0.22,
        },
        FacadeStyle::OfficeHotel => Palette {
            stone: "cq_fv_retail_stone_grey",
            metal: "cq_fv_mullion_fin_silver",
            glass: "cq_fv_office_curtain_graphite",
            sign: "cq_fv_sign_frame_red",
            sign_tint: Vec3::new(3.60, 1.55, 1.45),
            stone_rough: 0.58,
            metal_metallic: 0.80,
            glass_rough: 0.19,
        },
        FacadeStyle::CliffLowRise => Palette {
            stone: "cq_fv_mixed_render_warm",
            metal: "cq_fv_mixed_brick_warm",
            glass: "cq_apple_glass",
            sign: "cq_led_red",
            sign_tint: Vec3::new(3.95, 1.48, 1.42),
            stone_rough: 0.74,
            metal_metallic: 0.30,
            glass_rough: 0.24,
        },
    }
}

/// Hero facades for the whole corridor frontage.
///
/// Called from [`landmark_props`](super::realism_props::landmark_props) beside
/// the CBD landmark pass.
pub fn corridor_frontage_facades() -> Vec<PropMesh> {
    let mut out = Vec::new();
    let document = lots();
    for row in document.chunks.iter().flat_map(|chunk| chunk.lots.iter()) {
        let Some(spec) = frontage_for(row.osm_id) else {
            continue;
        };
        // The 洪崖洞 stack is authored by `hongyadong.rs`; this module only
        // records its lot identity, so its facade is not dressed twice.
        if row.osm_id == Some(939_578_294) {
            continue;
        }
        dress_lot(row, spec, &mut out);
    }
    out
}

/// Builds one parcel's facade and appends it to `out`.
fn dress_lot(row: &LotRow, spec: &FrontageBuilding, out: &mut Vec<PropMesh>) {
    let site = Site::from_row(row);
    let pal = palette(spec.style);
    let mut g = Groups::new();
    let dir = site.to_monument();

    // Corner nearest the monument: the chamfer's anchor, and where the two
    // dressed walls meet for a rectangular block.
    let sx = if dir.dot(site.x_axis) >= 0.0 {
        1.0
    } else {
        -1.0
    };
    let sz = if dir.dot(site.z_axis) >= 0.0 {
        1.0
    } else {
        -1.0
    };
    let corner = site.point(sx * site.half.x, sz * site.half.y);

    if spec.massing == Massing::ChamferedCorner {
        build_chamfer(&site, spec, corner, &mut g);
    }
    // The two street walls carry the podium depth, shopfronts and window grid.
    build_wall(
        &site,
        wall_frame(
            site.center,
            site.x_axis * (sx * site.half.x),
            site.x_axis * sx,
        ),
        site.half.y,
        &mut g,
    );
    build_wall(
        &site,
        wall_frame(
            site.center,
            site.z_axis * (sz * site.half.y),
            site.z_axis * sz,
        ),
        site.half.x,
        &mut g,
    );
    build_roof_crown(&site, spec, &mut g);

    emit(g, &pal, out);
}

/// 45-degree chamfered corner: the corner volume, its portal, its fins, and the
/// cabinet that addresses the monument.
fn build_chamfer(site: &Site, spec: &FrontageBuilding, corner: Vec2, g: &mut Groups) {
    let planned: (f32, f32) = match spec.style {
        FacadeStyle::DepartmentStore => (22.0, 26.0),
        FacadeStyle::GlassTower => (16.0, 18.0),
        FacadeStyle::OfficeHotel => (12.0, 14.0),
        FacadeStyle::CliffLowRise => (7.0, 8.0),
    };
    // The chamfer is a real corner cut, not a plane parked outside the parcel:
    // its face runs between the two wall faces, `leg` metres along each, and
    // stands `CHAMFER_PROUD_M` in front of that chord. `face_dir` is the corner's
    // 45-degree bisector, so the chamfer addresses the monument while its two
    // wings stay wall-parallel.
    let diag = (site.x_axis * sx_sign(site, corner) + site.z_axis * sz_sign(site, corner))
        .normalize_or_zero();
    let leg = (planned.0 * 0.5 * std::f32::consts::SQRT_2).min(site.half.x.min(site.half.y) * 0.85);
    let front_w = leg * std::f32::consts::SQRT_2;
    let facing = ChamferedCornerSpec {
        center: corner - diag * (front_w * 0.5) + diag * CHAMFER_PROUD_M,
        face_dir: diag,
        front_w,
        // The wing lengths only shift the wing origins; probe them, then ask the
        // two walls how much room is actually left.
        left_len: 1.0,
        right_len: 1.0,
        wing_angle_rad: std::f32::consts::FRAC_PI_4,
    };
    let (front, probed_left, probed_right) = facing.frames();
    // The chamfer edges sit exactly on the two wall faces; a wing may only
    // recede from its edge as far as that wall runs.
    let edge_left = front.origin - front.right * (front_w * 0.5);
    let edge_right = front.origin + front.right * (front_w * 0.5);
    let left_len = planned.1.min(wall_run(site, edge_left, probed_left.right));
    let right_len = planned
        .1
        .min(wall_run(site, edge_right, probed_right.right));
    let (front, left, right) = ChamferedCornerSpec {
        left_len,
        right_len,
        ..facing
    }
    .frames();
    let top = site.tier0_top;

    // Corner volume: three slabs meeting on the two chamfer edges, each pushed
    // back into the mass, so the corner is solid and the arris is covered.
    for (frame, half, depth) in [
        (front, front_w * 0.5, 3.0f32),
        (left, left_len * 0.5, 2.2),
        (right, right_len * 0.5, 2.2),
    ] {
        push_wing_box(
            &mut g.stone,
            frame,
            -half,
            half,
            -depth,
            0.0,
            site.y0 - 0.4,
            top,
            UV_TILE_M,
        );
    }

    // Primary relief: a multi-storey recessed portal on the chamfer, the grammar
    // every 解放碑 mall corner shares.
    let portal_h = (top - site.y0).min(13.5);
    push_recessed_portal(
        &mut g.stone,
        &mut g.glass,
        front,
        -front_w * 0.26,
        front_w * 0.26,
        0.0,
        2.4,
        site.y0,
        site.y0 + portal_h,
        0.9,
        UV_TILE_M,
    );

    // Secondary articulation: vertical fins over the shaft above the portal.
    let fin_bottom = site.y0 + portal_h + 1.4;
    if top - fin_bottom > 5.0 {
        let count = (front_w / 2.4).round().max(3.0) as usize;
        push_louver_fins(
            &mut g.metal,
            front,
            -front_w * 0.5 + 1.0,
            front_w * 0.5 - 1.0,
            count,
            0.0,
            0.34,
            fin_bottom,
            top - 0.6,
            0.13,
            UV_TILE_M,
        );
    }

    // Billboard cabinet addressing the monument, emissive sheet inside the rails.
    let band = top - site.y0;
    if band > 20.0 {
        let y0 = site.y0 + band * 0.62;
        let y1 = (y0 + 6.0).min(top - 2.0);
        push_framed_billboard(
            &mut g.metal,
            front,
            -front_w * 0.30,
            front_w * 0.30,
            -0.2,
            0.0,
            y0,
            y1,
            0.22,
            UV_TILE_M,
        );
        push_wing_box(
            &mut g.sign,
            front,
            -front_w * 0.30 + 0.22,
            front_w * 0.30 - 0.22,
            -0.06,
            0.04,
            y0 + 0.22,
            y1 - 0.22,
            UV_TILE_M,
        );
    }

    // Wing elevation: pierced windows so the two receding faces read as rooms.
    let rows = (((top - site.y0 - 5.6) / 3.6).floor()).clamp(2.0, 9.0) as usize;
    for (frame, wing) in [(left, left_len), (right, right_len)] {
        let u = wing * 0.5 - 1.2;
        push_recessed_window_grid(
            &mut g.stone,
            &mut g.glass,
            frame,
            -u,
            u,
            0.0,
            site.y0 + 4.6,
            top - 1.0,
            4,
            rows,
            0.34,
            0.42,
            0.22,
            0.12,
            0.07,
            UV_TILE_M,
        );
    }
}

/// A street-parallel wall: podium depth, shopfront bays, window grid, cornices.
fn build_wall(site: &Site, frame: WingFrame, half_u: f32, g: &mut Groups) {
    let top = site.tier0_top;
    let u = (half_u - 0.8).max(1.5);
    if top - site.y0 < 6.0 {
        return;
    }

    // Ground floor: plinth, threshold and shopfront bays along the pavement.
    push_shopfront_depth(
        &mut g.stone,
        &mut g.glass,
        frame,
        -u,
        u,
        0.0,
        site.y0,
        site.y0 + 4.6,
        0.0,
        0.32,
        0.12,
        0.35,
        UV_TILE_M,
    );

    // Upper floors: a recessed window grid, one row per 3.4 m storey.
    let rows = (((top - site.y0 - 6.0) / 3.4).floor()).clamp(0.0, 24.0) as usize;
    if rows > 0 {
        push_recessed_window_grid(
            &mut g.stone,
            &mut g.glass,
            frame,
            -u,
            u,
            0.0,
            site.y0 + 5.2,
            top - 0.8,
            ((u * 2.0) / 3.6).floor().clamp(1.0, 12.0) as usize,
            rows,
            0.30,
            0.44,
            0.24,
            0.14,
            0.08,
            UV_TILE_M,
        );
    }

    // Cantilevered cornices: one over the shopfronts, one at the tier top.
    push_cornice(
        &mut g.stone,
        frame,
        -u,
        u,
        0.0,
        1.1,
        site.y0 + 5.0,
        0.34,
        UV_TILE_M,
    );
    push_cornice(
        &mut g.metal,
        frame,
        -u,
        u,
        0.0,
        1.3,
        top - 0.5,
        0.40,
        UV_TILE_M,
    );

    // Awning row and a blade sign: the only soft dressing the street has.
    if (top - site.y0) > 8.0 {
        for frac in [-0.55f32, 0.55] {
            let center = u * frac;
            push_awning(
                &mut g.metal,
                frame,
                center - 2.0,
                center + 2.0,
                0.0,
                1.5,
                site.y0 + 4.3,
                0.42,
                0.08,
                UV_TILE_M,
            );
        }
        push_emissive_sign_box(
            &mut g.metal,
            &mut g.sign,
            &mut g.bracket,
            frame,
            -0.9,
            0.9,
            0.0,
            0.36,
            site.y0 + 6.2,
            site.y0 + 11.4,
            0.10,
            UV_TILE_M,
        );
    }
}

/// Roof crown: a three-tier ziggurat inside the top-tier footprint, plus the
/// fanned curtain-wall sail the hotel grammar borrows from 时代广场.
///
/// The crown is built on the **parcel's own axes** rather than a frame rotated to
/// face the monument: a rotated frame can only bound the footprint, so a crown
/// built on one steps outside the parcel and floats over the pavement.
fn build_roof_crown(site: &Site, spec: &FrontageBuilding, g: &mut Groups) {
    let top = site.top_half();
    if top.x < 4.0 || top.y < 4.0 {
        return;
    }
    let height = (site.y1 - site.y0).max(12.0);
    let crown_h = (height * 0.10).clamp(5.0, 15.0);
    // Origin on the +x wall at roof height: u runs along z, v back into the
    // footprint, so `u_half = top.y` and `v` spans the full `2 * top.x`.
    let frame = WingFrame::from_forward(site.center + site.x_axis * top.x, site.x_axis);
    if spec.style == FacadeStyle::OfficeHotel {
        // Fanned sail: three overlapping panels tilted 6 degrees apart on the
        // wall that faces the monument, the grammar the brief names for
        // 时代广场 and the 沧白路 east hotel.
        for k in 0..3 {
            let u = -top.y * 0.30 + k as f32 * top.y * 0.30;
            push_angled_panel(
                &mut g.glass,
                frame,
                u,
                0.0,
                top.y * 0.34,
                0.30,
                site.y1 - crown_h * 0.75,
                site.y1 - 0.4,
                -0.105 + k as f32 * 0.105,
                UV_TILE_M,
            );
        }
    }
    push_stepped_crown(
        &mut g.metal,
        frame,
        top.y,
        -2.0 * top.x,
        0.0,
        site.y1 - crown_h,
        3,
        crown_h / 3.0,
        1.4,
        UV_TILE_M,
    );
}

/// Finalises the four material groups into props.
fn emit(mut g: Groups, pal: &Palette, out: &mut Vec<PropMesh>) {
    g.merge_brackets();
    for (mut mesh, family, rough, metallic, tint) in [
        (g.stone, pal.stone, pal.stone_rough, 0.0, Vec3::ONE),
        (g.metal, pal.metal, 0.42, pal.metal_metallic, Vec3::ONE),
        (g.glass, pal.glass, pal.glass_rough, 0.18, Vec3::ONE),
        (g.sign, pal.sign, 0.30, 0.0, pal.sign_tint),
    ] {
        if mesh.indices.len() < 3 {
            continue;
        }
        repair_winding(&mut mesh);
        reproject_uvs(&mut mesh, UV_TILE_M);
        out.push(PropMesh::textured(
            mesh, family, rough, metallic, tint, false,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::city_chunks::cbd_demolition;
    /// The six streets the v0.4.1 brief puts in this stream.
    const CORRIDOR_STREETS: &[&str] = &[
        "民族路",
        "民权路",
        "邹容路",
        "沧白路",
        "八一路",
        "嘉陵江滨江路",
        "临江支路",
    ];

    /// Centreline segments of the dressed corridor.
    fn corridor_route() -> Vec<(Vec2, Vec2)> {
        super::super::corridor::corridor_route()
    }

    fn distance_to_route(p: Vec2, route: &[(Vec2, Vec2)]) -> f32 {
        route
            .iter()
            .map(|(a, b)| {
                let ab = *b - *a;
                let len2 = ab.length_squared();
                let t = if len2 < 1e-6 {
                    0.0
                } else {
                    ((p - *a).dot(ab) / len2).clamp(0.0, 1.0)
                };
                (*a + ab * t).distance(p)
            })
            .fold(f32::MAX, f32::min)
    }

    /// The committed lot row for one parcel.
    fn lot_row(osm_id: u64) -> &'static LotRow {
        lots()
            .chunks
            .iter()
            .flat_map(|chunk| chunk.lots.iter())
            .find(|row| row.osm_id == Some(osm_id))
            .unwrap_or_else(|| panic!("no lot row for osm {osm_id}"))
    }

    /// Every lot within [`FRONTAGE_RADIUS_M`] of the dressed corridor.
    fn corridor_lots() -> Vec<&'static LotRow> {
        let route = corridor_route();
        lots()
            .chunks
            .iter()
            .flat_map(|chunk| chunk.lots.iter())
            .filter(|row| distance_to_route(Vec2::from(row.center), &route) <= FRONTAGE_RADIUS_M)
            .collect()
    }

    #[test]
    fn frontage_census_matches_the_corridor() {
        let rows = corridor_lots();
        assert_eq!(
            rows.len(),
            FRONTAGE_BUILDINGS.len(),
            "the corridor frontage census changed: {} lots within {FRONTAGE_RADIUS_M} m vs {} \
             table rows — update FRONTAGE_BUILDINGS",
            rows.len(),
            FRONTAGE_BUILDINGS.len()
        );
        for row in rows {
            let spec = frontage_for(row.osm_id).unwrap_or_else(|| {
                panic!(
                    "corridor lot {:?} at {:?} has no frontage row",
                    row.name, row.center
                )
            });
            assert!(
                CORRIDOR_STREETS.contains(&spec.street),
                "{} is filed as {}, which is not one of the corridor streets",
                spec.label,
                spec.street
            );
        }
    }

    #[test]
    fn frontage_lots_carry_their_real_massing() {
        for spec in frontage_rows() {
            let row = lots()
                .chunks
                .iter()
                .flat_map(|chunk| chunk.lots.iter())
                .find(|row| row.osm_id == Some(spec.osm_id))
                .unwrap_or_else(|| panic!("{} has no lot row", spec.label));
            assert_eq!(row.name, spec.label, "lot {} name drifted", spec.osm_id);
            assert_eq!(row.floors, spec.floors, "{} floors drifted", spec.label);
            if spec.provenance != Provenance::OsmMeasured {
                assert!(
                    (row.height_m - spec.height_m).abs() < 0.05,
                    "{} height {} drifted from {}",
                    spec.label,
                    row.height_m,
                    spec.height_m
                );
                assert_ne!(
                    row.height_source.as_deref(),
                    Some("district_median_estimate"),
                    "{} is still a district-median placeholder",
                    spec.label
                );
            }
        }
    }

    #[test]
    fn no_corridor_lot_is_left_on_a_district_median_estimate() {
        for row in corridor_lots() {
            assert_ne!(
                row.height_source.as_deref(),
                Some("district_median_estimate"),
                "corridor lot {:?} at {:?} is still an estimate",
                row.name,
                row.center
            );
        }
    }

    /// The height the engine *builds* must be the authored one, not a district
    /// band. `lot_height` is what `push_parcel` and the label layer read, so this
    /// is the end-to-end form of "no lot on the route resolves to
    /// `district_median_estimate`".
    #[test]
    fn corridor_lots_build_at_their_authored_height() {
        for row in corridor_lots() {
            let built = lot_height(row);
            assert!(
                (built - row.height_m.max(3.0)).abs() < 0.05,
                "corridor lot {:?} builds at {built} m, not its authored {} m",
                row.name,
                row.height_m
            );
            assert_ne!(
                row.height_source.as_deref(),
                Some("district_median_estimate"),
                "corridor lot {:?} is still re-profiled from an estimate",
                row.name
            );
        }
    }

    /// 重庆大都会广场 is the named exception the brief calls out: 16,000 m² of
    /// parcel committed as a 38.4 m / 12 F mid-rise. Its parcel is unchanged
    /// (182.1 × 87.8 m) and its massing is now the 144.7 m / 34 F office tower
    /// over the department-store podium.
    ///
    /// The loaded document is 182.1 × 86.33 m, not 87.8 m: the v0.2.13 street ↔
    /// footprint reconciliation trims 1.47 m of depth off the 八一路 face to clear
    /// the carriageway, before this module ever sees the row. The test pins the
    /// *committed* parcel through the fix record, so the trim cannot hide a
    /// different parcel.
    #[test]
    fn metropolitan_plaza_carries_its_real_massing_on_its_real_parcel() {
        let row = lot_row(412_612_147);
        let fix = footprint_fix_report()
            .iter()
            .find(|fix| fix.osm_id == Some(412_612_147));
        match fix {
            Some(fix) => {
                assert!(
                    (fix.before_size[0] - 182.1).abs() < 0.05
                        && (fix.before_size[1] - 87.8).abs() < 0.05,
                    "大都会 was committed as {:?}, not 182.1 x 87.8",
                    fix.before_size
                );
                assert_eq!(fix.kind, "resize", "大都会 left its parcel");
                println!(
                    "大都会 parcel: committed {:.1} x {:.1} m, loaded {:.1} x {:.1} m ({})",
                    fix.before_size[0],
                    fix.before_size[1],
                    row.size[0],
                    row.size[1],
                    fix.roads.join(", ")
                );
            }
            None => assert_eq!(row.size, [182.1, 87.8], "大都会 parcel was resized"),
        }
        assert!(
            (row.size[0] - 182.1).abs() < 0.05,
            "大都会 frontage width {} m",
            row.size[0]
        );
        assert!(
            row.size[1] > 86.0 && row.size[1] <= 87.85,
            "大都会 depth {} m left the committed 87.8 m parcel",
            row.size[1]
        );
        assert!(
            (row.height_m - 144.7).abs() < 0.05,
            "大都会 height {} m",
            row.height_m
        );
        assert_eq!(row.floors, 34, "大都会 floor count");
        assert_eq!(row.name, "重庆大都会广场 / Metropolitan Plaza");
        assert_ne!(
            row.height_source.as_deref(),
            Some("district_median_estimate")
        );
        let spec = frontage_for(row.osm_id).expect("大都会 is a route landmark");
        assert_eq!(spec.provenance, Provenance::Surveyed);
        assert!(spec.source.starts_with("http"), "大都会 needs a citation");
        // The planned twin towers sit inside the parcel, not over the street.
        assert!(row.size[0] / row.size[1] > 2.0, "podium plan is 182 x 88 m");
    }

    /// Night signage must reach the renderer on a practical (HDR) tint, not just
    /// sit in the palette: `pbr.wgsl` only emits above `min(r,g,b) > 1.4` and dims
    /// by `day_emissive_scale`, so a tint at or below 1.4 is a dead sign by night.
    #[test]
    fn emitted_night_sign_meshes_carry_hdr_tints() {
        let sign_families: Vec<&'static str> = [
            FacadeStyle::GlassTower,
            FacadeStyle::DepartmentStore,
            FacadeStyle::OfficeHotel,
            FacadeStyle::CliffLowRise,
        ]
        .into_iter()
        .map(|style| palette(style).sign)
        .collect();
        let mut signs = 0;
        for spec in frontage_rows() {
            if spec.osm_id == 939_578_294 {
                continue;
            }
            let mut parts = Vec::new();
            dress_lot(lot_row(spec.osm_id), spec, &mut parts);
            for part in parts {
                let family = part.texture.expect("frontage prop family");
                if !sign_families.contains(&family) {
                    continue;
                }
                signs += 1;
                let min = part.tint.x.min(part.tint.y).min(part.tint.z);
                assert!(
                    min > 1.4,
                    "{} sign {family} carries tint {:?}, min {min}",
                    spec.label,
                    part.tint
                );
            }
        }
        assert!(signs >= 18, "only {signs} lit signs on the whole corridor");
    }

    /// Every triangle's winding agrees with the normal it was authored with, which
    /// is what `repair_winding` guarantees and what keeps the opaque pass from
    /// culling the facade away. A reversed triangle would face into the building.
    #[test]
    fn facade_winding_agrees_with_the_authored_normal() {
        for part in corridor_frontage_facades() {
            for tri in part.mesh.indices.chunks_exact(3) {
                let v = [
                    &part.mesh.verts[tri[0] as usize],
                    &part.mesh.verts[tri[1] as usize],
                    &part.mesh.verts[tri[2] as usize],
                ];
                let p: Vec<Vec3> = v.iter().map(|v| Vec3::from(v.pos)).collect();
                let n: Vec<Vec3> = v.iter().map(|v| Vec3::from(v.normal)).collect();
                let geo = (p[1] - p[0]).cross(p[2] - p[0]);
                if geo.length_squared() < 1e-9 {
                    continue;
                }
                let authored = n[0] + n[1] + n[2];
                assert!(
                    geo.dot(authored) > 0.0,
                    "inward-wound triangle in {:?}",
                    part.texture
                );
            }
        }
    }

    /// `reproject_uvs` must project in metres: on every triangle, one UV unit is
    /// exactly [`UV_TILE_M`] of surface, so texel density is inside the 1.0-2.4 m
    /// band the roadmap asks for and the normal map does not shear with height.
    #[test]
    fn facade_uvs_are_projected_in_metres() {
        let mut edges = 0;
        for part in corridor_frontage_facades() {
            for tri in part.mesh.indices.chunks_exact(3) {
                for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[0], tri[2])] {
                    let va = &part.mesh.verts[a as usize];
                    let vb = &part.mesh.verts[b as usize];
                    let world = (Vec3::from(va.pos) - Vec3::from(vb.pos)).length();
                    let uv = (Vec2::from(va.uv) - Vec2::from(vb.uv)).length() * UV_TILE_M;
                    assert!(
                        (world - uv).abs() <= 0.02 + world * 0.01,
                        "{:?}: a {world:.3} m edge projects to {uv:.3} m of UV",
                        part.texture
                    );
                    edges += 1;
                }
            }
        }
        assert!(edges > 1_000, "only {edges} facade edges measured");
    }

    /// The facade pass is wired into the landmark prop list, not merely available:
    /// `landmark_props` must contain at least the meshes this module builds.
    #[test]
    fn frontage_facades_are_registered_in_landmark_props() {
        let mine = corridor_frontage_facades();
        assert!(mine.len() >= 60, "only {} frontage meshes", mine.len());
        let scene = landmark_props();
        for family in [
            "cq_fv_retail_stone_limestone",
            "cq_fv_retail_fin_bronze",
            "cq_fv_office_curtain_teal",
            "cq_led_amber",
        ] {
            let built = mine
                .iter()
                .filter(|part| part.texture == Some(family))
                .count();
            let registered = scene
                .iter()
                .filter(|part| part.texture == Some(family))
                .count();
            assert!(
                registered >= built,
                "{family}: {built} frontage meshes but only {registered} in the scene"
            );
        }
    }

    /// Numeric census of what the tables encode: height, floors, surveyed parcel
    /// and the extent the cladding actually reaches in the parcel's own frame.
    /// Run with `--nocapture` to print the table the report quotes.
    #[test]
    fn frontage_census_report() {
        println!(
            "{:<42} {:>11} {:>6} {:>3} {:>15} {:>15} {:>9}",
            "label", "osm_id", "h_m", "fl", "parcel_w x d", "facade_w x d", "prov"
        );
        let mut tall = 0;
        for spec in frontage_rows() {
            let row = lot_row(spec.osm_id);
            let site = Site::from_row(row);
            let mut parts = Vec::new();
            dress_lot(row, spec, &mut parts);
            let mut wu = 0.0f32;
            let mut wv = 0.0f32;
            for part in &parts {
                for vertex in &part.mesh.verts {
                    let p = Vec3::from(vertex.pos);
                    let d = Vec2::new(p.x, p.z) - site.center;
                    wu = wu.max(d.dot(site.x_axis).abs());
                    wv = wv.max(d.dot(site.z_axis).abs());
                }
            }
            if spec.height_m >= 100.0 {
                tall += 1;
            }
            println!(
                "{:<42} {:>11} {:>6.1} {:>3} {:>7.1}x{:<7.1} {:>7.1}x{:<7.1} {:>9?}",
                spec.label,
                spec.osm_id,
                spec.height_m,
                spec.floors,
                row.size[0],
                row.size[1],
                2.0 * wu,
                2.0 * wv,
                spec.provenance
            );
        }
        assert!(tall >= 6, "only {tall} buildings over 100 m on the route");
    }

    #[test]
    fn every_hero_building_is_reachable_by_its_stable_label() {
        let labels = crate::city_chunks::building_labels::collect_cq();
        for spec in frontage_rows() {
            let key = format!("osm:{}", spec.osm_id);
            let label = labels
                .iter()
                .find(|label| label.stable_key == key)
                .unwrap_or_else(|| panic!("{} has no stable label", spec.label));
            assert_eq!(label.name, spec.label, "{} label text drifted", spec.label);
            assert!(label.roof_y > 0.0);
        }
    }

    #[test]
    fn every_facade_family_resolves_through_demolition() {
        for style in [
            FacadeStyle::GlassTower,
            FacadeStyle::DepartmentStore,
            FacadeStyle::OfficeHotel,
            FacadeStyle::CliffLowRise,
        ] {
            let pal = palette(style);
            for family in [pal.stone, pal.metal, pal.glass, pal.sign] {
                let policy = cbd_demolition::for_prop_texture(family).unwrap_or_else(|| {
                    panic!(
                        "facade family {family} has no demolition policy, so the building \
                         would be static geometry and never open when shot"
                    )
                });
                assert!(
                    policy.profile.props.destructible,
                    "{family} resolves but is marked indestructible"
                );
                assert!(
                    policy.profile.breach_threshold.is_finite()
                        && policy.profile.breach_threshold > 0.0,
                    "{family} has no finite breach threshold ({})",
                    policy.profile.breach_threshold
                );
                assert!(
                    policy.profile.thin_shell,
                    "{family} is not a cladding shell"
                );
            }
        }
    }

    #[test]
    fn facades_are_wound_outward_and_carry_uvs() {
        let parts = corridor_frontage_facades();
        assert!(
            parts.len() >= 18,
            "only {} frontage meshes for the whole corridor",
            parts.len()
        );
        for part in &parts {
            assert!(part.mesh.indices.len() >= 3);
            assert_eq!(part.mesh.indices.len() % 3, 0);
            for vertex in &part.mesh.verts {
                for value in vertex.pos.iter().chain(vertex.normal.iter()) {
                    assert!(value.is_finite(), "non-finite frontage vertex");
                }
                assert!(
                    vertex.uv[0] != 0.0 || vertex.uv[1] != 0.0,
                    "frontage vertex has a zero UV"
                );
            }
            let family = part.texture.expect("frontage prop without a family");
            assert!(
                cbd_demolition::for_prop_texture(family).is_some(),
                "{family} does not resolve"
            );
        }
    }

    #[test]
    fn night_signs_are_hdr_so_daylight_dims_them() {
        for style in [
            FacadeStyle::GlassTower,
            FacadeStyle::DepartmentStore,
            FacadeStyle::OfficeHotel,
            FacadeStyle::CliffLowRise,
        ] {
            let tint = palette(style).sign_tint;
            let min = tint.x.min(tint.y).min(tint.z);
            assert!(
                min > 1.4,
                "{style:?} sign tint {tint:?} is not a practical bulb (min {min})"
            );
        }
    }

    /// The cladding is a 1.6 m-deep relief on the surveyed footprint: measured
    /// vertex by vertex in the parcel's own frame, no facade reaches further.
    #[test]
    fn facades_hug_the_surveyed_parcel() {
        for spec in frontage_rows() {
            let row = lots()
                .chunks
                .iter()
                .flat_map(|chunk| chunk.lots.iter())
                .find(|row| row.osm_id == Some(spec.osm_id))
                .expect("census row has a lot");
            let mut parts = Vec::new();
            dress_lot(row, spec, &mut parts);
            assert!(!parts.is_empty(), "{} built no facade", spec.label);
            let site = Site::from_row(row);
            let mut worst_u = 0.0f32;
            let mut worst_v = 0.0f32;
            let mut lowest = f32::MAX;
            for part in &parts {
                for vertex in &part.mesh.verts {
                    let p = Vec3::from(vertex.pos);
                    let d = Vec2::new(p.x, p.z) - site.center;
                    worst_u = worst_u.max(d.dot(site.x_axis).abs());
                    worst_v = worst_v.max(d.dot(site.z_axis).abs());
                    lowest = lowest.min(p.y);
                }
            }
            let limit_u = site.half.x + 1.6;
            let limit_v = site.half.y + 1.6;
            assert!(
                worst_u <= limit_u && worst_v <= limit_v,
                "{} facade reaches ({worst_u:.2}, {worst_v:.2}) m from centre, parcel half is \
                 ({:.2}, {:.2})",
                spec.label,
                site.half.x,
                site.half.y
            );
            assert!(
                lowest >= site.y0 - 0.6,
                "{} facade starts {:.2} m below the parcel base",
                spec.label,
                site.y0 - lowest
            );
        }
    }
}
