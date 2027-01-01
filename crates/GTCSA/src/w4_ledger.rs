#![allow(dead_code)]

use glam::Vec3;

use crate::modes::MissionId;

/// Ledger schema revision: v2 = Wave 1 inventory + surface-qualified rows.
pub const LEDGER_VERSION: u32 = 2;

/// A walkable deck a binding can live on.
///
/// `deck_y` is the authored walking height (feet height) of that deck. It is
/// never inferred from `MapAnchor::layer`, which is catalogue metadata and
/// falls back to `0` inside the world compiler — that fallback is exactly
/// the "flat ground" behaviour a rebinding record must not rely on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub id: &'static str,
    pub deck_y: f32,
    pub venue: &'static str,
}

pub const SURFACES: &[Surface] = &[
    Surface {
        id: "street_des_voeux",
        deck_y: 0.20,
        venue: "Des Voeux Road Central",
    },
    Surface {
        id: "tramway_des_voeux",
        deck_y: 0.10,
        venue: "Des Voeux tramway",
    },
    Surface {
        id: "lkf_lane",
        deck_y: 0.20,
        venue: "Lan Kwai Fong lane",
    },
    Surface {
        id: "lkf_terrace",
        deck_y: 6.20,
        venue: "Lan Kwai Fong terrace",
    },
    Surface {
        id: "midlevels_l2",
        deck_y: 10.95,
        venue: "Mid-Levels L2 mall deck",
    },
    Surface {
        id: "midlevels_l3",
        deck_y: 16.25,
        venue: "Mid-Levels L3 expressway deck",
    },
    Surface {
        id: "midlevels_roof",
        deck_y: 18.10,
        venue: "Mid-Levels mall roof",
    },
    Surface {
        id: "neon_dragon_ground",
        deck_y: 0.20,
        venue: "Neon Dragon ground floor",
    },
    Surface {
        id: "neon_dragon_upper",
        deck_y: 3.55,
        venue: "Neon Dragon upper floor",
    },
    Surface {
        id: "bank_lobby",
        deck_y: 0.20,
        venue: "Colonial bank hall",
    },
    Surface {
        id: "bank_vault",
        deck_y: 0.20,
        venue: "Colonial bank vault annex",
    },
    Surface {
        id: "black_market_garage",
        deck_y: 0.20,
        venue: "Black-Market garage",
    },
    Surface {
        id: "relay_shack",
        deck_y: 17.20,
        venue: "Rooftop relay shack",
    },
    Surface {
        id: "des_voeux_warehouse",
        deck_y: 0.20,
        venue: "Des Voeux warehouse",
    },
    Surface {
        id: "mtr_concourse",
        deck_y: 0.25,
        venue: "MTR emergency concourse",
    },
    Surface {
        id: "helipad",
        deck_y: 18.30,
        venue: "Mid-Levels helipad",
    },
];

pub fn surface(id: &str) -> Result<&'static Surface, String> {
    SURFACES
        .iter()
        .find(|surface| surface.id == id)
        .ok_or_else(|| format!("{id}: unknown ledger surface"))
}

/// Vertical + horizontal reach of one interaction, measured from the deck.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gate {
    pub horizontal_m: f32,
    /// How far below the deck a player may stand and still interact.
    pub below_m: f32,
    /// How far above the deck (jump / stair lip) still counts.
    pub above_m: f32,
}

impl Gate {
    /// `[E]` reach of a contract objective marker.
    pub const OBJECTIVE: Gate = Gate {
        horizontal_m: 5.0,
        below_m: 1.4,
        above_m: 2.2,
    };
    /// `[E]` reach of a fixer dialogue trigger (`radius.max(3.0)`).
    pub const NPC: Gate = Gate {
        horizontal_m: 3.0,
        below_m: 1.4,
        above_m: 2.2,
    };

    /// True only when the player's feet are on this deck *and* inside the
    /// horizontal radius. Standing on the deck underneath a stacked marker
    /// fails the vertical test no matter how close the XZ is.
    pub fn admits(self, surface: &Surface, row_pos: Vec3, feet: Vec3) -> bool {
        let dy = feet.y - surface.deck_y;
        if dy < -self.below_m || dy > self.above_m {
            return false;
        }
        let dx = feet.x - row_pos.x;
        let dz = feet.z - row_pos.z;
        dx * dx + dz * dz <= self.horizontal_m * self.horizontal_m
    }
}

/// Row families of ledger v2. Counts are reported per kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LedgerKind {
    MissionStart,
    MissionStage,
    MissionFinish,
    Marker,
    InteractionVolume,
    NpcSpawn,
    CohortOrigin,
    PatrolWaypoint,
    CleanupBound,
    ActiveMission,
    SaveId,
    EditorOverride,
}

impl LedgerKind {
    pub const ALL: [LedgerKind; 12] = [
        LedgerKind::MissionStart,
        LedgerKind::MissionStage,
        LedgerKind::MissionFinish,
        LedgerKind::Marker,
        LedgerKind::InteractionVolume,
        LedgerKind::NpcSpawn,
        LedgerKind::CohortOrigin,
        LedgerKind::PatrolWaypoint,
        LedgerKind::CleanupBound,
        LedgerKind::ActiveMission,
        LedgerKind::SaveId,
        LedgerKind::EditorOverride,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            LedgerKind::MissionStart => "mission_start",
            LedgerKind::MissionStage => "mission_stage",
            LedgerKind::MissionFinish => "mission_finish",
            LedgerKind::Marker => "marker",
            LedgerKind::InteractionVolume => "interaction_volume",
            LedgerKind::NpcSpawn => "npc_spawn",
            LedgerKind::CohortOrigin => "cohort_origin",
            LedgerKind::PatrolWaypoint => "patrol_waypoint",
            LedgerKind::CleanupBound => "cleanup_bound",
            LedgerKind::ActiveMission => "active_mission",
            LedgerKind::SaveId => "save_id",
            LedgerKind::EditorOverride => "editor_override",
        }
    }
}

/// Where a contract is offered: fixer, venue frame and the approach chain.
#[derive(Clone, Copy, Debug)]
pub struct MissionStartRow {
    pub id: &'static str,
    pub mission: MissionId,
    pub fixer_id: &'static str,
    pub venue_id: &'static str,
    pub surface_id: &'static str,
    pub approach: &'static [&'static str],
}

/// One objective stage: anchor id + deck + interaction gate.
#[derive(Clone, Copy, Debug)]
pub struct MissionStageRow {
    pub id: &'static str,
    pub mission: MissionId,
    pub stage: u32,
    pub anchor_id: &'static str,
    pub surface_id: &'static str,
    pub gate: Gate,
    pub label: &'static str,
}

/// Contract completion: where the payout lands and its authored value.
#[derive(Clone, Copy, Debug)]
pub struct MissionFinishRow {
    pub id: &'static str,
    pub mission: MissionId,
    pub anchor_id: &'static str,
    pub surface_id: &'static str,
    pub gate: Gate,
    pub payout_total: i32,
    pub payout_reputation: i32,
}

/// A diegetic marker prop: anchor + local offset + yaw + scale.
#[derive(Clone, Copy, Debug)]
pub struct MarkerRow {
    pub id: &'static str,
    pub anchor_id: &'static str,
    pub item_id: &'static str,
    pub offset: Vec3,
    pub yaw: f32,
    pub scale: f32,
    pub surface_id: &'static str,
}

/// A street-event interaction volume.
#[derive(Clone, Copy, Debug)]
pub struct VolumeRow {
    pub id: &'static str,
    pub anchor_id: &'static str,
    pub event: &'static str,
    pub surface_id: &'static str,
    pub half_extents: Vec3,
}

/// A fixer / NPC spawn with authored facing and a named destination.
#[derive(Clone, Copy, Debug)]
pub struct NpcSpawnRow {
    pub id: &'static str,
    pub npc_id: &'static str,
    pub anchor_id: &'static str,
    pub surface_id: &'static str,
    pub gate: Gate,
    pub facing_yaw: f32,
    pub destination: &'static str,
    pub contract: Option<MissionId>,
}

/// One cohort body inside the formation ring.
#[derive(Clone, Copy, Debug)]
pub struct MemberOffset {
    pub ring: u8,
    pub side: f32,
    pub offset: Vec3,
}

/// A gang cohort origin plus its member formation.
#[derive(Clone, Copy, Debug)]
pub struct CohortRow {
    pub id: &'static str,
    pub faction: &'static str,
    pub anchor_id: &'static str,
    pub surface_id: &'static str,
    pub label: &'static str,
    pub size: u8,
    pub lieutenants: u8,
    pub members: &'static [MemberOffset],
    pub cleanup_id: &'static str,
    pub contract: Option<MissionId>,
}

/// A patrol waypoint (the authored route ring cohorts and bots walk).
#[derive(Clone, Copy, Debug)]
pub struct WaypointRow {
    pub id: &'static str,
    pub surface_id: &'static str,
    pub room: &'static str,
    pub pos: Vec3,
}

/// Where a cohort is dismissed and what the budget is.
#[derive(Clone, Copy, Debug)]
pub struct CleanupRow {
    pub id: &'static str,
    pub cohort_id: &'static str,
    pub activation_radius_m: f32,
    pub nearby_radius_m: f32,
    pub nearby_bot_cap: usize,
    pub base_offset: Vec3,
    pub dismiss_rule: &'static str,
}

/// A contract id that can be active in one session.
#[derive(Clone, Copy, Debug)]
pub struct ActiveMissionRow {
    pub id: &'static str,
    pub mission: MissionId,
    pub wire_id: &'static str,
    pub fixer_id: &'static str,
    pub stages: &'static [&'static str],
}

/// The persisted profile identity (there is no schema version on disk yet).
#[derive(Clone, Copy, Debug)]
pub struct SaveIdRow {
    pub id: &'static str,
    pub path: &'static str,
    pub env_override: &'static str,
    pub format: &'static str,
    pub schema: &'static str,
    pub fields: &'static [&'static str],
}

/// An editor override op the compiled layout applies.
#[derive(Clone, Copy, Debug)]
pub struct OverrideRow {
    pub id: &'static str,
    pub op: &'static str,
    pub kind: &'static str,
    pub archetype: &'static str,
    pub layout_revision: &'static str,
    pub pos: Vec3,
}

const fn member(ring: u8, side: f32, x: f32, y: f32, z: f32) -> MemberOffset {
    MemberOffset {
        ring,
        side,
        offset: Vec3::new(x, y, z),
    }
}

const fn waypoint(
    id: &'static str,
    surface_id: &'static str,
    room: &'static str,
    x: f32,
    y: f32,
    z: f32,
) -> WaypointRow {
    WaypointRow {
        id,
        surface_id,
        room,
        pos: Vec3::new(x, y, z),
    }
}

pub const MISSION_STARTS: &[MissionStartRow] = &[
    MissionStartRow {
        id: "start_neon_shakedown",
        mission: MissionId::NeonShakedown,
        fixer_id: "fixer_auntie_mei",
        venue_id: "lane_lkf_alley",
        surface_id: "lkf_lane",
        approach: &["wp_neon_entry_street"],
    },
    MissionStartRow {
        id: "start_canal_courier",
        mission: MissionId::CanalCourier,
        fixer_id: "fixer_kieran_vance",
        venue_id: "lane_des_voeux_underpass",
        surface_id: "street_des_voeux",
        approach: &["wp_bank_fixer_mouth", "wp_underpass_north"],
    },
    MissionStartRow {
        id: "start_data_cathedral",
        mission: MissionId::DataCathedral,
        fixer_id: "fixer_zero_nine",
        venue_id: "venue_relay_shack",
        surface_id: "relay_shack",
        approach: &["wp_relay_door", "wp_relay_inside"],
    },
    MissionStartRow {
        id: "start_harbour_haul",
        mission: MissionId::HarbourHaul,
        fixer_id: "fixer_big_fai",
        venue_id: "venue_black_market_garage",
        surface_id: "black_market_garage",
        approach: &["wp_garage_apron", "wp_garage_front"],
    },
];

pub const MISSION_STAGES: &[MissionStageRow] = &[
    MissionStageRow {
        id: "stage_neon_shakedown_0",
        mission: MissionId::NeonShakedown,
        stage: 0,
        anchor_id: "mission_neon_dragon_entry",
        surface_id: "lkf_lane",
        gate: Gate::OBJECTIVE,
        label: "FIND THE STALL RUNNER",
    },
    MissionStageRow {
        id: "stage_neon_shakedown_1",
        mission: MissionId::NeonShakedown,
        stage: 1,
        anchor_id: "mission_neon_dragon_cashier",
        surface_id: "neon_dragon_upper",
        gate: Gate::OBJECTIVE,
        label: "COLLECT THE TRIBUTE",
    },
    MissionStageRow {
        id: "stage_neon_shakedown_2",
        mission: MissionId::NeonShakedown,
        stage: 2,
        anchor_id: "mission_tram_heist_mtr_exit",
        surface_id: "mtr_concourse",
        gate: Gate::OBJECTIVE,
        label: "LEAVE TEMPLE STREET",
    },
    MissionStageRow {
        id: "stage_canal_courier_0",
        mission: MissionId::CanalCourier,
        stage: 0,
        anchor_id: "cash_route_armored_pickup",
        surface_id: "tramway_des_voeux",
        gate: Gate::OBJECTIVE,
        label: "TAG THE COURIER",
    },
    MissionStageRow {
        id: "stage_canal_courier_1",
        mission: MissionId::CanalCourier,
        stage: 1,
        anchor_id: "cash_route_tram_stop_transfer",
        surface_id: "tramway_des_voeux",
        gate: Gate::OBJECTIVE,
        label: "CUT THE LEDGER VAN",
    },
    MissionStageRow {
        id: "stage_canal_courier_2",
        mission: MissionId::CanalCourier,
        stage: 2,
        anchor_id: "fixer_kieran_vance",
        surface_id: "street_des_voeux",
        gate: Gate::OBJECTIVE,
        label: "HAND OFF TO KIERAN",
    },
    MissionStageRow {
        id: "stage_data_cathedral_0",
        mission: MissionId::DataCathedral,
        stage: 0,
        anchor_id: "mission_inspection_l2_skybridge",
        surface_id: "midlevels_l2",
        gate: Gate::OBJECTIVE,
        label: "BREACH THE SHRINE",
    },
    MissionStageRow {
        id: "stage_data_cathedral_1",
        mission: MissionId::DataCathedral,
        stage: 1,
        anchor_id: "mission_inspection_l3_skybridge",
        surface_id: "midlevels_l3",
        gate: Gate::OBJECTIVE,
        label: "PULL THE DATA CORE",
    },
    MissionStageRow {
        id: "stage_data_cathedral_2",
        mission: MissionId::DataCathedral,
        stage: 2,
        anchor_id: "mission_inspection_rooftop",
        surface_id: "midlevels_roof",
        gate: Gate::OBJECTIVE,
        label: "WIPE THE CAMERAS",
    },
    MissionStageRow {
        id: "stage_harbour_haul_0",
        mission: MissionId::HarbourHaul,
        stage: 0,
        anchor_id: "mission_warehouse_contraband_crates",
        surface_id: "des_voeux_warehouse",
        gate: Gate::OBJECTIVE,
        label: "OPEN THE CONTAINER",
    },
    MissionStageRow {
        id: "stage_harbour_haul_1",
        mission: MissionId::HarbourHaul,
        stage: 1,
        anchor_id: "mission_warehouse_loading_shutter",
        surface_id: "des_voeux_warehouse",
        gate: Gate::OBJECTIVE,
        label: "LOAD THE CARGO",
    },
    MissionStageRow {
        id: "stage_harbour_haul_2",
        mission: MissionId::HarbourHaul,
        stage: 2,
        anchor_id: "mission_tram_heist_east_switch",
        surface_id: "tramway_des_voeux",
        gate: Gate::OBJECTIVE,
        label: "CLEAR THE DOCKS",
    },
];

pub const MISSION_FINISHES: &[MissionFinishRow] = &[
    MissionFinishRow {
        id: "finish_neon_shakedown",
        mission: MissionId::NeonShakedown,
        anchor_id: "mission_tram_heist_mtr_exit",
        surface_id: "mtr_concourse",
        gate: Gate::OBJECTIVE,
        payout_total: 2_400,
        payout_reputation: 45,
    },
    MissionFinishRow {
        id: "finish_canal_courier",
        mission: MissionId::CanalCourier,
        anchor_id: "fixer_kieran_vance",
        surface_id: "street_des_voeux",
        gate: Gate::OBJECTIVE,
        payout_total: 3_200,
        payout_reputation: 60,
    },
    MissionFinishRow {
        id: "finish_data_cathedral",
        mission: MissionId::DataCathedral,
        anchor_id: "mission_inspection_rooftop",
        surface_id: "midlevels_roof",
        gate: Gate::OBJECTIVE,
        payout_total: 4_600,
        payout_reputation: 90,
    },
    MissionFinishRow {
        id: "finish_harbour_haul",
        mission: MissionId::HarbourHaul,
        anchor_id: "mission_tram_heist_east_switch",
        surface_id: "tramway_des_voeux",
        gate: Gate::OBJECTIVE,
        payout_total: 3_800,
        payout_reputation: 75,
    },
];

/// The 14 diegetic mission markers, mirroring `MISSION_PROPS` row for row.
pub const MARKERS: &[MarkerRow] = &[
    MarkerRow {
        id: "marker_mission_neon_dragon_entry",
        anchor_id: "mission_neon_dragon_entry",
        item_id: "tech_crate_01",
        offset: Vec3::new(1.10, 0.0, 0.40),
        yaw: 0.35,
        scale: 1.0,
        surface_id: "lkf_lane",
    },
    MarkerRow {
        id: "marker_mission_neon_dragon_cashier",
        anchor_id: "mission_neon_dragon_cashier",
        item_id: "intel_crate_01",
        offset: Vec3::new(0.90, 0.0, -0.60),
        yaw: 1.20,
        scale: 1.0,
        surface_id: "neon_dragon_upper",
    },
    MarkerRow {
        id: "marker_mission_inspection_l2_skybridge",
        anchor_id: "mission_inspection_l2_skybridge",
        item_id: "tech_crate_02",
        offset: Vec3::new(0.90, 0.0, -0.80),
        yaw: 0.0,
        scale: 1.0,
        surface_id: "midlevels_l2",
    },
    MarkerRow {
        id: "marker_mission_inspection_l3_skybridge",
        anchor_id: "mission_inspection_l3_skybridge",
        item_id: "tech_crate_02",
        offset: Vec3::new(0.80, 0.0, -0.70),
        yaw: 0.0,
        scale: 1.0,
        surface_id: "midlevels_l3",
    },
    MarkerRow {
        id: "marker_mission_inspection_rooftop",
        anchor_id: "mission_inspection_rooftop",
        item_id: "tech_crate_01",
        offset: Vec3::new(-0.80, 0.0, 0.90),
        yaw: 0.70,
        scale: 1.0,
        surface_id: "midlevels_roof",
    },
    MarkerRow {
        id: "marker_mission_warehouse_contraband_crates",
        anchor_id: "mission_warehouse_contraband_crates",
        item_id: "tech_crate_01",
        offset: Vec3::new(1.80, 0.0, 0.40),
        yaw: 0.20,
        scale: 1.15,
        surface_id: "des_voeux_warehouse",
    },
    MarkerRow {
        id: "marker_mission_warehouse_loading_shutter",
        anchor_id: "mission_warehouse_loading_shutter",
        item_id: "intel_crate_01",
        offset: Vec3::new(-1.40, 0.0, 0.60),
        yaw: 1.90,
        scale: 1.0,
        surface_id: "des_voeux_warehouse",
    },
    MarkerRow {
        id: "marker_mission_tram_heist_tram_stop",
        anchor_id: "mission_tram_heist_tram_stop",
        item_id: "intel_crate_01",
        offset: Vec3::new(1.60, 0.0, 0.80),
        yaw: 0.45,
        scale: 1.0,
        surface_id: "tramway_des_voeux",
    },
    MarkerRow {
        id: "marker_mission_tram_heist_east_switch",
        anchor_id: "mission_tram_heist_east_switch",
        item_id: "tech_crate_02",
        offset: Vec3::new(0.0, 0.0, 1.40),
        yaw: 2.30,
        scale: 1.0,
        surface_id: "tramway_des_voeux",
    },
    MarkerRow {
        id: "marker_mission_tram_heist_lkf_junction",
        anchor_id: "mission_tram_heist_lkf_junction",
        item_id: "tech_crate_01",
        offset: Vec3::new(1.20, 0.0, 0.60),
        yaw: 0.90,
        scale: 1.0,
        surface_id: "lkf_lane",
    },
    MarkerRow {
        id: "marker_mission_tram_heist_mtr_exit",
        anchor_id: "mission_tram_heist_mtr_exit",
        item_id: "intel_crate_01",
        offset: Vec3::new(-1.20, 0.0, 0.50),
        yaw: 0.10,
        scale: 1.0,
        surface_id: "mtr_concourse",
    },
    MarkerRow {
        id: "marker_cash_route_armored_pickup",
        anchor_id: "cash_route_armored_pickup",
        item_id: "intel_crate_01",
        offset: Vec3::new(1.40, 0.0, 0.60),
        yaw: 0.55,
        scale: 1.0,
        surface_id: "tramway_des_voeux",
    },
    MarkerRow {
        id: "marker_cash_route_tram_stop_transfer",
        anchor_id: "cash_route_tram_stop_transfer",
        item_id: "tech_crate_02",
        offset: Vec3::new(-1.20, 0.0, 0.80),
        yaw: 1.40,
        scale: 1.0,
        surface_id: "tramway_des_voeux",
    },
    MarkerRow {
        id: "marker_fixer_kieran_vance",
        anchor_id: "fixer_kieran_vance",
        item_id: "intel_crate_01",
        offset: Vec3::new(1.00, 0.0, 0.50),
        yaw: 0.30,
        scale: 1.0,
        surface_id: "street_des_voeux",
    },
];

pub const VOLUMES: &[VolumeRow] = &[
    VolumeRow {
        id: "volume_event_turf_war_des_voeux_tramway",
        anchor_id: "event_turf_war_des_voeux_tramway",
        event: "turf_war",
        surface_id: "tramway_des_voeux",
        half_extents: Vec3::new(21.0, 3.0, 8.0),
    },
    VolumeRow {
        id: "volume_event_vip_cash_drop_midlevels_plaza",
        anchor_id: "event_vip_cash_drop_midlevels_plaza",
        event: "vip_cash_drop",
        surface_id: "midlevels_l2",
        half_extents: Vec3::new(9.0, 3.0, 3.0),
    },
    VolumeRow {
        id: "volume_event_vip_cash_drop_lkf_terrace",
        anchor_id: "event_vip_cash_drop_lkf_terrace",
        event: "vip_cash_drop",
        surface_id: "lkf_terrace",
        half_extents: Vec3::new(10.0, 3.0, 3.0),
    },
];

/// The four fixers. `facing_yaw` is the body yaw `spawn_gta_fixers` derives
/// from `destination`, authored here so a moved venue keeps a stated facing
/// instead of an implicit one.
pub const NPC_SPAWNS: &[NpcSpawnRow] = &[
    NpcSpawnRow {
        id: "npc_fixer_auntie_mei",
        npc_id: "fixer_auntie_mei",
        anchor_id: "fixer_auntie_mei",
        surface_id: "lkf_lane",
        gate: Gate::NPC,
        facing_yaw: -1.030_661_3,
        destination: "store_7cyber_des_voeux_west",
        contract: Some(MissionId::NeonShakedown),
    },
    NpcSpawnRow {
        id: "npc_fixer_kieran_vance",
        npc_id: "fixer_kieran_vance",
        anchor_id: "fixer_kieran_vance",
        surface_id: "street_des_voeux",
        gate: Gate::NPC,
        facing_yaw: -1.570_796_3,
        destination: "store_7cyber_des_voeux_west",
        contract: Some(MissionId::CanalCourier),
    },
    NpcSpawnRow {
        id: "npc_fixer_zero_nine",
        npc_id: "fixer_zero_nine",
        anchor_id: "fixer_zero_nine",
        surface_id: "midlevels_roof",
        gate: Gate::NPC,
        facing_yaw: -1.477_821_9,
        destination: "store_7cyber_des_voeux_west",
        contract: Some(MissionId::DataCathedral),
    },
    NpcSpawnRow {
        id: "npc_fixer_big_fai",
        npc_id: "fixer_big_fai",
        anchor_id: "fixer_big_fai",
        surface_id: "black_market_garage",
        gate: Gate::NPC,
        facing_yaw: -1.427_164_2,
        destination: "store_7cyber_des_voeux_west",
        contract: Some(MissionId::HarbourHaul),
    },
];

pub const COHORTS: &[CohortRow] = &[
    CohortRow {
        id: "cohort_neon_dragon_den",
        faction: "neon_dragons",
        anchor_id: "mission_neon_dragon_entry",
        surface_id: "neon_dragon_ground",
        label: "NEON DRAGON DEN",
        size: 2,
        lieutenants: 1,
        members: &[
            member(0, 0.0, 1.6, 0.05, 0.4),
            member(1, 0.0, -1.4, 0.05, 1.2),
        ],
        cleanup_id: "cleanup_cohort_neon_dragon_den",
        contract: Some(MissionId::NeonShakedown),
    },
    CohortRow {
        id: "cohort_des_voeux_contraband",
        faction: "kowloon_chrome",
        anchor_id: "mission_warehouse_contraband_crates",
        surface_id: "des_voeux_warehouse",
        label: "DES VOEUX CONTRABAND",
        size: 2,
        lieutenants: 1,
        members: &[
            member(0, 0.0, 1.6, 0.05, 0.4),
            member(1, 0.0, -1.4, 0.05, 1.2),
        ],
        cleanup_id: "cleanup_cohort_des_voeux_contraband",
        contract: Some(MissionId::HarbourHaul),
    },
    CohortRow {
        id: "cohort_l2_skybridge_watch",
        faction: "black_lotus",
        anchor_id: "mission_inspection_l2_skybridge",
        surface_id: "midlevels_l2",
        label: "L2 SKYBRIDGE WATCH",
        size: 1,
        lieutenants: 1,
        members: &[member(0, 0.0, 1.6, 0.05, 0.4)],
        cleanup_id: "cleanup_cohort_l2_skybridge_watch",
        contract: Some(MissionId::DataCathedral),
    },
    CohortRow {
        id: "cohort_rooftop_relay_watch",
        faction: "black_lotus",
        anchor_id: "mission_inspection_rooftop",
        surface_id: "midlevels_roof",
        label: "ROOFTOP RELAY WATCH",
        size: 2,
        lieutenants: 1,
        members: &[
            member(0, 0.0, 1.6, 0.05, 0.4),
            member(1, 0.0, -1.4, 0.05, 1.2),
        ],
        cleanup_id: "cleanup_cohort_rooftop_relay_watch",
        contract: Some(MissionId::DataCathedral),
    },
    CohortRow {
        id: "cohort_ledger_van_crew",
        faction: "kowloon_chrome",
        anchor_id: "cash_route_final_drop",
        surface_id: "tramway_des_voeux",
        label: "LEDGER VAN CREW",
        size: 2,
        lieutenants: 1,
        members: &[
            member(0, 0.0, 1.6, 0.05, 0.4),
            member(1, 0.0, -1.4, 0.05, 1.2),
        ],
        cleanup_id: "cleanup_cohort_ledger_van_crew",
        contract: Some(MissionId::CanalCourier),
    },
    CohortRow {
        id: "cohort_tramway_patrol",
        faction: "neon_dragons",
        anchor_id: "event_turf_war_des_voeux_tramway",
        surface_id: "tramway_des_voeux",
        label: "TRAMWAY PATROL",
        size: 1,
        lieutenants: 0,
        // Turf War stages the Dragons on the `+5.0` pavement side.
        members: &[member(0, 5.0, 6.6, 0.05, 0.4)],
        cleanup_id: "cleanup_cohort_tramway_patrol",
        contract: None,
    },
];

/// The authored patrol ring (mirrors `v022_gta_interiors::WAYPOINTS`; the
/// audit fails if a deck no longer matches the waypoint height).
pub const PATROL_WAYPOINTS: &[WaypointRow] = &[
    waypoint(
        "wp_neon_entry_street",
        "lkf_lane",
        "route",
        12.00,
        0.20,
        -79.60,
    ),
    waypoint(
        "wp_neon_front_door",
        "neon_dragon_ground",
        "neon_dragon_ground",
        12.00,
        0.20,
        -77.40,
    ),
    waypoint(
        "wp_neon_floor_west",
        "neon_dragon_ground",
        "neon_dragon_ground",
        10.60,
        0.20,
        -76.20,
    ),
    waypoint(
        "wp_neon_floor_east",
        "neon_dragon_ground",
        "neon_dragon_ground",
        13.30,
        0.20,
        -76.80,
    ),
    waypoint(
        "wp_neon_backroom_door",
        "neon_dragon_ground",
        "neon_dragon_ground",
        13.20,
        0.20,
        -72.90,
    ),
    waypoint(
        "wp_neon_backroom",
        "neon_dragon_ground",
        "neon_dragon_ground",
        10.80,
        0.20,
        -72.40,
    ),
    waypoint(
        "wp_neon_stair_foot",
        "neon_dragon_ground",
        "neon_dragon_ground",
        14.90,
        0.20,
        -71.90,
    ),
    waypoint(
        "wp_neon_upper_gallery",
        "neon_dragon_upper",
        "neon_dragon_upper",
        12.60,
        3.55,
        -75.20,
    ),
    waypoint(
        "wp_neon_upper_back",
        "neon_dragon_upper",
        "neon_dragon_upper",
        11.20,
        3.55,
        -72.40,
    ),
    waypoint(
        "wp_neon_escape_lane",
        "lkf_lane",
        "route",
        11.00,
        0.20,
        -70.30,
    ),
    waypoint(
        "wp_bank_fixer_mouth",
        "street_des_voeux",
        "route",
        -77.20,
        0.20,
        -18.40,
    ),
    waypoint(
        "wp_underpass_north",
        "street_des_voeux",
        "route",
        -78.50,
        0.20,
        -21.60,
    ),
    waypoint(
        "wp_underpass_mid",
        "street_des_voeux",
        "route",
        -78.50,
        0.20,
        -27.00,
    ),
    waypoint(
        "wp_underpass_yard",
        "street_des_voeux",
        "route",
        -78.50,
        0.20,
        -33.20,
    ),
    waypoint(
        "wp_bank_service_west",
        "street_des_voeux",
        "route",
        -73.00,
        0.20,
        -36.30,
    ),
    waypoint(
        "wp_bank_service_east",
        "street_des_voeux",
        "route",
        -68.00,
        0.20,
        -36.30,
    ),
    waypoint(
        "wp_bank_vault",
        "bank_vault",
        "bank_vault",
        -62.60,
        0.20,
        -36.30,
    ),
    waypoint(
        "wp_bank_vault_door",
        "bank_lobby",
        "bank_lobby",
        -62.70,
        0.20,
        -33.40,
    ),
    waypoint(
        "wp_bank_hall_south",
        "bank_lobby",
        "bank_lobby",
        -62.00,
        0.20,
        -29.20,
    ),
    waypoint(
        "wp_bank_hall_mid",
        "bank_lobby",
        "bank_lobby",
        -62.00,
        0.20,
        -24.00,
    ),
    waypoint(
        "wp_bank_entrance",
        "bank_lobby",
        "bank_lobby",
        -62.00,
        0.20,
        -20.80,
    ),
    waypoint(
        "wp_bank_vault_loot",
        "street_des_voeux",
        "route",
        -62.00,
        0.20,
        -18.60,
    ),
    waypoint(
        "wp_garage_apron",
        "street_des_voeux",
        "route",
        41.00,
        0.20,
        -40.60,
    ),
    waypoint(
        "wp_garage_front",
        "black_market_garage",
        "black_market_garage",
        41.00,
        0.20,
        -37.60,
    ),
    waypoint(
        "wp_garage_bay",
        "black_market_garage",
        "black_market_garage",
        41.00,
        0.20,
        -35.90,
    ),
    waypoint(
        "wp_garage_bench",
        "black_market_garage",
        "black_market_garage",
        38.30,
        0.20,
        -34.30,
    ),
    waypoint(
        "wp_garage_side",
        "black_market_garage",
        "black_market_garage",
        44.40,
        0.20,
        -34.40,
    ),
    waypoint(
        "wp_garage_side_lane",
        "street_des_voeux",
        "route",
        47.20,
        0.20,
        -34.60,
    ),
    waypoint(
        "wp_roof_stair_head",
        "midlevels_roof",
        "route",
        68.00,
        18.10,
        -7.90,
    ),
    waypoint(
        "wp_roof_walk_a",
        "midlevels_roof",
        "route",
        68.00,
        18.10,
        -14.00,
    ),
    waypoint(
        "wp_roof_walk_b",
        "midlevels_roof",
        "route",
        68.00,
        18.10,
        -22.00,
    ),
    waypoint(
        "wp_roof_walk_c",
        "midlevels_roof",
        "route",
        68.00,
        18.10,
        -30.00,
    ),
    waypoint(
        "wp_relay_door",
        "midlevels_roof",
        "route",
        68.00,
        18.10,
        -32.20,
    ),
    waypoint(
        "wp_relay_inside",
        "relay_shack",
        "relay_shack",
        68.00,
        17.20,
        -35.40,
    ),
    waypoint(
        "wp_relay_rack",
        "relay_shack",
        "relay_shack",
        67.20,
        17.20,
        -37.40,
    ),
    waypoint(
        "wp_wh_crates_outside",
        "street_des_voeux",
        "route",
        -44.00,
        0.20,
        -18.20,
    ),
    waypoint(
        "wp_wh_loading_bay",
        "des_voeux_warehouse",
        "des_voeux_warehouse",
        -41.80,
        0.20,
        -21.20,
    ),
    waypoint(
        "wp_wh_hall_mid",
        "des_voeux_warehouse",
        "des_voeux_warehouse",
        -42.40,
        0.20,
        -25.60,
    ),
    waypoint(
        "wp_wh_barrels",
        "des_voeux_warehouse",
        "des_voeux_warehouse",
        -42.00,
        0.20,
        -30.60,
    ),
    waypoint(
        "wp_wh_office",
        "des_voeux_warehouse",
        "des_voeux_warehouse",
        -46.60,
        0.20,
        -32.30,
    ),
    waypoint(
        "wp_wh_rear_door",
        "street_des_voeux",
        "route",
        -44.80,
        0.20,
        -35.20,
    ),
];

pub const CLEANUPS: &[CleanupRow] = &[
    CleanupRow {
        id: "cleanup_cohort_neon_dragon_den",
        cohort_id: "cohort_neon_dragon_den",
        activation_radius_m: 32.0,
        nearby_radius_m: 60.0,
        nearby_bot_cap: 4,
        base_offset: Vec3::new(0.0, 0.0, 1.8),
        dismiss_rule: "retire_cohort + bots alive=false when the cap is exceeded",
    },
    CleanupRow {
        id: "cleanup_cohort_des_voeux_contraband",
        cohort_id: "cohort_des_voeux_contraband",
        activation_radius_m: 32.0,
        nearby_radius_m: 60.0,
        nearby_bot_cap: 4,
        base_offset: Vec3::new(0.0, 0.0, 1.8),
        dismiss_rule: "retire_cohort + bots alive=false when the cap is exceeded",
    },
    CleanupRow {
        id: "cleanup_cohort_l2_skybridge_watch",
        cohort_id: "cohort_l2_skybridge_watch",
        activation_radius_m: 32.0,
        nearby_radius_m: 60.0,
        nearby_bot_cap: 4,
        base_offset: Vec3::new(0.0, 0.0, 1.8),
        dismiss_rule: "retire_cohort + bots alive=false when the cap is exceeded",
    },
    CleanupRow {
        id: "cleanup_cohort_rooftop_relay_watch",
        cohort_id: "cohort_rooftop_relay_watch",
        activation_radius_m: 32.0,
        nearby_radius_m: 60.0,
        nearby_bot_cap: 4,
        base_offset: Vec3::new(0.0, 0.0, 1.8),
        dismiss_rule: "contract guards are never dismissed; other patrols retire first",
    },
    CleanupRow {
        id: "cleanup_cohort_ledger_van_crew",
        cohort_id: "cohort_ledger_van_crew",
        activation_radius_m: 32.0,
        nearby_radius_m: 60.0,
        nearby_bot_cap: 4,
        base_offset: Vec3::new(0.0, 0.0, 1.8),
        dismiss_rule: "retire_cohort + bots alive=false when the cap is exceeded",
    },
    CleanupRow {
        id: "cleanup_cohort_tramway_patrol",
        cohort_id: "cohort_tramway_patrol",
        activation_radius_m: 32.0,
        nearby_radius_m: 60.0,
        nearby_bot_cap: 4,
        base_offset: Vec3::new(0.0, 0.0, 1.8),
        dismiss_rule: "event cohorts despawn with the street event",
    },
];

pub const ACTIVE_MISSIONS: &[ActiveMissionRow] = &[
    ActiveMissionRow {
        id: "active_neon_shakedown",
        mission: MissionId::NeonShakedown,
        wire_id: "neon_shakedown",
        fixer_id: "fixer_auntie_mei",
        stages: &[
            "stage_neon_shakedown_0",
            "stage_neon_shakedown_1",
            "stage_neon_shakedown_2",
        ],
    },
    ActiveMissionRow {
        id: "active_canal_courier",
        mission: MissionId::CanalCourier,
        wire_id: "canal_courier",
        fixer_id: "fixer_kieran_vance",
        stages: &[
            "stage_canal_courier_0",
            "stage_canal_courier_1",
            "stage_canal_courier_2",
        ],
    },
    ActiveMissionRow {
        id: "active_data_cathedral",
        mission: MissionId::DataCathedral,
        wire_id: "data_cathedral",
        fixer_id: "fixer_zero_nine",
        stages: &[
            "stage_data_cathedral_0",
            "stage_data_cathedral_1",
            "stage_data_cathedral_2",
        ],
    },
    ActiveMissionRow {
        id: "active_harbour_haul",
        mission: MissionId::HarbourHaul,
        wire_id: "harbour_haul",
        fixer_id: "fixer_big_fai",
        stages: &[
            "stage_harbour_haul_0",
            "stage_harbour_haul_1",
            "stage_harbour_haul_2",
        ],
    },
];

pub const SAVE_IDS: &[SaveIdRow] = &[SaveIdRow {
    id: "save_gta_profile",
    path: "$HOME/.gtcsa/gta_profile.json",
    env_override: "GTCSA_GTA_SAVE",
    format: "json",
    schema: "v3 (save_schema field + serde defaults)",
    fields: &[
        "appearance",
        "cash",
        "events_claimed",
        "missions_completed",
        "reputation",
        "stash",
        // v0.2.13: one-time "wearables are opt-in" migration marker.
        "wearables_migrated",
    ],
}];

pub const EDITOR_OVERRIDES: &[OverrideRow] = &[OverrideRow {
    id: "lot:0:1:0",
    op: "move",
    kind: "building",
    archetype: "colonial_bank_colonnade",
    layout_revision: "layout-eb792024241a38ee",
    pos: Vec3::new(69.8, 0.0, 167.1),
}];

/// World-compiler ids this slice cannot repair from the gameplay side.
/// Documented, not silently ignored — the W4 merge gate still owes them to
/// `city_chunks/district_plan`, which is outside this lane's write set.
pub const DEFERRED_LEDGER_TARGETS: &[(&str, &str)] = &[
    (
        "v024/slot/des_voeux_bay_0",
        "target retired without an alias (parked slot v023/parked/028)",
    ),
    (
        "v024/stop/sheung_wan_market_junction",
        "target absent from the ledger (city_sheung_wan_market alias)",
    ),
];

// -----------------------------------------------------------------
// Rebinding records
// -----------------------------------------------------------------

/// What kind of authored frame a rebind record anchors against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VenueKind {
    Venue,
    Door,
    Lane,
}

/// An authored local frame: origin + yaw. Local offsets are measured in it,
/// so a district move updates the frame once and every rider follows.
#[derive(Clone, Copy, Debug)]
pub struct Venue {
    pub id: &'static str,
    pub kind: VenueKind,
    pub surface_id: &'static str,
    pub origin: Vec3,
    pub yaw: f32,
}

pub const VENUES: &[Venue] = &[
    Venue {
        id: "venue_neon_dragon_ground",
        kind: VenueKind::Venue,
        surface_id: "neon_dragon_ground",
        origin: Vec3::new(12.70, 0.20, -74.70),
        yaw: 0.0,
    },
    Venue {
        id: "venue_neon_dragon_upper",
        kind: VenueKind::Venue,
        surface_id: "neon_dragon_upper",
        origin: Vec3::new(12.70, 3.55, -74.70),
        yaw: 0.0,
    },
    Venue {
        id: "venue_bank_lobby",
        kind: VenueKind::Venue,
        surface_id: "bank_lobby",
        origin: Vec3::new(-62.00, 0.20, -27.025),
        yaw: 0.0,
    },
    Venue {
        id: "venue_bank_vault",
        kind: VenueKind::Venue,
        surface_id: "bank_vault",
        origin: Vec3::new(-62.50, 0.20, -36.30),
        yaw: 0.0,
    },
    Venue {
        id: "venue_black_market_garage",
        kind: VenueKind::Venue,
        surface_id: "black_market_garage",
        origin: Vec3::new(41.00, 0.20, -36.05),
        yaw: 0.0,
    },
    Venue {
        id: "venue_relay_shack",
        kind: VenueKind::Venue,
        surface_id: "relay_shack",
        origin: Vec3::new(68.00, 17.20, -35.50),
        yaw: 0.0,
    },
    Venue {
        id: "venue_des_voeux_warehouse",
        kind: VenueKind::Venue,
        surface_id: "des_voeux_warehouse",
        origin: Vec3::new(-43.90, 0.20, -26.95),
        yaw: 0.0,
    },
    Venue {
        id: "venue_midlevels_l2_mall",
        kind: VenueKind::Venue,
        surface_id: "midlevels_l2",
        origin: Vec3::new(56.00, 10.95, -30.00),
        yaw: 0.0,
    },
    Venue {
        id: "venue_midlevels_l3_deck",
        kind: VenueKind::Venue,
        surface_id: "midlevels_l3",
        origin: Vec3::new(50.00, 16.25, -20.00),
        yaw: 0.0,
    },
    Venue {
        id: "door_neon_dragon_front",
        kind: VenueKind::Door,
        surface_id: "lkf_lane",
        origin: Vec3::new(12.00, 0.20, -77.40),
        yaw: 0.0,
    },
    Venue {
        id: "door_relay_roof",
        kind: VenueKind::Door,
        surface_id: "midlevels_roof",
        origin: Vec3::new(68.00, 18.10, -32.20),
        yaw: std::f32::consts::PI,
    },
    Venue {
        id: "lane_lkf_alley",
        kind: VenueKind::Lane,
        surface_id: "lkf_lane",
        origin: Vec3::new(12.00, 0.20, -79.60),
        yaw: 0.0,
    },
    Venue {
        id: "lane_des_voeux_underpass",
        kind: VenueKind::Lane,
        surface_id: "street_des_voeux",
        origin: Vec3::new(-78.50, 0.20, -27.00),
        yaw: 0.0,
    },
    Venue {
        id: "lane_des_voeux_tramway",
        kind: VenueKind::Lane,
        surface_id: "tramway_des_voeux",
        origin: Vec3::new(-74.00, 0.10, -14.80),
        yaw: 0.0,
    },
];

/// What the displacement of a record is allowed to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplacementRule {
    /// Position rides the venue frame: `venue.origin + rotate(venue.yaw, offset)`.
    VenueFrame,
    /// Position is pinned by the compiled world ledger row for this id.
    LedgerRow,
    /// Not decided yet. Any rebind attempt is rejected.
    Unauthored,
}

/// How the authored facing is derived and checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FacingRule {
    /// Marker faces the first distinct waypoint of its approach route.
    FacesApproach,
    /// NPC body faces its destination (the runtime spawner formula).
    FacesDestination,
}

/// old id -> venue / door / lane + surface + local offset + facing + route.
///
/// This is the only accepted way to move a gameplay id: the record names
/// the frame that moved, states the offset and facing in that frame, and
/// lists the approach route by id. Resolution is exact-match by `old_id`;
/// there is no "nearest XZ" and no origin fallback.
#[derive(Clone, Copy, Debug)]
pub struct RebindRecord {
    pub old_id: &'static str,
    pub venue_kind: VenueKind,
    pub venue_id: &'static str,
    pub surface_id: &'static str,
    pub local_offset: Vec3,
    pub facing_yaw: f32,
    pub facing_rule: FacingRule,
    pub approach_route: &'static [&'static str],
    pub displacement: DisplacementRule,
}

/// A resolved rebinding.
#[derive(Clone, Copy, Debug)]
pub struct Rebind {
    pub old_id: &'static str,
    pub pos: Vec3,
    pub facing_yaw: f32,
    pub surface: &'static Surface,
    pub approach_route: &'static [&'static str],
}

pub const REBINDS: &[RebindRecord] = &[
    RebindRecord {
        old_id: "mission_neon_dragon_entry",
        venue_kind: VenueKind::Door,
        venue_id: "door_neon_dragon_front",
        surface_id: "lkf_lane",
        local_offset: Vec3::new(0.0, 0.0, -2.0),
        facing_yaw: 3.141_592_7,
        facing_rule: FacingRule::FacesApproach,
        approach_route: &["wp_neon_entry_street"],
        displacement: DisplacementRule::VenueFrame,
    },
    RebindRecord {
        old_id: "mission_neon_dragon_cashier",
        venue_kind: VenueKind::Venue,
        venue_id: "venue_neon_dragon_upper",
        surface_id: "neon_dragon_upper",
        local_offset: Vec3::new(-0.10, 0.0, -0.50),
        facing_yaw: -2.875_340_6,
        facing_rule: FacingRule::FacesApproach,
        approach_route: &[
            "wp_neon_front_door",
            "wp_neon_stair_foot",
            "wp_neon_upper_gallery",
        ],
        displacement: DisplacementRule::VenueFrame,
    },
    RebindRecord {
        old_id: "mission_tram_heist_mtr_exit",
        venue_kind: VenueKind::Lane,
        venue_id: "lane_lkf_alley",
        surface_id: "mtr_concourse",
        local_offset: Vec3::new(4.0, 0.05, 0.6),
        facing_yaw: -1.719_686_3,
        facing_rule: FacingRule::FacesApproach,
        approach_route: &["wp_neon_entry_street"],
        displacement: DisplacementRule::VenueFrame,
    },
    RebindRecord {
        old_id: "cash_route_armored_pickup",
        venue_kind: VenueKind::Lane,
        venue_id: "lane_des_voeux_tramway",
        surface_id: "tramway_des_voeux",
        local_offset: Vec3::new(0.0, 0.0, 0.0),
        facing_yaw: -2.556_991_4,
        facing_rule: FacingRule::FacesApproach,
        approach_route: &["wp_underpass_north"],
        displacement: DisplacementRule::VenueFrame,
    },
    RebindRecord {
        old_id: "cash_route_tram_stop_transfer",
        venue_kind: VenueKind::Lane,
        venue_id: "lane_des_voeux_tramway",
        surface_id: "tramway_des_voeux",
        local_offset: Vec3::new(12.0, 0.10, 2.8),
        facing_yaw: -2.097_739_5,
        facing_rule: FacingRule::FacesApproach,
        approach_route: &["wp_underpass_north", "wp_underpass_mid"],
        displacement: DisplacementRule::VenueFrame,
    },
    RebindRecord {
        old_id: "fixer_kieran_vance",
        venue_kind: VenueKind::Lane,
        venue_id: "lane_des_voeux_underpass",
        surface_id: "street_des_voeux",
        local_offset: Vec3::new(1.3, 0.0, 8.6),
        facing_yaw: -1.570_796_3,
        facing_rule: FacingRule::FacesDestination,
        approach_route: &["wp_bank_fixer_mouth", "wp_underpass_north"],
        displacement: DisplacementRule::VenueFrame,
    },
    RebindRecord {
        old_id: "mission_inspection_l2_skybridge",
        venue_kind: VenueKind::Venue,
        venue_id: "venue_midlevels_l2_mall",
        surface_id: "midlevels_l2",
        local_offset: Vec3::new(-7.0, 0.0, 18.0),
        facing_yaw: 1.358_265_7,
        facing_rule: FacingRule::FacesApproach,
        approach_route: &["wp_roof_stair_head", "wp_roof_walk_a"],
        displacement: DisplacementRule::VenueFrame,
    },
    RebindRecord {
        old_id: "mission_inspection_l3_skybridge",
        venue_kind: VenueKind::Venue,
        venue_id: "venue_midlevels_l3_deck",
        surface_id: "midlevels_l3",
        local_offset: Vec3::new(0.0, 0.0, -6.5),
        facing_yaw: 1.325_817_7,
        facing_rule: FacingRule::FacesApproach,
        approach_route: &["wp_roof_walk_b", "wp_roof_walk_c"],
        displacement: DisplacementRule::VenueFrame,
    },
    RebindRecord {
        old_id: "mission_inspection_rooftop",
        venue_kind: VenueKind::Venue,
        venue_id: "venue_relay_shack",
        surface_id: "midlevels_roof",
        local_offset: Vec3::new(-2.0, 0.9, 4.5),
        facing_yaw: 1.107_148_7,
        facing_rule: FacingRule::FacesApproach,
        approach_route: &["wp_roof_walk_c", "wp_relay_door"],
        displacement: DisplacementRule::VenueFrame,
    },
    RebindRecord {
        old_id: "mission_warehouse_contraband_crates",
        venue_kind: VenueKind::Venue,
        venue_id: "venue_des_voeux_warehouse",
        surface_id: "des_voeux_warehouse",
        local_offset: Vec3::new(-0.10, 0.0, 8.75),
        facing_yaw: 2.508_843_9,
        facing_rule: FacingRule::FacesApproach,
        approach_route: &["wp_wh_crates_outside", "wp_wh_loading_bay"],
        displacement: DisplacementRule::VenueFrame,
    },
    RebindRecord {
        old_id: "mission_warehouse_loading_shutter",
        venue_kind: VenueKind::Venue,
        venue_id: "venue_des_voeux_warehouse",
        surface_id: "des_voeux_warehouse",
        local_offset: Vec3::new(2.40, 0.0, 8.75),
        facing_yaw: -3.041_924,
        facing_rule: FacingRule::FacesApproach,
        approach_route: &["wp_wh_loading_bay", "wp_wh_hall_mid"],
        displacement: DisplacementRule::VenueFrame,
    },
    RebindRecord {
        old_id: "mission_tram_heist_east_switch",
        venue_kind: VenueKind::Lane,
        venue_id: "lane_des_voeux_tramway",
        surface_id: "tramway_des_voeux",
        local_offset: Vec3::new(31.0, 0.0, 5.6),
        facing_yaw: -3.072_472_2,
        facing_rule: FacingRule::FacesApproach,
        approach_route: &["wp_wh_rear_door"],
        displacement: DisplacementRule::VenueFrame,
    },
    RebindRecord {
        old_id: "fixer_auntie_mei",
        venue_kind: VenueKind::Lane,
        venue_id: "lane_lkf_alley",
        surface_id: "lkf_lane",
        local_offset: Vec3::new(11.4, 0.0, -0.8),
        facing_yaw: -1.030_661_3,
        facing_rule: FacingRule::FacesDestination,
        approach_route: &["wp_neon_entry_street"],
        displacement: DisplacementRule::VenueFrame,
    },
    RebindRecord {
        old_id: "fixer_zero_nine",
        venue_kind: VenueKind::Venue,
        venue_id: "venue_relay_shack",
        surface_id: "midlevels_roof",
        local_offset: Vec3::new(0.0, 0.9, 3.3),
        facing_yaw: -1.477_821_9,
        facing_rule: FacingRule::FacesDestination,
        approach_route: &[
            "wp_roof_stair_head",
            "wp_roof_walk_a",
            "wp_roof_walk_b",
            "wp_roof_walk_c",
            "wp_relay_door",
        ],
        displacement: DisplacementRule::VenueFrame,
    },
    RebindRecord {
        old_id: "fixer_big_fai",
        venue_kind: VenueKind::Venue,
        venue_id: "venue_black_market_garage",
        surface_id: "black_market_garage",
        local_offset: Vec3::new(0.0, 0.0, 0.15),
        facing_yaw: -1.427_164_2,
        facing_rule: FacingRule::FacesDestination,
        approach_route: &["wp_garage_apron", "wp_garage_front"],
        displacement: DisplacementRule::VenueFrame,
    },
];

fn rotate_y(yaw: f32, v: Vec3) -> Vec3 {
    let (sin, cos) = yaw.sin_cos();
    Vec3::new(v.x * cos + v.z * sin, v.y, -v.x * sin + v.z * cos)
}

/// Resolves one record. Every failure is an error, never a default.
pub fn resolve_record(record: &RebindRecord) -> Result<Rebind, String> {
    if record.displacement == DisplacementRule::Unauthored {
        return Err(format!(
            "{}: no displacement rule authored; refusing to rebind",
            record.old_id
        ));
    }
    let venue = VENUES
        .iter()
        .find(|venue| venue.id == record.venue_id && venue.kind == record.venue_kind)
        .ok_or_else(|| {
            format!(
                "{}: unknown {:?} venue {}",
                record.old_id, record.venue_kind, record.venue_id
            )
        })?;
    if venue.surface_id != record.surface_id {
        // A frame may serve a deck other than its own only when the
        // authored offset explains the height difference (the rooftop
        // markers ride the sunken relay-shack frame, the MTR exit rides
        // the alley lane). Anything else is a mis-authored record.
        let venue_deck = surface(venue.surface_id)?;
        let record_deck = surface(record.surface_id)?;
        if (venue_deck.deck_y + record.local_offset.y - record_deck.deck_y).abs() > 1.4 {
            return Err(format!(
                "{}: surface {} does not match the {} deck {}",
                record.old_id, record.surface_id, venue.id, venue.surface_id
            ));
        }
    }
    let surface = surface(record.surface_id)?;
    if record.approach_route.is_empty() {
        return Err(format!(
            "{}: empty approach route; a rebind must state how it is reached",
            record.old_id
        ));
    }
    for step in record.approach_route {
        if !PATROL_WAYPOINTS.iter().any(|wp| wp.id == *step) {
            return Err(format!(
                "{}: approach step {step} is not a ledger patrol waypoint",
                record.old_id
            ));
        }
    }
    if !record.local_offset.is_finite() || !record.facing_yaw.is_finite() {
        return Err(format!("{}: non-finite offset or facing", record.old_id));
    }
    let pos = venue.origin + rotate_y(venue.yaw, record.local_offset);
    if !pos.is_finite() {
        return Err(format!(
            "{}: resolved to a non-finite position",
            record.old_id
        ));
    }
    Ok(Rebind {
        old_id: record.old_id,
        pos,
        facing_yaw: venue.yaw + record.facing_yaw,
        surface,
        approach_route: record.approach_route,
    })
}

/// Exact-match rebind. Unknown ids error out: this API has no notion of a
/// "closest" record on purpose.
pub fn rebind(old_id: &str) -> Result<Rebind, String> {
    let record = REBINDS
        .iter()
        .find(|record| record.old_id == old_id)
        .ok_or_else(|| {
            format!("{old_id}: not a ledger id (exact match only, no nearest-XZ rebind)")
        })?;
    resolve_record(record)
}

/// Facing an approach-first record must author: yaw from the row to the
/// first route waypoint that is not co-located with it.
pub fn approach_facing(record: &RebindRecord, pos: Vec3) -> Option<f32> {
    for step in record.approach_route {
        let wp = PATROL_WAYPOINTS.iter().find(|wp| wp.id == *step)?;
        let dx = wp.pos.x - pos.x;
        let dz = wp.pos.z - pos.z;
        if dx * dx + dz * dz >= 0.0025 {
            return Some(dx.atan2(dz));
        }
    }
    None
}

// -----------------------------------------------------------------
// Runtime helpers (no fallbacks)
// -----------------------------------------------------------------

pub fn stage_row(mission: MissionId, stage: u32) -> Option<&'static MissionStageRow> {
    MISSION_STAGES
        .iter()
        .find(|row| row.mission == mission && row.stage == stage)
}

pub fn stage_anchor_id(mission: MissionId, stage: u32) -> Option<&'static str> {
    stage_row(mission, stage).map(|row| row.anchor_id)
}

pub fn fixer_row(index: usize) -> Option<&'static NpcSpawnRow> {
    NPC_SPAWNS.get(index)
}

pub fn fixer_contract(index: usize) -> Option<MissionId> {
    fixer_row(index).and_then(|row| row.contract)
}

/// True when the player is on the objective's own deck and inside its gate.
pub fn objective_reached(mission: MissionId, stage: u32, feet: Vec3) -> bool {
    let Some(row) = stage_row(mission, stage) else {
        return false;
    };
    let (Ok(deck), Some(anchor)) = (
        surface(row.surface_id),
        crate::map_hk_cyberpunk::anchor_by_id(row.anchor_id),
    ) else {
        return false;
    };
    row.gate.admits(deck, anchor.pos, feet)
}

/// True when the player is on the fixer's own deck and inside its gate.
pub fn fixer_reached(index: usize, feet: Vec3) -> bool {
    let Some(row) = fixer_row(index) else {
        return false;
    };
    let (Ok(deck), Some(anchor)) = (
        surface(row.surface_id),
        crate::map_hk_cyberpunk::anchor_by_id(row.anchor_id),
    ) else {
        return false;
    };
    row.gate.admits(deck, anchor.pos, feet)
}

// -----------------------------------------------------------------
// W1 compiled-ID hook
// -----------------------------------------------------------------

/// The result of binding ledger v2 to the W1 compatibility importer.
#[derive(Clone, Debug)]
pub struct CompiledHook {
    /// Every imported stage reproduced the shipped output.
    pub stages_ok: bool,
    /// Ledger waypoints resolved through the imported patrol graph.
    pub patrol_resolved: usize,
    /// Ledger mission anchors resolved through the imported mission table.
    pub mission_resolved: usize,
    /// Saved editor ops resolved through the imported override pass.
    pub editor_resolved: usize,
    /// Ledger anchors that are catalogue-only (not city-chain ids).
    pub catalogue_only: usize,
    pub layout_revision: &'static str,
    pub unresolved: Vec<Unresolved>,
}

impl CompiledHook {
    pub fn ok(&self) -> bool {
        self.stages_ok && self.unresolved.is_empty()
    }
}

/// Binds the ledger to the imported chain instead of to copied digests.
///
/// The importer resolves the IDs the shipped documents publish; the ledger
/// must not quietly disagree with it. Patrol waypoints resolve through the
/// imported patrol graph, `mission_*` anchors through the imported mission
/// table and the saved editor op through the imported override pass. The
/// `cash_route_*`, `fixer_*` and `event_*` anchors are v0.2.2 catalogue rows
/// that the city chain never published, so they are counted as
/// catalogue-only rather than being invented as compiled IDs.
pub fn compiled_hook() -> CompiledHook {
    use crate::metamap::w1_import::{self, ParityKind};

    let chain = w1_import::import();
    let mut unresolved = Vec::new();

    let stages_ok = chain.stages.iter().all(|stage| stage.problems.is_empty());
    for stage in &chain.stages {
        for problem in &stage.problems {
            note(&mut unresolved, stage.stage.id(), problem.clone());
        }
    }

    // Patrol waypoints: every ledger id must resolve in the imported graph.
    let patrol: Vec<&w1_import::ParityRow> = chain.parity.rows_of(ParityKind::Patrol).collect();
    let mut patrol_resolved = 0usize;
    for waypoint in PATROL_WAYPOINTS {
        match patrol.iter().find(|row| row.id == waypoint.id) {
            Some(row) if row.status.is_resolved() => patrol_resolved += 1,
            Some(row) => note(
                &mut unresolved,
                waypoint.id,
                format!("patrol id resolved as {:?}", row.status),
            ),
            None => note(
                &mut unresolved,
                waypoint.id,
                String::from("patrol id missing from the imported chain"),
            ),
        }
    }

    // Mission anchors: only ids the city chain actually publishes.
    let mission: Vec<&w1_import::ParityRow> = chain.parity.rows_of(ParityKind::Mission).collect();
    let mut mission_resolved = 0usize;
    let mut catalogue_only = 0usize;
    let mut seen = std::collections::HashSet::new();
    for row in rows() {
        let Some(anchor_id) = row.anchor_id else {
            continue;
        };
        if !seen.insert(anchor_id) {
            continue;
        }
        match mission.iter().find(|row| row.id == anchor_id) {
            Some(row) if row.status.is_resolved() => mission_resolved += 1,
            Some(row) => note(
                &mut unresolved,
                anchor_id,
                format!("mission id resolved as {:?}", row.status),
            ),
            None => catalogue_only += 1,
        }
    }

    // Saved editor op: same id, same layout revision, no restamp.
    let editor: Vec<&w1_import::ParityRow> = chain.parity.rows_of(ParityKind::Editor).collect();
    let mut editor_resolved = 0usize;
    for row in EDITOR_OVERRIDES {
        match editor.iter().find(|parity| parity.id == row.id) {
            Some(parity) if parity.status.is_resolved() => editor_resolved += 1,
            Some(parity) => note(
                &mut unresolved,
                row.id,
                format!("editor op resolved as {:?}", parity.status),
            ),
            None => note(
                &mut unresolved,
                row.id,
                String::from("editor op missing from the imported chain"),
            ),
        }
        if chain.layout_revision != row.layout_revision {
            note(
                &mut unresolved,
                row.id,
                format!(
                    "layout revision {} vs imported {}",
                    row.layout_revision, chain.layout_revision
                ),
            );
        }
    }
    if chain.overrides.resolved_ops != chain.overrides.ops {
        note(
            &mut unresolved,
            "editor_overrides",
            format!(
                "{} of {} saved ops resolved",
                chain.overrides.resolved_ops, chain.overrides.ops
            ),
        );
    }

    CompiledHook {
        stages_ok,
        patrol_resolved,
        mission_resolved,
        editor_resolved,
        catalogue_only,
        layout_revision: w1_import::LAYOUT_REVISION,
        unresolved,
    }
}

// -----------------------------------------------------------------
// Audit
// -----------------------------------------------------------------

/// One row as the audit sees it, independent of its payload.
#[derive(Clone, Copy, Debug)]
pub struct RowRef {
    pub id: &'static str,
    pub kind: LedgerKind,
    pub anchor_id: Option<&'static str>,
    pub surface_id: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Unresolved {
    pub id: String,
    pub reason: String,
}

#[derive(Clone, Debug)]
pub struct Audit {
    pub counts: Vec<(LedgerKind, usize)>,
    pub unresolved: Vec<Unresolved>,
    pub deferred: Vec<(&'static str, &'static str)>,
}

impl Audit {
    pub fn count(&self, kind: LedgerKind) -> usize {
        self.counts
            .iter()
            .find(|(row_kind, _)| *row_kind == kind)
            .map(|(_, count)| *count)
            .unwrap_or(0)
    }

    pub fn total(&self) -> usize {
        self.counts.iter().map(|(_, count)| *count).sum()
    }
}

pub fn rows() -> Vec<RowRef> {
    let mut out: Vec<RowRef> = Vec::with_capacity(160);
    for row in MISSION_STARTS {
        out.push(RowRef {
            id: row.id,
            kind: LedgerKind::MissionStart,
            anchor_id: None,
            surface_id: row.surface_id,
        });
    }
    for row in MISSION_STAGES {
        out.push(RowRef {
            id: row.id,
            kind: LedgerKind::MissionStage,
            anchor_id: Some(row.anchor_id),
            surface_id: row.surface_id,
        });
    }
    for row in MISSION_FINISHES {
        out.push(RowRef {
            id: row.id,
            kind: LedgerKind::MissionFinish,
            anchor_id: Some(row.anchor_id),
            surface_id: row.surface_id,
        });
    }
    for row in MARKERS {
        out.push(RowRef {
            id: row.id,
            kind: LedgerKind::Marker,
            anchor_id: Some(row.anchor_id),
            surface_id: row.surface_id,
        });
    }
    for row in VOLUMES {
        out.push(RowRef {
            id: row.id,
            kind: LedgerKind::InteractionVolume,
            anchor_id: Some(row.anchor_id),
            surface_id: row.surface_id,
        });
    }
    for row in NPC_SPAWNS {
        out.push(RowRef {
            id: row.id,
            kind: LedgerKind::NpcSpawn,
            anchor_id: Some(row.anchor_id),
            surface_id: row.surface_id,
        });
    }
    for row in COHORTS {
        out.push(RowRef {
            id: row.id,
            kind: LedgerKind::CohortOrigin,
            anchor_id: Some(row.anchor_id),
            surface_id: row.surface_id,
        });
    }
    for row in PATROL_WAYPOINTS {
        out.push(RowRef {
            id: row.id,
            kind: LedgerKind::PatrolWaypoint,
            anchor_id: None,
            surface_id: row.surface_id,
        });
    }
    for row in CLEANUPS {
        out.push(RowRef {
            id: row.id,
            kind: LedgerKind::CleanupBound,
            anchor_id: None,
            surface_id: "street_des_voeux",
        });
    }
    for row in ACTIVE_MISSIONS {
        out.push(RowRef {
            id: row.id,
            kind: LedgerKind::ActiveMission,
            anchor_id: None,
            surface_id: "street_des_voeux",
        });
    }
    for row in SAVE_IDS {
        out.push(RowRef {
            id: row.id,
            kind: LedgerKind::SaveId,
            anchor_id: None,
            surface_id: "street_des_voeux",
        });
    }
    for row in EDITOR_OVERRIDES {
        out.push(RowRef {
            id: row.id,
            kind: LedgerKind::EditorOverride,
            anchor_id: None,
            surface_id: "street_des_voeux",
        });
    }
    out
}

fn note(unresolved: &mut Vec<Unresolved>, id: &str, reason: String) {
    unresolved.push(Unresolved {
        id: id.to_string(),
        reason,
    });
}

/// Re-derives every count and every unresolved binding from the tables.
pub fn audit() -> Audit {
    use crate::map_hk_cyberpunk as hk;

    let mut unresolved = Vec::new();
    let all_rows = rows();

    let counts = LedgerKind::ALL
        .iter()
        .map(|kind| {
            (
                *kind,
                all_rows.iter().filter(|row| row.kind == *kind).count(),
            )
        })
        .collect();

    // Unique ids, known surfaces, resolvable anchors.
    let mut seen = std::collections::HashSet::new();
    for row in &all_rows {
        if !seen.insert(row.id) {
            note(&mut unresolved, row.id, String::from("duplicate ledger id"));
        }
        if surface(row.surface_id).is_err() {
            note(
                &mut unresolved,
                row.id,
                format!("unknown surface {}", row.surface_id),
            );
        }
        if let Some(anchor_id) = row.anchor_id {
            if hk::anchor_by_id(anchor_id).is_none() {
                note(
                    &mut unresolved,
                    row.id,
                    format!("anchor {anchor_id} does not resolve"),
                );
            }
        }
    }

    // Mission coverage: one start, one stage per objective, one finish.
    for mission in MissionId::ALL {
        let stages: Vec<&MissionStageRow> = MISSION_STAGES
            .iter()
            .filter(|row| row.mission == mission)
            .collect();
        if stages.len() != mission.objectives().len() {
            note(
                &mut unresolved,
                mission.as_wire(),
                format!(
                    "{} stages for {} objectives",
                    stages.len(),
                    mission.objectives().len()
                ),
            );
        }
        for (index, stage) in stages.iter().enumerate() {
            if stage.stage as usize != index {
                note(
                    &mut unresolved,
                    stage.id,
                    format!("stage index {} breaks the {index} order", stage.stage),
                );
            }
            if stage.label != mission.objectives()[index] {
                note(
                    &mut unresolved,
                    stage.id,
                    format!("label {:?} drifted from the rules", stage.label),
                );
            }
        }
        if !MISSION_STARTS.iter().any(|row| row.mission == mission) {
            note(
                &mut unresolved,
                mission.as_wire(),
                String::from("no start row"),
            );
        }
        if !MISSION_FINISHES.iter().any(|row| row.mission == mission) {
            note(
                &mut unresolved,
                mission.as_wire(),
                String::from("no finish row"),
            );
        }
    }

    // Markers mirror the diegetic prop table row for row.
    let props = hk::mission_props();
    if props.len() != MARKERS.len() {
        note(
            &mut unresolved,
            "markers",
            format!(
                "{} marker rows vs {} mission props",
                MARKERS.len(),
                props.len()
            ),
        );
    }
    for marker in MARKERS {
        let Some(prop) = props.iter().find(|prop| prop.anchor_id == marker.anchor_id) else {
            note(
                &mut unresolved,
                marker.id,
                format!("no mission prop at {}", marker.anchor_id),
            );
            continue;
        };
        if prop.item != marker.item_id
            || prop.offset != marker.offset
            || prop.yaw != marker.yaw
            || prop.scale != marker.scale
        {
            note(
                &mut unresolved,
                marker.id,
                String::from("marker diverged from MISSION_PROPS"),
            );
        }
    }

    // Fixers: order, facing formula and the runtime interaction radius.
    let fixers = hk::fixers();
    if fixers.len() != NPC_SPAWNS.len() {
        note(
            &mut unresolved,
            "fixers",
            format!("{} spawn rows vs {} fixers", NPC_SPAWNS.len(), fixers.len()),
        );
    }
    let spawn = hk::gta_spawn_point();
    for (index, row) in NPC_SPAWNS.iter().enumerate() {
        let Some(fixer) = fixers.get(index) else {
            note(
                &mut unresolved,
                row.id,
                String::from("no fixer at this index"),
            );
            continue;
        };
        if fixer.anchor.id != row.npc_id {
            note(
                &mut unresolved,
                row.id,
                format!("row indexes {} instead of {}", fixer.anchor.id, row.npc_id),
            );
        }
        if row.gate.horizontal_m != fixer.anchor.radius.max(3.0) {
            note(
                &mut unresolved,
                row.id,
                format!(
                    "gate {:.2} m vs runtime {:.2} m",
                    row.gate.horizontal_m,
                    fixer.anchor.radius.max(3.0)
                ),
            );
        }
        if let Some(spawn) = spawn {
            let facing = spawn - fixer.anchor.pos;
            let yaw = facing.x.atan2(facing.z);
            if (row.facing_yaw - yaw).abs() > 1e-4 {
                note(
                    &mut unresolved,
                    row.id,
                    format!("facing {:.4} vs spawner {:.4}", row.facing_yaw, yaw),
                );
            }
        }
        if row.destination != hk::GTA_SPAWN_STORE_ID {
            note(
                &mut unresolved,
                row.id,
                format!("destination {} is not the GTA spawn store", row.destination),
            );
        }
    }

    // Cohorts mirror the rules table and the formation helper.
    let specs = crate::modes::gang_cohort_specs();
    if specs.len() != COHORTS.len() {
        note(
            &mut unresolved,
            "cohorts",
            format!("{} cohort rows vs {} specs", COHORTS.len(), specs.len()),
        );
    }
    for (index, row) in COHORTS.iter().enumerate() {
        let Some(spec) = specs.get(index) else {
            note(
                &mut unresolved,
                row.id,
                String::from("no cohort spec at this index"),
            );
            continue;
        };
        if spec.anchor_id != row.anchor_id
            || spec.faction.as_wire() != row.faction
            || spec.size != row.size
            || spec.lieutenants != row.lieutenants
            || spec.mission != row.contract
            || spec.label != row.label
        {
            note(
                &mut unresolved,
                row.id,
                String::from("cohort row diverged from gang_cohort_specs"),
            );
        }
        if row.members.len() != row.size as usize {
            note(
                &mut unresolved,
                row.id,
                format!("{} member offsets for size {}", row.members.len(), row.size),
            );
        }
        for member in row.members {
            let runtime = super::cohort_offset(member.ring, member.side);
            if (runtime - member.offset).length() > 1e-5 {
                note(
                    &mut unresolved,
                    row.id,
                    format!(
                        "ring {} offset {runtime:?} vs authored {:?}",
                        member.ring, member.offset
                    ),
                );
            }
        }
        if !CLEANUPS.iter().any(|cleanup| cleanup.id == row.cleanup_id) {
            note(
                &mut unresolved,
                row.id,
                format!("cleanup {} has no row", row.cleanup_id),
            );
        }
    }

    // Patrol waypoints: unique ids, finite positions, deck agreement.
    for waypoint in PATROL_WAYPOINTS {
        if !waypoint.pos.is_finite() {
            note(
                &mut unresolved,
                waypoint.id,
                String::from("non-finite position"),
            );
            continue;
        }
        if !hk::inside_playable_bounds(waypoint.pos) {
            note(
                &mut unresolved,
                waypoint.id,
                String::from("waypoint escapes PLAYABLE_BOUNDS"),
            );
        }
        match surface(waypoint.surface_id) {
            Ok(deck) if (waypoint.pos.y - deck.deck_y).abs() <= 1.4 => {}
            Ok(deck) => note(
                &mut unresolved,
                waypoint.id,
                format!(
                    "height {:.2} is off the {} deck {:.2}",
                    waypoint.pos.y, deck.id, deck.deck_y
                ),
            ),
            Err(reason) => note(&mut unresolved, waypoint.id, reason),
        }
    }

    // W1: the authored interior table is the authority for the route graph,
    // so the ledger mirrors it by id. A moved waypoint that keeps its old
    // pose here is reported instead of silently diverging.
    let authored: Vec<(&'static str, &'static str, Vec3)> = hk::patrol_waypoints().collect();
    if authored.len() != PATROL_WAYPOINTS.len() {
        note(
            &mut unresolved,
            "patrol_waypoints",
            format!(
                "{} ledger rows vs {} authored waypoints",
                PATROL_WAYPOINTS.len(),
                authored.len()
            ),
        );
    }
    for (index, (id, room, pos)) in authored.iter().enumerate() {
        let Some(row) = PATROL_WAYPOINTS.get(index) else {
            note(
                &mut unresolved,
                id,
                String::from("authored waypoint has no row"),
            );
            continue;
        };
        if row.id != *id || row.room != *room || row.pos != *pos {
            note(
                &mut unresolved,
                id,
                format!(
                    "ledger row {} ({}, {:.2?}) drifted from the authored route",
                    row.id, row.room, row.pos
                ),
            );
        }
    }

    // Cleanup bounds must match the runtime patrol constants.
    for cleanup in CLEANUPS {
        if cleanup.activation_radius_m != super::GTA_PATROL_SPAWN_RADIUS
            || cleanup.nearby_radius_m != super::GTA_PATROL_NEARBY_RADIUS
            || cleanup.nearby_bot_cap != super::GTA_PATROL_NEARBY_BOT_CAP
        {
            note(
                &mut unresolved,
                cleanup.id,
                String::from("cleanup bounds diverged from the patrol constants"),
            );
        }
        if cleanup.base_offset != Vec3::new(0.0, 0.0, 1.8) {
            note(
                &mut unresolved,
                cleanup.id,
                String::from("patrol base offset is no longer +1.8 on Z"),
            );
        }
        if !COHORTS.iter().any(|cohort| cohort.id == cleanup.cohort_id) {
            note(
                &mut unresolved,
                cleanup.id,
                format!("cohort {} has no origin row", cleanup.cohort_id),
            );
        }
    }

    // Active missions: wire ids, stage rows and the rules' count.
    for active in ACTIVE_MISSIONS {
        if MissionId::from_wire(active.wire_id) != Some(active.mission) {
            note(
                &mut unresolved,
                active.id,
                format!("wire id {} does not round-trip", active.wire_id),
            );
        }
        if active.wire_id != active.mission.as_wire() {
            note(
                &mut unresolved,
                active.id,
                String::from("wire id differs from MissionId::as_wire"),
            );
        }
        if active.stages.len() != active.mission.objectives().len() {
            note(
                &mut unresolved,
                active.id,
                format!(
                    "{} stage ids for the rules' objectives",
                    active.stages.len()
                ),
            );
        }
        for (stage, id) in active.stages.iter().enumerate() {
            let found = MISSION_STAGES
                .iter()
                .find(|row| row.id == *id)
                .is_some_and(|row| row.mission == active.mission && row.stage == stage as u32);
            if !found {
                note(
                    &mut unresolved,
                    active.id,
                    format!("stage id {id} does not resolve to stage {stage}"),
                );
            }
        }
    }

    // Rebinding records: exact resolution, no origin, full coverage.
    let mut rebind_ids = std::collections::HashSet::new();
    for record in REBINDS {
        if !rebind_ids.insert(record.old_id) {
            note(
                &mut unresolved,
                record.old_id,
                String::from("duplicate rebind record"),
            );
        }
        match rebind(record.old_id) {
            Ok(resolved) => {
                if resolved.pos == Vec3::ZERO {
                    note(
                        &mut unresolved,
                        record.old_id,
                        String::from("rebind resolved to the world origin"),
                    );
                }
                match hk::anchor_by_id(record.old_id) {
                    Some(anchor) if (anchor.pos - resolved.pos).length() <= 1e-3 => {}
                    Some(anchor) => note(
                        &mut unresolved,
                        record.old_id,
                        format!(
                            "offset resolves to {:.3?} but the anchor sits at {:.3?}",
                            resolved.pos, anchor.pos
                        ),
                    ),
                    None => note(
                        &mut unresolved,
                        record.old_id,
                        String::from("rebind id has no world anchor"),
                    ),
                }
            }
            Err(reason) => note(&mut unresolved, record.old_id, reason),
        }
    }
    for stage in MISSION_STAGES {
        if !rebind_ids.contains(stage.anchor_id) {
            note(
                &mut unresolved,
                stage.anchor_id,
                String::from("objective anchor has no rebind record"),
            );
        }
    }
    for fixer in NPC_SPAWNS {
        if !rebind_ids.contains(fixer.npc_id) {
            note(
                &mut unresolved,
                fixer.npc_id,
                String::from("fixer spawn has no rebind record"),
            );
        }
    }

    Audit {
        counts,
        unresolved,
        deferred: DEFERRED_LEDGER_TARGETS.to_vec(),
    }
}
