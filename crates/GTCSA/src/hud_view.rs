use crate::bots::Bot;
use crate::character_custom::CharacterAppearance;
use crate::explosives::ExplosivesSystem;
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
use engine_render::{
    Hud2d, MinimapData, MinimapIcon, MinimapPose, MinimapRenderer, MinimapView, UiAnchor, UiLayout,
    UiRect,
};
use glam::{Mat4, Vec3, Vec4};
use std::collections::HashMap;

const NEON_TEAL: [f32; 4] = [0.25, 1.0, 0.65, 1.0];
const NEON_AMBER: [f32; 4] = [1.0, 0.78, 0.28, 1.0];
const NEON_MAGENTA: [f32; 4] = [0.95, 0.25, 0.62, 1.0];
const MUTED_TEXT: [f32; 4] = [0.62, 0.72, 0.82, 1.0];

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

/// Keyless variant for the gameplay HUD, where the outfit keys are not bound.
pub fn outfit_summary(appearance: &CharacterAppearance) -> String {
    format!(
        "OUTFIT {}/{}   {}   {}",
        appearance.top_palette_idx,
        appearance.bottom_palette_idx,
        appearance.headwear().label(),
        appearance.back_gear().label(),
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
        .push_rect(0.0, 0.0, w, h, [0.012, 0.018, 0.030, 0.94]);
    ui.hud
        .push_rect(0.0, 0.0, ui.layout.px(6.0), h, [0.10, 0.90, 0.70, 0.90]);
    ui.hud.push_rect(
        0.0,
        h - ui.layout.px(4.0),
        w,
        ui.layout.px(4.0),
        NEON_MAGENTA,
    );

    let x = (dw * 0.10).clamp(56.0, 180.0) - 16.0;
    ui.text(
        UiAnchor::TopLeft,
        x,
        48.0,
        8.0,
        "GTCSA",
        [0.95, 0.98, 1.0, 1.0],
    );
    ui.text(
        UiAnchor::TopLeft,
        x + 6.0,
        116.0,
        2.2,
        "CYBERPUNK HONG KONG TACTICAL SHOOTER",
        NEON_TEAL,
    );
    ui.text(
        UiAnchor::TopLeft,
        x + 6.0,
        144.0,
        1.6,
        "CS3 ENGINE - RUST + WGPU - 128 HZ FIXED STEP",
        MUTED_TEXT,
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
            22.0,
        );
        ui.fill(row, [0.03, 0.05, 0.08, 0.88]);
        ui.fill(
            UiRect {
                w: ui.layout.px(3.0),
                ..row
            },
            NEON_MAGENTA,
        );
        ui.text_in(
            row,
            12.0,
            4.0,
            1.3,
            &outfit_line(appearance),
            [0.82, 0.90, 1.0, 1.0],
        );
    }

    let footer_h = ui.layout.px(42.0);
    ui.hud
        .push_rect(0.0, h - footer_h, w, footer_h, [0.03, 0.05, 0.08, 0.92]);
    let footer = match menu.screen() {
        SplashScreen::Main => "UP/DOWN SELECT   LEFT/RIGHT MAP / CHARACTER   ENTER CONFIRM   ESC QUIT",
        SplashScreen::ModeSelect => "UP/DOWN SELECT MODE   ENTER START   ESC BACK",
        SplashScreen::Settings => "UP/DOWN SELECT   LEFT/RIGHT ADJUST   [R] RESET   ENTER/ESC BACK",
    };
    ui.text(
        UiAnchor::BottomLeft,
        x,
        -11.0,
        1.6,
        footer,
        [0.55, 0.66, 0.78, 1.0],
    );
    // The footer tracks the workspace version, so a release bump can never
    // leave the splash advertising a stale build.
    let ver = concat!("GTCSA ", env!("CARGO_PKG_VERSION"), " - CS3");
    ui.text_right(
        UiAnchor::BottomRight,
        -x,
        -9.0,
        1.4,
        ver,
        [0.45, 0.55, 0.66, 1.0],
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
        .push_rect(0.0, 0.0, w, h, [0.008, 0.012, 0.020, 0.72]);
    ui.hud
        .push_rect(0.0, 0.0, ui.layout.px(6.0), h, [0.10, 0.90, 0.70, 0.90]);

    let panel_w = 620.0_f32.min(dw - 80.0).max(380.0);
    let panel_h = 360.0_f32.min(dh - 60.0);
    let panel = ui.layout.rect(
        UiAnchor::Center,
        -panel_w * 0.5,
        -panel_h * 0.5,
        panel_w,
        panel_h,
    );
    ui.fill(panel, [0.025, 0.040, 0.065, 0.96]);
    ui.fill(
        UiRect {
            h: ui.layout.px(3.0),
            ..panel
        },
        NEON_TEAL,
    );
    ui.fill(
        UiRect {
            y: panel.bottom() - ui.layout.px(3.0),
            h: ui.layout.px(3.0),
            ..panel
        },
        NEON_MAGENTA,
    );

    ui.text_in(panel, 34.0, 30.0, 4.2, "PAUSED", [0.95, 0.98, 1.0, 1.0]);
    ui.text_in(
        panel,
        36.0,
        86.0,
        1.6,
        "CHANGES APPLY TO THE LIVE RENDERER",
        MUTED_TEXT,
    );

    let row_w = panel_w - 68.0;
    let row_h = 56.0;
    for (idx, item) in PauseItem::ALL.iter().enumerate() {
        let y = 124.0 + idx as f32 * (row_h + 12.0);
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
                [0.06, 0.20, 0.17, 0.96]
            } else {
                [0.035, 0.055, 0.085, 0.86]
            },
        );
        if selected {
            ui.fill(
                UiRect {
                    w: ui.layout.px(6.0),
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
        ui.text_in(row, 24.0, 16.0, 2.2, item.label(), label_col);
        if *item == PauseItem::Quality {
            let value = settings.quality.label();
            ui.text_right_in(
                row,
                24.0,
                16.0,
                2.2,
                value,
                if selected { NEON_AMBER } else { MUTED_TEXT },
            );
        }
    }

    ui.text_in(
        panel,
        34.0,
        panel_h - 66.0,
        1.5,
        settings.quality.summary(),
        [0.62, 0.76, 0.88, 1.0],
    );
    ui.text_in(
        panel,
        34.0,
        panel_h - 36.0,
        1.6,
        "UP/DOWN SELECT   LEFT/RIGHT CHANGE QUALITY   ENTER/ESC RESUME",
        [0.55, 0.66, 0.78, 1.0],
    );
}

fn draw_splash_main(ui: &mut Ui<'_>, menu: &SplashMenu, x: f32) {
    let (dw, dh) = ui.design();
    let row_w = 560.0_f32.min(dw - 32.0 - x * 2.0).max(340.0);
    let row_h = 58.0;
    let gap = 16.0;
    let list_y = (dh * 0.34).max(196.0);

    for (idx, item) in SplashItem::ALL.iter().enumerate() {
        let y = list_y + idx as f32 * (row_h + gap);
        let row = ui.layout.rect(UiAnchor::TopLeft, x, y, row_w, row_h);
        let selected = idx == menu.splash_index();
        ui.fill(
            row,
            if selected {
                [0.06, 0.20, 0.17, 0.96]
            } else {
                [0.035, 0.055, 0.085, 0.86]
            },
        );
        ui.fill(
            UiRect {
                h: ui.layout.px(2.0),
                ..row
            },
            if selected {
                NEON_TEAL
            } else {
                [0.10, 0.16, 0.22, 0.9]
            },
        );
        if selected {
            ui.fill(
                UiRect {
                    w: ui.layout.px(6.0),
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
                let character = menu.selected_character().display_name().to_ascii_uppercase();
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
            3.0 * (row_h + gap) - gap,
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
                [0.06, 0.20, 0.17, 0.96]
            } else {
                [0.035, 0.055, 0.085, 0.86]
            },
        );
        ui.fill(
            UiRect {
                h: ui.layout.px(2.0),
                ..row
            },
            if selected {
                NEON_TEAL
            } else {
                [0.10, 0.16, 0.22, 0.9]
            },
        );
        if selected {
            ui.fill(
                UiRect {
                    w: ui.layout.px(6.0),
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
                [0.06, 0.20, 0.17, 0.96]
            } else {
                [0.035, 0.055, 0.085, 0.86]
            },
        );
        ui.fill(
            UiRect {
                h: ui.layout.px(2.0),
                ..row
            },
            if selected {
                NEON_TEAL
            } else {
                [0.10, 0.16, 0.22, 0.9]
            },
        );
        if selected {
            ui.fill(
                UiRect {
                    w: ui.layout.px(6.0),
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

    // 1. Dynamic CS Crosshair (or AWP Scope overlay)
    if vis.crosshair {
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
    if vis.hitmarker {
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

    // 5. Mini-map (Top-Left) — v0.2.3 `MinimapRenderer` replaces the v0.2.2 dot
    // radar. The renderer caps itself to the remaining `Hud2d` vertex pool, so
    // the map can never truncate text or weapon panels queued earlier.
    if vis.radar {
        if let Some(radar) = panel_of(HudPanel::Radar) {
            let current_district = extras
                .minimap
                .as_ref()
                .and_then(|minimap| minimap.current_district);
            if let Some(minimap) = extras.minimap.as_mut() {
                // The full map fits `CITY_BOUNDS` into the panel aspect so the
                // Fixed view stays centred at 1080p and 4K.
                let view = match minimap.view {
                    MinimapView::Fixed(_) => {
                        MinimapView::Fixed(crate::minimap_data::fixed_projection(radar).bounds)
                    }
                    follow => follow,
                };
                let stats = minimap.renderer.draw_into_hud(
                    &mut *ui.hud,
                    minimap.data,
                    minimap.pose,
                    view,
                    minimap.icons,
                    layout,
                    radar,
                );
                if stats.budget_hit {
                    ui.text_in(radar, 6.0, 4.0, 1.2, "MAP CLIPPED", NEON_AMBER);
                }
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
    // the runtime actually loaded (`--map` / `GTCSA_MAP`, Hong Kong by default).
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
        "[V]CAM [F1]SKY [F2]PRECIP [M]LOBBY"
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
    if vis.weapon {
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
            "LOBBY #{} | {} | {} ({}) | {} ONLINE [M]",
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
            "[M] MULTIPLAYER LOBBY",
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
    ui.fill(panel, [0.04, 0.06, 0.10, 0.94]);
    ui.text_in(
        panel,
        24.0,
        20.0,
        2.3,
        "GTCSA MULTIPLAYER LOBBY [M TO CLOSE]",
        [1.0, 0.85, 0.3, 1.0],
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
}
