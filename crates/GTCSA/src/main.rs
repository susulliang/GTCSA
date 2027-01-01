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

impl GameApp {
    fn new() -> Self {
        // W0-1: resolve the asset bundle once and log the canonical root before
        // any character, map, vehicle or texture asset is opened.
        crate::runtime_paths::RuntimePaths::global();
        let fixed_hz = 128;
        let timestep = FixedTimestep::new(fixed_hz);
        let mut physics = HybridPhysicsWorld::new(timestep.fixed_dt);
        let destruction = DestructionSystem::new();
        let spawn = crate::city_chunks::spawn_pose();
        let mut player = LocalPlayer::new(spawn);
        if crate::city_chunks::geography_cq::active() {
            // Second city opens on the monument: aim at mid-shaft from the spawn.
            let target = Vec3::new(
                crate::city_chunks::geography_cq::MONUMENT_X,
                spawn.y + 6.0,
                crate::city_chunks::geography_cq::MONUMENT_Z,
            );
            let dir = (target - spawn).normalize_or_zero();
            player.yaw = (-dir.x).atan2(-dir.z);
            player.pitch = dir.y.clamp(-1.0, 1.0).asin();
        }

        // The Chongqing slice ships as a pure map: no bot, NPC, parked-car or
        // traffic spawn is wired for it. Hong Kong keeps its four-bot roster.
        let bot_spawns = if crate::city_chunks::geography_cq::active() {
            Vec::new()
        } else {
            let spawns = [
                ("ALPHA", spawn + Vec3::new(-28.0, 0.1, 6.0), 2),
                ("BRAVO", spawn + Vec3::new(28.0, 0.1, 16.0), 4),
                ("CHARLIE", spawn + Vec3::new(0.0, 0.1, 26.0), 3),
                ("DELTA", spawn + Vec3::new(28.0, 0.1, -6.0), 6),
            ];
            spawns.to_vec()
        };
        let bots = bot_spawns
            .iter()
            .enumerate()
            .map(|(i, (name, pos, wp))| {
                Bot::spawn(
                    &mut physics,
                    i as u32,
                    (*name).to_string(),
                    Team::T,
                    *pos,
                    *wp,
                )
            })
            .collect();

        let args: Vec<String> = std::env::args().collect();
        let mut screenshot_path = None;
        let mut cam_pos_ovr: Option<Vec3> = None;
        let mut cam_yaw_ovr: f32 = 0.0;
        let mut cam_pitch_ovr: f32 = 0.0;
        let mut has_cam_ovr = false;
        let mut cam_look_at: Option<Vec3> = None;
        let mut no_hud = false;
        let mut screenshot_hud = false;
        let mut show_player_in_screenshot = false;
        let mut screenshot_pose = None;
        let mut test_shatter = false;
        let mut test_bullet_time = false;
        let mut test_tracer = false;
        let mut test_hp = false;
        let mut render_options = ContextOptions::default();
        let mut fps_cap = None;
        let mut no_postfx = false;
        let mut retro = false;
        let mut print_stats = false;
        let mut diagnostics_enabled = false;
        let mut tod_override = None;
        let mut weather_override = None;
        let mut exposure_lock_debug: Option<f32> = None;
        let mut debug_view_debug: Option<DebugView> = None;
        let mut neutral_grade_debug = false;
        let mut street_env_card_debug: Option<StreetEnvCardShot> = None;
        let mut flashlight_on = false;
        let mut laser_mode = 0u8;
        let mut view_mode = ViewMode::Normal;
        let mut quality_preset = QualityPreset::Standard;
        let mut start_character = None;
        let mut mode = GameMode::BombDefusal;
        let mut start_raid = false;
        let mut raid_debug_open = false;
        let mut squad_size = 2usize;
        let mut gta_heat_debug: Option<u8> = None;
        let mut gta_journal_debug = false;
        let mut gta_prop_debug: Option<String> = None;
        let mut gta_hold_demo = false;
        let mut gta_alarm_demo = false;
        let mut gta_disable_demo = false;
        let mut gta_transport_demo: Option<GtaTransportDemo> = None;
        let mut gta_police_demo: Option<GtaPoliceDemo> = None;
        let mut character_demo: Option<CharacterDemo> = None;
        let mut gta_view_debug: Option<String> = None;
        let mut drive_debug: Option<VehicleKind> = None;
        let mut at_debug: Option<Vec3> = None;
        let mut at_yaw_debug: Option<f32> = None;
        let mut minimap_full = false;
        // v0.2.13 W7: `--labels` boots with the building-number layer on so a
        // capture run does not need to inject a key press.
        let mut labels_debug = false;
        let mut warmup_override: Option<u32> = None;
        let mut gta_event_debug: Option<crate::modes::StreetEventKind> = None;
        let mut lobby_debug_open = false;
        let mut screenshot_size: Option<(u32, u32)> = None;
        let mut ui_dpi: Option<f32> = None;
        let mut ui_scale: Option<f32> = None;
        let mut font_diag = false;
        let mut menu_debug: Option<MenuScreenDebug> = None;
        let mut require_assets = false;
        let mut editor_requested = false;
        let mut cq_editor_requested = false;
        let mut editor_output: Option<std::path::PathBuf> = None;
        let mut editor_focus: Option<String> = None;
        let mut ai = 1;
        while ai < args.len() {
            match args[ai].as_str() {
                "--raid" => {
                    start_raid = true;
                    ai += 1;
                }
                "--gta" => {
                    mode = GameMode::Gta;
                    ai += 1;
                }
                "--gta-heat" if ai + 1 < args.len() => {
                    gta_heat_debug = args[ai + 1]
                        .parse::<u8>()
                        .ok()
                        .map(|stars| stars.min(crate::modes::GTA_MAX_HEAT_STARS));
                    mode = GameMode::Gta;
                    ai += 2;
                }
                "--gta-journal" => {
                    gta_journal_debug = true;
                    mode = GameMode::Gta;
                    ai += 1;
                }
                "--gta-prop" if ai + 1 < args.len() => {
                    gta_prop_debug = Some(args[ai + 1].clone());
                    mode = GameMode::Gta;
                    ai += 2;
                }
                "--gta-hold-demo" => {
                    gta_hold_demo = true;
                    mode = GameMode::Gta;
                    ai += 1;
                }
                "--gta-alarm-demo" => {
                    gta_alarm_demo = true;
                    mode = GameMode::Gta;
                    ai += 1;
                }
                "--gta-disable-demo" => {
                    gta_disable_demo = true;
                    mode = GameMode::Gta;
                    ai += 1;
                }
                "--gta-transport-demo" if ai + 1 < args.len() => {
                    gta_transport_demo = match args[ai + 1].as_str() {
                        "enroute" | "route" => Some(GtaTransportDemo::EnRoute),
                        "doors" | "loot" => Some(GtaTransportDemo::Doors),
                        "escort" | "ambush" => Some(GtaTransportDemo::Escort),
                        other => {
                            eprintln!(
                                "Unknown --gta-transport-demo '{other}'; expected enroute | doors | escort"
                            );
                            None
                        }
                    };
                    mode = GameMode::Gta;
                    ai += 2;
                }
                "--gta-police-demo" if ai + 1 < args.len() => {
                    gta_police_demo = match args[ai + 1].as_str() {
                        "patrol" | "car" => Some(GtaPoliceDemo::Patrol),
                        "caiman" | "mrap" | "tactical" => Some(GtaPoliceDemo::Caiman),
                        "bearcat" => Some(GtaPoliceDemo::Bearcat),
                        other => {
                            eprintln!(
                                "Unknown --gta-police-demo '{other}'; expected patrol | caiman | bearcat"
                            );
                            None
                        }
                    };
                    mode = GameMode::Gta;
                    ai += 2;
                }
                "--gta-characters" if ai + 1 < args.len() => {
                    character_demo = match args[ai + 1].as_str() {
                        "silver_fox" | "boss" => Some(CharacterDemo::SilverFox),
                        "height" | "guard" => Some(CharacterDemo::Height),
                        "runner" | "cyber_runner" => Some(CharacterDemo::Runner),
                        "aim" | "damage" => Some(CharacterDemo::Aim),
                        other => {
                            eprintln!(
                                "Unknown --gta-characters '{other}'; expected silver_fox | height | runner | aim"
                            );
                            None
                        }
                    };
                    mode = GameMode::Gta;
                    ai += 2;
                }
                "--gta-view" if ai + 1 < args.len() => {
                    gta_view_debug = Some(args[ai + 1].clone());
                    mode = GameMode::Gta;
                    ai += 2;
                }
                "--drive" if ai + 1 < args.len() => {
                    drive_debug = match args[ai + 1].as_str() {
                        "taxi" | "hk_taxi" => Some(VehicleKind::HkTaxi),
                        "minibus" | "minibus_red" => Some(VehicleKind::MinibusRed),
                        "coupe" | "cyber_coupe" => Some(VehicleKind::CyberCoupe),
                        "van" | "delivery_van" => Some(VehicleKind::DeliveryVan),
                        "patrol" | "police_car" => Some(VehicleKind::PatrolCar),
                        "caiman" => Some(VehicleKind::Caiman),
                        "bearcat" => Some(VehicleKind::Bearcat),
                        other => {
                            eprintln!(
                                "Unknown --drive '{other}'; expected taxi | minibus | coupe | van | patrol | caiman | bearcat"
                            );
                            None
                        }
                    };
                    mode = GameMode::Gta;
                    ai += 2;
                }
                "--warmup" if ai + 1 < args.len() => {
                    warmup_override = args[ai + 1].parse().ok();
                    ai += 2;
                }
                "--at" if ai + 1 < args.len() => {
                    let parts: Vec<f32> = args[ai + 1]
                        .split(',')
                        .filter_map(|s| s.trim().parse().ok())
                        .collect();
                    if parts.len() == 3 {
                        at_debug = Some(Vec3::new(parts[0], parts[1], parts[2]));
                        mode = GameMode::Gta;
                    }
                    ai += 2;
                }
                "--at-yaw" if ai + 1 < args.len() => {
                    at_yaw_debug = args[ai + 1].parse().ok();
                    ai += 2;
                }
                "--minimap-full" => {
                    minimap_full = true;
                    ai += 1;
                }
                "--labels" => {
                    labels_debug = true;
                    ai += 1;
                }
                "--gta-event" if ai + 1 < args.len() => {
                    gta_event_debug = StreetEventKind::from_wire(&args[ai + 1]);
                    if gta_event_debug.is_none() {
                        eprintln!(
                            "Unknown --gta-event '{}'; expected turf_war | vip_cash_drop",
                            args[ai + 1]
                        );
                    }
                    mode = GameMode::Gta;
                    ai += 2;
                }
                "--lobby" => {
                    lobby_debug_open = true;
                    ai += 1;
                }
                "--squad" if ai + 1 < args.len() => {
                    squad_size = args[ai + 1]
                        .parse::<usize>()
                        .unwrap_or(2)
                        .clamp(1, crate::modes::RAID_MAX_SQUAD);
                    ai += 2;
                }
                "--raid-extract-open" => {
                    raid_debug_open = true;
                    start_raid = true;
                    ai += 1;
                }
                "--mode" if ai + 1 < args.len() => {
                    match GameMode::from_id(&args[ai + 1]) {
                        Some(GameMode::FreeForAll) => eprintln!(
                            "--mode ffa is a lobby mode; press [Z] and join an SFU room instead"
                        ),
                        Some(parsed) => mode = parsed,
                        None => eprintln!(
                            "Unknown --mode '{}'; expected bomb | hunt | gunrace | siege | gta",
                            args[ai + 1]
                        ),
                    }
                    ai += 2;
                }
                "--screenshot" if ai + 1 < args.len() => {
                    screenshot_path = Some(args[ai + 1].clone());
                    ai += 2;
                }
                "--cam-pos" if ai + 1 < args.len() => {
                    let parts: Vec<f32> = args[ai + 1]
                        .split(',')
                        .filter_map(|s| s.trim().parse().ok())
                        .collect();
                    if parts.len() == 3 {
                        cam_pos_ovr = Some(Vec3::new(parts[0], parts[1], parts[2]));
                        has_cam_ovr = true;
                    }
                    ai += 2;
                }
                "--cam-yaw" if ai + 1 < args.len() => {
                    cam_yaw_ovr = args[ai + 1].parse().unwrap_or(0.0);
                    has_cam_ovr = true;
                    ai += 2;
                }
                "--look-at" if ai + 1 < args.len() => {
                    let parts: Vec<f32> = args[ai + 1]
                        .split(',')
                        .filter_map(|s| s.trim().parse().ok())
                        .collect();
                    if parts.len() == 3 {
                        cam_look_at = Some(Vec3::new(parts[0], parts[1], parts[2]));
                        has_cam_ovr = true;
                    }
                    ai += 2;
                }
                "--cam-pitch" if ai + 1 < args.len() => {
                    cam_pitch_ovr = args[ai + 1].parse().unwrap_or(0.0);
                    has_cam_ovr = true;
                    ai += 2;
                }
                "--no-hud" => {
                    no_hud = true;
                    ai += 1;
                }
                "--hud" => {
                    screenshot_hud = true;
                    ai += 1;
                }
                "--show-player" => {
                    show_player_in_screenshot = true;
                    ai += 1;
                }
                "--test-shatter" => {
                    test_shatter = true;
                    ai += 1;
                }
                "--bullet-time" => {
                    test_bullet_time = true;
                    ai += 1;
                }
                "--test-tracer" => {
                    test_tracer = true;
                    ai += 1;
                }
                "--test-hp" => {
                    test_hp = true;
                    ai += 1;
                }
                "--character" if ai + 1 < args.len() => {
                    start_character = Some(CharacterChoice::from_str(&args[ai + 1]));
                    ai += 2;
                }
                "--pose" if ai + 1 < args.len() => {
                    screenshot_pose = match args[ai + 1].as_str() {
                        "idle" => Some(ScreenshotPose::Idle),
                        "aim" => Some(ScreenshotPose::Aim),
                        "run" => Some(ScreenshotPose::Run),
                        "sprint" => Some(ScreenshotPose::Sprint),
                        "crouch" => Some(ScreenshotPose::Crouch),
                        _ => None,
                    };
                    ai += 2;
                }
                "--present-mode" if ai + 1 < args.len() => {
                    render_options.present_mode = match args[ai + 1].as_str() {
                        "fifo" | "vsync" => PresentModePreference::Fifo,
                        "mailbox" => PresentModePreference::Mailbox,
                        "immediate" | "nosync" => PresentModePreference::Immediate,
                        _ => PresentModePreference::Auto,
                    };
                    ai += 2;
                }
                "--max-frame-latency" if ai + 1 < args.len() => {
                    render_options.max_frame_latency = args[ai + 1].parse::<u32>().ok();
                    ai += 2;
                }
                "--fps-cap" if ai + 1 < args.len() => {
                    fps_cap = args[ai + 1].parse::<f32>().ok().filter(|f| *f >= 5.0);
                    ai += 2;
                }
                "--no-postfx" => {
                    no_postfx = true;
                    ai += 1;
                }
                // 90s arcade pixel path: 480x270, nearest upscale,
                // 256-colour Bayer dither, no AA. Toggle in game with F7.
                "--retro" => {
                    retro = true;
                    ai += 1;
                }
                "--stats" => {
                    print_stats = true;
                    ai += 1;
                }
                // `--pass-costs`: request timestamp queries so a capture prints the
                // per-pass GPU cost. Capture/diagnostic only; off in normal play.
                "--pass-costs" => {
                    render_options.gpu_timestamps = true;
                    ai += 1;
                }
                // `--perf` turns on the W0 profiler without the legacy interval
                // line; the summary is printed on the same 120-frame cadence.
                "--perf" => {
                    diagnostics_enabled = true;
                    print_stats = true;
                    ai += 1;
                }
                "--quality" if ai + 1 < args.len() => {
                    match QualityPreset::from_id(&args[ai + 1]) {
                        Some(q) => quality_preset = q,
                        None => eprintln!(
                            "Unknown --quality '{}'; expected performance | standard | ultra",
                            args[ai + 1]
                        ),
                    }
                    ai += 2;
                }
                // `auto` follows the window resolution; presets pin the factor.
                "--ui-scale" if ai + 1 < args.len() => {
                    let raw = args[ai + 1].as_str();
                    if raw.eq_ignore_ascii_case("auto") {
                        ui_scale = None;
                    } else {
                        match raw.parse::<f32>() {
                            Ok(value) => ui_scale = Some(value.clamp(0.6, 2.0)),
                            Err(_) => eprintln!(
                                "Unknown --ui-scale '{raw}'; expected auto | 0.75 | 1.0 | 1.25 | 1.5"
                            ),
                        }
                    }
                    ai += 2;
                }
                "--screenshot-size" if ai + 1 < args.len() => {
                    let parts: Vec<u32> = args[ai + 1]
                        .split(['x', 'X', ','])
                        .filter_map(|s| s.trim().parse().ok())
                        .collect();
                    if parts.len() == 2 && parts[0] > 0 && parts[1] > 0 {
                        screenshot_size = Some((parts[0], parts[1]));
                    } else {
                        eprintln!("Unknown --screenshot-size '{}'; expected WxH", args[ai + 1]);
                    }
                    ai += 2;
                }
                "--ui-dpi" if ai + 1 < args.len() => {
                    ui_dpi = args[ai + 1].parse::<f32>().ok().filter(|dpi| *dpi > 0.1);
                    ai += 2;
                }
                "--font-diag" => {
                    font_diag = true;
                    ai += 1;
                }
                "--menu-screen" if ai + 1 < args.len() => {
                    menu_debug = match args[ai + 1].as_str() {
                        "main" => Some(MenuScreenDebug::Main),
                        "settings" => Some(MenuScreenDebug::Settings),
                        "modes" => Some(MenuScreenDebug::Modes),
                        "pause" => Some(MenuScreenDebug::Pause),
                        "lobby" => Some(MenuScreenDebug::Lobby),
                        "journal" => {
                            mode = GameMode::Gta;
                            gta_journal_debug = true;
                            Some(MenuScreenDebug::Journal)
                        }
                        "inventory" => Some(MenuScreenDebug::Inventory),
                        other => {
                            eprintln!(
                                "Unknown --menu-screen '{other}'; expected main | settings | modes | pause | lobby | journal | inventory"
                            );
                            None
                        }
                    };
                    ai += 2;
                }
                "--require-assets" => {
                    require_assets = true;
                    ai += 1;
                }
                // v0.2.4 E: flat-lit Hammer-style level editor.
                "--editor" => {
                    editor_requested = true;
                    mode = GameMode::Gta;
                    ai += 1;
                }
                // Chongqing CBD map editor (buildings, ground heights, props, vehicle/char spawns, custom heroes).
                "--editor-cq" | "--cq-editor" => {
                    cq_editor_requested = true;
                    mode = GameMode::Gta;
                    ai += 1;
                }
                "--editor-output" if ai + 1 < args.len() => {
                    editor_output = Some(std::path::PathBuf::from(&args[ai + 1]));
                    editor_requested = true;
                    mode = GameMode::Gta;
                    ai += 2;
                }
                "--editor-focus" if ai + 1 < args.len() => {
                    editor_focus = Some(args[ai + 1].clone());
                    editor_requested = true;
                    mode = GameMode::Gta;
                    ai += 2;
                }
                "--tod" if ai + 1 < args.len() => {
                    tod_override = args[ai + 1].parse::<f32>().ok().map(|t| t.rem_euclid(24.0));
                    ai += 2;
                }
                "--weather" if ai + 1 < args.len() => {
                    weather_override = match args[ai + 1].as_str() {
                        "clear" | "off" => Some(WeatherMode::Clear),
                        "snow" => Some(WeatherMode::Snow),
                        "rain" | "monsoon" => Some(WeatherMode::Monsoon),
                        other => {
                            eprintln!("Unknown --weather '{other}'; expected clear | snow | rain");
                            None
                        }
                    };
                    ai += 2;
                }
                "--exposure-lock" if ai + 1 < args.len() => {
                    match args[ai + 1].parse::<f32>() {
                        Ok(exposure) if exposure.is_finite() && exposure > 0.0 => {
                            exposure_lock_debug = Some(exposure);
                        }
                        _ => eprintln!(
                            "Invalid --exposure-lock '{}'; expected a positive EV number",
                            args[ai + 1]
                        ),
                    }
                    ai += 2;
                }
                "--debug-view" if ai + 1 < args.len() => {
                    debug_view_debug = match args[ai + 1].as_str() {
                        "off" => Some(DebugView::Off),
                        "roughness" => Some(DebugView::Roughness),
                        "emission" => Some(DebugView::Emission),
                        "cover" => Some(DebugView::Cover),
                        "wet_pool" | "wet-pool" => Some(DebugView::WetPool),
                        "geometric_up" | "geometric-up" => Some(DebugView::GeometricUp),
                        "street_env" | "street-env" => Some(DebugView::StreetEnv),
                        other => {
                            eprintln!(
                                "Unknown --debug-view '{other}'; expected off | roughness | \
                                 emission | cover | wet_pool | geometric_up | street_env"
                            );
                            None
                        }
                    };
                    ai += 2;
                }
                "--neutral-grade" => {
                    neutral_grade_debug = true;
                    ai += 1;
                }
                "--street-env-card" if ai + 1 < args.len() => {
                    street_env_card_debug = match args[ai + 1].as_str() {
                        "warm" => Some(StreetEnvCardShot::Warm),
                        "off" => Some(StreetEnvCardShot::Off),
                        other => {
                            eprintln!("Unknown --street-env-card '{other}'; expected warm | off");
                            None
                        }
                    };
                    ai += 2;
                }
                "--flashlight" => {
                    flashlight_on = true;
                    ai += 1;
                }
                "--laser" => {
                    laser_mode = 1;
                    ai += 1;
                }
                "--laser-ir" => {
                    laser_mode = 2;
                    ai += 1;
                }
                "--nvg" => {
                    view_mode = ViewMode::Nvg;
                    ai += 1;
                }
                "--thermal" => {
                    view_mode = ViewMode::Thermal;
                    ai += 1;
                }
                _ => ai += 1,
            }
        }
        // Release surface: the manifest owner selector is fixed to all five
        // districts. No environment variable or CLI flag can mask one; the
        // rejection capability exists only under `cfg(test)`.
        let district_selector = crate::w4_manifest::DistrictSelector::all_enabled();
        println!("[w4] {}", district_selector.summary());
        if test_hp {
            player.set_max_hp(10_000.0);
            println!("[test] player HP set to 10000");
        }
        // v0.2.4 A2/A3: one preflight over 9 base rigs + 4 fixers + 8
        // attachments before any GPU upload, then the strict/failure policy.
        let paths = crate::runtime_paths::RuntimePaths::global();
        let preflight = crate::character_custom::preflight_character_assets(paths);
        preflight.log(paths.root());
        if require_assets && !preflight.player_rig_ok {
            eprintln!(
                "[assets] FATAL --require-assets: player rig {} did not validate under {}",
                crate::character_custom::BASE_RIGS[0].glb,
                paths.root().display()
            );
            std::process::exit(1);
        }
        if !preflight.player_rig_ok && !preflight.fallback_rig_ok {
            eprintln!(
                "[assets] FATAL no loadable player rig ({}) and no fallback ({}); root {}",
                crate::character_custom::BASE_RIGS[0].glb,
                crate::character_rig::FALLBACK_RIG_PATH,
                paths.root().display()
            );
            std::process::exit(1);
        }
        let cam_override = if let Some(target) = cam_look_at {
            // Capture-only aim: derive yaw/pitch from a world point so a shot can
            // face a landmark without hand-tuning angles.  Defaults to the active
            // city's spawn eye when no `--cam-pos` was given; HK falls back to the
            // old capture default.
            let position = cam_pos_ovr.unwrap_or_else(|| {
                if crate::city_chunks::geography_cq::active() {
                    crate::city_chunks::geography_cq::spawn_eye()
                } else {
                    Vec3::new(0.0, 1.7, -36.0)
                }
            });
            let dir = (target - position).normalize_or_zero();
            let yaw = (-dir.x).atan2(-dir.z);
            let pitch = dir.y.clamp(-1.0, 1.0).asin();
            Some((position, yaw, pitch))
        } else if has_cam_ovr {
            Some((
                cam_pos_ovr.unwrap_or(Vec3::new(0.0, 1.7, -36.0)),
                cam_yaw_ovr,
                cam_pitch_ovr,
            ))
        } else {
            None
        };

        // v0.2.7 W1: development-only pick/overlay. Off unless a `--v027-overlay*`
        // flag is present; it never changes the drawn frame except through the
        // explicit group toggles.
        let v027 = crate::v027_overlay::OverlayArgs::parse(&args);
        if let Some(overlay) = &v027 {
            println!(
                "[v027-overlay] development-only overlay build_sha={} hide={} pick={} cpu={} capture={}",
                crate::v027_overlay::BUILD_SHA,
                if overlay.hide.is_empty() {
                    "none".to_string()
                } else {
                    overlay
                        .hide
                        .hidden()
                        .iter()
                        .map(|group| group.id())
                        .collect::<Vec<_>>()
                        .join("+")
                },
                overlay.pick,
                overlay.cpu,
                overlay
                    .capture_dir
                    .as_ref()
                    .map(|dir| dir.display().to_string())
                    .unwrap_or_else(|| "none".to_string()),
            );
        }

        // Automated screenshot runs bypass the splash so existing capture
        // tooling keeps producing in-game frames.
        let mut menu = SplashMenu::new();
        menu.seed_character_choice(start_character.unwrap_or(CharacterChoice::Sul));
        // The launch selector opens on the map this process booted with, so
        // `--map` / `GTCSA_MAP` still act as overrides.
        menu.seed_map_choice(
            MapChoice::from_id(if crate::city_chunks::geography_cq::active() {
                crate::city_chunks::geography_cq::MAP_ID
            } else {
                crate::city_chunks::geography_cq::DEFAULT_MAP_ID
            }),
            crate::city_chunks::geography_cq::map_was_explicitly_requested(),
        );
        if screenshot_path.is_some() {
            menu.close();
        }

        let sfu_url =
            std::env::var("GTCSA_SFU_URL").unwrap_or_else(|_| DEFAULT_SFU_URL.to_string());
        let default_user = std::env::var("USER")
            .unwrap_or_else(|_| "Player".to_string())
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .take(16)
            .collect::<String>();

        let mode_state = crate::modes::ModeState::new(mode, &[0]);

        let mut app = Self {
            window: None,
            renderer: None,
            audio: AudioSystem::new(),
            input: InputState::default(),
            timestep,
            physics,
            destruction,
            map: None,
            player,
            body_yaw_vel: 0.0,
            sim_anim_time: 0.0,
            character_rig: None,
            char_templates: None,
            fixer_templates: None,
            gta_character_templates: None,
            gta_boss: None,
            selected_char: None,
            net: None,
            lobby_mode: GameMode::FreeForAll,
            lobby_raid: false,
            net_mode: None,
            net_mode_state: None,
            remotes: HashMap::new(),
            net_send_accum: 0.0,
            mode_state_send_accum: 0.0,
            net_gta_seq: 0,
            mp_respawn_timer: 0.0,
            sfu_url,
            lobby_open: false,
            lobby_focus_code: true,
            lobby_username: if default_user.is_empty() {
                "Player".into()
            } else {
                default_user
            },
            lobby_code: "1234".into(),
            lobby_status: String::new(),
            bots,
            ballistics: BallisticsSystem::new(),
            explosives: ExplosivesSystem::new(),
            gunship: GunshipState::new(),
            match_state: MatchState::new(),
            mode_state,
            prev_fire_down: false,
            queued_fire_click: false,
            window_focused: true,
            player_move_dir: Vec3::ZERO,
            ambient_neon_timer: 8.0,
            ambient_skytrain_timer: 18.0,
            screenshot_path,
            screenshot_size,
            ui_dpi,
            font_diag,
            menu_debug,
            cam_override,
            no_hud,
            screenshot_hud,
            show_player_in_screenshot,
            screenshot_pose,
            test_shatter,
            test_bullet_time,
            test_tracer,
            start_character,
            warmup_frames: 0,
            render_options,
            fps_cap,
            no_postfx,
            retro,
            print_stats,
            diagnostics_enabled: diagnostics_enabled || print_stats,
            perf: PerfDiagnostics::new(diagnostics_enabled || print_stats),
            last_residency_uploads: 0,
            last_residency_evictions: 0,
            tod_override,
            weather_override,
            exposure_lock_debug,
            debug_view_debug,
            neutral_grade_debug,
            street_env_card_debug,
            flashlight_on,
            laser_mode,
            view_mode,
            building_labels: None,
            building_labels_on: labels_debug,
            last_frame_start: Instant::now(),
            stats_time: 0.0,
            stats_frames: 0,
            last_draw_counts: (0, 0),
            menu,
            settings: SettingsValues {
                ui_scale,
                ..SettingsValues::default()
            },
            pause_open: false,
            pause_menu: PauseMenu::new(),
            fresh_start_after_menu: false,
            exit_requested: false,
            quality_preset,
            raid: None,
            raid_seed: 0x9E37_79B9_7F4A_7C15,
            raid_squad_size: squad_size,
            raid_auto_start: start_raid,
            raid_debug_open,
            raid_stash: MemoryStash::default(),
            raid_stash_credits: 0,
            raid_settled: false,
            raid_smoke_accum: 0.0,
            raid_container_anchors: Vec::new(),
            raid_extract_positions: [Vec3::ZERO; 3],
            gta_stash: FileGtaStash::open(),
            gta_response: GtaResponse::new(),
            gta_journal_open: false,
            gta_journal_index: 0,
            gta_save_accum: 0.0,
            gta_prompt: None,
            gta_heat_debug,
            gta_journal_debug,
            gta_prop_sites: Vec::new(),
            gta_gang_bots: Vec::new(),
            pending_gta_patrols: Vec::new(),
            gta_patrols: Vec::new(),
            gta_spawned_cohorts: Vec::new(),
            gta_view_debug,
            drive_debug,
            at_debug,
            at_yaw_debug,
            warmup_override,
            gta_event_debug,
            gta_hold: None,
            gta_prop_debug,
            gta_hold_demo,
            gta_alarm_demo,
            gta_disable_demo,
            gta_transport_demo,
            gta_police_demo,
            character_demo,
            police_demo_force: None,
            cyber_vehicles: None,
            cq_crowd_timer: 0.0,
            subway: None,
            police_vehicle_assets: [None, None, None],
            police_vehicles: Vec::new(),
            police_unit_seq: 0,
            police_encounter: None,
            police_contact_shot: false,
            police_officer_templates: [None, None, None],
            pending_gta_events: Vec::new(),
            lobby_debug_open,
            city_map: None,
            lane_index: None,
            lane_network: None,
            ambient_traffic: None,
            vehicles: VehicleManager::new(),
            gunship_target_ids: Vec::new(),
            cbd_taxi_ids: Vec::new(),
            vehicle_registry: crate::vehicles::VehicleRegistry::new(),
            assets_fallback: false,
            vehicle_sets: HashMap::new(),
            street_props: Vec::new(),
            chase_camera: None,
            vehicle_input: VehicleInput::NEUTRAL,
            car_impact_cooldown: 0.0,
            vehicle_door_anim: None,
            vehicle_deform: crate::vehicle_deform::VehicleDeformPool::default(),
            pending_vehicle_impacts: Vec::new(),
            occluders_scratch: Vec::new(),
            minimap_renderer: engine_render::MinimapRenderer::new(Default::default()),
            minimap_data: engine_render::MinimapData::default(),
            minimap_overview: engine_render::MinimapData::default(),
            minimap_full,
            map_zoom: 2.5,
            map_pan_offset: glam::Vec2::ZERO,
            map_dragging: false,
            map_last_drag_px: (0.0, 0.0),
            player_appearance: CharacterAppearance::default(),
            inventory: Inventory::new(),
            cursor_px: (0.0, 0.0),
            appearance_cache: AppearanceMaterialCache::new(64),
            attachments: None,
            vehicle_locks: HashMap::new(),
            editor: None,
            cq_editor: None,
            cq_editor_requested,
            cq_editor_rmb: false,
            cq_editor_pan: false,
            cq_drag_handle: None,
            cq_last_cursor_px: (0.0, 0.0),
            editor_requested: editor_requested || editor_focus.is_some(),
            editor_output,
            editor_focus,
            editor_mesh: usize::MAX,
            editor_material: 0,
            district_selector,
            v027,
            v027_runtime: None,
            v027_last_pick_s: f32::NEG_INFINITY,
        };
        // The stored outfit seeds the local player; profiles written before
        // v0.2.13 fall back to the bare boot look (no cap, no backpack).
        app.player_appearance = app
            .gta_stash
            .load_profile()
            .appearance
            .unwrap_or_else(CharacterAppearance::player_default)
            .sanitized();
        // The inventory mirrors that look, so a stored outfit opens the panel with
        // its worn rows marked instead of silently unequipping them.
        app.inventory = Inventory::from_appearance(&app.player_appearance);
        println!(
            "[appearance] local headwear={} back_gear={} outfit={}/{}",
            app.player_appearance.headwear_id,
            app.player_appearance.back_gear_id,
            app.player_appearance.top_palette_idx,
            app.player_appearance.bottom_palette_idx
        );
        // `--menu-screen` opens a splash page or modal for screenshot runs.
        if app.screenshot_path.is_some() {
            match app.menu_debug {
                Some(MenuScreenDebug::Main) => app.menu.open_at(SplashScreen::Main),
                Some(MenuScreenDebug::Settings) => app.menu.open_at(SplashScreen::Settings),
                Some(MenuScreenDebug::Modes) => app.menu.open_at(SplashScreen::ModeSelect),
                Some(MenuScreenDebug::Pause) => app.pause_open = true,
                Some(MenuScreenDebug::Lobby) => app.lobby_open = true,
                Some(MenuScreenDebug::Journal) => {
                    app.gta_journal_open = true;
                    app.mode_state = ModeState::new(GameMode::Gta, &[0]);
                }
                Some(MenuScreenDebug::Inventory) => app.inventory.open(),
                None => {}
            }
        }
        app
    }

    fn toggle_cursor_lock(&mut self, lock: bool) {
        let want_lock = lock
            && self.window_focused
            && !self.pause_open
            && !self.exit_requested
            && !self.menu.is_open();
        if self.input.cursor_locked == want_lock {
            return;
        }
        if let Some(win) = &self.window {
            if want_lock {
                let _ = win
                    .set_cursor_grab(CursorGrabMode::Locked)
                    .or_else(|_| win.set_cursor_grab(CursorGrabMode::Confined));
                win.set_cursor_visible(false);
            } else {
                let _ = win.set_cursor_grab(CursorGrabMode::None);
                win.set_cursor_visible(true);
            }
            self.input.cursor_locked = want_lock;
        }
    }

    /// Copies the live renderer/match settings into the menu model so the
    /// Settings page always shows the values currently in use.
    fn sync_settings_from_scene(&mut self) {
        if let Some(r) = &self.renderer {
            let mut settings = SettingsValues::from_scene(
                r.weather.time_of_day,
                r.weather.snow_intensity,
                r.post.fxaa_enabled,
                self.match_state.auto_daylight,
                r.quality_preset,
            );
            // The UI-scale choice is a pure menu/HUD preference, not a scene
            // value, so it survives the scene -> menu sync.
            settings.ui_scale = self.settings.ui_scale;
            self.settings = settings;
        }
    }

    /// Applies a quality preset to every subsystem it drives, including the
    /// physics debris budget that lives outside `engine_render`.
    fn apply_quality_preset(&mut self, preset: QualityPreset) {
        if let Some(r) = &mut self.renderer {
            r.apply_quality(preset);
        }
        self.destruction
            .set_debris_cap(preset.settings().debris_cap as usize);
        self.quality_preset = preset;
    }

    /// Applies only the quality-related parts of `settings`, leaving the
    /// independent weather/time knobs untouched (used by F4 and the pause menu).
    fn apply_quality_from_settings(&mut self) {
        let preset = self.settings.quality;
        self.apply_quality_preset(preset);
        if let Some(r) = &mut self.renderer {
            r.post.fxaa_enabled = self.settings.fxaa_enabled;
        }
    }

    /// Applies menu settings to the existing engine knobs (the same ones the
    /// F1/F2/F3 in-game hotkeys drive).
    fn apply_settings_to_scene(&mut self) {
        self.apply_quality_preset(self.settings.quality);
        if let Some(r) = &mut self.renderer {
            r.weather.time_of_day = self.settings.time_of_day.rem_euclid(24.0);
            r.weather.snow_intensity = self.settings.snow_intensity.clamp(0.0, 1.0);
            r.post.fxaa_enabled = self.settings.fxaa_enabled;
        }
        self.match_state.auto_daylight = self.settings.auto_daylight;
    }

    /// Re-execs the game when the launch selector chose a different city.
    ///
    /// The city documents, chunk meshes, colliders and spawn are built once at
    /// boot, so the selector hands its choice to the exact `--map` path the CLI
    /// uses and the new process boots that city. Returns true when a relaunch
    /// was started, and the caller must stop.
    fn relaunch_for_selected_map(&self, mode: GameMode, character: CharacterChoice) -> bool {
        let desired = self.menu.map_choice_for_mode(mode);
        let active = if crate::city_chunks::geography_cq::active() {
            MapChoice::Chongqing
        } else {
            MapChoice::HongKong
        };
        if desired == active {
            return false;
        }
        let exe = match std::env::current_exe() {
            Ok(exe) => exe,
            Err(err) => {
                eprintln!("[map] cannot resolve the executable for a map relaunch: {err}");
                return false;
            }
        };
        // Drop any old selector flags so the child has exactly one map choice.
        let mut filtered = Vec::new();
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            if arg == "--map" || arg == "--menu-screen" || arg == "--character" {
                let _ = args.next();
                continue;
            }
            if arg.starts_with("--map=")
                || arg.starts_with("--menu-screen=")
                || arg.starts_with("--character=")
            {
                continue;
            }
            filtered.push(arg);
        }
        filtered.push("--map".to_string());
        filtered.push(desired.id().to_string());
        filtered.push("--character".to_string());
        filtered.push(character.as_str().to_string());
        match std::process::Command::new(&exe).args(&filtered).spawn() {
            Ok(_) => {
                println!("[map] relaunching into {}", desired.id());
                std::process::exit(0);
            }
            Err(err) => {
                eprintln!("[map] could not relaunch into {}: {err}", desired.id());
                false
            }
        }
    }

    fn start_single_player(&mut self, mode: GameMode) {
        let character = self.menu.selected_character();
        // The launch selector reuses the `--map` path: when the chosen city is
        // not the one this process booted, relaunch into it before touching the
        // match state. Since v0.2.13 the boot city is Chongqing, so picking
        // Hong Kong (or a stored override) is what triggers the relaunch.
        if self.relaunch_for_selected_map(mode, character) {
            return;
        }
        if self.selected_char != Some(character) {
            self.select_local_character(character);
        }
        self.menu.close();
        self.lobby_open = false;
        self.match_state.buy_menu_open = false;
        self.raid = None;
        if self.fresh_start_after_menu || self.mode() != mode {
            self.mode_state = ModeState::new(mode, &[0]);
            self.setup_mode_world();
        }
        self.fresh_start_after_menu = false;
        self.toggle_cursor_lock(true);
    }

    fn open_multiplayer_lobby(&mut self) {
        self.menu.close();
        self.lobby_open = true;
        self.lobby_focus_code = true;
        self.lobby_status = "SELECT A CHARACTER AND PRESS ENTER TO JOIN  [F4]-[F8] MODE".into();
        self.toggle_cursor_lock(false);
    }

    fn handle_menu_input(&mut self, event_loop: &ActiveEventLoop, code: KeyCode) {
        // Outfit row keys: `[C]` cycles the colourway, `[H]` the headwear and
        // `[B]` the back gear, matching the hint the splash row prints.
        match code {
            KeyCode::KeyC => {
                self.cycle_player_outfit();
                return;
            }
            KeyCode::KeyH => {
                self.cycle_player_headwear();
                return;
            }
            KeyCode::KeyB => {
                self.cycle_player_back_gear();
                return;
            }
            _ => {}
        }
        let nav = match code {
            KeyCode::ArrowUp | KeyCode::KeyW => MenuNav::Up,
            KeyCode::ArrowDown | KeyCode::KeyS => MenuNav::Down,
            KeyCode::ArrowLeft | KeyCode::KeyA => MenuNav::Left,
            KeyCode::ArrowRight | KeyCode::KeyD => MenuNav::Right,
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space => MenuNav::Confirm,
            KeyCode::Escape => MenuNav::Back,
            KeyCode::KeyR => MenuNav::Reset,
            KeyCode::Digit1 => MenuNav::Digit(1),
            KeyCode::Digit2 => MenuNav::Digit(2),
            KeyCode::Digit3 => MenuNav::Digit(3),
            KeyCode::Digit4 => MenuNav::Digit(4),
            KeyCode::Digit5 => MenuNav::Digit(5),
            KeyCode::Digit6 => MenuNav::Digit(6),
            _ => return,
        };
        let previous_character = self.menu.selected_character();
        let action = self.menu.handle(nav, &mut self.settings);
        let selected_character = self.menu.selected_character();
        if selected_character != previous_character {
            self.select_local_character(selected_character);
        }
        match action {
            MenuAction::StartSinglePlayer(mode) => self.start_single_player(mode),
            MenuAction::OpenMultiplayer => self.open_multiplayer_lobby(),
            MenuAction::OpenSettings => self.sync_settings_from_scene(),
            MenuAction::Quit => {
                self.flush_gta_profile();
                event_loop.exit();
            }
            MenuAction::None | MenuAction::CloseSettings => {}
        }
        if self.menu.is_open() && self.menu.screen() == SplashScreen::Settings {
            self.apply_settings_to_scene();
        }
    }

    fn select_local_character(&mut self, ch: CharacterChoice) {
        self.selected_char = Some(ch);
        if let (Some(r), Some(tpls)) = (&mut self.renderer, &self.char_templates) {
            if let Some(rig) = tpls.instantiate(r, ch) {
                self.character_rig = Some(rig);
            }
        }
        if let Some(nc) = &mut self.net {
            nc.send_char_select(ch);
        }
    }

    fn mode(&self) -> GameMode {
        self.mode_state.mode()
    }

    fn setup_mode_world(&mut self) {
        // CQ has no ambient traffic or authored actors outside GTA. Its GTA
        // sandbox adds the lone neutral Ronan civilian around the monument.
        if crate::city_chunks::geography_cq::active() {
            if self.mode() == GameMode::Gta {
                self.start_gta_sandbox();
                return;
            }
            for bot in &mut self.bots {
                bot.alive = false;
                bot.sync_colliders(&mut self.physics);
            }
            self.match_state.phase = RoundPhase::Live;
            self.match_state.timer = 0.0;
            self.match_state.killfeed.clear();
            self.match_state.status_banner = String::from("CHONGQING - JIEFANGBEI CBD - FREE ROAM");
            self.player.slots = [
                Some(WeaponInstance::new(WeaponKind::Ak47)),
                Some(WeaponInstance::new(WeaponKind::Deagle)),
                Some(WeaponInstance::new(WeaponKind::RocketLauncher)),
                Some(WeaponInstance::new(WeaponKind::HeGrenade)),
            ];
            self.player.active_slot = 0;
            self.player.scoped = false;
            return;
        }
        // v0.2.4 C2: the mode owns the HP/armour ceilings, so switching into or
        // out of GTA can never leak 420 maxima into another mode.
        let mode = self.mode();
        crate::modes::apply_mode_loadout(&mut self.player, mode);
        match self.mode() {
            GameMode::Hunt => self.start_hunt_run(),
            GameMode::GunRace | GameMode::CoopSiege => {
                for bot in &mut self.bots {
                    bot.alive = false;
                    bot.sync_colliders(&mut self.physics);
                }
                // Keep the round live so the mode HUD (tier/leader or core
                // waves) is visible; the banner asks for a room instead.
                self.match_state.phase = RoundPhase::Live;
                self.match_state.status_banner = format!(
                    "{} - MULTIPLAYER ROOM REQUIRED [Z]",
                    self.mode().display_name()
                );
            }
            // v0.2.2 open city: Central spawn, GTA rules, wanted response.
            GameMode::Gta => self.start_gta_sandbox(),
            _ => {}
        }
    }

    /// Boots the v0.2.2 GTA sandbox: Central spawn, persisted wallet/rep/stash,
    /// an empty wanted meter, street events and the response spawner. Used by
    /// the splash select, `--mode gta` / `--gta` and a GTA SFU room join.
    fn start_gta_sandbox(&mut self) {
        let Some(map) = self.map.as_ref() else { return };
        let spawn = self.gta_spawn_point(&map.spawn_ct);
        self.raid = None;
        self.raid_settled = false;
        self.mode_state = crate::modes::ModeState::Gta(GtaState::new());
        if let Some(gta) = self.mode_state.gta_mut() {
            gta.load_profile(&self.gta_stash);
            if let Some(stars) = self.gta_heat_debug {
                gta.wanted.set_stars(stars);
            }
        }
        crate::modes::respawn_gta(&mut self.player, spawn);
        if !self.cq_editor_requested {
            self.audio.radio_start();
        }
        // Start GTA mode at golden-hour sunset by default (an explicit --tod wins).
        let start_tod = self.tod_override.unwrap_or(17.8);
        self.settings.time_of_day = start_tod;
        if let Some(r) = &mut self.renderer {
            r.weather.time_of_day = start_tod;
        }
        self.player.money = self.mode_state.gta().map_or(0, |gta| gta.cash);
        self.player.slots = [
            Some(WeaponInstance::new(WeaponKind::Ak47)),
            Some(WeaponInstance::new(WeaponKind::Deagle)),
            Some(WeaponInstance::new(WeaponKind::RocketLauncher)),
            Some(WeaponInstance::new(WeaponKind::HeGrenade)),
        ];
        self.player.active_slot = 0;
        self.player.scoped = false;
        self.player.kills = 0;
        self.player.deaths = 0;
        self.match_state.buy_menu_open = false;
        for bot in &mut self.bots {
            bot.alive = false;
            bot.sync_colliders(&mut self.physics);
        }
        // Re-entering GTA must not accumulate the previous run's gang bodies:
        // keep the four base slots, drop the extra cohort slots.
        self.bots.truncate(4);
        self.gta_response.clear();
        // W5 mode-exit hard reset: a fresh sandbox retires every dispatch and
        // hands its hull back to the registry, so abandoned police cars from a
        // previous run cannot survive into the new session.
        for index in (0..self.police_vehicles.len()).rev() {
            self.withdraw_police_vehicle(index, "mode restart");
        }
        self.police_encounter = None;
        self.gta_journal_open = self.gta_journal_debug;
        self.gta_journal_index = 0;
        self.gta_prompt = None;
        self.gta_hold = None;
        self.gta_gang_bots.clear();
        self.pending_gta_patrols.clear();
        self.gta_patrols.clear();
        self.gta_spawned_cohorts.clear();
        self.gta_boss = None;
        self.gta_save_accum = 0.0;
        self.match_state.phase = RoundPhase::Live;
        self.match_state.timer = 0.0;
        self.match_state.killfeed.clear();
        self.match_state.status_banner =
            String::from("GTA: OPEN CITY - [J] FIXER JOURNAL  [E] INTERACT  [F8] GTA");
        println!("[gta] profile store {}", self.gta_stash.path().display());
        if crate::city_chunks::geography_cq::active() {
            self.match_state.status_banner =
                String::from("GTA: CQ FREE ROAM - RONAN CIVILIAN - RADIO [P] [F9/F10]");
            self.spawn_cq_ronan_civilian();
            self.spawn_cq_ambient_npcs();
            self.spawn_gunship_police_targets();
            println!(
                "[gta] CQ sandbox active; HK-only contacts, robbery props and faction patrols skipped"
            );
            return;
        }
        self.register_gta_robbery_props();
        self.spawn_gta_fixers();
        self.spawn_gta_gang_patrols();
        self.spawn_gta_transport();
        self.validate_gta_transport_route();
        self.force_gta_event_debug();
        self.sync_gta_response();
        self.apply_gta_demo_setup();
        self.stage_character_demo();
    }

    /// v0.2.14: a handful of stationary police cars around 解放碑 square and
    /// along the Zourong gold-route leg, using the existing patrol-car GLB and
    /// the normal vehicle hull path so they dent, catch fire and explode like
    /// every other car.
    fn spawn_gunship_police_targets(&mut self) {
        use crate::city_chunks::geography_cq as cq;
        if !cq::active() {
            return;
        }
        for id in self.gunship_target_ids.drain(..) {
            self.vehicles.despawn(&mut self.physics, id);
        }
        // (x, z, yaw). Four ring the 106 x 102 m square outside the 22 m
        // monument clear zone; two sit on the Zourong section the gold route
        // starts on. Ground height is ray-cast from above the CQ ridge so the
        // 80-100 m datum and the sloped Zourong leg both land on the deck.
        const SLOTS: [(f32, f32, f32); 6] = [
            (cq::MONUMENT_X + 34.0, cq::MONUMENT_Z + 4.0, 1.45),
            (cq::MONUMENT_X - 30.0, cq::MONUMENT_Z - 12.0, -1.55),
            (cq::MONUMENT_X + 2.0, cq::MONUMENT_Z - 36.0, 0.05),
            (cq::MONUMENT_X - 8.0, cq::MONUMENT_Z + 33.0, 3.10),
            (430.0, 737.5, -2.10),
            (405.0, 722.5, -2.10),
        ];
        let mut spawned = 0usize;
        for (x, z, yaw) in SLOTS {
            let Some(rig) = self.vehicles.rig_for(VehicleKind::PatrolCar) else {
                println!("[gunship] WARN patrol car rig unavailable; no targets spawned");
                break;
            };
            // CQ sits 80-100 m above the river datum, so the HK fleet probe
            // (a 12 m ray) would miss and report 0. Cast from above the ridge.
            let ground = engine_physics::cast_ray_world(
                &self.physics,
                Vec3::new(x, 480.0, z),
                Vec3::NEG_Y,
                600.0,
            )
            .map(|hit| hit.pos.y)
            .unwrap_or_else(|| {
                crate::city_chunks::geography_cq::chunk_ground_y(x, z).unwrap_or(0.0)
            });
            let id = self.vehicles.spawn(
                &mut self.physics,
                VehicleKind::PatrolCar,
                rig,
                Vec3::new(x, ground, z),
                yaw,
                Occupant::Empty,
            );
            if let Some(actor) = self.vehicles.actor_mut(id) {
                actor.siren_on = false;
                actor.lights_on = false;
            }
            self.gunship_target_ids.push(id);
            spawned += 1;
        }
        println!(
            "[gunship] police targets spawned={spawned} square=4 gold_route=2 ground_probe=ray_down"
        );
        for id in self.cbd_taxi_ids.drain(..) {
            self.vehicles.despawn(&mut self.physics, id);
        }
        // Parked drivable & destructible Tokyo taxis along the CBD streets.
        const TAXI_SLOTS: [(f32, f32, f32); 4] = [
            (378.5, 676.0, 0.62),  // Zourong Rd NE (near Times Square / GUCCI)
            (333.5, 725.0, -2.52), // Zourong Rd SW (near Chongbai / SE Corner)
            (387.5, 712.5, -1.04), // Minquan Rd SE apron
            (319.0, 681.5, 2.08),  // Minquan Rd NW (near Apple Store)
        ];
        let mut taxis_spawned = 0usize;
        for (x, z, yaw) in TAXI_SLOTS {
            let Some(rig) = self.vehicles.rig_for(VehicleKind::HkTaxi) else {
                println!("[taxi] WARN hk_taxi rig unavailable; no CBD taxis spawned");
                break;
            };
            let ground = engine_physics::cast_ray_world(
                &self.physics,
                Vec3::new(x, 480.0, z),
                Vec3::NEG_Y,
                600.0,
            )
            .map(|hit| hit.pos.y)
            .unwrap_or_else(|| {
                crate::city_chunks::geography_cq::chunk_ground_y(x, z).unwrap_or(0.0)
            });
            let id = self.vehicles.spawn(
                &mut self.physics,
                VehicleKind::HkTaxi,
                rig,
                Vec3::new(x, ground, z),
                yaw,
                Occupant::Empty,
            );
            if let Some(actor) = self.vehicles.actor_mut(id) {
                actor.lights_on = true;
            }
            self.cbd_taxi_ids.push(id);
            taxis_spawned += 1;
        }
        println!("[taxi] CBD Tokyo taxis spawned={taxis_spawned} (drivable & destructible)");
        // Parked drivable & destructible large white cyber sedans (`cyber_coupe`).
        const SEDAN_SLOTS: [(f32, f32, f32); 3] = [
            (389.7, 722.4, -1.04), // Minquan Rd SE curb
            (385.0, 662.0, 0.62),  // Zourong Rd NE curb
            (323.2, 733.6, -2.52), // Zourong Rd SW curb
        ];
        let mut sedans_spawned = 0usize;
        for (x, z, yaw) in SEDAN_SLOTS {
            let Some(rig) = self.vehicles.rig_for(VehicleKind::CyberCoupe) else {
                println!("[sedan] WARN cyber_coupe rig unavailable; no CBD sedans spawned");
                break;
            };
            let ground = engine_physics::cast_ray_world(
                &self.physics,
                Vec3::new(x, 480.0, z),
                Vec3::NEG_Y,
                600.0,
            )
            .map(|hit| hit.pos.y)
            .unwrap_or_else(|| {
                crate::city_chunks::geography_cq::chunk_ground_y(x, z).unwrap_or(0.0)
            });
            let id = self.vehicles.spawn(
                &mut self.physics,
                VehicleKind::CyberCoupe,
                rig,
                Vec3::new(x, ground, z),
                yaw,
                Occupant::Empty,
            );
            if let Some(actor) = self.vehicles.actor_mut(id) {
                actor.lights_on = true;
            }
            self.cbd_taxi_ids.push(id);
            sedans_spawned += 1;
        }
        println!(
            "[sedan] CBD white cyber sedans spawned={sedans_spawned} (drivable & destructible)"
        );
    }

    fn spawn_cq_ronan_civilian(&mut self) {
        use crate::city_chunks::geography_cq as cq;
        let mut route = cq::ronan_monument_walk_route();
        for p in &mut route {
            let hint_y = cq::terrain_y(p.x, p.z);
            p.y = Bot::resolve_spawn_ground_y(&self.physics, p.x, p.z, hint_y);
        }
        let spawn = route[0];
        let index = if let Some(index) = self.bots.iter().position(|bot| bot.name == "RONAN") {
            self.bots[index].respawn(&mut self.physics, spawn);
            index
        } else {
            let index = self.bots.len();
            self.bots.push(Bot::spawn_with_profile(
                &mut self.physics,
                index as u32,
                String::from("RONAN"),
                Team::T,
                spawn,
                1,
                BotProfile::CyberRunner,
            ));
            index
        };

        let bot = &mut self.bots[index];
        bot.profile = BotProfile::CyberRunner;
        bot.weapon = WeaponKind::Deagle;
        bot.hp = 100.0;
        bot.max_hp = 100.0;
        bot.armor = 0.0;
        bot.has_helmet = false;
        bot.neutral_until_attacked = true;
        bot.hide_weapon_until_attacked = true;
        bot.patrol_route = route.into();
        bot.patrol_speed_scale = 0.42;
        bot.waypoint_idx = 1;
        bot.tint = Vec3::ONE;
        bot.sync_colliders(&mut self.physics);

        if bot.rig.is_none() {
            let rig = match (self.renderer.as_mut(), self.char_templates.as_ref()) {
                (Some(renderer), Some(templates)) => {
                    templates.instantiate(renderer, CharacterChoice::Ronan)
                }
                _ => None,
            };
            if let Some(rig) = rig {
                bot.set_rig(rig);
                bot.sync_colliders(&mut self.physics);
            } else {
                eprintln!("[gta] WARN Ronan civilian rig could not be instantiated");
            }
        }
        println!(
            "[gta] neutral civilian RONAN strolling around Jiefangbei; pistol draws when provoked"
        );
    }

    /// Spawns 3-5 varied, animated ambient NPCs around the Jiefangbei CBD
    /// plaza using our 17-bone roster (`silver_fox`, `cyber_runner`,
    /// `auntie_mei`, `kieran_vance`, `zero_nine`, `big_fai`): a talking pair,
    /// GTA-style ambient crowd for Chongqing CBD: spawns our 5 newly imported
    /// rigged characters (boxer, business woman, hiker, man in t-shirt, ninja)
    /// alongside the existing CBD characters, assigning walking, standing,
    /// talking-pair, and crouched/seated-rest behaviors.
    fn spawn_cq_ambient_npcs(&mut self) {
        use crate::city_chunks::geography_cq as cq;
        use rand::seq::SliceRandom;
        let mut roster = [
            (
                "assets/characters/crowd/boxer.glb",
                BotProfile::CyberRunner,
            ),
            (
                "assets/characters/crowd/business_woman.glb",
                BotProfile::SilverFox,
            ),
            (
                "assets/characters/crowd/hiker.glb",
                BotProfile::CyberRunner,
            ),
            (
                "assets/characters/crowd/man_tshirt.glb",
                BotProfile::CyberRunner,
            ),
            (
                "assets/characters/crowd/ninja.glb",
                BotProfile::CyberRunner,
            ),
            (
                "assets/characters/silver_fox/silver_fox.glb",
                BotProfile::SilverFox,
            ),
            (
                "assets/characters/cyber_runner/cyber_runner.glb",
                BotProfile::CyberRunner,
            ),
            (
                "assets/characters/auntie_mei/auntie_mei.glb",
                BotProfile::CyberRunner,
            ),
            (
                "assets/characters/kieran_vance/kieran_vance.glb",
                BotProfile::CyberRunner,
            ),
            (
                "assets/characters/zero_nine/zero_nine.glb",
                BotProfile::CyberRunner,
            ),
            (
                "assets/characters/big_fai/big_fai.glb",
                BotProfile::CyberRunner,
            ),
        ];
        let mut rng = rand::rng();
        roster.shuffle(&mut rng);

        // Load each GLB once so we never duplicate texture VRAM on 16 GB machines;
        // extra corridor NPCs instantiate lightweight dynamic vertex buffers.
        let mut templates: Vec<Option<RiggedCharacter>> = Vec::with_capacity(roster.len());
        if let Some(renderer) = self.renderer.as_mut() {
            for &(glb_path, _) in &roster {
                templates.push(RiggedCharacter::load(renderer, std::path::Path::new(glb_path)));
            }
        } else {
            templates.resize_with(roster.len(), || None);
        }

        let mut ring = cq::ronan_monument_walk_route();
        for p in &mut ring {
            let hint_y = cq::terrain_y(p.x, p.z);
            p.y = Bot::resolve_spawn_ground_y(&self.physics, p.x, p.z, hint_y);
        }
        let center_y = ring[0].y;
        let plaza_center = Vec3::new(
            ring.iter().map(|p| p.x).sum::<f32>() / ring.len() as f32,
            center_y,
            ring.iter().map(|p| p.z).sum::<f32>() / ring.len() as f32,
        );
        let lots = cq::lot_aabbs();
        let (bmin, bmax) = cq::playable_bounds();
        let is_blocked_xz = |x: f32, z: f32| -> bool {
            if x < bmin.x + 12.0 || x > bmax.x - 12.0 || z < bmin.z + 12.0 || z > bmax.z - 12.0 {
                return true;
            }
            lots.iter().any(|a| {
                x >= a.min.x - 1.5
                    && x <= a.max.x + 1.5
                    && z >= a.min.z - 1.5
                    && z <= a.max.z + 1.5
            })
        };
        let ground_point = |physics: &engine_physics::HybridPhysicsWorld, x: f32, z: f32| -> Vec3 {
            let hint_y = cq::terrain_y(x, z);
            let y = Bot::resolve_spawn_ground_y(physics, x, z, hint_y);
            Vec3::new(x, y, z)
        };

        let talk_a = ring[2];
        let talk_dir = (plaza_center - talk_a).normalize_or_zero();
        let talk_side = Vec3::new(-talk_dir.z, 0.0, talk_dir.x);
        let talk_b = ground_point(
            &self.physics,
            talk_a.x + talk_side.x * 1.45,
            talk_a.z + talk_side.z * 1.45,
        );

        // 5 plaza residents + 16 corridor NPCs north of Jiefangbei -> Hongyadong.
        const PLAZA_SLOTS: usize = 5;
        const CORRIDOR_SLOTS: usize = 16;
        let total_slots = PLAZA_SLOTS + CORRIDOR_SLOTS;
        let mut spawned = 0usize;
        for slot in 0..total_slots {
            let roster_idx = slot % roster.len();
            let profile = roster[roster_idx].1;
            let name = format!("CROWD_{slot:02}");

            let (spawn, route, speed_scale, yaw) = if slot < PLAZA_SLOTS {
                match slot {
                    0 => {
                        let d = talk_b - talk_a;
                        (talk_a, vec![talk_a], 0.0, (-d.x).atan2(-d.z))
                    }
                    1 => {
                        let d = talk_a - talk_b;
                        (talk_b, vec![talk_b], 0.0, (-d.x).atan2(-d.z))
                    }
                    2 => {
                        let mut loop_pts: Vec<Vec3> = ring.iter().rev().copied().collect();
                        loop_pts.rotate_left(3);
                        (loop_pts[0], loop_pts, 0.36, 0.0)
                    }
                    3 => {
                        let mut loop_pts: Vec<Vec3> = ring.to_vec();
                        loop_pts.rotate_left(7);
                        (loop_pts[0], loop_pts, 0.44, 0.0)
                    }
                    _ => {
                        let pos = ring[9 % ring.len()];
                        let d = plaza_center - pos;
                        (pos, vec![pos], 0.0, (-d.x).atan2(-d.z))
                    }
                }
            } else {
                let seed = ((slot - PLAZA_SLOTS) as u32)
                    .wrapping_mul(37)
                    .wrapping_add(13);
                if let Some((raw_spawn, raw_route, spd, face_yaw, _zone)) =
                    bots::sample_cq_corridor_spawn(seed, is_blocked_xz)
                {
                    let grounded_spawn = ground_point(&self.physics, raw_spawn.x, raw_spawn.z);
                    let grounded_route: Vec<Vec3> = raw_route
                        .into_iter()
                        .map(|p| ground_point(&self.physics, p.x, p.z))
                        .collect();
                    (grounded_spawn, grounded_route, spd, face_yaw)
                } else {
                    let pos = ring[(slot * 2 + 1) % ring.len()];
                    let d = plaza_center - pos;
                    (pos, vec![pos], 0.0, (-d.x).atan2(-d.z))
                }
            };

            let index = if let Some(idx) = self.bots.iter().position(|b| b.name == name) {
                self.bots[idx].respawn(&mut self.physics, spawn);
                idx
            } else {
                let idx = self.bots.len();
                self.bots.push(Bot::spawn_with_profile(
                    &mut self.physics,
                    idx as u32,
                    name,
                    Team::T,
                    spawn,
                    1,
                    profile,
                ));
                idx
            };

            let bot = &mut self.bots[index];
            bot.profile = profile;
            bot.weapon = WeaponKind::Deagle;
            bot.hp = 100.0;
            bot.max_hp = 100.0;
            bot.armor = 0.0;
            bot.has_helmet = false;
            bot.neutral_until_attacked = true;
            bot.hide_weapon_until_attacked = true;
            bot.yaw = yaw;
            bot.patrol_route = route;
            bot.patrol_speed_scale = speed_scale;
            bot.waypoint_idx = 1 % bot.patrol_route.len().max(1);
            bot.tint = Vec3::ONE;
            bot.sync_colliders(&mut self.physics);

            if bot.rig.is_none()
                && let Some(renderer) = self.renderer.as_mut()
                && let Some(tpl) = templates[roster_idx].as_ref()
            {
                bot.set_rig(tpl.instantiate(renderer));
                bot.sync_colliders(&mut self.physics);
            }
            spawned += 1;
        }
        println!(
            "[gta] spawned {spawned} CQ crowd NPCs ({PLAZA_SLOTS} plaza + {CORRIDOR_SLOTS} Jiefangbei->Hongyadong corridor, shared 11 GLB materials)"
        );
    }

    /// GTA-style proximity crowd streaming: every 0.75 s, any `CROWD_*` NPC that
    /// falls more than `95 m` behind the player (or dies and lies far away) is
    /// seamlessly recycled onto a nearby corridor spawn zone (preferring
    /// `bots::sample_cq_corridor_spawn` within `22..90 m`) or clear sidewalk
    /// ground `22..56 m` around the player, grounded via physics raycast.
    fn step_cq_crowd_streaming(&mut self, dt: f32) {
        use crate::city_chunks::geography_cq as cq;
        if !cq::active() {
            return;
        }
        self.cq_crowd_timer += dt;
        if self.cq_crowd_timer < 0.75 {
            return;
        }
        self.cq_crowd_timer = 0.0;

        let player_pos = self.player.controller.pos;
        let lots = cq::lot_aabbs();
        let (bmin, bmax) = cq::playable_bounds();
        let mut rng = rand::rng();

        let is_blocked_xz = |x: f32, z: f32| -> bool {
            if x < bmin.x + 12.0 || x > bmax.x - 12.0 || z < bmin.z + 12.0 || z > bmax.z - 12.0 {
                return true;
            }
            lots.iter().any(|a| {
                x >= a.min.x - 1.5
                    && x <= a.max.x + 1.5
                    && z >= a.min.z - 1.5
                    && z <= a.max.z + 1.5
            })
        };
        let ground_point = |physics: &engine_physics::HybridPhysicsWorld, x: f32, z: f32| -> Vec3 {
            let hint_y = cq::terrain_y(x, z);
            let y = Bot::resolve_spawn_ground_y(physics, x, z, hint_y);
            Vec3::new(x, y, z)
        };

        let pick_corridor_near_player = |seed_base: u32| -> Option<(Vec3, Vec<Vec3>, f32, f32)> {
            for attempt in 0..10u32 {
                let seed = seed_base.wrapping_add(attempt.wrapping_mul(19));
                let Some((raw_pos, raw_route, spd, yaw, _zone)) =
                    bots::sample_cq_corridor_spawn(seed, is_blocked_xz)
                else {
                    continue;
                };
                let d_xz = ((raw_pos.x - player_pos.x).powi(2)
                    + (raw_pos.z - player_pos.z).powi(2))
                .sqrt();
                if (22.0..=90.0).contains(&d_xz) {
                    return Some((raw_pos, raw_route, spd, yaw));
                }
            }
            None
        };

        let pick_clear_ground = |rng: &mut rand::rngs::ThreadRng| -> Option<(f32, f32)> {
            for _ in 0..12 {
                let angle = rng.random_range(0.0..std::f32::consts::TAU);
                let dist = rng.random_range(22.0..56.0);
                let x = (player_pos.x + angle.cos() * dist).clamp(bmin.x + 12.0, bmax.x - 12.0);
                let z = (player_pos.z + angle.sin() * dist).clamp(bmin.z + 12.0, bmax.z - 12.0);
                if !is_blocked_xz(x, z) {
                    return Some((x, z));
                }
            }
            None
        };

        let mut recycled = 0usize;
        for i in 0..self.bots.len() {
            if !self.bots[i].name.starts_with("CROWD_") {
                continue;
            }
            let dist_xz = Vec3::new(
                self.bots[i].pos.x - player_pos.x,
                0.0,
                self.bots[i].pos.z - player_pos.z,
            )
            .length();
            if dist_xz <= 95.0 && self.bots[i].alive {
                continue;
            }
            let seed = rng.random_range(0u32..100_000).wrapping_add(i as u32 * 13);
            let (new_pos, route, speed_scale, yaw) =
                if let Some((raw_pos, raw_route, spd, face_yaw)) = pick_corridor_near_player(seed) {
                    let pos = ground_point(&self.physics, raw_pos.x, raw_pos.z);
                    let pts: Vec<Vec3> = raw_route
                        .into_iter()
                        .map(|p| ground_point(&self.physics, p.x, p.z))
                        .collect();
                    (pos, pts, spd, face_yaw)
                } else {
                    let Some((sx, sz)) = pick_clear_ground(&mut rng) else {
                        continue;
                    };
                    let pos = ground_point(&self.physics, sx, sz);
                    let behavior = rng.random_range(0u8..4);
                    let (pts, spd) = match behavior {
                        0 | 1 => {
                            let dir_a = rng.random_range(0.0..std::f32::consts::TAU);
                            let r = rng.random_range(10.0..18.0);
                            let mut pts = Vec::with_capacity(4);
                            for k in 0..4 {
                                let a = dir_a + k as f32 * std::f32::consts::FRAC_PI_2;
                                let px = (pos.x + a.cos() * r).clamp(bmin.x + 12.0, bmax.x - 12.0);
                                let pz = (pos.z + a.sin() * r).clamp(bmin.z + 12.0, bmax.z - 12.0);
                                if !is_blocked_xz(px, pz) {
                                    pts.push(ground_point(&self.physics, px, pz));
                                }
                            }
                            if pts.is_empty() {
                                pts.push(pos);
                            }
                            (pts, rng.random_range(0.32..0.52))
                        }
                        _ => (vec![pos], 0.0),
                    };
                    (pos, pts, spd, rng.random_range(0.0..std::f32::consts::TAU))
                };

            let bot = &mut self.bots[i];
            bot.respawn(&mut self.physics, new_pos);
            bot.hp = 100.0;
            bot.max_hp = 100.0;
            bot.neutral_until_attacked = true;
            bot.hide_weapon_until_attacked = true;
            bot.yaw = yaw;
            bot.patrol_route = route;
            bot.patrol_speed_scale = speed_scale;
            bot.waypoint_idx = 1 % bot.patrol_route.len().max(1);
            bot.sync_colliders(&mut self.physics);
            recycled += 1;
        }
        if recycled > 0 {
            println!("[crowd] recycled {recycled} distant NPC(s) into player radius (corridor/22-56 m)");
        }
    }

    /// Samples the generated lane route against the live map and logs the
    /// route-validation report (drivable surface, building clearance, slope,
    /// turn radius, all six cash-route anchors).
    fn validate_gta_transport_route(&self) {
        let Some(route) = self
            .mode_state
            .gta()
            .and_then(|gta| gta.transport())
            .map(|transport| transport.route.clone())
        else {
            return;
        };
        use crate::lane_graph::{AuthoredRoadSource, LaneSource};
        let corridors = AuthoredRoadSource.corridors();
        let empty = Vec::new();
        let aabbs = self
            .map
            .as_ref()
            .map(|map| &map.static_aabbs)
            .unwrap_or(&empty);
        let validation = lane_graph::validate_route(&route, &corridors, &self.physics, aabbs);
        println!("[route] {}", validation.summary());
        if let Some(report) = &validation.report {
            println!(
                "[route] samples={} length={:.1}m max_slope={:.1}deg min_turn_radius={} stops={}/{} corridors={} junction_turns={}",
                report.samples,
                report.length,
                report.max_slope_deg,
                if report.min_turn_radius.is_finite() {
                    format!("{:.1}m", report.min_turn_radius)
                } else {
                    String::from("none")
                },
                report.stops_reached,
                route.stop_ids.len(),
                report.corridors_used,
                report.junction_turns
            );
        }
        for violation in validation.violations.iter().take(6) {
            eprintln!(
                "[route] FAIL segment {} sample {} at {:?}: {}",
                violation.segment, violation.sample, violation.pos, violation.reason
            );
        }
        for warning in validation.warnings.iter().take(6) {
            eprintln!(
                "[route] WARN segment {} sample {} at {:?}: {}",
                warning.segment, warning.sample, warning.pos, warning.reason
            );
        }
    }

    /// Boots the Phase 4b armoured cash van at the first `cash_route()` beat.
    fn spawn_gta_transport(&mut self) {
        let spawned = self
            .mode_state
            .gta_mut()
            .is_some_and(|gta| gta.spawn_transport());
        if spawned {
            println!(
                "[gta] armored transport spawned at cash_route_tram_depot_gate ({} beats)",
                crate::map_hk_cyberpunk::v022_gta_anchors::cash_route_waypoints().len()
            );
        }
    }

    /// Registers the Phase 3b register/safe/CCTV/box/breaker/bribe props from the
    /// merged Phase 3a catalogue and keeps their world anchors for prompts,
    /// holding and shot interaction.
    fn register_gta_robbery_props(&mut self) {
        let specs = crate::modes::robbery_specs();
        let Some(gta) = self.mode_state.gta_mut() else {
            return;
        };
        gta.clear_props();
        let ids = gta.register_specs(&specs);
        self.gta_prop_sites = specs
            .iter()
            .zip(ids)
            .map(|(spec, id)| GtaPropSite {
                id,
                kind: spec.kind,
                anchor_id: spec.anchor_id.clone(),
                label: spec.label.clone(),
                pos: Vec3::from(spec.pos),
                mount_height: spec.mount_height,
                cash: spec.cash,
            })
            .collect();
        println!(
            "[gta] robbery props {} (registers={} safes={} cctv={} boxes={} breakers={} terminals={})",
            self.gta_prop_sites.len(),
            specs
                .iter()
                .filter(|s| s.kind == RobberyPropKind::Register)
                .count(),
            specs
                .iter()
                .filter(|s| s.kind == RobberyPropKind::Safe)
                .count(),
            specs
                .iter()
                .filter(|s| s.kind == RobberyPropKind::Camera)
                .count(),
            specs
                .iter()
                .filter(|s| s.kind == RobberyPropKind::SecurityBox)
                .count(),
            specs
                .iter()
                .filter(|s| s.kind == RobberyPropKind::Breaker)
                .count(),
            specs
                .iter()
                .filter(|s| s.kind == RobberyPropKind::BribeTerminal)
                .count(),
        );
    }

    /// Applies the Phase 3b screenshot/QA hooks after registration.
    fn apply_gta_demo_setup(&mut self) {
        // `--gta-view` teleports to any Phase 3a anchor (gang/event captures).
        if let Some(anchor_id) = self.gta_view_debug.clone() {
            if let Some(anchor) =
                crate::map_hk_cyberpunk::v022_gta_anchors::anchor_by_id(&anchor_id)
            {
                let stand = anchor.pos + gta_view_offset(&anchor_id);
                self.player.respawn(stand);
                let to = anchor.pos - stand;
                self.player.yaw = (-to.x).atan2(-to.z);
                self.player.body_yaw = to.x.atan2(to.z);
            }
        }
        if let Some(anchor_id) = self.gta_prop_debug.clone() {
            if let Some(site) = self
                .gta_prop_sites
                .iter()
                .find(|site| site.anchor_id == anchor_id)
                .cloned()
            {
                let stand = site.pos + Vec3::new(1.1, 0.05, 1.1);
                self.player.respawn(stand);
                let to = site.pos - stand;
                self.player.yaw = (-to.x).atan2(-to.z);
                self.player.body_yaw = to.x.atan2(to.z);
            }
        }
        if self.gta_disable_demo {
            let target = self
                .gta_prop_sites
                .iter()
                .find(|site| site.anchor_id == self.gta_prop_debug.clone().unwrap_or_default())
                .or_else(|| {
                    self.gta_prop_sites
                        .iter()
                        .find(|site| site.kind.is_security_device())
                })
                .cloned();
            if let Some(site) = target {
                let disabled = self
                    .mode_state
                    .gta_mut()
                    .map(|gta| gta.disable_prop(site.id))
                    .unwrap_or(false);
                if disabled {
                    self.match_state
                        .killfeed
                        .push((format!("{} DISABLED - ALARM LINK CUT", site.label), 6.0));
                }
            }
        }
        if self.gta_alarm_demo {
            let target = self
                .gta_prop_sites
                .iter()
                .find(|site| site.anchor_id == self.gta_prop_debug.clone().unwrap_or_default())
                .or_else(|| {
                    self.gta_prop_sites
                        .iter()
                        .find(|site| site.kind == RobberyPropKind::Register)
                })
                .cloned();
            if let Some(site) = target {
                let outcome = self
                    .mode_state
                    .gta_mut()
                    .and_then(|gta| gta.breach_prop(site.id));
                if let Some(outcome) = outcome {
                    // The lock shot itself is a gunshot: +1 wanted star.
                    let events = self
                        .mode_state
                        .gta_mut()
                        .map(|gta| gta.on_gunshot())
                        .unwrap_or_default();
                    self.apply_gta_events(events);
                    self.match_state.killfeed.push((
                        format!(
                            "LOUD ALARM - {} CRACKED +${} - WANTED +1",
                            site.label, outcome.cash
                        ),
                        7.0,
                    ));
                    self.alert_gta_guards(site.pos, 26.0);
                    self.flush_gta_profile();
                }
            }
        }
        if let Some(demo) = self.gta_transport_demo {
            self.stage_gta_transport_demo(demo);
        }
        if let Some(demo) = self.gta_police_demo {
            self.stage_gta_police_demo(demo);
        }
    }

    /// `--gta-transport-demo`: parks the van on a Des Voeux beat and optionally
    /// springs the ambush / tears the doors open for the screenshot harness.
    fn stage_gta_transport_demo(&mut self, demo: GtaTransportDemo) {
        use crate::map_hk_cyberpunk::v022_gta_anchors::cash_route_waypoints;
        let route = cash_route_waypoints();
        let route_index = 2usize;
        let Some(route_waypoint) = route.get(route_index).map(|w| w.anchor.pos) else {
            return;
        };
        // `enroute` poses the van part-way down the planned lane route so the
        // capture shows it on a real road surface, not on a scripted anchor.
        let (waypoint, yaw, beat) = match demo {
            GtaTransportDemo::EnRoute => {
                let transport = self.mode_state.gta().and_then(|gta| gta.transport());
                let points = transport
                    .map(|t| t.route.points.clone())
                    .unwrap_or_default();
                // Pick the longest straight leg so the capture shows the van
                // driving down a carriageway rather than mid-hairpin.
                let mut best = (0.0f32, 0usize);
                for i in 0..points.len().saturating_sub(1) {
                    let dx = (points[i + 1][0] - points[i][0]).abs();
                    if dx > best.0 {
                        best = (dx, i);
                    }
                }
                let index = best.1.min(points.len().saturating_sub(2));
                let a = points
                    .get(index)
                    .map(|p| Vec3::from(*p))
                    .unwrap_or(route_waypoint);
                let b = points
                    .get(index + 1)
                    .map(|p| Vec3::from(*p))
                    .unwrap_or(a + Vec3::X * 4.0);
                let delta = b - a;
                let beat = transport
                    .map(|t| t.route.stops.iter().filter(|stop| **stop <= index).count())
                    .unwrap_or(0);
                (a, delta.x.atan2(delta.z), beat)
            }
            _ => (route_waypoint, std::f32::consts::PI, route_index + 1),
        };
        if let Some(gta) = self.mode_state.gta_mut() {
            if let Some(transport) = gta.transport_mut() {
                transport.pos = waypoint.to_array();
                transport.yaw = yaw;
                transport.beat = beat.min(route.len().saturating_sub(1));
                // Hold the van still for the capture frames.
                transport.wait_secs = 120.0;
                transport.demo_hold = true;
            }
            match demo {
                GtaTransportDemo::EnRoute => {}
                GtaTransportDemo::Escort => {
                    gta.ambush_transport();
                }
                GtaTransportDemo::Doors => {
                    gta.ambush_transport();
                    gta.damage_transport_doors(9_999.0);
                }
            }
        }
        self.sync_gta_transport_escorts();
        println!(
            "[gta] transport demo {:?} at ({:.1},{:.1}) yaw {:.2} beat {}",
            demo, waypoint.x, waypoint.z, yaw, beat
        );
        let forward = Vec3::new(yaw.sin(), 0.0, yaw.cos());
        let right = Vec3::new(forward.z, 0.0, -forward.x);
        // The doors capture needs a clear view of the cargo, so the escort
        // detail is staged at the front of the cab instead of on the spill.
        if demo == GtaTransportDemo::Doors {
            let escort_ids: Vec<u32> = self
                .mode_state
                .gta()
                .and_then(|gta| gta.transport().map(|t| t.escorts.clone()))
                .unwrap_or_default();
            let placements: Vec<(usize, Vec3)> = self
                .gta_gang_bots
                .iter()
                .filter(|tracked| escort_ids.contains(&tracked.cohort_id))
                .enumerate()
                .map(|(n, tracked)| {
                    (
                        tracked.bot_index,
                        waypoint + forward * 6.0 + right * (n as f32 * 1.5 - 2.0),
                    )
                })
                .collect();
            for (index, pos) in placements {
                if let Some(bot) = self.bots.get_mut(index) {
                    bot.pos = pos;
                    bot.vel = Vec3::ZERO;
                    bot.alive = true;
                    bot.sync_colliders(&mut self.physics);
                }
            }
        }
        // Park the player out of frame; the capture uses the free camera.
        let stand = waypoint + right * 26.0;
        self.player.respawn(stand + Vec3::Y * 0.05);
        let (camera, target) = match demo {
            GtaTransportDemo::EnRoute => (
                // Stand on the carriageway behind the van so the captured
                // frame shows it on the tramway rather than behind the
                // north-side shopfronts and lamp posts.
                waypoint + forward * 9.0 + right * 3.0 + Vec3::Y * 2.8,
                waypoint + Vec3::Y * 1.3,
            ),
            GtaTransportDemo::Doors => (
                waypoint - forward * 4.5 - right * 6.0 + Vec3::Y * 3.4,
                waypoint - forward * 0.5 + Vec3::Y * 1.0,
            ),
            GtaTransportDemo::Escort => (
                waypoint - right * 8.5 + Vec3::Y * 3.2,
                waypoint - forward * 3.8 - right * 1.5 + Vec3::Y * 1.1,
            ),
        };
        let (cam_yaw, cam_pitch) = look_at_ypr(camera, target);
        if self.cam_override.is_none() {
            self.cam_override = Some((camera, cam_yaw, cam_pitch));
        }
        self.alert_gta_guards(waypoint, 30.0);
    }

    /// Silent-alarm response: nearby guards go to combat on the robbery site.
    fn alert_gta_guards(&mut self, pos: Vec3, radius: f32) {
        alert_bots(&mut self.bots, pos, radius);
    }

    /// World-space barrel tip of the locally held weapon. First person uses the
    /// viewmodel transform, third person the rigged hand/weapon matrix; both are
    /// the actual gun model, never the camera.
    fn player_muzzle_tip(
        player: &LocalPlayer,
        rig: Option<&RiggedCharacter>,
        kind: WeaponKind,
    ) -> Option<Vec3> {
        let local = kind.muzzle_tip();
        if player.camera_mode == CameraMode::FirstPerson {
            let model = viewmodel_matrix(
                player.controller.eye_pos(),
                player.yaw + player.recoil_yaw,
                player.pitch + player.recoil_pitch,
                player.viewmodel_kick,
                player.walk_phase,
                kind,
            );
            return Some(model.transform_point3(local));
        }
        let rig = rig?;
        let char_world = Mat4::from_translation(player.controller.visual_feet_pos())
            * Mat4::from_rotation_y(player.body_yaw);
        let weapon = rig.weapon_hand_matrix(
            char_world,
            kind == WeaponKind::Knife,
            kind == WeaponKind::Deagle,
        );
        Some(weapon.transform_point3(local))
    }

    /// GTA sandbox spawn: the Des Voeux storefront pavement on the HK map, so a
    /// wasted player wakes inside the open city instead of the v0.2.0 CT plaza.
    /// Imported levels keep their own CT spawn.
    fn gta_spawn_point(&self, fallback: &Vec3) -> Vec3 {
        if self.match_state.map_name == "HK CYBERPUNK" {
            if let Some(spawn) = crate::map_hk_cyberpunk::gta_spawn_point() {
                return spawn;
            }
        }
        *fallback
    }

    /// Places the four Fixers at their catalogue anchors with the v0.2.2
    /// `assets/characters/<id>/<id>.glb` rigs (17 bones, 1.80 m, one draw call).
    /// Falls back to the older character templates only if a GLB is missing.
    fn spawn_gta_fixers(&mut self) {
        use crate::map_hk_cyberpunk::v022_gta_anchors as anchors;
        use crate::modes::FixerId;
        const FIXER_ID_BASE: u32 = 9_001;
        for index in 0..anchors::fixers().len() {
            remove_remote_player(
                &mut self.physics,
                &mut self.remotes,
                FIXER_ID_BASE + index as u32,
            );
        }
        let street = self.gta_spawn_point(&self.player.controller.pos);
        let fallback_choices = [
            CharacterChoice::Punk,
            CharacterChoice::Swat,
            CharacterChoice::SciFi,
            CharacterChoice::Botty,
        ];
        let (Some(renderer), Some(templates)) =
            (self.renderer.as_mut(), self.fixer_templates.as_ref())
        else {
            return;
        };
        let mut spawned = Vec::new();
        for (index, fixer) in anchors::fixers()
            .iter()
            .take(FixerId::ALL.len())
            .enumerate()
        {
            let pos = fixer.anchor.pos;
            let facing = street - pos;
            let body_yaw = facing.x.atan2(facing.z);
            let rig = match templates.get(index).and_then(|t| t.as_ref()) {
                Some(template) => Some(template.instantiate(renderer)),
                None => self
                    .char_templates
                    .as_ref()
                    .and_then(|t| t.instantiate(renderer, fallback_choices[index])),
            };
            let id = FIXER_ID_BASE + index as u32;
            let remote = RemotePlayer::spawn_fixer(
                &mut self.physics,
                rig,
                id,
                FixerId::ALL[index].display_name().to_string(),
                pos,
                body_yaw,
            );
            spawned.push((id, remote));
        }
        for (id, remote) in spawned {
            self.remotes.insert(id, remote);
        }
    }

    /// v0.2.2 screenshot harness: stages the three new characters with a fixed
    /// camera so height, silhouette and boss HUD can be compared in-engine.
    fn stage_character_demo(&mut self) {
        use crate::map_hk_cyberpunk::v022_gta_anchors as anchors;
        let Some(demo) = self.character_demo else {
            return;
        };
        let anchor_id = match demo {
            CharacterDemo::SilverFox | CharacterDemo::Aim => "mission_inspection_rooftop",
            CharacterDemo::Height | CharacterDemo::Runner => "event_turf_war_des_voeux_tramway",
        };
        let Some(anchor) = anchors::anchor_by_id(anchor_id) else {
            return;
        };
        for bot in &mut self.bots {
            bot.alive = false;
            bot.sync_colliders(&mut self.physics);
        }
        self.gta_boss = None;
        let base = anchor.pos;
        let (camera, target) = match demo {
            CharacterDemo::SilverFox => {
                let boss = self.spawn_demo_bot(
                    "SILVER FOX",
                    BotProfile::SilverFox,
                    GtaCharacterVariant::SilverFox,
                    CharacterChoice::Swat,
                    base,
                    std::f32::consts::PI,
                    1.8,
                );
                self.gta_boss = Some(GtaBoss {
                    bot_index: boss,
                    cohort_id: 0,
                    defeated: false,
                });
                for x in [-2.2f32, 0.0, 2.2] {
                    self.spawn_demo_bot(
                        "LOTUS BODYGUARD",
                        BotProfile::BlackLotus,
                        GtaCharacterVariant::FactionDefault,
                        CharacterChoice::Swat,
                        base + Vec3::new(x, 0.05, 1.6),
                        std::f32::consts::PI,
                        1.8,
                    );
                }
                (base + Vec3::new(0.0, 2.4, 6.4), base + Vec3::Y * 1.15)
            }
            CharacterDemo::Height => {
                self.spawn_demo_bot(
                    "TRIAD GUARD",
                    BotProfile::TriadGuard,
                    GtaCharacterVariant::TriadGuard,
                    CharacterChoice::Punk,
                    base + Vec3::new(-0.9, 0.05, 0.0),
                    std::f32::consts::PI,
                    2.0,
                );
                self.spawn_demo_bot(
                    "DRAGON LT",
                    BotProfile::NeonDragon,
                    GtaCharacterVariant::FactionDefault,
                    CharacterChoice::Punk,
                    base + Vec3::new(0.9, 0.05, 0.0),
                    std::f32::consts::PI,
                    1.8,
                );
                (base + Vec3::new(0.0, 1.30, 3.9), base + Vec3::Y * 1.0)
            }
            CharacterDemo::Runner => {
                let runner = self.spawn_demo_bot(
                    "CYBER RUNNER",
                    BotProfile::CyberRunner,
                    GtaCharacterVariant::CyberRunner,
                    CharacterChoice::Punk,
                    base + Vec3::new(2.0, 0.05, 0.0),
                    std::f32::consts::FRAC_PI_2,
                    1.8,
                );
                if let Some(bot) = self.bots.get_mut(runner) {
                    bot.alert = crate::bots::AlertState::Combat;
                    bot.last_seen = Some(base + Vec3::new(-14.0, 0.0, 0.0));
                    bot.investigate_timer = 12.0;
                }
                (base + Vec3::new(0.0, 1.45, 5.2), base + Vec3::Y * 1.0)
            }
            CharacterDemo::Aim => {
                let boss = self.spawn_demo_bot(
                    "SILVER FOX",
                    BotProfile::SilverFox,
                    GtaCharacterVariant::SilverFox,
                    CharacterChoice::Swat,
                    base,
                    std::f32::consts::PI,
                    1.8,
                );
                if let Some(bot) = self.bots.get_mut(boss) {
                    // Show the damage state the boss bar reads after two bursts.
                    bot.hp = 540.0;
                }
                self.gta_boss = Some(GtaBoss {
                    bot_index: boss,
                    cohort_id: 0,
                    defeated: false,
                });
                let camera = base + Vec3::new(0.0, 1.62, 5.0);
                let head = self
                    .bots
                    .get(boss)
                    .map(|bot| bot.pos + Vec3::Y * bot.metrics.head_center.y)
                    .unwrap_or(base + Vec3::Y * 1.76);
                (camera, head)
            }
        };
        // Keep the local player out of the staged frame; the demo camera owns
        // the composition and the third-person avatar would occlude the group.
        let player_stand = base + Vec3::new(0.0, -30.0, 0.0);
        self.player.respawn(player_stand);
        let (yaw, pitch) = look_at_ypr(camera, target);
        self.player.yaw = yaw;
        self.player.pitch = pitch;
        self.player.body_yaw = yaw + std::f32::consts::PI;
        if self.cam_override.is_none() {
            self.cam_override = Some((camera, yaw, pitch));
        }
        println!(
            "[gta] character demo {:?} at {} camera=({:.1},{:.1},{:.1})",
            demo, anchor_id, camera.x, camera.y, camera.z
        );
    }

    fn spawn_demo_bot(
        &mut self,
        name: &str,
        profile: BotProfile,
        variant: GtaCharacterVariant,
        choice: CharacterChoice,
        pos: Vec3,
        yaw: f32,
        height_m: f32,
    ) -> usize {
        let index = self.bots.len();
        let mut bot = Bot::spawn(
            &mut self.physics,
            index as u32,
            name.to_string(),
            Team::T,
            pos,
            0,
        );
        bot.profile = profile;
        bot.weapon = profile.default_weapon();
        bot.hp = profile.max_hp();
        bot.max_hp = profile.max_hp();
        bot.armor = profile.armor();
        bot.has_helmet = true;
        bot.set_height_m(height_m);
        bot.yaw = yaw;
        bot.body_scale = 1.0;
        bot.tint = Vec3::ONE;
        bot.sync_colliders(&mut self.physics);
        self.bots.push(bot);
        let char_templates = self.char_templates.as_ref();
        let gta_templates = self.gta_character_templates.as_ref();
        if let Some(renderer) = self.renderer.as_mut() {
            let rig = match variant {
                GtaCharacterVariant::FactionDefault => {
                    char_templates.and_then(|t| t.instantiate(renderer, choice))
                }
                _ => gta_templates
                    .and_then(|t| t.template(variant))
                    .map(|t| t.instantiate(renderer)),
            };
            if let Some(rig) = rig {
                self.bots[index].set_rig(rig);
            }
        }
        index
    }

    /// Queues the catalogue patrols. `sync_gta_gang_spawns` activates one when
    /// the player approaches its anchor, immediately when it guards the active
    /// contract, and replaces the farthest nearby patrol if the body cap is full.
    fn spawn_gta_gang_patrols(&mut self) {
        let specs = gang_cohort_specs();
        self.pending_gta_patrols = specs.clone();
        if !specs.is_empty() {
            println!(
                "[gta] queued {} patrol cohorts (dragons={} chrome={} lotus={}); activation radius {:.0} m, nearby cap {}",
                specs.len(),
                specs
                    .iter()
                    .filter(|spec| spec.faction == GangFaction::NeonDragons)
                    .count(),
                specs
                    .iter()
                    .filter(|spec| spec.faction == GangFaction::KowloonChrome)
                    .count(),
                specs
                    .iter()
                    .filter(|spec| spec.faction == GangFaction::BlackLotus)
                    .count(),
                GTA_PATROL_SPAWN_RADIUS,
                GTA_PATROL_NEARBY_BOT_CAP,
            );
        }
    }

    /// `--gta-event` forces the next scheduled event to the requested kind on
    /// the first fixed step, using the real schedule path.
    fn force_gta_event_debug(&mut self) {
        let Some(kind) = self.gta_event_debug else {
            return;
        };
        if let Some(gta) = self.mode_state.gta_mut() {
            gta.schedule.next_in = 0.0;
            gta.schedule.spawned = match kind {
                StreetEventKind::TurfWar => 0,
                StreetEventKind::VipCashDrop => 1,
            };
        }
    }

    /// Spawns bodied bots for one rules cohort. Returns the number spawned.
    fn spawn_gta_cohort_bots(
        &mut self,
        cohort_id: u32,
        faction: GangFaction,
        size: u8,
        lieutenants: u8,
        base: Vec3,
        side: f32,
        anchor_id: Option<&str>,
    ) -> usize {
        let (default_profile, choice, default_tint, default_scale) = gang_bot_setup(faction);
        let default_role = match faction {
            GangFaction::NeonDragons => SquadRole::Flanker,
            GangFaction::KowloonChrome => SquadRole::Suppressor,
            GangFaction::BlackLotus => SquadRole::Leader,
        };
        let short = match faction {
            GangFaction::NeonDragons => "DRAGON",
            GangFaction::KowloonChrome => "CHROME",
            GangFaction::BlackLotus => "LOTUS",
        };
        let mut spawned: Vec<(usize, GtaCharacterVariant, String)> = Vec::new();
        for n in 0..size {
            let index = self.bots.len();
            let offset = cohort_offset(n, side);
            let variant = gta_character_variant(faction, n, size, anchor_id);
            let (profile, tint, scale, height, name, role, helmet) = match variant {
                GtaCharacterVariant::SilverFox => (
                    BotProfile::SilverFox,
                    Vec3::new(0.86, 0.90, 1.0),
                    1.0,
                    1.8,
                    String::from("SILVER FOX"),
                    SquadRole::Leader,
                    true,
                ),
                GtaCharacterVariant::TriadGuard => (
                    BotProfile::TriadGuard,
                    Vec3::new(1.0, 0.58, 0.32),
                    1.0,
                    2.0,
                    String::from("TRIAD GUARD"),
                    SquadRole::Suppressor,
                    true,
                ),
                GtaCharacterVariant::CyberRunner => (
                    BotProfile::CyberRunner,
                    Vec3::new(0.30, 1.0, 0.86),
                    1.0,
                    1.8,
                    String::from("CYBER RUNNER"),
                    SquadRole::Flanker,
                    false,
                ),
                GtaCharacterVariant::FactionDefault => {
                    let name = if n < lieutenants {
                        format!("{short} LT")
                    } else {
                        format!("{short} {}", index)
                    };
                    (
                        default_profile,
                        default_tint,
                        default_scale,
                        1.8,
                        name,
                        if n == 0 {
                            SquadRole::Leader
                        } else {
                            default_role
                        },
                        n < lieutenants || faction == GangFaction::BlackLotus,
                    )
                }
            };
            let mut bot = Bot::spawn(
                &mut self.physics,
                index as u32,
                name.clone(),
                Team::T,
                base + offset,
                0,
            );
            bot.neutral_until_attacked = true;
            bot.profile = profile;
            bot.weapon = profile.default_weapon();
            bot.hp = profile.max_hp();
            bot.max_hp = profile.max_hp();
            bot.armor = profile.armor();
            bot.has_helmet = helmet;
            bot.body_scale = scale;
            bot.set_height_m(height);
            bot.tint = tint;
            bot.role = role;
            bot.suppressed = faction.profile().suppressed;
            bot.fire_cooldown = 1.1 + index as f32 * 0.15;
            bot.sync_colliders(&mut self.physics);
            self.bots.push(bot);
            if variant == GtaCharacterVariant::SilverFox {
                self.gta_boss = Some(GtaBoss {
                    bot_index: index,
                    cohort_id,
                    defeated: false,
                });
                println!(
                    "[gta] boss SILVER FOX spawned at ({:.1},{:.1},{:.1}) hp={} armor={} bodyguards={}",
                    base.x,
                    base.y,
                    base.z,
                    profile.max_hp(),
                    profile.armor(),
                    size.saturating_sub(1)
                );
            }
            self.gta_gang_bots.push(GtaGangBot {
                cohort_id,
                bot_index: index,
                faction,
                lieutenant: n < lieutenants || variant == GtaCharacterVariant::SilverFox,
                reported: false,
            });
            spawned.push((index, variant, name));
        }
        let char_templates = self.char_templates.as_ref();
        let gta_templates = self.gta_character_templates.as_ref();
        if let Some(renderer) = self.renderer.as_mut() {
            for (index, variant, name) in &spawned {
                let rig = match variant {
                    GtaCharacterVariant::FactionDefault => {
                        char_templates.and_then(|templates| templates.instantiate(renderer, choice))
                    }
                    _ => gta_templates
                        .and_then(|templates| templates.template(*variant))
                        .map(|template| template.instantiate(renderer)),
                };
                match rig {
                    Some(rig) => {
                        println!(
                            "[gta] rig {name} variant={variant:?} height={:.2} m draw_calls=1",
                            rig.height_m
                        );
                        self.bots[*index].set_rig(rig);
                    }
                    None => println!("[gta] WARN missing rig for {name} ({variant:?})"),
                }
            }
        }
        spawned.len()
    }

    /// Spawns bodied bots for cohort ids that the rules registered on the last
    /// tick (street-event sides and guard details).
    fn sync_gta_gang_spawns(&mut self) {
        use crate::map_hk_cyberpunk::v022_gta_anchors as anchors;
        let player_pos = self.player.controller.pos;
        let contract = self
            .mode_state
            .gta()
            .and_then(|gta| gta.active_mission().map(|mission| mission.id));
        let active: Vec<(u32, CohortSpec, usize, Vec3)> = self
            .gta_patrols
            .iter()
            .map(|patrol| {
                let bots = self
                    .gta_gang_bots
                    .iter()
                    .filter(|tracked| tracked.cohort_id == patrol.cohort_id)
                    .filter_map(|tracked| self.bots.get(tracked.bot_index))
                    .filter(|bot| bot.alive)
                    .count();
                (
                    patrol.cohort_id,
                    patrol.spec.clone(),
                    bots,
                    Vec3::from(patrol.spec.pos),
                )
            })
            .collect();
        let plan = plan_gta_patrols(&self.pending_gta_patrols, &active, player_pos, contract);

        // Retire the patrols the plan replaces; their spec goes back to the tail
        // of the queue so the venue can reactivate when the player returns.
        for cohort_id in &plan.dismiss {
            if let Some(index) = self
                .gta_patrols
                .iter()
                .position(|patrol| patrol.cohort_id == *cohort_id)
            {
                let patrol = self.gta_patrols.remove(index);
                self.pending_gta_patrols.push(patrol.spec);
            }
            if let Some(gta) = self.mode_state.gta_mut() {
                gta.retire_cohort(*cohort_id);
            }
            let bodies: Vec<usize> = self
                .gta_gang_bots
                .iter()
                .filter(|tracked| tracked.cohort_id == *cohort_id)
                .map(|tracked| tracked.bot_index)
                .collect();
            for index in bodies {
                if let Some(bot) = self.bots.get_mut(index) {
                    if bot.alive {
                        bot.alive = false;
                        bot.sync_colliders(&mut self.physics);
                    }
                }
            }
            println!("[gta] patrol cohort {cohort_id} retired for a nearer venue");
        }

        // Resolve the specs before the queue shifts, then drop the queued rows
        // from the back so the earlier indices stay valid.
        let specs: Vec<CohortSpec> = plan
            .spawn
            .iter()
            .filter_map(|index| self.pending_gta_patrols.get(*index).cloned())
            .collect();
        let mut queued = plan.spawn.clone();
        queued.sort_unstable();
        queued.dedup();
        for index in queued.into_iter().rev() {
            self.pending_gta_patrols.remove(index);
        }
        for spec in specs {
            let base = Vec3::from(spec.pos) + Vec3::new(0.0, 0.0, 1.8);
            let Some(cohort_id) = self
                .mode_state
                .gta_mut()
                .map(|gta| gta.register_cohort_spec(&spec))
            else {
                break;
            };
            let spawned = self.spawn_gta_cohort_bots(
                cohort_id,
                spec.faction,
                spec.size,
                spec.lieutenants,
                base,
                0.0,
                Some(spec.anchor_id),
            );
            self.gta_spawned_cohorts.push(cohort_id);
            println!(
                "[gta] patrol {} spawned {} bots at {:.1} m{}",
                spec.label,
                spawned,
                base.distance(player_pos),
                if contract.is_some() && spec.mission == contract {
                    " (contract guard)"
                } else {
                    ""
                }
            );
            self.gta_patrols.push(GtaActivePatrol { cohort_id, spec });
        }

        let mut requests: Vec<(u32, GangFaction, u8, usize, f32)> = Vec::new();
        if let Some(gta) = self.mode_state.gta() {
            for event in gta.active_events() {
                for id in &event.cohorts {
                    if self.gta_spawned_cohorts.contains(id) {
                        continue;
                    }
                    if let Some(cohort) = gta.cohort(*id) {
                        // Turf-war sides start on opposite pavements; VIP guards
                        // ring the drop.
                        let side = match cohort.faction {
                            GangFaction::NeonDragons => 5.0,
                            GangFaction::KowloonChrome => -5.0,
                            GangFaction::BlackLotus => 0.0,
                        };
                        requests.push((
                            cohort.id,
                            cohort.faction,
                            cohort.alive,
                            cohort.anchor,
                            side,
                        ));
                    }
                }
            }
        }
        for (id, faction, size, anchor, side) in requests {
            let Some(area) = anchors::event_areas().get(anchor) else {
                continue;
            };
            self.spawn_gta_cohort_bots(id, faction, size, 0, area.anchor.pos, side, None);
            self.gta_spawned_cohorts.push(id);
            println!(
                "[gta] event cohort {} {} {} bots anchored {}",
                id,
                faction.as_wire(),
                size,
                area.anchor.id
            );
        }
    }

    /// Forward probe used by the pure-pursuit controller to slow for obstacles.
    fn gta_transport_obstacle(&self) -> Option<f32> {
        let transport = self.mode_state.gta()?.transport()?;
        let forward = Vec3::new(transport.yaw.sin(), 0.0, transport.yaw.cos());
        engine_physics::cast_ray(
            &self.physics,
            Vec3::from(transport.pos) + Vec3::Y * 1.1,
            forward,
            10.0,
            true,
        )
        .map(|hit| hit.distance)
    }

    /// Spawns the Phase 4b escort detail around the halted van. Wave one is the
    /// Kowloon Chrome ambush crew; the open doors call a Black-Lotus wave.
    fn sync_gta_transport_escorts(&mut self) {
        let mut requests: Vec<(u32, GangFaction, u8, Vec3, f32, Vec3)> = Vec::new();
        if let Some(gta) = self.mode_state.gta() {
            if let Some(transport) = gta.transport() {
                let pos = Vec3::from(transport.pos);
                let forward = Vec3::new(transport.yaw.sin(), 0.0, transport.yaw.cos());
                let right = Vec3::new(forward.z, 0.0, -forward.x);
                for id in &transport.escorts {
                    if self.gta_spawned_cohorts.contains(id) {
                        continue;
                    }
                    let Some(cohort) = gta.cohort(*id) else {
                        continue;
                    };
                    let side = match cohort.faction {
                        GangFaction::KowloonChrome => -1.0,
                        GangFaction::BlackLotus => 1.0,
                        _ => 0.0,
                    };
                    let base = pos + right * (side * 2.8) - forward * 4.6;
                    requests.push((*id, cohort.faction, cohort.alive, base, side, pos));
                }
            }
        }
        for (id, faction, size, base, side, van) in requests {
            let before = self.bots.len();
            self.spawn_gta_cohort_bots(id, faction, size, 0, base, side * 1.4, None);
            for bot in self.bots.iter_mut().skip(before) {
                bot.hear_noise(van, 60.0);
            }
            self.gta_spawned_cohorts.push(id);
            println!(
                "[gta] transport escort {} {} {} bots at van",
                id,
                faction.as_wire(),
                size
            );
        }
    }

    // -- Phase 5 police vehicles -------------------------------------------

    /// Loads the two police vehicle GLBs through the node-aware loader and the
    /// two officer rigs used by the dismounting crew.
    fn load_police_vehicle_assets(&mut self, renderer: &mut Renderer) {
        use crate::police_response::PoliceVehicleKind;
        for (index, kind) in [
            PoliceVehicleKind::PatrolCar,
            PoliceVehicleKind::Caiman,
            PoliceVehicleKind::Bearcat,
        ]
        .into_iter()
        .enumerate()
        {
            let dir = crate::runtime_paths::asset_path(format!("assets/vehicles/{}", kind.asset()));
            let path = dir.join(format!("{}.glb", kind.asset()));
            match crate::vehicle_glb::VehicleGraph::parse(&path) {
                Some(graph) => {
                    let wheels = graph.wheels.len();
                    let draws = graph.draw_calls(0);
                    let collision = graph.collision_size();
                    let set = crate::vehicle_glb::VehicleRenderSet::upload(renderer, graph, &dir);
                    println!(
                        "[gta] police vehicle {} <- {} ({} wheel pivots, {} LOD0 draws / {} tris, {} LOD1 draws / {} tris, collision {:.2}x{:.2}x{:.2} m)",
                        kind.label(),
                        path.display(),
                        wheels,
                        draws,
                        set.triangles(0),
                        set.draw_calls(1),
                        set.triangles(1),
                        collision.x,
                        collision.y,
                        collision.z
                    );
                    self.police_vehicle_assets[index] = Some(set);
                }
                None => println!(
                    "[gta] WARN missing police vehicle {} - infantry response only",
                    path.display()
                ),
            }
            let rig_path = crate::runtime_paths::asset_path(format!(
                "assets/characters/{0}/{0}.glb",
                kind.officer_asset()
            ));
            self.police_officer_templates[index] = RiggedCharacter::load(renderer, &rig_path);
            if self.police_officer_templates[index].is_some() {
                println!(
                    "[gta] police rig {} <- {}",
                    kind.officer_asset(),
                    rig_path.display()
                );
            } else {
                println!(
                    "[gta] WARN missing police rig {} - officers use a fallback body",
                    rig_path.display()
                );
            }
        }
    }

    /// Builds the v0.2.3 city expansion, lane graph, ambient traffic pool,
    /// civilian fleet, breakable street furniture, minimap document and
    /// attachment library. Called once per renderer, after the map exists.
    fn init_v023_city(&mut self, renderer: &mut Renderer) {
        let city = crate::city_chunks::build_hk_city_map(renderer);
        println!("[city] {}", city.stats.summary());
        // The facade batches register against the physics world below; take them
        // out before the map is stored so `city` stays a plain draw bundle here.
        let demolition_batches = city.demolition_batches.clone();
        // The compiled street document owns the walking surface too: one
        // trimesh beside the terrain collider, so a new asphalt deck never sits
        // on the old height field alone. `None` keeps the legacy surface.
        let road_support = city.road_support.clone();
        self.city_map = Some(city);

        // Expansion collision (G2): the C2 chunks are visual-only, so without
        // these boxes the player and vehicles fall out of the world outside the
        // hero block. Four ground plates (top face at y = 0) plus one envelope
        // box per generated building lot; the hero set stays untouched.
        let colliders = crate::city_chunks::expansion_colliders();
        let mut ground_colliders = 0usize;
        let mut building_colliders = 0usize;
        let mut backstop_colliders = 0usize;
        for collider in &colliders {
            let _ = self.physics.add_static_box(
                collider.center,
                collider.half,
                engine_physics::ColliderTag {
                    kind: engine_physics::ColliderKind::StaticWorld,
                    id: 0,
                    material: engine_core::MaterialKind::Concrete,
                },
            );
            match collider.kind {
                crate::city_chunks::ExpansionColliderKind::Ground => ground_colliders += 1,
                crate::city_chunks::ExpansionColliderKind::Building => building_colliders += 1,
                crate::city_chunks::ExpansionColliderKind::Backstop => backstop_colliders += 1,
            }
        }
        println!(
            "[city] ground colliders ground={ground_colliders} backstop={backstop_colliders} buildings={building_colliders} total={}",
            colliders.len()
        );

        // The Chongqing slice walks on a continuous height field instead of the
        // per-chunk plates, so its walking surface is one terrain trimesh (the
        // box list above only carries the building envelopes).
        if crate::city_chunks::geography_cq::active() {
            let (vertices, triangles) = crate::city_chunks::geography_cq::terrain_trimesh();
            let collider = self.physics.add_static_trimesh(
                vertices,
                triangles,
                engine_physics::ColliderTag {
                    kind: engine_physics::ColliderKind::StaticWorld,
                    id: 0,
                    material: engine_core::MaterialKind::Concrete,
                },
            );
            println!(
                "[city] cq terrain trimesh collider installed={}",
                collider.is_some()
            );

            // v0.2.12: the compiled document's asphalt, gutters, pavements and
            // junction caps are the surface the player and tyres stand on. It is
            // installed only when that bundle owns the roads, so a legacy street
            // mesh never gets a second collider from the new document.
            if let Some(support) = &road_support {
                let vertices = support
                    .vertices
                    .iter()
                    .map(|point| Vec3::from_array(*point))
                    .collect::<Vec<_>>();
                let installed = self
                    .physics
                    .add_static_trimesh(
                        vertices,
                        support.triangles.clone(),
                        engine_physics::ColliderTag {
                            kind: engine_physics::ColliderKind::StaticWorld,
                            id: 0,
                            material: engine_core::MaterialKind::Concrete,
                        },
                    )
                    .is_some();
                println!(
                    "[city] cq road support trimesh installed={} tris={}",
                    installed,
                    support.triangles_len()
                );
            }

            // v0.2.9: the 141 extension cells need their own ground under the
            // player; the slice trimesh above only covers the old 768 x 896 m
            // window.
            let (ground_verts, ground_tris) = crate::city_chunks::walled_city::ground_trimesh();
            if !ground_tris.is_empty() {
                let ground = self.physics.add_static_trimesh(
                    ground_verts,
                    ground_tris,
                    engine_physics::ColliderTag {
                        kind: engine_physics::ColliderKind::StaticWorld,
                        id: 0,
                        material: engine_core::MaterialKind::Concrete,
                    },
                );
                println!(
                    "[cq-wall] extension ground trimesh installed={}",
                    ground.is_some()
                );
            }

            // v0.2.9: the walled city's 6.5 km circuit is solid. Each 8 m chord
            // is an oriented box, so a diagonal wall stops the player without an
            // axis-aligned box cutting the street behind it. The gate openings
            // were already cut out of the collider list, so an open gate is a
            // passage; a closed gate's timber door collides through its
            // destructible batch and stops being solid once it is breached.
            let walls = crate::city_chunks::walled_city::wall_colliders();
            for wall in walls {
                let _ = self.physics.add_static_box_oriented(
                    wall.center,
                    wall.half,
                    wall.yaw,
                    engine_physics::ColliderTag {
                        kind: engine_physics::ColliderKind::StaticWorld,
                        id: 0,
                        material: engine_core::MaterialKind::Stone,
                    },
                );
            }
            println!(
                "[cq-wall] colliders oriented={} (wall chords + gate towers; gate doors collide through their breachable batch)",
                walls.len()
            );
        }

        // CQ facades and textured landmark models join destruction by material
        // family; their batch colliders are the only building/prop collision
        // surfaces so shots cannot be swallowed by overlapping proxy boxes.
        if !demolition_batches.is_empty() {
            let mut by_material: std::collections::BTreeMap<&'static str, usize> =
                std::collections::BTreeMap::new();
            let mut shells = 0usize;
            for spec in &demolition_batches {
                let id = self.destruction.mesh_batches.len() as u32;
                let mut batch = engine_physics::DestructibleBatch::new_with_profile(
                    &mut self.physics,
                    id,
                    spec.profile,
                    spec.material_id,
                    spec.mesh_id,
                    spec.tint,
                    0.0,
                    spec.verts.clone(),
                    spec.indices.clone(),
                );
                // Chunk batches are already submitted by their LOD ladder.
                batch.drawn_by_map = spec.drawn_by_map;
                if spec.drawn_by_map {
                    shells += 1;
                }
                self.destruction.mesh_batches.push(batch);
                *by_material.entry(spec.label).or_insert(0) += 1;
            }
            println!(
                "[cq-destruction] live CQ batches={} building_shells={} landmark_models={} by material: {}",
                demolition_batches.len(),
                shells,
                demolition_batches.len() - shells,
                by_material
                    .iter()
                    .map(|(label, count)| format!("{label}={count}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            );
        }

        let meta = crate::city_chunks::active_metamap();
        // chongqing_cbd is entity-free: no lane graph, no ambient traffic pool,
        // no parked fleet and no breakable street furniture is built for it.
        if !crate::city_chunks::geography_cq::active() {
            self.lane_index = Some(LaneSpatialIndex::build(meta));
            self.lane_network = Some(LaneNetwork::from_metamap(meta));
            let quality = match self.quality_preset {
                QualityPreset::Performance => TrafficQuality::Performance,
                QualityPreset::Standard => TrafficQuality::Standard,
                QualityPreset::Ultra => TrafficQuality::Ultra,
            };
            self.ambient_traffic = Some(AmbientTrafficPool::new(quality, 0x5EED_2023));
            println!(
                "[traffic] lanes={} junctions={} pool={} quality={}",
                meta.lanes.len(),
                meta.intersections.len(),
                quality.pool_size(),
                quality.label()
            );
        } else {
            println!("[city] chongqing_cbd entity-free: no traffic, fleet, bots or NPCs");
        }

        // Minimap document: W1's compiled district rows and ledger ids, filtered
        // by the manifest owner selector. No marker position is read from a raw
        // anchor array, and no district polygon is recomputed from a constant.
        match crate::w4_manifest::preflight_map_inputs() {
            Ok(inputs) => println!(
                "[w4] packaged inputs fixture={} digest={} chunks={} parcels={} entrances={} matches={}/{}/{}",
                inputs.fixture.display(),
                inputs.digest,
                inputs.chunks,
                inputs.parcels,
                inputs.entrances,
                inputs.chunks_match,
                inputs.parcels_match,
                inputs.entrances_match
            ),
            Err(err) => {
                println!("[w4] FATAL packaged map inputs: {err}");
                std::process::exit(1);
            }
        }
        let (minimap_data, minimap_index) = crate::minimap_data::build_compiled_minimap(
            &self.district_selector,
            meta,
            &crate::city_chunks::building_lot_aabbs(),
        )
        .unwrap_or_else(|err| {
            println!("[w4] FATAL compiled minimap ids: {err}");
            std::process::exit(1);
        });
        self.minimap_data = minimap_data;
        // The `Fixed` full map draws a coarse document so the 136 px panel stays
        // inside the renderer's vertex budget instead of clipping.
        self.minimap_overview = crate::minimap_data::build_minimap_overview(&self.minimap_data);
        self.minimap_renderer =
            engine_render::MinimapRenderer::new(engine_render::MinimapStyle::default());
        println!(
            "[w4] compiled ids minimap chunks={} lanes={} markers={} districts={} off={:?}",
            minimap_index.chunk_ids.len(),
            minimap_index.lane_ids.len(),
            minimap_index.marker_ids.len(),
            crate::w4_manifest::DISTRICTS
                .iter()
                .filter(|district| self.district_selector.permits(district))
                .count(),
            minimap_index.rejected_districts
        );
        println!(
            "[minimap] roads={} buildings={} districts={} markers={} overview_roads={}",
            self.minimap_data.roads.len(),
            self.minimap_data.buildings.len(),
            self.minimap_data.districts.len(),
            self.minimap_data.markers.len(),
            self.minimap_overview.roads.len()
        );

        // Civilian GLBs (the police fleet keeps its own v0.2.2 upload path).
        //
        // The sets are uploaded on every map: `--drive` spawns a real hull in
        // Chongqing too, and a hull without a render set draws nothing.  Only the
        // ambient fleet and the breakable street furniture stay HK-only.
        for kind in VehicleKind::CIVILIAN {
            let dir = crate::runtime_paths::asset_path(format!("assets/vehicles/{}", kind.asset()));
            let path = dir.join(format!("{}.glb", kind.asset()));
            if let Some(graph) = crate::vehicle_glb::VehicleGraph::parse(&path) {
                let set = crate::vehicle_glb::VehicleRenderSet::upload(renderer, graph, &dir);
                self.vehicle_sets.insert(kind, set);
            } else {
                println!("[vehicle] WARN missing {}", path.display());
            }
        }
        if !crate::city_chunks::geography_cq::active() {
            self.spawn_civilian_fleet();

            // Breakable street furniture along the hero-block carriageways so the
            // driven car has something to plow through.
            let focus = self.player.controller.pos;
            self.build_street_props(focus);
        }

        // 8 headwear / back-gear GLBs share one palette material.
        let dir = crate::character_custom::attachments::attachment_root();
        self.attachments = AttachmentLibrary::load(renderer, &dir);
        println!(
            "[appearance] attachments={} cache_cap={}",
            self.attachments.is_some(),
            self.appearance_cache.capacity()
        );
        self.apply_player_appearance(renderer);

        // W4/W1 hook: the ledger's city ids must still resolve in the imported
        // chain before any district geometry is replaced. The check reports
        // instead of guessing: an unresolved id is printed, never patched over.
        let hook = w4_ledger::compiled_hook();
        println!(
            "[w4] compiled ids stages_ok={} patrol={}/{} mission={} editor={} catalogue_only={} layout={} unresolved={}",
            hook.stages_ok,
            hook.patrol_resolved,
            w4_ledger::PATROL_WAYPOINTS.len(),
            hook.mission_resolved,
            hook.editor_resolved,
            hook.catalogue_only,
            hook.layout_revision,
            hook.unresolved.len()
        );
        if !hook.ok() {
            println!("[w4] compiled-id hook FAILED: {:?}", hook.unresolved);
        }
    }

    /// Spawns the parked civilian fleet through the one vehicle registry.
    ///
    /// Every authored parking slot is registered (87 today); only the nearby,
    /// highest-priority slots inside `PARKED_ACTIVE_BUDGET` get a rapier body,
    /// so the street supercars are enterable without building 87 hulls.
    /// Anchors inside a building footprint are registered as blocked.
    fn spawn_civilian_fleet(&mut self) {
        let meta = crate::city_chunks::active_metamap();
        let focus = crate::map_hk_cyberpunk::gta_spawn_point()
            .unwrap_or_else(|| self.player.controller.pos);
        self.vehicle_registry.clear();
        let registered = self.vehicle_registry.register_parked(&meta.parked_vehicles);
        let lots = crate::city_chunks::building_lot_aabbs();
        let mut blocked = 0usize;
        let mut blocked_slots = Vec::new();
        let mut grounds = Vec::with_capacity(registered);
        for index in 0..registered {
            let Some(slot) = self.vehicle_registry.slot(index as u32) else {
                continue;
            };
            let pos = slot.spec.pos;
            grounds.push(fleet_ground_y_in(&self.physics, pos.x, pos.z));
            if lots
                .iter()
                .any(|lot| lot.contains_point(Vec3::new(pos.x, 0.6, pos.z)))
                && self.vehicle_registry.block_slot(index as u32)
            {
                blocked += 1;
                blocked_slots.push(index as u32);
            }
        }
        let spawned = self.vehicle_registry.activate_nearby(
            &mut self.physics,
            &mut self.vehicles,
            focus,
            crate::vehicles::PARKED_ACTIVE_BUDGET,
            &grounds,
        );
        // V: remember the support each slot booted with, so a later streaming
        // pass needs no re-raycast.
        self.vehicle_registry.set_grounds(&grounds);
        println!(
            "[vehicle] parked registered={registered} active={spawned} budget={} blocked_anchors={blocked} blocked_slots={blocked_slots:?}",
            crate::vehicles::PARKED_ACTIVE_BUDGET
        );
    }

    /// Places breakable bollards / bins / carts along the closest hero lanes.
    fn build_street_props(&mut self, focus: Vec3) {
        use crate::vehicles::{BreakableStreetProp, StreetPropKind};
        const KINDS: [StreetPropKind; 8] = [
            StreetPropKind::Bollard,
            StreetPropKind::TrashBin,
            StreetPropKind::FoodCart,
            StreetPropKind::Streetlamp,
            StreetPropKind::CardboardStack,
            StreetPropKind::UmbrellaTable,
            StreetPropKind::FenceRailing,
            StreetPropKind::TrafficLightPole,
        ];
        let meta = crate::city_chunks::active_metamap();
        let mut id = 0u32;
        for lane in &meta.lanes {
            if lane.lane_kind == crate::metamap::schema::LaneKindTag::Junction {
                continue;
            }
            let Some((start, end)) = meta.lane_ends(lane.id) else {
                continue;
            };
            let mid = (start + end) * 0.5;
            if mid.distance(focus) > 90.0 {
                continue;
            }
            let dir = (end - start).normalize_or_zero();
            let side = dir.cross(Vec3::Y).normalize_or_zero();
            if side.length_squared() < 0.5 {
                continue;
            }
            let pos = mid + side * (lane.width_m * 0.5 + 0.9) + Vec3::Y * 0.45;
            let kind = KINDS[id as usize % KINDS.len()];
            self.street_props.push(BreakableStreetProp::new(
                id,
                kind,
                pos,
                Vec3::new(0.32, 0.45, 0.32),
            ));
            id += 1;
            if id >= 64 {
                break;
            }
        }
        println!(
            "[vehicle] breakable street props={}",
            self.street_props.len()
        );
    }

    /// Lane blockages refreshed every fixed tick from parked / stopped / wrecked
    /// vehicles, so A* traffic routes around them.
    fn lane_obstacles(&self) -> Vec<LaneObstacle> {
        let mut out = Vec::new();
        for actor in &self.vehicles.actors {
            let Some(kin) = actor.body_kinematics(&self.physics) else {
                continue;
            };
            if actor.destroyed {
                out.push(LaneObstacle::wreck(kin.pos));
            } else if kin.linvel.length() < 0.6 {
                out.push(LaneObstacle::parked(kin.pos));
            } else if kin.linvel.length() < 3.0 {
                out.push(LaneObstacle::stopped(kin.pos));
            }
        }
        out
    }

    /// Applies the local appearance to the player rig through the capped cache.
    ///
    /// Palette-UV rigs get the baked outfit material; authored GLB rigs keep
    /// their scanned PBR set (see [`crate::character_rig::RiggedCharacter::uses_palette_uvs`]).
    fn apply_player_appearance(&mut self, renderer: &mut Renderer) {
        let appearance = self.player_appearance.sanitized();
        if let Some(rig) = self.character_rig.as_mut()
            && rig.uses_palette_uvs
        {
            let mut uploader =
                crate::character_custom::palette_baker::RendererTextureUploader::new(renderer);
            rig.material_id = self
                .appearance_cache
                .material_for(&appearance, &mut uploader);
        }
        // Publish the sanitised 10-byte appearance so peers render the same
        // outfit (the worker sanitises it again and keeps old peers working).
        if let Some(net) = self.net.as_mut()
            && net.connected
        {
            net.send_appearance(engine_core::CharacterAppearanceNet::from_bytes(
                appearance.to_net(),
            ));
        }
    }

    /// `C` in the menu / lobby: next jacket + trouser colourway as one outfit.
    fn cycle_player_outfit(&mut self) {
        let top = crate::character_custom::TOP_PALETTE_COUNT.max(1);
        let bottom = crate::character_custom::BOTTOM_PALETTE_COUNT.max(1);
        self.player_appearance.top_palette_idx = (self.player_appearance.top_palette_idx + 1) % top;
        self.player_appearance.bottom_palette_idx =
            (self.player_appearance.bottom_palette_idx + 1) % bottom;
        self.commit_player_appearance("outfit");
    }

    /// `H` in the menu / lobby: next headwear attachment.
    fn cycle_player_headwear(&mut self) {
        let count = crate::character_custom::attachments::HEADWEAR_COUNT.max(1);
        self.player_appearance.headwear_id = (self.player_appearance.headwear_id + 1) % count;
        self.commit_player_appearance("headwear");
    }

    /// `B` in the menu / lobby: next back-gear attachment.
    fn cycle_player_back_gear(&mut self) {
        let count = crate::character_custom::attachments::BACK_GEAR_COUNT.max(1);
        self.player_appearance.back_gear_id = (self.player_appearance.back_gear_id + 1) % count;
        self.commit_player_appearance("back gear");
    }

    /// Applies the edited outfit to the rig, publishes it to peers and writes it
    /// back into the player profile so a restart keeps it.
    fn commit_player_appearance(&mut self, reason: &str) {
        self.player_appearance = self.player_appearance.sanitized();
        if let Some(mut renderer) = self.renderer.take() {
            self.apply_player_appearance(&mut renderer);
            self.renderer = Some(renderer);
        }
        let mut profile = self.gta_stash.load_profile();
        profile.appearance = Some(self.player_appearance);
        if let Err(err) = self.gta_stash.save_profile(&profile) {
            eprintln!("[appearance] profile save failed: {err}");
        }
        println!(
            "[appearance] {reason} -> outfit={}/{} headwear={} back_gear={}",
            self.player_appearance.top_palette_idx,
            self.player_appearance.bottom_palette_idx,
            self.player_appearance.headwear().label(),
            self.player_appearance.back_gear().label(),
        );
    }

    /// `F` while driving exits, `F` next to a drivable car enters. Returns
    /// `true` when the key was consumed so the flashlight toggle is skipped.
    fn try_vehicle_toggle(&mut self) -> bool {
        if self.mode_state.mode() != GameMode::Gta {
            return false;
        }
        // The drone never drives: handing control to a car puts it down first.
        if self.gunship.engaged() {
            self.gunship.disengage();
        }
        if self.vehicles.driven.is_some() {
            let driven = self.vehicles.driven;
            if let Some(exit) = self
                .vehicles
                .exit_driven(&self.physics, self.player.controller.pos)
            {
                if let (Some(net), Some(id)) = (&self.net, driven)
                    && net.connected
                {
                    net.send_vehicle_release(id);
                }
                self.player.controller.pos = exit.position;
                self.player.controller.vel = Vec3::ZERO;
                if exit.scrape_damage > 0.0 {
                    self.player.take_damage(exit.scrape_damage, exit.position);
                }
                self.chase_camera = None;
                self.vehicle_input = VehicleInput::NEUTRAL;
                self.process_vehicle_events();
                return true;
            }
            return false;
        }
        // V: a visible car that had not streamed in yet must exist before the
        // key is resolved, otherwise the ambient fallback wins the interaction
        // for a car the player is looking at. `stream_nearby` is idempotent and
        // bounded, so calling it on the keypress as well as per frame is cheap.
        self.vehicle_registry.stream_nearby(
            &mut self.physics,
            &mut self.vehicles,
            self.player.controller.pos,
            crate::vehicles::PARKED_ACTIVE_BUDGET,
        );
        let mut entered = self
            .vehicles
            .enter_nearest(&self.physics, self.player.controller.pos);
        if entered.is_none() {
            // V carjack: with no physical hull in reach, promote the ambient car
            // whose door socket the player is standing at (same deck, reachable
            // socket) and enter that instead. The reachability rules live in
            // `vehicles::VehicleManager::ambient_drive_candidate`, so the
            // fallback can never reach a car through a wall or from a deck above.
            if self.adopt_ambient_for_carjack().is_some() {
                entered = self
                    .vehicles
                    .enter_nearest(&self.physics, self.player.controller.pos);
            }
        }
        if entered.is_some() {
            self.vehicle_input = VehicleInput::NEUTRAL;
            if let Some(id) = self.vehicles.driven {
                if let Some(net) = &self.net
                    && net.connected
                {
                    net.send_vehicle_claim(id);
                }
            }
            self.process_vehicle_events();
            return true;
        }
        false
    }

    /// W2/V: adopts the ambient traffic car whose door socket the player is
    /// standing at as a physical hull, so the player can carjack it. Returns the
    /// new vehicle id.
    fn adopt_ambient_for_carjack(&mut self) -> Option<u32> {
        let pos = self.player.controller.pos;
        let ambient_id = {
            let net = self.lane_network.as_ref()?;
            let pool = self.ambient_traffic.as_ref()?;
            self.vehicles
                .ambient_drive_candidate(&self.physics, net, pool, pos)?
                .ambient_id
        };
        let archetype = self
            .ambient_traffic
            .as_ref()?
            .ambient_archetype(ambient_id)?;
        let kind = VehicleKind::from_asset(archetype.asset())?;
        let rig = crate::vehicles::load_vehicle_rig(kind)?;
        let net = self.lane_network.as_ref()?;
        let pool = self.ambient_traffic.as_mut()?;
        let id = self
            .vehicles
            .adopt_ambient(&mut self.physics, net, pool, ambient_id, rig)?;
        println!(
            "[traffic] carjack adopted ambient {} -> vehicle {id}",
            kind.label()
        );
        Some(id)
    }

    /// Checks walking/running shoulder bumps between the player and nearby NPCs
    /// so both parties stumble slightly and rebalance like in GTA.
    fn step_player_npc_bumps(&mut self, dt: f32) {
        self.player.bump_timer = (self.player.bump_timer - dt).max(0.0);
        if self.vehicles.driven.is_some() || self.player.hp <= 0.0 {
            return;
        }
        let p_pos = self.player.controller.pos;
        let p_vel = Vec3::new(
            self.player.controller.vel.x,
            0.0,
            self.player.controller.vel.z,
        );
        let speed = p_vel.length();
        for bot in &mut self.bots {
            if !bot.alive
                || bot.knockdown_timer > 0.0
                || bot.standup_timer > 0.0
                || bot.bump_cooldown > 0.0
            {
                continue;
            }
            let delta = bot.pos - p_pos;
            if delta.y.abs() > 1.6 {
                continue;
            }
            let horiz = Vec3::new(delta.x, 0.0, delta.z);
            let dist = horiz.length();
            if dist < 0.72 && (speed > 0.65 || bot.vel.length() > 0.5) {
                let away_to_bot = if dist > 1e-3 {
                    horiz / dist
                } else {
                    Vec3::new(self.player.body_yaw.sin(), 0.0, self.player.body_yaw.cos())
                };
                let strength = (speed / 5.5).clamp(0.45, 1.0);
                bot.apply_walk_bump(away_to_bot, strength);
                // Rebalance player too: gentle push back + stumble tilt.
                self.player.bump_dir = -away_to_bot;
                self.player.bump_strength = (strength * 0.85).clamp(0.35, 0.9);
                self.player.bump_timer = 0.42;
                self.player.controller.pos -= away_to_bot * (0.10 * strength);
                self.player.screen_shake = (self.player.screen_shake + 0.08 * strength).min(0.6);
                self.audio.play_3d(SoundId::SurfaceImpact, bot.pos, -8.0);
                break;
            }
        }
    }

    /// Probes driven-vehicle bumper contact against destructible buildings/structures
    /// and overlapping NPCs right after `physics.step()` resolves collisions.
    fn step_vehicle_impacts(&mut self, dt: f32) {
        self.car_impact_cooldown = (self.car_impact_cooldown - dt).max(0.0);
        let Some(id) = self.vehicles.driven else {
            return;
        };
        let Some((rig, mass_kg, kin, speed, travel_dir, right_dir)) =
            self.vehicles.actor(id).and_then(|actor| {
                let kin = actor.body_kinematics(&self.physics)?;
                let horiz_vel = Vec3::new(kin.linvel.x, 0.0, kin.linvel.z);
                let speed = horiz_vel.length().max(actor.last_speed.abs());
                let travel_dir = if horiz_vel.length_squared() > 0.25 {
                    horiz_vel.normalize()
                } else {
                    let sign = if actor.last_speed >= 0.0 { 1.0 } else { -1.0 };
                    let f = kin.forward() * sign;
                    Vec3::new(f.x, 0.0, f.z).normalize_or_zero()
                };
                let right_dir = Vec3::new(kin.right().x, 0.0, kin.right().z).normalize_or_zero();
                Some((
                    actor.rig,
                    actor.spec.mass_kg,
                    kin,
                    speed,
                    travel_dir,
                    right_dir,
                ))
            })
        else {
            return;
        };

        // 1. GTA-style NPC ragdoll knockback (checked every tick while moving).
        if speed >= 1.8 {
            let hw = rig.collision_half.x + 0.55;
            let hl = rig.collision_half.z + 0.65;
            let inv_rot = kin.rot.inverse();
            let mut hit_any_npc = false;
            for bot in &mut self.bots {
                if !bot.alive {
                    continue;
                }
                if bot.knockdown_timer > 1.2 && !bot.knockdown_grounded {
                    continue;
                }
                let delta = bot.pos - kin.pos;
                if delta.y.abs() > 2.2 {
                    continue;
                }
                let local = inv_rot * delta;
                if local.x.abs() <= hw && local.z.abs() <= hl {
                    let outward = Vec3::new(delta.x, 0.0, delta.z).normalize_or_zero();
                    let push_dir = (travel_dir * 0.72 + outward * 0.55).normalize_or_zero();
                    bot.apply_vehicle_knockdown(push_dir, speed, mass_kg);
                    self.vehicles.hit_npc(id, speed, 80.0, push_dir);
                    self.audio.play_3d(SoundId::SurfaceImpact, bot.pos, -1.0);
                    hit_any_npc = true;
                }
            }
            if hit_any_npc && let Some(cam) = self.chase_camera.as_mut() {
                cam.add_shake((speed * 0.025).clamp(0.12, 0.45));
            }
        }

        // 2. Building / structure / facade destruction right on bumper contact.
        // Uses 3 rays starting from inside the hull via `cast_ray_skip_vehicles`
        // so flush wall contact never starts inside a collider and misses.
        if speed < 2.2 || self.car_impact_cooldown > 0.0 || travel_dir.length_squared() < 0.25 {
            return;
        }
        let max_dist = rig.collision_half.z + 0.85;
        let speed_scale = (speed / 10.0).clamp(0.45, 2.8);
        let carve_radius = 1.15 * speed_scale;
        let struct_damage = 140.0 * speed_scale;
        let pen_energy = 160.0 * speed_scale;
        let mut broke_something = false;
        let mut impact_pos = kin.pos + travel_dir * rig.collision_half.z;
        for lat in [-0.68f32, 0.0, 0.68] {
            let origin = kin.pos + Vec3::Y * 0.15 + right_dir * lat;
            let Some(hit) =
                engine_physics::cast_ray_skip_vehicles(&self.physics, origin, travel_dir, max_dist)
            else {
                continue;
            };
            if hit.normal.y.abs() > 0.82 {
                continue;
            }
            match hit.tag.kind {
                engine_physics::world::ColliderKind::DestructibleWorldBatch => {
                    if let Some(res) = self.destruction.damage_mesh_batch(
                        &mut self.physics,
                        hit.tag.id,
                        hit.pos,
                        hit.normal,
                        carve_radius,
                        struct_damage,
                        pen_energy,
                        travel_dir,
                    ) {
                        impact_pos = hit.pos;
                        broke_something = true;
                        let sound = match res.material {
                            engine_core::MaterialKind::Glass
                            | engine_core::MaterialKind::LedScreen => SoundId::GlassBreak,
                            engine_core::MaterialKind::Metal => SoundId::SurfaceImpact,
                            _ => SoundId::WoodBreak,
                        };
                        self.audio.play_3d(sound, hit.pos, -1.0);
                        break;
                    }
                }
                engine_physics::world::ColliderKind::DestructibleCell
                | engine_physics::world::ColliderKind::DestructibleProp => {
                    if let Some((pos, broke_mat)) = self.destruction.damage_collider(
                        &mut self.physics,
                        hit.tag,
                        struct_damage,
                        travel_dir,
                    ) {
                        impact_pos = pos;
                        broke_something = true;
                        let sound = if broke_mat == engine_core::MaterialKind::Glass {
                            SoundId::GlassBreak
                        } else {
                            SoundId::WoodBreak
                        };
                        self.audio.play_3d(sound, pos, -1.0);
                        break;
                    }
                }
                engine_physics::world::ColliderKind::VoxelWall => {
                    self.destruction.damage_voxel_wall(
                        &mut self.physics,
                        hit.tag.id,
                        hit.pos,
                        hit.normal,
                        carve_radius,
                        struct_damage,
                        false,
                        travel_dir,
                    );
                    impact_pos = hit.pos;
                    broke_something = true;
                    break;
                }
                engine_physics::world::ColliderKind::FracturePiece => {
                    self.destruction.damage_fracture_piece(
                        &mut self.physics,
                        hit.tag.id,
                        hit.pos,
                        hit.normal,
                        struct_damage,
                        travel_dir,
                    );
                    impact_pos = hit.pos;
                    broke_something = true;
                    break;
                }
                _ => {}
            }
        }
        if broke_something {
            self.car_impact_cooldown = 0.22;
            if let Some(driven_id) = self.vehicles.driven {
                let deform_strength = (0.28 + speed * 0.055).clamp(0.32, 0.95);
                self.pending_vehicle_impacts.push((
                    driven_id,
                    impact_pos,
                    -travel_dir,
                    deform_strength,
                    1.85,
                ));
            }
            self.ballistics
                .spawn_sparks(impact_pos, Vec3::new(1.1, 0.9, 0.6), 10);
            self.perf.add(Counter::ParticlesCreated, 10);
            if let Some(cam) = self.chase_camera.as_mut() {
                cam.add_shake((0.18 * speed_scale).clamp(0.15, 0.55));
            }
        }
    }

    /// Drains the drivable-fleet event queue into audio, camera shake, damage
    /// and the open-city wanted system.
    fn process_vehicle_events(&mut self) {
        use crate::vehicles::VehicleEvent;
        let events = self.vehicles.take_events();
        for event in events {
            match event {
                VehicleEvent::Entered { id, kind } => {
                    // Carry parked "taken" state by slot id, not by index.
                    self.vehicle_registry.mark_taken(id);
                    if let Some(kin) = self
                        .vehicles
                        .actor(id)
                        .and_then(|actor| actor.body_kinematics(&self.physics))
                    {
                        let yaw = kin.rot.to_euler(glam::EulerRot::YXZ).0;
                        self.chase_camera = Some(ChaseCamera::new(kin.pos, yaw));
                        self.vehicle_door_anim = Some((
                            id,
                            0.0,
                            0.72,
                            false,
                            self.player.controller.pos,
                            kin.pos + Vec3::Y * 0.85,
                        ));
                    }
                    self.match_state
                        .killfeed
                        .push((format!("DRIVING {}", kind.label()), 3.0));
                }
                VehicleEvent::Exited(placement) => {
                    let prev_id = self.vehicle_door_anim.as_ref().map(|a| a.0).or_else(|| {
                        self.vehicles
                            .actors
                            .iter()
                            .min_by(|a, b| {
                                let da = a
                                    .body_kinematics(&self.physics)
                                    .map(|k| k.pos.distance_squared(placement.position))
                                    .unwrap_or(f32::MAX);
                                let db = b
                                    .body_kinematics(&self.physics)
                                    .map(|k| k.pos.distance_squared(placement.position))
                                    .unwrap_or(f32::MAX);
                                da.total_cmp(&db)
                            })
                            .map(|a| a.id)
                    });
                    if let Some(vid) = prev_id {
                        self.vehicle_door_anim = Some((
                            vid,
                            0.0,
                            0.68,
                            true,
                            self.player.controller.pos,
                            placement.position,
                        ));
                    }
                    self.chase_camera = None;
                    self.match_state
                        .killfeed
                        .push(("VEHICLE EXIT".to_string(), 2.0));
                    self.player.controller.pos = placement.position;
                }
                VehicleEvent::Exploded {
                    id,
                    kind,
                    position,
                    radius,
                    damage,
                } => {
                    self.audio.play_3d(SoundId::Explosion, position, 2.0);
                    self.ballistics.spawn_sparks(
                        position + Vec3::Y * 0.4,
                        Vec3::new(3.0, 1.45, 0.42),
                        36,
                    );
                    self.perf.add(Counter::ParticlesCreated, 36);
                    if self.ballistics.blast_lights.len() < 8 {
                        self.ballistics.blast_lights.push((
                            position + Vec3::Y * 0.9,
                            0.45,
                            radius.max(8.0),
                        ));
                    }
                    // Physical destruction: jolt the vehicle hull, scatter rigid-body
                    // wreckage debris, and seed a rising volumetric blast cloud.
                    if let Some(actor) = self.vehicles.actor(id) {
                        self.physics
                            .apply_body_impulse(actor.body, Vec3::new(1800.0, 9200.0, -1400.0));
                    }
                    self.destruction
                        .spawn_vehicle_debris(&mut self.physics, position, radius);
                    if let Some(renderer) = self.renderer.as_mut() {
                        renderer.volumetrics.deploy_blast_cloud(
                            position + Vec3::Y * 0.6,
                            radius.max(5.5),
                            8.0,
                            &[],
                        );
                    }
                    if let Some(cam) = self.chase_camera.as_mut() {
                        cam.add_shake(0.85);
                    }
                    let player_pos = self.player.controller.pos;
                    let dist = player_pos.distance(position);
                    if dist < radius && self.player.hp > 0.0 {
                        let falloff = (1.0 - dist / radius).clamp(0.0, 1.0);
                        self.player.take_damage(damage * falloff * 0.6, position);
                    }
                    for bot in &mut self.bots {
                        if !bot.alive {
                            continue;
                        }
                        let dist = bot.pos.distance(position);
                        if dist >= radius {
                            continue;
                        }
                        let falloff = (1.0 - dist / radius).clamp(0.0, 1.0);
                        bot.hp -= damage * falloff * 0.6;
                        if bot.hp <= 0.0 {
                            bot.alive = false;
                        }
                    }
                    self.match_state
                        .killfeed
                        .push((format!("{} EXPLODED", kind.label()), 4.0));
                }
                VehicleEvent::EngineFire { position, .. } => {
                    self.ballistics
                        .spawn_sparks(position, Vec3::new(1.4, 0.45, 0.12), 10);
                    self.perf.add(Counter::ParticlesCreated, 10);
                }
                VehicleEvent::Dent {
                    id,
                    position,
                    severity,
                    damage,
                    ..
                } => {
                    self.ballistics
                        .spawn_sparks(position, Vec3::new(0.9, 0.8, 0.5), 6);
                    self.perf.add(Counter::ParticlesCreated, 6);
                    if let Some(cam) = self.chase_camera.as_mut() {
                        cam.add_shake(severity * 0.35);
                    }
                    // Route vehicle impacts into the same destruction system
                    // bullets use so slamming walls, facades, glass or props
                    // breaks and spalls them with physical debris.
                    if let Some(actor) = self.vehicles.actor(id)
                        && let Some(kin) = actor.body_kinematics(&self.physics)
                    {
                        let raw_dir = (position - kin.pos).normalize_or_zero();
                        let dir = if raw_dir.length_squared() > 0.25 {
                            raw_dir
                        } else {
                            kin.forward()
                        };
                        let probe_start = position + dir * 0.08;
                        if let Some(hit) =
                            engine_physics::cast_ray(&self.physics, probe_start, dir, 2.2, true)
                        {
                            let carve_radius = 1.0 + severity * 1.45;
                            let struct_damage = (damage * 2.2).max(28.0);
                            let pen_energy = 110.0 + severity * 260.0;
                            match hit.tag.kind {
                                engine_physics::world::ColliderKind::DestructibleWorldBatch => {
                                    if let Some(res) = self.destruction.damage_mesh_batch(
                                        &mut self.physics,
                                        hit.tag.id,
                                        hit.pos,
                                        hit.normal,
                                        carve_radius,
                                        struct_damage,
                                        pen_energy,
                                        dir,
                                    ) && res.smashed
                                    {
                                        let sound = match res.material {
                                            engine_core::MaterialKind::Glass
                                            | engine_core::MaterialKind::LedScreen => {
                                                SoundId::GlassBreak
                                            }
                                            engine_core::MaterialKind::Metal => {
                                                SoundId::SurfaceImpact
                                            }
                                            _ => SoundId::WoodBreak,
                                        };
                                        self.audio.play_3d(sound, hit.pos, -1.0);
                                    }
                                }
                                engine_physics::world::ColliderKind::DestructibleCell
                                | engine_physics::world::ColliderKind::DestructibleProp => {
                                    if let Some((pos, broke_mat)) =
                                        self.destruction.damage_collider(
                                            &mut self.physics,
                                            hit.tag,
                                            struct_damage,
                                            dir,
                                        )
                                    {
                                        let sound = if broke_mat == engine_core::MaterialKind::Glass
                                        {
                                            SoundId::GlassBreak
                                        } else {
                                            SoundId::WoodBreak
                                        };
                                        self.audio.play_3d(sound, pos, -1.0);
                                    }
                                }
                                engine_physics::world::ColliderKind::VoxelWall => {
                                    self.destruction.damage_voxel_wall(
                                        &mut self.physics,
                                        hit.tag.id,
                                        hit.pos,
                                        hit.normal,
                                        carve_radius,
                                        struct_damage,
                                        false,
                                        dir,
                                    );
                                }
                                engine_physics::world::ColliderKind::FracturePiece => {
                                    self.destruction.damage_fracture_piece(
                                        &mut self.physics,
                                        hit.tag.id,
                                        hit.pos,
                                        hit.normal,
                                        struct_damage,
                                        dir,
                                    );
                                }
                                _ => {}
                            }
                        }
                    }
                }
                VehicleEvent::SmashedProp(smash) => {
                    let color = if smash.sparks {
                        Vec3::new(1.5, 1.15, 0.45)
                    } else {
                        Vec3::new(0.85, 0.78, 0.62)
                    };
                    self.ballistics
                        .spawn_sparks(smash.position, color, smash.shards as usize * 2);
                    self.perf
                        .add(Counter::ParticlesCreated, smash.shards as u64 * 2);
                    // W4: the impact kind owns its cue; a metal crunch is a dry
                    // surface transient, never the ringing casing ping.
                    let sound = smash.sound.sound_id();
                    self.audio.play_3d(sound, smash.position, -2.0);
                }
                VehicleEvent::CivilianEjected { .. } => {
                    if let Some(gta) = self.mode_state.gta_mut() {
                        gta.wanted.escalate_stars(1);
                    }
                }
                VehicleEvent::HitNpc { .. } => {}
                VehicleEvent::Horn { id } => {
                    if let Some(kin) = self
                        .vehicles
                        .actor(id)
                        .and_then(|actor| actor.body_kinematics(&self.physics))
                    {
                        self.audio.play_3d(SoundId::NeonBuzz, kin.pos, -4.0);
                    }
                }
            }
        }
    }

    /// Advances the ambient traffic pool and refreshes the lane blockage grid.
    fn step_ambient_traffic(&mut self, dt: f32) {
        if self.mode_state.mode() != GameMode::Gta {
            return;
        }
        let player = self.player.controller.pos;
        // V: the parked budget follows the player. Activation happens on
        // approach, before the interaction key is pressed, so `enter_nearest`
        // can never lose to the ambient fallback for a car that exists but had
        // not streamed in yet.
        self.vehicle_registry.stream_nearby(
            &mut self.physics,
            &mut self.vehicles,
            player,
            crate::vehicles::PARKED_ACTIVE_BUDGET,
        );
        let forward = self.player.forward();
        let now = self.timestep.total_sim_time;
        let obstacles = self.lane_obstacles();
        let blocked = if let Some(index) = self.lane_index.as_mut() {
            index.update_dynamic_blockages(&obstacles, now);
            index.blocked_lanes(now)
        } else {
            Vec::new()
        };
        if let (Some(net), Some(pool)) = (self.lane_network.as_ref(), self.ambient_traffic.as_mut())
        {
            self.perf.stage_begin(Stage::Traffic);
            // W2: every live physical hull reserves its lane slot before the
            // ambient pool proposes movement, so no car shares a stopped body.
            self.vehicles.publish_traffic(&self.physics, net, pool);
            let update = pool.update(net, AmbientContext::new(player, forward, now, dt), &blocked);
            self.perf
                .add(Counter::TrafficSpawned, update.spawned.len() as u64);
            self.perf
                .add(Counter::TrafficRecycled, update.removed.len() as u64);
            self.perf
                .set_gauge(Gauge::TrafficVehicles, pool.vehicles().len() as u32);
            self.perf.stage_end();
            // W2: bounded low-speed separation for hulls that could not yield.
            self.vehicles
                .resolve_traffic_contacts(&mut self.physics, pool);
            // V: an ambient car is drawn from its lane sample and never
            // simulated. Give every car the player can reach one fixed box so
            // the capsule cannot walk through a taxi it can see; the box is
            // handed to the physical hull on carjack and released on stream-out.
            self.vehicles
                .sync_ambient_proxies(&mut self.physics, net, pool, player);
        }
    }

    fn sync_gta_police_vehicles(&mut self, tier: crate::modes::HeatTier) {
        use crate::police_response::PoliceVehicleKind;
        let wanted = self
            .police_demo_force
            .or_else(|| PoliceVehicleKind::from_tier(tier));
        // Resolve the GLB first: the Caiman answers 3-star calls, the Bearcat
        // only steps in when the Caiman asset is missing from this build.
        let mut fell_back_from = None;
        let target = wanted.and_then(|wanted| {
            if self.police_vehicle_assets[police_kind_index(wanted)].is_some() {
                Some(wanted)
            } else {
                let fallback = wanted
                    .fallback()
                    .filter(|kind| self.police_vehicle_assets[police_kind_index(*kind)].is_some());
                if fallback.is_some() {
                    fell_back_from = Some(wanted);
                }
                fallback
            }
        });
        // W5: a tier change ends the *dispatch*, not the hull. `end_dispatch`
        // leaves the body where it parked and makes it enterable, so a car the
        // player has not entered never disappears in front of them. Collection
        // is the separate, distance-based policy in `collect_police_hulls`.
        let stars = self.mode_state.gta().map_or(0, |gta| gta.wanted.stars());
        let reason = format!("wanted {stars} stars");
        let stale: Vec<usize> = self
            .police_vehicles
            .iter()
            .enumerate()
            .filter(|(_, actor)| {
                // Never despawn a hull the player is driving.
                let driving =
                    actor.vehicle_id.is_some() && self.vehicles.driven == actor.vehicle_id;
                !driving && actor.rules.is_live() && Some(actor.rules.kind) != target
            })
            .map(|(index, _)| index)
            .collect();
        for index in stale.into_iter().rev() {
            self.end_police_dispatch(index, &reason);
        }
        let Some(kind) = target else {
            return;
        };
        if self
            .police_vehicles
            .iter()
            .any(|actor| actor.rules.kind == kind && actor.rules.is_live())
        {
            return;
        }
        if let Some(missing) = fell_back_from {
            println!(
                "[gta] police {} GLB missing - falling back to {}",
                missing.label(),
                kind.label()
            );
        }
        let player = self.player.controller.pos.to_array();
        let Some(rules) = crate::police_response::PoliceVehicle::spawn(kind, player) else {
            println!(
                "[gta] police {} has no legal lane route - keeping the infantry response",
                kind.label()
            );
            return;
        };
        println!(
            "[gta] police {} dispatched from {} (route {:.1} m, {} officers)",
            kind.label(),
            rules.entry,
            rules.route.length,
            rules.officers
        );
        self.match_state
            .killfeed
            .push((format!("{} RESPONDING", kind.label()), 4.0));
        // B2: the route planner owns the pose, the registry owns the hull. One
        // manager body per unit, occupied by `Ai(unit)` until the crew dismounts.
        let unit_id = self.police_unit_seq;
        self.police_unit_seq = self.police_unit_seq.wrapping_add(1);
        let vehicle_id = self.vehicle_registry.ensure_police(
            &mut self.physics,
            &mut self.vehicles,
            unit_id,
            kind.drive_kind(),
            Vec3::from(rules.pos),
            rules.yaw,
            rules.pos[1],
        );
        if vehicle_id.is_none() {
            println!(
                "[gta] WARN police {} has no registry budget for a hull",
                kind.label()
            );
        } else {
            self.perf.add(Counter::VehicleActivations, 1);
        }
        self.police_vehicles.push(PoliceVehicleActor {
            rules,
            unit_id,
            vehicle_id,
            officers: Vec::new(),
        });
    }

    /// Ends one dispatch without touching its hull (W5).
    ///
    /// The crew stands down, the route planner retires and the registry leaves
    /// the parked body enterable. The actor stays in the list so its abandoned
    /// hull can be reclaimed later by [`Self::collect_police_hulls`].
    fn end_police_dispatch(&mut self, index: usize, reason: &str) {
        let Some(actor) = self.police_vehicles.get(index) else {
            return;
        };
        let unit_id = actor.unit_id;
        let kind = actor.rules.kind;
        let vehicle = actor.vehicle_id;
        let officers = actor.officers.clone();
        self.vehicle_registry
            .end_dispatch(&mut self.vehicles, unit_id);
        if let Some(actor) = self.police_vehicles.get_mut(index) {
            actor.rules.retire();
            actor.officers.clear();
        }
        for bot_index in officers {
            if let Some(bot) = self.bots.get_mut(bot_index) {
                bot.alive = false;
                bot.sync_colliders(&mut self.physics);
            }
        }
        println!(
            "[gta] police {} dispatch ended ({reason}) unit={unit_id} hull={:?} stays enterable",
            kind.label(),
            vehicle
        );
    }

    /// Reclaims abandoned police hulls one at a time (W5).
    ///
    /// The registry owns the whole policy (`!occupied`, not player-driven, no
    /// pending interaction, outside the retire radius, past the grace period),
    /// so this loop only asks and removes the actor when the hull is really
    /// gone. The visual/body is never removed while `collect_police` is false.
    fn collect_police_hulls(&mut self, dt: f32) {
        let player_pos = self.player.controller.pos;
        let pending = self.vehicles.drive_prompt(&self.physics, player_pos);
        let abandoned: Vec<(usize, u32, Option<u32>)> = self
            .police_vehicles
            .iter()
            .enumerate()
            .filter(|(_, actor)| !actor.rules.is_live())
            .map(|(index, actor)| (index, actor.unit_id, actor.vehicle_id))
            .collect();
        let mut collected = Vec::new();
        for (index, unit_id, vehicle) in abandoned {
            let driven = vehicle.is_some() && self.vehicles.driven == vehicle;
            let interacting =
                vehicle.is_some_and(|id| pending.as_ref().is_some_and(|p| p.vehicle_id == id));
            let ctx = crate::vehicles::registry::PoliceCollectContext::new(player_pos, dt)
                .with_driver(driven)
                .with_interaction(interacting);
            if self.vehicle_registry.collect_police(
                &mut self.physics,
                &mut self.vehicles,
                unit_id,
                ctx,
            ) {
                collected.push((index, vehicle));
            }
        }
        for (index, vehicle) in collected.into_iter().rev() {
            // W2: the body is gone, so hand its lane slot back to the pool.
            if let (Some(id), Some(pool)) = (vehicle, self.ambient_traffic.as_mut()) {
                self.vehicles.release_traffic(pool, id);
            }
            let actor = self.police_vehicles.remove(index);
            println!(
                "[gta] police {} hull collected unit={} (out of range and unoccupied)",
                actor.rules.kind.label(),
                actor.unit_id
            );
        }
    }

    /// W1: lead officer of the first deployed patrol crew.
    fn police_lead_candidate(&self) -> Option<(u32, usize)> {
        use crate::police_response::PolicePhase;
        self.police_vehicles
            .iter()
            .filter(|actor| actor.rules.is_live() && actor.rules.phase == PolicePhase::Dismounted)
            .find_map(|actor| {
                actor
                    .officers
                    .iter()
                    .copied()
                    .find(|slot| self.bots.get(*slot).is_some_and(|bot| bot.alive))
                    .map(|slot| (actor.unit_id, slot))
            })
    }

    /// Sets every officer of one unit to `HoldFire` or `Lethal` (W1).
    fn set_officer_engagement(&mut self, unit_id: u32, lethal: bool) {
        use crate::bots::RulesOfEngagement;
        let mode = if lethal {
            RulesOfEngagement::Lethal
        } else {
            RulesOfEngagement::HoldFire
        };
        for actor in &self.police_vehicles {
            if actor.unit_id != unit_id {
                continue;
            }
            for slot in &actor.officers {
                if let Some(bot) = self.bots.get_mut(*slot)
                    && bot.engagement != mode
                {
                    bot.set_engagement(mode);
                }
            }
        }
    }

    /// True when the player's view direction points at `target` inside `range`.
    fn aim_within(&self, target: Vec3, range: f32, cos_half_angle: f32) -> bool {
        let to = target + Vec3::Y * 1.2 - self.player.controller.eye_pos();
        if to.length() > range || to.length_squared() < 0.01 {
            return false;
        }
        let forward = self.player.forward();
        forward.normalize_or_zero().dot(to.normalize_or_zero()) >= cos_half_angle
    }

    /// The existing GTA safe respawn, reused by the W1 arrest outcome.
    fn gta_safe_respawn(&mut self) {
        let spawn = self
            .map
            .as_ref()
            .map(|map| self.gta_spawn_point(&map.spawn_ct))
            .unwrap_or(Vec3::new(-0.8, 0.25, -42.0));
        crate::modes::respawn_gta(&mut self.player, spawn);
    }

    /// W1: one fixed step of the low-heat police encounter.
    ///
    /// The host gathers what the rules cannot see (lead officer, line of sight,
    /// aim/fire, arrival) and applies the single event they return. The state is
    /// host-local: no wire field in `GtaNetState` changes.
    fn step_police_encounter(&mut self, dt: f32) {
        use crate::police_response::{
            GTA_POLICE_CHALLENGE_RANGE_M, GTA_POLICE_SAME_LEVEL_M, PoliceContactEvent,
            PoliceContactInput, PoliceContactPhase, PoliceEncounter,
        };
        // The pinned heat floor only lives while a challenge is being enforced,
        // so every early return below drops it before it can outlive contact.
        if let Some(gta) = self.mode_state.gta_mut() {
            gta.wanted.held_floor = None;
        }
        let Some((tier, stars)) = self
            .mode_state
            .gta()
            .map(|gta| (gta.wanted.tier(), gta.wanted.stars()))
        else {
            self.police_encounter = None;
            return;
        };
        // Keep one encounter per dispatch: re-target only when the unit ends.
        // A new encounter only starts on the low-heat investigate tier while the
        // meter is actually wanted; anything hotter goes straight to the
        // existing hostile response.
        if self.police_encounter.is_none()
            && (stars == 0 || tier != crate::modes::HeatTier::PatrolInvestigate)
        {
            return;
        }
        let lead = match self.police_encounter.as_ref() {
            Some(encounter) => Some((encounter.unit_id, encounter.officer)),
            None => self.police_lead_candidate(),
        };
        let Some((unit_id, officer)) = lead else {
            if let Some(old) = self.police_encounter.take() {
                self.set_officer_engagement(old.unit_id, true);
            }
            return;
        };
        if self
            .police_encounter
            .as_ref()
            .is_none_or(|encounter| encounter.unit_id != unit_id)
        {
            if let Some(old) = self.police_encounter.take() {
                self.set_officer_engagement(old.unit_id, true);
            }
            self.police_encounter = Some(PoliceEncounter::new(unit_id, officer));
            println!("[gta] POLICE encounter opened unit={unit_id} officer={officer}");
        }
        let player_pos = self.player.controller.pos;
        let Some(officer_pos) = self.bots.get(officer).map(|bot| bot.pos) else {
            self.police_encounter = None;
            return;
        };
        let eye = officer_pos + Vec3::Y * 1.5;
        let chest = player_pos + Vec3::Y * 1.2;
        let to_player = chest - eye;
        let line_of_sight = engine_physics::cast_ray_world(
            &self.physics,
            eye,
            to_player,
            to_player.length().max(0.05),
        )
        .is_none();
        let aiming_at_officer = self.player.aiming && self.aim_within(officer_pos, 25.0, 0.5);
        let fired_at_officer = self.police_contact_shot && self.aim_within(officer_pos, 40.0, 0.75);
        let input = PoliceContactInput {
            dt,
            player_pos: player_pos.to_array(),
            officer_pos: officer_pos.to_array(),
            line_of_sight,
            aiming_at_officer,
            fired_at_officer,
            tier,
            stars,
            // Only a deployed crew reaches this loop, so the unit has arrived.
            arrived: true,
        };
        let step = match self.police_encounter.as_mut() {
            Some(encounter) => encounter.step(&input),
            None => return,
        };
        // Approach, challenge and pursuit stay non-lethal; only the hostile
        // hand-over restores the officers' standing rules of engagement.
        self.set_officer_engagement(unit_id, step.phase == PoliceContactPhase::Hostile);
        if let Some(text) = step.challenge {
            self.match_state.killfeed.push((text.to_string(), 5.0));
            self.match_state.status_banner = text.to_string();
            self.audio.play_2d(SoundId::HitmarkerBody, -8.0);
            println!(
                "[gta] POLICE challenge unit={unit_id} window={:.1}s",
                step.window_left
            );
        }
        match step.event {
            Some(PoliceContactEvent::Arrested { unit_id: arrested }) => {
                // Rules clear the heat, the existing HeatCleared handler
                // withdraws the response, and the safe respawn runs exactly once
                // because the encounter is cleared right here.
                let events = self
                    .mode_state
                    .gta_mut()
                    .map(|gta| gta.on_arrest())
                    .unwrap_or_default();
                self.apply_gta_events(events);
                self.match_state
                    .killfeed
                    .push((String::from("ARRESTED"), 6.0));
                self.match_state.status_banner = String::from("ARRESTED - WANTED HEAT CLEARED");
                self.gta_safe_respawn();
                self.police_encounter = None;
                println!("[gta] POLICE arrested unit={arrested} heat cleared - one safe respawn");
            }
            Some(PoliceContactEvent::Cancelled(reason)) => {
                self.match_state
                    .killfeed
                    .push((format!("POLICE {}", reason.label()), 3.5));
                println!(
                    "[gta] POLICE encounter cancelled ({}) unit={unit_id}",
                    reason.label()
                );
            }
            Some(PoliceContactEvent::StoodDown) => {
                self.set_officer_engagement(unit_id, true);
                self.police_encounter = None;
                println!("[gta] POLICE stood down (heat cleared) unit={unit_id}");
            }
            Some(PoliceContactEvent::Challenged) | None => {}
        }
        // Pin the tier that opened the contact while the player is still
        // compliant, in range, on the same deck and in sight: otherwise decay
        // clears the star inside the 4 s window and the response stands down
        // before it can arrest. Flight, aim, fire and the hostile hand-over all
        // resolve to `None`, which hands the meter back to normal decay.
        let stars_now = self
            .mode_state
            .gta()
            .map(|gta| gta.wanted.stars())
            .unwrap_or(0);
        let held = police_heat_floor(
            step.phase,
            !aiming_at_officer && !fired_at_officer,
            officer_pos.distance(player_pos) <= GTA_POLICE_CHALLENGE_RANGE_M,
            (player_pos.y - officer_pos.y).abs() <= GTA_POLICE_SAME_LEVEL_M,
            line_of_sight,
            stars_now,
        );
        if let Some(gta) = self.mode_state.gta_mut() {
            gta.wanted.held_floor = held;
        }
    }

    /// Despawns one unit: hands its hull back to the registry and drops the crew.
    ///
    /// W5 keeps this only for the mode-exit hard reset; a wanted **tier change**
    /// goes through [`Self::end_police_dispatch`] so the car stays parked.
    fn withdraw_police_vehicle(&mut self, index: usize, reason: &str) {
        if index >= self.police_vehicles.len() {
            return;
        }
        let mut actor = self.police_vehicles.remove(index);
        actor.rules.retire();
        self.vehicle_registry
            .release_police(&mut self.physics, &mut self.vehicles, actor.unit_id);
        for bot_index in actor.officers.drain(..) {
            if let Some(bot) = self.bots.get_mut(bot_index) {
                bot.alive = false;
                bot.sync_colliders(&mut self.physics);
            }
        }
        println!(
            "[gta] police {} withdrawn ({reason})",
            actor.rules.kind.label()
        );
    }

    /// One fixed step of the response fleet: drive, park, deploy, stay as cover.
    ///
    /// `police_response::PoliceVehicle` stays the route planner; its pose is
    /// handed to the registry's manager-owned rapier body every step, so the
    /// hull is a single collider the player can enter after the crew dismounts.
    fn tick_gta_police(&mut self, dt: f32) {
        if self.police_vehicles.is_empty() {
            return;
        }
        let player = self.player.controller.pos.to_array();
        let mut dismounts: Vec<(usize, Vec<Vec3>)> = Vec::new();
        for (index, actor) in self.police_vehicles.iter_mut().enumerate() {
            // W5: an ended dispatch keeps its hull parked; nothing drives it.
            if !actor.rules.is_live() {
                continue;
            }
            // A player who entered the hull owns its pose now.
            if actor.vehicle_id.is_some() && self.vehicles.driven == actor.vehicle_id {
                continue;
            }
            for event in actor.rules.tick(dt, player, None) {
                if let crate::police_response::PoliceEvent::Dismount { count, positions } = event {
                    dismounts.push((
                        index,
                        positions
                            .iter()
                            .take(count as usize)
                            .map(|pos| Vec3::from(*pos))
                            .collect(),
                    ));
                }
            }
        }
        for index in 0..self.police_vehicles.len() {
            let actor = &self.police_vehicles[index];
            if !actor.rules.is_live() {
                continue;
            }
            if actor.vehicle_id.is_some() && self.vehicles.driven == actor.vehicle_id {
                continue;
            }
            let pos = Vec3::from(actor.rules.pos);
            let yaw = actor.rules.yaw;
            self.vehicle_registry.sync_police_pose(
                &mut self.physics,
                &self.vehicles,
                actor.unit_id,
                pos,
                yaw,
            );
        }
        for (index, positions) in dismounts {
            let Some(kind) = self.police_vehicles.get(index).map(|a| a.rules.kind) else {
                continue;
            };
            self.hand_over_police_hull(index);
            self.deploy_police_officers(index, kind, &positions);
            self.match_state.killfeed.push((
                format!("{} - {} OFFICERS DEPLOYED", kind.label(), positions.len()),
                4.5,
            ));
            self.alert_gta_guards(self.player.controller.pos, 24.0);
        }
        // W5: reclaim abandoned hulls that are far, unoccupied and unseen.
        self.collect_police_hulls(dt);
    }

    /// Hands the parked hull from the route planner to the player: the body
    /// stays exactly where it stopped and the occupant becomes `Empty`, so the
    /// PatrolCar / Caiman / Bearcat is enterable through the normal `[E]` path.
    fn hand_over_police_hull(&mut self, index: usize) {
        let Some(actor) = self.police_vehicles.get(index) else {
            return;
        };
        let pos = Vec3::from(actor.rules.pos);
        let yaw = actor.rules.yaw;
        let unit_id = actor.unit_id;
        self.vehicle_registry.sync_police_pose(
            &mut self.physics,
            &self.vehicles,
            unit_id,
            pos,
            yaw,
        );
        let Some(vehicle_id) = actor.vehicle_id else {
            return;
        };
        self.vehicle_registry
            .set_occupant(&mut self.vehicles, vehicle_id, Occupant::Empty);
        println!(
            "[gta] police {} handed over (vehicle {} enterable)",
            actor.rules.kind.label(),
            vehicle_id
        );
    }

    /// Spawns the crew as hostile bots with the `police` / `police_tactical` rig.
    fn deploy_police_officers(
        &mut self,
        index: usize,
        kind: crate::police_response::PoliceVehicleKind,
        positions: &[Vec3],
    ) {
        use crate::police_response::PoliceVehicleKind;
        let (profile, tint) = match kind {
            PoliceVehicleKind::PatrolCar => (BotProfile::Assault, Vec3::new(0.36, 0.42, 0.62)),
            PoliceVehicleKind::Caiman | PoliceVehicleKind::Bearcat => {
                (BotProfile::CyberSwat, Vec3::new(0.24, 0.27, 0.34))
            }
        };
        let mut slots = Vec::new();
        for (n, pos) in positions.iter().enumerate() {
            let slot = self.bots.len();
            let mut bot = Bot::spawn(
                &mut self.physics,
                slot as u32,
                format!("{} {}", kind.officer_asset().to_uppercase(), n + 1),
                Team::T,
                *pos + Vec3::Y * 0.05,
                0,
            );
            bot.profile = profile;
            bot.weapon = profile.default_weapon();
            bot.hp = profile.max_hp();
            bot.max_hp = profile.max_hp();
            bot.armor = profile.armor();
            bot.has_helmet = !matches!(kind, PoliceVehicleKind::PatrolCar);
            bot.body_scale = 1.0;
            bot.tint = tint;
            bot.role = match kind {
                PoliceVehicleKind::PatrolCar => SquadRole::Flanker,
                PoliceVehicleKind::Caiman | PoliceVehicleKind::Bearcat => SquadRole::Suppressor,
            };
            bot.fire_cooldown = 0.8 + n as f32 * 0.25;
            bot.sync_colliders(&mut self.physics);
            self.bots.push(bot);
            slots.push(slot);
        }
        if let (Some(renderer), Some(template)) = (
            self.renderer.as_mut(),
            self.police_officer_templates[police_kind_index(kind)].as_ref(),
        ) {
            for slot in &slots {
                let rig = template.instantiate(renderer);
                self.bots[*slot].set_rig(rig);
            }
        }
        if let Some(actor) = self.police_vehicles.get_mut(index) {
            actor.officers.extend(slots);
        }
        println!(
            "[gta] police {} deployed {} {} officers",
            kind.label(),
            positions.len(),
            kind.officer_asset()
        );
    }

    /// `--gta-police-demo`: parks a responding unit on the Des Voeux tram stop
    /// and deploys the crew for the Phase 5 captures.
    fn stage_gta_police_demo(&mut self, demo: GtaPoliceDemo) {
        use crate::police_response::{PolicePhase, PoliceVehicleKind};
        // Clear the ambient gang patrols so the capture shows the police unit and
        // its crew instead of a firefight in the background.
        let bystanders: Vec<usize> = self
            .gta_gang_bots
            .iter()
            .map(|tracked| tracked.bot_index)
            .collect();
        for index in bystanders {
            if let Some(bot) = self.bots.get_mut(index) {
                bot.alive = false;
                bot.sync_colliders(&mut self.physics);
            }
        }
        let kind = match demo {
            GtaPoliceDemo::Patrol => PoliceVehicleKind::PatrolCar,
            GtaPoliceDemo::Caiman => PoliceVehicleKind::Caiman,
            GtaPoliceDemo::Bearcat => PoliceVehicleKind::Bearcat,
        };
        let stars = match kind {
            PoliceVehicleKind::PatrolCar => 2,
            _ => 3,
        };
        // Pin the demo to this vehicle even though the live tier would pick the
        // Caiman, so the Bearcat fallback path stays capturable.
        self.police_demo_force = Some(kind);
        if let Some(gta) = self.mode_state.gta_mut() {
            gta.wanted.escalate_stars(stars);
        }
        let tier = self
            .mode_state
            .gta()
            .map(|gta| gta.wanted.tier())
            .unwrap_or_default();
        self.sync_gta_police_vehicles(tier);
        let slot = match self
            .police_vehicles
            .iter()
            .position(|actor| actor.rules.kind == kind)
            .or_else(|| {
                self.police_vehicles
                    .iter()
                    .position(|actor| actor.rules.is_live())
            }) {
            Some(slot) => slot,
            None => {
                println!("[gta] WARN police demo could not dispatch {}", kind.label());
                return;
            }
        };
        // The staged unit may be the fallback vehicle when the requested GLB is
        // missing; use its actual kind for the crew, cover box and log.
        let kind = self.police_vehicles[slot].rules.kind;
        let waypoints = crate::map_hk_cyberpunk::v022_gta_anchors::cash_route_waypoints();
        // Park between the tram-stop and market beats, clear of the shelter so
        // the capture shows the hull, its wheels and the deployed crew.
        let spot = waypoints
            .get(3)
            .map(|waypoint| waypoint.anchor.pos)
            .unwrap_or(Vec3::new(-50.0, 0.1, -14.95));
        let yaw = std::f32::consts::FRAC_PI_2;
        {
            let actor = &mut self.police_vehicles[slot];
            actor.rules.pos = [spot.x - 5.0, spot.y + 0.02, spot.z];
            actor.rules.yaw = yaw;
            actor.rules.speed = 0.0;
            actor.rules.wheel_spin = 0.35;
            actor.rules.steer = 0.0;
            actor.rules.phase = PolicePhase::Dismounted;
        }
        // Capture staging: the real dismount uses both flanks, but that hides one
        // officer behind the hull from this camera, so the demo steps the crew out
        // along the near flank in a staggered line.
        let base = Vec3::from(self.police_vehicles[slot].rules.pos);
        let forward = Vec3::new(yaw.sin(), 0.0, yaw.cos());
        let right = Vec3::new(forward.z, 0.0, -forward.x);
        let positions: Vec<Vec3> = {
            let count = self.police_vehicles[slot].rules.officers as usize;
            (0..count)
                .map(|index| {
                    let row = (index / 2) as f32;
                    base - forward * (0.8 + row * 1.5) - right * (2.0 + (index % 2) as f32 * 1.2)
                })
                .collect()
        };
        // Move the registry-owned hull to the staged pose and hand it over, so
        // the demo capture shows the same enterable body a live dismount leaves.
        {
            let pos = Vec3::from(self.police_vehicles[slot].rules.pos);
            let unit_id = self.police_vehicles[slot].unit_id;
            self.vehicle_registry.sync_police_pose(
                &mut self.physics,
                &self.vehicles,
                unit_id,
                pos,
                yaw,
            );
        }
        self.hand_over_police_hull(slot);
        self.deploy_police_officers(slot, kind, &positions);
        self.player.respawn(base + right * 40.0 + Vec3::Y * 0.05);
        // Rear three-quarter view: the crew dismounts behind the hull, so this is
        // where the officers and the light bar both read.
        let camera = base - forward * 7.5 - right * 5.0 + Vec3::Y * 2.9;
        let target = base + Vec3::Y * 1.1;
        let (cam_yaw, cam_pitch) = look_at_ypr(camera, target);
        if self.cam_override.is_none() {
            self.cam_override = Some((camera, cam_yaw, cam_pitch));
        }
        println!(
            "[gta] police demo {} {} at ({:.1},{:.1}) with {} officers",
            kind.label(),
            self.police_vehicles[slot].rules.phase.label(),
            base.x,
            base.z,
            positions.len()
        );
    }

    /// Maps bodied gang bots that died since `before` back onto their cohort and
    /// advances the linked contract.
    fn step_gta_gang_casualties(&mut self, before: &[bool]) {
        let mut killed = Vec::new();
        let mut boss_killed = false;
        if let Some(boss) = self.gta_boss.as_ref().filter(|boss| !boss.defeated) {
            let was = before.get(boss.bot_index).copied().unwrap_or(false);
            let now = self.bots.get(boss.bot_index).is_some_and(|bot| bot.alive);
            boss_killed = was && !now;
        }
        for tracked in &mut self.gta_gang_bots {
            if tracked.reported {
                continue;
            }
            let was = before.get(tracked.bot_index).copied().unwrap_or(false);
            let now = self
                .bots
                .get(tracked.bot_index)
                .is_some_and(|bot| bot.alive);
            if was && !now {
                tracked.reported = true;
                killed.push((tracked.cohort_id, tracked.lieutenant, tracked.faction));
            }
        }
        if boss_killed {
            self.defeat_gta_boss();
        }
        for (cohort, lieutenant, faction) in killed {
            let events = self
                .mode_state
                .gta_mut()
                .map(|gta| gta.on_cohort_kills(cohort, 1, u8::from(lieutenant)))
                .unwrap_or_default();
            self.apply_gta_events(events);
            self.match_state.killfeed.push((
                format!(
                    "{} {} DOWN",
                    faction.label(),
                    if lieutenant { "LT" } else { "MEMBER" }
                ),
                4.0,
            ));
        }
    }

    /// One-shot Silver Fox payout: wallet/stash reward plus a crackable vault
    /// safe dropped where the boss fell.
    fn defeat_gta_boss(&mut self) {
        let Some(boss_index) = self.gta_boss.as_ref().map(|boss| boss.bot_index) else {
            return;
        };
        if self.gta_boss.as_ref().is_some_and(|boss| boss.defeated) {
            return;
        }
        if let Some(boss) = &mut self.gta_boss {
            boss.defeated = true;
        }
        let pos = self
            .bots
            .get(boss_index)
            .map(|bot| bot.pos)
            .unwrap_or(Vec3::ZERO);
        let loot_pos = pos + Vec3::new(0.0, 0.05, 0.9);
        if let Some(gta) = self.mode_state.gta_mut() {
            gta.cash += GtaBoss::CASH;
            gta.stash.credits += GtaBoss::STASH;
            gta.reputation += GtaBoss::REPUTATION;
        }
        self.player.money = self.mode_state.gta().map_or(0, |gta| gta.cash);
        let spec = crate::modes::RobberySpec {
            kind: RobberyPropKind::Safe,
            anchor: 0,
            anchor_id: String::from("boss_silver_fox_vault"),
            store: None,
            cash: 5_000,
            label: String::from("SILVER FOX VAULT"),
            pos: loot_pos.to_array(),
            mount_height: 0.55,
        };
        let loot_id = self.mode_state.gta_mut().and_then(|gta| {
            gta.register_specs(std::slice::from_ref(&spec))
                .into_iter()
                .next()
        });
        if let Some(id) = loot_id {
            self.gta_prop_sites.push(GtaPropSite {
                id,
                kind: spec.kind,
                anchor_id: spec.anchor_id,
                label: spec.label,
                pos: loot_pos,
                mount_height: spec.mount_height,
                cash: spec.cash,
            });
        }
        self.match_state.killfeed.push((
            format!(
                "SILVER FOX DOWN  +${} CASH  +${} STASH  +{} REP  VAULT DROPPED",
                GtaBoss::CASH,
                GtaBoss::STASH,
                GtaBoss::REPUTATION
            ),
            9.0,
        ));
        self.audio.play_2d(SoundId::HitmarkerHead, -2.0);
        self.flush_gta_profile();
        println!(
            "[gta] boss payout cohort={} cash={} stash={} rep={} vault=({:.1},{:.1},{:.1})",
            self.gta_boss.as_ref().map_or(0, |boss| boss.cohort_id),
            GtaBoss::CASH,
            GtaBoss::STASH,
            GtaBoss::REPUTATION,
            loot_pos.x,
            loot_pos.y,
            loot_pos.z
        );
    }

    /// Drops bodies and tracking for cohorts that were wiped or whose event
    /// expired, so guards do not linger after the rules forget them.
    fn despawn_expired_gta_gangs(&mut self) {
        let live: Vec<u32> = self
            .mode_state
            .gta()
            .map(|gta| gta.cohorts.iter().map(|cohort| cohort.id).collect())
            .unwrap_or_default();
        let stale: Vec<usize> = self
            .gta_gang_bots
            .iter()
            .filter(|tracked| !live.contains(&tracked.cohort_id))
            .map(|tracked| tracked.bot_index)
            .collect();
        for index in stale {
            if let Some(bot) = self.bots.get_mut(index) {
                if bot.alive {
                    bot.alive = false;
                    bot.sync_colliders(&mut self.physics);
                }
            }
        }
        self.gta_gang_bots
            .retain(|tracked| live.contains(&tracked.cohort_id));
        self.gta_spawned_cohorts
            .retain(|cohort| live.contains(cohort));
        self.gta_patrols
            .retain(|patrol| live.contains(&patrol.cohort_id));
    }

    /// Street anchors the wanted response force can spawn on.
    fn gta_response_anchors(&self) -> Vec<Vec3> {
        use crate::map_hk_cyberpunk::v022_gta_anchors as anchors;
        let mut positions: Vec<Vec3> = anchors::event_areas()
            .iter()
            .map(|e| e.anchor.pos)
            .collect();
        positions.extend(anchors::fixers().iter().map(|f| f.anchor.pos));
        positions.extend(anchors::mission_anchors().iter().map(|m| m.anchor.pos));
        // Storefront anchors are interiors; keep them as a last-resort fallback
        // so police bodies never materialise inside a shop.
        positions.extend(anchors::stores().iter().map(|s| s.anchor.pos));
        if positions.is_empty() {
            positions.push(self.player.controller.pos + Vec3::new(6.0, 0.0, 6.0));
        }
        positions
    }

    /// Reconciles the bot slots with the current wanted tier (spawn on
    /// escalation, clear on decay). Driven entirely by `HeatTier::units()`.
    fn sync_gta_response(&mut self) {
        let Some(tier) = self.mode_state.gta().map(|gta| gta.wanted.tier()) else {
            return;
        };
        let anchors = self.gta_response_anchors();
        let rooftop = crate::map_hk_cyberpunk::v022_gta_anchors::fixers()
            .get(2)
            .map(|fixer| fixer.anchor.pos);
        let directive = self.gta_response.sync(tier, anchors.len());
        for slot in directive.despawn {
            if let Some(bot) = self.bots.get_mut(slot) {
                bot.alive = false;
                bot.sync_colliders(&mut self.physics);
            }
        }
        for (slot, spawn) in directive.spawn {
            self.spawn_gta_response_unit(slot, spawn.unit, spawn.anchor, &anchors, rooftop);
        }
        // Phase 5: the patrol car / Bearcat answer the same tier; when they
        // cannot spawn the infantry response above stays as the fallback.
        self.sync_gta_police_vehicles(tier);
    }

    /// Maps a wanted-response unit onto an existing bot profile and anchor.
    fn spawn_gta_response_unit(
        &mut self,
        slot: usize,
        unit: ResponseUnit,
        anchor: usize,
        anchors: &[Vec3],
        rooftop: Option<Vec3>,
    ) {
        if slot >= self.bots.len() {
            return;
        }
        let (profile, scale, tint) = match unit {
            ResponseUnit::FootPatrol => (BotProfile::Assault, 1.0, Vec3::new(0.55, 0.70, 1.0)),
            ResponseUnit::PatrolCar => (BotProfile::Runner, 0.98, Vec3::new(0.55, 0.72, 1.0)),
            ResponseUnit::CyberSwatVan => (BotProfile::CyberSwat, 1.05, Vec3::new(0.45, 0.60, 1.0)),
            ResponseUnit::ArmoredExo => (BotProfile::Juggernaut, 1.22, Vec3::new(1.0, 0.72, 0.35)),
            ResponseUnit::RooftopSniper => (BotProfile::Sniper, 1.0, Vec3::new(0.78, 0.58, 1.0)),
            _ => (BotProfile::Assault, 1.0, Vec3::ONE),
        };
        let pos = if unit == ResponseUnit::RooftopSniper {
            rooftop.unwrap_or_else(|| anchors.get(anchor).copied().unwrap_or(Vec3::ZERO))
        } else {
            anchors.get(anchor).copied().unwrap_or(Vec3::ZERO)
        };
        let bot = &mut self.bots[slot];
        bot.respawn(&mut self.physics, pos);
        println!(
            "[gta] response slot={slot} unit={} pos=({:.1},{:.1},{:.1})",
            unit.label(),
            pos.x,
            pos.y,
            pos.z
        );
        bot.name = unit.label().to_string();
        bot.profile = profile;
        bot.weapon = profile.default_weapon();
        bot.hp = profile.max_hp();
        bot.max_hp = profile.max_hp();
        bot.armor = profile.armor();
        bot.has_helmet = profile.is_boss();
        bot.body_scale = scale;
        bot.tint = tint;
        bot.fire_cooldown = 0.9 + slot as f32 * 0.35;
        bot.sync_colliders(&mut self.physics);
    }

    /// Applies one rules event to HUD/audio/response state.
    fn apply_gta_events(&mut self, events: Vec<GtaEvent>) {
        for event in events {
            match event {
                GtaEvent::HeatEscalated { tier, stars } => {
                    self.match_state
                        .killfeed
                        .push((format!("WANTED {} STARS - {}", stars, tier.label()), 5.0));
                    // W4: a star change is a notification, not tinnitus. Use a
                    // dry hitmarker sting so nothing rings like a struck wall.
                    self.audio.play_2d(SoundId::HitmarkerBody, -10.0);
                }
                GtaEvent::HeatCleared => {
                    self.match_state
                        .killfeed
                        .push((String::from("WANTED CLEARED"), 4.5));
                    self.sync_gta_response();
                }
                GtaEvent::MissionStarted { id, .. } => {
                    self.match_state
                        .killfeed
                        .push((format!("CONTRACT: {}", id.title()), 5.0));
                    self.audio.play_2d(SoundId::HitmarkerHead, -8.0);
                }
                GtaEvent::MissionObjective { label, .. } => {
                    self.match_state
                        .killfeed
                        .push((format!("OBJECTIVE: {label}"), 4.5));
                    self.audio.play_2d(SoundId::HitmarkerHead, -6.0);
                }
                GtaEvent::MissionCompleted { id, payout } => {
                    self.match_state.killfeed.push((
                        format!(
                            "{} COMPLETE  +${}  +{} REP  +${} STASH",
                            id.title(),
                            payout.cash,
                            payout.reputation,
                            payout.stash
                        ),
                        6.0,
                    ));
                    self.audio.play_2d(SoundId::HitmarkerHead, -3.0);
                    self.flush_gta_profile();
                }
                GtaEvent::MissionFailed { id } => {
                    self.match_state
                        .killfeed
                        .push((format!("{} FAILED", id.title()), 5.0));
                }
                GtaEvent::StreetEventStarted { kind, .. } => {
                    self.match_state
                        .killfeed
                        .push((format!("{} LIVE", kind.label()), 5.0));
                }
                GtaEvent::StreetEventExpired { kind } => {
                    self.match_state
                        .killfeed
                        .push((format!("{} EXPIRED", kind.label()), 4.0));
                }
                GtaEvent::StreetEventClaimed { kind, reward } => {
                    self.match_state.killfeed.push((
                        format!(
                            "{} +${} +{} REP",
                            kind.label(),
                            reward.cash,
                            reward.reputation
                        ),
                        5.0,
                    ));
                    self.audio.play_2d(SoundId::HitmarkerHead, -5.0);
                }
                GtaEvent::CohortWiped { faction, .. } => {
                    self.match_state
                        .killfeed
                        .push((format!("{} WIPED", faction.label()), 4.0));
                }
                GtaEvent::TransportAmbushed { stars, escorts } => {
                    self.match_state.status_banner =
                        format!("TRANSPORT AMBUSH - ESCORTS {escorts} - WANTED +{stars}");
                    self.match_state.killfeed.push((
                        format!("ARMORED TRANSPORT AMBUSHED - {escorts} ESCORTS - WANTED +{stars}"),
                        7.0,
                    ));
                    self.audio.play_2d(SoundId::Tinnitus, -6.0);
                    self.sync_gta_response();
                }
                GtaEvent::TransportDoorsOpened { loot } => {
                    self.match_state.status_banner =
                        format!("REAR DOORS TORN OPEN - {loot} CARGO PIECES ON THE ROAD");
                    self.match_state.killfeed.push((
                        format!("TRANSPORT DOORS OPEN - {loot} CARGO DROPS - WANTED +1"),
                        6.0,
                    ));
                    self.audio.play_2d(SoundId::HitmarkerHead, -4.0);
                    let events = self
                        .mode_state
                        .gta_mut()
                        .map(|gta| gta.on_robbery_alarm())
                        .unwrap_or_default();
                    self.apply_gta_events(events);
                }
                GtaEvent::TransportLootSecured { kind, cash } => {
                    self.match_state.killfeed.push((
                        if cash > 0 {
                            format!("{} SECURED +${cash}", kind.label())
                        } else {
                            format!("{} SECURED TO STASH", kind.label())
                        },
                        4.5,
                    ));
                    self.audio.play_2d(SoundId::HitmarkerHead, -6.0);
                }
                GtaEvent::TransportHaulSecured { cash, intel } => {
                    self.match_state.status_banner =
                        format!("HAUL SECURED - ${cash} CASH + {intel} INTEL CRATES");
                    self.match_state.killfeed.push((
                        format!("ARMORED HAUL SECURED - ${cash} + {intel} INTEL"),
                        8.0,
                    ));
                    self.audio.play_2d(SoundId::HitmarkerHead, -2.0);
                }
                GtaEvent::TransportEscaped => {
                    self.match_state.status_banner =
                        String::from("TRANSPORT LOST - WANTED HEAT CLEARED");
                    self.match_state
                        .killfeed
                        .push((String::from("ARMORED TRANSPORT ESCAPED"), 5.0));
                }
            }
        }
    }

    /// One GTA fixed step: advance the rules once with the player's escape zone
    /// (never through `ModeState::tick`, which would double-tick), keep the
    /// wanted response in sync, resolve interaction prompts and autosave.
    fn step_gta_rules(&mut self, dt: f32) {
        if self.mode_state.gta().is_none() {
            return;
        }
        let pending = std::mem::take(&mut self.pending_gta_events);
        if !pending.is_empty() {
            self.apply_gta_events(pending);
        }
        let pos = self.player.controller.pos;
        let zone = escape_zone_at([pos.x, pos.y, pos.z]);
        let events = self
            .mode_state
            .gta_mut()
            .map(|gta| gta.tick(dt, zone))
            .unwrap_or_default();
        self.apply_gta_events(events);
        // Phase 4b: drive the armoured van along its lane route with pure
        // pursuit, arming the ambush on proximity and spawning escorts.
        let obstacle = self.gta_transport_obstacle();
        let move_dir = self.player_move_dir.to_array();
        let transport_events = self
            .mode_state
            .gta_mut()
            .map(|gta| gta.tick_transport(dt, [pos.x, pos.y, pos.z], move_dir, obstacle))
            .unwrap_or_default();
        self.apply_gta_events(transport_events);
        self.sync_gta_transport_escorts();
        // Phase 5: drive the responding police unit, park it, deploy the crew and
        // leave the hull as cover.
        self.tick_gta_police(dt);
        // W1: low-heat approach -> challenge -> arrest, stepped on the crew the
        // vehicle phase just deployed.
        self.step_police_encounter(dt);
        // Phase 4a: spawn bodied bots for cohorts the rules just registered and
        // drop bodies whose cohort was wiped or whose event expired.
        self.perf.stage_begin(Stage::Bots);
        let bots_before = self.bots.iter().filter(|bot| bot.alive).count();
        self.sync_gta_gang_spawns();
        self.despawn_expired_gta_gangs();
        // Heat decay despawns bodies without an explicit event, so reconcile
        // every step; `sync` is a no-op while the tier is unchanged.
        self.sync_gta_response();
        let bots_after = self.bots.iter().filter(|bot| bot.alive).count();
        self.perf.stage_end();
        if bots_after >= bots_before {
            self.perf
                .add(Counter::BotsSpawned, (bots_after - bots_before) as u64);
        } else {
            self.perf
                .add(Counter::BotsRemoved, (bots_before - bots_after) as u64);
        }
        self.perf.set_gauge(Gauge::BotsAlive, bots_after as u32);
        self.update_gta_prompt();
        self.step_gta_prop_hold(dt);
        if self.player.hp <= 0.0 {
            self.on_gta_player_death();
        }
        self.gta_save_accum += dt;
        if self.gta_save_accum >= 5.0 {
            self.gta_save_accum = 0.0;
            self.flush_gta_profile();
        }
    }

    /// v0.2.14: U toggles the GTA gunship drone. Entering while driving is
    /// refused (the chase camera owns the frame); everything else just flips
    /// the camera owner and leaves the body standing.
    fn toggle_gunship(&mut self) {
        if self.vehicles.driven.is_some() && !self.gunship.active() {
            self.match_state.status_banner = String::from("GUNSHIP UNAVAILABLE WHILE DRIVING");
            return;
        }
        let pos = self.player.controller.pos;
        let yaw = self.player.yaw;
        self.gunship.toggle(pos, yaw);
        if self.gunship.active() {
            self.match_state.status_banner =
                String::from("GUNSHIP DRONE - [A] 7.62  [S] 20MM  [D] 40MM  [H] 105MM  [U] EXIT");
            self.audio.play_2d(SoundId::SmokeHiss, -12.0);
        } else {
            self.match_state.status_banner = String::from("GUNSHIP DRONE RECALLED - NORMAL CAMERA");
        }
    }

    /// Selects with a key press and fires the selected gun while held. The
    /// rounds use the same ballistics step as every other projectile, so the
    /// live demolition, vehicle and bot damage paths all see them.
    fn step_gunship_weapons(
        gunship: &mut GunshipState,
        input: &InputState,
        ballistics: &mut BallisticsSystem,
        audio: &mut AudioSystem,
        bots: &mut [Bot],
        player: &mut LocalPlayer,
        police_shot: &mut bool,
        gta_mode: bool,
    ) {
        if !gunship.engaged() || !gta_mode {
            return;
        }
        const KEYS: [(KeyCode, GunshipWeapon); 4] = [
            (KeyCode::KeyA, GunshipWeapon::Rifle762),
            (KeyCode::KeyS, GunshipWeapon::Cannon20),
            (KeyCode::KeyD, GunshipWeapon::Bofors40),
            (KeyCode::KeyH, GunshipWeapon::Howitzer105),
        ];
        for (key, weapon) in KEYS {
            if input.was_key_pressed(key) || input.is_key_down(key) {
                gunship.select(weapon);
            }
        }
        let selected = gunship.selected();
        let held = KEYS.iter().any(|(key, weapon)| {
            *weapon == selected && (input.was_key_pressed(*key) || input.is_key_down(*key))
        });
        if !held || !gunship.can_fire() {
            return;
        }
        let Some(aim) = gunship.begin_fire() else {
            return;
        };
        let camera = gunship.camera();
        let dir = (aim - camera).normalize_or_zero();
        if dir.length_squared() < 0.1 {
            return;
        }
        let origin = camera + dir * 1.2;
        let tracer = camera + dir * 2.4;
        if selected == GunshipWeapon::Rifle762 {
            ballistics.spawn_bullet_mods_from_muzzle(
                origin,
                tracer,
                dir,
                WeaponKind::Ak47,
                WeaponMods::default(),
                true,
            );
            audio.play_3d(SoundId::RifleShot, camera, -5.0);
        } else {
            let (blast_radius, blast_damage) = selected.blast().unwrap_or((0.0, 0.0));
            ballistics.spawn_gunship_round(
                origin,
                tracer,
                dir,
                GunshipRound {
                    damage: blast_damage.max(selected.struct_damage()),
                    struct_damage: selected.struct_damage(),
                    carve_radius: selected.carve_radius(),
                    pen_energy: selected.pen_energy(),
                    muzzle_speed: selected.muzzle_speed(),
                    blast_radius,
                    blast_damage,
                    blast_struct_damage: selected.blast_struct_damage(),
                    smoke_secs: selected.smoke_secs(),
                    tracer_scale: selected.tracer_scale(),
                    weapon_name: selected.label(),
                },
                true,
            );
            audio.play_3d(
                if selected == GunshipWeapon::Cannon20 {
                    SoundId::SniperShot
                } else {
                    SoundId::Explosion
                },
                camera,
                -3.0,
            );
        }
        for bot in bots {
            bot.hear_noise(camera, 90.0);
        }
        player.screen_shake = (player.screen_shake + 0.18).min(0.6);
        *police_shot = true;
    }

    /// Resolves the `[E]` prompt: nearby robbery/bribe prop > fixer > active
    /// objective > street event.
    fn update_gta_prompt(&mut self) {
        let pos = self.player.controller.pos;
        // Phase 4b: spilled transport cargo owns `[E]` when the player is at the
        // rear doors, and the shut doors advertise the shot-to-open route.
        if let Some(gta) = self.mode_state.gta() {
            if let Some(transport) = gta.transport() {
                if matches!(
                    transport.phase,
                    TransportPhase::DoorsOpen
                        | TransportPhase::Escaped
                        | TransportPhase::HaulSecured
                ) {
                    let nearest = transport
                        .loot
                        .iter()
                        .filter(|loot| !loot.taken)
                        .map(|loot| (loot, pos.distance(Vec3::from(loot.pos))))
                        .filter(|(_, dist)| *dist <= crate::modes::GTA_TRANSPORT_LOOT_RADIUS)
                        .min_by(|a, b| a.1.total_cmp(&b.1));
                    if let Some((loot, _)) = nearest {
                        self.gta_prompt = Some(match loot.kind {
                            TransportLootKind::CashBundle => format!(
                                "[E] LOOT CASH BUNDLE +${}",
                                crate::modes::GTA_TRANSPORT_BUNDLE_CASH
                            ),
                            TransportLootKind::IntelCrate => {
                                String::from("[E] SECURE INTEL CRATE -> STASH")
                            }
                        });
                        return;
                    }
                } else if transport.phase == TransportPhase::Ambushed {
                    let rear = Vec3::from(transport.pos)
                        - Vec3::new(transport.yaw.sin(), 0.0, transport.yaw.cos()) * 3.0;
                    if pos.distance(rear) <= 4.0 {
                        self.gta_prompt = Some(format!(
                            "SHOOT REAR DOORS - ARMOR {:.0}%",
                            transport.doors_fraction() * 100.0
                        ));
                        return;
                    }
                }
            }
        }
        // Phase 3b props take priority when in reach, so a register inside a
        // fixer's radius still shows "HOLD TO CRACK" instead of "TALK TO".
        let prompt = self
            .nearest_gta_site(pos)
            .map(|site| self.gta_site_prompt(&site));
        if prompt.is_some() {
            self.gta_prompt = prompt;
            return;
        }
        let mut prompt = crate::map_hk_cyberpunk::v022_gta_anchors::fixers()
            .iter()
            .enumerate()
            .find(|(index, _)| w4_ledger::fixer_reached(*index, pos))
            .map(|(_, fixer)| format!("[E] TALK TO {}", fixer.anchor.name.to_ascii_uppercase()));
        if prompt.is_none() {
            if let Some(gta) = self.mode_state.gta() {
                if let Some(mission) = gta.active_mission() {
                    if w4_ledger::objective_reached(mission.id, mission.objective, pos) {
                        prompt = Some(format!("[E] {}", mission.objective_label()));
                    }
                }
                if prompt.is_none() {
                    for event in gta.active_events() {
                        if let Some(area) = gta_event_area(event.anchor) {
                            if pos.distance(area.anchor.pos) <= area.anchor.radius.max(4.0) {
                                let guards = gta.event_guards_alive(event.anchor);
                                prompt = Some(if guards > 0 {
                                    format!(
                                        "{} - ELIMINATE GUARDS ({} LEFT)",
                                        event.kind.label(),
                                        guards
                                    )
                                } else {
                                    format!("[E] CLAIM {}", event.kind.label())
                                });
                                break;
                            }
                        }
                    }
                }
            }
        }
        self.gta_prompt = prompt;
    }

    /// Nearest Phase 3b prop the player can act on with `[E]` or a shot.
    fn nearest_gta_site(&self, pos: Vec3) -> Option<GtaPropSite> {
        let gta = self.mode_state.gta()?;
        self.gta_prop_sites
            .iter()
            .filter(|site| pos.distance(site.pos) <= site.interact_radius())
            .filter(|site| match site.kind {
                RobberyPropKind::Register | RobberyPropKind::Safe => {
                    gta.prop(site.id).is_some_and(|prop| prop.can_rob())
                }
                RobberyPropKind::BribeTerminal => true,
                _ => gta.prop(site.id).is_some_and(|prop| !prop.disabled),
            })
            .min_by(|a, b| a.pos.distance(pos).total_cmp(&b.pos.distance(pos)))
            .cloned()
    }

    fn gta_site_prompt(&self, site: &GtaPropSite) -> String {
        let Some(gta) = self.mode_state.gta() else {
            return site.label.clone();
        };
        match site.kind {
            RobberyPropKind::Register => {
                format!("[E] HOLD TO CRACK {}  ${}", site.label, site.cash)
            }
            RobberyPropKind::Safe => {
                format!("[E] HOLD TO CRACK {}  ${}", site.label, site.cash)
            }
            RobberyPropKind::BribeTerminal => {
                let cooldown = gta.bribe_cooldown(site.id);
                if cooldown > 0.0 {
                    format!("BRIBE TERMINAL COOLING {:.0}s", cooldown)
                } else {
                    format!(
                        "[E] HOLD TO BRIBE ${}  (CASH ${})",
                        gta.bribe_cost(),
                        gta.cash
                    )
                }
            }
            RobberyPropKind::Camera | RobberyPropKind::SecurityBox | RobberyPropKind::Breaker => {
                let state = gta
                    .prop(site.id)
                    .is_some_and(|prop| prop.disabled)
                    .then_some("DISABLED")
                    .unwrap_or("SHOOT TO DISABLE");
                format!("{}  [{}]", site.label, state)
            }
        }
    }

    /// Hold `E` progress for registers (4 s), safes (8 s) and bribe terminals
    /// (1.5 s). Releasing cancels; the host applies the result locally.
    fn step_gta_prop_hold(&mut self, dt: f32) {
        let pos = self.player.controller.pos;
        let holding = self.input.is_key_down(KeyCode::KeyE) || self.gta_hold_demo;
        if !holding {
            self.gta_hold = None;
            return;
        }
        let Some(site) = self.nearest_gta_site(pos) else {
            self.gta_hold = None;
            return;
        };
        let Some(required) = crate::modes::hold_required_secs(site.kind) else {
            self.gta_hold = None;
            return;
        };
        let mut hold = match self.gta_hold.take() {
            Some(hold) if hold.prop_id == site.id => hold,
            _ => HoldTimer {
                prop_id: site.id,
                elapsed: 0.0,
                required,
            },
        };
        if self.gta_hold_demo && hold.elapsed <= 0.0 {
            // QA hook: start at 70% so the HUD bar is visible in a screenshot.
            hold.elapsed = required * 0.7;
        }
        let complete = hold.advance(dt);
        if self.gta_hold_demo {
            hold.elapsed = hold.elapsed.min(required * 0.7);
        }
        if complete {
            self.complete_gta_hold(&site);
        } else {
            self.gta_hold = Some(hold);
        }
    }

    fn complete_gta_hold(&mut self, site: &GtaPropSite) {
        self.gta_hold = None;
        if matches!(site.kind, RobberyPropKind::Register | RobberyPropKind::Safe) {
            let outcome = self
                .mode_state
                .gta_mut()
                .and_then(|gta| gta.crack_prop(site.id));
            let Some(outcome) = outcome else {
                return;
            };
            self.player.money = self.mode_state.gta().map_or(0, |gta| gta.cash);
            self.match_state
                .killfeed
                .push((format!("{} CRACKED +${}", site.label, outcome.cash), 5.0));
            if outcome.alarm == Some(AlarmKind::Silent) {
                self.match_state
                    .killfeed
                    .push((String::from("SILENT ALARM - GUARDS ALERTED"), 6.0));
                self.match_state.status_banner =
                    String::from("SILENT ALARM - CCTV LINK STILL LIVE");
                self.alert_gta_guards(site.pos, 24.0);
                self.audio.play_2d(SoundId::Tinnitus, -12.0);
            } else {
                self.match_state.status_banner = format!("QUIET JOB - {} CRACKED", site.label);
            }
            self.flush_gta_profile();
            return;
        }
        if site.kind == RobberyPropKind::BribeTerminal {
            let result = self
                .mode_state
                .gta_mut()
                .map(|gta| gta.use_bribe_terminal(site.id))
                .unwrap_or(Err(crate::modes::BribeError::UnknownProp));
            match result {
                Ok(receipt) => {
                    self.player.money = self.mode_state.gta().map_or(0, |gta| gta.cash);
                    self.match_state.killfeed.push((
                        format!(
                            "BRIBE PAID ${} - {} STARS CLEARED",
                            receipt.cost, receipt.stars_cleared
                        ),
                        7.0,
                    ));
                    self.match_state.status_banner =
                        String::from("BRIBE PAID - WANTED HEAT CLEARED");
                    self.sync_gta_response();
                    self.flush_gta_profile();
                }
                Err(err) => {
                    let cash = self.mode_state.gta().map_or(0, |gta| gta.cash);
                    self.match_state
                        .killfeed
                        .push((format!("BRIBE FAILED - {err} (CASH ${cash})"), 7.0));
                    self.match_state.status_banner = format!("BRIBE FAILED - {err} (CASH ${cash})");
                }
            }
        }
    }

    /// `[E]` on spilled transport cargo: wallet for cash, stash for intel, and a
    /// haul-secured banner when nothing is left on the road.
    fn collect_gta_transport_loot(&mut self) -> bool {
        let pos = self.player.controller.pos;
        let pickup = self
            .mode_state
            .gta_mut()
            .and_then(|gta| gta.pickup_transport_loot([pos.x, pos.y, pos.z]));
        let Some(pickup) = pickup else {
            return false;
        };
        self.player.money = self.mode_state.gta().map_or(0, |gta| gta.cash);
        let mut events = vec![GtaEvent::TransportLootSecured {
            kind: pickup.kind,
            cash: pickup.cash,
        }];
        if pickup.haul_secured {
            events.push(GtaEvent::TransportHaulSecured {
                cash: pickup.secured_cash,
                intel: pickup.secured_intel,
            });
        }
        self.apply_gta_events(events);
        self.flush_gta_profile();
        true
    }

    /// `[E]` on a fixer opens (and accepts) their contract, at an objective
    /// anchor advances it, inside an event area claims the event, and at the
    /// spilled transport cargo secures one piece.
    fn gta_interact(&mut self) {
        let pos = self.player.controller.pos;
        if self.collect_gta_transport_loot() {
            return;
        }
        // A robbery/bribe prop in reach owns `[E]`; holding is handled by the
        // fixed step, so do not also open a fixer journal or advance a mission.
        if self.nearest_gta_site(pos).is_some() {
            return;
        }
        if let Some((index, fixer)) = crate::map_hk_cyberpunk::v022_gta_anchors::fixers()
            .iter()
            .enumerate()
            .find(|(index, _)| w4_ledger::fixer_reached(*index, pos))
        {
            self.gta_journal_index = index;
            self.gta_journal_open = true;
            self.match_state.status_banner = format!(
                "FIXER {} - [ENTER] ACCEPT  [J] JOURNAL",
                fixer.anchor.name.to_ascii_uppercase()
            );
            if let Some(mission) = fixer_id_for_index(index) {
                self.gta_accept_mission(mission);
            }
            return;
        }
        let mission = self.mode_state.gta().and_then(|gta| {
            gta.active_mission()
                .map(|mission| (mission.id, mission.objective))
        });
        if let Some((id, objective)) = mission {
            if w4_ledger::objective_reached(id, objective, pos) {
                let events = self
                    .mode_state
                    .gta_mut()
                    .map(|gta| gta.advance_mission(1.0))
                    .unwrap_or_default();
                self.apply_gta_events(events);
                return;
            }
        }
        if let Some(anchor) = self.mode_state.gta().and_then(|gta| {
            gta.active_events()
                .find(|event| {
                    gta_event_area(event.anchor).is_some_and(|area| {
                        pos.distance(area.anchor.pos) <= area.anchor.radius.max(4.0)
                    })
                })
                .map(|event| event.anchor)
        }) {
            let guard_count = self
                .mode_state
                .gta()
                .map(|gta| gta.event_guards_alive(anchor))
                .unwrap_or(0);
            if guard_count > 0 {
                self.match_state.status_banner =
                    format!("LOOT LOCKED - ELIMINATE {guard_count} GANG GUARDS");
                return;
            }
            let claimed = self.mode_state.gta_mut().and_then(|gta| {
                let kind = gta
                    .active_events()
                    .find(|event| event.anchor == anchor)
                    .map(|event| event.kind);
                gta.claim_event(anchor).map(|reward| (kind, reward))
            });
            if let Some((Some(kind), reward)) = claimed {
                self.apply_gta_events(vec![GtaEvent::StreetEventClaimed { kind, reward }]);
                self.flush_gta_profile();
            }
        }
    }

    /// Accepts a contract from the journal/fixer prompt.
    fn gta_accept_mission(&mut self, id: MissionId) {
        let events = self
            .mode_state
            .gta_mut()
            .map(|gta| gta.accept_mission(id))
            .unwrap_or_default();
        if events.is_empty() {
            self.match_state.status_banner =
                String::from("FINISH OR ABANDON THE ACTIVE CONTRACT FIRST [X]");
            return;
        }
        self.apply_gta_events(events);
    }

    /// `[X]` abandons the active contract (no payout).
    fn gta_abandon_mission(&mut self) {
        let events = self
            .mode_state
            .gta_mut()
            .map(|gta| gta.fail_mission())
            .unwrap_or_default();
        if events.is_empty() {
            self.match_state.status_banner = String::from("NO ACTIVE CONTRACT TO ABANDON");
            return;
        }
        self.match_state.status_banner = String::from("CONTRACT ABANDONED");
        self.apply_gta_events(events);
    }

    /// Wasted: the contract fails, the player wakes at the Central safehouse and
    /// wanted heat carries over.
    fn on_gta_player_death(&mut self) {
        if self.match_state.phase == RoundPhase::RoundEnd {
            return;
        }
        let spawn = self
            .map
            .as_ref()
            .map(|map| self.gta_spawn_point(&map.spawn_ct))
            .unwrap_or(Vec3::new(-0.8, 0.25, -42.0));
        crate::modes::respawn_gta(&mut self.player, spawn);
        self.player.deaths = self.player.deaths.saturating_add(1);
        let events = self
            .mode_state
            .gta_mut()
            .map(|gta| gta.fail_mission())
            .unwrap_or_default();
        self.apply_gta_events(events);
        self.match_state.killfeed.push((
            String::from("WASTED - FIXER CONTRACT LOST, HEAT CARRIES OVER"),
            6.0,
        ));
        self.match_state.phase = RoundPhase::Live;
        self.sync_gta_response();
    }

    /// Flushes wallet, reputation and stash through the GTA store.
    fn flush_gta_profile(&mut self) {
        let started = Instant::now();
        let Some(gta) = self.mode_state.gta() else {
            return;
        };
        let mut profile = gta.profile();
        // The live outfit is the truth: wallet flushes must never wipe the
        // appearance the player picked in the menu / lobby.
        profile.appearance = Some(self.player_appearance.sanitized());
        if let Err(err) = self.gta_stash.save_profile(&profile) {
            eprintln!("[gta] profile save failed: {err}");
        }
        // W0: the synchronous JSON write is attributed to this event-driven path.
        self.perf.record_stage(Stage::Persist, started.elapsed());
    }

    /// Single-player HUNT entry: one life, three sequential high-value targets,
    /// eight-minute contract clock.
    fn start_hunt_run(&mut self) {
        let Some(map) = self.map.as_ref() else { return };
        let spawn = map.spawn_ct;
        let waypoints = map.bot_waypoints.clone();
        self.mode_state = crate::modes::ModeState::Hunt(HuntState::new());
        self.player.respawn(spawn);
        self.player.money = HUNT_STARTING_BOUNTY;
        self.player.slots = [
            None,
            Some(WeaponInstance::new(WeaponKind::Deagle)),
            Some(WeaponInstance::new(WeaponKind::RocketLauncher)),
            None,
        ];
        self.player.active_slot = 1;
        self.player.scoped = false;
        self.player.kills = 0;
        self.player.deaths = 0;
        self.match_state.buy_menu_open = false;
        for bot in &mut self.bots {
            bot.alive = false;
            bot.sync_colliders(&mut self.physics);
        }
        self.match_state.phase = RoundPhase::Live;
        self.match_state.timer = crate::modes::HUNT_DURATION_SECS;
        self.match_state.killfeed.clear();
        self.match_state.status_banner = String::from("HUNT: ELIMINATE THE RUNNER");
        self.spawn_hunt_target(0, HuntTargetKind::ORDER[0], &waypoints);
    }

    fn restart_hunt(&mut self) {
        if self.mode() == GameMode::Hunt {
            self.ballistics.bullets.clear();
            self.explosives.planted_c4 = None;
            self.start_hunt_run();
        }
    }

    /// v0.2.1 local raid: 25-minute clock, 1-4 operator squad, loot containers,
    /// rotating extraction with signal smoke and keep-or-lose gear.
    fn start_raid(&mut self) {
        let Some(map) = self.map.as_ref() else { return };
        let spawn = map.spawn_ct;
        // On the HK map the level owns the loot/extraction placement; imported
        // maps fall back to generic waypoints.
        let lo = crate::map_hk_cyberpunk::PLAYABLE_BOUNDS_MIN;
        let hi = crate::map_hk_cyberpunk::PLAYABLE_BOUNDS_MAX;
        let in_bounds = |p: Vec3| {
            p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y && p.z >= lo.z && p.z <= hi.z
        };
        let (anchors, extract_positions) = if in_bounds(spawn) {
            let ex = crate::map_hk_cyberpunk::extraction_anchors();
            (
                crate::map_hk_cyberpunk::high_value_loot_anchors()
                    .iter()
                    .map(|a| a.pos)
                    .collect::<Vec<_>>(),
                [ex[0].pos, ex[1].pos, ex[2].pos],
            )
        } else {
            let mut a = map.bot_waypoints.clone();
            a.push(map.bomb_sites[0]);
            a.push(map.bomb_sites[1]);
            a.push(map.spawn_t);
            (a, [map.spawn_t, map.bomb_sites[0], map.bomb_sites[1]])
        };

        self.raid_container_anchors = anchors.clone();
        self.raid_extract_positions = extract_positions;
        let mut raid = RaidState::new(self.raid_squad_size, self.raid_seed, anchors.len());
        raid.place_squad(spawn);
        if self.raid_debug_open {
            raid.extraction.time_left = crate::modes::RAID_EXTRACT_OPEN_SECS - 10.0;
        }

        self.player.respawn(spawn);
        self.player.money = 0;
        self.player.slots = [
            Some(WeaponInstance::new(WeaponKind::Ak47)),
            Some(WeaponInstance::new(WeaponKind::Deagle)),
            Some(WeaponInstance::new(WeaponKind::RocketLauncher)),
            Some(WeaponInstance::new(WeaponKind::HeGrenade)),
        ];
        self.player.active_slot = 0;
        self.player.scoped = false;
        self.player.kills = 0;
        self.player.deaths = 0;
        raid.gear_value = self
            .player
            .slots
            .iter()
            .flatten()
            .map(|w| w.kind.spec().cost)
            .sum::<i32>()
            + 1650;
        self.match_state.buy_menu_open = false;
        self.match_state.phase = RoundPhase::Live;
        self.match_state.killfeed.clear();
        self.match_state.timer = raid.time_left;
        self.match_state.status_banner = String::from("RAID LIVE - LOOT AND REACH EXTRACTION");
        self.raid = Some(raid);
        self.raid_settled = false;
        self.raid_smoke_accum = 0.0;
        self.raid_stash_credits = self.raid_stash.load().credits;
        self.ballistics.bullets.clear();
        self.explosives.planted_c4 = None;
        self.spawn_raid_bots();
    }

    /// Places the four raid hostiles: two grunts plus a Cyber-SWAT and a Triad
    /// Enforcer boss squad, each with a distinct tactical role.
    fn spawn_raid_bots(&mut self) {
        let Some(map) = self.map.as_ref() else { return };
        let player_pos = self.player.controller.pos;
        let mut spots: Vec<Vec3> = map.bot_waypoints.clone();
        spots.sort_by(|a, b| {
            b.distance_squared(player_pos)
                .total_cmp(&a.distance_squared(player_pos))
        });
        let squad = [
            (
                "CYBER GRUNT",
                BotProfile::Assault,
                Team::T,
                SquadRole::Leader,
                Vec3::new(0.85, 0.95, 1.1),
                1.0,
            ),
            (
                "TRIAD RUNNER",
                BotProfile::Runner,
                Team::T,
                SquadRole::Flanker,
                Vec3::new(0.55, 1.0, 0.65),
                0.93,
            ),
            (
                "CYBER-SWAT",
                BotProfile::CyberSwat,
                Team::T,
                SquadRole::Leader,
                Vec3::new(0.35, 0.75, 1.35),
                1.1,
            ),
            (
                "TRIAD ENFORCER",
                BotProfile::TriadEnforcer,
                Team::T,
                SquadRole::Suppressor,
                Vec3::new(1.25, 0.55, 0.35),
                1.15,
            ),
        ];
        for (i, (name, profile, team, role, tint, scale)) in squad.iter().enumerate() {
            let pos = spots
                .get(i % spots.len().max(1))
                .copied()
                .unwrap_or(player_pos + Vec3::new(12.0, 0.0, 12.0));
            if let Some(bot) = self.bots.get_mut(i) {
                bot.respawn(&mut self.physics, pos);
                bot.name = (*name).to_string();
                bot.team = *team;
                bot.profile = *profile;
                bot.weapon = profile.default_weapon();
                bot.role = *role;
                bot.hp = profile.max_hp();
                bot.max_hp = profile.max_hp();
                bot.armor = profile.armor();
                bot.has_helmet = true;
                bot.body_scale = *scale;
                bot.tint = *tint;
                bot.fire_cooldown = 1.2 + i as f32 * 0.35;
                bot.alert = crate::bots::AlertState::Patrol;
                bot.sync_colliders(&mut self.physics);
            }
        }
    }

    fn restart_raid(&mut self) {
        let seed = self.raid_seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        self.raid_seed = seed;
        self.start_raid();
    }

    /// [E] searches the closest unsearched raid container within 3 m.
    fn search_raid_container(&mut self) {
        let pos = self.player.controller.pos;
        let Some(raid) = self.raid.as_mut() else {
            return;
        };
        let Some(id) = raid.nearest_unsearched(pos, &self.raid_container_anchors) else {
            return;
        };
        let found = raid.search_container(id);
        if found.is_empty() {
            return;
        }
        let names: Vec<&str> = found.iter().map(|i| i.label()).collect();
        for item in &found {
            if let Some(mod_kind) = item.mod_kind() {
                if let Some(w) = self.player.slots[0].as_mut() {
                    w.install_mod(mod_kind);
                }
            }
        }
        self.match_state
            .killfeed
            .push((format!("LOOT: {}", names.join(", ")), 4.0));
        self.match_state.status_banner = format!("SEARCHED - {} ITEMS", found.len());
        self.audio.play_2d(SoundId::CasingBounce, -8.0);
    }

    fn spawn_hunt_target(&mut self, index: usize, kind: HuntTargetKind, waypoints: &[Vec3]) {
        let player_pos = self.player.controller.pos;
        let pos = waypoints
            .iter()
            .copied()
            .max_by(|a, b| {
                a.distance_squared(player_pos)
                    .total_cmp(&b.distance_squared(player_pos))
            })
            .unwrap_or(player_pos + Vec3::new(14.0, 0.0, 14.0));
        let spec = kind.spec();
        let (profile, scale, tint) = match kind {
            HuntTargetKind::Runner => (BotProfile::Runner, 0.92, Vec3::new(0.55, 1.0, 0.65)),
            HuntTargetKind::Juggernaut => {
                (BotProfile::Juggernaut, 1.18, Vec3::new(1.0, 0.62, 0.35))
            }
            HuntTargetKind::Sniper => (BotProfile::Sniper, 1.0, Vec3::new(0.78, 0.58, 1.0)),
        };
        if let Some(bot) = self.bots.get_mut(index) {
            bot.respawn(&mut self.physics, pos);
            bot.name = kind.display_name().to_string();
            bot.profile = profile;
            bot.weapon = spec.weapon;
            bot.hp = spec.hp;
            bot.max_hp = spec.hp;
            bot.armor = spec.armor;
            bot.has_helmet = spec.helmet;
            bot.body_scale = scale;
            bot.tint = tint;
            bot.fire_cooldown = 0.9;
            bot.aim_blend = 0.0;
            if !waypoints.is_empty() {
                bot.waypoint_idx = (index * 3) % waypoints.len();
            }
            bot.sync_colliders(&mut self.physics);
        }
    }

    fn apply_hunt_event(&mut self, event: HuntEvent) {
        match event {
            HuntEvent::TargetSpawned { stage, kind } => {
                let waypoints = self
                    .map
                    .as_ref()
                    .map(|m| m.bot_waypoints.clone())
                    .unwrap_or_default();
                self.spawn_hunt_target(stage, kind, &waypoints);
                self.match_state.killfeed.push((
                    format!("TARGET {}: {}", stage + 1, kind.display_name()),
                    4.0,
                ));
                self.match_state.status_banner =
                    format!("TARGET {}/3: {}", stage + 1, kind.display_name());
            }
            HuntEvent::TargetKilled {
                kind,
                bounty,
                heal,
                next,
                ..
            } => {
                self.player.money = (self.player.money + bounty).min(16000);
                self.player.heal(heal);
                self.match_state
                    .killfeed
                    .push((format!("{} DOWN  +${bounty}", kind.display_name()), 5.0));
                if next.is_some() {
                    self.match_state.status_banner = format!(
                        "{} DOWN - NEXT TARGET IN {:.0}s",
                        kind.display_name(),
                        HUNT_STAGE_BREAK_SECS
                    );
                } else {
                    self.match_state.phase = RoundPhase::RoundEnd;
                    self.match_state.status_banner =
                        String::from("HUNT COMPLETE - ALL TARGETS ELIMINATED [F5] RETRY");
                }
            }
            HuntEvent::Defeat { reason } => {
                self.match_state.phase = RoundPhase::RoundEnd;
                if reason == crate::modes::HuntDefeatReason::PlayerDied {
                    self.player.deaths = self.player.deaths.saturating_add(1);
                }
                self.match_state.status_banner = match reason {
                    crate::modes::HuntDefeatReason::PlayerDied => {
                        String::from("HUNT FAILED - YOU DIED [F5] RETRY")
                    }
                    crate::modes::HuntDefeatReason::TimeExpired => {
                        String::from("HUNT FAILED - CONTRACT CLOCK EXPIRED [F5] RETRY")
                    }
                };
            }
        }
    }

    /// Advances HUNT kill attribution, one-life rules, intermissions, and the clock.
    fn step_hunt_rules(&mut self, dt: f32, bots_alive_before: &[bool]) {
        let mut target_killed = false;
        if let Some(hunt) = self.mode_state.hunt() {
            if hunt.phase == HuntPhase::Hunting {
                let idx = hunt.stage;
                let was_alive = bots_alive_before.get(idx).copied().unwrap_or(false);
                let now_alive = self.bots.get(idx).is_some_and(|b| b.alive);
                target_killed = was_alive && !now_alive;
            }
        }
        if target_killed {
            if let Some(event) = self
                .mode_state
                .hunt_mut()
                .and_then(|h| h.on_target_killed())
            {
                self.apply_hunt_event(event);
            }
        }
        if self.player.hp <= 0.0 {
            if let Some(event) = self
                .mode_state
                .hunt_mut()
                .and_then(|h| h.on_player_killed())
            {
                self.apply_hunt_event(event);
            }
        }
        let mode_events = self.mode_state.tick(dt);
        for event in mode_events {
            if let crate::modes::ModeEvent::Hunt(event) = event {
                self.apply_hunt_event(event);
            }
        }
        if let Some(hunt) = self.mode_state.hunt_mut() {
            if hunt.phase == HuntPhase::Hunting {
                if let Some(bot) = self.bots.get(hunt.stage) {
                    hunt.record_target_hp(bot.hp);
                }
            }
            self.match_state.timer = hunt.time_left;
            if hunt.phase.is_terminal() {
                self.match_state.phase = RoundPhase::RoundEnd;
            }
        }
    }

    fn connect_to_lobby(&mut self) {
        let name = self.lobby_username.trim().to_string();
        if self.lobby_code.trim().is_empty() {
            let mut rng = rand::rng();
            self.lobby_code = format!("{:04}", rng.random_range(1000..=9999u32));
        }
        let code = self.lobby_code.trim().to_string();
        if name.is_empty() {
            self.lobby_status = "ERROR: USERNAME IS REQUIRED".into();
            return;
        }
        if code.len() != 4 || !code.chars().all(|c| c.is_ascii_digit()) {
            self.lobby_status = "ERROR: LOBBY ID MUST BE 4 DIGITS".into();
            return;
        }
        let Some(ch) = self.selected_char else {
            self.lobby_status = "ERROR: CHOOSE A CHARACTER [1]-[7]".into();
            return;
        };
        if let Some(mut old) = self.net.take() {
            old.disconnect();
        }
        self.net_mode = None;
        self.net_mode_state = None;
        let ids: Vec<u32> = self.remotes.keys().copied().collect();
        for id in ids {
            remove_remote_player(&mut self.physics, &mut self.remotes, id);
        }
        self.lobby_status = format!("CONNECTING TO LOBBY #{code}...");
        self.net = Some(if self.lobby_raid {
            NetClient::connect_raid(&self.sfu_url, &code, &name, ch)
        } else {
            NetClient::connect(&self.sfu_url, &code, &name, ch, self.lobby_mode)
        });
    }

    /// One focus value for the event and polled M/Z paths.
    ///
    /// A modal that is not the map or the lobby (pause, journal, buy menu,
    /// editor, main menu) defers the press, so `M`/`Z` can never fire behind an
    /// overlay.
    fn map_focus(&self) -> hud_view::MapFocus {
        if self.minimap_full {
            hud_view::MapFocus::Map
        } else if self.lobby_open {
            // Both fields are text editors (the room code, then the name after
            // Tab), so `z` and `m` belong to whichever one is focused; only
            // Escape leaves the layer.  The name field used to map to `Lobby`,
            // whose `z` closed the lobby mid-name.
            hud_view::lobby_focus(if self.lobby_focus_code {
                hud_view::LobbyField::Code
            } else {
                hud_view::LobbyField::Name
            })
        } else if self.menu.is_open() {
            hud_view::MapFocus::Menu
        } else if self.inventory.is_open() {
            // v0.2.13 item 3: the inventory panel owns the keyboard; `M`/`Z` and
            // the lobby text reducers all defer behind it.
            hud_view::MapFocus::Inventory
        } else if self.pause_open {
            hud_view::MapFocus::Pause
        } else if self.gta_journal_open {
            hud_view::MapFocus::Journal
        } else if self.match_state.buy_menu_open {
            hud_view::MapFocus::BuyMenu
        } else if self.editor_is_active() {
            hud_view::MapFocus::Editor
        } else {
            hud_view::MapFocus::Play
        }
    }

    /// Applies one reducer action. The event and polled paths share it, so a
    /// physical press produces at most one transition.
    fn apply_map_action(&mut self, action: hud_view::MapAction) {
        match action {
            hud_view::MapAction::OpenMap => {
                self.minimap_full = true;
                self.map_pan_offset = glam::Vec2::ZERO;
                self.map_dragging = false;
                self.lobby_open = false;
                self.match_state.buy_menu_open = false;
                self.gta_journal_open = false;
                self.pause_open = false;
                self.toggle_cursor_lock(false);
            }
            hud_view::MapAction::CloseMap => {
                self.minimap_full = false;
                self.map_dragging = false;
                self.toggle_cursor_lock(true);
            }
            hud_view::MapAction::OpenLobby => {
                self.lobby_open = true;
                self.minimap_full = false;
                self.match_state.buy_menu_open = false;
                self.toggle_cursor_lock(false);
            }
            hud_view::MapAction::CloseLobby => {
                self.lobby_open = false;
                self.toggle_cursor_lock(true);
            }
            hud_view::MapAction::Defer => {}
        }
    }

    /// Opens/closes the wearable inventory panel (v0.2.13 item 3).
    ///
    /// It is a modal layer like the pause overlay: the simulation freezes and the
    /// cursor is released so the rows can be clicked. Opening it closes every
    /// other overlay, so two modals can never fight over the keyboard.
    fn apply_inventory_action(&mut self, action: hud_view::InventoryAction) {
        match action {
            hud_view::InventoryAction::Open => {
                self.inventory.open();
                self.minimap_full = false;
                self.lobby_open = false;
                self.pause_open = false;
                self.gta_journal_open = false;
                self.match_state.buy_menu_open = false;
                self.toggle_cursor_lock(false);
                println!(
                    "[inventory] open head={} back={}",
                    self.inventory.equipped_head().label(),
                    self.inventory.equipped_back().label()
                );
            }
            hud_view::InventoryAction::Close => {
                self.inventory.close();
                self.toggle_cursor_lock(true);
            }
            hud_view::InventoryAction::Defer => {}
        }
    }

    /// Equips/unequips the row under the cursor (or `index`) and re-dresses the
    /// character through the normal appearance commit, so the attachment meshes,
    /// the peers and the profile all follow the panel.
    fn toggle_inventory_row(&mut self, index: usize) {
        if !self.inventory.toggle_at(index) {
            return;
        }
        self.inventory.apply(&mut self.player_appearance);
        self.commit_player_appearance("inventory");
    }

    fn toggle_building_labels(&mut self) {
        self.building_labels_on = !self.building_labels_on;
        if self.building_labels_on {
            self.building_labels.get_or_insert_with(|| {
                let labels = crate::city_chunks::building_labels::collect_active();
                crate::city_chunks::building_labels::log_list(&labels);
                labels
            });
        }
    }

    /// True while a text field owns the keyboard (lobby room code / name,
    /// splash menu) or a modal that must not leak input is open. `N` must not
    /// toggle the layer from any of them.
    fn label_text_focus(&self) -> bool {
        self.lobby_open
            || self.menu.is_open()
            || self.gta_journal_open
            || self.match_state.buy_menu_open
            || self.editor_is_active()
    }

    fn handle_hotkeys(&mut self) {
        if self.menu.is_open() {
            return;
        }
        // v0.2.12: [M] opens the centered city map, [Z] the multiplayer lobby.
        // The event path and this polled path call the same reducer, so one
        // physical press produces at most one transition.
        let map_focus = self.map_focus();
        let map_action =
            hud_view::poll_map_hotkeys(&self.input, map_focus, self.mode() != GameMode::Hunt);
        if map_action != hud_view::MapAction::Defer {
            self.apply_map_action(map_action);
            return;
        }
        // v0.2.13 item 3: `[I]` opens/closes the wearable inventory panel. The
        // reducer only acts in Play / Inventory focus, so it never shadows the
        // map, the lobby or the text fields.
        let inventory_action = hud_view::poll_inventory_hotkey(&self.input, map_focus);
        if inventory_action != hud_view::InventoryAction::Defer {
            self.apply_inventory_action(inventory_action);
            return;
        }
        if self.inventory.is_open() {
            // Panel keys: arrows move, Enter/Space toggles the row.
            if self.input.was_key_pressed(KeyCode::ArrowUp) {
                self.inventory.move_cursor(-1);
            } else if self.input.was_key_pressed(KeyCode::ArrowDown) {
                self.inventory.move_cursor(1);
            } else if self.input.was_key_pressed(KeyCode::Enter)
                || self.input.was_key_pressed(KeyCode::NumpadEnter)
                || self.input.was_key_pressed(KeyCode::Space)
            {
                let cursor = self.inventory.cursor();
                self.toggle_inventory_row(cursor);
            }
            return;
        }
        if self.minimap_full {
            let pan_step = 75.0 / self.map_zoom.max(1.0);
            if self.input.was_key_pressed(KeyCode::Equal)
                || self.input.was_key_pressed(KeyCode::NumpadAdd)
            {
                self.map_zoom = (self.map_zoom * 1.25).clamp(1.0, 10.0);
            }
            if self.input.was_key_pressed(KeyCode::Minus)
                || self.input.was_key_pressed(KeyCode::NumpadSubtract)
            {
                self.map_zoom = (self.map_zoom / 1.25).clamp(1.0, 10.0);
            }
            if self.input.was_key_pressed(KeyCode::KeyC)
                || self.input.was_key_pressed(KeyCode::Space)
            {
                self.map_pan_offset = glam::Vec2::ZERO;
            }
            if self.input.was_key_pressed(KeyCode::KeyW)
                || self.input.was_key_pressed(KeyCode::ArrowUp)
            {
                self.map_pan_offset.y -= pan_step;
            }
            if self.input.was_key_pressed(KeyCode::KeyS)
                || self.input.was_key_pressed(KeyCode::ArrowDown)
            {
                self.map_pan_offset.y += pan_step;
            }
            if self.input.was_key_pressed(KeyCode::KeyA)
                || self.input.was_key_pressed(KeyCode::ArrowLeft)
            {
                self.map_pan_offset.x -= pan_step;
            }
            if self.input.was_key_pressed(KeyCode::KeyD)
                || self.input.was_key_pressed(KeyCode::ArrowRight)
            {
                self.map_pan_offset.x += pan_step;
            }
            return;
        }
        if self.lobby_open {
            // Lobby outfit editing (the row under the character cards prints the
            // same keys): `[C]` colourway, `[H]` headwear, `[B]` back gear.
            if self.input.was_key_pressed(KeyCode::KeyC) {
                self.cycle_player_outfit();
            }
            if self.input.was_key_pressed(KeyCode::KeyH) {
                self.cycle_player_headwear();
            }
            if self.input.was_key_pressed(KeyCode::KeyB) {
                self.cycle_player_back_gear();
            }
            return;
        }
        // v0.2.13 W7: `[N]` toggles the debug building-number layer. It sits
        // before the pause branch so it survives that overlay (the state is
        // kept, not reset), and the focus gate keeps it from firing while a
        // text field or a non-pause modal owns the keyboard.
        if crate::city_chunks::building_labels::toggle_pressed(
            self.input.was_key_pressed(KeyCode::KeyN),
            self.label_text_focus(),
        ) {
            self.toggle_building_labels();
        }
        // Esc opens the pause overlay; it is the only in-game modal besides the
        // lobby and it owns the quality row. F4 is left to the lobby below.
        if self.input.was_key_pressed(KeyCode::Escape) {
            if self.gta_journal_open {
                // Esc closes the journal before it reaches the pause menu.
                self.gta_journal_open = false;
                return;
            }
            if self.match_state.buy_menu_open {
                // Preserve the old buy-menu cursor toggle.
                self.toggle_cursor_lock(!self.input.cursor_locked);
            } else {
                self.pause_open = !self.pause_open;
                self.pause_menu.reset();
                self.toggle_cursor_lock(!self.pause_open);
            }
            return;
        }
        if self.pause_open {
            let nav = if self.input.was_key_pressed(KeyCode::ArrowUp) {
                Some(MenuNav::Up)
            } else if self.input.was_key_pressed(KeyCode::ArrowDown) {
                Some(MenuNav::Down)
            } else if self.input.was_key_pressed(KeyCode::ArrowLeft) {
                Some(MenuNav::Left)
            } else if self.input.was_key_pressed(KeyCode::ArrowRight) {
                Some(MenuNav::Right)
            } else if self.input.was_key_pressed(KeyCode::Enter)
                || self.input.was_key_pressed(KeyCode::NumpadEnter)
            {
                Some(MenuNav::Confirm)
            } else if self.input.was_key_pressed(KeyCode::KeyQ) {
                Some(MenuNav::Back)
            } else if self.input.was_key_pressed(KeyCode::F4) {
                self.settings.quality = self.settings.quality.next();
                self.settings.fxaa_enabled = self.settings.quality.settings().fxaa;
                self.apply_quality_from_settings();
                None
            } else {
                None
            };
            if let Some(nav) = nav {
                let before = self.settings.quality;
                let action = self.pause_menu.handle(nav, &mut self.settings);
                if self.settings.quality != before {
                    self.apply_quality_from_settings();
                }
                match action {
                    PauseAction::Resume => {
                        self.pause_open = false;
                        self.toggle_cursor_lock(true);
                    }
                    PauseAction::MainMenu => {
                        self.flush_gta_profile();
                        if let Some(mut net) = self.net.take() {
                            net.disconnect();
                        }
                        self.net_mode = None;
                        self.net_mode_state = None;
                        let remote_ids: Vec<u32> = self.remotes.keys().copied().collect();
                        for id in remote_ids {
                            remove_remote_player(&mut self.physics, &mut self.remotes, id);
                        }
                        self.pause_open = false;
                        self.minimap_full = false;
                        self.lobby_open = false;
                        self.inventory.close();
                        self.gta_journal_open = false;
                        self.match_state.buy_menu_open = false;
                        self.gunship.disengage();
                        self.fresh_start_after_menu = true;
                        self.menu.open_at(SplashScreen::Main);
                        self.toggle_cursor_lock(false);
                    }
                    PauseAction::Quit => {
                        self.flush_gta_profile();
                        self.exit_requested = true;
                        self.toggle_cursor_lock(false);
                    }
                    PauseAction::None => {}
                }
            }
            return;
        }
        if self.mode_state.mode() == GameMode::Gta {
            if self.input.was_key_pressed(KeyCode::KeyP) {
                self.audio.radio_toggle_pause();
                return;
            }
            if self.input.was_key_pressed(KeyCode::F9) {
                self.audio.radio_previous();
                return;
            }
            if self.input.was_key_pressed(KeyCode::F10) {
                self.audio.radio_next();
                return;
            }
            // v0.2.14: U lifts the gunship drone over the street ahead. The
            // body stays standing; movement input is suspended while it flies.
            if self.input.was_key_pressed(KeyCode::KeyU) && self.input.cursor_locked {
                self.toggle_gunship();
                return;
            }
            // Fixer journal overlay [J] / Esc-close, plus the journal's own
            // accept and abandon keys. Kept ahead of the combat hotkeys so the
            // modal never leaks input into the world.
            if self.input.was_key_pressed(KeyCode::KeyJ) {
                self.gta_journal_open = !self.gta_journal_open;
                if !self.gta_journal_open {
                    self.gta_prompt = None;
                }
                return;
            }
            if self.gta_journal_open {
                if self.input.was_key_pressed(KeyCode::ArrowUp)
                    || self.input.was_key_pressed(KeyCode::KeyW)
                {
                    self.gta_journal_index = (self.gta_journal_index + 3) % 4;
                } else if self.input.was_key_pressed(KeyCode::ArrowDown)
                    || self.input.was_key_pressed(KeyCode::KeyS)
                {
                    self.gta_journal_index = (self.gta_journal_index + 1) % 4;
                } else if self.input.was_key_pressed(KeyCode::Enter)
                    || self.input.was_key_pressed(KeyCode::NumpadEnter)
                {
                    if let Some(mission) = fixer_id_for_index(self.gta_journal_index) {
                        self.gta_accept_mission(mission);
                    }
                } else if self.input.was_key_pressed(KeyCode::KeyX) {
                    self.gta_abandon_mission();
                }
                return;
            }
            if self.input.was_key_pressed(KeyCode::KeyE) {
                // Board or exit a stopped Line 1 subway train when on a platform / riding.
                if let Some(subway) = self.subway.as_mut()
                    && let Some((new_pos, msg)) = subway.try_toggle_ride(self.player.controller.pos)
                {
                    self.player.controller.pos = new_pos;
                    self.player.controller.vel = Vec3::ZERO;
                    self.player.controller.grounded = true;
                    println!("[subway-line1] {msg}");
                    return;
                }
                // E is the interact key, but a car within reach wins so the
                // GTA prompt never swallows the drive action. F stays an alias.
                if self.try_vehicle_toggle() {
                    return;
                }
                self.gta_interact();
                return;
            }
            if self.input.was_key_pressed(KeyCode::KeyX) {
                self.gta_abandon_mission();
                return;
            }
        }
        if self.input.was_key_pressed(KeyCode::F5) && self.mode() == GameMode::Hunt {
            self.match_state.buy_menu_open = false;
            self.restart_hunt();
            return;
        }
        if self.input.was_key_pressed(KeyCode::F6) {
            self.match_state.buy_menu_open = false;
            self.restart_raid();
            return;
        }
        if self.input.was_key_pressed(KeyCode::KeyB) {
            if self.raid.is_some() {
                if let Some(w) = self.player.active_weapon_mut() {
                    w.cycle_fire_mode();
                }
            } else {
                self.match_state.buy_menu_open = !self.match_state.buy_menu_open;
                self.toggle_cursor_lock(!self.match_state.buy_menu_open);
            }
        }
        if self.input.is_key_down(KeyCode::AltLeft) && self.input.was_key_pressed(KeyCode::KeyT) {
            if let Some(w) = self.player.active_weapon_mut() {
                w.inspect_mag();
            }
        }
        if self.input.was_key_pressed(KeyCode::Digit5) {
            if self.player.use_bandage() == crate::player::MedResult::Bandaged {
                self.player.combat_timer = 1.0;
                self.audio.play_2d(SoundId::MedWrap, -5.0);
            }
        }
        if self.input.was_key_pressed(KeyCode::Digit6) {
            if self.player.use_splint() == crate::player::MedResult::Splinted {
                self.player.combat_timer = 1.0;
                self.audio.play_2d(SoundId::Splint, -4.0);
            }
        }
        if self.input.was_key_pressed(KeyCode::KeyE) && self.raid.is_some() {
            self.search_raid_container();
        }
        // F4 cycles the live quality preset in-game. The lobby keeps F4 for its
        // room-mode selector (handled before input reaches this function).
        if self.input.was_key_pressed(KeyCode::F4) {
            self.settings.quality = self.settings.quality.next();
            self.settings.fxaa_enabled = self.settings.quality.settings().fxaa;
            self.apply_quality_from_settings();
        }
        // v0.2.3 F: enter the nearest drivable car / exit the driven one. When
        // neither applies, F stays the flashlight toggle below.
        let vehicle_key = self.input.was_key_pressed(KeyCode::KeyF) && self.try_vehicle_toggle();
        if let Some(r) = &mut self.renderer {
            if self.input.was_key_pressed(KeyCode::F1) {
                self.match_state.auto_daylight = false;
                r.weather.time_of_day = (r.weather.time_of_day + 3.0).rem_euclid(24.0);
            }
            // F2 cycles the weather regime: snow -> HK monsoon rain -> clear.
            if self.input.was_key_pressed(KeyCode::F2) {
                r.weather.cycle_mode();
            }
            if self.input.was_key_pressed(KeyCode::F3) {
                r.post.fxaa_enabled = !r.post.fxaa_enabled;
            }
            // F7 toggles the 90s arcade pixel path on either map.
            if self.input.was_key_pressed(KeyCode::F7) {
                self.retro = !self.retro;
                r.set_retro(self.retro);
                self.match_state.status_banner = if self.retro {
                    String::from("RETRO MODE ON - 480x270 256 COLOURS")
                } else {
                    String::from("RETRO MODE OFF")
                };
            }
            // L cycles the tactical laser (off -> visible -> IR), F toggles the
            // flashlight, K cycles the night-ops overlay (normal -> NVG -> thermal).
            // N is the v0.2.13 building-number debug layer instead.
            if self.input.was_key_pressed(KeyCode::KeyL) {
                self.laser_mode = (self.laser_mode + 1) % 3;
            }
            if !vehicle_key && self.input.was_key_pressed(KeyCode::KeyF) {
                self.flashlight_on = !self.flashlight_on;
            }
            if self.input.was_key_pressed(KeyCode::KeyK) {
                self.view_mode = self.view_mode.next();
            }
        }

        if self.match_state.buy_menu_open {
            let purchases = [
                (KeyCode::Digit1, WeaponKind::Ak47, 0),
                (KeyCode::Digit2, WeaponKind::M4A4, 0),
                (KeyCode::Digit3, WeaponKind::Awp, 0),
                (KeyCode::Digit4, WeaponKind::Deagle, 1),
                (KeyCode::Digit5, WeaponKind::HeGrenade, 3),
                (KeyCode::Digit6, WeaponKind::SmokeGrenade, 3),
                (KeyCode::Digit7, WeaponKind::Flashbang, 3),
                (KeyCode::Digit8, WeaponKind::Mp9, 0),
                (KeyCode::Digit9, WeaponKind::Shotgun, 0),
            ];
            for (key, kind, slot) in purchases {
                if self.input.was_key_pressed(key) {
                    let cost = kind.spec().cost;
                    if self.player.money >= cost {
                        self.player.money -= cost;
                        self.player.slots[slot] = Some(WeaponInstance::new(kind));
                        self.player.active_slot = slot;
                        self.match_state.buy_menu_open = false;
                        self.toggle_cursor_lock(true);
                    }
                }
            }
            return;
        }

        let pressed_slot = if self.input.was_key_pressed(KeyCode::Digit1) {
            Some(0)
        } else if self.input.was_key_pressed(KeyCode::Digit2) {
            Some(1)
        } else if self.input.was_key_pressed(KeyCode::Digit3) {
            Some(2)
        } else if self.input.was_key_pressed(KeyCode::Digit4) {
            Some(3)
        } else {
            None
        };
        if let Some(slot) = pressed_slot {
            // Pressing the already-equipped slot unequips it into bare-hands walk mode.
            if self.player.active_slot == slot {
                self.player.active_slot = usize::MAX;
                self.player.aiming = false;
            } else {
                self.player.active_slot = slot;
            }
            self.player.scoped = false;
        }
        if self.input.was_key_pressed(KeyCode::KeyG)
            && (self.mode_state.mode() != GameMode::Hunt || self.player.slots[3].is_some())
        {
            let next = match self.player.slots[3].as_ref().map(|w| w.kind) {
                Some(WeaponKind::HeGrenade) => WeaponKind::SmokeGrenade,
                Some(WeaponKind::SmokeGrenade) => WeaponKind::Flashbang,
                _ => WeaponKind::HeGrenade,
            };
            self.player.slots[3] = Some(WeaponInstance::new(next));
            self.player.active_slot = 3;
        }
        if self.input.was_key_pressed(KeyCode::KeyE)
            && self.mode_state.mode() == GameMode::BombDefusal
        {
            if let Some(map) = &self.map {
                let p = self.player.controller.pos;
                if map.bomb_sites.iter().any(|s| s.distance(p) < 5.5) {
                    self.explosives.plant_c4(p);
                }
            }
        }
        if self.input.was_key_pressed(KeyCode::KeyR) {
            if let Some(w) = self.player.active_weapon_mut() {
                if w.jammed {
                    w.start_jam_clear();
                    self.audio.play_2d(SoundId::DryFire, -4.0);
                } else {
                    if w.start_reload() {
                        self.audio.play_2d(SoundId::MagRelease, -6.0);
                    }
                }
            }
        }
        if self.input.was_key_pressed(KeyCode::KeyV) {
            self.player.camera_mode = self.player.camera_mode.next();
            if self.player.camera_mode != CameraMode::FirstPerson {
                self.player.scoped = false;
            }
        }
        if self.input.was_mouse_pressed(MouseButton::Right)
            && self.player.camera_mode == CameraMode::FirstPerson
        {
            if let Some(w) = self.player.active_weapon() {
                if w.kind.spec().scoped_fov.is_some() {
                    self.player.scoped = !self.player.scoped;
                }
            }
        }
    }

    fn step_simulation(&mut self, dt: f32) {
        // The splash menu is modal: freeze gameplay/network simulation (the
        // world is still rendered behind it) until a mode is chosen.
        if self.menu.is_open() {
            self.input.mouse_delta = (0.0, 0.0);
            self.queued_fire_click = false;
            return;
        }
        let (Some(_map), Some(renderer)) = (&self.map, &mut self.renderer) else {
            return;
        };

        // Always poll SFU network even while M menu is open so Enter -> Connected closes the menu immediately
        let mut lock_cursor_on_join = false;
        let mut join_gta_room = false;
        let gta_room = self.mode_state.mode() == GameMode::Gta;
        let my_net_id = self.net.as_ref().map_or(0, |net| net.my_id);
        if let Some(nc) = &mut self.net {
            let events = nc.poll();
            for ev in events {
                match ev {
                    NetInbound::Connected {
                        my_id,
                        lobby,
                        peers,
                        protocol,
                        mode,
                        mode_state,
                        raid_session,
                        stash,
                        server_time,
                        ..
                    } => {
                        self.net_mode = mode;
                        self.net_mode_state = mode_state;
                        // Sequence numbers restart per room, so drop the old
                        // watermark before applying this room's gta_state.
                        self.net_gta_seq = 0;
                        self.lobby_status = match &self.net_mode {
                            Some(cfg) => format!(
                                "JOINED LOBBY #{lobby} (ID {my_id}) {} v{protocol} {}/{}",
                                cfg.label, cfg.player_count, cfg.max_players
                            ),
                            None => format!("JOINED LOBBY #{lobby} (ID {my_id}) v{protocol}"),
                        };
                        self.lobby_open = false;
                        lock_cursor_on_join = true;
                        // Adopt the room mode as the local rule state so the same
                        // rules that publish mode_state also run locally.
                        if let Some(gm) = self.net_mode.as_ref().and_then(|cfg| cfg.game_mode()) {
                            if matches!(gm, GameMode::GunRace | GameMode::CoopSiege) {
                                let mut ids = vec![my_id];
                                ids.extend(peers.iter().map(|p| p.id));
                                self.mode_state = ModeState::new(gm, &ids);
                            } else if gm == GameMode::Gta {
                                // Joining a GTA room boots the open-city sandbox,
                                // never a raid or a deathmatch clock.
                                join_gta_room = true;
                                self.raid = None;
                            }
                        }
                        self.match_state.phase = RoundPhase::Live;
                        self.match_state.timer = 600.0;
                        // RAID rooms: seed the shared 25 min clock from the
                        // server-anchored session so late joiners line up.
                        if let Some(session) = &raid_session {
                            let now = server_time.max(session.server_time);
                            let left = session.time_left_secs(now);
                            self.match_state.timer = left;
                            self.lobby_status = format!(
                                "JOINED RAID #{lobby} (ID {my_id}) v{protocol} EXTRACT IN {:02}:{:02}",
                                (left as u32) / 60,
                                (left as u32) % 60
                            );
                        }
                        if let Some(stash) = &stash {
                            self.lobby_status =
                                format!("{} | STASH {} CR", self.lobby_status, stash.credits);
                        }
                        self.mp_respawn_timer = 0.0;
                        self.player.kills = 0;
                        self.player.deaths = 0;
                        for bot in &mut self.bots {
                            bot.alive = false;
                            bot.sync_colliders(&mut self.physics);
                        }
                        if let Some(tpls) = &self.char_templates {
                            for p in peers {
                                let ch = CharacterChoice::from_str(&p.character);
                                let rp = RemotePlayer::spawn(
                                    &mut self.physics,
                                    renderer,
                                    tpls,
                                    p.id,
                                    p.name,
                                    ch,
                                    p.state,
                                );
                                self.remotes.insert(p.id, rp);
                            }
                        }
                    }
                    NetInbound::PeerJoin {
                        id,
                        name,
                        character,
                        appearance,
                    } => {
                        self.match_state.killfeed.push((
                            format!("{} JOINED ({})", name, character.display_name()),
                            4.0,
                        ));
                        if let Some(tpls) = &self.char_templates {
                            let mut rp = RemotePlayer::spawn(
                                &mut self.physics,
                                renderer,
                                tpls,
                                id,
                                name,
                                character,
                                None,
                            );
                            rp.appearance = appearance;
                            self.remotes.insert(id, rp);
                        }
                    }
                    NetInbound::PeerLeave { id } => {
                        if let Some(rp) = self.remotes.get(&id) {
                            self.match_state
                                .killfeed
                                .push((format!("{} LEFT", rp.name), 4.0));
                        }
                        remove_remote_player(&mut self.physics, &mut self.remotes, id);
                    }
                    NetInbound::CharSelect {
                        id,
                        character,
                        appearance,
                    } => {
                        if let (Some(rp), Some(tpls)) =
                            (self.remotes.get_mut(&id), &self.char_templates)
                        {
                            rp.set_character(renderer, tpls, character);
                            rp.appearance = appearance;
                        }
                    }
                    NetInbound::State {
                        id,
                        name,
                        character,
                        state,
                    } => {
                        if let Some(rp) = self.remotes.get_mut(&id) {
                            rp.apply_state(&state);
                            if let Some(tpls) = &self.char_templates {
                                rp.set_character(renderer, tpls, character);
                            }
                        } else if let Some(tpls) = &self.char_templates {
                            let rp = RemotePlayer::spawn(
                                &mut self.physics,
                                renderer,
                                tpls,
                                id,
                                name,
                                character,
                                Some(state),
                            );
                            self.remotes.insert(id, rp);
                        }
                    }
                    NetInbound::Fire {
                        id,
                        origin,
                        dir,
                        weapon_idx,
                    } => {
                        let o = Vec3::from(origin);
                        let d = Vec3::from(dir).normalize_or_zero();
                        let wk = weapon_from_idx(weapon_idx);
                        self.ballistics.spawn_bullet(o, d, wk, false);
                        let listener = self.player.controller.eye_pos();
                        let distance = (o - listener).length();
                        let occlusion = acoustics::source_occlusion(&self.physics, listener, o);
                        self.audio.play_gunshot(
                            wk.shot_sound(),
                            o,
                            -4.0,
                            false,
                            distance,
                            occlusion,
                        );
                        if let Some(rp) = self.remotes.get_mut(&id) {
                            rp.recoil_kick = 1.0;
                        }
                    }
                    NetInbound::Hit {
                        from_id,
                        from_name,
                        target_id,
                        damage,
                        headshot,
                        killed,
                    } => {
                        if target_id == nc.my_id && self.player.hp > 0.0 {
                            let src = self
                                .remotes
                                .get(&from_id)
                                .map(|r| r.pos)
                                .unwrap_or(self.player.controller.pos);
                            self.player.take_damage_hit(damage, src, headshot);
                            if self.player.hp <= 0.0 || killed {
                                self.player.deaths += 1;
                                self.match_state
                                    .killfeed
                                    .push((format!("{from_name} KILLED YOU"), 5.0));
                            }
                        } else if let Some(rp) = self.remotes.get_mut(&target_id) {
                            rp.hp = (rp.hp - damage).max(0.0);
                            if killed {
                                self.match_state
                                    .killfeed
                                    .push((format!("{from_name} KILLED {}", rp.name), 5.0));
                            }
                        }
                    }
                    NetInbound::Respawn { id } => {
                        if let Some(rp) = self.remotes.get_mut(&id) {
                            rp.hp = 100.0;
                        }
                    }
                    NetInbound::ModeState { snapshot } => {
                        let is_newer = self
                            .net_mode_state
                            .as_ref()
                            .is_none_or(|cur| snapshot.seq > cur.seq);
                        if is_newer {
                            // Inbound mode_state frames are authoritative for the
                            // room: fold them into the local gameplay rules.
                            self.mode_state.apply_remote(&snapshot);
                            self.net_mode_state = Some(snapshot);
                        }
                    }
                    NetInbound::RaidState { snapshot } => {
                        // Bridge the synced raid clock into the round timer HUD
                        // and fold it into the local raid rules so extraction
                        // windows stay aligned across the room.
                        self.match_state.timer = snapshot.state.time_left.max(0.0);
                        if let Some(raid) = self.raid.as_mut() {
                            raid.apply_remote(&snapshot.state);
                        }
                    }
                    NetInbound::GtaState { snapshot } => {
                        // gta_state is authoritative-by-sequence: drop stale
                        // frames and fold the newest city snapshot into the rules.
                        if snapshot.seq > self.net_gta_seq {
                            self.net_gta_seq = snapshot.seq;
                            if let Some(gta) = self.mode_state.gta_mut() {
                                gta.apply_remote(&snapshot.state);
                            }
                        }
                    }
                    NetInbound::Stash { stash } => {
                        self.lobby_status = format!(
                            "STASH {} CR  {} ITEMS  REV {}",
                            stash.credits,
                            stash.items.len(),
                            stash.revision
                        );
                    }
                    NetInbound::StashConflict { stash } => {
                        self.lobby_status =
                            format!("STASH CONFLICT: SERVER REV {}", stash.revision);
                    }
                    NetInbound::PeerExtracted {
                        name,
                        extraction,
                        duplicate,
                        ..
                    } => {
                        let label = extraction.replace('_', " ");
                        let suffix = if duplicate { " (DUPLICATE)" } else { "" };
                        self.match_state
                            .killfeed
                            .push((format!("{name} EXTRACTED AT {label}{suffix}"), 5.0));
                    }
                    NetInbound::VehicleLock {
                        vehicle_id,
                        holder,
                        name,
                    } => {
                        self.vehicle_locks.insert(vehicle_id, holder);
                        if holder != my_net_id {
                            self.match_state
                                .killfeed
                                .push((format!("{name} TOOK VEHICLE {vehicle_id}"), 3.0));
                        }
                    }
                    NetInbound::VehicleClaimResult {
                        vehicle_id,
                        ok,
                        holder,
                    } => {
                        if ok {
                            if my_net_id != 0 {
                                self.vehicle_locks.insert(vehicle_id, my_net_id);
                            }
                        } else {
                            if let Some(holder) = holder {
                                self.vehicle_locks.insert(vehicle_id, holder);
                            }
                            self.lobby_status = format!("VEHICLE {vehicle_id} LOCKED");
                        }
                    }
                    NetInbound::VehicleRelease { vehicle_id, holder } => {
                        // Only the holder can release a claim; a stale release
                        // from another peer must not unlock the seat.
                        if self
                            .vehicle_locks
                            .get(&vehicle_id)
                            .is_none_or(|locked| *locked == holder)
                        {
                            self.vehicle_locks.remove(&vehicle_id);
                        }
                    }
                    NetInbound::Rejected { code, message } => {
                        self.lobby_status = format!("SERVER {code}: {message}");
                    }
                    NetInbound::Error(e) | NetInbound::Disconnected(e) => {
                        self.lobby_status = e;
                        self.net_mode = None;
                        self.net_mode_state = None;
                    }
                }
            }
        }
        if lock_cursor_on_join {
            self.toggle_cursor_lock(true);
            return;
        }
        if join_gta_room {
            self.start_gta_sandbox();
            // Welcome snapshots: `mode_state.data.gta` and the dedicated
            // `gta_state` frame both fold into the fresh sandbox.
            if let Some(snapshot) = self.net_mode_state.clone() {
                self.mode_state.apply_remote(&snapshot);
            }
            if let Some(snapshot) = self.net.as_ref().and_then(|net| net.gta_state.clone()) {
                if let Some(gta) = self.mode_state.gta_mut() {
                    gta.apply_remote(&snapshot.state);
                }
                self.net_gta_seq = snapshot.seq;
            }
            self.match_state.phase = RoundPhase::Live;
            self.match_state.status_banner = String::from("GTA ROOM - OPEN CITY SANDBOX ONLINE");
        }
        // The centered city map is a modal layer: freeze the simulation while
        // it is open, the same way the lobby and pause menus do.
        if self.minimap_full {
            self.input.mouse_delta = (0.0, 0.0);
            self.queued_fire_click = false;
            return;
        }
        // Pause game simulation while Multiplayer Lobby [Z] menu is open
        if self.lobby_open {
            self.input.mouse_delta = (0.0, 0.0);
            self.queued_fire_click = false;
            return;
        }
        // The Esc pause overlay freezes local simulation (network polling above
        // still runs) so quality changes can be inspected on a still frame.
        if self.pause_open {
            self.input.mouse_delta = (0.0, 0.0);
            self.queued_fire_click = false;
            return;
        }
        // v0.2.13 item 3: the inventory panel is a modal layer too, so combat
        // holds still while the player equips something.
        if self.inventory.is_open() {
            self.input.mouse_delta = (0.0, 0.0);
            self.queued_fire_click = false;
            return;
        }
        // The Fixer journal is a modal overlay: freeze the open city while it is
        // open, the same way the lobby and pause menus do.
        if self.gta_journal_open {
            self.input.mouse_delta = (0.0, 0.0);
            self.queued_fire_click = false;
            return;
        }

        // v0.2.3 vehicle events + ambient traffic run before the renderer
        // borrow so they can touch the whole `GameApp` (audio, killfeed, bots).
        self.step_vehicle_impacts(dt);
        self.step_player_npc_bumps(dt);
        self.process_vehicle_events();
        self.step_ambient_traffic(dt);

        let (Some(map), Some(renderer)) = (&self.map, &mut self.renderer) else {
            return;
        };

        if self.match_state.auto_daylight {
            renderer.weather.time_of_day =
                (renderer.weather.time_of_day + dt * 0.004).rem_euclid(24.0);
        }

        // Bullet Time (Hold Tab -> 10x time slowdown, extra zoom, target glow & 50% env desaturation)
        let is_multiplayer = self.net.as_ref().is_some_and(|n| n.connected);
        let bullet_time_now = !is_multiplayer
            && (self.test_bullet_time
                || ((self.input.cursor_locked || self.window_focused)
                    && !self.match_state.buy_menu_open
                    && self.player.hp > 0.0
                    && self.input.is_key_down(KeyCode::Tab)));
        let bt_target = if bullet_time_now { 1.0 } else { 0.0 };
        self.player.bullet_time_blend +=
            (bt_target - self.player.bullet_time_blend) * (1.0 - (-dt * 12.0).exp());
        let time_scale = 1.0 - 0.90 * self.player.bullet_time_blend;
        let sim_dt = dt * time_scale;
        self.sim_anim_time += sim_dt;
        self.physics.inner.integration_parameters.dt = sim_dt.max(1e-4);

        // Apply mouse look (stays crisp during bullet time). While the v0.2.14
        // gunship drone owns the frame, the same delta flies the drone and the
        // standing body keeps the yaw it had when U was pressed.
        let sens = if self.player.scoped {
            0.0011
        } else if bullet_time_now {
            0.0014
        } else {
            0.0024
        };
        let gta_mode_now = self.mode_state.mode() == GameMode::Gta;
        if crate::gunship::owns_input(self.gunship.engaged(), gta_mode_now) {
            self.gunship.apply_look(
                self.input.mouse_delta.0,
                self.input.mouse_delta.1,
                crate::gunship::DRONE_LOOK_SENSITIVITY,
            );
        } else {
            self.player.yaw -= self.input.mouse_delta.0 * sens;
            self.player.pitch =
                (self.player.pitch - self.input.mouse_delta.1 * sens).clamp(-1.45, 1.45);
        }
        self.input.mouse_delta = (0.0, 0.0);
        self.gunship.step(
            sim_dt,
            &self.physics,
            self.player.controller.pos,
            self.player.hp,
            gta_mode_now,
        );
        Self::step_gunship_weapons(
            &mut self.gunship,
            &self.input,
            &mut self.ballistics,
            &mut self.audio,
            &mut self.bots,
            &mut self.player,
            &mut self.police_contact_shot,
            gta_mode_now,
        );

        // Recoil recovery & feedback decay
        self.player.recoil_pitch = (self.player.recoil_pitch - sim_dt * 0.25).max(0.0);
        self.player.recoil_yaw *= (1.0 - sim_dt * 10.0).max(0.0);
        self.player.viewmodel_kick = (self.player.viewmodel_kick - sim_dt * 7.0).max(0.0);
        self.player.flash_alpha = (self.player.flash_alpha - sim_dt * 0.55).max(0.0);
        self.player.damage_vignette = (self.player.damage_vignette - dt * 1.4).max(0.0);
        self.player.screen_shake = (self.player.screen_shake - dt * 2.5).max(0.0);
        if let Some(hm) = &mut self.player.hitmarker {
            hm.timer -= dt;
            if hm.timer <= 0.0 {
                self.player.hitmarker = None;
            }
        }
        for arc in &mut self.player.damage_arcs {
            arc.timer -= dt;
        }
        self.player.damage_arcs.retain(|a| a.timer > 0.0);

        // Movement wish direction & GTA locomotion inputs
        let aiming_now = ((self.input.cursor_locked || self.window_focused)
            && !self.match_state.buy_menu_open
            && !self.gunship.engaged()
            && self.player.hp > 0.0
            && self.input.is_mouse_down(MouseButton::Right))
            || bullet_time_now;
        self.player.aiming = aiming_now;
        self.player.combat_timer = (self.player.combat_timer - sim_dt).max(0.0);
        let target_aim = if aiming_now {
            1.0
        } else if self.player.combat_timer > 0.0 {
            0.78
        } else {
            0.0
        };
        let aim_rate = if target_aim > self.player.aim_blend {
            14.0
        } else {
            8.5
        };
        self.player.aim_blend +=
            (target_aim - self.player.aim_blend) * (1.0 - (-dt * aim_rate).exp());

        let fwd_flat = Vec3::new(-self.player.yaw.sin(), 0.0, -self.player.yaw.cos());
        let right_flat = Vec3::new(self.player.yaw.cos(), 0.0, -self.player.yaw.sin());
        let mut wish = Vec3::ZERO;
        let driving_tick = self.vehicles.driven.is_some();
        // The drone owns the four weapon keys, so WASD locomotion is suspended
        // while it is up; the body keeps standing exactly where it was.
        if !driving_tick
            && !self.gunship.engaged()
            && self.input.cursor_locked
            && self.player.hp > 0.0
        {
            if self.input.is_key_down(KeyCode::KeyW) {
                wish += fwd_flat;
            }
            if self.input.is_key_down(KeyCode::KeyS) {
                wish -= fwd_flat;
            }
            if self.input.is_key_down(KeyCode::KeyD) {
                wish += right_flat;
            }
            if self.input.is_key_down(KeyCode::KeyA) {
                wish -= right_flat;
            }
        }
        let move_in = CsMovementInput {
            wish_dir: wish,
            jump: !driving_tick
                && self.input.cursor_locked
                && self.input.is_key_down(KeyCode::Space),
            crouch: !driving_tick
                && self.input.cursor_locked
                && self.input.is_key_down(KeyCode::ControlLeft),
            walk: !driving_tick
                && self.input.cursor_locked
                && self.input.is_key_down(KeyCode::AltLeft),
            sprint: !driving_tick
                && self.input.cursor_locked
                && self.input.is_key_down(KeyCode::ShiftLeft)
                && !aiming_now,
        };
        // V: the capsule ignores exactly one car — the one the player is
        // sitting in. `CsPlayerController::occupied_vehicle` is the only
        // exception in the move_shape filter and the hull pass.
        self.player.controller.occupied_vehicle = self.vehicles.driven;
        let riding_subway = self
            .subway
            .as_ref()
            .is_some_and(|s| s.riding_train.is_some());
        let stepped = if riding_subway {
            false
        } else {
            self.player.controller.step(&self.physics, move_in, sim_dt)
        };
        // Record the direction the player is steering with input for the GTA
        // transport ambush: the van driving past a player who is standing still
        // (or being shoved) must not raise their wanted heat.
        self.player_move_dir = wish;
        if self.player.controller.pos.y < -15.0 {
            self.player.controller.pos = map.spawn_ct;
            self.player.controller.vel = Vec3::ZERO;
        }
        let indoor = map.is_indoor(self.player.controller.eye_pos());
        self.perf.stage_begin(Stage::Audio);
        self.audio.update_listener(
            self.player.controller.eye_pos(),
            self.player.right(),
            indoor,
        );
        self.audio
            .set_acoustic_zone(acoustics::classify(self.player.controller.pos, indoor));
        self.audio.update(sim_dt);
        self.perf.stage_end();
        self.police_contact_shot = false;
        self.player.tick_medical(sim_dt);
        self.player
            .controller
            .set_injury_scale(self.player.injury_scale());
        if stepped {
            self.audio.play_2d(
                if indoor > 0.5 {
                    SoundId::FootstepConcrete
                } else {
                    SoundId::FootstepSnow
                },
                -9.0,
            );
            for bot in &mut self.bots {
                bot.hear_noise(self.player.controller.pos, 7.5);
            }
        }
        let horiz_speed = Vec3::new(
            self.player.controller.vel.x,
            0.0,
            self.player.controller.vel.z,
        )
        .length();
        if self.player.controller.grounded && horiz_speed > 0.4 {
            self.player.walk_phase += horiz_speed * sim_dt * 1.9;
        }

        // GTA + CS2 AnimGraph2 LBY character body orientation & smooth camera aim/zoom blending
        let old_body_yaw = self.player.body_yaw;
        let desired_face = if aiming_now || self.player.combat_timer > 0.0 {
            Some((fwd_flat, true))
        } else if wish.length_squared() > 0.01 {
            Some((wish.normalize(), false))
        } else {
            None
        };
        if let Some((dir_face, combat_lby)) = desired_face {
            let target_yaw = dir_face.x.atan2(dir_face.z);
            let diff = (target_yaw - self.player.body_yaw + std::f32::consts::PI)
                .rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI;
            if combat_lby {
                if horiz_speed > 0.45 {
                    let max_twist = 0.35;
                    if diff.abs() > max_twist {
                        let excess = diff - diff.signum() * max_twist;
                        self.player.body_yaw += excess * (dt * 14.0).min(1.0);
                    } else {
                        self.player.body_yaw += diff * (dt * 10.0).min(1.0);
                    }
                } else {
                    let lby_limit = 0.68;
                    if diff.abs() > lby_limit {
                        let excess = diff - diff.signum() * lby_limit;
                        self.player.body_yaw += excess * (dt * 13.0).min(1.0);
                    }
                }
            } else {
                self.player.body_yaw += diff * (dt * 10.5).min(1.0);
            }
        }
        let body_delta = (self.player.body_yaw - old_body_yaw + std::f32::consts::PI)
            .rem_euclid(std::f32::consts::TAU)
            - std::f32::consts::PI;
        self.body_yaw_vel = if dt > 1e-5 { body_delta / dt } else { 0.0 };
        let target_cam_dist = if bullet_time_now {
            self.player.camera_mode.base_distance().min(0.95)
        } else if aiming_now {
            self.player.camera_mode.base_distance().min(1.18)
        } else {
            self.player.camera_mode.base_distance()
        };
        self.player.cam_dist_smooth +=
            (target_cam_dist - self.player.cam_dist_smooth) * (dt * 10.0).min(1.0);

        // Weapon timers & firing (player shoots responsively in bullet time while bullets fly 10x slower)
        let weap_dt = dt * (0.45 + 0.55 * time_scale);
        let click_now = self.queued_fire_click;
        self.queued_fire_click = false;
        let can_shoot = (self.input.cursor_locked || self.window_focused || self.test_tracer)
            && !self.match_state.buy_menu_open
            && !self.gunship.engaged()
            && self.player.hp > 0.0;
        let fire_down = can_shoot && self.input.is_mouse_down(MouseButton::Left);
        let fire_just_pressed = (fire_down && !self.prev_fire_down) || (can_shoot && click_now);
        self.prev_fire_down = fire_down;

        let mut fired_kind: Option<WeaponKind> = None;
        let mut fired_mods = WeaponMods::default();
        let mut fired_suppressed = false;
        let mut dry_fire = false;
        let mut jammed_now = false;
        let mut weapon_sounds: Vec<SoundId> = Vec::new();
        let jamming_enabled = self.mode_state.mode() != GameMode::Gta;
        if let Some(w) = self.player.active_weapon_mut() {
            let weapon_events = if jamming_enabled {
                w.tick(weap_dt)
            } else {
                w.tick_with_jamming(weap_dt, false)
            };
            for event in weapon_events {
                match event {
                    WeaponEvent::ReloadStage(0) => weapon_sounds.push(SoundId::MagRelease),
                    WeaponEvent::ReloadStage(1) => weapon_sounds.push(SoundId::MagDraw),
                    WeaponEvent::ReloadStage(2) => weapon_sounds.push(SoundId::MagInsert),
                    WeaponEvent::ReloadStage(_) => weapon_sounds.push(SoundId::BoltRack),
                    WeaponEvent::ReloadComplete => weapon_sounds.push(SoundId::BoltRack),
                    WeaponEvent::JamCleared => {}
                }
            }
            let fire_result = if jamming_enabled {
                w.try_fire(fire_down || click_now, fire_just_pressed)
            } else {
                w.try_fire_with_jamming(fire_down || click_now, fire_just_pressed, false)
            };
            match fire_result {
                FireResult::Fired => {
                    fired_kind = Some(w.kind);
                    fired_mods = w.mods;
                    fired_suppressed = w.mods.suppressor;
                }
                FireResult::Empty => {
                    dry_fire = true;
                    if w.start_reload() {
                        weapon_sounds.push(SoundId::MagRelease);
                    }
                }
                FireResult::Jammed => jammed_now = true,
                FireResult::Cooling | FireResult::Blocked => {}
            }
            if fired_kind.is_some() && w.ammo_in_mag == 0 && w.start_reload() {
                weapon_sounds.push(SoundId::MagRelease);
            }
        }
        for sfx in weapon_sounds {
            self.audio.play_2d(sfx, -6.0);
        }
        if dry_fire {
            self.audio.play_2d(SoundId::DryFire, -3.0);
        }
        if jammed_now {
            self.match_state.status_banner = String::from("WEAPON JAMMED - PRESS [R] TO CLEAR");
        }

        if let Some(kind) = fired_kind {
            // W1: a discharge this step is what the encounter sees; the aim cone
            // decides whether it counts as firing *at* the officer.
            self.police_contact_shot = true;
            self.player.combat_timer = 1.6;
            self.player.aim_blend = self.player.aim_blend.max(0.85);
            let s = kind.spec();
            let eye = self.player.controller.eye_pos();
            let (cam_pos, _, cam_dir) = if self.player.camera_mode == CameraMode::FirstPerson {
                (eye, Mat4::IDENTITY, self.player.forward())
            } else {
                self.player.third_person_camera(&self.physics)
            };
            let dir = if self.player.camera_mode == CameraMode::FirstPerson {
                cam_dir
            } else {
                let min_dist = (eye - cam_pos).length() + 0.5;
                let hit_dist =
                    engine_physics::cast_ray(&self.physics, cam_pos, cam_dir, 140.0, true)
                        .map(|h| h.distance.max(min_dist))
                        .unwrap_or(140.0);
                let aim_point = cam_pos + cam_dir * hit_dist;
                let to_aim = (aim_point - self.player.last_hand_pos).normalize_or_zero();
                if to_aim.length_squared() > 0.1 {
                    to_aim
                } else {
                    cam_dir
                }
            };
            let muzzle = if self.player.camera_mode == CameraMode::FirstPerson {
                eye + dir * 0.08
            } else {
                self.player.last_hand_pos + dir * 0.25
            };
            // The tracer is drawn from the barrel tip of the held weapon model.
            // Only the visual start moves: the shot rays below stay on the
            // crosshair/eye path, so hitscan and aim are unchanged.
            let tracer_from =
                Self::player_muzzle_tip(&self.player, self.character_rig.as_ref(), kind)
                    .unwrap_or(muzzle);
            if kind.is_grenade() {
                let gkind = match kind {
                    WeaponKind::HeGrenade => GrenadeKind::He,
                    WeaponKind::SmokeGrenade => GrenadeKind::Smoke,
                    _ => GrenadeKind::Flash,
                };
                self.explosives.throw(&mut self.physics, gkind, muzzle, dir);
            } else if kind == WeaponKind::RocketLauncher {
                // Unlimited-ammo RPG-7: massive explosive crater, structural demolition,
                // vehicle blast impulse, volumetric plume, and flying debris shower.
                let rocket = crate::ballistics::GunshipRound {
                    weapon_name: "RPG-7",
                    muzzle_speed: s.muzzle_speed,
                    damage: s.damage,
                    struct_damage: s.struct_damage,
                    carve_radius: s.carve_radius,
                    pen_energy: s.penetration_power,
                    blast_radius: 12.0,
                    blast_damage: 650.0,
                    blast_struct_damage: 1200.0,
                    smoke_secs: 8.0,
                    tracer_scale: 4.5,
                };
                self.ballistics
                    .spawn_gunship_round(muzzle, tracer_from, dir, rocket, true);
                self.player.recoil_pitch = (self.player.recoil_pitch + s.recoil_pitch).min(0.32);
                self.player.viewmodel_kick = 1.0;
                self.player.screen_shake = (self.player.screen_shake + 0.55).min(1.0);
                self.audio.play_3d(SoundId::Explosion, muzzle, -1.0);
            } else if kind == WeaponKind::Knife {
                if let Some(hit) = engine_physics::cast_ray(&self.physics, eye, cam_dir, 2.2, true)
                {
                    match hit.tag.kind {
                        engine_physics::world::ColliderKind::VoxelWall => {
                            self.destruction.damage_voxel_wall(
                                &mut self.physics,
                                hit.tag.id,
                                hit.pos,
                                hit.normal,
                                0.24,
                                s.struct_damage,
                                false,
                                dir,
                            );
                        }
                        engine_physics::world::ColliderKind::FracturePiece => {
                            self.destruction.damage_fracture_piece(
                                &mut self.physics,
                                hit.tag.id,
                                hit.pos,
                                hit.normal,
                                s.struct_damage,
                                dir,
                            );
                        }
                        // Knife policy (v0.2.3 ballistics recalibration): melee keeps its
                        // full strength against voxel boards, fracture pieces, props and
                        // characters, but a blade never carves structural world geometry.
                        // Structural damage is reserved for firearms and explosives.
                        engine_physics::world::ColliderKind::DestructibleWorldBatch => {}
                        _ => {
                            self.destruction.damage_collider(
                                &mut self.physics,
                                hit.tag,
                                s.damage,
                                dir,
                            );
                        }
                    }
                }
            } else {
                let mut rng = rand::rng();
                let precise_aim =
                    self.player.bullet_time_blend > 0.2 || self.player.controller.crouch_t > 0.5;
                let move_spread = if precise_aim {
                    0.0
                } else {
                    horiz_speed * 0.004
                };
                let mut spread = (s.base_spread + move_spread) * self.player.arm_spread_scale();
                if precise_aim {
                    spread *= 0.20;
                } else if self.player.aiming {
                    spread *= 0.55;
                }
                let pellets = if kind == WeaponKind::Shotgun { 6 } else { 1 };
                let w_idx = weapon_to_idx(kind);
                for _ in 0..pellets {
                    let jitter = Vec3::new(
                        rng.random_range(-spread..spread),
                        rng.random_range(-spread..spread),
                        rng.random_range(-spread..spread),
                    );
                    let shot_dir = (dir + jitter).normalize();
                    self.ballistics.spawn_bullet_mods_from_muzzle(
                        muzzle,
                        tracer_from,
                        shot_dir,
                        kind,
                        fired_mods,
                        true,
                    );
                    if let Some(nc) = &self.net {
                        if nc.connected {
                            nc.send_fire(muzzle.to_array(), shot_dir.to_array(), w_idx);
                        }
                    }
                }
                let recoil_scale = if self.player.aiming {
                    s.ads_recoil_scale
                } else {
                    1.0
                } * self.player.arm_recoil_scale();
                self.player.recoil_pitch =
                    (self.player.recoil_pitch + s.recoil_pitch * recoil_scale).min(0.30);
                self.player.recoil_yaw +=
                    rng.random_range(-s.recoil_yaw..s.recoil_yaw) * recoil_scale;
                self.player.viewmodel_kick = 1.0;
                // Suppressed weapons report much quieter and do not carry.
                let report_db = if fired_suppressed { -12.0 } else { -3.0 };
                self.audio
                    .play_3d_occluded(kind.shot_sound(), muzzle, report_db, 0.0);
                self.audio.play_3d(
                    SoundId::CasingBounce,
                    self.player.controller.eye_pos(),
                    -14.0,
                );
                let noise = if fired_suppressed {
                    SoundId::SuppressedShot.noise_radius()
                } else {
                    kind.shot_sound().noise_radius()
                };
                for bot in &mut self.bots {
                    bot.hear_noise(muzzle, noise);
                }
                // Open-city crime hook: every gunshot raises wanted heat. The
                // full rules tick (and response spawn) runs at the end of the
                // step, after the map/renderer borrows are released.
                if self.mode_state.mode() == GameMode::Gta {
                    let mut transport_events = Vec::new();
                    if let Some(gta) = self.mode_state.gta_mut() {
                        apply_gta_prop_shot(
                            gta,
                            &self.gta_prop_sites,
                            &mut self.bots,
                            &mut self.match_state,
                            muzzle,
                            dir,
                        );
                        transport_events = apply_gta_transport_shot(
                            gta,
                            &mut self.bots,
                            &mut self.match_state,
                            muzzle,
                            dir,
                        );
                    }
                    self.pending_gta_events.extend(transport_events);
                    // QA: a suppressed discharge is not a public report. It only
                    // lowers the cue volume and the AI hearing radius, so heat
                    // must use the unobserved path (`on_gunshot_observed(false,
                    // ..)`) and stay untouched. Unsuppressed fire keeps the
                    // witness-aware report.
                    let events = self
                        .mode_state
                        .gta_mut()
                        .map(|gta| {
                            if fired_suppressed {
                                gta.on_gunshot_observed(false, 1)
                            } else {
                                gta.on_gunshot()
                            }
                        })
                        .unwrap_or_default();
                    for event in events {
                        if let GtaEvent::HeatEscalated { tier, stars } = event {
                            self.match_state
                                .killfeed
                                .push((format!("WANTED {} STARS - {}", stars, tier.label()), 5.0));
                            // W4: same dry sting as the queued path, never tinnitus.
                            self.audio.play_2d(SoundId::HitmarkerBody, -10.0);
                        }
                    }
                }
            }
        }

        // Subtle background Hong Kong street soundscape
        if self.match_state.map_name == "HK CYBERPUNK" {
            self.ambient_neon_timer -= dt;
            if self.ambient_neon_timer <= 0.0 {
                self.ambient_neon_timer = 16.0;
                let sign_x = if self.player.controller.pos.x < 0.0 {
                    -13.6
                } else {
                    13.6
                };
                let sign_pos = Vec3::new(sign_x, 6.2, self.player.controller.pos.z);
                self.audio.play_3d(SoundId::NeonBuzz, sign_pos, -26.0);
            }
            self.ambient_skytrain_timer -= dt;
            if self.ambient_skytrain_timer <= 0.0 {
                self.ambient_skytrain_timer = 28.0;
                self.audio
                    .play_3d(SoundId::SkytrainWhoosh, Vec3::new(0.0, 17.5, 14.0), -22.0);
            }
        }

        // Bots AI (disabled in multiplayer)
        if !is_multiplayer {
            let p_pos = self.player.controller.pos;
            let p_vel = self.player.controller.vel;
            let p_alive = self.player.hp > 0.0;
            let listener = self.player.controller.eye_pos();
            let mut reports: Vec<(String, Vec3)> = Vec::new();
            let mut flashes: Vec<(Vec3, Vec3)> = Vec::new();
            let mut frags: Vec<(Vec3, Vec3)> = Vec::new();
            let runner_demo = self.character_demo == Some(CharacterDemo::Runner);
            let demo_freeze = self.character_demo.is_some();
            if !demo_freeze {
                bots::apply_ambient_crowd_separation(&mut self.bots, 1.4);
            }
            for bot in &mut self.bots {
                let shot = if demo_freeze {
                    None
                } else {
                    bot.update(
                        &mut self.physics,
                        &map.bot_waypoints,
                        p_pos,
                        p_vel,
                        p_alive,
                        sim_dt,
                    )
                };
                if let Some((origin, dir)) = shot {
                    self.ballistics.spawn_bullet_scaled(
                        origin,
                        dir,
                        bot.weapon,
                        bot.profile.damage_scale(),
                        false,
                    );

                    let distance = (origin - listener).length();
                    let occlusion = acoustics::source_occlusion(&self.physics, listener, origin);
                    self.audio.play_gunshot(
                        bot.weapon.shot_sound(),
                        origin,
                        -4.0,
                        bot.suppressed,
                        distance,
                        occlusion,
                    );
                }
                if let Some(report) = bot.take_report() {
                    reports.push((report, bot.last_seen.unwrap_or(bot.pos)));
                }
                if bot.take_flash() {
                    let origin = bot.pos + Vec3::Y * 1.5;
                    let dir = (p_pos + Vec3::Y * 1.2 - origin).normalize_or_zero();
                    flashes.push((origin, dir));
                }
                if bot.take_frag() {
                    let origin = bot.pos + Vec3::Y * 1.5;
                    let dir = (p_pos + Vec3::Y * 1.0 - origin).normalize_or_zero();
                    frags.push((origin, dir));
                }
                if runner_demo && bot.profile == BotProfile::CyberRunner {
                    // Fixed-step frames are too few to spool the gait naturally;
                    // force the authored sprint velocity for the capture.
                    bot.vel = Vec3::new(-6.1, 0.0, 0.0);
                }
            }
            for (report, alert_pos) in reports {
                self.match_state.killfeed.push((report, 4.0));
                for ally in &mut self.bots {
                    if ally.alive {
                        ally.alert_from_report(alert_pos);
                    }
                }
            }
            for (origin, dir) in flashes {
                self.explosives
                    .throw(&mut self.physics, GrenadeKind::Flash, origin, dir);
            }
            for (origin, dir) in frags {
                self.explosives
                    .throw(&mut self.physics, GrenadeKind::He, origin, dir);
            }
        }

        // Multiplayer SFU 30Hz state broadcast & remote interpolation
        if let Some(nc) = &mut self.net {
            if nc.connected {
                self.net_send_accum += dt;
                if self.net_send_accum >= (1.0 / 30.0) {
                    self.net_send_accum = 0.0;
                    let w_idx = self
                        .player
                        .active_weapon()
                        .map(|w| weapon_to_idx(w.kind))
                        .unwrap_or(0);
                    nc.send_state(PlayerNetState {
                        pos: self.player.controller.pos.to_array(),
                        vel: self.player.controller.vel.to_array(),
                        yaw: self.player.yaw,
                        pitch: self.player.pitch,
                        body_yaw: self.player.body_yaw,
                        crouch_t: self.player.controller.crouch_t,
                        pre_jump_t: self.player.controller.pre_jump_t,
                        grounded: self.player.controller.grounded,
                        aim_blend: self.player.aim_blend,
                        weapon_idx: w_idx,
                        hp: self.player.hp,
                        appearance: engine_core::CharacterAppearanceNet::from_bytes(
                            self.player_appearance.to_net(),
                        ),
                        vehicle: net_vehicle_state(&self.vehicles, &self.physics),
                    });
                }
                // Publish the GUNRACE / COOP_SIEGE rule snapshot at 10 Hz; the
                // Worker sequences it and relays it to the rest of the room.
                // GTA rooms publish the dedicated `gta_state` channel instead.
                self.mode_state_send_accum += dt;
                if self.mode_state_send_accum >= 0.1 {
                    self.mode_state_send_accum = 0.0;
                    if gta_room {
                        if let Some(gta) = self.mode_state.gta() {
                            nc.send_gta_state(&gta.net_state());
                        }
                    } else if let Some(data) = self.mode_state.wire_state() {
                        nc.send_mode_state(&data);
                    }
                    // RAID rooms publish the extraction clock and window through
                    // `raid_state`; the gameplay raid state owns the values.
                    if let Some(raid) = &self.raid {
                        if raid.phase == RaidPhase::Infil {
                            nc.send_raid_state(&raid.net_state());
                        }
                    }
                }
            }
        }
        for rp in self.remotes.values_mut() {
            rp.step(&mut self.physics, sim_dt);
        }

        // v0.2.3 vehicles + traffic. The suspension/tyre solver runs every
        // 128 Hz tick before `physics.step()`, then the driven hull sweeps the
        // breakable street furniture. Ambient traffic runs on the lane network
        // with the parked / wrecked fleet feeding the lane blockages.
        self.vehicle_input = vehicle_input_from_input(&self.input, self.vehicles.driven.is_some());
        if let Some(driven_id) = self.vehicles.driven {
            let stats = self.vehicle_deform.stats(driven_id);
            if stats.disabled {
                self.vehicle_input.throttle = 0.0;
            } else {
                self.vehicle_input.throttle *= 0.25 + 0.75 * stats.engine_health;
                self.vehicle_input.steer = (self.vehicle_input.steer * stats.steer_health
                    + stats.steer_pull)
                    .clamp(-1.0, 1.0);
            }
        }
        self.perf.stage_begin(Stage::Vehicles);
        self.vehicles
            .step(&mut self.physics, sim_dt, self.vehicle_input);
        // Car-vs-car soft-body collision detection (equal & opposite deformation).
        if self.car_impact_cooldown <= 0.0 {
            let snapshots: Vec<(u32, Vec3, Vec3)> = self
                .vehicles
                .actors
                .iter()
                .filter_map(|actor| {
                    let kin = actor.body_kinematics(&self.physics)?;
                    Some((actor.id, kin.pos, kin.linvel))
                })
                .collect();
            for i in 0..snapshots.len() {
                for j in (i + 1)..snapshots.len() {
                    let (id_a, pos_a, vel_a) = snapshots[i];
                    let (id_b, pos_b, vel_b) = snapshots[j];
                    let delta = pos_b - pos_a;
                    let dist = delta.length();
                    if dist > 0.01 && dist < 3.4 {
                        let normal = delta / dist;
                        let closing = (vel_a - vel_b).dot(normal);
                        if closing > 1.8 {
                            let mid = (pos_a + pos_b) * 0.5;
                            let strength = (closing * 0.065).clamp(0.28, 0.90);
                            self.pending_vehicle_impacts
                                .push((id_a, mid, -normal, strength, 1.85));
                            self.pending_vehicle_impacts
                                .push((id_b, mid, normal, strength, 1.85));
                            self.car_impact_cooldown = 0.24;
                        }
                    }
                }
            }
        }
        if self.vehicles.driven.is_some() {
            self.vehicles
                .sweep_street_props(&mut self.physics, &mut self.street_props);
        }
        self.perf.stage_end();

        // Physics, Destruction, Ballistics, Explosives (scaled by 10x bullet-time slowdown)
        self.physics.step();
        // Seat the on-foot player in the driven cabin so the camera, HUD and
        // objective beacon all read the real vehicle position.
        if let Some(id) = self.vehicles.driven
            && let Some(kin) = self
                .vehicles
                .actor(id)
                .and_then(|actor| actor.body_kinematics(&self.physics))
        {
            self.player.controller.pos = kin.pos + Vec3::Y * 0.85;
            // Keep the on-foot controller at rest: the chassis carries the
            // motion, and feeding its velocity into the walk anim would stretch
            // the seated character's bones.
            self.player.controller.vel = Vec3::ZERO;
            self.player.body_yaw = kin.rot.to_euler(glam::EulerRot::YXZ).0;
        }
        self.destruction.step_debris(&mut self.physics, sim_dt);

        self.occluders_scratch.clear();
        self.occluders_scratch.extend_from_slice(&map.static_aabbs);
        self.destruction
            .append_active_aabbs(&mut self.occluders_scratch);

        let bots_alive_before: Vec<bool> = self.bots.iter().map(|b| b.alive).collect();

        self.ballistics.step(
            &mut self.physics,
            &mut self.destruction,
            &mut renderer.volumetrics,
            &mut renderer.gi,
            &mut self.audio,
            &mut self.player,
            &mut self.bots,
            &mut self.remotes,
            self.net.as_ref(),
            &mut self.match_state.killfeed,
            &self.occluders_scratch,
            sim_dt,
            Some(&mut self.vehicles),
        );

        let c4_boom = self.explosives.step(
            &mut self.physics,
            &mut self.destruction,
            &mut renderer.volumetrics,
            &mut renderer.gi,
            &mut self.ballistics,
            &mut self.audio,
            &mut self.player,
            &mut self.bots,
            &self.occluders_scratch,
            &mut self.match_state.killfeed,
            sim_dt,
            Some(&mut self.vehicles),
        );

        if self.destruction.structure_changed {
            self.destruction.structure_changed = false;
            // Remove bullet hole decals whose wall/prop/monument just broke or toppled away.
            self.ballistics.prune_floating_decals(&self.physics);
            self.occluders_scratch.clear();
            self.occluders_scratch.extend_from_slice(&map.static_aabbs);
            self.destruction
                .append_active_aabbs(&mut self.occluders_scratch);
            renderer
                .volumetrics
                .refresh_solid_mask(&self.occluders_scratch);
            map_de_snow::sync_dirty_voxel_meshes(renderer, &mut self.destruction);
        } else if self.destruction.mesh_batches.iter().any(|b| b.dirty_mesh) {
            map_de_snow::sync_dirty_voxel_meshes(renderer, &mut self.destruction);
        }

        // v0.2.1 local raid rules replace the round loop entirely.
        if self.raid.is_some() {
            let player_pos = self.player.controller.pos;
            let player_dead = self.player.hp <= 0.0;
            let mut smoke_pos: Option<Vec3> = None;
            let extracted_now;
            {
                let raid = self.raid.as_mut().expect("raid present");
                if player_dead && raid.phase == RaidPhase::Infil {
                    raid.on_player_death(player_pos);
                }
                let extract_pos = self.raid_extract_positions[raid.extraction.active];
                let in_zone = player_pos.distance(extract_pos) < 4.0;
                extracted_now = raid.tick(sim_dt, player_pos, in_zone && !player_dead);
                if raid.phase == RaidPhase::Infil && raid.extraction.signal_smoke() {
                    smoke_pos = Some(extract_pos);
                }
                self.match_state.timer = raid.time_left;
            }
            if let Some(pos) = smoke_pos {
                self.raid_smoke_accum -= sim_dt;
                if self.raid_smoke_accum <= 0.0 {
                    self.raid_smoke_accum = 1.8;
                    renderer.volumetrics.deploy_smoke(
                        pos + Vec3::Y * 1.4,
                        12.0,
                        &self.occluders_scratch,
                    );
                    self.audio.play_3d(SoundId::SmokeHiss, pos, -8.0);
                }
            }
            if extracted_now {
                self.audio.play_2d(SoundId::HitmarkerHead, -2.0);
            }
            let terminal = self.raid.as_ref().is_some_and(|r| r.phase.is_terminal());
            if terminal {
                for bot in &mut self.bots {
                    bot.alive = false;
                    bot.sync_colliders(&mut self.physics);
                }
            }
            if terminal && !self.raid_settled {
                self.raid_settled = true;
                let mut profile = self.raid_stash.load();
                let reward = self.raid.as_ref().unwrap().settle(&mut profile);
                let _ = self.raid_stash.save(&profile);
                self.raid_stash_credits = profile.credits;
                let mut installed: Vec<&'static str> = Vec::new();
                for item in &reward.items {
                    if let Some(mod_kind) = item.mod_kind() {
                        if let Some(w) = self.player.slots[0].as_mut() {
                            w.install_mod(mod_kind);
                            installed.push(mod_kind.label());
                        }
                    }
                }
                self.match_state.killfeed.push((
                    format!("STASH ${}  +{} ITEMS", profile.credits, reward.items.len()),
                    6.0,
                ));
                if !installed.is_empty() {
                    self.match_state
                        .killfeed
                        .push((format!("INSTALLED {}", installed.join(", ")), 6.0));
                }
                self.match_state.status_banner = if reward.survived {
                    format!("EXTRACTED +${} - [F6] NEW RAID", reward.credits)
                } else if reward.recovered {
                    format!(
                        "KIA - LOOT RECOVERED, GEAR LOST ${} [F6]",
                        reward.lost_gear_value
                    )
                } else {
                    format!("RAID FAILED - GEAR LOST ${} [F6]", reward.lost_gear_value)
                };
            }
            self.match_state.phase = if terminal {
                RoundPhase::RoundEnd
            } else {
                RoundPhase::Live
            };
            self.match_state.step_timers(dt);
            return;
        }

        // Non-HUNT modes advance their own timers here so the SFU integration can
        // publish ModeSnapshot. HUNT advances after round progression below, and
        // GTA ticks its own rules with the real escape zone at the end of the
        // step (never through `ModeState::tick`, which would double-tick).
        if self.mode_state.mode() != GameMode::Hunt && self.mode_state.mode() != GameMode::Gta {
            let _ = self.mode_state.tick(dt);
        }

        // Round Progression
        self.match_state.step_timers(dt);
        // chongqing_cbd runs no round/deathmatch/GTA rules: there are no bots,
        // NPCs or vehicles to score against, so the map stays in free roam.
        if !crate::city_chunks::geography_cq::active() {
            // Match / Deathmatch Rules
            if self.mode_state.mode() == GameMode::Hunt {
                // HUNT rules advance at the end of this function.
            } else if is_multiplayer {
                self.match_state.phase = RoundPhase::Live;
                if self.player.hp <= 0.0 {
                    if self.mp_respawn_timer <= 0.0 {
                        self.mp_respawn_timer = 5.0;
                    } else {
                        self.mp_respawn_timer -= dt;
                    }
                    self.match_state.status_banner =
                        format!("RESPAWNING IN {:.1}s...", self.mp_respawn_timer.max(0.0));
                    if self.mp_respawn_timer <= 0.0 {
                        self.mp_respawn_timer = 0.0;
                        self.match_state.status_banner.clear();
                        let cur = self.player.controller.pos;
                        let mut rng = rand::rng();
                        let mut spawn = map.spawn_ct;
                        if !map.bot_waypoints.is_empty() {
                            for _ in 0..8 {
                                let cand =
                                    map.bot_waypoints[rng.random_range(0..map.bot_waypoints.len())];
                                if cand.distance(cur) > 8.0 {
                                    spawn = cand;
                                    break;
                                }
                                spawn = cand;
                            }
                        }
                        self.player.respawn(spawn);
                        if let Some(nc) = &self.net {
                            if nc.connected {
                                nc.send_respawn();
                            }
                        }
                    }
                } else {
                    self.mp_respawn_timer = 0.0;
                    self.match_state.status_banner.clear();
                }

                if self.match_state.timer <= 0.0 {
                    // Next 10-minute Deathmatch segment
                    self.match_state.timer = 600.0;
                    self.player.kills = 0;
                    self.player.deaths = 0;
                    self.player.respawn(map.spawn_ct);
                    if let Some(nc) = &self.net {
                        if nc.connected {
                            nc.send_respawn();
                        }
                    }
                }
            } else if self.mode_state.mode() == GameMode::BombDefusal
                && self.match_state.phase == RoundPhase::Live
            {
                let bots_alive = self.bots.iter().filter(|b| b.alive).count();
                if c4_boom {
                    self.match_state.t_score += 1;
                    self.match_state.phase = RoundPhase::RoundEnd;
                    self.match_state.timer = 4.0;
                    self.match_state.status_banner = String::from("C4 DETONATED - TERRORISTS WIN");
                } else if bots_alive == 0 {
                    self.match_state.ct_score += 1;
                    self.player.money = (self.player.money + 3250).min(16000);
                    self.match_state.phase = RoundPhase::RoundEnd;
                    self.match_state.timer = 4.0;
                    self.match_state.status_banner = String::from("COUNTER-TERRORISTS WIN!");
                } else if self.player.hp <= 0.0 || self.match_state.timer <= 0.0 {
                    self.match_state.t_score += 1;
                    self.player.deaths += 1;
                    self.match_state.phase = RoundPhase::RoundEnd;
                    self.match_state.timer = 4.0;
                    self.match_state.status_banner = String::from("ROUND OVER - RESPAWNING...");
                }
            } else if self.mode_state.mode() == GameMode::BombDefusal
                && self.match_state.timer <= 0.0
            {
                self.match_state.round += 1;
                self.match_state.phase = RoundPhase::Live;
                self.match_state.timer = 115.0;
                self.player.respawn(map.spawn_ct);
                if let Some(nc) = &self.net {
                    if nc.connected {
                        nc.send_respawn();
                    }
                }
                let dir_to_t = map.spawn_t - map.spawn_ct;
                self.player.yaw = (-dir_to_t.x).atan2(-dir_to_t.z);
                self.player.body_yaw = dir_to_t.x.atan2(dir_to_t.z);
                self.player.pitch = -0.06;
                for (i, bot) in self.bots.iter_mut().enumerate() {
                    let wp = map.bot_waypoints[i % map.bot_waypoints.len()];
                    bot.respawn(&mut self.physics, wp);
                }
            }

            if self.mode_state.mode() == GameMode::Hunt {
                self.step_hunt_rules(dt, &bots_alive_before);
            }
            // Open-city rules run once per fixed step, after the map/renderer
            // borrows above are released. This is the only GTA tick; the generic
            // `ModeState::tick` skips GTA so heat, events and the response force
            // never advance twice per frame.
            if self.mode_state.mode() == GameMode::Gta {
                self.step_gta_gang_casualties(&bots_alive_before);
                self.step_gta_rules(dt);
            }
        }
        self.step_cq_crowd_streaming(dt);
        if let Some(subway) = self.subway.as_mut() {
            let outcome = subway.step(dt, self.player.controller.pos);
            if let Some(ride_pos) = outcome.ride_player_pos {
                self.player.controller.pos = ride_pos;
                self.player.controller.vel = Vec3::ZERO;
                self.player.controller.grounded = true;
            } else if let Some(floor_y) = outcome.car_floor_support_y
                && self.player.controller.pos.y <= floor_y + 0.08
            {
                self.player.controller.pos.y = floor_y;
                if self.player.controller.vel.y < 0.0 {
                    self.player.controller.vel.y = 0.0;
                }
                self.player.controller.grounded = true;
            }
            if let Some(exit_pos) = outcome.forced_exit_pos {
                self.player.controller.pos = exit_pos;
                self.player.controller.vel = Vec3::ZERO;
                self.player.controller.grounded = true;
            }
            if let Some(prompt) = outcome.prompt {
                self.gta_prompt = Some(prompt);
            }
            if let Some(toast) = outcome.toast {
                println!("[subway-line1] {toast}");
            }
        }
    }

    fn draw_frame(&mut self, frame_dt: f32) -> bool {
        // v0.2.4 E: the editor owns its frame and the flat path replaces the HDR
        // frame entirely, so the game draw list is never even built with the
        // editor open (and adding zero draws when it is closed).
        if self.editor_is_active() {
            return self.draw_editor_frame(frame_dt);
        }
        let (Some(map), Some(renderer)) = (&self.map, &mut self.renderer) else {
            return false;
        };

        // Slice captures hide the player body unless `--show-player` asks for
        // it: the CQ spawn camera sits at the player's eye and the third-person
        // body would otherwise fill the frame from the inside. Hong Kong capture
        // behaviour is unchanged.
        let cq_capture =
            self.screenshot_path.is_some() && crate::city_chunks::geography_cq::active();
        let third_person = if cq_capture {
            self.show_player_in_screenshot
        } else {
            self.player.camera_mode != CameraMode::FirstPerson || self.show_player_in_screenshot
        };
        // v0.2.3 chase camera while driving: spring-damped, aligns behind the
        // velocity vector after 1.1 s and widens the FOV with speed.
        let mut chase_fov: Option<f32> = None;
        let mut chase_shot = None;
        if let Some(id) = self.vehicles.driven
            && let Some(actor) = self.vehicles.actor(id)
            && let Some(kin) = actor.body_kinematics(&self.physics)
        {
            let yaw = kin.rot.to_euler(glam::EulerRot::YXZ).0;
            let length = actor.rig.collision_half.z * 2.0;
            let max_speed = actor.spec.max_speed_mps;
            let cam = self
                .chase_camera
                .get_or_insert_with(|| ChaseCamera::new(kin.pos, yaw));
            cam.pierce_vehicle = Some(id);
            let shot = cam.update(
                &self.physics,
                kin.pos,
                kin.linvel,
                yaw,
                length,
                74.0,
                max_speed,
                ChaseCameraInput {
                    mouse_dx: self.input.mouse_delta.0 * 0.0024,
                    mouse_dy: self.input.mouse_delta.1 * 0.0024,
                    dt: frame_dt,
                },
            );
            chase_fov = Some(shot.fov_deg);
            chase_shot = Some(shot);
        }
        // Projection matches the internal render resolution so a scaled preset
        // keeps the same aspect ratio as the swapchain image.
        let (w, h) = renderer.render_size();
        let fov = if let Some(chase) = chase_fov {
            chase
        } else if self.player.scoped && !third_person {
            32.0f32
        } else if third_person {
            let base_fov = if self.player.aiming { 54.0f32 } else { 76.0f32 };
            base_fov + (44.0 - base_fov) * self.player.bullet_time_blend
        } else {
            76.0f32 + (54.0 - 76.0f32) * self.player.bullet_time_blend
        }
        .to_radians();
        let proj = glam::camera::rh::proj::directx::perspective(
            fov,
            w as f32 / h.max(1) as f32,
            0.08,
            1200.0,
        );
        let (mut cam_pos, mut cam_view) = if let Some((cpos, cyaw, cpitch)) = self.cam_override {
            let fwd = Vec3::new(
                -cyaw.sin() * cpitch.cos(),
                cpitch.sin(),
                -cyaw.cos() * cpitch.cos(),
            )
            .normalize();
            (
                cpos,
                glam::camera::rh::view::look_at_mat4(cpos, cpos + fwd, Vec3::Y),
            )
        } else if let Some(shot) = chase_shot {
            (
                shot.position,
                glam::camera::rh::view::look_at_mat4(shot.position, shot.target, Vec3::Y),
            )
        } else if self.player.camera_mode == CameraMode::FirstPerson {
            (self.player.controller.eye_pos(), self.player.view_matrix())
        } else {
            let (p, v, _) = self.player.third_person_camera(&self.physics);
            (p, v)
        };

        // v0.2.14 gunship blend: lerp position and look direction from the
        // normal camera to the drone, so U entry and exit are one smooth move.
        if self.gunship.engaged() {
            let t = self.gunship.blend_smooth();
            let normal_inv = cam_view.inverse();
            let normal_fwd = normal_inv.transform_vector3(Vec3::NEG_Z).normalize();
            let drone_fwd = self.gunship.forward();
            let fwd = normal_fwd.lerp(drone_fwd, t).normalize_or_zero();
            cam_pos = cam_pos.lerp(self.gunship.camera(), t);
            if fwd.length_squared() > 0.5 {
                cam_view = glam::camera::rh::view::look_at_mat4(cam_pos, cam_pos + fwd, Vec3::Y);
            }
        }

        if let Some((_, elapsed, duration, _, _, _)) = self.vehicle_door_anim.as_mut() {
            *elapsed += frame_dt;
            if *elapsed >= *duration {
                self.vehicle_door_anim = None;
            }
        }
        let anim_dt = frame_dt.clamp(0.0005, 0.05);
        // Crowd animation LOD (v0.2.3): 0-32 m skins every frame, 32-75 m every
        // third frame staggered by NPC id, 75-135 m reuses the last skinned pose
        // (no CPU skinning) and beyond 135 m the character is not drawn.
        let anim_frame = (self.timestep.total_sim_time * 60.0) as u64;
        for (index, bot) in self.bots.iter_mut().enumerate() {
            let band = crate::character_rig::anim_lod_band(bot.pos.distance(cam_pos));
            if crate::character_rig::anim_lod_due(band, index as u32, anim_frame) {
                bot.step_animation(renderer, self.timestep.total_sim_time, anim_dt);
            }
        }
        for (id, remote) in self.remotes.iter_mut() {
            let band = crate::character_rig::anim_lod_band(remote.pos.distance(cam_pos));
            if crate::character_rig::anim_lod_due(band, *id, anim_frame) {
                remote.step_animation(renderer, self.timestep.total_sim_time, anim_dt);
            }
        }

        let mut world_draws = Vec::with_capacity(512);
        self.perf.stage_begin(Stage::CityChunks);
        map.append_world_draws(&self.destruction, &self.physics, &mut world_draws);
        let hero_draws = world_draws.len();
        // v0.2.3 C2 expansion city: 56 generated chunks (LOD0/LOD1 inside
        // 130 m, one HLOD draw per chunk beyond it). The four authored hero
        // chunks stay in `map` untouched.
        if let Some(city) = &self.city_map {
            city.append_world_draws(&mut world_draws);
        }
        // v0.2.7 W1 group toggles: draw-submission level, only when a group was
        // explicitly hidden on the command line.
        if let Some(overlay) = self.v027.as_ref()
            && !overlay.hide.is_empty()
            && let Some(city) = self.city_map.as_ref()
        {
            let dropped = crate::v027_overlay::filter_draws(&mut world_draws, city, overlay.hide);
            if self.warmup_frames <= 1 {
                println!(
                    "[v027-overlay] hid {dropped} city submissions for groups={}",
                    overlay
                        .hide
                        .hidden()
                        .iter()
                        .map(|group| group.id())
                        .collect::<Vec<_>>()
                        .join("+")
                );
            }
        }
        self.perf.stage_end();
        self.perf.set_gauge(
            Gauge::ChunksResident,
            self.city_map
                .as_ref()
                .map_or(0, |city| city.chunks.len() as u32),
        );
        let city_draws = world_draws.len() - hero_draws;
        // v0.2.3 drivable fleet + ambient traffic, culled to 180 m so the
        // expanded map keeps `visible_draws <= 650` from street level.
        let vehicle_light_budget = 8usize;
        let mut vehicle_lights: Vec<LocalLightGpu> = Vec::new();
        // The patrol car is uploaded through the police-asset path, not the
        // civilian `vehicle_sets` map; fall back to that set so the v0.2.14
        // gunship targets (and any spawned police hull) draw.
        // Flush queued soft-body vehicle deformation impacts (structure, car-vs-car,
        // gunfire/rockets) and upload only dirty dynamic vertex buffers.
        if !self.pending_vehicle_impacts.is_empty() {
            let pending = std::mem::take(&mut self.pending_vehicle_impacts);
            let police_patrol_set = self.police_vehicle_assets[0].as_ref();
            for (veh_id, hit_pos, push_dir, strength, radius) in pending {
                let Some(actor) = self.vehicles.actors.iter().find(|a| a.id == veh_id) else {
                    continue;
                };
                let Some(set) = self.vehicle_sets.get(&actor.kind).or(
                    if actor.kind == VehicleKind::PatrolCar {
                        police_patrol_set
                    } else {
                        None
                    },
                ) else {
                    continue;
                };
                let Some(kin) = actor.body_kinematics(&self.physics) else {
                    continue;
                };
                let model_pos = kin.pos - kin.up() * set.collision_center().y;
                self.vehicle_deform.apply_world_impact(
                    renderer,
                    veh_id,
                    set.graph(),
                    model_pos,
                    kin.rot,
                    hit_pos,
                    push_dir,
                    strength,
                    radius,
                );
            }
            self.vehicle_deform.flush_dirty(renderer);
        }
        let police_patrol_set = self.police_vehicle_assets[0].as_ref();
        for actor in &self.vehicles.actors {
            let set =
                self.vehicle_sets
                    .get(&actor.kind)
                    .or(if actor.kind == VehicleKind::PatrolCar {
                        police_patrol_set
                    } else {
                        None
                    });
            let Some(set) = set else {
                continue;
            };
            let Some(kin) = actor.body_kinematics(&self.physics) else {
                continue;
            };
            if kin.pos.distance(cam_pos) > 180.0 {
                continue;
            }
            // `kin.pos` is the collider centre while the GLB origin is the tyre
            // contact patch, so drop the model by the collider's model-space
            // height instead of adding the ride height twice.
            // `BodyKinematics` and the GLB assets both treat `-Z` as forward,
            // while `VehicleRenderSet` bakes a `PI` Y-flip for `+Z`-forward
            // lane/rules callers. Cancel that flip here so W drives forward,
            // headlights face the travel direction, and A/D match the front axle.
            let base = Mat4::from_translation(kin.pos - kin.up() * set.collision_center().y)
                * Mat4::from_quat(kin.rot)
                * Mat4::from_rotation_y(std::f32::consts::PI);
            let (door_open, body_rock) = if let Some((vid, elapsed, duration, is_exit, _, _)) =
                self.vehicle_door_anim
                && vid == actor.id
            {
                let u = (elapsed / duration.max(0.01)).clamp(0.0, 1.0);
                // Smooth GTA door choreography: open (0..0.28), hold (0.28..0.55), shut (0.55..1.0)
                let open = if u < 0.28 {
                    let t = u / 0.28;
                    t * t * (3.0 - 2.0 * t)
                } else if u < 0.55 {
                    1.0
                } else {
                    let t = (u - 0.55) / 0.45;
                    1.0 - t * t * (3.0 - 2.0 * t)
                };
                // Subtle weight-shift roll & dip as the player steps in/out (applies to all vehicles).
                let wave = (u * std::f32::consts::PI).sin();
                let rock = wave * if is_exit { -0.022 } else { 0.028 };
                (open, rock)
            } else if actor.occupant == Occupant::Empty && !actor.exploded {
                let dist = self.player.controller.pos.distance(kin.pos);
                // Slight ajar anticipation when standing right at the driver door.
                (((1.0 - (dist - 1.5) / 1.4).clamp(0.0, 1.0)) * 0.18, 0.0)
            } else {
                (0.0, 0.0)
            };
            let base = if body_rock.abs() > 1e-4 {
                base * Mat4::from_translation(Vec3::new(0.0, -body_rock.abs() * 1.4, 0.0))
                    * Mat4::from_rotation_z(body_rock)
            } else {
                base
            };
            let pose = crate::vehicle_glb::VehiclePose {
                steer: actor.wheels.steer,
                spin: actor.wheels.spin_angle[crate::vehicle_glb::WheelCorner::FrontLeft.index()],
                lod: u8::from(kin.pos.distance(cam_pos) > 80.0),
                beacon: if actor.siren_on && !actor.exploded {
                    crate::vehicles::VehicleActor::siren_beacon(self.vehicles.siren_clock)
                } else {
                    [0.0, 0.0]
                },
                lamps: if actor.lights_on && !actor.exploded {
                    1.0
                } else {
                    0.0
                },
                damage: (1.0 - actor.hp / actor.max_hp().max(1.0)).clamp(0.0, 1.0),
                exploded: actor.exploded,
                door_open,
            };
            set.append_draws_deformed(
                base,
                &pose,
                &actor.wheels.travel,
                self.vehicle_deform.mesh_overrides(actor.id),
                &mut world_draws,
            );
            if vehicle_lights.len() < vehicle_light_budget {
                set.append_lights(base, &pose, &mut vehicle_lights);
            }
        }
        if let (Some(net), Some(pool)) = (self.lane_network.as_ref(), self.ambient_traffic.as_ref())
        {
            for car in pool.vehicles() {
                let Some(set) = self.vehicle_sets.get(&ambient_vehicle_kind(car.archetype)) else {
                    continue;
                };
                let Some(position) = pool.vehicle_position(net, car) else {
                    continue;
                };
                let distance = position.distance(cam_pos);
                if distance > 180.0 {
                    continue;
                }
                let Some(lane) = net.lane(car.lane) else {
                    continue;
                };
                let tangent = (lane.end - lane.start).normalize_or_zero();
                let yaw = tangent.x.atan2(tangent.z);
                // Lane samples are already at ground level, matching the GLB's
                // contact-patch origin, so no collider-centre offset applies.
                let base = Mat4::from_translation(position) * Mat4::from_rotation_y(yaw);
                let pose = crate::vehicle_glb::VehiclePose {
                    steer: 0.0,
                    spin: (self.timestep.total_sim_time * car.speed_mps
                        / car.archetype.length_m().max(1.0))
                    .rem_euclid(std::f32::consts::TAU),
                    lod: u8::from(distance > 80.0),
                    beacon: [0.0, 0.0],
                    lamps: 1.0,
                    damage: 0.0,
                    exploded: false,
                    door_open: 0.0,
                };
                set.append_draws(base, &pose, &mut world_draws);
            }
        }
        if let Some(cyber) = self.cyber_vehicles.as_ref() {
            cyber.append_draws(cam_pos, &mut world_draws);
        }
        if let Some(subway) = self.subway.as_ref() {
            subway.append_draws(&mut world_draws);
        }
        let vehicle_draws = world_draws.len() - hero_draws - city_draws;
        // Phase 4b armoured van actor: body, cab, wheels and rear doors.
        if let Some(transport) = self.mode_state.gta().and_then(|gta| gta.transport()) {
            append_transport_draws(&map.assets, transport, &mut world_draws);
        }
        // Phase 5 police vehicles: node-aware GLB draws (wheel pivots, LOD0/LOD1)
        // plus the light bar / head lamp local lights.
        let mut police_lights: Vec<LocalLightGpu> = Vec::new();
        for actor in &self.police_vehicles {
            // V: while the dispatch owns a physical hull the registry actor
            // draws the only mesh. Drawing the rules pose as well puts two cars
            // in one place (one id, one mesh, one hull); keep only its lights.
            if actor
                .vehicle_id
                .is_some_and(|id| self.vehicles.actor(id).is_some())
            {
                if let Some(set) =
                    self.police_vehicle_assets[police_kind_index(actor.rules.kind)].as_ref()
                {
                    let base = Mat4::from_translation(Vec3::from(actor.rules.pos))
                        * Mat4::from_rotation_y(actor.rules.yaw);
                    let pose = crate::vehicle_glb::VehiclePose {
                        steer: actor.rules.steer,
                        spin: actor.rules.wheel_spin,
                        lod: 1,
                        beacon: actor.rules.beacon(),
                        lamps: if actor.rules.headlights { 1.0 } else { 0.0 },
                        damage: 0.0,
                        exploded: false,
                        door_open: 0.0,
                    };
                    set.append_lights(base, &pose, &mut police_lights);
                }
                continue;
            }
            let slot = police_kind_index(actor.rules.kind);
            let Some(set) = self.police_vehicle_assets[slot].as_ref() else {
                continue;
            };
            let position = Vec3::from(actor.rules.pos);
            let base = Mat4::from_translation(position) * Mat4::from_rotation_y(actor.rules.yaw);
            let pose = crate::vehicle_glb::VehiclePose {
                steer: actor.rules.steer,
                spin: actor.rules.wheel_spin,
                lod: u8::from(
                    cam_pos.distance(position) > crate::police_response::GTA_POLICE_LOD_DISTANCE,
                ),
                beacon: actor.rules.beacon(),
                lamps: if actor.rules.headlights { 1.0 } else { 0.0 },
                damage: 0.0,
                exploded: false,
                door_open: 0.0,
            };
            set.append_draws(base, &pose, &mut world_draws);
            set.append_lights(base, &pose, &mut police_lights);
        }
        let mut raid_lights: Vec<LocalLightGpu> = Vec::new();
        if let Some(raid) = &self.raid {
            for container in &raid.containers {
                let Some(anchor) = self.raid_container_anchors.get(container.anchor) else {
                    continue;
                };
                let (mat, tint) = match container.kind {
                    crate::modes::ContainerKind::TechCrate => {
                        (map.assets.mat_c4, Vec3::new(0.4, 0.95, 1.35))
                    }
                    crate::modes::ContainerKind::IntelBox => {
                        (map.assets.mat_flash, Vec3::new(1.3, 0.95, 0.45))
                    }
                    crate::modes::ContainerKind::FieldCache => {
                        (map.assets.mat_metal, Vec3::new(0.8, 0.85, 0.9))
                    }
                };
                let tint = if container.searched {
                    tint * 0.35
                } else {
                    tint
                };
                world_draws.push(DrawCmd {
                    mesh_id: map.assets.box_mesh,
                    material_id: mat,
                    model: Mat4::from_translation(*anchor + Vec3::Y * 0.28)
                        * Mat4::from_scale(Vec3::new(0.52, 0.52, 0.52)),
                    tint,
                    snow_weight: 0.0,
                    cast_shadow: true,
                });
            }
            let ex = &raid.extraction;
            let beacon = self.raid_extract_positions[ex.active];
            let open = ex.is_open();
            let beacon_tint = if open {
                Vec3::new(0.35, 1.7, 0.75)
            } else {
                Vec3::new(1.5, 0.85, 0.25)
            };
            world_draws.push(DrawCmd {
                mesh_id: map.assets.box_mesh,
                material_id: map.assets.mat_spark_dot,
                model: Mat4::from_translation(beacon + Vec3::Y * 1.5)
                    * Mat4::from_scale(Vec3::new(0.20, 3.0, 0.20)),
                tint: beacon_tint,
                snow_weight: -2.0,
                cast_shadow: false,
            });
            raid_lights.push(LocalLightGpu {
                pos_radius: [beacon.x, beacon.y + 1.4, beacon.z, 9.0],
                color_int: if open {
                    [0.25, 1.4, 0.55, 5.0]
                } else {
                    [1.2, 0.6, 0.15, 2.0]
                },
            });
        }
        if !self.net.as_ref().is_some_and(|n| n.connected) {
            for bot in &self.bots {
                if crate::character_rig::anim_lod_band(bot.pos.distance(cam_pos))
                    == crate::character_rig::AnimLodBand::Culled
                {
                    continue;
                }
                if self.screenshot_path.is_none()
                    || self.test_bullet_time
                    || self.raid.is_some()
                    || self.mode_state.mode() == GameMode::Gta
                {
                    bot.append_draws(&map.assets, self.player.bullet_time_blend, &mut world_draws);
                }
            }
        }
        for rp in self.remotes.values() {
            if crate::character_rig::anim_lod_band(rp.pos.distance(cam_pos))
                == crate::character_rig::AnimLodBand::Culled
            {
                continue;
            }
            rp.append_draws(&map.assets, self.player.bullet_time_blend, &mut world_draws);
        }
        self.ballistics
            .append_draws(&map.assets, cam_pos, &mut world_draws);
        self.explosives
            .append_draws(&map.assets, &self.physics, &mut world_draws);

        // v0.2.3 appearance: only palette-UV procedural rigs take the cached
        // palette material. Scanned GLB characters (the player roster, the GTA
        // NPCs) keep their authored base colour / normal / ORM set - the palette
        // atlas has a different UV layout and would scramble their texture.
        {
            let mut uploader =
                crate::character_custom::palette_baker::RendererTextureUploader::new(renderer);
            let app = self.player_appearance.sanitized();
            if let Some(rig) = self.character_rig.as_mut()
                && rig.uses_palette_uvs
            {
                rig.material_id = self.appearance_cache.material_for(&app, &mut uploader);
            }
            for bot in &mut self.bots {
                let app = appearance_for_seed(bot.id);
                if let Some(rig) = bot.rig.as_mut()
                    && rig.uses_palette_uvs
                {
                    rig.material_id = self.appearance_cache.material_for(&app, &mut uploader);
                }
            }
            for rp in self.remotes.values_mut() {
                let app = CharacterAppearance::from_net(rp.appearance.to_bytes()).sanitized();
                if let Some(rig) = rp.rig.as_mut()
                    && rig.uses_palette_uvs
                {
                    rig.material_id = self.appearance_cache.material_for(&app, &mut uploader);
                }
            }
        }
        if let Some(library) = &self.attachments {
            for bot in &self.bots {
                if !bot.alive {
                    continue;
                }
                let Some(rig) = &bot.rig else {
                    continue;
                };
                let app = appearance_for_seed(bot.id);
                let world = Mat4::from_translation(bot.pos)
                    * Mat4::from_rotation_y(bot.yaw + std::f32::consts::PI)
                    * Mat4::from_scale(Vec3::splat(bot.body_scale.max(0.1)));
                for attachment in library.draws(&app, rig, world).iter() {
                    world_draws.push(DrawCmd {
                        mesh_id: attachment.mesh_id,
                        material_id: attachment.material_id,
                        model: attachment.transform,
                        tint: bot.tint,
                        snow_weight: 0.0,
                        cast_shadow: true,
                    });
                }
            }
            for rp in self.remotes.values() {
                if rp.hp <= 0.0 {
                    continue;
                }
                let Some(rig) = &rp.rig else {
                    continue;
                };
                let app = CharacterAppearance::from_net(rp.appearance.to_bytes()).sanitized();
                let world = Mat4::from_translation(rp.pos) * Mat4::from_rotation_y(rp.body_yaw);
                for attachment in library.draws(&app, rig, world).iter() {
                    world_draws.push(DrawCmd {
                        mesh_id: attachment.mesh_id,
                        material_id: attachment.material_id,
                        model: attachment.transform,
                        tint: Vec3::ONE,
                        snow_weight: 0.0,
                        cast_shadow: true,
                    });
                }
            }
        }

        let mut player_shadow = None;
        // While driving the chassis is the avatar, except during the active
        // get-in / get-out door animation where the character ducks, steps,
        // and slides through the open doorway.
        let door_anim_active = self
            .vehicle_door_anim
            .filter(|(_, e, d, _, _, _)| *e < *d * 0.86);
        if third_person
            && self.player.hp > 0.0
            && (self.vehicles.driven.is_none() || door_anim_active.is_some())
        {
            if let Some(rig) = &mut self.character_rig {
                let w_kind = self.player.active_weapon().map(|w| w.kind);
                let cam_face_yaw = (-self.player.yaw.sin()).atan2(-self.player.yaw.cos());
                let aim_yaw_delta = (cam_face_yaw - self.player.body_yaw + std::f32::consts::PI)
                    .rem_euclid(std::f32::consts::TAU)
                    - std::f32::consts::PI;
                let mut crouch_t = if self.screenshot_pose == Some(ScreenshotPose::Crouch) {
                    1.0
                } else {
                    self.player.controller.crouch_t
                };
                let body_fwd =
                    Vec3::new(self.player.body_yaw.sin(), 0.0, self.player.body_yaw.cos());
                let (mut pose_vel, mut pose_aim) = match self.screenshot_pose {
                    Some(ScreenshotPose::Idle) | Some(ScreenshotPose::Crouch) => (Vec3::ZERO, 0.0),
                    Some(ScreenshotPose::Aim) => (Vec3::ZERO, 1.0),
                    Some(ScreenshotPose::Run) => (body_fwd * 4.8, 0.0),
                    Some(ScreenshotPose::Sprint) => (body_fwd * 7.6, 0.0),
                    None if self.vehicles.driven.is_some() => (Vec3::ZERO, 0.0),
                    None => (self.player.controller.vel, self.player.aim_blend),
                };
                let mut char_pos = self.player.controller.pos;
                let mut char_yaw = self.player.body_yaw;
                let mut door_lean = 0.0f32;
                let mut door_unarmed = false;
                if let Some((_, elapsed, duration, is_exit, start_pos, target_pos)) =
                    door_anim_active
                {
                    let u = (elapsed / duration.max(0.01)).clamp(0.0, 1.0);
                    let step_t = if is_exit {
                        ((u - 0.14) / 0.68).clamp(0.0, 1.0)
                    } else {
                        ((u - 0.08) / 0.72).clamp(0.0, 1.0)
                    };
                    let smooth = step_t * step_t * (3.0 - 2.0 * step_t);
                    char_pos = start_pos.lerp(target_pos, smooth);
                    let delta = target_pos - start_pos;
                    if delta.length_squared() > 0.01 {
                        char_yaw = delta.x.atan2(delta.z);
                        pose_vel = delta.normalize() * (2.6 * (1.0 - smooth));
                    }
                    // Duck into the doorway when entering; stand up smoothly when exiting.
                    crouch_t = if is_exit {
                        (1.0 - u * 1.35).clamp(0.0, 1.0)
                    } else {
                        (u * 1.45).clamp(0.0, 1.0)
                    };
                    door_lean =
                        (u * std::f32::consts::PI).sin() * if is_exit { 0.22 } else { 0.30 };
                    pose_aim = 0.0;
                    door_unarmed = true;
                }
                let anim = CharacterAnimState {
                    dt: (1.0 / 60.0) * (1.0 - 0.90 * self.player.bullet_time_blend),
                    time: self.sim_anim_time,
                    world_vel: pose_vel,
                    body_yaw: char_yaw,
                    body_yaw_vel: self.body_yaw_vel,
                    grounded: self.player.controller.grounded,
                    crouch_t,
                    pre_jump_t: self.player.controller.pre_jump_t,
                    vel_y: self.player.controller.vel.y,
                    aim_blend: pose_aim,
                    aim_pitch: self.player.pitch + self.player.recoil_pitch,
                    aim_yaw_delta,
                    recoil_kick: self.player.viewmodel_kick,
                    unarmed: w_kind.is_none() || door_unarmed,
                    holding_knife: matches!(w_kind, Some(WeaponKind::Knife)) && !door_unarmed,
                    holding_pistol: matches!(w_kind, Some(WeaponKind::Deagle)) && !door_unarmed,
                    holding_grenade: w_kind.is_some_and(|k| k.is_grenade()) && !door_unarmed,
                };
                rig.update_and_skin(renderer, &anim);

                let char_world = if door_lean.abs() > 1e-4 {
                    Mat4::from_translation(char_pos)
                        * Mat4::from_rotation_y(char_yaw)
                        * Mat4::from_rotation_x(door_lean)
                } else if self.player.bump_timer > 0.0 {
                    let t = (1.0 - self.player.bump_timer / 0.42).clamp(0.0, 1.0);
                    let wave = (t * std::f32::consts::PI).sin()
                        * (1.0 - t * 0.4)
                        * self.player.bump_strength;
                    let lean = 0.22 * wave;
                    Mat4::from_translation(self.player.controller.pos)
                        * Mat4::from_rotation_y(self.player.body_yaw)
                        * Mat4::from_rotation_x(lean * 0.7)
                        * Mat4::from_rotation_z(
                            lean * 0.9
                                * if self.player.bump_dir.x >= 0.0 {
                                    -1.0
                                } else {
                                    1.0
                                },
                        )
                } else {
                    Mat4::from_translation(self.player.controller.pos)
                        * Mat4::from_rotation_y(self.player.body_yaw)
                };
                player_shadow = Some(rig.shadow_proxies(char_world, self.player.controller.pos.y));
                world_draws.push(DrawCmd {
                    mesh_id: rig.mesh_id,
                    material_id: rig.material_id,
                    model: char_world,
                    tint: Vec3::ONE,
                    snow_weight: 0.0,
                    cast_shadow: true,
                });

                // v0.2.3 headwear / back-gear sockets ride the skinned bones.
                if let Some(library) = &self.attachments {
                    for attachment in library
                        .draws(&self.player_appearance, rig, char_world)
                        .iter()
                    {
                        world_draws.push(DrawCmd {
                            mesh_id: attachment.mesh_id,
                            material_id: attachment.material_id,
                            model: attachment.transform,
                            tint: Vec3::ONE,
                            snow_weight: 0.0,
                            cast_shadow: true,
                        });
                    }
                }

                if let Some(kind) = w_kind {
                    let (mesh_id, material_id) = weapon_mesh_and_mat(&map.assets, kind);
                    let w_mat = rig.weapon_hand_matrix(
                        char_world,
                        kind == WeaponKind::Knife,
                        kind == WeaponKind::Deagle,
                    );
                    self.player.last_hand_pos =
                        (w_mat * glam::Vec4::new(0.42, 0.0, 0.0, 1.0)).truncate();
                    world_draws.push(DrawCmd {
                        mesh_id,
                        material_id,
                        model: w_mat,
                        tint: Vec3::ONE,
                        snow_weight: 0.0,
                        cast_shadow: true,
                    });
                }
            }
        }

        let mut vm_draws = Vec::new();
        if !third_person && !self.no_hud && self.screenshot_path.is_none() {
            if let Some(w) = self.player.active_weapon() {
                if !self.player.scoped {
                    let (mesh_id, material_id) = weapon_mesh_and_mat(&map.assets, w.kind);
                    let model = viewmodel_matrix(
                        self.player.controller.eye_pos(),
                        self.player.yaw + self.player.recoil_yaw,
                        self.player.pitch + self.player.recoil_pitch,
                        self.player.viewmodel_kick,
                        self.player.walk_phase,
                        w.kind,
                    );
                    vm_draws.push(DrawCmd {
                        mesh_id,
                        material_id,
                        model,
                        tint: Vec3::ONE,
                        snow_weight: 0.0,
                        cast_shadow: false,
                    });
                }
            }
        }

        let mut lights: Vec<LocalLightGpu> = map.map_lamps.clone();
        // Apple Store Jiefangbei indoor LED lighting + GuoTai Mall entrance glow.
        if crate::city_chunks::geography_cq::active() {
            let ax = crate::city_chunks::geography_cq::APPLE_X;
            let az = crate::city_chunks::geography_cq::APPLE_Z;
            let deck = crate::city_chunks::geography_cq::chunk_ground_y(ax, az)
                .unwrap_or(crate::city_chunks::geography_cq::PLAZA_DECK_Y);
            let floor = deck + crate::city_chunks::geography_cq::APPLE_PLATFORM_RISE_M;
            let under_ceil = deck - 0.90;
            for &(ox, oz) in &[
                (-8.5f32, -5.0f32),
                (0.0, -5.0),
                (8.5, -5.0),
                (-8.5, 5.0),
                (0.0, 5.0),
                (8.5, 5.0),
            ] {
                lights.push(LocalLightGpu {
                    pos_radius: [ax + ox, under_ceil, az + oz, 16.0],
                    color_int: [0.96, 0.98, 1.0, 2.8],
                });
            }
            for k in 0..4 {
                let a = std::f32::consts::FRAC_PI_2 * k as f32;
                lights.push(LocalLightGpu {
                    pos_radius: [ax + a.cos() * 4.8, floor + 0.65, az + a.sin() * 4.8, 12.0],
                    color_int: [1.0, 0.95, 0.88, 2.1],
                });
            }
            // GuoTai Mall warm amber-gold entrance glow (Photo 2).
            lights.push(LocalLightGpu {
                pos_radius: [341.0, deck + 2.6, 672.5, 18.0],
                color_int: [1.0, 0.72, 0.24, 3.2],
            });
            lights.push(LocalLightGpu {
                pos_radius: [341.0, deck - 3.0, 667.0, 14.0],
                color_int: [1.0, 0.62, 0.20, 2.4],
            });
        }
        lights.extend(raid_lights);
        lights.extend(police_lights);
        lights.extend(vehicle_lights);
        if let Some(subway) = self.subway.as_ref() {
            subway.append_lights(cam_pos, &mut lights);
        }
        self.ballistics.append_lights(&mut lights);
        self.explosives.append_lights(&mut lights);

        self.occluders_scratch.clear();
        self.occluders_scratch.extend_from_slice(&map.static_aabbs);
        self.destruction
            .append_active_aabbs(&mut self.occluders_scratch);

        let cam = CameraParams {
            pos: cam_pos,
            view: cam_view,
            proj,
        };
        let indoor = map.is_indoor(cam.pos);
        // Tactical FX: the flashlight rides the camera; the laser endpoint comes from
        // the existing physics ray cast so the beam terminates on real geometry.
        let view_inv = cam_view.inverse();
        let cam_fwd = view_inv.transform_vector3(Vec3::NEG_Z).normalize();
        let cam_right = view_inv.transform_vector3(Vec3::X).normalize();
        let cam_up = view_inv.transform_vector3(Vec3::Y).normalize();
        // v0.2.7 W1 live reticle read-out. Development only: the overlay is opt-in,
        // and the read-out is rate-limited so a recording run stays readable.
        if let Some(overlay) = self.v027.as_ref()
            && overlay.pick
            && self.timestep.total_sim_time - self.v027_last_pick_s >= 1.0
        {
            self.v027_last_pick_s = self.timestep.total_sim_time;
            let fov_deg = 2.0 * (1.0 / proj.y_axis.y).atan().to_degrees();
            let yaw = (-cam_fwd.x).atan2(-cam_fwd.z);
            let pitch = cam_fwd.y.clamp(-1.0, 1.0).asin();
            crate::v027_overlay::tick(
                overlay,
                &mut self.v027_runtime,
                cam.pos,
                yaw,
                pitch,
                fov_deg,
            );
        }
        let spot = if self.flashlight_on {
            Some(SpotLight {
                pos: cam_pos - Vec3::Y * 0.10,
                dir: cam_fwd,
                color: Vec3::new(1.0, 0.93, 0.82),
                intensity: 7.5,
                range: 26.0,
                outer_cos: 0.86,
            })
        } else {
            None
        };
        let laser = match self.laser_mode {
            0 => None,
            mode => {
                let ir = mode == 2;
                // IR sights stay invisible unless the NVG overlay is active.
                let visible = !ir || self.view_mode == ViewMode::Nvg;
                // Ray goes down the crosshair from the eye; the emitter itself sits at a
                // gun-barrel offset and converges on the aim point, so the beam reads as
                // a slight diagonal from the camera instead of a single pixel.
                let len = engine_physics::cast_ray(&self.physics, cam_pos, cam_fwd, 90.0, true)
                    .map_or(90.0, |hit| (hit.pos - cam_pos).length());
                let start = cam_pos + cam_fwd * 0.45 + cam_right * 0.17 - cam_up * 0.13;
                Some(LaserSight {
                    start,
                    end: cam_pos + cam_fwd * len,
                    intensity: if visible { 1.0 } else { 0.0 },
                    ir,
                })
            }
        };
        let frame = FrameParams {
            time: self.timestep.total_sim_time,
            dt: 1.0 / 60.0,
            flash_alpha: self.player.flash_alpha,
            damage_vignette: self.player.damage_vignette,
            indoor_factor: indoor,
            bullet_time: self.player.bullet_time_blend,
            player_shadow,
            fx: FrameFx {
                spot,
                laser,
                view_mode: self.view_mode,
            },
        };

        let prop_markers: Vec<(Vec3, String, bool)> = self
            .mode_state
            .gta()
            .map(|gta| {
                self.gta_prop_sites
                    .iter()
                    .filter(|site| self.player.controller.pos.distance(site.pos) <= 22.0)
                    .map(|site| {
                        let prop = gta.prop(site.id);
                        let status = match prop {
                            Some(prop) if prop.disabled => "DISABLED",
                            Some(prop) if prop.robbed => "EMPTY",
                            _ if site.kind.is_lootable() => "LOOT",
                            _ if site.kind == RobberyPropKind::BribeTerminal => "BRIBE",
                            _ => "LIVE",
                        };
                        (
                            site.pos + Vec3::Y * (site.mount_height + 0.6),
                            format!("{} {}", site.kind.label(), status),
                            prop.is_some_and(|prop| prop.disabled),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let gang_markers: Vec<(Vec3, String, bool)> = self
            .mode_state
            .gta()
            .map(|gta| {
                let mut seen = Vec::new();
                let mut markers = Vec::new();
                for tracked in &self.gta_gang_bots {
                    if seen.contains(&tracked.cohort_id) {
                        continue;
                    }
                    let Some(cohort) = gta.cohort(tracked.cohort_id) else {
                        continue;
                    };
                    let Some(bot) = self.bots.get(tracked.bot_index) else {
                        continue;
                    };
                    if !bot.alive || self.player.controller.pos.distance(bot.pos) > 20.0 {
                        continue;
                    }
                    seen.push(tracked.cohort_id);
                    markers.push((
                        bot.pos + Vec3::Y * 2.15,
                        format!(
                            "{}  {}/{}",
                            tracked.faction.label(),
                            cohort.alive,
                            cohort.size
                        ),
                        cohort.aggro,
                    ));
                }
                markers
            })
            .unwrap_or_default();
        let hold_progress = self.gta_hold.as_ref().map(HoldTimer::progress);
        let radio_track = self.audio.radio_track_title().map(str::to_owned);
        let gta_hud = self.mode_state.gta().map(|gta| hud_view::GtaHudState {
            state: gta,
            journal_open: self.gta_journal_open,
            journal_index: self.gta_journal_index,
            prompt: self.gta_prompt.clone(),
            hold_progress,
            mission_target: gta
                .active_mission()
                .and_then(|mission| gta_objective_anchor(mission.id, mission.objective)),
            pulse_time: self.sim_anim_time,
            radio_track: radio_track.as_deref(),
            radio_paused: self.audio.radio_paused(),
            prop_markers: &prop_markers,
            gang_markers: &gang_markers,
            view_proj: proj * cam_view,
            player_pos: self.player.controller.pos,
        });
        let mode_hud = hud_view::ModeHudState {
            mode: self.mode_state.mode(),
            hunt: self.mode_state.hunt(),
            gunrace: self.mode_state.gunrace(),
            siege: self.mode_state.siege(),
            gta: gta_hud,
        };

        // Reference-space UI layout: physical pixels / DPI, scaled from the
        // 1920x1080 design and clamped 0.6..2.0. `auto` follows the window.
        let layout = UiLayout::new(
            renderer.ctx.size.0,
            renderer.ctx.size.1,
            renderer.ctx.dpi_scale,
            self.settings.ui_scale,
        );

        // v0.2.3 minimap icons: player, police, objective, extraction, fixers
        // and every nearby vehicle.
        let mut minimap_icons: Vec<engine_render::MinimapIcon> = Vec::with_capacity(32);
        let mut push_icon = |kind: engine_render::MinimapIconKind, pos: Vec3, yaw: f32| {
            minimap_icons.push(engine_render::MinimapIcon {
                kind,
                pos: glam::Vec2::new(pos.x, pos.z),
                yaw,
            });
        };
        push_icon(
            engine_render::MinimapIconKind::Player,
            self.player.controller.pos,
            self.player.body_yaw,
        );
        for actor in &self.police_vehicles {
            push_icon(
                engine_render::MinimapIconKind::Police,
                Vec3::from(actor.rules.pos),
                actor.rules.yaw,
            );
        }
        for actor in &self.vehicles.actors {
            if let Some(kin) = actor.body_kinematics(&self.physics) {
                push_icon(
                    engine_render::MinimapIconKind::Vehicle,
                    kin.pos,
                    kin.rot.to_euler(glam::EulerRot::YXZ).0,
                );
            }
        }
        if let Some(gta) = self.mode_state.gta() {
            if let Some(target) = gta
                .active_mission()
                .and_then(|mission| gta_objective_anchor(mission.id, mission.objective))
            {
                push_icon(engine_render::MinimapIconKind::Objective, target, 0.0);
            }
        }
        for fixer in crate::map_hk_cyberpunk::v022_gta_anchors::fixers() {
            push_icon(engine_render::MinimapIconKind::Fixer, fixer.anchor.pos, 0.0);
        }
        if let Some(extraction) = crate::map_hk_cyberpunk::extraction_anchors()
            .get(self.raid.as_ref().map_or(0, |raid| raid.extraction.active))
        {
            push_icon(
                engine_render::MinimapIconKind::Extraction,
                extraction.pos,
                0.0,
            );
        }
        let minimap_pose = engine_render::MinimapPose {
            position: glam::Vec2::new(self.player.controller.pos.x, self.player.controller.pos.z),
            yaw: self.player.body_yaw,
        };
        let minimap_view = if self.minimap_full {
            let full = crate::minimap_data::city_bounds();
            let zoom = self.map_zoom.clamp(1.0, 10.0);
            let half = glam::Vec2::new(full.width(), full.height()) * (0.5 / zoom);
            let player_xz =
                glam::Vec2::new(self.player.controller.pos.x, self.player.controller.pos.z);
            let mut center = player_xz + self.map_pan_offset;
            let min_c = full.min + half;
            let max_c = full.max - half;
            if min_c.x <= max_c.x {
                center.x = center.x.clamp(min_c.x, max_c.x);
            } else {
                center.x = (full.min.x + full.max.x) * 0.5;
            }
            if min_c.y <= max_c.y {
                center.y = center.y.clamp(min_c.y, max_c.y);
            } else {
                center.y = (full.min.y + full.max.y) * 0.5;
            }
            engine_render::MinimapView::Fixed(engine_render::MinimapBounds::new(
                center - half,
                center + half,
            ))
        } else {
            engine_render::MinimapView::Follow
        };
        // Vehicle readout: speed / hull while driving, `[F] DRIVE` while on foot.
        let drive_prompt =
            if self.mode_state.mode() == GameMode::Gta && self.vehicles.driven.is_none() {
                self.vehicles
                    .drive_prompt(&self.physics, self.player.controller.pos)
            } else {
                None
            };
        let driven_vehicle = self.vehicles.driven.and_then(|id| {
            self.vehicles.actor(id).map(|actor| {
                let speed = actor.last_speed.abs() * 3.6;
                (actor.kind.label(), speed, actor.hp, actor.max_hp())
            })
        });
        let vehicle_hud = driven_vehicle.map(|(name, speed, hp, max_hp)| hud_view::VehicleHud {
            driving: true,
            name,
            speed_kmh: speed,
            hp,
            max_hp,
            prompt: None,
        });
        let vehicle_hud = vehicle_hud.or_else(|| {
            drive_prompt.as_ref().map(|prompt| hud_view::VehicleHud {
                driving: false,
                name: prompt.kind.label(),
                speed_kmh: 0.0,
                hp: 0.0,
                max_hp: 0.0,
                prompt: Some(prompt.prompt.as_str()),
            })
        });

        if self.no_hud || (self.screenshot_path.is_some() && !self.screenshot_hud) {
            renderer.hud.clear();
        } else if self.pause_open {
            hud_view::build_pause_menu(
                &mut renderer.hud,
                &layout,
                &self.pause_menu,
                &self.settings,
            );
        } else if self.menu.is_open() {
            hud_view::build_splash_menu(
                &mut renderer.hud,
                &layout,
                &self.menu,
                &self.settings,
                Some(&self.player_appearance),
            );
        } else if self.inventory.is_open() {
            // v0.2.13 item 3: the wearable panel replaces the combat HUD while it
            // is open, drawn with the same HUD primitives as the pause overlay.
            hud_view::build_inventory(&mut renderer.hud, &layout, &self.inventory);
        } else {
            // Host hook (v0.2.12 §8.1): deck height let the current-street
            // tracker separate a stacked crossing.
            self.minimap_renderer
                .set_player_height(Some(self.player.controller.pos.y));
            let minimap_hud = hud_view::MinimapHud {
                renderer: &mut self.minimap_renderer,
                data: if self.minimap_full {
                    &self.minimap_overview
                } else {
                    &self.minimap_data
                },
                pose: minimap_pose,
                view: minimap_view,
                icons: &minimap_icons,
                current_district: crate::minimap_data::current_district_label(
                    self.player.controller.pos,
                ),
            };
            hud_view::build_hud(
                &mut renderer.hud,
                &layout,
                &self.player,
                &self.bots,
                &self.match_state,
                &self.explosives,
                renderer.weather.time_of_day,
                renderer.weather.snow_intensity,
                renderer.post.fxaa_enabled,
                renderer.post.retro_enabled(),
                self.input.cursor_locked || self.screenshot_path.is_some(),
                &mode_hud,
                &hud_view::LobbyHudState {
                    open: self.lobby_open,
                    focus_code: self.lobby_focus_code,
                    username: &self.lobby_username,
                    lobby_code: &self.lobby_code,
                    selected_char: self.selected_char,
                    connected: self.net.as_ref().is_some_and(|n| n.connected),
                    status: &self.lobby_status,
                    remotes: &self.remotes,
                    view_proj: proj * cam_view,
                    lobby_mode: self.lobby_mode,
                    lobby_raid: self.lobby_raid,
                    mode: self.net_mode.as_ref(),
                    mode_state: self.net_mode_state.as_ref(),
                    my_id: self.net.as_ref().map_or(0, |n| n.my_id),
                    appearance: Some(&self.player_appearance),
                },
                self.raid.as_ref(),
                self.raid_stash_credits,
                self.audio.acoustic_zone().label(),
                hud_view::HudExtras {
                    minimap: Some(minimap_hud),
                    vehicle: vehicle_hud,
                    appearance: Some(&self.player_appearance),
                    assets_fallback: self.assets_fallback,
                    gunship: self.gunship.engaged(),
                },
            );
            // v0.2.14 gunship overlay: only drawn when Play owns the frame
            // (never leaks over lobby, full map, pause, splash, or inventory).
            let owner = ui::presentation::HudOwner::resolve(
                self.pause_open,
                self.menu.is_open(),
                self.inventory.is_open(),
                self.lobby_open,
                self.minimap_full,
            );
            if owner.allows_world_overlays() {
                crate::gunship::draw_hud(
                    &mut renderer.hud,
                    &layout,
                    &self.gunship,
                    proj * cam_view,
                );
            }

            // v0.2.13 W7: debug building-number layer. It rides the same HUD
            // batch and text path as the markers above; the list is built on
            // the first enabled frame, so the off state allocates nothing.
            if self.building_labels_on {
                let labels = self.building_labels.get_or_insert_with(|| {
                    let labels = crate::city_chunks::building_labels::collect_active();
                    crate::city_chunks::building_labels::log_list(&labels);
                    labels
                });
                let camera = crate::city_chunks::building_labels::LabelCamera {
                    eye: cam_pos,
                    forward: cam_fwd,
                    view_proj: proj * cam_view,
                };
                crate::city_chunks::building_labels::draw(
                    &mut renderer.hud,
                    &layout,
                    labels,
                    &camera,
                    true,
                );
            }
        }

        if self.font_diag {
            let cjk = renderer.hud.font_has_cjk();
            let missing = renderer.hud.font_missing_count();
            hud_view::build_font_diag(&mut renderer.hud, &layout, cjk, missing);
        }

        if let Some(ref out_path) = self.screenshot_path {
            self.warmup_frames += 1;
            if self.test_tracer {
                // Hold the trigger so the captured frame always has a round in
                // flight with its trail.
                self.queued_fire_click = true;
            }
            if self.test_shatter && self.warmup_frames == 2 {
                // Fire direct bursts + an HE blast against hero car rear/window/roof, asphalt & road barrier
                self.physics.step();
                let shots = [
                    (
                        Vec3::new(-1.0, 1.4, -12.0),
                        Vec3::new(0.45, -0.10, 0.88),
                        95.0,
                        0.45,
                    ),
                    (
                        Vec3::new(0.8, 1.3, -12.0),
                        Vec3::new(0.08, -0.14, 0.98),
                        80.0,
                        0.45,
                    ),
                    (
                        Vec3::new(3.8, 1.2, -10.5),
                        Vec3::new(-0.85, -0.10, 0.52),
                        110.0,
                        0.50,
                    ),
                    (
                        Vec3::new(0.0, 2.0, -2.0),
                        Vec3::new(0.18, -0.35, 0.92),
                        120.0,
                        0.55,
                    ),
                    (
                        Vec3::new(-4.0, 1.4, -13.0),
                        Vec3::new(-0.98, 0.05, 0.15),
                        110.0,
                        0.55,
                    ),
                ];
                for (orig, dir, dmg, rad) in shots {
                    let d = dir.normalize();
                    if let Some(hit) = engine_physics::cast_ray(&self.physics, orig, d, 25.0, true)
                    {
                        if hit.tag.kind
                            == engine_physics::world::ColliderKind::DestructibleWorldBatch
                        {
                            self.destruction.damage_mesh_batch(
                                &mut self.physics,
                                hit.tag.id,
                                hit.pos,
                                hit.normal,
                                rad,
                                dmg,
                                4.0,
                                d,
                            );
                        }
                    }
                }
                self.destruction.apply_explosion(
                    &mut self.physics,
                    Vec3::new(1.2, 0.55, -8.2),
                    3.6,
                    135.0,
                );
                while self.destruction.mesh_batches.iter().any(|b| b.dirty_mesh) {
                    map_de_snow::sync_dirty_voxel_meshes(renderer, &mut self.destruction);
                }
            }
            if self.test_shatter
                && self.warmup_frames == 2
                && crate::city_chunks::geography_cq::active()
            {
                // Second city: the CBD has no authored target coordinates, so the
                // burst follows whatever facade the capture camera framed.
                cq_capture_burst(
                    &mut self.physics,
                    &mut self.destruction,
                    renderer,
                    cam_pos,
                    cam_fwd,
                );
            }
            if self.test_shatter && self.warmup_frames == 14 {
                // Spawn light pistol/rifle hits for fake-3D parallax bullet holes + active glow-dot sparks
                for &(pos, nrm, mat) in &[
                    (
                        Vec3::new(-0.2, 0.04, -10.4),
                        Vec3::Y,
                        engine_core::MaterialKind::Concrete,
                    ),
                    (
                        Vec3::new(0.15, 0.04, -10.1),
                        Vec3::Y,
                        engine_core::MaterialKind::Concrete,
                    ),
                    (
                        Vec3::new(-0.45, 0.04, -10.7),
                        Vec3::Y,
                        engine_core::MaterialKind::Concrete,
                    ),
                    (
                        Vec3::new(0.60, 0.62, -9.9),
                        Vec3::new(0.0, 0.25, -0.97),
                        engine_core::MaterialKind::Metal,
                    ),
                ] {
                    self.ballistics.spawn_bullet_hole(pos, nrm, mat, 0.14);
                    self.ballistics
                        .spawn_sparks(pos + nrm * 0.04, Vec3::new(2.0, 1.5, 0.55), 10);
                }
            }
            if self.test_bullet_time && self.warmup_frames == 2 {
                if let Some(b0) = self.bots.get_mut(0) {
                    b0.pos = Vec3::new(-1.5, 0.2, -33.5);
                    b0.yaw = 0.25;
                    b0.sync_colliders(&mut self.physics);
                }
                if let Some(b1) = self.bots.get_mut(1) {
                    b1.pos = Vec3::new(2.0, 0.2, -32.0);
                    b1.yaw = -0.3;
                    b1.sync_colliders(&mut self.physics);
                }
            }
            if self.test_bullet_time && self.warmup_frames == 6 {
                self.ballistics.spawn_bullet(
                    Vec3::new(-0.3, 1.48, -40.5),
                    Vec3::new(-0.15, -0.01, 1.0).normalize(),
                    WeaponKind::Ak47,
                    true,
                );
                self.ballistics.spawn_bullet(
                    Vec3::new(0.4, 1.42, -39.5),
                    Vec3::new(0.18, 0.0, 1.0).normalize(),
                    WeaponKind::Ak47,
                    true,
                );
            }
            let needed = if let Some(override_frames) = self.warmup_override {
                override_frames
            } else if self.screenshot_pose.is_some()
                || self.test_shatter
                || self.test_bullet_time
                || self.test_tracer
            {
                18
            } else {
                4
            };
            if self.warmup_frames >= needed {
                renderer.capture_frame_png(
                    &cam,
                    &frame,
                    &self.occluders_scratch,
                    &lights,
                    &world_draws,
                    &vm_draws,
                    std::path::Path::new(out_path),
                );
                // v0.2.7 W1: write the matched owner/albedo/edge passes and the
                // capture manifest for this exact frame. The engine PNG above is
                // the beauty slot; all passes share this pose.
                if let Some(overlay) = self.v027.as_ref()
                    && let Some(capture_dir) = overlay.capture_dir.as_ref()
                {
                    let fov_deg = 2.0 * (1.0 / proj.y_axis.y).atan().to_degrees();
                    let yaw = (-cam_fwd.x).atan2(-cam_fwd.z);
                    let pitch = cam_fwd.y.clamp(-1.0, 1.0).asin();
                    if let Err(err) = crate::v027_overlay::gpu_capture(
                        overlay,
                        &mut self.v027_runtime,
                        cam_pos,
                        yaw,
                        pitch,
                        fov_deg,
                        Some(std::path::Path::new(out_path)),
                        capture_dir,
                    ) {
                        eprintln!("[v027-overlay] {err}");
                    }
                }
                // Draw-call proxy for automated quality captures.
                println!("[font] {}", renderer.hud.font_report());
                println!(
                    "[capture-look] tod={:.2} grade={} saturation={:.2} fog={:?} sun_dir={:?}",
                    renderer.weather.time_of_day,
                    engine_render::grade_preset_label(renderer.weather.time_of_day),
                    engine_render::GRADE_SATURATION,
                    renderer.weather.evaluate_fog(),
                    renderer.weather.evaluate_daylight().0,
                );
                println!(
                    "[capture-stats] quality={} hud_verts={}/{} font_missing={} world_draws={} visible_draws={} shadow_draws={} viewmodel_draws={} ambient={} fleet={}",
                    self.settings.quality.label(),
                    renderer.hud.vertex_count(),
                    renderer.hud.max_verts(),
                    renderer.hud.font_missing_count(),
                    renderer.stats.world_draws,
                    renderer.stats.visible_draws,
                    renderer.stats.shadow_draws,
                    renderer.stats.viewmodel_draws,
                    self.ambient_traffic
                        .as_ref()
                        .map_or(0, |pool| pool.vehicles().len()),
                    self.vehicles.actors.len(),
                );
                // Per-frame cost evidence for the performance pass: LOD-resolved
                // triangles, instanced draw calls and the CPU draw-list build time.
                println!(
                    "[capture-perf] frame_tris={} shadow_tris={} draw_batches={} shadow_batches={} cull_ms={:.3}",
                    renderer.stats.frame_tris,
                    renderer.stats.shadow_tris,
                    renderer.stats.draw_batches,
                    renderer.stats.shadow_batches,
                    renderer.stats.cull_ms,
                );
                println!(
                    "[capture-budget] hero_draws={hero_draws} city_draws={city_draws} fleet_traffic_draws={vehicle_draws} world_draws={} visible_draws={}",
                    renderer.stats.world_draws, renderer.stats.visible_draws
                );
                println!(
                    "[capture-hero] static_boxes={} prop_visuals={} voxel_walls={} fracture_props={} mesh_batches={}",
                    map.static_boxes.len(),
                    map.prop_visuals.len(),
                    self.destruction.voxel_walls.len(),
                    self.destruction.fracture_props.len(),
                    self.destruction.mesh_batches.len(),
                );
                println!(
                    "[capture-cam] cam={:?} player={:?} driven={:?} car={:?}",
                    cam_pos,
                    self.player.controller.pos,
                    self.vehicles.driven,
                    self.vehicles
                        .driven
                        .and_then(|id| self.vehicles.actor(id))
                        .and_then(|actor| actor.body_kinematics(&self.physics))
                        .map(|kin| kin.pos),
                );
                return true;
            }
        }
        self.perf.stage_begin(Stage::RenderSubmit);
        renderer.render_frame(
            &cam,
            &frame,
            &self.occluders_scratch,
            &lights,
            &world_draws,
            &vm_draws,
        );
        self.perf.stage_end();
        self.last_draw_counts = (renderer.stats.world_draws, renderer.stats.visible_draws);
        self.perf
            .set_gauge(Gauge::WorldDraws, renderer.stats.world_draws as u32);
        self.perf
            .set_gauge(Gauge::VisibleDraws, renderer.stats.visible_draws as u32);
        self.perf.set_gauge(
            Gauge::ParticlesAlive,
            renderer.weather.active_particles() as u32,
        );
        // Streaming/upload work is the difference since the previous frame.
        let uploads = renderer.residency.uploads_total;
        let evictions = renderer.residency.evictions_total;
        self.perf.add(
            Counter::ResidencyUploads,
            uploads.saturating_sub(self.last_residency_uploads) as u64,
        );
        self.perf.add(
            Counter::ResidencyEvictions,
            evictions.saturating_sub(self.last_residency_evictions) as u64,
        );
        self.last_residency_uploads = uploads;
        self.last_residency_evictions = evictions;
        false
    }

    // ------------------------------------------------------------------
    // v0.2.4 E: in-game Hammer-style editor
    // ------------------------------------------------------------------

    /// Opens the flat editor against the committed city documents.
    fn open_editor(&mut self) -> Result<(), String> {
        let Some(renderer) = self.renderer.as_mut() else {
            return Err("renderer is not ready".into());
        };
        let paths = crate::editor::runtime::EditorPaths::resolve(self.editor_output.clone());
        let cohorts = crate::editor::runtime::cohort_sources();
        let mut editor = crate::editor::runtime::EditorRuntime::load_with_selector(
            paths,
            &cohorts,
            Some(&self.district_selector),
        )?;

        // The flat path has its own material list; one neutral material plus a
        // per-draw tint covers every proxy colour without touching the game's
        // PBR materials.
        if self.editor_mesh == usize::MAX {
            let device = &renderer.ctx.device;
            if let Some(flat) = renderer.flat.as_mut() {
                self.editor_material =
                    flat.add_material(device, engine_render::FlatMaterial::default());
            }
            let mesh = engine_render::GpuMesh::unit_box(device, glam::Vec2::splat(2.0));
            self.editor_mesh = renderer.add_mesh(mesh);
        }
        renderer.request_flat_editor(true);

        if let Some(focus) = self.editor_focus.clone() {
            editor.focus_on(&focus);
        } else if let Some((pos, yaw, pitch)) = self.cam_override {
            editor.camera.pos = pos;
            editor.camera.yaw = yaw;
            editor.camera.pitch = pitch;
        }
        println!(
            "[editor] opened {} entities revision={} patch={} mesh={} material={}",
            editor.world.entities().count(),
            editor.world.revision,
            editor.paths.patch.display(),
            self.editor_mesh,
            self.editor_material,
        );
        if let Some(reason) = &editor.patch_rejected {
            println!("[editor] WARN {reason}");
        }
        self.editor = Some(editor);
        self.toggle_cursor_lock(true);
        Ok(())
    }

    /// Leaves the editor without discarding unsaved in-memory edits.
    /// Opens the Chongqing CBD textured Hammer-style editor against live `chongqing_cbd` map files.
    fn open_cq_editor(&mut self) -> Result<(), String> {
        let Some(renderer) = self.renderer.as_mut() else {
            return Err("renderer is not ready".into());
        };
        let mut editor = crate::editor::cq_editor::CqEditorRuntime::load()?;
        if self.editor_mesh == usize::MAX {
            let device = &renderer.ctx.device;
            if let Some(flat) = renderer.flat.as_mut() {
                self.editor_material =
                    flat.add_material(device, engine_render::FlatMaterial::default());
            }
            let mesh = engine_render::GpuMesh::unit_box(device, glam::Vec2::splat(2.0));
            self.editor_mesh = renderer.add_mesh(mesh);
        }
        // Keep the real PBR textured CQ buildings and ground rendered!
        renderer.request_flat_editor(false);
        self.audio.radio_pause();
        if let Some((pos, yaw, pitch)) = self.cam_override {
            editor.camera.pos = pos;
            editor.camera.yaw = yaw;
            editor.camera.pitch = pitch;
        }
        println!(
            "[editor-cq] opened {} entities (textured Hammer mode, music muted) overrides={} lots={} gen_rs={}",
            editor.entities.len(),
            editor.overrides_path.display(),
            editor.lots_path.display(),
            editor.gen_rs_path.display(),
        );
        self.cq_editor = Some(editor);
        self.cq_editor_rmb = false;
        // Free cursor by default for Hammer-style toolbar & direct map clicking.
        self.toggle_cursor_lock(false);
        Ok(())
    }

    fn close_editor(&mut self) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.request_flat_editor(false);
        }
        if let Some(editor) = self.editor.as_mut() {
            editor.active = false;
        }
        if let Some(editor) = self.cq_editor.as_mut() {
            editor.active = false;
        }
        self.cq_editor_rmb = false;
        self.cq_editor_pan = false;
        self.cq_drag_handle = None;
        self.toggle_cursor_lock(true);
        println!("[editor] closed (HDR game path restored)");
    }

    fn editor_is_active(&self) -> bool {
        self.editor.as_ref().is_some_and(|editor| editor.active)
            || self.cq_editor.as_ref().is_some_and(|editor| editor.active)
    }

    /// F1: enters the editor when `--editor` launched the process, otherwise
    /// keeps the documented in-game sky hotkey.
    fn editor_toggle(&mut self) {
        if self.editor_is_active() {
            self.close_editor();
            return;
        }
        if self.cq_editor.is_some() {
            if let Some(editor) = self.cq_editor.as_mut() {
                editor.active = true;
            }
            if let Some(renderer) = self.renderer.as_mut() {
                renderer.request_flat_editor(false);
            }
            if !self.audio.radio_paused() {
                self.audio.radio_toggle_pause();
            }
            self.cq_editor_rmb = false;
            self.toggle_cursor_lock(false);
            return;
        }
        if self.cq_editor_requested {
            if let Err(err) = self.open_cq_editor() {
                eprintln!("[editor-cq] cannot open: {err}");
            }
            return;
        }
        if self.editor.is_some() {
            if let Some(editor) = self.editor.as_mut() {
                editor.active = true;
            }
            if let Some(renderer) = self.renderer.as_mut() {
                renderer.request_flat_editor(true);
            }
            self.toggle_cursor_lock(true);
            return;
        }
        if !self.editor_requested {
            return;
        }
        if let Err(err) = self.open_editor() {
            eprintln!("[editor] cannot open: {err}");
        }
    }

    fn draw_editor_frame(&mut self, frame_dt: f32) -> bool {
        if self.cq_editor.as_ref().is_some_and(|e| e.active) {
            return self.draw_cq_editor_frame(frame_dt);
        }
        let (Some(renderer), Some(editor)) = (self.renderer.as_mut(), self.editor.as_mut()) else {
            return false;
        };
        if !editor.active {
            return false;
        }
        let dt = frame_dt.clamp(0.0, 0.1);
        let (dx, dy) = self.input.mouse_delta;
        if dx != 0.0 || dy != 0.0 {
            editor.camera.look(dx, dy);
        }
        let axis = |positive: bool, negative: bool| {
            if positive {
                1.0
            } else if negative {
                -1.0
            } else {
                0.0
            }
        };
        let forward = axis(
            self.input.is_key_down(KeyCode::KeyW),
            self.input.is_key_down(KeyCode::KeyS),
        );
        let right = axis(
            self.input.is_key_down(KeyCode::KeyD),
            self.input.is_key_down(KeyCode::KeyA),
        );
        let up = axis(
            self.input.is_key_down(KeyCode::Space),
            self.input.is_key_down(KeyCode::KeyC),
        );
        let fast = self.input.is_key_down(KeyCode::ShiftLeft)
            || self.input.is_key_down(KeyCode::ShiftRight);
        editor.camera.fly(forward, right, up, dt, fast);

        let (w, h) = renderer.render_size();
        let aspect = w as f32 / h.max(1) as f32;
        let (view, proj) = editor.camera.view_proj(aspect);
        let cam = CameraParams {
            pos: editor.camera.pos,
            view,
            proj,
        };
        let draws = editor.draws(self.editor_mesh, self.editor_material);
        renderer.set_flat_overlays(editor.overlays());

        // Inspector HUD: the flat path owns the frame, and the F pass draws the
        // same 2D HUD after it.
        renderer.hud.clear();
        let layout = UiLayout::new(w, h, renderer.ctx.dpi_scale, self.settings.ui_scale);
        let lines = editor.hud_lines();
        let px = layout.px(13.0);
        let line_h = (px * 1.45).round();
        let panel_x = layout.px(10.0);
        let panel_y = layout.px(10.0);
        let padding = layout.px(10.0);
        let panel_w = (w as f32 - panel_x * 2.0).min(layout.px(900.0));
        // Wrap to the panel instead of letting long help lines run off-screen.
        let max_chars = (((panel_w - padding * 2.0) / (px * 0.62)).floor() as usize).max(32);
        let mut wrapped: Vec<String> = Vec::new();
        for line in &lines {
            wrapped.extend(wrap_editor_line(line, max_chars));
        }
        let panel_h = line_h * wrapped.len() as f32 + layout.px(16.0);
        renderer
            .hud
            .push_rect(panel_x, panel_y, panel_w, panel_h, [0.03, 0.04, 0.05, 0.82]);
        for (index, line) in wrapped.iter().enumerate() {
            let color = if index == 0 {
                [1.0, 0.82, 0.35, 1.0]
            } else if line.starts_with("status:") {
                [0.55, 0.9, 1.0, 1.0]
            } else {
                [0.86, 0.9, 0.94, 1.0]
            };
            renderer.hud.push_text(
                panel_x + padding,
                panel_y + layout.px(8.0) + index as f32 * line_h,
                px,
                line,
                color,
            );
        }
        // Crosshair for the screen-centre picking ray.
        let (cx, cy) = (w as f32 * 0.5, h as f32 * 0.5);
        renderer
            .hud
            .push_rect(cx - 6.0, cy - 0.75, 12.0, 1.5, [1.0, 0.85, 0.3, 0.9]);
        renderer
            .hud
            .push_rect(cx - 0.75, cy - 6.0, 1.5, 12.0, [1.0, 0.85, 0.3, 0.9]);

        let frame = FrameParams {
            time: self.timestep.total_sim_time,
            dt: frame_dt,
            flash_alpha: 0.0,
            damage_vignette: 0.0,
            indoor_factor: 0.0,
            bullet_time: 0.0,
            player_shadow: None,
            fx: FrameFx::default(),
        };
        if let Some(path) = self.screenshot_path.clone() {
            self.warmup_frames += 1;
            if self.warmup_frames >= 3 {
                renderer.capture_frame_png(
                    &cam,
                    &frame,
                    &[],
                    &[],
                    &draws,
                    &[],
                    std::path::Path::new(&path),
                );
                println!(
                    "[editor-capture] entities={} draws={} selection={:?} revision={}",
                    editor.world.entities().count(),
                    draws.len(),
                    editor.selection,
                    editor.world.revision,
                );
                return true;
            }
        }
        renderer.render_frame(&cam, &frame, &[], &[], &draws, &[]);
        self.last_draw_counts = (renderer.stats.world_draws, renderer.stats.visible_draws);
        false
    }

    fn apply_cq_toolbar_action(&mut self, action: crate::editor::cq_editor::ToolbarAction) {
        use crate::editor::cq_editor::ToolbarAction;
        if matches!(action, ToolbarAction::ExitToGame) {
            self.close_editor();
            return;
        }
        let Some(editor) = self.cq_editor.as_mut() else {
            return;
        };
        let step = editor.snap_meters.max(1.0);
        match action {
            ToolbarAction::ToolSelect => editor.set_select_tool(),
            ToolbarAction::ToolKind(k) => editor.set_place_kind(k),
            ToolbarAction::PrevPreset => editor.cycle_palette_prev(),
            ToolbarAction::NextPreset => editor.cycle_palette(),
            ToolbarAction::ToggleSnap => {
                if editor.snap_meters > 0.0 {
                    editor.snap_meters = 0.0;
                    editor.snap_yaw = 0.0;
                    editor.poke_status("snap OFF");
                } else {
                    editor.snap_meters = crate::editor::runtime::SNAP_METERS;
                    editor.snap_yaw = crate::editor::runtime::SNAP_YAW;
                    editor.poke_status("snap 0.5 m / 15 deg");
                }
            }
            ToolbarAction::ToggleOrtho => {
                editor.camera.ortho = !editor.camera.ortho;
                editor.poke_status(if editor.camera.ortho {
                    "top-down ortho view"
                } else {
                    "perspective fly view"
                });
            }
            ToolbarAction::Undo => {
                editor.undo();
            }
            ToolbarAction::Redo => {
                editor.redo();
            }
            ToolbarAction::Save => match editor.save_all() {
                Ok(msg) => println!("[editor-cq] {msg}"),
                Err(err) => {
                    eprintln!("[editor-cq] save failed: {err}");
                    editor.poke_status(format!("save FAILED: {err}"));
                }
            },
            ToolbarAction::ExitToGame => {}
            ToolbarAction::NudgeXNeg => {
                let right = Vec3::new(editor.camera.yaw.cos(), 0.0, -editor.camera.yaw.sin());
                editor.nudge_selected(-right * step);
            }
            ToolbarAction::NudgeXPos => {
                let right = Vec3::new(editor.camera.yaw.cos(), 0.0, -editor.camera.yaw.sin());
                editor.nudge_selected(right * step);
            }
            ToolbarAction::NudgeYUp => {
                editor.nudge_selected(Vec3::Y * step);
            }
            ToolbarAction::NudgeYDown => {
                editor.nudge_selected(Vec3::NEG_Y * step);
            }
            ToolbarAction::RotNeg => {
                editor.rotate_selected(-crate::editor::runtime::SNAP_YAW);
            }
            ToolbarAction::RotPos => {
                editor.rotate_selected(crate::editor::runtime::SNAP_YAW);
            }
            ToolbarAction::ScaleUp => {
                editor.scale_selected(1.15);
            }
            ToolbarAction::ScaleDown => {
                editor.scale_selected(1.0 / 1.15);
            }
            ToolbarAction::Delete => {
                editor.delete_selected();
            }
        }
    }

    fn draw_cq_editor_frame(&mut self, frame_dt: f32) -> bool {
        let (Some(renderer), Some(editor)) = (self.renderer.as_mut(), self.cq_editor.as_mut())
        else {
            return false;
        };
        if !editor.active {
            return false;
        }
        let dt = frame_dt.clamp(0.0, 0.1);
        // Hammer-style camera: hold RMB to mouselook!
        if self.cq_editor_rmb {
            let (dx, dy) = self.input.mouse_delta;
            if dx != 0.0 || dy != 0.0 {
                editor.camera.look(dx, dy);
            }
        }
        let axis = |positive: bool, negative: bool| {
            if positive {
                1.0
            } else if negative {
                -1.0
            } else {
                0.0
            }
        };
        let forward = axis(
            self.input.is_key_down(KeyCode::KeyW),
            self.input.is_key_down(KeyCode::KeyS),
        );
        let right = axis(
            self.input.is_key_down(KeyCode::KeyD),
            self.input.is_key_down(KeyCode::KeyA),
        );
        let up = axis(
            self.input.is_key_down(KeyCode::Space) || self.input.is_key_down(KeyCode::KeyE),
            self.input.is_key_down(KeyCode::KeyC) || self.input.is_key_down(KeyCode::KeyQ),
        );
        let fast = self.input.is_key_down(KeyCode::ShiftLeft)
            || self.input.is_key_down(KeyCode::ShiftRight);
        editor.camera.fly(forward, right, up, dt, fast);

        let (w, h) = renderer.render_size();
        let aspect = w as f32 / h.max(1) as f32;
        let (view, proj) = editor.camera.view_proj(aspect);
        let cam = CameraParams {
            pos: editor.camera.pos,
            view,
            proj,
        };

        // Render the REAL textured CQ world (buildings, roads, ground, facades, monument, Hongyadong)!
        let mut world_draws = Vec::with_capacity(2048);
        if let Some(map) = self.map.as_ref() {
            map.append_world_draws(&self.destruction, &self.physics, &mut world_draws);
        }
        if let Some(city) = &self.city_map {
            city.append_world_draws(&mut world_draws);
        }
        // Layer crisp colored marker overlays for placed props, spawns, ground sculpts, heroes
        world_draws.extend(editor.textured_overlay_draws(self.editor_mesh, self.editor_material));

        // Transform the REAL textured 3D building/landmark meshes LIVE when an entity moves/rotates!
        let moved: Vec<(Vec3, f32, Vec3, Vec3, f32, Mat4)> = editor
            .entities
            .values()
            .filter(|e| {
                (e.pos - e.orig_pos).length_squared() > 1e-4 || (e.yaw - e.orig_yaw).abs() > 1e-4
            })
            .map(|e| {
                let d_yaw = e.yaw - e.orig_yaw;
                let t_delta = Mat4::from_translation(e.pos)
                    * Mat4::from_rotation_y(d_yaw)
                    * Mat4::from_translation(-e.orig_pos);
                (e.orig_pos, e.orig_yaw, e.orig_size, e.pos, e.yaw, t_delta)
            })
            .collect();
        if !moved.is_empty() {
            for draw in &mut world_draws {
                if draw.mesh_id == self.editor_mesh {
                    continue;
                }
                let Some(mesh) = renderer.meshes.get(draw.mesh_id) else {
                    continue;
                };
                // Skip huge city ground/road slabs — only move actual building & landmark pieces.
                if mesh.bound_radius > 95.0 {
                    continue;
                }
                let bc = mesh.bound_center;
                for (orig_pos, orig_yaw, orig_size, _, _, t_delta) in &moved {
                    let (sy, cy) = orig_yaw.sin_cos();
                    let rx = Vec3::new(cy, 0.0, sy);
                    let rz = Vec3::new(-sy, 0.0, cy);
                    let rel = bc - *orig_pos;
                    let lx = rel.dot(rx).abs();
                    let lz = rel.dot(rz).abs();
                    let pad = 6.0;
                    if lx <= orig_size.x.max(4.0) * 0.5 + pad
                        && lz <= orig_size.z.max(4.0) * 0.5 + pad
                        && rel.y >= -12.0
                        && rel.y <= orig_size.y.max(8.0) + 18.0
                    {
                        draw.model = *t_delta * draw.model;
                        break;
                    }
                }
            }
        }

        // Build Hammer-style clickable top toolbar & bottom inspector bar
        renderer.hud.clear();
        let layout = UiLayout::new(w, h, renderer.ctx.dpi_scale, self.settings.ui_scale);
        let px = |v: f32| layout.px(v);
        let font_px = px(12.5);
        let sx = w as f32 / renderer.ctx.size.0.max(1) as f32;
        let sy = h as f32 / renderer.ctx.size.1.max(1) as f32;
        let (mx, my) = (self.cursor_px.0 * sx, self.cursor_px.1 * sy);

        // Highlight hovered or actively dragged gizmo handle!
        let active_handle = self
            .cq_drag_handle
            .or_else(|| editor.hit_gizmo_handle((mx, my), w as f32, h as f32));

        // Draw crisp 3D selection gizmo (outer wireframe box + RGB 3-axis mover + X/Y circular rotators)
        // FIRST so top/bottom toolbar panels stay cleanly layered on top of it!
        if let Some(ent) = editor.selected() {
            let vp = proj * view;
            let project = |wp: Vec3| -> Option<(f32, f32)> {
                let clip = vp * glam::Vec4::new(wp.x, wp.y, wp.z, 1.0);
                if clip.w <= 0.1 {
                    return None;
                }
                let ndc = clip.truncate() / clip.w;
                Some((
                    (ndc.x * 0.5 + 0.5) * w as f32,
                    (0.5 - ndc.y * 0.5) * h as f32,
                ))
            };
            let draw_seg = |hud: &mut engine_render::hud::Hud2d,
                            a: Vec3,
                            b: Vec3,
                            thick: f32,
                            col: [f32; 4]| {
                if let (Some((x0, y0)), Some((x1, y1))) = (project(a), project(b)) {
                    hud.push_line(x0, y0, x1, y1, thick, col);
                }
            };

            // 1. Outer oriented wireframe bounding box (12 edges)
            let c = crate::editor::cq_editor::CqEditorRuntime::obb_corners(ent);
            let wire_col = [1.0, 0.88, 0.16, 0.96];
            let edges: [(usize, usize); 12] = [
                (0, 1),
                (1, 2),
                (2, 3),
                (3, 0),
                (4, 5),
                (5, 6),
                (6, 7),
                (7, 4),
                (0, 4),
                (1, 5),
                (2, 6),
                (3, 7),
            ];
            for (i0, i1) in edges {
                draw_seg(&mut renderer.hud, c[i0], c[i1], px(2.0), wire_col);
            }

            // 2. RGB 3-axis mover arrows originating at entity center
            let gizmo_origin = (c[0] + c[6]) * 0.5;
            let dist = (gizmo_origin - editor.camera.pos).length().max(10.0);
            let axis_len = (dist * 0.18).clamp(8.0, 32.0);
            let head_len = axis_len * 0.22;
            let head_w = axis_len * 0.08;
            let hi = [1.0, 0.96, 0.42, 1.0];
            let axes = [
                (
                    Vec3::X,
                    Vec3::Y,
                    [1.0, 0.22, 0.20, 1.0],
                    "X",
                    crate::editor::cq_editor::GizmoHandle::MoveX,
                ),
                (
                    Vec3::Y,
                    Vec3::X,
                    [0.22, 0.96, 0.36, 1.0],
                    "Y",
                    crate::editor::cq_editor::GizmoHandle::MoveY,
                ),
                (
                    Vec3::Z,
                    Vec3::Y,
                    [0.24, 0.58, 1.0, 1.0],
                    "Z",
                    crate::editor::cq_editor::GizmoHandle::MoveZ,
                ),
            ];
            for (dir, perp, base_col, lbl, handle) in axes {
                let hot = active_handle == Some(handle);
                let col = if hot { hi } else { base_col };
                let th = if hot { px(5.0) } else { px(3.4) };
                let tip = gizmo_origin + dir * axis_len;
                draw_seg(&mut renderer.hud, gizmo_origin, tip, th, col);
                let back = tip - dir * head_len;
                draw_seg(&mut renderer.hud, tip, back + perp * head_w, th * 0.8, col);
                draw_seg(&mut renderer.hud, tip, back - perp * head_w, th * 0.8, col);
                if let Some((lx, ly)) = project(tip + dir * (axis_len * 0.14)) {
                    renderer
                        .hud
                        .push_text(lx - px(4.0), ly - px(6.0), px(12.5), lbl, col);
                }
            }

            // 3. Circular rotator rings on X (YZ plane, red) and Y (XZ plane, green) axes only
            let ring_r = axis_len * 0.72;
            let segs = 36usize;
            let rx_hot = active_handle == Some(crate::editor::cq_editor::GizmoHandle::RotX);
            let ry_hot = active_handle == Some(crate::editor::cq_editor::GizmoHandle::RotY);
            let rx_col = if rx_hot { hi } else { [1.0, 0.25, 0.22, 0.85] };
            let ry_col = if ry_hot { hi } else { [0.22, 0.96, 0.36, 0.95] };
            let rx_th = if rx_hot { px(4.0) } else { px(2.2) };
            let ry_th = if ry_hot { px(4.4) } else { px(2.6) };
            for i in 0..segs {
                let a0 = (i as f32 / segs as f32) * std::f32::consts::TAU;
                let a1 = ((i + 1) as f32 / segs as f32) * std::f32::consts::TAU;
                let (s0, c0) = a0.sin_cos();
                let (s1, c1) = a1.sin_cos();
                // X-axis circular rotator (YZ plane)
                let x0 = gizmo_origin + Vec3::new(0.0, s0 * ring_r, c0 * ring_r);
                let x1 = gizmo_origin + Vec3::new(0.0, s1 * ring_r, c1 * ring_r);
                draw_seg(&mut renderer.hud, x0, x1, rx_th, rx_col);
                // Y-axis circular rotator (XZ plane / yaw)
                let y0 = gizmo_origin + Vec3::new(c0 * ring_r, 0.0, s0 * ring_r);
                let y1 = gizmo_origin + Vec3::new(c1 * ring_r, 0.0, s1 * ring_r);
                draw_seg(&mut renderer.hud, y0, y1, ry_th, ry_col);
            }
        }

        // Top toolbar background strip
        let bar_h = px(44.0);
        renderer
            .hud
            .push_rect(0.0, 0.0, w as f32, bar_h, [0.06, 0.07, 0.09, 0.92]);
        renderer
            .hud
            .push_rect(0.0, bar_h - 1.0, w as f32, 1.0, [0.35, 0.38, 0.44, 0.85]);

        let buttons = editor.toolbar_buttons(w as f32, px);
        for btn in &buttons {
            let hover = btn.hit(mx, my);
            let bg = if btn.active {
                [0.88, 0.62, 0.14, 0.96]
            } else if hover {
                [0.24, 0.28, 0.34, 0.95]
            } else {
                [0.13, 0.15, 0.19, 0.92]
            };
            let fg = if btn.active {
                [0.05, 0.05, 0.06, 1.0]
            } else {
                [0.92, 0.94, 0.96, 1.0]
            };
            renderer.hud.push_rect(btn.x, btn.y, btn.w, btn.h, bg);
            renderer
                .hud
                .push_text(btn.x + px(7.0), btn.y + px(7.0), font_px, btn.label, fg);
        }
        // Preset readout right below the top bar
        let preset_txt = format!(
            "preset: {} | RMB look | MMB/Space+LMB pan | Scroll zoom | Drag RGB arrows/rings | F5 save | F1 play",
            editor.current_preset(),
        );
        renderer
            .hud
            .push_rect(0.0, bar_h, w as f32, px(22.0), [0.05, 0.06, 0.08, 0.72]);
        renderer.hud.push_text(
            px(10.0),
            bar_h + px(4.0),
            px(11.5),
            &preset_txt,
            [0.82, 0.87, 0.94, 0.95],
        );

        // Bottom inspector bar
        let foot_h = px(66.0);
        let foot_y = h as f32 - foot_h;
        renderer
            .hud
            .push_rect(0.0, foot_y, w as f32, foot_h, [0.06, 0.07, 0.09, 0.90]);
        renderer
            .hud
            .push_rect(0.0, foot_y, w as f32, 1.0, [0.35, 0.38, 0.44, 0.85]);

        let info_line = if let Some(ent) = editor.selected() {
            format!(
                "SELECTED: {}  [{}]  {}  pos=({:.1}, {:.1}, {:.1})  yaw={:.0}deg  size=({:.1}, {:.1}, {:.1})   |   {}",
                ent.id,
                ent.kind.label(),
                ent.preset,
                ent.pos.x,
                ent.pos.y,
                ent.pos.z,
                ent.yaw.to_degrees(),
                ent.size.x,
                ent.size.y,
                ent.size.z,
                if editor.dirty { "*UNSAVED*" } else { "saved" },
            )
        } else {
            format!(
                "NO SELECTION ({} entities, {})  —  click any building/prop/spawn or pick a tool above",
                editor.entities.len(),
                if editor.dirty { "*UNSAVED*" } else { "saved" },
            )
        };
        renderer.hud.push_text(
            px(10.0),
            foot_y + px(7.0),
            px(12.0),
            &info_line,
            [1.0, 0.90, 0.45, 1.0],
        );

        let ibtns = editor.inspector_buttons(h as f32, px);
        for btn in &ibtns {
            let hover = btn.hit(mx, my);
            let is_del = matches!(btn.action, crate::editor::cq_editor::ToolbarAction::Delete);
            let bg = if is_del {
                if hover {
                    [0.85, 0.24, 0.22, 0.95]
                } else {
                    [0.52, 0.16, 0.15, 0.92]
                }
            } else if hover {
                [0.24, 0.28, 0.34, 0.95]
            } else {
                [0.14, 0.16, 0.20, 0.92]
            };
            renderer.hud.push_rect(btn.x, btn.y, btn.w, btn.h, bg);
            renderer.hud.push_text(
                btn.x + px(6.0),
                btn.y + px(6.0),
                px(11.5),
                btn.label,
                [0.94, 0.95, 0.97, 1.0],
            );
        }

        let frame = FrameParams {
            time: self.timestep.total_sim_time,
            dt: frame_dt,
            flash_alpha: 0.0,
            damage_vignette: 0.0,
            indoor_factor: 0.0,
            bullet_time: 0.0,
            player_shadow: None,
            fx: FrameFx::default(),
        };
        if let Some(path) = self.screenshot_path.clone() {
            self.warmup_frames += 1;
            if self.warmup_frames >= 6 {
                renderer.capture_frame_png(
                    &cam,
                    &frame,
                    &self.occluders_scratch,
                    &[],
                    &world_draws,
                    &[],
                    std::path::Path::new(&path),
                );
                println!(
                    "[editor-cq-capture] textured_draws={} entities={} sel={:?}",
                    world_draws.len(),
                    editor.entities.len(),
                    editor.selection,
                );
                return true;
            }
        }
        renderer.render_frame(
            &cam,
            &frame,
            &self.occluders_scratch,
            &[],
            &world_draws,
            &[],
        );
        self.last_draw_counts = (renderer.stats.world_draws, renderer.stats.visible_draws);
        false
    }

    fn handle_cq_editor_key(&mut self, code: KeyCode) {
        if matches!(code, KeyCode::F1 | KeyCode::Escape) && self.cq_editor_requested {
            self.close_editor();
            return;
        }
        let ctrl = self.input.is_key_down(KeyCode::ControlLeft)
            || self.input.is_key_down(KeyCode::ControlRight)
            || self.input.is_key_down(KeyCode::SuperLeft)
            || self.input.is_key_down(KeyCode::SuperRight);
        let Some(editor) = self.cq_editor.as_mut() else {
            return;
        };
        let step = editor.snap_meters.max(1.0);
        match code {
            KeyCode::KeyV => editor.set_select_tool(),
            KeyCode::Digit1 => {
                editor.set_place_kind(crate::editor::cq_editor::CqEditKind::Building)
            }
            KeyCode::Digit2 => {
                editor.set_place_kind(crate::editor::cq_editor::CqEditKind::GroundHeight)
            }
            KeyCode::Digit3 => editor.set_place_kind(crate::editor::cq_editor::CqEditKind::Prop),
            KeyCode::Digit4 => {
                editor.set_place_kind(crate::editor::cq_editor::CqEditKind::VehicleSpawn)
            }
            KeyCode::Digit5 => {
                editor.set_place_kind(crate::editor::cq_editor::CqEditKind::CharacterSpawn)
            }
            KeyCode::Digit6 => {
                editor.set_place_kind(crate::editor::cq_editor::CqEditKind::CustomHero)
            }
            KeyCode::KeyX => editor.cycle_palette(),
            KeyCode::KeyG => {
                if editor.snap_meters > 0.0 {
                    editor.snap_meters = 0.0;
                    editor.snap_yaw = 0.0;
                    editor.poke_status("grid snap OFF");
                } else {
                    editor.snap_meters = crate::editor::runtime::SNAP_METERS;
                    editor.snap_yaw = crate::editor::runtime::SNAP_YAW;
                    editor.poke_status("grid snap ON (0.5 m / 15 deg)");
                }
            }
            KeyCode::KeyO => {
                editor.camera.ortho = !editor.camera.ortho;
                editor.poke_status(if editor.camera.ortho {
                    "top-down orthographic"
                } else {
                    "perspective fly"
                });
            }
            KeyCode::Tab => {
                editor.select_next();
            }
            KeyCode::Delete | KeyCode::Backspace => {
                editor.delete_selected();
            }
            KeyCode::F5 => match editor.save_all() {
                Ok(msg) => println!("[editor-cq] {msg}"),
                Err(err) => {
                    eprintln!("[editor-cq] save failed: {err}");
                    editor.poke_status(format!("save FAILED: {err}"));
                }
            },
            KeyCode::KeyS if ctrl => match editor.save_all() {
                Ok(msg) => println!("[editor-cq] {msg}"),
                Err(err) => {
                    eprintln!("[editor-cq] save failed: {err}");
                    editor.poke_status(format!("save FAILED: {err}"));
                }
            },
            KeyCode::F6 => match crate::editor::cq_editor::CqEditorRuntime::load() {
                Ok(fresh) => {
                    *editor = fresh;
                    editor.poke_status("reloaded from disk");
                }
                Err(err) => editor.poke_status(format!("reload FAILED: {err}")),
            },
            KeyCode::KeyZ if ctrl => {
                editor.undo();
            }
            KeyCode::KeyY if ctrl => {
                editor.redo();
            }
            KeyCode::ArrowUp => {
                let forward = Vec3::new(-editor.camera.yaw.sin(), 0.0, -editor.camera.yaw.cos());
                editor.nudge_selected(forward * step);
            }
            KeyCode::ArrowDown => {
                let forward = Vec3::new(-editor.camera.yaw.sin(), 0.0, -editor.camera.yaw.cos());
                editor.nudge_selected(-forward * step);
            }
            KeyCode::ArrowRight => {
                let right = Vec3::new(editor.camera.yaw.cos(), 0.0, -editor.camera.yaw.sin());
                editor.nudge_selected(right * step);
            }
            KeyCode::ArrowLeft => {
                let right = Vec3::new(editor.camera.yaw.cos(), 0.0, -editor.camera.yaw.sin());
                editor.nudge_selected(-right * step);
            }
            KeyCode::PageUp => {
                editor.nudge_selected(Vec3::Y * step);
            }
            KeyCode::PageDown => {
                editor.nudge_selected(Vec3::NEG_Y * step);
            }
            KeyCode::BracketRight => {
                editor.rotate_selected(crate::editor::runtime::SNAP_YAW);
            }
            KeyCode::BracketLeft => {
                editor.rotate_selected(-crate::editor::runtime::SNAP_YAW);
            }
            KeyCode::Equal => {
                editor.scale_selected(1.15);
            }
            KeyCode::Minus => {
                editor.scale_selected(1.0 / 1.15);
            }
            _ => {}
        }
    }

    fn handle_editor_key(&mut self, code: KeyCode) {
        if self.cq_editor.as_ref().is_some_and(|e| e.active) {
            self.handle_cq_editor_key(code);
            return;
        }
        if matches!(code, KeyCode::F1 | KeyCode::Escape) && self.editor_requested {
            self.close_editor();
            return;
        }
        let aspect = self
            .renderer
            .as_ref()
            .map(|renderer| {
                let (w, h) = renderer.render_size();
                w as f32 / h.max(1) as f32
            })
            .unwrap_or(1.0);
        let ctrl = self.input.is_key_down(KeyCode::ControlLeft)
            || self.input.is_key_down(KeyCode::ControlRight);
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        match code {
            KeyCode::KeyG => {
                if editor.snap_meters > 0.0 {
                    editor.snap_meters = 0.0;
                    editor.snap_yaw = 0.0;
                } else {
                    editor.snap_meters = crate::editor::runtime::SNAP_METERS;
                    editor.snap_yaw = crate::editor::runtime::SNAP_YAW;
                }
                editor.poke_status("grid snap toggled");
            }
            KeyCode::KeyO => {
                editor.camera.ortho = !editor.camera.ortho;
                editor.poke_status(if editor.camera.ortho {
                    "top-down orthographic"
                } else {
                    "perspective fly"
                });
            }
            KeyCode::Tab => {
                editor.select_next();
            }
            KeyCode::KeyP => {
                editor.place_under_crosshair(aspect);
            }
            KeyCode::Delete | KeyCode::Backspace => {
                editor.delete_selected();
            }
            KeyCode::KeyX => editor.cycle_palette(),
            KeyCode::Digit1 => editor.set_place_kind(crate::editor::EntityKind::Building),
            KeyCode::Digit2 => editor.set_place_kind(crate::editor::EntityKind::Walkway),
            KeyCode::Digit3 => editor.set_place_kind(crate::editor::EntityKind::Roadway),
            KeyCode::Digit4 => editor.set_place_kind(crate::editor::EntityKind::ParkedCar),
            KeyCode::Digit5 => editor.set_place_kind(crate::editor::EntityKind::CohortAnchor),
            KeyCode::F5 => {
                let report = editor.save_and_regenerate();
                println!("[editor] save+regen: {}", report.lines.join(" | "));
            }
            KeyCode::F6 => {
                if let Err(err) = editor.reload() {
                    editor.poke_status(&format!("reload failed: {err}"));
                }
            }
            KeyCode::F8 => {
                let report = editor.regenerate();
                println!("[editor] regen: {}", report.lines.join(" | "));
            }
            KeyCode::KeyZ if ctrl => {
                editor.undo();
            }
            KeyCode::KeyY if ctrl => {
                editor.redo();
            }
            KeyCode::KeyW if ctrl => {
                let forward = Vec3::new(-editor.camera.yaw.sin(), 0.0, -editor.camera.yaw.cos());
                editor.nudge_selected(forward * editor.snap_meters.max(0.5));
            }
            KeyCode::KeyS if ctrl => {
                let forward = Vec3::new(-editor.camera.yaw.sin(), 0.0, -editor.camera.yaw.cos());
                editor.nudge_selected(-forward * editor.snap_meters.max(0.5));
            }
            KeyCode::KeyD if ctrl => {
                let right = Vec3::new(editor.camera.yaw.cos(), 0.0, -editor.camera.yaw.sin());
                editor.nudge_selected(right * editor.snap_meters.max(0.5));
            }
            KeyCode::KeyA if ctrl => {
                let right = Vec3::new(editor.camera.yaw.cos(), 0.0, -editor.camera.yaw.sin());
                editor.nudge_selected(-right * editor.snap_meters.max(0.5));
            }
            KeyCode::KeyE if ctrl => {
                editor.nudge_selected(Vec3::Y * editor.snap_meters.max(0.5));
            }
            KeyCode::KeyQ if ctrl => {
                editor.nudge_selected(Vec3::NEG_Y * editor.snap_meters.max(0.5));
            }
            KeyCode::KeyR if ctrl => {
                editor.rotate_selected(crate::editor::runtime::SNAP_YAW);
            }
            KeyCode::KeyF if ctrl => {
                editor.rotate_selected(-crate::editor::runtime::SNAP_YAW);
            }
            KeyCode::Equal if ctrl => {
                editor.scale_selected(1.1);
            }
            KeyCode::Minus if ctrl => {
                editor.scale_selected(1.0 / 1.1);
            }
            _ => {}
        }
    }
}

impl ApplicationHandler for GameApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("GTCSA — Cyberpunk Third-Person Tactical Shooter (Rust + wgpu)")
            .with_window_icon(crate::icon_assets::window_icon());
        // Screenshot captures may ask for a specific physical resolution so the
        // HUD layout can be exercised at 720p/1080p/1440p/ultrawide/4K.
        let attrs = match self.screenshot_size {
            Some((width, height)) => {
                attrs.with_inner_size(winit::dpi::PhysicalSize::new(width, height))
            }
            None => attrs.with_inner_size(winit::dpi::LogicalSize::new(1280, 720)),
        };
        let win = Arc::new(event_loop.create_window(attrs).expect("create window"));
        let mut ctx = RenderContext::new(win.clone(), self.render_options);
        if let Some(dpi) = self.ui_dpi {
            ctx.dpi_scale = dpi;
        }
        let mut renderer = Renderer::new_with_quality(ctx, self.quality_preset);
        if self.retro {
            renderer.set_retro(true);
            println!("[retro] 480x270 point-sampled 256-colour path enabled (--retro)");
        }
        println!("[font] {}", renderer.hud.font_report());
        if self.no_postfx {
            renderer.post.grade_enabled = false;
            renderer.post.streak_strength = 0.0;
            renderer.post.grain_strength = 0.0;
        }
        let map = load_initial_map(
            &mut renderer,
            &mut self.physics,
            &mut self.destruction,
            &mut self.match_state,
        );
        if crate::city_chunks::geography_cq::active() {
            // v0.2.20 (W2): keep the first ~45 m crisp (combat readability), push the
            // humid river-basin mist out to a 170-420 m mid/far band, and cool the
            // street reflection card toward slate-blue so glass picks up cool sky.
            // v0.2.21: max_mix eased 0.66 -> 0.58 for clearer long sightlines.
            renderer.set_atmosphere(engine_render::AtmosphereSettings {
                band_edges_m: [45.0, 170.0, 420.0],
                max_mix: 0.58,
            });
            let cq_faces = [
                Vec3::new(0.40, 0.46, 0.53),
                Vec3::new(0.38, 0.44, 0.51),
                Vec3::new(0.62, 0.71, 0.82),
                Vec3::new(0.26, 0.25, 0.23),
                Vec3::new(0.42, 0.47, 0.53),
                Vec3::new(0.39, 0.44, 0.50),
            ];
            renderer.set_street_env_card(Some(StreetEnvCard::new(cq_faces, 0.90)));
        }
        // Map load picks its own hour (pre-sunset 17:48); the debug override wins after it.
        if let Some(tod) = self.tod_override {
            renderer.weather.time_of_day = tod;
            // apply_settings_to_scene re-syncs from settings every frame, so the
            // explicit capture --tod must update settings as well (v0.2.20 W0).
            self.settings.time_of_day = tod;
        }
        if let Some(mode) = self.weather_override {
            renderer.weather.set_mode(mode);
        }
        // Workstream I capture hooks. They are capture-only, so the shipped
        // adaptive exposure, district grade and analytic sky reflection stay
        // untouched during play, and they never reach the flat editor path.
        if self.screenshot_path.is_some() && !self.editor_requested && !self.cq_editor_requested {
            if let Some(exposure) = self.exposure_lock_debug {
                renderer.set_exposure_lock(Some(exposure));
                println!("[capture] exposure lock {exposure:.2}");
            }
            if let Some(view) = self.debug_view_debug {
                renderer.set_debug_view(view);
                println!("[capture] debug view {view:?}");
            }
            if self.neutral_grade_debug {
                renderer.set_scene_grading(false);
                println!("[capture] scene grading off (neutral shot)");
            }
            if let Some(card) = self.street_env_card_debug {
                let baked = card.card();
                renderer.set_street_env_card(baked);
                println!(
                    "[capture] street env card {}",
                    if baked.is_some() { "warm" } else { "off" }
                );
            }
        }
        let sul_path = crate::runtime_paths::asset_path(crate::character_custom::BASE_RIGS[0].glb);
        let sul_tpl = match RiggedCharacter::load(&mut renderer, &sul_path) {
            Some(rig) => Some(rig),
            None => {
                // A3: a missing Sul rig must still yield a visible body.
                let fallback_path =
                    crate::runtime_paths::asset_path(crate::character_rig::FALLBACK_RIG_PATH);
                let rig = RiggedCharacter::load(&mut renderer, &fallback_path);
                if rig.is_some() {
                    println!(
                        "[assets] FALLBACK player body <- {}",
                        fallback_path.display()
                    );
                }
                self.assets_fallback = rig.is_some();
                rig
            }
        };
        let bot_robot = RiggedCharacter::load(
            &mut renderer,
            &crate::runtime_paths::asset_path("assets/characters/ai_robot_rigged.glb"),
        );
        let bot_ninja = RiggedCharacter::load(
            &mut renderer,
            &crate::runtime_paths::asset_path("assets/characters/cyber_ninja_rigged.glb"),
        );
        let bot_swat = RiggedCharacter::load(
            &mut renderer,
            &crate::runtime_paths::asset_path("assets/characters/swat_rigged.glb"),
        );
        let bot_scifi = RiggedCharacter::load(
            &mut renderer,
            &crate::runtime_paths::asset_path("assets/characters/scifi_rigged.glb"),
        );
        let bot_punk = RiggedCharacter::load(
            &mut renderer,
            &crate::runtime_paths::asset_path("assets/characters/punk_rigged.glb"),
        );
        let bot_ronan = RiggedCharacter::load(
            &mut renderer,
            &crate::runtime_paths::asset_path("assets/characters/ronan_rigged.glb"),
        );
        if bot_ronan.is_some() {
            println!(
                "[character] Ronan <- {} (1.80 m, 17-bone AnimGraph2 rig)",
                crate::runtime_paths::asset_path("assets/characters/ronan_rigged.glb").display()
            );
        }
        let mut rng = rand::rng();
        let flip = rng.random_range(0..5usize);
        let bot_pool: Vec<&RiggedCharacter> = [
            bot_swat.as_ref(),
            bot_scifi.as_ref(),
            bot_punk.as_ref(),
            bot_robot.as_ref(),
            bot_ninja.as_ref(),
        ]
        .into_iter()
        .flatten()
        .collect();
        if !bot_pool.is_empty() {
            for (i, bot) in self.bots.iter_mut().enumerate() {
                let tpl = bot_pool[(i + flip) % bot_pool.len()];
                bot.set_rig(tpl.instantiate(&mut renderer));
            }
        }
        let templates = CharacterTemplates {
            sul: sul_tpl.map(|r| CharacterTemplate::new(r, 1.8)),
            botty: bot_robot.map(|r| CharacterTemplate::new(r, 1.8)),
            ninja: bot_ninja.map(|r| CharacterTemplate::new(r, 1.8)),
            swat: bot_swat.map(|r| CharacterTemplate::new(r, 1.8)),
            scifi: bot_scifi.map(|r| CharacterTemplate::new(r, 1.8)),
            punk: bot_punk.map(|r| CharacterTemplate::new(r, 1.8)),
            ronan: bot_ronan.map(|r| CharacterTemplate::new(r, 1.8)),
        };
        let initial_character = self.start_character.unwrap_or(CharacterChoice::Sul);
        self.character_rig = templates
            .instantiate(&mut renderer, initial_character)
            .or_else(|| templates.instantiate(&mut renderer, CharacterChoice::Sul));
        if self.character_rig.is_none() {
            eprintln!(
                "[assets] FATAL the player body could not be instantiated from {} or {}",
                sul_path.display(),
                crate::runtime_paths::asset_path(crate::character_rig::FALLBACK_RIG_PATH).display()
            );
            std::process::exit(1);
        }
        self.selected_char = Some(initial_character);
        self.char_templates = Some(templates);
        // v0.2.2 Fixer NPCs: `<id>/<id>.glb` under assets/characters, ordered
        // like FixerId::ALL. Same 17-bone / 1.80 m / single-primitive contract.
        // chongqing_cbd has no NPCs, so its entity rigs are never loaded.
        let mut fixer_templates: [Option<RiggedCharacter>; 4] = [None, None, None, None];
        if !crate::city_chunks::geography_cq::active() {
            for (index, fixer) in crate::modes::FixerId::ALL.iter().enumerate() {
                let path = crate::runtime_paths::asset_path(format!(
                    "assets/characters/{0}/{0}.glb",
                    fixer.as_wire()
                ));
                fixer_templates[index] = RiggedCharacter::load(&mut renderer, &path);
                if fixer_templates[index].is_some() {
                    println!(
                        "[gta] fixer rig {} <- {}",
                        fixer.display_name(),
                        path.display()
                    );
                } else {
                    println!("[gta] WARN missing fixer rig {}", path.display());
                }
            }
        }
        self.fixer_templates = Some(fixer_templates);
        // v0.2.2 GTA character variants: Silver Fox 1.80 m, Triads Guard 2.00 m,
        // Cyber Runner 1.80 m. NPC-only; never added to CharacterChoice.
        self.gta_character_templates = if crate::city_chunks::geography_cq::active() {
            None
        } else {
            Some(GtaCharacterTemplates::load(&mut renderer))
        };
        // v0.2.2 Phase 5 police vehicles + crew rigs. The GLBs keep their node
        // tree (wheel pivots, LOD0/LOD1, collision scene), so they go through the
        // node-aware loader instead of `GpuMesh::load_gltf_cpu`.
        self.load_police_vehicle_assets(&mut renderer);
        if crate::city_chunks::geography_cq::active() {
            self.cyber_vehicles = Some(crate::cyber_vehicles::CyberVehicleFleet::load(
                &mut renderer,
            ));
        }
        // v0.2.3 phase G: city expansion, traffic, civilian fleet, minimap and
        // character customisation all hang off the live renderer.
        self.init_v023_city(&mut renderer);
        if crate::city_chunks::geography_cq::active() {
            self.subway = Some(crate::subway_line1::SubwayLine1::load(
                &mut renderer,
                &mut self.physics,
            ));
        }
        if self.match_state.map_name == "HK CYBERPUNK" {
            self.audio.play_2d(SoundId::CityAmbience, -26.0);
        }
        win.set_title(&format!(
            "GTCSA — Cyberpunk Third-Person Tactical Shooter (Rust + wgpu | {})",
            self.match_state.map_name
        ));
        self.player.respawn(map.spawn_ct);
        let dir_to_t = map.spawn_t - map.spawn_ct;
        self.player.yaw = (-dir_to_t.x).atan2(-dir_to_t.z);
        self.player.body_yaw = dir_to_t.x.atan2(dir_to_t.z);
        self.player.pitch = -0.06;
        if !map.bot_waypoints.is_empty() {
            for (i, bot) in self.bots.iter_mut().enumerate() {
                let wp = map.bot_waypoints[i % map.bot_waypoints.len()];
                bot.respawn(&mut self.physics, wp);
            }
        }
        self.window = Some(win);
        self.renderer = Some(renderer);
        self.map = Some(map);
        self.destruction
            .set_debris_cap(self.quality_preset.settings().debris_cap as usize);
        self.setup_mode_world();
        // v0.2.4 E: `--editor` launches the flat-lit level editor instead of the
        // HDR game frame; the world above stays loaded so F1 can hand control
        // back to the game without rebuilding anything.
        if self.cq_editor_requested {
            if let Err(err) = self.open_cq_editor() {
                eprintln!("[editor-cq] FATAL cannot open CQ editor: {err}");
                std::process::exit(1);
            }
        } else if self.editor_requested {
            if let Err(err) = self.open_editor() {
                eprintln!("[editor] FATAL cannot open the editor: {err}");
                std::process::exit(1);
            }
        }
        // `--at x,y,z` teleport staging for expansion-street captures.
        if let Some(at) = self.at_debug {
            // `--at` is a GTA street capture: keep the 420/420 loadout.
            crate::modes::respawn_gta(&mut self.player, at);
            if let Some(yaw) = self.at_yaw_debug {
                self.player.yaw = yaw;
                self.player.body_yaw = yaw + std::f32::consts::PI;
            }
        }
        // `--drive` capture staging: spawn the requested body in front of the
        // player and take the wheel so the chase camera and HUD read a real car.
        if let Some(kind) = self.drive_debug {
            // Spawn close enough that the driver door is inside
            // `DRIVE_DOOR_RANGE` once the suspension settles (~1.9 m).
            let spawn = self.player.controller.pos + self.player.forward() * 0.7 + Vec3::Y * 0.45;
            let spec = crate::vehicles::VehicleSpawnSpec::debug(kind, spawn, self.player.body_yaw);
            if self
                .vehicle_registry
                .spawn(&mut self.physics, &mut self.vehicles, spec)
                .is_some()
            {
                self.physics.step();
                let entered = self
                    .vehicles
                    .enter_nearest(&self.physics, self.player.controller.pos)
                    .is_some();
                println!(
                    "[drive] kind={} spawn={:?} entered={entered}",
                    kind.label(),
                    spawn
                );
                if entered {
                    self.vehicle_input = VehicleInput::NEUTRAL;
                    self.process_vehicle_events();
                }
            }
        }
        if self.raid_auto_start {
            self.raid_auto_start = false;
            self.start_raid();
        }
        if self.lobby_debug_open {
            self.lobby_mode = GameMode::Gta;
            self.lobby_raid = false;
            self.selected_char = Some(CharacterChoice::Sul);
            self.open_multiplayer_lobby();
        }
        self.sync_settings_from_scene();
        self.toggle_cursor_lock(!self.menu.is_open());
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                self.exit_requested = true;
                self.toggle_cursor_lock(false);
                event_loop.exit();
            }
            WindowEvent::Resized(sz) => {
                if let Some(r) = &mut self.renderer {
                    r.resize(sz.width, sz.height);
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(r) = &mut self.renderer {
                    r.ctx.dpi_scale = scale_factor as f32;
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    if self.editor_is_active() {
                        if event.state == ElementState::Pressed {
                            self.handle_editor_key(code);
                        }
                        self.input.on_key(code, event.state);
                        return;
                    }
                    // F1 enters the editor only when this process was launched
                    // with `--editor`/`--editor-focus`; otherwise it stays the
                    // documented in-game sky hotkey.
                    if code == KeyCode::F1
                        && event.state == ElementState::Pressed
                        && (self.editor_requested || self.cq_editor_requested)
                    {
                        self.editor_toggle();
                        return;
                    }
                    if self.menu.is_open() {
                        if event.state == ElementState::Pressed {
                            self.handle_menu_input(event_loop, code);
                        }
                        return;
                    }
                    // Modal map/lobby layers consume their own close keys here,
                    // through the same reducer as the polled path. A text field
                    // (LobbyText) defers printable keys, so `m` reaches the name.
                    if event.state == ElementState::Pressed {
                        let action = hud_view::event_map_action(
                            self.map_focus(),
                            code,
                            event.state,
                            event.repeat,
                            false,
                            self.mode() != GameMode::Hunt,
                        );
                        if action != hud_view::MapAction::Defer {
                            self.apply_map_action(action);
                            return;
                        }
                        // v0.2.13 item 3: `[I]` / `Esc` for the inventory panel,
                        // through the same reducer the polled path uses.
                        let inventory_action = hud_view::event_inventory_action(
                            self.map_focus(),
                            code,
                            event.state,
                            event.repeat,
                            false,
                        );
                        if inventory_action != hud_view::InventoryAction::Defer {
                            self.apply_inventory_action(inventory_action);
                            return;
                        }
                    }
                    if self.lobby_open && event.state == ElementState::Pressed {
                        match code {
                            KeyCode::Tab => {
                                self.lobby_focus_code = !self.lobby_focus_code;
                                return;
                            }
                            KeyCode::Digit1
                                if !self.lobby_focus_code || self.lobby_code.len() == 4 =>
                            {
                                self.select_local_character(CharacterChoice::Sul);
                                return;
                            }
                            KeyCode::Digit2
                                if !self.lobby_focus_code || self.lobby_code.len() == 4 =>
                            {
                                self.select_local_character(CharacterChoice::Botty);
                                return;
                            }
                            KeyCode::Digit3
                                if !self.lobby_focus_code || self.lobby_code.len() == 4 =>
                            {
                                self.select_local_character(CharacterChoice::Ninja);
                                return;
                            }
                            KeyCode::Digit4
                                if !self.lobby_focus_code || self.lobby_code.len() == 4 =>
                            {
                                self.select_local_character(CharacterChoice::Swat);
                                return;
                            }
                            KeyCode::Digit5
                                if !self.lobby_focus_code || self.lobby_code.len() == 4 =>
                            {
                                self.select_local_character(CharacterChoice::SciFi);
                                return;
                            }
                            KeyCode::Digit6
                                if !self.lobby_focus_code || self.lobby_code.len() == 4 =>
                            {
                                self.select_local_character(CharacterChoice::Punk);
                                return;
                            }
                            KeyCode::Digit7
                                if !self.lobby_focus_code || self.lobby_code.len() == 4 =>
                            {
                                self.select_local_character(CharacterChoice::Ronan);
                                return;
                            }
                            KeyCode::F4 => {
                                self.lobby_raid = false;
                                self.lobby_mode = GameMode::GunRace;
                                return;
                            }
                            KeyCode::F5 => {
                                self.lobby_raid = false;
                                self.lobby_mode = GameMode::CoopSiege;
                                return;
                            }
                            KeyCode::F6 => {
                                self.lobby_raid = false;
                                self.lobby_mode = GameMode::FreeForAll;
                                return;
                            }
                            KeyCode::F7 => {
                                self.lobby_raid = true;
                                self.lobby_status =
                                    "ROOM MODE: RAID (1-4 CO-OP, 25 MIN, EXTRACT)".into();
                                return;
                            }
                            KeyCode::F8 => {
                                self.lobby_raid = false;
                                self.lobby_mode = GameMode::Gta;
                                self.lobby_status =
                                    "ROOM MODE: GTA (1-4 OPEN CITY, SANDBOX)".into();
                                return;
                            }
                            KeyCode::Enter | KeyCode::NumpadEnter => {
                                self.connect_to_lobby();
                                return;
                            }
                            KeyCode::KeyD if self.net.as_ref().is_some_and(|n| n.connected) => {
                                if let Some(mut nc) = self.net.take() {
                                    nc.disconnect();
                                }
                                self.net_mode = None;
                                self.net_mode_state = None;
                                let ids: Vec<u32> = self.remotes.keys().copied().collect();
                                for id in ids {
                                    remove_remote_player(&mut self.physics, &mut self.remotes, id);
                                }
                                self.lobby_status = "DISCONNECTED".into();
                                return;
                            }
                            KeyCode::Backspace => {
                                if self.lobby_focus_code {
                                    self.lobby_code.pop();
                                } else {
                                    self.lobby_username.pop();
                                }
                                return;
                            }
                            _ => {
                                if let Some(txt) = event.text.as_deref() {
                                    for ch in txt.chars() {
                                        if self.lobby_focus_code {
                                            if ch.is_ascii_digit() && self.lobby_code.len() < 4 {
                                                self.lobby_code.push(ch);
                                            }
                                        } else if (ch.is_ascii_alphanumeric()
                                            || ch == '_'
                                            || ch == '-')
                                            && self.lobby_username.len() < 16
                                        {
                                            self.lobby_username.push(ch);
                                        }
                                    }
                                    return;
                                }
                            }
                        }
                    }
                    self.input.on_key(code, event.state);
                }
            }
            WindowEvent::Focused(focused) => {
                self.window_focused = focused;
                if !focused {
                    self.toggle_cursor_lock(false);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                // Physical pixels; the inventory row hit test uses the same
                // `UiLayout` the panel was drawn with.
                let new_px = (position.x as f32, position.y as f32);
                if self.cq_editor.as_ref().is_some_and(|e| e.active) {
                    let dx = new_px.0 - self.cq_last_cursor_px.0;
                    let dy = new_px.1 - self.cq_last_cursor_px.1;
                    self.cq_last_cursor_px = new_px;
                    let (w, h, sx, sy) = self
                        .renderer
                        .as_ref()
                        .map(|r| {
                            let (rw, rh) = r.render_size();
                            let (sw, sh) = (r.ctx.size.0.max(1) as f32, r.ctx.size.1.max(1) as f32);
                            (rw as f32, rh as f32, rw as f32 / sw, rh as f32 / sh)
                        })
                        .unwrap_or((1280.0, 720.0, 1.0, 1.0));
                    if self.cq_editor_pan {
                        if let Some(ed) = self.cq_editor.as_mut() {
                            let right = ed.camera.right();
                            let up = Vec3::Y;
                            let pan_scale = if ed.camera.ortho {
                                ed.camera.ortho_height * 0.0025
                            } else {
                                0.25
                            };
                            ed.camera.pos -= right * dx * pan_scale;
                            ed.camera.pos += up * dy * pan_scale;
                        }
                    } else if let Some(handle) = self.cq_drag_handle {
                        if let Some(ed) = self.cq_editor.as_mut() {
                            ed.drag_gizmo(handle, dx * sx, dy * sy, w, h);
                        }
                    }
                }
                if self.minimap_full && self.map_dragging {
                    let dx = new_px.0 - self.map_last_drag_px.0;
                    let dy = new_px.1 - self.map_last_drag_px.1;
                    let full = crate::minimap_data::city_bounds();
                    let zoom = self.map_zoom.clamp(1.0, 10.0);
                    let panel_w = self
                        .renderer
                        .as_ref()
                        .map(|r| (r.ctx.size.0 as f32 * 0.72).max(200.0))
                        .unwrap_or(900.0);
                    let metres_per_px = (full.width() / zoom) / panel_w;
                    self.map_pan_offset.x -= dx * metres_per_px;
                    self.map_pan_offset.y -= dy * metres_per_px;
                }
                self.map_last_drag_px = new_px;
                self.cursor_px = new_px;
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let scroll = match delta {
                    winit::event::MouseScrollDelta::LineDelta(_, y) => y,
                    winit::event::MouseScrollDelta::PixelDelta(p) => (p.y as f32) / 36.0,
                };
                if let Some(editor) = self.cq_editor.as_mut().filter(|e| e.active) {
                    if scroll.abs() > 0.001 {
                        if editor.camera.ortho {
                            editor.camera.ortho_height = (editor.camera.ortho_height
                                * (0.88_f32).powf(scroll))
                            .clamp(12.0, 400.0);
                        } else {
                            let fwd = editor.camera.forward();
                            editor.camera.pos += fwd * scroll * 12.0;
                        }
                    }
                } else if self.minimap_full && scroll.abs() > 0.001 {
                    let factor = (1.16_f32).powf(scroll);
                    self.map_zoom = (self.map_zoom * factor).clamp(1.0, 10.0);
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if self.minimap_full {
                    if button == MouseButton::Left {
                        self.map_dragging = state == ElementState::Pressed;
                        self.map_last_drag_px = self.cursor_px;
                    }
                    self.input.on_mouse_button(button, state);
                    return;
                }
                if self.inventory.is_open() {
                    // v0.2.13 item 3: clicking a row selects and equips it.
                    if state == ElementState::Pressed && button == MouseButton::Left {
                        let rows = self.inventory.rows().len();
                        let hit = self.renderer.as_ref().and_then(|renderer| {
                            let layout = UiLayout::new(
                                renderer.ctx.size.0,
                                renderer.ctx.size.1,
                                renderer.ctx.dpi_scale,
                                self.settings.ui_scale,
                            );
                            hud_view::inventory_row_at(&layout, rows, self.cursor_px)
                        });
                        if let Some(index) = hit {
                            self.toggle_inventory_row(index);
                        }
                    }
                    self.input.on_mouse_button(button, state);
                    return;
                }
                if self.editor_is_active() {
                    if self.cq_editor.as_ref().is_some_and(|e| e.active) {
                        if button == MouseButton::Middle {
                            self.cq_editor_pan = state == ElementState::Pressed;
                            self.cq_last_cursor_px = self.cursor_px;
                            self.input.on_mouse_button(button, state);
                            return;
                        }
                        if button == MouseButton::Right {
                            self.cq_editor_rmb = state == ElementState::Pressed;
                            self.toggle_cursor_lock(self.cq_editor_rmb);
                            self.input.on_mouse_button(button, state);
                            return;
                        }
                        if button == MouseButton::Left && state == ElementState::Released {
                            self.cq_drag_handle = None;
                            self.cq_editor_pan = false;
                            self.input.on_mouse_button(button, state);
                            return;
                        }
                        if state == ElementState::Pressed && button == MouseButton::Left {
                            self.cq_last_cursor_px = self.cursor_px;
                            // Hammer/trackpad convenience: Space+LMB or Shift+LMB pans camera!
                            if self.input.is_key_down(KeyCode::Space)
                                || self.input.is_key_down(KeyCode::ShiftLeft)
                                || self.input.is_key_down(KeyCode::ShiftRight)
                            {
                                self.cq_editor_pan = true;
                                self.input.on_mouse_button(button, state);
                                return;
                            }
                            let (raw_mx, raw_my) = self.cursor_px;
                            let (w, h, dpi, sx, sy) = self
                                .renderer
                                .as_ref()
                                .map(|r| {
                                    let (rw, rh) = r.render_size();
                                    let (sw, sh) =
                                        (r.ctx.size.0.max(1) as f32, r.ctx.size.1.max(1) as f32);
                                    (
                                        rw as f32,
                                        rh as f32,
                                        r.ctx.dpi_scale,
                                        rw as f32 / sw,
                                        rh as f32 / sh,
                                    )
                                })
                                .unwrap_or((1280.0, 720.0, 1.0, 1.0, 1.0));
                            let (mx, my) = (raw_mx * sx, raw_my * sy);
                            let layout =
                                UiLayout::new(w as u32, h as u32, dpi, self.settings.ui_scale);
                            let px = |v: f32| layout.px(v);
                            let clicked_action = self.cq_editor.as_ref().and_then(|ed| {
                                ed.toolbar_buttons(w, px)
                                    .into_iter()
                                    .chain(ed.inspector_buttons(h, px))
                                    .find(|b| b.hit(mx, my))
                                    .map(|b| b.action)
                            });
                            if let Some(action) = clicked_action {
                                self.apply_cq_toolbar_action(action);
                            } else if my <= px(66.0) || my >= h - px(66.0) {
                                // Ignore clicks on the toolbar/inspector background strips.
                            } else if let Some(ed) = self.cq_editor.as_mut() {
                                // Grab RGB mover arrow or X/Y rotator ring FIRST!
                                if let Some(handle) = ed.hit_gizmo_handle((mx, my), w, h) {
                                    ed.begin_drag_undo();
                                    self.cq_drag_handle = Some(handle);
                                } else {
                                    match ed.tool {
                                        crate::editor::cq_editor::CqTool::Select => {
                                            ed.select_at_cursor((mx, my), w, h);
                                        }
                                        crate::editor::cq_editor::CqTool::Place(_) => {
                                            let hit_existing = ed.select_at_cursor((mx, my), w, h);
                                            if hit_existing.is_none() {
                                                ed.place_at_cursor((mx, my), w, h);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        self.input.on_mouse_button(button, state);
                        return;
                    }
                    if state == ElementState::Pressed && button == MouseButton::Left {
                        let aspect = self
                            .renderer
                            .as_ref()
                            .map(|renderer| {
                                let (w, h) = renderer.render_size();
                                w as f32 / h.max(1) as f32
                            })
                            .unwrap_or(1.0);
                        if let Some(editor) = self.editor.as_mut() {
                            editor.select_under_crosshair(aspect);
                        }
                    }
                    self.input.on_mouse_button(button, state);
                    return;
                }
                if state == ElementState::Pressed
                    && !self.match_state.buy_menu_open
                    && !self.lobby_open
                    && !self.pause_open
                    && !self.menu.is_open()
                {
                    if !self.input.cursor_locked {
                        self.toggle_cursor_lock(true);
                    }
                    if button == MouseButton::Left {
                        self.queued_fire_click = true;
                    }
                }
                self.input.on_mouse_button(button, state);
            }
            WindowEvent::RedrawRequested => {
                // Optional frame cap: keeps GPUs from running flat out on uncapped
                // present modes (mailbox/immediate) and gives stable frame pacing.
                if let Some(cap) = self.fps_cap {
                    let target = Duration::from_secs_f32(1.0 / cap);
                    let elapsed = self.last_frame_start.elapsed();
                    if elapsed < target {
                        std::thread::sleep(target - elapsed);
                    }
                }
                let frame_start = Instant::now();
                let frame_dt = frame_start
                    .duration_since(self.last_frame_start)
                    .as_secs_f32();
                self.last_frame_start = frame_start;
                // W0: frame boundary. Counters restart, gauges persist.
                self.perf.begin_frame(frame_dt * 1000.0);
                if self.print_stats && self.screenshot_path.is_none() {
                    self.stats_time += frame_dt;
                    self.stats_frames += 1;
                    if self.stats_frames >= 120 {
                        let ms = self.stats_time * 1000.0 / self.stats_frames as f32;
                        println!(
                            "[stats] {:.2} ms/frame ({:.1} fps) draws={} visible={} quality={}",
                            ms,
                            1000.0 / ms.max(0.001),
                            self.last_draw_counts.0,
                            self.last_draw_counts.1,
                            self.settings.quality.label(),
                        );
                        if self.diagnostics_enabled {
                            let mut report = String::with_capacity(768);
                            let _ = self.perf.write_report(&mut report);
                            print!("{report}");
                        }
                        self.stats_time = 0.0;
                        self.stats_frames = 0;
                    }
                }
                // v0.2.4 E: the editor freezes the game simulation; only the
                // flat editor frame advances while it is open.
                let editor_active = self.editor_is_active();
                if !editor_active {
                    self.handle_hotkeys();
                }
                if self.exit_requested {
                    self.toggle_cursor_lock(false);
                    event_loop.exit();
                    return;
                }
                // Yield briefly while unfocused (unless capturing a headless/scripted
                // screenshot) so pause/alt-tab never starves macOS WindowServer.
                if !self.window_focused && self.screenshot_path.is_none() {
                    std::thread::sleep(std::time::Duration::from_millis(24));
                }
                let (steps, _) = self.timestep.begin_frame();
                let dt = self.timestep.fixed_dt;
                if !editor_active {
                    self.perf.set_sim_steps(steps as u16);
                    let sim_clock = Instant::now();
                    for _ in 0..steps {
                        self.step_simulation(dt);
                    }
                    self.perf
                        .record_stage(Stage::FixedSimulation, sim_clock.elapsed());
                }
                self.input.end_frame();
                if self.draw_frame(frame_dt) {
                    self.toggle_cursor_lock(false);
                    self.perf.end_frame();
                    event_loop.exit();
                    return;
                }
                self.perf.end_frame();
                if let Some(win) = &self.window {
                    win.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: winit::event::DeviceId,
        event: DeviceEvent,
    ) {
        if let DeviceEvent::MouseMotion { delta } = event {
            self.input.on_mouse_motion(delta.0, delta.1);
        }
    }
}

/// Map id requested on the command line / environment.
///
/// The v0.2.2 branch ships the HK cyberpunk map only; any other id is reported
/// and the HK map is loaded instead of falling back to a deleted asset.
fn requested_map() -> Option<String> {
    let mut map = std::env::var("CS3_MAP").ok();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--map" {
            map = args.next();
        } else if !arg.starts_with('-') && (arg.ends_with(".glb") || arg.ends_with(".gltf")) {
            map = Some(arg);
        }
    }
    map
}

fn load_initial_map(
    renderer: &mut Renderer,
    physics: &mut HybridPhysicsWorld,
    destruction: &mut DestructionSystem,
    match_state: &mut MatchState,
) -> DeSnowMap {
    if crate::city_chunks::geography_cq::active() {
        // Second city: the authored HK level is not loaded at all. Ground and
        // buildings come from `city_chunks::expansion_colliders`; the map struct
        // only carries the shared assets and the slice spawn.
        let spawn = crate::city_chunks::geography_cq::spawn_pose();
        let assets = crate::map_de_snow::load_map_assets_pub(renderer);
        return DeSnowMap {
            assets,
            static_boxes: Vec::new(),
            static_aabbs: Vec::new(),
            roof_aabbs: Vec::new(),
            indoor_zones: Vec::new(),
            prop_visuals: Vec::new(),
            map_lamps: Vec::new(),
            bomb_sites: [spawn, spawn + Vec3::new(60.0, 0.0, 0.0)],
            spawn_ct: spawn,
            // `spawn_t` is what the load path turns into the opening yaw
            // (`atan2` of the CT->T direction). Pointing it at the monument makes
            // the first frame face 解放碑; leaving it equal to `spawn_ct` yields
            // `atan2(-0.0, -0.0)` = -PI, i.e. the old spawn faced away.
            spawn_t: Vec3::new(
                spawn.x,
                spawn.y,
                crate::city_chunks::geography_cq::MONUMENT_Z,
            ),
            bot_waypoints: crate::city_chunks::geography_cq::waypoints(),
        };
    }
    if let Some(requested) = requested_map() {
        let id = requested.trim().to_ascii_lowercase();
        if !matches!(id.as_str(), "hk_cyberpunk" | "hk") {
            eprintln!(
                "[map] unknown map '{requested}': this build ships only the HK cyberpunk map - loading hk_cyberpunk"
            );
        }
    }
    match_state.map_name = "HK CYBERPUNK".to_string();
    match_state.auto_daylight = false;
    map_hk_cyberpunk::build_hk_cyberpunk_map(renderer, physics, destruction)
}

/// Capture harness for the CBD: fires an AK burst into the facade the capture
/// camera framed and reports what the destruction system did with it.
///
/// No parcel or building id is named here. The probe ray resolves whatever live
/// facade batch is in front of the camera, then the burst concentrates on one
/// 18 cm accumulation spot (the engine stacks nothing wider) so a concrete or
/// stone family actually opens, plus a ring of short bursts to leave spall
/// craters around the hole.
fn cq_capture_burst(
    physics: &mut HybridPhysicsWorld,
    destruction: &mut DestructionSystem,
    renderer: &mut Renderer,
    cam_pos: Vec3,
    cam_fwd: Vec3,
) {
    let dir = cam_fwd.normalize_or_zero();
    let spec = crate::weapons::WeaponKind::Ak47.spec();
    let Some(hit) = engine_physics::cast_ray(physics, cam_pos, dir, 260.0, true) else {
        println!("[cq-capture] capture ray found no world geometry");
        return;
    };
    if hit.tag.kind != engine_physics::world::ColliderKind::DestructibleWorldBatch {
        println!(
            "[cq-capture] capture ray hit {:?} at {:?}, not a facade batch",
            hit.tag.kind, hit.pos
        );
        return;
    }
    let right = {
        let r = dir.cross(Vec3::Y).normalize_or_zero();
        if r.length_squared() < 0.5 { Vec3::X } else { r }
    };
    let up = right.cross(dir).normalize_or_zero();
    let mut spots: Vec<(Vec3, usize)> = vec![(hit.pos, 18)];
    for (dx, dy) in [(0.9f32, 0.0f32), (-0.9, 0.25), (0.0, 0.9), (0.0, -0.9)] {
        spots.push((hit.pos + right * dx + up * dy, 2));
    }
    let before_tris = destruction
        .mesh_batches
        .get(hit.tag.id as usize)
        .map_or(0, |b| b.indices.len() / 3);
    let mut rounds = 0usize;
    let mut breached = 0usize;
    let mut smashed = 0usize;
    for (at, count) in spots {
        for _ in 0..count {
            let Some(res) = destruction.damage_mesh_batch(
                physics,
                hit.tag.id,
                at,
                hit.normal,
                spec.carve_radius,
                spec.struct_damage,
                spec.penetration_power,
                dir,
            ) else {
                break;
            };
            rounds += 1;
            breached += usize::from(res.breached);
            smashed += usize::from(res.smashed);
        }
    }
    while destruction.mesh_batches.iter().any(|b| b.dirty_mesh) {
        map_de_snow::sync_dirty_voxel_meshes(renderer, destruction);
    }
    println!(
        "[cq-capture] burst batch={} pos={:?} rounds={rounds} breached={breached} smashed={smashed} debris={}",
        hit.tag.id,
        hit.pos,
        destruction.debris.len()
    );
    if let Some(batch) = destruction.mesh_batches.get(hit.tag.id as usize) {
        let far = batch
            .verts
            .iter()
            .map(|v| Vec3::from(v.pos).distance(hit.pos))
            .fold(0.0f32, f32::max);
        println!(
            "[cq-capture] batch={} material={:?} style={:?} tris={before_tris}->{} hole={} bbox={:?}..{:?} drawn_by_map={} far_vert={far:.2}",
            batch.id,
            batch.material,
            batch.profile.props.style,
            batch.indices.len() / 3,
            batch.has_hole,
            batch.bmin,
            batch.bmax,
            batch.drawn_by_map
        );
    }
}

/// Slot of a police vehicle kind in [`GameApp::police_vehicle_assets`]
/// (`0` = patrol car, `1` = Bearcat).
fn police_kind_index(kind: crate::police_response::PoliceVehicleKind) -> usize {
    match kind {
        crate::police_response::PoliceVehicleKind::PatrolCar => 0,
        crate::police_response::PoliceVehicleKind::Caiman => 1,
        crate::police_response::PoliceVehicleKind::Bearcat => 2,
    }
}

/// Floor height under a fleet spawn, borrowing only the physics world so the
/// registry can own the activation loop. Expansion plates report `0.0`; inside
/// the hero block the authored street slab is `3.6 cm` above the datum.
fn fleet_ground_y_in(physics: &engine_physics::HybridPhysicsWorld, x: f32, z: f32) -> f32 {
    if let Some(hit) =
        engine_physics::cast_ray_world(physics, Vec3::new(x, 12.0, z), Vec3::NEG_Y, 24.0)
    {
        return hit.pos.y;
    }
    let (lo, hi) = crate::city_chunks::active_bounds_xz();
    let (lo, hi) = (Vec3::new(lo.x, -8.0, lo.y), Vec3::new(hi.x, 320.0, hi.y));
    if x >= lo.x && x <= hi.x && z >= lo.z && z <= hi.z {
        0.036
    } else {
        0.0
    }
}

/// Deterministic appearance for AI characters. Base rigs stay on the 1.80 m
/// bodies and `build_preset` stays 0 so the 17-bone sockets and capsule heights
/// never drift.
fn appearance_for_seed(seed: u32) -> CharacterAppearance {
    CharacterAppearance {
        base_rig_id: (seed % 7) as u8,
        skin_tone_idx: (seed % 8) as u8,
        hair_color_idx: ((seed >> 3) % 6) as u8,
        top_palette_idx: ((seed >> 5) % 17) as u8,
        bottom_palette_idx: ((seed >> 9) % 13) as u8,
        accent_idx: ((seed >> 12) % 9) as u8,
        headwear_id: ((seed >> 15) % 6) as u8,
        back_gear_id: ((seed >> 18) % 4) as u8,
        build_preset: 0,
    }
    .sanitized()
}

/// NetVehicleState snapshot of the locally driven car (`None` on foot).
fn net_vehicle_state(
    manager: &VehicleManager,
    physics: &HybridPhysicsWorld,
) -> Option<engine_core::NetVehicleState> {
    let id = manager.driven?;
    let actor = manager.actor(id)?;
    let kin = actor.body_kinematics(physics)?;
    let mut flags = engine_core::vehicle_flags::OCCUPIED;
    if actor.lights_on {
        flags |= engine_core::vehicle_flags::ENGINE_ON;
    }
    if actor.siren_on {
        flags |= engine_core::vehicle_flags::SIREN_ON;
    }
    if actor.destroyed {
        flags |= engine_core::vehicle_flags::WRECKED;
    }
    Some(engine_core::NetVehicleState {
        id,
        kind: actor.kind.asset().to_string(),
        position: kin.pos.to_array(),
        yaw: kin.rot.to_euler(glam::EulerRot::YXZ).0,
        velocity: kin.linvel.to_array(),
        hp: actor.hp,
        flags,
    })
}

/// Ambient lane archetype to the uploaded civilian render set.
fn ambient_vehicle_kind(archetype: AmbientArchetype) -> VehicleKind {
    match archetype {
        AmbientArchetype::Taxi => VehicleKind::HkTaxi,
        AmbientArchetype::MinibusRed => VehicleKind::MinibusRed,
        AmbientArchetype::CyberCoupe => VehicleKind::CyberCoupe,
        AmbientArchetype::DeliveryVan => VehicleKind::DeliveryVan,
    }
}

/// WASD / Space mapped onto the raycast vehicle solver.
fn vehicle_input_from_input(input: &InputState, driving: bool) -> VehicleInput {
    if !driving {
        return VehicleInput::NEUTRAL;
    }
    let mut throttle = 0.0;
    let mut steer = 0.0;
    let mut brake = false;
    if input.cursor_locked {
        if input.is_key_down(KeyCode::KeyW) {
            throttle += 1.0;
        }
        if input.is_key_down(KeyCode::KeyS) {
            throttle -= 1.0;
            brake = true;
        }
        if input.is_key_down(KeyCode::KeyA) {
            steer += 1.0;
        }
        if input.is_key_down(KeyCode::KeyD) {
            steer -= 1.0;
        }
    }
    VehicleInput {
        throttle,
        steer,
        brake,
        handbrake: input.cursor_locked && input.is_key_down(KeyCode::Space),
    }
    .sanitized()
}

fn weapon_mesh_and_mat(assets: &crate::map_de_snow::MapAssets, kind: WeaponKind) -> (usize, usize) {
    match kind {
        WeaponKind::Ak47 => (assets.ak47_mesh, assets.mat_ak47),
        WeaponKind::M4A4 => (assets.m4a1_mesh, assets.mat_m4a1),
        WeaponKind::Awp => (assets.sniper_mesh, assets.mat_sniper),
        WeaponKind::Mp9 => (assets.smg_mesh, assets.mat_smg),
        WeaponKind::Shotgun => (assets.shotgun_mesh, assets.mat_shotgun),
        WeaponKind::Deagle => (assets.pistol_mesh, assets.mat_pistol),
        WeaponKind::Knife => (assets.knife_mesh, assets.mat_gun_dark),
        WeaponKind::RocketLauncher => (assets.sniper_mesh, assets.mat_gun_dark),
        WeaponKind::HeGrenade => (assets.frag_mesh, assets.mat_frag),
        WeaponKind::SmokeGrenade => (assets.smoke_mesh, assets.mat_smoke),
        WeaponKind::Flashbang => (assets.flash_mesh, assets.mat_flash),
    }
}

/// Resolves a street-event anchor id to its catalogue area. The rule state uses
/// a monotonic spawn counter, so the two catalogue volumes are reused modulo
/// their count after the first two events.
/// Phase 3b runtime prop: catalogue spec plus the runtime id GtaState assigned.
#[derive(Clone, Debug)]
struct GtaPropSite {
    id: u32,
    kind: RobberyPropKind,
    anchor_id: String,
    label: String,
    pos: Vec3,
    mount_height: f32,
    cash: i32,
}

/// One bodied Phase 4a bot and the rules cohort it belongs to.
struct GtaGangBot {
    cohort_id: u32,
    bot_index: usize,
    faction: crate::modes::GangFaction,
    lieutenant: bool,
    reported: bool,
}

/// One live Silver Fox boss slot. The health bar reads the bot, and the
/// one-shot payout/loot drop fires when this slot dies.
struct GtaBoss {
    bot_index: usize,
    cohort_id: u32,
    defeated: bool,
}

impl GtaBoss {
    const CASH: i32 = 8_500;
    const STASH: i32 = 4_000;
    const REPUTATION: i32 = 150;
}

/// One live catalogue patrol and the spec it spawned from, so a retired patrol
/// can be re-queued without rebuilding the catalogue.
#[derive(Clone, Debug)]
struct GtaActivePatrol {
    cohort_id: u32,
    spec: CohortSpec,
}

/// What [`plan_gta_patrols`] decides for one tick.
#[derive(Debug, Default, PartialEq)]
struct GtaPatrolPlan {
    /// Cohorts the host retires to free room under the nearby body cap.
    dismiss: Vec<u32>,
    /// Indices into the pending queue, in activation order.
    spawn: Vec<usize>,
}

/// Deterministic patrol activation.
///
/// Rules, in order:
/// 1. The active contract's linked patrol always activates, even when the player
///    is farther than [`GTA_PATROL_SPAWN_RADIUS`]; an empty venue could never pay
///    the wipe. Contract guards are also never dismissed.
/// 2. Other patrols activate once the player is within the activation radius and
///    the nearby body budget allows them.
/// 3. When the budget is full, a queued patrol whose venue is at least 1 m
///    nearer than the farthest active patrol retires that patrol and takes its
///    place. Because a replacement must be nearer than its victim, the queue
///    cannot ping-pong on the same tick and a nearby venue cannot be starved.
fn plan_gta_patrols(
    pending: &[CohortSpec],
    active: &[(u32, CohortSpec, usize, Vec3)],
    player_pos: Vec3,
    contract: Option<MissionId>,
) -> GtaPatrolPlan {
    let mut plan = GtaPatrolPlan::default();
    let mut nearby_bots: usize = active
        .iter()
        .filter(|(_, _, bots, pos)| {
            *bots > 0 && pos.distance(player_pos) <= GTA_PATROL_NEARBY_RADIUS
        })
        .map(|(_, _, bots, _)| *bots)
        .sum();
    for (index, spec) in pending.iter().enumerate() {
        let base = Vec3::from(spec.pos) + Vec3::new(0.0, 0.0, 1.8);
        let distance = base.distance(player_pos);
        let required = contract.is_some() && spec.mission == contract;
        if !required && distance > GTA_PATROL_SPAWN_RADIUS {
            continue;
        }
        let size = spec.size.max(1) as usize;
        if nearby_bots + size <= GTA_PATROL_NEARBY_BOT_CAP {
            plan.spawn.push(index);
            if distance <= GTA_PATROL_NEARBY_RADIUS {
                nearby_bots += size;
            }
            continue;
        }
        let mut victim: Option<(usize, f32)> = None;
        for (slot, (cohort_id, active_spec, bots, pos)) in active.iter().enumerate() {
            if plan.dismiss.contains(cohort_id) || *bots == 0 {
                continue;
            }
            if contract.is_some() && active_spec.mission == contract {
                continue;
            }
            let active_distance = pos.distance(player_pos);
            if active_distance > GTA_PATROL_NEARBY_RADIUS {
                continue; // its bodies are outside the nearby budget
            }
            if active_distance < distance + 1.0 {
                continue;
            }
            if *bots + GTA_PATROL_NEARBY_BOT_CAP < nearby_bots + size {
                continue;
            }
            if victim.is_none_or(|(_, farthest)| active_distance > farthest) {
                victim = Some((slot, active_distance));
            }
        }
        match victim {
            Some((slot, _)) => {
                let (cohort_id, _, bots, pos) = &active[slot];
                plan.dismiss.push(*cohort_id);
                if pos.distance(player_pos) <= GTA_PATROL_NEARBY_RADIUS {
                    nearby_bots = nearby_bots.saturating_sub(*bots);
                }
                plan.spawn.push(index);
                if distance <= GTA_PATROL_NEARBY_RADIUS {
                    nearby_bots += size;
                }
            }
            // Mandatory contract guard: the venue may never stay empty.
            None if required => {
                plan.spawn.push(index);
                nearby_bots += size;
            }
            None => {}
        }
    }
    plan
}

impl GtaPropSite {
    /// Shot target: floor anchor raised to the physical mount.
    fn shot_center(&self) -> Vec3 {
        self.pos + Vec3::Y * self.mount_height.max(0.9)
    }

    fn interact_radius(&self) -> f32 {
        match self.kind {
            RobberyPropKind::Register | RobberyPropKind::Safe => 2.4,
            _ => 2.2,
        }
    }
}

/// Faction -> bot profile, rig and tint used by the Phase 4a cohort spawner.
fn gang_bot_setup(faction: GangFaction) -> (BotProfile, CharacterChoice, Vec3, f32) {
    match faction {
        GangFaction::NeonDragons => (
            BotProfile::NeonDragon,
            CharacterChoice::Punk,
            Vec3::new(1.0, 0.30, 0.55),
            1.0,
        ),
        GangFaction::KowloonChrome => (
            BotProfile::KowloonChrome,
            CharacterChoice::SciFi,
            Vec3::new(0.45, 0.72, 1.0),
            1.06,
        ),
        GangFaction::BlackLotus => (
            BotProfile::BlackLotus,
            CharacterChoice::Swat,
            Vec3::new(0.55, 0.35, 0.95),
            1.0,
        ),
    }
}

/// Deterministic per-member offset inside a cohort formation.
fn cohort_offset(index: u8, side: f32) -> Vec3 {
    const RING: [[f32; 2]; 4] = [[1.6, 0.4], [-1.4, 1.2], [0.4, -1.6], [-0.8, -1.2]];
    let [x, z] = RING[index as usize % RING.len()];
    Vec3::new(x + side, 0.05, z)
}

/// Selects the v0.2.2 character variants from the existing cohort slots:
/// the rooftop Black-Lotus watch gets Silver Fox plus bodyguards, while the
/// Neon Dragons pool fields a 2.0 m guard and a Cyber Runner courier.
fn gta_character_variant(
    faction: GangFaction,
    member: u8,
    size: u8,
    anchor_id: Option<&str>,
) -> GtaCharacterVariant {
    if faction == GangFaction::BlackLotus
        && anchor_id == Some("mission_inspection_rooftop")
        && member == 0
    {
        return GtaCharacterVariant::SilverFox;
    }
    if faction == GangFaction::NeonDragons {
        if member == 1 {
            return GtaCharacterVariant::TriadGuard;
        }
        if member == 2 && size >= 3 {
            return GtaCharacterVariant::CyberRunner;
        }
    }
    GtaCharacterVariant::FactionDefault
}

/// Stand-off used by `--gta-view` for the gang/event screenshot anchors.
fn gta_view_offset(anchor_id: &str) -> Vec3 {
    use crate::map_hk_cyberpunk::v022_gta_anchors as anchors;
    match anchor_id {
        "mission_inspection_l2_skybridge" | "event_vip_cash_drop_midlevels_plaza" => {
            Vec3::new(-7.0, 0.05, 0.0)
        }
        "mission_inspection_rooftop" => Vec3::new(-6.0, 0.05, 0.0),
        "event_turf_war_des_voeux_tramway" => Vec3::new(0.0, 0.05, 6.0),
        _ => {
            // Ground anchors: stand on the pavement behind the player-facing side.
            if anchors::anchor_by_id(anchor_id).is_some() {
                Vec3::new(0.0, 0.05, 5.0)
            } else {
                Vec3::ZERO
            }
        }
    }
}

fn alert_bots(bots: &mut [Bot], pos: Vec3, radius: f32) {
    for bot in bots {
        if bot.alive && bot.pos.distance(pos) <= radius {
            bot.alert_from_report(pos);
        }
    }
}

/// Shot interaction: a hit on a register/safe lock cracks it loudly; a hit on
/// CCTV, a security box or a breaker cuts that store's alarm link. Free function
/// so the fire path can call it while the renderer is borrowed.
fn apply_gta_prop_shot(
    gta: &mut GtaState,
    sites: &[GtaPropSite],
    bots: &mut [Bot],
    match_state: &mut MatchState,
    origin: Vec3,
    dir: Vec3,
) -> bool {
    let mut best: Option<(f32, &GtaPropSite)> = None;
    for site in sites {
        let radius = match site.kind {
            RobberyPropKind::Register | RobberyPropKind::Safe => 0.55,
            RobberyPropKind::Camera => 0.7,
            RobberyPropKind::SecurityBox => 0.55,
            RobberyPropKind::Breaker => 0.6,
            RobberyPropKind::BribeTerminal => 0.0,
        };
        if radius <= 0.0 {
            continue;
        }
        let hit = crate::modes::ray_sphere_hit(
            origin.to_array(),
            dir.to_array(),
            site.shot_center().to_array(),
            radius,
        );
        if let Some(t) = hit {
            if t <= 45.0 && best.as_ref().is_none_or(|(best_t, _)| t < *best_t) {
                best = Some((t, site));
            }
        }
    }
    let Some((_, site)) = best else {
        return false;
    };
    if site.kind.is_lootable() {
        let Some(outcome) = gta.breach_prop(site.id) else {
            return false;
        };
        match_state.killfeed.push((
            format!(
                "LOUD ALARM - {} CRACKED +${} - WANTED +1",
                site.label, outcome.cash
            ),
            6.0,
        ));
        match_state.status_banner = format!("LOUD ALARM - {} LOCK SHOT", site.label);
        alert_bots(bots, site.pos, 30.0);
        return true;
    }
    if !site.kind.is_security_device() || !gta.disable_prop(site.id) {
        return false;
    }
    let detail = if site.kind == RobberyPropKind::Breaker {
        "POWER CUT - CCTV LINK CUT"
    } else {
        "ALARM LINK CUT"
    };
    match_state
        .killfeed
        .push((format!("{} - {}", site.label, detail), 6.0));
    match_state.status_banner = format!("{} DISABLED - {detail}", site.label);
    true
}

/// Phase 4b: player bullets that hit the van trip the ambush and, when they
/// land on the rear half, chew through the door health.
fn apply_gta_transport_shot(
    gta: &mut GtaState,
    bots: &mut [Bot],
    match_state: &mut MatchState,
    origin: Vec3,
    dir: Vec3,
) -> Vec<GtaEvent> {
    let Some(transport) = gta.transport() else {
        return Vec::new();
    };
    if matches!(
        transport.phase,
        TransportPhase::HaulSecured | TransportPhase::Escaped
    ) {
        return Vec::new();
    }
    let center = Vec3::from(transport.pos) + Vec3::Y * 1.35;
    let Some(dist) =
        crate::modes::ray_sphere_hit(origin.to_array(), dir.to_array(), center.to_array(), 2.6)
    else {
        return Vec::new();
    };
    if dist > 60.0 {
        return Vec::new();
    }
    let forward = Vec3::new(transport.yaw.sin(), 0.0, transport.yaw.cos());
    let hit = origin + dir * dist;
    let local_forward = (hit - center).dot(forward);
    let was_en_route = transport.phase == TransportPhase::EnRoute;
    let van_pos = Vec3::from(transport.pos);
    let mut events = Vec::new();
    if local_forward <= 0.25 {
        events.extend(gta.damage_transport_doors(crate::modes::GTA_TRANSPORT_DOOR_SHOT_DAMAGE));
        if let Some(transport) = gta.transport() {
            match transport.phase {
                TransportPhase::DoorsOpen | TransportPhase::HaulSecured => {
                    match_state
                        .killfeed
                        .push((String::from("REAR DOORS TORN OPEN - CARGO SPILLED"), 6.0));
                }
                _ => {
                    match_state.killfeed.push((
                        format!(
                            "REAR DOORS HIT - ARMOR {:.0}%",
                            transport.doors_fraction() * 100.0
                        ),
                        3.0,
                    ));
                }
            }
        }
    } else {
        // Body/front hits only arm the ambush.
        events.extend(gta.damage_transport_doors(0.1));
    }
    if was_en_route
        && gta
            .transport()
            .is_some_and(|t| t.phase != TransportPhase::EnRoute)
    {
        alert_bots(bots, van_pos, 40.0);
        match_state.status_banner = String::from("ARMORED VAN HIT - ESCORTS DEPLOYING - WANTED UP");
    }
    events
}

/// Phase 4b armoured van actor. Composed from the shared unit box/sphere meshes
/// so it needs no new art: armoured cargo body, cab, four wheels, glass and two
/// rear doors that swing open once the door health hits zero.
fn append_transport_draws(
    assets: &MapAssets,
    transport: &ArmoredTransport,
    out: &mut Vec<DrawCmd>,
) {
    let base =
        Mat4::from_translation(Vec3::from(transport.pos)) * Mat4::from_rotation_y(transport.yaw);
    let mut push = |local: Vec3, size: Vec3, mesh: usize, mat: usize, tint: Vec3, shadow: bool| {
        out.push(DrawCmd {
            mesh_id: mesh,
            material_id: mat,
            model: base * Mat4::from_translation(local) * Mat4::from_scale(size),
            tint,
            snow_weight: 0.0,
            cast_shadow: shadow,
        });
    };
    let body = Vec3::new(0.50, 0.57, 0.66);
    let cab = Vec3::new(0.38, 0.45, 0.56);
    // Armoured cargo box + cab + roof lip + bumper.
    push(
        Vec3::new(0.0, 1.45, -0.55),
        Vec3::new(2.20, 1.90, 3.50),
        assets.box_mesh,
        assets.mat_metal,
        body,
        true,
    );
    push(
        Vec3::new(0.0, 1.25, 1.85),
        Vec3::new(2.05, 1.35, 1.55),
        assets.box_mesh,
        assets.mat_metal,
        cab,
        true,
    );
    push(
        Vec3::new(0.0, 2.38, 1.45),
        Vec3::new(1.90, 0.18, 1.90),
        assets.box_mesh,
        assets.mat_metal,
        body * 0.8,
        true,
    );
    push(
        Vec3::new(0.0, 0.62, 2.68),
        Vec3::new(2.10, 0.36, 0.32),
        assets.box_mesh,
        assets.mat_gun_dark,
        Vec3::new(0.10, 0.11, 0.12),
        true,
    );
    // Windshield.
    push(
        Vec3::new(0.0, 1.78, 2.60),
        Vec3::new(1.72, 0.52, 0.10),
        assets.box_mesh,
        assets.mat_glass,
        Vec3::new(0.16, 0.30, 0.40),
        false,
    );
    // Four wheels.
    for &x in &[-1.02f32, 1.02] {
        for &z in &[-1.55f32, 1.55] {
            push(
                Vec3::new(x, 0.36, z),
                Vec3::new(0.20, 0.40, 0.40),
                assets.sphere_mesh,
                assets.mat_gun_dark,
                Vec3::new(0.07, 0.07, 0.08),
                true,
            );
        }
    }
    // Tail lights.
    for &x in &[-0.78f32, 0.78] {
        push(
            Vec3::new(x, 2.10, -2.34),
            Vec3::new(0.28, 0.18, 0.10),
            assets.box_mesh,
            assets.mat_spark_dot,
            Vec3::new(1.8, 0.15, 0.10),
            false,
        );
    }
    // Amber hazard strobe while the ambush is live.
    if matches!(
        transport.phase,
        TransportPhase::Ambushed | TransportPhase::DoorsOpen
    ) {
        push(
            Vec3::new(0.0, 2.75, 0.55),
            Vec3::new(0.22, 0.22, 0.22),
            assets.sphere_mesh,
            assets.mat_spark_dot,
            Vec3::new(2.0, 0.75, 0.10),
            false,
        );
    }
    drop(push);
    // Recessed cargo bay face: reads as the open hold once the doors swing.
    out.push(DrawCmd {
        mesh_id: assets.box_mesh,
        material_id: assets.mat_spark_dot,
        model: base
            * Mat4::from_translation(Vec3::new(0.0, 1.42, -2.42))
            * Mat4::from_scale(Vec3::new(1.90, 1.68, 0.08)),
        tint: Vec3::new(0.85, 0.55, 0.20),
        snow_weight: 0.0,
        cast_shadow: false,
    });
    // Cash stacks visible inside the hold while it is open.
    if matches!(
        transport.phase,
        TransportPhase::DoorsOpen | TransportPhase::HaulSecured
    ) || (transport.phase == TransportPhase::Escaped && !transport.loot.is_empty())
    {
        for index in 0..4 {
            out.push(DrawCmd {
                mesh_id: assets.box_mesh,
                material_id: assets.mat_spark_dot,
                model: base
                    * Mat4::from_translation(Vec3::new(index as f32 * 0.42 - 0.63, 0.92, -2.40))
                    * Mat4::from_scale(Vec3::new(0.30, 0.24, 0.18)),
                tint: Vec3::new(2.0, 1.55, 0.45),
                snow_weight: -1.0,
                cast_shadow: false,
            });
        }
    }
    // Rear doors: two hinged panels, swung outward once the cargo spills.
    let doors_open = matches!(
        transport.phase,
        TransportPhase::DoorsOpen | TransportPhase::HaulSecured
    ) || (transport.phase == TransportPhase::Escaped
        && !transport.loot.is_empty());
    for &hinge_x in &[-0.98f32, 0.98] {
        let direction = if hinge_x < 0.0 { 1.0 } else { -1.0 };
        let swing = if doors_open { direction * 2.35 } else { 0.0 };
        let hinge =
            Mat4::from_translation(Vec3::new(hinge_x, 1.42, -2.34)) * Mat4::from_rotation_y(swing);
        let panel = hinge
            * Mat4::from_translation(Vec3::new(-hinge_x * 0.5, 0.0, 0.0))
            * Mat4::from_scale(Vec3::new(0.94, 1.85, 0.14));
        out.push(DrawCmd {
            mesh_id: assets.box_mesh,
            material_id: if doors_open {
                assets.mat_spark_dot
            } else {
                assets.mat_metal
            },
            model: base * panel,
            tint: if doors_open {
                Vec3::new(1.15, 0.62, 0.24)
            } else {
                body * 0.9
            },
            snow_weight: 0.0,
            cast_shadow: true,
        });
    }
    // Spilled cargo: glowing cash bundles and intel crates on the road.
    for loot in transport.loot.iter().filter(|loot| !loot.taken) {
        let (size, tint) = match loot.kind {
            TransportLootKind::CashBundle => {
                (Vec3::new(0.62, 0.30, 0.44), Vec3::new(2.2, 1.75, 0.55))
            }
            TransportLootKind::IntelCrate => {
                (Vec3::new(0.72, 0.56, 0.64), Vec3::new(0.45, 1.7, 2.2))
            }
        };
        out.push(DrawCmd {
            mesh_id: assets.box_mesh,
            material_id: assets.mat_spark_dot,
            model: Mat4::from_translation(Vec3::from(loot.pos))
                * Mat4::from_rotation_y(transport.yaw)
                * Mat4::from_scale(size),
            tint,
            snow_weight: -1.0,
            cast_shadow: false,
        });
    }
}

/// Camera yaw/pitch that looks from `camera` at `target`, matching the
/// `--cam-yaw` / `--cam-pitch` free-camera convention.
fn look_at_ypr(camera: Vec3, target: Vec3) -> (f32, f32) {
    let dir = (target - camera).normalize_or_zero();
    let yaw = (-dir.x).atan2(-dir.z);
    let pitch = dir.y.clamp(-1.0, 1.0).asin();
    (yaw, pitch)
}

fn gta_event_area(
    anchor: usize,
) -> Option<&'static crate::map_hk_cyberpunk::v022_gta_anchors::EventArea> {
    let areas = crate::map_hk_cyberpunk::v022_gta_anchors::event_areas();
    if areas.is_empty() {
        None
    } else {
        areas.get(anchor % areas.len())
    }
}

/// Journal rows follow [`crate::modes::FixerId::ALL`] order.
///
/// The ledger owns the mapping; an index past the table is `None` instead of
/// silently falling back to the first fixer.
fn fixer_id_for_index(index: usize) -> Option<MissionId> {
    w4_ledger::fixer_contract(index)
}

/// Anchor id a contract objective resolves to.
///
/// The W4 ledger v2 (`w4_ledger::MISSION_STAGES`) is the only table now: it
/// carries the anchor id, the deck the marker sits on and the interaction gate,
/// so a moved district rebinds one row instead of editing a second list.
fn gta_objective_anchor_id(mission: MissionId, stage: u32) -> Option<&'static str> {
    w4_ledger::stage_anchor_id(mission, stage)
}

/// Maps a Phase 2 contract objective onto a Phase 3a mission anchor (the four
/// catalogue missions stand in for the Fixer GLB vignettes until Phase 3).
fn gta_objective_anchor(mission: MissionId, stage: u32) -> Option<Vec3> {
    let id = gta_objective_anchor_id(mission, stage)?;
    crate::map_hk_cyberpunk::v022_gta_anchors::anchor_by_id(id).map(|anchor| anchor.pos)
}

/// v0.2.6 W3 W4: manifest owner selector and packaged map-input preflight.
///
/// One switch per accepted district lets QA reject a district without rolling
/// back the other four: `permits(district)` gates the minimap document, the
/// editor world and the packaged preflight, while the compiled world keeps all
/// five (the data is never destroyed by the switch).
mod w4_manifest {
    use std::path::PathBuf;

    /// The five accepted districts, in D1-D5 order.
    pub const DISTRICTS: [&'static str; 5] = [
        "sheung_wan",
        "central",
        "admiralty",
        "wan_chai",
        "mid_levels",
    ];

    /// One switch per district; the release surface always permits all five.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct DistrictSelector {
        rejected: Vec<&'static str>,
    }

    impl DistrictSelector {
        /// All five districts enabled. This is the only constructor a release
        /// binary can reach: the masking path is `cfg(test)`-only.
        pub fn all_enabled() -> Self {
            Self::default()
        }

        /// Rejects exactly one district. Test-only: no shipped flag or
        /// environment variable can call this.
        #[cfg(test)]
        pub fn reject(district: &str) -> Result<Self, String> {
            Self::all_enabled().set(district, false)
        }

        /// Sets one district on or off, refusing to disable every district.
        /// Test-only, like [`Self::reject`].
        #[cfg(test)]
        pub fn set(mut self, district: &str, enabled: bool) -> Result<Self, String> {
            let Some(canonical) = DISTRICTS.iter().copied().find(|id| *id == district) else {
                return Err(format!(
                    "'{district}' is not one of {}",
                    DISTRICTS.join(", ")
                ));
            };
            self.rejected.retain(|id| *id != canonical);
            if !enabled {
                self.rejected.push(canonical);
            }
            if self.rejected.len() == DISTRICTS.len() {
                return Err("the owner selector cannot reject all five districts".into());
            }
            Ok(self)
        }

        /// True when the district's detail and routes may be consumed.
        pub fn permits(&self, district: &str) -> bool {
            !self.rejected.iter().any(|id| *id == district)
        }

        /// Rejected districts, D1-D5 order.
        pub fn rejected(&self) -> impl Iterator<Item = &'static str> + '_ {
            DISTRICTS
                .iter()
                .copied()
                .filter(|district| !self.permits(district))
        }

        /// One-line startup/HUD summary.
        pub fn summary(&self) -> String {
            format!(
                "owner selector: {}/{} districts on (off: {})",
                DISTRICTS.len() - self.rejected.len(),
                DISTRICTS.len(),
                {
                    let off: Vec<&str> = self.rejected().collect();
                    if off.is_empty() {
                        "none".to_string()
                    } else {
                        off.join(", ")
                    }
                }
            )
        }
    }

    /// Map documents the packaged executable resolved through `assets/`.
    #[derive(Clone, Debug)]
    pub struct PackagedMapInputs {
        pub metamap: PathBuf,
        pub lots: PathBuf,
        pub fixture: PathBuf,
        pub digest: String,
        pub chunks: usize,
        pub parcels: usize,
        pub entrances: usize,
        pub chunks_match: bool,
        pub parcels_match: bool,
        pub entrances_match: bool,
    }

    /// Resolves the three map inputs next to the packaged executable and proves
    /// the shipped fixture is the compiled one.
    ///
    /// Every path goes through [`crate::runtime_paths`]; no source-tree path and
    /// no private reference art is read. A missing input or a digest mismatch is
    /// an error, never a silent fallback.
    pub fn preflight_map_inputs() -> Result<PackagedMapInputs, String> {
        preflight_map_inputs_at(crate::runtime_paths::RuntimePaths::global())
    }

    /// Preflight against an explicit resolver (the packaged-run test builds a
    /// throwaway `dist/` and drives this without touching the dev tree).
    pub fn preflight_map_inputs_at(
        paths: &crate::runtime_paths::RuntimePaths,
    ) -> Result<PackagedMapInputs, String> {
        use crate::city_chunks::district_plan;

        let mut missing = Vec::new();
        let mut resolve = |relative: &str| {
            paths.resolve(relative).unwrap_or_else(|| {
                missing.push(relative.to_string());
                paths.root().join(relative)
            })
        };
        let metamap = resolve("assets/maps/hk_downtown/metamap.json");
        let lots = resolve("assets/maps/hk_downtown/building_lots.json");
        let fixture = resolve("assets/maps/hk_downtown/v024_world_fixture.json");
        if !missing.is_empty() {
            return Err(format!(
                "packaged map inputs missing under {}: {}",
                paths.root().display(),
                missing.join(", ")
            ));
        }

        let text = std::fs::read_to_string(&fixture)
            .map_err(|err| format!("{}: {err}", fixture.display()))?;
        let document: serde_json::Value = serde_json::from_str(&text)
            .map_err(|err| format!("{}: not JSON: {err}", fixture.display()))?;
        let digest = document
            .get("digest")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| format!("{}: no compiled digest", fixture.display()))?
            .to_string();
        let compiled = district_plan::compile();
        if digest != compiled.digest() {
            return Err(format!(
                "{}: digest {digest} is not the compiled {}",
                fixture.display(),
                compiled.digest()
            ));
        }
        let districts = document
            .get("districts")
            .ok_or_else(|| format!("{}: no districts block", fixture.display()))?;
        let count = |key: &str| {
            districts
                .get(key)
                .and_then(serde_json::Value::as_array)
                .map_or(0, Vec::len)
        };
        let chunks = count("chunks");
        let parcels = count("parcels");
        let entrances = count("entrances");
        Ok(PackagedMapInputs {
            metamap,
            lots,
            fixture,
            digest,
            chunks,
            parcels,
            entrances,
            chunks_match: chunks == compiled.districts.chunks.len(),
            parcels_match: parcels == compiled.districts.parcels.len(),
            entrances_match: entrances == compiled.districts.entrances.len(),
        })
    }
    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn one_switch_per_district_keeps_the_other_four_on() {
            // Release path: `all_enabled` is the only reachable constructor and
            // permits every district.
            let shipped = DistrictSelector::all_enabled();
            assert_eq!(shipped.rejected().count(), 0);
            assert!(shipped.summary().contains("5/5"));
            for district in DISTRICTS {
                assert!(shipped.permits(district), "{district} ships enabled");
            }

            // Internal capability retained for tests (`cfg(test)` only), used
            // here to prove the four-district rehearsal.
            let rejected = DistrictSelector::reject("sheung_wan").expect("internal switch");
            assert_eq!(rejected.rejected().collect::<Vec<_>>(), vec!["sheung_wan"]);
            for district in ["central", "admiralty", "wan_chai", "mid_levels"] {
                assert!(rejected.permits(district), "{district} stays on");
            }
            assert!(!rejected.permits("sheung_wan"));
            assert!(rejected.summary().contains("4/5"));

            assert!(DistrictSelector::all_enabled().set("d1", false).is_err());
            let mut all_off = DistrictSelector::all_enabled();
            for district in DISTRICTS {
                match all_off.set(district, false) {
                    Ok(next) => all_off = next,
                    Err(err) => {
                        assert!(err.contains("all five"), "{err}");
                        return;
                    }
                }
            }
            panic!("rejecting every district must be refused");
        }

        #[test]
        fn host_consumers_share_one_compiled_id_set() {
            use crate::city_chunks::district_plan;
            use crate::editor::compiled_saved_id;

            let compiled = district_plan::compile();
            let selector = DistrictSelector::all_enabled();
            let (_, index) = crate::minimap_data::build_compiled_minimap(
                &selector,
                crate::city_chunks::active_metamap(),
                &[],
            )
            .expect("compiled minimap");
            assert_eq!(index.chunk_ids.len(), compiled.districts.chunks.len());

            let metamap = crate::runtime_paths::asset_path("assets/maps/hk_downtown/metamap.json");
            let lots =
                crate::runtime_paths::asset_path("assets/maps/hk_downtown/building_lots.json");
            let world = crate::editor::world::EditorWorld::load_from_paths(&metamap, &lots, &[])
                .expect("editor world");
            assert_eq!(world.districts, compiled.districts.accepted);
            let resolved = world
                .all_entities()
                .filter(|entity| entity.kind == crate::editor::EntityKind::Building)
                .filter(|entity| {
                    compiled_saved_id(&entity.id)
                        .and_then(|id| compiled.ledger_row(&id).map(|_| ()))
                        .is_some()
                })
                .count();
            assert!(
                resolved >= 200,
                "editor lot ids resolve through the compiled ledger: {resolved}"
            );
            assert!(
                world.retired_slots >= 1,
                "the retired bay is skipped, not moved"
            );

            let inputs = preflight_map_inputs().expect("packaged preflight");
            assert_eq!(inputs.chunks, compiled.districts.chunks.len());
            assert_eq!(inputs.parcels, compiled.districts.parcels.len());
            assert_eq!(inputs.entrances, compiled.districts.entrances.len());
            assert_eq!(
                crate::minimap_data::COMPILED_MARKER_IDS.len(),
                index.marker_ids.len(),
                "the minimap resolves every ledger marker id"
            );
        }

        #[test]
        fn packaged_dist_resolves_the_compiled_fixture_without_the_dev_tree() {
            let dist = std::env::temp_dir().join(format!(
                "gtcsa_w4_manifest_{}_{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ));
            let maps = dist.join("assets/maps/hk_downtown");
            std::fs::create_dir_all(&maps).expect("dist map dir");
            std::fs::write(dist.join("GTCSA"), b"placeholder").expect("dist exe");
            let source = crate::runtime_paths::dev_root().join("assets/maps/hk_downtown");
            for name in [
                "metamap.json",
                "building_lots.json",
                "v024_world_fixture.json",
            ] {
                std::fs::copy(source.join(name), maps.join(name)).expect("copy map input");
            }
            let paths = crate::runtime_paths::RuntimePaths::discover(Some(dist.clone()), None);
            let inputs = preflight_map_inputs_at(&paths).expect("packaged preflight");
            let canonical = std::fs::canonicalize(&dist).expect("canonical dist");
            assert!(inputs.fixture.starts_with(&canonical));
            assert!(inputs.metamap.starts_with(&canonical));
            assert!(inputs.lots.starts_with(&canonical));
            assert_eq!(
                inputs.digest,
                crate::city_chunks::district_plan::compile().digest()
            );
            assert!(inputs.chunks_match && inputs.parcels_match && inputs.entrances_match);
            assert_eq!(
                (inputs.chunks, inputs.parcels, inputs.entrances),
                (60, 39, 81)
            );

            // A packaged tree without the fixture fails; nothing falls back to
            // the source tree.
            std::fs::remove_file(maps.join("v024_world_fixture.json")).expect("remove fixture");
            let err = preflight_map_inputs_at(&paths).expect_err("missing fixture is fatal");
            assert!(err.contains("v024_world_fixture.json"), "{err}");
            let _ = std::fs::remove_dir_all(&dist);
        }
    }
}

/// W4 anchor ledger v2 — the checked binding table for the v0.2.6 district rebuild.
///
/// Wave 1 ([`docs/v0.2.6-w4-id-inventory.md`]) listed every identifier the open
/// city binds to. This module turns that inventory into data the compiler and
/// the tests can read:
///
/// * one row per mission start / stage / finish, marker, interaction volume,
///   fixer spawn (facing + destination), cohort origin (member offsets),
///   patrol waypoint, cleanup bound, active mission, save id and editor
///   override;
/// * every row names the **deck** it lives on ([`Surface`]), so an interaction
///   is gated by the surface the marker sits on, not by a 3-D sphere around it;
/// * every rebindable id carries a [`RebindRecord`] — old id -> venue / door /
///   lane + surface + local offset + facing + approach route + displacement
///   rule. There is deliberately **no** nearest-XZ lookup and no silent origin
///   fallback: an unknown id is an error, never the closest match.
///
/// Slice 1 only: the V patch request, the compiled W1 ids and the pilot
/// selector are a later slice and are not pre-empted here.
#[allow(dead_code)] // audit surface is exercised by tests, not by the frame loop
mod w4_ledger {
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
        let mission: Vec<&w1_import::ParityRow> =
            chain.parity.rows_of(ParityKind::Mission).collect();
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
}

#[cfg(test)]
mod w4_ledger_tests {
    use super::*;
    use crate::map_hk_cyberpunk as hk;
    use crate::w4_ledger::{self, FacingRule, LedgerKind};

    fn angle_gap(a: f32, b: f32) -> f32 {
        let two_pi = std::f32::consts::TAU;
        (a - b + std::f32::consts::PI).rem_euclid(two_pi) - std::f32::consts::PI
    }

    #[test]
    fn ledger_v2_counts_every_kind_and_leaves_no_active_id_unresolved() {
        let audit = w4_ledger::audit();
        assert!(
            audit.unresolved.is_empty(),
            "unresolved ledger rows: {:#?}",
            audit.unresolved
        );

        let expected = [
            (LedgerKind::MissionStart, 4),
            (LedgerKind::MissionStage, 12),
            (LedgerKind::MissionFinish, 4),
            (LedgerKind::Marker, 14),
            (LedgerKind::InteractionVolume, 3),
            (LedgerKind::NpcSpawn, 4),
            (LedgerKind::CohortOrigin, 6),
            (LedgerKind::PatrolWaypoint, 41),
            (LedgerKind::CleanupBound, 6),
            (LedgerKind::ActiveMission, 4),
            (LedgerKind::SaveId, 1),
            (LedgerKind::EditorOverride, 1),
        ];
        for (kind, count) in expected {
            assert_eq!(audit.count(kind), count, "{} rows", kind.as_str());
        }
        assert_eq!(audit.total(), 100, "ledger v2 row total");
        assert_eq!(audit.deferred.len(), 2, "documented world-ledger defects");
    }

    #[test]
    fn every_active_mission_starts_stages_and_finishes_on_its_own_deck() {
        for active in w4_ledger::ACTIVE_MISSIONS {
            let start = w4_ledger::MISSION_STARTS
                .iter()
                .find(|row| row.mission == active.mission)
                .expect("start row");
            assert!(
                w4_ledger::surface(start.surface_id).is_ok(),
                "{} start has no deck",
                active.id
            );
            for stage in 0..active.mission.objectives().len() as u32 {
                let row = w4_ledger::stage_row(active.mission, stage).expect("stage row");
                let anchor = hk::anchor_by_id(row.anchor_id).expect("stage anchor");
                // The row, its anchor and its deck agree, so the gate measures
                // the marker's own surface instead of a catalogue layer guess.
                assert!(
                    (anchor.pos.y - w4_ledger::surface(row.surface_id).unwrap().deck_y).abs()
                        <= 1.4,
                    "{} stage {stage} sits off its declared deck",
                    active.mission.title()
                );
            }
            let finish = w4_ledger::MISSION_FINISHES
                .iter()
                .find(|row| row.mission == active.mission)
                .expect("finish row");
            assert_eq!(finish.payout_total, active.mission.payout().total());
            assert_eq!(finish.payout_reputation, active.mission.payout().reputation);
        }
    }

    #[test]
    fn rebind_records_are_exact_match_and_never_fall_back() {
        // Exact id only: no case folding, no trimming, no nearest-XZ lookup.
        for probe in [
            "mission_neon_dragon_cashier ",
            "MISSION_NEON_DRAGON_CASHIER",
            "mission_neon_dragon_cashie",
            "nearest:mission_neon_dragon_cashier",
        ] {
            assert!(
                w4_ledger::rebind(probe).is_err(),
                "{probe:?} must not resolve by proximity or normalisation"
            );
        }

        for record in w4_ledger::REBINDS {
            let resolved = w4_ledger::rebind(record.old_id)
                .unwrap_or_else(|err| panic!("{} must resolve: {err}", record.old_id));
            assert_ne!(
                resolved.pos,
                Vec3::ZERO,
                "{} rebind fell back to the world origin",
                record.old_id
            );
            assert_eq!(resolved.surface.id, record.surface_id);
            assert!(
                !resolved.approach_route.is_empty(),
                "{} lost its approach route",
                record.old_id
            );
            let anchor = hk::anchor_by_id(record.old_id).expect("rebind anchor");
            assert!(
                (anchor.pos - resolved.pos).length() <= 1e-3,
                "{} overlay drifted from its anchor",
                record.old_id
            );
            match record.facing_rule {
                FacingRule::FacesApproach => {
                    let expected = w4_ledger::approach_facing(record, resolved.pos)
                        .expect("approach-facing record needs a route step it can face");
                    assert!(
                        angle_gap(expected, resolved.facing_yaw).abs() <= 1e-3,
                        "{} facing {:.4} drifted from the approach {:.4}",
                        record.old_id,
                        resolved.facing_yaw,
                        expected
                    );
                }
                FacingRule::FacesDestination => {
                    let fixer = hk::fixer(record.old_id).expect("fixer anchor");
                    let spawn = hk::gta_spawn_point().expect("GTA spawn");
                    let facing = spawn - fixer.anchor.pos;
                    let expected = facing.x.atan2(facing.z);
                    assert!(
                        angle_gap(expected, resolved.facing_yaw).abs() <= 1e-3,
                        "{} facing {:.4} drifted from the spawner {:.4}",
                        record.old_id,
                        resolved.facing_yaw,
                        expected
                    );
                }
            }
        }

        // A structurally valid record without a displacement rule is refused.
        let mut unauthored = w4_ledger::REBINDS[0];
        unauthored.displacement = w4_ledger::DisplacementRule::Unauthored;
        let err = w4_ledger::resolve_record(&unauthored)
            .expect_err("an unauthored displacement must be rejected");
        assert!(err.contains("displacement"), "unexpected error: {err}");

        // A record whose route names an id nobody owns is refused too.
        let mut broken_route = w4_ledger::REBINDS[0];
        broken_route.approach_route = &["wp_does_not_exist"];
        assert!(w4_ledger::resolve_record(&broken_route).is_err());
    }

    #[test]
    fn standing_under_a_stacked_marker_completes_nothing_and_starts_no_dialogue() {
        // Stacked objective: the Neon Dragon cashier marker is on the upper
        // floor (3.55 m) directly above the ground floor deck (0.20 m).
        let cashier = hk::anchor_by_id("mission_neon_dragon_cashier").expect("cashier anchor");
        let under_cashier = Vec3::new(cashier.pos.x, 0.20, cashier.pos.z);
        assert!(
            (cashier.pos.y - under_cashier.y) >= 3.0,
            "the probe must stand on the deck below the marker"
        );
        assert!(
            hk::gta_deck_is_reachable(under_cashier, 0.20),
            "the ground floor probe must be a reachable deck"
        );
        // Legacy rule: a 3-D sphere around the marker already reaches here, so
        // this used to complete the objective from underneath the floor.
        assert!(
            under_cashier.distance(cashier.pos) <= 5.0,
            "the regression guard needs the legacy radius to reach the probe"
        );
        assert!(
            !w4_ledger::objective_reached(MissionId::NeonShakedown, 1, under_cashier),
            "standing directly under the cashier marker completed the objective"
        );
        assert!(
            w4_ledger::objective_reached(MissionId::NeonShakedown, 1, cashier.pos),
            "the marker must stay usable on its own deck"
        );

        // Stacked dialogue: Zero-Nine stands on the roof deck (18.10 m); the
        // L3 deck (16.25 m) directly beneath him is inside the old radius.
        let fixer_index = w4_ledger::NPC_SPAWNS
            .iter()
            .position(|row| row.npc_id == "fixer_zero_nine")
            .expect("zero-nine row");
        assert!(w4_ledger::fixer_row(fixer_index).unwrap().npc_id == "fixer_zero_nine");
        let zero_nine = hk::fixer("fixer_zero_nine").expect("zero-nine anchor");
        let under_fixer = Vec3::new(zero_nine.anchor.pos.x, 16.25, zero_nine.anchor.pos.z);
        assert!(
            hk::gta_deck_is_reachable(under_fixer, 0.20),
            "the L3 deck probe must be a reachable deck"
        );
        assert!(
            under_fixer.distance(zero_nine.anchor.pos) <= zero_nine.anchor.radius.max(3.0),
            "the regression guard needs the legacy radius to reach the probe"
        );
        assert!(
            !w4_ledger::fixer_reached(fixer_index, under_fixer),
            "standing directly under the rooftop fixer started dialogue"
        );
        assert!(
            w4_ledger::fixer_reached(fixer_index, zero_nine.anchor.pos),
            "the fixer must stay talkable on his own deck"
        );

        // Every other stacked pair in the ledger behaves the same way: a probe
        // on the lower deck never satisfies the upper row.
        for upper in w4_ledger::MARKERS {
            let Ok(deck) = w4_ledger::surface(upper.surface_id) else {
                panic!("{} has no deck", upper.id);
            };
            for lower in w4_ledger::SURFACES {
                if lower.deck_y + 2.0 > deck.deck_y {
                    continue;
                }
                let probe = Vec3::new(deck.deck_y - 3.35, 0.0, 0.0);
                let row_pos = Vec3::new(probe.x, deck.deck_y, probe.z);
                if lower.id == deck.id {
                    continue;
                }
                assert!(
                    !w4_ledger::Gate::OBJECTIVE.admits(deck, row_pos, probe),
                    "{} admits a player standing {:.2} m below it",
                    upper.id,
                    deck.deck_y - lower.deck_y
                );
            }
        }
    }

    #[test]
    fn save_and_editor_rows_match_the_files_they_describe() {
        // Save id: the persisted profile keys are exactly the row's field list.
        let profile =
            serde_json::to_value(crate::modes::GtaProfile::default()).expect("profile serialises");
        let mut keys: Vec<&str> = profile
            .as_object()
            .expect("profile object")
            .keys()
            .map(String::as_str)
            .collect();
        let mut declared: Vec<&str> = w4_ledger::SAVE_IDS[0].fields.to_vec();
        keys.sort_unstable();
        declared.sort_unstable();
        assert_eq!(keys, declared, "save id fields drifted from GtaProfile");

        // Editor override: the committed file still applies that exact op.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/maps/hk_downtown/editor_overrides.json");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("{} unreadable: {err}", path.display()));
        let json: serde_json::Value = serde_json::from_str(&text).expect("override json");
        assert_eq!(
            json["base_layout_revision"].as_str(),
            Some(w4_ledger::EDITOR_OVERRIDES[0].layout_revision)
        );
        let ops = json["ops"].as_array().expect("ops array");
        let row = &w4_ledger::EDITOR_OVERRIDES[0];
        let op = ops
            .iter()
            .find(|op| op["id"].as_str() == Some(row.id))
            .unwrap_or_else(|| panic!("editor op {} is gone", row.id));
        assert_eq!(op["op"].as_str(), Some(row.op));
        assert_eq!(op["kind"].as_str(), Some(row.kind));
        assert_eq!(op["archetype"].as_str(), Some(row.archetype));
        let pos = op["pos"].as_array().expect("op pos");
        for (index, expected) in [row.pos.x, row.pos.y, row.pos.z].into_iter().enumerate() {
            let stored = pos[index].as_f64().expect("op pos component");
            assert!(
                (stored - f64::from(expected)).abs() <= 1e-4,
                "editor pos[{index}] is {stored}, ledger says {expected}"
            );
        }
    }

    #[test]
    fn compiled_id_hook_binds_every_ledger_city_id() {
        let hook = w4_ledger::compiled_hook();
        println!(
            "[w4] hook stages_ok={} patrol={}/{} mission={} editor={} catalogue_only={} layout={} unresolved={}",
            hook.stages_ok,
            hook.patrol_resolved,
            w4_ledger::PATROL_WAYPOINTS.len(),
            hook.mission_resolved,
            hook.editor_resolved,
            hook.catalogue_only,
            hook.layout_revision,
            hook.unresolved.len()
        );
        assert!(
            hook.stages_ok,
            "an imported stage failed: {:#?}",
            hook.unresolved
        );
        assert!(
            hook.unresolved.is_empty(),
            "unresolved compiled bindings: {:#?}",
            hook.unresolved
        );
        assert_eq!(
            hook.patrol_resolved,
            w4_ledger::PATROL_WAYPOINTS.len(),
            "every patrol waypoint must resolve through the imported graph"
        );
        assert!(
            hook.mission_resolved >= 9,
            "only {} mission anchors resolved through the imported table",
            hook.mission_resolved
        );
        assert_eq!(hook.editor_resolved, 1, "the saved editor op must resolve");
        assert_eq!(
            hook.layout_revision,
            w4_ledger::EDITOR_OVERRIDES[0].layout_revision,
            "the imported layout revision must match the ledger's override"
        );
        // `cash_route_*` / `fixer_*` / `event_*` are v0.2.2 catalogue anchors,
        // not city-chain ids: counted, never invented as compiled ones.
        assert!(hook.catalogue_only > 0);
        assert!(hook.ok());
    }

    #[test]
    fn deferred_world_ledger_targets_stay_documented_and_unused() {
        use crate::city_chunks::district_plan::{MigrationStatus, compile};

        let world = compile();
        let known: std::collections::HashSet<&str> =
            world.ledger.iter().map(|row| row.id.as_str()).collect();
        let dangling: Vec<&str> = world
            .ledger
            .iter()
            .filter(|row| row.status != MigrationStatus::Retired)
            .filter_map(|row| row.target.as_deref())
            .filter(|target| !known.contains(target))
            .collect();
        for target in &dangling {
            assert!(
                w4_ledger::DEFERRED_LEDGER_TARGETS
                    .iter()
                    .any(|(id, _)| id == target),
                "undocumented dangling world-ledger target {target}"
            );
        }
        // None of the deferred ids is an active binding of ledger v2.
        for (target, _) in w4_ledger::DEFERRED_LEDGER_TARGETS {
            assert!(
                w4_ledger::rows()
                    .iter()
                    .all(|row| row.anchor_id != Some(target)),
                "deferred id {target} is used by an active ledger row"
            );
        }
    }
}

#[cfg(test)]
mod character_demo_tests {
    use super::*;

    #[test]
    fn every_contract_objective_is_reachable_from_the_gta_spawn() {
        use crate::map_hk_cyberpunk as hk;
        let spawn = hk::gta_spawn_point().expect("HK map exposes a GTA storefront spawn");
        for mission in MissionId::ALL {
            let objectives = mission.objectives();
            for stage in 0..objectives.len() as u32 {
                let id = gta_objective_anchor_id(mission, stage).unwrap_or_else(|| {
                    panic!("{} objective {stage} has no anchor id", mission.title())
                });
                let anchor = hk::anchor_by_id(id).unwrap_or_else(|| {
                    panic!(
                        "{} objective {stage} points at unknown anchor {id}",
                        mission.title()
                    )
                });
                assert!(
                    hk::inside_playable_bounds(anchor.pos),
                    "{} objective {stage} ({id}) escapes PLAYABLE_BOUNDS",
                    mission.title()
                );
                assert!(
                    hk::gta_deck_is_reachable(anchor.pos, 0.20),
                    "{} objective {stage} ({id}) at {:.2} m is on a deck the GTA spawn cannot reach",
                    mission.title(),
                    anchor.pos.y
                );
                let props: Vec<_> = hk::mission_props_for(id).collect();
                assert_eq!(
                    props.len(),
                    1,
                    "{} objective {stage} ({id}) has no objective prop",
                    mission.title()
                );
                let prop = hk::mission_prop_position(props[0]).expect("prop anchor resolves");
                assert!(
                    prop.distance(anchor.pos) <= 2.5,
                    "{} objective {stage} prop is not at its anchor",
                    mission.title()
                );
                // Objective distances are measured from the GTA spawn, not from
                // the v0.2.0 CT plaza.
                let from_spawn = spawn.distance(anchor.pos);
                assert!(
                    from_spawn <= 160.0,
                    "{} objective {stage} ({id}) is {from_spawn:.1} m from the GTA spawn",
                    mission.title()
                );
                let from_ct = Vec3::new(-0.8, 0.25, -42.0).distance(anchor.pos);
                assert!(
                    (from_spawn - from_ct).abs() > 1.0,
                    "{} objective {stage} still measures from the CT plaza",
                    mission.title()
                );
            }
        }
    }

    #[test]
    fn contract_guards_spawn_without_a_nearby_patrol() {
        let pending = gang_cohort_specs();
        // The player stands at the storefront spawn, far from every venue.
        let spawn = crate::map_hk_cyberpunk::gta_spawn_point().expect("GTA spawn");
        for mission in MissionId::ALL {
            let plan = plan_gta_patrols(&pending, &[], spawn, Some(mission));
            let spec = plan
                .spawn
                .iter()
                .map(|index| &pending[*index])
                .find(|spec| spec.mission == Some(mission))
                .unwrap_or_else(|| {
                    panic!(
                        "{} accepted away from its venue got no patrol",
                        mission.title()
                    )
                });
            let distance = Vec3::from(spec.pos).distance(spawn);
            assert!(
                distance > GTA_PATROL_SPAWN_RADIUS,
                "{} guard is only {distance:.1} m away; the test needs a far venue",
                mission.title()
            );

            // The rules must be able to pay the wipe for that cohort.
            let mut gta = crate::modes::GtaState::new();
            assert!(!gta.accept_mission(mission).is_empty());
            let cohort = gta.register_cohort_spec(spec);
            assert!(
                gta.apply_cohort_casualties(cohort, spec.size.max(1)),
                "{} cohort could not be wiped",
                mission.title()
            );
        }
    }

    #[test]
    fn nearby_cap_replaces_the_farthest_patrol_deterministically() {
        let spec = |label: &'static str, z: f32| CohortSpec {
            faction: GangFaction::NeonDragons,
            anchor: 0,
            anchor_id: "mission_neon_dragon_entry",
            label,
            pos: [0.0, 0.2, z],
            size: 2,
            lieutenants: 0,
            mission: None,
        };
        let pending = vec![spec("NEAR", 5.0), spec("MID", 20.0)];
        // A full budget of four nearby patrol bodies already stands 15 m away.
        let active = vec![(
            7u32,
            CohortSpec {
                faction: GangFaction::KowloonChrome,
                anchor: 0,
                anchor_id: "mission_warehouse_contraband_crates",
                label: "OLD",
                pos: [0.0, 0.2, 15.0],
                size: 4,
                lieutenants: 0,
                mission: None,
            },
            4usize,
            Vec3::new(0.0, 0.2, 15.0),
        )];
        let player = Vec3::ZERO;

        let plan = plan_gta_patrols(&pending, &active, player, None);
        assert_eq!(
            plan,
            plan_gta_patrols(&pending, &active, player, None),
            "patrol activation must be deterministic"
        );
        assert_eq!(plan.dismiss, vec![7], "the farthest patrol steps aside");
        assert_eq!(
            plan.spawn,
            vec![0, 1],
            "both nearby patrols activate instead of one queueing forever"
        );

        // The contract's own guards are never dismissed for a queued patrol.
        let contract = vec![(
            9u32,
            CohortSpec {
                faction: GangFaction::NeonDragons,
                anchor: 0,
                anchor_id: "mission_neon_dragon_entry",
                label: "CONTRACT",
                pos: [0.0, 0.2, 15.0],
                size: 4,
                lieutenants: 0,
                mission: Some(MissionId::NeonShakedown),
            },
            4usize,
            Vec3::new(0.0, 0.2, 15.0),
        )];
        let guarded = plan_gta_patrols(&pending, &contract, player, Some(MissionId::NeonShakedown));
        assert!(
            guarded.dismiss.is_empty(),
            "the active contract's guards must never be retired"
        );
    }

    #[test]
    fn rooftop_black_lotus_slot_hosts_silver_fox_and_bodyguards() {
        assert_eq!(
            gta_character_variant(
                GangFaction::BlackLotus,
                0,
                4,
                Some("mission_inspection_rooftop")
            ),
            GtaCharacterVariant::SilverFox
        );
        // The three bodyguard slots stay on the existing Black-Lotus rig.
        for member in 1..4 {
            assert_eq!(
                gta_character_variant(
                    GangFaction::BlackLotus,
                    member,
                    4,
                    Some("mission_inspection_rooftop")
                ),
                GtaCharacterVariant::FactionDefault
            );
        }
    }

    #[test]
    fn neon_dragon_pool_fields_guard_and_runner_variants() {
        assert_eq!(
            gta_character_variant(GangFaction::NeonDragons, 1, 3, None),
            GtaCharacterVariant::TriadGuard
        );
        assert_eq!(
            gta_character_variant(GangFaction::NeonDragons, 2, 3, None),
            GtaCharacterVariant::CyberRunner
        );
        assert_eq!(
            gta_character_variant(GangFaction::NeonDragons, 0, 3, None),
            GtaCharacterVariant::FactionDefault
        );
    }

    #[test]
    fn editor_hud_lines_wrap_to_the_panel() {
        let line = "a b c d e f g h i j k l m n o p";
        let chunks = wrap_editor_line(line, 10);
        assert!(chunks.len() > 1);
        assert!(chunks.iter().all(|chunk| chunk.chars().count() <= 10));
        assert_eq!(chunks.join(" "), line);
        assert_eq!(wrap_editor_line("short", 10), vec!["short".to_string()]);
    }
}

/// Splits one editor HUD line at spaces so it fits `max_chars`.
///
/// The help block is a single long line; without wrapping it runs past the
/// inspector panel and off the screen edge in small windows.
fn wrap_editor_line(line: &str, max_chars: usize) -> Vec<String> {
    if line.chars().count() <= max_chars {
        return vec![line.to_string()];
    }
    let mut out = Vec::new();
    let mut current = String::new();
    for word in line.split(' ') {
        let extra = usize::from(!current.is_empty());
        if !current.is_empty() && current.chars().count() + word.chars().count() + extra > max_chars
        {
            out.push(current);
            current = String::new();
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(word);
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// W1 host wiring: the heat hold that makes a compliant one-star player
/// arrestable, driven end to end without a window.
#[cfg(test)]
mod police_contact_host_tests {
    use super::*;
    use crate::modes::HeatTier;
    use crate::modes::{EscapeZone, GtaEvent, GtaState};
    use crate::police_response::{
        GTA_POLICE_CHALLENGE_RANGE_M, GTA_POLICE_SAME_LEVEL_M, PoliceContactEvent,
        PoliceContactInput, PoliceEncounter,
    };

    const DT: f32 = 1.0 / 128.0;

    /// A compliant one-star contact: the officer walks in from 12 m to 3 m at
    /// 1.5 m/s, so the challenge opens at ~3.3 s (inside the 6 s heat grace) and
    /// the 4 s window straddles the grace expiry — the case that used to stand
    /// down mid-challenge.
    #[test]
    fn compliant_one_star_player_is_arrested_once_and_respawned_once() {
        let mut gta = GtaState::new();
        gta.wanted.set_stars(1);
        assert_eq!(gta.wanted.stars(), 1, "the fixture must start at 1 star");
        assert_eq!(gta.wanted.tier(), HeatTier::PatrolInvestigate);
        assert_eq!(gta.wanted.heat, 10.0);

        let player = LocalPlayer::new(Vec3::new(0.0, 0.1, -14.0));
        let (hp_before, armor_before) = (player.hp, player.armor);
        let player_pos = player.controller.pos;

        let mut encounter = PoliceEncounter::new(7, 3);
        let mut challenges = 0u32;
        let mut arrests = 0u32;
        // The app's only `gta_safe_respawn` call site is the `Arrested` arm, so
        // counting the events the host acts on counts the respawns.
        let mut respawns = 0u32;

        for tick in 0..(128 * 12) {
            let t = tick as f32 * DT;
            let officer_pos = player_pos + Vec3::Z * (12.0 - 1.5 * t).max(3.0);

            // The host rules tick: `GtaState::tick` is what `step_gta_rules`
            // calls, so this is the real decay path, floor included.
            let events = gta.tick(DT, EscapeZone::Street);
            assert!(
                !events.contains(&GtaEvent::HeatCleared),
                "heat escaped at t={t:.2}s while the challenge was live"
            );

            let input = PoliceContactInput {
                dt: DT,
                player_pos: player_pos.to_array(),
                officer_pos: officer_pos.to_array(),
                line_of_sight: true,
                aiming_at_officer: false,
                fired_at_officer: false,
                tier: gta.wanted.tier(),
                stars: gta.wanted.stars(),
                arrived: true,
            };
            let step = encounter.step(&input);
            if step.challenge.is_some() {
                challenges += 1;
            }
            match step.event {
                Some(PoliceContactEvent::Arrested { unit_id }) => {
                    assert_eq!(unit_id, 7);
                    arrests += 1;
                    let cleared = gta.on_arrest();
                    assert!(cleared.contains(&GtaEvent::HeatCleared));
                    respawns += 1;
                }
                Some(PoliceContactEvent::StoodDown) => {
                    panic!("stood down at t={t:.2}s instead of arresting a compliant player")
                }
                Some(PoliceContactEvent::Cancelled(reason)) => {
                    panic!("cancelled at t={t:.2}s: {reason:?}")
                }
                Some(PoliceContactEvent::Challenged) | None => {}
            }

            // The host hold, using the same helper the app calls each step.
            gta.wanted.held_floor = police_heat_floor(
                step.phase,
                true,
                player_pos.distance(officer_pos) <= GTA_POLICE_CHALLENGE_RANGE_M,
                (player_pos.y - officer_pos.y).abs() <= GTA_POLICE_SAME_LEVEL_M,
                true,
                gta.wanted.stars(),
            );
        }

        assert_eq!(challenges, 1, "the challenge line plays once");
        assert_eq!(arrests, 1, "exactly one arrest");
        assert_eq!(encounter.arrests(), 1);
        assert_eq!(respawns, 1, "the arrest respawns exactly once");
        assert_eq!(gta.wanted.heat, 0.0, "the arrest clears the meter");
        assert_eq!(gta.wanted.stars(), 0);
        assert_eq!(
            gta.wanted.held_floor, None,
            "the hold dies with the contact"
        );
        assert_eq!(player.hp, hp_before, "a compliant player takes no damage");
        assert_eq!(player.armor, armor_before);
    }

    /// The hold must not outlive compliance: an aim/fire break hands the meter
    /// back to normal decay on the same step.
    #[test]
    fn aiming_or_firing_releases_the_heat_hold() {
        use crate::police_response::PoliceContactPhase;
        let in_contact = |compliant: bool| {
            police_heat_floor(
                PoliceContactPhase::Challenge,
                compliant,
                true,
                true,
                true,
                1,
            )
        };
        assert_eq!(in_contact(true), Some(10.0));
        assert_eq!(in_contact(false), None);
        // Fleeing, wrong deck and broken sight all release it too.
        assert_eq!(
            police_heat_floor(PoliceContactPhase::Pursuit, true, true, true, true, 1),
            None
        );
        assert_eq!(
            police_heat_floor(PoliceContactPhase::Challenge, true, false, true, true, 1),
            None
        );
        assert_eq!(
            police_heat_floor(PoliceContactPhase::Challenge, true, true, false, true, 1),
            None
        );
        assert_eq!(
            police_heat_floor(PoliceContactPhase::Challenge, true, true, true, false, 1),
            None
        );
        // A cleared meter is never pinned back up.
        assert_eq!(
            police_heat_floor(PoliceContactPhase::Challenge, true, true, true, true, 0),
            None
        );
        // Two stars is still the investigate tier; the floor follows the tier.
        assert_eq!(
            police_heat_floor(PoliceContactPhase::Challenge, true, true, true, true, 2),
            Some(30.0)
        );
    }
}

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
