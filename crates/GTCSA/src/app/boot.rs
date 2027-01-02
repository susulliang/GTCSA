//! Part of `GameApp` (split from `main.rs` so swarm agents can work in parallel).

use super::super::*;

impl GameApp {
    pub(crate) fn new() -> Self {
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
        // v0.3.1 I2 verification toggles; `None` keeps the preset default.
        let mut ssr_override: Option<bool> = None;
        let mut planar_override: Option<bool> = None;
        let mut taa_override: Option<bool> = None;
        let mut decal_override: Option<bool> = None;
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
                // v0.3.1 I2: P1 feature verification overrides. Defaults come
                // from the active quality preset.
                "--ssr" => {
                    ssr_override = Some(true);
                    ai += 1;
                }
                "--no-ssr" => {
                    ssr_override = Some(false);
                    ai += 1;
                }
                "--planar" => {
                    planar_override = Some(true);
                    ai += 1;
                }
                "--no-planar" => {
                    planar_override = Some(false);
                    ai += 1;
                }
                "--taa" => {
                    taa_override = Some(true);
                    ai += 1;
                }
                "--no-taa" => {
                    taa_override = Some(false);
                    ai += 1;
                }
                "--decals" => {
                    decal_override = Some(true);
                    ai += 1;
                }
                "--no-decals" => {
                    decal_override = Some(false);
                    ai += 1;
                }
                _ => ai += 1,
            }
        }
        engine_render::quality::set_feature_overrides(
            ssr_override,
            planar_override,
            taa_override,
            decal_override,
        );
        if ssr_override.is_some()
            || planar_override.is_some()
            || taa_override.is_some()
            || decal_override.is_some()
        {
            println!(
                "[features] cli overrides ssr={:?} planar={:?} taa={:?} decals={:?}",
                ssr_override, planar_override, taa_override, decal_override
            );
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

    pub(crate) fn toggle_cursor_lock(&mut self, lock: bool) {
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
    pub(crate) fn sync_settings_from_scene(&mut self) {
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
    pub(crate) fn apply_quality_preset(&mut self, preset: QualityPreset) {
        if let Some(r) = &mut self.renderer {
            r.apply_quality(preset);
        }
        self.destruction
            .set_debris_cap(preset.settings().debris_cap as usize);
        self.quality_preset = preset;
    }

    /// Applies only the quality-related parts of `settings`, leaving the
    /// independent weather/time knobs untouched (used by F4 and the pause menu).
    pub(crate) fn apply_quality_from_settings(&mut self) {
        let preset = self.settings.quality;
        self.apply_quality_preset(preset);
        if let Some(r) = &mut self.renderer {
            r.post.fxaa_enabled = self.settings.fxaa_enabled;
        }
    }

    /// Applies menu settings to the existing engine knobs (the same ones the
    /// F1/F2/F3 in-game hotkeys drive).
    pub(crate) fn apply_settings_to_scene(&mut self) {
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
    pub(crate) fn relaunch_for_selected_map(
        &self,
        mode: GameMode,
        character: CharacterChoice,
    ) -> bool {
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

    pub(crate) fn start_single_player(&mut self, mode: GameMode) {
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

    pub(crate) fn open_multiplayer_lobby(&mut self) {
        self.menu.close();
        self.lobby_open = true;
        self.lobby_focus_code = true;
        self.lobby_status = "SELECT A CHARACTER AND PRESS ENTER TO JOIN  [F4]-[F8] MODE".into();
        self.toggle_cursor_lock(false);
    }

    pub(crate) fn handle_menu_input(&mut self, event_loop: &ActiveEventLoop, code: KeyCode) {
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

    pub(crate) fn select_local_character(&mut self, ch: CharacterChoice) {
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

    pub(crate) fn mode(&self) -> GameMode {
        self.mode_state.mode()
    }
}
