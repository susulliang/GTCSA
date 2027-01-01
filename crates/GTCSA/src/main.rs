mod acoustics;
mod ballistics;
mod bots;
mod character_choice;
mod character_custom;
mod character_rig;
mod city_chunks;
mod cs2_map_import;
mod cyber_vehicles;
mod editor;
mod explosives;
mod gta_persist;
mod gunship;
mod hud_view;
mod icon_assets;
mod inventory;
mod lane_graph;
mod map_de_snow;
mod map_hk_cyberpunk;
mod menu;
mod metamap;
mod minimap_capture;
mod minimap_data;
mod modes;
mod net_client;
/// W0 profiler. The full API (rings, percentiles, hitch inspect, enable/disable)
/// is exercised by its own unit tests and by offline tooling; the host loop only
/// calls the recording subset, so unused surface is expected in a release build.
#[allow(dead_code)]
mod perf_diagnostics;
mod player;
mod police_response;
mod remote_players;
mod runtime_paths;
mod state;
mod subway_line1;
mod ui;
#[cfg(test)]
mod v023_integration_tests;
mod v027_overlay;
mod vehicle_deform;
mod vehicle_glb;
mod vehicles;
mod walled_city;
mod weapons;

use glam::{Mat4, Vec3};
use rand::RngExt;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowId};

use engine_audio::{AudioSystem, SoundId};
use engine_core::{FixedTimestep, GameMode, InputState, ModeConfig, ModeStateSnapshot};
use engine_physics::{CsMovementInput, DestructionSystem, HybridPhysicsWorld};
use engine_render::{
    CameraParams, ContextOptions, DebugView, DrawCmd, FrameFx, FrameParams, LaserSight,
    LocalLightGpu, PresentModePreference, QualityPreset, RenderContext, Renderer, SpotLight,
    StreetEnvCard, UiLayout, ViewMode, WeatherMode,
};

use crate::ballistics::{BallisticsSystem, GunshipRound};
use crate::bots::{Bot, BotProfile, SquadRole, Team};
use crate::character_custom::{AppearanceMaterialCache, AttachmentLibrary, CharacterAppearance};
use crate::character_rig::{CharacterAnimState, RiggedCharacter};
use crate::city_chunks::HkCityMap;
use crate::explosives::{ExplosivesSystem, GrenadeKind};
use crate::gta_persist::FileGtaStash;
use crate::gunship::{GunshipState, GunshipWeapon};
use crate::inventory::Inventory;
use crate::map_de_snow::{DeSnowMap, MapAssets};
use crate::menu::{
    MapChoice, MenuAction, MenuNav, PauseAction, PauseMenu, SettingsValues, SplashMenu,
    SplashScreen,
};
use crate::metamap::spatial_index::{LaneObstacle, LaneSpatialIndex};
use crate::metamap::traffic_ai::{
    AmbientArchetype, AmbientContext, AmbientTrafficPool, LaneNetwork, TrafficQuality,
};
use crate::modes::{
    AlarmKind, ArmoredTransport, CohortSpec, GangFaction, GtaEvent, GtaResponse, GtaStashStore,
    GtaState, HUNT_STAGE_BREAK_SECS, HUNT_STARTING_BOUNTY, HoldTimer, HuntEvent, HuntPhase,
    HuntState, HuntTargetKind, MemoryStash, MissionId, ModeState, RaidPhase, RaidState,
    ResponseUnit, RobberyPropKind, StashStore, StreetEventKind, TransportLootKind, TransportPhase,
    escape_zone_at, gang_cohort_specs,
};
use crate::net_client::{CharacterChoice, DEFAULT_SFU_URL, NetClient, NetInbound, PlayerNetState};
use crate::perf_diagnostics::{Counter, Gauge, PerfDiagnostics, Stage};
use crate::player::{CameraMode, LocalPlayer};
use crate::remote_players::{
    CharacterTemplate, CharacterTemplates, GtaCharacterTemplates, GtaCharacterVariant,
    RemotePlayer, remove_remote_player, weapon_from_idx, weapon_to_idx,
};
use crate::state::{MatchState, RoundPhase};
use crate::vehicles::{
    ChaseCamera, ChaseCameraInput, Occupant, VehicleInput, VehicleKind, VehicleManager,
};
use crate::weapons::{
    FireResult, WeaponEvent, WeaponInstance, WeaponKind, WeaponMods, viewmodel_matrix,
};

const GTA_PATROL_SPAWN_RADIUS: f32 = 32.0;
const GTA_PATROL_NEARBY_BOT_CAP: usize = 4;
/// A patrol body this close to the player counts toward the nearby cap.
const GTA_PATROL_NEARBY_RADIUS: f32 = 60.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScreenshotPose {
    Idle,
    Aim,
    Run,
    Sprint,
    Crouch,
}

/// `--menu-screen` overrides the screenshot bypass so automated captures can
/// cover the splash pages and every modal overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuScreenDebug {
    Main,
    Settings,
    Modes,
    Pause,
    Lobby,
    Journal,
    /// v0.2.13: opens the wearable inventory panel for its evidence capture.
    Inventory,
}

/// `--street-env-card` baked local environment assigned to capture sessions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StreetEnvCardShot {
    /// The warm market card the workstream I acceptance captures use.
    Warm,
    /// Explicit sky fallback, which is also the shipped default.
    Off,
}

impl StreetEnvCardShot {
    /// Card handed to `Renderer::set_street_env_card`, `None` for the fallback.
    fn card(self) -> Option<StreetEnvCard> {
        match self {
            Self::Warm => {
                let mut faces = [Vec3::splat(0.05); 6];
                faces[engine_render::ENV_FACE_POS_Y] = Vec3::new(0.85, 0.62, 0.18);
                faces[engine_render::ENV_FACE_POS_X] = Vec3::new(0.55, 0.30, 0.10);
                Some(StreetEnvCard::new(faces, 1.0))
            }
            Self::Off => None,
        }
    }
}

/// `--gta-transport-demo` phases used by the Phase 4b screenshot harness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GtaTransportDemo {
    /// Van halted on the tramway en route (doors locked).
    EnRoute,
    /// Rear doors torn open with the cargo spilled.
    Doors,
    /// Ambush live with the escort detail out.
    Escort,
}

/// `--gta-police-demo` phases used by the Phase 5 screenshot harness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GtaPoliceDemo {
    /// Patrol car + two officers at the Des Voeux market beat.
    Patrol,
    /// Caiman MRAP + tactical crew at the Des Voeux market beat.
    Caiman,
    /// Bearcat + tactical crew (the 3-star fallback path).
    Bearcat,
}

/// `--gta-characters` staging for the v0.2.2 character screenshots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CharacterDemo {
    /// Silver Fox, bodyguards, nameplate and boss health bar on the rooftop.
    SilverFox,
    /// 2.0 m Triads Guard beside a 1.8 m cohort member.
    Height,
    /// Cyber Runner sprinting across the street.
    Runner,
    /// Aimed shot at Silver Fox's raised 1.8 m head box.
    Aim,
}

/// One live police response: the driving rules and the manager-owned hull the
/// registry handed to it, plus the bot slots the dismounted crew occupies.
struct PoliceVehicleActor {
    rules: crate::police_response::PoliceVehicle,
    /// Stable response unit id used by the registry.
    unit_id: u32,
    /// Manager-owned rapier body (the hull's only collider).
    vehicle_id: Option<u32>,
    officers: Vec<usize>,
}

struct GameApp {
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    audio: AudioSystem,
    input: InputState,
    timestep: FixedTimestep,
    physics: HybridPhysicsWorld,
    destruction: DestructionSystem,
    map: Option<DeSnowMap>,
    player: LocalPlayer,
    body_yaw_vel: f32,
    sim_anim_time: f32,
    character_rig: Option<RiggedCharacter>,
    char_templates: Option<CharacterTemplates>,
    /// Four v0.2.2 Fixer NPC templates, ordered like [`crate::modes::FixerId::ALL`].
    fixer_templates: Option<[Option<RiggedCharacter>; 4]>,
    /// Silver Fox / Triads Guard / Cyber Runner NPC templates (not lobby choices).
    gta_character_templates: Option<GtaCharacterTemplates>,
    /// Live Silver Fox boss slot for the health bar, nameplate and payout.
    gta_boss: Option<GtaBoss>,
    selected_char: Option<CharacterChoice>,
    net: Option<NetClient>,
    lobby_mode: GameMode,
    /// Lobby selection is the v0.2.1 extraction raid room (protocol 3) instead
    /// of `lobby_mode`.
    lobby_raid: bool,
    net_mode: Option<ModeConfig>,
    net_mode_state: Option<ModeStateSnapshot>,
    remotes: HashMap<u32, RemotePlayer>,
    net_send_accum: f32,
    mode_state_send_accum: f32,
    /// Last `gta_state` sequence folded into the local rules (stale frames drop).
    net_gta_seq: u64,
    mp_respawn_timer: f32,
    sfu_url: String,
    lobby_open: bool,
    lobby_focus_code: bool,
    lobby_username: String,
    lobby_code: String,
    lobby_status: String,
    bots: Vec<Bot>,
    ballistics: BallisticsSystem,
    explosives: ExplosivesSystem,
    /// v0.2.14 GTA gunship drone (U).
    gunship: GunshipState,
    match_state: MatchState,
    mode_state: crate::modes::ModeState,
    prev_fire_down: bool,
    queued_fire_click: bool,
    window_focused: bool,
    /// World-space direction the player is steering with movement input this
    /// step (zero when idle). Read by the GTA rules so a van driving past a
    /// player who is standing still never trips the transport ambush.
    player_move_dir: Vec3,
    ambient_neon_timer: f32,
    ambient_skytrain_timer: f32,
    screenshot_path: Option<String>,
    /// `--screenshot-size WxH`: physical render size for layout captures.
    screenshot_size: Option<(u32, u32)>,
    /// `--ui-dpi N`: simulates a compositor DPI factor for layout captures.
    ui_dpi: Option<f32>,
    /// `--font-diag`: draws the Latin/CJK coverage overlay and logs the atlas.
    font_diag: bool,
    /// `--menu-screen`: which menu/modal the screenshot harness should show.
    menu_debug: Option<MenuScreenDebug>,
    cam_override: Option<(Vec3, f32, f32)>,
    no_hud: bool,
    screenshot_hud: bool,
    show_player_in_screenshot: bool,
    screenshot_pose: Option<ScreenshotPose>,
    test_shatter: bool,
    test_bullet_time: bool,
    /// `--test-tracer`: pulls the trigger during a capture so a tracer is in flight.
    test_tracer: bool,
    start_character: Option<CharacterChoice>,
    warmup_frames: u32,
    render_options: ContextOptions,
    fps_cap: Option<f32>,
    no_postfx: bool,
    /// `--retro` / F7: 90s arcade pixel path (480x270, 256 colours, no AA).
    retro: bool,
    print_stats: bool,
    /// `--perf` (or `--stats`) enables the bounded W0 frame profiler.
    diagnostics_enabled: bool,
    /// W0 bounded profiler: fixed-capacity rings, no per-frame allocation.
    perf: PerfDiagnostics,
    /// `TextureResidency::uploads_total` at the end of the previous frame.
    last_residency_uploads: usize,
    /// `TextureResidency::evictions_total` at the end of the previous frame.
    last_residency_evictions: usize,
    tod_override: Option<f32>,
    weather_override: Option<WeatherMode>,
    /// `--exposure-lock <EV>` pins eye exposure for capture pairs.
    exposure_lock_debug: Option<f32>,
    /// `--debug-view <roughness|emission|cover|wet_pool|geometric_up|street_env>`.
    debug_view_debug: Option<DebugView>,
    /// `--neutral-grade` disables the district colour grade for neutral shots.
    neutral_grade_debug: bool,
    /// `--street-env-card <warm|off>` overrides the baked street environment.
    street_env_card_debug: Option<StreetEnvCardShot>,
    flashlight_on: bool,
    /// 0 = off, 1 = visible green, 2 = IR (only shown under NVG).
    laser_mode: u8,
    view_mode: ViewMode,
    /// v0.2.13 W7 debug building-number layer (`N`, or `--labels` on boot).
    /// `None` until first enabled, so the off state costs nothing.
    building_labels: Option<Vec<crate::city_chunks::building_labels::BuildingLabel>>,
    building_labels_on: bool,
    last_frame_start: Instant,
    stats_time: f32,
    stats_frames: u32,
    last_draw_counts: (usize, usize),
    menu: SplashMenu,
    settings: SettingsValues,
    /// Esc pause overlay (quality preset can be changed live).
    pause_open: bool,
    pause_menu: PauseMenu,
    /// Starting after returning from a live session rebuilds that mode world.
    fresh_start_after_menu: bool,
    /// Consumed at the redraw boundary so the event loop shuts down normally.
    exit_requested: bool,
    /// Initial quality preset (default Standard; `--quality` overrides).
    quality_preset: QualityPreset,
    raid: Option<RaidState>,
    raid_seed: u64,
    raid_squad_size: usize,
    raid_auto_start: bool,
    raid_debug_open: bool,
    raid_stash: MemoryStash,
    raid_stash_credits: i32,
    raid_settled: bool,
    raid_smoke_accum: f32,
    raid_container_anchors: Vec<Vec3>,
    raid_extract_positions: [Vec3; 3],
    /// v0.2.2 open-city persistence, wanted response force and journal.
    gta_stash: FileGtaStash,
    gta_response: GtaResponse,
    gta_journal_open: bool,
    gta_journal_index: usize,
    gta_save_accum: f32,
    /// Resolved `[E]` prompt from the anchor catalogue (fixer / objective / event).
    gta_prompt: Option<String>,
    /// `--gta-heat N` debug seeding for screenshots and QA.
    gta_heat_debug: Option<u8>,
    /// `--gta-journal` opens the journal on boot (screenshot runs).
    gta_journal_debug: bool,
    /// Phase 3b robbery props registered from the anchor catalogue.
    gta_prop_sites: Vec<GtaPropSite>,
    /// Phase 4a gang bots mapped back to their rules cohort.
    gta_gang_bots: Vec<GtaGangBot>,
    /// Static patrols activate when the player approaches their anchor.
    pending_gta_patrols: Vec<CohortSpec>,
    /// Active catalogue patrols with the spec they were spawned from.
    gta_patrols: Vec<GtaActivePatrol>,
    /// Cohort ids already spawned as bodied bots (patrols + event guards).
    gta_spawned_cohorts: Vec<u32>,
    /// `--gta-view <anchor_id>` teleports the player to any Phase 3a anchor.
    gta_view_debug: Option<String>,
    /// `--drive <hk_taxi|…>` spawns and enters a car on boot (v0.2.3 captures).
    drive_debug: Option<VehicleKind>,
    /// `--at x,y,z` teleports the player for expanded-map street captures.
    at_debug: Option<Vec3>,
    /// `--at-yaw <rad>` camera yaw used with `--at`.
    at_yaw_debug: Option<f32>,
    /// `--warmup <frames>` extends the screenshot warm-up for traffic/vehicle QA.
    warmup_override: Option<u32>,
    /// `--gta-event <turf_war|vip_cash_drop>` forces a street event on boot.
    gta_event_debug: Option<crate::modes::StreetEventKind>,
    /// Active hold-to-crack/bribe progress.
    gta_hold: Option<HoldTimer>,
    /// `--gta-prop <anchor_id>` teleports the player to a prop (QA/screenshots).
    gta_prop_debug: Option<String>,
    /// `--gta-hold-demo` keeps a 70% hold bar visible for screenshots.
    gta_hold_demo: bool,
    /// `--gta-alarm-demo` trips a loud alarm at the focused register on boot.
    gta_alarm_demo: bool,
    /// `--gta-disable-demo` disables the focused CCTV/breaker on boot.
    gta_disable_demo: bool,
    /// Events raised inside the renderer-borrowed fire block are queued here and
    /// applied on the next fixed step.
    pending_gta_events: Vec<GtaEvent>,
    /// `--gta-transport-demo <enroute|doors|escort>` stages the armoured van.
    gta_transport_demo: Option<GtaTransportDemo>,
    /// `--gta-police-demo <patrol|caiman|bearcat>` stages a police response.
    gta_police_demo: Option<GtaPoliceDemo>,
    /// `--gta-characters <silver_fox|height|runner|aim>` stages the three
    /// v0.2.2 characters for in-engine screenshots.
    character_demo: Option<CharacterDemo>,
    /// Forces the response vehicle kind for a demo capture, so the Bearcat
    /// fallback can be staged even while the Caiman answers real 3-star calls.
    police_demo_force: Option<crate::police_response::PoliceVehicleKind>,
    /// Static decorative cyberpunk vehicles parked along CBD curbs.
    cyber_vehicles: Option<crate::cyber_vehicles::CyberVehicleFleet>,
    /// Timer accumulator for GTA-style dynamic CQ NPC crowd spawn/despawn recycling.
    cq_crowd_timer: f32,
    /// Chongqing Rail Transit `[Line 1]` underground subway system (较场口/解放碑/小什字/朝天门).
    subway: Option<crate::subway_line1::SubwayLine1>,
    /// v0.2.2 police vehicle GLBs, indexed like [`PoliceVehicleKind`]: patrol
    /// car, Caiman MRAP, then the Bearcat fallback. `None` keeps the infantry
    /// response as the only answer for that slot.
    police_vehicle_assets: [Option<crate::vehicle_glb::VehicleRenderSet>; 3],
    /// Live police units with their router state and officer bot slots.
    police_vehicles: Vec<PoliceVehicleActor>,
    /// Monotonic response unit id handed to the vehicle registry.
    police_unit_seq: u32,
    /// W1 low-heat encounter: one lead officer, host-local and not replicated.
    police_encounter: Option<crate::police_response::PoliceEncounter>,
    /// W1: the player discharged a weapon this fixed step. Combined with the
    /// aim cone it becomes `PoliceContactInput::fired_at_officer`.
    police_contact_shot: bool,
    /// `police` / `police_tactical` rig templates for the dismounting crew.
    police_officer_templates: [Option<RiggedCharacter>; 3],
    /// `--lobby` opens the multiplayer lobby on boot (screenshot runs).
    lobby_debug_open: bool,
    // ------------------------------------------------------------------
    // v0.2.3 integration (workstream G)
    // ------------------------------------------------------------------
    /// C2 expansion city: 56 generated chunks + 4 authored hero chunks.
    city_map: Option<HkCityMap>,
    /// 16 m lane hash grid over the committed metamap.
    lane_index: Option<LaneSpatialIndex>,
    /// Lane graph + A* used by the ambient traffic pool.
    lane_network: Option<LaneNetwork>,
    /// Recycled ambient traffic (8 / 16 / 24 for performance / standard / ultra).
    ambient_traffic: Option<AmbientTrafficPool>,
    /// Player-drivable and parked vehicles.
    vehicles: VehicleManager,
    /// v0.2.14 police cars parked as gunship targets (square + gold route).
    gunship_target_ids: Vec<u32>,
    /// Drivable & destructible Tokyo taxis parked near CBD streets.
    cbd_taxi_ids: Vec<u32>,
    /// Single drivable-vehicle registry (parked anchors, police hulls).
    vehicle_registry: crate::vehicles::VehicleRegistry,
    /// `[assets] FALLBACK`: the player body is the fallback mannequin.
    assets_fallback: bool,
    /// Uploaded civilian / police GLBs keyed by kind.
    vehicle_sets: HashMap<VehicleKind, crate::vehicle_glb::VehicleRenderSet>,
    /// Breakable roadside furniture the driven car plows through.
    street_props: Vec<crate::vehicles::BreakableStreetProp>,
    /// Chase camera while driving.
    chase_camera: Option<ChaseCamera>,
    /// Held vehicle input for the next fixed tick.
    vehicle_input: VehicleInput,
    /// Cooldown preventing bumper destruction from firing 60x/sec while grinding.
    car_impact_cooldown: f32,
    /// Active door-open / enter-exit animation state (vehicle_id, elapsed, duration, is_exit, last_pos, target_pos).
    vehicle_door_anim: Option<(u32, f32, f32, bool, Vec3, Vec3)>,
    /// Soft-body lattice deformation solver & lazy dynamic GPU meshes per vehicle.
    vehicle_deform: crate::vehicle_deform::VehicleDeformPool,
    /// Deferred world-space deformation impacts flushed with `&mut Renderer` each frame.
    pending_vehicle_impacts: Vec<(u32, Vec3, Vec3, f32, f32)>,
    /// Reusable per-frame occluder buffer to avoid cloning `map.static_aabbs` every frame.
    occluders_scratch: Vec<engine_core::Aabb>,
    /// Minimap renderer (built once) and its immutable city document.
    minimap_renderer: engine_render::MinimapRenderer,
    minimap_data: engine_render::MinimapData,
    /// Coarse document for the `Fixed` full-map view.
    minimap_overview: engine_render::MinimapData,
    /// Centered city map overlay toggled with [M].
    minimap_full: bool,
    /// Interactive zoom multiplier for the M-key city map (`1.0` = full city, up to `10.0`).
    map_zoom: f32,
    /// World XZ pan offset from the player's position on the M-key city map (`Vec2::ZERO` = auto-centered).
    map_pan_offset: glam::Vec2,
    map_dragging: bool,
    map_last_drag_px: (f32, f32),
    /// Local customisation: outfit / headwear / back gear.
    player_appearance: CharacterAppearance,
    /// v0.2.13 item 3: owned wearables + explicit equipped state behind `[I]`.
    inventory: Inventory,
    /// Physical-pixel cursor position, used by the inventory row hit test.
    cursor_px: (f32, f32),
    /// Runtime palette bake cache, capped at 64 variants (32 MiB).
    appearance_cache: AppearanceMaterialCache,
    /// Headwear / back-gear GLB library (8 attachments).
    attachments: Option<AttachmentLibrary>,
    /// v0.2.3 driver-seat claims mirrored from the Worker.
    vehicle_locks: HashMap<u32, u32>,
    // ------------------------------------------------------------------
    // v0.2.4 workstream E: in-game Hammer editor (`--editor`)
    // ------------------------------------------------------------------
    /// Live editor session; `None` until `--editor` (or `F1`) opens one.
    editor: Option<crate::editor::runtime::EditorRuntime>,
    /// Live Chongqing map editor session (`--editor-cq`).
    cq_editor: Option<crate::editor::cq_editor::CqEditorRuntime>,
    /// `--editor-cq` launched this process straight into the CQ map editor.
    cq_editor_requested: bool,
    /// True while RMB is held in the CQ editor for Hammer-style mouselook.
    cq_editor_rmb: bool,
    /// True while MMB (or Shift/Space+LMB) is held in the CQ editor to pan camera.
    cq_editor_pan: bool,
    /// Active RGB mover/rotator gizmo handle currently being dragged.
    cq_drag_handle: Option<crate::editor::cq_editor::GizmoHandle>,
    /// Previous cursor position in physical pixels for smooth gizmo dragging & panning.
    cq_last_cursor_px: (f32, f32),
    /// `--editor` launched this process straight into the flat editor.
    editor_requested: bool,
    /// `--editor-output` overrides the canonical patch path.
    editor_output: Option<std::path::PathBuf>,
    /// `--editor-focus <id>` frames and selects an entity on boot (captures).
    editor_focus: Option<String>,
    /// One switch per accepted district for the W4 manifest owner selector.
    district_selector: crate::w4_manifest::DistrictSelector,
    /// Unit-box proxy mesh uploaded for the flat editor path.
    editor_mesh: usize,
    /// Flat material bound by every editor proxy draw.
    editor_material: usize,
    /// v0.2.7 W1 development overlay flags; `None` unless `--v027-overlay*` is
    /// on the command line, so the release user path never runs it.
    v027: Option<crate::v027_overlay::OverlayArgs>,
    /// Live overlay scene, built lazily and rebuilt when the eye moves.
    v027_runtime: Option<crate::v027_overlay::Runtime>,
    /// Last second a live reticle line was printed.
    v027_last_pick_s: f32,
}

/// Heat floor the host pins while a low-heat encounter legitimately holds a
/// compliant player, or `None` to let the meter decay normally.
///
/// W1's rules stand down as soon as the stars clear, which is right for a
/// distant patrol or a fleeing suspect but wrong mid-challenge: the tier that
/// opens a contact is exactly one star threshold (10 points) and decays at
/// 2/s, so the 6 s grace plus the 4 s window clears the meter before the arrest
/// can land. The host therefore pins the opening tier while every condition of
/// a compliant challenge holds — same deck, in range, eyes on, no aim, no fire —
/// and drops the pin the moment any of them fails, so aiming, firing, fleeing
/// and the hostile hand-over all release it.
fn police_heat_floor(
    phase: crate::police_response::PoliceContactPhase,
    compliant: bool,
    in_range: bool,
    same_deck: bool,
    in_sight: bool,
    stars: u8,
) -> Option<f32> {
    use crate::modes::{GTA_HEAT_STAR_THRESHOLDS, GTA_MAX_HEAT_STARS};
    if !matches!(phase, crate::police_response::PoliceContactPhase::Challenge)
        || !compliant
        || !in_range
        || !same_deck
        || !in_sight
        || stars == 0
    {
        return None;
    }
    let tier = stars.clamp(1, GTA_MAX_HEAT_STARS);
    Some(GTA_HEAT_STAR_THRESHOLDS[(tier - 1) as usize])
}

mod app;
use app::*;
mod w4_ledger;
mod w4_manifest;

#[cfg(test)]
mod character_demo_tests;
#[cfg(test)]
mod police_contact_host_tests;
#[cfg(test)]
mod w4_ledger_tests;

fn main() {
    // v0.2.13 item 1: a fresh launch boots the Chongqing CBD slice; `--map
    // hk_downtown` (or `GTCSA_MAP=hk_downtown`) keeps the shipped Hong Kong map.
    // `boot_map()` is the single boot policy, while `requested_map()` stays
    // explicit-only so the test harness never silently switches cities.
    match crate::city_chunks::geography_cq::boot_map().as_str() {
        crate::city_chunks::geography_cq::DEFAULT_MAP_ID => {}
        crate::city_chunks::geography_cq::MAP_ID => {
            // Second city: activate the slice and boot the real app. The
            // dispatchers in `city_chunks` then resolve documents, plans,
            // colliders, bounds and spawn to Chongqing for this process.
            crate::city_chunks::geography_cq::activate();
        }
        other => {
            eprintln!(
                "[map] unknown map {other:?}; expected {} or {}",
                crate::city_chunks::geography_cq::DEFAULT_MAP_ID,
                crate::city_chunks::geography_cq::MAP_ID
            );
            std::process::exit(2);
        }
    }
    // W4 packaged check: resolve the map inputs and prove the shipped fixture is
    // the compiled one before any GPU/event-loop work, so a headless environment
    // can still record the packaged result.
    if std::env::args().any(|arg| arg == "--map-preflight") {
        match w4_manifest::preflight_map_inputs() {
            Ok(inputs) => {
                println!(
                    "[w4] map preflight OK metamap={} lots={} fixture={} digest={} chunks={} parcels={} entrances={}",
                    inputs.metamap.display(),
                    inputs.lots.display(),
                    inputs.fixture.display(),
                    inputs.digest,
                    inputs.chunks,
                    inputs.parcels,
                    inputs.entrances
                );
                std::process::exit(0);
            }
            Err(err) => {
                eprintln!("[w4] map preflight FAILED: {err}");
                std::process::exit(2);
            }
        }
    }
    // v0.2.9: headless minimap captures. `--minimap-capture <dir>` renders the
    // shipped slice and the walled-city expansion on the CPU and exits before
    // any window, GPU or audio device is opened.
    let capture_args: Vec<String> = std::env::args().collect();
    if let Some(index) = capture_args
        .iter()
        .position(|arg| arg == "--minimap-capture")
    {
        let Some(dir) = capture_args.get(index + 1) else {
            eprintln!("--minimap-capture needs an output directory");
            std::process::exit(2);
        };
        match minimap_capture::run(std::path::Path::new(dir)) {
            Ok(summary) => {
                println!("{summary}");
                std::process::exit(0);
            }
            Err(err) => {
                eprintln!("[minimap-capture] {err}");
                std::process::exit(2);
            }
        }
    }
    // v0.2.7 W1: headless development overlay. `--v027-overlay-cpu` records the
    // owner/albedo/edge passes and the manifest before any window or GPU work, so
    // a machine without an adapter can still produce the owner evidence.
    let v027_args: Vec<String> = std::env::args().collect();
    if let Some(overlay) = v027_overlay::OverlayArgs::parse(&v027_args)
        && overlay.cpu
    {
        std::process::exit(v027_overlay::run_cpu(&overlay));
    }
    // v0.2.9 walled frame: headless triangle budget. Compiles the full 183-cell
    // frame (42 shipped + 141 expansion cells) plus the wall, gates, ground,
    // streets and water, writes the census and exits before any GPU work.
    let cq_args: Vec<String> = std::env::args().collect();
    if let Some(index) = cq_args.iter().position(|arg| arg == "--cq-wall-budget") {
        let path = cq_args
            .get(index + 1)
            .cloned()
            .unwrap_or_else(|| "cq_walled_budget.json".to_string());
        let json = crate::city_chunks::walled_city::budget_json();
        match std::fs::write(&path, &json) {
            Ok(()) => {
                println!("[cq-wall] budget written to {path} ({} bytes)", json.len());
                std::process::exit(0);
            }
            Err(err) => {
                eprintln!("[cq-wall] cannot write {path}: {err}");
                std::process::exit(2);
            }
        }
    }
    let event_loop = EventLoop::new().expect("create event loop");
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = GameApp::new();
    event_loop.run_app(&mut app).expect("run event loop");
}
