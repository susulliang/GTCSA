//! v0.2.6 W3 Wave 1 — isolated massing prototypes.
//!
//! Scope is deliberately **prototype only**: the four starting recipes from
//! `roadmaps/v0.2.6-implementation-plan.md` §4 (rounded wedge podium, terraced
//! slab, perforated/braced megablock, recessed service base) plus the skewed
//! upper link from the plan's `skew_link` sample. Nothing here is registered in
//! `build_hk_city_map`, so the shipped world's draw list and the HDR path are
//! unchanged; integration through `build_chunk_mesh_owned` is a later W3/W4
//! step.
//!
//! Every recipe takes a parcel polygon, entrance sockets, a grade and reserved
//! voids, and returns parcel-local geometry at three LODs plus an independent
//! collision proxy set. All materials are the existing twelve CC0 facade packs;
//! no new bitmap or atlas input is introduced.
//!
//! Reference material (`target_look/`) is used for proportions and section
//! reading only. It is never sampled, traced or redistributed by this module.

#![allow(dead_code)] // prototype API until W4 registers a recipe selector

use std::f32::consts::PI;

use engine_render::CpuMesh;
use glam::{Quat, Vec2, Vec3};

use super::archetypes::{FacadeMaterial, MeshBuilder, UvMode, uv_point};

/// Grade clearance a walking aisle must keep in every kit (plan §4).
pub const MIN_AISLE_M: f32 = 2.4;
/// Clear height expected at a service door / arcade entrance.
pub const MIN_DOOR_HEIGHT_M: f32 = 2.1;
/// Plan §7: the far-field HLOD triangle ceiling for one chunk.
pub const HLOD_MAX_TRIS: usize = 1_500;

// ---------------------------------------------------------------------------
// Recipe ids and kits
// ---------------------------------------------------------------------------

/// Data-driven recipe id; district data selects one of these by string.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RecipeId {
    CrescentPodium,
    TerracedSlab,
    PerforatedMegablock,
    RecessedServiceBase,
}

impl RecipeId {
    pub const ALL: [RecipeId; 4] = [
        Self::CrescentPodium,
        Self::TerracedSlab,
        Self::PerforatedMegablock,
        Self::RecessedServiceBase,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::CrescentPodium => "w3_crescent_podium",
            Self::TerracedSlab => "w3_terraced_slab",
            Self::PerforatedMegablock => "w3_perforated_megablock",
            Self::RecessedServiceBase => "w3_recessed_service_base",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|recipe| recipe.id() == id)
    }
}

/// Detail level. The step count is the number of segments used to round one
/// convex corner, so the same footprint ring is shared by every tier and span.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtoLod {
    High,
    Baked,
    Far,
}

impl ProtoLod {
    pub const ALL: [ProtoLod; 3] = [Self::High, Self::Baked, Self::Far];

    pub const fn steps(self) -> usize {
        match self {
            Self::High => 6,
            Self::Baked => 2,
            Self::Far => 1,
        }
    }

    const fn uv_mode(self, _material: FacadeMaterial) -> UvMode {
        // Prototype batches reuse the storey-module metre band on every LOD, so
        // the curved ring keeps one continuous UV station from High to Far.
        let _ = self;
        UvMode::Tiled
    }
}

/// Dimensions of one recipe. Units are metres; every value is a prototype
/// proposal, not a survey measurement.
#[derive(Clone, Copy, Debug)]
pub struct MassingKit {
    pub recipe: RecipeId,
    /// Setback from the parcel boundary to the built face.
    pub setback_m: f32,
    /// Corner radius of the rounded footprint ring.
    pub corner_radius_m: f32,
    /// Clear height of the ground arcade / service recess.
    pub recess_height_m: f32,
    /// Depth of the ground arcade / service recess.
    pub recess_depth_m: f32,
    /// Height of the podium band above grade.
    pub podium_height_m: f32,
    /// Extra inset of a stacked tower or upper terraces.
    pub upper_setback_m: f32,
    /// Height of the stacked tower above the podium.
    pub tower_height_m: f32,
    /// Step between terraced tiers (terraced slab only).
    pub terrace_step_m: f32,
    /// Megablock perforation module in metres (width, height).
    pub panel_m: Vec2,
    /// Minimum clear walking aisle the kit reserves.
    pub min_aisle_m: f32,
    /// Podium / primary shell material.
    pub shell: FacadeMaterial,
    /// Upper mass material.
    pub upper: FacadeMaterial,
    /// Parapet, fin, frame and brace material.
    pub trim: FacadeMaterial,
    /// Floor and apron material.
    pub floor: FacadeMaterial,
    /// Door, shutter and vent material.
    pub opening: FacadeMaterial,
    /// Structural base / plinth material.
    pub plinth: FacadeMaterial,
}

impl MassingKit {
    pub fn for_recipe(recipe: RecipeId) -> Self {
        match recipe {
            RecipeId::CrescentPodium => Self {
                recipe,
                setback_m: 2.8,
                corner_radius_m: 2.4,
                recess_height_m: 4.6,
                recess_depth_m: 3.2,
                podium_height_m: 11.6,
                upper_setback_m: 2.4,
                tower_height_m: 30.0,
                terrace_step_m: 0.0,
                panel_m: Vec2::new(2.1, 2.4),
                min_aisle_m: 2.6,
                shell: FacadeMaterial::TerrazzoPodiumStone,
                upper: FacadeMaterial::CurtainGlassModern,
                trim: FacadeMaterial::HkMosaicTileCream,
                floor: FacadeMaterial::SidewalkPavingBlocks,
                opening: FacadeMaterial::CurtainGlassWarm,
                plinth: FacadeMaterial::GraniteRetainingWall,
            },
            RecipeId::TerracedSlab => Self {
                recipe,
                setback_m: 2.2,
                corner_radius_m: 1.0,
                recess_height_m: 4.4,
                recess_depth_m: 3.0,
                podium_height_m: 12.0,
                upper_setback_m: 2.4,
                tower_height_m: 9.0,
                terrace_step_m: 2.4,
                panel_m: Vec2::new(2.4, 2.6),
                min_aisle_m: 2.4,
                shell: FacadeMaterial::OfficeConcreteGrid,
                upper: FacadeMaterial::HkMosaicTileTeal,
                trim: FacadeMaterial::HkMosaicTileCream,
                floor: FacadeMaterial::SidewalkPavingBlocks,
                opening: FacadeMaterial::CorrugatedRollShutter,
                plinth: FacadeMaterial::GraniteRetainingWall,
            },
            RecipeId::PerforatedMegablock => Self {
                recipe,
                setback_m: 3.0,
                corner_radius_m: 1.2,
                recess_height_m: 5.4,
                recess_depth_m: 3.2,
                podium_height_m: 46.0,
                upper_setback_m: 0.0,
                tower_height_m: 0.0,
                terrace_step_m: 0.0,
                panel_m: Vec2::new(2.1, 2.4),
                min_aisle_m: 2.5,
                shell: FacadeMaterial::BrutalistBoardConcrete,
                upper: FacadeMaterial::HkMosaicTileCream,
                trim: FacadeMaterial::HkMosaicTileTeal,
                floor: FacadeMaterial::SidewalkPavingBlocks,
                opening: FacadeMaterial::CorrugatedRollShutter,
                plinth: FacadeMaterial::GraniteRetainingWall,
            },
            RecipeId::RecessedServiceBase => Self {
                recipe,
                setback_m: 2.0,
                corner_radius_m: 0.8,
                recess_height_m: 7.2,
                recess_depth_m: 3.2,
                podium_height_m: 28.0,
                upper_setback_m: 0.0,
                tower_height_m: 0.0,
                terrace_step_m: 0.0,
                panel_m: Vec2::new(1.8, 1.2),
                min_aisle_m: 2.5,
                shell: FacadeMaterial::BrutalistBoardConcrete,
                upper: FacadeMaterial::WeatheredRedBrick,
                trim: FacadeMaterial::GraniteRetainingWall,
                floor: FacadeMaterial::SidewalkPavingBlocks,
                opening: FacadeMaterial::CorrugatedRollShutter,
                plinth: FacadeMaterial::TerrazzoPodiumStone,
            },
        }
    }

    /// Rejects a kit that would shrink the public realm or lose its door.
    pub fn validate(&self) -> Result<(), String> {
        let positive = [
            ("setback_m", self.setback_m),
            ("corner_radius_m", self.corner_radius_m),
            ("recess_height_m", self.recess_height_m),
            ("recess_depth_m", self.recess_depth_m),
            ("podium_height_m", self.podium_height_m),
            ("min_aisle_m", self.min_aisle_m),
        ];
        for (name, value) in positive {
            if !value.is_finite() || value <= 0.0 {
                return Err(format!("{name} must be a positive finite metre value"));
            }
        }
        if self.recess_height_m < MIN_DOOR_HEIGHT_M + 0.6 {
            return Err(format!(
                "recess_height_m {:.2} leaves no lintel above a {MIN_DOOR_HEIGHT_M} m door",
                self.recess_height_m
            ));
        }
        if self.min_aisle_m < MIN_AISLE_M {
            return Err(format!(
                "min_aisle_m {:.2} is below the {MIN_AISLE_M} m public clear aisle",
                self.min_aisle_m
            ));
        }
        if self.recess_depth_m + 1e-3 < self.min_aisle_m {
            return Err(format!(
                "recess_depth_m {:.2} cannot hold a {:.2} m aisle",
                self.recess_depth_m, self.min_aisle_m
            ));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Parcel input
// ---------------------------------------------------------------------------

/// One entrance socket on the parcel's street face.
#[derive(Clone, Debug)]
pub struct DoorSocket {
    pub id: String,
    /// Offset along the street face from its midpoint (metres, + = right).
    pub along_m: f32,
    pub width_m: f32,
    pub height_m: f32,
}

/// A vertical volume that must stay free (public footway, service lane, tram
/// platform, reserved path). Prototypes never build inside it.
#[derive(Clone, Copy, Debug)]
pub struct ReservedVoid {
    pub min: Vec2,
    pub max: Vec2,
    pub clear_height_m: f32,
    pub label: &'static str,
}

/// Parcel-local XZ rectangle.
#[derive(Clone, Copy, Debug)]
pub struct Rect2 {
    pub min: Vec2,
    pub max: Vec2,
}

impl Rect2 {
    pub fn from_min_max(min: Vec2, max: Vec2) -> Self {
        Self {
            min: min.min(max),
            max: min.max(max),
        }
    }

    pub fn width(&self) -> f32 {
        self.max.x - self.min.x
    }

    pub fn depth(&self) -> f32 {
        self.max.y - self.min.y
    }

    pub fn centre(&self) -> Vec2 {
        (self.min + self.max) * 0.5
    }
}

/// Parcel input shared by every recipe.
#[derive(Clone, Debug)]
pub struct Parcel {
    pub id: String,
    /// Convex CCW polygon in parcel-local XZ metres.
    pub polygon: Vec<Vec2>,
    /// Ground elevation of the parcel (grade datum).
    pub grade_y: f32,
    /// Outward horizontal direction of the street face.
    pub street_dir: Vec2,
    pub doors: Vec<DoorSocket>,
}

impl Parcel {
    pub fn validate(&self) -> Result<(), String> {
        if self.polygon.len() < 3 {
            return Err(format!("{}: polygon needs ≥ 3 points", self.id));
        }
        if !self.polygon.iter().all(|p| p.is_finite()) {
            return Err(format!("{}: non-finite polygon point", self.id));
        }
        let area = signed_area(&self.polygon);
        if area <= 1.0 {
            return Err(format!(
                "{}: polygon area {:.2} m² is degenerate",
                self.id, area
            ));
        }
        if !is_convex_ccw(&self.polygon) {
            return Err(format!(
                "{}: prototype recipes require a convex CCW polygon",
                self.id
            ));
        }
        if self.street_dir.length_squared() < 1e-6 {
            return Err(format!("{}: street_dir is zero", self.id));
        }
        Ok(())
    }

    fn street_frame(&self) -> Result<StreetFace, String> {
        find_street_face(&self.polygon, self.street_dir, &self.id)
    }
}

#[derive(Clone, Copy, Debug)]
struct StreetFace {
    edge: usize,
    a: Vec2,
    b: Vec2,
    len: f32,
    outward: Vec2,
    tangent: Vec2,
}

// ---------------------------------------------------------------------------
// Output
// ---------------------------------------------------------------------------

/// One material batch (one draw) of prototype geometry.
#[derive(Clone)]
pub struct ProtoBatch {
    pub material: FacadeMaterial,
    pub mesh: CpuMesh,
}

/// Oriented box collision proxy, independent of cosmetic bevels.
#[derive(Clone, Copy, Debug)]
pub struct MassProxy {
    pub center: Vec3,
    pub half: Vec3,
    /// Rotation about +Y, mapping local +X onto the proxy's long axis.
    pub yaw_rad: f32,
}

/// A walking aisle the kit reserves and tests.
#[derive(Clone, Copy, Debug)]
pub struct Aisle {
    pub rect: Rect2,
    pub clear_height_m: f32,
}

/// A door / pass-through volume that stays free of geometry and proxies.
#[derive(Clone, Copy, Debug)]
pub struct DoorVoid {
    pub center: Vec3,
    pub half: Vec3,
    pub yaw_rad: f32,
}

/// Built prototype for one parcel and LOD.
#[derive(Clone)]
pub struct Mass {
    pub recipe: RecipeId,
    pub lod: ProtoLod,
    pub batches: Vec<ProtoBatch>,
    pub proxies: Vec<MassProxy>,
    pub aisles: Vec<Aisle>,
    pub door_voids: Vec<DoorVoid>,
    pub reserved: Vec<ReservedVoid>,
}

impl Mass {
    pub fn triangles(&self) -> usize {
        self.batches
            .iter()
            .map(|batch| batch.mesh.indices.len() / 3)
            .sum()
    }

    /// One submit per material batch.
    pub fn batch_count(&self) -> usize {
        self.batches.len()
    }

    pub fn bounds(&self) -> (Vec3, Vec3) {
        let mut min = Vec3::splat(f32::MAX);
        let mut max = Vec3::splat(f32::MIN);
        for batch in &self.batches {
            for vertex in &batch.mesh.verts {
                let p = Vec3::from(vertex.pos);
                min = min.min(p);
                max = max.max(p);
            }
        }
        if min.x > max.x {
            (Vec3::ZERO, Vec3::ZERO)
        } else {
            (min, max)
        }
    }
}

// ---------------------------------------------------------------------------
// Public recipes
// ---------------------------------------------------------------------------

/// Builds one recipe at one LOD. Parcel-local Y starts at grade; callers
/// translate to world space only when they emit.
pub fn build_recipe(parcel: &Parcel, kit: &MassingKit, lod: ProtoLod) -> Result<Mass, String> {
    parcel.validate()?;
    kit.validate()?;
    let mut out = ProtoBuilder::new();
    let parcel_street = parcel.street_frame()?;
    let footprint = rounded_footprint(parcel, kit, lod)?;
    let sharp_footprint = inset_convex(&parcel.polygon, kit.setback_m);
    let reserved = reserved_sidewalk(parcel, kit, &parcel_street)?;
    let street = find_street_face(&footprint, parcel.street_dir, &parcel.id)?;

    match kit.recipe {
        RecipeId::CrescentPodium => {
            build_crescent(parcel, kit, lod, &street, &footprint, &mut out)?
        }
        RecipeId::TerracedSlab => build_terraced(
            parcel,
            kit,
            lod,
            &street,
            &footprint,
            &sharp_footprint,
            &mut out,
        )?,
        RecipeId::PerforatedMegablock => {
            build_megablock(parcel, kit, lod, &street, &footprint, &mut out)?
        }
        RecipeId::RecessedServiceBase => {
            build_service_base(parcel, kit, lod, &street, &footprint, &mut out)?
        }
    }

    let aisles = vec![aisle_for(kit, &street)];
    let (mut batches, mut proxies, mut door_voids) = out.into_parts();
    // Recipes are authored from the local grade (y = 0); lift the prototype to
    // the parcel datum here so slope/terrace callers share one convention.
    if parcel.grade_y != 0.0 {
        for batch in &mut batches {
            for vertex in &mut batch.mesh.verts {
                vertex.pos[1] += parcel.grade_y;
            }
        }
        for proxy in &mut proxies {
            proxy.center.y += parcel.grade_y;
        }
        for void in &mut door_voids {
            void.center.y += parcel.grade_y;
        }
    }
    Ok(Mass {
        recipe: kit.recipe,
        lod,
        batches,
        proxies,
        aisles,
        door_voids,
        reserved: vec![reserved],
    })
}

fn build_crescent(
    parcel: &Parcel,
    kit: &MassingKit,
    lod: ProtoLod,
    street: &StreetFace,
    footprint: &[Vec2],
    out: &mut ProtoBuilder,
) -> Result<(), String> {
    let mode = lod.uv_mode(kit.shell);
    let doors = door_plans(parcel, kit, street)?;

    // Ground band: an arcade on the street face, solid walls elsewhere.
    out.recessed_ground_band(
        footprint,
        street,
        kit.recess_height_m,
        kit.recess_depth_m,
        &doors,
        lod,
        mode,
        kit,
    )?;
    // Above the arcade: a continuous band on every edge (the street edge is the
    // overhanging fascia over the recessed aisle).
    out.band_walls(
        footprint,
        None,
        kit.recess_height_m,
        kit.podium_height_m,
        mode,
        kit.shell,
    );
    out.prism_cap(footprint, kit.podium_height_m, true, mode, kit.shell);

    // Stacked, set-back hotel slab with its own roof parapet.
    let tower = inset_convex(footprint, kit.upper_setback_m);
    if tower.len() < 3 {
        return Err(format!("{}: tower inset consumed the podium", parcel.id));
    }
    let tower_top = kit.podium_height_m + kit.tower_height_m;
    out.band_walls(
        &tower,
        None,
        kit.podium_height_m,
        tower_top,
        mode,
        kit.upper,
    );
    out.prism_cap(&tower, tower_top, true, mode, kit.upper);
    out.parapet(&tower, tower_top, 1.1, 0.32, mode, kit.trim);

    // Proxies: wall strips at ground level, one box for the upper mass, one for
    // the tower.
    out.box_proxy(footprint, kit.recess_height_m, kit.podium_height_m);
    out.box_proxy(&tower, kit.podium_height_m, tower_top);
    Ok(())
}

fn build_terraced(
    parcel: &Parcel,
    kit: &MassingKit,
    lod: ProtoLod,
    street: &StreetFace,
    footprint: &[Vec2],
    sharp: &[Vec2],
    out: &mut ProtoBuilder,
) -> Result<(), String> {
    let mode = lod.uv_mode(kit.shell);
    let doors = door_plans(parcel, kit, street)?;

    out.recessed_ground_band(
        footprint,
        street,
        kit.recess_height_m,
        kit.recess_depth_m,
        &doors,
        lod,
        mode,
        kit,
    )?;

    // Three terraces, each set back further than the one below.
    let tiers = [
        (kit.podium_height_m, kit.shell),
        (kit.tower_height_m, kit.upper),
        (kit.tower_height_m * 0.8, kit.shell),
    ];
    let mut poly = footprint.to_vec();
    let base = kit.recess_height_m;
    out.band_walls(&poly, None, base, tiers[0].0, mode, tiers[0].1);
    out.prism_cap(&poly, tiers[0].0, true, mode, tiers[0].1);

    let mut top = tiers[0].0;
    for (index, (height, material)) in tiers.iter().skip(1).enumerate() {
        // Offset the sharp parcel footprint, then round it: offsetting the
        // rounded ring would invert its corner arcs once the step exceeds the
        // radius.
        let level = (index + 1) as f32;
        poly = round_convex_corners(
            &inset_convex(sharp, kit.terrace_step_m * level),
            kit.corner_radius_m,
            lod.steps(),
        );
        out.band_walls(&poly, None, top, top + height, mode, *material);
        out.prism_cap(&poly, top + height, true, mode, *material);
        out.parapet(&poly, top + height, 0.95, 0.26, mode, kit.trim);
        top += height;
    }

    out.box_proxy(footprint, base, tiers[0].0);
    let mut proxy_poly;
    let mut proxy_bottom = tiers[0].0;
    for (index, (height, _)) in tiers.iter().skip(1).enumerate() {
        let level = (index + 1) as f32;
        proxy_poly = round_convex_corners(
            &inset_convex(sharp, kit.terrace_step_m * level),
            kit.corner_radius_m,
            lod.steps(),
        );
        out.box_proxy(&proxy_poly, proxy_bottom, proxy_bottom + height);
        proxy_bottom += height;
    }
    Ok(())
}

fn build_megablock(
    parcel: &Parcel,
    kit: &MassingKit,
    lod: ProtoLod,
    street: &StreetFace,
    footprint: &[Vec2],
    out: &mut ProtoBuilder,
) -> Result<(), String> {
    let mode = lod.uv_mode(kit.shell);
    let doors = door_plans(parcel, kit, street)?;

    out.recessed_ground_band(
        footprint,
        street,
        kit.recess_height_m,
        kit.recess_depth_m,
        &doors,
        lod,
        mode,
        kit,
    )?;

    // The shaft's street face is set back behind a deep reveal; the perforated
    // panel grid stops at that plane instead of faking holes in a flat wall.
    let reveal = 0.45;
    if lod != ProtoLod::Far {
        out.band_walls(
            footprint,
            Some(street.edge),
            kit.recess_height_m,
            kit.podium_height_m,
            mode,
            kit.shell,
        );
        out.street_recessed_wall(
            street,
            kit.recess_height_m,
            kit.podium_height_m,
            reveal,
            mode,
            kit.upper,
        );
        out.panel_grid(street, kit, lod, reveal, mode);
        out.external_braces(street, kit, lod, mode);
    } else {
        out.band_walls(
            footprint,
            None,
            kit.recess_height_m,
            kit.podium_height_m,
            mode,
            kit.shell,
        );
    }
    out.prism_cap(footprint, kit.podium_height_m, true, mode, kit.shell);

    out.box_proxy(footprint, kit.recess_height_m, kit.podium_height_m);
    Ok(())
}

fn build_service_base(
    parcel: &Parcel,
    kit: &MassingKit,
    lod: ProtoLod,
    street: &StreetFace,
    footprint: &[Vec2],
    out: &mut ProtoBuilder,
) -> Result<(), String> {
    let mode = lod.uv_mode(kit.upper);
    let doors = door_plans(parcel, kit, street)?;

    out.recessed_ground_band(
        footprint,
        street,
        kit.recess_height_m,
        kit.recess_depth_m,
        &doors,
        lod,
        mode,
        kit,
    )?;
    // Support piers sit flush with the outer edge, so the aisle behind them
    // keeps its full clear width.
    out.support_piers(street, kit, mode);
    // The upper mass springs from the outer footprint, overhanging the base.
    out.band_walls(
        footprint,
        None,
        kit.recess_height_m,
        kit.podium_height_m,
        mode,
        kit.upper,
    );
    out.prism_cap(footprint, kit.podium_height_m, true, mode, kit.upper);

    if lod != ProtoLod::Far {
        out.service_details(street, kit, lod, mode);
    }

    out.box_proxy(footprint, kit.recess_height_m, kit.podium_height_m);
    Ok(())
}

// ---------------------------------------------------------------------------
// Skewed upper link (plan §4 `skew_link`)
// ---------------------------------------------------------------------------

/// One landing of a skewed span.
#[derive(Clone, Copy, Debug)]
pub struct LandingSocket {
    pub pos: Vec3,
    pub width_m: f32,
}

/// Two landings joined by an oriented deck; orientation follows the exit
/// positions, not world axes.
#[derive(Clone, Copy, Debug)]
pub struct SkewSpanSpec {
    pub from: LandingSocket,
    pub to: LandingSocket,
    pub deck_width_m: f32,
    /// Maximum walkable grade (rise / run).
    pub max_grade: f32,
    pub deck_thickness_m: f32,
    pub parapet_height_m: f32,
}

/// A resolved span.
#[derive(Clone)]
pub struct SpanMass {
    pub batches: Vec<ProtoBatch>,
    pub proxies: Vec<MassProxy>,
    pub grade: f32,
    pub run_m: f32,
    pub yaw_rad: f32,
}

/// Resolves the link only when the grade is walkable and the swept solid is
/// clear of every reserved void.
pub fn skew_span(
    spec: &SkewSpanSpec,
    blockers: &[ReservedVoid],
    lod: ProtoLod,
) -> Option<SpanMass> {
    let delta = spec.to.pos - spec.from.pos;
    let run = Vec2::new(delta.x, delta.z).length();
    if run < 1.0 {
        return None;
    }
    let width = spec
        .deck_width_m
        .min(spec.from.width_m)
        .min(spec.to.width_m);
    if width < MIN_AISLE_M {
        return None;
    }
    let grade = delta.y.abs() / run;
    if !grade.is_finite() || grade > spec.max_grade {
        return None;
    }
    let along = Vec2::new(delta.x, delta.z) / run;
    let across = Vec2::new(-along.y, along.x);
    let yaw = yaw_for_x(along);
    let half_len = run * 0.5 + 0.2;
    let centre = (spec.from.pos + spec.to.pos) * 0.5;
    let deck_top = centre.y;
    let vertical = spec.deck_thickness_m + delta.y.abs();
    let deck_bottom = deck_top - vertical;

    // Swept solid (conservative level box) must not touch a reserved void.
    let sweep = Rect2::from_min_max(
        Vec2::new(centre.x, centre.z) - along * half_len - across * (width * 0.5),
        Vec2::new(centre.x, centre.z) + along * half_len + across * (width * 0.5),
    );
    if blockers.iter().any(|void| {
        rects_overlap(sweep, Rect2::from_min_max(void.min, void.max))
            && deck_bottom < void.clear_height_m
    }) {
        return None;
    }

    let slab = FacadeMaterial::TerrazzoPodiumStone;
    let trim = FacadeMaterial::HkMosaicTileCream;
    let fascia = FacadeMaterial::CorrugatedRollShutter;
    let mode = lod.uv_mode(slab);
    let mut out = ProtoBuilder::new();
    let s_l = Vec3::new(
        spec.from.pos.x - across.x * width * 0.5,
        spec.from.pos.y,
        spec.from.pos.z - across.y * width * 0.5,
    );
    let s_r = Vec3::new(
        spec.from.pos.x + across.x * width * 0.5,
        spec.from.pos.y,
        spec.from.pos.z + across.y * width * 0.5,
    );
    let e_l = Vec3::new(
        spec.to.pos.x - across.x * width * 0.5,
        spec.to.pos.y,
        spec.to.pos.z - across.y * width * 0.5,
    );
    let e_r = Vec3::new(
        spec.to.pos.x + across.x * width * 0.5,
        spec.to.pos.y,
        spec.to.pos.z + across.y * width * 0.5,
    );
    let down = Vec3::new(0.0, -vertical, 0.0);
    out.sloped_slab(&[s_l, s_r, e_r, e_l], down, mode, slab, fascia);
    out.sloped_parapet([s_l, e_l], spec.parapet_height_m, mode, trim, -across);
    out.sloped_parapet([s_r, e_r], spec.parapet_height_m, mode, trim, across);

    let (batches, mut proxies, _) = out.into_parts();
    proxies.push(MassProxy {
        center: Vec3::new(centre.x, deck_top - vertical * 0.5, centre.z),
        half: Vec3::new(half_len, vertical * 0.5, width * 0.5),
        yaw_rad: yaw,
    });
    Some(SpanMass {
        batches,
        proxies,
        grade,
        run_m: run,
        yaw_rad: yaw,
    })
}

// ---------------------------------------------------------------------------
// Builder
// ---------------------------------------------------------------------------

struct ProtoBuilder {
    builders: Vec<MeshBuilder>,
    proxies: Vec<MassProxy>,
    door_voids: Vec<DoorVoid>,
}

impl ProtoBuilder {
    fn new() -> Self {
        Self {
            builders: (0..FacadeMaterial::ALL.len())
                .map(|_| MeshBuilder::default())
                .collect(),
            proxies: Vec::new(),
            door_voids: Vec::new(),
        }
    }

    fn mesh(&mut self, material: FacadeMaterial) -> &mut MeshBuilder {
        &mut self.builders[material.index()]
    }

    fn quad(
        &mut self,
        material: FacadeMaterial,
        mut p: [Vec3; 4],
        mut uv: [Vec2; 4],
        normal: Vec3,
    ) {
        let geometric = (p[1] - p[0]).cross(p[2] - p[0]);
        if geometric.dot(normal) < 0.0 {
            p.reverse();
            uv.reverse();
        }
        self.mesh(material).quad(p, uv, [normal; 4]);
    }

    fn tri(&mut self, material: FacadeMaterial, mut p: [Vec3; 3], mut uv: [Vec2; 3], normal: Vec3) {
        let geometric = (p[1] - p[0]).cross(p[2] - p[0]);
        if geometric.dot(normal) < 0.0 {
            p.reverse();
            uv.reverse();
        }
        self.mesh(material).tri(p, uv, normal);
    }

    /// Oriented box with arbitrary rotation (braces are not yaw-only).
    fn obb(&mut self, material: FacadeMaterial, center: Vec3, half: Vec3, rot: Quat, mode: UvMode) {
        let h = half.max(Vec3::splat(0.01));
        let xf = |local: Vec3| center + rot * local;
        let mut face = |p: [Vec3; 4], n: Vec3, base: [Vec2; 4], extent: Vec2| {
            let normal = rot * n;
            let uvs = base.map(|b| uv_point(mode, b, extent, material.metres_per_repeat_uv()));
            self.quad(material, p.map(xf), uvs, normal);
        };
        // +X / -X
        face(
            [
                Vec3::new(h.x, -h.y, -h.z),
                Vec3::new(h.x, -h.y, h.z),
                Vec3::new(h.x, h.y, h.z),
                Vec3::new(h.x, h.y, -h.z),
            ],
            Vec3::X,
            [
                Vec2::new(-h.z, -h.y),
                Vec2::new(h.z, -h.y),
                Vec2::new(h.z, h.y),
                Vec2::new(-h.z, h.y),
            ],
            Vec2::new(2.0 * h.z, 2.0 * h.y),
        );
        face(
            [
                Vec3::new(-h.x, -h.y, -h.z),
                Vec3::new(-h.x, -h.y, h.z),
                Vec3::new(-h.x, h.y, h.z),
                Vec3::new(-h.x, h.y, -h.z),
            ],
            Vec3::NEG_X,
            [
                Vec2::new(-h.z, -h.y),
                Vec2::new(h.z, -h.y),
                Vec2::new(h.z, h.y),
                Vec2::new(-h.z, h.y),
            ],
            Vec2::new(2.0 * h.z, 2.0 * h.y),
        );
        // +Y / -Y
        face(
            [
                Vec3::new(-h.x, h.y, -h.z),
                Vec3::new(h.x, h.y, -h.z),
                Vec3::new(h.x, h.y, h.z),
                Vec3::new(-h.x, h.y, h.z),
            ],
            Vec3::Y,
            [
                Vec2::new(-h.x, -h.z),
                Vec2::new(h.x, -h.z),
                Vec2::new(h.x, h.z),
                Vec2::new(-h.x, h.z),
            ],
            Vec2::new(2.0 * h.x, 2.0 * h.z),
        );
        face(
            [
                Vec3::new(-h.x, -h.y, -h.z),
                Vec3::new(h.x, -h.y, -h.z),
                Vec3::new(h.x, -h.y, h.z),
                Vec3::new(-h.x, -h.y, h.z),
            ],
            Vec3::NEG_Y,
            [
                Vec2::new(-h.x, -h.z),
                Vec2::new(h.x, -h.z),
                Vec2::new(h.x, h.z),
                Vec2::new(-h.x, h.z),
            ],
            Vec2::new(2.0 * h.x, 2.0 * h.z),
        );
        // +Z / -Z
        face(
            [
                Vec3::new(-h.x, -h.y, h.z),
                Vec3::new(h.x, -h.y, h.z),
                Vec3::new(h.x, h.y, h.z),
                Vec3::new(-h.x, h.y, h.z),
            ],
            Vec3::Z,
            [
                Vec2::new(-h.x, -h.y),
                Vec2::new(h.x, -h.y),
                Vec2::new(h.x, h.y),
                Vec2::new(-h.x, h.y),
            ],
            Vec2::new(2.0 * h.x, 2.0 * h.y),
        );
        face(
            [
                Vec3::new(-h.x, -h.y, -h.z),
                Vec3::new(h.x, -h.y, -h.z),
                Vec3::new(h.x, h.y, -h.z),
                Vec3::new(-h.x, h.y, -h.z),
            ],
            Vec3::NEG_Z,
            [
                Vec2::new(-h.x, -h.y),
                Vec2::new(h.x, -h.y),
                Vec2::new(h.x, h.y),
                Vec2::new(-h.x, h.y),
            ],
            Vec2::new(2.0 * h.x, 2.0 * h.y),
        );
    }

    /// Vertical shell walls for one convex ring. Side UVs use a cumulative
    /// perimeter station, so a curved corner shares one continuous band instead
    /// of restarting at every segment.
    fn band_walls(
        &mut self,
        poly: &[Vec2],
        skip: Option<usize>,
        y0: f32,
        y1: f32,
        mode: UvMode,
        material: FacadeMaterial,
    ) {
        let n = poly.len();
        let perimeter = perimeter(poly);
        let extent = Vec2::new(perimeter.max(0.01), (y1 - y0).max(0.01));
        let mid_y = (y0 + y1) * 0.5;
        let mut station = 0.0;
        for i in 0..n {
            let a = poly[i];
            let b = poly[(i + 1) % n];
            let len = (b - a).length();
            if len < 1e-4 || skip == Some(i) {
                station += len;
                continue;
            }
            let normal = edge_normal(a, b);
            let normal3 = Vec3::new(normal.x, 0.0, normal.y);
            let uv = [
                uv_point(
                    mode,
                    Vec2::new(station - perimeter * 0.5, y0 - mid_y),
                    extent,
                    material.metres_per_repeat_uv(),
                ),
                uv_point(
                    mode,
                    Vec2::new(station + len - perimeter * 0.5, y0 - mid_y),
                    extent,
                    material.metres_per_repeat_uv(),
                ),
                uv_point(
                    mode,
                    Vec2::new(station + len - perimeter * 0.5, y1 - mid_y),
                    extent,
                    material.metres_per_repeat_uv(),
                ),
                uv_point(
                    mode,
                    Vec2::new(station - perimeter * 0.5, y1 - mid_y),
                    extent,
                    material.metres_per_repeat_uv(),
                ),
            ];
            self.quad(
                material,
                [
                    Vec3::new(a.x, y0, a.y),
                    Vec3::new(b.x, y0, b.y),
                    Vec3::new(b.x, y1, b.y),
                    Vec3::new(a.x, y1, a.y),
                ],
                uv,
                normal3,
            );
            station += len;
        }
    }

    fn prism_cap(
        &mut self,
        poly: &[Vec2],
        y: f32,
        top: bool,
        mode: UvMode,
        material: FacadeMaterial,
    ) {
        let (min, max) = poly_bounds(poly);
        let centre = (min + max) * 0.5;
        let extent = (max - min).max(Vec2::splat(0.01));
        let normal = if top { Vec3::Y } else { Vec3::NEG_Y };
        for i in 1..poly.len().saturating_sub(1) {
            let pts = [poly[0], poly[i], poly[i + 1]];
            let uvs =
                pts.map(|p| uv_point(mode, p - centre, extent, material.metres_per_repeat_uv()));
            self.tri(material, pts.map(|p| Vec3::new(p.x, y, p.y)), uvs, normal);
        }
    }

    /// Thin roof-edge parapet around one ring (outer face, top, inner face).
    fn parapet(
        &mut self,
        poly: &[Vec2],
        y: f32,
        height: f32,
        thickness: f32,
        mode: UvMode,
        material: FacadeMaterial,
    ) {
        let n = poly.len();
        let perimeter_len = perimeter(poly);
        let extent = Vec2::new(perimeter_len.max(0.01), height.max(0.01));
        let mut station = 0.0;
        for i in 0..n {
            let a = poly[i];
            let b = poly[(i + 1) % n];
            let len = (b - a).length();
            if len < 1e-4 {
                continue;
            }
            let outward = edge_normal(a, b);
            let ia = a - outward * thickness;
            let ib = b - outward * thickness;
            let uv_band = |s0: f32, s1: f32, y0: f32, y1: f32| {
                [
                    uv_point(
                        mode,
                        Vec2::new(s0, y0),
                        extent,
                        material.metres_per_repeat_uv(),
                    ),
                    uv_point(
                        mode,
                        Vec2::new(s1, y0),
                        extent,
                        material.metres_per_repeat_uv(),
                    ),
                    uv_point(
                        mode,
                        Vec2::new(s1, y1),
                        extent,
                        material.metres_per_repeat_uv(),
                    ),
                    uv_point(
                        mode,
                        Vec2::new(s0, y1),
                        extent,
                        material.metres_per_repeat_uv(),
                    ),
                ]
            };
            let band = uv_band(station, station + len, 0.0, height);
            self.quad(
                material,
                [
                    Vec3::new(a.x, y, a.y),
                    Vec3::new(b.x, y, b.y),
                    Vec3::new(b.x, y + height, b.y),
                    Vec3::new(a.x, y + height, a.y),
                ],
                band,
                Vec3::new(outward.x, 0.0, outward.y),
            );
            self.quad(
                material,
                [
                    Vec3::new(ia.x, y, ia.y),
                    Vec3::new(ib.x, y, ib.y),
                    Vec3::new(ib.x, y + height, ib.y),
                    Vec3::new(ia.x, y + height, ia.y),
                ],
                band,
                Vec3::new(-outward.x, 0.0, -outward.y),
            );
            self.quad(
                material,
                [
                    Vec3::new(a.x, y + height, a.y),
                    Vec3::new(b.x, y + height, b.y),
                    Vec3::new(ib.x, y + height, ib.y),
                    Vec3::new(ia.x, y + height, ia.y),
                ],
                uv_band(station, station + len, 0.0, thickness),
                Vec3::Y,
            );
            station += len;
        }
    }

    /// Ground band with the street edge cut into a recessed arcade: floor,
    /// soffit, end jambs, punched back wall, door voids and wall-span proxies.
    fn recessed_ground_band(
        &mut self,
        poly: &[Vec2],
        street: &StreetFace,
        height: f32,
        depth: f32,
        doors: &[DoorPlan],
        lod: ProtoLod,
        mode: UvMode,
        kit: &MassingKit,
    ) -> Result<(), String> {
        let a = street.a;
        let b = street.b;
        let outward = street.outward;
        let normal = Vec3::new(outward.x, 0.0, outward.y);
        let ia = a - outward * depth;
        let ib = b - outward * depth;
        let t = street.tangent;

        // Ground-level walls on every non-street edge, and their proxies.
        self.band_walls(poly, Some(street.edge), 0.0, height, mode, kit.shell);
        self.edge_proxies(poly, Some(street.edge), 0.0, height, 0.5);

        if lod == ProtoLod::Far {
            // Silhouette only: one recessed plane closes the arcade without
            // doors, floor, soffit or jamb detail at far distance.
            let uv = wall_span_uvs(0.0, street.len, 0.0, height, street.len, mode, kit.shell);
            self.quad(
                kit.shell,
                [
                    Vec3::new(ia.x, 0.0, ia.y),
                    Vec3::new(ib.x, 0.0, ib.y),
                    Vec3::new(ib.x, height, ib.y),
                    Vec3::new(ia.x, height, ia.y),
                ],
                uv,
                normal,
            );
            return Ok(());
        }

        // Floor and soffit of the public aisle.
        let uv_floor = quad_uvs(a, b, ia, mode, kit.shell);
        self.quad(
            kit.floor,
            [
                Vec3::new(a.x, 0.02, a.y),
                Vec3::new(b.x, 0.02, b.y),
                Vec3::new(ib.x, 0.02, ib.y),
                Vec3::new(ia.x, 0.02, ia.y),
            ],
            uv_floor,
            Vec3::Y,
        );
        self.quad(
            kit.shell,
            [
                Vec3::new(a.x, height, a.y),
                Vec3::new(b.x, height, b.y),
                Vec3::new(ib.x, height, ib.y),
                Vec3::new(ia.x, height, ia.y),
            ],
            uv_floor,
            Vec3::NEG_Y,
        );

        // End jambs close the recess at both ends of the street face.
        let jamb_extent = Vec2::new(depth.max(0.01), height.max(0.01));
        let uv_jamb = [
            uv_point(
                mode,
                Vec2::new(0.0, 0.0),
                jamb_extent,
                kit.shell.metres_per_repeat_uv(),
            ),
            uv_point(
                mode,
                Vec2::new(depth, 0.0),
                jamb_extent,
                kit.shell.metres_per_repeat_uv(),
            ),
            uv_point(
                mode,
                Vec2::new(depth, height),
                jamb_extent,
                kit.shell.metres_per_repeat_uv(),
            ),
            uv_point(
                mode,
                Vec2::new(0.0, height),
                jamb_extent,
                kit.shell.metres_per_repeat_uv(),
            ),
        ];
        self.quad(
            kit.shell,
            [
                Vec3::new(a.x, 0.0, a.y),
                Vec3::new(ia.x, 0.0, ia.y),
                Vec3::new(ia.x, height, ia.y),
                Vec3::new(a.x, height, a.y),
            ],
            uv_jamb,
            Vec3::new(-t.x, 0.0, -t.y),
        );
        self.quad(
            kit.shell,
            [
                Vec3::new(b.x, 0.0, b.y),
                Vec3::new(ib.x, 0.0, ib.y),
                Vec3::new(ib.x, height, ib.y),
                Vec3::new(b.x, height, b.y),
            ],
            uv_jamb,
            Vec3::new(t.x, 0.0, t.y),
        );

        // Recessed back wall, split around door openings by their station.
        let mut cuts: Vec<(f32, f32, f32, f32, &DoorSocket)> = doors
            .iter()
            .map(|door| {
                let centre = door.center_s;
                (
                    (centre - door.socket.width_m * 0.5).clamp(0.25, street.len - 0.25),
                    (centre + door.socket.width_m * 0.5).clamp(0.25, street.len - 0.25),
                    door.socket.height_m,
                    centre,
                    &door.socket,
                )
            })
            .collect();
        cuts.sort_by(|a, b| a.4.along_m.total_cmp(&b.4.along_m));
        let mut cursor = 0.0_f32;
        for (left, right, door_height, centre_s, socket) in &cuts {
            self.back_wall_span(street, ia, cursor, *left, height, mode, kit, normal);
            // Lintel above the opening.
            let p0 = ia + t * *left;
            let p1 = ia + t * *right;
            let uv = wall_span_uvs(
                *left,
                *right,
                *door_height,
                height,
                street.len,
                mode,
                kit.shell,
            );
            self.quad(
                kit.shell,
                [
                    Vec3::new(p0.x, *door_height, p0.y),
                    Vec3::new(p1.x, *door_height, p1.y),
                    Vec3::new(p1.x, height, p1.y),
                    Vec3::new(p0.x, height, p0.y),
                ],
                uv,
                normal,
            );
            // A dark interior panel 1.3 m behind the opening; the pass-through
            // volume in front of it stays empty.
            let panel = ia + t * *centre_s - outward * 1.3;
            let uv_panel = [
                Vec2::new(-socket.width_m * 0.5, 0.0),
                Vec2::new(socket.width_m * 0.5, 0.0),
                Vec2::new(socket.width_m * 0.5, *door_height),
                Vec2::new(-socket.width_m * 0.5, *door_height),
            ]
            .map(|uv| {
                uv_point(
                    mode,
                    uv,
                    Vec2::new(socket.width_m, door_height.max(0.01)),
                    kit.opening.metres_per_repeat_uv(),
                )
            });
            self.quad(
                kit.opening,
                [
                    Vec3::new(
                        panel.x - t.x * socket.width_m * 0.5,
                        0.0,
                        panel.y - t.y * socket.width_m * 0.5,
                    ),
                    Vec3::new(
                        panel.x + t.x * socket.width_m * 0.5,
                        0.0,
                        panel.y + t.y * socket.width_m * 0.5,
                    ),
                    Vec3::new(
                        panel.x + t.x * socket.width_m * 0.5,
                        *door_height,
                        panel.y + t.y * socket.width_m * 0.5,
                    ),
                    Vec3::new(
                        panel.x - t.x * socket.width_m * 0.5,
                        *door_height,
                        panel.y - t.y * socket.width_m * 0.5,
                    ),
                ],
                uv_panel,
                normal,
            );
            self.door_voids.push(DoorVoid {
                center: Vec3::new(
                    ia.x + t.x * *centre_s - outward.x * 0.5,
                    door_height * 0.5,
                    ia.y + t.y * *centre_s - outward.y * 0.5,
                ),
                half: Vec3::new(socket.width_m * 0.5, door_height * 0.5, 0.5),
                yaw_rad: yaw_for_x(t),
            });
            cursor = *right;
        }
        self.back_wall_span(street, ia, cursor, street.len, height, mode, kit, normal);
        Ok(())
    }

    fn back_wall_span(
        &mut self,
        street: &StreetFace,
        ia: Vec2,
        s0: f32,
        s1: f32,
        height: f32,
        mode: UvMode,
        kit: &MassingKit,
        normal: Vec3,
    ) {
        if s1 - s0 < 1e-3 {
            return;
        }
        let p0 = ia + street.tangent * s0;
        let p1 = ia + street.tangent * s1;
        let uv = wall_span_uvs(s0, s1, 0.0, height, street.len, mode, kit.shell);
        self.quad(
            kit.shell,
            [
                Vec3::new(p0.x, 0.0, p0.y),
                Vec3::new(p1.x, 0.0, p1.y),
                Vec3::new(p1.x, height, p1.y),
                Vec3::new(p0.x, height, p0.y),
            ],
            uv,
            normal,
        );
        let mid = (p0 + p1) * 0.5 - street.outward * 0.28;
        self.proxies.push(MassProxy {
            center: Vec3::new(mid.x, height * 0.5, mid.y),
            half: Vec3::new(((s1 - s0) * 0.5 - 0.02).max(0.01), height * 0.5, 0.25),
            yaw_rad: yaw_for_x(street.tangent),
        });
    }

    /// The street face of the megablock shaft, set back behind the panel grid.
    fn street_recessed_wall(
        &mut self,
        street: &StreetFace,
        y0: f32,
        y1: f32,
        depth: f32,
        mode: UvMode,
        material: FacadeMaterial,
    ) {
        let a = street.a - street.outward * depth;
        let b = street.b - street.outward * depth;
        let uv = wall_span_uvs(0.0, street.len, y0, y1, street.len, mode, material);
        let normal = Vec3::new(street.outward.x, 0.0, street.outward.y);
        self.quad(
            material,
            [
                Vec3::new(a.x, y0, a.y),
                Vec3::new(b.x, y0, b.y),
                Vec3::new(b.x, y1, b.y),
                Vec3::new(a.x, y1, a.y),
            ],
            uv,
            normal,
        );
        // Close the reveal at both ends so the recess never reads as a void.
        for (p, n) in [
            (
                street.a,
                Vec3::new(-street.tangent.x, 0.0, -street.tangent.y),
            ),
            (street.b, Vec3::new(street.tangent.x, 0.0, street.tangent.y)),
        ] {
            let q = p - street.outward * depth;
            self.quad(
                material,
                [
                    Vec3::new(p.x, y0, p.y),
                    Vec3::new(q.x, y0, q.y),
                    Vec3::new(q.x, y1, q.y),
                    Vec3::new(p.x, y1, p.y),
                ],
                [
                    Vec2::new(0.0, 0.0),
                    Vec2::new(depth, 0.0),
                    Vec2::new(depth, 1.0),
                    Vec2::new(0.0, 1.0),
                ]
                .map(|uv| {
                    uv_point(
                        mode,
                        uv,
                        Vec2::new(depth, y1 - y0),
                        material.metres_per_repeat_uv(),
                    )
                }),
                n,
            );
        }
    }

    /// Spandrels and mullions framing the punched panel grid.
    fn panel_grid(
        &mut self,
        street: &StreetFace,
        kit: &MassingKit,
        lod: ProtoLod,
        reveal: f32,
        mode: UvMode,
    ) {
        let merge = match lod {
            ProtoLod::High => 1usize,
            ProtoLod::Baked => 2,
            ProtoLod::Far => return,
        };
        let module_w = kit.panel_m.x * merge as f32;
        let module_h = kit.panel_m.y * merge as f32;
        let y0 = kit.recess_height_m;
        let y1 = kit.podium_height_m - 1.2;
        if y1 <= y0 + module_h {
            return;
        }
        let cols = ((street.len - 1.0) / module_w).floor().max(1.0) as usize;
        let rows = ((y1 - y0) / module_h).floor().max(1.0) as usize;
        let used_w = cols as f32 * module_w;
        let inset = (street.len - used_w) * 0.5;
        let rot = Quat::from_rotation_y(yaw_for_x(street.tangent));
        // Horizontal spandrels, one at every module line.
        for row in 0..=rows {
            let y = (y0 + row as f32 * module_h).min(y1);
            let p =
                street.a + street.tangent * (street.len * 0.5) - street.outward * (reveal * 0.5);
            self.obb(
                kit.trim,
                Vec3::new(p.x, y, p.y),
                Vec3::new(used_w * 0.5, 0.18, reveal * 0.5),
                rot,
                mode,
            );
        }
        // Vertical mullions, one at every module line.
        for col in 0..=cols {
            let s = inset + col as f32 * module_w;
            let p = street.a + street.tangent * s - street.outward * (reveal * 0.5);
            let height = (y1 - y0).max(1.0);
            self.obb(
                kit.trim,
                Vec3::new(p.x, (y0 + y1) * 0.5, p.y),
                Vec3::new(0.14, height * 0.5, reveal * 0.5),
                rot,
                mode,
            );
        }
    }

    /// Exterior diagonal braces across the street elevation (teal reading).
    fn external_braces(
        &mut self,
        street: &StreetFace,
        kit: &MassingKit,
        lod: ProtoLod,
        mode: UvMode,
    ) {
        let count = match lod {
            ProtoLod::High => 4,
            ProtoLod::Baked => 2,
            ProtoLod::Far => 0,
        };
        if count == 0 {
            return;
        }
        let y0 = kit.recess_height_m + 1.0;
        let y1 = kit.podium_height_m * 0.72;
        let axis = Vec3::new(-street.outward.x, 0.0, -street.outward.y);
        let mut prev: Option<Vec2> = None;
        for i in 0..=count {
            let s = (i as f32) / count as f32 * street.len;
            let p = street.a + street.tangent * s + street.outward * 0.55;
            if let Some(q) = prev {
                let delta = Vec2::new(p.x - q.x, p.y - q.y);
                let run = delta.length();
                if run > 0.5 {
                    let centre = Vec3::new((p.x + q.x) * 0.5, (y0 + y1) * 0.5, (p.y + q.y) * 0.5);
                    let rise = y1 - y0;
                    let len = (run * run + rise * rise).sqrt();
                    let tilt = Quat::from_axis_angle(axis, (rise / run).atan());
                    let rot = Quat::from_rotation_y(yaw_for_x(delta / run)) * tilt;
                    self.obb(
                        kit.trim,
                        centre,
                        Vec3::new(len * 0.5, 0.24, 0.24),
                        rot,
                        mode,
                    );
                }
            }
            prev = Some(p);
        }
    }

    /// Face-flush supports for the recessed service base.
    fn support_piers(&mut self, street: &StreetFace, kit: &MassingKit, mode: UvMode) {
        let count = 4usize;
        for i in 1..count {
            let s = i as f32 / count as f32 * street.len;
            let p = street.a + street.tangent * s;
            let half = Vec3::new(0.225, kit.recess_height_m * 0.5, 0.225);
            let centre = Vec3::new(
                p.x - street.outward.x * 0.225,
                kit.recess_height_m * 0.5,
                p.y - street.outward.y * 0.225,
            );
            self.obb(
                kit.plinth,
                centre,
                half,
                Quat::from_rotation_y(yaw_for_x(street.tangent)),
                mode,
            );
            self.proxies.push(MassProxy {
                center: centre,
                half,
                yaw_rad: yaw_for_x(street.tangent),
            });
        }
    }

    /// Shutters and vent slabs in the recessed service bay.
    fn service_details(
        &mut self,
        street: &StreetFace,
        kit: &MassingKit,
        lod: ProtoLod,
        mode: UvMode,
    ) {
        let normal = Vec3::new(street.outward.x, 0.0, street.outward.y);
        let vents = if lod == ProtoLod::High { 3 } else { 2 };
        for i in 0..vents {
            let s = (i as f32 + 0.5) / vents as f32 * street.len;
            let p = street.a + street.tangent * s - street.outward * (kit.recess_depth_m - 0.08);
            let y = 5.1 + (i % 2) as f32 * 0.9;
            let uv = [
                Vec2::new(-0.9, -0.35),
                Vec2::new(0.9, -0.35),
                Vec2::new(0.9, 0.35),
                Vec2::new(-0.9, 0.35),
            ]
            .map(|uv| {
                uv_point(
                    mode,
                    uv,
                    Vec2::new(1.8, 0.7),
                    kit.opening.metres_per_repeat_uv(),
                )
            });
            self.quad(
                kit.opening,
                [
                    Vec3::new(
                        p.x - street.tangent.x * 0.9,
                        y - 0.35,
                        p.y - street.tangent.y * 0.9,
                    ),
                    Vec3::new(
                        p.x + street.tangent.x * 0.9,
                        y - 0.35,
                        p.y + street.tangent.y * 0.9,
                    ),
                    Vec3::new(
                        p.x + street.tangent.x * 0.9,
                        y + 0.35,
                        p.y + street.tangent.y * 0.9,
                    ),
                    Vec3::new(
                        p.x - street.tangent.x * 0.9,
                        y + 0.35,
                        p.y - street.tangent.y * 0.9,
                    ),
                ],
                uv,
                normal,
            );
        }
    }

    fn edge_proxies(
        &mut self,
        poly: &[Vec2],
        skip: Option<usize>,
        y0: f32,
        y1: f32,
        thickness: f32,
    ) {
        let n = poly.len();
        for i in 0..n {
            if skip == Some(i) {
                continue;
            }
            let a = poly[i];
            let b = poly[(i + 1) % n];
            let len = (b - a).length();
            if len < 1e-3 {
                continue;
            }
            let outward = edge_normal(a, b);
            let mid = (a + b) * 0.5 - outward * (thickness * 0.5 + 0.02);
            self.proxies.push(MassProxy {
                center: Vec3::new(mid.x, (y0 + y1) * 0.5, mid.y),
                half: Vec3::new(len * 0.5, (y1 - y0) * 0.5, thickness * 0.5),
                yaw_rad: yaw_for_x((b - a) / len),
            });
        }
    }

    fn box_proxy(&mut self, poly: &[Vec2], y0: f32, y1: f32) {
        let (min, max) = poly_bounds(poly);
        let centre = (min + max) * 0.5;
        self.proxies.push(MassProxy {
            center: Vec3::new(centre.x, (y0 + y1) * 0.5, centre.y),
            half: Vec3::new(
                (max.x - min.x) * 0.5,
                (y1 - y0) * 0.5,
                (max.y - min.y) * 0.5,
            ),
            yaw_rad: 0.0,
        });
    }

    fn sloped_slab(
        &mut self,
        top: &[Vec3; 4],
        down: Vec3,
        mode: UvMode,
        slab: FacadeMaterial,
        fascia: FacadeMaterial,
    ) {
        let bottom = top.map(|p| p + down);
        let repeat = slab.metres_per_repeat_uv();
        let uv = |p: Vec3| uv_point(mode, Vec2::new(p.x + p.z, p.y), Vec2::new(4.0, 4.0), repeat);
        self.quad(slab, *top, top.map(uv), Vec3::Y);
        self.quad(fascia, bottom, bottom.map(uv), Vec3::NEG_Y);
        for i in 0..4 {
            let j = (i + 1) % 4;
            let edge = top[i] - top[j];
            let side = Vec3::new(edge.z, 0.0, -edge.x).normalize_or_zero();
            self.quad(
                fascia,
                [top[i], top[j], bottom[j], bottom[i]],
                [uv(top[i]), uv(top[j]), uv(bottom[j]), uv(bottom[i])],
                side,
            );
        }
    }

    fn sloped_parapet(
        &mut self,
        edge: [Vec3; 2],
        height: f32,
        mode: UvMode,
        material: FacadeMaterial,
        outward: Vec2,
    ) {
        let normal = Vec3::new(outward.x, 0.0, outward.y);
        let up = Vec3::Y * height;
        let p = [edge[0], edge[1], edge[1] + up, edge[0] + up];
        let repeat = material.metres_per_repeat_uv();
        let uv = |p: Vec3| {
            uv_point(
                mode,
                Vec2::new(p.x + p.z, p.y),
                Vec2::new(4.0, height.max(0.01)),
                repeat,
            )
        };
        self.quad(material, p, p.map(uv), normal);
        let inner = p.map(|v| v - normal * 0.12);
        self.quad(material, inner, inner.map(uv), -normal);
        let cap = [p[0], p[2], inner[2], inner[0]];
        self.quad(material, cap, cap.map(uv), Vec3::Y);
    }

    fn into_parts(self) -> (Vec<ProtoBatch>, Vec<MassProxy>, Vec<DoorVoid>) {
        let batches = FacadeMaterial::ALL
            .into_iter()
            .zip(self.builders)
            .filter(|(_, builder)| !builder.is_empty())
            .map(|(material, builder)| ProtoBatch {
                material,
                mesh: builder.into_cpu(),
            })
            .collect::<Vec<_>>();
        (batches, self.proxies, self.door_voids)
    }
}

// ---------------------------------------------------------------------------
// Geometry helpers
// ---------------------------------------------------------------------------

fn signed_area(poly: &[Vec2]) -> f32 {
    let n = poly.len();
    let mut area = 0.0;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        area += a.x * b.y - b.x * a.y;
    }
    area * 0.5
}

fn is_convex_ccw(poly: &[Vec2]) -> bool {
    let n = poly.len();
    if n < 3 || signed_area(poly) <= 0.0 {
        return false;
    }
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let c = poly[(i + 2) % n];
        let cross = (b - a).perp_dot(c - b);
        if cross < -1e-5 {
            return false;
        }
    }
    true
}

pub(crate) fn edge_normal(a: Vec2, b: Vec2) -> Vec2 {
    let d = b - a;
    let len = d.length();
    if len < 1e-6 {
        Vec2::ZERO
    } else {
        Vec2::new(d.y, -d.x) / len
    }
}

fn find_street_face(poly: &[Vec2], dir: Vec2, id: &str) -> Result<StreetFace, String> {
    let n = poly.len();
    let dir = dir.normalize_or_zero();
    let mut best = 0usize;
    let mut best_dot = f32::MIN;
    for i in 0..n {
        let normal = edge_normal(poly[i], poly[(i + 1) % n]);
        let dot = normal.dot(dir);
        if dot > best_dot {
            best_dot = dot;
            best = i;
        }
    }
    if best_dot < 0.7 {
        return Err(format!(
            "{id}: no polygon edge faces street_dir (best dot {best_dot:.3})"
        ));
    }
    let a = poly[best];
    let b = poly[(best + 1) % n];
    let len = (b - a).length();
    if len < 2.0 {
        return Err(format!("{id}: street face is {len:.2} m wide"));
    }
    let tangent = (b - a) / len;
    Ok(StreetFace {
        edge: best,
        a,
        b,
        len,
        outward: edge_normal(a, b),
        tangent,
    })
}

fn perimeter(poly: &[Vec2]) -> f32 {
    let n = poly.len();
    (0..n).map(|i| (poly[(i + 1) % n] - poly[i]).length()).sum()
}

fn poly_bounds(poly: &[Vec2]) -> (Vec2, Vec2) {
    poly.iter().fold(
        (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN)),
        |(min, max), p| (min.min(*p), max.max(*p)),
    )
}

/// Offsets every edge inward by `distance` and re-intersects neighbours.
pub(crate) fn inset_convex(poly: &[Vec2], distance: f32) -> Vec<Vec2> {
    let n = poly.len();
    if n < 3 || distance <= 0.0 {
        return poly.to_vec();
    }
    let lines: Vec<(Vec2, Vec2)> = (0..n)
        .map(|i| {
            let a = poly[i];
            let b = poly[(i + 1) % n];
            let normal = edge_normal(a, b);
            (a - normal * distance, b - normal * distance)
        })
        .collect();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let (a1, b1) = lines[(i + n - 1) % n];
        let (a2, b2) = lines[i];
        let d1 = b1 - a1;
        let d2 = b2 - a2;
        let denom = d1.perp_dot(d2);
        if denom.abs() < 1e-6 {
            out.push((a1 + b1) * 0.5);
            continue;
        }
        let t = (a2 - a1).perp_dot(d2) / denom;
        out.push(a1 + d1 * t);
    }
    out
}

/// Rounds every convex corner with a shared segment count per LOD.
///
/// Shared with the shipped Chongqing massing (`geography_cq`) so the CBD and the
/// W3 prototypes round a footprint with exactly one solver.
pub(crate) fn round_convex_corners(poly: &[Vec2], radius: f32, segments: usize) -> Vec<Vec2> {
    let n = poly.len();
    if n < 3 || radius <= 0.01 {
        return poly.to_vec();
    }
    let mut out = Vec::new();
    for i in 0..n {
        let prev = poly[(i + n - 1) % n];
        let v = poly[i];
        let next = poly[(i + 1) % n];
        let e_prev = (v - prev).normalize_or_zero();
        let e_next = (next - v).normalize_or_zero();
        if e_prev == Vec2::ZERO || e_next == Vec2::ZERO {
            out.push(v);
            continue;
        }
        let turn = e_prev.perp_dot(e_next);
        if turn <= 1e-4 {
            out.push(v);
            continue;
        }
        let u = -e_prev;
        let cross = u.perp_dot(e_next);
        let dot = u.dot(e_next);
        let interior = cross.atan2(dot).abs();
        let half = interior * 0.5;
        let tan_half = half.tan();
        if tan_half < 1e-4 {
            out.push(v);
            continue;
        }
        let max_radius = 0.45 * (v - prev).length().min((next - v).length()) * tan_half;
        let r = radius.min(max_radius.max(0.05));
        let tangent_len = r / tan_half;
        let bisector = (e_next - e_prev).normalize_or_zero();
        if bisector == Vec2::ZERO {
            out.push(v);
            continue;
        }
        let centre = v + bisector * (r / half.sin().max(1e-3));
        let start = v - e_prev * tangent_len;
        let end = v + e_next * tangent_len;
        let a0 = (start - centre).y.atan2((start - centre).x);
        let a1 = (end - centre).y.atan2((end - centre).x);
        let mut delta = a1 - a0;
        while delta > PI {
            delta -= 2.0 * PI;
        }
        while delta < -PI {
            delta += 2.0 * PI;
        }
        for step in 0..=segments {
            let angle = a0 + delta * (step as f32 / segments.max(1) as f32);
            out.push(centre + Vec2::new(angle.cos(), angle.sin()) * r);
        }
    }
    out
}

fn rounded_footprint(
    parcel: &Parcel,
    kit: &MassingKit,
    lod: ProtoLod,
) -> Result<Vec<Vec2>, String> {
    let inset = inset_convex(&parcel.polygon, kit.setback_m);
    if inset.len() < 3 || signed_area(&inset) < 1.0 {
        return Err(format!(
            "{}: setback {:.2} m leaves no buildable footprint",
            parcel.id, kit.setback_m
        ));
    }
    Ok(round_convex_corners(
        &inset,
        kit.corner_radius_m,
        lod.steps(),
    ))
}

fn reserved_sidewalk(
    parcel: &Parcel,
    kit: &MassingKit,
    street: &StreetFace,
) -> Result<ReservedVoid, String> {
    // The reserved footway is the band between the street face and the built
    // wall, expressed in the street's own frame.  Axis-aligned street faces
    // (the W3/seam lots) collapse to the old X-only rectangle; a side street
    // face keeps the same band by taking the bounds of the four band corners
    // instead of refusing the parcel.
    let corners = [
        street.a,
        street.b,
        street.a - street.outward * kit.setback_m,
        street.b - street.outward * kit.setback_m,
    ];
    let (min, max) = corners.iter().fold(
        (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN)),
        |(min, max), point| (min.min(*point), max.max(*point)),
    );
    if !(max.x - min.x).is_finite() || !(max.y - min.y).is_finite() {
        return Err(format!("{}: non-finite reserved footway", parcel.id));
    }
    Ok(ReservedVoid {
        min,
        max,
        clear_height_m: 4.5,
        label: "public footway",
    })
}

#[derive(Clone, Debug)]
struct DoorPlan {
    socket: DoorSocket,
    /// Station along the street edge (0 = start).
    center_s: f32,
}

fn door_plans(
    parcel: &Parcel,
    kit: &MassingKit,
    street: &StreetFace,
) -> Result<Vec<DoorPlan>, String> {
    let mut out = Vec::with_capacity(parcel.doors.len());
    for door in &parcel.doors {
        if door.width_m < 1.0 || door.height_m < MIN_DOOR_HEIGHT_M {
            return Err(format!(
                "{}: door {} is {:.2}x{:.2} m, below the 1.0 x {MIN_DOOR_HEIGHT_M} m minimum",
                parcel.id, door.id, door.width_m, door.height_m
            ));
        }
        let center_s = street.len * 0.5 + door.along_m;
        if center_s - door.width_m * 0.5 < 0.3 || center_s + door.width_m * 0.5 > street.len - 0.3 {
            return Err(format!(
                "{}: door {} does not fit the {:.2} m street face",
                parcel.id, door.id, street.len
            ));
        }
        if door.height_m > kit.recess_height_m - 0.3 {
            return Err(format!(
                "{}: door {} is taller than the recess",
                parcel.id, door.id
            ));
        }
        out.push(DoorPlan {
            socket: door.clone(),
            center_s,
        });
    }
    out.sort_by(|a, b| a.center_s.total_cmp(&b.center_s));
    Ok(out)
}

fn aisle_for(kit: &MassingKit, street: &StreetFace) -> Aisle {
    let outward = street.outward;
    let a = street.a - outward * 0.45;
    let b = street.b - outward * 0.45;
    let c = street.a - outward * kit.recess_depth_m;
    let d = street.b - outward * kit.recess_depth_m;
    Aisle {
        rect: Rect2::from_min_max(
            Vec2::new(
                a.x.min(b.x).min(c.x).min(d.x) + 0.5,
                a.y.min(b.y).min(c.y).min(d.y),
            ),
            Vec2::new(
                a.x.max(b.x).max(c.x).max(d.x) - 0.5,
                a.y.max(b.y).max(c.y).max(d.y),
            ),
        ),
        clear_height_m: MIN_AISLE_M,
    }
}

fn yaw_for_x(dir: Vec2) -> f32 {
    (-dir.y).atan2(dir.x)
}

fn wall_span_uvs(
    s0: f32,
    s1: f32,
    y0: f32,
    y1: f32,
    face_len: f32,
    mode: UvMode,
    material: FacadeMaterial,
) -> [Vec2; 4] {
    let repeat = material.metres_per_repeat_uv();
    let extent = Vec2::new(face_len.max(0.01), (y1 - y0).max(0.01));
    let mid_y = (y0 + y1) * 0.5;
    [
        uv_point(
            mode,
            Vec2::new(s0 - face_len * 0.5, y0 - mid_y),
            extent,
            repeat,
        ),
        uv_point(
            mode,
            Vec2::new(s1 - face_len * 0.5, y0 - mid_y),
            extent,
            repeat,
        ),
        uv_point(
            mode,
            Vec2::new(s1 - face_len * 0.5, y1 - mid_y),
            extent,
            repeat,
        ),
        uv_point(
            mode,
            Vec2::new(s0 - face_len * 0.5, y1 - mid_y),
            extent,
            repeat,
        ),
    ]
}

fn quad_uvs(a: Vec2, b: Vec2, ia: Vec2, mode: UvMode, material: FacadeMaterial) -> [Vec2; 4] {
    let repeat = material.metres_per_repeat_uv();
    let width = (b - a).length().max(0.01);
    let depth = (ia - a).length().max(0.01);
    let extent = Vec2::new(width, depth);
    [
        uv_point(mode, Vec2::new(-width * 0.5, -depth * 0.5), extent, repeat),
        uv_point(mode, Vec2::new(width * 0.5, -depth * 0.5), extent, repeat),
        uv_point(mode, Vec2::new(width * 0.5, depth * 0.5), extent, repeat),
        uv_point(mode, Vec2::new(-width * 0.5, depth * 0.5), extent, repeat),
    ]
}

fn rects_overlap(a: Rect2, b: Rect2) -> bool {
    a.min.x < b.max.x && a.max.x > b.min.x && a.min.y < b.max.y && a.max.y > b.min.y
}

// ---------------------------------------------------------------------------
// Tests and isolated lavapipe captures
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;

    use engine_render::{
        AtmosphereSettings, CameraParams, CpuMesh, DrawCmd, FrameFx, FrameParams, GpuMesh,
        LocalLightGpu, PbrMaterial, QualityPreset, RenderContext, Renderer, Vertex, WeatherMode,
    };
    use glam::Mat4;

    use super::*;
    use crate::city_chunks::archetypes::outward_winding_errors;

    const CAPTURE_W: u32 = 960;
    const CAPTURE_H: u32 = 540;
    const FRAME_TIME: f32 = 13.5;

    fn parcel_for(recipe: RecipeId) -> Parcel {
        match recipe {
            RecipeId::CrescentPodium => Parcel {
                id: "proto/crescent".into(),
                polygon: vec![
                    Vec2::new(-12.0, -8.0),
                    Vec2::new(12.0, -8.0),
                    Vec2::new(9.0, 8.0),
                    Vec2::new(-9.0, 8.0),
                ],
                grade_y: 0.0,
                street_dir: Vec2::new(0.0, -1.0),
                doors: vec![
                    door("crescent/west", -4.0, 2.0, 2.9),
                    door("crescent/lobby", 0.0, 2.2, 2.9),
                    door("crescent/east", 4.0, 2.0, 2.9),
                ],
            },
            RecipeId::TerracedSlab => Parcel {
                id: "proto/terraced".into(),
                polygon: vec![
                    Vec2::new(-11.0, -8.0),
                    Vec2::new(11.0, -8.0),
                    Vec2::new(11.0, 8.0),
                    Vec2::new(-11.0, 8.0),
                ],
                grade_y: 0.0,
                street_dir: Vec2::new(0.0, -1.0),
                doors: vec![
                    door("terraced/west", -4.5, 2.0, 2.8),
                    door("terraced/east", 4.5, 2.0, 2.8),
                ],
            },
            RecipeId::PerforatedMegablock => Parcel {
                id: "proto/megablock".into(),
                polygon: vec![
                    Vec2::new(-13.0, -10.0),
                    Vec2::new(13.0, -10.0),
                    Vec2::new(13.0, 10.0),
                    Vec2::new(-13.0, 10.0),
                ],
                grade_y: 0.0,
                street_dir: Vec2::new(0.0, -1.0),
                doors: vec![
                    door("megablock/a", -6.6, 1.8, 2.6),
                    door("megablock/b", -2.2, 1.8, 2.6),
                    door("megablock/c", 2.2, 1.8, 2.6),
                    door("megablock/d", 6.6, 1.8, 2.6),
                ],
            },
            RecipeId::RecessedServiceBase => Parcel {
                id: "proto/service".into(),
                polygon: vec![
                    Vec2::new(-12.0, -9.0),
                    Vec2::new(12.0, -9.0),
                    Vec2::new(12.0, 9.0),
                    Vec2::new(-12.0, 9.0),
                ],
                grade_y: 0.0,
                street_dir: Vec2::new(0.0, -1.0),
                doors: vec![
                    door("service/loading", -6.0, 2.0, 2.6),
                    door("service/lobby", 6.0, 2.2, 3.0),
                ],
            },
        }
    }

    fn door(id: &str, along_m: f32, width_m: f32, height_m: f32) -> DoorSocket {
        DoorSocket {
            id: id.into(),
            along_m,
            width_m,
            height_m,
        }
    }

    fn build(recipe: RecipeId, lod: ProtoLod) -> Mass {
        let parcel = parcel_for(recipe);
        let kit = MassingKit::for_recipe(recipe);
        build_recipe(&parcel, &kit, lod).expect("prototype builds")
    }

    #[test]
    fn recipes_are_data_driven_and_reject_unsafe_kits() {
        for recipe in RecipeId::ALL {
            assert_eq!(RecipeId::parse(recipe.id()), Some(recipe));
            let kit = MassingKit::for_recipe(recipe);
            kit.validate().expect("default kit is valid");
            assert!(kit.recess_depth_m >= kit.min_aisle_m);
            assert!(kit.min_aisle_m >= MIN_AISLE_M);
        }
        assert_eq!(RecipeId::parse("w3_unknown"), None);

        let mut kit = MassingKit::for_recipe(RecipeId::CrescentPodium);
        kit.min_aisle_m = 1.2;
        assert!(kit.validate().is_err(), "a shrunken aisle must be rejected");

        let mut kit = MassingKit::for_recipe(RecipeId::CrescentPodium);
        kit.recess_depth_m = 1.0;
        assert!(
            kit.validate().is_err(),
            "a recess without its aisle must fail"
        );

        // Grade is an input, not a decoration: lifting the parcel lifts the
        // whole prototype and its proxies.
        let mut parcel = parcel_for(RecipeId::CrescentPodium);
        parcel.grade_y = 3.2;
        let lifted = build_recipe(
            &parcel,
            &MassingKit::for_recipe(RecipeId::CrescentPodium),
            ProtoLod::High,
        )
        .expect("lifted prototype builds");
        let (min, _) = lifted.bounds();
        assert!((min.y - 3.2).abs() < 1e-3, "grade was not applied: {min:?}");
        assert!(
            lifted
                .proxies
                .iter()
                .all(|proxy| proxy.center.y - proxy.half.y >= 3.2 - 1e-3)
        );
    }

    #[test]
    fn lods_keep_winding_normals_and_the_hlod_budget() {
        for recipe in RecipeId::ALL {
            let mut high_tris = 0usize;
            for lod in ProtoLod::ALL {
                let mass = build(recipe, lod);
                assert!(
                    mass.batch_count() <= 6,
                    "{} {lod:?}: too many draws",
                    recipe.id()
                );
                for batch in &mass.batches {
                    assert_eq!(
                        outward_winding_errors(&batch.mesh),
                        0,
                        "{} {lod:?}: inward triangle in {:?}",
                        recipe.id(),
                        batch.material
                    );
                    for vertex in &batch.mesh.verts {
                        let n = Vec3::from(vertex.normal);
                        let t = Vec3::new(vertex.tangent[0], vertex.tangent[1], vertex.tangent[2]);
                        assert!(n.is_finite() && (n.length() - 1.0).abs() < 1e-3);
                        assert!(t.is_finite() && (t.length() - 1.0).abs() < 1e-3);
                        assert!(n.dot(t).abs() < 2e-3);
                        assert!(vertex.tangent[3] == 1.0 || vertex.tangent[3] == -1.0);
                        assert!(vertex.pos.iter().all(|v| v.is_finite()));
                    }
                }
                let (min, max) = mass.bounds();
                assert!(
                    min.y >= -0.05,
                    "{} {lod:?}: geometry below grade",
                    recipe.id()
                );
                assert!(max.y <= 60.0, "{} {lod:?}: runaway height", recipe.id());

                let tris = mass.triangles();
                if lod == ProtoLod::High {
                    high_tris = tris;
                }
                if lod == ProtoLod::Far {
                    assert!(
                        tris <= HLOD_MAX_TRIS,
                        "{} far LOD {tris} tris exceeds the {HLOD_MAX_TRIS} budget",
                        recipe.id()
                    );
                    assert!(tris < high_tris, "{} far LOD is not cheaper", recipe.id());
                }
            }
        }
    }

    #[test]
    fn silhouettes_survive_lod_and_the_four_recipes_differ() {
        let masks: Vec<(RecipeId, Vec<bool>)> = RecipeId::ALL
            .into_iter()
            .map(|recipe| (recipe, silhouette(&build(recipe, ProtoLod::High))))
            .collect();

        for recipe in RecipeId::ALL {
            let high = silhouette(&build(recipe, ProtoLod::High));
            let baked = silhouette(&build(recipe, ProtoLod::Baked));
            let far = silhouette(&build(recipe, ProtoLod::Far));
            assert!(
                iou(&high, &baked) >= 0.90,
                "{} high/baked silhouette {:.3}",
                recipe.id(),
                iou(&high, &baked)
            );
            assert!(
                iou(&high, &far) >= 0.85,
                "{} high/far silhouette {:.3}",
                recipe.id(),
                iou(&high, &far)
            );
        }

        let mut compared = 0;
        let mut distinct = 0;
        for i in 0..masks.len() {
            for j in (i + 1)..masks.len() {
                let overlap = iou(&masks[i].1, &masks[j].1);
                compared += 1;
                if overlap < 0.92 {
                    distinct += 1;
                }
                println!(
                    "[w3-proto] silhouette {} vs {} = {:.3}",
                    masks[i].0.id(),
                    masks[j].0.id(),
                    overlap
                );
                assert!(
                    overlap < 0.97,
                    "{} and {} are the same silhouette",
                    masks[i].0.id(),
                    masks[j].0.id()
                );
            }
        }
        assert!(
            distinct >= 4,
            "only {distinct}/{compared} recipe pairs read as distinct silhouettes"
        );
    }

    #[test]
    fn arcade_doors_stay_open_piers_stay_solid_and_the_aisle_is_clear() {
        for recipe in RecipeId::ALL {
            let parcel = parcel_for(recipe);
            let kit = MassingKit::for_recipe(recipe);
            let mass = build(recipe, ProtoLod::High);
            let street = find_street_face(
                &rounded_footprint(&parcel, &kit, ProtoLod::High).unwrap(),
                parcel.street_dir,
                &parcel.id,
            )
            .unwrap();
            assert!(kit.recess_depth_m - 0.45 >= MIN_AISLE_M - 1e-3);

            // A ray from the street into the recessed opening must stay clear
            // for the first 0.6 m behind the back-wall plane.
            let recessed = street.a - street.outward * kit.recess_depth_m;
            for door in &parcel.doors {
                let centre = street.len * 0.5 + door.along_m;
                let p = recessed + street.tangent * centre;
                let origin = Vec3::new(
                    p.x + street.outward.x * 0.2,
                    1.2,
                    p.y + street.outward.y * 0.2,
                );
                let dir = Vec3::new(-street.outward.x, 0.0, -street.outward.y);
                assert!(
                    !ray_hits(&mass, origin, dir, 0.6),
                    "{}: door {} is blocked",
                    recipe.id(),
                    door.id
                );
            }
            // Between two doors the wall must stop the same ray.
            if parcel.doors.len() >= 2 {
                let mut sorted: Vec<f32> = parcel.doors.iter().map(|d| d.along_m).collect();
                sorted.sort_by(f32::total_cmp);
                let pier = (sorted[0] + sorted[1]) * 0.5;
                let p = recessed + street.tangent * (street.len * 0.5 + pier);
                let origin = Vec3::new(
                    p.x + street.outward.x * 0.2,
                    1.2,
                    p.y + street.outward.y * 0.2,
                );
                let dir = Vec3::new(-street.outward.x, 0.0, -street.outward.y);
                assert!(
                    ray_hits(&mass, origin, dir, 0.6),
                    "{}: pier between doors is open",
                    recipe.id()
                );
            }

            // Door volumes and the aisle stay free of proxies and geometry.
            for void in &mass.door_voids {
                for proxy in &mass.proxies {
                    assert!(
                        !boxes_overlap(
                            proxy.center,
                            proxy.half,
                            proxy.yaw_rad,
                            void.center,
                            void.half,
                            void.yaw_rad
                        ),
                        "{}: proxy {proxy:?} blocks door void {void:?}",
                        recipe.id()
                    );
                }
            }
            for aisle in &mass.aisles {
                assert!(aisle.rect.width() >= MIN_AISLE_M);
                assert!(aisle.rect.depth() >= MIN_AISLE_M);
                for proxy in &mass.proxies {
                    assert!(
                        !proxy_overlaps_rect(proxy, aisle.rect, 0.0, aisle.clear_height_m),
                        "{}: proxy {proxy:?} consumes the reserved aisle {:?}",
                        recipe.id(),
                        aisle.rect
                    );
                }
                for batch in &mass.batches {
                    for tri in batch.mesh.indices.chunks_exact(3) {
                        let p = [
                            Vec3::from(batch.mesh.verts[tri[0] as usize].pos),
                            Vec3::from(batch.mesh.verts[tri[1] as usize].pos),
                            Vec3::from(batch.mesh.verts[tri[2] as usize].pos),
                        ];
                        let inside = p.iter().all(|v| {
                            v.y > 0.05
                                && v.y < aisle.clear_height_m
                                && v.x > aisle.rect.min.x + 0.02
                                && v.x < aisle.rect.max.x - 0.02
                                && v.z > aisle.rect.min.y + 0.02
                                && v.z < aisle.rect.max.y - 0.02
                        });
                        assert!(
                            !inside,
                            "{}: geometry stands in the reserved aisle",
                            recipe.id()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn reserved_frontage_and_proxy_bases_stay_out_of_the_public_realm() {
        for recipe in RecipeId::ALL {
            let mass = build(recipe, ProtoLod::High);
            for reserved in &mass.reserved {
                let rect = Rect2::from_min_max(reserved.min, reserved.max);
                for proxy in &mass.proxies {
                    assert!(
                        !proxy_overlaps_rect(proxy, rect, 0.0, reserved.clear_height_m),
                        "{}: proxy {proxy:?} intrudes into {} {:?}",
                        recipe.id(),
                        reserved.label,
                        rect
                    );
                    assert!(
                        proxy.center.y - proxy.half.y >= -0.01,
                        "{}: proxy starts below grade",
                        recipe.id()
                    );
                    assert!(proxy.half.is_finite() && proxy.half.min_element() > 0.0);
                    assert!(proxy.yaw_rad.is_finite());
                }
                for batch in &mass.batches {
                    for tri in batch.mesh.indices.chunks_exact(3) {
                        let p = [
                            Vec3::from(batch.mesh.verts[tri[0] as usize].pos),
                            Vec3::from(batch.mesh.verts[tri[1] as usize].pos),
                            Vec3::from(batch.mesh.verts[tri[2] as usize].pos),
                        ];
                        if p.iter().all(|v| {
                            v.y < reserved.clear_height_m
                                && v.x > rect.min.x
                                && v.x < rect.max.x
                                && v.z > rect.min.y
                                && v.z < rect.max.y
                        }) {
                            panic!("{}: geometry intrudes into {}", recipe.id(), reserved.label);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn curved_rings_are_shared_across_lods_and_uvs_stay_finite() {
        let rect = vec![
            Vec2::new(-10.0, -8.0),
            Vec2::new(10.0, -8.0),
            Vec2::new(10.0, 8.0),
            Vec2::new(-10.0, 8.0),
        ];
        let mut previous_area = f32::MAX;
        for lod in ProtoLod::ALL {
            let ring = round_convex_corners(&rect, 2.0, lod.steps());
            assert_eq!(
                ring.len(),
                4 * (lod.steps() + 1),
                "{lod:?}: every corner shares the same segment count"
            );
            // The ring stays consistently wound and closes back on itself.
            let area = signed_area(&ring);
            assert!(area > 0.0);
            assert!(
                area <= previous_area,
                "{lod:?}: rounding may only remove ring area"
            );
            previous_area = area;
            for i in 0..ring.len() {
                let a = ring[i];
                let b = ring[(i + 1) % ring.len()];
                assert!((b - a).length() > 1e-4);
            }
            let inset = inset_convex(&rect, 2.5);
            assert!(signed_area(&inset) > 0.0);
        }

        // The same storey-module UV band is used on every batch and LOD, and
        // no curved segment produces a NaN or a collapsed station.
        for lod in ProtoLod::ALL {
            let mass = build(RecipeId::CrescentPodium, lod);
            for batch in &mass.batches {
                let mut min_u = f32::MAX;
                let mut max_u = f32::MIN;
                for vertex in &batch.mesh.verts {
                    let uv = Vec2::from(vertex.uv);
                    assert!(uv.is_finite());
                    min_u = min_u.min(uv.x);
                    max_u = max_u.max(uv.x);
                }
                assert!(max_u > min_u, "{lod:?}: collapsed UV band");
            }
        }
    }

    #[test]
    fn skew_span_rejects_steep_and_blocked_links() {
        let spec = |to_y: f32, to_x: f32, to_z: f32| SkewSpanSpec {
            from: LandingSocket {
                pos: Vec3::new(0.0, 7.0, 0.0),
                width_m: 4.0,
            },
            to: LandingSocket {
                pos: Vec3::new(to_x, to_y, to_z),
                width_m: 4.0,
            },
            deck_width_m: 3.6,
            max_grade: 0.125,
            deck_thickness_m: 0.9,
            parapet_height_m: 1.1,
        };
        let ok = skew_span(&spec(8.5, 14.0, 3.0), &[], ProtoLod::High).expect("walkable link");
        assert!((ok.grade - 1.5 / 14.318).abs() < 1e-3);
        assert_eq!(outward_winding_errors(&ok.batches[0].mesh), 0);
        assert!((ok.yaw_rad - (-3.0_f32).atan2(14.0)).abs() < 1e-4);
        assert_eq!(ok.proxies.len(), 1);

        assert!(
            skew_span(&spec(12.0, 8.0, 0.0), &[], ProtoLod::High).is_none(),
            "a 1:1.6 link must be rejected"
        );
        let blocker = [ReservedVoid {
            min: Vec2::new(5.0, -2.0),
            max: Vec2::new(9.0, 2.0),
            clear_height_m: 9.0,
            label: "test lane",
        }];
        assert!(
            skew_span(&spec(8.5, 14.0, 0.0), &blocker, ProtoLod::High).is_none(),
            "a blocked swept solid must be rejected"
        );
    }

    // ---------------------------------------------------------------- capture ----

    fn capture_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../captures/v026/w3-proto")
    }

    fn software_context() -> Option<(wgpu::Instance, RenderContext)> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: true,
            apply_limit_buckets: false,
        }))
        .ok()?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("w3_proto_device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            default_queue: wgpu::QueueDescriptor {
                label: Some("w3_proto_queue"),
            },
        }))
        .ok()?;
        let ctx = RenderContext::new_headless(
            device,
            queue,
            wgpu::TextureFormat::Rgba8Unorm,
            (CAPTURE_W, CAPTURE_H),
        );
        Some((instance, ctx))
    }

    fn frame_params() -> FrameParams {
        FrameParams {
            time: FRAME_TIME,
            dt: 1.0 / 60.0,
            flash_alpha: 0.0,
            damage_vignette: 0.0,
            indoor_factor: 0.0,
            bullet_time: 0.0,
            player_shadow: None,
            fx: FrameFx::default(),
        }
    }

    fn camera(pos: Vec3, target: Vec3, fov_deg: f32) -> CameraParams {
        let view = glam::camera::rh::view::look_at_mat4(pos, target, Vec3::Y);
        let proj = glam::camera::rh::proj::directx::perspective(
            fov_deg.to_radians(),
            CAPTURE_W as f32 / CAPTURE_H as f32,
            0.1,
            800.0,
        );
        CameraParams { pos, view, proj }
    }

    fn ground_mesh() -> CpuMesh {
        let (x0, x1, z0, z1) = (-170.0f32, 170.0f32, -50.0f32, 230.0f32);
        let vertex = |x: f32, z: f32, n: Vec3, uv: (f32, f32)| Vertex {
            pos: [x, 0.0, z],
            normal: n.to_array(),
            uv: [uv.0, uv.1],
            tangent: [1.0, 0.0, 0.0, 1.0],
        };
        CpuMesh {
            verts: vec![
                vertex(x0, z0, Vec3::Y, (0.0, 0.0)),
                vertex(x1, z0, Vec3::Y, ((x1 - x0) / 4.0, 0.0)),
                vertex(x1, z1, Vec3::Y, ((x1 - x0) / 4.0, (z1 - z0) / 4.0)),
                vertex(x0, z1, Vec3::Y, (0.0, (z1 - z0) / 4.0)),
            ],
            indices: vec![0, 3, 2, 0, 2, 1],
        }
    }

    struct Scene {
        draws: Vec<DrawCmd>,
        materials: HashMap<FacadeMaterial, usize>,
        meshes: Vec<usize>,
    }

    impl Scene {
        fn new(renderer: &mut Renderer) -> Self {
            let device = renderer.ctx.device.clone();
            let queue = renderer.ctx.queue.clone();
            let layout = renderer.mat_layout.clone();
            let mut materials = HashMap::new();
            for material in FacadeMaterial::ALL {
                let dir = crate::runtime_paths::asset_path(material.dir());
                let pbr = PbrMaterial::from_dir_or_solid(
                    &device,
                    &queue,
                    &layout,
                    Some(&dir),
                    material.fallback_rgb(),
                    material.roughness(),
                    material.metallic(),
                );
                materials.insert(material, renderer.add_material(pbr));
            }
            let ground = renderer.add_mesh(GpuMesh::from_cpu(&device, "w3_ground", &ground_mesh()));
            let mut scene = Self {
                draws: Vec::new(),
                materials,
                meshes: vec![ground],
            };
            scene.draws.push(DrawCmd {
                mesh_id: ground,
                material_id: scene.materials[&FacadeMaterial::WetHkAsphalt],
                model: Mat4::IDENTITY,
                tint: Vec3::ONE,
                snow_weight: 0.0,
                cast_shadow: true,
            });
            scene
        }

        fn add_mass(&mut self, renderer: &mut Renderer, mass: &Mass, position: Vec3) {
            let device = renderer.ctx.device.clone();
            for (index, batch) in mass.batches.iter().enumerate() {
                let label = format!("w3_{}_{index}", mass.recipe.id());
                let mesh = renderer.add_mesh(GpuMesh::from_cpu(&device, &label, &batch.mesh));
                self.meshes.push(mesh);
                self.draws.push(DrawCmd {
                    mesh_id: mesh,
                    material_id: self.materials[&batch.material],
                    model: Mat4::from_translation(position),
                    tint: Vec3::ONE,
                    snow_weight: 0.0,
                    cast_shadow: true,
                });
            }
        }
    }

    fn capture(
        renderer: &mut Renderer,
        scene: &Scene,
        lights: &[LocalLightGpu],
        cam: &CameraParams,
        name: &str,
    ) {
        let dir = capture_dir();
        std::fs::create_dir_all(&dir).expect("create capture dir");
        renderer.capture_frame_png(
            cam,
            &frame_params(),
            &[],
            lights,
            &scene.draws,
            &[],
            &dir.join(name),
        );
    }

    fn light(x: f32, z: f32) -> LocalLightGpu {
        LocalLightGpu {
            pos_radius: [x, 3.0, z, 7.0],
            color_int: [1.0, 0.72, 0.42, 5.5],
        }
    }

    #[test]
    fn w3_proto_lavapipe_captures_and_metrics() {
        let Some((_instance, ctx)) = software_context() else {
            eprintln!("skip w3_proto_lavapipe_captures: no software adapter");
            return;
        };
        let mut renderer = Renderer::new_with_quality(ctx, QualityPreset::Performance);
        renderer.set_exposure_lock(Some(0.6));
        renderer.weather.set_mode(WeatherMode::Clear);
        renderer.weather.time_of_day = FRAME_TIME;
        renderer.weather.particle_fraction = 0.0;
        renderer.set_atmosphere(AtmosphereSettings {
            band_edges_m: [150.0, 320.0, 700.0],
            max_mix: 0.18,
        });

        let mut scene = Scene::new(&mut renderer);
        let lineup = [
            (-54.0f32, RecipeId::CrescentPodium),
            (-18.0, RecipeId::TerracedSlab),
            (18.0, RecipeId::PerforatedMegablock),
            (54.0, RecipeId::RecessedServiceBase),
        ];
        let mut metrics = Vec::new();
        for (x, recipe) in lineup {
            let mass = build(recipe, ProtoLod::High);
            metrics.push(mass_metrics(&mass));
            scene.add_mass(&mut renderer, &mass, Vec3::new(x, 0.0, 0.0));
        }

        // Skewed link: two small podiums and the deck between their exits.
        let unit = GpuMesh::unit_box_cpu(glam::Vec2::ONE);
        let device = renderer.ctx.device.clone();
        let podium = renderer.add_mesh(GpuMesh::from_cpu(&device, "w3_skew_podium", &unit));
        scene.meshes.push(podium);
        for (x, height, z) in [(-9.5f32, 7.0f32, 60.0f32), (9.5, 8.2, 60.0)] {
            scene.draws.push(DrawCmd {
                mesh_id: podium,
                material_id: scene.materials[&FacadeMaterial::TerrazzoPodiumStone],
                model: Mat4::from_scale_rotation_translation(
                    Vec3::new(6.0, height, 4.0),
                    glam::Quat::IDENTITY,
                    Vec3::new(x, height * 0.5, z),
                ),
                tint: Vec3::ONE,
                snow_weight: 0.0,
                cast_shadow: true,
            });
        }
        let spec = SkewSpanSpec {
            from: LandingSocket {
                pos: Vec3::new(-6.5, 7.0, 60.0),
                width_m: 4.0,
            },
            to: LandingSocket {
                pos: Vec3::new(6.5, 8.2, 60.0),
                width_m: 4.0,
            },
            deck_width_m: 3.6,
            max_grade: 0.125,
            deck_thickness_m: 0.9,
            parapet_height_m: 1.1,
        };
        let span = skew_span(&spec, &[], ProtoLod::High).expect("valid skew link");
        metrics.push(serde_json::json!({
            "recipe": "w3_skew_link",
            "lod": "High",
            "grade": span.grade,
            "run_m": span.run_m,
            "yaw_rad": span.yaw_rad,
            "batches": span.batches.len(),
            "proxies": span.proxies.len(),
            "triangles": span.batches.iter().map(|b| b.mesh.indices.len() / 3).sum::<usize>(),
        }));
        for (index, batch) in span.batches.iter().enumerate() {
            let mesh = renderer.add_mesh(GpuMesh::from_cpu(
                &device,
                &format!("w3_span_{index}"),
                &batch.mesh,
            ));
            scene.meshes.push(mesh);
            scene.draws.push(DrawCmd {
                mesh_id: mesh,
                material_id: scene.materials[&batch.material],
                model: Mat4::IDENTITY,
                tint: Vec3::ONE,
                snow_weight: 0.0,
                cast_shadow: true,
            });
        }

        // LOD ladder: the same megablock at High / Baked / Far.
        let ladder = [
            (118.0f32, ProtoLod::High),
            (140.0, ProtoLod::Baked),
            (162.0, ProtoLod::Far),
        ];
        for (x, lod) in ladder {
            let mass = build(RecipeId::PerforatedMegablock, lod);
            scene.add_mass(&mut renderer, &mass, Vec3::new(x, 0.0, 200.0));
        }

        let lights = [
            light(-54.0, -5.0),
            light(-18.0, -5.0),
            light(18.0, -5.0),
            light(54.0, -5.0),
        ];
        let warmup = capture_dir().join("_warmup.png");
        for _ in 0..6 {
            capture(
                &mut renderer,
                &scene,
                &lights,
                &camera(Vec3::new(0.0, 18.0, -80.0), Vec3::new(0.0, 14.0, 0.0), 50.0),
                "_warmup.png",
            );
        }
        let _ = std::fs::remove_file(warmup);

        let shots = [
            (
                "lineup_elevation.png",
                camera(
                    Vec3::new(0.0, 22.0, -185.0),
                    Vec3::new(0.0, 20.0, 0.0),
                    24.0,
                ),
                "[0,22,-185] -> [0,20,0], vertical FOV 24 deg, t=13.5",
            ),
            (
                "lineup_eye.png",
                camera(
                    Vec3::new(-36.0, 1.72, -28.0),
                    Vec3::new(-18.0, 7.0, -4.0),
                    58.0,
                ),
                "[-36,1.72,-28] -> [-18,7,-4], vertical FOV 58 deg, t=13.5",
            ),
            (
                "crescent_arcade.png",
                camera(
                    Vec3::new(-46.0, 1.65, -30.0),
                    Vec3::new(-56.0, 3.4, -6.0),
                    52.0,
                ),
                "[-46,1.65,-30] -> [-56,3.4,-6], vertical FOV 52 deg, t=13.5",
            ),
            (
                "service_base.png",
                camera(
                    Vec3::new(46.0, 1.65, -30.0),
                    Vec3::new(56.0, 3.6, -7.0),
                    52.0,
                ),
                "[46,1.65,-30] -> [56,3.6,-7], vertical FOV 52 deg, t=13.5",
            ),
            (
                "skew_link.png",
                camera(Vec3::new(0.0, 6.8, 36.0), Vec3::new(0.0, 8.0, 60.0), 46.0),
                "[0,6.8,36] -> [0,8,60], vertical FOV 46 deg, t=13.5",
            ),
            (
                "lod_ladder.png",
                camera(
                    Vec3::new(140.0, 20.0, 40.0),
                    Vec3::new(140.0, 20.0, 200.0),
                    22.0,
                ),
                "[140,20,40] -> [140,20,200], vertical FOV 22 deg, t=13.5",
            ),
        ];
        let mut capture_metrics = Vec::new();
        for (name, cam, pose) in shots {
            capture(&mut renderer, &scene, &lights, &cam, name);
            capture_metrics.push(serde_json::json!({ "file": name, "pose": pose }));
        }

        let report = serde_json::json!({
            "source": "crates/GTCSA/src/city_chunks/massing_proto.rs",
            "status": "Wave 1 prototypes only; not registered in build_hk_city_map",
            "reference_status": "target_look/ supplied at 4455a2ef (city_plan.png + targetlook1-4.tiff, byte-exact); used for proportions and section reading only, never traced or sampled",
            "hdr_path": "unchanged (Renderer HDR/PBR capture path, no new shader)",
            "atlas_inputs": "unchanged: the existing twelve CC0 facade packs; no new bitmap",
            "renderer": "lavapipe software Vulkan, 960x540, QualityPreset::Performance, exposure lock 0.6",
            "time_of_day": FRAME_TIME,
            "runtime_draw_budget_impact": {
                "world_draws_delta": 0,
                "reason": "prototype module is not referenced by chunk emission or main.rs",
                "prototype_high_batches_per_parcel_max": 5,
                "high_submission_budget": 64,
                "far_tri_budget_per_chunk": HLOD_MAX_TRIS
            },
            "masses": metrics,
            "captures": capture_metrics,
            "reference_log": [
                {
                    "file": "target_look/targetlook2.tiff",
                    "visible_fact": "A crossing reads through a dark arcade soffit, a mid-height span and a guideway above.",
                    "inference": "Spans must be thin relative to their clearance and read as separate decks.",
                    "design_test": "0.9 m deck, 1:8 grade rejection and blocked-volume rejection in skew_span."
                },
                {
                    "file": "target_look/targetlook3.tiff",
                    "visible_fact": "Ochre perforated panels sit over a darker base with teal diagonal bracing.",
                    "inference": "Perforation is a deep reveal grid, not a flat texture.",
                    "design_test": "0.45 m recessed street wall plus spandrel/mullion grid; far LOD keeps the silhouette."
                },
                {
                    "file": "target_look/targetlook4.tiff",
                    "visible_fact": "One building carries two street levels with retaining walls and a round crown above.",
                    "inference": "A service base and an upper public frontage can share one footprint.",
                    "design_test": "Recessed service base with a 3.2 m undercroft and face-flush piers."
                },
                {
                    "file": "target_look/targetlook1.tiff",
                    "visible_fact": "Lantern and cable layers hang above a market aisle roughly three metres wide.",
                    "inference": "Overhead detail must not consume the walking aisle.",
                    "design_test": "MIN_AISLE_M 2.4 tested against proxies and triangles at every recipe."
                },
                {
                    "file": "target_look/city_plan.png",
                    "visible_fact": "Trunk routes bend around irregular blocks and form wedges at junctions.",
                    "inference": "A rounded wedge podium is a legitimate junction massing, not a rectangle plus paint.",
                    "design_test": "Crescent footprint is a trapezoid rounded per LOD step count."
                }
            ],
            "remaining_blocked": [
                "Same-pose v0.2.5 baseline comparison: baseline poses exist in captures/v025-w3-city/REPORT.md, but the rebuilt street and final W3 kit do not exist in this prototype branch.",
                "Greybox sign-off (two differing frontages + identifiable landmark) needs W4 integration of the prototype recipes.",
                "Sign-on/sign-off A/B: Wave 1 prototypes carry no tenancy boards; v0.2.5 sign ownership is untouched.",
                "Real-GPU comparison: these captures are lavapipe evidence for shape and scale only."
            ]
        });
        let dir = capture_dir();
        std::fs::create_dir_all(&dir).expect("create capture dir");
        std::fs::write(
            dir.join("metrics.json"),
            serde_json::to_string_pretty(&report).expect("serialize metrics"),
        )
        .expect("write metrics");
        println!("[w3-proto] captures + metrics written to {}", dir.display());
    }

    fn mass_metrics(mass: &Mass) -> serde_json::Value {
        let (min, max) = mass.bounds();
        serde_json::json!({
            "recipe": mass.recipe.id(),
            "lod": format!("{:?}", mass.lod),
            "batches": mass.batch_count(),
            "triangles": mass.triangles(),
            "proxies": mass.proxies.len(),
            "door_voids": mass.door_voids.len(),
            "bounds_min": [min.x, min.y, min.z],
            "bounds_max": [max.x, max.y, max.z],
        })
    }

    // ---------------------------------------------------------------- geometry checks ----

    fn ray_hits(mass: &Mass, origin: Vec3, dir: Vec3, max_t: f32) -> bool {
        for batch in &mass.batches {
            for tri in batch.mesh.indices.chunks_exact(3) {
                let p = [
                    Vec3::from(batch.mesh.verts[tri[0] as usize].pos),
                    Vec3::from(batch.mesh.verts[tri[1] as usize].pos),
                    Vec3::from(batch.mesh.verts[tri[2] as usize].pos),
                ];
                if ray_triangle(origin, dir, p[0], p[1], p[2])
                    .is_some_and(|t| t > 0.01 && t < max_t)
                {
                    return true;
                }
            }
        }
        false
    }

    fn ray_triangle(origin: Vec3, dir: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
        let e1 = b - a;
        let e2 = c - a;
        let p = dir.cross(e2);
        let det = e1.dot(p);
        if det.abs() < 1e-8 {
            return None;
        }
        let inv = 1.0 / det;
        let t_vec = origin - a;
        let u = t_vec.dot(p) * inv;
        if !(0.0..=1.0).contains(&u) {
            return None;
        }
        let q = t_vec.cross(e1);
        let v = dir.dot(q) * inv;
        if v < 0.0 || u + v > 1.0 {
            return None;
        }
        Some(e2.dot(q) * inv)
    }

    fn obb_corners(center: Vec3, half: Vec3, yaw: f32) -> [Vec2; 4] {
        let rot = Quat::from_rotation_y(yaw);
        let x = rot * Vec3::X * half.x;
        let z = rot * Vec3::Z * half.z;
        let c = Vec2::new(center.x, center.z);
        let x = Vec2::new(x.x, x.z);
        let z = Vec2::new(z.x, z.z);
        [c - x - z, c + x - z, c + x + z, c - x + z]
    }

    fn boxes_overlap(ac: Vec3, ah: Vec3, ayaw: f32, bc: Vec3, bh: Vec3, byaw: f32) -> bool {
        if (ac.y - ah.y) >= (bc.y + bh.y) || (bc.y - bh.y) >= (ac.y + ah.y) {
            return false;
        }
        let a = obb_corners(ac, ah, ayaw);
        let b = obb_corners(bc, bh, byaw);
        convex_overlap(&a, &b)
    }

    fn convex_overlap(a: &[Vec2; 4], b: &[Vec2; 4]) -> bool {
        for poly in [a, b] {
            for i in 0..4 {
                let edge = poly[(i + 1) % 4] - poly[i];
                let axis = Vec2::new(-edge.y, edge.x).normalize_or_zero();
                if axis == Vec2::ZERO {
                    continue;
                }
                let (a_min, a_max) = project(a, axis);
                let (b_min, b_max) = project(b, axis);
                if a_max <= b_min || b_max <= a_min {
                    return false;
                }
            }
        }
        true
    }

    fn project(poly: &[Vec2; 4], axis: Vec2) -> (f32, f32) {
        poly.iter().fold((f32::MAX, f32::MIN), |(min, max), p| {
            let v = p.dot(axis);
            (min.min(v), max.max(v))
        })
    }

    fn proxy_overlaps_rect(proxy: &MassProxy, rect: Rect2, y0: f32, y1: f32) -> bool {
        if proxy.center.y + proxy.half.y <= y0 || proxy.center.y - proxy.half.y >= y1 {
            return false;
        }
        let centre = Vec3::new(rect.centre().x, (y0 + y1) * 0.5, rect.centre().y);
        let half = Vec3::new(rect.width() * 0.5, (y1 - y0) * 0.5, rect.depth() * 0.5);
        boxes_overlap(proxy.center, proxy.half, proxy.yaw_rad, centre, half, 0.0)
    }

    /// Front-elevation raster over a fixed window (x metres, y metres).
    fn silhouette(mass: &Mass) -> Vec<bool> {
        const X0: f32 = -16.0;
        const X1: f32 = 16.0;
        const Y0: f32 = 0.0;
        const Y1: f32 = 50.0;
        const COLS: usize = 128;
        const ROWS: usize = 100;
        let mut mask = vec![false; COLS * ROWS];
        for batch in &mass.batches {
            for tri in batch.mesh.indices.chunks_exact(3) {
                let p = [
                    Vec3::from(batch.mesh.verts[tri[0] as usize].pos),
                    Vec3::from(batch.mesh.verts[tri[1] as usize].pos),
                    Vec3::from(batch.mesh.verts[tri[2] as usize].pos),
                ];
                let xs = p.map(|v| v.x);
                let ys = p.map(|v| v.y);
                let min_x = xs.iter().copied().fold(f32::MAX, f32::min);
                let max_x = xs.iter().copied().fold(f32::MIN, f32::max);
                let min_y = ys.iter().copied().fold(f32::MAX, f32::min);
                let max_y = ys.iter().copied().fold(f32::MIN, f32::max);
                if max_x < X0 || min_x > X1 || max_y < Y0 || min_y > Y1 {
                    continue;
                }
                let c0 =
                    (((min_x - X0) / (X1 - X0) * COLS as f32).floor() as isize).max(0) as usize;
                let c1 = (((max_x - X0) / (X1 - X0) * COLS as f32).ceil() as isize)
                    .min(COLS as isize - 1)
                    .max(0) as usize;
                let r0 =
                    (((min_y - Y0) / (Y1 - Y0) * ROWS as f32).floor() as isize).max(0) as usize;
                let r1 = (((max_y - Y0) / (Y1 - Y0) * ROWS as f32).ceil() as isize)
                    .min(ROWS as isize - 1)
                    .max(0) as usize;
                for row in r0..=r1 {
                    for col in c0..=c1 {
                        let px = X0 + (col as f32 + 0.5) / COLS as f32 * (X1 - X0);
                        let py = Y0 + (row as f32 + 0.5) / ROWS as f32 * (Y1 - Y0);
                        if point_in_triangle_2d(
                            Vec2::new(px, py),
                            Vec2::new(p[0].x, p[0].y),
                            Vec2::new(p[1].x, p[1].y),
                            Vec2::new(p[2].x, p[2].y),
                        ) {
                            mask[row * COLS + col] = true;
                        }
                    }
                }
            }
        }
        mask
    }

    fn point_in_triangle_2d(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
        let d1 = (p - a).perp_dot(b - a);
        let d2 = (p - b).perp_dot(c - b);
        let d3 = (p - c).perp_dot(a - c);
        let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
        let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
        !(has_neg && has_pos)
    }

    fn iou(a: &[bool], b: &[bool]) -> f32 {
        let mut inter = 0usize;
        let mut union = 0usize;
        for (x, y) in a.iter().zip(b) {
            if *x || *y {
                union += 1;
            }
            if *x && *y {
                inter += 1;
            }
        }
        if union == 0 {
            1.0
        } else {
            inter as f32 / union as f32
        }
    }
}

/// v0.2.7 W0 ticket B: test-only frontage/support/door contract prototype.
///
/// `include!` keeps the prototype in its own file without touching the shared
/// `city_chunks/mod.rs` registration, and the enclosing `#[cfg(test)]` keeps it
/// out of every release build.
#[cfg(test)]
mod architecture_contract {
    include!("architecture_contract.rs");
}
