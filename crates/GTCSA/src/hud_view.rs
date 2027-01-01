use crate::bots::Bot;
use crate::character_custom::CharacterAppearance;
use crate::explosives::ExplosivesSystem;
use crate::inventory::Inventory;
use crate::menu::{
    PauseItem, PauseMenu, SINGLE_PLAYER_MODES, SettingsItem, SettingsValues, SplashItem,
    SplashMenu, SplashScreen,
};
use crate::modes::{
    CoopSiegeState, FixerId, GTA_MAX_HEAT_STARS, GtaState, GunRaceState, HUNT_TARGET_COUNT,
    HuntPhase, HuntState, MissionId, MissionPhase, RAID_EXTRACT_SECS, RaidPhase, RaidState,
    SIEGE_CORE_MAX_HP, SIEGE_WAVES, SiegePhase,
};
use crate::net_client::CharacterChoice;
use crate::player::LocalPlayer;
use crate::remote_players::RemotePlayer;
use crate::state::{MatchState, RoundPhase};
use engine_core::{GameMode, ModeConfig, ModeStateSnapshot};
use engine_render::minimap::{MinimapLabelCandidate, MinimapLabelPriority, MinimapTextScript};
use engine_render::{
    Hud2d, MinimapBounds, MinimapData, MinimapIcon, MinimapPose, MinimapProjection,
    MinimapRenderer, MinimapView, UiAnchor, UiLayout, UiRect,
};
use glam::{Mat4, Vec2, Vec3, Vec4};
use std::collections::HashMap;

use crate::ui::{bindings as ui_bindings, theme as ui_theme};
const NEON_TEAL: [f32; 4] = ui_theme::FOCUS_JADE;
const NEON_AMBER: [f32; 4] = ui_theme::OBJECTIVE_AMBER;
const NEON_MAGENTA: [f32; 4] = ui_theme::CRITICAL_CORAL;
const MUTED_TEXT: [f32; 4] = ui_theme::TEXT_SECONDARY;

/// Menu / lobby row describing the selected outfit, headwear and back gear.
///
/// `[C]` / `[H]` / `[B]` are live in the splash menu and the lobby (see
/// `GameApp::cycle_player_*`), which is where this row is drawn.
pub fn outfit_line(appearance: &CharacterAppearance) -> String {
    format!(
        "[C] OUTFIT {}/{}   [H] HEADWEAR {}   [B] BACK GEAR {}",
        appearance.top_palette_idx,
        appearance.bottom_palette_idx,
        appearance.headwear().label(),
        appearance.back_gear().label(),
    )
}

/// Focus layer that owns the keyboard for one physical press.
#[allow(dead_code)] // Consumed by the host hook in docs/v0212-map-host.patch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapFocus {
    /// Playing on foot or driving, no modal.
    Play,
    /// The centered city map is open.
    Map,
    /// Multiplayer lobby browsing (not editing a text field).
    Lobby,
    /// Multiplayer lobby editing the username/room code: printable keys,
    /// including `m` and `z`, belong to the field.
    LobbyText,
    Menu,
    Pause,
    Journal,
    BuyMenu,
    Editor,
    /// The wearable inventory panel is open (v0.2.13 item 3). It owns `I`,
    /// `Escape`, the arrows and the click, so `M`/`Z`/`Tab` stay inert behind it.
    Inventory,
}

/// Key the map reducer cares about.
#[allow(dead_code)] // Consumed by the host hook in docs/v0212-map-host.patch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapKey {
    M,
    Z,
    Escape,
    Other,
}

/// One resolved map/lobby transition.
#[allow(dead_code)] // Consumed by the host hook in docs/v0212-map-host.patch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapAction {
    OpenMap,
    CloseMap,
    OpenLobby,
    CloseLobby,
    /// Another layer keeps the press (pause, editor undo, text entry, …).
    Defer,
}

/// The lobby's two text fields, in the order Tab visits them.
#[allow(dead_code)] // Consumed by the host hook in docs/v0212-map-host.patch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LobbyField {
    /// The four-digit room code.
    Code,
    /// The player name.
    Name,
}

/// Map focus an open lobby hands the keyboard to.
///
/// Both fields are live text editors, so a printable key belongs to the focused
/// one: `z` and `m` type, `Tab` moves between fields and only `Escape` leaves
/// the layer.  Mapping the name field to [`MapFocus::Lobby`] instead closed the
/// lobby in the middle of a name, because `Lobby` treats `z` as its close key.
#[allow(dead_code)] // Consumed by the host hook in docs/v0212-map-host.patch.
pub const fn lobby_focus(field: LobbyField) -> MapFocus {
    match field {
        LobbyField::Code | LobbyField::Name => MapFocus::LobbyText,
    }
}

/// Single reducer for the `M` map / `Z` lobby swap (roadmap §8.5).
///
/// The event path and the polled path call this same function, and both pass
/// `pressed && !repeat && !modified`; one physical press therefore produces at
/// most one action. `lobby_allowed` preserves the HUNT restriction.
#[allow(dead_code)] // Consumed by the host hook in docs/v0212-map-host.patch.
pub const fn reduce_map_key(
    focus: MapFocus,
    key: MapKey,
    pressed: bool,
    repeat: bool,
    modified: bool,
    lobby_allowed: bool,
) -> MapAction {
    if !pressed || repeat || modified {
        return MapAction::Defer;
    }
    match (focus, key) {
        (MapFocus::Play, MapKey::M) => MapAction::OpenMap,
        (MapFocus::Play, MapKey::Z) if lobby_allowed => MapAction::OpenLobby,
        (MapFocus::Map, MapKey::M | MapKey::Escape) => MapAction::CloseMap,
        (MapFocus::Lobby, MapKey::Z | MapKey::Escape) => MapAction::CloseLobby,
        (MapFocus::LobbyText, MapKey::Escape) => MapAction::CloseLobby,
        _ => MapAction::Defer,
    }
}

/// Polls the three map keys through the same reducer as the event path.
///
/// `InputState` already suppresses held-key repeats, so the polled path can
/// never see a second press before the release.
#[allow(dead_code)] // Consumed by the host hook in docs/v0212-map-host.patch.
pub fn poll_map_hotkeys(
    input: &engine_core::InputState,
    focus: MapFocus,
    lobby_allowed: bool,
) -> MapAction {
    for (code, key) in [
        (winit::keyboard::KeyCode::KeyM, MapKey::M),
        (winit::keyboard::KeyCode::KeyZ, MapKey::Z),
        (winit::keyboard::KeyCode::Escape, MapKey::Escape),
    ] {
        if input.was_key_pressed(code) {
            let action = reduce_map_key(focus, key, true, false, false, lobby_allowed);
            if action != MapAction::Defer {
                return action;
            }
        }
    }
    MapAction::Defer
}

/// Keyboard event path entry point for the modal map/lobby layers.
#[allow(dead_code)] // Consumed by the host hook in docs/v0212-map-host.patch.
pub fn event_map_action(
    focus: MapFocus,
    code: winit::keyboard::KeyCode,
    state: winit::event::ElementState,
    repeat: bool,
    modified: bool,
    lobby_allowed: bool,
) -> MapAction {
    let key = match code {
        winit::keyboard::KeyCode::KeyM => MapKey::M,
        winit::keyboard::KeyCode::KeyZ => MapKey::Z,
        winit::keyboard::KeyCode::Escape => MapKey::Escape,
        _ => MapKey::Other,
    };
    reduce_map_key(
        focus,
        key,
        state == winit::event::ElementState::Pressed,
        repeat,
        modified,
        lobby_allowed,
    )
}

/// Key the inventory reducer cares about (v0.2.13 item 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InventoryKey {
    /// `I` — open from gameplay, close from the panel.
    Toggle,
    /// `Escape` — close from the panel only.
    Back,
    Other,
}

/// One resolved inventory-panel transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InventoryAction {
    Open,
    Close,
    /// Another layer, or a modifier/repeat, keeps the press.
    Defer,
}

/// Single reducer for the `[I]` inventory panel.
///
/// It only ever opens from [`MapFocus::Play`] and only ever closes from
/// [`MapFocus::Inventory`], so it cannot collide with the map (`M`), the lobby
/// (`Z`), the pause overlay (`Escape`), bullet time (`Tab`) or the lobby text
/// fields — those layers report their own focus, and every other focus defers.
#[allow(dead_code)] // the binary consumes it; the tests pin the contract
pub const fn reduce_inventory_key(
    focus: MapFocus,
    key: InventoryKey,
    pressed: bool,
    repeat: bool,
    modified: bool,
) -> InventoryAction {
    if !pressed || repeat || modified {
        return InventoryAction::Defer;
    }
    match (focus, key) {
        (MapFocus::Play, InventoryKey::Toggle) => InventoryAction::Open,
        (MapFocus::Inventory, InventoryKey::Toggle | InventoryKey::Back) => InventoryAction::Close,
        _ => InventoryAction::Defer,
    }
}

/// Keyboard event path entry point for the inventory panel.
#[allow(dead_code)] // the binary consumes it; the tests pin the contract
pub fn event_inventory_action(
    focus: MapFocus,
    code: winit::keyboard::KeyCode,
    state: winit::event::ElementState,
    repeat: bool,
    modified: bool,
) -> InventoryAction {
    let key = match code {
        winit::keyboard::KeyCode::KeyI => InventoryKey::Toggle,
        winit::keyboard::KeyCode::Escape => InventoryKey::Back,
        _ => InventoryKey::Other,
    };
    reduce_inventory_key(
        focus,
        key,
        state == winit::event::ElementState::Pressed,
        repeat,
        modified,
    )
}

/// Polled path: `InputState` already suppresses held-key repeats.
#[allow(dead_code)] // the binary consumes it; the tests pin the contract
pub fn poll_inventory_hotkey(input: &engine_core::InputState, focus: MapFocus) -> InventoryAction {
    if input.was_key_pressed(winit::keyboard::KeyCode::KeyI) {
        return reduce_inventory_key(focus, InventoryKey::Toggle, true, false, false);
    }
    InventoryAction::Defer
}

/// Gameplay appearance summary plus the inventory hint, because `[I]` is only
/// live in play (the splash/lobby row uses [`outfit_line`] with `[C]`/`[H]`/`[B]`).
pub fn outfit_summary(appearance: &CharacterAppearance) -> String {
    format!(
        "OUTFIT {}/{}   {}   {}   {}",
        appearance.top_palette_idx,
        appearance.bottom_palette_idx,
        appearance.headwear().label(),
        appearance.back_gear().label(),
        crate::inventory::TOGGLE_HINT,
    )
}

/// Thin wrapper that turns reference-unit layout into snapped physical pixels
/// and scalable text. Every panel in this file is authored in the 1920x1080
/// reference space and anchored, so the same numbers work at 720p and 4K.
struct Ui<'a> {
    hud: &'a mut Hud2d,
    layout: UiLayout,
}

impl<'a> Ui<'a> {
    fn new(hud: &'a mut Hud2d, layout: &UiLayout) -> Self {
        Self {
            hud,
            layout: *layout,
        }
    }

    fn design(&self) -> (f32, f32) {
        self.layout.design
    }

    fn fill(&mut self, r: UiRect, color: [f32; 4]) {
        self.hud.push_rect(r.x, r.y, r.w, r.h, color);
    }

    fn text(
        &mut self,
        anchor: UiAnchor,
        dx: f32,
        dy: f32,
        scale: f32,
        text: &str,
        color: [f32; 4],
    ) {
        let (ax, ay) = self.layout.anchor(anchor);
        let x = ax + dx * self.layout.unit;
        let y = ay + dy * self.layout.unit;
        self.text_at(x, y, scale, text, color);
    }

    /// Text at an already-resolved physical position.
    fn text_at(&mut self, x: f32, y: f32, scale: f32, text: &str, color: [f32; 4]) {
        self.hud.push_text(
            x.round(),
            y.round(),
            self.layout.text_em(scale),
            text,
            color,
        );
    }

    fn text_in(&mut self, r: UiRect, dx: f32, dy: f32, scale: f32, text: &str, color: [f32; 4]) {
        self.text_at(
            r.x + self.layout.px(dx),
            r.y + self.layout.px(dy),
            scale,
            text,
            color,
        );
    }

    fn text_right_in(
        &mut self,
        r: UiRect,
        right_pad: f32,
        dy: f32,
        scale: f32,
        text: &str,
        color: [f32; 4],
    ) {
        let width = self.text_w(text, scale);
        self.text_in(
            r,
            r.w / self.layout.unit - right_pad - width,
            dy,
            scale,
            text,
            color,
        )
    }

    /// Text whose *right* edge sits at `anchor + dx`.
    fn text_right(
        &mut self,
        anchor: UiAnchor,
        dx: f32,
        dy: f32,
        scale: f32,
        text: &str,
        color: [f32; 4],
    ) {
        let width = self.text_w(text, scale);
        self.text(anchor, dx - width, dy, scale, text, color);
    }

    /// Measured text width in reference units.
    fn text_w(&mut self, text: &str, scale: f32) -> f32 {
        let em = self.layout.text_em(scale);
        self.hud.measure_text(text, em) / self.layout.unit
    }

    /// World-projected label pill centred on a physical pixel position.
    fn marker(&mut self, sx: f32, sy: f32, text: &str, scale: f32, bg: [f32; 4], fg: [f32; 4]) {
        let em = self.layout.text_em(scale);
        let tw = self.hud.measure_text(text, em);
        let w = tw + self.layout.px(10.0);
        let h = self.layout.px(16.0);
        let x = (sx - w * 0.5).round();
        let y = (sy - h * 0.5).round();
        self.hud.push_rect(x, y, w, h, bg);
        self.hud.push_text(
            x + self.layout.px(5.0),
            y + self.layout.px(2.0),
            em,
            text,
            fg,
        );
    }

    fn pulse_beacon(&mut self, sx: f32, sy: f32, time: f32, label: &str, color: [f32; 4]) {
        let pulse = 0.5 + 0.5 * (time * 3.2).sin();
        for (radius, alpha) in [
            (self.layout.px(18.0 + 9.0 * pulse), 0.26 + pulse * 0.24),
            (self.layout.px(8.0 + 2.0 * pulse), 0.68),
        ] {
            let segments = 24;
            for segment in 0..segments {
                let a0 = std::f32::consts::TAU * segment as f32 / segments as f32;
                let a1 = std::f32::consts::TAU * (segment + 1) as f32 / segments as f32;
                self.hud.push_line(
                    sx + a0.cos() * radius,
                    sy + a0.sin() * radius,
                    sx + a1.cos() * radius,
                    sy + a1.sin() * radius,
                    self.layout.px(2.0),
                    [color[0], color[1], color[2], alpha],
                );
            }
        }
        let core = self.layout.px(5.0 + 2.0 * pulse);
        self.fill(
            UiRect {
                x: sx - core * 0.5,
                y: sy - core * 0.5,
                w: core,
                h: core,
            },
            color,
        );
        self.marker(
            sx,
            sy + self.layout.px(34.0),
            label,
            1.2,
            [0.03, 0.08, 0.08, 0.88],
            color,
        );
    }
}

/// Panels that the layout tests treat as "main" and check for overlap/clipping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudPanel {
    Radar,
    TopBar,
    TargetBar,
    Telemetry,
    Killfeed,
    Health,
    BodyParts,
    Weapon,
    Objective,
    RaidStatus,
    ModeBadge,
    CenterPrompt,
    BuyMenu,
    InteractionPrompt,
}

pub struct PanelRect {
    pub panel: HudPanel,
    pub rect: UiRect,
}

fn top_bar_width(mode: HudMode) -> f32 {
    match mode {
        HudMode::Gta => 460.0,
        HudMode::Raid => 340.0,
        HudMode::Hunt => 300.0,
        HudMode::GunRace => 340.0,
        HudMode::CoopSiege => 360.0,
        _ => 220.0,
    }
}

/// Shared anchor layout for a panel. Both the draw path and the layout tests
/// call this, so the tested geometry is the drawn geometry.
pub fn panel_rect(layout: &UiLayout, mode: HudMode, panel: HudPanel) -> UiRect {
    match panel {
        HudPanel::Radar => layout.rect(UiAnchor::TopLeft, 2.0, 2.0, 136.0, 136.0),
        HudPanel::TopBar => {
            // Keep the centre bar clear of the top-right telemetry card on
            // narrow/HiDPI windows where the design space shrinks below 1080p.
            let w =
                top_bar_width(mode).min((layout.design.0 - 2.0 * (294.0 + 12.0 + 16.0)).max(160.0));
            layout.rect(UiAnchor::TopCenter, 0.0, 0.0, w, 38.0)
        }
        HudPanel::TargetBar => {
            let w = if mode == HudMode::CoopSiege {
                340.0
            } else {
                300.0
            };
            layout.rect(UiAnchor::TopCenter, 0.0, 40.0, w, 34.0)
        }
        HudPanel::Telemetry => layout.rect(UiAnchor::TopRight, 0.0, 0.0, 294.0, 44.0),
        HudPanel::Killfeed => layout.rect(UiAnchor::TopRight, 0.0, 54.0, 264.0, 68.0),
        HudPanel::Health => layout.rect(UiAnchor::BottomLeft, 2.0, 0.0, 270.0, 54.0),
        HudPanel::BodyParts => layout.rect(UiAnchor::BottomLeft, 284.0, 0.0, 250.0, 140.0),
        HudPanel::Weapon => layout.rect(UiAnchor::BottomRight, 0.0, 0.0, 244.0, 100.0),
        HudPanel::Objective => layout.rect(UiAnchor::TopLeft, 0.0, 178.0, 330.0, 96.0),
        HudPanel::RaidStatus => layout.rect(UiAnchor::TopLeft, 0.0, 178.0, 304.0, 108.0),
        HudPanel::ModeBadge => {
            let w = match mode {
                HudMode::Gta => 250.0,
                HudMode::Hunt => 250.0,
                HudMode::GunRace | HudMode::CoopSiege => 250.0,
                _ => 300.0,
            };
            layout.rect(UiAnchor::TopLeft, 0.0, 150.0, w, 22.0)
        }
        HudPanel::CenterPrompt => layout.rect(UiAnchor::Center, 0.0, 48.0, 340.0, 34.0),
        HudPanel::BuyMenu => {
            // Centre the buy menu in the whole safe area; on a short design
            // space (HiDPI laptop) lift it above the body-part panel so the
            // two never overlap.
            let mut r = layout.rect(UiAnchor::Center, 0.0, 0.0, 420.0, 325.0);
            if mode == HudMode::BombDefusal {
                let body = layout.rect(UiAnchor::BottomLeft, 284.0, 0.0, 250.0, 140.0);
                let limit = body.y - layout.px(8.0) - r.h;
                if r.y > limit {
                    r.y = limit.max(layout.safe().y);
                }
            }
            r
        }
        HudPanel::InteractionPrompt => {
            layout.rect(UiAnchor::BottomCenter, 0.0, -174.0, 460.0, 24.0)
        }
    }
}

/// All main panels a mode can show, for the 720p/1080p/1440p/ultrawide/4K
/// layout tests.
pub fn layout_panels(layout: &UiLayout, mode: HudMode) -> Vec<PanelRect> {
    let vis = HudVisibility::for_mode(mode);
    let mut panels = Vec::new();
    let mut push = |panel: HudPanel| {
        panels.push(PanelRect {
            panel,
            rect: panel_rect(layout, mode, panel),
        });
    };
    if vis.radar {
        push(HudPanel::Radar);
    }
    if vis.top_bar {
        push(HudPanel::TopBar);
    }
    if vis.target_bars || vis.gta_panels {
        if vis.target_bars {
            push(HudPanel::TargetBar);
        }
    }
    if vis.telemetry {
        push(HudPanel::Telemetry);
    }
    if vis.killfeed {
        push(HudPanel::Killfeed);
    }
    if vis.health_compact {
        push(HudPanel::Health);
    }
    if vis.body_parts {
        push(HudPanel::BodyParts);
    }
    if vis.weapon {
        push(HudPanel::Weapon);
    }
    if vis.gta_panels {
        push(HudPanel::Objective);
        push(HudPanel::InteractionPrompt);
    }
    if vis.raid_panels {
        push(HudPanel::RaidStatus);
    }
    if vis.buy_menu {
        push(HudPanel::BuyMenu);
    }
    // Every gameplay mode draws the top-left mode badge strip.
    push(HudPanel::ModeBadge);
    // The click-to-lock prompt shares the centre with the crosshair but is not
    // shown while the buy menu is open.
    if vis.crosshair && !vis.buy_menu {
        push(HudPanel::CenterPrompt);
    }
    panels
}

/// Full-screen pre-game splash menu (Single Player / Multiplayer / Settings).
pub fn build_splash_menu(
    hud: &mut Hud2d,
    layout: &UiLayout,
    menu: &SplashMenu,
    settings: &SettingsValues,
    appearance: Option<&CharacterAppearance>,
) {
    hud.clear();
    let mut ui = Ui::new(hud, layout);
    let (w, h) = ui.layout.physical;
    let (dw, _dh) = ui.design();

    ui.hud
        .push_rect(0.0, 0.0, w, h, ui_theme::with_alpha(ui_theme::INK, 0.82));
    ui.hud.push_rect(
        0.0,
        0.0,
        ui.layout.px(3.0),
        h,
        ui_theme::with_alpha(ui_theme::FOCUS_JADE, 0.85),
    );

    let x = (dw * 0.10).clamp(56.0, 180.0) - 16.0;
    ui.text(
        UiAnchor::TopLeft,
        x,
        48.0,
        7.5,
        "GTCSA",
        ui_theme::TEXT_PRIMARY,
    );
    ui.text(
        UiAnchor::TopLeft,
        x + 4.0,
        118.0,
        2.3,
        ui_bindings::city_subtitle(menu.selected_map().label()),
        ui_theme::FOCUS_JADE,
    );
    ui.text(
        UiAnchor::TopLeft,
        x + 4.0,
        148.0,
        1.5,
        "Urban Tactical Sandbox",
        ui_theme::TEXT_SECONDARY,
    );

    match menu.screen() {
        SplashScreen::Main => draw_splash_main(&mut ui, menu, x),
        SplashScreen::ModeSelect => draw_mode_select_page(&mut ui, menu, x),
        SplashScreen::Settings => draw_settings_page(&mut ui, menu, settings, x),
    }

    // v0.2.3 outfit row: the lobby / menu preview of the appearance the player
    // will spawn and publish through `char_select`.
    if let Some(appearance) = appearance {
        let row = ui.layout.rect(
            UiAnchor::BottomLeft,
            x,
            -62.0,
            560.0_f32.min(dw - 32.0 - x * 2.0),
            24.0,
        );
        ui.fill(row, ui_theme::with_alpha(ui_theme::PANEL, 0.92));
        ui.fill(
            UiRect {
                w: ui.layout.px(3.0),
                ..row
            },
            ui_theme::FOCUS_JADE,
        );
        ui.text_in(
            row,
            12.0,
            5.0,
            1.3,
            &outfit_line(appearance),
            ui_theme::TEXT_PRIMARY,
        );
    }

    let footer_h = ui.layout.px(42.0);
    ui.hud.push_rect(
        0.0,
        h - footer_h,
        w,
        footer_h,
        ui_theme::with_alpha(ui_theme::INK, 0.92),
    );
    ui.hud
        .push_rect(0.0, h - footer_h, w, ui.layout.px(1.0), ui_theme::KEYLINE);
    let footer = ui_bindings::splash_footer(menu.screen());
    ui.text(
        UiAnchor::BottomLeft,
        x,
        -11.0,
        1.5,
        footer,
        ui_theme::TEXT_SECONDARY,
    );
    // The footer tracks the workspace version, so a release bump can never
    // leave the splash advertising a stale build.
    let ver = concat!("GTCSA ", env!("CARGO_PKG_VERSION"));
    ui.text_right(
        UiAnchor::BottomRight,
        -x,
        -11.0,
        1.4,
        ver,
        ui_theme::with_alpha(ui_theme::TEXT_SECONDARY, 0.78),
    );
}

/// In-game Esc pause overlay. `Left`/`Right` on the quality row applies the
/// preset to the live renderer immediately; `Resume` or Esc closes the overlay.
pub fn build_pause_menu(
    hud: &mut Hud2d,
    layout: &UiLayout,
    pause: &PauseMenu,
    settings: &SettingsValues,
) {
    hud.clear();
    let mut ui = Ui::new(hud, layout);
    let (w, h) = ui.layout.physical;
    let (dw, dh) = ui.design();
    ui.hud
        .push_rect(0.0, 0.0, w, h, ui_theme::with_alpha(ui_theme::INK, 0.72));

    let panel_w = 620.0_f32.min(dw - 80.0).max(380.0);
    let panel_h = 440.0_f32.min(dh - 40.0);
    // UiAnchor::Center already subtracts half the rectangle size.
    let panel = ui.layout.rect(UiAnchor::Center, 0.0, 0.0, panel_w, panel_h);
    ui.fill(panel, ui_theme::with_alpha(ui_theme::PANEL, 0.97));
    ui.fill(
        UiRect {
            h: ui.layout.px(2.0),
            ..panel
        },
        ui_theme::FOCUS_JADE,
    );
    ui.fill(
        UiRect {
            y: panel.bottom() - ui.layout.px(1.0),
            h: ui.layout.px(1.0),
            ..panel
        },
        ui_theme::KEYLINE,
    );

    ui.text_in(panel, 34.0, 30.0, 4.0, "Paused", ui_theme::TEXT_PRIMARY);
    ui.text_in(
        panel,
        36.0,
        82.0,
        1.6,
        "Changes apply live",
        ui_theme::TEXT_SECONDARY,
    );

    let row_w = panel_w - 68.0;
    let row_h = 46.0;
    for (idx, item) in PauseItem::ALL.iter().enumerate() {
        let y = 114.0 + idx as f32 * (row_h + 8.0);
        let row = ui.layout.rect(
            UiAnchor::TopLeft,
            panel.x / ui.layout.unit + 34.0,
            panel.y / ui.layout.unit + y,
            row_w,
            row_h,
        );
        let selected = idx == pause.index();
        ui.fill(
            row,
            if selected {
                ui_theme::PANEL_ELEVATED
            } else {
                ui_theme::with_alpha(ui_theme::INK, 0.60)
            },
        );
        if selected {
            ui.fill(
                UiRect {
                    w: ui.layout.px(3.0),
                    ..row
                },
                ui_theme::FOCUS_JADE,
            );
        }
        let label_col = if selected {
            ui_theme::TEXT_PRIMARY
        } else {
            ui_theme::TEXT_SECONDARY
        };
        ui.text_in(row, 22.0, 14.0, 2.2, item.label(), label_col);
        if *item == PauseItem::Quality {
            let value = settings.quality.label();
            ui.text_right_in(
                row,
                22.0,
                14.0,
                2.2,
                value,
                if selected {
                    ui_theme::OBJECTIVE_AMBER
                } else {
                    ui_theme::TEXT_SECONDARY
                },
            );
        }
    }

    ui.text_in(
        panel,
        34.0,
        panel_h - 66.0,
        1.5,
        settings.quality.summary(),
        ui_theme::TEXT_SECONDARY,
    );
    ui.text_in(
        panel,
        34.0,
        panel_h - 36.0,
        1.5,
        ui_bindings::pause_footer(),
        ui_theme::with_alpha(ui_theme::TEXT_SECONDARY, 0.85),
    );
}

/// Panel rectangle of the wearable inventory (reference units, 1920x1080).
///
/// Shared by [`build_inventory`] and [`inventory_row_at`], so the rectangle the
/// mouse clicks is exactly the rectangle that was drawn.
pub fn inventory_panel_rect(layout: &UiLayout, rows: usize) -> UiRect {
    let (dw, dh) = layout.design;
    let panel_w = 620.0_f32.min(dw - 80.0).max(380.0);
    let wanted = inventory_panel_height(rows);
    let panel_h = wanted.min(dh - 40.0);
    layout.rect(
        UiAnchor::Center,
        -panel_w * 0.5,
        -panel_h * 0.5,
        panel_w,
        panel_h,
    )
}

/// Panel height that fits `rows` wearable rows plus the header and footer.
fn inventory_panel_height(rows: usize) -> f32 {
    (INVENTORY_ROWS_TOP
        + rows.max(1) as f32 * (INVENTORY_ROW_H + INVENTORY_ROW_GAP)
        + INVENTORY_FOOTER_H)
        .max(240.0)
}

/// Reference-unit height of one inventory row.
const INVENTORY_ROW_H: f32 = 34.0;
/// Reference-unit gap between inventory rows.
const INVENTORY_ROW_GAP: f32 = 6.0;
/// Reference-unit offset from the panel top to the first row.
const INVENTORY_ROWS_TOP: f32 = 96.0;
/// Reference-unit space kept for the hint line at the bottom.
const INVENTORY_FOOTER_H: f32 = 52.0;

/// Clickable rectangles of every inventory row, top to bottom.
pub fn inventory_rows(layout: &UiLayout, rows: usize) -> Vec<UiRect> {
    let panel = inventory_panel_rect(layout, rows);
    (0..rows)
        .map(|idx| UiRect {
            x: panel.x + layout.px(24.0),
            y: panel.y
                + layout
                    .px(INVENTORY_ROWS_TOP + idx as f32 * (INVENTORY_ROW_H + INVENTORY_ROW_GAP)),
            w: panel.w - layout.px(48.0),
            h: layout.px(INVENTORY_ROW_H),
        })
        .collect()
}

/// Row index under a physical-pixel cursor position, `None` outside the rows.
pub fn inventory_row_at(layout: &UiLayout, rows: usize, cursor: (f32, f32)) -> Option<usize> {
    inventory_rows(layout, rows).into_iter().position(|row| {
        cursor.0 >= row.x
            && cursor.0 <= row.right()
            && cursor.1 >= row.y
            && cursor.1 <= row.bottom()
    })
}

/// Wearable inventory panel (v0.2.13 item 3).
///
/// Every row is the head/back attachment the player owns; `EQUIP`/`UNEQUIP` is
/// the live action, and the worn rows carry the accent bar. Keyboard and mouse
/// share [`inventory_rows`], so both hit the same targets.
pub fn build_inventory(hud: &mut Hud2d, layout: &UiLayout, inventory: &Inventory) {
    hud.clear();
    let mut ui = Ui::new(hud, layout);
    let (w, h) = layout.physical;
    ui.hud
        .push_rect(0.0, 0.0, w, h, [0.008, 0.012, 0.020, 0.72]);
    ui.hud
        .push_rect(0.0, 0.0, layout.px(6.0), h, [0.10, 0.90, 0.70, 0.90]);

    let rows = inventory.rows().len();
    let panel = inventory_panel_rect(layout, rows);
    ui.fill(panel, [0.025, 0.040, 0.065, 0.96]);
    ui.fill(
        UiRect {
            h: layout.px(3.0),
            ..panel
        },
        NEON_TEAL,
    );
    ui.fill(
        UiRect {
            y: panel.bottom() - layout.px(3.0),
            h: layout.px(3.0),
            ..panel
        },
        NEON_MAGENTA,
    );

    ui.text_in(
        panel,
        26.0,
        26.0,
        3.2,
        crate::inventory::PANEL_TITLE,
        [0.95, 0.98, 1.0, 1.0],
    );
    ui.text_in(
        panel,
        28.0,
        66.0,
        1.4,
        "OWNED WEARABLES - EQUIP OR TAKE OFF",
        MUTED_TEXT,
    );

    for (idx, (row, wearable)) in inventory_rows(layout, rows)
        .into_iter()
        .zip(inventory.rows())
        .enumerate()
    {
        let selected = idx == inventory.cursor();
        ui.fill(
            row,
            if selected {
                [0.06, 0.20, 0.17, 0.96]
            } else if wearable.equipped {
                [0.05, 0.12, 0.14, 0.92]
            } else {
                [0.035, 0.055, 0.085, 0.86]
            },
        );
        if wearable.equipped {
            ui.fill(
                UiRect {
                    w: layout.px(5.0),
                    ..row
                },
                NEON_AMBER,
            );
        }
        if selected {
            ui.fill(
                UiRect {
                    w: layout.px(3.0),
                    ..row
                },
                NEON_TEAL,
            );
        }
        let label_col = if selected {
            [0.85, 1.0, 0.92, 1.0]
        } else {
            [0.80, 0.86, 0.94, 1.0]
        };
        ui.text_in(row, 16.0, 8.0, 1.7, &wearable.title(), label_col);
        ui.text_right_in(
            row,
            16.0,
            8.0,
            1.7,
            wearable.action_label(),
            if wearable.equipped {
                NEON_AMBER
            } else if selected {
                NEON_TEAL
            } else {
                MUTED_TEXT
            },
        );
    }

    ui.text_in(
        panel,
        26.0,
        panel.h / layout.unit - 28.0,
        1.3,
        crate::inventory::PANEL_HINT,
        [0.55, 0.66, 0.78, 1.0],
    );
}

fn draw_splash_main(ui: &mut Ui<'_>, menu: &SplashMenu, x: f32) {
    let (dw, dh) = ui.design();
    let row_w = 560.0_f32.min(dw - 32.0 - x * 2.0).max(340.0);
    let row_h = 50.0;
    let gap = 10.0;
    let list_y = (dh * 0.30).max(160.0);

    for (idx, item) in SplashItem::ALL.iter().enumerate() {
        let y = list_y + idx as f32 * (row_h + gap);
        let row = ui.layout.rect(UiAnchor::TopLeft, x, y, row_w, row_h);
        let selected = idx == menu.splash_index();
        ui.fill(
            row,
            if selected {
                ui_theme::PANEL_ELEVATED
            } else {
                ui_theme::with_alpha(ui_theme::PANEL, 0.82)
            },
        );
        ui.fill(
            UiRect {
                h: ui.layout.px(1.0),
                ..row
            },
            if selected {
                ui_theme::FOCUS_JADE
            } else {
                ui_theme::KEYLINE
            },
        );
        if selected {
            ui.fill(
                UiRect {
                    w: ui.layout.px(3.0),
                    ..row
                },
                ui_theme::FOCUS_JADE,
            );
        }
        let label_col = if selected {
            ui_theme::TEXT_PRIMARY
        } else {
            ui_theme::TEXT_SECONDARY
        };
        ui.text_in(row, 26.0, 16.0, 3.0, item.label(), label_col);
        match item {
            SplashItem::Map => {
                // Keep the active map visible without entering another page.
                ui.text_right_in(
                    row,
                    20.0,
                    20.0,
                    1.9,
                    menu.selected_map().label(),
                    if selected { NEON_AMBER } else { MUTED_TEXT },
                );
            }
            SplashItem::Character => {
                let character = menu
                    .selected_character()
                    .display_name()
                    .to_ascii_uppercase();
                ui.text_right_in(
                    row,
                    20.0,
                    20.0,
                    1.9,
                    &character,
                    if selected { NEON_AMBER } else { MUTED_TEXT },
                );
            }
            _ => {
                let num = format!("[{}]", idx + 1);
                ui.text_right_in(
                    row,
                    20.0,
                    22.0,
                    1.9,
                    &num,
                    if selected { NEON_AMBER } else { MUTED_TEXT },
                );
            }
        }
    }

    let desc_y = list_y + SplashItem::ALL.len() as f32 * (row_h + gap) + 6.0;
    if desc_y + 44.0 < dh - 46.0 {
        let desc = menu.selected_item().description();
        let row = ui.layout.rect(UiAnchor::TopLeft, x, desc_y, row_w, 34.0);
        ui.fill(row, [0.03, 0.05, 0.08, 0.88]);
        ui.fill(
            UiRect {
                w: ui.layout.px(3.0),
                ..row
            },
            NEON_AMBER,
        );
        ui.text_in(row, 16.0, 11.0, 1.7, desc, [0.90, 0.94, 1.0, 1.0]);
    }

    // Right-hand info column: engine/session summary.
    let panel_x = x + row_w + 48.0;
    if panel_x + 220.0 < dw {
        let panel = ui.layout.rect(
            UiAnchor::TopLeft,
            panel_x,
            list_y,
            300.0,
            SplashItem::ALL.len() as f32 * (row_h + gap) - gap,
        );
        ui.fill(panel, [0.03, 0.05, 0.08, 0.80]);
        ui.text_in(panel, 20.0, 18.0, 2.0, "SESSION", NEON_MAGENTA);
        let map_line = format!(
            "MAP   {}",
            crate::city_chunks::geography_cq::map_label().trim_start_matches("MAP · ")
        );
        let lines = [
            "MODE  OFFLINE OR ONLINE",
            map_line.as_str(),
            "TICK  128 HZ SIMULATION",
            "INPUT 3RD PERSON TACTICAL",
        ];
        for (i, line) in lines.iter().enumerate() {
            ui.text_in(panel, 20.0, 54.0 + i as f32 * 26.0, 1.5, line, MUTED_TEXT);
        }
        ui.fill(
            UiRect {
                x: panel.x + ui.layout.px(20.0),
                y: panel.y + ui.layout.px(180.0),
                w: ui.layout.px(260.0),
                h: ui.layout.px(2.0),
            },
            [0.10, 0.18, 0.24, 1.0],
        );
        ui.text_in(
            panel,
            20.0,
            200.0,
            1.5,
            "SELECT A MODE TO BEGIN",
            [0.55, 0.95, 0.72, 1.0],
        );
    }
}

fn draw_mode_select_page(ui: &mut Ui<'_>, menu: &SplashMenu, x: f32) {
    let (dw, dh) = ui.design();
    let row_w = 560.0_f32.min(dw - 32.0 - x * 2.0).max(340.0);
    let row_h = 58.0;
    let gap = 16.0;
    let list_y = (dh * 0.34).max(210.0);

    ui.text(
        UiAnchor::TopLeft,
        x,
        list_y - 42.0,
        2.3,
        "SINGLE PLAYER",
        NEON_AMBER,
    );
    let heading_w = ui.text_w("SINGLE PLAYER", 2.3);
    ui.text(
        UiAnchor::TopLeft,
        x + heading_w + 18.0,
        list_y - 38.0,
        1.5,
        "OFFLINE MATCH AGAINST TACTICAL BOTS",
        MUTED_TEXT,
    );

    let descriptions = [
        "CLASSIC BOMB DEFUSAL VS BOTS",
        "ONE LIFE PVE BOUNTY - THREE TARGETS",
        "OPEN-CITY FREE ROAM - WANTED RESPONSE",
    ];
    for (idx, mode) in SINGLE_PLAYER_MODES.iter().enumerate() {
        let y = list_y + idx as f32 * (row_h + gap);
        let row = ui.layout.rect(UiAnchor::TopLeft, x, y, row_w, row_h);
        let selected = idx == menu.mode_index();
        ui.fill(
            row,
            if selected {
                ui_theme::PANEL_ELEVATED
            } else {
                ui_theme::with_alpha(ui_theme::PANEL, 0.82)
            },
        );
        ui.fill(
            UiRect {
                h: ui.layout.px(1.0),
                ..row
            },
            if selected {
                ui_theme::FOCUS_JADE
            } else {
                ui_theme::KEYLINE
            },
        );
        if selected {
            ui.fill(
                UiRect {
                    w: ui.layout.px(3.0),
                    ..row
                },
                ui_theme::FOCUS_JADE,
            );
        }
        let label_col = if selected {
            ui_theme::TEXT_PRIMARY
        } else {
            ui_theme::TEXT_SECONDARY
        };
        ui.text_in(row, 26.0, 14.0, 2.6, mode.display_name(), label_col);
        ui.text_in(
            row,
            26.0,
            40.0,
            1.5,
            descriptions[idx],
            [0.62, 0.72, 0.82, 1.0],
        );
        let num = format!("[{}]", idx + 1);
        ui.text_right_in(
            row,
            20.0,
            22.0,
            1.9,
            &num,
            if selected { NEON_AMBER } else { MUTED_TEXT },
        );
    }

    // Right-hand panel: the selected mode's rule summary.
    let panel_x = x + row_w + 48.0;
    if panel_x + 220.0 < dw {
        let mode = menu.selected_single_mode();
        let panel = ui.layout.rect(
            UiAnchor::TopLeft,
            panel_x,
            list_y,
            300.0,
            SINGLE_PLAYER_MODES.len() as f32 * (row_h + gap) - gap,
        );
        ui.fill(panel, [0.03, 0.05, 0.08, 0.80]);
        ui.text_in(panel, 20.0, 18.0, 2.0, mode.label(), NEON_MAGENTA);
        let lines: [&str; 4] = match mode {
            GameMode::Hunt => [
                "TARGETS 3 HIGH VALUE BOTS",
                "LIVES    ONE - NO RESPAWN",
                "CLOCK    8 MINUTES",
                "PRESS F5 TO RESTART",
            ],
            GameMode::Gta => [
                "FORMAT   OPEN CITY SANDBOX",
                "HEAT     0-5 STARS - SWAT AT 3+",
                "FIXERS   FOUR - JOURNAL [J]",
                "PRESS ENTER TO DEPLOY",
            ],
            _ => [
                "FORMAT   5 V 5 BOMB",
                "SITES    A / B PLANT",
                "ROUNDS   90 SECOND TIMER",
                "BUY MENU [B] IN SPAWN",
            ],
        };
        for (i, line) in lines.iter().enumerate() {
            ui.text_in(panel, 20.0, 54.0 + i as f32 * 26.0, 1.5, line, MUTED_TEXT);
        }
        ui.fill(
            UiRect {
                x: panel.x + ui.layout.px(20.0),
                y: panel.y + ui.layout.px(176.0),
                w: ui.layout.px(260.0),
                h: ui.layout.px(2.0),
            },
            [0.10, 0.18, 0.24, 1.0],
        );
        ui.text_in(
            panel,
            20.0,
            196.0,
            1.5,
            "PRESS ENTER TO DEPLOY",
            [0.55, 0.95, 0.72, 1.0],
        );
    }
}

fn draw_settings_page(ui: &mut Ui<'_>, menu: &SplashMenu, settings: &SettingsValues, x: f32) {
    let (dw, dh) = ui.design();
    let row_w = 760.0_f32.min(dw - 32.0 - x * 2.0).max(420.0);
    let row_h = 52.0;
    let gap = 10.0;
    let list_y = (dh * 0.32).max(200.0);

    ui.text(
        UiAnchor::TopLeft,
        x,
        list_y - 38.0,
        2.3,
        "SETTINGS",
        NEON_AMBER,
    );
    let heading_w = ui.text_w("SETTINGS", 2.3);
    ui.text(
        UiAnchor::TopLeft,
        x + heading_w + 18.0,
        list_y - 34.0,
        1.5,
        "APPLIED LIVE TO THE RENDERER",
        MUTED_TEXT,
    );

    for (idx, item) in SettingsItem::ALL.iter().enumerate() {
        let y = list_y + idx as f32 * (row_h + gap);
        let row = ui.layout.rect(UiAnchor::TopLeft, x, y, row_w, row_h);
        let selected = idx == menu.settings_index();
        ui.fill(
            row,
            if selected {
                ui_theme::PANEL_ELEVATED
            } else {
                ui_theme::with_alpha(ui_theme::PANEL, 0.82)
            },
        );
        ui.fill(
            UiRect {
                h: ui.layout.px(1.0),
                ..row
            },
            if selected {
                ui_theme::FOCUS_JADE
            } else {
                ui_theme::KEYLINE
            },
        );
        if selected {
            ui.fill(
                UiRect {
                    w: ui.layout.px(3.0),
                    ..row
                },
                ui_theme::FOCUS_JADE,
            );
        }
        let label_col = if selected {
            ui_theme::TEXT_PRIMARY
        } else {
            ui_theme::TEXT_SECONDARY
        };
        ui.text_in(row, 26.0, 15.0, 2.2, item.label(), label_col);

        let value = settings.value_text(*item);
        let value_scale = 2.4;
        let value_col = if selected {
            NEON_AMBER
        } else {
            [0.70, 0.80, 0.90, 1.0]
        };
        ui.text_right_in(row, 30.0, 13.0, value_scale, &value, value_col);
    }

    let hint_y = list_y + SettingsItem::ALL.len() as f32 * (row_h + gap) + 4.0;
    let hint = ui.layout.rect(UiAnchor::TopLeft, x, hint_y, row_w, 34.0);
    ui.fill(hint, [0.03, 0.05, 0.08, 0.88]);
    ui.fill(
        UiRect {
            w: ui.layout.px(3.0),
            ..hint
        },
        NEON_AMBER,
    );
    let text = match menu.selected_setting() {
        SettingsItem::Quality => format!(
            "{} - {}",
            menu.selected_setting().hint(),
            settings.quality.summary()
        ),
        other => other.hint().to_string(),
    };
    ui.text_in(hint, 16.0, 11.0, 1.7, &text, [0.90, 0.94, 1.0, 1.0]);
}

pub struct LobbyHudState<'a> {
    pub open: bool,
    pub focus_code: bool,
    pub username: &'a str,
    pub lobby_code: &'a str,
    pub selected_char: Option<CharacterChoice>,
    pub connected: bool,
    pub status: &'a str,
    pub remotes: &'a HashMap<u32, RemotePlayer>,
    pub view_proj: Mat4,
    pub lobby_mode: GameMode,
    /// v0.2.1 protocol-3 RAID room selected in the lobby ([F7]).
    pub lobby_raid: bool,
    pub mode: Option<&'a ModeConfig>,
    pub mode_state: Option<&'a ModeStateSnapshot>,
    pub my_id: u32,
    /// v0.2.3 customisation previewed / published by this peer.
    pub appearance: Option<&'a CharacterAppearance>,
}

pub struct ModeHudState<'a> {
    pub mode: GameMode,
    pub hunt: Option<&'a HuntState>,
    pub gunrace: Option<&'a GunRaceState>,
    pub siege: Option<&'a CoopSiegeState>,
    pub gta: Option<GtaHudState<'a>>,
}

/// v0.2.3 minimap layer: the renderer owns the static vertex cache, `data` is
/// the baked city document and `icons` refresh every frame.
pub struct MinimapHud<'a> {
    pub renderer: &'a mut MinimapRenderer,
    pub data: &'a MinimapData,
    pub pose: MinimapPose,
    pub view: MinimapView,
    pub icons: &'a [MinimapIcon],
    pub current_district: Option<&'a str>,
}

/// Centered map panel: 80% of the safe area, centred on the safe centre and
/// snapped to whole physical pixels.
pub fn centered_map_panel(layout: &UiLayout) -> UiRect {
    let safe = layout.safe();
    let w = (safe.w * 0.8).round().max(1.0);
    let h = (safe.h * 0.8).round().max(1.0);
    UiRect {
        x: (safe.x + (safe.w - w) * 0.5).round(),
        y: (safe.y + (safe.h - h) * 0.5).round(),
        w,
        h,
    }
}

/// The map's fitted rectangle inside `panel`: preserves aspect ratio and
/// letterboxes the unused space instead of stretching the city.
pub fn map_content_rect(panel: UiRect, bounds: MinimapBounds) -> UiRect {
    let bw = bounds.width().max(1.0e-3);
    let bh = bounds.height().max(1.0e-3);
    let scale = (panel.w / bw).min(panel.h / bh);
    let w = (bw * scale).round().max(1.0);
    let h = (bh * scale).round().max(1.0);
    UiRect {
        x: (panel.x + (panel.w - w) * 0.5).round(),
        y: (panel.y + (panel.h - h) * 0.5).round(),
        w,
        h,
    }
}

fn label_text_box(ui: &mut Ui<'_>, text: &str, scale: f32, center: Vec2) -> UiRect {
    let em = ui.layout.text_em(scale);
    let w = ui.hud.measure_text(text, em).ceil() + ui.layout.px(7.0);
    let h = (em + ui.layout.px(3.0)).ceil();
    UiRect {
        x: (center.x - w * 0.5).round(),
        y: (center.y - h * 0.5).round(),
        w,
        h,
    }
}

fn box_inside(outer: UiRect, inner: UiRect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.right() <= outer.right()
        && inner.bottom() <= outer.bottom()
}

fn box_hits(accepted: &[UiRect], candidate: UiRect) -> bool {
    accepted.iter().any(|box_| box_.intersects(&candidate))
}

fn district_text(name: &str, script: MinimapTextScript) -> String {
    if script == MinimapTextScript::Latin {
        return name.to_string();
    }
    match name {
        "JIEFANGBEI" => "解放碑".into(),
        "HONGYADONG" => "洪崖洞".into(),
        "JIALING RIVERSIDE" => "嘉陵江滨江".into(),
        "CHAOTIANMEN" => "朝天门".into(),
        "DONGSHUIMEN" => "东水门".into(),
        "TAIPINGMEN" => "太平门".into(),
        "NANJIMEN" => "南纪门".into(),
        "JIAOCHANGKOU" => "较场口".into(),
        "TONGYUANMEN" => "通远门".into(),
        other => other.to_string(),
    }
}

/// Draws the compact follow radar and its current-street label.
///
/// The callout is deliberately small: it names the player's street and at most
/// two important nearby roads, never the whole network.
fn draw_follow_radar(
    ui: &mut Ui<'_>,
    minimap: &mut MinimapHud<'_>,
    radar: UiRect,
    script: MinimapTextScript,
) {
    let stats = minimap.renderer.draw_into_hud(
        &mut *ui.hud,
        minimap.data,
        minimap.pose,
        MinimapView::Follow,
        minimap.icons,
        &ui.layout,
        radar,
    );
    // A budget hit degrades detail silently; a clipping warning stamp would be
    // a worse failure than a slightly sparser radar.
    let _ = stats;
    let current = minimap
        .renderer
        .current_street()
        .and_then(|index| minimap.data.labels.get(index));
    let current_text = current.map(|label| label.text(script).to_string());
    let current_index = minimap.renderer.current_street();
    let mut accepted: Vec<UiRect> = Vec::new();
    let inset = ui.layout.px(4.0);
    let inner = UiRect {
        x: radar.x + inset,
        y: radar.y + inset,
        w: (radar.w - inset * 2.0).max(1.0),
        h: (radar.h - inset * 2.0).max(1.0),
    };
    // The player arrow sits at the panel centre in follow mode.
    let (cx, cy) = radar.center();
    accepted.push(UiRect {
        x: cx - ui.layout.px(10.0),
        y: cy - ui.layout.px(10.0),
        w: ui.layout.px(20.0),
        h: ui.layout.px(20.0),
    });
    // The district badge occupies the lower-left of the panel.
    accepted.push(UiRect {
        x: radar.x,
        y: radar.bottom() - ui.layout.px(24.0),
        w: radar.w * 0.72,
        h: ui.layout.px(24.0),
    });
    let candidates: Vec<MinimapLabelCandidate> = minimap
        .renderer
        .label_candidates()
        .iter()
        .copied()
        .filter(|candidate| Some(candidate.label) != current_index)
        .take(24)
        .collect();
    let mut drawn = 0;
    for candidate in candidates {
        if drawn >= 2 {
            break;
        }
        let Some(label) = minimap.data.labels.get(candidate.label) else {
            continue;
        };
        let text = label.text(script);
        if text.is_empty() {
            continue;
        }
        let Some(anchor) = nearest_point_in_panel(candidate.anchor, inner) else {
            continue;
        };
        let scale = 1.02;
        let text_box = label_text_box(ui, text, scale, anchor);
        if !box_inside(inner, text_box) || box_hits(&accepted, text_box) {
            continue;
        }
        ui.fill(text_box, [0.03, 0.07, 0.09, 0.78]);
        ui.text_at(
            text_box.x + ui.layout.px(3.0),
            text_box.y + ui.layout.px(1.5),
            scale,
            text,
            [0.82, 0.93, 0.98, 1.0],
        );
        accepted.push(text_box);
        drawn += 1;
    }
    if let Some(text) = current_text {
        let width = (ui.text_w(&text, 1.25) + 16.0).min(ui.layout.design.0 * 0.42);
        let chip = UiRect {
            x: (radar.right() + ui.layout.px(6.0)).round(),
            y: (radar.y + ui.layout.px(4.0)).round(),
            w: ui.layout.px(width).round(),
            h: (ui.layout.text_em(1.25) + ui.layout.px(6.0)).round(),
        };
        ui.fill(chip, [0.03, 0.08, 0.09, 0.86]);
        let accent = UiRect {
            w: ui.layout.px(2.0),
            ..chip
        };
        ui.fill(accent, NEON_TEAL);
        ui.text_in(chip, 7.0, 3.0, 1.25, &text, [0.62, 0.98, 0.86, 1.0]);
    }
}

/// Clamp a label anchor so its text box can sit inside the panel; returns
/// `None` when the anchor is so far outside that the label must be skipped.
fn nearest_point_in_panel(anchor: Vec2, inner: UiRect) -> Option<Vec2> {
    if !anchor.is_finite() {
        return None;
    }
    let margin = 24.0;
    if anchor.x < inner.x - margin
        || anchor.x > inner.right() + margin
        || anchor.y < inner.y - margin
        || anchor.y > inner.bottom() + margin
    {
        return None;
    }
    Some(Vec2::new(
        anchor.x.clamp(inner.x, inner.right()),
        anchor.y.clamp(inner.y, inner.bottom()),
    ))
}

/// Draws the distinct centered city map (`M`). It owns the whole frame: the
/// gameplay HUD is suppressed while it is open, so no panel can sit on top of
/// the paper field.
fn draw_centered_map(ui: &mut Ui<'_>, minimap: &mut MinimapHud<'_>, bounds: MinimapBounds) {
    let (w, h) = ui.layout.physical;
    ui.fill(
        UiRect {
            x: 0.0,
            y: 0.0,
            w,
            h,
        },
        [0.02, 0.03, 0.05, 0.74],
    );
    let panel = centered_map_panel(&ui.layout);
    let content = map_content_rect(panel, bounds);
    let script = crate::minimap_data::text_script();
    let paper = engine_render::MinimapStyle::paper();
    if *minimap.renderer.style() != paper {
        minimap.renderer.set_style(paper);
    }
    // Drop shadow + map field. The renderer paints the paper background and
    // border over `panel`; the bars make the letterbox explicit.
    ui.fill(
        UiRect {
            x: panel.x - ui.layout.px(3.0),
            y: panel.y - ui.layout.px(3.0),
            w: panel.w + ui.layout.px(6.0),
            h: panel.h + ui.layout.px(6.0),
        },
        [0.01, 0.01, 0.02, 0.88],
    );
    let _ = minimap.renderer.draw_into_hud(
        &mut *ui.hud,
        minimap.data,
        minimap.pose,
        MinimapView::Fixed(bounds),
        minimap.icons,
        &ui.layout,
        panel,
    );
    let bar = [0.80, 0.74, 0.62, 1.0];
    if content.x > panel.x {
        for rect in [
            UiRect {
                x: panel.x,
                y: panel.y,
                w: content.x - panel.x,
                h: panel.h,
            },
            UiRect {
                x: content.right(),
                y: panel.y,
                w: panel.right() - content.right(),
                h: panel.h,
            },
        ] {
            ui.fill(rect, bar);
        }
    }
    if content.y > panel.y {
        for rect in [
            UiRect {
                x: content.x,
                y: panel.y,
                w: content.w,
                h: content.y - panel.y,
            },
            UiRect {
                x: content.x,
                y: content.bottom(),
                w: content.w,
                h: panel.bottom() - content.bottom(),
            },
        ] {
            ui.fill(rect, bar);
        }
    }
    // Thin ink frame around the actual map field.
    for rect in [
        UiRect {
            x: content.x,
            y: content.y,
            w: content.w,
            h: ui.layout.px(1.0),
        },
        UiRect {
            x: content.x,
            y: content.bottom() - ui.layout.px(1.0),
            w: content.w,
            h: ui.layout.px(1.0),
        },
        UiRect {
            x: content.x,
            y: content.y,
            w: ui.layout.px(1.0),
            h: content.h,
        },
        UiRect {
            x: content.right() - ui.layout.px(1.0),
            y: content.y,
            w: ui.layout.px(1.0),
            h: content.h,
        },
    ] {
        ui.fill(rect, [0.24, 0.19, 0.12, 0.9]);
    }

    let ink = [0.16, 0.12, 0.08, 1.0];
    let muted_ink = [0.34, 0.28, 0.19, 1.0];

    // Always draw a crisp, high-contrast current player position marker on the
    // M map so it remains clearly visible even when the map vertex budget is dense.
    let map_proj = minimap
        .renderer
        .last_projection()
        .unwrap_or_else(|| engine_render::MinimapProjection::fit(panel, bounds));
    let (player_px, _) = map_proj.clamp_to_panel(minimap.pose.position, ui.layout.px(12.0));
    let px_x = player_px.x.clamp(
        content.x + ui.layout.px(10.0),
        content.right() - ui.layout.px(10.0),
    );
    let px_y = player_px.y.clamp(
        content.y + ui.layout.px(50.0),
        content.bottom() - ui.layout.px(10.0),
    );
    let outer = ui.layout.px(14.0);
    let inner = ui.layout.px(9.0);
    ui.fill(
        UiRect {
            x: px_x - outer * 0.5,
            y: px_y - outer * 0.5,
            w: outer,
            h: outer,
        },
        [0.10, 0.08, 0.06, 0.96],
    );
    ui.fill(
        UiRect {
            x: px_x - inner * 0.5,
            y: px_y - inner * 0.5,
            w: inner,
            h: inner,
        },
        [0.95, 0.20, 0.14, 1.0],
    );
    // Directional facing tick along player yaw.
    let fwd_x = minimap.pose.yaw.sin();
    let fwd_y = minimap.pose.yaw.cos();
    let tip_x = px_x + fwd_x * ui.layout.px(11.0);
    let tip_y = px_y + fwd_y * ui.layout.px(11.0);
    let tip_sz = ui.layout.px(5.0);
    ui.fill(
        UiRect {
            x: tip_x - tip_sz * 0.5,
            y: tip_y - tip_sz * 0.5,
            w: tip_sz,
            h: tip_sz,
        },
        [0.98, 0.85, 0.20, 1.0],
    );
    ui.text_at(
        px_x + ui.layout.px(10.0),
        px_y - ui.layout.px(7.0),
        1.15,
        "YOU",
        [0.72, 0.12, 0.06, 1.0],
    );
    let inset = ui.layout.px(14.0);
    let header = UiRect {
        x: content.x + inset,
        y: content.y + ui.layout.px(8.0),
        w: (content.w - inset * 2.0).max(1.0),
        h: ui.layout.px(24.0),
    };
    // Header band: the paper keeps the small type readable over district fills.
    ui.fill(
        UiRect {
            x: content.x,
            y: content.y,
            w: content.w,
            h: ui.layout.px(46.0),
        },
        [0.94, 0.90, 0.80, 0.92],
    );
    ui.text_at(header.x, header.y, 2.0, "CITY MAP", [0.55, 0.16, 0.06, 1.0]);
    let city = crate::city_chunks::geography_cq::map_label();
    let title_w = ui.text_w("CITY MAP", 2.0);
    let city_x = header.x + ui.layout.px(title_w) + ui.layout.px(10.0);
    ui.text_at(city_x, header.y + ui.layout.px(4.0), 1.25, city, muted_ink);
    let close = "SCROLL / +- ZOOM · DRAG PAN · C CENTER · M/ESC CLOSE";
    let close_units = ui.text_w(close, 1.35);
    let close_w = ui.layout.px(close_units);
    ui.text_at(
        content.right() - inset - close_w,
        header.y,
        1.35,
        close,
        ink,
    );
    let mut accepted: Vec<UiRect> = vec![
        UiRect {
            x: header.x - ui.layout.px(4.0),
            y: header.y - ui.layout.px(3.0),
            w: header.w,
            h: header.h,
        },
        UiRect {
            x: content.right() - inset - close_w - ui.layout.px(6.0),
            y: header.y - ui.layout.px(3.0),
            w: close_w + ui.layout.px(12.0),
            h: header.h,
        },
    ];

    // Current street: local name plus the verified Latin spelling when it exists.
    let current_name = minimap
        .renderer
        .current_street()
        .and_then(|index| minimap.data.labels.get(index))
        .map(|label| {
            let local = label.text(MinimapTextScript::Chinese).to_string();
            match label.text(MinimapTextScript::Latin) {
                latin if latin != local => format!("NOW  {local}  ·  {latin}"),
                _ => format!("NOW  {local}"),
            }
        })
        .unwrap_or_else(|| "NOW  —".to_string());
    ui.text_at(
        header.x,
        header.y + ui.layout.px(26.0),
        1.45,
        &current_name,
        [0.50, 0.14, 0.05, 1.0],
    );

    // North arrow, top-right under the close hint.
    let north_x = content.right() - inset - ui.layout.px(10.0);
    let north_y = header.y + ui.layout.px(40.0);
    let arrow = ui.layout.px(7.0);
    let weight = ui.layout.px(1.6);
    ui.hud.push_line(
        north_x,
        north_y - arrow,
        north_x - arrow * 0.75,
        north_y + arrow,
        weight,
        [0.50, 0.14, 0.05, 1.0],
    );
    ui.hud.push_line(
        north_x,
        north_y - arrow,
        north_x + arrow * 0.75,
        north_y + arrow,
        weight,
        [0.50, 0.14, 0.05, 1.0],
    );
    ui.hud.push_line(
        north_x - arrow * 0.75,
        north_y + arrow,
        north_x + arrow * 0.75,
        north_y + arrow,
        weight * 0.7,
        [0.24, 0.19, 0.12, 1.0],
    );
    ui.text_at(
        north_x - ui.layout.px(4.0),
        north_y + arrow * 1.6,
        1.1,
        "N",
        ink,
    );
    accepted.push(UiRect {
        x: north_x - arrow * 2.0,
        y: north_y - arrow,
        w: arrow * 4.0,
        h: arrow * 4.0,
    });

    // Reserve the legend and attribution before accepting road labels, so no
    // street name can be drawn under them.
    let legend_x = content.x + inset;
    let legend_y = content.bottom() - ui.layout.px(64.0);
    accepted.push(UiRect {
        x: legend_x - ui.layout.px(5.0),
        y: legend_y - ui.layout.px(4.0),
        w: ui.layout.px(118.0),
        h: ui.layout.px(60.0),
    });
    let attribution = crate::minimap_data::MAP_ATTRIBUTION;
    let dem = crate::minimap_data::MAP_DEM_ATTRIBUTION;
    let attribution_units = ui.text_w(attribution, 0.9).max(ui.text_w(dem, 0.9));
    let attribution_w = ui.layout.px(attribution_units);
    let attribution_x = content.right() - inset - attribution_w;
    let attribution_y = content.bottom() - ui.layout.px(26.0);
    accepted.push(UiRect {
        x: attribution_x - ui.layout.px(5.0),
        y: attribution_y - ui.layout.px(3.0),
        w: attribution_w + ui.layout.px(10.0),
        h: ui.layout.px(25.0),
    });

    // Labels ranked current, arterial, collector, local; each accepted box
    // blocks the next, and repeats only survive on separated spans.
    let current_index = minimap.renderer.current_street();
    let mut candidates: Vec<MinimapLabelCandidate> = minimap
        .renderer
        .label_candidates()
        .iter()
        .copied()
        .collect();
    candidates.sort_by(|a, b| {
        let a_current = Some(a.label) == current_index;
        let b_current = Some(b.label) == current_index;
        b_current
            .cmp(&a_current)
            .then_with(|| a.rank.cmp(&b.rank))
            .then_with(|| b.span_px.total_cmp(&a.span_px))
    });
    let player = MinimapProjection::fit(panel, bounds).project(minimap.pose.position);
    accepted.push(UiRect {
        x: player.x - ui.layout.px(9.0),
        y: player.y - ui.layout.px(9.0),
        w: ui.layout.px(18.0),
        h: ui.layout.px(18.0),
    });
    let label_area = UiRect {
        x: content.x + ui.layout.px(8.0),
        y: content.y + ui.layout.px(52.0),
        w: (content.w - ui.layout.px(16.0)).max(1.0),
        h: (content.h - ui.layout.px(96.0)).max(1.0),
    };
    // District names reserve their slots before street labels compete.
    let projection = MinimapProjection::fit(panel, bounds);
    let mut district_slots: Vec<(String, UiRect)> = Vec::new();
    for district in &minimap.data.districts {
        if district.polygon.len() < 3 {
            continue;
        }
        let center = district
            .polygon
            .iter()
            .fold(Vec2::ZERO, |sum, point| sum + *point)
            / district.polygon.len() as f32;
        let text = district_text(&district.name, script);
        if text.is_empty() {
            continue;
        }
        let text_box = label_text_box(ui, &text, 1.15, projection.project(center));
        if !box_inside(label_area, text_box) || box_hits(&accepted, text_box) {
            continue;
        }
        accepted.push(text_box);
        district_slots.push((text, text_box));
    }
    let mut drawn = 0;
    let mut seen_text: Vec<(String, Vec2)> = Vec::new();
    for candidate in candidates {
        if drawn >= 26 {
            break;
        }
        let Some(label) = minimap.data.labels.get(candidate.label) else {
            continue;
        };
        let text = label.text(script);
        if text.is_empty() {
            continue;
        }
        let Some(anchor) = nearest_point_in_panel(candidate.anchor, label_area) else {
            continue;
        };
        if seen_text.iter().any(|(seen, at)| {
            seen == text
                && (at.x - anchor.x).abs() < ui.layout.px(48.0)
                && (at.y - anchor.y).abs() < ui.layout.px(18.0)
        }) {
            continue;
        }
        let is_current = Some(candidate.label) == current_index;
        let scale = if is_current {
            1.55
        } else if label.priority == MinimapLabelPriority::Arterial {
            1.35
        } else {
            1.2
        };
        let text_box = label_text_box(ui, text, scale, anchor);
        if !box_inside(label_area, text_box) || box_hits(&accepted, text_box) {
            continue;
        }
        if is_current {
            ui.fill(text_box, [0.98, 0.90, 0.72, 0.94]);
            ui.text_at(
                text_box.x + ui.layout.px(3.5),
                text_box.y + ui.layout.px(1.5),
                scale,
                text,
                [0.55, 0.14, 0.05, 1.0],
            );
        } else {
            ui.fill(text_box, [0.93, 0.88, 0.76, 0.72]);
            ui.text_at(
                text_box.x + ui.layout.px(3.5),
                text_box.y + ui.layout.px(1.5),
                scale,
                text,
                ink,
            );
        }
        accepted.push(text_box);
        seen_text.push((text.to_string(), anchor));
        drawn += 1;
    }

    // District names sit in the merged zoning rectangles; their slots were
    // reserved before the street labels competed.
    for (text, text_box) in &district_slots {
        ui.text_at(
            text_box.x + ui.layout.px(3.5),
            text_box.y + ui.layout.px(1.5),
            1.15,
            text,
            [0.46, 0.38, 0.25, 0.95],
        );
    }

    // Legend, bottom-left.
    let legend_rows: [(&str, [f32; 4], f32); 6] = [
        ("MOTORWAY", [0.13, 0.11, 0.09, 1.0], 3.0),
        ("ARTERIAL", [0.20, 0.16, 0.11, 1.0], 2.5),
        ("COLLECTOR", [0.28, 0.23, 0.16, 1.0], 2.0),
        ("LOCAL", [0.40, 0.34, 0.23, 1.0], 1.6),
        ("WALKWAY", [0.46, 0.37, 0.24, 1.0], 1.2),
        ("RIVER", [0.55, 0.66, 0.69, 1.0], 4.0),
    ];
    // Paper backing keeps the small type readable over the darkest road inks.
    ui.fill(
        UiRect {
            x: legend_x - ui.layout.px(5.0),
            y: legend_y - ui.layout.px(4.0),
            w: ui.layout.px(118.0),
            h: ui.layout.px(60.0),
        },
        [0.94, 0.90, 0.80, 0.90],
    );
    for (row, (name, color, weight)) in legend_rows.iter().enumerate() {
        let y = legend_y + ui.layout.px(row as f32 * 9.0);
        ui.fill(
            UiRect {
                x: legend_x,
                y: y + ui.layout.px(4.0),
                w: ui.layout.px(18.0),
                h: ui.layout.px(*weight),
            },
            *color,
        );
        ui.text_at(
            legend_x + ui.layout.px(24.0),
            y,
            0.95,
            name,
            [0.30, 0.25, 0.17, 1.0],
        );
    }
    accepted.push(UiRect {
        x: legend_x - ui.layout.px(4.0),
        y: legend_y - ui.layout.px(4.0),
        w: ui.layout.px(150.0),
        h: ui.layout.px(60.0),
    });

    // Attribution, bottom-right.
    ui.fill(
        UiRect {
            x: attribution_x - ui.layout.px(5.0),
            y: attribution_y - ui.layout.px(3.0),
            w: attribution_w + ui.layout.px(10.0),
            h: ui.layout.px(25.0),
        },
        [0.94, 0.90, 0.80, 0.90],
    );
    ui.text_at(
        attribution_x,
        attribution_y,
        0.9,
        attribution,
        [0.34, 0.28, 0.19, 1.0],
    );
    ui.text_at(
        attribution_x,
        attribution_y + ui.layout.px(10.0),
        0.9,
        dem,
        [0.42, 0.35, 0.25, 1.0],
    );
    accepted.push(UiRect {
        x: attribution_x - ui.layout.px(4.0),
        y: attribution_y - ui.layout.px(3.0),
        w: attribution_w + ui.layout.px(8.0),
        h: ui.layout.px(26.0),
    });
    let _ = accepted;
}

/// Drivable-vehicle readout and the `[F] DRIVE` prompt.
pub struct VehicleHud<'a> {
    pub driving: bool,
    pub name: &'a str,
    pub speed_kmh: f32,
    pub hp: f32,
    pub max_hp: f32,
    /// Prompt shown next to the nearest drivable vehicle while on foot.
    pub prompt: Option<&'a str>,
}

/// Optional v0.2.3 HUD layers. Every field is `None` on the v0.2.2 paths, so
/// modes without city traffic or a minimap render exactly as before.
#[derive(Default)]
pub struct HudExtras<'a> {
    pub minimap: Option<MinimapHud<'a>>,
    pub vehicle: Option<VehicleHud<'a>>,
    pub appearance: Option<&'a CharacterAppearance>,
    /// `[assets] FALLBACK`: the player body is the fallback mannequin because
    /// the selected rig failed to load. Never an invisible player, but visible.
    pub assets_fallback: bool,
    /// v0.2.14: the gunship drone owns the frame. The normal crosshair, hitmarker
    /// and weapon panel are suppressed; `gunship::draw_hud` draws their gunship
    /// replacements after this pass.
    pub gunship: bool,
}

/// Open-city HUD inputs: rule state plus the journal selection and the
/// interaction prompt the host resolved from the anchor catalogue.
pub struct GtaHudState<'a> {
    pub state: &'a GtaState,
    pub journal_open: bool,
    pub journal_index: usize,
    /// e.g. `"[E] TALK TO AUNTIE MEI"` when the player stands at a fixer.
    pub prompt: Option<String>,
    /// 0..1 hold-to-crack / bribe progress for the prompt bar.
    pub hold_progress: Option<f32>,
    /// Active contract's current map destination.
    pub mission_target: Option<Vec3>,
    pub pulse_time: f32,
    pub radio_track: Option<&'a str>,
    pub radio_paused: bool,
    /// Nearby Phase 3b props: world position, label, disabled.
    pub prop_markers: &'a [(Vec3, String, bool)],
    /// Nearby Phase 4a gang cohorts: world position, label, aggro.
    pub gang_markers: &'a [(Vec3, String, bool)],
    pub view_proj: Mat4,
    pub player_pos: Vec3,
}

/// Which mode owns the HUD. Drives the panel visibility matrix so the
/// Tarkov-style raid stack does not leak into the open city or arcade modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudMode {
    Gta,
    Raid,
    Hunt,
    GunRace,
    CoopSiege,
    BombDefusal,
    /// Splash / lobby / pause / death summary: no gameplay panels.
    Menu,
}

impl HudMode {
    pub fn detect(mode: &ModeHudState<'_>, raid: Option<&RaidState>) -> Self {
        if raid.is_some() {
            Self::Raid
        } else if mode.gta.is_some() {
            Self::Gta
        } else if mode.hunt.is_some() {
            Self::Hunt
        } else if mode.gunrace.is_some() {
            Self::GunRace
        } else if mode.siege.is_some() {
            Self::CoopSiege
        } else {
            Self::BombDefusal
        }
    }
}

/// Per-panel visibility matrix for one HUD mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HudVisibility {
    pub crosshair: bool,
    pub hitmarker: bool,
    pub damage_arcs: bool,
    pub top_bar: bool,
    pub target_bars: bool,
    pub gta_panels: bool,
    pub c4: bool,
    pub radar: bool,
    pub raid_panels: bool,
    pub raid_extraction: bool,
    pub telemetry: bool,
    pub health_compact: bool,
    pub body_parts: bool,
    pub medical: bool,
    pub weapon: bool,
    pub buy_menu: bool,
    pub lobby_badge: bool,
    pub killfeed: bool,
}

impl HudVisibility {
    /// No gameplay panels (splash, lobby, pause, death/completion summary).
    pub const fn none() -> Self {
        Self {
            crosshair: false,
            hitmarker: false,
            damage_arcs: false,
            top_bar: false,
            target_bars: false,
            gta_panels: false,
            c4: false,
            radar: false,
            raid_panels: false,
            raid_extraction: false,
            telemetry: false,
            health_compact: false,
            body_parts: false,
            medical: false,
            weapon: false,
            buy_menu: false,
            lobby_badge: false,
            killfeed: false,
        }
    }

    pub const fn for_mode(mode: HudMode) -> Self {
        let base = Self {
            crosshair: true,
            hitmarker: true,
            damage_arcs: true,
            top_bar: true,
            target_bars: false,
            gta_panels: false,
            c4: false,
            radar: true,
            raid_panels: false,
            raid_extraction: false,
            telemetry: true,
            health_compact: true,
            body_parts: false,
            medical: false,
            weapon: true,
            buy_menu: false,
            lobby_badge: true,
            killfeed: true,
        };
        match mode {
            HudMode::Menu => Self::none(),
            HudMode::Gta => Self {
                gta_panels: true,
                buy_menu: false,
                lobby_badge: false,
                ..base
            },
            HudMode::Raid => Self {
                raid_panels: true,
                raid_extraction: true,
                body_parts: true,
                medical: true,
                ..base
            },
            HudMode::Hunt => Self {
                target_bars: true,
                buy_menu: true,
                lobby_badge: false,
                ..base
            },
            HudMode::GunRace => Self {
                lobby_badge: false,
                ..base
            },
            HudMode::CoopSiege => Self {
                target_bars: true,
                lobby_badge: false,
                ..base
            },
            HudMode::BombDefusal => Self {
                c4: true,
                body_parts: true,
                medical: true,
                buy_menu: true,
                ..base
            },
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_hud(
    hud: &mut Hud2d,
    layout: &UiLayout,
    player: &LocalPlayer,
    bots: &[Bot],
    match_state: &MatchState,
    explosives: &ExplosivesSystem,
    time_of_day: f32,
    snow_intensity: f32,
    fxaa_on: bool,
    // 90s arcade pixel path active (`--retro` / F7).
    retro: bool,
    cursor_locked: bool,
    mode: &ModeHudState<'_>,
    lobby: &LobbyHudState<'_>,
    raid: Option<&RaidState>,
    stash_credits: i32,
    acoustic_label: &str,
    mut extras: HudExtras<'_>,
) {
    hud.clear();
    let mut ui = Ui::new(hud, layout);
    let (w, h) = ui.layout.physical;
    let cx = w * 0.5;
    let cy = h * 0.5;

    // The lobby is a modal overlay: skip the busy in-game HUD so its many text
    // quads do not exhaust the fixed HUD vertex buffer before the 6th card.
    if lobby.open {
        ui.hud.push_rect(0.0, 0.0, w, h, [0.02, 0.03, 0.05, 0.45]);
        push_lobby_overlay(&mut ui, lobby);
        return;
    }

    // Mode visibility matrix: each mode only draws the panels it owns. Death,
    // mission-complete and mission-failed frames collapse to the summary only.
    let summary_only = match_state.phase == RoundPhase::RoundEnd || player.hp <= 0.0;
    let hud_mode = if summary_only {
        HudMode::Menu
    } else {
        HudMode::detect(mode, raid)
    };
    let vis = HudVisibility::for_mode(hud_mode);
    // The centered city map is a modal layer: when it is open it owns the whole
    // frame, so no gameplay panel or crosshair can bleed through.
    let map_open = extras
        .minimap
        .as_ref()
        .is_some_and(|minimap| matches!(minimap.view, MinimapView::Fixed(_)));
    // The shared panel table drives both the draw path and the layout tests, so
    // the radar rect below is exactly the one the tests measure.
    let panels = layout_panels(layout, hud_mode);
    let panel_of = |panel: HudPanel| -> Option<UiRect> {
        panels
            .iter()
            .find(|entry| entry.panel == panel)
            .map(|entry| entry.rect)
    };
    if summary_only {
        if !match_state.status_banner.is_empty() {
            let banner = ui.layout.rect(UiAnchor::Center, 0.0, -40.0, 420.0, 42.0);
            ui.fill(banner, [0.05, 0.07, 0.10, 0.82]);
            ui.text_in(
                banner,
                15.0,
                10.0,
                2.2,
                &match_state.status_banner,
                [1.0, 0.9, 0.3, 1.0],
            );
        }
        return;
    }

    if map_open {
        if let Some(minimap) = extras.minimap.as_mut() {
            let bounds = match minimap.view {
                MinimapView::Fixed(bounds) => bounds,
                MinimapView::Follow => crate::minimap_data::city_bounds(),
            };
            draw_centered_map(&mut ui, minimap, bounds);
        }
        return;
    }

    // 1. Dynamic CS Crosshair (or AWP Scope overlay)
    if vis.crosshair && !extras.gunship {
        if player.scoped {
            ui.hud.push_rect(
                0.0,
                cy - ui.layout.px(1.0),
                w,
                ui.layout.px(2.0),
                [0.05, 0.05, 0.05, 0.9],
            );
            ui.hud.push_rect(
                cx - ui.layout.px(1.0),
                0.0,
                ui.layout.px(2.0),
                h,
                [0.05, 0.05, 0.05, 0.9],
            );
            ui.hud.push_rect(
                cx - ui.layout.px(3.0),
                cy - ui.layout.px(3.0),
                ui.layout.px(6.0),
                ui.layout.px(6.0),
                [1.0, 0.15, 0.15, 0.95],
            );
        } else {
            let speed = Vec3::new(player.controller.vel.x, 0.0, player.controller.vel.z).length();
            let spread = ui
                .layout
                .px(5.0 + speed * 2.2 + player.recoil_pitch * 260.0);
            let len = ui.layout.px(8.0);
            let thick = ui.layout.px(2.0);
            let col = [0.2, 1.0, 0.35, 0.92];
            ui.hud
                .push_rect(cx - spread - len, cy - thick * 0.5, len, thick, col);
            ui.hud
                .push_rect(cx + spread, cy - thick * 0.5, len, thick, col);
            ui.hud
                .push_rect(cx - thick * 0.5, cy - spread - len, thick, len, col);
            ui.hud
                .push_rect(cx - thick * 0.5, cy + spread, thick, len, col);
        }
    }

    // 2. Hitmarker Feedback (White body, Crimson/Gold double-tick headshot, Kill flash)
    if vis.hitmarker && !extras.gunship {
        if let Some(hm) = player.hitmarker {
            let alpha = (hm.timer / 0.24).clamp(0.0, 1.0);
            let col = if hm.killed || hm.headshot {
                [1.0, 0.18, 0.15, alpha]
            } else if hm.armored {
                [0.65, 0.85, 1.0, alpha]
            } else {
                [1.0, 1.0, 1.0, alpha]
            };
            let d0 = ui.layout.px(6.0);
            let d1 = ui.layout.px(if hm.headshot { 16.0 } else { 13.0 });
            let thick = ui.layout.px(if hm.killed { 3.2 } else { 2.2 });
            ui.hud
                .push_line(cx - d0, cy - d0, cx - d1, cy - d1, thick, col);
            ui.hud
                .push_line(cx + d0, cy - d0, cx + d1, cy - d1, thick, col);
            ui.hud
                .push_line(cx - d0, cy + d0, cx - d1, cy + d1, thick, col);
            ui.hud
                .push_line(cx + d0, cy + d0, cx + d1, cy + d1, thick, col);
            if hm.headshot {
                let label = if hm.killed { "HEADSHOT!" } else { "DINK!" };
                let tw = ui.text_w(label, 2.0);
                ui.text_at(
                    cx - tw * 0.5 * ui.layout.unit,
                    cy + ui.layout.px(26.0),
                    2.0,
                    label,
                    col,
                );
            } else if hm.killed {
                let tw = ui.text_w("KILL", 2.0);
                ui.text_at(
                    cx - tw * 0.5 * ui.layout.unit,
                    cy + ui.layout.px(26.0),
                    2.0,
                    "KILL",
                    col,
                );
            }
        }
    }

    // 3. Directional Incoming Damage Arcs
    if vis.damage_arcs {
        let fwd = player.forward();
        let right = player.right();
        let radius = ui.layout.px(82.0);
        let size = ui.layout.px(20.0);
        for dmg in &player.damage_arcs {
            let to_src = (dmg.source_pos - player.controller.pos).normalize_or_zero();
            let angle = to_src.dot(right).atan2(to_src.dot(fwd));
            let px = cx + angle.sin() * radius;
            let py = cy - angle.cos() * radius;
            let a = (dmg.timer / 1.4).clamp(0.0, 1.0);
            ui.hud.push_rect(
                px - size * 0.5,
                py - size * 0.5,
                size,
                size,
                [1.0, 0.1, 0.1, a * 0.85],
            );
        }
    }

    // 4. Top Match Bar (mode-specific clock vs Deathmatch vs CT/T rounds)
    let secs = match_state.timer.max(0.0) as u32;
    if vis.top_bar {
        let bar = panel_rect(layout, hud_mode, HudPanel::TopBar);
        if let Some(raid) = raid {
            let secs = raid.time_left.max(0.0) as u32;
            ui.fill(bar, [0.05, 0.07, 0.10, 0.80]);
            ui.text_in(
                bar,
                14.0,
                8.0,
                2.2,
                &format!("RAID {:02}:{:02}", secs / 60, secs % 60),
                [1.0, 0.82, 0.30, 1.0],
            );
            ui.text_right_in(
                bar,
                14.0,
                8.0,
                1.9,
                &format!("LOOT ${}", raid.carried_value()),
                [0.45, 1.0, 0.70, 1.0],
            );
        } else if let Some(hunt) = mode.hunt {
            let secs = hunt.time_left.max(0.0) as u32;
            ui.fill(bar, [0.05, 0.07, 0.10, 0.78]);
            ui.text_in(
                bar,
                14.0,
                8.0,
                2.3,
                &format!("HUNT {:02}:{:02}", secs / 60, secs % 60),
                [1.0, 0.82, 0.30, 1.0],
            );
            ui.text_right_in(
                bar,
                14.0,
                8.0,
                2.1,
                &format!("TARGET {}/{}", hunt.stage_number(), HUNT_TARGET_COUNT),
                [1.0, 1.0, 1.0, 1.0],
            );
        } else if let Some(race) = mode.gunrace {
            let secs = race.time_left.max(0.0) as u32;
            ui.fill(bar, [0.05, 0.07, 0.10, 0.78]);
            ui.text_in(
                bar,
                14.0,
                8.0,
                2.2,
                &format!("GUNRACE {:02}:{:02}", secs / 60, secs % 60),
                [0.55, 0.90, 1.0, 1.0],
            );
            let leader = race
                .leader()
                .map(|id| format!("LEAD P{id}"))
                .unwrap_or_else(|| String::from("NO PLAYERS"));
            ui.text_right_in(bar, 14.0, 8.0, 2.0, &leader, [1.0, 1.0, 1.0, 1.0]);
        } else if let Some(siege) = mode.siege {
            ui.fill(bar, [0.05, 0.07, 0.10, 0.78]);
            ui.text_in(
                bar,
                14.0,
                8.0,
                2.2,
                &format!("SIEGE W{}/{}", siege.wave, SIEGE_WAVES),
                [1.0, 0.65, 0.35, 1.0],
            );
            let status = if siege.phase == SiegePhase::Preparing {
                format!("BUY/REPAIR {:.0}s", siege.phase_timer)
            } else {
                format!("{} BOTS LEFT", siege.bots_remaining)
            };
            ui.text_right_in(bar, 14.0, 8.0, 1.9, &status, [1.0, 1.0, 1.0, 1.0]);
        } else if let Some(gta) = &mode.gta {
            let snap = gta.state.snapshot();
            ui.fill(bar, [0.05, 0.07, 0.10, 0.80]);
            ui.text_in(
                bar,
                12.0,
                8.0,
                1.8,
                &format!("{}  ${}", snap.phase.label(), snap.cash),
                [1.0, 0.82, 0.30, 1.0],
            );
            let stars: String = (0..GTA_MAX_HEAT_STARS)
                .map(|i| if i < snap.stars { '*' } else { '-' })
                .collect();
            let stars_w = ui.text_w(&stars, 2.1);
            ui.text_in(
                bar,
                top_bar_width(HudMode::Gta) * 0.5 - stars_w * 0.5,
                7.0,
                2.1,
                &stars,
                if snap.stars > 0 {
                    [1.0, 0.35, 0.28, 1.0]
                } else {
                    [0.55, 0.62, 0.72, 1.0]
                },
            );
            ui.text_in(
                bar,
                12.0,
                24.0,
                1.3,
                &format!(
                    "REP {}  STASH ${}  {}",
                    snap.reputation,
                    snap.stash_credits,
                    snap.tier.label()
                ),
                [0.55, 0.95, 0.72, 1.0],
            );
            let event_txt = format!("NEXT EVENT {:.0}s", snap.next_event_in);
            ui.text_right_in(bar, 12.0, 24.0, 1.3, &event_txt, [0.75, 0.88, 1.0, 1.0]);
        } else if lobby.connected {
            let mode_label = lobby.mode.map(|m| m.label.as_str()).unwrap_or("DEATHMATCH");
            ui.fill(bar, [0.05, 0.07, 0.10, 0.78]);
            ui.text_in(bar, 14.0, 10.0, 1.8, mode_label, [0.45, 0.95, 0.72, 1.0]);
            let clock = format!("{:02}:{:02}", secs / 60, secs % 60);
            let clock_w = ui.text_w(&clock, 2.2);
            ui.text_in(
                bar,
                top_bar_width(HudMode::BombDefusal) * 0.5 - clock_w * 0.5,
                8.0,
                2.2,
                &clock,
                [1.0, 1.0, 1.0, 1.0],
            );
            ui.text_right_in(
                bar,
                14.0,
                9.0,
                1.8,
                &format!("K:{} D:{}", player.kills, player.deaths),
                [1.0, 1.0, 1.0, 1.0],
            );
        } else {
            ui.fill(bar, [0.05, 0.07, 0.10, 0.72]);
            ui.text_in(
                bar,
                14.0,
                8.0,
                2.5,
                &format!("CT {}", match_state.ct_score),
                [0.4, 0.75, 1.0, 1.0],
            );
            let clock = format!("{:02}:{:02}", secs / 60, secs % 60);
            let clock_w = ui.text_w(&clock, 2.5);
            ui.text_in(
                bar,
                top_bar_width(HudMode::BombDefusal) * 0.5 - clock_w * 0.5,
                8.0,
                2.5,
                &clock,
                [1.0, 1.0, 1.0, 1.0],
            );
            ui.text_right_in(
                bar,
                14.0,
                8.0,
                2.5,
                &format!("T {}", match_state.t_score),
                [1.0, 0.45, 0.3, 1.0],
            );
        }
    }

    // Mode state relay panel (GUNRACE progress / COOP_SIEGE core + waves)
    if lobby.connected {
        if let Some(mode) = lobby.mode.and_then(|m| m.game_mode()) {
            if mode != GameMode::FreeForAll {
                let (line, col) = match (mode, lobby.mode_state) {
                    (GameMode::GunRace, Some(snapshot)) => match snapshot.data.gunrace() {
                        Some(gunrace) => match gunrace.players.get(&lobby.my_id) {
                            Some(me) => (
                                format!(
                                    "TIER {}  KILLS {}{}",
                                    me.tier,
                                    me.kills,
                                    if me.finished { "  FINISHED" } else { "" }
                                ),
                                [1.0, 0.85, 0.35, 1.0],
                            ),
                            None => (
                                "GUN RACE  AWAITING TIER PROGRESS".to_string(),
                                [0.75, 0.92, 1.0, 1.0],
                            ),
                        },
                        None => ("GUN RACE".to_string(), [0.75, 0.92, 1.0, 1.0]),
                    },
                    (GameMode::CoopSiege, Some(snapshot)) => match snapshot.data.coop_siege() {
                        Some(siege) => (
                            format!(
                                "CORE {:.0}/{:.0}  WAVE {}/{}  DOWN {}",
                                siege.core_hp.max(0.0),
                                siege.core_hp_max,
                                siege.wave,
                                siege.wave_total,
                                siege.downed.len()
                            ),
                            [1.0, 0.55, 0.45, 1.0],
                        ),
                        None => ("COOP SIEGE".to_string(), [0.75, 0.92, 1.0, 1.0]),
                    },
                    _ => ("MODE STATE SYNCING...".to_string(), [0.72, 0.78, 0.88, 1.0]),
                };
                let relay = ui.layout.rect(UiAnchor::TopCenter, 0.0, 38.0, 336.0, 24.0);
                ui.fill(relay, [0.05, 0.07, 0.11, 0.80]);
                ui.text_in(relay, 10.0, 6.0, 1.7, &line, col);
            }
        }
    }

    if vis.c4 {
        if let Some(c4) = &explosives.planted_c4 {
            let panel = ui.layout.rect(UiAnchor::TopCenter, 0.0, 70.0, 176.0, 26.0);
            ui.fill(panel, [0.55, 0.08, 0.08, 0.85]);
            ui.text_in(
                panel,
                16.0,
                6.0,
                2.2,
                &format!("C4 ARMED {:.1}", c4.timer),
                [1.0, 0.9, 0.2, 1.0],
            );
        }
    }

    // HUNT target health / intermission bar, or COOP SIEGE shared core bar.
    if vis.target_bars {
        let bar = panel_rect(layout, hud_mode, HudPanel::TargetBar);
        if let Some(hunt) = mode.hunt {
            if let Some(kind) = hunt.current_target() {
                let frac = (hunt.target_hp / hunt.target_max_hp.max(1.0)).clamp(0.0, 1.0);
                ui.fill(bar, [0.07, 0.05, 0.05, 0.80]);
                ui.text_in(
                    bar,
                    10.0,
                    5.0,
                    1.7,
                    &format!(
                        "{}  {:.0}/{:.0}",
                        kind.display_name(),
                        hunt.target_hp,
                        hunt.target_max_hp
                    ),
                    [1.0, 0.72, 0.42, 1.0],
                );
                let track = UiRect {
                    x: bar.x + ui.layout.px(10.0),
                    y: bar.y + ui.layout.px(24.0),
                    w: bar.w - ui.layout.px(20.0),
                    h: ui.layout.px(5.0),
                };
                ui.fill(track, [0.16, 0.10, 0.10, 0.95]);
                ui.fill(
                    UiRect {
                        w: (track.w * frac).round(),
                        ..track
                    },
                    [0.95, 0.24, 0.18, 1.0],
                );
            } else if hunt.phase == HuntPhase::TargetDown {
                let panel = ui.layout.rect(UiAnchor::TopCenter, 0.0, 40.0, 300.0, 28.0);
                ui.fill(panel, [0.07, 0.08, 0.10, 0.82]);
                ui.text_in(
                    panel,
                    12.0,
                    6.0,
                    1.8,
                    &format!("NEXT TARGET IN {:.1}s", hunt.stage_break),
                    [1.0, 0.88, 0.40, 1.0],
                );
            }
        } else if let Some(siege) = mode.siege {
            let frac = (siege.core_hp / SIEGE_CORE_MAX_HP).clamp(0.0, 1.0);
            ui.fill(bar, [0.05, 0.07, 0.10, 0.80]);
            ui.text_in(
                bar,
                10.0,
                5.0,
                1.7,
                &format!(
                    "CORE {:.0}/{:.0}  DOWNED {}",
                    siege.core_hp,
                    SIEGE_CORE_MAX_HP,
                    siege.downed_count()
                ),
                [0.55, 0.90, 1.0, 1.0],
            );
            let track = UiRect {
                x: bar.x + ui.layout.px(10.0),
                y: bar.y + ui.layout.px(24.0),
                w: bar.w - ui.layout.px(20.0),
                h: ui.layout.px(5.0),
            };
            ui.fill(track, [0.10, 0.12, 0.16, 0.95]);
            ui.fill(
                UiRect {
                    w: (track.w * frac).round(),
                    ..track
                },
                [0.25, 0.75, 1.0, 1.0],
            );
        }
    }

    // v0.2.2 open city: active contract, objective progress and event markers.
    if vis.gta_panels {
        if let Some(gta) = &mode.gta {
            let panel = panel_rect(layout, HudMode::Gta, HudPanel::Objective);
            ui.fill(panel, [0.05, 0.06, 0.09, 0.82]);
            let mission = gta.state.active_mission();
            match mission {
                Some(mission) => {
                    ui.text_in(
                        panel,
                        10.0,
                        7.0,
                        1.5,
                        &format!(
                            "{}  -  {}",
                            mission.fixer.display_name(),
                            mission.id.title()
                        ),
                        NEON_AMBER,
                    );
                    ui.text_in(
                        panel,
                        10.0,
                        27.0,
                        1.35,
                        &format!(
                            "OBJ {}/{}  {}",
                            mission.objective + 1,
                            mission.objective_count(),
                            mission.objective_label()
                        ),
                        [1.0, 0.9, 0.65, 1.0],
                    );
                    let track = UiRect {
                        x: panel.x + ui.layout.px(10.0),
                        y: panel.y + ui.layout.px(48.0),
                        w: panel.w - ui.layout.px(20.0),
                        h: ui.layout.px(7.0),
                    };
                    ui.fill(track, [0.12, 0.12, 0.15, 1.0]);
                    ui.fill(
                        UiRect {
                            w: (track.w * mission.progress.clamp(0.0, 1.0)).round(),
                            ..track
                        },
                        NEON_TEAL,
                    );
                    ui.text_in(
                        panel,
                        10.0,
                        63.0,
                        1.25,
                        &format!(
                            "PAYOUT ${}  REP {}  STASH ${}   [E] OBJECTIVE  [X] ABANDON",
                            mission.payout.cash, mission.payout.reputation, mission.payout.stash
                        ),
                        [0.55, 0.95, 0.72, 1.0],
                    );
                }
                None => {
                    ui.text_in(panel, 10.0, 7.0, 1.5, "FREE ROAM", NEON_AMBER);
                    ui.text_in(
                        panel,
                        10.0,
                        27.0,
                        1.35,
                        "NO ACTIVE CONTRACT - FIND A FIXER OR OPEN THE JOURNAL",
                        [0.80, 0.86, 0.95, 1.0],
                    );
                    ui.text_in(
                        panel,
                        10.0,
                        47.0,
                        1.25,
                        "FIXERS: AUNTIE MEI / KIERAN VANCE / ZERO-NINE / BIG FAI",
                        [0.55, 0.95, 0.72, 1.0],
                    );
                }
            }
            ui.text_in(
                panel,
                10.0,
                81.0,
                1.2,
                &format!(
                    "WANTED {}  HEAT {:.0}%  COHORTS {}  [J] JOURNAL",
                    gta.state.wanted.tier().label(),
                    gta.state.wanted.heat,
                    gta.state.snapshot().cohorts_active
                ),
                [0.78, 0.84, 0.94, 1.0],
            );

            // Street-event markers projected from the anchor catalogue.
            for event in gta.state.active_events() {
                let areas = crate::map_hk_cyberpunk::v022_gta_anchors::event_areas();
                let Some(area) = (!areas.is_empty()).then(|| &areas[event.anchor % areas.len()])
                else {
                    continue;
                };
                let world = area.anchor.pos + Vec3::Y * 2.4;
                let clip = gta.view_proj * Vec4::from((world, 1.0));
                if clip.w <= 0.2 {
                    continue;
                }
                let ndc = clip.truncate() / clip.w;
                if ndc.x.abs() > 0.96 || ndc.y.abs() > 0.96 || ndc.z <= 0.0 || ndc.z >= 1.0 {
                    continue;
                }
                let sx = (ndc.x * 0.5 + 0.5) * w;
                let sy = (0.5 - ndc.y * 0.5) * h;
                let dist = gta.player_pos.distance(area.anchor.pos);
                let guards = gta.state.event_guards_alive(event.anchor);
                let label = if guards > 0 {
                    format!("{}  GUARDS {}  {:.0}m", event.kind.label(), guards, dist)
                } else {
                    format!("{}  LOOT READY  {:.0}m", event.kind.label(), dist)
                };
                let col = if event.kind == crate::modes::StreetEventKind::TurfWar {
                    [1.0, 0.45, 0.30, 0.95]
                } else {
                    [1.0, 0.85, 0.30, 0.95]
                };
                ui.marker(sx, sy, &label, 1.3, [0.04, 0.06, 0.10, 0.72], col);
            }

            // Fixer nameplates at the four catalogue anchors (v0.2.2 GLB NPCs).
            for (index, fixer) in crate::map_hk_cyberpunk::v022_gta_anchors::fixers()
                .iter()
                .enumerate()
            {
                let clip = gta.view_proj * Vec4::from((fixer.anchor.pos + Vec3::Y * 2.02, 1.0));
                if clip.w <= 0.2 {
                    continue;
                }
                let ndc = clip.truncate() / clip.w;
                if ndc.x.abs() > 0.96 || ndc.y.abs() > 0.96 || ndc.z <= 0.0 || ndc.z >= 1.0 {
                    continue;
                }
                let id =
                    crate::modes::FixerId::ALL[index.min(crate::modes::FixerId::ALL.len() - 1)];
                let active = gta
                    .state
                    .active_mission()
                    .is_some_and(|mission| mission.fixer == id);
                let label = format!("[E] {}", id.display_name());
                let sx = (ndc.x * 0.5 + 0.5) * w;
                let sy = (0.5 - ndc.y * 0.5) * h;
                let col = if active { NEON_AMBER } else { NEON_TEAL };
                ui.marker(sx, sy, &label, 1.3, [0.04, 0.06, 0.09, 0.78], col);
            }

            // Phase 3b prop markers: register/safe/CCTV/box/breaker/bribe state.
            for (world, label, disabled) in gta.prop_markers {
                let clip = gta.view_proj * Vec4::from((*world, 1.0));
                if clip.w <= 0.2 {
                    continue;
                }
                let ndc = clip.truncate() / clip.w;
                if ndc.x.abs() > 0.96 || ndc.y.abs() > 0.96 || ndc.z <= 0.0 || ndc.z >= 1.0 {
                    continue;
                }
                let sx = (ndc.x * 0.5 + 0.5) * w;
                let sy = (0.5 - ndc.y * 0.5) * h;
                let col = if *disabled {
                    [0.42, 0.95, 0.68, 0.95]
                } else {
                    [1.0, 0.78, 0.35, 0.95]
                };
                ui.marker(sx, sy, label, 1.2, [0.04, 0.06, 0.09, 0.72], col);
            }

            // Silver Fox boss bar: a 900 HP / 350 armour Black-Lotus master.
            if let Some(boss) = bots
                .iter()
                .find(|bot| bot.alive && bot.profile.is_silver_fox())
            {
                let frac = (boss.hp / boss.max_hp.max(1.0)).clamp(0.0, 1.0);
                let bar = ui.layout.rect(UiAnchor::TopCenter, 0.0, 52.0, 440.0, 38.0);
                ui.fill(bar, [0.07, 0.05, 0.08, 0.88]);
                ui.text_in(bar, 12.0, 5.0, 2.05, "SILVER FOX", [0.92, 0.95, 1.0, 1.0]);
                ui.text_right_in(
                    bar,
                    12.0,
                    6.0,
                    1.5,
                    &format!(
                        "ARMOR {:.0}   HP {:.0}/{:.0}",
                        boss.armor.max(0.0),
                        boss.hp.max(0.0),
                        boss.max_hp
                    ),
                    [1.0, 0.72, 0.42, 1.0],
                );
                let track = UiRect {
                    x: bar.x + ui.layout.px(12.0),
                    y: bar.y + ui.layout.px(25.0),
                    w: bar.w - ui.layout.px(24.0),
                    h: ui.layout.px(7.0),
                };
                ui.fill(track, [0.18, 0.10, 0.12, 0.95]);
                ui.fill(
                    UiRect {
                        w: (track.w * frac).round(),
                        ..track
                    },
                    [0.92, 0.20, 0.24, 1.0],
                );
            }

            // Silver Fox world nameplate (the boss bar above is screen-space).
            for bot in bots {
                if !bot.alive || !bot.profile.is_silver_fox() {
                    continue;
                }
                let world = bot.pos + Vec3::Y * (bot.height_m + 0.35);
                let clip = gta.view_proj * Vec4::from((world, 1.0));
                if clip.w <= 0.2 {
                    continue;
                }
                let ndc = clip.truncate() / clip.w;
                if ndc.x.abs() > 0.96 || ndc.y.abs() > 0.96 || ndc.z <= 0.0 || ndc.z >= 1.0 {
                    continue;
                }
                let sx = (ndc.x * 0.5 + 0.5) * w;
                let sy = (0.5 - ndc.y * 0.5) * h;
                let label = format!("SILVER FOX  {:.0}m", gta.player_pos.distance(bot.pos));
                ui.marker(
                    sx,
                    sy,
                    &label,
                    1.45,
                    [0.10, 0.04, 0.06, 0.82],
                    [0.95, 0.30, 0.34, 0.98],
                );
            }

            // Phase 4a gang markers: faction label + live strength, red when aggro.
            for (world, label, aggro) in gta.gang_markers {
                let clip = gta.view_proj * Vec4::from((*world, 1.0));
                if clip.w <= 0.2 {
                    continue;
                }
                let ndc = clip.truncate() / clip.w;
                if ndc.x.abs() > 0.96 || ndc.y.abs() > 0.96 || ndc.z <= 0.0 || ndc.z >= 1.0 {
                    continue;
                }
                let sx = (ndc.x * 0.5 + 0.5) * w;
                let sy = (0.5 - ndc.y * 0.5) * h;
                let col = if *aggro {
                    [1.0, 0.32, 0.28, 0.96]
                } else {
                    [1.0, 0.62, 0.30, 0.95]
                };
                ui.marker(sx, sy, label, 1.2, [0.10, 0.04, 0.05, 0.74], col);
            }

            // Phase 4b armoured transport marker + door/health state.
            if let Some(transport) = gta.state.transport() {
                let world = Vec3::from(transport.pos) + Vec3::Y * 3.15;
                let clip = gta.view_proj * Vec4::from((world, 1.0));
                if clip.w > 0.2 {
                    let ndc = clip.truncate() / clip.w;
                    if ndc.x.abs() <= 0.96 && ndc.y.abs() <= 0.96 && ndc.z > 0.0 && ndc.z < 1.0 {
                        let sx = (ndc.x * 0.5 + 0.5) * w;
                        let sy = (0.5 - ndc.y * 0.5) * h;
                        let escorts = gta.state.transport_escorts_alive();
                        let label = match transport.phase {
                            crate::modes::TransportPhase::EnRoute => format!(
                                "ARMORED TRANSPORT  DOORS {:.0}%  BEAT {} / {}",
                                transport.doors_fraction() * 100.0,
                                transport.beat.min(
                                    crate::map_hk_cyberpunk::v022_gta_anchors::cash_route_waypoints()
                                        .len()
                                ),
                                crate::map_hk_cyberpunk::v022_gta_anchors::cash_route_waypoints()
                                    .len()
                            ),
                            crate::modes::TransportPhase::Ambushed => format!(
                                "ARMORED TRANSPORT  AMBUSH  ESCORTS {}  DOORS {:.0}%",
                                escorts,
                                transport.doors_fraction() * 100.0
                            ),
                            crate::modes::TransportPhase::DoorsOpen => format!(
                                "ARMORED TRANSPORT  CARGO {}  ESCORTS {}",
                                transport.loot_remaining(),
                                escorts
                            ),
                            crate::modes::TransportPhase::HaulSecured => {
                                String::from("ARMORED TRANSPORT  HAUL SECURED")
                            }
                            crate::modes::TransportPhase::Escaped => {
                                String::from("ARMORED TRANSPORT  ESCAPED")
                            }
                        };
                        let col = match transport.phase {
                            crate::modes::TransportPhase::EnRoute => NEON_AMBER,
                            crate::modes::TransportPhase::Ambushed => [1.0, 0.30, 0.24, 0.98],
                            crate::modes::TransportPhase::DoorsOpen => [1.0, 0.55, 0.22, 0.98],
                            crate::modes::TransportPhase::HaulSecured => NEON_TEAL,
                            crate::modes::TransportPhase::Escaped => MUTED_TEXT,
                        };
                        ui.marker(sx, sy, &label, 1.25, [0.08, 0.05, 0.04, 0.78], col);
                        // Door-health bar under the label.
                        let bar_w = ui.layout.px(132.0);
                        let bar_h = ui.layout.px(5.0);
                        let bx = (sx - bar_w * 0.5).round();
                        let by = (sy + ui.layout.px(6.0)).round();
                        ui.hud
                            .push_rect(bx, by, bar_w, bar_h, [0.05, 0.06, 0.08, 0.86]);
                        let fraction = transport.doors_fraction();
                        ui.hud.push_rect(
                            bx,
                            by,
                            (bar_w * fraction).round(),
                            bar_h,
                            if fraction > 0.5 {
                                NEON_TEAL
                            } else if fraction > 0.0 {
                                NEON_AMBER
                            } else {
                                [1.0, 0.30, 0.24, 1.0]
                            },
                        );
                    }
                }
                // Ambush warning banner, centred under the wanted row.
                if matches!(
                    transport.phase,
                    crate::modes::TransportPhase::Ambushed
                        | crate::modes::TransportPhase::DoorsOpen
                ) {
                    let escorts = gta.state.transport_escorts_alive();
                    let line = format!(
                        "AMBUSH - ESCORT {} - WANTED +{} - DOORS {:.0}%",
                        escorts,
                        transport.stars_added,
                        transport.doors_fraction() * 100.0
                    );
                    let tw = ui.text_w(&line, 1.55) + 22.0;
                    let banner = ui.layout.rect(UiAnchor::TopCenter, 0.0, 78.0, tw, 26.0);
                    ui.fill(banner, [0.20, 0.03, 0.03, 0.88]);
                    ui.text_in(banner, 11.0, 7.0, 1.55, &line, [1.0, 0.42, 0.30, 1.0]);
                }
            }

            // Alarm banner: silent (no star) vs loud (lock shot).
            if let Some(alarm) = &gta.state.alarm {
                let (line, col) = match alarm.kind {
                    crate::modes::AlarmKind::Silent => (
                        format!("{}  {:.0}s", alarm.kind.label(), alarm.secs_left),
                        [1.0, 0.75, 0.30, 1.0],
                    ),
                    crate::modes::AlarmKind::Loud => (
                        format!("{}  {:.0}s", alarm.kind.label(), alarm.secs_left),
                        [1.0, 0.35, 0.25, 1.0],
                    ),
                };
                let tw = ui.text_w(&line, 1.6) + 20.0;
                let banner = ui.layout.rect(UiAnchor::TopCenter, 0.0, 48.0, tw, 24.0);
                ui.fill(banner, [0.10, 0.04, 0.05, 0.86]);
                ui.text_in(banner, 10.0, 5.0, 1.6, &line, col);
            }

            // Fixer / objective interaction prompt.
            if let Some(prompt) = &gta.prompt {
                let prompt_w = (ui.text_w(prompt, 1.5) + 22.0)
                    .min(ui.design().0 - 32.0)
                    .max(120.0);
                let panel = ui
                    .layout
                    .rect(UiAnchor::BottomCenter, 0.0, -174.0, prompt_w, 24.0);
                ui.fill(panel, [0.05, 0.09, 0.07, 0.88]);
                ui.text_in(panel, 11.0, 5.0, 1.5, prompt, NEON_TEAL);
            }

            // Hold-to-crack / bribe progress bar.
            if let Some(progress) = gta.hold_progress {
                let bw = 300.0;
                let bar = ui
                    .layout
                    .rect(UiAnchor::BottomCenter, 0.0, -156.0, bw, 12.0);
                ui.fill(bar, [0.04, 0.07, 0.06, 0.90]);
                ui.fill(
                    UiRect {
                        x: bar.x + ui.layout.px(2.0),
                        y: bar.y + ui.layout.px(2.0),
                        w: ((bar.w - ui.layout.px(4.0)) * progress.clamp(0.0, 1.0)).round(),
                        h: (bar.h - ui.layout.px(4.0)).max(1.0),
                    },
                    NEON_TEAL,
                );
                ui.text_at(
                    bar.right() + ui.layout.px(8.0),
                    bar.y,
                    1.4,
                    &format!("{:.0}%", progress * 100.0),
                    [0.55, 1.0, 0.72, 1.0],
                );
            }

            if let Some(target) = gta.mission_target {
                let clip = gta.view_proj * Vec4::from((target, 1.0));
                if clip.w.abs() > 0.001 {
                    let ndc = clip.truncate() / clip.w;
                    if ndc.is_finite() {
                        let margin = ui.layout.px(48.0);
                        let sx = ((ndc.x * 0.5 + 0.5) * w).clamp(margin, w - margin);
                        let sy = ((0.5 - ndc.y * 0.5) * h).clamp(margin, h - margin);
                        let label = format!("OBJECTIVE {:.0}M", gta.player_pos.distance(target));
                        ui.pulse_beacon(sx, sy, gta.pulse_time, &label, NEON_TEAL);
                    }
                }
            }

            let track_title = gta.radio_track.unwrap_or("NO TRACK");
            let mut short_title: String = track_title.chars().take(32).collect();
            if track_title.chars().count() > 32 {
                short_title.push_str("...");
            }
            let radio_line = format!(
                "RADIO {}  {}  [P] PLAY/PAUSE  [F9] PREV  [F10] NEXT",
                if gta.radio_track.is_none() {
                    "OFF"
                } else if gta.radio_paused {
                    "PAUSED"
                } else {
                    "PLAYING"
                },
                short_title
            );
            let radio_width = (ui.text_w(&radio_line, 1.0) + 22.0)
                .min(ui.design().0 - 24.0)
                .max(180.0);
            let radio = ui
                .layout
                .rect(UiAnchor::BottomCenter, 0.0, -30.0, radio_width, 24.0);
            ui.fill(radio, [0.03, 0.07, 0.09, 0.86]);
            ui.text_in(radio, 11.0, 6.0, 1.0, &radio_line, [0.55, 0.92, 1.0, 1.0]);
        }
    }

    // 5. Follow radar (Top-Left). The centered city map is a separate modal
    // overlay drawn before any gameplay panel, never this 136 px panel.
    if vis.radar {
        if let Some(radar) = panel_of(HudPanel::Radar) {
            let current_district = extras
                .minimap
                .as_ref()
                .and_then(|minimap| minimap.current_district);
            if let Some(minimap) = extras.minimap.as_mut() {
                draw_follow_radar(&mut ui, minimap, radar, crate::minimap_data::text_script());
            } else {
                // No renderer (e.g. a headless HUD test): keep the frame chrome
                // so the panel still reads as a map.
                ui.fill(radar, [0.04, 0.06, 0.09, 0.75]);
            }
            ui.text_at(
                radar.x + ui.layout.px(6.0),
                radar.bottom() + ui.layout.px(4.0),
                1.6,
                &match_state.map_name,
                [0.8, 0.9, 1.0, 0.9],
            );
            if let Some(district) = current_district {
                let label = format!("DISTRICT · {}", district.to_ascii_uppercase());
                let width = (ui.text_w(&label, 1.25) + 14.0).min(ui.design().0 - 16.0);
                let badge = UiRect {
                    x: radar.x + ui.layout.px(4.0),
                    y: radar.bottom() - ui.layout.px(22.0),
                    w: ui.layout.px(width),
                    h: ui.layout.px(18.0),
                };
                ui.fill(badge, [0.03, 0.07, 0.09, 0.84]);
                ui.text_in(badge, 7.0, 3.0, 1.25, &label, [0.58, 0.93, 0.82, 1.0]);
            }
        }
    }

    // 5a. Persistent city indicator, on the row beside the mode badge: which map
    // the runtime actually loaded (`--map` / `GTCSA_MAP`, Chongqing by default
    // since v0.2.13).
    if vis.radar {
        let label = crate::city_chunks::geography_cq::map_label();
        let width = (ui.text_w(label, 1.5) + 26.0).max(264.0);
        let badge = ui.layout.rect(UiAnchor::TopLeft, 308.0, 150.0, width, 22.0);
        ui.fill(badge, [0.03, 0.06, 0.09, 0.86]);
        ui.fill(
            UiRect {
                x: badge.x,
                y: badge.y,
                w: ui.layout.px(3.0),
                h: badge.h,
            },
            NEON_TEAL,
        );
        ui.text_in(badge, 10.0, 5.0, 1.5, label, [0.82, 0.95, 1.0, 0.96]);
        if retro {
            // Persistent RETRO flag beside the map badge, so a capture or a live
            // session can never be mistaken for the normal render path.
            let retro_label = "RETRO 480x270 / 256";
            let mut retro_badge = ui.layout.rect(UiAnchor::TopLeft, 308.0, 150.0, 0.0, 22.0);
            retro_badge.x = badge.x + badge.w + ui.layout.px(6.0);
            retro_badge.w = ui.text_w(retro_label, 1.5) + ui.layout.px(20.0);
            ui.fill(retro_badge, [0.10, 0.04, 0.12, 0.90]);
            ui.fill(
                UiRect {
                    x: retro_badge.x,
                    y: retro_badge.y,
                    w: ui.layout.px(3.0),
                    h: retro_badge.h,
                },
                NEON_MAGENTA,
            );
            ui.text_in(
                retro_badge,
                10.0,
                5.0,
                1.5,
                retro_label,
                [1.0, 0.72, 0.92, 0.98],
            );
        }
    }

    // 5b. v0.2.3 drivable vehicle: enter prompt on foot, speed / hull while
    // driving. Mode-gated because only the open city spawns a fleet.
    if vis.gta_panels
        && let Some(vehicle) = extras.vehicle.as_ref()
    {
        if vehicle.driving {
            let panel = ui
                .layout
                .rect(UiAnchor::BottomCenter, 0.0, -54.0, 268.0, 44.0);
            ui.fill(panel, [0.04, 0.07, 0.10, 0.86]);
            ui.fill(
                UiRect {
                    w: ui.layout.px(3.0),
                    ..panel
                },
                NEON_TEAL,
            );
            ui.text_in(panel, 12.0, 6.0, 1.6, vehicle.name, NEON_TEAL);
            let speed = format!("{:.0} KM/H", vehicle.speed_kmh.max(0.0));
            ui.text_right_in(panel, 12.0, 6.0, 1.8, &speed, [0.9, 0.96, 1.0, 1.0]);
            let hp_frac = if vehicle.max_hp > 0.0 {
                (vehicle.hp / vehicle.max_hp).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let bar = UiRect {
                x: panel.x + ui.layout.px(12.0),
                y: panel.y + ui.layout.px(28.0),
                w: panel.w - ui.layout.px(24.0),
                h: ui.layout.px(7.0),
            };
            ui.fill(bar, [0.10, 0.12, 0.15, 0.95]);
            ui.fill(
                UiRect {
                    w: (bar.w * hp_frac).max(1.0),
                    ..bar
                },
                if hp_frac > 0.35 {
                    [0.30, 0.95, 0.55, 1.0]
                } else {
                    [1.0, 0.42, 0.22, 1.0]
                },
            );
            ui.text_at(
                bar.right() + ui.layout.px(6.0),
                bar.y - ui.layout.px(3.0),
                1.2,
                &format!("HP {:.0}", vehicle.hp.max(0.0)),
                MUTED_TEXT,
            );
        } else if let Some(prompt) = vehicle.prompt {
            let w = (ui.text_w(prompt, 1.5) + 22.0)
                .min(ui.design().0 - 32.0)
                .max(140.0);
            let panel = ui.layout.rect(UiAnchor::BottomCenter, 0.0, -146.0, w, 24.0);
            ui.fill(panel, [0.06, 0.09, 0.05, 0.88]);
            ui.text_in(panel, 11.0, 5.0, 1.5, prompt, NEON_AMBER);
        }
    }

    // 5c. Appearance summary (outfit / headwear / back gear) under the radar.
    if vis.radar
        && let Some(appearance) = extras.appearance
        && let Some(radar) = panel_of(HudPanel::Radar)
    {
        let outfit = outfit_summary(appearance);
        ui.text_at(
            radar.x + ui.layout.px(6.0),
            radar.bottom() + ui.layout.px(22.0),
            1.25,
            &outfit,
            [0.72, 0.85, 0.95, 0.95],
        );
    }

    // v0.2.1 raid: clock, carried loot, stash and rotating extraction state.
    if vis.raid_panels {
        if let Some(raid) = raid {
            let panel = panel_rect(layout, HudMode::Raid, HudPanel::RaidStatus);
            ui.fill(panel, [0.05, 0.06, 0.09, 0.80]);
            ui.text_in(panel, 10.0, 7.0, 1.6, "RAID", NEON_AMBER);
            ui.text_in(
                panel,
                10.0,
                26.0,
                1.4,
                &raid.status_line(),
                [1.0, 0.88, 0.55, 1.0],
            );
            ui.text_in(
                panel,
                10.0,
                44.0,
                1.3,
                &format!(
                    "LOOT ${}   STASH ${}   KILLS {}",
                    raid.carried_value(),
                    stash_credits,
                    raid.kills
                ),
                [0.55, 1.0, 0.72, 1.0],
            );
            let ex = &raid.extraction;
            let ex_line = if ex.is_open() {
                format!(
                    "EXTRACT {} OPEN - SIGNAL SMOKE - HOLD {:.1}s",
                    ex.active + 1,
                    (1.0 - ex.progress) * RAID_EXTRACT_SECS
                )
            } else {
                format!("EXTRACT {} OPENS IN {:.0}s", ex.active + 1, ex.opens_in())
            };
            ui.text_in(
                panel,
                10.0,
                62.0,
                1.3,
                &ex_line,
                if ex.is_open() {
                    [0.35, 1.0, 0.65, 1.0]
                } else {
                    MUTED_TEXT
                },
            );
            let searched = raid.containers.iter().filter(|c| c.searched).count();
            ui.text_in(
                panel,
                10.0,
                80.0,
                1.2,
                &format!(
                    "SQUAD {}/{}  LOOTED {}/{}  [E]SEARCH [F6]NEW RAID",
                    raid.alive_teammates() + 1,
                    raid.squad_size(),
                    searched,
                    raid.containers.len()
                ),
                [0.72, 0.82, 0.95, 1.0],
            );
            ui.text_in(
                panel,
                10.0,
                94.0,
                1.2,
                &format!("ACOUSTICS: {acoustic_label}"),
                [0.55, 0.85, 1.0, 1.0],
            );
        } else {
            ui.text_at(
                ui.layout.px(20.0),
                ui.layout.px(156.0),
                1.3,
                &format!("ACOUSTICS: {acoustic_label}"),
                [0.55, 0.85, 1.0, 0.9],
            );
        }
    }

    // Extraction hold progress.
    if vis.raid_extraction {
        if let Some(raid) = raid {
            if raid.phase == RaidPhase::Infil && raid.extraction.progress > 0.01 {
                let frac = raid.extraction.progress.clamp(0.0, 1.0);
                let panel = ui
                    .layout
                    .rect(UiAnchor::BottomCenter, 0.0, -132.0, 260.0, 26.0);
                ui.fill(panel, [0.04, 0.08, 0.06, 0.85]);
                let track = UiRect {
                    x: panel.x + ui.layout.px(10.0),
                    y: panel.y + ui.layout.px(12.0),
                    w: panel.w - ui.layout.px(20.0),
                    h: ui.layout.px(6.0),
                };
                ui.fill(track, [0.10, 0.16, 0.12, 1.0]);
                ui.fill(
                    UiRect {
                        w: (track.w * frac).round(),
                        ..track
                    },
                    NEON_TEAL,
                );
                ui.text_in(panel, 12.0, 2.0, 1.4, "EXTRACTING", [0.55, 1.0, 0.72, 1.0]);
            }
        }
    }

    // 6. Engine Telemetry & Controls (Top-Right)
    let env_txt = format!(
        "TOD {:02.0}:00  PRECIP {:.0}%  FXAA {}",
        time_of_day,
        snow_intensity * 100.0,
        if fxaa_on { "ON" } else { "OFF" }
    );
    let telemetry = panel_rect(layout, hud_mode, HudPanel::Telemetry);
    if vis.telemetry {
        ui.fill(telemetry, [0.04, 0.06, 0.09, 0.65]);
        ui.text_in(telemetry, 10.0, 6.0, 1.7, &env_txt, [0.75, 0.92, 1.0, 0.95]);
    }
    let controls = if mode.gta.is_some() {
        // The open-city top bar is wider than the other modes, so the hint
        // sits under the telemetry card instead of beside it.
        "[J]JOURNAL [E]INTERACT [ESC]MENU"
    } else if mode.hunt.is_some() {
        "[V]CAM [B]BUY [ALT+T]MAG [5][6]MED [F5]RETRY"
    } else if mode.gunrace.is_some() || mode.siege.is_some() {
        "[V]CAM [F1]SKY [F2]PRECIP [M]MAP [Z]LOBBY"
    } else {
        "[V]CAM [ALT+T]MAG [5][6]MED [B]MODE/BUY"
    };
    if vis.telemetry {
        if mode.gta.is_some() {
            // Centered under the wide open-city top bar: the right column is
            // occupied by the telemetry card and the killfeed.
            let cw = ui.text_w(controls, 1.45);
            ui.text(
                UiAnchor::TopCenter,
                -cw * 0.5,
                44.0,
                1.45,
                controls,
                [0.7, 0.75, 0.82, 0.9],
            );
        } else {
            ui.text_right_in(telemetry, 6.0, 24.0, 1.45, controls, [0.7, 0.75, 0.82, 0.9]);
        }
    }

    // Killfeed below telemetry
    if vis.killfeed {
        for (idx, (msg, ttl)) in match_state.killfeed.iter().enumerate() {
            let a = (*ttl).min(1.0);
            let row = ui.layout.rect(
                UiAnchor::TopRight,
                0.0,
                54.0 + idx as f32 * 24.0,
                264.0,
                20.0,
            );
            ui.fill(row, [0.05, 0.05, 0.08, a * 0.65]);
            ui.text_in(row, 8.0, 4.0, 1.6, msg, [1.0, 0.88, 0.6, a]);
        }
    }

    // 7. Bottom-Left HP, Armor, Money
    if vis.health_compact {
        let hp_panel = panel_rect(layout, hud_mode, HudPanel::Health);
        ui.fill(hp_panel, [0.04, 0.06, 0.09, 0.78]);
        // v0.2.4 C3: both bars read the live ceilings, so the GTA sandbox fills
        // the same bar with 420 as the bomb modes do with 100.
        for (x, frac, col) in [
            (12.0f32, player.hp_frac(), [0.30, 1.0, 0.5, 1.0]),
            (137.0f32, player.armor_frac(), [0.45, 0.8, 1.0, 1.0]),
        ] {
            let track = UiRect {
                x: hp_panel.x + ui.layout.px(x),
                y: hp_panel.y + ui.layout.px(4.0),
                w: ui.layout.px(106.0),
                h: ui.layout.px(4.0),
            };
            ui.fill(track, [0.10, 0.12, 0.16, 1.0]);
            ui.fill(
                UiRect {
                    w: (track.w * frac).round(),
                    ..track
                },
                col,
            );
        }
        ui.text_in(
            hp_panel,
            12.0,
            16.0,
            3.0,
            &format!("HP {:3.0}", player.hp),
            [0.3, 1.0, 0.5, 1.0],
        );
        ui.text_in(
            hp_panel,
            137.0,
            16.0,
            2.5,
            &format!("AR {:3.0}", player.armor),
            [0.45, 0.8, 1.0, 1.0],
        );
        ui.text_in(
            hp_panel,
            12.0,
            -26.0,
            2.5,
            &format!(
                "{}${}",
                if mode.hunt.is_some() {
                    "BOUNTY "
                } else if mode.gta.is_some() {
                    "CASH "
                } else {
                    ""
                },
                mode.gta.as_ref().map_or(player.money, |gta| gta.state.cash)
            ),
            [0.45, 0.95, 0.4, 1.0],
        );
        if extras.assets_fallback {
            ui.text_in(
                hp_panel,
                137.0,
                -26.0,
                1.9,
                "[assets] FALLBACK",
                [1.0, 0.78, 0.30, 1.0],
            );
        }
    }

    // v0.2.1 localized body health + medical status panel (raid / bomb only).
    if vis.body_parts {
        let bp = panel_rect(layout, hud_mode, HudPanel::BodyParts);
        ui.fill(bp, [0.04, 0.06, 0.09, 0.78]);
        ui.text_in(bp, 10.0, 7.0, 1.5, "BODY", MUTED_TEXT);
        let rows = player.body.hud_rows();
        let row_labels = ["HEAD", "THORAX", "STOMACH", "ARMS", "LEGS"];
        for (i, label) in row_labels.iter().enumerate() {
            let y = 25.0 + i as f32 * 16.0;
            let frac = rows[i].clamp(0.0, 1.0);
            let col = if frac > 0.6 {
                [0.30, 1.0, 0.52, 1.0]
            } else if frac > 0.3 {
                NEON_AMBER
            } else {
                [1.0, 0.25, 0.20, 1.0]
            };
            ui.text_in(bp, 10.0, y, 1.25, label, MUTED_TEXT);
            let track = UiRect {
                x: bp.x + ui.layout.px(72.0),
                y: bp.y + ui.layout.px(y + 2.0),
                w: ui.layout.px(118.0),
                h: ui.layout.px(8.0),
            };
            ui.fill(track, [0.11, 0.13, 0.17, 1.0]);
            ui.fill(
                UiRect {
                    w: (track.w * frac).round(),
                    ..track
                },
                col,
            );
            ui.text_in(bp, 196.0, y, 1.15, &format!("{:.0}", frac * 100.0), col);
        }
    }
    if vis.medical {
        let bp = panel_rect(layout, hud_mode, HudPanel::BodyParts);
        let mut status: Vec<String> = Vec::new();
        if player.is_bleeding() {
            status.push(format!("BLEED x{}", player.bleed_stacks));
        }
        if player.leg_fractured {
            status.push(String::from("FRACTURE"));
        }
        if player.painkiller_timer > 0.0 {
            status.push(String::from("PAINKILLER"));
        }
        if player.tinnitus_timer > 0.0 {
            status.push(String::from("TINNITUS"));
        }
        if let Some(part) = player.last_hit_part {
            status.push(format!("HIT {}", part.label()));
        }
        let status_line = if status.is_empty() {
            String::from("STABLE")
        } else {
            status.join("  ")
        };
        ui.text_in(
            bp,
            10.0,
            112.0,
            1.2,
            &status_line,
            if status.is_empty() {
                [0.55, 0.95, 0.72, 1.0]
            } else {
                [1.0, 0.42, 0.32, 1.0]
            },
        );
        ui.text_in(
            bp,
            10.0,
            126.0,
            1.2,
            &format!(
                "[5] BANDAGE {}   [6] SPLINT {}   ARMOR {:.0}%",
                player.bandages,
                player.splints,
                player.armor_durability * 100.0
            ),
            [0.80, 0.86, 0.95, 1.0],
        );
    }

    // 8. Bottom-Right Weapon, ammo, fire mode and reload stages
    if vis.weapon && !extras.gunship {
        let weapon = panel_rect(layout, hud_mode, HudPanel::Weapon);
        ui.fill(weapon, [0.04, 0.06, 0.09, 0.78]);
        if let Some(weap) = player.active_weapon() {
            let spec = weap.kind.spec();
            ui.text_in(weapon, 12.0, 10.0, 2.0, spec.name, [0.95, 0.9, 0.65, 1.0]);
            ui.text_right_in(
                weapon,
                12.0,
                12.0,
                1.6,
                weap.fire_mode.label(),
                [0.55, 0.9, 1.0, 1.0],
            );
            if mode.mode != GameMode::Gta && weap.jammed {
                ui.text_in(
                    weapon,
                    12.0,
                    34.0,
                    2.2,
                    if weap.jam_timer > 0.0 {
                        "CLEARING JAM..."
                    } else {
                        "JAMMED - PRESS [R]"
                    },
                    [1.0, 0.35, 0.25, 1.0],
                );
            } else if weap.is_reloading() {
                ui.text_in(
                    weapon,
                    12.0,
                    34.0,
                    1.9,
                    &format!("RELOAD {}", weap.reload_stage_label()),
                    [1.0, 0.6, 0.25, 1.0],
                );
                let track = UiRect {
                    x: weapon.x + ui.layout.px(12.0),
                    y: weapon.y + ui.layout.px(50.0),
                    w: ui.layout.px(200.0),
                    h: ui.layout.px(5.0),
                };
                ui.fill(track, [0.14, 0.11, 0.08, 1.0]);
                ui.fill(
                    UiRect {
                        w: (track.w * weap.reload_progress()).round(),
                        ..track
                    },
                    [1.0, 0.6, 0.25, 1.0],
                );
            } else if spec.mag_size > 0 {
                ui.text_in(
                    weapon,
                    12.0,
                    32.0,
                    2.5,
                    &format!("{}/{}", weap.ammo_in_mag, weap.reserve),
                    [1.0, 1.0, 1.0, 1.0],
                );
            }
            let heat = weap.heat_ratio();
            if mode.mode != GameMode::Gta {
                let track = UiRect {
                    x: weapon.x + ui.layout.px(12.0),
                    y: weapon.y + ui.layout.px(60.0),
                    w: ui.layout.px(200.0),
                    h: ui.layout.px(5.0),
                };
                ui.fill(track, [0.12, 0.13, 0.17, 1.0]);
                ui.fill(
                    UiRect {
                        w: (track.w * heat).round(),
                        ..track
                    },
                    if heat > 0.75 {
                        [1.0, 0.25, 0.2, 1.0]
                    } else if heat > 0.4 {
                        NEON_AMBER
                    } else {
                        [0.45, 0.85, 1.0, 1.0]
                    },
                );
            }
            let mods = if weap.mods.suppressor { "SUP " } else { "" };
            let ap = if weap.mods.ap_rounds { "AP " } else { "" };
            ui.text_in(
                weapon,
                12.0,
                70.0,
                1.2,
                &if mode.mode == GameMode::Gta {
                    format!("{mods}{ap}[B]MODE")
                } else {
                    format!("HEAT {:.0}%  {mods}{ap}[B]MODE", heat * 100.0)
                },
                [0.78, 0.84, 0.94, 1.0],
            );
            if weap.mag_inspect > 0.0 {
                ui.text_in(
                    weapon,
                    12.0,
                    84.0,
                    1.5,
                    &format!(
                        "MAG CHECK: {} ROUNDS ({} MAG)",
                        weap.ammo_in_mag,
                        weap.effective_mag_size()
                    ),
                    [0.55, 1.0, 0.72, 1.0],
                );
            }
        }
    }

    // 9. Buy Menu Overlay [B]
    if vis.buy_menu && match_state.buy_menu_open {
        let panel = panel_rect(layout, hud_mode, HudPanel::BuyMenu);
        ui.fill(panel, [0.05, 0.08, 0.12, 0.90]);
        ui.text_in(
            panel,
            20.0,
            17.0,
            2.4,
            "BUY MENU [B TO CLOSE]",
            [1.0, 0.85, 0.3, 1.0],
        );
        let items = [
            "[1] AK-47        $2700",
            "[2] M4A4         $3100",
            "[3] AWP          $4750",
            "[4] DEAGLE       $700",
            "[5] HE GRENADE   $300",
            "[6] SMOKE        $300",
            "[7] FLASHBANG    $200",
            "[8] MP9 SMG      $1250",
            "[9] SHOTGUN      $1850",
        ];
        for (i, line) in items.iter().enumerate() {
            ui.text_in(
                panel,
                30.0,
                59.0 + i as f32 * 28.0,
                2.0,
                line,
                [0.9, 0.95, 1.0, 1.0],
            );
        }
    } else if !cursor_locked && !lobby.open {
        let panel = panel_rect(layout, hud_mode, HudPanel::CenterPrompt);
        ui.fill(panel, [0.05, 0.07, 0.10, 0.85]);
        ui.text_in(
            panel,
            20.0,
            8.0,
            2.0,
            "CLICK WINDOW TO LOCK MOUSE",
            [1.0, 0.9, 0.4, 1.0],
        );
    }
    if player.bullet_time_blend > 0.05 {
        let a = player.bullet_time_blend.clamp(0.0, 1.0);
        let panel = ui.layout.rect(UiAnchor::TopCenter, 0.0, 28.0, 236.0, 22.0);
        ui.fill(panel, [0.18, 0.04, 0.03, 0.82 * a]);
        ui.text_in(
            panel,
            16.0,
            5.0,
            1.7,
            "BULLET TIME  0.1x [TAB]",
            [1.0, 0.55, 0.25, a],
        );
    }

    // 10. Multiplayer HUD Badge & Remote Player Nametags
    let badge_panel = panel_rect(layout, hud_mode, HudPanel::ModeBadge);
    if vis.lobby_badge && lobby.connected {
        let char_lbl = lobby
            .selected_char
            .map(|c| c.display_name())
            .unwrap_or("Sul");
        let mode_lbl = lobby.mode.map(|m| m.label.as_str()).unwrap_or("DEATHMATCH");
        let badge = format!(
            "LOBBY #{} | {} | {} ({}) | {} ONLINE [Z]",
            lobby.lobby_code,
            mode_lbl,
            lobby.username,
            char_lbl,
            lobby.remotes.len() + 1
        );
        let width = (ui.text_w(&badge, 1.6) + 16.0).max(210.0);
        let panel = ui.layout.rect(UiAnchor::TopLeft, 0.0, 150.0, width, 22.0);
        ui.fill(panel, [0.05, 0.11, 0.16, 0.82]);
        ui.text_in(panel, 8.0, 5.0, 1.6, &badge, [0.45, 0.95, 0.72, 1.0]);

        for rp in lobby.remotes.values() {
            if rp.hp <= 0.0 {
                continue;
            }
            let clip = lobby.view_proj * Vec4::from((rp.pos + Vec3::Y * 1.98, 1.0));
            if clip.w > 0.2 {
                let ndc = clip.truncate() / clip.w;
                if ndc.x.abs() < 0.96 && ndc.y.abs() < 0.96 && ndc.z > 0.0 && ndc.z < 1.0 {
                    let sx = (ndc.x * 0.5 + 0.5) * w;
                    let sy = (0.5 - ndc.y * 0.5) * h;
                    let tag = format!("{} [{}]", rp.name, rp.character.display_name());
                    ui.marker(
                        sx,
                        sy,
                        &tag,
                        1.5,
                        [0.04, 0.06, 0.10, 0.78],
                        [0.85, 0.95, 1.0, 1.0],
                    );
                }
            }
        }
    } else if mode.hunt.is_some() {
        ui.fill(badge_panel, [0.08, 0.06, 0.05, 0.82]);
        ui.text_in(
            badge_panel,
            8.0,
            5.0,
            1.6,
            "HUNT - ONE LIFE PVE CONTRACT",
            [1.0, 0.78, 0.42, 0.95],
        );
    } else if mode.gunrace.is_some() || mode.siege.is_some() {
        ui.fill(badge_panel, [0.05, 0.08, 0.12, 0.82]);
        ui.text_in(
            badge_panel,
            8.0,
            5.0,
            1.6,
            &format!("{} - SFU ROOM MODE", mode.mode.display_name()),
            [0.55, 0.90, 1.0, 0.95],
        );
    } else if mode.gta.is_some() {
        ui.fill(badge_panel, [0.05, 0.09, 0.07, 0.72]);
        ui.text_in(
            badge_panel,
            8.0,
            5.0,
            1.6,
            "[J] FIXER JOURNAL  [E] INTERACT",
            NEON_TEAL,
        );
    } else {
        let panel = ui.layout.rect(UiAnchor::TopLeft, 0.0, 150.0, 210.0, 22.0);
        ui.fill(panel, [0.05, 0.07, 0.11, 0.72]);
        ui.text_in(
            panel,
            8.0,
            5.0,
            1.6,
            "[Z] MULTIPLAYER LOBBY",
            [0.75, 0.85, 0.98, 0.95],
        );
    }

    if let Some(gta) = &mode.gta {
        if journal_visible(hud_mode, gta.journal_open) {
            push_gta_journal(&mut ui, gta);
        }
    }
}

/// The Fixer journal is GTA-only and only while open.
pub const fn journal_visible(mode: HudMode, open: bool) -> bool {
    matches!(mode, HudMode::Gta) && open
}

/// `[J]` Fixer journal: four fixers, their contract, objectives and payout,
/// accept/abandon hints. Modal over the open-city HUD.
fn push_gta_journal(ui: &mut Ui<'_>, gta: &GtaHudState<'_>) {
    let (w, h) = ui.layout.physical;
    let (dw, dh) = ui.design();
    ui.hud.push_rect(0.0, 0.0, w, h, [0.02, 0.03, 0.05, 0.62]);
    let bw = 620.0_f32.min(dw - 32.0);
    let bh = 404.0_f32.min(dh - 32.0);
    let panel = ui.layout.rect(UiAnchor::Center, 0.0, 0.0, bw, bh);
    ui.fill(panel, [0.04, 0.06, 0.10, 0.96]);
    ui.text_in(
        panel,
        24.0,
        18.0,
        2.2,
        "FIXER JOURNAL  [J] CLOSE",
        NEON_AMBER,
    );
    ui.text_in(
        panel,
        24.0,
        44.0,
        1.35,
        &format!(
            "WALLET ${}   REP {}   SAFEHOUSE STASH ${}   WANTED {}",
            gta.state.cash,
            gta.state.reputation,
            gta.state.stash.credits,
            gta.state.wanted.tier().label()
        ),
        [0.80, 0.86, 0.95, 1.0],
    );

    for (index, fixer) in FixerId::ALL.iter().enumerate() {
        let mission = fixer.mission();
        let selected = index == gta.journal_index.min(FixerId::ALL.len() - 1);
        let row_y = 74.0 + index as f32 * 68.0;
        let row_bg = if selected {
            [0.10, 0.22, 0.17, 0.96]
        } else {
            [0.07, 0.09, 0.14, 0.92]
        };
        let row = UiRect {
            x: panel.x + ui.layout.px(18.0),
            y: panel.y + ui.layout.px(row_y),
            w: panel.w - ui.layout.px(36.0),
            h: ui.layout.px(60.0),
        };
        ui.fill(row, row_bg);
        let name_col = if selected {
            NEON_TEAL
        } else {
            [0.85, 0.90, 0.98, 1.0]
        };
        ui.text_in(
            row,
            12.0,
            7.0,
            1.7,
            &format!("{}  -  {}", fixer.display_name(), fixer.district()),
            name_col,
        );
        ui.text_in(
            row,
            12.0,
            26.0,
            1.35,
            &format!(
                "{}  (${} / REP {})",
                mission.title(),
                mission.payout().total(),
                mission.payout().reputation
            ),
            [1.0, 0.88, 0.55, 1.0],
        );
        let objectives = mission.objectives().join(" > ");
        ui.text_in(row, 12.0, 43.0, 1.15, &objectives, [0.66, 0.75, 0.86, 1.0]);
        let active_here = gta
            .state
            .active_mission()
            .is_some_and(|active| active.id == mission);
        let status = if active_here {
            "ACTIVE".to_string()
        } else if gta
            .state
            .mission
            .as_ref()
            .is_some_and(|m| m.id == mission && m.phase == MissionPhase::Completed)
        {
            "COMPLETED".to_string()
        } else {
            fixer.blurb().to_string()
        };
        ui.text_right_in(
            row,
            12.0,
            8.0,
            1.3,
            &status,
            if active_here {
                [1.0, 0.55, 0.35, 1.0]
            } else {
                [0.62, 0.72, 0.82, 1.0]
            },
        );
    }

    let selected_fixer = FixerId::ALL[gta.journal_index.min(FixerId::ALL.len() - 1)];
    ui.text_in(
        panel,
        24.0,
        352.0,
        1.4,
        &format!(
            "[UP/DOWN] SELECT   [ENTER] ACCEPT {}   [X] ABANDON   [J] CLOSE",
            selected_fixer.mission().title()
        ),
        [0.70, 0.95, 0.78, 1.0],
    );
    ui.text_in(
        panel,
        24.0,
        376.0,
        1.25,
        &format!(
            "OBJECTIVES {}   MISSION ID {}",
            MissionId::ALL.len(),
            selected_fixer.mission().as_wire()
        ),
        [0.62, 0.70, 0.80, 1.0],
    );
}

fn push_lobby_overlay(ui: &mut Ui<'_>, lobby: &LobbyHudState<'_>) {
    let (dw, dh) = ui.design();
    let bw = 520.0_f32.min(dw - 32.0);
    let bh = 380.0_f32.min(dh - 32.0);
    let panel = ui.layout.rect(UiAnchor::Center, 0.0, 0.0, bw, bh);
    ui.fill(panel, ui_theme::with_alpha(ui_theme::PANEL, 0.96));
    ui.fill(
        UiRect {
            h: ui.layout.px(2.0),
            ..panel
        },
        ui_theme::FOCUS_JADE,
    );
    ui.text_in(
        panel,
        24.0,
        20.0,
        2.2,
        &ui_bindings::lobby_header(),
        ui_theme::TEXT_PRIMARY,
    );

    // Username field
    let u_bg = if !lobby.focus_code {
        [0.12, 0.20, 0.30, 0.95]
    } else {
        [0.08, 0.11, 0.16, 0.90]
    };
    ui.text_in(
        panel,
        24.0,
        64.0,
        1.8,
        "USERNAME (REQUIRED):",
        [0.80, 0.88, 0.96, 1.0],
    );
    ui.fill(
        UiRect {
            x: panel.x + ui.layout.px(24.0),
            y: panel.y + ui.layout.px(88.0),
            w: ui.layout.px(240.0),
            h: ui.layout.px(32.0),
        },
        u_bg,
    );
    let u_disp = if !lobby.focus_code {
        format!("{}_", lobby.username)
    } else {
        lobby.username.to_string()
    };
    ui.text_in(panel, 34.0, 96.0, 2.0, &u_disp, [1.0, 1.0, 1.0, 1.0]);

    // 4-Digit Lobby ID field
    let c_bg = if lobby.focus_code {
        [0.12, 0.20, 0.30, 0.95]
    } else {
        [0.08, 0.11, 0.16, 0.90]
    };
    ui.text_in(
        panel,
        290.0,
        64.0,
        1.8,
        "4-DIGIT LOBBY ID:",
        [0.80, 0.88, 0.96, 1.0],
    );
    ui.fill(
        UiRect {
            x: panel.x + ui.layout.px(290.0),
            y: panel.y + ui.layout.px(88.0),
            w: ui.layout.px(190.0),
            h: ui.layout.px(32.0),
        },
        c_bg,
    );
    let c_disp = if lobby.focus_code {
        format!("{}_", lobby.lobby_code)
    } else {
        lobby.lobby_code.to_string()
    };
    ui.text_in(panel, 300.0, 96.0, 2.0, &c_disp, [0.45, 0.95, 0.72, 1.0]);
    ui.text_in(
        panel,
        24.0,
        130.0,
        1.5,
        "[TAB] SWITCH FIELD   [BACKSPACE] DELETE",
        [0.60, 0.70, 0.82, 1.0],
    );

    // Character Select (Required)
    ui.text_in(
        panel,
        24.0,
        168.0,
        1.9,
        "CHOOSE CHARACTER (REQUIRED):",
        [1.0, 0.85, 0.3, 1.0],
    );
    let chars = [
        ("[1] SUL", CharacterChoice::Sul),
        ("[2] BOTTY", CharacterChoice::Botty),
        ("[3] NINJA", CharacterChoice::Ninja),
        ("[4] SWAT", CharacterChoice::Swat),
        ("[5] SCI-FI", CharacterChoice::SciFi),
        ("[6] PUNK", CharacterChoice::Punk),
        ("[7] RONAN", CharacterChoice::Ronan),
    ];
    for (idx, (label, ch)) in chars.iter().enumerate() {
        let selected = lobby.selected_char == Some(*ch);
        let card = UiRect {
            x: panel.x + ui.layout.px(24.0 + (idx % 3) as f32 * 160.0),
            y: panel.y + ui.layout.px(194.0 + (idx / 3) as f32 * 46.0),
            w: ui.layout.px(148.0),
            h: ui.layout.px(40.0),
        };
        let card_col = if selected {
            [0.16, 0.42, 0.28, 0.96]
        } else {
            [0.09, 0.12, 0.18, 0.90]
        };
        let txt_col = if selected {
            [0.55, 1.0, 0.72, 1.0]
        } else {
            [0.88, 0.92, 0.98, 1.0]
        };
        ui.fill(card, card_col);
        ui.text_in(card, 14.0, 13.0, 2.0, label, txt_col);
    }

    // v0.2.3 outfit row: [C] cycles the top colourway, [H] the headwear and
    // [B] the back gear. The same bytes travel in `char_select`.
    if let Some(appearance) = lobby.appearance {
        ui.text_in(
            panel,
            24.0,
            bh - 22.0,
            1.3,
            &outfit_line(appearance),
            [0.78, 0.88, 1.0, 1.0],
        );
    }

    // Mode selection (room mode is fixed on first join)
    ui.text_in(panel, 24.0, 300.0, 1.5, "MODE:", [0.80, 0.88, 0.96, 1.0]);
    let room_mode = lobby.mode.and_then(|m| m.game_mode());
    for (idx, (key, mode)) in [
        ("F4", GameMode::GunRace),
        ("F5", GameMode::CoopSiege),
        ("F6", GameMode::FreeForAll),
    ]
    .iter()
    .enumerate()
    {
        let selected = room_mode.map_or(lobby.lobby_mode == *mode, |rm| rm == *mode);
        let col = if selected {
            [0.45, 1.0, 0.70, 1.0]
        } else {
            [0.70, 0.76, 0.86, 1.0]
        };
        ui.text_in(
            panel,
            82.0 + idx as f32 * 142.0,
            300.0,
            1.5,
            &format!("[{key}] {}", mode.label()),
            col,
        );
    }

    // v0.2.1 protocol-3 extraction raid room (F7) shares the row below the
    // classic GUNRACE / COOP_SIEGE / DEATHMATCH selectors.
    let raid_col = if lobby.lobby_raid {
        [0.45, 1.0, 0.70, 1.0]
    } else {
        [0.70, 0.76, 0.86, 1.0]
    };
    ui.text_in(
        panel,
        24.0,
        318.0,
        1.35,
        if lobby.lobby_raid {
            "[F7] RAID SELECTED (1-4)"
        } else {
            "[F7] RAID (1-4 CO-OP)"
        },
        raid_col,
    );

    // v0.2.2 open-city room (F8) sits beside the raid selector.
    let gta_selected = !lobby.lobby_raid && lobby.lobby_mode == GameMode::Gta;
    let gta_col = if gta_selected || room_mode == Some(GameMode::Gta) {
        [0.45, 1.0, 0.70, 1.0]
    } else {
        [0.70, 0.76, 0.86, 1.0]
    };
    ui.text_in(
        panel,
        250.0,
        318.0,
        1.35,
        if gta_selected {
            "[F8] GTA SELECTED (1-4)"
        } else {
            "[F8] GTA (1-4 OPEN CITY)"
        },
        gta_col,
    );

    // Action prompt & status
    let ready = !lobby.username.trim().is_empty()
        && lobby.lobby_code.len() == 4
        && lobby.lobby_code.chars().all(|c| c.is_ascii_digit())
        && lobby.selected_char.is_some();
    let action_line = if lobby.connected {
        format!(
            "CONNECTED TO LOBBY #{}   [ENTER] REJOIN   [D] DISCONNECT",
            lobby.lobby_code
        )
    } else if ready {
        format!(
            "PRESS [ENTER] TO JOIN LOBBY #{} ({})",
            lobby.lobby_code,
            lobby.lobby_mode.label()
        )
    } else {
        "ENTER USERNAME, 4-DIGIT ID, AND PICK [1]-[7] CHARACTER".to_string()
    };
    let act_col = if ready || lobby.connected {
        [0.45, 0.95, 0.65, 1.0]
    } else {
        [1.0, 0.65, 0.35, 1.0]
    };
    ui.text_in(panel, 24.0, 334.0, 1.45, &action_line, act_col);
    if !lobby.status.is_empty() {
        ui.text_in(
            panel,
            24.0,
            360.0,
            1.4,
            lobby.status,
            [0.85, 0.90, 0.98, 1.0],
        );
    }
}

/// `--font-diag` overlay: proves Latin + CJK coverage and reports the fallback
/// state on screen, including the missing-glyph counter.
pub fn build_font_diag(hud: &mut Hud2d, layout: &UiLayout, cjk: bool, missing: u32) {
    let mut ui = Ui::new(hud, layout);
    let panel = ui
        .layout
        .rect(UiAnchor::BottomCenter, 0.0, -64.0, 620.0, 150.0);
    ui.fill(panel, [0.02, 0.03, 0.05, 0.92]);
    ui.fill(
        UiRect {
            h: ui.layout.px(3.0),
            ..panel
        },
        NEON_TEAL,
    );
    ui.text_in(
        panel,
        18.0,
        12.0,
        2.2,
        "FONT DIAG - SANSATION (OFL 1.1)",
        NEON_TEAL,
    );
    ui.text_in(
        panel,
        18.0,
        44.0,
        2.8,
        "GTCSA 香港 中环 撤离",
        [0.95, 0.98, 1.0, 1.0],
    );
    ui.text_in(
        panel,
        18.0,
        82.0,
        1.8,
        "LATIN 0123456789 $%[]-+.:/!? ABCXYZ",
        [0.85, 0.92, 1.0, 1.0],
    );
    ui.text_in(
        panel,
        18.0,
        110.0,
        1.5,
        &format!(
            "CJK FALLBACK {}   MISSING {}   ATLAS 2048X1024 R8",
            if cjk { "FOUND" } else { "NOT FOUND" },
            missing
        ),
        if cjk && missing == 0 {
            [0.55, 1.0, 0.72, 1.0]
        } else {
            [1.0, 0.62, 0.32, 1.0]
        },
    );
}

#[cfg(test)]
mod tests {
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
        let output =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../captures/v0212-map");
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
        let output =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../captures/v0212-map");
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
            image::save_buffer(&path, &rgba, w, h, image::ColorType::Rgba8)
                .expect("save map capture");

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
}
