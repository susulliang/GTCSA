mod acoustics;
mod ballistics;
mod bots;
mod character_rig;
mod cs2_map_import;
mod explosives;
mod gta_persist;
mod hud_view;
mod map_de_snow;
mod map_hk_cyberpunk;
mod menu;
mod modes;
mod net_client;
mod player;
mod remote_players;
mod state;
mod weapons;

use glam::{Mat4, Vec3};
use rand::RngExt;
use std::collections::HashMap;
use std::path::Path;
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
    CameraParams, ContextOptions, DrawCmd, FrameFx, FrameParams, LaserSight, LocalLightGpu,
    PresentModePreference, QualityPreset, RenderContext, Renderer, SpotLight, ViewMode,
    WeatherMode,
};

use crate::ballistics::BallisticsSystem;
use crate::bots::{Bot, BotProfile, SquadRole, Team};
use crate::character_rig::{CharacterAnimState, RiggedCharacter};
use crate::explosives::{ExplosivesSystem, GrenadeKind};
use crate::gta_persist::FileGtaStash;
use crate::map_de_snow::DeSnowMap;
use crate::menu::{
    MenuAction, MenuNav, PauseAction, PauseMenu, SettingsValues, SplashMenu, SplashScreen,
};
use crate::modes::{
    AlarmKind, FixerId, GTA_BRIBE_HOLD_SECS, GTA_REGISTER_HOLD_SECS, GTA_SAFE_HOLD_SECS, GtaEvent,
    GtaResponse, GtaStashStore, GtaState, HUNT_STAGE_BREAK_SECS, HUNT_STARTING_BOUNTY, HuntEvent,
    HuntPhase, HuntState, HuntTargetKind, MemoryStash, MissionId, ModeState, RaidPhase, RaidState,
    ResponseUnit, RobberyPropKind, StashStore, escape_zone_at,
};
use crate::net_client::{CharacterChoice, DEFAULT_SFU_URL, NetClient, NetInbound, PlayerNetState};
use crate::player::{CameraMode, LocalPlayer};
use crate::remote_players::{
    CharacterTemplates, RemotePlayer, remove_remote_player, weapon_from_idx, weapon_to_idx,
};
use crate::state::{MatchState, RoundPhase};
use crate::weapons::{
    FireResult, WeaponEvent, WeaponInstance, WeaponKind, WeaponMods, viewmodel_matrix,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScreenshotPose {
    Idle,
    Aim,
    Run,
    Sprint,
    Crouch,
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
    match_state: MatchState,
    mode_state: crate::modes::ModeState,
    prev_fire_down: bool,
    queued_fire_click: bool,
    window_focused: bool,
    ambient_neon_timer: f32,
    ambient_skytrain_timer: f32,
    screenshot_path: Option<String>,
    cam_override: Option<(Vec3, f32, f32)>,
    no_hud: bool,
    screenshot_hud: bool,
    show_player_in_screenshot: bool,
    screenshot_pose: Option<ScreenshotPose>,
    test_shatter: bool,
    test_bullet_time: bool,
    start_character: Option<CharacterChoice>,
    warmup_frames: u32,
    render_options: ContextOptions,
    fps_cap: Option<f32>,
    no_postfx: bool,
    print_stats: bool,
    tod_override: Option<f32>,
    weather_override: Option<WeatherMode>,
    flashlight_on: bool,
    /// 0 = off, 1 = visible green, 2 = IR (only shown under NVG).
    laser_mode: u8,
    view_mode: ViewMode,
    last_frame_start: Instant,
    stats_time: f32,
    stats_frames: u32,
    last_draw_counts: (usize, usize),
    menu: SplashMenu,
    settings: SettingsValues,
    /// Esc pause overlay (quality preset can be changed live).
    pause_open: bool,
    pause_menu: PauseMenu,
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
    /// Active hold-to-crack/bribe progress.
    gta_hold: Option<GtaHold>,
    /// `--gta-prop <anchor_id>` teleports the player to a prop (QA/screenshots).
    gta_prop_debug: Option<String>,
    /// `--gta-hold-demo` keeps a 70% hold bar visible for screenshots.
    gta_hold_demo: bool,
    /// `--gta-alarm-demo` trips a loud alarm at the focused register on boot.
    gta_alarm_demo: bool,
    /// `--gta-disable-demo` disables the focused CCTV/breaker on boot.
    gta_disable_demo: bool,
    /// `--lobby` opens the multiplayer lobby on boot (screenshot runs).
    lobby_debug_open: bool,
}

impl GameApp {
    fn new() -> Self {
        let fixed_hz = 128;
        let timestep = FixedTimestep::new(fixed_hz);
        let mut physics = HybridPhysicsWorld::new(timestep.fixed_dt);
        let destruction = DestructionSystem::new();
        let player = LocalPlayer::new(Vec3::new(0.0, 0.1, -24.0));

        let bot_spawns = [
            ("ALPHA", Vec3::new(-28.0, 0.1, 6.0), 2),
            ("BRAVO", Vec3::new(28.0, 0.1, 16.0), 4),
            ("CHARLIE", Vec3::new(0.0, 0.1, 26.0), 3),
            ("DELTA", Vec3::new(28.0, 0.1, -6.0), 6),
        ];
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
        let mut no_hud = false;
        let mut screenshot_hud = false;
        let mut show_player_in_screenshot = false;
        let mut screenshot_pose = None;
        let mut test_shatter = false;
        let mut test_bullet_time = false;
        let mut render_options = ContextOptions::default();
        let mut fps_cap = None;
        let mut no_postfx = false;
        let mut print_stats = false;
        let mut tod_override = None;
        let mut weather_override = None;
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
        let mut lobby_debug_open = false;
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
                            "--mode ffa is a lobby mode; press [M] and join an SFU room instead"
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
                "--stats" => {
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
        let cam_override = if has_cam_ovr {
            Some((
                cam_pos_ovr.unwrap_or(Vec3::new(0.0, 1.7, -36.0)),
                cam_yaw_ovr,
                cam_pitch_ovr,
            ))
        } else {
            None
        };

        // Automated screenshot runs bypass the splash so existing capture
        // tooling keeps producing in-game frames.
        let mut menu = SplashMenu::new();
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

        Self {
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
            match_state: MatchState::new(),
            mode_state,
            prev_fire_down: false,
            queued_fire_click: false,
            window_focused: true,
            ambient_neon_timer: 8.0,
            ambient_skytrain_timer: 18.0,
            screenshot_path,
            cam_override,
            no_hud,
            screenshot_hud,
            show_player_in_screenshot,
            screenshot_pose,
            test_shatter,
            test_bullet_time,
            start_character,
            warmup_frames: 0,
            render_options,
            fps_cap,
            no_postfx,
            print_stats,
            tod_override,
            weather_override,
            flashlight_on,
            laser_mode,
            view_mode,
            last_frame_start: Instant::now(),
            stats_time: 0.0,
            stats_frames: 0,
            last_draw_counts: (0, 0),
            menu,
            settings: SettingsValues::default(),
            pause_open: false,
            pause_menu: PauseMenu::new(),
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
            gta_hold: None,
            gta_prop_debug,
            gta_hold_demo,
            gta_alarm_demo,
            gta_disable_demo,
            lobby_debug_open,
        }
    }

    fn toggle_cursor_lock(&mut self, lock: bool) {
        if let Some(win) = &self.window {
            if lock {
                let _ = win
                    .set_cursor_grab(CursorGrabMode::Locked)
                    .or_else(|_| win.set_cursor_grab(CursorGrabMode::Confined));
                win.set_cursor_visible(false);
            } else {
                let _ = win.set_cursor_grab(CursorGrabMode::None);
                win.set_cursor_visible(true);
            }
            self.input.cursor_locked = lock;
        }
    }

    /// Copies the live renderer/match settings into the menu model so the
    /// Settings page always shows the values currently in use.
    fn sync_settings_from_scene(&mut self) {
        if let Some(r) = &self.renderer {
            self.settings = SettingsValues::from_scene(
                r.weather.time_of_day,
                r.weather.snow_intensity,
                r.post.fxaa_enabled,
                self.match_state.auto_daylight,
                r.quality_preset,
            );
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

    fn start_single_player(&mut self, mode: GameMode) {
        self.menu.close();
        self.lobby_open = false;
        self.match_state.buy_menu_open = false;
        self.raid = None;
        if self.mode() != mode {
            self.mode_state = ModeState::new(mode, &[0]);
            self.setup_mode_world();
        }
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
            _ => return,
        };
        let action = self.menu.handle(nav, &mut self.settings);
        match action {
            MenuAction::StartSinglePlayer(mode) => self.start_single_player(mode),
            MenuAction::OpenMultiplayer => self.open_multiplayer_lobby(),
            MenuAction::OpenSettings => self.sync_settings_from_scene(),
            MenuAction::Quit => event_loop.exit(),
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
        match self.mode() {
            GameMode::Hunt => self.start_hunt_run(),
            GameMode::GunRace | GameMode::CoopSiege => {
                for bot in &mut self.bots {
                    bot.alive = false;
                    bot.sync_colliders(&mut self.physics);
                }
                self.match_state.phase = RoundPhase::RoundEnd;
                self.match_state.status_banner = format!(
                    "{} - MULTIPLAYER ROOM REQUIRED [M]",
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
        self.player.respawn(spawn);
        self.player.money = self.mode_state.gta().map_or(0, |gta| gta.cash);
        self.player.slots = [
            Some(WeaponInstance::new(WeaponKind::Ak47)),
            Some(WeaponInstance::new(WeaponKind::Deagle)),
            Some(WeaponInstance::new(WeaponKind::Knife)),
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
        self.gta_response.clear();
        self.gta_journal_open = self.gta_journal_debug;
        self.gta_journal_index = 0;
        self.gta_prompt = None;
        self.gta_hold = None;
        self.gta_save_accum = 0.0;
        self.match_state.phase = RoundPhase::Live;
        self.match_state.timer = 0.0;
        self.match_state.killfeed.clear();
        self.match_state.status_banner =
            String::from("GTA: OPEN CITY - [J] FIXER JOURNAL  [E] INTERACT  [F8] GTA");
        println!("[gta] profile store {}", self.gta_stash.path().display());
        self.register_gta_robbery_props();
        self.spawn_gta_fixers();
        self.sync_gta_response();
        self.apply_gta_demo_setup();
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
            specs.iter().filter(|s| s.kind == RobberyPropKind::Safe).count(),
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
                .find(|site| {
                    site.anchor_id == self.gta_prop_debug.clone().unwrap_or_default()
                })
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
                    self.match_state.killfeed.push((
                        format!("{} DISABLED - ALARM LINK CUT", site.label),
                        6.0,
                    ));
                }
            }
        }
        if self.gta_alarm_demo {
            let target = self
                .gta_prop_sites
                .iter()
                .find(|site| {
                    site.anchor_id == self.gta_prop_debug.clone().unwrap_or_default()
                })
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
    }

    /// Silent-alarm response: nearby guards go to combat on the robbery site.
    fn alert_gta_guards(&mut self, pos: Vec3, radius: f32) {
        for bot in &mut self.bots {
            if bot.alive && bot.pos.distance(pos) <= radius {
                bot.alert_from_report(pos);
            }
        }
    }

    /// Central spawn: the first Des Voeux storefront on the HK map, otherwise the
    /// map's own CT spawn for imported levels.
    fn gta_spawn_point(&self, fallback: &Vec3) -> Vec3 {
        if self.match_state.map_name == "HK CYBERPUNK" {
            if let Some(store) = crate::map_hk_cyberpunk::v022_gta_anchors::stores().first() {
                if crate::map_hk_cyberpunk::v022_gta_anchors::inside_playable_bounds(
                    store.anchor.pos,
                ) {
                    return store.anchor.pos + Vec3::new(0.0, 0.05, 3.0);
                }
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
        for (index, fixer) in anchors::fixers().iter().take(FixerId::ALL.len()).enumerate() {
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
                    self.audio.play_2d(SoundId::Tinnitus, -10.0);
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
        let pos = self.player.controller.pos;
        let zone = escape_zone_at([pos.x, pos.y, pos.z]);
        let events = self
            .mode_state
            .gta_mut()
            .map(|gta| gta.tick(dt, zone))
            .unwrap_or_default();
        self.apply_gta_events(events);
        // Heat decay despawns bodies without an explicit event, so reconcile
        // every step; `sync` is a no-op while the tier is unchanged.
        self.sync_gta_response();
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

    /// Resolves the `[E]` prompt: fixer > active objective > street event.
    fn update_gta_prompt(&mut self) {
        let pos = self.player.controller.pos;
        let mut prompt = crate::map_hk_cyberpunk::v022_gta_anchors::fixers()
            .iter()
            .find(|fixer| pos.distance(fixer.anchor.pos) <= fixer.anchor.radius.max(3.0))
            .map(|fixer| format!("[E] TALK TO {}", fixer.anchor.name.to_ascii_uppercase()));
        if prompt.is_none() {
            if let Some(gta) = self.mode_state.gta() {
                if let Some(mission) = gta.active_mission() {
                    if let Some(anchor) = gta_objective_anchor(mission.id, mission.objective) {
                        if pos.distance(anchor) <= 5.0 {
                            prompt = Some(format!("[E] {}", mission.objective_label()));
                        }
                    }
                }
                if prompt.is_none() {
                    for event in gta.active_events() {
                        if let Some(area) = gta_event_area(event.anchor) {
                            if pos.distance(area.anchor.pos) <= area.anchor.radius.max(4.0) {
                                prompt = Some(format!("[E] CLAIM {}", event.kind.label()));
                                break;
                            }
                        }
                    }
                }
            }
        }
        if prompt.is_none() {
            if let Some(site) = self.nearest_gta_site(pos) {
                prompt = Some(self.gta_site_prompt(&site));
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
            .min_by(|a, b| {
                a.pos
                    .distance(pos)
                    .total_cmp(&b.pos.distance(pos))
            })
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
                    format!("[E] HOLD TO BRIBE ${}  (CASH ${})", gta.bribe_cost(), gta.cash)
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
        let required = match site.kind {
            RobberyPropKind::Register => GTA_REGISTER_HOLD_SECS,
            RobberyPropKind::Safe => GTA_SAFE_HOLD_SECS,
            RobberyPropKind::BribeTerminal => GTA_BRIBE_HOLD_SECS,
            _ => {
                self.gta_hold = None;
                return;
            }
        };
        let mut hold = match self.gta_hold.take() {
            Some(hold) if hold.prop_id == site.id => hold,
            _ => GtaHold {
                prop_id: site.id,
                elapsed: 0.0,
                required,
            },
        };
        if self.gta_hold_demo && hold.elapsed <= 0.0 {
            // QA hook: start at 70% so the HUD bar is visible in a screenshot.
            hold.elapsed = required * 0.7;
        }
        hold.elapsed += dt;
        if self.gta_hold_demo {
            hold.elapsed = hold.elapsed.min(required * 0.7);
        }
        if hold.elapsed >= required {
            self.complete_gta_hold(&site);
        } else {
            self.gta_hold = Some(hold);
        }
    }

    fn complete_gta_hold(&mut self, site: &GtaPropSite) {
        self.gta_hold = None;
        if matches!(
            site.kind,
            RobberyPropKind::Register | RobberyPropKind::Safe
        ) {
            let outcome = self
                .mode_state
                .gta_mut()
                .and_then(|gta| gta.crack_prop(site.id));
            let Some(outcome) = outcome else {
                return;
            };
            self.player.money = self.mode_state.gta().map_or(0, |gta| gta.cash);
            self.match_state.killfeed.push((
                format!("{} CRACKED +${}", site.label, outcome.cash),
                5.0,
            ));
            if outcome.alarm == Some(AlarmKind::Silent) {
                self.match_state
                    .killfeed
                    .push((String::from("SILENT ALARM - GUARDS ALERTED"), 6.0));
                self.match_state.status_banner =
                    String::from("SILENT ALARM - CCTV LINK STILL LIVE");
                self.alert_gta_guards(site.pos, 24.0);
                self.audio.play_2d(SoundId::Tinnitus, -12.0);
            } else {
                self.match_state.status_banner =
                    format!("QUIET JOB - {} CRACKED", site.label);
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
                    self.match_state.killfeed.push((
                        format!("BRIBE FAILED - {err} (CASH ${cash})"),
                        7.0,
                    ));
                    self.match_state.status_banner =
                        format!("BRIBE FAILED - {err} (CASH ${cash})");
                }
            }
        }
    }

    /// Shot interaction: a hit on a register/safe lock cracks it loudly; a hit
    /// on CCTV / a security box / a breaker cuts that store's alarm link.
    fn try_gta_prop_shot(&mut self, origin: Vec3, dir: Vec3) -> bool {
        let mut best: Option<(f32, GtaPropSite)> = None;
        for site in &self.gta_prop_sites {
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
                    best = Some((t, site.clone()));
                }
            }
        }
        let Some((_, site)) = best else {
            return false;
        };
        if matches!(
            site.kind,
            RobberyPropKind::Register | RobberyPropKind::Safe
        ) {
            let outcome = self
                .mode_state
                .gta_mut()
                .and_then(|gta| gta.breach_prop(site.id));
            let Some(outcome) = outcome else {
                return false;
            };
            self.player.money = self.mode_state.gta().map_or(0, |gta| gta.cash);
            self.match_state.killfeed.push((
                format!(
                    "LOUD ALARM - {} CRACKED +${} - WANTED +1",
                    site.label, outcome.cash
                ),
                6.0,
            ));
            self.match_state.status_banner =
                format!("LOUD ALARM - {} LOCK SHOT", site.label);
            self.alert_gta_guards(site.pos, 30.0);
            self.flush_gta_profile();
            return true;
        }
        if !site.kind.is_security_device() {
            return false;
        }
        let disabled = self
            .mode_state
            .gta_mut()
            .map(|gta| gta.disable_prop(site.id))
            .unwrap_or(false);
        if disabled {
            let detail = if site.kind == RobberyPropKind::Breaker {
                "POWER CUT - CCTV LINK CUT"
            } else {
                "ALARM LINK CUT"
            };
            self.match_state
                .killfeed
                .push((format!("{} - {}", site.label, detail), 6.0));
            self.match_state.status_banner = format!("{} DISABLED - {detail}", site.label);
        }
        disabled
    }

    /// `[E]` on a fixer opens (and accepts) their contract, at an objective
    /// anchor advances it, and inside an event area claims the event.
    fn gta_interact(&mut self) {
        let pos = self.player.controller.pos;
        if let Some((index, fixer)) = crate::map_hk_cyberpunk::v022_gta_anchors::fixers()
            .iter()
            .enumerate()
            .find(|(_, fixer)| pos.distance(fixer.anchor.pos) <= fixer.anchor.radius.max(3.0))
        {
            self.gta_journal_index = index;
            self.gta_journal_open = true;
            self.match_state.status_banner = format!(
                "FIXER {} - [ENTER] ACCEPT  [J] JOURNAL",
                fixer.anchor.name.to_ascii_uppercase()
            );
            self.gta_accept_mission(fixer_id_for_index(index));
            return;
        }
        let mission = self.mode_state.gta().and_then(|gta| {
            gta.active_mission().map(|mission| {
                (
                    mission.id,
                    mission.objective,
                    gta_objective_anchor(mission.id, mission.objective),
                )
            })
        });
        if let Some((_, _, Some(anchor))) = mission {
            if pos.distance(anchor) <= 5.0 {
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
        let spawn = self.gta_spawn_point(&Vec3::new(0.0, 0.1, -24.0));
        self.player.respawn(spawn);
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
        let Some(gta) = self.mode_state.gta() else {
            return;
        };
        let profile = gta.profile();
        if let Err(err) = self.gta_stash.save_profile(&profile) {
            eprintln!("[gta] profile save failed: {err}");
        }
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
            Some(WeaponInstance::new(WeaponKind::Knife)),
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
            Some(WeaponInstance::new(WeaponKind::Knife)),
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
            self.lobby_status = "ERROR: CHOOSE A CHARACTER [1]-[6]".into();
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

    fn handle_hotkeys(&mut self) {
        if self.menu.is_open() {
            return;
        }
        if self.input.was_key_pressed(KeyCode::KeyM) && self.mode() != GameMode::Hunt {
            self.lobby_open = !self.lobby_open;
            if self.lobby_open {
                self.match_state.buy_menu_open = false;
            }
            self.toggle_cursor_lock(!self.lobby_open);
        }
        if self.lobby_open {
            return;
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
                if action == PauseAction::Resume {
                    self.pause_open = false;
                    self.toggle_cursor_lock(true);
                }
            }
            return;
        }
        if self.mode_state.mode() == GameMode::Gta {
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
                    self.gta_accept_mission(fixer_id_for_index(self.gta_journal_index));
                } else if self.input.was_key_pressed(KeyCode::KeyX) {
                    self.gta_abandon_mission();
                }
                return;
            }
            if self.input.was_key_pressed(KeyCode::KeyE) {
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
            // L cycles the tactical laser (off -> visible -> IR), F toggles the
            // flashlight, N cycles the night-ops overlay (normal -> NVG -> thermal).
            if self.input.was_key_pressed(KeyCode::KeyL) {
                self.laser_mode = (self.laser_mode + 1) % 3;
            }
            if self.input.was_key_pressed(KeyCode::KeyF) {
                self.flashlight_on = !self.flashlight_on;
            }
            if self.input.was_key_pressed(KeyCode::KeyN) {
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

        if self.input.was_key_pressed(KeyCode::Digit1) {
            self.player.active_slot = 0;
            self.player.scoped = false;
        }
        if self.input.was_key_pressed(KeyCode::Digit2) {
            self.player.active_slot = 1;
            self.player.scoped = false;
        }
        if self.input.was_key_pressed(KeyCode::Digit3) {
            self.player.active_slot = 2;
            self.player.scoped = false;
        }
        if self.input.was_key_pressed(KeyCode::Digit4) {
            self.player.active_slot = 3;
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
                    } => {
                        self.match_state.killfeed.push((
                            format!("{} JOINED ({})", name, character.display_name()),
                            4.0,
                        ));
                        if let Some(tpls) = &self.char_templates {
                            let rp = RemotePlayer::spawn(
                                &mut self.physics,
                                renderer,
                                tpls,
                                id,
                                name,
                                character,
                                None,
                            );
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
                    NetInbound::CharSelect { id, character } => {
                        if let (Some(rp), Some(tpls)) =
                            (self.remotes.get_mut(&id), &self.char_templates)
                        {
                            rp.set_character(renderer, tpls, character);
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
        // Pause game simulation while Multiplayer Lobby [M] menu is open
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
        // The Fixer journal is a modal overlay: freeze the open city while it is
        // open, the same way the lobby and pause menus do.
        if self.gta_journal_open {
            self.input.mouse_delta = (0.0, 0.0);
            self.queued_fire_click = false;
            return;
        }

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

        // Apply mouse look (stays crisp during bullet time)
        let sens = if self.player.scoped {
            0.0011
        } else if bullet_time_now {
            0.0014
        } else {
            0.0024
        };
        self.player.yaw -= self.input.mouse_delta.0 * sens;
        self.player.pitch =
            (self.player.pitch - self.input.mouse_delta.1 * sens).clamp(-1.45, 1.45);
        self.input.mouse_delta = (0.0, 0.0);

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
        if self.input.cursor_locked && self.player.hp > 0.0 {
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
            jump: self.input.cursor_locked && self.input.is_key_down(KeyCode::Space),
            crouch: self.input.cursor_locked && self.input.is_key_down(KeyCode::ControlLeft),
            walk: self.input.cursor_locked && self.input.is_key_down(KeyCode::AltLeft),
            sprint: self.input.cursor_locked
                && self.input.is_key_down(KeyCode::ShiftLeft)
                && !aiming_now,
        };
        let stepped = self.player.controller.step(&self.physics, move_in, sim_dt);
        if self.player.controller.pos.y < -15.0 {
            self.player.controller.pos = map.spawn_ct;
            self.player.controller.vel = Vec3::ZERO;
        }
        let indoor = map.is_indoor(self.player.controller.eye_pos());
        self.audio.update_listener(
            self.player.controller.eye_pos(),
            self.player.right(),
            indoor,
        );
        self.audio
            .set_acoustic_zone(acoustics::classify(self.player.controller.pos, indoor));
        self.audio.update(sim_dt);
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
        let can_shoot = (self.input.cursor_locked || self.window_focused)
            && !self.match_state.buy_menu_open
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
        if let Some(w) = self.player.active_weapon_mut() {
            for event in w.tick(weap_dt) {
                match event {
                    WeaponEvent::ReloadStage(0) => weapon_sounds.push(SoundId::MagRelease),
                    WeaponEvent::ReloadStage(1) => weapon_sounds.push(SoundId::MagDraw),
                    WeaponEvent::ReloadStage(2) => weapon_sounds.push(SoundId::MagInsert),
                    WeaponEvent::ReloadStage(_) => weapon_sounds.push(SoundId::BoltRack),
                    WeaponEvent::ReloadComplete => weapon_sounds.push(SoundId::BoltRack),
                    WeaponEvent::JamCleared => {}
                }
            }
            match w.try_fire(fire_down || click_now, fire_just_pressed) {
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
            if kind.is_grenade() {
                let gkind = match kind {
                    WeaponKind::HeGrenade => GrenadeKind::He,
                    WeaponKind::SmokeGrenade => GrenadeKind::Smoke,
                    _ => GrenadeKind::Flash,
                };
                self.explosives.throw(&mut self.physics, gkind, muzzle, dir);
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
                        engine_physics::world::ColliderKind::DestructibleWorldBatch => {
                            self.destruction.damage_mesh_batch(
                                &mut self.physics,
                                hit.tag.id,
                                hit.pos,
                                hit.normal,
                                s.carve_radius,
                                s.struct_damage,
                                0.8,
                                dir,
                            );
                        }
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
                    self.ballistics
                        .spawn_bullet_mods(muzzle, shot_dir, kind, fired_mods, true);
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
                    self.try_gta_prop_shot(muzzle, dir);
                    let events = self
                        .mode_state
                        .gta_mut()
                        .map(|gta| gta.on_gunshot())
                        .unwrap_or_default();
                    for event in events {
                        if let GtaEvent::HeatEscalated { tier, stars } = event {
                            self.match_state
                                .killfeed
                                .push((format!("WANTED {} STARS - {}", stars, tier.label()), 5.0));
                            self.audio.play_2d(SoundId::Tinnitus, -10.0);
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
            for bot in &mut self.bots {
                if let Some((origin, dir)) = bot.update(
                    &mut self.physics,
                    &map.bot_waypoints,
                    p_pos,
                    p_vel,
                    p_alive,
                    sim_dt,
                ) {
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
                bot.step_animation(renderer, self.timestep.total_sim_time, sim_dt);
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
            rp.step(&mut self.physics, renderer, self.sim_anim_time, sim_dt);
        }

        // Physics, Destruction, Ballistics, Explosives (scaled by 10x bullet-time slowdown)
        self.physics.step();
        self.destruction.step_debris(&mut self.physics, sim_dt);

        let mut occluders = map.static_aabbs.clone();
        self.destruction.append_active_aabbs(&mut occluders);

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
            sim_dt,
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
            &occluders,
            &mut self.match_state.killfeed,
            sim_dt,
        );

        if self.destruction.structure_changed {
            self.destruction.structure_changed = false;
            occluders = map.static_aabbs.clone();
            self.destruction.append_active_aabbs(&mut occluders);
            renderer.volumetrics.refresh_solid_mask(&occluders);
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
                    renderer
                        .volumetrics
                        .deploy_smoke(pos + Vec3::Y * 1.4, 12.0, &occluders);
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
        } else if self.mode_state.mode() == GameMode::BombDefusal && self.match_state.timer <= 0.0 {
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
            self.step_gta_rules(dt);
        }
    }

    fn draw_frame(&mut self) -> bool {
        let (Some(map), Some(renderer)) = (&self.map, &mut self.renderer) else {
            return false;
        };

        let third_person =
            self.player.camera_mode != CameraMode::FirstPerson || self.show_player_in_screenshot;
        // Projection matches the internal render resolution so a scaled preset
        // keeps the same aspect ratio as the swapchain image.
        let (w, h) = renderer.render_size();
        let fov = if self.player.scoped && !third_person {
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
            220.0,
        );
        let (cam_pos, cam_view) = if let Some((cpos, cyaw, cpitch)) = self.cam_override {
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
        } else if self.player.camera_mode == CameraMode::FirstPerson {
            (self.player.controller.eye_pos(), self.player.view_matrix())
        } else {
            let (p, v, _) = self.player.third_person_camera(&self.physics);
            (p, v)
        };

        let mut world_draws = Vec::with_capacity(512);
        map.append_world_draws(&self.destruction, &self.physics, &mut world_draws);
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
            rp.append_draws(&map.assets, self.player.bullet_time_blend, &mut world_draws);
        }
        self.ballistics
            .append_draws(&map.assets, cam_pos, &mut world_draws);
        self.explosives
            .append_draws(&map.assets, &self.physics, &mut world_draws);

        let mut player_shadow = None;
        if third_person && self.player.hp > 0.0 {
            if let Some(rig) = &mut self.character_rig {
                let w_kind = self.player.active_weapon().map(|w| w.kind);
                let cam_face_yaw = (-self.player.yaw.sin()).atan2(-self.player.yaw.cos());
                let aim_yaw_delta = (cam_face_yaw - self.player.body_yaw + std::f32::consts::PI)
                    .rem_euclid(std::f32::consts::TAU)
                    - std::f32::consts::PI;
                let crouch_t = if self.screenshot_pose == Some(ScreenshotPose::Crouch) {
                    1.0
                } else {
                    self.player.controller.crouch_t
                };
                let body_fwd =
                    Vec3::new(self.player.body_yaw.sin(), 0.0, self.player.body_yaw.cos());
                let (pose_vel, pose_aim) = match self.screenshot_pose {
                    Some(ScreenshotPose::Idle) | Some(ScreenshotPose::Crouch) => (Vec3::ZERO, 0.0),
                    Some(ScreenshotPose::Aim) => (Vec3::ZERO, 1.0),
                    Some(ScreenshotPose::Run) => (body_fwd * 4.8, 0.0),
                    Some(ScreenshotPose::Sprint) => (body_fwd * 7.6, 0.0),
                    None => (self.player.controller.vel, self.player.aim_blend),
                };
                let anim = CharacterAnimState {
                    dt: (1.0 / 60.0) * (1.0 - 0.90 * self.player.bullet_time_blend),
                    time: self.sim_anim_time,
                    world_vel: pose_vel,
                    body_yaw: self.player.body_yaw,
                    body_yaw_vel: self.body_yaw_vel,
                    grounded: self.player.controller.grounded,
                    crouch_t,
                    pre_jump_t: self.player.controller.pre_jump_t,
                    vel_y: self.player.controller.vel.y,
                    aim_blend: pose_aim,
                    aim_pitch: self.player.pitch + self.player.recoil_pitch,
                    aim_yaw_delta,
                    recoil_kick: self.player.viewmodel_kick,
                    holding_knife: matches!(w_kind, Some(WeaponKind::Knife)),
                    holding_pistol: matches!(w_kind, Some(WeaponKind::Deagle)),
                    holding_grenade: w_kind.is_some_and(|k| k.is_grenade()),
                };
                rig.update_and_skin(renderer, &anim);

                let char_world = Mat4::from_translation(self.player.controller.pos)
                    * Mat4::from_rotation_y(self.player.body_yaw);
                player_shadow = Some(rig.shadow_proxies(char_world, self.player.controller.pos.y));
                world_draws.push(DrawCmd {
                    mesh_id: rig.mesh_id,
                    material_id: rig.material_id,
                    model: char_world,
                    tint: Vec3::ONE,
                    snow_weight: 0.0,
                    cast_shadow: true,
                });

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
        lights.extend(raid_lights);
        self.ballistics.append_lights(&mut lights);
        self.explosives.append_lights(&mut lights);

        let mut occluders = map.static_aabbs.clone();
        self.destruction.append_active_aabbs(&mut occluders);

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
                    .filter(|site| {
                        self.player.controller.pos.distance(site.pos) <= 22.0
                    })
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
        let hold_progress = self
            .gta_hold
            .as_ref()
            .map(|hold| (hold.elapsed / hold.required).clamp(0.0, 1.0));
        let gta_hud = self.mode_state.gta().map(|gta| hud_view::GtaHudState {
            state: gta,
            journal_open: self.gta_journal_open,
            journal_index: self.gta_journal_index,
            prompt: self.gta_prompt.clone(),
            hold_progress,
            prop_markers: &prop_markers,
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

        if self.no_hud || (self.screenshot_path.is_some() && !self.screenshot_hud) {
            renderer.hud.clear();
        } else if self.pause_open {
            hud_view::build_pause_menu(
                &mut renderer.hud,
                renderer.ctx.size,
                &self.pause_menu,
                &self.settings,
            );
        } else if self.menu.is_open() {
            hud_view::build_splash_menu(
                &mut renderer.hud,
                renderer.ctx.size,
                &self.menu,
                &self.settings,
            );
        } else {
            hud_view::build_hud(
                &mut renderer.hud,
                renderer.ctx.size,
                &self.player,
                &self.bots,
                &self.match_state,
                &self.explosives,
                renderer.weather.time_of_day,
                renderer.weather.snow_intensity,
                renderer.post.fxaa_enabled,
                self.input.cursor_locked,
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
                },
                self.raid.as_ref(),
                self.raid_stash_credits,
                self.audio.acoustic_zone().label(),
            );
        }

        if let Some(ref out_path) = self.screenshot_path {
            self.warmup_frames += 1;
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
            let needed =
                if self.screenshot_pose.is_some() || self.test_shatter || self.test_bullet_time {
                    18
                } else {
                    4
                };
            if self.warmup_frames >= needed {
                renderer.capture_frame_png(
                    &cam,
                    &frame,
                    &occluders,
                    &lights,
                    &world_draws,
                    &vm_draws,
                    std::path::Path::new(out_path),
                );
                // Draw-call proxy for automated quality captures.
                println!(
                    "[capture-stats] quality={} world_draws={} visible_draws={} shadow_draws={} viewmodel_draws={}",
                    self.settings.quality.label(),
                    renderer.stats.world_draws,
                    renderer.stats.visible_draws,
                    renderer.stats.shadow_draws,
                    renderer.stats.viewmodel_draws,
                );
                return true;
            }
        }
        renderer.render_frame(&cam, &frame, &occluders, &lights, &world_draws, &vm_draws);
        self.last_draw_counts = (renderer.stats.world_draws, renderer.stats.visible_draws);
        false
    }
}

impl ApplicationHandler for GameApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("GTCSA — Cyberpunk Third-Person Tactical Shooter (Rust + wgpu)")
            .with_inner_size(winit::dpi::LogicalSize::new(1280, 720));
        let win = Arc::new(event_loop.create_window(attrs).expect("create window"));
        let ctx = RenderContext::new(win.clone(), self.render_options);
        let mut renderer = Renderer::new_with_quality(ctx, self.quality_preset);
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
        // Map load picks its own hour (19:05 blue hour); the debug override wins after it.
        if let Some(tod) = self.tod_override {
            renderer.weather.time_of_day = tod;
        }
        if let Some(mode) = self.weather_override {
            renderer.weather.set_mode(mode);
        }
        let sul_tpl =
            RiggedCharacter::load(&mut renderer, Path::new("assets/characters/sul_rigged.glb"));
        let bot_robot = RiggedCharacter::load(
            &mut renderer,
            Path::new("assets/characters/ai_robot_rigged.glb"),
        );
        let bot_ninja = RiggedCharacter::load(
            &mut renderer,
            Path::new("assets/characters/cyber_ninja_rigged.glb"),
        );
        let bot_swat = RiggedCharacter::load(
            &mut renderer,
            Path::new("assets/characters/swat_rigged.glb"),
        );
        let bot_scifi = RiggedCharacter::load(
            &mut renderer,
            Path::new("assets/characters/scifi_rigged.glb"),
        );
        let bot_punk = RiggedCharacter::load(
            &mut renderer,
            Path::new("assets/characters/punk_rigged.glb"),
        );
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
            sul: sul_tpl,
            botty: bot_robot,
            ninja: bot_ninja,
            swat: bot_swat,
            scifi: bot_scifi,
            punk: bot_punk,
        };
        let initial_character = self.start_character.unwrap_or(CharacterChoice::Sul);
        self.character_rig = templates.instantiate(&mut renderer, initial_character);
        if self.selected_char.is_none() {
            self.selected_char = self.start_character;
        }
        self.char_templates = Some(templates);
        // v0.2.2 Fixer NPCs: `<id>/<id>.glb` under assets/characters, ordered
        // like FixerId::ALL. Same 17-bone / 1.80 m / single-primitive contract.
        let mut fixer_templates: [Option<RiggedCharacter>; 4] = [None, None, None, None];
        for (index, fixer) in crate::modes::FixerId::ALL.iter().enumerate() {
            let path = Path::new("assets/characters")
                .join(fixer.as_wire())
                .join(format!("{}.glb", fixer.as_wire()));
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
        self.fixer_templates = Some(fixer_templates);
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
        for (i, bot) in self.bots.iter_mut().enumerate() {
            let wp = map.bot_waypoints[i % map.bot_waypoints.len()];
            bot.respawn(&mut self.physics, wp);
        }
        self.window = Some(win);
        self.renderer = Some(renderer);
        self.map = Some(map);
        self.destruction
            .set_debris_cap(self.quality_preset.settings().debris_cap as usize);
        self.setup_mode_world();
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
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(sz) => {
                if let Some(r) = &mut self.renderer {
                    r.resize(sz.width, sz.height);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    if self.menu.is_open() {
                        if event.state == ElementState::Pressed {
                            self.handle_menu_input(event_loop, code);
                        }
                        return;
                    }
                    if self.lobby_open && event.state == ElementState::Pressed {
                        match code {
                            KeyCode::KeyM | KeyCode::Escape => {
                                self.lobby_open = false;
                                self.toggle_cursor_lock(true);
                                return;
                            }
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
            WindowEvent::MouseInput { state, button, .. } => {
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
                        self.stats_time = 0.0;
                        self.stats_frames = 0;
                    }
                }
                self.handle_hotkeys();
                let (steps, _) = self.timestep.begin_frame();
                let dt = self.timestep.fixed_dt;
                for _ in 0..steps {
                    self.step_simulation(dt);
                }
                self.input.end_frame();
                if self.draw_frame() {
                    event_loop.exit();
                    return;
                }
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

fn load_initial_map(
    renderer: &mut Renderer,
    physics: &mut HybridPhysicsWorld,
    destruction: &mut DestructionSystem,
    match_state: &mut MatchState,
) -> DeSnowMap {
    let args: Vec<String> = std::env::args().collect();
    let mut map_path = std::env::var("CS3_MAP").ok();
    let mut explicit_scale = None;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--map" && i + 1 < args.len() {
            map_path = Some(args[i + 1].clone());
            i += 2;
        } else if args[i] == "--map-scale" && i + 1 < args.len() {
            explicit_scale = args[i + 1].parse::<f32>().ok();
            i += 2;
        } else if !args[i].starts_with('-')
            && (args[i].ends_with(".gltf") || args[i].ends_with(".glb"))
        {
            map_path = Some(args[i].clone());
            i += 1;
        } else {
            i += 1;
        }
    }

    let target = match map_path.as_deref() {
        Some("hk_cyberpunk") | None => {
            match_state.map_name = "HK CYBERPUNK".to_string();
            match_state.auto_daylight = false;
            return map_hk_cyberpunk::build_hk_cyberpunk_map(renderer, physics, destruction);
        }
        Some("de_snow") => None,
        Some("cenote") => Some("assets/maps/cenote/cenote.glb".to_string()),
        Some(p) => Some(p.to_string()),
    };

    if let Some(p) = target {
        match cs2_map_import::import_cs2_gltf_map(
            std::path::Path::new(&p),
            explicit_scale,
            renderer,
            physics,
            destruction,
        ) {
            Ok(m) => {
                if p.to_lowercase().contains("night") {
                    match_state.auto_daylight = false;
                }
                if let Some(stem) = std::path::Path::new(&p)
                    .file_stem()
                    .and_then(|s| s.to_str())
                {
                    match_state.map_name = stem.replace('_', " ").to_ascii_uppercase();
                }
                println!("Loaded CS2 map from {p}");
                return m;
            }
            Err(err) => {
                eprintln!("Failed to import map '{p}': {err}; falling back to de_snow.");
            }
        }
    }
    DeSnowMap::build(renderer, physics, destruction)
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

#[derive(Clone, Debug)]
struct GtaHold {
    prop_id: u32,
    elapsed: f32,
    required: f32,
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
fn fixer_id_for_index(index: usize) -> MissionId {
    [
        FixerId::AuntieMei,
        FixerId::KieranVance,
        FixerId::ZeroNine,
        FixerId::BigFai,
    ]
    .get(index)
    .copied()
    .unwrap_or(FixerId::AuntieMei)
    .mission()
}

/// Maps a Phase 2 contract objective onto a Phase 3a mission anchor (the four
/// catalogue missions stand in for the Fixer GLB vignettes until Phase 3).
fn gta_objective_anchor(mission: MissionId, stage: u32) -> Option<Vec3> {
    use crate::map_hk_cyberpunk::v022_gta_anchors as anchors;
    let mapped = match mission {
        MissionId::NeonShakedown => anchors::MissionId::NeonDragon,
        MissionId::CanalCourier => anchors::MissionId::DesVoeuxWarehouse,
        MissionId::DataCathedral => anchors::MissionId::MidLevelsInspection,
        MissionId::HarbourHaul => anchors::MissionId::TramHeist,
    };
    let mut stages: Vec<&anchors::MissionAnchor> = anchors::mission_anchors_for(mapped).collect();
    if stages.is_empty() {
        return None;
    }
    stages.sort_by_key(|anchor| anchor.stage);
    Some(stages[(stage as usize).min(stages.len() - 1)].anchor.pos)
}

fn main() {
    let event_loop = EventLoop::new().expect("create event loop");
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = GameApp::new();
    event_loop.run_app(&mut app).expect("run event loop");
}
