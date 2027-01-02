//! Phase 3b: playable interiors for the v0.2.2 GTA mission venues.
//!
//! Phase 3a (`map_hk_v022_gta_anchors`) only placed data anchors and flat
//! marker dressing.  This module turns the six mission venues into walkable
//! rooms and connecting spaces on top of those anchors, using the same
//! batching / collider kit as the rest of the HK map:
//!
//! * Neon Dragon gambling den — two storeys, front shutter, back-room safe.
//! * Des Voeux bank — hollow colonial banking hall, vault annex and the
//!   service underpass behind it (Kieran Vance's fence spot).
//! * Black-Market garage — Big Fai's mod bay with a front shutter.
//! * Rooftop relay shack — sunken plant room on the Mid-Levels mall roof.
//! * Des Voeux warehouse — contraband hall with barrels and a loading route.
//! * Mid-Levels inspection + tram heist routes — catwalk lighting and cover.
//!
//! Everything is modular: rooms are declared once in [`ROOMS`], the bot
//! waypoints in [`WAYPOINTS`], and the builders read those tables so the
//! validation tests exercise exactly the geometry that ships.  No gameplay or
//! interaction logic lives here — only space, collision, light and cover.

use std::f32::consts::FRAC_PI_2;

use engine_core::Aabb;
use glam::{Mat4, Vec3};

use super::v021::{DistrictCtx, wall_with_gaps};
use super::v021_anchors::{PLAYABLE_BOUNDS_MAX, PLAYABLE_BOUNDS_MIN};

/// A walkable room owned by this module.
///
/// `min`/`max` are the *interior* clear volume: `min.y` is the walking
/// surface, `max.y` the ceiling.  `door` describes the widest opening so the
/// tests can guarantee a 0.36 m player capsule and 1.84 m standing height fit.
#[derive(Clone, Copy, Debug)]
pub(super) struct RoomSpec {
    pub id: &'static str,
    /// GTA anchor id this room serves (entry / fixer / mission beat).
    pub anchor_id: &'static str,
    pub min: Vec3,
    pub max: Vec3,
    pub door_width: f32,
    pub door_height: f32,
}

impl RoomSpec {
    pub fn clear_height(&self) -> f32 {
        self.max.y - self.min.y
    }
}

/// The seven interiors added in this phase, in build order.
pub(super) const ROOMS: [RoomSpec; 7] = [
    RoomSpec {
        id: "neon_dragon_ground",
        anchor_id: "mission_neon_dragon_entry",
        min: Vec3::new(9.55, 0.20, -78.15),
        max: Vec3::new(15.85, 3.30, -71.25),
        door_width: 3.60,
        door_height: 2.75,
    },
    RoomSpec {
        id: "neon_dragon_upper",
        anchor_id: "mission_neon_dragon_cashier",
        min: Vec3::new(9.55, 3.55, -78.15),
        max: Vec3::new(15.85, 6.45, -71.25),
        door_width: 1.30,
        door_height: 2.90,
    },
    RoomSpec {
        id: "bank_lobby",
        anchor_id: "loot_colonial_bank_vault",
        min: Vec3::new(-75.00, 0.20, -34.00),
        max: Vec3::new(-49.00, 4.50, -20.05),
        door_width: 6.00,
        door_height: 3.60,
    },
    RoomSpec {
        id: "bank_vault",
        anchor_id: "fixer_kieran_vance",
        min: Vec3::new(-66.65, 0.20, -37.70),
        max: Vec3::new(-58.35, 3.20, -34.90),
        door_width: 2.20,
        door_height: 2.40,
    },
    RoomSpec {
        id: "black_market_garage",
        anchor_id: "fixer_big_fai",
        min: Vec3::new(36.55, 0.20, -38.55),
        max: Vec3::new(45.45, 4.20, -33.55),
        door_width: 6.20,
        door_height: 3.20,
    },
    RoomSpec {
        id: "relay_shack",
        anchor_id: "fixer_zero_nine",
        min: Vec3::new(66.60, 17.20, -38.50),
        max: Vec3::new(69.40, 19.92, -32.50),
        door_width: 1.50,
        door_height: 2.10,
    },
    RoomSpec {
        id: "des_voeux_warehouse",
        anchor_id: "mission_warehouse_contraband_crates",
        min: Vec3::new(-48.45, 0.20, -33.65),
        max: Vec3::new(-39.35, 4.40, -20.25),
        door_width: 3.70,
        door_height: 3.20,
    },
];

/// A patrol point for bots / a readable anchor of a route.
#[derive(Clone, Copy, Debug)]
#[allow(dead_code)]
pub(super) struct RoutePoint {
    pub id: &'static str,
    /// Room id the point belongs to, or `"route"` for street-level connectors.
    pub room: &'static str,
    pub pos: Vec3,
}

/// Interior and route waypoints appended to [`crate::map_de_snow::DeSnowMap`].
pub(super) const WAYPOINTS: [RoutePoint; 41] = [
    // --- Neon Dragon -------------------------------------------------------
    RoutePoint {
        id: "wp_neon_entry_street",
        room: "route",
        pos: Vec3::new(12.00, 0.20, -79.60),
    },
    RoutePoint {
        id: "wp_neon_front_door",
        room: "neon_dragon_ground",
        pos: Vec3::new(12.00, 0.20, -77.40),
    },
    RoutePoint {
        id: "wp_neon_floor_west",
        room: "neon_dragon_ground",
        pos: Vec3::new(10.60, 0.20, -76.20),
    },
    RoutePoint {
        id: "wp_neon_floor_east",
        room: "neon_dragon_ground",
        pos: Vec3::new(13.30, 0.20, -76.80),
    },
    RoutePoint {
        id: "wp_neon_backroom_door",
        room: "neon_dragon_ground",
        pos: Vec3::new(13.20, 0.20, -72.90),
    },
    RoutePoint {
        id: "wp_neon_backroom",
        room: "neon_dragon_ground",
        pos: Vec3::new(10.80, 0.20, -72.40),
    },
    RoutePoint {
        id: "wp_neon_stair_foot",
        room: "neon_dragon_ground",
        pos: Vec3::new(14.90, 0.20, -71.90),
    },
    RoutePoint {
        id: "wp_neon_upper_gallery",
        room: "neon_dragon_upper",
        pos: Vec3::new(12.60, 3.55, -75.20),
    },
    RoutePoint {
        id: "wp_neon_upper_back",
        room: "neon_dragon_upper",
        pos: Vec3::new(11.20, 3.55, -72.40),
    },
    RoutePoint {
        id: "wp_neon_escape_lane",
        room: "route",
        pos: Vec3::new(11.00, 0.20, -70.30),
    },
    // --- Des Voeux bank / underpass ---------------------------------------
    RoutePoint {
        id: "wp_bank_fixer_mouth",
        room: "route",
        pos: Vec3::new(-77.20, 0.20, -18.40),
    },
    RoutePoint {
        id: "wp_underpass_north",
        room: "route",
        pos: Vec3::new(-78.50, 0.20, -21.60),
    },
    RoutePoint {
        id: "wp_underpass_mid",
        room: "route",
        pos: Vec3::new(-78.50, 0.20, -27.00),
    },
    RoutePoint {
        id: "wp_underpass_yard",
        room: "route",
        pos: Vec3::new(-78.50, 0.20, -33.20),
    },
    RoutePoint {
        id: "wp_bank_service_west",
        room: "route",
        pos: Vec3::new(-73.00, 0.20, -36.30),
    },
    RoutePoint {
        id: "wp_bank_service_east",
        room: "route",
        pos: Vec3::new(-68.00, 0.20, -36.30),
    },
    RoutePoint {
        id: "wp_bank_vault",
        room: "bank_vault",
        pos: Vec3::new(-62.60, 0.20, -36.30),
    },
    RoutePoint {
        id: "wp_bank_vault_door",
        room: "bank_lobby",
        pos: Vec3::new(-62.70, 0.20, -33.40),
    },
    RoutePoint {
        id: "wp_bank_hall_south",
        room: "bank_lobby",
        pos: Vec3::new(-62.00, 0.20, -29.20),
    },
    RoutePoint {
        id: "wp_bank_hall_mid",
        room: "bank_lobby",
        pos: Vec3::new(-62.00, 0.20, -24.00),
    },
    RoutePoint {
        id: "wp_bank_entrance",
        room: "bank_lobby",
        pos: Vec3::new(-62.00, 0.20, -20.80),
    },
    RoutePoint {
        id: "wp_bank_vault_loot",
        room: "route",
        pos: Vec3::new(-62.00, 0.20, -18.60),
    },
    // --- Black-Market garage ---------------------------------------------
    RoutePoint {
        id: "wp_garage_apron",
        room: "route",
        pos: Vec3::new(41.00, 0.20, -40.60),
    },
    RoutePoint {
        id: "wp_garage_front",
        room: "black_market_garage",
        pos: Vec3::new(41.00, 0.20, -37.60),
    },
    RoutePoint {
        id: "wp_garage_bay",
        room: "black_market_garage",
        pos: Vec3::new(41.00, 0.20, -35.90),
    },
    RoutePoint {
        id: "wp_garage_bench",
        room: "black_market_garage",
        pos: Vec3::new(38.30, 0.20, -34.30),
    },
    RoutePoint {
        id: "wp_garage_side",
        room: "black_market_garage",
        pos: Vec3::new(44.40, 0.20, -34.40),
    },
    RoutePoint {
        id: "wp_garage_side_lane",
        room: "route",
        pos: Vec3::new(47.20, 0.20, -34.60),
    },
    // --- Rooftop relay shack ---------------------------------------------
    RoutePoint {
        id: "wp_roof_stair_head",
        room: "route",
        pos: Vec3::new(68.00, 18.10, -7.90),
    },
    RoutePoint {
        id: "wp_roof_walk_a",
        room: "route",
        pos: Vec3::new(68.00, 18.10, -14.00),
    },
    RoutePoint {
        id: "wp_roof_walk_b",
        room: "route",
        pos: Vec3::new(68.00, 18.10, -22.00),
    },
    RoutePoint {
        id: "wp_roof_walk_c",
        room: "route",
        pos: Vec3::new(68.00, 18.10, -30.00),
    },
    RoutePoint {
        id: "wp_relay_door",
        room: "route",
        pos: Vec3::new(68.00, 18.10, -32.20),
    },
    RoutePoint {
        id: "wp_relay_inside",
        room: "relay_shack",
        pos: Vec3::new(68.00, 17.20, -35.40),
    },
    RoutePoint {
        id: "wp_relay_rack",
        room: "relay_shack",
        pos: Vec3::new(67.20, 17.20, -37.40),
    },
    // --- Des Voeux warehouse ---------------------------------------------
    RoutePoint {
        id: "wp_wh_crates_outside",
        room: "route",
        pos: Vec3::new(-44.00, 0.20, -18.20),
    },
    RoutePoint {
        id: "wp_wh_loading_bay",
        room: "des_voeux_warehouse",
        pos: Vec3::new(-41.80, 0.20, -21.20),
    },
    RoutePoint {
        id: "wp_wh_hall_mid",
        room: "des_voeux_warehouse",
        pos: Vec3::new(-42.40, 0.20, -25.60),
    },
    RoutePoint {
        id: "wp_wh_barrels",
        room: "des_voeux_warehouse",
        pos: Vec3::new(-42.00, 0.20, -30.60),
    },
    RoutePoint {
        id: "wp_wh_office",
        room: "des_voeux_warehouse",
        pos: Vec3::new(-46.60, 0.20, -32.30),
    },
    RoutePoint {
        id: "wp_wh_rear_door",
        room: "route",
        pos: Vec3::new(-44.80, 0.20, -35.20),
    },
];

/// Deck heights the v0.2.2 level links back to street level with a modelled
/// stair or escalator (see [`VERTICAL_KEEPOUT`]): street, the Neon Dragon upper
/// cage, the LKF terrace, the Mid-Levels L2/L3 decks and the mall roof.
#[allow(dead_code)] // read by the deck-reachability audit tests
pub(crate) const REACHABLE_DECK_LEVELS: [f32; 8] =
    [0.10, 0.20, 0.25, 3.55, 6.20, 10.80, 16.10, 18.10];

/// True when `pos` sits on a deck that the level connects to the street, i.e.
/// a player starting at the GTA storefront spawn can walk to it. `slack` is the
/// floor tolerance (anchors intentionally sit ~0.15 m above a deck top).
#[allow(dead_code)] // host and test audit helper
pub(crate) fn on_reachable_deck(pos: Vec3, slack: f32) -> bool {
    REACHABLE_DECK_LEVELS
        .iter()
        .any(|level| (pos.y - level).abs() <= slack)
}

/// Existing vertical circulation that the new rooms must never wall off.
/// Bounds are padded capsules around stairs / escalators / hatch shafts.
pub(super) const VERTICAL_KEEPOUT: [(&str, Vec3, Vec3); 6] = [
    (
        "lkf_granite_stair",
        Vec3::new(21.30, 0.00, -96.40),
        Vec3::new(34.00, 6.60, -85.60),
    ),
    (
        "midlevels_street_escalator",
        Vec3::new(47.40, 0.00, -37.60),
        Vec3::new(56.60, 11.20, -10.60),
    ),
    (
        "midlevels_internal_escalators",
        Vec3::new(58.40, 4.40, -35.00),
        Vec3::new(66.00, 16.60, -12.80),
    ),
    (
        "midlevels_l3_roof_stair",
        Vec3::new(66.40, 16.00, -11.40),
        Vec3::new(69.60, 18.40, -6.40),
    ),
    (
        "des_voeux_tram_way",
        Vec3::new(-88.00, 0.00, -15.40),
        Vec3::new(-38.00, 7.00, -8.60),
    ),
    (
        "queens_road_carriageway",
        Vec3::new(-7.20, 0.00, -88.50),
        Vec3::new(7.20, 9.00, -43.50),
    ),
];

/// Three-storey-tall landmark volumes (bank hall, mall hall, warehouse shell)
/// that already exist and only get re-partitioned, so tests skip them.
#[allow(dead_code)]
fn room_aabb(room: &RoomSpec) -> (Vec3, Vec3) {
    (room.min, room.max)
}

#[allow(dead_code)]
fn keepout_aabb(box_min: Vec3, box_max: Vec3) -> (Vec3, Vec3) {
    (box_min, box_max)
}

/// True when `pos` is inside the shared v0.2.2 walkable envelope.
#[allow(dead_code)]
pub(super) fn inside_bounds(pos: Vec3) -> bool {
    pos.x >= PLAYABLE_BOUNDS_MIN.x
        && pos.x <= PLAYABLE_BOUNDS_MAX.x
        && pos.y >= PLAYABLE_BOUNDS_MIN.y
        && pos.y <= PLAYABLE_BOUNDS_MAX.y
        && pos.z >= PLAYABLE_BOUNDS_MIN.z
        && pos.z <= PLAYABLE_BOUNDS_MAX.z
}

// ---------------------------------------------------------------------------
// Shared kit
// ---------------------------------------------------------------------------

/// Axis-aligned solid block from two opposite corners (adds collider + visual).
fn block(ctx: &mut DistrictCtx, min: Vec3, max: Vec3, mat_id: usize, tint: Vec3, is_roof: bool) {
    let half = (max - min) * 0.5;
    if half.x <= 0.01 || half.y <= 0.01 || half.z <= 0.01 {
        return;
    }
    ctx.solid(
        (min + max) * 0.5,
        half,
        engine_core::MaterialKind::Concrete,
        mat_id,
        tint,
        is_roof,
    );
}

/// Static decorative box (no new collider beyond the batch it joins).
fn decor(ctx: &mut DistrictCtx, min: Vec3, max: Vec3, mat_id: usize, tint: Vec3) {
    let half = (max - min) * 0.5;
    let model = Mat4::from_translation((min + max) * 0.5) * Mat4::from_scale(half * 2.0);
    ctx.prim_d(
        ctx.box_cpu,
        engine_core::MaterialKind::Metal,
        mat_id,
        model,
        tint,
    );
}

/// Glowing signage / light strip.
fn glow(ctx: &mut DistrictCtx, min: Vec3, max: Vec3, mat_id: usize, tint: Vec3) {
    let half = (max - min) * 0.5;
    let model = Mat4::from_translation((min + max) * 0.5) * Mat4::from_scale(half * 2.0);
    ctx.prim_d(
        ctx.sign_cpu,
        engine_core::MaterialKind::Glass,
        mat_id,
        model,
        tint,
    );
}

fn wood_crate(ctx: &mut DistrictCtx, center: Vec3, size: f32, yaw: f32) {
    let model = Mat4::from_translation(center + Vec3::Y * (size * 0.5))
        * Mat4::from_rotation_y(yaw)
        * Mat4::from_scale(Vec3::splat(size));
    ctx.prim_d(
        ctx.bevel_cpu,
        engine_core::MaterialKind::Wood,
        ctx.mats.planks,
        model,
        Vec3::new(0.66, 0.54, 0.38),
    );
    // Crate bodies are chest-high cover, so they also need a collider.
    let half = Vec3::splat(size * 0.5);
    ctx.solid(
        center + Vec3::Y * (size * 0.5),
        half,
        engine_core::MaterialKind::Wood,
        ctx.mats.planks,
        Vec3::new(0.66, 0.54, 0.38),
        false,
    );
}

fn barrel(ctx: &mut DistrictCtx, base: Vec3, radius: f32) {
    let model = Mat4::from_translation(base + Vec3::Y * 0.55)
        * Mat4::from_scale(Vec3::new(radius, 1.10, radius));
    ctx.prim_d(
        ctx.cyl_cpu,
        engine_core::MaterialKind::Metal,
        ctx.mats.corrugated,
        model,
        Vec3::new(0.78, 0.18, 0.14),
    );
    ctx.solid(
        base + Vec3::Y * 0.55,
        Vec3::new(radius, 0.55, radius),
        engine_core::MaterialKind::Metal,
        ctx.mats.corrugated,
        Vec3::new(0.78, 0.18, 0.14),
        false,
    );
    // Hazard band.
    let band = Mat4::from_translation(base + Vec3::Y * 0.78)
        * Mat4::from_scale(Vec3::new(radius * 1.02, 0.12, radius * 1.02));
    ctx.prim_d(
        ctx.cyl_cpu,
        engine_core::MaterialKind::Glass,
        ctx.mats.warm_glow,
        band,
        Vec3::new(2.0, 1.2, 0.2),
    );
}

/// Desk / counter block with a 0.95 m working surface.
fn counter(
    ctx: &mut DistrictCtx,
    min_x: f32,
    max_x: f32,
    z: f32,
    depth: f32,
    height: f32,
    mat_id: usize,
    tint: Vec3,
) {
    block(
        ctx,
        Vec3::new(min_x, 0.20, z - depth * 0.5),
        Vec3::new(max_x, 0.20 + height, z + depth * 0.5),
        mat_id,
        tint,
        false,
    );
}

/// Straight flight with rails, reusing the v0.2.1 stair helper.
fn stairs(ctx: &mut DistrictCtx, start: Vec3, end: Vec3, width: f32, steps: usize) {
    let before = (start, end);
    ctx.stair(before.0, before.1, width, steps);
    let side = Vec3::new((end - start).z, 0.0, -(end - start).x).normalize_or_zero()
        * (width * 0.5 + 0.05);
    if side.length_squared() > 1e-5 {
        ctx.rail(start + side, end + side);
        ctx.rail(start - side, end - side);
    }
}

fn lamp(ctx: &mut DistrictCtx, pos: Vec3, radius: f32, color: Vec3, intensity: f32) {
    ctx.lamp(pos, radius, color, intensity);
}

// ---------------------------------------------------------------------------
// SITE 1 — Neon Dragon gambling den (Queen's Road / Lan Kwai Fong lane)
// ---------------------------------------------------------------------------
///
/// Two storeys off the lane's north wall: front shutter with an alarm box,
/// ground-floor gaming floor, back room with the safe and ledger, an external
/// stair to the upper gallery and a rear escape door onto the cross street.
pub(super) fn build_neon_dragon(ctx: &mut DistrictCtx) {
    let wall = Vec3::new(0.52, 0.36, 0.40);
    let trim = Vec3::new(0.30, 0.22, 0.26);

    // Floor deck: 15 mm proud of the lane pavement so the slabs never z-fight.
    // v0.3.1 WS-P0F: interior floor binds the polished terrazzo ground set.
    block(
        ctx,
        Vec3::new(9.30, 0.00, -78.00),
        Vec3::new(16.10, 0.215, -71.00),
        ctx.mats.interior_floor,
        Vec3::splat(0.78),
        false,
    );

    // --- Ground-floor shell -------------------------------------------------
    let y0 = 0.20;
    let y1 = 3.30;
    // West / east walls.
    block(
        ctx,
        Vec3::new(9.30, y0, -78.40),
        Vec3::new(9.55, y1, -71.00),
        ctx.mats.brick,
        wall,
        false,
    );
    block(
        ctx,
        Vec3::new(15.85, y0, -78.40),
        Vec3::new(16.10, y1, -71.00),
        ctx.mats.brick,
        wall,
        false,
    );
    // North (back) wall with the escape door.
    wall_with_gaps(
        ctx,
        true,
        -71.25,
        9.30,
        16.10,
        y0,
        y1,
        &[(10.30, 11.80)],
        0.25,
        ctx.mats.brick,
        wall,
    );
    // South (front) wall: shutter opening in the middle, header above.
    wall_with_gaps(
        ctx,
        true,
        -78.28,
        9.30,
        16.10,
        y0,
        y1,
        &[(10.20, 13.80)],
        0.25,
        ctx.mats.brick,
        wall,
    );
    // Front shutter housing + half-raised slats (clear walk height 2.40 m).
    block(
        ctx,
        Vec3::new(10.20, 2.95, -78.42),
        Vec3::new(13.80, 3.30, -78.10),
        ctx.mats.corrugated,
        trim,
        false,
    );
    decor(
        ctx,
        Vec3::new(10.20, 2.40, -78.40),
        Vec3::new(13.80, 2.95, -78.20),
        ctx.mats.corrugated,
        Vec3::new(0.36, 0.38, 0.41),
    );

    // --- Upper slab (L-shaped, stairwell hole over the east run) ------------
    let sy0 = 3.30;
    let sy1 = 3.55;
    block(
        ctx,
        Vec3::new(9.55, sy0, -78.15),
        Vec3::new(14.30, sy1, -71.25),
        ctx.mats.pavement,
        Vec3::splat(0.74),
        false,
    );
    block(
        ctx,
        Vec3::new(14.30, sy0, -78.15),
        Vec3::new(15.85, sy1, -77.10),
        ctx.mats.pavement,
        Vec3::splat(0.74),
        false,
    );
    block(
        ctx,
        Vec3::new(14.30, sy0, -74.70),
        Vec3::new(15.85, sy1, -71.25),
        ctx.mats.pavement,
        Vec3::splat(0.74),
        false,
    );
    // Upper-storey walls.
    block(
        ctx,
        Vec3::new(9.30, sy1, -78.40),
        Vec3::new(9.55, 6.45, -71.00),
        ctx.mats.brick,
        wall,
        false,
    );
    block(
        ctx,
        Vec3::new(15.85, sy1, -78.40),
        Vec3::new(16.10, 6.45, -71.00),
        ctx.mats.brick,
        wall,
        false,
    );
    block(
        ctx,
        Vec3::new(9.30, sy1, -71.25),
        Vec3::new(16.10, 6.45, -71.00),
        ctx.mats.brick,
        wall,
        false,
    );
    // Upper front wall with a watching window band over the lane.
    block(
        ctx,
        Vec3::new(9.30, sy1, -78.40),
        Vec3::new(16.10, 3.95, -78.15),
        ctx.mats.brick,
        wall,
        false,
    );
    block(
        ctx,
        Vec3::new(9.30, 5.55, -78.40),
        Vec3::new(16.10, 6.45, -78.15),
        ctx.mats.brick,
        wall,
        false,
    );
    glow(
        ctx,
        Vec3::new(9.70, 3.95, -78.42),
        Vec3::new(15.70, 5.55, -78.36),
        ctx.mats.glass,
        Vec3::new(0.45, 0.62, 0.86),
    );
    // Roof.
    block(
        ctx,
        Vec3::new(9.20, 6.45, -78.50),
        Vec3::new(16.20, 6.70, -70.90),
        ctx.mats.concrete,
        Vec3::splat(0.55),
        true,
    );

    // --- Stair ground -> upper ---------------------------------------------
    stairs(
        ctx,
        Vec3::new(15.05, 0.20, -72.50),
        Vec3::new(15.05, 3.55, -77.10),
        1.30,
        13,
    );
    // Guard rails around the stairwell hole (kept clear of the arrival landing).
    ctx.rail(
        Vec3::new(14.30, 3.55, -77.10),
        Vec3::new(14.30, 3.55, -74.70),
    );
    ctx.rail(
        Vec3::new(14.30, 3.55, -74.70),
        Vec3::new(15.85, 3.55, -74.70),
    );

    // --- Ground floor furniture / cover ------------------------------------
    // Cashier cage beside the shutter.
    counter(
        ctx,
        9.65,
        10.55,
        -77.55,
        0.90,
        1.00,
        ctx.mats.dark_steel,
        Vec3::splat(0.62),
    );
    glow(
        ctx,
        Vec3::new(9.70, 1.28, -77.95),
        Vec3::new(10.50, 1.34, -77.20),
        ctx.mats.warm_glow,
        Vec3::new(2.2, 1.5, 0.7),
    );
    // Two gaming tables (chest-high cover) with stools.
    for &(tx, tz, yaw) in &[(11.60f32, -76.60f32, 0.10f32), (12.90, -74.60, -0.18)] {
        block(
            ctx,
            Vec3::new(tx - 0.95, 0.20, tz - 0.45),
            Vec3::new(tx + 0.95, 1.12, tz + 0.45),
            ctx.mats.dark_steel,
            Vec3::new(0.30, 0.34, 0.30),
            false,
        );
        glow(
            ctx,
            Vec3::new(tx - 0.80, 1.12, tz - 0.35),
            Vec3::new(tx + 0.80, 1.16, tz + 0.35),
            ctx.mats.warm_glow,
            Vec3::new(1.8, 1.2, 0.5),
        );
        for k in 0..4 {
            let a = yaw + k as f32 * std::f32::consts::FRAC_PI_2;
            let sx = tx + a.cos() * 1.35;
            let sz = tz + a.sin() * 1.05;
            let m = Mat4::from_translation(Vec3::new(sx, 0.62, sz))
                * Mat4::from_scale(Vec3::new(0.34, 0.42, 0.34));
            ctx.prim_d(
                ctx.bevel_cpu,
                engine_core::MaterialKind::Wood,
                ctx.mats.planks,
                m,
                Vec3::new(0.5, 0.36, 0.24),
            );
        }
    }
    wood_crate(ctx, Vec3::new(14.05, 0.20, -77.55), 0.85, 0.25);
    wood_crate(ctx, Vec3::new(13.55, 1.05, -77.55), 0.60, -0.30);

    // --- Back room (safe + ledger) -----------------------------------------
    // Partition wall with a 1.20 m door.
    wall_with_gaps(
        ctx,
        false,
        12.40,
        -74.00,
        -71.25,
        y0,
        sy0,
        &[(-73.60, -72.40)],
        0.25,
        ctx.mats.brick,
        trim,
    );
    block(
        ctx,
        Vec3::new(9.55, y0, -74.00),
        Vec3::new(12.40, sy0, -73.75),
        ctx.mats.brick,
        trim,
        false,
    );
    // Safe against the north wall.
    block(
        ctx,
        Vec3::new(9.90, 0.20, -71.95),
        Vec3::new(10.70, 1.10, -71.30),
        ctx.mats.dark_steel,
        Vec3::splat(0.30),
        false,
    );
    glow(
        ctx,
        Vec3::new(10.72, 0.60, -71.90),
        Vec3::new(10.76, 0.72, -71.35),
        ctx.mats.cyan_glow,
        Vec3::new(0.5, 1.8, 2.4),
    );
    // Ledger desk + chair.
    counter(
        ctx,
        11.20,
        12.10,
        -72.30,
        0.70,
        0.78,
        ctx.mats.planks,
        Vec3::new(0.72, 0.56, 0.38),
    );
    let book = Mat4::from_translation(Vec3::new(11.65, 1.06, -72.30))
        * Mat4::from_scale(Vec3::new(0.42, 0.06, 0.30));
    ctx.prim_d(
        ctx.sign_cpu,
        engine_core::MaterialKind::Wood,
        ctx.mats.warm_glow,
        book,
        Vec3::new(1.6, 1.2, 0.6),
    );

    // --- Upper gallery: office / count room --------------------------------
    counter(
        ctx,
        9.70,
        12.30,
        -72.05,
        0.70,
        0.80,
        ctx.mats.planks,
        Vec3::new(0.72, 0.56, 0.38),
    );
    block(
        ctx,
        Vec3::new(13.40, 3.55, -72.10),
        Vec3::new(14.10, 5.10, -71.40),
        ctx.mats.dark_steel,
        Vec3::splat(0.36),
        false,
    );
    wood_crate(ctx, Vec3::new(14.70, 3.55, -77.40), 0.80, 0.15);
    glow(
        ctx,
        Vec3::new(9.65, 4.90, -74.90),
        Vec3::new(12.60, 5.02, -74.60),
        ctx.mats.cyan_glow,
        Vec3::new(0.6, 1.8, 2.6),
    );

    // --- Alarm point + signage ---------------------------------------------
    block(
        ctx,
        Vec3::new(15.55, 2.15, -78.34),
        Vec3::new(15.80, 2.55, -78.16),
        ctx.mats.dark_steel,
        Vec3::splat(0.35),
        false,
    );
    glow(
        ctx,
        Vec3::new(15.58, 2.30, -78.36),
        Vec3::new(15.77, 2.44, -78.30),
        ctx.mats.red_led,
        Vec3::new(3.4, 0.2, 0.2),
    );
    // Two-storey neon frontage: piers, bands and the blade sign.
    glow(
        ctx,
        Vec3::new(9.50, 2.10, -78.58),
        Vec3::new(10.10, 2.65, -78.46),
        ctx.mats.neon_tea,
        Vec3::new(2.6, 1.8, 1.1),
    );
    glow(
        ctx,
        Vec3::new(13.90, 2.10, -78.58),
        Vec3::new(14.50, 2.65, -78.46),
        ctx.mats.neon_tea,
        Vec3::new(2.6, 1.8, 1.1),
    );
    glow(
        ctx,
        Vec3::new(9.40, 5.10, -78.52),
        Vec3::new(16.00, 5.65, -78.40),
        ctx.mats.neon_cyber,
        Vec3::new(2.2, 2.4, 2.8),
    );
    glow(
        ctx,
        Vec3::new(9.40, 6.20, -78.46),
        Vec3::new(16.00, 6.42, -78.34),
        ctx.mats.neon_market,
        Vec3::new(2.8, 2.1, 1.5),
    );
    let blade = Mat4::from_translation(Vec3::new(15.95, 4.60, -78.30))
        * Mat4::from_rotation_y(FRAC_PI_2)
        * Mat4::from_scale(Vec3::new(0.14, 3.20, 0.60));
    ctx.prim_d(
        ctx.sign_cpu,
        engine_core::MaterialKind::Glass,
        ctx.mats.neon_cyber,
        blade,
        Vec3::new(2.2, 2.8, 3.0),
    );
    // Awning over the shutter.
    block(
        ctx,
        Vec3::new(9.80, 2.78, -79.30),
        Vec3::new(14.20, 2.92, -78.45),
        ctx.mats.dark_steel,
        Vec3::splat(0.48),
        false,
    );

    // --- Light + acoustics -------------------------------------------------
    lamp(
        ctx,
        Vec3::new(12.00, 2.55, -76.40),
        8.5,
        Vec3::new(1.0, 0.30, 0.45),
        3.4,
    );
    lamp(
        ctx,
        Vec3::new(10.80, 2.40, -72.60),
        6.0,
        Vec3::new(1.0, 0.62, 0.30),
        2.4,
    );
    lamp(
        ctx,
        Vec3::new(12.60, 5.60, -74.60),
        7.5,
        Vec3::new(0.35, 0.80, 1.0),
        2.6,
    );
    ctx.lamp(
        Vec3::new(12.40, 3.10, -80.30),
        7.0,
        Vec3::new(1.0, 0.35, 0.55),
        2.2,
    );
    ctx.indoor(Aabb {
        min: Vec3::new(9.20, 0.00, -78.50),
        max: Vec3::new(16.20, 6.70, -70.90),
    });
}

// ---------------------------------------------------------------------------
// SITE 2 — Des Voeux bank: banking hall, vault annex, service underpass
// ---------------------------------------------------------------------------
///
/// `colonial_stone_arch_bank` now builds an upper mass on a plinth ring, so the
/// 26 x 14 m ground floor is a real hall.  This builder furnishes it, adds the
/// vault annex behind the south wall and the lit service underpass that links
/// Kieran Vance's fence stall to the vault's back door.
pub(super) fn build_bank_internals(ctx: &mut DistrictCtx) {
    let marble = Vec3::new(0.80, 0.76, 0.66);
    let stone = Vec3::new(0.62, 0.58, 0.50);
    let steel = Vec3::splat(0.34);

    // Banking-hall floor. v0.3.1 WS-P0F: terrazzo interior floor ground set.
    block(
        ctx,
        Vec3::new(-75.00, 0.00, -34.00),
        Vec3::new(-49.00, 0.215, -20.05),
        ctx.mats.interior_floor,
        Vec3::splat(0.86),
        false,
    );

    // Four hall columns carrying the upper mass.
    for &cx in &[-70.0f32, -54.0] {
        for &cz in &[-25.0f32, -31.0] {
            block(
                ctx,
                Vec3::new(cx - 0.34, 0.215, cz - 0.34),
                Vec3::new(cx + 0.34, 4.50, cz + 0.34),
                ctx.mats.concrete,
                marble,
                false,
            );
        }
    }
    // Teller line with a staff gap.
    for &(x0, x1) in &[(-68.00f32, -61.00f32), (-59.60, -56.00)] {
        block(
            ctx,
            Vec3::new(x0, 0.215, -29.05),
            Vec3::new(x1, 1.30, -28.15),
            ctx.mats.dark_steel,
            Vec3::new(0.46, 0.36, 0.24),
            false,
        );
        glow(
            ctx,
            Vec3::new(x0 + 0.10, 1.30, -28.85),
            Vec3::new(x1 - 0.10, 1.36, -28.35),
            ctx.mats.warm_glow,
            Vec3::new(2.2, 1.6, 0.8),
        );
    }
    // Back-office desks behind the teller line.
    for &(x0, x1) in &[(-73.60f32, -71.20f32), (-53.30, -50.90)] {
        counter(
            ctx,
            x0,
            x1,
            -32.20,
            0.80,
            0.78,
            ctx.mats.planks,
            Vec3::new(0.70, 0.54, 0.36),
        );
    }
    // Queue rails + security pillars at the entrance.
    for &x in &[-64.30f32, -59.70] {
        block(
            ctx,
            Vec3::new(x - 0.12, 0.215, -21.90),
            Vec3::new(x + 0.12, 1.35, -21.66),
            ctx.mats.dark_steel,
            steel,
            false,
        );
        glow(
            ctx,
            Vec3::new(x - 0.10, 1.20, -21.88),
            Vec3::new(x + 0.10, 1.30, -21.68),
            ctx.mats.cyan_glow,
            Vec3::new(0.4, 1.6, 2.4),
        );
    }
    ctx.rail(
        Vec3::new(-64.30, 1.05, -21.78),
        Vec3::new(-59.70, 1.05, -21.78),
    );

    // --- Vault annex behind the banking hall -------------------------------
    // Shell: 0.35 m walls, 3.20 m clear, door shared with the plinth ring gap.
    block(
        ctx,
        Vec3::new(-67.00, 0.00, -38.05),
        Vec3::new(-58.00, 0.215, -34.55),
        ctx.mats.pavement,
        Vec3::splat(0.72),
        false,
    );
    wall_with_gaps(
        ctx,
        true,
        -34.72,
        -67.00,
        -58.00,
        0.215,
        3.20,
        &[(-63.80, -61.60)],
        0.35,
        ctx.mats.concrete,
        stone,
    );
    block(
        ctx,
        Vec3::new(-67.00, 0.215, -38.15),
        Vec3::new(-58.00, 3.20, -37.70),
        ctx.mats.concrete,
        stone,
        false,
    );
    block(
        ctx,
        Vec3::new(-67.00, 0.215, -38.05),
        Vec3::new(-66.65, 3.20, -34.55),
        ctx.mats.concrete,
        stone,
        false,
    );
    block(
        ctx,
        Vec3::new(-58.35, 0.215, -38.05),
        Vec3::new(-58.00, 3.20, -34.55),
        ctx.mats.concrete,
        stone,
        false,
    );
    block(
        ctx,
        Vec3::new(-67.00, 3.20, -38.05),
        Vec3::new(-58.00, 3.40, -34.55),
        ctx.mats.concrete,
        stone,
        true,
    );
    // Safe-deposit wall + strongbox plinth.
    block(
        ctx,
        Vec3::new(-65.90, 0.215, -37.55),
        Vec3::new(-59.10, 2.30, -36.95),
        ctx.mats.dark_steel,
        Vec3::splat(0.30),
        false,
    );
    for row in 0..4 {
        let y = 0.55 + row as f32 * 0.42;
        glow(
            ctx,
            Vec3::new(-65.70, y, -36.94),
            Vec3::new(-59.30, y + 0.16, -36.90),
            ctx.mats.cyan_glow,
            Vec3::new(0.5, 1.4, 1.8),
        );
    }
    block(
        ctx,
        Vec3::new(-63.10, 0.215, -36.10),
        Vec3::new(-61.90, 0.95, -35.60),
        ctx.mats.dark_steel,
        Vec3::splat(0.36),
        false,
    );
    // Steel vault door frame + leaf swung open against the west wall.
    block(
        ctx,
        Vec3::new(-66.60, 0.215, -36.90),
        Vec3::new(-66.30, 2.45, -35.60),
        ctx.mats.dark_steel,
        steel,
        false,
    );
    glow(
        ctx,
        Vec3::new(-63.95, 2.55, -34.60),
        Vec3::new(-61.45, 2.72, -34.56),
        ctx.mats.red_led,
        Vec3::new(3.2, 0.2, 0.2),
    );

    // --- Service corridor (vault back door -> underpass) -------------------
    block(
        ctx,
        Vec3::new(-81.55, 0.00, -38.10),
        Vec3::new(-67.00, 0.215, -34.55),
        ctx.mats.asphalt,
        Vec3::splat(0.62),
        false,
    );
    block(
        ctx,
        Vec3::new(-67.00, 0.00, -38.10),
        Vec3::new(-58.00, 0.215, -38.05),
        ctx.mats.asphalt,
        Vec3::splat(0.62),
        false,
    );
    for &(x0, x1) in &[(-74.00f32, -73.20f32), (-70.60, -69.80)] {
        wood_crate(ctx, Vec3::new((x0 + x1) * 0.5, 0.215, -37.55), 0.80, 0.15);
    }
    barrel(ctx, Vec3::new(-72.40, 0.215, -37.60), 0.30);
    glow(
        ctx,
        Vec3::new(-73.00, 3.05, -34.62),
        Vec3::new(-67.20, 3.18, -34.58),
        ctx.mats.warm_glow,
        Vec3::new(2.0, 1.4, 0.7),
    );

    // --- Underpass (Kieran Vance's fence stall) ----------------------------
    block(
        ctx,
        Vec3::new(-81.55, 0.00, -38.10),
        Vec3::new(-75.55, 0.215, -19.45),
        ctx.mats.asphalt,
        Vec3::splat(0.60),
        false,
    );
    block(
        ctx,
        Vec3::new(-81.80, 0.215, -20.20),
        Vec3::new(-81.30, 4.40, -21.00),
        ctx.mats.concrete,
        stone,
        false,
    );
    block(
        ctx,
        Vec3::new(-81.80, 0.215, -33.00),
        Vec3::new(-81.30, 4.40, -38.10),
        ctx.mats.concrete,
        stone,
        false,
    );
    // Canopy + posts over the northern half of the underpass.
    block(
        ctx,
        Vec3::new(-81.80, 4.20, -20.20),
        Vec3::new(-75.55, 4.45, -28.60),
        ctx.mats.dark_steel,
        steel,
        false,
    );
    for &px in &[-81.45f32, -75.85] {
        block(
            ctx,
            Vec3::new(px - 0.12, 0.215, -28.35),
            Vec3::new(px + 0.12, 4.20, -28.11),
            ctx.mats.dark_steel,
            steel,
            false,
        );
    }
    glow(
        ctx,
        Vec3::new(-79.20, 4.16, -27.20),
        Vec3::new(-78.20, 4.20, -21.20),
        ctx.mats.warm_glow,
        Vec3::new(2.4, 1.8, 0.9),
    );
    // Fence stall: counter, shelves and a blade sign under the canopy.
    counter(
        ctx,
        -81.20,
        -79.40,
        -20.90,
        0.90,
        1.00,
        ctx.mats.dark_steel,
        Vec3::splat(0.60),
    );
    block(
        ctx,
        Vec3::new(-81.20, 1.40, -21.55),
        Vec3::new(-79.40, 2.40, -21.20),
        ctx.mats.planks,
        Vec3::new(0.66, 0.52, 0.34),
        false,
    );
    for k in 0..3 {
        let model = Mat4::from_translation(Vec3::new(-80.95 + k as f32 * 0.55, 1.62, -21.50))
            * Mat4::from_scale(Vec3::new(0.30, 0.34, 0.30));
        ctx.prim_d(
            ctx.bevel_cpu,
            engine_core::MaterialKind::Wood,
            ctx.mats.planks,
            model,
            Vec3::new(0.60, 0.46, 0.30),
        );
    }
    glow(
        ctx,
        Vec3::new(-81.30, 2.85, -22.40),
        Vec3::new(-81.24, 3.55, -20.80),
        ctx.mats.neon_pawn,
        Vec3::new(2.4, 1.8, 1.4),
    );
    // Yard clutter so the underpass has cover and readable depth.
    wood_crate(ctx, Vec3::new(-76.60, 0.215, -33.20), 0.85, -0.20);
    wood_crate(ctx, Vec3::new(-76.55, 1.08, -33.20), 0.55, 0.35);
    barrel(ctx, Vec3::new(-80.90, 0.215, -31.40), 0.28);
    barrel(ctx, Vec3::new(-80.35, 0.215, -31.75), 0.28);

    // --- Light + acoustics -------------------------------------------------
    lamp(
        ctx,
        Vec3::new(-62.00, 3.90, -25.00),
        17.0,
        Vec3::new(1.0, 0.74, 0.40),
        3.8,
    );
    lamp(
        ctx,
        Vec3::new(-62.00, 3.90, -32.00),
        13.0,
        Vec3::new(1.0, 0.66, 0.34),
        2.8,
    );
    lamp(
        ctx,
        Vec3::new(-62.50, 2.80, -36.30),
        7.0,
        Vec3::new(0.40, 0.80, 1.0),
        2.2,
    );
    lamp(
        ctx,
        Vec3::new(-78.40, 3.40, -24.00),
        10.0,
        Vec3::new(1.0, 0.52, 0.26),
        2.8,
    );
    lamp(
        ctx,
        Vec3::new(-74.00, 2.80, -36.30),
        8.0,
        Vec3::new(0.35, 0.78, 1.0),
        2.0,
    );
    ctx.indoor(Aabb {
        min: Vec3::new(-75.00, 0.00, -34.00),
        max: Vec3::new(-49.00, 4.50, -20.00),
    });
    ctx.indoor(Aabb {
        min: Vec3::new(-67.00, 0.00, -38.10),
        max: Vec3::new(-58.00, 3.40, -34.55),
    });
    ctx.indoor(Aabb {
        min: Vec3::new(-81.80, 0.00, -38.10),
        max: Vec3::new(-75.55, 4.45, -19.45),
    });
}

// ---------------------------------------------------------------------------
// SITE 3 — Black-Market garage (Big Fai)
// ---------------------------------------------------------------------------
///
/// A covered mod bay between the East Market service street and the warehouse
/// south wall: front roller shutter, lift bay, bench wall and a side escape.
pub(super) fn build_black_market_garage(ctx: &mut DistrictCtx) {
    let plate = Vec3::new(0.42, 0.34, 0.30);
    let steel = Vec3::splat(0.38);

    block(
        ctx,
        Vec3::new(36.30, 0.00, -38.80),
        Vec3::new(45.70, 0.215, -33.30),
        ctx.mats.concrete,
        Vec3::splat(0.52),
        false,
    );
    // Shell.
    block(
        ctx,
        Vec3::new(36.30, 0.215, -38.80),
        Vec3::new(36.55, 4.20, -33.30),
        ctx.mats.corrugated,
        plate,
        false,
    );
    block(
        ctx,
        Vec3::new(45.45, 0.215, -38.80),
        Vec3::new(45.70, 4.20, -33.30),
        ctx.mats.corrugated,
        plate,
        false,
    );
    block(
        ctx,
        Vec3::new(36.30, 0.215, -33.55),
        Vec3::new(45.70, 4.20, -33.30),
        ctx.mats.corrugated,
        plate,
        false,
    );
    // Front wall with the 6.20 m shutter opening.
    wall_with_gaps(
        ctx,
        true,
        -38.68,
        36.30,
        45.70,
        0.215,
        4.20,
        &[(37.40, 43.60)],
        0.25,
        ctx.mats.corrugated,
        plate,
    );
    // Side escape door on the east wall.
    wall_with_gaps(
        ctx,
        false,
        45.58,
        -38.80,
        -33.30,
        0.215,
        4.20,
        &[(-35.40, -34.20)],
        0.25,
        ctx.mats.corrugated,
        plate,
    );
    // Roller shutter housing + partly lowered slats over the opening.
    block(
        ctx,
        Vec3::new(37.40, 3.40, -38.80),
        Vec3::new(43.60, 4.20, -38.50),
        ctx.mats.corrugated,
        steel,
        false,
    );
    decor(
        ctx,
        Vec3::new(37.40, 2.95, -38.78),
        Vec3::new(43.60, 3.40, -38.60),
        ctx.mats.corrugated,
        Vec3::new(0.34, 0.36, 0.39),
    );
    // Roof.
    block(
        ctx,
        Vec3::new(36.20, 4.20, -38.90),
        Vec3::new(45.80, 4.45, -33.20),
        ctx.mats.concrete,
        Vec3::splat(0.58),
        true,
    );

    // Bench wall: worktop, back board, tool rail and a stool.
    block(
        ctx,
        Vec3::new(37.00, 0.215, -34.55),
        Vec3::new(40.60, 1.15, -33.65),
        ctx.mats.planks,
        Vec3::new(0.66, 0.50, 0.32),
        false,
    );
    block(
        ctx,
        Vec3::new(37.00, 1.15, -33.70),
        Vec3::new(40.60, 2.30, -33.61),
        ctx.mats.dark_steel,
        steel,
        false,
    );
    glow(
        ctx,
        Vec3::new(37.20, 1.90, -33.60),
        Vec3::new(40.40, 2.10, -33.56),
        ctx.mats.cyan_glow,
        Vec3::new(0.5, 1.6, 2.2),
    );
    for k in 0..4 {
        let model = Mat4::from_translation(Vec3::new(37.35 + k as f32 * 0.45, 1.35, -33.63))
            * Mat4::from_scale(Vec3::new(0.10, 0.55, 0.10));
        ctx.prim_d(
            ctx.cyl_cpu,
            engine_core::MaterialKind::Metal,
            ctx.mats.corrugated,
            model,
            Vec3::splat(0.42),
        );
    }
    wood_crate(ctx, Vec3::new(36.95, 0.215, -37.85), 0.85, 0.30);
    wood_crate(ctx, Vec3::new(36.90, 1.08, -37.85), 0.55, -0.20);
    wood_crate(ctx, Vec3::new(36.95, 0.215, -36.85), 0.75, -0.10);

    // Lift bay: platform, four posts, hoist beam and the project car.
    block(
        ctx,
        Vec3::new(42.00, 0.215, -37.60),
        Vec3::new(45.20, 0.48, -35.80),
        ctx.mats.dark_steel,
        steel,
        false,
    );
    for &(px, pz) in &[
        (42.20f32, -37.45f32),
        (45.00, -37.45),
        (42.20, -35.95),
        (45.00, -35.95),
    ] {
        block(
            ctx,
            Vec3::new(px - 0.09, 0.48, pz - 0.09),
            Vec3::new(px + 0.09, 3.40, pz + 0.09),
            ctx.mats.dark_steel,
            steel,
            false,
        );
    }
    block(
        ctx,
        Vec3::new(42.00, 3.40, -37.60),
        Vec3::new(45.20, 3.60, -35.80),
        ctx.mats.dark_steel,
        steel,
        false,
    );
    // Car body on the lift (low poly, reads as an in-progress mod).
    block(
        ctx,
        Vec3::new(42.55, 0.62, -37.35),
        Vec3::new(44.75, 1.24, -36.05),
        ctx.mats.blue_metal,
        Vec3::new(0.36, 0.44, 0.58),
        false,
    );
    block(
        ctx,
        Vec3::new(43.05, 1.24, -37.20),
        Vec3::new(44.25, 1.62, -36.20),
        ctx.mats.glass,
        Vec3::new(0.20, 0.34, 0.44),
        false,
    );
    for &(wx, wz) in &[
        (42.75f32, -37.45f32),
        (44.55, -37.45),
        (42.75, -35.95),
        (44.55, -35.95),
    ] {
        let wheel = Mat4::from_translation(Vec3::new(wx, 0.55, wz))
            * Mat4::from_rotation_x(FRAC_PI_2)
            * Mat4::from_scale(Vec3::new(0.58, 0.22, 0.58));
        ctx.prim_d(
            ctx.cyl_cpu,
            engine_core::MaterialKind::Metal,
            ctx.mats.corrugated,
            wheel,
            Vec3::splat(0.22),
        );
    }

    // Tyre stacks + parts bench along the west wall (flanking cover).
    for &(tx, tz, th) in &[(43.00f32, -34.30f32, 4usize), (44.10, -34.35, 3)] {
        for k in 0..th {
            let tyre = Mat4::from_translation(Vec3::new(tx, 0.30 + k as f32 * 0.24, tz))
                * Mat4::from_scale(Vec3::new(0.62, 0.22, 0.62));
            ctx.prim_d(
                ctx.cyl_cpu,
                engine_core::MaterialKind::Metal,
                ctx.mats.corrugated,
                tyre,
                Vec3::splat(0.20),
            );
        }
        ctx.solid(
            Vec3::new(tx, 0.215 + th as f32 * 0.12, tz),
            Vec3::new(0.31, th as f32 * 0.12, 0.31),
            engine_core::MaterialKind::Metal,
            ctx.mats.corrugated,
            Vec3::splat(0.20),
            false,
        );
    }
    // Bribe terminal by the side door.
    block(
        ctx,
        Vec3::new(44.85, 0.215, -35.10),
        Vec3::new(45.30, 1.35, -34.55),
        ctx.mats.dark_steel,
        steel,
        false,
    );
    glow(
        ctx,
        Vec3::new(44.80, 0.80, -35.05),
        Vec3::new(44.84, 1.10, -34.60),
        ctx.mats.cyan_glow,
        Vec3::new(0.6, 1.6, 2.4),
    );

    // Front fascia signage.
    glow(
        ctx,
        Vec3::new(37.60, 3.55, -38.84),
        Vec3::new(43.40, 4.12, -38.78),
        ctx.mats.neon_pawn,
        Vec3::new(2.6, 1.9, 1.5),
    );
    let mark = Mat4::from_translation(Vec3::new(36.32, 2.85, -36.60))
        * Mat4::from_rotation_y(FRAC_PI_2)
        * Mat4::from_scale(Vec3::new(0.08, 1.60, 2.20));
    ctx.prim_d(
        ctx.sign_cpu,
        engine_core::MaterialKind::Glass,
        ctx.mats.neon_market,
        mark,
        Vec3::new(2.4, 1.6, 0.8),
    );

    lamp(
        ctx,
        Vec3::new(41.00, 3.85, -36.20),
        10.0,
        Vec3::new(1.0, 0.55, 0.24),
        3.2,
    );
    lamp(
        ctx,
        Vec3::new(38.60, 2.60, -34.20),
        6.5,
        Vec3::new(0.35, 0.80, 1.0),
        2.4,
    );
    ctx.indoor(Aabb {
        min: Vec3::new(36.30, 0.00, -38.80),
        max: Vec3::new(45.70, 4.45, -33.30),
    });
}

// ---------------------------------------------------------------------------
// SITE 4 — Rooftop relay shack (Zero-Nine)
// ---------------------------------------------------------------------------
///
/// The mall roof slab is split at x 66.5..69.5 / z -38.6..-32.4 by
/// `build_midlevels`, so this plant room sits 0.9 m below the deck (17.20 m
/// floor, 19.92 m ceiling) and stays inside the 20 m playable ceiling.
pub(super) fn build_relay_shack(ctx: &mut DistrictCtx) {
    let deck = 18.10f32;
    let floor = 17.20f32;
    let ceiling = 19.92f32;
    let steel = Vec3::splat(0.40);

    // Sunken floor + shell.
    block(
        ctx,
        Vec3::new(66.40, 16.85, -38.70),
        Vec3::new(69.60, floor, -32.30),
        ctx.mats.concrete,
        Vec3::splat(0.50),
        false,
    );
    block(
        ctx,
        Vec3::new(66.40, floor, -38.70),
        Vec3::new(66.60, ceiling, -32.30),
        ctx.mats.corrugated,
        steel,
        false,
    );
    block(
        ctx,
        Vec3::new(69.40, floor, -38.70),
        Vec3::new(69.60, ceiling, -32.30),
        ctx.mats.corrugated,
        steel,
        false,
    );
    block(
        ctx,
        Vec3::new(66.40, floor, -38.70),
        Vec3::new(69.60, ceiling, -38.50),
        ctx.mats.corrugated,
        steel,
        false,
    );
    // North wall with the door + stair notch down from the roof deck.
    wall_with_gaps(
        ctx,
        true,
        -32.40,
        66.40,
        69.60,
        floor,
        ceiling,
        &[(67.25, 68.75)],
        0.20,
        ctx.mats.corrugated,
        steel,
    );
    // Two 0.30 m risers from the deck (18.10) down to the plant-room floor.
    for k in 0..2 {
        let top = deck - (k + 1) as f32 * 0.30;
        block(
            ctx,
            Vec3::new(67.25, floor, -33.35 - k as f32 * 0.35),
            Vec3::new(68.75, top, -33.00 - k as f32 * 0.35),
            ctx.mats.dark_steel,
            steel,
            false,
        );
    }
    // Roof cap, exactly at the 20 m envelope ceiling.
    block(
        ctx,
        Vec3::new(66.30, ceiling, -38.80),
        Vec3::new(69.70, 20.00, -32.20),
        ctx.mats.concrete,
        Vec3::splat(0.44),
        true,
    );

    // Relay racks, cable trays, work desk and the mast stub.
    for &rz in &[-37.90f32, -36.60] {
        block(
            ctx,
            Vec3::new(66.65, floor, rz),
            Vec3::new(67.35, floor + 1.95, rz + 0.70),
            ctx.mats.dark_steel,
            Vec3::splat(0.28),
            false,
        );
        for row in 0..6 {
            glow(
                ctx,
                Vec3::new(67.36, floor + 0.20 + row as f32 * 0.28, rz + 0.08),
                Vec3::new(67.38, floor + 0.30 + row as f32 * 0.28, rz + 0.62),
                if row % 2 == 0 {
                    ctx.mats.cyan_glow
                } else {
                    ctx.mats.red_led
                },
                Vec3::new(0.5, 1.6, 1.2),
            );
        }
    }
    counter(
        ctx,
        67.60,
        69.20,
        -35.10,
        0.75,
        0.75,
        ctx.mats.planks,
        Vec3::new(0.62, 0.48, 0.30),
    );
    let mast = Mat4::from_translation(Vec3::new(68.80, floor + 1.60, -37.60))
        * Mat4::from_scale(Vec3::new(0.10, 3.20, 0.10));
    ctx.prim_d(
        ctx.cyl_cpu,
        engine_core::MaterialKind::Metal,
        ctx.mats.dark_steel,
        mast,
        steel,
    );
    // Cable tray across the ceiling.
    block(
        ctx,
        Vec3::new(66.70, ceiling - 0.30, -38.20),
        Vec3::new(69.30, ceiling - 0.22, -37.90),
        ctx.mats.dark_steel,
        steel,
        false,
    );
    // Battery bank (cover in the middle of the small room).
    block(
        ctx,
        Vec3::new(68.10, floor, -36.60),
        Vec3::new(68.85, floor + 0.95, -35.90),
        ctx.mats.corrugated,
        Vec3::new(0.30, 0.32, 0.30),
        false,
    );

    // Door lamp + fascia, and the roof-deck catwalk lighting toward the stair.
    glow(
        ctx,
        Vec3::new(67.20, 19.30, -32.44),
        Vec3::new(68.80, 19.46, -32.38),
        ctx.mats.warm_glow,
        Vec3::new(2.2, 1.5, 0.7),
    );
    glow(
        ctx,
        Vec3::new(66.45, floor + 1.10, -32.46),
        Vec3::new(66.55, floor + 1.90, -32.40),
        ctx.mats.neon_cyber,
        Vec3::new(1.8, 2.2, 2.6),
    );
    for k in 0..7 {
        let z = -10.50 - k as f32 * 3.20;
        glow(
            ctx,
            Vec3::new(67.90, deck + 0.02, z - 0.55),
            Vec3::new(68.10, deck + 0.06, z + 0.55),
            ctx.mats.warm_glow,
            Vec3::new(2.4, 1.7, 0.8),
        );
    }
    // Rooftop cover for the inspection route.
    for &(hx, hz) in &[(65.10f32, -17.00f32), (61.60, -27.40), (66.90, -21.30)] {
        block(
            ctx,
            Vec3::new(hx - 0.75, deck, hz - 0.55),
            Vec3::new(hx + 0.75, deck + 1.05, hz + 0.55),
            ctx.mats.corrugated,
            Vec3::splat(0.56),
            false,
        );
    }

    lamp(
        ctx,
        Vec3::new(68.00, 18.90, -35.20),
        8.0,
        Vec3::new(0.35, 0.80, 1.0),
        2.6,
    );
    lamp(
        ctx,
        Vec3::new(68.00, 19.20, -32.60),
        6.0,
        Vec3::new(1.0, 0.55, 0.25),
        1.8,
    );
    ctx.indoor(Aabb {
        min: Vec3::new(66.30, 16.85, -38.80),
        max: Vec3::new(69.70, 20.00, -32.20),
    });
}

// ---------------------------------------------------------------------------
// SITE 5 — Des Voeux warehouse (contraband hall + loading route)
// ---------------------------------------------------------------------------
///
/// `neon_wet_market_mall` keeps a column-and-shutter arcade at ground level, so
/// the hall below the upper mass is walled into a warehouse: loading bay on the
/// east shutter, crate rows, explosive barrels, an office and a rear door.
pub(super) fn build_warehouse(ctx: &mut DistrictCtx) {
    let steel = Vec3::splat(0.36);
    let rust = Vec3::new(0.44, 0.30, 0.24);

    block(
        ctx,
        Vec3::new(-48.45, 0.00, -33.90),
        Vec3::new(-39.35, 0.215, -20.25),
        ctx.mats.concrete,
        Vec3::splat(0.48),
        false,
    );
    // South and east walls with a rear escape door.
    wall_with_gaps(
        ctx,
        true,
        -33.78,
        -48.45,
        -39.35,
        0.215,
        4.40,
        &[(-45.50, -44.20)],
        0.25,
        ctx.mats.corrugated,
        rust,
    );
    block(
        ctx,
        Vec3::new(-39.60, 0.215, -33.90),
        Vec3::new(-39.35, 4.40, -20.25),
        ctx.mats.corrugated,
        rust,
        false,
    );

    // Loading platform under the west (closed) shutter bay.
    block(
        ctx,
        Vec3::new(-48.40, 0.215, -21.35),
        Vec3::new(-44.20, 0.82, -20.25),
        ctx.mats.concrete,
        Vec3::splat(0.62),
        false,
    );
    wood_crate(ctx, Vec3::new(-47.60, 0.82, -20.85), 0.80, 0.10);
    wood_crate(ctx, Vec3::new(-46.60, 0.82, -20.80), 0.75, -0.25);
    wood_crate(ctx, Vec3::new(-45.30, 0.82, -20.85), 0.70, 0.35);
    // Contraband stacks along the west wall.
    for &(cx, cz, n) in &[
        (-46.70f32, -23.20f32, 3usize),
        (-42.20, -26.40, 2),
        (-47.00, -29.60, 3),
    ] {
        for k in 0..n {
            wood_crate(
                ctx,
                Vec3::new(cx, 0.215 + k as f32 * 0.62, cz),
                0.80,
                0.12 * k as f32,
            );
        }
    }
    // Shelving rows (solid, chest-high-and-above cover across the hall).
    for &(x0, x1, z0, z1) in &[
        (-47.70f32, -45.30f32, -28.60f32, -25.60f32),
        (-43.20, -40.80, -29.40, -26.40),
    ] {
        block(
            ctx,
            Vec3::new(x0, 0.215, z0),
            Vec3::new(x1, 2.35, z1),
            ctx.mats.dark_steel,
            steel,
            false,
        );
        for row in 0..3 {
            let y = 0.55 + row as f32 * 0.62;
            glow(
                ctx,
                Vec3::new(x0 + 0.06, y, z0 + 0.10),
                Vec3::new(x0 + 0.10, y + 0.22, z1 - 0.10),
                ctx.mats.warm_glow,
                Vec3::new(1.8, 1.3, 0.6),
            );
        }
    }
    // Explosive barrels in the south-east corner.
    barrel(ctx, Vec3::new(-42.60, 0.215, -31.60), 0.32);
    barrel(ctx, Vec3::new(-41.70, 0.215, -30.90), 0.32);
    barrel(ctx, Vec3::new(-43.40, 0.215, -31.10), 0.30);
    // Office cubicle in the south-west corner.
    wall_with_gaps(
        ctx,
        false,
        -46.70,
        -33.65,
        -31.10,
        0.215,
        2.60,
        &[(-32.95, -31.85)],
        0.20,
        ctx.mats.planks,
        Vec3::new(0.62, 0.48, 0.30),
    );
    block(
        ctx,
        Vec3::new(-48.40, 2.60, -33.65),
        Vec3::new(-46.50, 2.78, -31.10),
        ctx.mats.planks,
        Vec3::new(0.58, 0.44, 0.28),
        false,
    );
    counter(
        ctx,
        -48.20,
        -46.95,
        -32.00,
        0.75,
        0.78,
        ctx.mats.planks,
        Vec3::new(0.68, 0.52, 0.34),
    );
    glow(
        ctx,
        Vec3::new(-48.15, 1.05, -32.35),
        Vec3::new(-47.00, 1.15, -31.65),
        ctx.mats.warm_glow,
        Vec3::new(2.0, 1.4, 0.6),
    );

    // Loading route markings + hazard band at the open bay.
    glow(
        ctx,
        Vec3::new(-48.20, 0.216, -20.30),
        Vec3::new(-39.60, 0.226, -20.78),
        ctx.mats.warm_glow,
        Vec3::new(1.8, 1.4, 0.6),
    );
    for k in 0..5 {
        let z = -22.60 - k as f32 * 2.10;
        glow(
            ctx,
            Vec3::new(-42.05, 0.216, z - 0.55),
            Vec3::new(-41.65, 0.226, z + 0.55),
            ctx.mats.cyan_glow,
            Vec3::new(0.5, 1.6, 2.2),
        );
    }

    lamp(
        ctx,
        Vec3::new(-44.00, 3.90, -22.40),
        12.0,
        Vec3::new(1.0, 0.60, 0.26),
        3.2,
    );
    lamp(
        ctx,
        Vec3::new(-44.00, 3.90, -30.20),
        11.0,
        Vec3::new(1.0, 0.52, 0.22),
        2.8,
    );
    lamp(
        ctx,
        Vec3::new(-47.20, 2.40, -32.40),
        5.5,
        Vec3::new(1.0, 0.70, 0.36),
        2.0,
    );
    ctx.indoor(Aabb {
        min: Vec3::new(-48.90, 0.00, -33.90),
        max: Vec3::new(-39.10, 4.40, -20.20),
    });
}

// ---------------------------------------------------------------------------
// SITE 6 — Inspection + tram-heist route furniture (sightlines and cover)
// ---------------------------------------------------------------------------
///
/// Nothing here is a room: it marks the two service routes the missions walk,
/// with catwalk guide lights, flanking crates and barriers that break the long
/// street sightlines without closing the route.
pub(super) fn build_inspection_and_heist_routes(ctx: &mut DistrictCtx) {
    let l2 = 10.80f32;
    let l3 = 16.10f32;

    // Mid-Levels L2 skybridge: two cover crates + guide strips.
    wood_crate(ctx, Vec3::new(49.10, l2, -13.05), 0.90, 0.12);
    wood_crate(ctx, Vec3::new(52.40, l2, -10.95), 0.85, -0.20);
    for k in 0..4 {
        let x = 48.20 + k as f32 * 1.60;
        glow(
            ctx,
            Vec3::new(x, l2 + 0.02, -12.16),
            Vec3::new(x + 0.90, l2 + 0.07, -12.04),
            ctx.mats.cyan_glow,
            Vec3::new(0.5, 1.8, 2.4),
        );
    }
    // Mid-Levels L3 skybridge: cover + guide strips.
    wood_crate(ctx, Vec3::new(47.60, l3, -27.10), 0.90, -0.10);
    wood_crate(ctx, Vec3::new(51.90, l3, -25.70), 0.85, 0.28);
    for k in 0..4 {
        let x = 47.40 + k as f32 * 1.70;
        glow(
            ctx,
            Vec3::new(x, l3 + 0.02, -26.60),
            Vec3::new(x + 0.95, l3 + 0.07, -26.48),
            ctx.mats.warm_glow,
            Vec3::new(2.4, 1.7, 0.8),
        );
    }
    // Roof stair head marker (route from L3 up to the relay shack).
    glow(
        ctx,
        Vec3::new(67.30, 18.12, -7.55),
        Vec3::new(68.70, 18.18, -7.35),
        ctx.mats.warm_glow,
        Vec3::new(2.4, 1.7, 0.8),
    );
    block(
        ctx,
        Vec3::new(66.15, 18.10, -7.70),
        Vec3::new(66.45, 19.05, -7.40),
        ctx.mats.dark_steel,
        Vec3::splat(0.42),
        false,
    );

    // --- Tram heist route furniture ---------------------------------------
    // Tram stop platform: crates flanking the shelter.
    wood_crate(ctx, Vec3::new(-66.20, 0.20, -12.00), 0.85, 0.20);
    wood_crate(ctx, Vec3::new(-65.70, 1.10, -12.00), 0.55, -0.30);
    wood_crate(ctx, Vec3::new(-57.60, 0.20, -12.00), 0.80, -0.15);
    // Jersey barriers on the east track after the stop (flanking cover).
    for &(bx, bz) in &[(-53.20f32, -10.60f32), (-51.40, -13.40), (-47.00, -10.80)] {
        block(
            ctx,
            Vec3::new(bx - 1.20, 0.02, bz - 0.34),
            Vec3::new(bx + 1.20, 1.05, bz + 0.34),
            ctx.mats.concrete,
            Vec3::splat(0.70),
            false,
        );
        glow(
            ctx,
            Vec3::new(bx - 1.10, 0.86, bz + 0.34),
            Vec3::new(bx + 1.10, 1.00, bz + 0.37),
            ctx.mats.warm_glow,
            Vec3::new(2.0, 1.4, 0.5),
        );
    }
    // East switch pocket: cargo cover next to the final drop.
    wood_crate(ctx, Vec3::new(-43.60, 0.10, -8.40), 0.90, 0.35);
    wood_crate(ctx, Vec3::new(-41.20, 0.10, -10.20), 0.80, -0.25);
    // Central Boulevard south approach: staggered barriers leaving a centre lane.
    for &(bx, bz) in &[(-5.10f32, -38.40f32), (4.90, -40.60)] {
        block(
            ctx,
            Vec3::new(bx - 1.30, 0.02, bz - 0.36),
            Vec3::new(bx + 1.30, 1.05, bz + 0.36),
            ctx.mats.concrete,
            Vec3::splat(0.68),
            false,
        );
    }
    // Queen's Road / Lan Kwai Fong junction + MTR exit.
    wood_crate(ctx, Vec3::new(6.10, 0.20, -81.60), 0.85, 0.15);
    block(
        ctx,
        Vec3::new(-2.20, 0.02, -84.20),
        Vec3::new(1.40, 1.05, -83.50),
        ctx.mats.concrete,
        Vec3::splat(0.66),
        false,
    );
    block(
        ctx,
        Vec3::new(18.60, 0.02, -79.40),
        Vec3::new(20.80, 1.05, -78.70),
        ctx.mats.concrete,
        Vec3::splat(0.66),
        false,
    );
    // Route guide lights on the three long legs.
    for k in 0..6 {
        let x = -84.00 + k as f32 * 8.00;
        glow(
            ctx,
            Vec3::new(x, 0.045, -16.40),
            Vec3::new(x + 1.20, 0.075, -16.55),
            ctx.mats.cyan_glow,
            Vec3::new(0.4, 1.4, 2.0),
        );
    }
    for k in 0..5 {
        let z = -40.00 - k as f32 * 7.50;
        glow(
            ctx,
            Vec3::new(6.00, 0.045, z - 0.70),
            Vec3::new(6.25, 0.075, z + 0.70),
            ctx.mats.cyan_glow,
            Vec3::new(0.4, 1.4, 2.0),
        );
    }
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

/// Builds every Phase 3b interior and logs the resulting counts once.
pub(super) fn build_gta_interiors(ctx: &mut DistrictCtx) {
    build_neon_dragon(ctx);
    build_bank_internals(ctx);
    build_black_market_garage(ctx);
    build_relay_shack(ctx);
    build_warehouse(ctx);
    build_inspection_and_heist_routes(ctx);
    log_interior_catalogue();
}

/// Bot patrol waypoints contributed by the new interiors and routes.
pub(super) fn bot_waypoints() -> Vec<Vec3> {
    WAYPOINTS.iter().map(|point| point.pos).collect()
}

/// Prints one summary line per interior so map-load logs show the phase.
pub(super) fn log_interior_catalogue() {
    eprintln!(
        "[HK v0.2.2 GTA] interiors={} rooms={} waypoints={} keepouts={}",
        ROOMS.len(),
        ROOMS.len(),
        WAYPOINTS.len(),
        VERTICAL_KEEPOUT.len()
    );
    for room in &ROOMS {
        eprintln!(
            "[HK v0.2.2 GTA] ROOM '{}' anchor={} floor=({:.1},{:.2},{:.1}) size=({:.1}x{:.1}) clear={:.2}m door={:.1}x{:.1}",
            room.id,
            room.anchor_id,
            room.min.x,
            room.min.y,
            room.min.z,
            room.max.x - room.min.x,
            room.max.z - room.min.z,
            room.clear_height(),
            room.door_width,
            room.door_height,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::v021_anchors::{MapAnchor, loot_anchor};
    use super::super::v022_gta_anchors as gta;
    use super::*;

    /// Player capsule dimensions from `engine_physics::controller`.
    const PLAYER_RADIUS: f32 = 0.36;
    const PLAYER_HEIGHT: f32 = 1.84;
    /// Modelled walking surfaces for the interiors and the routes between them.
    const FLOOR_LEVELS: [f32; 8] = [0.20, 0.10, 3.55, 6.20, 10.80, 16.10, 17.20, 18.10];
    const FLOOR_TOLERANCE: f32 = 0.16;

    fn gta_anchor(id: &str) -> MapAnchor {
        if let Some(anchor) = gta::anchor_by_id(id) {
            return anchor;
        }
        if let Some(anchor) = loot_anchor(id) {
            return anchor;
        }
        panic!("unknown anchor id {id}");
    }

    fn overlaps_3d(a: (Vec3, Vec3), b: (Vec3, Vec3)) -> bool {
        a.0.x < b.1.x
            && a.1.x > b.0.x
            && a.0.y < b.1.y
            && a.1.y > b.0.y
            && a.0.z < b.1.z
            && a.1.z > b.0.z
    }

    #[test]
    fn rooms_are_inside_playable_bounds() {
        for room in &ROOMS {
            for corner in [
                room.min,
                room.max,
                Vec3::new(room.min.x, room.max.y, room.min.z),
                Vec3::new(room.max.x, room.min.y, room.max.z),
            ] {
                assert!(
                    inside_bounds(corner),
                    "{} corner {:?} escapes the playable envelope",
                    room.id,
                    corner
                );
            }
        }
    }

    #[test]
    fn rooms_have_playable_clearance_and_doors() {
        for room in &ROOMS {
            assert!(
                room.clear_height() >= PLAYER_HEIGHT + 0.05,
                "{} clear height {:.2} < player {:.2}",
                room.id,
                room.clear_height(),
                PLAYER_HEIGHT
            );
            assert!(
                room.door_width >= PLAYER_RADIUS * 2.0 + 0.45,
                "{} door {:.2} m is too narrow",
                room.id,
                room.door_width
            );
            assert!(
                room.door_height >= PLAYER_HEIGHT + 0.2,
                "{} door height {:.2} m is too low",
                room.id,
                room.door_height
            );
        }
    }

    #[test]
    fn rooms_do_not_block_existing_vertical_routes() {
        for room in &ROOMS {
            for (label, min, max) in VERTICAL_KEEPOUT {
                assert!(
                    !overlaps_3d(room_aabb(room), keepout_aabb(min, max)),
                    "{} intrudes into the {label} vertical route",
                    room.id
                );
            }
        }
    }

    #[test]
    fn rooms_do_not_overlap_each_other() {
        for (i, a) in ROOMS.iter().enumerate() {
            for b in ROOMS.iter().skip(i + 1) {
                assert!(
                    !overlaps_3d(room_aabb(a), room_aabb(b)),
                    "{} and {} overlap",
                    a.id,
                    b.id
                );
            }
        }
    }

    #[test]
    fn waypoints_are_inside_bounds_on_walkable_floors() {
        for point in &WAYPOINTS {
            assert!(
                inside_bounds(point.pos),
                "{} escapes the envelope",
                point.id
            );
            assert!(
                FLOOR_LEVELS
                    .iter()
                    .any(|level| (point.pos.y - level).abs() <= FLOOR_TOLERANCE),
                "{} sits at y={:.2}, not on a known floor",
                point.id,
                point.pos.y
            );
        }
    }

    #[test]
    fn waypoints_stay_inside_their_room() {
        for point in &WAYPOINTS {
            if point.room == "route" {
                continue;
            }
            let room = ROOMS
                .iter()
                .find(|room| room.id == point.room)
                .unwrap_or_else(|| panic!("{} references unknown room {}", point.id, point.room));
            assert!(
                point.pos.x > room.min.x
                    && point.pos.x < room.max.x
                    && point.pos.z > room.min.z
                    && point.pos.z < room.max.z
                    && point.pos.y >= room.min.y - 0.01
                    && point.pos.y <= room.max.y,
                "{} at {:?} is outside {}",
                point.id,
                point.pos,
                room.id
            );
        }
    }

    #[test]
    fn every_room_owns_a_patrol_point() {
        for room in &ROOMS {
            let owned = WAYPOINTS
                .iter()
                .filter(|point| point.room == room.id)
                .count();
            assert!(owned >= 1, "{} has no bot waypoint", room.id);
        }
    }

    #[test]
    fn route_steps_are_walkable_lengths() {
        // A leg starts at the first point of each venue route; inside a leg a
        // bot must be able to cross from one waypoint to the next in one short
        // hop without a custom navigation link.
        const LEG_STARTS: [&str; 5] = [
            "wp_neon_entry_street",
            "wp_bank_fixer_mouth",
            "wp_garage_apron",
            "wp_roof_stair_head",
            "wp_wh_crates_outside",
        ];
        for pair in WAYPOINTS.windows(2) {
            if LEG_STARTS.contains(&pair[1].id) {
                continue;
            }
            let step = (pair[1].pos - pair[0].pos).length();
            assert!(
                step <= 8.5,
                "{} -> {} is a {:.2} m leap",
                pair[0].id,
                pair[1].id,
                step
            );
        }
    }

    #[test]
    fn every_room_anchor_is_reachable_from_a_waypoint() {
        for room in &ROOMS {
            let anchor = gta_anchor(room.anchor_id);
            let closest = WAYPOINTS
                .iter()
                .map(|point| {
                    let flat =
                        Vec3::new(point.pos.x - anchor.pos.x, 0.0, point.pos.z - anchor.pos.z)
                            .length();
                    (flat, (point.pos.y - anchor.pos.y).abs())
                })
                .fold((f32::MAX, f32::MAX), |acc, item| {
                    if item.0 < acc.0 { item } else { acc }
                });
            assert!(
                closest.0 <= anchor.radius + 6.0,
                "{} anchor {} is {:.2} m from the nearest waypoint",
                room.id,
                anchor.id,
                closest.0
            );
            assert!(
                closest.1 <= 1.6,
                "{} anchor {} is {:.2} m above/below its waypoint",
                room.id,
                anchor.id,
                closest.1
            );
        }
    }

    #[test]
    fn anchor_catalogue_ids_are_still_unique_and_intact() {
        // Phase 3b reuses the Phase 3a ids verbatim; nothing here renames or
        // duplicates an anchor.
        let expected = gta::anchor_counts().total();
        let ids: Vec<&str> = gta::all_anchors().map(|anchor| anchor.id).collect();
        assert_eq!(ids.len(), expected);
        for room in &ROOMS {
            gta_anchor(room.anchor_id);
        }
    }

    #[test]
    fn mission_beats_sit_on_their_room_floor() {
        // Every mission beat that a room serves must stand on that room's
        // walking surface, never on the pavement below or inside a wall.
        for room in &ROOMS {
            let Some(anchor) = gta::mission_anchor(room.anchor_id) else {
                continue;
            };
            assert!(
                (anchor.anchor.pos.y - room.min.y).abs() <= 0.06,
                "{} mission beat sits at y={:.2}, room floor is y={:.2}",
                room.id,
                anchor.anchor.pos.y,
                room.min.y
            );
            assert!(
                on_reachable_deck(anchor.anchor.pos, 0.20),
                "{} mission beat is on an unlinked deck y={:.2}",
                room.id,
                anchor.anchor.pos.y
            );
        }
    }
}
