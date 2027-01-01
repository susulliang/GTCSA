use super::*;

use super::*;

#[test]
fn hud_visibility_matrix_matches_the_mode_contract() {
    let gta = HudVisibility::for_mode(HudMode::Gta);
    assert!(gta.gta_panels && gta.health_compact && gta.top_bar);
    assert!(!gta.body_parts, "GTA must hide the body-part panel");
    assert!(!gta.medical, "GTA must hide bleeding/fracture/armor");
    assert!(!gta.raid_panels && !gta.raid_extraction);
    assert!(!gta.c4, "GTA must hide the C4 UI");
    assert!(!gta.buy_menu && !gta.lobby_badge);

    let raid = HudVisibility::for_mode(HudMode::Raid);
    assert!(raid.body_parts && raid.medical);
    assert!(raid.raid_panels && raid.raid_extraction);
    assert!(!raid.gta_panels && !raid.c4);

    let hunt = HudVisibility::for_mode(HudMode::Hunt);
    assert!(hunt.top_bar && hunt.target_bars && hunt.health_compact);
    assert!(!hunt.body_parts && !hunt.medical);
    assert!(!hunt.raid_extraction && !hunt.gta_panels);

    let race = HudVisibility::for_mode(HudMode::GunRace);
    assert!(race.top_bar && race.health_compact);
    assert!(!race.body_parts && !race.medical);
    assert!(!race.raid_extraction && !race.gta_panels);

    let siege = HudVisibility::for_mode(HudMode::CoopSiege);
    assert!(siege.top_bar && siege.target_bars);
    assert!(!siege.body_parts && !siege.medical);
    assert!(!siege.raid_extraction && !siege.gta_panels);

    let menu = HudVisibility::for_mode(HudMode::Menu);
    assert_eq!(menu, HudVisibility::none());
    assert!(!menu.top_bar && !menu.weapon && !menu.crosshair && !menu.killfeed);
}

#[test]
fn fixer_journal_is_gta_only_and_only_when_open() {
    assert!(journal_visible(HudMode::Gta, true));
    assert!(!journal_visible(HudMode::Gta, false));
    assert!(!journal_visible(HudMode::Raid, true));
    assert!(!journal_visible(HudMode::Hunt, true));
    assert!(!journal_visible(HudMode::GunRace, true));
    assert!(!journal_visible(HudMode::CoopSiege, true));
    assert!(!journal_visible(HudMode::Menu, true));
}

const RESOLUTIONS: [(u32, u32); 5] = [
    (1280, 720),
    (1920, 1080),
    (2560, 1440),
    (3440, 1440),
    (3840, 2160),
];
const DPIS: [f32; 3] = [1.0, 1.5, 2.0];
const MODES: [HudMode; 6] = [
    HudMode::Gta,
    HudMode::Raid,
    HudMode::Hunt,
    HudMode::GunRace,
    HudMode::CoopSiege,
    HudMode::BombDefusal,
];

#[test]
fn main_panels_never_overlap_or_leave_the_safe_area() {
    for (w, h) in RESOLUTIONS {
        for dpi in DPIS {
            let layout = UiLayout::new(w, h, dpi, None);
            let safe = layout.safe();
            for mode in MODES {
                let panels = layout_panels(&layout, mode);
                assert!(!panels.is_empty(), "{mode:?} must own panels");
                for (i, a) in panels.iter().enumerate() {
                    assert!(
                        safe.contains_rect(&a.rect),
                        "{mode:?} {:?} {:?} clipped at {w}x{h}@{dpi} safe {:?}",
                        a.panel,
                        a.rect,
                        safe
                    );
                    for b in panels.iter().skip(i + 1) {
                        assert!(
                            !a.rect.intersects(&b.rect),
                            "{mode:?} {:?} overlaps {:?} at {w}x{h}@{dpi}: {:?} vs {:?}",
                            a.panel,
                            b.panel,
                            a.rect,
                            b.rect
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn ultrawide_keeps_the_centre_cluster_unstretched() {
    let ultrawide = UiLayout::new(3440, 1440, 1.0, None);
    let hd = UiLayout::new(1920, 1080, 1.0, None);
    let ultra_bar = panel_rect(&ultrawide, HudMode::Gta, HudPanel::TopBar);
    let hd_bar = panel_rect(&hd, HudMode::Gta, HudPanel::TopBar);
    assert!(
        (ultra_bar.w / ultrawide.unit - hd_bar.w / hd.unit).abs() <= 1.0,
        "top bar must keep its reference width instead of stretching"
    );
    assert!((ultrawide.unit / hd.unit - 4.0 / 3.0).abs() < 0.01);
    let ultra_center = ultra_bar.center().0;
    assert!((ultra_center - ultrawide.physical.0 * 0.5).abs() <= 1.0);
    // Side panels stay pinned to the bezels while the centre cluster stays
    // reference-sized on a 21:9 window.
    let radar = panel_rect(&ultrawide, HudMode::Gta, HudPanel::Radar);
    assert!(radar.x < ultrawide.physical.0 * 0.1);
    assert!(ultra_bar.x > radar.right() + 400.0);
}

#[test]
fn panel_rects_are_pixel_snapped() {
    for (w, h) in RESOLUTIONS {
        for dpi in DPIS {
            let layout = UiLayout::new(w, h, dpi, Some(1.25));
            for mode in MODES {
                for panel in layout_panels(&layout, mode) {
                    let r = panel.rect;
                    assert_eq!(r.x, r.x.round(), "x not snapped at {w}x{h}@{dpi}");
                    assert_eq!(r.y, r.y.round(), "y not snapped at {w}x{h}@{dpi}");
                    assert_eq!(r.w, r.w.round(), "w not snapped at {w}x{h}@{dpi}");
                    assert_eq!(r.h, r.h.round(), "h not snapped at {w}x{h}@{dpi}");
                    assert!(r.w >= 1.0 && r.h >= 1.0);
                }
            }
        }
    }
}

#[test]
fn ui_scale_presets_stay_within_bounds_at_every_resolution() {
    for (w, h) in RESOLUTIONS {
        for dpi in DPIS {
            for preset in [None, Some(0.75), Some(1.0), Some(1.25), Some(1.5)] {
                let layout = UiLayout::new(w, h, dpi, preset);
                assert!(
                    (0.6..=2.0).contains(&layout.scale),
                    "scale {} out of bounds at {w}x{h}@{dpi} preset {preset:?}",
                    layout.scale
                );
            }
        }
    }
}

#[test]
fn centered_map_is_centered_and_letterboxed_at_every_gate_resolution() {
    let bounds = crate::minimap_data::city_bounds();
    for (w, h) in [
        (1280u32, 720u32),
        (1920, 1080),
        (2560, 1080),
        (3440, 1440),
        (3840, 2160),
    ] {
        let layout = UiLayout::new(w, h, 1.0, None);
        let safe = layout.safe();
        let panel = centered_map_panel(&layout);
        // About 80% of the safe area.
        assert!(
            (panel.w / safe.w - 0.8).abs() < 0.01,
            "{w}x{h}: width {:.3} of safe",
            panel.w / safe.w
        );
        assert!((panel.h / safe.h - 0.8).abs() < 0.01);
        // Centred within one physical pixel of the usable viewport centre.
        assert!(
            ((panel.x + panel.w * 0.5) - (safe.x + safe.w * 0.5)).abs() <= 1.0,
            "{w}x{h}: panel is not centred"
        );
        assert!(((panel.y + panel.h * 0.5) - (safe.y + safe.h * 0.5)).abs() <= 1.0);
        // Fitted content preserves the city aspect and stays inside.
        let content = map_content_rect(panel, bounds);
        let city_aspect = bounds.width() / bounds.height();
        let content_aspect = content.w / content.h;
        assert!(
            (content_aspect - city_aspect).abs() < 0.01,
            "{w}x{h}: city was stretched"
        );
        assert!(panel.contains_rect(&content));
        assert!(
            content.w <= panel.w + 0.5 && content.h <= panel.h + 0.5,
            "{w}x{h}: content escaped the panel"
        );
    }
}

#[test]
fn map_reducer_swaps_m_and_z_without_stealing_other_layers() {
    use MapAction::*;
    // Playing: M opens the map, Z opens the lobby where allowed.
    assert_eq!(
        reduce_map_key(MapFocus::Play, MapKey::M, true, false, false, true),
        OpenMap
    );
    assert_eq!(
        reduce_map_key(MapFocus::Play, MapKey::Z, true, false, false, true),
        OpenLobby
    );
    // HUNT keeps its lobby restriction.
    assert_eq!(
        reduce_map_key(MapFocus::Play, MapKey::Z, true, false, false, false),
        Defer
    );
    // Map open: M and Esc close it, Z is absorbed.
    assert_eq!(
        reduce_map_key(MapFocus::Map, MapKey::M, true, false, false, true),
        CloseMap
    );
    assert_eq!(
        reduce_map_key(MapFocus::Map, MapKey::Escape, true, false, false, true),
        CloseMap
    );
    assert_eq!(
        reduce_map_key(MapFocus::Map, MapKey::Z, true, false, false, true),
        Defer
    );
    // Lobby: Z and Esc close; M is deferred while the field owns it.
    assert_eq!(
        reduce_map_key(MapFocus::Lobby, MapKey::Z, true, false, false, true),
        CloseLobby
    );
    assert_eq!(
        reduce_map_key(MapFocus::Lobby, MapKey::Escape, true, false, false, true),
        CloseLobby
    );
    assert_eq!(
        reduce_map_key(MapFocus::LobbyText, MapKey::Z, true, false, false, true),
        Defer
    );
    assert_eq!(
        reduce_map_key(MapFocus::LobbyText, MapKey::M, true, false, false, true),
        Defer
    );
    assert_eq!(
        reduce_map_key(
            MapFocus::LobbyText,
            MapKey::Escape,
            true,
            false,
            false,
            true
        ),
        CloseLobby
    );
    // Repeats, releases and modified presses never act; Ctrl+Z stays with
    // the editor.
    for focus in [MapFocus::Play, MapFocus::Map, MapFocus::Lobby] {
        assert_eq!(
            reduce_map_key(focus, MapKey::M, true, true, false, true),
            Defer
        );
        assert_eq!(
            reduce_map_key(focus, MapKey::M, false, false, false, true),
            Defer
        );
        assert_eq!(
            reduce_map_key(focus, MapKey::Z, true, false, true, true),
            Defer
        );
        assert_eq!(
            reduce_map_key(focus, MapKey::Escape, true, false, true, true),
            Defer
        );
    }
    for focus in [
        MapFocus::Menu,
        MapFocus::Pause,
        MapFocus::Journal,
        MapFocus::BuyMenu,
        MapFocus::Editor,
    ] {
        assert_eq!(
            reduce_map_key(focus, MapKey::M, true, false, false, true),
            Defer
        );
        assert_eq!(
            reduce_map_key(focus, MapKey::Z, true, false, false, true),
            Defer
        );
        assert_eq!(
            reduce_map_key(focus, MapKey::Escape, true, false, false, true),
            Defer
        );
    }
}

/// QA v0.2.12: typing a name closed the lobby. The name field is a text
/// editor, so `z` and `m` have to reach the buffer.
///
/// This mirrors the host's two steps exactly: `main.rs` asks
/// [`lobby_focus`] for the owner, runs the reducer, and only appends the
/// character when the reducer deferred.
#[test]
fn lobby_name_field_types_z_and_m() {
    use winit::event::ElementState;
    use winit::keyboard::KeyCode;

    let mut lobby_open = true;
    let mut name = String::new();
    for (code, typed) in [(KeyCode::KeyZ, 'z'), (KeyCode::KeyM, 'm')] {
        let action = event_map_action(
            lobby_focus(LobbyField::Name),
            code,
            ElementState::Pressed,
            false,
            false,
            true,
        );
        assert_eq!(
            action,
            MapAction::Defer,
            "{code:?} was taken by the layer instead of reaching the name"
        );
        match action {
            MapAction::Defer => name.push(typed),
            MapAction::CloseLobby => lobby_open = false,
            _ => {}
        }
    }
    assert!(lobby_open, "the lobby closed while the name was typed");
    assert_eq!(name, "zm", "the name field lost a key");
    // Escape is still the way out of the layer.
    assert_eq!(
        event_map_action(
            lobby_focus(LobbyField::Name),
            KeyCode::Escape,
            ElementState::Pressed,
            false,
            false,
            true
        ),
        MapAction::CloseLobby
    );
}

/// v0.2.13 item 3: `[I]` opens the inventory from play and closes it from the
/// panel, and it is inert in every other layer — the map (`M`), the lobby
/// (`Z`), the lobby text fields, the pause overlay (`Escape`) and `Tab`
/// focus included.
#[test]
fn inventory_key_never_collides_with_the_map_lobby_or_text_layers() {
    use winit::event::ElementState;
    use winit::keyboard::KeyCode;

    // Play opens; the panel closes on `I` and on `Escape`.
    assert_eq!(
        reduce_inventory_key(MapFocus::Play, InventoryKey::Toggle, true, false, false),
        InventoryAction::Open
    );
    assert_eq!(
        reduce_inventory_key(
            MapFocus::Inventory,
            InventoryKey::Toggle,
            true,
            false,
            false
        ),
        InventoryAction::Close
    );
    assert_eq!(
        reduce_inventory_key(MapFocus::Inventory, InventoryKey::Back, true, false, false),
        InventoryAction::Close
    );

    // Every other layer keeps the press.
    for focus in [
        MapFocus::Map,
        MapFocus::Lobby,
        MapFocus::LobbyText,
        MapFocus::Menu,
        MapFocus::Pause,
        MapFocus::Journal,
        MapFocus::BuyMenu,
        MapFocus::Editor,
    ] {
        for key in [InventoryKey::Toggle, InventoryKey::Back] {
            assert_eq!(
                reduce_inventory_key(focus, key, true, false, false),
                InventoryAction::Defer,
                "{focus:?} stole {key:?}"
            );
        }
    }

    // Repeats, releases and modified presses never open the panel, so `Ctrl+I`
    // and held keys stay owned by the game.
    assert_eq!(
        reduce_inventory_key(MapFocus::Play, InventoryKey::Toggle, false, false, false),
        InventoryAction::Defer
    );
    assert_eq!(
        reduce_inventory_key(MapFocus::Play, InventoryKey::Toggle, true, true, false),
        InventoryAction::Defer
    );
    assert_eq!(
        reduce_inventory_key(MapFocus::Play, InventoryKey::Toggle, true, false, true),
        InventoryAction::Defer
    );

    // The winit event path maps the physical keys onto the same reducer.
    assert_eq!(
        event_inventory_action(
            MapFocus::Play,
            KeyCode::KeyI,
            ElementState::Pressed,
            false,
            false
        ),
        InventoryAction::Open
    );
    // In play, Escape still belongs to the pause overlay.
    assert_eq!(
        event_inventory_action(
            MapFocus::Play,
            KeyCode::Escape,
            ElementState::Pressed,
            false,
            false
        ),
        InventoryAction::Defer
    );
    // In the lobby name field `i` types instead of opening the panel.
    assert_eq!(
        event_inventory_action(
            lobby_focus(LobbyField::Name),
            KeyCode::KeyI,
            ElementState::Pressed,
            false,
            false
        ),
        InventoryAction::Defer
    );
    // And `M`/`Z`/`Escape` never fire behind the open panel.
    for key in [MapKey::M, MapKey::Z, MapKey::Escape] {
        assert_eq!(
            reduce_map_key(MapFocus::Inventory, key, true, false, false, true),
            MapAction::Defer
        );
    }
    // The polled `[I]` path agrees with the event path.
    let mut input = engine_core::InputState::default();
    assert_eq!(
        poll_inventory_hotkey(&input, MapFocus::Play),
        InventoryAction::Defer
    );
    input.on_key(KeyCode::KeyI, ElementState::Pressed);
    assert_eq!(
        poll_inventory_hotkey(&input, MapFocus::Play),
        InventoryAction::Open
    );
    assert_eq!(
        poll_inventory_hotkey(&input, MapFocus::Pause),
        InventoryAction::Defer
    );
}

/// The clicked rectangle is the drawn rectangle: every row sits inside the
/// panel, no two rows overlap, and the centre of row `n` resolves to row `n`
/// at every gate resolution.
#[test]
fn inventory_rows_are_inside_the_panel_and_click_the_right_row() {
    let rows = crate::inventory::Inventory::new().rows().len();
    assert_eq!(rows, 8);
    for (w, h) in RESOLUTIONS {
        for dpi in DPIS {
            let layout = UiLayout::new(w, h, dpi, None);
            let panel = inventory_panel_rect(&layout, rows);
            assert!(
                panel.h <= layout.design.1,
                "{w}x{h}@{dpi}: panel {:.1} taller than the design height",
                panel.h
            );
            let rects = inventory_rows(&layout, rows);
            assert_eq!(rects.len(), rows);
            for (idx, rect) in rects.iter().enumerate() {
                assert!(
                    panel.contains_rect(rect),
                    "{w}x{h}@{dpi}: row {idx} {rect:?} escapes {panel:?}"
                );
                let (cx, cy) = rect.center();
                assert_eq!(
                    inventory_row_at(&layout, rows, (cx, cy)),
                    Some(idx),
                    "{w}x{h}@{dpi}: row {idx} is not clickable"
                );
                for (other, neighbour) in rects.iter().enumerate() {
                    if other != idx {
                        assert!(
                            !rect.intersects(neighbour),
                            "{w}x{h}@{dpi}: rows {idx}/{other} overlap"
                        );
                    }
                }
            }
            // The header band and anything off-panel is not a row.
            assert_eq!(
                inventory_row_at(&layout, rows, (panel.x + 1.0, panel.y + 1.0)),
                None
            );
            assert_eq!(inventory_row_at(&layout, rows, (-80.0, -80.0)), None);
        }
    }
}

/// Replays a real physical key stream through the two host paths: the winit
/// event path owns presses while a modal is open, and the polled
/// `InputState` path owns the play-mode toggle. Both pass the same reducer,
/// so one physical press can never toggle twice.
#[test]
fn physical_key_replay_toggles_once_in_event_and_polled_paths() {
    use engine_core::InputState;
    use winit::event::ElementState;
    use winit::keyboard::KeyCode;

    struct Host {
        input: InputState,
        map_open: bool,
        lobby_open: bool,
        pause_open: bool,
        log: Vec<String>,
    }
    impl Host {
        fn focus(&self) -> MapFocus {
            if self.map_open {
                MapFocus::Map
            } else if self.lobby_open {
                MapFocus::Lobby
            } else {
                MapFocus::Play
            }
        }

        fn key(&mut self, code: KeyCode, state: ElementState, repeat: bool) {
            // A modal layer owns its close key in the event path, so the
            // press never reaches the polled buffer. Play-mode toggles are
            // left to the polled path.
            let modal = matches!(
                self.focus(),
                MapFocus::Map | MapFocus::Lobby | MapFocus::LobbyText
            );
            if modal {
                let action = event_map_action(self.focus(), code, state, repeat, false, true);
                if action != MapAction::Defer {
                    self.log.push(format!(
                        "event {code:?} {state:?} repeat={repeat} -> {action:?} (map={} lobby={})",
                        self.map_open, self.lobby_open
                    ));
                    self.apply(action);
                    return;
                }
            }
            self.log
                .push(format!("event {code:?} {state:?} repeat={repeat} -> Defer"));
            self.input.on_key(code, state);
        }

        fn frame(&mut self) {
            let action = poll_map_hotkeys(&self.input, self.focus(), true);
            if action != MapAction::Defer {
                self.log.push(format!(
                    "poll -> {action:?} (map={} lobby={})",
                    self.map_open, self.lobby_open
                ));
                self.apply(action);
            } else {
                self.log.push(format!(
                    "poll -> Defer (map={} lobby={})",
                    self.map_open, self.lobby_open
                ));
            }
            self.input.end_frame();
        }

        fn apply(&mut self, action: MapAction) {
            match action {
                MapAction::OpenMap => {
                    self.map_open = true;
                    self.pause_open = false;
                }
                MapAction::CloseMap => self.map_open = false,
                MapAction::OpenLobby => self.lobby_open = true,
                MapAction::CloseLobby => self.lobby_open = false,
                MapAction::Defer => {}
            }
        }
    }

    let mut host = Host {
        input: InputState::default(),
        map_open: false,
        lobby_open: false,
        pause_open: false,
        log: Vec::new(),
    };
    // First non-repeat M opens the map; the repeat and release do nothing.
    host.key(KeyCode::KeyM, ElementState::Pressed, false);
    host.frame();
    assert!(host.map_open);
    host.key(KeyCode::KeyM, ElementState::Pressed, true);
    host.frame();
    assert!(host.map_open, "auto-repeat toggled the map");
    host.key(KeyCode::KeyM, ElementState::Released, false);
    host.frame();
    assert!(host.map_open);
    // Esc closes the map and must not open pause.
    host.key(KeyCode::Escape, ElementState::Pressed, false);
    host.frame();
    assert!(!host.map_open);
    assert!(!host.pause_open, "closing the map opened pause");
    // Z opens the lobby; a repeat does not close it; Z closes once.
    host.key(KeyCode::KeyZ, ElementState::Pressed, false);
    host.frame();
    assert!(host.lobby_open);
    host.key(KeyCode::KeyZ, ElementState::Pressed, true);
    host.frame();
    assert!(host.lobby_open, "auto-repeat closed the lobby");
    host.key(KeyCode::KeyZ, ElementState::Released, false);
    host.frame();
    host.key(KeyCode::KeyZ, ElementState::Pressed, false);
    host.frame();
    assert!(!host.lobby_open);
    // A physical press that was consumed by the event path is not polled
    // again on the next frame.
    host.key(KeyCode::KeyZ, ElementState::Released, false);
    host.frame();
    assert!(!host.lobby_open);
    let output = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../captures/v0212-map");
    std::fs::create_dir_all(&output).ok();
    std::fs::write(
        output.join("key-replay.txt"),
        format!(
            "# v0.2.12 physical key replay (winit event path + polled InputState)\n{}\n",
            host.log.join("\n")
        ),
    )
    .expect("write key replay");
    assert!(host.log.iter().any(|line| line.contains("OpenMap")));
    assert!(host.log.iter().any(|line| line.contains("CloseMap")));
    assert!(host.log.iter().any(|line| line.contains("OpenLobby")));
    assert!(host.log.iter().any(|line| line.contains("CloseLobby")));
}

/// Renders the real `M` overlay through the real HUD pipeline into a
/// headless texture and saves it at the gate resolutions. This is the same
/// `draw_centered_map` the runtime calls, so the capture cannot drift from
/// the shipped presentation.
#[test]
fn centered_map_capture_renders_at_gate_resolutions() {
    let output = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../captures/v0212-map");
    std::fs::create_dir_all(&output).ok();

    let map = crate::city_chunks::geography_cq::metamap();
    let (data, _) = crate::minimap_data::build_compiled_minimap(
        &crate::w4_manifest::DistrictSelector::all_enabled(),
        map,
        &[],
    )
    .expect("compiled minimap");
    let overview = crate::minimap_data::build_minimap_overview(&data);
    let bounds = crate::minimap_data::city_bounds();

    for (w, h) in [(1280u32, 720u32), (1920, 1080), (2560, 1080), (3440, 1440)] {
        let Some((ctx, mut hud)) = headless_hud(w, h) else {
            eprintln!("no headless adapter; skipping {w}x{h} capture");
            continue;
        };
        let layout = UiLayout::new(w, h, 1.0, None);
        let mut renderer = MinimapRenderer::new(engine_render::MinimapStyle::paper());
        let pose = MinimapPose {
            position: Vec2::new(499.9, 492.4),
            yaw: 0.6,
        };
        let vertices = {
            let mut ui = Ui::new(&mut hud, &layout);
            let mut minimap = MinimapHud {
                renderer: &mut renderer,
                data: &overview,
                pose,
                view: MinimapView::Fixed(bounds),
                icons: &[],
                current_district: Some("Jiefangbei"),
            };
            draw_centered_map(&mut ui, &mut minimap, bounds);
            ui.hud.vertices.len()
        };
        assert!(vertices < 65_536, "{w}x{h}: HUD pool clipped at {vertices}");

        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("v0212_map_capture"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("v0212_map_capture_enc"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("v0212_map_capture_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.015,
                            g: 0.02,
                            b: 0.03,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            hud.flush_text(&ctx.queue);
            hud.render(&ctx.queue, &mut pass, (w, h));
        }
        let padded = ((w * 4).div_ceil(256)) * 256;
        let staging = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("v0212_map_readback"),
            size: (padded as u64) * h as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        ctx.queue.submit(std::iter::once(encoder.finish()));
        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        let _ = ctx.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        rx.recv().expect("map readback").expect("map read ok");
        let mapped = slice.get_mapped_range().expect("mapped range");
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for row in 0..h as usize {
            let start = row * padded as usize;
            rgba.extend_from_slice(&mapped[start..start + (w * 4) as usize]);
        }
        drop(mapped);
        staging.unmap();
        let path = output.join(format!("overlay-{w}x{h}.png"));
        image::save_buffer(&path, &rgba, w, h, image::ColorType::Rgba8).expect("save map capture");

        // The paper panel is centred within one physical pixel. At mid
        // height the left and right letterbox bars are the outermost paper
        // pixels.
        let mid = (h / 2) as usize;
        let is_paper = |px: &[u8]| px[0] > 190 && px[1] > 170 && px[2] > 145;
        let mut left = None;
        let mut right = None;
        for x in 0..w as usize {
            let i = mid * (w * 4) as usize + x * 4;
            if is_paper(&rgba[i..i + 4]) {
                left.get_or_insert(x);
                right = Some(x);
            }
        }
        let (left, right) = (left.expect("paper panel"), right.expect("paper panel"));
        let center = (left + right) as f32 * 0.5;
        assert!(
            (center - w as f32 * 0.5).abs() <= 1.0,
            "{w}x{h}: paper panel centre {center} is not within 1 px"
        );
        assert!(
            (right - left + 1) as f32 >= 0.79 * layout.safe().w,
            "{w}x{h}: panel is narrower than 80% of the safe width"
        );
    }
}

fn headless_hud(w: u32, h: u32) -> Option<(engine_render::RenderContext, Hud2d)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = [true, false].into_iter().find_map(|fallback| {
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: fallback,
            apply_limit_buckets: false,
        }))
        .ok()
    })?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("v0212_map_capture_device"),
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::default(),
        memory_hints: wgpu::MemoryHints::Performance,
        trace: wgpu::Trace::Off,
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
        default_queue: wgpu::QueueDescriptor {
            label: Some("v0212_map_capture_queue"),
        },
    }))
    .ok()?;
    let ctx = engine_render::RenderContext::new_headless(
        device,
        queue,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        (w, h),
    );
    let hud = Hud2d::new(&ctx);
    Some((ctx, hud))
}

#[test]
fn hud_font_renders_every_needed_street_character() {
    let mut stack = engine_render::FontStack::load();
    let mut needed: std::collections::BTreeSet<char> = std::collections::BTreeSet::new();
    for (zh, en) in crate::minimap_data::VERIFIED_STREET_NAMES {
        needed.extend(zh.chars());
        needed.extend(en.chars());
    }
    for text in [
        "民族路 中华路 邹容路 民权路 沧白路 嘉陵江滨江路 罗南步行街 戴家巷 解放碑 洪崖洞",
        "城市地图 当前街道 图例 北 关闭 比例 河流 步行道",
        "CITY MAP NOW LEGEND NORTH CLOSE RIVER WALKWAY DISTRICT SIDEWALK",
        "© OpenStreetMap contributors · ODbL 1.0 Elevation DLR/Airbus Copernicus DEM",
    ] {
        needed.extend(text.chars());
    }
    needed.extend(
        crate::minimap_data::MAP_ATTRIBUTION
            .chars()
            .chain(crate::minimap_data::MAP_DEM_ATTRIBUTION.chars()),
    );
    let missing: Vec<char> = needed
        .into_iter()
        .filter(|c| !c.is_whitespace() && stack.resolve(*c).is_none())
        .collect();
    assert!(
        missing.is_empty(),
        "HUD font stack cannot render {missing:?}; package an OFL glyph subset"
    );
    assert_eq!(stack.missing_glyphs(), 0);
    // The Chinese UI must not depend on the host. The stack always carries
    // the bundled OFL Noto Sans CJK subset; a platform face only extends it
    // with characters outside the subset, so its absence is not a failure.
    assert!(
        stack.has_cjk_fallback(),
        "no CJK-capable face in the stack:\n{}",
        stack.describe()
    );
    assert!(
        stack
            .describe()
            .contains(engine_render::HUD_CJK_FONT_SOURCE),
        "the bundled HUD CJK subset is missing from the stack:\n{}",
        stack.describe()
    );
}
