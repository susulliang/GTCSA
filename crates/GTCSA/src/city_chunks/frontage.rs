//! H2 — the 40 m street frontage kit (workstream H, v0.2.4).
//!
//! One metre-scale kit that both the authored hero street and the procedural
//! expansion build from, so a shop bay means the same thing on either side of a
//! chunk seam.  The kit emits *openings*, not decorated walls:
//!
//! * three tenancies — recessed open shop, half-shutter, closed shutter — with
//!   jambs, a visible threshold and a 1–3 m opaque interior box behind the glass;
//! * one upper-storey bay with a recessed window, sill and AC ledge;
//! * a corner return, pier/soffit band, canopy with a drip edge, a sign bracket
//!   and an AC compressor on its bracket with a downpipe to a drain stain;
//! * two-strand cable runs between owned anchors (LOD0 only).
//!
//! Signage is a separate ledger ([`SignPlan`]): one owner per sign socket, one
//! tenant and one artwork per bay, assigned in street order so neighbouring bays
//! never repeat the same board.  A face whose kit owns its signs
//! ([`SignOwner::FrontageKit`]) suppresses the archetype's redundant boards; the
//! archetype keeps its fins and its signs on the other elevations.
//!
//! Output is CPU geometry grouped by the existing [`FacadeMaterial`] families plus
//! a sparse socket list.  Nothing here loads a GLB: a parcel gets kilometres of
//! kit geometry, not a repeated street scene.
//!
//! Street-frame contract: [`StreetFrame`] is the fixture workstream D publishes.
//! Until D lands it, [`hero_street_frame`] supplies the current Des Voeux
//! tram/market corridor from the committed metamap lane positions, and
//! [`procedural_frontage`] derives the same frame from a [`LotSpec`] face.  Both
//! adapters feed [`build_frontage`], so a change to the kit reaches both.

#![allow(dead_code)] // H surface consumed by D/G integration once the frame lands

use std::collections::BTreeSet;

use engine_render::mesh::CpuMesh;
use glam::{Mat3, Quat, Vec3};

use crate::city_chunks::archetypes::{
    ChunkBatch, FacadeMaterial, LotSpec, MeshBuilder, UvMode, push_box,
};

// ---------------------------------------------------------------------------
// Metric contract
// ---------------------------------------------------------------------------

/// Narrowest allowed tenancy bay.  A 2.8 m bay still fits a 1.05 m door plus
/// 0.9 m of glazing without breaking the pier line.
pub const BAY_MIN_M: f32 = 2.8;
/// Widest allowed tenancy bay: beyond this a tong lau frontage reads as a mall.
pub const BAY_MAX_M: f32 = 4.5;
/// Human door width, inside the 0.9–1.2 m band the plan asks for.
pub const DOOR_WIDTH_M: f32 = 1.05;
/// Door head height measured from the footpath, not the raised shop floor.
pub const DOOR_HEIGHT_M: f32 = 2.1;
/// Visible threshold step; also the reason a player reads "inside" vs "outside".
pub const THRESHOLD_STEP_M: f32 = 0.12;
/// Depth of the shop opening behind the front plane.
pub const REVEAL_DEPTH_M: f32 = 0.32;
/// Interior box depth band behind the opening.
pub const INTERIOR_DEPTH_MIN_M: f32 = 1.0;
pub const INTERIOR_DEPTH_MAX_M: f32 = 3.0;
/// Shop band, soffit band and the storey line above them.
pub const SHOP_OPENING_TOP_M: f32 = 2.55;
pub const SOFFIT_TOP_M: f32 = 3.40;
/// Upper-storey bay heights; the taller one produces the skyline notch.
pub const UPPER_BAY_LOW_M: f32 = 6.60;
pub const UPPER_BAY_HIGH_M: f32 = 7.30;
/// Canopy projection and thickness.
pub const CANOPY_OUT_M: f32 = 1.10;
pub const CANOPY_THICKNESS_M: f32 = 0.07;
/// Half width of the cable strand profile (LOD0 only).
pub const CABLE_HALF_M: f32 = 0.012;

// ---------------------------------------------------------------------------
// Street frame
// ---------------------------------------------------------------------------

/// Metre-scale frontage basis: `x` runs along the frontage, `y` is up and `z`
/// points out of the building toward the street.
#[derive(Clone, Copy, Debug)]
pub struct StreetFrame {
    pub origin: Vec3,
    pub yaw: Quat,
    pub length_m: f32,
}

impl StreetFrame {
    /// Builds a frame from a start point, a frontage direction and an outward
    /// direction.  Returns `None` for degenerate, near-parallel or mirrored
    /// inputs so a bad road segment can never produce `NaN` geometry or sockets.
    ///
    /// The basis is right-handed: with `up = +Y` the along-axis is
    /// `Y x outward`.  Callers must pass a matching `along` hint (the bay-0 end
    /// plus this direction spans the frontage), which keeps every socket and
    /// every shop bay on the same side of the wall.
    pub fn new(origin: Vec3, along: Vec3, outward: Vec3, length_m: f32) -> Option<Self> {
        let hint = along.normalize_or_zero();
        if hint.length_squared() < 0.5 || !length_m.is_finite() || length_m < BAY_MIN_M {
            return None;
        }
        let outward = outward.normalize_or_zero();
        if outward.length_squared() < 0.5 {
            return None;
        }
        // Frontages are built on the flat first; a grade needs D's frame.
        if outward.y.abs() > 0.25 {
            return None;
        }
        let outward = (outward - Vec3::Y * outward.y).normalize_or_zero();
        if outward.length_squared() < 0.5 {
            return None;
        }
        let along = Vec3::Y.cross(outward).normalize_or_zero();
        if along.length_squared() < 0.5 || along.dot(hint) < 0.9 {
            // Mirrored hint: the caller picked the opposite end of the line.
            return None;
        }
        let basis = Mat3::from_cols(along, Vec3::Y, outward);
        Some(Self {
            origin,
            yaw: Quat::from_mat3(&basis),
            length_m,
        })
    }

    pub fn point(&self, along_m: f32, up_m: f32, out_m: f32) -> Vec3 {
        self.origin + self.yaw * Vec3::new(along_m, up_m, out_m)
    }

    /// World-space frontage direction (local +X).
    pub fn along_dir(&self) -> Vec3 {
        self.yaw * Vec3::X
    }

    /// World-space outward normal (local +Z), pointing at the street.
    pub fn outward_dir(&self) -> Vec3 {
        self.yaw * Vec3::Z
    }
}

/// A socket is a placement anchor owned by the frontage, not a prop.
///
/// Dressing (signs, handcart, condensate) attaches to these, so moving a wall
/// moves everything bolted to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SocketKind {
    /// Door opening centre at the threshold, for tenant doors and footfall.
    Door,
    /// Front step edge: the visible floor of the tenancy.
    Threshold,
    /// Interior back wall centre, 1–3 m behind the opening.
    InteriorBack,
    /// Fascia band above the shop opening (sign housing).
    Fascia,
    /// Projecting sign bracket tip.
    SignBracket,
    /// Canopy slab front edge.
    Canopy,
    /// Under-canopy drip line; one per canopy.
    DripLine,
    /// Gutter at the canopy root, where the drip line discharges.
    Gutter,
    /// Compressor body centre.
    Compressor,
    /// Compressor wall bracket, directly under the body.
    CompressorBracket,
    /// Ground stain under a downpipe outlet.
    DrainStain,
    /// First cable attachment point (building side of the span).
    CableAnchorA,
    /// Second cable attachment point (the next bay or pier).
    CableAnchorB,
    /// Meter cabinet beside the door.
    Meter,
    /// Wall lamp above the active entrance.
    Lamp,
    /// Flush service socket beside the active entrance.
    ServiceSocket,
    /// Landing where a footbridge terminates in the frontage.
    BridgeLanding,
}

impl SocketKind {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Door => "door",
            Self::Threshold => "threshold",
            Self::InteriorBack => "interior_back",
            Self::Fascia => "fascia",
            Self::SignBracket => "sign_bracket",
            Self::Canopy => "canopy",
            Self::DripLine => "drip_line",
            Self::Gutter => "gutter",
            Self::Compressor => "compressor",
            Self::CompressorBracket => "compressor_bracket",
            Self::DrainStain => "drain_stain",
            Self::CableAnchorA => "cable_anchor_a",
            Self::CableAnchorB => "cable_anchor_b",
            Self::Meter => "meter",
            Self::Lamp => "lamp",
            Self::ServiceSocket => "service_socket",
            Self::BridgeLanding => "bridge_landing",
        }
    }
}

/// One authored/derived socket in world space.
#[derive(Clone, Copy, Debug)]
pub struct Socket {
    pub kind: SocketKind,
    pub position: Vec3,
    /// Unit surface normal at the socket (into the street for wall fittings).
    pub normal: Vec3,
    /// Owning bay; `None` for frontage-wide sockets such as the corner return.
    pub bay: Option<usize>,
}

// ---------------------------------------------------------------------------
// Tenancies
// ---------------------------------------------------------------------------

/// Shop opening state.  Adjacent bays never repeat a kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpeningKind {
    /// Open shop: glazing removed, interior box visible from the street.
    Open,
    /// Half-shutter: shutter covers the top of the opening, counter below.
    HalfShutter,
    /// Closed shutter: full panel at the front plane, no interior emitted.
    Closed,
}

impl OpeningKind {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::HalfShutter => "half_shutter",
            Self::Closed => "closed",
        }
    }

    /// Interior is only modelled when the street can actually see inside.
    pub const fn shows_interior(self) -> bool {
        matches!(self, Self::Open | Self::HalfShutter)
    }
}

/// One tenancy bay along the frontage.
#[derive(Clone, Copy, Debug)]
pub struct BaySpec {
    pub index: usize,
    pub start_m: f32,
    pub width_m: f32,
    pub opening: OpeningKind,
    pub interior_depth_m: f32,
    pub upper_height_m: f32,
    /// Stable tenant id: seeds dressing, never a material or draw.
    pub tenant_id: u32,
    /// Footbridge landing bay: the upper frontage opens for the bridge deck.
    pub bridge_landing: bool,
}

impl BaySpec {
    pub fn end_m(&self) -> f32 {
        self.start_m + self.width_m
    }

    /// Opening width left between the shared piers.
    pub fn opening_width_m(&self) -> f32 {
        (self.width_m - PIER_W_M).max(DOOR_WIDTH_M + 0.6)
    }
}

/// Shared partition pier between two bays.
pub const PIER_W_M: f32 = 0.42;

/// Deterministic pseudo-random value in `[-1, 1]` from a stable id.
fn hash_signed(seed: u64, index: usize, salt: u64) -> f32 {
    let mut x = seed
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add((index as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9))
        .wrapping_add(salt.wrapping_mul(0x94D0_49BB_1331_11EB));
    x ^= x >> 33;
    x = x.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    x ^= x >> 29;
    ((x & 0xFFFF) as f32 / 32767.5) - 1.0
}

fn hash_unit(seed: u64, index: usize, salt: u64) -> f32 {
    (hash_signed(seed, index, salt) + 1.0) * 0.5
}

/// Subdivides a frontage into bays of 2.8–4.5 m with deterministic tenant
/// choices, no adjacent duplication, and an exact total length.
pub fn plan_bays(length_m: f32, seed: u64) -> Vec<BaySpec> {
    if !length_m.is_finite() || length_m < BAY_MIN_M {
        return Vec::new();
    }
    let count = ((length_m / 3.6).round() as usize).clamp(1, 24);
    let weights: Vec<f32> = (0..count)
        .map(|i| 1.0 + 0.10 * hash_signed(seed, i, 11))
        .collect();
    let total: f32 = weights.iter().sum();
    let mut widths: Vec<f32> = weights
        .iter()
        .map(|w| (w / total * length_m).clamp(BAY_MIN_M, BAY_MAX_M))
        .collect();
    // Re-normalise after clamping so the bays still tile the whole frontage.
    let clamped: f32 = widths.iter().sum();
    if (clamped - length_m).abs() > 1e-3 && !widths.is_empty() {
        let scale = length_m / clamped;
        for width in &mut widths {
            *width = (*width * scale).clamp(BAY_MIN_M, BAY_MAX_M);
        }
    }

    let mut bays = Vec::with_capacity(count);
    let mut cursor = 0.0f32;
    let mut previous: Option<OpeningKind> = None;
    for (index, width) in widths.iter().copied().enumerate() {
        let pick = (hash_unit(seed, index, 23) * 3.0) as usize;
        let mut opening = [
            OpeningKind::Open,
            OpeningKind::HalfShutter,
            OpeningKind::Closed,
        ][pick.min(2)];
        if previous == Some(opening) {
            opening = match opening {
                OpeningKind::Open => OpeningKind::HalfShutter,
                OpeningKind::HalfShutter => OpeningKind::Closed,
                OpeningKind::Closed => OpeningKind::Open,
            };
        }
        previous = Some(opening);
        let interior_depth_m = INTERIOR_DEPTH_MIN_M
            + hash_unit(seed, index, 37) * (INTERIOR_DEPTH_MAX_M - INTERIOR_DEPTH_MIN_M);
        let upper_height_m = if hash_unit(seed, index, 53) > 0.62 {
            UPPER_BAY_HIGH_M
        } else {
            UPPER_BAY_LOW_M
        };
        bays.push(BaySpec {
            index,
            start_m: cursor,
            width_m: width,
            opening,
            interior_depth_m,
            upper_height_m,
            tenant_id: (seed as u32)
                .wrapping_mul(31)
                .wrapping_add(index as u32 * 7919),
            bridge_landing: false,
        });
        cursor += width;
    }
    // Absorb floating-point drift into the last bay so sockets stay on the line.
    if let Some(last) = bays.last_mut() {
        let drift = length_m - (last.start_m + last.width_m);
        last.width_m += drift;
    }
    bays
}

// ---------------------------------------------------------------------------
// Kit output
// ---------------------------------------------------------------------------

/// Which LOD a kit build targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KitLod {
    /// Full kit: recesses, interiors, cable strands.
    Full,
    /// Recesses baked flat, interiors and cable strands omitted.
    Baked,
    /// Far silhouette only: shop band, canopy line, corner returns, skyline notch
    /// and the bridge aperture.
    Hlod,
}

/// One material batch of kit geometry.
#[derive(Clone)]
pub struct FrontageBatch {
    pub material: FacadeMaterial,
    pub mesh: CpuMesh,
}

/// Built kit for one frontage.
#[derive(Clone)]
pub struct FrontageMesh {
    pub batches: Vec<FrontageBatch>,
    pub sockets: Vec<Socket>,
    /// Triangles in the whole frontage.
    pub triangles: usize,
}

impl FrontageMesh {
    /// Material batches the frame will submit (one draw each).
    pub fn batch_count(&self) -> usize {
        self.batches.len()
    }

    pub fn sockets_of(&self, kind: SocketKind) -> impl Iterator<Item = &Socket> {
        self.sockets.iter().filter(move |s| s.kind == kind)
    }
}

struct KitBuilder {
    builders: [MeshBuilder; 12],
    sockets: Vec<Socket>,
    frame: StreetFrame,
}

impl KitBuilder {
    fn new(frame: StreetFrame) -> Self {
        Self {
            builders: std::array::from_fn(|_| MeshBuilder::default()),
            sockets: Vec::new(),
            frame,
        }
    }

    fn box_local(
        &mut self,
        material: FacadeMaterial,
        along: f32,
        up: f32,
        out: f32,
        half_along: f32,
        half_up: f32,
        half_out: f32,
    ) {
        let center = self.frame.point(along, up, out);
        push_box(
            &mut self.builders[material.index()],
            center,
            Vec3::new(half_along, half_up, half_out),
            self.frame.yaw,
            UvMode::Tiled,
            material,
        );
    }

    fn socket(&mut self, kind: SocketKind, along: f32, up: f32, out: f32, bay: Option<usize>) {
        let normal = if matches!(kind, SocketKind::InteriorBack) {
            -self.frame.outward_dir()
        } else {
            self.frame.outward_dir()
        };
        self.sockets.push(Socket {
            kind,
            position: self.frame.point(along, up, out),
            normal,
            bay,
        });
    }

    fn finish(self) -> FrontageMesh {
        let batches = FacadeMaterial::ALL
            .into_iter()
            .zip(self.builders)
            .filter(|(_, builder)| !builder.is_empty())
            .map(|(material, builder)| FrontageBatch {
                material,
                mesh: builder.into_cpu(),
            })
            .collect::<Vec<_>>();
        let triangles = batches
            .iter()
            .map(|batch| batch.mesh.indices.len() / 3)
            .sum();
        FrontageMesh {
            batches,
            sockets: self.sockets,
            triangles,
        }
    }
}

// ---------------------------------------------------------------------------
// Kit geometry
// ---------------------------------------------------------------------------

/// Builds one frontage: the same bays at any LOD, with the detail each level keeps.
pub fn build_frontage(frame: &StreetFrame, bays: &[BaySpec], lod: KitLod) -> FrontageMesh {
    build_frontage_inner(frame, bays, None, lod)
}

/// Builds the kit for a face that has a resolved sign plan.
///
/// The kit emits the boards only when it owns them ([`SignOwner::FrontageKit`]);
/// with [`SignOwner::Archetype`] it exposes exactly the same sockets and emits no
/// board, so the two emitters can never draw the same sign.
pub fn build_frontage_planned(plan: &FrontagePlan, signs: &SignPlan, lod: KitLod) -> FrontageMesh {
    build_frontage_inner(&plan.frame, &plan.bays, Some(signs), lod)
}

fn build_frontage_inner(
    frame: &StreetFrame,
    bays: &[BaySpec],
    signs: Option<&SignPlan>,
    lod: KitLod,
) -> FrontageMesh {
    let mut kit = KitBuilder::new(*frame);
    for bay in bays {
        emit_bay(&mut kit, bay, lod);
    }
    if lod == KitLod::Hlod {
        // One slab for the whole shop band: at HLOD distance the recesses are
        // sub-pixel, but the massing must still occlude the street behind it.
        let half_len = frame.length_m * 0.5;
        kit.box_local(
            FacadeMaterial::HkMosaicTileCream,
            half_len,
            SOFFIT_TOP_M * 0.5,
            -0.20,
            half_len,
            SOFFIT_TOP_M * 0.5,
            0.20,
        );
    }
    emit_corner_returns(&mut kit, bays, lod);
    if lod == KitLod::Full {
        emit_cable_runs(&mut kit, bays);
    }
    if let Some(signs) = signs {
        emit_sign_boards(&mut kit, signs, lod);
    }
    kit.finish()
}

/// Adds the boards the kit owns.  The transform is the assignment's own, at every
/// LOD, so a LOD switch neither moves nor doubles a sign.
fn emit_sign_boards(kit: &mut KitBuilder, signs: &SignPlan, _lod: KitLod) {
    if signs.owner != SignOwner::FrontageKit {
        return;
    }
    for assignment in &signs.assignments {
        let board = assignment.board(&kit.frame);
        push_box(
            &mut kit.builders[board.material.index()],
            board.center,
            board.half,
            board.yaw,
            UvMode::Fitted,
            board.material,
        );
    }
}

fn emit_bay(kit: &mut KitBuilder, bay: &BaySpec, lod: KitLod) {
    let x0 = bay.start_m;
    let x1 = bay.end_m();
    let bay_mid = (x0 + x1) * 0.5;
    let opening_x0 = x0 + PIER_W_M;
    let opening_w = bay.opening_width_m();
    let opening_mid = opening_x0 + opening_w * 0.5;

    // --- shared pier between tenancies -------------------------------------
    let pier_half = PIER_W_M * 0.5;
    if lod != KitLod::Hlod {
        kit.box_local(
            FacadeMaterial::TerrazzoPodiumStone,
            x0 + pier_half,
            SOFFIT_TOP_M * 0.5,
            -0.20,
            pier_half,
            SOFFIT_TOP_M * 0.5,
            0.20,
        );
    }

    // --- shop band ---------------------------------------------------------
    let band_material = match bay.opening {
        OpeningKind::Closed => FacadeMaterial::CorrugatedRollShutter,
        _ => FacadeMaterial::HkMosaicTileCream,
    };
    match lod {
        KitLod::Full => {
            // Lintel above the opening; the opening itself has no backing wall.
            let lintel_h = (SOFFIT_TOP_M - SHOP_OPENING_TOP_M) * 0.5;
            kit.box_local(
                band_material,
                opening_mid,
                SHOP_OPENING_TOP_M + lintel_h,
                -0.20,
                opening_w * 0.5,
                lintel_h,
                0.20,
            );
            // Fascia band: the sign housing sits here, dirty and unlit.
            kit.box_local(
                band_material,
                bay_mid,
                SOFFIT_TOP_M + 0.08,
                0.02,
                bay.width_m * 0.5 - 0.02,
                0.08,
                0.06,
            );
        }
        KitLod::Baked => {
            // Recess baked flat: one panel across the opening at the front plane.
            kit.box_local(
                band_material,
                opening_mid,
                SHOP_OPENING_TOP_M * 0.5,
                -0.02,
                opening_w * 0.5,
                SHOP_OPENING_TOP_M * 0.5,
                0.02,
            );
        }
        KitLod::Hlod => {}
    }

    // --- opening: reveals, threshold, interior -----------------------------
    if lod == KitLod::Full {
        if bay.opening.shows_interior() {
            emit_open_tenancy(kit, bay, opening_x0, opening_w, opening_mid);
        } else {
            // Closed shutter sits just behind the front plane, with its housing
            // and the raised shop floor that makes the threshold visible.
            kit.box_local(
                FacadeMaterial::CorrugatedRollShutter,
                opening_mid,
                (SHOP_OPENING_TOP_M + THRESHOLD_STEP_M) * 0.5,
                -0.06,
                opening_w * 0.5,
                (SHOP_OPENING_TOP_M - THRESHOLD_STEP_M) * 0.5,
                0.03,
            );
            kit.box_local(
                FacadeMaterial::CorrugatedRollShutter,
                opening_mid,
                SHOP_OPENING_TOP_M + 0.09,
                -0.04,
                opening_w * 0.5,
                0.09,
                0.08,
            );
        }
    }

    // --- canopy, drip line and gutter --------------------------------------
    match lod {
        KitLod::Full | KitLod::Baked => {
            let canopy_material = FacadeMaterial::BrutalistBoardConcrete;
            let canopy_mid = CANOPY_OUT_M * 0.5;
            kit.box_local(
                canopy_material,
                bay_mid,
                SOFFIT_TOP_M + 0.02,
                canopy_mid,
                bay.width_m * 0.5 - 0.18,
                CANOPY_THICKNESS_M * 0.5,
                CANOPY_OUT_M * 0.5,
            );
            // Fascia upstand stops the slab reading as a floating plane.
            kit.box_local(
                FacadeMaterial::CorrugatedRollShutter,
                bay_mid,
                SOFFIT_TOP_M + 0.12,
                CANOPY_OUT_M - 0.03,
                bay.width_m * 0.5 - 0.18,
                0.10,
                0.03,
            );
        }
        KitLod::Hlod => {
            // The canopy line is the one shop-band profile the far field keeps.
            kit.box_local(
                FacadeMaterial::BrutalistBoardConcrete,
                bay_mid,
                SOFFIT_TOP_M,
                CANOPY_OUT_M * 0.5,
                bay.width_m * 0.5,
                CANOPY_THICKNESS_M,
                CANOPY_OUT_M * 0.5,
            );
        }
    }

    // --- sign bracket ------------------------------------------------------
    if lod == KitLod::Full {
        kit.box_local(
            FacadeMaterial::CorrugatedRollShutter,
            bay_mid,
            4.35,
            0.34,
            0.03,
            0.03,
            0.34,
        );
    }

    // --- upper storey, AC and downpipe -------------------------------------
    if lod == KitLod::Hlod {
        emit_hlod_massing(kit, bay);
    } else {
        emit_upper_bay(kit, bay, x0, x1, bay_mid, lod);
    }

    // --- sockets ------------------------------------------------------------
    // Sockets describe the wall, not a LOD: dressing must land on the same
    // receiver whether the frontage is submitted as LOD0 or baked.
    kit.socket(
        SocketKind::Threshold,
        opening_mid,
        THRESHOLD_STEP_M,
        0.02,
        Some(bay.index),
    );
    kit.socket(
        SocketKind::Door,
        opening_mid,
        DOOR_HEIGHT_M * 0.5,
        -REVEAL_DEPTH_M,
        Some(bay.index),
    );
    kit.socket(
        SocketKind::InteriorBack,
        opening_mid,
        1.4,
        -REVEAL_DEPTH_M - bay.interior_depth_m,
        Some(bay.index),
    );
    kit.socket(
        SocketKind::Fascia,
        bay_mid,
        SOFFIT_TOP_M - 0.15,
        0.10,
        Some(bay.index),
    );
    kit.socket(
        SocketKind::Meter,
        opening_x0 - 0.18,
        1.55,
        0.06,
        Some(bay.index),
    );
    kit.socket(
        SocketKind::Canopy,
        bay_mid,
        SOFFIT_TOP_M,
        CANOPY_OUT_M,
        Some(bay.index),
    );
    kit.socket(
        SocketKind::DripLine,
        bay_mid,
        SOFFIT_TOP_M - CANOPY_THICKNESS_M,
        CANOPY_OUT_M - 0.06,
        Some(bay.index),
    );
    kit.socket(
        SocketKind::Gutter,
        bay_mid,
        SOFFIT_TOP_M + 0.06,
        0.02,
        Some(bay.index),
    );
    kit.socket(
        SocketKind::SignBracket,
        bay_mid,
        4.35,
        0.68,
        Some(bay.index),
    );
    let ac_x = bay.start_m + PIER_W_M + 0.32;
    kit.socket(SocketKind::Compressor, ac_x, 5.05, 0.30, Some(bay.index));
    kit.socket(
        SocketKind::CompressorBracket,
        ac_x,
        4.73,
        0.16,
        Some(bay.index),
    );
    kit.socket(
        SocketKind::DrainStain,
        bay.start_m + PIER_W_M * 0.5,
        0.03,
        0.06,
        Some(bay.index),
    );
    if bay.bridge_landing {
        kit.socket(
            SocketKind::BridgeLanding,
            bay_mid,
            SOFFIT_TOP_M + 0.2,
            0.60,
            Some(bay.index),
        );
    }
}

fn emit_open_tenancy(kit: &mut KitBuilder, bay: &BaySpec, x0: f32, width: f32, mid: f32) {
    let reveal = FacadeMaterial::HkMosaicTileCream;
    let floor = FacadeMaterial::TerrazzoPodiumStone;
    let inner = FacadeMaterial::BrutalistBoardConcrete;
    let head = SHOP_OPENING_TOP_M;

    // Jambs: they hold the opening's depth so it cannot read as a painted door.
    for side in [1.0f32, -1.0] {
        let x = if side > 0.0 {
            x0 + 0.045
        } else {
            x0 + width - 0.045
        };
        kit.box_local(
            reveal,
            x,
            head * 0.5,
            -REVEAL_DEPTH_M * 0.5,
            0.045,
            head * 0.5,
            REVEAL_DEPTH_M * 0.5,
        );
    }
    // Soffit of the reveal + raised shop floor (the visible threshold).
    kit.box_local(
        inner,
        mid,
        head - 0.05,
        -REVEAL_DEPTH_M * 0.5,
        width * 0.5,
        0.05,
        REVEAL_DEPTH_M * 0.5,
    );
    kit.box_local(
        floor,
        mid,
        THRESHOLD_STEP_M * 0.5,
        0.02,
        width * 0.5,
        THRESHOLD_STEP_M * 0.5,
        0.16,
    );

    let depth = bay
        .interior_depth_m
        .clamp(INTERIOR_DEPTH_MIN_M, INTERIOR_DEPTH_MAX_M);
    let back = -REVEAL_DEPTH_M - depth;
    // Opaque interior box: one back wall, two jambs, a ceiling and a floor.
    kit.box_local(
        inner,
        mid,
        1.45,
        back + 0.06,
        width * 0.5 - 0.02,
        1.45,
        0.06,
    );
    for side in [1.0f32, -1.0] {
        kit.box_local(
            inner,
            mid + side * (width * 0.5 - 0.02),
            1.45,
            back * 0.5 - REVEAL_DEPTH_M * 0.25,
            0.02,
            1.45,
            depth * 0.5,
        );
    }
    kit.box_local(
        inner,
        mid,
        2.86,
        back * 0.5 - REVEAL_DEPTH_M * 0.25,
        width * 0.5 - 0.02,
        0.04,
        depth * 0.5,
    );
    kit.box_local(
        floor,
        mid,
        THRESHOLD_STEP_M + 0.01,
        back * 0.5 - REVEAL_DEPTH_M * 0.25,
        width * 0.5 - 0.02,
        0.03,
        depth * 0.5,
    );

    if bay.opening == OpeningKind::HalfShutter {
        // Shutter lowered over the top half; the counter below stays open.
        kit.box_local(
            FacadeMaterial::CorrugatedRollShutter,
            mid,
            (1.45 + head) * 0.5,
            -0.05,
            width * 0.5,
            (head - 1.45) * 0.5,
            0.03,
        );
    }
}

/// Far-field massing: one upper-storey slab per bay, so the stepped roofline
/// survives at HLOD, with the bridge bay opened into an aperture, because a
/// footbridge has to terminate in the frontage rather than in a solid block.
fn emit_hlod_massing(kit: &mut KitBuilder, bay: &BaySpec) {
    let wall = FacadeMaterial::HkMosaicTileTeal;
    let top = bay.upper_height_m;
    let half_h = ((top - SOFFIT_TOP_M) * 0.5).max(0.2);
    let mid_y = SOFFIT_TOP_M + half_h;
    let mid_x = bay.start_m + bay.width_m * 0.5;
    if bay.bridge_landing && bay.width_m > 3.0 {
        let aperture = 2.4f32.min(bay.width_m - 1.2);
        let side = (bay.width_m - aperture) * 0.5 * 0.5;
        for dir in [-1.0f32, 1.0] {
            kit.box_local(
                wall,
                mid_x + dir * (aperture * 0.5 + side * 0.5),
                mid_y,
                -0.20,
                side * 0.5,
                half_h,
                0.20,
            );
        }
        // Lintel keeps the silhouette continuous over the bridge deck.
        let lintel = (half_h * 0.4).max(0.3);
        kit.box_local(
            wall,
            mid_x,
            top - lintel,
            -0.20,
            aperture * 0.5,
            lintel,
            0.20,
        );
    } else {
        kit.box_local(wall, mid_x, mid_y, -0.20, bay.width_m * 0.5, half_h, 0.20);
    }
}

fn emit_upper_bay(kit: &mut KitBuilder, bay: &BaySpec, x0: f32, x1: f32, mid: f32, lod: KitLod) {
    let wall = FacadeMaterial::HkMosaicTileTeal;
    let top = bay.upper_height_m;
    let sill = 4.55;
    let window_top = 6.10;
    let window_w = (bay.width_m - 1.30).max(1.10);

    if lod == KitLod::Baked {
        // Whole upper bay as one flat panel: the window recess is baked away.
        kit.box_local(
            wall,
            mid,
            (SOFFIT_TOP_M + top) * 0.5,
            -0.12,
            (x1 - x0) * 0.5,
            (top - SOFFIT_TOP_M) * 0.5,
            0.12,
        );
        return;
    }

    // Wall around the window: two cheeks, apron below the sill, header above.
    let cheek_w = ((x1 - x0) - window_w) * 0.25;
    for side in [1.0f32, -1.0] {
        kit.box_local(
            wall,
            mid + side * (window_w * 0.5 + cheek_w),
            (SOFFIT_TOP_M + top) * 0.5,
            -0.14,
            cheek_w,
            (top - SOFFIT_TOP_M) * 0.5,
            0.14,
        );
    }
    kit.box_local(
        wall,
        mid,
        (SOFFIT_TOP_M + sill) * 0.5,
        -0.14,
        window_w * 0.5,
        (sill - SOFFIT_TOP_M) * 0.5,
        0.14,
    );
    kit.box_local(
        wall,
        mid,
        (window_top + top) * 0.5,
        -0.14,
        window_w * 0.5,
        (top - window_top) * 0.5,
        0.14,
    );
    // Recessed window panel and a single mullion; no transparent panes.
    kit.box_local(
        FacadeMaterial::OfficeConcreteGrid,
        mid,
        (sill + window_top) * 0.5,
        -0.30,
        window_w * 0.5,
        (window_top - sill) * 0.5,
        0.02,
    );
    kit.box_local(
        FacadeMaterial::CorrugatedRollShutter,
        mid,
        (sill + window_top) * 0.5,
        -0.22,
        0.04,
        (window_top - sill) * 0.5,
        0.06,
    );
    // Window sill ledge and the AC ledge under it.
    kit.box_local(
        FacadeMaterial::TerrazzoPodiumStone,
        mid,
        sill - 0.03,
        0.06,
        window_w * 0.5 + 0.06,
        0.05,
        0.10,
    );
    kit.box_local(
        FacadeMaterial::BrutalistBoardConcrete,
        mid + 0.4,
        sill - 0.42,
        0.16,
        0.55,
        0.06,
        0.16,
    );

    // AC compressor + bracket + downpipe to a drain stain.  The compressor sits
    // near the left pier and the pipe runs down that pier, never across the shop
    // opening or a door.
    let ac_x = x0 + PIER_W_M + 0.32;
    let ac_y = 5.05;
    kit.box_local(
        FacadeMaterial::OfficeConcreteGrid,
        ac_x,
        ac_y,
        0.30,
        0.30,
        0.24,
        0.18,
    );
    kit.box_local(
        FacadeMaterial::CorrugatedRollShutter,
        ac_x,
        ac_y - 0.28,
        0.16,
        0.32,
        0.04,
        0.16,
    );
    let pipe_x = x0 + PIER_W_M * 0.5;
    kit.box_local(
        FacadeMaterial::CorrugatedRollShutter,
        pipe_x,
        ac_y * 0.5,
        0.06,
        0.03,
        ac_y * 0.5,
        0.03,
    );

    // Skyline notch: the taller bays get a parapet cap that steps the roofline.
    if (bay.upper_height_m - UPPER_BAY_HIGH_M).abs() < 1e-3 {
        kit.box_local(
            FacadeMaterial::TerrazzoPodiumStone,
            mid,
            top + 0.18,
            -0.10,
            (x1 - x0) * 0.5,
            0.18,
            0.26,
        );
    }

    // v0.3.1 facade depth (Full LOD only, above the shop band):
    // projecting cornice and sill ledge, a cantilevered balcony on every
    // third bay, and rooftop AC / antenna clutter.
    let bay_half = (x1 - x0) * 0.5;
    kit.box_local(
        FacadeMaterial::TerrazzoPodiumStone,
        mid,
        top - 0.16,
        0.10,
        bay_half - 0.04,
        0.11,
        0.22,
    );
    kit.box_local(
        FacadeMaterial::TerrazzoPodiumStone,
        mid,
        sill - 0.06,
        0.08,
        window_w * 0.5 + 0.08,
        0.05,
        0.14,
    );
    if bay.index % 3 == 1 && bay.width_m > 3.0 {
        let balcony_half = (bay.width_m * 0.5 - 0.55).min(1.35);
        let floor_y = sill - 0.12;
        kit.box_local(
            FacadeMaterial::BrutalistBoardConcrete,
            mid,
            floor_y,
            0.30,
            balcony_half,
            0.07,
            0.30,
        );
        kit.box_local(
            FacadeMaterial::CorrugatedRollShutter,
            mid,
            floor_y + 0.50,
            0.57,
            balcony_half,
            0.43,
            0.03,
        );
        for side in [-1.0f32, 1.0] {
            kit.box_local(
                FacadeMaterial::CorrugatedRollShutter,
                mid + side * (balcony_half - 0.03),
                floor_y + 0.50,
                0.30,
                0.03,
                0.43,
                0.27,
            );
        }
    }
    if (bay.index + bay.tenant_id as usize) % 2 == 0 {
        let ac_x = mid + if bay.index % 2 == 0 { 0.55 } else { -0.55 };
        kit.box_local(
            FacadeMaterial::OfficeConcreteGrid,
            ac_x,
            top + 0.32,
            -0.30,
            0.42,
            0.30,
            0.26,
        );
        kit.box_local(
            FacadeMaterial::CorrugatedRollShutter,
            ac_x,
            top + 0.32,
            -0.03,
            0.34,
            0.20,
            0.03,
        );
    }
    if bay.index % 5 == 0 {
        kit.box_local(
            FacadeMaterial::CorrugatedRollShutter,
            mid - 0.45,
            top + 0.90,
            -0.35,
            0.03,
            0.90,
            0.03,
        );
        kit.box_local(
            FacadeMaterial::CorrugatedRollShutter,
            mid - 0.45,
            top + 1.40,
            -0.35,
            0.28,
            0.02,
            0.02,
        );
    }
    if bay.bridge_landing {
        // The bridge terminates on a landing, never inside a window.
        kit.box_local(
            FacadeMaterial::BrutalistBoardConcrete,
            mid,
            SOFFIT_TOP_M + 0.1,
            0.60,
            bay.width_m * 0.5,
            0.10,
            0.60,
        );
    }
}

fn emit_corner_returns(kit: &mut KitBuilder, bays: &[BaySpec], lod: KitLod) {
    let Some(first) = bays.first() else { return };
    let Some(last) = bays.last() else { return };
    let material = FacadeMaterial::TerrazzoPodiumStone;
    let top = first.upper_height_m.max(last.upper_height_m);
    let half_top = top * 0.5;
    // One return per end, wrapping 0.9 m around the corner so the frontage has a
    // side elevation instead of a paper edge.
    for x in [0.0f32, last.end_m()] {
        kit.box_local(material, x, half_top, -0.45, 0.12, half_top, 0.45);
        if lod != KitLod::Hlod {
            kit.box_local(material, x, top + 0.15, -0.45, 0.16, 0.15, 0.49);
        }
    }
}

fn emit_cable_runs(kit: &mut KitBuilder, bays: &[BaySpec]) {
    if bays.len() < 2 {
        return;
    }
    let height = 6.15;
    let out = 0.42;
    for (index, pair) in bays.windows(2).enumerate() {
        let a = pair[0];
        let b = pair[1];
        let xa = a.start_m + a.width_m * 0.25;
        let xb = b.start_m + b.width_m * 0.75;
        kit.socket(SocketKind::CableAnchorA, xa, height, out, Some(a.index));
        kit.socket(SocketKind::CableAnchorB, xb, height, out, Some(b.index));
        let sag = 0.22 + 0.12 * hash_unit(a.tenant_id as u64, index, 61);
        let segments = 6;
        for slot in 0..segments {
            let t0 = slot as f32 / segments as f32;
            let t1 = (slot + 1) as f32 / segments as f32;
            let y0 = height - sag * 4.0 * t0 * (1.0 - t0);
            let y1 = height - sag * 4.0 * t1 * (1.0 - t1);
            let x0 = xa + (xb - xa) * t0;
            let x1 = xa + (xb - xa) * t1;
            let mid = (x0 + x1) * 0.5;
            let len = (x1 - x0).abs() * 0.5 + 0.01;
            let ymid = (y0 + y1) * 0.5;
            // Two parallel strands with different sag read as a bundle.
            for offset in [0.0f32, 0.09] {
                kit.box_local(
                    FacadeMaterial::CorrugatedRollShutter,
                    mid,
                    ymid - offset,
                    out,
                    len,
                    CABLE_HALF_M,
                    CABLE_HALF_M,
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Adapters: hero street and procedural lots
// ---------------------------------------------------------------------------

/// A frontage plan: frame plus bays, before geometry.
#[derive(Clone, Debug)]
pub struct FrontagePlan {
    pub frame: StreetFrame,
    pub bays: Vec<BaySpec>,
    /// Stable id of the owning street segment / lot face (D's ledger key).
    pub frontage_id: String,
}

/// Current hero Des Voeux tram/market corridor, until D publishes its frame.
///
/// Positions come from the committed metamap lane document
/// (`crates/GTCSA/src/metamap/fixtures/hk_central_v022.json`): the eastbound lane
/// runs along `z = -14.95` at `y = 0.10` from `x = -86` to `x = -39`.  The kit
/// stands on the south alignment, facing the road.
pub fn hero_street_frame() -> Option<StreetFrame> {
    StreetFrame::new(Vec3::new(-86.0, 0.0, -14.95), Vec3::X, Vec3::Z, 40.0)
}

/// Hero adapter: the authored 40 m market approach.
pub fn hero_frontage(seed: u64) -> Option<FrontagePlan> {
    let frame = hero_street_frame()?;
    let mut bays = plan_bays(frame.length_m, seed);
    // The market approach has a shelter/transfer point; give its bay a bridge
    // landing so a footbridge can end in a concourse instead of window glass.
    if let Some(bay) = bays.get_mut(2) {
        bay.bridge_landing = true;
    }
    Some(FrontagePlan {
        frame,
        bays,
        frontage_id: "hero_des_voeux_market_40m".to_string(),
    })
}

/// Which lot face looks at the street.  D's layout compiler resolves this; until
/// then the adapter takes it explicitly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontSide {
    PlusX,
    MinusX,
    PlusZ,
    MinusZ,
}

impl FrontSide {
    /// Local outward normal on the lot frame.
    pub fn outward(self) -> Vec2Pair {
        match self {
            Self::PlusX => Vec2Pair::new(1.0, 0.0),
            Self::MinusX => Vec2Pair::new(-1.0, 0.0),
            Self::PlusZ => Vec2Pair::new(0.0, 1.0),
            Self::MinusZ => Vec2Pair::new(0.0, -1.0),
        }
    }
}

/// Minimal 2D pair so the adapter does not force a glam import on callers.
#[derive(Clone, Copy, Debug)]
pub struct Vec2Pair {
    pub x: f32,
    pub z: f32,
}

impl Vec2Pair {
    pub const fn new(x: f32, z: f32) -> Self {
        Self { x, z }
    }

    fn to_vec3(self) -> Vec3 {
        Vec3::new(self.x, 0.0, self.z)
    }
}

/// Procedural adapter: builds the same kit from a generated lot's street face.
///
/// Only the face is used, never a whole-GLB instance: the lot keeps its massing
/// and collision, and the kit adds the inhabited ground floor.
pub fn procedural_frontage(lot: &LotSpec, side: FrontSide, seed: u64) -> Option<FrontagePlan> {
    // `half` is the outward offset to the face plane; the frontage itself runs
    // along the *other* axis, so a 22 x 16 m parcel faces a 22 m street frontage
    // and not a 16 m one clipped out of the middle of the wall.
    let (half, along_extent) = match side {
        FrontSide::PlusX | FrontSide::MinusX => (lot.size.x * 0.5, lot.size.y),
        FrontSide::PlusZ | FrontSide::MinusZ => (lot.size.y * 0.5, lot.size.x),
    };
    // The lot yaw rotates the chosen face normal into world space, and the
    // right-handed frame derives the along-axis from it.
    let outward = (lot.yaw() * side.outward().to_vec3()).normalize_or_zero();
    let along = Vec3::Y.cross(outward).normalize_or_zero();
    let face_center = Vec3::new(lot.center.x, 0.0, lot.center.y) + outward * half;
    let length_m = along_extent.min(48.0);
    let origin = face_center - along * (length_m * 0.5);
    let frame = StreetFrame::new(origin, along, outward, length_m)?;
    let bays = plan_bays(length_m, seed ^ (lot.id as u64) << 8);
    Some(FrontagePlan {
        frame,
        bays,
        frontage_id: format!("lot_{}_front_{}", lot.id, side_suffix(side)),
    })
}

fn side_suffix(side: FrontSide) -> &'static str {
    match side {
        FrontSide::PlusX => "+x",
        FrontSide::MinusX => "-x",
        FrontSide::PlusZ => "+z",
        FrontSide::MinusZ => "-z",
    }
}

/// Convenience for the integration hook: a kit plan to material batches.
pub fn frontage_batches(plan: &FrontagePlan, lod: KitLod) -> Vec<ChunkBatch> {
    build_frontage(&plan.frame, &plan.bays, lod)
        .batches
        .into_iter()
        .map(|batch| ChunkBatch {
            material: batch.material,
            mesh: batch.mesh,
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Signage: one owner, one tenant, one artwork per socket
// ---------------------------------------------------------------------------

/// Approved signage artwork: the facade atlas cells that read as painted
/// shopfront boards.  Artwork identity *is* the atlas tile, so a test, a capture
/// annotation and the renderer all name the same number.
///
/// Tiles that read as glazing, asphalt or paving are deliberately not approved:
/// a shopfront board must not look like a window.  Each [`SignMount`] draws its
/// own three-family subset from this pool, all of which its archetype already
/// paints with, so a board never adds a draw batch to a chunk.
pub const SIGN_ART_VARIANTS: [FacadeMaterial; 6] = [
    FacadeMaterial::HkMosaicTileTeal,
    FacadeMaterial::HkMosaicTileCream,
    FacadeMaterial::CorrugatedRollShutter,
    FacadeMaterial::WeatheredRedBrick,
    FacadeMaterial::GraniteRetainingWall,
    FacadeMaterial::BrutalistBoardConcrete,
];

/// Fascia board centre height above the footpath (the kit's sign bracket top).
pub const SIGN_FASCIA_HEIGHT_M: f32 = 4.35;
/// Mezzanine band: facade labels the kit mount carries above the fascia.
pub const SIGN_MEZZANINE_HEIGHT_M: f32 = 5.60;
/// Upper-storey board on a flat-fascia mount.
pub const SIGN_UPPER_HEIGHT_M: f32 = 7.60;

/// A bay never repeats the artwork of the boards before it in street order.
pub const SIGN_NEIGHBOUR_WINDOW: usize = 2;

/// Which system emits the sign elements of one lot face.
///
/// Exactly one emitter owns a socket.  A face whose frontage kit is active hands
/// every sign element to the kit; the archetype then suppresses only the boards
/// that would have landed on that face and keeps its fins, trusses and any signs
/// on other elevations.  The live generated-chunk path is
/// [`SignOwner::Archetype`] until the integration owner wires the kit into
/// `city_chunk_plans`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SignOwner {
    /// The procedural archetype emits the boards.
    #[default]
    Archetype,
    /// The frontage kit emits the boards; the archetype emits none on this face.
    FrontageKit,
}

impl SignOwner {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Archetype => "archetype",
            Self::FrontageKit => "frontage_kit",
        }
    }
}

/// Storey a board hangs on.
///
/// Two boards on different storeys are different sockets, which is what keeps a
/// genuinely multi-level shopfront from being de-duplicated into one sign.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SignLevel {
    /// Fascia over the shop opening: the tenancy's own board.
    ShopFascia,
    /// Mezzanine band: venue and wayfinding labels live here.
    Mezzanine,
    /// Upper storey: optional blade or upper board.
    UpperStorey,
}

impl SignLevel {
    pub const ALL: [SignLevel; 3] = [Self::ShopFascia, Self::Mezzanine, Self::UpperStorey];

    pub const fn id(self) -> &'static str {
        match self {
            Self::ShopFascia => "shop_fascia",
            Self::Mezzanine => "mezzanine",
            Self::UpperStorey => "upper_storey",
        }
    }
}

/// Why a board exists.
///
/// The role decides what happens under artwork pressure: a required label is
/// never dropped, a tenancy keeps exactly one primary board per bay, and the
/// optional secondary board is omitted instead of being re-rolled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignRole {
    /// Venue or wayfinding label (tram stop, clinic, station exit).  Always
    /// emitted, even when its artwork repeats a neighbour: it has to be findable.
    RequiredLabel,
    /// The tenancy's own fascia board, one per bay.
    TenantPrimary,
    /// Projecting blade or upper board, only when an approved variant is free.
    TenantSecondary,
}

impl SignRole {
    pub const fn id(self) -> &'static str {
        match self {
            Self::RequiredLabel => "required_label",
            Self::TenantPrimary => "tenant_primary",
            Self::TenantSecondary => "tenant_secondary",
        }
    }

    /// Secondary boards are the only ones allowed to be omitted.
    pub const fn is_optional(self) -> bool {
        matches!(self, Self::TenantSecondary)
    }
}

/// How a face hangs its boards: keeps each archetype's silhouette while the
/// ledger owns identity, count and artwork.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignMount {
    /// Flat board above the shop opening; the kit and ordinary shopfronts.
    Fascia,
    /// Blade projecting from the pier, read down the street (arcade).
    ProjectingBlade,
    /// Flat board on the upper storey (alley shophouse).
    UpperWall,
}

impl SignMount {
    pub const ALL: [SignMount; 3] = [Self::Fascia, Self::ProjectingBlade, Self::UpperWall];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Fascia => "fascia",
            Self::ProjectingBlade => "projecting_blade",
            Self::UpperWall => "upper_wall",
        }
    }

    /// Board centre height above the footpath for one storey.
    pub const fn height_m(self, level: SignLevel) -> f32 {
        match (self, level) {
            (Self::Fascia, SignLevel::ShopFascia) => SIGN_FASCIA_HEIGHT_M,
            (Self::Fascia, SignLevel::Mezzanine) => SIGN_MEZZANINE_HEIGHT_M,
            (Self::Fascia, SignLevel::UpperStorey) => SIGN_UPPER_HEIGHT_M,
            (Self::ProjectingBlade, SignLevel::ShopFascia) => 6.00,
            (Self::ProjectingBlade, SignLevel::Mezzanine) => 7.40,
            (Self::ProjectingBlade, SignLevel::UpperStorey) => 8.80,
            (Self::UpperWall, SignLevel::ShopFascia) => 5.20,
            (Self::UpperWall, SignLevel::Mezzanine) => 6.50,
            (Self::UpperWall, SignLevel::UpperStorey) => 7.80,
        }
    }

    /// Approved artwork for this mount.
    ///
    /// Three families, every one of them a material the owning archetype already
    /// paints its massing with: the boards reuse an existing batch of the chunk
    /// instead of adding a draw.  Three is also enough for the neighbour rule to
    /// have a free variant on every bay.
    pub const fn art_variants(self) -> &'static [FacadeMaterial] {
        match self {
            Self::Fascia => &[
                FacadeMaterial::HkMosaicTileCream,
                FacadeMaterial::CorrugatedRollShutter,
                FacadeMaterial::TerrazzoPodiumStone,
            ],
            Self::ProjectingBlade => &[
                FacadeMaterial::HkMosaicTileTeal,
                FacadeMaterial::CorrugatedRollShutter,
                FacadeMaterial::CurtainGlassWarm,
            ],
            Self::UpperWall => &[
                FacadeMaterial::CorrugatedRollShutter,
                FacadeMaterial::HkMosaicTileCream,
                FacadeMaterial::HkMosaicTileTeal,
            ],
        }
    }

    /// Half extents (along, up, out) and the outward offset of one board.
    ///
    /// `vary` is the tenancy's stable 0..=1 variation: it changes the board's
    /// height and width slightly, so two shops of the same archetype do not read
    /// as the same sign repeated even before the artwork changes.
    fn board(self, level: SignLevel, bay_width_m: f32, vary: f32) -> (Vec3, f32) {
        let scale = 0.92 + 0.16 * vary.clamp(0.0, 1.0);
        match (self, level) {
            (Self::Fascia, SignLevel::ShopFascia) => (
                Vec3::new(
                    (bay_width_m * 0.5 - 0.22).clamp(0.65, 1.35) * scale,
                    0.40 * scale,
                    0.10,
                ),
                0.12,
            ),
            (Self::Fascia, SignLevel::Mezzanine) => (Vec3::new(0.40, 0.30, 0.09), 0.12),
            (Self::Fascia, SignLevel::UpperStorey) => {
                (Vec3::new(0.95 * scale, 0.55 * scale, 0.10), 0.16)
            }
            (Self::ProjectingBlade, SignLevel::ShopFascia) => {
                (Vec3::new(0.30, 1.55 * scale, 0.16), 1.15)
            }
            (Self::ProjectingBlade, SignLevel::Mezzanine) => (Vec3::new(0.28, 1.10, 0.15), 1.05),
            (Self::ProjectingBlade, SignLevel::UpperStorey) => {
                (Vec3::new(0.30, 1.70 * scale, 0.16), 1.15)
            }
            (Self::UpperWall, SignLevel::ShopFascia) => (Vec3::new(0.55, 1.35 * scale, 0.12), 0.12),
            (Self::UpperWall, SignLevel::Mezzanine) => (Vec3::new(0.50, 0.95, 0.11), 0.12),
            (Self::UpperWall, SignLevel::UpperStorey) => {
                (Vec3::new(0.55, 1.25 * scale, 0.12), 0.12)
            }
        }
    }
}

/// Stable key of one sign element on one lot face.
///
/// A socket is claimed at most once per street pass, so two emitters can never
/// both draw the same board.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SignSocket {
    /// Stable lot-face id ([`FrontagePlan::frontage_id`]).
    pub frontage_id: String,
    pub bay: usize,
    pub level: SignLevel,
    /// `0` for the first board on this level, `1..` for another on the same level.
    pub slot: u8,
}

/// One resolved board: which socket it owns, which tenancy, which artwork.
#[derive(Clone, Debug, PartialEq)]
pub struct SignAssignment {
    pub socket: SignSocket,
    pub role: SignRole,
    pub tenant_id: u32,
    pub material: FacadeMaterial,
    /// Board centre in the face frame: metres along the frontage.
    pub along_m: f32,
    /// Board centre height above the footpath.
    pub height_m: f32,
    /// Board centre offset outward from the wall plane.
    pub out_m: f32,
    /// Half extents in the face frame (along, up, out).
    pub half: Vec3,
}

impl SignAssignment {
    /// Artwork identity: the atlas tile this board samples.
    pub fn art_id(&self) -> u8 {
        self.material.atlas_tile()
    }

    /// Stable owner id: one emitter, one socket, one board.
    pub fn owner_id(&self) -> String {
        format!(
            "{}/{}/{}/{}",
            self.socket.frontage_id,
            self.socket.bay,
            self.socket.level.id(),
            self.socket.slot
        )
    }

    pub fn center(&self, frame: &StreetFrame) -> Vec3 {
        frame.point(self.along_m, self.height_m, self.out_m)
    }

    /// The board as geometry.  The same transform is used by every LOD, so a
    /// LOD switch can never move or duplicate a sign.
    pub fn board(&self, frame: &StreetFrame) -> SignBoard {
        SignBoard {
            center: self.center(frame),
            half: self.half,
            yaw: frame.yaw,
            material: self.material,
        }
    }
}

/// A sign board as geometry: one transform, one material, no LOD dependence.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SignBoard {
    pub center: Vec3,
    pub half: Vec3,
    pub yaw: Quat,
    pub material: FacadeMaterial,
}

/// Resolved signage for one stable lot-face id.
#[derive(Clone, Debug, PartialEq)]
pub struct SignPlan {
    pub frontage_id: String,
    pub owner: SignOwner,
    pub assignments: Vec<SignAssignment>,
}

impl SignPlan {
    pub fn is_empty(&self) -> bool {
        self.assignments.is_empty()
    }

    /// The tenancy's own board on a bay, if the bay has one.
    pub fn primary_for_bay(&self, bay: usize) -> Option<&SignAssignment> {
        self.assignments.iter().find(|assignment| {
            assignment.socket.bay == bay && assignment.role == SignRole::TenantPrimary
        })
    }

    /// Every owner id on this face.  Duplicates would mean two emitters claimed
    /// the same socket.
    pub fn owner_ids(&self) -> Vec<String> {
        self.assignments
            .iter()
            .map(SignAssignment::owner_id)
            .collect()
    }

    /// Artwork ids in emission order.
    pub fn art_ids(&self) -> Vec<u8> {
        self.assignments
            .iter()
            .map(SignAssignment::art_id)
            .collect()
    }

    pub fn boards(&self, frame: &StreetFrame) -> Vec<SignBoard> {
        self.assignments
            .iter()
            .map(|assignment| assignment.board(frame))
            .collect()
    }

    /// The one board the far field keeps: the primary nearest the face centre,
    /// at its exact LOD0 transform, so a LOD switch never shows a second,
    /// offset sign.
    pub fn hlod_board(&self, frame: &StreetFrame) -> Option<SignBoard> {
        let mid = frame.length_m * 0.5;
        self.assignments
            .iter()
            .filter(|assignment| assignment.role == SignRole::TenantPrimary)
            .min_by(|a, b| (a.along_m - mid).abs().total_cmp(&(b.along_m - mid).abs()))
            .map(|assignment| assignment.board(frame))
    }
}

/// A venue or wayfinding label the face must keep.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequiredLabel {
    pub bay: usize,
    /// Stable label id, e.g. `"tram_stop"` or `"mtr_exit_a"`.
    pub label: &'static str,
}

/// One face waiting for a sign assignment.
#[derive(Clone, Debug)]
pub struct FaceSignRequest {
    pub plan: FrontagePlan,
    pub mount: SignMount,
    /// Labels that must survive assignment, by bay.
    pub required_labels: Vec<RequiredLabel>,
}

/// Result of one whole-street assignment pass.
#[derive(Clone, Debug, Default)]
pub struct StreetSigns {
    /// One plan per unique lot-face id, in street order.
    pub plans: Vec<SignPlan>,
    /// Faces whose id repeated in the input.  A repeated frontage plan would be
    /// a duplicated batch, so it is collapsed to its first occurrence and named
    /// here instead of drawing the same shop twice.
    pub duplicate_faces: Vec<String>,
}

impl StreetSigns {
    pub fn plan_for(&self, frontage_id: &str) -> Option<&SignPlan> {
        self.plans
            .iter()
            .find(|plan| plan.frontage_id == frontage_id)
    }
}

/// Deterministic artwork ranking for one tenancy.
///
/// Same tenancy, same list, every load.  `len - 1` is coprime with `len`, so the
/// walk visits every approved variant of the mount exactly once.
pub fn ranked_sign_art(seed: u64, tenant_id: u32, mount: SignMount) -> Vec<FacadeMaterial> {
    let variants = mount.art_variants();
    let count = variants.len();
    let start = (hash_unit(seed, tenant_id as usize, 71) * count as f32) as usize % count;
    let stride = count - 1;
    (0..count)
        .map(|step| variants[(start + step * stride) % count])
        .collect()
}

/// First approved variant in rank order that no neighbour currently shows.
///
/// Walks the fixed ranking once: when every approved variant is already next
/// door the optional board is omitted instead of re-rolling forever.
fn pick_sign_art(ranked: &[FacadeMaterial], avoid_art: &[u8]) -> Option<FacadeMaterial> {
    ranked
        .iter()
        .copied()
        .find(|material| !avoid_art.contains(&material.atlas_tile()))
}

fn push_window(window: &mut Vec<u8>, art: u8) {
    window.push(art);
    if window.len() > SIGN_NEIGHBOUR_WINDOW {
        window.remove(0);
    }
}

/// Artwork the next board on this street must avoid.
///
/// Two windows: the boards just emitted, so a bay never repeats its immediate
/// neighbour's artwork whatever storey it is on, and the last two fascia boards,
/// so an upper board never repeats the fascia of either adjacent tenancy.
#[derive(Default)]
struct NeighbourArt {
    boards: Vec<u8>,
    primaries: Vec<u8>,
}

impl NeighbourArt {
    fn clear(&mut self) {
        self.boards.clear();
        self.primaries.clear();
    }

    fn avoid(&self, extra: Option<u8>) -> Vec<u8> {
        let mut avoid = self.boards.clone();
        avoid.extend_from_slice(&self.primaries);
        if let Some(art) = extra {
            avoid.push(art);
        }
        avoid
    }

    fn push(&mut self, art: u8, primary: bool) {
        push_window(&mut self.boards, art);
        if primary {
            push_window(&mut self.primaries, art);
        }
    }
}

/// Canonical street order for one face: outward normal bucket, then position
/// along the street.  Sorting on these keeps the assignment independent of chunk
/// load order, so a reload or a reversed load reproduces every board.
fn street_sort_key(plan: &FrontagePlan) -> ([i16; 2], i32) {
    let outward = plan.frame.outward_dir();
    let along = plan.frame.origin.dot(plan.frame.along_dir());
    (
        [
            (outward.x * 2.0).round() as i16,
            (outward.z * 2.0).round() as i16,
        ],
        (along * 4.0).round() as i32,
    )
}

/// Assigns signage for one complete street face.
///
/// Runs on the stable lot-face ids, in street order, *before* the caller clips to
/// chunks or bakes LODs, so a bay can see its neighbours instead of being
/// re-derived per lot.  Neighbour context is applied across consecutive faces on
/// the same street line, including faces that straddle a chunk boundary when the
/// caller passes both.
pub fn plan_street(seed: u64, faces: &[FaceSignRequest], owner: SignOwner) -> StreetSigns {
    let mut order: Vec<usize> = (0..faces.len()).collect();
    order.sort_by(|&a, &b| {
        let (line_a, along_a) = street_sort_key(&faces[a].plan);
        let (line_b, along_b) = street_sort_key(&faces[b].plan);
        (line_a, along_a, &faces[a].plan.frontage_id).cmp(&(
            line_b,
            along_b,
            &faces[b].plan.frontage_id,
        ))
    });

    let mut planned: BTreeSet<String> = BTreeSet::new();
    let mut claimed: BTreeSet<SignSocket> = BTreeSet::new();
    let mut neighbours = NeighbourArt::default();
    let mut current_line: Option<[i16; 2]> = None;
    let mut plans = Vec::with_capacity(faces.len());
    let mut duplicate_faces = Vec::new();

    for index in order {
        let request = &faces[index];
        let id = request.plan.frontage_id.clone();
        if !planned.insert(id.clone()) {
            if !duplicate_faces.contains(&id) {
                duplicate_faces.push(id);
            }
            continue;
        }
        let line = street_sort_key(&request.plan).0;
        if current_line != Some(line) {
            // A different street frontage is not a neighbour.
            current_line = Some(line);
            neighbours.clear();
        }
        plans.push(assign_face(
            seed,
            request,
            owner,
            &mut claimed,
            &mut neighbours,
        ));
    }

    StreetSigns {
        plans,
        duplicate_faces,
    }
}

/// Convenience wrapper for a single face (the kit path and unit tests).
pub fn plan_face(seed: u64, face: &FaceSignRequest, owner: SignOwner) -> SignPlan {
    plan_street(seed, std::slice::from_ref(face), owner)
        .plans
        .pop()
        .unwrap_or_else(|| SignPlan {
            frontage_id: face.plan.frontage_id.clone(),
            owner,
            assignments: Vec::new(),
        })
}

// ---------------------------------------------------------------------------
// W3 sign ownership: corniche/blank-wall collapse and measured repetition
// ---------------------------------------------------------------------------

/// One symbol per active frontage on this measured beat.
///
/// The interval is deliberately a little wider than a tenancy bay: it makes the
/// surviving boards read as a street rhythm instead of a wall of signs, and it
/// leaves the blank service stretches genuinely blank.
pub const SIGN_REPEAT_INTERVAL_M: f32 = 7.0;
/// Boards closer together than this are one corniche stack, not two symbols.
pub const SIGN_CORNICHE_STACK_M: f32 = 0.75;

/// Along-frontage ranges a W3 face hands to the sign owner.
///
/// A *blank* range is a service wall with no active use: no tenant board may be
/// left there.  A *corniche* range is a shared horizontal band (a parapet or
/// fascia line) where two boards at the same station read as one symbol and the
/// lower-priority copy is collapsed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FaceSignCondition {
    pub frontage_id: String,
    /// Full face length, so the beat is independent of which boards survive.
    pub length_m: f32,
    pub blank_ranges_m: Vec<(f32, f32)>,
    pub corniche_ranges_m: Vec<(f32, f32)>,
}

impl FaceSignCondition {
    pub fn new(frontage_id: impl Into<String>, length_m: f32) -> Self {
        Self {
            frontage_id: frontage_id.into(),
            length_m,
            blank_ranges_m: Vec::new(),
            corniche_ranges_m: Vec::new(),
        }
    }

    fn is_blank(&self, along_m: f32) -> bool {
        in_ranges(along_m, &self.blank_ranges_m)
    }
}

/// What the W3 ownership pass changed, measured rather than asserted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SignOwnershipReport {
    /// Assignments handed to the pass.
    pub before: usize,
    /// Assignments that survive.
    pub after: usize,
    /// Duplicate symbols collapsed at a corniche stack.
    pub collapsed_corniche: usize,
    /// Boards removed from blank service wall.
    pub dropped_blank_wall: usize,
    /// Boards removed by the measured-interval beat.
    pub dropped_density: usize,
    /// Beat the survivors were snapped to.
    pub repeat_interval_m: f32,
    /// Smallest survivor gap on one face (`None` below two boards).
    pub min_gap_m: Option<f32>,
    /// Median survivor gap on one face (`None` below two boards).
    pub median_gap_m: Option<f32>,
}

fn in_ranges(value: f32, ranges: &[(f32, f32)]) -> bool {
    ranges
        .iter()
        .any(|(start, end)| value >= *start && value <= *end)
}

fn role_priority(role: SignRole) -> u8 {
    match role {
        SignRole::RequiredLabel => 2,
        SignRole::TenantPrimary => 1,
        SignRole::TenantSecondary => 0,
    }
}

/// Applies the W3 sign-ownership path to a set of resolved faces.
///
/// The order is deliberate:
/// 1. remove every tenant board that landed on a blank service wall;
/// 2. collapse the same-station corniche stack to its highest-priority symbol;
/// 3. snap the survivors onto [`SIGN_REPEAT_INTERVAL_M`], so the remaining signs
///    repeat on a measured beat instead of clustering where bays happen to fall.
///
/// Required venue labels are never dropped by steps 1 or 2; they are findable
/// signs, not tenancy decoration.
pub fn refine_sign_ownership(
    plans: Vec<SignPlan>,
    conditions: &[FaceSignCondition],
) -> (Vec<SignPlan>, SignOwnershipReport) {
    let mut report = SignOwnershipReport {
        before: plans.iter().map(|plan| plan.assignments.len()).sum(),
        repeat_interval_m: SIGN_REPEAT_INTERVAL_M,
        ..SignOwnershipReport::default()
    };
    let mut out = Vec::with_capacity(plans.len());

    for mut plan in plans {
        let condition = conditions
            .iter()
            .find(|condition| condition.frontage_id == plan.frontage_id);
        let len_m = condition.map(|condition| condition.length_m).unwrap_or(1.0);
        let mut kept: Vec<SignAssignment> = Vec::with_capacity(plan.assignments.len());
        for assignment in plan.assignments.drain(..) {
            let blank = condition.is_some_and(|condition| condition.is_blank(assignment.along_m));
            if blank && assignment.role != SignRole::RequiredLabel {
                report.dropped_blank_wall += 1;
                continue;
            }
            kept.push(assignment);
        }

        // Corniche stack: one symbol at one station.  Sort by station then
        // priority, so the label outranks a tenant and a fascia outranks an
        // upper board on the same bay.
        kept.sort_by(|a, b| {
            a.along_m
                .total_cmp(&b.along_m)
                .then(role_priority(b.role).cmp(&role_priority(a.role)))
                .then(a.socket.level.cmp(&b.socket.level))
        });
        let mut stacked: Vec<SignAssignment> = Vec::with_capacity(kept.len());
        for assignment in kept {
            let duplicate = stacked.last().is_some_and(|last| {
                (assignment.along_m - last.along_m).abs() <= SIGN_CORNICHE_STACK_M
                    && assignment.role != SignRole::RequiredLabel
            });
            if duplicate {
                report.collapsed_corniche += 1;
                continue;
            }
            stacked.push(assignment);
        }

        // Measured beat.  One board is chosen per interval window; candidates
        // are snapped to the window centre, which is what makes the visible
        // spacing measurable from a capture.
        let mut selected: Vec<SignAssignment> = Vec::new();
        let mut labels: Vec<SignAssignment> = Vec::new();
        let mut tenants: Vec<SignAssignment> = Vec::new();
        for assignment in stacked {
            if assignment.role == SignRole::RequiredLabel {
                labels.push(assignment);
            } else {
                tenants.push(assignment);
            }
        }
        if len_m > 0.0 {
            let mut target = SIGN_REPEAT_INTERVAL_M * 0.5;
            while target < len_m - 0.2 {
                // Never snap a surviving board into a blank service wall.
                if condition.is_some_and(|condition| condition.is_blank(target)) {
                    target += SIGN_REPEAT_INTERVAL_M;
                    continue;
                }
                let mut best: Option<usize> = None;
                for (index, assignment) in tenants.iter().enumerate() {
                    if assignment.along_m < 0.4 || assignment.along_m > len_m - 0.4 {
                        continue;
                    }
                    let distance = (assignment.along_m - target).abs();
                    if distance > SIGN_REPEAT_INTERVAL_M * 0.45 {
                        continue;
                    }
                    let better = match best {
                        None => true,
                        Some(current) => {
                            let current_distance = (tenants[current].along_m - target).abs();
                            distance < current_distance
                                || (distance == current_distance
                                    && role_priority(assignment.role)
                                        > role_priority(tenants[current].role))
                        }
                    };
                    if better {
                        best = Some(index);
                    }
                }
                if let Some(index) = best {
                    let mut assignment = tenants.remove(index);
                    assignment.along_m = target;
                    selected.push(assignment);
                }
                target += SIGN_REPEAT_INTERVAL_M;
            }
        }
        report.dropped_density += tenants.len();
        selected.extend(labels);
        selected.sort_by(|a, b| a.along_m.total_cmp(&b.along_m));

        let gaps: Vec<f32> = selected
            .windows(2)
            .map(|pair| pair[1].along_m - pair[0].along_m)
            .collect();
        if let Some(min) = gaps.iter().copied().reduce(f32::min) {
            report.min_gap_m = Some(match report.min_gap_m {
                None => min,
                Some(current) => current.min(min),
            });
        }
        // Only a face that actually repeats contributes to the measured beat.
        // A service wall deliberately keeps two accent boards around a blank
        // stretch, and its one wide gap is not a repetition interval.
        if selected.len() >= 3 && !gaps.is_empty() {
            let mut sorted = gaps.clone();
            sorted.sort_by(f32::total_cmp);
            let median = sorted[sorted.len() / 2];
            report.median_gap_m = Some(match report.median_gap_m {
                None => median,
                Some(current) => (current + median) * 0.5,
            });
        }

        plan.assignments = selected;
        out.push(plan);
    }

    report.after = out.iter().map(|plan| plan.assignments.len()).sum();
    (out, report)
}

fn assign_face(
    seed: u64,
    request: &FaceSignRequest,
    owner: SignOwner,
    claimed: &mut BTreeSet<SignSocket>,
    neighbours: &mut NeighbourArt,
) -> SignPlan {
    let plan = &request.plan;
    let mount = request.mount;
    let mut assignments = Vec::new();
    // Artwork of this face's fascia boards, indexed by bay: an upper board has to
    // clear both of its adjacent tenancies, so the primaries are chosen first.
    let mut primaries: Vec<Option<u8>> = vec![None; plan.bays.len()];
    // Last board emitted on the previous face of this street line.
    let carried = neighbours.boards.last().copied();

    for bay in &plan.bays {
        let ranked = ranked_sign_art(seed, bay.tenant_id, mount);
        let vary = hash_unit(seed, bay.tenant_id as usize, 83);
        let along = bay.start_m + bay.width_m * 0.5;

        // Primary board: compulsory for a tenancy, artwork clear of the
        // neighbours.  A shop without a fascia board would read as an empty unit,
        // so it always gets the best-ranked free variant.
        let socket = SignSocket {
            frontage_id: plan.frontage_id.clone(),
            bay: bay.index,
            level: SignLevel::ShopFascia,
            slot: 0,
        };
        if claimed.insert(socket.clone()) {
            let material = pick_sign_art(&ranked, &neighbours.avoid(None)).unwrap_or(ranked[0]);
            let (half, out_m) = mount.board(SignLevel::ShopFascia, bay.width_m, vary);
            primaries[bay.index] = Some(material.atlas_tile());
            neighbours.push(material.atlas_tile(), true);
            assignments.push(SignAssignment {
                socket,
                role: SignRole::TenantPrimary,
                tenant_id: bay.tenant_id,
                material,
                along_m: along,
                height_m: mount.height_m(SignLevel::ShopFascia),
                out_m,
                half,
            });
        }
    }

    // Optional blade / upper board.  It has to clear the fascia of both adjacent
    // tenancies; reusing its own shop's artwork is architecturally correct (one
    // shop, two boards).  When no approved variant is free it is omitted instead
    // of being re-rolled.
    let mut previous_secondary: Option<u8> = None;
    for bay in &plan.bays {
        if hash_unit(seed, bay.tenant_id as usize, 97) <= 0.45 {
            previous_secondary = None;
            continue;
        }
        let ranked = ranked_sign_art(seed, bay.tenant_id, mount);
        let mut avoid: Vec<u8> = Vec::new();
        for offset in [-1i64, 1] {
            let index = bay.index as i64 + offset;
            if index >= 0 {
                if let Some(Some(art)) = primaries.get(index as usize) {
                    avoid.push(*art);
                }
            }
        }
        if let Some(art) = previous_secondary {
            avoid.push(art);
        }
        if let Some(art) = carried {
            avoid.push(art);
        }
        let Some(material) = pick_sign_art(&ranked, &avoid) else {
            previous_secondary = None;
            continue;
        };
        let socket = SignSocket {
            frontage_id: plan.frontage_id.clone(),
            bay: bay.index,
            level: SignLevel::UpperStorey,
            slot: 0,
        };
        if claimed.insert(socket.clone()) {
            let vary = hash_unit(seed, bay.tenant_id as usize, 83);
            let (half, out_m) = mount.board(SignLevel::UpperStorey, bay.width_m, vary);
            previous_secondary = Some(material.atlas_tile());
            neighbours.push(material.atlas_tile(), false);
            assignments.push(SignAssignment {
                socket,
                role: SignRole::TenantSecondary,
                tenant_id: bay.tenant_id,
                material,
                along_m: bay.start_m + bay.width_m * 0.5,
                height_m: mount.height_m(SignLevel::UpperStorey),
                out_m,
                half,
            });
        }
    }

    // Required venue / wayfinding labels: on the mezzanine band, at the bay's
    // left pier, so they never coincide with a tenancy board and never repeat a
    // neighbour's artwork choice.
    for label in &request.required_labels {
        let Some(bay) = plan.bays.get(label.bay) else {
            continue;
        };
        let socket = SignSocket {
            frontage_id: plan.frontage_id.clone(),
            bay: bay.index,
            level: SignLevel::Mezzanine,
            slot: 0,
        };
        if !claimed.insert(socket.clone()) {
            continue;
        }
        // A label keeps one stable variant: all tram stops look like tram stops.
        let rank = label.label.bytes().fold(0usize, |acc, byte| {
            acc.wrapping_mul(31).wrapping_add(byte as usize)
        });
        let variants = mount.art_variants();
        let material = variants[rank % variants.len()];
        assignments.push(SignAssignment {
            socket,
            role: SignRole::RequiredLabel,
            tenant_id: bay.tenant_id,
            material,
            along_m: bay.start_m + 0.55,
            height_m: mount.height_m(SignLevel::Mezzanine),
            out_m: 0.12,
            half: Vec3::new(0.40, 0.30, 0.09),
        });
    }

    SignPlan {
        frontage_id: plan.frontage_id.clone(),
        owner,
        assignments,
    }
}

/// Batch builder for a face with resolved signage (the kit's ownership path).
pub fn frontage_batches_planned(
    plan: &FrontagePlan,
    signs: &SignPlan,
    lod: KitLod,
) -> Vec<ChunkBatch> {
    build_frontage_planned(plan, signs, lod)
        .batches
        .into_iter()
        .map(|batch| ChunkBatch {
            material: batch.material,
            mesh: batch.mesh,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> FrontagePlan {
        hero_frontage(0xA11CE).expect("hero frame")
    }

    #[test]
    fn bays_tile_the_frontage_inside_the_metric_band() {
        for length in [12.0_f32, 40.0, 46.5] {
            let bays = plan_bays(length, 7);
            assert!(!bays.is_empty());
            let total: f32 = bays.iter().map(|b| b.width_m).sum();
            assert!(
                (total - length).abs() < 1e-3,
                "{length} m frontage tiles to {total} m"
            );
            for bay in &bays {
                assert!(
                    (BAY_MIN_M - 1e-3..=BAY_MAX_M + 1e-3).contains(&bay.width_m),
                    "bay {} is {} m",
                    bay.index,
                    bay.width_m
                );
                assert_eq!(bay.start_m, bays[bay.index].start_m);
            }
        }
    }

    #[test]
    fn adjacent_bays_never_repeat_a_tenancy_and_plans_are_deterministic() {
        let a = plan_bays(40.0, 99);
        let b = plan_bays(40.0, 99);
        let c = plan_bays(40.0, 100);
        assert_eq!(
            a.iter().map(|b| b.opening).collect::<Vec<_>>(),
            b.iter().map(|b| b.opening).collect::<Vec<_>>()
        );
        for pair in a.windows(2) {
            assert_ne!(pair[0].opening, pair[1].opening, "adjacent clone tenancy");
            assert_ne!(pair[0].tenant_id, pair[1].tenant_id);
        }
        assert_ne!(
            a.iter().map(|b| b.tenant_id).collect::<Vec<_>>(),
            c.iter().map(|b| b.tenant_id).collect::<Vec<_>>()
        );
    }

    #[test]
    fn every_bay_has_a_door_a_threshold_and_a_bounded_interior() {
        let plan = plan();
        let kit = build_frontage(&plan.frame, &plan.bays, KitLod::Full);
        assert_eq!(kit.sockets_of(SocketKind::Door).count(), plan.bays.len());
        assert_eq!(
            kit.sockets_of(SocketKind::Threshold).count(),
            plan.bays.len()
        );
        assert_eq!(kit.sockets_of(SocketKind::Fascia).count(), plan.bays.len());
        for bay in &plan.bays {
            assert!((INTERIOR_DEPTH_MIN_M..=INTERIOR_DEPTH_MAX_M).contains(&bay.interior_depth_m));
            let back = kit
                .sockets
                .iter()
                .find(|s| s.kind == SocketKind::InteriorBack && s.bay == Some(bay.index))
                .expect("interior socket");
            let door = kit
                .sockets
                .iter()
                .find(|s| s.kind == SocketKind::Door && s.bay == Some(bay.index))
                .expect("door socket");
            let depth = (back.position - door.position).length();
            assert!(
                (INTERIOR_DEPTH_MIN_M - 0.1..=INTERIOR_DEPTH_MAX_M + 0.1).contains(&depth),
                "bay {} interior depth {depth}",
                bay.index
            );
            // The door socket sits behind the front plane, on the threshold line.
            let outward = plan.frame.outward_dir();
            let rel = door.position - plan.frame.origin;
            assert!(rel.dot(outward) < 0.0);
        }
    }

    #[test]
    fn canopy_drip_gutter_and_compressor_chains_are_vertically_aligned() {
        let plan = plan();
        let kit = build_frontage(&plan.frame, &plan.bays, KitLod::Full);
        let up = Vec3::Y;
        let across = |a: Vec3, b: Vec3| {
            let d = a - b;
            Vec3::new(d.x, 0.0, d.z).length()
        };
        for bay in &plan.bays {
            let by = |kind: SocketKind| {
                kit.sockets
                    .iter()
                    .find(|s| s.kind == kind && s.bay == Some(bay.index))
                    .unwrap_or_else(|| panic!("{kind:?} missing on bay {}", bay.index))
                    .position
            };
            let canopy = by(SocketKind::Canopy);
            let drip = by(SocketKind::DripLine);
            let gutter = by(SocketKind::Gutter);
            let out_of = |p: Vec3| (p - plan.frame.origin).dot(plan.frame.outward_dir());
            // Drip line hangs under the canopy lip and is inboard of it.
            assert!(drip.y < canopy.y);
            assert!(across(drip, canopy) < 0.2, "drip line is not under the lip");
            assert!(gutter.y > canopy.y, "gutter must sit above the canopy root");
            assert!(out_of(gutter) < out_of(canopy));

            let compressor = by(SocketKind::Compressor);
            let bracket = by(SocketKind::CompressorBracket);
            let drain = by(SocketKind::DrainStain);
            assert!(bracket.y < compressor.y);
            assert!(across(bracket, compressor) < 0.2);
            assert!(drain.y < 0.2);
            assert!(
                across(drain, compressor) < 0.6,
                "downpipe outlet is not under the compressor"
            );
            let _ = up;
        }
    }

    #[test]
    fn open_tenancy_leaves_no_wall_across_the_opening() {
        let mut plan = plan();
        for bay in &mut plan.bays {
            bay.opening = OpeningKind::Open;
        }
        let kit = build_frontage(&plan.frame, &plan.bays, KitLod::Full);
        let outward = plan.frame.outward_dir();
        let along = plan.frame.along_dir();
        let mut checked = 0usize;
        for batch in &kit.batches {
            for tri in batch.mesh.indices.chunks_exact(3) {
                let centroid = (Vec3::from(batch.mesh.verts[tri[0] as usize].pos)
                    + Vec3::from(batch.mesh.verts[tri[1] as usize].pos)
                    + Vec3::from(batch.mesh.verts[tri[2] as usize].pos))
                    / 3.0;
                let rel = centroid - plan.frame.origin;
                let along_m = rel.dot(along);
                let out_m = rel.dot(outward);
                let up_m = rel.y;
                for bay in &plan.bays {
                    let x0 = bay.start_m + PIER_W_M + 0.15;
                    let x1 = bay.end_m() - 0.15;
                    let in_window = along_m > x0
                        && along_m < x1
                        && up_m > 0.20
                        && up_m < SHOP_OPENING_TOP_M - 0.15;
                    if in_window {
                        assert!(
                            out_m < -0.30,
                            "bay {} keeps a wall at the opening plane (out {out_m:.3} m up {up_m:.2} along {along_m:.2} batch {:?})",
                            bay.index,
                            batch.material
                        );
                        checked += 1;
                    }
                }
            }
        }
        assert!(checked > 0, "no opening geometry was inspected");
    }

    #[test]
    fn lod1_bakes_recesses_and_drops_every_cable_strand() {
        let plan = plan();
        let full = build_frontage(&plan.frame, &plan.bays, KitLod::Full);
        let baked = build_frontage(&plan.frame, &plan.bays, KitLod::Baked);
        let hlod = build_frontage(&plan.frame, &plan.bays, KitLod::Hlod);

        assert!(full.triangles > baked.triangles);
        assert!(
            baked.triangles * 2 < full.triangles,
            "LOD1 kept {} of {} triangles",
            baked.triangles,
            full.triangles
        );
        assert!(baked.triangles < 1_500, "LOD1 over the 1.5k budget");
        // 40 m of far-field frontage: shop band slab, one upper slab per bay, two
        // corner returns and the bridge aperture.  Still two hundred triangles.
        assert!(hlod.triangles < 400, "HLOD over budget: {}", hlod.triangles);

        // The strand geometry only exists at LOD0: a 40 m frontage carries two
        // strands of cable between every pair of anchors.
        assert!(
            full.triangles > baked.triangles + 100,
            "cable strands are not an LOD0-only cost"
        );
        // Both LODs keep the canopy profile and the corner returns.
        for kit in [&full, &baked, &hlod] {
            let has_canopy_material = kit
                .batches
                .iter()
                .any(|b| b.material == FacadeMaterial::BrutalistBoardConcrete);
            assert!(has_canopy_material, "canopy line disappeared");
        }
        // Sockets survive every LOD so dressing stays on the wall.  Only the
        // cable anchors are added by the LOD0 strand pass.
        assert_eq!(
            baked.sockets_of(SocketKind::Canopy).count(),
            plan.bays.len()
        );
        assert_eq!(
            hlod.sockets.len(),
            baked.sockets.len(),
            "wall sockets must not depend on the LOD"
        );
        assert_eq!(
            full.sockets.len(),
            baked.sockets.len() + 2 * (plan.bays.len() - 1),
            "each cable span owns exactly two anchors"
        );
    }

    #[test]
    fn kit_stays_inside_the_frontage_envelope_and_draw_budget() {
        let plan = plan();
        let kit = build_frontage(&plan.frame, &plan.bays, KitLod::Full);
        assert!(kit.triangles <= 12_000, "40 m kit over 12k tris");
        assert!(
            kit.batch_count() <= 8,
            "40 m kit uses {} material batches",
            kit.batch_count()
        );
        let outward = plan.frame.outward_dir();
        let along = plan.frame.along_dir();
        for batch in &kit.batches {
            for vertex in &batch.mesh.verts {
                let rel = Vec3::from(vertex.pos) - plan.frame.origin;
                let out_m = rel.dot(outward);
                let along_m = rel.dot(along);
                assert!(out_m <= CANOPY_OUT_M + 0.6, "kit projects {out_m} m");
                assert!(out_m >= -3.6, "kit digs {out_m} m into the parcel");
                assert!(
                    along_m >= -0.3 && along_m <= plan.frame.length_m + 0.3,
                    "kit runs off the frontage at {along_m} m"
                );
            }
        }
    }

    #[test]
    fn full_kit_adds_cornices_balconies_and_roof_clutter() {
        let plan = plan();
        let full = build_frontage(&plan.frame, &plan.bays, KitLod::Full);
        let baked = build_frontage(&plan.frame, &plan.bays, KitLod::Baked);
        let outward = plan.frame.outward_dir();
        let top = plan
            .bays
            .iter()
            .map(|bay| bay.upper_height_m)
            .fold(0.0f32, f32::max);

        let mut full_max_y = f32::MIN;
        let mut full_balcony = 0usize;
        for batch in &full.batches {
            for vertex in &batch.mesh.verts {
                full_max_y = full_max_y.max(vertex.pos[1]);
                let rel = Vec3::from(vertex.pos) - plan.frame.origin;
                if rel.dot(outward) > 0.55 && vertex.pos[1] > 4.5 && vertex.pos[1] < 6.0 {
                    full_balcony += 1;
                }
            }
        }
        let mut baked_max_y = f32::MIN;
        let mut baked_balcony = 0usize;
        for batch in &baked.batches {
            for vertex in &batch.mesh.verts {
                baked_max_y = baked_max_y.max(vertex.pos[1]);
                let rel = Vec3::from(vertex.pos) - plan.frame.origin;
                if rel.dot(outward) > 0.55 && vertex.pos[1] > 4.5 && vertex.pos[1] < 6.0 {
                    baked_balcony += 1;
                }
            }
        }
        assert!(
            full_balcony > 0,
            "full kit must emit cantilevered balconies on upper bays"
        );
        assert_eq!(
            baked_balcony, 0,
            "baked LOD must keep the flat upper-storey panel"
        );
        assert!(
            full_max_y > top + 1.0,
            "rooftop AC/antenna clutter missing above {top}: {full_max_y}"
        );
        assert!(
            baked_max_y <= top + 0.45,
            "baked LOD must not carry roof clutter: {baked_max_y}"
        );
        assert!(
            full.triangles > baked.triangles + 200,
            "full kit depth delta too small: {} vs {}",
            full.triangles,
            baked.triangles
        );
    }

    #[test]
    fn procedural_adapter_builds_the_same_kit_for_a_generated_lot() {
        let lot = LotSpec {
            id: 4711,
            archetype: crate::city_chunks::archetypes::Archetype::TongLauShophouse,
            center: glam::Vec2::new(320.0, -96.0),
            size: glam::Vec2::new(18.0, 26.0),
            yaw_rad: 0.7,
            floors: 9,
            height_m: 32.0,
        };
        for side in [
            FrontSide::PlusX,
            FrontSide::MinusX,
            FrontSide::PlusZ,
            FrontSide::MinusZ,
        ] {
            let plan = procedural_frontage(&lot, side, 5).expect("frame");
            assert!(plan.frontage_id.starts_with("lot_4711"));
            assert!(plan.frame.length_m <= 26.0);
            let kit = build_frontage(&plan.frame, &plan.bays, KitLod::Full);
            assert!(kit.triangles > 0);
            assert!(kit.sockets_of(SocketKind::Door).count() == plan.bays.len());
            // The frontage sits on the lot face, not in the middle of the parcel.
            let face_out = plan.frame.outward_dir();
            let lot_center = Vec3::new(lot.center.x, 0.0, lot.center.y);
            let outward_face = plan.frame.origin + face_out * plan.frame.length_m * 0.0;
            assert!((outward_face - lot_center).length() > 8.0);
        }
    }

    /// Art-review hook: writes the hero frontage at each LOD as OBJ files when
    /// `GTCSA_ART_OBJ_DIR` is set, so `tools/art_preview.py` can render a dry-clay
    /// frame without a GPU.  A normal test run is a no-op.
    #[test]
    fn dump_hero_frontage_obj_for_art_review() {
        let Ok(dir) = std::env::var("GTCSA_ART_OBJ_DIR") else {
            return;
        };
        let plan = plan();
        for (name, lod) in [
            ("frontage_lod0.obj", KitLod::Full),
            ("frontage_lod1.obj", KitLod::Baked),
            ("frontage_hlod.obj", KitLod::Hlod),
        ] {
            let kit = build_frontage(&plan.frame, &plan.bays, lod);
            let mut obj = String::from("# GTCSA v0.2.4 H2 hero frontage, world metres\n");
            let mut base = 1usize;
            for batch in &kit.batches {
                obj.push_str(&format!("o {}\n", batch.material.id()));
                for v in &batch.mesh.verts {
                    obj.push_str(&format!("v {} {} {}\n", v.pos[0], v.pos[1], v.pos[2]));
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
            let path = std::path::Path::new(&dir).join(name);
            std::fs::write(&path, obj).expect("write frontage OBJ");
        }
    }

    #[test]
    fn kit_faces_wind_outward_at_every_lod() {
        let plan = plan();
        for lod in [KitLod::Full, KitLod::Baked, KitLod::Hlod] {
            let kit = build_frontage(&plan.frame, &plan.bays, lod);
            for batch in &kit.batches {
                assert_eq!(
                    crate::city_chunks::archetypes::outward_winding_errors(&batch.mesh),
                    0,
                    "{lod:?} {} has faces wound against their normals",
                    batch.material.id()
                );
            }
        }
    }

    #[test]
    fn degenerate_frames_are_rejected_instead_of_emitting_nan() {
        assert!(StreetFrame::new(Vec3::ZERO, Vec3::ZERO, Vec3::Z, 40.0).is_none());
        assert!(StreetFrame::new(Vec3::ZERO, Vec3::X, Vec3::X, 40.0).is_none());
        assert!(StreetFrame::new(Vec3::ZERO, Vec3::X, Vec3::Z, 0.5).is_none());
        assert!(plan_bays(f32::NAN, 1).is_empty());
        assert!(plan_bays(1.0, 1).is_empty());
    }

    #[test]
    fn bridge_landing_keeps_an_aperture_for_the_footbridge() {
        let plan = plan();
        let landing = plan
            .bays
            .iter()
            .find(|b| b.bridge_landing)
            .expect("hero plan marks a bridge bay");
        let kit = build_frontage(&plan.frame, &plan.bays, KitLod::Full);
        let socket = kit
            .sockets
            .iter()
            .find(|s| s.kind == SocketKind::BridgeLanding)
            .expect("bridge landing socket");
        assert_eq!(socket.bay, Some(landing.index));
        // The landing is above the shop soffit and projects toward the street.
        assert!(socket.position.y > SOFFIT_TOP_M);
        assert!(socket.normal.dot(plan.frame.outward_dir()) > 0.9);
    }

    // --- signage ---------------------------------------------------------

    fn hero_sign_face() -> FaceSignRequest {
        FaceSignRequest {
            plan: hero_frontage(0xA11CE).expect("hero frame"),
            mount: SignMount::Fascia,
            required_labels: vec![RequiredLabel {
                bay: 1,
                label: "market_entry",
            }],
        }
    }

    fn assert_no_coincident_boards(boards: &[SignBoard]) {
        for (index, a) in boards.iter().enumerate() {
            for b in boards.iter().skip(index + 1) {
                assert!(
                    (a.center - b.center).length() > 0.15,
                    "two boards share one transform at {:?}",
                    a.center
                );
            }
        }
    }

    #[test]
    fn one_owner_per_sign_socket_and_no_coincident_boards() {
        let face = hero_sign_face();
        let street = plan_street(7, &[face.clone()], SignOwner::FrontageKit);
        assert!(street.duplicate_faces.is_empty());
        let signs = &street.plans[0];
        assert_eq!(signs.owner, SignOwner::FrontageKit);

        // A tenancy bay owns exactly one fascia board.
        for bay in &face.plan.bays {
            assert_eq!(
                signs
                    .assignments
                    .iter()
                    .filter(|a| a.role == SignRole::TenantPrimary && a.socket.bay == bay.index)
                    .count(),
                1,
                "bay {} does not own exactly one primary board",
                bay.index
            );
        }
        // One emitter per socket: no duplicate owner ids.
        let ids = signs.owner_ids();
        let unique: BTreeSet<&String> = ids.iter().collect();
        assert_eq!(unique.len(), ids.len(), "two elements claim one socket");
        // And no two boards land on the same transform.
        assert_no_coincident_boards(&signs.boards(&face.plan.frame));
    }

    #[test]
    fn adjacent_bays_never_repeat_sign_artwork() {
        let face = hero_sign_face();
        let signs = plan_face(7, &face, SignOwner::FrontageKit);
        let primary = |bay: usize| signs.primary_for_bay(bay).map(SignAssignment::art_id);
        let bays = face.plan.bays.len();
        assert!(bays >= 8, "hero face has {bays} bays");
        for bay in 0..bays {
            let art = primary(bay).expect("every bay owns a fascia board");
            if bay > 0 {
                assert_ne!(
                    art,
                    primary(bay - 1).expect("previous fascia board"),
                    "bay {bay} repeats its neighbour's artwork {art}"
                );
            }
        }
        // An upper board clears both adjacent tenancies; it may repeat its own
        // shop's fascia board, which is the same shop on a second storey.
        let mut secondaries = 0usize;
        for assignment in signs
            .assignments
            .iter()
            .filter(|a| a.role == SignRole::TenantSecondary)
        {
            secondaries += 1;
            let bay = assignment.socket.bay;
            let mut adjacent: Vec<u8> = Vec::new();
            for neighbour in [bay.checked_sub(1), Some(bay + 1)].into_iter().flatten() {
                if let Some(art) = primary(neighbour) {
                    adjacent.push(art);
                }
            }
            if let Some(other) = signs
                .assignments
                .iter()
                .find(|a| a.role == SignRole::TenantSecondary && a.socket.bay + 1 == bay)
            {
                adjacent.push(other.art_id());
            }
            assert!(
                !adjacent.contains(&assignment.art_id()),
                "bay {bay} upper board repeats adjacent artwork {}",
                assignment.art_id()
            );
        }
        assert!(secondaries > 0, "no bay kept an optional upper board");
    }

    #[test]
    fn sign_assignment_is_reload_and_order_stable() {
        let a = hero_frontage(0xA11CE).expect("hero frame");
        let mut b = a.clone();
        b.frontage_id = "hero_opposite_face".to_string();
        b.frame = StreetFrame::new(Vec3::new(-86.0, 0.0, -14.2), Vec3::NEG_X, Vec3::NEG_Z, 40.0)
            .expect("opposite frame");
        let faces = vec![
            FaceSignRequest {
                plan: a.clone(),
                mount: SignMount::Fascia,
                required_labels: Vec::new(),
            },
            FaceSignRequest {
                plan: b,
                mount: SignMount::Fascia,
                required_labels: Vec::new(),
            },
        ];
        let forward = plan_street(11, &faces, SignOwner::FrontageKit);
        let mut reversed_faces = faces.clone();
        reversed_faces.reverse();
        let reversed = plan_street(11, &reversed_faces, SignOwner::FrontageKit);
        assert_eq!(forward.plans.len(), reversed.plans.len());
        for plan in &forward.plans {
            let other = reversed.plan_for(&plan.frontage_id).expect("same face");
            assert_eq!(
                plan, other,
                "face {} changed with load order",
                plan.frontage_id
            );
        }

        // A repeated frontage plan is collapsed, never drawn twice.
        let duplicated = vec![faces[0].clone(), faces[0].clone()];
        let street = plan_street(11, &duplicated, SignOwner::FrontageKit);
        assert_eq!(street.plans.len(), 1);
        assert_eq!(street.duplicate_faces, vec![a.frontage_id.clone()]);
    }

    #[test]
    fn optional_boards_are_omitted_instead_of_rerolled() {
        let mount = SignMount::Fascia;
        let variants = mount.art_variants();
        let ranked = ranked_sign_art(3, 17, mount);
        // The ranking is a permutation: it visits every approved variant once.
        assert_eq!(ranked.len(), variants.len());
        let mut seen: Vec<u8> = ranked.iter().map(|m| m.atlas_tile()).collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), variants.len());

        // A full neighbourhood omits the optional board instead of re-rolling.
        let all: Vec<u8> = variants.iter().map(|m| m.atlas_tile()).collect();
        assert!(pick_sign_art(&ranked, &all).is_none());
        assert!(pick_sign_art(&ranked, &all[..1]).is_some());
    }

    #[test]
    fn required_venue_labels_survive_adjacency_pressure() {
        let mut face = hero_sign_face();
        face.required_labels = vec![
            RequiredLabel {
                bay: 0,
                label: "tram_stop",
            },
            RequiredLabel {
                bay: 2,
                label: "mtr_exit_a",
            },
        ];
        let signs = plan_face(5, &face, SignOwner::FrontageKit);
        let labels: Vec<&SignAssignment> = signs
            .assignments
            .iter()
            .filter(|a| a.role == SignRole::RequiredLabel)
            .collect();
        assert_eq!(labels.len(), 2);
        for label in &labels {
            assert_eq!(label.socket.level, SignLevel::Mezzanine);
            assert!(signs.primary_for_bay(label.socket.bay).is_some());
        }
        // Two different venue ids keep two different stable variants.
        assert_ne!(labels[0].art_id(), labels[1].art_id());
    }

    #[test]
    fn intentional_multi_level_signage_survives() {
        let mut face = hero_sign_face();
        face.mount = SignMount::ProjectingBlade;
        let signs = plan_face(5, &face, SignOwner::FrontageKit);
        let bay = signs
            .assignments
            .iter()
            .find(|a| a.role == SignRole::TenantSecondary)
            .expect("a blade above a tenancy")
            .socket
            .bay;
        let primary = signs.primary_for_bay(bay).expect("primary");
        let secondary = signs
            .assignments
            .iter()
            .find(|a| a.socket.bay == bay && a.role == SignRole::TenantSecondary)
            .expect("upper board");
        assert_ne!(primary.socket.level, secondary.socket.level);
        assert!(secondary.height_m - primary.height_m >= 1.0);
        assert_eq!(secondary.socket.bay, primary.socket.bay);
    }

    #[test]
    fn kit_emits_boards_only_when_it_owns_the_face() {
        let face = hero_sign_face();
        let kit_plan = plan_face(9, &face, SignOwner::FrontageKit);
        let archetype_plan = plan_face(9, &face, SignOwner::Archetype);
        // Ownership decides the emitter, not the ledger.
        assert_eq!(kit_plan.assignments, archetype_plan.assignments);

        let board_tris = 12 * kit_plan.assignments.len();
        let mut deltas = Vec::new();
        for lod in [KitLod::Full, KitLod::Baked, KitLod::Hlod] {
            let owned = build_frontage_planned(&face.plan, &kit_plan, lod);
            let foreign = build_frontage_planned(&face.plan, &archetype_plan, lod);
            assert_eq!(
                owned.triangles,
                foreign.triangles + board_tris,
                "{lod:?} does not carry exactly one board per socket"
            );
            deltas.push(owned.triangles - foreign.triangles);
        }
        assert!(
            deltas.windows(2).all(|pair| pair[0] == pair[1]),
            "boards are not present at every LOD: {deltas:?}"
        );
    }

    #[test]
    fn corner_faces_never_share_a_socket_or_a_board_transform() {
        let lot = LotSpec {
            id: 4711,
            archetype: crate::city_chunks::archetypes::Archetype::TongLauShophouse,
            center: glam::Vec2::new(320.0, -96.0),
            size: glam::Vec2::new(18.0, 26.0),
            yaw_rad: 0.7,
            floors: 9,
            height_m: 32.0,
        };
        let faces: Vec<FaceSignRequest> = [
            FrontSide::PlusZ,
            FrontSide::MinusZ,
            FrontSide::PlusX,
            FrontSide::MinusX,
        ]
        .into_iter()
        .map(|side| FaceSignRequest {
            plan: procedural_frontage(&lot, side, 5).expect("face frame"),
            mount: SignMount::Fascia,
            required_labels: Vec::new(),
        })
        .collect();
        for face in &faces {
            // The plan spans the face it names, not the perpendicular axis.
            let along_extent = match face.plan.frontage_id.rsplit('_').next() {
                Some("+x") | Some("-x") => lot.size.y,
                _ => lot.size.x,
            };
            assert!(
                (face.plan.frame.length_m - along_extent).abs() < 1e-3,
                "{} is {} m on a {} m face",
                face.plan.frontage_id,
                face.plan.frame.length_m,
                along_extent
            );
        }
        let street = plan_street(5, &faces, SignOwner::FrontageKit);
        let mut ids: Vec<String> = Vec::new();
        let mut boards: Vec<SignBoard> = Vec::new();
        for face in &faces {
            let signs = street
                .plan_for(&face.plan.frontage_id)
                .expect("corner face plan");
            ids.extend(signs.owner_ids());
            boards.extend(signs.boards(&face.plan.frame));
        }
        let unique: BTreeSet<&String> = ids.iter().collect();
        assert_eq!(unique.len(), ids.len(), "a corner socket was claimed twice");
        assert_no_coincident_boards(&boards);
    }

    #[test]
    fn w3_ownership_collapses_corniche_and_blank_wall_symbols_then_beats() {
        let id = "w3:face:test";
        let assignment =
            |bay: usize, level: SignLevel, role: SignRole, along: f32| SignAssignment {
                socket: SignSocket {
                    frontage_id: id.to_string(),
                    bay,
                    level,
                    slot: 0,
                },
                role,
                tenant_id: bay as u32,
                material: SignMount::Fascia.art_variants()[bay % 3],
                along_m: along,
                height_m: SignMount::Fascia.height_m(level),
                out_m: 0.12,
                half: Vec3::new(0.5, 0.35, 0.10),
            };
        let plans = vec![SignPlan {
            frontage_id: id.to_string(),
            owner: SignOwner::FrontageKit,
            assignments: vec![
                // A fascia and an upper board at one station are one corniche
                // symbol; the primary keeps it.
                assignment(0, SignLevel::ShopFascia, SignRole::TenantPrimary, 1.0),
                assignment(0, SignLevel::UpperStorey, SignRole::TenantSecondary, 1.0),
                // A board on a blank service wall is removed.
                assignment(1, SignLevel::ShopFascia, SignRole::TenantPrimary, 6.0),
                // Survivors on the measured beat.
                assignment(2, SignLevel::ShopFascia, SignRole::TenantPrimary, 10.2),
                assignment(3, SignLevel::ShopFascia, SignRole::TenantPrimary, 17.4),
                assignment(4, SignLevel::ShopFascia, SignRole::TenantPrimary, 24.4),
                // A second board crowding the same beat is dropped, not re-rolled.
                assignment(5, SignLevel::ShopFascia, SignRole::TenantPrimary, 11.0),
            ],
        }];
        let mut condition = FaceSignCondition::new(id, 30.0);
        condition.blank_ranges_m = vec![(4.0, 8.0)];
        condition.corniche_ranges_m = vec![(0.0, 2.0), (28.0, 30.0)];
        let (plans, report) = refine_sign_ownership(plans, &[condition]);
        let signs = &plans[0];
        assert_eq!(report.dropped_blank_wall, 1);
        assert_eq!(report.collapsed_corniche, 1);
        assert!(report.dropped_density >= 1);
        assert_eq!(report.repeat_interval_m, SIGN_REPEAT_INTERVAL_M);
        assert!(
            !signs
                .assignments
                .iter()
                .any(|assignment| { assignment.along_m >= 4.0 && assignment.along_m <= 8.0 })
        );
        let gaps: Vec<f32> = signs
            .assignments
            .windows(2)
            .map(|pair| pair[1].along_m - pair[0].along_m)
            .collect();
        assert!(!gaps.is_empty());
        for gap in gaps {
            assert!(
                (gap - SIGN_REPEAT_INTERVAL_M).abs() < 1e-3,
                "gap {gap} is not the measured beat"
            );
        }
        let owners: BTreeSet<String> = signs.owner_ids().into_iter().collect();
        assert_eq!(owners.len(), signs.assignments.len());
    }
}
